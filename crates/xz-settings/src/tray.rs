use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu},
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
};
use xz_core::{load_config, save_config, FpsMode, ThemeMode};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TrayCommand {
    OpenSettings,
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
    open_settings_id: tray_icon::menu::MenuId,
    toggle_island_id: tray_icon::menu::MenuId,
    reload_plugins_id: tray_icon::menu::MenuId,
    theme_auto_id: tray_icon::menu::MenuId,
    theme_liquid_glass_id: tray_icon::menu::MenuId,
    theme_pure_black_id: tray_icon::menu::MenuId,
    theme_pure_black_glass_id: tray_icon::menu::MenuId,
    theme_dark_id: tray_icon::menu::MenuId,
    theme_light_id: tray_icon::menu::MenuId,
    fps_auto_id: tray_icon::menu::MenuId,
    fps_60_id: tray_icon::menu::MenuId,
    fps_120_id: tray_icon::menu::MenuId,
    fps_144_id: tray_icon::menu::MenuId,
    fps_240_id: tray_icon::menu::MenuId,
    exit_id: tray_icon::menu::MenuId,
}

impl TrayController {
    pub fn spawn() -> Result<Self, String> {
        let icon = load_tray_icon()?;
        let menu = Menu::new();

        let open_settings = MenuItem::new("打开 XzIsland 设置中心", true, None);
        let toggle_island = MenuItem::new("显示 / 隐藏灵动岛", true, None);
        let reload_plugins = MenuItem::new("热重载插件", true, None);

        let theme_menu = Submenu::new("主题材质", true);
        let theme_auto = MenuItem::new("自动适应 (亮度滞回)", true, None);
        let theme_pure_black = MenuItem::new("纯黑物理刘海 (#000000)", true, None);
        let theme_pure_black_glass = MenuItem::new("暗夜纯黑毛玻璃", true, None);
        let theme_dark = MenuItem::new("深色毛玻璃 (Wisland Dark)", true, None);
        let theme_liquid_glass = MenuItem::new("iOS 27 液态玻璃 (智能透光)", true, None);
        let theme_light = MenuItem::new("浅色毛玻璃 (Wisland Light)", true, None);
        theme_menu
            .append_items(&[
                &theme_auto,
                &theme_liquid_glass,
                &theme_pure_black,
                &theme_pure_black_glass,
                &theme_dark,
                &theme_light,
            ])
            .map_err(|e| format!("Failed to build theme submenu: {e}"))?;

        let fps_menu = Submenu::new("帧率调度", true);
        let fps_auto = MenuItem::new("智能自适应 (0–240Hz)", true, None);
        let fps_60 = MenuItem::new("手动锁定 60 FPS", true, None);
        let fps_120 = MenuItem::new("手动锁定 120 FPS", true, None);
        let fps_144 = MenuItem::new("手动锁定 144 FPS", true, None);
        let fps_240 = MenuItem::new("手动锁定 240 FPS", true, None);
        fps_menu
            .append_items(&[&fps_auto, &fps_60, &fps_120, &fps_144, &fps_240])
            .map_err(|e| format!("Failed to build fps submenu: {e}"))?;

        let sep1 = PredefinedMenuItem::separator();
        let sep2 = PredefinedMenuItem::separator();
        let exit = MenuItem::new("退出 XzIsland", true, None);

        menu.append_items(&[
            &open_settings,
            &toggle_island,
            &reload_plugins,
            &sep1,
            &theme_menu,
            &fps_menu,
            &sep2,
            &exit,
        ])
        .map_err(|e| format!("Failed to append tray menu items: {e}"))?;

        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("XzIsland Native · 液态玻璃灵动岛")
            .with_icon(icon)
            .build()
            .map_err(|e| format!("Failed to create Windows tray icon: {e}"))?;

        Ok(Self {
            _tray: tray,
            open_settings_id: open_settings.id().clone(),
            toggle_island_id: toggle_island.id().clone(),
            reload_plugins_id: reload_plugins.id().clone(),
            theme_auto_id: theme_auto.id().clone(),
            theme_liquid_glass_id: theme_liquid_glass.id().clone(),
            theme_pure_black_id: theme_pure_black.id().clone(),
            theme_pure_black_glass_id: theme_pure_black_glass.id().clone(),
            theme_dark_id: theme_dark.id().clone(),
            theme_light_id: theme_light.id().clone(),
            fps_auto_id: fps_auto.id().clone(),
            fps_60_id: fps_60.id().clone(),
            fps_120_id: fps_120.id().clone(),
            fps_144_id: fps_144.id().clone(),
            fps_240_id: fps_240.id().clone(),
            exit_id: exit.id().clone(),
        })
    }

    pub fn poll_command(&self) -> Option<TrayCommand> {
        if let Ok(TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        }) = TrayIconEvent::receiver().try_recv()
        {
            return Some(TrayCommand::OpenSettings);
        }

        if let Ok(event) = MenuEvent::receiver().try_recv() {
            let id = event.id;
            if id == self.open_settings_id {
                return Some(TrayCommand::OpenSettings);
            }
            if id == self.toggle_island_id {
                return Some(TrayCommand::ToggleIsland);
            }
            if id == self.reload_plugins_id {
                return Some(TrayCommand::ReloadPlugins);
            }
            if id == self.theme_liquid_glass_id {
                return Some(TrayCommand::SetTheme(ThemeMode::LiquidGlass));
            }
            if id == self.theme_auto_id {
                return Some(TrayCommand::SetTheme(ThemeMode::Auto));
            }
            if id == self.theme_pure_black_id {
                return Some(TrayCommand::SetTheme(ThemeMode::PureBlack));
            }
            if id == self.theme_pure_black_glass_id {
                return Some(TrayCommand::SetTheme(ThemeMode::PureBlackGlass));
            }
            if id == self.theme_dark_id {
                return Some(TrayCommand::SetTheme(ThemeMode::Dark));
            }
            if id == self.theme_light_id {
                return Some(TrayCommand::SetTheme(ThemeMode::Light));
            }
            if id == self.fps_auto_id {
                return Some(TrayCommand::SetAutoFps);
            }
            if id == self.fps_60_id {
                return Some(TrayCommand::SetManualFps(60));
            }
            if id == self.fps_120_id {
                return Some(TrayCommand::SetManualFps(120));
            }
            if id == self.fps_144_id {
                return Some(TrayCommand::SetManualFps(144));
            }
            if id == self.fps_240_id {
                return Some(TrayCommand::SetManualFps(240));
            }
            if id == self.exit_id {
                return Some(TrayCommand::Exit);
            }
        }
        None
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
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    });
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
