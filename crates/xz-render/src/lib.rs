#[cfg(windows)]
mod backdrop;
#[cfg(windows)]
pub use backdrop::{exclude_from_capture, LuminanceTracker};
#[cfg(windows)]
mod context_menu;
#[cfg(windows)]
pub mod dcomp;
#[cfg(windows)]
mod desktop_layer;
#[cfg(windows)]
mod desktop_widgets;
#[cfg(windows)]
pub use desktop_widgets::{builtin_window_title, run_builtin_widget, BuiltinWidgetKind};
mod floating_widget;
pub use floating_widget::{run_floating_widget, WIDGET_TITLE_PREFIX};
pub mod geometry;
#[cfg(windows)]
pub mod gpu_backdrop;
pub mod island_edit;
#[cfg(windows)]
pub mod liquid_shader;
#[cfg(windows)]
pub mod liuli;
#[cfg(windows)]
pub(crate) mod ole_dnd;
#[cfg(windows)]
mod renderer;
#[cfg(windows)]
mod tray_popup;
#[cfg(windows)]
mod window;

use std::sync::{Arc, Mutex};
use xz_bridges::{MediaCommand, SharedRuntime};
use xz_core::PluginCardSnapshot;

pub type SharedPlugins = Arc<Mutex<Vec<PluginCardSnapshot>>>;

#[derive(Clone, Copy, Debug)]
pub enum RenderWakeup {
    ReloadConfig,
    ReloadPlugins,
    ShowTrayMenu(i32, i32),
    ToggleVisibility,
    Shutdown,
}

#[derive(Clone)]
pub struct NotchCallbacks {
    pub on_exit: Arc<dyn Fn() + Send + Sync>,
    pub on_open_settings: Arc<dyn Fn() + Send + Sync>,
    pub on_media_cmd: Arc<dyn Fn(MediaCommand) + Send + Sync>,
    pub on_reload_plugins: Arc<dyn Fn() + Send + Sync>,
}

impl RenderWakeup {
    pub fn post(self) -> Result<(), String> {
        #[cfg(windows)]
        return window::post(self).map_err(|error| error.to_string());
        #[cfg(not(windows))]
        Err("Notch wakeup messages require Windows".into())
    }
}

pub fn run_notch_loop(
    runtime: SharedRuntime,
    plugins: SharedPlugins,
    callbacks: NotchCallbacks,
) -> Result<(), String> {
    #[cfg(windows)]
    return window::run(runtime, plugins, callbacks).map_err(|error| error.to_string());
    #[cfg(not(windows))]
    {
        drop((runtime, plugins, callbacks));
        Err("The native notch requires Windows".into())
    }
}
