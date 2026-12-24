use crate::config::{AppConfig, IslandStyle, PersonalizationConfig};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NotchState {
    Dormant,
    HoverPeek,
    ExpandedPanel,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NotchTab {
    Home,
    Notifications,
    System,
    Clipboard,
    Plugins,
    Workbench,
    AiChat,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WorkbenchView {
    Pomodoro,
    #[default]
    FileShelf,
    Scratchpad,
    Widgets,
}

#[derive(Clone, Debug, Default, Eq, Hash, PartialEq)]
pub struct PomodoroState {
    pub running: bool,
    pub total_sec: u32,
    pub remaining_sec: u32,
    pub label: String,
    pub completed_flash_until_ms: u64,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ShelfItem {
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    pub size_bytes: u64,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct QuickNote {
    pub id: String,
    pub text: String,
    pub done: bool,
    pub created_ms: u64,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum HudKind {
    #[default]
    Volume,
    Brightness,
    Otp,
    Notice,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TransientHud {
    pub kind: HudKind,
    pub value: f32,
    pub label: String,
    pub detail: String,
    pub expires_at_ms: u64,
    pub verify_url: Option<String>,
    pub total_duration_ms: u64,
    pub notice_id: Option<String>,
    pub app_name: String,
}

#[derive(Clone, Debug, Default, Eq, Hash, PartialEq)]
pub struct PrivacyStatus {
    pub camera_active: bool,
    pub mic_active: bool,
    pub camera_app: String,
    pub mic_app: String,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct BluetoothBatteryInfo {
    pub name: String,
    pub battery_percent: u8,
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PeripheralTransport {
    Wireless24G,
    #[default]
    Bluetooth,
    Wired,
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PeripheralKind {
    Mouse,
    Keyboard,
    Headset,
    Controller,
    #[default]
    Other,
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ChargingState {
    #[default]
    Unknown,
    Discharging,
    Charging,
    Full,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub struct PeripheralBatteryInfo {
    pub id: String,
    pub name: String,
    pub brand: String,
    pub transport: PeripheralTransport,
    pub kind: PeripheralKind,
    pub battery_percent: u8,
    pub charging: ChargingState,
}

pub fn unix_time_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn detect_otp_code(text: &str) -> Option<String> {
    const KEYWORDS: &[&str] = &[
        "验证码",
        "动态码",
        "校验码",
        "动态口令",
        "安全码",
        "otp",
        "otp code",
        "one-time code",
        "one-time password",
        "one time password",
        "verification code",
        "auth code",
        "authentication code",
        "security code",
        "passcode",
    ];
    let lower = text.to_ascii_lowercase();
    let mut best = None;
    for keyword in KEYWORDS {
        for (start, _) in lower.match_indices(keyword) {
            let end = start + keyword.len();
            if lower[..start]
                .chars()
                .next_back()
                .is_some_and(otp_token_char)
                || lower[end..].starts_with(otp_token_char)
            {
                continue;
            }
            let prefix = &lower[..start];
            let suffix = &lower[end..];
            let token_prefix = prefix
                .rsplit(char::is_whitespace)
                .next()
                .unwrap_or_default();
            if token_prefix.contains("://") || token_prefix.starts_with("www.") {
                continue;
            }
            for (edge, reverse) in [(end, false), (start, true)] {
                let adjacent = if reverse {
                    otp_before(prefix)
                } else {
                    otp_after(suffix)
                };
                let Some((offset, code)) = adjacent else {
                    continue;
                };
                let index = if reverse { offset } else { edge + offset };
                if !valid_otp_token(code, &text[..index], &text[index + code.len()..]) {
                    continue;
                }
                let distance = if reverse {
                    edge - index - code.len()
                } else {
                    offset
                };
                if best.is_none_or(|(existing, _)| distance < existing) {
                    best = Some((distance, &text[index..index + code.len()]));
                }
            }
        }
    }
    best.map(|(_, code)| code.to_owned())
}

fn otp_token_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '-'
}

fn otp_separator(ch: char) -> bool {
    ch.is_whitespace() || ":：=【】[]()（）\"“”'".contains(ch)
}

fn otp_after(text: &str) -> Option<(usize, &str)> {
    let mut rest = text.trim_start_matches(otp_separator);
    for separator in ["is", "为", "是"] {
        if let Some(value) = rest.strip_prefix(separator) {
            if separator == "is" && !value.starts_with(otp_separator) {
                continue;
            }
            rest = value.trim_start_matches(otp_separator);
            break;
        }
    }
    let end = rest.find(|ch| !otp_token_char(ch)).unwrap_or(rest.len());
    (end > 0).then_some((text.len() - rest.len(), &rest[..end]))
}

fn otp_before(text: &str) -> Option<(usize, &str)> {
    let mut rest = text.trim_end_matches(otp_separator);
    for separator in [
        " is your",
        " is the",
        " is",
        " 是您的",
        "是您的",
        "是",
        "为",
    ] {
        if let Some(value) = rest.strip_suffix(separator) {
            rest = value.trim_end_matches(otp_separator);
            break;
        }
    }
    let start = rest.rfind(|ch| !otp_token_char(ch)).map_or(0, |i| {
        i + rest[i..].chars().next().map_or(0, char::len_utf8)
    });
    (start < rest.len()).then_some((start, &rest[start..]))
}

fn valid_otp_token(code: &str, before: &str, after: &str) -> bool {
    let digits = code.bytes().filter(u8::is_ascii_digit).count();
    let letters = code.bytes().filter(u8::is_ascii_alphabetic).count();
    let token_len = digits + letters;
    if !(4..=8).contains(&token_len)
        || digits == 0
        || code.ends_with('-')
        || code.starts_with('-')
        || code.len() - token_len > 1
    {
        return false;
    }
    if before.ends_with(['/', '.', '+', '@', '_'])
        || after.starts_with(['/', '@', '_'])
        || after
            .strip_prefix('.')
            .is_some_and(|s| s.starts_with(|c: char| c.is_ascii_alphanumeric()))
    {
        return false;
    }
    if letters == 0 {
        let follows_digits = after
            .trim_start_matches([' ', '\t', '.', '(', ')'])
            .starts_with(|ch: char| ch.is_ascii_digit());
        let precedes_digits = before
            .trim_end_matches([' ', '\t', '.', '(', ')'])
            .ends_with(|ch: char| ch.is_ascii_digit());
        if code.contains('-')
            || follows_digits
            || precedes_digits
            || after.starts_with(['年', '月', '日'])
            || code
                .parse::<u16>()
                .is_ok_and(|year| (1900..=2099).contains(&year))
        {
            return false;
        }
    }
    true
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HoverCycleView {
    Media,
    System,
    Clipboard,
    Notifications,
}

impl HoverCycleView {
    pub fn next(self) -> Self {
        match self {
            Self::Media => Self::System,
            Self::System => Self::Clipboard,
            Self::Clipboard => Self::Notifications,
            Self::Notifications => Self::Media,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Media => Self::Notifications,
            Self::System => Self::Media,
            Self::Clipboard => Self::System,
            Self::Notifications => Self::Clipboard,
        }
    }
}

#[derive(Clone, Debug, Default, Hash)]
pub struct QuickToggles {
    pub hover_expand: bool,
    pub click_through: bool,
    pub muted: bool,
    pub focus_mode: bool,
    pub pinned: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MediaSnapshot {
    pub is_playing: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub source_app: String,
    pub duration_sec: f64,
    pub position_sec: f64,
    pub thumbnail_bytes: std::sync::Arc<[u8]>,
    pub artwork_hash: u64,
}

impl Default for MediaSnapshot {
    fn default() -> Self {
        Self {
            is_playing: false,
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            source_app: String::new(),
            duration_sec: 0.0,
            position_sec: 0.0,
            thumbnail_bytes: std::sync::Arc::from([]),
            artwork_hash: 0,
        }
    }
}

/// Fast 64-bit FNV-1a hash for artwork bytes deduplication and cache keying.
pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

#[derive(Clone, Debug, Default, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(default)]
pub struct BrowserCcHistoryLine {
    pub text: String,
    pub secondary: String,
    pub timestamp_ms: u64,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(default)]
pub struct BrowserCcSnapshot {
    pub active: bool,
    /// e.g. `"Bilibili"` / `"YouTube"` / `"Live Captions"` / `""`
    pub source: String,
    /// e.g. `"extension"` / `"uia"` / `"live_captions"`
    pub channel: String,
    pub text: String,
    pub secondary: String,
    pub updated_ms: u64,
    /// Recent deduplicated captions (newest last, capped at 6) for expanded island history view.
    pub history: Vec<BrowserCcHistoryLine>,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(default)]
pub struct AiChatMessage {
    pub id: String,
    /// `"user"` or `"model"`
    pub role: String,
    pub content: String,
    pub timestamp_ms: u64,
    #[serde(skip)]
    pub streaming: bool,
    #[serde(skip)]
    pub error: Option<String>,
}

/// Timing data for a live SMTC position sample. Kept alongside the runtime's
/// platform state so existing renderer snapshot literals remain source-compatible.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MediaPositionSample {
    pub position_sampled_at: Option<std::time::Instant>,
    pub playback_rate: f64,
}

impl Default for MediaPositionSample {
    fn default() -> Self {
        Self {
            position_sampled_at: None,
            playback_rate: 1.0,
        }
    }
}

/// Subtle baseline lead applied to SMTC lyric timestamps to compensate for
/// player timeline reporting latency, WASAPI audio buffer, and lyric entrance transitions.
/// Kept separate from `interpolated_position_ms` so media scrub progress stays exact.
pub const LYRIC_SYNC_BASELINE_LEAD_MS: i32 = 160;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum MediaSourceTier {
    /// Browser video/streaming players (Bilibili, YouTube, Chrome/Edge/Firefox, etc.)
    BrowserVideo = 0,
    /// General local media players or unrecognized SMTC sources
    OtherMedia = 1,
    /// Dedicated music players (QQ Music, NetEase Cloud Music, Apple Music, Spotify, etc.)
    DedicatedMusic = 2,
}

/// Classifies an SMTC `source_app` / AUMID into priority tiers so dedicated music players
/// take precedence over background browser video tabs on the Dynamic Island.
const MUSIC_PLAYER_NAMES: &[&str] = &[
    "qqmusic",
    "cloudmusic",
    "netease",
    "kugou",
    "kuwo",
    "qishui",
    "soda",
    "spotify",
    "applemusic",
    "apple.music",
    "itunes",
    "lx-music",
    "yesplaymusic",
    "musicbee",
    "foobar2000",
    "aimp",
    "tidal",
    "deezer",
    "zunemusic",
    "groove",
    "audirvana",
    "roon",
    "cider",
    "listen1",
    "saltplayer",
    "qq音乐",
    "网易云",
    "酷狗",
    "酷我",
    "汽水音乐",
];

const BROWSER_VIDEO_HINTS: &[&str] = &[
    "chrome",
    "msedge",
    "firefox",
    "mozilla",
    "brave",
    "opera",
    "vivaldi",
    "360se",
    "360chrome",
    "quark",
    "centbrowser",
    "waterfox",
    "floorp",
    "librewolf",
    "zen.exe",
    "bilibili",
    "youtube",
];

const VIDEO_PLAYER_HINTS: &[&str] = &[
    "potplayer",
    "vlc",
    "mpv",
    "movies",
    "video",
    "mpc-hc",
    "mpc-be",
    "iina",
    "kodi",
];

fn looks_like_firefox_hex_aumid(lower: &str) -> bool {
    // Firefox 在 Windows SMTC 下常暴露为 16 位十六进制哈希（例如 308046B0AF4A39CB）
    let token = lower.rsplit(['\\', '/', '!']).next().unwrap_or(lower);
    token.len() == 16
        && token.bytes().all(|b| b.is_ascii_hexdigit())
        && token.bytes().any(|b| b.is_ascii_digit())
        && token.bytes().any(|b| matches!(b, b'a'..=b'f'))
}

pub fn classify_media_source(source_app: &str) -> MediaSourceTier {
    let lower = source_app.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return MediaSourceTier::OtherMedia;
    }
    let is_arc_browser = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|part| part == "arc");
    if is_arc_browser
        || looks_like_firefox_hex_aumid(&lower)
        || BROWSER_VIDEO_HINTS.iter().any(|hint| lower.contains(hint))
    {
        return MediaSourceTier::BrowserVideo;
    }
    if VIDEO_PLAYER_HINTS.iter().any(|hint| lower.contains(hint)) {
        return MediaSourceTier::OtherMedia;
    }
    if lower.contains("music") || MUSIC_PLAYER_NAMES.iter().any(|hint| lower.contains(hint)) {
        return MediaSourceTier::DedicatedMusic;
    }
    MediaSourceTier::OtherMedia
}

pub fn is_dedicated_music_source(source_app: &str) -> bool {
    classify_media_source(source_app) == MediaSourceTier::DedicatedMusic
}

impl MediaPositionSample {
    pub fn interpolated_position_ms(
        self,
        media: &MediaSnapshot,
        now: std::time::Instant,
        offset_ms: i32,
    ) -> u64 {
        let mut position = media.position_sec;
        if media.is_playing && self.playback_rate.is_finite() {
            if let Some(sampled_at) = self.position_sampled_at {
                position +=
                    now.saturating_duration_since(sampled_at).as_secs_f64() * self.playback_rate;
            }
        }
        let mut milliseconds = (position * 1000.0 + f64::from(offset_ms)).max(0.0);
        if media.duration_sec.is_finite() && media.duration_sec > 0.0 {
            milliseconds = milliseconds.min(media.duration_sec * 1000.0);
        }
        milliseconds as u64
    }
}

#[test]
fn phase_a_position_interpolates_and_clamps() {
    use std::time::{Duration, Instant};
    let now = Instant::now();
    let timing = MediaPositionSample {
        position_sampled_at: Some(now),
        playback_rate: 1.5,
    };
    let mut media = MediaSnapshot {
        is_playing: true,
        position_sec: 5.0,
        duration_sec: 10.0,
        ..MediaSnapshot::default()
    };
    assert_eq!(
        timing.interpolated_position_ms(&media, now + Duration::from_secs(2), -1000),
        7000
    );
    assert_eq!(
        timing.interpolated_position_ms(&media, now + Duration::from_secs(10), 0),
        10000
    );
    media.is_playing = false;
    assert_eq!(
        timing.interpolated_position_ms(&media, now + Duration::from_secs(2), 0),
        5000
    );
}

#[test]
fn lyric_position_applies_baseline_lead_and_user_offset() {
    use std::time::{Duration, Instant};
    let now = Instant::now();
    let mut snap = RuntimeSnapshot::empty(AppConfig::default());
    snap.media.is_playing = true;
    snap.media.position_sec = 10.0;
    snap.media.duration_sec = 60.0;
    snap.system.media_position = MediaPositionSample {
        position_sampled_at: Some(now),
        playback_rate: 1.0,
    };
    assert_eq!(
        snap.lyric_position_ms(now + Duration::from_millis(500)),
        10_500 + LYRIC_SYNC_BASELINE_LEAD_MS as u64
    );
    snap.config.personalization.lyric_offset_ms = -50;
    assert_eq!(
        snap.lyric_position_ms(now + Duration::from_millis(500)),
        10_500 + (LYRIC_SYNC_BASELINE_LEAD_MS - 50) as u64
    );
}

#[test]
fn media_source_priority_ranks_dedicated_music_above_browsers() {
    assert_eq!(
        classify_media_source("QQMusic.exe"),
        MediaSourceTier::DedicatedMusic
    );
    assert_eq!(
        classify_media_source("cloudmusic.exe"),
        MediaSourceTier::DedicatedMusic
    );
    assert_eq!(
        classify_media_source("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"),
        MediaSourceTier::DedicatedMusic
    );
    assert_eq!(
        classify_media_source("msedge.exe"),
        MediaSourceTier::BrowserVideo
    );
    assert_eq!(
        classify_media_source("Chrome"),
        MediaSourceTier::BrowserVideo
    );
    assert!(classify_media_source("QQMusic.exe") > classify_media_source("chrome.exe"));
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct LyricWord {
    pub start_ms: u64,
    pub duration_ms: u64,
    pub text: String,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct LyricLine {
    pub time_ms: u64,
    pub text: String,
    pub translation: Option<String>,
    pub words: Vec<LyricWord>,
}

impl LyricLine {
    pub fn has_word_timings(&self) -> bool {
        !self.words.is_empty()
    }

    /// Computes fractional character progress `[0.0, 1.0]` along `self.words` at `position_ms`,
    /// returning `None` when this line has no word-level timestamps.
    pub fn word_progress_ratio(&self, position_ms: u64) -> Option<f32> {
        if self.words.is_empty() {
            return None;
        }
        let total_units: usize = self
            .words
            .iter()
            .map(|w| w.text.encode_utf16().count())
            .sum();
        if total_units == 0 {
            return None;
        }
        let mut sung = 0.0_f32;
        for w in &self.words {
            let units = w.text.encode_utf16().count() as f32;
            if position_ms < w.start_ms {
                break;
            }
            let dur = w.duration_ms.max(1);
            let end_ms = w.start_ms.saturating_add(dur);
            if position_ms >= end_ms {
                sung += units;
            } else {
                let frac =
                    (position_ms.saturating_sub(w.start_ms) as f32 / dur as f32).clamp(0.0, 1.0);
                sung += units * frac;
                break;
            }
        }
        Some((sung / total_units as f32).clamp(0.0, 1.0))
    }
}

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub enum LyricsStatus {
    #[default]
    Idle,
    Loading,
    Synced,
    Instrumental,
    Unavailable,
}

#[derive(Clone, Debug, Default, Hash, PartialEq, Eq)]
pub struct LyricsSnapshot {
    pub track_key: String,
    pub status: LyricsStatus,
    pub lines: Vec<LyricLine>,
    /// User offset already baked into `lines` by `xz-bridges::lyrics` so the renderer
    /// can apply only the unbaked delta + `LYRIC_SYNC_BASELINE_LEAD_MS` without double-shifting.
    pub applied_offset_ms: i32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProcessUsageItem {
    pub name: String,
    pub cpu_percent: f32,
    pub memory_mb: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SystemSnapshot {
    pub media_position: MediaPositionSample,
    pub lan_sms_status: LanSmsStatus,
    pub imap_status: ImapStatus,
    pub phone_channel_health: PhoneChannelHealth,
    pub notification_details:
        std::sync::Arc<std::collections::BTreeMap<String, NotificationDetails>>,
    pub cpu_percent: f32,
    pub cpu_freq_ghz: f32,
    pub cpu_logical_cores: u16,
    pub uptime_secs: u64,
    pub process_count: u32,
    pub gpu_percent: Option<f32>,
    pub gpu_vram_used_gb: f32,
    pub gpu_vram_total_gb: f32,
    pub gpu_vram_percent: Option<f32>,
    pub memory_used_gb: f32,
    pub memory_total_gb: f32,
    pub memory_available_gb: f32,
    pub memory_percent: f32,
    pub download_mbps: f32,
    pub upload_mbps: f32,
    pub download_bps: f32,
    pub upload_bps: f32,
    pub disk_read_bps: f32,
    pub disk_write_bps: f32,
    pub battery_percent: Option<u8>,
    pub battery_charging: bool,
    pub mic_muted: bool,
    pub mic_active: bool,
    pub volume_percent: u8,
    pub muted: bool,
    /// 与后台 1Hz 采集严格同拍的 32 点趋势历史（消除渲染层 650ms 采样错拍）
    pub cpu_history: [f32; 32],
    pub gpu_history: [f32; 32],
    pub net_down_history: [f32; 32],
    pub disk_io_history: [f32; 32],
    pub history_seeded: bool,
    /// 按需采集的 Top 4 进程占用排行（仅在展开系统监控「进程排行」视图时更新）
    pub top_cpu_processes: Vec<ProcessUsageItem>,
    pub top_mem_processes: Vec<ProcessUsageItem>,
}

#[derive(Clone, Debug, Hash, PartialEq)]
pub struct NotificationEntry {
    pub id: String,
    pub app_name: String,
    pub title: String,
    pub body: String,
    pub timestamp_ms: u64,
    pub read: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NotificationChannel {
    SystemToast,
    UiaPopup,
    ImapEmail,
    LanSms,
    BtSms,
    RelaySms,
    #[default]
    Internal,
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum ActivePhoneChannel {
    #[default]
    None,
    CompanionApp,
    PhoneLink,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PhoneChannelHealth {
    pub active_primary: ActivePhoneChannel,
    pub companion_online: bool,
    pub companion_latency_ms: Option<u32>,
    pub phone_link_online: bool,
    pub phone_link_latency_ms: Option<u32>,
    pub last_checked_ms: u64,
    pub deduplicated_count: u64,
    pub failover_active: bool,
}

#[derive(Clone, Debug, Default, Eq, Hash, PartialEq)]
pub struct NotificationDetails {
    pub otp_code: Option<String>,
    pub verify_url: Option<String>,
    pub channel: NotificationChannel,
    pub raw_source: String,
    pub from_phone_link: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NotificationItem {
    pub entry: NotificationEntry,
    pub otp_code: Option<String>,
    pub verify_url: Option<String>,
    pub channel: NotificationChannel,
    pub raw_source: String,
    pub from_phone_link: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LanSmsStatus {
    pub running: bool,
    pub bind_url: String,
    pub received_count: u64,
    pub last_error: Option<String>,
    pub bt_running: bool,
    pub bt_error: Option<String>,
    pub relay_running: bool,
    pub relay_error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImapStatus {
    pub connected: bool,
    pub last_checked: Option<String>,
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct ClipboardEntry {
    pub id: String,
    pub text: String,
    pub source_app: String,
    pub timestamp_ms: u64,
}

#[derive(Clone, Debug, Default)]
pub struct PerfTelemetry {
    pub current_fps: f32,
    pub frame_time_ms: f32,
    pub process_memory_mb: f32,
    pub sleeping: bool,
}

#[derive(Clone, Debug)]
pub struct SpringChannel {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
}

impl SpringChannel {
    pub fn new(initial: f32) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
        }
    }

    fn safe_dt(dt_sec: f32) -> f32 {
        if dt_sec.is_finite() {
            dt_sec.clamp(0.001, 0.05)
        } else {
            0.016
        }
    }

    pub fn step(&mut self, dt_sec: f32, stiffness: f32, damping: f32) -> bool {
        let dt = Self::safe_dt(dt_sec);
        self.integrate(dt, stiffness, damping);
        self.settle(0.15, 0.35)
    }

    pub fn step_tuned(&mut self, dt_sec: f32, stiffness: f32, damping_ratio: f32) -> bool {
        self.integrate_tuned(dt_sec, stiffness, damping_ratio);
        self.settle(0.08, 0.25)
    }

    fn integrate_tuned(&mut self, dt_sec: f32, stiffness: f32, damping_ratio: f32) {
        let dt = Self::safe_dt(dt_sec);
        let n = (dt * 240.0).ceil().clamp(1.0, 16.0) as u32;
        let h = dt / n as f32;
        let c = 2.0 * damping_ratio * stiffness.sqrt();
        for _ in 0..n {
            self.integrate(h, stiffness, c);
        }
    }

    fn integrate(&mut self, dt: f32, stiffness: f32, damping: f32) {
        let disp = self.value - self.target;
        let accel = -stiffness * disp - damping * self.velocity;
        self.velocity += accel * dt;
        self.value += self.velocity * dt;
    }

    fn settle(&mut self, distance: f32, speed: f32) -> bool {
        if (self.value - self.target).abs() >= distance || self.velocity.abs() >= speed {
            true
        } else {
            self.value = self.target;
            self.velocity = 0.0;
            false
        }
    }

    pub fn is_moving(&self) -> bool {
        (self.value - self.target).abs() >= 0.08 || self.velocity.abs() >= 0.25
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NotchGeometry {
    pub width: f32,
    pub height: f32,
    pub ear_radius: f32,
    pub bottom_radius: f32,
    pub top_offset: f32,
    pub top_radius: f32,
    pub detach: f32,
}

#[derive(Clone, Debug)]
pub struct NotchAnimator {
    pub width: SpringChannel,
    pub height: SpringChannel,
    pub ear_radius: SpringChannel,
    pub bottom_radius: SpringChannel,
    pub content_opacity: SpringChannel,
    pub detach: SpringChannel,
    pub pull_y: SpringChannel,
    pub tilt_x: SpringChannel,
    pub press_recoil: SpringChannel,
    pub content_offset_y: SpringChannel,
    pub pulse: SpringChannel,
    base_width: f32,
    target_state: NotchState,
}

impl NotchAnimator {
    pub fn new(p: &PersonalizationConfig) -> Self {
        let mut animator = Self {
            width: SpringChannel::new(p.island_width),
            height: SpringChannel::new(p.dormant_height),
            ear_radius: SpringChannel::new((p.ear_radius * 0.55).clamp(5.0, 14.0)),
            bottom_radius: SpringChannel::new(p.dormant_height),
            content_opacity: SpringChannel::new(0.0),
            detach: SpringChannel::new(0.0),
            pull_y: SpringChannel::new(0.0),
            tilt_x: SpringChannel::new(0.0),
            press_recoil: SpringChannel::new(0.0),
            content_offset_y: SpringChannel::new(-6.0),
            pulse: SpringChannel::new(0.0),
            base_width: p.island_width,
            target_state: NotchState::Dormant,
        };
        animator.set_target(NotchState::Dormant, p);
        for channel in [
            &mut animator.height,
            &mut animator.ear_radius,
            &mut animator.bottom_radius,
            &mut animator.content_opacity,
            &mut animator.content_offset_y,
            &mut animator.detach,
        ] {
            channel.value = channel.target;
        }
        animator
    }

    pub fn set_target(&mut self, state: NotchState, p: &PersonalizationConfig) {
        self.target_state = state;
        // 仅当用户配置基准宽度 island_width 实际改变时即时同步；常规每帧调用仅更新 target，不打断 HUD/字幕临时撑宽弹簧
        if (p.island_width - self.base_width).abs() > 0.01 {
            self.base_width = p.island_width;
            self.width = SpringChannel::new(p.island_width);
        } else {
            self.width.target = p.island_width;
        }
        let capsule = p.island_style == IslandStyle::Capsule;
        self.detach.target = if capsule { 1.0 } else { 0.0 };
        let (height, ear, bottom, opacity, offset) = match state {
            NotchState::Dormant if capsule => {
                let height = p.hover_height.clamp(34.0, 44.0);
                (height, 0.0, (height * 0.5).clamp(16.0, 22.0), 1.0, 0.0)
            }
            NotchState::Dormant => (
                p.dormant_height,
                (p.ear_radius * 0.55).clamp(5.0, 14.0),
                p.dormant_height,
                0.0,
                -6.0,
            ),
            NotchState::HoverPeek => (
                p.hover_height,
                (p.ear_radius * 0.85).clamp(8.0, 20.0),
                (p.hover_height * 0.48).clamp(14.0, 22.0),
                1.0,
                0.0,
            ),
            NotchState::ExpandedPanel => {
                (p.expanded_height, p.ear_radius, p.bottom_radius, 1.0, 0.0)
            }
        };
        self.height.target = height;
        self.ear_radius.target = if capsule { 0.0 } else { ear };
        self.bottom_radius.target = bottom;
        self.content_opacity.target = opacity;
        self.content_offset_y.target = offset;
    }

    pub fn set_cursor_pull(&mut self, pull_y: f32, tilt_x: f32) {
        self.pull_y.target = pull_y.clamp(0.0, 4.0);
        self.tilt_x.target = tilt_x.clamp(-1.0, 1.0);
    }

    pub fn trigger_press_recoil(&mut self) {
        self.press_recoil.velocity = 92.0;
    }

    pub fn trigger_pulse(&mut self) {
        self.pulse.value = 1.0;
        self.pulse.velocity = 2.4;
    }

    pub fn step(&mut self, dt_sec: f32) -> bool {
        let channels = [
            (&mut self.width, 400.0, 0.78),
            (&mut self.height, 420.0, 0.72),
            (&mut self.bottom_radius, 330.0, 0.78),
            (&mut self.ear_radius, 360.0, 0.80),
            (&mut self.content_opacity, 440.0, 0.92),
            (&mut self.content_offset_y, 400.0, 0.78),
        ];
        let mut moving = false;
        for (channel, stiffness, ratio) in channels {
            let (stiffness, ratio) = if self.target_state == NotchState::Dormant {
                (480.0, 0.88)
            } else {
                (stiffness, ratio)
            };
            moving |= channel.step_tuned(dt_sec, stiffness, ratio);
        }
        moving |= self.pull_y.step_tuned(dt_sec, 260.0, 0.78);
        moving |= self.tilt_x.step_tuned(dt_sec, 240.0, 0.82);
        moving |= self.press_recoil.step_tuned(dt_sec, 460.0, 0.62);
        moving |= self.pulse.step_tuned(dt_sec, 340.0, 0.74);
        self.detach.integrate_tuned(dt_sec, 320.0, 0.68);
        moving |= self.detach.settle(0.002, 0.02);
        moving
    }

    pub fn is_animating(&self) -> bool {
        (self.detach.value - self.detach.target).abs() >= 0.002
            || self.detach.velocity.abs() >= 0.02
            || [
                &self.width,
                &self.height,
                &self.ear_radius,
                &self.bottom_radius,
                &self.content_opacity,
                &self.pull_y,
                &self.tilt_x,
                &self.press_recoil,
                &self.content_offset_y,
                &self.pulse,
            ]
            .into_iter()
            .any(SpringChannel::is_moving)
    }

    pub fn current(&self) -> NotchGeometry {
        let detach = self.detach.value;
        let ear_compression = 1.0 - 0.18 * (detach / 0.55).clamp(0.0, 1.0);
        NotchGeometry {
            width: self.width.value.max(40.0),
            height: self.height.value.max(4.0),
            ear_radius: self.ear_radius.value.max(0.0) * ear_compression,
            bottom_radius: self.bottom_radius.value.max(4.0),
            top_offset: (detach * 10.0).clamp(0.0, 18.0),
            top_radius: self.bottom_radius.value * detach.clamp(0.0, 1.0),
            detach,
        }
    }
}

#[derive(Clone, Debug, Default, Hash, PartialEq, Eq)]
pub struct MediaSessionSummary {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub source_app: String,
    pub is_playing: bool,
}

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub enum AudioDeviceKind {
    #[default]
    Speaker,
    Headphones,
    Bluetooth,
    Display,
}

#[derive(Clone, Debug, Default, Hash, PartialEq, Eq)]
pub struct AudioOutputDevice {
    pub id: String,
    pub name: String,
    pub kind: AudioDeviceKind,
    pub is_default: bool,
}

#[derive(Clone, Debug)]
pub struct RuntimeSnapshot {
    pub config: AppConfig,
    pub state: NotchState,
    pub active_tab: NotchTab,
    pub hover_view: HoverCycleView,
    pub toggles: QuickToggles,
    pub fullscreen_active: bool,
    pub on_battery: bool,
    pub monitor_refresh_hz: u32,
    pub media: MediaSnapshot,
    pub media_sessions: Vec<MediaSessionSummary>,
    pub active_media_session: usize,
    pub audio_outputs: Vec<AudioOutputDevice>,
    pub audio_peak: f32,
    pub audio_spectrum: [f32; 6],
    pub audio_spectrum_active: bool,
    pub sleep_timer_remaining_sec: Option<u32>,
    pub lyrics: LyricsSnapshot,
    pub browser_cc: BrowserCcSnapshot,
    pub ai_messages: Vec<AiChatMessage>,
    pub ai_generating: bool,
    pub system: SystemSnapshot,
    pub wallpaper_palette: WallpaperPalette,
    pub notifications: Vec<NotificationEntry>,
    pub clipboard: Vec<ClipboardEntry>,
    pub workbench_view: WorkbenchView,
    pub pomodoro: PomodoroState,
    pub shelf: Vec<ShelfItem>,
    pub notes: Vec<QuickNote>,
    pub hud: Option<TransientHud>,
    pub privacy: PrivacyStatus,
    pub bluetooth_devices: Vec<BluetoothBatteryInfo>,
    pub peripheral_batteries: Vec<PeripheralBatteryInfo>,
    pub display_brightness: Option<u8>,
    pub perf: PerfTelemetry,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct WallpaperPalette {
    pub source_rgb: u32,
    pub brand_dark_rgb: u32,
    pub brand_light_rgb: u32,
    pub tint_dark_rgb: u32,
    pub tint_light_rgb: u32,
    pub wallpaper_stamp: u64,
}

impl Default for WallpaperPalette {
    fn default() -> Self {
        Self {
            source_rgb: 0x1D9BF0,
            brand_dark_rgb: 0x99CBFF,
            brand_light_rgb: 0x00629D,
            tint_dark_rgb: 0x1E2530,
            tint_light_rgb: 0xDDE5ED,
            wallpaper_stamp: 0,
        }
    }
}

impl Default for RuntimeSnapshot {
    fn default() -> Self {
        Self::empty(AppConfig::default())
    }
}

impl RuntimeSnapshot {
    pub fn lan_sms_status(&self) -> &LanSmsStatus {
        &self.system.lan_sms_status
    }

    pub fn imap_status(&self) -> &ImapStatus {
        &self.system.imap_status
    }

    pub fn notification_item(&self, id: &str) -> Option<NotificationItem> {
        let entry = self
            .notifications
            .iter()
            .find(|entry| entry.id == id)?
            .clone();
        let details = self
            .system
            .notification_details
            .get(id)
            .cloned()
            .unwrap_or_default();
        Some(NotificationItem {
            entry,
            otp_code: details.otp_code,
            verify_url: details.verify_url,
            channel: details.channel,
            raw_source: details.raw_source,
            from_phone_link: details.from_phone_link,
        })
    }

    pub fn remove_notification(&mut self, id: &str) -> bool {
        let before = self.notifications.len();
        self.notifications.retain(|entry| entry.id != id);
        if self.notifications.len() != before {
            std::sync::Arc::make_mut(&mut self.system.notification_details).remove(id);
            true
        } else {
            false
        }
    }

    pub fn to_shared_notifications(&self, revision: u64) -> crate::SharedNotificationStore {
        let items = self
            .notifications
            .iter()
            .filter_map(|entry| self.notification_item(&entry.id))
            .map(|item| crate::SharedNotificationRecord::from_item(&item))
            .collect();
        crate::SharedNotificationStore { revision, items }
    }

    pub fn sync_from_shared_notifications(&mut self, store: &crate::SharedNotificationStore) {
        self.notifications.clear();
        let details = std::sync::Arc::make_mut(&mut self.system.notification_details);
        details.clear();
        for rec in &store.items {
            let (entry, detail) = rec.to_entry_and_details();
            details.insert(entry.id.clone(), detail);
            self.notifications.push(entry);
        }
    }

    pub fn mark_notification_read(&mut self, id: &str) -> bool {
        self.notifications
            .iter_mut()
            .find(|entry| entry.id == id)
            .is_some_and(|entry| !std::mem::replace(&mut entry.read, true))
    }

    pub fn mark_all_notifications_read(&mut self) -> usize {
        let mut changed = 0;
        for entry in &mut self.notifications {
            if !entry.read {
                entry.read = true;
                changed += 1;
            }
        }
        changed
    }

    pub fn clear_all_notifications(&mut self) -> usize {
        let count = self.notifications.len();
        self.notifications.clear();
        std::sync::Arc::make_mut(&mut self.system.notification_details).clear();
        count
    }

    pub fn interpolated_position_ms(&self, now: std::time::Instant, offset_ms: i32) -> u64 {
        self.system
            .media_position
            .interpolated_position_ms(&self.media, now, offset_ms)
    }

    /// Lyric-synchronized playback timestamp combining the subtle baseline lead compensation
    /// (`LYRIC_SYNC_BASELINE_LEAD_MS`) with any unbaked user offset delta (avoiding double-shifting
    /// once `xz-bridges::lyrics` has applied `lyric_offset_ms` into `lyrics.lines`).
    pub fn lyric_position_ms(&self, now: std::time::Instant) -> u64 {
        let pending_delta = self
            .config
            .personalization
            .lyric_offset_ms
            .saturating_sub(self.lyrics.applied_offset_ms);
        let total_offset = pending_delta.saturating_add(LYRIC_SYNC_BASELINE_LEAD_MS);
        self.interpolated_position_ms(now, total_offset)
    }

    pub fn with_config(config: AppConfig) -> Self {
        Self {
            shelf: crate::load_shelf(),
            notes: crate::load_notes(),
            ..Self::empty(config)
        }
    }

    fn empty(config: AppConfig) -> Self {
        let duration = u32::from(config.toolbox.pomodoro_default_minutes.clamp(1, 180)) * 60;
        Self {
            config,
            state: NotchState::Dormant,
            active_tab: NotchTab::Home,
            hover_view: HoverCycleView::Media,
            toggles: QuickToggles {
                hover_expand: true,
                click_through: true,
                muted: false,
                focus_mode: false,
                pinned: false,
            },
            fullscreen_active: false,
            on_battery: false,
            monitor_refresh_hz: 120,
            media: MediaSnapshot::default(),
            media_sessions: Vec::new(),
            active_media_session: 0,
            audio_outputs: Vec::new(),
            audio_peak: 0.0,
            audio_spectrum: [0.0; 6],
            audio_spectrum_active: false,
            sleep_timer_remaining_sec: None,
            lyrics: LyricsSnapshot::default(),
            browser_cc: BrowserCcSnapshot::default(),
            ai_messages: Vec::new(),
            ai_generating: false,
            system: SystemSnapshot {
                cpu_percent: 0.0,
                memory_used_gb: 0.0,
                memory_total_gb: 16.0,
                download_mbps: 0.0,
                upload_mbps: 0.0,
                volume_percent: 50,
                muted: false,
                ..SystemSnapshot::default()
            },
            wallpaper_palette: WallpaperPalette::default(),
            notifications: Vec::new(),
            clipboard: Vec::new(),
            workbench_view: WorkbenchView::default(),
            pomodoro: PomodoroState {
                total_sec: duration,
                remaining_sec: duration,
                label: "专注".into(),
                ..PomodoroState::default()
            },
            shelf: Vec::new(),
            notes: Vec::new(),
            hud: None,
            privacy: PrivacyStatus::default(),
            bluetooth_devices: Vec::new(),
            peripheral_batteries: Vec::new(),
            display_brightness: None,
            perf: PerfTelemetry::default(),
        }
    }

    pub fn has_live_activity(&self, now_ms: u64) -> bool {
        self.media.is_playing
            || self
                .hud
                .as_ref()
                .is_some_and(|hud| hud.expires_at_ms > now_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notification(id: &str, read: bool) -> NotificationEntry {
        NotificationEntry {
            id: id.into(),
            app_name: String::new(),
            title: String::new(),
            body: String::new(),
            timestamp_ms: 0,
            read,
        }
    }

    #[test]
    fn mark_notification_read_only_changes_the_requested_unread_entry() {
        let mut snapshot = RuntimeSnapshot {
            notifications: vec![notification("first", false), notification("second", false)],
            ..RuntimeSnapshot::default()
        };

        assert!(snapshot.mark_notification_read("second"));
        assert!(!snapshot.mark_notification_read("second"));
        assert!(!snapshot.mark_notification_read("missing"));
        assert!(!snapshot.notifications[0].read);
        assert!(snapshot.notifications[1].read);
    }

    #[test]
    fn mark_all_notifications_read_counts_only_unread_entries() {
        let mut snapshot = RuntimeSnapshot {
            notifications: vec![
                notification("first", false),
                notification("second", true),
                notification("third", false),
            ],
            ..RuntimeSnapshot::default()
        };

        assert_eq!(snapshot.mark_all_notifications_read(), 2);
        assert!(snapshot.notifications.iter().all(|entry| entry.read));
        assert_eq!(snapshot.mark_all_notifications_read(), 0);
    }

    #[test]
    fn clear_all_notifications_clears_details_without_affecting_other_snapshots() {
        let mut snapshot = RuntimeSnapshot {
            notifications: vec![notification("first", true), notification("second", false)],
            ..RuntimeSnapshot::default()
        };
        std::sync::Arc::make_mut(&mut snapshot.system.notification_details)
            .insert("first".into(), NotificationDetails::default());
        let previous_details = snapshot.system.notification_details.clone();

        assert_eq!(snapshot.clear_all_notifications(), 2);
        assert!(snapshot.notifications.is_empty());
        assert!(snapshot.system.notification_details.is_empty());
        assert_eq!(snapshot.clear_all_notifications(), 0);
        assert!(previous_details.contains_key("first"));
    }

    #[test]
    fn wallpaper_palette_defaults_to_liuli_blue() {
        let palette = WallpaperPalette::default();
        assert_eq!(palette.source_rgb, 0x1D9BF0);
        assert_eq!(palette.brand_dark_rgb, 0x99CBFF);
        assert_eq!(palette.brand_light_rgb, 0x00629D);
        assert_eq!(palette.tint_dark_rgb, 0x1E2530);
        assert_eq!(palette.tint_light_rgb, 0xDDE5ED);
        assert_eq!(palette.wallpaper_stamp, 0);
        assert_eq!(RuntimeSnapshot::default().wallpaper_palette, palette);
    }

    #[test]
    fn otp_examples_require_context_and_reject_unrelated_numbers() {
        for (text, code) in [
            ("【服务】验证码为：123456，请勿泄露。", "123456"),
            ("校验码 A9cd72，有效期五分钟", "A9cd72"),
            ("7394 is your verification code.", "7394"),
            ("Your SECURITY CODE is AB-12CD.", "AB-12CD"),
            ("Dynamic passcode: 87123456", "87123456"),
            ("Your one-time password is: 314159", "314159"),
        ] {
            assert_eq!(detect_otp_code(text).as_deref(), Some(code), "{text}");
        }
        for text in [
            "123456",
            "https://example.com/otp/123456",
            "https://example.com/otp:123456",
            "OTP: https://example.com/123456",
            "验证码：2026-12-05",
            "验证码：2026年12月5日",
            "OTP: +1 415-555-1234",
            "OTP: 13812345678",
            "verification code: 87123456789",
            "The 2026 OTP report is ready",
        ] {
            assert_eq!(detect_otp_code(text), None, "{text}");
        }
    }

    #[test]
    fn animator_keeps_fixed_width_across_states_and_syncs_settings() {
        let mut p = PersonalizationConfig::default();
        let mut anim = NotchAnimator::new(&p);
        assert!(!anim.is_animating());
        for state in [
            NotchState::HoverPeek,
            NotchState::ExpandedPanel,
            NotchState::Dormant,
        ] {
            anim.set_target(state, &p);
            assert!(anim.is_animating());
            for _ in 0..180 {
                anim.step(1.0 / 120.0);
                assert_eq!(anim.current().width, p.island_width);
            }
            assert!(!anim.is_animating());
            assert_eq!(anim.current().height, anim.height.target);
        }
        p.island_width = 760.0;
        anim.set_target(NotchState::Dormant, &p);
        assert_eq!(anim.current().width, 760.0);
        assert!(!anim.is_animating());
    }

    #[test]
    fn capsule_detach_bounces_and_settles_in_all_three_states() {
        let mut p = PersonalizationConfig::default();
        let mut anim = NotchAnimator::new(&p);
        p.island_style = IslandStyle::Capsule;
        let mut peak: f32 = 0.;
        for state in [
            NotchState::Dormant,
            NotchState::HoverPeek,
            NotchState::ExpandedPanel,
        ] {
            anim.set_target(state, &p);
            for _ in 0..240 {
                anim.step(1. / 240.);
                peak = peak.max(anim.detach.value);
            }
            let geom = anim.current();
            assert_eq!(geom.top_offset, 10.);
            assert_eq!(geom.top_radius, geom.bottom_radius);
            assert_eq!(geom.ear_radius, 0.);
            assert_eq!(anim.content_opacity.value, 1.);
            assert!(!anim.is_animating());
        }
        assert!(peak > 1.01);
        p.island_style = IslandStyle::Notch;
        anim.set_target(NotchState::Dormant, &p);
        for _ in 0..240 {
            anim.step(1. / 240.);
        }
        assert_eq!(anim.current().top_offset, 0.);
        assert!(!anim.is_animating());
    }

    #[test]
    fn tuned_spring_gently_overshoots_and_settles_at_240_hz() {
        let mut spring = SpringChannel::new(6.0);
        spring.target = 42.0;
        let mut peak = spring.value;
        for _ in 0..240 {
            spring.step_tuned(1.0 / 240.0, 420.0, 0.72);
            peak = peak.max(spring.value);
        }
        assert!(peak > 42.0 && peak < 45.0);
        assert_eq!(spring.value, 42.0);
        assert_eq!(spring.velocity, 0.0);
        assert!(!spring.is_moving());
    }

    #[test]
    fn press_recoil_and_pulse_are_lively_and_settle_within_800_ms() {
        let mut anim = NotchAnimator::new(&PersonalizationConfig::default());
        assert!(!anim.is_animating());
        anim.trigger_press_recoil();
        anim.trigger_pulse();
        assert!(anim.is_animating());

        let mut recoil_peak = 0.0_f32;
        let mut recoil_overshoot = 0.0_f32;
        let mut pulse_peak = anim.pulse.value;
        for _ in 0..192 {
            anim.step(1.0 / 240.0);
            recoil_peak = recoil_peak.max(anim.press_recoil.value);
            recoil_overshoot = recoil_overshoot.min(anim.press_recoil.value);
            pulse_peak = pulse_peak.max(anim.pulse.value);
        }

        assert!(recoil_peak > 1.8);
        assert!(recoil_overshoot < -0.1);
        assert!(pulse_peak > 1.0);
        assert!(!anim.is_animating());
        assert_eq!(anim.press_recoil.value, 0.0);
        assert_eq!(anim.pulse.value, 0.0);
    }

    #[test]
    fn transient_motion_returns_to_dormant_sleep() {
        let mut anim = NotchAnimator::new(&PersonalizationConfig::default());
        anim.set_cursor_pull(4.0, -1.0);
        anim.trigger_press_recoil();
        anim.trigger_pulse();
        assert!(anim.step(1.0 / 60.0));
        anim.set_cursor_pull(0.0, 0.0);
        for _ in 0..60 {
            anim.step(1.0 / 60.0);
        }
        assert!(!anim.is_animating());
        assert_eq!(anim.pull_y.value, 0.0);
        assert_eq!(anim.tilt_x.value, 0.0);
        assert_eq!(anim.press_recoil.value, 0.0);
        assert_eq!(anim.pulse.value, 0.0);
    }
}

pub fn is_music_player_source(source_app: &str) -> bool {
    is_dedicated_music_source(source_app)
}

pub fn clean_media_metadata(title: &str, artist: &str, source_app: &str) -> (String, String) {
    fn strip_player_suffix(value: &str) -> &str {
        let mut value = value.trim();
        while let Some((text, suffix)) = value.rsplit_once(" - ") {
            if !matches!(
                suffix.to_ascii_lowercase().as_str(),
                "qq音乐" | "网易云音乐" | "酷狗音乐" | "spotify"
            ) {
                break;
            }
            value = text.trim_end();
        }
        value
    }

    let title = strip_player_suffix(title);
    let artist = strip_player_suffix(artist);
    let label = artist.to_lowercase();
    let source = source_app.trim().to_lowercase();
    let source_name = source.rsplit(['\\', '/', '!']).next().unwrap_or_default();
    let source_name = source_name.strip_suffix(".exe").unwrap_or(source_name);
    let placeholder = artist.eq_ignore_ascii_case(title)
        || label == source
        || label == source_name
        || [".exe", "qqmusic", "cloudmusic", "chrome", "msedge"]
            .iter()
            .any(|name| label.contains(name))
        || ["qq音乐", "网易云音乐", "酷狗音乐", "spotify"].contains(&label.as_str())
        || MUSIC_PLAYER_NAMES.contains(&label.as_str());
    (
        title.to_owned(),
        if placeholder {
            String::new()
        } else {
            artist.to_owned()
        },
    )
}

#[cfg(test)]
#[test]
fn identifies_dedicated_music_players_before_generic_music_sources() {
    for source in [
        "QQMusic.exe",
        "SpotifyAB.SpotifyMusic",
        "Apple Music",
        "ArcadeMusic",
        "foobar2000",
    ] {
        assert!(is_music_player_source(source), "{source}");
    }
    for source in [
        "",
        "chrome.exe - Spotify",
        "MSEdge Music",
        "Arc.exe",
        "Arc Music",
        "BilibiliMusic",
        "VLC Music",
        "mpv.exe",
    ] {
        assert!(!is_music_player_source(source), "{source}");
    }
}

#[cfg(test)]
#[test]
fn cleans_music_suffixes_and_placeholder_artists() {
    for (raw, artist) in [
        (" Song - QQ音乐 ", "QQMusic.exe"),
        ("Song - 网易云音乐", " CLOUDMUSIC "),
        ("Song - 酷狗音乐", " song "),
        ("Song - spotify", " chrome "),
        ("Song", " msedge "),
        ("Song", "  "),
        ("Song", "SpotifyAB.SpotifyMusic"),
    ] {
        assert_eq!(
            clean_media_metadata(raw, artist, "SpotifyAB.SpotifyMusic"),
            ("Song".into(), String::new())
        );
    }
    assert_eq!(
        clean_media_metadata("Song - Spotify", "Artist - QQ音乐", "qqmusic"),
        ("Song".into(), "Artist".into())
    );
}

#[cfg(test)]
#[test]
fn width_step_moves_toward_target_and_settles() {
    let mut anim = NotchAnimator::new(&PersonalizationConfig::default());
    let start = anim.width.value;
    anim.width.target = start + 80.0;
    assert!(anim.step(0.016));
    assert!(start < anim.width.value && anim.width.value < anim.width.target);
    for _ in 0..180 {
        if !anim.is_animating() {
            break;
        }
        anim.step(0.016);
    }
    assert!(!anim.is_animating());
    assert_eq!(anim.width.value, anim.width.target);
}

#[cfg(test)]
#[test]
fn unified_media_source_classifier_and_spring_guards_work() {
    for src in ["qishui.exe", "TIDAL.exe", "Cider", "SaltPlayer", "Roon"] {
        assert!(is_music_player_source(src), "{src}");
        assert_eq!(classify_media_source(src), MediaSourceTier::DedicatedMusic);
    }
    assert_eq!(
        classify_media_source("308046B0AF4A39CB"),
        MediaSourceTier::BrowserVideo
    );
    assert_eq!(
        classify_media_source("kodi.exe"),
        MediaSourceTier::OtherMedia
    );
    assert!(!is_music_player_source("kodi.exe"));

    let mut spring = SpringChannel::new(10.0);
    spring.target = 40.0;
    spring.step(f32::NAN, 180.0, 22.0);
    spring.step_tuned(f32::INFINITY, 260.0, 0.8);
    assert!(spring.value.is_finite() && spring.velocity.is_finite());

    let p = PersonalizationConfig {
        island_width: 360.0,
        ..PersonalizationConfig::default()
    };
    let mut anim = NotchAnimator::new(&p);
    anim.width.target = 440.0;
    anim.step(0.016);
    let mid = anim.width.value;
    assert!(mid > 360.0);
    // 每帧调用 set_target 不能把已经行进中的宽度位置抹回 p.island_width
    anim.set_target(NotchState::HoverPeek, &p);
    assert_eq!(anim.width.value, mid);
}
