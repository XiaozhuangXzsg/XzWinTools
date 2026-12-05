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
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SettingsUiTheme {
    #[default]
    ObsidianGlass,
    FluentMica,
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
}

impl PeekModuleKind {
    pub const ALL: [Self; 11] = [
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
    #[serde(default = "default_island_width")]
    pub island_width: f32,
    #[serde(default = "default_blur_downscale")]
    pub blur_downscale: u32,
    #[serde(default = "default_liquid_motion")]
    pub enable_liquid_motion: bool,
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

fn default_island_width() -> f32 {
    560.0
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
            island_width: default_island_width(),
            blur_downscale: default_blur_downscale(),
            enable_liquid_motion: default_liquid_motion(),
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
    pub fps_mode: FpsMode,
    pub dormant_zero_fps_sleep: bool,
    pub battery_saver_throttle: bool,
    pub fullscreen_pause: bool,
    pub show_perf_overlay: bool,
}

impl Default for PerformanceConfig {
    fn default() -> Self {
        Self {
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
    pub monitor_strategy: MonitorStrategy,
    pub hide_in_fullscreen: bool,
    pub click_through_when_dormant: bool,
}

impl Default for DisplayConfig {
    fn default() -> Self {
        Self {
            monitor_strategy: MonitorStrategy::Primary,
            hide_in_fullscreen: true,
            click_through_when_dormant: true,
        }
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
}

impl AppConfig {
    pub fn sanitize(&mut self) {
        let p = &mut self.personalization;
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
        p.home_layout.sanitize();
        p.peek_bar.sanitize();

        if let FpsMode::Manual(fps) = self.performance.fps_mode {
            self.performance.fps_mode = FpsMode::Manual(fps.clamp(24, 240));
        }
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
            ]
        );
        assert_eq!(
            config
                .items
                .iter()
                .map(|item| item.enabled)
                .collect::<Vec<_>>(),
            [true, true, true, true, true, true, false, false, false, false, false]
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
