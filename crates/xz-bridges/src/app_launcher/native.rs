use std::{
    collections::HashMap,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock, RwLock},
    time::{Duration, Instant},
};
use windows::{
    core::{w, PCWSTR, PWSTR},
    Win32::{
        Foundation::{CloseHandle, BOOL, HANDLE, HWND, LPARAM, RECT, WPARAM},
        Graphics::{
            Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED},
            Gdi::{RedrawWindow, RDW_ALLCHILDREN, RDW_ERASE, RDW_FRAME, RDW_INVALIDATE},
        },
        System::{
            Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE},
            Threading::{
                OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
                PROCESS_QUERY_LIMITED_INFORMATION,
            },
        },
        UI::WindowsAndMessaging::{
            AllowSetForegroundWindow, BringWindowToTop, EnumWindows, FindWindowW, GetClassNameW,
            GetForegroundWindow, GetWindow, GetWindowLongW, GetWindowPlacement, GetWindowRect,
            GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, PostMessageW,
            SetForegroundWindow, SetWindowPos, ShowWindowAsync, SwitchToThisWindow, GWL_EXSTYLE,
            GWL_STYLE, GW_OWNER, HWND_NOTOPMOST, HWND_TOP, HWND_TOPMOST, SC_RESTORE,
            SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_RESTORE,
            SW_SHOWMINNOACTIVE, WINDOWPLACEMENT, WM_SYSCOMMAND, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
            WS_MINIMIZEBOX, WS_THICKFRAME,
        },
    },
};

use super::{
    launch_shortcut, local_path, match_app, tray_activate, App, LaunchOutcome, LaunchTarget, APPS,
};
use crate::registry::ReadKey;

const MAIN_CLASSES: &[&str] = &[
    "WeChatMainWndForPC",
    "Qt51514QWindowIcon",
    "TXGuiFoundation",
    "Chrome_WidgetWin_1",
    "WeWorkWindow",
    "StandardFrame_DingTalk",
    "Feishu",
    "Qt5QWindowIcon",
];
const CHAT_FALLBACK_CLASSES: &[&str] = &[
    "WeChatMainWndForPC",
    "Qt51514QWindowIcon",
    "TXGuiFoundation",
];
static ACTIVATION: Mutex<()> = Mutex::new(());

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain([0]).collect()
}

pub(super) fn shell_open(target: &str) -> Result<(), String> {
    crate::shell_launch::open_target_detached(target)
}

fn process_path(pid: u32) -> Option<PathBuf> {
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buffer = [0u16; 1024];
    let mut len = buffer.len() as u32;
    let result = unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut len,
        )
    };
    let _ = unsafe { CloseHandle(process) };
    result.ok()?;
    Some(std::ffi::OsString::from_wide(&buffer[..len as usize]).into())
}

pub(crate) fn window_pid(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

pub(crate) fn window_exe(hwnd: HWND) -> Option<String> {
    Some(
        process_path(window_pid(hwnd))?
            .file_name()?
            .to_string_lossy()
            .into_owned(),
    )
}

pub(crate) fn window_class(hwnd: HWND) -> String {
    let mut buffer = [0; 256];
    let len = unsafe { GetClassNameW(hwnd, &mut buffer) }.max(0) as usize;
    String::from_utf16_lossy(&buffer[..len])
}

pub(crate) fn window_title(hwnd: HWND) -> String {
    let mut buffer = [0; 512];
    let len = unsafe { GetWindowTextW(hwnd, &mut buffer) }.max(0) as usize;
    String::from_utf16_lossy(&buffer[..len])
}

fn named(exe: &str, candidates: &[&str]) -> bool {
    candidates.iter().any(|name| exe.eq_ignore_ascii_case(name))
}

#[repr(C)]
struct ProcessEntry {
    size: u32,
    usage: u32,
    pid: u32,
    default_heap: usize,
    module_id: u32,
    threads: u32,
    parent_pid: u32,
    priority: i32,
    flags: u32,
    exe: [u16; 260],
}

// The workspace bindings omit the ToolHelp feature.
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> HANDLE;
    fn Process32FirstW(snapshot: HANDLE, entry: *mut ProcessEntry) -> BOOL;
    fn Process32NextW(snapshot: HANDLE, entry: *mut ProcessEntry) -> BOOL;
}

fn find_process<T>(
    candidates: &[&str],
    mut matched: impl FnMut(u32) -> Option<T>,
) -> Result<Option<T>, ()> {
    const TH32CS_SNAPPROCESS: u32 = 2;
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot.is_invalid() {
        return Err(());
    }
    let mut entry: ProcessEntry = unsafe { std::mem::zeroed() };
    entry.size = std::mem::size_of::<ProcessEntry>() as u32;
    let mut result = Ok(None);
    if unsafe { Process32FirstW(snapshot, &mut entry) }.as_bool() {
        loop {
            let len = entry
                .exe
                .iter()
                .position(|&unit| unit == 0)
                .unwrap_or(entry.exe.len());
            if named(&String::from_utf16_lossy(&entry.exe[..len]), candidates) {
                if let Some(value) = matched(entry.pid) {
                    result = Ok(Some(value));
                    break;
                }
                // A matching but inaccessible process must not trigger a second launch.
                result = Err(());
            }
            if !unsafe { Process32NextW(snapshot, &mut entry) }.as_bool() {
                if std::io::Error::last_os_error().raw_os_error() != Some(18) {
                    result = Err(());
                }
                break;
            }
        }
    } else {
        result = Err(());
    }
    let _ = unsafe { CloseHandle(snapshot) };
    result
}

pub(crate) fn is_known_main_class(class: &str) -> bool {
    MAIN_CLASSES
        .iter()
        .any(|name| class.eq_ignore_ascii_case(name))
}

// IsWindowEnabled is gated behind Win32_UI_Input_KeyboardAndMouse.
#[link(name = "user32")]
unsafe extern "system" {
    fn IsWindowEnabled(hwnd: HWND) -> BOOL;
}

fn is_auxiliary_or_message_class(class: &str) -> bool {
    let lower = class.to_ascii_lowercase();
    lower.ends_with("messagewindow")
        || lower.ends_with("messagewindowclass")
        || matches!(
            lower.as_str(),
            "electron_notifyiconhostwindow"
                | "chrome_widgetwin_0"
                | "ime"
                | "msctfime ui"
                | "crashpad_sessionendwatcher"
                | "wpetraywindow"
                | "wpeeventwindow"
        )
}

fn prefer_activate_existing_for_shortcut_exe(exe_name: &str) -> bool {
    named(
        exe_name,
        &[
            "Weixin.exe",
            "WeChat.exe",
            "QQ.exe",
            "QQNT.exe",
            "NTQQ.exe",
            "WXWork.exe",
            "DingTalk.exe",
            "Feishu.exe",
            "Lark.exe",
            "Telegram.exe",
            "Discord.exe",
            "cloudmusic.exe",
            "QQMusic.exe",
            "PhoneExperienceHost.exe",
            "YourPhone.exe",
        ],
    )
}

enum FoundWindow {
    Visible(HWND),
    Hidden(HWND),
}

// Derived ordering keeps every visible window ahead of every tray candidate.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum WindowRank {
    Hidden {
        standard_frame: bool,
        area: u64,
        main: bool,
        titled: bool,
    },
    Visible {
        main: bool,
        titled: bool,
    },
}

fn window_rank(
    visible: bool,
    main: bool,
    tool: bool,
    owned: bool,
    titled: bool,
    style: u32,
    bounds: RECT,
) -> Option<WindowRank> {
    let width = bounds.right.saturating_sub(bounds.left);
    let height = bounds.bottom.saturating_sub(bounds.top);
    if tool || owned || width < 120 || height < 72 || (!main && !titled) {
        return None;
    }
    if visible {
        Some(WindowRank::Visible { main, titled })
    } else {
        Some(WindowRank::Hidden {
            standard_frame: style & (WS_THICKFRAME.0 | WS_MINIMIZEBOX.0) != 0,
            area: width as u64 * height as u64,
            main,
            titled,
        })
    }
}

fn candidate_bounds(
    iconic: bool,
    placement: impl FnOnce() -> Option<WINDOWPLACEMENT>,
    current: impl FnOnce() -> Option<RECT>,
) -> Option<RECT> {
    if iconic {
        // GetWindowRect reports the off-screen minimized icon, often just 107 x 19.
        Some(placement()?.rcNormalPosition)
    } else {
        current()
    }
}

fn window_bounds(hwnd: HWND) -> Option<RECT> {
    candidate_bounds(
        unsafe { IsIconic(hwnd) }.as_bool(),
        || {
            let mut placement = WINDOWPLACEMENT {
                length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
                ..Default::default()
            };
            unsafe { GetWindowPlacement(hwnd, &mut placement) }.ok()?;
            Some(placement)
        },
        || {
            let mut rect = RECT::default();
            unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
            Some(rect)
        },
    )
}

fn candidate_rank(hwnd: HWND) -> Option<WindowRank> {
    let class = window_class(hwnd);
    if is_auxiliary_or_message_class(&class) || !unsafe { IsWindowEnabled(hwnd) }.as_bool() {
        return None;
    }
    unsafe {
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            std::ptr::addr_of_mut!(cloaked).cast(),
            std::mem::size_of::<u32>() as u32,
        );
        if cloaked != 0 {
            return None;
        }
        window_rank(
            IsWindowVisible(hwnd).as_bool(),
            is_known_main_class(&class),
            GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0,
            GetWindow(hwnd, GW_OWNER).is_ok(),
            !window_title(hwnd).trim().is_empty(),
            GetWindowLongW(hwnd, GWL_STYLE) as u32,
            window_bounds(hwnd)?,
        )
    }
}

fn find_window_classified(candidates: &[&str]) -> Option<FoundWindow> {
    struct Search<'a> {
        candidates: &'a [&'a str],
        best: Option<(WindowRank, HWND)>,
    }
    unsafe extern "system" fn visit(hwnd: HWND, context: LPARAM) -> BOOL {
        let search = unsafe { &mut *(context.0 as *mut Search<'_>) };
        let Some(rank) = candidate_rank(hwnd) else {
            return true.into();
        };
        if search.best.as_ref().is_some_and(|(best, _)| best >= &rank) {
            return true.into();
        }
        if window_exe(hwnd).is_some_and(|exe| named(&exe, search.candidates)) {
            let optimal = matches!(
                rank,
                WindowRank::Visible {
                    main: true,
                    titled: true
                }
            );
            search.best = Some((rank, hwnd));
            return (!optimal).into();
        }
        true.into()
    }
    let mut search = Search {
        candidates,
        best: None,
    };
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(&mut search as *mut Search<'_> as isize)) };
    search.best.map(|(rank, hwnd)| match rank {
        WindowRank::Visible { .. } => FoundWindow::Visible(hwnd),
        WindowRank::Hidden { .. } => FoundWindow::Hidden(hwnd),
    })
}

fn allow_foreground(hwnd: HWND) {
    let pid = window_pid(hwnd);
    if pid != 0 {
        let _ = unsafe { AllowSetForegroundWindow(pid) };
    }
}

fn post_restore(hwnd: HWND) {
    let _ = unsafe { PostMessageW(hwnd, WM_SYSCOMMAND, WPARAM(SC_RESTORE as usize), LPARAM(0)) };
}

fn activation_succeeded(hwnd: HWND) -> bool {
    unsafe {
        (IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool())
            || GetForegroundWindow() == hwnd
    }
}

fn is_qt_or_electron_tray_class(class: &str) -> bool {
    let lower = class.to_ascii_lowercase();
    lower.starts_with("qt5")
        || lower.starts_with("qt6")
        || lower == "chrome_widgetwin_1"
        || lower == "wechatmainwndforpc"
}

fn raise_visible_to_front(hwnd: HWND) {
    unsafe {
        if GetForegroundWindow() == hwnd {
            return;
        }
        // When invoked from WS_EX_NOACTIVATE surfaces (Dynamic Island / notification widget),
        // Windows foreground lock can keep a restored window behind the active browser.
        // A transient topmost toggle raises Z-order without cross-process AttachThreadInput.
        let was_topmost = (GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0) != 0;
        if !was_topmost {
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
            let _ = SetWindowPos(
                hwnd,
                HWND_NOTOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
        }
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
    }
}

pub(crate) fn activate_visible_window(hwnd: HWND) -> bool {
    allow_foreground(hwnd);
    unsafe {
        let iconic = IsIconic(hwnd).as_bool();
        SwitchToThisWindow(hwnd, true);
        if iconic {
            for _ in 0..10 {
                std::thread::sleep(Duration::from_millis(10));
                if !IsIconic(hwnd).as_bool() {
                    raise_visible_to_front(hwnd);
                    let _ = RedrawWindow(
                        hwnd,
                        None,
                        None,
                        RDW_INVALIDATE | RDW_FRAME | RDW_ALLCHILDREN,
                    );
                    return activation_succeeded(hwnd);
                }
            }
            post_restore(hwnd);
            let _ = ShowWindowAsync(hwnd, SW_RESTORE);
            for _ in 0..6 {
                std::thread::sleep(Duration::from_millis(10));
                if !IsIconic(hwnd).as_bool() {
                    break;
                }
            }
            raise_visible_to_front(hwnd);
            let _ = RedrawWindow(
                hwnd,
                None,
                None,
                RDW_INVALIDATE | RDW_FRAME | RDW_ALLCHILDREN,
            );
        } else {
            // Restoring a non-iconic window would discard its maximized state.
            raise_visible_to_front(hwnd);
        }
    }
    activation_succeeded(hwnd)
}

fn activate_via_tray_and_verify(candidates: &[&str]) -> bool {
    if !tray_activate::try_invoke_system_tray_icon(candidates) {
        return false;
    }
    // Wait up to 500ms for the app itself (e.g. Qt 5.15 WeChat 4.x / Electron QQNT) to map
    // and show its real main window in response to explorer.exe's tray callback.
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(25));
        if let Some(FoundWindow::Visible(vis_hwnd)) = find_window_classified(candidates) {
            if unsafe { IsWindowVisible(vis_hwnd).as_bool() && !IsIconic(vis_hwnd).as_bool() } {
                allow_foreground(vis_hwnd);
                raise_visible_to_front(vis_hwnd);
                return true;
            }
        }
    }
    false
}

fn activate_hidden_window(hwnd: HWND, candidates: &[&str]) -> bool {
    // 1. Primary path: invoke the app's official system tray icon via UI Automation so
    // explorer.exe sends the genuine tray activation callback. This wakes Qt 5.15 (WeChat 4.x)
    // and Electron (QQNT) cleanly inside their own UI thread with zero freeze & zero relaunch.
    if activate_via_tray_and_verify(candidates) {
        return true;
    }
    // 2. Safety guard: for Qt/Electron tray-hidden windows whose tray icon could not be located,
    // NEVER force-map an unmapped zombie HWND with SW_SHOWMINNOACTIVE / SWP_SHOWWINDOW (which
    // freezes WeChat 4.x) and NEVER relaunch the .exe (which spawns a duplicate login window).
    let class = window_class(hwnd);
    if is_qt_or_electron_tray_class(&class) {
        return false;
    }
    // 3. Fallback for standard Win32 hidden windows without a system tray icon.
    allow_foreground(hwnd);
    unsafe {
        let _ = ShowWindowAsync(hwnd, SW_SHOWMINNOACTIVE);
        for _ in 0..5 {
            std::thread::sleep(Duration::from_millis(10));
            if IsWindowVisible(hwnd).as_bool() {
                break;
            }
        }
        SwitchToThisWindow(hwnd, true);
        post_restore(hwnd);
        for _ in 0..6 {
            std::thread::sleep(Duration::from_millis(10));
            if IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() {
                break;
            }
        }
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            let _ = ShowWindowAsync(hwnd, SW_RESTORE);
            for _ in 0..4 {
                std::thread::sleep(Duration::from_millis(10));
                if IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() {
                    break;
                }
            }
        }
        let _ = SetWindowPos(
            hwnd,
            HWND_TOP,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
        );
        raise_visible_to_front(hwnd);
        let _ = RedrawWindow(
            hwnd,
            None,
            None,
            RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN,
        );
    }
    activation_succeeded(hwnd)
}

enum Activation {
    Activated,
    AlreadyRunning,
    NotRunning,
    Unknown,
}

fn activate_by_exe_names(candidates: &[&str]) -> Activation {
    // NEVER re-launch a running app's executable (WeChat 4.x Weixin.exe and QQNT can spawn a
    // second unauthenticated login window on relaunch). Always wake the existing process window.
    match find_window_classified(candidates) {
        Some(FoundWindow::Visible(hwnd)) => {
            return if activate_visible_window(hwnd) {
                Activation::Activated
            } else {
                Activation::AlreadyRunning
            };
        }
        Some(FoundWindow::Hidden(hwnd)) => {
            return if activate_hidden_window(hwnd, candidates) {
                Activation::Activated
            } else {
                Activation::AlreadyRunning
            };
        }
        None => {}
    }
    match find_process(candidates, |_| Some(())) {
        Ok(None) => return Activation::NotRunning,
        Err(()) => return Activation::Unknown,
        Ok(Some(())) => {}
    }
    // Process is running with no top-level window found (pure tray-resident state): try its
    // official system tray button first before any class fallback.
    if activate_via_tray_and_verify(candidates) {
        return Activation::Activated;
    }
    for class in CHAT_FALLBACK_CLASSES {
        let class = wide(class);
        if let Ok(hwnd) = unsafe { FindWindowW(PCWSTR(class.as_ptr()), PCWSTR::null()) } {
            if window_exe(hwnd).is_some_and(|exe| named(&exe, candidates)) {
                match candidate_rank(hwnd) {
                    Some(WindowRank::Visible { .. }) if activate_visible_window(hwnd) => {
                        return Activation::Activated;
                    }
                    Some(WindowRank::Hidden { .. }) if activate_hidden_window(hwnd, candidates) => {
                        return Activation::Activated;
                    }
                    _ => {}
                }
            }
        }
    }
    Activation::AlreadyRunning
}

/// When a shortcut / Dock entry points directly to a running desktop chat/music app executable,
/// wake its existing logged-in window instead of spawning a duplicate login instance.
pub(crate) fn try_activate_running_shortcut_exe(target: &str) -> bool {
    let path = Path::new(target.trim());
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    if !prefer_activate_existing_for_shortcut_exe(name) {
        return false;
    }
    let single = [name];
    let names = APPS
        .iter()
        .find(|app| named(name, app.exes))
        .map_or(&single[..], |app| app.exes);
    let Ok(_serial) = ACTIVATION.lock() else {
        return false;
    };
    matches!(
        activate_by_exe_names(names),
        Activation::Activated | Activation::AlreadyRunning
    )
}

fn local_exe(path: &Path, names: &[&str]) -> bool {
    path.is_absolute()
        && local_path(&path.to_string_lossy())
        && path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        && (names.is_empty()
            || path
                .file_name()
                .is_some_and(|exe| named(&exe.to_string_lossy(), names)))
        && path.is_file()
}

fn from_hint(raw: &str, names: &[&str]) -> Option<PathBuf> {
    let raw = raw.trim();
    let path = if let Some(quoted) = raw.strip_prefix('"') {
        quoted.split_once('"')?.0
    } else {
        raw.rsplit_once(',')
            .filter(|(_, index)| index.trim().parse::<i32>().is_ok())
            .map_or(raw, |(path, _)| path.trim())
    };
    let path = Path::new(path);
    if local_exe(path, names) {
        return Some(path.to_path_buf());
    }
    if !path.is_absolute() || !local_path(&path.to_string_lossy()) || !path.is_dir() {
        return None;
    }
    [path.to_path_buf(), path.join("Bin")]
        .into_iter()
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .find(|candidate| local_exe(candidate, names))
}

fn registry_exe(app: &App) -> Option<PathBuf> {
    let vendor_keys: &[_] = match app.target {
        LaunchTarget::WeChat => &[
            (
                HKEY_CURRENT_USER,
                w!(r"Software\Tencent\Weixin"),
                w!("InstallPath"),
            ),
            (
                HKEY_CURRENT_USER,
                w!(r"Software\Tencent\WeChat"),
                w!("InstallPath"),
            ),
        ],
        LaunchTarget::Qq => &[(
            HKEY_LOCAL_MACHINE,
            w!(r"SOFTWARE\WOW6432Node\Tencent\bugReport\QQ"),
            w!("InstallDir"),
        )],
        _ => &[],
    };
    for &(root, path, property) in vendor_keys {
        if let Some(exe) = ReadKey::open(root, path)
            .and_then(|key| key.string(property))
            .and_then(|value| from_hint(&value, app.exes))
        {
            return Some(exe);
        }
    }
    let uninstall_keys = [
        w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
        w!(r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"),
    ];
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        for path in [
            w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths"),
            w!(r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\App Paths"),
        ] {
            if let Some(key) = ReadKey::open(root, path) {
                for exe in app.exes {
                    if let Some(found) = key
                        .child(exe)
                        .and_then(|child| child.string(PCWSTR::null()))
                        .and_then(|value| from_hint(&value, app.exes))
                    {
                        return Some(found);
                    }
                }
            }
        }
        for path in uninstall_keys {
            let Some(key) = ReadKey::open(root, path) else {
                continue;
            };
            for name in key.children() {
                let Some(child) = key.child(&name) else {
                    continue;
                };
                if match_app(&name).is_some_and(|value| value.target == app.target)
                    || child
                        .string(w!("DisplayName"))
                        .as_deref()
                        .and_then(match_app)
                        .is_some_and(|value| value.target == app.target)
                {
                    for property in [w!("DisplayIcon"), w!("InstallLocation")] {
                        if let Some(found) = child
                            .string(property)
                            .and_then(|value| from_hint(&value, app.exes))
                        {
                            return Some(found);
                        }
                    }
                }
            }
        }
    }
    None
}

fn installed_exe(app: &App) -> Option<PathBuf> {
    registry_exe(app).or_else(|| {
        for root in [
            "LOCALAPPDATA",
            "APPDATA",
            "ProgramFiles",
            "ProgramFiles(x86)",
            "ProgramW6432",
        ] {
            let Some(root) = std::env::var_os(root).map(PathBuf::from) else {
                continue;
            };
            for location in app.locations {
                let dir = root.join(location);
                if let Some(found) = from_hint(&dir.to_string_lossy(), app.exes) {
                    return Some(found);
                }
                if matches!(app.target, LaunchTarget::Discord | LaunchTarget::Feishu) {
                    let newest = std::fs::read_dir(dir)
                        .ok()
                        .into_iter()
                        .flatten()
                        .flatten()
                        .filter(|entry| entry.file_name().to_string_lossy().starts_with("app-"))
                        .filter_map(|entry| {
                            let modified = entry.metadata().ok()?.modified().ok()?;
                            let executable = from_hint(&entry.path().to_string_lossy(), app.exes)?;
                            Some((modified, executable))
                        })
                        .max_by_key(|(modified, _)| *modified);
                    if let Some((_, exe)) = newest {
                        return Some(exe);
                    }
                }
            }
        }
        None
    })
}

const ICON_RESOLVE_TTL: Duration = Duration::from_secs(60);
type IconCacheMap = HashMap<(String, String), (Option<PathBuf>, Instant)>;

pub(super) fn resolve_icon(app_name: &str, raw_source: &str) -> Option<PathBuf> {
    static CACHE: OnceLock<RwLock<IconCacheMap>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| RwLock::new(HashMap::new()));
    let key = (
        app_name.trim().to_ascii_lowercase(),
        raw_source.trim().to_ascii_lowercase(),
    );
    let now = Instant::now();
    if let Ok(guard) = cache.read() {
        if let Some((cached, ts)) = guard.get(&key) {
            if now.saturating_duration_since(*ts) < ICON_RESOLVE_TTL {
                return cached.clone();
            }
        }
    }

    let app = match_app(app_name).or_else(|| match_app(raw_source));
    let names = app.map_or(&[][..], |app| app.exes);
    let resolved = from_hint(raw_source, names).or_else(|| {
        let app = app.filter(|app| !app.exes.is_empty())?;
        find_process(app.exes, process_path)
            .ok()
            .flatten()
            .or_else(|| installed_exe(app))
    });

    if let Ok(mut guard) = cache.write() {
        if guard.len() >= 256 {
            guard.retain(|_, (_, ts)| now.saturating_duration_since(*ts) < ICON_RESOLVE_TTL);
        }
        guard.insert(key, (resolved.clone(), now));
    }
    resolved
}

fn open_app(
    names: &[&str],
    label: &str,
    path: impl FnOnce() -> Option<PathBuf>,
    fallback: Option<&str>,
) -> LaunchOutcome {
    let Ok(_serial) = ACTIVATION.lock() else {
        return LaunchOutcome::Failed(format!("{label}：无法启动应用。"));
    };
    match activate_by_exe_names(names) {
        Activation::Activated => return LaunchOutcome::Activated(label.into()),
        Activation::AlreadyRunning => {
            return LaunchOutcome::Failed(format!("{label} 已在运行，但找不到可激活的主窗口。"))
        }
        Activation::Unknown => {
            return LaunchOutcome::Failed(format!("无法检查 {label} 是否已在运行。"))
        }
        Activation::NotRunning => {}
    }
    let exe = path();
    if exe.is_none() && fallback.is_none() {
        return LaunchOutcome::UnsupportedOnWindows(format!("未找到 {label} 的 Windows 客户端。"));
    }
    // Discovery can take time. Recheck before opening, including tray-only processes.
    match activate_by_exe_names(names) {
        Activation::Activated => return LaunchOutcome::Activated(label.into()),
        Activation::AlreadyRunning | Activation::Unknown => {
            return LaunchOutcome::Failed(format!("无法确认 {label} 可以安全启动。"));
        }
        Activation::NotRunning => {}
    }
    if let Some(exe) = exe {
        if launch_shortcut(&exe.to_string_lossy()).is_ok() {
            return LaunchOutcome::Launched(label.into());
        }
    }
    if fallback.is_some_and(|target| launch_shortcut(target).is_ok()) {
        return LaunchOutcome::Launched(label.into());
    }
    LaunchOutcome::Failed(format!("无法打开 {label}。"))
}

pub(super) fn execute_target(target: LaunchTarget) -> LaunchOutcome {
    let url = match target {
        LaunchTarget::Bilibili => "https://www.bilibili.com/".into(),
        LaunchTarget::YouTube => "https://www.youtube.com/".into(),
        LaunchTarget::Url(url) => url,
        LaunchTarget::Unsupported(name) => return LaunchOutcome::UnsupportedOnWindows(name),
        LaunchTarget::CustomExe(path) => {
            let exe = PathBuf::from(&path);
            let Some(name) = exe.file_name().and_then(|name| name.to_str()) else {
                return LaunchOutcome::Failed("无效的自定义应用路径。".into());
            };
            let single = [name];
            let names = APPS
                .iter()
                .find(|app| named(name, app.exes))
                .map_or(&single[..], |app| app.exes);
            return open_app(
                names,
                name,
                || local_exe(&exe, &[]).then(|| exe.clone()),
                None,
            );
        }
        other => {
            let app = APPS
                .iter()
                .find(|app| app.target == other)
                .expect("built-in application metadata");
            let fallback = match other {
                LaunchTarget::Mail => Some("mailto:"),
                LaunchTarget::PhoneLink => Some("ms-phone:"),
                _ => None,
            };
            return open_app(app.exes, app.names[0], || installed_exe(app), fallback);
        }
    };
    match launch_shortcut(&url) {
        Ok(()) => LaunchOutcome::OpenedUrl(url),
        Err(error) => LaunchOutcome::Failed(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_tray_and_message_helper_window_classes() {
        for class in [
            "WxTrayIconMessageWindowClass",
            "Qt51514WxTrayIconMessageWindowClass",
            "DisplayICC_SystemMessageWindow",
            "Chrome_SystemMessageWindow",
            "Base_PowerMessageWindow",
            "Electron_NotifyIconHostWindow",
            "Chrome_WidgetWin_0",
            "IME",
            "MSCTFIME UI",
            "crashpad_SessionEndWatcher",
            "WPETrayWindow",
            "WPEEventWindow",
            "CustomMESSAGEwindow",
            "CustomMessageWindowCLASS",
        ] {
            assert!(is_auxiliary_or_message_class(class), "{class}");
        }
        for class in MAIN_CLASSES {
            assert!(!is_auxiliary_or_message_class(class), "{class}");
        }
    }

    fn rect(width: i32, height: i32) -> RECT {
        RECT {
            right: width,
            bottom: height,
            ..Default::default()
        }
    }

    #[test]
    fn minimized_non_main_class_window_with_normal_bounds_is_not_rejected_as_tiny() {
        let bounds = candidate_bounds(
            true,
            || {
                Some(WINDOWPLACEMENT {
                    rcNormalPosition: rect(1024, 768),
                    ..Default::default()
                })
            },
            || {
                Some(RECT {
                    left: -22187,
                    top: -21333,
                    right: -22080,
                    bottom: -21314,
                })
            },
        )
        .unwrap();
        assert!(matches!(
            window_rank(true, false, false, false, true, 0, bounds),
            Some(WindowRank::Visible { .. })
        ));
    }

    #[test]
    fn shortcut_activation_whitelist_covers_chat_and_music_apps_without_browsers() {
        for exe in [
            "WEIXIN.EXE",
            "wechat.exe",
            "QQ.exe",
            "QQNT.exe",
            "NTQQ.exe",
            "WXWork.exe",
            "DingTalk.exe",
            "Feishu.exe",
            "Lark.exe",
            "Telegram.exe",
            "Discord.exe",
            "cloudmusic.exe",
            "QQMusic.exe",
            "PhoneExperienceHost.exe",
            "YourPhone.exe",
        ] {
            assert!(prefer_activate_existing_for_shortcut_exe(exe), "{exe}");
        }
        for exe in ["chrome.exe", "msedge.exe", "firefox.exe", "Custom.exe"] {
            assert!(!prefer_activate_existing_for_shortcut_exe(exe), "{exe}");
        }
    }

    #[test]
    fn hidden_candidate_prefers_resizable_larger_main_window_over_tiny_helper() {
        let hidden = |style, bounds| window_rank(false, true, false, false, true, style, bounds);
        let main = hidden(WS_THICKFRAME.0, rect(800, 600));
        let smaller = hidden(WS_MINIMIZEBOX.0, rect(720, 640));
        let borderless = hidden(0, rect(1200, 900));
        assert!(main > smaller && smaller > borderless && borderless.is_some());
        for bounds in [rect(48, 39), rect(32, 39), rect(119, 600), rect(800, 71)] {
            assert!(hidden(WS_THICKFRAME.0, bounds).is_none());
        }
        let bounds = rect(800, 600);
        assert!(window_rank(false, true, true, false, true, 0, bounds).is_none());
        assert!(window_rank(false, true, false, true, true, 0, bounds).is_none());
        assert!(window_rank(true, false, false, false, true, 0, bounds) > main);
    }

    #[test]
    fn qt_and_electron_tray_class_guard_prevents_zombie_shell_force_show() {
        for cls in [
            "Qt51514QWindowIcon",
            "Qt5QWindowIcon",
            "Qt650QWindowIcon",
            "Chrome_WidgetWin_1",
            "WeChatMainWndForPC",
        ] {
            assert!(is_qt_or_electron_tray_class(cls), "{cls}");
        }
        for cls in ["TXGuiFoundation", "Notepad", "CabinetWClass"] {
            assert!(!is_qt_or_electron_tray_class(cls), "{cls}");
        }
    }
}
