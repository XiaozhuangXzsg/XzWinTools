use std::sync::{Arc, Mutex};
use xz_core::RuntimeSnapshot;

pub mod clipboard;
pub mod environment;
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
