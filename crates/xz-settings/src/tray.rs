pub enum TrayCommand {
    OpenSettings,
    ToggleIsland,
    ReloadPlugins,
    SetAutoFps,
    SetManualFps(u32),
    Exit,
}
