//! Suppresses transient notification windows without removing their notification records.

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BannerSuppressionScope {
    pub phone_link: bool,
    pub qq: bool,
    pub wechat: bool,
    pub mail: bool,
}

pub fn is_managed_banner_subkey(name: &str, scope: BannerSuppressionScope) -> bool {
    let name = name.to_ascii_lowercase();
    (scope.phone_link
        && (name.starts_with("microsoft.yourphone_8wekyb3d8bbwe!") || name.contains("phonelink")))
        || (scope.qq
            && (matches!(name.as_str(), "qq" | "qqnt")
                || (name.starts_with("tencent.qq") && !name.starts_with("tencent.qqmusic"))))
        || (scope.wechat
            && (matches!(name.as_str(), "wechat" | "weixin")
                || name.starts_with("tencent.wechat")
                || name.starts_with("tencent.weixin")))
        || (scope.mail
            && [
                "microsoft.outlookforwindows",
                "microsoft.windowscommunicationsapps",
                "thunderbird",
                "foxmail",
            ]
            .iter()
            .any(|part| name.contains(part)))
}

pub fn sync_managed_banner_suppression(enabled: bool, scope: BannerSuppressionScope) {
    #[cfg(windows)]
    banners::sync(if enabled {
        scope
    } else {
        BannerSuppressionScope::default()
    });
    #[cfg(not(windows))]
    let _ = (enabled, scope);
}

pub fn restore_managed_banners() {
    sync_managed_banner_suppression(false, BannerSuppressionScope::default());
}

#[cfg(any(windows, test))]
mod restore {
    use std::collections::BTreeMap;

    #[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(super) struct SavedBannerValues {
        pub show_banner: Option<u32>,
        pub show_in_action_center: Option<u32>,
    }

    pub(super) type Records = BTreeMap<String, SavedBannerValues>;

    // Keep the serde payload in a TOML literal string without adding a TOML dependency.
    pub(super) fn encode(records: &Records) -> serde_json::Result<String> {
        let json = serde_json::to_string(records)?
            .replace('\'', "\\u0027")
            .replace('\u{7f}', "\\u007f");
        Ok(format!("records = '{json}'\n"))
    }

    pub(super) fn decode(text: &str) -> Option<Records> {
        let json = text
            .trim()
            .strip_prefix("records = '")?
            .strip_suffix('\'')?;
        serde_json::from_str(json).ok()
    }
}

#[cfg(windows)]
mod banners {
    use super::{
        is_managed_banner_subkey,
        restore::{decode, encode, Records, SavedBannerValues},
        BannerSuppressionScope,
    };
    use std::{fs, io, path::Path, sync::Mutex};
    use windows::{
        core::{w, PCWSTR, PWSTR},
        Win32::{
            Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR},
            System::Registry::{
                RegCloseKey, RegDeleteValueW, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW,
                RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_ENUMERATE_SUB_KEYS, KEY_QUERY_VALUE,
                KEY_SET_VALUE, REG_DWORD, REG_SAM_FLAGS, REG_VALUE_TYPE,
            },
        },
    };

    static BANNER_LOCK: Mutex<()> = Mutex::new(());
    const SETTINGS: PCWSTR =
        w!(r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings");
    const BANNER: PCWSTR = w!("ShowBanner");
    const CENTER: PCWSTR = w!("ShowInActionCenter");
    const SUPPRESSED: SavedBannerValues = SavedBannerValues {
        show_banner: Some(0),
        show_in_action_center: Some(1),
    };

    struct Key(HKEY);

    impl Drop for Key {
        fn drop(&mut self) {
            let _ = unsafe { RegCloseKey(self.0) };
        }
    }

    impl Key {
        fn open(parent: HKEY, name: PCWSTR, access: REG_SAM_FLAGS) -> Result<Self, WIN32_ERROR> {
            let mut key = HKEY::default();
            match unsafe { RegOpenKeyExW(parent, name, 0, access, &mut key) } {
                ERROR_SUCCESS => Ok(Self(key)),
                error => Err(error),
            }
        }

        fn child(&self, name: &str) -> Result<Self, WIN32_ERROR> {
            let wide: Vec<_> = name.encode_utf16().chain([0]).collect();
            Self::open(
                self.0,
                PCWSTR(wide.as_ptr()),
                KEY_QUERY_VALUE | KEY_SET_VALUE,
            )
        }

        fn names(&self) -> impl Iterator<Item = String> + '_ {
            (0..)
                .map_while(move |index| {
                    let mut buf = [0u16; 256];
                    let mut len = buf.len() as u32;
                    let status = unsafe {
                        RegEnumKeyExW(
                            self.0,
                            index,
                            PWSTR(buf.as_mut_ptr()),
                            &mut len,
                            None,
                            PWSTR::null(),
                            None,
                            None,
                        )
                    };
                    (status == ERROR_SUCCESS).then(|| String::from_utf16(&buf[..len as usize]).ok())
                })
                .flatten()
        }

        // Only a missing value may be restored by deletion. Skip unreadable or non-DWORD values.
        fn read(&self, name: PCWSTR) -> Result<Option<u32>, ()> {
            let mut data = [0u8; 4];
            let mut len = data.len() as u32;
            let mut kind = REG_VALUE_TYPE::default();
            match unsafe {
                RegQueryValueExW(
                    self.0,
                    name,
                    None,
                    Some(&mut kind),
                    Some(data.as_mut_ptr()),
                    Some(&mut len),
                )
            } {
                ERROR_FILE_NOT_FOUND => Ok(None),
                ERROR_SUCCESS if kind == REG_DWORD && len == 4 => {
                    Ok(Some(u32::from_le_bytes(data)))
                }
                _ => Err(()),
            }
        }

        fn values(&self) -> Result<SavedBannerValues, ()> {
            Ok(SavedBannerValues {
                show_banner: self.read(BANNER)?,
                show_in_action_center: self.read(CENTER)?,
            })
        }

        fn write(&self, name: PCWSTR, value: Option<u32>) -> bool {
            unsafe {
                match value {
                    Some(v) => {
                        RegSetValueExW(self.0, name, 0, REG_DWORD, Some(&v.to_le_bytes()))
                            == ERROR_SUCCESS
                    }
                    None => matches!(
                        RegDeleteValueW(self.0, name),
                        ERROR_SUCCESS | ERROR_FILE_NOT_FOUND
                    ),
                }
            }
        }

        fn apply(&self, values: SavedBannerValues) -> bool {
            self.write(CENTER, values.show_in_action_center)
                && self.write(BANNER, values.show_banner)
        }
    }

    fn save(path: &Path, records: &Records) -> io::Result<()> {
        let _lock = xz_core::lock_store_file(path).map_err(io::Error::other)?;
        if records.is_empty() {
            return match fs::remove_file(path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e),
            };
        }
        let encoded = encode(records)?;
        xz_core::atomic_write_bytes(path, encoded.as_bytes()).map_err(io::Error::other)
    }

    pub(super) fn sync(scope: BannerSuppressionScope) {
        let _guard = BANNER_LOCK.lock().unwrap_or_else(|err| err.into_inner());
        let path = xz_core::app_data_dir().join("toast_banner_restore.toml");
        let mut records = match fs::read_to_string(&path) {
            Ok(text) => {
                let Some(records) = decode(&text) else { return };
                records
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => Records::new(),
            Err(_) => return,
        };
        let active = scope != BannerSuppressionScope::default();
        if !active && records.is_empty() {
            return;
        }
        let Ok(root) = Key::open(HKEY_CURRENT_USER, SETTINGS, KEY_ENUMERATE_SUB_KEYS) else {
            return;
        };
        let all = BannerSuppressionScope {
            phone_link: true,
            qq: true,
            wechat: true,
            mail: true,
        };
        if records
            .keys()
            .any(|name| name.contains(['\\', '\0']) || !is_managed_banner_subkey(name, all))
        {
            return;
        }

        let before = records.len();
        records.retain(|name, values| {
            if is_managed_banner_subkey(name, scope) {
                return true;
            }
            match root.child(name) {
                Ok(key) => !key.apply(*values),
                Err(error) => error != ERROR_FILE_NOT_FOUND,
            }
        });
        let mut changed = records.len() != before;
        let mut pending = Vec::new();
        if active {
            // Registry names are case-insensitive. Prefer the original spelling from disk.
            let mut names = std::collections::BTreeMap::new();
            for name in records
                .keys()
                .cloned()
                .chain(root.names())
                .chain(
                    [
                        "TubaWinUi3.PhoneLink",
                        "Microsoft.YourPhone_8wekyb3d8bbwe!App",
                    ]
                    .map(String::from),
                )
                .filter(|name| is_managed_banner_subkey(name, scope))
            {
                names.entry(name.to_ascii_lowercase()).or_insert(name);
            }
            for name in names.into_values() {
                let Ok(key) = root.child(&name) else { continue };
                let Ok(current) = key.values() else { continue };
                records.entry(name).or_insert_with(|| {
                    changed = true;
                    current
                });
                if current != SUPPRESSED {
                    pending.push(key);
                }
            }
        }
        // Commit the whole batch before changing any newly managed key.
        if changed && save(&path, &records).is_err() {
            return;
        }
        for key in pending {
            key.apply(SUPPRESSED);
        }
    }
}

pub fn is_toast_banner_window_candidate(
    class_name: &str,
    title: &str,
    exe_name: &str,
    rect: [i32; 4],
    work_area: [i32; 4],
) -> bool {
    toast_candidate(class_name, title, exe_name, rect, work_area, 96)
}

fn toast_candidate(
    class_name: &str,
    title: &str,
    exe_name: &str,
    rect: [i32; 4],
    work_area: [i32; 4],
    dpi: i64,
) -> bool {
    let title = title.to_ascii_lowercase();
    class_name.eq_ignore_ascii_case("Windows.UI.Core.CoreWindow")
        && (exe_name.eq_ignore_ascii_case("ShellExperienceHost.exe")
            || exe_name.eq_ignore_ascii_case("ShellHost.exe"))
        && ![
            "start",
            "开始",
            "search",
            "搜索",
            "quick settings",
            "快速设置",
            "notification center",
            "通知中心",
            "action center",
            "操作中心",
            "widget",
            "小组件",
        ]
        .iter()
        .any(|panel| title.contains(panel))
        && i64::from(rect[2]) - i64::from(rect[0]) > i64::from(rect[3]) - i64::from(rect[1])
        && near_bottom_right(rect, work_area, [520, 380], dpi, true)
}

#[cfg(any(windows, test))]
fn is_chat_call_window(title: &str, class: &str) -> bool {
    [title, class].iter().any(|text| {
        let text = text.to_ascii_lowercase();
        [
            "通话",
            "邀请你语音",
            "邀请你视频",
            "voice call",
            "video call",
            "voip",
            "audiocall",
            "videocall",
            "voicecall",
        ]
        .iter()
        .any(|term| text.contains(term))
    })
}

fn near_bottom_right(
    rect: [i32; 4],
    work: [i32; 4],
    limits: [i64; 2],
    dpi: i64,
    allow_relative_limit: bool,
) -> bool {
    let [left, top, right, bottom] = rect.map(i64::from);
    let [work_left, work_top, work_right, work_bottom] = work.map(i64::from);
    let (width, height) = (right - left, bottom - top);
    let (work_width, work_height) = (work_right - work_left, work_bottom - work_top);
    if work_width <= 0 || work_height <= 0 {
        return false;
    }
    let scale = |pixels| pixels * dpi / 96;
    let fits_dpi = width <= scale(limits[0]) && height <= scale(limits[1]);
    let fits_relative = allow_relative_limit
        && width * 100 <= work_width * 45
        && height * 100 <= work_height * 45
        && width <= scale(640)
        && height <= scale(450);
    width >= scale(100)
        && height >= scale(32)
        && (fits_dpi || fits_relative)
        && width < work_width
        && height < work_height
        && ((work_right - right).abs() <= scale(60)
            || (allow_relative_limit
                && left < work_right
                && right > work_right
                && right <= work_right + scale(520)))
        && (work_bottom - bottom).abs() <= scale(80)
}

pub fn set_toast_interception(intercept_toasts: bool, suppress_chat_popups: bool) {
    #[cfg(windows)]
    native::configure(intercept_toasts, suppress_chat_popups);
    #[cfg(not(windows))]
    let _ = (intercept_toasts, suppress_chat_popups);
}

pub fn stop_toast_interception() {
    set_toast_interception(false, false);
}

#[cfg(windows)]
pub(crate) fn take_hidden_chat_windows() -> Vec<(windows::Win32::Foundation::HWND, u32)> {
    native::take_hidden_chat_windows()
}

#[cfg(windows)]
mod native {
    use super::{near_bottom_right, toast_candidate};
    use crate::app_launcher::native::{
        is_known_main_class, window_class, window_exe, window_pid, window_title,
    };
    use std::{
        collections::VecDeque,
        ffi::c_void,
        sync::{
            atomic::{AtomicU8, Ordering},
            mpsc, Mutex,
        },
        thread::{self, JoinHandle},
        time::{Duration, Instant},
    };
    use windows::Win32::{
        Foundation::{BOOL, HMODULE, HWND, LPARAM, RECT, WPARAM},
        Graphics::Gdi::{
            GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
        },
        System::Threading::GetCurrentThreadId,
        UI::{
            HiDpi::GetDpiForWindow,
            WindowsAndMessaging::{
                DispatchMessageW, GetAncestor, GetMessageW, GetWindowLongW, GetWindowRect,
                IsWindowVisible, PeekMessageW, PostThreadMessageW, ShowWindowAsync,
                EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_SHOW, EVENT_OBJECT_UNCLOAKED, GA_ROOT,
                GWL_STYLE, MSG, PM_NOREMOVE, SW_HIDE, WINEVENT_OUTOFCONTEXT,
                WINEVENT_SKIPOWNPROCESS, WM_QUIT, WS_POPUP,
            },
        },
    };

    const TOASTS: u8 = 1;
    const CHAT: u8 = 2;
    static FLAGS: AtomicU8 = AtomicU8::new(0);
    static WORKER: Mutex<Option<(u32, JoinHandle<()>)>> = Mutex::new(None);
    static HIDDEN_CHAT: Mutex<VecDeque<(isize, u32, Instant)>> = Mutex::new(VecDeque::new());

    pub(super) fn take_hidden_chat_windows() -> Vec<(HWND, u32)> {
        HIDDEN_CHAT.lock().map_or_else(
            |_| Vec::new(),
            |mut queue| {
                queue
                    .drain(..)
                    .filter(|(_, _, at)| at.elapsed() < Duration::from_secs(2))
                    .map(|(hwnd, pid, _)| (HWND(hwnd as *mut _), pid))
                    .collect()
            },
        )
    }

    type Hook = *mut c_void;
    type HookProc = unsafe extern "system" fn(Hook, u32, HWND, i32, i32, u32, u32);

    // WinEvent is in the Accessibility bindings, which the workspace leaves disabled.
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SetWinEventHook(
            min: u32,
            max: u32,
            module: HMODULE,
            callback: Option<HookProc>,
            process: u32,
            thread: u32,
            flags: u32,
        ) -> Hook;
        fn UnhookWinEvent(hook: Hook) -> BOOL;
    }

    pub(super) fn configure(toasts: bool, chat: bool) {
        let Ok(mut worker) = WORKER.lock() else {
            return;
        };
        let flags = (u8::from(toasts) * TOASTS) | (u8::from(chat) * CHAT);
        FLAGS.store(flags, Ordering::Relaxed);
        if flags == 0 {
            if let Some((id, thread)) = worker.take() {
                let _ = unsafe { PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0)) };
                let _ = thread.join();
            }
            return;
        }
        if worker
            .as_ref()
            .is_some_and(|(_, thread)| !thread.is_finished())
        {
            return;
        }
        let (ready, result) = mpsc::sync_channel(1);
        if let Ok(thread) = thread::Builder::new()
            .name("xz-toast-hook".into())
            .spawn(move || run(ready))
        {
            if let Ok(id) = result.recv() {
                *worker = Some((id, thread));
            } else {
                let _ = thread.join();
            }
        }
    }

    fn run(ready: mpsc::SyncSender<u32>) {
        unsafe {
            let mut message = MSG::default();
            let _ = PeekMessageW(&mut message, HWND::default(), 0, 0, PM_NOREMOVE);
            let hooks = [
                EVENT_OBJECT_SHOW,
                EVENT_OBJECT_LOCATIONCHANGE,
                EVENT_OBJECT_UNCLOAKED,
            ]
            .map(|event| {
                SetWinEventHook(
                    event,
                    event,
                    HMODULE::default(),
                    Some(on_show),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                )
            });
            if hooks.iter().all(|hook| hook.is_null()) {
                return;
            }
            if ready.send(GetCurrentThreadId()).is_ok() {
                while GetMessageW(&mut message, HWND::default(), 0, 0).0 > 0 {
                    DispatchMessageW(&message);
                }
            }
            for hook in hooks.into_iter().filter(|hook| !hook.is_null()) {
                let _ = UnhookWinEvent(hook);
            }
        }
    }

    fn coordinates(rect: RECT) -> [i32; 4] {
        [rect.left, rect.top, rect.right, rect.bottom]
    }

    unsafe extern "system" fn on_show(
        _: Hook,
        _: u32,
        hwnd: HWND,
        object: i32,
        child: i32,
        _: u32,
        _: u32,
    ) {
        if object != 0 || child != 0 || hwnd.0.is_null() {
            return;
        }
        let flags = FLAGS.load(Ordering::Relaxed);
        if flags == 0
            || !unsafe { IsWindowVisible(hwnd) }.as_bool()
            || unsafe { GetAncestor(hwnd, GA_ROOT) } != hwnd
        {
            return;
        }
        // 高频 EVENT_OBJECT_LOCATIONCHANGE 前置尺寸初筛：跳过大窗口，避免无谓 GetClassNameW + String 堆分配
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() {
            return;
        }
        let raw_w = rect.right.saturating_sub(rect.left);
        let raw_h = rect.bottom.saturating_sub(rect.top);
        if raw_w <= 0 || raw_h <= 0 || raw_w > 1600 || raw_h > 1200 {
            return;
        }

        let class = window_class(hwnd);
        let maybe_toast =
            flags & TOASTS != 0 && class.eq_ignore_ascii_case("Windows.UI.Core.CoreWindow");
        let maybe_chat = flags & CHAT != 0
            && !is_known_main_class(&class)
            && unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32 & WS_POPUP.0 != 0;
        if !maybe_toast && !maybe_chat {
            return;
        }

        let mut monitor = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !unsafe {
            GetMonitorInfoW(
                MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
                &mut monitor,
            )
        }
        .as_bool()
        {
            return;
        }
        let rect = coordinates(rect);
        let work = coordinates(monitor.rcWork);
        let dpi = match unsafe { GetDpiForWindow(hwnd) } {
            0 => 96,
            dpi => i64::from(dpi),
        };
        if !near_bottom_right(rect, work, [520, 380], dpi, true) {
            return;
        }
        let Some(exe) = window_exe(hwnd) else { return };
        let title = window_title(hwnd);
        let toast = maybe_toast && toast_candidate(&class, &title, &exe, rect, work, dpi);
        let chat = maybe_chat
            && !super::is_chat_call_window(&title, &class)
            && matches!(
                exe.to_ascii_lowercase().as_str(),
                "qq.exe" | "qqnt.exe" | "ntqq.exe" | "wechat.exe" | "weixin.exe"
            )
            && !["QQ", "QQNT", "微信", "WeChat", "Weixin"]
                .iter()
                .any(|main| title.trim().eq_ignore_ascii_case(main))
            && near_bottom_right(rect, work, [460, 280], dpi, false);
        if toast || chat {
            let _ = unsafe { ShowWindowAsync(hwnd, SW_HIDE) };
        }
        if chat {
            if let Ok(mut queue) = HIDDEN_CHAT.try_lock() {
                if queue.len() >= 24 {
                    queue.pop_front();
                }
                queue.push_back((hwnd.0 as isize, window_pid(hwnd), Instant::now()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_calls_are_exempt_from_popup_suppression() {
        for title in [
            "微信语音通话",
            "视频通话",
            "通话中",
            "Voice Call",
            "VIDEO CALL",
        ] {
            assert!(is_chat_call_window(title, "Qt5"));
        }
        for class in ["WeChatVoIP", "QQAudioCall", "VideoCallWindow"] {
            assert!(is_chat_call_window("", class));
        }
        assert!(!is_chat_call_window("新消息", "Qt515Window"));
    }

    #[test]
    fn sliding_shell_host_banner_excludes_panels() {
        let work = [0, 0, 1920, 1040];
        let sliding = [1820, 890, 2215, 1025];
        let matches = |title, rect| {
            is_toast_banner_window_candidate(
                "Windows.UI.Core.CoreWindow",
                title,
                "ShellHost.exe",
                rect,
                work,
            )
        };
        for title in ["DesktopWindowXamlSource", "", "新通知", "New Notification"] {
            assert!(matches(title, sliding));
        }
        for title in [
            "Start",
            "开始",
            "Notification Center",
            "通知中心",
            "Quick Settings",
            "Action Center",
            "Search",
            "Widgets",
            "小组件",
        ] {
            assert!(!matches(title, sliding));
        }
        assert!(!matches("", [1920, 890, 2315, 1025]));
        assert!(!matches("", [1910, 890, 2441, 1025]));
        assert!(!near_bottom_right(sliding, work, [460, 280], 96, false));
    }

    #[test]
    fn managed_subkeys_respect_independent_scopes() {
        let phone = BannerSuppressionScope {
            phone_link: true,
            ..Default::default()
        };
        let chat = BannerSuppressionScope {
            qq: true,
            wechat: true,
            ..Default::default()
        };
        let mail = BannerSuppressionScope {
            mail: true,
            ..Default::default()
        };
        for name in [
            "Microsoft.YourPhone_8wekyb3d8bbwe!YourPhoneNotifications_com.tencent.mobileqq",
            "TubaWinUi3.PhoneLink",
            "Microsoft.YourPhone_8wekyb3d8bbwe!App",
        ] {
            assert!(is_managed_banner_subkey(name, phone));
            assert!(!is_managed_banner_subkey(name, chat));
        }
        for name in [
            "QQ",
            "qqNT",
            "Tencent.QQ.App",
            "WeChat",
            "WeiXin",
            "Tencent.WeChat.App",
            "Tencent.WeiXin",
        ] {
            assert!(is_managed_banner_subkey(name, chat));
            assert!(!is_managed_banner_subkey(name, phone));
        }
        for name in [
            "Microsoft.OutlookForWindows_8weky",
            "microsoft.windowscommunicationsapps!Mail",
            "Mozilla.Thunderbird",
            "FoxMail",
        ] {
            assert!(is_managed_banner_subkey(name, mail));
        }
        for name in [
            "Microsoft.WindowsCalculator",
            "Microsoft.Edge",
            "Google.Chrome",
            "QQBrowser",
            "Tencent.QQMusic",
        ] {
            for scope in [phone, chat, mail] {
                assert!(!is_managed_banner_subkey(name, scope));
            }
        }
    }

    #[test]
    fn restore_map_preserves_absent_and_explicit_values() {
        use restore::{decode, encode, Records, SavedBannerValues};
        let records = Records::from([
            (
                "QQ".into(),
                SavedBannerValues {
                    show_banner: Some(1),
                    show_in_action_center: Some(0),
                },
            ),
            (
                "PhoneLink.用户's".into(),
                SavedBannerValues {
                    show_banner: None,
                    show_in_action_center: None,
                },
            ),
        ]);
        assert_eq!(decode(&encode(&records).unwrap()), Some(records));
        assert_eq!(decode("records = '{"), None);
    }

    #[test]
    fn matches_shell_banner_at_bottom_right_and_excludes_panels() {
        let work = [0, 0, 1920, 1040];
        let banner = [1510, 890, 1905, 1025];
        let class = "Windows.UI.Core.CoreWindow";
        let exe = "ShellExperienceHost.exe";
        assert!(is_toast_banner_window_candidate(
            class, "", exe, banner, work
        ));
        assert!(!is_toast_banner_window_candidate(
            class,
            "通知中心",
            exe,
            banner,
            work
        ));
        assert!(!is_toast_banner_window_candidate(
            class,
            "",
            exe,
            [1410, 300, 1920, 1040],
            work
        ));
        assert!(!is_toast_banner_window_candidate(
            class,
            "",
            exe,
            [10, 890, 405, 1025],
            work
        ));
    }

    #[test]
    fn qq_scope_excludes_qqmusic_subkey() {
        let scope = BannerSuppressionScope {
            qq: true,
            ..Default::default()
        };
        assert!(is_managed_banner_subkey("Tencent.QQ", scope));
        assert!(is_managed_banner_subkey("QQNT", scope));
        assert!(!is_managed_banner_subkey("Tencent.QQMusic", scope));
    }
}
