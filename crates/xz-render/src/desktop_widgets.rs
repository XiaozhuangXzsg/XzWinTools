use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

use windows::{
    core::{w, Error, Result, PCWSTR},
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{Direct2D::Common::D2D1_COLOR_F, Gdi::*},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            Input::KeyboardAndMouse::{
                GetCapture, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE,
                TRACKMOUSEEVENT, VK_ESCAPE,
            },
            Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP},
            WindowsAndMessaging::*,
        },
    },
};
use xz_bridges::{
    clipboard::write_clipboard_text,
    folder_box::{
        copy_dropped_files_into_folder, list_folder_entries, move_to_recycle_bin,
        open_path_in_shell, reveal_in_explorer, FolderEntry,
    },
    lyrics::{active_lyric_index, start_lyrics_worker, track_key},
    media::{start_media_worker, MediaController},
    system::{format_rate_bps, start_system_worker},
    MediaCommand, SharedRuntime,
};
use xz_core::{
    load_config, load_todos, load_widget_config, save_todos, save_widget_config, unix_time_ms,
    AppConfig, LyricsStatus, RuntimeSnapshot, SpringChannel, TodoItem, WallpaperPalette,
    WidgetInstanceConfig, WidgetTheme,
};

use crate::{
    backdrop::{exclude_from_capture, BackdropWorker, ScreenRect},
    dcomp::{color, Font, Graphics, Icon},
    floating_widget::WIDGET_TITLE_PREFIX,
    geometry::Rect,
    liuli::resolve_liuli_surface,
    window::{ThreadContext, Timer},
};

const CLASS: PCWSTR = w!("XzIsland.Native.DesktopWidget");
const HEADER_H: f32 = 34.0;
const RESIZE_ZONE: f32 = 18.0;
const GRID_STEP: i32 = 16;
const EDGE_SNAP: i32 = 12;
const WM_MOUSELEAVE: u32 = 0x02A3;
const TIMER_TICK: usize = 10;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BuiltinWidgetKind {
    FileBox,
    NotesTodo,
    SysMonitor,
    MiniMedia,
    DesktopLyrics,
}

impl BuiltinWidgetKind {
    pub fn parse(id: &str) -> Option<Self> {
        let base = id.split(':').next().unwrap_or(id);
        match base {
            "builtin.file_box" => Some(Self::FileBox),
            "builtin.notes_todo" => Some(Self::NotesTodo),
            "builtin.sys_monitor" => Some(Self::SysMonitor),
            "builtin.mini_media" => Some(Self::MiniMedia),
            "builtin.desktop_lyrics" => Some(Self::DesktopLyrics),
            _ => None,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::FileBox => "文件收纳箱",
            Self::NotesTodo => "便签待办",
            Self::SysMonitor => "性能监控",
            Self::MiniMedia => "音乐微件",
            Self::DesktopLyrics => "桌面歌词",
        }
    }

    pub fn default_size(self) -> (f32, f32) {
        match self {
            Self::FileBox => (388.0, 284.0),
            Self::NotesTodo => (320.0, 268.0),
            Self::SysMonitor => (316.0, 236.0),
            Self::MiniMedia => (358.0, 98.0),
            Self::DesktopLyrics => (560.0, 76.0),
        }
    }

    pub fn min_max_size(self) -> ((f32, f32), (f32, f32)) {
        match self {
            Self::FileBox => ((260.0, 180.0), (680.0, 540.0)),
            Self::NotesTodo => ((240.0, 160.0), (540.0, 520.0)),
            Self::SysMonitor => ((260.0, 188.0), (520.0, 380.0)),
            Self::MiniMedia => ((280.0, 82.0), (520.0, 148.0)),
            Self::DesktopLyrics => ((340.0, 56.0), (920.0, 128.0)),
        }
    }

    pub fn tick_ms(self) -> u32 {
        match self {
            Self::DesktopLyrics => 33,
            Self::MiniMedia => 120,
            Self::SysMonitor => 900,
            Self::FileBox => 1500,
            Self::NotesTodo => 2500,
        }
    }
}

pub fn builtin_window_title(id: &str) -> Option<String> {
    let kind = BuiltinWidgetKind::parse(id)?;
    Some(format!("{WIDGET_TITLE_PREFIX}{} [{id}]", kind.title()))
}

pub fn run_builtin_widget(id: &str) -> std::result::Result<(), String> {
    let kind = BuiltinWidgetKind::parse(id).ok_or_else(|| format!("未知内置桌面悬浮窗「{id}」"))?;
    run_native(id, kind).map_err(|e| e.to_string())
}

#[derive(Clone)]
enum HitAction {
    ToggleFold,
    CycleTheme,
    FileRefresh,
    FileOpenFolder,
    FileSelect(usize),
    TodoAddClipboard,
    TodoToggle(usize),
    TodoDelete(usize),
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    MediaSeek(f32),
}

struct HitZone {
    rect: Rect,
    action: HitAction,
}

enum Event {
    Move(POINT),
    Leave,
    Down(POINT),
    Up(POINT),
    Double(POINT),
    RightUp(POINT),
    Scroll(i16),
    DropFiles(Vec<PathBuf>),
    Tick,
    Paint,
    Close,
}

thread_local! {
    static DW_EVENTS: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
    static DW_RESIZE_CURSOR: Cell<bool> = const { Cell::new(false) };
}

unsafe extern "system" fn dw_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let pt = || POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    };
    let ev = match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_SETCURSOR if lp.0 as u16 == HTCLIENT as u16 && DW_RESIZE_CURSOR.get() => {
            if let Ok(cur) = unsafe { LoadCursorW(None, IDC_SIZENWSE) } {
                unsafe { SetCursor(cur) };
                return LRESULT(1);
            }
            return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe {
                BeginPaint(hwnd, &mut ps);
                let _ = EndPaint(hwnd, &ps);
            }
            Event::Paint
        }
        WM_MOUSEMOVE => Event::Move(pt()),
        WM_MOUSELEAVE => Event::Leave,
        WM_LBUTTONDOWN => Event::Down(pt()),
        WM_LBUTTONUP => Event::Up(pt()),
        WM_LBUTTONDBLCLK => Event::Double(pt()),
        WM_RBUTTONUP => Event::RightUp(pt()),
        WM_MOUSEWHEEL => Event::Scroll((wp.0 >> 16) as i16),
        WM_DROPFILES => {
            let hdrop = HDROP(wp.0 as *mut _);
            let count = unsafe { DragQueryFileW(hdrop, u32::MAX, None) };
            let mut paths = Vec::with_capacity(count as usize);
            for i in 0..count {
                let len = unsafe { DragQueryFileW(hdrop, i, None) } as usize;
                if len > 0 {
                    let mut buf = vec![0u16; len + 1];
                    unsafe { DragQueryFileW(hdrop, i, Some(&mut buf)) };
                    if let Ok(s) = String::from_utf16(&buf[..len]) {
                        paths.push(PathBuf::from(s));
                    }
                }
            }
            unsafe { DragFinish(hdrop) };
            Event::DropFiles(paths)
        }
        WM_TIMER if wp.0 == TIMER_TICK => Event::Tick,
        WM_KEYDOWN if wp.0 == VK_ESCAPE.0 as usize => Event::Close,
        WM_CLOSE => Event::Close,
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    };
    DW_EVENTS.with_borrow_mut(|q| q.push(ev));
    LRESULT(0)
}

#[derive(Clone, Copy)]
#[allow(dead_code)]
struct Palette {
    top: D2D1_COLOR_F,
    bottom: D2D1_COLOR_F,
    header: D2D1_COLOR_F,
    well: D2D1_COLOR_F,
    rim: D2D1_COLOR_F,
    ink: D2D1_COLOR_F,
    muted: D2D1_COLOR_F,
    accent: D2D1_COLOR_F,
    light: bool,
}

impl Palette {
    fn from_theme(theme: WidgetTheme, opacity: f32) -> Self {
        let a = opacity.clamp(0.50, 0.98);
        match theme {
            WidgetTheme::LiquidGlassLight => Self {
                top: color(0xF3F6FA, (a * 0.92).min(0.98)),
                bottom: color(0xE1E8F0, a),
                header: color(0xFFFFFF, 0.42),
                well: color(0x0F172A, 0.07),
                rim: color(0x0F172A, 0.16),
                ink: color(0x0F172A, 1.0),
                muted: color(0x334155, 0.92),
                accent: color(0x2563EB, 1.0),
                light: true,
            },
            WidgetTheme::PureBlackGlass => Self {
                top: color(0x0C1216, (a * 0.94).min(0.98)),
                bottom: color(0x000000, a),
                header: color(0xFFFFFF, 0.05),
                well: color(0xFFFFFF, 0.07),
                rim: color(0xD8F3E9, 0.20),
                ink: color(0xF4F7FA, 1.0),
                muted: color(0xA6B8C4, 0.92),
                accent: color(0x34D399, 1.0),
                light: false,
            },
            WidgetTheme::ObsidianMinimal => Self {
                top: color(0x161D26, (a * 0.94).min(0.98)),
                bottom: color(0x0F141B, a),
                header: color(0xFFFFFF, 0.055),
                well: color(0xFFFFFF, 0.075),
                rim: color(0xBAE6FD, 0.22),
                ink: color(0xF1F5F9, 1.0),
                muted: color(0xB4C2D1, 0.92),
                accent: color(0x38BDF8, 1.0),
                light: false,
            },
            WidgetTheme::FrostedSplit => Self {
                top: color(0x1E2229, (a * 0.95).min(0.98)),
                bottom: color(0x14171D, a),
                header: color(0xFFFFFF, 0.06),
                well: color(0xFFFFFF, 0.08),
                rim: color(0xFDE68A, 0.22),
                ink: color(0xF8FAFC, 1.0),
                muted: color(0xC6CDD8, 0.92),
                accent: color(0xF59E0B, 1.0),
                light: false,
            },
            WidgetTheme::LiquidGlassDark => Self {
                top: color(0x161B26, (a * 0.92).min(0.98)),
                bottom: color(0x0E121B, a),
                header: color(0xFFFFFF, 0.05),
                well: color(0xFFFFFF, 0.075),
                rim: color(0xDCE8FA, 0.22),
                ink: color(0xF6F8FC, 1.0),
                muted: color(0xBAC4D6, 0.92),
                accent: color(0x60A5FA, 1.0),
                light: false,
            },
        }
    }
}

struct DragOp {
    origin_cursor: POINT,
    origin_pos: POINT,
    origin_size: (f32, f32),
    resizing: bool,
    moved: bool,
}

struct DesktopWidgetState {
    kind: BuiltinWidgetKind,
    hwnd: HWND,
    graphics: Graphics,
    backdrop: BackdropWorker,
    can_capture: bool,
    last_backdrop_seq: u64,
    app_cfg: AppConfig,
    wallpaper_palette: WallpaperPalette,
    config: WidgetInstanceConfig,
    dpi: u32,
    pos: POINT,
    size_dp: (f32, f32),
    pointer: Option<(f32, f32)>,
    tracking: bool,
    drag: Option<DragOp>,
    hits: Vec<HitZone>,
    scroll: f32,
    status: Option<(String, Instant)>,
    // Widget-specific data
    runtime: Option<SharedRuntime>,
    media_ctrl: Option<MediaController>,
    folder_path: PathBuf,
    folder_entries: Vec<FolderEntry>,
    selected_file: Option<usize>,
    todos: Vec<TodoItem>,
    down_history: VecDeque<f32>,
    up_history: VecDeque<f32>,
    last_refresh: Instant,
    click_through: bool,
    fold_spring: SpringChannel,
    press_spring: SpringChannel,
    hover_spring: SpringChannel,
    last_step: Instant,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn work_area_for(pt: POINT) -> (RECT, u32) {
    unsafe {
        let monitor = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let rect = if GetMonitorInfoW(monitor, &mut info).as_bool() {
            info.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: GetSystemMetrics(SM_CXSCREEN),
                bottom: GetSystemMetrics(SM_CYSCREEN),
            }
        };
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        (rect, dx.max(96))
    }
}

pub fn snap_desktop_position(
    x: i32,
    y: i32,
    size: (i32, i32),
    work: RECT,
    grid_snap: bool,
) -> (i32, i32) {
    let snap_axis = |v: i32, min_v: i32, max_v: i32| {
        let max_v = max_v.max(min_v);
        let mut out = v.clamp(min_v, max_v);
        if (out - min_v).abs() <= EDGE_SNAP {
            out = min_v;
        } else if (max_v - out).abs() <= EDGE_SNAP {
            out = max_v;
        } else if grid_snap {
            let snapped = ((out - min_v + GRID_STEP / 2) / GRID_STEP) * GRID_STEP + min_v;
            out = snapped.clamp(min_v, max_v);
        }
        out
    };
    (
        snap_axis(x, work.left, work.right - size.0),
        snap_axis(y, work.top, work.bottom - size.1),
    )
}

fn default_file_box_dir(cfg: &WidgetInstanceConfig) -> PathBuf {
    if let Some(path) = cfg
        .folder_path
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        let p = PathBuf::from(path);
        if p.is_dir() {
            return p;
        }
    }
    std::env::var_os("USERPROFILE")
        .map(|home| PathBuf::from(home).join("Desktop"))
        .filter(|p| p.is_dir())
        .unwrap_or_else(xz_core::app_data_dir)
}

fn run_native(id: &str, kind: BuiltinWidgetKind) -> Result<()> {
    let _thread = ThreadContext::enter()?;
    static CLASS_OK: OnceLock<Result<()>> = OnceLock::new();
    let instance = HINSTANCE(unsafe { GetModuleHandleW(None) }?.0);
    CLASS_OK
        .get_or_init(|| {
            let wc = WNDCLASSW {
                style: CS_DBLCLKS,
                lpfnWndProc: Some(dw_wndproc),
                hInstance: instance,
                lpszClassName: CLASS,
                hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }?,
                ..Default::default()
            };
            if unsafe { RegisterClassW(&wc) } == 0 {
                return Err(Error::from_win32());
            }
            Ok(())
        })
        .clone()?;

    let mut config = load_widget_config(id);
    if config.widget_kind.is_none() {
        config.widget_kind = Some(id.split(':').next().unwrap_or(id).to_owned());
    }
    let ((min_w, min_h), (max_w, max_h)) = kind.min_max_size();
    let def = kind.default_size();
    let size_dp = (
        config.width.unwrap_or(def.0).clamp(min_w, max_w),
        config.height.unwrap_or(def.1).clamp(min_h, max_h),
    );
    let visible_dp = if config.collapsed && kind != BuiltinWidgetKind::DesktopLyrics {
        (210.0, HEADER_H + 4.0)
    } else {
        size_dp
    };

    let (work, dpi) = work_area_for(POINT {
        x: config.x.unwrap_or(0),
        y: config.y.unwrap_or(0),
    });
    let sc = dpi as f32 / 96.0;
    let phys = (
        (visible_dp.0 * sc).ceil() as i32,
        (visible_dp.1 * sc).ceil() as i32,
    );
    let (def_x, def_y) = match kind {
        BuiltinWidgetKind::DesktopLyrics => (
            work.left + ((work.right - work.left - phys.0) / 2).max(0),
            work.bottom - phys.1 - (42.0 * sc) as i32,
        ),
        BuiltinWidgetKind::FileBox => (
            work.left + (36.0 * sc) as i32,
            work.top + (68.0 * sc) as i32,
        ),
        BuiltinWidgetKind::NotesTodo => (
            work.left + (448.0 * sc) as i32,
            work.top + (68.0 * sc) as i32,
        ),
        BuiltinWidgetKind::SysMonitor => (
            work.right - phys.0 - (36.0 * sc) as i32,
            work.top + (68.0 * sc) as i32,
        ),
        BuiltinWidgetKind::MiniMedia => (
            work.left + (36.0 * sc) as i32,
            work.top + (372.0 * sc) as i32,
        ),
    };
    let (px, py) = snap_desktop_position(
        config.x.unwrap_or(def_x),
        config.y.unwrap_or(def_y),
        phys,
        work,
        config.grid_snap,
    );
    let pos = POINT { x: px, y: py };

    let app_cfg = load_config();
    let click_through =
        kind == BuiltinWidgetKind::DesktopLyrics && app_cfg.personalization.desktop_lyrics_locked;
    let mut ex_style = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP;
    if config.always_on_top || kind == BuiltinWidgetKind::DesktopLyrics {
        ex_style |= WS_EX_TOPMOST;
    }
    if click_through {
        ex_style |= WS_EX_TRANSPARENT;
    }
    let title = format!("{WIDGET_TITLE_PREFIX}{} [{id}]", kind.title());
    let wide_title = wide(&title);
    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            CLASS,
            PCWSTR(wide_title.as_ptr()),
            WS_POPUP,
            pos.x,
            pos.y,
            phys.0,
            phys.1,
            None,
            None,
            instance,
            None,
        )?
    };
    if kind == BuiltinWidgetKind::FileBox {
        unsafe { DragAcceptFiles(hwnd, true) };
    }
    let can_capture = exclude_from_capture(hwnd);
    let backdrop = BackdropWorker::new();
    let wallpaper_palette = xz_bridges::wallpaper::sample_current_wallpaper();

    let cap_w = ((max_w + 16.0) * sc).ceil() as u32;
    let cap_h = ((max_h + 16.0) * sc).ceil() as u32;
    let graphics = Graphics::new(
        hwnd,
        cap_w,
        cap_h,
        dpi,
        app_cfg.performance.gpu_preference,
        1.0,
        false,
        app_cfg.personalization.font_preset,
        &app_cfg.personalization.custom_font_family,
    )?;

    let (runtime, media_ctrl) = match kind {
        BuiltinWidgetKind::SysMonitor => {
            let rt = Arc::new(Mutex::new(RuntimeSnapshot::with_config(app_cfg.clone())));
            start_system_worker(rt.clone());
            (Some(rt), None)
        }
        BuiltinWidgetKind::MiniMedia | BuiltinWidgetKind::DesktopLyrics => {
            let rt = Arc::new(Mutex::new(RuntimeSnapshot::with_config(app_cfg.clone())));
            let ctrl = start_media_worker(rt.clone());
            start_lyrics_worker(rt.clone());
            (Some(rt), Some(ctrl))
        }
        _ => (None, None),
    };

    let folder_path = default_file_box_dir(&config);
    let folder_entries = if kind == BuiltinWidgetKind::FileBox {
        list_folder_entries(&folder_path).unwrap_or_default()
    } else {
        Vec::new()
    };
    let todos = if kind == BuiltinWidgetKind::NotesTodo {
        load_todos()
    } else {
        Vec::new()
    };

    let initial_fold = if config.collapsed && kind != BuiltinWidgetKind::DesktopLyrics {
        0.0
    } else {
        1.0
    };
    let mut state = DesktopWidgetState {
        kind,
        hwnd,
        graphics,
        backdrop,
        can_capture,
        last_backdrop_seq: 0,
        app_cfg,
        wallpaper_palette,
        config,
        dpi,
        pos,
        size_dp,
        pointer: None,
        tracking: false,
        drag: None,
        hits: Vec::new(),
        scroll: 0.0,
        status: None,
        runtime,
        media_ctrl,
        folder_path,
        folder_entries,
        selected_file: None,
        todos,
        down_history: VecDeque::from(vec![0.0; 44]),
        up_history: VecDeque::from(vec![0.0; 44]),
        last_refresh: Instant::now(),
        click_through,
        fold_spring: SpringChannel::new(initial_fold),
        press_spring: SpringChannel::new(100.0),
        hover_spring: SpringChannel::new(0.0),
        last_step: Instant::now(),
    };

    state.draw()?;
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = SetTimer(hwnd, TIMER_TICK, kind.tick_ms(), None);
    }

    let timer = Timer::new();
    let mut dirty = false;
    loop {
        let mut msg = MSG::default();
        loop {
            let got = unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool();
            if got {
                if msg.message == WM_QUIT {
                    let _ = unsafe { DestroyWindow(hwnd) };
                    return Ok(());
                }
                unsafe {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            let events = DW_EVENTS.with_borrow_mut(std::mem::take);
            let had = !events.is_empty();
            for ev in events {
                match state.handle_event(ev) {
                    Ok(true) => dirty = true,
                    Ok(false) => {
                        state.persist();
                        let _ = unsafe { DestroyWindow(hwnd) };
                        return Ok(());
                    }
                    Err(e) => {
                        let _ = unsafe { DestroyWindow(hwnd) };
                        return Err(e);
                    }
                }
            }
            if !got && !had {
                break;
            }
        }
        if state.animated() {
            let size_changed = state.step_springs(Instant::now());
            if size_changed {
                let _ = state.sync_window_rect();
            }
            dirty = true;
        } else {
            state.last_step = Instant::now();
        }
        let latest_seq = state
            .backdrop
            .frame
            .lock()
            .ok()
            .and_then(|f| f.as_ref().map(|frame| frame.seq))
            .unwrap_or(0);
        if latest_seq != 0 && latest_seq != state.last_backdrop_seq {
            dirty = true;
        }
        if dirty {
            state.draw()?;
            dirty = false;
        }
        let wait_ms = if state.animated() { 8 } else { 240 };
        timer.wait(Duration::from_millis(wait_ms), false)?;
    }
}

impl DesktopWidgetState {
    fn scale(&self) -> f32 {
        self.dpi as f32 / 96.0
    }

    fn animated(&self) -> bool {
        self.fold_spring.is_moving()
            || self.press_spring.is_moving()
            || self.hover_spring.is_moving()
    }

    fn step_springs(&mut self, now: Instant) -> bool {
        let dt = now
            .saturating_duration_since(self.last_step)
            .as_secs_f32()
            .clamp(0.001, 0.04);
        self.last_step = now;
        let was_folding = self.fold_spring.is_moving();
        if self.app_cfg.personalization.enable_liquid_motion {
            self.fold_spring.step_tuned(dt, 400.0, 0.72);
            self.press_spring.step_tuned(dt, 480.0, 0.72);
            self.hover_spring.step_tuned(dt, 340.0, 0.82);
        } else {
            self.fold_spring = SpringChannel::new(self.fold_spring.target);
            self.press_spring = SpringChannel::new(100.0);
            self.hover_spring = SpringChannel::new(self.hover_spring.target);
        }
        was_folding || self.fold_spring.is_moving()
    }

    fn trigger_press_bounce(&mut self) {
        if self.app_cfg.personalization.enable_liquid_motion {
            self.press_spring.value = 97.4;
            self.press_spring.target = 100.0;
            self.press_spring.velocity = -135.0;
            self.last_step = Instant::now();
        }
    }

    fn set_collapsed(&mut self, collapsed: bool) {
        self.config.collapsed = collapsed;
        let target = if collapsed && self.kind != BuiltinWidgetKind::DesktopLyrics {
            0.0
        } else {
            1.0
        };
        if self.app_cfg.personalization.enable_liquid_motion {
            self.fold_spring.target = target;
            self.fold_spring.velocity = if target > self.fold_spring.value {
                2.2
            } else {
                -2.2
            };
            self.last_step = Instant::now();
        } else {
            self.fold_spring = SpringChannel::new(target);
        }
    }

    fn visible_dp(&self) -> (f32, f32) {
        if self.kind == BuiltinWidgetKind::DesktopLyrics {
            return self.size_dp;
        }
        let t = self.fold_spring.value.clamp(0.0, 1.03);
        let (_, (max_w, max_h)) = self.kind.min_max_size();
        let w = (210.0 + (self.size_dp.0 - 210.0) * t).clamp(180.0, max_w + 12.0);
        let h = ((HEADER_H + 4.0) + (self.size_dp.1 - (HEADER_H + 4.0)) * t)
            .clamp(HEADER_H + 4.0, max_h + 12.0);
        (w, h)
    }

    fn in_resize_corner(&self, pt: (f32, f32)) -> bool {
        if self.config.collapsed && self.kind != BuiltinWidgetKind::DesktopLyrics {
            return false;
        }
        let (w, h) = self.visible_dp();
        pt.0 >= w - RESIZE_ZONE && pt.1 >= h - RESIZE_ZONE
    }

    fn sync_window_rect(&mut self) -> Result<()> {
        let (w_dp, h_dp) = self.visible_dp();
        let sc = self.scale();
        let phys = ((w_dp * sc).ceil() as i32, (h_dp * sc).ceil() as i32);
        unsafe {
            SetWindowPos(
                self.hwnd,
                None,
                self.pos.x,
                self.pos.y,
                phys.0,
                phys.1,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )?;
        }
        Ok(())
    }

    fn persist(&mut self) {
        self.config.x = Some(self.pos.x);
        self.config.y = Some(self.pos.y);
        self.config.width = Some(self.size_dp.0);
        self.config.height = Some(self.size_dp.1);
        if self.kind == BuiltinWidgetKind::FileBox {
            self.config.folder_path = Some(self.folder_path.to_string_lossy().into_owned());
        }
        let _ = save_widget_config(&self.config);
    }

    fn set_status(&mut self, msg: impl Into<String>) {
        self.status = Some((msg.into(), Instant::now() + Duration::from_secs(3)));
    }

    fn refresh_data(&mut self) {
        self.app_cfg = load_config();
        if let Some(next_palette) = xz_bridges::wallpaper::sample_wallpaper_if_changed(
            self.wallpaper_palette.wallpaper_stamp,
        ) {
            self.wallpaper_palette = next_palette;
        }
        match self.kind {
            BuiltinWidgetKind::FileBox => {
                if let Ok(entries) = list_folder_entries(&self.folder_path) {
                    self.folder_entries = entries;
                }
            }
            BuiltinWidgetKind::NotesTodo => {
                self.todos = load_todos();
            }
            BuiltinWidgetKind::SysMonitor => {
                if let Some(rt) = &self.runtime {
                    if let Ok(s) = rt.lock() {
                        let down = (s.system.download_bps / 1_048_576.0).min(100.0);
                        let up = (s.system.upload_bps / 1_048_576.0).min(100.0);
                        self.down_history.pop_front();
                        self.down_history.push_back(down);
                        self.up_history.pop_front();
                        self.up_history.push_back(up);
                    }
                }
            }
            BuiltinWidgetKind::DesktopLyrics => {
                if self.last_refresh.elapsed() >= Duration::from_secs(1) {
                    self.last_refresh = Instant::now();
                    let locked = load_config().personalization.desktop_lyrics_locked;
                    if locked != self.click_through {
                        self.set_click_through(locked);
                    }
                }
            }
            BuiltinWidgetKind::MiniMedia => {}
        }
    }

    fn set_click_through(&mut self, enable: bool) {
        self.click_through = enable;
        unsafe {
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            let flag = WS_EX_TRANSPARENT.0 as isize;
            let next = if enable { ex | flag } else { ex & !flag };
            if next != ex {
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, next);
            }
        }
    }

    fn handle_event(&mut self, event: Event) -> Result<bool> {
        match event {
            Event::Close => return Ok(false),
            Event::Paint => {}
            Event::Tick => {
                self.refresh_data();
                if self
                    .status
                    .as_ref()
                    .is_some_and(|(_, until)| Instant::now() >= *until)
                {
                    self.status = None;
                }
            }
            Event::Move(pt) => {
                let sc = self.scale();
                let local = (pt.x as f32 / sc, pt.y as f32 / sc);
                self.pointer = Some(local);
                self.hover_spring.target = 1.0;
                if !self.tracking {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: self.hwnd,
                        dwHoverTime: 0,
                    };
                    if unsafe { TrackMouseEvent(&mut tme) }.is_ok() {
                        self.tracking = true;
                    }
                }
                let resizing = self.drag.as_ref().is_some_and(|d| d.resizing);
                DW_RESIZE_CURSOR.set(resizing || self.in_resize_corner(local));
                let active_drag = self.drag.as_ref().map(|d| {
                    (
                        d.origin_cursor,
                        d.origin_pos,
                        d.origin_size,
                        d.resizing,
                        d.moved,
                    )
                });
                if let Some((origin_cursor, origin_pos, origin_size, resizing, was_moved)) =
                    active_drag
                {
                    let mut cur = POINT::default();
                    if unsafe { GetCursorPos(&mut cur) }.is_ok() {
                        let dx = cur.x - origin_cursor.x;
                        let dy = cur.y - origin_cursor.y;
                        let moved = was_moved || dx.abs() > 3 || dy.abs() > 3;
                        if let Some(d) = &mut self.drag {
                            d.moved = moved;
                        }
                        if moved {
                            if resizing {
                                let ((min_w, min_h), (max_w, max_h)) = self.kind.min_max_size();
                                self.size_dp = (
                                    (origin_size.0 + dx as f32 / sc).clamp(min_w, max_w),
                                    (origin_size.1 + dy as f32 / sc).clamp(min_h, max_h),
                                );
                            } else {
                                let (work, _) = work_area_for(cur);
                                let (w_dp, h_dp) = self.visible_dp();
                                let phys = ((w_dp * sc).ceil() as i32, (h_dp * sc).ceil() as i32);
                                let (nx, ny) = snap_desktop_position(
                                    origin_pos.x + dx,
                                    origin_pos.y + dy,
                                    phys,
                                    work,
                                    self.config.grid_snap,
                                );
                                self.pos = POINT { x: nx, y: ny };
                            }
                            self.sync_window_rect()?;
                        }
                    }
                }
            }
            Event::Leave => {
                self.pointer = None;
                self.hover_spring.target = 0.0;
                self.tracking = false;
                DW_RESIZE_CURSOR.set(false);
            }
            Event::Down(pt) => {
                let sc = self.scale();
                let local = (pt.x as f32 / sc, pt.y as f32 / sc);
                self.pointer = Some(local);
                self.hover_spring.target = 1.0;
                let resizing = self.in_resize_corner(local);
                if !resizing {
                    self.trigger_press_bounce();
                }
                let mut cur = POINT::default();
                let _ = unsafe { GetCursorPos(&mut cur) };
                self.drag = Some(DragOp {
                    origin_cursor: cur,
                    origin_pos: self.pos,
                    origin_size: self.size_dp,
                    resizing,
                    moved: false,
                });
                unsafe { SetCapture(self.hwnd) };
            }
            Event::Up(pt) => {
                unsafe {
                    if GetCapture() == self.hwnd {
                        let _ = ReleaseCapture();
                    }
                }
                let drag = self.drag.take();
                if drag.as_ref().is_some_and(|d| d.moved) {
                    self.persist();
                } else {
                    let sc = self.scale();
                    let local = (pt.x as f32 / sc, pt.y as f32 / sc);
                    self.handle_click(local)?;
                }
            }
            Event::Double(pt) => {
                let sc = self.scale();
                let local = (pt.x as f32 / sc, pt.y as f32 / sc);
                if local.1 <= HEADER_H && self.kind != BuiltinWidgetKind::DesktopLyrics {
                    self.set_collapsed(!self.config.collapsed);
                    self.sync_window_rect()?;
                    self.persist();
                } else if self.kind == BuiltinWidgetKind::FileBox {
                    if let Some(HitAction::FileSelect(idx)) = self.hit_at(local) {
                        if let Some(entry) = self.folder_entries.get(idx) {
                            let _ = open_path_in_shell(&entry.path);
                        }
                    }
                }
            }
            Event::RightUp(pt) => {
                let sc = self.scale();
                let local = (pt.x as f32 / sc, pt.y as f32 / sc);
                let file_idx = match self.hit_at(local) {
                    Some(HitAction::FileSelect(i)) => Some(i),
                    _ => None,
                };
                if !self.show_context_menu(file_idx)? {
                    return Ok(false);
                }
            }
            Event::Scroll(delta) => {
                self.scroll = (self.scroll - f32::from(delta) / 120.0 * 36.0).clamp(0.0, 1200.0);
            }
            Event::DropFiles(paths) if self.kind == BuiltinWidgetKind::FileBox => {
                match copy_dropped_files_into_folder(&paths, &self.folder_path) {
                    Ok(copied) => {
                        self.set_status(format!("已收纳 {} 项至文件夹", copied.len()));
                        self.refresh_data();
                    }
                    Err(e) => self.set_status(format!("收纳失败：{e}")),
                }
            }
            Event::DropFiles(_) => {}
        }
        Ok(true)
    }

    fn hit_at(&self, local: (f32, f32)) -> Option<HitAction> {
        self.hits
            .iter()
            .rev()
            .find(|h| h.rect.contains(local.0, local.1))
            .map(|h| h.action.clone())
    }

    fn handle_click(&mut self, local: (f32, f32)) -> Result<()> {
        let Some(action) = self.hit_at(local) else {
            return Ok(());
        };
        match action {
            HitAction::ToggleFold => {
                self.set_collapsed(!self.config.collapsed);
                self.sync_window_rect()?;
                self.persist();
            }
            HitAction::CycleTheme => {
                self.config.theme = self.config.theme.next();
                self.persist();
            }
            HitAction::FileRefresh => {
                self.refresh_data();
                self.set_status("已刷新目录");
            }
            HitAction::FileOpenFolder => {
                let _ = open_path_in_shell(&self.folder_path);
            }
            HitAction::FileSelect(idx) => {
                self.selected_file = Some(idx);
            }
            HitAction::TodoAddClipboard => {
                if let Some(text) = read_clipboard_for_todo() {
                    let trimmed = text.trim();
                    if !trimmed.is_empty() {
                        let item = TodoItem {
                            id: format!("todo-{}", unix_time_ms()),
                            text: trimmed.chars().take(120).collect(),
                            done: false,
                            created_at: unix_time_ms() / 1000,
                        };
                        self.todos.insert(0, item);
                        let _ = save_todos(&self.todos);
                        self.set_status("已从剪贴板新建待办");
                    }
                } else {
                    self.set_status("剪贴板暂无文本");
                }
            }
            HitAction::TodoToggle(idx) => {
                if let Some(item) = self.todos.get_mut(idx) {
                    item.done = !item.done;
                    let _ = save_todos(&self.todos);
                }
            }
            HitAction::TodoDelete(idx) => {
                if idx < self.todos.len() {
                    self.todos.remove(idx);
                    let _ = save_todos(&self.todos);
                }
            }
            HitAction::MediaPrev => {
                if let Some(c) = &self.media_ctrl {
                    c.send(MediaCommand::Previous);
                }
            }
            HitAction::MediaPlayPause => {
                if let Some(c) = &self.media_ctrl {
                    c.send(MediaCommand::TogglePlayPause);
                }
            }
            HitAction::MediaNext => {
                if let Some(c) = &self.media_ctrl {
                    c.send(MediaCommand::Next);
                }
            }
            HitAction::MediaSeek(frac) => {
                if let (Some(c), Some(rt)) = (&self.media_ctrl, &self.runtime) {
                    if let Ok(s) = rt.lock() {
                        if s.media.duration_sec > 0.0 {
                            c.send(MediaCommand::Seek(
                                (frac.clamp(0.0, 1.0) as f64) * s.media.duration_sec,
                            ));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn show_context_menu(&mut self, file_idx: Option<usize>) -> Result<bool> {
        let menu = unsafe { CreatePopupMenu()? };
        let add = |id: usize, text: &str, checked: bool| {
            let w = wide(text);
            let flags = MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED };
            let _ = unsafe { AppendMenuW(menu, flags, id, PCWSTR(w.as_ptr())) };
        };
        if let Some(idx) = file_idx {
            if let Some(entry) = self.folder_entries.get(idx) {
                add(101, &format!("打开「{}」", entry.name), false);
                add(102, "在资源管理器中显示", false);
                add(103, "复制完整路径", false);
                add(104, "移至回收站", false);
                let _ = unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };
            }
        }
        for (i, theme) in WidgetTheme::ALL.into_iter().enumerate() {
            add(
                10 + i,
                &format!("主题 · {}", theme.label()),
                self.config.theme == theme,
            );
        }
        let _ = unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };
        add(30, "置顶窗口", self.config.always_on_top);
        add(31, "16dp 网格磁吸对齐", self.config.grid_snap);
        add(32, "随主岛启动自动恢复", self.config.auto_start);
        if self.kind == BuiltinWidgetKind::FileBox {
            add(33, "打开绑定文件夹", false);
        }
        if self.kind != BuiltinWidgetKind::DesktopLyrics {
            add(
                34,
                if self.config.collapsed {
                    "展开卡片"
                } else {
                    "折叠为胶囊"
                },
                self.config.collapsed,
            );
        }
        add(35, "恢复默认尺寸", false);
        add(39, "关闭悬浮窗", false);

        let mut pt = POINT::default();
        let _ = unsafe { GetCursorPos(&mut pt) };
        let _ = unsafe { SetForegroundWindow(self.hwnd) };
        let cmd = unsafe {
            TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                pt.x,
                pt.y,
                0,
                self.hwnd,
                None,
            )
            .0 as usize
        };
        let _ = unsafe { DestroyMenu(menu) };

        match cmd {
            10..=14 => {
                self.config.theme = WidgetTheme::ALL[cmd - 10];
                self.persist();
            }
            30 => {
                self.config.always_on_top = !self.config.always_on_top;
                unsafe {
                    let _ = SetWindowPos(
                        self.hwnd,
                        if self.config.always_on_top {
                            HWND_TOPMOST
                        } else {
                            HWND_NOTOPMOST
                        },
                        0,
                        0,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                    );
                }
                self.persist();
            }
            31 => {
                self.config.grid_snap = !self.config.grid_snap;
                self.persist();
            }
            32 => {
                self.config.auto_start = !self.config.auto_start;
                self.persist();
            }
            33 => {
                let _ = open_path_in_shell(&self.folder_path);
            }
            34 => {
                self.set_collapsed(!self.config.collapsed);
                self.sync_window_rect()?;
                self.persist();
            }
            35 => {
                self.size_dp = self.kind.default_size();
                self.set_collapsed(false);
                self.sync_window_rect()?;
                self.persist();
            }
            39 => return Ok(false),
            101 => {
                if let Some(e) = file_idx.and_then(|i| self.folder_entries.get(i)) {
                    let _ = open_path_in_shell(&e.path);
                }
            }
            102 => {
                if let Some(e) = file_idx.and_then(|i| self.folder_entries.get(i)) {
                    let _ = reveal_in_explorer(&e.path);
                }
            }
            103 => {
                if let Some(e) = file_idx.and_then(|i| self.folder_entries.get(i)) {
                    let _ = write_clipboard_text(e.path.to_string_lossy());
                    self.set_status("已复制路径");
                }
            }
            104 => {
                if let Some(e) = file_idx.and_then(|i| self.folder_entries.get(i)) {
                    let path = e.path.clone();
                    match move_to_recycle_bin(&path) {
                        Ok(()) => {
                            self.set_status("已移至回收站");
                            self.refresh_data();
                        }
                        Err(err) => self.set_status(format!("删除失败：{err}")),
                    }
                }
            }
            _ => {}
        }
        Ok(true)
    }

    fn draw(&mut self) -> Result<()> {
        self.hits.clear();
        let (w, h) = self.visible_dp();
        let sc = self.scale();
        let light = self.config.theme == WidgetTheme::LiquidGlassLight;
        let is_pure_black = self.config.theme == WidgetTheme::PureBlackGlass;
        let gp = &self.app_cfg.personalization;
        let base_opacity = if self.kind == BuiltinWidgetKind::DesktopLyrics {
            (gp.liuli_glass_opacity + 0.08).clamp(0.42, 0.78)
        } else {
            ((gp.liuli_glass_opacity + self.config.opacity) * 0.5).clamp(0.24, 0.86)
        };
        let liuli = resolve_liuli_surface(
            light,
            is_pure_black,
            base_opacity,
            gp.liuli_rim_glow,
            gp.liuli_dynamic_color,
            &self.wallpaper_palette,
        );
        let mut p = Palette::from_theme(self.config.theme, self.config.opacity);
        p.accent = liuli.brand;
        p.ink = liuli.ink;
        p.muted = liuli.secondary;
        p.well = liuli.sub_surface;
        p.header = D2D1_COLOR_F {
            a: if light { 0.14 } else { 0.10 },
            ..liuli.sub_surface
        };
        p.rim = liuli.rim_top;

        let radius = if self.kind == BuiltinWidgetKind::DesktopLyrics {
            (h * 0.45).min(24.0)
        } else if self.config.collapsed {
            (h * 0.5).min(19.0)
        } else {
            18.0
        };

        let region = ScreenRect {
            x: self.pos.x,
            y: self.pos.y,
            width: (w * sc).ceil() as i32,
            height: (h * sc).ceil() as i32,
        };
        self.backdrop.configure_liuli(
            self.can_capture.then_some(region),
            gp.liuli_blur_strength,
            gp.liuli_saturation,
            self.drag.is_some(),
            true,
        );
        let backdrop_sample = {
            let guard = self.backdrop.frame.lock().unwrap();
            if let Some(sample) = guard.as_ref().filter(|f| f.region() == region) {
                self.graphics.update_backdrop(sample)?;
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

        // Pre-update album art outside borrow
        if self.kind == BuiltinWidgetKind::MiniMedia {
            if let Some(rt) = &self.runtime {
                if let Ok(s) = rt.lock() {
                    if self.graphics.artwork_changed(&s.media.thumbnail_bytes) {
                        self.graphics.update_artwork(&s.media.thumbnail_bytes);
                    }
                }
            }
        }

        let hover_t = self.hover_spring.value.clamp(0.0, 1.0);
        let fold_t = if self.kind == BuiltinWidgetKind::DesktopLyrics {
            1.0
        } else {
            self.fold_spring.value.clamp(0.0, 1.0)
        };
        let press_scale = (self.press_spring.value / 100.0).clamp(0.955, 1.012);
        let rim_top = D2D1_COLOR_F {
            a: (liuli.rim_top.a + 0.14 * hover_t).clamp(0.0, 0.92),
            ..liuli.rim_top
        };
        let glow_color = D2D1_COLOR_F {
            a: (liuli.glow_color.a + 0.18 * hover_t).clamp(0.0, 0.65),
            ..liuli.glow_color
        };

        self.graphics.begin();
        let use_content_layer =
            (press_scale - 1.0).abs() > 0.0015 && self.graphics.begin_content_layer()?;
        let bounds = Rect::xywh(0.0, 0.0, w, h);
        self.graphics.draw_liuli_rounded_card(
            bounds,
            radius,
            backdrop_sample,
            sc,
            liuli.acrylic_tint,
            rim_top,
            liuli.rim_bottom,
            glow_color,
            liuli.shadow_alpha,
        );

        match self.kind {
            BuiltinWidgetKind::DesktopLyrics => self.draw_desktop_lyrics(w, h, p),
            BuiltinWidgetKind::MiniMedia if fold_t > 0.85 => self.draw_mini_media(w, h, p),
            _ => {
                self.draw_header(w, p);
                if fold_t > 0.18 {
                    let body = Rect::xywh(
                        12.0,
                        HEADER_H + 8.0,
                        w - 24.0,
                        (h - HEADER_H - 18.0).max(20.0),
                    );
                    let body_alpha = ((fold_t - 0.18) / 0.82).clamp(0.0, 1.0);
                    if body_alpha < 0.99 {
                        self.graphics.fade_layer(body, body_alpha);
                    }
                    match self.kind {
                        BuiltinWidgetKind::FileBox => self.draw_file_box(body, p),
                        BuiltinWidgetKind::NotesTodo => self.draw_notes_todo(body, p),
                        BuiltinWidgetKind::SysMonitor => self.draw_sys_monitor(body, p),
                        BuiltinWidgetKind::MiniMedia => self.draw_mini_media(w, h, p),
                        BuiltinWidgetKind::DesktopLyrics => {}
                    }
                    if body_alpha < 0.99 {
                        self.graphics.pop();
                    }
                }
            }
        }

        if let Some((msg, _)) = &self.status {
            let toast = Rect::xywh(12.0, h - 24.0, w - 24.0, 18.0);
            self.graphics.rounded(toast, 6.0, color(0x0B101A, 0.72));
            self.graphics
                .text_crisp(msg, toast, Font::Small, color(0x60DDB0, 1.0), true, false);
        }

        // Subtle resize grip arc on hover
        if self.pointer.is_some_and(|pt| self.in_resize_corner(pt)) {
            self.graphics
                .line((w - 11.0, h - 5.0), (w - 5.0, h - 11.0), 1.3, p.muted);
            self.graphics
                .line((w - 7.0, h - 5.0), (w - 5.0, h - 7.0), 1.3, p.muted);
        }

        if use_content_layer {
            self.graphics
                .composite_content_layer(None, (w * 0.5, h * 0.5), press_scale, 1.0)?;
        }

        self.graphics.present()
    }

    fn draw_header(&mut self, w: f32, p: Palette) {
        let header = Rect::xywh(1.0, 1.0, w - 2.0, HEADER_H);
        self.graphics.rounded(header, 16.0, p.header);
        let title = match self.kind {
            BuiltinWidgetKind::FileBox => {
                let folder_name = self
                    .folder_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("文件夹");
                format!("文件收纳箱 · {folder_name}")
            }
            BuiltinWidgetKind::NotesTodo => {
                let done = self.todos.iter().filter(|t| t.done).count();
                format!("便签待办  {done}/{}", self.todos.len())
            }
            BuiltinWidgetKind::SysMonitor => "性能监控".to_owned(),
            BuiltinWidgetKind::MiniMedia => "音乐微件".to_owned(),
            BuiltinWidgetKind::DesktopLyrics => "桌面歌词".to_owned(),
        };
        let mut right = w - 10.0;
        let fold_r = Rect::xywh(right - 22.0, 7.0, 22.0, 20.0);
        self.graphics.rounded(fold_r, 6.0, p.well);
        self.graphics.text(
            if self.config.collapsed { "+" } else { "−" },
            fold_r,
            Font::Small,
            p.ink,
            true,
        );
        self.hits.push(HitZone {
            rect: fold_r,
            action: HitAction::ToggleFold,
        });
        right -= 26.0;

        let theme_r = Rect::xywh(right - 22.0, 7.0, 22.0, 20.0);
        self.graphics.rounded(theme_r, 6.0, p.well);
        self.graphics.rounded(
            Rect::xywh(theme_r.left + 7.0, theme_r.top + 6.0, 8.0, 8.0),
            4.0,
            p.accent,
        );
        self.hits.push(HitZone {
            rect: theme_r,
            action: HitAction::CycleTheme,
        });
        right -= 26.0;

        if !self.config.collapsed {
            match self.kind {
                BuiltinWidgetKind::FileBox => {
                    let open_r = Rect::xywh(right - 46.0, 7.0, 44.0, 20.0);
                    self.graphics.rounded(open_r, 6.0, p.well);
                    self.graphics.text("目录", open_r, Font::Small, p.ink, true);
                    self.hits.push(HitZone {
                        rect: open_r,
                        action: HitAction::FileOpenFolder,
                    });
                    right -= 50.0;
                    let ref_r = Rect::xywh(right - 42.0, 7.0, 40.0, 20.0);
                    self.graphics.rounded(ref_r, 6.0, p.well);
                    self.graphics.text("刷新", ref_r, Font::Small, p.ink, true);
                    self.hits.push(HitZone {
                        rect: ref_r,
                        action: HitAction::FileRefresh,
                    });
                    right -= 46.0;
                }
                BuiltinWidgetKind::NotesTodo => {
                    let add_r = Rect::xywh(right - 66.0, 7.0, 64.0, 20.0);
                    self.graphics.rounded(
                        add_r,
                        6.0,
                        D2D1_COLOR_F {
                            a: 0.24,
                            ..p.accent
                        },
                    );
                    self.graphics
                        .text("+ 剪贴板", add_r, Font::Small, p.ink, true);
                    self.hits.push(HitZone {
                        rect: add_r,
                        action: HitAction::TodoAddClipboard,
                    });
                    right -= 70.0;
                }
                _ => {}
            }
        }

        self.graphics.text_crisp(
            &title,
            Rect::xywh(14.0, 6.0, (right - 18.0).max(40.0), 22.0),
            Font::Ui,
            p.ink,
            false,
            p.light,
        );
    }

    fn draw_file_box(&mut self, body: Rect, p: Palette) {
        if self.folder_entries.is_empty() {
            self.graphics.text_crisp(
                "文件夹为空 · 拖入文件即可收纳",
                body,
                Font::Ui,
                p.muted,
                true,
                p.light,
            );
            return;
        }
        let cols = ((body.right - body.left) / 112.0).floor().clamp(2.0, 5.0) as usize;
        let gap = 8.0;
        let cell_w = ((body.right - body.left) - gap * (cols - 1) as f32) / cols as f32;
        let cell_h = 74.0;
        let total_rows = self.folder_entries.len().div_ceil(cols);
        let max_scroll = ((total_rows as f32 * (cell_h + gap)) - (body.bottom - body.top)).max(0.0);
        self.scroll = self.scroll.clamp(0.0, max_scroll);

        self.graphics.with_clip(body, || {
            for (idx, entry) in self.folder_entries.iter().enumerate() {
                let col = idx % cols;
                let row = idx / cols;
                let x = body.left + col as f32 * (cell_w + gap);
                let y = body.top + row as f32 * (cell_h + gap) - self.scroll;
                if y + cell_h < body.top || y > body.bottom {
                    continue;
                }
                let card = Rect::xywh(x, y, cell_w, cell_h);
                let selected = self.selected_file == Some(idx);
                let hovered = self.pointer.is_some_and(|pt| card.contains(pt.0, pt.1));
                let fill = if selected {
                    D2D1_COLOR_F {
                        a: 0.24,
                        ..p.accent
                    }
                } else if hovered {
                    D2D1_COLOR_F {
                        a: p.well.a + 0.06,
                        ..p.well
                    }
                } else {
                    p.well
                };
                self.graphics.rounded(card, 11.0, fill);
                let (badge_hex, badge_txt) = file_badge(entry);
                let icon_box = Rect::xywh(x + (cell_w - 34.0) * 0.5, y + 8.0, 34.0, 26.0);
                self.graphics.rounded(icon_box, 7.0, color(badge_hex, 0.24));
                self.graphics
                    .border(icon_box, 7.0, color(badge_hex, 0.55), false);
                self.graphics.text(
                    badge_txt,
                    icon_box,
                    Font::MicroMono,
                    color(badge_hex, 1.0),
                    true,
                );
                self.graphics.text_crisp(
                    &entry.name,
                    Rect::xywh(x + 6.0, y + 38.0, cell_w - 12.0, 18.0),
                    Font::Small,
                    p.ink,
                    true,
                    p.light,
                );
                let sub = if entry.is_dir {
                    "文件夹".to_owned()
                } else {
                    human_size(entry.size_bytes)
                };
                self.graphics.text(
                    &sub,
                    Rect::xywh(x + 6.0, y + 55.0, cell_w - 12.0, 15.0),
                    Font::MicroMono,
                    p.muted,
                    true,
                );
                self.hits.push(HitZone {
                    rect: card,
                    action: HitAction::FileSelect(idx),
                });
            }
        });
    }

    fn draw_notes_todo(&mut self, body: Rect, p: Palette) {
        if self.todos.is_empty() {
            self.graphics.text_crisp(
                "暂无待办 · 点击右上「+ 剪贴板」快速记录",
                body,
                Font::Ui,
                p.muted,
                true,
                p.light,
            );
            return;
        }
        let row_h = 36.0;
        let gap = 6.0;
        let max_scroll =
            ((self.todos.len() as f32 * (row_h + gap)) - (body.bottom - body.top)).max(0.0);
        self.scroll = self.scroll.clamp(0.0, max_scroll);
        self.graphics.with_clip(body, || {
            for (idx, item) in self.todos.iter().enumerate() {
                let y = body.top + idx as f32 * (row_h + gap) - self.scroll;
                if y + row_h < body.top || y > body.bottom {
                    continue;
                }
                let row = Rect::xywh(body.left, y, body.right - body.left, row_h);
                self.graphics.rounded(row, 10.0, p.well);
                let cx = row.left + 16.0;
                let cy = y + row_h * 0.5;
                if item.done {
                    self.graphics.rounded(
                        Rect::xywh(cx - 7.0, cy - 7.0, 14.0, 14.0),
                        7.0,
                        color(0x34D399, 0.90),
                    );
                    self.graphics
                        .symbol(Icon::Check, cx, cy, 0.55, color(0x0B101A, 1.0));
                } else {
                    self.graphics.ring((cx, cy), 6.5, 0.0, p.muted, p.muted);
                }
                let del_r = Rect::xywh(row.right - 26.0, y + 8.0, 20.0, 20.0);
                let text_r = Rect::xywh(
                    row.left + 30.0,
                    y + 6.0,
                    (del_r.left - row.left - 34.0).max(40.0),
                    24.0,
                );
                let ink = if item.done { p.muted } else { p.ink };
                self.graphics
                    .text_crisp(&item.text, text_r, Font::Ui, ink, false, p.light);
                if item.done {
                    self.graphics.line(
                        (text_r.left, cy),
                        (text_r.right.min(text_r.left + 120.0), cy),
                        1.0,
                        p.muted,
                    );
                }
                self.graphics.text("×", del_r, Font::Small, p.muted, true);
                self.hits.push(HitZone {
                    rect: Rect::xywh(row.left, y, del_r.left - row.left, row_h),
                    action: HitAction::TodoToggle(idx),
                });
                self.hits.push(HitZone {
                    rect: del_r,
                    action: HitAction::TodoDelete(idx),
                });
            }
        });
    }

    fn draw_sys_monitor(&mut self, body: Rect, p: Palette) {
        let (cpu, gpu, ram, down, up) = self
            .runtime
            .as_ref()
            .and_then(|rt| rt.lock().ok())
            .map(|s| {
                (
                    s.system.cpu_percent,
                    s.system.gpu_percent.unwrap_or(0.0),
                    s.system.memory_percent,
                    s.system.download_bps,
                    s.system.upload_bps,
                )
            })
            .unwrap_or((0.0, 0.0, 0.0, 0.0, 0.0));

        let gauge_w = (body.right - body.left) / 3.0;
        let gauge_cy = body.top + 38.0;
        let radius = 24.0;
        for (i, (label, pct, col)) in [
            ("CPU", cpu, 0x38BDF8),
            ("GPU", gpu, 0x818CF8),
            ("RAM", ram, 0x34D399),
        ]
        .into_iter()
        .enumerate()
        {
            let cx = body.left + gauge_w * (i as f32 + 0.5);
            self.graphics.ring(
                (cx, gauge_cy),
                radius,
                (pct / 100.0).clamp(0.0, 1.0),
                p.well,
                color(col, 0.95),
            );
            self.graphics.text_crisp(
                &format!("{pct:.0}%"),
                Rect::xywh(cx - 26.0, gauge_cy - 10.0, 52.0, 20.0),
                Font::Mono,
                p.ink,
                true,
                p.light,
            );
            self.graphics.text(
                label,
                Rect::xywh(cx - 24.0, gauge_cy + radius + 5.0, 48.0, 16.0),
                Font::MicroMono,
                p.muted,
                true,
            );
        }

        let net_top = gauge_cy + radius + 28.0;
        let net_box = Rect::xywh(
            body.left,
            net_top,
            body.right - body.left,
            (body.bottom - net_top).max(58.0),
        );
        self.graphics.rounded(net_box, 12.0, p.well);
        self.graphics.text_crisp(
            &format!("↓ {}", format_rate_bps(down)),
            Rect::xywh(
                net_box.left + 10.0,
                net_box.top + 6.0,
                (net_box.right - net_box.left) * 0.5 - 12.0,
                18.0,
            ),
            Font::Mono,
            color(0x38BDF8, 1.0),
            false,
            p.light,
        );
        self.graphics.text_right(
            &format!("↑ {}", format_rate_bps(up)),
            Rect::xywh(
                net_box.left + (net_box.right - net_box.left) * 0.5,
                net_box.top + 6.0,
                (net_box.right - net_box.left) * 0.5 - 10.0,
                18.0,
            ),
            Font::Mono,
            color(0x34D399, 1.0),
        );

        let spark = Rect::xywh(
            net_box.left + 10.0,
            net_box.top + 28.0,
            net_box.right - net_box.left - 20.0,
            (net_box.bottom - net_box.top - 34.0).max(20.0),
        );
        let peak = self
            .down_history
            .iter()
            .chain(self.up_history.iter())
            .copied()
            .fold(1.0_f32, f32::max);
        let step_x =
            (spark.right - spark.left) / (self.down_history.len().saturating_sub(1).max(1) as f32);
        for (hist, col) in [(&self.down_history, 0x38BDF8), (&self.up_history, 0x34D399)] {
            for i in 1..hist.len() {
                let x0 = spark.left + (i - 1) as f32 * step_x;
                let x1 = spark.left + i as f32 * step_x;
                let y0 = spark.bottom
                    - (hist[i - 1] / peak).clamp(0.0, 1.0) * (spark.bottom - spark.top);
                let y1 =
                    spark.bottom - (hist[i] / peak).clamp(0.0, 1.0) * (spark.bottom - spark.top);
                self.graphics
                    .line((x0, y0), (x1, y1), 1.4, color(col, 0.85));
            }
        }
    }

    fn draw_mini_media(&mut self, w: f32, h: f32, p: Palette) {
        let (title, lyric, playing, pos_frac) = self
            .runtime
            .as_ref()
            .and_then(|rt| rt.lock().ok())
            .map(|s| {
                let (t, a) = xz_core::clean_media_metadata(
                    &s.media.title,
                    &s.media.artist,
                    &s.media.source_app,
                );
                let key = track_key(&t, &a);
                let active_line = if s.lyrics.status == LyricsStatus::Synced
                    && s.lyrics.track_key == key
                {
                    let ms = s.interpolated_position_ms(
                        Instant::now(),
                        s.config.personalization.lyric_offset_ms,
                    );
                    active_lyric_index(&s.lyrics.lines, ms).map(|i| s.lyrics.lines[i].text.clone())
                } else {
                    None
                };
                let subtitle = active_line.unwrap_or_else(|| {
                    if !a.is_empty() {
                        a
                    } else {
                        "暂未播放媒体".to_owned()
                    }
                });
                let frac = if s.media.duration_sec > 0.0 {
                    (s.media.position_sec / s.media.duration_sec).clamp(0.0, 1.0) as f32
                } else {
                    0.0
                };
                (
                    if t.is_empty() {
                        "音乐微件".to_owned()
                    } else {
                        t
                    },
                    subtitle,
                    s.media.is_playing,
                    frac,
                )
            })
            .unwrap_or_else(|| ("音乐微件".to_owned(), "暂未播放媒体".to_owned(), false, 0.0));

        let art_size = (h - 28.0).clamp(48.0, 68.0);
        self.graphics.album(
            Rect::xywh(14.0, (h - art_size) * 0.5 - 2.0, art_size, art_size),
            12.0,
            p.well,
        );

        let ctrl_w = 96.0;
        let text_x = 14.0 + art_size + 12.0;
        let text_w = (w - text_x - ctrl_w - 14.0).max(60.0);
        self.graphics.text_crisp(
            &title,
            Rect::xywh(text_x, 14.0, text_w, 22.0),
            Font::Ui,
            p.ink,
            false,
            p.light,
        );
        self.graphics.text_crisp(
            &lyric,
            Rect::xywh(text_x, 38.0, text_w, 22.0),
            Font::Small,
            p.muted,
            false,
            p.light,
        );

        let ctrl_x = w - ctrl_w - 10.0;
        let cy = h * 0.44;
        for (i, action) in [
            HitAction::MediaPrev,
            HitAction::MediaPlayPause,
            HitAction::MediaNext,
        ]
        .into_iter()
        .enumerate()
        {
            let r = Rect::xywh(ctrl_x + i as f32 * 32.0, cy - 15.0, 28.0, 30.0);
            if i == 1 {
                self.graphics.rounded(r, 14.0, p.well);
            }
            self.graphics
                .playback_icon(i, playing, r.left + 14.0, cy, 0.82, p.ink);
            self.hits.push(HitZone { rect: r, action });
        }

        let bar = Rect::xywh(text_x, h - 14.0, (w - text_x - 16.0).max(40.0), 4.0);
        self.graphics.rounded(bar, 2.0, p.well);
        self.graphics.rounded(
            Rect::xywh(bar.left, bar.top, (bar.right - bar.left) * pos_frac, 4.0),
            2.0,
            p.accent,
        );
        if let Some((px, _)) = self.pointer {
            let frac = ((px - bar.left) / (bar.right - bar.left).max(1.0)).clamp(0.0, 1.0);
            self.hits.push(HitZone {
                rect: Rect::xywh(bar.left, bar.top - 6.0, bar.right - bar.left, 16.0),
                action: HitAction::MediaSeek(frac),
            });
        }
    }

    fn draw_desktop_lyrics(&mut self, w: f32, h: f32, p: Palette) {
        let (main_line, next_line) = self
            .runtime
            .as_ref()
            .and_then(|rt| rt.lock().ok())
            .map(|s| {
                let (t, a) = xz_core::clean_media_metadata(
                    &s.media.title,
                    &s.media.artist,
                    &s.media.source_app,
                );
                let key = track_key(&t, &a);
                if s.lyrics.status == LyricsStatus::Synced && s.lyrics.track_key == key {
                    let ms = s.interpolated_position_ms(
                        Instant::now(),
                        s.config.personalization.lyric_offset_ms,
                    );
                    if let Some(idx) = active_lyric_index(&s.lyrics.lines, ms) {
                        let cur = s.lyrics.lines[idx].text.clone();
                        let nxt = s
                            .lyrics
                            .lines
                            .get(idx + 1)
                            .map(|l| l.text.clone())
                            .unwrap_or_default();
                        return (cur, nxt);
                    }
                }
                let fallback = if t.is_empty() {
                    "XzIsland 桌面歌词 · 等待播放音乐".to_owned()
                } else if a.is_empty() {
                    t
                } else {
                    format!("{t} - {a}")
                };
                (fallback, String::new())
            })
            .unwrap_or_else(|| ("XzIsland 桌面歌词".to_owned(), String::new()));

        if next_line.is_empty() {
            self.graphics.text_crisp(
                &main_line,
                Rect::xywh(18.0, 6.0, w - 36.0, h - 12.0),
                Font::LyricHero,
                p.ink,
                true,
                p.light,
            );
        } else {
            self.graphics.text_crisp(
                &main_line,
                Rect::xywh(18.0, 8.0, w - 36.0, h * 0.56),
                Font::LyricHero,
                p.ink,
                true,
                p.light,
            );
            self.graphics.text_crisp(
                &next_line,
                Rect::xywh(18.0, h * 0.58, w - 36.0, h * 0.34),
                Font::Ui,
                p.muted,
                true,
                p.light,
            );
        }
    }
}

fn file_badge(entry: &FolderEntry) -> (u32, &'static str) {
    if entry.is_dir {
        return (0x60A5FA, "DIR");
    }
    match entry
        .extension
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "pdf" => (0xF87171, "PDF"),
        "png" | "jpg" | "jpeg" | "webp" | "svg" => (0x34D399, "IMG"),
        "xlsx" | "xls" | "csv" => (0x4ADE80, "XLS"),
        "doc" | "docx" | "md" | "txt" => (0x38BDF8, "DOC"),
        "zip" | "7z" | "rar" => (0xFBBF24, "ZIP"),
        "fig" | "psd" => (0xA78BFA, "DES"),
        "exe" | "msi" | "bat" | "ps1" => (0xFB923C, "APP"),
        "mp3" | "flac" | "wav" | "mp4" => (0xF472B6, "MED"),
        _ => (0x94A3B8, "FILE"),
    }
}

fn human_size(bytes: u64) -> String {
    if bytes >= 1_073_741_824 {
        format!("{:.1} GB", bytes as f64 / 1_073_741_824.0)
    } else if bytes >= 1_048_576 {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    } else if bytes >= 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

fn read_clipboard_for_todo() -> Option<String> {
    use windows::Win32::System::{
        DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard},
        Memory::{GlobalLock, GlobalUnlock},
    };
    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        if OpenClipboard(HWND::default()).is_err() {
            return None;
        }
        let result = (|| {
            let handle = GetClipboardData(CF_UNICODETEXT).ok()?;
            let ptr = GlobalLock(windows::Win32::Foundation::HGLOBAL(handle.0)) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while len < 512 && *ptr.add(len) != 0 {
                len += 1;
            }
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
            let _ = GlobalUnlock(windows::Win32::Foundation::HGLOBAL(handle.0));
            Some(text)
        })();
        let _ = CloseClipboard();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_builtin_widget_kinds_including_multi_instance_suffixes() {
        assert_eq!(
            BuiltinWidgetKind::parse("builtin.file_box"),
            Some(BuiltinWidgetKind::FileBox)
        );
        assert_eq!(
            BuiltinWidgetKind::parse("builtin.file_box:work"),
            Some(BuiltinWidgetKind::FileBox)
        );
        assert_eq!(
            BuiltinWidgetKind::parse("builtin.desktop_lyrics"),
            Some(BuiltinWidgetKind::DesktopLyrics)
        );
        assert_eq!(
            BuiltinWidgetKind::parse("com.xzisland.temp_dns_cleaner"),
            None
        );
    }

    #[test]
    fn grid_and_edge_snapping_aligns_to_16dp_grid_and_edges() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1032,
        };
        assert_eq!(snap_desktop_position(8, 10, (300, 200), work, true), (0, 0));
        assert_eq!(
            snap_desktop_position(1612, 825, (300, 200), work, true),
            (1620, 832)
        );
        assert_eq!(
            snap_desktop_position(103, 217, (300, 200), work, true),
            (96, 224)
        );
    }

    #[test]
    fn widget_springs_produce_lively_motion_and_converge_cleanly() {
        let mut fold = SpringChannel::new(0.0);
        fold.target = 1.0;
        fold.velocity = 2.2;

        let mut press = SpringChannel::new(100.0);
        press.value = 97.4;
        press.target = 100.0;
        press.velocity = -135.0;

        let mut hover = SpringChannel::new(0.0);
        hover.target = 1.0;

        let mut min_press = press.value;
        let mut max_fold = fold.value;
        for _ in 0..100 {
            fold.step_tuned(0.008, 400.0, 0.72);
            press.step_tuned(0.008, 480.0, 0.72);
            hover.step_tuned(0.008, 340.0, 0.82);
            min_press = min_press.min(press.value);
            max_fold = max_fold.max(fold.value);
        }
        assert!(
            min_press < 97.0,
            "press bounce should dip crisply: {min_press}"
        );
        assert!(
            max_fold > 1.0,
            "fold spring should have natural overshoot: {max_fold}"
        );
        assert!(!fold.is_moving(), "fold spring should settle within 0.8s");
        assert!(!press.is_moving(), "press spring should settle within 0.8s");
        assert!(!hover.is_moving(), "hover spring should settle within 0.8s");
    }
}
