use crate::SharedRuntime;
#[cfg(any(windows, test))]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(windows)]
static CLIPBOARD_WORKER_STARTED: AtomicBool = AtomicBool::new(false);

#[cfg(any(windows, test))]
fn claim_worker(started: &AtomicBool) -> bool {
    started
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
}

static CLIPBOARD_REV: AtomicU64 = AtomicU64::new(0);

#[cfg(windows)]
pub fn clipboard_changed_window_message() -> u32 {
    use std::sync::OnceLock;
    use windows::{core::w, Win32::UI::WindowsAndMessaging::RegisterWindowMessageW};

    static MSG: OnceLock<u32> = OnceLock::new();
    *MSG.get_or_init(|| unsafe { RegisterWindowMessageW(w!("XzIsland.ClipboardChanged")) })
}

#[cfg(not(windows))]
pub fn clipboard_changed_window_message() -> u32 {
    0
}

pub fn broadcast_clipboard_changed() {
    #[cfg(windows)]
    {
        use windows::Win32::{
            Foundation::{LPARAM, WPARAM},
            UI::WindowsAndMessaging::{PostMessageW, HWND_BROADCAST},
        };
        let msg = clipboard_changed_window_message();
        if msg != 0 {
            let _ = unsafe { PostMessageW(HWND_BROADCAST, msg, WPARAM(0), LPARAM(0)) };
        }
    }
}

fn mutate_shared_clipboard(
    mutator: impl FnOnce(&mut xz_core::SharedClipboardStore),
) -> xz_core::SharedClipboardStore {
    let lock_path = xz_core::app_data_dir().join("clipboard_shared.toml");
    let _lock = xz_core::lock_store_file(&lock_path).ok();
    let mut store = xz_core::load_shared_clipboard();
    mutator(&mut store);
    let next_rev = store
        .revision
        .max(CLIPBOARD_REV.load(Ordering::Relaxed))
        .saturating_add(1)
        .max(1);
    CLIPBOARD_REV.store(next_rev, Ordering::Relaxed);
    store.revision = next_rev;
    let _ = xz_core::save_shared_clipboard(&store);
    store
}

pub fn sync_clipboard_entries_to_shared(entries: &[xz_core::ClipboardEntry]) {
    let _ = mutate_shared_clipboard(|store| {
        store.entries = entries.to_vec();
    });
    broadcast_clipboard_changed();
}

pub fn toggle_pin_shared_clipboard(id: &str) -> xz_core::SharedClipboardStore {
    let store = mutate_shared_clipboard(|store| {
        if let Some(pos) = store.pinned.iter().position(|e| e.id == id) {
            store.pinned.remove(pos);
        } else if let Some(entry) = store.entries.iter().find(|e| e.id == id).cloned() {
            store.pinned.insert(0, entry);
            store.pinned.truncate(xz_core::PINNED_CLIPBOARD_LIMIT);
        }
    });
    broadcast_clipboard_changed();
    store
}

pub fn clear_shared_clipboard_entries() -> xz_core::SharedClipboardStore {
    let store = mutate_shared_clipboard(|store| {
        store.entries.clear();
    });
    broadcast_clipboard_changed();
    store
}

pub fn start_clipboard_worker(runtime: SharedRuntime) {
    #[cfg(windows)]
    if claim_worker(&CLIPBOARD_WORKER_STARTED) {
        native::start(runtime);
    }
    #[cfg(not(windows))]
    drop(runtime);
}

pub fn write_clipboard_text(text: impl AsRef<str>) -> Result<(), String> {
    #[cfg(windows)]
    return native::write(text.as_ref());
    #[cfg(not(windows))]
    {
        let _ = text;
        Err("Clipboard writes require Windows".into())
    }
}

#[cfg(any(windows, test))]
fn record(
    entries: &mut Vec<xz_core::ClipboardEntry>,
    text: String,
    source_app: String,
    sequence: u32,
    timestamp_ms: u64,
) {
    if text.is_empty() || entries.first().is_some_and(|entry| entry.text == text) {
        return;
    }
    let id = entries
        .iter()
        .position(|entry| entry.text == text)
        .map_or_else(
            || {
                use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
                let mut bytes = [0; 12];
                bytes[..8].copy_from_slice(&timestamp_ms.to_be_bytes());
                bytes[8..].copy_from_slice(&sequence.to_be_bytes());
                URL_SAFE_NO_PAD.encode(bytes)
            },
            |index| entries.remove(index).id,
        );
    entries.insert(
        0,
        xz_core::ClipboardEntry {
            id,
            text,
            source_app,
            timestamp_ms,
        },
    );
    entries.truncate(20);
}

#[cfg(windows)]
mod native {
    use super::*;
    use std::{mem, ptr, sync::Arc, thread, time::Duration};
    use windows::{
        core::{w, Error, Result},
        Win32::{
            Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND},
            System::{
                DataExchange::{
                    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardOwner,
                    GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard,
                    SetClipboardData,
                },
                Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE},
            },
            UI::WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WS_POPUP,
            },
        },
    };

    const CF_UNICODETEXT: u32 = 13;
    const MAX_UNITS: usize = 524_288;

    struct Clipboard;
    impl Clipboard {
        fn open(hwnd: HWND) -> Result<Self> {
            unsafe { OpenClipboard(hwnd)? };
            Ok(Self)
        }
    }
    impl Drop for Clipboard {
        fn drop(&mut self) {
            let _ = unsafe { CloseClipboard() };
        }
    }

    pub(super) fn start(runtime: SharedRuntime) {
        let runtime = Arc::downgrade(&runtime);
        struct WorkerGuard;
        impl Drop for WorkerGuard {
            fn drop(&mut self) {
                CLIPBOARD_WORKER_STARTED.store(false, Ordering::Release);
            }
        }
        let guard = WorkerGuard;
        thread::spawn(move || {
            let _guard = guard;
            let mut previous = 0;
            loop {
                let Some(runtime) = runtime.upgrade() else {
                    return;
                };
                let sequence = unsafe { GetClipboardSequenceNumber() };
                if sequence != 0 && sequence != previous {
                    if let Ok((sequence, item)) = read() {
                        let changed = previous != 0 && sequence != previous;
                        previous = sequence;
                        if let Some((text, source)) = item {
                            let now = xz_core::unix_time_ms();
                            let disk_store = xz_core::load_shared_clipboard();
                            let last_seen_rev = CLIPBOARD_REV.load(Ordering::Relaxed);
                            let externally_cleared = disk_store.revision > last_seen_rev
                                && disk_store.entries.is_empty();
                            if disk_store.revision > last_seen_rev {
                                CLIPBOARD_REV.fetch_max(disk_store.revision, Ordering::Relaxed);
                            }
                            let Ok(mut snapshot) = runtime.lock() else {
                                return;
                            };
                            if externally_cleared {
                                snapshot.clipboard.clear();
                            }
                            if changed
                                && snapshot.config.toolbox.enable_otp_detect
                                && snapshot
                                    .clipboard
                                    .first()
                                    .is_none_or(|entry| entry.text != text)
                            {
                                if let Some(code) = xz_core::detect_otp_code(&text) {
                                    let lang = xz_core::UiLang::from_code(
                                        &snapshot.config.general.language,
                                    );
                                    snapshot.hud = Some(xz_core::TransientHud {
                                        kind: xz_core::HudKind::Otp,
                                        value: 1.0,
                                        label: xz_core::tr(lang, "验证码", "Code").into(),
                                        detail: code,
                                        expires_at_ms: now + 5000,
                                        total_duration_ms: 5000,
                                        verify_url: None,
                                        notice_id: None,
                                        app_name: "Clipboard".into(),
                                    });
                                }
                            }
                            record(&mut snapshot.clipboard, text, source, sequence, now);
                            let cloned = snapshot.clipboard.clone();
                            drop(snapshot);
                            sync_clipboard_entries_to_shared(&cloned);
                        }
                    }
                }
                drop(runtime);
                thread::sleep(Duration::from_millis(500));
            }
        });
    }

    fn read() -> Result<(u32, Option<(String, String)>)> {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            SendMessageTimeoutW, SMTO_ABORTIFHUNG, WM_GETTEXT,
        };

        let (seq, text, owner) = {
            let _clipboard = Clipboard::open(HWND::default())?;
            unsafe {
                let text = if IsClipboardFormatAvailable(CF_UNICODETEXT).is_err() {
                    None
                } else {
                    let handle = HGLOBAL(GetClipboardData(CF_UNICODETEXT)?.0);
                    let units = GlobalSize(handle) / size_of::<u16>();
                    if !(1..=MAX_UNITS).contains(&units) {
                        None
                    } else {
                        let buffer = GlobalLock(handle).cast::<u16>();
                        if buffer.is_null() {
                            return Err(Error::from_win32());
                        }
                        let slice = std::slice::from_raw_parts(buffer, units);
                        let extracted = slice
                            .iter()
                            .position(|&unit| unit == 0)
                            .map(|end| String::from_utf16_lossy(&slice[..end]));
                        let _ = GlobalUnlock(handle);
                        extracted
                    }
                };
                let owner = GetClipboardOwner().ok();
                (GetClipboardSequenceNumber(), text, owner)
            }
        };
        // Query owner window title ONLY after releasing the global OpenClipboard lock, with a
        // bounded timeout so a hung source app can never freeze system-wide copy/paste.
        let item = text.map(|text| {
            let mut title = [0u16; 160];
            let mut copied = 0usize;
            if let Some(owner) = owner {
                let ok = unsafe {
                    SendMessageTimeoutW(
                        owner,
                        WM_GETTEXT,
                        WPARAM(title.len()),
                        LPARAM(title.as_mut_ptr() as isize),
                        SMTO_ABORTIFHUNG,
                        100,
                        Some(&mut copied),
                    )
                };
                if ok.0 == 0 {
                    copied = 0;
                }
            }
            let len = copied.min(title.len());
            let source = if len > 0 {
                String::from_utf16_lossy(&title[..len])
            } else {
                "Windows Clipboard".into()
            };
            (text, source)
        });
        Ok((seq, item))
    }

    pub(super) fn write(text: &str) -> std::result::Result<(), String> {
        if text.contains('\0') {
            return Err("Clipboard text contains a NUL character".into());
        }
        let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
        let write = || -> Result<()> {
            unsafe {
                // EmptyClipboard requires a real owner for subsequent SetClipboardData.
                let owner = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("STATIC"),
                    w!(""),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
                    None,
                    None,
                    None,
                )?;
                let result = (|| {
                    let mut clipboard = None;
                    let mut last_err = None;
                    for attempt in 0..4u32 {
                        match Clipboard::open(owner) {
                            Ok(guard) => {
                                clipboard = Some(guard);
                                break;
                            }
                            Err(err) => {
                                last_err = Some(err);
                                if attempt < 3 {
                                    thread::sleep(Duration::from_millis(15));
                                }
                            }
                        }
                    }
                    let _clipboard = match clipboard {
                        Some(guard) => guard,
                        None => return Err(last_err.unwrap_or_else(Error::from_win32)),
                    };
                    let memory = GlobalAlloc(GMEM_MOVEABLE, mem::size_of_val(units.as_slice()))?;
                    let buffer = GlobalLock(memory).cast::<u16>();
                    let result = if buffer.is_null() {
                        Err(Error::from_win32())
                    } else {
                        ptr::copy_nonoverlapping(units.as_ptr(), buffer, units.len());
                        let _ = GlobalUnlock(memory);
                        EmptyClipboard()
                            .and_then(|()| SetClipboardData(CF_UNICODETEXT, HANDLE(memory.0)))
                            .map(|_| ())
                    };
                    if result.is_err() {
                        let _ = GlobalFree(memory);
                    }
                    result
                })();
                let _ = DestroyWindow(owner);
                result
            }
        };
        write().map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_worker_can_claim_startup() {
        let started = AtomicBool::new(false);
        assert!(claim_worker(&started));
        assert!(!claim_worker(&started));
        started.store(false, Ordering::Release);
        assert!(claim_worker(&started));
    }

    #[test]
    fn bounds_history_and_promotes_existing_entries() {
        let mut entries = Vec::new();
        for n in 0..25 {
            record(&mut entries, n.to_string(), "first".into(), n, 0);
        }
        assert_eq!(entries.len(), 20);
        assert_eq!(entries.last().unwrap().text, "5");
        let id = entries.last().unwrap().id.clone();
        record(&mut entries, "5".into(), "second".into(), 25, 10);
        record(&mut entries, "5".into(), "ignored".into(), 26, 11);
        record(&mut entries, String::new(), "ignored".into(), 27, 12);
        assert_eq!(entries.len(), 20);
        assert_eq!(entries[0].id, id);
        assert_eq!(entries[0].source_app, "second");
        assert_eq!(entries[0].timestamp_ms, 10);
    }
}
