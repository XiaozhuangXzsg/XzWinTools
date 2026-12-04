use std::sync::{Arc, Mutex};
use xz_bridges::{MediaCommand, SharedRuntime};
use xz_core::PluginCardSnapshot;

pub type SharedPlugins = Arc<Mutex<Vec<PluginCardSnapshot>>>;

#[derive(Clone, Copy, Debug)]
pub enum RenderWakeup {
    ReloadConfig,
    ReloadPlugins,
    ToggleVisibility,
    Shutdown,
}

#[derive(Clone)]
pub struct NotchCallbacks {
    pub on_open_settings: Arc<dyn Fn() + Send + Sync>,
    pub on_media_cmd: Arc<dyn Fn(MediaCommand) + Send + Sync>,
    pub on_reload_plugins: Arc<dyn Fn() + Send + Sync>,
}

pub fn run_notch_loop(
    _runtime: SharedRuntime,
    _plugins: SharedPlugins,
    _callbacks: NotchCallbacks,
) -> Result<(), String> {
    Ok(())
}
