//! Native Windows Shell system tray activation via UI Automation (`IUIAutomationInvokePattern`).
//!
//! Desktop apps built on Qt 5.15 (WeChat 4.x / `Weixin.exe`) or Electron (QQNT) suspend their
//! internal widget visibility and rendering pipelines when hidden to the notification area
//! (`WS_VISIBLE == 0`). Forcing `ShowWindow` from another process maps an unresponsive shell
//! window while leaving Qt's internal `WA_Mapped` flag false. Invoking the app's official tray
//! button lets `explorer.exe` deliver the genuine tray click callback and foreground unlock,
//! waking the logged-in window cleanly without spawning a second process.

use std::time::{Duration, Instant};

use windows::{
    core::{w, Interface, PCWSTR, VARIANT},
    Win32::{
        Foundation::{HWND, RPC_E_CHANGED_MODE},
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
            COINIT_MULTITHREADED,
        },
        UI::{
            Accessibility::{
                CUIAutomation, IUIAutomation, IUIAutomation2, IUIAutomationCondition,
                IUIAutomationElement, IUIAutomationInvokePattern, TreeScope_Descendants,
                UIA_ButtonControlTypeId, UIA_ControlTypePropertyId, UIA_InvokePatternId,
            },
            WindowsAndMessaging::{FindWindowW, IsWindowVisible},
        },
    },
};

use super::{match_app, matches_name};

const UIA_TRANSACTION_TIMEOUT_MS: u32 = 1500;
const OVERFLOW_WAIT_TIMEOUT: Duration = Duration::from_millis(260);
const OVERFLOW_POLL_STEP: Duration = Duration::from_millis(20);

struct ComGuard(bool);

impl ComGuard {
    fn enter() -> Option<Self> {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr == RPC_E_CHANGED_MODE {
            return Some(Self(false));
        }
        hr.ok().ok()?;
        Some(Self(true))
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

pub(super) fn tray_name_matches_candidates(tray_name: &str, candidates: &[&str]) -> bool {
    let trimmed = tray_name.trim();
    if trimmed.is_empty() || candidates.is_empty() {
        return false;
    }
    let first_line = trimmed.lines().next().unwrap_or(trimmed).trim();
    // Prefer built-in app metadata so specificity ordering (e.g. WeCom before WeChat,
    // QQMusic before QQ) prevents cross-app collisions on multi-line tray tooltips.
    if let Some(app) = match_app(first_line).or_else(|| match_app(trimmed)) {
        return app
            .exes
            .iter()
            .any(|exe| candidates.iter().any(|c| exe.eq_ignore_ascii_case(c)));
    }
    let lower_first = first_line.to_ascii_lowercase();
    candidates.iter().any(|exe| {
        let stem = exe
            .strip_suffix(".exe")
            .or_else(|| exe.strip_suffix(".EXE"))
            .unwrap_or(exe)
            .trim();
        stem.len() >= 2 && matches_name(&lower_first, stem)
    })
}

pub(super) fn is_tray_item_button(
    automation_id: &str,
    class_name: &str,
    in_overflow: bool,
) -> bool {
    if automation_id.eq_ignore_ascii_case("NotifyItemIcon") {
        return true;
    }
    // Never invoke taskbar app-list buttons, Start, Search, Clock, Network, or Chevron controls.
    if automation_id.starts_with("Appid:")
        || automation_id.eq_ignore_ascii_case("SystemTrayIcon")
        || class_name.starts_with("Taskbar.")
        || class_name.eq_ignore_ascii_case("SystemTray.OmniButtonCenter")
        || class_name.eq_ignore_ascii_case("SystemTray.OmniButton")
        || class_name.eq_ignore_ascii_case("SystemTray.AccentButton")
        || class_name.eq_ignore_ascii_case("SystemTray.ShowDesktopButton")
    {
        return false;
    }
    // Win10 classic tray buttons live inside ToolbarWindow32 / NotifyIconOverflowWindow and have
    // empty class names & empty automation IDs; allow them when inside the overflow window or when
    // Win11's SystemTray.NormalButton carries an app tooltip.
    in_overflow || class_name.eq_ignore_ascii_case("SystemTray.NormalButton")
}

pub(super) fn is_overflow_chevron_button(
    automation_id: &str,
    class_name: &str,
    name: &str,
) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    let looks_like_chevron_name = lower.contains("show hidden icons")
        || lower.contains("notification chevron")
        || trimmed.contains("显示隐藏的图标")
        || trimmed.contains("隐藏的图标")
        || trimmed.contains("通知区域");
    if !looks_like_chevron_name {
        return false;
    }
    automation_id.eq_ignore_ascii_case("SystemTrayIcon")
        || automation_id == "1502"
        || class_name.eq_ignore_ascii_case("SystemTray.NormalButton")
        || class_name.is_empty()
}

fn invoke_element(element: &IUIAutomationElement) -> bool {
    unsafe {
        let Ok(pattern) =
            element.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
        else {
            return false;
        };
        pattern.Invoke().is_ok()
    }
}

fn find_buttons(
    automation: &IUIAutomation,
    condition: &IUIAutomationCondition,
    hwnd: HWND,
) -> Option<Vec<IUIAutomationElement>> {
    let root = unsafe { automation.ElementFromHandle(hwnd) }.ok()?;
    let array = unsafe { root.FindAll(TreeScope_Descendants, condition) }.ok()?;
    let len = unsafe { array.Length() }.ok()?.clamp(0, 256);
    let mut out = Vec::with_capacity(len as usize);
    for i in 0..len {
        if let Ok(el) = unsafe { array.GetElement(i) } {
            out.push(el);
        }
    }
    Some(out)
}

fn invoke_matching_tray_button(
    automation: &IUIAutomation,
    condition: &IUIAutomationCondition,
    hwnd: HWND,
    candidates: &[&str],
    in_overflow: bool,
) -> bool {
    let Some(buttons) = find_buttons(automation, condition, hwnd) else {
        return false;
    };
    for btn in buttons {
        let aid = unsafe { btn.CurrentAutomationId() }
            .map(|s| s.to_string())
            .unwrap_or_default();
        let cls = unsafe { btn.CurrentClassName() }
            .map(|s| s.to_string())
            .unwrap_or_default();
        if !is_tray_item_button(&aid, &cls, in_overflow) {
            continue;
        }
        let name = unsafe { btn.CurrentName() }
            .map(|s| s.to_string())
            .unwrap_or_default();
        if tray_name_matches_candidates(&name, candidates) && invoke_element(&btn) {
            return true;
        }
    }
    false
}

fn find_overflow_window() -> Option<HWND> {
    for cls in [
        w!("TopLevelWindowForOverflowXamlIsland"),
        w!("NotifyIconOverflowWindow"),
    ] {
        if let Ok(hwnd) = unsafe { FindWindowW(cls, PCWSTR::null()) } {
            if hwnd != HWND::default() && unsafe { IsWindowVisible(hwnd) }.as_bool() {
                return Some(hwnd);
            }
        }
    }
    None
}

fn find_chevron_button(
    automation: &IUIAutomation,
    condition: &IUIAutomationCondition,
    tray_hwnd: HWND,
) -> Option<IUIAutomationElement> {
    let buttons = find_buttons(automation, condition, tray_hwnd)?;
    for btn in buttons {
        let aid = unsafe { btn.CurrentAutomationId() }
            .map(|s| s.to_string())
            .unwrap_or_default();
        let cls = unsafe { btn.CurrentClassName() }
            .map(|s| s.to_string())
            .unwrap_or_default();
        let name = unsafe { btn.CurrentName() }
            .map(|s| s.to_string())
            .unwrap_or_default();
        if is_overflow_chevron_button(&aid, &cls, &name) {
            return Some(btn);
        }
    }
    None
}

/// Attempts to wake a tray-hidden app by invoking its official notification-area icon via UI
/// Automation (checking visible taskbar tray icons first, then the overflow chevron popup).
/// Returns `true` only if a matching tray icon button was located and successfully invoked.
pub(super) fn try_invoke_system_tray_icon(candidates: &[&str]) -> bool {
    if candidates.is_empty() {
        return false;
    }
    let Some(_com) = ComGuard::enter() else {
        return false;
    };
    let Ok(tray_hwnd) = (unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }) else {
        return false;
    };
    if tray_hwnd == HWND::default() {
        return false;
    }
    let Ok(automation): windows::core::Result<IUIAutomation> =
        (unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) })
    else {
        return false;
    };
    if let Ok(auto2) = automation.cast::<IUIAutomation2>() {
        let _ = unsafe { auto2.SetTransactionTimeout(UIA_TRANSACTION_TIMEOUT_MS) };
    }
    let Ok(btn_cond) = (unsafe {
        automation.CreatePropertyCondition(
            UIA_ControlTypePropertyId,
            &VARIANT::from(UIA_ButtonControlTypeId.0),
        )
    }) else {
        return false;
    };

    // Level 1: visible notification-area icons on Shell_TrayWnd (zero visual flicker).
    if invoke_matching_tray_button(&automation, &btn_cond, tray_hwnd, candidates, false) {
        return true;
    }

    // Level 2: overflow chevron ("Show hidden icons" / "显示隐藏的图标") popup.
    if let Some(existing_overflow) = find_overflow_window() {
        return invoke_matching_tray_button(
            &automation,
            &btn_cond,
            existing_overflow,
            candidates,
            true,
        );
    }
    let Some(chevron) = find_chevron_button(&automation, &btn_cond, tray_hwnd) else {
        return false;
    };
    if !invoke_element(&chevron) {
        return false;
    }
    let deadline = Instant::now() + OVERFLOW_WAIT_TIMEOUT;
    let mut overflow_hwnd = None;
    while Instant::now() < deadline {
        if let Some(hwnd) = find_overflow_window() {
            overflow_hwnd = Some(hwnd);
            break;
        }
        std::thread::sleep(OVERFLOW_POLL_STEP);
    }
    let invoked = overflow_hwnd.is_some_and(|hwnd| {
        invoke_matching_tray_button(&automation, &btn_cond, hwnd, candidates, true)
    });
    if !invoked && find_overflow_window().is_some() {
        // Dismiss the overflow popup if the target icon was not found inside it.
        let _ = invoke_element(&chevron);
    }
    invoked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_name_matches_real_win11_wechat_and_qq_labels() {
        let wechat = &["Weixin.exe", "WeChat.exe"];
        let wecom = &["WXWork.exe"];
        let qq = &["QQ.exe", "QQNT.exe", "NTQQ.exe", "QQScLauncher.exe"];
        let qq_music = &["QQMusic.exe"];

        // Real Win11 Build 26300 tray button tooltips carry leading spaces & multiline details.
        assert!(tray_name_matches_candidates(" 微信", wechat));
        assert!(tray_name_matches_candidates("WeChat", wechat));
        assert!(tray_name_matches_candidates("Weixin", wechat));
        assert!(!tray_name_matches_candidates(" 企业微信", wechat));
        assert!(tray_name_matches_candidates(" 企业微信", wecom));

        let real_qq =
            " QQ: 2741369898\r\n声音: 关闭\r\n消息提醒框: 开启\r\n会话消息: 任务栏头像闪动";
        assert!(tray_name_matches_candidates(real_qq, qq));
        assert!(!tray_name_matches_candidates(real_qq, wechat));
        assert!(!tray_name_matches_candidates("QQ音乐", qq));
        assert!(tray_name_matches_candidates("QQ音乐", qq_music));
        assert!(!tray_name_matches_candidates(
            "Snipaste 2.11.3 Free",
            wechat
        ));
        assert!(!tray_name_matches_candidates("Snipaste 2.11.3 Free", qq));
    }

    #[test]
    fn tray_button_classifier_skips_taskbar_and_system_chrome_buttons() {
        assert!(is_tray_item_button(
            "NotifyItemIcon",
            "SystemTray.NormalButton",
            false
        ));
        assert!(!is_tray_item_button(
            "Appid: QQ",
            "Taskbar.TaskListButtonAutomationPeer",
            false
        ));
        assert!(!is_tray_item_button(
            "SystemTrayIcon",
            "SystemTray.NormalButton",
            false
        ));
        assert!(!is_tray_item_button(
            "SystemTrayIcon",
            "SystemTray.ShowDesktopButton",
            false
        ));
        assert!(is_tray_item_button("", "", true));
    }

    #[test]
    fn overflow_chevron_matcher_handles_zh_and_en_labels() {
        assert!(is_overflow_chevron_button(
            "SystemTrayIcon",
            "SystemTray.NormalButton",
            "显示隐藏的图标"
        ));
        assert!(is_overflow_chevron_button(
            "SystemTrayIcon",
            "SystemTray.NormalButton",
            "Show hidden icons"
        ));
        assert!(!is_overflow_chevron_button(
            "NotifyItemIcon",
            "SystemTray.NormalButton",
            " 微信"
        ));
    }
}
