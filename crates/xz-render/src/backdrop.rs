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

#[derive(Clone, Copy, Eq, PartialEq)]
struct Capture {
    region: ScreenRect,
    downscale: u32,
    vibrancy: bool,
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
            vibrancy,
        });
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
            settings = control.wake.wait(settings).unwrap();
            continue;
        };
        let now = Instant::now();
        let interval = Duration::from_millis(if settings.animated { 33 } else { 100 });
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
    scratch: &mut Vec<u8>,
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
    scratch.resize(bgra.len(), 0);
    box_blur(bgra, scratch, width as usize, height as usize);
    box_blur(scratch, bgra, width as usize, height as usize);
    if capture.vibrancy {
        boost_vibrancy(bgra);
    }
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

pub(crate) fn boost_vibrancy(bgra: &mut [u8]) {
    for [b, g, r, _] in bgra.as_chunks_mut::<4>().0 {
        let luma = (77 * i32::from(*r) + 150 * i32::from(*g) + 29 * i32::from(*b)) >> 8;
        for channel in [b, g, r] {
            *channel = ((i32::from(*channel) - luma) * 5 / 4 + luma).clamp(0, 255) as u8;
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

fn box_blur(input: &[u8], output: &mut [u8], width: usize, height: usize) {
    for y in 0..height {
        for x in 0..width {
            let mut sum = [0u16; 4];
            for row in [y.saturating_sub(1), y, (y + 1).min(height - 1)] {
                for column in [x.saturating_sub(1), x, (x + 1).min(width - 1)] {
                    let i = (row * width + column) * 4;
                    for (channel, value) in sum.iter_mut().zip(&input[i..i + 4]) {
                        *channel += u16::from(*value);
                    }
                }
            }
            let i = (y * width + x) * 4;
            for (pixel, sum) in output[i..i + 4].iter_mut().zip(sum) {
                *pixel = ((sum + 4) / 9) as u8;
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
            [128, 128, 128, 20, 20, 95, 219, 65, 0, 26, 255, 255, 7]
        );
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
        let mut input = [0; 12];
        input[4..8].fill(243);
        let (mut first, mut second) = ([0; 12], [0; 12]);
        box_blur(&input, &mut first, 3, 1);
        box_blur(&first, &mut second, 3, 1);
        assert_eq!(first, [81; 12]);
        assert_eq!(second, first);
        let edge = [243, 243, 243, 255, 0, 0, 0, 255];
        let mut result = [0; 8];
        box_blur(&edge, &mut result, 2, 1);
        assert_eq!(result, [162, 162, 162, 255, 81, 81, 81, 255]);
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
