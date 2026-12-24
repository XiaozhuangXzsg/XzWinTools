use crate::SharedRuntime;

const FREQUENCIES_HZ: [f64; 6] = [70.0, 180.0, 450.0, 1100.0, 2800.0, 6800.0];
const TREBLE_WEIGHTS: [f64; 6] = [1.0, 1.03, 1.09, 1.17, 1.26, 1.36];

static WIDGET_SPECTRUM_CONSUMERS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

pub fn acquire_widget_spectrum_consumer() {
    WIDGET_SPECTRUM_CONSUMERS.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
}

pub fn release_widget_spectrum_consumer() {
    let mut cur = WIDGET_SPECTRUM_CONSUMERS.load(std::sync::atomic::Ordering::Acquire);
    while cur > 0 {
        match WIDGET_SPECTRUM_CONSUMERS.compare_exchange_weak(
            cur,
            cur - 1,
            std::sync::atomic::Ordering::AcqRel,
            std::sync::atomic::Ordering::Acquire,
        ) {
            Ok(_) => break,
            Err(next) => cur = next,
        }
    }
}

#[cfg(windows)]
pub(crate) fn widget_spectrum_active() -> bool {
    WIDGET_SPECTRUM_CONSUMERS.load(std::sync::atomic::Ordering::Acquire) > 0
}

pub fn start_spectrum_worker(runtime: SharedRuntime) {
    #[cfg(windows)]
    {
        let runtime = std::sync::Arc::downgrade(&runtime);
        let _ = std::thread::Builder::new()
            .name("xz-audio-spectrum".into())
            .spawn(move || native::run(&runtime));
    }
    #[cfg(not(windows))]
    let _ = runtime;
}

/// Measures six frequency bands in a mono sample window.
pub fn compute_spectrum_bands(samples: &[f32], sample_rate: f32) -> [f32; 6] {
    if samples.len() < 3 || !sample_rate.is_finite() || sample_rate <= 0.0 {
        return [0.0; 6];
    }

    let sample_rate = f64::from(sample_rate);
    let coefficients = FREQUENCIES_HZ.map(|frequency| {
        let omega = std::f64::consts::TAU * frequency.min(0.45 * sample_rate) / sample_rate;
        2.0 * omega.cos()
    });
    let mut previous = [0.0; 6];
    let mut older = [0.0; 6];
    let window_step = std::f64::consts::TAU / (samples.len() - 1) as f64;
    for (index, &sample) in samples.iter().enumerate() {
        let sample = f64::from(finite_sample(sample));
        let windowed = sample * 0.5 * (1.0 - (window_step * index as f64).cos());
        for band in 0..6 {
            let next = windowed + coefficients[band] * previous[band] - older[band];
            older[band] = previous[band];
            previous[band] = next;
        }
    }

    // Hann's coherent gain gives a full-scale sinusoid approximately unit amplitude.
    let scale = 4.0 / (samples.len() - 1) as f64;
    std::array::from_fn(|band| {
        let (a, b) = (previous[band], older[band]);
        let power = a * a + b * b - coefficients[band] * a * b;
        let magnitude = power.max(0.0).sqrt() * scale * TREBLE_WEIGHTS[band];
        ((14.0 * magnitude).ln_1p() / 15.0_f64.ln()).clamp(0.0, 1.0) as f32
    })
}

fn finite_sample(sample: f32) -> f32 {
    if sample.is_finite() {
        sample.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

#[cfg(windows)]
mod native {
    use super::*;
    use crate::Apartment;
    use std::{
        collections::VecDeque,
        ptr::{self, NonNull},
        sync::{Mutex, Weak},
        thread,
        time::{Duration, Instant},
    };
    use windows::{
        core::{Result, GUID},
        Win32::{
            Media::{
                Audio::{
                    eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDevice,
                    IMMDeviceEnumerator, MMDeviceEnumerator,
                    AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY, AUDCLNT_BUFFERFLAGS_SILENT,
                    AUDCLNT_E_UNSUPPORTED_FORMAT, AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_LOOPBACK, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
                },
                Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
            },
            System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER},
        },
    };
    use xz_core::RuntimeSnapshot;

    const WINDOW_SAMPLES: usize = 512;
    const IDLE_INTERVAL: Duration = Duration::from_millis(320);
    const CAPTURE_INTERVAL: Duration = Duration::from_millis(16);
    const PACKET_TIMEOUT: Duration = Duration::from_millis(50);
    const ENDPOINT_CHECK_INTERVAL: Duration = Duration::from_millis(500);
    const KSDATAFORMAT_SUBTYPE_PCM: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);

    type Runtime = Weak<Mutex<RuntimeSnapshot>>;

    fn spectrum_needed(snapshot: &RuntimeSnapshot) -> bool {
        if !snapshot.media.is_playing {
            return false;
        }
        let p = &snapshot.config.personalization;
        let island_visible_spectrum = snapshot.state != xz_core::NotchState::Dormant
            || p.island_style == xz_core::IslandStyle::Capsule
            || p.peek_pinned;
        island_visible_spectrum || super::widget_spectrum_active()
    }

    pub(super) fn run(runtime: &Runtime) {
        while let Some(active) = with_runtime(runtime, |snapshot| spectrum_needed(snapshot)) {
            if active {
                let _ = capture(runtime);
                if with_runtime(runtime, |snapshot| {
                    snapshot.audio_spectrum = [0.0; 6];
                    snapshot.audio_spectrum_active = false;
                })
                .is_none()
                {
                    break;
                }
            }
            thread::sleep(IDLE_INTERVAL);
        }
    }

    fn with_runtime<T>(
        runtime: &Runtime,
        update: impl FnOnce(&mut RuntimeSnapshot) -> T,
    ) -> Option<T> {
        let runtime = runtime.upgrade()?;
        let mut snapshot = runtime.lock().ok()?;
        Some(update(&mut snapshot))
    }

    fn capture(runtime: &Runtime) -> Result<()> {
        let _apartment = Apartment::enter()?;
        let enumerator: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)? };
        let endpoint = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole)? };
        let id = endpoint_id(&endpoint)?;
        let stream = LoopbackStream::open(&endpoint)?;
        let mut samples = VecDeque::with_capacity(WINDOW_SAMPLES);
        let mut envelope = Envelope::default();
        let mut last_packet = Instant::now();
        let mut endpoint_check = last_packet + ENDPOINT_CHECK_INTERVAL;

        while with_runtime(runtime, |snapshot| spectrum_needed(snapshot)) == Some(true) {
            let now = Instant::now();
            if now >= endpoint_check {
                let current = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole)? };
                if endpoint_id(&current)? != id {
                    break;
                }
                endpoint_check = now + ENDPOINT_CHECK_INTERVAL;
            }

            if stream.read_available(&mut samples)? {
                last_packet = now;
            } else if now.duration_since(last_packet) >= PACKET_TIMEOUT {
                samples.clear();
            }
            let bands = if samples.len() == WINDOW_SAMPLES {
                compute_spectrum_bands(samples.make_contiguous(), stream.format.sample_rate)
            } else {
                [0.0; 6]
            };
            let levels = envelope.update(bands);
            if with_runtime(runtime, |snapshot| {
                if spectrum_needed(snapshot) {
                    snapshot.audio_spectrum = levels;
                    snapshot.audio_spectrum_active = true;
                    true
                } else {
                    false
                }
            }) != Some(true)
            {
                break;
            }
            thread::sleep(CAPTURE_INTERVAL.saturating_sub(now.elapsed()));
        }
        Ok(())
    }

    fn endpoint_id(endpoint: &IMMDevice) -> Result<String> {
        // GetId hands ownership of the UTF-16 string to the caller.
        unsafe {
            let id = endpoint.GetId()?;
            let text = id.to_string();
            CoTaskMemFree(Some(id.0.cast()));
            text.map_err(Into::into)
        }
    }

    #[derive(Default)]
    struct Envelope {
        peak: f32,
        levels: [f32; 6],
    }

    impl Envelope {
        fn update(&mut self, bands: [f32; 6]) -> [f32; 6] {
            let loudest = bands.into_iter().fold(0.0_f32, f32::max);
            self.peak = (self.peak * 0.995).max(loudest).max(0.14);
            for (level, band) in self.levels.iter_mut().zip(bands) {
                let target = if band < 0.003 { 0.0 } else { band / self.peak };
                let rate = if target > *level { 0.65 } else { 0.22 };
                *level += (target - *level) * rate;
                if *level < 0.002 && target == 0.0 {
                    *level = 0.0;
                }
            }
            self.levels
        }
    }

    struct MixFormat(NonNull<WAVEFORMATEX>);

    impl Drop for MixFormat {
        fn drop(&mut self) {
            unsafe { CoTaskMemFree(Some(self.0.as_ptr().cast())) };
        }
    }

    #[derive(Clone, Copy)]
    enum Encoding {
        Float32,
        Pcm16,
    }

    struct SampleFormat {
        sample_rate: f32,
        channels: usize,
        frame_size: usize,
        encoding: Encoding,
    }

    impl SampleFormat {
        fn from_mix_format(mix: &MixFormat) -> Result<Self> {
            // WASAPI supplies a packed WAVEFORMATEX followed by cbSize extension bytes.
            let wave = unsafe { mix.0.as_ptr().read_unaligned() };
            let extension_size =
                (size_of::<WAVEFORMATEXTENSIBLE>() - size_of::<WAVEFORMATEX>()) as u16;
            let mut tag = wave.wFormatTag;
            if tag == 0xfffe && wave.cbSize >= extension_size {
                let extended = unsafe {
                    mix.0
                        .as_ptr()
                        .cast::<WAVEFORMATEXTENSIBLE>()
                        .read_unaligned()
                };
                let subtype = extended.SubFormat;
                tag = match subtype {
                    KSDATAFORMAT_SUBTYPE_IEEE_FLOAT => 3,
                    KSDATAFORMAT_SUBTYPE_PCM => 1,
                    _ => 0,
                };
            }

            let (encoding, bytes_per_sample) = match (tag, wave.wBitsPerSample) {
                (3, 32) => (Encoding::Float32, 4),
                (1, 16) => (Encoding::Pcm16, 2),
                _ => return Err(AUDCLNT_E_UNSUPPORTED_FORMAT.into()),
            };
            let channels = usize::from(wave.nChannels);
            let frame_size = usize::from(wave.nBlockAlign);
            if channels == 0
                || wave.nSamplesPerSec == 0
                || frame_size != channels * bytes_per_sample
            {
                return Err(AUDCLNT_E_UNSUPPORTED_FORMAT.into());
            }
            Ok(Self {
                sample_rate: wave.nSamplesPerSec as f32,
                channels,
                frame_size,
                encoding,
            })
        }

        fn mono(&self, frame: &[u8]) -> f32 {
            let sum: f32 = match self.encoding {
                Encoding::Float32 => frame
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|&bytes| finite_sample(f32::from_le_bytes(bytes)))
                    .sum(),
                Encoding::Pcm16 => frame
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&bytes| f32::from(i16::from_le_bytes(bytes)) / 32768.0)
                    .sum(),
            };
            sum / self.channels as f32
        }
    }

    struct LoopbackStream {
        capture: IAudioCaptureClient,
        client: IAudioClient,
        format: SampleFormat,
    }

    impl LoopbackStream {
        fn open(endpoint: &IMMDevice) -> Result<Self> {
            // All audio interfaces are opened, used and dropped on the capture thread.
            unsafe {
                let client: IAudioClient = endpoint.Activate(CLSCTX_INPROC_SERVER, None)?;
                let mix = MixFormat(
                    NonNull::new(client.GetMixFormat()?).ok_or(AUDCLNT_E_UNSUPPORTED_FORMAT)?,
                );
                let format = SampleFormat::from_mix_format(&mix)?;
                client.Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_LOOPBACK,
                    400_000,
                    0,
                    mix.0.as_ptr(),
                    None,
                )?;
                let capture = client.GetService::<IAudioCaptureClient>()?;
                client.Start()?;
                Ok(Self {
                    client,
                    capture,
                    format,
                })
            }
        }

        fn read_available(&self, samples: &mut VecDeque<f32>) -> Result<bool> {
            let mut received = false;
            // The packet pointer is valid only until the matching ReleaseBuffer.
            // Silent packets can report a null data pointer.
            unsafe {
                while self.capture.GetNextPacketSize()? != 0 {
                    let (mut data, mut frames, mut flags) = (ptr::null_mut(), 0, 0);
                    self.capture
                        .GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                    if frames == 0 {
                        let _ = self.capture.ReleaseBuffer(0);
                        break;
                    }
                    received = true;
                    if flags & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0 as u32 != 0 {
                        samples.clear();
                    }
                    let count = (frames as usize).min(WINDOW_SAMPLES);
                    let evicted = (samples.len() + count).saturating_sub(WINDOW_SAMPLES);
                    samples.drain(..evicted);
                    if data.is_null() || flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                        samples.resize(samples.len() + count, 0.0);
                    } else if let Some(total_bytes) = (frames as usize)
                        .checked_mul(self.format.frame_size)
                        .filter(|&bytes| bytes <= isize::MAX as usize)
                    {
                        let bytes = count * self.format.frame_size;
                        let tail = std::slice::from_raw_parts(data.add(total_bytes - bytes), bytes);
                        samples.extend(
                            tail.chunks_exact(self.format.frame_size)
                                .map(|frame| self.format.mono(frame)),
                        );
                    }
                    self.capture.ReleaseBuffer(frames)?;
                }
            }
            Ok(received)
        }
    }

    impl Drop for LoopbackStream {
        fn drop(&mut self) {
            let _ = unsafe { self.client.Stop() };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RATE: f32 = 48_000.0;

    fn sine(frequency: f32) -> [f32; 512] {
        std::array::from_fn(|i| (std::f32::consts::TAU * frequency * i as f32 / SAMPLE_RATE).sin())
    }

    #[test]
    fn silence_has_no_spectrum() {
        assert_eq!(compute_spectrum_bands(&[0.0; 512], SAMPLE_RATE), [0.0; 6]);
    }

    #[test]
    fn bass_tone_peaks_in_band_one() {
        let bands = compute_spectrum_bands(&sine(180.0), SAMPLE_RATE);
        assert!(bands[1] > 0.8 && bands[1] > bands[5] + 0.7, "{bands:?}");
    }

    #[test]
    fn high_mid_tone_peaks_in_band_four() {
        let bands = compute_spectrum_bands(&sine(2800.0), SAMPLE_RATE);
        assert!(bands[4] > 0.8 && bands[4] > bands[0] + 0.7, "{bands:?}");
    }

    #[test]
    fn spectrum_is_finite_and_normalized() {
        let mut samples = sine(6800.0);
        samples[..3].copy_from_slice(&[f32::NAN, f32::MAX, f32::INFINITY]);
        for sample_rate in [SAMPLE_RATE, 8000.0, 0.0, f32::NAN] {
            for band in compute_spectrum_bands(&samples, sample_rate) {
                assert!(band.is_finite() && (0.0..=1.0).contains(&band));
            }
        }
    }
}
