//! Three-pass, premultiplied D3D11 liquid glass for native composition surfaces.
#![allow(dead_code, reason = "render entry points are wired by the UI branch")]

use std::{
    ffi::{c_void, CStr},
    mem::size_of,
    ptr, slice,
    sync::OnceLock,
};

use windows::{
    core::{Error, Interface, Result, HRESULT, PCSTR},
    Win32::{
        Foundation::{E_FAIL, E_INVALIDARG, RECT},
        Graphics::{
            Direct3D::{ID3DBlob, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST},
            Direct3D11::{
                ID3D11BlendState, ID3D11Buffer, ID3D11Device, ID3D11DeviceContext,
                ID3D11PixelShader, ID3D11RasterizerState, ID3D11RenderTargetView,
                ID3D11SamplerState, ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
                D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE,
                D3D11_BLEND_DESC, D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_ONE, D3D11_BLEND_OP_ADD,
                D3D11_BUFFER_DESC, D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_COMPARISON_NEVER,
                D3D11_CULL_NONE, D3D11_FILL_SOLID, D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT,
                D3D11_RASTERIZER_DESC, D3D11_RENDER_TARGET_BLEND_DESC,
                D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION, D3D11_SAMPLER_DESC, D3D11_TEXTURE2D_DESC,
                D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_USAGE_DEFAULT, D3D11_VIEWPORT,
            },
            Dxgi::Common::{DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_SAMPLE_DESC},
        },
    },
};

use super::gpu_backdrop::BackdropSample;

const MAX_BLUR_TAPS: f32 = 10.0;
const MAX_BLUR_PAIRS: usize = 5;
const MIN_AA_WIDTH_PX: f32 = 0.75;

/// Precomputes normalized, bilinear tap-folded Gaussian weights on the CPU so
/// `BlurHorizontal` and `BlurVertical` cut texture fetches nearly in half and
/// execute zero `exp()` instructions per pixel while remaining mathematically
/// identical to the full discrete 1D Gaussian kernel.
fn build_folded_gaussian_kernel(sigma: f32, taps: f32) -> (f32, usize, [[f32; 4]; MAX_BLUR_PAIRS]) {
    let sigma = sigma.clamp(0.25, 10.0);
    let n = (taps.round() as usize).min(MAX_BLUR_PAIRS * 2);
    let mut raw = [0.0_f32; MAX_BLUR_PAIRS * 2 + 1];
    raw[0] = 1.0;
    let inv_2s2 = 0.5 / (sigma * sigma);
    let mut total = 1.0_f32;
    for (k, slot) in raw.iter_mut().enumerate().skip(1).take(n) {
        let kf = k as f32;
        let w = (-kf * kf * inv_2s2).exp();
        *slot = w;
        total += 2.0 * w;
    }
    let inv_total = 1.0 / total.max(1e-6);
    let center_w = raw[0] * inv_total;
    let mut pairs = [[0.0_f32; 4]; MAX_BLUR_PAIRS];
    let mut pair_count = 0usize;
    let mut k = 1usize;
    while k <= n && pair_count < MAX_BLUR_PAIRS {
        let w1 = raw[k] * inv_total;
        if k < n {
            let w2 = raw[k + 1] * inv_total;
            let w_sum = w1 + w2;
            let offset = if w_sum > 1e-8 {
                (k as f32 * w1 + (k + 1) as f32 * w2) / w_sum
            } else {
                k as f32
            };
            pairs[pair_count] = [offset, w_sum, 0.0, 0.0];
            k += 2;
        } else {
            pairs[pair_count] = [k as f32, w1, 0.0, 0.0];
            k += 1;
        }
        pair_count += 1;
    }
    (center_w, pair_count, pairs)
}

#[derive(Clone, Copy, Debug)]
pub struct LiquidOptics {
    pub blur_sigma: f32,
    pub ior: f32,
    pub dispersion: f32,
    pub bezel_width_dp: f32,
}

/// Maps user blur (`4..=36 px`) and refraction (`0..=1`) sliders to optical HLSL parameters.
/// The `Liquid` engine (`shuding + rdev`) allows blurring down to `0.25` for crystal-clear
/// water-droplet glass while keeping a balanced soft-clear default (~2.35) at `18 px`.
pub fn resolve_liquid_optics(
    engine: xz_core::LiquidGlassEngine,
    blur_strength: f32,
    refraction: f32,
) -> LiquidOptics {
    let blur = finite(blur_strength, 4.0, 36.0, 18.0);
    let refr = finite(refraction, 0.0, 1.0, 0.75);
    match engine {
        xz_core::LiquidGlassEngine::Crystal => {
            let t = (blur - 4.0) / 32.0;
            LiquidOptics {
                // Ultra-clear optical crystal core matching the reference capsule: near-zero blur
                // by default so underlying typography stays crisp, scaling gently with user blur.
                blur_sigma: (0.25 + t * 0.55 + t * t * 1.6).clamp(0.25, 2.4),
                ior: 1.0 + refr * 0.88,
                dispersion: (refr * 0.10).clamp(0.0, 0.10),
                bezel_width_dp: 4.0 + refr * 13.0,
            }
        }
        xz_core::LiquidGlassEngine::AquaCapsule => {
            let t = (blur - 4.0) / 32.0;
            LiquidOptics {
                // Zero-haze clear optical glass core with bold convex capsule-edge magnification,
                // zero rainbow fringes, and razor-thin specular silver-white outline.
                blur_sigma: (0.25 + t * 0.35 + t * t * 0.55).clamp(0.25, 1.15),
                ior: 1.0 + refr * 1.08,
                dispersion: (refr * 0.025).clamp(0.0, 0.025),
                bezel_width_dp: 6.5 + refr * 14.5,
            }
        }
        xz_core::LiquidGlassEngine::Liquid => {
            let t = (blur - 4.0) / 32.0;
            LiquidOptics {
                // Keep default 14..18 px distinctly crisp & clear (~0.85..1.27) so Liquid Glass
                // never looks like heavy Liuli Frosted acrylic, while still scaling up to 4.5.
                blur_sigma: (0.25 + t * 0.85 + t * t * 3.4).clamp(0.25, 4.5),
                ior: 1.0 + refr * 0.72,
                dispersion: (refr * 0.24).clamp(0.0, 0.26),
                bezel_width_dp: 4.0 + refr * 9.0,
            }
        }
        xz_core::LiquidGlassEngine::Glisse
        | xz_core::LiquidGlassEngine::Lens
        | xz_core::LiquidGlassEngine::Classic => LiquidOptics {
            blur_sigma: ((blur - 4.0) / 32.0 * 4.8 + 1.5).clamp(1.4, 7.0),
            ior: 1.0 + refr * 0.64,
            dispersion: (refr * 0.20).clamp(0.0, 0.22),
            bezel_width_dp: 4.0 + refr * 7.5,
        },
    }
}

/// Converts user-facing `liquid_glass_opacity` (`0.0..=0.85`) into a linear-light tint alpha
/// that stays perceptually smooth across both dark and light liquid glass themes.
pub fn liquid_glass_tint_alpha(opacity: f32, is_light: bool) -> f32 {
    let op = finite(opacity, 0.0, 0.85, 0.12);
    if is_light {
        (op * op * 0.65 + op * 0.14).clamp(0.0, 0.68)
    } else {
        op.clamp(0.0, 0.85)
    }
}

#[derive(Clone, Copy)]
pub struct LiquidGlassParams {
    pub surface_size_px: [u32; 2],
    /// Local physical [left, top, right, bottom], before ears and shadow.
    pub bounds_px: [f32; 4],
    pub monitor_rect: [i32; 4],
    /// Desktop physical position of the composition surface's local (0, 0).
    pub widget_screen_pos_px: [i32; 2],
    pub dpi_scale: f32,
    /// Card radius, or the horizontal bottom radius of the top-flush island.
    pub corner_radius_px: f32,
    pub ear_radius_px: f32,
    pub shape_mode: u32,
    /// Local vertical offset from bounds.top to the notch's flush top edge.
    pub top_offset_px: f32,
    /// Gaussian sigma in DIPs. Zero keeps the downsample and skips the blur taps.
    pub blur_strength: f32,
    pub saturation: f32,
    pub ior: f32,
    pub dispersion: f32,
    pub bezel_width_dp: f32,
    /// Straight-alpha sRGB colors for the two rims and the body tint.
    pub tint_rgba: [f32; 4],
    pub rim_top_rgba: [f32; 4],
    pub rim_bottom_rgba: [f32; 4],
    pub shadow_alpha: f32,
    pub adaptive_light: f32,
    pub pointer_px: [f32; 2],
    /// Zero disables pointer glint.
    pub glint_strength: f32,
    /// Optional upper bound in [0, 1] on the backdrop provider's live blend.
    pub live_blend: f32,
    /// Selectable optical shader model: Liquid (shuding + rdev), Glisse (iOS 26), Lens, or Classic.
    pub engine: xz_core::LiquidGlassEngine,
    /// When `true` and a verified Lag-1 clean blur snapshot exists, skip Pass 1/2 blur
    /// recomputation and composite directly from `clean_vertical` (prevents desktop-locked
    /// widgets from ever showing upper-window pixels during occlusion or minimize animations).
    pub freeze_blur: bool,
    /// When `true`, the previous frame's `blur.vertical` has been verified free of upper-window
    /// occlusion and may be promoted into the Lag-1 `clean_vertical` snapshot before overwriting.
    pub commit_clean_blur: bool,
}

impl Default for LiquidGlassParams {
    fn default() -> Self {
        Self {
            surface_size_px: [1, 1],
            bounds_px: [0.0, 0.0, 1.0, 1.0],
            monitor_rect: [0; 4],
            widget_screen_pos_px: [0; 2],
            dpi_scale: 1.0,
            corner_radius_px: 16.0,
            ear_radius_px: 0.0,
            shape_mode: 0,
            top_offset_px: 0.0,
            blur_strength: 3.0,
            saturation: 1.18,
            ior: 1.46,
            dispersion: 0.16,
            bezel_width_dp: 8.0,
            tint_rgba: [0.87, 0.91, 0.96, 0.07],
            rim_top_rgba: [0.96, 0.98, 1.0, 0.74],
            rim_bottom_rgba: [0.89, 0.92, 0.96, 0.63],
            shadow_alpha: 0.18,
            adaptive_light: 0.6,
            pointer_px: [0.0; 2],
            glint_strength: 0.0,
            live_blend: 1.0,
            engine: xz_core::LiquidGlassEngine::Liquid,
            freeze_blur: false,
            commit_clean_blur: false,
        }
    }
}

struct Optics {
    bounds: [f32; 4],
    radii: [f32; 4],
    dpi: f32,
    bezel: f32,
    ior: f32,
    dispersion: f32,
}

impl Optics {
    fn new(params: &LiquidGlassParams) -> Self {
        let mut bounds = params.bounds_px;
        let notch = params.shape_mode == 1;
        if notch {
            bounds[1] += params.top_offset_px;
        }
        let half_width = ((bounds[2] - bounds[0]) * 0.5).max(0.0);
        let height = (bounds[3] - bounds[1]).max(0.0);
        let bottom = finite(params.corner_radius_px, 0.0, half_width, 0.0);
        let ear = if notch {
            finite(params.ear_radius_px, 0.0, 512.0, 0.0)
        } else {
            0.0
        };
        let squash = (height / (bottom + ear).max(f32::EPSILON)).min(1.0);
        let dpi = finite(params.dpi_scale, 0.5, 8.0, 1.0);
        Self {
            bounds,
            radii: [bottom, ear, bottom * squash, ear * squash],
            dpi,
            bezel: finite(params.bezel_width_dp, 0.25, 32.0, 8.0) * dpi,
            ior: finite(params.ior, 1.0, 2.5, 1.46),
            dispersion: finite(params.dispersion, 0.0, 0.35, 0.0),
        }
    }
}

#[repr(C, align(16))]
struct GlassConstants {
    bounds: [f32; 4],
    // xy is crop origin in the surface; zw is the allocated texture size.
    crop: [f32; 4],
    // xy is the active half-resolution size; zw is the widget origin relative to its monitor.
    region: [f32; 4],
    // xy is monitor size; z is the live weight; w is the DXGI rotation enum.
    monitor: [f32; 4],
    radii: [f32; 4],
    // x is DPI scale; y is shape mode; z is the bezel width in pixels; w is the IOR.
    geometry: [f32; 4],
    // x is dispersion; y is half-resolution sigma; z is tap radius; w is saturation.
    filter: [f32; 4],
    tint: [f32; 4],
    rim_top: [f32; 4],
    rim_bottom: [f32; 4],
    // x is shadow strength; y is tone protection; z is luminance; w is pointer strength.
    lighting: [f32; 4],
    // xy is the pointer position; zw are the AA width and inset ring distance.
    detail: [f32; 4],
    // x and y indicate presence of wallpaper and live SRVs respectively.
    sources: [f32; 4],
    // x is center Gaussian weight; y is folded bilinear pair count (0..=5).
    blur_meta: [f32; 4],
    // Each entry stores (half-res tap offset, combined symmetric pair weight, 0, 0).
    blur_taps: [[f32; 4]; MAX_BLUR_PAIRS],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BlurCacheKey {
    live_ptr: usize,
    live_generation: u64,
    wallpaper_ptr: usize,
    active: [u32; 2],
    crop_bits: [u32; 2],
    region_origin_bits: [u32; 2],
    monitor_bits: [u32; 4],
    filter_bits: [u32; 3],
}

pub(crate) struct LiquidGlassPipeline {
    vertex: ID3D11VertexShader,
    horizontal: ID3D11PixelShader,
    vertical: ID3D11PixelShader,
    composite_classic: ID3D11PixelShader,
    composite_glisse: ID3D11PixelShader,
    composite_lens: ID3D11PixelShader,
    composite_liquid: ID3D11PixelShader,
    composite_crystal: ID3D11PixelShader,
    composite_aqua_capsule: ID3D11PixelShader,
    constants: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    rasterizer: ID3D11RasterizerState,
    rasterizer_scissor: ID3D11RasterizerState,
    blend: ID3D11BlendState,
    blur: Option<BlurTargets>,
    blur_key: Option<BlurCacheKey>,
}

struct BlurTarget {
    texture: ID3D11Texture2D,
    rtv: ID3D11RenderTargetView,
    srv: ID3D11ShaderResourceView,
}

const BLUR_BUCKET_PX: u32 = 64;
const BLUR_SHRINK_IDLE_FRAMES: u16 = 90;

fn quantize_blur_capacity(active: [u32; 2]) -> [u32; 2] {
    let q = |v: u32| {
        v.max(1)
            .div_ceil(BLUR_BUCKET_PX)
            .saturating_mul(BLUR_BUCKET_PX)
            .min(D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION)
    };
    [q(active[0]), q(active[1])]
}

fn next_blur_capacity(current: Option<([u32; 2], u16)>, active: [u32; 2]) -> ([u32; 2], u16, bool) {
    let needed = quantize_blur_capacity(active);
    let Some((cur_size, small_streak)) = current else {
        return (needed, 0, true);
    };
    if active[0] > cur_size[0] || active[1] > cur_size[1] {
        return (
            [needed[0].max(cur_size[0]), needed[1].max(cur_size[1])],
            0,
            true,
        );
    }
    let much_smaller = (cur_size[0] > 128 && active[0].saturating_mul(2) < cur_size[0])
        || (cur_size[1] > 128 && active[1].saturating_mul(2) < cur_size[1]);
    if much_smaller {
        let next_streak = small_streak.saturating_add(1);
        if next_streak >= BLUR_SHRINK_IDLE_FRAMES && needed != cur_size {
            return (needed, 0, true);
        }
        return (cur_size, next_streak, false);
    }
    (cur_size, 0, false)
}

struct BlurTargets {
    size: [u32; 2],
    small_streak: u16,
    horizontal: BlurTarget,
    vertical: BlurTarget,
    /// Lazily allocated only when `params.commit_clean_blur` is requested (legacy non-WGC
    /// desktop-locked widgets), saving 33% RGBA16F blur VRAM on Main Island, Settings, Dock,
    /// and Win11 borderless-WGC widgets.
    clean_vertical: Option<BlurTarget>,
    has_clean_snapshot: bool,
    vertical_origin_px: [i32; 2],
    vertical_crop_bits: [u32; 2],
    vertical_active: [u32; 2],
    clean_origin_px: [i32; 2],
    clean_crop_bits: [u32; 2],
    clean_active: [u32; 2],
}

impl BlurTarget {
    fn new(device: &ID3D11Device, [width, height]: [u32; 2]) -> Result<Self> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R16G16B16A16_FLOAT,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32,
            ..Default::default()
        };
        let (mut texture, mut rtv, mut srv) = (None, None, None);
        unsafe {
            device.CreateTexture2D(&desc, None, Some(&mut texture))?;
            let texture = texture.ok_or(E_FAIL)?;
            device.CreateRenderTargetView(&texture, None, Some(&mut rtv))?;
            device.CreateShaderResourceView(&texture, None, Some(&mut srv))?;
            Ok(Self {
                texture,
                rtv: rtv.ok_or(E_FAIL)?,
                srv: srv.ok_or(E_FAIL)?,
            })
        }
    }
}

impl LiquidGlassPipeline {
    pub(crate) fn new(device: &ID3D11Device) -> Result<Self> {
        let shaders = shaders()?;
        let (
            mut vertex,
            mut constants,
            mut sampler,
            mut rasterizer,
            mut rasterizer_scissor,
            mut blend,
        ) = (None, None, None, None, None, None);
        let pixel = |bytecode: &[u8]| -> Result<ID3D11PixelShader> {
            let mut shader = None;
            unsafe { device.CreatePixelShader(bytecode, None, Some(&mut shader))? };
            shader.ok_or_else(|| E_FAIL.into())
        };
        unsafe {
            device.CreateVertexShader(&shaders.vertex, None, Some(&mut vertex))?;
            device.CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: size_of::<GlassConstants>() as u32,
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut constants),
            )?;
            device.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    MaxAnisotropy: 1,
                    ComparisonFunc: D3D11_COMPARISON_NEVER,
                    ..Default::default()
                },
                Some(&mut sampler),
            )?;
            device.CreateRasterizerState(
                &D3D11_RASTERIZER_DESC {
                    FillMode: D3D11_FILL_SOLID,
                    CullMode: D3D11_CULL_NONE,
                    DepthClipEnable: true.into(),
                    ..Default::default()
                },
                Some(&mut rasterizer),
            )?;
            device.CreateRasterizerState(
                &D3D11_RASTERIZER_DESC {
                    FillMode: D3D11_FILL_SOLID,
                    CullMode: D3D11_CULL_NONE,
                    DepthClipEnable: true.into(),
                    ScissorEnable: true.into(),
                    ..Default::default()
                },
                Some(&mut rasterizer_scissor),
            )?;
            let mut blend_desc = D3D11_BLEND_DESC::default();
            blend_desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            device.CreateBlendState(&blend_desc, Some(&mut blend))?;
        }
        Ok(Self {
            vertex: vertex.ok_or(E_FAIL)?,
            horizontal: pixel(&shaders.horizontal)?,
            vertical: pixel(&shaders.vertical)?,
            composite_classic: pixel(&shaders.composite_classic)?,
            composite_glisse: pixel(&shaders.composite_glisse)?,
            composite_lens: pixel(&shaders.composite_lens)?,
            composite_liquid: pixel(&shaders.composite_liquid)?,
            composite_crystal: pixel(&shaders.composite_crystal)?,
            composite_aqua_capsule: pixel(&shaders.composite_aqua_capsule)?,
            constants: constants.ok_or(E_FAIL)?,
            sampler: sampler.ok_or(E_FAIL)?,
            rasterizer: rasterizer.ok_or(E_FAIL)?,
            rasterizer_scissor: rasterizer_scissor.ok_or(E_FAIL)?,
            blend: blend.ok_or(E_FAIL)?,
            blur: None,
            blur_key: None,
        })
    }

    pub(crate) fn release_blur_targets(&mut self) {
        self.blur = None;
        self.blur_key = None;
    }

    pub(crate) fn has_cached_blur(&self) -> bool {
        self.blur.is_some() && self.blur_key.is_some()
    }

    pub(crate) fn has_clean_blur(&self) -> bool {
        self.blur
            .as_ref()
            .is_some_and(|blur| blur.has_clean_snapshot)
    }

    fn compute_blur_geometry(params: &LiquidGlassParams) -> Option<(Optics, f32, f32, [u32; 2])> {
        let optics = Optics::new(params);
        let [left, top, right, bottom] = optics.bounds;
        let [width, height] = params.surface_size_px;
        if !optics.bounds.into_iter().all(f32::is_finite)
            || right <= left
            || bottom <= top
            || width.min(height) == 0
            || width.max(height) > D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION
        {
            return None;
        }
        let sigma = finite(params.blur_strength, 0.0, 32.0, 0.0) * optics.dpi * 0.5;
        let taps = (sigma * 3.0).ceil().min(MAX_BLUR_TAPS);
        let max_refr = (2.0 * optics.bezel).max(24.0 * optics.dpi);
        let padding = (2.0 * taps + max_refr + 4.0).ceil();
        let crop_x = (left - optics.radii[1] - padding).floor();
        let crop_y = (top - padding).floor();
        let half_width = ((right + optics.radii[1] + padding - crop_x) * 0.5).ceil();
        let half_height = ((bottom + padding - crop_y) * 0.5).ceil();
        if half_width.max(half_height) > D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION as f32 {
            return None;
        }
        Some((
            optics,
            crop_x,
            crop_y,
            [half_width as u32, half_height as u32],
        ))
    }

    pub(crate) fn has_clean_blur_for(&self, origin_px: [i32; 2]) -> bool {
        self.blur
            .as_ref()
            .is_some_and(|blur| blur.has_clean_snapshot && blur.clean_origin_px == origin_px)
    }

    /// Strict clean-blur eligibility check validating origin, crop offset, active size, and
    /// allocation capacity so frozen fast-path never renders a grey or misaligned card on resize.
    pub(crate) fn has_clean_blur_for_params(&self, params: &LiquidGlassParams) -> bool {
        let Some(blur) = self.blur.as_ref() else {
            return false;
        };
        if !blur.has_clean_snapshot || blur.clean_origin_px != params.widget_screen_pos_px {
            return false;
        }
        let Some((_optics, crop_x, crop_y, active)) = Self::compute_blur_geometry(params) else {
            return false;
        };
        active[0] <= blur.size[0]
            && active[1] <= blur.size[1]
            && blur.clean_crop_bits == [crop_x.to_bits(), crop_y.to_bits()]
            && blur.clean_active == active
    }

    /// Draws the backdrop before D2D content. The caller owns synchronization,
    /// uses this pipeline on its device's immediate context, and begins D2D after
    /// this call. `target_rtv` is a BGRA UNORM composition target.
    pub(crate) fn render(
        &mut self,
        device: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        target_rtv: &ID3D11RenderTargetView,
        sample: &BackdropSample,
        params: &LiquidGlassParams,
    ) -> Result<()> {
        let optics = Optics::new(params);
        let [left, top, right, bottom] = optics.bounds;
        let [width, height] = params.surface_size_px;
        if !optics.bounds.into_iter().all(f32::is_finite)
            || right <= left
            || bottom <= top
            || width.min(height) == 0
            || width.max(height) > D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION
        {
            return Err(E_INVALIDARG.into());
        }

        let sigma = finite(params.blur_strength, 0.0, 32.0, 0.0) * optics.dpi * 0.5;
        let taps = (sigma * 3.0).ceil().min(MAX_BLUR_TAPS);
        // Reserve space for the Gaussian support plus maximum Glisse/Lens refraction reach.
        let max_refr = (2.0 * optics.bezel).max(24.0 * optics.dpi);
        let padding = (2.0 * taps + max_refr + 4.0).ceil();
        let crop_x = (left - optics.radii[1] - padding).floor();
        let crop_y = (top - padding).floor();
        let half_width = ((right + optics.radii[1] + padding - crop_x) * 0.5).ceil();
        let half_height = ((bottom + padding - crop_y) * 0.5).ceil();
        if half_width.max(half_height) > D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION as f32 {
            return Err(E_INVALIDARG.into());
        }
        let active = [half_width as u32, half_height as u32];
        let (capacity, next_streak, blur_reallocated) =
            next_blur_capacity(self.blur.as_ref().map(|b| (b.size, b.small_streak)), active);
        let crop_bits = [crop_x.to_bits(), crop_y.to_bits()];
        if blur_reallocated {
            self.blur = Some(BlurTargets {
                size: capacity,
                small_streak: 0,
                horizontal: BlurTarget::new(device, capacity)?,
                vertical: BlurTarget::new(device, capacity)?,
                clean_vertical: None,
                has_clean_snapshot: false,
                vertical_origin_px: params.widget_screen_pos_px,
                vertical_crop_bits: crop_bits,
                vertical_active: active,
                clean_origin_px: params.widget_screen_pos_px,
                clean_crop_bits: crop_bits,
                clean_active: active,
            });
            self.blur_key = None;
        } else if let Some(b) = self.blur.as_mut() {
            b.small_streak = next_streak;
        }
        let blur = self.blur.as_mut().ok_or(E_FAIL)?;
        let use_frozen = params.freeze_blur
            && !blur_reallocated
            && blur.has_clean_snapshot
            && blur.clean_vertical.is_some()
            && blur.clean_origin_px == params.widget_screen_pos_px
            && blur.clean_crop_bits == crop_bits
            && blur.clean_active == active;
        let [mx, my, mr, mb] = if sample.monitor_rect[2] > sample.monitor_rect[0]
            && sample.monitor_rect[3] > sample.monitor_rect[1]
        {
            sample.monitor_rect
        } else {
            params.monitor_rect
        };
        let [wx, wy] = params.widget_screen_pos_px;
        let live_weight = unit(sample.live_blend).min(unit(params.live_blend));
        let clamped_sigma = sigma.clamp(0.25, 10.0);
        let (center_w, pair_count, blur_taps) = build_folded_gaussian_kernel(clamped_sigma, taps);
        let constants = GlassConstants {
            bounds: optics.bounds,
            crop: [crop_x, crop_y, capacity[0] as f32, capacity[1] as f32],
            region: [
                half_width,
                half_height,
                (i64::from(wx) - i64::from(mx)) as f32,
                (i64::from(wy) - i64::from(my)) as f32,
            ],
            monitor: [
                mr.saturating_sub(mx).max(1) as f32,
                mb.saturating_sub(my).max(1) as f32,
                live_weight,
                sample.live_rotation.0 as f32,
            ],
            radii: optics.radii,
            geometry: [
                optics.dpi,
                f32::from(params.shape_mode == 1),
                optics.bezel,
                optics.ior,
            ],
            filter: [
                optics.dispersion,
                clamped_sigma,
                taps,
                finite(params.saturation, 1.0, 2.2, 1.0),
            ],
            tint: params.tint_rgba.map(unit),
            rim_top: params.rim_top_rgba.map(unit),
            rim_bottom: params.rim_bottom_rgba.map(unit),
            lighting: [
                unit(params.shadow_alpha),
                unit(params.adaptive_light),
                unit(sample.luminance),
                if params.pointer_px.into_iter().all(f32::is_finite) {
                    unit(params.glint_strength)
                } else {
                    0.0
                },
            ],
            detail: [
                params.pointer_px[0],
                params.pointer_px[1],
                MIN_AA_WIDTH_PX,
                0.0,
            ],
            sources: [
                f32::from(sample.wallpaper_srv.is_some()),
                f32::from(sample.live_srv.is_some()),
                f32::from(!use_frozen),
                0.0,
            ],
            blur_meta: [center_w, pair_count as f32, 0.0, 0.0],
            blur_taps,
        };

        unsafe {
            ctx.UpdateSubresource(
                &self.constants,
                0,
                None,
                ptr::from_ref(&constants).cast(),
                0,
                0,
            );
            ctx.IASetInputLayout(None);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(&self.vertex, None);
            ctx.HSSetShader(None, None);
            ctx.DSSetShader(None, None);
            ctx.GSSetShader(None, None);
            ctx.RSSetState(&self.rasterizer);
            ctx.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            ctx.PSSetConstantBuffers(0, Some(&[Some(self.constants.clone())]));
            ctx.OMSetBlendState(None, None, u32::MAX);
        }
        let blur_key = BlurCacheKey {
            live_ptr: sample
                .live_srv
                .as_ref()
                .map_or(0, |srv| srv.as_raw() as usize),
            live_generation: sample.live_generation,
            wallpaper_ptr: sample
                .wallpaper_srv
                .as_ref()
                .map_or(0, |srv| srv.as_raw() as usize),
            active,
            crop_bits: [constants.crop[0].to_bits(), constants.crop[1].to_bits()],
            region_origin_bits: [constants.region[2].to_bits(), constants.region[3].to_bits()],
            monitor_bits: constants.monitor.map(f32::to_bits),
            filter_bits: [
                constants.filter[1].to_bits(),
                constants.filter[2].to_bits(),
                constants.filter[3].to_bits(),
            ],
        };
        let need_blur = !use_frozen
            && (blur_reallocated || sample.has_new_frame || self.blur_key != Some(blur_key));
        if need_blur {
            // Lag-1 clean snapshot: before overwriting `blur.vertical` with the newest live frame,
            // promote the *previous* verified-clean `blur.vertical` into `clean_vertical`.
            // Even if an upper window just entered the screen on the newest frame, `clean_vertical`
            // strictly retains an unpolluted dynamic wallpaper frame.
            if params.commit_clean_blur && self.blur_key.is_some() {
                let clean = match blur.clean_vertical.as_ref() {
                    Some(c) => c,
                    None => blur
                        .clean_vertical
                        .insert(BlurTarget::new(device, blur.size)?),
                };
                unsafe {
                    ctx.CopyResource(&clean.texture, &blur.vertical.texture);
                }
                blur.clean_origin_px = blur.vertical_origin_px;
                blur.clean_crop_bits = blur.vertical_crop_bits;
                blur.clean_active = blur.vertical_active;
                blur.has_clean_snapshot = true;
            }
            draw_pass(
                ctx,
                &blur.horizontal.rtv,
                active,
                &self.horizontal,
                &[sample.wallpaper_srv.clone(), sample.live_srv.clone()],
            );
            draw_pass(
                ctx,
                &blur.vertical.rtv,
                active,
                &self.vertical,
                &[Some(blur.horizontal.srv.clone())],
            );
            blur.vertical_origin_px = params.widget_screen_pos_px;
            blur.vertical_crop_bits = crop_bits;
            blur.vertical_active = active;
            self.blur_key = Some(blur_key);
        } else if !use_frozen
            && params.commit_clean_blur
            && self.blur_key.is_some()
            && !blur.has_clean_snapshot
        {
            let clean = match blur.clean_vertical.as_ref() {
                Some(c) => c,
                None => blur
                    .clean_vertical
                    .insert(BlurTarget::new(device, blur.size)?),
            };
            unsafe {
                ctx.CopyResource(&clean.texture, &blur.vertical.texture);
            }
            blur.clean_origin_px = blur.vertical_origin_px;
            blur.clean_crop_bits = blur.vertical_crop_bits;
            blur.clean_active = blur.vertical_active;
            blur.has_clean_snapshot = true;
        }
        let composite_srv = if use_frozen {
            blur.clean_vertical
                .as_ref()
                .map_or_else(|| blur.vertical.srv.clone(), |c| c.srv.clone())
        } else {
            blur.vertical.srv.clone()
        };
        unsafe {
            ctx.ClearRenderTargetView(target_rtv, &[0.0; 4]);
            ctx.OMSetBlendState(&self.blend, None, u32::MAX);
        }
        let scissor = composite_scissor_rect(
            optics.bounds,
            optics.radii[1],
            optics.dpi,
            unit(params.shadow_alpha),
            params.surface_size_px,
        );
        if scissor.right > scissor.left && scissor.bottom > scissor.top {
            let composite_ps = match params.engine {
                xz_core::LiquidGlassEngine::Crystal => &self.composite_crystal,
                xz_core::LiquidGlassEngine::AquaCapsule => &self.composite_aqua_capsule,
                xz_core::LiquidGlassEngine::Liquid => &self.composite_liquid,
                xz_core::LiquidGlassEngine::Glisse => &self.composite_glisse,
                xz_core::LiquidGlassEngine::Lens => &self.composite_lens,
                xz_core::LiquidGlassEngine::Classic => &self.composite_classic,
            };
            let raw_wp = if !use_frozen {
                sample.wallpaper_srv.clone()
            } else {
                None
            };
            let raw_live = if !use_frozen {
                sample.live_srv.clone()
            } else {
                None
            };
            unsafe {
                ctx.RSSetState(&self.rasterizer_scissor);
                ctx.RSSetScissorRects(Some(&[scissor]));
            }
            draw_pass(
                ctx,
                target_rtv,
                params.surface_size_px,
                composite_ps,
                &[Some(composite_srv), raw_wp, raw_live],
            );
            unsafe {
                ctx.RSSetState(&self.rasterizer);
                ctx.RSSetScissorRects(None);
            }
        }
        unsafe { ctx.OMSetRenderTargets(None, None) };
        Ok(())
    }
}

fn composite_scissor_rect(
    bounds: [f32; 4],
    ear_radius_px: f32,
    dpi: f32,
    shadow_alpha: f32,
    [surface_w, surface_h]: [u32; 2],
) -> RECT {
    let has_shadow = shadow_alpha > 0.001;
    let pad = if has_shadow {
        (26.0 * dpi).ceil()
    } else {
        (2.0 * dpi).ceil().max(2.0)
    };
    let bottom_extra = if has_shadow { (6.0 * dpi).ceil() } else { 0.0 };
    let left = (bounds[0] - ear_radius_px - pad).floor().max(0.0) as i32;
    let top = (bounds[1] - pad).floor().max(0.0) as i32;
    let right = (bounds[2] + ear_radius_px + pad)
        .ceil()
        .min(surface_w as f32) as i32;
    let bottom = (bounds[3] + pad + bottom_extra)
        .ceil()
        .min(surface_h as f32) as i32;
    RECT {
        left,
        top,
        right: right.max(left),
        bottom: bottom.max(top),
    }
}

fn draw_pass(
    ctx: &ID3D11DeviceContext,
    rtv: &ID3D11RenderTargetView,
    [width, height]: [u32; 2],
    shader: &ID3D11PixelShader,
    sources: &[Option<ID3D11ShaderResourceView>],
) {
    unsafe {
        ctx.OMSetRenderTargets(Some(&[Some(rtv.clone())]), None);
        ctx.RSSetViewports(Some(&[D3D11_VIEWPORT {
            Width: width as f32,
            Height: height as f32,
            MaxDepth: 1.0,
            ..Default::default()
        }]));
        ctx.PSSetShader(shader, None);
        ctx.PSSetShaderResources(0, Some(sources));
        ctx.Draw(3, 0);
        ctx.PSSetShaderResources(0, Some(&[None, None, None]));
    }
}

fn finite(value: f32, min: f32, max: f32, default: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        default
    }
}

fn unit(value: f32) -> f32 {
    finite(value, 0.0, 1.0, 0.0)
}

#[link(name = "d3dcompiler_47", kind = "raw-dylib")]
unsafe extern "system" {
    fn D3DCompile(
        source: *const c_void,
        source_len: usize,
        source_name: PCSTR,
        defines: *const c_void,
        include: *const c_void,
        entry: PCSTR,
        profile: PCSTR,
        flags: u32,
        effect_flags: u32,
        bytecode: *mut *mut c_void,
        diagnostics: *mut *mut c_void,
    ) -> HRESULT;
}

struct ShaderBytecode {
    vertex: Vec<u8>,
    horizontal: Vec<u8>,
    vertical: Vec<u8>,
    composite_classic: Vec<u8>,
    composite_glisse: Vec<u8>,
    composite_lens: Vec<u8>,
    composite_liquid: Vec<u8>,
    composite_crystal: Vec<u8>,
    composite_aqua_capsule: Vec<u8>,
}

fn shaders() -> Result<&'static ShaderBytecode> {
    static BYTECODE: OnceLock<Result<ShaderBytecode>> = OnceLock::new();
    BYTECODE
        .get_or_init(|| {
            Ok(ShaderBytecode {
                vertex: compile(c"ScreenTriangle", c"vs_5_0")?,
                horizontal: compile(c"BlurHorizontal", c"ps_5_0")?,
                vertical: compile(c"BlurVertical", c"ps_5_0")?,
                composite_classic: compile(c"CompositeGlass", c"ps_5_0")?,
                composite_glisse: compile(c"CompositeGlisse", c"ps_5_0")?,
                composite_lens: compile(c"CompositeLens", c"ps_5_0")?,
                composite_liquid: compile(c"CompositeLiquid", c"ps_5_0")?,
                composite_crystal: compile(c"CompositeCrystal", c"ps_5_0")?,
                composite_aqua_capsule: compile(c"CompositeAquaCapsule", c"ps_5_0")?,
            })
        })
        .as_ref()
        .map_err(Clone::clone)
}

fn compile(entry: &CStr, profile: &CStr) -> Result<Vec<u8>> {
    const ENABLE_STRICTNESS: u32 = 1 << 11;
    const OPTIMIZATION_LEVEL3: u32 = 1 << 15;
    const WARNINGS_ARE_ERRORS: u32 = 1 << 18;
    let (mut code, mut messages) = (ptr::null_mut(), ptr::null_mut());
    unsafe {
        let status = D3DCompile(
            HLSL.as_ptr().cast(),
            HLSL.len(),
            PCSTR(c"liquid_glass.hlsl".as_ptr().cast()),
            ptr::null(),
            ptr::null(),
            PCSTR(entry.as_ptr().cast()),
            PCSTR(profile.as_ptr().cast()),
            ENABLE_STRICTNESS | OPTIMIZATION_LEVEL3 | WARNINGS_ARE_ERRORS,
            0,
            &mut code,
            &mut messages,
        );
        let code = (!code.is_null()).then(|| ID3DBlob::from_raw(code));
        let diagnostics = (!messages.is_null()).then(|| ID3DBlob::from_raw(messages));
        if status.is_err() {
            let message = diagnostics.as_ref().map(|blob| {
                let bytes = slice::from_raw_parts(
                    blob.GetBufferPointer().cast::<u8>(),
                    blob.GetBufferSize(),
                );
                String::from_utf8_lossy(bytes)
                    .trim_end_matches('\0')
                    .to_owned()
            });
            return Err(message.map_or_else(
                || Error::from_hresult(status),
                |text| Error::new(status, text),
            ));
        }
        let code = code.ok_or(E_FAIL)?;
        Ok(
            slice::from_raw_parts(code.GetBufferPointer().cast::<u8>(), code.GetBufferSize())
                .to_vec(),
        )
    }
}

const HLSL: &str = r"
cbuffer Glass : register(b0) {
    float4 bounds, crop, region, monitor, radii, geometry, filterParams;
    float4 tint, rimTop, rimBottom, lighting, detail, sources;
    float4 blurMeta;
    float4 blurTaps[5];
};

Texture2D<float4> source0 : register(t0);
Texture2D<float4> source1 : register(t1);
Texture2D<float4> source2 : register(t2);
SamplerState linearClamp : register(s0);
static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);

float4 ScreenTriangle(uint id : SV_VertexID) : SV_Position {
    float2 uv = float2((id << 1) & 2, id & 2);
    return float4(uv * float2(2, -2) + float2(-1, 1), 0, 1);
}

// Fast cubic sRGB-to-linear fit (max abs error < 0.0008, well below 1/255) eliminating
// expensive transcendental pow(..., 2.4) calls inside multi-tap blur loops.
float3 linearize(float3 rgb) {
    rgb = saturate(rgb);
    return rgb * (rgb * (rgb * 0.305306011 + 0.682171111) + 0.012522878);
}

float3 encodeSrgb(float3 rgb) {
    rgb = saturate(rgb);
    float3 s1 = sqrt(rgb);
    float3 s2 = sqrt(s1);
    float3 s3 = sqrt(s2);
    return saturate(0.662002687 * s1 + 0.684122060 * s2 - 0.323583601 * s3 - 0.0225411470 * rgb);
}

float2 liveUv(float2 uv) {
    // Map upright monitor coordinates back into the unrotated DXGI surface.
    if (monitor.w == 2.0) return float2(uv.y, 1.0 - uv.x);
    if (monitor.w == 3.0) return 1.0 - uv;
    if (monitor.w == 4.0) return float2(1.0 - uv.y, uv.x);
    return uv;
}

float3 backdrop(float2 localPx) {
    float2 uv = saturate((region.zw + localPx) / monitor.xy);
    // When no wallpaper texture is bound (topmost island/settings/dock), lock live blend to 1.0
    // so live desktop pixels are never washed out by the flat gray `lighting.z` fallback sheet.
    float blend = (sources.y > 0.5 && sources.x < 0.5) ? 1.0 : (monitor.z * sources.y);
    float3 wallpaper = lighting.z.xxx;
    if (sources.x > 0.5 && blend < 1.0) wallpaper = source0.SampleLevel(linearClamp, uv, 0).rgb;
    float3 color = linearize(wallpaper);
    if (blend > 0.0) {
        float3 live = linearize(source1.SampleLevel(linearClamp, liveUv(uv), 0).rgb);
        color = lerp(color, live, blend);
    }
    return color;
}

float2 blurUv(float2 halfPx) {
    // Restrict sampling to this frame's viewport within the grow-only texture.
    return clamp(halfPx, 0.5, region.xy - 0.5) / crop.zw;
}

// Exact per-tap horizontal Gaussian over full-res sRGB BGRA8 source (linearized before weighting)
// so 2px downsampling never skips source pixels or darkens high-contrast fine text.
// Vertical pass operates on 1:1 linear RGBA16F where Bilinear Tap-Folding is mathematically exact.
float4 BlurHorizontal(float4 position : SV_Position) : SV_Target {
    float2 localPx = crop.xy + 2.0 * position.xy;
    float sigma = max(filterParams.y, 0.25);
    int taps = int(filterParams.z + 0.5);
    float inv2s2 = 0.5 / (sigma * sigma);
    float3 total = backdrop(localPx);
    float weightSum = 1.0;
    [loop] for (int i = 1; i <= taps; ++i) {
        float fi = float(i);
        float w = exp(-fi * fi * inv2s2);
        float off = 2.0 * fi;
        total += (backdrop(localPx + float2(off, 0.0)) + backdrop(localPx - float2(off, 0.0))) * w;
        weightSum += 2.0 * w;
    }
    return float4(total / weightSum, 1.0);
}

float4 BlurVertical(float4 position : SV_Position) : SV_Target {
    int pairs = int(blurMeta.y + 0.5);
    float3 total = source0.SampleLevel(linearClamp, blurUv(position.xy), 0).rgb * blurMeta.x;
    [loop] for (int i = 0; i < pairs; ++i) {
        float off = blurTaps[i].x;
        float w = blurTaps[i].y;
        float3 a = source0.SampleLevel(linearClamp, blurUv(position.xy + float2(0.0, off)), 0).rgb;
        float3 b = source0.SampleLevel(linearClamp, blurUv(position.xy - float2(0.0, off)), 0).rgb;
        total += (a + b) * w;
    }
    float gray = dot(total, LUMA);
    return float4(saturate(lerp(gray.xxx, total, filterParams.w)), 1.0);
}

float roundedCardDistance(float2 p) {
    float2 halfSize = 0.5 * (bounds.zw - bounds.xy);
    float radius = min(radii.x, min(halfSize.x, halfSize.y));
    float2 q = abs(p - (bounds.xy + halfSize)) - halfSize + radius;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
}

float segmentDistance(float2 p, float2 a, float2 b) {
    float2 span = b - a;
    float t = saturate(dot(p - a, span) / max(dot(span, span), 1e-8));
    return length(p - (a + t * span));
}

// Nearest Euclidean distance to the positive quadrant of an ellipse, including
// both endpoints. In a flush notch the quarter circles can squash vertically
// to fit the available height, keeping the shoulder and bottom tangent.
float quarterArcDistance(float2 q, float2 radius) {
    float d = min(length(q - float2(radius.x, 0)), length(q - float2(0, radius.y)));
    if (radius.y <= 0.0 || q.x <= 0.0) return d;
    if (radius.x == radius.y) {
        return q.y >= 0.0 ? abs(length(q) - radius.x) : d;
    }

    // Write the quarter ellipse as y = ry * sqrt(1 - x*x/(rx*rx)).
    // Find the ascending zero of the squared-distance derivative, then test
    // the endpoints too. For q.y < 0 the descending zero is a maximum.
    float ratio = radius.y / radius.x;
    float a = (1.0 - ratio * ratio) * radius.x;
    float b = ratio * q.y;
    float x = saturate(q.x / max(a, 1e-8));
    if (b != 0.0) {
        float hi = b > 0.0 ? 1.0 : sqrt(saturate(1.0 - pow(abs(b) / max(a, 1e-8), 2.0 / 3.0)));
        if (b > 0.0 || a * hi + b * hi / sqrt(max(1.0 - hi * hi, 1e-8)) > q.x) {
            float lo = 0.0;
            // 6 bisection + 2 Newton-Raphson steps achieve ~1e-7 accuracy (100x tighter than
            // 16-step bisection) at half the loop iterations.
            [unroll] for (int i = 0; i < 6; ++i) {
                float mid = (lo + hi) * 0.5;
                float derivative = a * mid + b * mid / sqrt(max(1.0 - mid * mid, 1e-8)) - q.x;
                if (derivative < 0.0) lo = mid;
                else hi = mid;
            }
            x = (lo + hi) * 0.5;
            [unroll] for (int j = 0; j < 2; ++j) {
                float invS = rsqrt(max(1.0 - x * x, 1e-8));
                float f = a * x + b * x * invS - q.x;
                float df = a + b * invS * invS * invS;
                if (df > 1e-6) {
                    x = clamp(x - f / df, lo, hi);
                } else {
                    if (f < 0.0) lo = x;
                    else hi = x;
                    x = (lo + hi) * 0.5;
                }
            }
        } else {
            x = 1.0;
        }
    }
    return min(d, length(q - radius * float2(x, sqrt(saturate(1.0 - x * x)))));
}

// Exact Euclidean lower bound from point `p` to an axis-aligned box `[bmin, bmax]`.
// If this lower bound is >= the best distance `d` already found, the arc inside the
// box is mathematically guaranteed not to be closer and can be skipped with zero error.
float boxLowerBound(float2 p, float2 bmin, float2 bmax) {
    float2 clamped = clamp(p, bmin, bmax);
    return length(p - clamped);
}

float flushNotchDistance(float2 p) {
    float halfWidth = 0.5 * (bounds.z - bounds.x);
    float height = bounds.w - bounds.y;
    float2 q = float2(abs(p.x - (bounds.x + halfWidth)), p.y - bounds.y);
    float2 ear = radii.yw;
    float2 bottom = radii.xz;
    float2 earCenter = float2(halfWidth + ear.x, ear.y);
    float2 bottomCenter = float2(halfWidth - bottom.x, height - bottom.y);
    float2 earQ = earCenter - q;
    float2 bottomQ = q - bottomCenter;

    float d = segmentDistance(q, float2(0, 0), float2(earCenter.x, 0));
    d = min(d, segmentDistance(q, float2(halfWidth, ear.y), float2(halfWidth, bottomCenter.y)));
    d = min(d, segmentDistance(q, float2(0, height), float2(bottomCenter.x, height)));
    if (ear.y > 0.0 && boxLowerBound(q, float2(halfWidth, 0.0), float2(earCenter.x, ear.y)) < d) {
        d = min(d, quarterArcDistance(earQ, ear));
    }
    if (bottom.y > 0.0 && boxLowerBound(q, bottomCenter, float2(halfWidth, height)) < d) {
        d = min(d, quarterArcDistance(bottomQ, bottom));
    }

    bool inside = q.y >= 0.0 && q.y <= height && q.x <= halfWidth;
    if (q.y >= 0.0 && q.y < ear.y && q.x > halfWidth && q.x <= earCenter.x) {
        float2 unit = earQ / ear;
        inside = dot(unit, unit) >= 1.0;
    }
    if (inside && q.y > bottomCenter.y && q.x > bottomCenter.x) {
        float2 unit = bottomQ / bottom;
        inside = dot(unit, unit) <= 1.0;
    }
    return inside ? -d : d;
}

float signedDistance(float2 p) {
    float distance = roundedCardDistance(p);
    if (geometry.y > 0.5) distance = flushNotchDistance(p);
    return distance;
}

float3 glassSample(float2 localPx) {
    float2 uv = blurUv(0.5 * (localPx - crop.xy));
    return source0.SampleLevel(linearClamp, uv, 0).rgb;
}

float3 applyLiquidTint(float3 body, float3 tintSrgb, float tintA, float pixelLuma, bool protectDark) {
    float tintLuma = dot(tintSrgb, LUMA);
    float effA = tintA;
    if (protectDark && tintLuma > 0.50) {
        // Prevent light/white tints from washing pitch-black or dark pixels into milky gray
        // in linear light space (where even 0.02 linear white encodes to sRGB ~40/255).
        effA *= smoothstep(0.18, 0.56, pixelLuma);
    }
    return lerp(body, linearize(tintSrgb), saturate(effA));
}

float4 CompositeGlass(float4 position : SV_Position) : SV_Target {
    float2 p = position.xy;
    float sd = signedDistance(p);
    float aaWidth = max(fwidth(sd), detail.z);
    float aa = saturate(0.5 - sd / aaWidth);
    float2 grad = float2(ddx(sd), ddy(sd));
    float2 g = dot(grad, grad) > 1e-8 ? normalize(grad) : float2(0, 0);
    float dpi = geometry.x;

    float shadow = 0.0;
    if (lighting.x > 0.001 && sd > 0.0 && sd < 24.0 * dpi) {
        float offsetSd = signedDistance(p - float2(0, 3.0 * dpi));
        float falloff = max(offsetSd, 0.0) / (5.0 * dpi);
        shadow = lighting.x * exp(-0.5 * falloff * falloff);
    }
    float alpha = saturate(aa + shadow * (1.0 - aa));
    if (aa <= 0.0) return float4(float3(0, 0, 0) * alpha, alpha);

    float inward = max(-sd, 0.0);
    float bezel = geometry.z;
    float lens = saturate(1.0 - inward / bezel);
    float innerMask = smoothstep(-0.25 * aaWidth, 0.75 * aaWidth, -sd);
    float slope = 1.65 * lens * lens * (3.0 - 2.0 * lens);
    float3 normal = normalize(float3(g * slope, 1.0));
    float3 ray = refract(float3(0, 0, -1), normal, 1.0 / geometry.w);
    float2 displaced = p + ray.xy * (0.72 * bezel / max(-ray.z, 0.25));
    float3 body = glassSample(displaced);
    float prism = min(length(displaced - p) * filterParams.x, 1.35 * dpi);
    if (prism > 0.0) {
        body.r = glassSample(displaced + g * prism).r;
        body.b = glassSample(displaced - g * prism).b;
    }

    // Preserve background detail. Tone protection varies continuously with the
    // actual GPU backdrop and the smoothed wallpaper luminance baseline.
    float luma = dot(encodeSrgb(body), LUMA);
    float tone = lerp(lighting.z, luma, 0.75);
    float adapt = lighting.y * smoothstep(0.37, 0.90, tone);
    bool isOpticalGlass = geometry.w > 1.02;
    body = applyLiquidTint(body * (1.0 - 0.12 * adapt), tint.rgb, tint.a, luma, isOpticalGlass);

    float topLight = saturate(dot(g, normalize(float2(1, -1))));
    float bottomLight = saturate(dot(g, normalize(float2(-1, 1))));
    // Single continuous optical edge-to-interior transition: a broad silky specular lip
    // seamlessly diffusing into a gentle internal glow and Fresnel curve (no harsh white
    // razor edge or detached secondary ring).
    float rimLip = exp(-inward / (2.45 * dpi)) * lens * innerMask;
    float rimGlow = exp(-inward / (6.0 * dpi)) * lens * innerMask;
    float fresnel = pow(lens, 2.4) * innerMask;
    float pointer = 0.0;
    if (lighting.w > 0.0) {
        float2 delta = (p - detail.xy) / (22.0 * dpi);
        pointer = lighting.w * exp(-0.5 * dot(delta, delta));
    }
    float specularTop = rimTop.a * (
        0.21 * rimLip * pow(topLight, 2.2)
        + 0.11 * rimGlow * pow(topLight, 1.35)
        + 0.045 * fresnel * topLight
    );
    float specularBottom = rimBottom.a * (
        0.15 * rimLip * pow(bottomLight, 2.2)
        + 0.08 * rimGlow * pow(bottomLight, 1.35)
        + 0.032 * fresnel * bottomLight
    );
    float thickness = 0.035 * exp(-inward / (1.35 * dpi)) * innerMask;
    body *= 1.0 - thickness;
    body = lerp(body, linearize(rimTop.rgb), saturate(specularTop + 0.07 * pointer * rimLip));
    body = lerp(body, linearize(rimBottom.rgb), saturate(specularBottom));

    // Black ambient shadow underneath the glass contributes alpha only.
    // Multiply by glass coverage, then express the resulting color against
    // the combined alpha so the output obeys DirectComposition premultiplication.
    float3 rgb = saturate(encodeSrgb(body)) * (aa / max(alpha, 1e-6));
    return float4(saturate(rgb) * alpha, alpha);
}

// -----------------------------------------------------------------------------
// Engine 1: Glisse (ported from 0kzh/glisse src/internal/lens.ts & refraction.ts)
// Squircle corner SDF (exponent = 4), Snell bend through a 0.3*min(w,h) bezel
// (max 36dp), 0.6 chromatic dispersion (red bends 12% further than blue), and
// measured iOS 26.1 .glassEffect() diagonal rim specular (1.22dp) + 0.5dp edge.
// -----------------------------------------------------------------------------
float squircleCardDistance(float2 p, out float2 outNormal) {
    float2 halfSize = 0.5 * (bounds.zw - bounds.xy);
    float2 rel = p - (bounds.xy + halfSize);
    float radius = min(radii.x, min(halfSize.x, halfSize.y));
    float2 q = abs(rel) - halfSize + radius;
    float2 sgn = float2(rel.x >= 0.0 ? 1.0 : -1.0, rel.y >= 0.0 ? 1.0 : -1.0);
    if (q.x > 0.0 && q.y > 0.0 && radius > 0.5) {
        // Superellipse exponent e = 4 (continuous Apple squircle corner)
        float most = max(q.x, q.y);
        float ax = q.x / most;
        float ay = q.y / most;
        float ax2 = ax * ax;
        float ay2 = ay * ay;
        float levelRatio = pow(ax2 * ax2 + ay2 * ay2, 0.25);
        float level = most * levelRatio;
        float nx = ax2 * ax;
        float ny = ay2 * ay;
        float nlen = max(length(float2(nx, ny)), 1e-6);
        float slope = nlen / max(levelRatio * levelRatio * levelRatio, 1e-5);
        float depth = radius - level;
        float eased = depth > 0.0 ? slope + ((1.0 - slope) * depth) / radius : slope;
        outNormal = sgn * (float2(nx, ny) / nlen);
        return -min(radius, depth / max(eased, 1e-4));
    }
    if (q.x > q.y) {
        outNormal = float2(sgn.x, 0.0);
        return q.x - radius;
    }
    outNormal = float2(0.0, sgn.y);
    return q.y - radius;
}

float glisseBezelBend(float t) {
    float tc = clamp(t, 0.006, 1.0);
    float oneMinus = 1.0 - tc;
    float oneMinus2 = oneMinus * oneMinus;
    float surface = pow(max(1.0 - oneMinus2 * oneMinus2, 1e-5), 0.25);
    float incident = atan((oneMinus2 * oneMinus) / max(surface * surface * surface, 1e-4));
    float refracted = asin(clamp(sin(incident) / 1.5, -0.999, 0.999));
    float raw = tan(max(incident - refracted, 0.0)) * (0.6 + surface);
    return saturate(raw / 0.785);
}

float4 CompositeGlisse(float4 position : SV_Position) : SV_Target {
    float2 p = position.xy;
    float dpi = geometry.x;
    float sd = signedDistance(p);
    float2 g;
    if (geometry.y > 0.5) {
        float2 grad = float2(ddx(sd), ddy(sd));
        g = dot(grad, grad) > 1e-8 ? normalize(grad) : float2(0.0, 0.0);
    } else {
        // Use superellipse squircle normal for smooth continuous corner refraction,
        // while keeping the outer alpha silhouette aligned 1:1 with Direct2D rounded rects.
        squircleCardDistance(p, g);
    }

    float aaWidth = max(fwidth(sd), detail.z);
    float aa = saturate(0.5 - sd / aaWidth);
    float shadow = 0.0;
    if (lighting.x > 0.001 && sd > 0.0 && sd < 24.0 * dpi) {
        float offsetSd = signedDistance(p - float2(0.0, 3.0 * dpi));
        float falloff = max(offsetSd, 0.0) / (5.2 * dpi);
        shadow = lighting.x * exp(-0.5 * falloff * falloff);
    }
    float alpha = saturate(aa + shadow * (1.0 - aa));
    if (aa <= 0.0) return float4(0.0, 0.0, 0.0, alpha);

    float2 size = max(bounds.zw - bounds.xy, float2(1.0, 1.0));
    float bandDepth = min(0.30 * min(size.x, size.y), 36.0 * dpi);
    float inward = max(-sd, 0.0);
    float t = saturate(inward / max(bandDepth, 1.0));
    float bend = glisseBezelBend(t);

    // Pull straight inward from rim along normal (strength scaled for crisp desktop legibility)
    float reach = min(bandDepth * 0.44 * clamp(geometry.w - 1.0, 0.0, 0.85) * 2.0, 22.0 * dpi);
    float dispScale = 0.12 * clamp(filterParams.x * 3.8, 0.0, 0.9);
    float2 baseOffset = -g * (bend * reach);
    float2 posR = p + baseOffset * (1.0 + dispScale);
    float2 posG = p + baseOffset;
    float2 posB = p + baseOffset * (1.0 - dispScale);

    float3 body;
    body.r = glassSample(posR).r;
    body.g = glassSample(posG).g;
    body.b = glassSample(posB).b;

    // Gentle vibrancy + adaptive glass tint preserving background legibility
    float luma = dot(encodeSrgb(body), LUMA);
    float tone = lerp(lighting.z, luma, 0.75);
    float adapt = lighting.y * smoothstep(0.38, 0.92, tone);
    body = applyLiquidTint(body * (1.0 - 0.10 * adapt), tint.rgb, tint.a, luma, true);

    // Measured iOS 26.1 .glassEffect() diagonal rim specular (RIM_WIDTH = 1.22dp, EDGE = 0.5dp)
    float innerMask = smoothstep(-0.25 * aaWidth, 0.75 * aaWidth, -sd);
    float facing = abs(g.x + g.y);
    float rimWidth = 1.22 * dpi * sqrt(max(1.0, facing));
    float along = inward / max(rimWidth, 0.5);
    float shineBase = lerp(0.20, 0.38, saturate(tone));
    float rimShine = along < 1.0
        ? shineBase * pow(min(1.0, facing), 1.5) * (1.0 - pow(along, 1.5)) * innerMask
        : 0.0;
    float edgeLine = (1.0 - smoothstep(0.0, 0.65 * dpi, inward)) * innerMask * 0.16;

    // Bounded secondary diagonal diffusion (strictly 0 in interior for optically pure center)
    float lipDecay = 1.0 - smoothstep(0.0, 3.6 * dpi, inward);
    float softLip = lipDecay * lipDecay * pow(min(1.0, facing), 1.35) * innerMask * 0.10 * rimTop.a;
    // Confine pointer catchlight strictly to the glass bevel edge (zero interior spotlight circle).
    float pointer = 0.0;
    if (lighting.w > 0.0) {
        float2 delta = (p - detail.xy) / (22.0 * dpi);
        pointer = lighting.w * exp(-0.5 * dot(delta, delta)) * lipDecay * innerMask * 0.06;
    }

    float darkRimScale = lerp(0.28, 1.0, smoothstep(0.06, 0.44, tone));
    float rimMix = saturate((rimShine * saturate(max(rimTop.a, 0.16)) + softLip + edgeLine * rimTop.a + pointer) * darkRimScale);
    float3 rimColor = lerp(linearize(rimTop.rgb), body * 1.35 + 0.15, 0.22);
    body = lerp(body, rimColor, rimMix);
    // Backported bright-backdrop hairline definition so glass edges stay legible on pure white.
    float overLight = smoothstep(0.54, 0.90, tone);
    float lightEdge = (1.0 - smoothstep(0.0, 1.1 * dpi, inward)) * innerMask;
    body *= 1.0 - lightEdge * overLight * 0.11;

    float3 rgb = saturate(encodeSrgb(body)) * (aa / max(alpha, 1e-6));
    return float4(saturate(rgb) * alpha, alpha);
}

// -----------------------------------------------------------------------------
// Engine 2: Lens (ported from ruiqichenbiec/design-systems/lens renderer.js)
// Convex optical lens: bevel = min(min(b)*0.48, 19dp), slope = edge^1.65*0.94,
// subtle center dome faceNormal, Snell IOR 1.45, edge^2.8 chromatic split,
// Fresnel environment reflection, inner caustic, and directional specular outline.
// -----------------------------------------------------------------------------
float4 CompositeLens(float4 position : SV_Position) : SV_Target {
    float2 p = position.xy;
    float dpi = geometry.x;
    float sd = signedDistance(p);
    float aaWidth = max(fwidth(sd), detail.z);
    float aa = saturate(0.5 - sd / aaWidth);
    float2 grad = float2(ddx(sd), ddy(sd));

    float shadow = 0.0;
    if (lighting.x > 0.001 && sd > 0.0 && sd < 24.0 * dpi) {
        float offsetSd = signedDistance(p - float2(0.0, 4.0 * dpi));
        float falloff = max(offsetSd, 0.0) / (6.0 * dpi);
        shadow = lighting.x * exp(-0.5 * falloff * falloff);
    }
    float alpha = saturate(aa + shadow * (1.0 - aa));
    if (aa <= 0.0) return float4(0.0, 0.0, 0.0, alpha);

    float2 halfSize = max(0.5 * (bounds.zw - bounds.xy), float2(1.0, 1.0));
    float2 center = bounds.xy + halfSize;
    float2 rel = p - center;
    float2 n2 = dot(grad, grad) > 1e-8 ? normalize(grad) : float2(0.0, 0.0);

    float bevel = min(min(halfSize.x, halfSize.y) * 0.48, 19.0 * dpi);
    float edge = saturate(1.0 + sd / max(bevel, 1.0));
    float slope = pow(edge, 1.65) * 0.94;
    float2 faceNormal = clamp(rel / halfSize, -1.0, 1.0) * 0.045 * (1.0 - edge);
    float2 normalXY = n2 * slope + faceNormal;
    float3 normal = float3(normalXY, sqrt(max(1.0 - dot(normalXY, normalXY), 0.001)));

    float refrStrength = clamp((geometry.w - 1.0) * 1.45, 0.0, 0.95);
    float3 ray = refract(float3(0.0, 0.0, -1.0), normal, 1.0 / 1.45);
    float thickness = (16.0 + refrStrength * 34.0) * dpi;
    float2 offset = (ray.xy / max(-ray.z, 0.12)) * thickness * refrStrength - rel * 0.012 * refrStrength;
    float maxOff = 24.0 * dpi;
    float offLen = length(offset);
    if (offLen > maxOff) offset *= maxOff / offLen;

    float2 at = p + offset;
    float3 body = glassSample(at);
    float2 split = n2 * pow(edge, 2.8) * clamp(filterParams.x * 11.0, 0.0, 2.6) * dpi;
    body.r += (glassSample(at + split).r - body.r) * 0.8;
    body.b += (glassSample(at - split).b - body.b) * 0.8;

    float luma = dot(encodeSrgb(body), LUMA);
    float tone = lerp(lighting.z, luma, 0.72);
    float adapt = lighting.y * smoothstep(0.37, 0.90, tone);
    body = applyLiquidTint(body * (1.0 - 0.10 * adapt), tint.rgb, tint.a, luma, true);

    // Directional light (top-left biased + optional pointer influence)
    float2 lightVec = (lighting.w > 0.0 ? (detail.xy - center) : float2(0.0, 0.0)) + float2(-80.0, -150.0) * dpi;
    float2 lightDir = dot(lightVec, lightVec) > 1e-6 ? normalize(lightVec) : normalize(float2(-80.0, -150.0));
    float innerMask = smoothstep(-0.25 * aaWidth, 0.75 * aaWidth, -sd);
    float directional = pow(max(dot(n2, lightDir), 0.0), 7.0);
    float opposite = pow(max(dot(n2, -lightDir), 0.0), 7.0) * 0.52;
    float fresnel = 0.04 + 0.96 * pow(saturate(1.0 - normal.z), 5.0);
    float outline = (1.0 - smoothstep(0.12 * dpi, 1.15 * dpi, abs(sd + 0.65 * dpi))) * innerMask;
    float edgeLight = (directional + opposite) * pow(edge, 4.0) * innerMask;
    float spec = edgeLight * 0.075 + outline * (0.022 + directional * 0.34 + opposite * 0.16) + fresnel * 0.045 * innerMask;

    float darkRimScale = lerp(0.28, 1.0, smoothstep(0.06, 0.44, tone));
    float3 envSample = glassSample(p + n2 * 22.0 * dpi);
    body = lerp(body, envSample, fresnel * 0.12 * innerMask);
    body += lerp(linearize(rimTop.rgb), envSample, 0.18) * spec * saturate(max(rimTop.a, 0.18)) * darkRimScale;

    // Inner caustic + bottom edge thickness occlusion (pointer already steers directional rim light above;
    // avoid giant interior circular spotlight halo).
    float caustic = exp(-pow((sd + 3.0 * dpi) / (1.65 * dpi), 2.0)) * innerMask;
    body += caustic * opposite * 0.042;
    body *= 1.0 - pow(edge, 8.0) * max(dot(n2, float2(0.45, 0.89)), 0.0) * 0.08 * innerMask;
    float lensOverLight = smoothstep(0.54, 0.90, tone);
    float lensLightEdge = (1.0 - smoothstep(0.0, 1.1 * dpi, max(-sd, 0.0))) * innerMask;
    body *= 1.0 - lensLightEdge * lensOverLight * 0.11;

    float3 rgb = saturate(encodeSrgb(body)) * (aa / max(alpha, 1e-6));
    return float4(saturate(rgb) * alpha, alpha);
}

// -----------------------------------------------------------------------------
// Engine 3: Liquid (ported from shuding/liquid-glass + rdev/liquid-glass-react)
// Double-smoothstep edge-only liquid swell refraction with 100% distortion-free
// optical center, strict edge-masked RGB chromatic dispersion, dual Screen +
// Overlay dynamic-angle specular rim, inner depth shadow, and overLight contrast.
// -----------------------------------------------------------------------------
float4 CompositeLiquid(float4 position : SV_Position) : SV_Target {
    float2 p = position.xy;
    float dpi = geometry.x;
    float sd = signedDistance(p);
    float2 g;
    if (geometry.y > 0.5) {
        float2 grad = float2(ddx(sd), ddy(sd));
        g = dot(grad, grad) > 1e-8 ? normalize(grad) : float2(0.0, 0.0);
    } else {
        squircleCardDistance(p, g);
    }

    float aaWidth = max(fwidth(sd), detail.z);
    float aa = saturate(0.5 - sd / aaWidth);
    float shadowBoost = lerp(1.0, 1.28, smoothstep(0.50, 0.88, lighting.z));
    float shadow = 0.0;
    if (lighting.x > 0.001 && sd > 0.0 && sd < 24.0 * dpi) {
        float offsetSd = signedDistance(p - float2(0.0, 3.5 * dpi));
        float falloff = max(offsetSd, 0.0) / (5.4 * dpi);
        shadow = saturate(lighting.x * shadowBoost) * exp(-0.5 * falloff * falloff);
    }
    float alpha = saturate(aa + shadow * (1.0 - aa));
    if (aa <= 0.0) return float4(0.0, 0.0, 0.0, alpha);

    float2 size = max(bounds.zw - bounds.xy, float2(1.0, 1.0));
    float2 centerPos = bounds.xy + 0.5 * size;
    float2 rel = p - centerPos;
    float inward = max(-sd, 0.0);
    float innerMask = smoothstep(-0.25 * aaWidth, 0.75 * aaWidth, -sd);

    // shuding/liquid-glass: edge-only liquid swelling refraction band (strictly 0 in center).
    float band = min(min(size.x, size.y) * 0.26, max(geometry.z * 2.5, 22.0 * dpi));
    float u = saturate(inward / max(band, 1.0));
    float dEdge = 1.0 - u;
    float s1 = smoothstep(0.0, 0.92, dEdge);
    float s2 = smoothstep(0.0, 1.0, s1);
    float liquidPull = lerp(s2, pow(dEdge, 2.2), 0.35);

    float relLen = length(rel);
    float2 radialOut = relLen > 1e-4 ? (rel / relLen) : float2(0.0, 0.0);
    float2 pullDir = -normalize(lerp(g, radialOut, 0.16) + float2(1e-6, 0.0));
    float refrGain = clamp((geometry.w - 1.0) * 1.65, 0.0, 1.15);
    float reach = min(band * 0.58 * refrGain, 24.0 * dpi);
    float2 baseOffset = pullDir * (liquidPull * reach);

    // rdev/liquid-glass-react: edge-masked RGB chromatic dispersion with pure undistorted center.
    float edgeAberr = pow(dEdge, 1.85) * innerMask;
    float dispScale = clamp(filterParams.x * 1.85, 0.0, 0.38) * edgeAberr;
    float3 body;
    if (dEdge <= 1e-4) {
        body = glassSample(p);
    } else if (dispScale > 0.001) {
        body.r = glassSample(p + baseOffset * (1.0 + dispScale)).r;
        body.g = glassSample(p + baseOffset).g;
        body.b = glassSample(p + baseOffset * (1.0 - dispScale * 1.12)).b;
    } else {
        body = glassSample(p + baseOffset);
    }

    // shuding optical clarity boost (contrast + mild luminance lift) scaled by adaptive_light
    // so PureBlackGlass stays clean and adaptive_light=0 preserves neutral linear crossfades.
    float luma = dot(encodeSrgb(body), LUMA);
    float tone = lerp(lighting.z, luma, 0.72);
    float overLight = smoothstep(0.46, 0.88, tone);
    float opticalScale = saturate(lighting.y * 1.85);
    float clarityLift = lerp(0.11, 0.025, overLight) * opticalScale;
    body = saturate((body - 0.5) * (1.0 + clarityLift) + 0.5);
    body *= 1.0 + lerp(0.035, 0.0, overLight) * opticalScale;

    float adapt = lighting.y * smoothstep(0.38, 0.90, tone);
    body = applyLiquidTint(body * (1.0 - 0.09 * adapt), tint.rgb, tint.a, luma, true);

    // rdev dual-layer Screen + Overlay directional specular rim with subtle pointer-reactive angle.
    float ptrNormX = lighting.w > 0.0
        ? clamp((detail.x - centerPos.x) / max(size.x * 0.5, 1.0), -1.0, 1.0)
        : 0.0;
    float rimAngle = 2.3561945 + ptrNormX * 0.42;
    float2 lightDir = float2(cos(rimAngle), -sin(rimAngle));
    float primaryArc = pow(saturate(dot(g, lightDir)), 1.65);
    float secondaryArc = pow(saturate(dot(g, -lightDir)), 1.85) * 0.65;
    float arc = primaryArc + secondaryArc;
    float3 specColor = linearize(rimTop.rgb);

    float darkRimScale = lerp(0.28, 1.0, smoothstep(0.06, 0.44, tone));
    float rimAlpha = saturate(max(rimTop.a, 0.18));

    // Rim Layer 1: Screen-blended outer 1.55dp crisp specular lip (softened on dark backdrops).
    float lip1 = (1.0 - smoothstep(0.0, 1.55 * dpi, inward)) * innerMask;
    float rimScreenAmt = saturate(
        lip1 * (0.14 + 0.42 * arc) * rimAlpha * darkRimScale * lerp(1.0, 0.65, overLight)
    );
    float3 screened = 1.0 - (1.0 - body) * (1.0 - specColor);
    body = lerp(body, screened, rimScreenAmt);

    // Rim Layer 2: Overlay-blended 3.2dp luminous thickness sheen.
    float lip2 = (1.0 - smoothstep(0.0, 3.2 * dpi, inward)) * innerMask;
    float rimOverlayAmt = saturate(lip2 * (0.08 + 0.34 * arc) * rimAlpha * darkRimScale);
    float3 overlayBase = lerp(
        2.0 * body * specColor,
        1.0 - 2.0 * (1.0 - body) * (1.0 - specColor),
        step(0.5, body)
    );
    body = lerp(body, overlayBase, rimOverlayAmt);

    // Crisp refractive dark hairline on bright/white backdrops so silhouette never dissolves.
    float hairline = (1.0 - smoothstep(0.0, 1.15 * dpi, inward)) * innerMask;
    body *= 1.0 - hairline * overLight * 0.14;

    // shuding soft inset bottom depth shadow for floating 3D lens volume.
    float insetBottom = exp(-inward / (8.5 * dpi)) * saturate(g.y) * innerMask;
    body *= 1.0 - insetBottom * lerp(0.06, 0.11, overLight);

    // Strictly rim-confined pointer catchlight (0.000 across the glass interior — eliminates the
    // oversized circular white spotlight halo while keeping authentic bevel refraction sheen).
    if (lighting.w > 0.0 && lip1 > 0.001) {
        float2 delta = (p - detail.xy) / (24.0 * dpi);
        float rimCatchlight = lighting.w * exp(-0.5 * dot(delta, delta)) * lip1 * 0.06;
        float3 hoverScreen = 1.0 - (1.0 - body) * (1.0 - specColor);
        body = lerp(body, hoverScreen, rimCatchlight * lerp(1.0, 0.55, overLight));
    }

    float3 rgb = saturate(encodeSrgb(body)) * (aa / max(alpha, 1e-6));
    return float4(saturate(rgb) * alpha, alpha);
}

// -----------------------------------------------------------------------------
// Engine 4: Crystal (full-resolution ultra-clear water-drop crystal lens)
// Models the reference capsule aesthetic: razor-clear full-res optical core,
// steep spherical-cap convex rim curvature that dramatically wraps background
// lines/text around rounded edges, crisp prismatic RGB dispersion at the bezel,
// dark-adaptive translucent silver-crystal veil, and polished bright white rim.
// -----------------------------------------------------------------------------
float3 rawBackdropComposite(float2 localPx) {
    float2 uv = saturate((region.zw + localPx) / monitor.xy);
    float blend = (sources.y > 0.5 && sources.x < 0.5) ? 1.0 : (monitor.z * sources.y);
    float3 wallpaper = lighting.z.xxx;
    if (sources.x > 0.5 && blend < 1.0) {
        wallpaper = source1.SampleLevel(linearClamp, uv, 0).rgb;
    }
    float3 col = linearize(wallpaper);
    if (blend > 0.0) {
        float3 live = linearize(source2.SampleLevel(linearClamp, liveUv(uv), 0).rgb);
        col = lerp(col, live, blend);
    }
    float gray = dot(col, LUMA);
    return saturate(lerp(gray.xxx, col, clamp(filterParams.w, 1.0, 2.2)));
}

float3 crystalSample(float2 localPx, float soften) {
    float3 res = glassSample(localPx);
    if (sources.z > 0.5 && (sources.x > 0.5 || sources.y > 0.5)) {
        float3 sharp = rawBackdropComposite(localPx);
        res = lerp(sharp, res, saturate(soften));
    }
    return res;
}

float4 CompositeCrystal(float4 position : SV_Position) : SV_Target {
    float2 p = position.xy;
    float dpi = geometry.x;
    float sd = signedDistance(p);
    float2 g;
    if (geometry.y > 0.5) {
        float2 grad = float2(ddx(sd), ddy(sd));
        g = dot(grad, grad) > 1e-8 ? normalize(grad) : float2(0.0, 0.0);
    } else {
        squircleCardDistance(p, g);
    }

    float aaWidth = max(fwidth(sd), detail.z);
    float aa = saturate(0.5 - sd / aaWidth);
    float shadowBoost = lerp(1.0, 1.24, smoothstep(0.50, 0.88, lighting.z));
    float shadow = 0.0;
    if (lighting.x > 0.001 && sd > 0.0 && sd < 24.0 * dpi) {
        float offsetSd = signedDistance(p - float2(0.0, 3.2 * dpi));
        float falloff = max(offsetSd, 0.0) / (5.2 * dpi);
        shadow = saturate(lighting.x * shadowBoost) * exp(-0.5 * falloff * falloff);
    }
    float alpha = saturate(aa + shadow * (1.0 - aa));
    if (aa <= 0.0) return float4(0.0, 0.0, 0.0, alpha);

    float2 size = max(bounds.zw - bounds.xy, float2(1.0, 1.0));
    float2 centerPos = bounds.xy + 0.5 * size;
    float2 rel = p - centerPos;
    float inward = max(-sd, 0.0);
    float innerMask = smoothstep(-0.25 * aaWidth, 0.75 * aaWidth, -sd);

    // Thick convex water-drop bezel: spherical-cap dome profile that stays completely flat
    // across the crystal core (dEdge == 0) and bends steeply along the rounded capsule rim.
    float band = min(min(size.x, size.y) * 0.36, max(geometry.z * 2.15, 22.0 * dpi));
    float u = saturate(inward / max(band, 1.0));
    float dEdge = 1.0 - u;
    float sphZ = sqrt(max(1.0 - dEdge * dEdge * 0.94, 0.06));
    float domeSlope = saturate((dEdge / sphZ) / 3.35);
    float curvePull = lerp(domeSlope, smoothstep(0.0, 1.0, dEdge * dEdge), 0.22);

    float relLen = length(rel);
    float2 radialOut = relLen > 1e-4 ? (rel / relLen) : float2(0.0, 0.0);
    float2 pullDir = -normalize(lerp(g, radialOut, 0.14) + float2(1e-6, 0.0));
    float refrGain = clamp((geometry.w - 1.0) * 1.45, 0.0, 1.35);
    float reach = min(band * 0.88 * refrGain, 32.0 * dpi);
    float2 baseOffset = pullDir * (curvePull * reach);

    // Subtle softness derived from user blur slider (near-zero in center for crisp typography).
    float baseSoften = clamp((filterParams.y - 0.25) / 3.0, 0.0, 0.42);
    float soften = saturate(baseSoften * 0.45 + 0.06 + dEdge * 0.08);

    // Subtle optical chromatic micro-dispersion strictly on the outermost steep bezel
    // (capped at <= 2.0dp so clean crystal edges never smear into rainbow fringes).
    float edgeAberr = pow(dEdge, 2.8) * innerMask;
    float dispPx = min(length(baseOffset) * clamp(filterParams.x * 0.85, 0.0, 0.085) * edgeAberr, 2.0 * dpi);
    float3 body;
    if (dEdge <= 1e-4) {
        body = crystalSample(p, soften);
    } else if (dispPx > 0.08 * dpi) {
        float2 dispVec = pullDir * dispPx;
        body.r = crystalSample(p + baseOffset + dispVec, soften).r;
        body.g = crystalSample(p + baseOffset, soften).g;
        body.b = crystalSample(p + baseOffset - dispVec * 1.08, soften).b;
    } else {
        body = crystalSample(p + baseOffset, soften);
    }

    // Ultra-clear optical crystal body: stay optically transparent over pitch-black and dark
    // backdrops with ZERO milky white washout; crystal volume is defined cleanly by curved
    // bezel refraction and crisp hairline specular edges.
    float luma = dot(encodeSrgb(body), LUMA);
    float tone = lerp(lighting.z, luma, 0.78);
    float overLight = smoothstep(0.56, 0.92, tone);
    float opticalScale = saturate((lighting.y - 0.18) * 2.6);
    float clarityBoost = lerp(0.05, 0.015, overLight) * opticalScale;
    body = saturate((body - 0.5) * (1.0 + clarityBoost) + 0.5);

    // Respect user-configured liquid glass opacity directly, while still protecting pitch-black
    // and dark backdrops against light-colored white washout inside `applyLiquidTint`.
    body = applyLiquidTint(body, tint.rgb, tint.a, luma, lighting.y >= 0.25);

    // Polished dual-layer bright white crystal rim (clean, luminous contour even over pure black).
    float ptrNormX = lighting.w > 0.0
        ? clamp((detail.x - centerPos.x) / max(size.x * 0.5, 1.0), -1.0, 1.0)
        : 0.0;
    float rimAngle = 2.3561945 + ptrNormX * 0.38;
    float2 lightDir = float2(cos(rimAngle), -sin(rimAngle));
    float primaryArc = pow(saturate(dot(g, lightDir)), 1.45);
    float secondaryArc = pow(saturate(dot(g, -lightDir)), 1.65) * 0.72;
    float verticalShelf = pow(abs(g.y), 2.0) * 0.34;
    float arc = saturate(primaryArc + secondaryArc + verticalShelf);
    float3 whiteSpec = linearize(float3(0.99, 0.995, 1.0));

    float darkRimScale = lerp(0.28, 1.0, smoothstep(0.06, 0.44, tone));
    float rimAlpha = saturate(max(rimTop.a, 0.22));

    // Rim Layer 1: Razor-thin 0.95dp polished crystal hairline specular — automatically softened
    // into a subtle dark-glass contour over dark/black backdrops instead of a harsh bright ring.
    float lip1 = (1.0 - smoothstep(0.0, 0.95 * dpi, inward)) * innerMask;
    float rimIntensity = saturate(
        lip1 * (0.18 + 0.32 * arc) * rimAlpha * darkRimScale * lerp(0.65, 1.0, opticalScale) * lerp(1.0, 0.55, overLight)
    );
    float3 screenedRim = 1.0 - (1.0 - body) * (1.0 - whiteSpec);
    body = lerp(body, lerp(screenedRim, whiteSpec, 0.04 * darkRimScale), rimIntensity);

    // Rim Layer 2: Whisper-thin 0.8..2.6dp inner refractive bevel sheen (no thick white fog band).
    float lip2 = smoothstep(0.5 * dpi, 1.0 * dpi, inward) * (1.0 - smoothstep(1.0 * dpi, 2.6 * dpi, inward)) * innerMask;
    float innerGlow = saturate(lip2 * (0.025 + 0.075 * arc) * rimAlpha * darkRimScale * lerp(0.40, 1.0, opticalScale));
    body = lerp(body, 1.0 - (1.0 - body) * (1.0 - whiteSpec), innerGlow);

    // Subtle dark refractive hairline on pure-white surfaces so silhouette stays crisp.
    float hairline = (1.0 - smoothstep(0.0, 1.1 * dpi, inward)) * innerMask;
    body *= 1.0 - hairline * overLight * 0.14;

    // Gentle bottom inner depth shadow for floating 3D lens volume.
    float insetBottom = exp(-inward / (7.5 * dpi)) * saturate(g.y) * innerMask;
    body *= 1.0 - insetBottom * lerp(0.04, 0.09, overLight);

    // Strictly rim-confined pointer catchlight (0.000 across the interior).
    if (lighting.w > 0.0 && lip1 > 0.001) {
        float2 delta = (p - detail.xy) / (24.0 * dpi);
        float rimCatch = lighting.w * exp(-0.5 * dot(delta, delta)) * lip1 * 0.08;
        body = lerp(body, 1.0 - (1.0 - body) * (1.0 - whiteSpec), rimCatch * lerp(1.0, 0.50, overLight));
    }

    float3 rgb = saturate(encodeSrgb(body)) * (aa / max(alpha, 1e-6));
    return float4(saturate(rgb) * alpha, alpha);
}

// -----------------------------------------------------------------------------
// Engine 5: AquaCapsule (zero-haze ultra-clear capsule with strong convex edge wrap)
// Directly models the clear floating media-pill aesthetic:
// - Razor-sharp full-resolution center with essentially zero milky haze;
// - Wide spherical-cylinder convex edge bezel that visibly wraps & bends background
//   text/graphics around top/bottom edges and semi-circular capsule ends;
// - Essentially zero rainbow dispersion (pure colorless optical quartz glass);
// - Subtle neutral cool-silver translucent body lift ONLY over deep black backdrops
//   while remaining completely crystal-clear over bright/colorful surfaces;
// - Crisp ~1.0dp specular silver-white hairline rim with gentle top/bottom sheen.
// -----------------------------------------------------------------------------
float4 CompositeAquaCapsule(float4 position : SV_Position) : SV_Target {
    float2 p = position.xy;
    float dpi = geometry.x;
    float sd = signedDistance(p);
    float2 g;
    if (geometry.y > 0.5) {
        float2 grad = float2(ddx(sd), ddy(sd));
        g = dot(grad, grad) > 1e-8 ? normalize(grad) : float2(0.0, 0.0);
    } else {
        squircleCardDistance(p, g);
    }

    float aaWidth = max(fwidth(sd), detail.z);
    float aa = saturate(0.5 - sd / aaWidth);
    float shadowBoost = lerp(1.0, 1.20, smoothstep(0.50, 0.88, lighting.z));
    float shadow = 0.0;
    if (lighting.x > 0.001 && sd > 0.0 && sd < 24.0 * dpi) {
        float offsetSd = signedDistance(p - float2(0.0, 3.0 * dpi));
        float falloff = max(offsetSd, 0.0) / (5.0 * dpi);
        shadow = saturate(lighting.x * shadowBoost) * exp(-0.5 * falloff * falloff);
    }
    float alpha = saturate(aa + shadow * (1.0 - aa));
    if (aa <= 0.0) return float4(0.0, 0.0, 0.0, alpha);

    float2 size = max(bounds.zw - bounds.xy, float2(1.0, 1.0));
    float2 centerPos = bounds.xy + 0.5 * size;
    float2 rel = p - centerPos;
    float inward = max(-sd, 0.0);
    float innerMask = smoothstep(-0.25 * aaWidth, 0.75 * aaWidth, -sd);

    // Wide convex capsule-wall refraction profile: dead-flat optical core (dEdge == 0),
    // accelerating steeply toward the outer rounded rim to create physical lens wrapping.
    float minDim = min(size.x, size.y);
    float band = min(minDim * 0.46, max(geometry.z * 2.65, 26.0 * dpi));
    float u = saturate(inward / max(band, 1.0));
    float dEdge = 1.0 - u;

    // Emphasize curvature on semi-circular horizontal end-caps as well as top/bottom bevels.
    float endCapBoost = 1.0 + 0.36 * pow(abs(g.x), 2.0);
    float sphZ = sqrt(max(1.0 - dEdge * dEdge * 0.972, 0.028));
    float snellCurve = saturate((dEdge / sphZ) / 2.55);
    float lensProfile = lerp(snellCurve, pow(dEdge, 1.65), 0.26);

    float relLen = length(rel);
    float2 radialOut = relLen > 1e-4 ? (rel / relLen) : float2(0.0, 0.0);
    float2 pullDir = -normalize(lerp(g, radialOut, 0.20) + float2(1e-6, 0.0));
    float refrGain = clamp((geometry.w - 1.0) * 1.55, 0.0, 1.65);
    float reach = min(band * 1.15 * refrGain * endCapBoost, 44.0 * dpi);
    float2 baseOffset = pullDir * (lensProfile * reach);

    // Near-zero haze in the center (crystal sharp), whisper-soft refraction smoothing only at extreme rim.
    float userSoft = clamp((filterParams.y - 0.25) / 2.8, 0.0, 0.14);
    float soften = saturate(userSoft * 0.35 + pow(dEdge, 3.6) * 0.08);

    // Pure colorless quartz glass: micro-dispersion capped to <= 0.65dp so zero rainbow fringes appear.
    float dispPx = min(length(baseOffset) * clamp(filterParams.x * 0.30, 0.0, 0.018) * pow(dEdge, 3.2), 0.65 * dpi);
    float3 body;
    if (dEdge <= 1e-4) {
        body = crystalSample(p, userSoft * 0.20);
    } else if (dispPx > 0.14 * dpi) {
        float2 dispVec = pullDir * dispPx;
        body.r = crystalSample(p + baseOffset + dispVec, soften).r;
        body.g = crystalSample(p + baseOffset, soften).g;
        body.b = crystalSample(p + baseOffset - dispVec, soften).b;
    } else {
        body = crystalSample(p + baseOffset, soften);
    }

    float luma = dot(encodeSrgb(body), LUMA);
    float tone = lerp(lighting.z, luma, 0.80);
    float overLight = smoothstep(0.56, 0.92, tone);
    float opticalScale = saturate((lighting.y - 0.18) * 2.6);

    // Zero milky white washout over pitch-black/dark backdrops: preserve full optical clarity
    // and deep contrast, applying only gentle user-configured glass tint protected on dark tones.
    float clarityBoost = lerp(0.045, 0.012, overLight) * opticalScale;
    body = saturate((body - 0.5) * (1.0 + clarityBoost) + 0.5);
    body = applyLiquidTint(body, tint.rgb, tint.a * 0.42, luma, true);

    // Razor-crisp ~0.9dp specular silver-white hairline rim, automatically softened over dark backdrops.
    float ptrNormX = lighting.w > 0.0
        ? clamp((detail.x - centerPos.x) / max(size.x * 0.5, 1.0), -1.0, 1.0)
        : 0.0;
    float rimAngle = 2.3561945 + ptrNormX * 0.36;
    float2 lightDir = float2(cos(rimAngle), -sin(rimAngle));
    float primaryArc = pow(saturate(dot(g, lightDir)), 1.55);
    float secondaryArc = pow(saturate(dot(g, -lightDir)), 1.75) * 0.72;
    float shelfArc = pow(abs(g.y), 2.2) * 0.32;
    float arc = saturate(primaryArc + secondaryArc + shelfArc);
    float3 whiteSpec = linearize(float3(0.99, 0.995, 1.0));

    float darkRimScale = lerp(0.30, 1.0, smoothstep(0.06, 0.44, tone));
    float rimAlpha = saturate(max(rimTop.a, 0.22));
    float lipOuter = (1.0 - smoothstep(0.0, 0.92 * dpi, inward)) * innerMask;
    float rimIntensity = saturate(
        lipOuter * (0.18 + 0.34 * arc) * rimAlpha * darkRimScale * lerp(0.65, 1.0, opticalScale) * lerp(1.0, 0.56, overLight)
    );
    float3 screenedRim = 1.0 - (1.0 - body) * (1.0 - whiteSpec);
    body = lerp(body, lerp(screenedRim, whiteSpec, 0.05 * darkRimScale), rimIntensity);

    // Whisper-thin inner refractive bevel sheen (0.7..2.4dp) without wide white haze.
    float lipInner = smoothstep(0.6 * dpi, 1.1 * dpi, inward) * (1.0 - smoothstep(1.1 * dpi, 2.5 * dpi, inward)) * innerMask;
    float innerSheen = saturate(lipInner * (0.02 + 0.065 * arc) * rimAlpha * darkRimScale * lerp(0.45, 1.0, opticalScale));
    body = lerp(body, 1.0 - (1.0 - body) * (1.0 - whiteSpec), innerSheen);

    // Micro dark contour over pure-white regions so the crisp glass edge never vanishes.
    float whiteEdge = (1.0 - smoothstep(0.0, 1.0 * dpi, inward)) * innerMask;
    body *= 1.0 - whiteEdge * overLight * 0.15;

    // Gentle bottom thickness shadow.
    float bottomShade = exp(-inward / (6.8 * dpi)) * saturate(g.y) * innerMask;
    body *= 1.0 - bottomShade * lerp(0.04, 0.09, overLight);

    if (lighting.w > 0.0 && lipOuter > 0.001) {
        float2 delta = (p - detail.xy) / (22.0 * dpi);
        float catchlight = lighting.w * exp(-0.5 * dot(delta, delta)) * lipOuter * 0.07 * darkRimScale;
        body = lerp(body, 1.0 - (1.0 - body) * (1.0 - whiteSpec), catchlight);
    }

    float3 rgb = saturate(encodeSrgb(body)) * (aa / max(alpha, 1e-6));
    return float4(saturate(rgb) * alpha, alpha);
}
";

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::{
        Direct3D::D3D_DRIVER_TYPE_WARP,
        Direct3D11::{
            D3D11CreateDevice, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_SDK_VERSION, D3D11_SUBRESOURCE_DATA,
            D3D11_USAGE_IMMUTABLE, D3D11_USAGE_STAGING,
        },
        Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_ROTATION_IDENTITY},
    };

    #[test]
    fn hlsl_shaders_compile_cleanly_on_d3dcompiler_47() {
        let shaders = shaders().expect("compile original HLSL with d3dcompiler_47");
        for blob in [
            &shaders.vertex,
            &shaders.horizontal,
            &shaders.vertical,
            &shaders.composite_classic,
            &shaders.composite_glisse,
            &shaders.composite_lens,
            &shaders.composite_liquid,
            &shaders.composite_crystal,
            &shaders.composite_aqua_capsule,
        ] {
            assert!(blob.starts_with(b"DXBC"));
        }
    }

    #[test]
    fn warp_draws_both_shapes_with_premultiplied_edges_and_linear_crossfade() -> Result<()> {
        const SIDE: u32 = 64;
        let mut device = None;
        let mut ctx = None;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut ctx),
            )?;
        }
        let device = device.ok_or(E_FAIL)?;
        let ctx = ctx.ok_or(E_FAIL)?;
        let mut pipeline = LiquidGlassPipeline::new(&device)?;
        let target_desc = D3D11_TEXTURE2D_DESC {
            Width: SIDE,
            Height: SIDE,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        let texture = |desc: &D3D11_TEXTURE2D_DESC, data: Option<&D3D11_SUBRESOURCE_DATA>| {
            let mut texture = None;
            unsafe { device.CreateTexture2D(desc, data.map(ptr::from_ref), Some(&mut texture))? };
            texture.ok_or(Error::from_hresult(E_FAIL))
        };
        let solid = |bgra: [u8; 4]| {
            let texture = texture(
                &D3D11_TEXTURE2D_DESC {
                    Width: 1,
                    Height: 1,
                    Usage: D3D11_USAGE_IMMUTABLE,
                    BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                    ..target_desc
                },
                Some(&D3D11_SUBRESOURCE_DATA {
                    pSysMem: bgra.as_ptr().cast(),
                    SysMemPitch: 4,
                    SysMemSlicePitch: 0,
                }),
            )?;
            let mut srv = None;
            unsafe { device.CreateShaderResourceView(&texture, None, Some(&mut srv))? };
            Ok::<_, Error>(srv)
        };
        let target = texture(&target_desc, None)?;
        let mut rtv = None;
        unsafe { device.CreateRenderTargetView(&target, None, Some(&mut rtv))? };
        let rtv = rtv.ok_or(E_FAIL)?;
        let staging = texture(
            &D3D11_TEXTURE2D_DESC {
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                ..target_desc
            },
            None,
        )?;
        let sample = BackdropSample {
            live_srv: solid([0, 0, 255, 255])?,
            wallpaper_srv: solid([255, 0, 0, 255])?,
            live_blend: 0.5,
            monitor_rect: [-100, -100, 0, 0],
            has_new_frame: true,
            live_generation: 1,
            luminance: 0.5,
            luma_grid: [0.5; 16],
            rgb_grid: [[0.5; 3]; 16],
            live_rotation: DXGI_MODE_ROTATION_IDENTITY,
        };
        let mut capacity = None;
        for shape_mode in [1, 0] {
            let params = LiquidGlassParams {
                surface_size_px: [SIDE; 2],
                bounds_px: [16.0, 8.0, 48.0, 44.0],
                widget_screen_pos_px: [-85, -85],
                shape_mode,
                ear_radius_px: 10.0,
                corner_radius_px: 8.0,
                saturation: 1.0,
                tint_rgba: [0.0; 4],
                adaptive_light: 0.0,
                ..Default::default()
            };
            pipeline.render(&device, &ctx, &rtv, &sample, &params)?;
            let blur = pipeline.blur.as_ref().unwrap();
            assert_eq!(
                *capacity.get_or_insert_with(|| blur.horizontal.srv.clone()),
                blur.horizontal.srv
            );
            let mut bytes = Vec::new();
            unsafe {
                ctx.CopyResource(&staging, &target);
                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
                for y in 0..SIDE as usize {
                    let start = mapped.pData.cast::<u8>().add(y * mapped.RowPitch as usize);
                    bytes.extend_from_slice(slice::from_raw_parts(start, SIDE as usize * 4));
                }
                ctx.Unmap(&staging, 0);
            }
            assert!(bytes
                .as_chunks::<4>()
                .0
                .iter()
                .all(|bgra| bgra[..3].iter().all(|channel| *channel <= bgra[3])));
            let pixel = |x, y| -> [u8; 4] {
                let index = (y * SIDE as usize + x) * 4;
                bytes[index..index + 4].try_into().unwrap()
            };
            let [b, g, r, a] = pixel(32, 24);
            assert!((186..=189).contains(&b) && (186..=189).contains(&r));
            assert!(g <= 4);
            assert_eq!(a, 255);
            assert_eq!(pixel(0, 63), [0; 4]);
            let [b, g, r, a] = pixel(32, 47);
            assert_eq!((b, g, r), (0, 0, 0));
            assert!((1..=60).contains(&a));
            assert_eq!(pixel(12, 8)[3] > 180, shape_mode == 1);
        }
        Ok(())
    }

    #[test]
    fn premultiplied_alpha_clamps_input_channels_and_coverage() {
        let premultiply = |rgba: [f32; 4]| {
            let [r, g, b, a] = rgba.map(|v| v.clamp(0.0, 1.0));
            [r * a, g * a, b * a, a]
        };
        assert_eq!(premultiply([1.2, -0.1, 0.8, 0.25]), [0.25, 0.0, 0.2, 0.25]);
        assert_eq!(premultiply([1.0, 0.8, 0.2, -0.2]), [0.0; 4]);
    }

    #[test]
    fn sdf_edge_and_snell_parameters_scale_with_dpi() {
        let params = LiquidGlassParams {
            bounds_px: [0.0, 0.0, 100.0, 30.0],
            shape_mode: 1,
            ear_radius_px: 12.0,
            corner_radius_px: 24.0,
            top_offset_px: 3.0,
            dpi_scale: 1.5,
            bezel_width_dp: 8.0,
            ior: 1.5,
            ..Default::default()
        };
        let optics = Optics::new(&params);
        assert_eq!(optics.bounds, [0.0, 3.0, 100.0, 30.0]);
        assert_eq!(optics.radii, [24.0, 12.0, 18.0, 9.0]);
        assert_eq!(optics.bezel, 12.0);
        assert_eq!(optics.ior.recip(), 2.0 / 3.0);
        assert_eq!(MIN_AA_WIDTH_PX, 0.75);
    }

    #[test]
    fn zero_margin_card_corners_are_strictly_transparent() -> Result<()> {
        const SIDE: u32 = 64;
        let mut device = None;
        let mut ctx = None;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut ctx),
            )?;
        }
        let device = device.ok_or(E_FAIL)?;
        let ctx = ctx.ok_or(E_FAIL)?;
        let mut pipeline = LiquidGlassPipeline::new(&device)?;
        let target_desc = D3D11_TEXTURE2D_DESC {
            Width: SIDE,
            Height: SIDE,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        let mut target = None;
        let mut staging = None;
        let mut rtv = None;
        unsafe {
            device.CreateTexture2D(&target_desc, None, Some(&mut target))?;
            let target = target.ok_or(E_FAIL)?;
            device.CreateRenderTargetView(&target, None, Some(&mut rtv))?;
            device.CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    Usage: D3D11_USAGE_STAGING,
                    BindFlags: 0,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    ..target_desc
                },
                None,
                Some(&mut staging),
            )?;
            let staging = staging.ok_or(E_FAIL)?;
            let rtv = rtv.ok_or(E_FAIL)?;
            let sample = BackdropSample {
                live_srv: None,
                wallpaper_srv: None,
                live_blend: 0.0,
                monitor_rect: [0, 0, 1920, 1080],
                has_new_frame: false,
                live_generation: 0,
                luminance: 0.25,
                luma_grid: [0.24; 16],
                rgb_grid: [[0.24; 3]; 16],
                live_rotation: DXGI_MODE_ROTATION_IDENTITY,
            };
            let params = LiquidGlassParams {
                surface_size_px: [SIDE, SIDE],
                bounds_px: [0.0, 0.0, SIDE as f32, SIDE as f32],
                corner_radius_px: 18.0,
                shape_mode: 0,
                shadow_alpha: 0.0,
                ..Default::default()
            };
            pipeline.render(&device, &ctx, &rtv, &sample, &params)?;
            ctx.CopyResource(&staging, &target);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let mut bytes = Vec::new();
            for y in 0..SIDE as usize {
                let start = mapped.pData.cast::<u8>().add(y * mapped.RowPitch as usize);
                bytes.extend_from_slice(slice::from_raw_parts(start, SIDE as usize * 4));
            }
            ctx.Unmap(&staging, 0);
            let pixel = |x, y| -> [u8; 4] {
                let idx = (y * SIDE as usize + x) * 4;
                bytes[idx..idx + 4].try_into().unwrap()
            };
            for (x, y) in [(0, 0), (63, 0), (0, 63), (63, 63), (2, 2), (61, 61)] {
                assert_eq!(
                    pixel(x, y),
                    [0, 0, 0, 0],
                    "zero-margin widget corner ({x},{y}) must stay strictly transparent"
                );
            }
            assert_eq!(pixel(32, 32)[3], 255);
        }
        Ok(())
    }

    #[test]
    fn glass_edge_highlight_is_smooth_without_double_white_ring() -> Result<()> {
        const SIDE: u32 = 80;
        let mut device = None;
        let mut ctx = None;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut ctx),
            )?;
        }
        let device = device.ok_or(E_FAIL)?;
        let ctx = ctx.ok_or(E_FAIL)?;
        let mut pipeline = LiquidGlassPipeline::new(&device)?;
        let target_desc = D3D11_TEXTURE2D_DESC {
            Width: SIDE,
            Height: SIDE,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        let mut target = None;
        let mut staging = None;
        let mut rtv = None;
        unsafe {
            device.CreateTexture2D(&target_desc, None, Some(&mut target))?;
            let target = target.ok_or(E_FAIL)?;
            device.CreateRenderTargetView(&target, None, Some(&mut rtv))?;
            device.CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    Usage: D3D11_USAGE_STAGING,
                    BindFlags: 0,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    ..target_desc
                },
                None,
                Some(&mut staging),
            )?;
            let staging = staging.ok_or(E_FAIL)?;
            let rtv = rtv.ok_or(E_FAIL)?;
            let sample = BackdropSample {
                live_srv: None,
                wallpaper_srv: None,
                live_blend: 0.0,
                monitor_rect: [0, 0, 1920, 1080],
                has_new_frame: false,
                live_generation: 0,
                luminance: 0.18,
                luma_grid: [0.24; 16],
                rgb_grid: [[0.24; 3]; 16],
                live_rotation: DXGI_MODE_ROTATION_IDENTITY,
            };
            let params = LiquidGlassParams {
                surface_size_px: [SIDE, SIDE],
                bounds_px: [8.0, 8.0, 72.0, 72.0],
                corner_radius_px: 16.0,
                shape_mode: 0,
                shadow_alpha: 0.0,
                ..Default::default()
            };
            pipeline.render(&device, &ctx, &rtv, &sample, &params)?;
            ctx.CopyResource(&staging, &target);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let mut bytes = Vec::new();
            for y in 0..SIDE as usize {
                let start = mapped.pData.cast::<u8>().add(y * mapped.RowPitch as usize);
                bytes.extend_from_slice(slice::from_raw_parts(start, SIDE as usize * 4));
            }
            ctx.Unmap(&staging, 0);
            // Scan inward along the top edge (x = 40, y = 9..24 -> inward = 1..16 px).
            let lumas: Vec<u16> = (9..24)
                .map(|y| {
                    let idx = (y * SIDE as usize + 40) * 4;
                    u16::from(bytes[idx]) + u16::from(bytes[idx + 1]) + u16::from(bytes[idx + 2])
                })
                .collect();
            // After the outer lip (inward >= 2), brightness must decay smoothly with no
            // detached second white ring spike around inward = 4..6 px.
            for window in lumas[1..].windows(2) {
                assert!(
                    window[1] <= window[0] + 2,
                    "expected smooth monotonic decay inward without secondary white ring: {lumas:?}"
                );
            }
            // Edge highlight should stay silky and diffused rather than clipping to a harsh white line.
            let peak = lumas.iter().copied().max().unwrap_or(0);
            let interior = *lumas.last().unwrap_or(&0);
            assert!(
                peak <= interior + 240,
                "expected soft diffused rim highlight, got peak={peak}, interior={interior}, lumas={lumas:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn all_three_optical_engines_render_clean_premultiplied_edges() -> Result<()> {
        const SIDE: u32 = 64;
        let mut device = None;
        let mut ctx = None;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut ctx),
            )?;
        }
        let device = device.ok_or(E_FAIL)?;
        let ctx = ctx.ok_or(E_FAIL)?;
        let mut pipeline = LiquidGlassPipeline::new(&device)?;
        let target_desc = D3D11_TEXTURE2D_DESC {
            Width: SIDE,
            Height: SIDE,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32,
            ..Default::default()
        };
        let mut target = None;
        let mut staging = None;
        let mut rtv = None;
        unsafe {
            device.CreateTexture2D(&target_desc, None, Some(&mut target))?;
            let target = target.ok_or(E_FAIL)?;
            device.CreateRenderTargetView(&target, None, Some(&mut rtv))?;
            device.CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    Usage: D3D11_USAGE_STAGING,
                    BindFlags: 0,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    ..target_desc
                },
                None,
                Some(&mut staging),
            )?;
            let staging = staging.ok_or(E_FAIL)?;
            let rtv = rtv.ok_or(E_FAIL)?;
            let sample = BackdropSample {
                live_srv: None,
                wallpaper_srv: None,
                live_blend: 0.0,
                monitor_rect: [0, 0, 1920, 1080],
                has_new_frame: false,
                live_generation: 0,
                luminance: 0.24,
                luma_grid: [0.24; 16],
                rgb_grid: [[0.24; 3]; 16],
                live_rotation: DXGI_MODE_ROTATION_IDENTITY,
            };
            for engine in [
                xz_core::LiquidGlassEngine::Liquid,
                xz_core::LiquidGlassEngine::Glisse,
                xz_core::LiquidGlassEngine::Lens,
                xz_core::LiquidGlassEngine::Classic,
            ] {
                let params = LiquidGlassParams {
                    surface_size_px: [SIDE, SIDE],
                    bounds_px: [8.0, 8.0, 56.0, 56.0],
                    corner_radius_px: 14.0,
                    shape_mode: 0,
                    shadow_alpha: 0.0,
                    engine,
                    ..Default::default()
                };
                pipeline.render(&device, &ctx, &rtv, &sample, &params)?;
                ctx.CopyResource(&staging, &target);
                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
                let corner_alpha = *mapped.pData.cast::<u8>().add(3);
                let center_off = (32 * mapped.RowPitch as usize) + (32 * 4);
                let center_alpha = *mapped.pData.cast::<u8>().add(center_off + 3);
                ctx.Unmap(&staging, 0);
                assert_eq!(
                    corner_alpha, 0,
                    "{engine:?} outer corner must be transparent"
                );
                assert_eq!(center_alpha, 255, "{engine:?} interior must be opaque");
            }
            // Verify scissor bounds tightly clip composite work to bounds + shadow.
            let scissor =
                composite_scissor_rect([10.0, 10.0, 110.0, 60.0], 0.0, 1.0, 0.0, [800, 600]);
            assert_eq!(scissor.left, 8);
            assert_eq!(scissor.top, 8);
            assert_eq!(scissor.right, 112);
            assert_eq!(scissor.bottom, 62);
            pipeline.release_blur_targets();
            assert!(pipeline.blur.is_none());
            assert!(pipeline.blur_key.is_none());
        }
        Ok(())
    }

    #[test]
    fn same_live_texture_pointer_with_bumped_generation_reblurs_immediately() -> Result<()> {
        const SIDE: u32 = 32;
        let mut device = None;
        let mut ctx = None;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut ctx),
            )?;
        }
        let device = device.ok_or(E_FAIL)?;
        let ctx = ctx.ok_or(E_FAIL)?;
        let mut pipeline = LiquidGlassPipeline::new(&device)?;
        let target_desc = D3D11_TEXTURE2D_DESC {
            Width: SIDE,
            Height: SIDE,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        let mut target = None;
        let mut staging = None;
        let mut rtv = None;
        let mut live_tex = None;
        let mut live_srv = None;
        unsafe {
            device.CreateTexture2D(&target_desc, None, Some(&mut target))?;
            let target = target.ok_or(E_FAIL)?;
            device.CreateRenderTargetView(&target, None, Some(&mut rtv))?;
            device.CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    Usage: D3D11_USAGE_STAGING,
                    BindFlags: 0,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    ..target_desc
                },
                None,
                Some(&mut staging),
            )?;
            device.CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    Width: 1,
                    Height: 1,
                    BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                    ..target_desc
                },
                None,
                Some(&mut live_tex),
            )?;
            let live_tex = live_tex.ok_or(E_FAIL)?;
            device.CreateShaderResourceView(&live_tex, None, Some(&mut live_srv))?;
            let staging = staging.ok_or(E_FAIL)?;
            let rtv = rtv.ok_or(E_FAIL)?;

            let params = LiquidGlassParams {
                surface_size_px: [SIDE, SIDE],
                bounds_px: [2.0, 2.0, 30.0, 30.0],
                widget_screen_pos_px: [0, 0],
                corner_radius_px: 6.0,
                shape_mode: 0,
                saturation: 1.0,
                tint_rgba: [0.0; 4],
                adaptive_light: 0.0,
                shadow_alpha: 0.0,
                ..Default::default()
            };

            let red_bgra = [0u8, 0, 255, 255];
            ctx.UpdateSubresource(&live_tex, 0, None, red_bgra.as_ptr().cast(), 4, 0);
            let mut sample = BackdropSample {
                live_srv: live_srv.clone(),
                wallpaper_srv: None,
                live_blend: 1.0,
                monitor_rect: [0, 0, 64, 64],
                has_new_frame: true,
                live_generation: 1,
                luminance: 0.5,
                luma_grid: [0.24; 16],
                rgb_grid: [[0.24; 3]; 16],
                live_rotation: DXGI_MODE_ROTATION_IDENTITY,
            };
            pipeline.render(&device, &ctx, &rtv, &sample, &params)?;

            // Mutate the SAME live texture in-place (identical COM pointer!) with has_new_frame=false
            // but live_generation bumped — blur cache MUST invalidate and reflect the blue frame.
            let blue_bgra = [255u8, 0, 0, 255];
            ctx.UpdateSubresource(&live_tex, 0, None, blue_bgra.as_ptr().cast(), 4, 0);
            sample.has_new_frame = false;
            sample.live_generation = 2;
            pipeline.render(&device, &ctx, &rtv, &sample, &params)?;

            ctx.CopyResource(&staging, &target);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let off = 16 * mapped.RowPitch as usize + 16 * 4;
            let px = slice::from_raw_parts(mapped.pData.cast::<u8>().add(off), 4);
            let [b, _g, r, a] = [px[0], px[1], px[2], px[3]];
            ctx.Unmap(&staging, 0);
            assert!(
                b > 200 && r < 40 && a == 255,
                "expected re-blurred blue pixel on generation bump, got BGRA=[{b},{_g},{r},{a}]"
            );
        }
        Ok(())
    }

    #[test]
    fn lag_one_clean_snapshot_isolates_frozen_output_from_polluted_latest_frame() -> Result<()> {
        const SIDE: u32 = 32;
        let mut device = None;
        let mut ctx = None;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut ctx),
            )?;
        }
        let device = device.ok_or(E_FAIL)?;
        let ctx = ctx.ok_or(E_FAIL)?;
        let mut pipeline = LiquidGlassPipeline::new(&device)?;
        let target_desc = D3D11_TEXTURE2D_DESC {
            Width: SIDE,
            Height: SIDE,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        let mut target = None;
        let mut staging = None;
        let mut rtv = None;
        let mut live_tex = None;
        let mut live_srv = None;
        unsafe {
            device.CreateTexture2D(&target_desc, None, Some(&mut target))?;
            let target = target.ok_or(E_FAIL)?;
            device.CreateRenderTargetView(&target, None, Some(&mut rtv))?;
            device.CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    Usage: D3D11_USAGE_STAGING,
                    BindFlags: 0,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    ..target_desc
                },
                None,
                Some(&mut staging),
            )?;
            device.CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    Width: 1,
                    Height: 1,
                    BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                    ..target_desc
                },
                None,
                Some(&mut live_tex),
            )?;
            let live_tex = live_tex.ok_or(E_FAIL)?;
            device.CreateShaderResourceView(&live_tex, None, Some(&mut live_srv))?;
            let staging = staging.ok_or(E_FAIL)?;
            let rtv = rtv.ok_or(E_FAIL)?;

            let mut params = LiquidGlassParams {
                surface_size_px: [SIDE, SIDE],
                bounds_px: [2.0, 2.0, 30.0, 30.0],
                widget_screen_pos_px: [0, 0],
                corner_radius_px: 6.0,
                shape_mode: 0,
                saturation: 1.0,
                tint_rgba: [0.0; 4],
                adaptive_light: 0.0,
                shadow_alpha: 0.0,
                ..Default::default()
            };
            let mut sample = BackdropSample {
                live_srv: live_srv.clone(),
                wallpaper_srv: None,
                live_blend: 1.0,
                monitor_rect: [0, 0, 64, 64],
                has_new_frame: true,
                live_generation: 1,
                luminance: 0.5,
                luma_grid: [0.24; 16],
                rgb_grid: [[0.24; 3]; 16],
                live_rotation: DXGI_MODE_ROTATION_IDENTITY,
            };

            // Frame 1: clean green wallpaper into blur.vertical.
            let green = [0u8, 255, 0, 255];
            ctx.UpdateSubresource(&live_tex, 0, None, green.as_ptr().cast(), 4, 0);
            pipeline.render(&device, &ctx, &rtv, &sample, &params)?;
            assert!(!pipeline.has_clean_blur());

            // Frame 2: clean blue wallpaper with commit_clean_blur=true -> promotes Frame 1 (green)
            // into Lag-1 clean_vertical before writing blue to blur.vertical.
            let blue = [255u8, 0, 0, 255];
            ctx.UpdateSubresource(&live_tex, 0, None, blue.as_ptr().cast(), 4, 0);
            sample.live_generation = 2;
            params.commit_clean_blur = true;
            pipeline.render(&device, &ctx, &rtv, &sample, &params)?;
            assert!(pipeline.has_clean_blur());

            // Frame 3: sudden upper-window white bleed frame (commit_clean_blur=false).
            let white = [255u8, 255, 255, 255];
            ctx.UpdateSubresource(&live_tex, 0, None, white.as_ptr().cast(), 4, 0);
            sample.live_generation = 3;
            params.commit_clean_blur = false;
            pipeline.render(&device, &ctx, &rtv, &sample, &params)?;

            // Frame 4: occlusion detected -> freeze_blur=true MUST composite clean_vertical (green),
            // completely isolating the output from Frame 3's white bleed!
            params.freeze_blur = true;
            pipeline.render(&device, &ctx, &rtv, &sample, &params)?;

            ctx.CopyResource(&staging, &target);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let off = 16 * mapped.RowPitch as usize + 16 * 4;
            let px = slice::from_raw_parts(mapped.pData.cast::<u8>().add(off), 4);
            let [b, g, r, a] = [px[0], px[1], px[2], px[3]];
            ctx.Unmap(&staging, 0);
            assert!(
                g > 200 && r < 40 && b < 40 && a == 255,
                "frozen output must show Lag-1 clean green snapshot without white bleed, got BGRA=[{b},{g},{r},{a}]"
            );

            // Frame 5: widget moves to a new screen origin while freeze_blur=true -> MUST NOT
            // reuse the stale-origin clean snapshot (green); instead it re-blurs from wallpaper (red).
            let mut wp_tex = None;
            let mut wp_srv = None;
            device.CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    Width: 1,
                    Height: 1,
                    BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                    ..target_desc
                },
                None,
                Some(&mut wp_tex),
            )?;
            let wp_tex = wp_tex.ok_or(E_FAIL)?;
            device.CreateShaderResourceView(&wp_tex, None, Some(&mut wp_srv))?;
            let red = [0u8, 0, 255, 255];
            ctx.UpdateSubresource(&wp_tex, 0, None, red.as_ptr().cast(), 4, 0);
            sample.live_srv = None;
            sample.live_blend = 0.0;
            sample.wallpaper_srv = wp_srv;
            params.widget_screen_pos_px = [120, 80];
            assert!(!pipeline.has_clean_blur_for(params.widget_screen_pos_px));
            pipeline.render(&device, &ctx, &rtv, &sample, &params)?;

            ctx.CopyResource(&staging, &target);
            let mut mapped2 = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped2))?;
            let off2 = 16 * mapped2.RowPitch as usize + 16 * 4;
            let px2 = slice::from_raw_parts(mapped2.pData.cast::<u8>().add(off2), 4);
            let [b2, g2, r2, a2] = [px2[0], px2[1], px2[2], px2[3]];
            ctx.Unmap(&staging, 0);
            assert!(
                r2 > 200 && g2 < 40 && b2 < 40 && a2 == 255,
                "moving a frozen widget must invalidate stale-origin snapshot and re-blur live wallpaper (red), got BGRA=[{b2},{g2},{r2},{a2}]"
            );
        }
        Ok(())
    }

    #[test]
    fn composite_liquid_keeps_center_undistorted_and_valid_for_both_shapes_on_warp() -> Result<()> {
        let low = resolve_liquid_optics(xz_core::LiquidGlassEngine::Liquid, 4.0, 0.75);
        let mid = resolve_liquid_optics(xz_core::LiquidGlassEngine::Liquid, 18.0, 0.75);
        let high = resolve_liquid_optics(xz_core::LiquidGlassEngine::Liquid, 36.0, 0.75);
        assert!((low.blur_sigma - 0.25).abs() < 0.01);
        assert!(mid.blur_sigma > 1.0 && mid.blur_sigma < 1.6);
        assert!(high.blur_sigma >= 4.4);
        assert!(mid.ior > 1.45 && mid.dispersion > 0.14);

        const SIDE: u32 = 128;
        let mut device = None;
        let mut ctx = None;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut ctx),
            )?;
        }
        let device = device.ok_or(E_FAIL)?;
        let ctx = ctx.ok_or(E_FAIL)?;
        let mut pipeline = LiquidGlassPipeline::new(&device)?;
        let target_desc = D3D11_TEXTURE2D_DESC {
            Width: SIDE,
            Height: SIDE,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        let mut target = None;
        let mut staging = None;
        let mut rtv = None;
        let mut wp_tex = None;
        let mut wp_srv = None;
        // Split backdrop: left half pure red, right half pure blue (BGRA).
        let mut wp_pixels = vec![0u8; (SIDE * SIDE * 4) as usize];
        for y in 0..SIDE as usize {
            for x in 0..SIDE as usize {
                let off = (y * SIDE as usize + x) * 4;
                if x < (SIDE as usize / 2) {
                    wp_pixels[off..off + 4].copy_from_slice(&[0, 0, 255, 255]);
                } else {
                    wp_pixels[off..off + 4].copy_from_slice(&[255, 0, 0, 255]);
                }
            }
        }
        unsafe {
            device.CreateTexture2D(&target_desc, None, Some(&mut target))?;
            let target = target.ok_or(E_FAIL)?;
            device.CreateRenderTargetView(&target, None, Some(&mut rtv))?;
            device.CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    Usage: D3D11_USAGE_STAGING,
                    BindFlags: 0,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    ..target_desc
                },
                None,
                Some(&mut staging),
            )?;
            let staging = staging.ok_or(E_FAIL)?;
            let rtv = rtv.ok_or(E_FAIL)?;
            let init = D3D11_SUBRESOURCE_DATA {
                pSysMem: wp_pixels.as_ptr().cast(),
                SysMemPitch: SIDE * 4,
                SysMemSlicePitch: 0,
            };
            device.CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                    ..target_desc
                },
                Some(&init),
                Some(&mut wp_tex),
            )?;
            let wp_tex = wp_tex.ok_or(E_FAIL)?;
            device.CreateShaderResourceView(&wp_tex, None, Some(&mut wp_srv))?;
            let sample = BackdropSample {
                live_srv: None,
                wallpaper_srv: wp_srv,
                live_blend: 0.0,
                monitor_rect: [0, 0, SIDE as i32, SIDE as i32],
                has_new_frame: true,
                live_generation: 1,
                luminance: 0.30,
                luma_grid: [0.24; 16],
                rgb_grid: [[0.24; 3]; 16],
                live_rotation: DXGI_MODE_ROTATION_IDENTITY,
            };

            // 1. Rounded card: center stays distortion-free across the red/blue seam,
            //    and every output pixel obeys premultiplied alpha.
            let card_params = LiquidGlassParams {
                surface_size_px: [SIDE, SIDE],
                bounds_px: [8.0, 8.0, 120.0, 120.0],
                monitor_rect: [0, 0, SIDE as i32, SIDE as i32],
                widget_screen_pos_px: [0, 0],
                corner_radius_px: 20.0,
                shape_mode: 0,
                blur_strength: 0.0,
                saturation: 1.0,
                ior: 1.52,
                dispersion: 0.18,
                bezel_width_dp: 9.0,
                tint_rgba: [0.0, 0.0, 0.0, 0.0],
                rim_top_rgba: [1.0, 1.0, 1.0, 0.45],
                rim_bottom_rgba: [1.0, 1.0, 1.0, 0.25],
                shadow_alpha: 0.16,
                adaptive_light: 0.4,
                pointer_px: [90.0, 24.0],
                glint_strength: 0.22,
                engine: xz_core::LiquidGlassEngine::Liquid,
                ..Default::default()
            };
            pipeline.render(&device, &ctx, &rtv, &sample, &card_params)?;
            ctx.CopyResource(&staging, &target);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let read_px = |x: usize, y: usize| -> [u8; 4] {
                let off = y * mapped.RowPitch as usize + x * 4;
                let s = slice::from_raw_parts(mapped.pData.cast::<u8>().add(off), 4);
                [s[0], s[1], s[2], s[3]]
            };
            let left_center = read_px(56, 64);
            let right_center = read_px(72, 64);
            for y in 0..SIDE as usize {
                for x in 0..SIDE as usize {
                    let [b, g, r, a] = read_px(x, y);
                    assert!(
                        b <= a && g <= a && r <= a,
                        "Liquid card pixel ({x},{y}) violated premultiplied alpha: BGRA=[{b},{g},{r},{a}]"
                    );
                }
            }
            ctx.Unmap(&staging, 0);
            assert!(
                left_center[2] > 180 && left_center[0] < 40 && left_center[3] == 255,
                "Liquid center left of seam must remain undistorted red, got BGRA={left_center:?}"
            );
            assert!(
                right_center[0] > 180 && right_center[2] < 40 && right_center[3] == 255,
                "Liquid center right of seam must remain undistorted blue, got BGRA={right_center:?}"
            );

            // 2. Top-flush concave-ear Dynamic Island notch (shape_mode = 1) renders cleanly too.
            let notch_params = LiquidGlassParams {
                bounds_px: [16.0, 0.0, 112.0, 96.0],
                ear_radius_px: 12.0,
                shape_mode: 1,
                ..card_params
            };
            pipeline.render(&device, &ctx, &rtv, &sample, &notch_params)?;
            ctx.CopyResource(&staging, &target);
            let mut mapped_notch = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped_notch))?;
            let mid_off = 48 * mapped_notch.RowPitch as usize + 56 * 4;
            let mid_px = slice::from_raw_parts(mapped_notch.pData.cast::<u8>().add(mid_off), 4);
            assert_eq!(mid_px[3], 255);
            ctx.Unmap(&staging, 0);

            // 3. When wallpaper_srv is None (topmost island/settings/dock) and live_srv is present,
            //    even a low live_blend must NEVER wash the live texture out with flat lighting.z gray.
            let no_wp_sample = BackdropSample {
                live_srv: sample.wallpaper_srv.clone(),
                wallpaper_srv: None,
                live_blend: 0.05,
                monitor_rect: [0, 0, SIDE as i32, SIDE as i32],
                has_new_frame: true,
                live_generation: 2,
                luminance: 0.90,
                luma_grid: [0.24; 16],
                rgb_grid: [[0.24; 3]; 16],
                live_rotation: DXGI_MODE_ROTATION_IDENTITY,
            };
            pipeline.render(&device, &ctx, &rtv, &no_wp_sample, &card_params)?;
            ctx.CopyResource(&staging, &target);
            let mut mapped_live = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped_live))?;
            let live_left_off = 64 * mapped_live.RowPitch as usize + 56 * 4;
            let live_left =
                slice::from_raw_parts(mapped_live.pData.cast::<u8>().add(live_left_off), 4);
            let [lb, lg, lr, la] = [live_left[0], live_left[1], live_left[2], live_left[3]];
            ctx.Unmap(&staging, 0);
            assert!(
                lr > 180 && lb < 40 && lg < 40 && la == 255,
                "live-only backdrop must never mix flat gray lighting.z even at low live_blend, got BGRA=[{lb},{lg},{lr},{la}]"
            );

            // 4. Calibrated light-mode white tint (`<= 0.011` linear) over a pure black desktop
            //    region must keep black deep and clear (<= RGB 28), and an active pointer directly
            //    over the center (`glint_strength = 0.24`) must NEVER paint a bright circular halo
            //    inside the glass interior.
            let mut black_pixels = vec![0u8; (SIDE * SIDE * 4) as usize];
            for px in black_pixels.as_chunks_mut::<4>().0 {
                px[3] = 255;
            }
            let black_init = D3D11_SUBRESOURCE_DATA {
                pSysMem: black_pixels.as_ptr().cast(),
                SysMemPitch: SIDE * 4,
                SysMemSlicePitch: 0,
            };
            let mut black_tex = None;
            let mut black_srv = None;
            device.CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                    ..target_desc
                },
                Some(&black_init),
                Some(&mut black_tex),
            )?;
            let black_tex = black_tex.ok_or(E_FAIL)?;
            device.CreateShaderResourceView(&black_tex, None, Some(&mut black_srv))?;
            let black_sample = BackdropSample {
                live_srv: black_srv,
                wallpaper_srv: None,
                live_blend: 1.0,
                monitor_rect: [0, 0, SIDE as i32, SIDE as i32],
                has_new_frame: true,
                live_generation: 3,
                luminance: 0.72,
                luma_grid: [0.24; 16],
                rgb_grid: [[0.24; 3]; 16],
                live_rotation: DXGI_MODE_ROTATION_IDENTITY,
            };
            let light_tint_params = LiquidGlassParams {
                tint_rgba: [0.96, 0.97, 0.99, 0.009],
                pointer_px: [64.0, 64.0],
                glint_strength: 0.24,
                ..card_params
            };
            pipeline.render(&device, &ctx, &rtv, &black_sample, &light_tint_params)?;
            ctx.CopyResource(&staging, &target);
            let mut mapped_black = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped_black))?;
            let black_off = 64 * mapped_black.RowPitch as usize + 64 * 4;
            let black_px = slice::from_raw_parts(mapped_black.pData.cast::<u8>().add(black_off), 4);
            let [bb, bg, br, ba] = [black_px[0], black_px[1], black_px[2], black_px[3]];
            ctx.Unmap(&staging, 0);
            assert!(
                bb <= 28 && bg <= 28 && br <= 28 && ba == 255,
                "calibrated light-mode linear tint + centered pointer must keep pure black dark with zero interior halo (<=28), got BGRA=[{bb},{bg},{br},{ba}]"
            );

            // 5. Pure zero-tint Liquid / Glisse / Lens interior under active center pointer must stay pitch black (<=10).
            for eng in [
                xz_core::LiquidGlassEngine::Liquid,
                xz_core::LiquidGlassEngine::Glisse,
                xz_core::LiquidGlassEngine::Lens,
            ] {
                let no_halo_params = LiquidGlassParams {
                    tint_rgba: [0.0, 0.0, 0.0, 0.0],
                    pointer_px: [64.0, 64.0],
                    glint_strength: 0.24,
                    engine: eng,
                    ..card_params
                };
                pipeline.render(&device, &ctx, &rtv, &black_sample, &no_halo_params)?;
                ctx.CopyResource(&staging, &target);
                let mut m = D3D11_MAPPED_SUBRESOURCE::default();
                ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
                let px = slice::from_raw_parts(
                    m.pData.cast::<u8>().add(64 * m.RowPitch as usize + 64 * 4),
                    4,
                );
                let [pb, pg, pr, pa] = [px[0], px[1], px[2], px[3]];
                ctx.Unmap(&staging, 0);
                assert!(
                    pb <= 10 && pg <= 10 && pr <= 10 && pa == 255,
                    "engine {eng:?} must NOT paint a circular interior spotlight halo under pointer, got BGRA=[{pb},{pg},{pr},{pa}]"
                );
            }

            // 6. Crystal engine reproduces luminous silver-glass lift over pure black,
            //    crisp bright white outer rim, strictly transparent outside corners, and
            //    edge-only chromatic dispersion on high-contrast checkerboard backdrops.
            let crystal_params = LiquidGlassParams {
                tint_rgba: [0.0, 0.0, 0.0, 0.0],
                rim_top_rgba: [1.0, 1.0, 1.0, 0.90],
                rim_bottom_rgba: [0.95, 0.97, 1.0, 0.72],
                blur_strength: 0.35,
                ior: 1.68,
                dispersion: 0.25,
                bezel_width_dp: 14.0,
                adaptive_light: 0.56,
                pointer_px: [64.0, 64.0],
                glint_strength: 0.24,
                engine: xz_core::LiquidGlassEngine::Crystal,
                ..card_params
            };
            pipeline.render(&device, &ctx, &rtv, &black_sample, &crystal_params)?;
            ctx.CopyResource(&staging, &target);
            let mut cm = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut cm))?;
            let pitch = cm.RowPitch as usize;
            let px_at = |x: usize, y: usize| -> [u8; 4] {
                let s = slice::from_raw_parts(cm.pData.cast::<u8>().add(y * pitch + x * 4), 4);
                [s[0], s[1], s[2], s[3]]
            };
            let corner_out = px_at(1, 1);
            let center_crystal = px_at(64, 64);
            // `card_params` bounds start at y=8px (pixel center 8.5 -> inward=0.5px on razor hairline rim).
            let top_rim = px_at(64, 8);
            ctx.Unmap(&staging, 0);
            assert_eq!(
                corner_out[3], 0,
                "Crystal rounded card outside corner must stay strictly Alpha=0, got {corner_out:?}"
            );
            assert!(
                center_crystal[3] == 255
                    && center_crystal[0] <= 12
                    && center_crystal[1] <= 12
                    && center_crystal[2] <= 12,
                "Crystal over pure black must stay deep crystal clear with ZERO white washout (<=12), got {center_crystal:?}"
            );
            assert!(
                top_rim[0] > center_crystal[0].saturating_add(16)
                    && top_rim[0] < center_crystal[0].saturating_add(140),
                "Crystal hairline rim must be crisply brighter than interior without thick white border: rim={top_rim:?} center={center_crystal:?}"
            );

            // 7. Even when a caller supplies a strong light/white glass tint, ALL optical engines
            //    must keep pitch-black backdrops deep black rather than washing into milky gray.
            for eng in [
                xz_core::LiquidGlassEngine::Crystal,
                xz_core::LiquidGlassEngine::AquaCapsule,
                xz_core::LiquidGlassEngine::Liquid,
                xz_core::LiquidGlassEngine::Glisse,
                xz_core::LiquidGlassEngine::Lens,
                xz_core::LiquidGlassEngine::Classic,
            ] {
                let dark_guard_params = LiquidGlassParams {
                    tint_rgba: [0.96, 0.98, 1.0, 0.24],
                    ior: 1.48,
                    adaptive_light: 0.56,
                    engine: eng,
                    ..card_params
                };
                pipeline.render(&device, &ctx, &rtv, &black_sample, &dark_guard_params)?;
                ctx.CopyResource(&staging, &target);
                let mut dm = D3D11_MAPPED_SUBRESOURCE::default();
                ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut dm))?;
                let px = slice::from_raw_parts(
                    dm.pData
                        .cast::<u8>()
                        .add(64 * dm.RowPitch as usize + 64 * 4),
                    4,
                );
                let [db, dg, dr, da] = [px[0], px[1], px[2], px[3]];
                ctx.Unmap(&staging, 0);
                assert!(
                    db <= 12 && dg <= 12 && dr <= 12 && da == 255,
                    "engine {eng:?} must NOT wash pure black into white/gray fog under light tint, got BGRA=[{db},{dg},{dr},{da}]"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn liquid_optics_refraction_and_opacity_scale_monotonically() {
        for eng in [
            xz_core::LiquidGlassEngine::Crystal,
            xz_core::LiquidGlassEngine::Liquid,
            xz_core::LiquidGlassEngine::Glisse,
            xz_core::LiquidGlassEngine::Lens,
            xz_core::LiquidGlassEngine::Classic,
        ] {
            let zero = resolve_liquid_optics(eng, 18.0, 0.0);
            let mid = resolve_liquid_optics(eng, 18.0, 0.5);
            let full = resolve_liquid_optics(eng, 18.0, 1.0);
            assert!(
                (zero.ior - 1.0).abs() < 1e-4,
                "{eng:?} 0% refraction should be flat"
            );
            assert!(zero.ior < mid.ior && mid.ior < full.ior);
            assert!(zero.dispersion <= mid.dispersion && mid.dispersion <= full.dispersion);
        }
        assert_eq!(liquid_glass_tint_alpha(0.0, false), 0.0);
        assert_eq!(liquid_glass_tint_alpha(0.0, true), 0.0);
        assert!(liquid_glass_tint_alpha(0.85, false) > liquid_glass_tint_alpha(0.12, false));
        assert!(liquid_glass_tint_alpha(0.85, true) > liquid_glass_tint_alpha(0.12, true));
    }

    #[test]
    fn blur_capacity_quantizes_to_64px_and_shrinks_after_sustained_small_usage() {
        let (cap0, streak0, realloc0) = next_blur_capacity(None, [130, 70]);
        assert_eq!(cap0, [192, 128]);
        assert_eq!(streak0, 0);
        assert!(realloc0);

        // Growing within the same 64px bucket never reallocates textures.
        let (cap1, streak1, realloc1) = next_blur_capacity(Some((cap0, streak0)), [188, 124]);
        assert_eq!(cap1, [192, 128]);
        assert_eq!(streak1, 0);
        assert!(!realloc1);

        // Growing past bucket allocates the next 64px multiple.
        let (cap2, streak2, realloc2) = next_blur_capacity(Some((cap1, streak1)), [410, 390]);
        assert_eq!(cap2, [448, 448]);
        assert!(realloc2);

        // Sustained shrinkage reclaims VRAM after BLUR_SHRINK_IDLE_FRAMES.
        let mut cur = (cap2, streak2);
        let mut shrunk = false;
        for _ in 0..BLUR_SHRINK_IDLE_FRAMES {
            let (nc, ns, re) = next_blur_capacity(Some(cur), [140, 140]);
            cur = (nc, ns);
            if re {
                shrunk = true;
                assert_eq!(nc, [192, 192]);
                break;
            }
        }
        assert!(
            shrunk,
            "BlurTargets must shrink after sustained small usage"
        );
    }

    #[test]
    fn dark_backdrop_keeps_glass_rim_subtle_across_all_engines() -> Result<()> {
        const SIDE: u32 = 96;
        let mut device = None;
        let mut ctx = None;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut ctx),
            )?;
        }
        let device = device.ok_or(E_FAIL)?;
        let ctx = ctx.ok_or(E_FAIL)?;
        let mut pipeline = LiquidGlassPipeline::new(&device)?;
        let target_desc = D3D11_TEXTURE2D_DESC {
            Width: SIDE,
            Height: SIDE,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            ..Default::default()
        };
        let mut target = None;
        unsafe { device.CreateTexture2D(&target_desc, None, Some(&mut target))? };
        let target = target.ok_or(E_FAIL)?;
        let mut rtv = None;
        unsafe { device.CreateRenderTargetView(&target, None, Some(&mut rtv))? };
        let rtv = rtv.ok_or(E_FAIL)?;

        let mut staging_desc = target_desc;
        staging_desc.Usage = D3D11_USAGE_STAGING;
        staging_desc.BindFlags = 0;
        staging_desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        let mut staging = None;
        unsafe { device.CreateTexture2D(&staging_desc, None, Some(&mut staging))? };
        let staging = staging.ok_or(E_FAIL)?;

        let dark_pixels = vec![[12u8, 10, 8, 255]; (SIDE * SIDE) as usize];
        let src_init = D3D11_SUBRESOURCE_DATA {
            pSysMem: dark_pixels.as_ptr().cast(),
            SysMemPitch: SIDE * 4,
            SysMemSlicePitch: 0,
        };
        let mut src_tex = None;
        unsafe { device.CreateTexture2D(&target_desc, Some(&src_init), Some(&mut src_tex))? };
        let src_tex = src_tex.ok_or(E_FAIL)?;
        let mut src_srv = None;
        unsafe { device.CreateShaderResourceView(&src_tex, None, Some(&mut src_srv))? };
        let sample = BackdropSample {
            live_srv: Some(src_srv.ok_or(E_FAIL)?),
            wallpaper_srv: None,
            live_blend: 1.0,
            monitor_rect: [0, 0, SIDE as i32, SIDE as i32],
            has_new_frame: true,
            live_generation: 1,
            luminance: 0.04,
            luma_grid: [0.04; 16],
            rgb_grid: [[0.04; 3]; 16],
            live_rotation: DXGI_MODE_ROTATION_IDENTITY,
        };
        for engine in [
            xz_core::LiquidGlassEngine::Crystal,
            xz_core::LiquidGlassEngine::Liquid,
            xz_core::LiquidGlassEngine::Glisse,
            xz_core::LiquidGlassEngine::Lens,
        ] {
            let params = LiquidGlassParams {
                surface_size_px: [SIDE, SIDE],
                bounds_px: [8.0, 8.0, (SIDE - 8) as f32, (SIDE - 8) as f32],
                widget_screen_pos_px: [0, 0],
                dpi_scale: 1.0,
                corner_radius_px: 18.0,
                tint_rgba: [0.05, 0.07, 0.11, 0.08],
                rim_top_rgba: [0.86, 0.90, 0.96, 0.20],
                rim_bottom_rgba: [0.58, 0.64, 0.72, 0.10],
                shadow_alpha: 0.0,
                adaptive_light: 0.54,
                engine,
                ..Default::default()
            };
            pipeline.render(&device, &ctx, &rtv, &sample, &params)?;
            unsafe {
                ctx.CopyResource(&staging, &target);
                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
                let mut peak_luma = 0u16;
                for y in 8..(SIDE - 8) as usize {
                    let row = slice::from_raw_parts(
                        mapped.pData.cast::<u8>().add(y * mapped.RowPitch as usize),
                        SIDE as usize * 4,
                    );
                    for x in [8usize, 9, (SIDE - 10) as usize, (SIDE - 9) as usize] {
                        let px = &row[x * 4..x * 4 + 4];
                        let s = u16::from(px[0]) + u16::from(px[1]) + u16::from(px[2]);
                        peak_luma = peak_luma.max(s);
                    }
                }
                ctx.Unmap(&staging, 0);
                // On a pitch-dark backdrop, the rim must stay refined and understated (never a harsh white ring).
                assert!(
                    peak_luma <= 280,
                    "engine {engine:?} dark-backdrop rim too bright: peak RGB sum = {peak_luma}"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn folded_gaussian_kernel_is_normalized_and_mathematically_equivalent() {
        for &(sigma, taps) in &[(1.2_f32, 3.0_f32), (2.4, 5.0), (4.5, 8.0), (8.0, 10.0)] {
            let (center_w, pair_count, pairs) = build_folded_gaussian_kernel(sigma, taps);
            assert!(center_w > 0.0 && center_w <= 1.0);
            assert!((1..=MAX_BLUR_PAIRS).contains(&pair_count));

            // Total folded weights (center + symmetric positive & negative pairs) must sum to 1.0.
            let mut sum = center_w;
            for (idx, p) in pairs.iter().enumerate().take(pair_count) {
                let offset = p[0];
                let weight = p[1];
                let k_lo = (idx * 2 + 1) as f32;
                let k_hi = (idx * 2 + 2) as f32;
                assert!(
                    offset >= k_lo - 1e-4 && offset <= k_hi + 1e-4,
                    "folded offset {offset} out of [{k_lo}, {k_hi}] for sigma={sigma}"
                );
                assert!(weight > 0.0);
                sum += 2.0 * weight;
            }
            assert!(
                (sum - 1.0).abs() < 1e-5,
                "folded Gaussian kernel sum {sum} != 1.0 for sigma={sigma}, taps={taps}"
            );

            // Verify linear interpolation equivalence on a linear ramp signal f(x) = x:
            // w1 * f(k1) + w2 * f(k2) == (w1 + w2) * f(offset).
            let inv_2s2 = 0.5 / (sigma * sigma);
            let n = (taps.round() as usize).min(MAX_BLUR_PAIRS * 2);
            let mut raw = [0.0_f32; MAX_BLUR_PAIRS * 2 + 1];
            raw[0] = 1.0;
            let mut raw_total = 1.0_f32;
            for (k, slot) in raw.iter_mut().enumerate().skip(1).take(n) {
                let kf = k as f32;
                *slot = (-kf * kf * inv_2s2).exp();
                raw_total += 2.0 * *slot;
            }
            let mut expected_moment = 0.0_f32;
            for (k, w) in raw.iter().enumerate().skip(1).take(n) {
                expected_moment += (*w / raw_total) * (k as f32);
            }
            let mut folded_moment = 0.0_f32;
            for p in pairs.iter().take(pair_count) {
                folded_moment += p[1] * p[0];
            }
            assert!(
                (expected_moment - folded_moment).abs() < 1e-5,
                "first moment mismatch: expected={expected_moment}, folded={folded_moment}"
            );
        }
    }

    #[test]
    fn composite_lens_handles_exact_light_cancellation_point_without_nan() -> Result<()> {
        let mut device = None;
        let mut ctx = None;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut ctx),
            )?;
        }
        let device = device.ok_or(E_FAIL)?;
        let ctx = ctx.ok_or(E_FAIL)?;
        let mut pipeline = LiquidGlassPipeline::new(&device)?;
        const W: u32 = 256;
        const H: u32 = 384;
        let desc = D3D11_TEXTURE2D_DESC {
            Width: W,
            Height: H,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32,
            ..Default::default()
        };
        let mut target = None;
        unsafe { device.CreateTexture2D(&desc, None, Some(&mut target))? };
        let target = target.ok_or(E_FAIL)?;
        let mut rtv = None;
        unsafe { device.CreateRenderTargetView(&target, None, Some(&mut rtv))? };
        let rtv = rtv.ok_or(E_FAIL)?;
        let sample = BackdropSample {
            live_srv: None,
            wallpaper_srv: None,
            live_blend: 0.0,
            monitor_rect: [0, 0, W as i32, H as i32],
            has_new_frame: true,
            live_generation: 1,
            luminance: 0.4,
            luma_grid: [0.4; 16],
            rgb_grid: [[0.4; 3]; 16],
            live_rotation: DXGI_MODE_ROTATION_IDENTITY,
        };
        // Center is (128, 192); placing pointer at center + (80, 150) previously made lightVec = (0, 0).
        let params = LiquidGlassParams {
            surface_size_px: [W, H],
            bounds_px: [16.0, 16.0, 240.0, 368.0],
            dpi_scale: 1.0,
            corner_radius_px: 20.0,
            pointer_px: [208.0, 342.0],
            glint_strength: 0.3,
            engine: xz_core::LiquidGlassEngine::Lens,
            ..Default::default()
        };
        pipeline.render(&device, &ctx, &rtv, &sample, &params)?;
        Ok(())
    }
}
