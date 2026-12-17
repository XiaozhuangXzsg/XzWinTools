//! Cross-process persistent data stores for macOS 27 desktop widgets
//! (`data/countdowns.toml`, `data/sticky_notes.toml`, `data/clipboard_shared.toml`).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{
    app_data_dir, load_store_at, migrate_legacy_appdata_if_needed, save_store_at, AiChatMessage,
    BrowserCcSnapshot, ClipboardEntry,
};

pub const COUNTDOWNS_LIMIT: usize = 32;
pub const SHARED_CLIPBOARD_LIMIT: usize = 30;
pub const PINNED_CLIPBOARD_LIMIT: usize = 16;

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct CountdownEvent {
    pub id: String,
    pub title: String,
    /// Target date in `"YYYY-MM-DD"` format.
    pub target_date: String,
    /// Accent color in hex (e.g. `0xEF4444`, `0x1677FF`, `0xF59E0B`, `0x10B981`).
    pub accent_hex: u32,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct CountdownStore {
    pub events: Vec<CountdownEvent>,
}

pub fn countdowns_path() -> PathBuf {
    app_data_dir().join("countdowns.toml")
}

pub fn load_countdowns() -> Vec<CountdownEvent> {
    migrate_legacy_appdata_if_needed();
    load_countdowns_at(&countdowns_path())
}

pub fn load_countdowns_at(path: &Path) -> Vec<CountdownEvent> {
    let mut store: CountdownStore = load_store_at(path);
    store.events.retain(|e| {
        !e.title.trim().is_empty()
            && e.target_date.len() == 10
            && e.target_date.as_bytes()[4] == b'-'
            && e.target_date.as_bytes()[7] == b'-'
    });
    store.events.truncate(COUNTDOWNS_LIMIT);
    store.events
}

pub fn save_countdowns(events: &[CountdownEvent]) -> Result<(), String> {
    migrate_legacy_appdata_if_needed();
    save_countdowns_at(&countdowns_path(), events)
}

pub fn save_countdowns_at(path: &Path, events: &[CountdownEvent]) -> Result<(), String> {
    let mut list = events.to_vec();
    list.truncate(COUNTDOWNS_LIMIT);
    save_store_at(path, &CountdownStore { events: list })
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct StickyNoteDoc {
    pub id: String,
    pub title: String,
    pub content: String,
    pub color_idx: u8,
    pub updated_ms: u64,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct StickyNotesStore {
    pub notes: Vec<StickyNoteDoc>,
}

pub fn sticky_notes_path() -> PathBuf {
    app_data_dir().join("sticky_notes.toml")
}

pub fn load_sticky_notes() -> Vec<StickyNoteDoc> {
    migrate_legacy_appdata_if_needed();
    load_sticky_notes_at(&sticky_notes_path())
}

pub fn load_sticky_notes_at(path: &Path) -> Vec<StickyNoteDoc> {
    let store: StickyNotesStore = load_store_at(path);
    store.notes
}

pub fn save_sticky_notes(notes: &[StickyNoteDoc]) -> Result<(), String> {
    migrate_legacy_appdata_if_needed();
    save_sticky_notes_at(&sticky_notes_path(), notes)
}

pub fn save_sticky_notes_at(path: &Path, notes: &[StickyNoteDoc]) -> Result<(), String> {
    save_store_at(
        path,
        &StickyNotesStore {
            notes: notes.to_vec(),
        },
    )
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct SharedClipboardStore {
    pub revision: u64,
    pub entries: Vec<ClipboardEntry>,
    pub pinned: Vec<ClipboardEntry>,
}

pub fn shared_clipboard_path() -> PathBuf {
    app_data_dir().join("clipboard_shared.toml")
}

pub fn load_shared_clipboard() -> SharedClipboardStore {
    migrate_legacy_appdata_if_needed();
    load_shared_clipboard_at(&shared_clipboard_path())
}

pub fn load_shared_clipboard_at(path: &Path) -> SharedClipboardStore {
    let mut store: SharedClipboardStore = load_store_at(path);
    store.entries.truncate(SHARED_CLIPBOARD_LIMIT);
    store.pinned.truncate(PINNED_CLIPBOARD_LIMIT);
    store
}

pub fn save_shared_clipboard(store: &SharedClipboardStore) -> Result<(), String> {
    migrate_legacy_appdata_if_needed();
    save_shared_clipboard_at(&shared_clipboard_path(), store)
}

pub fn save_shared_clipboard_at(path: &Path, store: &SharedClipboardStore) -> Result<(), String> {
    let mut bounded = store.clone();
    bounded.entries.truncate(SHARED_CLIPBOARD_LIMIT);
    bounded.pinned.truncate(PINNED_CLIPBOARD_LIMIT);
    save_store_at(path, &bounded)
}

pub const AI_CHAT_LIMIT: usize = 60;

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct SharedAiChatStore {
    pub revision: u64,
    pub messages: Vec<AiChatMessage>,
}

pub fn shared_ai_chat_path() -> PathBuf {
    app_data_dir().join("ai_chat.toml")
}

pub fn load_shared_ai_chat() -> SharedAiChatStore {
    migrate_legacy_appdata_if_needed();
    let mut store: SharedAiChatStore = load_store_at(&shared_ai_chat_path());
    if store.messages.len() > AI_CHAT_LIMIT {
        let start = store.messages.len() - AI_CHAT_LIMIT;
        store.messages.drain(..start);
    }
    store
}

pub fn save_shared_ai_chat(store: &SharedAiChatStore) -> Result<(), String> {
    migrate_legacy_appdata_if_needed();
    let mut bounded = store.clone();
    if bounded.messages.len() > AI_CHAT_LIMIT {
        let start = bounded.messages.len() - AI_CHAT_LIMIT;
        bounded.messages.drain(..start);
    }
    save_store_at(&shared_ai_chat_path(), &bounded)
}

pub fn shared_browser_cc_path() -> PathBuf {
    app_data_dir().join("browser_cc.toml")
}

pub fn load_shared_browser_cc() -> BrowserCcSnapshot {
    migrate_legacy_appdata_if_needed();
    load_store_at(&shared_browser_cc_path())
}

pub fn save_shared_browser_cc(cc: &BrowserCcSnapshot) -> Result<(), String> {
    migrate_legacy_appdata_if_needed();
    save_store_at(&shared_browser_cc_path(), cc)
}

/// Cross-process pairing window marker shared between Settings (`--settings`) and the main
/// island's local CC HTTP bridge (`127.0.0.1:37925`).
pub fn cc_pair_window_path() -> PathBuf {
    app_data_dir().join("cc_pair_window.txt")
}

pub fn cc_pair_window_remaining_secs_at(path: &Path) -> u64 {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return 0;
    };
    let Ok(until_ms) = raw.trim().parse::<u64>() else {
        return 0;
    };
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
    until_ms.saturating_sub(now_ms).div_ceil(1000)
}

pub fn cc_pair_window_remaining_secs() -> u64 {
    migrate_legacy_appdata_if_needed();
    cc_pair_window_remaining_secs_at(&cc_pair_window_path())
}

pub fn open_cc_pair_window_at(path: &Path, duration_secs: u64) -> Result<u64, String> {
    let clamped = duration_secs.clamp(10, 300);
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
    let until_ms = now_ms.saturating_add(clamped.saturating_mul(1000));
    crate::atomic_write_bytes(path, until_ms.to_string().as_bytes())?;
    Ok(clamped)
}

pub fn open_cc_pair_window(duration_secs: u64) -> Result<u64, String> {
    migrate_legacy_appdata_if_needed();
    open_cc_pair_window_at(&cc_pair_window_path(), duration_secs)
}

/// Locates the bundled `browser-companion` extension directory across installed, portable,
/// and dev workspace layouts.
pub fn browser_companion_dir() -> PathBuf {
    let runtime_candidate = crate::app_root_dir().join("browser-companion");
    if runtime_candidate.join("manifest.json").is_file() {
        return runtime_candidate;
    }
    if let Ok(exe) = std::env::current_exe() {
        for ancestor in exe.ancestors() {
            let bundled = ancestor.join("browser-companion");
            if bundled.join("manifest.json").is_file() {
                return bundled;
            }
            let dev = ancestor.join("packaging").join("browser-companion");
            if dev.join("manifest.json").is_file() {
                return dev;
            }
        }
    }
    let cwd_dev = PathBuf::from("packaging").join("browser-companion");
    if cwd_dev.join("manifest.json").is_file() {
        return cwd_dev;
    }
    runtime_candidate
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct SharedOpenWidgetsStore {
    pub host_pid: u32,
    pub updated_ms: u64,
    pub open_ids: Vec<String>,
}

pub fn shared_open_widgets_path() -> PathBuf {
    app_data_dir().join("open_widgets.toml")
}

pub fn load_shared_open_widgets() -> SharedOpenWidgetsStore {
    migrate_legacy_appdata_if_needed();
    load_store_at(&shared_open_widgets_path())
}

pub fn save_shared_open_widgets(store: &SharedOpenWidgetsStore) -> Result<(), String> {
    migrate_legacy_appdata_if_needed();
    save_store_at(&shared_open_widgets_path(), store)
}

/// Computes signed days from `(from_y, from_m, from_d)` to `"YYYY-MM-DD"`.
/// Positive means future target date; 0 means today; negative means days elapsed since target date.
pub fn days_until_ymd(from_y: i32, from_m: u8, from_d: u8, target_ymd: &str) -> Option<i64> {
    let mut parts = target_ymd.trim().split('-');
    let ty: i32 = parts.next()?.parse().ok()?;
    let tm: u8 = parts.next()?.parse().ok()?;
    let td: u8 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&tm) || !(1..=31).contains(&td) {
        return None;
    }
    Some(civil_days(ty, tm, td) - civil_days(from_y, from_m, from_d))
}

fn civil_days(year: i32, month: u8, day: u8) -> i64 {
    let y = i64::from(year) - i64::from(month <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = i64::from(month);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn countdown_days_math_and_toml_roundtrip() {
        assert_eq!(days_until_ymd(2026, 12, 11, "2026-12-11"), Some(0));
        assert_eq!(days_until_ymd(2026, 12, 11, "2026-12-25"), Some(14));
        assert_eq!(days_until_ymd(2026, 12, 11, "2027-01-01"), Some(21));
        assert_eq!(days_until_ymd(2026, 12, 11, "2026-12-01"), Some(-10));
        assert_eq!(days_until_ymd(2026, 12, 11, "invalid"), None);

        let dir = std::env::temp_dir().join(format!("xz-widget-data-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let cd_path = dir.join("countdowns.toml");
        let events = vec![CountdownEvent {
            id: "ev-1".into(),
            title: "新年倒计时".into(),
            target_date: "2027-01-01".into(),
            accent_hex: 0xEF4444,
        }];
        save_countdowns_at(&cd_path, &events).unwrap();
        assert_eq!(load_countdowns_at(&cd_path), events);

        let sn_path = dir.join("sticky.toml");
        let notes = vec![StickyNoteDoc {
            id: "default".into(),
            title: "随手记".into(),
            content: "记得推送 v6.3.0".into(),
            color_idx: 2,
            updated_ms: 12345,
        }];
        save_sticky_notes_at(&sn_path, &notes).unwrap();
        assert_eq!(load_sticky_notes_at(&sn_path), notes);

        let cb_path = dir.join("cb.toml");
        let store = SharedClipboardStore {
            revision: 3,
            entries: vec![ClipboardEntry {
                id: "c1".into(),
                text: "hello".into(),
                source_app: "App".into(),
                timestamp_ms: 99,
            }],
            pinned: vec![],
        };
        save_shared_clipboard_at(&cb_path, &store).unwrap();
        assert_eq!(load_shared_clipboard_at(&cb_path), store);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
