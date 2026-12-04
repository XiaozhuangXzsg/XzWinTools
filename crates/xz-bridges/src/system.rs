use crate::{AudioCommand, SharedRuntime};
use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
use sysinfo::{Networks, System};

pub fn start_system_worker(runtime: SharedRuntime) {
    let runtime = Arc::downgrade(&runtime);
    thread::spawn(move || {
        let mut system = System::new();
        let mut networks = Networks::new_with_refreshed_list();
        system.refresh_cpu_usage();
        let mut last = Instant::now();
        loop {
            thread::sleep(Duration::from_secs(1));
            let Some(runtime) = runtime.upgrade() else {
                break;
            };
            system.refresh_cpu_usage();
            system.refresh_memory();
            networks.refresh(true);
            let now = Instant::now();
            let conversion = 8.0 / (1_000_000.0 * now.duration_since(last).as_secs_f32());
            last = now;
            let (down, up) = networks.values().fold((0., 0.), |(down, up), data| {
                (
                    down + data.received() as f32,
                    up + data.transmitted() as f32,
                )
            });
            let battery = crate::environment::is_on_battery();
            let memory = current_process_memory_mb();
            let Ok(mut sample) = runtime.lock() else {
                break;
            };
            sample.system.cpu_percent = system.global_cpu_usage();
            sample.system.memory_used_gb = system.used_memory() as f32 / 1_073_741_824.;
            sample.system.memory_total_gb = system.total_memory() as f32 / 1_073_741_824.;
            sample.system.download_mbps = down * conversion;
            sample.system.upload_mbps = up * conversion;
            sample.on_battery = battery;
            sample.perf.process_memory_mb = memory;
            #[cfg(windows)]
            if let Ok((volume, muted)) = audio(None) {
                sample.system.volume_percent = volume;
                sample.system.muted = muted;
                sample.toggles.muted = muted;
            }
        }
    });
}

pub fn apply_audio_command(runtime: &SharedRuntime, cmd: AudioCommand) {
    #[cfg(windows)]
    if let Ok(mut snapshot) = runtime.lock() {
        if let Ok((volume, muted)) = audio(Some(cmd)) {
            snapshot.system.volume_percent = volume;
            snapshot.system.muted = muted;
            snapshot.toggles.muted = muted;
        }
    }
    #[cfg(not(windows))]
    let _ = (runtime, cmd);
}

#[cfg(windows)]
fn audio(cmd: Option<AudioCommand>) -> windows::core::Result<(u8, bool)> {
    use windows::Win32::{
        Media::Audio::{
            eConsole, eRender, Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator,
            MMDeviceEnumerator,
        },
        System::Com::{CoCreateInstance, CLSCTX_ALL, CLSCTX_INPROC_SERVER},
    };
    let _apartment = crate::Apartment::enter()?;
    unsafe {
        let devices: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)?;
        let endpoint: IAudioEndpointVolume = devices
            .GetDefaultAudioEndpoint(eRender, eConsole)?
            .Activate(CLSCTX_ALL, None)?;
        match cmd {
            Some(AudioCommand::SetVolume(percent)) => endpoint
                .SetMasterVolumeLevelScalar(f32::from(percent.min(100)) / 100., std::ptr::null())?,
            Some(AudioCommand::ToggleMute) => {
                endpoint.SetMute(!endpoint.GetMute()?.as_bool(), std::ptr::null())?
            }
            None => {}
        }
        let volume = (endpoint.GetMasterVolumeLevelScalar()?.clamp(0., 1.) * 100.).round() as u8;
        Ok((volume, endpoint.GetMute()?.as_bool()))
    }
}

pub fn current_process_memory_mb() -> f32 {
    #[cfg(windows)]
    {
        use windows::Win32::System::{
            ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
            Threading::GetCurrentProcess,
        };
        let mut counters = PROCESS_MEMORY_COUNTERS::default();
        let size = std::mem::size_of_val(&counters) as u32;
        counters.cb = size;
        if unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) }.as_bool() {
            return counters.WorkingSetSize as f32 / 1_048_576.;
        }
    }
    0.
}
