use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet, VecDeque},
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
            HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI},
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
    system::{apply_audio_command, format_rate_bps, start_system_worker},
    weather::{load_cached_weather, WeatherSnapshot},
    AudioCommand, MediaCommand, SharedRuntime,
};
use xz_core::{
    current_clock_datetime, load_config, load_todos, load_widget_config, save_todos,
    save_widget_config, unix_time_ms, AppConfig, DockEdge, FileSortMode, FileViewMode,
    LyricsStatus, RuntimeSnapshot, SpringChannel, TodoItem, WallpaperPalette, WidgetGridSpan,
    WidgetInstanceConfig, WidgetTheme,
};

use crate::{
    backdrop::{exclude_from_capture, BackdropWorker, ScreenRect},
    context_menu::{show_liuli_context_menu, MenuItem, MenuOutcome},
    dcomp::{color, Font, Graphics, Icon, SharedGpuCore},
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
    ClockCalendar,
    Weather,
    SunArc,
    Batteries,
    WorldClock,
    CompactStats,
    QuickControls,
    Photos,
    Notifications,
    WidgetStack,
    FocusTimer,
    Storage,
    Countdown,
    Clipboard,
    StickyNote,
    AppLauncher,
    GeminiChat,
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
            "builtin.clock_calendar" => Some(Self::ClockCalendar),
            "builtin.weather" => Some(Self::Weather),
            "builtin.sun_arc" => Some(Self::SunArc),
            "builtin.batteries" => Some(Self::Batteries),
            "builtin.world_clock" => Some(Self::WorldClock),
            "builtin.compact_stats" => Some(Self::CompactStats),
            "builtin.quick_controls" => Some(Self::QuickControls),
            "builtin.photos" => Some(Self::Photos),
            "builtin.notifications" => Some(Self::Notifications),
            "builtin.widget_stack" => Some(Self::WidgetStack),
            "builtin.focus_timer" => Some(Self::FocusTimer),
            "builtin.storage" => Some(Self::Storage),
            "builtin.countdown" => Some(Self::Countdown),
            "builtin.clipboard" => Some(Self::Clipboard),
            "builtin.sticky_note" => Some(Self::StickyNote),
            "builtin.app_launcher" => Some(Self::AppLauncher),
            "builtin.gemini_chat" => Some(Self::GeminiChat),
            _ => None,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::FileBox => "文件收纳箱",
            Self::NotesTodo => "提醒事项",
            Self::SysMonitor => "性能监控",
            Self::MiniMedia => "音乐微件",
            Self::DesktopLyrics => "桌面歌词",
            Self::ClockCalendar => "时钟日历",
            Self::Weather => "天气预报",
            Self::SunArc => "日出日落",
            Self::Batteries => "设备电量",
            Self::WorldClock => "世界时钟",
            Self::CompactStats => "紧凑系统胶囊",
            Self::QuickControls => "快捷控制",
            Self::Photos => "照片精选",
            Self::Notifications => "通知中心窗",
            Self::WidgetStack => "堆叠悬浮窗",
            Self::FocusTimer => "专注计时器",
            Self::Storage => "磁盘存储空间",
            Self::Countdown => "倒数日日程",
            Self::Clipboard => "剪贴板胶囊",
            Self::StickyNote => "液态便签",
            Self::AppLauncher => "快捷启动台",
            Self::GeminiChat => "Gemini AI",
        }
    }

    pub const ALL: [Self; 22] = [
        Self::FileBox,
        Self::NotesTodo,
        Self::SysMonitor,
        Self::MiniMedia,
        Self::DesktopLyrics,
        Self::ClockCalendar,
        Self::Weather,
        Self::SunArc,
        Self::Batteries,
        Self::WorldClock,
        Self::CompactStats,
        Self::QuickControls,
        Self::Photos,
        Self::Notifications,
        Self::WidgetStack,
        Self::FocusTimer,
        Self::Storage,
        Self::Countdown,
        Self::Clipboard,
        Self::StickyNote,
        Self::AppLauncher,
        Self::GeminiChat,
    ];

    /// 规范 iOS 网格默认比例（`U = 64dp, G = 16dp`：`1=64, 2=144, 3=224, 4=304`）。
    /// 所有常规悬浮窗默认宽度严格统一为 2 格 (`144dp`) 或 4 格 (`304dp`)，两块 2 格并排加 16dp 间距严格等于一块 4 格。
    pub const fn default_grid_span(self) -> WidgetGridSpan {
        match self {
            Self::SunArc | Self::FocusTimer | Self::Photos | Self::StickyNote => {
                WidgetGridSpan::new(2, 2)
            }
            Self::CompactStats => WidgetGridSpan::new(4, 1),
            Self::ClockCalendar
            | Self::Batteries
            | Self::WorldClock
            | Self::Storage
            | Self::AppLauncher
            | Self::MiniMedia
            | Self::Countdown
            | Self::QuickControls => WidgetGridSpan::new(4, 2),
            Self::SysMonitor
            | Self::NotesTodo
            | Self::Clipboard
            | Self::FileBox
            | Self::WidgetStack => WidgetGridSpan::new(4, 3),
            Self::Weather | Self::Notifications | Self::GeminiChat => WidgetGridSpan::new(4, 4),
            Self::DesktopLyrics => WidgetGridSpan::new(6, 1),
        }
    }

    /// 右键菜单智能精选的规范比例列表（仍支持右下角手动自由缩放）。
    pub const fn grid_presets(self) -> &'static [WidgetGridSpan] {
        const S_22_32_33: &[WidgetGridSpan] = &[
            WidgetGridSpan::new(2, 2),
            WidgetGridSpan::new(3, 2),
            WidgetGridSpan::new(3, 3),
        ];
        const S_PHOTOS: &[WidgetGridSpan] = &[
            WidgetGridSpan::new(2, 2),
            WidgetGridSpan::new(3, 3),
            WidgetGridSpan::new(4, 2),
            WidgetGridSpan::new(4, 4),
        ];
        const S_STICKY: &[WidgetGridSpan] = &[
            WidgetGridSpan::new(2, 2),
            WidgetGridSpan::new(3, 2),
            WidgetGridSpan::new(3, 3),
            WidgetGridSpan::new(4, 3),
            WidgetGridSpan::new(4, 4),
        ];
        const S_COMPACT_BAR: &[WidgetGridSpan] =
            &[WidgetGridSpan::new(3, 1), WidgetGridSpan::new(4, 1)];
        const S_MED_WIDE: &[WidgetGridSpan] = &[
            WidgetGridSpan::new(2, 2),
            WidgetGridSpan::new(3, 2),
            WidgetGridSpan::new(4, 2),
            WidgetGridSpan::new(4, 3),
        ];
        const S_CLOCK_WIDE: &[WidgetGridSpan] = &[
            WidgetGridSpan::new(3, 2),
            WidgetGridSpan::new(4, 2),
            WidgetGridSpan::new(4, 3),
        ];
        const S_MEDIA: &[WidgetGridSpan] = &[
            WidgetGridSpan::new(2, 2),
            WidgetGridSpan::new(4, 1),
            WidgetGridSpan::new(4, 2),
            WidgetGridSpan::new(4, 4),
        ];
        const S_INFO_3_4: &[WidgetGridSpan] = &[
            WidgetGridSpan::new(3, 2),
            WidgetGridSpan::new(4, 2),
            WidgetGridSpan::new(4, 3),
            WidgetGridSpan::new(4, 4),
        ];
        const S_LIST_CARD: &[WidgetGridSpan] = &[
            WidgetGridSpan::new(3, 3),
            WidgetGridSpan::new(4, 2),
            WidgetGridSpan::new(4, 3),
            WidgetGridSpan::new(4, 4),
        ];
        const S_FILE_BOX: &[WidgetGridSpan] = &[
            WidgetGridSpan::new(3, 3),
            WidgetGridSpan::new(4, 3),
            WidgetGridSpan::new(4, 4),
        ];
        const S_WEATHER_STACK: &[WidgetGridSpan] = &[
            WidgetGridSpan::new(2, 2),
            WidgetGridSpan::new(4, 2),
            WidgetGridSpan::new(4, 3),
            WidgetGridSpan::new(4, 4),
        ];
        const S_NOTIF: &[WidgetGridSpan] = &[
            WidgetGridSpan::new(4, 2),
            WidgetGridSpan::new(4, 3),
            WidgetGridSpan::new(4, 4),
        ];
        const S_AI: &[WidgetGridSpan] = &[WidgetGridSpan::new(4, 3), WidgetGridSpan::new(4, 4)];
        const S_LYRICS: &[WidgetGridSpan] = &[
            WidgetGridSpan::new(4, 1),
            WidgetGridSpan::new(6, 1),
            WidgetGridSpan::new(8, 1),
            WidgetGridSpan::new(6, 2),
        ];
        match self {
            Self::SunArc | Self::FocusTimer => S_22_32_33,
            Self::Photos => S_PHOTOS,
            Self::StickyNote => S_STICKY,
            Self::CompactStats => S_COMPACT_BAR,
            Self::QuickControls
            | Self::Batteries
            | Self::Storage
            | Self::AppLauncher
            | Self::Countdown => S_MED_WIDE,
            Self::ClockCalendar | Self::WorldClock => S_CLOCK_WIDE,
            Self::MiniMedia => S_MEDIA,
            Self::SysMonitor => S_INFO_3_4,
            Self::NotesTodo | Self::Clipboard => S_LIST_CARD,
            Self::FileBox => S_FILE_BOX,
            Self::Weather | Self::WidgetStack => S_WEATHER_STACK,
            Self::Notifications => S_NOTIF,
            Self::GeminiChat => S_AI,
            Self::DesktopLyrics => S_LYRICS,
        }
    }

    pub fn preset_menu_label(self, span: WidgetGridSpan) -> String {
        match (self, span.cols, span.rows) {
            (Self::Weather, 2, 2) => "2×2 方形天气详情".into(),
            (Self::Weather, 4, 2) => "4×2 横向逐小时预报".into(),
            (Self::Weather, 4, 3) => "4×3 紧凑多日预报".into(),
            (Self::Weather, 4, 4) => "4×4 5 日预报大卡".into(),
            (Self::MiniMedia, 2, 2) => "2×2 方形封面卡".into(),
            (Self::MiniMedia, 4, 1) => "4×1 纤细播放条".into(),
            (Self::MiniMedia, 4, 2) => "4×2 横向标准卡".into(),
            (Self::MiniMedia, 4, 4) => "4×4 大号展开卡（歌词+频谱）".into(),
            _ => span.menu_label(),
        }
    }

    pub fn default_size(self) -> (f32, f32) {
        self.default_grid_span().size_dp()
    }

    pub fn min_max_size(self) -> ((f32, f32), (f32, f32)) {
        match self {
            Self::FileBox => ((224.0, 144.0), (640.0, 520.0)),
            Self::NotesTodo => ((224.0, 144.0), (520.0, 520.0)),
            Self::SysMonitor => ((224.0, 144.0), (520.0, 400.0)),
            Self::MiniMedia => ((144.0, 64.0), (520.0, 440.0)),
            Self::DesktopLyrics => ((304.0, 58.0), (1080.0, 168.0)),
            Self::ClockCalendar => ((224.0, 140.0), (520.0, 352.0)),
            Self::Weather => ((144.0, 144.0), (520.0, 440.0)),
            Self::SunArc => ((140.0, 140.0), (352.0, 352.0)),
            Self::Batteries => ((144.0, 140.0), (520.0, 352.0)),
            Self::WorldClock => ((224.0, 136.0), (520.0, 352.0)),
            Self::CompactStats => ((224.0, 52.0), (520.0, 96.0)),
            Self::QuickControls => ((144.0, 140.0), (460.0, 352.0)),
            Self::Photos => ((140.0, 140.0), (520.0, 520.0)),
            Self::Notifications => ((224.0, 144.0), (520.0, 640.0)),
            Self::WidgetStack => ((144.0, 144.0), (520.0, 520.0)),
            Self::FocusTimer => ((140.0, 140.0), (352.0, 352.0)),
            Self::Storage => ((144.0, 136.0), (520.0, 380.0)),
            Self::Countdown => ((144.0, 140.0), (520.0, 400.0)),
            Self::Clipboard => ((224.0, 144.0), (520.0, 520.0)),
            Self::StickyNote => ((144.0, 144.0), (520.0, 520.0)),
            Self::AppLauncher => ((144.0, 136.0), (520.0, 380.0)),
            Self::GeminiChat => ((224.0, 224.0), (540.0, 640.0)),
        }
    }

    pub fn tick_ms(self) -> u32 {
        match self {
            Self::DesktopLyrics => 33,
            Self::MiniMedia => 50,
            Self::FocusTimer => 250,
            Self::SysMonitor | Self::CompactStats | Self::Batteries | Self::QuickControls => 900,
            Self::ClockCalendar | Self::WorldClock | Self::Countdown => 1000,
            Self::Notifications | Self::WidgetStack | Self::Clipboard | Self::GeminiChat => 600,
            Self::FileBox | Self::AppLauncher => 1500,
            Self::NotesTodo | Self::Photos | Self::StickyNote => 2500,
            Self::Weather | Self::SunArc | Self::Storage => 5000,
        }
    }
}

pub fn builtin_window_title(id: &str) -> Option<String> {
    if id == crate::mac_dock::MAC_DOCK_WIDGET_ID {
        return Some(crate::mac_dock::mac_dock_window_title());
    }
    let kind = BuiltinWidgetKind::parse(id)?;
    Some(format!("{WIDGET_TITLE_PREFIX}{} [{id}]", kind.title()))
}

pub fn run_builtin_widget(id: &str) -> std::result::Result<(), String> {
    if id == crate::mac_dock::MAC_DOCK_WIDGET_ID {
        return crate::mac_dock::run_mac_dock();
    }
    let kind = BuiltinWidgetKind::parse(id).ok_or_else(|| format!("未知内置桌面悬浮窗「{id}」"))?;
    run_native(id, kind, None, None, None).map_err(|e| e.to_string())
}

pub(crate) fn run_builtin_widget_hosted(
    id: &str,
    kind: BuiltinWidgetKind,
    shared_gpu: Option<crate::widget_host::SharedGpuSlot>,
    host_services: Option<crate::widget_host::HostSharedServices>,
    on_hwnd: Option<Box<dyn FnOnce(HWND) + Send>>,
) -> std::result::Result<(), String> {
    run_native(id, kind, shared_gpu, host_services, on_hwnd).map_err(|e| e.to_string())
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
    TodoAddManual,
    TodoClearDone,
    TodoToggle(usize),
    TodoDelete(usize),
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    MediaSeek(f32),
    MediaSetVolume(f32),
    MediaToggleMute,
    MediaActivateSource,
    MediaToggleOutputs,
    MediaSelectOutput(String),
    MediaCycleSession,
    MediaCycleTier,
    MediaCycleSleepTimer,
    LyricsFontStep(f32),
    LyricsOffsetStep(i32),
    LyricsToggleDual,
    LyricsToggleTrans,
    LyricsToggleTransparent,
    LyricsCycleColor,
    LyricsToggleLock,
    LyricsClose,
    ClockToggleStyle,
    WorldClockToggleMode,
    QuickToggleMute,
    QuickToggleDnd,
    QuickLockScreen,
    QuickBrightnessStep(i32),
    QuickToggleTopmost,
    QuickOpenSettings,
    OpenTaskManager,
    PhotoPrev,
    PhotoNext,
    PhotoTogglePause,
    WeatherOpenCities,
    WeatherSearchCity,
    WeatherCycleCity(isize),
    CalendarToggleDate(i32, u8, u8),
    CalendarResetMonth,
    NotifToggleExpand(String),
    NotifRemove(String),
    NotifClearAll,
    NotifCopyOtp(String),
    NotifOpenUrl(String),
    StackSelect(usize),
    StackToggleEdit,
    StackToggleMember(String),
    StackMoveMember(usize, isize),
    FocusToggleRun,
    FocusPreset(u16),
    FocusReset,
    StorageOpenDrive(String),
    CountdownAdd,
    CountdownDelete(String),
    ClipboardCopy(String),
    ClipboardTogglePin(String),
    ClipboardClear,
    StickyNoteEdit,
    StickyNoteCycleColor,
    LauncherOpen(String),
    AiCompose,
    AiSend,
    AiStop,
    AiClear,
    AiCycleModel,
    AiCopyMessage(String),
}

impl HitAction {
    fn same_control(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::MediaSeek(_), Self::MediaSeek(_))
            | (Self::MediaSetVolume(_), Self::MediaSetVolume(_)) => true,
            (Self::FileSelect(a), Self::FileSelect(b))
            | (Self::TodoToggle(a), Self::TodoToggle(b))
            | (Self::TodoDelete(a), Self::TodoDelete(b))
            | (Self::StackSelect(a), Self::StackSelect(b)) => a == b,
            (Self::MediaSelectOutput(a), Self::MediaSelectOutput(b))
            | (Self::NotifToggleExpand(a), Self::NotifToggleExpand(b))
            | (Self::NotifRemove(a), Self::NotifRemove(b))
            | (Self::NotifCopyOtp(a), Self::NotifCopyOtp(b))
            | (Self::NotifOpenUrl(a), Self::NotifOpenUrl(b))
            | (Self::StackToggleMember(a), Self::StackToggleMember(b))
            | (Self::StorageOpenDrive(a), Self::StorageOpenDrive(b))
            | (Self::CountdownDelete(a), Self::CountdownDelete(b))
            | (Self::ClipboardCopy(a), Self::ClipboardCopy(b))
            | (Self::ClipboardTogglePin(a), Self::ClipboardTogglePin(b))
            | (Self::LauncherOpen(a), Self::LauncherOpen(b))
            | (Self::AiCopyMessage(a), Self::AiCopyMessage(b)) => a == b,
            (Self::FocusPreset(a), Self::FocusPreset(b)) => a == b,
            (Self::QuickBrightnessStep(a), Self::QuickBrightnessStep(b)) => a == b,
            (Self::WeatherCycleCity(a), Self::WeatherCycleCity(b)) => a == b,
            (Self::CalendarToggleDate(y1, m1, d1), Self::CalendarToggleDate(y2, m2, d2)) => {
                (y1, m1, d1) == (y2, m2, d2)
            }
            (Self::StackMoveMember(i1, d1), Self::StackMoveMember(i2, d2)) => (i1, d1) == (i2, d2),
            (Self::LyricsFontStep(a), Self::LyricsFontStep(b)) => (a - b).abs() < 1e-3,
            (Self::LyricsOffsetStep(a), Self::LyricsOffsetStep(b)) => a == b,
            _ => std::mem::discriminant(self) == std::mem::discriminant(other),
        }
    }
}

enum IconReq {
    Path {
        key: String,
        path: PathBuf,
        is_dir: bool,
    },
    NotifApp {
        key: String,
        app_name: String,
        raw_source: String,
    },
}

enum AiStreamEvent {
    Delta(String),
    Done(String),
    Error(String),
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
    MiddleDown,
    RightUp(POINT),
    Scroll(i16),
    DropFiles(Vec<PathBuf>),
    Escape,
    RawKeyDown(u16),
    Char(u16),
    ImeComp(String),
    ImeEnd,
    Deactivate,
    NavigateBack,
    DpiChanged(u32, RECT),
    NotificationsChanged,
    ClipboardChanged,
    LyricsHotkey,
    LyricsMiddleUnlock,
    CancelCapture,
    Paint,
    Close,
}

thread_local! {
    static DW_EVENTS: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
    static DW_RESIZE_CURSOR: Cell<bool> = const { Cell::new(false) };
    static DW_LOCK_DESKTOP: Cell<bool> = const { Cell::new(true) };
    static DW_CLICK_THROUGH: Cell<bool> = const { Cell::new(false) };
    static DW_IME_ACTIVE: Cell<bool> = const { Cell::new(false) };
    static DW_IME_CARET_PX: Cell<(i32, i32)> = const { Cell::new((32, 260)) };
    static DW_AI_INPUT_RECT_PX: Cell<[i32; 4]> = const { Cell::new([0; 4]) };
}

unsafe extern "system" fn dw_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let pt = || POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    };
    let ev = match msg {
        WM_NCHITTEST if DW_CLICK_THROUGH.get() => {
            return LRESULT(HTTRANSPARENT as isize);
        }
        WM_WINDOWPOSCHANGING if DW_LOCK_DESKTOP.get() && !DW_IME_ACTIVE.get() => {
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
        WM_MOUSEACTIVATE => {
            let hit_ai_input =
                crate::ime_input::cursor_in_client_rect_px(hwnd, DW_AI_INPUT_RECT_PX.get());
            if DW_IME_ACTIVE.get() || hit_ai_input {
                if hit_ai_input {
                    DW_IME_ACTIVE.set(true);
                    crate::ime_input::force_focus_window_for_ime(hwnd);
                }
                return LRESULT(MA_ACTIVATE as isize);
            }
            return LRESULT(MA_NOACTIVATE as isize);
        }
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
        WM_MBUTTONDOWN => Event::MiddleDown,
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
        WM_DPICHANGED => {
            let new_dpi = (wp.0 & 0xFFFF) as u32;
            let suggested = if lp.0 != 0 {
                unsafe { *(lp.0 as *const RECT) }
            } else {
                RECT::default()
            };
            Event::DpiChanged(new_dpi, suggested)
        }
        WM_KEYDOWN => {
            if DW_IME_ACTIVE.get() {
                Event::RawKeyDown(wp.0 as u16)
            } else if wp.0 == VK_ESCAPE.0 as usize {
                Event::Escape
            } else if wp.0 == VK_BACK.0 as usize {
                Event::NavigateBack
            } else {
                return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
            }
        }
        WM_CHAR if DW_IME_ACTIVE.get() => Event::Char(wp.0 as u16),
        crate::ime_input::WM_IME_STARTCOMPOSITION if DW_IME_ACTIVE.get() => {
            let (cx, cy) = DW_IME_CARET_PX.get();
            crate::ime_input::position_ime_window(hwnd, cx, cy);
            return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
        }
        crate::ime_input::WM_IME_COMPOSITION if DW_IME_ACTIVE.get() => {
            let (cx, cy) = DW_IME_CARET_PX.get();
            crate::ime_input::position_ime_window(hwnd, cx, cy);
            let comp = crate::ime_input::read_ime_composition(hwnd);
            Event::ImeComp(comp)
        }
        crate::ime_input::WM_IME_ENDCOMPOSITION if DW_IME_ACTIVE.get() => Event::ImeEnd,
        WM_ACTIVATE if (wp.0 & 0xFFFF) == 0 && DW_IME_ACTIVE.get() => Event::Deactivate,
        WM_CAPTURECHANGED | WM_CANCELMODE => Event::CancelCapture,
        WM_HOTKEY_MSG if wp.0 == HOTKEY_LYRICS_LOCK as usize => Event::LyricsHotkey,
        WM_LYRICS_MIDDLE_UNLOCK => Event::LyricsMiddleUnlock,
        WM_CLOSE => Event::Close,
        _ => {
            let notif_msg = xz_bridges::notifications::notifications_changed_window_message();
            let clip_msg = xz_bridges::clipboard::clipboard_changed_window_message();
            if notif_msg != 0 && msg == notif_msg {
                Event::NotificationsChanged
            } else if clip_msg != 0 && msg == clip_msg {
                Event::ClipboardChanged
            } else {
                return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
            }
        }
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
    file_drag_idx: Option<usize>,
    moved: bool,
    sibling_rects: Vec<RECT>,
    snap_state: crate::widget_snap::MagneticSnapState,
    snap_anchors: (Option<i32>, Option<i32>),
    /// Active only during magnetic snap engagement or brief post-breakaway catch-up;
    /// stays `false` during free drag so the widget tracks the cursor 1:1 with zero lag.
    snap_chase: (bool, bool),
}

const DESKTOP_MINIMIZE_SETTLE_MS: u64 = 350;
const DESKTOP_CLEAN_STABLE_MS: u64 = 160;

fn should_freeze_desktop_backdrop(
    occluded: bool,
    cleared_at: Option<Instant>,
    now: Instant,
) -> bool {
    occluded
        || cleared_at.is_some_and(|at| {
            now.saturating_duration_since(at) < Duration::from_millis(DESKTOP_MINIMIZE_SETTLE_MS)
        })
}

struct MiniMediaFrameSnap {
    has_media: bool,
    title: String,
    artist: String,
    source_app: String,
    active_lyric: Option<String>,
    active_trans: Option<String>,
    lyrics_window: Vec<(String, Option<String>, bool)>,
    playing: bool,
    pos_sec: f64,
    dur_sec: f64,
    sessions_len: usize,
    session_idx: usize,
    spectrum: [f32; 6],
    spectrum_active: bool,
    vol_pct: u8,
    muted: bool,
    sleep_rem: Option<u32>,
}

struct LyricFxStepPayload {
    track_key: String,
    lines: Vec<xz_core::LyricLine>,
    active_idx: Option<usize>,
    pos_ms: u64,
    is_playing: bool,
}

struct DesktopLyricsFrameSnap {
    main_line: String,
    next_line: String,
    playing: bool,
    dedicated_music_playing: bool,
    line_progress: f32,
    has_synced: bool,
    active_lyric_line: Option<xz_core::LyricLine>,
    lyric_pos_ms: u64,
    audio_peak: f32,
    fx_step_payload: Option<LyricFxStepPayload>,
}

struct SysMonitorFrameSnap {
    cpu: f32,
    cpu_ghz: f32,
    gpu_opt: Option<f32>,
    gpu_vram: f32,
    ram: f32,
    ram_used: f32,
    ram_total: f32,
    down: f32,
    up: f32,
    disk_r: f32,
    disk_w: f32,
    peripherals: Vec<xz_core::PeripheralBatteryInfo>,
}

struct BatteriesFrameSnap {
    pc_bat: Option<u8>,
    pc_charging: bool,
    peripherals: Vec<xz_core::PeripheralBatteryInfo>,
}

#[derive(Default)]
enum FrameRuntimeSnapshot {
    #[default]
    Empty,
    MiniMedia(Box<MiniMediaFrameSnap>),
    DesktopLyrics(Box<DesktopLyricsFrameSnap>),
    SysMonitor(Box<SysMonitorFrameSnap>),
    Batteries(Box<BatteriesFrameSnap>),
    CompactStats {
        cpu: f32,
        gpu: f32,
        ram: f32,
        disk: f32,
    },
    QuickControls {
        muted: bool,
        vol_pct: u8,
    },
}

struct DesktopWidgetState {
    kind: BuiltinWidgetKind,
    hwnd: HWND,
    graphics: Graphics,
    backdrop: Option<BackdropWorker>,
    can_capture: bool,
    last_backdrop_seq: u64,
    app_cfg: AppConfig,
    config_file_stamp: (u64, u128),
    last_icon_cache_gen: u64,
    last_media_sig: u64,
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
    icon_req_tx: Option<mpsc::Sender<IconReq>>,
    icon_res_rx: Option<mpsc::Receiver<(String, Option<IconPixels>)>>,
    icon_inflight: HashSet<String>,
    notif_icon_resolved: HashSet<String>,
    todos: Vec<TodoItem>,
    cpu_history: VecDeque<f32>,
    gpu_history: VecDeque<f32>,
    sys_seeded: bool,
    last_refresh: Instant,
    last_env_poll: Instant,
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
    smoothed_luma_grid: [f32; 16],
    smoothed_rgb_grid: [[f32; 3]; 16],
    luma_grid_ready: bool,
    gpu_crossfading: bool,
    adaptive_luma_light: bool,
    clock_digital: bool,
    weather: WeatherSnapshot,
    weather_prev: Option<WeatherSnapshot>,
    weather_prev_city_idx: usize,
    weather_transition_spring: SpringChannel,
    weather_transition_dir: f32,
    weather_dot_spring: SpringChannel,
    weather_rx: Option<mpsc::Receiver<WeatherSnapshot>>,
    last_weather_fetch: Instant,
    photo_paths: Vec<PathBuf>,
    photo_index: usize,
    last_photo_rotate: Instant,
    // Calendar red-ball marks & smooth month scroll animation
    calendar_month_offset: i32,
    calendar_marked_dates: HashSet<String>,
    calendar_slide_spring: SpringChannel,
    // Notifications widget shared state + smooth expand/dismiss animations
    notif_items: Vec<xz_core::SharedNotificationRecord>,
    notif_revision: u64,
    notif_expanded: HashSet<String>,
    notif_expand_progress: HashMap<String, f32>,
    notif_dismiss_progress: HashMap<String, f32>,
    // Gemini AI shared state
    ai_messages: Vec<xz_core::AiChatMessage>,
    ai_revision: u64,
    ai_generating: bool,
    ai_stream_rx: Option<mpsc::Receiver<AiStreamEvent>>,
    ai_cancel: Option<Arc<std::sync::atomic::AtomicBool>>,
    ai_input: crate::ime_input::InlineTextBuffer,
    ai_input_focused: bool,
    ai_caret_dp: (f32, f32),
    // Browser CC subtitles snapshot (synced from main bridge)
    browser_cc: xz_core::BrowserCcSnapshot,
    // iOS 27 Smart Stack state & adaptive size springs
    stack_editing: bool,
    stack_slide_spring: SpringChannel,
    size_spring_w: SpringChannel,
    size_spring_h: SpringChannel,
    // macOS 27 Media & QQ Lyrics & 6 new widgets state
    media_audio_menu_open: bool,
    media_outputs: Vec<xz_core::AudioOutputDevice>,
    media_outputs_rx: Option<mpsc::Receiver<Vec<xz_core::AudioOutputDevice>>>,
    media_phase: f32,
    last_media_phase_at: Instant,
    pressed_hit: Option<HitAction>,
    media_scrub_rect: Option<Rect>,
    media_scrub_frac: Option<f32>,
    media_seek_optimistic: Option<(f32, Instant)>,
    media_vol_rect: Option<Rect>,
    media_vol_dragging: bool,
    media_vol_hud: Option<(u8, bool, Instant)>,
    quick_brightness_pct: Option<u8>,
    quick_brightness_rect: Option<Rect>,
    lyrics_locked_applied: bool,
    lyrics_hotkey_registered: bool,
    lyric_fx: crate::lyrics_fx::LyricFxState,
    lyric_fx_animating: bool,
    last_lyric_fx_step: Instant,
    focus_remaining_secs: f32,
    focus_total_secs: f32,
    focus_running: bool,
    focus_last_tick: Instant,
    disk_volumes: Vec<xz_bridges::system::DiskVolumeInfo>,
    countdowns: Vec<xz_core::CountdownEvent>,
    sticky_note: xz_core::StickyNoteDoc,
    shared_clipboard: xz_core::SharedClipboardStore,
    world_clock_analog: bool,
    photos_paused: bool,
    // Z-order occlusion freeze state for desktop-locked widgets (0ms pre/post capture checks
    // with Lag-1 clean blur double-buffering: preserves 60 FPS Wallpaper Engine dynamic
    // refraction while completely blocking any upper-window pixels from bleeding in)
    occluded_by_app: bool,
    occluded_cleared_at: Option<Instant>,
    clean_since: Option<Instant>,
    // Full-coverage occlusion sleep for desktop-locked widgets (pauses WGC & GPU draws at 0 FPS
    // when 100% hidden behind an opaque upper window or fullscreen app).
    fully_covered: bool,
    last_cover_check: Instant,
    gpu_telemetry_held: bool,
    spectrum_consumer_held: bool,
    last_clock_minute: u32,
    last_calendar_day: (i32, u8, u8),
    last_artwork_hash: u64,
    // Monotonic epoch bumped whenever foreground UI state/data changes, enabling 1:1 offscreen
    // Direct2D UI layer caching (`content_layer`) so dynamic wallpaper frames skip D2D redraws.
    ui_dirty_epoch: u64,
    last_ui_cache_sig: Option<u64>,
    ui_cache_stable_frames: u8,
    // Pre-captured per-frame snapshot from `runtime` populated strictly BEFORE `lock_gpu_frame()`
    // so rendering code inside `_gpu_frame` never acquires `runtime.lock()` (eliminating AB-BA deadlocks).
    frame_rt: FrameRuntimeSnapshot,
    // Last physical origin applied to HWND via `SetWindowPos`, avoiding redundant Win32 calls during drag.
    last_applied_pos: POINT,
}

impl Drop for DesktopWidgetState {
    fn drop(&mut self) {
        if self.gpu_telemetry_held {
            self.gpu_telemetry_held = false;
            xz_bridges::system::release_host_gpu_telemetry();
        }
        if self.spectrum_consumer_held {
            self.spectrum_consumer_held = false;
            xz_bridges::audio_spectrum::release_widget_spectrum_consumer();
        }
        self.cancel_ai_stream();
        self.unregister_lyrics_hotkey();
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub(crate) fn monitor_handle_at(pt: POINT) -> isize {
    unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST).0 as isize }
}

pub(crate) fn monitor_refresh_hz(pt: POINT) -> u32 {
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

pub(crate) fn widget_frame_interval_hz(hz: u32) -> Duration {
    Duration::from_nanos(1_000_000_000 / u64::from(hz.clamp(60, 240)))
}

pub(crate) fn backdrop_frame_interval_hz(hz: u32, max_fps: u32) -> Duration {
    let cap = max_fps.clamp(20, 120);
    Duration::from_nanos(1_000_000_000 / u64::from(hz.clamp(20, cap)))
}

#[allow(dead_code)]
pub(crate) fn widget_frame_interval(pt: POINT) -> Duration {
    widget_frame_interval_hz(monitor_refresh_hz(pt))
}

#[cfg(test)]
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

fn config_file_stamp() -> (u64, u128) {
    match std::fs::metadata(xz_core::config_path()) {
        Ok(meta) => (
            meta.len(),
            meta.modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos()),
        ),
        Err(_) => (0, 0),
    }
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

fn run_native(
    id: &str,
    kind: BuiltinWidgetKind,
    shared_gpu: Option<crate::widget_host::SharedGpuSlot>,
    host_services: Option<crate::widget_host::HostSharedServices>,
    on_hwnd: Option<Box<dyn FnOnce(HWND) + Send>>,
) -> Result<()> {
    let _thread = if matches!(
        kind,
        BuiltinWidgetKind::FileBox | BuiltinWidgetKind::WidgetStack
    ) {
        ThreadContext::enter_ole()?
    } else {
        ThreadContext::enter()?
    };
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

    let (work, mut dpi) = work_area_for(POINT {
        x: config.x.unwrap_or(0),
        y: config.y.unwrap_or(0),
    });
    let mut sc = dpi as f32 / 96.0;
    let mut phys = (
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
        BuiltinWidgetKind::ClockCalendar => (
            work.right - phys.0 - (36.0 * sc) as i32,
            work.top + (322.0 * sc) as i32,
        ),
        BuiltinWidgetKind::Weather => (
            work.right - phys.0 - (36.0 * sc) as i32,
            work.top + (68.0 * sc) as i32,
        ),
        BuiltinWidgetKind::SunArc => (
            work.right - phys.0 - (218.0 * sc) as i32,
            work.top + (382.0 * sc) as i32,
        ),
        BuiltinWidgetKind::Batteries => (
            work.right - phys.0 - (36.0 * sc) as i32,
            work.top + (570.0 * sc) as i32,
        ),
        BuiltinWidgetKind::WorldClock => (
            work.left + (36.0 * sc) as i32,
            work.top + (496.0 * sc) as i32,
        ),
        BuiltinWidgetKind::CompactStats => (
            work.right - phys.0 - (36.0 * sc) as i32,
            work.top + (14.0 * sc) as i32,
        ),
        BuiltinWidgetKind::QuickControls => (
            work.left + (36.0 * sc) as i32,
            work.top + (700.0 * sc) as i32,
        ),
        BuiltinWidgetKind::Photos => (
            work.left + (236.0 * sc) as i32,
            work.top + (500.0 * sc) as i32,
        ),
        BuiltinWidgetKind::Notifications => (
            work.right - phys.0 - (36.0 * sc) as i32,
            work.top + (68.0 * sc) as i32,
        ),
        BuiltinWidgetKind::WidgetStack => (
            work.right - phys.0 - (400.0 * sc) as i32,
            work.top + (68.0 * sc) as i32,
        ),
        BuiltinWidgetKind::FocusTimer => (
            work.left + (36.0 * sc) as i32,
            work.top + (220.0 * sc) as i32,
        ),
        BuiltinWidgetKind::Storage => (
            work.right - phys.0 - (36.0 * sc) as i32,
            work.top + (520.0 * sc) as i32,
        ),
        BuiltinWidgetKind::Countdown => (
            work.right - phys.0 - (380.0 * sc) as i32,
            work.top + (380.0 * sc) as i32,
        ),
        BuiltinWidgetKind::Clipboard => (
            work.left + (380.0 * sc) as i32,
            work.top + (380.0 * sc) as i32,
        ),
        BuiltinWidgetKind::StickyNote => (
            work.left + (420.0 * sc) as i32,
            work.top + (120.0 * sc) as i32,
        ),
        BuiltinWidgetKind::AppLauncher => (
            work.left + (36.0 * sc) as i32,
            work.bottom - phys.1 - (96.0 * sc) as i32,
        ),
        BuiltinWidgetKind::GeminiChat => (
            work.right - phys.0 - (36.0 * sc) as i32,
            work.bottom - phys.1 - (72.0 * sc) as i32,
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
    let lock_desktop = !config.always_on_top;
    DW_LOCK_DESKTOP.set(lock_desktop);
    DW_CLICK_THROUGH.set(click_through);
    let mut ex_style = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP;
    if !lock_desktop {
        ex_style |= WS_EX_TOPMOST;
    }
    if click_through {
        // Win32 requires WS_EX_LAYERED paired with WS_EX_TRANSPARENT on DirectComposition windows
        // so both left-click and right-click pass straight through to underlying apps.
        ex_style |= WS_EX_LAYERED | WS_EX_TRANSPARENT;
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
    // Calibrate immediately against the OS-assigned per-monitor DPI so the very first frame
    // never mismatches HWND bounds vs swapchain bounds (prevents right-edge clipping on open).
    let actual_dpi = unsafe { GetDpiForWindow(hwnd) };
    if actual_dpi >= 96 && actual_dpi != dpi {
        dpi = actual_dpi;
        sc = dpi as f32 / 96.0;
        phys = (
            (visible_dp.0 * sc).ceil() as i32,
            (visible_dp.1 * sc).ceil() as i32,
        );
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                None,
                pos.x,
                pos.y,
                phys.0,
                phys.1,
                SWP_NOACTIVATE | SWP_NOZORDER,
            );
        }
    }
    struct WidgetWindowGuard(HWND);
    impl Drop for WidgetWindowGuard {
        fn drop(&mut self) {
            let _ = unsafe { DestroyWindow(self.0) };
        }
    }
    // Declared BEFORE `state` / `graphics` so Rust drops `Graphics` (IDCompositionTarget) first,
    // and only then destroys the HWND — even on early returns or panic unwinds.
    let _window_guard = WidgetWindowGuard(hwnd);
    if let Some(cb) = on_hwnd {
        cb(hwnd);
    }
    if matches!(
        kind,
        BuiltinWidgetKind::FileBox
            | BuiltinWidgetKind::AppLauncher
            | BuiltinWidgetKind::WidgetStack
    ) {
        unsafe { DragAcceptFiles(hwnd, true) };
    }
    let can_capture = exclude_from_capture(hwnd);
    // Lazily spawn the CPU backdrop worker thread only when CPU fallback is actually needed.
    let backdrop: Option<BackdropWorker> = None;
    let wallpaper_palette = xz_bridges::wallpaper::sample_current_wallpaper();

    // Allocate initial swapchain to ACTUAL visible size (not max_w x max_h!) and reuse the
    // unified host's SharedGpuCore when hosted — slashing VRAM and RAM overhead by >60%.
    let init_w = (phys.0.max(64) as u32).min(((max_w + 16.0) * sc).ceil() as u32);
    let init_h = (phys.1.max(40) as u32).min(((max_h + 16.0) * sc).ceil() as u32);
    let create_widget_graphics =
        |gpu: Option<&Arc<SharedGpuCore>>, cfg: &AppConfig, w: u32, h: u32, d: u32| {
            if let Some(core) = gpu {
                Graphics::new_shared(
                    core,
                    hwnd,
                    w,
                    h,
                    d,
                    1.0,
                    false,
                    cfg.personalization.font_preset,
                    &cfg.personalization.custom_font_family,
                )
            } else {
                Graphics::new(
                    hwnd,
                    w,
                    h,
                    d,
                    cfg.performance.gpu_preference,
                    1.0,
                    false,
                    cfg.personalization.font_preset,
                    &cfg.personalization.custom_font_family,
                )
            }
        };
    let mut active_shared_core = shared_gpu
        .as_ref()
        .map(crate::widget_host::SharedGpuSlot::current);
    let mut graphics =
        create_widget_graphics(active_shared_core.as_ref(), &app_cfg, init_w, init_h, dpi)?;
    graphics.set_backdrop_source_mode(if lock_desktop {
        crate::gpu_backdrop::BackdropSourceMode::DesktopWallpaperOnly
    } else {
        crate::gpu_backdrop::BackdropSourceMode::CompositedScreen
    });

    let (runtime, media_ctrl) = if let Some(services) = &host_services {
        services.acquire_for_kind(kind)
    } else {
        match kind {
            BuiltinWidgetKind::SysMonitor
            | BuiltinWidgetKind::Batteries
            | BuiltinWidgetKind::CompactStats
            | BuiltinWidgetKind::QuickControls => {
                let rt = Arc::new(Mutex::new(RuntimeSnapshot::with_config(app_cfg.clone())));
                start_system_worker(rt.clone());
                (Some(rt), None)
            }
            BuiltinWidgetKind::MiniMedia => {
                let rt = Arc::new(Mutex::new(RuntimeSnapshot::with_config(app_cfg.clone())));
                start_system_worker(rt.clone());
                let ctrl = start_media_worker(rt.clone());
                start_lyrics_worker(rt.clone());
                xz_bridges::audio_spectrum::start_spectrum_worker(rt.clone());
                (Some(rt), Some(ctrl))
            }
            BuiltinWidgetKind::DesktopLyrics => {
                let rt = Arc::new(Mutex::new(RuntimeSnapshot::with_config(app_cfg.clone())));
                let ctrl = start_media_worker(rt.clone());
                start_lyrics_worker(rt.clone());
                (Some(rt), Some(ctrl))
            }
            BuiltinWidgetKind::WidgetStack => {
                let rt = Arc::new(Mutex::new(RuntimeSnapshot::with_config(app_cfg.clone())));
                start_system_worker(rt.clone());
                let ctrl = start_media_worker(rt.clone());
                start_lyrics_worker(rt.clone());
                xz_bridges::audio_spectrum::start_spectrum_worker(rt.clone());
                (Some(rt), Some(ctrl))
            }
            _ => (None, None),
        }
    };

    let root_folder_path = default_file_box_dir(&config);
    let folder_path = root_folder_path.clone();
    let mut folder_entries = if matches!(
        kind,
        BuiltinWidgetKind::FileBox | BuiltinWidgetKind::WidgetStack
    ) {
        list_folder_entries(&folder_path).unwrap_or_default()
    } else {
        Vec::new()
    };
    sort_folder_entries(&mut folder_entries, config.file_sort_mode);

    let (icon_req_tx, icon_res_rx) = if matches!(
        kind,
        BuiltinWidgetKind::FileBox
            | BuiltinWidgetKind::AppLauncher
            | BuiltinWidgetKind::Notifications
            | BuiltinWidgetKind::WidgetStack
    ) {
        let (req_tx, req_rx) = mpsc::channel::<IconReq>();
        let (res_tx, res_rx) = mpsc::channel::<(String, Option<IconPixels>)>();
        let _ = std::thread::Builder::new()
            .name("xz-shell-icons".into())
            .spawn(move || {
                while let Ok(req) = req_rx.recv() {
                    let (key, pixels) = match req {
                        IconReq::Path { key, path, is_dir } => {
                            (key, extract_shell_icon(&path, is_dir))
                        }
                        IconReq::NotifApp {
                            key,
                            app_name,
                            raw_source,
                        } => {
                            let pix = xz_bridges::app_launcher::resolve_app_exe_for_icon(
                                &app_name,
                                &raw_source,
                            )
                            .and_then(|exe| extract_shell_icon(&exe, false));
                            (key, pix)
                        }
                    };
                    if res_tx.send((key, pixels)).is_err() {
                        break;
                    }
                }
            });
        (Some(req_tx), Some(res_rx))
    } else {
        (None, None)
    };

    let todos = if matches!(
        kind,
        BuiltinWidgetKind::NotesTodo | BuiltinWidgetKind::WidgetStack
    ) {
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
    let initial_marked: HashSet<String> = config.marked_dates.iter().cloned().collect();
    let initial_notif_store = if matches!(
        kind,
        BuiltinWidgetKind::Notifications | BuiltinWidgetKind::WidgetStack
    ) {
        xz_core::load_shared_notifications()
    } else {
        xz_core::SharedNotificationStore::default()
    };
    let initial_focus_secs = f32::from(config.focus_minutes.clamp(1, 180)) * 60.0;
    let initial_disks = if matches!(
        kind,
        BuiltinWidgetKind::Storage | BuiltinWidgetKind::WidgetStack
    ) {
        xz_bridges::system::list_disk_volumes()
    } else {
        Vec::new()
    };
    let initial_countdowns = if matches!(
        kind,
        BuiltinWidgetKind::Countdown
            | BuiltinWidgetKind::ClockCalendar
            | BuiltinWidgetKind::WidgetStack
    ) {
        xz_core::load_countdowns()
    } else {
        Vec::new()
    };
    let initial_sticky = if matches!(
        kind,
        BuiltinWidgetKind::StickyNote | BuiltinWidgetKind::WidgetStack
    ) {
        xz_core::load_sticky_notes()
            .into_iter()
            .find(|n| n.id == id)
            .unwrap_or_else(|| xz_core::StickyNoteDoc {
                id: id.to_owned(),
                title: "液态便签".into(),
                content: String::new(),
                color_idx: config.note_color_index,
                updated_ms: unix_time_ms(),
            })
    } else {
        xz_core::StickyNoteDoc::default()
    };
    let initial_clipboard = if matches!(
        kind,
        BuiltinWidgetKind::Clipboard | BuiltinWidgetKind::WidgetStack
    ) {
        xz_core::load_shared_clipboard()
    } else {
        xz_core::SharedClipboardStore::default()
    };
    let initial_ai_chat = if matches!(
        kind,
        BuiltinWidgetKind::GeminiChat | BuiltinWidgetKind::WidgetStack
    ) {
        xz_core::load_shared_ai_chat()
    } else {
        xz_core::SharedAiChatStore::default()
    };
    let initial_cfg_stamp = config_file_stamp();
    let initial_weather_city_idx = config.active_city_index;
    let mut state = DesktopWidgetState {
        kind,
        hwnd,
        graphics,
        backdrop,
        can_capture,
        last_backdrop_seq: 0,
        app_cfg,
        config_file_stamp: initial_cfg_stamp,
        last_icon_cache_gen: 0,
        last_media_sig: 0,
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
        notif_icon_resolved: HashSet::new(),
        todos,
        cpu_history: VecDeque::from(vec![0.0; 36]),
        gpu_history: VecDeque::from(vec![0.0; 36]),
        sys_seeded: false,
        last_refresh: Instant::now(),
        last_env_poll: Instant::now() - Duration::from_secs(2),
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
        smoothed_luma_grid: [if initial_light { 0.72 } else { 0.28 }; 16],
        smoothed_rgb_grid: [[if initial_light { 0.72 } else { 0.28 }; 3]; 16],
        luma_grid_ready: false,
        gpu_crossfading: false,
        adaptive_luma_light: initial_light,
        clock_digital: false,
        weather: load_cached_weather().unwrap_or_default(),
        weather_prev: None,
        weather_prev_city_idx: initial_weather_city_idx,
        weather_transition_spring: SpringChannel::new(1.0),
        weather_transition_dir: 1.0,
        weather_dot_spring: SpringChannel::new(initial_weather_city_idx as f32),
        weather_rx: None,
        last_weather_fetch: Instant::now(),
        photo_paths: Vec::new(),
        photo_index: 0,
        last_photo_rotate: Instant::now(),
        calendar_month_offset: 0,
        calendar_marked_dates: initial_marked,
        calendar_slide_spring: SpringChannel::new(0.0),
        notif_items: initial_notif_store.items,
        notif_revision: initial_notif_store.revision,
        notif_expanded: HashSet::new(),
        notif_expand_progress: HashMap::new(),
        notif_dismiss_progress: HashMap::new(),
        ai_messages: initial_ai_chat.messages,
        ai_revision: initial_ai_chat.revision,
        ai_generating: false,
        ai_stream_rx: None,
        ai_cancel: None,
        ai_input: crate::ime_input::InlineTextBuffer::new("", false, false),
        ai_input_focused: false,
        ai_caret_dp: (26.0, 260.0),
        browser_cc: if kind == BuiltinWidgetKind::DesktopLyrics {
            xz_core::load_shared_browser_cc()
        } else {
            xz_core::BrowserCcSnapshot::default()
        },
        stack_editing: false,
        stack_slide_spring: SpringChannel::new(0.0),
        size_spring_w: SpringChannel::new(size_dp.0),
        size_spring_h: SpringChannel::new(size_dp.1),
        media_audio_menu_open: false,
        media_outputs: Vec::new(),
        media_outputs_rx: None,
        media_phase: 0.0,
        last_media_phase_at: Instant::now(),
        pressed_hit: None,
        media_scrub_rect: None,
        media_scrub_frac: None,
        media_seek_optimistic: None,
        media_vol_rect: None,
        media_vol_dragging: false,
        media_vol_hud: None,
        quick_brightness_pct: None,
        quick_brightness_rect: None,
        lyrics_locked_applied: click_through,
        lyrics_hotkey_registered: false,
        lyric_fx: crate::lyrics_fx::LyricFxState::default(),
        lyric_fx_animating: false,
        last_lyric_fx_step: Instant::now(),
        focus_remaining_secs: initial_focus_secs,
        focus_total_secs: initial_focus_secs,
        focus_running: false,
        focus_last_tick: Instant::now(),
        disk_volumes: initial_disks,
        countdowns: initial_countdowns,
        sticky_note: initial_sticky,
        shared_clipboard: initial_clipboard,
        world_clock_analog: false,
        photos_paused: false,
        occluded_by_app: false,
        occluded_cleared_at: None,
        clean_since: None,
        fully_covered: false,
        last_cover_check: Instant::now() - Duration::from_secs(1),
        gpu_telemetry_held: false,
        spectrum_consumer_held: false,
        last_clock_minute: u32::MAX,
        last_calendar_day: (0, 0, 0),
        last_artwork_hash: 0,
        ui_dirty_epoch: 1,
        last_ui_cache_sig: None,
        ui_cache_stable_frames: 0,
        frame_rt: FrameRuntimeSnapshot::Empty,
        last_applied_pos: pos,
    };
    state.register_lyrics_hotkey();
    if click_through {
        ensure_lyrics_middle_unlock_hook(hwnd, true);
    }
    state.enqueue_missing_icons();
    state.enqueue_notif_icons();
    if state.kind == BuiltinWidgetKind::WidgetStack {
        state.ensure_stack_items();
        if state.config.width.is_none() || state.config.height.is_none() {
            let child = state.active_stack_child();
            let (tw, th) = child.default_size();
            state.size_dp = (tw, th);
            state.size_spring_w = SpringChannel::new(tw);
            state.size_spring_h = SpringChannel::new(th);
            let _ = state.sync_window_rect();
        }
        state.spawn_weather_fetch(false);
        state.load_current_photo_bytes();
    } else if matches!(
        state.kind,
        BuiltinWidgetKind::Weather | BuiltinWidgetKind::SunArc
    ) {
        state.spawn_weather_fetch(false);
    }
    if state.kind == BuiltinWidgetKind::Photos {
        state.load_current_photo_bytes();
    }

    state.draw()?;
    if lock_desktop {
        let _ = attach_desktop_owner(hwnd);
    }
    let _desktop_watcher = if lock_desktop {
        Some(ForegroundDesktopWatcher::start(hwnd))
    } else {
        None
    };
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        if lock_desktop {
            let _ = SetTimer(hwnd, TIMER_DESKTOP_GUARD, 1500, None);
        }
    }
    if lock_desktop {
        sync_desktop_layer(hwnd);
    }

    let timer = Timer::new();
    let mut timer_resolution = TimerResolution::default();
    let mut last_frame = Instant::now();
    let mut cached_hz = monitor_refresh_hz(state.pos);
    let mut last_hz_check = last_frame;
    let mut last_hz_monitor = monitor_handle_at(state.pos);
    let mut last_drag_occlusion_check = last_frame - Duration::from_secs(1);
    let base_tick = Duration::from_millis(u64::from(kind.tick_ms()));
    let mut next_tick = last_frame + base_tick;
    let mut dirty = false;
    let mut device_recovery_attempts: u8 = 0;
    let mut idle_since = last_frame;
    let mut idle_trimmed = false;
    loop {
        let mut msg = MSG::default();
        // 先彻底排空当前队列中积压的 Win32 消息，再统一合并连续鼠标移动，
        // 避免 1000Hz 高回报率鼠标在一帧内反复触发多次磁吸与 SetWindowPos 造成拖动卡顿。
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            if msg.message == WM_QUIT {
                return Ok(());
            }
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        loop {
            let raw_events = DW_EVENTS.with_borrow_mut(std::mem::take);
            if raw_events.is_empty() {
                break;
            }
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
                let is_move_ev = matches!(ev, Event::Move(_));
                let was_translating = state.drag.as_ref().is_some_and(|d| d.moved && !d.resizing);
                match state.handle_event(ev) {
                    Ok(true) => {
                        dirty = true;
                        let now_translating =
                            state.drag.as_ref().is_some_and(|d| d.moved && !d.resizing);
                        // 纯平移拖动期间窗口内容未变化，不失效 UI 离屏缓存（可 120-240Hz 零 D2D 重绘直贴）
                        if !(is_move_ev && was_translating && now_translating) {
                            state.ui_dirty_epoch = state.ui_dirty_epoch.wrapping_add(1);
                        }
                    }
                    Ok(false) => {
                        state.persist();
                        return Ok(());
                    }
                    Err(e) => {
                        return Err(e);
                    }
                }
            }
        }
        let now = Instant::now();
        let active_tick = state.effective_tick_interval(base_tick);
        if now >= next_tick && !state.fully_covered {
            next_tick = now + active_tick;
            if state.refresh_data() {
                dirty = true;
                state.ui_dirty_epoch = state.ui_dirty_epoch.wrapping_add(1);
            }
            if state
                .status
                .as_ref()
                .is_some_and(|(_, until)| now >= *until)
            {
                state.status = None;
                dirty = true;
                state.ui_dirty_epoch = state.ui_dirty_epoch.wrapping_add(1);
            }
            if state
                .media_vol_hud
                .as_ref()
                .is_some_and(|(_, _, until)| now >= *until)
            {
                state.media_vol_hud = None;
                dirty = true;
                state.ui_dirty_epoch = state.ui_dirty_epoch.wrapping_add(1);
            }
            if state
                .media_seek_optimistic
                .is_some_and(|(_, until)| now >= until)
            {
                state.media_seek_optimistic = None;
                dirty = true;
                state.ui_dirty_epoch = state.ui_dirty_epoch.wrapping_add(1);
            }
        }
        if state.drain_icons() || state.drain_weather() || state.drain_ai_stream() {
            dirty = true;
            state.ui_dirty_epoch = state.ui_dirty_epoch.wrapping_add(1);
        }
        state.check_auto_dock();
        let latest_seq = state
            .backdrop
            .as_ref()
            .and_then(|worker| {
                worker
                    .frame
                    .lock()
                    .ok()
                    .and_then(|f| f.as_ref().map(|frame| frame.seq))
            })
            .unwrap_or(0);
        if latest_seq != 0 && latest_seq != state.last_backdrop_seq {
            dirty = true;
        }
        let now = Instant::now();
        let desktop_locked = state.is_desktop_locked();
        let backdrop_max_fps = state.app_cfg.performance.backdrop_max_fps;
        state.graphics.set_passive_backdrop_fps(backdrop_max_fps);
        state.graphics.set_backdrop_source_mode(if desktop_locked {
            crate::gpu_backdrop::BackdropSourceMode::DesktopWallpaperOnly
        } else {
            crate::gpu_backdrop::BackdropSourceMode::CompositedScreen
        });
        let pure_wallpaper = desktop_locked && state.graphics.is_pure_wallpaper_active();
        // Full-coverage occlusion sleep: even in borderless WGC wallpaper mode, pause GPU draws
        // and suspend WGC capture whenever an opaque upper window or fullscreen app completely
        // hides this desktop widget (0 FPS / ~0% dGPU cost, instant <50ms resume when revealed).
        if desktop_locked
            && state.app_cfg.performance.pause_occluded_widgets
            && state.drag.is_none()
            && !state.closing
        {
            if now.saturating_duration_since(state.last_cover_check) >= Duration::from_millis(250) {
                state.last_cover_check = now;
                let (w_dp, h_dp) = state.visible_dp();
                let sc = state.scale();
                let phys = ((w_dp * sc).ceil() as i32, (h_dp * sc).ceil() as i32);
                let win_pos = state.effective_window_pos(phys);
                let widget_rect = state.actual_physical_rect(win_pos, phys);
                let covered_now = xz_bridges::environment::is_desktop_rect_fully_covered(
                    state.hwnd.0 as isize,
                    widget_rect,
                );
                if covered_now != state.fully_covered {
                    state.fully_covered = covered_now;
                    if !covered_now {
                        let _ = state.refresh_data();
                        dirty = true;
                        state.ui_dirty_epoch = state.ui_dirty_epoch.wrapping_add(1);
                        state.active_backdrop_until = Some(now + Duration::from_millis(450));
                    }
                }
            }
        } else if state.fully_covered {
            state.fully_covered = false;
            let _ = state.refresh_data();
            dirty = true;
            state.ui_dirty_epoch = state.ui_dirty_epoch.wrapping_add(1);
        }
        state.graphics.set_wallpaper_suspended(state.fully_covered);
        let needs_gpu_telemetry = !state.fully_covered
            && matches!(
                state.effective_kind(),
                BuiltinWidgetKind::SysMonitor | BuiltinWidgetKind::CompactStats
            );
        if needs_gpu_telemetry != state.gpu_telemetry_held {
            state.gpu_telemetry_held = needs_gpu_telemetry;
            if needs_gpu_telemetry {
                xz_bridges::system::acquire_host_gpu_telemetry();
            } else {
                xz_bridges::system::release_host_gpu_telemetry();
            }
        }
        let needs_spectrum = !state.fully_covered
            && matches!(
                state.effective_kind(),
                BuiltinWidgetKind::MiniMedia | BuiltinWidgetKind::DesktopLyrics
            );
        if needs_spectrum != state.spectrum_consumer_held {
            state.spectrum_consumer_held = needs_spectrum;
            if needs_spectrum {
                xz_bridges::audio_spectrum::acquire_widget_spectrum_consumer();
            } else {
                xz_bridges::audio_spectrum::release_widget_spectrum_consumer();
            }
        }
        if state.fully_covered && !state.closing {
            state.active_backdrop_until = None;
            timer_resolution.set_active(false);
            // 被全屏游戏或最大化窗口完全遮挡超过 15s 时主动释放显存与轻量缓存，避免常驻泄漏
            if !idle_trimmed && idle_since.elapsed() >= Duration::from_secs(15) {
                state.graphics.trim_gpu_memory();
                state.graphics.trim_idle_light();
                if shared_gpu.is_none() {
                    xz_bridges::environment::trim_working_set();
                }
                idle_trimmed = true;
            }
            let wait = Duration::from_millis(350);
            timer.wait(wait, false)?;
            continue;
        }
        let was_frozen = desktop_locked
            && !pure_wallpaper
            && should_freeze_desktop_backdrop(
                state.occluded_by_app,
                state.occluded_cleared_at,
                now,
            );
        let drag_translating = state.drag.as_ref().is_some_and(|d| d.moved && !d.resizing);
        let desktop_frozen = if desktop_locked && !pure_wallpaper {
            if drag_translating
                && now.saturating_duration_since(last_drag_occlusion_check)
                    < Duration::from_millis(120)
            {
                was_frozen
            } else {
                last_drag_occlusion_check = now;
                let (w_dp, h_dp) = state.visible_dp();
                let sc = state.scale();
                let phys = ((w_dp * sc).ceil() as i32, (h_dp * sc).ceil() as i32);
                let win_pos = state.effective_window_pos(phys);
                let widget_rect = state.actual_physical_rect(win_pos, phys);
                let frozen_now = state.refresh_desktop_occlusion(widget_rect, now);
                if frozen_now != was_frozen {
                    dirty = true;
                    if !frozen_now {
                        state.active_backdrop_until = Some(now + Duration::from_millis(450));
                    }
                }
                frozen_now
            }
        } else {
            state.occluded_by_app = false;
            state.occluded_cleared_at = None;
            state.clean_since = None;
            false
        };
        let live_backdrop_eligible = state.can_capture
            && !desktop_frozen
            && !(state.kind == BuiltinWidgetKind::DesktopLyrics
                && state.app_cfg.personalization.desktop_lyrics_transparent)
            && state.dock_spring.value < 0.72;
        if live_backdrop_eligible && state.drag.as_ref().is_some_and(|d| d.moved) {
            state.active_backdrop_until = Some(now + Duration::from_millis(450));
        }
        let backdrop_active =
            live_backdrop_eligible && state.active_backdrop_until.is_some_and(|until| now < until);
        // 仅在跨显示器切换（MonitorFromPoint 句柄变化）或静止超过 2s 时查询刷新率，
        // 彻底根除拖动期间每像素调用 EnumDisplaySettingsW 触发显示驱动卡顿。
        let cur_monitor = monitor_handle_at(state.pos);
        if cur_monitor != last_hz_monitor
            || (!drag_translating
                && now.saturating_duration_since(last_hz_check) >= Duration::from_secs(2))
        {
            cached_hz = monitor_refresh_hz(state.pos);
            last_hz_check = now;
            last_hz_monitor = cur_monitor;
        }
        let motion_active = state.animated() || state.drag.is_some() || state.gpu_crossfading;
        let was_active = motion_active || backdrop_active;
        let frame_interval = if motion_active {
            widget_frame_interval_hz(cached_hz)
        } else if backdrop_active {
            backdrop_frame_interval_hz(cached_hz, backdrop_max_fps)
        } else {
            Duration::ZERO
        };
        let idle_poll_ms = if state.pointer.is_some() { 65 } else { 180 };
        let poll_due = backdrop_active
            || state.last_live_poll.elapsed() >= Duration::from_millis(idle_poll_ms);
        if !dirty
            && !drag_translating
            && live_backdrop_eligible
            && poll_due
            && now - last_frame >= frame_interval
        {
            state.last_live_poll = now;
            state.sync_dpi_from_hwnd();
            let (w_dp, h_dp) = state.visible_dp();
            let sc = state.scale();
            let phys = ((w_dp * sc).ceil() as i32, (h_dp * sc).ceil() as i32);
            let win_pos = state.effective_window_pos(phys);
            let widget_rect = state.actual_physical_rect(win_pos, phys);
            if state.graphics.poll_gpu_backdrop(widget_rect) {
                dirty = true;
                state.active_backdrop_until = Some(now + Duration::from_millis(450));
            }
        }
        if now - last_frame >= frame_interval {
            if state.animated() {
                if state.step_springs(now) {
                    if state.drag.as_ref().is_some_and(|d| d.moved && !d.resizing) {
                        let _ = state.move_window_pos_only();
                    } else {
                        let _ = state.sync_window_rect();
                    }
                }
                dirty = true;
            } else {
                state.last_step = now;
            }
            if state.ai_input_focused {
                let sc = state.scale();
                DW_IME_CARET_PX.set((
                    (state.ai_caret_dp.0 * sc).round() as i32,
                    (state.ai_caret_dp.1 * sc).round() as i32,
                ));
                if now.saturating_duration_since(last_frame) >= Duration::from_millis(260) {
                    dirty = true;
                }
            }
            if dirty || state.gpu_crossfading {
                // 拖动平移期间将 SetWindowPos 与紧随其后的 GPU 折射渲染锁定在同一帧原子执行，
                // 彻底消除“窗口先挪过去、折射背景慢一帧”的视觉撕裂与一卡一顿感。
                if drag_translating {
                    let _ = state.move_window_pos_only();
                }
                match state.draw() {
                    Ok(()) => {
                        device_recovery_attempts = 0;
                        dirty = false;
                        last_frame = now;
                        idle_since = now;
                        idle_trimmed = false;
                    }
                    Err(err)
                        if crate::dcomp::is_device_lost_error(&err)
                            && device_recovery_attempts < 3 =>
                    {
                        device_recovery_attempts += 1;
                        // Detach old IDCompositionTarget bound to `hwnd` before recreating Graphics.
                        state.graphics.detach_composition_target();
                        std::thread::sleep(Duration::from_millis(150));
                        let sc_now = state.scale();
                        let rw = (state.size_dp.0 * sc_now).ceil().max(64.0) as u32;
                        let rh = (state.size_dp.1 * sc_now).ceil().max(40.0) as u32;
                        if let (Some(slot), Some(failed_core)) =
                            (&shared_gpu, active_shared_core.as_ref())
                        {
                            if let Ok(rebuilt_core) = slot.recreate_if_same(
                                failed_core,
                                state.app_cfg.performance.gpu_preference,
                            ) {
                                active_shared_core = Some(rebuilt_core);
                            }
                        }
                        let rebuilt = create_widget_graphics(
                            active_shared_core.as_ref(),
                            &state.app_cfg,
                            rw,
                            rh,
                            state.dpi,
                        )
                        .or_else(|_| {
                            if device_recovery_attempts >= 2 {
                                create_widget_graphics(None, &state.app_cfg, rw, rh, state.dpi)
                            } else {
                                Err(err.clone())
                            }
                        });
                        if let Ok(mut new_gfx) = rebuilt {
                            new_gfx.set_backdrop_source_mode(if state.is_desktop_locked() {
                                crate::gpu_backdrop::BackdropSourceMode::DesktopWallpaperOnly
                            } else {
                                crate::gpu_backdrop::BackdropSourceMode::CompositedScreen
                            });
                            state.graphics = new_gfx;
                            state.icon_inflight.clear();
                            state.notif_icon_resolved.clear();
                            state.last_icon_cache_gen = 0;
                            dirty = true;
                            continue;
                        }
                        return Err(err);
                    }
                    Err(err) => {
                        return Err(err);
                    }
                }
            } else if was_active {
                last_frame = now;
            }
            if state.closing && state.lifecycle_spring.value <= 0.04 {
                state.persist();
                return Ok(());
            }
        }
        let motion_now = state.animated() || state.drag.is_some() || state.gpu_crossfading;
        let backdrop_now = live_backdrop_eligible
            && state
                .active_backdrop_until
                .is_some_and(|until| Instant::now() < until);
        let high_rate = motion_now || backdrop_now;
        let wait = if motion_now {
            widget_frame_interval_hz(cached_hz).saturating_sub(last_frame.elapsed())
        } else if backdrop_now {
            backdrop_frame_interval_hz(cached_hz, backdrop_max_fps)
                .saturating_sub(last_frame.elapsed())
        } else if state.leave_since.is_some() {
            Duration::from_millis(60)
        } else if live_backdrop_eligible {
            Duration::from_millis(if state.pointer.is_some() { 65 } else { 180 })
        } else if state.can_capture
            || !state.icon_inflight.is_empty()
            || state.ai_generating
            || state.ai_input_focused
        {
            Duration::from_millis(240)
        } else {
            Duration::MAX
        };
        timer_resolution.set_active(!timer.is_high_res() && high_rate);
        if high_rate || dirty {
            idle_since = Instant::now();
            idle_trimmed = false;
        } else if !idle_trimmed && idle_since.elapsed() >= Duration::from_secs(15) {
            if !live_backdrop_eligible {
                state.graphics.trim_gpu_memory();
            } else {
                state.graphics.trim_idle_light();
            }
            // In unified `--widgets-host` mode, never invoke process-wide K32EmptyWorkingSet from
            // a single idle widget thread — doing so evicts active sibling widgets' pages and
            // triggers hard page-fault micro-stutters.
            if shared_gpu.is_none() {
                xz_bridges::environment::trim_working_set();
            }
            idle_trimmed = true;
        }
        timer.wait(
            wait.min(next_tick.saturating_duration_since(Instant::now())),
            high_rate,
        )?;
    }
}

impl DesktopWidgetState {
    fn is_desktop_locked(&self) -> bool {
        !self.config.always_on_top
    }

    fn desktop_occlusion_pad_px(&self) -> i32 {
        (64.0 * self.scale()).ceil() as i32
    }

    fn refresh_desktop_occlusion(&mut self, widget_rect: [i32; 4], now: Instant) -> bool {
        if !self.is_desktop_locked() {
            self.occluded_by_app = false;
            self.occluded_cleared_at = None;
            self.clean_since = None;
            return false;
        }
        let pad = self.desktop_occlusion_pad_px();
        let occluded_now = xz_bridges::environment::is_desktop_rect_occluded_padded(
            self.hwnd.0 as isize,
            widget_rect,
            pad,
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
            if now.saturating_duration_since(cleared_at)
                < Duration::from_millis(DESKTOP_MINIMIZE_SETTLE_MS)
            {
                self.clean_since = None;
                return true;
            }
            self.occluded_cleared_at = None;
        }
        self.clean_since.get_or_insert(now);
        false
    }

    fn scale(&self) -> f32 {
        self.dpi as f32 / 96.0
    }

    fn sync_dpi_from_hwnd(&mut self) {
        let win_dpi = unsafe { GetDpiForWindow(self.hwnd) };
        if win_dpi >= 96 && win_dpi != self.dpi {
            self.dpi = win_dpi;
            let _ = self.sync_window_rect();
        }
    }

    /// Query the true OS physical screen rect of this widget HWND so DXGI backdrop
    /// sampling always maps 1:1 to what is physically behind the window.
    fn actual_physical_rect(&self, fallback_pos: POINT, fallback_phys: (i32, i32)) -> [i32; 4] {
        let mut wr = RECT::default();
        if unsafe { GetWindowRect(self.hwnd, &mut wr) }.is_ok()
            && wr.right > wr.left
            && wr.bottom > wr.top
        {
            [wr.left, wr.top, wr.right, wr.bottom]
        } else {
            [
                fallback_pos.x,
                fallback_pos.y,
                fallback_pos.x + fallback_phys.0.max(1),
                fallback_pos.y + fallback_phys.1.max(1),
            ]
        }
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
            || self.stack_slide_spring.is_moving()
            || self.calendar_slide_spring.is_moving()
            || self.weather_transition_spring.is_moving()
            || self.weather_dot_spring.is_moving()
            || self.size_spring_w.is_moving()
            || self.size_spring_h.is_moving()
            || self.lyric_fx_animating
            || self.notif_animations_active()
            || self
                .media_vol_hud
                .is_some_and(|(_, _, until)| Instant::now() < until)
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
            || self.dock_spring.is_moving()
            || self.size_spring_w.is_moving()
            || self.size_spring_h.is_moving();
        let (drag_moving, snapped_x, snapped_y) = match &self.drag {
            Some(d) if d.moved && !d.resizing => {
                (true, d.snap_anchors.0.is_some(), d.snap_anchors.1.is_some())
            }
            _ => (false, false, false),
        };
        if self.app_cfg.personalization.enable_liquid_motion {
            // Critically damped Apple/Emil Kowalski springs: responsive without distracting bounce.
            let (l_stiff, l_damp) = if self.closing {
                (520.0, 0.98)
            } else {
                (380.0, 0.88)
            };
            // Crisp high-stiffness snap catch only while locked onto an invisible guide;
            // free drag and post-breakaway stay 1:1 with the cursor (bypassing spring lag).
            let (pos_stiff_x, pos_damp_x) = if drag_moving {
                if snapped_x {
                    (1500.0, 0.80)
                } else {
                    (1800.0, 0.94)
                }
            } else {
                (520.0, 0.86)
            };
            let (pos_stiff_y, pos_damp_y) = if drag_moving {
                if snapped_y {
                    (1500.0, 0.80)
                } else {
                    (1800.0, 0.94)
                }
            } else {
                (520.0, 0.86)
            };
            self.lifecycle_spring.step_tuned(dt, l_stiff, l_damp);
            self.fold_spring.step_tuned(dt, 440.0, 0.94);
            self.press_spring.step_tuned(dt, 560.0, 0.92);
            self.hover_spring.step_tuned(dt, 420.0, 0.98);
            self.pos_spring_x.step_tuned(dt, pos_stiff_x, pos_damp_x);
            self.pos_spring_y.step_tuned(dt, pos_stiff_y, pos_damp_y);
            self.dock_spring.step_tuned(dt, 420.0, 0.90);
            self.scroll_spring.step_tuned(dt, 320.0, 0.92);
            self.stack_slide_spring.step_tuned(dt, 380.0, 0.88);
            self.calendar_slide_spring.step_tuned(dt, 340.0, 0.86);
            self.weather_transition_spring.step_tuned(dt, 340.0, 0.90);
            self.weather_dot_spring.step_tuned(dt, 360.0, 0.88);
            if !self.weather_transition_spring.is_moving()
                && self.weather_transition_spring.value >= 0.995
            {
                self.weather_prev = None;
            }
            self.size_spring_w.step_tuned(dt, 360.0, 0.90);
            self.size_spring_h.step_tuned(dt, 360.0, 0.90);
            let _ = self.step_notification_animations(dt);
        } else {
            self.lifecycle_spring = SpringChannel::new(self.lifecycle_spring.target);
            self.fold_spring = SpringChannel::new(self.fold_spring.target);
            self.press_spring = SpringChannel::new(100.0);
            self.hover_spring = SpringChannel::new(self.hover_spring.target);
            self.pos_spring_x = SpringChannel::new(self.pos_spring_x.target);
            self.pos_spring_y = SpringChannel::new(self.pos_spring_y.target);
            self.dock_spring = SpringChannel::new(self.dock_spring.target);
            self.scroll_spring = SpringChannel::new(self.scroll_spring.target);
            self.stack_slide_spring = SpringChannel::new(0.0);
            self.calendar_slide_spring = SpringChannel::new(0.0);
            self.weather_transition_spring = SpringChannel::new(1.0);
            self.weather_dot_spring = SpringChannel::new(self.config.active_city_index as f32);
            self.weather_prev = None;
            self.size_spring_w = SpringChannel::new(self.size_spring_w.target);
            self.size_spring_h = SpringChannel::new(self.size_spring_h.target);
            let _ = self.step_notification_animations(1.0);
        }
        self.scroll = self.scroll_spring.value;
        if self.kind == BuiltinWidgetKind::WidgetStack
            && self.drag.is_none()
            && (was_geom || self.size_spring_w.is_moving() || self.size_spring_h.is_moving())
        {
            self.size_dp = (
                self.size_spring_w.value.max(140.0),
                self.size_spring_h.value.max(52.0),
            );
        }
        let allow_pos_spring = !self.drag.as_ref().is_some_and(|d| d.resizing);
        if allow_pos_spring
            && (was_geom || self.pos_spring_x.is_moving() || self.pos_spring_y.is_moving())
        {
            self.pos = POINT {
                x: self.pos_spring_x.value.round() as i32,
                y: self.pos_spring_y.value.round() as i32,
            };
            // Once post-breakaway spring catches up to cursor, release chase flag so free drag
            // stays strictly 1:1 with zero trailing lag.
            if let Some(d) = self.drag.as_mut() {
                if d.snap_chase.0
                    && d.snap_anchors.0.is_none()
                    && (self.pos_spring_x.value - self.pos_spring_x.target).abs() <= 2.5
                {
                    d.snap_chase.0 = false;
                    self.pos_spring_x = SpringChannel::new(self.pos_spring_x.target);
                    self.pos.x = self.pos_spring_x.target.round() as i32;
                }
                if d.snap_chase.1
                    && d.snap_anchors.1.is_none()
                    && (self.pos_spring_y.value - self.pos_spring_y.target).abs() <= 2.5
                {
                    d.snap_chase.1 = false;
                    self.pos_spring_y = SpringChannel::new(self.pos_spring_y.target);
                    self.pos.y = self.pos_spring_y.target.round() as i32;
                }
            }
        }
        was_geom
            || self.fold_spring.is_moving()
            || self.pos_spring_x.is_moving()
            || self.pos_spring_y.is_moving()
            || self.dock_spring.is_moving()
            || self.size_spring_w.is_moving()
            || self.size_spring_h.is_moving()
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
            let _ = tx.send(IconReq::Path {
                key,
                path: entry.path.clone(),
                is_dir: entry.is_dir,
            });
        }
        for item in &self.config.launcher_items {
            let p = PathBuf::from(&item.target);
            if !p.exists() {
                continue;
            }
            let key = item.target.clone();
            if self.graphics.has_cached_icon(&key) || self.icon_inflight.contains(&key) {
                continue;
            }
            self.icon_inflight.insert(key.clone());
            let _ = tx.send(IconReq::Path {
                key,
                path: p.clone(),
                is_dir: p.is_dir(),
            });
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
            self.notif_icon_resolved.insert(key.clone());
            if let Some(pixels) = pixels {
                if self
                    .graphics
                    .cache_icon_bgra(key, pixels.width, pixels.height, &pixels.bgra)
                {
                    uploaded = true;
                }
            }
        }
        let cache_gen = self.graphics.icon_cache_generation();
        if cache_gen != self.last_icon_cache_gen {
            self.last_icon_cache_gen = cache_gen;
            self.notif_icon_resolved
                .retain(|k| self.graphics.has_cached_icon(k));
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
            // Emil Kowalski tactile button press: immediate scale(0.97) recoil on pointer-down.
            self.press_spring.value = 97.0;
            self.press_spring.target = 100.0;
            self.press_spring.velocity = -90.0;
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

    fn apply_grid_span(&mut self, span: WidgetGridSpan) -> Result<()> {
        let ((min_w, min_h), (max_w, max_h)) = self.kind.min_max_size();
        let (w, h) = span.size_dp();
        let clamped = (w.clamp(min_w, max_w), h.clamp(min_h, max_h));
        self.size_dp = clamped;
        self.size_spring_w = SpringChannel::new(clamped.0);
        self.size_spring_h = SpringChannel::new(clamped.1);
        self.set_collapsed(false);
        self.dock_spring.target = 0.0;
        if self.effective_kind() == BuiltinWidgetKind::Weather {
            let mode = if span.cols <= 2 {
                3
            } else if span.rows <= 2 {
                2
            } else {
                1
            };
            self.config.weather_layout_mode = mode;
            self.config.compact_style = mode == 3;
        } else if self.effective_kind() == BuiltinWidgetKind::MiniMedia {
            let tier = if span.cols <= 2 && span.rows >= 2 {
                1
            } else if span.rows >= 3 {
                3
            } else {
                2
            };
            self.config.media_layout_tier = tier;
            self.config.compact_style = tier == 1;
        }
        self.sync_window_rect()?;
        self.persist();
        Ok(())
    }

    /// Zero-GPU-lock translation-only HWND move used during pointer dragging so high-polling-rate
    /// mouse motion never stalls behind `resize_at_least` or sibling GPU frames.
    fn move_window_pos_only(&mut self) -> Result<()> {
        let (w_dp, h_dp) = self.visible_dp();
        let sc = self.scale();
        let phys = ((w_dp * sc).ceil() as i32, (h_dp * sc).ceil() as i32);
        let pt = self.effective_window_pos(phys);
        if pt == self.last_applied_pos {
            return Ok(());
        }
        unsafe {
            SetWindowPos(
                self.hwnd,
                None,
                pt.x,
                pt.y,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE | SWP_NOREDRAW,
            )?;
        }
        self.last_applied_pos = pt;
        Ok(())
    }

    fn sync_window_rect(&mut self) -> Result<()> {
        let (w_dp, h_dp) = self.visible_dp();
        let sc = self.scale();
        let phys = ((w_dp * sc).ceil() as i32, (h_dp * sc).ceil() as i32);
        let pt = self.effective_window_pos(phys);
        // Use 64px-bucketed resize_at_least so drag-resizing and spring fold/unfold animations
        // avoid per-frame SwapChain::ResizeBuffers + d3d_ctx.Flush() pipeline stalls.
        let _ = self
            .graphics
            .resize_at_least(phys.0.max(1) as u32, phys.1.max(1) as u32, self.dpi);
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
        self.last_applied_pos = pt;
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
        let mut marked: Vec<String> = self.calendar_marked_dates.iter().cloned().collect();
        marked.sort();
        self.config.marked_dates = marked;
        let _ = save_widget_config(&self.config);
    }

    fn set_status(&mut self, msg: impl Into<String>) {
        self.status = Some((msg.into(), Instant::now() + Duration::from_secs(3)));
    }

    fn cancel_ai_stream(&mut self) {
        if let Some(cancel) = self.ai_cancel.take() {
            cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        self.ai_generating = false;
        self.ai_stream_rx = None;
    }

    fn effective_tick_interval(&self, base_tick: Duration) -> Duration {
        let media_idle = |rt: &Option<SharedRuntime>| -> bool {
            rt.as_ref()
                .and_then(|r| r.lock().ok())
                .is_none_or(|s| !s.media.is_playing)
        };
        match self.kind {
            BuiltinWidgetKind::DesktopLyrics => {
                if media_idle(&self.runtime) && !self.is_browser_cc_live() {
                    Duration::from_millis(450)
                } else {
                    base_tick
                }
            }
            BuiltinWidgetKind::MiniMedia => {
                if media_idle(&self.runtime) {
                    Duration::from_millis(500)
                } else {
                    base_tick
                }
            }
            BuiltinWidgetKind::FocusTimer if !self.focus_running => Duration::from_millis(1200),
            BuiltinWidgetKind::WidgetStack => {
                let child = self.active_stack_child();
                match child {
                    BuiltinWidgetKind::MiniMedia => {
                        if media_idle(&self.runtime) {
                            Duration::from_millis(500)
                        } else {
                            Duration::from_millis(50)
                        }
                    }
                    BuiltinWidgetKind::FocusTimer => {
                        if self.focus_running {
                            Duration::from_millis(250)
                        } else {
                            Duration::from_millis(1200)
                        }
                    }
                    BuiltinWidgetKind::ClockCalendar => Duration::from_millis(250),
                    _ => base_tick,
                }
            }
            _ => base_tick,
        }
    }

    pub(crate) fn is_browser_cc_live(&self) -> bool {
        self.app_cfg.browser_cc.enabled
            && self.browser_cc.active
            && !self.browser_cc.text.trim().is_empty()
            && unix_time_ms().saturating_sub(self.browser_cc.updated_ms) <= 15_000
    }

    fn compute_media_signature(&self) -> (bool, u64) {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let Some(rt) = &self.runtime else {
            return (false, 0);
        };
        let Ok(s) = rt.lock() else {
            return (false, 0);
        };
        let mut h = DefaultHasher::new();
        s.media.is_playing.hash(&mut h);
        s.media.title.hash(&mut h);
        s.media.artist.hash(&mut h);
        s.media.source_app.hash(&mut h);
        ((s.media.position_sec * 10.0) as i64).hash(&mut h);
        ((s.media.duration_sec * 10.0) as i64).hash(&mut h);
        s.media.thumbnail_bytes.len().hash(&mut h);
        s.media.artwork_hash.hash(&mut h);
        s.lyrics.lines.len().hash(&mut h);
        (s.lyrics.status as u8).hash(&mut h);
        s.lyrics.track_key.hash(&mut h);
        s.lyrics.applied_offset_ms.hash(&mut h);
        s.config.personalization.lyric_offset_ms.hash(&mut h);
        s.audio_spectrum_active.hash(&mut h);
        s.system.volume_percent.hash(&mut h);
        s.system.muted.hash(&mut h);
        s.sleep_timer_remaining_sec.hash(&mut h);
        s.media_sessions.len().hash(&mut h);
        s.active_media_session.hash(&mut h);
        (s.media.is_playing, h.finish())
    }

    fn refresh_data(&mut self) -> bool {
        let mut changed = false;
        // Throttle filesystem config stat & wallpaper palette polling to >= 1s so high-frequency
        // widgets (DesktopLyrics 33ms / MiniMedia 50ms) don't hammer disk/registry 20-30 times/s.
        if self.last_env_poll.elapsed() >= Duration::from_secs(1) {
            self.last_env_poll = Instant::now();
            let next_cfg_stamp = config_file_stamp();
            if next_cfg_stamp != self.config_file_stamp {
                self.config_file_stamp = next_cfg_stamp;
                let config = load_config();
                if self.app_cfg != config {
                    let prev_weather_prov = self.active_weather_provider();
                    self.app_cfg = config.clone();
                    // Keep shared `--widgets-host` runtime config in sync so lyric_offset_ms,
                    // online lyrics, simplified Chinese, and browser_cc settings take effect live.
                    if let Some(rt) = &self.runtime {
                        if let Ok(mut s) = rt.lock() {
                            s.config = config;
                        }
                    }
                    if matches!(
                        self.effective_kind(),
                        BuiltinWidgetKind::Weather | BuiltinWidgetKind::SunArc
                    ) && self.active_weather_provider() != prev_weather_prov
                    {
                        self.spawn_weather_fetch(true);
                    }
                    changed = true;
                }
            }
            if let Some(next_palette) = xz_bridges::wallpaper::sample_wallpaper_if_changed(
                self.wallpaper_palette.wallpaper_stamp,
            ) {
                self.wallpaper_palette = next_palette;
                changed = true;
            }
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
                let (playing, sig) = self.compute_media_signature();
                if playing || self.is_browser_cc_live() || sig != self.last_media_sig {
                    self.last_media_sig = sig;
                    changed = true;
                }
                if self.last_refresh.elapsed() >= Duration::from_millis(240) {
                    self.last_refresh = Instant::now();
                    self.sync_lyrics_click_through();
                    let next_locked = self.app_cfg.personalization.desktop_lyrics_locked;
                    if self.click_through != next_locked {
                        self.click_through = next_locked;
                        changed = true;
                    }
                    if self.app_cfg.browser_cc.enabled {
                        let next_cc = xz_core::load_shared_browser_cc();
                        if next_cc != self.browser_cc {
                            self.browser_cc = next_cc;
                            changed = true;
                        }
                    } else if self.browser_cc.active {
                        self.browser_cc.active = false;
                        changed = true;
                    }
                }
            }
            BuiltinWidgetKind::MiniMedia => {
                let (playing, sig) = self.compute_media_signature();
                if playing || sig != self.last_media_sig {
                    self.last_media_sig = sig;
                    changed = true;
                }
            }
            BuiltinWidgetKind::Batteries
            | BuiltinWidgetKind::WorldClock
            | BuiltinWidgetKind::CompactStats
            | BuiltinWidgetKind::QuickControls => changed = true,
            BuiltinWidgetKind::ClockCalendar => {
                let cds = xz_core::load_countdowns();
                if self.countdowns != cds {
                    self.countdowns = cds;
                }
                changed = true;
            }
            BuiltinWidgetKind::FocusTimer => {
                let prev = self.focus_remaining_secs;
                self.step_focus_timer();
                if self.focus_running || self.focus_remaining_secs != prev {
                    changed = true;
                }
            }
            BuiltinWidgetKind::Storage => {
                let vols = xz_bridges::system::list_disk_volumes();
                if self.disk_volumes != vols {
                    self.disk_volumes = vols;
                    changed = true;
                }
            }
            BuiltinWidgetKind::Countdown => {
                let now_date = current_clock_datetime(&self.app_cfg.personalization.clock);
                let today = (now_date.year, now_date.month, now_date.day);
                if today != self.last_calendar_day {
                    self.last_calendar_day = today;
                    changed = true;
                }
                let cds = xz_core::load_countdowns();
                if self.countdowns != cds {
                    self.countdowns = cds;
                    changed = true;
                }
            }
            BuiltinWidgetKind::Clipboard => {
                let store = xz_core::load_shared_clipboard();
                if store.revision != self.shared_clipboard.revision
                    || store.entries.len() != self.shared_clipboard.entries.len()
                    || store.pinned.len() != self.shared_clipboard.pinned.len()
                {
                    self.shared_clipboard = store;
                    changed = true;
                }
            }
            BuiltinWidgetKind::StickyNote | BuiltinWidgetKind::AppLauncher => {
                self.enqueue_missing_icons();
            }
            BuiltinWidgetKind::GeminiChat => {
                if !self.ai_generating {
                    changed |= self.reload_shared_ai_chat();
                }
            }
            BuiltinWidgetKind::Weather | BuiltinWidgetKind::SunArc => {
                if self.kind == BuiltinWidgetKind::SunArc {
                    let clk = current_clock_datetime(&self.app_cfg.personalization.clock);
                    let minute_of_day = u32::from(clk.hour24) * 60 + u32::from(clk.minute);
                    if minute_of_day != self.last_clock_minute {
                        self.last_clock_minute = minute_of_day;
                        changed = true;
                    }
                }
                if self.last_weather_fetch.elapsed() >= Duration::from_secs(30 * 60) {
                    self.spawn_weather_fetch(false);
                }
            }
            BuiltinWidgetKind::Photos => {
                if !self.photos_paused
                    && self.last_photo_rotate.elapsed() >= Duration::from_secs(45)
                    && self.photo_paths.len() > 1
                {
                    self.photo_index = (self.photo_index + 1) % self.photo_paths.len();
                    self.last_photo_rotate = Instant::now();
                    self.load_current_photo_bytes();
                    changed = true;
                }
            }
            BuiltinWidgetKind::Notifications => {
                let store = xz_core::load_shared_notifications();
                if store.revision != self.notif_revision
                    || store.items.len() != self.notif_items.len()
                {
                    self.notif_items = store.items;
                    self.notif_revision = store.revision;
                    changed = true;
                }
            }
            BuiltinWidgetKind::WidgetStack => {
                let prev_focus = self.focus_remaining_secs;
                self.step_focus_timer();
                if self.focus_running || self.focus_remaining_secs != prev_focus {
                    changed = true;
                }
                let child = self.active_stack_child();
                match child {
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
                    BuiltinWidgetKind::MiniMedia => {
                        let (playing, sig) = self.compute_media_signature();
                        if playing || sig != self.last_media_sig {
                            self.last_media_sig = sig;
                            changed = true;
                        }
                    }
                    BuiltinWidgetKind::Photos => {
                        if !self.photos_paused
                            && self.last_photo_rotate.elapsed() >= Duration::from_secs(45)
                            && self.photo_paths.len() > 1
                        {
                            self.photo_index = (self.photo_index + 1) % self.photo_paths.len();
                            self.last_photo_rotate = Instant::now();
                            self.load_current_photo_bytes();
                            changed = true;
                        }
                    }
                    BuiltinWidgetKind::AppLauncher => {
                        self.enqueue_missing_icons();
                    }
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
                        if self.todos != todos {
                            self.todos = todos;
                            changed = true;
                        }
                    }
                    BuiltinWidgetKind::Notifications => {
                        let store = xz_core::load_shared_notifications();
                        if store.revision != self.notif_revision
                            || store.items.len() != self.notif_items.len()
                        {
                            self.notif_items = store.items;
                            self.notif_revision = store.revision;
                            changed = true;
                        }
                    }
                    BuiltinWidgetKind::Clipboard => {
                        let store = xz_core::load_shared_clipboard();
                        if store.revision != self.shared_clipboard.revision
                            || store.entries.len() != self.shared_clipboard.entries.len()
                            || store.pinned.len() != self.shared_clipboard.pinned.len()
                        {
                            self.shared_clipboard = store;
                            changed = true;
                        }
                    }
                    BuiltinWidgetKind::GeminiChat => {
                        if !self.ai_generating {
                            changed |= self.reload_shared_ai_chat();
                        }
                    }
                    BuiltinWidgetKind::Storage => {
                        let vols = xz_bridges::system::list_disk_volumes();
                        if self.disk_volumes != vols {
                            self.disk_volumes = vols;
                            changed = true;
                        }
                    }
                    BuiltinWidgetKind::Countdown | BuiltinWidgetKind::ClockCalendar => {
                        let cds = xz_core::load_countdowns();
                        if self.countdowns != cds {
                            self.countdowns = cds;
                        }
                        changed = true;
                    }
                    BuiltinWidgetKind::Weather | BuiltinWidgetKind::SunArc => {
                        if child == BuiltinWidgetKind::SunArc {
                            let clk = current_clock_datetime(&self.app_cfg.personalization.clock);
                            let minute_of_day = u32::from(clk.hour24) * 60 + u32::from(clk.minute);
                            if minute_of_day != self.last_clock_minute {
                                self.last_clock_minute = minute_of_day;
                                changed = true;
                            }
                        }
                        if self.last_weather_fetch.elapsed() >= Duration::from_secs(30 * 60) {
                            self.spawn_weather_fetch(false);
                        }
                    }
                    _ => {
                        changed = true;
                    }
                }
            }
        }
        changed
    }

    fn begin_close(&mut self) -> bool {
        if !self.app_cfg.personalization.enable_liquid_motion || self.closing {
            return false;
        }
        self.closing = true;
        self.lifecycle_spring.target = 0.0;
        self.last_step = Instant::now();
        self.graphics.release_gpu_backdrop();
        true
    }

    fn handle_event(&mut self, event: Event) -> Result<bool> {
        match event {
            Event::Close => {
                return Ok(self.begin_close());
            }
            Event::RawKeyDown(vk) if self.ai_input_focused => {
                match self.ai_input.handle_keydown(vk) {
                    crate::ime_input::TextKeyOutcome::Submit => {
                        let prompt = self.ai_input.text.trim().to_owned();
                        if !prompt.is_empty() && !self.ai_generating {
                            self.ai_input.clear();
                            self.send_ai_prompt(prompt);
                        }
                    }
                    crate::ime_input::TextKeyOutcome::Cancel => {
                        self.set_ai_input_focus(false);
                    }
                    crate::ime_input::TextKeyOutcome::Changed
                    | crate::ime_input::TextKeyOutcome::None => {}
                }
            }
            Event::Char(unit) if self.ai_input_focused => {
                self.ai_input.push_utf16_unit(unit);
            }
            Event::ImeComp(comp) if self.ai_input_focused => {
                self.ai_input.set_ime_comp(comp);
            }
            Event::ImeEnd if self.ai_input_focused => {
                self.ai_input.clear_ime_comp();
            }
            Event::Deactivate => {
                self.set_ai_input_focus(false);
            }
            Event::RawKeyDown(_) | Event::Char(_) | Event::ImeComp(_) | Event::ImeEnd => {}
            Event::NotificationsChanged => {
                if matches!(
                    self.kind,
                    BuiltinWidgetKind::Notifications | BuiltinWidgetKind::WidgetStack
                ) {
                    self.reload_shared_notifications();
                }
            }
            Event::ClipboardChanged => {
                if matches!(
                    self.kind,
                    BuiltinWidgetKind::Clipboard | BuiltinWidgetKind::WidgetStack
                ) {
                    self.shared_clipboard = xz_core::load_shared_clipboard();
                }
            }
            Event::LyricsHotkey => {
                if self.kind == BuiltinWidgetKind::DesktopLyrics {
                    let next_lock = !self.app_cfg.personalization.desktop_lyrics_locked;
                    self.mutate_lyrics_pref(|p| p.desktop_lyrics_locked = next_lock);
                    self.click_through = next_lock;
                    let lang = xz_core::UiLang::from_code(&self.app_cfg.general.language);
                    self.set_status(if next_lock {
                        xz_core::tr(
                            lang,
                            "已锁定穿透（Ctrl+Alt+L 或中键解锁）",
                            "Locked (Ctrl+Alt+L or middle-click to unlock)",
                        )
                    } else {
                        xz_core::tr(lang, "已解锁桌面歌词", "Desktop Lyrics Unlocked")
                    });
                }
            }
            Event::LyricsMiddleUnlock => {
                if self.kind == BuiltinWidgetKind::DesktopLyrics
                    && self.app_cfg.personalization.desktop_lyrics_locked
                {
                    self.toggle_lyrics_middle_lock();
                    self.click_through = false;
                }
            }
            Event::MiddleDown => {
                if self.kind == BuiltinWidgetKind::DesktopLyrics
                    && !self.app_cfg.personalization.desktop_lyrics_locked
                {
                    self.toggle_lyrics_middle_lock();
                    self.click_through = self.app_cfg.personalization.desktop_lyrics_locked;
                }
            }
            Event::Paint => {}
            Event::DpiChanged(new_dpi, suggested) => {
                if new_dpi >= 96 {
                    self.dpi = new_dpi;
                    if suggested.right > suggested.left && suggested.bottom > suggested.top {
                        self.pos = POINT {
                            x: suggested.left,
                            y: suggested.top,
                        };
                        self.pos_spring_x = SpringChannel::new(self.pos.x as f32);
                        self.pos_spring_y = SpringChannel::new(self.pos.y as f32);
                    }
                    if let Some(drag) = self.drag.as_mut() {
                        let mut cur = POINT::default();
                        let _ = unsafe { GetCursorPos(&mut cur) };
                        drag.origin_cursor = cur;
                        drag.origin_pos = self.pos;
                        drag.origin_size = self.size_dp;
                        if !drag.resizing && drag.file_drag_idx.is_none() {
                            drag.sibling_rects =
                                crate::widget_snap::collect_sibling_widget_rects(self.hwnd);
                        }
                    }
                    let _ = self.sync_window_rect();
                }
            }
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
                if self.media_scrub_frac.is_some() {
                    if let Some(bar) = self.media_scrub_rect {
                        let frac = ((local.0 - bar.left) / (bar.right - bar.left).max(1.0))
                            .clamp(0.0, 1.0);
                        self.media_scrub_frac = Some(frac);
                    }
                    return Ok(true);
                }
                if self.media_vol_dragging {
                    if let Some(bar) = self.media_vol_rect {
                        let frac = ((local.0 - bar.left) / (bar.right - bar.left).max(1.0))
                            .clamp(0.0, 1.0);
                        self.apply_media_volume_frac(frac);
                    }
                    return Ok(true);
                }
                let active_drag = self.drag.as_ref().map(|d| {
                    (
                        d.origin_cursor,
                        d.origin_pos,
                        d.origin_size,
                        d.resizing,
                        d.file_drag_idx,
                        d.moved,
                    )
                });
                if let Some((
                    origin_cursor,
                    origin_pos,
                    origin_size,
                    resizing,
                    file_drag_idx,
                    was_moved,
                )) = active_drag
                {
                    let mut cur = POINT::default();
                    if unsafe { GetCursorPos(&mut cur) }.is_ok() {
                        let dx = cur.x - origin_cursor.x;
                        let dy = cur.y - origin_cursor.y;
                        let dist_px = (dx as f32).hypot(dy as f32);
                        if let Some(fidx) = file_drag_idx {
                            if dist_px >= 6.0 * sc {
                                self.drag = None;
                                unsafe {
                                    if GetCapture() == self.hwnd {
                                        let _ = ReleaseCapture();
                                    }
                                }
                                if let Some(entry) = self.folder_entries.get(fidx).cloned() {
                                    let outcome =
                                        crate::ole_dnd::start_file_drag_out(&[entry.path]);
                                    if outcome.moved {
                                        self.refresh_data();
                                    } else if outcome.dropped {
                                        self.set_status("已拖出文件");
                                    }
                                }
                                DW_EVENTS.with_borrow_mut(Vec::clear);
                                return Ok(true);
                            }
                            return Ok(true);
                        }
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
                                self.size_spring_w = SpringChannel::new(self.size_dp.0);
                                self.size_spring_h = SpringChannel::new(self.size_dp.1);
                                // Manual resize releases locked weather/media tier presets so the
                                // card adapts smoothly to any user-chosen aspect ratio.
                                self.config.weather_layout_mode = 0;
                                self.config.media_layout_tier = 0;
                                self.config.compact_style = false;
                            } else {
                                let (work, dpi) = work_area_for(cur);
                                let (w_dp, h_dp) = self.visible_dp();
                                let phys = ((w_dp * sc).ceil() as i32, (h_dp * sc).ceil() as i32);
                                let raw_x = origin_pos.x + dx;
                                let raw_y = origin_pos.y + dy;
                                let alt_held = unsafe { GetAsyncKeyState(VK_MENU.0 as i32) } < 0;
                                let bypass_snap = alt_held || !self.config.grid_snap;
                                let snap = if let Some(d) = self.drag.as_mut() {
                                    let out = d.snap_state.update(
                                        (raw_x, raw_y),
                                        phys,
                                        work,
                                        &d.sibling_rects,
                                        dpi,
                                        bypass_snap,
                                    );
                                    d.snap_anchors = (out.anchor_x, out.anchor_y);
                                    out
                                } else {
                                    crate::widget_snap::MagneticSnapOutcome {
                                        x: raw_x,
                                        y: raw_y,
                                        ..Default::default()
                                    }
                                };
                                let motion_on = self.app_cfg.personalization.enable_liquid_motion;
                                // Keep free dragging and immediate post-breakaway strictly 1:1
                                // locked to cursor coordinates (0-frame lag). Only apply a crisp
                                // high-stiffness spring during the brief magnetic lock-in onto an
                                // invisible guide, and NEVER reset `self.last_step` here (doing so
                                // starves spring dt under 125-1000Hz mice).
                                let (chase_x, chase_y) = if let Some(d) = self.drag.as_mut() {
                                    d.snap_chase.0 = motion_on
                                        && snap.is_snapped_x()
                                        && (self.pos_spring_x.value - snap.x as f32).abs() > 1.5;
                                    d.snap_chase.1 = motion_on
                                        && snap.is_snapped_y()
                                        && (self.pos_spring_y.value - snap.y as f32).abs() > 1.5;
                                    d.snap_chase
                                } else {
                                    (false, false)
                                };
                                self.pos_spring_x.target = snap.x as f32;
                                self.pos_spring_y.target = snap.y as f32;
                                if chase_x {
                                    if snap.just_snapped_x {
                                        let dir =
                                            (snap.x as f32 - self.pos_spring_x.value).signum();
                                        self.pos_spring_x.velocity += dir * 320.0 * sc;
                                    }
                                } else {
                                    self.pos_spring_x = SpringChannel::new(snap.x as f32);
                                }
                                if chase_y {
                                    if snap.just_snapped_y {
                                        let dir =
                                            (snap.y as f32 - self.pos_spring_y.value).signum();
                                        self.pos_spring_y.velocity += dir * 320.0 * sc;
                                    }
                                } else {
                                    self.pos_spring_y = SpringChannel::new(snap.y as f32);
                                }
                                if motion_on && (snap.just_snapped_x || snap.just_snapped_y) {
                                    self.press_spring.target = 100.0;
                                    self.press_spring.velocity = -42.0;
                                } else if !self.press_spring.is_moving() {
                                    self.press_spring = SpringChannel::new(100.0);
                                }
                                self.pos = POINT {
                                    x: self.pos_spring_x.value.round() as i32,
                                    y: self.pos_spring_y.value.round() as i32,
                                };
                                // 推迟至本帧呈现点与 `draw()` 原子同帧执行 `move_window_pos_only()`，
                                // 避免高频 WM_MOUSEMOVE 抢跑位移与 GPU 折射帧相位失步。
                            }
                            if resizing {
                                self.sync_window_rect()?;
                            }
                        }
                    }
                }
            }
            Event::Leave => {
                self.pointer = None;
                self.hover_spring.target = 0.0;
                self.tracking = false;
                self.leave_since = Some(Instant::now());
                if !self.media_vol_dragging && self.media_scrub_frac.is_none() {
                    self.pressed_hit = None;
                }
                DW_RESIZE_CURSOR.set(false);
            }
            Event::Down(pt) => {
                let sc = self.scale();
                let local = (pt.x as f32 / sc, pt.y as f32 / sc);
                self.pointer = Some(local);
                self.hover_spring.target = 1.0;
                let alt_held = unsafe { GetAsyncKeyState(VK_MENU.0 as i32) } < 0;
                let hit_scrub_first =
                    !alt_held && matches!(self.hit_at(local), Some(HitAction::MediaSeek(_)));
                let resizing = !hit_scrub_first && self.in_resize_corner(local);
                let hit_now = if !resizing && !alt_held {
                    self.hit_at(local)
                } else {
                    None
                };
                self.pressed_hit = hit_now.clone();
                if let Some(HitAction::MediaSeek(frac)) = hit_now {
                    let exact = self
                        .media_scrub_rect
                        .map(|bar| media_scrub_fraction(local.0, bar))
                        .unwrap_or(frac);
                    self.media_seek_optimistic = None;
                    self.media_scrub_frac = Some(exact.clamp(0.0, 1.0));
                    unsafe { SetCapture(self.hwnd) };
                    return Ok(true);
                }
                if let Some(HitAction::MediaSetVolume(frac)) = hit_now {
                    let exact = self
                        .media_vol_rect
                        .map(|bar| media_scrub_fraction(local.0, bar))
                        .unwrap_or(frac);
                    self.media_vol_dragging = true;
                    self.apply_media_volume_frac(exact);
                    unsafe { SetCapture(self.hwnd) };
                    return Ok(true);
                }
                let file_drag_idx = if self.effective_kind() == BuiltinWidgetKind::FileBox
                    && !self.config.collapsed
                    && !resizing
                    && !alt_held
                {
                    match hit_now {
                        Some(HitAction::FileSelect(idx)) => Some(idx),
                        _ => None,
                    }
                } else {
                    None
                };
                if !resizing {
                    self.trigger_press_bounce();
                }
                let mut cur = POINT::default();
                let _ = unsafe { GetCursorPos(&mut cur) };
                let sibling_rects = if !resizing && file_drag_idx.is_none() {
                    crate::widget_snap::collect_sibling_widget_rects(self.hwnd)
                } else {
                    Vec::new()
                };
                self.drag = Some(DragOp {
                    origin_cursor: cur,
                    origin_pos: self.pos,
                    origin_size: self.size_dp,
                    resizing,
                    file_drag_idx,
                    moved: false,
                    sibling_rects,
                    snap_state: crate::widget_snap::MagneticSnapState::new(),
                    snap_anchors: (None, None),
                    snap_chase: (false, false),
                });
                unsafe { SetCapture(self.hwnd) };
            }
            Event::CancelCapture => {
                self.pressed_hit = None;
                self.media_scrub_frac = None;
                self.media_vol_dragging = false;
                if self.drag.take().is_some() {
                    self.persist();
                }
                DW_RESIZE_CURSOR.set(false);
                unsafe {
                    if GetCapture() == self.hwnd {
                        let _ = ReleaseCapture();
                    }
                }
            }
            Event::Up(pt) => {
                self.pressed_hit = None;
                if let Some(frac) = self.media_scrub_frac.take() {
                    let clamped = frac.clamp(0.0, 1.0);
                    self.media_seek_optimistic =
                        Some((clamped, Instant::now() + Duration::from_millis(1200)));
                    unsafe {
                        if GetCapture() == self.hwnd {
                            let _ = ReleaseCapture();
                        }
                    }
                    let _ = self.handle_click_action(HitAction::MediaSeek(clamped));
                    return Ok(true);
                }
                if self.media_vol_dragging {
                    self.media_vol_dragging = false;
                    unsafe {
                        if GetCapture() == self.hwnd {
                            let _ = ReleaseCapture();
                        }
                    }
                    return Ok(true);
                }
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
                        let mut cur = self.pos;
                        let _ = unsafe { GetCursorPos(&mut cur) };
                        let (work, _) = work_area_for(cur);
                        let (w_dp, h_dp) = self.visible_dp();
                        let sc = self.scale();
                        let phys = ((w_dp * sc).ceil() as i32, (h_dp * sc).ceil() as i32);
                        // Only settle onto invisible alignment lines that remained locked at release;
                        // if the user dragged past the breakaway limit, preserve exact drop pixels.
                        let min_x = work.left;
                        let max_x = (work.right - phys.0).max(work.left);
                        let min_y = work.top;
                        let max_y = (work.bottom - phys.1).max(work.top);
                        let sx = drag
                            .snap_anchors
                            .0
                            .unwrap_or_else(|| self.pos_spring_x.target.round() as i32)
                            .clamp(min_x, max_x);
                        let sy = drag
                            .snap_anchors
                            .1
                            .unwrap_or_else(|| self.pos_spring_y.target.round() as i32)
                            .clamp(min_y, max_y);
                        self.pos_spring_x.target = sx as f32;
                        self.pos_spring_y.target = sy as f32;
                        if !self.app_cfg.personalization.enable_liquid_motion {
                            self.pos_spring_x = SpringChannel::new(sx as f32);
                            self.pos_spring_y = SpringChannel::new(sy as f32);
                            self.pos = POINT { x: sx, y: sy };
                            let _ = self.sync_window_rect();
                        } else {
                            let _ = self.move_window_pos_only();
                        }
                        self.dock_edge = detect_dock_edge(POINT { x: sx, y: sy }, phys, work);
                        self.last_step = Instant::now();
                        let prev = self.pos;
                        self.pos = POINT { x: sx, y: sy };
                        self.persist();
                        if self.app_cfg.personalization.enable_liquid_motion {
                            self.pos = prev;
                        }
                    } else {
                        self.persist();
                    }
                } else {
                    let sc = self.scale();
                    let local = (pt.x as f32 / sc, pt.y as f32 / sc);
                    self.handle_click(local)?;
                }
            }
            Event::Escape => {
                if self.selected_file.is_some() {
                    self.selected_file = None;
                } else if self.effective_kind() == BuiltinWidgetKind::FileBox
                    && self.folder_path != self.root_folder_path
                {
                    self.navigate_parent_dir();
                }
            }
            Event::NavigateBack => {
                if self.effective_kind() == BuiltinWidgetKind::FileBox
                    && self.folder_path != self.root_folder_path
                {
                    self.navigate_parent_dir();
                }
            }
            Event::Double(pt) => {
                let sc = self.scale();
                let local = (pt.x as f32 / sc, pt.y as f32 / sc);
                let hit = self.hit_at(local);
                if self.effective_kind() == BuiltinWidgetKind::Weather
                    && !self.config.collapsed
                    && !matches!(
                        hit,
                        Some(
                            HitAction::WeatherOpenCities
                                | HitAction::WeatherSearchCity
                                | HitAction::WeatherCycleCity(_)
                                | HitAction::ToggleFold
                                | HitAction::CycleTheme
                                | HitAction::StackToggleEdit
                                | HitAction::StackSelect(_)
                                | HitAction::StackToggleMember(_)
                                | HitAction::StackMoveMember(_, _)
                        )
                    )
                {
                    let _ = self.cycle_weather_mode();
                } else if self.effective_kind() == BuiltinWidgetKind::MiniMedia
                    && !self.config.collapsed
                    && !self.media_audio_menu_open
                    && !matches!(
                        hit,
                        Some(
                            HitAction::MediaPrev
                                | HitAction::MediaPlayPause
                                | HitAction::MediaNext
                                | HitAction::MediaSeek(_)
                                | HitAction::MediaSetVolume(_)
                                | HitAction::MediaToggleMute
                                | HitAction::MediaToggleOutputs
                                | HitAction::MediaSelectOutput(_)
                                | HitAction::MediaCycleSession
                                | HitAction::MediaCycleSleepTimer
                                | HitAction::MediaActivateSource
                                | HitAction::ToggleFold
                                | HitAction::CycleTheme
                                | HitAction::StackToggleEdit
                                | HitAction::StackSelect(_)
                                | HitAction::StackToggleMember(_)
                                | HitAction::StackMoveMember(_, _)
                        )
                    )
                {
                    let _ = self.handle_click_action(HitAction::MediaCycleTier);
                } else if local.1 <= HEADER_H
                    && self.kind != BuiltinWidgetKind::DesktopLyrics
                    && hit.is_none()
                {
                    self.set_collapsed(!self.config.collapsed);
                    self.sync_window_rect()?;
                    self.persist();
                } else if self.effective_kind() == BuiltinWidgetKind::FileBox {
                    if let Some(HitAction::FileSelect(idx)) = hit {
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
                } else if self.effective_kind() == BuiltinWidgetKind::Notifications {
                    // Double-click notification card -> activate target Windows app & animate dismiss!
                    if let Some(HitAction::NotifToggleExpand(id)) = hit {
                        self.open_shared_notification(&id);
                    }
                } else if self.effective_kind() == BuiltinWidgetKind::StickyNote && hit.is_none() {
                    let _ = self.handle_click_action(HitAction::StickyNoteEdit);
                } else if self.effective_kind() == BuiltinWidgetKind::Photos
                    && matches!(hit, None | Some(HitAction::PhotoNext))
                {
                    if let Some(path) = self
                        .photo_paths
                        .get(self.photo_index % self.photo_paths.len().max(1))
                    {
                        let _ = open_path_in_shell(path);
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
                // Smart Stack switches pages ONLY when cursor hovers the right-edge pagination dots rail.
                if self.kind == BuiltinWidgetKind::WidgetStack && !self.stack_editing {
                    let (w, h) = self.visible_dp();
                    let dots_zone = self.stack_dots_zone(w, h);
                    if self
                        .pointer
                        .is_some_and(|(px, py)| dots_zone.contains(px, py))
                    {
                        if delta < 0 {
                            self.switch_stack_page(1);
                        } else if delta > 0 {
                            self.switch_stack_page(-1);
                        }
                        return Ok(true);
                    }
                }
                if self.effective_kind() == BuiltinWidgetKind::Weather
                    && !self.config.saved_cities.is_empty()
                {
                    let step = if delta < 0 { 1 } else { -1 };
                    self.handle_click_action(HitAction::WeatherCycleCity(step))?;
                    return Ok(true);
                }
                if self.effective_kind() == BuiltinWidgetKind::MiniMedia {
                    if let Some(rt) = &self.runtime {
                        let cur_vol = rt
                            .lock()
                            .ok()
                            .map(|s| i32::from(s.system.volume_percent))
                            .unwrap_or(50);
                        let step = if delta > 0 { 4 } else { -4 };
                        let next_vol = (cur_vol + step).clamp(0, 100) as u8;
                        apply_audio_command(rt, AudioCommand::SetVolume(next_vol));
                        self.media_vol_hud = Some((
                            next_vol,
                            false,
                            Instant::now() + Duration::from_millis(1650),
                        ));
                    }
                    return Ok(true);
                }
                if self.effective_kind() == BuiltinWidgetKind::QuickControls
                    && self
                        .pointer
                        .zip(self.quick_brightness_rect)
                        .is_some_and(|((px, py), r)| r.contains(px, py))
                {
                    let step = if delta > 0 { 10 } else { -10 };
                    let _ = self.handle_click_action(HitAction::QuickBrightnessStep(step));
                    return Ok(true);
                }
                if self.effective_kind() == BuiltinWidgetKind::ClockCalendar {
                    let step = if delta < 0 {
                        1
                    } else if delta > 0 {
                        -1
                    } else {
                        0
                    };
                    if step != 0 {
                        self.calendar_month_offset =
                            (self.calendar_month_offset + step).clamp(-120, 120);
                        // Smooth physical slide-in transition for monthly calendar scrolling
                        self.calendar_slide_spring.value = step as f32 * 24.0;
                        self.calendar_slide_spring.target = 0.0;
                        self.calendar_slide_spring.velocity = -(step as f32) * 110.0;
                        self.last_step = Instant::now();
                    }
                    return Ok(true);
                }
                self.scroll_spring.target = (self.scroll_spring.target
                    - f32::from(delta) / 120.0 * 44.0)
                    .clamp(0.0, 2400.0);
                if !self.app_cfg.personalization.enable_liquid_motion {
                    self.scroll_spring.value = self.scroll_spring.target;
                    self.scroll = self.scroll_spring.value;
                }
            }
            Event::DropFiles(paths) if self.effective_kind() == BuiltinWidgetKind::FileBox => {
                match copy_dropped_files_into_folder(&paths, &self.folder_path) {
                    Ok(copied) => {
                        self.set_status(format!("已收纳 {} 项至文件夹", copied.len()));
                        self.refresh_data();
                    }
                    Err(e) => self.set_status(format!("收纳失败：{e}")),
                }
            }
            Event::DropFiles(paths) if self.effective_kind() == BuiltinWidgetKind::AppLauncher => {
                let mut added = 0usize;
                for p in paths {
                    let target = p.to_string_lossy().into_owned();
                    if self
                        .config
                        .launcher_items
                        .iter()
                        .any(|i| i.target == target)
                    {
                        continue;
                    }
                    let name = p
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("应用")
                        .chars()
                        .take(16)
                        .collect();
                    self.config
                        .launcher_items
                        .push(xz_core::LauncherShortcut { name, target });
                    added += 1;
                }
                if added > 0 {
                    self.config.launcher_items.truncate(16);
                    self.persist();
                    self.enqueue_missing_icons();
                    self.set_status(format!("已固定 {added} 个快捷启动项"));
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
        self.handle_click_action(action)
    }

    fn handle_click_action(&mut self, action: HitAction) -> Result<()> {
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
            HitAction::TodoAddManual => {
                if let Some(text) = self.open_native_text_input_dialog(
                    "新建提醒事项",
                    "输入待办内容（支持中文，回车确认）：",
                    "",
                    false,
                ) {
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
                        self.set_status("已新建提醒事项");
                    }
                }
            }
            HitAction::TodoClearDone => {
                let before = self.todos.len();
                self.todos.retain(|t| !t.done);
                if self.todos.len() != before {
                    let _ = save_todos(&self.todos);
                    self.set_status("已清理已完成事项");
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
            HitAction::MediaSetVolume(frac) => {
                self.apply_media_volume_frac(frac);
            }
            HitAction::MediaToggleMute => {
                if let Some(rt) = &self.runtime {
                    let (vol, next_muted) = rt
                        .lock()
                        .ok()
                        .map(|s| (s.system.volume_percent, !s.system.muted))
                        .unwrap_or((50, true));
                    apply_audio_command(rt, AudioCommand::ToggleMute);
                    self.media_vol_hud = Some((
                        vol,
                        next_muted,
                        Instant::now() + Duration::from_millis(1650),
                    ));
                }
            }
            HitAction::MediaActivateSource => {
                if let Some(c) = &self.media_ctrl {
                    c.send(MediaCommand::ActivateSourceApp);
                }
            }
            HitAction::MediaToggleOutputs => {
                self.media_audio_menu_open = !self.media_audio_menu_open;
                if self.media_audio_menu_open {
                    self.refresh_media_outputs();
                }
            }
            HitAction::MediaSelectOutput(id) => {
                if xz_bridges::audio_devices::set_default_audio_device(&id) {
                    self.refresh_media_outputs();
                    self.media_audio_menu_open = false;
                    self.set_status("已切换音频输出设备");
                }
            }
            HitAction::MediaCycleSession => {
                if let Some(c) = &self.media_ctrl {
                    c.send(MediaCommand::CycleSession(1));
                }
            }
            HitAction::MediaCycleTier => {
                let cur = self.resolve_media_tier(self.size_dp.0, self.size_dp.1);
                let next = match cur {
                    1 => 2,
                    2 => 3,
                    _ => 1,
                };
                self.apply_media_tier_size(next)?;
            }
            HitAction::MediaCycleSleepTimer => {
                if let (Some(c), Some(rt)) = (&self.media_ctrl, &self.runtime) {
                    let cur_mins = rt
                        .lock()
                        .ok()
                        .and_then(|s| s.sleep_timer_remaining_sec)
                        .map(|s| s.div_ceil(60));
                    let next = match cur_mins {
                        None => Some(MEDIA_SLEEP_PRESETS[0]),
                        Some(m) if m <= 15 => Some(MEDIA_SLEEP_PRESETS[1]),
                        Some(m) if m <= 30 => Some(MEDIA_SLEEP_PRESETS[2]),
                        Some(_) => None,
                    };
                    c.send(MediaCommand::SetSleepTimer(next));
                    if let Some(mins) = next {
                        self.set_status(format!("睡眠定时：{mins} 分钟"));
                    } else {
                        self.set_status("已关闭睡眠定时");
                    }
                }
            }
            HitAction::LyricsFontStep(delta) => {
                self.mutate_lyrics_pref(|p| {
                    p.desktop_lyrics_font_size =
                        (p.desktop_lyrics_font_size + delta).clamp(18.0, 44.0);
                });
            }
            HitAction::LyricsOffsetStep(delta_ms) => {
                self.mutate_lyrics_pref(|p| {
                    p.lyric_offset_ms = if delta_ms == 0 {
                        0
                    } else {
                        (p.lyric_offset_ms + delta_ms).clamp(-5000, 5000)
                    };
                });
                let ms = self.app_cfg.personalization.lyric_offset_ms;
                self.set_status(if ms == 0 {
                    "歌词偏移 0 ms（默认同步）".to_owned()
                } else {
                    format!("歌词偏移 {ms:+} ms")
                });
            }
            HitAction::LyricsToggleDual => {
                self.mutate_lyrics_pref(|p| {
                    p.desktop_lyrics_dual_line = !p.desktop_lyrics_dual_line;
                });
            }
            HitAction::LyricsToggleTrans => {
                self.mutate_lyrics_pref(|p| {
                    p.show_lyric_translation = !p.show_lyric_translation;
                });
            }
            HitAction::LyricsToggleTransparent => {
                self.mutate_lyrics_pref(|p| {
                    p.desktop_lyrics_transparent = !p.desktop_lyrics_transparent;
                });
            }
            HitAction::LyricsCycleColor => {
                self.mutate_lyrics_pref(|p| {
                    p.desktop_lyrics_color_preset =
                        (p.desktop_lyrics_color_preset + 1) % (LYRIC_COLOR_PRESETS.len() as u8);
                });
                let idx = usize::from(self.app_cfg.personalization.desktop_lyrics_color_preset)
                    % LYRIC_COLOR_PRESETS.len();
                self.set_status(format!("歌词配色：{}", LYRIC_COLOR_PRESETS[idx].2));
            }
            HitAction::LyricsToggleLock => {
                let next_lock = !self.app_cfg.personalization.desktop_lyrics_locked;
                self.mutate_lyrics_pref(|p| p.desktop_lyrics_locked = next_lock);
                self.click_through = next_lock;
                if next_lock {
                    self.set_status("已锁定鼠标穿透（Ctrl+Alt+L 解锁）");
                }
            }
            HitAction::LyricsClose => {
                if !self.begin_close() {
                    self.closing = true;
                    self.lifecycle_spring.value = 0.0;
                    self.lifecycle_spring.target = 0.0;
                    self.graphics.release_gpu_backdrop();
                }
            }
            HitAction::WorldClockToggleMode => {
                self.world_clock_analog = !self.world_clock_analog;
            }
            HitAction::QuickToggleDnd => {
                let next = !self.app_cfg.notifications.suppress_system_toasts;
                if let Ok(latest) = xz_core::update_config(|cfg| {
                    cfg.notifications.suppress_system_toasts = next;
                }) {
                    self.app_cfg = latest;
                }
                let _ = xz_bridges::dnd::set_managed_dnd(next);
                let _ = crate::RenderWakeup::ReloadConfig.post();
                self.set_status(if next {
                    "已开启灵动岛勿扰接管"
                } else {
                    "已恢复系统通知"
                });
            }
            HitAction::QuickLockScreen => {
                let _ = xz_bridges::system::lock_workstation();
            }
            HitAction::QuickBrightnessStep(delta) => {
                let effective_delta = if delta > 0 && self.quick_brightness_pct == Some(100) {
                    -70
                } else {
                    delta
                };
                if let Some(pct) = xz_bridges::system::adjust_display_brightness(effective_delta) {
                    self.quick_brightness_pct = Some(pct);
                    self.set_status(format!("屏幕亮度 {pct}%"));
                } else {
                    self.set_status("当前显示器不支持 DDC/CI 调光");
                }
            }
            HitAction::OpenTaskManager => {
                let _ = xz_bridges::system::open_task_manager();
            }
            HitAction::PhotoPrev => {
                if !self.photo_paths.is_empty() {
                    let len = self.photo_paths.len();
                    self.photo_index = (self.photo_index + len - 1) % len;
                    self.last_photo_rotate = Instant::now();
                    self.load_current_photo_bytes();
                }
            }
            HitAction::PhotoTogglePause => {
                self.photos_paused = !self.photos_paused;
            }
            HitAction::FocusToggleRun => {
                if self.focus_remaining_secs <= 0.5 {
                    self.focus_remaining_secs = self.focus_total_secs;
                }
                self.focus_running = !self.focus_running;
                self.focus_last_tick = Instant::now();
            }
            HitAction::FocusPreset(mins) => {
                self.config.focus_minutes = mins;
                self.focus_total_secs = f32::from(mins) * 60.0;
                self.focus_remaining_secs = self.focus_total_secs;
                self.focus_running = false;
                self.persist();
            }
            HitAction::FocusReset => {
                self.focus_running = false;
                self.focus_remaining_secs = self.focus_total_secs;
            }
            HitAction::StorageOpenDrive(mount) => {
                let _ = open_path_in_shell(std::path::Path::new(&mount));
            }
            HitAction::CountdownAdd => {
                if let Some(raw) = self.open_native_text_input_dialog(
                    "添加倒数日 / 日程",
                    "格式：事件名称 YYYY-MM-DD（例如：期末考试 2027-01-15）",
                    "",
                    false,
                ) {
                    let trimmed = raw.trim();
                    if let Some((title_part, date_part)) = trimmed.rsplit_once(' ') {
                        let date_str = date_part.trim();
                        let title_str = title_part.trim();
                        if !title_str.is_empty()
                            && xz_core::days_until_ymd(2000, 1, 1, date_str).is_some()
                        {
                            let accent =
                                COUNTDOWN_ACCENTS[self.countdowns.len() % COUNTDOWN_ACCENTS.len()];
                            self.countdowns.insert(
                                0,
                                xz_core::CountdownEvent {
                                    id: format!("cd-{}", unix_time_ms()),
                                    title: title_str.chars().take(32).collect(),
                                    target_date: date_str.to_owned(),
                                    accent_hex: accent,
                                },
                            );
                            let _ = xz_core::save_countdowns(&self.countdowns);
                            self.set_status("已添加倒数日");
                        } else {
                            self.set_status("请输入有效日期（YYYY-MM-DD）");
                        }
                    } else {
                        self.set_status("请用空格分隔事件名与 YYYY-MM-DD");
                    }
                }
            }
            HitAction::CountdownDelete(id) => {
                self.countdowns.retain(|e| e.id != id);
                let _ = xz_core::save_countdowns(&self.countdowns);
            }
            HitAction::ClipboardCopy(text) => {
                let _ = write_clipboard_text(text);
                self.set_status("已复制回剪贴板");
            }
            HitAction::ClipboardTogglePin(id) => {
                self.shared_clipboard = xz_bridges::clipboard::toggle_pin_shared_clipboard(&id);
            }
            HitAction::ClipboardClear => {
                self.shared_clipboard = xz_bridges::clipboard::clear_shared_clipboard_entries();
                self.set_status("已清空非置顶剪贴板记录");
            }
            HitAction::StickyNoteEdit => {
                if let Some(text) = self.open_native_text_input_dialog(
                    "编辑液态便签",
                    "支持多行中文输入，点击确定保存：",
                    &self.sticky_note.content,
                    true,
                ) {
                    self.sticky_note.content = text;
                    self.sticky_note.updated_ms = unix_time_ms();
                    self.sticky_note.color_idx = self.config.note_color_index;
                    let mut all = xz_core::load_sticky_notes();
                    if let Some(slot) = all.iter_mut().find(|n| n.id == self.sticky_note.id) {
                        *slot = self.sticky_note.clone();
                    } else {
                        all.push(self.sticky_note.clone());
                    }
                    let _ = xz_core::save_sticky_notes(&all);
                    self.set_status("便签已保存");
                }
            }
            HitAction::StickyNoteCycleColor => {
                self.config.note_color_index =
                    (self.config.note_color_index + 1) % (STICKY_NOTE_TINTS.len() as u8);
                self.sticky_note.color_idx = self.config.note_color_index;
                self.persist();
            }
            HitAction::LauncherOpen(target) => {
                match xz_bridges::app_launcher::launch_or_activate_shortcut(&target) {
                    Ok(()) => self.set_status(format!("正在打开 {target}")),
                    Err(err) => self.set_status(format!("打开失败：{err}")),
                }
            }
            HitAction::AiCompose => {
                if !self.ai_generating {
                    self.set_ai_input_focus(true);
                }
            }
            HitAction::AiSend => {
                let prompt = self.ai_input.text.trim().to_owned();
                if !prompt.is_empty() && !self.ai_generating {
                    self.ai_input.clear();
                    self.send_ai_prompt(prompt);
                } else if !self.ai_generating {
                    self.set_ai_input_focus(true);
                }
            }
            HitAction::AiStop => {
                if let Some(flag) = &self.ai_cancel {
                    flag.store(true, std::sync::atomic::Ordering::SeqCst);
                }
                self.ai_generating = false;
                self.set_status("已停止生成");
            }
            HitAction::AiClear => {
                if let Some(flag) = &self.ai_cancel {
                    flag.store(true, std::sync::atomic::Ordering::SeqCst);
                }
                self.ai_generating = false;
                self.ai_stream_rx = None;
                self.ai_messages.clear();
                self.ai_revision = self.ai_revision.wrapping_add(1);
                let _ = xz_core::save_shared_ai_chat(&xz_core::SharedAiChatStore {
                    revision: self.ai_revision,
                    messages: Vec::new(),
                });
                self.set_status("已清空对话");
            }
            HitAction::AiCycleModel => {
                let presets = xz_bridges::gemini::GEMINI_PRESET_MODELS;
                let cur_idx = presets
                    .iter()
                    .position(|(m, _)| *m == self.app_cfg.ai.model)
                    .unwrap_or(0);
                let next_model = presets[(cur_idx + 1) % presets.len()].0.to_owned();
                if let Ok(latest) = xz_core::update_config(|cfg| {
                    cfg.ai.model = next_model.clone();
                }) {
                    self.app_cfg = latest;
                }
                let _ = crate::RenderWakeup::ReloadConfig.post();
                self.set_status(format!("已切换模型：{next_model}"));
            }
            HitAction::AiCopyMessage(text) => {
                let _ = write_clipboard_text(text);
                self.set_status("已复制 AI 对话内容");
            }
            HitAction::ClockToggleStyle => {
                self.clock_digital = !self.clock_digital;
                self.set_status(if self.clock_digital {
                    "切换为瑞士数字时钟"
                } else {
                    "切换为经典模拟表盘"
                });
            }
            HitAction::QuickToggleMute => {
                if let Some(rt) = &self.runtime {
                    apply_audio_command(rt, AudioCommand::ToggleMute);
                }
            }
            HitAction::QuickToggleTopmost => {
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
            HitAction::QuickOpenSettings => {
                if let Ok(exe) = std::env::current_exe() {
                    let _ = std::process::Command::new(exe).arg("--settings").spawn();
                }
            }
            HitAction::PhotoNext => {
                if !self.photo_paths.is_empty() {
                    self.photo_index = (self.photo_index + 1) % self.photo_paths.len();
                    self.last_photo_rotate = Instant::now();
                    self.load_current_photo_bytes();
                }
            }
            HitAction::WeatherOpenCities => {
                self.open_weather_cities_manager(false);
            }
            HitAction::WeatherSearchCity => {
                self.open_weather_city_search_dialog();
            }
            HitAction::WeatherCycleCity(delta) => {
                let total = 1 + self.config.saved_cities.len();
                if total > 1 {
                    let prev_idx = self.config.active_city_index;
                    let prev_weather = self.weather.clone();
                    self.config.active_city_index = (self.config.active_city_index as isize + delta)
                        .rem_euclid(total as isize)
                        as usize;
                    let saved_opt = if self.config.active_city_index == 0 {
                        self.config.city = None;
                        None
                    } else {
                        let found = self
                            .config
                            .saved_cities
                            .get(self.config.active_city_index - 1)
                            .cloned();
                        self.config.city = found.as_ref().map(|c| c.name.clone());
                        found
                    };
                    if let Some(cached) = xz_bridges::weather::load_cached_weather_for_city(
                        saved_opt.as_ref(),
                        None,
                        self.active_weather_provider(),
                    ) {
                        self.weather = cached;
                    } else {
                        let target_name = saved_opt
                            .as_ref()
                            .map(|c| {
                                if !c.display_name.trim().is_empty() {
                                    c.display_name.clone()
                                } else {
                                    c.name.clone()
                                }
                            })
                            .unwrap_or_else(|| "我的位置".to_owned());
                        self.weather.city = target_name.clone();
                        self.weather.location_detail = target_name;
                        self.weather.condition_text = "更新中...".to_owned();
                    }
                    self.begin_weather_city_transition(
                        prev_weather,
                        prev_idx,
                        self.config.active_city_index,
                        delta as f32,
                    );
                    self.persist();
                    self.spawn_weather_fetch(false);
                }
            }
            HitAction::CalendarToggleDate(year, month, day) => {
                let key = format!("{year:04}-{month:02}-{day:02}");
                if !self.calendar_marked_dates.remove(&key) {
                    self.calendar_marked_dates.insert(key);
                }
                self.persist();
            }
            HitAction::CalendarResetMonth => {
                let dir = if self.calendar_month_offset > 0 {
                    -1.0
                } else {
                    1.0
                };
                self.calendar_month_offset = 0;
                self.calendar_slide_spring.value = dir * 24.0;
                self.calendar_slide_spring.target = 0.0;
                self.last_step = Instant::now();
            }
            HitAction::NotifToggleExpand(id) => {
                self.toggle_notification_expand(&id);
            }
            HitAction::NotifRemove(id) => {
                self.begin_dismiss_notification(&id);
            }
            HitAction::NotifClearAll => {
                self.clear_all_shared_notifications();
            }
            HitAction::NotifCopyOtp(code) => {
                let _ = write_clipboard_text(code.clone());
                let lang = xz_core::UiLang::from_code(&self.app_cfg.general.language);
                self.set_status(format!(
                    "{} {code}",
                    xz_core::tr(lang, "已复制验证码", "Copied code")
                ));
            }
            HitAction::NotifOpenUrl(url) => {
                if let Ok(valid) = xz_core::validate_public_https_url(&url) {
                    let _ = open_path_in_shell(std::path::Path::new(&valid));
                }
            }
            HitAction::StackSelect(idx) => {
                self.select_stack_index(idx);
            }
            HitAction::StackToggleEdit => {
                self.stack_editing = !self.stack_editing;
                self.scroll = 0.0;
                self.scroll_spring = SpringChannel::new(0.0);
                if self.stack_editing && self.size_dp.1 < 250.0 {
                    self.size_spring_h.target = 284.0;
                    self.last_step = Instant::now();
                } else if !self.stack_editing {
                    // Preserve unified Smart Stack dimensions after closing editor.
                    self.size_spring_w.target = self.size_dp.0.clamp(300.0, 460.0);
                    self.size_spring_h.target = self.size_dp.1.clamp(220.0, 440.0);
                    self.last_step = Instant::now();
                }
            }
            HitAction::StackToggleMember(id) => {
                if let Some(pos) = self.config.stack_items.iter().position(|x| x == &id) {
                    if self.config.stack_items.len() > 1 {
                        self.config.stack_items.remove(pos);
                        self.config.stack_active_index %= self.config.stack_items.len();
                    }
                } else {
                    self.config.stack_items.push(id);
                }
                self.persist();
            }
            HitAction::StackMoveMember(idx, delta) => {
                let len = self.config.stack_items.len();
                let target = idx as isize + delta;
                if idx < len && target >= 0 && (target as usize) < len {
                    self.config.stack_items.swap(idx, target as usize);
                    self.persist();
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
            if self.effective_kind() == BuiltinWidgetKind::FileBox && file_idx != self.selected_file
            {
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
            if self.effective_kind() == BuiltinWidgetKind::FileBox {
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
            if self.kind == BuiltinWidgetKind::ClockCalendar {
                items.push(MenuItem::section("时钟样式"));
                items.push(MenuItem::action(
                    45,
                    if self.clock_digital {
                        "切换为经典模拟表盘"
                    } else {
                        "切换为大号瑞士数字时钟"
                    },
                    false,
                ));
                items.push(MenuItem::Separator);
            }
            if self.kind == BuiltinWidgetKind::WidgetStack {
                items.push(MenuItem::section("智能堆叠"));
                items.push(MenuItem::action(50, "编辑堆叠组件列表", self.stack_editing));
                items.push(MenuItem::action(51, "切换下一个堆叠组件", false));
                items.push(MenuItem::Separator);
            }
            if matches!(
                self.effective_kind(),
                BuiltinWidgetKind::Weather | BuiltinWidgetKind::SunArc
            ) {
                items.push(MenuItem::section("天气与日照"));
                items.push(MenuItem::action(46, "立即刷新实时天气", false));
                items.push(MenuItem::action(53, "城市列表与编辑…", false));
                items.push(MenuItem::action(52, "搜索并添加城市/区县...", false));
                items.push(MenuItem::section("天气预报平台"));
                let cur_provider = self.active_weather_provider();
                for (i, prov) in xz_core::WeatherProvider::ALL.into_iter().enumerate() {
                    items.push(MenuItem::action(
                        75 + i,
                        prov.label(xz_core::UiLang::from_code(&self.app_cfg.general.language)),
                        cur_provider == prov,
                    ));
                }
                items.push(MenuItem::Separator);
            }
            if self.kind == BuiltinWidgetKind::DesktopLyrics {
                items.push(MenuItem::section("桌面歌词（QQ 音乐风格）"));
                items.push(MenuItem::action(
                    63,
                    "全透明无边框背景",
                    self.app_cfg.personalization.desktop_lyrics_transparent,
                ));
                items.push(MenuItem::action(
                    64,
                    "卡拉 OK 逐字扫色",
                    self.app_cfg.personalization.desktop_lyrics_karaoke,
                ));
                items.push(MenuItem::action(
                    65,
                    "双行 / 译文模式",
                    self.app_cfg.personalization.desktop_lyrics_dual_line,
                ));
                items.push(MenuItem::action(
                    66,
                    "锁定鼠标穿透（Ctrl+Alt+L 解锁）",
                    self.app_cfg.personalization.desktop_lyrics_locked,
                ));
                items.push(MenuItem::Separator);
                items.push(MenuItem::section(format!(
                    "歌词同步微调（当前 {:+} ms）",
                    self.app_cfg.personalization.lyric_offset_ms
                )));
                items.push(MenuItem::action(67, "歌词提前 50 ms（-50ms）", false));
                items.push(MenuItem::action(68, "歌词延后 50 ms（+50ms）", false));
                items.push(MenuItem::action(
                    69,
                    "恢复默认同步（0 ms）",
                    self.app_cfg.personalization.lyric_offset_ms == 0,
                ));
                items.push(MenuItem::Separator);
            }
            if self.kind == BuiltinWidgetKind::WorldClock {
                items.push(MenuItem::section("世界时钟城市组"));
                items.push(MenuItem::action(48, "切换城市预设组合", false));
                items.push(MenuItem::Separator);
            }
            if self.kind == BuiltinWidgetKind::Photos {
                items.push(MenuItem::section("照片精选"));
                items.push(MenuItem::action(49, "切换下一张照片", false));
                items.push(MenuItem::Separator);
            }
            let presets = self.kind.grid_presets();
            items.push(MenuItem::section(
                if self.effective_kind() == BuiltinWidgetKind::Weather {
                    "尺寸比例（双击卡片也可切换）"
                } else {
                    "尺寸比例（可自由拖拽调整）"
                },
            ));
            for (i, &span) in presets.iter().enumerate() {
                let checked = span.matches(self.size_dp.0, self.size_dp.1, 10.0);
                items.push(MenuItem::action(
                    80 + i,
                    self.kind.preset_menu_label(span),
                    checked,
                ));
            }
            items.push(MenuItem::action(35, "恢复默认大小", false));
            items.push(MenuItem::Separator);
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
            items.push(MenuItem::action(37, "悬浮窗设置…", false));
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
                    self.config.weather_layout_mode = 0;
                    self.config.media_layout_tier = 0;
                    self.config.compact_style = false;
                    let def = self.kind.default_grid_span();
                    self.apply_grid_span(def)?;
                    self.set_status(format!("已恢复默认大小（{}）", def.short_label()));
                }
                36 => {
                    self.config.auto_dock_edge = !self.config.auto_dock_edge;
                    if !self.config.auto_dock_edge {
                        self.dock_spring.target = 0.0;
                    }
                    self.persist();
                }
                37 => {
                    if let Ok(exe) = std::env::current_exe() {
                        let _ = std::process::Command::new(exe)
                            .args(["--settings", "--tab", "widgets"])
                            .spawn();
                    }
                }
                80..=89 => {
                    if let Some(&span) = self.kind.grid_presets().get(cmd - 80) {
                        self.apply_grid_span(span)?;
                        self.set_status(format!(
                            "已切换尺寸：{}",
                            self.kind.preset_menu_label(span)
                        ));
                    }
                }
                39 => return Ok(self.begin_close()),
                50 if self.kind == BuiltinWidgetKind::WidgetStack => {
                    self.stack_editing = !self.stack_editing;
                    if self.stack_editing && self.size_dp.1 < 250.0 {
                        self.size_spring_h.target = 276.0;
                    }
                }
                51 if self.kind == BuiltinWidgetKind::WidgetStack => {
                    self.switch_stack_page(1);
                }
                52 => {
                    self.open_weather_city_search_dialog();
                }
                53 => {
                    self.open_weather_cities_manager(false);
                }
                45 => {
                    self.clock_digital = !self.clock_digital;
                }
                46 => {
                    self.spawn_weather_fetch(true);
                    self.set_status("正在刷新实时天气…");
                }
                60..=62 if self.kind == BuiltinWidgetKind::MiniMedia => {
                    let tier = (cmd - 59) as u8;
                    self.apply_media_tier_size(tier)?;
                }
                63 if self.kind == BuiltinWidgetKind::DesktopLyrics => {
                    self.handle_click_action(HitAction::LyricsToggleTransparent)?;
                }
                64 if self.kind == BuiltinWidgetKind::DesktopLyrics => {
                    self.mutate_lyrics_pref(|p| {
                        p.desktop_lyrics_karaoke = !p.desktop_lyrics_karaoke
                    });
                }
                65 if self.kind == BuiltinWidgetKind::DesktopLyrics => {
                    self.handle_click_action(HitAction::LyricsToggleDual)?;
                }
                66 if self.kind == BuiltinWidgetKind::DesktopLyrics => {
                    self.handle_click_action(HitAction::LyricsToggleLock)?;
                }
                67 if self.kind == BuiltinWidgetKind::DesktopLyrics => {
                    self.handle_click_action(HitAction::LyricsOffsetStep(-50))?;
                }
                68 if self.kind == BuiltinWidgetKind::DesktopLyrics => {
                    self.handle_click_action(HitAction::LyricsOffsetStep(50))?;
                }
                69 if self.kind == BuiltinWidgetKind::DesktopLyrics => {
                    self.handle_click_action(HitAction::LyricsOffsetStep(0))?;
                }
                70..=72 if self.effective_kind() == BuiltinWidgetKind::Weather => {
                    self.apply_weather_mode((cmd - 69) as u8)?;
                }
                75..=79 => {
                    if let Some(&prov) = xz_core::WeatherProvider::ALL.get(cmd - 75) {
                        self.config.weather_provider = Some(prov);
                        self.persist();
                        self.spawn_weather_fetch(true);
                        self.set_status(format!("已切换天气平台：{}", prov.short_label()));
                    }
                }
                47 => {
                    self.config.compact_style = !self.config.compact_style;
                    if self.kind == BuiltinWidgetKind::Weather {
                        let span = if self.config.compact_style {
                            WidgetGridSpan::new(2, 2)
                        } else {
                            WidgetGridSpan::new(4, 4)
                        };
                        self.apply_grid_span(span)?;
                    } else if self.kind == BuiltinWidgetKind::MiniMedia {
                        let span = if self.config.compact_style {
                            WidgetGridSpan::new(2, 2)
                        } else {
                            WidgetGridSpan::new(4, 2)
                        };
                        self.apply_grid_span(span)?;
                    } else {
                        self.persist();
                    }
                }
                48 => {
                    let presets: &[&[&str]] = &[
                        &["上海", "东京", "伦敦", "纽约"],
                        &["上海", "新加坡", "迪拜", "巴黎"],
                        &["东京", "首尔", "悉尼", "洛杉矶"],
                    ];
                    let cur = self.config.world_cities.first().map(String::as_str);
                    let next_idx = match cur {
                        Some("上海")
                            if self.config.world_cities.get(1).map(String::as_str)
                                == Some("东京") =>
                        {
                            1
                        }
                        Some("上海") => 2,
                        _ => 0,
                    };
                    self.config.world_cities =
                        presets[next_idx].iter().map(|s| (*s).to_owned()).collect();
                    self.persist();
                }
                49 => {
                    if !self.photo_paths.is_empty() {
                        self.photo_index = (self.photo_index + 1) % self.photo_paths.len();
                        self.last_photo_rotate = Instant::now();
                        self.load_current_photo_bytes();
                    }
                }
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

    fn uses_continuous_live_ui(&self) -> bool {
        let eff = self.effective_kind();
        match eff {
            BuiltinWidgetKind::MiniMedia => matches!(
                &self.frame_rt,
                FrameRuntimeSnapshot::MiniMedia(snap) if snap.playing
            ),
            BuiltinWidgetKind::DesktopLyrics => {
                self.lyric_fx_animating
                    || matches!(
                        &self.frame_rt,
                        FrameRuntimeSnapshot::DesktopLyrics(snap) if snap.playing && snap.has_synced
                    )
            }
            BuiltinWidgetKind::FocusTimer => self.focus_running,
            _ => false,
        }
    }

    fn compute_ui_cache_sig(
        &self,
        phys: (i32, i32),
        light: bool,
        is_pure_black: bool,
        is_liquid_theme: bool,
        drag_translating: bool,
    ) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325_u64;
        let mut mix = |v: u64| {
            h ^= v;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        };
        mix(self.ui_dirty_epoch);
        mix(phys.0 as u64);
        mix(phys.1 as u64);
        mix(u64::from(self.dpi));
        mix(u64::from(light));
        mix(u64::from(self.adaptive_luma_light));
        mix(u64::from(is_pure_black));
        mix(self.config.opacity.to_bits() as u64);
        mix(self.config.active_city_index as u64);
        mix(u64::from(drag_translating));
        if is_liquid_theme && self.luma_grid_ready && !drag_translating {
            // Coarsely quantize perceptual backdrop luminance into 8 buckets (avoiding per-frame
            // RGB hash misses on live video wallpapers that would otherwise force slower 2-pass
            // offscreen recording every single frame).
            mix((self.smoothed_luma.clamp(0.0, 1.0) * 7.0).round() as u64);
            for &g in &self.smoothed_luma_grid {
                mix((g.clamp(0.0, 1.0) * 7.0).round() as u64);
            }
        }
        h
    }

    fn draw(&mut self) -> Result<()> {
        self.sync_dpi_from_hwnd();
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
        let is_liquid_theme = matches!(
            self.config.theme,
            WidgetTheme::LiquidGlassDark | WidgetTheme::LiquidGlassLight
        );
        // Dual-polarity vibrancy: over bright white or dark wallpaper backgrounds under
        // Liquid Glass, harmonize foreground ink so text stays effortlessly crisp.
        let effective_light = if is_liquid_theme {
            self.adaptive_luma_light
        } else {
            light
        };
        p.light = effective_light;
        p.accent = liuli.brand;
        p.ink = if is_liquid_theme && effective_light != light {
            if effective_light {
                color(0x0F172A, 0.96)
            } else {
                color(0xF8FAFC, 0.96)
            }
        } else {
            liuli.ink
        };
        p.muted = if is_liquid_theme && effective_light != light {
            if effective_light {
                color(0x334155, 0.84)
            } else {
                color(0xCBD5E1, 0.82)
            }
        } else {
            liuli.secondary
        };
        p.well = if is_liquid_theme && effective_light != light {
            if effective_light {
                color(0x0F172A, 0.08)
            } else {
                color(0xFFFFFF, 0.11)
            }
        } else {
            liuli.sub_surface
        };
        p.header = D2D1_COLOR_F {
            a: if effective_light { 0.12 } else { 0.09 },
            ..p.well
        };
        p.rim = liuli.rim_top;

        // Authentic macOS 26/27 continuous widget corner radius (24dp for cards, full pill for compact bar).
        let radius = if matches!(
            self.kind,
            BuiltinWidgetKind::DesktopLyrics | BuiltinWidgetKind::CompactStats
        ) {
            (h * 0.5).min(28.0)
        } else if self.config.collapsed {
            (h * 0.5).min(20.0)
        } else {
            24.0
        };

        let phys = ((w * sc).ceil() as i32, (h * sc).ceil() as i32);
        let win_pos = self.effective_window_pos(phys);
        let widget_rect = self.actual_physical_rect(win_pos, phys);
        let region = ScreenRect {
            x: widget_rect[0],
            y: widget_rect[1],
            width: (widget_rect[2] - widget_rect[0]).max(1),
            height: (widget_rect[3] - widget_rect[1]).max(1),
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

        // Capture per-frame `RuntimeSnapshot` data and optional album artwork bytes strictly
        // OUTSIDE `lock_gpu_frame()`, then release `runtime` before any GPU lock/upload so
        // `runtime` and `GpuLock` are 100% disjoint across all concurrent widget threads.
        self.prepare_frame_runtime_snapshot();

        let now_draw = Instant::now();
        let gpu_dt = now_draw
            .saturating_duration_since(self.last_gpu_draw)
            .as_secs_f32()
            .clamp(0.001, 0.1);
        self.last_gpu_draw = now_draw;

        let dock_t = self.dock_spring.value.clamp(0.0, 1.0);
        let transparent_lyrics = self.kind == BuiltinWidgetKind::DesktopLyrics
            && self.app_cfg.personalization.desktop_lyrics_transparent;
        // Real-time GPU HLSL physical glass (all themes including PureBlackGlass):
        // Desktop-locked widgets capture the pure desktop wallpaper layer directly via borderless
        // WGC (`Progman`/`WorkerW`), physically isolating them from upper application windows while
        // keeping 60-240Hz real-time drag refraction. Legacy builds without borderless WGC fall
        // back automatically to 0ms padded occlusion checks + Lag-1 clean wallpaper snapshots.
        let desktop_locked = self.is_desktop_locked();
        self.graphics.set_backdrop_source_mode(if desktop_locked {
            crate::gpu_backdrop::BackdropSourceMode::DesktopWallpaperOnly
        } else {
            crate::gpu_backdrop::BackdropSourceMode::CompositedScreen
        });
        let pure_wallpaper = desktop_locked && self.graphics.is_pure_wallpaper_active();
        let desktop_frozen = if desktop_locked && !pure_wallpaper {
            self.refresh_desktop_occlusion(widget_rect, now_draw)
        } else {
            self.occluded_by_app = false;
            self.occluded_cleared_at = None;
            self.clean_since = None;
            false
        };
        let freeze_blur = desktop_frozen && self.graphics.has_clean_liquid_blur();
        let commit_clean_blur = desktop_locked
            && !pure_wallpaper
            && !desktop_frozen
            && self.clean_since.is_some_and(|s| {
                now_draw.saturating_duration_since(s)
                    >= Duration::from_millis(DESKTOP_CLEAN_STABLE_MS)
            });
        let backdrop_disabled = !self.can_capture || transparent_lyrics || dock_t >= 0.72;
        if backdrop_disabled {
            self.graphics.release_gpu_backdrop();
        }
        let want_live = !backdrop_disabled && !desktop_frozen;
        let drag_translating = self.drag.as_ref().is_some_and(|d| d.moved && !d.resizing);
        self.graphics
            .set_gpu_backdrop_drag_fast_path(drag_translating);
        // Preload monitor wallpaper via WIC outside the GPU frame lock so disk I/O never stalls
        // sibling widget threads (skipped during live drag since cached wallpaper is already on GPU).
        if !transparent_lyrics && !freeze_blur && !drag_translating {
            self.graphics.prepare_gpu_wallpaper(widget_rect);
        }
        // Serialize the entire D3D11 liquid glass + Direct2D + Present frame on SharedGpuCore
        // so concurrent widget threads can never clobber shared immediate-context state.
        let _gpu_frame = self.graphics.lock_gpu_frame();
        let sizing_active = self.drag.as_ref().is_some_and(|d| d.resizing)
            || self.fold_spring.is_moving()
            || self.size_spring_w.is_moving()
            || self.size_spring_h.is_moving();
        if sizing_active {
            self.graphics
                .resize_at_least(phys.0.max(1) as u32, phys.1.max(1) as u32, self.dpi)?;
        } else {
            self.graphics.ensure_surface_size(
                phys.0.max(1) as u32,
                phys.1.max(1) as u32,
                self.dpi,
            )?;
        }
        let gp = &self.app_cfg.personalization;
        let mut applied_tint_rgba = [0.0f32; 4];
        let gpu_drawn = if !transparent_lyrics {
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
            // 依据实时桌面亮度自适应补足 Obsidian Glass / Frost Mist 护眼底膜，彻底改善液态玻璃文字可读性；
            // PureBlackGlass 同样走 GPU HLSL 管线（#000000 暗夜纯黑底膜 + 柔和微折射），支持 60-240Hz 实时拖拽透景。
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
                crate::liquid_shader::liquid_glass_tint_alpha(gp.liquid_glass_opacity, p.light)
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
                    tint_a = (tint_a + boost * 0.12).clamp(tint_a, 0.85);
                } else if p.light && self.smoothed_luma < 0.62 {
                    // Never inject a white sheen over dark/black regions; scale tint smoothly
                    // toward zero as the backdrop gets darker so black stays crystal-clear.
                    let bright_factor = ((self.smoothed_luma - 0.34) / 0.28).clamp(0.0, 1.0);
                    tint_a = (tint_a * bright_factor).clamp(0.0, 0.68);
                }
            }
            applied_tint_rgba = [tint_r, tint_g, tint_b, tint_a];
            let ptr_px = self
                .pointer
                .map(|(px, py)| [px * sc, py * sc])
                .unwrap_or([0.0, 0.0]);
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
            let dark_rim_atten = if !p.light {
                0.34 + ((self.smoothed_luma - 0.08) / 0.40).clamp(0.0, 1.0) * 0.66
            } else {
                1.0
            };
            let rim_top_rgba = if is_pure_black {
                [
                    rim_top.r,
                    rim_top.g,
                    rim_top.b,
                    (rim_top.a * 0.34 * dark_rim_atten).clamp(0.0, 0.22),
                ]
            } else {
                [
                    rim_top.r,
                    rim_top.g,
                    rim_top.b,
                    (rim_top.a * 0.56 * dark_rim_atten).clamp(0.0, 0.42),
                ]
            };
            let rim_bottom_rgba = if is_pure_black {
                [
                    liuli.rim_bottom.r,
                    liuli.rim_bottom.g,
                    liuli.rim_bottom.b,
                    (liuli.rim_bottom.a * 0.30 * dark_rim_atten).clamp(0.0, 0.16),
                ]
            } else {
                [
                    liuli.rim_bottom.r,
                    liuli.rim_bottom.g,
                    liuli.rim_bottom.b,
                    (liuli.rim_bottom.a * 0.48 * dark_rim_atten).clamp(0.0, 0.28),
                ]
            };
            let bounds_px = [
                0.5,
                0.5,
                (w * sc).min(phys.0 as f32) - 0.5,
                (h * sc).min(phys.1 as f32) - 0.5,
            ];
            let params = LiquidGlassParams {
                bounds_px,
                widget_screen_pos_px: [widget_rect[0], widget_rect[1]],
                dpi_scale: sc,
                corner_radius_px: radius * sc,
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
                // Zero-margin desktop widget HWND: disable external shadow so rounded corners
                // stay strictly Alpha=0 transparent with no clipped gray rectangular corners.
                shadow_alpha: 0.0,
                adaptive_light,
                pointer_px: ptr_px,
                glint_strength: if self.pointer.is_some() { 0.22 } else { 0.0 },
                live_blend: 1.0,
                engine: eff_engine,
                freeze_blur,
                commit_clean_blur,
                ..LiquidGlassParams::default()
            };
            let mut render_fb =
                self.graphics
                    .render_gpu_liquid_glass(widget_rect, want_live, gpu_dt, params);
            // Post-capture 0ms double-check (only needed on legacy DXGI fallback path when
            // borderless WGC is unavailable): if an upper window entered during capture, discard
            // and re-composite from the verified Lag-1 clean snapshot or static wallpaper.
            let pure_after = desktop_locked && self.graphics.is_pure_wallpaper_active();
            if want_live
                && desktop_locked
                && !pure_after
                && xz_bridges::environment::is_desktop_rect_occluded_padded(
                    self.hwnd.0 as isize,
                    widget_rect,
                    self.desktop_occlusion_pad_px(),
                )
            {
                self.occluded_by_app = true;
                self.occluded_cleared_at = None;
                self.clean_since = None;
                let fallback_freeze = self.graphics.has_clean_liquid_blur();
                let fallback_params = LiquidGlassParams {
                    bounds_px,
                    widget_screen_pos_px: [widget_rect[0], widget_rect[1]],
                    dpi_scale: sc,
                    corner_radius_px: radius * sc,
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
                    pointer_px: ptr_px,
                    glint_strength: if self.pointer.is_some() { 0.22 } else { 0.0 },
                    live_blend: 1.0,
                    engine: eff_engine,
                    freeze_blur: fallback_freeze,
                    commit_clean_blur: false,
                    ..LiquidGlassParams::default()
                };
                render_fb = self.graphics.render_gpu_liquid_glass(
                    widget_rect,
                    false,
                    gpu_dt,
                    fallback_params,
                );
            }
            if let Some(fb) = render_fb {
                self.last_live_poll = now_draw;
                self.gpu_crossfading = !self.occluded_by_app
                    && !freeze_blur
                    && fb.live_blend > 0.01
                    && fb.live_blend < 0.99;
                if !self.luma_grid_ready {
                    self.smoothed_luma = fb.luminance;
                    self.smoothed_luma_grid = fb.luma_grid;
                    self.smoothed_rgb_grid = fb.rgb_grid;
                    self.luma_grid_ready = true;
                } else {
                    self.smoothed_luma += (fb.luminance - self.smoothed_luma) * 0.36;
                    for (dst, &src) in self.smoothed_luma_grid.iter_mut().zip(fb.luma_grid.iter()) {
                        *dst = (*dst + (src - *dst) * 0.36).clamp(0.0, 1.0);
                    }
                    for (dst, &src) in self.smoothed_rgb_grid.iter_mut().zip(fb.rgb_grid.iter()) {
                        for ch in 0..3 {
                            dst[ch] = (dst[ch] + (src[ch] - dst[ch]) * 0.36).clamp(0.0, 1.0);
                        }
                    }
                }
                // Hysteresis over real-time GPU luminance prevents text flicker across edges,
                // applied synchronously BEFORE D2D text drawing for zero 1-frame lag.
                if self.smoothed_luma > 0.56 {
                    self.adaptive_luma_light = true;
                } else if self.smoothed_luma < 0.44 {
                    self.adaptive_luma_light = false;
                }
                if is_liquid_theme && self.adaptive_luma_light != p.light {
                    p.light = self.adaptive_luma_light;
                    p.ink = if p.light {
                        color(0x0F172A, 0.96)
                    } else {
                        color(0xF8FAFC, 0.96)
                    };
                    p.muted = if p.light {
                        color(0x1E293B, 0.88)
                    } else {
                        color(0xDCE4F0, 0.88)
                    };
                    p.well = if p.light {
                        color(0x0F172A, 0.08)
                    } else {
                        color(0xFFFFFF, 0.11)
                    };
                    p.header = D2D1_COLOR_F {
                        a: if p.light { 0.12 } else { 0.09 },
                        ..p.well
                    };
                    // 极性翻转同帧同步重算底膜与描边并复绘玻璃（命中模糊缓存 dt=0），消除 1 帧反相与对比度错配
                    let mut next_r = if p.light { 0.96 } else { 0.07 };
                    let mut next_g = if p.light { 0.97 } else { 0.09 };
                    let mut next_b = if p.light { 0.99 } else { 0.13 };
                    let mut next_a = crate::liquid_shader::liquid_glass_tint_alpha(
                        gp.liquid_glass_opacity,
                        p.light,
                    );
                    if !p.light && self.smoothed_luma > 0.44 {
                        let boost = ((self.smoothed_luma - 0.44) / 0.48).clamp(0.0, 1.0);
                        let mix = boost * 0.55;
                        next_r = next_r * (1.0 - mix) + 0.055 * mix;
                        next_g = next_g * (1.0 - mix) + 0.075 * mix;
                        next_b = next_b * (1.0 - mix) + 0.118 * mix;
                        next_a = (next_a + boost * 0.12).clamp(next_a, 0.85);
                    } else if p.light && self.smoothed_luma < 0.62 {
                        let bright_factor = ((self.smoothed_luma - 0.34) / 0.28).clamp(0.0, 1.0);
                        next_a = (next_a * bright_factor).clamp(0.0, 0.68);
                    }
                    applied_tint_rgba = [next_r, next_g, next_b, next_a];
                    let next_rim_atten = if !p.light {
                        0.34 + ((self.smoothed_luma - 0.08) / 0.40).clamp(0.0, 1.0) * 0.66
                    } else {
                        1.0
                    };
                    let mut updated_params = params;
                    updated_params.tint_rgba = applied_tint_rgba;
                    updated_params.rim_top_rgba[3] =
                        (rim_top.a * 0.56 * next_rim_atten).clamp(0.0, 0.42);
                    updated_params.rim_bottom_rgba[3] =
                        (liuli.rim_bottom.a * 0.48 * next_rim_atten).clamp(0.0, 0.28);
                    updated_params.freeze_blur = true;
                    updated_params.commit_clean_blur = false;
                    let _ = self.graphics.render_gpu_liquid_glass(
                        widget_rect,
                        false,
                        0.0,
                        updated_params,
                    );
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

        // Keep CPU fallback worker unspawned/asleep whenever GPU HLSL liquid glass is active or lyrics are fully transparent.
        let mut recording_ui_cache_sig: Option<u64> = None;
        if transparent_lyrics {
            if let Some(worker) = self.backdrop.as_ref() {
                worker.configure_liuli(
                    None,
                    gp.liuli_blur_strength,
                    gp.liuli_saturation,
                    false,
                    true,
                );
            }
            self.graphics.begin();
        } else if gpu_drawn {
            if let Some(worker) = self.backdrop.as_ref() {
                worker.configure_liuli(
                    None,
                    gp.liuli_blur_strength,
                    gp.liuli_saturation,
                    false,
                    true,
                );
            }
            let can_cache_ui = dock_t <= 0.72
                && !self.uses_continuous_live_ui()
                && !self.ai_input_focused
                && self.status.is_none()
                && self.media_vol_hud.is_none()
                && ((drag_translating
                    && !self.fold_spring.is_moving()
                    && !self.size_spring_w.is_moving()
                    && !self.size_spring_h.is_moving())
                    || (!self.animated()
                        && !is_dragging
                        && self.drag.is_none()
                        && self.pointer.is_none()));
            if can_cache_ui {
                let sig = self.compute_ui_cache_sig(
                    phys,
                    p.light,
                    is_pure_black,
                    is_liquid_theme,
                    drag_translating,
                );
                if self.graphics.composite_cached_ui_layer(sig) {
                    let life = self.lifecycle_spring.value.clamp(0.0, 1.0);
                    let vis_alpha = life;
                    let vis_scale = (0.90 + 0.10 * life) * press_scale.min(1.0);
                    let max_slide = ((1.0 - vis_scale) * phys.1 as f32 * 0.45).max(0.0);
                    let vis_slide = ((1.0 - vis_alpha) * 14.0 * sc).min(max_slide)
                        + self.stack_slide_spring.value * sc;
                    self.graphics.set_visual_presence_offset(
                        vis_alpha,
                        vis_scale,
                        vis_slide,
                        (phys.0 as f32 * 0.5, phys.1 as f32 * 0.5),
                    );
                    self.graphics.set_adaptive_text_context(None);
                    return self.graphics.present();
                }
                // 纯平移拖动首帧即录制 UI 位图缓存，后续 120-240Hz 拖动全部免 D2D 排版直贴；
                // 非拖动静态场景沿用 2 帧稳定门限防止动态数据跳变导致双遍开销。
                let min_stable = if drag_translating { 1 } else { 2 };
                if self.last_ui_cache_sig == Some(sig) {
                    self.ui_cache_stable_frames = self.ui_cache_stable_frames.saturating_add(1);
                } else {
                    self.last_ui_cache_sig = Some(sig);
                    self.ui_cache_stable_frames = 1;
                }
                if self.ui_cache_stable_frames >= min_stable
                    && self.graphics.begin_ui_cache_record()?
                {
                    recording_ui_cache_sig = Some(sig);
                } else {
                    self.graphics.begin_over_gpu();
                }
            } else {
                self.last_ui_cache_sig = None;
                self.ui_cache_stable_frames = 0;
                self.graphics.begin_over_gpu();
            }
            if is_liquid_theme && self.luma_grid_ready {
                self.graphics.set_adaptive_text_context(Some(
                    crate::dcomp::AdaptiveTextContext::new(
                        Rect::xywh(0.0, 0.0, w, h),
                        self.smoothed_luma_grid,
                        p.light,
                    )
                    .with_rgb_and_tint(self.smoothed_rgb_grid, applied_tint_rgba),
                ));
            }
        } else {
            let is_anim = self.animated() || is_dragging;
            let can_cap = self.can_capture;
            let worker = self.backdrop.get_or_insert_with(BackdropWorker::new);
            worker.configure_liuli(
                can_cap.then_some(region),
                gp.liuli_blur_strength,
                gp.liuli_saturation,
                is_anim,
                true,
            );
            let backdrop_sample = {
                let guard = worker.frame.lock().unwrap_or_else(|e| e.into_inner());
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
        self.hits.clear();
        self.media_scrub_rect = None;
        self.media_vol_rect = None;
        self.quick_brightness_rect = None;
        DW_AI_INPUT_RECT_PX.set([0; 4]);
        if dock_t > 0.72 {
            // Invalidate UI cache when docked so undocking always rebuilds fresh `self.hits`.
            self.graphics.invalidate_ui_cache();
            self.last_ui_cache_sig = None;
            self.ui_cache_stable_frames = 0;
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
            let life = self.lifecycle_spring.value.clamp(0.0, 1.0);
            let vis_alpha = life;
            let vis_scale = (0.90 + 0.10 * life) * press_scale.min(1.0);
            let max_slide = ((1.0 - vis_scale) * phys.1 as f32 * 0.45).max(0.0);
            let vis_slide = ((1.0 - vis_alpha) * 14.0 * sc).min(max_slide);
            self.graphics.set_visual_presence_offset(
                vis_alpha,
                vis_scale,
                vis_slide,
                (phys.0 as f32 * 0.5, phys.1 as f32 * 0.5),
            );
            return self.graphics.present();
        }

        match self.kind {
            BuiltinWidgetKind::DesktopLyrics => self.draw_desktop_lyrics(w, h, p, hover_t),
            BuiltinWidgetKind::CompactStats if fold_t > 0.85 => self.draw_compact_stats(w, h, p),
            BuiltinWidgetKind::MiniMedia if fold_t > 0.85 => {
                self.draw_mini_media(w, h, p, hover_t);
            }
            BuiltinWidgetKind::ClockCalendar if fold_t > 0.85 => {
                self.draw_clock_calendar(w, h, p, hover_t);
            }
            BuiltinWidgetKind::Weather if fold_t > 0.85 => {
                self.draw_weather(w, h, p, hover_t);
            }
            BuiltinWidgetKind::SunArc if fold_t > 0.85 => {
                self.draw_sun_arc(w, h, p, hover_t);
            }
            BuiltinWidgetKind::Batteries if fold_t > 0.85 => {
                self.draw_batteries(w, h, p, hover_t);
            }
            BuiltinWidgetKind::WorldClock if fold_t > 0.85 => {
                self.draw_world_clock(w, h, p, hover_t);
            }
            BuiltinWidgetKind::QuickControls if fold_t > 0.85 => {
                self.draw_quick_controls(w, h, p, hover_t);
            }
            BuiltinWidgetKind::Photos if fold_t > 0.85 => {
                self.draw_photos(w, h, p, hover_t);
            }
            BuiltinWidgetKind::Notifications if fold_t > 0.85 => {
                self.draw_notifications_widget(w, h, p, hover_t);
            }
            BuiltinWidgetKind::WidgetStack if fold_t > 0.85 => {
                self.draw_widget_stack(w, h, p, hover_t);
            }
            BuiltinWidgetKind::FocusTimer if fold_t > 0.85 => {
                self.draw_focus_timer(w, h, p, hover_t);
            }
            BuiltinWidgetKind::Storage if fold_t > 0.85 => {
                self.draw_storage(w, h, p, hover_t);
            }
            BuiltinWidgetKind::Countdown if fold_t > 0.85 => {
                self.draw_countdown(w, h, p, hover_t);
            }
            BuiltinWidgetKind::Clipboard if fold_t > 0.85 => {
                self.draw_clipboard_widget(w, h, p, hover_t);
            }
            BuiltinWidgetKind::StickyNote if fold_t > 0.85 => {
                self.draw_sticky_note(w, h, p, hover_t);
            }
            BuiltinWidgetKind::AppLauncher if fold_t > 0.85 => {
                self.draw_app_launcher(w, h, p, hover_t);
            }
            BuiltinWidgetKind::GeminiChat if fold_t > 0.85 => {
                self.draw_gemini_chat_widget(w, h, p, hover_t);
            }
            _ => {
                if fold_t > 0.18 {
                    let body = Rect::xywh(
                        14.0,
                        HEADER_H + 6.0,
                        w - 28.0,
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
                        BuiltinWidgetKind::MiniMedia => self.draw_mini_media(w, h, p, hover_t),
                        BuiltinWidgetKind::ClockCalendar => {
                            self.draw_clock_calendar(w, h, p, hover_t);
                        }
                        BuiltinWidgetKind::Weather => self.draw_weather(w, h, p, hover_t),
                        BuiltinWidgetKind::SunArc => self.draw_sun_arc(w, h, p, hover_t),
                        BuiltinWidgetKind::Batteries => self.draw_batteries(w, h, p, hover_t),
                        BuiltinWidgetKind::WorldClock => self.draw_world_clock(w, h, p, hover_t),
                        BuiltinWidgetKind::QuickControls => {
                            self.draw_quick_controls(w, h, p, hover_t);
                        }
                        BuiltinWidgetKind::Photos => self.draw_photos(w, h, p, hover_t),
                        BuiltinWidgetKind::Notifications => {
                            self.draw_notifications_widget(w, h, p, hover_t);
                        }
                        BuiltinWidgetKind::WidgetStack => {
                            self.draw_widget_stack(w, h, p, hover_t);
                        }
                        BuiltinWidgetKind::FocusTimer => self.draw_focus_timer(w, h, p, hover_t),
                        BuiltinWidgetKind::Storage => self.draw_storage(w, h, p, hover_t),
                        BuiltinWidgetKind::Countdown => self.draw_countdown(w, h, p, hover_t),
                        BuiltinWidgetKind::Clipboard => {
                            self.draw_clipboard_widget(w, h, p, hover_t);
                        }
                        BuiltinWidgetKind::StickyNote => self.draw_sticky_note(w, h, p, hover_t),
                        BuiltinWidgetKind::AppLauncher => self.draw_app_launcher(w, h, p, hover_t),
                        BuiltinWidgetKind::GeminiChat => {
                            self.draw_gemini_chat_widget(w, h, p, hover_t);
                        }
                        BuiltinWidgetKind::DesktopLyrics | BuiltinWidgetKind::CompactStats => {}
                    }
                    if body_alpha < 0.99 {
                        self.graphics.pop();
                    }
                }
                // Draw header last so toolbar buttons always sit above scrolled body content
                // in both visual z-order and reverse hit-test precedence.
                self.draw_header(w, p, hover_t);
            }
        }

        if let Some((msg, _)) = &self.status {
            let toast = Rect::xywh(12.0, h - 24.0, w - 24.0, 18.0);
            self.graphics.rounded(toast, 6.0, color(0x0B101A, 0.72));
            self.graphics
                .text_crisp(msg, toast, Font::Small, color(0x60DDB0, 1.0), true, false);
        } else if let Some(hint) = self.hover_hint() {
            let est_w =
                (hint.chars().count() as f32 * 8.6 + 22.0).clamp(68.0, (w - 24.0).max(68.0));
            let near_bottom = self.pointer.is_some_and(|(_, py)| py > h - 40.0);
            let bar_y = if near_bottom && h >= 120.0 {
                30.0
            } else {
                h - 24.0
            };
            let bar = Rect::xywh((w - est_w) * 0.5, bar_y, est_w, 19.0);
            self.graphics.rounded(
                bar,
                9.5,
                color(
                    if p.light { 0xF8FAFC } else { 0x0B101A },
                    if p.light { 0.86 } else { 0.76 },
                ),
            );
            self.graphics.border_width(
                bar,
                9.5,
                0.8,
                D2D1_COLOR_F {
                    a: if p.light { 0.16 } else { 0.18 },
                    ..p.ink
                },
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

        let life = self.lifecycle_spring.value.clamp(0.0, 1.0);
        let vis_alpha = life;
        // Clamp visual presence scale strictly <= 1.0 and keep entrance slide within the scaled
        // margin so zero-margin widget HWNDs never clip right/bottom rounded borders during open.
        let vis_scale = (0.90 + 0.10 * life) * press_scale.min(1.0);
        let max_slide = ((1.0 - vis_scale) * phys.1 as f32 * 0.45).max(0.0);
        let vis_slide =
            ((1.0 - vis_alpha) * 14.0 * sc).min(max_slide) + self.stack_slide_spring.value * sc;
        self.graphics.set_visual_presence_offset(
            vis_alpha,
            vis_scale,
            vis_slide,
            (phys.0 as f32 * 0.5, phys.1 as f32 * 0.5),
        );

        self.graphics.set_adaptive_text_context(None);
        if let Some(sig) = recording_ui_cache_sig {
            self.graphics.finish_ui_cache_record_and_composite(sig)?;
        }
        self.graphics.present()
    }

    fn is_action_pressed(&self, action: &HitAction) -> bool {
        self.pressed_hit
            .as_ref()
            .is_some_and(|p| p.same_control(action))
    }

    fn button_surface_alpha(
        &self,
        rect: Rect,
        action: &HitAction,
        idle: f32,
        hover: f32,
        pressed: f32,
    ) -> f32 {
        if self.is_action_pressed(action) {
            pressed
        } else if self.pointer.is_some_and(|(px, py)| rect.contains(px, py)) {
            hover
        } else {
            idle
        }
    }

    fn button_icon_scale(&self, action: &HitAction, base: f32) -> f32 {
        if self.is_action_pressed(action) {
            base * 0.92
        } else {
            base
        }
    }

    fn apply_media_volume_frac(&mut self, frac: f32) {
        let next_vol = (frac.clamp(0.0, 1.0) * 100.0).round() as u8;
        if let Some(rt) = &self.runtime {
            apply_audio_command(rt, AudioCommand::SetVolume(next_vol));
        }
        self.media_vol_hud = Some((
            next_vol,
            next_vol == 0,
            Instant::now() + Duration::from_millis(1650),
        ));
    }

    fn hover_hint(&self) -> Option<String> {
        let pt = self.pointer?;
        if self.drag.is_some()
            || self.config.collapsed
            || self.media_scrub_frac.is_some()
            || self.media_vol_dragging
        {
            return None;
        }
        let lang = xz_core::UiLang::from_code(&self.app_cfg.general.language);
        let hit = self.hit_at(pt)?;
        match hit {
            HitAction::FileSelect(idx) => {
                let entry = self.folder_entries.get(idx)?;
                if self.config.file_view_mode == FileViewMode::Grid
                    && truncate_label(&entry.name, 14) != entry.name
                {
                    let size_tag = if entry.is_dir {
                        xz_core::tr(lang, "文件夹", "Folder").to_owned()
                    } else {
                        human_size(entry.size_bytes)
                    };
                    Some(format!("{}  ·  {size_tag}", entry.name))
                } else {
                    None
                }
            }
            _ => hover_hint_for_action(&hit, lang),
        }
    }

    fn draw_header(&mut self, w: f32, p: Palette, hover_t: f32) {
        // Quiet macOS widget header: no heavy opaque top bar; subtle hairline only when scrolled
        // or hovered, and utility chrome smoothly reveals on hover so idle widgets stay pure.
        let chrome_alpha = (0.20 + 0.80 * hover_t).clamp(0.20, 1.0);
        let line_alpha = if self.scroll > 2.0 {
            if p.light {
                0.10
            } else {
                0.11
            }
        } else {
            (0.03 + 0.05 * hover_t).clamp(0.0, 0.09)
        };
        if line_alpha > 0.035 {
            self.graphics.line(
                (14.0, HEADER_H),
                (w - 14.0, HEADER_H),
                1.0,
                D2D1_COLOR_F {
                    a: line_alpha,
                    ..p.ink
                },
            );
        }
        let in_subdir = self.effective_kind() == BuiltinWidgetKind::FileBox
            && self.folder_path != self.root_folder_path;
        let mut left_x = 16.0;
        let pill_well = D2D1_COLOR_F {
            a: (p.well.a * (0.45 + 0.55 * hover_t)).clamp(0.04, 0.24),
            ..p.well
        };
        let pill_ink = D2D1_COLOR_F {
            a: p.ink.a * chrome_alpha,
            ..p.ink
        };
        if in_subdir {
            let back_r = Rect::xywh(12.0, 7.0, 24.0, 20.0);
            self.graphics.rounded(back_r, 8.0, pill_well);
            self.graphics.text("←", back_r, Font::Small, p.ink, true);
            self.hits.push(HitZone {
                rect: back_r,
                action: HitAction::FileBack,
            });
            left_x = 40.0;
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
                let pending = self.todos.iter().filter(|t| !t.done).count();
                if self.todos.is_empty() {
                    "提醒事项".to_owned()
                } else {
                    format!("提醒事项  ·  {pending}")
                }
            }
            BuiltinWidgetKind::SysMonitor => "性能监控".to_owned(),
            BuiltinWidgetKind::MiniMedia => "音乐微件".to_owned(),
            BuiltinWidgetKind::DesktopLyrics => "桌面歌词".to_owned(),
            BuiltinWidgetKind::ClockCalendar => "时钟日历".to_owned(),
            BuiltinWidgetKind::Weather => "天气预报".to_owned(),
            BuiltinWidgetKind::SunArc => "日出日落".to_owned(),
            BuiltinWidgetKind::Batteries => "设备电量".to_owned(),
            BuiltinWidgetKind::WorldClock => "世界时钟".to_owned(),
            BuiltinWidgetKind::CompactStats => "紧凑系统胶囊".to_owned(),
            BuiltinWidgetKind::QuickControls => "快捷控制".to_owned(),
            BuiltinWidgetKind::Photos => "照片精选".to_owned(),
            BuiltinWidgetKind::Notifications => "通知中心窗".to_owned(),
            BuiltinWidgetKind::WidgetStack => "堆叠悬浮窗".to_owned(),
            BuiltinWidgetKind::FocusTimer => "专注计时器".to_owned(),
            BuiltinWidgetKind::Storage => "磁盘存储空间".to_owned(),
            BuiltinWidgetKind::Countdown => "倒数日日程".to_owned(),
            BuiltinWidgetKind::Clipboard => "剪贴板胶囊".to_owned(),
            BuiltinWidgetKind::StickyNote => "液态便签".to_owned(),
            BuiltinWidgetKind::AppLauncher => "快捷启动台".to_owned(),
            BuiltinWidgetKind::GeminiChat => "Gemini AI".to_owned(),
        };
        let mut right = w - 12.0;
        let fold_r = Rect::xywh(right - 22.0, 7.0, 22.0, 20.0);
        if hover_t > 0.04 || self.config.collapsed {
            self.graphics.rounded(fold_r, 8.0, pill_well);
            self.graphics.text(
                if self.config.collapsed { "+" } else { "−" },
                fold_r,
                Font::Small,
                pill_ink,
                true,
            );
        }
        self.hits.push(HitZone {
            rect: fold_r,
            action: HitAction::ToggleFold,
        });
        right -= 26.0;

        let theme_r = Rect::xywh(right - 22.0, 7.0, 22.0, 20.0);
        if hover_t > 0.04 {
            self.graphics.rounded(theme_r, 8.0, pill_well);
            self.graphics.rounded(
                Rect::xywh(theme_r.left + 7.0, theme_r.top + 6.0, 8.0, 8.0),
                4.0,
                D2D1_COLOR_F {
                    a: p.accent.a * chrome_alpha,
                    ..p.accent
                },
            );
        }
        self.hits.push(HitZone {
            rect: theme_r,
            action: HitAction::CycleTheme,
        });
        right -= 26.0;

        if !self.config.collapsed {
            match self.kind {
                BuiltinWidgetKind::FileBox => {
                    let open_r = Rect::xywh(right - 34.0, 7.0, 32.0, 20.0);
                    if hover_t > 0.04 {
                        self.graphics.rounded(open_r, 8.0, pill_well);
                        self.graphics
                            .text("打开", open_r, Font::Small, pill_ink, true);
                    }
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
                    if hover_t > 0.04 {
                        self.graphics.rounded(sort_r, 8.0, pill_well);
                        self.graphics
                            .text(sort_label, sort_r, Font::Small, pill_ink, true);
                    }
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
                    if hover_t > 0.04 {
                        self.graphics.rounded(view_r, 8.0, pill_well);
                        self.graphics
                            .text(view_label, view_r, Font::Small, pill_ink, true);
                    }
                    self.hits.push(HitZone {
                        rect: view_r,
                        action: HitAction::FileToggleView,
                    });
                    right -= 40.0;

                    let ref_r = Rect::xywh(right - 24.0, 7.0, 22.0, 20.0);
                    if hover_t > 0.04 {
                        self.graphics.rounded(ref_r, 8.0, pill_well);
                        self.graphics.text("↻", ref_r, Font::Small, pill_ink, true);
                    }
                    self.hits.push(HitZone {
                        rect: ref_r,
                        action: HitAction::FileRefresh,
                    });
                    right -= 28.0;
                }
                BuiltinWidgetKind::NotesTodo => {
                    let add_r = Rect::xywh(right - 50.0, 7.0, 48.0, 20.0);
                    self.graphics.rounded(
                        add_r,
                        10.0,
                        D2D1_COLOR_F {
                            a: 0.16 + 0.16 * hover_t,
                            ..p.accent
                        },
                    );
                    self.graphics.text(
                        "+ 新建",
                        add_r,
                        Font::Small,
                        D2D1_COLOR_F {
                            a: (0.76 + 0.24 * hover_t).clamp(0.0, 1.0),
                            ..p.ink
                        },
                        true,
                    );
                    self.hits.push(HitZone {
                        rect: add_r,
                        action: HitAction::TodoAddManual,
                    });
                    right -= 54.0;

                    if hover_t > 0.06 {
                        let clip_r = Rect::xywh(right - 54.0, 7.0, 52.0, 20.0);
                        self.graphics.rounded(clip_r, 10.0, pill_well);
                        self.graphics
                            .text("+ 剪贴板", clip_r, Font::MicroMono, pill_ink, true);
                        self.hits.push(HitZone {
                            rect: clip_r,
                            action: HitAction::TodoAddClipboard,
                        });
                        right -= 58.0;

                        if self.todos.iter().any(|t| t.done) {
                            let clr_r = Rect::xywh(right - 44.0, 7.0, 42.0, 20.0);
                            self.graphics.rounded(clr_r, 10.0, pill_well);
                            self.graphics
                                .text("清完成", clr_r, Font::MicroMono, pill_ink, true);
                            self.hits.push(HitZone {
                                rect: clr_r,
                                action: HitAction::TodoClearDone,
                            });
                            right -= 48.0;
                        }
                    }
                }
                BuiltinWidgetKind::SysMonitor if hover_t > 0.06 => {
                    let tm_r = Rect::xywh(right - 56.0, 7.0, 54.0, 20.0);
                    self.graphics.rounded(tm_r, 10.0, pill_well);
                    self.graphics
                        .text("任务管理", tm_r, Font::MicroMono, pill_ink, true);
                    self.hits.push(HitZone {
                        rect: tm_r,
                        action: HitAction::OpenTaskManager,
                    });
                    right -= 60.0;
                }
                _ => {}
            }
        }

        let title_right = if hover_t > 0.04 {
            right - 4.0
        } else {
            w - 16.0
        };
        self.graphics.text_crisp(
            &title,
            Rect::xywh(left_x, 7.0, (title_right - left_x).max(40.0), 22.0),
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

    /// macOS Reminders-inspired borderless checklist: zero nested boxes, crisp circular check
    /// affordance, inset 1px hairlines, and hover-revealed row tint + delete button.
    fn draw_notes_todo(&mut self, body: Rect, p: Palette) {
        if self.todos.is_empty() {
            self.graphics.text_crisp(
                "暂无提醒 · 点击右上「+ 剪贴板」快速记录",
                body,
                Font::Ui,
                p.muted,
                true,
                p.light,
            );
            return;
        }
        let row_h = 34.0;
        let max_scroll = ((self.todos.len() as f32 * row_h) - (body.bottom - body.top)).max(0.0);
        self.scroll_spring.target = self.scroll_spring.target.clamp(0.0, max_scroll);
        self.scroll = self.scroll_spring.value.clamp(0.0, max_scroll);
        let fade_top = (self.scroll / 18.0).clamp(0.0, 1.0) * 18.0;
        let fade_bottom = ((max_scroll - self.scroll) / 18.0).clamp(0.0, 1.0) * 18.0;
        let total = self.todos.len();
        self.graphics
            .with_vertical_fade_clip(body, fade_top, fade_bottom, || {
                for (idx, item) in self.todos.iter().enumerate() {
                    let y = body.top + idx as f32 * row_h - self.scroll;
                    if y + row_h < body.top || y > body.bottom {
                        continue;
                    }
                    let row = Rect::xywh(body.left, y, body.right - body.left, row_h);
                    let row_hovered = self.pointer.is_some_and(|(px, py)| row.contains(px, py));
                    if row_hovered {
                        self.graphics.rounded(
                            Rect::xywh(
                                row.left - 4.0,
                                y + 1.0,
                                (row.right - row.left) + 8.0,
                                row_h - 2.0,
                            ),
                            10.0,
                            D2D1_COLOR_F {
                                a: if p.light { 0.08 } else { 0.09 },
                                ..p.ink
                            },
                        );
                    }
                    let cx = row.left + 11.0;
                    let cy = y + row_h * 0.5;
                    if item.done {
                        self.graphics.rounded(
                            Rect::xywh(cx - 7.5, cy - 7.5, 15.0, 15.0),
                            7.5,
                            p.accent,
                        );
                        self.graphics.symbol(
                            Icon::Check,
                            cx,
                            cy,
                            0.55,
                            color(if p.light { 0xFFFFFF } else { 0x0B101A }, 1.0),
                        );
                    } else {
                        self.graphics.stroke_circle(
                            cx,
                            cy,
                            7.0,
                            1.35,
                            D2D1_COLOR_F {
                                a: if row_hovered { 0.72 } else { 0.42 },
                                ..p.ink
                            },
                        );
                    }
                    let del_r = Rect::xywh(row.right - 22.0, y + 7.0, 20.0, 20.0);
                    let text_r = Rect::xywh(
                        row.left + 27.0,
                        y + 5.0,
                        (del_r.left - row.left - 30.0).max(40.0),
                        24.0,
                    );
                    let ink = if item.done { p.muted } else { p.ink };
                    self.graphics
                        .text_crisp(&item.text, text_r, Font::Ui, ink, false, p.light);
                    if item.done {
                        self.graphics.line(
                            (text_r.left, cy),
                            (text_r.right.min(text_r.left + 128.0), cy),
                            1.0,
                            D2D1_COLOR_F { a: 0.45, ..p.muted },
                        );
                    }
                    if row_hovered {
                        self.graphics.text("×", del_r, Font::Small, p.muted, true);
                    }
                    if idx + 1 < total {
                        self.graphics.line(
                            (text_r.left, y + row_h - 0.5),
                            (row.right - 2.0, y + row_h - 0.5),
                            1.0,
                            D2D1_COLOR_F {
                                a: if p.light { 0.08 } else { 0.07 },
                                ..p.ink
                            },
                        );
                    }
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
    fn lock_runtime(&self) -> Option<std::sync::MutexGuard<'_, RuntimeSnapshot>> {
        debug_assert!(
            !crate::dcomp::current_thread_holds_gpu_lock(),
            "AB-BA deadlock guard: never acquire runtime lock while holding GpuLock"
        );
        self.runtime.as_ref().and_then(|rt| rt.lock().ok())
    }

    fn prepare_frame_runtime_snapshot(&mut self) {
        if self.kind == BuiltinWidgetKind::WidgetStack {
            self.ensure_stack_items();
        }
        let eff = self.effective_kind();
        let needs_rt = matches!(
            eff,
            BuiltinWidgetKind::MiniMedia
                | BuiltinWidgetKind::DesktopLyrics
                | BuiltinWidgetKind::SysMonitor
                | BuiltinWidgetKind::Batteries
                | BuiltinWidgetKind::CompactStats
                | BuiltinWidgetKind::QuickControls
        );
        if !needs_rt {
            self.frame_rt = FrameRuntimeSnapshot::Empty;
            return;
        }

        let lang = xz_core::UiLang::from_code(&self.app_cfg.general.language);
        let now = Instant::now();
        let mut pending_artwork: Option<(String, u64, std::sync::Arc<[u8]>)> = None;

        let snap = if let Some(s) = self.lock_runtime() {
            if matches!(
                eff,
                BuiltinWidgetKind::MiniMedia | BuiltinWidgetKind::DesktopLyrics
            ) {
                let sig = format!(
                    "{}|{}|{}|{}",
                    s.media.source_app, s.media.title, s.media.artist, s.media.album
                );
                if self.graphics.artwork_changed_for_track(
                    &sig,
                    s.media.artwork_hash,
                    &s.media.thumbnail_bytes,
                ) {
                    pending_artwork =
                        Some((sig, s.media.artwork_hash, s.media.thumbnail_bytes.clone()));
                }
            }

            match eff {
                BuiltinWidgetKind::MiniMedia => {
                    let (t, a) = xz_core::clean_media_metadata(
                        &s.media.title,
                        &s.media.artist,
                        &s.media.source_app,
                    );
                    let has_active =
                        !t.trim().is_empty() || !a.trim().is_empty() || s.media.is_playing;
                    let key = track_key(&t, &a);
                    let mut cur_line: Option<String> = None;
                    let mut cur_trans: Option<String> = None;
                    let mut window_lines: Vec<(String, Option<String>, bool)> = Vec::new();
                    if s.lyrics.status == LyricsStatus::Synced && s.lyrics.track_key == key {
                        let ms = s.lyric_position_ms(now);
                        if let Some(idx) = active_lyric_index(&s.lyrics.lines, ms) {
                            cur_line = Some(s.lyrics.lines[idx].text.clone());
                            if s.config.personalization.show_lyric_translation {
                                cur_trans = s.lyrics.lines[idx].translation.clone();
                            }
                            let start = idx.saturating_sub(1);
                            let end = (idx + 3).min(s.lyrics.lines.len());
                            for i in start..end {
                                let tr_txt = if s.config.personalization.show_lyric_translation {
                                    s.lyrics.lines[i].translation.clone()
                                } else {
                                    None
                                };
                                window_lines.push((
                                    s.lyrics.lines[i].text.clone(),
                                    tr_txt,
                                    i == idx,
                                ));
                            }
                        }
                    }
                    let interp_pos = if s.media.is_playing {
                        (s.interpolated_position_ms(now, 0) as f64 / 1000.0)
                            .clamp(0.0, s.media.duration_sec.max(0.0))
                    } else {
                        s.media.position_sec.max(0.0)
                    };
                    FrameRuntimeSnapshot::MiniMedia(Box::new(MiniMediaFrameSnap {
                        has_media: has_active,
                        title: if t.is_empty() {
                            xz_core::tr(lang, "等待媒体播放", "Ready to Play").to_owned()
                        } else {
                            t
                        },
                        artist: if a.is_empty() {
                            xz_core::tr(lang, "播放音乐或视频即可联动", "Start playing audio")
                                .to_owned()
                        } else {
                            a
                        },
                        source_app: s.media.source_app.clone(),
                        active_lyric: cur_line,
                        active_trans: cur_trans,
                        lyrics_window: window_lines,
                        playing: s.media.is_playing,
                        pos_sec: interp_pos,
                        dur_sec: s.media.duration_sec.max(0.0),
                        sessions_len: s.media_sessions.len(),
                        session_idx: s.active_media_session,
                        spectrum: s.audio_spectrum,
                        spectrum_active: s.audio_spectrum_active,
                        vol_pct: s.system.volume_percent,
                        muted: s.system.muted,
                        sleep_rem: s.sleep_timer_remaining_sec,
                    }))
                }
                BuiltinWidgetKind::DesktopLyrics => {
                    let dual_line = self.app_cfg.personalization.desktop_lyrics_dual_line;
                    let show_trans = self.app_cfg.personalization.show_lyric_translation;
                    let (t, a) = xz_core::clean_media_metadata(
                        &s.media.title,
                        &s.media.artist,
                        &s.media.source_app,
                    );
                    let key = track_key(&t, &a);
                    let dedicated_music_playing = s.media.is_playing
                        && xz_core::is_dedicated_music_source(&s.media.source_app);
                    let peak = s.audio_spectrum.iter().copied().fold(0.0_f32, f32::max);
                    let mut fx_step_payload = None;
                    let snap =
                        if s.lyrics.status == LyricsStatus::Synced && s.lyrics.track_key == key {
                            let ms = s.lyric_position_ms(now);
                            let active_idx = active_lyric_index(&s.lyrics.lines, ms);
                            fx_step_payload = Some(LyricFxStepPayload {
                                track_key: key,
                                lines: s.lyrics.lines.clone(),
                                active_idx,
                                pos_ms: ms,
                                is_playing: s.media.is_playing,
                            });
                            if let Some(idx) = active_idx {
                                let cur_line = s.lyrics.lines[idx].clone();
                                let cur = cur_line.text.clone();
                                let sub = if dual_line {
                                    if show_trans {
                                        cur_line.translation.clone()
                                    } else {
                                        None
                                    }
                                    .or_else(|| s.lyrics.lines.get(idx + 1).map(|l| l.text.clone()))
                                    .unwrap_or_default()
                                } else {
                                    String::new()
                                };
                                let prog = cur_line.word_progress_ratio(ms).unwrap_or_else(|| {
                                    compute_karaoke_progress(&s.lyrics.lines, idx, ms)
                                });
                                Some(DesktopLyricsFrameSnap {
                                    main_line: cur,
                                    next_line: sub,
                                    playing: s.media.is_playing,
                                    dedicated_music_playing,
                                    line_progress: prog,
                                    has_synced: true,
                                    active_lyric_line: Some(cur_line),
                                    lyric_pos_ms: ms,
                                    audio_peak: peak,
                                    fx_step_payload: fx_step_payload.take(),
                                })
                            } else {
                                None
                            }
                        } else {
                            None
                        };
                    let snap = snap.unwrap_or_else(|| {
                        let fallback = if t.is_empty() {
                            xz_core::tr(
                                lang,
                                "XzIsland 桌面歌词 · 等待播放音乐或 B站/YouTube CC 字幕",
                                "XzIsland Lyrics · Waiting for Music or CC",
                            )
                            .to_owned()
                        } else if a.is_empty() {
                            t
                        } else {
                            format!("{t} - {a}")
                        };
                        DesktopLyricsFrameSnap {
                            main_line: fallback,
                            next_line: String::new(),
                            playing: s.media.is_playing,
                            dedicated_music_playing,
                            line_progress: 1.0,
                            has_synced: false,
                            active_lyric_line: None,
                            lyric_pos_ms: 0,
                            audio_peak: peak,
                            fx_step_payload,
                        }
                    });
                    FrameRuntimeSnapshot::DesktopLyrics(Box::new(snap))
                }
                BuiltinWidgetKind::SysMonitor => {
                    FrameRuntimeSnapshot::SysMonitor(Box::new(SysMonitorFrameSnap {
                        cpu: s.system.cpu_percent.clamp(0.0, 100.0),
                        cpu_ghz: s.system.cpu_freq_ghz,
                        gpu_opt: s.system.gpu_percent.map(|g| g.clamp(0.0, 100.0)),
                        gpu_vram: s.system.gpu_vram_used_gb,
                        ram: s.system.memory_percent.clamp(0.0, 100.0),
                        ram_used: s.system.memory_used_gb,
                        ram_total: s.system.memory_total_gb,
                        down: s.system.download_bps,
                        up: s.system.upload_bps,
                        disk_r: s.system.disk_read_bps,
                        disk_w: s.system.disk_write_bps,
                        peripherals: s.peripheral_batteries.clone(),
                    }))
                }
                BuiltinWidgetKind::Batteries => {
                    FrameRuntimeSnapshot::Batteries(Box::new(BatteriesFrameSnap {
                        pc_bat: s.system.battery_percent,
                        pc_charging: s.system.battery_charging,
                        peripherals: s.peripheral_batteries.clone(),
                    }))
                }
                BuiltinWidgetKind::CompactStats => {
                    let d_bps = s.system.disk_read_bps + s.system.disk_write_bps;
                    let disk_pct = ((d_bps / (200.0 * 1024.0 * 1024.0)) * 100.0).clamp(2.0, 100.0);
                    FrameRuntimeSnapshot::CompactStats {
                        cpu: s.system.cpu_percent.clamp(0.0, 100.0),
                        gpu: s.system.gpu_percent.unwrap_or(0.0).clamp(0.0, 100.0),
                        ram: s.system.memory_percent.clamp(0.0, 100.0),
                        disk: disk_pct,
                    }
                }
                BuiltinWidgetKind::QuickControls => FrameRuntimeSnapshot::QuickControls {
                    muted: s.system.muted,
                    vol_pct: s.system.volume_percent,
                },
                _ => FrameRuntimeSnapshot::Empty,
            }
        } else {
            FrameRuntimeSnapshot::Empty
        };

        self.frame_rt = snap;
        // `runtime` lock is already dropped above; now safe to decode/upload cover art via `GpuLock`.
        if let Some((sig, hash, bytes)) = pending_artwork {
            if hash != self.last_artwork_hash {
                self.last_artwork_hash = hash;
                self.ui_dirty_epoch = self.ui_dirty_epoch.wrapping_add(1);
            }
            self.graphics.update_artwork_for_track(&sig, hash, &bytes);
        }
    }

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
        ) = if let FrameRuntimeSnapshot::SysMonitor(snap) = &self.frame_rt {
            (
                snap.cpu,
                snap.cpu_ghz,
                snap.gpu_opt,
                snap.gpu_vram,
                snap.ram,
                snap.ram_used,
                snap.ram_total,
                snap.down,
                snap.up,
                snap.disk_r,
                snap.disk_w,
                snap.peripherals.clone(),
            )
        } else {
            (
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
            )
        };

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

    /// Classic macOS dual-column Clock + Calendar widget:
    /// Left: Precision Swiss analog watch face (or Big Swiss Digital on click/right-click);
    /// Right: Minimalist monthly calendar grid with today highlighted in an accent pill.
    fn draw_clock_calendar(&mut self, w: f32, h: f32, p: Palette, hover_t: f32) {
        let clock_cfg = &self.app_cfg.personalization.clock;
        let now = current_clock_datetime(clock_cfg);
        let pad = 16.0;
        let split_x = (w * 0.44).clamp(118.0, 168.0);

        // Left column: Analog watch dial or Swiss digital clock (click to toggle)
        let left_rect = Rect::xywh(pad, pad, split_x - pad - 10.0, h - pad * 2.0);
        self.hits.push(HitZone {
            rect: left_rect,
            action: HitAction::ClockToggleStyle,
        });
        let left_w = left_rect.right - left_rect.left;
        let left_h = left_rect.bottom - left_rect.top;

        if self.clock_digital {
            let weekday =
                ["日", "一", "二", "三", "四", "五", "六"][usize::from(now.weekday_sun0).min(6)];
            if clock_cfg.show_tz_tag {
                self.graphics.text_crisp(
                    &format!("{} · {}", now.tz_short, now.format_tz_tag()),
                    Rect::xywh(left_rect.left, left_rect.top + 8.0, left_w, 16.0),
                    Font::MicroMono,
                    p.accent,
                    false,
                    p.light,
                );
            }
            self.graphics.text_crisp(
                &now.format_time(clock_cfg, false),
                Rect::xywh(left_rect.left, left_rect.top + left_h * 0.28, left_w, 48.0),
                Font::Clock,
                p.ink,
                false,
                p.light,
            );
            self.graphics.text_crisp(
                &format!(":{:02}  ·  周{weekday}", now.second),
                Rect::xywh(left_rect.left + 2.0, left_rect.bottom - 26.0, left_w, 18.0),
                Font::Small,
                p.muted,
                false,
                p.light,
            );
        } else {
            let dial_r = (left_w.min(left_h - 24.0) * 0.46).clamp(32.0, 56.0);
            let cx = left_rect.left + left_w * 0.5;
            let cy = left_rect.top + dial_r + 6.0;

            // Subtle frosted dial base & outer hairline ring
            self.graphics.rounded(
                Rect::xywh(cx - dial_r, cy - dial_r, dial_r * 2.0, dial_r * 2.0),
                dial_r,
                D2D1_COLOR_F {
                    a: if p.light { 0.06 } else { 0.07 },
                    ..p.ink
                },
            );
            self.graphics.stroke_circle(
                cx,
                cy,
                dial_r,
                1.0,
                D2D1_COLOR_F {
                    a: if p.light { 0.16 } else { 0.18 },
                    ..p.ink
                },
            );

            // 12 precision hour ticks (thicker cardinal markers at 12, 3, 6, 9)
            for i in 0..12 {
                let angle = (i as f32) * std::f32::consts::TAU / 12.0 - std::f32::consts::FRAC_PI_2;
                let (sin_a, cos_a) = angle.sin_cos();
                let cardinal = i % 3 == 0;
                let r_outer = dial_r - 3.5;
                let r_inner = dial_r - if cardinal { 9.5 } else { 6.5 };
                self.graphics.line(
                    (cx + cos_a * r_inner, cy + sin_a * r_inner),
                    (cx + cos_a * r_outer, cy + sin_a * r_outer),
                    if cardinal { 1.8 } else { 1.0 },
                    D2D1_COLOR_F {
                        a: if cardinal { 0.82 } else { 0.36 },
                        ..p.ink
                    },
                );
            }

            // Hour, minute, and accent second hands
            let sec_f = f32::from(now.second);
            let min_f = f32::from(now.minute) + sec_f / 60.0;
            let hr_f = f32::from(now.hour24 % 12) + min_f / 60.0;

            let hr_ang = hr_f * std::f32::consts::TAU / 12.0 - std::f32::consts::FRAC_PI_2;
            let min_ang = min_f * std::f32::consts::TAU / 60.0 - std::f32::consts::FRAC_PI_2;
            let sec_ang = sec_f * std::f32::consts::TAU / 60.0 - std::f32::consts::FRAC_PI_2;

            self.graphics.line(
                (cx, cy),
                (
                    cx + hr_ang.cos() * dial_r * 0.50,
                    cy + hr_ang.sin() * dial_r * 0.50,
                ),
                2.6,
                p.ink,
            );
            self.graphics.line(
                (cx, cy),
                (
                    cx + min_ang.cos() * dial_r * 0.72,
                    cy + min_ang.sin() * dial_r * 0.72,
                ),
                1.8,
                p.ink,
            );
            self.graphics.line(
                (
                    cx - sec_ang.cos() * dial_r * 0.16,
                    cy - sec_ang.sin() * dial_r * 0.16,
                ),
                (
                    cx + sec_ang.cos() * dial_r * 0.80,
                    cy + sec_ang.sin() * dial_r * 0.80,
                ),
                1.1,
                p.accent,
            );
            // Center pinion cap
            self.graphics
                .rounded(Rect::xywh(cx - 2.6, cy - 2.6, 5.2, 5.2), 2.6, p.accent);

            // Compact tabular digital readout under the watch face
            self.graphics.text_crisp(
                &format!("{:02}:{:02} · {}", now.hour24, now.minute, now.tz_short),
                Rect::xywh(left_rect.left, left_rect.bottom - 18.0, left_w, 16.0),
                Font::MicroMono,
                p.muted,
                true,
                p.light,
            );
        }

        // Subtle vertical 1px hairline separating clock and monthly calendar
        self.graphics.line(
            (split_x, pad + 6.0),
            (split_x, h - pad - 6.0),
            1.0,
            D2D1_COLOR_F {
                a: if p.light { 0.11 } else { 0.12 },
                ..p.ink
            },
        );

        // Right column: macOS Monthly Calendar Grid (wheel scrolls months, click toggles red ball,
        // today stays blue ball, non-current-month dates use muted gray tone).
        let lang = xz_core::UiLang::from_code(&self.app_cfg.general.language);
        let (view_year, view_month) = add_months(now.year, now.month, self.calendar_month_offset);
        let is_current_real_month = view_year == now.year && view_month == now.month;

        let cal_x = split_x + 12.0;
        let cal_w = (w - cal_x - pad).max(112.0);
        let month_label = xz_core::format_year_month(lang, view_year, u32::from(view_month));
        self.graphics.text_crisp(
            &month_label,
            Rect::xywh(cal_x + 2.0, pad - 1.0, cal_w - 50.0, 18.0),
            Font::Small,
            if is_current_real_month {
                p.accent
            } else {
                p.muted
            },
            false,
            p.light,
        );
        if !is_current_real_month {
            let today_btn = Rect::xywh(cal_x + cal_w - 42.0, pad - 1.0, 40.0, 17.0);
            self.graphics.rounded(
                today_btn,
                8.5,
                D2D1_COLOR_F {
                    a: 0.16,
                    ..p.accent
                },
            );
            self.graphics.text_crisp(
                xz_core::tr(lang, "今", "Now"),
                today_btn,
                Font::MicroMono,
                p.accent,
                true,
                p.light,
            );
            self.hits.push(HitZone {
                rect: today_btn,
                action: HitAction::CalendarResetMonth,
            });
        }

        let col_w = cal_w / 7.0;
        let wk_y = pad + 21.0;
        for col in 0..7 {
            let label = xz_core::weekday_short_sun0(lang, col);
            let is_weekend = col == 0 || col == 6;
            self.graphics.text_crisp(
                label,
                Rect::xywh(cal_x + col as f32 * col_w, wk_y, col_w, 14.0),
                Font::MicroMono,
                D2D1_COLOR_F {
                    a: if is_weekend { 0.56 } else { 0.78 },
                    ..p.muted
                },
                true,
                p.light,
            );
        }

        let total_days = days_in_month(view_year, view_month);
        let start_col = weekday_sun0_ymd(view_year, view_month, 1);
        let (prev_y, prev_m) = add_months(view_year, view_month, -1);
        let prev_days = days_in_month(prev_y, prev_m);
        let (next_y, next_m) = add_months(view_year, view_month, 1);
        let rows_needed = 6usize;
        let grid_top = wk_y + 16.0;
        let grid_h = (h - pad - grid_top).max(74.0);
        let cell_h = grid_h / rows_needed as f32;
        let slide_y = self.calendar_slide_spring.value;
        let grid_clip = Rect::xywh(cal_x - 2.0, grid_top - 2.0, cal_w + 4.0, grid_h + 4.0);
        let fade_px = if slide_y.abs() > 0.6 { 12.0 } else { 0.0 };

        self.graphics
            .with_vertical_fade_clip(grid_clip, fade_px, fade_px, || {
                for slot in 0..(rows_needed * 7) {
                    let row = slot / 7;
                    let col = slot % 7;
                    let (cy, cm, cd, in_view_month) = if slot < usize::from(start_col) {
                        let d = prev_days - (start_col - 1 - slot as u8);
                        (prev_y, prev_m, d, false)
                    } else if slot < usize::from(start_col) + usize::from(total_days) {
                        let d = (slot - usize::from(start_col) + 1) as u8;
                        (view_year, view_month, d, true)
                    } else {
                        let d = (slot - usize::from(start_col) - usize::from(total_days) + 1) as u8;
                        (next_y, next_m, d, false)
                    };

                    let cell = Rect::xywh(
                        cal_x + col as f32 * col_w,
                        grid_top + row as f32 * cell_h + slide_y,
                        col_w,
                        cell_h,
                    );
                    let is_today = cy == now.year && cm == now.month && cd == now.day;
                    let date_key = format!("{cy:04}-{cm:02}-{cd:02}");
                    let is_marked = self.calendar_marked_dates.contains(&date_key)
                        || self.countdowns.iter().any(|c| c.target_date == date_key);
                    let is_real_month_day = cy == now.year && cm == now.month;

                    let pill_d = col_w.min(cell_h).min(19.0);
                    let px = cell.left + (col_w - pill_d) * 0.5;
                    let py = cell.top + (cell_h - pill_d) * 0.5;
                    if is_today {
                        self.graphics.rounded(
                            Rect::xywh(px, py, pill_d, pill_d),
                            pill_d * 0.5,
                            color(0x1677FF, 0.96),
                        );
                    } else if is_marked {
                        self.graphics.rounded(
                            Rect::xywh(px, py, pill_d, pill_d),
                            pill_d * 0.5,
                            color(0xEF4444, 0.94),
                        );
                    } else if in_view_month {
                        self.graphics.rounded(
                            Rect::xywh(px, py, pill_d, pill_d),
                            pill_d * 0.5,
                            D2D1_COLOR_F {
                                a: if p.light { 0.05 } else { 0.08 },
                                ..p.ink
                            },
                        );
                    }

                    let day_ink = if is_today || is_marked {
                        color(0xFFFFFF, 1.0)
                    } else if !in_view_month {
                        D2D1_COLOR_F { a: 0.34, ..p.muted }
                    } else if !is_real_month_day {
                        // Scrolled to another month: soft muted gray tone distinguishing non-current month
                        D2D1_COLOR_F { a: 0.66, ..p.muted }
                    } else if col == 0 || col == 6 {
                        p.muted
                    } else {
                        p.ink
                    };
                    self.graphics.text_crisp(
                        &cd.to_string(),
                        cell,
                        Font::MicroMono,
                        day_ink,
                        true,
                        !is_today && !is_marked && p.light,
                    );
                    self.hits.push(HitZone {
                        rect: cell,
                        action: HitAction::CalendarToggleDate(cy, cm, cd),
                    });
                }
            });

        self.draw_hover_corner_controls(w, p, hover_t);
    }
}

include!("desktop_widgets_macos.rs");
include!("desktop_widgets_media.rs");
include!("desktop_widgets_lyrics.rs");
include!("desktop_widgets_extras.rs");
include!("desktop_widgets_notifications.rs");
include!("desktop_widgets_stack.rs");
include!("desktop_widgets_ai.rs");

fn add_months(year: i32, month: u8, delta: i32) -> (i32, u8) {
    let zero_based = year * 12 + (i32::from(month) - 1) + delta;
    let ny = zero_based.div_euclid(12);
    let nm = (zero_based.rem_euclid(12) + 1) as u8;
    (ny, nm)
}

/// Sakamoto's algorithm returning 0 = Sunday .. 6 = Saturday for any Gregorian date.
fn weekday_sun0_ymd(year: i32, month: u8, day: u8) -> u8 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let mut y = year;
    let m = i32::from(month).clamp(1, 12);
    if m < 3 {
        y -= 1;
    }
    ((y + y / 4 - y / 100 + y / 400 + T[(m - 1) as usize] + i32::from(day)).rem_euclid(7)) as u8
}

fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

#[cfg(test)]
fn first_weekday_sun0(day: u8, weekday_sun0: u8) -> u8 {
    (i32::from(weekday_sun0) - (i32::from(day) - 1)).rem_euclid(7) as u8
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

fn hover_hint_for_action(action: &HitAction, lang: xz_core::UiLang) -> Option<String> {
    let text = match action {
        HitAction::FileBack => xz_core::tr(
            lang,
            "返回上一级目录（Backspace / 侧键）",
            "Parent folder (Backspace)",
        ),
        HitAction::FileToggleView => {
            xz_core::tr(lang, "切换图标网格 / 紧凑列表", "Toggle grid / list view")
        }
        HitAction::FileCycleSort => {
            xz_core::tr(lang, "切换排序：名称 / 时间 / 类型", "Cycle sort order")
        }
        HitAction::FileRefresh => xz_core::tr(lang, "刷新当前目录", "Refresh folder"),
        HitAction::FileOpenFolder => {
            xz_core::tr(lang, "在资源管理器中打开", "Open in File Explorer")
        }
        HitAction::CycleTheme => xz_core::tr(lang, "切换悬浮窗琉璃主题", "Switch glass theme"),
        HitAction::ToggleFold => xz_core::tr(lang, "折叠为胶囊 / 展开卡片", "Collapse / expand"),
        HitAction::StackToggleEdit => xz_core::tr(lang, "编辑智能堆叠组件", "Edit Smart Stack"),
        HitAction::ClockToggleStyle => xz_core::tr(
            lang,
            "切换模拟表盘 / 数字时钟",
            "Toggle analog / digital clock",
        ),
        HitAction::MediaPrev => xz_core::tr(lang, "上一曲", "Previous track"),
        HitAction::MediaPlayPause => xz_core::tr(lang, "播放 / 暂停", "Play / Pause"),
        HitAction::MediaNext => xz_core::tr(lang, "下一曲", "Next track"),
        HitAction::MediaToggleOutputs => {
            xz_core::tr(lang, "切换音频输出设备", "Audio output devices")
        }
        HitAction::MediaCycleSession => xz_core::tr(lang, "切换媒体播放源", "Switch media source"),
        HitAction::MediaCycleSleepTimer => xz_core::tr(
            lang,
            "睡眠定时：15 / 30 / 60 分钟",
            "Sleep timer (15/30/60m)",
        ),
        HitAction::MediaToggleMute => xz_core::tr(lang, "静音 / 取消静音", "Mute / Unmute"),
        HitAction::MediaActivateSource => xz_core::tr(
            lang,
            "切回媒体播放器（双击空白切形态）",
            "Focus player (double-click to resize)",
        ),
        HitAction::QuickToggleMute => xz_core::tr(lang, "系统静音切换", "Toggle system mute"),
        HitAction::QuickToggleDnd => {
            xz_core::tr(lang, "切换灵动岛勿扰接管", "Toggle Do Not Disturb")
        }
        HitAction::QuickLockScreen => xz_core::tr(lang, "立即锁定电脑屏幕", "Lock workstation"),
        HitAction::QuickToggleTopmost => {
            xz_core::tr(lang, "切换始终置顶 / 固定桌面层", "Toggle always on top")
        }
        HitAction::QuickBrightnessStep(_) => xz_core::tr(
            lang,
            "点击循环 / 滚轮调节屏幕亮度",
            "Click or scroll brightness",
        ),
        HitAction::QuickOpenSettings => {
            xz_core::tr(lang, "打开 XzIsland 设置中心", "Open XzIsland Settings")
        }
        HitAction::NotifClearAll => xz_core::tr(lang, "清空全部通知", "Clear all notifications"),
        HitAction::FocusToggleRun => {
            xz_core::tr(lang, "开始 / 暂停专注计时", "Start / pause timer")
        }
        HitAction::FocusReset => xz_core::tr(lang, "重置当前计时", "Reset focus timer"),
        HitAction::FocusPreset(m) => {
            return Some(if lang.is_en() {
                format!("Set focus timer to {m} min")
            } else {
                format!("切换专注时长至 {m} 分钟")
            });
        }
        _ => return None,
    };
    Some(text.to_owned())
}

fn hover_top_pill_rects_for(w: f32, is_stack: bool) -> (Rect, Rect, Rect, Option<Rect>) {
    let pill_w = if is_stack { 84.0 } else { 56.0 };
    let pill_h = 20.0;
    let left = ((w - pill_w) * 0.5).max(8.0);
    let top = 4.0;
    let pill = Rect::xywh(left, top, pill_w, pill_h);
    if is_stack {
        let slot = pill_w / 3.0;
        let fold_hit = Rect::xywh(left - 2.0, 2.0, slot + 2.0, 24.0);
        let theme_hit = Rect::xywh(left + slot, 2.0, slot, 24.0);
        let edit_hit = Rect::xywh(left + slot * 2.0, 2.0, slot + 2.0, 24.0);
        (pill, fold_hit, theme_hit, Some(edit_hit))
    } else {
        // Compliant macOS >=24dp hit targets centered on each half of the top-center pill.
        let fold_hit = Rect::xywh(left - 2.0, 2.0, 30.0, 24.0);
        let theme_hit = Rect::xywh(left + 28.0, 2.0, 30.0, 24.0);
        (pill, fold_hit, theme_hit, None)
    }
}

fn pointer_in_top_pill_zone(pointer: Option<(f32, f32)>, pill: Rect) -> bool {
    let Some((px, py)) = pointer else {
        return false;
    };
    (0.0..=28.0).contains(&py) && px >= pill.left - 36.0 && px <= pill.right + 36.0
}

fn format_world_clock_relative_offset(target_offset_min: i16, local_offset_min: i16) -> String {
    let delta_min = i32::from(target_offset_min) - i32::from(local_offset_min);
    if delta_min == 0 {
        return "+0h".to_owned();
    }
    let sign = if delta_min > 0 { '+' } else { '-' };
    let abs = delta_min.unsigned_abs();
    let hours = abs / 60;
    let mins = abs % 60;
    if mins == 0 {
        format!("{sign}{hours}h")
    } else if mins == 30 {
        format!("{sign}{hours}.5h")
    } else {
        format!("{sign}{hours}:{mins:02}h")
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
            BuiltinWidgetKind::parse("builtin.clock_calendar"),
            Some(BuiltinWidgetKind::ClockCalendar)
        );
        assert_eq!(
            BuiltinWidgetKind::parse("builtin.weather"),
            Some(BuiltinWidgetKind::Weather)
        );
        assert_eq!(
            BuiltinWidgetKind::parse("builtin.sun_arc"),
            Some(BuiltinWidgetKind::SunArc)
        );
        assert_eq!(
            BuiltinWidgetKind::parse("builtin.batteries"),
            Some(BuiltinWidgetKind::Batteries)
        );
        assert_eq!(
            BuiltinWidgetKind::parse("builtin.world_clock"),
            Some(BuiltinWidgetKind::WorldClock)
        );
        assert_eq!(
            BuiltinWidgetKind::parse("builtin.compact_stats"),
            Some(BuiltinWidgetKind::CompactStats)
        );
        assert_eq!(
            BuiltinWidgetKind::parse("builtin.quick_controls"),
            Some(BuiltinWidgetKind::QuickControls)
        );
        assert_eq!(
            BuiltinWidgetKind::parse("builtin.photos"),
            Some(BuiltinWidgetKind::Photos)
        );
        assert_eq!(
            BuiltinWidgetKind::parse("builtin.notifications"),
            Some(BuiltinWidgetKind::Notifications)
        );
        assert_eq!(
            BuiltinWidgetKind::parse("builtin.widget_stack"),
            Some(BuiltinWidgetKind::WidgetStack)
        );
        assert_eq!(
            BuiltinWidgetKind::parse("builtin.focus_timer"),
            Some(BuiltinWidgetKind::FocusTimer)
        );
        assert_eq!(
            BuiltinWidgetKind::parse("builtin.storage"),
            Some(BuiltinWidgetKind::Storage)
        );
        assert_eq!(
            BuiltinWidgetKind::parse("builtin.countdown"),
            Some(BuiltinWidgetKind::Countdown)
        );
        assert_eq!(
            BuiltinWidgetKind::parse("builtin.clipboard"),
            Some(BuiltinWidgetKind::Clipboard)
        );
        assert_eq!(
            BuiltinWidgetKind::parse("builtin.sticky_note"),
            Some(BuiltinWidgetKind::StickyNote)
        );
        assert_eq!(
            BuiltinWidgetKind::parse("builtin.app_launcher"),
            Some(BuiltinWidgetKind::AppLauncher)
        );
        assert_eq!(
            BuiltinWidgetKind::parse("com.xzisland.temp_dns_cleaner"),
            None
        );
        // Smart Stack wheel conflict avoidance rules
        assert!(stack_child_consumes_wheel(BuiltinWidgetKind::Notifications));
        assert!(stack_child_consumes_wheel(BuiltinWidgetKind::ClockCalendar));
        assert!(stack_child_consumes_wheel(BuiltinWidgetKind::Clipboard));
        assert!(stack_child_consumes_wheel(BuiltinWidgetKind::StickyNote));
        assert!(stack_child_consumes_wheel(BuiltinWidgetKind::MiniMedia));
        assert!(!stack_child_consumes_wheel(BuiltinWidgetKind::Weather));
        assert!(!stack_child_consumes_wheel(BuiltinWidgetKind::FocusTimer));
        // Karaoke progress clamping
        let sample_lines = vec![
            xz_core::LyricLine {
                time_ms: 1000,
                text: "Hello".into(),
                translation: None,
                words: Vec::new(),
            },
            xz_core::LyricLine {
                time_ms: 3000,
                text: "World".into(),
                translation: None,
                words: Vec::new(),
            },
        ];
        assert!((compute_karaoke_progress(&sample_lines, 0, 2000) - 0.5).abs() < 0.01);
        assert_eq!(compute_karaoke_progress(&sample_lines, 0, 5000), 1.0);
        // Calendar month stepping
        assert_eq!(add_months(2026, 12, 1), (2027, 1));
        assert_eq!(add_months(2026, 1, -1), (2025, 12));
        assert_eq!(weekday_sun0_ymd(2026, 12, 1), 2); // Tuesday
    }

    #[test]
    fn calendar_math_handles_leap_years_and_month_start_weekdays() {
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2026, 2), 28);
        assert_eq!(days_in_month(2000, 2), 29);
        assert_eq!(days_in_month(1900, 2), 28);
        // 2026-12-09 is Wednesday (3) -> Dec 1 is Tuesday (2)
        assert_eq!(first_weekday_sun0(9, 3), 2);
        // If day 1 is Sunday (0), month starts on Sunday (0)
        assert_eq!(first_weekday_sun0(1, 0), 0);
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

    #[test]
    fn desktop_backdrop_occlusion_freeze_holds_through_minimize_cooldown() {
        let t0 = Instant::now();
        assert!(!should_freeze_desktop_backdrop(false, None, t0));
        assert!(should_freeze_desktop_backdrop(true, None, t0));
        assert!(should_freeze_desktop_backdrop(
            false,
            Some(t0),
            t0 + Duration::from_millis(120)
        ));
        assert!(!should_freeze_desktop_backdrop(
            false,
            Some(t0),
            t0 + Duration::from_millis(DESKTOP_MINIMIZE_SETTLE_MS + 10)
        ));
    }

    #[test]
    fn top_center_hover_pill_meets_hig_hit_targets_and_avoids_top_right_controls() {
        for w in [196.0_f32, 356.0, 372.0] {
            let (pill, fold_hit, theme_hit, stack_hit) = hover_top_pill_rects_for(w, false);
            assert!(stack_hit.is_none());
            assert!(
                (fold_hit.right - fold_hit.left) >= 24.0
                    && (fold_hit.bottom - fold_hit.top) >= 24.0,
                "fold hit target must be >= 24x24dp"
            );
            assert!(
                (theme_hit.right - theme_hit.left) >= 24.0
                    && (theme_hit.bottom - theme_hit.top) >= 24.0,
                "theme hit target must be >= 24x24dp"
            );
            let top_right_btn = Rect::xywh(w - 14.0 - 28.0, 14.0, 28.0, 28.0);
            assert!(
                intersect_rect(theme_hit, top_right_btn).is_none(),
                "top-center hover pill must never overlap top-right business button at w={w}"
            );
            assert!(
                intersect_rect(fold_hit, top_right_btn).is_none(),
                "top-center fold hit must never overlap top-right business button at w={w}"
            );
            let cx = (pill.left + pill.right) * 0.5;
            assert!(pointer_in_top_pill_zone(Some((cx, 12.0)), pill));
            assert!(!pointer_in_top_pill_zone(Some((cx, 40.0)), pill));
            assert!(!pointer_in_top_pill_zone(None, pill));
        }

        let (_pill, fold_hit, theme_hit, edit_hit) = hover_top_pill_rects_for(344.0, true);
        let edit_hit = edit_hit.expect("stack pill must expose 3rd edit button");
        assert!((fold_hit.right - fold_hit.left) >= 24.0);
        assert!((theme_hit.right - theme_hit.left) >= 24.0);
        assert!((edit_hit.right - edit_hit.left) >= 24.0);
    }

    #[test]
    fn world_clock_relative_offset_handles_cross_day_zones() {
        // Beijing (+8) vs New York (-5) is -13h, not +11h
        assert_eq!(format_world_clock_relative_offset(-300, 480), "-13h");
        // Beijing (+8) vs Tokyo (+9) is +1h
        assert_eq!(format_world_clock_relative_offset(540, 480), "+1h");
        // Beijing (+8) vs Mumbai (+5:30) is -2.5h
        assert_eq!(format_world_clock_relative_offset(330, 480), "-2.5h");
        assert_eq!(format_world_clock_relative_offset(480, 480), "+0h");
    }

    #[test]
    fn media_concentric_radii_scrub_mapping_and_tooltips_conform_to_hig() {
        assert_eq!(media_concentric_radius(24.0, 14.0), 10.0);
        assert_eq!(media_concentric_radius(24.0, 16.0), 8.0);
        let bar = Rect::xywh(20.0, 100.0, 200.0, 4.0);
        assert_eq!(media_scrub_fraction(0.0, bar), 0.0);
        assert_eq!(media_scrub_fraction(120.0, bar), 0.5);
        assert_eq!(media_scrub_fraction(999.0, bar), 1.0);

        assert!(HitAction::MediaSeek(0.1).same_control(&HitAction::MediaSeek(0.8)));
        assert!(HitAction::MediaSetVolume(0.2).same_control(&HitAction::MediaSetVolume(0.9)));
        assert!(!HitAction::FocusPreset(15).same_control(&HitAction::FocusPreset(25)));
        assert!(HitAction::FocusPreset(25).same_control(&HitAction::FocusPreset(25)));

        for action in [
            HitAction::MediaPlayPause,
            HitAction::MediaToggleOutputs,
            HitAction::MediaCycleSession,
            HitAction::MediaCycleSleepTimer,
            HitAction::MediaToggleMute,
            HitAction::QuickLockScreen,
            HitAction::QuickToggleDnd,
            HitAction::QuickBrightnessStep(15),
            HitAction::NotifClearAll,
            HitAction::FocusReset,
            HitAction::FocusPreset(25),
            HitAction::ToggleFold,
            HitAction::CycleTheme,
        ] {
            let zh = hover_hint_for_action(&action, xz_core::UiLang::from_code("zh-CN"));
            let en = hover_hint_for_action(&action, xz_core::UiLang::from_code("en-US"));
            assert!(zh.is_some_and(|s| !s.is_empty()), "missing zh tooltip");
            assert!(en.is_some_and(|s| !s.is_empty()), "missing en tooltip");
        }
    }

    #[test]
    fn all_builtin_widget_grid_spans_and_presets_are_valid_and_within_bounds() {
        for kind in BuiltinWidgetKind::ALL {
            let ((min_w, min_h), (max_w, max_h)) = kind.min_max_size();
            let def = kind.default_grid_span();
            if kind != BuiltinWidgetKind::DesktopLyrics {
                assert!(
                    def.cols == 2 || def.cols == 4,
                    "{kind:?} default width must be strictly 2 or 4 grid cols for uniform alignment, got {def:?}"
                );
            }
            let (dw, dh) = def.size_dp();
            assert_eq!(kind.default_size(), (dw, dh));
            assert!(
                dw >= min_w && dw <= max_w && dh >= min_h && dh <= max_h,
                "{kind:?} default {def:?} ({dw}x{dh}) outside min_max ({min_w}x{min_h}..{max_w}x{max_h})"
            );
            let presets = kind.grid_presets();
            assert!(!presets.is_empty() && presets.len() <= 10);
            assert!(
                presets.contains(&def),
                "{kind:?} grid_presets must include its default span {def:?}"
            );
            let mut seen = HashSet::new();
            for &span in presets {
                assert!(seen.insert(span), "{kind:?} duplicate preset {span:?}");
                let (pw, ph) = span.size_dp();
                assert!(
                    pw >= min_w && pw <= max_w && ph >= min_h && ph <= max_h,
                    "{kind:?} preset {span:?} ({pw}x{ph}) outside min_max ({min_w}x{min_h}..{max_w}x{max_h})"
                );
            }
        }
    }

    #[test]
    fn media_widget_layouts_never_overlap_title_and_scrub_bar() {
        for (w, h) in [(144.0_f32, 144.0_f32), (176.0, 176.0), (196.0, 196.0)] {
            let lay = media_square_2x2_layout(w, h);
            let scrub_hit_top = lay.bar_rect.top - lay.bar_hit_pad_y;
            let scrub_hit_bottom = lay.bar_rect.bottom + lay.bar_hit_pad_y;
            let btn_top = lay.transport_cy - lay.transport_h * 0.5;
            assert!(
                lay.art_rect.bottom <= lay.title_rect.top,
                "2x2 ({w}x{h}): artwork overlaps title"
            );
            assert!(
                lay.title_rect.bottom <= lay.subtitle_rect.top + 0.5,
                "2x2 ({w}x{h}): title overlaps subtitle"
            );
            assert!(
                lay.subtitle_rect.bottom <= scrub_hit_top,
                "2x2 ({w}x{h}): subtitle bottom {} overlaps scrub hit top {}",
                lay.subtitle_rect.bottom,
                scrub_hit_top
            );
            assert!(
                scrub_hit_bottom <= btn_top,
                "2x2 ({w}x{h}): scrub hit bottom {} overlaps transport top {}",
                scrub_hit_bottom,
                btn_top
            );
        }

        for (w, h) in [(304.0_f32, 64.0_f32), (304.0, 144.0), (372.0, 116.0)] {
            let lay = media_wide_4x2_layout(w, h, 240.0, 2);
            let scrub_hit_top = lay.bar_rect.top - lay.bar_hit_pad_y;
            let btn_bottom = lay.transport_cy + lay.transport_btn_h * 0.5;
            assert!(
                lay.title_rect.bottom <= lay.subtitle_rect.top + 0.5,
                "wide ({w}x{h}): title overlaps subtitle"
            );
            assert!(
                lay.subtitle_rect.bottom <= scrub_hit_top,
                "wide ({w}x{h}): subtitle bottom {} overlaps scrub hit top {}",
                lay.subtitle_rect.bottom,
                scrub_hit_top
            );
            assert!(
                btn_bottom <= scrub_hit_top,
                "wide ({w}x{h}): transport bottom {} overlaps scrub hit top {}",
                btn_bottom,
                scrub_hit_top
            );
            assert!(
                lay.bar_rect.right - lay.bar_rect.left >= 40.0,
                "wide ({w}x{h}): scrub bar width too narrow"
            );
        }
    }
}
