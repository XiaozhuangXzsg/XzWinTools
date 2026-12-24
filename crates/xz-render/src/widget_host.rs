//! Unified Built-in Desktop Widgets Host Process (`xz-island.exe --widgets-host`).
//!
//! Consolidates all built-in desktop floating widgets into ONE lightweight OS process that shares:
//! - A single `SharedGpuCore` (`ID3D11Device` + `ID2D1Device` + `IDWriteFactory` + `IDCompositionDevice`)
//! - On-demand singleton background workers (`system`, `media`, `lyrics`, `audio_spectrum`)
//! - Authoritative open-widget state persisted to `data/open_widgets.toml` + `XzIsland.WidgetsChanged` broadcast
//!
//! Each widget runs its own non-blocking Win32 HWND thread inside this host process, keeping 240Hz
//! springs & 0 FPS event sleep completely isolated while cutting process count, RAM, and GPU overhead.

use std::{
    collections::{HashMap, HashSet},
    ffi::OsStr,
    os::windows::ffi::OsStrExt,
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex, OnceLock, RwLock,
    },
    thread,
    time::{Duration, Instant},
};

use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{CloseHandle, HINSTANCE, HWND, LPARAM, LRESULT, STILL_ACTIVE, WPARAM},
        System::{
            DataExchange::COPYDATASTRUCT,
            LibraryLoader::GetModuleHandleW,
            Threading::{
                GetCurrentProcessId, GetExitCodeProcess, OpenProcess,
                PROCESS_QUERY_LIMITED_INFORMATION,
            },
        },
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowExW,
            FindWindowW, GetMessageW, PostMessageW, PostQuitMessage, RegisterClassW,
            RegisterWindowMessageW, SendMessageTimeoutW, SetForegroundWindow, SetTimer,
            TranslateMessage, HWND_BROADCAST, HWND_MESSAGE, MSG, SMTO_ABORTIFHUNG, WINDOW_EX_STYLE,
            WM_CLOSE, WM_COPYDATA, WM_DESTROY, WM_TIMER, WNDCLASSW, WS_OVERLAPPED,
        },
    },
};

use xz_bridges::{
    lyrics::start_lyrics_worker,
    media::{start_media_worker, MediaController},
    SharedRuntime,
};
use xz_core::{
    load_config, load_shared_open_widgets, save_shared_open_widgets, unix_time_ms, RuntimeSnapshot,
    SharedOpenWidgetsStore,
};

use crate::{
    dcomp::SharedGpuCore,
    desktop_widgets::{run_builtin_widget_hosted, BuiltinWidgetKind},
    mac_dock::MAC_DOCK_WIDGET_ID,
};

const HOST_CLASS: PCWSTR = w!("XzIsland.Native.WidgetsHost");
const HOST_TITLE: PCWSTR = w!("XzIsland Widgets Host");
pub const WIDGET_HOST_MUTEX: &str = r"Local\XzIsland.WidgetsHost.SingleInstance";
const COPYDATA_MAGIC: usize = 0x585A_5748; // 'XZWH'
const TIMER_IDLE_CHECK: usize = 77;
const IDLE_EXIT_GRACE: Duration = Duration::from_secs(3);

/// Broadcast message emitted whenever the unified host opens or closes any built-in widget.
pub fn widgets_changed_message() -> u32 {
    static MSG_ID: OnceLock<u32> = OnceLock::new();
    *MSG_ID.get_or_init(|| unsafe { RegisterWindowMessageW(w!("XzIsland.WidgetsChanged")) })
}

pub fn broadcast_widgets_changed() {
    let msg = widgets_changed_message();
    if msg != 0 {
        unsafe {
            let _ = PostMessageW(HWND_BROADCAST, msg, WPARAM(0), LPARAM(0));
        }
    }
}

/// Replaceable shared GPU device handle allowing coordinated TDR device-loss recovery across
/// all widget threads inside the unified `--widgets-host` process.
#[derive(Clone)]
pub(crate) struct SharedGpuSlot {
    inner: Arc<RwLock<Arc<SharedGpuCore>>>,
}

impl SharedGpuSlot {
    pub(crate) fn new(core: SharedGpuCore) -> Self {
        Self {
            inner: Arc::new(RwLock::new(Arc::new(core))),
        }
    }

    pub(crate) fn current(&self) -> Arc<SharedGpuCore> {
        self.inner.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub(crate) fn recreate_if_same(
        &self,
        failed: &Arc<SharedGpuCore>,
        pref: xz_core::GpuPreference,
    ) -> windows::core::Result<Arc<SharedGpuCore>> {
        let mut guard = self.inner.write().unwrap_or_else(|e| e.into_inner());
        if !Arc::ptr_eq(&*guard, failed) {
            return Ok(guard.clone());
        }
        {
            let _gpu = guard.gpu_lock.lock();
            guard.shared_capture.clear_all();
        }
        let rebuilt = Arc::new(SharedGpuCore::new(pref)?);
        *guard = rebuilt.clone();
        Ok(rebuilt)
    }
}

fn find_host_hwnd() -> Option<HWND> {
    // Message-only windows have HWND_MESSAGE as parent; Win32 FindWindowW never enumerates them.
    let hwnd = unsafe { FindWindowExW(HWND_MESSAGE, None, HOST_CLASS, HOST_TITLE) }.ok()?;
    (!hwnd.0.is_null()).then_some(hwnd)
}

pub fn is_widget_host_running() -> bool {
    find_host_hwnd().is_some()
}

/// Queries authoritative open built-in widget IDs from the live unified host process.
/// Returns `Some(open_ids)` when the host is running, or `None` if no host is active.
pub fn query_host_open_widgets() -> Option<Vec<String>> {
    if !is_widget_host_running() {
        return None;
    }
    Some(load_shared_open_widgets().open_ids)
}

fn send_copydata(hwnd: HWND, payload: &str) -> bool {
    let bytes = payload.as_bytes();
    let cds = COPYDATASTRUCT {
        dwData: COPYDATA_MAGIC,
        cbData: bytes.len() as u32,
        lpData: bytes.as_ptr() as *mut std::ffi::c_void,
    };
    let mut res = 0usize;
    unsafe {
        SendMessageTimeoutW(
            hwnd,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM((&cds as *const COPYDATASTRUCT) as isize),
            SMTO_ABORTIFHUNG,
            1200,
            Some(&mut res),
        )
        .0 != 0
    }
}

fn is_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        let mut code = 0u32;
        let ok = GetExitCodeProcess(handle, &mut code).is_ok();
        let _ = CloseHandle(handle);
        ok && code == STILL_ACTIVE.0 as u32
    }
}

/// Watchdog invoked periodically by the main island loop: if the unified widgets host
/// disappeared unexpectedly while `data/open_widgets.toml` still records active open widgets,
/// automatically respawn `--widgets-host` with those widget IDs (rate-limited to avoid loops).
pub fn check_and_recover_widget_host() -> bool {
    static LAST_RECOVER: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
    let store = load_shared_open_widgets();
    if store.host_pid == 0 || store.open_ids.is_empty() {
        return false;
    }
    if is_widget_host_running() || is_pid_alive(store.host_pid) {
        return false;
    }
    let gate = LAST_RECOVER.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = gate.lock() {
        if guard.is_some_and(|t| t.elapsed() < Duration::from_secs(8)) {
            return false;
        }
        *guard = Some(Instant::now());
    }
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--widgets-host");
    for id in &store.open_ids {
        let trimmed = id.trim();
        if !trimmed.is_empty() {
            cmd.arg(trimmed);
        }
    }
    eprintln!(
        "XzIsland watchdog: widgets host (pid={}) vanished unexpectedly; respawning {} widget(s).",
        store.host_pid,
        store.open_ids.len()
    );
    match cmd.spawn() {
        Ok(child) => {
            xz_bridges::environment::attach_child_to_main_job(&child);
            true
        }
        Err(_) => false,
    }
}

pub(crate) fn verb_allows_host_spawn(verb: &str) -> bool {
    !matches!(verb, "CLOSE" | "CLOSE_ALL" | "SHUTDOWN")
}

/// Forwards a command to an already-starting or running `--widgets-host` without ever
/// spawning a new host process, preventing recursive cold-start process storms when a
/// second `--widgets-host` invocation loses the single-instance mutex race.
pub fn forward_command_to_existing_host(verb: &str, widget_id: &str, timeout_ms: u64) -> bool {
    let payload = format!("{verb}:{widget_id}");
    let deadline = Instant::now() + Duration::from_millis(timeout_ms.max(40));
    loop {
        if let Some(hwnd) = find_host_hwnd() {
            if send_copydata(hwnd, &payload) {
                return true;
            }
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// Sends an atomic `OPEN`, `CLOSE`, `TOGGLE`, `CLOSE_ALL`, or `SHUTDOWN` command to the unified host process.
/// Spawns `--widgets-host <id>` on demand ONLY when opening/toggling and the host is not yet running.
pub fn dispatch_builtin_widget_command(verb: &str, widget_id: &str) -> bool {
    let payload = format!("{verb}:{widget_id}");
    if let Some(hwnd) = find_host_hwnd() {
        if send_copydata(hwnd, &payload) {
            return true;
        }
        if !verb_allows_host_spawn(verb) {
            return false;
        }
    }
    if !verb_allows_host_spawn(verb) {
        // Host not running; ensure any stale state file is cleared without spawning a zombie host.
        let _ = save_shared_open_widgets(&SharedOpenWidgetsStore {
            host_pid: 0,
            updated_ms: unix_time_ms(),
            open_ids: Vec::new(),
        });
        broadcast_widgets_changed();
        return true;
    }
    if let Ok(exe) = std::env::current_exe() {
        let mut cmd = std::process::Command::new(exe);
        cmd.arg("--widgets-host");
        if !widget_id.is_empty() {
            cmd.arg(widget_id);
        }
        return match cmd.spawn() {
            Ok(child) => {
                xz_bridges::environment::attach_child_to_main_job(&child);
                true
            }
            Err(_) => false,
        };
    }
    false
}

/// Shared on-demand singleton background services inside the unified widgets host process.
#[derive(Clone)]
pub struct HostSharedServices {
    inner: Arc<Mutex<HostServicesInner>>,
}

struct HostServicesInner {
    runtime: Option<SharedRuntime>,
    media_ctrl: Option<MediaController>,
    system_started: bool,
    media_started: bool,
    lyrics_started: bool,
    spectrum_started: bool,
}

impl HostSharedServices {
    fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(HostServicesInner {
                runtime: None,
                media_ctrl: None,
                system_started: false,
                media_started: false,
                lyrics_started: false,
                spectrum_started: false,
            })),
        }
    }

    pub fn acquire_for_kind(
        &self,
        kind: BuiltinWidgetKind,
    ) -> (Option<SharedRuntime>, Option<MediaController>) {
        let need_sys = matches!(
            kind,
            BuiltinWidgetKind::SysMonitor
                | BuiltinWidgetKind::Batteries
                | BuiltinWidgetKind::CompactStats
                | BuiltinWidgetKind::QuickControls
                | BuiltinWidgetKind::MiniMedia
                | BuiltinWidgetKind::WidgetStack
        );
        let need_media = matches!(
            kind,
            BuiltinWidgetKind::MiniMedia
                | BuiltinWidgetKind::DesktopLyrics
                | BuiltinWidgetKind::WidgetStack
        );
        let need_lyrics = need_media;
        let need_spectrum = matches!(
            kind,
            BuiltinWidgetKind::MiniMedia | BuiltinWidgetKind::WidgetStack
        );
        if !need_sys && !need_media {
            return (None, None);
        }
        // Load config outside the service mutex so disk I/O never blocks concurrent widget spawns.
        let mut initial_cfg: Option<xz_core::AppConfig> = None;
        let Ok(mut guard) = self.inner.lock() else {
            return (None, None);
        };
        if guard.runtime.is_none() {
            drop(guard);
            initial_cfg = Some(load_config());
            guard = match self.inner.lock() {
                Ok(g) => g,
                Err(_) => return (None, None),
            };
        }
        let rt = guard
            .runtime
            .get_or_insert_with(|| {
                let cfg = initial_cfg.unwrap_or_else(load_config);
                Arc::new(Mutex::new(RuntimeSnapshot::with_config(cfg)))
            })
            .clone();
        if need_sys && !guard.system_started {
            xz_bridges::system::start_system_worker_with_wake(rt.clone(), true);
            guard.system_started = true;
        }
        if need_media && !guard.media_started {
            let ctrl = start_media_worker(rt.clone());
            guard.media_ctrl = Some(ctrl);
            guard.media_started = true;
        }
        if need_lyrics && !guard.lyrics_started {
            start_lyrics_worker(rt.clone());
            guard.lyrics_started = true;
        }
        if need_spectrum && !guard.spectrum_started {
            xz_bridges::audio_spectrum::start_spectrum_worker(rt.clone());
            guard.spectrum_started = true;
        }
        (Some(rt), guard.media_ctrl.clone())
    }
}

enum HostMsg {
    Command(String),
    Registered(String, isize),
    Exited(String),
}

static HOST_TX: OnceLock<Mutex<Option<mpsc::Sender<HostMsg>>>> = OnceLock::new();
static HOST_HWND_RAW: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

fn post_host_msg(msg: HostMsg) {
    if let Some(lock) = HOST_TX.get() {
        if let Ok(guard) = lock.lock() {
            if let Some(tx) = guard.as_ref() {
                let _ = tx.send(msg);
                let raw = HOST_HWND_RAW.load(Ordering::Relaxed);
                if raw != 0 {
                    unsafe {
                        let _ = PostMessageW(
                            HWND(raw as *mut std::ffi::c_void),
                            WM_TIMER,
                            WPARAM(TIMER_IDLE_CHECK),
                            LPARAM(0),
                        );
                    }
                }
            }
        }
    }
}

unsafe extern "system" fn host_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_COPYDATA => {
            let cds = lp.0 as *const COPYDATASTRUCT;
            if !cds.is_null() {
                let cds = &*cds;
                if cds.dwData == COPYDATA_MAGIC && !cds.lpData.is_null() && cds.cbData > 0 {
                    let slice = std::slice::from_raw_parts(
                        cds.lpData as *const u8,
                        (cds.cbData as usize).min(1024),
                    );
                    if let Ok(text) = std::str::from_utf8(slice) {
                        post_host_msg(HostMsg::Command(text.to_owned()));
                        return LRESULT(1);
                    }
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            post_host_msg(HostMsg::Command("SHUTDOWN:".to_owned()));
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn wide_str(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain([0]).collect()
}

/// Runs the unified built-in desktop widgets host process.
pub fn run_widgets_host(initial_ids: Vec<String>) -> Result<(), String> {
    let app_cfg = load_config();
    let shared_gpu = SharedGpuSlot::new(
        SharedGpuCore::new(app_cfg.performance.gpu_preference)
            .map_err(|e| format!("初始化共享 GPU 设备失败：{e}"))?,
    );
    let services = HostSharedServices::new();
    let (tx, rx) = mpsc::channel::<HostMsg>();
    let tx_slot = HOST_TX.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = tx_slot.lock() {
        *guard = Some(tx);
    }

    let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }
        .map(Into::into)
        .map_err(|e| e.to_string())?;
    let wc = WNDCLASSW {
        lpfnWndProc: Some(host_wndproc),
        hInstance: instance,
        lpszClassName: HOST_CLASS,
        ..Default::default()
    };
    unsafe {
        let _ = RegisterClassW(&wc);
    }
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            HOST_CLASS,
            HOST_TITLE,
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            None,
            instance,
            None,
        )
    }
    .map_err(|e| format!("创建悬浮窗宿主控制窗失败：{e}"))?;
    HOST_HWND_RAW.store(hwnd.0 as isize, Ordering::SeqCst);
    unsafe {
        let _ = SetTimer(hwnd, TIMER_IDLE_CHECK, 500, None);
    }

    let mut active_hwnds: HashMap<String, isize> = HashMap::new();
    let mut launching: HashSet<String> = HashSet::new();
    let mut pending_close: HashSet<String> = HashSet::new();
    let mut empty_since: Option<Instant> = None;
    let shutting_down = Arc::new(AtomicBool::new(false));
    let host_pid = unsafe { GetCurrentProcessId() };

    let post_close_widget = |id: &str, raw: isize| {
        if raw != 0 {
            unsafe {
                let _ = PostMessageW(
                    HWND(raw as *mut std::ffi::c_void),
                    WM_CLOSE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        } else if id == MAC_DOCK_WIDGET_ID {
            let title = wide_str(&crate::mac_dock::mac_dock_window_title());
            if let Ok(dock_hwnd) = unsafe { FindWindowW(PCWSTR::null(), PCWSTR(title.as_ptr())) } {
                if !dock_hwnd.0.is_null() {
                    unsafe {
                        let _ = PostMessageW(dock_hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
            }
        }
    };

    let publish_state = |hwnds: &HashMap<String, isize>, pend: &HashSet<String>| {
        let mut ids: Vec<String> = hwnds.keys().chain(pend.iter()).cloned().collect();
        ids.sort();
        ids.dedup();
        let _ = save_shared_open_widgets(&SharedOpenWidgetsStore {
            host_pid,
            updated_ms: unix_time_ms(),
            open_ids: ids,
        });
        broadcast_widgets_changed();
    };

    let spawn_widget = |id: String,
                        shared_gpu: SharedGpuSlot,
                        services: HostSharedServices,
                        launching: &mut HashSet<String>,
                        active_hwnds: &HashMap<String, isize>| {
        if active_hwnds.contains_key(&id) || launching.contains(&id) {
            if let Some(&raw) = active_hwnds.get(&id) {
                if raw != 0 {
                    unsafe {
                        let _ = SetForegroundWindow(HWND(raw as *mut std::ffi::c_void));
                    }
                }
            }
            return;
        }
        launching.insert(id.clone());
        let id_clone = id.clone();
        let _ = thread::Builder::new()
            .name(format!("xz-widget-{id}"))
            .spawn(move || {
                let id_for_run = id_clone.clone();
                let run_result = catch_unwind(AssertUnwindSafe(move || {
                    if id_for_run == MAC_DOCK_WIDGET_ID {
                        let id_reg = id_for_run.clone();
                        crate::mac_dock::run_mac_dock_with_gpu(
                            Some(shared_gpu),
                            Some(Box::new(move |w_hwnd| {
                                post_host_msg(HostMsg::Registered(id_reg, w_hwnd.0 as isize));
                            })),
                        )
                    } else if let Some(kind) = BuiltinWidgetKind::parse(&id_for_run) {
                        let id_reg = id_for_run.clone();
                        run_builtin_widget_hosted(
                            &id_for_run,
                            kind,
                            Some(shared_gpu),
                            Some(services),
                            Some(Box::new(move |w_hwnd| {
                                post_host_msg(HostMsg::Registered(id_reg, w_hwnd.0 as isize));
                            })),
                        )
                    } else {
                        Err(format!("未知内置悬浮窗：{id_for_run}"))
                    }
                }));
                match run_result {
                    Ok(Ok(())) => {}
                    Ok(Err(err)) => {
                        eprintln!("XzIsland hosted widget {id_clone} error: {err}");
                    }
                    Err(_) => {
                        eprintln!(
                            "XzIsland hosted widget {id_clone} panicked; isolated from widgets host"
                        );
                    }
                }
                post_host_msg(HostMsg::Exited(id_clone));
            });
    };

    for id in initial_ids {
        let trimmed = id.trim();
        if !trimmed.is_empty() {
            spawn_widget(
                trimmed.to_owned(),
                shared_gpu.clone(),
                services.clone(),
                &mut launching,
                &active_hwnds,
            );
        }
    }
    if active_hwnds.is_empty() && launching.is_empty() {
        empty_since = Some(Instant::now());
    }
    publish_state(&active_hwnds, &launching);

    let mut msg = MSG::default();
    loop {
        while let Ok(ev) = rx.try_recv() {
            match ev {
                HostMsg::Registered(id, raw) => {
                    launching.remove(&id);
                    let close_now =
                        pending_close.remove(&id) || shutting_down.load(Ordering::SeqCst);
                    active_hwnds.insert(id.clone(), raw);
                    if close_now {
                        post_close_widget(&id, raw);
                    } else {
                        empty_since = None;
                    }
                    publish_state(&active_hwnds, &launching);
                }
                HostMsg::Exited(id) => {
                    launching.remove(&id);
                    pending_close.remove(&id);
                    active_hwnds.remove(&id);
                    if active_hwnds.is_empty() && launching.is_empty() {
                        empty_since = Some(Instant::now());
                    }
                    publish_state(&active_hwnds, &launching);
                }
                HostMsg::Command(cmd) => {
                    let (verb, target) = cmd.split_once(':').unwrap_or((cmd.as_str(), ""));
                    let target = target.trim();
                    match verb {
                        "OPEN" if !target.is_empty() => {
                            empty_since = None;
                            pending_close.remove(target);
                            spawn_widget(
                                target.to_owned(),
                                shared_gpu.clone(),
                                services.clone(),
                                &mut launching,
                                &active_hwnds,
                            );
                            publish_state(&active_hwnds, &launching);
                        }
                        "CLOSE" if !target.is_empty() => {
                            if let Some(&raw) = active_hwnds.get(target) {
                                post_close_widget(target, raw);
                            } else if launching.contains(target) {
                                pending_close.insert(target.to_owned());
                            }
                        }
                        "TOGGLE" if !target.is_empty() => {
                            if active_hwnds.contains_key(target) || launching.contains(target) {
                                post_host_msg(HostMsg::Command(format!("CLOSE:{target}")));
                            } else {
                                empty_since = None;
                                pending_close.remove(target);
                                spawn_widget(
                                    target.to_owned(),
                                    shared_gpu.clone(),
                                    services.clone(),
                                    &mut launching,
                                    &active_hwnds,
                                );
                                publish_state(&active_hwnds, &launching);
                            }
                        }
                        "CLOSE_ALL" | "SHUTDOWN" => {
                            if verb == "SHUTDOWN" {
                                shutting_down.store(true, Ordering::SeqCst);
                            }
                            for id in &launching {
                                pending_close.insert(id.clone());
                            }
                            for (id, &raw) in &active_hwnds {
                                post_close_widget(id, raw);
                            }
                            if active_hwnds.is_empty() && launching.is_empty() {
                                empty_since = Some(Instant::now());
                            }
                        }
                        _ => {}
                    }
                }
            }
        }

        let should_quit = if shutting_down.load(Ordering::SeqCst) {
            active_hwnds.is_empty() && launching.is_empty()
        } else {
            active_hwnds.is_empty()
                && launching.is_empty()
                && empty_since.is_some_and(|t| t.elapsed() >= IDLE_EXIT_GRACE)
        };
        if should_quit {
            let _ = save_shared_open_widgets(&SharedOpenWidgetsStore {
                host_pid: 0,
                updated_ms: unix_time_ms(),
                open_ids: Vec::new(),
            });
            broadcast_widgets_changed();
            HOST_HWND_RAW.store(0, Ordering::SeqCst);
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            break;
        }

        let got = unsafe { GetMessageW(&mut msg, HWND::default(), 0, 0) };
        if got.0 <= 0 {
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    if let Ok(mut guard) = tx_slot.lock() {
        *guard = None;
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn only_open_and_toggle_can_spawn_among_lifecycle_verbs() {
    for verb in ["CLOSE", "CLOSE_ALL", "SHUTDOWN"] {
        assert!(!verb_allows_host_spawn(verb), "{verb}");
    }
    for verb in ["OPEN", "TOGGLE"] {
        assert!(verb_allows_host_spawn(verb), "{verb}");
    }
}
