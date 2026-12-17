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
