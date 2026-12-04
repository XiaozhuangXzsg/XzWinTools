use crate::{
    backdrop::{BackdropFrame, ScreenRect},
    geometry::{radii, Rect, KAPPA},
};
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
    write: IDWriteFactory,
    formats: [IDWriteTextFormat; 5],
    wic: Option<IWICImagingFactory>,
    artwork: Option<ID2D1Bitmap1>,
    artwork_bytes: Vec<u8>,
    backdrop: Option<(u64, ID2D1Bitmap1)>,
    swap: IDXGISwapChain1,
    _target: IDCompositionTarget,
    _composition: IDCompositionDevice,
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
                format(mono, 36., DWRITE_FONT_WEIGHT_NORMAL)?,
            ];
            Ok(Self {
                ctx,
                factory,
                brush,
                write,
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

    pub fn outline(
        &self,
        rect: Rect,
        geom: &NotchGeometry,
        tilt: f32,
    ) -> Result<ID2D1PathGeometry> {
        self.notch_path(rect, geom, tilt, true)
    }

    pub fn rim_outline(
        &self,
        rect: Rect,
        geom: &NotchGeometry,
        tilt: f32,
    ) -> Result<ID2D1PathGeometry> {
        self.notch_path(rect, geom, tilt, false)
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
        &self,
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
            let stops = ID2D1RenderTarget::CreateGradientStopCollection(
                &self.ctx,
                &[
                    D2D1_GRADIENT_STOP {
                        position: 0.,
                        color: style.rim_top,
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.,
                        color: style.rim_bottom,
                    },
                ],
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            let rim = self.ctx.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: point(0., 0.),
                    endPoint: point(0., bottom),
                },
                None,
                &stops,
            )?;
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
            self.ctx
                .DrawGeometry(rim_path, &rim, 0.65 / dpi_scale, None);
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
        if rect.left >= rect.right || rect.top >= rect.bottom {
            return;
        }
        let units: Vec<_> = text.encode_utf16().take(1024).collect();
        unsafe {
            if let Ok(layout) = self.write.CreateTextLayout(
                &units,
                &self.formats[font as usize],
                rect.right - rect.left,
                rect.bottom - rect.top,
            ) {
                if center {
                    let _ = layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
                }
                self.brush.SetColor(&fill);
                self.ctx.DrawTextLayout(
                    point(rect.left, rect.top),
                    &layout,
                    &self.brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                );
            }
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
        self.artwork = self.decode(bytes).ok();
    }

    fn decode(&self, bytes: &[u8]) -> Result<ID2D1Bitmap1> {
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
            self.ctx.CreateBitmapFromWicBitmap(&converter, None)
        }
    }

    pub fn album(&self, rect: Rect, radius: f32, accent: D2D1_COLOR_F) {
        self.rounded(rect, radius, accent);
        let image = self.artwork.as_ref().and_then(|bitmap| {
            let shape = unsafe {
                self.factory
                    .CreateRoundedRectangleGeometry(&rounded(rect, radius))
            }
            .ok()?;
            Some((bitmap, shape.cast::<ID2D1Geometry>().ok()?))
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
