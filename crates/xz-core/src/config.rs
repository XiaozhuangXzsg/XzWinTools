use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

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
    #[default]
    ObsidianGlass,
    FluentMica,
    LiquidGlass,
    #[serde(rename = "pure-black")]
    PureBlack,
    #[serde(rename = "frosted-split")]
    FrostedSplit,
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
    #[default]
    Dark,
    Light,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum HomeModuleKind {
    Media,
    ClockTelemetry,
    QuickTiles,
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

    fn default_item(self) -> PeekModuleItem {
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
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct PeekModuleItem {
    pub kind: PeekModuleKind,
    pub enabled: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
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
        self.items.retain(|item| {
            let Some(slot) = missing.iter_mut().find(|slot| **slot == Some(item.kind)) else {
                return false;
            };
            *slot = None;
            true
        });
        self.items.extend(
            missing
                .into_iter()
                .flatten()
                .map(PeekModuleKind::default_item),
        );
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

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct HomeLayoutConfig {
    pub columns: [HomeModuleKind; 3],
    pub quick_tiles: [QuickTileKind; 4],
}

impl Default for HomeLayoutConfig {
    fn default() -> Self {
        Self {
            columns: [
                HomeModuleKind::Media,
                HomeModuleKind::ClockTelemetry,
                HomeModuleKind::QuickTiles,
            ],
            quick_tiles: [
                QuickTileKind::HoverExpand,
                QuickTileKind::ClickThrough,
                QuickTileKind::Mute,
                QuickTileKind::FocusMode,
            ],
        }
    }
}

impl HomeLayoutConfig {
    pub fn sanitize(&mut self) {
        let defaults = Self::default();
        fill_duplicate_slots(&mut self.columns, defaults.columns);
        fill_duplicate_slots(&mut self.quick_tiles, defaults.quick_tiles);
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
    #[serde(default)]
    pub settings_liquid_tone: LiquidGlassTone,
    #[serde(default = "default_settings_glass_opacity")]
    pub settings_glass_opacity: f32,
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
            settings_liquid_tone: LiquidGlassTone::default(),
            settings_glass_opacity: default_settings_glass_opacity(),
            theme_mode: ThemeMode::Dark,
            accent_hex: "#3B82F6".to_string(),
            enable_wheel_cycle: true,
            peek_on_activity: true,
            settings_ui_theme: SettingsUiTheme::default(),
            home_layout: HomeLayoutConfig::default(),
            peek_bar: PeekBarConfig::default(),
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

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct PluginsConfig {
    pub disabled_plugin_ids: Vec<String>,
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
            enable_pomodoro: true,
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
        p.custom_font_family = p.custom_font_family.trim().chars().take(64).collect();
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
        p.settings_glass_opacity = clamp_or_default(
            p.settings_glass_opacity,
            0.45,
            0.92,
            default_settings_glass_opacity(),
        );
        p.home_layout.sanitize();
        p.peek_bar.sanitize();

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

pub fn app_data_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("XzIsland")
}

pub fn config_path() -> PathBuf {
    app_data_dir().join("config.toml")
}

pub fn plugins_dir() -> PathBuf {
    app_data_dir().join("plugins")
}

pub const SHELF_LIMIT: usize = 32;
pub const NOTES_LIMIT: usize = 50;

pub fn shelf_path() -> PathBuf {
    app_data_dir().join("shelf.toml")
}

pub fn notes_path() -> PathBuf {
    app_data_dir().join("notes.toml")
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
    use std::{
        io::Write,
        sync::atomic::{AtomicU64, Ordering},
    };

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    let text = toml::to_string_pretty(value).map_err(|error| error.to_string())?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let temp = path.with_extension(format!(
        "{}.{}.tmp",
        std::process::id(),
        NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
    ));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .map_err(|error| error.to_string())?;
    let result = file
        .write_all(text.as_bytes())
        .and_then(|()| file.sync_all());
    drop(file);
    let result = result.and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result.map_err(|error| error.to_string())
}

pub fn load_config() -> AppConfig {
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
            SettingsUiTheme::ObsidianGlass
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
        };
        let cpu = PeekModuleItem {
            kind: Cpu,
            enabled: false,
        };
        let mut config = AppConfig::default();
        config.personalization.peek_bar.items = vec![clock, cpu, Cpu.default_item()];
        config.sanitize();
        let mut expected = vec![clock, cpu];
        expected.extend(
            PeekBarConfig::default()
                .items
                .into_iter()
                .filter(|item| !matches!(item.kind, Clock | Cpu)),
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
        };
        config.sanitize();
        let expected = HomeLayoutConfig {
            columns: [ClockTelemetry, QuickTiles, Media],
            quick_tiles: [FocusMode, ClickThrough, Mute, HoverExpand],
        };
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
        assert_eq!(p.settings_ui_theme, SettingsUiTheme::ObsidianGlass);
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
