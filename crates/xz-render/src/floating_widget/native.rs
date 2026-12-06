use super::WIDGET_TITLE_PREFIX;
use crate::{
    dcomp::Graphics,
    geometry::Rect,
    window::{ThreadContext, Timer},
};
use std::{
    cell::RefCell,
    sync::OnceLock,
    time::{Duration, Instant},
};
use windows::{
    core::{w, Error, Result, HRESULT, PCWSTR},
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{Dwm::*, Gdi::*},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            Input::KeyboardAndMouse::{
                ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE,
            },
            Shell::ShellExecuteW,
            WindowsAndMessaging::*,
        },
    },
};
use xz_core::{
    load_widget_config, save_widget_config, validate_public_https_url, FontPreset,
    PluginCardSnapshot, SpringChannel, UiNode, WidgetInstanceConfig, WidgetTheme,
};

#[path = "cleaner.rs"]
mod cleaner;
#[path = "paint.rs"]
mod paint;

use cleaner::{Cleaner, Operation};
use paint::{Painter, ThemeColors};

const CLASS: PCWSTR = w!("XzIsland.Native.Widget");
const FRAME: Duration = Duration::from_nanos(1_000_000_000 / 240);
const RESCAN: usize = 1;
const SAVE_POSITION: usize = 2;
const WM_MOUSELEAVE: u32 = 0x02A3;
const WORK_READY: u32 = WM_APP + 1;
const COMPACT: (f32, f32) = (188., 44.);
const HEADER: f32 = 42.;
const ROW: f32 = 25.;

#[repr(C)]
struct Margins {
    left: i32,
    right: i32,
    top: i32,
    bottom: i32,
}

#[link(name = "dwmapi")]
extern "system" {
    fn DwmExtendFrameIntoClientArea(hwnd: HWND, margins: *const Margins) -> HRESULT;
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    NextTheme,
    SetTheme(WidgetTheme),
    Pin,
    Fold,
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
    Context,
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
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let point = || POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    };
    let event = match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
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
        WM_CONTEXTMENU => Event::Context,
        WM_MOUSEWHEEL => Event::Scroll((wp.0 >> 16) as i16),
        WM_TIMER if wp.0 == RESCAN => Event::Rescan,
        WM_TIMER if wp.0 == SAVE_POSITION => Event::Save,
        WM_CAPTURECHANGED => Event::CaptureLost,
        WM_DPICHANGED => Event::Dpi(wp.0 as u16 as u32, unsafe { *(lp.0 as *const RECT) }),
        WM_DISPLAYCHANGE | WM_SETTINGCHANGE => Event::DisplaysChanged,
        WORK_READY => Event::Ready,
        WM_KEYDOWN if wp.0 == VK_ESCAPE.0 as usize => Event::Close,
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
        let mut style = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        if pinned {
            style |= WS_EX_TOPMOST;
        }
        let title = wide(title);
        unsafe {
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
            )
            .map(Self)
        }
    }

    fn backdrop(&self, theme: WidgetTheme) -> bool {
        let set = |attribute, value: i32| unsafe {
            DwmSetWindowAttribute(
                self.0,
                attribute,
                (&value as *const i32).cast(),
                size_of::<i32>() as u32,
            )
        };
        let _ = set(
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            i32::from(theme != WidgetTheme::LiquidGlassLight),
        );
        let _ = set(DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE as i32);
        let _ = set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND.0);
        set(DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_TRANSIENTWINDOW.0).is_ok()
            && unsafe {
                DwmExtendFrameIntoClientArea(
                    self.0,
                    &Margins {
                        left: -1,
                        right: -1,
                        top: -1,
                        bottom: -1,
                    },
                )
            }
            .is_ok()
    }

    fn shape(&self, size: (i32, i32), diameter: i32) {
        unsafe {
            let region = CreateRoundRectRgn(0, 0, size.0 + 1, size.1 + 1, diameter, diameter);
            // The system owns the region only after successful installation.
            if !region.is_invalid() && SetWindowRgn(self.0, region, false) == 0 {
                let _ = DeleteObject(region);
            }
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.0) };
        EVENTS.with_borrow_mut(Vec::clear);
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

fn dimensions(plugin: &PluginCardSnapshot, cleaner: bool) -> (f32, f32) {
    let surface = &plugin.manifest.surfaces.floating_widget;
    let dimension = |value: f32, default: f32, min: f32| {
        if value.is_finite() {
            value.clamp(min, 640.)
        } else {
            default
        }
    };
    if cleaner {
        (300., 176.)
    } else {
        (
            dimension(surface.width, 300., 200.),
            dimension(surface.height, 176., 132.),
        )
    }
}

struct Drag {
    offset: POINT,
    from: POINT,
    active: bool,
}

struct Widget {
    painter: Option<Painter>,
    window: Window,
    plugin: PluginCardSnapshot,
    config: WidgetInstanceConfig,
    cleaner: Option<Cleaner>,
    size: (f32, f32),
    dpi: u32,
    position: POINT,
    physical_size: (i32, i32),
    corner_diameter: i32,
    morph: SpringChannel,
    recoil: SpringChannel,
    hover: SpringChannel,
    theme_blend: SpringChannel,
    previous_colors: ThemeColors,
    acrylic: bool,
    dirty: bool,
    tracking: bool,
    position_dirty: bool,
    remember_fold_position: bool,
    pointer: Option<(f32, f32)>,
    pressed: Option<Action>,
    drag: Option<Drag>,
    hits: Vec<Hit>,
    scroll: f32,
    status: Option<String>,
}

impl Widget {
    fn new(plugin: PluginCardSnapshot) -> Result<Self> {
        let config = load_widget_config(&plugin.manifest.id);
        let cleaner = Cleaner::new(&plugin);
        let size = dimensions(&plugin, cleaner.is_some());
        let (work, dpi) = work_area(POINT {
            x: config.x.unwrap_or(0),
            y: config.y.unwrap_or(0),
        });
        let physical_size = pixels(if config.collapsed { COMPACT } else { size }, dpi);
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
        let acrylic = window.backdrop(config.theme);
        let previous_colors = ThemeColors::from_theme(config.theme);
        // Opening settles on the saved shape without moving the saved anchor.
        let mut morph = SpringChannel::new(if config.collapsed { -0.12 } else { 0.73 });
        morph.target = if config.collapsed { 0. } else { 1. };
        let mut widget = Self {
            painter: None,
            window,
            plugin,
            config,
            cleaner,
            size,
            dpi,
            position,
            physical_size,
            corner_diameter: 0,
            morph,
            recoil: SpringChannel::new(0.),
            hover: SpringChannel::new(0.),
            theme_blend: SpringChannel::new(1.),
            previous_colors,
            acrylic,
            dirty: true,
            tracking: false,
            position_dirty: false,
            remember_fold_position: false,
            pointer: None,
            pressed: None,
            drag: None,
            hits: Vec::new(),
            scroll: 0.,
            status: None,
        };
        widget.init_graphics()?;
        widget.render(Instant::now())?;
        unsafe {
            let _ = ShowWindow(widget.window.0, SW_SHOWNOACTIVATE);
        }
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
        let capacity = pixels((self.size.0 * 1.15, self.size.1 * 1.15), self.dpi);
        let config = xz_core::load_config();
        let graphics = Graphics::new(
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
        self.painter = Some(Painter::new(graphics)?);
        Ok(())
    }

    fn colors(&self) -> ThemeColors {
        self.previous_colors.mix(
            ThemeColors::from_theme(self.config.theme),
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
        self.config.x = Some(self.position.x);
        self.config.y = Some(self.position.y);
        self.position_dirty = true;
        if unsafe { SetTimer(self.window.0, SAVE_POSITION, 280, None) } == 0 {
            self.save();
        }
    }

    fn resize(&mut self) -> Result<(f32, f32, f32)> {
        let t = self.morph.value.clamp(-0.06, 1.11);
        let nominal = (
            COMPACT.0 + (self.size.0 - COMPACT.0) * t,
            COMPACT.1 + (self.size.1 - COMPACT.1) * t,
        );
        let mut size = pixels(nominal, self.dpi);
        let (work, _) = work_area(self.position);
        size.0 = size.0.min((work.right - work.left).max(1));
        size.1 = size.1.min((work.bottom - work.top).max(1));
        let sc = scale(self.dpi);
        let radius = (20. - 3. * t.clamp(0., 1.)).min(size.1 as f32 / (2. * sc));
        let diameter = (2. * radius * sc).round() as i32;
        if size != self.physical_size || diameter != self.corner_diameter {
            let mut position = self.position;
            if self.drag.is_none() {
                // Keep magnetized right and bottom edges anchored while the shape changes.
                if position.x + self.physical_size.0 == work.right {
                    position.x = work.right - size.0;
                }
                if position.y + self.physical_size.1 == work.bottom {
                    position.y = work.bottom - size.1;
                }
            }
            position = fit(position, work, size, 0);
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
            self.corner_diameter = diameter;
            self.window.shape(size, diameter);
        }
        Ok((size.0 as f32 / sc, size.1 as f32 / sc, radius))
    }

    fn render(&mut self, now: Instant) -> Result<()> {
        let (width, height, radius) = self.resize()?;
        if self.remember_fold_position && !self.morph.is_moving() {
            self.remember_fold_position = false;
            self.remember_position();
        }
        let colors = self.colors();
        let layout = paint::Layout::new(width, height, radius, self.morph.value);
        let Some(mut painter) = self.painter.take() else {
            return Ok(());
        };
        self.hits.clear();
        let result = painter.draw(&layout, self, colors, now);
        self.painter = Some(painter);
        self.dirty = false;
        result
    }

    fn step(&mut self, dt: f32) {
        for (spring, stiffness, damping) in [
            (&mut self.morph, 430., 0.73),
            (&mut self.recoil, 510., 0.58),
            (&mut self.hover, 440., 0.83),
            (&mut self.theme_blend, 265., 0.82),
        ] {
            if spring.is_moving() {
                spring.step_tuned(dt, stiffness, damping);
                self.dirty = true;
            }
        }
        if let Some(cleaner) = &mut self.cleaner {
            self.dirty |= cleaner.step(dt);
        }
    }

    fn animated(&self) -> bool {
        self.morph.is_moving()
            || self.recoil.is_moving()
            || self.hover.is_moving()
            || self.theme_blend.is_moving()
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

    fn move_pointer(&mut self, point: POINT) -> Result<()> {
        let point = self.point(point);
        self.pointer = Some(point);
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
        let mut cursor = POINT::default();
        unsafe {
            GetCursorPos(&mut cursor)?;
        }
        let travel = (cursor.x - drag.from.x)
            .abs()
            .max((cursor.y - drag.from.y).abs());
        if drag.active || travel as f32 >= 3. * scale(self.dpi) {
            drag.active = true;
            let position = fit(
                POINT {
                    x: cursor.x - drag.offset.x,
                    y: cursor.y - drag.offset.y,
                },
                work_area(cursor).0,
                self.physical_size,
                (16. * scale(self.dpi)).round() as i32,
            );
            self.move_window(position)?;
            self.remember_position();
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
                    SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE,
                )?;
            }
            self.position = position;
        }
        Ok(())
    }

    fn press(&mut self, point: POINT) -> Result<()> {
        let point = self.point(point);
        self.pressed = self.hit(point);
        let hwnd = self.window.0;
        if self.pressed.is_some() {
            self.recoil.target = 1.;
            let _ = unsafe { SetCapture(hwnd) };
        } else if point.1 <= HEADER {
            let mut from = POINT::default();
            unsafe {
                GetCursorPos(&mut from)?;
            }
            self.drag = Some(Drag {
                offset: POINT {
                    x: from.x - self.position.x,
                    y: from.y - self.position.y,
                },
                from,
                active: false,
            });
            // A background window loses capture when the pointer leaves its bounds.
            unsafe {
                let _ = SetForegroundWindow(hwnd);
                let _ = SetCapture(hwnd);
            }
        }
        Ok(())
    }

    fn release(&mut self) {
        if self.drag.take().is_some_and(|drag| drag.active) {
            self.remember_position();
        }
        self.recoil.target = 0.;
    }

    fn set_theme(&mut self, theme: WidgetTheme) {
        if self.config.theme != theme {
            self.previous_colors = self.colors();
            self.config.theme = theme;
            self.theme_blend = SpringChannel::new(0.);
            self.theme_blend.target = 1.;
            self.acrylic = self.window.backdrop(theme);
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
                let pinned = !self.config.always_on_top;
                unsafe {
                    SetWindowPos(
                        hwnd,
                        if pinned { HWND_TOPMOST } else { HWND_NOTOPMOST },
                        0,
                        0,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                    )?;
                }
                self.config.always_on_top = pinned;
                self.save();
            }
            Action::Fold => {
                self.config.collapsed = !self.config.collapsed;
                self.morph.target = if self.config.collapsed { 0. } else { 1. };
                self.remember_fold_position = true;
                self.save();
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

    fn context_menu(&mut self) -> Result<bool> {
        let hwnd = self.window.0;
        let menu = Menu::new()?;
        let mut entries = vec![
            (
                if self.config.collapsed {
                    "展开"
                } else {
                    "折叠为胶囊"
                },
                Action::Fold,
                false,
            ),
            ("始终置顶", Action::Pin, self.config.always_on_top),
        ];
        for theme in WidgetTheme::ALL {
            entries.push((
                theme.label(),
                Action::SetTheme(theme),
                theme == self.config.theme,
            ));
        }
        if let Some(cleaner) = &self.cleaner {
            if cleaner.can_scan() {
                entries.push(("重新扫描", Action::Clean(Operation::Scan), false));
            }
            if cleaner.can_deep_clean() {
                entries.push(("深度提权清理…", Action::Clean(Operation::Elevated), false));
            }
        }
        entries.push(("关闭悬浮窗", Action::Close, false));
        for (i, (label, _, checked)) in entries.iter().enumerate() {
            menu.append(i + 1, label, *checked)?;
        }
        let mut point = POINT::default();
        unsafe {
            GetCursorPos(&mut point)?;
        }
        let selected = unsafe {
            // The menu itself needs foreground input to dismiss on clicks elsewhere.
            let _ = SetForegroundWindow(hwnd);
            let item = TrackPopupMenu(
                menu.0,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                point.x,
                point.y,
                0,
                hwnd,
                None,
            )
            .0 as usize;
            let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
            item
        };
        self.hover.target = 0.;
        self.dirty = true;
        if let Some((_, action, _)) = selected.checked_sub(1).and_then(|index| entries.get(index)) {
            return self.invoke(*action);
        }
        Ok(true)
    }

    fn event(&mut self, event: Event) -> Result<bool> {
        match event {
            Event::Move(point) => self.move_pointer(point)?,
            Event::Leave => {
                self.tracking = false;
                self.hover.target = 0.;
            }
            Event::Down(point) => self.press(point)?,
            Event::Double(point) => {
                let point = self.point(point);
                if point.1 <= HEADER && self.hit(point).is_none() {
                    return self.invoke(Action::Fold);
                }
                // The second click on a control is intentionally ignored.
            }
            Event::Up(point) => {
                self.release();
                let _ = unsafe { ReleaseCapture() };
                let hit = self.hit(self.point(point));
                if let Some(action) = self.pressed.take().filter(|pressed| Some(*pressed) == hit) {
                    return self.invoke(action);
                }
            }
            Event::Context => return self.context_menu(),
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
                    self.dirty |= cleaner.receive();
                }
            }
            Event::CaptureLost => {
                self.release();
                self.pressed = None;
            }
            Event::Dpi(dpi, rect) if dpi != 0 && dpi != self.dpi => {
                self.dpi = dpi;
                self.move_window(POINT {
                    x: rect.left,
                    y: rect.top,
                })?;
                if let Some(drag) = &mut self.drag {
                    let mut cursor = POINT::default();
                    unsafe {
                        GetCursorPos(&mut cursor)?;
                    }
                    drag.offset = POINT {
                        x: cursor.x - self.position.x,
                        y: cursor.y - self.position.y,
                    };
                }
                self.corner_diameter = 0;
                self.init_graphics()?;
                self.dirty = true;
            }
            Event::Dpi(..) => {}
            Event::DisplaysChanged => {
                self.corner_diameter = 0;
                self.dirty = true;
            }
            Event::Close => return Ok(false),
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

struct Menu(HMENU);

impl Menu {
    fn new() -> Result<Self> {
        unsafe { CreatePopupMenu().map(Self) }
    }

    fn append(&self, id: usize, label: &str, checked: bool) -> Result<()> {
        let label = wide(label);
        let state = if checked { MF_CHECKED } else { MF_UNCHECKED };
        unsafe { AppendMenuW(self.0, MF_STRING | state, id, PCWSTR(label.as_ptr())) }
    }
}

impl Drop for Menu {
    fn drop(&mut self) {
        let _ = unsafe { DestroyMenu(self.0) };
    }
}

fn plugin_action(
    hwnd: HWND,
    command: &str,
    payload: &str,
) -> std::result::Result<&'static str, String> {
    match command {
        "open_url" => {
            let url = validate_public_https_url(payload)?;
            let url = wide(&url);
            let result = unsafe {
                ShellExecuteW(
                    hwnd,
                    w!("open"),
                    PCWSTR(url.as_ptr()),
                    None,
                    None,
                    SW_SHOWNORMAL,
                )
            };
            if result.0.addr() <= 32 {
                return Err("链接打开失败".into());
            }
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
    let mut widget = Widget::new(plugin)?;
    let mut last_frame = Instant::now();
    loop {
        let mut message = MSG::default();
        loop {
            let got_message =
                unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool();
            if got_message {
                if message.message == WM_QUIT {
                    return Ok(());
                }
                unsafe {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
            // PeekMessage can dispatch sent messages even when there is no queued message.
            let events = EVENTS.with_borrow_mut(std::mem::take);
            let had_events = !events.is_empty();
            for event in events {
                if !widget.event(event)? {
                    return Ok(());
                }
            }
            if !got_message && !had_events {
                break;
            }
        }
        let now = Instant::now();
        let elapsed = now - last_frame;
        if elapsed >= FRAME && (widget.dirty || widget.animated()) {
            widget.step(elapsed.as_secs_f32().min(0.025));
            widget.render(now)?;
            last_frame = now;
        }
        let needs_frame = widget.dirty || widget.animated();
        let wait = if needs_frame {
            FRAME
                .saturating_sub(last_frame.elapsed())
                .max(Duration::from_micros(50))
        } else {
            Duration::MAX
        };
        timer.wait(wait, needs_frame)?;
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
