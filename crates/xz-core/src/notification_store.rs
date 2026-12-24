//! Cross-process persistent notification queue (`data/notifications.toml`).
//! Shared between the Dynamic Island main process and standalone floating Notification / Smart Stack widgets.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{
    app_data_dir, load_store_at, load_store_unlocked_at, migrate_legacy_appdata_if_needed,
    save_store_unlocked_at, NotificationChannel, NotificationDetails, NotificationEntry,
    NotificationItem,
};

pub const SHARED_NOTIFICATIONS_LIMIT: usize = 60;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct SharedNotificationRecord {
    pub id: String,
    pub app_name: String,
    /// Original OS / Phone Link / bridge source hint used by the smart app launcher.
    pub raw_source: String,
    pub title: String,
    pub body: String,
    pub timestamp_ms: u64,
    pub read: bool,
    pub otp_code: Option<String>,
    pub verify_url: Option<String>,
    pub channel: NotificationChannel,
    pub from_phone_link: bool,
}

impl SharedNotificationRecord {
    pub fn to_entry_and_details(&self) -> (NotificationEntry, NotificationDetails) {
        (
            NotificationEntry {
                id: self.id.clone(),
                app_name: self.app_name.clone(),
                title: self.title.clone(),
                body: self.body.clone(),
                timestamp_ms: self.timestamp_ms,
                read: self.read,
            },
            NotificationDetails {
                otp_code: self.otp_code.clone(),
                verify_url: self.verify_url.clone(),
                channel: self.channel,
                raw_source: self.raw_source.clone(),
                from_phone_link: self.from_phone_link,
            },
        )
    }

    pub fn from_item(item: &NotificationItem) -> Self {
        Self {
            id: item.entry.id.clone(),
            app_name: item.entry.app_name.clone(),
            raw_source: item.raw_source.clone(),
            title: item.entry.title.clone(),
            body: item.entry.body.clone(),
            timestamp_ms: item.entry.timestamp_ms,
            read: item.entry.read,
            otp_code: item.otp_code.clone(),
            verify_url: item.verify_url.clone(),
            channel: item.channel,
            from_phone_link: item.from_phone_link,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct SharedNotificationStore {
    pub revision: u64,
    pub items: Vec<SharedNotificationRecord>,
}

pub fn notifications_store_path() -> PathBuf {
    app_data_dir().join("notifications.toml")
}

pub fn load_shared_notifications() -> SharedNotificationStore {
    migrate_legacy_appdata_if_needed();
    load_shared_notifications_at(&notifications_store_path())
}

pub fn load_shared_notifications_at(path: &std::path::Path) -> SharedNotificationStore {
    load_store_at(path)
}

pub fn save_shared_notifications(store: &SharedNotificationStore) -> Result<(), String> {
    migrate_legacy_appdata_if_needed();
    save_shared_notifications_at(&notifications_store_path(), store)
}

pub fn save_shared_notifications_at(
    path: &std::path::Path,
    store: &SharedNotificationStore,
) -> Result<(), String> {
    let _lock = crate::lock_store_file(path)?;
    save_store_unlocked_at(path, store)
}

pub fn mutate_shared_notifications_at(
    path: &std::path::Path,
    mutator: impl FnOnce(&mut SharedNotificationStore) -> bool,
) -> Result<SharedNotificationStore, String> {
    let _lock = crate::lock_store_file(path)?;
    let mut store: SharedNotificationStore = load_store_unlocked_at(path);
    if mutator(&mut store) {
        store.revision = store.revision.wrapping_add(1).max(1);
        if store.items.len() > SHARED_NOTIFICATIONS_LIMIT {
            store.items.truncate(SHARED_NOTIFICATIONS_LIMIT);
        }
        save_store_unlocked_at(path, &store)?;
    }
    Ok(store)
}

pub fn mark_shared_notification_read(id: &str) -> Result<SharedNotificationStore, String> {
    migrate_legacy_appdata_if_needed();
    mutate_shared_notifications_at(&notifications_store_path(), |store| {
        let mut changed = false;
        for item in &mut store.items {
            if item.id == id && !item.read {
                item.read = true;
                changed = true;
            }
        }
        changed
    })
}

pub fn remove_shared_notification(id: &str) -> Result<SharedNotificationStore, String> {
    migrate_legacy_appdata_if_needed();
    mutate_shared_notifications_at(&notifications_store_path(), |store| {
        let before = store.items.len();
        store.items.retain(|item| item.id != id);
        store.items.len() != before
    })
}

pub fn clear_shared_notifications() -> Result<SharedNotificationStore, String> {
    migrate_legacy_appdata_if_needed();
    mutate_shared_notifications_at(&notifications_store_path(), |store| {
        if store.items.is_empty() {
            false
        } else {
            store.items.clear();
            true
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_notification_store_roundtrips_and_mutates_atomically() {
        let dir = std::env::temp_dir().join(format!(
            "xzisland-notif-store-test-{}",
            crate::unix_time_ms()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("notifications.toml");

        let rec = SharedNotificationRecord {
            id: "n-1".into(),
            app_name: "QQ".into(),
            raw_source: "Microsoft.YourPhone_8wekyb3d8bbwe!App".into(),
            title: "26兰大使者母校行一群".into(),
            body: "15号好像".into(),
            timestamp_ms: 1_700_000_000_000,
            read: false,
            otp_code: None,
            verify_url: None,
            channel: NotificationChannel::SystemToast,
            from_phone_link: true,
        };
        let saved = mutate_shared_notifications_at(&path, |store| {
            store.items.insert(0, rec.clone());
            true
        })
        .unwrap();
        assert_eq!(saved.revision, 1);
        assert_eq!(saved.items.len(), 1);

        let loaded = load_shared_notifications_at(&path);
        assert_eq!(loaded, saved);

        let after_read = mutate_shared_notifications_at(&path, |store| {
            store.items[0].read = true;
            true
        })
        .unwrap();
        assert!(after_read.items[0].read);
        assert_eq!(after_read.revision, 2);

        let after_remove = mutate_shared_notifications_at(&path, |store| {
            store.items.retain(|r| r.id != "n-1");
            true
        })
        .unwrap();
        assert!(after_remove.items.is_empty());

        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(&dir);
    }
}
