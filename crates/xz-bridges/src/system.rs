use crate::{AudioCommand, SharedRuntime};
use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
use sysinfo::{Networks, System};

#[cfg(windows)]
use crate::audio_devices::{enumerate_audio_outputs, set_default_audio_device, RenderMeter};
#[cfg(windows)]
use xz_core::{HudKind, IslandStyle, NotchState, RuntimeSnapshot, SystemSnapshot, TransientHud};

#[cfg(windows)]
mod pdh;

const BYTES_PER_GIB: f32 = 1_073_741_824.0;

#[cfg(windows)]
static AUDIO_OUTPUTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn start_system_worker(runtime: SharedRuntime) {
    let runtime = Arc::downgrade(&runtime);
    thread::spawn(move || {
        let mut system = System::new();
        let mut networks = Networks::new_with_refreshed_list();
        system.refresh_cpu_usage();
        let mut last = Instant::now();
        #[cfg(windows)]
        let mut pdh = None;
        #[cfg(windows)]
        let mut output_sample = OutputSample::default();
        #[cfg(windows)]
        let (mut privacy_due, mut bluetooth_due, mut previous_volume) = (last, last, None);
        loop {
            #[cfg(windows)]
            if !output_sample.wait_until(&runtime, last + Duration::from_secs(1)) {
                break;
            }
            #[cfg(not(windows))]
            thread::sleep(Duration::from_secs(1));
            let Some(runtime) = runtime.upgrade() else {
                break;
            };
            system.refresh_cpu_usage();
            system.refresh_cpu_frequency();
            system.refresh_memory();
            networks.refresh(true);
            let now = Instant::now();
            let elapsed = now.duration_since(last).as_secs_f32();
            last = now;
            let (down, up) = networks.values().fold((0., 0.), |(down, up), data| {
                (
                    down + data.received() as f32,
                    up + data.transmitted() as f32,
                )
            });
            let (download_bps, upload_bps) = (down / elapsed, up / elapsed);
            let (battery_percent, battery_charging) = crate::environment::battery_status();
            let on_battery = crate::environment::is_on_battery();
            let memory = current_process_memory_mb();
            #[cfg(windows)]
            let (optional, privacy, bluetooth) = {
                let Ok(snapshot) = runtime.lock() else {
                    break;
                };
                let awake = telemetry_awake(&snapshot);
                let privacy_enabled = snapshot.config.toolbox.enable_privacy_dots;
                let bluetooth_enabled = snapshot.config.toolbox.enable_bluetooth_battery;
                drop(snapshot);
                let optional = if awake {
                    Some(optional_sample(&mut pdh))
                } else {
                    pdh = None;
                    None
                };
                let privacy = if privacy_enabled && now >= privacy_due {
                    privacy_due = now + Duration::from_secs(2);
                    Some(crate::privacy::probe_privacy())
                } else {
                    None
                };
                let bluetooth = if bluetooth_enabled && now >= bluetooth_due {
                    bluetooth_due = now + Duration::from_secs(18);
                    Some(crate::peripherals::probe_all_peripherals())
                } else {
                    None
                };
                if !privacy_enabled {
                    privacy_due = now;
                }
                if !bluetooth_enabled {
                    bluetooth_due = now;
                }
                (optional, privacy, bluetooth)
            };
            let Ok(mut sample) = runtime.lock() else {
                break;
            };
            sample.system.cpu_percent = system.global_cpu_usage();
            sample.system.cpu_freq_ghz = system
                .cpus()
                .iter()
                .map(sysinfo::Cpu::frequency)
                .max()
                .unwrap_or(0) as f32
                / 1000.0;
            let used_memory = system.used_memory() as f32;
            let total_memory = system.total_memory() as f32;
            sample.system.memory_used_gb = used_memory / BYTES_PER_GIB;
            sample.system.memory_total_gb = total_memory / BYTES_PER_GIB;
            sample.system.memory_percent = if total_memory > 0.0 {
                (100.0 * used_memory / total_memory).clamp(0.0, 100.0)
            } else {
                0.0
            };
            sample.system.download_bps = download_bps;
            sample.system.upload_bps = upload_bps;
            sample.system.download_mbps = download_bps * (8.0 / 1_000_000.0);
            sample.system.upload_mbps = upload_bps * (8.0 / 1_000_000.0);
            sample.system.battery_percent = battery_percent;
            sample.system.battery_charging = battery_charging;
            sample.on_battery = on_battery;
            sample.perf.process_memory_mb = memory;
            #[cfg(windows)]
            if let Some(optional) = optional.as_ref().filter(|_| telemetry_awake(&sample)) {
                sample.system.gpu_percent = optional.gpu_percent;
                sample.system.gpu_vram_used_gb = optional.gpu_vram_used_gb;
                sample.system.gpu_vram_total_gb = optional.gpu_vram_total_gb;
                sample.system.disk_read_bps = optional.disk_read_bps;
                sample.system.disk_write_bps = optional.disk_write_bps;
                sample.system.mic_muted = optional.mic_muted;
            }
            #[cfg(windows)]
            {
                if !sample.config.toolbox.enable_privacy_dots {
                    sample.privacy = Default::default();
                } else if let Some(privacy) = privacy {
                    sample.privacy = privacy;
                }
                sample.system.mic_active =
                    sample.privacy.mic_active || optional.is_some_and(|system| system.mic_active);
                if !sample.config.toolbox.enable_bluetooth_battery {
                    sample.bluetooth_devices.clear();
                    sample.peripheral_batteries.clear();
                } else if let Some(peripherals) = bluetooth {
                    sample.bluetooth_devices = peripherals
                        .iter()
                        .map(|p| xz_core::BluetoothBatteryInfo {
                            name: p.name.clone(),
                            battery_percent: p.battery_percent,
                        })
                        .collect();
                    sample.peripheral_batteries = peripherals;
                }
                // Display brightness remains unavailable until a reliable read-only probe supplies it.
                if let Ok((volume, muted)) = audio(None) {
                    if previous_volume
                        .replace((volume, muted))
                        .is_some_and(|previous| previous != (volume, muted))
                    {
                        publish_volume_hud(&mut sample, volume, muted);
                    }
                    sample.system.volume_percent = volume;
                    sample.system.muted = muted;
                    sample.toggles.muted = muted;
                }
            }
        }
    });
}

#[cfg(windows)]
fn publish_volume_hud(snapshot: &mut RuntimeSnapshot, volume: u8, muted: bool) {
    let now = xz_core::unix_time_ms();
    if snapshot.config.toolbox.enable_transient_hud
        && !snapshot
            .hud
            .as_ref()
            .is_some_and(|hud| hud.expires_at_ms > now && hud.kind == HudKind::Otp)
    {
        snapshot.hud = Some(TransientHud {
            kind: HudKind::Volume,
            value: if muted {
                0.0
            } else {
                f32::from(volume) / 100.0
            },
            label: "音量".into(),
            detail: if muted {
                "静音".into()
            } else {
                format!("{volume}%")
            },
            expires_at_ms: now + 1600,
            total_duration_ms: 1600,
            verify_url: None,
        });
    }
}

#[cfg(windows)]
fn telemetry_awake(snapshot: &RuntimeSnapshot) -> bool {
    let p = &snapshot.config.personalization;
    snapshot.state != NotchState::Dormant || p.island_style == IslandStyle::Capsule || p.peek_pinned
}

#[cfg(windows)]
#[derive(Default)]
struct OutputSample {
    last_refresh: Option<Instant>,
    meter: Option<Option<RenderMeter>>,
    meter_device: Option<String>,
}

#[cfg(windows)]
impl OutputSample {
    fn wait_until(
        &mut self,
        runtime: &std::sync::Weak<std::sync::Mutex<RuntimeSnapshot>>,
        tick: Instant,
    ) -> bool {
        while Instant::now() < tick {
            let Some(shared) = runtime.upgrade() else {
                return false;
            };
            let Ok(snapshot) = shared.lock() else {
                return false;
            };
            let awake = telemetry_awake(&snapshot);
            let playing = awake && snapshot.media.is_playing;
            let default_id = snapshot
                .audio_outputs
                .iter()
                .find(|device| device.is_default)
                .map(|device| device.id.as_str());
            let device_changed = playing && self.meter_device.as_deref() != default_id;
            if device_changed {
                self.meter_device = default_id.map(str::to_owned);
            }
            drop(snapshot);

            let refresh_due = awake
                && self
                    .last_refresh
                    .is_none_or(|last| last.elapsed() >= Duration::from_secs(2));
            if !awake {
                self.last_refresh = None;
            } else if refresh_due {
                self.last_refresh = Some(Instant::now());
                if let Ok(_update) = AUDIO_OUTPUTS.lock() {
                    refresh_audio_outputs(&shared, true);
                }
            }

            if playing {
                // Retry activation at the slow refresh cadence if the endpoint is unavailable.
                if device_changed
                    || self.meter.is_none()
                    || (refresh_due && matches!(self.meter, Some(None)))
                {
                    self.meter = Some(RenderMeter::open().ok());
                }
            } else {
                self.meter = None;
                self.meter_device = None;
            }
            let peak = self
                .meter
                .as_ref()
                .and_then(Option::as_ref)
                .map(RenderMeter::sample);
            if peak.as_ref().is_some_and(Result::is_err) {
                self.meter = Some(None);
            }
            if let Ok(mut snapshot) = shared.lock() {
                snapshot.audio_peak = if telemetry_awake(&snapshot) && snapshot.media.is_playing {
                    peak.and_then(Result::ok).unwrap_or_default()
                } else {
                    0.0
                };
            }
            drop(shared);

            let remaining = tick.saturating_duration_since(Instant::now());
            let delay = if playing && matches!(self.meter, Some(Some(_))) {
                remaining.min(Duration::from_millis(60))
            } else {
                remaining
            };
            thread::sleep(delay);
        }
        true
    }
}

#[cfg(windows)]
fn refresh_audio_outputs(runtime: &SharedRuntime, awake_only: bool) {
    if let Ok(outputs) = enumerate_audio_outputs() {
        if let Ok(mut snapshot) = runtime.lock() {
            if !awake_only || telemetry_awake(&snapshot) {
                snapshot.audio_outputs = outputs;
            }
        }
    }
}

pub fn format_rate_bps(bps: f32) -> String {
    let bps = if bps.is_finite() { bps.max(0.0) } else { 0.0 };
    for (scale, unit) in [(1e12, "TB/s"), (1e9, "GB/s"), (1e6, "MB/s"), (1e3, "KB/s")] {
        if bps >= scale {
            return format!("{:.1} {unit}", bps / scale);
        }
    }
    format!("{bps:.0} B/s")
}

#[cfg(windows)]
fn optional_sample(pdh: &mut Option<Option<pdh::Query>>) -> SystemSnapshot {
    let (gpu_percent, disk_read_bps, disk_write_bps) = pdh
        .get_or_insert_with(pdh::Query::open)
        .as_mut()
        .map_or((None, 0.0, 0.0), pdh::Query::sample);
    let (gpu_vram_used_gb, gpu_vram_total_gb) = video_memory();
    let (mic_muted, mic_active) = microphone().unwrap_or_default();
    SystemSnapshot {
        gpu_percent,
        gpu_vram_used_gb,
        gpu_vram_total_gb,
        disk_read_bps,
        disk_write_bps,
        mic_muted,
        mic_active,
        ..SystemSnapshot::default()
    }
}

#[cfg(windows)]
fn video_memory() -> (f32, f32) {
    use windows::{
        core::Interface,
        Win32::Graphics::Dxgi::{
            CreateDXGIFactory1, IDXGIAdapter3, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE,
            DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO,
        },
    };
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return (0.0, 0.0);
        };
        let (mut used, mut total) = (0.0, 0.0);
        for index in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(index) else {
                break;
            };
            let Ok(desc) = adapter.GetDesc1() else {
                continue;
            };
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let Ok(adapter) = adapter.cast::<IDXGIAdapter3>() else {
                continue;
            };
            let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            if adapter
                .QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info)
                .is_ok()
            {
                // DXGI reports local memory usage for this process.
                used += info.CurrentUsage as f32 / BYTES_PER_GIB;
                total += desc.DedicatedVideoMemory as f32 / BYTES_PER_GIB;
            }
        }
        (used, total)
    }
}

#[cfg(windows)]
fn microphone() -> windows::core::Result<(bool, bool)> {
    use windows::Win32::{
        Media::Audio::{
            eCapture, eConsole, AudioSessionStateActive, Endpoints::IAudioEndpointVolume,
            IAudioSessionManager2, IMMDeviceEnumerator, MMDeviceEnumerator,
        },
        System::Com::{CoCreateInstance, CLSCTX_ALL, CLSCTX_INPROC_SERVER},
    };
    let _apartment = crate::Apartment::enter()?;
    unsafe {
        let devices: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)?;
        let device = devices.GetDefaultAudioEndpoint(eCapture, eConsole)?;
        let muted = device
            .Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
            .and_then(|endpoint| endpoint.GetMute())
            .is_ok_and(|muted| muted.as_bool());
        let active = device
            .Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)
            .and_then(|manager| manager.GetSessionEnumerator())
            .is_ok_and(|sessions| {
                (0..sessions.GetCount().unwrap_or(0)).any(|index| {
                    sessions
                        .GetSession(index)
                        .and_then(|session| session.GetState())
                        .is_ok_and(|state| state == AudioSessionStateActive)
                })
            });
        Ok((muted, active))
    }
}

pub fn apply_audio_command(runtime: &SharedRuntime, cmd: AudioCommand) {
    #[cfg(windows)]
    {
        let _update = if let AudioCommand::SetOutputDevice(id) = &cmd {
            let Ok(update) = AUDIO_OUTPUTS.lock() else {
                return;
            };
            set_default_audio_device(id);
            refresh_audio_outputs(runtime, false);
            Some(update)
        } else {
            None
        };
        if let Ok(mut snapshot) = runtime.lock() {
            if let Ok((volume, muted)) = audio(Some(cmd)) {
                snapshot.system.volume_percent = volume;
                snapshot.system.muted = muted;
                snapshot.toggles.muted = muted;
            }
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
            Some(AudioCommand::SetVolume(percent)) => {
                let clamped = percent.min(100);
                endpoint.SetMasterVolumeLevelScalar(f32::from(clamped) / 100., std::ptr::null())?;
                let _ = endpoint.SetMute(clamped == 0, std::ptr::null());
            }
            Some(AudioCommand::ToggleMute) => {
                endpoint.SetMute(!endpoint.GetMute()?.as_bool(), std::ptr::null())?
            }
            Some(AudioCommand::SetOutputDevice(_)) | None => {}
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

#[cfg(test)]
mod tests {
    use super::format_rate_bps;

    #[test]
    fn formats_byte_rates_with_decimal_units() {
        for (rate, expected) in [
            (0.0, "0 B/s"),
            (-1.0, "0 B/s"),
            (f32::NAN, "0 B/s"),
            (520.0, "520 B/s"),
            (1000.0, "1.0 KB/s"),
            (1300.0, "1.3 KB/s"),
            (4_200_000.0, "4.2 MB/s"),
            (1_500_000_000.0, "1.5 GB/s"),
        ] {
            assert_eq!(format_rate_bps(rate), expected);
        }
    }
}
