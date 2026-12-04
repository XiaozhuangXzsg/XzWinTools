pub fn is_fullscreen_active() -> bool {
    false
}

pub fn is_on_battery() -> bool {
    false
}

pub fn primary_monitor_refresh_hz() -> u32 {
    120
}

pub fn get_autostart() -> bool {
    false
}

pub fn set_autostart(_enabled: bool) -> Result<(), String> {
    Ok(())
}

pub fn broadcast_reload_config() {}
