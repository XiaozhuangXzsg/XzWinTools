#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use xz_bridges::environment::{acquire_single_instance, focus_window_by_title};
use xz_core::{load_config, RuntimeSnapshot};
use xz_plugins::{load_external_plugins, render_agent_prompt, AgentPromptKind};
use xz_render::{NotchCallbacks, RenderWakeup};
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
    let on_exit: Arc<dyn Fn() + Send + Sync> = {
        let running = running.clone();
        Arc::new(move || {
            running.store(false, Ordering::SeqCst);
            xz_bridges::environment::close_window_by_title(SETTINGS_TITLE);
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
        on_reload_plugins: Arc::new(|| {}),
    };

    if let Err(err) = xz_render::run_notch_loop(runtime, plugins, callbacks) {
        eprintln!("XzIsland notch loop error: {err}");
    }
    xz_bridges::environment::close_window_by_title(SETTINGS_TITLE);
    running.store(false, Ordering::SeqCst);
}
