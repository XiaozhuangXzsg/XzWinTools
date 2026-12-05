#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use xz_bridges::environment::{
    acquire_single_instance, broadcast_reload_config, focus_window_by_title,
};
use xz_core::{load_config, RuntimeSnapshot};
use xz_plugins::{load_external_plugins, render_agent_prompt, AgentPromptKind};
use xz_render::NotchCallbacks;
use xz_settings::{
    apply_tray_fps_mode, apply_tray_theme_mode, run_settings_window, spawn_tray_thread,
    toggle_island_visibility_config, TrayCommand,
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

fn main() {
    let args: Vec<String> = std::env::args().collect();

    if args.iter().any(|a| a == "--check-config") {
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
        let arg = args.get(pos + 1).map(String::as_str).unwrap_or("toml");
        let kind = AgentPromptKind::from_cli_arg(arg).unwrap_or(AgentPromptKind::TomlCard);
        println!("{}", render_agent_prompt(kind));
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
    let plugins = Arc::new(Mutex::new(load_external_plugins(&cfg.plugins)));
    let runtime = Arc::new(Mutex::new(RuntimeSnapshot::with_config(cfg)));

    let media_ctrl = xz_bridges::media::start_media_worker(runtime.clone());
    xz_bridges::lyrics::start_lyrics_worker(runtime.clone());
    xz_bridges::system::start_system_worker(runtime.clone());
    xz_bridges::clipboard::start_clipboard_worker(runtime.clone());
    xz_bridges::notifications::probe_notifications(runtime.clone());

    let running = Arc::new(AtomicBool::new(true));
    let plugins_for_tray = plugins.clone();
    spawn_tray_thread(
        running.clone(),
        Arc::new(move |cmd| match cmd {
            TrayCommand::OpenSettings => spawn_settings_subprocess(),
            TrayCommand::ToggleIsland => toggle_island_visibility_config(),
            TrayCommand::ReloadPlugins => {
                let latest_cfg = load_config();
                let next_plugins = load_external_plugins(&latest_cfg.plugins);
                if let Ok(mut guard) = plugins_for_tray.lock() {
                    *guard = next_plugins;
                }
                broadcast_reload_config();
            }
            TrayCommand::SetTheme(mode) => apply_tray_theme_mode(mode),
            TrayCommand::SetAutoFps => apply_tray_fps_mode(xz_core::FpsMode::Auto),
            TrayCommand::SetManualFps(fps) => apply_tray_fps_mode(xz_core::FpsMode::Manual(fps)),
            TrayCommand::Exit => {
                if xz_render::RenderWakeup::Shutdown.post().is_err() {
                    std::process::exit(0);
                }
            }
        }),
    );

    let plugins_for_cb = plugins.clone();
    let callbacks = NotchCallbacks {
        on_open_settings: Arc::new(spawn_settings_subprocess),
        on_media_cmd: Arc::new(move |cmd| media_ctrl.send(cmd)),
        on_reload_plugins: Arc::new(move || {
            let latest_cfg = load_config();
            let next_plugins = load_external_plugins(&latest_cfg.plugins);
            if let Ok(mut guard) = plugins_for_cb.lock() {
                *guard = next_plugins;
            }
        }),
    };

    if let Err(err) = xz_render::run_notch_loop(runtime, plugins, callbacks) {
        eprintln!("XzIsland notch loop error: {err}");
    }
    running.store(false, Ordering::SeqCst);
}
