use std::{
    sync::{Arc, Mutex, MutexGuard},
    time::{SystemTime, UNIX_EPOCH},
};

use base64::{engine::general_purpose::STANDARD, Engine};
use tauri::{AppHandle, Emitter};

use crate::contract::*;

pub(crate) const MEDIA_PLUGIN: &str = "com.xzisland.media";
pub(crate) const SYSTEM_PLUGIN: &str = "com.xzisland.system";
pub(crate) const NOTIFICATIONS_PLUGIN: &str = "com.xzisland.notifications";
pub(crate) const QUICK_DECK_PLUGIN: &str = "com.xzisland.quick-deck";
pub(crate) const TRACK_COUNT: usize = 3;

#[derive(Clone, Default)]
pub(crate) struct AppState(Arc<Mutex<InnerState>>);

impl AppState {
    pub fn lock(&self) -> MutexGuard<'_, InnerState> {
        self.0.lock().expect("XzIsland state mutex poisoned")
    }

    pub fn update(&self, app: &AppHandle, change: impl FnOnce(&mut InnerState)) -> IslandSnapshot {
        let mut inner = self.lock();
        change(&mut inner);
        emit_snapshot(app, &inner.snapshot);
        inner.snapshot.clone()
    }
    pub fn update_if_changed(
        &self,
        app: &AppHandle,
        change: impl FnOnce(&mut InnerState) -> bool,
    ) -> IslandSnapshot {
        let mut inner = self.lock();
        if change(&mut inner) {
            emit_snapshot(app, &inner.snapshot);
        }
        inner.snapshot.clone()
    }
}

pub(crate) struct InnerState {
    pub snapshot: IslandSnapshot,
    pub hit_rect: Option<IslandHitRect>,
    pub track_index: usize,
    next_id: u64,
}

impl InnerState {
    pub fn next_id(&mut self, prefix: &str) -> String {
        self.next_id += 1;
        format!("{prefix}-{}", self.next_id)
    }
}

impl Default for InnerState {
    fn default() -> Self {
        let now = timestamp_ms();
        let mut media = sample_track(0);
        media.position_sec = 74.0;

        Self {
            snapshot: IslandSnapshot {
                settings: HostSettings {
                    display_mode: IslandDisplayMode::FloatingPill,
                    theme_mode: ThemeMode::Auto,
                    wallpaper_id: WallpaperPresetId::ObsidianSilk,
                    glass_opacity: 0.64,
                    monitor_strategy: MonitorStrategy::Primary,
                    enabled_plugin_ids: [
                        MEDIA_PLUGIN,
                        SYSTEM_PLUGIN,
                        NOTIFICATIONS_PLUGIN,
                        QUICK_DECK_PLUGIN,
                    ]
                    .map(String::from)
                    .to_vec(),
                    muted_app_ids: Vec::new(),
                },
                glass_tone: GlassTone::Dark,
                island_state: IslandState::Compact,
                active_plugin_id: MEDIA_PLUGIN.into(),
                fullscreen_active: false,
                media,
                system_stats: SystemStatsSnapshot {
                    cpu_percent: 18.0,
                    memory_used_gb: 12.6,
                    memory_total_gb: 32.0,
                    download_mbps: 36.4,
                    upload_mbps: 4.8,
                },
                audio: AudioEndpointState {
                    volume_percent: 64,
                    muted: false,
                    focus_mode: false,
                },
                notifications: vec![NotificationItem {
                    id: "n-init-1".into(),
                    app_id: "mail".into(),
                    app_name: "Outlook".into(),
                    title: "Phase 0 原型就绪".into(),
                    body: "顶部灵动岛支持点击展开、悬浮胶囊与贴顶伪刘海切换。".into(),
                    timestamp_ms: now.saturating_sub(45_000),
                    read: false,
                }],
                active_toast: None,
                clipboard: [
                    (
                        "npm.cmd run typecheck && npm.cmd run test",
                        "Windows Terminal",
                        120_000,
                    ),
                    (
                        "pebrel agent paste codex --from-file docs/HANDOFF.md --wait",
                        "Antigravity",
                        320_000,
                    ),
                    (
                        "rgba(18, 20, 26, 0.64) · blur(28px) saturate(180%)",
                        "DESIGN.md",
                        600_000,
                    ),
                ]
                .into_iter()
                .enumerate()
                .map(|(index, (text, source_app, age))| ClipboardEntry {
                    id: format!("clip-{}", index + 1),
                    text: text.into(),
                    source_app: source_app.into(),
                    timestamp_ms: now.saturating_sub(age),
                })
                .collect(),
                widgets: [
                    ("widget-system-default", SYSTEM_PLUGIN, 44.0),
                    ("widget-quick-deck-default", QUICK_DECK_PLUGIN, 780.0),
                ]
                .into_iter()
                .map(|(id, plugin, x)| sample_widget(id.into(), plugin.into(), x, 112.0))
                .collect(),
            },
            hit_rect: None,
            track_index: 0,
            next_id: 3,
        }
    }
}

pub(crate) fn emit_snapshot(app: &AppHandle, snap: &IslandSnapshot) {
    if let Err(error) = app.emit("xz://snapshot", snap) {
        eprintln!("Failed to emit XzIsland snapshot: {error}");
    }
}

pub(crate) fn timestamp_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub(crate) fn sample_track(index: usize) -> MediaSessionSnapshot {
    let (title, artist, album, source_app, duration_sec, accent_hex) = [
        (
            "Glass Horizon",
            "Hana Kimura",
            "Translucent Sessions",
            "Spotify",
            238.0,
            "#3B82F6",
        ),
        (
            "Nordic Morning",
            "Soren Lindqvist",
            "Fjord Echoes",
            "网易云音乐",
            196.0,
            "#0EA5E9",
        ),
        (
            "Paper Planes in Kyoto",
            "Kei Takahashi",
            "Rain & Cedar",
            "Apple Music",
            264.0,
            "#10B981",
        ),
    ][index];

    let artwork = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 120"><rect width="120" height="120" rx="22" fill="{accent_hex}"/><circle cx="60" cy="60" r="34" fill="#203043"/><circle cx="60" cy="60" r="10" fill="{accent_hex}"/></svg>"##
    );
    MediaSessionSnapshot {
        is_playing: true,
        title: title.into(),
        artist: artist.into(),
        album: album.into(),
        source_app: source_app.into(),
        duration_sec,
        position_sec: 0.0,
        artwork_url: format!("data:image/svg+xml;base64,{}", STANDARD.encode(artwork)),
        accent_hex: accent_hex.into(),
    }
}

pub(crate) fn sample_widget(
    instance_id: String,
    plugin_id: String,
    x: f64,
    y: f64,
) -> WidgetInstanceState {
    let (title, width, height, layer_mode) = match plugin_id.as_str() {
        SYSTEM_PLUGIN => ("系统状态与快捷控制", 336.0, 158.0, WidgetLayerMode::Desktop),
        QUICK_DECK_PLUGIN => (
            "快捷剪贴板 / 网页卡片",
            344.0,
            232.0,
            WidgetLayerMode::AlwaysOnTop,
        ),
        _ => (plugin_id.as_str(), 330.0, 180.0, WidgetLayerMode::Desktop),
    };
    WidgetInstanceState {
        instance_id,
        title: title.into(),
        plugin_id,
        monitor_id: None,
        x,
        y,
        width,
        height,
        layer_mode,
        collapsed: false,
    }
}
