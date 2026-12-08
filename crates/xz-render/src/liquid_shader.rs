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
        Foundation::{E_FAIL, E_INVALIDARG},
        Graphics::{
            Direct3D::{ID3DBlob, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST},
            Direct3D11::{
                ID3D11BlendState, ID3D11Buffer, ID3D11Device, ID3D11DeviceContext,
                ID3D11PixelShader, ID3D11RasterizerState, ID3D11RenderTargetView,
                ID3D11SamplerState, ID3D11ShaderResourceView, ID3D11VertexShader,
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
const MIN_AA_WIDTH_PX: f32 = 0.75;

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
}

pub(crate) struct LiquidGlassPipeline {
    vertex: ID3D11VertexShader,
    horizontal: ID3D11PixelShader,
    vertical: ID3D11PixelShader,
    composite: ID3D11PixelShader,
    constants: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    rasterizer: ID3D11RasterizerState,
    blend: ID3D11BlendState,
    blur: Option<BlurTargets>,
}

struct BlurTarget {
    rtv: ID3D11RenderTargetView,
    srv: ID3D11ShaderResourceView,
}

struct BlurTargets {
    size: [u32; 2],
    horizontal: BlurTarget,
    vertical: BlurTarget,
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
        }
        Ok(Self {
            rtv: rtv.ok_or(E_FAIL)?,
            srv: srv.ok_or(E_FAIL)?,
        })
    }
}

impl LiquidGlassPipeline {
    pub(crate) fn new(device: &ID3D11Device) -> Result<Self> {
        let shaders = shaders()?;
        let (mut vertex, mut constants, mut sampler, mut rasterizer, mut blend) =
            (None, None, None, None, None);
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
            composite: pixel(&shaders.composite)?,
            constants: constants.ok_or(E_FAIL)?,
            sampler: sampler.ok_or(E_FAIL)?,
            rasterizer: rasterizer.ok_or(E_FAIL)?,
            blend: blend.ok_or(E_FAIL)?,
            blur: None,
        })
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
        // Reserve space for the Gaussian support plus refracted and dispersed samples.
        let padding = (2.0 * taps + 2.0 * optics.bezel + 4.0).ceil();
        let crop_x = (left - optics.radii[1] - padding).floor();
        let crop_y = (top - padding).floor();
        let half_width = ((right + optics.radii[1] + padding - crop_x) * 0.5).ceil();
        let half_height = ((bottom + padding - crop_y) * 0.5).ceil();
        if half_width.max(half_height) > D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION as f32 {
            return Err(E_INVALIDARG.into());
        }
        let active = [half_width as u32, half_height as u32];
        let capacity = self.blur.as_ref().map_or(active, |blur| {
            [active[0].max(blur.size[0]), active[1].max(blur.size[1])]
        });
        if self.blur.as_ref().is_none_or(|blur| capacity != blur.size) {
            self.blur = Some(BlurTargets {
                size: capacity,
                horizontal: BlurTarget::new(device, capacity)?,
                vertical: BlurTarget::new(device, capacity)?,
            });
        }
        let blur = self.blur.as_ref().ok_or(E_FAIL)?;
        let [mx, my, mr, mb] = if sample.monitor_rect[2] > sample.monitor_rect[0]
            && sample.monitor_rect[3] > sample.monitor_rect[1]
        {
            sample.monitor_rect
        } else {
            params.monitor_rect
        };
        let [wx, wy] = params.widget_screen_pos_px;
        let live_weight = unit(sample.live_blend).min(unit(params.live_blend));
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
                sigma.clamp(0.25, 10.0),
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
                0.0,
                0.0,
            ],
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
        unsafe {
            ctx.ClearRenderTargetView(target_rtv, &[0.0; 4]);
            ctx.OMSetBlendState(&self.blend, None, u32::MAX);
        }
        draw_pass(
            ctx,
            target_rtv,
            params.surface_size_px,
            &self.composite,
            &[Some(blur.vertical.srv.clone())],
        );
        unsafe { ctx.OMSetRenderTargets(None, None) };
        Ok(())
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
        ctx.PSSetShaderResources(0, Some(&[None, None]));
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
    composite: Vec<u8>,
}

fn shaders() -> Result<&'static ShaderBytecode> {
    static BYTECODE: OnceLock<Result<ShaderBytecode>> = OnceLock::new();
    BYTECODE
        .get_or_init(|| {
            Ok(ShaderBytecode {
                vertex: compile(c"ScreenTriangle", c"vs_5_0")?,
                horizontal: compile(c"BlurHorizontal", c"ps_5_0")?,
                vertical: compile(c"BlurVertical", c"ps_5_0")?,
                composite: compile(c"CompositeGlass", c"ps_5_0")?,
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
};

Texture2D<float4> source0 : register(t0);
Texture2D<float4> source1 : register(t1);
SamplerState linearClamp : register(s0);
static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);

float4 ScreenTriangle(uint id : SV_VertexID) : SV_Position {
    float2 uv = float2((id << 1) & 2, id & 2);
    return float4(uv * float2(2, -2) + float2(-1, 1), 0, 1);
}

float3 linearize(float3 rgb) {
    rgb = saturate(rgb);
    return lerp(rgb / 12.92, pow(abs((rgb + 0.055) / 1.055), 2.4), step(0.04045, rgb));
}

float3 encodeSrgb(float3 rgb) {
    rgb = saturate(rgb);
    return lerp(12.92 * rgb, 1.055 * pow(rgb, 1.0 / 2.4) - 0.055, step(0.0031308, rgb));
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
    float blend = monitor.z * sources.y;
    float3 wallpaper = lighting.z.xxx;
    if (sources.x > 0.5 && blend < 1.0) wallpaper = source0.SampleLevel(linearClamp, uv, 0).rgb;
    float3 color = linearize(wallpaper);
    if (blend > 0.0) {
        float3 live = linearize(source1.SampleLevel(linearClamp, liveUv(uv), 0).rgb);
        color = lerp(color, live, blend);
    }
    return color;
}

float gaussian(int tap) {
    float offset = float(tap) / filterParams.y;
    return exp(-0.5 * offset * offset);
}

float2 blurUv(float2 halfPx) {
    // Restrict sampling to this frame's viewport within the grow-only texture.
    return clamp(halfPx, 0.5, region.xy - 0.5) / crop.zw;
}

float4 BlurHorizontal(float4 position : SV_Position) : SV_Target {
    float2 localPx = crop.xy + 2.0 * position.xy;
    int taps = int(filterParams.z);
    float3 total = 0.0;
    float weights = 0.0;
    [loop] for (int i = -taps; i <= taps; ++i) {
        float weight = gaussian(i);
        total += backdrop(localPx + float2(2.0 * float(i), 0.0)) * weight;
        weights += weight;
    }
    return float4(total / weights, 1.0);
}

float4 BlurVertical(float4 position : SV_Position) : SV_Target {
    int taps = int(filterParams.z);
    float3 total = 0.0;
    float weights = 0.0;
    [loop] for (int i = -taps; i <= taps; ++i) {
        float weight = gaussian(i);
        float2 uv = blurUv(position.xy + float2(0.0, float(i)));
        total += source0.SampleLevel(linearClamp, uv, 0).rgb * weight;
        weights += weight;
    }
    float3 color = total / weights;
    float gray = dot(color, LUMA);
    return float4(saturate(lerp(gray.xxx, color, filterParams.w)), 1.0);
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
            [loop] for (int i = 0; i < 16; ++i) {
                float mid = (lo + hi) * 0.5;
                float derivative = a * mid + b * mid / sqrt(max(1.0 - mid * mid, 1e-8)) - q.x;
                if (derivative < 0.0) lo = mid;
                else hi = mid;
            }
            x = (lo + hi) * 0.5;
        } else {
            x = 1.0;
        }
    }
    return min(d, length(q - radius * float2(x, sqrt(saturate(1.0 - x * x)))));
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
    if (ear.y > 0.0) d = min(d, quarterArcDistance(earQ, ear));
    if (bottom.y > 0.0) d = min(d, quarterArcDistance(bottomQ, bottom));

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

float4 CompositeGlass(float4 position : SV_Position) : SV_Target {
    float2 p = position.xy;
    float sd = signedDistance(p);
    float aa = saturate(0.5 - sd / max(fwidth(sd), detail.z));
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
    float aaWidth = max(fwidth(sd), detail.z);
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
    float tone = lerp(lighting.z, dot(encodeSrgb(body), LUMA), 0.75);
    float adapt = lighting.y * smoothstep(0.37, 0.90, tone);
    body = lerp(body * (1.0 - 0.12 * adapt), linearize(tint.rgb), tint.a);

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
        float2 delta = (p - detail.xy) / (30.0 * dpi);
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
    body = lerp(body, linearize(rimTop.rgb), saturate(specularTop + 0.14 * pointer * rimLip));
    body = lerp(body, linearize(rimBottom.rgb), saturate(specularBottom));

    // Black ambient shadow underneath the glass contributes alpha only.
    // Multiply by glass coverage, then express the resulting color against
    // the combined alpha so the output obeys DirectComposition premultiplication.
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
            &shaders.composite,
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
            luminance: 0.5,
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
                luminance: 0.25,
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
                luminance: 0.18,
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
}
