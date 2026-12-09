use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, Weak,
    },
    thread,
    time::{Duration, Instant},
};

use xz_core::{
    otp_filter::{extract_notice, ExtractedNotice, NoticeSource},
    unix_time_ms, HudKind, NotificationChannel, NotificationDetails, NotificationEntry,
    RuntimeSnapshot, TransientHud,
};

use crate::{imap_mail, lan_sms, relay_sms, secrets, SharedRuntime};

type RuntimeRef = Weak<Mutex<RuntimeSnapshot>>;
type Wake = Arc<dyn Fn() + Send + Sync>;

pub fn probe_notifications(_runtime: SharedRuntime) {
    #[cfg(windows)]
    {
        use windows::{
            core::PWSTR,
            Win32::{
                Foundation::ERROR_INSUFFICIENT_BUFFER,
                Storage::Packaging::Appx::GetCurrentPackageFullName,
            },
            UI::Notifications::Management::UserNotificationListener,
        };
        let mut length = 0;
        if unsafe { GetCurrentPackageFullName(&mut length, PWSTR::null()) }
            != ERROR_INSUFFICIENT_BUFFER
        {
            return;
        }
        if let Ok(_apartment) = crate::Apartment::enter() {
            let _ =
                UserNotificationListener::Current().and_then(|listener| listener.GetAccessStatus());
        }
    }
}

pub fn start_notification_hub(runtime: SharedRuntime, on_notify: Arc<dyn Fn() + Send + Sync>) {
    probe_notifications(runtime.clone());
    let runtime = Arc::downgrade(&runtime);
    lan_sms::start(runtime.clone(), on_notify.clone());
    #[cfg(windows)]
    crate::bt_sms::start(runtime.clone(), on_notify.clone());
    relay_sms::start(runtime.clone(), on_notify.clone());
    start_imap(runtime.clone(), on_notify.clone());
    #[cfg(windows)]
    start_windows_observers(runtime, on_notify);
}

/// Wake the event-driven renderer through the island's existing Win32 message queue.
pub fn wake_notification_render() {
    #[cfg(windows)]
    {
        use windows::{
            core::{w, PCWSTR},
            Win32::{
                Foundation::{LPARAM, WPARAM},
                UI::WindowsAndMessaging::{FindWindowW, PostMessageW, WM_NULL},
            },
        };
        if let Ok(hwnd) = unsafe { FindWindowW(w!("XzIsland.Native.Notch"), PCWSTR::null()) } {
            let _ = unsafe { PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0)) };
        }
    }
}

pub(crate) fn publish(
    runtime: &SharedRuntime,
    wake: &(dyn Fn() + Send + Sync),
    channel: NotificationChannel,
    app: &str,
    title: &str,
    notice: &ExtractedNotice,
) {
    const LIMIT: usize = 60;
    static COUNTER: AtomicU64 = AtomicU64::new(0);

    let now = unix_time_ms();
    let title: String = title.chars().take(256).collect();
    let body: String = notice.body.chars().take(4096).collect();
    let copy = {
        let Ok(mut s) = runtime.lock() else {
            return;
        };
        let cfg = &s.config.notifications;
        let enabled = match channel {
            NotificationChannel::LanSms => cfg.lan_sms_enabled,
            NotificationChannel::BtSms => cfg.bt_sms_enabled,
            NotificationChannel::RelaySms => cfg.relay_sms_enabled,
            NotificationChannel::ImapEmail => cfg.imap_enabled,
            NotificationChannel::SystemToast => cfg.enable_wpn_db,
            NotificationChannel::UiaPopup => cfg.enable_uia_chat,
            NotificationChannel::Internal => true,
        } && match notice.source {
            NoticeSource::Qq => cfg.enable_qq,
            NoticeSource::WeChat => cfg.enable_wechat,
            NoticeSource::Email if channel == NotificationChannel::SystemToast => {
                cfg.enable_email_toast
            }
            NoticeSource::PhoneLink | NoticeSource::PhoneSms
                if channel == NotificationChannel::SystemToast =>
            {
                cfg.enable_phone_link
            }
            _ => true,
        };
        if !enabled {
            return;
        }
        let duplicate = s
            .notifications
            .iter()
            .take_while(|item| now.saturating_sub(item.timestamp_ms) < 30_000)
            .any(|item| item.app_name == app && item.title == title && item.body == body);
        if duplicate {
            return;
        }
        let id = format!("notice-{now}-{}", COUNTER.fetch_add(1, Ordering::Relaxed));
        let copy = cfg.auto_copy_otp.then(|| notice.otp_code.clone()).flatten();
        Arc::make_mut(&mut s.system.notification_details).insert(
            id.clone(),
            NotificationDetails {
                otp_code: notice.otp_code.clone(),
                verify_url: notice.verify_url.clone(),
                channel,
            },
        );
        s.notifications.insert(
            0,
            NotificationEntry {
                id,
                app_name: app.to_owned(),
                title,
                body,
                timestamp_ms: now,
                read: false,
            },
        );
        if s.notifications.len() > LIMIT {
            let removed = s.notifications.split_off(LIMIT);
            let details = Arc::make_mut(&mut s.system.notification_details);
            for row in removed {
                details.remove(&row.id);
            }
        }
        if s.config.toolbox.enable_otp_detect {
            let hud = notice
                .otp_code
                .as_ref()
                .map(|code| ("验证码", code))
                .or_else(|| notice.verify_url.as_ref().map(|url| ("验证链接", url)));
            if let Some((label, detail)) = hud {
                const DURATION_MS: u64 = 20_000;
                s.hud = Some(TransientHud {
                    kind: HudKind::Otp,
                    label: label.into(),
                    detail: detail.clone(),
                    value: 1.0,
                    expires_at_ms: now.saturating_add(DURATION_MS),
                    total_duration_ms: DURATION_MS,
                    verify_url: notice.verify_url.clone(),
                });
            }
        }
        copy
    };
    if let Some(code) = copy {
        let _ = crate::clipboard::write_clipboard_text(code);
    }
    wake();
}

#[cfg(windows)]
fn start_windows_observers(runtime: RuntimeRef, wake: Wake) {
    use crate::{uia_notify::PopupObserver, wpn_db::WpnObserver};

    thread::spawn(move || {
        let mut popup = PopupObserver::default();
        let mut wpn = None;
        let mut due = Instant::now();
        while let Some(runtime) = runtime.upgrade() {
            let Ok(s) = runtime.lock() else {
                return;
            };
            let (read_db, read_popups) = (
                s.config.notifications.enable_wpn_db,
                s.config.notifications.enable_uia_chat,
            );
            drop(s);
            if !read_db {
                wpn = None;
                due = Instant::now();
            } else if Instant::now() >= due {
                let rows = if let Some(observer) = &mut wpn {
                    WpnObserver::poll(observer).unwrap_or_default()
                } else {
                    wpn = WpnObserver::open().ok();
                    wpn.as_mut()
                        .and_then(|observer| observer.poll().ok())
                        .unwrap_or_default()
                };
                let interval = if wpn.is_some() { 2 } else { 30 };
                due = Instant::now() + Duration::from_secs(interval);
                for row in rows {
                    publish_toast(&runtime, &wake, NotificationChannel::SystemToast, row);
                }
            }
            if read_popups {
                for row in popup.poll() {
                    publish_toast(&runtime, &wake, NotificationChannel::UiaPopup, row);
                }
            }
            drop(runtime);
            thread::sleep(Duration::from_millis(750));
        }
    });
}

#[cfg(windows)]
fn publish_toast(
    runtime: &SharedRuntime,
    wake: &Wake,
    channel: NotificationChannel,
    row: crate::wpn_db::ToastRow,
) {
    use xz_core::otp_filter::classify_source;

    let mut source = classify_source(&row.app);
    if source == NoticeSource::System {
        source = classify_source(&row.title);
    }
    let input = if source == NoticeSource::PhoneLink
        && row
            .body
            .strip_prefix(&row.title)
            .is_some_and(|tail| tail.is_empty() || tail.starts_with('\n'))
    {
        row.body.clone()
    } else {
        format!("{}\n{}", row.title, row.body)
    };
    let Some(mut notice) = extract_notice(source, &row.title, &input).or_else(|| {
        (!input.trim().is_empty()
            && matches!(source, NoticeSource::Email | NoticeSource::PhoneLink))
        .then(|| ExtractedNotice {
            kind: xz_core::otp_filter::NoticeKind::ChatMessage,
            source,
            sender: row.title.clone(),
            body: input.trim().to_owned(),
            otp_code: None,
            verify_url: None,
        })
    }) else {
        return;
    };
    if !row.body.is_empty() {
        notice.body = row.body;
    }
    let app = match source {
        NoticeSource::Qq => "QQ",
        NoticeSource::WeChat => "WeChat",
        NoticeSource::Email => "Mail",
        NoticeSource::PhoneLink => "Phone Link",
        NoticeSource::PhoneSms => "SMS",
        NoticeSource::System => row.app.as_str(),
    };
    publish(runtime, &**wake, channel, app, &row.title, &notice);
}

#[derive(Eq, PartialEq)]
struct Mailbox {
    host: String,
    port: u16,
    user: String,
}

impl Mailbox {
    fn configured(s: &RuntimeSnapshot) -> Option<Self> {
        let cfg = &s.config.notifications;
        cfg.imap_enabled.then(|| Self {
            host: cfg.imap_host.clone(),
            port: cfg.imap_port,
            user: cfg.imap_user.clone(),
        })
    }
}

fn start_imap(runtime: RuntimeRef, wake: Wake) {
    thread::spawn(move || {
        let mut current = None;
        let mut due = Instant::now();
        let mut seen = std::collections::BTreeSet::new();
        let mut uid_validity = None;
        while let Some(runtime) = runtime.upgrade() {
            let Ok(mut s) = runtime.lock() else {
                return;
            };
            let mailbox = Mailbox::configured(&s);
            let poll_secs = s.config.notifications.imap_poll_secs.clamp(10, 300);
            if mailbox != current {
                current = mailbox;
                due = Instant::now();
                seen.clear();
                uid_validity = None;
                s.system.imap_status = Default::default();
            }
            drop(s);
            if let Some(mailbox) = current.as_ref().filter(|_| Instant::now() >= due) {
                let result = secrets::load_imap_password()
                    .ok_or_else(|| "No IMAP password saved".to_owned())
                    .and_then(|password| {
                        imap_mail::poll_imap(&mailbox.host, mailbox.port, &mailbox.user, &password)
                    });
                due = Instant::now() + Duration::from_secs(u64::from(poll_secs));
                let Ok(mut s) = runtime.lock() else {
                    return;
                };
                if Mailbox::configured(&s).as_ref() == Some(mailbox) {
                    let status = &mut s.system.imap_status;
                    status.last_checked = Some((unix_time_ms() / 1000).to_string());
                    status.connected = result.is_ok();
                    status.last_error = result.as_ref().err().cloned();
                    drop(s);
                    for message in result.into_iter().flatten() {
                        if uid_validity != Some(message.uid_validity) {
                            seen.clear();
                            uid_validity = Some(message.uid_validity);
                        }
                        if !seen.insert(message.uid) {
                            continue;
                        }
                        if seen.len() > 4096 {
                            seen.pop_first();
                        }
                        let input = format!("{}\n{}", message.subject, message.body);
                        if let Some(mut notice) =
                            extract_notice(NoticeSource::Email, &message.from, &input)
                        {
                            if !message.body.is_empty() {
                                notice.body = message.body;
                            }
                            let title = if message.subject.is_empty() {
                                &message.from
                            } else {
                                &message.subject
                            };
                            publish(
                                &runtime,
                                &*wake,
                                NotificationChannel::ImapEmail,
                                "Mail",
                                title,
                                &notice,
                            );
                        }
                    }
                }
            }
            drop(runtime);
            thread::sleep(Duration::from_millis(600));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use xz_core::otp_filter::extract_sms_otp;

    #[test]
    fn hub_records_details_deduplicates_and_wakes_for_otp() {
        let mut s = RuntimeSnapshot::with_config(Default::default());
        s.config.notifications.lan_sms_enabled = true;
        let runtime = Arc::new(Mutex::new(s));
        let wakes = AtomicU64::new(0);
        let wake = || {
            wakes.fetch_add(1, Ordering::Relaxed);
        };
        let notice = extract_sms_otp(
            "Bank",
            "Verification code: 648032. Verify at https://example.com/verify",
        )
        .unwrap();
        for _ in 0..2 {
            publish(
                &runtime,
                &wake,
                NotificationChannel::LanSms,
                "LAN SMS",
                "Bank",
                &notice,
            );
        }
        let s = runtime.lock().unwrap();
        assert_eq!(wakes.load(Ordering::Relaxed), 1);
        assert_eq!(s.notifications.len(), 1);
        let item = s.notification_item(&s.notifications[0].id).unwrap();
        assert_eq!(item.otp_code.as_deref(), Some("648032"));
        assert_eq!(item.channel, NotificationChannel::LanSms);
        let hud = s.hud.as_ref().unwrap();
        assert_eq!(hud.detail, "648032");
        assert_eq!(hud.total_duration_ms, 20_000);
        assert_eq!(hud.expires_at_ms - s.notifications[0].timestamp_ms, 20_000);
        assert_eq!(
            hud.verify_url.as_deref(),
            Some("https://example.com/verify")
        );
        drop(s);

        let link =
            extract_sms_otp("Bank", "Verify at https://example.com/confirm/account").unwrap();
        publish(
            &runtime,
            &wake,
            NotificationChannel::LanSms,
            "LAN SMS",
            "Bank",
            &link,
        );
        let s = runtime.lock().unwrap();
        let hud = s.hud.as_ref().unwrap();
        assert_eq!(hud.label, "验证链接");
        assert_eq!(hud.detail, "https://example.com/confirm/account");
        assert_eq!(hud.verify_url.as_deref(), Some(hud.detail.as_str()));
    }
}
