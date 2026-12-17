#![cfg(windows)]

use crate::wpn_db::ToastRow;
use std::{
    collections::HashMap,
    path::Path,
    time::{Duration, Instant},
};
use windows::{
    core::PWSTR,
    Win32::{
        Foundation::{CloseHandle, BOOL, HWND, LPARAM, RECT, WPARAM},
        System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
            PROCESS_QUERY_LIMITED_INFORMATION,
        },
        UI::WindowsAndMessaging::{
            EnumChildWindows, EnumWindows, GetWindowLongW, GetWindowRect, GetWindowTextW,
            GetWindowThreadProcessId, IsWindowVisible, SendMessageTimeoutW, GWL_EXSTYLE, GWL_STYLE,
            SMTO_ABORTIFHUNG, SMTO_BLOCK, WM_GETTEXT, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
            WS_VISIBLE,
        },
    },
};

#[derive(Default)]
pub(crate) struct PopupObserver {
    seen: HashMap<(String, String, String), Instant>,
}

impl PopupObserver {
    pub fn poll(&mut self) -> Vec<ToastRow> {
        #[derive(Default)]
        struct Scan {
            apps: HashMap<u32, Option<&'static str>>,
            rows: Vec<ToastRow>,
            include_hidden: bool,
        }

        unsafe extern "system" fn window(hwnd: HWND, context: LPARAM) -> BOOL {
            let scan = unsafe { &mut *(context.0 as *mut Scan) };
            if scan.rows.len() >= 24 {
                return BOOL(0);
            }
            if !unsafe { popup_window(hwnd, scan.include_hidden) } {
                return BOOL(1);
            }
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
            let Some(app) = *scan.apps.entry(pid).or_insert_with(|| process_app(pid)) else {
                return BOOL(1);
            };
            let mut title_buffer = [0; 256];
            let title_len = unsafe { GetWindowTextW(hwnd, &mut title_buffer) }.max(0) as usize;
            let title = read_popup_buffer(&title_buffer, title_len).unwrap_or_default();
            let mut labels = Labels {
                include_hidden: scan.include_hidden,
                ..Default::default()
            };
            let _ = unsafe {
                EnumChildWindows(
                    hwnd,
                    Some(child_text),
                    LPARAM(&mut labels as *mut Labels as isize),
                )
            };
            labels.text.retain(|s| s != &title);
            if labels.text.is_empty() {
                let _ = automation::collect(hwnd, &mut labels);
                labels.text.retain(|s| s != &title);
            }
            if let Some(row) = popup_row(app, title, &labels.text) {
                scan.rows.push(row);
            }
            BOOL(1)
        }

        let mut scan = Scan::default();
        let context = LPARAM(&mut scan as *mut Scan as isize);
        scan.include_hidden = true;
        for (hwnd, pid) in crate::toast_suppressor::take_hidden_chat_windows() {
            if pid != 0 && crate::app_launcher::native::window_pid(hwnd) == pid {
                let _ = unsafe { window(hwnd, context) };
            }
        }
        scan.include_hidden = false;
        let _ = unsafe { EnumWindows(Some(window), context) };
        let now = Instant::now();
        self.seen
            .retain(|_, seen| now.duration_since(*seen) < Duration::from_secs(30));
        let mut out = Vec::new();
        for row in scan.rows {
            let key = (row.app.clone(), row.title.clone(), row.body.clone());
            if self.seen.insert(key, now).is_none() {
                out.push(row);
            }
        }
        out
    }
}

unsafe fn popup_window(hwnd: HWND, include_hidden: bool) -> bool {
    if !include_hidden && !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return false;
    }
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
    let extended = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
    let mut bounds = RECT::default();
    style & WS_POPUP.0 != 0
        && (include_hidden || extended & (WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0) != 0)
        && unsafe { GetWindowRect(hwnd, &mut bounds) }.is_ok()
        && (32..=1050).contains(&(bounds.right - bounds.left))
        && (16..=360).contains(&(bounds.bottom - bounds.top))
}

fn process_app(pid: u32) -> Option<&'static str> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut path = [0u16; 1024];
    let mut len = path.len() as u32;
    let result = unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut len,
        )
    };
    let _ = unsafe { CloseHandle(handle) };
    result.ok()?;
    let full = String::from_utf16_lossy(&path[..len as usize]);
    let exe = Path::new(&full).file_name()?.to_str()?.to_ascii_lowercase();
    match exe.as_str() {
        "qq.exe" | "ntqq.exe" | "qqnt.exe" => Some("QQ"),
        "wechat.exe" | "weixin.exe" => Some("WeChat"),
        _ => None,
    }
}

#[derive(Default)]
struct Labels {
    visited: usize,
    text: Vec<String>,
    include_hidden: bool,
}

unsafe extern "system" fn child_text(hwnd: HWND, context: LPARAM) -> BOOL {
    let labels = unsafe { &mut *(context.0 as *mut Labels) };
    if labels.visited >= 16 || labels.text.len() >= 6 {
        return BOOL(0);
    }
    labels.visited += 1;
    let visible = if labels.include_hidden {
        (unsafe { GetWindowLongW(hwnd, GWL_STYLE) }) as u32 & WS_VISIBLE.0 != 0
    } else {
        unsafe { IsWindowVisible(hwnd) }.as_bool()
    };
    if !visible {
        return BOOL(1);
    }
    let mut length = 0;
    let mut buffer = [0u16; 512];
    let result = unsafe {
        SendMessageTimeoutW(
            hwnd,
            WM_GETTEXT,
            WPARAM(buffer.len() - 1),
            LPARAM(buffer.as_mut_ptr() as isize),
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            20,
            Some(&mut length),
        )
    };
    if result.0 != 0 {
        if let Some(text) = read_popup_buffer(&buffer, length) {
            labels.add(&text);
        }
    }
    BOOL(1)
}

impl Labels {
    fn add(&mut self, text: &str) {
        for line in text.lines() {
            if !self.text.iter().any(|entry| entry == line) {
                self.text.push(line.to_owned());
            }
        }
    }
}

fn read_popup_buffer(buffer: &[u16], length: usize) -> Option<String> {
    let data = &buffer[..length.min(buffer.len().saturating_sub(1))];
    let end = data.iter().position(|&ch| ch == 0).unwrap_or(data.len());
    sanitize_popup_text(&String::from_utf16_lossy(&data[..end]))
}

fn is_internal_ui_noise(text: &str) -> bool {
    let name = text.trim().to_ascii_lowercase();
    matches!(
        name.as_str(),
        "weixin"
            | "wechat"
            | "微信"
            | "qq"
            | "qqnt"
            | "ntqq"
            | "chrome legacy window"
            | "chrome_renderwidgethosthwnd"
            | "intermediate d3d window"
            | "cefbrowserwindow"
            | "d3dproxywindow"
            | "default ime"
            | "msctfime ui"
            | "mainwindow"
            | "qwidget"
            | "renderwidget"
            | "txguifoundation"
    ) || ["qt5", "qt6", "mmuirender", "chrome_widgetwin"]
        .iter()
        .any(|prefix| name.starts_with(prefix))
}

fn sanitize_popup_text(raw: &str) -> Option<String> {
    let mut clean = String::new();
    let mut bad = 0usize;
    let mut total = 0usize;
    for ch in raw.chars() {
        if ch == '\u{feff}' {
            continue;
        }
        total += 1;
        let mut bytes = [b'a'; 5];
        let len = ch.encode_utf8(&mut bytes[1..]).len();
        let is_combining_mark = matches!(
            ch as u32,
            0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F
        );
        let printable = matches!(ch, '\n' | '\u{200c}' | '\u{200d}')
            || is_combining_mark
            || (!ch.is_control()
                && ch != '\u{fffd}'
                && (ch.is_ascii()
                    || ch.is_whitespace()
                    || std::str::from_utf8(&bytes[..=len])
                        .is_ok_and(|s| s.escape_debug().count() == 2)));
        if printable {
            clean.push(ch);
        } else {
            bad += 1;
        }
    }
    if bad * 10 > total * 3 {
        return None;
    }
    let text = clean
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !is_internal_ui_noise(line))
        .collect::<Vec<_>>()
        .join("\n");
    (!text.is_empty()).then_some(text)
}

fn format_call_notice(app: &str, title: &str, lines: &[String]) -> Option<(String, String)> {
    let mut video = false;
    let mut call = false;
    let mut body = Vec::new();
    for line in title.lines().chain(lines.iter().map(String::as_str)) {
        let line = line.trim();
        if line.is_empty() || is_internal_ui_noise(line) {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        let is_video = ["视频通话", "邀请你视频", "video call"]
            .iter()
            .any(|term| lower.contains(term));
        video |= is_video;
        call |= is_video
            || ["语音通话", "邀请你语音", "voice call", "通话中"]
                .iter()
                .any(|term| lower.contains(term));
        if !matches!(
            lower.as_str(),
            "语音通话"
                | "视频通话"
                | "voice call"
                | "video call"
                | "微信语音通话"
                | "微信视频通话"
                | "qq语音通话"
                | "qq视频通话"
                | "接听"
                | "拒绝"
                | "挂断"
                | "取消"
                | "accept"
                | "decline"
        ) && !body.contains(&line)
        {
            body.push(line);
        }
    }
    if !call {
        return None;
    }
    let brand = if app.eq_ignore_ascii_case("qq") {
        "QQ"
    } else {
        "微信"
    };
    let kind = if video { "视频" } else { "语音" };
    let body = if body.is_empty() {
        "收到通话邀请".to_owned()
    } else {
        body.join("\n")
    };
    Some((format!("{brand}{kind}通话"), body))
}

fn popup_row(app: &str, title: String, lines: &[String]) -> Option<ToastRow> {
    if title.is_empty() && lines.is_empty() {
        return None;
    }
    let (title, body) =
        format_call_notice(app, &title, lines).unwrap_or_else(|| (title, lines.join("\n")));
    Some(ToastRow {
        app: app.into(),
        title,
        body,
    })
}

// Minimal UIAutomationClient vtable prefixes, as in browser_cc/uia.rs.
// RawViewWalker bounds the traversal itself, even for large provider trees.
mod automation {
    use super::{sanitize_popup_text, Labels, HWND};
    use std::{ffi::c_void, mem::MaybeUninit, ptr};
    use windows::{
        core::{IUnknown, IUnknown_Vtbl, Interface, BSTR, GUID, HRESULT},
        Win32::System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
            COINIT_MULTITHREADED,
        },
    };

    type Raw = *mut c_void;
    type Out = *mut Raw;
    type Navigate = unsafe extern "system" fn(Raw, Raw, Out) -> HRESULT;
    const CUI_AUTOMATION: GUID = GUID::from_u128(0xff48dba4_60ef_4201_aa87_54103eef594e);

    macro_rules! com_interface {
        ($name:ident, $table:ident, $iid:literal) => {
            #[repr(transparent)]
            #[derive(Clone)]
            struct $name(IUnknown);
            // The owned IUnknown handles AddRef/Release for this interface.
            unsafe impl Interface for $name {
                type Vtable = $table;
                const IID: GUID = GUID::from_u128($iid);
            }
        };
    }

    com_interface!(
        Automation,
        AutomationVtable,
        0x30cbe57d_d9d0_452a_ab13_7ac5ac4825ee
    );
    com_interface!(
        Automation2,
        Automation2Vtable,
        0x34723aff_0c9d_49d0_9896_7ab52df8cd8a
    );
    com_interface!(
        Element,
        ElementVtable,
        0xd22108aa_8ac5_49a5_837b_37bbb3d7591e
    );
    com_interface!(Walker, WalkerVtable, 0x4042c624_389c_4afc_a630_9df854a541fc);

    #[repr(C)]
    struct AutomationVtable {
        base: IUnknown_Vtbl,
        compare_to_root: [usize; 3],
        element_from_handle: unsafe extern "system" fn(Raw, HWND, Out) -> HRESULT,
        point_to_content_walker: [usize; 9],
        raw_view_walker: unsafe extern "system" fn(Raw, Out) -> HRESULT,
    }

    #[repr(C)]
    pub(super) struct Automation2Vtable {
        base: AutomationVtable,
        // IUIAutomation2::put_ConnectionTimeout sits at vtable slot 61; AutomationVtable above
        // occupies 17 slots (3 IUnknown + 3 + 1 + 9 + 1), leaving 44 slots before slot 61.
        rest_of_uia1_and_conn_get: [usize; 44],
        pub(super) set_connection_timeout: unsafe extern "system" fn(Raw, u32) -> HRESULT,
        transaction_timeout_get: usize,
        pub(super) set_transaction_timeout: unsafe extern "system" fn(Raw, u32) -> HRESULT,
    }

    #[repr(C)]
    struct WalkerVtable {
        base: IUnknown_Vtbl,
        parent: usize,
        first_child: Navigate,
        last_child: usize,
        next_sibling: Navigate,
    }

    #[repr(C)]
    struct ElementVtable {
        base: IUnknown_Vtbl,
        focus_to_localized_control_type: [usize; 20],
        current_name: unsafe extern "system" fn(Raw, *mut MaybeUninit<BSTR>) -> HRESULT,
    }

    fn interface_out<T: Interface>(call: impl FnOnce(Out) -> HRESULT) -> Option<T> {
        let mut raw = ptr::null_mut();
        call(&mut raw).ok().ok()?;
        (!raw.is_null()).then(|| unsafe { T::from_raw(raw) })
    }

    fn visit(walker: &Walker, parent: &Element, labels: &mut Labels, remaining: &mut usize) {
        if *remaining == 0 {
            return;
        }
        let mut child: Option<Element> = interface_out(|out| unsafe {
            (walker.vtable().first_child)(walker.as_raw(), parent.as_raw(), out)
        });
        while let Some(element) = child {
            *remaining -= 1;
            let mut name = MaybeUninit::new(BSTR::new());
            if unsafe { (element.vtable().current_name)(element.as_raw(), &mut name) }.is_ok() {
                let name = unsafe { name.assume_init() };
                if let Some(text) = sanitize_popup_text(&name.to_string()) {
                    labels.add(&text);
                }
            }
            visit(walker, &element, labels, remaining);
            if *remaining == 0 {
                break;
            }
            child = interface_out(|out| unsafe {
                (walker.vtable().next_sibling)(walker.as_raw(), element.as_raw(), out)
            });
        }
    }

    struct Apartment(bool);
    impl Drop for Apartment {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    pub(super) fn collect(hwnd: HWND, labels: &mut Labels) -> Option<()> {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let own_com = if hr == windows::Win32::Foundation::RPC_E_CHANGED_MODE {
            false
        } else {
            hr.ok().ok()?;
            true
        };
        let _apartment = Apartment(own_com);
        let api: Automation =
            unsafe { CoCreateInstance(&CUI_AUTOMATION, None, CLSCTX_INPROC_SERVER) }.ok()?;
        if let Ok(api2) = api.cast::<Automation2>() {
            unsafe {
                let _ = (api2.vtable().set_connection_timeout)(api2.as_raw(), 400);
                let _ = (api2.vtable().set_transaction_timeout)(api2.as_raw(), 400);
            }
        }
        let root: Element = interface_out(|out| unsafe {
            (api.vtable().element_from_handle)(api.as_raw(), hwnd, out)
        })?;
        let walker: Walker =
            interface_out(|out| unsafe { (api.vtable().raw_view_walker)(api.as_raw(), out) })?;
        let mut remaining = 24;
        visit(&walker, &root, labels, &mut remaining);
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uia2_timeout_vtable_slots_match_spec() {
        #[cfg(windows)]
        {
            let ptr_size = std::mem::size_of::<usize>();
            let conn_slot =
                std::mem::offset_of!(automation::Automation2Vtable, set_connection_timeout)
                    / ptr_size;
            let tx_slot =
                std::mem::offset_of!(automation::Automation2Vtable, set_transaction_timeout)
                    / ptr_size;
            assert_eq!(conn_slot, 61);
            assert_eq!(tx_slot, 63);
        }
    }

    #[test]
    fn framework_names_are_case_insensitive_but_chat_text_survives() {
        for name in [
            "MMUIRenderSubWindowHW",
            "mmuirenderOther",
            " Weixin ",
            "WeChat",
            "QQ",
            "QQNT",
            "NTQQ",
            "Chrome Legacy Window",
            "Chrome_RenderWidgetHostHWND",
            "Intermediate D3D Window",
            "CefBrowserWindow",
            "D3DProxyWindow",
            "Default IME",
            "MSCTFIME UI",
            "MainWindow",
            "QWidget",
            "RenderWidget",
            "TXGuiFoundation",
            "Qt515Window",
            "Qt6QWindow",
            "Chrome_WidgetWin_1",
        ] {
            assert!(is_internal_ui_noise(name), "{name}");
        }
        for line in ["QQ 新消息", "WeChat voice call", "张三", "你好"] {
            assert!(!is_internal_ui_noise(line));
        }
    }

    #[test]
    fn cleans_mixed_lines_and_drops_noise_only_popups() {
        assert_eq!(sanitize_popup_text("Weixin\nMMUIRenderSubWindowHW"), None);
        assert_eq!(sanitize_popup_text("\u{feff}\0\u{fffd}"), None);
        assert_eq!(
            sanitize_popup_text("\u{feff}Weixin\n张三\x01\n你好\u{fffd}\nQWidget").as_deref(),
            Some("张三\n你好")
        );
        let mut labels = Labels::default();
        for raw in ["Weixin", "MMUIRenderSubWindowHW", "Qt515Window"] {
            if let Some(text) = sanitize_popup_text(raw) {
                labels.add(&text);
            }
        }
        assert!(popup_row("WeChat", String::new(), &labels.text).is_none());
    }

    #[test]
    fn rejects_more_than_thirty_percent_invalid_scalars() {
        for bad in ['\x02', '\u{fffd}', '\u{e000}', '\u{f0000}', '\u{0378}'] {
            assert!(sanitize_popup_text(&format!("你好{bad}")).is_none());
            assert_eq!(
                sanitize_popup_text(&format!("1234567{bad}{bad}{bad}")).as_deref(),
                Some("1234567")
            );
        }
        assert_eq!(sanitize_popup_text("e\u{301}").as_deref(), Some("e\u{301}"));
    }

    #[test]
    fn buffer_stops_at_first_nul_and_reserves_last_slot() {
        let buf: Vec<_> = "张三\0乱码".encode_utf16().collect();
        assert_eq!(read_popup_buffer(&buf, usize::MAX).as_deref(), Some("张三"));
        assert_eq!(read_popup_buffer(&buf, 1).as_deref(), Some("张"));
        assert_eq!(read_popup_buffer(&[65, 66, 67], 3).as_deref(), Some("AB"));
        assert!(read_popup_buffer(&[0, 65, 0], 2).is_none());
        assert!(read_popup_buffer(&[], 3).is_none());
    }

    #[test]
    fn calls_keep_caller_and_skip_buttons() {
        for (app, title, line, expected, body) in [
            ("WeChat", "语音通话", "张三", "微信语音通话", "张三"),
            ("WeChat", "Alice", "VIDEO CALL", "微信视频通话", "Alice"),
            ("QQ", "Voice Call", "Bob", "QQ语音通话", "Bob"),
            ("QQ", "视频通话", "王五", "QQ视频通话", "王五"),
            (
                "Weixin",
                "",
                "李四邀请你视频",
                "微信视频通话",
                "李四邀请你视频",
            ),
            ("QQ", "", "李四邀请你语音", "QQ语音通话", "李四邀请你语音"),
            ("QQ", "", "通话中", "QQ语音通话", "通话中"),
        ] {
            let lines = [line.into(), "接听".into(), "拒绝".into(), "Weixin".into()];
            assert_eq!(
                format_call_notice(app, title, &lines),
                Some((expected.into(), body.into()))
            );
        }
        assert!(format_call_notice("QQ", "张三", &["你好".into()]).is_none());
    }
}
