use crate::{
    backdrop::{exclude_from_capture, BackdropFrame, BackdropWorker, LuminanceTracker, ScreenRect},
    dcomp::{Graphics, SHELL_FEATHER_MARGIN},
    geometry::{horizontal_edges, point_in_tilted_notch, Rect},
    island_edit::{
        adjust_divider_weights, DividerDrag, EditLayer, EditState, EditTarget, ResizeDrag,
    },
    ole_dnd::{self, OleDropEvent, OleDropGuard, WM_OLE_DND_NOTIFY},
    renderer::{
        self, center, home_modules_or_legacy, Action, DrawOutputs, EditFrame, Frame, Hit, Slot,
        SlotVisual, VolumeScrubFrame,
    },
    tray_popup::{self, Popup},
    NotchCallbacks, RenderWakeup, SharedPlugins,
};
use std::{
    cell::{Cell, RefCell},
    hash::{DefaultHasher, Hash, Hasher},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicI32, AtomicIsize, Ordering},
        OnceLock,
    },
    time::{Duration, Instant},
};
use windows::{
    core::{w, Error, Result, HRESULT, PCWSTR},
    Win32::{
        Foundation::{
            CloseHandle, E_FAIL, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, POINT,
            RPC_E_CHANGED_MODE, WAIT_FAILED, WPARAM,
        },
        Graphics::Gdi::*,
        Media::{timeBeginPeriod, timeEndPeriod},
        System::{
            Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_MULTITHREADED},
            LibraryLoader::GetModuleHandleW,
            Ole::{OleInitialize, OleUninitialize},
            Threading::{
                CreateWaitableTimerExW, SetWaitableTimer, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS,
            },
        },
        UI::{
            HiDpi::{
                GetDpiForMonitor, SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT,
                DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, MDT_EFFECTIVE_DPI,
            },
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, GetCapture, ReleaseCapture, SetCapture, VIRTUAL_KEY, VK_ESCAPE,
                VK_LEFT, VK_RIGHT,
            },
            Shell::{
                DragAcceptFiles, DragFinish, DragQueryFileW, SHOpenFolderAndSelectItems,
                SHParseDisplayName, HDROP,
            },
            WindowsAndMessaging::*,
        },
    },
};
use xz_bridges::{
    clipboard::write_clipboard_text, environment, notifications::probe_notifications,
    system::apply_audio_command, AudioCommand, MediaCommand, SharedRuntime,
};
use xz_core::{
    clamp_module_weight, AppConfig, ClockTimezone, DisplayConfig, FrameBudget, FramePacer, HudKind,
    IslandStyle, MonitorStrategy, NotchAnimator, NotchGeometry, NotchState, NotchTab,
    RuntimeSnapshot, ShelfItem, SpringChannel, ThemeMode, WorkbenchView,
};

#[cfg(not(test))]
const CLASS: PCWSTR = w!("XzIsland.Native.Notch");
#[cfg(test)]
const CLASS: PCWSTR = w!("XzIsland.Native.Notch.Test");
const DISPLAY_CHECK: Duration = Duration::from_millis(300);
const DORMANT_POLL: Duration = Duration::from_millis(60);
const OPEN_POLL: Duration = Duration::from_millis(16);
const SHOW_TRAY_MENU: u32 = WM_APP + 1;
const BROWSER_WHEEL_WAKE: u32 = WM_APP + 2;
const REDRAW_WAKE: u32 = WM_APP + 3;
const GLOW_BREATH: Duration = Duration::from_millis(1200);

enum Event {
    Wake(RenderWakeup),
    Display,
    Wheel(i16, i32, i32),
    BrowserWheelWake(i16),
    RightClick(i32, i32),
    MiddleClick(i32, i32),
    Down(i32, i32, Instant),
    Click(i32, i32),
    Move(i32, i32, Instant),
    Release(i32, i32, Instant),
    KeyDown(VIRTUAL_KEY),
    RawKeyDown(u16),
    Char(u16),
    ImeComp(String),
    ImeEnd,
    Deactivate,
    Cancel,
    DropFiles(Vec<PathBuf>),
}

static WHEEL_HOOK_ACTIVE: AtomicBool = AtomicBool::new(false);
static WHEEL_HOOK_HWND: AtomicIsize = AtomicIsize::new(0);
static WHEEL_HOOK_LEFT: AtomicI32 = AtomicI32::new(0);
static WHEEL_HOOK_TOP: AtomicI32 = AtomicI32::new(0);
static WHEEL_HOOK_RIGHT: AtomicI32 = AtomicI32::new(0);
static WHEEL_HOOK_BOTTOM: AtomicI32 = AtomicI32::new(0);

unsafe extern "system" fn browser_wheel_hook_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code == HC_ACTION as i32
        && wparam.0 as u32 == WM_MOUSEWHEEL
        && WHEEL_HOOK_ACTIVE.load(Ordering::Relaxed)
    {
        let info = &*(lparam.0 as *const MSLLHOOKSTRUCT);
        let delta = ((info.mouseData >> 16) as u16) as i16;
        if delta < 0
            && info.pt.x >= WHEEL_HOOK_LEFT.load(Ordering::Relaxed)
            && info.pt.x <= WHEEL_HOOK_RIGHT.load(Ordering::Relaxed)
            && info.pt.y >= WHEEL_HOOK_TOP.load(Ordering::Relaxed)
            && info.pt.y <= WHEEL_HOOK_BOTTOM.load(Ordering::Relaxed)
        {
            let raw_hwnd = WHEEL_HOOK_HWND.load(Ordering::Relaxed);
            if raw_hwnd != 0 {
                let _ = PostMessageW(
                    HWND(raw_hwnd as *mut _),
                    BROWSER_WHEEL_WAKE,
                    WPARAM(delta as u16 as usize),
                    LPARAM(0),
                );
                return LRESULT(1);
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

#[derive(Default)]
struct BrowserWheelHook {
    handle: Option<HHOOK>,
}

impl BrowserWheelHook {
    fn sync(&mut self, hwnd: HWND, active: bool, rect: [i32; 4]) {
        if !active {
            WHEEL_HOOK_ACTIVE.store(false, Ordering::Release);
            if let Some(handle) = self.handle.take() {
                let _ = unsafe { UnhookWindowsHookEx(handle) };
            }
            return;
        }
        WHEEL_HOOK_LEFT.store(rect[0], Ordering::Relaxed);
        WHEEL_HOOK_TOP.store(rect[1], Ordering::Relaxed);
        WHEEL_HOOK_RIGHT.store(rect[2], Ordering::Relaxed);
        WHEEL_HOOK_BOTTOM.store(rect[3], Ordering::Relaxed);
        WHEEL_HOOK_HWND.store(hwnd.0 as isize, Ordering::Relaxed);
        if self.handle.is_none() {
            if let Ok(handle) =
                unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(browser_wheel_hook_proc), None, 0) }
            {
                self.handle = Some(handle);
            }
        }
        WHEEL_HOOK_ACTIVE.store(self.handle.is_some(), Ordering::Release);
    }
}

impl Drop for BrowserWheelHook {
    fn drop(&mut self) {
        WHEEL_HOOK_ACTIVE.store(false, Ordering::Release);
        if let Some(handle) = self.handle.take() {
            let _ = unsafe { UnhookWindowsHookEx(handle) };
        }
    }
}

fn should_block_dormant_pointer_input(s: &RuntimeSnapshot, browser_at_notch: bool) -> bool {
    let p = &s.config.personalization;
    if p.island_style != IslandStyle::Notch || s.state != NotchState::Dormant || p.peek_pinned {
        return false;
    }
    s.fullscreen_active || (s.config.display.browser_smart_guard && browser_at_notch)
}

fn should_passthrough_for_browser(
    hidden: bool,
    paused: bool,
    style: IslandStyle,
    state: NotchState,
    peek_pinned: bool,
    browser_smart_guard: bool,
    browser_at_notch: bool,
) -> bool {
    !hidden
        && !paused
        && style == IslandStyle::Notch
        && state == NotchState::Dormant
        && !peek_pinned
        && browser_smart_guard
        && browser_at_notch
}

#[allow(clippy::too_many_arguments)]
fn should_lift_passthrough_for_file_drag(
    enable_file_shelf: bool,
    hidden: bool,
    paused: bool,
    has_tracker: bool,
    browser_notch_passthrough: bool,
    fullscreen_active: bool,
    left_drag_from_below_top: bool,
    y: f32,
    x: f32,
    center: f32,
    half_width: f32,
) -> bool {
    enable_file_shelf
        && !hidden
        && !paused
        && !has_tracker
        && !browser_notch_passthrough
        && !fullscreen_active
        && left_drag_from_below_top
        && (0. ..=52.).contains(&y)
        && (x - center).abs() <= half_width + 44.
}

fn browser_wheel_wake_rect(pos: Placement, shape: &Shape) -> [i32; 4] {
    let scale = pos.scale();
    let ear = shape.geom.ear_radius.max(0.);
    let left = pos.x + ((shape.bounds.left - ear - 8.).max(0.) * scale).floor() as i32;
    let right = pos.x + (((shape.bounds.right + ear + 8.) * scale).ceil() as i32).min(pos.width);
    let top = pos.y;
    let bottom = pos.y + ((shape.bounds.bottom + 10.).max(24.) * scale).ceil() as i32;
    [left, top, right.max(left + 1), bottom.max(top + 1)]
}

fn notch_overlap_rect(pos: Placement, notch_width_dp: f32) -> [i32; 4] {
    let scale = pos.scale();
    let half_px = ((notch_width_dp * 0.5).max(40.) * scale).ceil() as i32;
    let cx = pos.x + pos.width / 2;
    let top = pos.y;
    let bottom = pos.y + (24. * scale).ceil() as i32;
    [cx - half_px, top, cx + half_px, bottom]
}

thread_local! {
    static EVENTS: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
    static HIT_SHAPE: RefCell<Option<(Placement, Shape)>> = const { RefCell::new(None) };
    static PASSTHROUGH_ACTIVE: Cell<bool> = const { Cell::new(true) };
    static ISLAND_IME_ACTIVE: Cell<bool> = const { Cell::new(false) };
    static ISLAND_IME_CARET_PX: Cell<(i32, i32)> = const { Cell::new((48, 224)) };
    static ISLAND_AI_INPUT_RECT_PX: Cell<[i32; 4]> = const { Cell::new([0; 4]) };
}

#[cfg(test)]
static PRESENT_COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn messages() -> &'static [u32; 4] {
    static IDS: OnceLock<[u32; 4]> = OnceLock::new();
    IDS.get_or_init(|| {
        [
            w!("XzIsland.ReloadConfig"),
            w!("XzIsland.ReloadPlugins"),
            w!("XzIsland.ToggleVisibility"),
            w!("XzIsland.Shutdown"),
        ]
        .map(|name| unsafe { RegisterWindowMessageW(name) })
    })
}

pub(crate) fn post(command: RenderWakeup) -> Result<()> {
    let id = messages()[match command {
        RenderWakeup::ReloadConfig => 0,
        RenderWakeup::ReloadPlugins => 1,
        RenderWakeup::ToggleVisibility => 2,
        RenderWakeup::Shutdown => 3,
        RenderWakeup::ReloadNotifications => unsafe {
            let msg = xz_bridges::notifications::notifications_changed_window_message();
            let hwnd = FindWindowW(CLASS, PCWSTR::null())?;
            return PostMessageW(hwnd, msg, WPARAM(0), LPARAM(0));
        },
        RenderWakeup::Redraw => unsafe {
            let hwnd = FindWindowW(CLASS, PCWSTR::null())?;
            return PostMessageW(hwnd, REDRAW_WAKE, WPARAM(0), LPARAM(0));
        },
        RenderWakeup::ShowTrayMenu(x, y) => unsafe {
            let hwnd = FindWindowW(CLASS, PCWSTR::null())?;
            return PostMessageW(hwnd, SHOW_TRAY_MENU, WPARAM(x as usize), LPARAM(y as isize));
        },
    }];
    if id == 0 {
        return Err(Error::from_win32());
    }
    unsafe {
        let hwnd = FindWindowW(CLASS, PCWSTR::null())?;
        PostMessageW(hwnd, id, WPARAM(0), LPARAM(0))
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let queue = |event| EVENTS.with_borrow_mut(|events| events.push(event));
    let coords = || ((lp.0 as i16) as i32, ((lp.0 >> 16) as i16) as i32);
    match message {
        SHOW_TRAY_MENU => {
            queue(Event::Wake(RenderWakeup::ShowTrayMenu(
                wp.0 as i32,
                lp.0 as i32,
            )));
            LRESULT(0)
        }
        REDRAW_WAKE => {
            queue(Event::Wake(RenderWakeup::Redraw));
            LRESULT(0)
        }
        BROWSER_WHEEL_WAKE => {
            queue(Event::BrowserWheelWake((wp.0 as u16) as i16));
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEACTIVATE => {
            let hit_ai_input = ISLAND_AI_INPUT_RECT_PX
                .with(|r| crate::ime_input::cursor_in_client_rect_px(hwnd, r.get()));
            if ISLAND_IME_ACTIVE.with(Cell::get) || hit_ai_input {
                if hit_ai_input {
                    ISLAND_IME_ACTIVE.with(|flag| flag.set(true));
                    crate::ime_input::force_focus_window_for_ime(hwnd);
                }
                LRESULT(MA_ACTIVATE as isize)
            } else {
                LRESULT(MA_NOACTIVATE as isize)
            }
        }
        WM_NCHITTEST => {
            if PASSTHROUGH_ACTIVE.with(Cell::get) {
                return LRESULT(HTTRANSPARENT as isize);
            }
            let (x, y) = coords();
            let inside = HIT_SHAPE.with_borrow(|shape| {
                shape.as_ref().is_some_and(|(placement, shape)| {
                    let (x, y) = placement.local(POINT { x, y });
                    shape.contains(x, y)
                })
            });
            LRESULT(if inside {
                HTCLIENT as isize
            } else {
                HTTRANSPARENT as isize
            })
        }
        WM_LBUTTONDOWN => {
            let (x, y) = coords();
            unsafe { SetCapture(hwnd) };
            queue(Event::Down(x, y, Instant::now()));
            LRESULT(0)
        }
        WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
            let (x, y) = coords();
            queue(if message == WM_RBUTTONDOWN {
                Event::RightClick(x, y)
            } else {
                Event::MiddleClick(x, y)
            });
            LRESULT(0)
        }
        WM_RBUTTONUP | WM_MBUTTONUP => LRESULT(0),
        WM_MOUSEMOVE if unsafe { GetCapture() } == hwnd => {
            let (x, y) = coords();
            queue(Event::Move(x, y, Instant::now()));
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = coords();
            queue(Event::Release(x, y, Instant::now()));
            if unsafe { GetCapture() } == hwnd {
                let _ = unsafe { ReleaseCapture() };
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED | WM_CANCELMODE => {
            queue(Event::Cancel);
            unsafe { DefWindowProcW(hwnd, message, wp, lp) }
        }
        WM_MOUSEWHEEL => {
            let (x, y) = coords();
            queue(Event::Wheel((wp.0 >> 16) as i16, x, y));
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if ISLAND_IME_ACTIVE.with(Cell::get) {
                queue(Event::RawKeyDown(wp.0 as u16));
                return LRESULT(0);
            }
            if matches!(VIRTUAL_KEY(wp.0 as u16), VK_ESCAPE | VK_LEFT | VK_RIGHT) {
                queue(Event::KeyDown(VIRTUAL_KEY(wp.0 as u16)));
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, message, wp, lp) }
        }
        WM_CHAR if ISLAND_IME_ACTIVE.with(Cell::get) => {
            queue(Event::Char(wp.0 as u16));
            LRESULT(0)
        }
        crate::ime_input::WM_IME_STARTCOMPOSITION if ISLAND_IME_ACTIVE.with(Cell::get) => {
            let (cx, cy) = ISLAND_IME_CARET_PX.with(Cell::get);
            crate::ime_input::position_ime_window(hwnd, cx, cy);
            unsafe { DefWindowProcW(hwnd, message, wp, lp) }
        }
        crate::ime_input::WM_IME_COMPOSITION if ISLAND_IME_ACTIVE.with(Cell::get) => {
            let (cx, cy) = ISLAND_IME_CARET_PX.with(Cell::get);
            crate::ime_input::position_ime_window(hwnd, cx, cy);
            let comp = crate::ime_input::read_ime_composition(hwnd);
            queue(Event::ImeComp(comp));
            unsafe { DefWindowProcW(hwnd, message, wp, lp) }
        }
        crate::ime_input::WM_IME_ENDCOMPOSITION if ISLAND_IME_ACTIVE.with(Cell::get) => {
            queue(Event::ImeEnd);
            unsafe { DefWindowProcW(hwnd, message, wp, lp) }
        }
        WM_ACTIVATE if (wp.0 & 0xFFFF) == 0 && ISLAND_IME_ACTIVE.with(Cell::get) => {
            queue(Event::Deactivate);
            unsafe { DefWindowProcW(hwnd, message, wp, lp) }
        }
        WM_DROPFILES => {
            queue(Event::DropFiles(dropped_paths(HDROP(wp.0 as *mut _))));
            LRESULT(0)
        }
        WM_OLE_DND_NOTIFY => LRESULT(0),
        WM_DPICHANGED | WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
            queue(Event::Display);
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => {
            if message >= 0xC000 {
                let notif_msg = xz_bridges::notifications::notifications_changed_window_message();
                if notif_msg != 0 && message == notif_msg {
                    queue(Event::Wake(RenderWakeup::ReloadNotifications));
                    return LRESULT(0);
                }
                let widgets_msg = crate::widget_host::widgets_changed_message();
                if widgets_msg != 0 && message == widgets_msg {
                    queue(Event::Wake(RenderWakeup::ReloadPlugins));
                    return LRESULT(0);
                }
                if let Some(index) = messages().iter().position(|id| *id == message) {
                    queue(Event::Wake(
                        [
                            RenderWakeup::ReloadConfig,
                            RenderWakeup::ReloadPlugins,
                            RenderWakeup::ToggleVisibility,
                            RenderWakeup::Shutdown,
                        ][index],
                    ));
                    return LRESULT(0);
                }
            }
            unsafe { DefWindowProcW(hwnd, message, wp, lp) }
        }
    }
}

fn dropped_paths(drop: HDROP) -> Vec<PathBuf> {
    use std::os::windows::ffi::OsStringExt;

    struct DropHandle(HDROP);
    impl Drop for DropHandle {
        fn drop(&mut self) {
            unsafe { DragFinish(self.0) };
        }
    }
    let handle = DropHandle(drop);
    (0..unsafe { DragQueryFileW(handle.0, u32::MAX, None) }.min(xz_core::SHELF_LIMIT as u32))
        .filter_map(|index| {
            let len = unsafe { DragQueryFileW(handle.0, index, None) } as usize;
            if !(1..=32767).contains(&len) {
                return None;
            }
            let mut wide = vec![0; len + 1];
            let read = unsafe { DragQueryFileW(handle.0, index, Some(&mut wide)) } as usize;
            (read == len).then(|| PathBuf::from(std::ffi::OsString::from_wide(&wide[..len])))
        })
        .collect()
}

pub(crate) struct Shape {
    bounds: Rect,
    geom: NotchGeometry,
    tilt: f32,
}

impl Shape {
    fn contains(&self, x: f32, y: f32) -> bool {
        point_in_tilted_notch(x, y, self.bounds, &self.geom, self.tilt)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Placement {
    monitor: HMONITOR,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    dpi: u32,
    refresh: u32,
    max_notch_width: f32,
}

impl Placement {
    fn select(
        s: &RuntimeSnapshot,
        cursor: POINT,
        previous: Option<Self>,
        force_geometry: bool,
    ) -> Result<Self> {
        unsafe {
            let nearest = || MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
            let monitor = match s.config.display.monitor_strategy {
                MonitorStrategy::Primary => {
                    MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY)
                }
                MonitorStrategy::ActiveCursor
                    if s.state != NotchState::Dormant && !force_geometry =>
                {
                    previous.map_or_else(nearest, |pos| pos.monitor)
                }
                MonitorStrategy::ActiveCursor => nearest(),
            };
            if let Some(pos) = previous.filter(|pos| pos.monitor == monitor && !force_geometry) {
                return Ok(pos);
            }
            Self::for_monitor(s, monitor).or_else(|_| Self::for_monitor(s, nearest()))
        }
    }

    fn for_monitor(s: &RuntimeSnapshot, monitor: HMONITOR) -> Result<Self> {
        unsafe {
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            if !GetMonitorInfoW(monitor, &mut info.monitorInfo).as_bool() {
                return Err(Error::from_win32());
            }
            let mut dpi = 96;
            if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut 0).is_err() {
                dpi = 96;
            }
            let mut mode = DEVMODEW {
                dmSize: size_of::<DEVMODEW>() as u16,
                ..Default::default()
            };
            let refresh = if EnumDisplaySettingsW(
                PCWSTR(info.szDevice.as_ptr()),
                ENUM_CURRENT_SETTINGS,
                &mut mode,
            )
            .as_bool()
                && mode.dmDisplayFrequency > 1
            {
                mode.dmDisplayFrequency.clamp(30, 360)
            } else {
                environment::primary_monitor_refresh_hz()
            };
            let p = &s.config.personalization;
            let rect = info.monitorInfo.rcMonitor;
            let scale = dpi as f32 / 96.;
            let width = (((p.island_width + 2. * p.ear_radius + 32.) * scale).ceil() as i32)
                .clamp(1, (rect.right - rect.left).max(1));
            let height = (((p.expanded_height * 1.05 + 30.) * scale).ceil() as i32)
                .clamp(1, (rect.bottom - rect.top).max(1));
            Ok(Self {
                monitor,
                x: rect.left + (rect.right - rect.left - width) / 2,
                y: rect.top,
                width,
                height,
                dpi: dpi.max(1),
                refresh,
                max_notch_width: (width as f32 / scale
                    - 2. * (p.ear_radius.max(8.) + SHELL_FEATHER_MARGIN))
                    .max(1.),
            })
        }
    }

    fn scale(self) -> f32 {
        self.dpi as f32 / 96.
    }

    fn local(self, cursor: POINT) -> (f32, f32) {
        (
            (cursor.x - self.x) as f32 / self.scale(),
            (cursor.y - self.y) as f32 / self.scale(),
        )
    }

    fn screen_rect(self) -> ScreenRect {
        ScreenRect {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
    }

    fn shape(self, animator: &NotchAnimator, motion: bool, drag_stretch: f32) -> Shape {
        let mut geom = animator.current();
        let tilt = if motion {
            geom.height +=
                animator.pull_y.value.clamp(0., 4.) - animator.press_recoil.value.clamp(-3., 3.);
            2.5 * animator.tilt_x.value.clamp(-1., 1.)
        } else {
            0.
        };
        let host_w = self.width as f32 / self.scale();
        geom.width = geom.width.min(self.max_notch_width);
        let host_h = self.height as f32 / self.scale();
        geom.top_offset = geom.top_offset.min((host_h - 1.).max(0.));
        geom.height = (geom.height + drag_stretch).clamp(1., (host_h - geom.top_offset).max(1.));
        let bounds = Rect::xywh(
            (host_w - geom.width) / 2.,
            geom.top_offset,
            geom.width,
            geom.height,
        );
        Shape { bounds, geom, tilt }
    }
}

struct Host {
    hwnd: HWND,
    instance: HINSTANCE,
}

impl Host {
    fn create(position: Placement) -> Result<Self> {
        unsafe {
            let instance = HINSTANCE(GetModuleHandleW(PCWSTR::null())?.0);
            let class = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: instance,
                lpszClassName: CLASS,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                return Err(Error::from_win32());
            }
            let create = CreateWindowExW(
                WS_EX_NOACTIVATE
                    | WS_EX_TOOLWINDOW
                    | WS_EX_TOPMOST
                    | WS_EX_NOREDIRECTIONBITMAP
                    | WS_EX_LAYERED
                    | WS_EX_TRANSPARENT,
                CLASS,
                w!("XzIsland"),
                WS_POPUP,
                position.x,
                position.y,
                position.width,
                position.height,
                None,
                None,
                instance,
                None,
            );
            if create.is_err() {
                let _ = UnregisterClassW(CLASS, instance);
            }
            create.map(|hwnd| Self { hwnd, instance })
        }
    }

    fn move_to(&self, pos: Placement) -> Result<()> {
        unsafe {
            SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                pos.x,
                pos.y,
                pos.width,
                pos.height,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            )
        }
    }

    fn set_keyboard_focus(&self, enable: bool, force_refocus: bool) {
        let was = ISLAND_IME_ACTIVE.with(Cell::get);
        ISLAND_IME_ACTIVE.with(|flag| flag.set(enable));
        if enable {
            if !was || force_refocus {
                crate::ime_input::force_focus_window_for_ime(self.hwnd);
            }
        } else {
            crate::ime_input::restore_noactivate_style(self.hwnd);
        }
    }

    fn passthrough(&self, enable: bool) {
        PASSTHROUGH_ACTIVE.with(|flag| flag.set(enable));
        unsafe {
            let style = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            let layered = WS_EX_LAYERED.0 as isize;
            let transparent = WS_EX_TRANSPARENT.0 as isize;
            // Win32 requires WS_EX_LAYERED paired with WS_EX_TRANSPARENT for true
            // cross-process mouse click-through (e.g. clicking browser tabs behind notch).
            let updated = if enable {
                style | layered | transparent
            } else {
                (style | layered) & !transparent
            };
            if style != updated {
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, updated);
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND::default(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE
                        | SWP_NOSIZE
                        | SWP_NOZORDER
                        | SWP_NOACTIVATE
                        | SWP_NOOWNERZORDER
                        | SWP_FRAMECHANGED,
                );
            }
        }
    }

    fn show(&self, visible: bool) {
        let _ = unsafe { ShowWindow(self.hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE }) };
    }

    fn is_visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd).as_bool() }
    }

    fn raise_topmost(&self) {
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            );
        }
    }

    fn region(&self, position: Placement, shape: &Shape) {
        // Pad the native window region for paint. Shape::contains still tests only the shell.
        let scale = position.scale();
        let pad = (SHELL_FEATHER_MARGIN * scale).ceil() as i32;
        let start_y = ((shape.bounds.top * scale).floor() as i32 - pad).max(0);
        let end_y = ((shape.bounds.bottom * scale).ceil() as i32 + pad).min(position.height);
        let mut polygon = Vec::with_capacity((end_y - start_y).max(0) as usize * 4);
        for left_side in [true, false] {
            let mut previous = None;
            for i in start_y..end_y {
                let row = if left_side {
                    i
                } else {
                    end_y - 1 - (i - start_y)
                };
                let (left, right) = region_row_span(position, shape, row, pad);
                let x = if left_side { left } else { right };
                if previous != Some(x) {
                    let y = if left_side { row } else { row + 1 };
                    if let Some(x) = previous {
                        polygon.push(POINT { x, y });
                    }
                    polygon.push(POINT { x, y });
                    previous = Some(x);
                }
            }
            if let Some(x) = previous {
                polygon.push(POINT {
                    x,
                    y: if left_side { end_y } else { start_y },
                });
            }
        }
        unsafe {
            let region = CreatePolygonRgn(&polygon, WINDING);
            if !region.is_invalid() && SetWindowRgn(self.hwnd, region, false) == 0 {
                let _ = DeleteObject(region);
            }
        }
    }
}

pub(crate) fn region_row_span(
    position: Placement,
    shape: &Shape,
    row: i32,
    pad: i32,
) -> (i32, i32) {
    let scale = position.scale();
    let (left, right) = [row - pad, row, row + pad]
        .into_iter()
        .map(|r| {
            horizontal_edges(
                shape.bounds,
                &shape.geom,
                (r as f32 / scale).clamp(shape.bounds.top, shape.bounds.bottom),
                shape.tilt,
            )
        })
        .fold(
            (f32::INFINITY, f32::NEG_INFINITY),
            |(left, right), (l, r)| (left.min(l), right.max(r)),
        );
    (
        ((left * scale).floor() as i32 - pad).clamp(0, position.width),
        ((right * scale).ceil() as i32 + pad).clamp(0, position.width),
    )
}

impl Drop for Host {
    fn drop(&mut self) {
        unsafe {
            if IsWindow(self.hwnd).as_bool() {
                let _ = DestroyWindow(self.hwnd);
            }
            let _ = UnregisterClassW(CLASS, self.instance);
        }
        HIT_SHAPE.with_borrow_mut(|shape| *shape = None);
    }
}

pub(crate) struct ThreadContext {
    dpi: DPI_AWARENESS_CONTEXT,
    uninitialize: bool,
    ole: bool,
}

impl ThreadContext {
    pub(crate) fn enter() -> Result<Self> {
        unsafe {
            let com = CoInitializeEx(None, COINIT_MULTITHREADED);
            if com != RPC_E_CHANGED_MODE {
                com.ok()?;
            }
            Ok(Self {
                dpi: SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2),
                uninitialize: com.is_ok(),
                ole: false,
            })
        }
    }

    pub(crate) fn enter_ole() -> Result<Self> {
        unsafe {
            let initialized = match OleInitialize(None) {
                Ok(()) => true,
                Err(ref e) if e.code() == RPC_E_CHANGED_MODE => false,
                Err(e) => return Err(e),
            };
            Ok(Self {
                dpi: SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2),
                uninitialize: initialized,
                ole: initialized,
            })
        }
    }
}

impl Drop for ThreadContext {
    fn drop(&mut self) {
        unsafe {
            if !self.dpi.is_invalid() {
                SetThreadDpiAwarenessContext(self.dpi);
            }
            if self.uninitialize {
                if self.ole {
                    OleUninitialize();
                } else {
                    CoUninitialize();
                }
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct TimerResolution(bool);

impl TimerResolution {
    pub(crate) fn set_active(&mut self, active: bool) {
        if active && !self.0 {
            self.0 = unsafe { timeBeginPeriod(1) } == 0;
        } else if !active && self.0 {
            unsafe { timeEndPeriod(1) };
            self.0 = false;
        }
    }
}

impl Drop for TimerResolution {
    fn drop(&mut self) {
        self.set_active(false);
    }
}

pub(crate) struct Timer {
    handle: Option<HANDLE>,
    high_res: bool,
}

impl Timer {
    pub(crate) fn new() -> Self {
        let create = |flags| unsafe {
            CreateWaitableTimerExW(None, PCWSTR::null(), flags, TIMER_ALL_ACCESS.0)
        };
        if let Ok(h) = create(CREATE_WAITABLE_TIMER_HIGH_RESOLUTION) {
            Self {
                handle: Some(h),
                high_res: true,
            }
        } else {
            Self {
                handle: create(0).ok(),
                high_res: false,
            }
        }
    }

    pub(crate) fn is_high_res(&self) -> bool {
        self.high_res
    }

    pub(crate) fn wait(&self, delay: Duration, precise: bool) -> Result<()> {
        let ticks = -((delay.as_nanos() / 100).clamp(1, i64::MAX as u128) as i64);
        let signal = self.handle.filter(|handle| {
            precise && unsafe { SetWaitableTimer(*handle, &ticks, 0, None, None, false) }.is_ok()
        });
        let ms = delay
            .as_micros()
            .div_ceil(1000)
            .clamp(1, u128::from(u32::MAX - 1)) as u32;
        let result = unsafe {
            MsgWaitForMultipleObjectsEx(
                signal.as_slice().into(),
                if signal.is_some() || delay == Duration::MAX {
                    u32::MAX
                } else {
                    ms
                },
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            )
        };
        if let Some(handle) = signal {
            let _ = unsafe { windows::Win32::System::Threading::CancelWaitableTimer(handle) };
        }
        if result == WAIT_FAILED {
            Err(Error::from_win32())
        } else {
            Ok(())
        }
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        if let Some(timer) = self.handle {
            let _ = unsafe { CloseHandle(timer) };
        }
    }
}

const LONG_PRESS: Duration = Duration::from_millis(360);
const CLICK_SLOP: f32 = 6.;

struct PressTracker {
    slot: Option<Slot>,
    origin: (f32, f32),
    screen_origin: (i32, i32),
    started_at: Instant,
    pointer: (f32, f32),
    grab: (f32, f32),
    last_swap: Option<(f32, f32)>,
    sampled_at: Instant,
    within_slop: bool,
    within_click_slop: bool,
    dragging: bool,
    tilt: f32,
}

impl PressTracker {
    fn new(slot: Option<Slot>, local: (f32, f32), screen: (i32, i32), now: Instant) -> Self {
        Self {
            slot,
            origin: local,
            screen_origin: screen,
            started_at: now,
            pointer: local,
            grab: (0., 0.),
            last_swap: None,
            sampled_at: now,
            within_slop: true,
            within_click_slop: true,
            dragging: false,
            tilt: 0.,
        }
    }

    fn moved(&mut self, point: (f32, f32), now: Instant) {
        let dt = now
            .saturating_duration_since(self.sampled_at)
            .as_secs_f32()
            .max(0.001);
        self.tilt = ((point.0 - self.pointer.0) / dt * 0.00015).clamp(-0.05, 0.05);
        let dx = point.0 - self.origin.0;
        let dy = point.1 - self.origin.1;
        let slop = if self.slot.is_some() {
            CLICK_SLOP
        } else {
            CLICK_SLOP + 4.
        };
        let within_slop = dx.hypot(dy) < slop;
        self.within_slop &= within_slop;
        self.within_click_slop &= within_slop || dx.abs() < slop && dy.abs() <= 12.;

        self.pointer = point;
        self.sampled_at = now;
    }

    fn update(&mut self, now: Instant) {
        self.dragging |= self.slot.is_some()
            && self.within_slop
            && now.saturating_duration_since(self.started_at) >= LONG_PRESS;
    }

    fn clicks(&self, now: Instant) -> bool {
        if !self.within_click_slop || self.dragging {
            return false;
        }
        // Only slots have a long-press drag gesture; regular buttons (e.g. MarkAllRead)
        // must never silently drop deliberate clicks held slightly over 360ms.
        self.slot.is_none() || now.saturating_duration_since(self.started_at) < LONG_PRESS
    }

    fn scale_target(&self, now: Instant) -> f32 {
        if self.dragging {
            104.5
        } else if self.within_slop {
            100. - 3.5
                * (now.saturating_duration_since(self.started_at).as_secs_f32()
                    / LONG_PRESS.as_secs_f32())
                .min(1.)
        } else {
            100.
        }
    }
}

struct RemovingSlotAnim {
    target: EditTarget,
    rect: Rect,
    spring: SpringChannel,
}

struct SlotMotion {
    x: SpringChannel,
    y: SpringChannel,
    scale: SpringChannel,
    tilt: SpringChannel,
}

impl SlotMotion {
    fn new() -> Self {
        Self {
            x: SpringChannel::new(0.),
            y: SpringChannel::new(0.),
            scale: SpringChannel::new(100.),
            tilt: SpringChannel::new(0.),
        }
    }

    fn channels(&mut self) -> [&mut SpringChannel; 4] {
        [&mut self.x, &mut self.y, &mut self.scale, &mut self.tilt]
    }

    fn moving(&self) -> bool {
        [&self.x, &self.y, &self.scale, &self.tilt]
            .into_iter()
            .any(SpringChannel::is_moving)
    }
}

#[derive(Default)]
struct HoverGuard {
    since: Option<Instant>,
    last_sample: Option<(POINT, Instant)>,
    speed: f32,
    browser_checked: Option<Instant>,
    browser_maximized: bool,
    was_in_top_band: bool,
}

impl HoverGuard {
    fn sample(
        &mut self,
        point: POINT,
        y: f32,
        now: Instant,
        enabled: bool,
        force_check: bool,
        notch_rect: [i32; 4],
    ) {
        if let Some((last, at)) = self.last_sample {
            let elapsed = now.saturating_duration_since(at).as_secs_f32();
            if elapsed >= 0.008 {
                let speed = ((point.x - last.x) as f32).hypot((point.y - last.y) as f32) / elapsed;
                self.speed += (speed - self.speed) * (1. - (-elapsed / 0.04).exp());
                self.last_sample = Some((point, now));
            }
        } else {
            self.last_sample = Some((point, now));
        }
        if !enabled {
            self.browser_maximized = false;
            self.was_in_top_band = false;
            return;
        }
        let in_top_band = (0.0..=96.0).contains(&y);
        let entered_top_band = in_top_band && !self.was_in_top_band;
        self.was_in_top_band = in_top_band;
        if (force_check || entered_top_band || in_top_band)
            && (force_check
                || entered_top_band
                || self.browser_checked.is_none_or(|at| {
                    now.saturating_duration_since(at) >= Duration::from_millis(120)
                }))
        {
            self.browser_checked = Some(now);
            let at_notch = environment::is_foreground_browser_at_notch(Some(notch_rect));
            if self.browser_maximized != at_notch {
                self.since = None;
                self.browser_maximized = at_notch;
            }
        }
    }
}

#[derive(Clone, Copy)]
struct HoverSample {
    left_down: bool,
    center_offset: f32,
    notch_half_width: f32,
    speed: f32,
    browser_maximized: bool,
}

impl HoverSample {
    fn required_dwell(&self, display: &DisplayConfig, hover_delay_ms: u32) -> Option<Duration> {
        if self.left_down
            || self.center_offset.abs()
                > self.notch_half_width * display.hover_trigger_width_ratio.clamp(0.25, 1.0)
            || self.speed > display.max_trigger_speed_px_s
        {
            return None;
        }
        if display.browser_smart_guard && self.browser_maximized {
            return None;
        }
        Some(Duration::from_millis(u64::from(hover_delay_ms)))
    }
}

fn should_trigger_hover(required: Option<Duration>, dwell: Duration) -> bool {
    required.is_some_and(|delay| dwell >= delay)
}

struct MorphDrag {
    origin: (f32, f32),
    style: IslandStyle,
    active: bool,
    dy: f32,
    over_control: bool,
}

impl MorphDrag {
    fn sample(&mut self, local: (f32, f32), slot_dragging: bool) {
        let dx = local.0 - self.origin.0;
        let dy = local.1 - self.origin.1;
        let vertical = dy.abs() > dx.abs() * 1.35;
        let notch_threshold = if self.over_control { 24. } else { 10. };
        self.active |= !slot_dragging
            && match self.style {
                IslandStyle::Notch => dy > notch_threshold && vertical,
                IslandStyle::Capsule => {
                    dy < 0. && (dy < -notch_threshold && vertical || local.1 <= 14.)
                }
            };
        self.dy = dy;
    }

    fn destination(&self, y: f32, released: bool) -> Option<IslandStyle> {
        if !self.active {
            return None;
        }
        match self.style {
            IslandStyle::Notch if released && self.dy >= 38. => Some(IslandStyle::Capsule),
            IslandStyle::Capsule if self.dy < 0. && (y <= 14. || self.dy <= -28. || released) => {
                Some(IslandStyle::Notch)
            }
            _ => None,
        }
    }

    fn pull(&self) -> (f32, f32) {
        match self.style {
            IslandStyle::Notch => {
                let detach = (self.dy / 56.).clamp(0., 0.72);
                (detach, 19. * detach)
            }
            IslandStyle::Capsule => {
                let pull = (-self.dy / 28.).clamp(0., 1.);
                ((1. - pull).powi(2), 5. * pull)
            }
        }
    }
}

#[derive(Clone, Copy)]
enum SurfaceDrag {
    Seek(Rect),
    Audio {
        origin_y: f32,
        scroll: f32,
        row_height: f32,
    },
    Clipboard {
        origin_y: f32,
        scroll: f32,
        moved: bool,
    },
    Plugins {
        origin_y: f32,
        scroll: f32,
        detail: bool,
        moved: bool,
    },
    VolumeScrub {
        anchor_x: f32,
        anchor_y: f32,
        anchor_volume: f32,
        preview_volume: f32,
        started_at: Instant,
        active: bool,
    },
    ShelfDragOut {
        index: usize,
        origin: (f32, f32),
    },
    Workbench,
}

struct Interaction {
    surface_drag: Option<SurfaceDrag>,
    seek_preview: SpringChannel,
    audio_scroll: SpringChannel,
    notifications_scroll: SpringChannel,
    clipboard_scroll: SpringChannel,
    plugin_list_scroll: SpringChannel,
    plugin_detail_scroll: SpringChannel,
    plugin_detail_slide: SpringChannel,
    pomodoro_deadline: Option<Instant>,
    pomodoro_paused: Option<Duration>,
    audio_drag_index: Option<usize>,
    lyric_scroll: SpringChannel,
    lyric_pop: SpringChannel,
    lyric_index: Option<usize>,
    lyric_fx: crate::lyrics_fx::LyricFxState,
    lyric_fx_animating: bool,
    immersive_override: Option<bool>,
    immersive_track: (String, String, String),
    suppress_hover: bool,
    pub lyrics_mode: bool,
    pub audio_pane: bool,
    tab_slide: SpringChannel,
    tab_enter: SpringChannel,
    lyrics_blend: SpringChannel,
    tab_scrub: Option<TabScrub>,
    hover: HoverGuard,
    leave: Option<Instant>,
    left_down: bool,
    right_down: bool,
    page: usize,
    wheel: i32,
    hits: Vec<Hit>,
    tracker: Option<PressTracker>,
    morph: Option<MorphDrag>,
    drag_stretch: SpringChannel,
    slots: [SlotMotion; Slot::COUNT],
    original_order: Option<(
        xz_core::config::PeekBarConfig,
        xz_core::config::HomeLayoutConfig,
    )>,
    drop_target: Option<Slot>,
    hovered_tip: Option<(&'static str, Rect)>,
    press: [SpringChannel; 7],
    click_bounce_rect: Option<Rect>,
    click_bounce: SpringChannel,
    notification_filter: Option<String>,
    plugin_detail_id: Option<String>,
    edit: EditState,
    edit_overlay: SpringChannel,
    edit_overlay_anchor_x: f32,
    edit_overlay_is_add: bool,
    removing_slots: Vec<RemovingSlotAnim>,
    volume_scrub_open: SpringChannel,
    last_volume_scrub: Option<VolumeScrubFrame>,
    widgets_popover: bool,
    widgets_popover_scroll: f32,
    widgets_popover_max_scroll: f32,
    ai_scroll: f32,
    ai_max_scroll: f32,
    ai_input: crate::ime_input::InlineTextBuffer,
    ai_input_focused: bool,
    ai_focus_requested: bool,
    ai_caret_dp: (f32, f32),
    open_widgets: Vec<String>,
    pending_widget_ops: std::collections::HashMap<String, (bool, Instant)>,
    last_widget_probe: Instant,
    otp_active: bool,
    otp_auto_expanded: bool,
    cc_auto_expanded: bool,
    otp_copied_until_ms: u64,
    otp_seen_key: Option<(u64, String)>,
    otp_dismissed_key: Option<(u64, String)>,
    cc_dismissed_text: Option<String>,
    prev_ai_generating: bool,
    sys_cpu_history: [f32; 32],
    sys_gpu_history: [f32; 32],
    sys_history_seeded: bool,
    sys_history_tick: u32,
    sys_subtab: u8,
    sys_subtab_slide: SpringChannel,
    last_sys_sample: Instant,
}

struct TabScrub {
    slots: Vec<(NotchTab, Rect)>,
    dragging: bool,
}

impl TabScrub {
    fn at(hits: &[Hit], (x, y): (f32, f32)) -> Option<Self> {
        if !hits
            .iter()
            .any(|hit| matches!(hit.action, Action::TabScrub) && hit.rect.contains(x, y))
        {
            return None;
        }
        let slots: Vec<_> = hits
            .iter()
            .filter_map(|hit| match hit.action {
                Action::Tab(tab) => Some((tab, hit.rect)),
                _ => None,
            })
            .collect();
        if slots.is_empty() {
            return None;
        }
        Some(Self {
            slots,
            dragging: false,
        })
    }

    fn position(&self, x: f32) -> f32 {
        let boundary = |i: usize| (self.slots[i].1.right + self.slots[i + 1].1.left) * 0.5;
        let last = self.slots.len() - 1;
        let i = (0..last).find(|&i| x < boundary(i)).unwrap_or(last);
        let mid = center(self.slots[i].1).0;
        let edge = if x < mid {
            if i == 0 {
                self.slots[i].1.left
            } else {
                boundary(i - 1)
            }
        } else if i == last {
            self.slots[i].1.right
        } else {
            boundary(i)
        };
        let span = (edge - mid).abs().max(1.);
        (i as f32 + 0.5 * ((x - mid) / span).clamp(-1., 1.)).clamp(0., last as f32)
    }

    fn tab_at(&self, position: f32) -> NotchTab {
        let idx = (position.round() as usize).min(self.slots.len() - 1);
        self.slots[idx].0
    }
}

fn slot_rect(hits: &[Hit], slot: Slot) -> Option<Rect> {
    hits.iter()
        .find_map(|h| matches!(h.action, Action::Slot(s) if s == slot).then_some(h.rect))
}

fn drop_slot(hits: &[Hit], source: Slot, point: (f32, f32)) -> Option<(Slot, Rect, bool)> {
    let (sx, sy) = center(slot_rect(hits, source)?);
    hits.iter().find_map(|hit| {
        let Action::Slot(target) = hit.action else {
            return None;
        };
        if target == source
            || std::mem::discriminant(&target) != std::mem::discriminant(&source)
            || !hit.rect.contains(point.0, point.1)
        {
            return None;
        }
        let (tx, ty) = center(hit.rect);
        let (dx, dy) = (tx - sx, ty - sy);
        let crossed = if dx.abs() >= dy.abs() {
            (point.0 - tx) * dx >= 0.
        } else {
            (point.1 - ty) * dy >= 0.
        };
        Some((target, hit.rect, crossed))
    })
}

fn swap_slots(
    s: &mut RuntimeSnapshot,
    slots: &mut [SlotMotion; Slot::COUNT],
    from: (Slot, Rect),
    to: (Slot, Rect),
    hits: &mut [Hit],
) {
    let p = &mut s.config.personalization;
    match (from.0, to.0) {
        (Slot::Peek(a), Slot::Peek(b)) => {
            if a < p.peek_bar.items.len() && b < p.peek_bar.items.len() {
                let zone_a = p.peek_bar.items[a].zone;
                let zone_b = p.peek_bar.items[b].zone;
                p.peek_bar.items.swap(a, b);
                p.peek_bar.items[a].zone = zone_a;
                p.peek_bar.items[b].zone = zone_b;
            } else {
                return;
            }
        }
        (Slot::Column(a), Slot::Column(b)) => {
            if p.home_layout.modules.is_empty() {
                if a < p.home_layout.columns.len() && b < p.home_layout.columns.len() {
                    p.home_layout.columns.swap(a, b);
                } else {
                    return;
                }
            } else if a < p.home_layout.modules.len() && b < p.home_layout.modules.len() {
                p.home_layout.modules.swap(a, b);
                sync_home_columns(&mut p.home_layout);
            } else {
                return;
            }
        }
        (Slot::Tile(a), Slot::Tile(b))
            if a < p.home_layout.quick_tiles.len() && b < p.home_layout.quick_tiles.len() =>
        {
            p.home_layout.quick_tiles.swap(a, b);
        }
        _ => return,
    }
    let (a, b) = (center(from.1), center(to.1));
    let (mut next_a, mut next_b) = (b, a);
    if let (Slot::Peek(source), Slot::Peek(target)) = (from.0, to.0) {
        let aw = from.1.right - from.1.left;
        let bw = to.1.right - to.1.left;
        let delta = bw - aw;
        next_a.0 += delta * 0.5 * if source < target { 1. } else { -1. };
        next_b.0 += delta * 0.5 * if source < target { 1. } else { -1. };
        let (lo, hi) = (source.min(target), source.max(target));
        for hit in hits.iter_mut() {
            if let Action::Slot(Slot::Peek(i)) = hit.action {
                if (lo + 1..hi).contains(&i) {
                    let shift = if source < target { delta } else { -delta };
                    hit.rect.left += shift;
                    hit.rect.right += shift;
                    slots[Slot::Peek(i).index()].x.value -= shift;
                }
            }
        }
    }
    slots.swap(from.0.index(), to.0.index());
    for (destination, old, new, rect) in [(from.0, b, next_b, to.1), (to.0, a, next_a, from.1)] {
        let channel = &mut slots[destination.index()];
        channel.x.value += old.0 - new.0;
        channel.y.value += old.1 - new.1;
        if let Some(hit) = hits
            .iter_mut()
            .find(|hit| matches!(hit.action, Action::Slot(slot) if slot == destination))
        {
            let (dx, dy) = (new.0 - old.0, new.1 - old.1);
            hit.rect = Rect::xywh(
                rect.left + dx,
                rect.top + dy,
                rect.right - rect.left,
                rect.bottom - rect.top,
            );
        }
    }
    let neighbor = &mut slots[from.0.index()];
    neighbor.scale.target = 100.;
    neighbor.tilt.target = 0.;
}

fn control_index(action: &Action, tiles: &[xz_core::QuickTileKind; 4]) -> Option<usize> {
    use xz_core::QuickTileKind;
    let kind = match action {
        Action::Media(MediaCommand::Previous) => return Some(0),
        Action::Media(MediaCommand::TogglePlayPause) => return Some(1),
        Action::Media(MediaCommand::Next) => return Some(2),
        Action::ToggleHover => QuickTileKind::HoverExpand,
        Action::ToggleClickThrough => QuickTileKind::ClickThrough,
        Action::Mute => QuickTileKind::Mute,
        Action::Focus => QuickTileKind::FocusMode,
        _ => return None,
    };
    tiles.iter().position(|k| *k == kind).map(|i| i + 3)
}

impl Interaction {
    fn new() -> Self {
        Self {
            surface_drag: None,
            seek_preview: SpringChannel::new(0.),
            audio_scroll: SpringChannel::new(0.),
            notifications_scroll: SpringChannel::new(0.),
            clipboard_scroll: SpringChannel::new(0.),
            plugin_list_scroll: SpringChannel::new(0.),
            plugin_detail_scroll: SpringChannel::new(0.),
            plugin_detail_slide: SpringChannel::new(0.),
            pomodoro_deadline: None,
            pomodoro_paused: None,
            audio_drag_index: None,
            lyric_scroll: SpringChannel::new(0.),
            lyric_pop: SpringChannel::new(0.),
            lyric_index: None,
            lyric_fx: crate::lyrics_fx::LyricFxState::default(),
            lyric_fx_animating: false,
            immersive_override: None,
            immersive_track: Default::default(),
            suppress_hover: false,
            lyrics_mode: false,
            audio_pane: false,
            tab_slide: SpringChannel::new(0.),
            tab_enter: SpringChannel::new(100.),
            lyrics_blend: SpringChannel::new(0.),
            tab_scrub: None,
            hover: HoverGuard::default(),
            leave: None,
            left_down: false,
            right_down: false,
            page: 0,
            wheel: 0,
            hits: Vec::new(),
            tracker: None,
            morph: None,
            drag_stretch: SpringChannel::new(0.),
            slots: std::array::from_fn(|_| SlotMotion::new()),
            original_order: None,
            drop_target: None,
            hovered_tip: None,
            press: std::array::from_fn(|_| SpringChannel::new(100.)),
            click_bounce_rect: None,
            click_bounce: SpringChannel::new(100.),
            notification_filter: None,
            plugin_detail_id: None,
            edit: EditState::default(),
            edit_overlay: SpringChannel::new(0.),
            edit_overlay_anchor_x: 280.,
            edit_overlay_is_add: false,
            removing_slots: Vec::new(),
            volume_scrub_open: SpringChannel::new(0.),
            last_volume_scrub: None,
            widgets_popover: false,
            widgets_popover_scroll: 0.0,
            widgets_popover_max_scroll: 420.0,
            ai_scroll: 0.0,
            ai_max_scroll: 0.0,
            ai_input: crate::ime_input::InlineTextBuffer::new("", false, false),
            ai_input_focused: false,
            ai_focus_requested: false,
            ai_caret_dp: (32.0, 224.0),
            open_widgets: Vec::new(),
            pending_widget_ops: std::collections::HashMap::new(),
            last_widget_probe: Instant::now() - Duration::from_secs(2),
            otp_active: false,
            otp_auto_expanded: false,
            cc_auto_expanded: false,
            otp_copied_until_ms: 0,
            otp_seen_key: None,
            otp_dismissed_key: None,
            cc_dismissed_text: None,
            prev_ai_generating: false,
            sys_cpu_history: [0.0; 32],
            sys_gpu_history: [0.0; 32],
            sys_history_seeded: false,
            sys_history_tick: 0,
            sys_subtab: 0,
            sys_subtab_slide: SpringChannel::new(0.0),
            last_sys_sample: Instant::now() - Duration::from_secs(2),
        }
    }

    fn record_sys_history(&mut self, cpu: f32, gpu: f32, now: Instant) -> bool {
        if self.sys_history_seeded
            && now.duration_since(self.last_sys_sample) < Duration::from_millis(650)
        {
            return false;
        }
        let cpu = cpu.clamp(0.0, 100.0);
        let gpu = gpu.clamp(0.0, 100.0);
        if !self.sys_history_seeded {
            self.sys_cpu_history = [cpu; 32];
            self.sys_gpu_history = [gpu; 32];
            self.sys_history_seeded = true;
        } else {
            self.sys_cpu_history.copy_within(1.., 0);
            self.sys_cpu_history[31] = cpu;
            self.sys_gpu_history.copy_within(1.., 0);
            self.sys_gpu_history[31] = gpu;
        }
        self.last_sys_sample = now;
        self.sys_history_tick = self.sys_history_tick.wrapping_add(1);
        true
    }

    fn refresh_open_widgets(&mut self, cards: &[xz_core::PluginCardSnapshot]) -> bool {
        let now = Instant::now();
        self.pending_widget_ops.retain(|_, (_, until)| *until > now);
        let host_open = crate::widget_host::query_host_open_widgets();
        let probe = |id: &str| {
            if let Some((expected, _)) = self.pending_widget_ops.get(id) {
                return *expected;
            }
            if let Some(list) = &host_open {
                if list.iter().any(|item| item == id) {
                    return true;
                }
            }
            if id == crate::mac_dock::MAC_DOCK_WIDGET_ID {
                return environment::is_widget_instance_active(id)
                    || environment::is_window_open_by_suffix("Mac 程序坞");
            }
            environment::is_widget_instance_active(id)
                || environment::is_window_open_by_suffix(&format!("[{id}]"))
        };
        let mut next = Vec::new();
        for id in xz_core::BUILTIN_WIDGET_IDS {
            if probe(id) {
                next.push((*id).to_string());
            }
        }
        for card in cards {
            if card.enabled
                && card.manifest.surfaces.floating_widget.enabled
                && probe(&card.manifest.id)
            {
                next.push(card.manifest.id.clone());
            }
        }
        self.last_widget_probe = now;
        if next != self.open_widgets {
            self.open_widgets = next;
            true
        } else {
            false
        }
    }

    fn record_widget_toggle(&mut self, id: &str, want_open: bool) {
        self.pending_widget_ops.insert(
            id.to_string(),
            (want_open, Instant::now() + Duration::from_millis(1250)),
        );
        if want_open {
            if !self.open_widgets.iter().any(|w| w == id) {
                self.open_widgets.push(id.to_string());
            }
        } else {
            self.open_widgets.retain(|w| w != id);
        }
    }

    fn retract_otp_if_auto(&mut self, s: &mut RuntimeSnapshot, suppress_hover: bool) {
        if self.otp_auto_expanded {
            self.otp_auto_expanded = false;
            if s.state == NotchState::HoverPeek
                && !s.config.personalization.peek_pinned
                && s.config.personalization.island_style == IslandStyle::Notch
            {
                s.state = NotchState::Dormant;
                if suppress_hover {
                    self.suppress_hover = true;
                }
                self.leave = None;
                self.hover.since = None;
                self.hits.clear();
            }
        }
    }

    fn handle_copy_otp(&mut self, s: &mut RuntimeSnapshot, code: &str) -> Effect {
        let effect = copy_otp(s, code);
        if matches!(effect, Effect::Copy(_)) {
            let now_ms = xz_core::unix_time_ms();
            if let Some(hud) = s
                .hud
                .as_mut()
                .filter(|h| h.kind == HudKind::Otp && h.detail == code)
            {
                self.otp_copied_until_ms = now_ms + 600;
                hud.expires_at_ms = now_ms + 650;
                self.otp_seen_key = Some(otp_hud_key(hud));
            }
        }
        effect
    }

    fn handle_dismiss_otp(&mut self, s: &mut RuntimeSnapshot) {
        if s.hud
            .as_ref()
            .is_some_and(|hud| matches!(hud.kind, HudKind::Otp | HudKind::Notice))
        {
            s.hud = None;
        }
        self.otp_copied_until_ms = 0;
        self.otp_active = false;
        self.otp_seen_key = None;
        self.retract_otp_if_auto(s, true);
        self.hits.clear();
    }

    fn handle_open_verify_url(&mut self, s: &mut RuntimeSnapshot, url: &str) -> Effect {
        if s.hud.as_ref().is_some_and(|hud| hud.kind == HudKind::Otp) {
            s.hud = None;
        }
        self.otp_copied_until_ms = 0;
        self.otp_active = false;
        self.otp_seen_key = None;
        self.retract_otp_if_auto(s, true);
        self.hits.clear();
        Effect::OpenUrl(url.to_owned())
    }

    fn exit_edit_mode(&mut self, s: &mut RuntimeSnapshot) {
        if self.edit.active {
            self.edit = EditState::default();
            self.edit_overlay.target = 0.;
            persist_personalization(s);
            self.hits.clear();
        }
    }

    fn trigger_click_bounce(&mut self, rect: Rect) {
        self.click_bounce_rect = Some(rect);
        self.click_bounce.value = 94.5;
        self.click_bounce.target = 100.;
        self.click_bounce.velocity = -180.;
    }

    fn animate_slots(&mut self, now: Instant, dt: f32) {
        for slot in &mut self.slots {
            slot.x.target = 0.;
            slot.y.target = 0.;
            slot.scale.target = 100.;
            slot.tilt.target = 0.;
        }
        if let Some(tracker) = &self.tracker {
            if let Some(slot) = tracker.slot {
                let channel = &mut self.slots[slot.index()];
                channel.scale.target = tracker.scale_target(now);
                if tracker.dragging {
                    if let Some(rect) = slot_rect(&self.hits, slot) {
                        let at = center(rect);
                        channel.x.target = tracker.pointer.0 - tracker.grab.0 - at.0;
                        channel.y.target = tracker.pointer.1 - tracker.grab.1 - at.1;
                    }
                    channel.tilt.target = tracker.tilt
                        * 100.
                        * (1.
                            - now
                                .saturating_duration_since(tracker.sampled_at)
                                .as_secs_f32()
                                * 6.)
                            .max(0.);
                }
            }
        }
        for channel in self.slots.iter_mut().flat_map(SlotMotion::channels) {
            channel.step_tuned(dt, 420., 0.78);
        }
    }

    fn track_drag(&mut self, now: Instant, s: &mut RuntimeSnapshot) -> bool {
        if let Some(SurfaceDrag::VolumeScrub {
            anchor_x,
            anchor_y,
            anchor_volume,
            preview_volume,
            started_at,
            active,
        }) = &mut self.surface_drag
        {
            if !*active && now.saturating_duration_since(*started_at) >= Duration::from_millis(160)
            {
                *active = true;
                self.volume_scrub_open.target = 1.0;
                self.last_volume_scrub = Some(VolumeScrubFrame {
                    anchor_x: *anchor_x,
                    anchor_y: *anchor_y,
                    anchor_volume: *anchor_volume,
                    volume: *preview_volume,
                    open: self.volume_scrub_open.value,
                });
                return true;
            }
            return false;
        }
        let Some(tracker) = &mut self.tracker else {
            return false;
        };
        tracker.update(now);
        let Some(slot) = tracker.slot.filter(|_| tracker.dragging) else {
            return false;
        };
        match slot {
            Slot::Peek(_) => {
                if !self.edit.active {
                    self.edit.active = true;
                    self.edit.entered_at = Some(now);
                    self.edit.add_scroll = 0.0;
                }
                self.edit.layer = Some(EditLayer::Peek);
            }
            Slot::Column(_) => {
                if !self.edit.active {
                    self.edit.active = true;
                    self.edit.entered_at = Some(now);
                    self.edit.add_scroll = 0.0;
                }
                self.edit.layer = Some(EditLayer::Home);
            }
            Slot::Tile(_) => {}
        }
        let candidate = drop_slot(&self.hits, slot, tracker.pointer);
        let target = candidate.map(|(target, _, _)| target);
        let changed = self.drop_target != target;
        self.drop_target = target;
        if let (Some((target, rect, true)), Some(old)) = (candidate, slot_rect(&self.hits, slot)) {
            if tracker.last_swap == Some(tracker.pointer) {
                return changed;
            }
            let p = &s.config.personalization;
            self.original_order
                .get_or_insert_with(|| (p.peek_bar.clone(), p.home_layout.clone()));
            swap_slots(
                s,
                &mut self.slots,
                (slot, old),
                (target, rect),
                &mut self.hits,
            );
            tracker.slot = Some(target);
            tracker.last_swap = Some(tracker.pointer);
            self.drop_target = None;
            return true;
        }
        changed
    }

    fn select_tab(&mut self, s: &mut RuntimeSnapshot, tab: NotchTab) {
        if tab == NotchTab::Workbench && !s.config.toolbox.enable_workbench_tab {
            return;
        }
        if tab == NotchTab::AiChat && !s.config.ai.enabled {
            return;
        }
        let changed_tab = s.active_tab != tab;
        if changed_tab && tab == NotchTab::Clipboard {
            self.clipboard_scroll = SpringChannel::new(0.);
        }
        if changed_tab && tab == NotchTab::Plugins {
            self.plugin_list_scroll = SpringChannel::new(0.);
            self.plugin_detail_scroll = SpringChannel::new(0.);
            self.plugin_detail_id = None;
            self.plugin_detail_slide = SpringChannel::new(0.);
        }
        if tab != NotchTab::Home && self.edit.layer == Some(EditLayer::Home) {
            self.edit = EditState::default();
        }
        if tab != NotchTab::AiChat {
            self.ai_input_focused = false;
            self.ai_input.clear_ime_comp();
        }
        if changed_tab && tab == NotchTab::System {
            xz_bridges::system::wake_system_worker();
        }
        s.active_tab = tab;
        self.page = 0;
        if tab != NotchTab::Home {
            self.audio_pane = false;
            self.lyrics_mode = false;
            self.lyrics_blend.target = 0.;
        }
        if changed_tab {
            self.tab_enter.value = 0.;
            self.tab_enter.target = 100.;
            self.tab_enter.velocity = 220.;
        }
        let idx = renderer::tab_index(
            tab,
            s.config.toolbox.enable_workbench_tab,
            s.config.ai.enabled,
        )
        .unwrap_or(0);
        self.tab_slide.target = idx as f32 * 100.;
    }

    fn tick_toolbox(&mut self, s: &mut RuntimeSnapshot, now: Instant, now_ms: u64) -> bool {
        let mut changed = false;
        if (!s.config.toolbox.enable_workbench_tab && s.active_tab == NotchTab::Workbench)
            || (!s.config.ai.enabled && s.active_tab == NotchTab::AiChat)
        {
            self.select_tab(s, NotchTab::Home);
            self.hits.clear();
            changed = true;
        } else if self.tab_scrub.is_none() {
            if let Some(idx) = renderer::tab_index(
                s.active_tab,
                s.config.toolbox.enable_workbench_tab,
                s.config.ai.enabled,
            ) {
                let want = idx as f32 * 100.;
                if (self.tab_slide.target - want).abs() > 0.5 {
                    self.tab_slide.target = want;
                    changed = true;
                }
            }
        }
        if let Some(deadline) = self.pomodoro_deadline {
            let remaining = deadline.saturating_duration_since(now);
            let seconds = remaining.as_secs() as u32 + u32::from(remaining.subsec_nanos() != 0);
            changed |= s.pomodoro.remaining_sec != seconds;
            s.pomodoro.remaining_sec = seconds;
            if !s.config.toolbox.enable_pomodoro || seconds == 0 {
                self.pomodoro_deadline = None;
                self.pomodoro_paused = (!remaining.is_zero()).then_some(remaining);
                s.pomodoro.running = false;
                if seconds == 0 {
                    s.pomodoro.completed_flash_until_ms = now_ms + 1600;
                }
                changed = true;
            }
        }
        if s.pomodoro.completed_flash_until_ms != 0 && s.pomodoro.completed_flash_until_ms <= now_ms
        {
            s.pomodoro.completed_flash_until_ms = 0;
            changed = true;
        }
        if self.otp_copied_until_ms != 0 && now_ms >= self.otp_copied_until_ms {
            self.otp_copied_until_ms = 0;
            if s.hud.as_ref().is_some_and(|hud| hud.kind == HudKind::Otp) {
                s.hud = None;
                self.otp_active = false;
                self.otp_seen_key = None;
                self.retract_otp_if_auto(s, true);
                changed = true;
            }
        }
        if s.hud.as_ref().is_some_and(|hud| {
            hud.expires_at_ms <= now_ms
                || match hud.kind {
                    HudKind::Otp => !s.config.toolbox.enable_otp_detect,
                    HudKind::Notice => false,
                    HudKind::Volume | HudKind::Brightness => !s.config.toolbox.enable_transient_hud,
                }
        }) {
            let was_priority = s
                .hud
                .as_ref()
                .is_some_and(|hud| matches!(hud.kind, HudKind::Otp | HudKind::Notice));
            s.hud = None;
            if was_priority {
                self.otp_copied_until_ms = 0;
                self.otp_active = false;
                self.otp_seen_key = None;
                self.retract_otp_if_auto(s, false);
            }
            changed = true;
        }
        let otp_now = s
            .hud
            .as_ref()
            .filter(|hud| {
                hud.expires_at_ms > now_ms
                    && match hud.kind {
                        HudKind::Otp => s.config.toolbox.enable_otp_detect,
                        HudKind::Notice => true,
                        _ => false,
                    }
            })
            .map(otp_hud_key);
        self.otp_active = otp_now.is_some();
        if let Some(key) = otp_now {
            if self.otp_seen_key.as_ref() != Some(&key) {
                self.otp_seen_key = Some(key);
                self.otp_copied_until_ms = 0;
                changed = true;
            }
        } else {
            self.otp_seen_key = None;
            self.otp_dismissed_key = None;
        }
        changed
    }

    fn toggle_pomodoro(&mut self, s: &mut RuntimeSnapshot, now: Instant) {
        if let Some(deadline) = self.pomodoro_deadline.take() {
            self.pomodoro_paused = Some(deadline.saturating_duration_since(now));
            s.pomodoro.running = false;
        } else {
            if s.pomodoro.remaining_sec == 0 {
                s.pomodoro.remaining_sec = s.pomodoro.total_sec;
                self.pomodoro_paused = None;
            }
            let duration = self
                .pomodoro_paused
                .take()
                .unwrap_or_else(|| Duration::from_secs(u64::from(s.pomodoro.remaining_sec)));
            self.pomodoro_deadline = Some(now + duration);
            s.pomodoro.running = true;
            s.pomodoro.completed_flash_until_ms = 0;
        }
    }

    fn reset_pomodoro(&mut self, s: &mut RuntimeSnapshot, preset: Option<u16>) {
        self.pomodoro_deadline = None;
        self.pomodoro_paused = None;
        if let Some(min) = preset {
            s.pomodoro.total_sec = u32::from(min.clamp(1, 180)) * 60;
        }
        s.pomodoro.remaining_sec = s.pomodoro.total_sec;
        s.pomodoro.running = false;
        s.pomodoro.completed_flash_until_ms = 0;
    }

    fn select_workbench_view(&mut self, s: &mut RuntimeSnapshot, view: WorkbenchView) {
        if s.config.toolbox.enable_workbench_tab && workbench_view_enabled(s, view) {
            s.workbench_view = view;
            self.hits.clear();
        }
    }

    fn scrub_to(&mut self, s: &mut RuntimeSnapshot, local: (f32, f32)) {
        if let (Some(scrub), Some(press)) = (&mut self.tab_scrub, &self.tracker) {
            scrub.dragging |= (local.0 - press.origin.0).abs() >= 4.5;
            if scrub.dragging {
                let position = scrub.position(local.0);
                let tab = scrub.tab_at(position);
                self.tab_slide.value = position * 100.;
                self.tab_slide.velocity = 0.;
                if tab != s.active_tab {
                    self.select_tab(s, tab);
                }
            }
        }
    }

    fn finish_press(&mut self, s: &mut RuntimeSnapshot) {
        self.surface_drag = None;
        self.audio_drag_index = None;
        self.tab_scrub = None;
        self.tracker = None;
        self.morph = None;
        self.drop_target = None;
        if let Some((peek, home)) = self.original_order.take() {
            let p = &s.config.personalization;
            if peek == p.peek_bar && home == p.home_layout {
                return;
            }
            let next_peek = p.peek_bar.clone();
            let next_home = p.home_layout.clone();
            match xz_core::update_config(|cfg| {
                cfg.personalization.peek_bar = next_peek;
                cfg.personalization.home_layout = next_home;
            }) {
                Ok(_) => environment::broadcast_reload_config(),
                Err(error) => {
                    eprintln!("XzIsland layout save failed: {error}");
                    let p = &mut s.config.personalization;
                    p.peek_bar = peek;
                    p.home_layout = home;
                }
            }
        }
    }

    fn update(
        &mut self,
        s: &RuntimeSnapshot,
        inside: bool,
        mut sample: HoverSample,
        now: Instant,
    ) -> NotchState {
        let left_down = unsafe { GetAsyncKeyState(1) } < 0;
        let right_down = unsafe { GetAsyncKeyState(2) } < 0;
        sample.left_down = left_down;
        let outside_click =
            !inside && ((left_down && !self.left_down) || (right_down && !self.right_down));
        self.left_down = left_down;
        self.right_down = right_down;
        if !inside {
            self.suppress_hover = false;
        }
        if self.tracker.is_some() || self.edit.active {
            if outside_click && self.edit.active {
                self.edit = EditState::default();
                self.edit_overlay.target = 0.;
                persist_personalization(s);
                self.hits.clear();
            } else {
                self.leave = None;
                return s.state;
            }
        }
        let p = &s.config.personalization;
        let cc_live_now = renderer::active_browser_cc(s, renderer::unix_now_ms()).is_some();
        if !cc_live_now
            || self
                .cc_dismissed_text
                .as_deref()
                .is_some_and(|old| old != s.browser_cc.text.trim())
        {
            self.cc_dismissed_text = None;
        }
        let otp_auto_pop_allowed = self.otp_active
            && !s.fullscreen_active
            && !s.toggles.focus_mode
            && self.otp_seen_key != self.otp_dismissed_key;
        let cc_auto_pop_allowed = cc_live_now
            && s.config.browser_cc.auto_pop_dormant_notch
            && !s.fullscreen_active
            && !s.toggles.focus_mode
            && p.island_style == IslandStyle::Notch
            && self.cc_dismissed_text.is_none();
        let shelf_locked = s.state == NotchState::ExpandedPanel
            && s.active_tab == NotchTab::Workbench
            && s.workbench_view == WorkbenchView::FileShelf
            && s.config.toolbox.enable_file_shelf;
        if s.state == NotchState::Dormant {
            self.leave = None;
            self.cc_auto_expanded = false;
            if otp_auto_pop_allowed {
                self.otp_auto_expanded = true;
                self.hover.since = None;
                return NotchState::HoverPeek;
            }
            if cc_auto_pop_allowed {
                self.cc_auto_expanded = true;
                self.hover.since = None;
                return NotchState::HoverPeek;
            }
            if p.peek_pinned && p.island_style == IslandStyle::Notch {
                return NotchState::HoverPeek;
            }
            let required =
                (inside && !self.suppress_hover && s.toggles.hover_expand && !s.toggles.focus_mode)
                    .then(|| sample.required_dwell(&s.config.display, p.hover_delay_ms))
                    .flatten();
            if required.is_none() {
                self.hover.since = None;
            } else if should_trigger_hover(
                required,
                now.saturating_duration_since(*self.hover.since.get_or_insert(now)),
            ) {
                return NotchState::HoverPeek;
            }
        } else if self.otp_active && self.otp_auto_expanded && s.state == NotchState::HoverPeek {
            // 验证码/验证链接自动弹出期间保持展示，直到复制、打开链接、点击 × 或 20s 倒计时结束
            self.leave = None;
            return NotchState::HoverPeek;
        } else if cc_auto_pop_allowed && self.cc_auto_expanded && s.state == NotchState::HoverPeek {
            self.leave = None;
            return NotchState::HoverPeek;
        } else if !inside
            && !match s.state {
                NotchState::HoverPeek => p.peek_pinned,
                NotchState::ExpandedPanel => s.toggles.pinned,
                NotchState::Dormant => false,
            }
        {
            let since = self.leave.get_or_insert(now);
            let timed_out = !shelf_locked
                && now.duration_since(*since)
                    >= Duration::from_millis(u64::from(p.collapse_delay_ms));
            if outside_click || timed_out {
                self.hover.since = None;
                return if p.peek_pinned && p.island_style == IslandStyle::Notch {
                    NotchState::HoverPeek
                } else {
                    NotchState::Dormant
                };
            }
        } else {
            self.leave = None;
        }
        s.state
    }

    fn collapse_to_peek(&mut self, s: &mut RuntimeSnapshot) {
        s.state = NotchState::HoverPeek;
        self.leave = None;
        self.hover.since = None;
        self.hits.clear();
    }

    fn immersive_music(&mut self, s: &RuntimeSnapshot) -> bool {
        let media = &s.media;
        let smart = s.config.personalization.smart_immersive_lyrics
            && media.is_playing
            && xz_core::is_music_player_source(&media.source_app);
        if self.immersive_override.is_some()
            && (!smart
                || (
                    &self.immersive_track.0,
                    &self.immersive_track.1,
                    &self.immersive_track.2,
                ) != (&media.title, &media.artist, &media.source_app))
        {
            self.immersive_override = None;
        }
        smart && self.immersive_override.unwrap_or(true)
    }

    fn update_lyrics(&mut self, s: &RuntimeSnapshot, visible: bool) {
        let (_, lines) = renderer::current_lyrics(s);
        let pos_ms = renderer::lyric_position_ms(s);
        let active = visible
            .then(|| xz_bridges::lyrics::active_lyric_index(lines, pos_ms))
            .flatten();
        if active != self.lyric_index {
            let index = active.unwrap_or_default() as f32;
            if self.lyric_index.is_none() || active.is_none() {
                self.lyric_scroll = SpringChannel::new(index);
            }
            self.lyric_scroll.target = index;
            self.lyric_pop = SpringChannel::new(if active.is_some() { 1. } else { 0. });
            self.lyric_pop.target = 0.;
            self.lyric_index = active;
        }
    }

    fn step_lyric_fx(&mut self, dt: f32, s: &RuntimeSnapshot, visible: bool) {
        let p = &s.config.personalization;
        if !visible {
            self.lyric_fx.clear_effects();
            self.lyric_fx_animating = false;
            return;
        }
        let (_, lines) = renderer::current_lyrics(s);
        let pos_ms = renderer::lyric_position_ms(s);
        let active = xz_bridges::lyrics::active_lyric_index(lines, pos_ms);
        let (clean_title, clean_artist) =
            xz_core::clean_media_metadata(&s.media.title, &s.media.artist, &s.media.source_app);
        let tkey = xz_bridges::lyrics::track_key(&clean_title, &clean_artist);
        self.lyric_fx.step(
            dt,
            &tkey,
            lines,
            active,
            pos_ms,
            s.media.is_playing,
            p.enable_lyric_transition,
            p.lyric_transition_mode,
            p.enable_fluid_ambient_glow,
        );
        let has_words = active
            .and_then(|i| lines.get(i))
            .is_some_and(xz_core::LyricLine::has_word_timings);
        self.lyric_fx_animating = self.lyric_fx.is_animating(
            p.enable_lyric_transition,
            s.media.is_playing,
            has_words,
            p.enable_fluid_ambient_glow,
        );
    }

    fn audio_index_at(&self, local: (f32, f32)) -> Option<usize> {
        self.hits.iter().find_map(|hit| match hit.action {
            Action::AudioOutputIndex(index) if hit.rect.contains(local.0, local.1) => Some(index),
            _ => None,
        })
    }

    fn event(
        &mut self,
        event: Event,
        pos: Placement,
        s: &mut RuntimeSnapshot,
        cards: &[xz_core::PluginCardSnapshot],
    ) -> Effect {
        match event {
            Event::Cancel => self.finish_press(s),
            Event::KeyDown(VK_ESCAPE)
                if self.edit.active
                    || self.widgets_popover
                    || s.state == NotchState::ExpandedPanel =>
            {
                self.finish_press(s);
                if self.edit.active {
                    self.exit_edit_mode(s);
                } else if self.widgets_popover {
                    self.widgets_popover = false;
                    self.hits.clear();
                } else {
                    self.collapse_to_peek(s);
                }
            }
            Event::RawKeyDown(vk) if self.ai_input_focused && !s.ai_generating => {
                match self.ai_input.handle_keydown(vk) {
                    crate::ime_input::TextKeyOutcome::Submit => {
                        let prompt = self.ai_input.text.trim().to_owned();
                        if !prompt.is_empty() && !s.ai_generating {
                            self.ai_input.clear();
                            self.ai_input_focused = false;
                            self.ai_input.clear_ime_comp();
                            self.ai_scroll = 2400.0;
                            return Effect::AiSend(prompt);
                        }
                    }
                    crate::ime_input::TextKeyOutcome::Cancel => {
                        self.ai_input_focused = false;
                        self.ai_input.clear_ime_comp();
                    }
                    crate::ime_input::TextKeyOutcome::Changed
                    | crate::ime_input::TextKeyOutcome::None => {}
                }
                return Effect::None;
            }
            Event::Char(unit) if self.ai_input_focused && !s.ai_generating => {
                self.ai_input.push_utf16_unit(unit);
                return Effect::None;
            }
            Event::ImeComp(comp) if self.ai_input_focused && !s.ai_generating => {
                self.ai_input.set_ime_comp(comp);
                return Effect::None;
            }
            Event::ImeEnd if self.ai_input_focused => {
                self.ai_input.clear_ime_comp();
                return Effect::None;
            }
            Event::Deactivate => {
                self.ai_input_focused = false;
                self.ai_input.clear_ime_comp();
                return Effect::None;
            }
            Event::KeyDown(key @ (VK_LEFT | VK_RIGHT))
                if s.state == NotchState::ExpandedPanel && !self.edit.active =>
            {
                let tabs = renderer::visible_tabs(
                    s.config.toolbox.enable_workbench_tab,
                    s.config.ai.enabled,
                );
                let tab = if let Some(index) = tabs.iter().position(|&tab| tab == s.active_tab) {
                    let offset = if key == VK_LEFT { tabs.len() - 1 } else { 1 };
                    tabs[(index + offset) % tabs.len()]
                } else {
                    NotchTab::Home
                };
                self.select_tab(s, tab);
                self.hits.clear();
            }
            Event::Down(x, y, now) => {
                let local = (x as f32 / pos.scale(), y as f32 / pos.scale());
                if s.state == NotchState::ExpandedPanel && !self.edit.active {
                    let top_hit = self
                        .hits
                        .iter()
                        .rev()
                        .find(|h| h.rect.contains(local.0, local.1))
                        .map(|h| &h.action);
                    let hit_ai_compose =
                        !self.widgets_popover && matches!(top_hit, Some(Action::AiCompose));
                    let hit_ai_send =
                        !self.widgets_popover && matches!(top_hit, Some(Action::AiSend));
                    if hit_ai_compose && !s.ai_generating {
                        self.ai_input_focused = true;
                        self.ai_focus_requested = true;
                        self.ai_input.blink_since = Instant::now();
                    } else if !hit_ai_send && self.ai_input_focused {
                        self.ai_input_focused = false;
                        self.ai_input.clear_ime_comp();
                    }
                }
                if self.edit.active {
                    // 进入编辑态后 300ms 内防长按松手连带误删；之后保持单击即删零阻力
                    let remove_guarded = self.edit.entered_at.is_some_and(|t| {
                        now.saturating_duration_since(t) < Duration::from_millis(300)
                    });
                    if let Some(target) = self.hits.iter().rev().find_map(|hit| match hit.action {
                        Action::EditRemove(target) if hit.rect.contains(local.0, local.1) => {
                            Some(target)
                        }
                        _ => None,
                    }) {
                        if !remove_guarded {
                            self.handle_edit_click(s, &Action::EditRemove(target));
                            self.hits.clear();
                        }
                        return Effect::None;
                    }
                    if let Some(hit) =
                        self.hits.iter().rev().find(|hit| {
                            is_edit_hit(&hit.action) && hit.rect.contains(local.0, local.1)
                        })
                    {
                        match hit.action {
                            Action::EditDivider(layer, left_config_index) => {
                                let initial_weights = collect_layer_weights(s, layer);
                                let left_slot =
                                    active_slot_position(s, layer, left_config_index).unwrap_or(0);
                                self.edit.divider_drag = Some(DividerDrag {
                                    layer,
                                    left_slot,
                                    start_x: local.0,
                                    initial_weights,
                                });
                            }
                            Action::EditResizeEdge(target) => {
                                let initial_width = module_weight(s, target);
                                self.edit.resize_drag = Some(ResizeDrag {
                                    target,
                                    start_x: local.0,
                                    initial_width,
                                });
                            }
                            _ => {}
                        }
                        self.tracker =
                            Some(PressTracker::new(None, local, (x + pos.x, y + pos.y), now));
                        return Effect::None;
                    }
                }
                if s.state == NotchState::ExpandedPanel && !self.edit.active {
                    self.surface_drag = self
                        .hits
                        .iter()
                        .find_map(|hit| {
                            if !hit.rect.contains(local.0, local.1) {
                                return None;
                            }
                            match hit.action {
                                Action::Seek => {
                                    self.seek_preview =
                                        SpringChannel::new(seek_percent(hit.rect, local.0));
                                    Some(SurfaceDrag::Seek(hit.rect))
                                }
                                Action::Mute => {
                                    let anchor_vol = if s.toggles.muted {
                                        0.0
                                    } else {
                                        f32::from(s.system.volume_percent) / 100.0
                                    };
                                    let (cx, _) = center(hit.rect);
                                    Some(SurfaceDrag::VolumeScrub {
                                        anchor_x: cx,
                                        anchor_y: hit.rect.top,
                                        anchor_volume: anchor_vol,
                                        preview_volume: anchor_vol,
                                        started_at: now,
                                        active: false,
                                    })
                                }
                                Action::ShelfOpen(idx) if s.config.toolbox.enable_file_shelf => {
                                    Some(SurfaceDrag::ShelfDragOut {
                                        index: idx,
                                        origin: local,
                                    })
                                }
                                Action::AudioList(row_height) if self.audio_pane => {
                                    Some(SurfaceDrag::Audio {
                                        origin_y: local.1,
                                        scroll: self.audio_scroll.value,
                                        row_height,
                                    })
                                }
                                _ => None,
                            }
                        })
                        .or_else(|| {
                            if local.1 <= 48. {
                                return None;
                            }
                            match s.active_tab {
                                NotchTab::Clipboard => {
                                    self.clipboard_scroll =
                                        SpringChannel::new(self.clipboard_scroll.value);
                                    Some(SurfaceDrag::Clipboard {
                                        origin_y: local.1,
                                        scroll: self.clipboard_scroll.value,
                                        moved: false,
                                    })
                                }
                                NotchTab::Plugins => {
                                    let detail = self.plugin_detail_id.is_some();
                                    if detail && local.1 <= 90. {
                                        return None;
                                    }
                                    let scroll = if detail {
                                        self.plugin_detail_scroll =
                                            SpringChannel::new(self.plugin_detail_scroll.value);
                                        self.plugin_detail_scroll.value
                                    } else {
                                        self.plugin_list_scroll =
                                            SpringChannel::new(self.plugin_list_scroll.value);
                                        self.plugin_list_scroll.value
                                    };
                                    Some(SurfaceDrag::Plugins {
                                        origin_y: local.1,
                                        scroll,
                                        detail,
                                        moved: false,
                                    })
                                }
                                NotchTab::Workbench => Some(SurfaceDrag::Workbench),
                                _ => None,
                            }
                        });
                    if self.surface_drag.is_some() {
                        self.audio_drag_index = self.audio_index_at(local);
                        self.tracker =
                            Some(PressTracker::new(None, local, (x + pos.x, y + pos.y), now));
                        return Effect::None;
                    }
                }
                self.tab_scrub = (s.state == NotchState::ExpandedPanel)
                    .then(|| TabScrub::at(&self.hits, local))
                    .flatten();
                // Tile hits are nested inside their column, so give them first refusal.
                let slot = self
                    .hits
                    .iter()
                    .filter_map(|hit| match hit.action {
                        Action::Slot(slot) if hit.rect.contains(local.0, local.1) => Some(slot),
                        _ => None,
                    })
                    .min_by_key(|slot| !matches!(slot, Slot::Tile(_)));
                let slot = slot.filter(|_| {
                    content_for(s.state, s.config.personalization.island_style)
                        != NotchState::Dormant
                });
                let over_control = self.hits.iter().any(|hit| {
                    !matches!(hit.action, Action::Slot(_) | Action::AudioList(_))
                        && hit.rect.contains(local.0, local.1)
                });
                if over_control {
                    if let Some(hit) = self.hits.iter().find(|hit| {
                        !matches!(hit.action, Action::Slot(_) | Action::AudioList(_))
                            && hit.rect.contains(local.0, local.1)
                    }) {
                        self.trigger_click_bounce(hit.rect);
                    }
                }
                self.morph = Some(MorphDrag {
                    origin: local,
                    style: s.config.personalization.island_style,
                    active: false,
                    dy: 0.,
                    over_control,
                });
                let mut tracker = PressTracker::new(slot, local, (x + pos.x, y + pos.y), now);
                if let Some(rect) = slot.and_then(|slot| slot_rect(&self.hits, slot)) {
                    let at = center(rect);
                    tracker.grab = (local.0 - at.0, local.1 - at.1);
                }
                self.tracker = Some(tracker);
            }
            Event::Move(x, y, now) | Event::Release(x, y, now) => {
                let local = (x as f32 / pos.scale(), y as f32 / pos.scale());
                let released = matches!(event, Event::Release(..));
                if let Some(drag) = self.edit.divider_drag.clone() {
                    let delta_px = local.0 - drag.start_x;
                    let total_px = (pos.width as f32 / pos.scale() - 40.).max(180.);
                    let mut weights = drag.initial_weights.clone();
                    adjust_divider_weights(&mut weights, drag.left_slot, delta_px, total_px);
                    apply_layer_weights(s, drag.layer, &weights);
                    self.hits.clear();
                    if released {
                        self.edit.divider_drag = None;
                        self.finish_press(s);
                        persist_personalization(s);
                    }
                    return Effect::None;
                }
                if let Some(drag) = self.edit.resize_drag {
                    let next_w =
                        clamp_module_weight(drag.initial_width + (local.0 - drag.start_x) / 140.);
                    set_module_weight(s, drag.target, next_w);
                    self.hits.clear();
                    if released {
                        self.edit.resize_drag = None;
                        self.finish_press(s);
                        persist_personalization(s);
                    }
                    return Effect::None;
                }
                if let Some(drag) = self.surface_drag {
                    if let Some(tracker) = &mut self.tracker {
                        tracker.moved(local, now);
                    }
                    let effect = match drag {
                        SurfaceDrag::Seek(rect) => {
                            self.seek_preview.target = seek_percent(rect, local.0);
                            Effect::Media(MediaCommand::Seek(
                                f64::from(self.seek_preview.target / 100.) * s.media.duration_sec,
                            ))
                        }
                        SurfaceDrag::Audio {
                            origin_y,
                            scroll,
                            row_height,
                        } => {
                            self.audio_scroll.target = (scroll + (origin_y - local.1) / row_height)
                                .clamp(0., renderer::max_audio_scroll(s));
                            self.audio_drag_index = self.audio_index_at(local);
                            self.audio_drag_index
                                .and_then(|i| s.audio_outputs.get(i))
                                .map_or(Effect::None, |device| {
                                    Effect::SetOutputDevice(device.id.clone())
                                })
                        }
                        SurfaceDrag::Clipboard {
                            origin_y,
                            scroll,
                            moved,
                        } => {
                            let press = self
                                .tracker
                                .as_ref()
                                .map_or(local, |tracker| tracker.origin);
                            let moved =
                                moved || (local.0 - press.0).hypot(local.1 - origin_y) > 6.0;
                            if moved {
                                self.clipboard_scroll.target = (scroll
                                    + (origin_y - local.1) / renderer::CLIPBOARD_ROW_HEIGHT)
                                    .clamp(0., renderer::max_clipboard_scroll(s));
                                self.surface_drag = Some(SurfaceDrag::Clipboard {
                                    origin_y,
                                    scroll,
                                    moved,
                                });
                            } else if released {
                                let (x, y) = self.tracker.as_ref().map_or((x, y), |tracker| {
                                    (
                                        tracker.screen_origin.0 - pos.x,
                                        tracker.screen_origin.1 - pos.y,
                                    )
                                });
                                self.finish_press(s);
                                return self.event(Event::Click(x, y), pos, s, cards);
                            }
                            Effect::None
                        }
                        SurfaceDrag::Plugins {
                            origin_y,
                            scroll,
                            detail,
                            moved,
                        } => {
                            let press = self
                                .tracker
                                .as_ref()
                                .map_or(local, |tracker| tracker.origin);
                            let moved =
                                moved || (local.0 - press.0).hypot(local.1 - origin_y) > 6.0;
                            if moved {
                                if detail {
                                    let max_scroll = self
                                        .plugin_detail_id
                                        .as_deref()
                                        .and_then(|id| {
                                            cards.iter().find(|c| c.enabled && c.manifest.id == id)
                                        })
                                        .map_or(0., renderer::max_plugin_detail_scroll);
                                    self.plugin_detail_scroll.target =
                                        (scroll + (origin_y - local.1)).clamp(0., max_scroll);
                                } else {
                                    self.plugin_list_scroll.target = (scroll
                                        + (origin_y - local.1))
                                        .clamp(0., renderer::max_plugin_list_scroll(cards));
                                }
                                self.surface_drag = Some(SurfaceDrag::Plugins {
                                    origin_y,
                                    scroll,
                                    detail,
                                    moved,
                                });
                            } else if released {
                                let (x, y) = self.tracker.as_ref().map_or((x, y), |tracker| {
                                    (
                                        tracker.screen_origin.0 - pos.x,
                                        tracker.screen_origin.1 - pos.y,
                                    )
                                });
                                self.finish_press(s);
                                return self.event(Event::Click(x, y), pos, s, cards);
                            }
                            Effect::None
                        }
                        SurfaceDrag::VolumeScrub {
                            anchor_x,
                            anchor_y,
                            anchor_volume,
                            preview_volume,
                            started_at,
                            active,
                        } => {
                            let dx = local.0 - anchor_x;
                            let activated = active
                                || dx.abs() >= 4.0
                                || now.saturating_duration_since(started_at)
                                    >= Duration::from_millis(160);
                            if released {
                                self.volume_scrub_open.target = 0.0;
                                if !activated {
                                    Effect::Mute
                                } else {
                                    Effect::None
                                }
                            } else if activated {
                                const VOLUME_TRACK_W: f32 = 152.0;
                                let next_vol =
                                    (anchor_volume + dx / VOLUME_TRACK_W).clamp(0.0, 1.0);
                                self.volume_scrub_open.target = 1.0;
                                self.surface_drag = Some(SurfaceDrag::VolumeScrub {
                                    anchor_x,
                                    anchor_y,
                                    anchor_volume,
                                    preview_volume: next_vol,
                                    started_at,
                                    active: true,
                                });
                                self.last_volume_scrub = Some(VolumeScrubFrame {
                                    anchor_x,
                                    anchor_y,
                                    anchor_volume,
                                    volume: next_vol,
                                    open: self.volume_scrub_open.value,
                                });
                                let prev_pct = (preview_volume * 100.0).round() as u8;
                                let next_pct = (next_vol * 100.0).round() as u8;
                                if next_pct != prev_pct || !active {
                                    s.system.volume_percent = next_pct;
                                    s.system.muted = next_pct == 0;
                                    s.toggles.muted = next_pct == 0;
                                    Effect::SetVolume(next_pct)
                                } else {
                                    Effect::None
                                }
                            } else {
                                Effect::None
                            }
                        }
                        SurfaceDrag::ShelfDragOut { index, origin } => {
                            let dist = (local.0 - origin.0).hypot(local.1 - origin.1);
                            if released {
                                if dist < 6.0 {
                                    if let Some(item) = s.shelf.get(index) {
                                        Effect::OpenShelf(item.path.clone(), false)
                                    } else {
                                        Effect::None
                                    }
                                } else {
                                    Effect::None
                                }
                            } else if dist >= 6.0 {
                                if let Some(item) = s.shelf.get(index) {
                                    Effect::DragOutShelf(index, item.path.clone())
                                } else {
                                    Effect::None
                                }
                            } else {
                                // Preserve active drag state while pointer moves within 6dp slop!
                                self.surface_drag =
                                    Some(SurfaceDrag::ShelfDragOut { index, origin });
                                Effect::None
                            }
                        }
                        SurfaceDrag::Workbench => {
                            if released {
                                let origin = self
                                    .tracker
                                    .as_ref()
                                    .map_or(local, |tracker| tracker.origin);
                                let (dx, dy) = (local.0 - origin.0, local.1 - origin.1);
                                self.finish_press(s);
                                if dx.abs() >= 32. && dx.abs() > dy.abs() {
                                    let views = [
                                        WorkbenchView::FileShelf,
                                        WorkbenchView::Scratchpad,
                                        WorkbenchView::Widgets,
                                    ];
                                    let index = views
                                        .iter()
                                        .position(|&v| v == s.workbench_view)
                                        .unwrap_or(0);
                                    let next = if dx < 0. {
                                        views[index + 1..]
                                            .iter()
                                            .find(|&&view| workbench_view_enabled(s, view))
                                    } else {
                                        views[..index]
                                            .iter()
                                            .rev()
                                            .find(|&&view| workbench_view_enabled(s, view))
                                    };
                                    if let Some(view) = next {
                                        self.select_workbench_view(s, *view);
                                    }
                                } else if dx.hypot(dy) <= 6.0 {
                                    let (cx, cy) = self.tracker.as_ref().map_or((x, y), |t| {
                                        (t.screen_origin.0 - pos.x, t.screen_origin.1 - pos.y)
                                    });
                                    return self.event(Event::Click(cx, cy), pos, s, cards);
                                }
                            }
                            Effect::None
                        }
                    };
                    if released {
                        self.finish_press(s);
                        return effect;
                    }
                    if matches!(effect, Effect::SetVolume(_) | Effect::DragOutShelf(..)) {
                        if matches!(effect, Effect::DragOutShelf(..)) {
                            self.finish_press(s);
                        }
                        return effect;
                    }
                    return Effect::None;
                }
                if let Some(tracker) = &mut self.tracker {
                    if let Some(morph) = &mut self.morph {
                        let claimed = tracker.dragging
                            || self.tab_scrub.as_ref().is_some_and(|scrub| scrub.dragging);
                        morph.sample(local, claimed);
                        if morph.active {
                            tracker.moved(local, now);
                            tracker.within_slop = false;
                            self.tab_scrub = None;
                            let destination = morph.destination(local.1, released);
                            if destination.is_some() || released {
                                self.finish_press(s);
                                self.hover.since = None;
                            }
                            return destination.map_or(Effect::None, Effect::Style);
                        }
                    }
                    tracker.update(now);
                    tracker.moved(local, now);
                }
                self.scrub_to(s, local);
                if released {
                    let scrubbed = self.tab_scrub.as_ref().is_some_and(|scrub| scrub.dragging);
                    let click = self.tracker.as_ref().and_then(|tracker| {
                        (!scrubbed && tracker.clicks(now)).then_some(tracker.screen_origin)
                    });
                    // Intelligent directional drag trend for Peek modules: even with only 1-2
                    // modules remaining, dragging left/center/right snaps cleanly to that zone.
                    let mut moved_peek_zone = false;
                    if let Some(tracker) = &self.tracker {
                        if tracker.dragging && tracker.last_swap.is_none() {
                            if let Some(Slot::Peek(idx)) = tracker.slot {
                                let (bar_left, bar_w) = HIT_SHAPE
                                    .with_borrow(|hit| {
                                        hit.as_ref().map(|(_, shape)| {
                                            (
                                                shape.bounds.left + 16.0,
                                                (shape.bounds.right - shape.bounds.left - 32.0)
                                                    .max(160.0),
                                            )
                                        })
                                    })
                                    .unwrap_or_else(|| {
                                        let w = s.config.personalization.island_width.max(320.0);
                                        (16.0, (w - 32.0).max(160.0))
                                    });
                                let target_zone = crate::island_edit::resolve_drag_peek_zone(
                                    local.0,
                                    tracker.origin.0,
                                    bar_left,
                                    bar_w,
                                );
                                if let Some(item) = s.config.personalization.peek_bar.items.get(idx)
                                {
                                    if item.zone != target_zone {
                                        let p = &s.config.personalization;
                                        self.original_order.get_or_insert_with(|| {
                                            (p.peek_bar.clone(), p.home_layout.clone())
                                        });
                                        let items = &mut s.config.personalization.peek_bar.items;
                                        let end = items
                                            .iter()
                                            .filter(|it| it.zone == target_zone)
                                            .count();
                                        crate::island_edit::move_peek_item_to_zone(
                                            items,
                                            idx,
                                            target_zone,
                                            end,
                                        );
                                        moved_peek_zone = true;
                                    }
                                }
                            }
                        }
                    }
                    // 仅在未发生跨区数组移位时才执行 track_drag，防止旧 idx 与移位后 items 错换
                    if !moved_peek_zone {
                        self.track_drag(now, s);
                    }
                    self.finish_press(s);
                    if let Some((x, y)) = click {
                        return self.event(Event::Click(x - pos.x, y - pos.y), pos, s, cards);
                    }
                }
            }
            Event::MiddleClick(..)
                if self.tracker.is_none()
                    && content_for(s.state, s.config.personalization.island_style)
                        == NotchState::HoverPeek =>
            {
                self.leave = None;
                return Effect::TogglePeekPin(!s.config.personalization.peek_pinned);
            }
            Event::RightClick(_, y)
                if self.tracker.is_none() && s.state == NotchState::ExpandedPanel =>
            {
                if self.edit.active {
                    if self.edit.add_drawer_open || self.edit.settings_open {
                        self.edit.add_drawer_open = false;
                        self.edit.settings_open = false;
                    } else {
                        self.exit_edit_mode(s);
                    }
                } else if y as f32 / pos.scale() <= 48. {
                    self.collapse_to_peek(s);
                } else if self.audio_pane {
                    self.audio_pane = false;
                } else if self.lyrics_mode {
                    self.lyrics_mode = false;
                    self.lyrics_blend.target = 0.;
                } else if s.active_tab == NotchTab::Plugins && self.plugin_detail_id.is_some() {
                    self.plugin_detail_id = None;
                    self.plugin_detail_slide.target = 0.;
                    self.plugin_detail_scroll = SpringChannel::new(0.);
                } else if s.active_tab != NotchTab::Home {
                    self.select_tab(s, NotchTab::Home);
                } else {
                    self.collapse_to_peek(s);
                }
                self.hits.clear();
            }
            Event::RightClick(..)
                if self.tracker.is_none()
                    && content_for(s.state, s.config.personalization.island_style)
                        == NotchState::HoverPeek =>
            {
                if self.edit.active {
                    if self.edit.add_drawer_open || self.edit.settings_open {
                        self.edit.add_drawer_open = false;
                        self.edit.settings_open = false;
                    } else {
                        self.exit_edit_mode(s);
                    }
                    self.hits.clear();
                    return Effect::None;
                }
                let current = self.immersive_music(s);
                let m = &s.media;
                if s.config.personalization.smart_immersive_lyrics
                    && m.is_playing
                    && xz_core::is_music_player_source(&m.source_app)
                {
                    self.immersive_track =
                        (m.title.clone(), m.artist.clone(), m.source_app.clone());
                    self.immersive_override = Some(!current);
                    self.hits.clear();
                }
            }
            Event::BrowserWheelWake(delta) if self.tracker.is_none() => {
                if delta < 0 && s.state == NotchState::Dormant {
                    s.state = NotchState::HoverPeek;
                    self.suppress_hover = false;
                    self.leave = None;
                    self.hover.since = None;
                    self.wheel = 0;
                    self.hits.clear();
                }
            }
            Event::Wheel(delta, _, y) if self.tracker.is_none() => {
                if self.edit.active && self.edit.add_drawer_open {
                    let delta_dp = f32::from(delta) / 120. * 30.0;
                    let max_s = self.edit.add_max_scroll.max(0.0);
                    self.edit.add_scroll =
                        (self.edit.add_scroll.min(max_s) - delta_dp).clamp(0.0, max_s);
                    return Effect::None;
                }
                if self.widgets_popover && s.state == NotchState::ExpandedPanel {
                    let delta_dp = f32::from(delta) / 120. * 46.0;
                    let max_s = self.widgets_popover_max_scroll.max(0.0);
                    self.widgets_popover_scroll =
                        (self.widgets_popover_scroll.min(max_s) - delta_dp).clamp(0.0, max_s);
                    return Effect::None;
                }
                if s.state == NotchState::ExpandedPanel && s.active_tab == NotchTab::AiChat {
                    let delta_dp = f32::from(delta) / 120. * 44.0;
                    let max_s = self.ai_max_scroll.max(0.0);
                    self.ai_scroll = (self.ai_scroll.min(max_s) - delta_dp).clamp(0.0, max_s);
                    return Effect::None;
                }
                if s.state == NotchState::ExpandedPanel
                    && s.active_tab == NotchTab::Notifications
                    && y as f32 / pos.scale() > 48.
                {
                    let delta_dp = f32::from(delta) / 120. * 44.0;
                    let max_s =
                        renderer::max_notifications_scroll(s, self.notification_filter.as_deref());
                    let desired = self.notifications_scroll.target - delta_dp;
                    if desired < 0.0 {
                        self.notifications_scroll.target = 0.0;
                        // Gentle upward rubber-band velocity kick so hitting the top feels elastic.
                        self.notifications_scroll.velocity =
                            (self.notifications_scroll.velocity - delta_dp.abs() * 5.2).max(-380.0);
                    } else if desired > max_s {
                        self.notifications_scroll.target = max_s;
                        // Gentle downward rubber-band velocity kick so hitting the bottom feels elastic.
                        self.notifications_scroll.velocity =
                            (self.notifications_scroll.velocity + delta_dp.abs() * 5.2).min(380.0);
                    } else {
                        self.notifications_scroll.target = desired;
                        self.notifications_scroll.velocity = (self.notifications_scroll.velocity
                            - delta_dp * 1.8)
                            .clamp(-520.0, 520.0);
                    }
                    return Effect::None;
                }
                if s.state == NotchState::ExpandedPanel && s.active_tab == NotchTab::Clipboard {
                    self.clipboard_scroll.target = (self.clipboard_scroll.target
                        - f32::from(delta) / 120.)
                        .clamp(0., renderer::max_clipboard_scroll(s));
                    return Effect::None;
                }
                if s.state == NotchState::ExpandedPanel && s.active_tab == NotchTab::Plugins {
                    // Always consume wheel inside the Plugins tab with pixel-smooth scrolling
                    // so scrolling never leaks to underlying apps or collapses the island.
                    let delta_dp = f32::from(delta) / 120. * 42.0;
                    if let Some(detail_card) = self
                        .plugin_detail_id
                        .as_deref()
                        .and_then(|id| cards.iter().find(|c| c.enabled && c.manifest.id == id))
                    {
                        let max_scroll = renderer::max_plugin_detail_scroll(detail_card);
                        self.plugin_detail_scroll.target =
                            (self.plugin_detail_scroll.target - delta_dp).clamp(0., max_scroll);
                    } else {
                        let max_scroll = renderer::max_plugin_list_scroll(cards);
                        self.plugin_list_scroll.target =
                            (self.plugin_list_scroll.target - delta_dp).clamp(0., max_scroll);
                    }
                    return Effect::None;
                }
                self.wheel += i32::from(delta);
                let steps = self.wheel / 120;
                self.wheel %= 120;
                if steps == 0 {
                    return Effect::None;
                }
                let p = &s.config.personalization;
                let browser_wheel_control = s.config.display.browser_smart_guard
                    && self.hover.browser_maximized
                    && p.island_style == IslandStyle::Notch;
                let scrollable =
                    s.state == NotchState::ExpandedPanel && y as f32 / pos.scale() > 48.;
                if scrollable && self.audio_pane {
                    self.audio_scroll.target = (self.audio_scroll.target - steps as f32)
                        .clamp(0., renderer::max_audio_scroll(s));
                } else if p.wheel_resize_island || browser_wheel_control {
                    let visible_bar = p.island_style == IslandStyle::Capsule || p.peek_pinned;
                    let previous = s.state;
                    for _ in 0..steps.unsigned_abs().min(2) {
                        s.state = match (s.state, steps < 0) {
                            (NotchState::Dormant, true) if !visible_bar => NotchState::HoverPeek,
                            (NotchState::Dormant | NotchState::HoverPeek, true) => {
                                NotchState::ExpandedPanel
                            }
                            (NotchState::ExpandedPanel, false) => NotchState::HoverPeek,
                            (NotchState::HoverPeek, false) if !visible_bar => NotchState::Dormant,
                            (state, _) => state,
                        };
                    }
                    if s.state != previous {
                        self.suppress_hover = s.state == NotchState::Dormant;
                        if s.state == NotchState::Dormant {
                            if self.otp_auto_expanded {
                                self.otp_dismissed_key = self.otp_seen_key.clone();
                                self.otp_auto_expanded = false;
                            }
                            if self.cc_auto_expanded {
                                let txt = s.browser_cc.text.trim();
                                if !txt.is_empty() {
                                    self.cc_dismissed_text = Some(txt.to_owned());
                                }
                                self.cc_auto_expanded = false;
                            }
                        }
                        self.leave = None;
                        self.hover.since = None;
                        self.hits.clear();
                    }
                } else if s.state == NotchState::HoverPeek && p.enable_wheel_cycle {
                    for _ in 0..steps.unsigned_abs() {
                        s.hover_view = if steps > 0 {
                            s.hover_view.prev()
                        } else {
                            s.hover_view.next()
                        };
                    }
                }
            }
            Event::Click(x, y) if s.state != NotchState::ExpandedPanel => {
                let (lx, ly) = (x as f32 / pos.scale(), y as f32 / pos.scale());
                if self.edit.active {
                    if let Some(hit) = self
                        .hits
                        .iter()
                        .rev()
                        .find(|hit| is_edit_hit(&hit.action) && hit.rect.contains(lx, ly))
                        .map(|h| &h.action)
                        .cloned()
                    {
                        self.handle_edit_click(s, &hit);
                        return Effect::None;
                    }
                    if let Some((idx, rect)) =
                        self.hits.iter().rev().find_map(|hit| match hit.action {
                            Action::Slot(Slot::Peek(idx)) if hit.rect.contains(lx, ly) => {
                                Some((idx, hit.rect))
                            }
                            _ => None,
                        })
                    {
                        self.edit.selected = Some(EditTarget::Peek(idx));
                        self.edit.settings_open = true;
                        self.edit.add_drawer_open = false;
                        self.edit_overlay_is_add = false;
                        self.edit_overlay_anchor_x = center(rect).0;
                        self.edit_overlay.target = 100.;
                        self.edit_overlay.velocity = 240.;
                        self.hits.clear();
                        return Effect::None;
                    }
                    self.exit_edit_mode(s);
                    return Effect::None;
                }
                if let Some(hit) = self.hits.iter().rev().find(|hit| {
                    matches!(
                        hit.action,
                        Action::TogglePeekPin
                            | Action::Media(_)
                            | Action::CopyOtp(_)
                            | Action::OpenVerifyUrl(_)
                            | Action::DismissOtpHud
                            | Action::OpenNotificationsTab
                            | Action::OpenLiveCaptionsView
                    ) && hit.rect.contains(lx, ly)
                }) {
                    match &hit.action {
                        Action::TogglePeekPin => {
                            self.leave = None;
                            return Effect::TogglePeekPin(!s.config.personalization.peek_pinned);
                        }
                        Action::Media(cmd) => return Effect::Media(*cmd),
                        Action::CopyOtp(code) => {
                            let code = code.clone();
                            return self.handle_copy_otp(s, &code);
                        }
                        Action::OpenVerifyUrl(url) => {
                            let url = url.clone();
                            return self.handle_open_verify_url(s, &url);
                        }
                        Action::DismissOtpHud => {
                            self.handle_dismiss_otp(s);
                            return Effect::None;
                        }
                        Action::OpenNotificationsTab => {
                            if s.hud.as_ref().is_some_and(|hud| {
                                matches!(hud.kind, HudKind::Otp | HudKind::Notice)
                            }) {
                                s.hud = None;
                            }
                            self.otp_active = false;
                            self.otp_auto_expanded = false;
                            self.otp_seen_key = None;
                            self.select_tab(s, NotchTab::Notifications);
                            s.state = NotchState::ExpandedPanel;
                            self.hover.since = None;
                            self.leave = None;
                            self.page = 0;
                            self.hits.clear();
                            return Effect::None;
                        }
                        Action::OpenLiveCaptionsView => {
                            self.cc_auto_expanded = false;
                            self.select_tab(s, NotchTab::Home);
                            self.lyrics_mode = true;
                            self.audio_pane = false;
                            self.lyrics_blend.target = 100.;
                            s.state = NotchState::ExpandedPanel;
                            self.hover.since = None;
                            self.leave = None;
                            self.page = 0;
                            self.hits.clear();
                            return Effect::None;
                        }
                        _ => {}
                    }
                }
                s.state = NotchState::ExpandedPanel;
                self.hover.since = None;
                self.page = 0;
                self.hits.clear();
            }
            Event::Click(x, y) => {
                let (x, y) = (x as f32 / pos.scale(), y as f32 / pos.scale());
                if self.edit.active {
                    if let Some(action) = self
                        .hits
                        .iter()
                        .rev()
                        .find(|hit| is_edit_hit(&hit.action) && hit.rect.contains(x, y))
                        .map(|h| &h.action)
                        .cloned()
                    {
                        self.handle_edit_click(s, &action);
                        return Effect::None;
                    }
                    if let Some((idx, rect)) =
                        self.hits.iter().rev().find_map(|hit| match hit.action {
                            Action::Slot(Slot::Column(idx)) if hit.rect.contains(x, y) => {
                                Some((idx, hit.rect))
                            }
                            _ => None,
                        })
                    {
                        self.edit.selected = Some(EditTarget::Home(idx));
                        self.edit.settings_open = true;
                        self.edit.add_drawer_open = false;
                        self.edit_overlay_is_add = false;
                        self.edit_overlay_anchor_x = center(rect).0;
                        self.edit_overlay.target = 100.;
                        self.edit_overlay.velocity = 240.;
                        self.hits.clear();
                        return Effect::None;
                    }
                    if let Some(tab) = self.hits.iter().find_map(|hit| match hit.action {
                        Action::Tab(tab) if hit.rect.contains(x, y) => Some(tab),
                        _ => None,
                    }) {
                        self.exit_edit_mode(s);
                        self.select_tab(s, tab);
                        self.hits.clear();
                        return Effect::None;
                    }
                    self.exit_edit_mode(s);
                    return Effect::None;
                }
                if self.widgets_popover {
                    let pop_hit = self
                        .hits
                        .iter()
                        .rev()
                        .find(|hit| {
                            matches!(
                                hit.action,
                                Action::ToggleWidgetsPopover
                                    | Action::ToggleWidget(_)
                                    | Action::CloseAllWidgets
                            ) && hit.rect.contains(x, y)
                        })
                        .map(|h| h.action.clone());
                    match pop_hit {
                        Some(Action::ToggleWidgetsPopover) | None => {
                            self.widgets_popover = false;
                            self.hits.clear();
                            return Effect::None;
                        }
                        Some(Action::ToggleWidget(id)) => {
                            let is_open = self.open_widgets.iter().any(|w| w == &id);
                            self.record_widget_toggle(&id, !is_open);
                            self.hits.clear();
                            return Effect::ToggleWidget(id);
                        }
                        Some(Action::CloseAllWidgets) => {
                            for id in self.open_widgets.clone() {
                                self.pending_widget_ops.insert(
                                    id,
                                    (false, Instant::now() + Duration::from_millis(1250)),
                                );
                            }
                            self.open_widgets.clear();
                            self.hits.clear();
                            return Effect::CloseAllWidgets;
                        }
                        _ => {}
                    }
                }
                // Prioritize floating HUD overlay banner actions (rendered last on top of tab body & footer)
                // so OTP/Notice copy, link open, dismiss, or jump-to-notifications are never hijacked by
                // underlying media/AI/footer hit zones.
                let matched_hit = self
                    .hits
                    .iter()
                    .rev()
                    .find(|hit| {
                        matches!(
                            hit.action,
                            Action::CopyOtp(_)
                                | Action::OpenVerifyUrl(_)
                                | Action::DismissOtpHud
                                | Action::OpenNotificationsTab
                        ) && hit.rect.contains(x, y)
                    })
                    .or_else(|| {
                        self.hits.iter().find(|hit| {
                            !matches!(hit.action, Action::Slot(_) | Action::AudioList(_))
                                && hit.rect.contains(x, y)
                        })
                    });
                if let Some(hit) = matched_hit {
                    if let Some(i) = control_index(
                        &hit.action,
                        &s.config.personalization.home_layout.quick_tiles,
                    ) {
                        self.press[i].velocity = if i < 3 { -430. } else { -320. };
                    }
                    match &hit.action {
                        Action::Tab(tab) => {
                            self.select_tab(s, *tab);
                            self.hits.clear();
                        }
                        Action::SelectSysSubtab(sub) => {
                            let target = (*sub).min(1);
                            self.sys_subtab = target;
                            self.sys_subtab_slide.target = f32::from(target);
                            if target == 1 {
                                xz_bridges::system::wake_system_worker();
                            }
                            self.hits.clear();
                        }
                        Action::TabScrub => {
                            if let Some(scrub) = TabScrub::at(&self.hits, (x, y)) {
                                self.select_tab(s, scrub.tab_at(scrub.position(x)));
                                self.hits.clear();
                            }
                        }
                        Action::ToggleLyrics => {
                            self.lyrics_mode = !self.lyrics_mode;
                            if !self.lyrics_mode {
                                self.audio_pane = false;
                            }
                            self.lyrics_blend.target = if self.lyrics_mode { 100. } else { 0. };
                            self.hits.clear();
                        }
                        Action::OpenLiveCaptionsView => {
                            self.select_tab(s, NotchTab::Home);
                            self.lyrics_mode = true;
                            self.audio_pane = false;
                            self.lyrics_blend.target = 100.;
                            self.hits.clear();
                        }
                        Action::TogglePeekPin => {
                            return Effect::TogglePeekPin(!s.config.personalization.peek_pinned);
                        }
                        Action::ToggleAudioOutputs => {
                            self.audio_pane = !self.audio_pane;
                            self.hits.clear();
                        }
                        Action::AudioOutputIndex(i) => {
                            if let Some(device) = s.audio_outputs.get(*i) {
                                return Effect::SetOutputDevice(device.id.clone());
                            }
                        }
                        Action::AudioList(_) => {}
                        Action::CycleSleepTimer => {
                            let next = match s.sleep_timer_remaining_sec {
                                None | Some(0) => Some(15 * 60),
                                Some(sec) if sec > 30 * 60 => None,
                                Some(sec) if sec > 15 * 60 => Some(60 * 60),
                                Some(_) => Some(30 * 60),
                            };
                            return Effect::Media(MediaCommand::SetSleepTimer(next));
                        }
                        Action::CycleSession(delta) => {
                            return Effect::Media(MediaCommand::CycleSession(*delta));
                        }
                        Action::SelectSession(idx) => {
                            return Effect::Media(MediaCommand::SelectSession(*idx));
                        }
                        Action::ActivateMediaSource => {
                            return Effect::Media(MediaCommand::ActivateSourceApp);
                        }
                        Action::Page(delta) => {
                            self.page = self
                                .page
                                .saturating_add_signed(*delta)
                                .min(renderer::pages(s, cards) - 1);
                            self.hits.clear();
                        }
                        Action::Collapse => {
                            self.hover.since = None;
                            s.state = NotchState::Dormant;
                            self.hits.clear();
                        }
                        Action::Slot(_) => {}
                        Action::Pin => s.toggles.pinned = !s.toggles.pinned,
                        Action::ToggleWidgetsPopover => {
                            self.widgets_popover = !self.widgets_popover;
                            if self.widgets_popover {
                                self.refresh_open_widgets(cards);
                            }
                            self.hits.clear();
                        }
                        Action::ToggleWidget(id) => {
                            let id = id.clone();
                            let is_open = self.open_widgets.iter().any(|w| w == &id);
                            self.record_widget_toggle(&id, !is_open);
                            self.hits.clear();
                            return Effect::ToggleWidget(id);
                        }
                        Action::CloseAllWidgets => {
                            for id in self.open_widgets.clone() {
                                self.pending_widget_ops.insert(
                                    id,
                                    (false, Instant::now() + Duration::from_millis(1250)),
                                );
                            }
                            self.open_widgets.clear();
                            self.hits.clear();
                            return Effect::CloseAllWidgets;
                        }
                        Action::MarkAllRead => {
                            s.mark_all_notifications_read();
                            self.hits.clear();
                            return Effect::SyncNotifications;
                        }
                        Action::MarkNotificationRead(id) => {
                            s.mark_notification_read(id);
                            self.hits.clear();
                            return Effect::SyncNotifications;
                        }
                        Action::OpenNotificationApp(id) => {
                            let item = s.notification_item(id);
                            s.mark_notification_read(id);
                            self.hits.clear();
                            if let Some(item) = item {
                                return Effect::OpenNotificationApp(item);
                            }
                            return Effect::SyncNotifications;
                        }
                        Action::RemoveNotification(id) => {
                            s.remove_notification(id);
                            self.hits.clear();
                            return Effect::SyncNotifications;
                        }
                        Action::OpenNotificationsTab => {
                            if s.hud.as_ref().is_some_and(|hud| {
                                matches!(hud.kind, HudKind::Otp | HudKind::Notice)
                            }) {
                                s.hud = None;
                            }
                            self.otp_active = false;
                            self.otp_auto_expanded = false;
                            self.otp_seen_key = None;
                            self.select_tab(s, NotchTab::Notifications);
                            s.state = NotchState::ExpandedPanel;
                            self.leave = None;
                            self.hits.clear();
                        }
                        Action::ClearNotifications => {
                            s.clear_all_notifications();
                            self.notification_filter = None;
                            self.page = 0;
                            self.notifications_scroll.target = 0.0;
                            self.hits.clear();
                            return Effect::SyncNotifications;
                        }
                        Action::FilterNotificationApp(app) => {
                            if self.notification_filter.as_deref() == Some(app.as_str()) {
                                self.notification_filter = None;
                            } else {
                                self.notification_filter = Some(app.clone());
                            }
                            self.page = 0;
                            self.notifications_scroll.target = 0.0;
                            self.hits.clear();
                        }
                        Action::Settings => return Effect::Settings,
                        Action::Media(cmd) => return Effect::Media(*cmd),
                        Action::Seek => {
                            let fraction = seek_percent(hit.rect, x) / 100.;
                            return Effect::Media(MediaCommand::Seek(
                                f64::from(fraction) * s.media.duration_sec,
                            ));
                        }
                        Action::SeekTo(seconds) => {
                            return Effect::Media(MediaCommand::Seek(*seconds));
                        }
                        Action::ToggleHover => s.toggles.hover_expand = !s.toggles.hover_expand,
                        Action::ToggleClickThrough => {
                            s.toggles.click_through = !s.toggles.click_through
                        }
                        Action::Mute => return Effect::Mute,
                        Action::Focus => s.toggles.focus_mode = !s.toggles.focus_mode,
                        Action::Copy(id) => {
                            if let Some(entry) = s.clipboard.iter().find(|entry| &entry.id == id) {
                                return Effect::Copy(entry.text.clone());
                            }
                        }
                        Action::WorkbenchView(view) => self.select_workbench_view(s, *view),
                        Action::PomodoroStartPause if s.config.toolbox.enable_pomodoro => {
                            self.toggle_pomodoro(s, Instant::now());
                        }
                        Action::PomodoroReset if s.config.toolbox.enable_pomodoro => {
                            self.reset_pomodoro(s, None)
                        }
                        Action::PomodoroPreset(minutes) if s.config.toolbox.enable_pomodoro => {
                            self.reset_pomodoro(s, Some(*minutes))
                        }
                        Action::ShelfOpen(index) | Action::ShelfReveal(index)
                            if s.config.toolbox.enable_file_shelf =>
                        {
                            if let Some(item) = s.shelf.get(*index) {
                                return Effect::OpenShelf(
                                    item.path.clone(),
                                    matches!(hit.action, Action::ShelfReveal(_)),
                                );
                            }
                        }
                        Action::ShelfRemove(index)
                            if s.config.toolbox.enable_file_shelf && *index < s.shelf.len() =>
                        {
                            let mut items = s.shelf.clone();
                            items.remove(*index);
                            commit_shelf(s, items);
                            self.hits.clear();
                        }
                        Action::NoteAddQuick if s.config.toolbox.enable_scratchpad => {
                            add_quick_note(s);
                            self.hits.clear();
                        }
                        Action::NoteToggle(index) | Action::NoteRemove(index)
                            if s.config.toolbox.enable_scratchpad && *index < s.notes.len() =>
                        {
                            let mut notes = s.notes.clone();
                            if matches!(hit.action, Action::NoteToggle(_)) {
                                notes[*index].done = !notes[*index].done;
                            } else {
                                notes.remove(*index);
                            }
                            commit_notes(s, notes);
                            self.hits.clear();
                        }
                        Action::CopyOtp(code) => {
                            let code = code.clone();
                            return self.handle_copy_otp(s, &code);
                        }
                        Action::OpenVerifyUrl(url) => {
                            let url = url.clone();
                            return self.handle_open_verify_url(s, &url);
                        }
                        Action::DismissOtpHud => {
                            self.handle_dismiss_otp(s);
                            return Effect::None;
                        }
                        Action::LyricOffsetStep(delta) => {
                            let next = if *delta == 0 {
                                0
                            } else {
                                (s.config.personalization.lyric_offset_ms + *delta)
                                    .clamp(-5000, 5000)
                            };
                            s.config.personalization.lyric_offset_ms = next;
                            persist_personalization(s);
                            self.hits.clear();
                        }
                        Action::ToggleDesktopLyrics => {
                            if s.config.personalization.enable_desktop_lyrics
                                && s.config.personalization.desktop_lyrics_locked
                            {
                                s.config.personalization.desktop_lyrics_locked = false;
                                persist_personalization(s);
                                self.hits.clear();
                                return Effect::None;
                            }
                            let enable = !s.config.personalization.enable_desktop_lyrics;
                            s.config.personalization.enable_desktop_lyrics = enable;
                            persist_personalization(s);
                            self.hits.clear();
                            if enable {
                                return Effect::LaunchWidget("builtin.desktop_lyrics".into());
                            }
                            return Effect::CloseWidget("builtin.desktop_lyrics".into());
                        }
                        Action::PluginOpenDetail(id) => {
                            self.plugin_detail_id = Some(id.clone());
                            self.plugin_detail_scroll = SpringChannel::new(0.);
                            self.plugin_detail_slide.value = 0.;
                            self.plugin_detail_slide.target = 1.;
                            self.hits.clear();
                        }
                        Action::PluginBackToList => {
                            self.plugin_detail_id = None;
                            self.plugin_detail_scroll = SpringChannel::new(0.);
                            self.plugin_detail_slide.target = 0.;
                            self.hits.clear();
                        }
                        Action::PluginLaunchWidget(id) => {
                            return Effect::LaunchWidget(id.clone());
                        }
                        Action::PluginSetTheme(id, theme) => {
                            return Effect::UpdateWidget(
                                id.clone(),
                                WidgetQuickOp::SetTheme(*theme),
                            );
                        }
                        Action::PluginSetOpacity(id, opacity) => {
                            return Effect::UpdateWidget(
                                id.clone(),
                                WidgetQuickOp::SetOpacity(*opacity),
                            );
                        }
                        Action::PluginToggleAutoStart(id) => {
                            return Effect::UpdateWidget(
                                id.clone(),
                                WidgetQuickOp::ToggleAutoStart,
                            );
                        }
                        Action::PluginResetSize(id) => {
                            return Effect::UpdateWidget(id.clone(), WidgetQuickOp::ResetSize);
                        }
                        Action::AiCompose => {
                            if !s.ai_generating {
                                self.ai_input_focused = true;
                                self.ai_focus_requested = true;
                                self.ai_input.blink_since = Instant::now();
                            }
                        }
                        Action::AiSend => {
                            let prompt = self.ai_input.text.trim().to_owned();
                            if !prompt.is_empty() && !s.ai_generating {
                                self.ai_input.clear();
                                self.ai_scroll = 2400.0;
                                return Effect::AiSend(prompt);
                            }
                            if !s.ai_generating {
                                self.ai_input_focused = true;
                                self.ai_focus_requested = true;
                                self.ai_input.blink_since = Instant::now();
                            }
                        }
                        Action::AiStop => {
                            return Effect::AiStop;
                        }
                        Action::AiClear => {
                            s.ai_messages.clear();
                            s.ai_generating = false;
                            self.ai_scroll = 0.0;
                            self.hits.clear();
                            return Effect::AiClear;
                        }
                        Action::AiCycleModel => {
                            let presets = xz_bridges::gemini::GEMINI_PRESET_MODELS;
                            let cur = presets
                                .iter()
                                .position(|(m, _)| *m == s.config.ai.model)
                                .unwrap_or(0);
                            let next = presets[(cur + 1) % presets.len()].0.to_owned();
                            s.config.ai.model = next.clone();
                            let _ = xz_core::update_config(|cfg| {
                                cfg.ai.model = next;
                            });
                            self.hits.clear();
                        }
                        Action::AiOpenWidget => {
                            return Effect::LaunchWidget("builtin.gemini_chat".into());
                        }
                        Action::AiCopy(text) => {
                            return Effect::Copy(text.clone());
                        }
                        Action::EditDone
                        | Action::EditOpenAdd
                        | Action::EditAddPeek(_)
                        | Action::EditAddHome(_)
                        | Action::EditRemove(_)
                        | Action::EditDivider(..)
                        | Action::EditResizeEdge(_)
                        | Action::EditSetTier(..)
                        | Action::EditSetPeekZone(..)
                        | Action::EditResetWeight(_)
                        | Action::EditSetTimezone(..)
                        | Action::EditStepTimezone(_)
                        | Action::EditToggle24h
                        | Action::EditToggleSeconds
                        | Action::EditToggleTzTag
                        | Action::PomodoroStartPause
                        | Action::PomodoroReset
                        | Action::PomodoroPreset(_)
                        | Action::ShelfOpen(_)
                        | Action::ShelfReveal(_)
                        | Action::ShelfRemove(_)
                        | Action::NoteAddQuick
                        | Action::NoteToggle(_)
                        | Action::NoteRemove(_) => {}
                    }
                }
            }
            _ => {}
        }
        Effect::None
    }
}

fn resolve_hovered_tip(
    eligible: bool,
    widgets_popover_open: bool,
    hits: &[Hit],
    x: f32,
    y: f32,
) -> Option<(&'static str, Rect)> {
    // Suppress all hover tooltips inside the Desktop Widgets toggle popover so underlying
    // Notifications ("点击打开对应软件") never leak through and the popover stays clean.
    if !eligible || widgets_popover_open {
        return None;
    }
    // Traverse in reverse (top-most drawn control first) so overlays always win over background hits.
    hits.iter().rev().find_map(|h| {
        h.rect
            .contains(x, y)
            .then(|| h.action.tip().map(|tip| (tip, h.rect)))
            .flatten()
    })
}

fn workbench_view_enabled(s: &RuntimeSnapshot, view: WorkbenchView) -> bool {
    let toolbox = &s.config.toolbox;
    match view {
        WorkbenchView::Pomodoro => false,
        WorkbenchView::FileShelf => toolbox.enable_file_shelf,
        WorkbenchView::Scratchpad => toolbox.enable_scratchpad,
        WorkbenchView::Widgets => true,
    }
}

fn copy_otp(s: &RuntimeSnapshot, code: &str) -> Effect {
    if code.trim().is_empty() {
        return Effect::None;
    }
    let from_hud = s.config.toolbox.enable_otp_detect
        && s.hud.as_ref().is_some_and(|hud| {
            hud.kind == HudKind::Otp
                && hud.detail == code
                && hud.expires_at_ms > xz_core::unix_time_ms()
        });
    let from_notifications = s.notifications.iter().any(|entry| {
        s.notification_item(&entry.id)
            .and_then(|item| item.otp_code)
            .as_deref()
            == Some(code)
    });
    if from_hud || from_notifications {
        Effect::Copy(code.to_owned())
    } else {
        Effect::None
    }
}

fn shelf_item(path: PathBuf) -> Option<ShelfItem> {
    let metadata = path.metadata().ok()?;
    Some(ShelfItem {
        path: path.to_str()?.to_owned(),
        name: path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(path.to_str()?)
            .to_owned(),
        is_dir: metadata.is_dir(),
        size_bytes: if metadata.is_dir() { 0 } else { metadata.len() },
    })
}

fn commit_shelf(s: &mut RuntimeSnapshot, items: Vec<ShelfItem>) -> bool {
    match xz_core::save_shelf(&items) {
        Ok(()) => {
            s.shelf = items;
            true
        }
        Err(error) => {
            eprintln!("XzIsland could not save file shelf: {error}");
            false
        }
    }
}

fn commit_notes(s: &mut RuntimeSnapshot, notes: Vec<xz_core::QuickNote>) {
    match xz_core::save_notes(&notes) {
        Ok(()) => s.notes = notes,
        Err(error) => eprintln!("XzIsland could not save notes: {error}"),
    }
}

fn add_quick_note(s: &mut RuntimeSnapshot) {
    let text = s
        .clipboard
        .first()
        .map(|entry| entry.text.trim())
        .filter(|text| !text.is_empty())
        .unwrap_or("快速备忘");
    let created_ms = xz_core::unix_time_ms();
    let id = (0..=s.notes.len())
        .map(|i| format!("{created_ms}-{i}"))
        .find(|id| s.notes.iter().all(|note| note.id != *id));
    let Some(id) = id else { return };
    let mut notes = s.notes.clone();
    notes.insert(
        0,
        xz_core::QuickNote {
            id,
            text: text.to_owned(),
            done: false,
            created_ms,
        },
    );
    notes.truncate(xz_core::NOTES_LIMIT);
    commit_notes(s, notes);
}

fn is_edit_hit(action: &Action) -> bool {
    matches!(
        action,
        Action::EditDone
            | Action::EditOpenAdd
            | Action::EditAddPeek(_)
            | Action::EditAddHome(_)
            | Action::EditRemove(_)
            | Action::EditDivider(..)
            | Action::EditResizeEdge(_)
            | Action::EditSetTier(..)
            | Action::EditSetPeekZone(..)
            | Action::EditResetWeight(_)
            | Action::EditSetTimezone(..)
            | Action::EditStepTimezone(_)
            | Action::EditToggle24h
            | Action::EditToggleSeconds
            | Action::EditToggleTzTag
    )
}

fn sync_home_columns(layout: &mut xz_core::HomeLayoutConfig) {
    let enabled: Vec<_> = layout
        .modules
        .iter()
        .filter(|item| item.enabled)
        .take(3)
        .map(|item| item.kind)
        .collect();
    for (dst, src) in layout.columns.iter_mut().zip(enabled) {
        *dst = src;
    }
}

fn persist_personalization(s: &RuntimeSnapshot) {
    let p = s.config.personalization.clone();
    match xz_core::update_config(|cfg| {
        cfg.personalization = p;
    }) {
        Ok(_) => environment::broadcast_reload_config(),
        Err(error) => eprintln!("XzIsland edit config save failed: {error}"),
    }
}

fn ensure_home_modules_populated(s: &mut RuntimeSnapshot) {
    if s.config.personalization.home_layout.modules.is_empty() {
        s.config.personalization.home_layout.modules =
            home_modules_or_legacy(&s.config.personalization.home_layout);
    }
}

fn ordered_enabled_peek_indices(items: &[xz_core::config::PeekModuleItem]) -> Vec<usize> {
    let mut indices: Vec<usize> = items
        .iter()
        .enumerate()
        .filter(|(_, item)| item.enabled)
        .map(|(idx, _)| idx)
        .collect();
    indices.sort_by_key(|&idx| match items[idx].zone {
        xz_core::config::PeekZone::Left => 0u8,
        xz_core::config::PeekZone::Center => 1u8,
        xz_core::config::PeekZone::Right => 2u8,
    });
    indices
}

fn collect_layer_weights(s: &RuntimeSnapshot, layer: EditLayer) -> Vec<f32> {
    let p = &s.config.personalization;
    match layer {
        EditLayer::Peek => ordered_enabled_peek_indices(&p.peek_bar.items)
            .into_iter()
            .map(|idx| p.peek_bar.items[idx].width_weight)
            .collect(),
        EditLayer::Home => home_modules_or_legacy(&p.home_layout)
            .into_iter()
            .filter(|item| item.enabled)
            .map(|item| item.width_weight)
            .collect(),
    }
}

fn active_slot_position(
    s: &RuntimeSnapshot,
    layer: EditLayer,
    config_index: usize,
) -> Option<usize> {
    let p = &s.config.personalization;
    match layer {
        EditLayer::Peek => ordered_enabled_peek_indices(&p.peek_bar.items)
            .into_iter()
            .position(|idx| idx == config_index),
        EditLayer::Home => home_modules_or_legacy(&p.home_layout)
            .into_iter()
            .enumerate()
            .filter(|(_, item)| item.enabled)
            .position(|(idx, _)| idx == config_index),
    }
}

fn apply_layer_weights(s: &mut RuntimeSnapshot, layer: EditLayer, weights: &[f32]) {
    let mut cursor = weights.iter().copied();
    match layer {
        EditLayer::Peek => {
            let order = ordered_enabled_peek_indices(&s.config.personalization.peek_bar.items);
            for idx in order {
                if let Some(w) = cursor.next() {
                    s.config.personalization.peek_bar.items[idx].width_weight =
                        clamp_module_weight(w);
                }
            }
        }
        EditLayer::Home => {
            ensure_home_modules_populated(s);
            for item in &mut s.config.personalization.home_layout.modules {
                if item.enabled {
                    if let Some(w) = cursor.next() {
                        item.width_weight = clamp_module_weight(w);
                    }
                }
            }
        }
    }
}

fn module_weight(s: &RuntimeSnapshot, target: EditTarget) -> f32 {
    match target {
        EditTarget::Peek(idx) => s
            .config
            .personalization
            .peek_bar
            .items
            .get(idx)
            .map_or(1.0, |item| item.width_weight),
        EditTarget::Home(idx) => home_modules_or_legacy(&s.config.personalization.home_layout)
            .get(idx)
            .map_or(1.0, |item| item.width_weight),
    }
}

fn set_module_weight(s: &mut RuntimeSnapshot, target: EditTarget, weight: f32) {
    let weight = clamp_module_weight(weight);
    match target {
        EditTarget::Peek(idx) => {
            if let Some(item) = s.config.personalization.peek_bar.items.get_mut(idx) {
                item.width_weight = weight;
            }
        }
        EditTarget::Home(idx) => {
            ensure_home_modules_populated(s);
            if let Some(item) = s.config.personalization.home_layout.modules.get_mut(idx) {
                item.width_weight = weight;
            }
        }
    }
}

impl Interaction {
    fn push_removing_slot(&mut self, target: EditTarget, rect: Rect) {
        self.removing_slots.retain(|item| item.target != target);
        if self.removing_slots.len() >= 4 {
            self.removing_slots.remove(0);
        }
        self.removing_slots.push(RemovingSlotAnim {
            target,
            rect,
            spring: SpringChannel {
                value: 100.0,
                target: 0.0,
                velocity: -190.0,
            },
        });
    }

    fn step_removing_slots(&mut self, dt: f32, motion: bool) {
        if !motion {
            self.removing_slots.clear();
            return;
        }
        for anim in &mut self.removing_slots {
            anim.spring.step_tuned(dt, 440.0, 0.86);
        }
        self.removing_slots
            .retain(|anim| anim.spring.value > 1.5 && anim.spring.is_moving());
    }

    fn removing_slot_frames(&self) -> [Option<crate::renderer::RemovingSlotFrame>; 4] {
        let mut out = [None; 4];
        for (dst, anim) in out.iter_mut().zip(self.removing_slots.iter()) {
            *dst = Some(crate::renderer::RemovingSlotFrame {
                target: anim.target,
                rect: anim.rect,
                progress: (anim.spring.value / 100.0).clamp(0.0, 1.0),
            });
        }
        out
    }

    fn handle_edit_click(&mut self, s: &mut RuntimeSnapshot, action: &Action) {
        let mut persist = true;
        match action {
            Action::EditDone => {
                self.exit_edit_mode(s);
                return;
            }
            Action::EditOpenAdd => {
                self.edit.add_drawer_open = !self.edit.add_drawer_open;
                if self.edit.add_drawer_open {
                    self.edit.settings_open = false;
                    self.edit.add_scroll = 0.0;
                    self.edit_overlay_is_add = true;
                    self.edit_overlay.target = 100.;
                    self.edit_overlay.velocity = 240.;
                } else {
                    self.edit_overlay.target = 0.;
                }
                persist = false;
            }
            Action::EditAddPeek(kind) => {
                if let Some((idx, item)) = s
                    .config
                    .personalization
                    .peek_bar
                    .items
                    .iter_mut()
                    .enumerate()
                    .find(|(_, item)| item.kind == *kind)
                {
                    item.enabled = true;
                    self.removing_slots
                        .retain(|r| r.target != EditTarget::Peek(idx));
                    if s.config.personalization.enable_liquid_motion {
                        let ch = &mut self.slots[Slot::Peek(idx).index()];
                        ch.scale.value = 74.0;
                        ch.scale.target = 100.0;
                        ch.scale.velocity = 260.0;
                    }
                }
                self.edit.add_drawer_open = false;
            }
            Action::EditAddHome(kind) => {
                ensure_home_modules_populated(s);
                if let Some((idx, item)) = s
                    .config
                    .personalization
                    .home_layout
                    .modules
                    .iter_mut()
                    .enumerate()
                    .find(|(_, item)| item.kind == *kind)
                {
                    item.enabled = true;
                    self.removing_slots
                        .retain(|r| r.target != EditTarget::Home(idx));
                    if s.config.personalization.enable_liquid_motion {
                        let ch = &mut self.slots[Slot::Column(idx).index()];
                        ch.scale.value = 78.0;
                        ch.scale.target = 100.0;
                        ch.scale.velocity = 240.0;
                    }
                }
                sync_home_columns(&mut s.config.personalization.home_layout);
                self.edit.add_drawer_open = false;
            }
            Action::EditRemove(target) => {
                let motion_on = s.config.personalization.enable_liquid_motion;
                match *target {
                    EditTarget::Peek(idx) => {
                        let count = s
                            .config
                            .personalization
                            .peek_bar
                            .items
                            .iter()
                            .filter(|i| i.enabled)
                            .count();
                        if count > 1 {
                            let old_slots: Vec<(usize, Rect)> = self
                                .hits
                                .iter()
                                .filter_map(|h| match h.action {
                                    Action::Slot(Slot::Peek(i)) => Some((i, h.rect)),
                                    _ => None,
                                })
                                .collect();
                            let removed_rect =
                                old_slots.iter().find(|(i, _)| *i == idx).map(|(_, r)| *r);
                            let was_enabled = s
                                .config
                                .personalization
                                .peek_bar
                                .items
                                .get(idx)
                                .is_some_and(|it| it.enabled);
                            if let Some(item) = s.config.personalization.peek_bar.items.get_mut(idx)
                            {
                                item.enabled = false;
                            }
                            if motion_on && was_enabled {
                                if let Some(rect) = removed_rect {
                                    self.push_removing_slot(EditTarget::Peek(idx), rect);
                                }
                                if !old_slots.is_empty() {
                                    let min_left = old_slots
                                        .iter()
                                        .map(|(_, r)| r.left)
                                        .fold(f32::INFINITY, f32::min);
                                    let max_right = old_slots
                                        .iter()
                                        .map(|(_, r)| r.right)
                                        .fold(f32::NEG_INFINITY, f32::max);
                                    let avail = (max_right - min_left).max(60.0);
                                    let solved = crate::island_edit::solve_peek_slots(
                                        &s.config.personalization.peek_bar.items,
                                        avail,
                                        4.,
                                        34.,
                                        6.,
                                        &s.config.toolbox,
                                        s.system.battery_percent.is_some(),
                                        !s.bluetooth_devices.is_empty(),
                                        s.privacy.camera_active || s.privacy.mic_active,
                                        true,
                                    );
                                    for slot in solved {
                                        if let Some((_, old_r)) =
                                            old_slots.iter().find(|(i, _)| *i == slot.config_index)
                                        {
                                            let old_cx = center(*old_r).0;
                                            let new_cx = min_left + center(slot.rect).0;
                                            let dx = (old_cx - new_cx).clamp(-260.0, 260.0);
                                            if dx.abs() > 0.5 {
                                                let ch = &mut self.slots
                                                    [Slot::Peek(slot.config_index).index()];
                                                ch.x.value += dx;
                                                ch.x.target = 0.0;
                                                ch.scale.value = 102.4;
                                                ch.scale.target = 100.0;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    EditTarget::Home(idx) => {
                        ensure_home_modules_populated(s);
                        let count = s
                            .config
                            .personalization
                            .home_layout
                            .modules
                            .iter()
                            .filter(|i| i.enabled)
                            .count();
                        if count > 1 {
                            let old_slots: Vec<(usize, Rect)> = self
                                .hits
                                .iter()
                                .filter_map(|h| match h.action {
                                    Action::Slot(Slot::Column(i)) => Some((i, h.rect)),
                                    _ => None,
                                })
                                .collect();
                            let removed_rect =
                                old_slots.iter().find(|(i, _)| *i == idx).map(|(_, r)| *r);
                            let was_enabled = s
                                .config
                                .personalization
                                .home_layout
                                .modules
                                .get(idx)
                                .is_some_and(|it| it.enabled);
                            if let Some(item) =
                                s.config.personalization.home_layout.modules.get_mut(idx)
                            {
                                item.enabled = false;
                            }
                            sync_home_columns(&mut s.config.personalization.home_layout);
                            if motion_on && was_enabled {
                                if let Some(rect) = removed_rect {
                                    self.push_removing_slot(EditTarget::Home(idx), rect);
                                }
                                if !old_slots.is_empty() {
                                    let min_left = old_slots
                                        .iter()
                                        .map(|(_, r)| r.left)
                                        .fold(f32::INFINITY, f32::min);
                                    let max_right = old_slots
                                        .iter()
                                        .map(|(_, r)| r.right)
                                        .fold(f32::NEG_INFINITY, f32::max);
                                    let min_top = old_slots
                                        .iter()
                                        .map(|(_, r)| r.top)
                                        .fold(f32::INFINITY, f32::min);
                                    let max_bottom = old_slots
                                        .iter()
                                        .map(|(_, r)| r.bottom)
                                        .fold(f32::NEG_INFINITY, f32::max);
                                    let body = Rect {
                                        left: min_left,
                                        top: min_top,
                                        right: max_right.max(min_left + 80.0),
                                        bottom: max_bottom.max(min_top + 40.0),
                                    };
                                    let solved = crate::island_edit::solve_home_slots(
                                        &s.config.personalization.home_layout.modules,
                                        body,
                                        8.,
                                        true,
                                    );
                                    for slot in solved {
                                        if let Some((_, old_r)) =
                                            old_slots.iter().find(|(i, _)| *i == slot.config_index)
                                        {
                                            let dx = (center(*old_r).0 - center(slot.rect).0)
                                                .clamp(-320.0, 320.0);
                                            if dx.abs() > 0.5 {
                                                let ch = &mut self.slots
                                                    [Slot::Column(slot.config_index).index()];
                                                ch.x.value += dx;
                                                ch.x.target = 0.0;
                                                ch.scale.value = 102.0;
                                                ch.scale.target = 100.0;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if self.edit.selected == Some(*target) {
                    self.edit.selected = None;
                    self.edit.settings_open = false;
                }
            }
            Action::EditSetTier(target, tier) => match *target {
                EditTarget::Peek(idx) => {
                    if let Some(item) = s.config.personalization.peek_bar.items.get_mut(idx) {
                        item.size_tier = *tier;
                    }
                }
                EditTarget::Home(idx) => {
                    ensure_home_modules_populated(s);
                    if let Some(item) = s.config.personalization.home_layout.modules.get_mut(idx) {
                        item.size_tier = *tier;
                    }
                }
            },
            Action::EditSetPeekZone(idx, zone) => {
                let items = &mut s.config.personalization.peek_bar.items;
                let end = items.iter().filter(|item| item.zone == *zone).count();
                crate::island_edit::move_peek_item_to_zone(items, *idx, *zone, end);
                self.edit.selected = None;
                self.edit.settings_open = false;
            }
            Action::EditResetWeight(target) => {
                set_module_weight(s, *target, 1.0);
                match *target {
                    EditTarget::Peek(idx) => {
                        if let Some(item) = s.config.personalization.peek_bar.items.get_mut(idx) {
                            item.size_tier = xz_core::ModuleSizeTier::Auto;
                        }
                    }
                    EditTarget::Home(idx) => {
                        ensure_home_modules_populated(s);
                        if let Some(item) =
                            s.config.personalization.home_layout.modules.get_mut(idx)
                        {
                            item.size_tier = xz_core::ModuleSizeTier::Auto;
                        }
                    }
                }
            }
            Action::EditSetTimezone(offset, label) => {
                s.config.personalization.clock.timezone = match offset {
                    Some(minutes) => ClockTimezone::UtcOffset {
                        minutes: *minutes,
                        label: (*label).to_owned(),
                    },
                    None => ClockTimezone::System,
                };
                s.config.personalization.clock.sanitize();
            }
            Action::EditStepTimezone(delta) => {
                let current = match &s.config.personalization.clock.timezone {
                    ClockTimezone::System => 480,
                    ClockTimezone::UtcOffset { minutes, .. } => *minutes,
                };
                let next = (current + delta).clamp(-720, 840);
                let sign = if next < 0 { '-' } else { '+' };
                let abs = next.unsigned_abs();
                let label = if abs % 60 == 0 {
                    format!("UTC{sign}{}", abs / 60)
                } else {
                    format!("UTC{sign}{}:{:02}", abs / 60, abs % 60)
                };
                s.config.personalization.clock.timezone = ClockTimezone::UtcOffset {
                    minutes: next,
                    label,
                };
                s.config.personalization.clock.sanitize();
            }
            Action::EditToggle24h => {
                s.config.personalization.clock.use_24h = !s.config.personalization.clock.use_24h;
            }
            Action::EditToggleSeconds => {
                s.config.personalization.clock.show_seconds =
                    !s.config.personalization.clock.show_seconds;
            }
            Action::EditToggleTzTag => {
                s.config.personalization.clock.show_tz_tag =
                    !s.config.personalization.clock.show_tz_tag;
            }
            _ => persist = false,
        }
        self.hits.clear();
        if persist {
            persist_personalization(s);
        }
    }
}

fn seek_percent(rect: Rect, x: f32) -> f32 {
    100. * ((x - rect.left) / (rect.right - rect.left)).clamp(0., 1.)
}

enum Effect {
    None,
    Style(IslandStyle),
    TogglePeekPin(bool),
    Settings,
    Media(MediaCommand),
    Mute,
    SetVolume(u8),
    SetOutputDevice(String),
    Copy(String),
    OpenShelf(String, bool),
    DragOutShelf(usize, String),
    OpenUrl(String),
    SyncNotifications,
    OpenNotificationApp(xz_core::NotificationItem),
    LaunchWidget(String),
    CloseWidget(String),
    ToggleWidget(String),
    CloseAllWidgets,
    UpdateWidget(String, WidgetQuickOp),
    AiSend(String),
    AiStop,
    AiClear,
}

enum WidgetQuickOp {
    SetTheme(xz_core::WidgetTheme),
    SetOpacity(f32),
    ToggleAutoStart,
    ResetSize,
}

impl Effect {
    fn run(self, runtime: &SharedRuntime, callbacks: &NotchCallbacks) {
        match self {
            Self::None => {}
            Self::Style(style) => {
                update_config(runtime, |cfg| cfg.personalization.island_style = style)
            }
            Self::TogglePeekPin(pinned) => {
                update_config(runtime, |cfg| cfg.personalization.peek_pinned = pinned)
            }
            Self::Settings => (callbacks.on_open_settings)(),
            Self::Media(cmd) => (callbacks.on_media_cmd)(cmd),
            Self::Mute => apply_audio_command(runtime, AudioCommand::ToggleMute),
            Self::SetVolume(percent) => {
                apply_audio_command(runtime, AudioCommand::SetVolume(percent))
            }
            Self::SetOutputDevice(id) => {
                apply_audio_command(runtime, AudioCommand::SetOutputDevice(id))
            }
            Self::Copy(text) => {
                if let Err(error) = write_clipboard_text(&text) {
                    eprintln!("XzIsland could not copy clipboard history: {error}");
                }
            }
            Self::OpenShelf(path, reveal) => open_shelf_item(&path, reveal),
            Self::DragOutShelf(index, path) => {
                let p = PathBuf::from(&path);
                if p.exists() {
                    let outcome = ole_dnd::start_file_drag_out(&[p]);
                    if outcome.dropped {
                        if let Ok(mut s) = runtime.lock() {
                            if (outcome.moved || s.config.toolbox.auto_remove_shelf_after_drag)
                                && index < s.shelf.len()
                                && s.shelf[index].path == path
                            {
                                let mut items = s.shelf.clone();
                                items.remove(index);
                                commit_shelf(&mut s, items);
                            }
                        }
                    }
                }
            }
            Self::OpenUrl(url) => open_public_https_url(&url),
            Self::SyncNotifications => {
                xz_bridges::notifications::sync_runtime_notifications_to_store(runtime);
            }
            Self::OpenNotificationApp(item) => {
                xz_bridges::notifications::sync_runtime_notifications_to_store(runtime);
                let runtime_bg = std::sync::Arc::clone(runtime);
                let _ = std::thread::Builder::new()
                    .name("xz-island-notif-launch".into())
                    .spawn(move || {
                        let outcome = xz_bridges::app_launcher::open_notification_target(
                            &item.entry.app_name,
                            &item.raw_source,
                            &item.entry.title,
                            &item.entry.body,
                            item.verify_url.as_deref(),
                            item.from_phone_link,
                        );
                        if let xz_bridges::app_launcher::LaunchOutcome::UnsupportedOnWindows(name) =
                            outcome
                        {
                            if let Ok(mut s) = runtime_bg.lock() {
                                let lang = xz_core::UiLang::from_code(&s.config.general.language);
                                let now = xz_core::unix_time_ms();
                                s.hud = Some(xz_core::TransientHud {
                                    kind: HudKind::Notice,
                                    value: 1.0,
                                    label: name.clone(),
                                    detail: xz_core::tr(
                                        lang,
                                        "未检测到该软件的 Windows 客户端",
                                        "No compatible Windows app found",
                                    )
                                    .into(),
                                    expires_at_ms: now + 3500,
                                    total_duration_ms: 3500,
                                    verify_url: None,
                                    notice_id: None,
                                    app_name: name,
                                });
                            }
                        }
                    });
            }
            Self::LaunchWidget(id) => {
                if id.starts_with("builtin.") || id == "com.xzisland.mac_dock" {
                    let mapped = if id == "com.xzisland.mac_dock" {
                        crate::mac_dock::MAC_DOCK_WIDGET_ID
                    } else {
                        id.as_str()
                    };
                    let _ = crate::widget_host::dispatch_builtin_widget_command("OPEN", mapped);
                } else if let Ok(exe) = std::env::current_exe() {
                    let _ = std::process::Command::new(exe)
                        .args(["--widget", id.as_str()])
                        .spawn();
                }
            }
            Self::CloseWidget(id) => {
                if id.starts_with("builtin.") || id == "com.xzisland.mac_dock" {
                    let mapped = if id == "com.xzisland.mac_dock" {
                        crate::mac_dock::MAC_DOCK_WIDGET_ID
                    } else {
                        id.as_str()
                    };
                    let _ = crate::widget_host::dispatch_builtin_widget_command("CLOSE", mapped);
                } else {
                    let suffix = format!("[{id}]");
                    let _ = environment::close_window_by_suffix(&suffix);
                }
            }
            Self::ToggleWidget(id) => {
                if id.starts_with("builtin.") || id == "com.xzisland.mac_dock" {
                    let mapped = if id == "com.xzisland.mac_dock" {
                        crate::mac_dock::MAC_DOCK_WIDGET_ID
                    } else {
                        id.as_str()
                    };
                    let _ = crate::widget_host::dispatch_builtin_widget_command("TOGGLE", mapped);
                } else {
                    let suffix = format!("[{id}]");
                    if environment::is_window_open_by_suffix(&suffix) {
                        let _ = environment::close_window_by_suffix(&suffix);
                    } else if let Ok(exe) = std::env::current_exe() {
                        let _ = std::process::Command::new(exe)
                            .args(["--widget", id.as_str()])
                            .spawn();
                    }
                }
            }
            Self::CloseAllWidgets => {
                let _ = crate::widget_host::dispatch_builtin_widget_command("CLOSE_ALL", "");
                environment::close_windows_with_title_prefix(crate::WIDGET_TITLE_PREFIX);
            }
            Self::AiSend(prompt) => {
                spawn_island_ai_send(runtime.clone(), prompt);
            }
            Self::AiStop => {
                cancel_active_island_ai();
                if let Ok(mut s) = runtime.lock() {
                    s.ai_generating = false;
                }
            }
            Self::AiClear => {
                cancel_active_island_ai();
                if let Ok(mut s) = runtime.lock() {
                    s.ai_messages.clear();
                    s.ai_generating = false;
                }
                let _ = xz_core::save_shared_ai_chat(&xz_core::SharedAiChatStore::default());
            }
            Self::UpdateWidget(id, op) => {
                let mut cfg = xz_core::load_widget_config(&id);
                match op {
                    WidgetQuickOp::SetTheme(theme) => cfg.theme = theme,
                    WidgetQuickOp::SetOpacity(opacity) => cfg.opacity = opacity,
                    WidgetQuickOp::ToggleAutoStart => cfg.auto_start = !cfg.auto_start,
                    WidgetQuickOp::ResetSize => {
                        cfg.width = None;
                        cfg.height = None;
                    }
                }
                if let Err(error) = xz_core::save_widget_config(&cfg) {
                    eprintln!("XzIsland widget quick setting save failed: {error}");
                } else {
                    environment::broadcast_reload_config();
                }
            }
        }
    }
}

fn otp_hud_key(hud: &xz_core::TransientHud) -> (u64, String) {
    (
        hud.expires_at_ms,
        format!(
            "{:?}|{}|{}|{}",
            hud.kind,
            hud.label,
            hud.detail,
            hud.verify_url.as_deref().unwrap_or("")
        ),
    )
}

fn island_ai_cancel_slot(
) -> &'static std::sync::Mutex<(u64, Option<std::sync::Arc<std::sync::atomic::AtomicBool>>)> {
    static SLOT: OnceLock<
        std::sync::Mutex<(u64, Option<std::sync::Arc<std::sync::atomic::AtomicBool>>)>,
    > = OnceLock::new();
    SLOT.get_or_init(|| std::sync::Mutex::new((0, None)))
}

fn cancel_active_island_ai() {
    if let Ok(mut guard) = island_ai_cancel_slot().lock() {
        guard.0 = guard.0.wrapping_add(1);
        if let Some(flag) = guard.1.take() {
            flag.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }
}

fn begin_island_ai_generation() -> (u64, std::sync::Arc<std::sync::atomic::AtomicBool>) {
    let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut guard = island_ai_cancel_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(prev) = guard.1.take() {
        prev.store(true, std::sync::atomic::Ordering::SeqCst);
    }
    guard.0 = guard.0.wrapping_add(1).max(1);
    let gen = guard.0;
    guard.1 = Some(flag.clone());
    (gen, flag)
}

fn is_current_island_ai_generation(gen: u64) -> bool {
    island_ai_cancel_slot().lock().is_ok_and(|g| g.0 == gen)
}

fn spawn_island_ai_send(runtime: SharedRuntime, prompt: String) {
    let trimmed = prompt.trim().to_owned();
    if trimmed.is_empty() {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("xz-island-ai-send".into())
        .spawn(move || {
            let now = xz_core::unix_time_ms();
            let (gen, cancel) = begin_island_ai_generation();
            let model_msg_id = format!("m-{now}-{gen}");
            let (cfg, history) = {
                let Ok(mut s) = runtime.lock() else {
                    return;
                };
                s.ai_messages.push(xz_core::AiChatMessage {
                    id: format!("u-{now}-{gen}"),
                    role: "user".to_owned(),
                    content: trimmed.clone(),
                    timestamp_ms: now,
                    streaming: false,
                    error: None,
                });
                let hist = s.ai_messages.clone();
                s.ai_messages.push(xz_core::AiChatMessage {
                    id: model_msg_id.clone(),
                    role: "model".to_owned(),
                    content: String::new(),
                    timestamp_ms: now + 1,
                    streaming: true,
                    error: None,
                });
                s.ai_generating = true;
                (s.config.ai.clone(), hist)
            };
            let _ = crate::RenderWakeup::Redraw.post();

            let rt_delta = runtime.clone();
            let msg_id_delta = model_msg_id.clone();
            let res = xz_bridges::gemini::stream_chat(&cfg, &history, cancel, move |delta| {
                if !is_current_island_ai_generation(gen) {
                    return;
                }
                if let Ok(mut s) = rt_delta.lock() {
                    if let Some(msg) = s.ai_messages.iter_mut().find(|m| m.id == msg_id_delta) {
                        msg.content.push_str(&delta);
                        msg.streaming = true;
                    }
                }
                let _ = crate::RenderWakeup::Redraw.post();
            });
            if !is_current_island_ai_generation(gen) {
                return;
            }
            if let Ok(mut s) = runtime.lock() {
                if let Some(msg) = s.ai_messages.iter_mut().find(|m| m.id == model_msg_id) {
                    msg.streaming = false;
                    match res {
                        Ok(full) => {
                            if !full.is_empty() {
                                msg.content = full;
                            }
                        }
                        Err(err) => {
                            msg.error = Some(err.clone());
                            if msg.content.is_empty() {
                                msg.content = format!("请求失败：{err}");
                            }
                        }
                    }
                }
                s.ai_generating = false;
                let prev = xz_core::load_shared_ai_chat();
                let _ = xz_core::save_shared_ai_chat(&xz_core::SharedAiChatStore {
                    revision: prev.revision.wrapping_add(1),
                    messages: s.ai_messages.clone(),
                });
            }
            let _ = crate::RenderWakeup::Redraw.post();
        });
}

fn open_public_https_url(url: &str) {
    let Ok(valid) = xz_core::validate_public_https_url(url) else {
        return;
    };
    let _ = xz_bridges::shell_launch::open_target_detached(&valid);
}

fn open_shelf_item(path: &str, reveal: bool) {
    let path = std::path::Path::new(path);
    if !path.is_absolute() || !path.exists() {
        return;
    }
    if reveal {
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        let name = PCWSTR(wide.as_ptr());
        unsafe {
            let mut pidl = std::ptr::null_mut();
            if SHParseDisplayName(name, None, &mut pidl, 0, None).is_ok() && !pidl.is_null() {
                let _ = SHOpenFolderAndSelectItems(pidl, None, 0);
                CoTaskMemFree(Some(pidl.cast()));
            }
        }
    } else {
        let _ = xz_bridges::shell_launch::open_target_detached(&path.to_string_lossy());
    }
}

fn update_config(runtime: &SharedRuntime, update: impl FnOnce(&mut AppConfig)) {
    match xz_core::update_config(update) {
        Ok(latest) => {
            if let Ok(mut s) = runtime_lock(runtime) {
                s.config = latest;
            }
            environment::broadcast_reload_config();
        }
        Err(error) => eprintln!("XzIsland configuration save failed: {error}"),
    }
}

fn content_for(state: NotchState, style: IslandStyle) -> NotchState {
    if state == NotchState::Dormant && style == IslandStyle::Capsule {
        NotchState::HoverPeek
    } else {
        state
    }
}

fn cursor() -> POINT {
    let mut point = POINT::default();
    let _ = unsafe { GetCursorPos(&mut point) };
    point
}

fn pump() -> Option<Vec<Event>> {
    let mut message = MSG::default();
    unsafe {
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            if message.message == WM_QUIT {
                return None;
            }
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    Some(EVENTS.with_borrow_mut(std::mem::take))
}

fn snapshot_for_render(
    s: &RuntimeSnapshot,
    content: NotchState,
    lyrics_mode: bool,
    immersive_music: bool,
) -> RuntimeSnapshot {
    let show_lyrics = (lyrics_mode && content == NotchState::ExpandedPanel)
        || (immersive_music && content == NotchState::HoverPeek);
    let clipboard_count = match (content, s.active_tab) {
        (NotchState::ExpandedPanel, NotchTab::Clipboard) => s.clipboard.len(),
        _ => 0,
    };
    let notifications =
        if content == NotchState::ExpandedPanel && s.active_tab == NotchTab::Notifications {
            s.notifications.clone()
        } else {
            Vec::new()
        };
    let workbench = s.active_tab == NotchTab::Workbench;
    RuntimeSnapshot {
        config: s.config.clone(),
        state: s.state,
        active_tab: s.active_tab,
        hover_view: s.hover_view,
        toggles: s.toggles.clone(),
        fullscreen_active: s.fullscreen_active,
        on_battery: s.on_battery,
        monitor_refresh_hz: s.monitor_refresh_hz,
        media: xz_core::MediaSnapshot {
            is_playing: s.media.is_playing,
            title: s.media.title.clone(),
            artist: s.media.artist.clone(),
            album: if show_lyrics {
                s.media.album.clone()
            } else {
                String::new()
            },
            source_app: s.media.source_app.clone(),
            duration_sec: s.media.duration_sec,
            position_sec: s.media.position_sec,
            thumbnail_bytes: std::sync::Arc::from([]),
            artwork_hash: s.media.artwork_hash,
        },
        media_sessions: s.media_sessions.clone(),
        active_media_session: s.active_media_session,
        audio_outputs: s.audio_outputs.clone(),
        audio_peak: s.audio_peak,
        audio_spectrum: s.audio_spectrum,
        audio_spectrum_active: s.audio_spectrum_active,
        sleep_timer_remaining_sec: s.sleep_timer_remaining_sec,
        lyrics: if show_lyrics {
            let active = xz_bridges::lyrics::active_lyric_index(
                &s.lyrics.lines,
                renderer::lyric_position_ms(s),
            );
            xz_core::LyricsSnapshot {
                track_key: s.lyrics.track_key.clone(),
                status: s.lyrics.status,
                applied_offset_ms: s.lyrics.applied_offset_ms,
                lines: s.lyrics.lines[renderer::visible_lyric_range(s.lyrics.lines.len(), active)]
                    .to_vec(),
            }
        } else {
            Default::default()
        },
        browser_cc: s.browser_cc.clone(),
        ai_messages: if s.active_tab == NotchTab::AiChat {
            s.ai_messages.clone()
        } else {
            Vec::new()
        },
        ai_generating: s.ai_generating,
        system: s.system.clone(),
        notifications,
        clipboard: s
            .clipboard
            .iter()
            .take(clipboard_count)
            .map(|entry| xz_core::ClipboardEntry {
                id: entry.id.clone(),
                text: entry.text.chars().take(300).collect(),
                source_app: entry.source_app.clone(),
                timestamp_ms: entry.timestamp_ms,
            })
            .collect(),
        workbench_view: s.workbench_view,
        pomodoro: s.pomodoro.clone(),
        shelf: if workbench {
            s.shelf.clone()
        } else {
            Vec::new()
        },
        notes: if workbench
            || (content == NotchState::ExpandedPanel && s.active_tab == NotchTab::Home)
        {
            s.notes.clone()
        } else {
            Vec::new()
        },
        hud: s.hud.clone(),
        privacy: s.privacy.clone(),
        bluetooth_devices: s.bluetooth_devices.clone(),
        peripheral_batteries: s.peripheral_batteries.clone(),
        display_brightness: s.display_brightness,
        wallpaper_palette: s.wallpaper_palette,
        perf: s.perf.clone(),
    }
}

fn frame_signature(
    s: &RuntimeSnapshot,
    frame: &Frame,
    sample: Option<&BackdropFrame>,
    now_ms: u64,
) -> u64 {
    let mut hash = DefaultHasher::new();
    (
        frame.state as u8,
        frame.unread,
        frame.theme as u8,
        frame.liquid_light,
        (frame.liquid_luma * 20.0).round() as u8,
        frame.peek_pinned,
    )
        .hash(&mut hash);
    if frame.state == NotchState::Dormant {
        return hash.finish();
    }
    if let Some(sample) = sample {
        sample.width.hash(&mut hash);
        sample.height.hash(&mut hash);
        sample.seq.hash(&mut hash);
    }
    (
        now_ms
            / if s.config.personalization.clock.show_seconds && frame.state != NotchState::Dormant {
                1_000
            } else {
                60_000
            },
        s.active_tab as u8,
        s.hover_view as u8,
        s.active_media_session,
        s.sleep_timer_remaining_sec,
        frame.page,
        frame.lyrics_mode,
        frame.audio_pane,
        frame.immersive_music,
        frame.handle_hover,
    )
        .hash(&mut hash);
    (
        frame.file_drag_hovering,
        frame.shelf_locked,
        frame.widgets_popover,
        frame.volume_scrub.map(|v| {
            (
                (v.volume * 100.0).round() as u8,
                (v.open * 100.0).round() as u8,
            )
        }),
    )
        .hash(&mut hash);
    (
        frame.edit.active,
        frame.edit.layer.map(|l| l as u8),
        frame.edit.add_drawer_open,
        (frame.edit.add_scroll * 4.0).round() as i32,
        frame.edit.settings_open,
        frame.edit.selected.map(|sel| match sel {
            EditTarget::Peek(i) => (0u8, i),
            EditTarget::Home(i) => (1u8, i),
        }),
    )
        .hash(&mut hash);
    let clock = &s.config.personalization.clock;
    (
        clock.use_24h,
        clock.show_seconds,
        clock.show_tz_tag,
        match &clock.timezone {
            ClockTimezone::System => (0u8, 0i16, ""),
            ClockTimezone::UtcOffset { minutes, label } => (1u8, *minutes, label.as_str()),
        },
    )
        .hash(&mut hash);
    for item in &s.config.personalization.peek_bar.items {
        (
            item.kind as u8,
            item.enabled,
            item.size_tier as u8,
            item.zone as u8,
            item.width_weight.to_bits(),
        )
            .hash(&mut hash);
    }
    for item in &s.config.personalization.home_layout.modules {
        (
            item.kind as u8,
            item.enabled,
            item.size_tier as u8,
            item.width_weight.to_bits(),
        )
            .hash(&mut hash);
    }
    if frame.edit.active {
        (frame.edit.jiggle_phase * 20.)
            .round()
            .to_bits()
            .hash(&mut hash);
    }
    s.toggles.hash(&mut hash);
    s.pomodoro.hash(&mut hash);
    s.privacy.hash(&mut hash);
    (
        s.config.browser_cc.enabled,
        s.config.browser_cc.show_on_island,
        s.browser_cc.active,
        &s.browser_cc.source,
        &s.browser_cc.channel,
        &s.browser_cc.text,
        &s.browser_cc.secondary,
        s.browser_cc.history.len(),
    )
        .hash(&mut hash);
    s.bluetooth_devices.hash(&mut hash);
    s.peripheral_batteries.hash(&mut hash);
    s.display_brightness.hash(&mut hash);
    s.wallpaper_palette.wallpaper_stamp.hash(&mut hash);
    s.wallpaper_palette.source_rgb.hash(&mut hash);
    (
        s.config.personalization.liuli_dynamic_color,
        s.config.personalization.liuli_blur_strength.to_bits(),
        s.config.personalization.liuli_saturation.to_bits(),
        s.config.personalization.liuli_glass_opacity.to_bits(),
        s.config.personalization.liuli_rim_glow.to_bits(),
        s.config.personalization.liquid_glass_opacity.to_bits(),
        s.config.personalization.glass_refraction.to_bits(),
        s.config.personalization.effective_liquid_glass_engine() as u8,
    )
        .hash(&mut hash);
    for rem in frame.edit.removing.into_iter().flatten() {
        let (kind_tag, idx) = match rem.target {
            EditTarget::Peek(i) => (1u8, i),
            EditTarget::Home(i) => (2u8, i),
        };
        (kind_tag, idx, (rem.progress * 1000.0).round() as i32).hash(&mut hash);
    }
    let sys = &s.system;
    (
        sys.battery_percent,
        sys.battery_charging,
        sys.mic_muted,
        sys.mic_active,
        sys.volume_percent,
        sys.muted,
        sys.gpu_percent.map(f32::to_bits),
    )
        .hash(&mut hash);
    [
        sys.cpu_percent,
        sys.cpu_freq_ghz,
        sys.gpu_vram_used_gb,
        sys.gpu_vram_total_gb,
        sys.memory_used_gb,
        sys.memory_total_gb,
        sys.memory_percent,
        sys.download_bps,
        sys.upload_bps,
        sys.disk_read_bps,
        sys.disk_write_bps,
    ]
    .map(f32::to_bits)
    .hash(&mut hash);
    let media = &s.media;
    (
        &media.title,
        &media.artist,
        &media.album,
        &media.source_app,
        media.duration_sec.to_bits(),
        media.position_sec.to_bits(),
    )
        .hash(&mut hash);
    if frame.state == NotchState::ExpandedPanel {
        match s.active_tab {
            NotchTab::Home => {
                s.media_sessions.hash(&mut hash);
                if frame.audio_pane {
                    s.audio_outputs.hash(&mut hash);
                }
            }
            NotchTab::Notifications => {
                s.notifications.hash(&mut hash);
                frame.notifications_scroll.to_bits().hash(&mut hash);
            }
            NotchTab::Clipboard => {
                s.clipboard.len().hash(&mut hash);
                for item in &s.clipboard {
                    (
                        &item.id,
                        &item.source_app,
                        &item.text.as_bytes()[..item.text.len().min(1200)],
                    )
                        .hash(&mut hash);
                }
            }
            NotchTab::Workbench => {
                (s.workbench_view as u8).hash(&mut hash);
                s.shelf.hash(&mut hash);
                s.notes.hash(&mut hash);
            }
            NotchTab::System => {
                frame.sys_history_tick.hash(&mut hash);
                frame.sys_subtab.hash(&mut hash);
                (frame.sys_subtab_slide * 100.0)
                    .round()
                    .to_bits()
                    .hash(&mut hash);
                s.system.uptime_secs.hash(&mut hash);
                s.system.process_count.hash(&mut hash);
                s.system.cpu_percent.to_bits().hash(&mut hash);
                s.system.gpu_percent.map(f32::to_bits).hash(&mut hash);
                s.system.gpu_vram_used_gb.to_bits().hash(&mut hash);
                s.system.download_bps.to_bits().hash(&mut hash);
                s.system.top_cpu_processes.len().hash(&mut hash);
                s.system.top_mem_processes.len().hash(&mut hash);
            }
            NotchTab::Plugins => {}
            NotchTab::AiChat => {
                s.ai_generating.hash(&mut hash);
                s.ai_messages.hash(&mut hash);
                frame.ai_scroll.to_bits().hash(&mut hash);
            }
        }
    }
    if frame.lyrics_mode || frame.lyrics_blend > 0. || frame.immersive_music {
        s.lyrics.hash(&mut hash);
    }
    hash.finish()
}

fn runtime_lock(runtime: &SharedRuntime) -> Result<std::sync::MutexGuard<'_, RuntimeSnapshot>> {
    runtime
        .lock()
        .map_err(|_| Error::new(E_FAIL, "XzIsland runtime lock was poisoned"))
}

pub(crate) fn run(
    runtime: SharedRuntime,
    plugins: SharedPlugins,
    callbacks: NotchCallbacks,
) -> Result<()> {
    let _thread = ThreadContext::enter_ole()?;
    let mut placement = Placement::select(&*runtime_lock(&runtime)?, cursor(), None, true)?;
    let host = Host::create(placement)?;
    let ole_drop = OleDropGuard::register(host.hwnd).ok();
    let create = |pos: Placement, config: &AppConfig| {
        let p = &config.personalization;
        Graphics::new(
            host.hwnd,
            pos.width as u32,
            pos.height as u32,
            pos.dpi,
            config.performance.gpu_preference,
            p.font_scale,
            p.bold_text,
            p.font_preset,
            &p.custom_font_family,
        )
    };
    let (mut graphics, mut active_gpu_pref) = {
        let s = runtime_lock(&runtime)?;
        unsafe { DragAcceptFiles(host.hwnd, s.config.toolbox.enable_file_shelf) };
        (
            Some(create(placement, &s.config)?),
            s.config.performance.gpu_preference,
        )
    };
    let can_capture = exclude_from_capture(host.hwnd);
    let backdrop = BackdropWorker::new();
    let mut luminance = LuminanceTracker::default();
    let mut island_liquid_luma = 0.24_f32;
    let mut island_liquid_luma_ready = false;
    let mut island_liquid_light = false;
    let mut last_sample = None;
    let mut last_glint: Option<(f32, f32)> = None;
    let mut last_region = None;
    let timer = Timer::new();
    let mut timer_resolution = TimerResolution::default();
    probe_notifications(runtime.clone());

    let mut animator = NotchAnimator::new(&runtime_lock(&runtime)?.config.personalization);
    let mut interaction = Interaction::new();
    let start = Instant::now();
    let (mut last_step, mut last_draw, mut next_display) = (start, None::<Instant>, start);
    let mut frame_state = NotchState::Dormant;
    let mut content_state = NotchState::Dormant;
    let mut hardware_hidden = true;
    let mut last_activity = (false, false);
    let mut glow_since = None;
    let mut waveform: [SpringChannel; 6] = std::array::from_fn(|_| SpringChannel::new(0.));
    let mut trim_pending = false;
    let mut dirty = true;
    let mut next_frame = start;
    let mut last_signature = None;
    let mut popup: Option<Popup> = None;
    let mut wheel_hook = BrowserWheelHook::default();
    let _fg_wake_guard = ForegroundWakeGuard::install(host.hwnd);
    let mut file_drag_hovering = false;
    let mut file_drag_restore_state: Option<NotchState> = None;
    let mut prev_left_down = false;
    let mut left_drag_from_below_top = false;
    let mut active_backdrop_until: Option<Instant> = None;
    let mut last_live_poll = start;
    let mut gpu_liquid_failed = false;
    let mut last_ai_blink_phase = false;

    while let Some(events) = pump() {
        let now = Instant::now();
        let now_ms = xz_core::unix_time_ms();
        let mouse = cursor();
        let mut reload_graphics_config = false;
        let mut inspect_display = now >= next_display;
        let mut force_geometry = false;
        let mut woke_from_browser_wheel = false;
        if let Some(guard) = &ole_drop {
            for ole_ev in guard.drain() {
                match ole_ev {
                    OleDropEvent::Enter => {
                        let mut s = runtime_lock(&runtime)?;
                        if s.config.toolbox.enable_file_shelf {
                            if !file_drag_hovering {
                                file_drag_restore_state = Some(s.state);
                            }
                            file_drag_hovering = true;
                            interaction.leave = None;
                            if s.state == NotchState::Dormant {
                                s.state = NotchState::HoverPeek;
                            }
                            dirty = true;
                        }
                    }
                    OleDropEvent::Leave => {
                        if file_drag_hovering {
                            file_drag_hovering = false;
                            if let Some(prev) = file_drag_restore_state.take() {
                                let mut s = runtime_lock(&runtime)?;
                                if prev == NotchState::Dormant {
                                    s.state = NotchState::Dormant;
                                }
                            }
                            dirty = true;
                        }
                    }
                    OleDropEvent::Drop(paths) => {
                        file_drag_hovering = false;
                        file_drag_restore_state = None;
                        let incoming: Vec<_> = paths.into_iter().filter_map(shelf_item).collect();
                        if !incoming.is_empty() {
                            let mut s = runtime_lock(&runtime)?;
                            if s.config.toolbox.enable_file_shelf {
                                let mut items = s.shelf.clone();
                                for item in incoming.into_iter().rev() {
                                    items.retain(|stored| stored.path != item.path);
                                    items.insert(0, item);
                                }
                                items.truncate(xz_core::SHELF_LIMIT);
                                if commit_shelf(&mut s, items)
                                    && s.config.toolbox.enable_workbench_tab
                                {
                                    interaction.finish_press(&mut s);
                                    interaction.select_tab(&mut s, NotchTab::Workbench);
                                    interaction
                                        .select_workbench_view(&mut s, WorkbenchView::FileShelf);
                                    interaction.leave = None;
                                    s.state = NotchState::ExpandedPanel;
                                }
                            }
                        }
                        dirty = true;
                    }
                }
            }
        }
        if let Some(menu) = &mut popup {
            match menu.update() {
                Ok((true, command)) => {
                    drop(popup.take());
                    if let Some(command) = command {
                        use tray_popup::Command;
                        match command {
                            Command::Style(style) => Effect::Style(style).run(&runtime, &callbacks),
                            Command::Theme(theme) => update_config(&runtime, |cfg| {
                                cfg.personalization.theme_mode = theme
                            }),
                            Command::Fps(mode) => {
                                update_config(&runtime, |cfg| cfg.performance.fps_mode = mode)
                            }
                            Command::UnlockLyrics => update_config(&runtime, |cfg| {
                                cfg.personalization.desktop_lyrics_locked = false;
                            }),
                            Command::Visibility => update_config(&runtime, |cfg| {
                                cfg.general.island_visible = !cfg.general.island_visible;
                            }),
                            Command::ReloadPlugins => (callbacks.on_reload_plugins)(),
                            Command::Settings => (callbacks.on_open_settings)(),
                            Command::Exit => {
                                (callbacks.on_exit)();
                                return Ok(());
                            }
                        }
                        dirty = true;
                    }
                }
                Ok((false, _)) => {}
                Err(error) => {
                    eprintln!("XzIsland tray popup render failed: {error}");
                    drop(popup.take());
                }
            }
        }
        for event in events {
            let escape = matches!(event, Event::KeyDown(VK_ESCAPE));
            match event {
                Event::Move(..) if interaction.tracker.is_none() => continue,
                Event::Release(..) | Event::Cancel if interaction.tracker.is_none() => continue,
                Event::Wake(RenderWakeup::Shutdown) => return Ok(()),
                Event::Wake(RenderWakeup::ShowTrayMenu(x, y)) => {
                    drop(popup.take());
                    let config = runtime_lock(&runtime)?.config.clone();
                    match Popup::show(x, y, &config) {
                        Ok(menu) => popup = Some(menu),
                        Err(error) => eprintln!("XzIsland tray popup could not open: {error}"),
                    }
                    continue;
                }
                Event::Wake(RenderWakeup::ReloadConfig | RenderWakeup::ReloadPlugins) => {
                    if matches!(event, Event::Wake(RenderWakeup::ReloadConfig)) {
                        renderer::invalidate_widget_config_cache();
                        xz_bridges::notify_config_changed();
                        let mut s = runtime_lock(&runtime)?;
                        interaction.finish_press(&mut s);
                        s.config = xz_core::load_config();
                        if !s.ai_generating {
                            let chat = xz_core::load_shared_ai_chat();
                            if !chat.messages.is_empty() || s.ai_messages.is_empty() {
                                s.ai_messages = chat.messages;
                            }
                        }
                        unsafe { DragAcceptFiles(host.hwnd, s.config.toolbox.enable_file_shelf) };
                        interaction.hover.since = None;
                        interaction.hits.clear();
                        reload_graphics_config = true;
                        drop(s);
                        inspect_display = true;
                        force_geometry = true;
                    }
                    (callbacks.on_reload_plugins)();
                    if let Ok(cards) = plugins.lock() {
                        interaction.refresh_open_widgets(&cards);
                    }
                }
                Event::Wake(RenderWakeup::ReloadNotifications) => {
                    xz_bridges::notifications::reload_runtime_notifications_from_store(&runtime);
                }
                Event::Wake(RenderWakeup::Redraw) => {}
                Event::Wake(RenderWakeup::ToggleVisibility) => {
                    let mut s = runtime_lock(&runtime)?;
                    s.config.general.island_visible = !s.config.general.island_visible;
                }
                Event::Display => {
                    inspect_display = true;
                    force_geometry = true;
                }
                Event::DropFiles(paths) => {
                    if !runtime_lock(&runtime)?.config.toolbox.enable_file_shelf {
                        continue;
                    }
                    let incoming: Vec<_> = paths.into_iter().filter_map(shelf_item).collect();
                    if incoming.is_empty() {
                        continue;
                    }
                    let mut s = runtime_lock(&runtime)?;
                    if !s.config.toolbox.enable_file_shelf {
                        continue;
                    }
                    let mut items = s.shelf.clone();
                    for item in incoming.into_iter().rev() {
                        items.retain(|stored| stored.path != item.path);
                        items.insert(0, item);
                    }
                    items.truncate(xz_core::SHELF_LIMIT);
                    if commit_shelf(&mut s, items) && s.config.toolbox.enable_workbench_tab {
                        interaction.finish_press(&mut s);
                        interaction.select_tab(&mut s, NotchTab::Workbench);
                        interaction.select_workbench_view(&mut s, WorkbenchView::FileShelf);
                        interaction.leave = None;
                        s.state = NotchState::ExpandedPanel;
                    }
                }
                _ => {
                    let hit_point = match event {
                        Event::Down(x, y, _)
                        | Event::RightClick(x, y)
                        | Event::MiddleClick(x, y) => Some((x, y)),
                        Event::Wheel(_, x, y) => Some((x - placement.x, y - placement.y)),
                        _ => None,
                    };
                    if let Some((x, y)) = hit_point {
                        let scale = placement.scale();
                        let inside = HIT_SHAPE.with_borrow(|hit| {
                            hit.as_ref().is_some_and(|(pos, shape)| {
                                *pos == placement
                                    && shape.contains(x as f32 / scale, y as f32 / scale)
                            })
                        });
                        if !inside {
                            if matches!(event, Event::Down(..))
                                && unsafe { GetCapture() } == host.hwnd
                            {
                                let _ = unsafe { ReleaseCapture() };
                            }
                            continue;
                        }
                    }
                    let effect = {
                        let mut s = runtime_lock(&runtime)?;
                        if matches!(
                            event,
                            Event::Down(..)
                                | Event::Click(..)
                                | Event::RightClick(..)
                                | Event::MiddleClick(..)
                        ) && should_block_dormant_pointer_input(
                            &s,
                            interaction.hover.browser_maximized,
                        ) {
                            if unsafe { GetCapture() } == host.hwnd {
                                let _ = unsafe { ReleaseCapture() };
                            }
                            continue;
                        }
                        let cards = plugins
                            .lock()
                            .map_err(|_| Error::new(E_FAIL, "XzIsland plugin lock was poisoned"))?;
                        let previous = (s.state, s.active_tab, s.hover_view, interaction.page);
                        let browser_wake = matches!(event, Event::BrowserWheelWake(_));
                        let event = match event {
                            Event::Wheel(delta, x, y) => {
                                Event::Wheel(delta, x - placement.x, y - placement.y)
                            }
                            event => event,
                        };
                        let down = matches!(event, Event::Down(..));
                        let effect = interaction.event(event, placement, &mut s, &cards);
                        if browser_wake && s.state != previous.0 {
                            woke_from_browser_wheel = true;
                        }
                        if s.config.personalization.enable_liquid_motion {
                            if down {
                                animator.trigger_press_recoil();
                            }
                            if (previous.1, previous.2, previous.3)
                                != (s.active_tab, s.hover_view, interaction.page)
                                || (browser_wake && s.state != previous.0)
                            {
                                animator.trigger_pulse();
                            }
                        }
                        effect
                    };
                    let committed_style = matches!(effect, Effect::Style(_));
                    effect.run(&runtime, &callbacks);
                    if (committed_style || escape && interaction.tracker.is_none())
                        && unsafe { GetCapture() } == host.hwnd
                    {
                        let _ = unsafe { ReleaseCapture() };
                    }
                }
            }
            dirty = true;
        }

        inspect_display &= force_geometry || interaction.surface_drag.is_none();
        if inspect_display {
            next_display = now + DISPLAY_CHECK;
            let _ = crate::widget_host::check_and_recover_widget_host();
            let fullscreen = environment::is_fullscreen_active();
            let (prev_fullscreen, next) = {
                let mut s = runtime_lock(&runtime)?;
                let prev = s.fullscreen_active;
                s.fullscreen_active = fullscreen;
                let pl = if interaction.tracker.is_some() && !force_geometry {
                    placement
                } else {
                    Placement::select(&s, mouse, Some(placement), force_geometry)?
                };
                (prev, pl)
            };
            if prev_fullscreen != fullscreen {
                dirty = true;
            }
            let resized = (next.width, next.height, next.dpi)
                != (placement.width, placement.height, placement.dpi);
            if next != placement {
                interaction.finish_press(&mut *runtime_lock(&runtime)?);
                interaction.hits.clear();
                host.move_to(next)?;
                placement = next;
                interaction.hover.since = None;
                dirty = true;
            }
            if resized || reload_graphics_config {
                let config = runtime_lock(&runtime)?.config.clone();
                let need_recreate =
                    graphics.is_none() || active_gpu_pref != config.performance.gpu_preference;
                if need_recreate {
                    if let Some(mut old) = graphics.take() {
                        old.detach_composition_target();
                    }
                    graphics = Some(create(placement, &config)?);
                    active_gpu_pref = config.performance.gpu_preference;
                    gpu_liquid_failed = false;
                } else if let Some(g) = &mut graphics {
                    if resized
                        && g.resize(
                            placement.width.max(1) as u32,
                            placement.height.max(1) as u32,
                            placement.dpi,
                        )
                        .is_err()
                    {
                        if let Some(mut old) = graphics.take() {
                            old.detach_composition_target();
                        }
                        graphics = Some(create(placement, &config)?);
                        active_gpu_pref = config.performance.gpu_preference;
                        gpu_liquid_failed = false;
                    } else {
                        let p = &config.personalization;
                        g.rebuild_fonts(
                            p.font_scale,
                            p.bold_text,
                            p.font_preset,
                            &p.custom_font_family,
                        )?;
                    }
                }
                dirty = true;
            }
        }

        let (x, y) = placement.local(mouse);
        let inside = HIT_SHAPE.with_borrow(|hit| {
            hit.as_ref()
                .is_some_and(|(pos, shape)| *pos == placement && shape.contains(x, y))
        });
        // Reconcile capture with the physical pointer when Windows omits an outside-region move.
        if let Some(press) = interaction.tracker.as_ref().filter(|_| !inside) {
            let client = (mouse.x - placement.x, mouse.y - placement.y);
            let down = unsafe { GetAsyncKeyState(1) } < 0;
            if !down || press.pointer != (x, y) {
                let event = if down {
                    Event::Move(client.0, client.1, now)
                } else {
                    Event::Release(client.0, client.1, now)
                };
                let effect = {
                    let mut s = runtime_lock(&runtime)?;
                    let cards = plugins.lock().map(|g| g.clone()).unwrap_or_default();
                    interaction.event(event, placement, &mut s, &cards)
                };
                let stop_capture = !down || matches!(effect, Effect::Style(_));
                effect.run(&runtime, &callbacks);
                if stop_capture && unsafe { GetCapture() } == host.hwnd {
                    let _ = unsafe { ReleaseCapture() };
                }
                dirty = true;
            }
        }
        let tip = resolve_hovered_tip(
            inside && frame_state == NotchState::ExpandedPanel && interaction.tracker.is_none(),
            interaction.widgets_popover,
            &interaction.hits,
            x,
            y,
        );
        dirty |= tip.map(|(label, _)| label) != interaction.hovered_tip.map(|(label, _)| label);
        interaction.hovered_tip = tip;
        let surface_dragging = interaction.surface_drag.is_some();
        let (
            state,
            style,
            mut budget,
            island_visible_cfg,
            fullscreen_active_now,
            hidden,
            paused,
            passthrough,
            browser_notch_passthrough,
            theme,
            island_liquid_tone,
            liuli_blur,
            liuli_sat,
            motion,
            specular_glint,
            near_strip,
            unread,
            immersive_music,
            peek_pinned,
            visible_bar,
            animated,
            shelf_locked,
        ) = {
            let mut s = runtime_lock(&runtime)?;
            let toolbox_changed =
                !surface_dragging && interaction.tick_toolbox(&mut s, now, now_ms);
            s.monitor_refresh_hz = placement.refresh;
            let island_visible_cfg = s.config.general.island_visible;
            let fullscreen_active_now = s.fullscreen_active;
            let hidden =
                !island_visible_cfg || s.config.display.hide_in_fullscreen && fullscreen_active_now;
            let paused = s.config.performance.fullscreen_pause && fullscreen_active_now;
            let center = placement.width as f32 / placement.scale() * 0.5;
            let half_width = animator.current().width.min(placement.max_notch_width) * 0.5;
            let notch_rect = notch_overlap_rect(placement, half_width * 2.);
            interaction.hover.sample(
                mouse,
                y,
                now,
                s.config.display.browser_smart_guard
                    && s.config.personalization.island_style == IslandStyle::Notch
                    && !hidden
                    && !paused,
                inspect_display,
                notch_rect,
            );
            let active = (
                s.media.is_playing,
                s.notifications.iter().any(|item| !item.read),
            );
            let activity_changed = active != last_activity;
            if activity_changed && !surface_dragging {
                last_activity = active;
                dirty = true;
            }
            s.state = if hidden {
                s.toggles.pinned = false;
                interaction.hover.since = None;
                interaction.finish_press(&mut s);
                interaction.hits.clear();
                NotchState::Dormant
            } else if paused {
                interaction.hover.since = None;
                s.state
            } else if file_drag_hovering {
                interaction.leave = None;
                interaction.hover.since = None;
                if s.state == NotchState::Dormant {
                    NotchState::HoverPeek
                } else {
                    s.state
                }
            } else if woke_from_browser_wheel
                || (interaction.ai_input_focused
                    && s.state == NotchState::ExpandedPanel
                    && s.active_tab == NotchTab::AiChat)
            {
                interaction.leave = None;
                interaction.hover.since = None;
                s.state
            } else {
                let sample = HoverSample {
                    left_down: false,
                    center_offset: x - center,
                    notch_half_width: half_width,
                    speed: interaction.hover.speed,
                    browser_maximized: interaction.hover.browser_maximized
                        && s.config.personalization.island_style == IslandStyle::Notch,
                };
                interaction.update(&s, inside && popup.is_none(), sample, now)
            };
            if paused {
                interaction.finish_press(&mut s);
            } else if !hidden {
                dirty |= interaction.track_drag(now, &mut s);
            }
            let immersive_music = interaction.immersive_music(&s);
            let p = &s.config.personalization;
            let browser_notch_passthrough = should_passthrough_for_browser(
                hidden,
                paused,
                p.island_style,
                s.state,
                p.peek_pinned,
                s.config.display.browser_smart_guard,
                interaction.hover.browser_maximized,
            );
            let lyrics_visible = (s.state == NotchState::ExpandedPanel
                && interaction.lyrics_mode
                && !interaction.audio_pane)
                || (content_for(s.state, p.island_style) == NotchState::HoverPeek
                    && immersive_music);
            interaction.update_lyrics(&s, lyrics_visible);
            let visible_bar = p.island_style == IslandStyle::Capsule || p.peek_pinned;
            dirty |= toolbox_changed && (s.state != NotchState::Dormant || visible_bar);
            interaction.audio_scroll.target = interaction
                .audio_scroll
                .target
                .min(renderer::max_audio_scroll(&s));
            let max_plugin_list = plugins
                .lock()
                .map(|cards| renderer::max_plugin_list_scroll(&cards))
                .unwrap_or(0.);
            interaction.plugin_list_scroll.target = interaction
                .plugin_list_scroll
                .target
                .clamp(0., max_plugin_list);
            let max_plugin_detail = interaction
                .plugin_detail_id
                .as_deref()
                .and_then(|id| {
                    plugins.lock().ok().and_then(|cards| {
                        cards
                            .iter()
                            .find(|c| c.enabled && c.manifest.id == id)
                            .map(renderer::max_plugin_detail_scroll)
                    })
                })
                .unwrap_or(0.);
            interaction.plugin_detail_scroll.target = interaction
                .plugin_detail_scroll
                .target
                .clamp(0., max_plugin_detail);
            interaction.notifications_scroll.target =
                interaction.notifications_scroll.target.clamp(
                    0.,
                    renderer::max_notifications_scroll(
                        &s,
                        interaction.notification_filter.as_deref(),
                    ),
                );
            interaction.clipboard_scroll.target = interaction
                .clipboard_scroll
                .target
                .min(renderer::max_clipboard_scroll(&s));
            animator.set_target(s.state, p);
            if content_for(s.state, p.island_style) == NotchState::HoverPeek
                && interaction.otp_active
            {
                if let Some(hud) = s
                    .hud
                    .as_ref()
                    .filter(|h| matches!(h.kind, HudKind::Otp | HudKind::Notice))
                {
                    let has_url = hud.verify_url.is_some();
                    let has_code = !hud.detail.trim().is_empty();
                    let min_w = if hud.kind == HudKind::Notice {
                        428.0
                    } else if has_url && has_code {
                        408.0
                    } else {
                        352.0
                    };
                    animator.width.target = animator
                        .width
                        .target
                        .max(min_w)
                        .min(placement.max_notch_width);
                    if hud.kind == HudKind::Notice && !hud.detail.trim().is_empty() {
                        animator.height.target = animator.height.target.max(56.0);
                    }
                }
            } else if content_for(s.state, p.island_style) == NotchState::HoverPeek
                && !interaction.edit.active
            {
                if let Some(cc) = renderer::active_browser_cc(&s, now_ms) {
                    animator.width.target = animator
                        .width
                        .target
                        .max(436.0)
                        .min(placement.max_notch_width);
                    if !cc.secondary.trim().is_empty() {
                        animator.height.target = animator.height.target.max(54.0);
                    }
                }
            }
            if interaction.edit.active
                && interaction.edit.layer == Some(EditLayer::Peek)
                && (interaction.edit.add_drawer_open
                    || interaction.edit.settings_open
                    || interaction.edit_overlay.value > 2.)
            {
                let progress = (interaction.edit_overlay.value / 100.).clamp(0., 1.);
                animator.height.target = (p.hover_height + 128.0 * progress).min(p.expanded_height);
                animator.bottom_radius.target = 18.0;
            }
            if content_for(s.state, p.island_style) == NotchState::Dormant
                && interaction.edit.active
            {
                interaction.edit = EditState::default();
                interaction.edit_overlay.target = 0.;
            }
            let overlay_open = interaction.edit.active
                && (interaction.edit.add_drawer_open || interaction.edit.settings_open);
            interaction.edit_overlay.target = if overlay_open { 100. } else { 0. };
            let distance_x = ((x - center).abs() - half_width).max(0.);
            let proximity = (1. - y / 18.).clamp(0., 1.) * (1. - distance_x / 16.).clamp(0., 1.);
            let near_strip = !hidden
                && !paused
                && !browser_notch_passthrough
                && s.state == NotchState::Dormant
                && p.island_style == IslandStyle::Notch
                && y >= 0.
                && proximity > 0.;
            if p.enable_liquid_motion && near_strip {
                animator.set_cursor_pull(4. * proximity, ((x - center) / half_width) * proximity);
            } else {
                animator.set_cursor_pull(0., 0.);
            }
            if p.enable_liquid_motion
                && !hidden
                && !paused
                && content_for(s.state, p.island_style) == NotchState::Dormant
                && (active.0 || active.1)
            {
                if activity_changed || frame_state != s.state {
                    glow_since = Some(now);
                }
            } else {
                glow_since = None;
            }
            let budget_state = if p.peek_pinned && s.state == NotchState::HoverPeek && !inside {
                NotchState::Dormant
            } else {
                s.state
            };
            let clock_seconds_visible = p.clock.show_seconds
                && ((s.state == NotchState::ExpandedPanel && s.active_tab == NotchTab::Home)
                    || (content_for(s.state, p.island_style) == NotchState::HoverPeek
                        && p.peek_bar.items.iter().any(|item| {
                            item.enabled && item.kind == xz_core::PeekModuleKind::Clock
                        })));
            let animated = interaction.edit.active
                || !interaction.removing_slots.is_empty()
                || popup.as_ref().is_some_and(Popup::is_animating)
                || interaction.edit_overlay.is_moving()
                || interaction.volume_scrub_open.is_moving()
                || interaction.click_bounce.is_moving()
                || animator.is_animating()
                || interaction.drag_stretch.is_moving()
                || interaction.morph.as_ref().is_some_and(|drag| drag.active)
                || interaction
                    .tracker
                    .as_ref()
                    .is_some_and(|p| p.slot.is_some())
                || interaction.slots.iter().any(SlotMotion::moving)
                || [
                    &interaction.audio_scroll,
                    &interaction.notifications_scroll,
                    &interaction.clipboard_scroll,
                    &interaction.plugin_list_scroll,
                    &interaction.plugin_detail_scroll,
                    &interaction.plugin_detail_slide,
                    &interaction.sys_subtab_slide,
                    &interaction.lyric_scroll,
                    &interaction.lyric_pop,
                ]
                .into_iter()
                .any(SpringChannel::is_moving)
                || matches!(interaction.surface_drag, Some(SurfaceDrag::Seek(_)))
                    && interaction.seek_preview.is_moving()
                || interaction.lyric_fx_animating
                || (s.state == NotchState::ExpandedPanel
                    && interaction
                        .press
                        .iter()
                        .chain(std::iter::once(&interaction.tab_slide))
                        .chain(std::iter::once(&interaction.tab_enter))
                        .chain(std::iter::once(&interaction.lyrics_blend))
                        .any(SpringChannel::is_moving));
            let budget = FramePacer::compute_budget_for_surface(
                &s.config.performance,
                budget_state,
                animated,
                s.has_live_activity(now_ms)
                    || clock_seconds_visible
                    || (s.state == NotchState::HoverPeek || visible_bar)
                        && s.system.mic_active
                        && !s.system.mic_muted,
                placement.refresh,
                s.fullscreen_active,
                s.on_battery,
                visible_bar,
            );
            let left_down_now = unsafe { GetAsyncKeyState(1) } < 0;
            if left_down_now {
                if !prev_left_down {
                    // 仅当左键从顶边带以下(y > 56dp)起始按住并拖动上来，才可能是外部拖文件进顶边；
                    // 在顶边直接点击浏览器标签页绝不触发抬起穿透。
                    left_drag_from_below_top = y > 56.;
                }
            } else {
                left_drag_from_below_top = false;
            }
            prev_left_down = left_down_now;
            let external_file_drag_at_top = should_lift_passthrough_for_file_drag(
                s.config.toolbox.enable_file_shelf,
                hidden,
                paused,
                interaction.tracker.is_some(),
                browser_notch_passthrough,
                s.fullscreen_active,
                left_drag_from_below_top,
                y,
                x,
                center,
                half_width,
            );
            let passthrough = !file_drag_hovering
                && !external_file_drag_at_top
                && (hidden
                    || paused
                    || browser_notch_passthrough
                    || should_block_dormant_pointer_input(&s, interaction.hover.browser_maximized)
                    || !inside
                        && interaction.tracker.is_none()
                        && s.config.display.click_through_when_dormant
                        && s.toggles.click_through);
            let shelf_locked = s.state == NotchState::ExpandedPanel
                && s.active_tab == NotchTab::Workbench
                && s.workbench_view == WorkbenchView::FileShelf
                && s.config.toolbox.enable_file_shelf;
            (
                s.state,
                p.island_style,
                budget,
                island_visible_cfg,
                fullscreen_active_now,
                hidden,
                paused,
                passthrough,
                browser_notch_passthrough,
                p.theme_mode,
                p.island_liquid_tone,
                p.liuli_blur_strength,
                p.liuli_saturation,
                p.enable_liquid_motion,
                p.glass_specular_glint,
                near_strip,
                s.notifications.iter().filter(|n| !n.read).count(),
                immersive_music,
                p.peek_pinned,
                visible_bar,
                animated,
                shelf_locked,
            )
        };

        let liquid = theme == ThemeMode::LiquidGlass;
        if !liquid {
            gpu_liquid_failed = false;
        }
        // Under LiquidGlass, always keep real-time adaptive foreground legibility active
        // (unless the user explicitly locks Light tone) so bright backdrops never wash out text.
        let adaptive_liquid = liquid && island_liquid_tone != xz_core::LiquidGlassTone::Light;
        let needs_luminance = theme == ThemeMode::Auto || adaptive_liquid;
        let gpu_supplies_luminance = liquid && !gpu_liquid_failed;
        let cpu_backdrop_needed = can_capture
            && theme != ThemeMode::PureBlack
            && !hidden
            && !paused
            && (state != NotchState::Dormant || visible_bar || animator.is_animating())
            && !gpu_supplies_luminance;
        let blur_region = cpu_backdrop_needed.then(|| placement.screen_rect());
        backdrop.configure_liuli(
            blur_region,
            liuli_blur,
            liuli_sat,
            animator.is_animating(),
            false,
        );
        if blur_region != last_region {
            if !gpu_supplies_luminance {
                luminance.suspend();
            }
            last_sample = None;
            last_region = blur_region;
            // The final dormant draw drops the capture before the worker is paused.
            dirty |= blur_region.is_some();
        }
        if !needs_luminance {
            luminance.suspend();
            last_sample = None;
        } else if !surface_dragging && !gpu_supplies_luminance {
            let capture = backdrop.frame.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(sample) = capture.as_ref() {
                if last_sample != Some(sample.seq) {
                    if adaptive_liquid {
                        let measured = sample.luminance.clamp(0.0, 1.0);
                        let next_luma = if !island_liquid_luma_ready {
                            measured
                        } else {
                            island_liquid_luma + (measured - island_liquid_luma) * 0.38
                        };
                        let next_light =
                            renderer::resolve_island_liquid_light(next_luma, island_liquid_light);
                        dirty |= next_light != island_liquid_light
                            || (next_luma - island_liquid_luma).abs() > 0.08;
                        island_liquid_luma = next_luma;
                        island_liquid_luma_ready = true;
                        island_liquid_light = next_light;
                    } else {
                        let previous = luminance.theme();
                        luminance.update(sample.luminance, now);
                        dirty |= previous != luminance.theme();
                    }
                    last_sample = Some(sample.seq);
                }
            } else if last_sample.take().is_some() {
                luminance.suspend();
            }
        }
        let liquid_light = liquid
            && match island_liquid_tone {
                xz_core::LiquidGlassTone::Light => true,
                xz_core::LiquidGlassTone::Auto | xz_core::LiquidGlassTone::Dark => {
                    island_liquid_light
                }
            };
        let theme = if theme == ThemeMode::Auto {
            luminance.theme()
        } else {
            theme
        };

        let glow = if let Some(since) = glow_since {
            let elapsed = now - since;
            if elapsed >= GLOW_BREATH {
                glow_since = None;
                dirty = true;
                0.65
            } else {
                if budget == FrameBudget::SleepUntilEvent {
                    budget = FrameBudget::Interval(Duration::from_millis(33));
                }
                let phase =
                    elapsed.as_secs_f32() / GLOW_BREATH.as_secs_f32() * std::f32::consts::TAU;
                0.65 + 0.32 * (1. - phase.cos()) * 0.5
            }
        } else {
            0.65
        };

        if state != frame_state {
            frame_state = state;
            if state != NotchState::Dormant {
                content_state = state;
            }
            dirty = true;
        }
        if state == NotchState::Dormant
            && style == IslandStyle::Capsule
            && (content_state == NotchState::Dormant || !animator.is_animating())
        {
            dirty |= content_state != NotchState::HoverPeek;
            content_state = NotchState::HoverPeek;
        }
        let pointer = (inside && content_state != NotchState::Dormant).then_some((x, y));
        let glint_pointer = pointer.filter(|_| specular_glint);
        if liquid && content_state != NotchState::Dormant {
            dirty |= match (last_glint, glint_pointer) {
                (Some((prev_x, prev_y)), Some((x, y))) => {
                    (x - prev_x).abs() > 0.5 || (y - prev_y).abs() > 0.5
                }
                (None, None) => false,
                _ => true,
            };
        }
        host.passthrough(passthrough);
        let wake_rect = HIT_SHAPE
            .with_borrow(|hit| {
                hit.as_ref()
                    .filter(|(pos, _)| *pos == placement)
                    .map(|(_, shape)| browser_wheel_wake_rect(placement, shape))
            })
            .unwrap_or_else(|| {
                let shape = placement.shape(&animator, false, 0.);
                browser_wheel_wake_rect(placement, &shape)
            });
        wheel_hook.sync(host.hwnd, browser_notch_passthrough, wake_rect);
        if hidden && !hardware_hidden {
            host.show(false);
            hardware_hidden = true;
            dirty = true;
        } else if !hidden && (hardware_hidden || (inspect_display && !host.is_visible())) {
            // Self-heal whenever exiting fullscreen or if Windows/shell unexpectedly hid the HWND:
            // force an immediate redraw and restore top-most visibility so the island never vanishes.
            dirty = true;
            hardware_hidden = true;
            host.raise_topmost();
        }
        let (is_ai_tab, is_ai_generating) = runtime_lock(&runtime)
            .map(|s| (s.active_tab == NotchTab::AiChat, s.ai_generating))
            .unwrap_or((false, false));
        let ime_should_focus = interaction.ai_input_focused
            && state == NotchState::ExpandedPanel
            && is_ai_tab
            && !is_ai_generating
            && !interaction.widgets_popover
            && !hidden
            && !paused;
        if !ime_should_focus && interaction.ai_input_focused {
            interaction.ai_input_focused = false;
            interaction.ai_input.clear_ime_comp();
        }
        let refocus = std::mem::take(&mut interaction.ai_focus_requested);
        host.set_keyboard_focus(ime_should_focus, refocus);
        if ime_should_focus {
            let sc = placement.scale();
            ISLAND_IME_CARET_PX.with(|c| {
                c.set((
                    (interaction.ai_caret_dp.0 * sc).round() as i32,
                    (interaction.ai_caret_dp.1 * sc).round() as i32,
                ));
            });
            let blink_phase =
                (interaction.ai_input.blink_since.elapsed().as_millis() / 530).is_multiple_of(2);
            if blink_phase != last_ai_blink_phase {
                last_ai_blink_phase = blink_phase;
                dirty = true;
            }
        } else {
            last_ai_blink_phase = false;
        }
        let interval = match budget {
            FrameBudget::SleepUntilEvent => None,
            FrameBudget::Interval(interval) => Some(interval),
        };
        let sleeping = hidden || paused || interval.is_none();
        if state != NotchState::Dormant || animator.is_animating() {
            trim_pending = true;
        } else if sleeping && trim_pending {
            backdrop.configure_liuli(None, liuli_blur, liuli_sat, false, true);
            if let Some(g) = graphics.as_mut() {
                g.release_backdrop();
                g.trim_gpu_memory();
            }
            island_liquid_luma_ready = false;
            environment::trim_working_set();
            trim_pending = false;
        }
        if sleeping {
            let mut s = runtime_lock(&runtime)?;
            s.perf.sleeping = true;
            s.perf.current_fps = 0.;
            s.perf.frame_time_ms = 0.;
            last_draw = None;
        }

        let render_paced = now >= next_frame
            || last_draw.is_none_or(|last| {
                now.saturating_duration_since(last)
                    >= Duration::from_nanos(
                        1_000_000_000 / u64::from(placement.refresh.clamp(60, 360)),
                    )
            });
        let render = !hidden
            && !paused
            && (hardware_hidden
                || (dirty && render_paced)
                || (!surface_dragging || animated) && interval.is_some() && now >= next_frame);
        if render {
            let dt = now.duration_since(last_step).as_secs_f32();
            if interaction.edit.active {
                interaction.edit.jiggle_phase =
                    (interaction.edit.jiggle_phase + dt * 13.5) % std::f32::consts::TAU;
            }
            animator.step(dt);
            if let Some(drag) = interaction.morph.as_ref().filter(|drag| drag.active) {
                let (detach, stretch) = drag.pull();
                animator.detach.value = detach;
                animator.detach.velocity = 0.;
                interaction.drag_stretch.value = stretch;
                interaction.drag_stretch.velocity = 0.;
            } else {
                interaction.drag_stretch.step_tuned(dt, 320., 0.68);
            }
            let shape = placement.shape(&animator, motion, interaction.drag_stretch.value);
            if content_state != NotchState::Dormant {
                let (spectrum, spectrum_active, reactivity) = {
                    let s = runtime_lock(&runtime)?;
                    (
                        s.audio_spectrum,
                        s.audio_spectrum_active,
                        s.config
                            .personalization
                            .media_beat_intensity
                            .clamp(0.4, 2.2),
                    )
                };
                for (i, bar) in waveform.iter_mut().enumerate() {
                    bar.target = if last_activity.0 {
                        if spectrum_active {
                            (0.10 + spectrum[i] * reactivity * 0.90).clamp(0.08, 1.0)
                        } else {
                            // Waiting for initial WASAPI loopback samples; stay calm instead of faking a loop.
                            0.14
                        }
                    } else {
                        0.
                    };
                    bar.step_tuned(dt, 440., 0.72);
                }
            }
            if !animator.is_animating() && state == NotchState::Dormant {
                content_state = content_for(state, style);
            }
            interaction.animate_slots(now, dt);
            let hovered = interaction
                .hits
                .iter()
                .find(|h| !matches!(h.action, Action::Slot(_)) && h.rect.contains(x, y))
                .map(|h| &h.action);
            let handle_hover = matches!(hovered, Some(Action::Collapse));
            if content_state == NotchState::ExpandedPanel {
                let s = runtime_lock(&runtime)?;
                let slide = &mut interaction.tab_slide;
                let tab_idx = renderer::tab_index(
                    s.active_tab,
                    s.config.toolbox.enable_workbench_tab,
                    s.config.ai.enabled,
                )
                .unwrap_or(0);
                slide.target = tab_idx as f32 * 100.;
                if !interaction
                    .tab_scrub
                    .as_ref()
                    .is_some_and(|scrub| scrub.dragging)
                {
                    if motion {
                        slide.step_tuned(dt, 500., 0.83);
                    } else {
                        slide.value = slide.target;
                        slide.velocity = 0.;
                    }
                }
                let hover_control = hovered.and_then(|h| {
                    control_index(h, &s.config.personalization.home_layout.quick_tiles)
                });
                for (i, channel) in interaction.press.iter_mut().enumerate() {
                    channel.target = if hover_control == Some(i) { 102. } else { 100. };
                }
                for ch in interaction
                    .press
                    .iter_mut()
                    .chain(std::iter::once(&mut interaction.lyrics_blend))
                {
                    if motion {
                        ch.step_tuned(dt, 500., 0.83);
                    } else {
                        ch.value = ch.target;
                        ch.velocity = 0.;
                    }
                }
            }
            for channel in [
                &mut interaction.seek_preview,
                &mut interaction.audio_scroll,
                &mut interaction.clipboard_scroll,
                &mut interaction.plugin_list_scroll,
                &mut interaction.plugin_detail_scroll,
            ] {
                if motion {
                    channel.step_tuned(dt, 230., 0.80);
                } else {
                    *channel = SpringChannel::new(channel.target);
                }
            }
            if motion {
                interaction.notifications_scroll.step_tuned(dt, 235., 0.78);
            } else {
                interaction.notifications_scroll =
                    SpringChannel::new(interaction.notifications_scroll.target);
            }
            if motion {
                interaction.plugin_detail_slide.step_tuned(dt, 360., 0.82);
                interaction.sys_subtab_slide.step_tuned(dt, 460., 0.96);
            } else {
                interaction.plugin_detail_slide =
                    SpringChannel::new(interaction.plugin_detail_slide.target);
                interaction.sys_subtab_slide =
                    SpringChannel::new(interaction.sys_subtab_slide.target);
            }
            for channel in [&mut interaction.lyric_scroll, &mut interaction.lyric_pop] {
                if motion {
                    channel.step_tuned(dt, 320., 0.86);
                } else {
                    *channel = SpringChannel::new(channel.target);
                }
            }
            if !sleeping {
                if let Ok(s) = runtime.lock() {
                    let lyrics_vis = (content_state == NotchState::ExpandedPanel
                        && (interaction.lyrics_mode || interaction.lyrics_blend.value > 0.5)
                        && !interaction.audio_pane)
                        || (content_state == NotchState::HoverPeek && immersive_music);
                    interaction.step_lyric_fx(dt, &s, lyrics_vis);
                }
            }
            if motion {
                interaction.edit_overlay.step_tuned(dt, 380., 0.66);
                interaction.volume_scrub_open.step_tuned(dt, 420., 0.76);
                interaction.click_bounce.step_tuned(dt, 460., 0.70);
                interaction.tab_enter.step_tuned(dt, 380., 0.74);
            } else {
                interaction.edit_overlay = SpringChannel::new(interaction.edit_overlay.target);
                interaction.volume_scrub_open =
                    SpringChannel::new(interaction.volume_scrub_open.target);
                interaction.click_bounce = SpringChannel::new(100.);
                interaction.tab_enter = SpringChannel::new(100.);
            }
            interaction.step_removing_slots(dt, motion);
            if interaction.volume_scrub_open.value <= 0.01
                && interaction.volume_scrub_open.target <= 0.01
            {
                interaction.last_volume_scrub = None;
            }
            let volume_scrub_frame = interaction.last_volume_scrub.map(|mut f| {
                f.open = interaction.volume_scrub_open.value.clamp(0., 1.);
                f
            });
            if !interaction.click_bounce.is_moving() {
                interaction.click_bounce_rect = None;
            }
            if content_state != NotchState::ExpandedPanel {
                interaction.widgets_popover = false;
            } else if now.duration_since(interaction.last_widget_probe)
                >= Duration::from_millis(700)
            {
                if let Ok(cards) = plugins.lock() {
                    if interaction.refresh_open_widgets(&cards) {
                        dirty = true;
                    }
                }
            }
            if !sleeping {
                if let Ok(s) = runtime.lock() {
                    let cpu = s.system.cpu_percent;
                    let gpu = s.system.gpu_percent.unwrap_or(0.0);
                    let on_sys_tab = s.active_tab == NotchTab::System;
                    let proc_active = content_state == NotchState::ExpandedPanel
                        && on_sys_tab
                        && interaction.sys_subtab == 1;
                    drop(s);
                    xz_bridges::system::set_process_monitor_active(proc_active);
                    if interaction.record_sys_history(cpu, gpu, now)
                        && content_state == NotchState::ExpandedPanel
                        && on_sys_tab
                    {
                        dirty = true;
                    }
                }
            } else {
                xz_bridges::system::set_process_monitor_active(false);
            }
            let frame = Frame {
                immersive_music,
                peek_pinned,
                seek_preview: matches!(interaction.surface_drag, Some(SurfaceDrag::Seek(_)))
                    .then(|| (interaction.seek_preview.value / 100.).clamp(0., 1.)),
                audio_scroll: interaction.audio_scroll.value,
                notifications_scroll: interaction.notifications_scroll.value,
                clipboard_scroll: interaction.clipboard_scroll.value,
                plugin_list_scroll: interaction.plugin_list_scroll.value,
                plugin_detail_scroll: interaction.plugin_detail_scroll.value,
                plugin_detail_slide: interaction.plugin_detail_slide.value.clamp(0., 1.),
                audio_drag_index: interaction.audio_drag_index,
                lyric_index: interaction.lyric_index,
                lyric_scroll: interaction.lyric_scroll.value,
                lyric_pop: interaction.lyric_pop.value.clamp(0., 1.),
                hovered_tip: interaction.hovered_tip,
                unread,
                lifted: interaction
                    .tracker
                    .as_ref()
                    .filter(|p| p.dragging)
                    .and_then(|p| p.slot),
                slots: std::array::from_fn(|i| {
                    let slot = &interaction.slots[i];
                    SlotVisual {
                        offset: (slot.x.value, slot.y.value),
                        scale: slot.scale.value / 100.,
                        tilt: slot.tilt.value / 100.,
                    }
                }),
                drop_target: interaction.drop_target,
                handle_hover,
                file_drag_hovering,
                shelf_locked,
                widgets_popover: interaction.widgets_popover,
                widgets_popover_scroll: interaction.widgets_popover_scroll,
                ai_scroll: interaction.ai_scroll,
                volume_scrub: volume_scrub_frame,
                otp_copied_flash: interaction.otp_copied_until_ms > now_ms,
                now_ms,
                sys_cpu_history: interaction.sys_cpu_history,
                sys_gpu_history: interaction.sys_gpu_history,
                sys_history_tick: interaction.sys_history_tick,
                sys_subtab: interaction.sys_subtab,
                sys_subtab_slide: interaction.sys_subtab_slide.value.clamp(0.0, 1.0),
                tab_slide: interaction.tab_slide.value / 100.,
                lyrics_mode: interaction.lyrics_mode,
                lyrics_blend: (interaction.lyrics_blend.value / 100.).clamp(0., 1.),
                audio_pane: interaction.audio_pane,
                aurora_phase: (now - start).as_secs_f32() * 1.45,
                press: std::array::from_fn(|i| interaction.press[i].value / 100.),
                click_bounce_rect: interaction.click_bounce_rect,
                click_bounce_scale: (interaction.click_bounce.value / 100.).clamp(0.88, 1.04),
                edit: EditFrame {
                    active: interaction.edit.active,
                    layer: interaction.edit.layer,
                    jiggle_phase: interaction.edit.jiggle_phase,
                    selected: interaction.edit.selected,
                    add_drawer_open: interaction.edit.add_drawer_open,
                    add_scroll: interaction.edit.add_scroll,
                    settings_open: interaction.edit.settings_open,
                    overlay_progress: (interaction.edit_overlay.value / 100.).clamp(0., 1.05),
                    overlay_anchor_x: interaction.edit_overlay_anchor_x,
                    overlay_is_add: interaction.edit_overlay_is_add,
                    removing: interaction.removing_slot_frames(),
                },
                state: content_state,
                bounds: shape.bounds,
                opacity: animator.content_opacity.value,
                dpi_scale: placement.scale(),
                window_screen_pos_px: [placement.x, placement.y],
                blur_strength: liuli_blur,
                saturation: liuli_sat,
                frame_dt: dt.clamp(0.001, 0.1),
                want_live_gpu: can_capture
                    && !hidden
                    && !paused
                    && content_state != NotchState::Dormant,
                theme,
                liquid_light,
                liquid_luma: island_liquid_luma,
                liquid_luma_ready: island_liquid_luma_ready,
                adaptive_liquid,
                specular_glint,
                pointer: pointer.filter(|_| content_state != NotchState::Dormant),
                tilt: shape.tilt,
                reveal_y: if motion {
                    animator.content_offset_y.value
                } else {
                    0.
                },
                pulse: if motion {
                    animator.pulse.value.clamp(0., 1.)
                } else {
                    0.
                },
                press_recoil: if motion {
                    animator.press_recoil.value
                } else {
                    0.
                },
                tab_enter: if motion {
                    (interaction.tab_enter.value / 100.).clamp(0., 1.06)
                } else {
                    1.
                },
                glow,
                waveform: std::array::from_fn(|i| waveform[i].value),
                mic_pulse: 0.5 + 0.5 * ((now - start).as_secs_f32() * 7.).sin(),
                backdrop: None,
                page: interaction.page,
            };

            let use_cpu_backdrop = !liquid || gpu_liquid_failed;
            let island_backdrop_rect =
                |bounds: Rect, geom: &xz_core::NotchGeometry, sc: f32, pos: [i32; 2]| {
                    let flush = bounds.top <= 0.5 && geom.ear_radius > 0.5;
                    let ear_dp = if flush { geom.ear_radius.max(0.0) } else { 0.0 };
                    [
                        pos[0] + ((bounds.left - ear_dp).max(0.0) * sc).floor() as i32,
                        pos[1] + (bounds.top * sc).floor() as i32,
                        pos[0] + ((bounds.right + ear_dp) * sc).ceil() as i32,
                        pos[1] + (bounds.bottom * sc).ceil() as i32,
                    ]
                };
            let draw = |g: &mut Graphics, previous_signature| {
                let live_changed = !surface_dragging
                    && !dirty
                    && frame.theme == ThemeMode::LiquidGlass
                    && frame.want_live_gpu
                    && g.poll_gpu_backdrop(island_backdrop_rect(
                        frame.bounds,
                        &shape.geom,
                        frame.dpi_scale,
                        frame.window_screen_pos_px,
                    ));
                let (snapshot, artwork, signature, backdrop_sample, ai_generating) = {
                    let s = runtime_lock(&runtime)?;
                    let peek_shows_media =
                        s.config.personalization.peek_bar.items.iter().any(|item| {
                            item.enabled
                                && matches!(
                                    item.kind,
                                    xz_core::PeekModuleKind::MiniMedia
                                        | xz_core::PeekModuleKind::Waveform
                                )
                        });
                    // 覆盖 Waveform 槽位，确保仅开波形槽切歌时也同步更新专辑主色
                    let show_art = (frame.state == NotchState::HoverPeek
                        && (frame.immersive_music || peek_shows_media))
                        || (frame.state == NotchState::ExpandedPanel
                            && (s.active_tab == NotchTab::Home || frame.lyrics_blend > 0.));
                    let track_sig = format!(
                        "{}|{}|{}|{}",
                        s.media.source_app, s.media.title, s.media.artist, s.media.album
                    );
                    // O(1) 整数哈希比对，消除高刷帧持锁对封面原图全字节算 FNV-1a
                    let art_changed = !surface_dragging
                        && show_art
                        && g.artwork_changed_for_track(
                            &track_sig,
                            s.media.artwork_hash,
                            &s.media.thumbnail_bytes,
                        );
                    let capture = backdrop.frame.lock().unwrap_or_else(|e| e.into_inner());
                    let sample = if use_cpu_backdrop {
                        capture.as_ref().filter(|f| {
                            frame.state != NotchState::Dormant
                                && (state != NotchState::Dormant
                                    || visible_bar
                                    || animator.is_animating())
                                && Some(f.region()) == blur_region
                        })
                    } else {
                        None
                    };
                    // 仅当前视图确实依赖媒体波形/歌词/进度条时才因播放中禁用跳帧
                    let media_view_active = s.media.is_playing
                        && ((frame.state == NotchState::HoverPeek
                            && (frame.immersive_music || peek_shows_media))
                            || (frame.state == NotchState::ExpandedPanel
                                && (s.active_tab == NotchTab::Home || frame.lyrics_blend > 0.)));
                    let signature = (!animated
                        && pointer.is_none()
                        && interaction.tracker.is_none()
                        && !media_view_active
                        && !(s.system.mic_active && !s.system.mic_muted)
                        && s.hud.is_none()
                        && glow_since.is_none()
                        && !s.config.performance.show_perf_overlay)
                        .then(|| {
                            let mut sig = frame_signature(&s, &frame, sample, now_ms);
                            if interaction.ai_input_focused {
                                let blink =
                                    ((interaction.ai_input.blink_since.elapsed().as_millis() / 530)
                                        % 2) as u64;
                                sig ^= blink.wrapping_mul(0x9E37_79B9_7F4A_7C15)
                                    ^ (interaction.ai_input.text.len() as u64)
                                    ^ ((interaction.ai_input.cursor as u64) << 16)
                                    ^ ((interaction.ai_input.ime_comp.len() as u64) << 32);
                            }
                            sig
                        });
                    if !dirty
                        && !art_changed
                        && !live_changed
                        && signature.is_some()
                        && signature == previous_signature
                    {
                        return Ok(None);
                    }
                    let snapshot = snapshot_for_render(
                        &s,
                        frame.state,
                        frame.lyrics_mode || frame.lyrics_blend > 0.,
                        frame.immersive_music,
                    );
                    let artwork = art_changed.then(|| {
                        (
                            track_sig,
                            s.media.artwork_hash,
                            s.media.thumbnail_bytes.clone(),
                        )
                    });
                    let ai_generating = s.ai_generating;
                    drop(s);
                    let backdrop_sample = if let Some(sample) = sample {
                        g.update_backdrop(sample)?;
                        let region = sample.region();
                        Some((
                            sample.seq,
                            ScreenRect {
                                x: region.x - placement.x,
                                y: region.y - placement.y,
                                ..region
                            },
                        ))
                    } else {
                        None
                    };
                    (snapshot, artwork, signature, backdrop_sample, ai_generating)
                };
                if let Some((track_sig, art_hash, bytes)) = artwork {
                    g.update_artwork_for_track(&track_sig, art_hash, &bytes);
                }
                let cards = plugins
                    .lock()
                    .map_err(|_| Error::new(E_FAIL, "XzIsland plugin lock was poisoned"))?;
                let mut draw_out = DrawOutputs {
                    ai_caret_dp: interaction.ai_caret_dp,
                    gpu_liquid_drawn: false,
                    gpu_liquid_luminance: None,
                    gpu_liquid_light: None,
                    ai_max_scroll: interaction.ai_max_scroll,
                    widgets_popover_max_scroll: interaction.widgets_popover_max_scroll,
                    edit_add_max_scroll: interaction.edit.add_max_scroll,
                };
                let page_count = renderer::pages_filtered(
                    &snapshot,
                    &cards,
                    interaction.notification_filter.as_deref(),
                );
                let res = renderer::draw(
                    g,
                    &snapshot,
                    &cards,
                    &shape.geom,
                    Frame {
                        backdrop: backdrop_sample,
                        page: frame.page.min(page_count - 1),
                        ..frame
                    },
                    interaction.notification_filter.as_deref(),
                    interaction.plugin_detail_id.as_deref(),
                    &interaction.open_widgets,
                    Some((&interaction.ai_input, interaction.ai_input_focused)),
                    Some(&interaction.lyric_fx),
                    &mut draw_out,
                );
                res.map(|hits| Some((hits, signature, draw_out, ai_generating, live_changed)))
            };
            let frame_start = Instant::now();
            let g = graphics
                .as_mut()
                .ok_or_else(|| Error::new(E_FAIL, "XzIsland graphics unavailable"))?;
            let presented = match draw(g, last_signature) {
                Ok(result) => {
                    #[cfg(test)]
                    if result.is_some() {
                        PRESENT_COUNT
                            .store(g.present_count(), std::sync::atomic::Ordering::Relaxed);
                    }
                    result
                }
                Err(error) if should_recreate(error.code()) => {
                    if let Some(mut old) = graphics.take() {
                        old.detach_composition_target();
                    }
                    let config = runtime_lock(&runtime)?.config.clone();
                    let mut last_err = error;
                    let mut recovered = None;
                    for _ in 0..3u8 {
                        std::thread::sleep(Duration::from_millis(150));
                        match create(placement, &config) {
                            Ok(mut fresh) => match draw(&mut fresh, None) {
                                Ok(result) => {
                                    gpu_liquid_failed = false;
                                    graphics = Some(fresh);
                                    active_gpu_pref = config.performance.gpu_preference;
                                    recovered = Some(result);
                                    break;
                                }
                                Err(e) => last_err = e,
                            },
                            Err(e) => last_err = e,
                        }
                    }
                    match recovered {
                        Some(result) => result,
                        None => return Err(last_err),
                    }
                }
                Err(error) => return Err(error),
            };
            if let Some((hits, signature, draw_out, ai_generating, live_changed)) = presented {
                if live_changed {
                    active_backdrop_until = Some(now + Duration::from_millis(450));
                }
                if liquid && content_state != NotchState::Dormant {
                    gpu_liquid_failed = !draw_out.gpu_liquid_drawn;
                }
                let mut theme_changed_redraw = false;
                if liquid && draw_out.gpu_liquid_drawn && adaptive_liquid && !surface_dragging {
                    if let Some(gpu_luma) = draw_out.gpu_liquid_luminance {
                        let prev_light = island_liquid_light;
                        let synced_in_frame = draw_out.gpu_liquid_light.is_some();
                        let next_light = draw_out.gpu_liquid_light.unwrap_or_else(|| {
                            renderer::resolve_island_liquid_light(gpu_luma, prev_light)
                        });
                        island_liquid_luma = gpu_luma;
                        island_liquid_luma_ready = true;
                        island_liquid_light = next_light;
                        // renderer::draw 已在同帧同步完成底膜重绘时不再强置 dirty 触发次帧第三次重绘
                        if next_light != prev_light && !synced_in_frame {
                            theme_changed_redraw = true;
                        }
                    }
                }
                let sc = placement.scale();
                let hud_blocks_ai = interaction.otp_active;
                let ai_rect_px = if ai_generating || interaction.widgets_popover || hud_blocks_ai {
                    [0; 4]
                } else {
                    hits.iter()
                        .find(|h| matches!(h.action, Action::AiCompose))
                        .map(|h| {
                            [
                                (h.rect.left * sc).floor() as i32,
                                (h.rect.top * sc).floor() as i32,
                                (h.rect.right * sc).ceil() as i32,
                                (h.rect.bottom * sc).ceil() as i32,
                            ]
                        })
                        .unwrap_or([0; 4])
                };
                ISLAND_AI_INPUT_RECT_PX.with(|r| r.set(ai_rect_px));
                interaction.hits = hits;
                interaction.ai_caret_dp = draw_out.ai_caret_dp;
                interaction.ai_max_scroll = draw_out.ai_max_scroll;
                if ai_generating || interaction.prev_ai_generating {
                    interaction.ai_scroll = draw_out.ai_max_scroll;
                } else {
                    interaction.ai_scroll =
                        interaction.ai_scroll.clamp(0.0, draw_out.ai_max_scroll);
                }
                interaction.prev_ai_generating = ai_generating;
                interaction.widgets_popover_max_scroll = draw_out.widgets_popover_max_scroll;
                interaction.widgets_popover_scroll = interaction
                    .widgets_popover_scroll
                    .clamp(0.0, draw_out.widgets_popover_max_scroll);
                interaction.edit.add_max_scroll = draw_out.edit_add_max_scroll;
                interaction.edit.add_scroll = interaction
                    .edit
                    .add_scroll
                    .clamp(0.0, draw_out.edit_add_max_scroll);
                last_signature = signature;
                let next_shape = shape;
                let changed_shape = HIT_SHAPE.with_borrow(|shape| {
                    shape.as_ref().is_none_or(|(pos, old)| {
                        *pos != placement
                            || old.geom != next_shape.geom
                            || old.tilt != next_shape.tilt
                    })
                });
                if changed_shape {
                    host.region(placement, &next_shape);
                }
                HIT_SHAPE.with_borrow_mut(|shape| *shape = Some((placement, next_shape)));
                if hardware_hidden {
                    host.show(true);
                    hardware_hidden = false;
                }
                if !sleeping {
                    let mut s = runtime_lock(&runtime)?;
                    s.perf.sleeping = false;
                    s.perf.current_fps = last_draw.map_or(0., |last| {
                        1. / now.duration_since(last).as_secs_f32().max(0.001)
                    });
                    s.perf.frame_time_ms = frame_start.elapsed().as_secs_f32() * 1000.;
                    last_draw = Some(now);
                }
                last_glint = if liquid { glint_pointer } else { None };
                dirty = theme_changed_redraw;
                last_live_poll = now;
            } else if last_draw.is_some_and(|last| now - last > Duration::from_millis(1200)) {
                let mut s = runtime_lock(&runtime)?;
                s.perf.current_fps = 0.;
                s.perf.frame_time_ms = 0.;
            }
            last_step = now;
            next_frame = now + interval.unwrap_or(DORMANT_POLL);
        }

        let backdrop_max_fps = runtime_lock(&runtime)
            .map(|s| s.config.performance.backdrop_max_fps)
            .unwrap_or(60)
            .clamp(20, 120);
        if hidden || paused {
            if let Some(g) = graphics.as_mut() {
                g.release_gpu_backdrop();
            }
        }
        let backdrop_live_eligible = liquid
            && can_capture
            && !hidden
            && !paused
            && !surface_dragging
            && content_state != NotchState::Dormant;
        let backdrop_active = active_backdrop_until.is_some_and(|until| now < until);
        let passive_poll_ms = (1000 / u64::from(backdrop_max_fps)).max(8);
        if backdrop_live_eligible
            && !dirty
            && last_live_poll != now
            && (backdrop_active
                || last_live_poll.elapsed() >= Duration::from_millis(passive_poll_ms.max(48)))
        {
            last_live_poll = now;
            if let Some(g) = graphics.as_mut() {
                g.set_passive_backdrop_fps(backdrop_max_fps);
                let sc = placement.scale();
                let cur_shape = placement.shape(&animator, motion, interaction.drag_stretch.value);
                let rect = cur_shape.bounds;
                let flush = rect.top <= 0.5 && cur_shape.geom.ear_radius > 0.5;
                let ear_dp = if flush {
                    cur_shape.geom.ear_radius.max(0.0)
                } else {
                    0.0
                };
                let widget_rect = [
                    placement.x + ((rect.left - ear_dp).max(0.0) * sc).floor() as i32,
                    placement.y + (rect.top * sc).floor() as i32,
                    placement.x + ((rect.right + ear_dp) * sc).ceil() as i32,
                    placement.y + (rect.bottom * sc).ceil() as i32,
                ];
                if g.poll_gpu_backdrop(widget_rect) {
                    dirty = true;
                    active_backdrop_until = Some(now + Duration::from_millis(450));
                }
            }
        }
        let open_poll =
            Duration::from_nanos(1_000_000_000 / u64::from(placement.refresh.clamp(60, 360)));
        let live_backdrop_poll = open_poll.max(Duration::from_nanos(
            1_000_000_000 / u64::from(backdrop_max_fps),
        ));
        let backdrop_active = active_backdrop_until.is_some_and(|until| now < until);
        let popup_anim = popup.as_ref().is_some_and(Popup::is_animating);
        let interactive_high_rate =
            popup_anim || animated || near_strip || interaction.tracker.is_some();
        let cadence = if interactive_high_rate {
            open_poll
        } else if backdrop_active && backdrop_live_eligible {
            live_backdrop_poll
        } else if (hidden || paused) && !file_drag_hovering && popup.is_none() {
            hidden_or_paused_cadence(island_visible_cfg, fullscreen_active_now)
        } else if popup.is_some()
            || (interaction.tracker.is_none()
                && !near_strip
                && !file_drag_hovering
                && (state == NotchState::Dormant || sleeping))
        {
            DORMANT_POLL
        } else {
            open_poll.min(OPEN_POLL)
        };
        let elapsed = Instant::now();
        let remaining = if popup_anim {
            open_poll
        } else if interactive_high_rate {
            next_frame.saturating_duration_since(elapsed).min(open_poll)
        } else if backdrop_active && backdrop_live_eligible {
            next_frame
                .saturating_duration_since(elapsed)
                .min(live_backdrop_poll)
        } else if sleeping || surface_dragging && !animated && !dirty {
            cadence
        } else {
            next_frame.saturating_duration_since(elapsed).min(cadence)
        };
        let high_refresh =
            !sleeping && interval.is_some_and(|interval| interval < Duration::from_millis(20));
        let live_poll = backdrop_active && backdrop_live_eligible;
        // Skip global timeBeginPeriod(1) when the OS supports high-resolution waitable timers.
        timer_resolution.set_active(!timer.is_high_res() && (high_refresh || live_poll));
        timer.wait(
            remaining,
            live_poll || high_refresh && next_frame.saturating_duration_since(elapsed) <= cadence,
        )?;
    }
    Ok(())
}

/// Pure helper computing the main event-loop wait cadence while hidden or paused.
///
/// Crucially: when the island is hidden/paused because of a **fullscreen** window
/// (`fullscreen_active == true`) while `island_visible == true`, we MUST NOT sleep for
/// `Duration::MAX` (infinite wait) because a `SW_HIDE` window receives no mouse/paint
/// messages after the user exits fullscreen — doing so caused the island to vanish permanently.
/// Instead, cap wait at `DISPLAY_CHECK` (plus an instant `EVENT_SYSTEM_FOREGROUND` wake hook).
fn hidden_or_paused_cadence(island_visible: bool, fullscreen_active: bool) -> Duration {
    if island_visible && fullscreen_active {
        DISPLAY_CHECK
    } else {
        Duration::MAX
    }
}

type IslandWinEventProc = unsafe extern "system" fn(
    h_win_event_hook: *mut std::ffi::c_void,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    id_event_thread: u32,
    dwms_event_time: u32,
);

#[link(name = "user32")]
unsafe extern "system" {
    fn SetWinEventHook(
        event_min: u32,
        event_max: u32,
        hmod_win_event_proc: *mut std::ffi::c_void,
        pfn_win_event_proc: IslandWinEventProc,
        id_process: u32,
        id_thread: u32,
        dw_flags: u32,
    ) -> *mut std::ffi::c_void;
    fn UnhookWinEvent(h_win_event_hook: *mut std::ffi::c_void) -> i32;
}

static FOREGROUND_WAKE_HWND: AtomicIsize = AtomicIsize::new(0);

unsafe extern "system" fn island_foreground_wake_proc(
    _hook: *mut std::ffi::c_void,
    _event: u32,
    _hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _id_event_thread: u32,
    _dwms_event_time: u32,
) {
    let raw = FOREGROUND_WAKE_HWND.load(Ordering::Relaxed);
    if raw != 0 {
        let _ = PostMessageW(HWND(raw as *mut _), WM_NULL, WPARAM(0), LPARAM(0));
    }
}

/// Out-of-context WinEvent guard that immediately wakes the Dynamic Island thread whenever
/// the foreground window changes (so exiting fullscreen restores the island in <30ms).
struct ForegroundWakeGuard {
    hook: *mut std::ffi::c_void,
}

impl ForegroundWakeGuard {
    fn install(hwnd: HWND) -> Self {
        const EVENT_SYSTEM_FOREGROUND: u32 = 0x0003;
        const WINEVENT_OUTOFCONTEXT: u32 = 0x0000;
        const WINEVENT_SKIPOWNPROCESS: u32 = 0x0002;
        FOREGROUND_WAKE_HWND.store(hwnd.0 as isize, Ordering::Relaxed);
        let hook = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                std::ptr::null_mut(),
                island_foreground_wake_proc,
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        Self { hook }
    }
}

impl Drop for ForegroundWakeGuard {
    fn drop(&mut self) {
        FOREGROUND_WAKE_HWND.store(0, Ordering::Relaxed);
        if !self.hook.is_null() {
            unsafe {
                let _ = UnhookWinEvent(self.hook);
            }
            self.hook = std::ptr::null_mut();
        }
    }
}

fn should_recreate(code: HRESULT) -> bool {
    use windows::Win32::{
        Foundation::D2DERR_RECREATE_TARGET,
        Graphics::Dxgi::{DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET},
    };
    matches!(
        code,
        D2DERR_RECREATE_TARGET | DXGI_ERROR_DEVICE_REMOVED | DXGI_ERROR_DEVICE_RESET
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::{
            atomic::{AtomicBool, Ordering},
            Arc, Mutex,
        },
        thread,
    };

    fn panel_placement() -> Placement {
        Placement {
            monitor: HMONITOR::default(),
            x: 0,
            y: 0,
            width: 560,
            height: 296,
            dpi: 96,
            refresh: 60,
            max_notch_width: 560.,
        }
    }

    #[test]
    fn capsule_region_covers_top_corners_without_notches() {
        let mut config = AppConfig::default();
        config.personalization.island_style = IslandStyle::Capsule;
        for dpi in [96, 144, 192] {
            let pos = Placement {
                dpi,
                width: 1120,
                ..panel_placement()
            };
            let shape = pos.shape(&NotchAnimator::new(&config.personalization), false, 0.);
            let scale = pos.scale();
            let pad = (SHELL_FEATHER_MARGIN * scale).ceil() as i32;
            for offset in [0., 1., 3., 6., 10., 14.] {
                let y = shape.bounds.top + offset;
                let (left, right) = horizontal_edges(shape.bounds, &shape.geom, y, shape.tilt);
                let row = (y * scale).round() as i32;
                let (start, end) = region_row_span(pos, &shape, row, pad);
                assert!(start <= (left * scale).floor() as i32);
                assert!(end >= (right * scale).ceil() as i32);
            }
        }
    }

    #[test]
    fn right_click_returns_one_level_and_header_holds_peek() {
        let mut s = RuntimeSnapshot::with_config(AppConfig::default());
        let mut ui = Interaction::new();
        let pos = panel_placement();
        s.state = NotchState::ExpandedPanel;
        s.active_tab = NotchTab::Clipboard;
        ui.audio_pane = true;
        ui.lyrics_mode = true;
        ui.lyrics_blend.target = 100.;
        ui.event(Event::RightClick(280, 110), pos, &mut s, &[]);
        assert!(!ui.audio_pane && ui.lyrics_mode);
        ui.event(Event::RightClick(280, 110), pos, &mut s, &[]);
        assert!(!ui.lyrics_mode);
        assert_eq!(ui.lyrics_blend.target, 0.);
        ui.event(Event::RightClick(280, 110), pos, &mut s, &[]);
        assert_eq!(s.active_tab, NotchTab::Home);
        assert_eq!(s.state, NotchState::ExpandedPanel);
        ui.event(Event::RightClick(280, 22), pos, &mut s, &[]);
        assert_eq!(s.state, NotchState::HoverPeek);
        assert!(ui.leave.is_none());
        let sample = HoverSample {
            left_down: false,
            center_offset: 0.,
            notch_half_width: 280.,
            speed: 0.,
            browser_maximized: false,
        };
        assert_eq!(
            ui.update(&s, true, sample, Instant::now()),
            NotchState::HoverPeek
        );
    }

    #[test]
    fn middle_click_toggles_peek_pin_for_peek_and_dormant_capsule() {
        let mut s = RuntimeSnapshot::with_config(AppConfig::default());
        let mut ui = Interaction::new();
        let pos = panel_placement();
        s.state = NotchState::HoverPeek;
        assert!(matches!(
            ui.event(Event::MiddleClick(280, 20), pos, &mut s, &[]),
            Effect::TogglePeekPin(true)
        ));
        s.config.personalization.peek_pinned = true;
        s.config.personalization.island_style = IslandStyle::Capsule;
        s.state = NotchState::Dormant;
        assert!(matches!(
            ui.event(Event::MiddleClick(280, 20), pos, &mut s, &[]),
            Effect::TogglePeekPin(false)
        ));
    }

    #[test]
    fn immersive_peek_keeps_lyrics_and_override_resets_on_stop_or_track_change() {
        let mut s = RuntimeSnapshot::with_config(AppConfig::default());
        let mut ui = Interaction::new();
        s.state = NotchState::HoverPeek;
        s.media.title = "Song - QQ音乐".into();
        s.media.artist = "QQMusic.exe".into();
        s.media.source_app = "QQMusic.exe".into();
        s.media.is_playing = true;
        s.media.position_sec = 3.;
        s.lyrics.track_key = xz_bridges::lyrics::track_key("Song", "");
        s.lyrics.lines =
            xz_bridges::lyrics::parse_lrc("[00:01.00]A\n[00:02.00]B\n[00:03.00]C\n[00:04.00]D");
        s.lyrics.status = xz_core::LyricsStatus::Synced;

        let immersive = ui.immersive_music(&s);
        assert!(immersive);
        let render = snapshot_for_render(&s, s.state, false, immersive);
        assert_eq!(render.media.source_app, "QQMusic.exe");
        assert_eq!(renderer::current_lyrics(&render).1.len(), 4);
        ui.update_lyrics(&s, immersive);
        assert_eq!(ui.lyric_index, Some(2));
        s.media.position_sec = 4.;
        ui.update_lyrics(&s, immersive);
        assert_eq!(ui.lyric_scroll.target, 3.);
        assert_eq!(ui.lyric_pop.value, 1.);

        ui.event(Event::RightClick(280, 20), panel_placement(), &mut s, &[]);
        assert!(!ui.immersive_music(&s));
        s.media.is_playing = false;
        assert!(!ui.immersive_music(&s));
        assert!(ui.immersive_override.is_none());
        s.media.is_playing = true;
        assert!(ui.immersive_music(&s));
        ui.event(Event::RightClick(280, 20), panel_placement(), &mut s, &[]);
        s.media.title = "Next song".into();
        assert!(ui.immersive_music(&s));
    }

    #[test]
    fn wheel_resizes_and_prioritizes_scrollable_bodies() {
        let mut s = RuntimeSnapshot::with_config(AppConfig::default());
        let mut ui = Interaction::new();
        let pos = panel_placement();
        ui.event(Event::Wheel(-120, 280, 3), pos, &mut s, &[]);
        assert_eq!(s.state, NotchState::HoverPeek);
        ui.event(Event::Wheel(-120, 280, 20), pos, &mut s, &[]);
        assert_eq!(s.state, NotchState::ExpandedPanel);
        s.active_tab = NotchTab::Clipboard;
        s.clipboard = (0..5)
            .map(|i| xz_core::ClipboardEntry {
                id: i.to_string(),
                text: String::new(),
                source_app: String::new(),
                timestamp_ms: 0,
            })
            .collect();
        ui.event(Event::Wheel(-120, 280, 100), pos, &mut s, &[]);
        assert_eq!(ui.clipboard_scroll.target, 1.);
        ui.event(Event::Wheel(120, 280, 100), pos, &mut s, &[]);
        assert_eq!(ui.clipboard_scroll.target, 0.);
        assert_eq!(s.state, NotchState::ExpandedPanel);
        s.active_tab = NotchTab::Home;
        ui.audio_pane = true;
        s.audio_outputs = vec![xz_core::AudioOutputDevice::default(); 7];
        ui.event(Event::Wheel(-120, 280, 100), pos, &mut s, &[]);
        assert!(ui.audio_scroll.target > 0.);
        assert_eq!(s.state, NotchState::ExpandedPanel);
        ui.event(Event::Wheel(120, 280, 20), pos, &mut s, &[]);
        assert_eq!(s.state, NotchState::HoverPeek);
        ui.event(Event::Wheel(120, 280, 20), pos, &mut s, &[]);
        assert_eq!(s.state, NotchState::Dormant);
        s.config.personalization.island_style = IslandStyle::Capsule;
        ui.event(Event::Wheel(-120, 280, 20), pos, &mut s, &[]);
        assert_eq!(s.state, NotchState::ExpandedPanel);
    }

    #[test]
    fn clipboard_clicks_and_drag_scroll_do_not_fire_the_same_action() {
        let mut s = RuntimeSnapshot::with_config(AppConfig::default());
        let mut ui = Interaction::new();
        let pos = panel_placement();
        let now = Instant::now();
        s.state = NotchState::ExpandedPanel;
        s.active_tab = NotchTab::Clipboard;
        s.clipboard = (0..8)
            .map(|i| xz_core::ClipboardEntry {
                id: i.to_string(),
                text: format!("entry {i}"),
                source_app: String::new(),
                timestamp_ms: 0,
            })
            .collect();
        ui.hits.push(Hit {
            rect: Rect::xywh(30., 90., 300., 45.),
            action: Action::Copy("0".into()),
        });
        ui.event(Event::Down(50, 100, now), pos, &mut s, &[]);
        assert!(
            matches!(ui.event(Event::Release(50, 105, now), pos, &mut s, &[]), Effect::Copy(text) if text == "entry 0")
        );

        ui.event(Event::Down(50, 100, now), pos, &mut s, &[]);
        ui.event(Event::Move(50, 60, now), pos, &mut s, &[]);
        assert!(ui.clipboard_scroll.target > 0.);
        assert!(matches!(
            ui.event(Event::Release(50, 100, now), pos, &mut s, &[]),
            Effect::None
        ));
        ui.event(Event::Wheel(-30, 50, 15), pos, &mut s, &[]);
        assert_eq!(ui.clipboard_scroll.target, 0.25);
        assert_eq!(s.state, NotchState::ExpandedPanel);
    }

    #[test]
    fn workbench_gestures_skip_disabled_views_and_hud_expires_cleanly() {
        let mut s = RuntimeSnapshot::with_config(AppConfig::default());
        let mut ui = Interaction::new();
        let pos = panel_placement();
        let now = Instant::now();
        s.state = NotchState::ExpandedPanel;
        s.active_tab = NotchTab::Workbench;
        assert_eq!(s.workbench_view, WorkbenchView::FileShelf);
        assert!(!workbench_view_enabled(&s, WorkbenchView::Pomodoro));
        ui.event(Event::Down(150, 100, now), pos, &mut s, &[]);
        ui.event(Event::Release(100, 101, now), pos, &mut s, &[]);
        assert_eq!(s.workbench_view, WorkbenchView::Scratchpad);
        ui.event(Event::Down(100, 100, now), pos, &mut s, &[]);
        ui.event(Event::Release(150, 101, now), pos, &mut s, &[]);
        assert_eq!(s.workbench_view, WorkbenchView::FileShelf);

        s.hud = Some(xz_core::TransientHud {
            kind: HudKind::Otp,
            value: 1.,
            label: String::new(),
            detail: "123456".into(),
            expires_at_ms: 121100,
            verify_url: None,
            total_duration_ms: 20_000,
            notice_id: None,
            app_name: String::new(),
        });
        ui.tick_toolbox(&mut s, now + Duration::from_millis(121100), 121100);
        assert!(s.hud.is_none());
    }

    #[test]
    fn dormant_notch_auto_pops_on_otp_and_retracts_on_dismiss_keeping_notification() {
        let mut s = RuntimeSnapshot::with_config(AppConfig::default());
        s.config.personalization.island_style = IslandStyle::Notch;
        s.config.personalization.peek_pinned = false;
        s.state = NotchState::Dormant;
        s.notifications.push(xz_core::NotificationEntry {
            id: "n-otp-1".into(),
            app_name: "短信验证码".into(),
            title: "验证码 A7K-92M".into(),
            body: "您的登录验证码为 A7K-92M https://example.com/verify?t=abc".into(),
            timestamp_ms: 10_000,
            read: false,
        });
        let now_ms = xz_core::unix_time_ms();
        s.hud = Some(xz_core::TransientHud {
            kind: HudKind::Otp,
            value: 1.,
            label: "短信验证码".into(),
            detail: "A7K-92M".into(),
            expires_at_ms: now_ms + 20_000,
            verify_url: Some("https://example.com/verify?t=abc".into()),
            total_duration_ms: 20_000,
            notice_id: Some("n-otp-1".into()),
            app_name: "SMS".into(),
        });

        let mut ui = Interaction::new();
        let now = Instant::now();
        let sample = HoverSample {
            left_down: false,
            center_offset: 0.,
            notch_half_width: 110.,
            speed: 0.,
            browser_maximized: false,
        };
        assert!(ui.tick_toolbox(&mut s, now, now_ms));
        let next = ui.update(&s, false, sample, now);
        assert_eq!(next, NotchState::HoverPeek);
        s.state = next;

        // Clicking × dismisses the HUD and retracts Dormant while preserving Notification Center entry.
        let pos = panel_placement();
        ui.hits = vec![Hit {
            rect: Rect::xywh(280., 10., 22., 22.),
            action: Action::DismissOtpHud,
        }];
        let eff = ui.event(Event::Click(290, 18), pos, &mut s, &[]);
        assert!(matches!(eff, Effect::None));
        assert!(s.hud.is_none());
        assert_eq!(s.state, NotchState::Dormant);
        assert_eq!(s.notifications.len(), 1);
    }

    #[test]
    fn copy_otp_flashes_confirmation_then_retracts_auto_popped_notch() {
        let mut s = RuntimeSnapshot::with_config(AppConfig::default());
        s.config.personalization.island_style = IslandStyle::Notch;
        s.config.personalization.peek_pinned = false;
        s.state = NotchState::Dormant;
        let now_ms = xz_core::unix_time_ms();
        s.hud = Some(xz_core::TransientHud {
            kind: HudKind::Otp,
            value: 1.,
            label: "邮箱验证码".into(),
            detail: "849201".into(),
            expires_at_ms: now_ms + 20_000,
            verify_url: None,
            total_duration_ms: 20_000,
            notice_id: None,
            app_name: "Mail".into(),
        });

        let mut ui = Interaction::new();
        let now = Instant::now();
        let sample = HoverSample {
            left_down: false,
            center_offset: 0.,
            notch_half_width: 110.,
            speed: 0.,
            browser_maximized: false,
        };
        ui.tick_toolbox(&mut s, now, now_ms);
        s.state = ui.update(&s, false, sample, now);
        assert_eq!(s.state, NotchState::HoverPeek);

        let pos = panel_placement();
        ui.hits = vec![Hit {
            rect: Rect::xywh(220., 10., 52., 24.),
            action: Action::CopyOtp("849201".into()),
        }];
        let eff = ui.event(Event::Click(240, 18), pos, &mut s, &[]);
        assert!(matches!(eff, Effect::Copy(ref c) if c == "849201"));
        assert!(ui.otp_copied_until_ms > now_ms);
        // After 600ms confirmation completes, HUD clears and notch retracts to Dormant.
        ui.tick_toolbox(
            &mut s,
            now + Duration::from_millis(700),
            ui.otp_copied_until_ms + 10,
        );
        assert!(s.hud.is_none());
        assert_eq!(s.state, NotchState::Dormant);
    }

    #[test]
    fn mute_button_short_click_toggles_and_hold_drag_scrubs_volume_around_anchor() {
        let mut s = RuntimeSnapshot::with_config(AppConfig::default());
        let mut ui = Interaction::new();
        let pos = panel_placement();
        let now = Instant::now();
        s.state = NotchState::ExpandedPanel;
        s.active_tab = NotchTab::Home;
        s.system.volume_percent = 50;
        s.toggles.muted = false;
        ui.hits.push(Hit {
            rect: Rect::xywh(200., 218., 34., 28.),
            action: Action::Mute,
        });

        // Short tap without drag toggles mute.
        ui.event(Event::Down(217, 232, now), pos, &mut s, &[]);
        let tap = ui.event(
            Event::Release(217, 232, now + Duration::from_millis(60)),
            pos,
            &mut s,
            &[],
        );
        assert!(matches!(tap, Effect::Mute));

        // Hold & drag horizontally around the button anchor (anchor_x = 217 -> 50%).
        ui.event(Event::Down(217, 232, now), pos, &mut s, &[]);
        // Drag right by +38dp (~+25% of 152dp track -> ~75%).
        let up = ui.event(
            Event::Move(255, 232, now + Duration::from_millis(200)),
            pos,
            &mut s,
            &[],
        );
        assert!(matches!(up, Effect::SetVolume(v) if (73..=77).contains(&v)));
        // Drag far left to 0% automatically sets mute.
        let zero = ui.event(
            Event::Move(100, 232, now + Duration::from_millis(240)),
            pos,
            &mut s,
            &[],
        );
        assert!(matches!(zero, Effect::SetVolume(0)));
        assert!(s.toggles.muted);
        // Releasing after scrub does not double-toggle mute.
        let release = ui.event(
            Event::Release(100, 232, now + Duration::from_millis(260)),
            pos,
            &mut s,
            &[],
        );
        assert!(matches!(release, Effect::None));
    }

    #[test]
    fn workbench_file_shelf_stays_locked_when_pointer_leaves() {
        let mut s = RuntimeSnapshot::with_config(AppConfig::default());
        let mut ui = Interaction::new();
        let now = Instant::now();
        s.state = NotchState::ExpandedPanel;
        s.active_tab = NotchTab::Workbench;
        s.workbench_view = WorkbenchView::FileShelf;
        let sample = HoverSample {
            left_down: false,
            center_offset: 0.,
            notch_half_width: 100.,
            speed: 0.,
            browser_maximized: false,
        };
        assert_eq!(ui.update(&s, false, sample, now), NotchState::ExpandedPanel);
        assert_eq!(
            ui.update(&s, false, sample, now + Duration::from_secs(5)),
            NotchState::ExpandedPanel
        );
    }

    #[test]
    fn render_snapshot_carries_shelf_and_notes_only_for_workbench() {
        let mut s = RuntimeSnapshot::with_config(AppConfig::default());
        s.shelf = vec![ShelfItem {
            path: "example.txt".into(),
            name: "example.txt".into(),
            is_dir: false,
            size_bytes: 10,
        }];
        s.notes = vec![xz_core::QuickNote {
            id: "1".into(),
            text: "note".into(),
            done: false,
            created_ms: 1,
        }];
        let render =
            |s: &RuntimeSnapshot| snapshot_for_render(s, NotchState::ExpandedPanel, false, false);
        let home = render(&s);
        assert!(home.shelf.is_empty());
        assert_eq!(home.notes, s.notes);
        let dormant = snapshot_for_render(&s, NotchState::Dormant, false, false);
        assert!(dormant.shelf.is_empty() && dormant.notes.is_empty());
        s.active_tab = NotchTab::Workbench;
        let workbench = render(&s);
        assert_eq!(workbench.shelf, s.shelf);
        assert_eq!(workbench.notes, s.notes);
    }

    #[test]
    fn seek_and_audio_drags_commit_the_release_target() {
        let mut s = RuntimeSnapshot::with_config(AppConfig::default());
        let mut ui = Interaction::new();
        let pos = panel_placement();
        let now = Instant::now();
        s.state = NotchState::ExpandedPanel;
        s.media.duration_sec = 120.;
        ui.hits.push(Hit {
            rect: Rect::xywh(20., 146., 100., 15.),
            action: Action::Seek,
        });
        ui.event(Event::Down(40, 151, now), pos, &mut s, &[]);
        ui.event(Event::Move(70, 151, now), pos, &mut s, &[]);
        assert_eq!(ui.seek_preview.target, 50.);
        assert!(
            matches!(ui.event(Event::Release(95, 151, now), pos, &mut s, &[]),
            Effect::Media(MediaCommand::Seek(t)) if (t - 90.).abs() < 0.01)
        );

        ui.audio_pane = true;
        s.audio_outputs = (0..6)
            .map(|i| xz_core::AudioOutputDevice {
                id: i.to_string(),
                ..Default::default()
            })
            .collect();
        ui.hits = vec![
            Hit {
                rect: Rect::xywh(300., 85., 150., 144.),
                action: Action::AudioList(36.),
            },
            Hit {
                rect: Rect::xywh(300., 85., 150., 32.),
                action: Action::AudioOutputIndex(0),
            },
            Hit {
                rect: Rect::xywh(300., 121., 150., 32.),
                action: Action::AudioOutputIndex(1),
            },
        ];
        ui.event(Event::Down(340, 132, now), pos, &mut s, &[]);
        ui.event(Event::Move(340, 102, now), pos, &mut s, &[]);
        assert!(ui.audio_scroll.target > 0.);
        assert_eq!(ui.audio_drag_index, Some(0));
        assert!(
            matches!(ui.event(Event::Release(340, 102, now), pos, &mut s, &[]),
            Effect::SetOutputDevice(id) if id == "0")
        );
    }

    #[test]
    fn dormant_capsule_stays_inside_its_host_and_refreshes_at_one_hz() {
        let mut cfg = AppConfig::default();
        cfg.personalization.island_style = IslandStyle::Capsule;
        let animator = NotchAnimator::new(&cfg.personalization);
        let placement = panel_placement();
        let shape = placement.shape(&animator, false, 0.);
        assert_eq!(shape.bounds.top, 10.);
        assert!(shape.bounds.bottom <= placement.height as f32);
        assert!(!shape.contains(280., 9.));
        assert!(shape.contains(280., 11.));
        assert_eq!(
            content_for(NotchState::Dormant, IslandStyle::Capsule),
            NotchState::HoverPeek
        );
        assert_eq!(
            FramePacer::compute_budget_for_surface(
                &cfg.performance,
                NotchState::Dormant,
                false,
                false,
                60,
                false,
                false,
                true,
            ),
            FrameBudget::Interval(Duration::from_secs(1))
        );
    }

    #[test]
    fn notch_pull_commits_at_38_dp_and_shorter_pulls_cancel() {
        let now = Instant::now();
        for dy in [37, 38, 52] {
            let mut s = RuntimeSnapshot::with_config(AppConfig::default());
            let mut ui = Interaction::new();
            let pos = panel_placement();
            ui.event(Event::Down(280, 3, now), pos, &mut s, &[]);
            assert!(matches!(
                ui.event(Event::Move(281, 3 + dy, now), pos, &mut s, &[]),
                Effect::None
            ));
            let pull = ui.morph.as_ref().filter(|drag| drag.active).unwrap().pull();
            assert!((0.6..=0.72).contains(&pull.0));
            assert!(pull.1 > 0.);
            let effect = ui.event(Event::Release(281, 3 + dy, now), pos, &mut s, &[]);
            assert_eq!(
                matches!(effect, Effect::Style(IslandStyle::Capsule)),
                dy >= 38
            );
            assert!(ui.tracker.is_none());
            assert_eq!(s.state, NotchState::Dormant);
        }
    }

    #[test]
    fn capsule_pull_commits_by_distance_edge_or_upward_release() {
        let now = Instant::now();
        let pos = panel_placement();
        for (origin, x, y, release) in [
            (49, 281, 21, false), // 28 dp
            (20, 300, 14, false), // magnetic screen edge
            (40, 281, 27, true),  // upward gesture released
        ] {
            let mut s = RuntimeSnapshot::with_config(AppConfig::default());
            s.config.personalization.island_style = IslandStyle::Capsule;
            let mut ui = Interaction::new();
            ui.event(Event::Down(280, origin, now), pos, &mut s, &[]);
            let effect = ui.event(
                if release {
                    Event::Release(x, y, now)
                } else {
                    Event::Move(x, y, now)
                },
                pos,
                &mut s,
                &[],
            );
            assert!(matches!(effect, Effect::Style(IslandStyle::Notch)));
            assert!(ui.tracker.is_none());
            assert_eq!(s.state, NotchState::Dormant);
        }
    }

    #[test]
    fn normal_click_and_lifted_slot_swap_keep_priority() {
        let now = Instant::now();
        let pos = panel_placement();
        for style in [IslandStyle::Notch, IslandStyle::Capsule] {
            let mut s = RuntimeSnapshot::with_config(AppConfig::default());
            s.config.personalization.island_style = style;
            let mut ui = Interaction::new();
            ui.event(Event::Down(280, 26, now), pos, &mut s, &[]);
            ui.event(Event::Release(280, 34, now), pos, &mut s, &[]);
            assert_eq!(s.state, NotchState::ExpandedPanel);
        }

        let mut s = RuntimeSnapshot::with_config(AppConfig::default());
        s.config.personalization.island_style = IslandStyle::Capsule;
        let mut ui = Interaction::new();
        let a = Rect::xywh(20., 16., 40., 34.);
        let b = Rect::xywh(66., 16., 40., 34.);
        ui.hits.extend([
            Hit {
                rect: a,
                action: Action::Slot(Slot::Peek(0)),
            },
            Hit {
                rect: b,
                action: Action::Slot(Slot::Peek(1)),
            },
        ]);
        let mut expected = s.config.personalization.peek_bar.clone();
        let (z0, z1) = (expected.items[0].zone, expected.items[1].zone);
        expected.items.swap(0, 1);
        expected.items[0].zone = z0;
        expected.items[1].zone = z1;
        ui.event(Event::Down(40, 33, now), pos, &mut s, &[]);
        let held = now + LONG_PRESS;
        ui.track_drag(held, &mut s);
        assert!(ui.tracker.as_ref().unwrap().dragging);
        let effect = ui.event(Event::Move(87, 14, held), pos, &mut s, &[]);
        assert!(matches!(effect, Effect::None));
        assert!(!ui.morph.as_ref().unwrap().active);
        ui.event(Event::Move(90, 33, held), pos, &mut s, &[]);
        assert!(ui.track_drag(held, &mut s));
        assert_eq!(s.config.personalization.peek_bar, expected);
    }

    #[test]
    fn tab_scrubbing_selects_live_before_long_press_and_settles_on_release() {
        let placement = panel_placement();
        let now = Instant::now();
        let mut s = RuntimeSnapshot::with_config(AppConfig::default());
        s.state = NotchState::ExpandedPanel;
        let mut ui = Interaction::new();

        for lyrics in [false, true] {
            s.active_tab = NotchTab::Home;
            ui.lyrics_mode = lyrics;
            ui.lyrics_blend.target = if lyrics { 100. } else { 0. };
            ui.tab_slide = SpringChannel::new(0.);
            ui.hits.clear();
            let tab_list =
                renderer::visible_tabs(s.config.toolbox.enable_workbench_tab, s.config.ai.enabled);
            let tabs = renderer::tab_rects(560., 0., lyrics, tab_list.len());
            renderer::push_tab_strip(&mut ui.hits, tab_list, &tabs);
            let x = |i: usize| center(tabs[i]).0.round() as i32;
            ui.event(Event::Down(x(0), 25, now), placement, &mut s, &[]);
            assert_eq!(s.active_tab, NotchTab::Home);
            let early = now + Duration::from_millis(17);
            for i in [1, 2, 3, 4, 5, 3] {
                ui.event(Event::Move(x(i), 25, early), placement, &mut s, &[]);
                assert_eq!(s.active_tab, tab_list[i]);
                assert!(!ui.lyrics_mode);
                assert_eq!(ui.lyrics_blend.target, 0.);
            }
            let move_x = x(3) + 5;
            ui.event(Event::Move(move_x, 25, early), placement, &mut s, &[]);
            assert!((300. ..350.).contains(&ui.tab_slide.value));
            ui.event(Event::Release(move_x, 25, early), placement, &mut s, &[]);
            assert_eq!(s.active_tab, NotchTab::Clipboard);
            assert_eq!(ui.tab_slide.target, 300.);
            assert!(ui.tab_scrub.is_none());
            for _ in 0..240 {
                ui.tab_slide.step_tuned(1. / 240., 500., 0.83);
            }
            assert_eq!(ui.tab_slide.value, 300.);
        }

        ui.hits.clear();
        let tab_list =
            renderer::visible_tabs(s.config.toolbox.enable_workbench_tab, s.config.ai.enabled);
        let tabs = renderer::tab_rects(560., 3., false, tab_list.len());
        renderer::push_tab_strip(&mut ui.hits, tab_list, &tabs);
        let x = center(tabs[2]).0.round() as i32;
        ui.event(Event::Down(x, 25, now), placement, &mut s, &[]);
        assert_eq!(s.active_tab, NotchTab::Clipboard);
        ui.event(Event::Release(x, 25, now), placement, &mut s, &[]);
        assert_eq!(s.active_tab, NotchTab::System);

        // Selecting AiChat (slot 5) vs Workbench (slot 6) must strictly match visible_tabs index
        ui.select_tab(&mut s, NotchTab::AiChat);
        assert_eq!(s.active_tab, NotchTab::AiChat);
        assert_eq!(ui.tab_slide.target, 500.);
        ui.select_tab(&mut s, NotchTab::Workbench);
        assert_eq!(s.active_tab, NotchTab::Workbench);
        assert_eq!(ui.tab_slide.target, 600.);
    }

    #[test]
    fn media_clicks_give_transport_and_seek_priority_over_lyrics() {
        let placement = panel_placement();
        let now = Instant::now();
        let mut s = RuntimeSnapshot::with_config(AppConfig::default());
        s.state = NotchState::ExpandedPanel;
        s.media.duration_sec = 120.;
        let mut ui = Interaction::new();
        let mut click = |ui: &mut Interaction, x, y| {
            ui.event(Event::Down(x, y, now), placement, &mut s, &[]);
            ui.event(Event::Release(x, y, now), placement, &mut s, &[])
        };
        let compact = renderer::MediaControls::new(Rect::xywh(14., 52., 172., 192.), false);
        compact.push_hits(&mut ui.hits, true);
        ui.hits.push(Hit {
            rect: Rect::xywh(14., 52., 172., 192.),
            action: Action::Slot(Slot::Column(0)),
        });
        assert!(matches!(
            click(&mut ui, 100, 204),
            Effect::Media(MediaCommand::TogglePlayPause)
        ));
        assert!(matches!(
            click(&mut ui, 100, 152),
            Effect::Media(MediaCommand::Seek(position)) if (position - 60.).abs() < 0.01
        ));
        assert!(!ui.lyrics_mode);
        assert!(matches!(click(&mut ui, 100, 91), Effect::None));
        assert!(ui.lyrics_mode);

        let expanded = renderer::MediaControls::new(Rect::xywh(14., 52., 260., 192.), true);
        expanded.push_hits(&mut ui.hits, true);
        assert!(matches!(click(&mut ui, 222, 232), Effect::Mute));
        assert!(ui.lyrics_mode);
        assert!(matches!(
            click(&mut ui, 118, 232),
            Effect::Media(MediaCommand::SetSleepTimer(Some(900)))
        ));
        assert!(matches!(click(&mut ui, 170, 232), Effect::None));
        assert!(ui.audio_pane);
        expanded.push_hits(&mut ui.hits, true);
        assert!(matches!(click(&mut ui, 54, 85), Effect::None));
        assert!(!ui.lyrics_mode);
        assert!(!ui.audio_pane);
    }

    #[test]
    fn hover_guard_requires_centered_slow_dwell_and_no_drag() {
        let display = DisplayConfig::default();
        let baseline = HoverSample {
            left_down: false,
            center_offset: 0.,
            notch_half_width: 50.,
            speed: 30.,
            browser_maximized: false,
        };
        let triggers = |sample: HoverSample, elapsed| {
            should_trigger_hover(
                sample.required_dwell(&display, 120),
                Duration::from_millis(elapsed),
            )
        };
        assert!(!triggers(
            HoverSample {
                speed: 600.,
                ..baseline
            },
            500
        ));
        assert!(!triggers(
            HoverSample {
                left_down: true,
                ..baseline
            },
            500
        ));
        assert!(!triggers(
            HoverSample {
                center_offset: 23.,
                ..baseline
            },
            500
        ));
        // When foreground top-snapped browser is protected, hover never wakes Dormant notch.
        assert!(!triggers(
            HoverSample {
                browser_maximized: true,
                ..baseline
            },
            10_000
        ));
        // Outside browser protection, normal centered slow dwell triggers at hover_delay_ms.
        assert!(!triggers(baseline, 119));
        assert!(triggers(baseline, 120));
    }

    #[test]
    fn browser_passthrough_and_wheel_wake_only_apply_to_unpinned_dormant_notch() {
        // Unpinned Dormant Notch with foreground top browser -> passthrough enabled
        assert!(should_passthrough_for_browser(
            false,
            false,
            IslandStyle::Notch,
            NotchState::Dormant,
            false,
            true,
            true
        ));
        // Pinned HoverPeek or already-awake HoverPeek/ExpandedPanel -> normal interactive clicks
        assert!(!should_passthrough_for_browser(
            false,
            false,
            IslandStyle::Notch,
            NotchState::HoverPeek,
            true,
            true,
            true
        ));
        assert!(!should_passthrough_for_browser(
            false,
            false,
            IslandStyle::Notch,
            NotchState::HoverPeek,
            false,
            true,
            true
        ));
        assert!(!should_passthrough_for_browser(
            false,
            false,
            IslandStyle::Notch,
            NotchState::ExpandedPanel,
            false,
            true,
            true
        ));
        // Capsule mode or guard disabled or non-browser foreground -> never passthrough
        assert!(!should_passthrough_for_browser(
            false,
            false,
            IslandStyle::Capsule,
            NotchState::Dormant,
            false,
            true,
            true
        ));
        assert!(!should_passthrough_for_browser(
            false,
            false,
            IslandStyle::Notch,
            NotchState::Dormant,
            false,
            false,
            true
        ));
        assert!(!should_passthrough_for_browser(
            false,
            false,
            IslandStyle::Notch,
            NotchState::Dormant,
            false,
            true,
            false
        ));

        // Wheel-wake works step-by-step even if wheel_resize_island is disabled by user
        let mut s = RuntimeSnapshot::with_config(AppConfig::default());
        s.config.personalization.island_style = IslandStyle::Notch;
        s.config.personalization.wheel_resize_island = false;
        s.config.display.browser_smart_guard = true;
        let mut ui = Interaction::new();
        ui.hover.browser_maximized = true;
        let pos = panel_placement();

        // Upward wheel in Dormant does nothing
        ui.event(Event::BrowserWheelWake(120), pos, &mut s, &[]);
        assert_eq!(s.state, NotchState::Dormant);
        // Downward wheel in Dormant wakes HoverPeek
        ui.event(Event::BrowserWheelWake(-120), pos, &mut s, &[]);
        assert_eq!(s.state, NotchState::HoverPeek);
        // Subsequent downward wheel expands to ExpandedPanel
        ui.event(Event::Wheel(-120, 280, 20), pos, &mut s, &[]);
        assert_eq!(s.state, NotchState::ExpandedPanel);
        // Upward wheel collapses step-by-step back to HoverPeek then Dormant
        ui.event(Event::Wheel(120, 280, 20), pos, &mut s, &[]);
        assert_eq!(s.state, NotchState::HoverPeek);
        ui.event(Event::Wheel(120, 280, 20), pos, &mut s, &[]);
        assert_eq!(s.state, NotchState::Dormant);
    }

    #[test]
    fn browser_wheel_wake_rect_covers_notch_ears_and_top_strip() {
        let pos = panel_placement();
        let geom = NotchGeometry {
            width: 140.,
            height: 6.,
            top_offset: 0.,
            top_radius: 0.,
            ear_radius: 10.,
            bottom_radius: 6.,
            detach: 0.,
        };
        let shape = Shape {
            bounds: Rect::xywh(210., 0., 140., 6.),
            geom,
            tilt: 0.,
        };
        let rect = browser_wheel_wake_rect(pos, &shape);
        assert_eq!(rect, [192, 0, 368, 24]);
    }

    #[test]
    fn fullscreen_and_browser_guard_block_dormant_notch_pointer_clicks() {
        let mut s = RuntimeSnapshot::with_config(AppConfig::default());
        s.config.personalization.island_style = IslandStyle::Notch;
        s.config.personalization.peek_pinned = false;
        s.state = NotchState::Dormant;

        // Fullscreen blocks left-click expansion even when hide_in_fullscreen is disabled
        s.config.display.hide_in_fullscreen = false;
        s.fullscreen_active = true;
        assert!(should_block_dormant_pointer_input(&s, false));

        // Non-fullscreen browser at notch blocks left-click expansion when guard is on
        s.fullscreen_active = false;
        s.config.display.browser_smart_guard = true;
        assert!(should_block_dormant_pointer_input(&s, true));
        assert!(!should_block_dormant_pointer_input(&s, false));

        // Pinned peek or Capsule mode keeps direct pointer clicks
        s.config.personalization.peek_pinned = true;
        assert!(!should_block_dormant_pointer_input(&s, true));
    }

    #[test]
    fn plugins_tab_supports_pixel_smooth_scroll_detail_navigation_and_wheel_consumption() {
        let mut s = RuntimeSnapshot::with_config(AppConfig::default());
        s.state = NotchState::ExpandedPanel;
        s.active_tab = NotchTab::Plugins;
        let mk = |id: &str| xz_core::PluginCardSnapshot {
            manifest: xz_core::PluginManifest {
                id: id.into(),
                name: id.into(),
                description: "desc".into(),
                version: "1.0.0".into(),
                api_version: "1".into(),
                kind: xz_core::PluginKind::TomlCard,
                entry: "manifest.toml".into(),
                permissions: Vec::new(),
                surfaces: xz_core::PluginSurfaces::default(),
                category: Some(xz_core::PluginCategory::Hybrid),
            },
            enabled: true,
            badge_text: String::new(),
            summary_text: "summary".into(),
            nodes: vec![
                xz_core::UiNode::Text {
                    text: "a".into(),
                    role: xz_core::TextRole::Body,
                };
                5
            ],
        };
        let cards = vec![mk("p1"), mk("p2"), mk("p3"), mk("p4"), mk("p5")];
        let mut ui = Interaction::new();
        let pos = panel_placement();

        // Wheel inside Plugins tab smoothly scrolls pixel target without collapsing island
        ui.event(Event::Wheel(-120, 280, 120), pos, &mut s, &cards);
        assert_eq!(s.state, NotchState::ExpandedPanel);
        assert_eq!(ui.plugin_list_scroll.target, 42.);

        // Opening detail transitions into plugin settings view
        ui.hits.push(Hit {
            rect: Rect::xywh(20., 60., 200., 50.),
            action: Action::PluginOpenDetail("p1".into()),
        });
        ui.event(Event::Click(60, 80), pos, &mut s, &cards);
        assert_eq!(ui.plugin_detail_id.as_deref(), Some("p1"));
        assert_eq!(ui.plugin_detail_slide.target, 1.);

        // Wheel inside detail view scrolls detail body smoothly and stays expanded
        ui.event(Event::Wheel(-120, 280, 140), pos, &mut s, &cards);
        assert_eq!(s.state, NotchState::ExpandedPanel);
        assert!(ui.plugin_detail_scroll.target > 0.);

        // Right-click inside detail returns to plugin list first instead of collapsing
        ui.event(Event::RightClick(280, 140), pos, &mut s, &cards);
        assert_eq!(s.state, NotchState::ExpandedPanel);
        assert_eq!(s.active_tab, NotchTab::Plugins);
        assert!(ui.plugin_detail_id.is_none());
    }

    #[test]
    fn mark_all_read_click_updates_every_notification() {
        let mut snapshot = RuntimeSnapshot::with_config(AppConfig::default());
        snapshot.state = NotchState::ExpandedPanel;
        snapshot.notifications = [false, true, false]
            .into_iter()
            .enumerate()
            .map(|(index, read)| xz_core::NotificationEntry {
                id: index.to_string(),
                app_name: "Mail".into(),
                title: String::new(),
                body: String::new(),
                timestamp_ms: 0,
                read,
            })
            .collect();
        let placement = Placement {
            monitor: HMONITOR::default(),
            x: 0,
            y: 0,
            width: 520,
            height: 276,
            dpi: 96,
            refresh: 60,
            max_notch_width: 480.,
        };
        let mut interaction = Interaction::new();
        interaction.hits.push(Hit {
            rect: Rect::xywh(300., 123., 102., 24.),
            action: Action::MarkAllRead,
        });
        interaction.event(Event::Click(350, 135), placement, &mut snapshot, &[]);
        assert_eq!(snapshot.notifications.len(), 3);
        assert!(snapshot.notifications.iter().all(|entry| entry.read));
    }

    #[test]
    fn press_clicks_before_deadline_and_lifts_when_held() {
        let start = Instant::now();
        let now = start + LONG_PRESS - Duration::from_millis(1);
        let mut press = PressTracker::new(Some(Slot::Peek(0)), (0., 0.), (10, 10), start);
        press.moved((3., 4.), now);
        press.update(now);
        assert!(press.clicks(now));
        assert!(!press.dragging);
        assert!(press.scale_target(now) < 100.);
        press.update(start + LONG_PRESS);
        assert!(press.dragging);
        assert_eq!(press.scale_target(start + LONG_PRESS), 104.5);
        assert!(!press.clicks(start + LONG_PRESS));

        let mut moved = PressTracker::new(Some(Slot::Tile(0)), (0., 0.), (0, 0), start);
        moved.moved((6., 0.), now);
        moved.moved((0., 0.), now);
        moved.update(start + LONG_PRESS);
        assert!(!moved.dragging);
        assert!(!moved.clicks(now));
    }

    #[test]
    fn slot_swaps_cross_midpoints_and_displaced_neighbors_settle() {
        for (source, target) in [
            (Slot::Peek(0), Slot::Peek(2)),
            (Slot::Column(0), Slot::Column(2)),
            (Slot::Tile(0), Slot::Tile(2)),
        ] {
            let vertical = matches!(source, Slot::Tile(_));
            let a = Rect::xywh(0., 0., 40., 40.);
            let b = if vertical {
                Rect::xywh(0., 50., 40., 40.)
            } else {
                Rect::xywh(50., 0., 40., 40.)
            };
            let hits = [
                Hit {
                    rect: b,
                    action: Action::Slot(Slot::Peek(1)),
                },
                Hit {
                    rect: a,
                    action: Action::Slot(source),
                },
                Hit {
                    rect: b,
                    action: Action::Slot(target),
                },
            ];
            let compatible_hits = if vertical || matches!(source, Slot::Column(_)) {
                &hits[..]
            } else {
                &hits[1..]
            };
            let before = if vertical { (20., 69.) } else { (69., 20.) };
            let midpoint = center(b);
            assert!(
                matches!(drop_slot(compatible_hits, source, before), Some((found, _, false)) if found == target)
            );
            assert!(
                matches!(drop_slot(compatible_hits, source, midpoint), Some((found, _, true)) if found == target)
            );

            let mut s = RuntimeSnapshot::with_config(xz_core::AppConfig::default());
            let p = &s.config.personalization;
            let mut expected = (p.peek_bar.clone(), p.home_layout.clone());
            match source {
                Slot::Peek(_) => {
                    let (z0, z2) = (expected.0.items[0].zone, expected.0.items[2].zone);
                    expected.0.items.swap(0, 2);
                    expected.0.items[0].zone = z0;
                    expected.0.items[2].zone = z2;
                }
                Slot::Column(_) => expected.1.columns.swap(0, 2),
                Slot::Tile(_) => expected.1.quick_tiles.swap(0, 2),
            }
            let mut slots = std::array::from_fn(|_| SlotMotion::new());
            swap_slots(&mut s, &mut slots, (source, a), (target, b), &mut []);
            assert_eq!(s.config.personalization.peek_bar, expected.0);
            assert_eq!(s.config.personalization.home_layout, expected.1);
            let motion = &mut slots[source.index()];
            assert_eq!(
                (motion.x.value, motion.y.value),
                if vertical { (0., 50.) } else { (50., 0.) }
            );
            for _ in 0..240 {
                for channel in motion.channels() {
                    channel.step_tuned(1. / 240., 420., 0.78);
                }
            }
            assert_eq!((motion.x.value, motion.y.value), (0., 0.));
            assert!(!motion.moving());
        }
    }

    #[test]
    fn peek_swap_preserves_centers_when_module_widths_differ() {
        let a = Rect::xywh(0., 0., 80., 32.);
        let middle = Rect::xywh(86., 0., 40., 32.);
        let b = Rect::xywh(132., 0., 30., 32.);
        let mut hits = [
            Hit {
                rect: a,
                action: Action::Slot(Slot::Peek(0)),
            },
            Hit {
                rect: middle,
                action: Action::Slot(Slot::Peek(1)),
            },
            Hit {
                rect: b,
                action: Action::Slot(Slot::Peek(2)),
            },
        ];
        let mut s = RuntimeSnapshot::with_config(xz_core::AppConfig::default());
        let mut motion = std::array::from_fn(|_| SlotMotion::new());
        swap_slots(
            &mut s,
            &mut motion,
            (Slot::Peek(0), a),
            (Slot::Peek(2), b),
            &mut hits,
        );
        for (i, (hit, old)) in hits.iter().zip([b, middle, a]).enumerate() {
            let new = center(hit.rect).0;
            assert_eq!(new + motion[i].x.value, center(old).0);
        }
        assert_eq!(hits[0].rect.right + 6., hits[1].rect.left);
        assert_eq!(hits[1].rect.right + 6., hits[2].rect.left);
        assert_eq!(hits[2].rect.right, b.right);
    }

    #[test]
    #[ignore = "opens a topmost window and requires an interactive Windows desktop"]
    fn composition_window_presents_handles_clicks_and_returns_to_idle() {
        let mut config = xz_core::AppConfig::default();
        config.display.hide_in_fullscreen = false;
        config.performance.fullscreen_pause = false;
        config.personalization.theme_mode = ThemeMode::LiquidGlass;
        let mut snapshot = RuntimeSnapshot::with_config(config);
        snapshot.media.title = "测试曲目".into();
        snapshot.media.artist = "测试歌手".into();
        snapshot.media.position_sec = 3.;
        snapshot.media.duration_sec = 60.;
        snapshot.lyrics = xz_core::LyricsSnapshot {
            track_key: xz_bridges::lyrics::track_key(&snapshot.media.title, &snapshot.media.artist),
            status: xz_core::LyricsStatus::Synced,
            applied_offset_ms: 0,
            lines: xz_bridges::lyrics::parse_lrc(
                "[00:01.00]第一行\n[00:03.00]第二行\n[00:05.00]第三行",
            ),
        };
        synthetic_backdrop_presents(&snapshot).expect("synthetic backdrop present");
        let runtime = Arc::new(Mutex::new(snapshot));
        runtime.lock().unwrap().toggles.hover_expand = false;
        let settings = Arc::new(AtomicBool::new(false));
        let renderer = {
            let runtime = runtime.clone();
            let settings = settings.clone();
            thread::spawn(move || {
                run(
                    runtime,
                    Arc::new(Mutex::new(Vec::new())),
                    NotchCallbacks {
                        on_open_settings: Arc::new(move || settings.store(true, Ordering::Release)),
                        on_media_cmd: Arc::new(|_| {}),
                        on_reload_plugins: Arc::new(|| {}),
                        on_exit: Arc::new(|| {}),
                    },
                )
            })
        };
        let await_state = |stage: &str, ready: &dyn Fn() -> bool| -> Result<()> {
            let deadline = Instant::now() + Duration::from_secs(4);
            while !ready() {
                if renderer.is_finished() || Instant::now() >= deadline {
                    return Err(Error::new(E_FAIL, format!("Timed out waiting for {stage}")));
                }
                thread::sleep(Duration::from_millis(20));
            }
            Ok(())
        };

        let find = || unsafe { FindWindowW(CLASS, PCWSTR::null()) };
        let visible = |hwnd| unsafe { IsWindowVisible(hwnd).as_bool() };
        let exercise = || -> Result<()> {
            await_state("initial visibility", &|| find().is_ok_and(visible))?;
            let hwnd = find()?;
            await_state("initial dormancy", &|| {
                runtime_lock(&runtime).is_ok_and(|s| s.perf.sleeping)
            })?;
            let check_idle = |label: &str, visible_bar| -> Result<()> {
                let presents = PRESENT_COUNT.load(Ordering::Relaxed);
                let start = Instant::now();
                let before = process_cpu_time()?;
                thread::sleep(Duration::from_secs(2));
                let cpu = (process_cpu_time()? - before).as_secs_f64();
                let processors = thread::available_parallelism().map_or(1, |n| n.get()) as f64;
                eprintln!(
                "{label} dormant: {:.3}% of one logical CPU, {:.3}% across {processors:.0} logical CPUs",
                100. * cpu / start.elapsed().as_secs_f64(),
                100. * cpu / start.elapsed().as_secs_f64() / processors
            );
                let after = PRESENT_COUNT.load(Ordering::Relaxed);
                let updates = after.saturating_sub(presents);
                if presents == 0
                    || if visible_bar {
                        updates > 3
                    } else {
                        updates != 0
                    }
                {
                    return Err(Error::new(
                        E_FAIL,
                        format!("Dormant swap chain present count changed: {presents} -> {after}"),
                    ));
                }
                Ok(())
            };
            check_idle("Notch", false)?;
            let set_style = |style| -> Result<()> {
                let presents = PRESENT_COUNT.load(Ordering::Relaxed);
                runtime_lock(&runtime)?.config.personalization.island_style = style;
                await_state("island style animation to settle", &|| {
                    PRESENT_COUNT.load(Ordering::Relaxed) != presents
                        && runtime_lock(&runtime).is_ok_and(|s| {
                            if style == IslandStyle::Capsule {
                                !s.perf.sleeping && s.perf.current_fps <= 1.2
                            } else {
                                s.perf.sleeping && s.perf.current_fps == 0.
                            }
                        })
                })
            };
            set_style(IslandStyle::Capsule)?;
            check_idle("Capsule", true)?;
            set_style(IslandStyle::Notch)?;
            let mut bounds = windows::Win32::Foundation::RECT::default();
            unsafe { GetClientRect(hwnd, &mut bounds)? };
            let width = bounds.right;
            let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) };
            let scale = dpi as f32 / 96.;
            let post_click = |x: i32, y: i32| unsafe {
                let point = LPARAM(((y << 16) | x) as isize);
                PostMessageW(hwnd, WM_LBUTTONDOWN, WPARAM(0), point)?;
                PostMessageW(hwnd, WM_LBUTTONUP, WPARAM(0), point)
            };
            runtime_lock(&runtime)?.toggles.pinned = true;
            post_click(width / 2, 2)?;
            await_state("expanded panel", &|| {
                runtime_lock(&runtime)
                    .is_ok_and(|s| s.state == NotchState::ExpandedPanel && s.perf.current_fps > 0.)
            })?;
            thread::sleep(Duration::from_millis(500));
            post_click(width / 2 + (246. * scale) as i32, (22. * scale) as i32)?;
            await_state("settings callback", &|| settings.load(Ordering::Acquire))?;
            post_click(width / 2 - (210. * scale) as i32, (89. * scale) as i32)?;
            thread::sleep(Duration::from_millis(350));
            // The physical center is the System dot in lyrics mode and empty in the normal tab row.
            post_click(width / 2, (25. * scale) as i32)?;
            await_state("System via the lyrics tab strip", &|| {
                runtime_lock(&runtime).is_ok_and(|s| s.active_tab == NotchTab::System)
            })?;
            let find_popup = || unsafe { FindWindowW(tray_popup::CLASS, PCWSTR::null()) };
            let cursor = cursor();
            post(RenderWakeup::ShowTrayMenu(cursor.x, cursor.y))?;
            await_state("tray popup visibility", &|| find_popup().is_ok_and(visible))?;
            let menu = find_popup()?;
            unsafe { PostMessageW(menu, WM_KEYDOWN, WPARAM(0x1b), LPARAM(0))? };
            await_state("tray popup dismissal", &|| find_popup().is_err())?;

            settings.store(false, Ordering::Release);
            post(RenderWakeup::ShowTrayMenu(cursor.x, cursor.y))?;
            await_state("tray popup reopening", &|| find_popup().is_ok_and(visible))?;
            let menu = find_popup()?;
            let mut rect = windows::Win32::Foundation::RECT::default();
            unsafe {
                GetClientRect(menu, &mut rect)?;
                let x = rect.right * 50 / 252;
                let y = rect.bottom * 283 / 344;
                PostMessageW(
                    menu,
                    WM_LBUTTONUP,
                    WPARAM(0),
                    LPARAM(((y << 16) | x) as isize),
                )?;
            }
            await_state("tray settings action and dismissal", &|| {
                settings.load(Ordering::Acquire) && find_popup().is_err()
            })?;

            post(RenderWakeup::ToggleVisibility)?;
            await_state("hidden dormancy", &|| {
                !visible(hwnd)
                    && runtime_lock(&runtime)
                        .is_ok_and(|s| s.perf.sleeping && s.perf.current_fps == 0.)
            })?;
            Ok(())
        };
        let exercised = exercise();
        let _ = post(RenderWakeup::Shutdown);
        let rendered = renderer.join().expect("renderer panicked");
        assert!(rendered.is_ok(), "renderer error: {rendered:?}");
        assert!(exercised.is_ok(), "smoke test error: {exercised:?}");
    }
    fn synthetic_backdrop_presents(snapshot: &RuntimeSnapshot) -> Result<()> {
        use crate::{
            backdrop::BackdropFrame,
            dcomp::{color, GlassStyle},
        };

        let _thread = ThreadContext::enter()?;
        let pos = Placement::select(snapshot, cursor(), None, true)?;
        let host = Host::create(pos)?;
        let mut graphics = Graphics::new(
            host.hwnd,
            pos.width as u32,
            pos.height as u32,
            pos.dpi,
            Default::default(),
            1.0,
            true,
            xz_core::FontPreset::ModernMix,
            "",
        )?;
        let shape = pos.shape(
            &NotchAnimator::new(&snapshot.config.personalization),
            false,
            0.,
        );
        let bounds = Rect {
            bottom: 42.,
            ..shape.bounds
        };
        let (fill, rim) = graphics.shell_paths(bounds, &shape.geom, 0.)?;
        let mut sample = BackdropFrame {
            seq: 1,
            width: 4,
            height: 4,
            screen_x: 0,
            screen_y: 0,
            screen_w: pos.width,
            screen_h: pos.height,
            bgra: [175, 128, 60, 255].repeat(16),
            luminance: 0.45,
        };
        let style = GlassStyle {
            tint: color(0x1C1C22, 0.78),
            outline: color(0x101218, 0.28),
            rim_top: color(0xFFFFFF, 0.24),
            rim_bottom: color(0xFFFFFF, 0.05),
            ..GlassStyle::default()
        };
        let liquid = GlassStyle {
            is_liquid: true,
            refraction: 0.75,
            bevel_top: color(0xBAE6FD, 0.42),
            glint_color: color(0xFFFFFF, 0.20),
            ..style
        };
        for (channel, layer) in [(60, &style), (120, &liquid)] {
            sample.bgra[2] = channel;
            sample.seq += 1;
            graphics.update_backdrop(&sample)?;
            graphics.glass_layered(
                (&fill, &rim),
                layer,
                bounds,
                Some((center(bounds).0, 20.)),
                pos.scale(),
                Some((sample.seq, sample.region())),
            )?;
            graphics.present()?;
        }
        assert_eq!(graphics.present_count(), 2);
        Ok(())
    }

    fn process_cpu_time() -> Result<Duration> {
        use windows::Win32::{
            Foundation::FILETIME,
            System::Threading::{GetCurrentProcess, GetProcessTimes},
        };
        let mut creation = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut creation,
                &mut exit,
                &mut kernel,
                &mut user,
            )?
        };
        let ticks =
            |time: FILETIME| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
        Ok(Duration::from_nanos((ticks(kernel) + ticks(user)) * 100))
    }

    #[test]
    fn ios_edit_mode_enters_on_long_press_and_supports_remove_add_divider_and_timezone() {
        let mut config = AppConfig::default();
        config.sanitize();
        let mut s = RuntimeSnapshot::with_config(config);
        let mut interaction = Interaction::new();

        // Long pressing a Home or Peek slot switches into iOS edit mode while allowing swap.
        let origin = (100., 120.);
        let start = Instant::now();
        let mut tracker = PressTracker::new(Some(Slot::Column(0)), origin, (100, 120), start);
        let after_hold = start + LONG_PRESS;
        tracker.update(after_hold);
        interaction.tracker = Some(tracker);
        interaction.hits.push(Hit {
            rect: Rect::xywh(50., 60., 160., 180.),
            action: Action::Slot(Slot::Column(0)),
        });
        interaction.track_drag(after_hold, &mut s);
        assert!(interaction.edit.active);
        assert_eq!(interaction.edit.layer, Some(EditLayer::Home));

        // Remove QuickTiles (slot 2) leaving 2 columns, then add Notes back.
        interaction.handle_edit_click(&mut s, &Action::EditRemove(EditTarget::Home(2)));
        assert_eq!(
            s.config
                .personalization
                .home_layout
                .modules
                .iter()
                .filter(|m| m.enabled)
                .count(),
            2
        );
        interaction.handle_edit_click(&mut s, &Action::EditAddHome(xz_core::HomeModuleKind::Notes));
        assert_eq!(
            s.config
                .personalization
                .home_layout
                .modules
                .iter()
                .filter(|m| m.enabled)
                .count(),
            3
        );

        // Adjust divider weights across active Home modules and verify conservation.
        let mut weights = collect_layer_weights(&s, EditLayer::Home);
        let total_before: f32 = weights.iter().sum();
        adjust_divider_weights(&mut weights, 0, 48., 480.);
        apply_layer_weights(&mut s, EditLayer::Home, &weights);
        let total_after: f32 = collect_layer_weights(&s, EditLayer::Home).iter().sum();
        assert!((total_before - total_after).abs() < 1e-5);
        assert!(collect_layer_weights(&s, EditLayer::Home)[0] > 1.0);

        // Set Tokyo timezone, step +30m, toggle seconds, and cleanly exit edit mode.
        interaction.handle_edit_click(&mut s, &Action::EditSetTimezone(Some(540), "东京"));
        assert_eq!(
            s.config.personalization.clock.timezone,
            ClockTimezone::UtcOffset {
                minutes: 540,
                label: "东京".into(),
            }
        );
        interaction.handle_edit_click(&mut s, &Action::EditStepTimezone(30));
        assert_eq!(
            s.config.personalization.clock.timezone,
            ClockTimezone::UtcOffset {
                minutes: 570,
                label: "UTC+9:30".into(),
            }
        );
        interaction.handle_edit_click(&mut s, &Action::EditToggleSeconds);
        assert!(!s.config.personalization.clock.show_seconds);
        interaction.handle_edit_click(&mut s, &Action::EditDone);
        assert!(!interaction.edit.active);
    }

    #[test]
    fn widgets_popover_suppresses_underlying_notification_tooltip() {
        let notif_rect = Rect::xywh(20.0, 60.0, 320.0, 56.0);
        let toggle_rect = Rect::xywh(140.0, 72.0, 160.0, 32.0);
        let hits = vec![
            Hit {
                rect: notif_rect,
                action: Action::OpenNotificationApp("微信".into()),
            },
            Hit {
                rect: toggle_rect,
                action: Action::ToggleWidget("builtin.weather".into()),
            },
        ];
        // When widgets popover is open, tooltip is strictly suppressed (no "点击打开对应软件").
        assert_eq!(resolve_hovered_tip(true, true, &hits, 180.0, 84.0), None);
        // When popover is closed, reverse z-order picks the topmost hit rather than bottom-most.
        assert_eq!(
            resolve_hovered_tip(true, false, &hits, 180.0, 84.0).map(|(t, _)| t),
            Some("点击显示或隐藏悬浮窗")
        );
        assert_eq!(
            resolve_hovered_tip(true, false, &hits, 40.0, 84.0).map(|(t, _)| t),
            Some("点击打开对应软件")
        );
    }

    #[test]
    fn peek_edit_remove_badge_closes_module_on_first_click_over_adjacent_divider() {
        let mut s = RuntimeSnapshot::with_config(AppConfig::default());
        s.config.personalization.island_style = IslandStyle::Capsule;
        s.state = NotchState::HoverPeek;
        let enabled_before = s
            .config
            .personalization
            .peek_bar
            .items
            .iter()
            .filter(|i| i.enabled)
            .count();
        assert!(enabled_before >= 2);
        let target_idx = s
            .config
            .personalization
            .peek_bar
            .items
            .iter()
            .enumerate()
            .find_map(|(i, it)| it.enabled.then_some(i))
            .unwrap();

        let mut interaction = Interaction::new();
        interaction.edit.active = true;
        interaction.edit.layer = Some(EditLayer::Peek);
        // Even if an adjacent EditDivider overlaps the left half of the remove badge,
        // the remove badge sits above it in `hits` and triggers immediately on first press.
        interaction.hits = vec![
            Hit {
                rect: Rect::xywh(100.0, 4.0, 96.0, 34.0),
                action: Action::Slot(Slot::Peek(target_idx)),
            },
            Hit {
                rect: Rect::xywh(92.0, 7.0, 14.0, 28.0),
                action: Action::EditDivider(EditLayer::Peek, 0),
            },
            Hit {
                rect: Rect::xywh(94.0, 0.0, 24.0, 24.0),
                action: Action::EditRemove(EditTarget::Peek(target_idx)),
            },
        ];
        let pos = panel_placement();
        let t0 = Instant::now();
        // Press directly on the overlapping left edge (x=98, y=10) -> removed in 1 click!
        interaction.event(Event::Down(98, 10, t0), pos, &mut s, &[]);
        assert!(
            !s.config.personalization.peek_bar.items[target_idx].enabled,
            "remove badge must disable target Peek module on the very first click"
        );
        assert!(
            interaction.edit.divider_drag.is_none(),
            "clicking remove badge must not initiate divider drag"
        );
    }

    #[test]
    fn peek_edit_remove_badge_respects_300ms_entry_guard() {
        let mut s = RuntimeSnapshot::with_config(AppConfig::default());
        s.config.personalization.island_style = IslandStyle::Capsule;
        s.state = NotchState::HoverPeek;
        let target_idx = s
            .config
            .personalization
            .peek_bar
            .items
            .iter()
            .enumerate()
            .find_map(|(i, it)| it.enabled.then_some(i))
            .unwrap();
        let mut interaction = Interaction::new();
        let t0 = Instant::now();
        interaction.edit.active = true;
        interaction.edit.layer = Some(EditLayer::Peek);
        interaction.edit.entered_at = Some(t0);
        interaction.hits = vec![Hit {
            rect: Rect::xywh(160.0, 0.0, 19.0, 19.0),
            action: Action::EditRemove(EditTarget::Peek(target_idx)),
        }];
        let pos = panel_placement();
        // 刚进入编辑态 120ms 内误点应被拦截
        interaction.event(
            Event::Down(168, 8, t0 + Duration::from_millis(120)),
            pos,
            &mut s,
            &[],
        );
        assert!(s.config.personalization.peek_bar.items[target_idx].enabled);
        // 超过 300ms 后单击立即可移除
        interaction.event(
            Event::Down(168, 8, t0 + Duration::from_millis(320)),
            pos,
            &mut s,
            &[],
        );
        assert!(!s.config.personalization.peek_bar.items[target_idx].enabled);
    }

    #[test]
    fn notifications_actions_and_deliberate_button_clicks_work_reliably() {
        let mut s = RuntimeSnapshot::with_config(AppConfig::default());
        s.state = NotchState::ExpandedPanel;
        s.active_tab = NotchTab::Notifications;
        s.notifications = vec![
            xz_core::NotificationEntry {
                id: "n1".into(),
                app_name: "QQ".into(),
                title: "登录验证码 482910".into(),
                body: "验证码 482910".into(),
                timestamp_ms: 1000,
                read: false,
            },
            xz_core::NotificationEntry {
                id: "n2".into(),
                app_name: "微信".into(),
                title: "新消息".into(),
                body: "你好".into(),
                timestamp_ms: 2000,
                read: false,
            },
        ];
        let pos = panel_placement();
        let mut interaction = Interaction::new();
        // Deliberate click held > 360ms on a non-slot button (MarkAllRead) must NOT be dropped.
        let t0 = Instant::now();
        interaction.hits = vec![
            Hit {
                rect: Rect::xywh(440., 123., 94., 24.),
                action: Action::MarkAllRead,
            },
            Hit {
                rect: Rect::xywh(540., 123., 78., 24.),
                action: Action::ClearNotifications,
            },
            Hit {
                rect: Rect::xywh(18., 52., 180., 66.),
                action: Action::FilterNotificationApp("QQ".into()),
            },
            Hit {
                rect: Rect::xywh(18., 153., 600., 22.),
                action: Action::MarkNotificationRead("n1".into()),
            },
        ];
        let _ = interaction.event(Event::Down(460, 130, t0), pos, &mut s, &[]);
        let _ = interaction.event(
            Event::Release(462, 132, t0 + Duration::from_millis(520)),
            pos,
            &mut s,
            &[],
        );
        assert!(s.notifications.iter().all(|n| n.read));

        // Reset unread and test single-row mark-read, app filter toggle, and clear-all.
        s.notifications[0].read = false;
        s.notifications[1].read = false;
        interaction.hits = vec![
            Hit {
                rect: Rect::xywh(18., 153., 600., 22.),
                action: Action::MarkNotificationRead("n1".into()),
            },
            Hit {
                rect: Rect::xywh(18., 52., 180., 66.),
                action: Action::FilterNotificationApp("QQ".into()),
            },
            Hit {
                rect: Rect::xywh(540., 123., 78., 24.),
                action: Action::ClearNotifications,
            },
        ];
        let _ = interaction.event(Event::Click(60, 160), pos, &mut s, &[]);
        assert!(s.notifications[0].read);
        assert!(!s.notifications[1].read);

        interaction.hits = vec![Hit {
            rect: Rect::xywh(18., 52., 180., 66.),
            action: Action::FilterNotificationApp("QQ".into()),
        }];
        let _ = interaction.event(Event::Click(40, 80), pos, &mut s, &[]);
        assert_eq!(interaction.notification_filter.as_deref(), Some("QQ"));

        interaction.hits = vec![Hit {
            rect: Rect::xywh(18., 52., 180., 66.),
            action: Action::FilterNotificationApp("QQ".into()),
        }];
        let _ = interaction.event(Event::Click(40, 80), pos, &mut s, &[]);
        assert_eq!(interaction.notification_filter, None);

        interaction.hits = vec![Hit {
            rect: Rect::xywh(540., 123., 78., 24.),
            action: Action::ClearNotifications,
        }];
        let _ = interaction.event(Event::Click(560, 130), pos, &mut s, &[]);
        assert!(s.notifications.is_empty());

        // HoverPeek OpenVerifyUrl must open the URL instead of expanding the island.
        s.state = NotchState::HoverPeek;
        interaction.hits = vec![Hit {
            rect: Rect::xywh(200., 10., 48., 20.),
            action: Action::OpenVerifyUrl("https://example.com/verify".into()),
        }];
        let effect = interaction.event(Event::Click(220, 18), pos, &mut s, &[]);
        assert!(matches!(effect, Effect::OpenUrl(ref u) if u == "https://example.com/verify"));
        assert_eq!(s.state, NotchState::HoverPeek);

        // Smooth elastic wheel scrolling on Notifications tab: populates continuous pixel target,
        // applies elastic rubber-band kick at top/bottom bounds, and never collapses the island.
        s.state = NotchState::ExpandedPanel;
        s.active_tab = NotchTab::Notifications;
        interaction.notification_filter = None;
        s.notifications = (0..10)
            .map(|i| xz_core::NotificationEntry {
                id: format!("n{i}"),
                app_name: "微信".into(),
                title: format!("消息 {i}"),
                body: format!("正文 {i}"),
                timestamp_ms: 1000 + i as u64,
                read: false,
            })
            .collect();
        let max_s = renderer::max_notifications_scroll(&s, None);
        assert!(max_s > 80.0);
        let _ = interaction.event(Event::Wheel(120, 280, 180), pos, &mut s, &[]);
        assert_eq!(interaction.notifications_scroll.target, 0.0);
        assert!(interaction.notifications_scroll.velocity < -50.0);
        assert_eq!(s.state, NotchState::ExpandedPanel);
        let _ = interaction.event(Event::Wheel(-120, 280, 180), pos, &mut s, &[]);
        assert!((interaction.notifications_scroll.target - 44.0).abs() < 1e-3);
        assert!(renderer::rubber_band_scroll(-50.0, max_s) < 0.0);
        assert!(renderer::rubber_band_scroll(-50.0, max_s) > -22.0);
        assert!(renderer::rubber_band_scroll(max_s + 50.0, max_s) > max_s);
        assert!(renderer::rubber_band_scroll(max_s + 50.0, max_s) < max_s + 22.0);
    }

    #[test]
    fn edit_overlay_spring_overshoots_on_open_and_settles_on_close() {
        let mut interaction = Interaction::new();
        interaction.edit_overlay.target = 100.;
        interaction.edit_overlay.velocity = 240.;
        let mut peak = 0.0_f32;
        for _ in 0..80 {
            interaction.edit_overlay.step_tuned(1. / 120., 380., 0.66);
            peak = peak.max(interaction.edit_overlay.value);
        }
        assert!(peak > 100.5, "expected tactile overshoot, got {peak}");
        interaction.edit_overlay.target = 0.;
        for _ in 0..160 {
            interaction.edit_overlay.step_tuned(1. / 120., 380., 0.66);
        }
        assert!(interaction.edit_overlay.value < 1.0);
    }

    #[test]
    fn sys_history_seeds_flat_and_shifts_on_sample_interval() {
        let mut ui = Interaction::new();
        let t0 = Instant::now();
        assert!(ui.record_sys_history(24.0, 18.0, t0));
        assert!(ui.sys_cpu_history.iter().all(|&v| (v - 24.0).abs() < 0.01));
        assert!(ui.sys_gpu_history.iter().all(|&v| (v - 18.0).abs() < 0.01));
        assert_eq!(ui.sys_history_tick, 1);

        // Throttled within 650ms window
        assert!(!ui.record_sys_history(80.0, 60.0, t0 + Duration::from_millis(200)));
        assert_eq!(ui.sys_history_tick, 1);

        // Advances and shifts left after 650ms
        assert!(ui.record_sys_history(42.5, 31.0, t0 + Duration::from_millis(700)));
        assert_eq!(ui.sys_history_tick, 2);
        assert!((ui.sys_cpu_history[30] - 24.0).abs() < 0.01);
        assert!((ui.sys_cpu_history[31] - 42.5).abs() < 0.01);
        assert!((ui.sys_gpu_history[31] - 31.0).abs() < 0.01);
    }

    #[test]
    fn clicking_browser_tab_under_micro_notch_never_lifts_passthrough() {
        // Clicking directly at top edge (y=12) while browser passthrough or fullscreen is active
        // must never be misclassified as an external file drag.
        assert!(!should_lift_passthrough_for_file_drag(
            true, false, false, false, true, false, false, 12.0, 960.0, 960.0, 110.0,
        ));
        assert!(!should_lift_passthrough_for_file_drag(
            true, false, false, false, true, false, true, 12.0, 960.0, 960.0, 110.0,
        ));
        assert!(!should_lift_passthrough_for_file_drag(
            true, false, false, false, false, true, true, 12.0, 960.0, 960.0, 110.0,
        ));
        // Even on non-browser windows, pressing directly in top band does not count as file drag.
        assert!(!should_lift_passthrough_for_file_drag(
            true, false, false, false, false, false, false, 12.0, 960.0, 960.0, 110.0,
        ));
        // Dragging from below top band (y > 56) into top edge on regular desktop lifts passthrough.
        assert!(should_lift_passthrough_for_file_drag(
            true, false, false, false, false, false, true, 18.0, 960.0, 960.0, 110.0,
        ));
    }

    #[test]
    fn shelf_drag_out_survives_sub_threshold_moves_and_fires_at_six_dp() {
        let mut s = RuntimeSnapshot::with_config(AppConfig::default());
        s.state = NotchState::ExpandedPanel;
        s.active_tab = NotchTab::Workbench;
        s.workbench_view = WorkbenchView::FileShelf;
        s.shelf.push(ShelfItem {
            path: "C:\\temp\\demo.txt".into(),
            name: "demo.txt".into(),
            is_dir: false,
            size_bytes: 128,
        });
        let pos = panel_placement();
        let mut interaction = Interaction::new();
        interaction.hits = vec![Hit {
            rect: Rect::xywh(20.0, 80.0, 220.0, 44.0),
            action: Action::ShelfOpen(0),
        }];
        let t0 = Instant::now();
        let _ = interaction.event(Event::Down(100, 100, t0), pos, &mut s, &[]);
        // Tiny 2px jitter must NOT discard SurfaceDrag::ShelfDragOut
        let eff1 = interaction.event(
            Event::Move(102, 101, t0 + Duration::from_millis(16)),
            pos,
            &mut s,
            &[],
        );
        assert!(matches!(eff1, Effect::None));
        assert!(matches!(
            interaction.surface_drag,
            Some(SurfaceDrag::ShelfDragOut { index: 0, .. })
        ));
        // Crossing >= 6dp threshold fires Effect::DragOutShelf
        let eff2 = interaction.event(
            Event::Move(112, 104, t0 + Duration::from_millis(32)),
            pos,
            &mut s,
            &[],
        );
        assert!(matches!(eff2, Effect::DragOutShelf(0, ref p) if p == "C:\\temp\\demo.txt"));
    }

    #[test]
    fn fullscreen_hidden_never_sleeps_indefinitely_and_manual_hide_still_sleeps() {
        // When hidden/paused because of a fullscreen window while the user kept the island enabled,
        // the wait cadence MUST remain bounded so exiting fullscreen always brings the island back.
        assert_eq!(hidden_or_paused_cadence(true, true), DISPLAY_CHECK);
        // When the user explicitly disabled the island from tray/settings, 0 FPS infinite sleep holds.
        assert_eq!(hidden_or_paused_cadence(false, false), Duration::MAX);
        assert_eq!(hidden_or_paused_cadence(false, true), Duration::MAX);
    }

    #[test]
    fn edit_remove_spawns_exit_animation_and_neighbor_reflow_spring() {
        let mut s = RuntimeSnapshot::with_config(AppConfig::default());
        s.config.personalization.enable_liquid_motion = true;
        let enabled_indices: Vec<usize> = s
            .config
            .personalization
            .peek_bar
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, it)| it.enabled.then_some(i))
            .collect();
        assert!(enabled_indices.len() >= 2);
        let removed_idx = enabled_indices[0];
        let neighbor_idx = enabled_indices[1];

        let mut interaction = Interaction::new();
        interaction.edit.active = true;
        interaction.edit.layer = Some(EditLayer::Peek);
        interaction.hits = enabled_indices
            .iter()
            .enumerate()
            .map(|(k, &idx)| Hit {
                rect: Rect::xywh(16.0 + k as f32 * 96.0, 4.0, 90.0, 34.0),
                action: Action::Slot(Slot::Peek(idx)),
            })
            .collect();

        interaction.handle_edit_click(&mut s, &Action::EditRemove(EditTarget::Peek(removed_idx)));
        assert!(!s.config.personalization.peek_bar.items[removed_idx].enabled);
        assert_eq!(interaction.removing_slots.len(), 1);
        assert_eq!(
            interaction.removing_slots[0].target,
            EditTarget::Peek(removed_idx)
        );
        assert!(
            interaction.slots[Slot::Peek(neighbor_idx).index()]
                .x
                .value
                .abs()
                > 0.5,
            "neighbor slot should receive horizontal reflow spring offset on sibling removal"
        );

        // 步进至收尾：退场动画自然归零并清空
        for _ in 0..90 {
            interaction.step_removing_slots(1.0 / 120.0, true);
        }
        assert!(interaction.removing_slots.is_empty());

        // 关闭流体动效时删除不产生动画
        s.config.personalization.enable_liquid_motion = false;
        let next_idx = enabled_indices[1];
        interaction.handle_edit_click(&mut s, &Action::EditRemove(EditTarget::Peek(next_idx)));
        assert!(interaction.removing_slots.is_empty());
    }
}
