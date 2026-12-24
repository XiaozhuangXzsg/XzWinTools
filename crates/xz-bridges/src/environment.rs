#[cfg(windows)]
pub use native::*;

#[cfg(not(windows))]
pub fn is_app_registered() -> bool {
    false
}

#[cfg(not(windows))]
pub fn register_windows_app(_: &std::path::Path, _: &str) -> Result<(), String> {
    Err("Application registration requires Windows".into())
}

#[cfg(not(windows))]
pub fn unregister_windows_app() -> Result<(), String> {
    Err("Application registration requires Windows".into())
}

pub fn is_desktop_rect_occluded(widget_hwnd: isize, rect: [i32; 4]) -> bool {
    is_desktop_rect_occluded_padded(widget_hwnd, rect, 0)
}

#[cfg(not(windows))]
pub fn is_desktop_rect_occluded_padded(_: isize, _: [i32; 4], _: i32) -> bool {
    false
}

#[cfg(not(windows))]
pub fn is_desktop_rect_fully_covered(_: isize, _: [i32; 4]) -> bool {
    false
}

#[cfg(not(windows))]
pub fn init_main_child_job() {}

#[cfg(not(windows))]
pub fn attach_child_to_main_job(_: &std::process::Child) {}

#[cfg(windows)]
mod child_job {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;
    use std::sync::atomic::{AtomicIsize, Ordering};

    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: u32 = 9;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;
    const JOB_OBJECT_LIMIT_BREAKAWAY_OK: u32 = 0x0000_0800;

    #[repr(C)]
    #[derive(Default)]
    struct IoCounters {
        read_operation_count: u64,
        write_operation_count: u64,
        other_operation_count: u64,
        read_transfer_count: u64,
        write_transfer_count: u64,
        other_transfer_count: u64,
    }

    #[repr(C)]
    #[derive(Default)]
    struct JobObjectBasicLimitInformation {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct JobObjectExtendedLimitInformation {
        basic_limit_information: JobObjectBasicLimitInformation,
        io_info: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateJobObjectW(security_attributes: *mut c_void, name: *const u16) -> *mut c_void;
        fn SetInformationJobObject(
            job: *mut c_void,
            info_class: u32,
            info: *const c_void,
            info_len: u32,
        ) -> i32;
        fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }

    static MAIN_JOB_HANDLE: AtomicIsize = AtomicIsize::new(0);

    /// Initializes an anonymous Windows Job Object with `KILL_ON_JOB_CLOSE` for the main
    /// Dynamic Island process so crashing or terminating it automatically cleans up all
    /// attached `--widgets-host` / `--widget` child processes.
    pub fn init_main_child_job() {
        if MAIN_JOB_HANDLE.load(Ordering::Acquire) != 0 {
            return;
        }
        unsafe {
            let job = CreateJobObjectW(std::ptr::null_mut(), std::ptr::null());
            if job.is_null() {
                return;
            }
            let mut info = JobObjectExtendedLimitInformation::default();
            info.basic_limit_information.limit_flags =
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
            let ok = SetInformationJobObject(
                job,
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                (&raw const info).cast(),
                std::mem::size_of::<JobObjectExtendedLimitInformation>() as u32,
            );
            if ok == 0 {
                let _ = CloseHandle(job);
                return;
            }
            if MAIN_JOB_HANDLE
                .compare_exchange(0, job as isize, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
            {
                let _ = CloseHandle(job);
            }
        }
    }

    pub fn attach_child_to_main_job(child: &std::process::Child) {
        let raw_job = MAIN_JOB_HANDLE.load(Ordering::Acquire);
        if raw_job == 0 {
            return;
        }
        unsafe {
            let _ = AssignProcessToJobObject(raw_job as *mut c_void, child.as_raw_handle());
        }
    }
}

#[cfg(windows)]
pub use child_job::{attach_child_to_main_job, init_main_child_job};

#[cfg(any(windows, test))]
pub(crate) fn rect_fully_covered_by(target: [i32; 4], occluder: [i32; 4]) -> bool {
    if target[2] <= target[0] || target[3] <= target[1] {
        return false;
    }
    occluder[0] <= target[0]
        && occluder[1] <= target[1]
        && occluder[2] >= target[2]
        && occluder[3] >= target[3]
}

#[cfg(any(windows, test))]
fn padded_rect([l, t, r, b]: [i32; 4], pad_px: i32) -> [i32; 4] {
    let pad = pad_px.max(0);
    [
        l.saturating_sub(pad),
        t.saturating_sub(pad),
        r.saturating_add(pad),
        b.saturating_add(pad),
    ]
}

#[cfg(any(windows, test))]
fn union_rect(a: [i32; 4], b: [i32; 4]) -> [i32; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub(crate) fn is_wallpaper_host_exe(exe_name: &str) -> bool {
    [
        "wallpaper32.exe",
        "wallpaper64.exe",
        "webwallpaper32.exe",
        "wallpaper_engine.exe",
        "lively.exe",
        "livelywpf.exe",
    ]
    .iter()
    .any(|name| exe_name.eq_ignore_ascii_case(name))
}

/// Window classes that never pollute DXGI desktop capture for desktop-locked widgets:
/// shell desktop/taskbar hosts, dynamic wallpaper canvases, and sibling XzIsland desktop
/// widgets/snap guides that carry `WDA_EXCLUDEFROMCAPTURE`.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub(crate) fn is_non_occluding_window_class(class: &str) -> bool {
    matches!(
        class,
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "NotifyIconOverflowWindow"
            | "TopLevelWindowForOverflowXamlIsland"
            | "WPEDesktopDX11Window"
            | "XzIsland.Native.DesktopWidget"
            | "XzIsland.FloatingWidget"
            | "XzIsland.SnapGuideOverlay"
    )
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub(crate) fn rects_overlap_inset(a: [i32; 4], b: [i32; 4], inset: i32) -> bool {
    let [l, t, r, bottom] = b;
    let inset = inset.max(0);
    let inner = [
        l.saturating_add(inset),
        t.saturating_add(inset),
        r.saturating_sub(inset),
        bottom.saturating_sub(inset),
    ];
    let b = if inner[0] < inner[2] && inner[1] < inner[3] {
        inner
    } else {
        b
    };
    a[0].max(b[0]) < a[2].min(b[2]) && a[1].max(b[1]) < a[3].min(b[3])
}

pub fn widget_mutex_name(widget_id: &str) -> String {
    let id = if widget_id.starts_with("builtin.") {
        widget_id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':') {
                    c
                } else {
                    '_'
                }
            })
            .collect()
    } else {
        widget_id.to_owned()
    };
    format!(r"Local\XzIsland.Widget.{id}")
}

#[cfg(not(windows))]
pub fn is_widget_instance_active(_: &str) -> bool {
    false
}

#[cfg(not(windows))]
pub fn list_open_widget_window_ids() -> std::collections::HashSet<String> {
    std::collections::HashSet::new()
}

#[cfg(not(windows))]
pub fn ensure_lan_sms_firewall_rule(_: u16) -> Result<String, String> {
    Err("Windows 防火墙仅在 Windows 上可用".into())
}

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
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::{
        ffi::OsString,
        io::ErrorKind,
        path::{Path, PathBuf},
    };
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
                    GetCurrentProcess, GetCurrentProcessId, OpenMutexW, OpenProcess,
                    QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
                    PROCESS_QUERY_LIMITED_INFORMATION, SYNCHRONIZATION_SYNCHRONIZE,
                },
            },
            UI::{
                Shell::{
                    SHQueryUserNotificationState, ShellExecuteW, QUNS_RUNNING_D3D_FULL_SCREEN,
                },
                WindowsAndMessaging::{
                    EnumWindows, FindWindowW, GetClassNameW, GetForegroundWindow, GetWindowRect,
                    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
                    IsWindowVisible, IsZoomed, PostMessageW, RegisterWindowMessageW,
                    SetForegroundWindow, ShowWindow, HWND_BROADCAST, SW_HIDE, SW_RESTORE, WM_CLOSE,
                },
            },
        },
    };

    const UNINSTALL_KEY: PCWSTR =
        w!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\XzIsland");
    const APP_PATH_KEY: PCWSTR =
        w!(r"Software\Microsoft\Windows\CurrentVersion\App Paths\xz-island.exe");
    // Match AppId in packaging/installer.iss so an installed copy has one visible entry.
    const INNO_UNINSTALL_KEY: PCWSTR = w!(
        r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{B8F6C2C4-31E4-4E53-A7B9-9A617D38C402}_is1"
    );
    const START_MENU_FOLDER: &str = "XzIsland Native";
    const SHORTCUTS: [(&str, PCWSTR); 2] = [
        ("XzIsland Native.lnk", w!("")),
        ("XzIsland 设置中心.lnk", w!("--settings")),
    ];

    struct RegistrationKey(HKEY);

    impl RegistrationKey {
        fn create(path: PCWSTR) -> Result<Self, String> {
            use windows::Win32::System::Registry::{RegCreateKeyExW, REG_OPTION_NON_VOLATILE};
            let mut key = HKEY::default();
            unsafe {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    path,
                    0,
                    PCWSTR::null(),
                    REG_OPTION_NON_VOLATILE,
                    KEY_SET_VALUE,
                    None,
                    &mut key,
                    None,
                )
            }
            .ok()
            .map_err(|err| err.to_string())?;
            Ok(Self(key))
        }

        fn string(&self, name: PCWSTR, value: impl AsRef<std::ffi::OsStr>) -> Result<(), String> {
            let data: Vec<u8> = value
                .as_ref()
                .encode_wide()
                .chain([0])
                .flat_map(u16::to_le_bytes)
                .collect();
            unsafe { RegSetValueExW(self.0, name, 0, REG_SZ, Some(&data)) }
                .ok()
                .map_err(|err| err.to_string())
        }

        fn dword(&self, name: PCWSTR, value: u32) -> Result<(), String> {
            use windows::Win32::System::Registry::REG_DWORD;
            unsafe { RegSetValueExW(self.0, name, 0, REG_DWORD, Some(&value.to_le_bytes())) }
                .ok()
                .map_err(|err| err.to_string())
        }
    }

    impl Drop for RegistrationKey {
        fn drop(&mut self) {
            let _ = unsafe { RegCloseKey(self.0) };
        }
    }

    fn executable_command(exe: &Path, option: &str) -> OsString {
        let mut command = OsString::from("\"");
        command.push(exe);
        command.push("\" ");
        command.push(option);
        command
    }

    fn start_menu_folder() -> Result<PathBuf, String> {
        use windows::Win32::{
            System::Com::CoTaskMemFree,
            UI::Shell::{FOLDERID_Programs, SHGetKnownFolderPath, KF_FLAG_DEFAULT},
        };
        let native = unsafe { SHGetKnownFolderPath(&FOLDERID_Programs, KF_FLAG_DEFAULT, None) }
            .map_err(|err| err.to_string())?;
        let path = PathBuf::from(OsString::from_wide(unsafe { native.as_wide() }));
        unsafe { CoTaskMemFree(Some(native.0.cast())) };
        Ok(path.join(START_MENU_FOLDER))
    }

    fn create_app_shortcuts(exe: &Path, directory: &Path) -> Result<(), String> {
        use windows::Win32::{
            System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER},
            UI::Shell::{IShellLinkW, ShellLink},
        };
        let _apartment = crate::Apartment::enter().map_err(|err| err.to_string())?;
        let folder = start_menu_folder()?;
        std::fs::create_dir_all(&folder).map_err(|err| err.to_string())?;
        let wide = |path: &Path| {
            path.as_os_str()
                .encode_wide()
                .chain([0])
                .collect::<Vec<_>>()
        };
        let target = wide(exe);
        let working_dir = wide(directory);
        let mut result = Ok(());
        for (name, arguments) in SHORTCUTS {
            let shortcut = wide(&folder.join(name));
            let saved = unsafe {
                (|| {
                    let link: IShellLinkW =
                        CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                    link.SetPath(PCWSTR(target.as_ptr()))?;
                    link.SetWorkingDirectory(PCWSTR(working_dir.as_ptr()))?;
                    link.SetArguments(arguments)?;
                    link.cast::<IPersistFile>()?
                        .Save(PCWSTR(shortcut.as_ptr()), true)
                })()
            };
            result = result.and(saved.map_err(|err| err.to_string()));
        }
        result
    }

    pub fn is_app_registered() -> bool {
        let mut data = vec![0u16; 32768];
        let mut len = (data.len() * size_of::<u16>()) as u32;
        let result = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                UNINSTALL_KEY,
                w!("UninstallString"),
                RRF_RT_REG_SZ,
                None,
                Some(data.as_mut_ptr().cast()),
                Some(&mut len),
            )
        };
        result.is_ok() && data[0] != 0
    }

    pub fn register_windows_app(exe_path: &Path, version: &str) -> Result<(), String> {
        let directory = exe_path
            .parent()
            .filter(|_| exe_path.is_absolute())
            .ok_or("Executable path must be absolute")?;
        let size = std::fs::metadata(exe_path)
            .map_err(|err| err.to_string())?
            .len();
        let mut icon = exe_path.as_os_str().to_owned();
        icon.push(",0");

        let app_path = RegistrationKey::create(APP_PATH_KEY)?;
        app_path.string(w!(""), exe_path)?;
        app_path.string(w!("Path"), directory)?;

        let uninstall = RegistrationKey::create(UNINSTALL_KEY)?;
        uninstall.string(w!("DisplayName"), START_MENU_FOLDER)?;
        uninstall.string(w!("DisplayVersion"), version)?;
        uninstall.string(w!("Publisher"), "XiaozhuangXzsg")?;
        uninstall.string(w!("DisplayIcon"), icon)?;
        uninstall.string(w!("InstallLocation"), directory)?;
        uninstall.string(
            w!("URLInfoAbout"),
            format!("https://github.com/{}", xz_core::GITHUB_REPO),
        )?;
        uninstall.dword(w!("NoModify"), 1)?;
        uninstall.dword(w!("NoRepair"), 1)?;
        let installed = crate::registry::ReadKey::open(HKEY_CURRENT_USER, INNO_UNINSTALL_KEY)
            .and_then(|key| key.string(w!("InstallLocation")))
            .is_some_and(|location| {
                location
                    .trim_end_matches(['\\', '/'])
                    .eq_ignore_ascii_case(&directory.to_string_lossy())
            });
        uninstall.dword(w!("SystemComponent"), u32::from(installed))?;
        uninstall.dword(
            w!("EstimatedSize"),
            size.div_ceil(1024).clamp(1024, u32::MAX.into()) as u32,
        )?;
        uninstall.string(
            w!("QuietUninstallString"),
            executable_command(exe_path, "--shutdown-for-uninstall"),
        )?;
        uninstall.string(
            w!("UninstallString"),
            executable_command(exe_path, "--uninstall"),
        )?;

        let _ = create_app_shortcuts(exe_path, directory);
        Ok(())
    }

    pub fn unregister_windows_app() -> Result<(), String> {
        use windows::Win32::{Foundation::ERROR_PATH_NOT_FOUND, System::Registry::RegDeleteTreeW};
        fn ignore_missing(result: std::io::Result<()>) -> Result<(), String> {
            match result {
                Err(err) if err.kind() != ErrorKind::NotFound => Err(err.to_string()),
                _ => Ok(()),
            }
        }
        let mut result = Ok(());
        for path in [UNINSTALL_KEY, APP_PATH_KEY] {
            let status = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, path) };
            if !matches!(status, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) {
                result = result.and(status.ok().map_err(|err| err.to_string()));
            }
        }
        result.and({
            start_menu_folder().and_then(|folder| {
                let mut result = Ok(());
                for (name, _) in SHORTCUTS {
                    result = result.and(ignore_missing(std::fs::remove_file(folder.join(name))));
                }
                result.and(ignore_missing(std::fs::remove_dir(folder)))
            })
        })
    }

    #[cfg(test)]
    #[test]
    fn quotes_full_executable_path_for_both_uninstall_modes() {
        assert_eq!(
            unsafe { UNINSTALL_KEY.to_string() }.unwrap(),
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall\XzIsland"
        );
        assert_eq!(
            unsafe { APP_PATH_KEY.to_string() }.unwrap(),
            r"Software\Microsoft\Windows\CurrentVersion\App Paths\xz-island.exe"
        );
        let exe = Path::new(r"C:\Program Files\灵动岛\xz-island.exe");
        assert_eq!(exe.parent().unwrap(), Path::new(r"C:\Program Files\灵动岛"));
        assert_eq!(
            executable_command(exe, "--uninstall"),
            r#""C:\Program Files\灵动岛\xz-island.exe" --uninstall"#
        );
        assert_eq!(
            executable_command(exe, "--shutdown-for-uninstall"),
            r#""C:\Program Files\灵动岛\xz-island.exe" --shutdown-for-uninstall"#
        );
    }

    // windows 0.58 requires Win32_Security for its wrapper even with null attributes.
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateMutexW(
            mutex_attributes: *const std::ffi::c_void,
            initial_owner: BOOL,
            name: PCWSTR,
        ) -> HANDLE;
        fn ProcessIdToSessionId(pid: u32, session: *mut u32) -> BOOL;
        fn GetSystemDirectoryW(buffer: *mut u16, size: u32) -> u32;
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
        if already_exists {
            let _ = unsafe { CloseHandle(handle) };
            return None;
        }
        Some(SingleInstanceGuard { handle })
    }

    pub fn is_widget_instance_active(widget_id: &str) -> bool {
        let name: Vec<_> = widget_mutex_name(widget_id)
            .encode_utf16()
            .chain([0])
            .collect();
        if let Ok(handle) =
            unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, PCWSTR(name.as_ptr())) }
        {
            let _ = unsafe { CloseHandle(handle) };
            return true;
        }
        is_window_open_by_suffix(&format!("[{widget_id}]"))
    }

    /// Requests normal window shutdown and waits for this session's XzIsland processes.
    pub fn close_xzisland_instances() -> Result<(), String> {
        use std::{
            thread,
            time::{Duration, Instant},
        };
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};

        unsafe extern "system" fn request_close(hwnd: HWND, context: LPARAM) -> BOOL {
            let pids = unsafe { &*(context.0 as *const Vec<u32>) };
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
            if pids.contains(&pid) {
                let _ = unsafe { PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0)) };
            }
            true.into()
        }

        let current = std::process::id();
        let mut session = 0;
        unsafe { ProcessIdToSessionId(current, &mut session) }
            .ok()
            .map_err(|error| error.to_string())?;
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut system = System::new();
        loop {
            system.refresh_processes_specifics(
                ProcessesToUpdate::All,
                true,
                ProcessRefreshKind::nothing(),
            );
            let pids: Vec<_> = system
                .processes()
                .values()
                .filter_map(|process| {
                    let pid = process.pid().as_u32();
                    if pid == current || !process.name().eq_ignore_ascii_case("xz-island.exe") {
                        return None;
                    }
                    let mut other_session = 0;
                    let same_session = unsafe { ProcessIdToSessionId(pid, &mut other_session) }
                        .as_bool()
                        && other_session == session;
                    same_session.then_some(pid)
                })
                .collect();
            if pids.is_empty() {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err("XzIsland 仍在运行。请退出托盘程序和悬浮窗后重试。".into());
            }
            unsafe {
                use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, HWND_MESSAGE};
                let _ = EnumWindows(Some(request_close), LPARAM((&raw const pids) as isize));
                // EnumWindows skips HWND_MESSAGE windows (e.g. `--widgets-host` control window);
                // explicitly enumerate message-only host windows so they exit immediately instead
                // of stalling on IDLE_EXIT_GRACE.
                let host_class = windows::core::w!("XzIsland.Native.WidgetHost");
                let mut msg_hwnd = HWND::default();
                loop {
                    let Ok(found) =
                        FindWindowExW(HWND_MESSAGE, msg_hwnd, host_class, PCWSTR::null())
                    else {
                        break;
                    };
                    if found.0.is_null() {
                        break;
                    }
                    let mut pid = 0;
                    GetWindowThreadProcessId(found, Some(&mut pid));
                    if pids.contains(&pid) {
                        let _ = PostMessageW(found, WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                    msg_hwnd = found;
                }
            }
            thread::sleep(Duration::from_millis(150));
        }
    }

    pub fn ensure_lan_sms_firewall_rule(port: u16) -> Result<String, String> {
        use std::{os::windows::process::CommandExt, path::PathBuf, process::Command};
        if port == 0 {
            return Err("无效的防火墙端口".into());
        }
        let mut path = [0u16; 260];
        let length = unsafe { GetSystemDirectoryW(path.as_mut_ptr(), path.len() as u32) } as usize;
        if length == 0 || length >= path.len() {
            return Err("无法定位 Windows 系统目录".into());
        }
        let netsh = PathBuf::from(std::ffi::OsString::from_wide(&path[..length])).join("netsh.exe");
        let name = format!("XzIsland LAN SMS {port}");
        let output = Command::new(&netsh)
            .args([
                "advfirewall",
                "firewall",
                "show",
                "rule",
                &format!("name={name}"),
            ])
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .output()
            .map_err(|error| error.to_string())?;
        if output.status.success()
            && output
                .stdout
                .windows(name.len())
                .any(|value| value == name.as_bytes())
        {
            return Ok(format!("防火墙端口 {port} 已放行"));
        }
        let file: Vec<_> = netsh.as_os_str().encode_wide().chain([0]).collect();
        let parameters: Vec<_> = format!(
            r#"advfirewall firewall add rule name="{name}" dir=in action=allow protocol=TCP localport={port} profile=private,domain"#
        ).encode_utf16().chain([0]).collect();
        let result = unsafe {
            ShellExecuteW(
                HWND::default(),
                w!("runas"),
                PCWSTR(file.as_ptr()),
                PCWSTR(parameters.as_ptr()),
                PCWSTR::null(),
                SW_HIDE,
            )
        };
        if result.0 as isize <= 32 {
            return Err(format!(
                "无法启动防火墙授权（Windows 错误 {}）",
                result.0 as isize
            ));
        }
        Ok(format!("Windows 已启动端口 {port} 的防火墙放行命令"))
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

    /// Performs a single `EnumWindows` pass to collect all visible widget IDs encoded as
    /// trailing `[widget_id]` suffixes (plus `Mac 程序坞` -> `builtin.mac_dock`), avoiding
    /// O(N) full-desktop window enumerations per probe cycle.
    pub fn list_open_widget_window_ids() -> std::collections::HashSet<String> {
        unsafe extern "system" fn collect(hwnd: HWND, context: LPARAM) -> BOOL {
            if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
                return true.into();
            }
            let length = unsafe { GetWindowTextLengthW(hwnd) } as usize;
            if !(3..=256).contains(&length) {
                return true.into();
            }
            let mut buf = vec![0u16; length + 2];
            let copied = unsafe { GetWindowTextW(hwnd, &mut buf) } as usize;
            if copied == 0 || copied >= buf.len() - 1 {
                return true.into();
            }
            let title = String::from_utf16_lossy(&buf[..copied]);
            let ids = unsafe { &mut *(context.0 as *mut std::collections::HashSet<String>) };
            if let Some(start) = title.rfind('[') {
                if title.ends_with(']') && start + 1 < title.len() - 1 {
                    let id = &title[start + 1..title.len() - 1];
                    if !id.is_empty() {
                        ids.insert(id.to_owned());
                    }
                }
            } else if title.ends_with("Mac 程序坞") {
                ids.insert("builtin.mac_dock".to_owned());
            }
            true.into()
        }

        let mut ids = std::collections::HashSet::new();
        let _ = unsafe { EnumWindows(Some(collect), LPARAM((&raw mut ids) as isize)) };
        ids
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
            let mut path = [0u16; 1024];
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

    /// Returns `true` when `rect` is 100% covered by an opaque upper application window
    /// (or an exclusive D3D fullscreen app on the SAME monitor), allowing desktop-locked widgets
    /// to enter 0 FPS GPU sleep and stop background WGC wallpaper capture with zero visual impact.
    pub fn is_desktop_rect_fully_covered(widget_hwnd: isize, rect: [i32; 4]) -> bool {
        use crate::app_launcher::native::{window_class, window_exe};
        use windows::Win32::{
            Graphics::Dwm::DWMWA_CLOAKED,
            UI::WindowsAndMessaging::{
                GetLayeredWindowAttributes, GetTopWindow, GetWindow, GetWindowLongW, IsIconic,
                GWL_EXSTYLE, GW_HWNDNEXT, LWA_ALPHA, LWA_COLORKEY, WS_EX_LAYERED,
                WS_EX_NOREDIRECTIONBITMAP, WS_EX_TRANSPARENT,
            },
        };
        if rect[2] <= rect[0] || rect[3] <= rect[1] {
            return false;
        }
        // Only treat exclusive D3D fullscreen as full-coverage when the fullscreen foreground
        // window is on the SAME monitor covering `rect` (never freeze primary-screen widgets
        // when the user watches a fullscreen video or game on a secondary monitor).
        unsafe {
            if SHQueryUserNotificationState().ok() == Some(QUNS_RUNNING_D3D_FULL_SCREEN) {
                let fg = GetForegroundWindow();
                if !fg.0.is_null() {
                    let monitor = MonitorFromWindow(fg, MONITOR_DEFAULTTONULL);
                    let mut info = MONITORINFO {
                        cbSize: size_of::<MONITORINFO>() as u32,
                        ..Default::default()
                    };
                    if GetMonitorInfoW(monitor, &mut info).as_bool() {
                        let mon_rect = [
                            info.rcMonitor.left,
                            info.rcMonitor.top,
                            info.rcMonitor.right,
                            info.rcMonitor.bottom,
                        ];
                        if super::rect_fully_covered_by(rect, mon_rect) {
                            return true;
                        }
                    }
                }
            }
        }
        let mut current = unsafe { GetTopWindow(None) };
        let mut visited = std::collections::HashSet::new();
        while let Ok(hwnd) = current {
            if hwnd.0 as isize == widget_hwnd || !visited.insert(hwnd.0) {
                break;
            }
            let covered = unsafe {
                if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                    false
                } else {
                    // Fast local-rect prune first (zero DWM IPC / zero OpenProcess for >95% of windows).
                    let mut raw_rect = RECT::default();
                    let rough_covers = GetWindowRect(hwnd, &mut raw_rect).is_ok()
                        && super::rect_fully_covered_by(
                            rect,
                            [raw_rect.left, raw_rect.top, raw_rect.right, raw_rect.bottom],
                        );
                    if !rough_covers {
                        false
                    } else {
                        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                        let is_transparent =
                            ex & WS_EX_TRANSPARENT.0 != 0 || ex & WS_EX_NOREDIRECTIONBITMAP.0 != 0;
                        // Skip semi-transparent / per-pixel alpha layered windows (e.g. UpdateLayeredWindow
                        // where GetLayeredWindowAttributes fails, or LWA_COLORKEY / alpha < 250) so
                        // widgets visible through translucent overlays never falsely sleep.
                        let is_translucent = if ex & WS_EX_LAYERED.0 != 0 {
                            let mut alpha = 255u8;
                            let mut flags = windows::Win32::UI::WindowsAndMessaging::LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
                            match GetLayeredWindowAttributes(
                                hwnd,
                                None,
                                Some(&mut alpha),
                                Some(&mut flags),
                            ) {
                                Ok(()) => {
                                    (flags.0 & LWA_COLORKEY.0 != 0)
                                        || ((flags.0 & LWA_ALPHA.0 != 0) && alpha < 250)
                                }
                                Err(_) => true,
                            }
                        } else {
                            false
                        };
                        if is_transparent || is_translucent {
                            false
                        } else {
                            let mut cloaked = 0u32;
                            // Conservatively treat failed DWMWA_CLOAKED queries as non-occluding.
                            let is_cloaked = match DwmGetWindowAttribute(
                                hwnd,
                                DWMWA_CLOAKED,
                                (&raw mut cloaked).cast(),
                                size_of::<u32>() as u32,
                            ) {
                                Ok(()) => cloaked != 0,
                                Err(_) => true,
                            };
                            if is_cloaked {
                                false
                            } else {
                                let class = window_class(hwnd);
                                if super::is_non_occluding_window_class(&class)
                                    || window_exe(hwnd)
                                        .is_some_and(|exe| is_wallpaper_host_exe(&exe))
                                {
                                    false
                                } else {
                                    let mut bounds = RECT::default();
                                    // Require exact DWM extended frame bounds (avoid falling back
                                    // to oversized GetWindowRect drop-shadow borders).
                                    DwmGetWindowAttribute(
                                        hwnd,
                                        DWMWA_EXTENDED_FRAME_BOUNDS,
                                        (&raw mut bounds).cast(),
                                        size_of::<RECT>() as u32,
                                    )
                                    .is_ok()
                                        && super::rect_fully_covered_by(
                                            rect,
                                            [bounds.left, bounds.top, bounds.right, bounds.bottom],
                                        )
                                }
                            }
                        }
                    }
                }
            };
            if covered {
                return true;
            }
            current = unsafe { GetWindow(hwnd, GW_HWNDNEXT) };
        }
        false
    }

    pub fn is_desktop_rect_occluded_padded(
        widget_hwnd: isize,
        rect: [i32; 4],
        pad_px: i32,
    ) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::{GetTopWindow, GetWindow, GW_HWNDNEXT};
        let rect = padded_rect(rect, pad_px);
        let mut current = unsafe { GetTopWindow(None) };
        // A concurrent Z-order change can revisit a handle.
        let mut visited = std::collections::HashSet::new();
        while let Ok(hwnd) = current {
            if hwnd.0 as isize == widget_hwnd || !visited.insert(hwnd.0) {
                break;
            }
            if window_occludes(hwnd, rect) {
                return true;
            }
            current = unsafe { GetWindow(hwnd, GW_HWNDNEXT) };
        }
        false
    }

    fn window_occludes(hwnd: HWND, rect: [i32; 4]) -> bool {
        use crate::app_launcher::native::{window_class, window_exe};
        use windows::Win32::{
            Graphics::Dwm::DWMWA_CLOAKED,
            UI::WindowsAndMessaging::{GetWindowLongW, IsIconic, GWL_EXSTYLE, WS_EX_TRANSPARENT},
        };
        let mut bounds = RECT::default();
        unsafe {
            if !IsWindowVisible(hwnd).as_bool()
                || IsIconic(hwnd).as_bool()
                || GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0 != 0
            {
                return false;
            }
            let mut cloaked = 0u32;
            if DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                (&raw mut cloaked).cast(),
                size_of::<u32>() as u32,
            )
            .is_ok()
                && cloaked != 0
            {
                return false;
            }
            let class = window_class(hwnd);
            if super::is_non_occluding_window_class(&class) {
                return false;
            }
            let coords = |r: RECT| [r.left, r.top, r.right, r.bottom];
            let frame = DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&raw mut bounds).cast(),
                size_of::<RECT>() as u32,
            )
            .ok()
            .map(|()| coords(bounds));
            let window = GetWindowRect(hwnd, &mut bounds)
                .ok()
                .map(|()| coords(bounds));
            // DWM and USER32 may report different animation frames.
            let Some(win_rect) = frame.into_iter().chain(window).reduce(union_rect) else {
                return false;
            };
            rects_overlap_inset(rect, win_rect, 0)
                && !window_exe(hwnd).is_some_and(|exe| is_wallpaper_host_exe(&exe))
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
    fn wallpaper_hosts_match_only_known_executables() {
        for exe in [
            "Wallpaper32.EXE",
            "wallpaper64.exe",
            "WebWallpaper32.exe",
            "wallpaper_engine.exe",
            "Lively.exe",
            "LivelyWPF.exe",
        ] {
            assert!(is_wallpaper_host_exe(exe));
        }
        assert!(!is_wallpaper_host_exe("wallpaper64.exe.bak"));
        assert!(!is_wallpaper_host_exe("explorer.exe"));
    }

    #[test]
    fn padding_expands_all_edges_without_shrinking_or_overflow() {
        let rect = [-20, 5, 80, 105];
        assert_eq!(padded_rect(rect, -5), rect);
        assert_eq!(padded_rect(rect, 4), [-24, 1, 84, 109]);
        let full = [i32::MIN, i32::MIN, i32::MAX, i32::MAX];
        assert_eq!(padded_rect(full, 1), full);
    }

    #[test]
    fn union_counts_one_pixel_overlap_but_excludes_touching_edges() {
        let window = union_rect([10, 12, 30, 40], [12, 8, 35, 36]);
        assert_eq!(window, [10, 8, 35, 40]);
        let widget = [0, 10, 9, 20];
        assert!(!rects_overlap_inset(padded_rect(widget, 1), window, 0));
        assert!(rects_overlap_inset(padded_rect(widget, 2), window, 0));
        assert!(rects_overlap_inset([34, 10, 40, 20], window, 0));
    }

    #[test]
    fn inset_requires_positive_overlap_and_preserves_tiny_windows() {
        let b = [-10, -10, 10, 10];
        assert!(!rects_overlap_inset([-12, 0, -8, 5], b, 2));
        assert!(rects_overlap_inset([-12, 0, -7, 5], b, 2));
        assert!(!rects_overlap_inset([0, 8, 3, 12], b, 2));
        assert!(!rects_overlap_inset([0, 0, 0, 1], b, 2));
        assert!(rects_overlap_inset(b, [1, 1, 3, 3], 2));
    }

    #[test]
    fn widget_mutex_name_keeps_plugin_ids_and_sanitizes_builtin_ids() {
        assert_eq!(
            widget_mutex_name("builtin.clock:副本/1"),
            r"Local\XzIsland.Widget.builtin.clock:___1"
        );
        assert_eq!(
            widget_mutex_name("example.test-plugin"),
            r"Local\XzIsland.Widget.example.test-plugin"
        );
    }

    #[cfg(windows)]
    #[test]
    fn widget_is_detected_before_its_window_exists() {
        let id = format!("builtin.mutex-test:{}", std::process::id());
        assert!(!is_widget_instance_active(&id));
        let guard = acquire_single_instance(&widget_mutex_name(&id)).unwrap();
        assert!(is_widget_instance_active(&id));
        drop(guard);
        assert!(!is_widget_instance_active(&id));
    }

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

    #[test]
    fn sibling_widgets_and_snap_guides_do_not_trigger_desktop_occlusion() {
        for cls in [
            "Progman",
            "WorkerW",
            "WPEDesktopDX11Window",
            "XzIsland.Native.DesktopWidget",
            "XzIsland.FloatingWidget",
            "XzIsland.SnapGuideOverlay",
        ] {
            assert!(
                is_non_occluding_window_class(cls),
                "expected {cls} to be exempt from desktop occlusion"
            );
        }
        for app_cls in [
            "Chrome_WidgetWin_1",
            "Qt51514QWindowIcon",
            "XzIsland.Native.Settings",
            "ApplicationFrameWindow",
        ] {
            assert!(
                !is_non_occluding_window_class(app_cls),
                "expected {app_cls} to be treated as a real occluding upper window"
            );
        }
    }

    #[test]
    fn full_coverage_geometry_detects_complete_vs_partial_overlap() {
        let widget = [1600, 320, 1904, 464];
        assert!(rect_fully_covered_by(widget, [0, 0, 1920, 1080]));
        assert!(rect_fully_covered_by(widget, [1600, 320, 1904, 464]));
        // Partial overlap must NOT mark widget fully covered
        assert!(!rect_fully_covered_by(widget, [0, 0, 1700, 1080]));
        assert!(!rect_fully_covered_by(widget, [1601, 320, 1920, 1080]));
        assert!(!rect_fully_covered_by([10, 10, 10, 10], [0, 0, 100, 100]));
    }
}
