#[cfg(windows)]
pub use native::*;

#[cfg(not(windows))]
pub fn is_fullscreen_active() -> bool {
    false
}
#[cfg(not(windows))]
pub fn is_on_battery() -> bool {
    false
}
#[cfg(not(windows))]
pub fn battery_status() -> (Option<u8>, bool) {
    (None, false)
}

#[cfg(any(windows, test))]
fn parse_battery_status(flag: u8, percent: u8, ac_line_status: u8) -> (Option<u8>, bool) {
    if flag & 128 != 0 || percent > 100 {
        return (None, false);
    }
    (Some(percent), ac_line_status == 1 && flag & 8 != 0)
}

#[cfg(not(windows))]
pub fn primary_monitor_refresh_hz() -> u32 {
    120
}
#[cfg(not(windows))]
pub fn get_autostart() -> bool {
    false
}
#[cfg(not(windows))]
pub fn set_autostart(_: bool) -> Result<(), String> {
    Err("Autostart requires Windows".into())
}
#[cfg(not(windows))]
pub fn broadcast_reload_config() {}

#[cfg(not(windows))]
pub struct SingleInstanceGuard;

#[cfg(not(windows))]
pub fn acquire_single_instance(_: &str) -> Option<SingleInstanceGuard> {
    Some(SingleInstanceGuard)
}

#[cfg(not(windows))]
pub fn focus_window_by_title(_: &str) -> bool {
    false
}

#[cfg(not(windows))]
pub fn apply_settings_window_backdrop(_: &str, _: bool) {}

#[cfg(not(windows))]
pub fn trim_working_set() {}

#[cfg(any(windows, test))]
fn refresh_rate(frequency: Option<u32>) -> u32 {
    frequency
        .filter(|hz| *hz > 1)
        .map_or(120, |hz| hz.clamp(30, 240))
}

#[cfg(any(windows, test))]
fn covers_monitor(window: [i32; 4], monitor: [i32; 4]) -> bool {
    let [left, top, right, bottom] = window;
    let [ml, mt, mr, mb] = monitor;
    left <= ml && top <= mt && right >= mr && bottom >= mb
}

#[cfg(windows)]
mod native {
    use super::*;
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        core::{w, PCWSTR},
        Win32::{
            Foundation::{
                CloseHandle, GetLastError, BOOL, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND,
                HANDLE, HWND, LPARAM, RECT, WPARAM,
            },
            Graphics::{
                Dwm::{
                    DwmGetWindowAttribute, DwmSetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS,
                    DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
                },
                Gdi::{
                    EnumDisplaySettingsW, GetMonitorInfoW, MonitorFromWindow, DEVMODEW,
                    ENUM_CURRENT_SETTINGS, MONITORINFO, MONITOR_DEFAULTTONULL,
                },
            },
            System::{
                Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
                ProcessStatus::K32EmptyWorkingSet,
                Registry::{
                    RegCloseKey, RegDeleteValueW, RegGetValueW, RegOpenKeyExW, RegSetValueExW,
                    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RRF_RT_REG_SZ,
                },
                Threading::{GetCurrentProcess, GetCurrentProcessId},
            },
            UI::{
                Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN},
                WindowsAndMessaging::{
                    FindWindowW, GetClassNameW, GetForegroundWindow, GetWindowRect,
                    GetWindowThreadProcessId, PostMessageW, RegisterWindowMessageW,
                    SetForegroundWindow, ShowWindow, HWND_BROADCAST, SW_RESTORE,
                },
            },
        },
    };

    // windows 0.58 requires Win32_Security for its wrapper even with null attributes.
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateMutexW(
            mutex_attributes: *const std::ffi::c_void,
            initial_owner: BOOL,
            name: PCWSTR,
        ) -> HANDLE;
    }

    pub struct SingleInstanceGuard {
        handle: HANDLE,
    }

    impl Drop for SingleInstanceGuard {
        fn drop(&mut self) {
            let _ = unsafe { CloseHandle(self.handle) };
        }
    }

    pub fn acquire_single_instance(name: &str) -> Option<SingleInstanceGuard> {
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let handle = unsafe { CreateMutexW(std::ptr::null(), false.into(), PCWSTR(wide.as_ptr())) };
        let already_exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        if handle.is_invalid() {
            return None;
        }
        (!already_exists).then_some(SingleInstanceGuard { handle })
    }

    fn find_window_by_title(title: &str) -> Option<HWND> {
        let wide: Vec<u16> = title.encode_utf16().chain([0]).collect();
        unsafe { FindWindowW(PCWSTR::null(), PCWSTR(wide.as_ptr())) }
            .ok()
            .filter(|hwnd| !hwnd.is_invalid())
    }

    pub fn focus_window_by_title(title: &str) -> bool {
        let Some(hwnd) = find_window_by_title(title) else {
            return false;
        };
        unsafe {
            let _ = ShowWindow(hwnd, SW_RESTORE);
            let _ = SetForegroundWindow(hwnd);
        }
        true
    }

    pub fn apply_settings_window_backdrop(title: &str, mica: bool) {
        let Some(hwnd) = find_window_by_title(title) else {
            return;
        };
        for (attribute, value) in [
            (DWMWA_USE_IMMERSIVE_DARK_MODE, 1i32),
            (DWMWA_SYSTEMBACKDROP_TYPE, if mica { 2i32 } else { 1i32 }),
        ] {
            let _ = unsafe {
                DwmSetWindowAttribute(
                    hwnd,
                    attribute,
                    (&raw const value).cast(),
                    size_of::<i32>() as u32,
                )
            };
        }
    }

    pub fn trim_working_set() {
        let _ = unsafe { K32EmptyWorkingSet(GetCurrentProcess()) };
    }

    pub fn is_fullscreen_active() -> bool {
        unsafe {
            let window = GetForegroundWindow();
            if window == HWND::default() {
                return false;
            }
            let mut pid = 0;
            GetWindowThreadProcessId(window, Some(&mut pid));
            if pid == GetCurrentProcessId() {
                return false;
            }
            let mut class = [0; 64];
            let len = GetClassNameW(window, &mut class) as usize;
            if matches!(
                String::from_utf16_lossy(&class[..len]).as_str(),
                "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
            ) {
                return false;
            }
            if SHQueryUserNotificationState().ok() == Some(QUNS_RUNNING_D3D_FULL_SCREEN) {
                return true;
            }

            let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONULL);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !GetMonitorInfoW(monitor, &mut info).as_bool() {
                return false;
            }
            let mut rect = RECT::default();
            if DwmGetWindowAttribute(
                window,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&mut rect as *mut RECT).cast(),
                size_of::<RECT>() as u32,
            )
            .is_err()
                && GetWindowRect(window, &mut rect).is_err()
            {
                return false;
            }
            let bounds = |r: RECT| [r.left, r.top, r.right, r.bottom];
            covers_monitor(bounds(rect), bounds(info.rcMonitor))
        }
    }

    pub fn is_on_battery() -> bool {
        let mut status = SYSTEM_POWER_STATUS::default();
        unsafe { GetSystemPowerStatus(&mut status) }.is_ok() && status.ACLineStatus == 0
    }

    pub fn battery_status() -> (Option<u8>, bool) {
        let mut status = SYSTEM_POWER_STATUS::default();
        if unsafe { GetSystemPowerStatus(&mut status) }.is_err() {
            return (None, false);
        }
        parse_battery_status(
            status.BatteryFlag,
            status.BatteryLifePercent,
            status.ACLineStatus,
        )
    }

    pub fn primary_monitor_refresh_hz() -> u32 {
        let mut mode = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        let ok = unsafe { EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut mode) }
            .as_bool();
        refresh_rate(ok.then_some(mode.dmDisplayFrequency))
    }

    const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    const VALUE: PCWSTR = w!("XzIsland");

    pub fn get_autostart() -> bool {
        let mut size = 0;
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                RUN,
                VALUE,
                RRF_RT_REG_SZ,
                None,
                None,
                Some(&mut size),
            )
        }
        .is_ok()
            && size > 2
    }

    pub fn set_autostart(enabled: bool) -> Result<(), String> {
        let command = if enabled {
            let path = std::env::current_exe().map_err(|error| error.to_string())?;
            let quote = u16::from(b'"');
            Some(
                [quote]
                    .into_iter()
                    .chain(path.as_os_str().encode_wide())
                    .chain([quote, 0])
                    .collect::<Vec<_>>(),
            )
        } else {
            None
        };
        unsafe {
            let mut key = HKEY::default();
            let status = RegOpenKeyExW(HKEY_CURRENT_USER, RUN, 0, KEY_SET_VALUE, &mut key);
            if !enabled && status == ERROR_FILE_NOT_FOUND {
                return Ok(());
            }
            status.ok().map_err(|error| error.to_string())?;
            let status = match command {
                Some(units) => {
                    let bytes = std::slice::from_raw_parts(
                        units.as_ptr().cast(),
                        std::mem::size_of_val(units.as_slice()),
                    );
                    RegSetValueExW(key, VALUE, 0, REG_SZ, Some(bytes))
                }
                None => RegDeleteValueW(key, VALUE),
            };
            let _ = RegCloseKey(key);
            if !enabled && status == ERROR_FILE_NOT_FOUND {
                Ok(())
            } else {
                status.ok().map_err(|error| error.to_string())
            }
        }
    }

    pub fn broadcast_reload_config() {
        unsafe {
            let message = RegisterWindowMessageW(w!("XzIsland.ReloadConfig"));
            if message != 0 {
                let _ = PostMessageW(HWND_BROADCAST, message, WPARAM(0), LPARAM(0));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_battery_presence_percentage_and_charging() {
        assert_eq!(parse_battery_status(128 | 8, 50, 1), (None, false));
        assert_eq!(parse_battery_status(255, 50, 1), (None, false));
        assert_eq!(parse_battery_status(8, 255, 1), (None, false));
        assert_eq!(parse_battery_status(8, 65, 1), (Some(65), true));
        assert_eq!(parse_battery_status(8, 65, 0), (Some(65), false));
        assert_eq!(parse_battery_status(8, 65, 255), (Some(65), false));
        assert_eq!(parse_battery_status(1, 100, 1), (Some(100), false));
    }

    #[cfg(windows)]
    #[test]
    fn single_instance_is_exclusive_until_guard_drops() {
        let name = format!(r"Local\XzIsland.SingleInstance.Test.{}", std::process::id());
        let guard = acquire_single_instance(&name).expect("first acquisition should succeed");
        assert!(acquire_single_instance(&name).is_none());
        drop(guard);
        assert!(acquire_single_instance(&name).is_some());
    }

    #[test]
    fn refresh_rate_handles_unavailable_and_extreme_modes() {
        for (frequency, expected) in [
            (None, 120),
            (Some(1), 120),
            (Some(24), 30),
            (Some(165), 165),
            (Some(360), 240),
        ] {
            assert_eq!(refresh_rate(frequency), expected);
        }
    }

    #[test]
    fn fullscreen_rect_covers_the_entire_monitor_at_negative_coordinates() {
        let monitor = [-1920, 0, 0, 1080];
        assert!(covers_monitor(monitor, monitor));
        assert!(covers_monitor([-1928, -8, 8, 1088], monitor));
        assert!(!covers_monitor([-1920, 0, 0, 1040], monitor));
        assert!(!covers_monitor([0, 0, 1920, 1080], monitor));
    }
}
