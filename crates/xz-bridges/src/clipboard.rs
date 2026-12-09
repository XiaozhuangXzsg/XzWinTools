use crate::SharedRuntime;

pub fn start_clipboard_worker(runtime: SharedRuntime) {
    #[cfg(windows)]
    native::start(runtime);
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
                CreateWindowExW, DestroyWindow, GetWindowTextW, HWND_MESSAGE, WINDOW_EX_STYLE,
                WS_POPUP,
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
        thread::spawn(move || {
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
                            let Ok(mut snapshot) = runtime.lock() else {
                                return;
                            };
                            if changed
                                && snapshot.config.toolbox.enable_otp_detect
                                && snapshot
                                    .clipboard
                                    .first()
                                    .is_none_or(|entry| entry.text != text)
                            {
                                if let Some(code) = xz_core::detect_otp_code(&text) {
                                    snapshot.hud = Some(xz_core::TransientHud {
                                        kind: xz_core::HudKind::Otp,
                                        value: 1.0,
                                        label: "验证码".into(),
                                        detail: code,
                                        expires_at_ms: now + 5000,
                                        total_duration_ms: 5000,
                                        verify_url: None,
                                    });
                                }
                            }
                            record(&mut snapshot.clipboard, text, source, sequence, now);
                        }
                    }
                }
                drop(runtime);
                thread::sleep(Duration::from_millis(500));
            }
        });
    }

    fn read() -> Result<(u32, Option<(String, String)>)> {
        let _clipboard = Clipboard::open(HWND::default())?;
        unsafe {
            let read_text = || -> Result<Option<(String, String)>> {
                if IsClipboardFormatAvailable(CF_UNICODETEXT).is_err() {
                    return Ok(None);
                }
                let handle = HGLOBAL(GetClipboardData(CF_UNICODETEXT)?.0);
                let units = GlobalSize(handle) / size_of::<u16>();
                if !(1..=MAX_UNITS).contains(&units) {
                    return Ok(None);
                }
                let buffer = GlobalLock(handle).cast::<u16>();
                if buffer.is_null() {
                    return Err(Error::from_win32());
                }
                let units = std::slice::from_raw_parts(buffer, units);
                let text = units
                    .iter()
                    .position(|&unit| unit == 0)
                    .map(|end| String::from_utf16_lossy(&units[..end]));
                let _ = GlobalUnlock(handle);
                let mut title = [0; 160];
                let len = GetClipboardOwner().map_or(0, |owner| GetWindowTextW(owner, &mut title));
                let source = if len > 0 {
                    String::from_utf16_lossy(&title[..len as usize])
                } else {
                    "Windows Clipboard".into()
                };
                Ok(text.map(|text| (text, source)))
            };
            let item = read_text()?;
            Ok((GetClipboardSequenceNumber(), item))
        }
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
                    let _clipboard = Clipboard::open(owner)?;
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
