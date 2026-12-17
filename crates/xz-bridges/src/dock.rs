use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use xz_core::DockPinnedApp;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RunningDockApp {
    pub exe_key: String,
    pub exe_path: PathBuf,
    pub display_name: String,
    pub hwnds: Vec<isize>,
    pub is_foreground: bool,
    pub all_minimized: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RecycleBinInfo {
    pub item_count: u64,
    pub total_bytes: u64,
}

pub fn normalize_exe_key(path: &str) -> String {
    let trimmed = path.trim().trim_matches('"');
    let normalized = trimmed.replace('/', "\\").to_ascii_lowercase();
    if let Some(stripped) = normalized.strip_prefix(r"\\?\") {
        stripped.to_owned()
    } else {
        normalized
    }
}

pub fn display_name_from_path(path: &str) -> String {
    let lower = normalize_exe_key(path);
    if lower == "ms-settings:" {
        return "系统设置".to_owned();
    }
    let stem = Path::new(path.trim().trim_matches('"'))
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("应用");
    match stem.to_ascii_lowercase().as_str() {
        "explorer" => "文件资源管理器".to_owned(),
        "msedge" => "Microsoft Edge".to_owned(),
        "chrome" => "Google Chrome".to_owned(),
        "firefox" => "Firefox".to_owned(),
        "code" => "VS Code".to_owned(),
        "wt" | "windowsterminal" => "终端".to_owned(),
        "powershell" | "pwsh" => "PowerShell".to_owned(),
        "notepad" => "记事本".to_owned(),
        "taskmgr" => "任务管理器".to_owned(),
        "wechat" | "weixin" => "微信".to_owned(),
        "qq" => "QQ".to_owned(),
        "cloudmusic" => "网易云音乐".to_owned(),
        "qqmusic" => "QQ 音乐".to_owned(),
        "spotify" => "Spotify".to_owned(),
        _ => {
            let mut chars = stem.chars();
            match chars.next() {
                Some(first) if first.is_ascii_lowercase() => {
                    format!("{}{}", first.to_ascii_uppercase(), chars.as_str())
                }
                _ => stem.to_owned(),
            }
        }
    }
}

#[derive(Clone, Debug)]
struct RawWindowSample {
    hwnd: isize,
    exe_path: PathBuf,
    title: String,
    is_foreground: bool,
    is_minimized: bool,
}

fn group_running_windows(samples: Vec<RawWindowSample>) -> Vec<RunningDockApp> {
    let mut order: Vec<String> = Vec::new();
    let mut map: HashMap<String, RunningDockApp> = HashMap::new();
    for s in samples {
        let key = normalize_exe_key(&s.exe_path.to_string_lossy());
        if key.is_empty() {
            continue;
        }
        let entry = map.entry(key.clone()).or_insert_with(|| {
            order.push(key.clone());
            let name = display_name_from_path(&s.exe_path.to_string_lossy());
            let display_name = if name.is_empty() && !s.title.is_empty() {
                s.title.clone()
            } else {
                name
            };
            RunningDockApp {
                exe_key: key.clone(),
                exe_path: s.exe_path.clone(),
                display_name,
                hwnds: Vec::new(),
                is_foreground: false,
                all_minimized: true,
            }
        });
        entry.hwnds.push(s.hwnd);
        if s.is_foreground {
            entry.is_foreground = true;
        }
        if !s.is_minimized {
            entry.all_minimized = false;
        }
    }
    order.into_iter().filter_map(|k| map.remove(&k)).collect()
}

pub fn default_pinned_apps() -> Vec<DockPinnedApp> {
    let mut apps = Vec::new();
    let win_dir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_owned());
    let explorer = PathBuf::from(&win_dir).join("explorer.exe");
    if explorer.exists() {
        apps.push(DockPinnedApp {
            name: "访达 · 资源管理器".to_owned(),
            path: explorer.to_string_lossy().into_owned(),
            args: String::new(),
        });
    }

    let browser_candidates = [
        (
            "Google Chrome",
            r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        ),
        (
            "Google Chrome",
            r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
        ),
        (
            "Microsoft Edge",
            r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        ),
        (
            "Microsoft Edge",
            r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
        ),
        ("Firefox", r"C:\Program Files\Mozilla Firefox\firefox.exe"),
    ];
    for (name, candidate) in browser_candidates {
        if Path::new(candidate).exists() {
            apps.push(DockPinnedApp {
                name: name.to_owned(),
                path: candidate.to_owned(),
                args: String::new(),
            });
            break;
        }
    }

    let local_app = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let wt_path = PathBuf::from(&local_app)
        .join("Microsoft")
        .join("WindowsApps")
        .join("wt.exe");
    if wt_path.exists() {
        apps.push(DockPinnedApp {
            name: "终端".to_owned(),
            path: wt_path.to_string_lossy().into_owned(),
            args: String::new(),
        });
    } else {
        let ps = PathBuf::from(&win_dir).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        if ps.exists() {
            apps.push(DockPinnedApp {
                name: "PowerShell".to_owned(),
                path: ps.to_string_lossy().into_owned(),
                args: String::new(),
            });
        }
    }

    let notepad = PathBuf::from(&win_dir).join("notepad.exe");
    if notepad.exists() {
        apps.push(DockPinnedApp {
            name: "记事本".to_owned(),
            path: notepad.to_string_lossy().into_owned(),
            args: String::new(),
        });
    }

    let taskmgr = PathBuf::from(&win_dir).join(r"System32\Taskmgr.exe");
    if taskmgr.exists() {
        apps.push(DockPinnedApp {
            name: "任务管理器".to_owned(),
            path: taskmgr.to_string_lossy().into_owned(),
            args: String::new(),
        });
    }

    apps
}

#[cfg(windows)]
mod native {
    use super::*;
    use std::ffi::c_void;
    use windows::{
        core::{w, PCWSTR, PWSTR},
        Win32::{
            Foundation::{CloseHandle, BOOL, HWND, LPARAM, RECT, WPARAM},
            Graphics::{
                Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED},
                Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST},
            },
            System::Threading::{
                GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
                PROCESS_QUERY_LIMITED_INFORMATION,
            },
            UI::{
                Shell::{SHEmptyRecycleBinW, SHQueryRecycleBinW, SHQUERYRBINFO},
                WindowsAndMessaging::*,
            },
        },
    };

    fn process_image_path(pid: u32) -> Option<PathBuf> {
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut buf = vec![0u16; 512];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok();
            let _ = CloseHandle(handle);
            if !ok || len == 0 {
                return None;
            }
            Some(PathBuf::from(String::from_utf16_lossy(
                &buf[..len as usize],
            )))
        }
    }

    fn window_class_name(hwnd: HWND) -> String {
        let mut buf = [0u16; 128];
        let len = unsafe { GetClassNameW(hwnd, &mut buf) };
        if len <= 0 {
            String::new()
        } else {
            String::from_utf16_lossy(&buf[..len as usize])
        }
    }

    fn window_title(hwnd: HWND) -> String {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            SendMessageTimeoutW, SMTO_ABORTIFHUNG, WM_GETTEXT,
        };
        let mut buf = [0u16; 256];
        let mut copied = 0usize;
        let ok = unsafe {
            SendMessageTimeoutW(
                hwnd,
                WM_GETTEXT,
                WPARAM(buf.len()),
                LPARAM(buf.as_mut_ptr() as isize),
                SMTO_ABORTIFHUNG,
                50,
                Some(&mut copied),
            )
        };
        if ok.0 == 0 || copied == 0 {
            String::new()
        } else {
            let len = copied.min(buf.len());
            String::from_utf16_lossy(&buf[..len])
        }
    }

    fn is_cloaked(hwnd: HWND) -> bool {
        let mut cloaked: u32 = 0;
        let ok = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                (&mut cloaked as *mut u32).cast::<c_void>(),
                std::mem::size_of::<u32>() as u32,
            )
            .is_ok()
        };
        ok && cloaked != 0
    }

    struct EnumCtx {
        self_pid: u32,
        fg_hwnd: HWND,
        samples: Vec<RawWindowSample>,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut EnumCtx);
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        if GetWindow(hwnd, GW_OWNER).is_ok_and(|owner| !owner.0.is_null()) {
            return BOOL(1);
        }
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex & WS_EX_TOOLWINDOW.0) != 0 || (ex & WS_EX_NOACTIVATE.0) != 0 {
            return BOOL(1);
        }
        if is_cloaked(hwnd) {
            return BOOL(1);
        }
        let class = window_class_name(hwnd);
        if matches!(
            class.as_str(),
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "Windows.UI.Core.CoreWindow"
                | "EdgeUiInputTopWndClass"
                | "XamlExplorerHostIslandWindow"
        ) || class.starts_with("XzIsland.")
        {
            return BOOL(1);
        }
        let title = window_title(hwnd);
        if title.trim().is_empty() {
            return BOOL(1);
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || pid == ctx.self_pid {
            return BOOL(1);
        }
        let is_minimized = IsIconic(hwnd).as_bool();
        if !is_minimized {
            let mut rect = RECT::default();
            if GetWindowRect(hwnd, &mut rect).is_err()
                || (rect.right - rect.left) < 40
                || (rect.bottom - rect.top) < 30
            {
                return BOOL(1);
            }
        }
        let Some(exe_path) = process_image_path(pid) else {
            return BOOL(1);
        };
        let file_lower = exe_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if matches!(
            file_lower.as_str(),
            "xz-island.exe"
                | "textinputhost.exe"
                | "shellexperiencehost.exe"
                | "searchhost.exe"
                | "startmenuexperiencehost.exe"
                | "lockapp.exe"
                | "applicationframehost.exe"
        ) {
            return BOOL(1);
        }
        ctx.samples.push(RawWindowSample {
            hwnd: hwnd.0 as isize,
            exe_path,
            title,
            is_foreground: hwnd == ctx.fg_hwnd,
            is_minimized,
        });
        BOOL(1)
    }

    pub fn enumerate_running_apps() -> Vec<RunningDockApp> {
        let mut ctx = EnumCtx {
            self_pid: unsafe { GetCurrentProcessId() },
            fg_hwnd: unsafe { GetForegroundWindow() },
            samples: Vec::new(),
        };
        let _ =
            unsafe { EnumWindows(Some(enum_proc), LPARAM((&mut ctx as *mut EnumCtx) as isize)) };
        group_running_windows(ctx.samples)
    }

    pub fn activate_or_toggle_app(hwnds: &[isize], is_foreground: bool) {
        let Some(&first) = hwnds.first() else {
            return;
        };
        let hwnd = HWND(first as *mut c_void);
        unsafe {
            if is_foreground && !IsIconic(hwnd).as_bool() {
                for &raw in hwnds {
                    let _ = ShowWindowAsync(HWND(raw as *mut c_void), SW_MINIMIZE);
                }
            } else {
                crate::app_launcher::native::activate_visible_window(hwnd);
            }
        }
    }

    pub fn close_app_windows(hwnds: &[isize]) {
        for &raw in hwnds {
            let hwnd = HWND(raw as *mut c_void);
            let _ = unsafe { PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
    }

    pub fn launch_dock_app(path: &str, args: &str) -> Result<(), String> {
        if args.trim().is_empty()
            && crate::app_launcher::native::try_activate_running_shortcut_exe(path)
        {
            return Ok(());
        }
        crate::shell_launch::open_detached(path, args).map_err(|_| format!("无法启动应用：{path}"))
    }

    pub fn query_recycle_bin() -> RecycleBinInfo {
        let mut info = SHQUERYRBINFO {
            cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
            ..Default::default()
        };
        if unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut info) }.is_ok() {
            RecycleBinInfo {
                item_count: info.i64NumItems.max(0) as u64,
                total_bytes: info.i64Size.max(0) as u64,
            }
        } else {
            RecycleBinInfo::default()
        }
    }

    pub fn open_recycle_bin() {
        let _ = launch_dock_app("shell:RecycleBinFolder", "");
    }

    pub fn empty_recycle_bin(hwnd: isize) {
        let _ = unsafe { SHEmptyRecycleBinW(HWND(hwnd as *mut c_void), PCWSTR::null(), 0) };
    }

    pub fn is_foreground_fullscreen() -> bool {
        unsafe {
            let fg = GetForegroundWindow();
            if fg.0.is_null() || !IsWindowVisible(fg).as_bool() || IsIconic(fg).as_bool() {
                return false;
            }
            let class = window_class_name(fg);
            if matches!(
                class.as_str(),
                "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
            ) || class.starts_with("XzIsland.")
            {
                return false;
            }
            let mut wr = RECT::default();
            if GetWindowRect(fg, &mut wr).is_err() {
                return false;
            }
            let mon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !GetMonitorInfoW(mon, &mut mi).as_bool() {
                return false;
            }
            let mr = mi.rcMonitor;
            wr.left <= mr.left + 2
                && wr.top <= mr.top + 2
                && wr.right >= mr.right - 2
                && wr.bottom >= mr.bottom - 2
        }
    }

    fn set_windows_taskbar_visible(visible: bool) {
        let cmd = if visible { SW_SHOW } else { SW_HIDE };
        unsafe {
            if let Ok(primary) = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) {
                if !primary.0.is_null() {
                    let _ = ShowWindow(primary, cmd);
                }
            }
            let mut prev = HWND::default();
            while let Ok(sec) = FindWindowExW(
                HWND::default(),
                prev,
                w!("Shell_SecondaryTrayWnd"),
                PCWSTR::null(),
            ) {
                if sec.0.is_null() {
                    break;
                }
                let _ = ShowWindow(sec, cmd);
                prev = sec;
            }
        }
    }

    pub fn restore_windows_taskbar() {
        set_windows_taskbar_visible(true);
    }

    /// Opt-in reversible guard for hiding Windows native taskbar while Mac Dock runs.
    /// Guarantees `SW_SHOW` restoration unconditionally on Drop / exit.
    pub struct TaskbarVisibilityGuard {
        hidden: bool,
    }

    impl TaskbarVisibilityGuard {
        pub fn new() -> Self {
            Self { hidden: false }
        }

        pub fn set_hidden(&mut self, hide: bool) {
            if self.hidden != hide {
                set_windows_taskbar_visible(!hide);
                self.hidden = hide;
            }
        }

        pub fn is_hidden(&self) -> bool {
            self.hidden
        }
    }

    impl Default for TaskbarVisibilityGuard {
        fn default() -> Self {
            Self::new()
        }
    }

    impl Drop for TaskbarVisibilityGuard {
        fn drop(&mut self) {
            if self.hidden {
                restore_windows_taskbar();
                self.hidden = false;
            }
        }
    }
}

#[cfg(not(windows))]
mod native {
    use super::*;

    pub fn enumerate_running_apps() -> Vec<RunningDockApp> {
        Vec::new()
    }
    pub fn activate_or_toggle_app(_hwnds: &[isize], _is_foreground: bool) {}
    pub fn close_app_windows(_hwnds: &[isize]) {}
    pub fn launch_dock_app(_path: &str, _args: &str) -> Result<(), String> {
        Err("Windows only".into())
    }
    pub fn query_recycle_bin() -> RecycleBinInfo {
        RecycleBinInfo::default()
    }
    pub fn open_recycle_bin() {}
    pub fn empty_recycle_bin(_hwnd: isize) {}
    pub fn is_foreground_fullscreen() -> bool {
        false
    }
    pub fn restore_windows_taskbar() {}

    #[derive(Default)]
    pub struct TaskbarVisibilityGuard {
        hidden: bool,
    }
    impl TaskbarVisibilityGuard {
        pub fn new() -> Self {
            Self { hidden: false }
        }
        pub fn set_hidden(&mut self, hide: bool) {
            self.hidden = hide;
        }
        pub fn is_hidden(&self) -> bool {
            self.hidden
        }
    }
}

pub use native::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_exe_keys_and_friendly_names() {
        assert_eq!(
            normalize_exe_key(r#"\\?\C:/Program Files/Google/Chrome/Application/Chrome.EXE"#),
            r"c:\program files\google\chrome\application\chrome.exe"
        );
        assert_eq!(
            display_name_from_path(r"C:\Windows\explorer.exe"),
            "文件资源管理器"
        );
        assert_eq!(
            display_name_from_path(r"C:\Tools\msedge.exe"),
            "Microsoft Edge"
        );
    }

    #[test]
    fn groups_multiple_windows_per_exe_preserving_foreground_and_order() {
        let grouped = group_running_windows(vec![
            RawWindowSample {
                hwnd: 101,
                exe_path: PathBuf::from(r"C:\Program Files\Code.exe"),
                title: "A".into(),
                is_foreground: false,
                is_minimized: true,
            },
            RawWindowSample {
                hwnd: 102,
                exe_path: PathBuf::from(r"C:\Windows\notepad.exe"),
                title: "Notes".into(),
                is_foreground: false,
                is_minimized: false,
            },
            RawWindowSample {
                hwnd: 103,
                exe_path: PathBuf::from(r"c:/program files/code.exe"),
                title: "B".into(),
                is_foreground: true,
                is_minimized: false,
            },
        ]);
        assert_eq!(grouped.len(), 2);
        assert_eq!(grouped[0].display_name, "VS Code");
        assert_eq!(grouped[0].hwnds, vec![101, 103]);
        assert!(grouped[0].is_foreground);
        assert!(!grouped[0].all_minimized);
        assert_eq!(grouped[1].display_name, "记事本");
    }
}
