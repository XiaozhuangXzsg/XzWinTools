use std::sync::{Arc, Mutex};
use xz_core::RuntimeSnapshot;

pub mod clipboard;
pub mod environment;
pub mod lyrics;
pub mod media;
pub mod notifications;
pub mod system;

pub type SharedRuntime = Arc<Mutex<RuntimeSnapshot>>;

#[derive(Clone, Copy, Debug)]
pub enum MediaCommand {
    TogglePlayPause,
    Next,
    Previous,
    Seek(f64),
}

#[derive(Clone, Copy, Debug)]
pub enum AudioCommand {
    SetVolume(u8),
    ToggleMute,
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
