#[cfg(windows)]
pub use native::*;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GpuAdapterInfo {
    pub name: String,
    pub luid: u64,
    pub dedicated_vram_mb: u64,
    pub vendor_id: u32,
    pub is_integrated: bool,
}

#[cfg(not(windows))]
pub fn enumerate_gpu_adapters() -> Vec<GpuAdapterInfo> {
    Vec::new()
}

#[cfg(not(windows))]
pub fn is_foreground_maximized_browser() -> bool {
    false
}

#[cfg(not(windows))]
pub fn is_foreground_browser_at_notch(_notch_rect: Option<[i32; 4]>) -> bool {
    false
}

#[cfg(any(windows, test))]
fn pack_luid(high: i32, low: u32) -> u64 {
    (u64::from(high as u32) << 32) | u64::from(low)
}

#[cfg(any(windows, test))]
fn deduplicate_adapters(adapters: &mut Vec<GpuAdapterInfo>) {
    let mut luids = std::collections::HashSet::new();
    let mut devices = std::collections::HashSet::new();
    adapters.retain(|adapter| {
        let device = (
            adapter.name.to_ascii_lowercase(),
            adapter.dedicated_vram_mb,
            adapter.vendor_id,
        );
        luids.insert(adapter.luid) && devices.insert(device)
    });
}

#[cfg(any(windows, test))]
fn is_integrated_heuristic(
    luid: u64,
    min_power_luid: Option<u64>,
    vram_mb: u64,
    vendor_id: u32,
) -> bool {
    Some(luid) == min_power_luid || (vram_mb <= 1024 && matches!(vendor_id, 0x1002 | 0x8086))
}

#[cfg(any(windows, test))]
fn is_known_browser_exe(path_or_name: &str) -> bool {
    let name = path_or_name.rsplit(['\\', '/']).next().unwrap_or_default();
    [
        "chrome.exe",
        "msedge.exe",
        "firefox.exe",
        "brave.exe",
        "arc.exe",
        "opera.exe",
        "vivaldi.exe",
        "zen.exe",
        "floorp.exe",
        "waterfox.exe",
        "librewolf.exe",
        "chromium.exe",
        "thorium.exe",
        "360chrome.exe",
        "360se.exe",
        "qqbrowser.exe",
        "sogouexplorer.exe",
        "quark.exe",
        "yandex.exe",
        "cent.exe",
    ]
    .iter()
    .any(|browser| name.eq_ignore_ascii_case(browser))
}

#[cfg(any(windows, test))]
fn window_overlaps_top_notch(
    window: [i32; 4],
    monitor: [i32; 4],
    is_zoomed: bool,
    notch_x_span: Option<(i32, i32)>,
) -> bool {
    let [wl, wt, wr, wb] = window;
    let [ml, mt, mr, mb] = monitor;
    let width = wr - wl;
    let height = wb - wt;
    if width < 200 || height < 120 {
        return false;
    }
    if wr <= ml || wl >= mr || wb <= mt || wt >= mb {
        return false;
    }
    if is_zoomed {
        return true;
    }
    if wt > mt + 24 {
        return false;
    }
    let (nl, nr) = notch_x_span.unwrap_or_else(|| {
        let mw = mr - ml;
        let margin = (mw * 3) / 10;
        (ml + margin, mr - margin)
    });
    (wl < nr && wr > nl) || width >= (mr - ml) * 9 / 10
}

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
pub fn close_window_by_title(_: &str) -> bool {
    false
}

#[cfg(not(windows))]
pub fn close_windows_with_title_prefix(_: &str) {}

#[cfg(not(windows))]
pub fn is_window_open_by_suffix(_suffix: &str) -> bool {
    false
}

#[cfg(not(windows))]
pub fn close_window_by_suffix(_suffix: &str) -> bool {
    false
}

#[cfg(not(windows))]
pub fn focus_window_by_title(_: &str) -> bool {
    false
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingsBackdropKind {
    Obsidian,
    Mica,
    LiquidGlassDark,
    LiquidGlassLight,
    FrostedSplitDark,
    FrostedSplitLight,
}

pub fn apply_settings_window_backdrop(title: &str, mica: bool) {
    let kind = if mica {
        SettingsBackdropKind::Mica
    } else {
        SettingsBackdropKind::Obsidian
    };
    apply_settings_window_backdrop_kind(title, kind);
}

#[cfg(not(windows))]
pub fn apply_settings_window_backdrop_kind(_: &str, _: SettingsBackdropKind) {}

#[cfg(not(windows))]
pub fn trim_working_set() {}

#[cfg(not(windows))]
pub fn windows_prefers_light_theme() -> bool {
    false
}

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
        core::{w, Interface, PCWSTR, PWSTR},
        Win32::{
            Foundation::{
                CloseHandle, GetLastError, BOOL, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND,
                HANDLE, HWND, LPARAM, POINT, RECT, WPARAM,
            },
            Graphics::{
                Dwm::{
                    DwmGetWindowAttribute, DwmSetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS,
                    DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
                    DWMWA_WINDOW_CORNER_PREFERENCE,
                },
                Dxgi::{
                    CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory1, IDXGIFactory6,
                    DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_GPU_PREFERENCE_MINIMUM_POWER,
                },
                Gdi::{
                    EnumDisplaySettingsW, GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow,
                    DEVMODEW, ENUM_CURRENT_SETTINGS, MONITORINFO, MONITOR_DEFAULTTONEAREST,
                    MONITOR_DEFAULTTONULL,
                },
            },
            System::{
                Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
                ProcessStatus::K32EmptyWorkingSet,
                Registry::{
                    RegCloseKey, RegDeleteValueW, RegGetValueW, RegOpenKeyExW, RegSetValueExW,
                    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RRF_RT_REG_DWORD,
                    RRF_RT_REG_SZ,
                },
                Threading::{
                    GetCurrentProcess, GetCurrentProcessId, OpenProcess,
                    QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
                    PROCESS_QUERY_LIMITED_INFORMATION,
                },
            },
            UI::{
                Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN},
                WindowsAndMessaging::{
                    EnumWindows, FindWindowW, GetClassNameW, GetForegroundWindow, GetWindowRect,
                    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
                    IsWindowVisible, IsZoomed, PostMessageW, RegisterWindowMessageW,
                    SetForegroundWindow, ShowWindow, HWND_BROADCAST, SW_RESTORE, WM_CLOSE,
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

    #[repr(C)]
    struct Margins {
        left: i32,
        right: i32,
        top: i32,
        bottom: i32,
    }

    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmExtendFrameIntoClientArea(
            window: HWND,
            margins: *const Margins,
        ) -> windows::core::HRESULT;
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

    pub fn close_window_by_title(title: &str) -> bool {
        find_window_by_title(title).is_some_and(|hwnd| unsafe {
            PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0)).is_ok()
        })
    }

    pub fn close_windows_with_title_prefix(prefix: &str) {
        if prefix.is_empty() {
            return;
        }
        unsafe extern "system" fn close_matching(hwnd: HWND, context: LPARAM) -> BOOL {
            // EnumWindows invokes the callback synchronously with this borrowed slice.
            let prefix = unsafe { &*(context.0 as *const Vec<u16>) };
            let mut title = vec![0; prefix.len() + 1];
            let length = unsafe { GetWindowTextW(hwnd, &mut title) } as usize;
            if title[..length].starts_with(prefix) {
                let _ = unsafe { PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0)) };
            }
            true.into()
        }

        let prefix: Vec<u16> = prefix.encode_utf16().collect();
        let _ = unsafe { EnumWindows(Some(close_matching), LPARAM((&raw const prefix) as isize)) };
    }

    /// Checks for a visible top-level window whose title ends with the given suffix.
    pub fn is_window_open_by_suffix(suffix: &str) -> bool {
        visit_windows_by_suffix(suffix, false)
    }

    /// Posts WM_CLOSE to all matching top-level windows and reports whether any post succeeded.
    pub fn close_window_by_suffix(suffix: &str) -> bool {
        visit_windows_by_suffix(suffix, true)
    }

    fn visit_windows_by_suffix(suffix: &str, close: bool) -> bool {
        if suffix.is_empty() {
            return false;
        }
        struct Search {
            suffix: Vec<u16>,
            close: bool,
            found: bool,
        }

        unsafe extern "system" fn visit(hwnd: HWND, context: LPARAM) -> BOOL {
            // EnumWindows invokes this callback synchronously while Search is alive.
            let search = unsafe { &mut *(context.0 as *mut Search) };
            if !search.close && !unsafe { IsWindowVisible(hwnd) }.as_bool() {
                return true.into();
            }
            let length = unsafe { GetWindowTextLengthW(hwnd) } as usize;
            if length < search.suffix.len() {
                return true.into();
            }
            // The spare code unit lets us detect truncation if the title grows.
            let mut title = vec![0; length + 2];
            let copied = unsafe { GetWindowTextW(hwnd, &mut title) } as usize;
            if copied < title.len() - 1 && title[..copied].ends_with(&search.suffix) {
                if !search.close {
                    search.found = true;
                    return false.into();
                }
                search.found |=
                    unsafe { PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok();
            }
            true.into()
        }

        let mut search = Search {
            suffix: suffix.encode_utf16().collect(),
            close,
            found: false,
        };
        let _ = unsafe { EnumWindows(Some(visit), LPARAM((&raw mut search) as isize)) };
        search.found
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

    pub fn windows_prefers_light_theme() -> bool {
        let mut value: u32 = 0;
        let mut len = size_of::<u32>() as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
                w!("AppsUseLightTheme"),
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut value).cast()),
                Some(&mut len),
            )
        };
        status.is_ok() && value != 0
    }

    pub fn apply_settings_window_backdrop_kind(title: &str, kind: SettingsBackdropKind) {
        let Some(hwnd) = find_window_by_title(title) else {
            return;
        };
        let (dark, backdrop, margin) = match kind {
            SettingsBackdropKind::Obsidian => (1i32, 1i32, 1),
            SettingsBackdropKind::Mica => (1, 2, 1),
            SettingsBackdropKind::LiquidGlassDark | SettingsBackdropKind::FrostedSplitDark => {
                (1, 3, -1)
            }
            SettingsBackdropKind::LiquidGlassLight | SettingsBackdropKind::FrostedSplitLight => {
                (0, 3, -1)
            }
        };
        for (attribute, value) in [
            (DWMWA_WINDOW_CORNER_PREFERENCE, 2),
            (DWMWA_USE_IMMERSIVE_DARK_MODE, dark),
            (DWMWA_SYSTEMBACKDROP_TYPE, backdrop),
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
        let _ = unsafe {
            DwmExtendFrameIntoClientArea(
                hwnd,
                &Margins {
                    left: margin,
                    right: margin,
                    top: margin,
                    bottom: margin,
                },
            )
        };
    }

    pub fn enumerate_gpu_adapters() -> Vec<GpuAdapterInfo> {
        unsafe {
            let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
                return Vec::new();
            };
            let min_power_luid = factory
                .cast::<IDXGIFactory6>()
                .ok()
                .and_then(|factory| {
                    factory
                        .EnumAdapterByGpuPreference::<IDXGIAdapter1>(
                            0,
                            DXGI_GPU_PREFERENCE_MINIMUM_POWER,
                        )
                        .ok()
                })
                .and_then(|adapter| adapter.GetDesc1().ok())
                .map(|desc| pack_luid(desc.AdapterLuid.HighPart, desc.AdapterLuid.LowPart));
            let mut adapters = Vec::new();
            for adapter in (0..).map_while(|index| factory.EnumAdapters1(index).ok()) {
                let Ok(desc) = adapter.GetDesc1() else {
                    continue;
                };
                if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                    continue;
                }
                let name = String::from_utf16_lossy(
                    desc.Description
                        .split(|&unit| unit == 0)
                        .next()
                        .unwrap_or_default(),
                );
                let name = name.trim();
                let luid = pack_luid(desc.AdapterLuid.HighPart, desc.AdapterLuid.LowPart);
                if name.is_empty() {
                    continue;
                }
                let dedicated_vram_mb = (desc.DedicatedVideoMemory / (1024 * 1024)) as u64;
                adapters.push(GpuAdapterInfo {
                    name: name.to_owned(),
                    luid,
                    dedicated_vram_mb,
                    vendor_id: desc.VendorId,
                    is_integrated: is_integrated_heuristic(
                        luid,
                        min_power_luid,
                        dedicated_vram_mb,
                        desc.VendorId,
                    ),
                });
            }
            adapters.sort_by_key(|adapter| {
                (
                    !adapter.is_integrated,
                    std::cmp::Reverse(adapter.dedicated_vram_mb),
                    adapter.luid,
                )
            });
            deduplicate_adapters(&mut adapters);
            adapters
        }
    }

    pub fn is_foreground_maximized_browser() -> bool {
        is_foreground_browser_at_notch(None)
    }

    pub fn is_foreground_browser_at_notch(notch_rect: Option<[i32; 4]>) -> bool {
        unsafe {
            let window = GetForegroundWindow();
            if window.is_invalid() {
                return false;
            }
            let mut pid = 0;
            GetWindowThreadProcessId(window, Some(&mut pid));
            if pid == 0 || pid == GetCurrentProcessId() {
                return false;
            }
            let mut rect = RECT::default();
            if DwmGetWindowAttribute(
                window,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&raw mut rect).cast(),
                size_of::<RECT>() as u32,
            )
            .is_err()
                && GetWindowRect(window, &mut rect).is_err()
            {
                return false;
            }
            let monitor = match notch_rect {
                Some([nl, nt, nr, _]) => MonitorFromPoint(
                    POINT {
                        x: nl + (nr - nl) / 2,
                        y: nt,
                    },
                    MONITOR_DEFAULTTONEAREST,
                ),
                None => MonitorFromWindow(window, MONITOR_DEFAULTTONULL),
            };
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !GetMonitorInfoW(monitor, &mut info).as_bool() {
                return false;
            }
            let is_zoomed = IsZoomed(window).as_bool();
            let win_box = [rect.left, rect.top, rect.right, rect.bottom];
            let mon_box = [
                info.rcMonitor.left,
                info.rcMonitor.top,
                info.rcMonitor.right,
                info.rcMonitor.bottom,
            ];
            let notch_x_span = notch_rect.map(|[nl, _, nr, _]| (nl, nr));
            if !window_overlaps_top_notch(win_box, mon_box, is_zoomed, notch_x_span) {
                return false;
            }
            let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                return false;
            };
            let mut path = vec![0u16; 32768];
            let mut length = path.len() as u32;
            let result = QueryFullProcessImageNameW(
                process,
                PROCESS_NAME_WIN32,
                PWSTR(path.as_mut_ptr()),
                &mut length,
            );
            let _ = CloseHandle(process);
            result.is_ok()
                && is_known_browser_exe(&String::from_utf16_lossy(&path[..length as usize]))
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
    fn window_suffix_lookup_and_close_reject_empty_input() {
        assert!(!is_window_open_by_suffix(""));
        assert!(!close_window_by_suffix(""));
    }

    #[cfg(windows)]
    #[test]
    fn window_suffix_lookup_skips_hidden_windows_but_close_posts_to_all_matches() {
        use windows::{
            core::{w, PCWSTR},
            Win32::{
                Foundation::HWND,
                UI::WindowsAndMessaging::{
                    CreateWindowExW, DestroyWindow, PeekMessageW, ShowWindow, MSG, PM_REMOVE,
                    SW_SHOWNOACTIVATE, WM_CLOSE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
                },
            },
        };

        struct TestWindow(HWND);
        impl Drop for TestWindow {
            fn drop(&mut self) {
                let _ = unsafe { DestroyWindow(self.0) };
            }
        }

        let make_window = |title: &str| {
            let title: Vec<u16> = title.encode_utf16().chain([0]).collect();
            TestWindow(unsafe {
                CreateWindowExW(
                    WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                    w!("STATIC"),
                    PCWSTR(title.as_ptr()),
                    WS_POPUP,
                    -30_000,
                    -30_000,
                    1,
                    1,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap()
            })
        };
        let suffix = format!("工具窗口-{}-𝄞", std::process::id());
        let visible = make_window(&format!("第一个 {suffix}"));
        let hidden = make_window(&format!("第二个 {suffix}"));
        assert!(!is_window_open_by_suffix(&suffix));

        let _ = unsafe { ShowWindow(visible.0, SW_SHOWNOACTIVATE) };
        assert!(is_window_open_by_suffix(&suffix));
        assert!(!is_window_open_by_suffix(suffix.strip_suffix('𝄞').unwrap()));
        assert!(close_window_by_suffix(&suffix));
        for window in [visible, hidden] {
            let mut msg = MSG::default();
            assert!(
                unsafe { PeekMessageW(&mut msg, window.0, WM_CLOSE, WM_CLOSE, PM_REMOVE) }
                    .as_bool()
            );
        }
    }

    #[test]
    fn deduplicates_adapter_luids_and_case_insensitive_model_identity() {
        let make = |name: &str, luid, dedicated_vram_mb, vendor_id| GpuAdapterInfo {
            name: name.into(),
            luid,
            dedicated_vram_mb,
            vendor_id,
            is_integrated: false,
        };
        let mut adapters = vec![
            make("NVIDIA RTX 5070", 1, 8192, 0x10de),
            make("nvidia rtx 5070", 2, 8192, 0x10de),
            make("NVIDIA GeForce RTX 5070", 1, 8192, 0x10de),
            make("NVIDIA RTX 5070", 3, 4096, 0x10de),
            make("NVIDIA RTX 5070", 4, 8192, 0x1002),
        ];
        deduplicate_adapters(&mut adapters);
        assert_eq!(
            adapters
                .iter()
                .map(|adapter| adapter.luid)
                .collect::<Vec<_>>(),
            [1, 3, 4]
        );
    }

    #[test]
    fn detects_known_browser_filenames_only() {
        for name in [
            "chrome",
            "msedge",
            "firefox",
            "brave",
            "arc",
            "opera",
            "vivaldi",
            "zen",
            "floorp",
            "waterfox",
            "360chrome",
            "360se",
            "qqbrowser",
            "sogouexplorer",
        ] {
            assert!(is_known_browser_exe(&format!("{name}.exe")));
        }
        assert!(is_known_browser_exe(r"C:\Program Files\Browser\CHROME.EXE"));
        assert!(is_known_browser_exe("C:/Browser/MSedge.EXE"));
        for name in [
            "",
            "chrome",
            "notchrome.exe",
            "chrome.exe.bak",
            "chrome.exe/helper.exe",
        ] {
            assert!(!is_known_browser_exe(name));
        }
    }

    #[test]
    fn packs_luid_parts_without_losing_bits() {
        assert_eq!(pack_luid(0, 9), 9);
        assert_eq!(pack_luid(0x1234_5678, 0x90ab_cdef), 0x1234_5678_90ab_cdef);
        assert_eq!(pack_luid(-1, 0x1234), 0xffff_ffff_0000_1234);
    }

    #[test]
    fn integrated_heuristic_prefers_dxgi_then_checks_vendor_and_vram() {
        assert!(is_integrated_heuristic(1, Some(1), 8192, 0x10de));
        assert!(is_integrated_heuristic(1, None, 1024, 0x8086));
        assert!(is_integrated_heuristic(1, Some(2), 512, 0x1002));
        assert!(!is_integrated_heuristic(1, None, 1025, 0x1002));
        assert!(!is_integrated_heuristic(1, Some(2), 512, 0x10de));
    }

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

    #[test]
    fn browser_notch_overlap_covers_maximized_and_top_snapped_split_windows() {
        let monitor = [0, 0, 1920, 1080];
        let notch_span = Some((860, 1060));
        // Maximized browser on primary monitor
        assert!(window_overlaps_top_notch(
            [-8, -8, 1928, 1048],
            monitor,
            true,
            notch_span
        ));
        // Left-half & right-half top-snapped browsers overlap the centered notch
        assert!(window_overlaps_top_notch(
            [0, 0, 960, 1040],
            monitor,
            false,
            notch_span
        ));
        assert!(window_overlaps_top_notch(
            [960, 0, 1920, 1040],
            monitor,
            false,
            notch_span
        ));
        // Floating browser below top edge should not trigger notch passthrough
        assert!(!window_overlaps_top_notch(
            [200, 120, 1600, 960],
            monitor,
            false,
            notch_span
        ));
        // Narrow browser pinned to top-left corner away from notch does not overlap
        assert!(!window_overlaps_top_notch(
            [0, 0, 620, 900],
            monitor,
            false,
            notch_span
        ));
        // Maximized browser on secondary left monitor does not trigger primary monitor notch
        assert!(!window_overlaps_top_notch(
            [-1920, 0, 0, 1080],
            monitor,
            true,
            notch_span
        ));
        for extra in [
            "librewolf",
            "chromium",
            "thorium",
            "quark",
            "yandex",
            "cent",
        ] {
            assert!(is_known_browser_exe(&format!("{extra}.exe")));
        }
    }
}
