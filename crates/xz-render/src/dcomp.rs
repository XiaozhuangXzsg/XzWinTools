#[path = "panel_icons.rs"]
mod panel_icons;
use crate::{
    backdrop::{BackdropFrame, ScreenRect},
    geometry::{radii, Rect, KAPPA},
};
use panel_icons::PanelIcons;
use windows::{
    core::{w, Error, Interface, Result},
    Foundation::Numerics::Matrix3x2,
    Win32::{
        Foundation::{BOOL, E_FAIL, HMODULE, HWND},
        Graphics::{
            Direct2D::{Common::*, *},
            Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP},
            Direct3D11::{
                D3D11CreateDevice, ID3D11Device, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                D3D11_SDK_VERSION,
            },
            DirectComposition::{
                DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget,
            },
            DirectWrite::*,
            Dxgi::{Common::*, *},
            Imaging::*,
        },
        System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
    },
};
use xz_core::NotchGeometry;

const COLOR_FORMAT: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM;

#[derive(Clone, Copy)]
pub(crate) enum Font {
    Small,
    Ui,
    Title,
    Mono,
    Clock,
}

pub(crate) struct GlassStyle {
    pub tint: D2D1_COLOR_F,
    pub outline: D2D1_COLOR_F,
    pub rim_top: D2D1_COLOR_F,
    pub rim_bottom: D2D1_COLOR_F,
}

pub(crate) struct Graphics {
    pub ctx: ID2D1DeviceContext,
    pub factory: ID2D1Factory,
    brush: ID2D1SolidColorBrush,
    icons: PanelIcons,
    shell: Option<ShellPaths>,
    round_stroke: ID2D1StrokeStyle,
    dash_stroke: ID2D1StrokeStyle,
    progress: ID2D1LinearGradientBrush,
    tile: ID2D1LinearGradientBrush,
    telemetry: ID2D1LinearGradientBrush,
    ring_paths: std::cell::RefCell<Vec<([f32; 4], ID2D1PathGeometry)>>,
    album_mask: std::cell::RefCell<Option<([f32; 5], ID2D1Geometry)>>,
    rim: Option<(D2D1_COLOR_F, D2D1_COLOR_F, ID2D1LinearGradientBrush)>,
    album_accent: Option<u32>,
    ambient: Option<ID2D1RadialGradientBrush>,
    formats: [IDWriteTextFormat; 5],
    wic: Option<IWICImagingFactory>,
    artwork: Option<ID2D1Bitmap1>,
    artwork_bytes: Vec<u8>,
    backdrop: Option<(u64, ID2D1Bitmap1)>,
    swap: IDXGISwapChain1,
    _target: IDCompositionTarget,
    _composition: IDCompositionDevice,
}

struct ShellPaths {
    geometry: [f32; 7],
    fill: ID2D1PathGeometry,
    rim: ID2D1PathGeometry,
}

impl Graphics {
    pub fn new(hwnd: HWND, width: u32, height: u32, dpi: u32) -> Result<Self> {
        unsafe {
            let mut device: Option<ID3D11Device> = None;
            let mut create = |driver| {
                D3D11CreateDevice(
                    None,
                    driver,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    None,
                )
            };
            create(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| create(D3D_DRIVER_TYPE_WARP))?;
            let device = device.ok_or_else(|| Error::from_hresult(E_FAIL))?;
            let dxgi: IDXGIDevice = device.cast()?;
            let adapter = dxgi.GetAdapter()?;
            let factory: IDXGIFactory2 = adapter.GetParent()?;
            let swap = factory.CreateSwapChainForComposition(
                &device,
                &DXGI_SWAP_CHAIN_DESC1 {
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
                    SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                    AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                    Flags: 0,
                },
                None,
            )?;
            let composition: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
            let target = composition.CreateTargetForHwnd(hwnd, true)?;
            let visual = composition.CreateVisual()?;
            visual.SetContent(&swap)?;
            target.SetRoot(&visual)?;
            composition.Commit()?;

            let d2d = D2D1CreateDevice(&dxgi, None)?;
            let ctx = d2d.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let surface: IDXGISurface = swap.GetBuffer(0)?;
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
            let progress = linear(&ctx, color(0x3B82F6, 1.), color(0x60CDFF, 1.))?;
            let tile = linear(&ctx, color(0x2563EB, 1.), color(0x3B82F6, 1.))?;
            let telemetry = linear(&ctx, color(0x38BDF8, 1.), color(0x60CDFF, 1.))?;
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let mut collection: Option<IDWriteFontCollection> = None;
            write.GetSystemFontCollection(&mut collection, false)?;
            let mut has_cascadia = BOOL(0);
            if let Some(collection) = &collection {
                collection.FindFamilyName(w!("Cascadia Mono"), &mut 0, &mut has_cascadia)?;
            }
            let mono = if has_cascadia.as_bool() {
                w!("Cascadia Mono")
            } else {
                w!("Consolas")
            };
            let mut variable = BOOL(0);
            if let Some(collection) = &collection {
                collection.FindFamilyName(
                    w!("Segoe UI Variable Display"),
                    &mut 0,
                    &mut variable,
                )?;
            }
            let clock = if variable.as_bool() {
                w!("Segoe UI Variable Display")
            } else {
                w!("Segoe UI")
            };
            let ui = w!("Microsoft YaHei UI");
            let format = |family, size, weight| -> Result<IDWriteTextFormat> {
                let format = write.CreateTextFormat(
                    family,
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("zh-CN"),
                )?;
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
            let formats = [
                format(ui, 10., DWRITE_FONT_WEIGHT_NORMAL)?,
                format(ui, 12., DWRITE_FONT_WEIGHT_NORMAL)?,
                format(ui, 15., DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
                format(mono, 11., DWRITE_FONT_WEIGHT_NORMAL)?,
                format(clock, 38., DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
            ];
            Ok(Self {
                ctx,
                factory,
                brush,
                icons,
                shell: None,
                round_stroke,
                dash_stroke,
                progress,
                tile,
                telemetry,
                ring_paths: std::cell::RefCell::new(Vec::with_capacity(2)),
                album_mask: Default::default(),
                rim: None,
                album_accent: None,
                ambient: None,
                formats,
                swap,
                _target: target,
                _composition: composition,
                wic: CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok(),
                artwork: None,
                artwork_bytes: Vec::new(),
                backdrop: None,
            })
        }
    }

    pub fn begin(&self) {
        unsafe {
            self.ctx.BeginDraw();
            self.ctx.Clear(None);
        }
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
            tilt,
        ];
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
        let (ear, eh, corner, ch) = radii(rect, geom);
        let (l, r, t, b) = (rect.left, rect.right, rect.top, rect.bottom);
        let (left_ear, right_ear) = (ear - tilt, ear + tilt);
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
            if filled {
                sink.BeginFigure(point(l - left_ear, t - 1.5), D2D1_FIGURE_BEGIN_FILLED);
                sink.AddLine(point(r + right_ear, t - 1.5));
                sink.AddLine(point(r + right_ear, t));
            } else {
                sink.BeginFigure(point(r + right_ear, t), D2D1_FIGURE_BEGIN_HOLLOW);
            }
            cubic(
                point(r + right_ear * (1. - KAPPA), t),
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
                point(l - left_ear * (1. - KAPPA), t),
                point(l - left_ear, t),
            );
            sink.EndFigure(if filled {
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
    pub fn update_backdrop(&mut self, frame: &BackdropFrame) -> Result<()> {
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

    pub fn glass_layered(
        &mut self,
        fill_path: &ID2D1PathGeometry,
        rim_path: &ID2D1PathGeometry,
        style: &GlassStyle,
        bottom: f32,
        dpi_scale: f32,
        backdrop: Option<(u64, ScreenRect)>,
    ) -> Result<()> {
        let background = backdrop.and_then(|(requested, region)| {
            let (seq, bitmap) = self.backdrop.as_ref()?;
            (*seq == requested).then_some((bitmap, region))
        });
        let geometric_mask: ID2D1Geometry = fill_path.cast()?;
        unsafe {
            let (top, end) = (style.rim_top, style.rim_bottom);
            if !self
                .rim
                .as_ref()
                .is_some_and(|(a, b, _)| *a == top && *b == end)
            {
                self.rim = Some((top, end, linear(&self.ctx, top, end)?));
            }
            let rim = &self.rim.as_ref().unwrap().2;
            rim.SetEndPoint(point(0., bottom));
            self.begin();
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
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    None,
                    None,
                );
                self.brush.SetColor(&tint);
                self.ctx
                    .FillRectangle(&D2D_RECT_F { top: -1.5, ..dest }, &self.brush);
                self.pop();
            } else {
                tint.a = 1.;
                self.brush.SetColor(&tint);
                self.ctx.FillGeometry(fill_path, &self.brush, None);
            }
            self.brush.SetColor(&style.outline);
            self.ctx
                .DrawGeometry(rim_path, &self.brush, 1. / dpi_scale, None);
            self.ctx.DrawGeometry(rim_path, rim, 1. / dpi_scale, None);
        }
        Ok(())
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
            self.ctx.DrawText(
                &units[..len],
                format,
                &d2rect(rect),
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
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
    pub fn gradient(&self, rect: Rect, radius: f32, tile: bool) {
        let brush = if tile { &self.tile } else { &self.progress };
        unsafe {
            brush.SetStartPoint(point(rect.left, rect.top));
            brush.SetEndPoint(if tile {
                point(rect.left, rect.bottom)
            } else {
                point(rect.right, rect.top)
            });
            self.ctx.FillRoundedRectangle(&rounded(rect, radius), brush);
        }
    }
    pub fn ring(&self, x: f32, y: f32, radius: f32, fraction: f32, track: D2D1_COLOR_F) {
        let ellipse = D2D1_ELLIPSE {
            point: point(x, y),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            self.brush.SetColor(&track);
            self.ctx.DrawEllipse(&ellipse, &self.brush, 4., None);
            let fraction = fraction.clamp(0., 1.);
            if fraction <= 0. {
                return;
            }
            self.telemetry.SetStartPoint(point(x - radius, y));
            self.telemetry.SetEndPoint(point(x + radius, y));
            let key = [x, y, radius, fraction];
            let mut cached = self.ring_paths.borrow_mut();
            let index = if let Some(index) = cached.iter().position(|(old, _)| *old == key) {
                index
            } else {
                let Ok(path) = self.factory.CreatePathGeometry() else {
                    return;
                };
                let Ok(sink) = path.Open() else { return };
                sink.BeginFigure(point(x, y - radius), D2D1_FIGURE_BEGIN_HOLLOW);
                for part in 1..=2 {
                    let angle = fraction * std::f32::consts::PI * part as f32;
                    sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: point(x + radius * angle.sin(), y - radius * angle.cos()),
                        size: D2D_SIZE_F {
                            width: radius,
                            height: radius,
                        },
                        sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                        arcSize: D2D1_ARC_SIZE_SMALL,
                        rotationAngle: 0.,
                    });
                }
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                if sink.Close().is_err() {
                    return;
                }
                if let Some(index) = cached.iter().position(|(old, _)| old[..2] == key[..2]) {
                    cached[index] = (key, path);
                    index
                } else {
                    if cached.len() == 2 {
                        cached.remove(0);
                    }
                    cached.push((key, path));
                    cached.len() - 1
                }
            };
            let path = &cached[index].1;
            self.telemetry.SetOpacity(0.18);
            self.ctx
                .DrawGeometry(path, &self.telemetry, 8., &self.round_stroke);
            self.telemetry.SetOpacity(1.);
            self.ctx
                .DrawGeometry(path, &self.telemetry, 4., &self.round_stroke);
        }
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
        self.album_accent = accent;
        self.ambient = self.album_accent.and_then(|rgb| unsafe {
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

pub(crate) fn color(rgb: u32, alpha: f32) -> D2D1_COLOR_F {
    let component = |shift: u32| ((rgb >> shift) & 255u32) as f32 / 255.;
    D2D1_COLOR_F {
        r: component(16),
        g: component(8),
        b: component(0),
        a: alpha,
    }
}

fn point(x: f32, y: f32) -> D2D_POINT_2F {
    D2D_POINT_2F { x, y }
}

fn d2rect(rect: Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    }
}

fn rounded(rect: Rect, radius: f32) -> D2D1_ROUNDED_RECT {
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

fn stops(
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
fn linear(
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
