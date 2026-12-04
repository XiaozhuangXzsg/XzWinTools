mod bridges;
pub mod contract;
mod plugin_runtime;
mod state;
#[cfg(windows)]
mod window_manager;

use bridges::{clipboard, media, system};

use contract::*;
use state::*;
use tauri::{async_runtime, AppHandle, Manager, State, Window};

#[tauri::command]
fn get_snapshot(host: State<'_, AppState>) -> IslandSnapshot {
    host.lock().snapshot.clone()
}

#[tauri::command]
fn set_island_state(
    app: AppHandle,
    host: State<'_, AppState>,
    state: IslandState,
    plugin_id: Option<String>,
) -> IslandSnapshot {
    host.update(&app, |inner| {
        let snapshot = &mut inner.snapshot;
        snapshot.island_state = state;
        if let Some(plugin_id) = plugin_id {
            snapshot.active_plugin_id = plugin_id;
        }
        if state == IslandState::Expanded {
            snapshot.active_toast = None;
        }
    })
}

#[tauri::command]
fn update_settings(
    app: AppHandle,
    host: State<'_, AppState>,
    patch: HostSettingsPatch,
) -> IslandSnapshot {
    let snapshot =
        host.update(&app, |inner| {
            let snapshot = &mut inner.snapshot;
            let settings = &mut snapshot.settings;
            if let Some(value) = patch.display_mode {
                settings.display_mode = value;
            }
            if let Some(value) = patch.theme_mode {
                settings.theme_mode = value;
            }
            if let Some(value) = patch.wallpaper_id {
                settings.wallpaper_id = value;
            }
            if let Some(value) = patch.glass_opacity {
                settings.glass_opacity = value.clamp(0.0, 1.0);
            }
            if let Some(value) = patch.monitor_strategy {
                settings.monitor_strategy = value;
            }
            if let Some(value) = patch.enabled_plugin_ids {
                settings.enabled_plugin_ids = value;
            }
            if let Some(value) = patch.muted_app_ids {
                settings.muted_app_ids = value;
            }
            snapshot.glass_tone = match (settings.theme_mode, settings.wallpaper_id) {
                (ThemeMode::Light, _)
                | (
                    ThemeMode::Auto,
                    WallpaperPresetId::AlpineMist | WallpaperPresetId::WarmDaylight,
                ) => GlassTone::Light,
                _ => GlassTone::Dark,
            };
        });
    #[cfg(windows)]
    if let Err(error) = window_manager::sync_island_window_geometry(&app, &host) {
        eprintln!("Failed to position XzIsland: {error}");
    }
    snapshot
}

#[tauri::command]
fn toggle_plugin_enabled(
    app: AppHandle,
    host: State<'_, AppState>,
    plugin_id: String,
) -> IslandSnapshot {
    host.update(&app, |inner| {
        let snapshot = &mut inner.snapshot;
        let enabled = &mut snapshot.settings.enabled_plugin_ids;
        if enabled.contains(&plugin_id) {
            enabled.retain(|id| id != &plugin_id);
            if snapshot.active_plugin_id == plugin_id {
                snapshot.active_plugin_id = enabled
                    .first()
                    .cloned()
                    .unwrap_or_else(|| MEDIA_PLUGIN.into());
            }
        } else {
            enabled.push(plugin_id);
        }
    })
}

#[tauri::command]
fn report_island_hit_rect(window: Window, host: State<'_, AppState>, rect: IslandHitRect) {
    if window.label() == "island-main"
        && [
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            rect.dpr,
            rect.geometry_version,
        ]
        .into_iter()
        .all(f64::is_finite)
        && rect.width >= 0.0
        && rect.height >= 0.0
        && rect.dpr > 0.0
    {
        host.lock().hit_rect = Some(rect);
    }
}

#[tauri::command]
async fn media_toggle_play_pause(app: AppHandle) -> IslandSnapshot {
    let host = app.state::<AppState>().inner().clone();
    media::control(app, host, media::Action::Toggle).await
}

#[tauri::command]
async fn media_next_track(app: AppHandle) -> IslandSnapshot {
    let host = app.state::<AppState>().inner().clone();
    media::control(app, host, media::Action::Next).await
}

#[tauri::command]
async fn media_prev_track(app: AppHandle) -> IslandSnapshot {
    let host = app.state::<AppState>().inner().clone();
    media::control(app, host, media::Action::Previous).await
}

#[tauri::command]
async fn media_seek(app: AppHandle, position_sec: f64) -> IslandSnapshot {
    let host = app.state::<AppState>().inner().clone();
    media::control(app, host, media::Action::Seek(position_sec)).await
}

#[tauri::command]
fn audio_set_volume(
    app: AppHandle,
    host: State<'_, AppState>,
    volume_percent: u8,
) -> IslandSnapshot {
    system::control(&app, &host, system::AudioAction::SetVolume(volume_percent))
}

#[tauri::command]
fn audio_toggle_mute(app: AppHandle, host: State<'_, AppState>) -> IslandSnapshot {
    system::control(&app, &host, system::AudioAction::ToggleMute)
}

#[tauri::command]
fn audio_toggle_focus_mode(app: AppHandle, host: State<'_, AppState>) -> IslandSnapshot {
    host.update(&app, |inner| {
        let audio = &mut inner.snapshot.audio;
        audio.focus_mode = !audio.focus_mode;
        if audio.focus_mode {
            inner.snapshot.active_toast = None;
        }
    })
}

#[tauri::command]
fn notifications_push_sample(
    app: AppHandle,
    host: State<'_, AppState>,
    preset: Option<String>,
) -> IslandSnapshot {
    host.update(&app, |inner| {
        let samples = ["wechat", "download", "mail"];
        let preset = preset
            .as_deref()
            .unwrap_or(samples[inner.snapshot.notifications.len() % samples.len()]);
        let (app_name, title, body) = match preset {
            "wechat" => (
                "微信",
                "产品设计评审",
                "新一批 Liquid Glass 圆角与对比度参数已确认，随时可以合入。",
            ),
            "download" => (
                "Edge",
                "rustup-init.exe 下载完成",
                "文件已保存至 Downloads 目录 (14.8 MB)。",
            ),
            "mail" => (
                "Outlook",
                "GitHub: PR #42 Ready",
                "feat(core): window hit-test rect & fullscreen detector passed CI.",
            ),
            _ => return,
        };
        if inner
            .snapshot
            .settings
            .muted_app_ids
            .iter()
            .any(|id| id == preset)
        {
            return;
        }

        let item = NotificationItem {
            id: inner.next_id("notif"),
            app_id: preset.into(),
            app_name: app_name.into(),
            title: title.into(),
            body: body.into(),
            timestamp_ms: timestamp_ms(),
            read: false,
        };
        let snapshot = &mut inner.snapshot;
        snapshot.notifications.insert(0, item.clone());
        snapshot.notifications.truncate(20);
        if !snapshot.audio.focus_mode {
            snapshot.active_toast = Some(item);
        }
    })
}

#[tauri::command]
fn notifications_dismiss_toast(app: AppHandle, host: State<'_, AppState>) -> IslandSnapshot {
    host.update(&app, |inner| {
        inner.snapshot.active_toast = None;
    })
}

#[tauri::command]
fn notifications_mark_read(
    app: AppHandle,
    host: State<'_, AppState>,
    id: String,
) -> IslandSnapshot {
    host.update(&app, |inner| {
        let snapshot = &mut inner.snapshot;
        if let Some(item) = snapshot.notifications.iter_mut().find(|item| item.id == id) {
            item.read = true;
        }
        if let Some(item) = snapshot.active_toast.as_mut().filter(|item| item.id == id) {
            item.read = true;
        }
    })
}

#[tauri::command]
fn notifications_clear(app: AppHandle, host: State<'_, AppState>) -> IslandSnapshot {
    host.update(&app, |inner| {
        inner.snapshot.notifications.clear();
        inner.snapshot.active_toast = None;
    })
}

#[tauri::command]
fn notifications_mute_app(
    app: AppHandle,
    host: State<'_, AppState>,
    app_id: String,
) -> IslandSnapshot {
    host.update(&app, |inner| {
        let snapshot = &mut inner.snapshot;
        if snapshot
            .active_toast
            .as_ref()
            .is_some_and(|item| item.app_id == app_id)
        {
            snapshot.active_toast = None;
        }
        if !snapshot.settings.muted_app_ids.contains(&app_id) {
            snapshot.settings.muted_app_ids.push(app_id);
        }
    })
}

#[tauri::command]
fn clipboard_copy_entry(
    window: Window,
    host: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    let text = host
        .lock()
        .snapshot
        .clipboard
        .iter()
        .find(|entry| entry.id == id)
        .map(|entry| entry.text.clone())
        .ok_or_else(|| format!("Unknown clipboard entry: {id}"))?;
    clipboard::write_text(&window, &text)
}

#[tauri::command]
fn clipboard_add_entry(
    app: AppHandle,
    host: State<'_, AppState>,
    text: String,
    source_app: Option<String>,
) -> IslandSnapshot {
    clipboard::add_entry(
        &app,
        &host,
        text,
        source_app.unwrap_or_else(|| "Manual".into()),
    )
}

async fn change_widgets(
    app: AppHandle,
    change: impl FnOnce(&AppHandle, &AppState) -> Result<IslandSnapshot, String> + Send + 'static,
) -> Result<IslandSnapshot, String> {
    let (send, mut receive) = async_runtime::channel(1);
    let ui = app.clone();
    app.run_on_main_thread(move || {
        let result = change(&ui, &ui.state::<AppState>());
        let _ = send.try_send(result);
    })
    .map_err(|error| error.to_string())?;
    receive
        .recv()
        .await
        .ok_or_else(|| "Widget update did not complete".to_owned())?
}

#[tauri::command]
async fn widget_spawn(app: AppHandle, plugin_id: String) -> Result<IslandSnapshot, String> {
    if plugin_id.is_empty()
        || !plugin_id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
    {
        return Err("Invalid widget plugin ID".into());
    }
    change_widgets(app, move |app, host| {
        let mut widget = {
            let mut inner = host.lock();
            if let Some(widget) = inner
                .snapshot
                .widgets
                .iter()
                .find(|widget| widget.plugin_id == plugin_id)
            {
                widget.clone()
            } else {
                let id = inner.next_id(&format!("widget-{plugin_id}"));
                let offset = inner.snapshot.widgets.len() as f64 * 32.0;
                sample_widget(id, plugin_id, 120.0 + offset, 160.0 + offset)
            }
        };
        widget.collapsed = false;
        #[cfg(windows)]
        if let Some(window) = app.get_webview_window(&widget.instance_id) {
            window_manager::update_widget_window_bounds(&window, &widget)
                .map_err(|error| error.to_string())?;
        } else {
            window_manager::spawn_widget_window(app, &widget).map_err(|error| error.to_string())?;
        }
        Ok(store_widget(app, host, widget))
    })
    .await
}

fn store_widget(app: &AppHandle, host: &AppState, widget: WidgetInstanceState) -> IslandSnapshot {
    host.update(app, |inner| {
        let widgets = &mut inner.snapshot.widgets;
        if let Some(current) = widgets
            .iter_mut()
            .find(|current| current.instance_id == widget.instance_id)
        {
            *current = widget;
        } else {
            widgets.push(widget);
        }
    })
}

#[tauri::command]
async fn widget_close(app: AppHandle, instance_id: String) -> Result<IslandSnapshot, String> {
    change_widgets(app, move |app, host| {
        if find_widget(host, &instance_id).is_none() {
            return Ok(host.lock().snapshot.clone());
        }
        #[cfg(windows)]
        window_manager::close_widget_window(app, &instance_id)
            .map_err(|error| error.to_string())?;
        Ok(host.update_if_changed(app, |inner| {
            let widgets = &mut inner.snapshot.widgets;
            let before = widgets.len();
            widgets.retain(|widget| widget.instance_id != instance_id);
            widgets.len() != before
        }))
    })
    .await
}

fn find_widget(host: &AppState, instance_id: &str) -> Option<WidgetInstanceState> {
    host.lock()
        .snapshot
        .widgets
        .iter()
        .find(|widget| widget.instance_id == instance_id)
        .cloned()
}

#[tauri::command]
async fn widget_update_bounds(
    app: AppHandle,
    instance_id: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Result<IslandSnapshot, String> {
    if ![x, y, width, height].into_iter().all(f64::is_finite) || width <= 0.0 || height <= 0.0 {
        return Err("Invalid widget bounds".into());
    }
    change_widgets(app, move |app, host| {
        let Some(mut widget) = find_widget(host, &instance_id) else {
            return Ok(host.lock().snapshot.clone());
        };
        (widget.x, widget.y, widget.width, widget.height) = (x, y, width, height);
        #[cfg(windows)]
        if let Some(window) = app.get_webview_window(&instance_id) {
            window_manager::update_widget_window_bounds(&window, &widget)
                .map_err(|error| error.to_string())?;
        }
        Ok(store_widget(app, host, widget))
    })
    .await
}

#[tauri::command]
async fn widget_toggle_layer(
    app: AppHandle,
    instance_id: String,
) -> Result<IslandSnapshot, String> {
    change_widgets(app, move |app, host| {
        let Some(mut widget) = find_widget(host, &instance_id) else {
            return Ok(host.lock().snapshot.clone());
        };
        widget.layer_mode = match widget.layer_mode {
            WidgetLayerMode::Desktop => WidgetLayerMode::AlwaysOnTop,
            WidgetLayerMode::AlwaysOnTop => WidgetLayerMode::Desktop,
        };
        #[cfg(windows)]
        if let Some(window) = app.get_webview_window(&instance_id) {
            window_manager::apply_widget_layer(&window, widget.layer_mode)
                .map_err(|error| error.to_string())?;
        }
        Ok(store_widget(app, host, widget))
    })
    .await
}

#[tauri::command]
async fn widget_toggle_collapsed(
    app: AppHandle,
    instance_id: String,
) -> Result<IslandSnapshot, String> {
    change_widgets(app, move |app, host| {
        let Some(mut widget) = find_widget(host, &instance_id) else {
            return Ok(host.lock().snapshot.clone());
        };
        widget.collapsed = !widget.collapsed;
        #[cfg(windows)]
        if let Some(window) = app.get_webview_window(&instance_id) {
            window_manager::update_widget_window_bounds(&window, &widget)
                .map_err(|error| error.to_string())?;
        }
        Ok(store_widget(app, host, widget))
    })
    .await
}

#[tauri::command]
fn list_monitors(window: Window) -> Vec<MonitorDescriptor> {
    let primary = window.primary_monitor().ok().flatten();
    window
        .available_monitors()
        .unwrap_or_default()
        .into_iter()
        .map(|monitor| {
            let position = monitor.position();
            let size = monitor.size();
            let name = monitor.name().cloned().unwrap_or_else(|| "Display".into());
            MonitorDescriptor {
                id: format!("{name}:{}:{}", position.x, position.y),
                name,
                is_primary: primary
                    .as_ref()
                    .is_some_and(|primary| primary.position() == position),
                scale_factor: monitor.scale_factor(),
                x: f64::from(position.x),
                y: f64::from(position.y),
                width: f64::from(size.width),
                height: f64::from(size.height),
            }
        })
        .collect()
}

#[tauri::command]
fn list_external_plugins() -> Vec<PluginManifest> {
    plugin_runtime::list_external_plugins()
}

pub fn run() {
    tauri::Builder::default()
        .manage(AppState::default())
        .setup(|app| {
            let handle = app.handle().clone();
            let state = app.state::<AppState>().inner().clone();
            #[cfg(windows)]
            {
                window_manager::start(handle.clone(), state.clone())?;
                let widgets_app = handle.clone();
                let widgets_state = state.clone();
                app.run_on_main_thread(move || {
                    window_manager::sync_widget_windows(&widgets_app, &widgets_state)
                })?;
                media::start(handle.clone(), state.clone());
                clipboard::start(handle.clone(), state.clone());
                bridges::notifications::probe();
            }
            #[cfg(not(windows))]
            if let Some(window) = handle.get_webview_window("island-main") {
                window.show()?;
            }
            system::start(handle, state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_snapshot,
            set_island_state,
            update_settings,
            toggle_plugin_enabled,
            report_island_hit_rect,
            media_toggle_play_pause,
            media_next_track,
            media_prev_track,
            media_seek,
            audio_set_volume,
            audio_toggle_mute,
            audio_toggle_focus_mode,
            notifications_push_sample,
            notifications_dismiss_toast,
            notifications_mark_read,
            notifications_clear,
            notifications_mute_app,
            clipboard_copy_entry,
            clipboard_add_entry,
            widget_spawn,
            widget_close,
            widget_update_bounds,
            widget_toggle_layer,
            widget_toggle_collapsed,
            list_monitors,
            list_external_plugins,
        ])
        .run(tauri::generate_context!())
        .expect("failed to run XzIsland");
}
