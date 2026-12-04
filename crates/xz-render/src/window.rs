use crate::{
    dcomp::Graphics,
    geometry::{point_in_notch, Rect},
    renderer::{self, Action, Frame, Hit},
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
            Input::KeyboardAndMouse::GetAsyncKeyState,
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
    PersonalizationConfig, RuntimeSnapshot,
};

const CLASS: PCWSTR = w!("XzIsland.Native.Notch");
const DISPLAY_CHECK: Duration = Duration::from_millis(300);
const DORMANT_POLL: Duration = Duration::from_millis(60);
const OPEN_POLL: Duration = Duration::from_millis(16);

#[derive(Clone, Copy)]
enum Event {
    Wake(RenderWakeup),
    Display,
    Wheel(i16),
    Click(i32, i32),
}

thread_local! {
    static EVENTS: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
    static HIT_SHAPE: RefCell<Option<(Placement, Rect, NotchGeometry)>> = const { RefCell::new(None) };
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
                shape.as_ref().is_some_and(|(placement, rect, geom)| {
                    let (x, y) = placement.local(POINT { x, y });
                    point_in_notch(x, y, *rect, geom)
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
            queue(Event::Click(x, y));
            LRESULT(0)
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

#[derive(Clone, Copy, PartialEq)]
struct Placement {
    monitor: HMONITOR,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    dpi: u32,
    refresh: u32,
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
            let width = (((p.expanded_width + 2. * p.ear_radius + 16.) * scale).ceil() as i32)
                .clamp(1, (rect.right - rect.left).max(1));
            let height = (((p.expanded_height + 8.) * scale).ceil() as i32)
                .clamp(1, (rect.bottom - rect.top).max(1));
            Ok(Self {
                monitor,
                x: rect.left + (rect.right - rect.left - width) / 2,
                y: rect.top,
                width,
                height,
                dpi: dpi.max(1),
                refresh,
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

    fn shape(self, mut geometry: NotchGeometry) -> (Rect, NotchGeometry) {
        let max_width = (self.width as f32 / self.scale() - 2. * geometry.ear_radius).max(1.);
        let max_height = self.height as f32 / self.scale();
        geometry.width = geometry.width.min(max_width);
        geometry.height = geometry.height.min(max_height);
        let x = (self.width as f32 / self.scale() - geometry.width) / 2.;
        (Rect::xywh(x, 0., geometry.width, geometry.height), geometry)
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

    fn region(&self, position: Placement, rect: Rect, geom: &NotchGeometry) {
        // A native region preserves cross-process hit testing before the cursor poll.
        let scale = position.scale();
        let height = ((rect.bottom * scale).floor() as i32 + 1).min(position.height);
        let mut left_outline = Vec::with_capacity(height as usize * 2);
        for row in 0..height {
            let left =
                (crate::geometry::left_edge(rect, geom, row as f32 / scale) * scale).ceil() as i32;
            if left_outline
                .last()
                .is_none_or(|point: &POINT| point.x != left)
            {
                if let Some(point) = left_outline.last() {
                    left_outline.push(POINT { x: point.x, y: row });
                }
                left_outline.push(POINT { x: left, y: row });
            }
        }
        if let Some(point) = left_outline.last() {
            left_outline.push(POINT {
                x: point.x,
                y: height,
            });
        }
        let count = left_outline.len();
        for i in (0..count).rev() {
            let point = left_outline[i];
            left_outline.push(POINT {
                x: position.width - point.x + 1,
                y: point.y,
            });
        }
        unsafe {
            let region = CreatePolygonRgn(&left_outline, WINDING);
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
}

impl Interaction {
    fn update(&mut self, s: &RuntimeSnapshot, inside: bool, now: Instant) -> NotchState {
        let p = &s.config.personalization;
        let left_down = unsafe { GetAsyncKeyState(1) } < 0;
        let outside_click = !inside && left_down && !self.left_down;
        self.left_down = left_down;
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
                    match &hit.action {
                        Action::Tab(tab) => {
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
                        Action::Plugin(id) => {
                            s.active_tab = xz_core::NotchTab::Plugins;
                            let mut page = 0;
                            self.page = 0;
                            for card in cards.iter().filter(|card| {
                                card.enabled && card.manifest.surfaces.expanded.enabled
                            }) {
                                if card.manifest.id == *id {
                                    self.page = page;
                                    break;
                                }
                                page += card.nodes.len().max(1).div_ceil(4);
                            }
                            self.hits.clear();
                        }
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

fn target(animator: &mut NotchAnimator, state: NotchState, p: &PersonalizationConfig) {
    animator.set_target(state, p);
    // Match the design's 8 / 14 / 18 dp defaults while retaining the config's radius.
    if state == NotchState::HoverPeek {
        animator.ear_radius.target = (p.ear_radius * 0.875).clamp(8., 24.);
    } else if state == NotchState::ExpandedPanel {
        animator.ear_radius.target = (p.ear_radius * 1.125).min(32.);
    }
}

fn snapshot_for_render(s: &RuntimeSnapshot) -> RuntimeSnapshot {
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
            album: s.media.album.clone(),
            source_app: s.media.source_app.clone(),
            duration_sec: s.media.duration_sec,
            position_sec: s.media.position_sec,
            thumbnail_bytes: Vec::new(),
        },
        system: s.system.clone(),
        notifications: s.notifications.clone(),
        clipboard: s
            .clipboard
            .iter()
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
    };
    let start = Instant::now();
    let (mut last_step, mut last_draw, mut next_display) = (start, None::<Instant>, start);
    let (mut frame_state, mut content_state) = (NotchState::Dormant, NotchState::Dormant);
    let mut hardware_hidden = true;
    let mut last_activity = (false, false);
    let mut dirty = true;
    let mut next_frame = start;

    while let Some(events) = pump() {
        let now = Instant::now();
        let mouse = cursor();
        let mut inspect_display = now >= next_display;
        let mut force_geometry = false;
        for event in events {
            match event {
                Event::Wake(RenderWakeup::Shutdown) => return Ok(()),
                Event::Wake(RenderWakeup::ReloadConfig | RenderWakeup::ReloadPlugins) => {
                    if matches!(event, Event::Wake(RenderWakeup::ReloadConfig)) {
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
                        interaction.event(event, placement, &mut s, &cards)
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

        let (rect, geom) = placement.shape(animator.current());
        let (x, y) = placement.local(mouse);
        let inside = point_in_notch(x, y, rect, &geom);
        let (state, budget, hidden, paused, passthrough) = {
            let mut s = runtime_lock(&runtime)?;
            s.monitor_refresh_hz = placement.refresh;
            let hidden = !s.config.general.island_visible
                || s.config.display.hide_in_fullscreen && s.fullscreen_active;
            let paused = s.config.performance.fullscreen_pause && s.fullscreen_active;
            let active = (
                s.media.is_playing,
                s.notifications.iter().any(|item| !item.read),
            );
            if active != last_activity {
                last_activity = active;
                dirty = true;
            }
            s.state = if hidden {
                s.toggles.pinned = false;
                interaction.hover = None;
                NotchState::Dormant
            } else if paused {
                s.state
            } else {
                interaction.update(&s, inside, now)
            };
            target(&mut animator, s.state, &s.config.personalization);
            let budget = FramePacer::compute_budget(
                &s.config.performance,
                s.state,
                animator.is_animating(),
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
            (s.state, budget, hidden, paused, passthrough)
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
        if sleeping {
            let mut s = runtime_lock(&runtime)?;
            s.perf.sleeping = true;
            s.perf.current_fps = 0.;
            s.perf.frame_time_ms = 0.;
            last_draw = None;
        }

        let render = !hidden && !paused && (dirty || interval.is_some() && now >= next_frame);
        if render {
            animator.step(now.duration_since(last_step).as_secs_f32().min(0.025));
            let (bounds, geom) = placement.shape(animator.current());
            if !animator.is_animating() && state == NotchState::Dormant {
                content_state = state;
            }
            let frame = Frame {
                state: content_state,
                bounds,
                opacity: animator.content_opacity.value,
                dpi_scale: placement.scale(),
                phase: start.elapsed().as_secs_f32() % 1000.,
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
                    (snapshot_for_render(&s), artwork)
                };
                if let Some(artwork) = artwork {
                    g.update_artwork(&artwork);
                }
                let cards = plugins
                    .lock()
                    .map_err(|_| Error::new(E_FAIL, "XzIsland plugin lock was poisoned"))?;
                renderer::draw(
                    g,
                    &snapshot,
                    &cards,
                    &geom,
                    Frame {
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
            let changed_shape = HIT_SHAPE.with_borrow(|shape| {
                shape.as_ref().is_none_or(|(pos, _, old)| {
                    *pos != placement
                        || old.width != geom.width
                        || old.height != geom.height
                        || old.ear_radius != geom.ear_radius
                        || old.bottom_radius != geom.bottom_radius
                })
            });
            if changed_shape {
                host.region(placement, bounds, &geom);
            }
            HIT_SHAPE.with_borrow_mut(|shape| *shape = Some((placement, bounds, geom)));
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

        let cadence = if state == NotchState::Dormant || hidden || paused {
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
    #[ignore = "opens a topmost window and requires an interactive Windows desktop"]
    fn composition_window_presents_handles_clicks_and_returns_to_idle() {
        let mut config = xz_core::AppConfig::default();
        config.display.hide_in_fullscreen = false;
        config.performance.fullscreen_pause = false;
        let runtime = Arc::new(Mutex::new(RuntimeSnapshot::with_config(config)));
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
        let await_state = |ready: &dyn Fn() -> bool| -> Result<()> {
            let deadline = Instant::now() + Duration::from_secs(4);
            while !ready() {
                if renderer.is_finished() || Instant::now() >= deadline {
                    return Err(Error::new(E_FAIL, "Timed out waiting for the notch"));
                }
                thread::sleep(Duration::from_millis(20));
            }
            Ok(())
        };

        let find = || unsafe { FindWindowW(CLASS, PCWSTR::null()) };
        let visible = |hwnd| unsafe { IsWindowVisible(hwnd).as_bool() };
        let exercise = || -> Result<()> {
            await_state(&|| find().is_ok_and(visible))?;
            let hwnd = find()?;
            await_state(&|| {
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
            await_state(&|| {
                runtime_lock(&runtime)
                    .is_ok_and(|s| s.state == NotchState::ExpandedPanel && s.perf.current_fps > 0.)
            })?;
            thread::sleep(Duration::from_millis(500));
            post_click(width / 2 + (267. * scale) as i32, (25. * scale) as i32)?;
            await_state(&|| settings.load(Ordering::Acquire))?;
            post(RenderWakeup::ToggleVisibility)?;
            await_state(&|| {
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
