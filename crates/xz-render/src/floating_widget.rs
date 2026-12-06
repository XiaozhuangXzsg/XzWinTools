use xz_core::PluginCardSnapshot;

pub const WIDGET_TITLE_PREFIX: &str = "XzIsland Widget · ";

pub fn run_floating_widget(plugin: PluginCardSnapshot) -> Result<(), String> {
    if !plugin.enabled || !plugin.manifest.surfaces.floating_widget.enabled {
        return Err("此插件未启用悬浮窗".into());
    }
    #[cfg(windows)]
    return native::run(plugin).map_err(|error| error.to_string());
    #[cfg(not(windows))]
    Err("独立悬浮窗需要 Windows".into())
}

#[cfg(windows)]
#[path = "floating_widget/native.rs"]
mod native;
