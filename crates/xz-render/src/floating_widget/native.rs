use super::WIDGET_TITLE_PREFIX;
use crate::{
    backdrop::{exclude_from_capture, BackdropWorker, ScreenRect},
    context_menu::{show_liuli_context_menu, MenuItem, MenuOutcome},
    dcomp::Graphics,
    desktop_layer::{
        attach_desktop_owner, filter_windowposchanging, sync_desktop_layer,
        ForegroundDesktopWatcher, WM_SYNC_DESKTOP_LAYER,
    },
    desktop_widgets::{
        backdrop_frame_interval_hz, monitor_handle_at, monitor_refresh_hz, widget_frame_interval_hz,
    },
    geometry::Rect,
    liuli::resolve_liuli_surface,
    window::{ThreadContext, Timer, TimerResolution},
};
use std::{
    cell::{Cell, RefCell},
    sync::OnceLock,
    time::{Duration, Instant},
};
use windows::{
    core::{w, Error, Result, PCWSTR},
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, GetCapture, ReleaseCapture, SetCapture, TrackMouseEvent,
                TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE, VK_MENU,
            },
            WindowsAndMessaging::*,
        },
    },
};
use xz_core::{
    clamp_widget_size, load_config, load_widget_config, save_widget_config,
    validate_public_https_url, AppConfig, FontPreset, PluginCardSnapshot, SpringChannel, UiNode,
    WallpaperPalette, WidgetInstanceConfig, WidgetTheme, DEFAULT_IDLE_CLEANER,
};

#[path = "cleaner.rs"]
mod cleaner;
#[path = "paint.rs"]
mod paint;

use cleaner::{Cleaner, Operation};
use paint::{Painter, ThemeColors};

const CLASS: PCWSTR = w!("XzIsland.Native.Widget");
const RESCAN: usize = 1;
const SAVE_POSITION: usize = 2;
const DESKTOP_RECHECK: usize = 3;
const DESKTOP_GUARD: usize = 4;
const WM_MOUSELEAVE: u32 = 0x02A3;
const WORK_READY: u32 = WM_APP + 1;
const EXPANSION: f32 = 112.;
const RESIZE_CORNER: f32 = 18.;
const COMPACT: (f32, f32) = (188., 44.);
const HEADER: f32 = 42.;
const ROW: f32 = 25.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    NextTheme,
    SetTheme(WidgetTheme),
    Pin,
    Fold,
    ResetSize,
    OpenSettings,
    Close,
    Clean(Operation),
    Node(usize),
}

#[derive(Clone, Copy)]
struct Hit(Rect, Action);

enum Event {
    Move(POINT),
    Leave,
    Down(POINT),
    Up(POINT),
    Double(POINT),
    Context(Option<POINT>),
    MenuMove(HWND, POINT),
    MenuPick(HWND, POINT),
    MenuPaint(HWND),
    MenuDismiss(HWND),
    Scroll(i16),
    Rescan,
    Save,
    Repaint,
    Ready,
    CaptureLost,
    Dpi(u32, RECT),
    DisplaysChanged,
    Close,
}

thread_local! {
    static EVENTS: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
    static RESIZE_CURSOR: Cell<bool> = const { Cell::new(false) };
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let point = || POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    };
    let event = match msg {
        WM_WINDOWPOSCHANGING => {
            filter_windowposchanging(lp);
            return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
        }
        WM_SHOWWINDOW if wp.0 == 0 => {
            // Reject passive hide notifications triggered during Win+D / Show Desktop.
            return LRESULT(0);
        }
        WM_SYNC_DESKTOP_LAYER => {
            sync_desktop_layer(hwnd);
            let _ = unsafe { SetTimer(hwnd, DESKTOP_RECHECK, 80, None) };
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == DESKTOP_RECHECK => {
            let _ = unsafe { KillTimer(hwnd, DESKTOP_RECHECK) };
            sync_desktop_layer(hwnd);
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == DESKTOP_GUARD => {
            sync_desktop_layer(hwnd);
            return LRESULT(0);
        }
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_SETCURSOR if lp.0 as u16 == HTCLIENT as u16 && RESIZE_CURSOR.get() => {
            if let Ok(cursor) = unsafe { LoadCursorW(None, IDC_SIZENWSE) } {
                unsafe { SetCursor(cursor) };
                return LRESULT(1);
            }
            return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut paint = PAINTSTRUCT::default();
            unsafe {
                BeginPaint(hwnd, &mut paint);
                let _ = EndPaint(hwnd, &paint);
            }
            Event::Repaint
        }
        WM_MOUSEMOVE => Event::Move(point()),
        WM_MOUSELEAVE => Event::Leave,
        WM_LBUTTONDOWN => Event::Down(point()),
        WM_LBUTTONUP => Event::Up(point()),
        WM_LBUTTONDBLCLK => Event::Double(point()),
        WM_RBUTTONUP => {
            let mut cursor = point();
            let mapped = unsafe { ClientToScreen(hwnd, &mut cursor) }.as_bool();
            Event::Context(mapped.then_some(cursor))
        }
        WM_CONTEXTMENU => Event::Context((lp.0 != -1).then(point)),
        WM_MOUSEWHEEL => Event::Scroll((wp.0 >> 16) as i16),
        WM_TIMER if wp.0 == RESCAN => Event::Rescan,
        WM_TIMER if wp.0 == SAVE_POSITION => Event::Save,
        WM_CAPTURECHANGED => Event::CaptureLost,
        WM_DPICHANGED => Event::Dpi(wp.0 as u16 as u32, unsafe { *(lp.0 as *const RECT) }),
        WM_DISPLAYCHANGE | WM_SETTINGCHANGE => Event::DisplaysChanged,
        WORK_READY => Event::Ready,
        // Never close desktop widgets accidentally on Esc; closing is explicit via context menu.
        WM_KEYDOWN if wp.0 == VK_ESCAPE.0 as usize => return LRESULT(0),
        WM_CLOSE => Event::Close,
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    };
    EVENTS.with_borrow_mut(|events| events.push(event));
    LRESULT(0)
}

struct Window(HWND);

impl Window {
    fn new(title: &str, pos: POINT, size: (i32, i32), pinned: bool) -> Result<Self> {
        static CLASS_READY: OnceLock<Result<()>> = OnceLock::new();
        let instance = HINSTANCE(unsafe { GetModuleHandleW(None) }?.0);
        CLASS_READY
            .get_or_init(|| {
                let class = WNDCLASSW {
                    style: CS_DBLCLKS,
                    lpfnWndProc: Some(wndproc),
                    hInstance: instance,
                    lpszClassName: CLASS,
                    hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }?,
                    ..Default::default()
                };
                if unsafe { RegisterClassW(&class) } == 0 {
                    return Err(Error::from_win32());
                }
                Ok(())
            })
            .clone()?;
        EVENTS.with_borrow_mut(Vec::clear);
        RESIZE_CURSOR.set(false);
        let _ = pinned;
        // All non-island desktop plugin widgets stay locked to the desktop bottom layer.
        let style = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP;
        let title = wide(title);
        let hwnd = unsafe {
            CreateWindowExW(
                style,
                CLASS,
                PCWSTR(title.as_ptr()),
                WS_POPUP,
                pos.x,
                pos.y,
                size.0,
                size.1,
                None,
                None,
                instance,
                None,
            )?
        };
        Ok(Self(hwnd))
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain([0]).collect()
}

fn work_area(point: POINT) -> (RECT, u32) {
    unsafe {
        let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let work = if GetMonitorInfoW(monitor, &mut info).as_bool() {
            info.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: GetSystemMetrics(SM_CXSCREEN),
                bottom: GetSystemMetrics(SM_CYSCREEN),
            }
        };
        let (mut dpi, mut dpi_y) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
        (work, dpi.max(1))
    }
}

fn scale(dpi: u32) -> f32 {
    dpi as f32 / 96.
}

fn pixels(size: (f32, f32), dpi: u32) -> (i32, i32) {
    let scale = scale(dpi);
    (
        (size.0 * scale).ceil() as i32,
        (size.1 * scale).ceil() as i32,
    )
}

fn snap_axis(value: i32, start: i32, end: i32, tolerance: i32) -> i32 {
    let end = end.max(start);
    let value = value.clamp(start, end);
    if value - start <= tolerance {
        start
    } else if end - value <= tolerance {
        end
    } else {
        value
    }
}

fn fit(point: POINT, work: RECT, size: (i32, i32), snap: i32) -> POINT {
    POINT {
        x: snap_axis(point.x, work.left, work.right - size.0, snap),
        y: snap_axis(point.y, work.top, work.bottom - size.1, snap),
    }
}

fn pill_radius(width: f32, height: f32) -> f32 {
    (width.min(height) * 0.5).min(42.)
}

fn expanded_position(anchor: POINT, work: RECT, idle: (i32, i32), size: (i32, i32)) -> POINT {
    fit(
        POINT {
            x: anchor.x + (idle.0 - size.0) / 2,
            y: anchor.y + (idle.1 - size.1) / 2,
        },
        work,
        size,
        0,
    )
}

fn dimensions(plugin: &PluginCardSnapshot) -> (f32, f32) {
    let surface = &plugin.manifest.surfaces.floating_widget;
    let dimension = |value: f32, default: f32, min: f32| {
        if value.is_finite() {
            value.clamp(min, 640.)
        } else {
            default
        }
    };
    (
        dimension(surface.width, 300., 200.),
        dimension(surface.height, 176., 132.),
    )
}

struct Drag {
    offset: POINT,
    from: POINT,
    active: bool,
    resize_from: Option<(f32, f32)>,
    click: bool,
    sibling_rects: Vec<RECT>,
    snap_state: crate::widget_snap::MagneticSnapState,
    snap_anchors: (Option<i32>, Option<i32>),
}

struct Widget {
    painter: Option<Painter>,
    backdrop: BackdropWorker,
    can_capture: bool,
    last_backdrop_seq: u64,
    app_cfg: AppConfig,
    wallpaper_palette: WallpaperPalette,
    menu: Option<MenuPopup>,
    window: Window,
    _desktop_watcher: ForegroundDesktopWatcher,
    plugin: PluginCardSnapshot,
    config: WidgetInstanceConfig,
    cleaner: Option<Cleaner>,
    size: (f32, f32),
    dpi: u32,
    position: POINT,
    idle_anchor: POINT,
    physical_size: (i32, i32),
    morph: SpringChannel,
    expand_spring: SpringChannel,
    idle_width: SpringChannel,
    idle_height: SpringChannel,
    recoil: SpringChannel,
    hover: SpringChannel,
    theme_blend: SpringChannel,
    previous_colors: ThemeColors,
    dirty: bool,
    tracking: bool,
    resize_hover: bool,
    position_dirty: bool,
    remember_fold_position: bool,
    pointer: Option<(f32, f32)>,
    pressed: Option<Action>,
    drag: Option<Drag>,
    hits: Vec<Hit>,
    scroll: f32,
    status: Option<String>,
    last_gpu_draw: Instant,
    last_live_poll: Instant,
    active_backdrop_until: Option<Instant>,
    lifecycle_spring: SpringChannel,
    closing: bool,
    smoothed_luma: f32,
    gpu_crossfading: bool,
    occluded_by_app: bool,
    occluded_cleared_at: Option<Instant>,
    clean_since: Option<Instant>,
}

impl Widget {
    fn new(plugin: PluginCardSnapshot) -> Result<Self> {
        let config = load_widget_config(&plugin.manifest.id);
        let cleaner = Cleaner::new(&plugin);
        let is_cleaner = cleaner.is_some();
        let size = if is_cleaner {
            clamp_widget_size(
                config.width.unwrap_or(DEFAULT_IDLE_CLEANER.0),
                config.height.unwrap_or(DEFAULT_IDLE_CLEANER.1),
            )
        } else {
            dimensions(&plugin)
        };
        let (work, dpi) = work_area(POINT {
            x: config.x.unwrap_or(0),
            y: config.y.unwrap_or(0),
        });
        let physical_size = pixels(
            if !is_cleaner && config.collapsed {
                COMPACT
            } else {
                size
            },
            dpi,
        );
        let margin = (28. * scale(dpi)).round() as i32;
        let position = fit(
            POINT {
                x: config.x.unwrap_or(work.right - physical_size.0 - margin),
                y: config.y.unwrap_or(work.bottom - physical_size.1 - margin),
            },
            work,
            physical_size,
            0,
        );
        let title = format!(
            "{WIDGET_TITLE_PREFIX}{} [{}]",
            plugin.manifest.name, plugin.manifest.id
        );
        let window = Window::new(&title, position, physical_size, config.always_on_top)?;
        let can_capture = exclude_from_capture(window.0);
        let backdrop = BackdropWorker::new();
        let app_cfg = load_config();
        let wallpaper_palette = xz_bridges::wallpaper::sample_current_wallpaper();
        let previous_colors = ThemeColors::for_widget(config.theme, is_cleaner);
        // Opening settles on the saved shape without moving the saved anchor.
        let mut morph = SpringChannel::new(if config.collapsed { -0.12 } else { 0.73 });
        morph.target = if config.collapsed { 0. } else { 1. };
        let desktop_watcher = ForegroundDesktopWatcher::start(window.0);
        let init_luma = if config.theme == WidgetTheme::LiquidGlassLight {
            0.72
        } else {
            0.28
        };
        let mut widget = Self {
            painter: None,
            backdrop,
            can_capture,
            last_backdrop_seq: 0,
            app_cfg,
            wallpaper_palette,
            menu: None,
            window,
            _desktop_watcher: desktop_watcher,
            plugin,
            config,
            cleaner,
            size,
            dpi,
            position,
            idle_anchor: position,
            physical_size,
            morph,
            expand_spring: SpringChannel::new(0.),
            idle_width: SpringChannel::new(size.0),
            idle_height: SpringChannel::new(size.1),
            recoil: SpringChannel::new(0.),
            hover: SpringChannel::new(0.),
            theme_blend: SpringChannel::new(1.),
            previous_colors,
            dirty: true,
            tracking: false,
            resize_hover: false,
            position_dirty: false,
            remember_fold_position: false,
            pointer: None,
            pressed: None,
            drag: None,
            hits: Vec::new(),
            scroll: 0.,
            status: None,
            last_gpu_draw: Instant::now(),
            last_live_poll: Instant::now(),
            active_backdrop_until: None,
            lifecycle_spring: {
                let mut s = SpringChannel::new(0.0);
                s.target = 1.0;
                s
            },
            closing: false,
            smoothed_luma: init_luma,
            gpu_crossfading: false,
            occluded_by_app: false,
            occluded_cleared_at: None,
            clean_since: None,
        };
        widget.init_graphics()?;
        widget.render(Instant::now())?;
        let _ = attach_desktop_owner(widget.window.0);
        unsafe {
            let _ = ShowWindow(widget.window.0, SW_SHOWNOACTIVATE);
            let _ = SetTimer(widget.window.0, DESKTOP_GUARD, 600, None);
        }
        sync_desktop_layer(widget.window.0);
        if let Some(cleaner) = &mut widget.cleaner {
            let hwnd = widget.window.0;
            if cleaner.can_scan() {
                cleaner.start(hwnd, Operation::Scan);
                if unsafe { SetTimer(hwnd, RESCAN, 300_000, None) } == 0 {
                    return Err(Error::from_win32());
                }
            }
        }
        Ok(widget)
    }

    fn init_graphics(&mut self) -> Result<()> {
        drop(self.painter.take());
        // The composition backbuffer covers the largest spring overshoot. Resizing the
        // HWND clips it without reallocating GPU surfaces on each frame.
        let capacity = if self.cleaner.is_some() {
            (360. + EXPANSION * 1.2, 224.)
        } else {
            (self.size.0 * 1.15, self.size.1 * 1.15)
        };
        let capacity = pixels(capacity, self.dpi);
        let config = xz_core::load_config();
        let mut graphics = Graphics::new(
            self.window.0,
            capacity.0 as u32,
            capacity.1 as u32,
            self.dpi,
            config.performance.gpu_preference,
            1.,
            false,
            FontPreset::ModernMix,
            "",
        )?;
        graphics.set_backdrop_source_mode(if self.is_desktop_locked() {
            crate::gpu_backdrop::BackdropSourceMode::DesktopWallpaperOnly
        } else {
            crate::gpu_backdrop::BackdropSourceMode::CompositedScreen
        });
        self.painter = Some(Painter::new(graphics)?);
        Ok(())
    }

    fn colors(&self) -> ThemeColors {
        self.previous_colors.mix(
            ThemeColors::for_widget(self.config.theme, self.cleaner.is_some()),
            self.theme_blend.value.clamp(0., 1.),
        )
    }

    fn save(&mut self) {
        let _ = unsafe { KillTimer(self.window.0, SAVE_POSITION) };
        match save_widget_config(&self.config) {
            Ok(()) => self.position_dirty = false,
            Err(error) => {
                self.status = Some(format!("悬浮窗设置保存失败 · {error}"));
                self.dirty = true;
            }
        }
    }

    fn remember_position(&mut self) {
        let anchor = if self.cleaner.is_some() {
            self.idle_anchor
        } else {
            self.position
        };
        self.config.x = Some(anchor.x);
        self.config.y = Some(anchor.y);
        self.position_dirty = true;
        if unsafe { SetTimer(self.window.0, SAVE_POSITION, 280, None) } == 0 {
            self.save();
        }
    }

    fn resize(&mut self) -> Result<(f32, f32, f32)> {
        let t = self.morph.value.clamp(-0.06, 1.11);
        let is_cleaner = self.cleaner.is_some();
        let idle = (self.idle_width.value, self.idle_height.value);
        let nominal = if is_cleaner {
            let recoil = self.recoil.value.clamp(-0.25, 1.);
            (
                idle.0 + self.expand_spring.value.clamp(-4., EXPANSION * 1.15) - 3. * recoil,
                idle.1 - 2. * recoil,
            )
        } else {
            (
                COMPACT.0 + (self.size.0 - COMPACT.0) * t,
                COMPACT.1 + (self.size.1 - COMPACT.1) * t,
            )
        };
        let mut size = pixels(nominal, self.dpi);
        let anchor = if is_cleaner {
            self.idle_anchor
        } else {
            self.position
        };
        let (work, _) = work_area(anchor);
        size.0 = size.0.min((work.right - work.left).max(1));
        size.1 = size.1.min((work.bottom - work.top).max(1));
        let sc = scale(self.dpi);
        let radius = if is_cleaner {
            pill_radius(size.0 as f32 / sc, size.1 as f32 / sc)
        } else {
            (20. - 3. * t.clamp(0., 1.)).min(size.1 as f32 / (2. * sc))
        };
        let mut position = self.position;
        if is_cleaner {
            let idle_px = pixels(idle, self.dpi);
            let pinned = fit(anchor, work, idle_px, 0);
            if self
                .drag
                .as_ref()
                .is_some_and(|drag| drag.resize_from.is_some())
            {
                position = fit(anchor, work, size, 0);
            } else {
                position = expanded_position(pinned, work, idle_px, size);
            }
        } else if size != self.physical_size && self.drag.is_none() {
            // Keep magnetized right and bottom edges anchored while the shape changes.
            if position.x + self.physical_size.0 == work.right {
                position.x = work.right - size.0;
            }
            if position.y + self.physical_size.1 == work.bottom {
                position.y = work.bottom - size.1;
            }
        }
        position = fit(position, work, size, 0);
        if position != self.position || size != self.physical_size {
            unsafe {
                SetWindowPos(
                    self.window.0,
                    None,
                    position.x,
                    position.y,
                    size.0,
                    size.1,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                )?;
            }
            self.position = position;
            self.physical_size = size;
        }
        Ok((size.0 as f32 / sc, size.1 as f32 / sc, radius))
    }

    fn actual_physical_rect(&self) -> [i32; 4] {
        let mut wr = RECT::default();
        if unsafe { GetWindowRect(self.window.0, &mut wr) }.is_ok()
            && wr.right > wr.left
            && wr.bottom > wr.top
        {
            [wr.left, wr.top, wr.right, wr.bottom]
        } else {
            [
                self.position.x,
                self.position.y,
                self.position.x + self.physical_size.0.max(1),
                self.position.y + self.physical_size.1.max(1),
            ]
        }
    }

    fn is_desktop_locked(&self) -> bool {
        true
    }

    fn desktop_occlusion_pad_px(&self) -> i32 {
        (64.0 * scale(self.dpi)).ceil() as i32
    }

    fn refresh_desktop_occlusion(&mut self, widget_rect: [i32; 4], now: Instant) -> bool {
        if !self.is_desktop_locked() {
            self.occluded_by_app = false;
            self.occluded_cleared_at = None;
            self.clean_since = None;
            return false;
        }
        let occluded_now = xz_bridges::environment::is_desktop_rect_occluded_padded(
            self.window.0 .0 as isize,
            widget_rect,
            self.desktop_occlusion_pad_px(),
        );
        if occluded_now {
            self.occluded_by_app = true;
            self.occluded_cleared_at = None;
            self.clean_since = None;
            return true;
        }
        if self.occluded_by_app {
            self.occluded_by_app = false;
            self.occluded_cleared_at = Some(now);
            self.clean_since = None;
            return true;
        }
        if let Some(cleared_at) = self.occluded_cleared_at {
            if now.saturating_duration_since(cleared_at) < Duration::from_millis(350) {
                self.clean_since = None;
                return true;
            }
            self.occluded_cleared_at = None;
        }
        self.clean_since.get_or_insert(now);
        false
    }

    fn render(&mut self, now: Instant) -> Result<()> {
        let (width, height, radius) = self.resize()?;
        if self.remember_fold_position && !self.morph.is_moving() {
            self.remember_fold_position = false;
            self.remember_position();
        }
        let colors = self.colors();
        let layout = paint::Layout::new(width, height, radius, self.morph.value);
        let widget_rect = self.actual_physical_rect();
        let region = ScreenRect {
            x: widget_rect[0],
            y: widget_rect[1],
            width: (widget_rect[2] - widget_rect[0]).max(1),
            height: (widget_rect[3] - widget_rect[1]).max(1),
        };
        let gp = &self.app_cfg.personalization;
        let light = self.config.theme == WidgetTheme::LiquidGlassLight;
        let is_pure_black = self.config.theme == WidgetTheme::PureBlackGlass;
        let liuli = resolve_liuli_surface(
            light,
            is_pure_black,
            ((gp.liuli_glass_opacity + self.config.opacity) * 0.5).clamp(0.24, 0.86),
            gp.liuli_rim_glow,
            gp.liuli_dynamic_color,
            &self.wallpaper_palette,
        );
        let Some(mut painter) = self.painter.take() else {
            return Ok(());
        };
        let gpu_dt = now
            .saturating_duration_since(self.last_gpu_draw)
            .as_secs_f32()
            .clamp(0.001, 0.1);
        self.last_gpu_draw = now;
        let desktop_locked = self.is_desktop_locked();
        painter.set_backdrop_source_mode(if desktop_locked {
            crate::gpu_backdrop::BackdropSourceMode::DesktopWallpaperOnly
        } else {
            crate::gpu_backdrop::BackdropSourceMode::CompositedScreen
        });
        let pure_wallpaper = desktop_locked && painter.is_pure_wallpaper_active();
        let desktop_frozen = if desktop_locked && !pure_wallpaper {
            self.refresh_desktop_occlusion(widget_rect, now)
        } else {
            self.occluded_by_app = false;
            self.occluded_cleared_at = None;
            self.clean_since = None;
            false
        };
        let freeze_blur = desktop_frozen && painter.has_clean_liquid_blur();
        let commit_clean_blur = desktop_locked
            && !pure_wallpaper
            && !desktop_frozen
            && self
                .clean_since
                .is_some_and(|s| now.saturating_duration_since(s) >= Duration::from_millis(160));
        let gp = &self.app_cfg.personalization;
        let base_opacity = ((gp.liuli_glass_opacity + self.config.opacity) * 0.5).clamp(0.24, 0.86);
        let want_live_gpu = self.can_capture && !desktop_frozen;
        if !self.can_capture {
            painter.release_gpu_backdrop();
        }
        let sc = scale(self.dpi);
        let eff_engine = gp.effective_liquid_glass_engine();
        let optics = crate::liquid_shader::resolve_liquid_optics(
            eff_engine,
            gp.liuli_blur_strength,
            gp.glass_refraction,
        );
        let blur_sigma = optics.blur_sigma;
        let is_liquid_theme = matches!(
            self.config.theme,
            WidgetTheme::LiquidGlassDark | WidgetTheme::LiquidGlassLight
        );
        let (mut tint_r, mut tint_g, mut tint_b) = if is_pure_black {
            (0.0, 0.0, 0.0)
        } else {
            (
                liuli.acrylic_tint.r,
                liuli.acrylic_tint.g,
                liuli.acrylic_tint.b,
            )
        };
        let mut tint_a = if is_pure_black {
            (base_opacity * 0.76).clamp(0.46, 0.76)
        } else if is_liquid_theme {
            crate::liquid_shader::liquid_glass_tint_alpha(gp.liquid_glass_opacity, light)
        } else {
            (liuli.acrylic_tint.a * 0.36).clamp(0.05, 0.18)
        };
        if is_liquid_theme {
            if !light && self.smoothed_luma > 0.44 {
                let boost = ((self.smoothed_luma - 0.44) / 0.48).clamp(0.0, 1.0);
                let mix = boost * 0.55;
                tint_r = tint_r * (1.0 - mix) + 0.055 * mix;
                tint_g = tint_g * (1.0 - mix) + 0.075 * mix;
                tint_b = tint_b * (1.0 - mix) + 0.118 * mix;
                tint_a = (tint_a + boost * 0.16).clamp(tint_a, 0.85);
            } else if light && self.smoothed_luma < 0.54 {
                // Keep dark/black backdrops optically deep instead of washing them with linear white.
                let bright_factor = ((self.smoothed_luma - 0.28) / 0.26).clamp(0.0, 1.0);
                tint_a = (tint_a * bright_factor).clamp(0.0, 0.68);
            }
        }
        let saturation = if is_pure_black {
            1.08
        } else {
            gp.liuli_saturation.clamp(1.12, 2.05)
        };
        let ior = if is_pure_black { 1.22 } else { optics.ior };
        let dispersion = if is_pure_black {
            0.04
        } else {
            optics.dispersion
        };
        let bezel_width_dp = if is_pure_black {
            6.0
        } else {
            optics.bezel_width_dp
        };
        let adaptive_light = if is_pure_black { 0.16 } else { 0.56 };
        let rim_top_rgba = if is_pure_black {
            [
                liuli.rim_top.r,
                liuli.rim_top.g,
                liuli.rim_top.b,
                (liuli.rim_top.a * 0.46).clamp(0.0, 0.30),
            ]
        } else {
            [
                liuli.rim_top.r,
                liuli.rim_top.g,
                liuli.rim_top.b,
                (liuli.rim_top.a * 0.65).clamp(0.0, 0.46),
            ]
        };
        let rim_bottom_rgba = if is_pure_black {
            [
                liuli.rim_bottom.r,
                liuli.rim_bottom.g,
                liuli.rim_bottom.b,
                (liuli.rim_bottom.a * 0.42).clamp(0.0, 0.22),
            ]
        } else {
            [
                liuli.rim_bottom.r,
                liuli.rim_bottom.g,
                liuli.rim_bottom.b,
                (liuli.rim_bottom.a * 0.60).clamp(0.0, 0.34),
            ]
        };
        let gpu_params = Some(crate::liquid_shader::LiquidGlassParams {
            bounds_px: [
                layout.bounds.left * sc,
                layout.bounds.top * sc,
                layout.bounds.right * sc,
                layout.bounds.bottom * sc,
            ],
            widget_screen_pos_px: [widget_rect[0], widget_rect[1]],
            dpi_scale: sc,
            corner_radius_px: layout.radius * sc,
            ear_radius_px: 0.0,
            shape_mode: 0,
            top_offset_px: 0.0,
            blur_strength: blur_sigma,
            saturation,
            ior,
            dispersion,
            bezel_width_dp,
            tint_rgba: [tint_r, tint_g, tint_b, tint_a],
            rim_top_rgba,
            rim_bottom_rgba,
            // Zero-margin widget HWND: keep rounded corners strictly Alpha=0 transparent.
            shadow_alpha: 0.0,
            adaptive_light,
            pointer_px: self
                .pointer
                .map(|(px, py)| [px * sc, py * sc])
                .unwrap_or([0.0, 0.0]),
            glint_strength: if self.pointer.is_some() { 0.22 } else { 0.0 },
            live_blend: 1.0,
            engine: eff_engine,
            freeze_blur,
            commit_clean_blur,
            ..crate::liquid_shader::LiquidGlassParams::default()
        });
        let applied_tint_rgba = [tint_r, tint_g, tint_b, tint_a];
        let (gpu_drawn, gpu_luma_grid, gpu_rgb_grid) = if let Some(params) = gpu_params {
            let mut render_fb =
                painter.render_gpu_liquid(widget_rect, want_live_gpu, gpu_dt, params);
            let pure_after = desktop_locked && painter.is_pure_wallpaper_active();
            if want_live_gpu
                && desktop_locked
                && !pure_after
                && xz_bridges::environment::is_desktop_rect_occluded_padded(
                    self.window.0 .0 as isize,
                    widget_rect,
                    self.desktop_occlusion_pad_px(),
                )
            {
                self.occluded_by_app = true;
                self.occluded_cleared_at = None;
                self.clean_since = None;
                let fallback_freeze = painter.has_clean_liquid_blur();
                let fallback_params = crate::liquid_shader::LiquidGlassParams {
                    bounds_px: [
                        layout.bounds.left * sc,
                        layout.bounds.top * sc,
                        layout.bounds.right * sc,
                        layout.bounds.bottom * sc,
                    ],
                    widget_screen_pos_px: [widget_rect[0], widget_rect[1]],
                    dpi_scale: sc,
                    corner_radius_px: layout.radius * sc,
                    ear_radius_px: 0.0,
                    shape_mode: 0,
                    top_offset_px: 0.0,
                    blur_strength: blur_sigma,
                    saturation,
                    ior,
                    dispersion,
                    bezel_width_dp,
                    tint_rgba: [tint_r, tint_g, tint_b, tint_a],
                    rim_top_rgba,
                    rim_bottom_rgba,
                    shadow_alpha: 0.0,
                    adaptive_light,
                    pointer_px: self
                        .pointer
                        .map(|(px, py)| [px * sc, py * sc])
                        .unwrap_or([0.0, 0.0]),
                    glint_strength: if self.pointer.is_some() { 0.22 } else { 0.0 },
                    live_blend: 1.0,
                    engine: eff_engine,
                    freeze_blur: fallback_freeze,
                    commit_clean_blur: false,
                    ..crate::liquid_shader::LiquidGlassParams::default()
                };
                render_fb = painter.render_gpu_liquid(widget_rect, false, gpu_dt, fallback_params);
            }
            if let Some(fb) = render_fb {
                self.last_live_poll = now;
                self.gpu_crossfading = !self.occluded_by_app
                    && !freeze_blur
                    && fb.live_blend > 0.01
                    && fb.live_blend < 0.99;
                self.smoothed_luma += (fb.luminance - self.smoothed_luma) * 0.34;
                (true, Some(fb.luma_grid), Some(fb.rgb_grid))
            } else {
                self.gpu_crossfading = false;
                (false, None, None)
            }
        } else {
            self.gpu_crossfading = false;
            (false, None, None)
        };
        let backdrop_sample = if gpu_drawn {
            self.backdrop.configure_liuli(
                None,
                gp.liuli_blur_strength,
                gp.liuli_saturation,
                false,
                true,
            );
            None
        } else {
            self.backdrop.configure_liuli(
                self.can_capture.then_some(region),
                gp.liuli_blur_strength,
                gp.liuli_saturation,
                self.animated() || self.drag.is_some(),
                true,
            );
            let guard = self
                .backdrop
                .frame
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(sample) = guard.as_ref().filter(|f| f.region() == region) {
                painter.update_backdrop(sample)?;
                self.last_backdrop_seq = sample.seq;
                Some((
                    sample.seq,
                    ScreenRect {
                        x: 0,
                        y: 0,
                        width: region.width,
                        height: region.height,
                    },
                ))
            } else {
                None
            }
        };
        let life = self.lifecycle_spring.value.clamp(0.0, 1.04);
        let vis_alpha = life.clamp(0.0, 1.0);
        let vis_slide = (1.0 - vis_alpha) * 12.0 * sc;
        painter.set_visual_presence_offset(
            vis_alpha,
            0.88 + 0.12 * life,
            vis_slide,
            (
                self.physical_size.0 as f32 * 0.5,
                self.physical_size.1 as f32 * 0.5,
            ),
        );
        self.hits.clear();
        let result = painter.draw(
            &layout,
            self,
            colors,
            liuli,
            backdrop_sample,
            gpu_drawn,
            gpu_luma_grid,
            gpu_rgb_grid,
            applied_tint_rgba,
            sc,
            now,
        );
        self.painter = Some(painter);
        self.dirty = false;
        result
    }

    fn step(&mut self, dt: f32, now: Instant) {
        if let Some(cleaner) = &mut self.cleaner {
            self.dirty |= cleaner.step(dt, now);
            self.expand_spring.target = if cleaner.showing_readout() {
                EXPANSION
            } else {
                0.
            };
        }
        let (l_stiff, l_damp) = if self.closing {
            (520., 0.92)
        } else {
            (420., 0.74)
        };
        for (spring, stiffness, damping) in [
            (&mut self.lifecycle_spring, l_stiff, l_damp),
            (&mut self.morph, 430., 0.73),
            (&mut self.recoil, 510., 0.58),
            (&mut self.hover, 440., 0.83),
            (&mut self.theme_blend, 265., 0.82),
            (&mut self.expand_spring, 330., 0.72),
            (&mut self.idle_width, 340., 0.86),
            (&mut self.idle_height, 340., 0.86),
        ] {
            if spring.is_moving() {
                spring.step_tuned(dt, stiffness, damping);
                self.dirty = true;
            }
        }
    }

    fn animated(&self) -> bool {
        self.closing
            || self.lifecycle_spring.is_moving()
            || self.morph.is_moving()
            || self.recoil.is_moving()
            || self.hover.is_moving()
            || self.theme_blend.is_moving()
            || self.expand_spring.is_moving()
            || self.idle_width.is_moving()
            || self.idle_height.is_moving()
            || self.cleaner.as_ref().is_some_and(Cleaner::animated)
    }

    fn point(&self, point: POINT) -> (f32, f32) {
        (
            point.x as f32 / scale(self.dpi),
            point.y as f32 / scale(self.dpi),
        )
    }

    fn hit(&self, (x, y): (f32, f32)) -> Option<Action> {
        self.hits
            .iter()
            .rev()
            .find_map(|hit| hit.0.contains(x, y).then_some(hit.1))
    }

    fn resize_corner(&self, (x, y): (f32, f32)) -> bool {
        let sc = scale(self.dpi);
        let (width, height) = (
            self.physical_size.0 as f32 / sc,
            self.physical_size.1 as f32 / sc,
        );
        self.cleaner.is_some()
            && self.expand_spring.target == 0.
            && !self.expand_spring.is_moving()
            && Rect::xywh(
                width - RESIZE_CORNER,
                height - RESIZE_CORNER,
                RESIZE_CORNER,
                RESIZE_CORNER,
            )
            .contains(x, y)
    }

    fn resize_cursor(&mut self, active: bool) {
        self.resize_hover = active;
        RESIZE_CURSOR.set(active);
        if let Ok(cursor) =
            unsafe { LoadCursorW(None, if active { IDC_SIZENWSE } else { IDC_ARROW }) }
        {
            unsafe { SetCursor(cursor) };
        }
    }

    fn move_pointer(&mut self, client: POINT) -> Result<()> {
        let point = self.point(client);
        self.pointer = Some(point);
        if self.cleaner.is_some() {
            let resizing = self
                .drag
                .as_ref()
                .is_some_and(|drag| drag.resize_from.is_some());
            self.resize_cursor(resizing || self.resize_corner(point));
        }
        self.hover.target = 1.;
        self.dirty = true;
        if !self.tracking {
            self.tracking = unsafe {
                TrackMouseEvent(&mut TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: self.window.0,
                    dwHoverTime: 0,
                })
            }
            .is_ok();
        }
        let Some(drag) = &mut self.drag else {
            return Ok(());
        };
        let mut cursor = POINT {
            x: self.position.x + client.x,
            y: self.position.y + client.y,
        };
        let _ = unsafe { GetCursorPos(&mut cursor) };
        let sc = scale(self.dpi);
        let dx = (cursor.x - drag.from.x) as f32 / sc;
        let dy = (cursor.y - drag.from.y) as f32 / sc;
        if let Some((width, height)) = drag.resize_from {
            drag.active = true;
            let work = work_area(self.idle_anchor).0;
            let (width, height) = clamp_widget_size(width + dx, height + dy);
            self.idle_width =
                SpringChannel::new(width.min((work.right - self.idle_anchor.x) as f32 / sc));
            self.idle_height =
                SpringChannel::new(height.min((work.bottom - self.idle_anchor.y) as f32 / sc));
            return Ok(());
        }
        if drag.active || dx.hypot(dy) > 3. {
            drag.active = true;
            let (work, dpi) = work_area(cursor);
            let size = if self.cleaner.is_some() {
                pixels((self.idle_width.value, self.idle_height.value), self.dpi)
            } else {
                self.physical_size
            };
            let position = fit(
                POINT {
                    x: cursor.x - drag.offset.x,
                    y: cursor.y - drag.offset.y,
                },
                work,
                size,
                0,
            );
            let snap = drag.snap_state.update(
                (position.x, position.y),
                size,
                work,
                &drag.sibling_rects,
                dpi,
                unsafe { GetAsyncKeyState(VK_MENU.0 as i32) } < 0,
            );
            drag.snap_anchors = (snap.anchor_x, snap.anchor_y);
            let position = POINT {
                x: snap.x,
                y: snap.y,
            };
            if self.cleaner.is_some() {
                self.idle_anchor = position;
            } else {
                self.move_window(position)?;
                self.remember_position();
            }
        }
        Ok(())
    }

    fn move_window(&mut self, position: POINT) -> Result<()> {
        if position != self.position {
            unsafe {
                SetWindowPos(
                    self.window.0,
                    None,
                    position.x,
                    position.y,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE | SWP_NOREDRAW,
                )?;
            }
            self.position = position;
        }
        Ok(())
    }

    fn press(&mut self, client: POINT) {
        let point = self.point(client);
        let from = POINT {
            x: self.position.x + client.x,
            y: self.position.y + client.y,
        };
        if self.cleaner.is_some() {
            let resize_from = self
                .resize_corner(point)
                .then_some((self.idle_width.value, self.idle_height.value));
            let sibling_rects = if resize_from.is_none() {
                crate::widget_snap::collect_sibling_widget_rects(self.window.0)
            } else {
                Vec::new()
            };
            self.drag = Some(Drag {
                offset: POINT {
                    x: from.x - self.idle_anchor.x,
                    y: from.y - self.idle_anchor.y,
                },
                from,
                active: false,
                resize_from,
                click: resize_from.is_none(),
                sibling_rects,
                snap_state: crate::widget_snap::MagneticSnapState::new(),
                snap_anchors: (None, None),
            });
            // Never steal foreground focus from desktop/taskbar while dragging a desktop widget.
            unsafe {
                let _ = SetCapture(self.window.0);
            }
            if resize_from.is_none() {
                self.recoil.target = 1.;
            }
            return;
        }
        self.pressed = self.hit(point);
        let hwnd = self.window.0;
        if self.pressed.is_some() {
            self.recoil.target = 1.;
            let _ = unsafe { SetCapture(hwnd) };
        } else if point.1 <= HEADER {
            let sibling_rects = crate::widget_snap::collect_sibling_widget_rects(hwnd);
            self.drag = Some(Drag {
                offset: POINT {
                    x: from.x - self.position.x,
                    y: from.y - self.position.y,
                },
                from,
                active: false,
                resize_from: None,
                click: false,
                sibling_rects,
                snap_state: crate::widget_snap::MagneticSnapState::new(),
                snap_anchors: (None, None),
            });
            // Keep widget non-activating so dragging never perturbs desktop or taskbar Z-order.
            unsafe {
                let _ = SetCapture(hwnd);
            }
        }
    }

    fn release(&mut self) -> bool {
        let drag = self.drag.take();
        if let Some(drag) = &drag {
            if drag.active && drag.resize_from.is_some() {
                self.config.width = Some(self.idle_width.value);
                self.config.height = Some(self.idle_height.value);
                self.save();
            } else if drag.active {
                let (ax, ay) = drag.snap_anchors;
                if ax.is_some() || ay.is_some() {
                    let cur = if self.cleaner.is_some() {
                        self.idle_anchor
                    } else {
                        self.position
                    };
                    let settled = POINT {
                        x: ax.unwrap_or(cur.x),
                        y: ay.unwrap_or(cur.y),
                    };
                    if self.cleaner.is_some() {
                        self.idle_anchor = settled;
                    } else {
                        let _ = self.move_window(settled);
                    }
                }
                self.remember_position();
            }
        }
        self.recoil.target = 0.;
        drag.is_some_and(|drag| drag.click && !drag.active)
    }

    fn set_theme(&mut self, theme: WidgetTheme) {
        if self.config.theme != theme {
            self.previous_colors = self.colors();
            self.config.theme = theme;
            self.theme_blend = SpringChannel::new(0.);
            self.theme_blend.target = 1.;
            self.save();
        }
    }

    fn invoke(&mut self, action: Action) -> Result<bool> {
        let hwnd = self.window.0;
        self.dirty = true;
        match action {
            Action::NextTheme => self.set_theme(self.config.theme.next()),
            Action::SetTheme(theme) => self.set_theme(theme),
            Action::Pin => {
                // Non-island floating widgets remain anchored directly above the desktop layer
                // without interfering with Win+D or multi-monitor taskbars.
                self.config.always_on_top = false;
                sync_desktop_layer(hwnd);
                self.save();
            }
            Action::Fold => {
                self.config.collapsed = !self.config.collapsed;
                self.morph.target = if self.config.collapsed { 0. } else { 1. };
                self.remember_fold_position = true;
                self.save();
            }
            Action::ResetSize => {
                if self.cleaner.is_some() {
                    (self.idle_width.target, self.idle_height.target) = DEFAULT_IDLE_CLEANER;
                    let (work, _) = work_area(self.idle_anchor);
                    self.idle_anchor = fit(
                        self.idle_anchor,
                        work,
                        pixels(DEFAULT_IDLE_CLEANER, self.dpi),
                        0,
                    );
                    self.remember_position();
                    (self.config.width, self.config.height) =
                        (Some(DEFAULT_IDLE_CLEANER.0), Some(DEFAULT_IDLE_CLEANER.1));
                } else {
                    self.config.collapsed = false;
                    self.morph.target = 1.;
                    self.config.width = None;
                    self.config.height = None;
                }
                self.save();
            }
            Action::OpenSettings => {
                if let Ok(exe) = std::env::current_exe() {
                    let _ = std::process::Command::new(exe)
                        .args(["--settings", "--tab", "widgets"])
                        .spawn();
                }
            }
            Action::Close => return Ok(false),
            Action::Clean(operation) => {
                if let Some(cleaner) = &mut self.cleaner {
                    cleaner.start(hwnd, operation);
                }
            }
            Action::Node(index) => {
                if let Some(UiNode::Action {
                    command, payload, ..
                }) = self.plugin.nodes.get(index)
                {
                    self.status = Some(match plugin_action(hwnd, command, payload) {
                        Ok(status) => status.into(),
                        Err(error) => error,
                    });
                }
            }
        }
        Ok(true)
    }

    fn context_menu(&mut self, cursor: Option<POINT>) -> Result<bool> {
        let hwnd = self.window.0;
        let cursor = cursor.unwrap_or(POINT {
            x: self.position.x + self.physical_size.0 / 2,
            y: self.position.y + self.physical_size.1 / 2,
        });
        let light = self.config.theme == WidgetTheme::LiquidGlassLight;
        let pure_black = self.config.theme == WidgetTheme::PureBlackGlass;
        let mut items = Vec::new();
        let mut actions = Vec::new();
        let mut push = |item: MenuItem, action: Option<Action>| {
            items.push(item);
            if let Some(a) = action {
                actions.push(a);
            }
        };

        if let Some(cleaner) = &self.cleaner {
            self.menu = None;
            let deep_enabled = cleaner.can_deep_clean() && !cleaner.busy();
            push(MenuItem::section("XzClean 清理操作"), None);
            push(
                MenuItem::action(1, "常规清理", false),
                Some(Action::Clean(Operation::Clean)),
            );
            push(
                MenuItem::action_enabled(2, "管理员深度清理", false, deep_enabled),
                Some(Action::Clean(Operation::Elevated)),
            );
            push(MenuItem::Separator, None);
            push(MenuItem::section("主题与外观"), None);
            for (i, theme) in WidgetTheme::ALL.into_iter().enumerate() {
                push(
                    MenuItem::action(10 + i, theme.label(), theme == self.config.theme),
                    Some(Action::SetTheme(theme)),
                );
            }
            push(MenuItem::Separator, None);
            push(
                MenuItem::action(30, "恢复默认大小", false),
                Some(Action::ResetSize),
            );
            push(
                MenuItem::action(32, "悬浮窗设置…", false),
                Some(Action::OpenSettings),
            );
            push(MenuItem::danger(31, "关闭悬浮窗"), Some(Action::Close));
        } else {
            push(MenuItem::section("悬浮窗控制"), None);
            push(
                MenuItem::action(
                    1,
                    if self.config.collapsed {
                        "展开悬浮窗"
                    } else {
                        "折叠为胶囊"
                    },
                    false,
                ),
                Some(Action::Fold),
            );
            push(MenuItem::Separator, None);
            push(MenuItem::section("琉璃主题"), None);
            for (i, theme) in WidgetTheme::ALL.into_iter().enumerate() {
                push(
                    MenuItem::action(10 + i, theme.label(), theme == self.config.theme),
                    Some(Action::SetTheme(theme)),
                );
            }
            push(MenuItem::Separator, None);
            push(
                MenuItem::action(30, "恢复默认大小", false),
                Some(Action::ResetSize),
            );
            push(
                MenuItem::action(32, "悬浮窗设置…", false),
                Some(Action::OpenSettings),
            );
            push(MenuItem::danger(31, "关闭悬浮窗"), Some(Action::Close));
        }

        self.hover.target = 0.;
        self.resize_cursor(false);
        self.dirty = true;
        let mut screen_pt = cursor;
        loop {
            let outcome = show_liuli_context_menu(
                hwnd,
                screen_pt,
                &items,
                light,
                pure_black,
                &self.app_cfg,
                &self.wallpaper_palette,
            )?;
            EVENTS.with_borrow_mut(Vec::clear);
            self.pressed = None;
            self.drag = None;
            match outcome {
                MenuOutcome::ReopenAt(next_pt) => {
                    screen_pt = next_pt;
                    continue;
                }
                MenuOutcome::Dismissed => return Ok(true),
                MenuOutcome::Selected(selected_id) => {
                    let mut action_iter = actions.into_iter();
                    for item in &items {
                        if let MenuItem::Action { id, .. } = item {
                            if let Some(action) = action_iter.next() {
                                if *id == selected_id {
                                    return self.invoke(action);
                                }
                            }
                        }
                    }
                    return Ok(true);
                }
            }
        }
    }

    fn event(&mut self, event: Event) -> Result<bool> {
        match event {
            Event::Move(point) => self.move_pointer(point)?,
            Event::Leave => {
                self.tracking = false;
                self.hover.target = 0.;
                if self.cleaner.is_some() && self.drag.is_none() {
                    self.resize_cursor(false);
                }
            }
            Event::Down(point) => self.press(point),
            Event::Double(point) => {
                if self.cleaner.is_some() {
                    return Ok(true);
                }
                let point = self.point(point);
                if point.1 <= HEADER && self.hit(point).is_none() {
                    return self.invoke(Action::Fold);
                }
                // The second click on a control is intentionally ignored.
            }
            Event::Up(point) => {
                if self.drag.as_ref().is_some_and(|drag| drag.active)
                    || self.cleaner.is_some() && self.drag.is_some()
                {
                    self.move_pointer(point)?;
                }
                let click = self.release();
                let _ = unsafe { ReleaseCapture() };
                if click {
                    self.recoil.value = self.recoil.value.max(0.7);
                    return self.invoke(Action::Clean(Operation::Clean));
                }
                let hit = self.hit(self.point(point));
                if let Some(action) = self.pressed.take().filter(|pressed| Some(*pressed) == hit) {
                    return self.invoke(action);
                }
            }
            Event::Context(cursor) => return self.context_menu(cursor),
            Event::MenuMove(hwnd, point) => {
                if let Some(menu) = self.menu.as_mut().filter(|menu| menu.window.0 == hwnd) {
                    let hovered = menu.hit(point);
                    if hovered != menu.hovered {
                        menu.hovered = hovered;
                        menu.draw(&self.config)?;
                    }
                }
            }
            Event::MenuPaint(hwnd) => {
                if let Some(menu) = self.menu.as_ref().filter(|menu| menu.window.0 == hwnd) {
                    menu.draw(&self.config)?;
                }
            }
            Event::MenuPick(hwnd, point) => {
                if let Some(menu) = self.menu.as_ref().filter(|menu| menu.window.0 == hwnd) {
                    let action = menu.hit(point);
                    self.menu = None;
                    if let Some(action) = action {
                        return self.invoke(action);
                    }
                }
            }
            Event::MenuDismiss(hwnd) => {
                if self.menu.as_ref().is_some_and(|menu| menu.window.0 == hwnd) {
                    self.menu = None;
                }
            }
            Event::Scroll(delta) if self.cleaner.is_none() && !self.config.collapsed => {
                let visible_height = self.physical_size.1 as f32 / scale(self.dpi);
                let footer = if self.status.is_some() { 26. } else { 8. };
                let max =
                    (self.plugin.nodes.len() as f32 * ROW + 70. + footer - visible_height).max(0.);
                self.scroll = (self.scroll - f32::from(delta) * ROW / 120.).clamp(0., max);
                self.dirty = true;
            }
            Event::Scroll(_) => {}
            Event::Rescan => return self.invoke(Action::Clean(Operation::Scan)),
            Event::Save => self.save(),
            Event::Repaint => self.dirty = true,
            Event::Ready => {
                if let Some(cleaner) = &mut self.cleaner {
                    self.dirty |= cleaner.receive(self.window.0);
                }
            }
            Event::CaptureLost => {
                self.release();
                self.pressed = None;
            }
            Event::Dpi(dpi, rect) if dpi != 0 && dpi != self.dpi => {
                self.dpi = dpi;
                if self.cleaner.is_some() {
                    let cursor = POINT {
                        x: rect.left,
                        y: rect.top,
                    };
                    let size = pixels((self.idle_width.value, self.idle_height.value), dpi);
                    self.idle_anchor = fit(self.idle_anchor, work_area(cursor).0, size, 0);
                } else {
                    self.move_window(POINT {
                        x: rect.left,
                        y: rect.top,
                    })?;
                }
                if let Some(drag) = &mut self.drag {
                    let mut cursor = POINT::default();
                    if unsafe { GetCursorPos(&mut cursor) }.is_ok() {
                        let anchor = if self.cleaner.is_some() {
                            self.idle_anchor
                        } else {
                            self.position
                        };
                        drag.offset = POINT {
                            x: cursor.x - anchor.x,
                            y: cursor.y - anchor.y,
                        };
                    }
                }
                self.init_graphics()?;
                self.dirty = true;
            }
            Event::Dpi(..) => {}
            Event::DisplaysChanged => {
                self.menu = None;
                if self.cleaner.is_some() {
                    self.idle_anchor = fit(
                        self.idle_anchor,
                        work_area(self.idle_anchor).0,
                        pixels((self.idle_width.value, self.idle_height.value), self.dpi),
                        0,
                    );
                }
                self.dirty = true;
            }
            Event::Close => {
                if self.closing {
                    return Ok(false);
                }
                self.closing = true;
                self.lifecycle_spring.target = 0.0;
                if let Some(p) = &mut self.painter {
                    p.release_gpu_backdrop();
                }
                self.dirty = true;
                return Ok(true);
            }
        }
        Ok(true)
    }
}

impl Drop for Widget {
    fn drop(&mut self) {
        if self.remember_fold_position {
            self.config.x = Some(self.position.x);
            self.config.y = Some(self.position.y);
            self.position_dirty = true;
        }
        if self.position_dirty {
            self.save();
        }
    }
}

const MENU_DP: (f32, f32) = (192., 198.);
const MENU_RADIUS: f32 = 16.;
const MENU_CLASS: PCWSTR = w!("XzIsland.Native.Widget.Menu");

fn menu_placement(cursor: POINT, work: RECT, dpi: u32) -> (POINT, (i32, i32)) {
    let (width, height) = pixels(MENU_DP, dpi);
    let size = (
        width.min((work.right - work.left).max(1)),
        height.min((work.bottom - work.top).max(1)),
    );
    let offset = (8. * scale(dpi)).round() as i32;
    let position = POINT {
        x: if cursor.x + offset + size.0 <= work.right {
            cursor.x + offset
        } else {
            cursor.x - offset - size.0
        },
        y: if cursor.y + offset + size.1 <= work.bottom {
            cursor.y + offset
        } else {
            cursor.y - offset - size.1
        },
    };
    (fit(position, work, size, 0), size)
}

fn menu_entries(width: f32, height: f32) -> [Hit; 9] {
    let (sx, sy) = (width / MENU_DP.0, height / MENU_DP.1);
    std::array::from_fn(|index| {
        if index < WidgetTheme::ALL.len() {
            return Hit(
                Rect::xywh((10. + 35. * index as f32) * sx, 9. * sy, 32. * sx, 30. * sy),
                Action::SetTheme(WidgetTheme::ALL[index]),
            );
        }
        let (top, action) = [
            (48., Action::Pin),
            (82., Action::Clean(Operation::Elevated)),
            (116., Action::ResetSize),
            (157., Action::Close),
        ][index - WidgetTheme::ALL.len()];
        Hit(Rect::xywh(10. * sx, top * sy, 172. * sx, 33. * sy), action)
    })
}

fn menu_hit(entries: &[Hit], point: (f32, f32)) -> Option<Action> {
    entries
        .iter()
        .find_map(|Hit(rect, action)| rect.contains(point.0, point.1).then_some(*action))
}

unsafe extern "system" fn menu_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let point = POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    };
    let event = match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut paint = PAINTSTRUCT::default();
            unsafe {
                BeginPaint(hwnd, &mut paint);
                let _ = EndPaint(hwnd, &paint);
            }
            Event::MenuPaint(hwnd)
        }
        WM_MOUSEMOVE => Event::MenuMove(hwnd, point),
        WM_LBUTTONDOWN => {
            let mut client = RECT::default();
            if unsafe { GetClientRect(hwnd, &mut client) }.is_ok()
                && (0..client.right).contains(&point.x)
                && (0..client.bottom).contains(&point.y)
            {
                return LRESULT(0);
            }
            Event::MenuDismiss(hwnd)
        }
        WM_LBUTTONUP => Event::MenuPick(hwnd, point),
        WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_CLOSE | WM_CAPTURECHANGED | WM_DPICHANGED => {
            Event::MenuDismiss(hwnd)
        }
        WM_ACTIVATE if wp.0 as u16 == WA_INACTIVE as u16 => Event::MenuDismiss(hwnd),
        WM_KEYDOWN if wp.0 == VK_ESCAPE.0 as usize => Event::MenuDismiss(hwnd),
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    };
    EVENTS.with_borrow_mut(|events| events.push(event));
    LRESULT(0)
}

struct MenuPopup {
    graphics: Graphics,
    window: Window,
    bounds: Rect,
    entries: [Hit; 9],
    dpi: u32,
    deep_enabled: bool,
    hovered: Option<Action>,
}

#[allow(dead_code)]
impl MenuPopup {
    fn new(
        owner: HWND,
        cursor: POINT,
        config: &WidgetInstanceConfig,
        deep_enabled: bool,
    ) -> Result<Self> {
        static READY: OnceLock<Result<()>> = OnceLock::new();
        let instance = HINSTANCE(unsafe { GetModuleHandleW(None) }?.0);
        READY
            .get_or_init(|| {
                let class = WNDCLASSW {
                    lpfnWndProc: Some(menu_proc),
                    hInstance: instance,
                    lpszClassName: MENU_CLASS,
                    hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }?,
                    ..Default::default()
                };
                if unsafe { RegisterClassW(&class) } == 0 {
                    return Err(Error::from_win32());
                }
                Ok(())
            })
            .clone()?;
        let (work, dpi) = work_area(cursor);
        let (position, size) = menu_placement(cursor, work, dpi);
        let window = Window(unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP,
                MENU_CLASS,
                w!("XzClean"),
                WS_POPUP,
                position.x,
                position.y,
                size.0,
                size.1,
                owner,
                None,
                instance,
                None,
            )?
        });
        let graphics = Graphics::new(
            window.0,
            size.0 as u32,
            size.1 as u32,
            dpi,
            xz_core::load_config().performance.gpu_preference,
            1.,
            false,
            FontPreset::ModernMix,
            "",
        )?;
        let (width, height) = (size.0 as f32 / scale(dpi), size.1 as f32 / scale(dpi));
        let popup = Self {
            graphics,
            window,
            bounds: Rect::xywh(0., 0., width, height),
            entries: menu_entries(width, height),
            dpi,
            deep_enabled,
            hovered: None,
        };
        popup.draw(config)?;
        unsafe {
            let _ = ShowWindow(popup.window.0, SW_SHOW);
            let _ = SetForegroundWindow(popup.window.0);
            let _ = SetCapture(popup.window.0);
        }
        Ok(popup)
    }

    fn hit(&self, point: POINT) -> Option<Action> {
        let point = (
            point.x as f32 / scale(self.dpi),
            point.y as f32 / scale(self.dpi),
        );
        menu_hit(&self.entries, point)
            .filter(|action| *action != Action::Clean(Operation::Elevated) || self.deep_enabled)
    }

    fn draw(&self, config: &WidgetInstanceConfig) -> Result<()> {
        paint::draw_menu(
            &self.graphics,
            self.bounds,
            &self.entries,
            config,
            self.hovered,
            self.deep_enabled,
        )
    }
}

impl Drop for MenuPopup {
    fn drop(&mut self) {
        unsafe {
            if GetCapture() == self.window.0 {
                let _ = ReleaseCapture();
            }
        }
    }
}

fn plugin_action(
    hwnd: HWND,
    command: &str,
    payload: &str,
) -> std::result::Result<&'static str, String> {
    match command {
        "open_url" => {
            let _ = hwnd;
            let url = validate_public_https_url(payload)?;
            xz_bridges::shell_launch::open_target_detached(&url)
                .map_err(|_| "链接打开失败".to_owned())?;
            Ok("已打开链接")
        }
        "copy_text" => {
            xz_bridges::clipboard::write_clipboard_text(payload)?;
            Ok("已复制到剪贴板")
        }
        _ => Err("此小组件不支持该操作".into()),
    }
}

pub(super) fn run(plugin: PluginCardSnapshot) -> Result<()> {
    let _thread = ThreadContext::enter()?;
    let timer = Timer::new();
    let mut timer_resolution = TimerResolution::default();
    let mut widget = Widget::new(plugin)?;
    let mut last_frame = Instant::now();
    let mut cached_hz = monitor_refresh_hz(widget.position);
    let mut last_hz_check = last_frame;
    let mut last_hz_monitor = monitor_handle_at(widget.position);
    let mut device_recovery_attempts = 0u8;
    loop {
        let mut message = MSG::default();
        // 先排空本帧全部 Win32 消息再合并连续鼠标移动，消除高回报率鼠标拖动抖动
        while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            if message.message == WM_QUIT {
                return Ok(());
            }
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        loop {
            let raw_events = EVENTS.with_borrow_mut(std::mem::take);
            if raw_events.is_empty() {
                break;
            }
            let mut events = Vec::with_capacity(raw_events.len());
            for ev in raw_events {
                if matches!(ev, Event::Move(_)) && matches!(events.last(), Some(Event::Move(_))) {
                    *events.last_mut().unwrap() = ev;
                } else {
                    events.push(ev);
                }
            }
            for event in events {
                if !widget.event(event)? {
                    return Ok(());
                }
            }
        }
        let latest_seq = widget
            .backdrop
            .frame
            .lock()
            .ok()
            .and_then(|f| f.as_ref().map(|frame| frame.seq))
            .unwrap_or(0);
        if latest_seq != 0 && latest_seq != widget.last_backdrop_seq {
            widget.dirty = true;
        }
        let now = Instant::now();
        let desktop_locked = widget.is_desktop_locked();
        if let Some(p) = widget.painter.as_mut() {
            p.set_backdrop_source_mode(if desktop_locked {
                crate::gpu_backdrop::BackdropSourceMode::DesktopWallpaperOnly
            } else {
                crate::gpu_backdrop::BackdropSourceMode::CompositedScreen
            });
        }
        let pure_wallpaper = desktop_locked
            && widget
                .painter
                .as_ref()
                .is_some_and(paint::Painter::is_pure_wallpaper_active);
        let was_frozen = desktop_locked
            && !pure_wallpaper
            && (widget.occluded_by_app
                || widget.occluded_cleared_at.is_some_and(|at| {
                    now.saturating_duration_since(at) < Duration::from_millis(350)
                }));
        let desktop_frozen = if desktop_locked && !pure_wallpaper {
            let widget_rect = widget.actual_physical_rect();
            let frozen_now = widget.refresh_desktop_occlusion(widget_rect, now);
            if frozen_now != was_frozen {
                widget.dirty = true;
                if !frozen_now {
                    widget.active_backdrop_until = Some(now + Duration::from_millis(450));
                }
            }
            frozen_now
        } else {
            widget.occluded_by_app = false;
            widget.occluded_cleared_at = None;
            widget.clean_since = None;
            false
        };
        let live_backdrop_eligible = widget.can_capture && !desktop_frozen;
        if live_backdrop_eligible && widget.drag.as_ref().is_some_and(|drag| drag.active) {
            widget.active_backdrop_until = Some(now + Duration::from_millis(450));
        }
        let backdrop_active = live_backdrop_eligible
            && widget
                .active_backdrop_until
                .is_some_and(|until| now < until);
        let cur_monitor = monitor_handle_at(widget.position);
        let dragging_now = widget.drag.as_ref().is_some_and(|d| d.active);
        if cur_monitor != last_hz_monitor
            || (!dragging_now
                && now.saturating_duration_since(last_hz_check) >= Duration::from_secs(2))
        {
            cached_hz = monitor_refresh_hz(widget.position);
            last_hz_check = now;
            last_hz_monitor = cur_monitor;
        }
        let backdrop_max_fps = widget.app_cfg.performance.backdrop_max_fps;
        if let Some(p) = widget.painter.as_mut() {
            p.set_passive_backdrop_fps(backdrop_max_fps);
        }
        let motion_active = widget.drag.is_some() || widget.animated() || widget.gpu_crossfading;
        let was_active = motion_active || backdrop_active;
        let frame_interval = if motion_active {
            widget_frame_interval_hz(cached_hz)
        } else if backdrop_active {
            backdrop_frame_interval_hz(cached_hz, backdrop_max_fps)
        } else {
            Duration::ZERO
        };
        let elapsed = now - last_frame;
        let poll_due =
            backdrop_active || widget.last_live_poll.elapsed() >= Duration::from_millis(65);
        if !widget.dirty && live_backdrop_eligible && poll_due && elapsed >= frame_interval {
            widget.last_live_poll = now;
            let widget_rect = widget.actual_physical_rect();
            if widget
                .painter
                .as_mut()
                .is_some_and(|p| p.poll_gpu_backdrop(widget_rect))
            {
                widget.dirty = true;
                widget.active_backdrop_until = Some(now + Duration::from_millis(450));
            }
        }
        if elapsed >= frame_interval {
            if widget.dirty || widget.animated() || widget.gpu_crossfading {
                widget.step(elapsed.as_secs_f32().min(0.025), now);
                if let Err(err) = widget.render(now) {
                    if crate::dcomp::is_device_lost_error(&err) && device_recovery_attempts < 3 {
                        device_recovery_attempts += 1;
                        std::thread::sleep(Duration::from_millis(150));
                        if widget.init_graphics().is_ok() {
                            widget.dirty = true;
                            continue;
                        }
                    }
                    return Err(err);
                }
                device_recovery_attempts = 0;
                last_frame = now;
            } else if was_active {
                last_frame = now;
            }
            if widget.closing && widget.lifecycle_spring.value <= 0.04 {
                return Ok(());
            }
        }
        let motion_now = widget.drag.is_some() || widget.animated() || widget.gpu_crossfading;
        let backdrop_now = live_backdrop_eligible
            && widget
                .active_backdrop_until
                .is_some_and(|until| Instant::now() < until);
        let high_rate = motion_now || backdrop_now;
        let wait = if motion_now {
            widget_frame_interval_hz(cached_hz).saturating_sub(last_frame.elapsed())
        } else if backdrop_now {
            backdrop_frame_interval_hz(cached_hz, backdrop_max_fps)
                .saturating_sub(last_frame.elapsed())
        } else if live_backdrop_eligible {
            Duration::from_millis(180)
        } else if widget.can_capture && widget.last_backdrop_seq == 0 {
            Duration::from_millis(80)
        } else if widget.can_capture {
            Duration::from_millis(450)
        } else {
            Duration::MAX
        };
        timer_resolution.set_active(!timer.is_high_res() && high_rate);
        timer.wait(wait, high_rate)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snap_keeps_oversized_or_offscreen_widget_in_the_monitor_work_area() {
        assert_eq!(snap_axis(-410, -400, -100, 16), -400);
        assert_eq!(snap_axis(-112, -400, -100, 16), -100);
        assert_eq!(snap_axis(-117, -400, -100, 16), -117);
        assert_eq!(snap_axis(10, 0, -8, 16), 0);
    }
}

#[cfg(test)]
mod pill_tests {
    use super::*;

    #[test]
    fn pill_radius_tracks_the_short_side_and_caps_large_sizes() {
        assert_eq!(pill_radius(116., 46.), 23.);
        assert_eq!(pill_radius(76., 38.), 19.);
        assert_eq!(pill_radius(76., 200.), 38.);
        assert_eq!(pill_radius(210., 96.), 42.);
    }

    #[test]
    fn widget_dimensions_clamp_in_both_directions() {
        assert_eq!(clamp_widget_size(20., 360.), (76., 220.));
        assert_eq!(clamp_widget_size(800., 12.), (360., 38.));
        assert_eq!(clamp_widget_size(f32::NAN, f32::NAN), DEFAULT_IDLE_CLEANER);
    }

    #[test]
    fn expansion_preserves_center_or_fits_against_monitor_edges() {
        let work = RECT {
            left: -600,
            right: 0,
            top: 0,
            bottom: 420,
        };
        let idle = (116, 46);
        let expanded = (228, 46);
        assert_eq!(
            expanded_position(POINT { x: -300, y: 80 }, work, idle, expanded),
            POINT { x: -356, y: 80 }
        );
        assert_eq!(
            expanded_position(POINT { x: -116, y: 380 }, work, idle, expanded),
            POINT { x: -228, y: 374 }
        );
        assert_eq!(
            expanded_position(POINT { x: -595, y: 15 }, work, idle, expanded),
            POINT { x: -600, y: 15 }
        );
    }

    #[test]
    fn menu_fits_work_area_and_hit_regions_stay_inside() {
        let work = RECT {
            left: -360,
            right: 0,
            top: 40,
            bottom: 300,
        };
        let (origin, size) = menu_placement(POINT { x: -1, y: 299 }, work, 144);
        assert!(origin.x >= work.left && origin.x + size.0 <= work.right);
        assert!(origin.y >= work.top && origin.y + size.1 <= work.bottom);
        let (w, h) = (size.0 as f32 / 1.5, size.1 as f32 / 1.5);
        let entries = menu_entries(w, h);
        for Hit(rect, action) in entries {
            assert!(rect.left >= 0. && rect.right <= w && rect.top >= 0. && rect.bottom <= h);
            assert!(
                menu_hit(
                    &entries,
                    (
                        (rect.left + rect.right) * 0.5,
                        (rect.top + rect.bottom) * 0.5
                    )
                ) == Some(action)
            );
        }
        assert!(menu_hit(&entries, (-1., -1.)).is_none());
    }
}
