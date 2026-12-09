//! Safe desktop-layer Z-order anchoring for floating widgets on Windows 10/11.
//!
//! Keeps desktop widgets directly above the desktop icon host (`Progman` or the
//! `WorkerW` containing `SHELLDLL_DefView`) and below all normal app windows
//! and primary/secondary taskbars (`Shell_TrayWnd` / `Shell_SecondaryTrayWnd`),
//! without mutating explorer's window tree or forcing `HWND_BOTTOM` inside
//! `WM_WINDOWPOSCHANGING` (which breaks Win+D / Show Desktop and multi-monitor
//! secondary taskbars).

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use windows::{
    core::w,
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::SystemInformation::GetTickCount64,
        UI::{
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::{
                FindWindowExW, FindWindowW, GetAncestor, GetClassNameW, GetForegroundWindow,
                GetWindow, GetWindowLongPtrW, IsIconic, IsWindowVisible, PostMessageW,
                SetWindowLongPtrW, SetWindowPos, ShowWindow, GA_ROOT, GWLP_HWNDPARENT, GWL_EXSTYLE,
                GW_HWNDPREV, GW_OWNER, HWND_NOTOPMOST, HWND_TOP, HWND_TOPMOST, SWP_HIDEWINDOW,
                SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER,
                SWP_SHOWWINDOW, SW_SHOWNOACTIVATE, WINDOWPOS, WM_APP, WM_CLOSE, WM_DESTROY,
                WM_NCDESTROY, WM_WINDOWPOSCHANGING, WS_EX_TOPMOST,
            },
        },
    },
};

pub(crate) const WM_SYNC_DESKTOP_LAYER: u32 = WM_APP + 0x51;

const EVENT_SYSTEM_FOREGROUND: u32 = 0x0003;
const EVENT_SYSTEM_MOVESIZEEND: u32 = 0x000B;
const EVENT_SYSTEM_MINIMIZESTART: u32 = 0x0016;
const EVENT_SYSTEM_MINIMIZEEND: u32 = 0x0017;
const EVENT_OBJECT_SHOW: u32 = 0x8002;
const EVENT_OBJECT_HIDE: u32 = 0x8003;
const EVENT_OBJECT_LOCATIONCHANGE: u32 = 0x800B;
const EVENT_OBJECT_CLOAKED: u32 = 0x8017;
const EVENT_OBJECT_UNCLOAKED: u32 = 0x8018;
const OBJID_WINDOW: i32 = 0;
const WINEVENT_OUTOFCONTEXT: u32 = 0x0000;
const WINEVENT_SKIPOWNPROCESS: u32 = 0x0002;
const WATCH_EVENTS: [(u32, u32); 6] = [
    (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
    (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
    (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
    (EVENT_OBJECT_SHOW, EVENT_OBJECT_HIDE),
    (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE),
    (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
];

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
    // Out-of-context hooks are delivered on the thread that registered them.
    static WINDOW_WATCHES: RefCell<Vec<WindowWatch>> = const { RefCell::new(Vec::new()) };
}

struct WindowWatch {
    hwnd: HWND,
    hooks: [*mut c_void; WATCH_EVENTS.len()],
    last_location_ms: AtomicU64,
    pending_sync: bool,
    closing: bool,
    subclassed: bool,
    attempted_owner: Option<HWND>,
    opening: Option<OpeningPresentation>,
}

struct OpeningPresentation {
    foreground: HWND,
    raised: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum OpeningAction {
    Raise,
    Preserve,
    Anchor,
}

fn opening_action(
    opening: &mut Option<OpeningPresentation>,
    foreground: HWND,
    desktop_raised: bool,
) -> OpeningAction {
    match opening {
        Some(presentation) if !desktop_raised && presentation.foreground == foreground => {
            if std::mem::replace(&mut presentation.raised, true) {
                OpeningAction::Preserve
            } else {
                OpeningAction::Raise
            }
        }
        _ => {
            *opening = None;
            OpeningAction::Anchor
        }
    }
}

fn with_window_watch<T>(hwnd: HWND, f: impl FnOnce(&mut WindowWatch) -> T) -> Option<T> {
    WINDOW_WATCHES.with(|watches| {
        watches
            .borrow_mut()
            .iter_mut()
            .find(|w| w.hwnd == hwnd)
            .map(f)
    })
}

unsafe extern "system" fn foreground_event_proc(
    hook: *mut c_void,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _id_event_thread: u32,
    _dwms_event_time: u32,
) {
    if event >= EVENT_OBJECT_SHOW
        && (id_object != OBJID_WINDOW || id_child != 0 || hwnd.0.is_null())
    {
        return;
    }
    WINDOW_WATCHES.with(|watches| {
        let mut watches = watches.borrow_mut();
        let Some(watch) = watches.iter_mut().find(|watch| watch.hooks.contains(&hook)) else {
            return;
        };
        if watch.closing || watch.pending_sync {
            return;
        }
        if event == EVENT_OBJECT_LOCATIONCHANGE {
            let now = GetTickCount64().max(1);
            let last = watch.last_location_ms.load(Ordering::Relaxed);
            if (last != 0 && now.saturating_sub(last) < 25)
                || watch
                    .last_location_ms
                    .compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed)
                    .is_err()
            {
                return;
            }
        }
        let posted = PostMessageW(watch.hwnd, WM_SYNC_DESKTOP_LAYER, WPARAM(0), LPARAM(0)).is_ok();
        watch.pending_sync = watch.subclassed && posted;
    });
}

unsafe extern "system" fn desktop_watch_subclass(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _data: usize,
) -> LRESULT {
    match msg {
        WM_CLOSE | WM_DESTROY | WM_NCDESTROY => {
            with_window_watch(hwnd, |watch| watch.closing = true);
            if msg == WM_NCDESTROY {
                let _ = RemoveWindowSubclass(hwnd, Some(desktop_watch_subclass), id);
            }
        }
        WM_SYNC_DESKTOP_LAYER => {
            if with_window_watch(hwnd, |watch| {
                watch.pending_sync = false;
                watch.closing
            }) == Some(true)
            {
                return LRESULT(0);
            }
        }
        WM_WINDOWPOSCHANGING if lp.0 != 0 && !SYNCING_ZORDER.get() => {
            let pos = unsafe { &*(lp.0 as *const WINDOWPOS) };
            if !pos.flags.contains(SWP_NOZORDER) && pos.hwndInsertAfter == HWND_TOPMOST {
                let attempted =
                    with_window_watch(hwnd, |watch| watch.attempted_owner.take()).flatten();
                if attempted.is_some() && GetWindow(hwnd, GW_OWNER).ok() == attempted {
                    detach_desktop_owner(hwnd);
                }
            }
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

/// WinEvent registrations and visibility tracking for one desktop widget.
pub(crate) struct ForegroundDesktopWatcher {
    hwnd: HWND,
}

impl ForegroundDesktopWatcher {
    pub(crate) fn start(hwnd: HWND) -> Self {
        let hooks = WATCH_EVENTS.map(|(first, last)| unsafe {
            SetWinEventHook(
                first,
                last,
                std::ptr::null_mut(),
                foreground_event_proc,
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        });
        let subclassed =
            unsafe { SetWindowSubclass(hwnd, Some(desktop_watch_subclass), 0, 0) }.as_bool();
        WINDOW_WATCHES.with(|watches| {
            watches.borrow_mut().push(WindowWatch {
                hwnd,
                hooks,
                last_location_ms: AtomicU64::new(0),
                pending_sync: false,
                closing: false,
                subclassed,
                attempted_owner: None,
                opening: Some(OpeningPresentation {
                    foreground: unsafe { GetForegroundWindow() },
                    raised: false,
                }),
            })
        });
        Self { hwnd }
    }
}

impl Drop for ForegroundDesktopWatcher {
    fn drop(&mut self) {
        let watch = WINDOW_WATCHES.with(|watches| {
            let mut watches = watches.borrow_mut();
            let index = watches.iter().position(|w| w.hwnd == self.hwnd)?;
            Some(watches.swap_remove(index))
        });
        if let Some(watch) = watch {
            for hook in watch.hooks.into_iter().filter(|hook| !hook.is_null()) {
                let _ = unsafe { UnhookWinEvent(hook) };
            }
            if watch.subclassed {
                let _ = unsafe { RemoveWindowSubclass(self.hwnd, Some(desktop_watch_subclass), 0) };
            }
        }
    }
}

/// Assign only the persistent shell window as owner of the top-level widget.
pub(crate) fn attach_desktop_owner(hwnd: HWND) -> bool {
    if hwnd.0.is_null() || unsafe { GetAncestor(hwnd, GA_ROOT) } != hwnd {
        return false;
    }
    if let Ok(progman) = unsafe { FindWindowW(w!("Progman"), None) } {
        if unsafe { GetWindow(hwnd, GW_OWNER) }.ok() != Some(progman) {
            unsafe { SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, progman.0 as isize) };
        }
        if unsafe { GetWindow(hwnd, GW_OWNER) }.ok() == Some(progman) {
            return true;
        }
    }
    detach_desktop_owner(hwnd);
    false
}

pub(crate) fn detach_desktop_owner(hwnd: HWND) {
    if !hwnd.0.is_null() && unsafe { GetAncestor(hwnd, GA_ROOT) } == hwnd {
        unsafe { SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, 0) };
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
    desktop_at_front(&chain)
}

fn desktop_at_front(chain: &[ZNode]) -> bool {
    !chain
        .iter()
        .any(|n| n.visible && !n.topmost && !n.desktop_widget)
}

/// Keep a non-topmost desktop widget anchored directly above `desktop_host` and below
/// all normal application windows and primary/secondary taskbars.
pub(crate) fn sync_desktop_layer(hwnd: HWND) {
    if hwnd.0.is_null()
        || SYNCING_ZORDER.get()
        || with_window_watch(hwnd, |watch| watch.closing) == Some(true)
    {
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

    let progman = unsafe { FindWindowW(w!("Progman"), None) }.ok();
    if with_window_watch(hwnd, |watch| {
        let changed = watch.subclassed && watch.attempted_owner != progman;
        watch.attempted_owner = progman;
        changed
    }) == Some(true)
    {
        attach_desktop_owner(hwnd);
    }
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() || unsafe { IsIconic(hwnd) }.as_bool() {
        let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
    }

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
        return;
    };

    let chain = collect_chain_above(host);
    // Keep a newly opened widget visible above the window that launched it.
    // A foreground change or Show Desktop returns it to the normal desktop band.
    let foreground = unsafe { GetForegroundWindow() };
    match with_window_watch(hwnd, |watch| {
        opening_action(&mut watch.opening, foreground, desktop_at_front(&chain))
    }) {
        Some(OpeningAction::Raise) => {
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
            return;
        }
        Some(OpeningAction::Preserve) => return,
        _ => {}
    }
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
    let closing = with_window_watch(pos.hwnd, |watch| watch.closing).unwrap_or(false);
    sanitize_desktop_windowpos(pos, closing);
    // ShowWindow also issues window-position changes. Keep its owner in place.
    pos.flags |= SWP_NOOWNERZORDER;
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

fn sanitize_desktop_windowpos(pos: &mut WINDOWPOS, closing: bool) {
    pos.flags |= SWP_NOACTIVATE;
    if !closing && pos.flags.contains(SWP_HIDEWINDOW) {
        pos.flags = (pos.flags & !SWP_HIDEWINDOW) | SWP_SHOWWINDOW;
    }
    if !pos.flags.contains(SWP_NOMOVE) && (pos.x <= -30000 || pos.y <= -30000) {
        pos.flags |= SWP_NOMOVE;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initial_presentation_ends_on_foreground_change_or_show_desktop() {
        let mut window_ids = [0u8; 2];
        let settings = HWND((&raw mut window_ids[0]).cast());
        let other = HWND((&raw mut window_ids[1]).cast());
        let initial = || {
            Some(OpeningPresentation {
                foreground: settings,
                raised: false,
            })
        };
        let mut opening = initial();
        assert_eq!(
            opening_action(&mut opening, settings, false),
            OpeningAction::Raise
        );
        assert_eq!(
            opening_action(&mut opening, settings, false),
            OpeningAction::Preserve
        );
        assert_eq!(
            opening_action(&mut opening, other, false),
            OpeningAction::Anchor
        );
        assert_eq!(
            opening_action(&mut opening, settings, false),
            OpeningAction::Anchor
        );
        let mut opening = initial();
        assert_eq!(
            opening_action(&mut opening, settings, true),
            OpeningAction::Anchor
        );
    }

    #[test]
    fn passive_hide_is_replaced_with_nonactivating_show() {
        let mut pos = WINDOWPOS {
            flags: SWP_HIDEWINDOW | SWP_NOSIZE,
            ..Default::default()
        };
        sanitize_desktop_windowpos(&mut pos, false);
        assert_eq!(pos.flags, SWP_SHOWWINDOW | SWP_NOSIZE | SWP_NOACTIVATE);

        pos.flags = SWP_HIDEWINDOW;
        sanitize_desktop_windowpos(&mut pos, true);
        assert_eq!(pos.flags, SWP_HIDEWINDOW | SWP_NOACTIVATE);
    }

    #[test]
    fn offscreen_minimize_coordinates_are_rejected_on_either_axis() {
        for (x, y) in [(-32000, 40), (40, -32000)] {
            let mut pos = WINDOWPOS {
                x,
                y,
                ..Default::default()
            };
            sanitize_desktop_windowpos(&mut pos, false);
            assert_eq!(pos.flags, SWP_NOMOVE | SWP_NOACTIVATE);
        }
    }

    #[test]
    fn normal_moves_and_show_desktop_raises_remain_available() {
        let mut pos = WINDOWPOS {
            hwndInsertAfter: HWND_TOP,
            x: -1920,
            y: 60,
            flags: SWP_SHOWWINDOW,
            ..Default::default()
        };
        sanitize_desktop_windowpos(&mut pos, false);
        assert_eq!(pos.flags, SWP_SHOWWINDOW | SWP_NOACTIVATE);
        assert_eq!((pos.x, pos.y, pos.hwndInsertAfter), (-1920, 60, HWND_TOP));
    }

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
