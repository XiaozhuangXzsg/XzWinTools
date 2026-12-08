use std::sync::{Arc, Mutex};
use xz_core::RuntimeSnapshot;

pub mod audio_devices;
pub mod audio_spectrum;
pub mod bluetooth;
pub mod cleaner;
pub mod clipboard;
pub mod environment;
pub mod folder_box;
pub mod imap_mail;
pub mod lan_sms;
pub mod lyrics;
pub mod media;
pub mod notifications;
pub mod peripherals;
pub mod privacy;
pub mod secrets;
pub mod shell_icons;
pub mod system;
#[cfg(windows)]
mod uia_notify;
pub mod updater;
pub mod wallpaper;
#[cfg(windows)]
mod wpn_db;

#[cfg(windows)]
mod registry;
#[cfg(windows)]
pub mod winhttp;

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
