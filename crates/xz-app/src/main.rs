#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use xz_bridges::environment::{
    acquire_single_instance, close_windows_with_title_prefix, focus_window_by_title,
    register_windows_app, unregister_windows_app, widget_mutex_name,
};
use xz_core::{load_config, RuntimeSnapshot, GITHUB_RELEASES_URL, GITHUB_REPO};
use xz_plugins::{load_external_plugins, render_agent_prompt, scan_plugins_dir, AgentPromptKind};
use xz_render::{NotchCallbacks, RenderWakeup, SharedPlugins, WIDGET_TITLE_PREFIX};
use xz_settings::{
    apply_tray_fps_mode, apply_tray_island_style, apply_tray_theme_mode, focus_settings_window_tab,
    run_settings_window_tab, spawn_tray_thread, toggle_island_visibility_config, TrayCommand,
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
            "--register-app": "Register the application for the current Windows user",
            "--unregister-app": "Remove the current user's application registration",
            "--uninstall": "Close XzIsland and optionally remove the current user's profile",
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
    let raw_id = plugin_id
        .filter(|id| !id.is_empty() && !id.starts_with("--"))
        .ok_or("请指定插件或内置悬浮窗 ID。用法：xz-island --widget <ID>")?;
    let id = if raw_id == "com.xzisland.mac_dock" {
        "builtin.mac_dock"
    } else {
        raw_id
    };
    let mutex = widget_mutex_name(id);
    if id.starts_with("builtin.") {
        // Route all built-in desktop widgets through the unified `--widgets-host` process
        // so multiple widgets share a single D3D11/D2D/DWrite device & singleton workers.
        if xz_render::dispatch_builtin_widget_command("OPEN", id) {
            return Ok(());
        }
        return xz_render::run_builtin_widget(id);
    }
    let guard = acquire_single_instance(&mutex);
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
    let title = format!("{WIDGET_TITLE_PREFIX}{} [{id}]", plugin.manifest.name);
    let Some(_guard) = guard else {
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

#[cfg(windows)]
fn run_uninstall(shutdown_only: bool) -> i32 {
    use std::ffi::c_void;
    use xz_bridges::environment::{close_xzisland_instances, set_autostart};

    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(
            window: *mut c_void,
            text: *const u16,
            caption: *const u16,
            kind: u32,
        ) -> i32;
    }

    fn message(text: &str, kind: u32) -> i32 {
        let text: Vec<_> = text.encode_utf16().chain([0]).collect();
        let caption: Vec<_> = "卸载 XzIsland Native".encode_utf16().chain([0]).collect();
        unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), caption.as_ptr(), kind) }
    }

    const YES_NO_DEFAULT_NO: u32 = 0x0004 | 0x0100 | 0x0020;
    const IDYES: i32 = 6;
    const ERROR_ICON: u32 = 0x0010;
    const INFO_ICON: u32 = 0x0040;
    let Some(_guard) = acquire_single_instance(r"Local\XzIsland.Uninstall.SingleInstance") else {
        return 1;
    };
    if !shutdown_only
        && message("退出 XzIsland Native 并清理开机自启项？", YES_NO_DEFAULT_NO) != IDYES
    {
        return 0;
    }
    let cleanup = || -> Result<(), String> {
        let _ = xz_render::dispatch_builtin_widget_command("SHUTDOWN", "");
        close_xzisland_instances()?;
        xz_bridges::toast_suppressor::restore_managed_banners();
        xz_bridges::dnd::restore_dnd_if_managed();
        if shutdown_only {
            return Ok(());
        }
        let autostart = set_autostart(false);
        let registration = unregister_windows_app();
        autostart.and(registration)?;
        let primary_root = xz_core::app_root_dir();
        let legacy_local = xz_core::legacy_local_appdata_dir();
        let has_primary = std::fs::symlink_metadata(&primary_root).is_ok();
        let has_local = legacy_local
            .as_ref()
            .is_some_and(|p| *p != primary_root && std::fs::symlink_metadata(p).is_ok());
        if has_primary || has_local {
            let prompt = format!(
                "是否永久删除以下文件夹中的个人配置、邮件凭据和插件？\n{}\n\n选择「否」可保留数据，供日后重新安装使用。",
                primary_root.display()
            );
            if message(&prompt, YES_NO_DEFAULT_NO) == IDYES {
                if has_primary {
                    std::fs::remove_dir_all(&primary_root).map_err(|error| error.to_string())?;
                }
                if let Some(local_dir) = legacy_local.filter(|p| *p != primary_root) {
                    if std::fs::symlink_metadata(&local_dir).is_ok() {
                        let _ = std::fs::remove_dir_all(&local_dir);
                    }
                }
            }
        }
        Ok(())
    };
    match cleanup() {
        Ok(()) => {
            if !shutdown_only {
                message(
                    "清理完成。安装版可通过 Windows「已安装的应用」移除程序文件。",
                    INFO_ICON,
                );
            }
            0
        }
        Err(error) => {
            if !shutdown_only {
                message(&format!("无法完成清理。\n{error}"), ERROR_ICON);
            }
            1
        }
    }
}

#[cfg(not(windows))]
fn run_uninstall(_: bool) -> i32 {
    eprintln!("此卸载入口仅支持 Windows。");
    1
}

#[cfg(windows)]
fn enable_process_dpi_awareness() {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SetProcessDpiAwarenessContext(value: isize) -> i32;
    }
    // DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 = (DPI_AWARENESS_CONTEXT)-4
    // Enforce Per-Monitor DPI V2 process-wide before creating any HWND, COM, or backdrop
    // thread so every desktop widget samples physical desktop pixels at 1:1 alignment.
    let _ = unsafe { SetProcessDpiAwarenessContext(-4isize) };
}

#[cfg(not(windows))]
fn enable_process_dpi_awareness() {}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(pos) = args.iter().position(|a| a == "--detached-open") {
        let target = args.get(pos + 1).map(String::as_str).unwrap_or("");
        let extra_args = args.get(pos + 2).map(String::as_str).unwrap_or("");
        if xz_bridges::shell_launch::run_detached_open_helper(target, extra_args).is_err() {
            std::process::exit(1);
        }
        return;
    }
    enable_process_dpi_awareness();
    let shutdown_only = args.iter().any(|arg| arg == "--shutdown-for-uninstall");
    let uninstall_alias = std::env::current_exe().is_ok_and(|exe| {
        exe.file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("uninstall.exe"))
    });
    if shutdown_only || uninstall_alias || args.iter().any(|arg| arg == "--uninstall") {
        std::process::exit(run_uninstall(shutdown_only));
    }

    if let Some(command) = args
        .iter()
        .find(|arg| matches!(arg.as_str(), "--register-app" | "--unregister-app"))
    {
        attach_cli_console();
        let result = if command == "--register-app" {
            std::env::current_exe()
                .map_err(|err| err.to_string())
                .and_then(|exe| register_windows_app(&exe, env!("CARGO_PKG_VERSION")))
        } else {
            unregister_windows_app()
        };
        if let Err(err) = result {
            eprintln!("{err}");
            std::process::exit(1);
        }
        return;
    }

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

    if let Some(pos) = args.iter().position(|arg| arg == "--widgets-host") {
        let initial: Vec<String> = args[pos + 1..]
            .iter()
            .take_while(|a| !a.starts_with("--"))
            .cloned()
            .collect();
        let Some(_host_guard) = acquire_single_instance(xz_render::WIDGET_HOST_MUTEX) else {
            for id in &initial {
                let _ = xz_render::forward_command_to_existing_host("OPEN", id, 2500);
            }
            return;
        };
        if let Err(error) = xz_render::run_widgets_host(initial) {
            attach_cli_console();
            eprintln!("无法启动统一悬浮窗宿主进程。{error}");
            std::process::exit(1);
        }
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
        let requested_tab = args
            .iter()
            .position(|a| a == "--tab")
            .and_then(|pos| args.get(pos + 1))
            .map(String::as_str);
        let Some(_settings_guard) = acquire_single_instance(SETTINGS_MUTEX) else {
            if !focus_settings_window_tab(requested_tab) {
                let _ = focus_window_by_title(SETTINGS_TITLE);
            }
            return;
        };
        if let Err(err) = run_settings_window_tab(requested_tab) {
            eprintln!("Failed to open XzIsland settings: {err}");
        }
        return;
    }

    let Some(_main_guard) = acquire_single_instance(MAIN_MUTEX) else {
        spawn_settings_subprocess();
        return;
    };
    xz_bridges::environment::init_main_child_job();

    if let Ok(exe) = std::env::current_exe() {
        if std::env::var_os("XZISLAND_PORTABLE").is_none_or(|value| value.is_empty())
            && exe
                .parent()
                .is_some_and(|dir| !dir.join("portable.flag").exists())
        {
            let _ = register_windows_app(&exe, env!("CARGO_PKG_VERSION"));
        }
    }

    let cfg = load_config();
    if !cfg.notifications.suppress_system_toasts {
        xz_bridges::toast_suppressor::restore_managed_banners();
        xz_bridges::dnd::restore_dnd_if_managed();
    }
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
    xz_bridges::browser_cc::start_browser_cc_worker(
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
        let mut host_ids: Vec<String> = Vec::new();
        for widget in xz_core::load_widget_configs() {
            if widget.auto_start && !widget.plugin_id.is_empty() {
                if widget.plugin_id.starts_with("builtin.")
                    || widget.plugin_id == "com.xzisland.mac_dock"
                {
                    let mapped = if widget.plugin_id == "com.xzisland.mac_dock" {
                        xz_render::MAC_DOCK_WIDGET_ID.to_owned()
                    } else {
                        widget.plugin_id.clone()
                    };
                    if !host_ids.contains(&mapped) {
                        host_ids.push(mapped);
                    }
                } else if let Ok(child) = std::process::Command::new(&exe)
                    .args(["--widget", widget.plugin_id.as_str()])
                    .spawn()
                {
                    xz_bridges::environment::attach_child_to_main_job(&child);
                }
            }
        }
        if auto_desktop_lyrics && !host_ids.iter().any(|id| id == "builtin.desktop_lyrics") {
            host_ids.push("builtin.desktop_lyrics".to_owned());
        }
        if !host_ids.is_empty() {
            let mut cmd = std::process::Command::new(&exe);
            cmd.arg("--widgets-host");
            for id in &host_ids {
                cmd.arg(id);
            }
            if let Ok(child) = cmd.spawn() {
                xz_bridges::environment::attach_child_to_main_job(&child);
            }
        }
    }

    let running = Arc::new(AtomicBool::new(true));
    let on_exit: Arc<dyn Fn() + Send + Sync> = {
        let running = running.clone();
        Arc::new(move || {
            running.store(false, Ordering::SeqCst);
            xz_bridges::toast_suppressor::stop_toast_interception();
            xz_bridges::toast_suppressor::restore_managed_banners();
            xz_bridges::dnd::restore_dnd_if_managed();
            let _ = xz_render::dispatch_builtin_widget_command("SHUTDOWN", "");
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
    xz_bridges::toast_suppressor::stop_toast_interception();
    xz_bridges::toast_suppressor::restore_managed_banners();
    xz_bridges::dnd::restore_dnd_if_managed();
    let _ = xz_render::dispatch_builtin_widget_command("SHUTDOWN", "");
    xz_bridges::environment::close_window_by_title(SETTINGS_TITLE);
    close_windows_with_title_prefix(WIDGET_TITLE_PREFIX);
    running.store(false, Ordering::SeqCst);
}
