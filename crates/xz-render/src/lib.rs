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
#[cfg(windows)]
pub mod widget_host;
#[cfg(windows)]
pub(crate) mod widget_snap;
#[cfg(windows)]
pub use widget_host::{
    broadcast_widgets_changed, dispatch_builtin_widget_command, forward_command_to_existing_host,
    is_widget_host_running, query_host_open_widgets, run_widgets_host, widgets_changed_message,
    WIDGET_HOST_MUTEX,
};
mod floating_widget;
pub use floating_widget::{run_floating_widget, WIDGET_TITLE_PREFIX};
pub mod geometry;
#[cfg(windows)]
pub mod gpu_backdrop;
#[cfg(windows)]
pub mod ime_input;
pub mod island_edit;
#[cfg(windows)]
pub mod liquid_shader;
#[cfg(windows)]
pub mod liuli;
#[cfg(windows)]
pub mod liuli_dialog;
#[cfg(windows)]
pub(crate) mod lyrics_fx;
#[cfg(windows)]
pub use liuli_dialog::{show_liuli_city_search_dialog, show_liuli_text_dialog, TextDialogSpec};
#[cfg(windows)]
pub mod mac_dock;
#[cfg(windows)]
pub use mac_dock::{mac_dock_window_title, run_mac_dock, MAC_DOCK_WIDGET_ID};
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
    ReloadNotifications,
    Redraw,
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
