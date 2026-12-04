use std::{
    thread,
    time::{Duration, Instant},
};

use sysinfo::{Networks, System};
use tauri::AppHandle;

use crate::{
    contract::{AudioEndpointState, IslandSnapshot, SystemStatsSnapshot},
    state::AppState,
};

pub(crate) fn start(app: AppHandle, state: AppState) {
    thread::spawn(move || {
        let mut system = System::new();
        let mut networks = Networks::new_with_refreshed_list();
        system.refresh_cpu_usage();
        let mut last_sample = Instant::now();

        loop {
            thread::sleep(Duration::from_secs(1));
            system.refresh_cpu_usage();
            system.refresh_memory();
            networks.refresh(true);
            let elapsed = last_sample.elapsed().as_secs_f64();
            last_sample = Instant::now();
            let (received, transmitted) = networks.values().fold((0.0, 0.0), |(rx, tx), net| {
                (rx + net.received() as f64, tx + net.transmitted() as f64)
            });
            let stats = SystemStatsSnapshot {
                cpu_percent: f64::from(system.global_cpu_usage()),
                memory_used_gb: system.used_memory() as f64 / 1_073_741_824.0,
                memory_total_gb: system.total_memory() as f64 / 1_073_741_824.0,
                download_mbps: received * 8.0 / (1_000_000.0 * elapsed),
                upload_mbps: transmitted * 8.0 / (1_000_000.0 * elapsed),
            };

            state.update_if_changed(&app, |inner| {
                let snapshot = &mut inner.snapshot;
                let previous_audio = snapshot.audio.clone();
                if let Some((volume, muted)) = read_system_audio() {
                    snapshot.audio.volume_percent = volume;
                    snapshot.audio.muted = muted;
                }
                let changed = snapshot.system_stats != stats || snapshot.audio != previous_audio;
                snapshot.system_stats = stats;
                changed
            });
        }
    });
}

pub(crate) enum AudioAction {
    SetVolume(u8),
    ToggleMute,
}

pub(crate) fn control(app: &AppHandle, state: &AppState, action: AudioAction) -> IslandSnapshot {
    state.update(app, |inner| {
        let audio = &mut inner.snapshot.audio;
        if let Some((volume, muted)) = change_system_audio(&action) {
            audio.volume_percent = volume;
            audio.muted = muted;
        } else {
            update_fallback(audio, action);
        }
    })
}

fn update_fallback(audio: &mut AudioEndpointState, action: AudioAction) {
    match action {
        AudioAction::SetVolume(percent) => {
            audio.volume_percent = percent.min(100);
            audio.muted = audio.volume_percent == 0;
        }
        AudioAction::ToggleMute => audio.muted = !audio.muted,
    }
}

#[cfg(windows)]
use windows::core::Result as WinResult;
#[cfg(windows)]
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;

#[cfg(windows)]
fn with_endpoint<T>(f: impl FnOnce(&IAudioEndpointVolume) -> WinResult<T>) -> WinResult<T> {
    use windows::Win32::{
        Media::Audio::{eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator},
        System::Com::{CoCreateInstance, CLSCTX_ALL, CLSCTX_INPROC_SERVER},
    };

    let _apartment = super::ComApartment::enter()?;
    unsafe {
        let devices: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)?;
        let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let endpoint = device.Activate(CLSCTX_ALL, None)?;
        f(&endpoint)
    }
}

#[cfg(windows)]
fn endpoint_state(endpoint: &IAudioEndpointVolume) -> WinResult<(u8, bool)> {
    unsafe {
        let scalar = endpoint.GetMasterVolumeLevelScalar()?;
        Ok((
            (scalar.clamp(0.0, 1.0) * 100.0).round() as u8,
            endpoint.GetMute()?.as_bool(),
        ))
    }
}

#[cfg(windows)]
fn read_system_audio() -> Option<(u8, bool)> {
    with_endpoint(endpoint_state).ok()
}

#[cfg(windows)]
fn set_system_volume(endpoint: &IAudioEndpointVolume, percent: u8) -> WinResult<()> {
    unsafe {
        endpoint.SetMasterVolumeLevelScalar(f32::from(percent.min(100)) / 100.0, std::ptr::null())
    }
}

#[cfg(windows)]
fn set_system_mute(endpoint: &IAudioEndpointVolume, muted: bool) -> WinResult<()> {
    unsafe { endpoint.SetMute(muted, std::ptr::null()) }
}

#[cfg(windows)]
fn change_system_audio(action: &AudioAction) -> Option<(u8, bool)> {
    with_endpoint(|endpoint| {
        match *action {
            AudioAction::SetVolume(percent) => set_system_volume(endpoint, percent)?,
            AudioAction::ToggleMute => {
                set_system_mute(endpoint, !unsafe { endpoint.GetMute()? }.as_bool())?;
            }
        }
        endpoint_state(endpoint)
    })
    .ok()
}

#[cfg(not(windows))]
fn read_system_audio() -> Option<(u8, bool)> {
    None
}

#[cfg(not(windows))]
fn change_system_audio(_: &AudioAction) -> Option<(u8, bool)> {
    None
}
