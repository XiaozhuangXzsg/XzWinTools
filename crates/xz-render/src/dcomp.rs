#[path = "panel_icons.rs"]
mod panel_icons;
use crate::{
    backdrop::{BackdropFrame, ScreenRect},
    geometry::{flush_notch, radii, Rect, KAPPA},
    gpu_backdrop::GpuBackdrop,
    liquid_shader::{LiquidGlassParams, LiquidGlassPipeline},
};
pub(crate) use panel_icons::Icon;
use panel_icons::PanelIcons;
use windows::{
    core::{w, Error, Interface, Result},
    Foundation::Numerics::Matrix3x2,
    Win32::{
        Foundation::{BOOL, E_FAIL, HMODULE, HWND},
        Graphics::{
            Direct2D::{Common::*, *},
            Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_DRIVER_TYPE_WARP},
            Direct3D11::{
                D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11RenderTargetView,
                ID3D11Texture2D, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
            },
            DirectComposition::{
                DCompositionCreateDevice, IDCompositionDevice, IDCompositionEffectGroup,
                IDCompositionScaleTransform, IDCompositionTarget, IDCompositionVisual,
            },
            DirectWrite::*,
            Dxgi::{Common::*, *},
            Imaging::*,
        },
        System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
    },
};
use xz_core::{FontPreset, GpuPreference, NotchGeometry, PeripheralKind};

const COLOR_FORMAT: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM;

#[derive(Clone, Copy)]
pub enum Font {
    Small,
    Ui,
    Title,
    Mono,
    Clock,
    MicroMono,
    BoldMono,
    LyricPeek,
    LyricHero,
}

pub(crate) const SHELL_FEATHER_MARGIN: f32 = 9.;

#[derive(Default)]
pub(crate) struct GlassStyle {
    pub is_liquid: bool,
    pub light: bool,
    pub refraction: f32,
    pub bevel_top: D2D1_COLOR_F,
    pub bevel_bottom: D2D1_COLOR_F,
    pub glint_color: D2D1_COLOR_F,
    pub tint: D2D1_COLOR_F,
    pub outline: D2D1_COLOR_F,
    pub rim_top: D2D1_COLOR_F,
    pub rim_bottom: D2D1_COLOR_F,
}

#[derive(Clone, Copy, Debug)]
pub struct GpuLiquidFeedback {
    pub luminance: f32,
    pub live_blend: f32,
}

pub struct Graphics {
    pub active_gpu_name: String,
    pub ctx: ID2D1DeviceContext,
    pub factory: ID2D1Factory,
    d3d_device: ID3D11Device,
    d3d_ctx: ID3D11DeviceContext,
    target_rtv: ID3D11RenderTargetView,
    gpu_backdrop: GpuBackdrop,
    liquid_pipeline: Option<LiquidGlassPipeline>,
    brush: ID2D1SolidColorBrush,
    icons: PanelIcons,
    shell: Option<ShellPaths>,
    round_stroke: ID2D1StrokeStyle,
    dash_stroke: ID2D1StrokeStyle,
    album_mask: std::cell::RefCell<Option<([f32; 5], ID2D1Geometry)>>,
    rim: Option<(D2D1_COLOR_F, D2D1_COLOR_F, ID2D1LinearGradientBrush)>,
    bevel: Option<(D2D1_COLOR_F, D2D1_COLOR_F, ID2D1LinearGradientBrush)>,
    sheen: Option<(D2D1_COLOR_F, ID2D1LinearGradientBrush)>,
    glint: Option<(D2D1_COLOR_F, ID2D1RadialGradientBrush)>,
    album_accent: Option<u32>,
    ambient: Option<ID2D1RadialGradientBrush>,
    media_contour: std::cell::RefCell<Option<(u32, ID2D1RadialGradientBrush)>>,
    formats: [IDWriteTextFormat; 9],
    write: IDWriteFactory,
    font_scale: f32,
    bold_text: bool,
    font_preset: FontPreset,
    custom_font_family: String,
    wic: Option<IWICImagingFactory>,
    artwork: Option<ID2D1Bitmap1>,
    artwork_bytes: Vec<u8>,
    icon_cache: std::collections::HashMap<String, ID2D1Bitmap1>,
    backdrop: Option<(u64, ID2D1Bitmap1)>,
    target_bitmap: ID2D1Bitmap1,
    surface_size: D2D_SIZE_U,
    surface_dpi: f32,
    content_layer: Option<ID2D1Bitmap1>,
    swap: IDXGISwapChain1,
    visual: IDCompositionVisual,
    effect_group: Option<IDCompositionEffectGroup>,
    scale_transform: Option<IDCompositionScaleTransform>,
    last_visual_presence: (f32, f32),
    _target: IDCompositionTarget,
    _composition: IDCompositionDevice,
}

struct ShellPaths {
    geometry: [f32; 9],
    fill: ID2D1PathGeometry,
    rim: ID2D1PathGeometry,
}

fn preferred_adapter(preference: GpuPreference) -> Option<IDXGIAdapter> {
    unsafe {
        let adapter = match preference {
            GpuPreference::Auto => return None,
            GpuPreference::LowPower | GpuPreference::HighPerformance => {
                let factory: IDXGIFactory6 = CreateDXGIFactory1().ok()?;
                let hint = if preference == GpuPreference::LowPower {
                    DXGI_GPU_PREFERENCE_MINIMUM_POWER
                } else {
                    DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE
                };
                factory
                    .EnumAdapterByGpuPreference::<IDXGIAdapter1>(0, hint)
                    .ok()?
            }
            GpuPreference::AdapterLuid(target) => {
                let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
                (0..)
                    .map_while(|index| factory.EnumAdapters1(index).ok())
                    .find(|adapter| {
                        adapter.GetDesc1().is_ok_and(|desc| {
                            let luid = (u64::from(desc.AdapterLuid.HighPart as u32) << 32)
                                | u64::from(desc.AdapterLuid.LowPart);
                            luid == target && desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0
                        })
                    })?
            }
        };
        adapter.cast().ok()
    }
}

impl Graphics {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        hwnd: HWND,
        width: u32,
        height: u32,
        dpi: u32,
        gpu_pref: GpuPreference,
        font_scale: f32,
        bold_text: bool,
        font_preset: FontPreset,
        custom_font_family: &str,
    ) -> Result<Self> {
        unsafe {
            let create = |adapter: Option<&IDXGIAdapter>, driver| {
                let mut device: Option<ID3D11Device> = None;
                D3D11CreateDevice(
                    adapter,
                    driver,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    None,
                )?;
                device.ok_or_else(|| Error::from_hresult(E_FAIL))
            };
            let device = preferred_adapter(gpu_pref)
                .and_then(|adapter| create(Some(&adapter), D3D_DRIVER_TYPE_UNKNOWN).ok())
                .map_or_else(
                    || {
                        create(None, D3D_DRIVER_TYPE_HARDWARE)
                            .or_else(|_| create(None, D3D_DRIVER_TYPE_WARP))
                    },
                    Ok,
                )?;
            let dxgi: IDXGIDevice = device.cast()?;
            let adapter = dxgi.GetAdapter()?;
            let desc = adapter.GetDesc()?;
            let active_gpu_name = String::from_utf16_lossy(
                desc.Description
                    .split(|&unit| unit == 0)
                    .next()
                    .unwrap_or_default(),
            )
            .trim()
            .to_owned();
            let factory: IDXGIFactory2 = adapter.GetParent()?;
            let mut swap_desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: width,
                Height: height,
                Format: COLOR_FORMAT,
                Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                Flags: 0,
            };
            let swap = factory
                .CreateSwapChainForComposition(&device, &swap_desc, None)
                .or_else(|_| {
                    swap_desc.SwapEffect = DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL;
                    factory.CreateSwapChainForComposition(&device, &swap_desc, None)
                })?;
            let composition: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
            let target = composition.CreateTargetForHwnd(hwnd, true)?;
            let visual = composition.CreateVisual()?;
            visual.SetContent(&swap)?;
            target.SetRoot(&visual)?;
            composition.Commit()?;

            let d3d_ctx = device.GetImmediateContext()?;
            let backbuffer: ID3D11Texture2D = swap.GetBuffer(0)?;
            let mut target_rtv: Option<ID3D11RenderTargetView> = None;
            device.CreateRenderTargetView(&backbuffer, None, Some(&mut target_rtv))?;
            let target_rtv = target_rtv.ok_or_else(|| Error::from_hresult(E_FAIL))?;
            let liquid_pipeline = LiquidGlassPipeline::new(&device).ok();
            let d2d = D2D1CreateDevice(&dxgi, None)?;
            let ctx = d2d.CreateDeviceContext(
                D2D1_DEVICE_CONTEXT_OPTIONS_ENABLE_MULTITHREADED_OPTIMIZATIONS,
            )?;
            let surface: IDXGISurface = backbuffer.cast()?;
            let bitmap = ctx.CreateBitmapFromDxgiSurface(
                &surface,
                Some(&D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: COLOR_FORMAT,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: dpi as f32,
                    dpiY: dpi as f32,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                    ..Default::default()
                }),
            )?;
            ctx.SetTarget(&bitmap);
            ctx.SetDpi(dpi as f32, dpi as f32);
            ctx.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            ctx.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let factory = ctx.GetFactory()?;
            let brush = ctx.CreateSolidColorBrush(&color(0xF4F6FA, 1.), None)?;
            let icons = PanelIcons::new(&factory)?;
            let stroke = |dash| {
                factory.CreateStrokeStyle(
                    &D2D1_STROKE_STYLE_PROPERTIES {
                        startCap: D2D1_CAP_STYLE_ROUND,
                        endCap: D2D1_CAP_STYLE_ROUND,
                        dashCap: D2D1_CAP_STYLE_ROUND,
                        lineJoin: D2D1_LINE_JOIN_ROUND,
                        dashStyle: dash,
                        miterLimit: 1.,
                        ..Default::default()
                    },
                    None,
                )
            };
            let round_stroke = stroke(D2D1_DASH_STYLE_SOLID)?;
            let dash_stroke = stroke(D2D1_DASH_STYLE_DASH)?;
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let baseline = write.CreateRenderingParams()?;
            let params = write.CreateCustomRenderingParams(
                baseline.GetGamma(),
                1.0,
                baseline.GetClearTypeLevel(),
                baseline.GetPixelGeometry(),
                DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC,
            )?;
            ctx.SetTextRenderingParams(Some(&params));
            let font_scale = font_scale.clamp(0.90, 1.25);
            let formats = Self::build_formats(
                &write,
                font_scale,
                bold_text,
                font_preset,
                custom_font_family,
            )?;
            Ok(Self {
                active_gpu_name,
                ctx,
                factory,
                d3d_device: device,
                d3d_ctx,
                target_rtv,
                gpu_backdrop: GpuBackdrop::new(),
                liquid_pipeline,
                brush,
                icons,
                shell: None,
                round_stroke,
                dash_stroke,
                album_mask: Default::default(),
                rim: None,
                bevel: None,
                sheen: None,
                glint: None,
                album_accent: None,
                ambient: None,
                media_contour: Default::default(),
                formats,
                write,
                font_scale,
                bold_text,
                font_preset,
                custom_font_family: custom_font_family.to_owned(),
                swap,
                visual,
                effect_group: None,
                scale_transform: None,
                last_visual_presence: (1.0, 1.0),
                _target: target,
                _composition: composition,
                wic: CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok(),
                artwork: None,
                artwork_bytes: Vec::new(),
                icon_cache: std::collections::HashMap::new(),
                backdrop: None,
                target_bitmap: bitmap,
                surface_size: D2D_SIZE_U { width, height },
                surface_dpi: dpi as f32,
                content_layer: None,
            })
        }
    }

    pub fn resize(&mut self, width: u32, height: u32, dpi: u32) -> Result<()> {
        let width = width.max(1);
        let height = height.max(1);
        let dpi_f = dpi.max(96) as f32;
        if self.surface_size.width == width
            && self.surface_size.height == height
            && (self.surface_dpi - dpi_f).abs() < 0.5
        {
            return Ok(());
        }
        unsafe {
            self.ctx.SetTarget(None);
            self.content_layer = None;
            self.d3d_ctx.OMSetRenderTargets(None, None);
            // Temporarily replace target_rtv & target_bitmap before ResizeBuffers drops backbuffer ref.
            let dummy_desc = windows::Win32::Graphics::Direct3D11::D3D11_TEXTURE2D_DESC {
                Width: 1,
                Height: 1,
                MipLevels: 1,
                ArraySize: 1,
                Format: COLOR_FORMAT,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: windows::Win32::Graphics::Direct3D11::D3D11_USAGE_DEFAULT,
                BindFlags: windows::Win32::Graphics::Direct3D11::D3D11_BIND_RENDER_TARGET.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let mut dummy_tex: Option<ID3D11Texture2D> = None;
            self.d3d_device
                .CreateTexture2D(&dummy_desc, None, Some(&mut dummy_tex))?;
            let dummy_tex = dummy_tex.ok_or_else(|| Error::from_hresult(E_FAIL))?;
            let mut dummy_rtv: Option<ID3D11RenderTargetView> = None;
            self.d3d_device
                .CreateRenderTargetView(&dummy_tex, None, Some(&mut dummy_rtv))?;
            self.target_rtv = dummy_rtv.ok_or_else(|| Error::from_hresult(E_FAIL))?;
            let dummy_surface: IDXGISurface = dummy_tex.cast()?;
            self.target_bitmap = self.ctx.CreateBitmapFromDxgiSurface(
                &dummy_surface,
                Some(&D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: COLOR_FORMAT,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: dpi_f,
                    dpiY: dpi_f,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                    ..Default::default()
                }),
            )?;
            self.d3d_ctx.Flush();

            self.swap
                .ResizeBuffers(2, width, height, COLOR_FORMAT, DXGI_SWAP_CHAIN_FLAG(0))?;
            let backbuffer: ID3D11Texture2D = self.swap.GetBuffer(0)?;
            let mut target_rtv: Option<ID3D11RenderTargetView> = None;
            self.d3d_device
                .CreateRenderTargetView(&backbuffer, None, Some(&mut target_rtv))?;
            self.target_rtv = target_rtv.ok_or_else(|| Error::from_hresult(E_FAIL))?;
            let surface: IDXGISurface = backbuffer.cast()?;
            let bitmap = self.ctx.CreateBitmapFromDxgiSurface(
                &surface,
                Some(&D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: COLOR_FORMAT,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: dpi_f,
                    dpiY: dpi_f,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                    ..Default::default()
                }),
            )?;
            self.ctx.SetTarget(&bitmap);
            self.ctx.SetDpi(dpi_f, dpi_f);
            self.target_bitmap = bitmap;
            self.surface_size = D2D_SIZE_U { width, height };
            self.surface_dpi = dpi_f;
            self._composition.Commit()?;
            Ok(())
        }
    }

    /// 硬件级 DirectComposition 视觉层透明度与居中弹性缩放（用于悬浮窗打开/关闭丝滑进出场动效）。
    pub fn set_visual_presence(&mut self, opacity: f32, scale: f32, center_px: (f32, f32)) {
        let opacity = opacity.clamp(0.0, 1.0);
        let scale = scale.clamp(0.75, 1.15);
        if (opacity - self.last_visual_presence.0).abs() < 0.002
            && (scale - self.last_visual_presence.1).abs() < 0.001
        {
            return;
        }
        unsafe {
            let neutral = opacity >= 0.998 && (scale - 1.0).abs() < 0.0015;
            if neutral {
                let _ = self.visual.SetEffect(None);
                let _ = self.visual.SetTransform(None);
            } else {
                if self.effect_group.is_none() {
                    self.effect_group = self._composition.CreateEffectGroup().ok();
                }
                if let Some(eg) = &self.effect_group {
                    let _ = eg.SetOpacity2(opacity);
                    let _ = self.visual.SetEffect(eg);
                }
                if self.scale_transform.is_none() {
                    self.scale_transform = self._composition.CreateScaleTransform().ok();
                }
                if let Some(st) = &self.scale_transform {
                    let _ = st.SetCenterX2(center_px.0);
                    let _ = st.SetCenterY2(center_px.1);
                    let _ = st.SetScaleX2(scale);
                    let _ = st.SetScaleY2(scale);
                    let _ = self.visual.SetTransform(st);
                }
            }
            let _ = self._composition.Commit();
        }
        self.last_visual_presence = (opacity, scale);
    }

    pub fn fill_rect(&self, rect: Rect, fill: D2D1_COLOR_F) {
        unsafe {
            self.brush.SetColor(&fill);
            self.ctx.FillRectangle(&d2rect(rect), &self.brush);
        }
    }

    pub fn fill_circle(&self, cx: f32, cy: f32, r: f32, fill: D2D1_COLOR_F) {
        unsafe {
            self.brush.SetColor(&fill);
            self.ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: point(cx, cy),
                    radiusX: r,
                    radiusY: r,
                },
                &self.brush,
            );
        }
    }

    pub fn stroke_circle(&self, cx: f32, cy: f32, r: f32, width: f32, stroke: D2D1_COLOR_F) {
        unsafe {
            self.brush.SetColor(&stroke);
            self.ctx.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: point(cx, cy),
                    radiusX: r,
                    radiusY: r,
                },
                &self.brush,
                width,
                Some(&self.round_stroke),
            );
        }
    }

    pub fn border_width(&self, rect: Rect, radius: f32, width: f32, fill: D2D1_COLOR_F) {
        unsafe {
            self.brush.SetColor(&fill);
            self.ctx.DrawRoundedRectangle(
                &rounded(rect, radius),
                &self.brush,
                width,
                &self.round_stroke,
            );
        }
    }

    pub fn rebuild_fonts(
        &mut self,
        font_scale: f32,
        bold_text: bool,
        font_preset: FontPreset,
        custom_font_family: &str,
    ) -> Result<()> {
        let font_scale = font_scale.clamp(0.90, 1.25);
        if (self.font_scale - font_scale).abs() <= f32::EPSILON
            && self.bold_text == bold_text
            && self.font_preset == font_preset
            && self.custom_font_family == custom_font_family
        {
            return Ok(());
        }
        self.formats = Self::build_formats(
            &self.write,
            font_scale,
            bold_text,
            font_preset,
            custom_font_family,
        )?;
        self.font_scale = font_scale;
        self.bold_text = bold_text;
        self.font_preset = font_preset;
        self.custom_font_family = custom_font_family.to_owned();
        Ok(())
    }

    fn build_formats(
        write: &IDWriteFactory,
        scale: f32,
        bold_text: bool,
        preset: FontPreset,
        custom: &str,
    ) -> Result<[IDWriteTextFormat; 9]> {
        unsafe {
            let mut collection: Option<IDWriteFontCollection> = None;
            let _ = write.GetSystemFontCollection(&mut collection, false);
            let installed = |family| {
                let mut found = BOOL(0);
                collection.as_ref().is_some_and(|fonts| {
                    fonts.FindFamilyName(family, &mut 0, &mut found).is_ok() && found.as_bool()
                })
            };
            let mono = if installed(w!("Cascadia Mono")) {
                w!("Cascadia Mono")
            } else {
                w!("Consolas")
            };
            let yahei = w!("Microsoft YaHei UI");
            let segoe = w!("Segoe UI");
            let variable = w!("Segoe UI Variable Text");
            let noto = w!("Noto Sans SC");
            let custom_wide: Vec<_> = custom.encode_utf16().chain([0]).collect();
            let custom_name = windows::core::PCWSTR(custom_wide.as_ptr());
            let ui = match preset {
                FontPreset::ModernMix if installed(variable) => variable,
                FontPreset::ModernMix => segoe,
                FontPreset::NotoSans if installed(noto) => noto,
                FontPreset::Custom
                    if !custom.is_empty() && !custom.contains('\0') && installed(custom_name) =>
                {
                    custom_name
                }
                _ => yahei,
            };
            let fallback = |is_mono| -> Result<IDWriteFontFallback> {
                let write2: IDWriteFactory2 = write.cast()?;
                let builder = write2.CreateFontFallbackBuilder()?;
                let add = |first, last, families: &[windows::core::PCWSTR]| {
                    let names: Vec<_> = families.iter().map(|name| name.0).collect();
                    builder.AddMapping(
                        &[DWRITE_UNICODE_RANGE { first, last }],
                        &names,
                        collection.as_ref(),
                        windows::core::PCWSTR::null(),
                        windows::core::PCWSTR::null(),
                        1.0,
                    )
                };
                if is_mono {
                    add(0, 0x2fff, &[mono])?;
                    if preset == FontPreset::ModernMix || preset == FontPreset::NotoSans {
                        add(0x3000, 0x10ffff, &[noto, yahei])?;
                    }
                } else {
                    match preset {
                        FontPreset::ModernMix => {
                            add(0, 0x2fff, &[variable, segoe])?;
                            add(0x3000, 0x10ffff, &[noto, yahei])?;
                        }
                        FontPreset::NotoSans => add(0, 0x10ffff, &[noto, yahei])?,
                        FontPreset::SystemClassic | FontPreset::Custom => {
                            add(0, 0x10ffff, &[yahei])?
                        }
                    }
                }
                if let Ok(system) = write2.GetSystemFontFallback() {
                    builder.AddMappings(&system)?;
                }
                builder.CreateFontFallback()
            };
            let (ui_fallback, mono_fallback) = (fallback(false).ok(), fallback(true).ok());
            let format = |family,
                          size,
                          weight,
                          fallback: Option<&IDWriteFontFallback>|
             -> Result<IDWriteTextFormat> {
                let format = write.CreateTextFormat(
                    family,
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size * scale,
                    w!("zh-CN"),
                )?;
                if let (Some(fallback), Ok(format1)) =
                    (fallback, format.cast::<IDWriteTextFormat1>())
                {
                    let _ = format1.SetFontFallback(fallback);
                }
                format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                let ellipsis = write.CreateEllipsisTrimmingSign(&format)?;
                format.SetTrimming(
                    &DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        ..Default::default()
                    },
                    &ellipsis,
                )?;
                Ok(format)
            };
            let ui_weight = if bold_text {
                DWRITE_FONT_WEIGHT_SEMI_BOLD
            } else {
                DWRITE_FONT_WEIGHT_MEDIUM
            };
            let small_weight = if bold_text {
                DWRITE_FONT_WEIGHT_SEMI_BOLD
            } else {
                DWRITE_FONT_WEIGHT_MEDIUM
            };
            let mono_weight = if bold_text {
                DWRITE_FONT_WEIGHT_BOLD
            } else {
                DWRITE_FONT_WEIGHT_SEMI_BOLD
            };
            let lyric_peek_weight = if bold_text {
                DWRITE_FONT_WEIGHT_BOLD
            } else {
                DWRITE_FONT_WEIGHT_SEMI_BOLD
            };
            Ok([
                format(ui, 12.5, small_weight, ui_fallback.as_ref())?,
                format(ui, 14.0, ui_weight, ui_fallback.as_ref())?,
                format(ui, 17.0, DWRITE_FONT_WEIGHT_BOLD, ui_fallback.as_ref())?,
                format(mono, 13.0, mono_weight, mono_fallback.as_ref())?,
                format(mono, 40.0, DWRITE_FONT_WEIGHT_BOLD, mono_fallback.as_ref())?,
                format(mono, 11.5, mono_weight, mono_fallback.as_ref())?,
                format(mono, 16.5, DWRITE_FONT_WEIGHT_BOLD, mono_fallback.as_ref())?,
                format(ui, 15.5, lyric_peek_weight, ui_fallback.as_ref())?,
                format(ui, 19.5, DWRITE_FONT_WEIGHT_BOLD, ui_fallback.as_ref())?,
            ])
        }
    }

    pub fn begin(&self) {
        unsafe {
            self.ctx.SetTarget(&self.target_bitmap);
            self.ctx.BeginDraw();
            self.ctx.SetTransform(&identity());
            self.ctx.Clear(None);
        }
    }

    /// Starts Direct2D drawing directly over the premultiplied D3D11 liquid glass pass
    /// without clearing the swapchain backbuffer.
    pub fn begin_over_gpu(&self) {
        unsafe {
            self.ctx.SetTarget(&self.target_bitmap);
            self.ctx.BeginDraw();
            self.ctx.SetTransform(&identity());
        }
    }

    /// Renders physical HLSL liquid glass (GPU Gaussian blur, Snell refraction, RGB dispersion,
    /// and Gitee 45-degree opposing diagonal bevel highlights) directly to the composition
    /// swapchain. Must be called BEFORE `begin_over_gpu()`. Returns `None` if unavailable.
    pub fn render_gpu_liquid_glass(
        &mut self,
        widget_phys_rect: [i32; 4],
        want_live: bool,
        dt: f32,
        mut params: LiquidGlassParams,
    ) -> Option<GpuLiquidFeedback> {
        let pipeline = self.liquid_pipeline.as_mut()?;
        let sample = self.gpu_backdrop.acquire(
            &self.d3d_device,
            &self.d3d_ctx,
            widget_phys_rect,
            want_live,
            dt,
        );
        params.surface_size_px = [self.surface_size.width, self.surface_size.height];
        params.monitor_rect = sample.monitor_rect;
        pipeline
            .render(
                &self.d3d_device,
                &self.d3d_ctx,
                &self.target_rtv,
                &sample,
                &params,
            )
            .ok()?;
        Some(GpuLiquidFeedback {
            luminance: sample.luminance,
            live_blend: sample.live_blend,
        })
    }

    pub fn poll_gpu_backdrop(&mut self, widget_phys_rect: [i32; 4]) -> bool {
        if self.liquid_pipeline.is_none() {
            return false;
        }
        self.gpu_backdrop
            .poll_live_update(&self.d3d_device, &self.d3d_ctx, widget_phys_rect)
    }

    pub fn release_gpu_backdrop(&mut self) {
        self.gpu_backdrop.release_live();
    }

    /// Switches rendering to a 1:1 crisp offscreen bitmap so whole-surface elastic bounce can be
    /// composited via GPU high-quality cubic scaling with zero Chinese/English glyph split jitter.
    pub fn begin_content_layer(&mut self) -> Result<bool> {
        if self.surface_size.width == 0 || self.surface_size.height == 0 {
            return Ok(false);
        }
        unsafe {
            if self.content_layer.is_none() {
                let Ok(layer) = self.ctx.CreateBitmap(
                    self.surface_size,
                    None,
                    0,
                    &D2D1_BITMAP_PROPERTIES1 {
                        pixelFormat: D2D1_PIXEL_FORMAT {
                            format: COLOR_FORMAT,
                            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                        },
                        dpiX: self.surface_dpi,
                        dpiY: self.surface_dpi,
                        bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET,
                        ..Default::default()
                    },
                ) else {
                    return Ok(false);
                };
                self.content_layer = Some(layer);
            }
            let Some(layer) = self.content_layer.as_ref() else {
                return Ok(false);
            };
            self.ctx.EndDraw(None, None)?;
            self.ctx.SetTarget(layer);
            self.ctx.BeginDraw();
            self.ctx.SetTransform(&identity());
            self.ctx.Clear(None);
        }
        Ok(true)
    }

    /// Composites the 1:1 offscreen content bitmap back onto the primary target with smooth GPU
    /// cubic elastic scaling around `center` (optionally clipped to `mask`).
    pub fn composite_content_layer(
        &self,
        mask: Option<&ID2D1Geometry>,
        center: (f32, f32),
        bounce_scale: f32,
        opacity: f32,
    ) -> Result<()> {
        self.composite_content_layer_offset(mask, center, (0., 0.), bounce_scale, opacity)
    }

    /// Composites the 1:1 offscreen content bitmap with both elastic scale and smooth pixel offset
    /// (used for animated silky Liuli popups and context menus without glyph split jitter).
    pub fn composite_content_layer_offset(
        &self,
        mask: Option<&ID2D1Geometry>,
        center: (f32, f32),
        offset: (f32, f32),
        bounce_scale: f32,
        opacity: f32,
    ) -> Result<()> {
        unsafe {
            self.ctx.SetTransform(&identity());
            self.ctx.EndDraw(None, None)?;
            self.ctx.SetTarget(&self.target_bitmap);
            self.ctx.BeginDraw();
            self.ctx.SetTransform(&identity());
            if let Some(layer) = self.content_layer.as_ref() {
                let alpha = opacity.clamp(0., 1.);
                if let Some(geom) = mask {
                    self.mask(geom, alpha);
                }
                let prior = self.push_anchor_transform(center, offset, bounce_scale);
                let size = layer.GetSize();
                let dest = D2D_RECT_F {
                    left: 0.,
                    top: 0.,
                    right: size.width,
                    bottom: size.height,
                };
                self.ctx.DrawBitmap(
                    layer,
                    Some(&dest),
                    if mask.is_some() { 1.0 } else { alpha },
                    D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                    None,
                    None,
                );
                self.restore_transform(&prior);
                if mask.is_some() {
                    self.pop();
                }
            }
        }
        Ok(())
    }

    pub fn present(&self) -> Result<()> {
        unsafe {
            self.ctx.EndDraw(None, None)?;
            self.swap.Present(0, DXGI_PRESENT(0)).ok()
        }
    }

    #[cfg(test)]
    pub fn present_count(&self) -> u32 {
        unsafe { self.swap.GetLastPresentCount().unwrap_or_default() }
    }

    pub fn shell_paths(
        &mut self,
        rect: Rect,
        geom: &NotchGeometry,
        tilt: f32,
    ) -> Result<(ID2D1PathGeometry, ID2D1PathGeometry)> {
        let geometry = [
            rect.left,
            rect.top,
            rect.right,
            rect.bottom,
            geom.ear_radius,
            geom.bottom_radius,
            geom.top_radius,
            geom.detach,
            tilt,
        ]
        .map(|value| (value * 64.).round() / 64.);
        if let Some(shell) = self.shell.as_ref().filter(|s| s.geometry == geometry) {
            return Ok((shell.fill.clone(), shell.rim.clone()));
        }
        let fill = self.notch_path(rect, geom, tilt, true)?;
        let rim = self.notch_path(rect, geom, tilt, false)?;
        self.shell = Some(ShellPaths {
            geometry,
            fill: fill.clone(),
            rim: rim.clone(),
        });
        Ok((fill, rim))
    }

    fn notch_path(
        &self,
        rect: Rect,
        geom: &NotchGeometry,
        tilt: f32,
        filled: bool,
    ) -> Result<ID2D1PathGeometry> {
        let (left_top, right_top, eh, corner, ch) = radii(rect, geom, tilt);
        let flush = flush_notch(rect, geom);
        let (l, r, t, b) = (rect.left, rect.right, rect.top, rect.bottom);
        unsafe {
            let path = self.factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            let cubic = |a, b, c| {
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: a,
                    point2: b,
                    point3: c,
                })
            };
            if filled && flush {
                sink.BeginFigure(point(l - left_top, t - 1.5), D2D1_FIGURE_BEGIN_FILLED);
                sink.AddLine(point(r + right_top, t - 1.5));
                sink.AddLine(point(r + right_top, t));
            } else if !flush {
                sink.BeginFigure(
                    point(l - left_top, t),
                    if filled {
                        D2D1_FIGURE_BEGIN_FILLED
                    } else {
                        D2D1_FIGURE_BEGIN_HOLLOW
                    },
                );
                sink.AddLine(point(r + right_top, t));
            } else {
                sink.BeginFigure(point(r + right_top, t), D2D1_FIGURE_BEGIN_HOLLOW);
            }
            cubic(
                point(r + right_top * (1. - KAPPA), t),
                point(r, t + eh * (1. - KAPPA)),
                point(r, t + eh),
            );
            sink.AddLine(point(r, b - ch));
            cubic(
                point(r, b - ch * (1. - KAPPA)),
                point(r - corner * (1. - KAPPA), b),
                point(r - corner, b),
            );
            sink.AddLine(point(l + corner, b));
            cubic(
                point(l + corner * (1. - KAPPA), b),
                point(l, b - ch * (1. - KAPPA)),
                point(l, b - ch),
            );
            sink.AddLine(point(l, t + eh));
            cubic(
                point(l, t + eh * (1. - KAPPA)),
                point(l - left_top * (1. - KAPPA), t),
                point(l - left_top, t),
            );
            sink.EndFigure(if filled || !flush {
                D2D1_FIGURE_END_CLOSED
            } else {
                D2D1_FIGURE_END_OPEN
            });
            sink.Close()?;
            Ok(path)
        }
    }

    pub fn release_backdrop(&mut self) {
        self.backdrop = None;
    }
    pub(crate) fn update_backdrop(&mut self, frame: &BackdropFrame) -> Result<()> {
        if self
            .backdrop
            .as_ref()
            .is_some_and(|(seq, _)| *seq == frame.seq)
        {
            return Ok(());
        }
        let size = D2D_SIZE_U {
            width: frame.width,
            height: frame.height,
        };
        let data = frame.bgra.as_ptr().cast();
        let pitch = frame.width * 4;
        unsafe {
            if let Some((seq, bitmap)) = &mut self.backdrop {
                if bitmap.GetPixelSize() == size {
                    bitmap.CopyFromMemory(None, data, pitch)?;
                    *seq = frame.seq;
                    return Ok(());
                }
            }
            let bitmap = self.ctx.CreateBitmap(
                size,
                Some(data),
                pitch,
                &D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: COLOR_FORMAT,
                        alphaMode: D2D1_ALPHA_MODE_IGNORE,
                    },
                    dpiX: 96.,
                    dpiY: 96.,
                    ..Default::default()
                },
            )?;
            self.backdrop = Some((frame.seq, bitmap));
        }
        Ok(())
    }

    pub(crate) fn glass_layered(
        &mut self,
        (fill_path, rim_path): (&ID2D1PathGeometry, &ID2D1PathGeometry),
        style: &GlassStyle,
        bounds: Rect,
        pointer: Option<(f32, f32)>,
        dpi_scale: f32,
        backdrop: Option<(u64, ScreenRect)>,
    ) -> Result<()> {
        if style.is_liquid {
            self.prepare_liquid_brushes(style, pointer.is_some() && backdrop.is_some())?;
        }
        let background = backdrop.and_then(|(requested, region)| {
            let (seq, bitmap) = self.backdrop.as_ref()?;
            (*seq == requested).then_some((bitmap, region))
        });
        let geometric_mask: ID2D1Geometry = fill_path.cast()?;
        unsafe {
            let faded = |ink: D2D1_COLOR_F, factor| D2D1_COLOR_F {
                a: ink.a * factor,
                ..ink
            };
            let (top, end) = (faded(style.rim_top, 0.45), faded(style.rim_bottom, 0.45));
            if !self
                .rim
                .as_ref()
                .is_some_and(|(a, b, _)| *a == top && *b == end)
            {
                self.rim = Some((top, end, linear(&self.ctx, top, end)?));
            }
            let rim = &self.rim.as_ref().unwrap().2;
            rim.SetEndPoint(point(0., bounds.bottom));
            self.begin();
            let feather = if style.light {
                [0.02, 0.045, 0.08, 0.12]
            } else {
                [0.03, 0.06, 0.11, 0.17]
            };
            for (width, alpha) in [16., 10., 5.5, 2.5].into_iter().zip(feather) {
                self.brush.SetColor(&color(0x101218, alpha));
                self.ctx
                    .DrawGeometry(rim_path, &self.brush, width, &self.round_stroke);
            }
            // Clear the inner half of the outer feather stroke before compositing translucent glass.
            self.ctx.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_COPY);
            self.brush.SetColor(&D2D1_COLOR_F {
                r: 0.,
                g: 0.,
                b: 0.,
                a: 0.,
            });
            self.ctx.FillGeometry(fill_path, &self.brush, None);
            self.ctx.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_SOURCE_OVER);
            let mut tint = style.tint;
            if let Some((bitmap, region)) = background {
                let dest = d2rect(Rect::xywh(
                    region.x as f32 / dpi_scale,
                    region.y as f32 / dpi_scale,
                    region.width as f32 / dpi_scale,
                    region.height as f32 / dpi_scale,
                ));
                self.mask(&geometric_mask, 1.);
                self.ctx.DrawBitmap(
                    bitmap,
                    Some(&dest),
                    1.,
                    D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                    None,
                    None,
                );
                if style.is_liquid && style.refraction > 0. && bounds.bottom - bounds.top >= 24. {
                    let cx = (bounds.left + bounds.right) * 0.5;
                    let cy = (bounds.top + bounds.bottom) * 0.5;
                    let zoom = |edge, center| center + (edge - center) * 1.045;
                    self.ctx.DrawBitmap(
                        bitmap,
                        Some(&D2D_RECT_F {
                            left: zoom(dest.left, cx),
                            top: zoom(dest.top, cy),
                            right: zoom(dest.right, cx),
                            bottom: zoom(dest.bottom, cy),
                        }),
                        0.22 * style.refraction,
                        D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                        None,
                        None,
                    );
                }
                self.brush.SetColor(&tint);
                self.ctx
                    .FillRectangle(&D2D_RECT_F { top: -1.5, ..dest }, &self.brush);
                if style.is_liquid {
                    self.liquid_sheen(fill_path, bounds, style.refraction);
                    if let (Some((x, y)), Some((_, glint))) = (pointer, &self.glint) {
                        glint.SetCenter(point(x, y));
                        glint.SetOpacity(style.refraction);
                        self.ctx.FillRectangle(&d2rect(bounds), glint);
                    }
                }
                self.pop();
            } else {
                tint.a = 1.;
                self.brush.SetColor(&tint);
                self.ctx.FillGeometry(fill_path, &self.brush, None);
                if style.is_liquid {
                    self.liquid_sheen(fill_path, bounds, style.refraction);
                }
            }
            self.brush.SetColor(&faded(style.outline, 0.42));
            self.ctx
                .DrawGeometry(rim_path, &self.brush, 1. / dpi_scale, None);
            self.ctx.DrawGeometry(
                rim_path,
                rim,
                if style.is_liquid { 1.25 } else { 1. } / dpi_scale,
                None,
            );
            if let Some((_, _, bevel)) = self.bevel.as_ref().filter(|_| style.is_liquid) {
                bevel.SetEndPoint(point(0., bounds.bottom));
                self.mask(&geometric_mask, 1.);
                self.ctx.SetTransform(&Matrix3x2 {
                    M32: -1.5 / dpi_scale,
                    ..identity()
                });
                self.ctx
                    .DrawGeometry(rim_path, bevel, 1.1 / dpi_scale, None);
                self.ctx.SetTransform(&identity());
                self.pop();
            }
        }
        Ok(())
    }

    fn prepare_liquid_brushes(&mut self, style: &GlassStyle, show_glint: bool) -> Result<()> {
        let (top, bottom) = (style.bevel_top, style.bevel_bottom);
        if !self
            .bevel
            .as_ref()
            .is_some_and(|(a, b, _)| (*a, *b) == (top, bottom))
        {
            self.bevel = Some((top, bottom, linear(&self.ctx, top, bottom)?));
        }
        let ice = color(0xBAE6FD, 0.13);
        if self.sheen.is_none() {
            self.sheen = Some((ice, linear(&self.ctx, ice, D2D1_COLOR_F { a: 0., ..ice })?));
        }
        let peak = style.glint_color;
        if show_glint && !self.glint.as_ref().is_some_and(|(c, _)| *c == peak) {
            let stops = stops(&self.ctx, peak, D2D1_COLOR_F { a: 0., ..peak })?;
            let brush = unsafe {
                self.ctx.CreateRadialGradientBrush(
                    &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                        radiusX: 128.,
                        radiusY: 96.,
                        ..Default::default()
                    },
                    None,
                    &stops,
                )?
            };
            self.glint = Some((peak, brush));
        }
        Ok(())
    }

    fn liquid_sheen(&self, path: &ID2D1PathGeometry, bounds: Rect, refraction: f32) {
        if let Some((_, sheen)) = &self.sheen {
            unsafe {
                sheen.SetStartPoint(point(0., bounds.top));
                sheen.SetEndPoint(point(0., bounds.top + 0.45 * (bounds.bottom - bounds.top)));
                sheen.SetOpacity(refraction);
                self.ctx.FillGeometry(path, sheen, None);
            }
        }
    }

    pub fn liquid_capsule(
        &self,
        rect: Rect,
        radius: f32,
        fill: D2D1_COLOR_F,
        rim_top: D2D1_COLOR_F,
        rim_bottom: D2D1_COLOR_F,
    ) {
        if rect.right - rect.left <= 2. || rect.bottom - rect.top <= 2. {
            return;
        }
        self.rounded(rect, radius, fill);
        self.border(rect, radius, rim_bottom, false);
        let inset = Rect {
            left: rect.left + 1.,
            right: rect.right - 1.,
            top: rect.top + 1.,
            bottom: rect.bottom - 1.,
        };
        unsafe {
            self.ctx.PushAxisAlignedClip(
                &d2rect(Rect {
                    bottom: (rect.top + rect.bottom) * 0.5,
                    ..rect
                }),
                D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            );
            self.border(inset, (radius - 1.).max(0.), rim_top, false);
            self.ctx.PopAxisAlignedClip();
        }
    }

    pub fn with_clip(&self, rect: Rect, draw: impl FnOnce()) {
        unsafe {
            self.ctx
                .PushAxisAlignedClip(&d2rect(rect), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
        draw();
        unsafe {
            self.ctx.PopAxisAlignedClip();
        }
    }

    /// Clips a vertically scrollable viewport with smooth GPU linear-gradient alpha-fade edges
    /// so partially scrolled top/bottom content melts organically into the glass surface
    /// instead of ending at a harsh rectangular cut.
    pub fn with_vertical_fade_clip(
        &self,
        rect: Rect,
        fade_top: f32,
        fade_bottom: f32,
        draw: impl FnOnce(),
    ) {
        let h = (rect.bottom - rect.top).max(1.0);
        let top_px = fade_top.clamp(0.0, h * 0.36);
        let bot_px = fade_bottom.clamp(0.0, h * 0.36);
        if top_px <= 0.5 && bot_px <= 0.5 {
            self.with_clip(rect, draw);
            return;
        }
        let top_stop = (top_px / h).clamp(0.005, 0.42);
        let bot_stop = (1.0 - bot_px / h).clamp(0.58, 0.995);
        let stops_arr = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: if top_px > 0.5 { 0.0 } else { 1.0 },
                },
            },
            D2D1_GRADIENT_STOP {
                position: top_stop,
                color: D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 1.0,
                },
            },
            D2D1_GRADIENT_STOP {
                position: bot_stop,
                color: D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 1.0,
                },
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: if bot_px > 0.5 { 0.0 } else { 1.0 },
                },
            },
        ];
        let mask_brush: Option<ID2D1Brush> = unsafe {
            ID2D1RenderTarget::CreateGradientStopCollection(
                &self.ctx,
                &stops_arr,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )
            .ok()
            .and_then(|collection| {
                self.ctx
                    .CreateLinearGradientBrush(
                        &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                            startPoint: point(rect.left, rect.top),
                            endPoint: point(rect.left, rect.bottom),
                        },
                        None,
                        &collection,
                    )
                    .ok()
            })
            .and_then(|b| b.cast::<ID2D1Brush>().ok())
        };
        if let Some(brush) = mask_brush {
            unsafe {
                let mut layer = D2D1_LAYER_PARAMETERS1 {
                    contentBounds: d2rect(rect),
                    maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    maskTransform: identity(),
                    opacity: 1.0,
                    opacityBrush: std::mem::ManuallyDrop::new(Some(brush)),
                    ..Default::default()
                };
                self.ctx.PushLayer(&layer, None);
                draw();
                self.ctx.PopLayer();
                std::mem::ManuallyDrop::drop(&mut layer.opacityBrush);
            }
        } else {
            self.with_clip(rect, draw);
        }
    }

    /// Minimalist crisp vector glyph for wireless peripheral categories (zero emojis).
    pub fn peripheral_icon(
        &self,
        kind: PeripheralKind,
        cx: f32,
        cy: f32,
        scale: f32,
        fill: D2D1_COLOR_F,
    ) {
        let s = scale.max(0.5);
        unsafe {
            self.brush.SetColor(&fill);
            let sw = 1.25 * s;
            match kind {
                PeripheralKind::Mouse => {
                    let body = rounded(
                        Rect::xywh(cx - 4.2 * s, cy - 6.0 * s, 8.4 * s, 12.0 * s),
                        4.2 * s,
                    );
                    self.ctx
                        .DrawRoundedRectangle(&body, &self.brush, sw, &self.round_stroke);
                    self.ctx.DrawLine(
                        point(cx, cy - 3.6 * s),
                        point(cx, cy - 1.0 * s),
                        &self.brush,
                        sw,
                        &self.round_stroke,
                    );
                }
                PeripheralKind::Keyboard => {
                    let body = rounded(
                        Rect::xywh(cx - 6.5 * s, cy - 4.0 * s, 13.0 * s, 8.0 * s),
                        2.0 * s,
                    );
                    self.ctx
                        .DrawRoundedRectangle(&body, &self.brush, sw, &self.round_stroke);
                    for dx in [-3.5f32, 0.0, 3.5] {
                        self.ctx.DrawLine(
                            point(cx + dx * s - 0.8 * s, cy - 1.2 * s),
                            point(cx + dx * s + 0.8 * s, cy - 1.2 * s),
                            &self.brush,
                            sw,
                            &self.round_stroke,
                        );
                    }
                    self.ctx.DrawLine(
                        point(cx - 3.2 * s, cy + 1.6 * s),
                        point(cx + 3.2 * s, cy + 1.6 * s),
                        &self.brush,
                        sw,
                        &self.round_stroke,
                    );
                }
                PeripheralKind::Headset => {
                    // Clean minimal headband + earcups
                    let arc = rounded(
                        Rect::xywh(cx - 5.2 * s, cy - 5.2 * s, 10.4 * s, 9.6 * s),
                        5.2 * s,
                    );
                    self.ctx
                        .DrawRoundedRectangle(&arc, &self.brush, sw, &self.round_stroke);
                    let left_cup = rounded(
                        Rect::xywh(cx - 6.4 * s, cy - 0.4 * s, 2.8 * s, 5.2 * s),
                        1.4 * s,
                    );
                    let right_cup = rounded(
                        Rect::xywh(cx + 3.6 * s, cy - 0.4 * s, 2.8 * s, 5.2 * s),
                        1.4 * s,
                    );
                    self.ctx.FillRoundedRectangle(&left_cup, &self.brush);
                    self.ctx.FillRoundedRectangle(&right_cup, &self.brush);
                }
                PeripheralKind::Controller => {
                    let body = rounded(
                        Rect::xywh(cx - 6.2 * s, cy - 3.8 * s, 12.4 * s, 7.6 * s),
                        3.8 * s,
                    );
                    self.ctx
                        .DrawRoundedRectangle(&body, &self.brush, sw, &self.round_stroke);
                    self.ctx.DrawLine(
                        point(cx - 3.4 * s, cy),
                        point(cx - 1.4 * s, cy),
                        &self.brush,
                        sw,
                        &self.round_stroke,
                    );
                    self.ctx.DrawLine(
                        point(cx - 2.4 * s, cy - 1.0 * s),
                        point(cx - 2.4 * s, cy + 1.0 * s),
                        &self.brush,
                        sw,
                        &self.round_stroke,
                    );
                    self.ctx.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: point(cx + 2.6 * s, cy),
                            radiusX: 1.1 * s,
                            radiusY: 1.1 * s,
                        },
                        &self.brush,
                    );
                }
                PeripheralKind::Other => {
                    let chip = rounded(
                        Rect::xywh(cx - 4.5 * s, cy - 4.5 * s, 9.0 * s, 9.0 * s),
                        2.2 * s,
                    );
                    self.ctx
                        .DrawRoundedRectangle(&chip, &self.brush, sw, &self.round_stroke);
                    self.ctx.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: point(cx, cy),
                            radiusX: 1.4 * s,
                            radiusY: 1.4 * s,
                        },
                        &self.brush,
                    );
                }
            }
        }
    }

    /// Tiny crisp lightning bolt icon for active charging telemetry (zero emojis).
    pub fn charging_bolt(&self, cx: f32, cy: f32, scale: f32, fill: D2D1_COLOR_F) {
        let s = scale.max(0.5);
        unsafe {
            self.brush.SetColor(&fill);
            let sw = 1.2 * s;
            let p0 = point(cx + 0.8 * s, cy - 4.2 * s);
            let p1 = point(cx - 2.0 * s, cy + 0.3 * s);
            let p2 = point(cx + 0.2 * s, cy + 0.3 * s);
            let p3 = point(cx - 0.8 * s, cy + 4.2 * s);
            self.ctx
                .DrawLine(p0, p1, &self.brush, sw, &self.round_stroke);
            self.ctx
                .DrawLine(p1, p2, &self.brush, sw, &self.round_stroke);
            self.ctx
                .DrawLine(p2, p3, &self.brush, sw, &self.round_stroke);
        }
    }

    /// Draws an anti-aliased telemetry sparkline with a soft vertical area gradient underneath.
    pub fn sparkline_area(
        &self,
        rect: Rect,
        values: &[f32],
        peak: f32,
        stroke: D2D1_COLOR_F,
        area_top_alpha: f32,
    ) {
        self.sparkline_smooth_area(rect, values, peak, stroke, 1.5, area_top_alpha);
    }

    /// Draws a Catmull-Rom cubic-Bezier smoothed anti-aliased telemetry waveform
    /// with a whisper-soft vertical gradient fill underneath.
    pub fn sparkline_smooth_area(
        &self,
        rect: Rect,
        values: &[f32],
        peak: f32,
        stroke: D2D1_COLOR_F,
        stroke_width: f32,
        area_top_alpha: f32,
    ) {
        if values.len() < 2 || rect.right <= rect.left + 4.0 || rect.bottom <= rect.top + 4.0 {
            return;
        }
        let peak = peak.max(1.0);
        let w = rect.right - rect.left;
        let pad_y = (stroke_width * 0.65).max(1.25);
        let min_y = rect.top + pad_y;
        let max_y = (rect.bottom - pad_y).max(min_y + 1.0);
        let usable_h = max_y - min_y;
        let step_x = w / (values.len() - 1) as f32;
        let pts: Vec<D2D_POINT_2F> = values
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                let x = rect.left + i as f32 * step_x;
                let norm = (v / peak).clamp(0.0, 1.0);
                let y = max_y - norm * usable_h;
                point(x, y)
            })
            .collect();
        let n = pts.len();
        let bezier_seg = |i: usize| -> D2D1_BEZIER_SEGMENT {
            let p0 = pts[i.saturating_sub(1)];
            let p1 = pts[i];
            let p2 = pts[i + 1];
            let p3 = pts[(i + 2).min(n - 1)];
            D2D1_BEZIER_SEGMENT {
                point1: point(
                    p1.x + (p2.x - p0.x) / 6.0,
                    (p1.y + (p2.y - p0.y) / 6.0).clamp(min_y, max_y),
                ),
                point2: point(
                    p2.x - (p3.x - p1.x) / 6.0,
                    (p2.y - (p3.y - p1.y) / 6.0).clamp(min_y, max_y),
                ),
                point3: p2,
            }
        };
        unsafe {
            if area_top_alpha > 0.005 {
                if let Ok(path) = self.factory.CreatePathGeometry() {
                    if let Ok(sink) = path.Open() {
                        sink.BeginFigure(point(rect.left, rect.bottom), D2D1_FIGURE_BEGIN_FILLED);
                        sink.AddLine(pts[0]);
                        for i in 0..(n - 1) {
                            sink.AddBezier(&bezier_seg(i));
                        }
                        sink.AddLine(point(rect.right, rect.bottom));
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        let _ = sink.Close();
                        let top_col = D2D1_COLOR_F {
                            a: area_top_alpha.clamp(0.0, 0.5),
                            ..stroke
                        };
                        let bot_col = D2D1_COLOR_F { a: 0.0, ..stroke };
                        if let Ok(col) = stops(&self.ctx, top_col, bot_col) {
                            if let Ok(brush) = self.ctx.CreateLinearGradientBrush(
                                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                                    startPoint: point(rect.left, rect.top),
                                    endPoint: point(rect.left, rect.bottom),
                                },
                                None,
                                &col,
                            ) {
                                self.ctx.FillGeometry(&path, &brush, None);
                            }
                        }
                    }
                }
            }
            if let Ok(line_path) = self.factory.CreatePathGeometry() {
                if let Ok(sink) = line_path.Open() {
                    sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_HOLLOW);
                    for i in 0..(n - 1) {
                        sink.AddBezier(&bezier_seg(i));
                    }
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    let _ = sink.Close();
                    self.brush.SetColor(&stroke);
                    self.ctx.DrawGeometry(
                        &line_path,
                        &self.brush,
                        stroke_width.max(0.8),
                        &self.round_stroke,
                    );
                }
            }
        }
    }

    pub fn mask(&self, path: &ID2D1Geometry, opacity: f32) {
        unsafe {
            let mut layer = D2D1_LAYER_PARAMETERS1 {
                contentBounds: D2D_RECT_F {
                    left: -1e6,
                    top: -1e6,
                    right: 1e6,
                    bottom: 1e6,
                },
                geometricMask: std::mem::ManuallyDrop::new(Some(path.clone())),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: identity(),
                opacity,
                ..Default::default()
            };
            self.ctx.PushLayer(&layer, None);
            std::mem::ManuallyDrop::drop(&mut layer.geometricMask);
        }
    }

    pub fn fade_layer(&self, rect: Rect, opacity: f32) {
        unsafe {
            self.ctx.PushLayer(
                &D2D1_LAYER_PARAMETERS1 {
                    contentBounds: d2rect(rect),
                    maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    maskTransform: identity(),
                    opacity,
                    ..Default::default()
                },
                None,
            );
        }
    }

    pub fn pop(&self) {
        unsafe { self.ctx.PopLayer() };
    }

    pub fn transform(&self, origin: Rect, scale: f32) {
        unsafe {
            self.ctx.SetTransform(&Matrix3x2 {
                M11: scale,
                M22: scale,
                M31: origin.left,
                M32: origin.top,
                ..Default::default()
            })
        };
    }

    pub fn push_anchor_transform(
        &self,
        anchor: (f32, f32),
        offset: (f32, f32),
        scale: f32,
    ) -> Matrix3x2 {
        let mut prior = Matrix3x2::default();
        unsafe { self.ctx.GetTransform(&mut prior) };
        if (scale - 1.0).abs() < 0.001 && offset.0.abs() < 0.05 && offset.1.abs() < 0.05 {
            return prior;
        }
        let local_tx = anchor.0 * (1.0 - scale) + offset.0;
        let local_ty = anchor.1 * (1.0 - scale) + offset.1;
        let combined = Matrix3x2 {
            M11: prior.M11 * scale,
            M12: prior.M12 * scale,
            M21: prior.M21 * scale,
            M22: prior.M22 * scale,
            M31: prior.M31 + prior.M11 * local_tx + prior.M21 * local_ty,
            M32: prior.M32 + prior.M12 * local_tx + prior.M22 * local_ty,
        };
        unsafe { self.ctx.SetTransform(&combined) };
        prior
    }

    pub fn restore_transform(&self, prior: &Matrix3x2) {
        unsafe { self.ctx.SetTransform(prior) };
    }

    /// Renders a rounded silky Liuli frosted-glass card with optional real-time cubic-blurred
    /// backdrop, soft ambient drop shadow, and crisp 1px specular rim (no coarse noise grain).
    #[allow(clippy::too_many_arguments, dead_code)]
    pub(crate) fn draw_liuli_rounded_card(
        &self,
        rect: Rect,
        radius: f32,
        backdrop: Option<(u64, ScreenRect)>,
        dpi_scale: f32,
        tint: D2D1_COLOR_F,
        rim_top: D2D1_COLOR_F,
        rim_bottom: D2D1_COLOR_F,
        glow: D2D1_COLOR_F,
        shadow_alpha: f32,
    ) {
        if rect.right - rect.left <= 2. || rect.bottom - rect.top <= 2. {
            return;
        }
        // Soft layered ambient shadow outside the card (only when caller reserves margin).
        if shadow_alpha > 0.001 {
            for (spread, factor) in [(4.5_f32, 0.20_f32), (2.2, 0.34), (0.8, 0.50)] {
                self.rounded(
                    Rect {
                        left: rect.left - spread * 0.45,
                        top: rect.top - spread * 0.20,
                        right: rect.right + spread * 0.45,
                        bottom: rect.bottom + spread * 0.85,
                    },
                    radius + spread * 0.45,
                    color(0x050810, (shadow_alpha * factor).clamp(0., 0.38)),
                );
            }
        }

        let background = backdrop
            .and_then(|(requested, region)| {
                let (seq, bitmap) = self.backdrop.as_ref()?;
                (*seq == requested).then_some((bitmap, Some(region)))
            })
            .or_else(|| self.backdrop.as_ref().map(|(_, bitmap)| (bitmap, None)));

        let rrect = rounded(rect, radius);
        let geom = unsafe { self.factory.CreateRoundedRectangleGeometry(&rrect).ok() };
        if let Some(geom) = geom {
            if let Ok(mask_geom) = geom.cast::<ID2D1Geometry>() {
                self.mask(&mask_geom, 1.);
                if let Some((bitmap, region)) = background {
                    let dest = match region {
                        Some(region) => d2rect(Rect::xywh(
                            region.x as f32 / dpi_scale,
                            region.y as f32 / dpi_scale,
                            region.width as f32 / dpi_scale,
                            region.height as f32 / dpi_scale,
                        )),
                        None => d2rect(rect),
                    };
                    unsafe {
                        self.ctx.DrawBitmap(
                            bitmap,
                            Some(&dest),
                            1.0,
                            D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                            None,
                            None,
                        );
                    }
                    self.rounded(rect, radius, tint);
                } else {
                    self.rounded(
                        rect,
                        radius,
                        D2D1_COLOR_F {
                            a: (tint.a + 0.24).min(0.88),
                            ..tint
                        },
                    );
                }
                let _ = glow;
                self.pop();
            } else {
                self.rounded(rect, radius, tint);
            }
        } else {
            self.rounded(rect, radius, tint);
        }

        // Crisp 1px Liuli specular rim (brighter top half, softer bottom half).
        self.border(rect, radius, rim_bottom, false);
        let inset = Rect {
            left: rect.left + 0.75,
            top: rect.top + 0.75,
            right: rect.right - 0.75,
            bottom: rect.bottom - 0.75,
        };
        unsafe {
            self.ctx.PushAxisAlignedClip(
                &d2rect(Rect {
                    bottom: (rect.top + rect.bottom) * 0.52,
                    ..rect
                }),
                D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            );
            self.border(inset, (radius - 0.75).max(0.), rim_top, false);
            self.ctx.PopAxisAlignedClip();
        }
    }

    pub fn rounded(&self, rect: Rect, radius: f32, fill: D2D1_COLOR_F) {
        if rect.left >= rect.right || rect.top >= rect.bottom {
            return;
        }
        unsafe {
            self.brush.SetColor(&fill);
            self.ctx
                .FillRoundedRectangle(&rounded(rect, radius), &self.brush);
        }
    }

    pub fn media_contour_glow(&self, bounds: Rect, rgb: u32, peak: f32, beat: f32, light: bool) {
        let width = bounds.right - bounds.left;
        let height = bounds.bottom - bounds.top;
        if width <= 4. || height <= 4. {
            return;
        }
        let strength = (0.14 + 0.18 * peak.clamp(0., 1.) * beat.clamp(0., 3.)).min(0.42);
        let mut cached = self.media_contour.borrow_mut();
        if cached.as_ref().is_none_or(|(accent, _)| *accent != rgb) {
            let brush = unsafe {
                stops(&self.ctx, color(rgb, 1.), color(rgb, 0.))
                    .ok()
                    .and_then(|s| {
                        self.ctx
                            .CreateRadialGradientBrush(
                                &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                                    radiusX: 180.,
                                    radiusY: 130.,
                                    ..Default::default()
                                },
                                None,
                                &s,
                            )
                            .ok()
                    })
            };
            *cached = brush.map(|b| (rgb, b));
        }
        if let Some((_, brush)) = &*cached {
            let cx = bounds.left + width * 0.30;
            let cy = bounds.top + height * 0.46;
            let rx = width * 0.62;
            let ry = height * 0.88;
            unsafe {
                brush.SetCenter(point(cx, cy));
                brush.SetGradientOriginOffset(point(0., -ry * 0.12));
                brush.SetRadiusX(rx);
                brush.SetRadiusY(ry);
                brush.SetOpacity(if light { strength * 0.55 } else { strength });
                self.ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: point(cx, cy),
                        radiusX: rx,
                        radiusY: ry,
                    },
                    brush,
                );
            }
        }
    }

    pub fn media_aurora_wave(
        &self,
        bounds: Rect,
        phase: f32,
        peak: f32,
        beat: f32,
        rgb: u32,
        light: bool,
    ) {
        let amp = (3.5 + 11. * peak.clamp(0., 1.) * beat.clamp(0., 3.)).clamp(3.0, 20.0);
        let width = bounds.right - bounds.left;
        if width < 20. {
            return;
        }
        let base_alpha = if light { 0.24 } else { 0.30 };
        for (band, (freq, speed, lift, alpha_mul)) in [
            (0.017_f32, 1.0_f32, 14.0_f32, 1.0_f32),
            (0.024, 1.45, 22.0, 0.72),
            (0.012, 0.72, 30.0, 0.48),
        ]
        .into_iter()
        .enumerate()
        {
            let Ok(path) = (unsafe { self.factory.CreatePathGeometry() }) else {
                continue;
            };
            let Ok(sink) = (unsafe { path.Open() }) else {
                continue;
            };
            let steps = 28usize;
            let base_y = bounds.bottom - lift;
            let wave_y = |i: usize| {
                let t = i as f32 / steps as f32;
                let x = bounds.left + 8. + (width - 16.) * t;
                let env = (t * std::f32::consts::PI).sin();
                let y = base_y - amp * env * (x * freq + phase * speed + band as f32 * 1.4).sin();
                point(x, y)
            };
            unsafe {
                sink.BeginFigure(wave_y(0), D2D1_FIGURE_BEGIN_FILLED);
                for i in 1..=steps {
                    sink.AddLine(wave_y(i));
                }
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                let _ = sink.Close();
                self.brush.SetColor(&color(rgb, base_alpha * alpha_mul));
                self.ctx
                    .DrawGeometry(&path, &self.brush, 2.0, Some(&self.round_stroke));
            }
        }
    }

    /// Minimalist rounded vertical spectrum bars anchored along the lower horizon.
    pub fn media_spectrum_bars(
        &self,
        bounds: Rect,
        phase: f32,
        peak: f32,
        beat: f32,
        rgb: u32,
        light: bool,
    ) {
        let width = bounds.right - bounds.left - 36.;
        if width < 48. {
            return;
        }
        const BARS: usize = 24;
        let energy = (0.16 + peak.clamp(0., 1.) * beat.clamp(0., 3.) * 0.85).clamp(0.10, 1.5);
        let pitch = (width / BARS as f32).clamp(4.0, 16.0);
        let bar_w = (pitch * 0.42).clamp(2.2, 4.5);
        let total_w = (BARS - 1) as f32 * pitch + bar_w;
        let start_x = (bounds.left + bounds.right - total_w) * 0.5;
        let base_y = bounds.bottom - 10.;
        let base_alpha = if light { 0.24 } else { 0.30 };
        for i in 0..BARS {
            let t = i as f32 / (BARS - 1) as f32;
            let envelope = (t * std::f32::consts::PI).sin().powf(0.8);
            let harmonic =
                0.55 + 0.45 * (phase * (2.6 + (i % 5) as f32 * 0.42) + i as f32 * 0.65).sin();
            let h = (4. + 24. * envelope * energy * harmonic).clamp(3., 32.);
            let alpha = base_alpha * (0.35 + 0.65 * envelope);
            self.rounded(
                Rect::xywh(start_x + i as f32 * pitch, base_y - h, bar_w, h),
                bar_w * 0.5,
                color(rgb, alpha),
            );
        }
    }

    /// Expanding concentric sonic pulse rings centered around album artwork.
    pub fn media_pulse_rings(
        &self,
        center_pt: (f32, f32),
        phase: f32,
        peak: f32,
        beat: f32,
        rgb: u32,
        light: bool,
    ) {
        let energy = (0.28 + peak.clamp(0., 1.) * beat.clamp(0., 3.) * 0.65).clamp(0.18, 1.35);
        let base_alpha = if light { 0.24 } else { 0.30 };
        for ring in 0..3 {
            let progress = (phase * 0.48 + ring as f32 / 3.0).fract();
            let radius = 32. + progress * 46. * energy.min(1.15);
            let alpha = base_alpha * (1. - progress).powf(1.4) * (0.55 + 0.45 * energy.min(1.0));
            let ellipse = D2D1_ELLIPSE {
                point: point(center_pt.0, center_pt.1),
                radiusX: radius,
                radiusY: radius,
            };
            unsafe {
                self.brush.SetColor(&color(rgb, alpha));
                self.ctx
                    .DrawEllipse(&ellipse, &self.brush, (2.2 - progress * 1.1).max(0.8), None);
            }
        }
    }

    /// Dual translucent silk ribbon waves floating gently across the card floor.
    pub fn media_silk_ribbon(
        &self,
        bounds: Rect,
        phase: f32,
        peak: f32,
        beat: f32,
        rgb: u32,
        light: bool,
    ) {
        let width = bounds.right - bounds.left;
        if width < 32. {
            return;
        }
        let amp = (6. + 13. * peak.clamp(0., 1.) * beat.clamp(0., 3.)).clamp(5., 26.);
        let base_alpha = if light { 0.14 } else { 0.19 };
        for (layer, (speed, lift, thick, mult)) in [
            (0.85_f32, 18.0_f32, 14.0_f32, 1.0_f32),
            (1.25, 26.0, 9.0, 0.72),
        ]
        .into_iter()
        .enumerate()
        {
            let Ok(path) = (unsafe { self.factory.CreatePathGeometry() }) else {
                continue;
            };
            let Ok(sink) = (unsafe { path.Open() }) else {
                continue;
            };
            let steps = 24usize;
            let base_y = bounds.bottom - lift;
            let sample = |i: usize| {
                let t = i as f32 / steps as f32;
                let x = bounds.left + 6. + (width - 12.) * t;
                let env = (t * std::f32::consts::PI).sin();
                let y = base_y - amp * env * (t * 4.4 + phase * speed + layer as f32 * 1.3).sin()
                    + amp * 0.35 * env * (t * 7.8 - phase * 0.7).cos();
                point(x, y)
            };
            unsafe {
                sink.BeginFigure(sample(0), D2D1_FIGURE_BEGIN_FILLED);
                for i in 1..=steps {
                    sink.AddLine(sample(i));
                }
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                let _ = sink.Close();
                self.brush.SetColor(&color(rgb, base_alpha * mult));
                self.ctx
                    .DrawGeometry(&path, &self.brush, thick, Some(&self.round_stroke));
            }
        }
    }

    pub fn active_media_rgb(&self) -> u32 {
        self.album_accent.unwrap_or(0x60A5FA)
    }

    pub fn line(&self, from: (f32, f32), to: (f32, f32), width: f32, fill: D2D1_COLOR_F) {
        unsafe {
            self.brush.SetColor(&fill);
            self.ctx.DrawLine(
                point(from.0, from.1),
                point(to.0, to.1),
                &self.brush,
                width,
                None,
            );
        }
    }

    pub fn text(&self, text: &str, rect: Rect, font: Font, fill: D2D1_COLOR_F, center: bool) {
        self.text_aligned(
            text,
            rect,
            font,
            fill,
            if center {
                DWRITE_TEXT_ALIGNMENT_CENTER
            } else {
                DWRITE_TEXT_ALIGNMENT_LEADING
            },
        );
    }

    /// Draws high-clarity text with a subtle grounding shadow for glass legibility.
    #[allow(clippy::too_many_arguments)]
    pub fn text_crisp(
        &self,
        text: &str,
        rect: Rect,
        font: Font,
        fill: D2D1_COLOR_F,
        center: bool,
        light_bg: bool,
    ) {
        let shadow = if light_bg {
            color(0xFFFFFF, (fill.a * 0.40).clamp(0., 0.55))
        } else {
            color(0x000000, (fill.a * 0.48).clamp(0., 0.65))
        };
        let shifted = Rect {
            left: rect.left,
            top: rect.top + 0.85,
            right: rect.right,
            bottom: rect.bottom + 0.85,
        };
        self.text(text, shifted, font, shadow, center);
        self.text(text, rect, font, fill, center);
    }

    /// Draws scaled high-clarity text with a soft grounding shadow.
    #[allow(clippy::too_many_arguments)]
    pub fn text_scaled_crisp(
        &self,
        text: &str,
        rect: Rect,
        font: Font,
        fill: D2D1_COLOR_F,
        center: bool,
        scale: f32,
        light_bg: bool,
    ) {
        let shadow = if light_bg {
            color(0xFFFFFF, (fill.a * 0.40).clamp(0., 0.55))
        } else {
            color(0x000000, (fill.a * 0.50).clamp(0., 0.68))
        };
        let shifted = Rect {
            left: rect.left,
            top: rect.top + 0.9,
            right: rect.right,
            bottom: rect.bottom + 0.9,
        };
        self.text_scaled(text, shifted, font, shadow, center, scale);
        self.text_scaled(text, rect, font, fill, center, scale);
    }

    /// Draws text with an optional smooth scale anchored around the rectangle center.
    pub fn text_scaled(
        &self,
        text: &str,
        rect: Rect,
        font: Font,
        fill: D2D1_COLOR_F,
        center: bool,
        scale: f32,
    ) {
        if (scale - 1.0).abs() < 0.005 {
            self.text(text, rect, font, fill, center);
            return;
        }
        let cx = (rect.left + rect.right) * 0.5;
        let cy = (rect.top + rect.bottom) * 0.5;
        let mut prior = Matrix3x2::default();
        unsafe { self.ctx.GetTransform(&mut prior) };
        let scaled = Matrix3x2 {
            M11: prior.M11 * scale,
            M12: prior.M12 * scale,
            M21: prior.M21 * scale,
            M22: prior.M22 * scale,
            M31: prior.M31 + prior.M11 * (cx * (1.0 - scale)) + prior.M21 * (cy * (1.0 - scale)),
            M32: prior.M32 + prior.M12 * (cx * (1.0 - scale)) + prior.M22 * (cy * (1.0 - scale)),
        };
        unsafe { self.ctx.SetTransform(&scaled) };
        self.text(text, rect, font, fill, center);
        unsafe { self.ctx.SetTransform(&prior) };
    }
    pub fn text_right(&self, text: &str, rect: Rect, font: Font, fill: D2D1_COLOR_F) {
        self.text_aligned(text, rect, font, fill, DWRITE_TEXT_ALIGNMENT_TRAILING);
    }
    fn text_aligned(
        &self,
        text: &str,
        rect: Rect,
        font: Font,
        fill: D2D1_COLOR_F,
        align: DWRITE_TEXT_ALIGNMENT,
    ) {
        if rect.left >= rect.right || rect.top >= rect.bottom {
            return;
        }
        let mut units = [0u16; 1024];
        let mut len = 0;
        for (slot, unit) in units.iter_mut().zip(text.encode_utf16()) {
            *slot = unit;
            len += 1;
        }
        unsafe {
            let format = &self.formats[font as usize];
            let _ = format.SetTextAlignment(align);
            self.brush.SetColor(&fill);
            let mut mat = Matrix3x2::default();
            self.ctx.GetTransform(&mut mat);
            let animated_transform = (mat.M11 - 1.0).abs() > 0.002
                || (mat.M22 - 1.0).abs() > 0.002
                || mat.M12.abs() > 0.002
                || mat.M21.abs() > 0.002
                || (mat.M31 - mat.M31.round()).abs() > 0.05
                || (mat.M32 - mat.M32.round()).abs() > 0.05;
            let options = if animated_transform {
                D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_NO_SNAP
            } else {
                D2D1_DRAW_TEXT_OPTIONS_CLIP
            };
            let prev_aa = if animated_transform {
                let prev = self.ctx.GetTextAntialiasMode();
                if prev != D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE {
                    self.ctx
                        .SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                }
                Some(prev)
            } else {
                None
            };
            self.ctx.DrawText(
                &units[..len],
                format,
                &d2rect(rect),
                &self.brush,
                options,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            if let Some(prev) = prev_aa {
                if prev != D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE {
                    self.ctx.SetTextAntialiasMode(prev);
                }
            }
        }
    }
    pub fn border(&self, rect: Rect, radius: f32, fill: D2D1_COLOR_F, dashed: bool) {
        unsafe {
            self.brush.SetColor(&fill);
            self.ctx.DrawRoundedRectangle(
                &rounded(rect, radius),
                &self.brush,
                1.,
                if dashed {
                    &self.dash_stroke
                } else {
                    &self.round_stroke
                },
            );
        }
    }
    pub fn ring(
        &self,
        center: (f32, f32),
        radius: f32,
        fraction: f32,
        track: D2D1_COLOR_F,
        ink: D2D1_COLOR_F,
    ) {
        let ellipse = D2D1_ELLIPSE {
            point: point(center.0, center.1),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            self.brush.SetColor(&track);
            self.ctx.DrawEllipse(&ellipse, &self.brush, 1.8, None);
            self.brush.SetColor(&ink);
            let sweep = fraction.clamp(0., 1.) * std::f32::consts::TAU;
            let steps = (sweep * 5.).ceil() as usize;
            let mut start = point(center.0, center.1 - radius);
            for i in 1..=steps {
                let (sin, cos) = (sweep * i as f32 / steps as f32).sin_cos();
                let end = point(center.0 + radius * sin, center.1 - radius * cos);
                self.ctx
                    .DrawLine(start, end, &self.brush, 1.8, &self.round_stroke);
                start = end;
            }
        }
    }

    pub fn tangible_pod(&self, rect: Rect, radius: f32, light: bool) {
        self.rounded(
            rect,
            radius,
            color(0x101218, if light { 0.075 } else { 0.26 }),
        );
        let inset = Rect {
            left: rect.left + 0.7,
            top: rect.top + 0.7,
            right: rect.right - 0.7,
            bottom: rect.bottom - 0.7,
        };
        self.border(
            inset,
            radius - 0.7,
            color(0xFFFFFF, if light { 0.46 } else { 0.09 }),
            false,
        );
        self.line(
            (rect.left + radius, rect.top + 1.4),
            (rect.right - radius, rect.top + 1.4),
            1.1,
            color(0x101218, if light { 0.13 } else { 0.52 }),
        );
    }

    pub fn gauge_arc(
        &self,
        center: (f32, f32),
        radius: f32,
        fraction: f32,
        track: D2D1_COLOR_F,
        ink: D2D1_COLOR_F,
    ) {
        let at = |t: f32| {
            let (sin, cos) = ((t - 0.5) * std::f32::consts::PI * 1.54).sin_cos();
            (center.0 + radius * sin, center.1 - radius * cos)
        };
        let thickness = if radius > 16. { 3.8 } else { 2.7 };
        let fraction = fraction.clamp(0., 1.);
        let steps = if radius > 16. { 25 } else { 15 };
        for i in 0..steps {
            let start = i as f32 / steps as f32;
            let end = (i as f32 + 0.73) / steps as f32;
            self.line(at(start), at(end), thickness, track);
            if start < fraction {
                self.line(at(start), at(end.min(fraction)), thickness, ink);
            }
        }
        if fraction > 0. {
            let at = at(fraction);
            let glow = thickness * 1.55;
            self.rounded(
                Rect::xywh(at.0 - glow / 2., at.1 - glow / 2., glow, glow),
                glow / 2.,
                D2D1_COLOR_F { a: 0.23, ..ink },
            );
        }
    }

    pub fn segmented_bar(&self, rect: Rect, fraction: f32, track: D2D1_COLOR_F, ink: D2D1_COLOR_F) {
        const SEGMENTS: usize = 8;
        let pitch = (rect.right - rect.left) / SEGMENTS as f32;
        let height = rect.bottom - rect.top;
        let lit = (fraction.clamp(0., 1.) * SEGMENTS as f32).round() as usize;
        for i in 0..SEGMENTS {
            self.rounded(
                Rect::xywh(rect.left + i as f32 * pitch, rect.top, pitch * 0.67, height),
                height * 0.33,
                if i < lit { ink } else { track },
            );
        }
    }

    #[allow(dead_code)]
    pub fn has_cached_icon(&self, key: &str) -> bool {
        self.icon_cache.contains_key(key)
    }

    #[allow(dead_code)]
    pub fn clear_icon_cache(&mut self) {
        self.icon_cache.clear();
    }

    #[allow(dead_code)]
    pub fn cache_icon_bgra(&mut self, key: String, width: u32, height: u32, bgra: &[u8]) -> bool {
        if width == 0 || height == 0 || bgra.len() < (width * height * 4) as usize {
            return false;
        }
        if self.icon_cache.len() >= 256 {
            self.icon_cache.clear();
        }
        let bitmap = unsafe {
            self.ctx.CreateBitmap(
                D2D_SIZE_U { width, height },
                Some(bgra.as_ptr().cast()),
                width * 4,
                &D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: COLOR_FORMAT,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.,
                    dpiY: 96.,
                    ..Default::default()
                },
            )
        };
        if let Ok(bitmap) = bitmap {
            self.icon_cache.insert(key, bitmap);
            true
        } else {
            false
        }
    }

    #[allow(dead_code)]
    pub fn draw_cached_icon(&self, key: &str, dest: Rect, radius: f32) -> bool {
        let Some(bitmap) = self.icon_cache.get(key) else {
            return false;
        };
        let target = d2rect(dest);
        unsafe {
            if radius > 0.5 {
                let rrect = rounded(dest, radius);
                if let Ok(geom) = self.factory.CreateRoundedRectangleGeometry(&rrect) {
                    if let Ok(mask_geom) = geom.cast::<ID2D1Geometry>() {
                        self.mask(&mask_geom, 1.);
                        self.ctx.DrawBitmap(
                            bitmap,
                            Some(&target),
                            1.0,
                            D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                            None,
                            None,
                        );
                        self.pop();
                        return true;
                    }
                }
            }
            self.ctx.DrawBitmap(
                bitmap,
                Some(&target),
                1.0,
                D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                None,
                None,
            );
        }
        true
    }

    pub fn artwork_changed(&self, bytes: &[u8]) -> bool {
        self.artwork_bytes != bytes
    }

    pub fn update_artwork(&mut self, bytes: &[u8]) {
        if self.artwork_bytes == bytes {
            return;
        }
        self.artwork_bytes.clear();
        self.artwork_bytes.extend_from_slice(bytes);
        let (bitmap, accent) = self
            .decode(bytes)
            .map(|(b, a)| (Some(b), a))
            .unwrap_or_default();
        self.artwork = bitmap;
        if self.album_accent != accent {
            self.album_accent = accent;
            self.ambient = accent.and_then(|rgb| unsafe {
                let stops = stops(&self.ctx, color(rgb, 0.20), color(rgb, 0.)).ok()?;
                self.ctx
                    .CreateRadialGradientBrush(
                        &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                            radiusX: 52.,
                            radiusY: 52.,
                            ..Default::default()
                        },
                        None,
                        &stops,
                    )
                    .ok()
            });
        }
    }

    fn decode(&self, bytes: &[u8]) -> Result<(ID2D1Bitmap1, Option<u32>)> {
        let wic = self
            .wic
            .as_ref()
            .filter(|_| !bytes.is_empty() && bytes.len() <= 1_048_576)
            .ok_or_else(|| Error::from_hresult(E_FAIL))?;
        unsafe {
            let stream = wic.CreateStream()?;
            stream.InitializeFromMemory(bytes)?;
            let decoder = wic.CreateDecoderFromStream(
                &stream,
                std::ptr::null(),
                WICDecodeMetadataCacheOnDemand,
            )?;
            let frame = decoder.GetFrame(0)?;
            let (mut width, mut height) = (0, 0);
            frame.GetSize(&mut width, &mut height)?;
            if width.max(height) > 4096 || width.min(height) == 0 {
                return Err(Error::from_hresult(E_FAIL));
            }
            let converter = wic.CreateFormatConverter()?;
            converter.Initialize(
                &frame,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.,
                WICBitmapPaletteTypeCustom,
            )?;
            let accent = (|| -> Result<Option<u32>> {
                let scaler = wic.CreateBitmapScaler()?;
                scaler.Initialize(&converter, 16, 16, WICBitmapInterpolationModeFant)?;
                let mut bgra = [0u8; 1024];
                scaler.CopyPixels(std::ptr::null(), 64, &mut bgra)?;
                Ok(dominant(&bgra))
            })()
            .ok()
            .flatten();
            let bitmap = if width.max(height) > 256 {
                let clip = wic.CreateBitmapClipper()?;
                let side = width.min(height);
                clip.Initialize(
                    &converter,
                    &WICRect {
                        X: ((width - side) / 2) as i32,
                        Y: ((height - side) / 2) as i32,
                        Width: side as i32,
                        Height: side as i32,
                    },
                )?;
                let scaler = wic.CreateBitmapScaler()?;
                let size = side.min(256);
                scaler.Initialize(&clip, size, size, WICBitmapInterpolationModeFant)?;
                self.ctx.CreateBitmapFromWicBitmap(&scaler, None)?
            } else {
                self.ctx.CreateBitmapFromWicBitmap(&converter, None)?
            };
            Ok((bitmap, accent))
        }
    }

    pub fn album(&self, rect: Rect, radius: f32, accent: D2D1_COLOR_F) {
        if let Some(brush) = &self.ambient {
            let center = point(
                (rect.left + rect.right) * 0.5,
                (rect.top + rect.bottom) * 0.5,
            );
            unsafe {
                brush.SetCenter(center);
                self.ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: center,
                        radiusX: 52.,
                        radiusY: 52.,
                    },
                    brush,
                );
            }
        }
        self.rounded(rect, radius, accent);
        let image = self.artwork.as_ref().and_then(|bitmap| {
            let key = [rect.left, rect.top, rect.right, rect.bottom, radius];
            let mut cached = self.album_mask.borrow_mut();
            if !cached.as_ref().is_some_and(|(old, _)| *old == key) {
                let shape = unsafe {
                    self.factory
                        .CreateRoundedRectangleGeometry(&rounded(rect, radius))
                }
                .ok()?
                .cast()
                .ok()?;
                *cached = Some((key, shape));
            }
            Some((bitmap, cached.as_ref()?.1.clone()))
        });
        if let Some((bitmap, shape)) = image {
            self.mask(&shape, 1.);
            unsafe {
                let pixels = bitmap.GetSize();
                let side = pixels.width.min(pixels.height);
                let source = Rect::xywh(
                    (pixels.width - side) / 2.,
                    (pixels.height - side) / 2.,
                    side,
                    side,
                );
                self.ctx.DrawBitmap(
                    bitmap,
                    Some(&d2rect(rect)),
                    1.,
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    Some(&d2rect(source)),
                    None,
                );
            }
            self.pop();
        } else {
            let (x, y) = ((rect.left + rect.right) / 2., (rect.top + rect.bottom) / 2.);
            let ink = color(0xF4F6FA, 0.92);
            self.line((x - 5., y + 4.), (x - 5., y - 4.), 1.5, ink);
            self.line((x - 5., y - 4.), (x + 4., y - 6.), 1.5, ink);
            self.line((x + 4., y - 6.), (x + 4., y + 2.), 1.5, ink);
            self.rounded(Rect::xywh(x - 9., y + 2., 5., 4.), 2., ink);
            self.rounded(Rect::xywh(x, y, 5., 4.), 2., ink);
        }
    }
}

pub fn color(rgb: u32, alpha: f32) -> D2D1_COLOR_F {
    let component = |shift: u32| ((rgb >> shift) & 255u32) as f32 / 255.;
    D2D1_COLOR_F {
        r: component(16),
        g: component(8),
        b: component(0),
        a: alpha,
    }
}

pub fn point(x: f32, y: f32) -> D2D_POINT_2F {
    D2D_POINT_2F { x, y }
}

pub fn d2rect(rect: Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    }
}

pub fn rounded(rect: Rect, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: d2rect(rect),
        radiusX: radius,
        radiusY: radius,
    }
}

fn identity() -> Matrix3x2 {
    Matrix3x2 {
        M11: 1.,
        M22: 1.,
        ..Default::default()
    }
}

#[cfg(test)]
#[test]
fn font_presets_create_dwrite_formats_and_fallbacks() -> Result<()> {
    let write: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    for (preset, name) in [
        (FontPreset::ModernMix, ""),
        (FontPreset::NotoSans, ""),
        (FontPreset::SystemClassic, ""),
        (FontPreset::Custom, "Segoe UI"),
        (FontPreset::Custom, "Missing XzIsland Test Font"),
    ] {
        let formats = Graphics::build_formats(&write, 1.0, true, preset, name)?;
        let ui = formats[Font::Ui as usize].cast::<IDWriteTextFormat1>()?;
        unsafe { ui.GetFontFallback()? };
        if preset == FontPreset::Custom {
            let mut family = vec![0; unsafe { ui.GetFontFamilyNameLength() } as usize + 1];
            unsafe { ui.GetFontFamilyName(&mut family)? };
            family.pop();
            let expected = if name == "Segoe UI" {
                name
            } else {
                "Microsoft YaHei UI"
            };
            assert_eq!(String::from_utf16_lossy(&family), expected);
        }
    }
    Ok(())
}

pub(crate) fn stops(
    ctx: &ID2D1DeviceContext,
    a: D2D1_COLOR_F,
    b: D2D1_COLOR_F,
) -> Result<ID2D1GradientStopCollection> {
    unsafe {
        ID2D1RenderTarget::CreateGradientStopCollection(
            ctx,
            &[
                D2D1_GRADIENT_STOP {
                    position: 0.,
                    color: a,
                },
                D2D1_GRADIENT_STOP {
                    position: 1.,
                    color: b,
                },
            ],
            D2D1_GAMMA_2_2,
            D2D1_EXTEND_MODE_CLAMP,
        )
    }
}
pub(crate) fn linear(
    ctx: &ID2D1DeviceContext,
    a: D2D1_COLOR_F,
    b: D2D1_COLOR_F,
) -> Result<ID2D1LinearGradientBrush> {
    unsafe {
        ctx.CreateLinearGradientBrush(
            &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: point(0., 0.),
                endPoint: point(1., 1.),
            },
            None,
            &stops(ctx, a, b)?,
        )
    }
}

fn dominant(pixels: &[u8]) -> Option<u32> {
    let mut bins = [[0u32; 4]; 512];
    for pixel in pixels.as_chunks::<4>().0.iter().filter(|p| p[3] >= 128) {
        let unpremultiply = |v: u8| (u32::from(v) * 255 / u32::from(pixel[3])).min(255);
        let [b, g, r] = [pixel[0], pixel[1], pixel[2]].map(unpremultiply);
        let bin = &mut bins[(((r >> 5) << 6) | ((g >> 5) << 3) | (b >> 5)) as usize];
        bin[0] += 1;
        bin[1] += r;
        bin[2] += g;
        bin[3] += b;
    }
    let [n, r, g, b] = bins.into_iter().max_by_key(|bin| bin[0])?;
    (n != 0).then(|| ((r / n) << 16) | ((g / n) << 8) | (b / n))
}
