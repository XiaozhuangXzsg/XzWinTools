#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use xz_bridges::environment::{
    acquire_single_instance, close_windows_with_title_prefix, focus_window_by_title,
};
use xz_core::{load_config, RuntimeSnapshot, GITHUB_RELEASES_URL, GITHUB_REPO};
use xz_plugins::{load_external_plugins, render_agent_prompt, scan_plugins_dir, AgentPromptKind};
use xz_render::{NotchCallbacks, RenderWakeup, SharedPlugins, WIDGET_TITLE_PREFIX};
use xz_settings::{
    apply_tray_fps_mode, apply_tray_island_style, apply_tray_theme_mode, run_settings_window,
    spawn_tray_thread, toggle_island_visibility_config, TrayCommand,
};

const SETTINGS_MUTEX: &str = "Local\\XzIsland.Settings.SingleInstance";
const MAIN_MUTEX: &str = "Local\\XzIsland.Main.SingleInstance";
const SETTINGS_TITLE: &str = "XzIsland 设置中心";

fn spawn_settings_subprocess() {
    if focus_window_by_title(SETTINGS_TITLE) {
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).arg("--settings").spawn();
    }
}

fn ai_context() -> serde_json::Value {
    let config = load_config();
    let plugins_dir = xz_core::plugins_dir();
    let plugins: Vec<_> = scan_plugins_dir(&plugins_dir, &config.plugins)
        .into_iter()
        .map(|plugin| {
            serde_json::json!({
                "id": plugin.manifest.id,
                "name": plugin.manifest.name,
                "kind": plugin.manifest.kind,
                "enabled": plugin.enabled,
                "badge_text": plugin.badge_text,
                "floating_widget": plugin.manifest.surfaces.floating_widget.enabled,
            })
        })
        .collect();
    serde_json::json!({
        "name": "XzIsland Native",
        "version": env!("CARGO_PKG_VERSION"),
        "repository": GITHUB_REPO,
        "releases_url": GITHUB_RELEASES_URL,
        "paths": {
            "app_root": xz_core::app_root_dir().to_string_lossy(),
            "data_dir": xz_core::app_data_dir().to_string_lossy(),
            "config_path": xz_core::config_path().to_string_lossy(),
            "plugins_dir": plugins_dir.to_string_lossy(),
            "ai_dir": xz_core::ai_dir().to_string_lossy(),
            "lyrics_dir": xz_core::lyrics_dir().to_string_lossy(),
            "widgets_path": xz_core::widgets_path().to_string_lossy(),
        },
        "plugins": plugins,
        "cli_commands": {
            "--version, -V": "Show the application version",
            "--check-config": "Load the configuration and count external plugins",
            "--ai-context": "Print application paths, plugins and CLI commands as JSON",
            "--print-prompt <toml|mcp|wasm|repo>": "Print an AI prompt template",
            "--settings": "Open the native settings window",
            "--widget <plugin-id>": "Open or activate a plugin floating widget",
        },
    })
}

#[cfg(windows)]
fn attach_cli_console() {
    use std::ffi::c_void;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetStdHandle(kind: u32) -> *mut c_void;
        fn AttachConsole(process: u32) -> i32;
    }

    const STD_OUTPUT_HANDLE: u32 = -11_i32 as u32;
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    // A release GUI executable has no console by default. Keep inherited stdout pipes/files.
    unsafe {
        let output = GetStdHandle(STD_OUTPUT_HANDLE);
        if output.is_null() || output.addr() == usize::MAX {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

#[cfg(not(windows))]
fn attach_cli_console() {}

fn open_widget(plugin_id: Option<&str>) -> Result<(), String> {
    let id = plugin_id
        .filter(|id| !id.is_empty() && !id.starts_with("--"))
        .ok_or("请指定插件或内置悬浮窗 ID。用法：xz-island --widget <ID>")?;
    if id.starts_with("builtin.") {
        let safe_id: String = id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let mutex = format!("Local\\XzIsland.Widget.{safe_id}");
        let title = xz_render::builtin_window_title(id)
            .ok_or_else(|| format!("未知内置悬浮窗「{id}」。"))?;
        let Some(_guard) = acquire_single_instance(&mutex) else {
            for _ in 0..20 {
                if focus_window_by_title(&title) {
                    return Ok(());
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            return Err(format!("暂时无法前置悬浮窗「{id}」。"));
        };
        return xz_render::run_builtin_widget(id);
    }
    let plugin = load_external_plugins(&load_config().plugins)
        .into_iter()
        .find(|plugin| plugin.manifest.id == id)
        .ok_or_else(|| format!("找不到已安装的插件「{id}」。"))?;
    if !plugin.enabled {
        return Err(format!("插件「{id}」已禁用。"));
    }
    if !plugin.manifest.surfaces.floating_widget.enabled {
        return Err(format!("插件「{id}」未启用悬浮窗。"));
    }
    // The loader accepts only lowercase reverse-DNS IDs with safe ASCII punctuation.
    let mutex = format!("Local\\XzIsland.Widget.{id}");
    let title = format!("{WIDGET_TITLE_PREFIX}{} [{id}]", plugin.manifest.name);
    let Some(_guard) = acquire_single_instance(&mutex) else {
        // A concurrent launch can own the mutex before its window becomes visible.
        for _ in 0..20 {
            if focus_window_by_title(&title) {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        return Err(format!("暂时无法前置插件「{id}」的悬浮窗。"));
    };
    xz_render::run_floating_widget(plugin)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();

    if args.iter().any(|a| a == "--version" || a == "-V") {
        attach_cli_console();
        println!("xz-island {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    if args.iter().any(|a| a == "--ai-context") {
        attach_cli_console();
        println!("{:#}", ai_context());
        return;
    }

    if args.iter().any(|a| a == "--check-config") {
        attach_cli_console();
        let cfg = load_config();
        let plugins = load_external_plugins(&cfg.plugins);
        println!(
            "XzIsland Native config OK | fps={:?} | plugins={}",
            cfg.performance.fps_mode,
            plugins.len()
        );
        return;
    }

    if let Some(pos) = args.iter().position(|a| a == "--print-prompt") {
        attach_cli_console();
        let arg = args.get(pos + 1).map(String::as_str).unwrap_or("toml");
        let kind = AgentPromptKind::from_cli_arg(arg).unwrap_or(AgentPromptKind::TomlCard);
        println!("{}", render_agent_prompt(kind));
        return;
    }

    if let Some(pos) = args.iter().position(|arg| arg == "--widget") {
        if let Err(error) = open_widget(args.get(pos + 1).map(String::as_str)) {
            attach_cli_console();
            eprintln!("无法打开悬浮窗。{error}");
            std::process::exit(1);
        }
        return;
    }

    if args.iter().any(|a| a == "--settings") {
        let Some(_settings_guard) = acquire_single_instance(SETTINGS_MUTEX) else {
            let _ = focus_window_by_title(SETTINGS_TITLE);
            return;
        };
        if let Err(err) = run_settings_window() {
            eprintln!("Failed to open XzIsland settings: {err}");
        }
        return;
    }

    let Some(_main_guard) = acquire_single_instance(MAIN_MUTEX) else {
        spawn_settings_subprocess();
        return;
    };

    let cfg = load_config();
    let auto_desktop_lyrics = cfg.personalization.enable_desktop_lyrics;
    let plugins: SharedPlugins = Arc::new(Mutex::new(load_external_plugins(&cfg.plugins)));
    let mut initial_snapshot = RuntimeSnapshot::with_config(cfg);
    initial_snapshot.wallpaper_palette = xz_bridges::wallpaper::sample_current_wallpaper();
    let runtime = Arc::new(Mutex::new(initial_snapshot));

    let media_ctrl = xz_bridges::media::start_media_worker(runtime.clone());
    xz_bridges::audio_spectrum::start_spectrum_worker(runtime.clone());
    xz_bridges::lyrics::start_lyrics_worker(runtime.clone());
    xz_bridges::system::start_system_worker(runtime.clone());
    xz_bridges::clipboard::start_clipboard_worker(runtime.clone());
    xz_bridges::notifications::start_notification_hub(
        runtime.clone(),
        Arc::new(xz_bridges::notifications::wake_notification_render),
    );
    {
        let rt = runtime.clone();
        let _ = std::thread::Builder::new()
            .name("xz-wallpaper".into())
            .spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_secs(15));
                let last_stamp = rt
                    .lock()
                    .ok()
                    .map(|s| s.wallpaper_palette.wallpaper_stamp)
                    .unwrap_or(0);
                if let Some(next_palette) =
                    xz_bridges::wallpaper::sample_wallpaper_if_changed(last_stamp)
                {
                    if let Ok(mut s) = rt.lock() {
                        s.wallpaper_palette = next_palette;
                    }
                    let _ = RenderWakeup::ReloadConfig.post();
                }
            });
    }
    if let Ok(exe) = std::env::current_exe() {
        for widget in xz_core::load_widget_configs() {
            if widget.auto_start && !widget.plugin_id.is_empty() {
                let _ = std::process::Command::new(&exe)
                    .args(["--widget", widget.plugin_id.as_str()])
                    .spawn();
            }
        }
        if auto_desktop_lyrics {
            let _ = std::process::Command::new(&exe)
                .args(["--widget", "builtin.desktop_lyrics"])
                .spawn();
        }
    }

    let running = Arc::new(AtomicBool::new(true));
    let on_exit: Arc<dyn Fn() + Send + Sync> = {
        let running = running.clone();
        Arc::new(move || {
            running.store(false, Ordering::SeqCst);
            xz_bridges::environment::close_window_by_title(SETTINGS_TITLE);
            close_windows_with_title_prefix(WIDGET_TITLE_PREFIX);
            let _ = RenderWakeup::Shutdown.post();
        })
    };
    let exit_for_tray = on_exit.clone();
    spawn_tray_thread(
        running.clone(),
        Arc::new(move |cmd| match cmd {
            TrayCommand::OpenSettings => spawn_settings_subprocess(),
            TrayCommand::ToggleIsland => toggle_island_visibility_config(),
            TrayCommand::ShowPopup(x, y) => {
                if let Err(err) = RenderWakeup::ShowTrayMenu(x, y).post() {
                    eprintln!("XzIsland tray menu unavailable: {err}");
                }
            }
            TrayCommand::SetIslandStyle(style) => apply_tray_island_style(style),
            TrayCommand::ReloadPlugins => {
                let _ = RenderWakeup::ReloadPlugins.post();
            }
            TrayCommand::SetTheme(mode) => apply_tray_theme_mode(mode),
            TrayCommand::SetAutoFps => apply_tray_fps_mode(xz_core::FpsMode::Auto),
            TrayCommand::SetManualFps(fps) => apply_tray_fps_mode(xz_core::FpsMode::Manual(fps)),
            TrayCommand::Exit => exit_for_tray(),
        }),
    );

    let callbacks = NotchCallbacks {
        on_exit,
        on_open_settings: Arc::new(spawn_settings_subprocess),
        on_media_cmd: Arc::new(move |cmd| media_ctrl.send(cmd)),
        on_reload_plugins: {
            let plugins = plugins.clone();
            Arc::new(move || {
                let fresh = load_external_plugins(&load_config().plugins);
                if let Ok(mut cards) = plugins.lock() {
                    *cards = fresh;
                }
            })
        },
    };

    if let Err(err) = xz_render::run_notch_loop(runtime, plugins, callbacks) {
        eprintln!("XzIsland notch loop error: {err}");
    }
    xz_bridges::environment::close_window_by_title(SETTINGS_TITLE);
    close_windows_with_title_prefix(WIDGET_TITLE_PREFIX);
    running.store(false, Ordering::SeqCst);
}
