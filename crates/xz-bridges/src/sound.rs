//! In-memory notification sounds and Windows playback.

use std::{f32::consts::TAU, fs::File, io::Read, ops::Range};

const SAMPLE_RATE: u32 = 44_100;
const MAX_WAV_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SoundPreset {
    AppleTritone,
    LiquidDroplet,
    SoftTap,
    CustomWav,
    Silent,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NoticeSoundKind {
    Otp,
    Chat,
    General,
    TimerDone,
}

pub fn synthesize_wav(
    preset: SoundPreset,
    kind: NoticeSoundKind,
    differentiate: bool,
    volume: f32,
) -> Vec<u8> {
    let volume = gain(volume);
    if preset == SoundPreset::Silent || volume <= 0.001 {
        return Vec::new();
    }

    let frequencies: &[f32] = if differentiate {
        match kind {
            NoticeSoundKind::Otp => &[1046.50, 1567.98],
            NoticeSoundKind::Chat => &[659.25, 783.99, 880.0],
            NoticeSoundKind::General => &[739.99],
            NoticeSoundKind::TimerDone => &[523.25, 659.25, 783.99],
        }
    } else {
        match preset {
            SoundPreset::AppleTritone => &[783.99, 1046.50, 1318.51],
            SoundPreset::LiquidDroplet => &[720.0],
            _ => &[980.0, 1130.0],
        }
    };
    let (duration, spacing, sweep, second, third) = match preset {
        SoundPreset::AppleTritone => (0.21, 0.088, 0.0, 0.14, 0.045),
        SoundPreset::LiquidDroplet => (0.15, 0.092, 800.0, 0.075, 0.025),
        _ => (0.069, 0.052, 0.0, 0.21, 0.065),
    };
    let (tempo, strength) = if differentiate {
        match kind {
            NoticeSoundKind::Otp => (0.92, 0.32),
            NoticeSoundKind::Chat => (1.05, 0.28),
            NoticeSoundKind::General => (0.75, 0.21),
            NoticeSoundKind::TimerDone => (1.7, 0.31),
        }
    } else {
        (1.0, 0.32)
    };
    let rate = SAMPLE_RATE as f32;
    let note_frames = (duration * tempo * rate) as usize;
    let step_frames = (spacing * tempo * rate) as usize;
    let mut samples = vec![0.0; step_frames * (frequencies.len() - 1) + note_frames];
    for (index, &frequency) in frequencies.iter().enumerate() {
        let start = index * step_frames;
        let mut phase = 0.0f32;
        for (frame, sample) in samples[start..start + note_frames].iter_mut().enumerate() {
            let elapsed = frame as f32 / rate;
            let progress = frame as f32 / (note_frames - 1) as f32;
            let attack = smoothstep(elapsed / 0.008);
            let release = smoothstep((1.0 - progress) / 0.2);
            let envelope = strength * attack * release * (-4.3 * progress).exp();
            *sample += envelope
                * (phase.sin() + second * (2.0 * phase).sin() + third * (3.0 * phase).sin());
            phase = (phase + TAU * (frequency + sweep * smoothstep(progress)) / rate) % TAU;
        }
    }

    let data_len = (samples.len() * 2) as u32;
    let mut wav = Vec::with_capacity(44 + data_len as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // Mono
    wav.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    wav.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes()); // Block alignment
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        wav.extend_from_slice(&scale_sample(
            sample.clamp(-1.0, 1.0) * f32::from(i16::MAX),
            volume,
        ));
    }
    wav
}

fn smoothstep(value: f32) -> f32 {
    let t = value.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn gain(volume: f32) -> f32 {
    if volume.is_nan() {
        return 0.0;
    }
    volume.clamp(0.0, 1.0)
}

fn scale_sample(sample: f32, volume: f32) -> [u8; 2] {
    ((sample * volume).round() as i16).to_le_bytes()
}

pub fn load_custom_wav(path: &str, volume: f32) -> Option<Vec<u8>> {
    if path.trim().is_empty() {
        return None;
    }
    let file = File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > MAX_WAV_BYTES {
        return None;
    }
    let mut wav = Vec::with_capacity(metadata.len() as usize);
    file.take(MAX_WAV_BYTES + 1).read_to_end(&mut wav).ok()?;
    if wav.len() as u64 > MAX_WAV_BYTES
        || wav.get(..4) != Some(b"RIFF")
        || wav.get(8..12) != Some(b"WAVE")
    {
        return None;
    }
    if let Some((format, data)) = wave_chunks(&wav) {
        if format[..2] == [1, 0] && format[14..16] == [16, 0] {
            let volume = gain(volume);
            for sample in wav[data].as_chunks_mut::<2>().0 {
                let value = i16::from_le_bytes(*sample);
                *sample = scale_sample(f32::from(value), volume);
            }
        }
    }
    Some(wav)
}

fn wave_chunks(wav: &[u8]) -> Option<(&[u8], Range<usize>)> {
    let riff_size = u32::from_le_bytes(wav.get(4..8)?.try_into().ok()?) as usize;
    let riff = wav.get(..riff_size.checked_add(8)?)?;
    let mut cursor = 12usize;
    let mut format = None;
    let mut data = None;
    while cursor < riff.len() {
        let header = riff.get(cursor..cursor.checked_add(8)?)?;
        let len = u32::from_le_bytes(header[4..].try_into().ok()?) as usize;
        let start = cursor + 8;
        let end = start.checked_add(len)?;
        let chunk = riff.get(start..end)?;
        match &header[..4] {
            b"fmt " if format.is_none() => format = Some(chunk),
            b"data" if data.is_none() => data = Some(start..end),
            _ => {}
        }
        cursor = end.checked_add(len & 1)?;
    }
    if cursor != riff.len() {
        return None;
    }
    let format = format?;
    (format.len() >= 16).then_some((format, data?))
}

pub fn play_notice_sound(
    preset: SoundPreset,
    kind: NoticeSoundKind,
    differentiate: bool,
    volume: f32,
    custom_wav_path: &str,
) {
    play(
        preset,
        kind,
        differentiate,
        volume,
        custom_wav_path,
        kind != NoticeSoundKind::TimerDone,
    );
}

pub fn play_preview_sound(
    preset: SoundPreset,
    kind: NoticeSoundKind,
    differentiate: bool,
    volume: f32,
    custom_wav_path: &str,
) {
    play(preset, kind, differentiate, volume, custom_wav_path, false);
}

fn play(
    preset: SoundPreset,
    kind: NoticeSoundKind,
    differentiate: bool,
    volume: f32,
    custom_wav_path: &str,
    throttle: bool,
) {
    #[cfg(windows)]
    {
        if preset == SoundPreset::Silent || gain(volume) <= 0.001 {
            return;
        }
        let wav = if preset == SoundPreset::CustomWav {
            // SND_MEMORY receives a pointer without a length. Check file-supplied chunk bounds
            // before passing the buffer to WinMM, including WAVEFORMATEX's extension size.
            load_custom_wav(custom_wav_path, volume).filter(|wav| {
                wave_chunks(wav).is_some_and(|(format, data)| {
                    !data.is_empty()
                        && match format.len() {
                            16 => true,
                            17 => false,
                            len => {
                                u16::from_le_bytes([format[16], format[17]]) as usize <= len - 18
                            }
                        }
                })
            })
        } else {
            None
        }
        .unwrap_or_else(|| synthesize_wav(preset, kind, differentiate, volume));
        playback::enqueue(wav, throttle);
    }
    #[cfg(not(windows))]
    let _ = (
        preset,
        kind,
        differentiate,
        volume,
        custom_wav_path,
        throttle,
    );
}

#[cfg(windows)]
mod playback {
    use std::{
        ffi::c_void,
        ptr,
        sync::{mpsc, Mutex, OnceLock},
        thread,
        time::{Duration, Instant},
    };

    const SND_MEMORY: u32 = 0x0004;
    const SND_ASYNC: u32 = 0x0001;
    const SND_NODEFAULT: u32 = 0x0002;
    const THROTTLE: Duration = Duration::from_millis(350);
    static PLAYER: OnceLock<mpsc::Sender<Vec<u8>>> = OnceLock::new();
    static START_PLAYER: Mutex<()> = Mutex::new(());
    static LAST_NOTICE: Mutex<Option<Instant>> = Mutex::new(None);

    #[link(name = "winmm")]
    extern "system" {
        fn PlaySoundW(pszSound: *const u16, hmod: *mut c_void, fdwSound: u32) -> i32;
    }

    fn sender() -> Option<&'static mpsc::Sender<Vec<u8>>> {
        if let Some(sender) = PLAYER.get() {
            return Some(sender);
        }
        let _start = START_PLAYER.lock().ok()?;
        if PLAYER.get().is_none() {
            let (sender, receiver) = mpsc::channel::<Vec<u8>>();
            thread::Builder::new()
                .name("xz-notice-sound".into())
                .spawn(move || {
                    let mut current_buf = Vec::<u8>::new();
                    for wav in receiver {
                        // PlaySound borrows the WAV until playback ends or is stopped.
                        unsafe {
                            if !current_buf.is_empty()
                                && PlaySoundW(ptr::null(), ptr::null_mut(), 0) == 0
                            {
                                continue;
                            }
                            current_buf = wav;
                            if PlaySoundW(
                                current_buf.as_ptr().cast(),
                                ptr::null_mut(),
                                SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
                            ) == 0
                            {
                                current_buf.clear();
                            }
                        }
                    }
                })
                .ok()?;
            let _ = PLAYER.set(sender);
        }
        PLAYER.get()
    }

    pub(super) fn enqueue(wav: Vec<u8>, throttle: bool) {
        if throttle {
            let Ok(mut last) = LAST_NOTICE.lock() else {
                return;
            };
            let now = Instant::now();
            if last.is_some_and(|last| now.duration_since(last) < THROTTLE) {
                return;
            }
            if sender().is_some_and(|sender| sender.send(wav).is_ok()) {
                *last = Some(now);
            }
        } else if let Some(sender) = sender() {
            let _ = sender.send(wav);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        env, fs,
        sync::atomic::{AtomicU32, Ordering},
    };

    fn synth(preset: SoundPreset, volume: f32) -> Vec<u8> {
        synthesize_wav(preset, NoticeSoundKind::Chat, false, volume)
    }

    fn samples(wav: &[u8]) -> impl Iterator<Item = i16> + '_ {
        wav[44..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&x| i16::from_le_bytes(x))
    }

    fn load_fixture(bytes: &[u8], volume: f32) -> Option<Vec<u8>> {
        static NEXT_ID: AtomicU32 = AtomicU32::new(0);
        let path = env::temp_dir().join(format!(
            "xz-sound-{}-{}.wav",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::write(&path, bytes).unwrap();
        let result = load_custom_wav(path.to_str().unwrap(), volume);
        fs::remove_file(path).unwrap();
        result
    }

    #[test]
    fn synthesized_headers_match_pcm_and_sample_lengths() {
        for preset in [
            SoundPreset::AppleTritone,
            SoundPreset::LiquidDroplet,
            SoundPreset::SoftTap,
            SoundPreset::CustomWav,
        ] {
            let wav = synth(preset, 1.0);
            assert_eq!(&wav[..4], b"RIFF");
            assert_eq!(&wav[8..16], b"WAVEfmt ");
            assert_eq!(&wav[16..24], &[16, 0, 0, 0, 1, 0, 1, 0]);
            assert_eq!(&wav[24..28], &44_100u32.to_le_bytes());
            assert_eq!(&wav[28..32], &88_200u32.to_le_bytes());
            assert_eq!(&wav[32..40], b"\x02\x00\x10\x00data");
            assert_eq!(&wav[4..8], &((wav.len() - 8) as u32).to_le_bytes());
            assert_eq!(&wav[40..44], &((wav.len() - 44) as u32).to_le_bytes());
            assert_eq!(samples(&wav).next(), Some(0));
            assert_eq!(samples(&wav).last(), Some(0));
            assert!(samples(&wav).any(|sample| sample != 0));
        }
    }

    #[test]
    fn silent_and_near_zero_volume_are_empty() {
        assert!(synth(SoundPreset::Silent, 1.0).is_empty());
        for volume in [-0.5, 0.0, 0.001, f32::NAN] {
            assert!(synth(SoundPreset::AppleTritone, volume).is_empty());
        }
    }

    #[test]
    fn synthesized_and_custom_volume_scale_samples() {
        let full = synth(SoundPreset::AppleTritone, 1.0);
        let half = synth(SoundPreset::AppleTritone, 0.5);
        let custom_half = load_fixture(&full, 0.5).unwrap();
        assert_eq!(&full[..44], &custom_half[..44]);
        assert_eq!(full, synth(SoundPreset::AppleTritone, 2.0));
        for ((full, half), custom_half) in samples(&full)
            .zip(samples(&half))
            .zip(samples(&custom_half))
        {
            assert!((i32::from(full) - 2 * i32::from(half)).abs() <= 1);
            assert_eq!(custom_half, (f32::from(full) * 0.5).round() as i16);
        }
    }

    #[test]
    fn notices_differ_only_when_enabled() {
        let kinds = [
            NoticeSoundKind::Otp,
            NoticeSoundKind::Chat,
            NoticeSoundKind::General,
            NoticeSoundKind::TimerDone,
        ];
        for preset in [
            SoundPreset::AppleTritone,
            SoundPreset::LiquidDroplet,
            SoundPreset::SoftTap,
        ] {
            let distinct = kinds.map(|kind| synthesize_wav(preset, kind, true, 1.0));
            for (i, wav) in distinct.iter().enumerate() {
                assert!(!distinct[..i].contains(wav));
                assert_eq!(
                    synthesize_wav(preset, kinds[i], false, 1.0),
                    synth(preset, 1.0)
                );
            }
        }
    }

    #[test]
    fn custom_loader_rejects_non_wav_and_oversize_and_preserves_other_formats() {
        assert!(load_custom_wav(" ", 1.0).is_none());
        assert!(load_fixture(b"RIFF\0\0\0\0AVI ", 1.0).is_none());
        assert!(load_fixture(b"RIFF", 1.0).is_none());
        let mut wav = synth(SoundPreset::SoftTap, 1.0);
        wav[20..22].copy_from_slice(&3u16.to_le_bytes());
        assert_eq!(load_fixture(&wav, 0.0), Some(wav.clone()));
        wav.resize(MAX_WAV_BYTES as usize + 1, 0);
        assert!(load_fixture(&wav, 1.0).is_none());
    }

    #[test]
    fn custom_pcm_scales_data_after_an_odd_sized_chunk() {
        let mut wav = synth(SoundPreset::SoftTap, 1.0);
        wav.splice(36..36, *b"JUNK\x01\0\0\0\xFF\0");
        let riff_size = (wav.len() - 8) as u32;
        wav[4..8].copy_from_slice(&riff_size.to_le_bytes());
        let scaled = load_fixture(&wav, -1.0).unwrap();
        assert_eq!(&wav[..54], &scaled[..54]);
        assert!(scaled[54..].iter().all(|&byte| byte == 0));
    }
}
