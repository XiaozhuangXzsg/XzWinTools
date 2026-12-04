use tauri::{AppHandle, Window};

use crate::{
    contract::{ClipboardEntry, IslandSnapshot},
    state::{timestamp_ms, AppState, InnerState},
};

#[cfg(windows)]
const CF_UNICODETEXT: u32 = 13;

pub(crate) fn add_entry(
    app: &AppHandle,
    state: &AppState,
    text: String,
    source: String,
) -> IslandSnapshot {
    state.update_if_changed(app, |inner| record_entry(inner, text, source))
}

fn record_entry(inner: &mut InnerState, text: String, source_app: String) -> bool {
    let entries = &mut inner.snapshot.clipboard;
    if text.is_empty() || entries.first().is_some_and(|entry| entry.text == text) {
        return false;
    }
    if let Some(index) = entries.iter().position(|entry| entry.text == text) {
        let mut entry = entries.remove(index);
        entry.timestamp_ms = timestamp_ms();
        entry.source_app = source_app;
        entries.insert(0, entry);
    } else {
        let item = ClipboardEntry {
            id: inner.next_id("clip"),
            text,
            source_app,
            timestamp_ms: timestamp_ms(),
        };
        inner.snapshot.clipboard.insert(0, item);
    }
    inner.snapshot.clipboard.truncate(20);
    true
}

#[cfg(windows)]
pub(crate) fn start(app: AppHandle, state: AppState) {
    use std::{thread, time::Duration};
    use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;

    let mut last = unsafe { GetClipboardSequenceNumber() };
    thread::spawn(move || loop {
        thread::sleep(Duration::from_millis(600));
        let sequence = unsafe { GetClipboardSequenceNumber() };
        if sequence == 0 || sequence == last {
            continue;
        }
        if let Ok((sequence, text)) = read_text() {
            last = sequence;
            if let Some(text) = text {
                add_entry(&app, &state, text, "Windows Clipboard".into());
            }
        }
    });
}

#[cfg(windows)]
fn read_text() -> windows::core::Result<(u32, Option<String>)> {
    use windows::Win32::{
        Foundation::{HGLOBAL, HWND},
        System::{
            DataExchange::{
                CloseClipboard, GetClipboardData, GetClipboardSequenceNumber,
                IsClipboardFormatAvailable, OpenClipboard,
            },
            Memory::{GlobalLock, GlobalSize, GlobalUnlock},
        },
    };

    // Clipboard-owned memory is valid only while we have the clipboard open.
    unsafe {
        OpenClipboard(HWND::default())?;
        let result = (|| {
            let text = if IsClipboardFormatAvailable(CF_UNICODETEXT).is_ok() {
                let memory = HGLOBAL(GetClipboardData(CF_UNICODETEXT)?.0);
                let units = GlobalSize(memory) / std::mem::size_of::<u16>();
                if units == 0 || units > 524_288 {
                    None
                } else {
                    let ptr = GlobalLock(memory).cast::<u16>();
                    if ptr.is_null() {
                        return Err(windows::core::Error::from_win32());
                    }
                    let units = std::slice::from_raw_parts(ptr, units);
                    let len = units
                        .iter()
                        .position(|&unit| unit == 0)
                        .unwrap_or(units.len());
                    let text = String::from_utf16_lossy(&units[..len]);
                    let _ = GlobalUnlock(memory);
                    Some(text)
                }
            } else {
                None
            };
            Ok((GetClipboardSequenceNumber(), text))
        })();
        let _ = CloseClipboard();
        result
    }
}

#[cfg(windows)]
pub(crate) fn write_text(window: &Window, text: &str) -> Result<(), String> {
    use std::{iter, mem, ptr};
    use windows::Win32::{
        Foundation::{GlobalFree, HANDLE, HWND},
        System::{
            DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
            Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE},
        },
    };

    let hwnd = window.hwnd().map_err(|error| error.to_string())?;
    let text: Vec<_> = text.encode_utf16().chain(iter::once(0)).collect();

    // The clipboard takes ownership of the moveable allocation only on success.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, mem::size_of_val(text.as_slice()))
            .map_err(|error| error.to_string())?;
        let buffer = GlobalLock(memory).cast::<u16>();
        if buffer.is_null() {
            let error = windows::core::Error::from_win32();
            let _ = GlobalFree(memory);
            return Err(error.to_string());
        }

        ptr::copy_nonoverlapping(text.as_ptr(), buffer, text.len());
        // GlobalUnlock returns zero when the final lock is released.
        let _ = GlobalUnlock(memory);

        let write = OpenClipboard(HWND(hwnd.0 as _)).and_then(|()| {
            let result =
                EmptyClipboard().and_then(|()| SetClipboardData(CF_UNICODETEXT, HANDLE(memory.0)));
            let _ = CloseClipboard();
            result
        });
        if write.is_err() {
            let _ = GlobalFree(memory);
        }
        write.map(|_| ()).map_err(|error| error.to_string())
    }
}

#[cfg(not(windows))]
pub(crate) fn write_text(_window: &Window, _text: &str) -> Result<(), String> {
    Err("Clipboard writes are supported on Windows.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_promotes_duplicates_and_keeps_only_twenty_entries() {
        let mut state = InnerState::default();
        for i in 0..25 {
            assert!(record_entry(&mut state, i.to_string(), "Test".into()));
        }
        assert_eq!(state.snapshot.clipboard.len(), 20);
        let original_id = state.snapshot.clipboard.last().unwrap().id.clone();
        assert!(record_entry(&mut state, "5".into(), "Test".into()));
        assert_eq!(state.snapshot.clipboard[0].id, original_id);
        assert!(!record_entry(&mut state, "5".into(), "Test".into()));
        assert_eq!(state.snapshot.clipboard.len(), 20);
    }
}
