use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use xz_core::{load_config, save_config, FpsMode, IslandStyle, ThemeMode};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TrayCommand {
    OpenSettings,
    ShowPopup(i32, i32),
    SetIslandStyle(IslandStyle),
    ToggleIsland,
    ReloadPlugins,
    SetTheme(ThemeMode),
    SetAutoFps,
    SetManualFps(u32),
    Exit,
}

const TRAY_PNG_BYTES: &[u8] = include_bytes!("../../../assets/icons/32x32.png");

fn load_tray_icon() -> Result<Icon, String> {
    let img = image::load_from_memory(TRAY_PNG_BYTES)
        .map_err(|e| format!("Failed to decode tray icon PNG: {e}"))?
        .into_rgba8();
    let (width, height) = img.dimensions();
    Icon::from_rgba(img.into_raw(), width, height)
        .map_err(|e| format!("Failed to create tray icon: {e}"))
}

pub struct TrayController {
    _tray: TrayIcon,
}

impl TrayController {
    pub fn spawn() -> Result<Self, String> {
        let tray = TrayIconBuilder::new()
            .with_tooltip("XzIsland Native · 液态玻璃灵动岛")
            .with_icon(load_tray_icon()?)
            .build()
            .map_err(|e| format!("Failed to create Windows tray icon: {e}"))?;

        Ok(Self { _tray: tray })
    }

    pub fn poll_command(&self) -> Option<TrayCommand> {
        while let Ok(event) = TrayIconEvent::receiver().try_recv() {
            if let TrayIconEvent::Click {
                button,
                button_state: MouseButtonState::Up,
                position,
                ..
            } = event
            {
                match button {
                    MouseButton::Left => return Some(TrayCommand::OpenSettings),
                    MouseButton::Right => {
                        return Some(TrayCommand::ShowPopup(
                            position.x.round() as i32,
                            position.y.round() as i32,
                        ));
                    }
                    _ => {}
                }
            }
        }
        None
    }
}

pub fn apply_tray_island_style(style: IslandStyle) {
    let mut cfg = load_config();
    cfg.personalization.island_style = style;
    if save_config(&cfg).is_ok() {
        xz_bridges::environment::broadcast_reload_config();
    }
}

pub fn apply_tray_fps_mode(mode: FpsMode) {
    let mut cfg = load_config();
    cfg.performance.fps_mode = mode;
    if save_config(&cfg).is_ok() {
        xz_bridges::environment::broadcast_reload_config();
    }
}

pub fn apply_tray_theme_mode(mode: ThemeMode) {
    let mut cfg = load_config();
    cfg.personalization.theme_mode = mode;
    if save_config(&cfg).is_ok() {
        xz_bridges::environment::broadcast_reload_config();
    }
}

pub fn toggle_island_visibility_config() {
    let mut cfg = load_config();
    cfg.general.island_visible = !cfg.general.island_visible;
    if save_config(&cfg).is_ok() {
        xz_bridges::environment::broadcast_reload_config();
    }
}

/// Pumps Win32 tray events on a dedicated background thread with a hidden message window.
pub fn spawn_tray_thread(
    running: Arc<AtomicBool>,
    on_command: Arc<dyn Fn(TrayCommand) + Send + Sync>,
) {
    std::thread::spawn(move || {
        #[cfg(windows)]
        unsafe {
            use windows::Win32::UI::HiDpi::{
                SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
            };
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let controller = match TrayController::spawn() {
            Ok(c) => c,
            Err(err) => {
                eprintln!("[XzIsland] Tray init failed: {err}");
                return;
            }
        };

        while running.load(Ordering::Relaxed) {
            pump_win32_messages();
            while let Some(cmd) = controller.poll_command() {
                if cmd == TrayCommand::Exit {
                    running.store(false, Ordering::SeqCst);
                }
                on_command(cmd);
            }
            if !running.load(Ordering::Relaxed) {
                break;
            }
            wait_for_tray_message(250);
        }
    });
}

#[cfg(windows)]
fn wait_for_tray_message(timeout_ms: u32) {
    use windows::Win32::UI::WindowsAndMessaging::{
        MsgWaitForMultipleObjectsEx, MWMO_INPUTAVAILABLE, QS_ALLINPUT,
    };
    unsafe {
        let _ = MsgWaitForMultipleObjectsEx(None, timeout_ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
    }
}

#[cfg(not(windows))]
fn wait_for_tray_message(timeout_ms: u32) {
    std::thread::sleep(std::time::Duration::from_millis(u64::from(timeout_ms)));
}

#[cfg(windows)]
fn pump_win32_messages() {
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE,
    };

    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

#[cfg(not(windows))]
fn pump_win32_messages() {}
