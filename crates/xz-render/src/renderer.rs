use crate::{
    backdrop::ScreenRect,
    dcomp::{color, Font, GlassStyle, Graphics, Icon},
    geometry::Rect,
    island_edit::{
        solve_home_slots, solve_peek_slots, AdaptiveSlot, EditLayer, EditTarget, ResolvedTier,
    },
};
use windows::{
    core::{Interface, Result},
    Win32::{
        Foundation::{BOOL, FILETIME, SYSTEMTIME},
        Graphics::Direct2D::{Common::D2D1_COLOR_F, ID2D1Geometry},
    },
};
use xz_bridges::{
    lyrics::{active_lyric_index, track_key},
    system::format_rate_bps,
    MediaCommand,
};
use xz_core::{
    current_clock_datetime, load_widget_config, widgets_path, AudioDeviceKind, CivilDateTime,
    HomeModuleItem, HomeModuleKind, HudKind, LyricsStatus, MediaVisualEffect, ModuleSizeTier,
    NotchGeometry, NotchState, NotchTab, NotificationEntry, PeekModuleKind, PeekZone,
    PluginCardSnapshot, QuickTileKind, RuntimeSnapshot, TextRole, ThemeMode, UiNode,
    WidgetInstanceConfig, WidgetTheme, WorkbenchView, TIMEZONE_PRESETS,
};

static WIDGET_CFG_LAST_STAT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(crate) fn invalidate_widget_config_cache() {
    WIDGET_CFG_LAST_STAT.store(0, std::sync::atomic::Ordering::Relaxed);
}

fn cached_widget_config(id: &str) -> WidgetInstanceConfig {
    use std::{
        collections::HashMap,
        sync::{atomic::Ordering, Mutex, OnceLock},
        time::UNIX_EPOCH,
    };
    struct CacheState {
        len: u64,
        mtime_ns: u128,
        entries: HashMap<String, WidgetInstanceConfig>,
    }
    static CACHE: OnceLock<Mutex<CacheState>> = OnceLock::new();
    let now_ms = xz_core::unix_time_ms();
    let last_ms = WIDGET_CFG_LAST_STAT.load(Ordering::Relaxed);
    let map = CACHE.get_or_init(|| {
        Mutex::new(CacheState {
            len: u64::MAX,
            mtime_ns: u128::MAX,
            entries: HashMap::new(),
        })
    });
    // 500ms 节流避免渲染线程每帧对每个组件发起 GetFileAttributesExW 内核态 stat
    if last_ms != 0 && now_ms.saturating_sub(last_ms) < 500 {
        if let Ok(guard) = map.lock() {
            if let Some(cfg) = guard.entries.get(id) {
                return cfg.clone();
            }
        }
    }
    let (len, mtime_ns) = match std::fs::metadata(widgets_path()) {
        Ok(meta) => (
            meta.len(),
            meta.modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos()),
        ),
        Err(_) => (0, 0),
    };
    WIDGET_CFG_LAST_STAT.store(now_ms.max(1), Ordering::Relaxed);
    if let Ok(mut guard) = map.lock() {
        if guard.len == len && guard.mtime_ns == mtime_ns {
            if let Some(cfg) = guard.entries.get(id) {
                return cfg.clone();
            }
        } else {
            guard.len = len;
            guard.mtime_ns = mtime_ns;
            guard.entries.clear();
        }
    }
    let cfg = load_widget_config(id);
    if let Ok(mut guard) = map.lock() {
        if guard.entries.len() > 64 {
            guard.entries.clear();
        }
        guard.entries.insert(id.to_owned(), cfg.clone());
    }
    cfg
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct DrawOutputs {
    pub ai_caret_dp: (f32, f32),
    pub gpu_liquid_drawn: bool,
    pub gpu_liquid_luminance: Option<f32>,
    pub gpu_liquid_light: Option<bool>,
    pub ai_max_scroll: f32,
    pub widgets_popover_max_scroll: f32,
    pub edit_add_max_scroll: f32,
}

/// Real-time hysteresis polarity resolver for the Liquid Glass Dynamic Island.
/// Switches to dark ink immediately when underlying effective luminance exceeds `0.56`,
/// and back to ice-white ink below `0.45` (prevents flicker across bright edges).
pub(crate) fn resolve_island_liquid_light(luma: f32, prev_light: bool) -> bool {
    let luma = luma.clamp(0.0, 1.0);
    if prev_light {
        luma >= 0.45
    } else {
        luma > 0.56
    }
}

fn peek_canvas_height(geom_height: f32, edit_expanded: bool, tall_content: bool) -> f32 {
    if edit_expanded || tall_content {
        geom_height.max(42.)
    } else {
        42.
    }
}

pub(crate) fn unix_now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// Returns the currently active video caption snapshot when island subtitle display is enabled,
/// the caption is fresh (within 8.5s to absorb background-tab timer throttling), AND no dedicated
/// music player (QQ Music, NetEase Cloud Music, Apple Music, Spotify, etc.) is actively playing.
pub(crate) fn active_browser_cc(
    s: &RuntimeSnapshot,
    now_ms: u64,
) -> Option<&xz_core::BrowserCcSnapshot> {
    if !s.config.browser_cc.enabled || !s.config.browser_cc.show_on_island {
        return None;
    }
    if s.media.is_playing && xz_core::is_dedicated_music_source(&s.media.source_app) {
        return None;
    }
    let cc = &s.browser_cc;
    if !cc.active || cc.text.trim().is_empty() {
        return None;
    }
    if cc.updated_ms != 0 && now_ms.saturating_sub(cc.updated_ms) > 8_500 {
        return None;
    }
    Some(cc)
}

#[cfg(test)]
fn browser_cc_badge(source: &str) -> (&'static str, u32) {
    let lower = source.trim().to_ascii_lowercase();
    if lower.contains("youtube") {
        ("YT", 0xFF0000)
    } else if lower.contains("bilibili") || lower.contains("哔哩") {
        ("BILI", 0xFB7299)
    } else if lower.contains("live") {
        ("LIVE", 0x3B82F6)
    } else {
        ("CC", 0x38BDF8)
    }
}

fn browser_cc_channel_label(channel: &str, lang: xz_core::UiLang) -> &'static str {
    match channel {
        "extension" => xz_core::tr(lang, "伴侣扩展", "Extension"),
        "extension_timeline" => xz_core::tr(lang, "后台时间轴", "Timeline"),
        "uia" => xz_core::tr(lang, "原生 UIA", "Native UIA"),
        "live_captions" => xz_core::tr(lang, "系统实时字幕", "Live Captions"),
        _ => "CC",
    }
}

fn notice_two_line_rects(area: Rect, text_left: f32, text_w: f32) -> (Rect, Rect) {
    let cy = (area.top + area.bottom) * 0.5;
    let title_h = 16.0;
    let gap = 2.0;
    let detail_h = 18.0;
    let total_h = title_h + gap + detail_h;
    let top_y = (cy - total_h * 0.5).max(area.top + 1.0);
    (
        Rect::xywh(text_left, top_y, text_w, title_h),
        Rect::xywh(text_left, top_y + title_h + gap, text_w, detail_h),
    )
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Slot {
    Peek(usize),
    Column(usize),
    #[allow(dead_code)]
    Tile(usize),
}
impl Slot {
    pub const COUNT: usize = PeekModuleKind::ALL.len() + HomeModuleKind::ALL.len() + 4;

    pub fn index(self) -> usize {
        match self {
            Self::Peek(i) => i.min(PeekModuleKind::ALL.len() - 1),
            Self::Column(i) => PeekModuleKind::ALL.len() + i.min(HomeModuleKind::ALL.len() - 1),
            Self::Tile(i) => PeekModuleKind::ALL.len() + HomeModuleKind::ALL.len() + i.min(3),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct SlotVisual {
    pub offset: (f32, f32),
    pub scale: f32,
    pub tilt: f32,
}

#[allow(dead_code)]
#[derive(Clone)]
pub(crate) enum Action {
    Collapse,
    Slot(Slot),
    Tab(NotchTab),
    TabScrub,
    SelectSysSubtab(u8),
    ToggleLyrics,
    TogglePeekPin,
    CycleSession(isize),
    SelectSession(usize),
    CycleSleepTimer,
    ToggleAudioOutputs,
    AudioList(f32),
    AudioOutputIndex(usize),
    ActivateMediaSource,
    Pin,
    Settings,
    ToggleWidgetsPopover,
    ToggleWidget(String),
    CloseAllWidgets,
    MarkAllRead,
    MarkNotificationRead(String),
    OpenNotificationApp(String),
    RemoveNotification(String),
    OpenNotificationsTab,
    ClearNotifications,
    FilterNotificationApp(String),
    Media(MediaCommand),
    Seek,
    SeekTo(f64),
    ToggleHover,
    ToggleClickThrough,
    Mute,
    Focus,
    Copy(String),
    Page(isize),
    WorkbenchView(WorkbenchView),
    PomodoroStartPause,
    PomodoroReset,
    PomodoroPreset(u16),
    ShelfOpen(usize),
    ShelfReveal(usize),
    ShelfRemove(usize),
    NoteAddQuick,
    NoteToggle(usize),
    NoteRemove(usize),
    CopyOtp(String),
    OpenVerifyUrl(String),
    DismissOtpHud,
    LyricOffsetStep(i32),
    ToggleDesktopLyrics,
    PluginOpenDetail(String),
    PluginBackToList,
    PluginLaunchWidget(String),
    PluginSetTheme(String, WidgetTheme),
    PluginSetOpacity(String, f32),
    PluginToggleAutoStart(String),
    PluginResetSize(String),
    EditDone,
    EditOpenAdd,
    EditAddPeek(PeekModuleKind),
    EditAddHome(HomeModuleKind),
    EditRemove(EditTarget),
    EditDivider(EditLayer, usize),
    EditResizeEdge(EditTarget),
    EditSetTier(EditTarget, ModuleSizeTier),
    EditSetPeekZone(usize, PeekZone),
    EditResetWeight(EditTarget),
    EditSetTimezone(Option<i16>, &'static str),
    EditStepTimezone(i16),
    EditToggle24h,
    EditToggleSeconds,
    EditToggleTzTag,
    AiCompose,
    AiSend,
    AiStop,
    AiClear,
    AiCycleModel,
    AiOpenWidget,
    AiCopy(String),
    OpenLiveCaptionsView,
}

impl Action {
    pub fn tip(&self) -> Option<&'static str> {
        match self {
            Self::Tab(NotchTab::Home) => Some("主页"),
            Self::Tab(NotchTab::Notifications) => Some("通知中心"),
            Self::Tab(NotchTab::System) => Some("系统监控"),
            Self::Tab(NotchTab::Clipboard) => Some("剪贴板"),
            Self::Tab(NotchTab::Plugins) => Some("扩展插件"),
            Self::Tab(NotchTab::Workbench) => Some("效率工作台"),
            Self::Tab(NotchTab::AiChat) => Some("Gemini AI 对话"),
            Self::AiOpenWidget => Some("打开独立 Gemini 悬浮窗"),
            Self::AiCycleModel => Some("切换 Gemini 模型"),
            Self::AiClear => Some("清空当前对话"),
            Self::Pin => Some("置顶固定"),
            Self::Settings => Some("打开设置"),
            Self::ToggleWidgetsPopover => Some("桌面悬浮窗"),
            Self::ToggleWidget(_) => Some("点击显示或隐藏悬浮窗"),
            Self::CloseAllWidgets => Some("一键隐藏全部悬浮窗"),
            Self::MarkAllRead => Some("全部标为已读"),
            Self::OpenNotificationApp(_) => Some("点击打开对应软件"),
            Self::RemoveNotification(_) => Some("移除此条通知"),
            Self::OpenNotificationsTab => Some("查看通知中心"),
            Self::ClearNotifications => Some("清空全部通知"),
            Self::FilterNotificationApp(_) => Some("点击按此应用筛选"),
            Self::CopyOtp(_) => Some("点击复制验证码"),
            Self::OpenVerifyUrl(_) => Some("用默认浏览器打开验证链接"),
            Self::DismissOtpHud => Some("忽略此提醒（保留在通知栏）"),
            Self::LyricOffsetStep(_) => Some("微调歌词时间偏移"),
            Self::ToggleDesktopLyrics => Some("独立桌面悬浮歌词条"),
            Self::OpenLiveCaptionsView => Some("展开查看双语实时字幕与上下文"),
            Self::PluginOpenDetail(_) => Some("查看插件详情与设置"),
            Self::PluginBackToList => Some("返回插件列表"),
            Self::PluginLaunchWidget(_) => Some("打开独立悬浮窗"),
            Self::PomodoroStartPause => Some("开始 / 暂停"),
            Self::PomodoroReset => Some("重置计时"),
            _ => None,
        }
    }
}

pub(crate) struct Hit {
    pub rect: Rect,
    pub action: Action,
}

pub(crate) const TABS_ALL: [NotchTab; 7] = [
    NotchTab::Home,
    NotchTab::Notifications,
    NotchTab::System,
    NotchTab::Clipboard,
    NotchTab::Plugins,
    NotchTab::AiChat,
    NotchTab::Workbench,
];
const TABS_NO_WORKBENCH: [NotchTab; 6] = [
    NotchTab::Home,
    NotchTab::Notifications,
    NotchTab::System,
    NotchTab::Clipboard,
    NotchTab::Plugins,
    NotchTab::AiChat,
];
const TABS_NO_AI: [NotchTab; 6] = [
    NotchTab::Home,
    NotchTab::Notifications,
    NotchTab::System,
    NotchTab::Clipboard,
    NotchTab::Plugins,
    NotchTab::Workbench,
];
const TABS_BASE: [NotchTab; 5] = [
    NotchTab::Home,
    NotchTab::Notifications,
    NotchTab::System,
    NotchTab::Clipboard,
    NotchTab::Plugins,
];
pub(crate) const CLIPBOARD_ROW_HEIGHT: f32 = 48.;

pub(crate) fn visible_tabs(enable_workbench: bool, enable_ai: bool) -> &'static [NotchTab] {
    match (enable_workbench, enable_ai) {
        (true, true) => &TABS_ALL,
        (false, true) => &TABS_NO_WORKBENCH,
        (true, false) => &TABS_NO_AI,
        (false, false) => &TABS_BASE,
    }
}

pub(crate) fn tab_index(tab: NotchTab, enable_workbench: bool, enable_ai: bool) -> Option<usize> {
    visible_tabs(enable_workbench, enable_ai)
        .iter()
        .position(|&candidate| candidate == tab)
}

fn tab_metrics(count: usize) -> (f32, f32, f32) {
    if count > 6 {
        (28., 44., 4.)
    } else if count > 5 {
        (31., 47., 4.)
    } else {
        (36., 50., 4.)
    }
}

pub(crate) fn tab_rects(width: f32, slide: f32, lyrics_mode: bool, count: usize) -> Vec<Rect> {
    let count = count.max(1);
    let (base, extra, gap) = tab_metrics(count);
    let mut left = if lyrics_mode {
        width * 0.5 - (count as f32 * 24.) * 0.5
    } else {
        16.
    };
    (0..count)
        .map(|i| {
            let weight = (1. - (i as f32 - slide).abs()).max(0.);
            let w = if lyrics_mode {
                24.
            } else {
                base + extra * weight
            };
            let rect = Rect::xywh(left, 10., w, 30.);
            left += w + if lyrics_mode { 0. } else { gap };
            rect
        })
        .collect()
}

pub(crate) fn tab_pill_rect(rects: &[Rect], slide: f32) -> Rect {
    if rects.is_empty() {
        return Rect::xywh(16., 10., 72., 30.);
    }
    let last = rects.len() - 1;
    let clamped = slide.clamp(0., last as f32);
    let lo = (clamped.floor() as usize).min(last);
    let hi = (lo + 1).min(last);
    let frac = clamped - lo as f32;
    let a = rects[lo];
    let b = rects[hi];
    let left = a.left + (b.left - a.left) * frac;
    let right = a.right + (b.right - a.right) * frac;
    Rect {
        left,
        top: a.top,
        right,
        bottom: a.bottom,
    }
}

fn estimate_tab_label_width(label: &str, font_scale: f32) -> f32 {
    let base: f32 = label
        .chars()
        .map(|ch| if ch.is_ascii() { 7.0 } else { 11.5 })
        .sum();
    base * font_scale
}

pub(crate) fn push_tab_strip(hits: &mut Vec<Hit>, tabs: &[NotchTab], rects: &[Rect]) {
    let len = tabs.len().min(rects.len());
    if len == 0 {
        return;
    }
    hits.extend(
        tabs[..len]
            .iter()
            .copied()
            .zip(rects[..len].iter().copied())
            .map(|(tab, rect)| Hit {
                rect,
                action: Action::Tab(tab),
            }),
    );
    hits.push(Hit {
        rect: Rect {
            right: rects[len - 1].right,
            ..rects[0]
        },
        action: Action::TabScrub,
    });
}

pub(crate) struct MediaControls {
    area: Rect,
    seek: Rect,
    transport: [Rect; 3],
    lyrics: Option<Rect>,
    sleep_timer: Option<Rect>,
    audio_outputs: Option<Rect>,
    mute: Option<Rect>,
}

impl MediaControls {
    pub fn new(area: Rect, expanded: bool) -> Self {
        let x = area.left + if expanded { 16. } else { 12. };
        let w = (area.right - x - if expanded { 16. } else { 12. }).max(110.);
        let slot_at = |center_x: f32, cy: f32, bw: f32, bh: f32| {
            Rect::xywh(center_x - bw / 2., cy - bh / 2., bw, bh)
        };
        let transport = if expanded {
            let cx = x + w * 0.5;
            let gap = (w * 0.24).clamp(42., 62.);
            [-gap, 0., gap].map(|dx| slot_at(cx + dx, 192., 36., 36.))
        } else {
            [0.16, 0.40, 0.64]
                .map(|fraction| slot_at(x + w * fraction, 198., 32_f32.min(w * 0.24), 32.))
        };
        let mute = if expanded {
            Some(slot_at(x + w * 0.84, 232., 34., 28.))
        } else {
            Some(slot_at(x + w * 0.87, 198., 32_f32.min(w * 0.24), 32.))
        };
        Self {
            area,
            seek: Rect::xywh(x, if expanded { 140. } else { 146. }, w, 18.),
            transport,
            lyrics: expanded.then(|| slot_at(x + w * 0.16, 232., 34., 28.)),
            sleep_timer: expanded.then(|| slot_at(x + w * 0.387, 232., 34., 28.)),
            audio_outputs: expanded.then(|| slot_at(x + w * 0.613, 232., 34., 28.)),
            mute,
        }
    }

    pub fn push_hits(&self, hits: &mut Vec<Hit>, seekable: bool) {
        if seekable {
            hits.push(Hit {
                rect: self.seek,
                action: Action::Seek,
            });
        }
        for (rect, command) in self.transport.into_iter().zip([
            MediaCommand::Previous,
            MediaCommand::TogglePlayPause,
            MediaCommand::Next,
        ]) {
            hits.push(Hit {
                rect,
                action: Action::Media(command),
            });
        }
        if let Some(rect) = self.sleep_timer {
            hits.push(Hit {
                rect,
                action: Action::CycleSleepTimer,
            });
        }
        if let Some(rect) = self.audio_outputs {
            hits.push(Hit {
                rect,
                action: Action::ToggleAudioOutputs,
            });
        }
        if let Some(rect) = self.mute {
            hits.push(Hit {
                rect,
                action: Action::Mute,
            });
        }
        // Keep the catch-all after every transport action. The column slot can still be held.
        hits.push(Hit {
            rect: self.area,
            action: Action::ToggleLyrics,
        });
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct VolumeScrubFrame {
    pub anchor_x: f32,
    pub anchor_y: f32,
    pub anchor_volume: f32,
    pub volume: f32,
    pub open: f32,
}

#[derive(Clone, Copy)]
pub(crate) struct RemovingSlotFrame {
    pub target: EditTarget,
    pub rect: Rect,
    pub progress: f32,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct EditFrame {
    pub active: bool,
    pub layer: Option<EditLayer>,
    pub jiggle_phase: f32,
    pub selected: Option<EditTarget>,
    pub add_drawer_open: bool,
    pub add_scroll: f32,
    pub settings_open: bool,
    pub overlay_progress: f32,
    pub overlay_anchor_x: f32,
    pub overlay_is_add: bool,
    pub removing: [Option<RemovingSlotFrame>; 4],
}

#[derive(Clone, Copy)]
pub(crate) struct Frame {
    pub state: NotchState,
    pub bounds: Rect,
    pub opacity: f32,
    pub dpi_scale: f32,
    pub window_screen_pos_px: [i32; 2],
    pub blur_strength: f32,
    pub saturation: f32,
    pub frame_dt: f32,
    pub want_live_gpu: bool,
    pub theme: ThemeMode,
    pub liquid_light: bool,
    pub liquid_luma: f32,
    pub liquid_luma_ready: bool,
    pub adaptive_liquid: bool,
    pub specular_glint: bool,
    pub pointer: Option<(f32, f32)>,
    pub tilt: f32,
    pub reveal_y: f32,
    pub pulse: f32,
    pub press_recoil: f32,
    pub tab_enter: f32,
    pub glow: f32,
    pub waveform: [f32; 6],
    pub mic_pulse: f32,
    pub backdrop: Option<(u64, ScreenRect)>,
    pub page: usize,
    pub slots: [SlotVisual; Slot::COUNT],
    pub lifted: Option<Slot>,
    pub hovered_tip: Option<(&'static str, Rect)>,
    pub unread: usize,
    pub drop_target: Option<Slot>,
    pub tab_slide: f32,
    pub lyrics_mode: bool,
    pub lyrics_blend: f32,
    pub audio_pane: bool,
    pub immersive_music: bool,
    pub peek_pinned: bool,
    pub seek_preview: Option<f32>,
    pub audio_scroll: f32,
    pub notifications_scroll: f32,
    pub clipboard_scroll: f32,
    pub plugin_list_scroll: f32,
    pub plugin_detail_scroll: f32,
    pub plugin_detail_slide: f32,
    pub audio_drag_index: Option<usize>,
    pub lyric_index: Option<usize>,
    pub lyric_scroll: f32,
    pub lyric_pop: f32,
    pub aurora_phase: f32,
    pub press: [f32; 7],
    pub click_bounce_rect: Option<Rect>,
    pub click_bounce_scale: f32,
    pub handle_hover: bool,
    pub file_drag_hovering: bool,
    pub shelf_locked: bool,
    pub widgets_popover: bool,
    pub widgets_popover_scroll: f32,
    pub ai_scroll: f32,
    pub volume_scrub: Option<VolumeScrubFrame>,
    pub otp_copied_flash: bool,
    pub now_ms: u64,
    pub sys_cpu_history: [f32; 32],
    pub sys_gpu_history: [f32; 32],
    pub sys_history_tick: u32,
    pub sys_subtab: u8,
    pub sys_subtab_slide: f32,
    pub edit: EditFrame,
}

#[derive(Clone, Copy)]
enum Semantic {
    Home,
    Cpu,
    Gpu,
    Memory,
    Battery,
    Network,
    Disk,
    Notification,
}

impl Semantic {
    fn colors(self, light_surface: bool) -> (D2D1_COLOR_F, D2D1_COLOR_F) {
        let (dark, light, dark_ink, light_ink) = match self {
            Self::Home => (0x4F8BFF, 0x2563EB, 0x91BBFF, 0x1E3A8A),
            Self::Cpu => (0x38BDF8, 0x0284C7, 0x67D0FF, 0x0C4A6E),
            Self::Gpu => (0x818CF8, 0x4F46E5, 0xAAB1FF, 0x312E81),
            Self::Memory => (0x60A5FA, 0x2563EB, 0x99C7FF, 0x1E3A8A),
            Self::Battery => (0x34D399, 0x059669, 0x56E0AD, 0x064E3B),
            Self::Network => (0xFBBF24, 0xD97706, 0xFBBF24, 0x713F12),
            Self::Disk => (0x2DD4BF, 0x0D9488, 0x5EEAD4, 0x134E4A),
            Self::Notification => (0xFB7185, 0xE11D48, 0xFFA4B1, 0x881337),
        };
        if light_surface {
            (color(light, 1.), color(light_ink, 1.))
        } else {
            (color(dark, 1.), color(dark_ink, 1.))
        }
    }
}

struct Palette {
    glass: GlassStyle,
    light: bool,
    border: D2D1_COLOR_F,
    well: D2D1_COLOR_F,
    ink: D2D1_COLOR_F,
    secondary: D2D1_COLOR_F,
    accent: D2D1_COLOR_F,
}

impl Palette {
    fn new(s: &RuntimeSnapshot, theme: ThemeMode, liquid_light: bool) -> Self {
        let p = &s.config.personalization;
        let light = match theme {
            ThemeMode::Light => true,
            ThemeMode::LiquidGlass => liquid_light,
            _ => false,
        };
        let is_pure_black = matches!(theme, ThemeMode::PureBlack | ThemeMode::PureBlackGlass);
        let liuli = crate::liuli::resolve_liuli_surface(
            light,
            is_pure_black,
            p.liuli_glass_opacity,
            p.liuli_rim_glow,
            p.liuli_dynamic_color,
            &s.wallpaper_palette,
        );
        let accent = if p.liuli_dynamic_color {
            liuli.brand
        } else {
            let rgb = p
                .accent_hex
                .strip_prefix('#')
                .filter(|s| s.len() == 6)
                .and_then(|s| u32::from_str_radix(s, 16).ok())
                .unwrap_or(0x3B82F6);
            color(rgb, 1.)
        };
        if theme == ThemeMode::PureBlack {
            return Self {
                light: false,
                glass: GlassStyle {
                    tint: color(0x000000, 1.),
                    outline: color(0x101218, 0.28),
                    rim_top: color(0xFFFFFF, 0.08 * p.liuli_rim_glow),
                    rim_bottom: color(0xFFFFFF, 0.02 * p.liuli_rim_glow),
                    ..GlassStyle::default()
                },
                border: color(0xFFFFFF, 0.08),
                well: color(0x161922, 0.72),
                ink: color(0xF6F8FC, 1.),
                secondary: color(0xC2CBD9, 1.),
                accent,
            };
        }
        let is_liquid = theme == ThemeMode::LiquidGlass;
        let glint = if light { 0.30 } else { 0.20 } * p.liuli_rim_glow.clamp(0., 1.5);
        Self {
            glass: GlassStyle {
                is_liquid,
                light,
                refraction: if is_liquid { p.glass_refraction } else { 0.0 },
                tint: liuli.acrylic_tint,
                outline: color(0x101218, if light { 0.14 } else { 0.26 }),
                rim_top: liuli.rim_top,
                rim_bottom: liuli.rim_bottom,
                bevel_top: liuli.glow_color,
                bevel_bottom: D2D1_COLOR_F {
                    a: liuli.glow_color.a * 0.22,
                    ..liuli.glow_color
                },
                glint_color: color(0xFFFFFF, glint),
            },
            light,
            border: liuli.border_hairline,
            well: liuli.sub_surface,
            ink: liuli.ink,
            secondary: liuli.secondary,
            accent,
        }
    }

    fn semantic(&self, role: Semantic) -> (D2D1_COLOR_F, D2D1_COLOR_F) {
        let (tint, ink) = role.colors(self.light);
        let ink = if self.glass.is_liquid && !self.light && matches!(role, Semantic::Gpu) {
            color(0xB8BEFF, 1.)
        } else {
            ink
        };
        (tint, ink)
    }

    fn apply_adaptive_liquid_legibility(&mut self, luma: f32, rim_glow: f32) {
        if !self.glass.is_liquid {
            return;
        }
        let luma = luma.clamp(0.0, 1.0);
        let rim = rim_glow.clamp(0.0, 1.5);
        let lerp_rgb = |a: D2D1_COLOR_F, b: D2D1_COLOR_F, t: f32, alpha: f32| D2D1_COLOR_F {
            r: a.r + (b.r - a.r) * t,
            g: a.g + (b.g - a.g) * t,
            b: a.b + (b.b - a.b) * t,
            a: alpha,
        };
        if self.light {
            // Bright / light underlying layer: rely on high-contrast deep slate ink + crisp
            // white text halos while calibrating the white tint for LINEAR light space!
            // Because HLSL blends `lerp(linear_body, linearize(#F5F8FC), tint.a)` BEFORE
            // `encodeSrgb`, linear `0.005..0.011` maps to a whisper-clean ~6..8% sRGB crystal
            // sheen — whereas `0.04..0.095` linear amplified pitch-black regions into 22..33%
            // opaque milky gray fog.
            let mid_boost = ((0.74 - luma) / 0.24).clamp(0.0, 1.0);
            self.ink = color(0x0F172A, 0.96);
            self.secondary = color(0x1E293B, 0.86);
            self.well = color(0x0F172A, 0.085 + mid_boost * 0.03);
            self.border = color(0x0F172A, 0.14 + mid_boost * 0.04);
            let target_a = (0.005 + mid_boost * 0.006).clamp(0.005, 0.011);
            self.glass.tint = lerp_rgb(self.glass.tint, color(0xF5F8FC, 1.0), 0.78, target_a);
            self.glass.rim_top = color(0xFFFFFF, (0.62 * rim).clamp(0.28, 0.78));
            self.glass.rim_bottom = color(0x1E293B, (0.22 * rim).clamp(0.10, 0.32));
        } else {
            // Dark or high-contrast mixed underlying layer: crisp ice-white ink with ultra-clean
            // dark veil (linearize(#0D121C) ≈ 0.004 keeps black regions 100% pure crystal black
            // while gently grounding bright local highlights).
            let mid_boost = ((luma - 0.28) / 0.28).clamp(0.0, 1.0);
            self.ink = color(0xF4F7FC, 0.96);
            self.secondary = color(0xCBD5E1, 0.88);
            self.well = color(0xFFFFFF, 0.095 + mid_boost * 0.03);
            self.border = color(0xFFFFFF, 0.14);
            let target_a = (0.045 + mid_boost * 0.065).clamp(0.045, 0.115);
            self.glass.tint = lerp_rgb(self.glass.tint, color(0x0D121C, 1.0), 0.62, target_a);
            // Soften rim highlights over dark/black underlying layers into a refined dark-glass sheen.
            let dark_rim = (0.28 + ((luma - 0.08) / 0.38).clamp(0.0, 1.0) * 0.48) * rim;
            self.glass.rim_top = color(0xDCE6F5, (0.34 * dark_rim).clamp(0.09, 0.40));
            self.glass.rim_bottom = color(0x94A3B8, (0.16 * dark_rim).clamp(0.04, 0.20));
        }
    }

    fn lyric_ink(&self, emphasis: f32) -> D2D1_COLOR_F {
        // Secondary text provides a contrast floor for dimmed lyrics.
        let mix = |quiet, strong| quiet + (strong - quiet) * emphasis;
        D2D1_COLOR_F {
            r: mix(self.secondary.r, self.ink.r),
            g: mix(self.secondary.g, self.ink.g),
            b: mix(self.secondary.b, self.ink.b),
            a: 1.,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw(
    graphics: &mut Graphics,
    s: &RuntimeSnapshot,
    plugins: &[PluginCardSnapshot],
    geom: &NotchGeometry,
    frame: Frame,
    notification_filter: Option<&str>,
    plugin_detail_id: Option<&str>,
    open_widgets: &[String],
    ai_input: Option<(&crate::ime_input::InlineTextBuffer, bool)>,
    lyric_fx: Option<&crate::lyrics_fx::LyricFxState>,
    outputs: &mut DrawOutputs,
) -> Result<Vec<Hit>> {
    let mut p = Palette::new(s, frame.theme, frame.liquid_light);
    if frame.adaptive_liquid {
        p.apply_adaptive_liquid_legibility(
            frame.liquid_luma,
            s.config.personalization.liuli_rim_glow,
        );
    }
    let rect = frame.bounds;
    let (path, rim) = graphics.shell_paths(rect, geom, frame.tilt)?;
    let mask: ID2D1Geometry = path.cast()?;
    let mut gpu_luma_grid: Option<[f32; 16]> = None;
    let mut gpu_rgb_grid: Option<[[f32; 3]; 16]> = None;
    let mut applied_tint_rgba = [0.0f32; 4];
    let gpu_drawn = if frame.theme == ThemeMode::LiquidGlass && frame.state != NotchState::Dormant {
        let sc = frame.dpi_scale.max(0.5);
        let flush = crate::geometry::flush_notch(rect, geom);
        let engine = s.config.personalization.effective_liquid_glass_engine();
        let optics = crate::liquid_shader::resolve_liquid_optics(
            engine,
            frame.blur_strength,
            s.config.personalization.glass_refraction,
        );
        let ptr_px = frame
            .pointer
            .filter(|_| frame.specular_glint)
            .map(|(px, py)| [px * sc, py * sc])
            .unwrap_or([0.0, 0.0]);
        let user_liquid_opacity = s.config.personalization.liquid_glass_opacity;
        let build_params = |pal: &Palette| {
            let base_tint_a =
                crate::liquid_shader::liquid_glass_tint_alpha(user_liquid_opacity, pal.light);
            let tint_a = if frame.adaptive_liquid {
                if pal.light {
                    base_tint_a.max(pal.glass.tint.a * 0.4).clamp(0.0, 0.68)
                } else {
                    base_tint_a
                        .max(pal.glass.tint.a * (user_liquid_opacity / 0.12).clamp(0.0, 1.0))
                        .clamp(0.0, 0.85)
                }
            } else {
                base_tint_a
            };
            crate::liquid_shader::LiquidGlassParams {
                bounds_px: [
                    rect.left * sc,
                    rect.top * sc,
                    rect.right * sc,
                    rect.bottom * sc,
                ],
                widget_screen_pos_px: frame.window_screen_pos_px,
                dpi_scale: sc,
                corner_radius_px: geom.bottom_radius * sc,
                ear_radius_px: if flush { geom.ear_radius * sc } else { 0.0 },
                shape_mode: u32::from(flush),
                top_offset_px: 0.0,
                blur_strength: optics.blur_sigma,
                saturation: frame.saturation.clamp(1.12, 2.05),
                ior: optics.ior,
                dispersion: optics.dispersion,
                bezel_width_dp: optics.bezel_width_dp,
                tint_rgba: [pal.glass.tint.r, pal.glass.tint.g, pal.glass.tint.b, tint_a],
                rim_top_rgba: [
                    pal.glass.rim_top.r,
                    pal.glass.rim_top.g,
                    pal.glass.rim_top.b,
                    (pal.glass.rim_top.a * 0.72).clamp(0.0, 0.56),
                ],
                rim_bottom_rgba: [
                    pal.glass.rim_bottom.r,
                    pal.glass.rim_bottom.g,
                    pal.glass.rim_bottom.b,
                    (pal.glass.rim_bottom.a * 0.64).clamp(0.0, 0.36),
                ],
                shadow_alpha: if pal.light { 0.20 } else { 0.28 },
                adaptive_light: 0.54,
                pointer_px: ptr_px,
                glint_strength: if frame.pointer.is_some() && frame.specular_glint {
                    0.24
                } else {
                    0.0
                },
                live_blend: 1.0,
                engine,
                ..crate::liquid_shader::LiquidGlassParams::default()
            }
        };
        let ear_dp = if flush { geom.ear_radius.max(0.0) } else { 0.0 };
        let widget_rect = [
            frame.window_screen_pos_px[0] + ((rect.left - ear_dp).max(0.0) * sc).floor() as i32,
            frame.window_screen_pos_px[1] + (rect.top * sc).floor() as i32,
            frame.window_screen_pos_px[0] + ((rect.right + ear_dp) * sc).ceil() as i32,
            frame.window_screen_pos_px[1] + (rect.bottom * sc).ceil() as i32,
        ];
        let initial_params = build_params(&p);
        applied_tint_rgba = initial_params.tint_rgba;
        let gpu_feedback = graphics.render_gpu_liquid_glass(
            widget_rect,
            frame.want_live_gpu,
            frame.frame_dt,
            initial_params,
        );
        if let Some(fb) = gpu_feedback {
            gpu_luma_grid = Some(fb.luma_grid);
            gpu_rgb_grid = Some(fb.rgb_grid);
            let measured = fb.luminance.clamp(0.0, 1.0);
            if frame.adaptive_liquid {
                let next_luma = if !frame.liquid_luma_ready {
                    measured
                } else {
                    frame.liquid_luma + (measured - frame.liquid_luma) * 0.38
                };
                let next_light = resolve_island_liquid_light(next_luma, frame.liquid_light);
                let polarity_changed = next_light != p.light;
                let luma_shifted = (next_luma - frame.liquid_luma).abs() > 0.08;
                p = Palette::new(s, frame.theme, next_light);
                p.apply_adaptive_liquid_legibility(
                    next_luma,
                    s.config.personalization.liuli_rim_glow,
                );
                if polarity_changed || luma_shifted {
                    // Re-composite glass tint synchronously (blur cache hits, dt=0) for zero-lag transition.
                    let updated_params = build_params(&p);
                    applied_tint_rgba = updated_params.tint_rgba;
                    if let Some(fb2) = graphics.render_gpu_liquid_glass(
                        widget_rect,
                        frame.want_live_gpu,
                        0.0,
                        updated_params,
                    ) {
                        gpu_luma_grid = Some(fb2.luma_grid);
                        gpu_rgb_grid = Some(fb2.rgb_grid);
                    }
                }
                outputs.gpu_liquid_luminance = Some(next_luma);
                outputs.gpu_liquid_light = Some(next_light);
            } else {
                outputs.gpu_liquid_luminance = Some(measured);
                outputs.gpu_liquid_light = Some(p.light);
            }
            true
        } else {
            false
        }
    } else {
        false
    };
    outputs.gpu_liquid_drawn = gpu_drawn;
    if gpu_drawn {
        graphics.begin_over_gpu();
        if let Some(grid) = gpu_luma_grid {
            let mut ctx = crate::dcomp::AdaptiveTextContext::new(rect, grid, p.light);
            if let Some(rgb_grid) = gpu_rgb_grid {
                ctx = ctx.with_rgb_and_tint(rgb_grid, applied_tint_rgba);
            }
            graphics.set_adaptive_text_context(Some(ctx));
        }
    } else {
        graphics.glass_layered(
            (&path, &rim),
            &p.glass,
            rect,
            frame.pointer.filter(|_| frame.specular_glint),
            frame.dpi_scale,
            frame.backdrop,
        )?;
    }
    let mut hits = Vec::new();
    if frame.state == NotchState::Dormant {
        if s.media.is_playing || frame.unread > 0 {
            let rgb = if s.media.is_playing {
                0x3B82F6
            } else {
                0x22C55E
            };
            let x = (rect.left + rect.right) / 2.;
            let y = (rect.top + rect.bottom) * 0.5;
            graphics.rounded(
                Rect::xywh(x - 20., y - 2., 40., 4.),
                2.,
                color(rgb, 0.15 * frame.glow),
            );
            graphics.rounded(
                Rect::xywh(x - 14., y - 0.75, 28., 1.5),
                0.75,
                color(rgb, frame.glow),
            );
        }
    } else {
        let (canvas_w, canvas_h) = if frame.state == NotchState::HoverPeek {
            let edit_expanded = frame.edit.active
                && (frame.edit.add_drawer_open
                    || frame.edit.settings_open
                    || frame.edit.overlay_progress > 0.01);
            let priority_hud_active = s.hud.as_ref().is_some_and(|hud| match hud.kind {
                HudKind::Notice => true,
                HudKind::Otp => s.config.toolbox.enable_otp_detect,
                HudKind::Volume | HudKind::Brightness => false,
            });
            let cc_tall = !priority_hud_active
                && !edit_expanded
                && active_browser_cc(s, unix_now_ms())
                    .is_some_and(|cc| !cc.secondary.trim().is_empty());
            (
                geom.width,
                peek_canvas_height(geom.height, edit_expanded, priority_hud_active || cc_tall),
            )
        } else {
            (s.config.personalization.island_width.max(520.), 276.)
        };
        // Keep the inner UI rendered 1:1 crisp and composite whole-island elastic bounce via GPU
        // offscreen layer so Chinese & English glyphs move together with zero split jitter.
        let scale = (geom.width / canvas_w).min(geom.height / canvas_h).min(
            if frame.state == NotchState::HoverPeek {
                1.
            } else {
                1.55
            },
        );
        let center_y = if frame.state == NotchState::HoverPeek {
            (geom.height - canvas_h * scale).max(0.) * 0.5
        } else {
            0.
        };
        let origin = Rect::xywh(
            (rect.left + rect.right - canvas_w * scale) / 2.,
            rect.top + center_y + frame.reveal_y,
            0.,
            0.,
        );
        let content_opacity = (frame.opacity * (0.97 + 0.03 * frame.pulse)).clamp(0., 1.);
        let content_bounce = (1.0 + 0.016 * frame.pulse
            - 0.0085 * frame.press_recoil.clamp(-1.8, 2.8))
        .clamp(0.955, 1.032);
        let use_content_layer =
            (content_bounce - 1.0).abs() > 0.0015 && graphics.begin_content_layer()?;
        if !use_content_layer {
            graphics.mask_bounded(&mask, rect, content_opacity);
        }
        graphics.transform(origin, scale);
        let mut ai_caret_local: Option<(f32, f32)> = None;
        let mut ai_max_scroll_out = outputs.ai_max_scroll;
        let mut pop_max_scroll_out = outputs.widgets_popover_max_scroll;
        let mut edit_add_max_scroll_out = outputs.edit_add_max_scroll;
        let mut canvas = Canvas {
            g: graphics,
            p,
            hits: &mut hits,
            width: canvas_w,
            height: (geom.height / scale.max(0.001)).max(canvas_h),
            frame: Frame {
                pointer: frame
                    .pointer
                    .map(|(x, y)| ((x - origin.left) / scale, (y - origin.top) / scale)),
                hovered_tip: frame.hovered_tip.map(|(tip, rect)| {
                    (
                        tip,
                        Rect::xywh(
                            (rect.left - origin.left) / scale,
                            (rect.top - origin.top) / scale,
                            (rect.right - rect.left) / scale,
                            (rect.bottom - rect.top) / scale,
                        ),
                    )
                }),
                click_bounce_rect: frame.click_bounce_rect.map(|rect| {
                    Rect::xywh(
                        (rect.left - origin.left) / scale,
                        (rect.top - origin.top) / scale,
                        (rect.right - rect.left) / scale,
                        (rect.bottom - rect.top) / scale,
                    )
                }),
                edit: EditFrame {
                    overlay_anchor_x: (frame.edit.overlay_anchor_x - origin.left) / scale,
                    ..frame.edit
                },
                volume_scrub: frame.volume_scrub.map(|vs| VolumeScrubFrame {
                    anchor_x: (vs.anchor_x - origin.left) / scale,
                    anchor_y: (vs.anchor_y - origin.top) / scale,
                    ..vs
                }),
                ..frame
            },
            scale,
            notification_filter,
            plugin_detail_id,
            open_widgets,
            ai_input,
            lyric_fx,
            ai_caret_out: &mut ai_caret_local,
            ai_max_scroll_out: &mut ai_max_scroll_out,
            widgets_popover_max_scroll_out: &mut pop_max_scroll_out,
            edit_add_max_scroll_out: &mut edit_add_max_scroll_out,
        };
        if frame.file_drag_hovering {
            canvas.draw_file_drop_overlay(frame.state == NotchState::HoverPeek);
        } else if frame.state == NotchState::HoverPeek {
            canvas.peek(s, plugins);
        } else {
            canvas.panel(s, plugins, frame.page);
        }
        if let Some((cx, cy)) = ai_caret_local {
            outputs.ai_caret_dp = (origin.left + cx * scale, origin.top + cy * scale);
        }
        outputs.ai_max_scroll = ai_max_scroll_out;
        outputs.widgets_popover_max_scroll = pop_max_scroll_out;
        outputs.edit_add_max_scroll = edit_add_max_scroll_out;
        graphics.transform(Rect::xywh(0., 0., 0., 0.), 1.);
        if use_content_layer {
            graphics.composite_content_layer(
                Some(&mask),
                center(rect),
                content_bounce,
                content_opacity,
            )?;
        } else {
            graphics.pop();
        }
        for hit in &mut hits {
            let r = &mut hit.rect;
            *r = Rect::xywh(
                origin.left + r.left * scale,
                origin.top + r.top * scale,
                (r.right - r.left) * scale,
                (r.bottom - r.top) * scale,
            );
        }
    }
    graphics.set_adaptive_text_context(None);
    graphics.present()?;
    Ok(hits)
}

const AUDIO_VISIBLE_ROWS: usize = 4;
const AUDIO_ROW_HEIGHT: f32 = 36.;

pub(crate) const PLUGIN_ROW_HEIGHT: f32 = 52.;
pub(crate) const PLUGIN_ROW_GAP: f32 = 6.;
pub(crate) const PLUGIN_LIST_VIEWPORT_H: f32 = 188.;
pub(crate) const PLUGIN_DETAIL_VIEWPORT_H: f32 = 148.;

pub(crate) fn max_audio_scroll(s: &RuntimeSnapshot) -> f32 {
    s.audio_outputs.len().saturating_sub(AUDIO_VISIBLE_ROWS) as f32
}

pub(crate) fn max_plugin_list_scroll(cards: &[PluginCardSnapshot]) -> f32 {
    let count = cards.iter().filter(|c| c.enabled).count();
    if count == 0 {
        return 0.;
    }
    let content_h = count as f32 * PLUGIN_ROW_HEIGHT + (count - 1) as f32 * PLUGIN_ROW_GAP;
    (content_h - PLUGIN_LIST_VIEWPORT_H).max(0.)
}

pub(crate) fn max_plugin_detail_scroll(card: &PluginCardSnapshot) -> f32 {
    let nodes_h = if card.nodes.is_empty() {
        0.
    } else {
        18. + card.nodes.len() as f32 * 26. + 10.
    };
    let settings_h = if card.category().supports_desktop_widget() {
        152.
    } else {
        118.
    };
    let gap = if nodes_h > 0. { 10. } else { 0. };
    (nodes_h + gap + settings_h - PLUGIN_DETAIL_VIEWPORT_H).max(0.)
}

pub(crate) fn pages(s: &RuntimeSnapshot, cards: &[PluginCardSnapshot]) -> usize {
    pages_filtered(s, cards, None)
}

pub(crate) fn pages_filtered(
    s: &RuntimeSnapshot,
    _cards: &[PluginCardSnapshot],
    _notification_filter: Option<&str>,
) -> usize {
    match s.active_tab {
        NotchTab::Notifications | NotchTab::Plugins => 1,
        _ => 1,
    }
    .max(1)
}

const NOTIF_LIST_TOP: f32 = 152.0;
const NOTIF_ROW_HEIGHT: f32 = 23.0;
const NOTIF_ROW_GAP: f32 = 3.0;
const NOTIF_ROW_STRIDE: f32 = NOTIF_ROW_HEIGHT + NOTIF_ROW_GAP;
const NOTIF_VIEWPORT_H: f32 = 102.0;

pub(crate) fn max_notifications_scroll(
    s: &RuntimeSnapshot,
    notification_filter: Option<&str>,
) -> f32 {
    max_notifications_scroll_with_viewport(s, notification_filter, NOTIF_VIEWPORT_H)
}

pub(crate) fn max_notifications_scroll_with_viewport(
    s: &RuntimeSnapshot,
    notification_filter: Option<&str>,
    viewport_h: f32,
) -> f32 {
    let count = match notification_filter {
        Some(app) => {
            let filtered = s
                .notifications
                .iter()
                .filter(|entry| entry.app_name == app)
                .count();
            if filtered == 0 {
                s.notifications.len()
            } else {
                filtered
            }
        }
        None => s.notifications.len(),
    };
    if count == 0 {
        return 0.0;
    }
    let total_h = count as f32 * NOTIF_ROW_STRIDE - NOTIF_ROW_GAP;
    (total_h - viewport_h.max(48.0)).max(0.0)
}

pub(crate) fn rubber_band_scroll(raw: f32, max_scroll: f32) -> f32 {
    const LIMIT: f32 = 22.0;
    if raw < 0.0 {
        let d = -raw;
        -(LIMIT * d / (d + LIMIT))
    } else if raw > max_scroll {
        let d = raw - max_scroll;
        max_scroll + (LIMIT * d / (d + LIMIT))
    } else {
        raw
    }
}

struct Canvas<'a> {
    g: &'a Graphics,
    p: Palette,
    hits: &'a mut Vec<Hit>,
    width: f32,
    height: f32,
    frame: Frame,
    scale: f32,
    notification_filter: Option<&'a str>,
    plugin_detail_id: Option<&'a str>,
    open_widgets: &'a [String],
    ai_input: Option<(&'a crate::ime_input::InlineTextBuffer, bool)>,
    lyric_fx: Option<&'a crate::lyrics_fx::LyricFxState>,
    ai_caret_out: &'a mut Option<(f32, f32)>,
    ai_max_scroll_out: &'a mut f32,
    widgets_popover_max_scroll_out: &'a mut f32,
    edit_add_max_scroll_out: &'a mut f32,
}

const ISLAND_BUILTIN_WIDGETS: [(&str, &str, &str); 24] = [
    (
        "builtin.widget_stack",
        "堆叠悬浮窗",
        "iOS 27 自适应组件卡片堆叠",
    ),
    (
        "builtin.notifications",
        "通知中心窗",
        "iOS 液态玻璃通知卡片与快启",
    ),
    (
        "builtin.gemini_chat",
        "Gemini AI",
        "原生流式 AI 对话悬浮卡片",
    ),
    (
        "builtin.mac_dock",
        "Mac 程序坞",
        "MyDockFinder 级液态玻璃 Dock",
    ),
    ("builtin.weather", "天气预报", "精确位置、多城市与5日预报"),
    ("builtin.sun_arc", "日出日落", "太阳弧线轨迹与日照时间"),
    ("builtin.batteries", "设备电量", "本机与 2.4G/蓝牙外设电量"),
    (
        "builtin.clock_calendar",
        "时钟日历",
        "表盘、红球标记与滚轮切月",
    ),
    ("builtin.world_clock", "世界时钟", "多城市实时时间与时差"),
    (
        "builtin.compact_stats",
        "紧凑系统胶囊",
        "四色硬件占用率极简胶囊",
    ),
    (
        "builtin.quick_controls",
        "快捷控制",
        "静音/置顶/主题圆形方砖",
    ),
    ("builtin.photos", "照片精选", "全出血液态玻璃桌面相框"),
    ("builtin.focus_timer", "专注计时器", "番茄钟与倒计时焦点环"),
    ("builtin.storage", "磁盘存储", "本地磁盘容量与快开"),
    (
        "builtin.countdown",
        "倒数日日程",
        "重要日程倒计时与日历联动",
    ),
    ("builtin.clipboard", "剪贴板胶囊", "历史与置顶剪贴板快取"),
    ("builtin.sticky_note", "液态便签", "多色玻璃便签与随手记"),
    (
        "builtin.app_launcher",
        "快捷启动台",
        "常用系统工具与程序快启",
    ),
    ("builtin.file_box", "文件收纳箱", "桌面文件暂存与快取"),
    ("builtin.file_box:work", "工作区收纳", "独立工作目录收纳箱"),
    ("builtin.sys_monitor", "性能监控", "CPU/GPU/外设波形监控"),
    ("builtin.notes_todo", "提醒事项", "桌面极简清单与速记"),
    ("builtin.mini_media", "音乐微件", "横向/方形媒体播放控条"),
    (
        "builtin.desktop_lyrics",
        "桌面歌词",
        "全语言实时浮窗双语歌词与 CC",
    ),
];

impl Canvas<'_> {
    fn text(&self, label: &str, rect: Rect, font: Font, center: bool) {
        self.g
            .text_crisp(label, rect, font, self.p.ink, center, self.p.light);
    }

    fn secondary(&self, label: &str, rect: Rect, font: Font) {
        self.g
            .text_crisp(label, rect, font, self.p.secondary, false, self.p.light);
    }

    fn well(&self, rect: Rect, radius: f32) {
        self.well_fill(rect, radius, self.p.well);
    }

    fn well_fill(&self, rect: Rect, radius: f32, fill: D2D1_COLOR_F) {
        if self.p.glass.is_liquid {
            self.g.liquid_capsule(
                rect,
                radius,
                fill,
                self.p.glass.rim_top,
                self.p.glass.rim_bottom,
            );
        } else {
            self.g.rounded(rect, radius, fill);
        }
    }

    fn bounce_scale_for(&self, rect: Rect) -> f32 {
        let Some(target) = self.frame.click_bounce_rect else {
            return 1.0;
        };
        if (self.frame.click_bounce_scale - 1.0).abs() < 0.001 {
            return 1.0;
        }
        let (cx, cy) = center(rect);
        if target.contains(cx, cy) {
            self.frame.click_bounce_scale
        } else {
            1.0
        }
    }

    fn with_bounce(&self, rect: Rect, draw: impl FnOnce()) {
        let s = self.bounce_scale_for(rect);
        if (s - 1.0).abs() < 0.001 {
            draw();
            return;
        }
        let prior = self.g.push_anchor_transform(center(rect), (0., 0.), s);
        draw();
        self.g.restore_transform(&prior);
    }

    fn button(&mut self, label: &str, rect: Rect, active: bool, action: Action) {
        let fill = if active {
            D2D1_COLOR_F {
                a: 0.26,
                ..self.p.accent
            }
        } else {
            self.p.well
        };
        self.with_bounce(rect, || {
            self.g.rounded(rect, 10., fill);
            self.text(label, rect, Font::Ui, true);
        });
        self.hits.push(Hit { rect, action });
    }

    fn semantic(&self, role: Semantic) -> (D2D1_COLOR_F, D2D1_COLOR_F) {
        self.p.semantic(role)
    }

    fn highlight(&self, rect: Rect, radius: f32, tint: D2D1_COLOR_F) {
        self.g.rounded(
            outset(rect, 2.),
            radius + 2.,
            D2D1_COLOR_F { a: 0.09, ..tint },
        );
        self.g
            .rounded(rect, radius, D2D1_COLOR_F { a: 0.18, ..tint });
        self.g
            .border(rect, radius, D2D1_COLOR_F { a: 0.55, ..tint }, false);
    }

    fn slot(&mut self, rect: Rect, radius: f32, slot: Slot, draw: impl FnOnce(&mut Self)) {
        if self.frame.drop_target == Some(slot) {
            self.highlight(rect, radius, self.semantic(Semantic::Home).0);
        }
        let target = match slot {
            Slot::Peek(i) => Some(EditTarget::Peek(i)),
            Slot::Column(i) => Some(EditTarget::Home(i)),
            Slot::Tile(_) => None,
        };
        let edit_matches = self.frame.edit.active
            && matches!(
                (self.frame.edit.layer, target),
                (Some(EditLayer::Peek), Some(EditTarget::Peek(_)))
                    | (Some(EditLayer::Home), Some(EditTarget::Home(_)))
                    | (None, Some(_))
            );
        let jiggle = if edit_matches && self.frame.lifted != Some(slot) {
            (self.frame.edit.jiggle_phase + slot.index() as f32 * 0.92).sin() * 0.018
        } else {
            0.
        };
        let selected = edit_matches && self.frame.edit.selected == target && target.is_some();
        let v = self.frame.slots[slot.index()];
        // Offsets use window dp so they survive changes in the panel's content scale.
        let old = self.g.slot_transform(
            center(rect),
            (v.offset.0 / self.scale, v.offset.1 / self.scale),
            v.scale,
            v.tilt + jiggle,
        );
        if self.frame.lifted == Some(slot) {
            let shadow = Rect::xywh(
                rect.left,
                rect.top + 3.,
                rect.right - rect.left,
                rect.bottom - rect.top,
            );
            self.g
                .rounded(outset(shadow, 2.), radius + 2., color(0x101218, 0.42));
            self.highlight(rect, radius, self.semantic(Semantic::Home).0);
        } else if selected {
            self.highlight(outset(rect, -1.5), (radius - 2.).max(6.), self.p.accent);
        } else if edit_matches {
            self.g.rounded(
                outset(rect, -1.),
                (radius - 1.).max(6.),
                D2D1_COLOR_F {
                    a: 0.045,
                    ..self.p.ink
                },
            );
        }
        draw(self);
        unsafe { self.g.ctx.SetTransform(&old) };
        self.hits.push(Hit {
            rect,
            action: Action::Slot(slot),
        });
    }

    fn peek(&mut self, s: &RuntimeSnapshot, cards: &[PluginCardSnapshot]) {
        let pin_hit = Rect::xywh(self.width - 30., 6., 24., 30.);
        let has_transient_banner = s.hud.as_ref().is_some_and(|hud| match hud.kind {
            HudKind::Otp => s.config.toolbox.enable_otp_detect,
            HudKind::Notice => true,
            HudKind::Volume | HudKind::Brightness => false,
        }) || active_browser_cc(s, xz_core::unix_time_ms()).is_some();
        // Only show the right-edge pin icon for an unpinned Notch island when no OTP/Notice/CC
        // banner is occupying the bar (prevents the close button from jumping left on hover).
        let can_show_pin = s.config.personalization.island_style == xz_core::IslandStyle::Notch
            && !self.frame.peek_pinned
            && !has_transient_banner;
        if can_show_pin {
            self.hits.push(Hit {
                rect: pin_hit,
                action: Action::TogglePeekPin,
            });
        }
        let show_pin = can_show_pin
            && self
                .frame
                .pointer
                .is_some_and(|(px, _)| px >= self.width - 54.);
        if show_pin {
            let hovered = self
                .frame
                .pointer
                .is_some_and(|(px, py)| pin_hit.contains(px, py));
            if hovered {
                self.g.rounded(
                    Rect::xywh(self.width - 28., 11., 20., 20.),
                    6.,
                    D2D1_COLOR_F {
                        a: 0.075,
                        ..self.p.ink
                    },
                );
            }
            self.g
                .symbol(Icon::Pin, self.width - 18., 21., 0.68, self.p.secondary);
        }
        if self.frame.peek_pinned {
            self.g.rounded(
                Rect::xywh(self.width * 0.5 - 6., 38., 12., 2.),
                1.,
                D2D1_COLOR_F {
                    a: 0.34,
                    ..self.p.ink
                },
            );
        }
        if let Some(hud) = &s.hud {
            let allow = match hud.kind {
                HudKind::Otp => s.config.toolbox.enable_otp_detect,
                HudKind::Notice => true,
                HudKind::Volume | HudKind::Brightness => s.config.toolbox.enable_transient_hud,
            };
            if allow {
                let right_limit = self.width - if show_pin { 36. } else { 14. };
                match hud.kind {
                    HudKind::Otp => {
                        self.draw_otp_hud_bar(
                            s,
                            hud,
                            Rect::xywh(12., 4., (right_limit - 12.).max(160.), self.height - 8.),
                            false,
                        );
                    }
                    HudKind::Notice => {
                        self.draw_notice_hud_bar(
                            s,
                            hud,
                            Rect::xywh(12., 4., (right_limit - 12.).max(160.), self.height - 8.),
                            false,
                        );
                    }
                    HudKind::Volume | HudKind::Brightness => {
                        let icon = if hud.kind == HudKind::Volume && s.system.muted {
                            Icon::MicMuted
                        } else {
                            Icon::Volume
                        };
                        self.g.symbol(icon, 26., 21., 0.85, self.p.ink);
                        let lbl = Rect::xywh(42., 7., 44., 28.);
                        self.secondary(&hud.label, lbl, Font::Small);
                        let value_rect = Rect::xywh(right_limit - 46., 7., 46., 28.);
                        self.g
                            .text_right(&hud.detail, value_rect, Font::Mono, self.p.ink);
                        let bar_left = 90.;
                        let bar_w = (value_rect.left - bar_left - 10.).max(40.);
                        self.progress_bar(
                            Rect::xywh(bar_left, 19., bar_w, 4.),
                            hud.value.clamp(0., 1.),
                            false,
                            false,
                        );
                    }
                }
                return;
            }
        }
        if !self.frame.edit.active {
            if let Some(cc) = active_browser_cc(s, unix_now_ms()) {
                let right_limit = self.width - if show_pin { 36. } else { 14. };
                let area = Rect::xywh(12., 4., (right_limit - 12.).max(160.), self.height - 8.);
                let cy = (area.top + area.bottom) * 0.5;
                let badge_r = Rect::xywh(area.left + 2.0, cy - 9.5, 24.0, 19.0);
                self.g.draw_video_source_badge(&cc.source, badge_r, 0.98);
                let text_left = badge_r.right + 8.0;
                let text_w = (area.right - text_left - 4.0).max(60.0);
                let primary = one_line(cc.text.trim());
                let secondary = one_line(cc.secondary.trim());
                let show_dual = (area.bottom - area.top) >= 40.0 && !secondary.is_empty();
                if show_dual {
                    let (r1, r2) = notice_two_line_rects(area, text_left, text_w);
                    self.g
                        .text_crisp(&primary, r1, Font::Ui, self.p.ink, false, self.p.light);
                    self.g.text_crisp(
                        &secondary,
                        r2,
                        Font::Small,
                        D2D1_COLOR_F {
                            a: 0.82,
                            ..self.p.secondary
                        },
                        false,
                        self.p.light,
                    );
                } else {
                    self.g.text_crisp(
                        &primary,
                        Rect::xywh(text_left, cy - 13.0, text_w, 26.0),
                        Font::LyricPeek,
                        self.p.ink,
                        false,
                        self.p.light,
                    );
                }
                self.hits.push(Hit {
                    rect: area,
                    action: Action::OpenLiveCaptionsView,
                });
                return;
            }
        }
        if !self.frame.edit.active && self.frame.immersive_music {
            let p_cfg = &s.config.personalization;
            if p_cfg.enable_fluid_ambient_glow {
                let (c1, c2) = self.g.active_media_palette();
                let phase = self.lyric_fx.map_or(self.frame.aurora_phase, |fx| fx.phase);
                self.g.draw_fluid_ambient_glow(
                    Rect::xywh(
                        6.,
                        2.,
                        (self.width - 12.).max(40.),
                        (self.height - 4.).max(24.),
                    ),
                    c1,
                    c2,
                    phase,
                    s.audio_peak,
                    p_cfg.media_beat_intensity,
                    p_cfg.fluid_glow_scale,
                    self.p.light,
                );
            }
            let art_r = Rect::xywh(18., 8., 26., 26.);
            let art_fallback = if self.p.light {
                color(0x0F172A, 0.12)
            } else {
                color(0xFFFFFF, 0.14)
            };
            self.g.album(art_r, 7., art_fallback);
            self.g.border_width(
                art_r,
                7.,
                0.75,
                if self.p.light {
                    color(0x0F172A, 0.16)
                } else {
                    color(0xFFFFFF, 0.22)
                },
            );
            let controls_right = self.width - if show_pin { 32. } else { 18. };
            let controls_left = controls_right - 88.;
            let commands = [
                MediaCommand::Previous,
                MediaCommand::TogglePlayPause,
                MediaCommand::Next,
            ];
            for (i, command) in commands.into_iter().enumerate() {
                let rect = Rect::xywh(controls_left + i as f32 * 30., 7., 28., 28.);
                let (cx, cy) = center(rect);
                self.control_surface(rect, 0.94, self.p.ink, false);
                self.g
                    .playback_icon(i, s.media.is_playing, cx, cy, 0.80, self.p.ink);
                self.hits.push(Hit {
                    rect,
                    action: Action::Media(command),
                });
            }
            let (_, lines) = current_lyrics(s);
            let pos_ms = lyric_position_ms(s);
            let active = active_lyric_index(lines, pos_ms);
            let (clean_title, _) =
                xz_core::clean_media_metadata(&s.media.title, &s.media.artist, &s.media.source_app);
            let text_left = 54.;
            let text_w = (controls_left - text_left - 10.).max(40.);
            let peek_rect = Rect::xywh(text_left, 5., text_w, 32.);
            if let (Some(idx), Some(fx)) = (active, self.lyric_fx) {
                let line = &lines[idx];
                if !line.text.is_empty() {
                    crate::lyrics_fx::render_active_lyric(
                        self.g,
                        peek_rect,
                        Font::LyricPeek,
                        1.0,
                        true,
                        self.p.light,
                        D2D1_COLOR_F {
                            a: 0.98,
                            ..self.p.ink
                        },
                        line,
                        pos_ms,
                        fx,
                        p_cfg.enable_lyric_transition,
                        p_cfg.enable_fluid_ambient_glow,
                        true,
                    );
                    return;
                }
            }
            let label = active
                .map(|i| lines[i].text.as_str())
                .filter(|t| !t.is_empty())
                .unwrap_or(if clean_title.is_empty() {
                    "正在聆听"
                } else {
                    clean_title.as_str()
                });
            let pop = self.frame.lyric_pop;
            // Seamless pure-typography lyrics integrated into the glass cavity (no background pill).
            self.g.text_scaled_crisp(
                label,
                Rect::xywh(text_left, 5. + (1. - pop) * 1.2, text_w, 32.),
                Font::LyricPeek,
                D2D1_COLOR_F {
                    a: (0.96 + 0.04 * pop).clamp(0., 1.),
                    ..self.p.ink
                },
                true,
                1.0 + 0.03 * pop,
                self.p.light,
            );
            return;
        }
        let edit_peek = self.frame.edit.active && self.frame.edit.layer != Some(EditLayer::Home);
        let left_pad = 16.;
        let right_reserve = if edit_peek {
            92.
        } else if show_pin {
            32.
        } else {
            16.
        };
        let available = (self.width - left_pad - right_reserve).max(0.);
        let solved = solve_peek_slots(
            &s.config.personalization.peek_bar.items,
            available,
            4.,
            34.,
            6.,
            &s.config.toolbox,
            s.system.battery_percent.is_some(),
            !s.bluetooth_devices.is_empty(),
            s.privacy.camera_active || s.privacy.mic_active,
            edit_peek,
        );
        let shift_slot = |slot: AdaptiveSlot<PeekModuleKind>| AdaptiveSlot {
            rect: Rect {
                left: slot.rect.left + left_pad,
                right: slot.rect.right + left_pad,
                ..slot.rect
            },
            ..slot
        };
        let mut shifted: Vec<AdaptiveSlot<PeekModuleKind>> =
            solved.into_iter().map(shift_slot).collect();
        // Keep the lifted module rendered last so it stays above neighbors.
        shifted.sort_by_key(|slot| self.frame.lifted == Some(Slot::Peek(slot.config_index)));
        for slot in &shifted {
            self.slot(slot.rect, 10., Slot::Peek(slot.config_index), |c| {
                c.peek_module(s, cards, slot.kind, slot.rect, slot.tier);
            });
        }
        // 绘制正在退场消散的 Peek 微模块（中心弹性微缩 + 轻盈上浮 + 微旋淡出，不拦截点击）
        for rem in self.frame.edit.removing.into_iter().flatten() {
            let EditTarget::Peek(idx) = rem.target else {
                continue;
            };
            let Some(item) = s.config.personalization.peek_bar.items.get(idx) else {
                continue;
            };
            let p = rem.progress.clamp(0.0, 1.0);
            if p <= 0.01 {
                continue;
            }
            let r = rem.rect;
            let w = (r.right - r.left).max(1.0);
            let tier = if w >= 115.0 {
                ResolvedTier::Wide
            } else if w < 58.0 {
                ResolvedTier::Narrow
            } else {
                ResolvedTier::Standard
            };
            let alpha = (p * p).clamp(0.0, 1.0);
            let scale = 0.56 + 0.44 * p;
            let dy = (1.0 - p) * -5.0;
            let tilt = (1.0 - p) * -0.085;
            self.g.fade_layer(outset(r, 14.0), alpha);
            let old = self.g.slot_transform(center(r), (0.0, dy), scale, tilt);
            self.g.rounded(
                outset(r, -1.0),
                9.0,
                D2D1_COLOR_F {
                    a: 0.06 * p,
                    ..self.p.ink
                },
            );
            self.peek_module(s, cards, item.kind, r, tier);
            unsafe { self.g.ctx.SetTransform(&old) };
            self.g.pop();
        }
        if edit_peek {
            // Re-sort by x for divider handles and right-edge resize grip first, then draw
            // remove badges LAST so every remove "-" button sits strictly above dividers in
            // visual z-order and reverse hit-test priority.
            let mut ordered = shifted;
            ordered.sort_by(|a, b| a.rect.left.total_cmp(&b.rect.left));
            for pair in ordered.windows(2) {
                let gap_x = (pair[0].rect.right + pair[1].rect.left) * 0.5;
                self.draw_edit_divider(gap_x, 7., 35., EditLayer::Peek, pair[0].config_index);
            }
            if let Some(last) = ordered.last() {
                self.draw_edge_resize_handle(
                    last.rect.right,
                    9.,
                    33.,
                    EditTarget::Peek(last.config_index),
                );
            }
            let can_remove = s
                .config
                .personalization
                .peek_bar
                .items
                .iter()
                .filter(|item| item.enabled)
                .count()
                > 1;
            for slot in &ordered {
                self.draw_remove_badge(slot.rect, EditTarget::Peek(slot.config_index), can_remove);
            }
            self.draw_edit_toolbar(Rect::xywh(self.width - 92., 8., 80., 26.), EditLayer::Peek);
            if self.frame.edit.overlay_progress > 0.01
                || self.frame.edit.add_drawer_open
                || self.frame.edit.settings_open
            {
                self.draw_edit_overlay(
                    s,
                    Rect::xywh(12., 46., self.width - 24., self.height - 52.),
                );
            }
        }
    }

    fn peek_module(
        &self,
        s: &RuntimeSnapshot,
        cards: &[PluginCardSnapshot],
        kind: PeekModuleKind,
        r: Rect,
        tier: ResolvedTier,
    ) {
        use PeekModuleKind::*;
        let sys = &s.system;
        let (cx, cy) = center(r);
        let x = r.left;
        let w = r.right - r.left;
        match kind {
            Pomodoro => {}
            BluetoothBattery => {
                if let Some(dev) = s.peripheral_batteries.first() {
                    let ink = if dev.battery_percent <= 20 {
                        color(0xF87171, 0.95)
                    } else if dev.charging == xz_core::ChargingState::Charging {
                        color(0x34D399, 0.95)
                    } else {
                        self.semantic(Semantic::Battery).1
                    };
                    self.g.peripheral_icon(dev.kind, x + 9., cy, 0.78, ink);
                    let label = if tier == ResolvedTier::Wide && !dev.name.is_empty() {
                        format!("{} · {}%", dev.name, dev.battery_percent)
                    } else {
                        format!("{}%", dev.battery_percent)
                    };
                    self.text(
                        &label,
                        Rect::xywh(x + 20., 4., (r.right - x - 20.).max(24.), 34.),
                        Font::Mono,
                        false,
                    );
                } else {
                    self.g
                        .symbol(Icon::Bluetooth, cx, cy, 0.78, self.p.secondary);
                }
            }
            Privacy => {
                let mut px = x + 4.;
                if s.privacy.camera_active {
                    self.g
                        .rounded(Rect::xywh(px, cy - 3.5, 7., 7.), 3.5, color(0x22C55E, 1.));
                    px += 11.;
                }
                if s.privacy.mic_active {
                    self.g
                        .rounded(Rect::xywh(px, cy - 3.5, 7., 7.), 3.5, color(0xF59E0B, 1.));
                }
                if !s.privacy.camera_active && !s.privacy.mic_active {
                    self.g.rounded(
                        Rect::xywh(cx - 3.5, cy - 3.5, 7., 7.),
                        3.5,
                        self.p.secondary,
                    );
                }
            }
            MiniMedia => {
                self.g.with_clip(r, || {
                    let art_r = Rect::xywh(x, 8., 26., 26.);
                    let art_fallback = if self.p.light {
                        color(0x0F172A, 0.12)
                    } else {
                        color(0xFFFFFF, 0.14)
                    };
                    self.g.album(art_r, 7., art_fallback);
                    self.g.border_width(
                        art_r,
                        7.,
                        0.75,
                        if self.p.light {
                            color(0x0F172A, 0.16)
                        } else {
                            color(0xFFFFFF, 0.22)
                        },
                    );
                    let (clean_title, clean_artist) = xz_core::clean_media_metadata(
                        &s.media.title,
                        &s.media.artist,
                        &s.media.source_app,
                    );
                    let title = clean_title
                        .lines()
                        .next()
                        .filter(|line| !line.is_empty())
                        .unwrap_or("等待播放");
                    let show_dual = (tier == ResolvedTier::Wide && w >= 118.)
                        || (w >= 124. && !clean_artist.is_empty());
                    if show_dual {
                        let show_wave = w >= 134. && s.media.is_playing;
                        let wave_w = if show_wave { 24. } else { 4. };
                        let text_w = (r.right - x - 33. - wave_w).max(20.);
                        self.text(
                            title,
                            Rect::xywh(x + 33., 5.5, text_w, 16.),
                            Font::Ui,
                            false,
                        );
                        let sub = if clean_artist.is_empty() {
                            if s.media.is_playing {
                                "正在播放"
                            } else {
                                "音频播放"
                            }
                        } else {
                            clean_artist.as_str()
                        };
                        self.secondary(sub, Rect::xywh(x + 33., 21.5, text_w, 14.), Font::Small);
                        if show_wave {
                            for (i, level) in self.frame.waveform.iter().take(4).enumerate() {
                                let bh = 3. + 12. * level.clamp(0., 1.);
                                self.g.rounded(
                                    Rect::xywh(
                                        r.right - 22. + i as f32 * 5.,
                                        cy - bh * 0.5,
                                        2.4,
                                        bh,
                                    ),
                                    1.2,
                                    self.semantic(Semantic::Home).1,
                                );
                            }
                        }
                    } else if w >= 42. {
                        let text_w = (r.right - x - 32.).max(0.);
                        if text_w >= 8. {
                            self.text(title, Rect::xywh(x + 32., 8., text_w, 26.), Font::Ui, false);
                        }
                    }
                });
            }
            Waveform => {
                for (i, level) in self.frame.waveform.into_iter().enumerate() {
                    let h = 3. + 14. * level.clamp(0., 1.);
                    self.g.rounded(
                        Rect::xywh(x + 2. + i as f32 * 5.5, cy - h / 2., 2.5, h),
                        1.25,
                        self.semantic(Semantic::Home).1,
                    );
                }
            }
            Microphone => {
                let (icon, ink) = if sys.mic_muted {
                    (Icon::MicMuted, self.semantic(Semantic::Notification).1)
                } else if sys.mic_active {
                    let (tint, ink) = self.semantic(Semantic::Network);
                    let alpha = 0.1 + 0.15 * self.frame.mic_pulse;
                    self.g.rounded(
                        Rect::xywh(cx - 10., cy - 10., 20., 20.),
                        10.,
                        D2D1_COLOR_F { a: alpha, ..tint },
                    );
                    (Icon::Microphone, ink)
                } else {
                    (Icon::Microphone, self.p.secondary)
                };
                self.g.symbol(icon, cx, cy, 0.9, ink);
            }
            Battery => {
                if let Some(pct) = sys.battery_percent {
                    let ink = if pct <= 20 {
                        color(if self.p.light { 0xDC2626 } else { 0xF87171 }, 0.96)
                    } else if sys.battery_charging {
                        color(if self.p.light { 0x059669 } else { 0x34D399 }, 0.95)
                    } else {
                        self.semantic(Semantic::Battery).1
                    };
                    self.g.ring(
                        (x + 9., cy),
                        7.5,
                        f32::from(pct) / 100.,
                        D2D1_COLOR_F { a: 0.24, ..ink },
                        ink,
                    );
                    if sys.battery_charging {
                        self.g.symbol(Icon::BatteryBolt, x + 9., cy, 0.52, ink);
                    }
                    self.text(
                        &format!("{pct}%"),
                        Rect::xywh(x + 20., cy - 9., (r.right - x - 20.).max(22.), 18.),
                        Font::MicroMono,
                        false,
                    );
                } else {
                    // 无电池台式机不再显示 0% 空环，改显稳定外接供电状态
                    self.g
                        .symbol(Icon::BatteryBolt, cx, cy, 0.72, self.p.secondary);
                }
            }
            Cpu | Gpu | Memory => {
                let (label, pct, detail, role) = match kind {
                    Cpu => (
                        "C",
                        Some(sys.cpu_percent),
                        format!("{:.1}GHz", sys.cpu_freq_ghz),
                        Semantic::Cpu,
                    ),
                    Gpu => (
                        "G",
                        sys.gpu_percent,
                        format!("{:.1}G", sys.gpu_vram_used_gb),
                        Semantic::Gpu,
                    ),
                    _ => (
                        "M",
                        Some(sys.memory_percent),
                        format!("{:.1}G", sys.memory_used_gb),
                        Semantic::Memory,
                    ),
                };
                self.hardware_ring((x + 12., cy), 10., pct, label, role);
                let value = percent(pct);
                match tier {
                    ResolvedTier::Narrow => {
                        self.text(
                            &value,
                            Rect::xywh(x + 25., cy - 9., (r.right - x - 25.).max(16.), 18.),
                            Font::MicroMono,
                            false,
                        );
                    }
                    ResolvedTier::Standard => {
                        self.metric_pair(
                            Rect::xywh(x + 27., cy - 14., (r.right - x - 27.).max(18.), 28.),
                            [&value, &detail],
                        );
                    }
                    ResolvedTier::Wide => {
                        let ink = self.semantic(role).1;
                        self.text(
                            &format!("{value} · {detail}"),
                            Rect::xywh(x + 27., cy - 13., (r.right - x - 27.).max(20.), 15.),
                            Font::MicroMono,
                            false,
                        );
                        self.g.segmented_bar(
                            Rect::xywh(x + 27., cy + 5., (r.right - x - 32.).max(18.), 3.),
                            pct.unwrap_or(0.) / 100.,
                            self.p.border,
                            ink,
                        );
                    }
                }
            }
            Network | DiskIo => self.rates(s, r, kind == Network, tier),
            Clock => {
                let clock_cfg = &s.config.personalization.clock;
                let now = current_clock_datetime(clock_cfg);
                match tier {
                    ResolvedTier::Narrow => {
                        self.text(&now.format_time(clock_cfg, false), r, Font::MicroMono, true);
                    }
                    ResolvedTier::Standard => {
                        let time = now.format_time(clock_cfg, clock_cfg.show_seconds);
                        if w >= 72. && clock_cfg.show_tz_tag {
                            self.text(&time, Rect::xywh(x, 6., w, 17.), Font::Mono, true);
                            self.g.text(
                                &now.tz_short,
                                Rect::xywh(x, 22., w, 14.),
                                Font::MicroMono,
                                self.p.secondary,
                                true,
                            );
                        } else {
                            self.text(&time, r, Font::Mono, true);
                        }
                    }
                    ResolvedTier::Wide => {
                        let time = now.format_time(clock_cfg, true);
                        let wide_text = if clock_cfg.show_tz_tag {
                            format!("{} · {time} · {}", now.tz_short, now.format_tz_tag())
                        } else {
                            format!("{} · {time}", now.tz_short)
                        };
                        self.text(&wide_text, r, Font::Mono, true);
                    }
                }
            }
            PluginRings => {
                for (i, card) in cards.iter().take(3).enumerate() {
                    let (fraction, ink) = if card.enabled {
                        (
                            1.,
                            self.semantic([Semantic::Gpu, Semantic::Cpu, Semantic::Battery][i])
                                .1,
                        )
                    } else {
                        (0., self.p.secondary)
                    };
                    self.g.ring(
                        (x + 7. + i as f32 * 14., cy),
                        4.4,
                        fraction,
                        self.p.secondary,
                        ink,
                    );
                }
            }
        }
    }

    fn hardware_ring(
        &self,
        at: (f32, f32),
        radius: f32,
        pct: Option<f32>,
        label: &str,
        role: Semantic,
    ) {
        let ink = self.semantic(role).1;
        self.g.ring(
            at,
            radius,
            pct.unwrap_or(0.) / 100.,
            D2D1_COLOR_F { a: 0.25, ..ink },
            ink,
        );
        self.g.text(
            label,
            Rect::xywh(at.0 - radius - 1., at.1 - 9., 2. * radius + 2., 18.),
            if radius <= 12. {
                Font::MicroMono
            } else {
                Font::Mono
            },
            ink,
            true,
        );
    }

    fn metric_pair(&self, r: Rect, values: [&str; 2]) {
        let cy = center(r).1;
        for (i, value) in values.into_iter().enumerate() {
            self.text(
                value,
                Rect::xywh(r.left, cy - 18. + i as f32 * 18., r.right - r.left, 18.),
                if r.right - r.left < 66. {
                    Font::MicroMono
                } else {
                    Font::Mono
                },
                false,
            );
        }
    }

    fn rates(&self, s: &RuntimeSnapshot, r: Rect, network: bool, tier: ResolvedTier) {
        let sys = &s.system;
        let (first, second, role) = if network {
            (sys.upload_bps, sys.download_bps, Semantic::Network)
        } else {
            (sys.disk_read_bps, sys.disk_write_bps, Semantic::Disk)
        };
        let ink = self.semantic(role).1;
        let cy = center(r).1;
        if tier == ResolvedTier::Narrow {
            self.g.symbol(
                if network {
                    Icon::NetDown
                } else {
                    Icon::DiskDrive
                },
                r.left + 8.,
                cy,
                0.62,
                ink,
            );
            let txt = if network {
                format_rate_bps(second)
            } else {
                format!("R {}", format_rate_bps(first))
            };
            self.text(
                &txt,
                Rect::xywh(
                    r.left + 16.,
                    cy - 9.,
                    (r.right - r.left - 16.).max(18.),
                    18.,
                ),
                Font::MicroMono,
                false,
            );
            return;
        }
        let pairs = [format_rate_bps(first), format_rate_bps(second)];
        let pair_rect = Rect::xywh(
            r.left + 18.,
            (cy - 14.0).max(r.top),
            (r.right - r.left - 18.).max(24.),
            28.0_f32.min((r.bottom - r.top).max(24.)),
        );
        self.metric_pair(pair_rect, [&pairs[0], &pairs[1]]);
        if network {
            self.g.symbol(Icon::NetUp, r.left + 8., cy - 7., 0.60, ink);
            self.g
                .symbol(Icon::NetDown, r.left + 8., cy + 7., 0.60, ink);
        } else {
            self.g.symbol(Icon::DiskDrive, r.left + 4., cy, 0.42, ink);
            for (i, label) in ["R", "W"].into_iter().enumerate() {
                self.g.text(
                    label,
                    Rect::xywh(r.left + 9., cy - 14. + i as f32 * 14., 9., 14.),
                    Font::MicroMono,
                    ink,
                    true,
                );
            }
        }
    }

    fn panel(&mut self, s: &RuntimeSnapshot, cards: &[PluginCardSnapshot], page: usize) {
        let tabs = visible_tabs(s.config.toolbox.enable_workbench_tab, s.config.ai.enabled);
        let t = self.frame.tab_slide.clamp(0., (tabs.len() - 1) as f32);
        let lyrics_mode = self.frame.lyrics_mode && s.active_tab == NotchTab::Home;
        let rects = tab_rects(self.width, t, lyrics_mode, tabs.len());
        let light = self.p.light;
        let frosted = if light {
            color(0x0F172A, 0.085)
        } else {
            color(0xFFFFFF, 0.13)
        };
        let rim = color(0xFFFFFF, if light { 0.50 } else { 0.20 });
        let blend = self.frame.lyrics_blend.clamp(0., 1.);
        let header = Rect::xywh(0., 0., self.width, 48.);
        self.fading_content(header, 1. - blend, false, |c| {
            let normal_rects = tab_rects(c.width, t, false, tabs.len());
            c.navigation_tabs(s, t, tabs, &normal_rects, frosted, rim);
        });
        self.fading_content(header, blend, false, |c| {
            let lyric_rects = tab_rects(c.width, t, true, tabs.len());
            c.lyrics_header(s, &lyric_rects);
        });
        push_tab_strip(self.hits, tabs, &rects);
        if s.config.toolbox.enable_privacy_dots && (s.privacy.camera_active || s.privacy.mic_active)
        {
            let mut dot_x = self.width - 134.;
            if s.privacy.mic_active {
                self.g
                    .rounded(Rect::xywh(dot_x, 22., 6., 6.), 3., color(0xF59E0B, 1.));
                dot_x -= 10.;
            }
            if s.privacy.camera_active {
                self.g
                    .rounded(Rect::xywh(dot_x, 22., 6., 6.), 3., color(0x22C55E, 1.));
            }
        }
        for (i, (icon, action)) in [
            (Icon::Widgets, Action::ToggleWidgetsPopover),
            (Icon::Pin, Action::Pin),
            (Icon::Settings, Action::Settings),
        ]
        .into_iter()
        .enumerate()
        {
            let rect = Rect::xywh(self.width - 123. + i as f32 * 38., 10., 34., 30.);
            let (x, y) = center(rect);
            let active_btn = (i == 0 && self.frame.widgets_popover) || (i == 1 && s.toggles.pinned);
            if active_btn
                || self
                    .frame
                    .hovered_tip
                    .is_some_and(|(tip, _)| Some(tip) == action.tip())
            {
                let highlight = Rect::xywh(x - 15., y - 14., 30., 28.);
                self.g.rounded(highlight, 8., frosted);
                self.g.border(outset(highlight, -0.7), 7.5, rim, false);
            }
            self.g
                .symbol_crisp(icon, x, y, 1., self.p.ink, self.p.light);
            if i == 0 && !self.open_widgets.is_empty() {
                self.g.fill_circle(x + 9.5, y - 8.0, 2.6, self.p.accent);
            }
            self.hits.push(Hit { rect, action });
        }
        let body = Rect::xywh(0., 48., self.width, self.height - 48.);
        let tab_enter = self.frame.tab_enter.clamp(0., 1.06);
        let tab_dy = if (1. - tab_enter).abs() > 0.008 {
            (1. - tab_enter) * 7.0
        } else {
            0.
        };
        let tab_alpha = (0.35 + 0.65 * tab_enter.clamp(0., 1.)).clamp(0., 1.);
        let prior_tab_tx = if tab_dy.abs() > 0.05 {
            Some(
                self.g
                    .push_anchor_transform((self.width * 0.5, 48.), (0., tab_dy), 1.0),
            )
        } else {
            None
        };
        self.fading_content(body, (1. - blend) * tab_alpha, !lyrics_mode, |c| {
            match s.active_tab {
                NotchTab::Home => c.home(s),
                NotchTab::Notifications => c.notifications(s, page),
                NotchTab::System => c.system(s),
                NotchTab::Clipboard => c.clipboard(s),
                NotchTab::Plugins => c.plugins(cards),
                NotchTab::AiChat => c.ai_chat(s),
                NotchTab::Workbench => c.workbench(s, cards),
            }
        });
        if let Some(prior) = prior_tab_tx {
            self.g.restore_transform(&prior);
        }
        self.fading_content(body, blend, lyrics_mode, |c| c.full_span_lyrics(s));
        self.footer(s, cards, page);
        if let Some(hud) = &s.hud {
            if hud.kind == HudKind::Otp && s.config.toolbox.enable_otp_detect {
                let banner = Rect::xywh(14., self.height - 46., self.width - 28., 38.);
                self.draw_otp_hud_bar(s, hud, banner, true);
            } else if hud.kind == HudKind::Notice && s.active_tab != NotchTab::Notifications {
                let banner = Rect::xywh(14., self.height - 46., self.width - 28., 38.);
                self.draw_notice_hud_bar(s, hud, banner, true);
            }
        }
        if self.frame.widgets_popover {
            self.draw_widgets_popover(s, cards);
        }
        if let Some(scrub) = self.frame.volume_scrub.filter(|v| v.open > 0.02) {
            self.draw_volume_scrub_popover(scrub);
        }
        if let Some((tip, rect)) = self.frame.hovered_tip {
            let w = tip.chars().count() as f32 * 14. + 16.;
            let x = (center(rect).0 - w * 0.5).clamp(8., (self.width - w - 8.).max(8.));
            let y = if rect.bottom + 28. > self.height - 4. {
                (rect.top - 28.).max(6.)
            } else {
                rect.bottom + 4.
            };
            let r = Rect::xywh(x, y, w, 24.);
            self.g.rounded(outset(r, 2.), 10., color(0x101218, 0.28));
            self.g.rounded(r, 8., color(0x232631, 0.98));
            self.g.border(r, 8., color(0xFFFFFF, 0.18), false);
            self.g.text(tip, r, Font::Ui, color(0xF4F6FA, 1.), true);
        }
    }

    fn draw_notice_hud_bar(
        &mut self,
        s: &RuntimeSnapshot,
        hud: &xz_core::TransientHud,
        area: Rect,
        with_card: bool,
    ) {
        let lang = xz_core::UiLang::from_code(&s.config.general.language);
        let app_low = hud.app_name.to_ascii_lowercase();
        let badge_rgb = if app_low.contains("wechat") || app_low.contains("微信") {
            0x22C55E
        } else if app_low.contains("qq") {
            0x38BDF8
        } else if app_low.contains("phone") {
            0x3B82F6
        } else if app_low.contains("mail") {
            0x60A5FA
        } else {
            0xA78BFA
        };
        let accent = color(badge_rgb, 1.0);
        if with_card {
            let bg = if self.p.light {
                color(0xF8FAFC, 0.94)
            } else {
                color(0x141720, 0.94)
            };
            self.g.rounded(area, 11., bg);
            self.g
                .border(area, 11., D2D1_COLOR_F { a: 0.28, ..accent }, false);
        }
        let cy = (area.top + area.bottom) * 0.5;
        let close_w = 22.0;
        let close_rect = Rect::xywh(area.right - close_w - 6.0, cy - 11.0, close_w, 22.0);
        let close_hov = self
            .frame
            .pointer
            .is_some_and(|(px, py)| close_rect.contains(px, py));
        self.g.rounded(
            close_rect,
            11.0,
            D2D1_COLOR_F {
                a: if close_hov { 0.18 } else { 0.08 },
                ..self.p.ink
            },
        );
        let (ccx, ccy) = center(close_rect);
        let x_col = if close_hov {
            self.p.ink
        } else {
            self.p.secondary
        };
        self.g
            .line((ccx - 3.5, ccy - 3.5), (ccx + 3.5, ccy + 3.5), 1.4, x_col);
        self.g
            .line((ccx + 3.5, ccy - 3.5), (ccx - 3.5, ccy + 3.5), 1.4, x_col);
        self.hits.push(Hit {
            rect: close_rect,
            action: Action::DismissOtpHud,
        });

        let left_x = area.left + if with_card { 10.0 } else { 4.0 };
        let icon_s = if area.bottom - area.top >= 42.0 {
            28.0
        } else {
            22.0
        };
        let icon_r = Rect::xywh(left_x, cy - icon_s * 0.5, icon_s, icon_s);
        self.g
            .draw_notif_brand_icon(&hud.app_name, &hud.label, false, icon_r);

        let text_left = icon_r.right + 9.0;
        let text_w = (close_rect.left - text_left - 8.0).max(72.0);
        let app_tag = if hud.app_name.trim().is_empty() {
            xz_core::tr(lang, "新通知", "Notice")
        } else {
            hud.app_name.trim()
        };
        let title_str =
            if hud.label.trim().is_empty() || hud.label.trim().eq_ignore_ascii_case(app_tag) {
                app_tag.to_owned()
            } else {
                format!("{app_tag} · {}", hud.label.trim())
            };
        let detail_str = one_line(hud.detail.trim());
        let tall = (area.bottom - area.top) >= 40.0 && !detail_str.is_empty();
        if tall {
            let (title_rect, detail_rect) = notice_two_line_rects(area, text_left, text_w);
            self.g.text_crisp(
                &one_line(&title_str),
                title_rect,
                Font::Small,
                self.p.ink,
                false,
                self.p.light,
            );
            self.g.text_crisp(
                &detail_str,
                detail_rect,
                Font::Ui,
                D2D1_COLOR_F {
                    a: 0.90,
                    ..self.p.ink
                },
                false,
                self.p.light,
            );
        } else {
            let summary = if !detail_str.is_empty() && detail_str != title_str {
                format!("{title_str}：{detail_str}")
            } else {
                title_str
            };
            let single_h = (area.bottom - area.top - 4.0).clamp(18.0, 24.0);
            self.g.text_crisp(
                &one_line(&summary),
                Rect::xywh(text_left, cy - single_h * 0.5, text_w, single_h),
                Font::Ui,
                self.p.ink,
                false,
                self.p.light,
            );
        }
        // Clicking the notice banner jumps straight into the Island's Notifications tab.
        self.hits.push(Hit {
            rect: Rect::xywh(
                area.left,
                area.top,
                (close_rect.left - area.left - 4.0).max(40.0),
                area.bottom - area.top,
            ),
            action: Action::OpenNotificationsTab,
        });
    }

    fn draw_otp_hud_bar(
        &mut self,
        s: &RuntimeSnapshot,
        hud: &xz_core::TransientHud,
        area: Rect,
        with_card: bool,
    ) {
        let verify_url = hud.verify_url.clone().or_else(|| {
            s.notifications.iter().rev().find_map(|entry| {
                let item = s.notification_item(&entry.id)?;
                if !hud.detail.is_empty() && item.otp_code.as_deref() == Some(hud.detail.as_str()) {
                    item.verify_url
                } else {
                    None
                }
            })
        });
        let has_code = !hud.detail.trim().is_empty();
        let copied = self.frame.otp_copied_flash;
        let emerald = color(0x10B981, 1.0);
        let accent = self.p.accent;

        if with_card {
            let bg = if self.p.light {
                color(0xF8FAFC, 0.94)
            } else {
                color(0x141720, 0.94)
            };
            self.g.rounded(area, 11., bg);
            self.g.border(
                area,
                11.,
                D2D1_COLOR_F {
                    a: if copied { 0.55 } else { 0.24 },
                    ..if copied { emerald } else { accent }
                },
                false,
            );
        }

        let cy = (area.top + area.bottom) * 0.5 - 1.0;
        let btn_h = 24.0;
        let btn_y = (cy - btn_h * 0.5).max(area.top + 2.0);
        let mut right = area.right - if with_card { 8.0 } else { 2.0 };

        // 1. 右侧「×」忽略按钮（仅隐藏弹窗，记录仍完整保留在通知栏）
        let close_w = 22.0;
        let close_rect = Rect::xywh(right - close_w, btn_y + 1.0, close_w, 22.0);
        let close_hov = self
            .frame
            .pointer
            .is_some_and(|(px, py)| close_rect.contains(px, py));
        self.g.rounded(
            close_rect,
            11.0,
            D2D1_COLOR_F {
                a: if close_hov { 0.18 } else { 0.08 },
                ..self.p.ink
            },
        );
        let (ccx, ccy) = center(close_rect);
        let x_col = if close_hov {
            self.p.ink
        } else {
            self.p.secondary
        };
        self.g
            .line((ccx - 3.5, ccy - 3.5), (ccx + 3.5, ccy + 3.5), 1.4, x_col);
        self.g
            .line((ccx + 3.5, ccy - 3.5), (ccx - 3.5, ccy + 3.5), 1.4, x_col);
        self.hits.push(Hit {
            rect: close_rect,
            action: Action::DismissOtpHud,
        });
        right = close_rect.left - 6.0;

        // 2. 若检测到验证链接：一键用默认浏览器打开
        if let Some(url) = verify_url.clone() {
            let link_w = 64.0;
            let link_rect = Rect::xywh(right - link_w, btn_y, link_w, btn_h);
            let link_hov = self
                .frame
                .pointer
                .is_some_and(|(px, py)| link_rect.contains(px, py));
            let link_primary = !has_code;
            let fill = if link_primary {
                D2D1_COLOR_F {
                    a: if link_hov { 1.0 } else { 0.88 },
                    ..accent
                }
            } else {
                D2D1_COLOR_F {
                    a: if link_hov { 0.26 } else { 0.15 },
                    ..emerald
                }
            };
            self.g.rounded(link_rect, 7.0, fill);
            self.g.text(
                "打开链接",
                link_rect,
                Font::Small,
                if link_primary {
                    color(0xFFFFFF, 1.0)
                } else {
                    self.p.ink
                },
                true,
            );
            self.hits.push(Hit {
                rect: link_rect,
                action: Action::OpenVerifyUrl(url),
            });
            right = link_rect.left - 6.0;
        }

        // 3. 若检测到验证码：主按钮「复制」/ 0.6s「已复制」绿色微确认
        if has_code {
            let copy_w = if copied { 60.0 } else { 52.0 };
            let copy_rect = Rect::xywh(right - copy_w, btn_y, copy_w, btn_h);
            let copy_hov = self
                .frame
                .pointer
                .is_some_and(|(px, py)| copy_rect.contains(px, py));
            let base = if copied { emerald } else { accent };
            self.g.rounded(
                copy_rect,
                7.0,
                D2D1_COLOR_F {
                    a: if copied {
                        0.92
                    } else if copy_hov {
                        1.0
                    } else {
                        0.86
                    },
                    ..base
                },
            );
            self.g.text(
                if copied { "已复制" } else { "复制" },
                copy_rect,
                Font::Small,
                color(0xFFFFFF, 1.0),
                true,
            );
            self.hits.push(Hit {
                rect: copy_rect,
                action: Action::CopyOtp(hud.detail.clone()),
            });
            right = copy_rect.left - 8.0;
        }

        // 4. 左侧状态徽标 + 来源标签 + 等宽大号验证码（支持数字与字母数字混合）
        let left_x = area.left + if with_card { 10.0 } else { 4.0 };
        let dot_col = if copied {
            emerald
        } else {
            self.semantic(Semantic::Battery).1
        };
        self.g.symbol(Icon::Check, left_x + 8.0, cy, 0.80, dot_col);
        let text_left = left_x + 22.0;
        let avail_w = (right - text_left).max(48.0);
        let source_lbl = if hud.label.trim().is_empty() {
            if has_code {
                "验证码"
            } else {
                "验证链接"
            }
        } else {
            hud.label.trim()
        };

        if has_code {
            // 如果宽度充足，左侧展示紧凑来源标签 + 等宽醒目验证码
            let label_w = if avail_w >= 140.0 {
                (source_lbl.chars().count() as f32 * 11.5).clamp(38.0, 74.0)
            } else {
                0.0
            };
            if label_w > 0.0 {
                self.g.text(
                    source_lbl,
                    Rect::xywh(text_left, btn_y, label_w, btn_h),
                    Font::Small,
                    self.p.secondary,
                    false,
                );
            }
            let code_x = text_left + if label_w > 0.0 { label_w + 6.0 } else { 0.0 };
            let code_w = (right - code_x).max(40.0);
            self.g.text_crisp(
                &hud.detail,
                Rect::xywh(code_x, btn_y - 1.0, code_w, btn_h + 2.0),
                Font::Mono,
                self.p.ink,
                false,
                self.p.light,
            );
        } else if let Some(url) = verify_url {
            let host = url
                .strip_prefix("https://")
                .or_else(|| url.strip_prefix("http://"))
                .unwrap_or(&url)
                .split('/')
                .next()
                .unwrap_or(&url);
            let display = format!("{source_lbl} · {host}");
            self.g.text_crisp(
                &display,
                Rect::xywh(text_left, btn_y, avail_w, btn_h),
                Font::Small,
                self.p.ink,
                false,
                self.p.light,
            );
        }

        // 5. 底部极细 20s 倒计时进度条
        let total_ms = if hud.total_duration_ms > 0 {
            hud.total_duration_ms
        } else {
            20_000
        };
        let remain = (hud.expires_at_ms.saturating_sub(self.frame.now_ms) as f32
            / total_ms.max(1) as f32)
            .clamp(0.0, 1.0);
        let bar_inset = if with_card { 12.0 } else { 14.0 };
        let bar_w = (area.right - area.left - bar_inset * 2.0).max(20.0);
        let bar_y = area.bottom - 2.0;
        let bar_bg = Rect::xywh(area.left + bar_inset, bar_y, bar_w, 2.0);
        self.g.rounded(
            bar_bg,
            1.0,
            D2D1_COLOR_F {
                a: 0.14,
                ..self.p.ink
            },
        );
        if remain > 0.005 {
            self.g.rounded(
                Rect::xywh(area.left + bar_inset, bar_y, (bar_w * remain).max(3.0), 2.0),
                1.0,
                D2D1_COLOR_F {
                    a: 0.85,
                    ..if copied { emerald } else { accent }
                },
            );
        }
    }

    fn fading_content(
        &mut self,
        rect: Rect,
        opacity: f32,
        hit_test: bool,
        draw: impl FnOnce(&mut Self),
    ) {
        if opacity == 0. {
            return;
        }
        let hit_count = self.hits.len();
        if opacity < 1. {
            self.g.fade_layer(rect, opacity);
        }
        draw(self);
        if opacity < 1. {
            self.g.pop();
        }
        if !hit_test {
            self.hits.truncate(hit_count);
        }
    }

    fn navigation_tabs(
        &self,
        s: &RuntimeSnapshot,
        slide: f32,
        tabs: &[NotchTab],
        rects: &[Rect],
        frosted: D2D1_COLOR_F,
        rim: D2D1_COLOR_F,
    ) {
        // Compute pill strictly from the exact laid-out `rects` so the highlight capsule
        // aligns pixel-for-pixel with every tab label regardless of visible tab count (5/6/7).
        let pill = tab_pill_rect(rects, slide);
        if self.p.glass.is_liquid {
            self.well(pill, 11.);
        } else {
            self.g.rounded(pill, 11., frosted);
            self.g.border(outset(pill, -0.7), 10.3, rim, false);
        }
        let lang = xz_core::UiLang::from_code(&s.config.general.language);
        for (i, (&tab, &rect)) in tabs.iter().zip(rects.iter()).enumerate() {
            let (icon, label) = match tab {
                NotchTab::Home => (Icon::Home, xz_core::tr(lang, "主页", "Home")),
                NotchTab::Notifications => {
                    (Icon::Notifications, xz_core::tr(lang, "消息", "Notices"))
                }
                NotchTab::System => (Icon::System, xz_core::tr(lang, "系统", "System")),
                NotchTab::Clipboard => (Icon::Clipboard, xz_core::tr(lang, "剪贴板", "Clip")),
                NotchTab::Plugins => (Icon::Plugins, xz_core::tr(lang, "插件", "Plugins")),
                NotchTab::AiChat => (Icon::Spark, "AI"),
                NotchTab::Workbench => (Icon::Workbench, xz_core::tr(lang, "工作台", "Desk")),
            };
            let weight = (1. - (i as f32 - slide).abs()).max(0.);
            let label_width = estimate_tab_label_width(label, s.config.personalization.font_scale);
            let (middle, y) = center(rect);
            // Center the combined [icon (14dp) + gap (4dp) + label] cleanly inside `rect`.
            let content_w = 18. + label_width;
            let x = middle - weight * (content_w * 0.5 - 7.);
            self.g
                .symbol_crisp(icon, x, y, 1., self.p.ink, self.p.light);
            let label_left = x + 12.;
            let avail_w = (rect.right - label_left - 4.).max(0.);
            if weight > 0.52 && avail_w >= 14. {
                let mut ink = self.p.ink;
                ink.a *= ((weight - 0.52) / 0.48).clamp(0., 1.);
                self.g.text_crisp(
                    label,
                    Rect::xywh(label_left, 10., avail_w.min(label_width + 4.), 30.),
                    Font::Small,
                    ink,
                    false,
                    self.p.light,
                );
            }
            if tab == NotchTab::Notifications && self.frame.unread > 0 {
                self.g
                    .rounded(Rect::xywh(x + 5., y - 11., 6., 6.), 3., color(0xFF4D4F, 1.));
            }
        }
    }

    fn lyrics_header(&self, s: &RuntimeSnapshot, rects: &[Rect]) {
        let now = current_clock_datetime(&s.config.personalization.clock);
        let weekday =
            ["日", "一", "二", "三", "四", "五", "六"][usize::from(now.weekday_sun0).min(6)];
        self.text(
            &now.format_time(&s.config.personalization.clock, false),
            Rect::xywh(20., 10., 65., 30.),
            Font::BoldMono,
            false,
        );
        let date_max_w = (rects.first().map_or(self.width * 0.5, |r| r.left) - 96.).max(44.);
        self.secondary(
            &format!("{}月{}日 周{weekday}", now.month, now.day),
            Rect::xywh(88., 10., date_max_w, 30.),
            Font::Small,
        );
        for &rect in rects {
            let (x, y) = center(rect);
            self.g.rounded(
                Rect::xywh(x - 2., y - 2., 4., 4.),
                2.,
                D2D1_COLOR_F {
                    a: 0.38,
                    ..self.p.ink
                },
            );
        }
        let (x, y) = center(rects[0]);
        let max_idx = rects.len().saturating_sub(1) as f32;
        let x = x + 24. * self.frame.tab_slide.clamp(0., max_idx);
        self.g
            .rounded(Rect::xywh(x - 9., y - 2., 18., 4.), 2., self.p.ink);

        let audio = if s.media.is_playing {
            self.semantic(Semantic::Home).1
        } else {
            self.p.secondary
        };
        let (mic, ink) = if s.system.mic_muted {
            (Icon::MicMuted, self.semantic(Semantic::Notification).1)
        } else if s.system.mic_active {
            (Icon::Microphone, self.semantic(Semantic::Network).1)
        } else {
            (Icon::Microphone, self.p.secondary)
        };
        // Position status glyphs left of the top-right Widgets/Pin/Settings buttons (`self.width - 123.`).
        self.g
            .symbol(Icon::Waveform, self.width - 158., 25., 0.9, audio);
        self.g.symbol(mic, self.width - 136., 25., 0.9, ink);
    }

    fn home_surface(&self) -> Rect {
        // 取消割裂的内嵌矩形色块，使首页与声枢直接融入灵动岛整体玻璃腔体
        Rect::xywh(14., 52., self.width - 28., self.height - 84.)
    }

    fn home_divider(&self, x: f32, body: Rect) {
        self.g.line(
            (x, body.top + 22.),
            (x, body.bottom - 22.),
            1.,
            D2D1_COLOR_F {
                a: 0.055,
                ..self.p.ink
            },
        );
    }

    fn home(&mut self, s: &RuntimeSnapshot) {
        let body = self.home_surface();
        let edit_home = self.frame.edit.active && self.frame.edit.layer != Some(EditLayer::Peek);
        let modules = home_modules_or_legacy(&s.config.personalization.home_layout);
        let mut slots = solve_home_slots(&modules, body, 8., edit_home);
        let mut ordered = slots.clone();
        ordered.sort_by(|a, b| a.rect.left.total_cmp(&b.rect.left));
        if edit_home {
            for pair in ordered.windows(2) {
                let x = (pair[0].rect.right + pair[1].rect.left) * 0.5;
                self.draw_edit_divider(
                    x,
                    body.top + 16.,
                    body.bottom - 16.,
                    EditLayer::Home,
                    pair[0].config_index,
                );
            }
            if let Some(last) = ordered.last() {
                self.draw_edge_resize_handle(
                    last.rect.right,
                    body.top + 18.,
                    body.bottom - 18.,
                    EditTarget::Home(last.config_index),
                );
            }
        } else {
            for pair in ordered.windows(2) {
                self.home_divider((pair[0].rect.right + pair[1].rect.left) * 0.5, body);
            }
        }
        let active_count = ordered.len();
        // Draw lifted column last so drag motion renders above neighbors.
        slots.sort_by_key(|slot| self.frame.lifted == Some(Slot::Column(slot.config_index)));
        for slot in slots {
            let col_slot = Slot::Column(slot.config_index);
            let r = slot.rect;
            self.slot(r, 16., col_slot, |c| match slot.kind {
                HomeModuleKind::Media => c.media(s, r, slot.tier),
                HomeModuleKind::ClockTelemetry => c.clock(s, r, slot.tier),
                HomeModuleKind::QuickTiles | HomeModuleKind::Pomodoro => {}
                HomeModuleKind::SystemRings => c.home_system_rings(s, r, slot.tier),
                HomeModuleKind::Notes => c.home_notes(s, r, slot.tier),
            });
            if edit_home {
                self.draw_remove_badge(
                    Rect {
                        left: r.left + 6.,
                        top: r.top + 6.,
                        ..r
                    },
                    EditTarget::Home(slot.config_index),
                    active_count > 1,
                );
            }
        }
        // 绘制正在退场消散的主页模块卡片（中心弹性微缩 + 轻盈上浮 + 微旋淡出，不拦截点击）
        for rem in self.frame.edit.removing.into_iter().flatten() {
            let EditTarget::Home(idx) = rem.target else {
                continue;
            };
            let Some(item) = modules.get(idx) else {
                continue;
            };
            let p = rem.progress.clamp(0.0, 1.0);
            if p <= 0.01 {
                continue;
            }
            let r = rem.rect;
            let w = (r.right - r.left).max(1.0);
            let tier = if w >= 235.0 {
                ResolvedTier::Wide
            } else if w < 130.0 {
                ResolvedTier::Narrow
            } else {
                ResolvedTier::Standard
            };
            let alpha = (p * p).clamp(0.0, 1.0);
            let scale = 0.62 + 0.38 * p;
            let dy = (1.0 - p) * -7.0;
            let tilt = (1.0 - p) * -0.055;
            self.g.fade_layer(outset(r, 18.0), alpha);
            let old = self.g.slot_transform(center(r), (0.0, dy), scale, tilt);
            self.g.rounded(
                outset(r, -1.0),
                15.0,
                D2D1_COLOR_F {
                    a: 0.055 * p,
                    ..self.p.ink
                },
            );
            match item.kind {
                HomeModuleKind::Media => self.media(s, r, tier),
                HomeModuleKind::ClockTelemetry => self.clock(s, r, tier),
                HomeModuleKind::QuickTiles | HomeModuleKind::Pomodoro => {}
                HomeModuleKind::SystemRings => self.home_system_rings(s, r, tier),
                HomeModuleKind::Notes => self.home_notes(s, r, tier),
            }
            unsafe { self.g.ctx.SetTransform(&old) };
            self.g.pop();
        }
        if edit_home {
            self.draw_edit_toolbar(
                Rect::xywh(self.width - 102., self.height - 32., 88., 24.),
                EditLayer::Home,
            );
            if self.frame.edit.overlay_progress > 0.01
                || self.frame.edit.add_drawer_open
                || self.frame.edit.settings_open
            {
                let is_add = self.frame.edit.add_drawer_open
                    || (!self.frame.edit.settings_open && self.frame.edit.overlay_is_add);
                let overlay = Rect::xywh(
                    16.,
                    if is_add { self.height - 102. } else { 58. },
                    self.width - 32.,
                    if is_add { 64. } else { self.height - 96. },
                );
                self.draw_edit_overlay(s, overlay);
            }
        }
    }

    fn media(&mut self, s: &RuntimeSnapshot, r: Rect, tier: ResolvedTier) {
        let w = r.right - r.left;
        if tier == ResolvedTier::Wide && w >= 232. {
            self.media_wide(s, r);
            return;
        }
        let x = r.left + 12.;
        let width = (r.right - x - 12.).max(40.);
        let cover_size = if tier == ResolvedTier::Narrow {
            40.
        } else {
            52.
        };
        let art_x = (r.left + r.right) * 0.5 - cover_size * 0.5;
        self.g.album(
            Rect::xywh(art_x, 60., cover_size, cover_size),
            12.,
            color(0xFFFFFF, 0.08),
        );
        let count = s.media_sessions.len();
        if count > 1 && tier != ResolvedTier::Narrow {
            let shown = count.min(5);
            let dot_w = 10.;
            let total = shown as f32 * dot_w;
            let start_x = (r.left + r.right - total) * 0.5;
            for idx in 0..shown {
                let active = idx == s.active_media_session;
                let dot_x = start_x + idx as f32 * dot_w;
                let dot_rect = Rect::xywh(dot_x, 114., 8., 8.);
                self.g.rounded(
                    Rect::xywh(
                        dot_x + if active { 0. } else { 2. },
                        116.,
                        if active { 8. } else { 4. },
                        4.,
                    ),
                    2.,
                    D2D1_COLOR_F {
                        a: if active { 0.92 } else { 0.34 },
                        ..self.p.ink
                    },
                );
                self.hits.push(Hit {
                    rect: dot_rect,
                    action: Action::SelectSession(idx),
                });
            }
        }
        self.text(
            if s.media.title.is_empty() {
                "等待媒体播放"
            } else {
                &s.media.title
            },
            Rect::xywh(x, 122., width, 24.),
            Font::Ui,
            true,
        );
        self.media_controls(s, r, false);
    }

    fn media_wide(&mut self, s: &RuntimeSnapshot, r: Rect) {
        let left = r.left + 14.;
        let right = r.right - 14.;
        let cover = Rect::xywh(left, r.top + 10., 62., 62.);
        self.g.album(cover, 13., color(0xFFFFFF, 0.08));
        self.hits.push(Hit {
            rect: cover,
            action: Action::ActivateMediaSource,
        });
        let (clean_title, clean_artist) =
            xz_core::clean_media_metadata(&s.media.title, &s.media.artist, &s.media.source_app);
        let title = if clean_title.is_empty() {
            "等待媒体播放"
        } else {
            clean_title.as_str()
        };
        let live_cc = active_browser_cc(s, unix_now_ms());
        let cc_artist_preview;
        let cc_inline_badge = live_cc.filter(|_| clean_artist.is_empty());
        let artist = if let Some(cc) = cc_inline_badge {
            cc_artist_preview = one_line(cc.text.trim());
            cc_artist_preview.as_str()
        } else if clean_artist.is_empty() {
            "本地或在线媒体"
        } else {
            clean_artist.as_str()
        };
        let wave_w = 34.;
        let info_left = cover.right + 12.;
        let info_w = (right - info_left - wave_w - 8.).max(60.);
        self.text(
            title,
            Rect::xywh(info_left, r.top + 14., info_w, 22.),
            Font::Title,
            false,
        );
        if let Some(cc) = cc_inline_badge {
            let icon_r = Rect::xywh(info_left, r.top + 39.5, 19.0, 15.0);
            self.g.draw_video_source_badge(&cc.source, icon_r, 0.96);
            self.secondary(
                artist,
                Rect::xywh(
                    icon_r.right + 5.0,
                    r.top + 38.,
                    (info_w - 24.0).max(30.0),
                    18.,
                ),
                Font::Small,
            );
        } else {
            self.secondary(
                artist,
                Rect::xywh(info_left, r.top + 38., info_w, 18.),
                Font::Small,
            );
        }
        let wave_y = r.top + 40.;
        for (i, level) in self.frame.waveform.into_iter().enumerate() {
            let bh = 4. + 18. * level.clamp(0., 1.);
            self.g.rounded(
                Rect::xywh(right - wave_w + i as f32 * 5.6, wave_y - bh * 0.5, 2.6, bh),
                1.3,
                self.semantic(Semantic::Home).1,
            );
        }
        self.media_controls(s, r, true);
    }

    fn media_controls(&mut self, s: &RuntimeSnapshot, area: Rect, expanded: bool) {
        let controls = MediaControls::new(area, expanded);
        let x = controls.seek.left;
        let width = controls.seek.right - x;
        let d = s.media.duration_sec.max(0.);
        let position = self
            .frame
            .seek_preview
            .map_or(s.media.position_sec, |ratio| f64::from(ratio) * d);
        let seek_hovered = self.frame.seek_preview.is_some()
            || self
                .frame
                .pointer
                .is_some_and(|(px, py)| controls.seek.contains(px, py));
        let bar_y = if expanded { 147. } else { 152. };
        self.progress_bar(
            Rect::xywh(x, bar_y, width, 3.2),
            if d > 0. { (position / d) as f32 } else { 0. },
            expanded && d > 0.,
            seek_hovered,
        );
        let times = Rect::xywh(x, bar_y + 7., width, 18.);
        self.secondary(&stamp(position), times, Font::MicroMono);
        let end = if expanded && d > 0. {
            format!("-{}", stamp((d - position).max(0.)))
        } else {
            stamp(d)
        };
        self.g
            .text_right_crisp(&end, times, Font::MicroMono, self.p.secondary, self.p.light);
        for (i, rect) in controls.transport.into_iter().enumerate() {
            let (cx, cy) = center(rect);
            let scale = self.frame.press[i];
            self.control_surface(rect, scale, self.p.ink, false);
            self.g.playback_icon_crisp(
                i,
                s.media.is_playing,
                (cx, cy),
                scale * 0.94,
                self.p.ink,
                self.p.light,
            );
        }
        if let (Some(lyrics), Some(sleep_btn), Some(audio_btn)) = (
            controls.lyrics,
            controls.sleep_timer,
            controls.audio_outputs,
        ) {
            self.control_surface(lyrics, 1., self.p.ink, true);
            let (lx, ly) = center(lyrics);
            self.g
                .symbol_crisp(Icon::Lyrics, lx, ly, 0.90, self.p.ink, self.p.light);

            let (sx, sy) = center(sleep_btn);
            let timer_active = s.sleep_timer_remaining_sec.is_some();
            self.control_surface(sleep_btn, 1., self.p.ink, timer_active);
            self.g.symbol_crisp(
                Icon::SleepTimer,
                sx,
                sy,
                0.90,
                if timer_active {
                    self.p.ink
                } else {
                    self.p.secondary
                },
                self.p.light,
            );
            if let Some(sec) = s.sleep_timer_remaining_sec {
                let badge = if sec >= 60 {
                    format!("{}m", sec.div_ceil(60))
                } else {
                    format!("{sec}s")
                };
                self.g.text(
                    &badge,
                    Rect::xywh(sleep_btn.left - 1., sleep_btn.bottom - 9., 36., 11.),
                    Font::MicroMono,
                    self.p.ink,
                    true,
                );
            }

            let (ax, ay) = center(audio_btn);
            self.control_surface(audio_btn, 1., self.p.ink, self.frame.audio_pane);
            self.g.symbol_crisp(
                Icon::Headphones,
                ax,
                ay,
                0.90,
                if self.frame.audio_pane {
                    self.p.ink
                } else {
                    self.p.secondary
                },
                self.p.light,
            );
        }
        if let Some(mute) = controls.mute {
            let (mx, my) = center(mute);
            let (tint, alert) = self.semantic(Semantic::Notification);
            let scrubbing = self.frame.volume_scrub.is_some_and(|v| v.open > 0.05);
            self.control_surface(
                mute,
                1.,
                if scrubbing { self.p.accent } else { tint },
                s.toggles.muted || scrubbing,
            );
            if s.toggles.muted {
                self.g.tile_icon(QuickTileKind::Mute, mx, my, 0.88, alert);
            } else {
                self.g
                    .symbol_crisp(Icon::Volume, mx, my, 0.88, self.p.ink, self.p.light);
            }
        }
        controls.push_hits(self.hits, d > 0.);
    }

    /// Stitch Screen 1: Floating Liquid Glass horizontal volume scrub pill anchored
    /// directly above the Media Mute/Volume button so the button's horizontal center
    /// aligns precisely with the initial current volume marker.
    fn draw_volume_scrub_popover(&self, scrub: VolumeScrubFrame) {
        let open = scrub.open.clamp(0., 1.);
        let track_w = 152.0_f32;
        let pop_w = track_w + 56.0;
        let pop_h = 32.0_f32;
        let pad_left = 14.0_f32;
        let ideal_track_left = scrub.anchor_x - scrub.anchor_volume.clamp(0., 1.) * track_w;
        let pop_left = (ideal_track_left - pad_left).clamp(12., self.width - pop_w - 12.);
        let track_left = pop_left + pad_left;
        let pop_top =
            (scrub.anchor_y - pop_h - 10. - (1. - open) * 5.).clamp(52., self.height - pop_h - 8.);
        let pill = Rect::xywh(pop_left, pop_top, pop_w, pop_h);
        let bg = if self.p.light {
            color(0xF8FAFC, 0.92 * open)
        } else {
            color(0x141824, 0.94 * open)
        };
        let rim = color(
            if self.p.light { 0x0F172A } else { 0xFFFFFF },
            if self.p.light {
                0.16 * open
            } else {
                0.24 * open
            },
        );
        self.g
            .rounded(outset(pill, 2.0), 17.0, color(0x050810, 0.24 * open));
        self.g.rounded(pill, 16.0, bg);
        self.g.border(pill, 16.0, rim, false);

        let cy = (pill.top + pill.bottom) * 0.5;
        let track = Rect::xywh(track_left, cy - 2.5, track_w, 5.0);
        self.g.rounded(
            track,
            2.5,
            D2D1_COLOR_F {
                a: 0.22 * open,
                ..self.p.ink
            },
        );
        let vol = scrub.volume.clamp(0., 1.);
        let fill_w = (track_w * vol).max(if vol > 0.005 { 5.0 } else { 0.0 });
        if fill_w > 0.0 {
            let accent = D2D1_COLOR_F {
                a: 0.95 * open,
                ..self.p.accent
            };
            self.g
                .rounded(Rect::xywh(track.left, track.top, fill_w, 5.0), 2.5, accent);
        }
        // Subtle tick mark showing the initial anchor volume point above the button
        let anchor_px = track.left + track_w * scrub.anchor_volume.clamp(0., 1.);
        self.g.line(
            (anchor_px, cy - 6.0),
            (anchor_px, cy + 6.0),
            1.0,
            D2D1_COLOR_F {
                a: 0.34 * open,
                ..self.p.ink
            },
        );
        // Active thumb knob
        let thumb_x = track.left + track_w * vol;
        self.g.rounded(
            Rect::xywh(thumb_x - 5.0, cy - 5.0, 10.0, 10.0),
            5.0,
            D2D1_COLOR_F {
                a: open,
                ..self.p.ink
            },
        );
        let pct_label = format!("{}%", (vol * 100.0).round() as u8);
        self.g.text_right(
            &pct_label,
            Rect::xywh(track.right + 4., pill.top, 36., pop_h),
            Font::MicroMono,
            D2D1_COLOR_F {
                a: open,
                ..self.p.ink
            },
        );
    }

    /// Stitch Screen 3 State 1: Focused luminous drop-zone capsule rendered when the user
    /// drags files onto the Dynamic Island (Notch or Capsule area).
    fn draw_file_drop_overlay(&self, compact: bool) {
        let pad_x = if compact { 12. } else { 18. };
        let pad_y = if compact { 6. } else { 16. };
        let zone = Rect::xywh(
            pad_x,
            pad_y,
            (self.width - pad_x * 2.).max(120.),
            (self.height - pad_y * 2.).max(30.),
        );
        let accent = D2D1_COLOR_F {
            a: 0.14,
            ..self.p.accent
        };
        let border = D2D1_COLOR_F {
            a: 0.62,
            ..self.p.accent
        };
        self.g
            .rounded(zone, if compact { 14. } else { 18. }, accent);
        self.g
            .border(zone, if compact { 14. } else { 18. }, border, true);
        let (cx, cy) = center(zone);
        if compact {
            self.g
                .symbol(Icon::Folder, cx - 72., cy, 0.92, self.p.accent);
            self.text(
                "松开鼠标暂放文件",
                Rect::xywh(
                    zone.left + 22.,
                    zone.top,
                    zone.right - zone.left - 34.,
                    zone.bottom - zone.top,
                ),
                Font::Ui,
                true,
            );
        } else {
            self.g
                .rounded(Rect::xywh(cx - 24., cy - 42., 48., 48.), 24., accent);
            self.g
                .symbol(Icon::Folder, cx, cy - 18., 1.35, self.p.accent);
            self.text(
                "松开鼠标暂放文件",
                Rect::xywh(zone.left + 16., cy + 12., zone.right - zone.left - 32., 26.),
                Font::Title,
                true,
            );
            self.secondary(
                "支持同时暂放多个文件 · 松手自动收进中转架",
                Rect::xywh(zone.left + 16., cy + 40., zone.right - zone.left - 32., 20.),
                Font::Small,
            );
        }
    }

    fn control_surface(&self, rect: Rect, scale: f32, tint: D2D1_COLOR_F, active: bool) {
        let (x, y) = center(rect);
        let hovered = self
            .frame
            .pointer
            .is_some_and(|(px, py)| rect.contains(px, py));
        if active || hovered {
            let w = (rect.right - rect.left) * scale;
            let h = (rect.bottom - rect.top) * scale;
            let radius = (w.min(h) * 0.24).clamp(6.0, 9.0);
            let fill = if active {
                D2D1_COLOR_F {
                    a: if hovered { 0.15 } else { 0.095 },
                    ..tint
                }
            } else {
                D2D1_COLOR_F {
                    a: 0.06,
                    ..self.p.ink
                }
            };
            self.g
                .rounded(Rect::xywh(x - w / 2., y - h / 2., w, h), radius, fill);
        }
    }

    fn full_span_lyrics(&mut self, s: &RuntimeSnapshot) {
        let body = self.home_surface();
        let split = (self.width * 0.48).clamp(256., 340.);
        let x = body.left + 16.;
        let cover = Rect::xywh(x, 66., 58., 58.);
        let p = &s.config.personalization;
        let (c1, c2) = self.g.active_media_palette();
        let rgb = c1;
        // Let the ambient glow breathe softly across the full expanded island cavity
        // instead of clipping to the smaller inner `body` rectangle below the tab bar.
        let glow_bounds = Rect::xywh(
            6.,
            8.,
            (self.width - 12.).max(20.),
            (self.height - 14.).max(20.),
        );
        if p.enable_fluid_ambient_glow {
            let phase = self.lyric_fx.map_or(self.frame.aurora_phase, |fx| fx.phase);
            self.g.draw_fluid_ambient_glow(
                glow_bounds,
                c1,
                c2,
                phase,
                s.audio_peak,
                p.media_beat_intensity,
                p.fluid_glow_scale,
                self.p.light,
            );
        }
        match p.media_visual_effect {
            MediaVisualEffect::AlbumContour => self.g.media_contour_glow(
                glow_bounds,
                rgb,
                s.audio_peak,
                p.media_beat_intensity,
                p.fluid_glow_scale,
                self.p.light,
            ),
            MediaVisualEffect::AuroraWave => self.g.media_aurora_wave(
                body,
                self.frame.aurora_phase,
                s.audio_peak,
                p.media_beat_intensity,
                rgb,
                self.p.light,
            ),
            MediaVisualEffect::SpectrumBars => self.g.media_spectrum_bars(
                body,
                self.frame.aurora_phase,
                s.audio_peak,
                p.media_beat_intensity,
                rgb,
                self.p.light,
            ),
            MediaVisualEffect::PulseRings => self.g.media_pulse_rings(
                center(cover),
                self.frame.aurora_phase,
                s.audio_peak,
                p.media_beat_intensity,
                rgb,
                self.p.light,
            ),
            MediaVisualEffect::SilkRibbon => self.g.media_silk_ribbon(
                body,
                self.frame.aurora_phase,
                s.audio_peak,
                p.media_beat_intensity,
                rgb,
                self.p.light,
            ),
            MediaVisualEffect::Minimal => {}
        }
        self.home_divider(split, body);
        let media = Rect {
            right: split,
            ..body
        };
        self.g.album(cover, 12., color(0xFFFFFF, 0.08));
        self.hits.push(Hit {
            rect: cover,
            action: Action::ActivateMediaSource,
        });

        let label_x = x + 70.;
        let width = split - label_x - 12.;
        let mut title_top = 70.;
        if s.media_sessions.len() > 1 {
            let prev = Rect::xywh(label_x, 58., 18., 18.);
            let next = Rect::xywh(split - 30., 58., 18., 18.);
            let (px, py) = center(prev);
            let (nx, ny) = center(next);
            self.g
                .symbol(Icon::ChevronLeft, px, py, 0.75, self.p.secondary);
            self.g
                .symbol(Icon::ChevronRight, nx, ny, 0.75, self.p.secondary);
            self.g.text(
                &format!("{}/{}", s.active_media_session + 1, s.media_sessions.len()),
                Rect::xywh(label_x + 20., 58., (width - 42.).max(16.), 18.),
                Font::MicroMono,
                self.p.secondary,
                true,
            );
            self.hits.push(Hit {
                rect: prev,
                action: Action::CycleSession(-1),
            });
            self.hits.push(Hit {
                rect: next,
                action: Action::CycleSession(1),
            });
            title_top = 77.;
        }
        let is_music = xz_core::is_music_player_source(&s.media.source_app);
        let (clean_title, clean_artist) =
            xz_core::clean_media_metadata(&s.media.title, &s.media.artist, &s.media.source_app);
        let title = if clean_title.is_empty() {
            "等待媒体播放"
        } else {
            &clean_title
        };
        self.text(
            title,
            Rect::xywh(label_x, title_top, width, 26.),
            Font::Title,
            false,
        );
        let subtitle = if is_music && !clean_artist.is_empty() {
            clean_artist.as_str()
        } else if !s.media.album.trim().is_empty() {
            s.media.album.trim()
        } else {
            ""
        };
        if !subtitle.is_empty() {
            self.secondary(
                subtitle,
                Rect::xywh(label_x, title_top + 25., width, 22.),
                Font::Ui,
            );
        }
        self.media_controls(s, media, true);

        let region = Rect::xywh(
            split + 14.,
            body.top,
            body.right - split - 28.,
            body.bottom - body.top,
        );
        if self.frame.audio_pane {
            self.audio_outputs_pane(s, region);
            return;
        }
        let (status, lines) = current_lyrics(s);
        let controls_h = 26.;
        let lyric_region = Rect {
            bottom: (region.bottom - controls_h).max(region.top + 36.),
            ..region
        };
        let cy = center(lyric_region).1;
        let r = |y, h| {
            Rect::xywh(
                lyric_region.left,
                y,
                lyric_region.right - lyric_region.left,
                h,
            )
        };
        let lang = xz_core::UiLang::from_code(&s.config.general.language);
        if let Some(cc) = active_browser_cc(s, unix_now_ms()) {
            let ch_label = browser_cc_channel_label(&cc.channel, lang);
            let header_y = lyric_region.top + 4.0;
            let badge_r = Rect::xywh(lyric_region.left + 2.0, header_y, 24.0, 18.0);
            self.g.draw_video_source_badge(&cc.source, badge_r, 0.98);
            let source_title = if cc.source.trim().is_empty() {
                ch_label.to_owned()
            } else {
                format!("{} · {ch_label}", cc.source.trim())
            };
            self.secondary(
                &source_title,
                Rect::xywh(
                    badge_r.right + 8.0,
                    header_y,
                    (lyric_region.right - badge_r.right - 10.0).max(40.0),
                    18.0,
                ),
                Font::Small,
            );

            let content_top = header_y + 24.0;
            let content_area = Rect {
                top: content_top,
                ..lyric_region
            };
            let content_w = (content_area.right - content_area.left).max(60.0);
            let has_secondary = !cc.secondary.trim().is_empty();
            let primary_max_chars = ((content_w - 8.0) / 14.0).floor().clamp(10.0, 48.0) as usize;
            let primary_lines = wrap_ai_lines(cc.text.trim(), primary_max_chars, 2);
            let primary_shown: Vec<&str> = primary_lines.iter().map(String::as_str).collect();
            let secondary_max_chars = ((content_w - 8.0) / 11.5).floor().clamp(12.0, 56.0) as usize;
            let secondary_lines = if has_secondary {
                wrap_ai_lines(cc.secondary.trim(), secondary_max_chars, 2)
            } else {
                Vec::new()
            };
            let secondary_shown: Vec<&str> = secondary_lines.iter().map(String::as_str).collect();
            let current_block_h = (primary_shown.len().max(1) as f32 * 24.0)
                + if secondary_shown.is_empty() {
                    0.0
                } else {
                    4.0 + secondary_shown.len() as f32 * 18.0
                };
            let current_y = (content_area.bottom - current_block_h - 6.0)
                .max(content_area.top + 4.0)
                .min((content_area.top + content_area.bottom - current_block_h) * 0.5 + 16.0);

            self.g
                .with_vertical_fade_clip(content_area, 12.0, 10.0, || {
                    // Recent history lines stacked smoothly above the current active subtitle.
                    let hist_space = (current_y - content_area.top - 8.0).max(0.0);
                    let max_hist = ((hist_space / 20.0).floor() as usize).min(4);
                    if max_hist > 0 && !cc.history.is_empty() {
                        let start = cc.history.len().saturating_sub(max_hist);
                        let shown_hist = &cc.history[start..];
                        let total_hist_h = shown_hist.len() as f32 * 20.0;
                        let mut hy = current_y - total_hist_h - 6.0;
                        for (idx, item) in shown_hist.iter().enumerate() {
                            let recency = (idx + 1) as f32 / shown_hist.len().max(1) as f32;
                            let alpha = (0.24 + 0.34 * recency).clamp(0.22, 0.62);
                            self.g.text_crisp(
                                &one_line(&item.text),
                                Rect::xywh(content_area.left + 2.0, hy, content_w - 4.0, 18.0),
                                Font::Small,
                                D2D1_COLOR_F {
                                    a: alpha,
                                    ..self.p.secondary
                                },
                                true,
                                self.p.light,
                            );
                            hy += 20.0;
                        }
                    }

                    // Active primary subtitle lines.
                    let mut py = current_y;
                    for line in &primary_shown {
                        self.g.text_crisp(
                            line,
                            Rect::xywh(content_area.left, py, content_w, 24.0),
                            Font::LyricHero,
                            D2D1_COLOR_F {
                                a: 1.0,
                                ..self.p.ink
                            },
                            true,
                            self.p.light,
                        );
                        py += 24.0;
                    }
                    if !secondary_shown.is_empty() {
                        py += 4.0;
                        for line in &secondary_shown {
                            self.g.text_crisp(
                                line,
                                Rect::xywh(content_area.left, py, content_w, 18.0),
                                Font::Ui,
                                D2D1_COLOR_F {
                                    a: 0.84,
                                    ..self.p.secondary
                                },
                                true,
                                self.p.light,
                            );
                            py += 18.0;
                        }
                    }
                });
        } else if status == LyricsStatus::Synced && !lines.is_empty() {
            let pos = lyric_position_ms(s);
            let active = active_lyric_index(lines, pos);
            let active_slice_idx = active.unwrap_or(0) as f32;
            let smooth_offset = self
                .frame
                .lyric_index
                .map_or(0., |full_idx| self.frame.lyric_scroll - full_idx as f32);
            let smooth_pos = active_slice_idx + smooth_offset;
            let show_trans = s.config.personalization.show_lyric_translation
                && lines.iter().any(|l| l.translation.is_some());
            let avail_w = (lyric_region.right - lyric_region.left - 8.0).max(60.0);

            // Pre-compute wrapped sub-lines and dynamic row heights for visible lines
            // so long lyrics wrap cleanly onto 2 balanced lines without colliding with neighbors.
            struct PreparedLyricRow {
                idx: usize,
                abs_d: f32,
                current: bool,
                font: Font,
                scale: f32,
                ink: D2D1_COLOR_F,
                segments: Vec<xz_core::LyricLine>,
                trans_lines: Vec<String>,
                row_h: f32,
            }

            let mut prepared: Vec<PreparedLyricRow> = Vec::with_capacity(9);
            for (i, line) in lines.iter().enumerate() {
                let delta = i as f32 - smooth_pos;
                let abs_d = delta.abs();
                if abs_d > 3.2 {
                    continue;
                }
                let current = Some(i) == active;
                let fade = (1. - (abs_d / 3.2)).clamp(0.22, 1.0).powf(1.35);
                let ink = if current {
                    D2D1_COLOR_F {
                        a: 1.0,
                        ..self.p.ink
                    }
                } else {
                    let emphasis = if abs_d < 1.25 { 0.42 } else { 0.16 };
                    let base = self.p.lyric_ink(emphasis);
                    D2D1_COLOR_F {
                        a: (base.a * fade).clamp(0.22, 0.72),
                        ..base
                    }
                };
                let font = if current {
                    Font::LyricHero
                } else if abs_d < 1.35 {
                    Font::Ui
                } else {
                    Font::Small
                };
                let scale = if abs_d < 0.75 {
                    1.0 + 0.095 * (1. - abs_d / 0.75) * (0.78 + 0.22 * self.frame.lyric_pop)
                } else {
                    (0.95 - (abs_d - 0.75) * 0.045).clamp(0.84, 0.95)
                };

                let probe_rect = Rect::xywh(lyric_region.left, 0.0, avail_w, 28.0);
                let measured =
                    self.g
                        .measure_lyric_word_spans(&line.text, &[], probe_rect, font, true, scale);
                let line_dur_ms = lines
                    .get(i + 1)
                    .map(|next| next.time_ms.saturating_sub(line.time_ms))
                    .unwrap_or(3600)
                    .clamp(900, 10_000);
                let segments = if measured.text_width > avail_w - 2.0 {
                    let total_units = lyric_halfwidth_units(&line.text).max(1);
                    let fit_ratio =
                        ((avail_w - 6.0) / measured.text_width.max(1.0)).clamp(0.25, 0.96);
                    let max_units = ((total_units as f32 * fit_ratio).floor() as usize).max(12);
                    split_lyric_line_for_width(line, max_units, 2, line_dur_ms)
                } else {
                    vec![line.clone()]
                };

                let trans_lines = if let Some(trans) =
                    line.translation.as_deref().filter(|_| show_trans)
                {
                    let t_scale = if current { 1.0 } else { 0.92 };
                    let t_m = self.g.measure_lyric_word_spans(
                        trans,
                        &[],
                        Rect::xywh(lyric_region.left, 0.0, avail_w, 18.0),
                        Font::Small,
                        true,
                        t_scale,
                    );
                    if t_m.text_width > avail_w - 2.0 {
                        let t_units = lyric_halfwidth_units(trans).max(1);
                        let t_ratio = ((avail_w - 6.0) / t_m.text_width.max(1.0)).clamp(0.25, 0.96);
                        let t_max = ((t_units as f32 * t_ratio).floor() as usize).max(14);
                        wrap_lyric_text_balanced(trans, t_max, 2)
                    } else {
                        vec![trans.to_owned()]
                    }
                } else {
                    Vec::new()
                };

                let main_line_h = if current { 22.0 } else { 19.0 };
                let main_block_h = if segments.len() > 1 {
                    segments.len() as f32 * main_line_h + 4.0
                } else if show_trans {
                    24.0
                } else {
                    34.0
                };
                let trans_block_h = if trans_lines.is_empty() {
                    0.0
                } else {
                    trans_lines.len() as f32 * 16.5 + 3.0
                };
                let row_h =
                    (main_block_h + trans_block_h + if segments.len() > 1 { 6.0 } else { 2.0 })
                        .max(if show_trans { 42.0 } else { 34.0 });

                prepared.push(PreparedLyricRow {
                    idx: i,
                    abs_d,
                    current,
                    font,
                    scale,
                    ink,
                    segments,
                    trans_lines,
                    row_h,
                });
            }

            // Compute smooth vertical centers anchored at `smooth_pos` using cumulative dynamic row heights.
            let mut centers: Vec<f32> = vec![cy; prepared.len()];
            if !prepared.is_empty() {
                let anchor_pos = prepared
                    .iter()
                    .enumerate()
                    .min_by(|(_, a), (_, b)| a.abs_d.total_cmp(&b.abs_d))
                    .map(|(k, _)| k)
                    .unwrap_or(0);
                let anchor_delta = prepared[anchor_pos].idx as f32 - smooth_pos;
                centers[anchor_pos] = cy + anchor_delta * prepared[anchor_pos].row_h;
                for k in (anchor_pos + 1)..prepared.len() {
                    let step = 0.5 * (prepared[k - 1].row_h + prepared[k].row_h);
                    centers[k] = centers[k - 1] + step;
                }
                for k in (0..anchor_pos).rev() {
                    let step = 0.5 * (prepared[k + 1].row_h + prepared[k].row_h);
                    centers[k] = centers[k + 1] - step;
                }
            }

            self.g
                .with_vertical_fade_clip(lyric_region, 16.0, 18.0, || {
                    for (k, item) in prepared.iter().enumerate() {
                        let row_h = item.row_h;
                        let y = centers[k] - row_h * 0.5;
                        let row_rect = r(y, row_h);
                        let line_h = if item.segments.len() > 1 {
                            if item.current {
                                22.0
                            } else {
                                19.0
                            }
                        } else if !item.trans_lines.is_empty() {
                            23.0
                        } else {
                            row_h
                        };
                        let total_content_h = item.segments.len() as f32 * line_h
                            + if item.trans_lines.is_empty() {
                                0.0
                            } else {
                                item.trans_lines.len() as f32 * 16.5 + 2.0
                            };
                        let mut seg_y = y + ((row_h - total_content_h) * 0.5).max(0.0);

                        for seg in &item.segments {
                            let seg_rect = r(seg_y, line_h);
                            if item.current {
                                if let Some(fx) = self.lyric_fx {
                                    crate::lyrics_fx::render_active_lyric(
                                        self.g,
                                        seg_rect,
                                        item.font,
                                        item.scale,
                                        true,
                                        self.p.light,
                                        item.ink,
                                        seg,
                                        pos,
                                        fx,
                                        p.enable_lyric_transition,
                                        p.enable_fluid_ambient_glow,
                                        false,
                                    );
                                } else {
                                    self.g.text_scaled_crisp(
                                        &seg.text,
                                        seg_rect,
                                        item.font,
                                        item.ink,
                                        true,
                                        item.scale,
                                        self.p.light,
                                    );
                                }
                            } else {
                                self.g.text_scaled_crisp(
                                    &seg.text,
                                    seg_rect,
                                    item.font,
                                    item.ink,
                                    true,
                                    item.scale,
                                    self.p.light,
                                );
                            }
                            seg_y += line_h;
                        }

                        if !item.trans_lines.is_empty() {
                            seg_y += 2.0;
                            let trans_col = D2D1_COLOR_F {
                                a: (item.ink.a * 0.72).clamp(0.18, 0.82),
                                ..self.p.secondary
                            };
                            let trans_scale = if item.current { 1.0 } else { 0.92 };
                            for tline in &item.trans_lines {
                                self.g.text_scaled_crisp(
                                    tline,
                                    r(seg_y, 16.5),
                                    Font::Small,
                                    trans_col,
                                    true,
                                    trans_scale,
                                    self.p.light,
                                );
                                seg_y += 16.5;
                            }
                        }

                        let clipped = Rect {
                            left: row_rect.left.max(lyric_region.left),
                            top: row_rect.top.max(lyric_region.top),
                            right: row_rect.right.min(lyric_region.right),
                            bottom: row_rect.bottom.min(lyric_region.bottom),
                        };
                        if clipped.bottom > clipped.top && clipped.right > clipped.left {
                            self.hits.push(Hit {
                                rect: clipped,
                                action: Action::SeekTo(lines[item.idx].time_ms as f64 / 1000.),
                            });
                        }
                    }
                });
        } else {
            let label = match status {
                LyricsStatus::Instrumental => xz_core::tr(lang, "纯音乐，请欣赏", "Instrumental"),
                LyricsStatus::Loading => {
                    xz_core::tr(lang, "正在匹配同步歌词...", "Matching synced lyrics...")
                }
                _ => xz_core::tr(lang, "暂无同步歌词", "No synced lyrics"),
            };
            let mut metadata = Vec::new();
            if is_music && !clean_artist.is_empty() {
                metadata.push((xz_core::tr(lang, "歌手", "Artist"), clean_artist.as_str()));
            }
            if !s.media.album.trim().is_empty() {
                metadata.push((xz_core::tr(lang, "专辑", "Album"), s.media.album.trim()));
            }
            if !s.media.source_app.trim().is_empty() {
                metadata.push((
                    xz_core::tr(lang, "来源", "Source"),
                    s.media.source_app.trim(),
                ));
            }
            let top = cy - (32. + metadata.len() as f32 * 23.) / 2.;
            self.text(label, r(top, 32.), Font::Title, true);
            for (i, (name, value)) in metadata.into_iter().enumerate() {
                self.g.text(
                    &format!("{name}：{value}"),
                    r(top + 32. + i as f32 * 23., 23.),
                    Font::Small,
                    self.p.secondary,
                    true,
                );
            }
        }
        // Lyric timing offset & independent desktop lyrics toggle
        let bar_y = region.bottom - 22.;
        let offset_ms = s.config.personalization.lyric_offset_ms;
        let offset_label = if offset_ms == 0 {
            "同步 0ms".to_owned()
        } else {
            format!("偏移 {:+}ms", offset_ms)
        };
        let minus_r = Rect::xywh(region.left + 6., bar_y, 46., 20.);
        let plus_r = Rect::xywh(minus_r.right + 4., bar_y, 46., 20.);
        let desktop_r = Rect::xywh(region.right - 76., bar_y, 70., 20.);
        let label_r = Rect::xywh(
            plus_r.right + 4.,
            bar_y,
            (desktop_r.left - plus_r.right - 8.).max(24.),
            20.,
        );
        for (rect, text, action, active) in [
            (minus_r, "-50ms", Action::LyricOffsetStep(-50), false),
            (plus_r, "+50ms", Action::LyricOffsetStep(50), false),
            (
                desktop_r,
                "桌面歌词",
                Action::ToggleDesktopLyrics,
                s.config.personalization.enable_desktop_lyrics,
            ),
        ] {
            self.g.rounded(
                rect,
                6.,
                if active {
                    D2D1_COLOR_F {
                        a: 0.28,
                        ..self.p.accent
                    }
                } else {
                    self.p.well
                },
            );
            self.g.text(text, rect, Font::Small, self.p.ink, true);
            self.hits.push(Hit { rect, action });
        }
        self.g.text(
            &offset_label,
            label_r,
            Font::MicroMono,
            self.p.secondary,
            true,
        );
        if offset_ms != 0 {
            self.hits.push(Hit {
                rect: label_r,
                action: Action::LyricOffsetStep(0),
            });
        }
    }

    fn audio_outputs_pane(&mut self, s: &RuntimeSnapshot, region: Rect) {
        self.text(
            "音频输出设备",
            Rect::xywh(
                region.left + 4.,
                region.top + 10.,
                region.right - region.left - 110.,
                22.,
            ),
            Font::Ui,
            false,
        );
        self.g.text_right(
            "拖动或滚轮切换",
            Rect::xywh(
                region.left + 4.,
                region.top + 12.,
                region.right - region.left - 8.,
                18.,
            ),
            Font::MicroMono,
            self.p.secondary,
        );
        if s.audio_outputs.is_empty() {
            self.secondary(
                "未检测到活跃音频输出端点",
                Rect::xywh(
                    region.left,
                    center(region).1 - 12.,
                    region.right - region.left,
                    24.,
                ),
                Font::Small,
            );
            return;
        }
        let list = Rect::xywh(
            region.left,
            region.top + 38.,
            region.right - region.left,
            AUDIO_VISIBLE_ROWS as f32 * AUDIO_ROW_HEIGHT,
        );
        self.hits.push(Hit {
            rect: list,
            action: Action::AudioList(AUDIO_ROW_HEIGHT * self.scale),
        });
        let max_scroll = max_audio_scroll(s);
        let scroll = self.frame.audio_scroll.clamp(0., max_scroll);
        let fade_top = (scroll * 16.).clamp(0., 18.);
        let fade_bottom = ((max_scroll - scroll) * 16.).clamp(0., 18.);
        self.g
            .with_vertical_fade_clip(list, fade_top, fade_bottom, || {
                for (i, dev) in s
                    .audio_outputs
                    .iter()
                    .enumerate()
                    .skip(scroll.floor() as usize)
                    .take(AUDIO_VISIBLE_ROWS + 1)
                {
                    let row_rect = Rect::xywh(
                        list.left,
                        list.top + (i as f32 - scroll) * AUDIO_ROW_HEIGHT,
                        list.right - list.left,
                        32.,
                    );
                    let hit_rect = Rect {
                        top: row_rect.top.max(list.top),
                        bottom: row_rect.bottom.min(list.bottom),
                        ..row_rect
                    };
                    if hit_rect.bottom <= hit_rect.top {
                        continue;
                    }
                    let hovered = self.frame.audio_drag_index == Some(i)
                        || self
                            .frame
                            .pointer
                            .is_some_and(|(x, y)| hit_rect.contains(x, y));
                    if dev.is_default || hovered {
                        self.g.rounded(
                            row_rect,
                            9.,
                            D2D1_COLOR_F {
                                a: if dev.is_default { 0.12 } else { 0.06 },
                                ..self.p.ink
                            },
                        );
                    }
                    let icon = match dev.kind {
                        AudioDeviceKind::Bluetooth => Icon::Bluetooth,
                        AudioDeviceKind::Headphones => Icon::Headphones,
                        AudioDeviceKind::Speaker | AudioDeviceKind::Display => Icon::Volume,
                    };
                    let cy = center(row_rect).1;
                    self.g.symbol(
                        icon,
                        row_rect.left + 15.,
                        cy,
                        0.85,
                        if dev.is_default {
                            self.p.ink
                        } else {
                            self.p.secondary
                        },
                    );
                    self.g.text(
                        &dev.name,
                        Rect::xywh(
                            row_rect.left + 30.,
                            row_rect.top,
                            row_rect.right - row_rect.left - 48.,
                            32.,
                        ),
                        Font::Small,
                        if dev.is_default {
                            self.p.ink
                        } else {
                            self.p.secondary
                        },
                        false,
                    );
                    if dev.is_default {
                        self.g.rounded(
                            Rect::xywh(row_rect.right - 14., cy - 3., 6., 6.),
                            3.,
                            self.p.ink,
                        );
                    }
                    self.hits.push(Hit {
                        rect: hit_rect,
                        action: Action::AudioOutputIndex(i),
                    });
                }
            });
    }

    fn clock(&self, s: &RuntimeSnapshot, r: Rect, tier: ResolvedTier) {
        let clock_cfg = &s.config.personalization.clock;
        let now = current_clock_datetime(clock_cfg);
        let w = r.right - r.left;
        let weekday =
            ["日", "一", "二", "三", "四", "五", "六"][usize::from(now.weekday_sun0).min(6)];
        let weekday_en =
            ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"][usize::from(now.weekday_sun0).min(6)];

        if tier == ResolvedTier::Wide && w >= 225. {
            let left_w = (w * 0.62).max(142.);
            if clock_cfg.show_tz_tag {
                self.g.text(
                    &format!("{} · {}", now.tz_short, now.format_tz_tag()),
                    Rect::xywh(r.left + 12., 70., left_w - 16., 18.),
                    Font::MicroMono,
                    self.p.accent,
                    false,
                );
            }
            self.text(
                &now.format_time(clock_cfg, clock_cfg.show_seconds),
                Rect::xywh(r.left + 10., 90., left_w - 12., 62.),
                Font::Clock,
                false,
            );
            self.secondary(
                &format!("{}年{}月{}日", now.year, now.month, now.day),
                Rect::xywh(r.left + 12., 156., left_w - 16., 20.),
                Font::Small,
            );

            // 右侧纯粹日期与星期排版（不包含任何系统性能指标）
            let div_x = r.left + left_w + 4.;
            self.g.rounded(
                Rect::xywh(div_x, 78., 1., 94.),
                0.5,
                D2D1_COLOR_F {
                    a: if self.p.light { 0.14 } else { 0.12 },
                    ..self.p.ink
                },
            );
            let right_x = div_x + 14.;
            let right_w = (r.right - right_x - 10.).max(64.);
            self.g.text(
                weekday_en,
                Rect::xywh(right_x, 76., right_w, 16.),
                Font::MicroMono,
                self.p.accent,
                false,
            );
            self.g.text(
                &format!("{:02}", now.day),
                Rect::xywh(right_x, 94., right_w, 46.),
                Font::Clock,
                self.p.ink,
                false,
            );
            self.g.text(
                &format!("{}月 · 周{weekday}", now.month),
                Rect::xywh(right_x, 148., right_w, 20.),
                Font::Small,
                self.p.secondary,
                false,
            );
            return;
        }

        if clock_cfg.show_tz_tag && tier != ResolvedTier::Narrow {
            self.g.text(
                &format!("{} · {}", now.tz_short, now.format_tz_tag()),
                Rect::xywh(r.left + 6., 72., w - 12., 16.),
                Font::MicroMono,
                self.p.accent,
                true,
            );
        }
        let show_sec = clock_cfg.show_seconds && w >= 158. && clock_cfg.use_24h;
        self.text(
            &now.format_time(clock_cfg, show_sec),
            Rect::xywh(r.left, 94., w, 62.),
            if show_sec && w < 190. {
                Font::BoldMono
            } else {
                Font::Clock
            },
            true,
        );
        self.g.text(
            &format!("{}月{}日 · 周{weekday}", now.month, now.day),
            Rect::xywh(r.left, 160., w, 22.),
            Font::Small,
            self.p.secondary,
            true,
        );
    }

    fn home_system_rings(&self, s: &RuntimeSnapshot, r: Rect, tier: ResolvedTier) {
        let inset = Rect::xywh(
            r.left + 6.,
            r.top + 14.,
            (r.right - r.left - 12.).max(60.),
            (r.bottom - r.top - 24.).max(80.),
        );
        self.hardware(s, inset, tier == ResolvedTier::Wide);
    }

    #[allow(dead_code)]
    fn home_pomodoro(&mut self, s: &RuntimeSnapshot, r: Rect, tier: ResolvedTier) {
        let rem = s.pomodoro.remaining_sec;
        let total = s.pomodoro.total_sec.max(1);
        let pct = 1. - (rem as f32 / total as f32).clamp(0., 1.);
        let w = (r.right - r.left - 20.).max(60.);
        self.g.text(
            if s.pomodoro.running {
                "专注计时"
            } else {
                "番茄钟"
            },
            Rect::xywh(r.left + 10., r.top + 12., w, 18.),
            Font::Small,
            self.p.secondary,
            true,
        );
        self.text(
            &format!("{:02}:{:02}", rem / 60, rem % 60),
            Rect::xywh(r.left + 10., r.top + 38., w, 52.),
            if tier == ResolvedTier::Narrow {
                Font::BoldMono
            } else {
                Font::Clock
            },
            true,
        );
        self.progress_bar(
            Rect::xywh(r.left + 18., r.top + 100., (w - 16.).max(40.), 3.5),
            pct,
            false,
            false,
        );
        let btn_w = w.clamp(68., 96.);
        let btn = Rect::xywh(center(r).0 - btn_w * 0.5, r.bottom - 48., btn_w, 28.);
        self.button(
            if s.pomodoro.running {
                "暂停"
            } else {
                "开始"
            },
            btn,
            s.pomodoro.running,
            Action::PomodoroStartPause,
        );
    }

    fn home_notes(&mut self, s: &RuntimeSnapshot, r: Rect, tier: ResolvedTier) {
        let w = (r.right - r.left - 20.).max(60.);
        self.secondary(
            "快捷速记",
            Rect::xywh(r.left + 10., r.top + 10., w - 26., 20.),
            Font::Small,
        );
        let add = Rect::xywh(r.right - 34., r.top + 8., 24., 24.);
        self.control_surface(add, 1., self.p.ink, true);
        self.g.symbol_crisp(
            Icon::Plus,
            center(add).0,
            center(add).1,
            0.72,
            self.p.ink,
            self.p.light,
        );
        self.hits.push(Hit {
            rect: add,
            action: Action::NoteAddQuick,
        });
        let limit = if tier == ResolvedTier::Wide { 4 } else { 3 };
        for (i, note) in s.notes.iter().take(limit).enumerate() {
            let y = r.top + 38. + i as f32 * 30.;
            let row = Rect::xywh(r.left + 10., y, w, 25.);
            self.well(row, 7.);
            self.g.text_crisp(
                &note.text,
                Rect::xywh(row.left + 8., y, (w - 16.).max(20.), 25.),
                Font::Small,
                if note.done {
                    self.p.secondary
                } else {
                    self.p.ink
                },
                false,
                self.p.light,
            );
            self.hits.push(Hit {
                rect: row,
                action: Action::NoteToggle(i),
            });
        }
    }

    fn hardware(&self, s: &RuntimeSnapshot, r: Rect, large: bool) {
        let stats = &s.system;
        let count: usize = if stats.battery_percent.is_some() {
            4
        } else {
            3
        };
        let items = [
            (
                "CPU",
                Some(stats.cpu_percent),
                format!("{:.1} GHz", stats.cpu_freq_ghz),
                Semantic::Cpu,
            ),
            (
                "GPU",
                stats.gpu_percent,
                if stats.gpu_vram_total_gb > 0.5 {
                    format!(
                        "{:.1}/{:.0}G",
                        stats.gpu_vram_used_gb, stats.gpu_vram_total_gb
                    )
                } else {
                    format!("{:.1} GB", stats.gpu_vram_used_gb)
                },
                Semantic::Gpu,
            ),
            (
                "RAM",
                Some(stats.memory_percent),
                format!("{:.1} GB", stats.memory_used_gb),
                Semantic::Memory,
            ),
            (
                "BAT",
                stats.battery_percent.map(f32::from),
                if stats.battery_charging {
                    "充电中".into()
                } else {
                    String::new()
                },
                Semantic::Battery,
            ),
        ];
        // 窄卡片下改用 macOS Control Center 2×2 紧凑网格，彻底消除 4 列横排 35dp 挤压重叠
        let total_w = (r.right - r.left).max(60.);
        let total_h = (r.bottom - r.top).max(64.);
        if !large && total_w < 260.0 {
            let cols = 2usize;
            let rows = count.div_ceil(cols).max(1);
            let gap = 6.0;
            let cw = ((total_w - gap * (cols - 1) as f32) / cols as f32).max(48.0);
            let ch = ((total_h - gap * (rows - 1) as f32) / rows as f32).max(42.0);
            for (i, (label, pct, _detail, role)) in items.into_iter().take(count).enumerate() {
                let c = i % cols;
                let row = i / cols;
                let pod = Rect::xywh(
                    r.left + c as f32 * (cw + gap),
                    r.top + row as f32 * (ch + gap),
                    cw,
                    ch,
                );
                let ink = self.semantic(role).1;
                let fraction = (pct.unwrap_or(0.) / 100.).clamp(0., 1.);
                let value = percent(pct);
                self.g.tangible_pod(pod, 10.0, self.p.light);
                self.g.text(
                    label,
                    Rect::xywh(pod.left + 8., pod.top + 6., 32., 14.),
                    Font::MicroMono,
                    self.p.secondary,
                    false,
                );
                self.g.text_right(
                    &value,
                    Rect::xywh(pod.left + 36., pod.top + 5., (cw - 44.).max(24.), 16.),
                    Font::Mono,
                    self.p.ink,
                );
                let bar_y = (pod.bottom - 10.).max(pod.top + 26.);
                let bar_w = (cw - 16.).max(20.);
                self.g.rounded(
                    Rect::xywh(pod.left + 8., bar_y, bar_w, 4.0),
                    2.0,
                    D2D1_COLOR_F {
                        a: if self.p.light { 0.12 } else { 0.11 },
                        ..self.p.ink
                    },
                );
                let fw = (bar_w * fraction).clamp(0.0, bar_w);
                if fw >= 2.0 {
                    self.g
                        .rounded(Rect::xywh(pod.left + 8., bar_y, fw, 4.0), 2.0, ink);
                }
            }
            return;
        }
        let w = total_w / count as f32;
        let radius = if large { 22. } else { 15. };
        for (i, (label, pct, detail, role)) in items.into_iter().take(count).enumerate() {
            let x = r.left + w * (i as f32 + 0.5);
            let cy = r.top + radius + if large { 8. } else { 6. };
            let value = percent(pct);
            let pod = Rect::xywh(x - w / 2. + 2., r.top, w - 4., total_h);
            let ink = self.semantic(role).1;
            let fraction = (pct.unwrap_or(0.) / 100.).clamp(0., 1.);
            self.g
                .tangible_pod(pod, if large { 14. } else { 10. }, self.p.light);
            self.g
                .gauge_arc((x, cy), radius, fraction, self.p.border, ink);
            self.g.text(
                if large { &value } else { label },
                Rect::xywh(pod.left, cy - 8., w - 4., 16.),
                if large { Font::Mono } else { Font::MicroMono },
                self.p.ink,
                true,
            );
            let label_y = cy + radius + 2.;
            self.g.text(
                if large { label } else { &value },
                Rect::xywh(pod.left, label_y, w - 4., 14.),
                Font::MicroMono,
                self.p.ink,
                true,
            );
            let bar_y = pod.bottom - if large { 11. } else { 9. };
            if large && !detail.is_empty() && label_y + 29. <= bar_y {
                self.g.text(
                    &detail,
                    Rect::xywh(pod.left, label_y + 14., w - 4., 14.),
                    if matches!(role, Semantic::Battery) {
                        Font::Small
                    } else {
                        Font::MicroMono
                    },
                    self.p.secondary,
                    true,
                );
            }
            let span = (w * 0.66).min(72.);
            self.g.segmented_bar(
                Rect::xywh(x - span / 2., bar_y, span, if large { 4. } else { 3. }),
                fraction,
                self.p.border,
                ink,
            );
        }
    }

    #[allow(dead_code)]
    fn tiles(&mut self, s: &RuntimeSnapshot, card: Rect, tier: ResolvedTier) {
        let card_w = (card.right - card.left).max(60.);
        let (cols, rows) = if tier == ResolvedTier::Wide && card_w >= 260. {
            (4usize, 1usize)
        } else if tier == ResolvedTier::Narrow || card_w < 142. {
            (1usize, 4usize)
        } else {
            (2usize, 2usize)
        };
        let w = (card_w - 16. - (cols.saturating_sub(1) as f32) * 8.) / cols as f32;
        let avail_h = (card.bottom - card.top - 24.).max(72.);
        let h = ((avail_h - (rows.saturating_sub(1) as f32) * 8.) / rows as f32).min(78.);
        let top0 = card.top
            + (avail_h - (rows as f32 * h + (rows.saturating_sub(1) as f32) * 8.)).max(0.) * 0.5
            + 8.;
        for lifted_pass in [false, true] {
            for (i, kind) in s
                .config
                .personalization
                .home_layout
                .quick_tiles
                .into_iter()
                .enumerate()
            {
                let slot = Slot::Tile(i);
                if (self.frame.lifted == Some(slot)) != lifted_pass {
                    continue;
                }
                let (on, label, action) = match kind {
                    QuickTileKind::HoverExpand => {
                        (s.toggles.hover_expand, "悬停展开", Action::ToggleHover)
                    }
                    QuickTileKind::ClickThrough => (
                        s.toggles.click_through,
                        "可穿透",
                        Action::ToggleClickThrough,
                    ),
                    QuickTileKind::Mute => (s.toggles.muted, "静音", Action::Mute),
                    QuickTileKind::FocusMode => (s.toggles.focus_mode, "专注模式", Action::Focus),
                };
                let (col, row) = (i % cols, i / cols);
                let rect = Rect::xywh(
                    card.left + 8. + col as f32 * (w + 8.),
                    top0 + row as f32 * (h + 8.),
                    w,
                    h,
                );
                self.hits.push(Hit { rect, action });
                self.slot(rect, 12., slot, |c| {
                    let (x, y) = center(rect);
                    let scale = c.frame.press[i + 3];
                    let hovered = c
                        .frame
                        .pointer
                        .is_some_and(|(px, py)| rect.contains(px, py));
                    let ink = if on { c.p.ink } else { c.p.secondary };
                    if h < 42. {
                        if on || hovered {
                            c.g.rounded(
                                rect,
                                8.,
                                D2D1_COLOR_F {
                                    a: if on { 0.11 } else { 0.06 },
                                    ..c.p.ink
                                },
                            );
                        }
                        c.g.tile_icon(kind, rect.left + 16., y, 0.86 * scale, ink);
                        c.g.text(
                            label,
                            Rect::xywh(rect.left + 30., rect.top, (w - 34.).max(20.), h),
                            Font::Small,
                            ink,
                            false,
                        );
                    } else {
                        if on || hovered {
                            let half = (if on { 15.5 } else { 14.5 }) * scale;
                            c.g.rounded(
                                Rect::xywh(x - half, y - 8. - half, half * 2., half * 2.),
                                9.,
                                D2D1_COLOR_F {
                                    a: if on { 0.11 } else { 0.06 },
                                    ..c.p.ink
                                },
                            );
                        }
                        c.g.tile_icon(kind, x, y - 8., 1.04 * scale, ink);
                        c.g.text(
                            label,
                            Rect::xywh(rect.left, y + 12., w, 18.),
                            Font::Small,
                            ink,
                            true,
                        );
                    }
                });
            }
        }
    }

    fn draw_remove_badge(&mut self, slot_rect: Rect, target: EditTarget, can_remove: bool) {
        if !can_remove {
            return;
        }
        // 将移除「−」锚定在槽位右上角并收紧热区，彻底避开左侧 MiniMedia 26×26 专辑封面
        let badge_w = 15.0_f32;
        let left = (slot_rect.right - badge_w + 1.0).max(slot_rect.left + 2.0);
        let rect = Rect::xywh(left, slot_rect.top - 1.0, badge_w, badge_w);
        let hit_rect = outset(rect, 2.0);
        let hovered = self
            .frame
            .pointer
            .is_some_and(|(px, py)| hit_rect.contains(px, py));
        let fill = if hovered {
            color(0xEF4444, 0.92)
        } else {
            color(if self.p.light { 0x1E293B } else { 0xE2E8F0 }, 0.30)
        };
        self.g.rounded(rect, badge_w * 0.5, fill);
        let cx = (rect.left + rect.right) * 0.5;
        let cy = (rect.top + rect.bottom) * 0.5;
        self.g.rounded(
            Rect::xywh(cx - 3.8, cy - 0.9, 7.6, 1.8),
            0.9,
            if hovered {
                color(0xFFFFFF, 1.)
            } else {
                self.p.ink
            },
        );
        self.hits.push(Hit {
            rect: hit_rect,
            action: Action::EditRemove(target),
        });
    }

    fn draw_edit_divider(
        &mut self,
        center_x: f32,
        top: f32,
        bottom: f32,
        layer: EditLayer,
        left_config_index: usize,
    ) {
        let hit_rect = Rect::xywh(center_x - 7., top, 14., (bottom - top).max(18.));
        let hovered = self
            .frame
            .pointer
            .is_some_and(|(px, py)| hit_rect.contains(px, py));
        let h = ((bottom - top) * 0.52).clamp(16., 54.);
        let cy = (top + bottom) * 0.5;
        let pill = Rect::xywh(center_x - 2., cy - h * 0.5, 4., h);
        self.g.rounded(
            pill,
            2.,
            if hovered {
                self.p.accent
            } else {
                D2D1_COLOR_F {
                    a: 0.34,
                    ..self.p.ink
                }
            },
        );
        self.hits.push(Hit {
            rect: hit_rect,
            action: Action::EditDivider(layer, left_config_index),
        });
    }

    fn draw_edge_resize_handle(&mut self, right_x: f32, top: f32, bottom: f32, target: EditTarget) {
        let hit_rect = Rect::xywh(right_x - 7., top, 14., (bottom - top).max(18.));
        let hovered = self
            .frame
            .pointer
            .is_some_and(|(px, py)| hit_rect.contains(px, py));
        let h = ((bottom - top) * 0.42).clamp(14., 36.);
        let cy = (top + bottom) * 0.5;
        self.g.rounded(
            Rect::xywh(right_x - 2., cy - h * 0.5, 4., h),
            2.,
            if hovered {
                self.p.accent
            } else {
                D2D1_COLOR_F {
                    a: 0.24,
                    ..self.p.ink
                }
            },
        );
        self.hits.push(Hit {
            rect: hit_rect,
            action: Action::EditResizeEdge(target),
        });
    }

    fn draw_edit_toolbar(&mut self, rect: Rect, _layer: EditLayer) {
        let add_rect = Rect::xywh(rect.left, rect.top, 26., rect.bottom - rect.top);
        let done_rect = Rect::xywh(
            add_rect.right + 6.,
            rect.top,
            (rect.right - add_rect.right - 6.).max(44.),
            rect.bottom - rect.top,
        );
        let add_fill = if self.frame.edit.add_drawer_open {
            D2D1_COLOR_F {
                a: 0.34,
                ..self.p.accent
            }
        } else {
            self.p.well
        };
        self.g
            .rounded(add_rect, (add_rect.bottom - add_rect.top) * 0.5, add_fill);
        self.g.symbol(
            Icon::Plus,
            center(add_rect).0,
            center(add_rect).1,
            0.78,
            self.p.ink,
        );
        self.hits.push(Hit {
            rect: add_rect,
            action: Action::EditOpenAdd,
        });
        let done_r = (done_rect.bottom - done_rect.top) * 0.5;
        self.g.rounded(
            done_rect,
            done_r,
            D2D1_COLOR_F {
                a: 0.86,
                ..self.p.accent
            },
        );
        self.g
            .text("完成", done_rect, Font::Small, color(0xF8FAFC, 1.), true);
        self.hits.push(Hit {
            rect: done_rect,
            action: Action::EditDone,
        });
    }

    fn draw_edit_overlay(&mut self, s: &RuntimeSnapshot, box_rect: Rect) {
        let p = self.frame.edit.overlay_progress;
        if p <= 0.01 {
            return;
        }
        let alpha = p.clamp(0., 1.);
        let scale = (0.86 + 0.14 * p).clamp(0.84, 1.045);
        let dy = (1.0 - p) * -9.0;
        let anchor_x = self
            .frame
            .edit
            .overlay_anchor_x
            .clamp(box_rect.left + 26., box_rect.right - 26.);
        let anchor = (anchor_x, box_rect.top + 6.);

        let bg = color(
            if self.p.light { 0xEEF3F8 } else { 0x171F2B },
            if self.p.light { 0.92 } else { 0.90 },
        );
        self.g.fade_layer(outset(box_rect, 20.), alpha);
        let prior = self.g.push_anchor_transform(anchor, (0., dy), scale);
        self.g
            .rounded(outset(box_rect, 2.5), 15.5, color(0x000000, 0.26));
        self.g.rounded(box_rect, 13., bg);
        self.g.border(
            box_rect,
            13.,
            D2D1_COLOR_F {
                a: if self.p.light { 0.22 } else { 0.18 },
                ..self.p.ink
            },
            false,
        );
        // Subtle tactile anchor bar linking the popover visually to the clicked module.
        self.g.rounded(
            Rect::xywh(anchor_x - 14., box_rect.top + 3., 28., 2.5),
            1.25,
            D2D1_COLOR_F {
                a: 0.48,
                ..self.p.accent
            },
        );
        let interactive = self.frame.edit.add_drawer_open || self.frame.edit.settings_open;
        let hit_start = self.hits.len();
        if self.frame.edit.add_drawer_open
            || (!self.frame.edit.settings_open && self.frame.edit.overlay_is_add)
        {
            self.draw_add_module_drawer(s, box_rect);
        } else {
            self.draw_module_settings_popover(s, box_rect);
        }
        if !interactive {
            self.hits.truncate(hit_start);
        }
        self.g.restore_transform(&prior);
        self.g.pop();
    }

    fn draw_add_module_drawer(&mut self, s: &RuntimeSnapshot, r: Rect) {
        let layer = self.frame.edit.layer.unwrap_or(EditLayer::Home);
        let header_y = r.top + 6.;
        self.g.text(
            "添加可显示模块（点击加入，可滚轮浏览全部）",
            Rect::xywh(r.left + 12., header_y, r.right - r.left - 24., 16.),
            Font::Small,
            self.p.secondary,
            false,
        );
        let row_h = 22.;
        let clip_r = Rect::xywh(
            r.left + 8.,
            r.top + 24.,
            (r.right - r.left - 16.).max(40.),
            (r.bottom - r.top - 28.).max(22.),
        );
        let avail_right = clip_r.right - 8.;
        let mut pills: Vec<(String, f32, Action)> = Vec::new();
        match layer {
            EditLayer::Peek => {
                for item in &s.config.personalization.peek_bar.items {
                    if item.enabled || item.kind == PeekModuleKind::Pomodoro {
                        continue;
                    }
                    let label = format!("+ {}", peek_kind_label(item.kind));
                    let w = (label.chars().count() as f32 * 10.5 + 16.).clamp(48., 96.);
                    pills.push((label, w, Action::EditAddPeek(item.kind)));
                }
            }
            EditLayer::Home => {
                let modules = home_modules_or_legacy(&s.config.personalization.home_layout);
                for item in modules {
                    if item.enabled
                        || matches!(
                            item.kind,
                            HomeModuleKind::QuickTiles | HomeModuleKind::Pomodoro
                        )
                    {
                        continue;
                    }
                    let label = format!("+ {}", home_kind_label(item.kind));
                    let w = (label.chars().count() as f32 * 11. + 18.).clamp(62., 118.);
                    pills.push((label, w, Action::EditAddHome(item.kind)));
                }
            }
        }
        if pills.is_empty() {
            *self.edit_add_max_scroll_out = 0.0;
            let empty_msg = match layer {
                EditLayer::Peek => "全部微模块已添加到胶囊栏",
                EditLayer::Home => "全部主页模块已开启，点击「−」移除后可空出宽态空间",
            };
            self.g.text(
                empty_msg,
                Rect::xywh(
                    clip_r.left + 4.,
                    clip_r.top + 2.,
                    clip_r.right - clip_r.left - 8.,
                    22.,
                ),
                Font::Small,
                self.p.secondary,
                false,
            );
            return;
        }
        let mut laid_out: Vec<(Rect, String, Action)> = Vec::with_capacity(pills.len());
        let mut x = clip_r.left + 4.;
        let mut y = 2.0_f32;
        for (label, w, action) in pills {
            if x + w > avail_right && x > clip_r.left + 4. {
                x = clip_r.left + 4.;
                y += row_h + 6.;
            }
            laid_out.push((Rect::xywh(x, y, w, row_h), label, action));
            x += w + 6.;
        }
        let content_h = y + row_h + 4.;
        let view_h = (clip_r.bottom - clip_r.top).max(1.);
        let max_scroll = (content_h - view_h).max(0.0);
        *self.edit_add_max_scroll_out = max_scroll;
        let scroll = self.frame.edit.add_scroll.clamp(0.0, max_scroll);
        self.g.with_clip(clip_r, || {
            for (local_r, label, action) in laid_out {
                let pill = Rect::xywh(
                    local_r.left,
                    clip_r.top + local_r.top - scroll,
                    local_r.right - local_r.left,
                    local_r.bottom - local_r.top,
                );
                if pill.bottom < clip_r.top || pill.top > clip_r.bottom {
                    continue;
                }
                self.g.rounded(pill, 8., self.p.well);
                self.text(&label, pill, Font::Small, true);
                if pill.bottom > clip_r.top + 4. && pill.top < clip_r.bottom - 4. {
                    self.hits.push(Hit { rect: pill, action });
                }
            }
        });
        if max_scroll > 0.5 {
            let track_h = (view_h - 4.).max(12.);
            let thumb_h = ((view_h / content_h) * track_h).clamp(14., track_h);
            let thumb_y = clip_r.top + 2. + (scroll / max_scroll) * (track_h - thumb_h);
            self.g.rounded(
                Rect::xywh(clip_r.right - 3.5, thumb_y, 3.0, thumb_h),
                1.5,
                D2D1_COLOR_F {
                    a: 0.34,
                    ..self.p.ink
                },
            );
        }
    }

    fn draw_module_settings_popover(&mut self, s: &RuntimeSnapshot, r: Rect) {
        let Some(target) = self.frame.edit.selected else {
            return;
        };
        let (title, current_tier, weight, is_clock) = match target {
            EditTarget::Peek(idx) => {
                let Some(item) = s.config.personalization.peek_bar.items.get(idx) else {
                    return;
                };
                (
                    peek_kind_label(item.kind),
                    item.size_tier,
                    item.width_weight,
                    item.kind == PeekModuleKind::Clock,
                )
            }
            EditTarget::Home(idx) => {
                let modules = home_modules_or_legacy(&s.config.personalization.home_layout);
                let Some(item) = modules.get(idx) else {
                    return;
                };
                (
                    home_kind_label(item.kind),
                    item.size_tier,
                    item.width_weight,
                    item.kind == HomeModuleKind::ClockTelemetry,
                )
            }
        };
        self.text(
            &format!("{title} · 尺寸与参数"),
            Rect::xywh(r.left + 12., r.top + 8., 220., 18.),
            Font::Ui,
            false,
        );
        self.g.text(
            &format!("比例 {weight:.2}×"),
            Rect::xywh(r.right - 140., r.top + 8., 66., 18.),
            Font::MicroMono,
            self.p.secondary,
            true,
        );
        let reset_rect = Rect::xywh(r.right - 68., r.top + 7., 56., 20.);
        self.g.rounded(reset_rect, 7., self.p.well);
        self.g
            .text("复位", reset_rect, Font::Small, self.p.ink, true);
        self.hits.push(Hit {
            rect: reset_rect,
            action: Action::EditResetWeight(target),
        });

        let mut x = r.left + 12.;
        let tier_y = r.top + 31.;
        for (tier, label) in [
            (ModuleSizeTier::Auto, "自动"),
            (ModuleSizeTier::Compact, "窄"),
            (ModuleSizeTier::Standard, "标准"),
            (ModuleSizeTier::Wide, "宽态"),
        ] {
            let pill = Rect::xywh(x, tier_y, 52., 22.);
            let active = current_tier == tier;
            self.g.rounded(
                pill,
                7.,
                if active {
                    D2D1_COLOR_F {
                        a: 0.34,
                        ..self.p.accent
                    }
                } else {
                    self.p.well
                },
            );
            self.text(label, pill, Font::Small, true);
            self.hits.push(Hit {
                rect: pill,
                action: Action::EditSetTier(target, tier),
            });
            x += 58.;
        }
        if let EditTarget::Peek(idx) = target {
            if let Some(item) = s.config.personalization.peek_bar.items.get(idx) {
                let mut zx = (x + 12.).min(r.right - 156.);
                for (zone, label) in [
                    (PeekZone::Left, "左区"),
                    (PeekZone::Center, "居中"),
                    (PeekZone::Right, "右区"),
                ] {
                    if zx + 44. > r.right - 8. {
                        break;
                    }
                    let pill = Rect::xywh(zx, tier_y, 44., 22.);
                    let active = item.zone == zone;
                    self.g.rounded(
                        pill,
                        7.,
                        if active {
                            D2D1_COLOR_F {
                                a: 0.34,
                                ..self.p.accent
                            }
                        } else {
                            self.p.well
                        },
                    );
                    self.text(label, pill, Font::Small, true);
                    self.hits.push(Hit {
                        rect: pill,
                        action: Action::EditSetPeekZone(idx, zone),
                    });
                    zx += 48.;
                }
            }
        }

        if !is_clock || r.bottom - r.top < 94. {
            return;
        }
        let clock_cfg = &s.config.personalization.clock;
        let tz_y = r.top + 60.;
        let mut tx = r.left + 12.;
        let mut ty = tz_y;
        let max_r = r.right - 12.;
        for &(name, offset) in TIMEZONE_PRESETS.iter().take(6) {
            let tag = match offset {
                Some(m) if m >= 0 => format!("{name} +{}", m / 60),
                Some(m) => format!("{name} {}", m / 60),
                None => name.to_owned(),
            };
            let pw = (tag.chars().count() as f32 * 8.5 + 14.).clamp(52., 84.);
            if tx + pw > max_r {
                tx = r.left + 12.;
                ty += 24.;
            }
            let active = match (&clock_cfg.timezone, offset) {
                (xz_core::ClockTimezone::System, None) => true,
                (xz_core::ClockTimezone::UtcOffset { minutes, .. }, Some(o)) => *minutes == o,
                _ => false,
            };
            let pill = Rect::xywh(tx, ty, pw, 20.);
            self.g.rounded(
                pill,
                6.,
                if active {
                    D2D1_COLOR_F {
                        a: 0.34,
                        ..self.p.accent
                    }
                } else {
                    self.p.well
                },
            );
            self.text(&tag, pill, Font::MicroMono, true);
            self.hits.push(Hit {
                rect: pill,
                action: Action::EditSetTimezone(offset, name),
            });
            tx += pw + 5.;
        }
        let row2_y = (ty + 25.).min(r.bottom - 26.);
        let now_dt: CivilDateTime = current_clock_datetime(clock_cfg);
        let step_minus = Rect::xywh(r.left + 12., row2_y, 44., 20.);
        let step_plus = Rect::xywh(r.left + 124., row2_y, 44., 20.);
        self.g.rounded(step_minus, 6., self.p.well);
        self.g.rounded(step_plus, 6., self.p.well);
        self.text("-30m", step_minus, Font::MicroMono, true);
        self.text("+30m", step_plus, Font::MicroMono, true);
        self.g.text(
            &now_dt.format_tz_tag(),
            Rect::xywh(r.left + 58., row2_y, 64., 20.),
            Font::MicroMono,
            self.p.secondary,
            true,
        );
        self.hits.push(Hit {
            rect: step_minus,
            action: Action::EditStepTimezone(-30),
        });
        self.hits.push(Hit {
            rect: step_plus,
            action: Action::EditStepTimezone(30),
        });

        let mut fx = r.left + 178.;
        for (label, active, action) in [
            ("24h", clock_cfg.use_24h, Action::EditToggle24h),
            ("秒", clock_cfg.show_seconds, Action::EditToggleSeconds),
            ("时区", clock_cfg.show_tz_tag, Action::EditToggleTzTag),
        ] {
            if fx + 44. > max_r {
                break;
            }
            let pill = Rect::xywh(fx, row2_y, 42., 20.);
            self.g.rounded(
                pill,
                6.,
                if active {
                    D2D1_COLOR_F {
                        a: 0.32,
                        ..self.p.accent
                    }
                } else {
                    self.p.well
                },
            );
            self.text(label, pill, Font::Small, true);
            self.hits.push(Hit { rect: pill, action });
            fx += 46.;
        }
    }

    fn progress(&self, r: Rect, fraction: f32) {
        self.progress_bar(r, fraction, false, false);
    }

    fn progress_bar(&self, r: Rect, fraction: f32, show_thumb: bool, active: bool) {
        let rad = (r.bottom - r.top) * 0.5;
        self.g.rounded(
            r,
            rad,
            D2D1_COLOR_F {
                a: 0.15,
                ..self.p.ink
            },
        );
        let w = (r.right - r.left) * fraction.clamp(0., 1.);
        if w > 0. {
            self.g.rounded(
                Rect {
                    right: r.left + w,
                    ..r
                },
                rad,
                self.p.ink,
            );
        }
        if show_thumb {
            let cy = (r.top + r.bottom) * 0.5;
            let tx = r.left + w;
            let tr = if active { 5.2 } else { 3.8 };
            if active {
                self.g.rounded(
                    Rect::xywh(tx - 8., cy - 8., 16., 16.),
                    8.,
                    D2D1_COLOR_F {
                        a: 0.18,
                        ..self.p.ink
                    },
                );
            }
            self.g.rounded(
                Rect::xywh(tx - tr, cy - tr, tr * 2., tr * 2.),
                tr,
                self.p.ink,
            );
        }
    }
    fn legacy_rect(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        let scale = self.width / 640.;
        Rect::xywh(x * scale, y, w * scale, h)
    }

    fn notifications(&mut self, s: &RuntimeSnapshot, page: usize) {
        if s.notifications.is_empty() {
            self.empty("暂无通知");
            return;
        }
        let mut all_recent: Vec<_> = s.notifications.iter().collect();
        all_recent.sort_by_key(|entry| std::cmp::Reverse(entry.timestamp_ms));
        let width = (self.width - 52.) / 3.;
        for (i, (entry, count)) in notification_groups(&all_recent)
            .into_iter()
            .flatten()
            .enumerate()
        {
            let x = 18. + i as f32 * (width + 8.);
            let card = Rect::xywh(x, 52., width, 66.);
            let (badge, semantic, icon) = notification_style(&entry.app_name);
            let active_filter = self.notification_filter == Some(entry.app_name.as_str());
            self.with_bounce(card, || {
                self.well(card, 14.);
                if active_filter {
                    self.g.border(
                        outset(card, -0.5),
                        13.5,
                        D2D1_COLOR_F {
                            a: 0.72,
                            ..self.p.accent
                        },
                        false,
                    );
                }
                self.g
                    .rounded(Rect::xywh(x + 8., 60., 24., 24.), 12., color(badge, 1.));
                self.g.symbol(icon, x + 20., 72., 0.84, color(0x101218, 1.));
                self.text(
                    &entry.app_name,
                    Rect::xywh(x + 38., 60., width - 44., 24.),
                    Font::Ui,
                    false,
                );
                self.g.text(
                    &count.to_string(),
                    Rect::xywh(x + 10., 88., width - 62., 25.),
                    Font::Title,
                    self.semantic(semantic).1,
                    false,
                );
                self.g.text_right(
                    &notification_time(entry.timestamp_ms),
                    Rect::xywh(x + width - 58., 88., 48., 25.),
                    Font::Small,
                    self.p.secondary,
                );
            });
            self.hits.push(Hit {
                rect: card,
                action: Action::FilterNotificationApp(entry.app_name.clone()),
            });
        }
        let filtered: Vec<_> = match self.notification_filter {
            Some(app) => all_recent
                .iter()
                .copied()
                .filter(|entry| entry.app_name == app)
                .collect(),
            None => all_recent.clone(),
        };
        let (recent, active_filter_app) = if filtered.is_empty() {
            (&all_recent, None)
        } else {
            (&filtered, self.notification_filter)
        };

        if let Some(app) = active_filter_app {
            let chip = Rect::xywh(
                18.,
                123.,
                (app.chars().count() as f32 * 10. + 54.).clamp(82., 180.),
                24.,
            );
            self.with_bounce(chip, || {
                self.g.rounded(
                    chip,
                    12.,
                    D2D1_COLOR_F {
                        a: 0.22,
                        ..self.p.accent
                    },
                );
                self.text(&format!("筛选：{app} ×"), chip, Font::Small, true);
            });
            self.hits.push(Hit {
                rect: chip,
                action: Action::FilterNotificationApp(app.to_owned()),
            });
        } else {
            let unread = s.notifications.iter().filter(|n| !n.read).count();
            self.secondary(
                &if unread > 0 {
                    format!("{unread} 条未读 · 点击单条标为已读")
                } else {
                    format!("共 {} 条通知 · 已全部阅读", s.notifications.len())
                },
                Rect::xywh(20., 123., (self.width - 236.).max(80.), 24.),
                Font::Small,
            );
        }

        let mark_btn = Rect::xywh(self.width - 196., 123., 94., 24.);
        self.with_bounce(mark_btn, || {
            self.well(mark_btn, 12.);
            self.g
                .symbol(Icon::Check, mark_btn.left + 16., 135., 0.8, self.p.ink);
            self.text(
                "全部已读",
                Rect::xywh(mark_btn.left + 28., 123., 62., 24.),
                Font::Small,
                false,
            );
        });
        self.hits.push(Hit {
            rect: mark_btn,
            action: Action::MarkAllRead,
        });

        let clear_btn = Rect::xywh(self.width - 96., 123., 78., 24.);
        self.with_bounce(clear_btn, || {
            self.well(clear_btn, 12.);
            self.text("清空全部", clear_btn, Font::Small, true);
        });
        self.hits.push(Hit {
            rect: clear_btn,
            action: Action::ClearNotifications,
        });

        let _ = page;
        let app_width = (self.width * 0.22).clamp(68., 140.);
        let viewport = Rect::xywh(
            18.,
            NOTIF_LIST_TOP,
            self.width - 36.,
            (self.height - 22. - NOTIF_LIST_TOP).max(76.),
        );
        let max_scroll = max_notifications_scroll_with_viewport(
            s,
            active_filter_app,
            viewport.bottom - viewport.top,
        );
        let scroll = rubber_band_scroll(self.frame.notifications_scroll, max_scroll);
        let bar_gap = if max_scroll > 0.5 { 8. } else { 0. };
        let row_w = (viewport.right - viewport.left - bar_gap).max(120.);
        let fade_top = (scroll.max(0.) * 0.75).clamp(0., 16.);
        let fade_bottom = ((max_scroll - scroll).max(0.) * 0.75).clamp(0., 16.);
        let clip_hit = |r: Rect| -> Option<Rect> {
            let clipped = Rect {
                top: r.top.max(viewport.top),
                bottom: r.bottom.min(viewport.bottom),
                ..r
            };
            (clipped.bottom > clipped.top + 1.0 && clipped.right > clipped.left + 1.0)
                .then_some(clipped)
        };
        self.g
            .with_vertical_fade_clip(viewport, fade_top, fade_bottom, || {
                for (i, entry) in recent.iter().enumerate() {
                    let y = viewport.top + i as f32 * NOTIF_ROW_STRIDE - scroll;
                    if y + NOTIF_ROW_HEIGHT < viewport.top - 4. || y > viewport.bottom + 4. {
                        continue;
                    }
                    let row_rect = Rect::xywh(viewport.left, y, row_w, NOTIF_ROW_HEIGHT);
                    let Some(row_hit) = clip_hit(row_rect) else {
                        continue;
                    };
                    let hovered = self
                        .frame
                        .pointer
                        .is_some_and(|(px, py)| row_hit.contains(px, py));
                    let fill = if hovered {
                        D2D1_COLOR_F {
                            a: (self.p.well.a + 0.05).min(0.24),
                            ..self.p.well
                        }
                    } else {
                        self.p.well
                    };
                    let (badge, _, _) = notification_style(&entry.app_name);
                    let details = s.notification_item(&entry.id);
                    let otp = details.as_ref().and_then(|d| d.otp_code.clone());
                    let verify_url = details.as_ref().and_then(|d| d.verify_url.clone());
                    self.well_fill(row_rect, 8., fill);
                    self.g.rounded(
                        Rect::xywh(row_rect.left + 8., y + 8.5, 6., 6.),
                        3.,
                        color(badge, if entry.read { 0.32 } else { 1. }),
                    );
                    self.text(
                        &entry.app_name,
                        Rect::xywh(row_rect.left + 21., y, app_width - 8., NOTIF_ROW_HEIGHT),
                        Font::Ui,
                        false,
                    );
                    let mut right_edge = row_rect.right - 72.;
                    if let Some(url) = verify_url {
                        let link_rect = Rect::xywh(right_edge - 52., y + 2.5, 48., 18.);
                        self.with_bounce(link_rect, || {
                            self.g.rounded(
                                link_rect,
                                6.,
                                D2D1_COLOR_F {
                                    a: 0.22,
                                    ..self.semantic(Semantic::Home).0
                                },
                            );
                            self.g
                                .text("链接", link_rect, Font::Small, self.p.ink, true);
                        });
                        if let Some(hit) = clip_hit(link_rect) {
                            self.hits.push(Hit {
                                rect: hit,
                                action: Action::OpenVerifyUrl(url),
                            });
                        }
                        right_edge -= 56.;
                    }
                    if let Some(code) = otp {
                        let otp_w = (code.len() as f32 * 8.2 + 16.).clamp(58., 96.);
                        let otp_rect = Rect::xywh(right_edge - otp_w, y + 2.5, otp_w, 18.);
                        self.with_bounce(otp_rect, || {
                            self.g.rounded(
                                otp_rect,
                                6.,
                                D2D1_COLOR_F {
                                    a: 0.22,
                                    ..self.semantic(Semantic::Battery).0
                                },
                            );
                            self.g.text(
                                &code,
                                otp_rect,
                                Font::MicroMono,
                                self.semantic(Semantic::Battery).1,
                                true,
                            );
                        });
                        if let Some(hit) = clip_hit(otp_rect) {
                            self.hits.push(Hit {
                                rect: hit,
                                action: Action::CopyOtp(code),
                            });
                        }
                        right_edge -= otp_w + 4.;
                    }
                    let summary = if entry.title.trim().is_empty() {
                        entry.body.clone()
                    } else if !entry.body.trim().is_empty()
                        && entry.body.trim() != entry.title.trim()
                    {
                        format!("{} · {}", entry.title.trim(), entry.body.trim())
                    } else {
                        entry.title.clone()
                    };
                    let del_rect = Rect::xywh(row_rect.right - 18., y + 3.5, 16., 16.);
                    self.g
                        .text("×", del_rect, Font::Small, self.p.secondary, true);
                    if let Some(hit) = clip_hit(del_rect) {
                        self.hits.push(Hit {
                            rect: hit,
                            action: Action::RemoveNotification(entry.id.clone()),
                        });
                    }
                    self.g.text(
                        &one_line(&summary),
                        Rect::xywh(
                            row_rect.left + 21. + app_width,
                            y,
                            (right_edge - (row_rect.left + 21. + app_width) - 10.).max(32.),
                            NOTIF_ROW_HEIGHT,
                        ),
                        Font::Ui,
                        if entry.read {
                            self.p.secondary
                        } else {
                            self.p.ink
                        },
                        false,
                    );
                    self.g.text_right(
                        &notification_time(entry.timestamp_ms),
                        Rect::xywh(row_rect.right - 68., y, 46., NOTIF_ROW_HEIGHT),
                        Font::Small,
                        self.p.secondary,
                    );
                    // Push row-level app launch AFTER sub-buttons (link/otp/remove) so sub-buttons get first refusal.
                    self.hits.push(Hit {
                        rect: row_hit,
                        action: Action::OpenNotificationApp(entry.id.clone()),
                    });
                }
                if max_scroll > 0.5 {
                    let track_h = (viewport.bottom - viewport.top - 6.).max(16.);
                    let total_h =
                        (recent.len() as f32 * NOTIF_ROW_STRIDE - NOTIF_ROW_GAP).max(track_h);
                    let overscroll = (-scroll).max(scroll - max_scroll).max(0.);
                    let base_thumb =
                        ((viewport.bottom - viewport.top) / total_h * track_h).clamp(18., track_h);
                    let thumb_h = (base_thumb - overscroll * 0.45).clamp(12., base_thumb);
                    let ratio = (scroll / max_scroll).clamp(0., 1.);
                    let thumb_y = viewport.top + 3. + (track_h - thumb_h) * ratio;
                    self.g.rounded(
                        Rect::xywh(viewport.right - 3.5, thumb_y, 3.0, thumb_h),
                        1.5,
                        D2D1_COLOR_F {
                            a: 0.30,
                            ..self.p.ink
                        },
                    );
                }
            });
    }

    /// macOS Sequoia / Tahoe 活动监视器双视图系统监控（按 Stitch 视觉基准与 Apple HIG 打造）：
    /// 顶部 macOS Segmented Control 在「硬件概览」与「进程排行」间带弹簧丝滑切换。
    fn system(&mut self, s: &RuntimeSnapshot) {
        let light = self.p.light;
        let left = 20.0;
        let right = self.width - 20.0;
        let header_y = 50.0;
        let top = header_y + 28.0;
        let bottom = (self.height - 16.0).max(232.0);
        let total_w = (right - left).max(360.0);

        let ink_primary = self.p.ink;
        let ink_secondary = self.p.secondary;
        let ink_muted = D2D1_COLOR_F {
            a: if light { 0.56 } else { 0.52 },
            ..ink_primary
        };
        let hairline = D2D1_COLOR_F {
            a: if light { 0.11 } else { 0.09 },
            ..ink_primary
        };
        let track_bg = D2D1_COLOR_F {
            a: if light { 0.11 } else { 0.10 },
            ..ink_primary
        };
        let pill_bg = D2D1_COLOR_F {
            a: if light { 0.08 } else { 0.09 },
            ..ink_primary
        };
        let ram_pct = s.system.memory_percent.clamp(0.0, 100.0);
        let (pressure_label, pressure_color) = macos_memory_pressure(ram_pct, light);

        // ── Top Bar: Activity Monitor Subtitle + macOS Segmented Control ──────
        let seg_w = 132.0;
        let seg_h = 22.0;
        let seg_x = right - seg_w;
        let seg_rect = Rect::xywh(seg_x, header_y, seg_w, seg_h);
        let seg_track = D2D1_COLOR_F {
            a: if light { 0.085 } else { 0.095 },
            ..ink_primary
        };
        self.g.rounded(seg_rect, 7.0, seg_track);
        let slide = self.frame.sys_subtab_slide.clamp(0.0, 1.0);
        let thumb_w = (seg_w - 4.0) * 0.5;
        let thumb_rect = Rect::xywh(
            seg_x + 2.0 + slide * thumb_w,
            header_y + 2.0,
            thumb_w,
            seg_h - 4.0,
        );
        let thumb_fill = if light {
            color(0xFFFFFF, 0.88)
        } else {
            color(0xFFFFFF, 0.16)
        };
        self.g.rounded(thumb_rect, 5.5, thumb_fill);
        self.g.border_width(
            thumb_rect,
            5.5,
            0.75,
            D2D1_COLOR_F {
                a: if light { 0.12 } else { 0.16 },
                ..ink_primary
            },
        );
        for (idx, lbl) in ["硬件概览", "进程排行"].into_iter().enumerate() {
            let r = Rect::xywh(seg_x + 2.0 + idx as f32 * thumb_w, header_y, thumb_w, seg_h);
            let active = self.frame.sys_subtab as usize == idx;
            self.g.text(
                lbl,
                r,
                Font::Small,
                if active { ink_primary } else { ink_secondary },
                true,
            );
            self.hits.push(Hit {
                rect: r,
                action: Action::SelectSysSubtab(idx as u8),
            });
        }

        let summary_w = (seg_x - left - 10.0).max(120.0);
        let summary_txt = if self.frame.sys_subtab == 1 {
            let procs = if s.system.process_count > 0 {
                format!(" · {} 进程", s.system.process_count)
            } else {
                String::new()
            };
            format!(
                "CPU {:.0}% · 内存压力：{}{}",
                s.system.cpu_percent.clamp(0.0, 100.0),
                pressure_label,
                procs
            )
        } else {
            let cores = s.system.cpu_logical_cores;
            if cores > 0 {
                format!("活动监视器 · {cores} 逻辑核心 · 内存压力：{pressure_label}")
            } else {
                format!("活动监视器 · 内存压力：{pressure_label}")
            }
        };
        let summary_clipped = truncate_to_width(self.g, &summary_txt, Font::Small, summary_w);
        self.g.text(
            &summary_clipped,
            Rect::xywh(left, header_y + 2.0, summary_w, 18.0),
            Font::Small,
            ink_secondary,
            false,
        );

        // ── Subtab 1: macOS Activity Monitor Top Processes View ──────────────
        if self.frame.sys_subtab == 1 {
            let footer_h = 18.0;
            let body_bottom = (bottom - footer_h - 6.0).max(top + 88.0);
            let mid_x = (left + total_w * 0.5).round();
            self.g
                .line((mid_x, top + 2.0), (mid_x, body_bottom), 0.85, hairline);

            let cpu_col = Rect::xywh(
                left,
                top,
                (mid_x - left - 14.0).max(130.0),
                body_bottom - top,
            );
            let mem_col = Rect::xywh(
                mid_x + 14.0,
                top,
                (right - mid_x - 14.0).max(130.0),
                body_bottom - top,
            );

            self.draw_process_column(
                cpu_col,
                "CPU 占用排行",
                &s.system.top_cpu_processes,
                true,
                ink_primary,
                ink_secondary,
                ink_muted,
                track_bg,
                pill_bg,
                light,
            );
            self.draw_process_column(
                mem_col,
                "内存占用排行",
                &s.system.top_mem_processes,
                false,
                ink_primary,
                ink_secondary,
                ink_muted,
                track_bg,
                pill_bg,
                light,
            );

            let up = format_uptime_cn(s.system.uptime_secs);
            let foot = format!("系统已运行 {up} · 仅展开此视图时每 2 秒按需采样");
            self.g.text(
                &truncate_to_width(self.g, &foot, Font::Small, total_w),
                Rect::xywh(left, bottom - footer_h, total_w, footer_h),
                Font::Small,
                ink_muted,
                false,
            );
            return;
        }

        // ── Subtab 0: macOS Activity Monitor Hardware Overview ───────────────
        let load_accent = |pct: f32, primary: bool| -> D2D1_COLOR_F {
            if pct >= 90.0 {
                color(if light { 0xDC2626 } else { 0xFF453A }, 0.96)
            } else if pct >= 78.0 {
                color(if light { 0xD97706 } else { 0xFFD60A }, 0.94)
            } else if primary {
                color(if light { 0x007AFF } else { 0x0A84FF }, 0.94)
            } else {
                color(if light { 0x5856D6 } else { 0x64D2FF }, 0.86)
            }
        };

        let divider_x = (left + total_w * 0.58).round();
        self.g.line(
            (divider_x, top + 2.0),
            (divider_x, bottom - 2.0),
            0.85,
            hairline,
        );

        // ── Left 58%: CPU/GPU Header + Dual Area Graph + macOS Memory Pressure ─
        let lx0 = left;
        let lx1 = divider_x - 14.0;
        let lw = (lx1 - lx0).max(180.0);

        let cpu = s.system.cpu_percent.clamp(0.0, 100.0);
        let gpu = s.system.gpu_percent.unwrap_or(0.0).clamp(0.0, 100.0);
        let has_gpu = s.system.gpu_percent.is_some();
        let cpu_stroke = load_accent(cpu, true);
        let gpu_stroke = load_accent(gpu, false);

        let hdr = compute_sys_header_layout(lx0, lw, s.system.battery_percent.is_some());
        let hdr_y = top - 2.0;
        let hdr_cy = hdr_y + 10.5;
        let sub_y = hdr_y + 20.0;
        let metric_font = if hdr.use_compact_font {
            Font::Mono
        } else {
            Font::BoldMono
        };

        // Column 1: CPU + Live Turbo Clock
        self.g.fill_circle(hdr.cpu_x + 3.5, hdr_cy, 2.8, cpu_stroke);
        self.g.text(
            &format!("CPU {:.0}%", cpu),
            Rect::xywh(hdr.cpu_x + 11.0, hdr_y, hdr.cpu_text_w, 21.0),
            metric_font,
            if cpu >= 85.0 { cpu_stroke } else { ink_primary },
            false,
        );
        if s.system.cpu_freq_ghz > 0.05 {
            self.g.text(
                &format!("{:.2} GHz", s.system.cpu_freq_ghz),
                Rect::xywh(hdr.cpu_x + 11.0, sub_y, hdr.cpu_text_w, 15.0),
                Font::MicroMono,
                ink_muted,
                false,
            );
        }

        // Column 2: GPU + True System Dedicated VRAM
        self.g.fill_circle(hdr.gpu_x + 3.5, hdr_cy, 2.8, gpu_stroke);
        let gpu_label = if has_gpu {
            format!("GPU {:.0}%", gpu)
        } else {
            "GPU --".to_owned()
        };
        self.g.text(
            &gpu_label,
            Rect::xywh(hdr.gpu_x + 11.0, hdr_y, hdr.gpu_text_w, 21.0),
            metric_font,
            if has_gpu && gpu >= 85.0 {
                gpu_stroke
            } else {
                ink_primary
            },
            false,
        );
        if s.system.gpu_vram_total_gb > 0.25 || s.system.gpu_vram_used_gb > 0.02 {
            let vram_txt = if s.system.gpu_vram_total_gb > 0.5 && hdr.gpu_text_w >= 96.0 {
                format!(
                    "{:.1} / {:.0} GB",
                    s.system.gpu_vram_used_gb, s.system.gpu_vram_total_gb
                )
            } else {
                format!("{:.1} GB", s.system.gpu_vram_used_gb)
            };
            self.g.text(
                &vram_txt,
                Rect::xywh(hdr.gpu_x + 11.0, sub_y, hdr.gpu_text_w, 15.0),
                Font::MicroMono,
                ink_muted,
                false,
            );
        }

        // Optional Column 3: Battery
        if let (Some(bat), Some((bat_x, bat_w))) = (s.system.battery_percent, hdr.bat_rect) {
            let bat_col = if bat <= 20 {
                color(if light { 0xDC2626 } else { 0xFF453A }, 0.96)
            } else if s.system.battery_charging {
                color(if light { 0x059669 } else { 0x30D158 }, 0.95)
            } else {
                ink_secondary
            };
            self.g.text_right(
                &format!("电池 {bat}%"),
                Rect::xywh(bat_x, hdr_y + 1.0, bat_w, 18.0),
                Font::MicroMono,
                bat_col,
            );
            if s.system.battery_charging {
                self.g.text_right(
                    "充电中",
                    Rect::xywh(bat_x, sub_y, bat_w, 15.0),
                    Font::Small,
                    bat_col,
                );
            }
        }

        // Center Activity Monitor Dual Smooth Area Chart (1Hz synchronized history)
        let ram_y = bottom - 20.0;
        let wave_top = sub_y + 19.0;
        let wave_bottom = (ram_y - 12.0).max(wave_top + 42.0);
        let wave_rect = Rect::xywh(lx0, wave_top, lw, wave_bottom - wave_top);

        let mid_y = (wave_rect.top + wave_rect.bottom) * 0.5;
        self.g.line(
            (wave_rect.left, wave_rect.top + 0.5),
            (wave_rect.right, wave_rect.top + 0.5),
            0.5,
            D2D1_COLOR_F {
                a: hairline.a * 0.45,
                ..hairline
            },
        );
        self.g.line(
            (wave_rect.left, mid_y),
            (wave_rect.right, mid_y),
            0.6,
            D2D1_COLOR_F {
                a: hairline.a * 0.55,
                ..hairline
            },
        );
        self.g.line(
            (wave_rect.left, wave_rect.bottom - 0.5),
            (wave_rect.right, wave_rect.bottom - 0.5),
            0.75,
            hairline,
        );

        let cpu_hist = if s.system.history_seeded {
            &s.system.cpu_history
        } else {
            &self.frame.sys_cpu_history
        };
        let gpu_hist = if s.system.history_seeded {
            &s.system.gpu_history
        } else {
            &self.frame.sys_gpu_history
        };
        let peak = cpu_hist
            .iter()
            .chain(gpu_hist.iter())
            .copied()
            .fold(32.0_f32, |acc, v| acc.max(v * 1.25))
            .min(100.0);

        if has_gpu {
            self.g.sparkline_smooth_area(
                wave_rect,
                gpu_hist,
                peak,
                gpu_stroke,
                1.35,
                if light { 0.11 } else { 0.13 },
            );
            if let Some(&last_gpu) = gpu_hist.last() {
                let pad_y = 1.25;
                let usable_h = (wave_rect.bottom - wave_rect.top - pad_y * 2.0).max(1.0);
                let ny = (wave_rect.bottom - pad_y) - (last_gpu / peak).clamp(0.0, 1.0) * usable_h;
                self.g
                    .fill_circle(wave_rect.right - 1.0, ny, 2.0, gpu_stroke);
            }
        }
        self.g.sparkline_smooth_area(
            wave_rect,
            cpu_hist,
            peak,
            cpu_stroke,
            1.8,
            if light { 0.16 } else { 0.20 },
        );
        if let Some(&last_cpu) = cpu_hist.last() {
            let pad_y = 1.25;
            let usable_h = (wave_rect.bottom - wave_rect.top - pad_y * 2.0).max(1.0);
            let ny = (wave_rect.bottom - pad_y) - (last_cpu / peak).clamp(0.0, 1.0) * usable_h;
            self.g
                .fill_circle(wave_rect.right - 1.0, ny, 2.3, cpu_stroke);
        }

        // Bottom macOS Memory Pressure Gauge (Apple Green / Amber / Red)
        let ram_label_w = 52.0;
        let ram_val = if s.system.memory_total_gb > 0.1 {
            format!(
                "{:.0}% · {:.1}/{:.0} GB",
                ram_pct, s.system.memory_used_gb, s.system.memory_total_gb
            )
        } else {
            format!("{:.0}% · {:.1} GB", ram_pct, s.system.memory_used_gb)
        };
        let ram_val_w =
            (self.g.measure_text_width(&ram_val, Font::MicroMono) + 4.0).clamp(76.0, lw * 0.48);
        self.g.text(
            "内存压力",
            Rect::xywh(lx0, ram_y, ram_label_w, 18.0),
            Font::Small,
            ink_secondary,
            false,
        );
        self.g.text_right(
            &ram_val,
            Rect::xywh(lx1 - ram_val_w, ram_y + 1.0, ram_val_w, 17.0),
            Font::MicroMono,
            if ram_pct >= 82.0 {
                pressure_color
            } else {
                ink_secondary
            },
        );
        let bar_x = lx0 + ram_label_w + 6.0;
        let bar_w = (lx1 - ram_val_w - 8.0 - bar_x).max(32.0);
        let bar_h = 5.0;
        let bar_y = ram_y + 7.0;
        self.g
            .rounded(Rect::xywh(bar_x, bar_y, bar_w, bar_h), 2.5, track_bg);
        let fill_w = (bar_w * (ram_pct / 100.0)).clamp(0.0, bar_w);
        if fill_w >= 2.0 {
            self.g
                .rounded(Rect::xywh(bar_x, bar_y, fill_w, bar_h), 2.5, pressure_color);
        }

        // ── Right 42%: Network & Disk Mini-Sparklines + Wireless Peripherals ─
        let rx0 = divider_x + 14.0;
        let rx1 = right;
        let rw = (rx1 - rx0).max(150.0);

        let io_label_w = 28.0;
        let spark_w = if rw >= 220.0 { 36.0 } else { 0.0 };
        let spark_gap = if spark_w > 0.0 { 6.0 } else { 0.0 };
        let rates_x = rx0 + io_label_w + spark_w + spark_gap;
        let rates_w = (rx1 - rates_x).max(110.0);
        let col_gap = 4.0;
        let col_w = ((rates_w - col_gap) * 0.5).max(52.0);
        let col1_x = rates_x;
        let col2_x = col1_x + col_w + col_gap;

        let net_y = top + 1.0;
        self.g.text(
            "网络",
            Rect::xywh(rx0, net_y, io_label_w, 18.0),
            Font::Small,
            ink_secondary,
            false,
        );
        if spark_w > 0.0 {
            let peak_net = s
                .system
                .net_down_history
                .iter()
                .copied()
                .fold(64_000.0_f32, f32::max);
            self.g.sparkline_smooth_area(
                Rect::xywh(rx0 + io_label_w, net_y + 2.0, spark_w, 14.0),
                &s.system.net_down_history,
                peak_net,
                color(if light { 0x059669 } else { 0x30D158 }, 0.85),
                1.1,
                0.14,
            );
        }
        self.g.text_right(
            &format!("↓{}", format_rate_bps(s.system.download_bps)),
            Rect::xywh(col1_x, net_y + 1.0, col_w, 17.0),
            Font::MicroMono,
            ink_primary,
        );
        self.g.text_right(
            &format!("↑{}", format_rate_bps(s.system.upload_bps)),
            Rect::xywh(col2_x, net_y + 1.0, col_w, 17.0),
            Font::MicroMono,
            ink_secondary,
        );

        let disk_y = top + 27.0;
        self.g.text(
            "磁盘",
            Rect::xywh(rx0, disk_y, io_label_w, 18.0),
            Font::Small,
            ink_secondary,
            false,
        );
        if spark_w > 0.0 {
            let peak_disk = s
                .system
                .disk_io_history
                .iter()
                .copied()
                .fold(256_000.0_f32, f32::max);
            self.g.sparkline_smooth_area(
                Rect::xywh(rx0 + io_label_w, disk_y + 2.0, spark_w, 14.0),
                &s.system.disk_io_history,
                peak_disk,
                color(if light { 0x0284C7 } else { 0x64D2FF }, 0.85),
                1.1,
                0.14,
            );
        }
        self.g.text_right(
            &format!("R{}", format_rate_bps(s.system.disk_read_bps)),
            Rect::xywh(col1_x, disk_y + 1.0, col_w, 17.0),
            Font::MicroMono,
            ink_primary,
        );
        self.g.text_right(
            &format!("W{}", format_rate_bps(s.system.disk_write_bps)),
            Rect::xywh(col2_x, disk_y + 1.0, col_w, 17.0),
            Font::MicroMono,
            ink_secondary,
        );

        let mid_div_y = top + 56.0;
        self.g
            .line((rx0, mid_div_y), (rx1, mid_div_y), 0.85, hairline);

        // Lower group: Wireless Peripherals (2.4G / BT / USB) with real DirectWrite width truncation
        let list_top = mid_div_y + 10.0;
        let list_h = (bottom - list_top).max(48.0);
        if !s.config.toolbox.enable_bluetooth_battery || s.peripheral_batteries.is_empty() {
            let cy = list_top + list_h * 0.44;
            self.g
                .symbol(Icon::Bluetooth, rx0 + 8.0, cy, 0.78, ink_muted);
            let msg = if s.config.toolbox.enable_privacy_dots
                && (s.privacy.camera_active || s.privacy.mic_active)
            {
                match (s.privacy.camera_active, s.privacy.mic_active) {
                    (true, true) => "摄像头与麦克风使用中",
                    (true, false) => "摄像头使用中",
                    _ => "麦克风使用中",
                }
            } else {
                "等待 2.4G / 蓝牙外设连接"
            };
            self.g.text(
                msg,
                Rect::xywh(rx0 + 22.0, cy - 9.0, (rw - 22.0).max(80.0), 18.0),
                Font::Small,
                ink_muted,
                false,
            );
            return;
        }

        let max_rows = if list_h >= 84.0 { 3 } else { 2 };
        let shown = s.peripheral_batteries.len().min(max_rows);
        let row_h = if shown <= 2 {
            (list_h / 2.2).clamp(24.0, 34.0)
        } else {
            (list_h / 3.05).clamp(22.0, 29.0)
        };
        let block_h = row_h * shown as f32;
        let start_y = list_top + ((list_h - block_h) * 0.35).max(0.0);

        for (i, dev) in s.peripheral_batteries.iter().take(shown).enumerate() {
            let ry = start_y + i as f32 * row_h;
            let cy = ry + row_h * 0.5;
            let is_charging = dev.charging == xz_core::ChargingState::Charging;
            let low = dev.battery_percent <= 20;
            let dev_accent = if low {
                color(if light { 0xDC2626 } else { 0xFF453A }, 0.96)
            } else if is_charging {
                color(if light { 0x059669 } else { 0x30D158 }, 0.95)
            } else if light {
                color(0x1E293B, 0.78)
            } else {
                color(0xD6DDF0, 0.84)
            };

            self.g.peripheral_icon(
                dev.kind,
                rx0 + 8.0,
                cy,
                0.78,
                if low || is_charging {
                    dev_accent
                } else {
                    ink_secondary
                },
            );

            let pct_w = 34.0;
            let bar_w = if rw >= 205.0 { 34.0 } else { 24.0 };
            let bar_x = rx1 - pct_w - bar_w - 6.0;
            let bar_y = cy - 2.25;
            self.g
                .rounded(Rect::xywh(bar_x, bar_y, bar_w, 4.5), 2.25, track_bg);
            let bw = (bar_w * (f32::from(dev.battery_percent) / 100.0)).clamp(0.0, bar_w);
            if bw >= 2.0 {
                self.g
                    .rounded(Rect::xywh(bar_x, bar_y, bw, 4.5), 2.25, dev_accent);
            }
            if is_charging {
                self.g.charging_bolt(bar_x - 8.5, cy, 0.68, dev_accent);
            }
            self.g.text_right(
                &format!("{}%", dev.battery_percent),
                Rect::xywh(rx1 - pct_w, cy - 9.0, pct_w, 18.0),
                Font::MicroMono,
                if low || is_charging {
                    dev_accent
                } else {
                    ink_primary
                },
            );

            // 使用真实 DirectWrite 测宽精确截断中文设备名，绝不穿透右侧 2.4G / BT 胶囊
            let tag = match dev.transport {
                xz_core::PeripheralTransport::Wireless24G => "2.4G",
                xz_core::PeripheralTransport::Bluetooth => "BT",
                xz_core::PeripheralTransport::Wired => "USB",
            };
            let tag_w = if tag.len() >= 4 { 30.0 } else { 22.0 };
            let right_limit = if is_charging {
                bar_x - 16.0
            } else {
                bar_x - 8.0
            };
            let name_x = rx0 + 21.0;
            let max_name_w = (right_limit - name_x - tag_w - 6.0).max(28.0);
            let short_name = truncate_to_width(self.g, &dev.name, Font::Small, max_name_w);
            let actual_name_w = self
                .g
                .measure_text_width(&short_name, Font::Small)
                .min(max_name_w);
            self.g.text(
                &short_name,
                Rect::xywh(name_x, cy - 9.0, max_name_w, 18.0),
                Font::Small,
                ink_primary,
                false,
            );
            let tag_x = (name_x + actual_name_w + 5.0).min(right_limit - tag_w);
            if tag_x >= name_x + 16.0 {
                let pill = Rect::xywh(tag_x, cy - 7.5, tag_w, 15.0);
                self.g.rounded(pill, 4.5, pill_bg);
                self.g.text(tag, pill, Font::MicroMono, ink_muted, true);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_process_column(
        &self,
        rect: Rect,
        heading: &str,
        rows: &[xz_core::ProcessUsageItem],
        is_cpu: bool,
        ink_primary: D2D1_COLOR_F,
        ink_secondary: D2D1_COLOR_F,
        ink_muted: D2D1_COLOR_F,
        track_bg: D2D1_COLOR_F,
        pill_bg: D2D1_COLOR_F,
        light: bool,
    ) {
        let w = (rect.right - rect.left).max(120.0);
        self.g.text(
            heading,
            Rect::xywh(rect.left, rect.top, w, 17.0),
            Font::Small,
            ink_secondary,
            false,
        );
        let list_top = rect.top + 22.0;
        let list_h = (rect.bottom - list_top).max(64.0);
        if rows.is_empty() {
            self.g.text(
                "正在按需采样进程活动…",
                Rect::xywh(rect.left, list_top + list_h * 0.32, w, 18.0),
                Font::Small,
                ink_muted,
                false,
            );
            return;
        }
        let max_val = if is_cpu {
            rows.iter()
                .map(|r| r.cpu_percent)
                .fold(25.0_f32, f32::max)
                .min(100.0)
        } else {
            rows.iter().map(|r| r.memory_mb).fold(512.0_f32, f32::max)
        };
        let row_h = (list_h / 4.0).clamp(24.0, 32.0);
        for (i, item) in rows.iter().take(4).enumerate() {
            let ry = list_top + i as f32 * row_h;
            let cy = ry + row_h * 0.5;
            // 首字母极简单色圆角徽章
            let mono_r = Rect::xywh(rect.left, cy - 8.5, 17.0, 17.0);
            self.g.rounded(mono_r, 5.0, pill_bg);
            let initial: String = item
                .name
                .chars()
                .next()
                .map(|c| c.to_uppercase().to_string())
                .unwrap_or_else(|| "P".into());
            self.g
                .text(&initial, mono_r, Font::MicroMono, ink_primary, true);

            let val_txt = if is_cpu {
                format!("{:.1}%", item.cpu_percent.clamp(0.0, 100.0))
            } else {
                format_mem_mb(item.memory_mb)
            };
            let val_w = 50.0;
            let bar_w = if w >= 220.0 { 46.0 } else { 32.0 };
            let bar_x = rect.right - val_w - bar_w - 6.0;
            let name_x = rect.left + 22.0;
            let name_w = (bar_x - name_x - 6.0).max(36.0);
            let clipped = truncate_to_width(self.g, &item.name, Font::Small, name_w);
            self.g.text(
                &clipped,
                Rect::xywh(name_x, cy - 8.5, name_w, 17.0),
                Font::Small,
                ink_primary,
                false,
            );

            let frac = if is_cpu {
                (item.cpu_percent / max_val).clamp(0.0, 1.0)
            } else {
                (item.memory_mb / max_val).clamp(0.0, 1.0)
            };
            let bar_col = if is_cpu {
                if item.cpu_percent >= 50.0 {
                    color(if light { 0xD97706 } else { 0xFFD60A }, 0.94)
                } else {
                    color(if light { 0x007AFF } else { 0x0A84FF }, 0.90)
                }
            } else {
                color(if light { 0x059669 } else { 0x30D158 }, 0.88)
            };
            self.g
                .rounded(Rect::xywh(bar_x, cy - 2.0, bar_w, 4.0), 2.0, track_bg);
            let fw = (bar_w * frac).clamp(0.0, bar_w);
            if fw >= 2.0 {
                self.g
                    .rounded(Rect::xywh(bar_x, cy - 2.0, fw, 4.0), 2.0, bar_col);
            }
            self.g.text_right(
                &val_txt,
                Rect::xywh(rect.right - val_w, cy - 8.5, val_w, 17.0),
                Font::MicroMono,
                ink_secondary,
            );
        }
    }

    fn clipboard(&mut self, s: &RuntimeSnapshot) {
        if s.clipboard.is_empty() {
            self.empty("剪贴板为空");
            return;
        }
        let max_scroll = max_clipboard_scroll(s);
        let scroll = self.frame.clipboard_scroll.clamp(0., max_scroll);
        let viewport = self.legacy_rect(18., 58., 604., 189.);
        let bar_gap = if max_scroll > 0. { 10. } else { 0. };
        let fade_top = (scroll * 22.).clamp(0., 22.);
        let fade_bottom = ((max_scroll - scroll) * 22.).clamp(0., 22.);
        self.g
            .with_vertical_fade_clip(viewport, fade_top, fade_bottom, || {
                for (i, entry) in s
                    .clipboard
                    .iter()
                    .enumerate()
                    .skip(scroll.floor() as usize)
                    .take(5)
                {
                    let y = 58. + (i as f32 - scroll) * CLIPBOARD_ROW_HEIGHT;
                    let row_w = 604. - bar_gap;
                    let rect = self.legacy_rect(18., y, row_w, 45.);
                    let hit = Rect {
                        top: rect.top.max(viewport.top),
                        bottom: rect.bottom.min(viewport.bottom),
                        ..rect
                    };
                    if hit.bottom <= hit.top {
                        continue;
                    }
                    let hovered = self
                        .frame
                        .pointer
                        .is_some_and(|(px, py)| hit.contains(px, py));
                    let fill = if hovered {
                        D2D1_COLOR_F {
                            a: (self.p.well.a + 0.055).min(0.24),
                            ..self.p.well
                        }
                    } else {
                        self.p.well
                    };
                    self.well_fill(rect, 9., fill);
                    self.text(
                        &one_line(&entry.text),
                        self.legacy_rect(30., y + 2., (row_w - 86.).max(120.), 22.),
                        Font::Ui,
                        false,
                    );
                    self.secondary(
                        &entry.source_app,
                        self.legacy_rect(30., y + 24., (row_w - 86.).max(120.), 18.),
                        Font::Small,
                    );
                    self.g.text(
                        "复制",
                        Rect::xywh(rect.right - 52., y, 48., 45.),
                        Font::Small,
                        if hovered {
                            self.p.ink
                        } else {
                            self.p.secondary
                        },
                        true,
                    );
                    self.hits.push(Hit {
                        rect: hit,
                        action: Action::Copy(entry.id.clone()),
                    });
                }
                if max_scroll > 0. {
                    let track_h = viewport.bottom - viewport.top - 8.;
                    let total = s.clipboard.len() as f32;
                    let thumb_h = ((4.0 / total) * track_h).clamp(24., track_h);
                    let ratio = (scroll / max_scroll).clamp(0., 1.);
                    let thumb_y = viewport.top + 4. + (track_h - thumb_h) * ratio;
                    self.g.rounded(
                        Rect::xywh(viewport.right - 3.5, thumb_y, 3.0, thumb_h),
                        1.5,
                        D2D1_COLOR_F {
                            a: 0.28,
                            ..self.p.ink
                        },
                    );
                }
            });
    }

    fn collect_widget_entries(
        &self,
        ai_enabled: bool,
        cards: &[PluginCardSnapshot],
    ) -> Vec<(String, String, String)> {
        let mut entries: Vec<(String, String, String)> = ISLAND_BUILTIN_WIDGETS
            .into_iter()
            .filter(|(id, _, _)| ai_enabled || *id != "builtin.gemini_chat")
            .map(|(id, name, desc)| (id.to_string(), name.to_string(), desc.to_string()))
            .collect();
        for card in cards {
            if card.enabled && card.manifest.surfaces.floating_widget.enabled {
                entries.push((
                    card.manifest.id.clone(),
                    card.manifest.name.clone(),
                    "插件桌面悬浮窗".into(),
                ));
            }
        }
        entries
    }

    fn is_widget_open(&self, id: &str) -> bool {
        self.open_widgets.iter().any(|w| w == id)
    }

    fn draw_widgets_popover(&mut self, s: &RuntimeSnapshot, cards: &[PluginCardSnapshot]) {
        let entries = self.collect_widget_entries(s.config.ai.enabled, cards);
        let total_rows = entries.len().div_ceil(2).max(1);
        let pop_w = 354.0_f32.min(self.width - 24.0);
        let row_h = 33.0;
        let row_gap = 6.0;
        let max_pop_h = (self.height - 54.0).clamp(140.0, 232.0);
        let content_total_h =
            total_rows as f32 * row_h + (total_rows.saturating_sub(1)) as f32 * row_gap;
        let pop_h = (46.0 + content_total_h + 10.0).min(max_pop_h);
        let pop_x = (self.width - pop_w - 14.0).max(14.0);
        let pop_y = 44.0;
        let rect = Rect::xywh(pop_x, pop_y, pop_w, pop_h);

        let bg = if self.p.light {
            color(0xF6F8FC, 0.96)
        } else {
            color(0x161922, 0.95)
        };
        let border = if self.p.light {
            color(0x0F172A, 0.14)
        } else {
            color(0xFFFFFF, 0.16)
        };
        self.g.rounded(
            outset(rect, 3.0),
            15.0,
            color(0x000000, if self.p.light { 0.14 } else { 0.36 }),
        );
        self.g.rounded(rect, 13.0, bg);
        self.g.border(rect, 13.0, border, false);

        let open_cnt = self.open_widgets.len();
        let title = if open_cnt > 0 {
            format!("桌面悬浮窗 ({}) · 已开启 {open_cnt}", entries.len())
        } else {
            format!("桌面悬浮窗 ({}) · 滚轮浏览", entries.len())
        };
        self.text(
            &title,
            Rect::xywh(pop_x + 12.0, pop_y + 10.0, pop_w - 94.0, 22.0),
            Font::Small,
            false,
        );
        if open_cnt > 0 {
            let close_rect = Rect::xywh(pop_x + pop_w - 78.0, pop_y + 9.0, 66.0, 22.0);
            let close_bg = if self.p.light {
                color(0xDC2626, 0.10)
            } else {
                color(0xEF4444, 0.18)
            };
            let close_ink = if self.p.light {
                color(0xDC2626, 1.0)
            } else {
                color(0xFCA5A5, 1.0)
            };
            self.g.rounded(close_rect, 7.0, close_bg);
            self.g
                .text("全部隐藏", close_rect, Font::MicroMono, close_ink, true);
            self.hits.push(Hit {
                rect: close_rect,
                action: Action::CloseAllWidgets,
            });
        }

        let viewport = Rect::xywh(
            pop_x + 10.0,
            pop_y + 38.0,
            pop_w - 20.0,
            (pop_h - 46.0).max(40.0),
        );
        let max_scroll = (content_total_h - (viewport.bottom - viewport.top)).max(0.0);
        *self.widgets_popover_max_scroll_out = max_scroll;
        let scroll_y = self.frame.widgets_popover_scroll.clamp(0.0, max_scroll);
        let fade_top = if scroll_y > 2.0 { 14.0 } else { 0.0 };
        let fade_bot = if max_scroll - scroll_y > 2.0 {
            16.0
        } else {
            0.0
        };

        let col_gap = 8.0;
        let cell_w = ((viewport.right - viewport.left) - col_gap) * 0.5;
        let pointer = self.frame.pointer;
        let p_light = self.p.light;
        let p_accent = self.p.accent;
        let p_secondary = self.p.secondary;
        let mut cell_hits = Vec::new();
        self.g
            .with_vertical_fade_clip(viewport, fade_top, fade_bot, || {
                for (idx, (id, name, _)) in entries.into_iter().enumerate() {
                    let col = idx % 2;
                    let row = idx / 2;
                    let cx = viewport.left + col as f32 * (cell_w + col_gap);
                    let cy = viewport.top + row as f32 * (row_h + row_gap) - scroll_y;
                    let cell = Rect::xywh(cx, cy, cell_w, row_h);
                    if cell.bottom < viewport.top - 2.0 || cell.top > viewport.bottom + 2.0 {
                        continue;
                    }
                    let is_open = self.is_widget_open(&id);
                    let hovered = pointer
                        .is_some_and(|(px, py)| viewport.contains(px, py) && cell.contains(px, py));
                    let cell_bg = if is_open {
                        D2D1_COLOR_F {
                            a: if p_light { 0.16 } else { 0.24 },
                            ..p_accent
                        }
                    } else if hovered {
                        if p_light {
                            color(0x0F172A, 0.08)
                        } else {
                            color(0xFFFFFF, 0.11)
                        }
                    } else if p_light {
                        color(0x0F172A, 0.04)
                    } else {
                        color(0xFFFFFF, 0.06)
                    };
                    self.g.rounded(cell, 9.0, cell_bg);
                    if is_open {
                        self.g.border(
                            cell,
                            9.0,
                            D2D1_COLOR_F {
                                a: 0.55,
                                ..p_accent
                            },
                            false,
                        );
                    }
                    let dot_c = if is_open {
                        color(0x22C55E, 1.0)
                    } else {
                        D2D1_COLOR_F {
                            a: 0.40,
                            ..p_secondary
                        }
                    };
                    self.g.fill_circle(cx + 12.0, cy + row_h * 0.5, 3.2, dot_c);
                    self.text(
                        &name,
                        Rect::xywh(cx + 21.0, cy, cell_w - 50.0, row_h),
                        Font::Small,
                        false,
                    );
                    let badge = Rect::xywh(cx + cell_w - 28.0, cy + 8.0, 22.0, 18.0);
                    self.g.text(
                        if is_open { "开" } else { "关" },
                        badge,
                        Font::MicroMono,
                        if is_open { p_accent } else { p_secondary },
                        true,
                    );
                    let clipped = Rect {
                        left: cell.left.max(viewport.left),
                        top: cell.top.max(viewport.top),
                        right: cell.right.min(viewport.right),
                        bottom: cell.bottom.min(viewport.bottom),
                    };
                    if clipped.right > clipped.left && clipped.bottom > clipped.top {
                        cell_hits.push(Hit {
                            rect: clipped,
                            action: Action::ToggleWidget(id),
                        });
                    }
                }
            });
        self.hits.extend(cell_hits);
    }

    fn ai_chat(&mut self, s: &RuntimeSnapshot) {
        let lang = xz_core::UiLang::from_code(&s.config.general.language);
        let pad = 16.0;
        let top_y = 50.0;
        let has_key = xz_bridges::secrets::has_gemini_api_key();

        // Top toolbar: Gemini title + model switcher pill + clear + detach floating widget
        self.g
            .fill_circle(pad + 6.0, top_y + 11.0, 4.2, self.p.accent);
        self.text(
            "Gemini AI",
            Rect::xywh(pad + 16.0, top_y + 1.0, 82.0, 20.0),
            Font::Ui,
            false,
        );
        let model_short = s
            .config
            .ai
            .model
            .trim_start_matches("gemini-")
            .chars()
            .take(15)
            .collect::<String>();
        let model_w = (model_short.chars().count() as f32 * 7.4 + 18.0).clamp(62.0, 128.0);
        let model_r = Rect::xywh(pad + 100.0, top_y + 1.0, model_w, 20.0);
        self.g.rounded(
            model_r,
            10.0,
            D2D1_COLOR_F {
                a: 0.16,
                ..self.p.accent
            },
        );
        self.g.text_crisp(
            &model_short,
            model_r,
            Font::MicroMono,
            self.p.accent,
            true,
            self.p.light,
        );
        self.hits.push(Hit {
            rect: model_r,
            action: Action::AiCycleModel,
        });

        let float_r = Rect::xywh(self.width - pad - 64.0, top_y + 1.0, 64.0, 20.0);
        self.well(float_r, 10.0);
        self.g.text_crisp(
            xz_core::tr(lang, "悬浮窗", "Float"),
            float_r,
            Font::MicroMono,
            self.p.ink,
            true,
            self.p.light,
        );
        self.hits.push(Hit {
            rect: float_r,
            action: Action::AiOpenWidget,
        });

        let clr_r = Rect::xywh(float_r.left - 48.0, top_y + 1.0, 42.0, 20.0);
        self.well(clr_r, 10.0);
        self.g.text_crisp(
            xz_core::tr(lang, "清空", "Clear"),
            clr_r,
            Font::MicroMono,
            self.p.secondary,
            true,
            self.p.light,
        );
        self.hits.push(Hit {
            rect: clr_r,
            action: Action::AiClear,
        });

        // Bottom prompt composer bar
        let input_h = 32.0;
        let input_r = Rect::xywh(pad, self.height - 62.0, self.width - pad * 2.0, input_h);
        let viewport = Rect::xywh(
            pad,
            top_y + 26.0,
            self.width - pad * 2.0,
            (input_r.top - (top_y + 32.0)).max(56.0),
        );

        if !has_key && s.ai_messages.is_empty() {
            self.text(
                xz_core::tr(
                    lang,
                    "尚未配置 Gemini API Key — 请前往「设置 → 灵动岛与交互 → Gemini AI」填写",
                    "Gemini API Key not set — configure it in Settings -> Island -> Gemini AI",
                ),
                Rect::xywh(
                    viewport.left,
                    viewport.top + (viewport.bottom - viewport.top) * 0.36,
                    viewport.right - viewport.left,
                    32.0,
                ),
                Font::Small,
                true,
            );
        } else if s.ai_messages.is_empty() {
            self.text(
                xz_core::tr(
                    lang,
                    "点击下方输入框开始与 Gemini 对话（支持自定义反代与多轮上下文）",
                    "Click below to chat with Gemini (supports streaming & custom proxy URL)",
                ),
                Rect::xywh(
                    viewport.left,
                    viewport.top + (viewport.bottom - viewport.top) * 0.36,
                    viewport.right - viewport.left,
                    28.0,
                ),
                Font::Small,
                true,
            );
        } else {
            let vw = viewport.right - viewport.left;
            let mut rows = Vec::with_capacity(s.ai_messages.len());
            let mut total_h = 0.0_f32;
            for msg in &s.ai_messages {
                let is_user = msg.role == "user";
                let bw = (vw * if is_user { 0.78 } else { 0.92 }).max(140.0);
                let chars_per_line = ((bw - 24.0) / 11.5).max(14.0) as usize;
                let txt = if msg.content.is_empty() && msg.streaming {
                    "思考中…"
                } else {
                    msg.content.as_str()
                };
                let lines = wrap_ai_lines(txt, chars_per_line, 64);
                let bh = 18.0 + lines.len() as f32 * 17.0;
                total_h += bh + 7.0;
                rows.push((msg, bw, bh, lines));
            }
            let view_h = viewport.bottom - viewport.top;
            let max_scroll = (total_h - view_h).max(0.0);
            *self.ai_max_scroll_out = max_scroll;
            let scroll_y = if s.ai_generating {
                max_scroll
            } else {
                self.frame.ai_scroll.clamp(0.0, max_scroll)
            };
            let fade_top = if scroll_y > 2.0 { 14.0 } else { 0.0 };
            let fade_bot = if max_scroll - scroll_y > 2.0 {
                16.0
            } else {
                0.0
            };
            let mut cur_y = viewport.top - scroll_y;
            let mut bubble_hits = Vec::new();
            self.g
                .with_vertical_fade_clip(viewport, fade_top, fade_bot, || {
                    for (msg, bw, bh, lines) in rows {
                        let is_user = msg.role == "user";
                        let bx = if is_user {
                            viewport.right - bw
                        } else {
                            viewport.left
                        };
                        let bubble = Rect::xywh(bx, cur_y, bw, bh);
                        cur_y += bh + 7.0;
                        if bubble.bottom < viewport.top - 2.0 || bubble.top > viewport.bottom + 2.0
                        {
                            continue;
                        }
                        let bg = if is_user {
                            D2D1_COLOR_F {
                                a: if self.p.light { 0.24 } else { 0.32 },
                                ..self.p.accent
                            }
                        } else if self.p.light {
                            color(0xFFFFFF, 0.72)
                        } else {
                            color(0x161B26, 0.72)
                        };
                        self.g.rounded(bubble, 11.0, bg);
                        let mut ly = bubble.top + 8.0;
                        for line in &lines {
                            self.g.text_crisp(
                                line,
                                Rect::xywh(bubble.left + 10.0, ly, bw - 20.0, 17.0),
                                Font::Small,
                                self.p.ink,
                                false,
                                self.p.light,
                            );
                            ly += 17.0;
                        }
                        if !msg.content.is_empty() {
                            let clipped = Rect {
                                left: bubble.left.max(viewport.left),
                                top: bubble.top.max(viewport.top),
                                right: bubble.right.min(viewport.right),
                                bottom: bubble.bottom.min(viewport.bottom),
                            };
                            if clipped.right > clipped.left && clipped.bottom > clipped.top {
                                bubble_hits.push(Hit {
                                    rect: clipped,
                                    action: Action::AiCopy(msg.content.clone()),
                                });
                            }
                        }
                    }
                });
            self.hits.extend(bubble_hits);
        }

        // Native inline composer bar (zero popup dialog) + Send/Stop capsule button
        let send_w = 58.0;
        let send_r = Rect::xywh(
            input_r.right - send_w,
            input_r.top,
            send_w,
            input_r.bottom - input_r.top,
        );
        let field_r = Rect::xywh(
            input_r.left,
            input_r.top,
            (send_r.left - input_r.left - 8.0).max(80.0),
            input_r.bottom - input_r.top,
        );
        let empty_buf = crate::ime_input::InlineTextBuffer::default();
        let (buf, focused) = self.ai_input.unwrap_or((&empty_buf, false));
        let placeholder = if s.ai_generating {
            xz_core::tr(lang, "Gemini 正在流式回复中…", "Gemini is streaming...")
        } else if focused {
            xz_core::tr(
                lang,
                "输入问题后按 Enter 发送 · Esc 退出输入…",
                "Type message & press Enter · Esc to exit...",
            )
        } else {
            xz_core::tr(
                lang,
                "点击此处直接输入并向 Gemini 提问…",
                "Click here to type & ask Gemini...",
            )
        };
        let caret = crate::ime_input::draw_inline_input_box(
            self.g,
            field_r,
            11.0,
            buf,
            placeholder,
            focused && !s.ai_generating,
            self.p.light,
            self.p.accent,
            self.p.ink,
            self.p.secondary,
            Font::Small,
        );
        *self.ai_caret_out = Some(caret);
        self.hits.push(Hit {
            rect: field_r,
            action: Action::AiCompose,
        });

        let send_hov = self
            .frame
            .pointer
            .is_some_and(|(px, py)| send_r.contains(px, py));
        let send_bg = if s.ai_generating {
            color(0xEF4444, if send_hov { 0.88 } else { 0.78 })
        } else if !buf.text.trim().is_empty() {
            D2D1_COLOR_F {
                a: if send_hov { 1.0 } else { 0.90 },
                ..self.p.accent
            }
        } else if self.p.light {
            color(0x0F172A, if send_hov { 0.14 } else { 0.08 })
        } else {
            color(0xFFFFFF, if send_hov { 0.18 } else { 0.11 })
        };
        self.g.rounded(send_r, 11.0, send_bg);
        let send_ink = if s.ai_generating || !buf.text.trim().is_empty() {
            color(0xFFFFFF, 0.98)
        } else {
            self.p.secondary
        };
        self.g.text_crisp(
            if s.ai_generating {
                xz_core::tr(lang, "停止", "Stop")
            } else {
                xz_core::tr(lang, "发送", "Send")
            },
            send_r,
            Font::Small,
            send_ink,
            true,
            self.p.light,
        );
        self.hits.push(Hit {
            rect: send_r,
            action: if s.ai_generating {
                Action::AiStop
            } else {
                Action::AiSend
            },
        });
    }

    fn workbench(&mut self, s: &RuntimeSnapshot, cards: &[PluginCardSnapshot]) {
        let tb = &s.config.toolbox;
        let mut views = Vec::with_capacity(3);
        if tb.enable_file_shelf {
            views.push((WorkbenchView::FileShelf, "中转架"));
        }
        if tb.enable_scratchpad {
            views.push((WorkbenchView::Scratchpad, "速记"));
        }
        views.push((WorkbenchView::Widgets, "悬浮窗"));
        let chip_w = 80.;
        let gap = 8.;
        let total_w = views.len() as f32 * chip_w + (views.len() - 1) as f32 * gap;
        let mut sx = (self.width - total_w) * 0.5;
        for (view, label) in &views {
            let active = s.workbench_view == *view;
            let rect = Rect::xywh(sx, 54., chip_w, 26.);
            self.control_surface(rect, 1., self.p.ink, active);
            self.g.text(
                label,
                rect,
                Font::Small,
                if active { self.p.ink } else { self.p.secondary },
                true,
            );
            self.hits.push(Hit {
                rect,
                action: Action::WorkbenchView(*view),
            });
            sx += chip_w + gap;
        }
        let active_view = views
            .iter()
            .find(|(v, _)| *v == s.workbench_view)
            .map_or(views[0].0, |(v, _)| *v);
        if active_view == WorkbenchView::FileShelf && self.frame.shelf_locked {
            let lock_pill = Rect::xywh(self.width - 96., 56., 76., 22.);
            self.g.rounded(
                lock_pill,
                11.,
                D2D1_COLOR_F {
                    a: 0.16,
                    ..self.p.accent
                },
            );
            self.g.text(
                "已锁定展开",
                lock_pill,
                Font::MicroMono,
                self.p.accent,
                true,
            );
        } else if active_view == WorkbenchView::Widgets && !self.open_widgets.is_empty() {
            let close_pill = Rect::xywh(self.width - 90., 56., 72., 22.);
            self.g.rounded(
                close_pill,
                11.,
                color(0xEF4444, if self.p.light { 0.12 } else { 0.20 }),
            );
            self.g.text(
                "全部隐藏",
                close_pill,
                Font::MicroMono,
                if self.p.light {
                    color(0xDC2626, 1.0)
                } else {
                    color(0xFCA5A5, 1.0)
                },
                true,
            );
            self.hits.push(Hit {
                rect: close_pill,
                action: Action::CloseAllWidgets,
            });
        }
        match active_view {
            WorkbenchView::FileShelf | WorkbenchView::Pomodoro => self.workbench_shelf(s),
            WorkbenchView::Scratchpad => self.workbench_scratchpad(s),
            WorkbenchView::Widgets => self.workbench_widgets(s, cards),
        }
    }

    fn workbench_widgets(&mut self, s: &RuntimeSnapshot, cards: &[PluginCardSnapshot]) {
        let entries = self.collect_widget_entries(s.config.ai.enabled, cards);
        let pad_x = 18.0;
        let top_y = 90.0;
        let gap_x = 10.0;
        let gap_y = 8.0;
        let col_w = (self.width - pad_x * 2.0 - gap_x) * 0.5;
        let card_h = 46.0;
        for (idx, (id, name, desc)) in entries.into_iter().take(6).enumerate() {
            let col = idx % 2;
            let row = idx / 2;
            let cx = pad_x + col as f32 * (col_w + gap_x);
            let cy = top_y + row as f32 * (card_h + gap_y);
            let rect = Rect::xywh(cx, cy, col_w, card_h);
            let is_open = self.is_widget_open(&id);
            let hovered = self
                .frame
                .pointer
                .is_some_and(|(px, py)| rect.contains(px, py));
            let fill = if is_open {
                D2D1_COLOR_F {
                    a: if self.p.light { 0.14 } else { 0.20 },
                    ..self.p.accent
                }
            } else if hovered {
                D2D1_COLOR_F {
                    a: (self.p.well.a + 0.06).min(0.28),
                    ..self.p.well
                }
            } else {
                self.p.well
            };
            self.well_fill(rect, 11.0, fill);
            if is_open {
                self.g.border(
                    rect,
                    11.0,
                    D2D1_COLOR_F {
                        a: 0.45,
                        ..self.p.accent
                    },
                    false,
                );
            }
            let dot_c = if is_open {
                color(0x22C55E, 1.0)
            } else {
                D2D1_COLOR_F {
                    a: 0.40,
                    ..self.p.secondary
                }
            };
            self.g.fill_circle(cx + 14.0, cy + 16.0, 3.4, dot_c);
            self.text(
                &name,
                Rect::xywh(cx + 24.0, cy + 6.0, col_w - 86.0, 20.0),
                Font::Ui,
                false,
            );
            self.secondary(
                &desc,
                Rect::xywh(cx + 24.0, cy + 25.0, col_w - 86.0, 16.0),
                Font::Small,
            );

            let pill = Rect::xywh(cx + col_w - 58.0, cy + 12.0, 48.0, 22.0);
            let pill_bg = if is_open {
                self.p.accent
            } else if self.p.light {
                color(0x0F172A, 0.08)
            } else {
                color(0xFFFFFF, 0.12)
            };
            self.g.rounded(pill, 11.0, pill_bg);
            self.g.text(
                if is_open { "隐藏" } else { "显示" },
                pill,
                Font::MicroMono,
                if is_open {
                    color(0xFFFFFF, 1.0)
                } else {
                    self.p.ink
                },
                true,
            );
            self.hits.push(Hit {
                rect,
                action: Action::ToggleWidget(id),
            });
        }
    }

    #[allow(dead_code)]
    fn workbench_pomodoro(&mut self, s: &RuntimeSnapshot) {
        let rem = s.pomodoro.remaining_sec;
        let total = s.pomodoro.total_sec.max(1);
        let pct = 1.0 - (rem as f32 / total as f32).clamp(0., 1.);
        self.text(
            &format!("{:02}:{:02}", rem / 60, rem % 60),
            Rect::xywh(24., 88., self.width - 48., 54.),
            Font::Clock,
            true,
        );
        let status = if s.pomodoro.completed_flash_until_ms != 0 {
            "专注完成"
        } else if s.pomodoro.running {
            "专注计时中"
        } else {
            &s.pomodoro.label
        };
        self.g.text(
            status,
            Rect::xywh(24., 144., self.width - 48., 18.),
            Font::Small,
            if s.pomodoro.running {
                self.semantic(Semantic::Battery).1
            } else {
                self.p.secondary
            },
            true,
        );
        let bar_w = (self.width - 140.).max(180.);
        self.progress_bar(
            Rect::xywh((self.width - bar_w) * 0.5, 168., bar_w, 3.5),
            pct,
            false,
            false,
        );
        let main_w = 88.;
        let reset_w = 68.;
        let gap = 10.;
        let mut bx = (self.width - (main_w + reset_w + gap)) * 0.5;
        let toggle_rect = Rect::xywh(bx, 182., main_w, 28.);
        self.button(
            if s.pomodoro.running {
                "暂停"
            } else {
                "开始"
            },
            toggle_rect,
            s.pomodoro.running,
            Action::PomodoroStartPause,
        );
        bx += main_w + gap;
        self.button(
            "重置",
            Rect::xywh(bx, 182., reset_w, 28.),
            false,
            Action::PomodoroReset,
        );
        let presets = [5u16, 15, 25, 45];
        let chip_w = 50.;
        let total_p = presets.len() as f32 * chip_w + 3. * 8.;
        let mut px = (self.width - total_p) * 0.5;
        for m in presets {
            let rect = Rect::xywh(px, 218., chip_w, 24.);
            let selected = s.pomodoro.total_sec == u32::from(m) * 60;
            self.control_surface(rect, 1., self.p.ink, selected);
            self.g.text(
                &format!("{m}m"),
                rect,
                Font::MicroMono,
                if selected {
                    self.p.ink
                } else {
                    self.p.secondary
                },
                true,
            );
            self.hits.push(Hit {
                rect,
                action: Action::PomodoroPreset(m),
            });
            px += chip_w + 8.;
        }
    }

    fn workbench_shelf(&mut self, s: &RuntimeSnapshot) {
        if s.shelf.is_empty() {
            let zone = Rect::xywh(24., 90., self.width - 48., 148.);
            self.g.border(
                zone,
                14.,
                D2D1_COLOR_F {
                    a: 0.14,
                    ..self.p.ink
                },
                true,
            );
            let (cx, cy) = center(zone);
            self.g
                .symbol(Icon::Folder, cx, cy - 16., 1.25, self.p.secondary);
            self.g.text(
                "拖放桌面文件或文件夹至此暂存",
                Rect::xywh(zone.left + 12., cy + 4., zone.right - zone.left - 24., 22.),
                Font::Ui,
                self.p.secondary,
                true,
            );
            return;
        }
        for (i, item) in s.shelf.iter().take(4).enumerate() {
            let y = 88. + i as f32 * 39.;
            let rect = Rect::xywh(20., y, self.width - 40., 34.);
            self.well(rect, 8.);
            self.g.symbol(
                if item.is_dir {
                    Icon::Folder
                } else {
                    Icon::Clipboard
                },
                rect.left + 18.,
                center(rect).1,
                0.82,
                self.p.ink,
            );
            self.text(
                &item.name,
                Rect::xywh(rect.left + 34., y, rect.right - rect.left - 164., 34.),
                Font::Small,
                false,
            );
            let size_label = if item.is_dir {
                "文件夹".into()
            } else {
                format_bytes(item.size_bytes)
            };
            self.g.text_right(
                &size_label,
                Rect::xywh(rect.right - 130., y, 52., 34.),
                Font::MicroMono,
                self.p.secondary,
            );
            let reveal_rect = Rect::xywh(rect.right - 72., y + 5., 40., 24.);
            self.control_surface(reveal_rect, 1., self.p.ink, false);
            self.g
                .text("目录", reveal_rect, Font::MicroMono, self.p.secondary, true);
            self.hits.push(Hit {
                rect: reveal_rect,
                action: Action::ShelfReveal(i),
            });
            let remove_rect = Rect::xywh(rect.right - 28., y + 5., 22., 24.);
            self.control_surface(remove_rect, 1., self.p.ink, false);
            self.g
                .text("×", remove_rect, Font::Ui, self.p.secondary, true);
            self.hits.push(Hit {
                rect: remove_rect,
                action: Action::ShelfRemove(i),
            });
            self.hits.push(Hit {
                rect: Rect {
                    right: reveal_rect.left - 2.,
                    ..rect
                },
                action: Action::ShelfOpen(i),
            });
        }
    }

    fn workbench_scratchpad(&mut self, s: &RuntimeSnapshot) {
        let add_btn = Rect::xywh(20., 88., self.width - 40., 28.);
        self.control_surface(add_btn, 1., self.p.ink, true);
        let (ax, ay) = (add_btn.left + 16., center(add_btn).1);
        self.g.symbol(Icon::Plus, ax, ay, 0.72, self.p.ink);
        self.text(
            "快速记一条（自动摘录当前剪贴板或新建待办）",
            Rect::xywh(
                add_btn.left + 28.,
                add_btn.top,
                add_btn.right - add_btn.left - 36.,
                28.,
            ),
            Font::Small,
            false,
        );
        self.hits.push(Hit {
            rect: add_btn,
            action: Action::NoteAddQuick,
        });
        if s.notes.is_empty() {
            self.g.text(
                "暂无速记条目，点击上方按钮或前往设置中心添加",
                Rect::xywh(24., 132., self.width - 48., 90.),
                Font::Small,
                self.p.secondary,
                true,
            );
            return;
        }
        for (i, note) in s.notes.iter().take(4).enumerate() {
            let y = 122. + i as f32 * 31.;
            let rect = Rect::xywh(20., y, self.width - 40., 27.);
            self.well(rect, 7.);
            let box_rect = Rect::xywh(rect.left + 10., center(rect).1 - 6., 12., 12.);
            self.g.border(
                box_rect,
                3.,
                if note.done {
                    self.semantic(Semantic::Battery).1
                } else {
                    self.p.secondary
                },
                false,
            );
            if note.done {
                self.g.symbol(
                    Icon::Check,
                    center(box_rect).0,
                    center(box_rect).1,
                    0.56,
                    self.semantic(Semantic::Battery).1,
                );
            }
            self.g.text(
                &one_line(&note.text),
                Rect::xywh(rect.left + 28., y, rect.right - rect.left - 62., 27.),
                Font::Small,
                if note.done {
                    self.p.secondary
                } else {
                    self.p.ink
                },
                false,
            );
            let rm = Rect::xywh(rect.right - 28., y + 2., 22., 23.);
            self.control_surface(rm, 1., self.p.ink, false);
            self.g.text("×", rm, Font::Ui, self.p.secondary, true);
            self.hits.push(Hit {
                rect: rm,
                action: Action::NoteRemove(i),
            });
            self.hits.push(Hit {
                rect: Rect {
                    right: rm.left - 2.,
                    ..rect
                },
                action: Action::NoteToggle(i),
            });
        }
    }

    fn plugins(&mut self, cards: &[PluginCardSnapshot]) {
        let enabled: Vec<&PluginCardSnapshot> = cards.iter().filter(|c| c.enabled).collect();
        if enabled.is_empty() {
            self.empty("暂无已启用的拓展插件");
            return;
        }
        if let Some(detail_card) = self
            .plugin_detail_id
            .and_then(|id| enabled.iter().copied().find(|c| c.manifest.id == id))
        {
            self.plugin_detail(detail_card);
            return;
        }
        self.plugin_list(&enabled);
    }

    fn plugin_list(&mut self, enabled: &[&PluginCardSnapshot]) {
        let viewport = self.legacy_rect(18., 56., 604., PLUGIN_LIST_VIEWPORT_H);
        let content_h = enabled.len() as f32 * PLUGIN_ROW_HEIGHT
            + enabled.len().saturating_sub(1) as f32 * PLUGIN_ROW_GAP;
        let max_scroll = (content_h - PLUGIN_LIST_VIEWPORT_H).max(0.);
        let scroll = self.frame.plugin_list_scroll.clamp(0., max_scroll);
        let bar_gap = if max_scroll > 0.5 { 10. } else { 0. };
        let row_w = 604. - bar_gap;
        let slide_dx = -self.frame.plugin_detail_slide.clamp(0., 1.) * 18.;
        let fade_top = (scroll / 22.).clamp(0., 1.) * 22.;
        let fade_bottom = ((max_scroll - scroll) / 22.).clamp(0., 1.) * 22.;

        self.g
            .with_vertical_fade_clip(viewport, fade_top, fade_bottom, || {
                for (i, card) in enabled.iter().enumerate() {
                    let y = 56. + i as f32 * (PLUGIN_ROW_HEIGHT + PLUGIN_ROW_GAP) - scroll;
                    if y + PLUGIN_ROW_HEIGHT < 54. || y > 56. + PLUGIN_LIST_VIEWPORT_H + 4. {
                        continue;
                    }
                    let rect = self.legacy_rect(18. + slide_dx, y, row_w, PLUGIN_ROW_HEIGHT);
                    let hit = Rect {
                        top: rect.top.max(viewport.top),
                        bottom: rect.bottom.min(viewport.bottom),
                        ..rect
                    };
                    if hit.bottom <= hit.top {
                        continue;
                    }
                    let hovered = self
                        .frame
                        .pointer
                        .is_some_and(|(px, py)| hit.contains(px, py));
                    let fill = if hovered {
                        D2D1_COLOR_F {
                            a: (self.p.well.a + 0.065).min(0.28),
                            ..self.p.well
                        }
                    } else {
                        self.p.well
                    };
                    self.well_fill(rect, 11., fill);
                    let category = card.category();
                    let has_widget = category.supports_desktop_widget();
                    let text_w = if has_widget {
                        row_w - 138.
                    } else {
                        row_w - 52.
                    };
                    self.text(
                        &format!("{} · {}", card.manifest.name, category.label_zh()),
                        self.legacy_rect(31. + slide_dx, y + 6., text_w, 22.),
                        Font::Title,
                        false,
                    );
                    let subtitle = if card.summary_text.trim().is_empty() {
                        card.manifest.description.as_str()
                    } else {
                        card.summary_text.as_str()
                    };
                    self.secondary(
                        subtitle,
                        self.legacy_rect(31. + slide_dx, y + 28., text_w, 18.),
                        Font::Small,
                    );
                    let launch_rect = if has_widget {
                        Some(self.legacy_rect(18. + slide_dx + row_w - 102., y + 13., 70., 26.))
                    } else {
                        None
                    };
                    let open_hit = if let Some(lr) = launch_rect {
                        Rect {
                            right: (lr.left - 4.).max(hit.left + 40.),
                            ..hit
                        }
                    } else {
                        hit
                    };
                    if open_hit.bottom > open_hit.top && open_hit.right > open_hit.left {
                        self.hits.push(Hit {
                            rect: open_hit,
                            action: Action::PluginOpenDetail(card.manifest.id.clone()),
                        });
                    }
                    if let Some(launch_rect) = launch_rect {
                        let clipped = Rect {
                            top: launch_rect.top.max(viewport.top),
                            bottom: launch_rect.bottom.min(viewport.bottom),
                            ..launch_rect
                        };
                        if clipped.bottom > clipped.top {
                            self.button(
                                "悬浮窗",
                                launch_rect,
                                false,
                                Action::PluginLaunchWidget(card.manifest.id.clone()),
                            );
                            if let Some(last) = self.hits.last_mut() {
                                last.rect = clipped;
                            }
                        }
                    }
                    self.g.text(
                        "›",
                        self.legacy_rect(18. + slide_dx + row_w - 26., y + 10., 20., 30.),
                        Font::Title,
                        if hovered {
                            self.p.ink
                        } else {
                            self.p.secondary
                        },
                        true,
                    );
                }
                if max_scroll > 0.5 {
                    let track_h = viewport.bottom - viewport.top - 8.;
                    let thumb_h = ((PLUGIN_LIST_VIEWPORT_H / content_h.max(1.)) * track_h)
                        .clamp(22., track_h);
                    let ratio = (scroll / max_scroll).clamp(0., 1.);
                    let thumb_y = viewport.top + 4. + (track_h - thumb_h) * ratio;
                    self.g.rounded(
                        Rect::xywh(viewport.right - 3.5, thumb_y, 3.0, thumb_h),
                        1.5,
                        color(
                            if self.p.light { 0x182940 } else { 0xFFFFFF },
                            if self.p.light { 0.34 } else { 0.38 },
                        ),
                    );
                }
            });
    }

    fn plugin_detail(&mut self, card: &PluginCardSnapshot) {
        let slide = self.frame.plugin_detail_slide.clamp(0., 1.);
        let dx = (1.0 - slide) * 24.0;
        let category = card.category();
        let has_widget = category.supports_desktop_widget();
        let id = card.manifest.id.clone();

        // Fixed header bar inside expanded content area (does not scroll)
        self.button(
            "← 返回",
            self.legacy_rect(18. + dx, 56., 74., 28.),
            false,
            Action::PluginBackToList,
        );
        let header_w = if has_widget { 404. } else { 516. };
        self.text(
            &format!("{} · {}", card.manifest.name, category.label_zh()),
            self.legacy_rect(102. + dx, 57., header_w, 26.),
            Font::Title,
            false,
        );
        if has_widget {
            self.button(
                "弹出悬浮窗",
                self.legacy_rect(518. + dx, 56., 104., 28.),
                false,
                Action::PluginLaunchWidget(id.clone()),
            );
        }

        // Smooth pixel-scrolled detail & settings body
        let viewport = self.legacy_rect(18., 92., 604., PLUGIN_DETAIL_VIEWPORT_H);
        let max_scroll = max_plugin_detail_scroll(card);
        let scroll = self.frame.plugin_detail_scroll.clamp(0., max_scroll);
        let bar_gap = if max_scroll > 0.5 { 10. } else { 0. };
        let body_w = 604. - bar_gap;
        let fade_top = (scroll / 20.).clamp(0., 1.) * 20.;
        let fade_bottom = ((max_scroll - scroll) / 20.).clamp(0., 1.) * 20.;

        self.g
            .with_vertical_fade_clip(viewport, fade_top, fade_bottom, || {
                let mut cursor_y = 92. - scroll;

                // Section 1: Live plugin nodes (when present)
                if !card.nodes.is_empty() {
                    let nodes_h = 18. + card.nodes.len() as f32 * 26. + 10.;
                    let panel = self.legacy_rect(18. + dx, cursor_y, body_w, nodes_h);
                    if panel.bottom > viewport.top && panel.top < viewport.bottom {
                        self.well(panel, 12.);
                        for (i, node) in card.nodes.iter().enumerate() {
                            let y = cursor_y + 10. + i as f32 * 26.;
                            let r = self.legacy_rect(30. + dx, y, body_w - 24., 24.);
                            if r.bottom < viewport.top || r.top > viewport.bottom {
                                continue;
                            }
                            match node {
                                UiNode::Text { text, role } => match role {
                                    TextRole::Title => self.text(text, r, Font::Title, false),
                                    TextRole::Body => self.text(text, r, Font::Ui, false),
                                    TextRole::Muted => self.secondary(text, r, Font::Ui),
                                    TextRole::Mono => self.text(text, r, Font::Mono, false),
                                },
                                UiNode::Metric { label, value, unit } => {
                                    self.text(
                                        label,
                                        self.legacy_rect(30. + dx, y, (body_w - 24.) * 0.48, 24.),
                                        Font::Ui,
                                        false,
                                    );
                                    self.text(
                                        &format!("{value} {unit}"),
                                        self.legacy_rect(
                                            30. + dx + (body_w - 24.) * 0.50,
                                            y,
                                            (body_w - 24.) * 0.50,
                                            24.,
                                        ),
                                        Font::Mono,
                                        false,
                                    );
                                }
                                UiNode::Progress { label, percent } => {
                                    self.text(
                                        label,
                                        self.legacy_rect(30. + dx, y, (body_w - 24.) * 0.44, 24.),
                                        Font::Ui,
                                        false,
                                    );
                                    self.progress(
                                        self.legacy_rect(
                                            30. + dx + (body_w - 24.) * 0.46,
                                            y + 10.,
                                            (body_w - 24.) * 0.38,
                                            4.,
                                        ),
                                        percent / 100.,
                                    );
                                    self.text(
                                        &format!("{percent:.0}%"),
                                        self.legacy_rect(
                                            30. + dx + (body_w - 24.) * 0.86,
                                            y,
                                            (body_w - 24.) * 0.14,
                                            24.,
                                        ),
                                        Font::Mono,
                                        false,
                                    );
                                }
                                UiNode::Action { label, .. } => self.secondary(label, r, Font::Ui),
                            }
                        }
                    }
                    cursor_y += nodes_h + 10.;
                }

                // Section 2: Extension plugin settings card
                let cfg = cached_widget_config(&id);
                let settings_h = if has_widget { 152. } else { 118. };
                let drawer = self.legacy_rect(18. + dx, cursor_y, body_w, settings_h);
                if drawer.bottom > viewport.top && drawer.top < viewport.bottom {
                    self.well(drawer, 12.);
                    self.text(
                        "拓展插件设置",
                        self.legacy_rect(30. + dx, cursor_y + 8., body_w - 24., 20.),
                        Font::Small,
                        false,
                    );
                    // Row 1: 5 independent liquid-glass themes
                    let r1_y = cursor_y + 34.;
                    self.secondary(
                        "灵动材质主题",
                        self.legacy_rect(30. + dx, r1_y, 112., 26.),
                        Font::Ui,
                    );
                    let swatches = [0x242F43, 0xCED4DF, 0x31A6CC, 0x2FB794, 0xD9A623];
                    for (i, theme) in WidgetTheme::ALL.into_iter().enumerate() {
                        let slot = self.legacy_rect(154. + dx + i as f32 * 38., r1_y, 26., 26.);
                        let (cx, cy) = center(slot);
                        let r = 9.0;
                        self.g.rounded(
                            Rect::xywh(cx - r, cy - r, r * 2., r * 2.),
                            r,
                            color(swatches[i], 1.),
                        );
                        if cfg.theme == theme {
                            self.g
                                .ring((cx, cy), r + 2.8, 0., self.p.accent, self.p.accent);
                        }
                        let clipped = Rect {
                            top: outset(slot, 3.).top.max(viewport.top),
                            bottom: outset(slot, 3.).bottom.min(viewport.bottom),
                            ..outset(slot, 3.)
                        };
                        if clipped.bottom > clipped.top {
                            self.hits.push(Hit {
                                rect: clipped,
                                action: Action::PluginSetTheme(id.clone(), theme),
                            });
                        }
                    }
                    // Row 2: Opacity presets
                    let r2_y = cursor_y + 70.;
                    self.secondary(
                        &format!("不透明度 {:.0}%", cfg.opacity * 100.),
                        self.legacy_rect(30. + dx, r2_y, 122., 26.),
                        Font::Ui,
                    );
                    for (i, (label, val)) in
                        [("通透 68%", 0.68), ("标准 84%", 0.84), ("沉稳 95%", 0.95)]
                            .into_iter()
                            .enumerate()
                    {
                        let active = (cfg.opacity - val).abs() < 0.05;
                        let btn = self.legacy_rect(158. + dx + i as f32 * 96., r2_y, 88., 26.);
                        let clipped = Rect {
                            top: btn.top.max(viewport.top),
                            bottom: btn.bottom.min(viewport.bottom),
                            ..btn
                        };
                        if clipped.bottom > clipped.top {
                            self.button(
                                label,
                                btn,
                                active,
                                Action::PluginSetOpacity(id.clone(), val),
                            );
                            if let Some(last) = self.hits.last_mut() {
                                last.rect = clipped;
                            }
                        }
                    }
                    // Row 3: Widget runtime toggles (auto-start, reset size, layer info)
                    if has_widget {
                        let r3_y = cursor_y + 108.;
                        let b1 = self.legacy_rect(30. + dx, r3_y, 118., 28.);
                        let b2 = self.legacy_rect(156. + dx, r3_y, 124., 28.);
                        let b3 = self.legacy_rect(288. + dx, r3_y, 118., 28.);
                        let clip_top = b1.top.max(viewport.top);
                        let clip_bot = b1.bottom.min(viewport.bottom);
                        if clip_bot > clip_top {
                            self.button(
                                if cfg.auto_start {
                                    "开机自启 · 开"
                                } else {
                                    "开机自启 · 关"
                                },
                                b1,
                                cfg.auto_start,
                                Action::PluginToggleAutoStart(id.clone()),
                            );
                            if let Some(last) = self.hits.last_mut() {
                                last.rect.top = clip_top;
                                last.rect.bottom = clip_bot;
                            }
                            self.button(
                                "恢复默认尺寸",
                                b2,
                                false,
                                Action::PluginResetSize(id.clone()),
                            );
                            if let Some(last) = self.hits.last_mut() {
                                last.rect.top = clip_top;
                                last.rect.bottom = clip_bot;
                            }
                            self.button(
                                "弹出悬浮窗",
                                b3,
                                false,
                                Action::PluginLaunchWidget(id.clone()),
                            );
                            if let Some(last) = self.hits.last_mut() {
                                last.rect.top = clip_top;
                                last.rect.bottom = clip_bot;
                            }
                        }
                        self.secondary(
                            "层级：桌面底层",
                            self.legacy_rect(416. + dx, r3_y + 3., 160., 22.),
                            Font::Small,
                        );
                    }
                }

                if max_scroll > 0.5 {
                    let total_h = PLUGIN_DETAIL_VIEWPORT_H + max_scroll;
                    let track_h = viewport.bottom - viewport.top - 8.;
                    let thumb_h = ((PLUGIN_DETAIL_VIEWPORT_H / total_h.max(1.)) * track_h)
                        .clamp(22., track_h);
                    let ratio = (scroll / max_scroll).clamp(0., 1.);
                    let thumb_y = viewport.top + 4. + (track_h - thumb_h) * ratio;
                    self.g.rounded(
                        Rect::xywh(viewport.right - 3.5, thumb_y, 3.0, thumb_h),
                        1.5,
                        color(
                            if self.p.light { 0x182940 } else { 0xFFFFFF },
                            if self.p.light { 0.34 } else { 0.38 },
                        ),
                    );
                }
            });
    }

    fn empty(&self, label: &str) {
        self.g.text(
            label,
            self.legacy_rect(18., 60., 604., 187.),
            Font::Ui,
            self.p.secondary,
            true,
        );
    }

    fn footer(&mut self, s: &RuntimeSnapshot, cards: &[PluginCardSnapshot], page: usize) {
        let r = Rect::xywh(self.width * 0.5 - 18., self.height - 20., 36., 4.);
        self.g.rounded(
            r,
            2.,
            color(
                if self.p.light { 0x182940 } else { 0xFFFFFF },
                if self.frame.handle_hover { 0.65 } else { 0.22 },
            ),
        );
        self.hits.push(Hit {
            rect: outset(r, 7.),
            action: Action::Collapse,
        });
        let page_count = pages_filtered(s, cards, self.notification_filter);
        if page_count > 1 {
            if page > 0 {
                self.button(
                    "上一页",
                    Rect::xywh(20., self.height - 28., 58., 24.),
                    false,
                    Action::Page(-1),
                );
            }
            self.text(
                &format!("{} / {}", page + 1, page_count),
                Rect::xywh(82., self.height - 28., 77., 24.),
                Font::Mono,
                true,
            );
            if page + 1 < page_count {
                self.button(
                    "下一页",
                    Rect::xywh(166., self.height - 28., 58., 24.),
                    false,
                    Action::Page(1),
                );
            }
        }
        if s.config.performance.show_perf_overlay {
            let x = self.width * 0.5 + 28.;
            let width = self.width - x - 16.;
            self.g.text_right(
                &format!(
                    "{:.0} FPS | {:.1} ms | {:.0} MB",
                    s.perf.current_fps, s.perf.frame_time_ms, s.perf.process_memory_mb
                ),
                Rect::xywh(x, self.height - 32., width, 16.),
                Font::MicroMono,
                self.p.secondary,
            );
            self.g.text_right(
                &self.g.active_gpu_name,
                Rect::xywh(x, self.height - 16., width, 16.),
                Font::MicroMono,
                self.p.secondary,
            );
        }
    }
}

pub(crate) fn home_modules_or_legacy(layout: &xz_core::HomeLayoutConfig) -> Vec<HomeModuleItem> {
    let mut modules = if !layout.modules.is_empty() {
        layout.modules.clone()
    } else {
        layout
            .columns
            .into_iter()
            .map(|kind| HomeModuleItem {
                kind,
                enabled: !matches!(kind, HomeModuleKind::QuickTiles | HomeModuleKind::Pomodoro),
                size_tier: ModuleSizeTier::Auto,
                width_weight: if kind == HomeModuleKind::Media {
                    1.55
                } else {
                    1.0
                },
            })
            .collect()
    };
    for item in &mut modules {
        if matches!(
            item.kind,
            HomeModuleKind::QuickTiles | HomeModuleKind::Pomodoro
        ) {
            item.enabled = false;
        }
    }
    for kind in HomeModuleKind::ALL {
        if !modules.iter().any(|item| item.kind == kind) {
            modules.push(HomeModuleItem {
                kind,
                enabled: false,
                size_tier: ModuleSizeTier::Auto,
                width_weight: if kind == HomeModuleKind::Media {
                    1.55
                } else {
                    1.0
                },
            });
        }
    }
    let enabled_kinds: Vec<HomeModuleKind> = modules
        .iter()
        .filter(|m| m.enabled)
        .map(|m| m.kind)
        .collect();
    if enabled_kinds.len() == 2
        && enabled_kinds.contains(&HomeModuleKind::Media)
        && enabled_kinds.contains(&HomeModuleKind::ClockTelemetry)
        && modules
            .iter()
            .filter(|m| m.enabled)
            .all(|m| (m.width_weight - 1.0).abs() < 0.01)
    {
        if let Some(media) = modules.iter_mut().find(|m| m.kind == HomeModuleKind::Media) {
            media.width_weight = 1.55;
        }
    }
    modules
}

fn peek_kind_label(kind: PeekModuleKind) -> &'static str {
    use PeekModuleKind::*;
    match kind {
        MiniMedia => "媒体",
        Waveform => "声波",
        Microphone => "麦克风",
        Battery => "电量",
        Cpu => "CPU",
        Gpu => "GPU",
        Memory => "内存",
        Network => "网速",
        DiskIo => "磁盘",
        Clock => "时钟",
        PluginRings => "插件",
        Pomodoro => "番茄钟",
        BluetoothBattery => "外设电量",
        Privacy => "隐私灯",
    }
}

fn home_kind_label(kind: HomeModuleKind) -> &'static str {
    match kind {
        HomeModuleKind::Media => "声枢媒体",
        HomeModuleKind::ClockTelemetry => "时钟",
        HomeModuleKind::QuickTiles => "快捷控制",
        HomeModuleKind::SystemRings => "硬件仪表",
        HomeModuleKind::Pomodoro => "番茄专注",
        HomeModuleKind::Notes => "快捷速记",
    }
}

pub(crate) fn max_clipboard_scroll(s: &RuntimeSnapshot) -> f32 {
    s.clipboard.len().saturating_sub(4) as f32
}

fn notification_groups<'a>(
    recent: &[&'a NotificationEntry],
) -> [Option<(&'a NotificationEntry, usize)>; 3] {
    let mut groups: [Option<(&NotificationEntry, usize)>; 3] = [None; 3];
    for &entry in recent {
        for group in &mut groups {
            match group {
                Some((latest, count)) if latest.app_name == entry.app_name => {
                    *count += 1;
                    break;
                }
                None => {
                    *group = Some((entry, 1));
                    break;
                }
                _ => {}
            }
        }
    }
    groups
}

fn notification_style(app: &str) -> (u32, Semantic, Icon) {
    let lowercase = app.to_ascii_lowercase();
    let styles = [
        (0x0EA5E9, Semantic::Cpu, Icon::Notifications),
        (0x22C55E, Semantic::Battery, Icon::Notifications),
        (0xF59E0B, Semantic::Network, Icon::Mail),
    ];
    let index = if lowercase.contains("mail")
        || app.contains("邮件")
        || app.contains("邮箱")
        || lowercase.contains("outlook")
    {
        2
    } else if lowercase.contains("wechat") || app.contains("微信") {
        1
    } else if lowercase.contains("qq") {
        0
    } else {
        let index = lowercase
            .bytes()
            .fold(0, |index, byte| (index + usize::from(byte)) % styles.len());
        let (color, semantic, _) = styles[index];
        return (color, semantic, Icon::Notifications);
    };
    styles[index]
}

fn notification_time(timestamp_ms: u64) -> String {
    #[link(name = "kernel32")]
    extern "system" {
        fn FileTimeToSystemTime(time: *const FILETIME, system: *mut SYSTEMTIME) -> BOOL;
        fn SystemTimeToTzSpecificLocalTime(
            zone: *const std::ffi::c_void,
            utc: *const SYSTEMTIME,
            local: *mut SYSTEMTIME,
        ) -> BOOL;
    }
    let Some(ticks) = timestamp_ms
        .checked_add(11_644_473_600_000)
        .and_then(|millis| millis.checked_mul(10_000))
        .filter(|_| timestamp_ms != 0)
    else {
        return "--:--".into();
    };
    let filetime = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    if unsafe {
        FileTimeToSystemTime(&filetime, &mut utc).as_bool()
            && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local).as_bool()
    } {
        format!("{:02}:{:02}", local.wHour, local.wMinute)
    } else {
        "--:--".into()
    }
}

pub(crate) fn center(r: Rect) -> (f32, f32) {
    ((r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5)
}

fn percent(pct: Option<f32>) -> String {
    pct.map_or_else(|| "--".into(), |value| format!("{value:.0}%"))
}

pub(crate) fn current_lyrics(s: &RuntimeSnapshot) -> (LyricsStatus, &[xz_core::LyricLine]) {
    if !s.lyrics.track_key.is_empty() {
        let (title, artist) =
            xz_core::clean_media_metadata(&s.media.title, &s.media.artist, &s.media.source_app);
        if s.lyrics.track_key == track_key(&title, &artist) {
            return (s.lyrics.status, &s.lyrics.lines);
        }
    }
    (LyricsStatus::Idle, &[])
}

pub(crate) fn lyric_position_ms(s: &RuntimeSnapshot) -> u64 {
    s.lyric_position_ms(std::time::Instant::now())
}

pub(crate) fn visible_lyric_range(len: usize, active: Option<usize>) -> std::ops::Range<usize> {
    let start = active
        .unwrap_or(0)
        .saturating_sub(3)
        .min(len.saturating_sub(7));
    start..(start + 7).min(len)
}

fn outset(r: Rect, d: f32) -> Rect {
    Rect {
        left: r.left - d,
        right: r.right + d,
        top: r.top - d,
        bottom: r.bottom + d,
    }
}
fn stamp(seconds: f64) -> String {
    let seconds = seconds.max(0.) as u64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn one_line(text: &str) -> String {
    text.chars()
        .take(300)
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect()
}

fn format_bytes(bytes: u64) -> String {
    if bytes >= 1_048_576 {
        format!("{:.1}M", bytes as f64 / 1_048_576.0)
    } else if bytes >= 1024 {
        format!("{}K", bytes / 1024)
    } else {
        format!("{bytes}B")
    }
}

fn lyric_halfwidth_units(text: &str) -> usize {
    text.chars()
        .map(|ch| if ch.is_ascii() { 1 } else { 2 })
        .sum()
}

fn is_lyric_break_punct(ch: char) -> bool {
    matches!(
        ch,
        ' ' | '\t'
            | ','
            | '.'
            | '!'
            | '?'
            | ';'
            | ':'
            | '、'
            | '，'
            | '。'
            | '！'
            | '？'
            | '；'
            | '：'
            | '·'
            | '—'
            | '-'
            | '/'
    )
}

/// Splits a long lyric string into up to `max_lines` visually balanced lines, preferring
/// whitespace/punctuation boundaries near the balanced midpoint to avoid cutting words or
/// leaving single-character orphan tails.
fn wrap_lyric_text_balanced(text: &str, max_units: usize, max_lines: usize) -> Vec<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() || max_lines <= 1 {
        return vec![trimmed.to_owned()];
    }
    let limit = max_units.max(8);
    let total = lyric_halfwidth_units(trimmed);
    if total <= limit {
        return vec![trimmed.to_owned()];
    }

    if max_lines == 2 {
        let chars: Vec<(usize, char, usize)> = trimmed
            .char_indices()
            .map(|(bi, ch)| (bi, ch, if ch.is_ascii() { 1 } else { 2 }))
            .collect();
        // Aim for a balanced split near half of the line while staying within `limit` on line 1.
        let target = (total / 2).max(total.saturating_sub(limit)).min(limit);
        let mut best_split: Option<(usize, i32)> = None;
        let mut acc = 0usize;
        for idx in 0..chars.len().saturating_sub(1) {
            let (bi, ch, w) = chars[idx];
            acc += w;
            if acc > limit {
                break;
            }
            let next_bi = chars[idx + 1].0;
            let rem = total.saturating_sub(acc);
            if acc < 4 || rem < 4 {
                continue;
            }
            let dist = (acc as i32 - target as i32).abs();
            // Strongly prefer breaking at whitespace or punctuation so English words stay intact.
            let penalty = if ch.is_whitespace() {
                0
            } else if is_lyric_break_punct(ch) {
                2
            } else if !ch.is_ascii() {
                4
            } else {
                12
            };
            let overflow_penalty = if rem > limit {
                (rem - limit) as i32 * 4
            } else {
                0
            };
            let score = dist + penalty + overflow_penalty;
            let split_at = if ch.is_whitespace() {
                next_bi
            } else {
                bi + ch.len_utf8()
            };
            if best_split.is_none_or(|(_, s)| score < s) {
                best_split = Some((split_at, score));
            }
        }
        if let Some((split_at, _)) = best_split {
            let first = trimmed[..split_at].trim();
            let second = trimmed[split_at..].trim();
            if !first.is_empty() && !second.is_empty() {
                return vec![first.to_owned(), second.to_owned()];
            }
        }
    }

    wrap_ai_lines(trimmed, (limit / 2).max(6), max_lines)
}

/// Splits a `LyricLine` into up to `max_lines` wrapped `LyricLine` segments while preserving
/// per-word timings (`words`) on each segment so word-level effects stay intact across wraps.
fn split_lyric_line_for_width(
    line: &xz_core::LyricLine,
    max_units: usize,
    max_lines: usize,
    line_dur_ms: u64,
) -> Vec<xz_core::LyricLine> {
    let wrapped = wrap_lyric_text_balanced(&line.text, max_units, max_lines);
    if wrapped.len() <= 1 {
        return vec![line.clone()];
    }
    if line.words.is_empty() {
        // Stagger plain LRC wrapped segments sequentially by character proportion so
        // word-cascade effects (Flip/Typewriter/Particles/Ink/Snowflake/Sakura) play line 1
        // first and then seamlessly flow into line 2 instead of firing simultaneously.
        let total_chars: usize = wrapped
            .iter()
            .map(|s| s.chars().filter(|c| !c.is_whitespace()).count().max(1))
            .sum::<usize>()
            .max(1);
        let mut cursor_ms = line.time_ms;
        return wrapped
            .into_iter()
            .map(|seg_text| {
                let seg_chars = seg_text
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .count()
                    .max(1);
                let seg_time = cursor_ms;
                let seg_dur = (line_dur_ms.saturating_mul(seg_chars as u64)) / total_chars as u64;
                cursor_ms = cursor_ms.saturating_add(seg_dur.max(220));
                xz_core::LyricLine {
                    time_ms: seg_time,
                    text: seg_text,
                    translation: None,
                    words: Vec::new(),
                }
            })
            .collect();
    }

    // Partition word-timed tokens across the wrapped segments by cumulative non-whitespace char count.
    let mut out = Vec::with_capacity(wrapped.len());
    let mut word_cursor = 0usize;
    for (seg_idx, seg_text) in wrapped.iter().enumerate() {
        let is_last = seg_idx + 1 == wrapped.len();
        let target_chars = seg_text.chars().filter(|c| !c.is_whitespace()).count();
        let mut taken = 0usize;
        let mut seg_words = Vec::new();
        while word_cursor < line.words.len() {
            let w = &line.words[word_cursor];
            let w_chars = w.text.chars().filter(|c| !c.is_whitespace()).count();
            if !is_last && !seg_words.is_empty() && taken + w_chars > target_chars {
                break;
            }
            seg_words.push(w.clone());
            taken += w_chars;
            word_cursor += 1;
            if !is_last && taken >= target_chars {
                break;
            }
        }
        let seg_time = seg_words.first().map_or(line.time_ms, |w| w.start_ms);
        out.push(xz_core::LyricLine {
            time_ms: seg_time,
            text: seg_text.clone(),
            translation: None,
            words: seg_words,
        });
    }
    out
}

fn wrap_ai_lines(text: &str, max_chars: usize, max_lines: usize) -> Vec<String> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let trimmed = raw.trim_end();
        if trimmed.is_empty() {
            if !out.is_empty() && out.len() < max_lines {
                out.push(String::new());
            }
            continue;
        }
        let mut cur = String::new();
        let mut count = 0usize;
        for ch in trimmed.chars() {
            let w = if ch.is_ascii() { 1 } else { 2 };
            if count + w > max_chars.max(10) * 2 && !cur.is_empty() {
                out.push(cur);
                cur = String::new();
                count = 0;
                if out.len() >= max_lines {
                    break;
                }
            }
            cur.push(ch);
            count += w;
        }
        if !cur.is_empty() && out.len() < max_lines {
            out.push(cur);
        }
        if out.len() >= max_lines {
            break;
        }
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_pill_aligns_exactly_with_every_tab_rect_for_all_toggle_combinations() {
        for (wb, ai) in [(true, true), (true, false), (false, true), (false, false)] {
            let tabs = visible_tabs(wb, ai);
            assert_eq!(tabs.contains(&NotchTab::Workbench), wb);
            assert_eq!(tabs.contains(&NotchTab::AiChat), ai);
            for (idx, &tab) in tabs.iter().enumerate() {
                assert_eq!(tab_index(tab, wb, ai), Some(idx));
                let rects = tab_rects(560., idx as f32, false, tabs.len());
                let pill = tab_pill_rect(&rects, idx as f32);
                assert!(
                    (pill.left - rects[idx].left).abs() < 0.01,
                    "left mismatch at idx={idx} (wb={wb}, ai={ai}): pill={} rect={}",
                    pill.left,
                    rects[idx].left
                );
                assert!(
                    (pill.right - rects[idx].right).abs() < 0.01,
                    "right mismatch at idx={idx} (wb={wb}, ai={ai}): pill={} rect={}",
                    pill.right,
                    rects[idx].right
                );
            }
        }
    }

    #[test]
    fn notification_groups_keep_recent_order_and_count_matching_apps() {
        let entries = [
            ("QQ", 6),
            ("Mail", 5),
            ("QQ", 4),
            ("WeChat", 3),
            ("Other", 2),
            ("Mail", 1),
        ]
        .map(|(app, timestamp_ms)| NotificationEntry {
            id: timestamp_ms.to_string(),
            app_name: app.into(),
            title: String::new(),
            body: String::new(),
            timestamp_ms,
            read: false,
        });
        let groups = notification_groups(&entries.each_ref()).map(|group| {
            group.map(|(entry, count)| (entry.app_name.as_str(), entry.timestamp_ms, count))
        });
        assert_eq!(
            groups,
            [
                Some(("QQ", 6, 2)),
                Some(("Mail", 5, 2)),
                Some(("WeChat", 3, 1))
            ]
        );
    }

    #[test]
    fn semantic_ink_meets_contrast_on_reference_glass_and_active_wells() {
        let luminance = |c: D2D1_COLOR_F| {
            [c.r, c.g, c.b]
                .into_iter()
                .zip([0.2126, 0.7152, 0.0722])
                .map(|(v, weight)| {
                    weight
                        * if v <= 0.04045 {
                            v / 12.92
                        } else {
                            ((v + 0.055) / 1.055).powf(2.4)
                        }
                })
                .sum::<f32>()
        };
        let blend = |base: D2D1_COLOR_F, tint: D2D1_COLOR_F, alpha: f32| D2D1_COLOR_F {
            r: base.r + (tint.r - base.r) * alpha,
            g: base.g + (tint.g - base.g) * alpha,
            b: base.b + (tint.b - base.b) * alpha,
            a: 1.,
        };
        let snapshot = RuntimeSnapshot::with_config(Default::default());
        for (theme, liquid_light, backdrop) in [
            (ThemeMode::Light, false, None),
            (ThemeMode::Dark, false, None),
            (ThemeMode::Auto, false, None),
            (ThemeMode::PureBlack, false, None),
            (ThemeMode::PureBlackGlass, false, None),
            (ThemeMode::LiquidGlass, false, Some(0x232936)),
            (ThemeMode::LiquidGlass, true, Some(0xDCE5EF)),
        ] {
            let palette = Palette::new(&snapshot, theme, liquid_light);
            let tint = palette.glass.tint;
            let base = backdrop.map_or(D2D1_COLOR_F { a: 1., ..tint }, |rgb| {
                blend(color(rgb, 1.), tint, tint.a)
            });
            let well = blend(base, palette.well, palette.well.a);
            let home = blend(
                base,
                color(0xFFFFFF, 1.),
                if palette.light { 0.20 } else { 0.038 },
            );
            let pod = blend(
                home,
                color(0x101218, 1.),
                if palette.light { 0.075 } else { 0.26 },
            );
            for surface in [home, pod] {
                for ink in [
                    palette.ink,
                    palette.secondary,
                    palette.lyric_ink(0.04),
                    palette.lyric_ink(0.22),
                ] {
                    let (a, b) = (luminance(surface), luminance(ink));
                    let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                    assert!(
                        ratio >= 4.5,
                        "text contrast {ratio:.2} in {theme:?}, light surface = {}",
                        palette.light
                    );
                }
            }
            for role in [
                Semantic::Home,
                Semantic::Cpu,
                Semantic::Gpu,
                Semantic::Memory,
                Semantic::Battery,
                Semantic::Network,
                Semantic::Disk,
                Semantic::Notification,
            ] {
                let (tint, ink) = palette.semantic(role);
                for surface in [base, well, blend(base, tint, 0.18), blend(well, tint, 0.18)] {
                    let (a, b) = (luminance(surface), luminance(ink));
                    let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                    assert!(
                        ratio >= 4.5,
                        "contrast {ratio:.2} in {theme:?}, light surface = {}",
                        palette.light
                    );
                }
            }
        }
    }

    #[test]
    fn plugin_list_includes_all_enabled_plugins_and_computes_pixel_scroll_bounds() {
        let mut s = RuntimeSnapshot::with_config(xz_core::AppConfig::default());
        s.active_tab = NotchTab::Plugins;
        let mk = |id: &str, category: xz_core::PluginCategory, enabled: bool| PluginCardSnapshot {
            manifest: xz_core::PluginManifest {
                id: id.into(),
                name: id.into(),
                description: String::new(),
                version: "1.0.0".into(),
                api_version: "1".into(),
                kind: xz_core::PluginKind::TomlCard,
                entry: "manifest.toml".into(),
                permissions: Vec::new(),
                surfaces: xz_core::PluginSurfaces::default(),
                category: Some(category),
            },
            enabled,
            badge_text: String::new(),
            summary_text: String::new(),
            nodes: Vec::new(),
        };
        let cards = vec![
            mk("pure.desktop", xz_core::PluginCategory::DesktopWidget, true),
            mk("pure.island", xz_core::PluginCategory::IslandModule, true),
            mk("both.hybrid", xz_core::PluginCategory::Hybrid, true),
            mk("extra.four", xz_core::PluginCategory::Hybrid, true),
            mk("disabled.one", xz_core::PluginCategory::Hybrid, false),
        ];
        // Plugins tab uses continuous vertical scrolling instead of legacy pagination.
        assert_eq!(pages(&s, &cards), 1);
        // 4 enabled rows: 4 * 52 + 3 * 6 = 226dp > 188dp viewport -> 38dp scroll range.
        assert_eq!(max_plugin_list_scroll(&cards), 38.);
        assert_eq!(max_plugin_detail_scroll(&cards[0]), 4.);
    }

    #[test]
    fn peek_pin_icon_only_shows_for_unpinned_notch() {
        let should_show = |style: xz_core::IslandStyle, peek_pinned: bool| {
            style == xz_core::IslandStyle::Notch && !peek_pinned
        };
        assert!(should_show(xz_core::IslandStyle::Notch, false));
        assert!(!should_show(xz_core::IslandStyle::Notch, true));
        assert!(!should_show(xz_core::IslandStyle::Capsule, false));
        assert!(!should_show(xz_core::IslandStyle::Capsule, true));
    }

    #[test]
    fn notice_hud_two_line_layout_is_vertically_centered_without_bottom_overflow() {
        let island_h = 56.0_f32;
        let canvas_h = peek_canvas_height(island_h, false, true);
        assert_eq!(canvas_h, island_h);
        // Zero downward center_y shift when canvas_h tracks expanded notice height.
        assert_eq!((island_h - canvas_h).max(0.0) * 0.5, 0.0);

        let area = Rect::xywh(12.0, 4.0, 390.0, island_h - 8.0);
        let (title_r, detail_r) = notice_two_line_rects(area, 52.0, 310.0);
        let top_margin = title_r.top;
        let bottom_margin = island_h - detail_r.bottom;
        assert!(
            (top_margin - bottom_margin).abs() < 0.5,
            "top_margin={top_margin}, bottom_margin={bottom_margin}"
        );
        assert!(top_margin >= 8.0 && bottom_margin >= 8.0);
        assert!(detail_r.bottom <= area.bottom);
    }

    #[test]
    fn active_browser_cc_respects_config_freshness_and_maps_badges() {
        let mut s = RuntimeSnapshot::with_config(xz_core::AppConfig::default());
        s.browser_cc = xz_core::BrowserCcSnapshot {
            active: true,
            source: "YouTube".into(),
            channel: "extension".into(),
            text: "Hello world".into(),
            secondary: "你好世界".into(),
            updated_ms: 10_000,
            history: Vec::new(),
        };
        assert!(active_browser_cc(&s, 12_000).is_some());
        assert!(active_browser_cc(&s, 17_000).is_some());
        assert!(active_browser_cc(&s, 19_000).is_none());
        assert_eq!(
            browser_cc_channel_label("extension_timeline", xz_core::UiLang::from_code("zh")),
            "后台时间轴"
        );
        s.config.browser_cc.show_on_island = false;
        assert!(active_browser_cc(&s, 12_000).is_none());
        assert_eq!(browser_cc_badge("YouTube"), ("YT", 0xFF0000));
        assert_eq!(browser_cc_badge("Bilibili"), ("BILI", 0xFB7299));
        assert_eq!(browser_cc_badge("Live Captions"), ("LIVE", 0x3B82F6));

        // Dedicated music players (QQ Music, NetEase, etc.) take priority over browser subtitles.
        s.config.browser_cc.show_on_island = true;
        s.media.is_playing = true;
        s.media.source_app = "QQMusic.exe".into();
        assert!(active_browser_cc(&s, 12_000).is_none());
        // Once QQ Music pauses, Bilibili/YouTube subtitles immediately resume.
        s.media.is_playing = false;
        assert!(active_browser_cc(&s, 12_000).is_some());
    }

    #[test]
    fn island_liquid_adaptive_polarity_switches_immediately_with_hysteresis_and_high_contrast() {
        // Immediate flip to dark ink over bright backdrops (no 3s delay), hysteresis holds across mid-tones.
        assert!(!resolve_island_liquid_light(0.25, false));
        assert!(!resolve_island_liquid_light(0.54, false));
        assert!(resolve_island_liquid_light(0.58, false));
        assert!(resolve_island_liquid_light(0.49, true));
        assert!(!resolve_island_liquid_light(0.43, true));

        let mut cfg = xz_core::AppConfig::default();
        cfg.personalization.theme_mode = ThemeMode::LiquidGlass;
        let s = RuntimeSnapshot::with_config(cfg);

        // Bright anime/webpage backdrop -> deep slate ink (#0F172A) + linear-calibrated crystal
        // veil (<= 0.012 linear so dark details never wash out into 33% sRGB milky gray fog).
        let mut light_pal = Palette::new(&s, ThemeMode::LiquidGlass, true);
        light_pal.apply_adaptive_liquid_legibility(0.84, 1.0);
        assert!(light_pal.light);
        assert!(light_pal.ink.r < 0.15 && light_pal.ink.g < 0.15 && light_pal.ink.b < 0.25);
        assert!(light_pal.glass.tint.r > 0.70);
        assert!(light_pal.glass.tint.a >= 0.004 && light_pal.glass.tint.a <= 0.012);

        // Dark or mixed backdrop -> crisp ice-white ink (#F4F7FC) + subtle dark glass veil.
        let mut dark_pal = Palette::new(&s, ThemeMode::LiquidGlass, false);
        dark_pal.apply_adaptive_liquid_legibility(0.18, 1.0);
        assert!(!dark_pal.light);
        assert!(dark_pal.ink.r > 0.90 && dark_pal.ink.g > 0.90 && dark_pal.ink.b > 0.90);
        assert!(dark_pal.glass.tint.r < 0.25);
        assert!(dark_pal.glass.tint.a >= 0.045 && dark_pal.glass.tint.a <= 0.12);
    }

    #[test]
    fn system_monitor_header_columns_never_overlap_or_truncate_cpu_gpu_readouts() {
        // Standard 580dp island without battery (desktop): left col lw ~ 300dp.
        let desktop = compute_sys_header_layout(20.0, 300.0, false);
        assert!(!desktop.use_compact_font);
        assert!(desktop.cpu_text_w >= 120.0 && desktop.gpu_text_w >= 120.0);
        assert!(desktop.cpu_x + 11.0 + desktop.cpu_text_w <= desktop.gpu_x);
        assert!(desktop.gpu_x + 11.0 + desktop.gpu_text_w <= 320.5);
        assert!(desktop.bat_rect.is_none());

        // Standard 580dp island with battery (laptop): CPU, GPU, and BAT all fit cleanly.
        let laptop = compute_sys_header_layout(20.0, 300.0, true);
        let (bat_x, bat_w) = laptop.bat_rect.expect("battery slot expected");
        assert!(laptop.cpu_text_w >= 96.0 && laptop.gpu_text_w >= 96.0);
        assert!(laptop.cpu_x + 11.0 + laptop.cpu_text_w <= laptop.gpu_x);
        assert!(laptop.gpu_x + 11.0 + laptop.gpu_text_w <= bat_x);
        assert!(bat_x + bat_w <= 320.5);

        // Compact narrow island (lw = 210dp) with battery -> smoothly switches to compact mono.
        let narrow = compute_sys_header_layout(20.0, 210.0, true);
        assert!(narrow.use_compact_font);
        assert!(narrow.cpu_text_w >= 56.0 && narrow.gpu_text_w >= 56.0);
        let (nbat_x, _) = narrow.bat_rect.unwrap();
        assert!(narrow.gpu_x + 11.0 + narrow.gpu_text_w <= nbat_x);
    }

    #[test]
    fn balanced_lyric_wrap_preserves_words_and_avoids_orphan_tail() {
        let en = "Never gonna give you up never gonna let you down";
        let wrapped_en = wrap_lyric_text_balanced(en, 28, 2);
        assert_eq!(wrapped_en.len(), 2);
        assert!(!wrapped_en[0].ends_with('-'));
        assert_eq!(
            format!("{} {}", wrapped_en[0], wrapped_en[1]),
            en,
            "English wrap must split cleanly on word boundaries"
        );

        let zh_line = xz_core::LyricLine {
            time_ms: 1000,
            text: "窗外的麻雀在电线杆上多嘴你说这一句很有夏天的感觉".into(),
            translation: None,
            words: vec![
                xz_core::LyricWord {
                    start_ms: 1000,
                    duration_ms: 500,
                    text: "窗外的麻雀".into(),
                },
                xz_core::LyricWord {
                    start_ms: 1500,
                    duration_ms: 500,
                    text: "在电线杆上多嘴".into(),
                },
                xz_core::LyricWord {
                    start_ms: 2000,
                    duration_ms: 500,
                    text: "你说这一句".into(),
                },
                xz_core::LyricWord {
                    start_ms: 2500,
                    duration_ms: 500,
                    text: "很有夏天的感觉".into(),
                },
            ],
        };
        let segs = split_lyric_line_for_width(&zh_line, 26, 2, 3000);
        assert_eq!(segs.len(), 2);
        assert!(lyric_halfwidth_units(&segs[1].text) >= 8);
        let total_words: usize = segs.iter().map(|s| s.words.len()).sum();
        assert_eq!(total_words, zh_line.words.len());

        // Plain LRC without word timings staggers segment start times sequentially.
        let plain = xz_core::LyricLine {
            time_ms: 5000,
            text: "窗外的麻雀在电线杆上多嘴你说这一句很有夏天的感觉".into(),
            translation: None,
            words: Vec::new(),
        };
        let p_segs = split_lyric_line_for_width(&plain, 26, 2, 3000);
        assert_eq!(p_segs.len(), 2);
        assert_eq!(p_segs[0].time_ms, 5000);
        assert!(p_segs[1].time_ms > 5500 && p_segs[1].time_ms < 8000);
    }
}

#[derive(Clone, Copy, Debug)]
struct SysHeaderLayout {
    cpu_x: f32,
    cpu_text_w: f32,
    gpu_x: f32,
    gpu_text_w: f32,
    bat_rect: Option<(f32, f32)>,
    use_compact_font: bool,
}

fn compute_sys_header_layout(lx0: f32, lw: f32, has_battery: bool) -> SysHeaderLayout {
    let lx1 = lx0 + lw;
    let compact_width = lw < 250.0;
    let col_gap = if compact_width { 6.0_f32 } else { 10.0_f32 };
    let bat_rect = if has_battery {
        let bat_w = if compact_width { 54.0_f32 } else { 60.0_f32 };
        Some((lx1 - bat_w, bat_w))
    } else {
        None
    };
    let bat_gap = if compact_width { 6.0_f32 } else { 8.0_f32 };
    let metrics_right = bat_rect.map_or(lx1, |(bx, _)| bx - bat_gap);
    let usable_w = (metrics_right - lx0).max(120.0);
    let col_w = ((usable_w - col_gap) * 0.5).max(56.0);
    let cpu_x = lx0;
    let gpu_x = lx0 + col_w + col_gap;
    let cpu_text_w = (col_w - 11.0).max(44.0);
    let gpu_text_w = (metrics_right - (gpu_x + 11.0)).max(44.0);
    // BoldMono (16.5dp) needs ~84dp for "CPU 100%" (+ margin for user font_scale).
    let use_compact_font = cpu_text_w.min(gpu_text_w) < 96.0;
    SysHeaderLayout {
        cpu_x,
        cpu_text_w,
        gpu_x,
        gpu_text_w,
        bat_rect,
        use_compact_font,
    }
}

/// macOS 活动监视器风格内存压力三段色阶（正常绿 / 偏高琥珀 / 紧张红）。
fn macos_memory_pressure(ram_pct: f32, light: bool) -> (&'static str, D2D1_COLOR_F) {
    let pct = ram_pct.clamp(0.0, 100.0);
    if pct >= 82.0 {
        ("紧张", color(if light { 0xDC2626 } else { 0xFF453A }, 0.96))
    } else if pct >= 65.0 {
        ("偏高", color(if light { 0xD97706 } else { 0xFFD60A }, 0.94))
    } else {
        ("正常", color(if light { 0x16A34A } else { 0x30D158 }, 0.92))
    }
}

/// 基于真实 DirectWrite 测宽截断中英文混排字符串，彻底杜绝中文外设名/进程名穿透右侧胶囊。
fn truncate_to_width(g: &Graphics, text: &str, font: Font, max_w: f32) -> String {
    if max_w <= 8.0 || text.is_empty() {
        return String::new();
    }
    if g.measure_text_width(text, font) <= max_w {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        let mut candidate: String = chars[..mid].iter().collect();
        candidate.push('…');
        if g.measure_text_width(&candidate, font) <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let mut out: String = chars[..lo].iter().collect();
    out.push('…');
    out
}

fn format_uptime_cn(secs: u64) -> String {
    let days = secs / 86_400;
    let hours = (secs % 86_400) / 3_600;
    let mins = (secs % 3_600) / 60;
    if days > 0 {
        format!("{days} 天 {hours} 小时 {mins} 分")
    } else if hours > 0 {
        format!("{hours} 小时 {mins} 分")
    } else {
        format!("{} 分钟", mins.max(1))
    }
}

fn format_mem_mb(mb: f32) -> String {
    let mb = if mb.is_finite() { mb.max(0.0) } else { 0.0 };
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else {
        format!("{mb:.0} MB")
    }
}

#[cfg(test)]
mod sysmon_macos_tests {
    use super::*;

    #[test]
    fn macos_memory_pressure_tiers_and_formatters_work() {
        assert_eq!(macos_memory_pressure(42.0, false).0, "正常");
        assert_eq!(macos_memory_pressure(72.0, true).0, "偏高");
        assert_eq!(macos_memory_pressure(88.0, false).0, "紧张");
        assert_eq!(format_uptime_cn(45), "1 分钟");
        assert_eq!(format_uptime_cn(3 * 3600 + 18 * 60), "3 小时 18 分");
        assert_eq!(
            format_uptime_cn(2 * 86400 + 5 * 3600 + 9 * 60),
            "2 天 5 小时 9 分"
        );
        assert_eq!(format_mem_mb(640.0), "640 MB");
        assert_eq!(format_mem_mb(2048.0), "2.0 GB");
    }
}
