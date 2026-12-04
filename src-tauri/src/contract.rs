use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum IslandDisplayMode {
    #[serde(rename = "floating-pill")]
    FloatingPill,
    #[serde(rename = "docked-notch")]
    DockedNotch,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum IslandState {
    #[serde(rename = "idle")]
    Idle,
    #[serde(rename = "compact")]
    Compact,
    #[serde(rename = "expanded")]
    Expanded,
    #[serde(rename = "toast")]
    Toast,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum WidgetLayerMode {
    #[serde(rename = "desktop")]
    Desktop,
    #[serde(rename = "always-on-top")]
    AlwaysOnTop,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MonitorStrategy {
    #[serde(rename = "primary")]
    Primary,
    #[serde(rename = "active")]
    Active,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemeMode {
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "dark")]
    Dark,
    #[serde(rename = "light")]
    Light,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GlassTone {
    #[serde(rename = "dark")]
    Dark,
    #[serde(rename = "light")]
    Light,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum WallpaperPresetId {
    #[serde(rename = "obsidian-silk")]
    ObsidianSilk,
    #[serde(rename = "alpine-mist")]
    AlpineMist,
    #[serde(rename = "midnight-aurora")]
    MidnightAurora,
    #[serde(rename = "warm-daylight")]
    WarmDaylight,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PluginPermission {
    #[serde(rename = "media.read")]
    MediaRead,
    #[serde(rename = "media.control")]
    MediaControl,
    #[serde(rename = "system.stats")]
    SystemStats,
    #[serde(rename = "audio.control")]
    AudioControl,
    #[serde(rename = "notifications.read")]
    NotificationsRead,
    #[serde(rename = "clipboard.read")]
    ClipboardRead,
    #[serde(rename = "clipboard.write")]
    ClipboardWrite,
    #[serde(rename = "web.embed")]
    WebEmbed,
    #[serde(rename = "storage.local")]
    StorageLocal,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum WebCardKind {
    #[serde(rename = "pomodoro")]
    Pomodoro,
    #[serde(rename = "weather")]
    Weather,
    #[serde(rename = "iframe")]
    Iframe,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IslandCompactSurfaceSpec {
    pub enabled: bool,
    pub priority: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_width: Option<f64>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IslandExpandedSurfaceSpec {
    pub enabled: bool,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FloatingWidgetSurfaceSpec {
    pub enabled: bool,
    pub default_size: WidgetSize,
    pub default_layer: WidgetLayerMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resizable: Option<bool>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSurfaceConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub island_compact: Option<IslandCompactSurfaceSpec>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub island_expanded: Option<IslandExpandedSurfaceSpec>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub floating_widget: Option<FloatingWidgetSurfaceSpec>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub version: String,
    pub api_version: String,
    pub entry: String,
    pub surfaces: PluginSurfaceConfig,
    pub permissions: Vec<PluginPermission>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WidgetInstanceState {
    pub instance_id: String,
    pub plugin_id: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub monitor_id: Option<String>,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub layer_mode: WidgetLayerMode,
    pub collapsed: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IslandHitRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub dpr: f64,
    pub geometry_version: f64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorDescriptor {
    pub id: String,
    pub name: String,
    pub is_primary: bool,
    pub scale_factor: f64,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaSessionSnapshot {
    pub is_playing: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub source_app: String,
    pub duration_sec: f64,
    pub position_sec: f64,
    pub artwork_url: String,
    pub accent_hex: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemStatsSnapshot {
    pub cpu_percent: f64,
    pub memory_used_gb: f64,
    pub memory_total_gb: f64,
    pub download_mbps: f64,
    pub upload_mbps: f64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioEndpointState {
    pub volume_percent: u8,
    pub muted: bool,
    pub focus_mode: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationItem {
    pub id: String,
    pub app_id: String,
    pub app_name: String,
    pub title: String,
    pub body: String,
    pub timestamp_ms: u64,
    pub read: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardEntry {
    pub id: String,
    pub text: String,
    pub source_app: String,
    pub timestamp_ms: u64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebCardPreset {
    pub id: String,
    pub title: String,
    pub kind: WebCardKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostSettings {
    pub display_mode: IslandDisplayMode,
    pub theme_mode: ThemeMode,
    pub wallpaper_id: WallpaperPresetId,
    pub glass_opacity: f64,
    pub monitor_strategy: MonitorStrategy,
    pub enabled_plugin_ids: Vec<String>,
    pub muted_app_ids: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IslandSnapshot {
    pub settings: HostSettings,
    pub glass_tone: GlassTone,
    pub island_state: IslandState,
    pub active_plugin_id: String,
    pub fullscreen_active: bool,
    pub media: MediaSessionSnapshot,
    pub system_stats: SystemStatsSnapshot,
    pub audio: AudioEndpointState,
    pub notifications: Vec<NotificationItem>,
    pub active_toast: Option<NotificationItem>,
    pub clipboard: Vec<ClipboardEntry>,
    pub widgets: Vec<WidgetInstanceState>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WidgetSize {
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct HostSettingsPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_mode: Option<IslandDisplayMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme_mode: Option<ThemeMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wallpaper_id: Option<WallpaperPresetId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glass_opacity: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub monitor_strategy: Option<MonitorStrategy>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled_plugin_ids: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub muted_app_ids: Option<Vec<String>>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestValidationResult {
    pub valid: bool,
    pub errors: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebEmbedValidationResult {
    pub valid: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub normalized_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IslandSurfaceResolution {
    pub effective_state: IslandState,
    pub plugin_id: String,
}

pub fn validate_plugin_manifest(manifest: &PluginManifest) -> Result<(), Vec<String>> {
    static ID: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"^[a-z0-9]+(\.[a-z0-9-]+)+$").unwrap());
    static VERSION: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)^[0-9]+\.[0-9]+\.[0-9]+(-[a-z0-9.-]+)?$").unwrap()
    });

    let mut errors = Vec::new();
    if !ID.is_match(&manifest.id) {
        errors.push("Invalid plugin id: must follow reverse-DNS format.".into());
    }
    if manifest.name.trim().is_empty() {
        errors.push("Plugin name is required.".into());
    }
    if !VERSION.is_match(&manifest.version) {
        errors.push("Invalid plugin version: must be semver.".into());
    }
    if manifest.api_version != "1" {
        errors.push("Unsupported apiVersion: expected 1.".into());
    }

    let entry = manifest.entry.trim().replace('\\', "/");
    if entry.is_empty() {
        errors.push("Entry path is required.".into());
    } else if entry.starts_with('/')
        || entry.contains([':', '\0'])
        || entry
            .split('/')
            .any(|part| part.trim_end_matches(' ') == "..")
    {
        errors.push("Invalid entry path: must stay relative inside plugin root.".into());
    }

    let surfaces = &manifest.surfaces;
    if !(surfaces
        .island_compact
        .as_ref()
        .is_some_and(|surface| surface.enabled)
        || surfaces
            .island_expanded
            .as_ref()
            .is_some_and(|surface| surface.enabled)
        || surfaces
            .floating_widget
            .as_ref()
            .is_some_and(|surface| surface.enabled))
    {
        errors.push("At least one surface must be enabled.".into());
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn manifest_json() -> serde_json::Value {
        json!({
            "id": "com.xzisland.media",
            "name": "Media",
            "version": "0.1.0-beta.1",
            "apiVersion": "1",
            "entry": "dist/index.js",
            "surfaces": {
                "islandCompact": { "enabled": true, "priority": 2.0, "minWidth": 160.0 },
                "floatingWidget": {
                    "enabled": false, "defaultSize": { "width": 320.0, "height": 180.0 },
                    "defaultLayer": "always-on-top"
                }
            },
            "permissions": ["media.read", "media.control", "system.stats", "audio.control",
                "notifications.read", "clipboard.read", "clipboard.write", "web.embed", "storage.local"]
        })
    }

    #[test]
    fn manifest_round_trips_camel_case() {
        let json = manifest_json();
        let manifest: PluginManifest = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(serde_json::to_value(manifest).unwrap(), json);
    }

    #[test]
    fn validates_manifests_and_rejects_unsafe_entry_paths() {
        let mut manifest: PluginManifest = serde_json::from_value(manifest_json()).unwrap();
        assert_eq!(validate_plugin_manifest(&manifest), Ok(()));
        for entry in [
            "",
            "../main.js",
            "dir\\..\\main.js",
            "dir/.. /main.js",
            "/main.js",
            "C:main.js",
            "https://example.com/main.js",
            "\\\\server\\main.js",
        ] {
            manifest.entry = entry.into();
            assert!(validate_plugin_manifest(&manifest).is_err(), "{entry}");
        }

        manifest.entry = "dist/index.js".into();
        manifest.id = "Media".into();
        manifest.version = "latest".into();
        manifest.api_version = "2".into();
        manifest.surfaces.island_compact.as_mut().unwrap().enabled = false;
        assert_eq!(validate_plugin_manifest(&manifest).unwrap_err().len(), 4);
    }

    #[test]
    fn settings_patch_preserves_omitted_fields() {
        let json = json!({ "displayMode": "docked-notch", "glassOpacity": 0.64 });
        let patch: HostSettingsPatch = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(patch.display_mode, Some(IslandDisplayMode::DockedNotch));
        assert_eq!(patch.enabled_plugin_ids, None);
        assert_eq!(serde_json::to_value(patch).unwrap(), json);
    }
}
