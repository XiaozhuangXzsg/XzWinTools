//! Safe desktop-layer Z-order anchoring for floating widgets on Windows 10/11.
//!
//! Keeps desktop widgets directly above the desktop icon host (`Progman` or the
//! `WorkerW` containing `SHELLDLL_DefView`) and below all normal app windows
//! and primary/secondary taskbars (`Shell_TrayWnd` / `Shell_SecondaryTrayWnd`),
//! without mutating explorer's window tree or forcing `HWND_BOTTOM` inside
//! `WM_WINDOWPOSCHANGING` (which breaks Win+D / Show Desktop and multi-monitor
//! secondary taskbars).

use std::cell::Cell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering};
use windows::{
    core::w,
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        UI::WindowsAndMessaging::{
            FindWindowExW, FindWindowW, GetClassNameW, GetWindow, GetWindowLongPtrW,
            IsWindowVisible, PostMessageW, SetWindowPos, GWL_EXSTYLE, GW_HWNDPREV, HWND_BOTTOM,
            HWND_NOTOPMOST, HWND_TOP, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE,
            SWP_NOZORDER, WINDOWPOS, WM_APP, WS_EX_TOPMOST,
        },
    },
};

pub(crate) const WM_SYNC_DESKTOP_LAYER: u32 = WM_APP + 0x51;

const EVENT_SYSTEM_FOREGROUND: u32 = 0x0003;
const WINEVENT_OUTOFCONTEXT: u32 = 0x0000;
const WINEVENT_SKIPOWNPROCESS: u32 = 0x0002;

type WinEventProc = unsafe extern "system" fn(
    h_win_event_hook: *mut c_void,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    id_event_thread: u32,
    dwms_event_time: u32,
);

#[link(name = "user32")]
unsafe extern "system" {
    fn SetWinEventHook(
        event_min: u32,
        event_max: u32,
        hmod_win_event_proc: *mut c_void,
        pfn_win_event_proc: WinEventProc,
        id_process: u32,
        id_thread: u32,
        dw_flags: u32,
    ) -> *mut c_void;
    fn UnhookWinEvent(h_win_event_hook: *mut c_void) -> i32;
}

thread_local! {
    static SYNCING_ZORDER: Cell<bool> = const { Cell::new(false) };
}

static WATCHED_WIDGET_HWND: AtomicIsize = AtomicIsize::new(0);

unsafe extern "system" fn foreground_event_proc(
    _hook: *mut c_void,
    _event: u32,
    _hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _id_event_thread: u32,
    _dwms_event_time: u32,
) {
    let raw = WATCHED_WIDGET_HWND.load(Ordering::Relaxed);
    if raw != 0 {
        let _ = PostMessageW(
            HWND(raw as *mut _),
            WM_SYNC_DESKTOP_LAYER,
            WPARAM(0),
            LPARAM(0),
        );
    }
}

/// RAII foreground change hook that notifies the desktop widget immediately when
/// Windows raises or lowers the desktop host (e.g. Win+D / Show Desktop).
pub(crate) struct ForegroundDesktopWatcher {
    hook: *mut c_void,
}

impl ForegroundDesktopWatcher {
    pub(crate) fn start(hwnd: HWND) -> Self {
        WATCHED_WIDGET_HWND.store(hwnd.0 as isize, Ordering::Release);
        let hook = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                std::ptr::null_mut(),
                foreground_event_proc,
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        Self { hook }
    }
}

impl Drop for ForegroundDesktopWatcher {
    fn drop(&mut self) {
        WATCHED_WIDGET_HWND.store(0, Ordering::Release);
        if !self.hook.is_null() {
            unsafe {
                let _ = UnhookWinEvent(self.hook);
            }
            self.hook = std::ptr::null_mut();
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ZNode {
    id: isize,
    visible: bool,
    topmost: bool,
    desktop_widget: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ZOrderPlan {
    AlreadyAnchored,
    InsertAfter(isize),
    InsertNonTopmostTop,
}

/// Pure Z-order planner given the chain walking upward (`GW_HWNDPREV`) from the
/// desktop icon host (`Progman` / `WorkerW`).
///
/// The desired invariant is: `target_id` sits inside the contiguous band of
/// XzIsland desktop widgets directly above `desktop_host` and below the first
/// visible non-widget window (`ceiling`, e.g., an app window or taskbar).
fn plan_desktop_zorder(target_id: isize, chain_above_desktop: &[ZNode]) -> ZOrderPlan {
    let mut found_target = false;
    let mut ceiling: Option<ZNode> = None;
    for &node in chain_above_desktop {
        if node.id == target_id {
            found_target = true;
            continue;
        }
        if !node.visible {
            continue;
        }
        if node.desktop_widget && !node.topmost {
            continue;
        }
        ceiling = Some(node);
        break;
    }
    if found_target {
        return ZOrderPlan::AlreadyAnchored;
    }
    match ceiling {
        Some(node) if !node.topmost => ZOrderPlan::InsertAfter(node.id),
        // Ceiling is topmost (e.g. Shell_TrayWnd / Shell_SecondaryTrayWnd during Show Desktop)
        // or no non-widget window sits above desktop_host: place at the top of the non-topmost
        // band so it stays above the raised desktop host and strictly below every topmost taskbar.
        _ => ZOrderPlan::InsertNonTopmostTop,
    }
}

/// Locate the top-level desktop icon host (`Progman` on Win11 24H2 / default desktop,
/// or the `WorkerW` containing `SHELLDLL_DefView` on Win10/11 wallpaper engines).
/// Strictly read-only: never mutates explorer windows or sends undocumented messages.
pub(crate) fn find_desktop_host() -> Option<HWND> {
    unsafe {
        let progman = FindWindowW(w!("Progman"), None).ok();
        if let Some(pm) = progman {
            if !pm.0.is_null()
                && FindWindowExW(pm, None, w!("SHELLDLL_DefView"), None)
                    .ok()
                    .is_some_and(|v| !v.0.is_null())
            {
                return Some(pm);
            }
        }
        let mut worker = HWND::default();
        for _ in 0..512 {
            let Ok(next) = FindWindowExW(None, worker, w!("WorkerW"), None) else {
                break;
            };
            if next.0.is_null() || next == worker {
                break;
            }
            if FindWindowExW(next, None, w!("SHELLDLL_DefView"), None)
                .ok()
                .is_some_and(|v| !v.0.is_null())
            {
                return Some(next);
            }
            worker = next;
        }
        progman.filter(|pm| !pm.0.is_null())
    }
}

fn is_xz_desktop_widget_class(hwnd: HWND) -> bool {
    let mut buf = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) } as usize;
    if len == 0 {
        return false;
    }
    let name = String::from_utf16_lossy(&buf[..len]);
    name == "XzIsland.Native.DesktopWidget" || name == "XzIsland.Native.Widget"
}

fn is_topmost(hwnd: HWND) -> bool {
    let ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
    (ex & WS_EX_TOPMOST.0) != 0
}

fn collect_chain_above(desktop_host: HWND) -> Vec<ZNode> {
    let mut nodes = Vec::with_capacity(32);
    let mut cur = desktop_host;
    for _ in 0..512 {
        let Ok(prev) = (unsafe { GetWindow(cur, GW_HWNDPREV) }) else {
            break;
        };
        if prev.0.is_null() || prev == cur {
            break;
        }
        let visible = unsafe { IsWindowVisible(prev) }.as_bool();
        let topmost = is_topmost(prev);
        let desktop_widget = visible && is_xz_desktop_widget_class(prev);
        nodes.push(ZNode {
            id: prev.0 as isize,
            visible,
            topmost,
            desktop_widget,
        });
        // Once we hit the first visible non-widget window, we have enough context
        // for both `plan_desktop_zorder` and `is_desktop_raised`.
        if visible && !(desktop_widget && !topmost) {
            break;
        }
        cur = prev;
    }
    nodes
}

/// Returns true when the desktop host currently sits at the top of the non-topmost
/// Z-order band (e.g., right after Win+D / Show Desktop, or when no normal app is open).
pub(crate) fn is_desktop_raised() -> bool {
    let Some(host) = find_desktop_host() else {
        return false;
    };
    let chain = collect_chain_above(host);
    !chain
        .iter()
        .any(|n| n.visible && !n.topmost && !n.desktop_widget)
}

/// Keep a non-topmost desktop widget anchored directly above `desktop_host` and below
/// all normal application windows and primary/secondary taskbars.
pub(crate) fn sync_desktop_layer(hwnd: HWND) {
    if hwnd.0.is_null() {
        return;
    }
    struct SyncGuard;
    impl Drop for SyncGuard {
        fn drop(&mut self) {
            SYNCING_ZORDER.set(false);
        }
    }
    SYNCING_ZORDER.set(true);
    let _guard = SyncGuard;

    if is_topmost(hwnd) {
        let _ = unsafe {
            SetWindowPos(
                hwnd,
                HWND_NOTOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            )
        };
    }

    let Some(host) = find_desktop_host() else {
        let _ = unsafe {
            SetWindowPos(
                hwnd,
                HWND_BOTTOM,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            )
        };
        return;
    };

    let chain = collect_chain_above(host);
    match plan_desktop_zorder(hwnd.0 as isize, &chain) {
        ZOrderPlan::AlreadyAnchored => {}
        ZOrderPlan::InsertAfter(ceiling_raw) => {
            let _ = unsafe {
                SetWindowPos(
                    hwnd,
                    HWND(ceiling_raw as *mut _),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                )
            };
        }
        ZOrderPlan::InsertNonTopmostTop => {
            let _ = unsafe {
                SetWindowPos(
                    hwnd,
                    HWND_TOP,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                )
            };
        }
    }
}

/// Safe `WM_WINDOWPOSCHANGING` guard for desktop-layer widgets.
///
/// Always keeps `SWP_NOACTIVATE`. Never forces `HWND_BOTTOM` (which would hide the
/// widget behind the raised desktop on Win+D and corrupt multi-monitor taskbar Z-order).
/// Callers must still pass the message to `DefWindowProcW`.
pub(crate) fn filter_windowposchanging(lp: LPARAM) {
    if lp.0 == 0 {
        return;
    }
    let pos = unsafe { &mut *(lp.0 as *mut WINDOWPOS) };
    pos.flags |= SWP_NOACTIVATE;
    if SYNCING_ZORDER.get() {
        return;
    }
    if (pos.flags.0 & SWP_NOZORDER.0) == 0
        && pos.hwndInsertAfter == HWND_TOP
        && !is_desktop_raised()
    {
        pos.flags |= SWP_NOZORDER;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: isize, visible: bool, topmost: bool, desktop_widget: bool) -> ZNode {
        ZNode {
            id,
            visible,
            topmost,
            desktop_widget,
        }
    }

    #[test]
    fn already_anchored_when_inside_contiguous_widget_band_above_desktop() {
        // Order above desktop_host: hidden -> widget2 -> target(10) -> Chrome(200)
        let chain = [
            node(1, false, false, false),
            node(11, true, false, true),
            node(10, true, false, true),
            node(200, true, false, false),
        ];
        assert_eq!(plan_desktop_zorder(10, &chain), ZOrderPlan::AlreadyAnchored);
    }

    #[test]
    fn inserts_below_normal_app_when_widget_fell_below_or_rose_above_apps() {
        // Order above desktop_host: widget2(11) -> Chrome(200); target(10) is missing from band
        let chain = [node(11, true, false, true), node(200, true, false, false)];
        assert_eq!(
            plan_desktop_zorder(10, &chain),
            ZOrderPlan::InsertAfter(200)
        );
    }

    #[test]
    fn win_d_raised_desktop_places_widget_below_topmost_taskbars_and_above_desktop() {
        // On Win+D, desktop_host is raised directly under primary/secondary topmost taskbars.
        let chain = [
            node(11, true, false, true),
            node(300, true, true, false), // Shell_SecondaryTrayWnd / Shell_TrayWnd (TOPMOST)
        ];
        assert_eq!(
            plan_desktop_zorder(10, &chain),
            ZOrderPlan::InsertNonTopmostTop
        );
    }

    #[test]
    fn non_topmost_secondary_taskbar_stays_strictly_above_widget() {
        // Even if a secondary taskbar lacks WS_EX_TOPMOST, widget inserts strictly below it.
        let chain = [node(301, true, false, false)];
        assert_eq!(
            plan_desktop_zorder(10, &chain),
            ZOrderPlan::InsertAfter(301)
        );
    }
}
