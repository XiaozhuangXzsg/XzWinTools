use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, OnceLock, Weak,
    },
    thread,
    time::{Duration, Instant},
};

use xz_core::{
    load_shared_notifications,
    otp_filter::{extract_notice, ExtractedNotice, NoticeKind, NoticeSource},
    save_shared_notifications, unix_time_ms, ActivePhoneChannel, HudKind, NotificationChannel,
    NotificationDetails, NotificationEntry, PhoneMessageMode, RuntimeSnapshot, TransientHud,
};

use crate::{imap_mail, lan_sms, relay_sms, secrets, SharedRuntime};

static SHARED_NOTIF_REV: AtomicU64 = AtomicU64::new(0);

fn next_shared_notif_rev() -> u64 {
    let disk_rev = load_shared_notifications().revision;
    let base = disk_rev.max(SHARED_NOTIF_REV.load(Ordering::Relaxed));
    let next = base.saturating_add(1).max(1);
    SHARED_NOTIF_REV.fetch_max(next, Ordering::Relaxed);
    next
}

#[cfg(windows)]
pub fn notifications_changed_window_message() -> u32 {
    static MSG: OnceLock<u32> = OnceLock::new();
    *MSG.get_or_init(|| unsafe {
        windows::Win32::UI::WindowsAndMessaging::RegisterWindowMessageW(windows::core::w!(
            "XzIsland.NotificationsChanged"
        ))
    })
}

#[cfg(not(windows))]
pub fn notifications_changed_window_message() -> u32 {
    0
}

pub fn broadcast_notifications_changed() {
    #[cfg(windows)]
    {
        use windows::Win32::{
            Foundation::{LPARAM, WPARAM},
            UI::WindowsAndMessaging::{PostMessageW, HWND_BROADCAST},
        };
        let msg = notifications_changed_window_message();
        if msg != 0 {
            let _ = unsafe { PostMessageW(HWND_BROADCAST, msg, WPARAM(0), LPARAM(0)) };
        }
    }
}

pub fn sync_runtime_notifications_to_store(runtime: &SharedRuntime) {
    let rev = next_shared_notif_rev();
    let store = {
        let Ok(s) = runtime.lock() else {
            return;
        };
        s.to_shared_notifications(rev)
    };
    let _ = save_shared_notifications(&store);
    broadcast_notifications_changed();
}

pub fn reload_runtime_notifications_from_store(runtime: &SharedRuntime) {
    let store = load_shared_notifications();
    SHARED_NOTIF_REV.fetch_max(store.revision, Ordering::Relaxed);
    if let Ok(mut s) = runtime.lock() {
        s.sync_from_shared_notifications(&store);
    }
}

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
    reload_runtime_notifications_from_store(&runtime);
    let runtime = Arc::downgrade(&runtime);
    lan_sms::start(runtime.clone(), on_notify.clone());
    #[cfg(windows)]
    crate::bt_sms::start(runtime.clone(), on_notify.clone());
    relay_sms::start(runtime.clone(), on_notify.clone());
    start_imap(runtime.clone(), on_notify.clone());
    start_phone_channel_monitor(runtime.clone(), on_notify.clone());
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

fn sanitize_notification_text(raw: &str) -> String {
    let filtered: String = raw
        .chars()
        .filter(|&ch| {
            !matches!(ch, '\u{feff}' | '\u{fffd}')
                && (!ch.is_control() || matches!(ch, '\n' | '\t'))
        })
        .collect();
    let mut clean = String::with_capacity(filtered.len());
    let mut blank = false;
    for line in filtered.lines() {
        if line.trim().is_empty() {
            blank = true;
            continue;
        }
        if !clean.is_empty() {
            clean.push_str(if blank { "\n\n" } else { "\n" });
        }
        clean.push_str(line);
        blank = false;
    }
    clean
}

fn normalize_dedup_text(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '：' | ':' | '·' | '-' | '—'))
        .flat_map(char::to_lowercase)
        .take(96)
        .collect()
}

fn is_companion_channel(channel: NotificationChannel) -> bool {
    matches!(
        channel,
        NotificationChannel::LanSms | NotificationChannel::BtSms | NotificationChannel::RelaySms
    )
}

pub(crate) fn publish(
    runtime: &SharedRuntime,
    wake: &(dyn Fn() + Send + Sync),
    channel: NotificationChannel,
    app: &str,
    title: &str,
    notice: &ExtractedNotice,
) {
    publish_with_meta(runtime, wake, channel, app, app, title, notice, false);
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn publish_with_meta(
    runtime: &SharedRuntime,
    wake: &(dyn Fn() + Send + Sync),
    channel: NotificationChannel,
    app: &str,
    raw_source: &str,
    title: &str,
    notice: &ExtractedNotice,
    from_phone_link: bool,
) {
    const LIMIT: usize = 60;
    static COUNTER: AtomicU64 = AtomicU64::new(0);

    let now = unix_time_ms();
    let title: String = sanitize_notification_text(title)
        .chars()
        .take(256)
        .collect();
    let body: String = sanitize_notification_text(&notice.body)
        .chars()
        .take(4096)
        .collect();
    let body_fp = normalize_dedup_text(&body);
    let title_fp = normalize_dedup_text(&title);

    let outcome = {
        let Ok(mut s) = runtime.lock() else {
            return;
        };
        let cfg = &s.config.notifications;
        let mode_allows = match cfg.phone_message_mode {
            PhoneMessageMode::DualAuto => true,
            PhoneMessageMode::CompanionOnly => {
                !from_phone_link && notice.source != NoticeSource::PhoneLink
            }
            PhoneMessageMode::PhoneLinkOnly => !is_companion_channel(channel),
        };
        let enabled = mode_allows
            && match channel {
                NotificationChannel::LanSms => cfg.lan_sms_enabled,
                NotificationChannel::BtSms => cfg.bt_sms_enabled,
                NotificationChannel::RelaySms => cfg.relay_sms_enabled,
                NotificationChannel::ImapEmail => cfg.imap_enabled,
                NotificationChannel::SystemToast => cfg.enable_wpn_db,
                NotificationChannel::UiaPopup => cfg.enable_uia_chat,
                NotificationChannel::Internal => true,
            }
            && match notice.source {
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

        // Cross-channel 30s semantic deduplication (Companion App vs Windows Phone Link).
        // Whichever channel delivers first wins immediately; the later duplicate is silently dropped.
        let duplicate = s
            .notifications
            .iter()
            .take_while(|item| now.saturating_sub(item.timestamp_ms) < 30_000)
            .any(|item| {
                if item.app_name == app && item.title == title && item.body == body {
                    return true;
                }
                if let Some(code) = notice.otp_code.as_deref() {
                    if s.system
                        .notification_details
                        .get(&item.id)
                        .and_then(|d| d.otp_code.as_deref())
                        == Some(code)
                    {
                        return true;
                    }
                }
                !body_fp.is_empty()
                    && normalize_dedup_text(&item.body) == body_fp
                    && (normalize_dedup_text(&item.title) == title_fp
                        || is_companion_channel(channel)
                        || from_phone_link)
            });
        if duplicate {
            s.system.phone_channel_health.deduplicated_count = s
                .system
                .phone_channel_health
                .deduplicated_count
                .saturating_add(1);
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
                raw_source: raw_source.to_owned(),
                from_phone_link,
            },
        );
        s.notifications.insert(
            0,
            NotificationEntry {
                id: id.clone(),
                app_name: app.to_owned(),
                title: title.clone(),
                body: body.clone(),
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

        // Priority HUD popup: OTP (20s) has highest priority; QQ/WeChat/Phone important notices pop for 8s
        // unless an active OTP banner is currently being shown.
        let mut popped_otp = false;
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
                    notice_id: Some(id.clone()),
                    app_name: app.to_owned(),
                });
                popped_otp = true;
            }
        }
        let has_active_otp = s
            .hud
            .as_ref()
            .is_some_and(|h| h.kind == HudKind::Otp && h.expires_at_ms > now);
        let is_priority_notice = matches!(
            notice.source,
            NoticeSource::Qq
                | NoticeSource::WeChat
                | NoticeSource::PhoneLink
                | NoticeSource::PhoneSms
        ) || notice.kind == NoticeKind::ChatMessage;
        if !popped_otp && !has_active_otp && is_priority_notice {
            const NOTICE_DURATION_MS: u64 = 8_000;
            let preview_line = body
                .lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or(&title)
                .chars()
                .take(72)
                .collect::<String>();
            s.hud = Some(TransientHud {
                kind: HudKind::Notice,
                label: if title.is_empty() {
                    app.to_owned()
                } else {
                    title.clone()
                },
                detail: preview_line,
                value: 1.0,
                expires_at_ms: now.saturating_add(NOTICE_DURATION_MS),
                total_duration_ms: NOTICE_DURATION_MS,
                verify_url: notice.verify_url.clone(),
                notice_id: Some(id.clone()),
                app_name: app.to_owned(),
            });
        }
        let new_record = xz_core::SharedNotificationRecord {
            id: id.clone(),
            app_name: app.to_owned(),
            raw_source: raw_source.to_owned(),
            title: title.clone(),
            body: body.clone(),
            timestamp_ms: now,
            read: false,
            otp_code: notice.otp_code.clone(),
            verify_url: notice.verify_url.clone(),
            channel,
            from_phone_link,
        };
        let sound_req = if s.config.notifications.sound_enabled {
            let preset = map_sound_preset(s.config.notifications.sound_preset);
            let kind = if popped_otp {
                crate::sound::NoticeSoundKind::Otp
            } else if is_priority_notice {
                crate::sound::NoticeSoundKind::Chat
            } else {
                crate::sound::NoticeSoundKind::General
            };
            Some((
                preset,
                kind,
                s.config.notifications.sound_differentiate_kinds,
                f32::from(s.config.notifications.sound_volume_percent) / 100.0,
                s.config.notifications.sound_custom_wav_path.clone(),
            ))
        } else {
            None
        };
        Some((copy, new_record, sound_req))
    };

    if let Some((copy, new_record, sound_req)) = outcome {
        if let Some(code) = copy {
            let _ = crate::clipboard::write_clipboard_text(code);
        }
        if let Some((preset, kind, diff, vol, custom_wav)) = sound_req {
            crate::sound::play_notice_sound(preset, kind, diff, vol, &custom_wav);
        }
        // Incrementally merge into the cross-process locked store so concurrent read/delete
        // actions performed in floating notification widgets are never clobbered.
        let store_path = xz_core::notifications_store_path();
        if let Ok(updated) = xz_core::mutate_shared_notifications_at(&store_path, |disk| {
            disk.items.retain(|it| it.id != new_record.id);
            disk.items.insert(0, new_record);
            true
        }) {
            let _ = SHARED_NOTIF_REV.fetch_max(updated.revision, Ordering::Relaxed);
        }
        broadcast_notifications_changed();
        wake();
    }
}

pub fn map_sound_preset(preset: xz_core::NotificationSoundPreset) -> crate::sound::SoundPreset {
    match preset {
        xz_core::NotificationSoundPreset::AppleTritone => crate::sound::SoundPreset::AppleTritone,
        xz_core::NotificationSoundPreset::LiquidDroplet => crate::sound::SoundPreset::LiquidDroplet,
        xz_core::NotificationSoundPreset::SoftTap => crate::sound::SoundPreset::SoftTap,
        xz_core::NotificationSoundPreset::CustomWav => crate::sound::SoundPreset::CustomWav,
        xz_core::NotificationSoundPreset::Silent => crate::sound::SoundPreset::Silent,
    }
}

fn start_phone_channel_monitor(runtime: RuntimeRef, wake: Wake) {
    thread::spawn(move || {
        let mut next_probe = Instant::now();
        while let Some(shared) = runtime.upgrade() {
            let (
                interval_secs,
                mode,
                companion_enabled,
                pl_enabled,
                lan_running,
                bt_running,
                relay_running,
            ) = {
                let Ok(s) = shared.lock() else {
                    return;
                };
                let cfg = &s.config.notifications;
                let st = &s.system.lan_sms_status;
                (
                    cfg.health_check_interval_secs.clamp(10, 120),
                    cfg.phone_message_mode,
                    cfg.lan_sms_enabled || cfg.bt_sms_enabled || cfg.relay_sms_enabled,
                    cfg.enable_wpn_db && cfg.enable_phone_link,
                    st.running,
                    st.bt_running,
                    st.relay_running,
                )
            };
            if Instant::now() >= next_probe {
                let (pl_online, pl_ms) = probe_phone_link_health(pl_enabled);
                let companion_online =
                    companion_enabled && (lan_running || bt_running || relay_running);
                let companion_ms = if !companion_online {
                    None
                } else if lan_running {
                    Some(12)
                } else if bt_running {
                    Some(35)
                } else {
                    Some(120)
                };
                let (primary, failover) = choose_primary_phone_channel(
                    mode,
                    companion_online,
                    companion_ms,
                    pl_online,
                    pl_ms,
                );
                let changed = shared.lock().is_ok_and(|mut s| {
                    let h = &mut s.system.phone_channel_health;
                    let diff = h.active_primary != primary
                        || h.companion_online != companion_online
                        || h.phone_link_online != pl_online
                        || h.failover_active != failover;
                    h.active_primary = primary;
                    h.companion_online = companion_online;
                    h.companion_latency_ms = companion_ms;
                    h.phone_link_online = pl_online;
                    h.phone_link_latency_ms = pl_ms;
                    h.last_checked_ms = unix_time_ms();
                    h.failover_active = failover;
                    diff
                });
                if changed {
                    wake();
                }
                next_probe = Instant::now() + Duration::from_secs(u64::from(interval_secs));
            }
            drop(shared);
            thread::sleep(Duration::from_millis(800));
        }
    });
}

pub(crate) fn choose_primary_phone_channel(
    mode: PhoneMessageMode,
    companion_online: bool,
    companion_ms: Option<u32>,
    phone_link_online: bool,
    phone_link_ms: Option<u32>,
) -> (ActivePhoneChannel, bool) {
    match mode {
        PhoneMessageMode::CompanionOnly => (
            if companion_online {
                ActivePhoneChannel::CompanionApp
            } else {
                ActivePhoneChannel::None
            },
            false,
        ),
        PhoneMessageMode::PhoneLinkOnly => (
            if phone_link_online {
                ActivePhoneChannel::PhoneLink
            } else {
                ActivePhoneChannel::None
            },
            false,
        ),
        PhoneMessageMode::DualAuto => match (companion_online, phone_link_online) {
            (true, true) => {
                let c = companion_ms.unwrap_or(50);
                let p = phone_link_ms.unwrap_or(180);
                if c <= p {
                    (ActivePhoneChannel::CompanionApp, false)
                } else {
                    (ActivePhoneChannel::PhoneLink, false)
                }
            }
            (true, false) => (ActivePhoneChannel::CompanionApp, true),
            (false, true) => (ActivePhoneChannel::PhoneLink, true),
            (false, false) => (ActivePhoneChannel::None, false),
        },
    }
}

fn probe_phone_link_health(enabled: bool) -> (bool, Option<u32>) {
    if !enabled {
        return (false, None);
    }
    #[cfg(windows)]
    {
        let start = Instant::now();
        let db_ok = std::env::var_os("LOCALAPPDATA")
            .map(|root| {
                std::path::PathBuf::from(root)
                    .join(r"Microsoft\Windows\Notifications\wpndatabase.db")
                    .is_file()
            })
            .unwrap_or(false);
        let host_running = is_process_running("PhoneExperienceHost.exe");
        let elapsed = start.elapsed().as_millis().clamp(1, 5000) as u32;
        if db_ok && host_running {
            (true, Some(elapsed.saturating_add(45)))
        } else if db_ok {
            // WPN DB readable even if Phone Link UI is suspended/backgrounded
            (true, Some(elapsed.saturating_add(140)))
        } else {
            (false, None)
        }
    }
    #[cfg(not(windows))]
    {
        (false, None)
    }
}

#[cfg(windows)]
fn is_process_running(target_exe: &str) -> bool {
    use windows::{
        core::PWSTR,
        Win32::{
            Foundation::CloseHandle,
            System::{
                ProcessStatus::EnumProcesses,
                Threading::{
                    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
                    PROCESS_QUERY_LIMITED_INFORMATION,
                },
            },
        },
    };
    let mut pids = vec![0u32; 2048];
    let mut bytes_returned = 0u32;
    let ok = unsafe {
        EnumProcesses(
            pids.as_mut_ptr(),
            (pids.len() * std::mem::size_of::<u32>()) as u32,
            &mut bytes_returned,
        )
    }
    .is_ok();
    if !ok {
        return false;
    }
    let count = (bytes_returned as usize) / std::mem::size_of::<u32>();
    let mut buf = [0u16; 512];
    for &pid in &pids[..count.min(pids.len())] {
        if pid == 0 {
            continue;
        }
        let Ok(handle) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) })
        else {
            continue;
        };
        let mut len = buf.len() as u32;
        let queried = unsafe {
            QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
        }
        .is_ok();
        let _ = unsafe { CloseHandle(handle) };
        if queried {
            let full = String::from_utf16_lossy(&buf[..len as usize]);
            let exe = full.rsplit('\\').next().unwrap_or(&full);
            if exe.eq_ignore_ascii_case(target_exe) {
                return true;
            }
        }
    }
    false
}

#[cfg(windows)]
fn start_windows_observers(runtime: RuntimeRef, wake: Wake) {
    use crate::{
        toast_suppressor::BannerSuppressionScope, uia_notify::PopupObserver, wpn_db::WpnObserver,
    };

    thread::spawn(move || {
        let mut popup = PopupObserver::default();
        let mut wpn = None;
        let mut due = Instant::now();
        let mut last_dnd: Option<bool> = None;
        let mut last_banners = None;
        let mut banners_due = Instant::now();
        while let Some(runtime) = runtime.upgrade() {
            let Ok(s) = runtime.lock() else {
                break;
            };
            let config = &s.config.notifications;
            let read_db = config.enable_wpn_db;
            let read_popups = config.enable_uia_chat;
            let suppress_toasts = config.suppress_system_toasts;
            let intercept_toasts = config.intercept_toast_windows;
            let suppress_chat = config.suppress_chat_popups;
            let scope = BannerSuppressionScope {
                phone_link: config.enable_phone_link,
                qq: config.enable_qq,
                wechat: config.enable_wechat,
                mail: config.enable_email_toast,
            };
            drop(s);
            if last_banners != Some((suppress_toasts, scope))
                || (suppress_toasts && Instant::now() >= banners_due)
            {
                crate::toast_suppressor::sync_managed_banner_suppression(suppress_toasts, scope);
                last_banners = Some((suppress_toasts, scope));
                banners_due = Instant::now() + Duration::from_secs(8);
            }
            if last_dnd != Some(suppress_toasts) {
                last_dnd = Some(suppress_toasts);
                let _ = crate::dnd::set_managed_dnd(suppress_toasts);
            }
            crate::toast_suppressor::set_toast_interception(
                suppress_toasts && intercept_toasts,
                suppress_chat,
            );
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
        crate::toast_suppressor::stop_toast_interception();
        crate::toast_suppressor::restore_managed_banners();
        crate::dnd::restore_dnd_if_managed();
    });
}

#[cfg(any(windows, test))]
fn toast_source<'a>(app: &'a str, title: &str, body: &str) -> (NoticeSource, bool, &'a str) {
    use xz_core::otp_filter::classify_source;

    let mut source = classify_source(app);
    if source == NoticeSource::System {
        source = classify_source(title);
    }
    let from_phone_link = source == NoticeSource::PhoneLink;
    if from_phone_link {
        let id = app.to_ascii_lowercase();
        let nested = if ["com.tencent.mm", "com.tencent.wework", "wechat", "weixin"]
            .iter()
            .any(|suffix| id.ends_with(suffix))
        {
            NoticeSource::WeChat
        } else if ["com.tencent.mobileqq", "com.tencent.tim", "qq"]
            .iter()
            .any(|suffix| id.ends_with(suffix))
        {
            NoticeSource::Qq
        } else {
            classify_source(&format!("{title}\n{body}"))
        };
        if matches!(nested, NoticeSource::Qq | NoticeSource::WeChat) {
            source = nested;
        }
    }
    let app = match source {
        NoticeSource::Qq if from_phone_link => "QQ (手机)",
        NoticeSource::Qq => "QQ",
        NoticeSource::WeChat if from_phone_link => "微信 (手机)",
        NoticeSource::WeChat => "WeChat",
        NoticeSource::Email => "Mail",
        NoticeSource::PhoneLink => "Phone Link",
        NoticeSource::PhoneSms => "SMS",
        NoticeSource::System => app,
    };
    (source, from_phone_link, app)
}

#[cfg(windows)]
fn publish_toast(
    runtime: &SharedRuntime,
    wake: &Wake,
    channel: NotificationChannel,
    row: crate::wpn_db::ToastRow,
) {
    let (source, from_phone_link, app) = toast_source(&row.app, &row.title, &row.body);
    let input = if from_phone_link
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
            && (from_phone_link || matches!(source, NoticeSource::Email | NoticeSource::PhoneLink)))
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
    publish_with_meta(
        runtime,
        &**wake,
        channel,
        app,
        &row.app,
        &row.title,
        &notice,
        from_phone_link,
    );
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
    fn phone_link_package_takes_priority_over_message_text() {
        let prefix = "Microsoft.YourPhone_8wekyb3d8bbwe!YourPhoneNotifications_";
        for package in ["com.tencent.mm", "com.tencent.wework", "WeChat", "Weixin"] {
            assert_eq!(
                toast_source(&format!("{prefix}{package}"), "Alice", "QQ"),
                (NoticeSource::WeChat, true, "微信 (手机)")
            );
        }
        for package in ["com.tencent.mobileqq", "com.tencent.tim", "QQ"] {
            assert_eq!(
                toast_source(&format!("{prefix}{package}"), "微信", "hello"),
                (NoticeSource::Qq, true, "QQ (手机)")
            );
        }
        assert_eq!(
            toast_source("Phone Link", "Alice", "微信"),
            (NoticeSource::WeChat, true, "微信 (手机)")
        );
    }

    #[test]
    fn notification_text_keeps_tabs_and_one_blank_line() {
        assert_eq!(
            sanitize_notification_text("\u{feff}张\0三\tA\r\n \t\n\x01\n\u{85}你好\u{fffd}"),
            "张三\tA\n\n你好"
        );
        assert!(sanitize_notification_text("\u{feff}\x7f\u{fffd}").is_empty());
    }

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

    #[test]
    fn dual_channel_deduplicates_across_companion_and_phone_link_and_chooses_fastest() {
        let mut s = RuntimeSnapshot::with_config(Default::default());
        s.config.notifications.lan_sms_enabled = true;
        s.config.notifications.enable_wpn_db = true;
        s.config.notifications.enable_phone_link = true;
        s.config.notifications.phone_message_mode = PhoneMessageMode::DualAuto;
        let runtime = Arc::new(Mutex::new(s));
        let wakes = AtomicU64::new(0);
        let wake = || {
            wakes.fetch_add(1, Ordering::Relaxed);
        };

        let notice_lan = extract_sms_otp("106900", "验证码 918273，请勿泄露").unwrap();
        let notice_pl = extract_notice(
            NoticeSource::PhoneLink,
            "手机短信",
            "验证码 918273，请勿泄露",
        )
        .unwrap();

        publish_with_meta(
            &runtime,
            &wake,
            NotificationChannel::LanSms,
            "LAN SMS",
            "LAN SMS",
            "106900",
            &notice_lan,
            false,
        );
        // Same OTP arriving from Phone Link 1s later must be deduplicated cleanly
        publish_with_meta(
            &runtime,
            &wake,
            NotificationChannel::SystemToast,
            "Phone Link",
            "Microsoft.YourPhone_8wekyb3d8bbwe!App",
            "手机短信",
            &notice_pl,
            true,
        );

        let snap = runtime.lock().unwrap();
        assert_eq!(snap.notifications.len(), 1);
        assert_eq!(snap.system.phone_channel_health.deduplicated_count, 1);

        // Lowest latency selection & automatic failover
        assert_eq!(
            choose_primary_phone_channel(
                PhoneMessageMode::DualAuto,
                true,
                Some(12),
                true,
                Some(85)
            ),
            (ActivePhoneChannel::CompanionApp, false)
        );
        assert_eq!(
            choose_primary_phone_channel(PhoneMessageMode::DualAuto, false, None, true, Some(85)),
            (ActivePhoneChannel::PhoneLink, true)
        );
        assert_eq!(
            choose_primary_phone_channel(
                PhoneMessageMode::PhoneLinkOnly,
                true,
                Some(12),
                true,
                Some(85)
            ),
            (ActivePhoneChannel::PhoneLink, false)
        );
    }
}
