#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::{Arc, Mutex};
use xz_core::{load_config, RuntimeSnapshot};
use xz_plugins::{load_external_plugins, render_agent_prompt, AgentPromptKind};
use xz_render::NotchCallbacks;

fn main() {
    let args: Vec<String> = std::env::args().collect();

    if args.iter().any(|a| a == "--check-config") {
        let cfg = load_config();
        let plugins = load_external_plugins(&cfg.plugins);
        println!(
            "XzIsland config OK | fps={:?} | plugins={}",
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
        if let Err(err) = xz_settings::run_settings_window() {
            eprintln!("Failed to open XzIsland settings: {err}");
        }
        return;
    }

    let cfg = load_config();
    let plugins = Arc::new(Mutex::new(load_external_plugins(&cfg.plugins)));
    let runtime = Arc::new(Mutex::new(RuntimeSnapshot::with_config(cfg)));
    let media_ctrl = xz_bridges::media::start_media_worker(runtime.clone());

    let callbacks = NotchCallbacks {
        on_open_settings: Arc::new(|| {
            if let Ok(exe) = std::env::current_exe() {
                let _ = std::process::Command::new(exe).arg("--settings").spawn();
            }
        }),
        on_media_cmd: Arc::new(move |cmd| media_ctrl.send(cmd)),
        on_reload_plugins: Arc::new(|| {}),
    };

    if let Err(err) = xz_render::run_notch_loop(runtime, plugins, callbacks) {
        eprintln!("XzIsland notch loop error: {err}");
    }
}
