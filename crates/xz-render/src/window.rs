use crate::{
    backdrop::{exclude_from_capture, BackdropWorker, LuminanceTracker, ScreenRect},
    dcomp::Graphics,
    geometry::{horizontal_edges, point_in_tilted_notch, Rect},
    renderer::{self, Action, Frame, Hit, Slot},
    NotchCallbacks, RenderWakeup, SharedPlugins,
};
use std::{
    cell::RefCell,
    sync::OnceLock,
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
        System::{
            Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED},
            LibraryLoader::GetModuleHandleW,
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
            Input::KeyboardAndMouse::{GetAsyncKeyState, GetCapture, ReleaseCapture, SetCapture},
            WindowsAndMessaging::*,
        },
    },
};
use xz_bridges::{
    clipboard::{start_clipboard_worker, write_clipboard_text},
    environment,
    notifications::probe_notifications,
    system::{apply_audio_command, start_system_worker},
    AudioCommand, MediaCommand, SharedRuntime,
};
use xz_core::{
    FrameBudget, FramePacer, MonitorStrategy, NotchAnimator, NotchGeometry, NotchState,
    RuntimeSnapshot, SpringChannel, ThemeMode,
};

#[cfg(not(test))]
const CLASS: PCWSTR = w!("XzIsland.Native.Notch");
#[cfg(test)]
const CLASS: PCWSTR = w!("XzIsland.Native.Notch.Test");
const DISPLAY_CHECK: Duration = Duration::from_millis(300);
const DORMANT_POLL: Duration = Duration::from_millis(60);
const OPEN_POLL: Duration = Duration::from_millis(16);
const GLOW_BREATH: Duration = Duration::from_millis(1200);

#[derive(Clone, Copy)]
enum Event {
    Wake(RenderWakeup),
    Display,
    Wheel(i16),
    Click(i32, i32),
    Move(i32, i32),
    Release(i32, i32),
    Cancel,
}

thread_local! {
    static EVENTS: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
    static HIT_SHAPE: RefCell<Option<(Placement, Shape)>> = const { RefCell::new(None) };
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
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_NCHITTEST => {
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
            queue(Event::Click(x, y));
            LRESULT(0)
        }
        WM_MOUSEMOVE if unsafe { GetCapture() } == hwnd => {
            let (x, y) = coords();
            queue(Event::Move(x, y));
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = coords();
            queue(Event::Release(x, y));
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
            queue(Event::Wheel((wp.0 >> 16) as i16));
            LRESULT(0)
        }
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

struct Shape {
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
struct Placement {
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
                mode.dmDisplayFrequency.clamp(30, 240)
            } else {
                environment::primary_monitor_refresh_hz()
            };
            let p = &s.config.personalization;
            let rect = info.monitorInfo.rcMonitor;
            let scale = dpi as f32 / 96.;
            let width = (((p.island_width + 2. * p.ear_radius + 32.) * scale).ceil() as i32)
                .clamp(1, (rect.right - rect.left).max(1));
            let height = (((p.expanded_height * 1.05 + 8.) * scale).ceil() as i32)
                .clamp(1, (rect.bottom - rect.top).max(1));
            Ok(Self {
                monitor,
                x: rect.left + (rect.right - rect.left - width) / 2,
                y: rect.top,
                width,
                height,
                dpi: dpi.max(1),
                refresh,
                max_notch_width: (width as f32 / scale - 2. * (p.ear_radius.max(8.) + 5.)).max(1.),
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

    fn shape(self, animator: &NotchAnimator, motion: bool) -> Shape {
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
        geom.height = geom.height.clamp(1., self.height as f32 / self.scale());
        let bounds = Rect::xywh((host_w - geom.width) / 2., 0., geom.width, geom.height);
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

    fn passthrough(&self, enable: bool) {
        unsafe {
            let style = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            let flag = WS_EX_TRANSPARENT.0 as isize;
            let updated = if enable { style | flag } else { style & !flag };
            if style != updated {
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, updated);
            }
        }
    }

    fn show(&self, visible: bool) {
        let _ = unsafe { ShowWindow(self.hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE }) };
    }

    fn region(&self, position: Placement, shape: &Shape) {
        // Give the antialiased rim one pixel of native region padding.
        let scale = position.scale();
        let height = ((shape.bounds.bottom * scale).ceil() as i32 + 1).min(position.height);
        let edges = |row: i32| {
            let (left, right) = horizontal_edges(
                shape.bounds,
                &shape.geom,
                (row as f32 / scale).min(shape.bounds.bottom),
                shape.tilt,
            );
            (
                (left * scale).floor() as i32 - 1,
                (right * scale).ceil() as i32 + 1,
            )
        };
        let mut polygon = Vec::with_capacity(height as usize * 4);
        for (rows, left_side) in [(0..height, true), (0..height, false)] {
            let mut previous = None;
            for i in rows {
                let row = if left_side { i } else { height - 1 - i };
                let (left, right) = edges(row);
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
                    y: if left_side { height } else { 0 },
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

struct ThreadContext {
    dpi: DPI_AWARENESS_CONTEXT,
    uninitialize: bool,
}

impl ThreadContext {
    fn enter() -> Result<Self> {
        unsafe {
            let com = CoInitializeEx(None, COINIT_MULTITHREADED);
            if com != RPC_E_CHANGED_MODE {
                com.ok()?;
            }
            Ok(Self {
                dpi: SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2),
                uninitialize: com.is_ok(),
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
                CoUninitialize();
            }
        }
    }
}

struct Timer(Option<HANDLE>);

impl Timer {
    fn new() -> Self {
        let create = |flags| unsafe {
            CreateWaitableTimerExW(None, PCWSTR::null(), flags, TIMER_ALL_ACCESS.0)
        };
        Self(
            create(CREATE_WAITABLE_TIMER_HIGH_RESOLUTION)
                .or_else(|_| create(0))
                .ok(),
        )
    }

    fn wait(&self, delay: Duration, precise: bool) -> Result<()> {
        let ticks = -((delay.as_nanos() / 100).clamp(1, i64::MAX as u128) as i64);
        let signal = self.0.filter(|handle| {
            precise && unsafe { SetWaitableTimer(*handle, &ticks, 0, None, None, false) }.is_ok()
        });
        let ms = delay
            .as_micros()
            .div_ceil(1000)
            .clamp(1, u128::from(u32::MAX - 1)) as u32;
        let result = unsafe {
            MsgWaitForMultipleObjectsEx(
                signal.as_slice().into(),
                if signal.is_some() { u32::MAX } else { ms },
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            )
        };
        if result == WAIT_FAILED {
            Err(Error::from_win32())
        } else {
            Ok(())
        }
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        if let Some(timer) = self.0 {
            let _ = unsafe { CloseHandle(timer) };
        }
    }
}

struct Interaction {
    hover: Option<Instant>,
    leave: Option<Instant>,
    left_down: bool,
    page: usize,
    wheel: i32,
    hits: Vec<Hit>,
    edit_layout: bool,
    drag: Option<Slot>,
    drop_target: Option<Slot>,
    pressed: Option<usize>,
    press: [SpringChannel; 7],
}

fn drop_slot(hits: &[Hit], source: Slot, x: f32, y: f32) -> Option<Slot> {
    hits.iter().find_map(|hit| {
        let Action::Slot(target) = hit.action else {
            return None;
        };
        if target == source || !hit.rect.contains(x, y) {
            return None;
        }
        let eligible = match (source, target) {
            (Slot::Tile(_), Slot::Tile(_)) => true,
            (Slot::Column(a), Slot::Column(b)) => {
                let r = hit.rect;
                let depth = if a < b { x - r.left } else { r.right - x };
                depth > 0.35 * (r.right - r.left)
            }
            _ => false,
        };
        eligible.then_some(target)
    })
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
    fn update(&mut self, s: &RuntimeSnapshot, inside: bool, now: Instant) -> NotchState {
        let p = &s.config.personalization;
        let left_down = unsafe { GetAsyncKeyState(1) } < 0;
        let outside_click = !inside && left_down && !self.left_down;
        self.left_down = left_down;
        if self.edit_layout {
            self.leave = None;
            return NotchState::ExpandedPanel;
        }
        if s.state == NotchState::Dormant {
            self.leave = None;
            if inside && s.toggles.hover_expand && !s.toggles.focus_mode {
                let since = self.hover.get_or_insert(now);
                if now.duration_since(*since) >= Duration::from_millis(u64::from(p.hover_delay_ms))
                {
                    return NotchState::HoverPeek;
                }
            } else {
                self.hover = None;
            }
        } else if !s.toggles.pinned && !inside {
            let since = self.leave.get_or_insert(now);
            if outside_click
                || now.duration_since(*since)
                    >= Duration::from_millis(u64::from(p.collapse_delay_ms))
            {
                self.hover = None;
                return NotchState::Dormant;
            }
        } else {
            self.leave = None;
        }
        s.state
    }

    fn event(
        &mut self,
        event: Event,
        pos: Placement,
        s: &mut RuntimeSnapshot,
        cards: &[xz_core::PluginCardSnapshot],
    ) -> Effect {
        match event {
            Event::Cancel => {
                self.drag = None;
                self.drop_target = None;
                self.pressed = None;
            }
            Event::Move(x, y) | Event::Release(x, y) => {
                self.drop_target = self.drag.and_then(|source| {
                    drop_slot(
                        &self.hits,
                        source,
                        x as f32 / pos.scale(),
                        y as f32 / pos.scale(),
                    )
                });
                if matches!(event, Event::Release(..)) {
                    self.pressed = None;
                    if let (Some(source), Some(target)) =
                        (self.drag.take(), self.drop_target.take())
                    {
                        let mut config = s.config.clone();
                        let layout = &mut config.personalization.home_layout;
                        match (source, target) {
                            (Slot::Column(a), Slot::Column(b)) => layout.columns.swap(a, b),
                            (Slot::Tile(a), Slot::Tile(b)) => layout.quick_tiles.swap(a, b),
                            _ => return Effect::None,
                        }
                        match xz_core::save_config(&config) {
                            Ok(()) => {
                                s.config = config;
                                environment::broadcast_reload_config();
                            }
                            Err(error) => eprintln!("XzIsland layout save failed: {error}"),
                        }
                    }
                }
            }
            Event::Wheel(delta) => {
                self.wheel += i32::from(delta);
                let steps = self.wheel / 120;
                self.wheel %= 120;
                if s.state == NotchState::HoverPeek && s.config.personalization.enable_wheel_cycle {
                    for _ in 0..steps.unsigned_abs() {
                        s.hover_view = if steps > 0 {
                            s.hover_view.prev()
                        } else {
                            s.hover_view.next()
                        };
                    }
                } else if s.state == NotchState::ExpandedPanel {
                    self.page = self
                        .page
                        .saturating_add_signed(-steps as isize)
                        .min(renderer::pages(s, cards) - 1);
                }
            }
            Event::Click(..) if s.state != NotchState::ExpandedPanel => {
                s.state = NotchState::ExpandedPanel;
                self.page = 0;
                self.hits.clear();
            }
            Event::Click(x, y) => {
                let (x, y) = (x as f32 / pos.scale(), y as f32 / pos.scale());
                if let Some(hit) = self.hits.iter().find(|hit| hit.rect.contains(x, y)) {
                    self.pressed = control_index(
                        &hit.action,
                        &s.config.personalization.home_layout.quick_tiles,
                    );
                    if let Some(i) = self.pressed {
                        self.press[i].velocity = if i < 3 { -430. } else { -320. };
                    }
                    match &hit.action {
                        Action::Tab(tab) => {
                            self.edit_layout &= *tab == xz_core::NotchTab::Home;
                            s.active_tab = *tab;
                            self.page = 0;
                            self.hits.clear();
                        }
                        Action::Page(delta) => {
                            self.page = self
                                .page
                                .saturating_add_signed(*delta)
                                .min(renderer::pages(s, cards) - 1);
                            self.hits.clear();
                        }
                        Action::Layout => {
                            self.edit_layout = !self.edit_layout;
                            s.active_tab = xz_core::NotchTab::Home;
                            self.page = 0;
                            self.hits.clear();
                        }
                        Action::Collapse => {
                            self.edit_layout = false;
                            self.hover = None;
                            s.state = NotchState::Dormant;
                            self.hits.clear();
                        }
                        Action::Slot(slot) if self.edit_layout => self.drag = Some(*slot),
                        Action::Slot(_) => {}
                        Action::Pin => s.toggles.pinned = !s.toggles.pinned,
                        Action::Settings => return Effect::Settings,
                        Action::Media(cmd) => return Effect::Media(*cmd),
                        Action::Seek => {
                            let fraction = (x - hit.rect.left) / (hit.rect.right - hit.rect.left);
                            return Effect::Media(MediaCommand::Seek(
                                f64::from(fraction) * s.media.duration_sec,
                            ));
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
                    }
                }
            }
            _ => {}
        }
        Effect::None
    }
}

enum Effect {
    None,
    Settings,
    Media(MediaCommand),
    Mute,
    Copy(String),
}

impl Effect {
    fn run(self, runtime: &SharedRuntime, callbacks: &NotchCallbacks) {
        match self {
            Self::None => {}
            Self::Settings => (callbacks.on_open_settings)(),
            Self::Media(cmd) => (callbacks.on_media_cmd)(cmd),
            Self::Mute => apply_audio_command(runtime, AudioCommand::ToggleMute),
            Self::Copy(text) => {
                if let Err(error) = write_clipboard_text(&text) {
                    eprintln!("XzIsland could not copy clipboard history: {error}");
                }
            }
        }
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
            DispatchMessageW(&message);
        }
    }
    Some(EVENTS.with_borrow_mut(std::mem::take))
}

fn snapshot_for_render(s: &RuntimeSnapshot, content: NotchState) -> RuntimeSnapshot {
    use xz_core::{HoverCycleView, NotchTab};
    let clipboard_count = match (content, s.active_tab, s.hover_view) {
        (NotchState::ExpandedPanel, NotchTab::Clipboard, _) => s.clipboard.len(),
        (NotchState::HoverPeek, _, HoverCycleView::Clipboard) => 1,
        _ => 0,
    };
    let notifications = match (content, s.active_tab) {
        (NotchState::ExpandedPanel, NotchTab::Notifications) => s.notifications.clone(),
        (NotchState::ExpandedPanel, _) => Vec::new(),
        _ => {
            // Peek displays the latest title and a single unread indicator.
            let mut visible = Vec::new();
            if let Some(first) = s.notifications.first() {
                visible.push(xz_core::NotificationEntry {
                    title: first.title.clone(),
                    read: s.notifications.iter().all(|n| n.read),
                    id: String::new(),
                    app_name: String::new(),
                    body: String::new(),
                    timestamp_ms: first.timestamp_ms,
                });
            }
            visible
        }
    };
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
            album: String::new(),
            source_app: String::new(),
            duration_sec: s.media.duration_sec,
            position_sec: s.media.position_sec,
            thumbnail_bytes: Vec::new(),
        },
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
        perf: s.perf.clone(),
    }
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
    let _thread = ThreadContext::enter()?;
    let mut placement = Placement::select(&*runtime_lock(&runtime)?, cursor(), None, true)?;
    let host = Host::create(placement)?;
    let create =
        |pos: Placement| Graphics::new(host.hwnd, pos.width as u32, pos.height as u32, pos.dpi);
    let mut graphics = Some(create(placement)?);
    let can_capture = exclude_from_capture(host.hwnd);
    let backdrop = BackdropWorker::new();
    let mut luminance = LuminanceTracker::default();
    let mut last_sample = None;
    let mut last_region = None;
    let timer = Timer::new();
    start_system_worker(runtime.clone());
    start_clipboard_worker(runtime.clone());
    probe_notifications(runtime.clone());

    let mut animator = NotchAnimator::new(&runtime_lock(&runtime)?.config.personalization);
    let mut interaction = Interaction {
        hover: None,
        leave: None,
        left_down: false,
        page: 0,
        wheel: 0,
        hits: Vec::new(),
        edit_layout: false,
        drag: None,
        drop_target: None,
        pressed: None,
        press: std::array::from_fn(|_| SpringChannel::new(100.)),
    };
    let start = Instant::now();
    let (mut last_step, mut last_draw, mut next_display) = (start, None::<Instant>, start);
    let (mut frame_state, mut content_state) = (NotchState::Dormant, NotchState::Dormant);
    let mut hardware_hidden = true;
    let mut last_activity = (false, false);
    let mut glow_since = None;
    let mut waveform: [SpringChannel; 6] = std::array::from_fn(|_| SpringChannel::new(0.));
    let mut trim_pending = false;
    let mut tab_slide = SpringChannel::new(0.);
    let mut telemetry: [SpringChannel; 2] = std::array::from_fn(|_| SpringChannel::new(0.));
    let mut dirty = true;
    let mut next_frame = start;

    while let Some(events) = pump() {
        let now = Instant::now();
        let mouse = cursor();
        let mut inspect_display = now >= next_display;
        let mut force_geometry = false;
        for event in events {
            match event {
                Event::Wheel(_) if frame_state == NotchState::Dormant => continue,
                Event::Move(..) if interaction.drag.is_none() => continue,
                Event::Release(..) | Event::Cancel
                    if interaction.drag.is_none() && interaction.pressed.is_none() =>
                {
                    continue
                }
                Event::Wake(RenderWakeup::Shutdown) => return Ok(()),
                Event::Wake(RenderWakeup::ReloadConfig | RenderWakeup::ReloadPlugins) => {
                    if matches!(event, Event::Wake(RenderWakeup::ReloadConfig)) {
                        interaction.drag = None;
                        interaction.drop_target = None;
                        runtime_lock(&runtime)?.config = xz_core::load_config();
                        inspect_display = true;
                        force_geometry = true;
                    }
                    let config = runtime_lock(&runtime)?.config.plugins.clone();
                    let fresh = xz_plugins::load_external_plugins(&config);
                    if let Ok(mut cards) = plugins.lock() {
                        *cards = fresh;
                    }
                    (callbacks.on_reload_plugins)();
                }
                Event::Wake(RenderWakeup::ToggleVisibility) => {
                    let mut s = runtime_lock(&runtime)?;
                    s.config.general.island_visible = !s.config.general.island_visible;
                }
                Event::Display => {
                    inspect_display = true;
                    force_geometry = true;
                }
                _ => {
                    let effect = {
                        let mut s = runtime_lock(&runtime)?;
                        let cards = plugins
                            .lock()
                            .map_err(|_| Error::new(E_FAIL, "XzIsland plugin lock was poisoned"))?;
                        let previous = (s.active_tab, s.hover_view, interaction.page);
                        let effect = interaction.event(event, placement, &mut s, &cards);
                        if s.config.personalization.enable_liquid_motion {
                            if matches!(event, Event::Click(..)) {
                                animator.trigger_press_recoil();
                            }
                            if previous != (s.active_tab, s.hover_view, interaction.page) {
                                animator.trigger_pulse();
                            }
                        }
                        effect
                    };
                    effect.run(&runtime, &callbacks);
                }
            }
            dirty = true;
        }

        if inspect_display {
            next_display = now + DISPLAY_CHECK;
            let fullscreen = environment::is_fullscreen_active();
            let next = {
                let mut s = runtime_lock(&runtime)?;
                s.fullscreen_active = fullscreen;
                Placement::select(&s, mouse, Some(placement), force_geometry)?
            };
            if next != placement {
                let recreate = (next.width, next.height, next.dpi)
                    != (placement.width, placement.height, placement.dpi);
                host.move_to(next)?;
                placement = next;
                if recreate {
                    drop(graphics.take());
                    graphics = Some(create(placement)?);
                }
                dirty = true;
            }
        }

        let (x, y) = placement.local(mouse);
        let inside = HIT_SHAPE.with_borrow(|hit| {
            hit.as_ref()
                .is_some_and(|(pos, shape)| *pos == placement && shape.contains(x, y))
        });
        let (state, mut budget, hidden, paused, passthrough, theme, downscale, motion, near_strip) = {
            let mut s = runtime_lock(&runtime)?;
            s.monitor_refresh_hz = placement.refresh;
            let hidden = !s.config.general.island_visible
                || s.config.display.hide_in_fullscreen && s.fullscreen_active;
            let paused = s.config.performance.fullscreen_pause && s.fullscreen_active;
            let active = (
                s.media.is_playing,
                s.notifications.iter().any(|item| !item.read),
            );
            let activity_changed = active != last_activity;
            if activity_changed {
                last_activity = active;
                dirty = true;
            }
            s.state = if hidden {
                s.toggles.pinned = false;
                interaction.hover = None;
                interaction.edit_layout = false;
                interaction.drag = None;
                interaction.drop_target = None;
                interaction.pressed = None;
                NotchState::Dormant
            } else if paused {
                s.state
            } else {
                interaction.update(&s, inside, now)
            };
            let p = &s.config.personalization;
            animator.set_target(s.state, p);
            let center = placement.width as f32 / placement.scale() * 0.5;
            let half_width = animator.current().width.min(placement.max_notch_width) * 0.5;
            let distance_x = ((x - center).abs() - half_width).max(0.);
            let proximity = (1. - y / 18.).clamp(0., 1.) * (1. - distance_x / 16.).clamp(0., 1.);
            let near_strip =
                !hidden && !paused && s.state == NotchState::Dormant && y >= 0. && proximity > 0.;
            if p.enable_liquid_motion && near_strip {
                animator.set_cursor_pull(4. * proximity, ((x - center) / half_width) * proximity);
            } else {
                animator.set_cursor_pull(0., 0.);
            }
            if p.enable_liquid_motion
                && !hidden
                && !paused
                && s.state == NotchState::Dormant
                && (active.0 || active.1)
            {
                if activity_changed || frame_state != s.state {
                    glow_since = Some(now);
                }
            } else {
                glow_since = None;
            }
            let budget = FramePacer::compute_budget(
                &s.config.performance,
                s.state,
                animator.is_animating()
                    || (s.state == NotchState::ExpandedPanel
                        && interaction
                            .press
                            .iter()
                            .chain(&telemetry)
                            .chain(std::iter::once(&tab_slide))
                            .any(SpringChannel::is_moving)),
                active.0,
                placement.refresh,
                s.fullscreen_active,
                s.on_battery,
            );
            let passthrough = hidden
                || paused
                || !inside
                    && s.config.display.click_through_when_dormant
                    && s.toggles.click_through;
            (
                s.state,
                budget,
                hidden,
                paused,
                passthrough,
                p.theme_mode,
                p.blur_downscale,
                p.enable_liquid_motion,
                near_strip,
            )
        };

        let blur_region = (can_capture
            && theme != ThemeMode::PureBlack
            && !hidden
            && !paused
            && (state != NotchState::Dormant || animator.is_animating()))
        .then(|| placement.screen_rect());
        backdrop.configure(blur_region, downscale, animator.is_animating());
        if blur_region != last_region {
            luminance.suspend();
            last_sample = None;
            last_region = blur_region;
            // The settled Dormant frame already omitted the capture before entering sleep.
            dirty |= blur_region.is_some() || content_state != NotchState::Dormant;
        }
        if theme != ThemeMode::Auto {
            luminance.suspend();
            last_sample = None;
        } else if let Some(sample) = backdrop.frame.lock().unwrap().as_ref() {
            if last_sample != Some(sample.seq) {
                let previous = luminance.theme();
                luminance.update(sample.luminance, now);
                dirty |= previous != luminance.theme();
                last_sample = Some(sample.seq);
            }
        } else if last_sample.take().is_some() {
            luminance.suspend();
        }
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
        host.passthrough(passthrough);
        if hidden && !hardware_hidden {
            host.show(false);
            hardware_hidden = true;
            dirty = true;
        }
        let interval = match budget {
            FrameBudget::SleepUntilEvent => None,
            FrameBudget::Interval(interval) => Some(interval),
        };
        let sleeping = hidden || paused || interval.is_none();
        if state != NotchState::Dormant || animator.is_animating() {
            trim_pending = true;
        } else if sleeping && trim_pending {
            backdrop.configure(None, downscale, false);
            if let Some(g) = graphics.as_mut() {
                g.release_backdrop();
            }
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

        let render = !hidden && !paused && (dirty || interval.is_some() && now >= next_frame);
        if render {
            let dt = now.duration_since(last_step).as_secs_f32();
            animator.step(dt);
            let shape = placement.shape(&animator, motion);
            if content_state != NotchState::Dormant {
                let phase = (now - start).as_secs_f32();
                for (i, bar) in waveform.iter_mut().enumerate() {
                    bar.target = if last_activity.0 {
                        let i = i as f32;
                        0.52 + 0.34 * (phase * (5. + i * 0.38) + i * 1.28).sin()
                    } else {
                        0.
                    };
                    bar.step_tuned(dt, 380., 0.80);
                }
            }
            if !animator.is_animating() && state == NotchState::Dormant {
                content_state = state;
            }
            let hovered = interaction
                .hits
                .iter()
                .find(|h| h.rect.contains(x, y))
                .map(|h| &h.action);
            if content_state == NotchState::ExpandedPanel {
                let s = runtime_lock(&runtime)?;
                tab_slide.target = s.active_tab as u8 as f32 * 100.;
                telemetry[0].target = s.system.cpu_percent;
                telemetry[1].target = f32::from(s.system.volume_percent);
                let hover_control = hovered.and_then(|h| {
                    control_index(h, &s.config.personalization.home_layout.quick_tiles)
                });
                for (i, channel) in interaction.press.iter_mut().enumerate() {
                    channel.target = if interaction.pressed == Some(i) {
                        if i < 3 {
                            92.
                        } else {
                            94.
                        }
                    } else if hover_control == Some(i) {
                        102.
                    } else {
                        100.
                    };
                }
                for ch in std::iter::once(&mut tab_slide)
                    .chain(telemetry.iter_mut())
                    .chain(interaction.press.iter_mut())
                {
                    if motion {
                        ch.step_tuned(dt, 500., 0.83);
                    } else {
                        ch.value = ch.target;
                        ch.velocity = 0.;
                    }
                }
            }
            let frame = Frame {
                edit_layout: interaction.edit_layout,
                drop_target: interaction.drop_target,
                handle_hover: matches!(hovered, Some(Action::Collapse)),
                tab_slide: tab_slide.value / 100.,
                telemetry: std::array::from_fn(|i| (telemetry[i].value / 100.).clamp(0., 1.)),
                press: std::array::from_fn(|i| interaction.press[i].value / 100.),
                state: content_state,
                bounds: shape.bounds,
                opacity: animator.content_opacity.value,
                dpi_scale: placement.scale(),
                theme,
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
                glow,
                waveform: std::array::from_fn(|i| waveform[i].value),
                backdrop: None,
                page: interaction.page,
            };

            let draw = |g: &mut Graphics| {
                let (snapshot, artwork) = {
                    let s = runtime_lock(&runtime)?;
                    let show_art = (frame.state == NotchState::HoverPeek
                        && s.hover_view == xz_core::HoverCycleView::Media)
                        || (frame.state == NotchState::ExpandedPanel
                            && s.active_tab == xz_core::NotchTab::Home);
                    let artwork = (show_art && g.artwork_changed(&s.media.thumbnail_bytes))
                        .then(|| s.media.thumbnail_bytes.clone());
                    (snapshot_for_render(&s, frame.state), artwork)
                };
                if let Some(artwork) = artwork {
                    g.update_artwork(&artwork);
                }
                let sample = {
                    let capture = backdrop.frame.lock().unwrap();
                    if let Some(sample) = capture.as_ref().filter(|f| {
                        frame.state != NotchState::Dormant && Some(f.region()) == blur_region
                    }) {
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
                    }
                };
                let cards = plugins
                    .lock()
                    .map_err(|_| Error::new(E_FAIL, "XzIsland plugin lock was poisoned"))?;
                renderer::draw(
                    g,
                    &snapshot,
                    &cards,
                    &shape.geom,
                    Frame {
                        backdrop: sample,
                        page: frame.page.min(renderer::pages(&snapshot, &cards) - 1),
                        ..frame
                    },
                )
            };
            let frame_start = Instant::now();
            let g = graphics
                .as_mut()
                .ok_or_else(|| Error::new(E_FAIL, "XzIsland graphics unavailable"))?;
            interaction.hits = match draw(g) {
                Ok(hits) => {
                    #[cfg(test)]
                    PRESENT_COUNT.store(g.present_count(), std::sync::atomic::Ordering::Relaxed);
                    hits
                }
                Err(error) if should_recreate(error.code()) => {
                    drop(graphics.take());
                    let mut fresh = create(placement)?;
                    let hits = draw(&mut fresh)?;
                    graphics = Some(fresh);
                    hits
                }
                Err(error) => return Err(error),
            };
            let next_shape = shape;
            let changed_shape = HIT_SHAPE.with_borrow(|shape| {
                shape.as_ref().is_none_or(|(pos, old)| {
                    *pos != placement
                        || old.geom.width != next_shape.geom.width
                        || old.geom.height != next_shape.geom.height
                        || old.geom.ear_radius != next_shape.geom.ear_radius
                        || old.geom.bottom_radius != next_shape.geom.bottom_radius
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
            last_step = now;
            if !sleeping {
                let mut s = runtime_lock(&runtime)?;
                s.perf.sleeping = false;
                s.perf.current_fps = last_draw.map_or(0., |last| {
                    1. / now.duration_since(last).as_secs_f32().max(0.001)
                });
                s.perf.frame_time_ms = frame_start.elapsed().as_secs_f32() * 1000.;
                last_draw = Some(now);
            }
            dirty = false;
            next_frame = now + interval.unwrap_or(DORMANT_POLL);
        }

        let cadence = if !near_strip && (state == NotchState::Dormant || hidden || paused) {
            DORMANT_POLL
        } else {
            OPEN_POLL
        };
        let elapsed = Instant::now();
        let remaining = if sleeping {
            cadence
        } else {
            next_frame.saturating_duration_since(elapsed).min(cadence)
        };
        timer.wait(
            remaining,
            !sleeping && next_frame.saturating_duration_since(elapsed) <= cadence,
        )?;
    }
    Ok(())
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

    #[test]
    fn drop_requires_directional_card_depth_and_matching_slot_kind() {
        let hits = [
            Hit {
                action: Action::Slot(Slot::Tile(1)),
                rect: Rect::xywh(125., 30., 40., 40.),
            },
            Hit {
                action: Action::Slot(Slot::Column(1)),
                rect: Rect::xywh(100., 20., 100., 100.),
            },
        ];
        assert_eq!(drop_slot(&hits, Slot::Column(0), 135., 40.), None);
        assert_eq!(
            drop_slot(&hits, Slot::Column(0), 136., 40.),
            Some(Slot::Column(1))
        );
        assert_eq!(drop_slot(&hits, Slot::Column(2), 165., 40.), None);
        assert_eq!(
            drop_slot(&hits, Slot::Column(2), 164., 40.),
            Some(Slot::Column(1))
        );
        assert_eq!(
            drop_slot(&hits, Slot::Tile(0), 135., 40.),
            Some(Slot::Tile(1))
        );
        assert_eq!(drop_slot(&hits, Slot::Tile(0), 180., 40.), None);
    }

    #[test]
    #[ignore = "opens a topmost window and requires an interactive Windows desktop"]
    fn composition_window_presents_handles_clicks_and_returns_to_idle() {
        let mut config = xz_core::AppConfig::default();
        config.display.hide_in_fullscreen = false;
        config.performance.fullscreen_pause = false;
        let snapshot = RuntimeSnapshot::with_config(config);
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
                runtime_lock(&runtime)
                    .is_ok_and(|s| s.perf.sleeping && s.perf.process_memory_mb > 0.)
            })?;
            let presents = PRESENT_COUNT.load(Ordering::Relaxed);
            let start = Instant::now();
            let before = process_cpu_time()?;
            thread::sleep(Duration::from_secs(2));
            let cpu = (process_cpu_time()? - before).as_secs_f64();
            let processors = thread::available_parallelism().map_or(1, |n| n.get()) as f64;
            eprintln!(
                "Dormant: {:.3}% of one logical CPU, {:.3}% across {processors:.0} logical CPUs",
                100. * cpu / start.elapsed().as_secs_f64(),
                100. * cpu / start.elapsed().as_secs_f64() / processors
            );
            let after = PRESENT_COUNT.load(Ordering::Relaxed);
            if presents == 0 || presents != after {
                return Err(Error::new(
                    E_FAIL,
                    format!("Dormant swap chain present count changed: {presents} -> {after}"),
                ));
            }
            let mut bounds = windows::Win32::Foundation::RECT::default();
            unsafe { GetClientRect(hwnd, &mut bounds)? };
            let width = bounds.right;
            let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) };
            let scale = dpi as f32 / 96.;
            let post_click = |x: i32, y: i32| unsafe {
                PostMessageW(
                    hwnd,
                    WM_LBUTTONDOWN,
                    WPARAM(0),
                    LPARAM(((y << 16) | x) as isize),
                )
            };
            runtime_lock(&runtime)?.toggles.pinned = true;
            post_click(width / 2, 2)?;
            await_state("expanded panel", &|| {
                runtime_lock(&runtime)
                    .is_ok_and(|s| s.state == NotchState::ExpandedPanel && s.perf.current_fps > 0.)
            })?;
            thread::sleep(Duration::from_millis(500));
            post_click(width / 2 + (234. * scale) as i32, (22. * scale) as i32)?;
            await_state("settings callback", &|| settings.load(Ordering::Acquire))?;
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
        let mut graphics = Graphics::new(host.hwnd, pos.width as u32, pos.height as u32, pos.dpi)?;
        let shape = pos.shape(&NotchAnimator::new(&snapshot.config.personalization), false);
        let (fill, rim) = graphics.shell_paths(shape.bounds, &shape.geom, 0.)?;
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
        };
        for channel in [60, 120] {
            sample.bgra[2] = channel;
            sample.seq += 1;
            graphics.update_backdrop(&sample)?;
            graphics.glass_layered(
                &fill,
                &rim,
                &style,
                shape.bounds.bottom,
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
}
