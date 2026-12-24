use std::sync::{Arc, Mutex};
use xz_core::RuntimeSnapshot;

pub mod app_launcher;
pub mod audio_devices;
pub mod audio_spectrum;
pub mod bluetooth;
pub mod browser_cc;
pub mod bt_sms;
pub mod cleaner;
pub mod clipboard;
pub mod dnd;
pub mod dock;
pub mod environment;
pub mod folder_box;
pub mod gemini;
pub mod imap_mail;
pub mod lan_sms;
pub mod lyrics;
pub mod media;
pub mod notifications;
pub mod peripherals;
pub mod privacy;
pub mod relay_sms;
pub mod secrets;
pub mod shell_icons;
pub mod shell_launch;
pub mod sound;
pub mod system;
pub mod toast_suppressor;
#[cfg(windows)]
mod uia_notify;
pub mod updater;
pub mod wallpaper;
pub mod weather;
#[cfg(windows)]
mod wpn_db;

#[cfg(windows)]
mod registry;
#[cfg(windows)]
pub mod winhttp {
    pub(crate) fn get_sms_relay(
        host: &str,
        port: u16,
        path: &str,
        token: &str,
    ) -> Option<(u32, Vec<u8>)> {
        let host: Vec<u16> = host.encode_utf16().chain([0]).collect();
        get_target(
            Target {
                host: PCWSTR(host.as_ptr()),
                port,
                path,
                follow_redirects: false,
            },
            w!("XzIsland-SMS"),
            &format!("Accept: application/json\r\nX-XzIsland-Token: {token}\r\n"),
            4000,
            Duration::from_secs(12),
            512 * 1024,
        )
    }

    include!("winhttp.rs");
}

pub type SharedRuntime = Arc<Mutex<RuntimeSnapshot>>;

/// 全局配置变更条件变量，供禁用态后台通道零忙轮询休眠并在配置热重载时即时唤醒。
pub fn notify_config_changed() {
    let (lock, cv) = config_wakeup_pair();
    if let Ok(mut seq) = lock.lock() {
        *seq = seq.wrapping_add(1);
        cv.notify_all();
    }
}

pub(crate) fn config_change_seq() -> u64 {
    config_wakeup_pair().0.lock().map_or(0, |seq| *seq)
}

pub(crate) fn wait_config_change(last_seq: u64, timeout: std::time::Duration) -> u64 {
    let (lock, cv) = config_wakeup_pair();
    let Ok(guard) = lock.lock() else {
        std::thread::sleep(timeout.min(std::time::Duration::from_secs(5)));
        return last_seq;
    };
    if *guard != last_seq {
        return *guard;
    }
    let Ok((guard, _)) = cv.wait_timeout(guard, timeout) else {
        return last_seq;
    };
    *guard
}

fn config_wakeup_pair() -> &'static (Mutex<u64>, std::sync::Condvar) {
    static PAIR: std::sync::OnceLock<(Mutex<u64>, std::sync::Condvar)> = std::sync::OnceLock::new();
    PAIR.get_or_init(|| (Mutex::new(0), std::sync::Condvar::new()))
}

#[derive(Clone, Copy, Debug)]
pub enum MediaCommand {
    TogglePlayPause,
    Next,
    Previous,
    Seek(f64),
    SelectSession(usize),
    CycleSession(isize),
    SetSleepTimer(Option<u32>),
    ActivateSourceApp,
}

#[derive(Clone, Debug)]
pub enum AudioCommand {
    SetVolume(u8),
    ToggleMute,
    SetOutputDevice(String),
}

#[cfg(windows)]
struct Apartment;

#[cfg(windows)]
impl Apartment {
    fn enter() -> windows::core::Result<Option<Self>> {
        use windows::Win32::{
            Foundation::RPC_E_CHANGED_MODE,
            System::Com::{CoInitializeEx, COINIT_MULTITHREADED},
        };
        let result = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if result == RPC_E_CHANGED_MODE {
            return Ok(None);
        }
        result.ok()?;
        Ok(Some(Self))
    }
}

#[cfg(windows)]
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { windows::Win32::System::Com::CoUninitialize() };
    }
}
