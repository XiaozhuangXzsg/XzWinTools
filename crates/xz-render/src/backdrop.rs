use std::{
    mem::size_of,
    ptr,
    sync::{Arc, Condvar, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{HANDLE, HWND},
    Graphics::Gdi::*,
    UI::{
        HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
        WindowsAndMessaging::{SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE},
    },
};
use xz_core::ThemeMode;

pub(crate) fn exclude_from_capture(hwnd: HWND) -> bool {
    unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) }.is_ok()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ScreenRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

pub(crate) struct BackdropFrame {
    pub seq: u64,
    pub width: u32,
    pub height: u32,
    pub screen_x: i32,
    pub screen_y: i32,
    pub screen_w: i32,
    pub screen_h: i32,
    pub bgra: Vec<u8>,
    pub luminance: f32,
}

impl BackdropFrame {
    pub fn region(&self) -> ScreenRect {
        ScreenRect {
            x: self.screen_x,
            y: self.screen_y,
            width: self.screen_w,
            height: self.screen_h,
        }
    }
}

#[allow(dead_code)]
const LEGACY_VIBRANCY: f32 = 1.25;

#[derive(Clone, Copy, PartialEq)]
struct Capture {
    region: ScreenRect,
    downscale: u32,
    blur_passes: u8,
    saturation: f32,
    idle_low_power: bool,
    normal_interval_ms: u64,
}

impl Capture {
    fn interval(self, animated: bool) -> Duration {
        Duration::from_millis(if animated {
            33
        } else if self.idle_low_power {
            750
        } else {
            self.normal_interval_ms
        })
    }
}

#[derive(Default)]
struct Settings {
    capture: Option<Capture>,
    animated: bool,
    generation: u64,
    shutdown: bool,
}

#[derive(Default)]
struct Control {
    settings: Mutex<Settings>,
    wake: Condvar,
}

pub(crate) struct BackdropWorker {
    control: Arc<Control>,
    pub frame: Arc<Mutex<Option<BackdropFrame>>>,
    thread: Option<JoinHandle<()>>,
}

impl BackdropWorker {
    pub fn new() -> Self {
        let control = Arc::new(Control::default());
        let frame = Arc::new(Mutex::new(None));
        let thread = {
            let control = control.clone();
            let frame = frame.clone();
            thread::Builder::new()
                .name("xz-backdrop".into())
                .spawn(move || capture_loop(&control, &frame))
                .ok()
        };
        Self {
            control,
            frame,
            thread,
        }
    }

    #[allow(dead_code)]
    pub fn configure(
        &self,
        region: Option<ScreenRect>,
        downscale: u32,
        animated: bool,
        vibrancy: bool,
    ) {
        let capture = region.map(|region| Capture {
            region,
            downscale: downscale.clamp(6, 20),
            blur_passes: 2,
            saturation: if vibrancy { LEGACY_VIBRANCY } else { 1.0 },
            idle_low_power: false,
            normal_interval_ms: 100,
        });
        self.set_capture(capture, animated);
    }

    #[allow(dead_code)] // Wired by feat/ui.
    pub(crate) fn configure_liuli(
        &self,
        region: Option<ScreenRect>,
        blur_strength: f32,
        saturation: f32,
        animated: bool,
        idle_low_power: bool,
    ) {
        let (downscale, blur_passes) = liuli_blur(blur_strength);
        let capture = region.map(|region| Capture {
            region,
            downscale,
            blur_passes,
            saturation: if saturation.is_nan() {
                1.60
            } else {
                saturation.clamp(1.0, 2.2)
            },
            idle_low_power,
            normal_interval_ms: 180,
        });
        self.set_capture(capture, animated);
    }

    fn set_capture(&self, capture: Option<Capture>, animated: bool) {
        let mut settings = self.control.settings.lock().unwrap();
        if settings.capture != capture {
            settings.capture = capture;
            settings.generation = settings.generation.wrapping_add(1);
            *self.frame.lock().unwrap() = None;
        } else if settings.animated == animated {
            return;
        }
        settings.animated = animated;
        self.control.wake.notify_one();
    }
}

fn liuli_blur(strength: f32) -> (u32, u8) {
    let strength = if strength.is_nan() {
        18.0
    } else {
        strength.clamp(4.0, 36.0)
    };
    let downscale = 4 + ((strength - 4.0) * (10.0 / 32.0)).round() as u32;
    (downscale, 3)
}

impl Drop for BackdropWorker {
    fn drop(&mut self) {
        self.control.settings.lock().unwrap().shutdown = true;
        self.control.wake.notify_one();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn capture_loop(control: &Control, output: &Mutex<Option<BackdropFrame>>) {
    // StretchBlt source coordinates are physical desktop pixels.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let mut settings = control.settings.lock().unwrap();
    let mut last_start: Option<Instant> = None;
    let mut seq = 0;
    let mut scratch = Vec::new();
    let mut pixels = Vec::new();
    while !settings.shutdown {
        let Some(capture) = settings.capture else {
            // Release the blur pass buffer while the desktop sampler sleeps.
            scratch = Vec::new();
            pixels = Vec::new();
            last_start = None;
            settings = control.wake.wait(settings).unwrap();
            continue;
        };
        let now = Instant::now();
        let interval = capture.interval(settings.animated);
        if let Some(delay) = last_start
            .map(|last| interval.saturating_sub(now - last))
            .filter(|delay| !delay.is_zero())
        {
            settings = control.wake.wait_timeout(settings, delay).unwrap().0;
            continue;
        }
        let generation = settings.generation;
        last_start = Some(now);
        drop(settings);
        seq += 1;
        let frame = capture_frame(capture, seq, &mut pixels, &mut scratch);
        settings = control.settings.lock().unwrap();
        if !settings.shutdown && settings.generation == generation {
            let old = std::mem::replace(&mut *output.lock().unwrap(), frame);
            if let Some(old) = old {
                pixels = old.bgra;
            }
        }
    }
}

fn capture_frame(
    capture: Capture,
    seq: u64,
    bgra: &mut Vec<u8>,
    scratch: &mut Vec<[u16; 4]>,
) -> Option<BackdropFrame> {
    let ScreenRect {
        x,
        y,
        width: screen_w,
        height: screen_h,
    } = capture.region;
    let width = u32::try_from(screen_w).ok()?.div_ceil(capture.downscale);
    let height = u32::try_from(screen_h).ok()?.div_ceil(capture.downscale);
    if width == 0 || height == 0 {
        return None;
    }
    grab_tiny(capture.region, width, height, bgra)?;
    for pixel in bgra.as_chunks_mut::<4>().0 {
        pixel[3] = 255;
    }
    let pixels = bgra.as_chunks_mut::<4>().0;
    scratch.resize(pixels.len(), [0; 4]);
    for pass in 0..capture.blur_passes {
        // Liuli uses 3-, 5-, and 5-pixel boxes, about an 18 px sigma at the default scale.
        let radius = 1 + usize::from(capture.blur_passes == 3 && pass > 0);
        box_blur(pixels, scratch, width as usize, height as usize, radius);
    }
    apply_saturation(bgra, capture.saturation);
    let luminance = bgra
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| 299 * u64::from(p[2]) + 587 * u64::from(p[1]) + 114 * u64::from(p[0]))
        .sum::<u64>() as f32
        / (255_000.0 * width as f32 * height as f32);
    Some(BackdropFrame {
        seq,
        width,
        height,
        screen_x: x,
        screen_y: y,
        screen_w,
        screen_h,
        bgra: std::mem::take(bgra),
        luminance,
    })
}

#[allow(dead_code)] // Retained for renderer callers that use the fixed Liuli boost.
pub(crate) fn boost_vibrancy(bgra: &mut [u8]) {
    apply_saturation(bgra, 1.48);
}

pub(crate) fn apply_saturation(bgra: &mut [u8], saturation: f32) {
    if saturation.is_nan() || saturation <= 1.0 {
        return;
    }
    let boost = saturation.min(2.2) - 1.0;
    for [b, g, r, _] in bgra.as_chunks_mut::<4>().0 {
        let luma = (77 * i32::from(*r) + 150 * i32::from(*g) + 29 * i32::from(*b)) >> 8;
        for channel in [b, g, r] {
            let value = i32::from(*channel);
            let adjustment = ((value - luma) as f32 * boost) as i32;
            *channel = (value + adjustment).clamp(0, 255) as u8;
        }
    }
}

fn grab_tiny(region: ScreenRect, width: u32, height: u32, pixels: &mut Vec<u8>) -> Option<()> {
    unsafe {
        let desktop = GetDC(None);
        if desktop.is_invalid() {
            return None;
        }
        let memory = CreateCompatibleDC(desktop);
        let pixels = if memory.is_invalid() {
            None
        } else {
            let capture = read_dib(desktop, memory, region, width, height, pixels);
            let _ = DeleteDC(memory);
            capture
        };
        ReleaseDC(None, desktop);
        pixels
    }
}

unsafe fn read_dib(
    desktop: HDC,
    memory: HDC,
    region: ScreenRect,
    width: u32,
    height: u32,
    buffer: &mut Vec<u8>,
) -> Option<()> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = ptr::null_mut();
    let bitmap = CreateDIBSection(
        memory,
        &info,
        DIB_RGB_COLORS,
        &mut bits,
        HANDLE::default(),
        0,
    )
    .ok()?;
    let old = SelectObject(memory, bitmap);
    let pixels = if !old.is_invalid() {
        let sampled = !bits.is_null()
            && SetStretchBltMode(memory, HALFTONE) != 0
            && SetBrushOrgEx(memory, 0, 0, None).as_bool()
            && StretchBlt(
                memory,
                0,
                0,
                width as i32,
                height as i32,
                desktop,
                region.x,
                region.y,
                region.width,
                region.height,
                SRCCOPY,
            )
            .as_bool()
            && GdiFlush().as_bool();
        let pixels = sampled.then(|| {
            buffer.clear();
            buffer.extend_from_slice(std::slice::from_raw_parts(
                bits.cast::<u8>(),
                width as usize * height as usize * 4,
            ));
        });
        SelectObject(memory, old);
        pixels
    } else {
        None
    };
    let _ = DeleteObject(bitmap);
    pixels
}

fn box_blur(
    pixels: &mut [[u8; 4]],
    horizontal: &mut [[u16; 4]],
    width: usize,
    height: usize,
    radius: usize,
) {
    let diameter = radius * 2 + 1;
    let area = (diameter * diameter) as u16;
    let neighbor = |center: usize, offset: usize, length: usize| {
        (center + offset).saturating_sub(radius).min(length - 1)
    };
    for (row, sums) in pixels
        .chunks_exact(width)
        .zip(horizontal.chunks_exact_mut(width))
    {
        for (x, sum) in sums.iter_mut().enumerate() {
            *sum = [0; 4];
            for offset in 0..diameter {
                for (total, value) in sum.iter_mut().zip(row[neighbor(x, offset, width)]) {
                    *total += u16::from(value);
                }
            }
        }
    }
    // Delay division to the vertical pass so each pixel rounds only once.
    for y in 0..height {
        for (x, pixel) in pixels[y * width..(y + 1) * width].iter_mut().enumerate() {
            let mut sum = [0; 4];
            for offset in 0..diameter {
                let row = neighbor(y, offset, height) * width;
                for (total, value) in sum.iter_mut().zip(horizontal[row + x]) {
                    *total += value;
                }
            }
            for (value, total) in pixel.iter_mut().zip(sum) {
                *value = ((total + area / 2) / area) as u8;
            }
        }
    }
}

pub struct LuminanceTracker {
    smoothed: Option<f32>,
    pending: Option<Instant>,
    last_sample: Option<Instant>,
    theme: ThemeMode,
}

impl Default for LuminanceTracker {
    fn default() -> Self {
        Self {
            smoothed: None,
            pending: None,
            last_sample: None,
            theme: ThemeMode::Dark,
        }
    }
}

impl LuminanceTracker {
    pub fn theme(&self) -> ThemeMode {
        self.theme
    }

    pub fn suspend(&mut self) {
        self.smoothed = None;
        self.pending = None;
        self.last_sample = None;
    }

    pub fn update(&mut self, luminance: f32, now: Instant) {
        if self
            .last_sample
            .is_some_and(|t| now - t > Duration::from_millis(300))
        {
            self.suspend();
        }
        self.last_sample = Some(now);
        let smooth = self
            .smoothed
            .map_or(luminance, |previous| previous * 0.8 + luminance * 0.2);
        self.smoothed = Some(smooth);
        let candidate = match self.theme {
            ThemeMode::Dark if smooth > 0.64 => ThemeMode::Light,
            ThemeMode::Light if smooth < 0.42 => ThemeMode::Dark,
            _ => {
                self.pending = None;
                return;
            }
        };
        let since = self.pending.get_or_insert(now);
        if now - *since >= Duration::from_secs(3) {
            self.theme = candidate;
            self.pending = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vibrancy_preserves_gray_and_alpha_and_clamps_chroma() {
        let mut pixels = [128, 128, 128, 20, 40, 100, 200, 65, 3, 40, 250, 255, 7];
        boost_vibrancy(&mut pixels);
        assert_eq!(
            pixels,
            [128, 128, 128, 20, 1, 89, 236, 65, 0, 13, 255, 255, 7]
        );
    }

    #[test]
    fn saturation_clamps_without_changing_gray_alpha_or_incomplete_pixels() {
        let original = [128, 128, 128, 20, 40, 100, 200, 65, 7];
        for saturation in [1.0, 0.0, f32::NAN] {
            let mut pixels = original;
            apply_saturation(&mut pixels, saturation);
            assert_eq!(pixels, original);
        }
        let mut pixels = original;
        apply_saturation(&mut pixels, 5.0);
        assert_eq!(pixels, [128, 128, 128, 20, 0, 73, 255, 65, 7]);

        let mut legacy_pixels = [3, 40, 250, 255, 40, 100, 200, 65];
        apply_saturation(&mut legacy_pixels, LEGACY_VIBRANCY);
        assert_eq!(legacy_pixels, [0, 26, 255, 255, 20, 95, 219, 65]);
    }

    #[test]
    fn liuli_blur_mapping_is_bounded_and_monotonic() {
        assert_eq!(liuli_blur(0.0), (4, 3));
        assert_eq!(liuli_blur(4.0), (4, 3));
        assert_eq!(liuli_blur(18.0), (8, 3));
        assert_eq!(liuli_blur(36.0), (14, 3));
        assert_eq!(liuli_blur(f32::INFINITY), (14, 3));
        assert_eq!(liuli_blur(f32::NAN), liuli_blur(18.0));
        for strength in 4..36 {
            let previous = liuli_blur(strength as f32);
            let next = liuli_blur((strength + 1) as f32);
            assert!(next.0 >= previous.0 && next.0 <= previous.0 + 1);
            assert_eq!(next.1, 3);
        }
    }

    #[test]
    fn liuli_low_power_cadence_yields_to_animation() {
        let worker = BackdropWorker {
            control: Arc::default(),
            frame: Arc::default(),
            thread: None,
        };
        let region = Some(ScreenRect {
            x: 0,
            y: 0,
            width: 120,
            height: 48,
        });
        let interval = || {
            let settings = worker.control.settings.lock().unwrap();
            settings.capture.unwrap().interval(settings.animated)
        };
        worker.configure_liuli(region, 18.0, 1.6, false, false);
        assert_eq!(interval(), Duration::from_millis(180));
        worker.configure_liuli(region, 18.0, 1.6, false, true);
        assert_eq!(interval(), Duration::from_millis(750));
        worker.configure_liuli(region, 18.0, 1.6, true, true);
        assert_eq!(interval(), Duration::from_millis(33));
    }

    #[test]
    fn stopping_capture_discards_frame_and_invalidates_inflight_generation() {
        let worker = BackdropWorker {
            control: Arc::default(),
            frame: Arc::default(),
            thread: None,
        };
        let region = ScreenRect {
            x: 0,
            y: 0,
            width: 12,
            height: 12,
        };
        worker.configure(Some(region), 12, false, false);
        let generation = worker.control.settings.lock().unwrap().generation;
        *worker.frame.lock().unwrap() = Some(BackdropFrame {
            seq: 1,
            width: 1,
            height: 1,
            screen_x: 0,
            screen_y: 0,
            screen_w: 12,
            screen_h: 12,
            bgra: vec![0; 4],
            luminance: 0.,
        });
        worker.configure(None, 12, false, false);
        assert!(worker.frame.lock().unwrap().is_none());
        assert_ne!(
            worker.control.settings.lock().unwrap().generation,
            generation
        );
    }

    #[test]
    fn two_box_passes_soften_an_impulse_with_clamped_edges() {
        let mut pixels = [[0; 4], [243; 4], [0; 4]];
        let mut scratch = [[0; 4]; 3];
        box_blur(&mut pixels, &mut scratch, 3, 1, 1);
        assert_eq!(pixels, [[81; 4]; 3]);
        box_blur(&mut pixels, &mut scratch, 3, 1, 1);
        assert_eq!(pixels, [[81; 4]; 3]);

        let mut edge = [[243, 243, 243, 255], [0, 0, 0, 255]];
        box_blur(&mut edge, &mut scratch[..2], 1, 2, 1);
        assert_eq!(edge, [[162, 162, 162, 255], [81, 81, 81, 255]]);

        let mut edge = [[250, 250, 250, 255], [0, 0, 0, 255]];
        box_blur(&mut edge, &mut scratch[..2], 2, 1, 2);
        assert_eq!(edge, [[150, 150, 150, 255], [100, 100, 100, 255]]);
    }

    #[test]
    fn adaptive_theme_requires_three_continuous_seconds_in_each_direction() {
        let mut tracker = LuminanceTracker::default();
        let start = Instant::now();
        let time = |sample: u64| start + Duration::from_millis(sample * 100);
        for sample in 0..30 {
            tracker.update(0.9, time(sample));
            assert_eq!(tracker.theme(), ThemeMode::Dark);
        }
        tracker.update(0.9, time(30));
        assert_eq!(tracker.theme(), ThemeMode::Light);
        for sample in 31..45 {
            tracker.update(0.51, time(sample));
            assert_eq!(tracker.theme(), ThemeMode::Light);
        }
        tracker.suspend();
        for sample in 45..74 {
            tracker.update(0.1, time(sample));
        }
        tracker.update(0.1, time(78));
        assert_eq!(tracker.theme(), ThemeMode::Light);
        for sample in 79..108 {
            tracker.update(0.1, time(sample));
            assert_eq!(tracker.theme(), ThemeMode::Light);
        }
        tracker.update(0.1, time(108));
        assert_eq!(tracker.theme(), ThemeMode::Dark);
    }
}
