//! D3D11 desktop capture and a GPU-resident wallpaper for one widget surface.
#![allow(dead_code, reason = "render entry points are wired by the UI branch")]

use std::{
    env,
    os::windows::ffi::OsStrExt,
    path::PathBuf,
    ptr,
    time::{Duration, Instant},
};

use windows::{
    core::{Interface, Result, PCWSTR},
    Win32::{
        Foundation::{E_FAIL, GENERIC_READ, RECT, RPC_E_CHANGED_MODE},
        Graphics::{
            Direct3D11::{
                ID3D11Device, ID3D11DeviceContext, ID3D11ShaderResourceView, ID3D11Texture2D,
                D3D11_BIND_SHADER_RESOURCE, D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION,
                D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
                D3D11_USAGE_IMMUTABLE,
            },
            Dxgi::{
                Common::{
                    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_ROTATION, DXGI_MODE_ROTATION_IDENTITY,
                    DXGI_SAMPLE_DESC,
                },
                IDXGIDevice, IDXGIOutput1, IDXGIOutputDuplication, IDXGIResource,
                DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
            },
            Gdi::{
                GetMonitorInfoW, GetSysColor, MonitorFromRect, COLOR_BACKGROUND, HMONITOR,
                MONITORINFO, MONITOR_DEFAULTTONEAREST,
            },
            Imaging::{
                CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICImagingFactory,
                WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant,
                WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand, WICRect,
            },
        },
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
            COINIT_MULTITHREADED,
        },
        UI::{
            HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE},
            WindowsAndMessaging::{
                SystemParametersInfoW, SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
            },
        },
    },
};

const FADE_SECONDS: f32 = 0.22;
const THUMB_WIDTH: usize = 64;
const THUMB_HEIGHT: usize = 36;
const RETRY_START: Duration = Duration::from_millis(250);
const RETRY_LIMIT: Duration = Duration::from_secs(4);
const WALLPAPER_CACHE_SIZE: usize = 2;

pub(crate) struct BackdropSample {
    pub live_srv: Option<ID3D11ShaderResourceView>,
    pub wallpaper_srv: Option<ID3D11ShaderResourceView>,
    pub live_blend: f32,
    pub monitor_rect: [i32; 4],
    pub has_new_frame: bool,
    pub luminance: f32,
    // Duplication stores rotated outputs in unrotated textures. Wallpaper is upright.
    pub(crate) live_rotation: DXGI_MODE_ROTATION,
}

#[derive(Default)]
pub(crate) struct GpuBackdrop {
    device: Option<ID3D11Device>,
    monitor: Option<Monitor>,
    capture: Option<LiveCapture>,
    live: Option<LiveTexture>,
    wallpapers: Vec<(Monitor, Wallpaper)>,
    retry_at: Option<Instant>,
    retry_delay: Option<Duration>,
    fade: f32,
    luminance: Option<f32>,
}

impl GpuBackdrop {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Use the immediate context of `device` on the render thread. Coordinates are
    /// desktop physical pixels, and `dt` is elapsed seconds since the previous sample.
    pub(crate) fn acquire(
        &mut self,
        device: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        widget_phys_rect: [i32; 4],
        want_live: bool,
        dt: f32,
    ) -> BackdropSample {
        if self.device.as_ref() != Some(device) {
            *self = Self {
                device: Some(device.clone()),
                ..Self::default()
            };
        }
        let monitor = Monitor::nearest(widget_phys_rect);
        if monitor != self.monitor {
            let switching_monitors = self.monitor.is_some();
            self.release_live();
            if switching_monitors {
                self.retry_at = Some(Instant::now() + RETRY_START);
            }
            self.monitor = monitor;
            if let Some(monitor) = monitor {
                let wallpaper = if let Some(index) = self
                    .wallpapers
                    .iter()
                    .position(|(cached, _)| *cached == monitor)
                {
                    self.wallpapers.remove(index).1
                } else {
                    // Bound retained GPU memory and reuse both sides of a monitor seam.
                    self.wallpapers
                        .retain(|(cached, _)| cached.handle != monitor.handle);
                    if self.wallpapers.len() == WALLPAPER_CACHE_SIZE {
                        self.wallpapers.remove(0);
                    }
                    Wallpaper::load(device, monitor.size())
                };
                self.wallpapers.push((monitor, wallpaper));
            }
        }

        let mut has_new_frame = false;
        if want_live {
            let now = Instant::now();
            if let Some(monitor) = self.monitor {
                if self.capture.is_none()
                    && self.fade == 0.0
                    && self.retry_at.is_none_or(|at| now >= at)
                {
                    match LiveCapture::new(device, monitor.handle) {
                        Ok(capture) => self.capture = Some(capture),
                        Err(_) => self.back_off(now),
                    }
                }
                if let Some(capture) = &mut self.capture {
                    match capture.poll(device, ctx, &mut self.live) {
                        Ok(new_frame) => {
                            has_new_frame = new_frame;
                            if new_frame {
                                self.retry_at = None;
                                self.retry_delay = None;
                            }
                        }
                        // ACCESS_LOST and other failures drop the duplication. Its last
                        // independent GPU copy remains available for the outgoing fade.
                        Err(_) => self.back_off(now),
                    }
                }
            }
        } else {
            self.capture = None;
        }
        let live_ready = self.capture.as_ref().is_some_and(|capture| capture.ready);
        self.fade = advance_fade(self.fade, live_ready, dt);
        if !want_live && self.fade == 0.0 {
            self.live = None;
        }

        let monitor_rect = monitor.map_or(widget_phys_rect, |m| m.rect);
        let wallpaper = self
            .wallpapers
            .last()
            .filter(|(cached, _)| Some(*cached) == monitor)
            .map(|(_, wallpaper)| wallpaper);
        let target_luminance = wallpaper.map_or(0.5, |wallpaper| {
            wallpaper.luminance(widget_phys_rect, monitor_rect)
        });
        let previous = self.luminance.unwrap_or(target_luminance);
        let luminance =
            previous + (target_luminance - previous) * (1.0 - (-sane_dt(dt) / FADE_SECONDS).exp());
        self.luminance = Some(luminance);

        BackdropSample {
            live_srv: self.live.as_ref().map(|live| live.srv.clone()),
            wallpaper_srv: wallpaper.and_then(|wallpaper| wallpaper.srv.clone()),
            live_blend: smoothstep(self.fade),
            monitor_rect,
            has_new_frame,
            luminance,
            live_rotation: self
                .live
                .as_ref()
                .map_or(DXGI_MODE_ROTATION_IDENTITY, |live| live.rotation),
        }
    }

    /// Lightweight zero-copy check for unfocused/idle visible surfaces.
    /// Returns `true` only when the desktop behind the widget actually produced a new frame,
    /// switched monitors, or is mid-crossfade — letting static desktops skip full rendering.
    pub(crate) fn poll_live_update(
        &mut self,
        device: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        widget_phys_rect: [i32; 4],
    ) -> bool {
        if self.device.as_ref() != Some(device) {
            return true;
        }
        let monitor = Monitor::nearest(widget_phys_rect);
        if monitor != self.monitor {
            return true;
        }
        if self.fade > 0.0 && self.fade < 1.0 {
            return true;
        }
        let Some(monitor) = self.monitor else {
            return false;
        };
        let now = Instant::now();
        if self.capture.is_none() {
            if self.retry_at.is_some_and(|at| now < at) {
                return false;
            }
            match LiveCapture::new(device, monitor.handle) {
                Ok(mut capture) => {
                    let copied = match capture.poll(device, ctx, &mut self.live) {
                        Ok(new_frame) => new_frame,
                        Err(_) => {
                            self.back_off(now);
                            return false;
                        }
                    };
                    self.capture = Some(capture);
                    if copied {
                        self.retry_at = None;
                        self.retry_delay = None;
                        return true;
                    }
                    return false;
                }
                Err(_) => {
                    self.back_off(now);
                    return false;
                }
            }
        }
        if let Some(capture) = &mut self.capture {
            match capture.poll(device, ctx, &mut self.live) {
                Ok(true) => {
                    self.retry_at = None;
                    self.retry_delay = None;
                    return true;
                }
                Ok(false) => return false,
                Err(_) => {
                    self.back_off(now);
                    return true;
                }
            }
        }
        false
    }

    /// Dormant callers can release capture immediately. Visible callers can pass
    /// `want_live = false` and continue sampling through the fade instead.
    pub(crate) fn release_live(&mut self) {
        self.capture = None;
        self.live = None;
        self.retry_at = None;
        self.retry_delay = None;
        self.fade = 0.0;
    }

    fn back_off(&mut self, now: Instant) {
        self.capture = None;
        let delay = self
            .retry_delay
            .map_or(RETRY_START, |delay| (delay * 2).min(RETRY_LIMIT));
        self.retry_at = Some(now + delay);
        self.retry_delay = Some(delay);
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Monitor {
    handle: HMONITOR,
    rect: [i32; 4],
}

impl Monitor {
    fn nearest([left, top, right, bottom]: [i32; 4]) -> Option<Self> {
        let widget = RECT {
            left,
            top,
            right,
            bottom,
        };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let (handle, found) = unsafe {
            let old_dpi = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE);
            let handle = MonitorFromRect(&widget, MONITOR_DEFAULTTONEAREST);
            let found = !handle.0.is_null() && GetMonitorInfoW(handle, &mut info).as_bool();
            if !old_dpi.0.is_null() {
                SetThreadDpiAwarenessContext(old_dpi);
            }
            (handle, found)
        };
        let RECT {
            left,
            top,
            right,
            bottom,
        } = info.rcMonitor;
        (found && right > left && bottom > top).then_some(Self {
            handle,
            rect: [left, top, right, bottom],
        })
    }

    fn size(self) -> [u32; 2] {
        [
            self.rect[2].abs_diff(self.rect[0]),
            self.rect[3].abs_diff(self.rect[1]),
        ]
    }
}

struct LiveCapture {
    duplication: IDXGIOutputDuplication,
    rotation: DXGI_MODE_ROTATION,
    ready: bool,
}

struct LiveTexture {
    texture: ID3D11Texture2D,
    srv: ID3D11ShaderResourceView,
    size: [u32; 2],
    rotation: DXGI_MODE_ROTATION,
}

impl LiveCapture {
    fn new(device: &ID3D11Device, monitor: HMONITOR) -> Result<Self> {
        unsafe {
            // DuplicateOutput requires the adapter that owns this D3D11 device.
            // If the requested monitor is wired to another adapter, use wallpaper.
            let adapter = device.cast::<IDXGIDevice>()?.GetAdapter()?;
            for index in 0.. {
                let output = adapter.EnumOutputs(index)?;
                if output
                    .GetDesc()
                    .is_ok_and(|desc| desc.Monitor == monitor && desc.AttachedToDesktop.as_bool())
                {
                    let duplication = output.cast::<IDXGIOutput1>()?.DuplicateOutput(device)?;
                    let rotation = duplication.GetDesc().Rotation;
                    return Ok(Self {
                        duplication,
                        rotation,
                        ready: false,
                    });
                }
            }
            Err(E_FAIL.into())
        }
    }

    fn poll(
        &mut self,
        device: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        live: &mut Option<LiveTexture>,
    ) -> Result<bool> {
        let mut latest_copied = false;
        // Drain up to 3 queued DXGI desktop frames so fast window drags or high-Hz videos
        // always refract the newest compositor frame without 1-2 frame lag.
        for _ in 0..3 {
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut desktop_resource = None;
            match unsafe {
                self.duplication
                    .AcquireNextFrame(0, &mut info, &mut desktop_resource)
            } {
                Ok(()) => {}
                Err(error) if error.code() == DXGI_ERROR_WAIT_TIMEOUT => break,
                Err(error) => return Err(error),
            }

            let copied = if self.ready && info.LastPresentTime == 0 {
                // DXGI can wake for a hardware-cursor update alone.
                Ok(false)
            } else {
                self.copy(device, ctx, desktop_resource.as_ref(), live)
            };
            // Release on both successful and failed copies, before reporting an error.
            let released = unsafe { self.duplication.ReleaseFrame() };
            let copied = copied?;
            released?;
            self.ready |= copied;
            latest_copied |= copied;
            if info.AccumulatedFrames <= 1 {
                break;
            }
        }
        Ok(latest_copied)
    }

    fn copy(
        &self,
        device: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        resource: Option<&IDXGIResource>,
        live: &mut Option<LiveTexture>,
    ) -> Result<bool> {
        let source = resource.ok_or(E_FAIL)?.cast::<ID3D11Texture2D>()?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { source.GetDesc(&mut desc) };
        let size = [desc.Width, desc.Height];
        if live
            .as_ref()
            .is_none_or(|live| live.size != size || live.rotation != self.rotation)
        {
            let (texture, srv) = backdrop_texture(device, size, None)?;
            *live = Some(LiveTexture {
                texture,
                srv,
                size,
                rotation: self.rotation,
            });
        }
        let live = live.as_ref().ok_or(E_FAIL)?;
        unsafe { ctx.CopyResource(&live.texture, &source) };
        Ok(true)
    }
}

fn backdrop_texture(
    device: &ID3D11Device,
    [width, height]: [u32; 2],
    pixels: Option<&[u8]>,
) -> Result<(ID3D11Texture2D, ID3D11ShaderResourceView)> {
    let initial = pixels.map(|pixels| D3D11_SUBRESOURCE_DATA {
        pSysMem: pixels.as_ptr().cast(),
        SysMemPitch: width * 4,
        SysMemSlicePitch: 0,
    });
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: if initial.is_some() {
            D3D11_USAGE_IMMUTABLE
        } else {
            D3D11_USAGE_DEFAULT
        },
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        ..Default::default()
    };
    unsafe {
        let mut texture = None;
        device.CreateTexture2D(
            &desc,
            initial.as_ref().map(ptr::from_ref),
            Some(&mut texture),
        )?;
        let texture = texture.ok_or(E_FAIL)?;
        let mut srv = None;
        device.CreateShaderResourceView(&texture, None, Some(&mut srv))?;
        Ok((texture, srv.ok_or(E_FAIL)?))
    }
}

struct Wallpaper {
    srv: Option<ID3D11ShaderResourceView>,
    thumbnail: Vec<f32>,
}

impl Wallpaper {
    fn load(device: &ID3D11Device, size: [u32; 2]) -> Self {
        if let Ok((pixels, thumbnail)) = decode_wallpaper(size) {
            if let Ok((_, srv)) = backdrop_texture(device, size, Some(&pixels)) {
                return Self {
                    srv: Some(srv),
                    thumbnail,
                };
            }
        }
        let [r, g, b, _] = unsafe { GetSysColor(COLOR_BACKGROUND) }.to_le_bytes();
        let bgra = [b, g, r, 255];
        Self {
            srv: backdrop_texture(device, [1, 1], Some(&bgra))
                .ok()
                .map(|(_, srv)| srv),
            thumbnail: vec![bgra_luma(&bgra); THUMB_WIDTH * THUMB_HEIGHT],
        }
    }

    fn luminance(&self, widget: [i32; 4], monitor: [i32; 4]) -> f32 {
        let uv0 = monitor_uv([f64::from(widget[0]), f64::from(widget[1])], monitor);
        let uv1 = monitor_uv([f64::from(widget[2]), f64::from(widget[3])], monitor);
        let interval = |axis: usize, size: usize| {
            let start = uv0[axis].clamp(0.0, (size - 1) as f64 / size as f64) * size as f64;
            let end = uv1[axis].clamp(0.0, 1.0) * size as f64;
            (start as f32, end.max(start + 0.001) as f32)
        };
        let (left, right) = interval(0, THUMB_WIDTH);
        let (top, bottom) = interval(1, THUMB_HEIGHT);
        let mut total = 0.0;
        for y in top.floor() as usize..bottom.ceil() as usize {
            let row_weight = bottom.min(y as f32 + 1.0) - top.max(y as f32);
            for x in left.floor() as usize..right.ceil() as usize {
                let col_weight = right.min(x as f32 + 1.0) - left.max(x as f32);
                total += self.thumbnail[y * THUMB_WIDTH + x] * row_weight * col_weight;
            }
        }
        (total / ((right - left) * (bottom - top))).clamp(0.0, 1.0)
    }
}

struct ComInitialization(bool);

impl ComInitialization {
    fn enter() -> Result<Self> {
        let status = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if status == RPC_E_CHANGED_MODE {
            return Ok(Self(false));
        }
        status.ok()?;
        Ok(Self(true))
    }
}

impl Drop for ComInitialization {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

fn decode_wallpaper([width, height]: [u32; 2]) -> Result<(Vec<u8>, Vec<f32>)> {
    if width.max(height) > D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION {
        return Err(E_FAIL.into());
    }
    let _com = ComInitialization::enter()?;
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let mut path = [0u16; 260]; // SPI_GETDESKWALLPAPER is limited to MAX_PATH.
        let queried = SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            path.len() as u32,
            Some(path.as_mut_ptr().cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok();
        let open = |path: &[u16]| {
            wic.CreateDecoderFromFilename(
                PCWSTR(path.as_ptr()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
        };
        let decoder = match (queried && path[0] != 0 && path.contains(&0)).then(|| open(&path)) {
            Some(Ok(decoder)) => decoder,
            _ => {
                let path = PathBuf::from(env::var_os("APPDATA").ok_or(E_FAIL)?)
                    .join(r"Microsoft\Windows\Themes\TranscodedWallpaper");
                let path: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
                open(&path)?
            }
        };
        let frame = decoder.GetFrame(0)?;
        let (mut source_width, mut source_height) = (0, 0);
        frame.GetSize(&mut source_width, &mut source_height)?;
        if source_width.min(source_height) == 0 || source_width.max(source_height) > i32::MAX as u32
        {
            return Err(E_FAIL.into());
        }
        let converter = wic.CreateFormatConverter()?;
        converter.Initialize(
            &frame,
            &GUID_WICPixelFormat32bppBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let [x, y, w, h] = cover_crop([source_width, source_height], [width, height]);
        let clip = wic.CreateBitmapClipper()?;
        clip.Initialize(
            &converter,
            &WICRect {
                X: x as i32,
                Y: y as i32,
                Width: w as i32,
                Height: h as i32,
            },
        )?;
        let scaler = wic.CreateBitmapScaler()?;
        scaler.Initialize(&clip, width, height, WICBitmapInterpolationModeFant)?;
        let mut pixels = vec![0; width as usize * height as usize * 4];
        scaler.CopyPixels(ptr::null(), width * 4, &mut pixels)?;

        let thumb_scaler = wic.CreateBitmapScaler()?;
        thumb_scaler.Initialize(
            &clip,
            THUMB_WIDTH as u32,
            THUMB_HEIGHT as u32,
            WICBitmapInterpolationModeFant,
        )?;
        let mut thumb = [0; THUMB_WIDTH * THUMB_HEIGHT * 4];
        thumb_scaler.CopyPixels(ptr::null(), (THUMB_WIDTH * 4) as u32, &mut thumb)?;
        Ok((
            pixels,
            thumb.as_chunks::<4>().0.iter().map(bgra_luma).collect(),
        ))
    }
}

fn bgra_luma(bgra: &[u8; 4]) -> f32 {
    (0.2126 * f32::from(bgra[2]) + 0.7152 * f32::from(bgra[1]) + 0.0722 * f32::from(bgra[0]))
        / 255.0
}

fn cover_crop([sw, sh]: [u32; 2], [tw, th]: [u32; 2]) -> [u32; 4] {
    let (sw, sh, tw, th) = (u64::from(sw), u64::from(sh), u64::from(tw), u64::from(th));
    let width = sw.min((sh * tw / th).max(1));
    let height = sh.min((sw * th / tw).max(1));
    [
        ((sw - width) / 2) as u32,
        ((sh - height) / 2) as u32,
        width as u32,
        height as u32,
    ]
}

fn monitor_uv([x, y]: [f64; 2], [left, top, right, bottom]: [i32; 4]) -> [f64; 2] {
    [
        (x - f64::from(left)) / f64::from(right.abs_diff(left).max(1)),
        (y - f64::from(top)) / f64::from(bottom.abs_diff(top).max(1)),
    ]
}

fn sane_dt(dt: f32) -> f32 {
    if dt.is_finite() {
        dt.max(0.0)
    } else {
        0.0
    }
}

fn advance_fade(progress: f32, live: bool, dt: f32) -> f32 {
    let direction = if live { 1.0 } else { -1.0 };
    (progress + direction * (sane_dt(dt) / FADE_SECONDS)).clamp(0.0, 1.0)
}

fn smoothstep(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_uv_preserves_pixel_centers_at_each_dpi() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let origin = [120.0 * scale, 80.0 * scale];
            let uv = monitor_uv([origin[0] + 0.5, origin[1] + 0.5], [0, 0, 1920, 1080]);
            assert_eq!(uv, [(origin[0] + 0.5) / 1920.0, (origin[1] + 0.5) / 1080.0]);
        }
        assert_eq!(
            monitor_uv([-1279.5, -239.5], [-1280, -240, 0, 784]),
            [0.5 / 1280.0, 0.5 / 1024.0]
        );
    }

    #[test]
    fn fade_clamps_and_reverses_without_a_jump() {
        let progress = advance_fade(0.0, true, FADE_SECONDS * 0.5);
        assert_eq!(smoothstep(progress), 0.5);
        assert_eq!(advance_fade(progress, false, 0.0), progress);
        assert_eq!(advance_fade(progress, true, 1.0), 1.0);
        assert_eq!(advance_fade(progress, false, 1.0), 0.0);
        assert_eq!(advance_fade(progress, false, f32::NAN), progress);
    }

    #[test]
    fn cover_fit_crops_the_long_axis_around_the_center() {
        assert_eq!(cover_crop([4000, 3000], [1920, 1080]), [0, 375, 4000, 2250]);
        assert_eq!(
            cover_crop([4000, 2000], [1080, 1920]),
            [1437, 0, 1125, 2000]
        );
        assert_eq!(cover_crop([1920, 1080], [3840, 2160]), [0, 0, 1920, 1080]);
        assert_eq!(cover_crop([1, 16], [100, 1]), [0, 7, 1, 1]);
    }
}
