use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeMode {
    Auto,
    Dark,
    Light,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum MonitorStrategy {
    Primary,
    ActiveCursor,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "mode", content = "fps", rename_all = "kebab-case")]
pub enum FpsMode {
    Auto,
    Manual(u32),
}

impl Default for FpsMode {
    fn default() -> Self {
        Self::Auto
    }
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
}

impl Default for PersonalizationConfig {
    fn default() -> Self {
        Self {
            dormant_width: 96.0,
            dormant_height: 6.0,
            hover_width: 356.0,
            hover_height: 38.0,
            expanded_width: 640.0,
            expanded_height: 308.0,
            ear_radius: 16.0,
            bottom_radius: 24.0,
            hover_delay_ms: 120,
            collapse_delay_ms: 380,
            glass_opacity: 0.78,
            theme_mode: ThemeMode::Dark,
            accent_hex: "#3B82F6".to_string(),
            enable_wheel_cycle: true,
            peek_on_activity: true,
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
        p.dormant_width = p.dormant_width.clamp(56.0, 220.0);
        p.dormant_height = p.dormant_height.clamp(4.0, 14.0);
        p.hover_width = p.hover_width.clamp(240.0, 520.0);
        p.hover_height = p.hover_height.clamp(32.0, 56.0);
        p.expanded_width = p.expanded_width.clamp(480.0, 860.0);
        p.expanded_height = p.expanded_height.clamp(240.0, 460.0);
        p.ear_radius = p.ear_radius.clamp(6.0, 28.0);
        p.bottom_radius = p.bottom_radius.clamp(12.0, 32.0);
        p.hover_delay_ms = p.hover_delay_ms.min(500);
        p.collapse_delay_ms = p.collapse_delay_ms.clamp(120, 2000);
        p.glass_opacity = p.glass_opacity.clamp(0.42, 0.96);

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
        cfg.personalization.dormant_width = 999.0;
        cfg.performance.fps_mode = FpsMode::Manual(500);
        cfg.sanitize();
        assert_eq!(cfg.personalization.dormant_width, 220.0);
        assert_eq!(cfg.performance.fps_mode, FpsMode::Manual(240));

        let raw = toml::to_string_pretty(&cfg).unwrap();
        let parsed: AppConfig = toml::from_str(&raw).unwrap();
        assert_eq!(parsed, cfg);
    }
}
