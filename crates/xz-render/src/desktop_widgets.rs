use std::{
    cell::{Cell, RefCell},
    collections::{HashSet, VecDeque},
    path::PathBuf,
    sync::{mpsc, Arc, Mutex, OnceLock},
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
                GetAsyncKeyState, GetCapture, ReleaseCapture, SetCapture, TrackMouseEvent,
                TME_LEAVE, TRACKMOUSEEVENT, VK_BACK, VK_ESCAPE, VK_MENU,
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
        open_path_in_shell, reveal_in_explorer, sort_folder_entries, FolderEntry,
    },
    lyrics::{active_lyric_index, start_lyrics_worker, track_key},
    media::{start_media_worker, MediaController},
    shell_icons::{extract_shell_icon, IconPixels},
    system::{format_rate_bps, start_system_worker},
    MediaCommand, SharedRuntime,
};
use xz_core::{
    load_config, load_todos, load_widget_config, save_todos, save_widget_config, unix_time_ms,
    AppConfig, DockEdge, FileSortMode, FileViewMode, LyricsStatus, RuntimeSnapshot, SpringChannel,
    TodoItem, WallpaperPalette, WidgetInstanceConfig, WidgetTheme,
};

use crate::{
    backdrop::{exclude_from_capture, BackdropWorker, ScreenRect},
    context_menu::{show_liuli_context_menu, MenuItem, MenuOutcome},
    dcomp::{color, Font, Graphics, Icon},
    desktop_layer::{
        attach_desktop_owner, detach_desktop_owner, filter_windowposchanging, sync_desktop_layer,
        ForegroundDesktopWatcher, WM_SYNC_DESKTOP_LAYER,
    },
    floating_widget::WIDGET_TITLE_PREFIX,
    geometry::Rect,
    liquid_shader::LiquidGlassParams,
    liuli::resolve_liuli_surface,
    window::{ThreadContext, Timer, TimerResolution},
};

const CLASS: PCWSTR = w!("XzIsland.Native.DesktopWidget");
const HEADER_H: f32 = 34.0;
const RESIZE_ZONE: f32 = 18.0;
const GRID_STEP: i32 = 16;
const EDGE_SNAP: i32 = 12;
const WM_MOUSELEAVE: u32 = 0x02A3;
const TIMER_DESKTOP_RECHECK: usize = 11;
const TIMER_DESKTOP_GUARD: usize = 12;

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
    FileBack,
    FileToggleView,
    FileCycleSort,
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
    Escape,
    NavigateBack,
    Paint,
    Close,
}

thread_local! {
    static DW_EVENTS: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
    static DW_RESIZE_CURSOR: Cell<bool> = const { Cell::new(false) };
    static DW_LOCK_DESKTOP: Cell<bool> = const { Cell::new(true) };
}

unsafe extern "system" fn dw_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let pt = || POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    };
    let ev = match msg {
        WM_WINDOWPOSCHANGING if DW_LOCK_DESKTOP.get() => {
            filter_windowposchanging(lp);
            return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
        }
        WM_SHOWWINDOW if wp.0 == 0 && DW_LOCK_DESKTOP.get() => {
            // Reject passive hide notifications triggered during Win+D / Show Desktop.
            return LRESULT(0);
        }
        WM_SYNC_DESKTOP_LAYER => {
            if DW_LOCK_DESKTOP.get() {
                sync_desktop_layer(hwnd);
                let _ = unsafe { SetTimer(hwnd, TIMER_DESKTOP_RECHECK, 80, None) };
            }
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == TIMER_DESKTOP_RECHECK => {
            let _ = unsafe { KillTimer(hwnd, TIMER_DESKTOP_RECHECK) };
            if DW_LOCK_DESKTOP.get() {
                sync_desktop_layer(hwnd);
            }
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == TIMER_DESKTOP_GUARD => {
            if DW_LOCK_DESKTOP.get() {
                sync_desktop_layer(hwnd);
            }
            return LRESULT(0);
        }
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
        WM_XBUTTONUP if ((wp.0 >> 16) as u16) == 1 => Event::NavigateBack,
        WM_KEYDOWN if wp.0 == VK_ESCAPE.0 as usize => Event::Escape,
        WM_KEYDOWN if wp.0 == VK_BACK.0 as usize => Event::NavigateBack,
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
                top: color(0xF4F7FC, (a * 0.94).min(0.98)),
                bottom: color(0xE2E9F2, a),
                header: color(0xFFFFFF, 0.50),
                well: color(0x0F172A, 0.08),
                rim: color(0x0F172A, 0.16),
                ink: color(0x101622, 1.0),
                muted: color(0x334155, 0.96),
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
                top: color(0x141A26, (a * 0.94).min(0.98)),
                bottom: color(0x0C111A, a),
                header: color(0xFFFFFF, 0.07),
                well: color(0xFFFFFF, 0.095),
                rim: color(0xDCE8FA, 0.22),
                ink: color(0xF7F9FD, 1.0),
                muted: color(0xCFD8E6, 0.96),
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
    root_folder_path: PathBuf,
    folder_path: PathBuf,
    folder_entries: Vec<FolderEntry>,
    selected_file: Option<usize>,
    icon_req_tx: Option<mpsc::Sender<(String, PathBuf, bool)>>,
    icon_res_rx: Option<mpsc::Receiver<(String, IconPixels)>>,
    icon_inflight: HashSet<String>,
    todos: Vec<TodoItem>,
    cpu_history: VecDeque<f32>,
    gpu_history: VecDeque<f32>,
    sys_seeded: bool,
    last_refresh: Instant,
    click_through: bool,
    fold_spring: SpringChannel,
    press_spring: SpringChannel,
    hover_spring: SpringChannel,
    pos_spring_x: SpringChannel,
    pos_spring_y: SpringChannel,
    dock_spring: SpringChannel,
    dock_edge: Option<DockEdge>,
    leave_since: Option<Instant>,
    last_step: Instant,
    last_gpu_draw: Instant,
    last_live_poll: Instant,
    active_backdrop_until: Option<Instant>,
    scroll_spring: SpringChannel,
    lifecycle_spring: SpringChannel,
    closing: bool,
    smoothed_luma: f32,
    gpu_crossfading: bool,
    adaptive_luma_light: bool,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn monitor_refresh_hz(pt: POINT) -> u32 {
    unsafe {
        let monitor = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(monitor, &mut info.monitorInfo).as_bool() {
            let mut mode = DEVMODEW {
                dmSize: std::mem::size_of::<DEVMODEW>() as u16,
                ..Default::default()
            };
            if EnumDisplaySettingsW(
                PCWSTR(info.szDevice.as_ptr()),
                ENUM_CURRENT_SETTINGS,
                &mut mode,
            )
            .as_bool()
                && mode.dmDisplayFrequency > 1
            {
                return mode.dmDisplayFrequency;
            }
        }
        xz_bridges::environment::primary_monitor_refresh_hz()
    }
}

pub(crate) fn widget_frame_interval(pt: POINT) -> Duration {
    Duration::from_nanos(1_000_000_000 / u64::from(monitor_refresh_hz(pt).clamp(60, 240)))
}

pub(crate) fn snap_to_work_area_edges(
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    work_rect: RECT,
    threshold_px: i32,
    alt_held: bool,
) -> (i32, i32) {
    if alt_held {
        return (x, y);
    }
    let snap_axis = |position: i32, start: i32, end: i32| {
        let start_distance = position.abs_diff(start);
        let end_distance = position.abs_diff(end);
        if start_distance.min(end_distance) > threshold_px.max(0) as u32 {
            position
        } else if start_distance <= end_distance {
            start
        } else {
            end
        }
    };
    (
        snap_axis(x, work_rect.left, work_rect.right - w),
        snap_axis(y, work_rect.top, work_rect.bottom - h),
    )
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
    let lock_desktop = kind != BuiltinWidgetKind::DesktopLyrics || !config.always_on_top;
    DW_LOCK_DESKTOP.set(lock_desktop);
    let mut ex_style = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP;
    if !lock_desktop {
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

    let root_folder_path = default_file_box_dir(&config);
    let folder_path = root_folder_path.clone();
    let mut folder_entries = if kind == BuiltinWidgetKind::FileBox {
        list_folder_entries(&folder_path).unwrap_or_default()
    } else {
        Vec::new()
    };
    sort_folder_entries(&mut folder_entries, config.file_sort_mode);

    let (icon_req_tx, icon_res_rx) = if kind == BuiltinWidgetKind::FileBox {
        let (req_tx, req_rx) = mpsc::channel::<(String, PathBuf, bool)>();
        let (res_tx, res_rx) = mpsc::channel::<(String, IconPixels)>();
        let _ = std::thread::Builder::new()
            .name("xz-shell-icons".into())
            .spawn(move || {
                while let Ok((key, path, is_dir)) = req_rx.recv() {
                    if let Some(pixels) = extract_shell_icon(&path, is_dir) {
                        if res_tx.send((key, pixels)).is_err() {
                            break;
                        }
                    }
                }
            });
        (Some(req_tx), Some(res_rx))
    } else {
        (None, None)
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
    let initial_dock = detect_dock_edge(pos, phys, work);
    let initial_light = config.theme == WidgetTheme::LiquidGlassLight;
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
        root_folder_path,
        folder_path,
        folder_entries,
        selected_file: None,
        icon_req_tx,
        icon_res_rx,
        icon_inflight: HashSet::new(),
        todos,
        cpu_history: VecDeque::from(vec![0.0; 36]),
        gpu_history: VecDeque::from(vec![0.0; 36]),
        sys_seeded: false,
        last_refresh: Instant::now(),
        click_through,
        fold_spring: SpringChannel::new(initial_fold),
        press_spring: SpringChannel::new(100.0),
        hover_spring: SpringChannel::new(0.0),
        pos_spring_x: SpringChannel::new(pos.x as f32),
        pos_spring_y: SpringChannel::new(pos.y as f32),
        dock_spring: SpringChannel::new(0.0),
        dock_edge: initial_dock,
        leave_since: None,
        last_step: Instant::now(),
        last_gpu_draw: Instant::now(),
        last_live_poll: Instant::now(),
        active_backdrop_until: None,
        scroll_spring: SpringChannel::new(0.0),
        lifecycle_spring: {
            let mut s = SpringChannel::new(0.0);
            s.target = 1.0;
            s
        },
        closing: false,
        smoothed_luma: if initial_light { 0.72 } else { 0.28 },
        gpu_crossfading: false,
        adaptive_luma_light: initial_light,
    };
    state.enqueue_missing_icons();

    state.draw()?;
    if lock_desktop {
        let _ = attach_desktop_owner(hwnd);
    }
    let _desktop_watcher = ForegroundDesktopWatcher::start(hwnd);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = SetTimer(hwnd, TIMER_DESKTOP_GUARD, 600, None);
    }
    if lock_desktop {
        sync_desktop_layer(hwnd);
    }

    let timer = Timer::new();
    let mut timer_resolution = TimerResolution::default();
    let mut last_frame = Instant::now();
    let tick = Duration::from_millis(u64::from(kind.tick_ms()));
    let mut next_tick = last_frame + tick;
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
            let raw_events = DW_EVENTS.with_borrow_mut(std::mem::take);
            let had = !raw_events.is_empty();
            // Coalesce consecutive mouse moves so high-polling-rate mice never stutter drag frames.
            let mut events = Vec::with_capacity(raw_events.len());
            for ev in raw_events {
                if matches!(ev, Event::Move(_)) && matches!(events.last(), Some(Event::Move(_))) {
                    *events.last_mut().unwrap() = ev;
                } else {
                    events.push(ev);
                }
            }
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
        let now = Instant::now();
        if now >= next_tick {
            next_tick = now + tick;
            dirty |= state.refresh_data();
            if state
                .status
                .as_ref()
                .is_some_and(|(_, until)| now >= *until)
            {
                state.status = None;
                dirty = true;
            }
        }
        if state.drain_icons() {
            dirty = true;
        }
        state.check_auto_dock();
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
        let live_backdrop_eligible = state.can_capture
            && state.config.theme != WidgetTheme::PureBlackGlass
            && state.dock_spring.value < 0.72;
        let now = Instant::now();
        if live_backdrop_eligible && state.drag.as_ref().is_some_and(|d| d.moved) {
            state.active_backdrop_until = Some(now + Duration::from_millis(450));
        }
        let backdrop_active =
            live_backdrop_eligible && state.active_backdrop_until.is_some_and(|until| now < until);
        let was_active =
            state.animated() || state.drag.is_some() || state.gpu_crossfading || backdrop_active;
        let frame_interval = if was_active {
            widget_frame_interval(state.pos)
        } else {
            Duration::ZERO
        };
        let poll_due =
            backdrop_active || state.last_live_poll.elapsed() >= Duration::from_millis(65);
        if !dirty && live_backdrop_eligible && poll_due && now - last_frame >= frame_interval {
            state.last_live_poll = now;
            let (w_dp, h_dp) = state.visible_dp();
            let sc = state.scale();
            let phys = ((w_dp * sc).ceil() as i32, (h_dp * sc).ceil() as i32);
            let win_pos = state.effective_window_pos(phys);
            let widget_rect = [win_pos.x, win_pos.y, win_pos.x + phys.0, win_pos.y + phys.1];
            if state.graphics.poll_gpu_backdrop(widget_rect) {
                dirty = true;
                state.active_backdrop_until = Some(now + Duration::from_millis(450));
            }
        }
        if now - last_frame >= frame_interval {
            if state.animated() {
                if state.step_springs(now) {
                    let _ = state.sync_window_rect();
                }
                dirty = true;
            } else {
                state.last_step = now;
            }
            if dirty || state.gpu_crossfading {
                state.draw()?;
                dirty = false;
                last_frame = now;
            } else if was_active {
                last_frame = now;
            }
            if state.closing && state.lifecycle_spring.value <= 0.04 {
                state.persist();
                let _ = unsafe { DestroyWindow(hwnd) };
                return Ok(());
            }
        }
        let high_rate = state.animated()
            || state.drag.is_some()
            || state.gpu_crossfading
            || live_backdrop_eligible
                && state.active_backdrop_until.is_some_and(|until| now < until);
        let wait = if high_rate {
            let interval = if was_active {
                frame_interval
            } else {
                widget_frame_interval(state.pos)
            };
            interval.saturating_sub(last_frame.elapsed())
        } else if state.leave_since.is_some() {
            Duration::from_millis(60)
        } else if live_backdrop_eligible {
            Duration::from_millis(65)
        } else if state.can_capture || !state.icon_inflight.is_empty() {
            Duration::from_millis(240)
        } else {
            Duration::MAX
        };
        timer_resolution.set_active(high_rate);
        timer.wait(
            wait.min(next_tick.saturating_duration_since(Instant::now())),
            high_rate,
        )?;
    }
}

impl DesktopWidgetState {
    fn scale(&self) -> f32 {
        self.dpi as f32 / 96.0
    }

    fn animated(&self) -> bool {
        self.closing
            || self.lifecycle_spring.is_moving()
            || self.fold_spring.is_moving()
            || self.press_spring.is_moving()
            || self.hover_spring.is_moving()
            || self.pos_spring_x.is_moving()
            || self.pos_spring_y.is_moving()
            || self.dock_spring.is_moving()
            || self.scroll_spring.is_moving()
    }

    fn step_springs(&mut self, now: Instant) -> bool {
        let dt = now
            .saturating_duration_since(self.last_step)
            .as_secs_f32()
            .clamp(0.001, 0.04);
        self.last_step = now;
        let was_geom = self.fold_spring.is_moving()
            || self.pos_spring_x.is_moving()
            || self.pos_spring_y.is_moving()
            || self.dock_spring.is_moving();
        if self.app_cfg.personalization.enable_liquid_motion {
            let (l_stiff, l_damp) = if self.closing {
                (520.0, 0.92)
            } else {
                (420.0, 0.74)
            };
            self.lifecycle_spring.step_tuned(dt, l_stiff, l_damp);
            self.fold_spring.step_tuned(dt, 400.0, 0.72);
            self.press_spring.step_tuned(dt, 480.0, 0.72);
            self.hover_spring.step_tuned(dt, 340.0, 0.82);
            self.pos_spring_x.step_tuned(dt, 420.0, 0.78);
            self.pos_spring_y.step_tuned(dt, 420.0, 0.78);
            self.dock_spring.step_tuned(dt, 380.0, 0.76);
            self.scroll_spring.step_tuned(dt, 280.0, 0.84);
        } else {
            self.lifecycle_spring = SpringChannel::new(self.lifecycle_spring.target);
            self.fold_spring = SpringChannel::new(self.fold_spring.target);
            self.press_spring = SpringChannel::new(100.0);
            self.hover_spring = SpringChannel::new(self.hover_spring.target);
            self.pos_spring_x = SpringChannel::new(self.pos_spring_x.target);
            self.pos_spring_y = SpringChannel::new(self.pos_spring_y.target);
            self.dock_spring = SpringChannel::new(self.dock_spring.target);
            self.scroll_spring = SpringChannel::new(self.scroll_spring.target);
        }
        self.scroll = self.scroll_spring.value;
        if self.drag.is_none()
            && (was_geom || self.pos_spring_x.is_moving() || self.pos_spring_y.is_moving())
        {
            self.pos = POINT {
                x: self.pos_spring_x.value.round() as i32,
                y: self.pos_spring_y.value.round() as i32,
            };
        }
        was_geom
            || self.fold_spring.is_moving()
            || self.pos_spring_x.is_moving()
            || self.pos_spring_y.is_moving()
            || self.dock_spring.is_moving()
    }

    fn enqueue_missing_icons(&mut self) {
        let Some(tx) = &self.icon_req_tx else {
            return;
        };
        for entry in &self.folder_entries {
            let key = entry.path.to_string_lossy().into_owned();
            if self.graphics.has_cached_icon(&key) || self.icon_inflight.contains(&key) {
                continue;
            }
            self.icon_inflight.insert(key.clone());
            let _ = tx.send((key, entry.path.clone(), entry.is_dir));
        }
    }

    fn drain_icons(&mut self) -> bool {
        let Some(rx) = &self.icon_res_rx else {
            return false;
        };
        let mut uploaded = false;
        for _ in 0..16 {
            let Ok((key, pixels)) = rx.try_recv() else {
                break;
            };
            self.icon_inflight.remove(&key);
            if self
                .graphics
                .cache_icon_bgra(key, pixels.width, pixels.height, &pixels.bgra)
            {
                uploaded = true;
            }
        }
        uploaded
    }

    fn check_auto_dock(&mut self) {
        if !self.config.auto_dock_edge
            || self.config.collapsed
            || self.kind == BuiltinWidgetKind::DesktopLyrics
            || self.drag.is_some()
        {
            if self.dock_spring.target > 0.0 {
                self.dock_spring.target = 0.0;
                self.last_step = Instant::now();
            }
            return;
        }
        if self.pointer.is_some() {
            self.leave_since = None;
            if self.dock_spring.target > 0.0 {
                self.dock_spring.target = 0.0;
                self.last_step = Instant::now();
            }
        } else if let (Some(edge), Some(since)) = (self.dock_edge, self.leave_since) {
            if since.elapsed() >= Duration::from_millis(450)
                && matches!(edge, DockEdge::Left | DockEdge::Right | DockEdge::Top)
            {
                if self.dock_spring.target < 1.0 {
                    self.dock_spring.target = 1.0;
                    self.last_step = Instant::now();
                }
                self.leave_since = None;
            }
        }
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
        let base_w = (210.0 + (self.size_dp.0 - 210.0) * t).clamp(180.0, max_w + 12.0);
        let base_h = ((HEADER_H + 4.0) + (self.size_dp.1 - (HEADER_H + 4.0)) * t)
            .clamp(HEADER_H + 4.0, max_h + 12.0);
        let dock_t = self.dock_spring.value.clamp(0.0, 1.0);
        if dock_t > 0.005 {
            match self.dock_edge {
                Some(DockEdge::Left | DockEdge::Right) => {
                    let w = base_w + (12.0 - base_w) * dock_t;
                    let h = base_h + (88.0 - base_h) * dock_t;
                    return (w.max(12.0), h.max(64.0));
                }
                Some(DockEdge::Top) => {
                    let w = base_w + (120.0 - base_w) * dock_t;
                    let h = base_h + (12.0 - base_h) * dock_t;
                    return (w.max(88.0), h.max(12.0));
                }
                _ => {}
            }
        }
        (base_w, base_h)
    }

    fn effective_window_pos(&self, phys: (i32, i32)) -> POINT {
        let dock_t = self.dock_spring.value.clamp(0.0, 1.0);
        if dock_t > 0.005 && matches!(self.dock_edge, Some(DockEdge::Right)) {
            let sc = self.scale();
            let full_w = (self.size_dp.0 * sc).ceil() as i32;
            let right_edge = self.pos.x + full_w;
            return POINT {
                x: right_edge - phys.0,
                y: self.pos.y,
            };
        }
        self.pos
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
        let pt = self.effective_window_pos(phys);
        unsafe {
            SetWindowPos(
                self.hwnd,
                None,
                pt.x,
                pt.y,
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
        self.config.dock_edge = self.dock_edge;
        if self.kind == BuiltinWidgetKind::FileBox {
            self.config.folder_path = Some(self.root_folder_path.to_string_lossy().into_owned());
        }
        let _ = save_widget_config(&self.config);
    }

    fn set_status(&mut self, msg: impl Into<String>) {
        self.status = Some((msg.into(), Instant::now() + Duration::from_secs(3)));
    }

    fn refresh_data(&mut self) -> bool {
        let config = load_config();
        let mut changed = self.app_cfg != config;
        self.app_cfg = config;
        if let Some(next_palette) = xz_bridges::wallpaper::sample_wallpaper_if_changed(
            self.wallpaper_palette.wallpaper_stamp,
        ) {
            self.wallpaper_palette = next_palette;
            changed = true;
        }
        match self.kind {
            BuiltinWidgetKind::FileBox => {
                if let Ok(mut entries) = list_folder_entries(&self.folder_path) {
                    sort_folder_entries(&mut entries, self.config.file_sort_mode);
                    if self.folder_entries != entries {
                        self.folder_entries = entries;
                        self.enqueue_missing_icons();
                        changed = true;
                    }
                }
            }
            BuiltinWidgetKind::NotesTodo => {
                let todos = load_todos();
                changed |= self.todos != todos;
                self.todos = todos;
            }
            BuiltinWidgetKind::SysMonitor => {
                if let Some(rt) = &self.runtime {
                    if let Ok(s) = rt.lock() {
                        let cpu = s.system.cpu_percent.clamp(0.0, 100.0);
                        let gpu = s.system.gpu_percent.unwrap_or(0.0).clamp(0.0, 100.0);
                        if !self.sys_seeded {
                            self.cpu_history = VecDeque::from(vec![cpu; 36]);
                            self.gpu_history = VecDeque::from(vec![gpu; 36]);
                            self.sys_seeded = true;
                        } else {
                            self.cpu_history.pop_front();
                            self.cpu_history.push_back(cpu);
                            self.gpu_history.pop_front();
                            self.gpu_history.push_back(gpu);
                        }
                        changed = true;
                    }
                }
            }
            BuiltinWidgetKind::DesktopLyrics => {
                changed = true;
                if self.last_refresh.elapsed() >= Duration::from_secs(1) {
                    self.last_refresh = Instant::now();
                    let locked = load_config().personalization.desktop_lyrics_locked;
                    if locked != self.click_through {
                        self.set_click_through(locked);
                    }
                }
            }
            BuiltinWidgetKind::MiniMedia => changed = true,
        }
        changed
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
            Event::Close => {
                if !self.app_cfg.personalization.enable_liquid_motion || self.closing {
                    return Ok(false);
                }
                self.closing = true;
                self.lifecycle_spring.target = 0.0;
                self.last_step = Instant::now();
                self.graphics.release_gpu_backdrop();
                return Ok(true);
            }
            Event::Paint => {}
            Event::Move(pt) => {
                let sc = self.scale();
                let local = (pt.x as f32 / sc, pt.y as f32 / sc);
                self.pointer = Some(local);
                self.hover_spring.target = 1.0;
                self.leave_since = None;
                if self.dock_spring.target > 0.0 {
                    self.dock_spring.target = 0.0;
                    self.last_step = Instant::now();
                }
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
                                let (work, dpi) = work_area_for(cur);
                                let (w_dp, h_dp) = self.visible_dp();
                                let phys = ((w_dp * sc).ceil() as i32, (h_dp * sc).ceil() as i32);
                                let nx = (origin_pos.x + dx)
                                    .clamp(work.left, (work.right - phys.0).max(work.left));
                                let ny = (origin_pos.y + dy)
                                    .clamp(work.top, (work.bottom - phys.1).max(work.top));
                                let (nx, ny) = snap_to_work_area_edges(
                                    nx,
                                    ny,
                                    phys.0,
                                    phys.1,
                                    work,
                                    (16.0 * dpi as f32 / 96.0).round() as i32,
                                    unsafe { GetAsyncKeyState(VK_MENU.0 as i32) } < 0,
                                );
                                self.pos = POINT { x: nx, y: ny };
                                self.pos_spring_x = SpringChannel::new(nx as f32);
                                self.pos_spring_y = SpringChannel::new(ny as f32);
                                self.press_spring = SpringChannel::new(100.0);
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
                self.leave_since = Some(Instant::now());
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
                if self
                    .drag
                    .as_ref()
                    .is_some_and(|drag| drag.moved && !drag.resizing)
                {
                    self.handle_event(Event::Move(pt))?;
                }
                unsafe {
                    if GetCapture() == self.hwnd {
                        let _ = ReleaseCapture();
                    }
                }
                // Strictly require a paired local Down before firing clicks so dismissing a
                // context menu or dragging in from outside can never accidentally click a button.
                let Some(drag) = self.drag.take() else {
                    return Ok(true);
                };
                if drag.moved {
                    if !drag.resizing {
                        let (work, _) = work_area_for(self.pos);
                        let (w_dp, h_dp) = self.visible_dp();
                        let sc = self.scale();
                        let phys = ((w_dp * sc).ceil() as i32, (h_dp * sc).ceil() as i32);
                        let (sx, sy) = if self.config.grid_snap
                            && unsafe { GetAsyncKeyState(VK_MENU.0 as i32) } >= 0
                        {
                            snap_desktop_position(self.pos.x, self.pos.y, phys, work, true)
                        } else {
                            (self.pos.x, self.pos.y)
                        };
                        self.pos_spring_x.value = self.pos.x as f32;
                        self.pos_spring_x.target = sx as f32;
                        self.pos_spring_y.value = self.pos.y as f32;
                        self.pos_spring_y.target = sy as f32;
                        self.pos = POINT { x: sx, y: sy };
                        self.dock_edge = detect_dock_edge(self.pos, phys, work);
                        self.last_step = Instant::now();
                    }
                    self.persist();
                } else {
                    let sc = self.scale();
                    let local = (pt.x as f32 / sc, pt.y as f32 / sc);
                    self.handle_click(local)?;
                }
            }
            Event::Escape => {
                if self.selected_file.is_some() {
                    self.selected_file = None;
                } else if self.kind == BuiltinWidgetKind::FileBox
                    && self.folder_path != self.root_folder_path
                {
                    self.navigate_parent_dir();
                }
            }
            Event::NavigateBack => {
                if self.kind == BuiltinWidgetKind::FileBox
                    && self.folder_path != self.root_folder_path
                {
                    self.navigate_parent_dir();
                }
            }
            Event::Double(pt) => {
                let sc = self.scale();
                let local = (pt.x as f32 / sc, pt.y as f32 / sc);
                if local.1 <= HEADER_H
                    && self.kind != BuiltinWidgetKind::DesktopLyrics
                    && self.hit_at(local).is_none()
                {
                    self.set_collapsed(!self.config.collapsed);
                    self.sync_window_rect()?;
                    self.persist();
                } else if self.kind == BuiltinWidgetKind::FileBox {
                    if let Some(HitAction::FileSelect(idx)) = self.hit_at(local) {
                        if let Some(entry) = self.folder_entries.get(idx).cloned() {
                            if entry.is_dir {
                                self.folder_path = entry.path;
                                self.selected_file = None;
                                self.scroll = 0.0;
                                self.refresh_data();
                            } else {
                                let _ = open_path_in_shell(&entry.path);
                            }
                        }
                    }
                }
            }
            Event::RightUp(pt) => {
                let mut screen_pt = pt;
                if !unsafe { ClientToScreen(self.hwnd, &mut screen_pt) }.as_bool() {
                    let _ = unsafe { GetCursorPos(&mut screen_pt) };
                }
                if !self.show_context_menu_at(screen_pt)? {
                    return Ok(false);
                }
            }
            Event::Scroll(delta) => {
                self.scroll_spring.target = (self.scroll_spring.target
                    - f32::from(delta) / 120.0 * 44.0)
                    .clamp(0.0, 2400.0);
                if !self.app_cfg.personalization.enable_liquid_motion {
                    self.scroll_spring.value = self.scroll_spring.target;
                    self.scroll = self.scroll_spring.value;
                }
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
            HitAction::FileBack => {
                self.navigate_parent_dir();
            }
            HitAction::FileToggleView => {
                self.config.file_view_mode = match self.config.file_view_mode {
                    FileViewMode::Grid => FileViewMode::List,
                    FileViewMode::List => FileViewMode::Grid,
                };
                self.scroll = 0.0;
                self.persist();
            }
            HitAction::FileCycleSort => {
                self.config.file_sort_mode = match self.config.file_sort_mode {
                    FileSortMode::Name => FileSortMode::Modified,
                    FileSortMode::Modified => FileSortMode::Kind,
                    FileSortMode::Kind => FileSortMode::Name,
                };
                sort_folder_entries(&mut self.folder_entries, self.config.file_sort_mode);
                self.set_status(match self.config.file_sort_mode {
                    FileSortMode::Name => "排序：按名称",
                    FileSortMode::Modified => "排序：按修改时间",
                    FileSortMode::Kind => "排序：按文件类型",
                });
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

    fn navigate_parent_dir(&mut self) {
        if self.folder_path != self.root_folder_path {
            if let Some(parent) = self.folder_path.parent() {
                if parent.starts_with(&self.root_folder_path) {
                    self.folder_path = parent.to_path_buf();
                } else {
                    self.folder_path = self.root_folder_path.clone();
                }
                self.selected_file = None;
                self.scroll = 0.0;
                self.refresh_data();
            }
        }
    }

    fn show_context_menu_at(&mut self, initial_screen_pt: POINT) -> Result<bool> {
        let mut screen_pt = initial_screen_pt;
        loop {
            self.leave_since = None;
            let mut client_pt = screen_pt;
            let file_idx = if unsafe { ScreenToClient(self.hwnd, &mut client_pt) }.as_bool() {
                let sc = self.scale();
                let local = (client_pt.x as f32 / sc, client_pt.y as f32 / sc);
                match self.hit_at(local) {
                    Some(HitAction::FileSelect(i)) => Some(i),
                    _ => None,
                }
            } else {
                None
            };
            if self.kind == BuiltinWidgetKind::FileBox && file_idx != self.selected_file {
                self.selected_file = file_idx;
                let _ = self.draw();
            }

            let mut items = Vec::new();
            if let Some(idx) = file_idx {
                if let Some(entry) = self.folder_entries.get(idx) {
                    items.push(MenuItem::section(if entry.is_dir {
                        "文件夹操作"
                    } else {
                        "文件操作"
                    }));
                    items.push(MenuItem::action(
                        101,
                        if entry.is_dir {
                            format!("进入「{}」", entry.name)
                        } else {
                            format!("打开「{}」", entry.name)
                        },
                        false,
                    ));
                    items.push(MenuItem::action(102, "在资源管理器中显示", false));
                    items.push(MenuItem::action(103, "复制完整路径", false));
                    items.push(MenuItem::danger(104, "移至回收站"));
                    items.push(MenuItem::Separator);
                }
            }
            if self.kind == BuiltinWidgetKind::FileBox {
                items.push(MenuItem::section("DeskBox 文件视图"));
                items.push(MenuItem::action(
                    40,
                    match self.config.file_view_mode {
                        FileViewMode::Grid => "切换为列表视图",
                        FileViewMode::List => "切换为图标网格",
                    },
                    false,
                ));
                items.push(MenuItem::action(
                    41,
                    "排序 · 按名称",
                    self.config.file_sort_mode == FileSortMode::Name,
                ));
                items.push(MenuItem::action(
                    42,
                    "排序 · 按修改时间",
                    self.config.file_sort_mode == FileSortMode::Modified,
                ));
                items.push(MenuItem::action(
                    43,
                    "排序 · 按文件类型",
                    self.config.file_sort_mode == FileSortMode::Kind,
                ));
                items.push(MenuItem::action(33, "打开当前文件夹", false));
                items.push(MenuItem::Separator);
            }
            items.push(MenuItem::section("琉璃主题"));
            for (i, theme) in WidgetTheme::ALL.into_iter().enumerate() {
                items.push(MenuItem::action(
                    10 + i,
                    theme.label(),
                    self.config.theme == theme,
                ));
            }
            items.push(MenuItem::Separator);
            if self.kind == BuiltinWidgetKind::DesktopLyrics {
                items.push(MenuItem::action(
                    30,
                    "窗口置顶（取消则驻留桌面层）",
                    self.config.always_on_top,
                ));
            } else {
                items.push(MenuItem::action(
                    36,
                    "贴屏幕边缘自动收起胶囊",
                    self.config.auto_dock_edge,
                ));
            }
            items.push(MenuItem::action(
                31,
                "16dp 松手磁吸对齐",
                self.config.grid_snap,
            ));
            items.push(MenuItem::action(
                32,
                "随主岛启动自动恢复",
                self.config.auto_start,
            ));
            if self.kind != BuiltinWidgetKind::DesktopLyrics {
                items.push(MenuItem::action(
                    34,
                    if self.config.collapsed {
                        "展开卡片"
                    } else {
                        "折叠为胶囊"
                    },
                    self.config.collapsed,
                ));
            }
            items.push(MenuItem::action(35, "恢复默认尺寸", false));
            items.push(MenuItem::Separator);
            items.push(MenuItem::danger(39, "关闭悬浮窗"));

            let light = self.config.theme == WidgetTheme::LiquidGlassLight;
            let pure_black = self.config.theme == WidgetTheme::PureBlackGlass;
            let outcome = show_liuli_context_menu(
                self.hwnd,
                screen_pt,
                &items,
                light,
                pure_black,
                &self.app_cfg,
                &self.wallpaper_palette,
            )?;
            // Discard any stale click/up messages generated while the menu owned pointer capture.
            DW_EVENTS.with_borrow_mut(Vec::clear);
            self.drag = None;
            self.leave_since = None;

            let cmd = match outcome {
                MenuOutcome::ReopenAt(next_pt) => {
                    screen_pt = next_pt;
                    continue;
                }
                MenuOutcome::Dismissed => return Ok(true),
                MenuOutcome::Selected(cmd) => cmd,
            };

            match cmd {
                10..=14 => {
                    self.config.theme = WidgetTheme::ALL[cmd - 10];
                    self.persist();
                }
                30 if self.kind == BuiltinWidgetKind::DesktopLyrics => {
                    self.config.always_on_top = !self.config.always_on_top;
                    let lock_desktop = !self.config.always_on_top;
                    DW_LOCK_DESKTOP.set(lock_desktop);
                    if self.config.always_on_top {
                        detach_desktop_owner(self.hwnd);
                        unsafe {
                            let _ = SetWindowPos(
                                self.hwnd,
                                HWND_TOPMOST,
                                0,
                                0,
                                0,
                                0,
                                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOOWNERZORDER,
                            );
                        }
                    } else {
                        let _ = attach_desktop_owner(self.hwnd);
                        sync_desktop_layer(self.hwnd);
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
                    self.dock_spring.target = 0.0;
                    self.sync_window_rect()?;
                    self.persist();
                }
                36 => {
                    self.config.auto_dock_edge = !self.config.auto_dock_edge;
                    if !self.config.auto_dock_edge {
                        self.dock_spring.target = 0.0;
                    }
                    self.persist();
                }
                39 => return Ok(false),
                40 => {
                    self.config.file_view_mode = match self.config.file_view_mode {
                        FileViewMode::Grid => FileViewMode::List,
                        FileViewMode::List => FileViewMode::Grid,
                    };
                    self.scroll = 0.0;
                    self.persist();
                }
                41..=43 => {
                    self.config.file_sort_mode = match cmd {
                        41 => FileSortMode::Name,
                        42 => FileSortMode::Modified,
                        _ => FileSortMode::Kind,
                    };
                    sort_folder_entries(&mut self.folder_entries, self.config.file_sort_mode);
                    self.persist();
                }
                101 => {
                    if let Some(e) = file_idx.and_then(|i| self.folder_entries.get(i)).cloned() {
                        if e.is_dir {
                            self.folder_path = e.path;
                            self.selected_file = None;
                            self.scroll = 0.0;
                            self.refresh_data();
                        } else {
                            let _ = open_path_in_shell(&e.path);
                        }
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
            return Ok(true);
        }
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

        let phys = ((w * sc).ceil() as i32, (h * sc).ceil() as i32);
        let win_pos = self.effective_window_pos(phys);
        let region = ScreenRect {
            x: win_pos.x,
            y: win_pos.y,
            width: phys.0,
            height: phys.1,
        };
        let is_dragging = self.drag.as_ref().is_some_and(|d| d.moved);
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

        let now_draw = Instant::now();
        let gpu_dt = now_draw
            .saturating_duration_since(self.last_gpu_draw)
            .as_secs_f32()
            .clamp(0.001, 0.1);
        self.last_gpu_draw = now_draw;

        let dock_t = self.dock_spring.value.clamp(0.0, 1.0);
        // Real-time GPU HLSL physical liquid glass (DXGI Desktop Duplication + resident GPU
        // wallpaper fallback): stays live while visible so unfocused/background window changes
        // refract accurately at the widget's true position, and releases capture when hidden.
        let want_live = self.can_capture && !is_pure_black && dock_t < 0.72;
        if !want_live {
            self.graphics.release_gpu_backdrop();
        }
        let gpu_drawn = if !is_pure_black {
            let blur_sigma = ((gp.liuli_blur_strength - 4.0) / 32.0 * 4.8 + 1.8).clamp(1.6, 7.2);
            let is_liquid_theme = matches!(
                self.config.theme,
                WidgetTheme::LiquidGlassDark | WidgetTheme::LiquidGlassLight
            );
            // 依据实时桌面亮度自适应补足 Obsidian Glass / Frost Mist 护眼底膜，彻底改善液态玻璃文字可读性
            let (mut tint_r, mut tint_g, mut tint_b) = (
                liuli.acrylic_tint.r,
                liuli.acrylic_tint.g,
                liuli.acrylic_tint.b,
            );
            let mut tint_a = if is_liquid_theme {
                (liuli.acrylic_tint.a * 0.44).clamp(0.14, 0.28)
            } else {
                (liuli.acrylic_tint.a * 0.36).clamp(0.05, 0.18)
            };
            if is_liquid_theme {
                if !p.light && self.smoothed_luma > 0.44 {
                    let boost = ((self.smoothed_luma - 0.44) / 0.48).clamp(0.0, 1.0);
                    let mix = boost * 0.55;
                    tint_r = tint_r * (1.0 - mix) + 0.055 * mix;
                    tint_g = tint_g * (1.0 - mix) + 0.075 * mix;
                    tint_b = tint_b * (1.0 - mix) + 0.118 * mix;
                    tint_a = (tint_a + boost * 0.22).clamp(0.14, 0.46);
                } else if p.light && self.smoothed_luma < 0.54 {
                    let boost = ((0.54 - self.smoothed_luma) / 0.54).clamp(0.0, 1.0);
                    let mix = boost * 0.55;
                    tint_r = tint_r * (1.0 - mix) + 0.955 * mix;
                    tint_g = tint_g * (1.0 - mix) + 0.969 * mix;
                    tint_b = tint_b * (1.0 - mix) + 0.988 * mix;
                    tint_a = (tint_a + boost * 0.24).clamp(0.18, 0.54);
                }
            }
            let ptr_px = self
                .pointer
                .map(|(px, py)| [px * sc, py * sc])
                .unwrap_or([0.0, 0.0]);
            let params = LiquidGlassParams {
                bounds_px: [0.0, 0.0, w * sc, h * sc],
                widget_screen_pos_px: [win_pos.x, win_pos.y],
                dpi_scale: sc,
                corner_radius_px: radius * sc,
                ear_radius_px: 0.0,
                shape_mode: 0,
                top_offset_px: 0.0,
                blur_strength: blur_sigma,
                saturation: gp.liuli_saturation.clamp(1.12, 2.05),
                ior: 1.48,
                dispersion: 0.15,
                bezel_width_dp: 9.5,
                tint_rgba: [tint_r, tint_g, tint_b, tint_a],
                rim_top_rgba: [
                    rim_top.r,
                    rim_top.g,
                    rim_top.b,
                    (rim_top.a * 0.65).clamp(0.0, 0.46),
                ],
                rim_bottom_rgba: [
                    liuli.rim_bottom.r,
                    liuli.rim_bottom.g,
                    liuli.rim_bottom.b,
                    (liuli.rim_bottom.a * 0.60).clamp(0.0, 0.34),
                ],
                // Zero-margin desktop widget HWND: disable external shadow so rounded corners
                // stay strictly Alpha=0 transparent with no clipped gray rectangular corners.
                shadow_alpha: 0.0,
                adaptive_light: 0.56,
                pointer_px: ptr_px,
                glint_strength: if self.pointer.is_some() { 0.22 } else { 0.0 },
                live_blend: 1.0,
                ..LiquidGlassParams::default()
            };
            let widget_rect = [win_pos.x, win_pos.y, win_pos.x + phys.0, win_pos.y + phys.1];
            if let Some(fb) =
                self.graphics
                    .render_gpu_liquid_glass(widget_rect, want_live, gpu_dt, params)
            {
                self.last_live_poll = now_draw;
                self.gpu_crossfading = fb.live_blend > 0.01 && fb.live_blend < 0.99;
                self.smoothed_luma += (fb.luminance - self.smoothed_luma) * 0.28;
                // Hysteresis over smoothed GPU luminance prevents text flicker across edges.
                if fb.luminance > 0.58 {
                    self.adaptive_luma_light = true;
                } else if fb.luminance < 0.42 {
                    self.adaptive_luma_light = false;
                }
                true
            } else {
                self.gpu_crossfading = false;
                false
            }
        } else {
            self.gpu_crossfading = false;
            false
        };

        // Keep CPU fallback worker asleep whenever GPU HLSL liquid glass is active.
        if gpu_drawn {
            self.backdrop.configure_liuli(
                None,
                gp.liuli_blur_strength,
                gp.liuli_saturation,
                false,
                true,
            );
            self.graphics.begin_over_gpu();
        } else {
            if !is_dragging {
                self.backdrop.configure_liuli(
                    self.can_capture.then_some(region),
                    gp.liuli_blur_strength,
                    gp.liuli_saturation,
                    self.animated(),
                    true,
                );
            }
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
            self.graphics.begin();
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
                0.0,
            );
        }
        let use_content_layer =
            (press_scale - 1.0).abs() > 0.0015 && self.graphics.begin_content_layer()?;

        if dock_t > 0.72 {
            // Sleek docked edge pill indicator (DeskBox edge auto-hide).
            let bar = if w < h {
                Rect::xywh(
                    (w - 4.0) * 0.5,
                    (h - 32.0).max(8.0) * 0.5,
                    4.0,
                    32.0_f32.min(h - 12.0),
                )
            } else {
                Rect::xywh(
                    (w - 36.0).max(8.0) * 0.5,
                    (h - 4.0) * 0.5,
                    36.0_f32.min(w - 12.0),
                    4.0,
                )
            };
            self.graphics.rounded(
                bar,
                2.0,
                D2D1_COLOR_F {
                    a: 0.72,
                    ..p.accent
                },
            );
            return self.graphics.present();
        }

        match self.kind {
            BuiltinWidgetKind::DesktopLyrics => self.draw_desktop_lyrics(w, h, p),
            BuiltinWidgetKind::MiniMedia if fold_t > 0.85 => self.draw_mini_media(w, h, p),
            _ => {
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
                // Draw header last so toolbar buttons always sit above scrolled body content
                // in both visual z-order and reverse hit-test precedence.
                self.draw_header(w, p);
            }
        }

        if let Some((msg, _)) = &self.status {
            let toast = Rect::xywh(12.0, h - 24.0, w - 24.0, 18.0);
            self.graphics.rounded(toast, 6.0, color(0x0B101A, 0.72));
            self.graphics
                .text_crisp(msg, toast, Font::Small, color(0x60DDB0, 1.0), true, false);
        } else if let Some(hint) = self.hover_hint() {
            let bar = Rect::xywh(12.0, h - 22.0, w - 24.0, 17.0);
            self.graphics.rounded(
                bar,
                6.0,
                color(
                    if p.light { 0xF8FAFC } else { 0x0B101A },
                    if p.light { 0.80 } else { 0.68 },
                ),
            );
            self.graphics
                .text_crisp(&hint, bar, Font::Small, p.ink, true, p.light);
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

        let life = self.lifecycle_spring.value.clamp(0.0, 1.04);
        let vis_alpha = life.clamp(0.0, 1.0);
        let vis_scale = 0.90 + 0.10 * life;
        self.graphics.set_visual_presence(
            vis_alpha,
            vis_scale,
            (phys.0 as f32 * 0.5, phys.1 as f32 * 0.5),
        );

        self.graphics.present()
    }

    fn hover_hint(&self) -> Option<String> {
        let pt = self.pointer?;
        if self.drag.is_some() || self.config.collapsed {
            return None;
        }
        match self.hit_at(pt)? {
            HitAction::FileSelect(idx) => {
                let entry = self.folder_entries.get(idx)?;
                if self.config.file_view_mode == FileViewMode::Grid
                    && truncate_label(&entry.name, 14) != entry.name
                {
                    let size_tag = if entry.is_dir {
                        "文件夹".to_owned()
                    } else {
                        human_size(entry.size_bytes)
                    };
                    Some(format!("{}  ·  {size_tag}", entry.name))
                } else {
                    None
                }
            }
            HitAction::FileBack => Some("返回上一级目录（支持 Backspace / 鼠标侧键）".into()),
            HitAction::FileToggleView => Some("切换图标网格 / 紧凑列表视图".into()),
            HitAction::FileCycleSort => Some("切换排序：名称 / 修改时间 / 文件类型".into()),
            HitAction::FileRefresh => Some("刷新当前目录内容".into()),
            HitAction::FileOpenFolder => Some("在 Windows 资源管理器中打开当前目录".into()),
            HitAction::CycleTheme => Some("切换悬浮窗琉璃主题".into()),
            HitAction::ToggleFold => Some("折叠为胶囊 / 展开卡片".into()),
            _ => None,
        }
    }

    fn draw_header(&mut self, w: f32, p: Palette) {
        // DeskBox-inspired ultra-clean translucent header with subtle bottom hairline.
        let header = Rect::xywh(1.0, 1.0, w - 2.0, HEADER_H);
        self.graphics.rounded(
            header,
            16.0,
            D2D1_COLOR_F {
                a: if p.light { 0.06 } else { 0.045 },
                ..p.header
            },
        );
        self.graphics.line(
            (12.0, HEADER_H),
            (w - 12.0, HEADER_H),
            1.0,
            D2D1_COLOR_F {
                a: if p.light { 0.08 } else { 0.09 },
                ..p.ink
            },
        );
        let in_subdir =
            self.kind == BuiltinWidgetKind::FileBox && self.folder_path != self.root_folder_path;
        let mut left_x = 14.0;
        if in_subdir {
            let back_r = Rect::xywh(10.0, 7.0, 24.0, 20.0);
            self.graphics.rounded(back_r, 6.0, p.well);
            self.graphics.text("←", back_r, Font::Small, p.ink, true);
            self.hits.push(HitZone {
                rect: back_r,
                action: HitAction::FileBack,
            });
            left_x = 38.0;
        }
        let title = match self.kind {
            BuiltinWidgetKind::FileBox => {
                let folder_name = self
                    .folder_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("文件夹");
                if in_subdir {
                    format!("{folder_name}  ({} 项)", self.folder_entries.len())
                } else {
                    format!("{folder_name}  ·  {} 项", self.folder_entries.len())
                }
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
                    let open_r = Rect::xywh(right - 34.0, 7.0, 32.0, 20.0);
                    self.graphics.rounded(open_r, 6.0, p.well);
                    self.graphics.text("打开", open_r, Font::Small, p.ink, true);
                    self.hits.push(HitZone {
                        rect: open_r,
                        action: HitAction::FileOpenFolder,
                    });
                    right -= 38.0;

                    let sort_label = match self.config.file_sort_mode {
                        FileSortMode::Name => "名称",
                        FileSortMode::Modified => "时间",
                        FileSortMode::Kind => "类型",
                    };
                    let sort_r = Rect::xywh(right - 36.0, 7.0, 34.0, 20.0);
                    self.graphics.rounded(sort_r, 6.0, p.well);
                    self.graphics
                        .text(sort_label, sort_r, Font::Small, p.ink, true);
                    self.hits.push(HitZone {
                        rect: sort_r,
                        action: HitAction::FileCycleSort,
                    });
                    right -= 40.0;

                    let view_label = match self.config.file_view_mode {
                        FileViewMode::Grid => "列表",
                        FileViewMode::List => "网格",
                    };
                    let view_r = Rect::xywh(right - 36.0, 7.0, 34.0, 20.0);
                    self.graphics.rounded(view_r, 6.0, p.well);
                    self.graphics
                        .text(view_label, view_r, Font::Small, p.ink, true);
                    self.hits.push(HitZone {
                        rect: view_r,
                        action: HitAction::FileToggleView,
                    });
                    right -= 40.0;

                    let ref_r = Rect::xywh(right - 24.0, 7.0, 22.0, 20.0);
                    self.graphics.rounded(ref_r, 6.0, p.well);
                    self.graphics.text("↻", ref_r, Font::Small, p.ink, true);
                    self.hits.push(HitZone {
                        rect: ref_r,
                        action: HitAction::FileRefresh,
                    });
                    right -= 28.0;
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
            Rect::xywh(left_x, 6.0, (right - left_x - 4.0).max(40.0), 22.0),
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
        match self.config.file_view_mode {
            FileViewMode::List => self.draw_file_box_list(body, p),
            FileViewMode::Grid => self.draw_file_box_grid(body, p),
        }
    }

    /// DeskBox-inspired clean icon grid: real crisp Windows Shell icons & image thumbnails centered
    /// directly over the silky Liuli glass (zero clunky box badges), with subtle hover highlight.
    fn draw_file_box_grid(&mut self, body: Rect, p: Palette) {
        let cols = ((body.right - body.left) / 86.0).floor().clamp(2.0, 6.0) as usize;
        let gap = 6.0;
        let cell_w = ((body.right - body.left) - gap * (cols - 1) as f32) / cols as f32;
        let cell_h = 84.0;
        let total_rows = self.folder_entries.len().div_ceil(cols);
        let max_scroll = ((total_rows as f32 * (cell_h + gap)) - (body.bottom - body.top)).max(0.0);
        self.scroll_spring.target = self.scroll_spring.target.clamp(0.0, max_scroll);
        self.scroll = self.scroll_spring.value.clamp(0.0, max_scroll);
        let fade_top = (self.scroll / 20.0).clamp(0.0, 1.0) * 20.0;
        let fade_bottom = ((max_scroll - self.scroll) / 20.0).clamp(0.0, 1.0) * 20.0;

        self.graphics
            .with_vertical_fade_clip(body, fade_top, fade_bottom, || {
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
                    let hovered = self
                        .pointer
                        .is_some_and(|pt| body.contains(pt.0, pt.1) && card.contains(pt.0, pt.1));
                    if selected {
                        self.graphics.rounded(
                            card,
                            10.0,
                            D2D1_COLOR_F {
                                a: 0.22,
                                ..p.accent
                            },
                        );
                        self.graphics.border(
                            card,
                            10.0,
                            D2D1_COLOR_F {
                                a: 0.55,
                                ..p.accent
                            },
                            false,
                        );
                    } else if hovered {
                        self.graphics.rounded(
                            card,
                            10.0,
                            D2D1_COLOR_F {
                                a: if p.light { 0.10 } else { 0.11 },
                                ..p.ink
                            },
                        );
                    }

                    let icon_size = 40.0;
                    let icon_rect = Rect::xywh(
                        x + (cell_w - icon_size) * 0.5,
                        y + (if hovered { 6.0 } else { 8.0 }),
                        icon_size,
                        icon_size,
                    );
                    let key = entry.path.to_string_lossy();
                    let is_img = is_image_ext(entry.extension.as_deref());
                    let drawn = self.graphics.draw_cached_icon(
                        &key,
                        icon_rect,
                        if is_img { 8.0 } else { 0.0 },
                    );
                    if !drawn {
                        let (badge_hex, badge_txt) = file_badge(entry);
                        self.graphics
                            .rounded(icon_rect, 9.0, color(badge_hex, 0.22));
                        self.graphics.text(
                            badge_txt,
                            icon_rect,
                            Font::MicroMono,
                            color(badge_hex, 1.0),
                            true,
                        );
                    }

                    let display_name = truncate_label(&entry.name, 14);
                    self.graphics.text_crisp(
                        &display_name,
                        Rect::xywh(x + 3.0, y + 51.0, cell_w - 6.0, 28.0),
                        Font::Small,
                        p.ink,
                        true,
                        p.light,
                    );
                    if let Some(hit_rect) = intersect_rect(card, body) {
                        self.hits.push(HitZone {
                            rect: hit_rect,
                            action: HitAction::FileSelect(idx),
                        });
                    }
                }
            });
    }

    /// DeskBox compact list view with real 20dp system icons and right-aligned tabular file sizes.
    fn draw_file_box_list(&mut self, body: Rect, p: Palette) {
        let row_h = 30.0;
        let gap = 4.0;
        let max_scroll = ((self.folder_entries.len() as f32 * (row_h + gap))
            - (body.bottom - body.top))
            .max(0.0);
        self.scroll_spring.target = self.scroll_spring.target.clamp(0.0, max_scroll);
        self.scroll = self.scroll_spring.value.clamp(0.0, max_scroll);
        let fade_top = (self.scroll / 18.0).clamp(0.0, 1.0) * 18.0;
        let fade_bottom = ((max_scroll - self.scroll) / 18.0).clamp(0.0, 1.0) * 18.0;

        self.graphics
            .with_vertical_fade_clip(body, fade_top, fade_bottom, || {
                for (idx, entry) in self.folder_entries.iter().enumerate() {
                    let y = body.top + idx as f32 * (row_h + gap) - self.scroll;
                    if y + row_h < body.top || y > body.bottom {
                        continue;
                    }
                    let row = Rect::xywh(body.left, y, body.right - body.left, row_h);
                    let selected = self.selected_file == Some(idx);
                    let hovered = self
                        .pointer
                        .is_some_and(|pt| body.contains(pt.0, pt.1) && row.contains(pt.0, pt.1));
                    if selected {
                        self.graphics.rounded(
                            row,
                            8.0,
                            D2D1_COLOR_F {
                                a: 0.22,
                                ..p.accent
                            },
                        );
                    } else if hovered {
                        self.graphics.rounded(
                            row,
                            8.0,
                            D2D1_COLOR_F {
                                a: if p.light { 0.09 } else { 0.10 },
                                ..p.ink
                            },
                        );
                    }

                    let icon_rect = Rect::xywh(row.left + 8.0, y + 5.0, 20.0, 20.0);
                    let key = entry.path.to_string_lossy();
                    let is_img = is_image_ext(entry.extension.as_deref());
                    if !self.graphics.draw_cached_icon(
                        &key,
                        icon_rect,
                        if is_img { 4.0 } else { 0.0 },
                    ) {
                        let (badge_hex, badge_txt) = file_badge(entry);
                        self.graphics
                            .rounded(icon_rect, 4.0, color(badge_hex, 0.24));
                        self.graphics.text(
                            badge_txt,
                            icon_rect,
                            Font::MicroMono,
                            color(badge_hex, 1.0),
                            true,
                        );
                    }

                    let meta_w = 64.0;
                    self.graphics.text_crisp(
                        &entry.name,
                        Rect::xywh(
                            row.left + 34.0,
                            y + 5.0,
                            (row.right - row.left - 38.0 - meta_w).max(40.0),
                            20.0,
                        ),
                        Font::Small,
                        p.ink,
                        false,
                        p.light,
                    );
                    let sub = if entry.is_dir {
                        "文件夹".to_owned()
                    } else {
                        human_size(entry.size_bytes)
                    };
                    self.graphics.text(
                        &sub,
                        Rect::xywh(row.right - meta_w - 6.0, y + 6.0, meta_w, 18.0),
                        Font::MicroMono,
                        p.muted,
                        true,
                    );
                    if let Some(hit_rect) = intersect_rect(row, body) {
                        self.hits.push(HitZone {
                            rect: hit_rect,
                            action: HitAction::FileSelect(idx),
                        });
                    }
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
        self.scroll_spring.target = self.scroll_spring.target.clamp(0.0, max_scroll);
        self.scroll = self.scroll_spring.value.clamp(0.0, max_scroll);
        let fade_top = (self.scroll / 18.0).clamp(0.0, 1.0) * 18.0;
        let fade_bottom = ((max_scroll - self.scroll) / 18.0).clamp(0.0, 1.0) * 18.0;
        self.graphics
            .with_vertical_fade_clip(body, fade_top, fade_bottom, || {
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
                    if let Some(toggle_rect) =
                        intersect_rect(Rect::xywh(row.left, y, del_r.left - row.left, row_h), body)
                    {
                        self.hits.push(HitZone {
                            rect: toggle_rect,
                            action: HitAction::TodoToggle(idx),
                        });
                    }
                    if let Some(del_hit) = intersect_rect(del_r, body) {
                        self.hits.push(HitZone {
                            rect: del_hit,
                            action: HitAction::TodoDelete(idx),
                        });
                    }
                }
            });
    }

    /// Option B (Minimal Telemetry Waveform) — Synchronized desktop SysMonitor widget:
    /// Zero nested boxes, monochrome-restrained inline CPU/GPU header, smooth Catmull-Rom
    /// dual-line waveform, integrated RAM bar, 1px hairline divider, I/O throughput, and
    /// borderless 2.4G/BT wireless peripheral battery list.
    fn draw_sys_monitor(&mut self, body: Rect, p: Palette) {
        let (
            cpu,
            cpu_ghz,
            gpu_opt,
            gpu_vram,
            ram,
            ram_used,
            ram_total,
            down,
            up,
            disk_r,
            disk_w,
            peripherals,
        ) = self
            .runtime
            .as_ref()
            .and_then(|rt| rt.lock().ok())
            .map(|s| {
                (
                    s.system.cpu_percent.clamp(0.0, 100.0),
                    s.system.cpu_freq_ghz,
                    s.system.gpu_percent.map(|g| g.clamp(0.0, 100.0)),
                    s.system.gpu_vram_used_gb,
                    s.system.memory_percent.clamp(0.0, 100.0),
                    s.system.memory_used_gb,
                    s.system.memory_total_gb,
                    s.system.download_bps,
                    s.system.upload_bps,
                    s.system.disk_read_bps,
                    s.system.disk_write_bps,
                    s.peripheral_batteries.clone(),
                )
            })
            .unwrap_or((
                0.0,
                0.0,
                None,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                Vec::new(),
            ));

        if !self.sys_seeded {
            let g0 = gpu_opt.unwrap_or(0.0);
            self.cpu_history = VecDeque::from(vec![cpu; 36]);
            self.gpu_history = VecDeque::from(vec![g0; 36]);
            self.sys_seeded = true;
        }

        let light = p.light;
        let ink_primary = p.ink;
        let ink_secondary = p.muted;
        let hairline = D2D1_COLOR_F {
            a: if light { 0.12 } else { 0.09 },
            ..ink_primary
        };
        let track_bg = D2D1_COLOR_F {
            a: if light { 0.13 } else { 0.10 },
            ..ink_primary
        };
        let pill_bg = D2D1_COLOR_F {
            a: if light { 0.08 } else { 0.09 },
            ..ink_primary
        };
        let load_accent = |pct: f32, primary: bool| -> D2D1_COLOR_F {
            if pct >= 94.0 {
                color(if light { 0xDC2626 } else { 0xF87171 }, 0.96)
            } else if pct >= 85.0 {
                color(if light { 0xD97706 } else { 0xFBBF24 }, 0.94)
            } else if primary {
                if light {
                    color(0x111827, 0.90)
                } else {
                    color(0xF1F5FF, 0.92)
                }
            } else if light {
                color(0x475569, 0.64)
            } else {
                color(0xB4BED6, 0.68)
            }
        };

        let left = body.left + 2.0;
        let right = body.right - 2.0;
        let body_w = (right - left).max(120.0);
        let body_h = (body.bottom - body.top).max(120.0);
        let has_gpu = gpu_opt.is_some();
        let gpu = gpu_opt.unwrap_or(0.0);
        let cpu_stroke = load_accent(cpu, true);
        let gpu_stroke = load_accent(gpu, false);

        // 1. Top inline header: "• CPU 24% 4.2G   • GPU 18% 3.4G"
        let hdr_y = body.top;
        let hdr_cy = hdr_y + 10.0;
        self.graphics
            .fill_circle(left + 3.5, hdr_cy, 2.5, cpu_stroke);
        self.graphics.text_crisp(
            &format!("CPU {cpu:.0}%"),
            Rect::xywh(left + 10.0, hdr_y, 64.0, 19.0),
            Font::BoldMono,
            if cpu >= 85.0 { cpu_stroke } else { ink_primary },
            false,
            light,
        );
        if cpu_ghz > 0.05 && body_w >= 250.0 {
            self.graphics.text(
                &format!("{cpu_ghz:.1}G"),
                Rect::xywh(left + 74.0, hdr_y + 1.0, 40.0, 18.0),
                Font::MicroMono,
                ink_secondary,
                false,
            );
        }

        let gpu_x = left + body_w * 0.50;
        self.graphics
            .fill_circle(gpu_x + 3.5, hdr_cy, 2.5, gpu_stroke);
        let gpu_str = if has_gpu {
            format!("GPU {gpu:.0}%")
        } else {
            "GPU --".to_owned()
        };
        self.graphics.text_crisp(
            &gpu_str,
            Rect::xywh(gpu_x + 10.0, hdr_y, 66.0, 19.0),
            Font::BoldMono,
            if has_gpu && gpu >= 85.0 {
                gpu_stroke
            } else {
                ink_primary
            },
            false,
            light,
        );
        if gpu_vram > 0.05 && body_w >= 260.0 {
            self.graphics.text_right(
                &format!("{gpu_vram:.1}G"),
                Rect::xywh(right - 44.0, hdr_y + 1.0, 44.0, 18.0),
                Font::MicroMono,
                ink_secondary,
            );
        }

        // Compute responsive footer heights
        let show_disk = body_h >= 210.0;
        let io_h = if show_disk { 38.0 } else { 19.0 };
        let show_periph = !peripherals.is_empty() && body_h >= 186.0;
        let periph_rows = if show_periph {
            peripherals.len().min(if body_h >= 246.0 { 2 } else { 1 })
        } else {
            0
        };
        let periph_h = if periph_rows > 0 {
            periph_rows as f32 * 22.0 + 8.0
        } else {
            0.0
        };
        let ram_h = 20.0;
        let footer_h = ram_h + 12.0 + io_h + periph_h;

        // 2. Smooth dual-line waveform (zero inner box)
        let wave_top = hdr_y + 26.0;
        let wave_h = (body_h - 26.0 - footer_h - 8.0).clamp(36.0, 96.0);
        let wave_rect = Rect::xywh(left, wave_top, body_w, wave_h);
        let mid_y = (wave_rect.top + wave_rect.bottom) * 0.5;
        self.graphics.line(
            (wave_rect.left, mid_y),
            (wave_rect.right, mid_y),
            0.6,
            D2D1_COLOR_F {
                a: hairline.a * 0.48,
                ..hairline
            },
        );
        self.graphics.line(
            (wave_rect.left, wave_rect.bottom - 0.5),
            (wave_rect.right, wave_rect.bottom - 0.5),
            0.75,
            hairline,
        );
        let cpu_vec: Vec<f32> = self.cpu_history.iter().copied().collect();
        let gpu_vec: Vec<f32> = self.gpu_history.iter().copied().collect();
        let peak = cpu_vec
            .iter()
            .chain(gpu_vec.iter())
            .copied()
            .fold(32.0_f32, |acc, v| acc.max(v * 1.28))
            .min(100.0);
        if has_gpu {
            self.graphics.sparkline_smooth_area(
                wave_rect,
                &gpu_vec,
                peak,
                gpu_stroke,
                1.3,
                if light { 0.10 } else { 0.11 },
            );
        }
        self.graphics.sparkline_smooth_area(
            wave_rect,
            &cpu_vec,
            peak,
            cpu_stroke,
            1.75,
            if light { 0.16 } else { 0.19 },
        );
        if let Some(&last_cpu) = cpu_vec.last() {
            let pad_y = 1.25;
            let usable_h = (wave_rect.bottom - wave_rect.top - pad_y * 2.0).max(1.0);
            let ny = (wave_rect.bottom - pad_y) - (last_cpu / peak).clamp(0.0, 1.0) * usable_h;
            self.graphics
                .fill_circle(wave_rect.right - 1.0, ny, 2.1, cpu_stroke);
        }

        // 3. Integrated RAM slim bar
        let ram_y = wave_rect.bottom + 8.0;
        let ram_fill = load_accent(ram, true);
        let ram_label_w = 34.0;
        let ram_val = if ram_total > 0.1 && body_w >= 250.0 {
            format!("{ram:.0}% · {ram_used:.1}/{ram_total:.0}G")
        } else {
            format!("{ram:.0}% · {ram_used:.1}G")
        };
        let ram_val_w = (body_w * 0.42).clamp(76.0, 114.0);
        self.graphics.text(
            "RAM",
            Rect::xywh(left, ram_y, ram_label_w, 18.0),
            Font::MicroMono,
            ink_secondary,
            false,
        );
        self.graphics.text_right(
            &ram_val,
            Rect::xywh(right - ram_val_w, ram_y, ram_val_w, 18.0),
            Font::MicroMono,
            if ram >= 85.0 { ram_fill } else { ink_secondary },
        );
        let bar_x = left + ram_label_w + 6.0;
        let bar_w = (right - ram_val_w - 8.0 - bar_x).max(28.0);
        let bar_y = ram_y + 7.0;
        self.graphics
            .rounded(Rect::xywh(bar_x, bar_y, bar_w, 4.0), 2.0, track_bg);
        let fill_w = (bar_w * (ram / 100.0)).clamp(0.0, bar_w);
        if fill_w >= 2.0 {
            self.graphics
                .rounded(Rect::xywh(bar_x, bar_y, fill_w, 4.0), 2.0, ram_fill);
        }

        // 4. 1px horizontal hairline divider + I/O readouts
        let div_y = ram_y + ram_h + 4.0;
        self.graphics
            .line((left, div_y), (right, div_y), 0.8, hairline);

        let io_y = div_y + 6.0;
        let io_lbl_w = 32.0;
        let io_col_w = ((body_w - io_lbl_w - 6.0) * 0.5).max(52.0);
        self.graphics.text(
            "网络",
            Rect::xywh(left, io_y, io_lbl_w, 18.0),
            Font::Small,
            ink_secondary,
            false,
        );
        self.graphics.text_right(
            &format!("↓ {}", format_rate_bps(down)),
            Rect::xywh(left + io_lbl_w, io_y + 1.0, io_col_w, 17.0),
            Font::MicroMono,
            ink_primary,
        );
        self.graphics.text_right(
            &format!("↑ {}", format_rate_bps(up)),
            Rect::xywh(left + io_lbl_w + io_col_w + 6.0, io_y + 1.0, io_col_w, 17.0),
            Font::MicroMono,
            ink_secondary,
        );
        if show_disk {
            let dy = io_y + 19.0;
            self.graphics.text(
                "磁盘",
                Rect::xywh(left, dy, io_lbl_w, 18.0),
                Font::Small,
                ink_secondary,
                false,
            );
            self.graphics.text_right(
                &format!("R {}", format_rate_bps(disk_r)),
                Rect::xywh(left + io_lbl_w, dy + 1.0, io_col_w, 17.0),
                Font::MicroMono,
                ink_primary,
            );
            self.graphics.text_right(
                &format!("W {}", format_rate_bps(disk_w)),
                Rect::xywh(left + io_lbl_w + io_col_w + 6.0, dy + 1.0, io_col_w, 17.0),
                Font::MicroMono,
                ink_secondary,
            );
        }

        // 5. Borderless wireless peripheral battery rows (2.4G / BT / USB)
        if periph_rows > 0 {
            let p_top = io_y + io_h + 6.0;
            for (i, dev) in peripherals.iter().take(periph_rows).enumerate() {
                let ry = p_top + i as f32 * 22.0;
                let cy = ry + 10.0;
                let is_charging = dev.charging == xz_core::ChargingState::Charging;
                let low = dev.battery_percent <= 20;
                let dev_col = if low {
                    color(if light { 0xDC2626 } else { 0xF87171 }, 0.96)
                } else if is_charging {
                    color(if light { 0x059669 } else { 0x34D399 }, 0.95)
                } else if light {
                    color(0x1E293B, 0.78)
                } else {
                    color(0xD6DDF0, 0.84)
                };
                self.graphics.peripheral_icon(
                    dev.kind,
                    left + 8.0,
                    cy,
                    0.74,
                    if low || is_charging {
                        dev_col
                    } else {
                        ink_secondary
                    },
                );
                let pct_w = 32.0;
                let pbar_w = if body_w >= 240.0 { 32.0 } else { 22.0 };
                let pbar_x = right - pct_w - pbar_w - 6.0;
                self.graphics
                    .rounded(Rect::xywh(pbar_x, cy - 2.0, pbar_w, 4.0), 2.0, track_bg);
                let bw = (pbar_w * (f32::from(dev.battery_percent) / 100.0)).clamp(0.0, pbar_w);
                if bw >= 2.0 {
                    self.graphics
                        .rounded(Rect::xywh(pbar_x, cy - 2.0, bw, 4.0), 2.0, dev_col);
                }
                if is_charging {
                    self.graphics.charging_bolt(pbar_x - 8.0, cy, 0.65, dev_col);
                }
                self.graphics.text_right(
                    &format!("{}%", dev.battery_percent),
                    Rect::xywh(right - pct_w, ry + 1.0, pct_w, 18.0),
                    Font::MicroMono,
                    if low || is_charging {
                        dev_col
                    } else {
                        ink_primary
                    },
                );
                let tag = match dev.transport {
                    xz_core::PeripheralTransport::Wireless24G => "2.4G",
                    xz_core::PeripheralTransport::Bluetooth => "BT",
                    xz_core::PeripheralTransport::Wired => "USB",
                };
                let tag_w = if tag.len() >= 4 { 28.0 } else { 20.0 };
                let right_lim = if is_charging {
                    pbar_x - 14.0
                } else {
                    pbar_x - 6.0
                };
                let name_x = left + 20.0;
                let max_name_w = (right_lim - name_x - tag_w - 4.0).max(32.0);
                let short = truncate_label(&dev.name, ((max_name_w / 7.2) as usize).clamp(5, 14));
                self.graphics.text(
                    &short,
                    Rect::xywh(name_x, ry + 1.0, max_name_w, 18.0),
                    Font::Small,
                    ink_primary,
                    false,
                );
                let est_w = (short.chars().count() as f32 * 7.2).min(max_name_w);
                let tag_x = (name_x + est_w + 4.0).min(right_lim - tag_w);
                if tag_x >= name_x + 18.0 {
                    let pill = Rect::xywh(tag_x, cy - 7.0, tag_w, 14.0);
                    self.graphics.rounded(pill, 4.0, pill_bg);
                    self.graphics
                        .text(tag, pill, Font::MicroMono, ink_secondary, true);
                }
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

fn detect_dock_edge(pos: POINT, size: (i32, i32), work: RECT) -> Option<DockEdge> {
    const EDGE_THRESHOLD: i32 = 18;
    if (pos.x - work.left).abs() <= EDGE_THRESHOLD {
        Some(DockEdge::Left)
    } else if (work.right - (pos.x + size.0)).abs() <= EDGE_THRESHOLD {
        Some(DockEdge::Right)
    } else if (pos.y - work.top).abs() <= EDGE_THRESHOLD {
        Some(DockEdge::Top)
    } else {
        None
    }
}

fn is_image_ext(ext: Option<&str>) -> bool {
    ext.is_some_and(|e| {
        matches!(
            e.to_ascii_lowercase().as_str(),
            "png" | "jpg" | "jpeg" | "webp" | "bmp" | "ico" | "gif"
        )
    })
}

fn intersect_rect(a: Rect, b: Rect) -> Option<Rect> {
    let left = a.left.max(b.left);
    let top = a.top.max(b.top);
    let right = a.right.min(b.right);
    let bottom = a.bottom.min(b.bottom);
    (right > left && bottom > top).then_some(Rect {
        left,
        top,
        right,
        bottom,
    })
}

fn truncate_label(name: &str, max_units: usize) -> String {
    let mut out = String::new();
    let mut units = 0usize;
    for ch in name.chars() {
        let w = if ch.is_ascii() { 1 } else { 2 };
        if units + w > max_units {
            out.push('…');
            break;
        }
        units += w;
        out.push(ch);
    }
    out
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
    fn magnetic_snapping_uses_all_work_area_edges_and_respects_alt() {
        let work = RECT {
            left: -1920,
            top: 40,
            right: 0,
            bottom: 1080,
        };
        let snap = |x, y, alt| snap_to_work_area_edges(x, y, 300, 200, work, 16, alt);

        assert_eq!(snap(-1904, 54, false), (-1920, 40));
        assert_eq!(snap(-310, 891, false), (-300, 880));
        assert_eq!(snap(-1903, 57, false), (-1903, 57));
        assert_eq!(snap(-1904, 54, true), (-1904, 54));
        assert_eq!(snap(-310, 891, true), (-310, 891));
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

    #[test]
    fn dock_edge_detection_and_label_truncation_behave_accurately() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        assert_eq!(
            detect_dock_edge(POINT { x: 4, y: 120 }, (320, 260), work),
            Some(DockEdge::Left)
        );
        assert_eq!(
            detect_dock_edge(POINT { x: 1598, y: 120 }, (320, 260), work),
            Some(DockEdge::Right)
        );
        assert_eq!(
            detect_dock_edge(POINT { x: 600, y: 6 }, (320, 260), work),
            Some(DockEdge::Top)
        );
        assert_eq!(
            detect_dock_edge(POINT { x: 600, y: 300 }, (320, 260), work),
            None
        );
        assert_eq!(truncate_label("notes.md", 14), "notes.md");
        assert!(truncate_label("一个非常非常长的中文测试文档名称.docx", 14).ends_with('…'));
    }

    #[test]
    fn scrolled_file_box_hits_never_overlap_header_buttons() {
        let body = Rect::xywh(12.0, HEADER_H + 8.0, 360.0, 220.0);
        // Simulate a top-row icon scrolled 36dp upward so its unclipped card overlaps header (y=7..27).
        let scrolled_card = Rect::xywh(12.0, body.top - 36.0, 84.0, 84.0);
        let clipped = intersect_rect(scrolled_card, body)
            .expect("partially visible scrolled card should keep its in-viewport hit slice");
        assert_eq!(clipped.top, body.top);
        assert!(
            !clipped.contains(50.0, 17.0),
            "clipped file hit must never cover header toolbar row (y=17)"
        );
        assert!(
            clipped.contains(50.0, body.top + 8.0),
            "visible lower portion of scrolled card must remain clickable"
        );
        let fully_above = Rect::xywh(12.0, body.top - 90.0, 84.0, 84.0);
        assert!(intersect_rect(fully_above, body).is_none());
    }
}
