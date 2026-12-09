use crate::clock::ClockModuleConfig;
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};

pub const GITHUB_REPO: &str = "XiaozhuangXzsg/XzWinTools";
pub const GITHUB_RELEASES_URL: &str = "https://github.com/XiaozhuangXzsg/XzWinTools/releases";
pub const GITHUB_MARKETPLACE_RAW_URL: &str =
    "https://raw.githubusercontent.com/XiaozhuangXzsg/XzWinTools/main/marketplace/registry.json";
pub const GITHUB_MARKETPLACE_CDN_URL: &str =
    "https://cdn.jsdelivr.net/gh/XiaozhuangXzsg/XzWinTools@main/marketplace/registry.json";
pub const GITHUB_MARKETPLACE_RAW_BASE: &str =
    "https://raw.githubusercontent.com/XiaozhuangXzsg/XzWinTools/main/marketplace/";
pub const GITHUB_MARKETPLACE_CDN_BASE: &str =
    "https://cdn.jsdelivr.net/gh/XiaozhuangXzsg/XzWinTools@main/marketplace/";

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeMode {
    Auto,
    PureBlack,
    PureBlackGlass,
    Dark,
    Light,
    LiquidGlass,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SettingsUiTheme {
    ObsidianGlass,
    FluentMica,
    LiquidGlass,
    #[serde(rename = "pure-black")]
    PureBlack,
    #[default]
    #[serde(rename = "frosted-split")]
    FrostedSplit,
}

impl SettingsUiTheme {
    /// 将历史上分散的暗夜玻璃/云母归并到统一的 3 大核心主题（琉璃磨砂 / 液态玻璃 / 极夜纯黑）
    pub const fn canonical(self) -> Self {
        match self {
            Self::ObsidianGlass | Self::FluentMica | Self::FrostedSplit => Self::FrostedSplit,
            Self::LiquidGlass => Self::LiquidGlass,
            Self::PureBlack => Self::PureBlack,
        }
    }

    pub const fn core_family(self) -> CoreThemeFamily {
        match self.canonical() {
            Self::FrostedSplit => CoreThemeFamily::LiuliFrosted,
            Self::LiquidGlass => CoreThemeFamily::LiquidGlass,
            Self::PureBlack => CoreThemeFamily::PureBlack,
            _ => CoreThemeFamily::LiuliFrosted,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum CoreThemeFamily {
    #[default]
    LiuliFrosted,
    LiquidGlass,
    PureBlack,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum MaterialClarityPreset {
    Light,
    #[default]
    Balanced,
    Rich,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum IslandSizePreset {
    Compact,
    #[default]
    Standard,
    Wide,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum GuardSensitivityPreset {
    Gentle,
    #[default]
    Standard,
    Snappy,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum FontPreset {
    #[default]
    ModernMix,
    NotoSans,
    SystemClassic,
    Custom,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum LiquidGlassTone {
    Auto,
    #[default]
    Dark,
    Light,
}

impl LiquidGlassTone {
    pub const fn resolve_is_light(self, system_light: bool) -> bool {
        match self {
            Self::Auto => system_light,
            Self::Dark => false,
            Self::Light => true,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum HomeModuleKind {
    Media,
    ClockTelemetry,
    QuickTiles,
    SystemRings,
    Pomodoro,
    Notes,
}

impl HomeModuleKind {
    pub const ALL: [Self; 6] = [
        Self::Media,
        Self::ClockTelemetry,
        Self::QuickTiles,
        Self::SystemRings,
        Self::Pomodoro,
        Self::Notes,
    ];
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ModuleSizeTier {
    #[default]
    Auto,
    Compact,
    Standard,
    Wide,
}

fn default_module_weight() -> f32 {
    1.
}

pub fn clamp_module_weight(weight: f32) -> f32 {
    clamp_or_default(weight, 0.6, 2.8, default_module_weight())
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PeekModuleKind {
    MiniMedia,
    Waveform,
    Microphone,
    Battery,
    Cpu,
    Gpu,
    Memory,
    Network,
    DiskIo,
    Clock,
    PluginRings,
    Pomodoro,
    BluetoothBattery,
    Privacy,
}

#[test]
fn phase_a_config_migrates_zones_and_preferences() {
    let legacy: PeekModuleItem = toml::from_str("kind='network'\nenabled=true").unwrap();
    assert_eq!(legacy.zone, PeekZone::Right);
    let explicit: PeekModuleItem =
        toml::from_str("kind='network'\nenabled=true\nzone='left'").unwrap();
    assert_eq!(explicit.zone, PeekZone::Left);
    let mut config: AppConfig = toml::from_str(
        "[personalization]\nlyric_offset_ms = -6000\n[notifications]\nlan_sms_port=0\nimap_poll_secs=999",
    ).unwrap();
    config.sanitize();
    assert_eq!(config.personalization.lyric_offset_ms, -5000);
    assert!(config.personalization.force_simplified_chinese_lyrics);
    assert_eq!(config.notifications.lan_sms_port, 1024);
    assert_eq!(config.notifications.imap_poll_secs, 300);
    assert!(config.notifications.lan_sms_udp_discovery);
    assert!(config.notifications.bt_sms_enabled);
    assert!(!config.notifications.relay_sms_enabled);
    assert!(config.notifications.relay_sms_url.is_empty());
    assert_eq!(config.notifications.relay_sms_poll_secs, 8);
    let widget: WidgetInstanceConfig = toml::from_str("plugin_id='legacy'").unwrap();
    assert!(widget.grid_snap);
    assert!(!widget.auto_start);
}

#[test]
fn normalizes_https_relay_configuration() {
    let mut config: AppConfig = toml::from_str(
        "[notifications]\nrelay_sms_enabled=true\nrelay_sms_url=' https://relay.example.com/ '\nrelay_sms_poll_secs=0",
    ).unwrap();
    config.sanitize();
    assert!(config.notifications.relay_sms_enabled);
    assert_eq!(
        config.notifications.relay_sms_url,
        "https://relay.example.com/"
    );
    assert_eq!(config.notifications.relay_sms_poll_secs, 3);
    config.notifications.relay_sms_poll_secs = 121;
    config.sanitize();
    assert_eq!(config.notifications.relay_sms_poll_secs, 120);
}

impl PeekModuleKind {
    pub const ALL: [Self; 14] = [
        Self::MiniMedia,
        Self::Waveform,
        Self::Cpu,
        Self::Gpu,
        Self::Memory,
        Self::Network,
        Self::Microphone,
        Self::Battery,
        Self::DiskIo,
        Self::Clock,
        Self::PluginRings,
        Self::Pomodoro,
        Self::BluetoothBattery,
        Self::Privacy,
    ];

    pub const fn default_zone(self) -> PeekZone {
        match self {
            Self::Clock | Self::MiniMedia | Self::Pomodoro | Self::Privacy => PeekZone::Left,
            Self::Waveform | Self::PluginRings => PeekZone::Center,
            _ => PeekZone::Right,
        }
    }

    pub fn default_item(self) -> PeekModuleItem {
        PeekModuleItem {
            kind: self,
            enabled: matches!(
                self,
                Self::MiniMedia
                    | Self::Waveform
                    | Self::Cpu
                    | Self::Gpu
                    | Self::Memory
                    | Self::Network
            ),
            size_tier: ModuleSizeTier::Auto,
            width_weight: default_module_weight(),
            zone: self.default_zone(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PeekZone {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct PeekModuleItem {
    pub kind: PeekModuleKind,
    pub enabled: bool,
    pub size_tier: ModuleSizeTier,
    pub width_weight: f32,
    pub zone: PeekZone,
}

impl<'de> Deserialize<'de> for PeekModuleItem {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Item {
            kind: PeekModuleKind,
            enabled: bool,
            #[serde(default)]
            size_tier: ModuleSizeTier,
            #[serde(default = "default_module_weight")]
            width_weight: f32,
            #[serde(default)]
            zone: Option<PeekZone>,
        }
        let item = Item::deserialize(deserializer)?;
        Ok(Self {
            kind: item.kind,
            enabled: item.enabled,
            size_tier: item.size_tier,
            width_weight: item.width_weight,
            zone: item.zone.unwrap_or_else(|| item.kind.default_zone()),
        })
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct PeekBarConfig {
    pub items: Vec<PeekModuleItem>,
}

impl Default for PeekBarConfig {
    fn default() -> Self {
        Self {
            items: PeekModuleKind::ALL
                .map(PeekModuleKind::default_item)
                .to_vec(),
        }
    }
}

impl PeekBarConfig {
    pub fn sanitize(&mut self) {
        let mut missing = PeekModuleKind::ALL.map(Some);
        self.items.retain_mut(|item| {
            let Some(slot) = missing.iter_mut().find(|slot| **slot == Some(item.kind)) else {
                return false;
            };
            *slot = None;
            item.width_weight = clamp_module_weight(item.width_weight);
            if item.kind == PeekModuleKind::Pomodoro {
                item.enabled = false;
            }
            true
        });
        self.items
            .extend(missing.into_iter().flatten().map(|kind| PeekModuleItem {
                enabled: false,
                ..kind.default_item()
            }));
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum QuickTileKind {
    HoverExpand,
    ClickThrough,
    Mute,
    FocusMode,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct HomeModuleItem {
    pub kind: HomeModuleKind,
    pub enabled: bool,
    #[serde(default)]
    pub size_tier: ModuleSizeTier,
    #[serde(default = "default_module_weight")]
    pub width_weight: f32,
}

impl HomeModuleItem {
    fn new(kind: HomeModuleKind, enabled: bool) -> Self {
        Self {
            kind,
            enabled,
            size_tier: ModuleSizeTier::Auto,
            width_weight: default_module_weight(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct HomeLayoutConfig {
    #[serde(default = "default_home_columns")]
    pub columns: [HomeModuleKind; 3],
    #[serde(default)]
    pub modules: Vec<HomeModuleItem>,
    pub quick_tiles: [QuickTileKind; 4],
}

impl Default for HomeLayoutConfig {
    fn default() -> Self {
        Self {
            columns: default_home_columns(),
            modules: Vec::new(),
            quick_tiles: [
                QuickTileKind::HoverExpand,
                QuickTileKind::ClickThrough,
                QuickTileKind::Mute,
                QuickTileKind::FocusMode,
            ],
        }
    }
}

fn default_home_columns() -> [HomeModuleKind; 3] {
    [
        HomeModuleKind::Media,
        HomeModuleKind::ClockTelemetry,
        HomeModuleKind::QuickTiles,
    ]
}

impl HomeLayoutConfig {
    pub fn sanitize(&mut self) {
        let defaults = Self::default();
        fill_duplicate_slots(&mut self.columns, defaults.columns);
        fill_duplicate_slots(&mut self.quick_tiles, defaults.quick_tiles);
        if self.modules.is_empty() {
            self.modules.extend(self.columns.map(|kind| {
                let enabled =
                    !matches!(kind, HomeModuleKind::QuickTiles | HomeModuleKind::Pomodoro);
                let mut item = HomeModuleItem::new(kind, enabled);
                if kind == HomeModuleKind::Media {
                    item.width_weight = 1.55;
                }
                item
            }));
        }

        let mut missing = HomeModuleKind::ALL.map(Some);
        self.modules.retain_mut(|item| {
            let Some(slot) = missing.iter_mut().find(|slot| **slot == Some(item.kind)) else {
                return false;
            };
            *slot = None;
            item.width_weight = clamp_module_weight(item.width_weight);
            if matches!(
                item.kind,
                HomeModuleKind::QuickTiles | HomeModuleKind::Pomodoro
            ) {
                item.enabled = false;
            }
            true
        });
        self.modules.extend(
            missing
                .into_iter()
                .flatten()
                .map(|kind| HomeModuleItem::new(kind, false)),
        );
        if !self.modules.iter().any(|item| item.enabled) {
            if let Some(media) = self
                .modules
                .iter_mut()
                .find(|item| item.kind == HomeModuleKind::Media)
            {
                media.enabled = true;
                media.width_weight = 1.55;
            }
            if let Some(clock) = self
                .modules
                .iter_mut()
                .find(|item| item.kind == HomeModuleKind::ClockTelemetry)
            {
                clock.enabled = true;
            }
        }
        // Auto-proportion balanced ~62% / 38% two-column ratio when Home only displays
        // Media + Clock with legacy equal 1.0 weights.
        let enabled_kinds: Vec<HomeModuleKind> = self
            .modules
            .iter()
            .filter(|m| m.enabled)
            .map(|m| m.kind)
            .collect();
        if enabled_kinds.len() == 2
            && enabled_kinds.contains(&HomeModuleKind::Media)
            && enabled_kinds.contains(&HomeModuleKind::ClockTelemetry)
        {
            let both_default_equal = self
                .modules
                .iter()
                .filter(|m| m.enabled)
                .all(|m| (m.width_weight - 1.0).abs() < 0.01);
            if both_default_equal {
                if let Some(media) = self
                    .modules
                    .iter_mut()
                    .find(|m| m.kind == HomeModuleKind::Media)
                {
                    media.width_weight = 1.55;
                }
            }
        }
    }
}

fn fill_duplicate_slots<T: Copy + Eq, const N: usize>(slots: &mut [T; N], defaults: [T; N]) {
    let original = *slots;
    let duplicates = (0..N).filter(|&index| original[..index].contains(&original[index]));
    let missing = defaults.into_iter().filter(|item| !original.contains(item));
    for (index, item) in duplicates.zip(missing) {
        slots[index] = item;
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum MonitorStrategy {
    Primary,
    ActiveCursor,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "mode", content = "fps", rename_all = "kebab-case")]
pub enum FpsMode {
    #[default]
    Auto,
    Manual(u32),
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "mode", content = "luid", rename_all = "kebab-case")]
pub enum GpuPreference {
    #[default]
    Auto,
    LowPower,
    HighPerformance,
    AdapterLuid(#[serde(with = "toml_luid")] u64),
}

mod toml_luid {
    use serde::{Deserialize, Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(luid: &u64, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_i64(*luid as i64)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
        i64::deserialize(deserializer).map(|luid| luid as u64)
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SettingsRendererMode {
    #[default]
    AutoGpu,
    SoftwareLight,
}

pub const MANUAL_FPS_PRESETS: [u32; 7] = [30, 60, 90, 120, 144, 165, 240];

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct GeneralConfig {
    pub launch_on_startup: bool,
    pub island_visible: bool,
    pub language: String,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            launch_on_startup: false,
            island_visible: true,
            language: "zh-CN".to_string(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct PersonalizationConfig {
    #[serde(default = "FontPreset::default")]
    pub font_preset: FontPreset,
    #[serde(default = "String::new")]
    pub custom_font_family: String,
    #[serde(default = "IslandStyle::default")]
    pub island_style: IslandStyle,
    #[serde(default = "MediaVisualEffect::default")]
    pub media_visual_effect: MediaVisualEffect,
    #[serde(default = "default_media_beat_intensity")]
    pub media_beat_intensity: f32,
    #[serde(default = "default_font_scale")]
    pub font_scale: f32,
    #[serde(default = "default_true")]
    pub bold_text: bool,
    #[serde(default = "default_island_width")]
    pub island_width: f32,
    #[serde(default = "default_blur_downscale")]
    pub blur_downscale: u32,
    #[serde(default = "default_liquid_motion")]
    pub enable_liquid_motion: bool,
    #[serde(default = "default_true")]
    pub enable_online_lyrics: bool,
    pub lyric_offset_ms: i32,
    pub force_simplified_chinese_lyrics: bool,
    pub enable_desktop_lyrics: bool,
    pub desktop_lyrics_locked: bool,
    #[serde(default)]
    pub peek_pinned: bool,
    #[serde(default = "default_true")]
    pub smart_immersive_lyrics: bool,
    #[serde(default = "default_true")]
    pub wheel_resize_island: bool,
    pub dormant_width: f32,
    pub dormant_height: f32,
    pub hover_width: f32,
    pub hover_height: f32,
    pub expanded_width: f32,
    pub expanded_height: f32,
    pub ear_radius: f32,
    pub bottom_radius: f32,
    pub hover_delay_ms: u32,
    pub collapse_delay_ms: u32,
    pub glass_opacity: f32,
    #[serde(default = "default_glass_refraction")]
    pub glass_refraction: f32,
    #[serde(default = "default_true")]
    pub glass_specular_glint: bool,
    pub liuli_dynamic_color: bool,
    pub liuli_blur_strength: f32,
    pub liuli_saturation: f32,
    pub liuli_glass_opacity: f32,
    pub liuli_rim_glow: f32,
    #[serde(default)]
    pub settings_liquid_tone: LiquidGlassTone,
    #[serde(default = "default_settings_glass_opacity")]
    pub settings_glass_opacity: f32,
    #[serde(default = "default_true")]
    pub sync_theme_with_island: bool,
    #[serde(default)]
    pub island_liquid_tone: LiquidGlassTone,
    pub theme_mode: ThemeMode,
    pub accent_hex: String,
    pub enable_wheel_cycle: bool,
    pub peek_on_activity: bool,
    #[serde(default)]
    pub settings_ui_theme: SettingsUiTheme,
    #[serde(default)]
    pub home_layout: HomeLayoutConfig,
    #[serde(default)]
    pub peek_bar: PeekBarConfig,
    #[serde(default)]
    pub clock: ClockModuleConfig,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum IslandStyle {
    #[default]
    Notch,
    Capsule,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum MediaVisualEffect {
    #[default]
    AlbumContour,
    AuroraWave,
    SpectrumBars,
    PulseRings,
    SilkRibbon,
    Minimal,
}

fn default_media_beat_intensity() -> f32 {
    1.0
}

fn default_glass_refraction() -> f32 {
    0.75
}

fn default_settings_glass_opacity() -> f32 {
    0.68
}

fn default_island_width() -> f32 {
    560.0
}
fn default_font_scale() -> f32 {
    1.0
}
fn default_true() -> bool {
    true
}
fn default_blur_downscale() -> u32 {
    12
}
fn default_liquid_motion() -> bool {
    true
}

const DEFAULT_LIULI_BLUR_STRENGTH: f32 = 18.0;
const DEFAULT_LIULI_SATURATION: f32 = 1.60;
const DEFAULT_LIULI_GLASS_OPACITY: f32 = 0.52;
const DEFAULT_LIULI_RIM_GLOW: f32 = 1.0;

impl Default for PersonalizationConfig {
    fn default() -> Self {
        Self {
            font_scale: default_font_scale(),
            font_preset: FontPreset::ModernMix,
            custom_font_family: String::new(),
            island_style: IslandStyle::default(),
            media_visual_effect: MediaVisualEffect::default(),
            media_beat_intensity: default_media_beat_intensity(),
            bold_text: default_true(),
            island_width: default_island_width(),
            blur_downscale: default_blur_downscale(),
            enable_liquid_motion: default_liquid_motion(),
            enable_online_lyrics: default_true(),
            lyric_offset_ms: 0,
            force_simplified_chinese_lyrics: true,
            enable_desktop_lyrics: false,
            desktop_lyrics_locked: false,
            peek_pinned: false,
            smart_immersive_lyrics: true,
            wheel_resize_island: true,
            dormant_width: default_island_width(),
            dormant_height: 6.0,
            hover_width: default_island_width(),
            hover_height: 42.0,
            expanded_width: default_island_width(),
            expanded_height: 276.0,
            ear_radius: 16.0,
            bottom_radius: 24.0,
            hover_delay_ms: 120,
            collapse_delay_ms: 380,
            glass_opacity: 0.78,
            glass_refraction: default_glass_refraction(),
            glass_specular_glint: default_true(),
            liuli_dynamic_color: true,
            liuli_blur_strength: DEFAULT_LIULI_BLUR_STRENGTH,
            liuli_saturation: DEFAULT_LIULI_SATURATION,
            liuli_glass_opacity: DEFAULT_LIULI_GLASS_OPACITY,
            liuli_rim_glow: DEFAULT_LIULI_RIM_GLOW,
            settings_liquid_tone: LiquidGlassTone::default(),
            settings_glass_opacity: default_settings_glass_opacity(),
            sync_theme_with_island: default_true(),
            island_liquid_tone: LiquidGlassTone::Auto,
            theme_mode: ThemeMode::Dark,
            accent_hex: "#3B82F6".to_string(),
            enable_wheel_cycle: true,
            peek_on_activity: true,
            settings_ui_theme: SettingsUiTheme::default(),
            home_layout: HomeLayoutConfig::default(),
            peek_bar: PeekBarConfig::default(),
            clock: ClockModuleConfig::default(),
        }
    }
}

impl PersonalizationConfig {
    pub fn island_core_family(&self) -> CoreThemeFamily {
        match self.theme_mode {
            ThemeMode::Auto | ThemeMode::Dark | ThemeMode::Light => CoreThemeFamily::LiuliFrosted,
            ThemeMode::LiquidGlass => CoreThemeFamily::LiquidGlass,
            ThemeMode::PureBlack | ThemeMode::PureBlackGlass => CoreThemeFamily::PureBlack,
        }
    }

    pub fn island_tone(&self) -> LiquidGlassTone {
        match self.theme_mode {
            ThemeMode::Auto => LiquidGlassTone::Auto,
            ThemeMode::Light => LiquidGlassTone::Light,
            ThemeMode::Dark | ThemeMode::PureBlack | ThemeMode::PureBlackGlass => {
                LiquidGlassTone::Dark
            }
            ThemeMode::LiquidGlass => self.island_liquid_tone,
        }
    }

    pub fn apply_island_theme(&mut self, family: CoreThemeFamily, tone: LiquidGlassTone) {
        match family {
            CoreThemeFamily::LiuliFrosted => {
                self.theme_mode = match tone {
                    LiquidGlassTone::Auto => ThemeMode::Auto,
                    LiquidGlassTone::Dark => ThemeMode::Dark,
                    LiquidGlassTone::Light => ThemeMode::Light,
                };
            }
            CoreThemeFamily::LiquidGlass => {
                self.theme_mode = ThemeMode::LiquidGlass;
                self.island_liquid_tone = tone;
            }
            CoreThemeFamily::PureBlack => {
                if !matches!(
                    self.theme_mode,
                    ThemeMode::PureBlack | ThemeMode::PureBlackGlass
                ) {
                    self.theme_mode = ThemeMode::PureBlack;
                }
            }
        }
    }

    pub fn apply_unified_theme(&mut self, family: CoreThemeFamily, tone: LiquidGlassTone) {
        self.settings_ui_theme = match family {
            CoreThemeFamily::LiuliFrosted => SettingsUiTheme::FrostedSplit,
            CoreThemeFamily::LiquidGlass => SettingsUiTheme::LiquidGlass,
            CoreThemeFamily::PureBlack => SettingsUiTheme::PureBlack,
        };
        if family != CoreThemeFamily::PureBlack {
            self.settings_liquid_tone = tone;
        }
        if self.sync_theme_with_island {
            self.apply_island_theme(family, tone);
        }
    }

    pub fn material_clarity_preset(&self) -> MaterialClarityPreset {
        let score = self.settings_glass_opacity * 0.5 + self.liuli_glass_opacity * 0.5;
        if score <= 0.52 {
            MaterialClarityPreset::Light
        } else if score >= 0.70 {
            MaterialClarityPreset::Rich
        } else {
            MaterialClarityPreset::Balanced
        }
    }

    pub fn apply_material_clarity_preset(&mut self, preset: MaterialClarityPreset) {
        match preset {
            MaterialClarityPreset::Light => {
                self.settings_glass_opacity = 0.52;
                self.liuli_glass_opacity = 0.38;
                self.liuli_blur_strength = 14.0;
                self.liuli_saturation = 1.45;
                self.liuli_rim_glow = 0.90;
                self.glass_opacity = 0.64;
                self.glass_refraction = 0.85;
            }
            MaterialClarityPreset::Balanced => {
                self.settings_glass_opacity = 0.68;
                self.liuli_glass_opacity = DEFAULT_LIULI_GLASS_OPACITY;
                self.liuli_blur_strength = DEFAULT_LIULI_BLUR_STRENGTH;
                self.liuli_saturation = DEFAULT_LIULI_SATURATION;
                self.liuli_rim_glow = DEFAULT_LIULI_RIM_GLOW;
                self.glass_opacity = 0.78;
                self.glass_refraction = default_glass_refraction();
            }
            MaterialClarityPreset::Rich => {
                self.settings_glass_opacity = 0.84;
                self.liuli_glass_opacity = 0.72;
                self.liuli_blur_strength = 26.0;
                self.liuli_saturation = 1.80;
                self.liuli_rim_glow = 1.15;
                self.glass_opacity = 0.90;
                self.glass_refraction = 0.65;
            }
        }
    }

    pub fn island_size_preset(&self) -> IslandSizePreset {
        if self.island_width <= 520.0 {
            IslandSizePreset::Compact
        } else if self.island_width >= 640.0 {
            IslandSizePreset::Wide
        } else {
            IslandSizePreset::Standard
        }
    }

    pub fn apply_island_size_preset(&mut self, preset: IslandSizePreset) {
        match preset {
            IslandSizePreset::Compact => {
                self.island_width = 480.0;
                self.dormant_height = 5.0;
                self.hover_height = 38.0;
                self.expanded_height = 252.0;
                self.ear_radius = 14.0;
                self.bottom_radius = 20.0;
            }
            IslandSizePreset::Standard => {
                self.island_width = 580.0;
                self.dormant_height = 6.0;
                self.hover_height = 42.0;
                self.expanded_height = 276.0;
                self.ear_radius = 16.0;
                self.bottom_radius = 24.0;
            }
            IslandSizePreset::Wide => {
                self.island_width = 680.0;
                self.dormant_height = 7.0;
                self.hover_height = 46.0;
                self.expanded_height = 296.0;
                self.ear_radius = 18.0;
                self.bottom_radius = 26.0;
            }
        }
        self.dormant_width = self.island_width;
        self.hover_width = self.island_width;
        self.expanded_width = self.island_width;
    }
}

impl DisplayConfig {
    pub fn guard_sensitivity_preset(&self, hover_delay_ms: u32) -> GuardSensitivityPreset {
        if self.hover_trigger_width_ratio <= 0.36 || hover_delay_ms >= 200 {
            GuardSensitivityPreset::Gentle
        } else if self.hover_trigger_width_ratio >= 0.60 && hover_delay_ms <= 90 {
            GuardSensitivityPreset::Snappy
        } else {
            GuardSensitivityPreset::Standard
        }
    }

    pub fn apply_guard_sensitivity_preset(
        &mut self,
        p: &mut PersonalizationConfig,
        preset: GuardSensitivityPreset,
    ) {
        match preset {
            GuardSensitivityPreset::Gentle => {
                self.hover_trigger_width_ratio = 0.32;
                self.max_trigger_speed_px_s = 320.0;
                self.browser_dwell_ms = 460;
                p.hover_delay_ms = 220;
                p.collapse_delay_ms = 440;
            }
            GuardSensitivityPreset::Standard => {
                self.hover_trigger_width_ratio = 0.45;
                self.max_trigger_speed_px_s = 420.0;
                self.browser_dwell_ms = 360;
                p.hover_delay_ms = 120;
                p.collapse_delay_ms = 380;
            }
            GuardSensitivityPreset::Snappy => {
                self.hover_trigger_width_ratio = 0.65;
                self.max_trigger_speed_px_s = 680.0;
                self.browser_dwell_ms = 220;
                p.hover_delay_ms = 60;
                p.collapse_delay_ms = 300;
            }
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct PerformanceConfig {
    #[serde(default)]
    pub gpu_preference: GpuPreference,
    #[serde(default)]
    pub settings_renderer: SettingsRendererMode,
    pub fps_mode: FpsMode,
    pub dormant_zero_fps_sleep: bool,
    pub battery_saver_throttle: bool,
    pub fullscreen_pause: bool,
    pub show_perf_overlay: bool,
}

impl Default for PerformanceConfig {
    fn default() -> Self {
        Self {
            gpu_preference: GpuPreference::default(),
            settings_renderer: SettingsRendererMode::default(),
            fps_mode: FpsMode::Auto,
            dormant_zero_fps_sleep: true,
            battery_saver_throttle: true,
            fullscreen_pause: true,
            show_perf_overlay: false,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct DisplayConfig {
    #[serde(default = "default_true")]
    pub browser_smart_guard: bool,
    #[serde(default = "default_hover_trigger_width_ratio")]
    pub hover_trigger_width_ratio: f32,
    #[serde(default = "default_browser_dwell_ms")]
    pub browser_dwell_ms: u32,
    #[serde(default = "default_max_trigger_speed_px_s")]
    pub max_trigger_speed_px_s: f32,
    pub monitor_strategy: MonitorStrategy,
    pub hide_in_fullscreen: bool,
    pub click_through_when_dormant: bool,
}

#[cfg(test)]
#[test]
fn v24_config_defaults() {
    let config: AppConfig = toml::from_str("[personalization]\n[performance]\n[display]").unwrap();
    assert_eq!(config.personalization.font_scale, 1.0);
    assert!(config.personalization.bold_text);
    assert_eq!(config.performance.gpu_preference, GpuPreference::Auto);
    assert_eq!(
        config.performance.settings_renderer,
        SettingsRendererMode::AutoGpu
    );
    assert!(config.display.browser_smart_guard);
    assert_eq!(config.display.hover_trigger_width_ratio, 0.45);
    assert_eq!(config.display.browser_dwell_ms, 360);
    assert_eq!(config.display.max_trigger_speed_px_s, 420.0);
}

impl Default for DisplayConfig {
    fn default() -> Self {
        Self {
            browser_smart_guard: default_true(),
            hover_trigger_width_ratio: default_hover_trigger_width_ratio(),
            browser_dwell_ms: default_browser_dwell_ms(),
            max_trigger_speed_px_s: default_max_trigger_speed_px_s(),
            monitor_strategy: MonitorStrategy::Primary,
            hide_in_fullscreen: true,
            click_through_when_dormant: true,
        }
    }
}

fn default_hover_trigger_width_ratio() -> f32 {
    0.45
}
fn default_browser_dwell_ms() -> u32 {
    360
}
fn default_max_trigger_speed_px_s() -> f32 {
    420.0
}

fn clamp_or_default(value: f32, min: f32, max: f32, default: f32) -> f32 {
    if value.is_nan() {
        default
    } else {
        value.clamp(min, max)
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct PluginsConfig {
    pub disabled_plugin_ids: Vec<String>,
    #[serde(default)]
    pub marketplace_url: String,
}

impl Default for PluginsConfig {
    fn default() -> Self {
        Self {
            disabled_plugin_ids: vec!["com.example.status_card".to_string()],
            marketplace_url: String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum WidgetTheme {
    #[default]
    LiquidGlassDark,
    LiquidGlassLight,
    ObsidianMinimal,
    PureBlackGlass,
    FrostedSplit,
}

impl WidgetTheme {
    pub const ALL: [Self; 5] = [
        Self::LiquidGlassDark,
        Self::LiquidGlassLight,
        Self::ObsidianMinimal,
        Self::PureBlackGlass,
        Self::FrostedSplit,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::LiquidGlassDark => "深邃液态玻璃",
            Self::LiquidGlassLight => "冰晶浅色玻璃",
            Self::ObsidianMinimal => "黑曜极简",
            Self::PureBlackGlass => "极夜纯黑",
            Self::FrostedSplit => "磨砂分体",
        }
    }

    pub fn next(self) -> Self {
        Self::ALL[(self as usize + 1) % Self::ALL.len()]
    }
}

pub const DEFAULT_IDLE_CLEANER: (f32, f32) = (116., 46.);

pub fn clamp_widget_size(width: f32, height: f32) -> (f32, f32) {
    (
        clamp_or_default(width, 76., 360., DEFAULT_IDLE_CLEANER.0),
        clamp_or_default(height, 38., 220., DEFAULT_IDLE_CLEANER.1),
    )
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct WidgetInstanceConfig {
    pub plugin_id: String,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub collapsed: bool,
    pub always_on_top: bool,
    pub theme: WidgetTheme,
    pub opacity: f32,
    #[serde(default)]
    pub width: Option<f32>,
    #[serde(default)]
    pub height: Option<f32>,
    pub instance_id: Option<String>,
    pub widget_kind: Option<String>,
    pub auto_start: bool,
    pub grid_snap: bool,
    pub dock_edge: Option<DockEdge>,
    pub folder_path: Option<String>,
    pub file_view_mode: FileViewMode,
    pub file_sort_mode: FileSortMode,
    pub auto_dock_edge: bool,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum FileViewMode {
    #[default]
    Grid,
    List,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum FileSortMode {
    #[default]
    Name,
    Modified,
    Kind,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum DockEdge {
    Left,
    Right,
    Top,
    Bottom,
}

impl Default for WidgetInstanceConfig {
    fn default() -> Self {
        Self {
            plugin_id: String::new(),
            x: None,
            y: None,
            collapsed: false,
            always_on_top: true,
            theme: WidgetTheme::default(),
            opacity: 0.84,
            width: None,
            height: None,
            instance_id: None,
            widget_kind: None,
            auto_start: false,
            grid_snap: true,
            dock_edge: None,
            folder_path: None,
            file_view_mode: FileViewMode::default(),
            file_sort_mode: FileSortMode::default(),
            auto_dock_edge: false,
        }
    }
}

impl WidgetInstanceConfig {
    pub fn sanitize(&mut self) {
        self.opacity = clamp_or_default(self.opacity, 0.45, 0.98, 0.84);
        self.width = self
            .width
            .map(|w| clamp_widget_size(w, DEFAULT_IDLE_CLEANER.1).0);
        self.height = self
            .height
            .map(|h| clamp_widget_size(DEFAULT_IDLE_CLEANER.0, h).1);
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct AppConfig {
    pub general: GeneralConfig,
    pub personalization: PersonalizationConfig,
    pub performance: PerformanceConfig,
    pub display: DisplayConfig,
    pub plugins: PluginsConfig,
    #[serde(default)]
    pub toolbox: ToolboxConfig,
    #[serde(default)]
    pub notifications: NotificationHubConfig,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct NotificationHubConfig {
    pub enable_wpn_db: bool,
    pub enable_uia_chat: bool,
    pub enable_qq: bool,
    pub enable_wechat: bool,
    pub enable_email_toast: bool,
    pub enable_phone_link: bool,
    pub auto_copy_otp: bool,
    pub lan_sms_enabled: bool,
    pub lan_sms_port: u16,
    pub lan_sms_udp_discovery: bool,
    pub bt_sms_enabled: bool,
    pub relay_sms_enabled: bool,
    pub relay_sms_url: String,
    pub relay_sms_poll_secs: u16,
    pub imap_enabled: bool,
    pub imap_host: String,
    pub imap_port: u16,
    pub imap_user: String,
    pub imap_poll_secs: u16,
}

impl Default for NotificationHubConfig {
    fn default() -> Self {
        Self {
            enable_wpn_db: true,
            enable_uia_chat: true,
            enable_qq: true,
            enable_wechat: true,
            enable_email_toast: true,
            enable_phone_link: true,
            auto_copy_otp: false,
            lan_sms_enabled: false,
            lan_sms_port: 37921,
            lan_sms_udp_discovery: true,
            bt_sms_enabled: true,
            relay_sms_enabled: false,
            relay_sms_url: String::new(),
            relay_sms_poll_secs: 8,
            imap_enabled: false,
            imap_host: String::new(),
            imap_port: 993,
            imap_user: String::new(),
            imap_poll_secs: 20,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct ToolboxConfig {
    pub enable_workbench_tab: bool,
    pub enable_pomodoro: bool,
    pub pomodoro_default_minutes: u16,
    pub enable_file_shelf: bool,
    pub enable_scratchpad: bool,
    pub enable_transient_hud: bool,
    pub enable_privacy_dots: bool,
    pub enable_otp_detect: bool,
    pub enable_bluetooth_battery: bool,
}

impl Default for ToolboxConfig {
    fn default() -> Self {
        Self {
            enable_workbench_tab: true,
            enable_pomodoro: false,
            pomodoro_default_minutes: 25,
            enable_file_shelf: true,
            enable_scratchpad: true,
            enable_transient_hud: true,
            enable_privacy_dots: true,
            enable_otp_detect: true,
            enable_bluetooth_battery: true,
        }
    }
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct ShelfStore {
    pub items: Vec<crate::ShelfItem>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct NotesStore {
    pub notes: Vec<crate::QuickNote>,
}

impl AppConfig {
    pub fn sanitize(&mut self) {
        let p = &mut self.personalization;
        p.lyric_offset_ms = p.lyric_offset_ms.clamp(-5000, 5000);
        self.notifications.lan_sms_port = self.notifications.lan_sms_port.max(1024);
        self.notifications.relay_sms_url = self.notifications.relay_sms_url.trim().to_owned();
        self.notifications.relay_sms_poll_secs =
            self.notifications.relay_sms_poll_secs.clamp(3, 120);
        self.notifications.imap_poll_secs = self.notifications.imap_poll_secs.clamp(10, 300);
        p.custom_font_family = p.custom_font_family.trim().chars().take(64).collect();
        self.toolbox.enable_pomodoro = false;
        self.toolbox.pomodoro_default_minutes = self.toolbox.pomodoro_default_minutes.clamp(1, 180);
        p.media_beat_intensity = if p.media_beat_intensity.is_finite() {
            p.media_beat_intensity.clamp(0.0, 3.0)
        } else {
            default_media_beat_intensity()
        };
        p.font_scale = clamp_or_default(p.font_scale, 0.90, 1.25, default_font_scale());
        let display = &mut self.display;
        display.hover_trigger_width_ratio = clamp_or_default(
            display.hover_trigger_width_ratio,
            0.25,
            1.0,
            default_hover_trigger_width_ratio(),
        );
        display.browser_dwell_ms = display.browser_dwell_ms.clamp(150, 1000);
        display.max_trigger_speed_px_s = clamp_or_default(
            display.max_trigger_speed_px_s,
            100.0,
            2000.0,
            default_max_trigger_speed_px_s(),
        );
        if p.island_width.is_nan() {
            p.island_width = default_island_width();
        }
        p.island_width = p.island_width.clamp(360.0, 960.0);
        p.dormant_width = p.island_width;
        p.hover_width = p.island_width;
        p.expanded_width = p.island_width;
        p.blur_downscale = p.blur_downscale.clamp(6, 20);
        p.dormant_height = p.dormant_height.clamp(4.0, 14.0);
        p.hover_height = p.hover_height.clamp(32.0, 56.0);
        p.expanded_height = p.expanded_height.clamp(240.0, 460.0);
        p.ear_radius = p.ear_radius.clamp(6.0, 28.0);
        p.bottom_radius = p.bottom_radius.clamp(12.0, 32.0);
        p.hover_delay_ms = p.hover_delay_ms.min(500);
        p.collapse_delay_ms = p.collapse_delay_ms.clamp(120, 2000);
        p.glass_opacity = p.glass_opacity.clamp(0.35, 0.98);
        p.glass_refraction =
            clamp_or_default(p.glass_refraction, 0.0, 1.0, default_glass_refraction());
        p.liuli_blur_strength = clamp_or_default(
            p.liuli_blur_strength,
            4.0,
            36.0,
            DEFAULT_LIULI_BLUR_STRENGTH,
        );
        p.liuli_saturation =
            clamp_or_default(p.liuli_saturation, 1.0, 2.2, DEFAULT_LIULI_SATURATION);
        p.liuli_glass_opacity = clamp_or_default(
            p.liuli_glass_opacity,
            0.18,
            0.88,
            DEFAULT_LIULI_GLASS_OPACITY,
        );
        p.liuli_rim_glow = clamp_or_default(p.liuli_rim_glow, 0.0, 1.5, DEFAULT_LIULI_RIM_GLOW);
        p.settings_glass_opacity = clamp_or_default(
            p.settings_glass_opacity,
            0.45,
            0.92,
            default_settings_glass_opacity(),
        );
        p.home_layout.sanitize();
        p.peek_bar.sanitize();
        p.clock.sanitize();

        if let FpsMode::Manual(fps) = self.performance.fps_mode {
            self.performance.fps_mode = FpsMode::Manual(fps.clamp(24, 240));
        }
    }
}

#[cfg(test)]
#[test]
fn v24_config_sanitization() {
    let mut config = AppConfig::default();
    for (raw, dwell, scale, ratio, speed, expected_dwell) in [
        (f32::NAN, 360, 1.0, 0.45, 420.0, 360),
        (-1.0, 0, 0.90, 0.25, 100.0, 150),
        (3000.0, 5000, 1.25, 1.0, 2000.0, 1000),
    ] {
        config.personalization.font_scale = raw;
        config.display.hover_trigger_width_ratio = raw;
        config.display.max_trigger_speed_px_s = raw;
        config.display.browser_dwell_ms = dwell;
        config.sanitize();
        assert_eq!(config.personalization.font_scale, scale);
        assert_eq!(config.display.hover_trigger_width_ratio, ratio);
        assert_eq!(config.display.max_trigger_speed_px_s, speed);
        assert_eq!(config.display.browser_dwell_ms, expected_dwell);
    }
}

#[cfg(test)]
#[test]
fn v24_preferences_round_trip_through_toml() {
    for preference in [
        GpuPreference::Auto,
        GpuPreference::LowPower,
        GpuPreference::HighPerformance,
        GpuPreference::AdapterLuid(0x0123_4567_89ab_cdef),
        GpuPreference::AdapterLuid(0xfedc_ba98_7654_3210),
    ] {
        let mut config = AppConfig::default();
        config.personalization.font_scale = 1.2;
        config.personalization.bold_text = false;
        config.performance.gpu_preference = preference;
        config.performance.settings_renderer = SettingsRendererMode::SoftwareLight;
        config.display.browser_smart_guard = false;
        config.display.hover_trigger_width_ratio = 0.7;
        config.display.browser_dwell_ms = 650;
        config.display.max_trigger_speed_px_s = 730.0;
        let encoded = toml::to_string(&config).unwrap();
        assert_eq!(toml::from_str::<AppConfig>(&encoded).unwrap(), config);
    }
}

#[cfg(test)]
#[test]
fn v28_media_preferences_migrate_and_round_trip() {
    let mut config: AppConfig = toml::from_str("[personalization]\n").unwrap();
    let defaults = &config.personalization;
    assert_eq!(defaults.island_style, IslandStyle::Notch);
    assert_eq!(
        defaults.media_visual_effect,
        MediaVisualEffect::AlbumContour
    );
    assert_eq!(defaults.media_beat_intensity, 1.0);

    assert!(!defaults.peek_pinned);
    assert!(defaults.smart_immersive_lyrics);
    assert!(defaults.wheel_resize_island);

    for (style, style_name) in [
        (IslandStyle::Notch, "notch"),
        (IslandStyle::Capsule, "capsule"),
    ] {
        for (effect, effect_name) in [
            (MediaVisualEffect::AlbumContour, "album-contour"),
            (MediaVisualEffect::AuroraWave, "aurora-wave"),
            (MediaVisualEffect::SpectrumBars, "spectrum-bars"),
            (MediaVisualEffect::PulseRings, "pulse-rings"),
            (MediaVisualEffect::SilkRibbon, "silk-ribbon"),
            (MediaVisualEffect::Minimal, "minimal"),
        ] {
            config.personalization.island_style = style;
            config.personalization.media_visual_effect = effect;
            config.personalization.media_beat_intensity = 2.25;
            config.personalization.peek_pinned = style == IslandStyle::Capsule;
            config.personalization.smart_immersive_lyrics = style == IslandStyle::Notch;
            config.personalization.wheel_resize_island = style == IslandStyle::Notch;
            let encoded = toml::to_string(&config).unwrap();
            assert!(encoded.contains(&format!("island_style = \"{style_name}\"")));
            assert!(encoded.contains(&format!("media_visual_effect = \"{effect_name}\"")));
            assert_eq!(toml::from_str::<AppConfig>(&encoded).unwrap(), config);
        }
    }
}

#[cfg(test)]
#[test]
fn v27_media_intensity_sanitizes_out_of_range_and_non_finite_values() {
    let mut config = AppConfig::default();
    for (raw, expected) in [
        (-0.5, 0.0),
        (1.5, 1.5),
        (3.5, 3.0),
        (f32::NAN, 1.0),
        (f32::INFINITY, 1.0),
        (f32::NEG_INFINITY, 1.0),
    ] {
        config.personalization.media_beat_intensity = raw;
        config.sanitize();
        assert_eq!(config.personalization.media_beat_intensity, expected);
    }
}

pub fn resolve_app_root(
    env_home: Option<&Path>,
    exe_path: Option<&Path>,
    exe_dir_writable: bool,
    portable_requested: bool,
    user_config: Option<&Path>,
    local_appdata: Option<&Path>,
) -> PathBuf {
    if let Some(home) = env_home.filter(|path| !path.as_os_str().is_empty()) {
        return home.to_path_buf();
    }
    if let Some(dir) = app_exe_dir(exe_path)
        .filter(|dir| exe_dir_writable && wants_portable(dir, portable_requested))
    {
        return dir.to_path_buf();
    }
    [user_config, local_appdata]
        .into_iter()
        .flatten()
        .find(|path| !path.as_os_str().is_empty())
        .map(|path| path.join("XzIsland"))
        .or_else(|| {
            exe_path
                .and_then(Path::parent)
                .filter(|dir| !dir.as_os_str().is_empty())
                .map(Path::to_path_buf)
        })
        .unwrap_or_else(|| PathBuf::from("."))
}

fn wants_portable(dir: &Path, portable_requested: bool) -> bool {
    portable_requested || dir.join("portable.flag").is_file()
}

fn app_exe_dir(exe_path: Option<&Path>) -> Option<&Path> {
    exe_path
        .and_then(Path::parent)
        .filter(|dir| !dir.as_os_str().is_empty() && dir.file_name() != Some("deps".as_ref()))
}

fn path_override(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

pub fn app_root_dir() -> PathBuf {
    static DEFAULT_ROOT: OnceLock<PathBuf> = OnceLock::new();
    path_override("XZISLAND_HOME").unwrap_or_else(|| {
        DEFAULT_ROOT
            .get_or_init(|| {
                let exe = std::env::current_exe().ok();
                let portable =
                    std::env::var_os("XZISLAND_PORTABLE").is_some_and(|value| value == "1");
                let writable = app_exe_dir(exe.as_deref())
                    .is_some_and(|dir| wants_portable(dir, portable) && probe_writable(dir));
                resolve_app_root(
                    None,
                    exe.as_deref(),
                    writable,
                    portable,
                    dirs::config_dir().as_deref(),
                    dirs::data_local_dir().as_deref(),
                )
            })
            .clone()
    })
}

fn probe_writable(dir: &Path) -> bool {
    let path = dir.join(temp_filename());
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.attributes(0x2); // FILE_ATTRIBUTE_HIDDEN
    }
    let Ok(file) = options.open(&path) else {
        return false;
    };
    drop(file);
    fs::remove_file(path).is_ok()
}

fn temp_filename() -> String {
    use std::{
        sync::atomic::{AtomicU64, Ordering},
        time::{SystemTime, UNIX_EPOCH},
    };

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let sequence = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
    format!(".xzisland-{}-{stamp}-{sequence}.tmp", std::process::id())
}

pub fn app_data_dir() -> PathBuf {
    app_root_dir().join("data")
}

pub fn config_path() -> PathBuf {
    app_data_dir().join("config.toml")
}

pub fn plugins_dir() -> PathBuf {
    path_override("XZISLAND_PLUGINS_DIR").unwrap_or_else(|| app_root_dir().join("plugins"))
}

pub fn ai_dir() -> PathBuf {
    let root = app_root_dir().join("ai");
    if root.is_dir() {
        return root;
    }
    std::env::current_exe()
        .ok()
        .as_deref()
        .and_then(|exe| app_exe_dir(Some(exe)))
        .map(|dir| dir.join("ai"))
        .filter(|dir| dir.is_dir())
        .unwrap_or(root)
}

pub fn lyrics_dir() -> PathBuf {
    app_data_dir().join("lyrics")
}

pub fn legacy_appdata_dir() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join("XzIsland"))
}

pub fn migrate_legacy_appdata_if_needed() {
    let exe = std::env::current_exe().ok();
    if cfg!(test)
        || exe
            .as_deref()
            .and_then(Path::parent)
            .and_then(Path::file_name)
            == Some("deps".as_ref())
    {
        return;
    }
    let exe_source = app_exe_dir(exe.as_deref()).and_then(|dir| {
        let data = dir.join("data");
        data.join("config.toml")
            .is_file()
            .then(|| (data, dir.join("plugins")))
    });
    let roaming_source = legacy_appdata_dir().map(|dir| {
        let plugins = dir.join("plugins");
        (dir, plugins)
    });
    migrate_sources(
        [exe_source, roaming_source]
            .iter()
            .flatten()
            .map(|(data, plugins)| (data.as_path(), plugins.as_path())),
        &app_root_dir(),
    );
}

pub fn migrate_legacy_dir(legacy_root: &Path, new_root: &Path) -> bool {
    let plugins = legacy_root.join("plugins");
    migrate_sources([(legacy_root, plugins.as_path())], new_root)
}

fn migrate_sources<'a>(
    sources: impl IntoIterator<Item = (&'a Path, &'a Path)>,
    new_root: &Path,
) -> bool {
    static MIGRATION: Mutex<()> = Mutex::new(());
    let _guard = MIGRATION.lock().unwrap_or_else(|error| error.into_inner());

    let data = new_root.join("data");
    let config = data.join("config.toml");
    if config.is_file()
        || data
            .symlink_metadata()
            .is_ok_and(|metadata| is_linked_directory(&metadata))
    {
        return false;
    }
    let mut copied = false;
    let mut complete = true;
    let plugins = new_root.join("plugins");
    let mut source_config = None;
    for (source_data, source_plugins) in sources {
        if !source_data
            .symlink_metadata()
            .is_ok_and(|meta| meta.is_dir() && !is_linked_directory(&meta))
        {
            continue;
        }
        let Ok(source_data) = source_data.canonicalize() else {
            continue;
        };
        if data.canonicalize().is_ok_and(|root| root == source_data) {
            continue;
        }
        let candidate = source_data.join("config.toml");
        if source_config.is_none() && candidate.is_file() {
            source_config = Some(candidate);
        }
        for name in [
            "shelf.toml",
            "notes.toml",
            "widgets.toml",
            "todos.toml",
            "secrets.toml",
            "secrets.dpapi",
            "plugin_settings.toml",
            "lyrics",
        ] {
            complete &=
                copy_legacy_entry(&source_data.join(name), &data.join(name), &mut copied).is_ok();
        }
        if source_plugins.canonicalize().ok() != plugins.canonicalize().ok() {
            complete &= copy_legacy_entry(source_plugins, &plugins, &mut copied).is_ok();
        }
    }
    // Publish config last so an interrupted migration can fill any remaining gaps.
    if let Some(source) = source_config.filter(|_| complete) {
        let _ = copy_legacy_entry(&source, &config, &mut copied);
    }
    copied
}

fn copy_legacy_entry(source: &Path, target: &Path, copied: &mut bool) -> io::Result<()> {
    let metadata = match fs::symlink_metadata(source) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if metadata.is_file() && !is_linked_directory(&metadata) {
        *copied |= copy_legacy_file(source, target)?;
    } else if metadata.is_dir() && !is_linked_directory(&metadata) {
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let created = match fs::create_dir(target) {
            Ok(()) => true,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => false,
            Err(error) => return Err(error),
        };
        let metadata = fs::symlink_metadata(target)?;
        if !metadata.is_dir() || is_linked_directory(&metadata) {
            return Err(io::Error::other(
                "Migration destination is not a regular directory",
            ));
        }
        let target = target.canonicalize()?;
        let source = source.canonicalize()?;
        if target.starts_with(&source) {
            return Err(io::Error::other(
                "Migration destination overlaps the source",
            ));
        }
        *copied |= created;
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            copy_legacy_entry(&entry.path(), &target.join(entry.file_name()), copied)?;
        }
    }
    Ok(())
}

fn is_linked_directory(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0 // FILE_ATTRIBUTE_REPARSE_POINT
    }
    #[cfg(not(windows))]
    metadata.file_type().is_symlink()
}

fn copy_legacy_file(source: &Path, target: &Path) -> io::Result<bool> {
    if target.symlink_metadata().is_ok() {
        return Ok(false);
    }
    let mut input = fs::File::open(source)?;
    let parent = target
        .parent()
        .ok_or_else(|| io::Error::other("Missing migration destination parent"))?;
    fs::create_dir_all(parent)?;
    if is_linked_directory(&fs::symlink_metadata(parent)?) {
        return Err(io::Error::other("Migration destination is a link"));
    }
    let parent = parent.canonicalize()?;
    let target = parent.join(
        target
            .file_name()
            .ok_or_else(|| io::Error::other("Missing migration destination name"))?,
    );
    let temp = parent.join(temp_filename());
    let mut output = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    let result = io::copy(&mut input, &mut output).and_then(|_| output.sync_all());
    drop(output);
    let result = result.and_then(|()| publish_legacy_file(&temp, &target));
    let _ = fs::remove_file(temp);
    match result {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(not(windows))]
fn publish_legacy_file(temp: &Path, target: &Path) -> io::Result<()> {
    fs::hard_link(temp, target)
}

#[cfg(windows)]
fn publish_legacy_file(temp: &Path, target: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileW(existing: *const u16, new: *const u16) -> i32;
    }

    // MoveFileW publishes the complete file atomically without replacing an existing target.
    let temp: Vec<_> = temp.as_os_str().encode_wide().chain([0]).collect();
    let target: Vec<_> = target.as_os_str().encode_wide().chain([0]).collect();
    if unsafe { MoveFileW(temp.as_ptr(), target.as_ptr()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub const SHELF_LIMIT: usize = 32;
pub const NOTES_LIMIT: usize = 50;

pub fn shelf_path() -> PathBuf {
    app_data_dir().join("shelf.toml")
}

pub fn notes_path() -> PathBuf {
    app_data_dir().join("notes.toml")
}

pub fn widgets_path() -> PathBuf {
    app_data_dir().join("widgets.toml")
}

pub fn secrets_path() -> PathBuf {
    app_data_dir().join("secrets.toml")
}

pub fn todos_path() -> PathBuf {
    app_data_dir().join("todos.toml")
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct TodoItem {
    pub id: String,
    pub text: String,
    pub done: bool,
    pub created_at: u64,
}

#[derive(Default, Deserialize)]
struct TodoStore {
    todos: Vec<TodoItem>,
}

pub fn load_todos() -> Vec<TodoItem> {
    load_store::<TodoStore>(todos_path()).todos
}

pub fn save_todos(todos: &[TodoItem]) -> Result<(), String> {
    #[derive(Serialize)]
    struct Store<'a> {
        todos: &'a [TodoItem],
    }
    save_store(todos_path(), &Store { todos })
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct WidgetStore {
    widgets: Vec<WidgetInstanceConfig>,
}

pub fn load_widget_configs() -> Vec<WidgetInstanceConfig> {
    migrate_legacy_appdata_if_needed();
    let mut store: WidgetStore = load_store(widgets_path());
    for widget in &mut store.widgets {
        widget.sanitize();
    }
    store.widgets
}

pub fn load_widget_config(plugin_id: &str) -> WidgetInstanceConfig {
    let widgets = load_widget_configs();
    let index = widgets
        .iter()
        .position(|widget| widget.plugin_id == plugin_id && widget.instance_id.is_none())
        .or_else(|| {
            widgets
                .iter()
                .position(|widget| widget.plugin_id == plugin_id)
        });
    index
        .and_then(|index| widgets.into_iter().nth(index))
        .unwrap_or_else(|| WidgetInstanceConfig {
            plugin_id: plugin_id.to_owned(),
            ..WidgetInstanceConfig::default()
        })
}

pub fn save_widget_config(cfg: &WidgetInstanceConfig) -> Result<(), String> {
    migrate_legacy_appdata_if_needed();
    save_widget_at(widgets_path(), cfg)
}

fn save_widget_at(path: PathBuf, cfg: &WidgetInstanceConfig) -> Result<(), String> {
    validate_widget(cfg)?;
    let _lock = lock_widget_store(&path)?;
    update_widget_store(path, cfg)
}

fn validate_widget(cfg: &WidgetInstanceConfig) -> Result<(), String> {
    if cfg.plugin_id.trim().is_empty()
        && cfg
            .widget_kind
            .as_deref()
            .is_none_or(|kind| kind.trim().is_empty())
    {
        return Err("Missing widget plugin ID or built-in kind.".into());
    }
    if cfg
        .instance_id
        .as_deref()
        .is_some_and(|id| id.trim().is_empty())
    {
        return Err("Widget instance ID is blank.".into());
    }
    Ok(())
}

fn lock_widget_store(path: &Path) -> Result<fs::File, String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    // Keep a separate lock file so atomic replacement does not change the locked file.
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))
        .map_err(|error| error.to_string())?;
    lock.lock().map_err(|error| error.to_string())?;
    Ok(lock)
}

fn update_widget_store(path: PathBuf, cfg: &WidgetInstanceConfig) -> Result<(), String> {
    let mut store: WidgetStore = match fs::read_to_string(&path) {
        Ok(raw) => toml::from_str(&raw).map_err(|error| error.to_string())?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => WidgetStore::default(),
        Err(error) => return Err(error.to_string()),
    };
    let mut cfg = cfg.clone();
    cfg.sanitize();
    if let Some(existing) = store
        .widgets
        .iter_mut()
        .find(|entry| match &cfg.instance_id {
            Some(id) => entry.instance_id.as_ref() == Some(id),
            None => {
                entry.instance_id.is_none()
                    && entry.plugin_id == cfg.plugin_id
                    && entry.widget_kind == cfg.widget_kind
            }
        })
    {
        *existing = cfg;
    } else {
        store.widgets.push(cfg);
    }
    save_store(path, &store)
}

pub fn load_shelf() -> Vec<crate::ShelfItem> {
    let mut store: ShelfStore = load_store(shelf_path());
    store.items.truncate(SHELF_LIMIT);
    store.items
}

pub fn save_shelf(items: &[crate::ShelfItem]) -> Result<(), String> {
    #[derive(Serialize)]
    struct Store<'a> {
        items: &'a [crate::ShelfItem],
    }
    save_store(
        shelf_path(),
        &Store {
            items: &items[..items.len().min(SHELF_LIMIT)],
        },
    )
}

pub fn load_notes() -> Vec<crate::QuickNote> {
    let mut store: NotesStore = load_store(notes_path());
    store.notes.truncate(NOTES_LIMIT);
    store.notes
}

pub fn save_notes(notes: &[crate::QuickNote]) -> Result<(), String> {
    #[derive(Serialize)]
    struct Store<'a> {
        notes: &'a [crate::QuickNote],
    }
    save_store(
        notes_path(),
        &Store {
            notes: &notes[..notes.len().min(NOTES_LIMIT)],
        },
    )
}

fn load_store<T: serde::de::DeserializeOwned + Default>(path: PathBuf) -> T {
    fs::read_to_string(path)
        .ok()
        .and_then(|raw| toml::from_str(&raw).ok())
        .unwrap_or_default()
}

fn save_store(path: PathBuf, value: &impl Serialize) -> Result<(), String> {
    let text = toml::to_string_pretty(value).map_err(|error| error.to_string())?;
    save_store_text(&path, &text)
}

fn save_store_text(path: &Path, text: &str) -> Result<(), String> {
    StagedStore::write(path, text.as_bytes())?
        .replace(path)
        .map_err(|error| error.to_string())
}

struct StagedStore(PathBuf);

impl StagedStore {
    fn write(path: &Path, bytes: &[u8]) -> Result<Self, String> {
        use std::io::Write;

        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let temp = path.with_extension(temp_filename());
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let staged = Self(temp);
        let result = file.write_all(bytes).and_then(|()| file.sync_all());
        drop(file);
        result.map_err(|error| format!("{}: {error}", path.display()))?;
        Ok(staged)
    }

    fn replace(&self, path: &Path) -> io::Result<()> {
        fs::rename(&self.0, path)
    }
}

impl Drop for StagedStore {
    fn drop(&mut self) {
        if !self.0.as_os_str().is_empty() {
            let _ = fs::remove_file(&self.0);
        }
    }
}

fn replace_profile_modules(files: Vec<(PathBuf, String)>) -> Result<(), String> {
    let mut staged = Vec::with_capacity(files.len());
    for (path, contents) in files {
        let backup = match fs::read(&path) {
            Ok(previous) => Some(StagedStore::write(&path, &previous)?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(format!("{}: {error}", path.display())),
        };
        let next = StagedStore::write(&path, contents.as_bytes())?;
        staged.push((path, contents, next, backup));
    }
    for (index, (path, _, next, _)) in staged.iter().enumerate() {
        if let Err(error) = next.replace(path) {
            let mut failure = format!("{}: {error}", path.display());
            for (path, written, _, backup) in staged[..index].iter_mut().rev() {
                let rollback = match fs::read(&*path) {
                    Ok(bytes) if bytes == written.as_bytes() => match backup {
                        Some(backup) => backup.replace(path),
                        None => fs::remove_file(path.as_path()),
                    },
                    Ok(_) => continue, // A separate writer already replaced this file.
                    Err(error) => Err(error),
                };
                if let Err(error) = rollback {
                    use std::fmt::Write as _;
                    let _ = write!(failure, "\nRollback {}: {error}", path.display());
                    if let Some(backup) = backup {
                        let recovery_file = std::mem::take(&mut backup.0);
                        let _ = write!(failure, " (backup: {})", recovery_file.display());
                    }
                }
            }
            return Err(failure);
        }
    }
    Ok(())
}

pub fn plugin_settings_path() -> PathBuf {
    app_data_dir().join("plugin_settings.toml")
}

pub type PluginSettingsStore =
    std::collections::BTreeMap<String, std::collections::BTreeMap<String, toml::Value>>;

pub fn load_plugin_settings() -> PluginSettingsStore {
    migrate_legacy_appdata_if_needed();
    load_store(plugin_settings_path())
}

pub fn save_plugin_settings(store: &PluginSettingsStore) -> Result<(), String> {
    migrate_legacy_appdata_if_needed();
    save_store(plugin_settings_path(), store)
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ProfileBundle {
    schema_version: u32,
    config: Option<AppConfig>,
    widgets: Option<WidgetStore>,
    plugin_settings: Option<PluginSettingsStore>,
    notes: Option<NotesStore>,
    shelf: Option<ShelfStore>,
}

impl ProfileBundle {
    fn sanitize(&mut self) -> Result<(), String> {
        if self.schema_version != 1 {
            return Err(format!(
                "Unsupported profile schema {}",
                self.schema_version
            ));
        }
        if let Some(config) = &mut self.config {
            config.sanitize();
        }
        if let Some(store) = &mut self.widgets {
            for widget in &mut store.widgets {
                validate_widget(widget)?;
                widget.sanitize();
            }
        }
        if let Some(store) = &mut self.plugin_settings {
            for settings in store.values_mut() {
                settings.retain(|key, _| !credential_key(key));
                settings.values_mut().for_each(scrub_profile_value);
            }
        }
        if let Some(store) = &mut self.notes {
            store.notes.truncate(NOTES_LIMIT);
        }
        if let Some(store) = &mut self.shelf {
            store.items.truncate(SHELF_LIMIT);
        }
        Ok(())
    }

    fn count(&self) -> usize {
        [
            self.config.is_some(),
            self.widgets.is_some(),
            self.plugin_settings.is_some(),
            self.notes.is_some(),
            self.shelf.is_some(),
        ]
        .into_iter()
        .filter(|present| *present)
        .count()
    }
}

fn credential_key(key: &str) -> bool {
    let key: String = key
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    [
        "password",
        "passphrase",
        "passwd",
        "secret",
        "token",
        "apikey",
        "privatekey",
        "credential",
    ]
    .iter()
    .any(|word| key.contains(word))
}

fn scrub_profile_value(value: &mut toml::Value) {
    match value {
        toml::Value::Table(table) => {
            table.retain(|key, _| !credential_key(key));
            table
                .iter_mut()
                .for_each(|(_, value)| scrub_profile_value(value));
        }
        toml::Value::Array(items) => items.iter_mut().for_each(scrub_profile_value),
        _ => {}
    }
}

fn read_profile_module<T: serde::de::DeserializeOwned>(
    data: &Path,
    name: &str,
) -> Result<Option<T>, String> {
    match fs::read_to_string(data.join(name)) {
        Ok(raw) => toml::from_str(&raw)
            .map(Some)
            .map_err(|error| format!("{name}: {error}")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{name}: {error}")),
    }
}

/// Exports portable settings. Plugins must store credentials separately from their settings.
pub fn export_profile_bundle(dest: &Path) -> Result<usize, String> {
    migrate_legacy_appdata_if_needed();
    export_profile_at(&app_data_dir(), dest)
}

fn export_profile_at(data: &Path, dest: &Path) -> Result<usize, String> {
    let mut bundle = ProfileBundle {
        schema_version: 1,
        config: read_profile_module(data, "config.toml")?,
        widgets: read_profile_module(data, "widgets.toml")?,
        plugin_settings: read_profile_module(data, "plugin_settings.toml")?,
        notes: read_profile_module(data, "notes.toml")?,
        shelf: read_profile_module(data, "shelf.toml")?,
    };
    bundle.sanitize()?;
    save_store(dest.to_path_buf(), &bundle)?;
    Ok(bundle.count())
}

pub fn import_profile_bundle(src: &Path) -> Result<usize, String> {
    import_profile_at(src, &app_data_dir())
}

fn import_profile_at(src: &Path, data: &Path) -> Result<usize, String> {
    let mut bundle: ProfileBundle =
        toml::from_str(&fs::read_to_string(src).map_err(|error| error.to_string())?)
            .map_err(|error| error.to_string())?;
    bundle.sanitize()?;
    let modules = [
        (
            "widgets.toml",
            bundle.widgets.as_ref().map(toml::to_string_pretty),
        ),
        (
            "plugin_settings.toml",
            bundle.plugin_settings.as_ref().map(toml::to_string_pretty),
        ),
        (
            "notes.toml",
            bundle.notes.as_ref().map(toml::to_string_pretty),
        ),
        (
            "shelf.toml",
            bundle.shelf.as_ref().map(toml::to_string_pretty),
        ),
        (
            "config.toml",
            bundle.config.as_ref().map(toml::to_string_pretty),
        ),
    ];
    // Validate the whole bundle before changing any destination.
    let mut files = Vec::new();
    for (name, module) in modules {
        let Some(module) = module else { continue };
        let path = data.join(name);
        match fs::symlink_metadata(&path) {
            Ok(meta) if !meta.is_file() || is_linked_directory(&meta) => {
                return Err(format!("Invalid profile destination: {}", path.display()));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
        files.push((path, module.map_err(|error| error.to_string())?));
    }
    let _widget_lock = bundle
        .widgets
        .as_ref()
        .map(|_| lock_widget_store(&data.join("widgets.toml")))
        .transpose()?;
    replace_profile_modules(files)?;
    Ok(bundle.count())
}

pub fn load_config() -> AppConfig {
    migrate_legacy_appdata_if_needed();
    let path = config_path();
    let Ok(raw) = fs::read_to_string(&path) else {
        return AppConfig::default();
    };
    let mut cfg: AppConfig = toml::from_str(&raw).unwrap_or_default();
    cfg.sanitize();
    cfg
}

pub fn save_config(cfg: &AppConfig) -> Result<(), String> {
    let mut clean = cfg.clone();
    clean.sanitize();
    let path = config_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed to create config dir: {e}"))?;
    }
    let text =
        toml::to_string_pretty(&clean).map_err(|e| format!("Failed to serialize config: {e}"))?;
    fs::write(&path, text).map_err(|e| format!("Failed to write config: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_box_settings_default_and_round_trip() {
        let old: WidgetInstanceConfig = toml::from_str("plugin_id = 'desk-box'").unwrap();
        assert_eq!(old.file_view_mode, FileViewMode::Grid);
        assert_eq!(old.file_sort_mode, FileSortMode::Name);
        assert!(!old.auto_dock_edge);
        assert!(old.always_on_top);

        let updated: WidgetInstanceConfig = toml::from_str(
            "plugin_id = 'desk-box'\nfile_view_mode = 'list'\nfile_sort_mode = 'modified'\nauto_dock_edge = true",
        )
        .unwrap();
        assert_eq!(updated.file_view_mode, FileViewMode::List);
        assert_eq!(updated.file_sort_mode, FileSortMode::Modified);
        assert!(updated.auto_dock_edge);
        let serialized = toml::to_string(&updated).unwrap();
        assert_eq!(
            toml::from_str::<WidgetInstanceConfig>(&serialized).unwrap(),
            updated
        );
    }

    #[test]
    fn liuli_settings_default_for_old_configs_and_sanitize() {
        fn liuli(config: &AppConfig) -> (bool, f32, f32, f32, f32) {
            let p = &config.personalization;
            (
                p.liuli_dynamic_color,
                p.liuli_blur_strength,
                p.liuli_saturation,
                p.liuli_glass_opacity,
                p.liuli_rim_glow,
            )
        }

        let defaults = (true, 18.0, 1.60, 0.52, 1.0);
        assert_eq!(liuli(&AppConfig::default()), defaults);
        let mut config: AppConfig =
            toml::from_str("[personalization]\nglass_opacity = 0.7\nblur_downscale = 10").unwrap();
        assert_eq!(liuli(&config), defaults);
        assert_eq!(config.personalization.glass_opacity, 0.7);

        let p = &mut config.personalization;
        p.liuli_dynamic_color = false;
        p.liuli_blur_strength = 80.0;
        p.liuli_saturation = 0.0;
        p.liuli_glass_opacity = 1.0;
        p.liuli_rim_glow = -1.0;
        config.sanitize();
        assert_eq!(liuli(&config), (false, 36.0, 1.0, 0.88, 0.0));

        let p = &mut config.personalization;
        p.liuli_blur_strength = f32::NAN;
        p.liuli_saturation = f32::NAN;
        p.liuli_glass_opacity = f32::NAN;
        p.liuli_rim_glow = f32::NAN;
        config.sanitize();
        assert_eq!(liuli(&config), (false, 18.0, 1.60, 0.52, 1.0));
    }

    #[test]
    fn old_plugin_config_and_partial_widget_entries_keep_defaults() {
        let config: AppConfig =
            toml::from_str("[plugins]\ndisabled_plugin_ids = ['com.example.status_card']").unwrap();
        assert_eq!(config.plugins, PluginsConfig::default());
        let config: WidgetInstanceConfig =
            toml::from_str("plugin_id = 'com.example.card'").unwrap();
        assert_eq!(config.theme, WidgetTheme::LiquidGlassDark);
        assert_eq!(config.opacity, 0.84);
        assert!(config.always_on_top);
        for (index, theme) in WidgetTheme::ALL.into_iter().enumerate() {
            assert_eq!(theme.next(), WidgetTheme::ALL[(index + 1) % 5]);
        }
    }

    #[test]
    fn widget_store_preserves_other_widgets_and_sanitizes_updates() {
        let dir = std::env::temp_dir().join(format!(
            "xz-widget-store-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = dir.join("widgets.toml");
        let mut first = WidgetInstanceConfig {
            plugin_id: "com.example.first".into(),
            x: Some(-200),
            opacity: 1.0,
            ..WidgetInstanceConfig::default()
        };
        let second = WidgetInstanceConfig {
            plugin_id: "com.example.second".into(),
            theme: WidgetTheme::FrostedSplit,
            ..WidgetInstanceConfig::default()
        };
        std::thread::scope(|scope| {
            scope.spawn(|| save_widget_at(path.clone(), &first).unwrap());
            scope.spawn(|| save_widget_at(path.clone(), &second).unwrap());
        });
        let store: WidgetStore = load_store(path.clone());
        assert_eq!(store.widgets.len(), 2);
        first.sanitize();
        assert!(store.widgets.contains(&first));
        assert!(store.widgets.contains(&second));

        first.collapsed = true;
        first.opacity = f32::NAN;
        save_widget_at(path.clone(), &first).unwrap();
        let store: WidgetStore = load_store(path);
        first.sanitize();
        assert_eq!(store.widgets.len(), 2);
        assert!(store.widgets.contains(&first));
        assert!(store.widgets.contains(&second));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn widget_store_preserves_explicit_instances_of_the_same_kind() {
        let dir = migration_test_dir("widget-instances");
        let path = dir.join("widgets.toml");
        for (id, edge) in [("first", DockEdge::Left), ("second", DockEdge::Right)] {
            save_widget_at(
                path.clone(),
                &WidgetInstanceConfig {
                    instance_id: Some(id.into()),
                    widget_kind: Some("builtin.file_box".into()),
                    dock_edge: Some(edge),
                    folder_path: Some("D:/Workspace".into()),
                    auto_start: true,
                    ..WidgetInstanceConfig::default()
                },
            )
            .unwrap();
        }
        let store: WidgetStore = load_store(path.clone());
        assert_eq!(store.widgets.len(), 2);
        assert_eq!(store.widgets[0].dock_edge, Some(DockEdge::Left));
        assert_eq!(store.widgets[1].dock_edge, Some(DockEdge::Right));
        assert!(store
            .widgets
            .iter()
            .all(|widget| widget.grid_snap && widget.auto_start));
        fs::remove_file(path.with_extension("lock")).unwrap();
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn app_root_prefers_override_then_explicit_portability_then_shared_config() {
        let root = migration_test_dir("portable");
        fs::create_dir_all(&root).unwrap();
        let home = root.join("custom");
        let exe = root.join("xz-island.exe");
        let config = root.join("roaming");
        let resolve = |home: Option<&Path>, exe: &Path, writable, portable| {
            resolve_app_root(home, Some(exe), writable, portable, Some(&config), None)
        };
        assert_eq!(resolve(None, &exe, true, false), config.join("XzIsland"));
        assert_eq!(
            resolve(None, &root.join("v2/xz-island.exe"), true, false),
            config.join("XzIsland")
        );
        assert_eq!(resolve(None, &exe, true, true), root);
        fs::write(root.join("portable.flag"), "").unwrap();
        assert_eq!(resolve(None, &exe, true, false), root);
        assert_eq!(resolve(Some(&home), &exe, true, true), home);
        assert_eq!(resolve(None, &exe, false, true), config.join("XzIsland"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn app_root_falls_back_for_read_only_and_cargo_test_directories() {
        let local = std::path::Path::new("local");
        for (exe, writable) in [
            ("protected/xz-island.exe", false),
            ("target/debug/deps/test.exe", true),
        ] {
            assert_eq!(
                resolve_app_root(
                    None,
                    Some(Path::new(exe)),
                    writable,
                    true,
                    None,
                    Some(local)
                ),
                local.join("XzIsland")
            );
        }
        assert_eq!(
            resolve_app_root(None, None, false, false, None, None),
            PathBuf::from(".")
        );
    }

    #[test]
    fn public_plugin_settings_respect_xzisland_home() {
        const CHILD: &str = "XZISLAND_TEST_PLUGIN_SETTINGS_CHILD";
        if std::env::var_os(CHILD).is_some() {
            let expected = PathBuf::from(std::env::var_os("XZISLAND_HOME").unwrap());
            assert_eq!(app_root_dir(), expected);
            assert_eq!(
                plugin_settings_path(),
                expected.join("data/plugin_settings.toml")
            );
            let store: PluginSettingsStore = toml::from_str("[example]\nsize = 42").unwrap();
            save_plugin_settings(&store).unwrap();
            assert_eq!(load_plugin_settings(), store);
            let profile = expected.join("profile.toml");
            assert_eq!(export_profile_bundle(&profile).unwrap(), 1);
            save_plugin_settings(&PluginSettingsStore::default()).unwrap();
            assert_eq!(import_profile_bundle(&profile).unwrap(), 1);
            assert_eq!(load_plugin_settings(), store);
            return;
        }
        let root = migration_test_dir("plugin-home");
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "config::tests::public_plugin_settings_respect_xzisland_home",
            ])
            .env("XZISLAND_HOME", &root)
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn profile_round_trip_validates_modules_and_omits_credentials() {
        let root = migration_test_dir("profile");
        let data = root.join("old");
        let restored = root.join("restored");
        let bundle = root.join("profile.toml");
        let mut config = AppConfig::default();
        config.notifications.imap_user = "account@example.com".into();
        config.personalization.hover_delay_ms = 10_000;
        save_store(data.join("config.toml"), &config).unwrap();
        save_store(data.join("widgets.toml"), &WidgetStore::default()).unwrap();
        save_store(data.join("notes.toml"), &NotesStore::default()).unwrap();
        save_store(data.join("shelf.toml"), &ShelfStore::default()).unwrap();
        let plugin: PluginSettingsStore = toml::from_str(
            "[demo]\ncolor = 'blue'\napi_token = 'private'\n[demo.nested]\npassword = 'private'\nrows = [1, 2]",
        ).unwrap();
        let plugin_path = data.join("plugin_settings.toml");
        save_store(plugin_path.clone(), &PluginSettingsStore::default()).unwrap();
        save_store(plugin_path.clone(), &plugin).unwrap();
        assert_eq!(load_store::<PluginSettingsStore>(plugin_path), plugin);
        fs::write(data.join("secrets.toml"), "private").unwrap();
        fs::write(data.join("secrets.dpapi"), "private").unwrap();
        assert_eq!(export_profile_at(&data, &bundle).unwrap(), 5);
        assert!(!fs::read_to_string(&bundle).unwrap().contains("private"));
        assert_eq!(import_profile_at(&bundle, &restored).unwrap(), 5);
        assert_eq!(
            load_store::<AppConfig>(restored.join("config.toml"))
                .notifications
                .imap_user,
            "account@example.com"
        );
        assert_eq!(
            load_store::<AppConfig>(restored.join("config.toml"))
                .personalization
                .hover_delay_ms,
            500
        );
        let plugin = load_store::<PluginSettingsStore>(restored.join("plugin_settings.toml"));
        assert_eq!(plugin["demo"]["color"].as_str(), Some("blue"));
        assert_eq!(
            plugin["demo"]["nested"]["rows"].as_array().unwrap().len(),
            2
        );
        assert!(!restored.join("secrets.toml").exists());

        fs::write(
            &bundle,
            "schema_version = 1\n[config]\n[widgets]\nwidgets = false",
        )
        .unwrap();
        assert!(import_profile_at(&bundle, &restored).is_err());
        assert_eq!(
            load_store::<AppConfig>(restored.join("config.toml"))
                .notifications
                .imap_user,
            "account@example.com"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[cfg(windows)]
    fn profile_import_rolls_back_when_a_destination_is_locked() {
        use std::os::windows::fs::OpenOptionsExt;

        let root = migration_test_dir("locked-profile");
        fs::create_dir_all(&root).unwrap();
        let notes = root.join("notes.toml");
        let shelf = root.join("shelf.toml");
        fs::write(&notes, "old notes").unwrap();
        fs::write(&shelf, "old shelf").unwrap();
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&shelf)
            .unwrap();
        assert!(replace_profile_modules(vec![
            (notes.clone(), "new notes".into()),
            (shelf.clone(), "new shelf".into())
        ])
        .is_err());
        assert_eq!(fs::read_to_string(notes).unwrap(), "old notes");
        assert_eq!(fs::read_to_string(shelf).unwrap(), "old shelf");
        drop(held);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn migration_copies_old_executable_data_and_keeps_existing_plugins() {
        let root = migration_test_dir("old-exe");
        let exe = root.join("v1");
        let roaming = root.join("XzIsland");
        fs::create_dir_all(exe.join("data/lyrics")).unwrap();
        fs::create_dir_all(exe.join("plugins/demo")).unwrap();
        fs::create_dir_all(roaming.join("plugins/demo")).unwrap();
        fs::write(exe.join("data/lyrics/song.lrc"), "lyrics").unwrap();
        fs::write(exe.join("plugins/demo/asset"), "old plugin").unwrap();
        fs::write(exe.join("plugins/demo/extra"), "missing plugin file").unwrap();
        fs::write(roaming.join("plugins/demo/asset"), "keep").unwrap();
        let names = [
            "config.toml",
            "widgets.toml",
            "secrets.toml",
            "secrets.dpapi",
            "plugin_settings.toml",
        ];
        for name in names {
            fs::write(exe.join("data").join(name), name).unwrap();
        }
        fs::write(roaming.join("notes.toml"), "flat notes").unwrap();
        assert!(migrate_sources(
            [
                (exe.join("data").as_path(), exe.join("plugins").as_path()),
                (roaming.as_path(), roaming.join("plugins").as_path()),
            ],
            &roaming
        ));
        assert_eq!(
            fs::read_to_string(roaming.join("data/notes.toml")).unwrap(),
            "flat notes"
        );
        for name in names {
            assert_eq!(
                fs::read_to_string(roaming.join("data").join(name)).unwrap(),
                name
            );
            assert!(exe.join("data").join(name).is_file());
        }
        assert_eq!(
            fs::read_to_string(roaming.join("data/lyrics/song.lrc")).unwrap(),
            "lyrics"
        );
        assert_eq!(
            fs::read_to_string(roaming.join("plugins/demo/asset")).unwrap(),
            "keep"
        );
        assert_eq!(
            fs::read_to_string(roaming.join("plugins/demo/extra")).unwrap(),
            "missing plugin file"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn data_and_plugin_paths_use_the_app_root() {
        assert_eq!(app_data_dir(), app_root_dir().join("data"));
        assert_eq!(config_path(), app_data_dir().join("config.toml"));
        assert_eq!(shelf_path(), app_data_dir().join("shelf.toml"));
        assert_eq!(notes_path(), app_data_dir().join("notes.toml"));
        assert_eq!(todos_path(), app_data_dir().join("todos.toml"));
        assert_eq!(secrets_path(), app_data_dir().join("secrets.toml"));
        assert_eq!(lyrics_dir(), app_data_dir().join("lyrics"));
        assert_eq!(
            plugin_settings_path(),
            app_data_dir().join("plugin_settings.toml")
        );
        let expected_plugins = std::env::var_os("XZISLAND_PLUGINS_DIR")
            .filter(|path| !path.is_empty())
            .map_or_else(|| app_root_dir().join("plugins"), PathBuf::from);
        assert_eq!(plugins_dir(), expected_plugins);
    }

    #[test]
    fn migration_copies_nested_files_and_preserves_existing_and_legacy_data() {
        let roots = migration_test_dir("copy");
        let legacy = roots.join("legacy");
        let new = roots.join("new");
        fs::create_dir_all(legacy.join("lyrics")).unwrap();
        fs::create_dir_all(legacy.join("plugins/demo/assets")).unwrap();
        fs::create_dir_all(new.join("data")).unwrap();
        fs::write(legacy.join("config.toml"), "config").unwrap();
        fs::write(legacy.join("shelf.toml"), "old shelf").unwrap();
        fs::write(legacy.join("notes.toml"), "notes").unwrap();
        fs::write(legacy.join("lyrics/song.lrc"), "lyrics").unwrap();
        fs::write(legacy.join("plugins/demo/assets/sample"), "asset").unwrap();
        fs::write(new.join("data/shelf.toml"), "new shelf").unwrap();
        assert!(migrate_legacy_dir(&legacy, &new));
        assert_eq!(
            fs::read_to_string(new.join("data/config.toml")).unwrap(),
            "config"
        );
        assert_eq!(
            fs::read_to_string(new.join("data/shelf.toml")).unwrap(),
            "new shelf"
        );
        assert_eq!(
            fs::read_to_string(new.join("data/notes.toml")).unwrap(),
            "notes"
        );
        assert_eq!(
            fs::read_to_string(new.join("data/lyrics/song.lrc")).unwrap(),
            "lyrics"
        );
        assert_eq!(
            fs::read_to_string(new.join("plugins/demo/assets/sample")).unwrap(),
            "asset"
        );
        assert_eq!(
            fs::read_to_string(legacy.join("shelf.toml")).unwrap(),
            "old shelf"
        );
        fs::write(legacy.join("plugins/demo/new-file"), "late").unwrap();
        assert!(!migrate_legacy_dir(&legacy, &new));
        assert!(!new.join("plugins/demo/new-file").exists());
        std::fs::remove_dir_all(roots).unwrap();
    }

    #[test]
    fn migration_skips_missing_and_equivalent_roots() {
        let roots = migration_test_dir("skip");
        fs::create_dir_all(&roots).unwrap();
        fs::write(roots.join("config.toml"), "config").unwrap();
        assert!(migrate_legacy_dir(&roots, &roots.join(".")));
        assert_eq!(
            fs::read_to_string(roots.join("data/config.toml")).unwrap(),
            "config"
        );
        assert!(!migrate_legacy_dir(
            &roots.join("missing"),
            &roots.join("new")
        ));
        std::fs::remove_dir_all(roots).unwrap();
    }

    #[test]
    fn migration_can_retry_when_a_target_directory_is_blocked() {
        let roots = migration_test_dir("retry");
        let legacy = roots.join("legacy");
        let new = roots.join("new");
        fs::create_dir_all(legacy.join("lyrics")).unwrap();
        fs::create_dir_all(new.join("data")).unwrap();
        fs::write(legacy.join("config.toml"), "config").unwrap();
        fs::write(legacy.join("lyrics/song.lrc"), "lyrics").unwrap();
        fs::write(new.join("data/lyrics"), "obstruction").unwrap();
        assert!(!migrate_legacy_dir(&legacy, &new));
        assert!(!new.join("data/config.toml").exists());
        fs::remove_file(new.join("data/lyrics")).unwrap();
        assert!(migrate_legacy_dir(&legacy, &new));
        assert_eq!(
            fs::read_to_string(new.join("data/config.toml")).unwrap(),
            "config"
        );
        assert_eq!(
            fs::read_to_string(new.join("data/lyrics/song.lrc")).unwrap(),
            "lyrics"
        );
        std::fs::remove_dir_all(roots).unwrap();
    }

    fn migration_test_dir(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "xz-core-migration-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn batch_one_toolbox_and_fonts_migrate_and_round_trip() {
        let mut legacy: AppConfig =
            toml::from_str("[[personalization.peek_bar.items]]\nkind = 'clock'\nenabled = true")
                .unwrap();
        legacy.sanitize();
        assert_eq!(legacy.toolbox, ToolboxConfig::default());
        assert_eq!(legacy.toolbox.pomodoro_default_minutes, 25);
        assert_eq!(legacy.personalization.font_preset, FontPreset::ModernMix);
        assert!(legacy.personalization.custom_font_family.is_empty());
        assert_eq!(legacy.personalization.peek_bar.items.len(), 14);
        assert_eq!(
            legacy.personalization.peek_bar.items[0].kind,
            PeekModuleKind::Clock
        );
        let mut custom: AppConfig = toml::from_str("[personalization]\nsettings_ui_theme = 'frosted-split'\nfont_preset = 'custom'\n[toolbox]\nenable_pomodoro = false\npomodoro_default_minutes = 200").unwrap();
        custom.personalization.custom_font_family = format!("  {}  ", "字".repeat(65));
        custom.sanitize();
        assert_eq!(
            custom.personalization.settings_ui_theme,
            SettingsUiTheme::FrostedSplit
        );
        assert_eq!(custom.personalization.custom_font_family, "字".repeat(64));
        assert_eq!(custom.toolbox.pomodoro_default_minutes, 180);
        assert!(!custom.toolbox.enable_pomodoro);
        assert!(custom.toolbox.enable_scratchpad);
        assert_eq!(
            toml::from_str::<AppConfig>(&toml::to_string(&custom).unwrap()).unwrap(),
            custom
        );
        for (name, preset) in [
            ("modern-mix", FontPreset::ModernMix),
            ("noto-sans", FontPreset::NotoSans),
            ("system-classic", FontPreset::SystemClassic),
            ("custom", FontPreset::Custom),
        ] {
            assert_eq!(
                toml::from_str::<PersonalizationConfig>(&format!("font_preset = '{name}'"))
                    .unwrap()
                    .font_preset,
                preset
            );
        }
    }

    #[test]
    fn toolbox_stores_replace_existing_files_and_handle_malformed_toml() {
        let dir = std::env::temp_dir().join(format!(
            "xz-island-stores-{}-{}",
            std::process::id(),
            crate::unix_time_ms()
        ));
        let path = dir.join("notes.toml");
        assert!(load_store::<NotesStore>(path.clone()).notes.is_empty());
        let mut store = NotesStore {
            notes: vec![crate::QuickNote {
                id: "one".into(),
                text: "第一行\n第二行".into(),
                done: false,
                created_ms: 12,
            }],
        };
        save_store(path.clone(), &store).unwrap();
        assert_eq!(load_store::<NotesStore>(path.clone()).notes, store.notes);
        store.notes[0].done = true;
        save_store(path.clone(), &store).unwrap();
        assert_eq!(load_store::<NotesStore>(path.clone()).notes, store.notes);
        fs::write(&path, "[invalid").unwrap();
        assert!(load_store::<NotesStore>(path.clone()).notes.is_empty());
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn lyrics_and_pure_black_settings_round_trip() {
        let defaults: AppConfig = toml::from_str("[personalization]").unwrap();
        assert!(defaults.personalization.enable_online_lyrics);
        assert_eq!(
            defaults.personalization.settings_ui_theme,
            SettingsUiTheme::FrostedSplit
        );

        let mut config = AppConfig::default();
        config.personalization.settings_ui_theme = SettingsUiTheme::PureBlack;
        config.personalization.enable_online_lyrics = false;
        let raw = toml::to_string(&config).unwrap();
        assert!(raw.contains("settings_ui_theme = \"pure-black\""));
        assert!(raw.contains("enable_online_lyrics = false"));
        assert_eq!(toml::from_str::<AppConfig>(&raw).unwrap(), config);
    }

    #[test]
    fn config_round_trips_and_clamps_bounds() {
        let mut cfg = AppConfig::default();
        cfg.personalization.island_width = 999.0;
        cfg.performance.fps_mode = FpsMode::Manual(500);
        cfg.sanitize();
        let p = &cfg.personalization;
        assert_eq!(p.island_width, 960.0);
        assert_eq!(
            [p.dormant_width, p.hover_width, p.expanded_width],
            [p.island_width; 3]
        );
        assert_eq!(cfg.performance.fps_mode, FpsMode::Manual(240));

        let raw = toml::to_string_pretty(&cfg).unwrap();
        let parsed: AppConfig = toml::from_str(&raw).unwrap();
        assert_eq!(parsed, cfg);
    }

    #[test]
    fn peek_bar_round_trips_as_kebab_case() {
        let config = PeekBarConfig::default();
        let raw = toml::to_string(&config).unwrap();
        let names: Vec<_> = raw
            .lines()
            .filter_map(|line| line.strip_prefix("kind = "))
            .collect();
        assert_eq!(
            names,
            [
                r#""mini-media""#,
                r#""waveform""#,
                r#""cpu""#,
                r#""gpu""#,
                r#""memory""#,
                r#""network""#,
                r#""microphone""#,
                r#""battery""#,
                r#""disk-io""#,
                r#""clock""#,
                r#""plugin-rings""#,
                r#""pomodoro""#,
                r#""bluetooth-battery""#,
                r#""privacy""#,
            ]
        );
        assert_eq!(
            config
                .items
                .iter()
                .map(|item| item.enabled)
                .collect::<Vec<_>>(),
            [
                true, true, true, true, true, true, false, false, false, false, false, false,
                false, false
            ]
        );
        assert_eq!(toml::from_str::<PeekBarConfig>(&raw).unwrap(), config);
    }

    #[test]
    fn peek_bar_preserves_first_occurrence_and_backfills_in_default_order() {
        use PeekModuleKind::*;
        let clock = PeekModuleItem {
            kind: Clock,
            enabled: true,
            ..Clock.default_item()
        };
        let cpu = PeekModuleItem {
            kind: Cpu,
            enabled: false,
            ..Cpu.default_item()
        };
        let mut config = AppConfig::default();
        config.personalization.peek_bar.items = vec![clock, cpu, Cpu.default_item()];
        config.sanitize();
        let mut expected = vec![clock, cpu];
        expected.extend(
            PeekBarConfig::default()
                .items
                .into_iter()
                .filter(|item| !matches!(item.kind, Clock | Cpu))
                .map(|item| PeekModuleItem {
                    enabled: false,
                    ..item
                }),
        );
        assert_eq!(config.personalization.peek_bar.items, expected);
        config.sanitize();
        assert_eq!(config.personalization.peek_bar.items, expected);
    }

    #[test]
    fn theme_modes_round_trip_as_kebab_case() {
        for (mode, name) in [
            (ThemeMode::Auto, "auto"),
            (ThemeMode::PureBlack, "pure-black"),
            (ThemeMode::PureBlackGlass, "pure-black-glass"),
            (ThemeMode::Dark, "dark"),
            (ThemeMode::Light, "light"),
            (ThemeMode::LiquidGlass, "liquid-glass"),
        ] {
            let config = PersonalizationConfig {
                theme_mode: mode,
                ..Default::default()
            };
            let raw = toml::to_string(&config).unwrap();
            assert!(raw.contains(&format!("theme_mode = \"{name}\"")));
            assert_eq!(
                toml::from_str::<PersonalizationConfig>(&raw).unwrap(),
                config
            );
        }
    }

    #[test]
    fn settings_theme_and_home_layout_round_trip_as_kebab_case() {
        use HomeModuleKind::*;
        use QuickTileKind::*;

        let columns = [QuickTiles, Media, ClockTelemetry];
        let quick_tiles = [FocusMode, Mute, HoverExpand, ClickThrough];
        for (theme, name) in [
            (SettingsUiTheme::ObsidianGlass, "obsidian-glass"),
            (SettingsUiTheme::FluentMica, "fluent-mica"),
            (SettingsUiTheme::LiquidGlass, "liquid-glass"),
        ] {
            let mut config = AppConfig::default();
            config.personalization.settings_ui_theme = theme;
            config.personalization.home_layout = HomeLayoutConfig {
                columns,
                quick_tiles,
                ..Default::default()
            };
            let raw = toml::to_string(&config).unwrap();
            assert!(raw.contains(&format!("settings_ui_theme = \"{name}\"")));
            assert!(raw.contains("columns = [\"quick-tiles\", \"media\", \"clock-telemetry\"]"));
            assert!(raw.contains(
                "quick_tiles = [\"focus-mode\", \"mute\", \"hover-expand\", \"click-through\"]"
            ));
            assert_eq!(toml::from_str::<AppConfig>(&raw).unwrap(), config);
        }
    }

    #[test]
    fn liquid_glass_tones_round_trip_as_kebab_case() {
        for (tone, name) in [
            (LiquidGlassTone::Auto, "auto"),
            (LiquidGlassTone::Dark, "dark"),
            (LiquidGlassTone::Light, "light"),
        ] {
            let p = PersonalizationConfig {
                settings_liquid_tone: tone,
                ..Default::default()
            };
            let raw = toml::to_string(&p).unwrap();
            assert!(raw.contains(&format!("settings_liquid_tone = \"{name}\"")));
            assert_eq!(toml::from_str::<PersonalizationConfig>(&raw).unwrap(), p);
        }
    }

    #[test]
    fn unified_theme_sync_and_presets_remain_backward_compatible() {
        let legacy: AppConfig = toml::from_str(
            "[personalization]\nsettings_ui_theme = \"obsidian-glass\"\ntheme_mode = \"dark\"",
        )
        .unwrap();
        assert_eq!(
            legacy.personalization.settings_ui_theme.canonical(),
            SettingsUiTheme::FrostedSplit
        );
        assert!(legacy.personalization.sync_theme_with_island);

        let mut cfg = AppConfig::default();
        cfg.personalization
            .apply_unified_theme(CoreThemeFamily::LiquidGlass, LiquidGlassTone::Light);
        assert_eq!(
            cfg.personalization.settings_ui_theme,
            SettingsUiTheme::LiquidGlass
        );
        assert_eq!(cfg.personalization.theme_mode, ThemeMode::LiquidGlass);
        assert_eq!(
            cfg.personalization.island_liquid_tone,
            LiquidGlassTone::Light
        );

        cfg.personalization
            .apply_material_clarity_preset(MaterialClarityPreset::Light);
        assert_eq!(
            cfg.personalization.material_clarity_preset(),
            MaterialClarityPreset::Light
        );
        cfg.personalization
            .apply_island_size_preset(IslandSizePreset::Wide);
        assert_eq!(
            cfg.personalization.island_size_preset(),
            IslandSizePreset::Wide
        );
        cfg.display.apply_guard_sensitivity_preset(
            &mut cfg.personalization,
            GuardSensitivityPreset::Snappy,
        );
        assert_eq!(
            cfg.display
                .guard_sensitivity_preset(cfg.personalization.hover_delay_ms),
            GuardSensitivityPreset::Snappy
        );
    }

    #[test]
    fn sanitize_clamps_liquid_glass_parameters() {
        for (value, refraction, opacity) in [
            (-1.0, 0.0, 0.45),
            (2.0, 1.0, 0.92),
            (0.6, 0.6, 0.6),
            (f32::NAN, 0.75, 0.68),
        ] {
            let mut config = AppConfig::default();
            config.personalization.glass_refraction = value;
            config.personalization.settings_glass_opacity = value;
            config.sanitize();
            assert_eq!(config.personalization.glass_refraction, refraction);
            assert_eq!(config.personalization.settings_glass_opacity, opacity);
        }
    }

    #[test]
    fn sanitize_replaces_duplicate_slots_in_default_order() {
        use HomeModuleKind::*;
        use QuickTileKind::*;

        let mut config = AppConfig::default();
        config.personalization.home_layout = HomeLayoutConfig {
            columns: [ClockTelemetry, ClockTelemetry, Media],
            quick_tiles: [FocusMode, FocusMode, FocusMode, HoverExpand],
            ..Default::default()
        };
        config.sanitize();
        let mut expected = HomeLayoutConfig {
            columns: [ClockTelemetry, QuickTiles, Media],
            quick_tiles: [FocusMode, ClickThrough, Mute, HoverExpand],
            ..Default::default()
        };
        expected.sanitize();
        assert_eq!(config.personalization.home_layout, expected);
        config.personalization.home_layout.sanitize();
        assert_eq!(config.personalization.home_layout, expected);
    }

    #[test]
    fn legacy_personalization_defaults_to_the_new_theme_and_layout() {
        use HomeModuleKind::*;
        use QuickTileKind::*;

        let config: AppConfig =
            toml::from_str("[personalization]\ntheme_mode = \"light\"").unwrap();
        let p = config.personalization;
        assert_eq!(p.theme_mode, ThemeMode::Light);
        assert_eq!(p.settings_ui_theme, SettingsUiTheme::FrostedSplit);
        assert_eq!(p.glass_refraction, 0.75);
        assert!(p.glass_specular_glint);
        assert_eq!(p.settings_liquid_tone, LiquidGlassTone::Dark);
        assert_eq!(p.settings_glass_opacity, 0.68);
        assert_eq!(p.home_layout.columns, [Media, ClockTelemetry, QuickTiles]);
        assert_eq!(p.peek_bar, PeekBarConfig::default());
        assert_eq!(
            p.home_layout.quick_tiles,
            [HoverExpand, ClickThrough, Mute, FocusMode]
        );
        assert_eq!(p.expanded_height, 276.0);
    }

    #[test]
    fn legacy_widths_deserialize_with_new_defaults() {
        let mut cfg: AppConfig = toml::from_str(
            "[personalization]\ndormant_width = 96.0\nhover_width = 356.0\nexpanded_width = 640.0",
        )
        .unwrap();
        assert_eq!(cfg.personalization.dormant_width, 96.0);
        assert_eq!(cfg.personalization.island_width, 560.0);
        assert_eq!(cfg.personalization.blur_downscale, 12);
        assert!(cfg.personalization.enable_liquid_motion);
        cfg.sanitize();
        let p = &cfg.personalization;
        assert_eq!(
            [p.dormant_width, p.hover_width, p.expanded_width],
            [560.0; 3]
        );
    }
}

#[cfg(test)]
mod v31_tests {
    use super::*;

    #[test]
    fn legacy_layout_migrates_with_the_original_enabled_order() {
        let mut cfg: AppConfig = toml::from_str(
            r#"
[personalization.home_layout]
columns = ["quick-tiles", "media", "clock-telemetry"]
[[personalization.peek_bar.items]]
kind = "clock"
enabled = true
"#,
        )
        .unwrap();
        cfg.sanitize();
        let p = &cfg.personalization;
        assert_eq!(p.clock, crate::ClockModuleConfig::default());
        assert_eq!(
            p.home_layout
                .modules
                .iter()
                .filter(|item| item.enabled)
                .map(|item| item.kind)
                .collect::<Vec<_>>(),
            [HomeModuleKind::Media, HomeModuleKind::ClockTelemetry]
        );
        assert_eq!(
            p.peek_bar.items.iter().filter(|item| item.enabled).count(),
            1
        );
        assert_eq!(p.peek_bar.items[0].size_tier, ModuleSizeTier::Auto);
        assert_eq!(p.peek_bar.items[0].width_weight, 1.);
        assert_eq!(
            toml::from_str::<AppConfig>(&toml::to_string(&cfg).unwrap()).unwrap(),
            cfg
        );
    }

    #[test]
    fn sanitization_recovers_disabled_drawer_entries_and_clamps_sizes() {
        let mut cfg: AppConfig = toml::from_str(
            r#"
[[personalization.home_layout.modules]]
kind = "notes"
enabled = false
width_weight = 10.0
[[personalization.home_layout.modules]]
kind = "notes"
enabled = true
[[personalization.peek_bar.items]]
kind = "cpu"
enabled = false
width_weight = -2.0
"#,
        )
        .unwrap();
        cfg.sanitize();
        let p = &cfg.personalization;
        assert_eq!(p.home_layout.modules.len(), 6);
        assert_eq!(p.home_layout.modules[0].width_weight, 2.8);
        assert_eq!(
            p.home_layout
                .modules
                .iter()
                .filter(|item| item.enabled)
                .map(|item| item.kind)
                .collect::<Vec<_>>(),
            [HomeModuleKind::Media, HomeModuleKind::ClockTelemetry]
        );
        assert_eq!(p.peek_bar.items.len(), 14);
        assert_eq!(p.peek_bar.items[0].width_weight, 0.6);
        let mut legacy: WidgetInstanceConfig = toml::from_str("plugin_id = 'cleaner'").unwrap();
        assert_eq!((legacy.width, legacy.height), (None, None));
        legacy.width = Some(900.);
        legacy.height = Some(12.);
        legacy.sanitize();
        assert_eq!((legacy.width, legacy.height), (Some(360.), Some(38.)));
    }
}
