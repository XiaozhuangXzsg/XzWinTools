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
        }

        unsafe extern "system" fn window(hwnd: HWND, context: LPARAM) -> BOOL {
            let scan = unsafe { &mut *(context.0 as *mut Scan) };
            if scan.rows.len() >= 24 {
                return BOOL(0);
            }
            if !unsafe { popup_window(hwnd) } {
                return BOOL(1);
            }
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
            let Some(app) = *scan.apps.entry(pid).or_insert_with(|| process_app(pid)) else {
                return BOOL(1);
            };
            let mut title_buffer = [0; 256];
            let title_len = unsafe { GetWindowTextW(hwnd, &mut title_buffer) }.max(0) as usize;
            let title = String::from_utf16_lossy(&title_buffer[..title_len]);
            let title = title.trim();
            let mut labels = Labels::default();
            let _ = unsafe {
                EnumChildWindows(
                    hwnd,
                    Some(child_text),
                    LPARAM(&mut labels as *mut Labels as isize),
                )
            };
            labels.text.retain(|s| s != title);
            let body = labels.text.join("\n");
            if !body.is_empty()
                || (!title.is_empty() && !matches!(title, "QQ" | "微信" | "WeChat" | "Weixin"))
            {
                scan.rows.push(ToastRow {
                    app: app.into(),
                    title: title.into(),
                    body,
                });
            }
            BOOL(1)
        }

        let mut scan = Scan::default();
        let _ = unsafe { EnumWindows(Some(window), LPARAM(&mut scan as *mut Scan as isize)) };
        let now = Instant::now();
        self.seen
            .retain(|_, seen| now.duration_since(*seen) < Duration::from_secs(30));
        scan.rows.retain(|row| {
            let key = (row.app.clone(), row.title.clone(), row.body.clone());
            self.seen.insert(key, now).is_none()
        });
        scan.rows
    }
}

unsafe fn popup_window(hwnd: HWND) -> bool {
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return false;
    }
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
    let extended = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
    let mut bounds = RECT::default();
    style & WS_POPUP.0 != 0
        && extended & (WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0) != 0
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
        "qq.exe" | "ntqq.exe" => Some("QQ"),
        "wechat.exe" | "weixin.exe" => Some("WeChat"),
        _ => None,
    }
}

#[derive(Default)]
struct Labels {
    visited: usize,
    text: Vec<String>,
}

unsafe extern "system" fn child_text(hwnd: HWND, context: LPARAM) -> BOOL {
    let labels = unsafe { &mut *(context.0 as *mut Labels) };
    if labels.visited >= 16 || labels.text.len() >= 6 {
        return BOOL(0);
    }
    labels.visited += 1;
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return BOOL(1);
    }
    let mut length = 0;
    let mut buffer = [0u16; 512];
    let result = unsafe {
        SendMessageTimeoutW(
            hwnd,
            WM_GETTEXT,
            WPARAM(buffer.len()),
            LPARAM(buffer.as_mut_ptr() as isize),
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            20,
            Some(&mut length),
        )
    };
    if result.0 != 0 && (1..buffer.len()).contains(&length) {
        let text = String::from_utf16_lossy(&buffer[..length]);
        let trimmed = text.trim();
        if !trimmed.is_empty() && labels.text.iter().all(|entry| entry != trimmed) {
            labels.text.push(trimmed.into());
        }
    }
    BOOL(1)
}
