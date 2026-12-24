#[path = "panel_icons.rs"]
mod panel_icons;
use std::{
    sync::{Arc, Condvar, Mutex},
    thread::ThreadId,
};

use crate::{
    backdrop::{BackdropFrame, ScreenRect},
    geometry::{flush_notch, radii, Rect, KAPPA},
    gpu_backdrop::{GpuBackdrop, SharedDesktopCapture},
    liquid_shader::{LiquidGlassParams, LiquidGlassPipeline},
};
pub(crate) use panel_icons::Icon;
use panel_icons::PanelIcons;
use windows::Win32::Foundation::D2DERR_RECREATE_TARGET;
use windows::{
    core::{w, Error, Interface, Result},
    Foundation::Numerics::Matrix3x2,
    Win32::{
        Foundation::{BOOL, E_FAIL, HMODULE, HWND},
        Graphics::{
            Direct2D::{Common::*, *},
            Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_DRIVER_TYPE_WARP},
            Direct3D11::{
                D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread,
                ID3D11RenderTargetView, ID3D11Texture2D, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                D3D11_SDK_VERSION,
            },
            DirectComposition::{
                DCompositionCreateDevice, IDCompositionDevice, IDCompositionEffectGroup,
                IDCompositionMatrixTransform, IDCompositionTarget, IDCompositionVisual,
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

/// Returns `true` when an error indicates D3D11/DXGI/D2D device loss or target recreation.
pub fn is_device_lost_error(err: &Error) -> bool {
    matches!(
        err.code(),
        D2DERR_RECREATE_TARGET | DXGI_ERROR_DEVICE_REMOVED | DXGI_ERROR_DEVICE_RESET
    )
}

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
    PageTitle,
    Section,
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
pub struct TextWordMetric {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug)]
pub struct LyricLineMetrics {
    pub text_left: f32,
    pub text_width: f32,
    pub line_height: f32,
    pub words: Vec<TextWordMetric>,
}

type FluidGlowCache = Option<(u32, u32, ID2D1RadialGradientBrush, ID2D1RadialGradientBrush)>;

#[derive(Clone, Copy, Debug)]
pub struct GpuLiquidFeedback {
    pub luminance: f32,
    pub live_blend: f32,
    pub luma_grid: [f32; 16],
    pub rgb_grid: [[f32; 3]; 16],
}

/// Active spatial luminance + RGB chromaticity map for per-element adaptive text/icon legibility
/// over Liquid Glass (accounting for both backdrop colors and the glass tint film itself).
#[derive(Clone, Copy, Debug)]
pub struct AdaptiveTextContext {
    pub glass_bounds_dp: Rect,
    pub grid: [f32; 16],
    pub rgb_grid: [[f32; 3]; 16],
    pub tint_rgba: [f32; 4],
    pub global_light: bool,
}

impl AdaptiveTextContext {
    pub fn new(glass_bounds_dp: Rect, grid: [f32; 16], global_light: bool) -> Self {
        let mut rgb_grid = [[0.0f32; 3]; 16];
        for (dst, &l) in rgb_grid.iter_mut().zip(grid.iter()) {
            let v = l.clamp(0.0, 1.0);
            *dst = [v, v, v];
        }
        Self {
            glass_bounds_dp,
            grid,
            rgb_grid,
            tint_rgba: [0.0; 4],
            global_light,
        }
    }

    pub fn with_rgb_and_tint(mut self, rgb_grid: [[f32; 3]; 16], tint_rgba: [f32; 4]) -> Self {
        self.rgb_grid = rgb_grid;
        self.tint_rgba = tint_rgba;
        self
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct LocalLuma {
    pub min: f32,
    pub max: f32,
    pub mean_rgb: [f32; 3],
    pub mean_rel: f32,
    pub min_rel: f32,
    pub max_rel: f32,
    pub max_chroma: f32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct AdaptiveInkDecision {
    pub fill: D2D1_COLOR_F,
    pub halo_dark: bool,
    pub halo_strength: f32,
    pub radial_halo: bool,
}

#[inline]
fn srgb_to_linear(c: f32) -> f32 {
    let x = c.clamp(0.0, 1.0);
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn linear_to_srgb(c: f32) -> f32 {
    let x = c.clamp(0.0, 1.0);
    if x <= 0.0031308 {
        x * 12.92
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0).max(1e-5)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn relative_luma_linear(lin: [f32; 3]) -> f32 {
    (0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2]).clamp(0.0, 1.0)
}

#[inline]
fn relative_luma_srgb(srgb: [f32; 3]) -> f32 {
    relative_luma_linear([
        srgb_to_linear(srgb[0]),
        srgb_to_linear(srgb[1]),
        srgb_to_linear(srgb[2]),
    ])
}

#[inline]
fn wcag_contrast(l1: f32, l2: f32) -> f32 {
    let hi = l1.max(l2).clamp(0.0, 1.0);
    let lo = l1.min(l2).clamp(0.0, 1.0);
    (hi + 0.05) / (lo + 0.05)
}

#[inline]
fn rgb_chroma(rgb: [f32; 3]) -> f32 {
    rgb[0].max(rgb[1]).max(rgb[2]) - rgb[0].min(rgb[1]).min(rgb[2])
}

/// Perceptually weighted sRGB color distance (Redmean metric, range ~0.0..3.0).
#[inline]
fn redmean_color_distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let rbar = 0.5 * (a[0] + b[0]);
    let dr = a[0] - b[0];
    let dg = a[1] - b[1];
    let db = a[2] - b[2];
    ((2.0 + rbar) * dr * dr + 4.0 * dg * dg + (3.0 - rbar) * db * db)
        .max(0.0)
        .sqrt()
}

/// Mirrors `applyLiquidTint` in `liquid_shader.rs` so adaptive text sees the actual glass surface
/// color after the user's liquid opacity & tint film are composited over the live backdrop.
fn composite_tint_on_rgb(bg_srgb: [f32; 3], tint_rgba: [f32; 4]) -> ([f32; 3], [f32; 3]) {
    let bg_lin = [
        srgb_to_linear(bg_srgb[0]),
        srgb_to_linear(bg_srgb[1]),
        srgb_to_linear(bg_srgb[2]),
    ];
    let tint_a = tint_rgba[3].clamp(0.0, 1.0);
    if tint_a <= 0.001 {
        return (bg_srgb, bg_lin);
    }
    let tint_srgb = [
        tint_rgba[0].clamp(0.0, 1.0),
        tint_rgba[1].clamp(0.0, 1.0),
        tint_rgba[2].clamp(0.0, 1.0),
    ];
    let bg_luma = (0.2126 * bg_srgb[0] + 0.7152 * bg_srgb[1] + 0.0722 * bg_srgb[2]).clamp(0.0, 1.0);
    let tint_luma =
        (0.2126 * tint_srgb[0] + 0.7152 * tint_srgb[1] + 0.0722 * tint_srgb[2]).clamp(0.0, 1.0);
    let eff_a = if tint_luma > 0.50 {
        tint_a * smoothstep(0.18, 0.56, bg_luma)
    } else {
        tint_a
    }
    .clamp(0.0, 1.0);
    let tint_lin = [
        srgb_to_linear(tint_srgb[0]),
        srgb_to_linear(tint_srgb[1]),
        srgb_to_linear(tint_srgb[2]),
    ];
    let comp_lin = [
        bg_lin[0] + (tint_lin[0] - bg_lin[0]) * eff_a,
        bg_lin[1] + (tint_lin[1] - bg_lin[1]) * eff_a,
        bg_lin[2] + (tint_lin[2] - bg_lin[2]) * eff_a,
    ];
    let comp_srgb = [
        linear_to_srgb(comp_lin[0]),
        linear_to_srgb(comp_lin[1]),
        linear_to_srgb(comp_lin[2]),
    ];
    (comp_srgb, comp_lin)
}

pub(crate) fn sample_rgb_grid(grid: &[[f32; 3]; 16], u: f32, v: f32) -> [f32; 3] {
    let gx = (u.clamp(0.0, 1.0) * 4.0 - 0.5).clamp(0.0, 3.0);
    let gy = (v.clamp(0.0, 1.0) * 4.0 - 0.5).clamp(0.0, 3.0);
    let x0 = gx.floor() as usize;
    let y0 = gy.floor() as usize;
    let x1 = (x0 + 1).min(3);
    let y1 = (y0 + 1).min(3);
    let tx = gx - x0 as f32;
    let ty = gy - y0 as f32;
    let c00 = grid[y0 * 4 + x0];
    let c10 = grid[y0 * 4 + x1];
    let c01 = grid[y1 * 4 + x0];
    let c11 = grid[y1 * 4 + x1];
    let mut out = [0.0f32; 3];
    for ch in 0..3 {
        let top = c00[ch] * (1.0 - tx) + c10[ch] * tx;
        let bottom = c01[ch] * (1.0 - tx) + c11[ch] * tx;
        out[ch] = (top * (1.0 - ty) + bottom * ty).clamp(0.0, 1.0);
    }
    out
}

pub(crate) fn sample_rect_local_luma(
    ctx: &AdaptiveTextContext,
    surface_rect: Rect,
    occluders: &[(Rect, f32, f32)],
) -> Option<LocalLuma> {
    // Respect solid/opaque UI fills (e.g. calendar blue/red date circles, active accent buttons,
    // dark hover tooltips) drawn underneath this label: the wallpaper behind the glass is blocked,
    // so preserve the caller's exact intended ink instead of adapting to the hidden wallpaper.
    let cx = (surface_rect.left + surface_rect.right) * 0.5;
    let cy = (surface_rect.top + surface_rect.bottom) * 0.5;
    for &(occ_rect, _fill_luma, fill_alpha) in occluders.iter().rev() {
        if fill_alpha >= 0.65 && occ_rect.contains(cx, cy) {
            return None;
        }
    }
    let b = ctx.glass_bounds_dp;
    let bw = (b.right - b.left).max(1.0);
    let bh = (b.bottom - b.top).max(1.0);
    let sw = (surface_rect.right - surface_rect.left).max(0.0);
    let sh = (surface_rect.bottom - surface_rect.top).max(0.0);
    let pad_x = sw * 0.12;
    let pad_y = sh * 0.15;
    let u0 = ((surface_rect.left + pad_x - b.left) / bw).clamp(0.0, 1.0);
    let u1 = ((surface_rect.right - pad_x - b.left) / bw).clamp(0.0, 1.0);
    let v0 = ((surface_rect.top + pad_y - b.top) / bh).clamp(0.0, 1.0);
    let v1 = ((surface_rect.bottom - pad_y - b.top) / bh).clamp(0.0, 1.0);
    let um = (u0 + u1) * 0.5;
    let vm = (v0 + v1) * 0.5;
    let coords = [(u0, vm), (um, vm), (u1, vm), (um, v0), (um, v1)];
    let mut min_luma = 1.0f32;
    let mut max_luma = 0.0f32;
    let mut sum_rel = 0.0f32;
    let mut min_rel = 1.0f32;
    let mut max_rel = 0.0f32;
    let mut sum_rgb = [0.0f32; 3];
    let mut max_chroma = 0.0f32;
    for (u, v) in coords {
        let raw_rgb = sample_rgb_grid(&ctx.rgb_grid, u, v);
        let (srgb, lin) = composite_tint_on_rgb(raw_rgb, ctx.tint_rgba);
        let luma = (0.2126 * srgb[0] + 0.7152 * srgb[1] + 0.0722 * srgb[2]).clamp(0.0, 1.0);
        let rel = relative_luma_linear(lin);
        min_luma = min_luma.min(luma);
        max_luma = max_luma.max(luma);
        sum_rel += rel;
        min_rel = min_rel.min(rel);
        max_rel = max_rel.max(rel);
        sum_rgb[0] += srgb[0];
        sum_rgb[1] += srgb[1];
        sum_rgb[2] += srgb[2];
        max_chroma = max_chroma.max(rgb_chroma(srgb));
    }
    let inv = 1.0 / coords.len() as f32;
    Some(LocalLuma {
        min: min_luma,
        max: max_luma,
        mean_rgb: [
            (sum_rgb[0] * inv).clamp(0.0, 1.0),
            (sum_rgb[1] * inv).clamp(0.0, 1.0),
            (sum_rgb[2] * inv).clamp(0.0, 1.0),
        ],
        mean_rel: (sum_rel * inv).clamp(0.0, 1.0),
        min_rel,
        max_rel,
        max_chroma,
    })
}

pub(crate) fn color_luma(c: D2D1_COLOR_F) -> f32 {
    (0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b).clamp(0.0, 1.0)
}

pub(crate) fn resolve_adaptive_ink(
    fill: D2D1_COLOR_F,
    local: LocalLuma,
    global_light: bool,
) -> AdaptiveInkDecision {
    let fill_luma = color_luma(fill);
    let orig_rgb = [
        fill.r.clamp(0.0, 1.0),
        fill.g.clamp(0.0, 1.0),
        fill.b.clamp(0.0, 1.0),
    ];
    let chroma = rgb_chroma(orig_rgb);
    let alpha = fill.a.clamp(0.0, 1.0);
    let span = local.max - local.min;

    if chroma < 0.22 {
        // Neutral monochrome text/icon (white, light gray, dark slate).
        // Evaluate real WCAG 2.2 contrast against the tint-composited local backdrop so light
        // yellows, sky blues, pastels, and bright greens automatically switch to crisp deep ink.
        let is_secondary = alpha < 0.90 || (fill_luma > 0.22 && fill_luma < 0.84);
        let preserve_low_alpha = alpha < 0.72;
        let out_alpha = if preserve_low_alpha {
            alpha
        } else if is_secondary {
            (alpha + 0.10).clamp(0.90, 0.96)
        } else {
            alpha.max(0.96)
        };
        let dark_ink = if is_secondary {
            color(0x1A2438, out_alpha)
        } else {
            color(0x090E1A, out_alpha)
        };
        let light_ink = if is_secondary {
            color(0xEDF2FA, out_alpha)
        } else {
            color(0xFFFFFF, out_alpha)
        };

        let dark_rel = relative_luma_srgb([dark_ink.r, dark_ink.g, dark_ink.b]);
        let light_rel = relative_luma_srgb([light_ink.r, light_ink.g, light_ink.b]);
        let dark_mean_c = wcag_contrast(dark_rel, local.mean_rel);
        let dark_worst_c = wcag_contrast(dark_rel, local.min_rel);
        let light_mean_c = wcag_contrast(light_rel, local.mean_rel);
        let light_worst_c = wcag_contrast(light_rel, local.max_rel);

        let dark_score = dark_mean_c * 0.65 + dark_worst_c * 0.35;
        let light_score = light_mean_c * 0.65 + light_worst_c * 0.35;
        let choose_dark = if (dark_score - light_score).abs() < 0.55 {
            global_light
        } else {
            dark_score > light_score
        };

        let (chosen_fill, mean_c, worst_c) = if choose_dark {
            (dark_ink, dark_mean_c, dark_worst_c)
        } else {
            (light_ink, light_mean_c, light_worst_c)
        };
        let need_radial =
            worst_c < 5.2 || span >= 0.22 || (local.max_chroma >= 0.32 && mean_c < 7.5);
        let halo_scale = if preserve_low_alpha {
            (alpha / 0.72).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let halo_strength = if need_radial {
            ((6.2 - worst_c) / 4.2)
                .max(if span >= 0.22 { 0.62 } else { 0.52 })
                .clamp(0.52, 1.0)
        } else if choose_dark {
            0.48
        } else {
            0.46
        } * halo_scale;
        AdaptiveInkDecision {
            fill: chosen_fill,
            halo_dark: !choose_dark,
            halo_strength,
            radial_halo: need_radial && halo_scale > 0.45,
        }
    } else {
        // Colored semantic/accent ink: detect both low WCAG luminance contrast AND same-hue
        // chromatic clash (e.g. blue text on a blue wallpaper, green status on a green window).
        let orig_rel = relative_luma_srgb(orig_rgb);
        let orig_c = wcag_contrast(orig_rel, local.mean_rel);
        let orig_dist = redmean_color_distance(orig_rgb, local.mean_rgb);
        let clashing = orig_dist < 0.70;
        let mut final_rgb = orig_rgb;

        let score_candidate = |cand: [f32; 3]| -> (f32, f32, f32) {
            let rel = relative_luma_srgb(cand);
            let mean_c = wcag_contrast(rel, local.mean_rel);
            let worst_c = wcag_contrast(rel, local.min_rel).min(wcag_contrast(rel, local.max_rel));
            let dist = redmean_color_distance(cand, local.mean_rgb);
            let score = mean_c * 0.60 + worst_c * 0.25 + dist * 2.2;
            (score, mean_c, dist)
        };

        if local.mean_rel >= 0.18 && (orig_c < 5.2 || clashing || fill_luma > 0.44) {
            let dark_scale = if clashing { 0.36 } else { 0.48 };
            let deep = [
                (orig_rgb[0] * dark_scale).clamp(0.0, 1.0),
                (orig_rgb[1] * dark_scale).clamp(0.0, 1.0),
                (orig_rgb[2] * dark_scale).clamp(0.0, 1.0),
            ];
            let deeper = [
                (orig_rgb[0] * 0.24).clamp(0.0, 1.0),
                (orig_rgb[1] * 0.24).clamp(0.0, 1.0),
                (orig_rgb[2] * 0.24).clamp(0.0, 1.0),
            ];
            let bright = [
                (orig_rgb[0] + (1.0 - orig_rgb[0]) * 0.74).clamp(0.0, 1.0),
                (orig_rgb[1] + (1.0 - orig_rgb[1]) * 0.74).clamp(0.0, 1.0),
                (orig_rgb[2] + (1.0 - orig_rgb[2]) * 0.74).clamp(0.0, 1.0),
            ];
            let (_, deep_c, deep_d) = score_candidate(deep);
            if deep_c >= 5.2 && deep_d >= 0.72 {
                final_rgb = deep;
            } else {
                let (s_deeper, _, _) = score_candidate(deeper);
                let (s_bright, _, _) = score_candidate(bright);
                final_rgb = if s_deeper >= s_bright { deeper } else { bright };
            }
        } else if local.mean_rel < 0.18 && (orig_c < 5.2 || clashing || fill_luma < 0.40) {
            let mix_t = if clashing { 0.58 } else { 0.42 };
            let lifted = [
                (orig_rgb[0] + (1.0 - orig_rgb[0]) * mix_t).clamp(0.0, 1.0),
                (orig_rgb[1] + (1.0 - orig_rgb[1]) * mix_t).clamp(0.0, 1.0),
                (orig_rgb[2] + (1.0 - orig_rgb[2]) * mix_t).clamp(0.0, 1.0),
            ];
            let (_, lifted_c, lifted_d) = score_candidate(lifted);
            if lifted_c >= 4.8 && lifted_d >= 0.68 {
                final_rgb = lifted;
            } else {
                final_rgb = [
                    (orig_rgb[0] + (1.0 - orig_rgb[0]) * 0.76).clamp(0.0, 1.0),
                    (orig_rgb[1] + (1.0 - orig_rgb[1]) * 0.76).clamp(0.0, 1.0),
                    (orig_rgb[2] + (1.0 - orig_rgb[2]) * 0.76).clamp(0.0, 1.0),
                ];
            }
        }

        let final_rel = relative_luma_srgb(final_rgb);
        let final_c = wcag_contrast(final_rel, local.mean_rel);
        let final_worst_c =
            wcag_contrast(final_rel, local.min_rel).min(wcag_contrast(final_rel, local.max_rel));
        let final_dist = redmean_color_distance(final_rgb, local.mean_rgb);
        let halo_dark = final_rel > 0.22;
        let need_radial = final_c < 5.0
            || final_worst_c < 4.2
            || final_dist < 0.68
            || span >= 0.24
            || local.max_chroma >= 0.36;
        let preserve_low_alpha = alpha < 0.72;
        let halo_scale = if preserve_low_alpha {
            (alpha / 0.72).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let halo_strength = if need_radial {
            if final_c < 4.6 || final_dist < 0.68 {
                0.92
            } else {
                0.68
            }
        } else {
            0.44
        } * halo_scale;
        AdaptiveInkDecision {
            fill: D2D1_COLOR_F {
                r: final_rgb[0],
                g: final_rgb[1],
                b: final_rgb[2],
                a: if preserve_low_alpha {
                    alpha
                } else {
                    alpha.max(0.94)
                },
            },
            halo_dark,
            halo_strength,
            radial_halo: need_radial && halo_scale > 0.45,
        }
    }
}

/// Shared GPU + DirectWrite + DirectComposition device bundle reused across all built-in
/// Process-wide shared GPU & DirectWrite core reused across all built-in floating
/// desktop widgets inside the unified `--widgets-host` process, eliminating per-widget
/// D3D11/D2D/DWrite device allocations and slashing memory & GPU overhead.
///
/// Concurrency invariants:
/// - `IDCompositionDevice` is intentionally NOT shared across threads (each widget creates
///   its own lightweight `IDCompositionDevice` bound to `dxgi` on its own HWND thread).
/// - All immediate-context D3D11 operations (`d3d_ctx`, HLSL liquid pass, `GpuBackdrop`,
///   `ResizeBuffers`, `ID2D1DeviceContext::EndDraw`) acquire `gpu_lock` to prevent
///   pipeline state corruption and AB-BA deadlocks across threads.
/// - All hosted widgets share a single `SharedDesktopCapture` per monitor so the process
///   never exhausts Windows DXGI Desktop Duplication session limits.
#[derive(Clone)]
pub struct SharedGpuCore {
    pub active_gpu_name: String,
    pub d3d_device: ID3D11Device,
    pub d3d_ctx: ID3D11DeviceContext,
    pub dxgi_factory: IDXGIFactory2,
    pub d2d_device: ID2D1Device,
    pub write: IDWriteFactory,
    pub gpu_lock: GpuLock,
    pub shared_capture: SharedDesktopCapture,
}

thread_local! {
    static GPU_LOCK_HELD_DEPTH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Returns `true` when the current thread currently holds any `GpuLock` / `GpuFrameGuard`.
/// Used as a zero-cost debug invariant to forbid acquiring `RuntimeState` while holding `GpuLock`
/// (preventing AB-BA deadlocks across concurrent widget threads).
pub fn current_thread_holds_gpu_lock() -> bool {
    GPU_LOCK_HELD_DEPTH.with(std::cell::Cell::get) > 0
}

#[inline]
fn bump_tls_gpu_lock_depth(delta: isize) {
    GPU_LOCK_HELD_DEPTH.with(|cell| {
        let cur = cell.get();
        let next = if delta >= 0 {
            cur.saturating_add(delta as usize)
        } else {
            cur.saturating_sub((-delta) as usize)
        };
        cell.set(next);
    });
}

/// Cross-thread mutex protecting shared D3D11 immediate-context and D2D flush operations.
///
/// In debug/test builds, accidental same-thread re-entrant locking triggers `debug_assert!`
/// immediately so nesting bugs are caught in tests. In release builds, same-thread re-entrancy
/// is counted safely rather than self-deadlocking the UI thread.
#[derive(Clone, Default)]
pub struct GpuLock {
    inner: Arc<(Mutex<GpuLockState>, Condvar)>,
}

#[derive(Default)]
struct GpuLockState {
    owner: Option<ThreadId>,
    depth: usize,
    frame_depth: usize,
}

pub struct GpuLockGuard<'a> {
    lock: &'a GpuLock,
}

/// Owned RAII guard that serializes a complete GPU + Direct2D frame
/// (`render_gpu_liquid_glass` -> `begin_over_gpu`/`begin` -> D2D draw -> `present`)
/// on a shared `SharedGpuCore` across widget threads without triggering re-entrant
/// lock assertions or borrowing `&Graphics`.
pub struct GpuFrameGuard {
    lock: GpuLock,
}

impl GpuLock {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_held_by_current_thread(&self) -> bool {
        let me = std::thread::current().id();
        let (mutex, _) = &*self.inner;
        let state = mutex.lock().unwrap_or_else(|e| e.into_inner());
        state.owner == Some(me) && state.depth > 0
    }

    pub fn lock_frame(&self) -> GpuFrameGuard {
        let me = std::thread::current().id();
        let (mutex, cv) = &*self.inner;
        let mut state = mutex.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            match state.owner {
                None => {
                    state.owner = Some(me);
                    state.depth = 1;
                    state.frame_depth = 1;
                    break;
                }
                Some(owner) if owner == me => {
                    state.depth = state.depth.saturating_add(1);
                    state.frame_depth = state.frame_depth.saturating_add(1);
                    break;
                }
                Some(_) => {
                    state = cv.wait(state).unwrap_or_else(|e| e.into_inner());
                }
            }
        }
        bump_tls_gpu_lock_depth(1);
        GpuFrameGuard { lock: self.clone() }
    }

    pub fn lock(&self) -> GpuLockGuard<'_> {
        let me = std::thread::current().id();
        let (mutex, cv) = &*self.inner;
        let mut state = mutex.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            match state.owner {
                None => {
                    state.owner = Some(me);
                    state.depth = 1;
                    break;
                }
                Some(owner) if owner == me => {
                    debug_assert!(
                        state.frame_depth > 0,
                        "re-entrant GpuLock::lock() on same thread — split critical sections or use lock_frame()"
                    );
                    state.depth = state.depth.saturating_add(1);
                    break;
                }
                Some(_) => {
                    state = cv.wait(state).unwrap_or_else(|e| e.into_inner());
                }
            }
        }
        bump_tls_gpu_lock_depth(1);
        GpuLockGuard { lock: self }
    }
}

impl Drop for GpuLockGuard<'_> {
    fn drop(&mut self) {
        bump_tls_gpu_lock_depth(-1);
        let (mutex, cv) = &*self.lock.inner;
        let mut state = mutex.lock().unwrap_or_else(|e| e.into_inner());
        state.depth = state.depth.saturating_sub(1);
        if state.depth == 0 {
            state.owner = None;
            cv.notify_one();
        }
    }
}

impl Drop for GpuFrameGuard {
    fn drop(&mut self) {
        bump_tls_gpu_lock_depth(-1);
        let (mutex, cv) = &*self.lock.inner;
        let mut state = mutex.lock().unwrap_or_else(|e| e.into_inner());
        state.frame_depth = state.frame_depth.saturating_sub(1);
        state.depth = state.depth.saturating_sub(1);
        if state.depth == 0 {
            state.owner = None;
            cv.notify_one();
        }
    }
}

// Safety: `d3d_device` is protected via `ID3D11Multithread::SetMultithreadProtected(true)` and
// all cross-thread immediate-context/D2D-flush operations serialize on `gpu_lock`.
// `IDCompositionDevice` and `IWICImagingFactory` are created per-thread in `Graphics::new_shared`.
unsafe impl Send for SharedGpuCore {}
unsafe impl Sync for SharedGpuCore {}

impl SharedGpuCore {
    pub fn new(gpu_pref: GpuPreference) -> Result<Self> {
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
            if let Ok(mt) = device.cast::<ID3D11Multithread>() {
                let _ = mt.SetMultithreadProtected(true);
            }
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
            let dxgi_factory: IDXGIFactory2 = adapter.GetParent()?;
            let d3d_ctx = device.GetImmediateContext()?;
            // Explicitly create a multi-threaded ID2D1Device: passing `None` defaults to
            // `D2D1_THREADING_MODE_SINGLE_THREADED`, which corrupts shared D2D/D3D11 pipeline
            // state and causes sibling widgets to flicker when multiple `--widgets-host` threads
            // render concurrently.
            let d2d_props = D2D1_CREATION_PROPERTIES {
                threadingMode: D2D1_THREADING_MODE_MULTI_THREADED,
                debugLevel: D2D1_DEBUG_LEVEL_NONE,
                options: D2D1_DEVICE_CONTEXT_OPTIONS_ENABLE_MULTITHREADED_OPTIMIZATIONS,
            };
            let d2d_device = D2D1CreateDevice(&dxgi, Some(&d2d_props))?;
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            Ok(Self {
                active_gpu_name,
                d3d_device: device,
                d3d_ctx,
                dxgi_factory,
                d2d_device,
                write,
                gpu_lock: GpuLock::new(),
                shared_capture: SharedDesktopCapture::new(),
            })
        }
    }
}

struct TextLayoutCacheEntry {
    font: u8,
    align: i32,
    w_q: i32,
    h_q: i32,
    tick: u64,
    text: String,
    layout: IDWriteTextLayout,
}

type GlowClipCache = Vec<([u32; 5], ID2D1RoundedRectangleGeometry)>;

pub struct Graphics {
    pub active_gpu_name: String,
    pub ctx: ID2D1DeviceContext,
    pub factory: ID2D1Factory,
    d3d_device: ID3D11Device,
    d3d_ctx: ID3D11DeviceContext,
    gpu_lock: GpuLock,
    is_shared_gpu: bool,
    target_rtv: ID3D11RenderTargetView,
    gpu_backdrop: GpuBackdrop,
    liquid_pipeline: Option<LiquidGlassPipeline>,
    brush: ID2D1SolidColorBrush,
    fade_brush_cache: std::cell::RefCell<Vec<([i32; 4], ID2D1Brush)>>,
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
    album_secondary_accent: Option<u32>,
    ambient: Option<ID2D1RadialGradientBrush>,
    media_contour: std::cell::RefCell<Option<(u32, ID2D1RadialGradientBrush)>>,
    fluid_glow: std::cell::RefCell<FluidGlowCache>,
    glow_clip_geom: std::cell::RefCell<GlowClipCache>,
    sakura_unit_petal: std::cell::RefCell<Option<ID2D1PathGeometry>>,
    lyric_metrics_cache: std::cell::RefCell<Vec<(u64, LyricLineMetrics)>>,
    text_layout_cache: std::cell::RefCell<std::collections::HashMap<u64, TextLayoutCacheEntry>>,
    text_layout_tick: std::cell::Cell<u64>,
    text_width_cache: std::cell::RefCell<std::collections::HashMap<(u8, usize, u64), f32>>,
    formats: [IDWriteTextFormat; 11],
    write: IDWriteFactory,
    font_scale: f32,
    bold_text: bool,
    font_preset: FontPreset,
    custom_font_family: String,
    wic: Option<IWICImagingFactory>,
    artwork: Option<ID2D1Bitmap1>,
    artwork_len: usize,
    artwork_track_sig: String,
    artwork_hash: u64,
    icon_cache: std::collections::HashMap<String, (u64, ID2D1Bitmap1, Option<ID2D1BitmapBrush1>)>,
    icon_cache_tick: u64,
    icon_cache_gen: u64,
    backdrop: Option<(u64, ID2D1Bitmap1)>,
    target_bitmap: ID2D1Bitmap1,
    surface_size: D2D_SIZE_U,
    surface_dpi: f32,
    content_layer: Option<ID2D1Bitmap1>,
    content_layer_sig: Option<u64>,
    adaptive_text: std::cell::Cell<Option<AdaptiveTextContext>>,
    opaque_occluders: std::cell::RefCell<Vec<(Rect, f32, f32)>>,
    swap: IDXGISwapChain1,
    visual: IDCompositionVisual,
    effect_group: Option<IDCompositionEffectGroup>,
    matrix_transform: Option<IDCompositionMatrixTransform>,
    last_visual_presence: (f32, f32, f32, f32, f32),
    _target: Option<IDCompositionTarget>,
    _composition: IDCompositionDevice,
}

impl Drop for Graphics {
    fn drop(&mut self) {
        // Always release GPU/D2D/DComp resources under `gpu_lock` before unlocking so sibling
        // widget threads sharing `SharedGpuCore` never observe concurrent COM teardown.
        let _gpu = self.gpu_lock.lock();
        self.gpu_backdrop.release_idle_resources();
        self.liquid_pipeline = None;
        self.content_layer = None;
        self.content_layer_sig = None;
        self.icon_cache.clear();
        self.artwork = None;
        self.backdrop = None;
        *self.fluid_glow.borrow_mut() = None;
        *self.sakura_unit_petal.borrow_mut() = None;
        self.lyric_metrics_cache.borrow_mut().clear();
        self.text_layout_cache.borrow_mut().clear();
        self._target = None;
        let _ = unsafe { self._composition.Commit() };
    }
}

struct ShellPaths {
    geometry: [f32; 9],
    fill: ID2D1PathGeometry,
    rim: ID2D1PathGeometry,
}

/// Scores a hardware DXGI adapter for integrated / low-power preference on hybrid-GPU laptops
/// (e.g. AMD Radeon 610M / 680M / 780M or Intel UHD / Iris alongside an NVIDIA/AMD dGPU).
/// Returns `0` for discrete GPUs so dual-GPU systems reliably keep XzIsland off the dGPU even
/// when an external monitor is wired directly to the dGPU.
pub(crate) fn integrated_gpu_score(vendor_id: u32, dedicated_vram_bytes: u64, name: &str) -> u32 {
    const TWO_GIB: u64 = 2 * 1024 * 1024 * 1024;
    const EIGHT_GIB: u64 = 8 * 1024 * 1024 * 1024;
    let lower = name.trim().to_ascii_lowercase();
    // Never treat NVIDIA discrete cards or obvious high-VRAM discrete GPUs as integrated.
    if vendor_id == 0x10DE
        || lower.contains("nvidia")
        || lower.contains("geforce")
        || lower.contains("rtx")
        || lower.contains("gtx")
    {
        return 0;
    }
    if lower.contains("virtual")
        || lower.contains("basic render")
        || lower.contains("gameviewer")
        || lower.contains("parsec")
    {
        return 0;
    }
    let known_igpu_model = lower.contains("uhd")
        || lower.contains("iris")
        || lower.contains("arc(tm) graphics")
        || lower.contains("arc graphics")
        || lower.contains("610m")
        || lower.contains("660m")
        || lower.contains("680m")
        || lower.contains("740m")
        || lower.contains("760m")
        || lower.contains("780m")
        || lower.contains("880m")
        || lower.contains("890m")
        || lower.contains("vega")
        || lower.contains("radeon(tm) graphics");
    match vendor_id {
        // Intel iGPU (supports modern >2GiB UMA carved Arc Graphics while excluding discrete Arc A/B series)
        0x8086
            if dedicated_vram_bytes < TWO_GIB
                || (known_igpu_model && dedicated_vram_bytes <= EIGHT_GIB) =>
        {
            100
        }
        // AMD APU / iGPU (supports BIOS 4-8GiB UMA carving on 780M/890M while excluding discrete RX)
        0x1002
            if !lower.contains(" rx ")
                && (dedicated_vram_bytes < TWO_GIB
                    || (known_igpu_model && dedicated_vram_bytes <= EIGHT_GIB)) =>
        {
            100
        }
        // Qualcomm Adreno integrated GPU
        0x5143 if dedicated_vram_bytes < TWO_GIB => 90,
        _ if dedicated_vram_bytes < TWO_GIB / 2 => 50,
        _ => 0,
    }
}

fn adapter_owns_primary_output(adapter: &IDXGIAdapter1) -> bool {
    unsafe {
        for out_idx in 0.. {
            let Ok(output) = adapter.EnumOutputs(out_idx) else {
                break;
            };
            if let Ok(desc) = output.GetDesc() {
                if desc.AttachedToDesktop.as_bool() {
                    let r = desc.DesktopCoordinates;
                    // Primary monitor desktop rect always contains origin (0, 0).
                    if r.left <= 0 && r.right > 0 && r.top <= 0 && r.bottom > 0 {
                        return true;
                    }
                }
            }
        }
        false
    }
}

fn select_integrated_adapter(require_primary_output: bool) -> Option<IDXGIAdapter1> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let mut hw_count = 0usize;
        let mut best: Option<(u32, u64, IDXGIAdapter1)> = None;
        for index in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(index) else {
                break;
            };
            let Ok(desc) = adapter.GetDesc1() else {
                continue;
            };
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let name = String::from_utf16_lossy(
                desc.Description
                    .split(|&unit| unit == 0)
                    .next()
                    .unwrap_or_default(),
            );
            let score =
                integrated_gpu_score(desc.VendorId, desc.DedicatedVideoMemory as u64, &name);
            // Ignore virtual display adapters when counting real GPUs.
            let lower = name.to_ascii_lowercase();
            if lower.contains("virtual")
                || lower.contains("gameviewer")
                || lower.contains("basic render")
                || lower.contains("parsec")
            {
                continue;
            }
            hw_count += 1;
            if score > 0 && (!require_primary_output || adapter_owns_primary_output(&adapter)) {
                let vram = desc.DedicatedVideoMemory as u64;
                if best
                    .as_ref()
                    .is_none_or(|(bs, bv, _)| score > *bs || (score == *bs && vram < *bv))
                {
                    best = Some((score, vram, adapter));
                }
            }
        }
        // Only force-pin the integrated GPU on multi-GPU systems (and in Auto mode only when
        // the iGPU actually drives a display output — never force cross-GPU PCIe copies + GDI
        // BitBlt fallback on MUX-Direct laptops where all monitors are wired to the dGPU).
        if hw_count >= 2 {
            best.map(|(_, _, a)| a)
        } else {
            None
        }
    }
}

fn preferred_adapter(preference: GpuPreference) -> Option<IDXGIAdapter> {
    unsafe {
        let adapter = match preference {
            GpuPreference::Auto => {
                // On Optimus/hybrid laptops where displays hang off the iGPU, pin the iGPU so
                // dGPU stays asleep. On MUX-Direct laptops (iGPU has 0 outputs), fall back to
                // the primary display-owning adapter (None -> Adapter 0) for zero cross-GPU copy
                // and native DXGI Output Duplication at 60-240Hz.
                select_integrated_adapter(true)?
            }
            GpuPreference::LowPower => {
                if let Some(igpu) = select_integrated_adapter(false) {
                    igpu
                } else {
                    let factory: IDXGIFactory6 = CreateDXGIFactory1().ok()?;
                    factory
                        .EnumAdapterByGpuPreference::<IDXGIAdapter1>(
                            0,
                            DXGI_GPU_PREFERENCE_MINIMUM_POWER,
                        )
                        .ok()?
                }
            }
            GpuPreference::HighPerformance => {
                let factory: IDXGIFactory6 = CreateDXGIFactory1().ok()?;
                factory
                    .EnumAdapterByGpuPreference::<IDXGIAdapter1>(
                        0,
                        DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE,
                    )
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
        let core = SharedGpuCore::new(gpu_pref)?;
        Self::new_inner(
            &core,
            false,
            hwnd,
            width,
            height,
            dpi,
            font_scale,
            bold_text,
            font_preset,
            custom_font_family,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new_shared(
        core: &SharedGpuCore,
        hwnd: HWND,
        width: u32,
        height: u32,
        dpi: u32,
        font_scale: f32,
        bold_text: bool,
        font_preset: FontPreset,
        custom_font_family: &str,
    ) -> Result<Self> {
        Self::new_inner(
            core,
            true,
            hwnd,
            width,
            height,
            dpi,
            font_scale,
            bold_text,
            font_preset,
            custom_font_family,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn new_inner(
        core: &SharedGpuCore,
        use_shared_capture: bool,
        hwnd: HWND,
        width: u32,
        height: u32,
        dpi: u32,
        font_scale: f32,
        bold_text: bool,
        font_preset: FontPreset,
        custom_font_family: &str,
    ) -> Result<Self> {
        let _gpu = core.gpu_lock.lock();
        unsafe {
            let device = core.d3d_device.clone();
            let active_gpu_name = core.active_gpu_name.clone();
            let factory = &core.dxgi_factory;
            let mut swap_desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: width.max(1),
                Height: height.max(1),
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
            // Each HWND thread owns its own IDCompositionDevice to eliminate cross-thread DComp races.
            let dxgi: IDXGIDevice = device.cast()?;
            let composition: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
            let target = composition.CreateTargetForHwnd(hwnd, true)?;
            let visual = composition.CreateVisual()?;
            visual.SetContent(&swap)?;
            target.SetRoot(&visual)?;
            composition.Commit()?;

            let d3d_ctx = core.d3d_ctx.clone();
            let backbuffer: ID3D11Texture2D = swap.GetBuffer(0)?;
            let mut target_rtv: Option<ID3D11RenderTargetView> = None;
            device.CreateRenderTargetView(&backbuffer, None, Some(&mut target_rtv))?;
            let target_rtv = target_rtv.ok_or_else(|| Error::from_hresult(E_FAIL))?;
            let liquid_pipeline = LiquidGlassPipeline::new(&device).ok();
            let ctx = core.d2d_device.CreateDeviceContext(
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
            let write = core.write.clone();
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
            let gpu_backdrop = if use_shared_capture {
                GpuBackdrop::new_shared(core.shared_capture.clone())
            } else {
                GpuBackdrop::new()
            };
            Ok(Self {
                active_gpu_name,
                ctx,
                factory,
                d3d_device: device,
                d3d_ctx,
                gpu_lock: core.gpu_lock.clone(),
                is_shared_gpu: use_shared_capture,
                target_rtv,
                gpu_backdrop,
                liquid_pipeline,
                brush,
                fade_brush_cache: Default::default(),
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
                album_secondary_accent: None,
                ambient: None,
                media_contour: Default::default(),
                fluid_glow: Default::default(),
                glow_clip_geom: Default::default(),
                sakura_unit_petal: std::cell::RefCell::new(None),
                lyric_metrics_cache: std::cell::RefCell::new(Vec::with_capacity(8)),
                text_layout_cache: std::cell::RefCell::new(
                    std::collections::HashMap::with_capacity(128),
                ),
                text_layout_tick: std::cell::Cell::new(0),
                text_width_cache: std::cell::RefCell::new(
                    std::collections::HashMap::with_capacity(128),
                ),
                formats,
                write,
                font_scale,
                bold_text,
                font_preset,
                custom_font_family: custom_font_family.to_owned(),
                swap,
                visual,
                effect_group: None,
                matrix_transform: None,
                last_visual_presence: (1.0, 1.0, 0.0, 0.0, 0.0),
                _target: Some(target),
                _composition: composition,
                wic: CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok(),
                artwork: None,
                artwork_len: 0,
                artwork_track_sig: String::new(),
                artwork_hash: 0,
                icon_cache: std::collections::HashMap::new(),
                icon_cache_tick: 0,
                icon_cache_gen: 0,
                backdrop: None,
                target_bitmap: bitmap,
                surface_size: D2D_SIZE_U {
                    width: width.max(1),
                    height: height.max(1),
                },
                surface_dpi: dpi as f32,
                content_layer: None,
                content_layer_sig: None,
                adaptive_text: std::cell::Cell::new(None),
                opaque_occluders: std::cell::RefCell::new(Vec::with_capacity(64)),
            })
        }
    }

    /// Ensures swapchain capacity is at least `(width, height)` at `dpi`, avoiding per-frame
    /// `ResizeBuffers` reallocations during animated size changes (e.g., Mac Dock magnification).
    pub fn resize_at_least(&mut self, width: u32, height: u32, dpi: u32) -> Result<()> {
        let width = width.max(1);
        let height = height.max(1);
        let dpi_f = dpi.max(96) as f32;
        if self.surface_size.width >= width
            && self.surface_size.height >= height
            && (self.surface_dpi - dpi_f).abs() < 0.5
        {
            return Ok(());
        }
        // Quantize growth to 64px buckets so live drag-resize and fold/unfold springs never
        // trigger SwapChain::ResizeBuffers + d3d_ctx.Flush() on every single frame.
        let bucket = |v: u32| v.max(1).div_ceil(64).saturating_mul(64);
        let target_w = if width > self.surface_size.width {
            bucket(width)
        } else {
            self.surface_size.width.max(width)
        };
        let target_h = if height > self.surface_size.height {
            bucket(height)
        } else {
            self.surface_size.height.max(height)
        };
        self.resize(target_w, target_h, dpi)
    }

    /// Ensures swapchain matches exact `(width, height)` at `dpi` (fast no-op when aligned).
    pub fn ensure_surface_size(&mut self, width: u32, height: u32, dpi: u32) -> Result<()> {
        self.resize(width, height, dpi)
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
        let _gpu = self.gpu_lock.lock();
        unsafe {
            // Fast path: when physical swapchain size is unchanged and only DPI changed,
            // rebuild the D2D target bitmap without flushing or calling ResizeBuffers.
            if self.surface_size.width == width && self.surface_size.height == height {
                self.ctx.SetTarget(None);
                self.content_layer = None;
                self.content_layer_sig = None;
                let backbuffer: ID3D11Texture2D = self.swap.GetBuffer(0)?;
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
                self.surface_dpi = dpi_f;
                return Ok(());
            }
            self.ctx.SetTarget(None);
            self.content_layer = None;
            self.content_layer_sig = None;
            self.d3d_ctx.OMSetRenderTargets(None, None);
            // Invalidate surface_size up front so any mid-resize failure never leaves callers
            // believing the 1x1 dummy target is a valid swapchain.
            self.surface_size = D2D_SIZE_U {
                width: 0,
                height: 0,
            };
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

            if let Err(err) =
                self.swap
                    .ResizeBuffers(2, width, height, COLOR_FORMAT, DXGI_SWAP_CHAIN_FLAG(0))
            {
                // Mark surface_size as zero so callers never treat the 1x1 dummy target as valid.
                self.surface_size = D2D_SIZE_U {
                    width: 0,
                    height: 0,
                };
                return Err(err);
            }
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
            // Do not Commit() here: the newly resized backbuffer is empty until the subsequent
            // draw() + Present() finishes, and committing early can flash a blank frame.
            Ok(())
        }
    }

    /// 硬件级 DirectComposition 视觉层透明度与居中弹性缩放（用于悬浮窗打开/关闭丝滑进出场动效）。
    pub fn set_visual_presence(&mut self, opacity: f32, scale: f32, center_px: (f32, f32)) {
        self.set_visual_presence_offset(opacity, scale, 0.0, center_px);
    }

    /// 硬件级 DirectComposition 视觉层组合动效：透明度 + 居中弹性缩放 + 垂直浮现/沉落位移。
    pub fn set_visual_presence_offset(
        &mut self,
        opacity: f32,
        scale: f32,
        translate_y_px: f32,
        center_px: (f32, f32),
    ) {
        let opacity = opacity.clamp(0.0, 1.0);
        let scale = scale.clamp(0.72, 1.16);
        let translate_y_px = translate_y_px.clamp(-48.0, 48.0);
        if (opacity - self.last_visual_presence.0).abs() < 0.002
            && (scale - self.last_visual_presence.1).abs() < 0.001
            && (translate_y_px - self.last_visual_presence.2).abs() < 0.2
            && (center_px.0 - self.last_visual_presence.3).abs() < 0.5
            && (center_px.1 - self.last_visual_presence.4).abs() < 0.5
        {
            return;
        }
        unsafe {
            let neutral =
                opacity >= 0.998 && (scale - 1.0).abs() < 0.0015 && translate_y_px.abs() < 0.25;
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
                if self.matrix_transform.is_none() {
                    self.matrix_transform = self._composition.CreateMatrixTransform().ok();
                }
                if let Some(mt) = &self.matrix_transform {
                    let m = Matrix3x2 {
                        M11: scale,
                        M12: 0.0,
                        M21: 0.0,
                        M22: scale,
                        M31: center_px.0 * (1.0 - scale),
                        M32: center_px.1 * (1.0 - scale) + translate_y_px,
                    };
                    let _ = mt.SetMatrix(&m);
                    let _ = self.visual.SetTransform(mt);
                }
            }
            let _ = self._composition.Commit();
        }
        self.last_visual_presence = (opacity, scale, translate_y_px, center_px.0, center_px.1);
    }

    pub fn set_adaptive_text_context(&self, ctx: Option<AdaptiveTextContext>) {
        self.adaptive_text.set(ctx);
    }

    fn transform_rect_to_surface(&self, rect: Rect) -> Rect {
        let mut m = Matrix3x2::default();
        unsafe { self.ctx.GetTransform(&mut m) };
        let corners = [
            (
                m.M11 * rect.left + m.M21 * rect.top + m.M31,
                m.M12 * rect.left + m.M22 * rect.top + m.M32,
            ),
            (
                m.M11 * rect.right + m.M21 * rect.top + m.M31,
                m.M12 * rect.right + m.M22 * rect.top + m.M32,
            ),
            (
                m.M11 * rect.left + m.M21 * rect.bottom + m.M31,
                m.M12 * rect.left + m.M22 * rect.bottom + m.M32,
            ),
            (
                m.M11 * rect.right + m.M21 * rect.bottom + m.M31,
                m.M12 * rect.right + m.M22 * rect.bottom + m.M32,
            ),
        ];
        let mut left = f32::INFINITY;
        let mut top = f32::INFINITY;
        let mut right = f32::NEG_INFINITY;
        let mut bottom = f32::NEG_INFINITY;
        for (x, y) in corners {
            left = left.min(x);
            top = top.min(y);
            right = right.max(x);
            bottom = bottom.max(y);
        }
        Rect {
            left,
            top,
            right,
            bottom,
        }
    }

    fn record_opaque_occluder(&self, rect: Rect, fill: D2D1_COLOR_F) {
        if fill.a < 0.65 || self.adaptive_text.get().is_none() {
            return;
        }
        let mut occ = self.opaque_occluders.borrow_mut();
        if occ.len() < 96 {
            occ.push((
                self.transform_rect_to_surface(rect),
                color_luma(fill),
                fill.a,
            ));
        }
    }

    pub(crate) fn adaptive_decision_for_rect(
        &self,
        rect: Rect,
        fill: D2D1_COLOR_F,
    ) -> Option<AdaptiveInkDecision> {
        let ctx = self.adaptive_text.get()?;
        let surface_rect = self.transform_rect_to_surface(rect);
        let occ = self.opaque_occluders.borrow();
        let local = sample_rect_local_luma(&ctx, surface_rect, &occ)?;
        Some(resolve_adaptive_ink(fill, local, ctx.global_light))
    }

    /// Resolves adaptive ink and an optional contrasting optical halo for custom vector icons
    /// rendered over Liquid Glass (e.g. native settings sidebar navigation glyphs).
    pub fn adaptive_ink_for_rect(
        &self,
        rect: Rect,
        fill: D2D1_COLOR_F,
    ) -> Option<(D2D1_COLOR_F, Option<D2D1_COLOR_F>)> {
        let decision = self.adaptive_decision_for_rect(rect, fill)?;
        let s = decision.halo_strength.clamp(0.0, 1.0);
        let halo = if s > 0.01 {
            let halo_rgb = if decision.halo_dark {
                0x050810
            } else {
                0xFFFFFF
            };
            Some(color(
                halo_rgb,
                (decision.fill.a * s * if decision.radial_halo { 0.88 } else { 0.72 })
                    .clamp(0.0, 0.78),
            ))
        } else {
            None
        };
        Some((decision.fill, halo))
    }

    pub fn fill_rect(&self, rect: Rect, fill: D2D1_COLOR_F) {
        self.record_opaque_occluder(rect, fill);
        unsafe {
            self.brush.SetColor(&fill);
            self.ctx.FillRectangle(&d2rect(rect), &self.brush);
        }
    }

    pub fn fill_circle(&self, cx: f32, cy: f32, r: f32, fill: D2D1_COLOR_F) {
        if r > 0.0 {
            self.record_opaque_occluder(
                Rect {
                    left: cx - r,
                    top: cy - r,
                    right: cx + r,
                    bottom: cy + r,
                },
                fill,
            );
        }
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
        self.lyric_metrics_cache.borrow_mut().clear();
        self.text_layout_cache.borrow_mut().clear();
        self.text_width_cache.borrow_mut().clear();
        self.content_layer_sig = None;
        Ok(())
    }

    fn build_formats(
        write: &IDWriteFactory,
        scale: f32,
        bold_text: bool,
        preset: FontPreset,
        custom: &str,
    ) -> Result<[IDWriteTextFormat; 11]> {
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
            let jp_ui = if installed(w!("Yu Gothic UI")) {
                w!("Yu Gothic UI")
            } else {
                w!("Meiryo UI")
            };
            let kr_ui = w!("Malgun Gothic");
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
                // Dedicated Japanese Kana & Korean Hangul fallback blocks so multilingual
                // lyrics (EN / JP / KR / ZH) never render tofu boxes on Windows.
                add(0x3040, 0x30FF, &[jp_ui, noto, yahei])?;
                add(0x31F0, 0x31FF, &[jp_ui, noto, yahei])?;
                add(0xFF65, 0xFF9F, &[jp_ui, yahei])?;
                add(0xAC00, 0xD7AF, &[kr_ui, yahei])?;
                add(0x1100, 0x11FF, &[kr_ui, yahei])?;
                // Ensure incoming chat/phone notification symbols and emoji glyphs never render
                // as tofu boxes (our own UI still stays strictly emoji-free).
                let emoji = w!("Segoe UI Emoji");
                let symbol = w!("Segoe UI Symbol");
                if installed(emoji) || installed(symbol) {
                    add(0x2600, 0x27BF, &[emoji, symbol, segoe])?;
                    add(0x1F300, 0x1FAFF, &[emoji, symbol])?;
                }
                if is_mono {
                    add(0, 0x2fff, &[mono])?;
                    if preset == FontPreset::ModernMix || preset == FontPreset::NotoSans {
                        add(0x3000, 0x10ffff, &[noto, yahei, jp_ui, kr_ui])?;
                    }
                } else {
                    match preset {
                        FontPreset::ModernMix => {
                            add(0, 0x2fff, &[variable, segoe])?;
                            add(0x3000, 0x10ffff, &[noto, yahei, jp_ui, kr_ui])?;
                        }
                        FontPreset::NotoSans => add(0, 0x10ffff, &[noto, yahei, jp_ui, kr_ui])?,
                        FontPreset::SystemClassic | FontPreset::Custom => {
                            add(0, 0x10ffff, &[yahei, jp_ui, kr_ui])?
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
                format(ui, 21.0, DWRITE_FONT_WEIGHT_BOLD, ui_fallback.as_ref())?,
                format(ui, 13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, ui_fallback.as_ref())?,
            ])
        }
    }

    pub fn begin(&self) {
        self.adaptive_text.set(None);
        self.opaque_occluders.borrow_mut().clear();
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
        self.adaptive_text.set(None);
        self.opaque_occluders.borrow_mut().clear();
        unsafe {
            self.ctx.SetTarget(&self.target_bitmap);
            self.ctx.BeginDraw();
            self.ctx.SetTransform(&identity());
        }
    }

    pub fn has_cached_liquid_blur(&self) -> bool {
        self.liquid_pipeline
            .as_ref()
            .is_some_and(LiquidGlassPipeline::has_cached_blur)
    }

    pub fn has_clean_liquid_blur(&self) -> bool {
        self.liquid_pipeline
            .as_ref()
            .is_some_and(LiquidGlassPipeline::has_clean_blur)
    }

    /// Preloads monitor wallpaper via WIC outside `gpu_lock` so disk I/O never stalls
    /// sibling widget threads while `lock_gpu_frame()` is held.
    pub fn prepare_gpu_wallpaper(&mut self, widget_phys_rect: [i32; 4]) {
        if self.liquid_pipeline.is_some() {
            self.gpu_backdrop
                .prepare_wallpaper(&self.d3d_device, widget_phys_rect);
        }
    }

    /// Acquires an owned RAII frame lock serializing the entire D3D11 + Direct2D frame
    /// (`render_gpu_liquid_glass` -> `begin_over_gpu`/`begin` -> D2D drawing -> `present`)
    /// across threads sharing `SharedGpuCore`.
    pub fn lock_gpu_frame(&self) -> GpuFrameGuard {
        self.gpu_lock.lock_frame()
    }

    /// Renders physical HLSL liquid glass (GPU Gaussian blur, Snell refraction, RGB dispersion,
    /// and Gitee 45-degree opposing diagonal bevel highlights) directly to the composition
    /// swapchain. Must be called BEFORE `begin_over_gpu()`. Returns `None` if unavailable.
    /// Detaches the `IDCompositionTarget` bound to `hwnd` before recreating `Graphics` after
    /// DXGI/D2D device loss so `CreateTargetForHwnd(hwnd, true)` does not fail with E_INVALIDARG.
    pub fn detach_composition_target(&mut self) {
        let _gpu = self.gpu_lock.lock();
        self.gpu_backdrop.release_idle_resources();
        self.liquid_pipeline = None;
        self.content_layer = None;
        self.content_layer_sig = None;
        self._target = None;
        unsafe {
            let _ = self._composition.Commit();
        }
    }

    pub fn render_gpu_liquid_glass(
        &mut self,
        widget_phys_rect: [i32; 4],
        want_live: bool,
        dt: f32,
        mut params: LiquidGlassParams,
    ) -> Option<GpuLiquidFeedback> {
        params.surface_size_px = [self.surface_size.width, self.surface_size.height];
        let has_clean = self
            .liquid_pipeline
            .as_ref()
            .is_some_and(|p| p.has_clean_blur_for_params(&params));
        let frozen_fast_path = params.freeze_blur && has_clean;
        self.liquid_pipeline.as_ref()?;
        if !frozen_fast_path && !self.gpu_lock.is_held_by_current_thread() {
            // Perform WIC wallpaper decoding outside `gpu_lock` so disk I/O never blocks sibling widgets.
            self.gpu_backdrop
                .prepare_wallpaper(&self.d3d_device, widget_phys_rect);
        }
        let _gpu = self.gpu_lock.lock();
        let pipeline = self.liquid_pipeline.as_mut()?;
        let sample = if frozen_fast_path {
            crate::gpu_backdrop::BackdropSample {
                live_srv: None,
                wallpaper_srv: None,
                live_blend: 1.0,
                monitor_rect: params.monitor_rect,
                has_new_frame: false,
                live_generation: self.gpu_backdrop.live_generation(),
                luminance: self.gpu_backdrop.last_luminance().unwrap_or(0.24),
                luma_grid: self.gpu_backdrop.last_luma_grid().unwrap_or([0.24; 16]),
                rgb_grid: self.gpu_backdrop.last_rgb_grid().unwrap_or([[0.24; 3]; 16]),
                live_rotation: DXGI_MODE_ROTATION_IDENTITY,
            }
        } else {
            self.gpu_backdrop.acquire(
                &self.d3d_device,
                &self.d3d_ctx,
                widget_phys_rect,
                want_live,
                dt,
            )
        };
        params.surface_size_px = [self.surface_size.width, self.surface_size.height];
        if !frozen_fast_path {
            params.monitor_rect = sample.monitor_rect;
        }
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
            luma_grid: sample.luma_grid,
            rgb_grid: sample.rgb_grid,
        })
    }

    pub fn poll_gpu_backdrop(&mut self, widget_phys_rect: [i32; 4]) -> bool {
        if self.liquid_pipeline.is_none() {
            return false;
        }
        // 多桌面组件共享纯壁纸捕获时先做无锁序列号+周期短路，避免兄弟组件争抢 gpu_lock
        if self.gpu_backdrop.can_skip_locked_poll() {
            return false;
        }
        let _gpu = self.gpu_lock.lock();
        self.gpu_backdrop
            .poll_live_update(&self.d3d_device, &self.d3d_ctx, widget_phys_rect)
    }

    pub fn release_gpu_backdrop(&mut self) {
        let _gpu = self.gpu_lock.lock();
        self.gpu_backdrop.release_live();
    }

    /// Releases transient offscreen layers, blur targets, idle backdrop resources, and instructs
    /// DXGI (`IDXGIDevice3::Trim`) to purge internal driver scratch memory (only on dedicated
    /// per-process devices; never trims a shared host GPU while sibling widgets are active).
    pub fn trim_gpu_memory(&mut self) {
        let _gpu = self.gpu_lock.lock();
        self.gpu_backdrop.release_idle_resources();
        self.content_layer = None;
        self.content_layer_sig = None;
        if let Some(pipeline) = self.liquid_pipeline.as_mut() {
            pipeline.release_blur_targets();
        }
        if !self.is_shared_gpu {
            if let Ok(dxgi3) = self.d3d_device.cast::<IDXGIDevice3>() {
                unsafe { dxgi3.Trim() };
            }
        }
    }

    /// Lightweight idle trim for visible static widgets: frees offscreen bounce bitmap and
    /// trims DXGI scratch memory without tearing down active live capture.
    pub fn trim_idle_light(&mut self) {
        let _gpu = self.gpu_lock.lock();
        self.content_layer = None;
        self.content_layer_sig = None;
        if !self.is_shared_gpu {
            if let Ok(dxgi3) = self.d3d_device.cast::<IDXGIDevice3>() {
                unsafe { dxgi3.Trim() };
            }
        }
    }

    /// Toggles ClearType subpixel text rendering for opaque panels while keeping grayscale AA
    /// on translucent glass surfaces.
    pub fn set_text_antialias_cleartype(&self, enabled: bool) {
        unsafe {
            self.ctx.SetTextAntialiasMode(if enabled {
                D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE
            } else {
                D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE
            });
        }
    }

    pub fn set_allow_wallpaper_fallback(&mut self, allow: bool) {
        self.gpu_backdrop.set_allow_wallpaper_fallback(allow);
    }

    /// Enables low-latency drag fast-path on `gpu_backdrop` so moving a widget reuses the latest
    /// cached GPU wallpaper texture without blocking on WGC frame waits.
    pub fn set_gpu_backdrop_drag_fast_path(&mut self, active: bool) {
        self.gpu_backdrop.set_drag_fast_path(active);
    }

    pub fn set_passive_backdrop_fps(&mut self, fps: u32) {
        self.gpu_backdrop.set_passive_backdrop_fps(fps);
    }

    pub fn set_wallpaper_suspended(&mut self, suspended: bool) {
        self.gpu_backdrop.set_wallpaper_suspended(suspended);
    }

    pub fn invalidate_ui_cache(&mut self) {
        self.content_layer_sig = None;
    }

    pub fn has_cached_ui_layer(&self, sig: u64) -> bool {
        self.content_layer.is_some() && self.content_layer_sig == Some(sig)
    }

    /// Starts recording crisp 1:1 foreground UI directly into `content_layer` without an extra
    /// `target_bitmap` BeginDraw/EndDraw round trip. Caller finishes with
    /// `finish_ui_cache_record_and_composite(sig)` followed by `present()`.
    pub fn begin_ui_cache_record(&mut self) -> Result<bool> {
        if self.surface_size.width == 0 || self.surface_size.height == 0 {
            return Ok(false);
        }
        self.content_layer_sig = None;
        unsafe {
            if self.content_layer.is_none() {
                let _gpu = self.gpu_lock.lock();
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
            self.adaptive_text.set(None);
            self.opaque_occluders.borrow_mut().clear();
            self.ctx.SetTarget(layer);
            self.ctx.BeginDraw();
            self.ctx.SetTransform(&identity());
            self.ctx.Clear(None);
        }
        Ok(true)
    }

    /// Finishes recording `content_layer`, restores the swapchain target bitmap, and stores `sig`
    /// WITHOUT starting a draw pass on the swapchain (allows caller to render GPU backdrop first
    /// and then blit cached subrects via `draw_cached_ui_subrect`).
    pub fn end_ui_cache_record(&mut self, sig: u64) -> Result<()> {
        unsafe {
            self.ctx.SetTransform(&identity());
            let end_res = {
                let _gpu = self.gpu_lock.lock();
                self.ctx.EndDraw(None, None)
            };
            self.ctx.SetTarget(&self.target_bitmap);
            end_res?;
            self.content_layer_sig = Some(sig);
        }
        Ok(())
    }

    /// Blits a 1:1 sub-rectangle (in logical dp) from the cached `content_layer` onto the active
    /// swapchain draw pass.
    pub fn draw_cached_ui_subrect(&self, rect: Rect) -> bool {
        let Some(layer) = self.content_layer.as_ref() else {
            return false;
        };
        let r = d2rect(rect);
        unsafe {
            self.ctx.DrawBitmap(
                layer,
                Some(&r),
                1.0,
                windows::Win32::Graphics::Direct2D::D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                Some(&r),
                None,
            );
        }
        true
    }

    /// Commits the recorded `content_layer`, caches it under `sig`, and composites it 1:1 over
    /// the swapchain backbuffer (caller calls `present()` afterwards).
    pub fn finish_ui_cache_record_and_composite(&mut self, sig: u64) -> Result<()> {
        unsafe {
            self.ctx.SetTransform(&identity());
            let end_res = {
                let _gpu = self.gpu_lock.lock();
                self.ctx.EndDraw(None, None)
            };
            // Always restore the swapchain target bitmap even if EndDraw returned an error.
            self.ctx.SetTarget(&self.target_bitmap);
            end_res?;
            self.content_layer_sig = Some(sig);
            self.ctx.BeginDraw();
            self.ctx.SetTransform(&identity());
            if let Some(layer) = self.content_layer.as_ref() {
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
                    1.0,
                    windows::Win32::Graphics::Direct2D::D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                    None,
                    None,
                );
            }
        }
        Ok(())
    }

    /// Fast-path composition of an unchanged foreground UI layer over freshly rendered GPU
    /// liquid glass (`begin_over_gpu()` + 1× GPU `DrawBitmap`, zero DirectWrite/D2D re-raster).
    pub fn composite_cached_ui_layer(&self, sig: u64) -> bool {
        if self.content_layer_sig != Some(sig) {
            return false;
        }
        let Some(layer) = self.content_layer.as_ref() else {
            return false;
        };
        self.begin_over_gpu();
        unsafe {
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
                1.0,
                windows::Win32::Graphics::Direct2D::D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                None,
                None,
            );
        }
        true
    }

    pub fn set_backdrop_source_mode(&mut self, mode: crate::gpu_backdrop::BackdropSourceMode) {
        if self.gpu_backdrop.source_mode() == mode {
            return;
        }
        let _gpu = self.gpu_lock.lock();
        self.gpu_backdrop.set_source_mode(mode);
    }

    pub fn is_pure_wallpaper_active(&self) -> bool {
        self.gpu_backdrop.is_pure_wallpaper_active()
    }

    /// Switches rendering to a 1:1 crisp offscreen bitmap so whole-surface elastic bounce can be
    /// composited via GPU high-quality cubic scaling with zero Chinese/English glyph split jitter.
    pub fn begin_content_layer(&mut self) -> Result<bool> {
        if self.surface_size.width == 0 || self.surface_size.height == 0 {
            return Ok(false);
        }
        self.content_layer_sig = None;
        unsafe {
            if self.content_layer.is_none() {
                let _gpu = self.gpu_lock.lock();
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
            {
                let _gpu = self.gpu_lock.lock();
                self.ctx.EndDraw(None, None)?;
            }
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
            {
                let _gpu = self.gpu_lock.lock();
                self.ctx.EndDraw(None, None)?;
            }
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
        let _gpu = self.gpu_lock.lock();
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
        create_notch_path(&self.factory, rect, geom, tilt, filled)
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
        let _gpu = self.gpu_lock.lock();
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
        // Flush-top notches flare outward into concave ear wings beyond `bounds.left`/`bounds.right`.
        // Use the actual path geometry bounds for layer masks so frosted glass, tint, sheen, and
        // inner bevels completely fill both top ear corners across every theme.
        let mask_bounds = path_layer_bounds(fill_path, bounds);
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
                self.mask_bounded(&geometric_mask, mask_bounds, 1.);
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
                    // Omit oversized 128x96dp radial spotlight circle over glass interior to match
                    // the GPU shader's clean rim-only optical sheen.
                    let _ = pointer;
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
                self.mask_bounded(&geometric_mask, mask_bounds, 1.);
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

    /// Begins a hardware opacity + translation/scale layer clipped to `clip`.
    /// Returns the previous D2D transform to pass back to `end_slide_fade_layer`,
    /// or `None` when fully transparent (caller should skip drawing).
    pub fn begin_slide_fade_layer(
        &self,
        clip: Rect,
        dx: f32,
        dy: f32,
        scale: f32,
        opacity: f32,
    ) -> Option<Matrix3x2> {
        let op = opacity.clamp(0.0, 1.0);
        if op <= 0.005 {
            return None;
        }
        let sc = scale.clamp(0.5, 1.5);
        let cx = (clip.left + clip.right) * 0.5;
        let cy = (clip.top + clip.bottom) * 0.5;
        unsafe {
            let layer = D2D1_LAYER_PARAMETERS1 {
                contentBounds: d2rect(clip),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: identity(),
                opacity: op,
                ..Default::default()
            };
            self.ctx.PushLayer(&layer, None);
            let mut prior = Matrix3x2::default();
            self.ctx.GetTransform(&mut prior);
            let moved = Matrix3x2 {
                M11: prior.M11 * sc,
                M12: prior.M12 * sc,
                M21: prior.M21 * sc,
                M22: prior.M22 * sc,
                M31: prior.M31
                    + prior.M11 * (dx + cx * (1.0 - sc))
                    + prior.M21 * (dy + cy * (1.0 - sc)),
                M32: prior.M32
                    + prior.M12 * (dx + cx * (1.0 - sc))
                    + prior.M22 * (dy + cy * (1.0 - sc)),
            };
            self.ctx.SetTransform(&moved);
            Some(prior)
        }
    }

    pub fn end_slide_fade_layer(&self, prior: Matrix3x2) {
        unsafe {
            self.ctx.SetTransform(&prior);
            self.ctx.PopLayer();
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
        let cache_key = [
            rect.top.round() as i32,
            rect.bottom.round() as i32,
            top_px.round() as i32,
            bot_px.round() as i32,
        ];
        // Release the immutable RefCell borrow before mutably updating the 4-slot LRU cache on a miss.
        let cached_brush = self
            .fade_brush_cache
            .borrow()
            .iter()
            .find(|(k, _)| *k == cache_key)
            .map(|(_, b)| b.clone());
        let mask_brush: Option<ID2D1Brush> = if let Some(brush) = cached_brush {
            Some(brush)
        } else {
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
            let built = unsafe {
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
            if let Some(b) = &built {
                let mut cache = self.fade_brush_cache.borrow_mut();
                if cache.len() >= 4 {
                    cache.remove(0);
                }
                cache.push((cache_key, b.clone()));
            }
            built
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

    pub fn draw_geometry(&self, path: &ID2D1Geometry, width: f32, color: D2D1_COLOR_F) {
        unsafe {
            self.brush.SetColor(&color);
            self.ctx.DrawGeometry(path, &self.brush, width, None);
        }
    }

    pub fn mask(&self, path: &ID2D1Geometry, opacity: f32) {
        self.mask_bounded(
            path,
            Rect {
                left: -1e6,
                top: -1e6,
                right: 1e6,
                bottom: 1e6,
            },
            opacity,
        );
    }

    /// Pushes a geometric mask layer restricted to `bounds` so D2D allocates a tight offscreen
    /// render target rather than a full-surface layer.
    pub fn mask_bounded(&self, path: &ID2D1Geometry, bounds: Rect, opacity: f32) {
        unsafe {
            let mut layer = D2D1_LAYER_PARAMETERS1 {
                contentBounds: d2rect(bounds),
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

    pub fn push_anchor_transform_xy(
        &self,
        anchor: (f32, f32),
        offset: (f32, f32),
        scale_x: f32,
        scale_y: f32,
    ) -> Matrix3x2 {
        let mut prior = Matrix3x2::default();
        unsafe { self.ctx.GetTransform(&mut prior) };
        if (scale_x - 1.0).abs() < 0.001
            && (scale_y - 1.0).abs() < 0.001
            && offset.0.abs() < 0.05
            && offset.1.abs() < 0.05
        {
            return prior;
        }
        let local_tx = anchor.0 * (1.0 - scale_x) + offset.0;
        let local_ty = anchor.1 * (1.0 - scale_y) + offset.1;
        let combined = Matrix3x2 {
            M11: prior.M11 * scale_x,
            M12: prior.M12 * scale_x,
            M21: prior.M21 * scale_y,
            M22: prior.M22 * scale_y,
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
                self.mask_bounded(&mask_geom, rect, 1.);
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

        // Crisp 1px Liuli specular rim inset by 0.5dp so the full stroke always stays strictly
        // inside `[0..w, 0..h]` on zero-margin widget HWNDs (no clipped right/bottom edge).
        let outer_stroke = Rect {
            left: rect.left + 0.5,
            top: rect.top + 0.5,
            right: (rect.right - 0.5).max(rect.left + 1.0),
            bottom: (rect.bottom - 0.5).max(rect.top + 1.0),
        };
        self.border(outer_stroke, (radius - 0.5).max(0.), rim_bottom, false);
        let inset = Rect {
            left: rect.left + 0.75,
            top: rect.top + 0.75,
            right: (rect.right - 0.75).max(rect.left + 1.0),
            bottom: (rect.bottom - 0.75).max(rect.top + 1.0),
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
        self.record_opaque_occluder(rect, fill);
        unsafe {
            self.brush.SetColor(&fill);
            self.ctx
                .FillRoundedRectangle(&rounded(rect, radius), &self.brush);
        }
    }

    /// 极轻两层圆角环境微影（用于 Apple 卡片抬升、开关圆钮与分段选中滑块）。
    pub fn soft_shadow_rounded(&self, rect: Rect, radius: f32, offset_y: f32, alpha: f32) {
        if rect.left >= rect.right || rect.top >= rect.bottom || alpha <= 0.002 {
            return;
        }
        let outer = Rect {
            left: rect.left - 0.8,
            top: rect.top + offset_y * 0.65,
            right: rect.right + 0.8,
            bottom: rect.bottom + offset_y * 1.45 + 0.8,
        };
        let inner = Rect {
            left: rect.left,
            top: rect.top + offset_y * 0.5,
            right: rect.right,
            bottom: rect.bottom + offset_y,
        };
        unsafe {
            self.brush.SetColor(&color(0x000000, alpha * 0.45));
            self.ctx
                .FillRoundedRectangle(&rounded(outer, radius + 0.8), &self.brush);
            self.brush.SetColor(&color(0x000000, alpha * 0.65));
            self.ctx
                .FillRoundedRectangle(&rounded(inner, radius), &self.brush);
        }
    }

    /// 裁剪至圆角矩形顶缘的极细内高光，营造 Apple 分组卡片的柔和受光边缘。
    pub fn rounded_top_highlight(&self, rect: Rect, radius: f32, fill: D2D1_COLOR_F) {
        if rect.left >= rect.right || rect.top >= rect.bottom || fill.a <= 0.004 {
            return;
        }
        let inset = Rect {
            left: rect.left + 0.5,
            top: rect.top + 0.5,
            right: (rect.right - 0.5).max(rect.left + 1.0),
            bottom: (rect.bottom - 0.5).max(rect.top + 1.0),
        };
        let clip_bottom = (rect.top + radius.max(4.0) + 1.5).min(rect.bottom);
        unsafe {
            self.ctx.PushAxisAlignedClip(
                &d2rect(Rect {
                    bottom: clip_bottom,
                    ..rect
                }),
                D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            );
            self.brush.SetColor(&fill);
            self.ctx.DrawRoundedRectangle(
                &rounded(inset, (radius - 0.5).max(0.0)),
                &self.brush,
                1.0,
                None,
            );
            self.ctx.PopAxisAlignedClip();
        }
    }

    /// 基于真实 DirectWrite `IDWriteTextLayout` 精确测量单行文本逻辑宽度（零分配哈希缓存，字体切换自动失效）。
    pub fn measure_text_width(&self, text: &str, font: Font) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let mut h: u64 = 0xcbf29ce484222325;
        for &b in text.as_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x100000001b3);
        }
        let key = (font as u8, text.len(), h);
        if let Some(&cached) = self.text_width_cache.borrow().get(&key) {
            return cached;
        }
        let mut stack_units = [0u16; 256];
        let mut heap_units: Vec<u16> = Vec::new();
        let slice: &[u16] = {
            let mut len = 0usize;
            let mut overflowed = false;
            for unit in text.encode_utf16() {
                if len < stack_units.len() {
                    stack_units[len] = unit;
                    len += 1;
                } else {
                    overflowed = true;
                    break;
                }
            }
            if overflowed {
                heap_units.extend(text.encode_utf16());
                &heap_units
            } else {
                &stack_units[..len]
            }
        };
        let measured = unsafe {
            let format = &self.formats[font as usize];
            if let Ok(layout) = self.write.CreateTextLayout(slice, format, 4096.0, 64.0) {
                let mut metrics =
                    windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_METRICS::default();
                if layout.GetMetrics(&mut metrics).is_ok() {
                    metrics.widthIncludingTrailingWhitespace.max(metrics.width)
                } else {
                    text.chars()
                        .map(|c| if c.is_ascii() { 7.5 } else { 13.5 })
                        .sum::<f32>()
                        * self.font_scale
                }
            } else {
                text.chars()
                    .map(|c| if c.is_ascii() { 7.5 } else { 13.5 })
                    .sum::<f32>()
                    * self.font_scale
            }
        };
        let mut cache = self.text_width_cache.borrow_mut();
        if cache.len() >= 512 {
            cache.clear();
        }
        cache.insert(key, measured);
        measured
    }

    fn cached_glow_clip_geom(
        &self,
        bounds: Rect,
        radius: f32,
    ) -> Option<ID2D1RoundedRectangleGeometry> {
        let key = [
            bounds.left.to_bits(),
            bounds.top.to_bits(),
            bounds.right.to_bits(),
            bounds.bottom.to_bits(),
            radius.to_bits(),
        ];
        let mut cache = self.glow_clip_geom.borrow_mut();
        if let Some(pos) = cache.iter().position(|(k, _)| *k == key) {
            let entry = cache.remove(pos);
            let geom = entry.1.clone();
            cache.push(entry);
            return Some(geom);
        }
        let geom = unsafe {
            self.factory
                .CreateRoundedRectangleGeometry(&D2D1_ROUNDED_RECT {
                    rect: d2rect(bounds),
                    radiusX: radius,
                    radiusY: radius,
                })
                .ok()
        }?;
        if cache.len() >= 4 {
            cache.remove(0);
        }
        cache.push((key, geom.clone()));
        Some(geom)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn media_contour_glow(
        &self,
        bounds: Rect,
        rgb: u32,
        peak: f32,
        beat: f32,
        glow_scale: f32,
        light: bool,
    ) {
        let width = bounds.right - bounds.left;
        let height = bounds.bottom - bounds.top;
        if width <= 8. || height <= 8. {
            return;
        }
        let energy = (peak.clamp(0., 1.) * beat.clamp(0., 3.)).clamp(0., 1.8);
        let strength = (0.13 + 0.16 * energy).min(if light { 0.26 } else { 0.36 });
        let mut cached = self.media_contour.borrow_mut();
        if cached.as_ref().is_none_or(|(accent, _)| *accent != rgb) {
            let brush = unsafe {
                gaussian_radial_stops(&self.ctx, rgb).ok().and_then(|s| {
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
            let sc = glow_scale.clamp(0.35, 2.0);
            let pulse = (1.0 + 0.08 * energy.min(1.2)) * sc;
            let cx = bounds.left + width * 0.32;
            let cy = bounds.top + height * 0.48;
            let rx = (width * 0.30 * pulse).max(16.0);
            let ry = (height * 0.38 * pulse).max(12.0);
            let r = (width.min(height) * 0.16).clamp(12.0, 22.0);
            let clip_geom = self.cached_glow_clip_geom(bounds, r);
            unsafe {
                let pushed_layer = if let Some(geom) = clip_geom.as_ref() {
                    let mut params = D2D1_LAYER_PARAMETERS1 {
                        contentBounds: d2rect(bounds),
                        geometricMask: std::mem::ManuallyDrop::new(geom.cast().ok()),
                        maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        maskTransform: identity(),
                        opacity: 1.0,
                        opacityBrush: std::mem::ManuallyDrop::new(None),
                        layerOptions: D2D1_LAYER_OPTIONS1_NONE,
                    };
                    self.ctx.PushLayer(&params, None);
                    std::mem::ManuallyDrop::drop(&mut params.geometricMask);
                    true
                } else {
                    false
                };
                brush.SetCenter(point(cx, cy));
                brush.SetGradientOriginOffset(point(0., -ry * 0.08));
                brush.SetRadiusX(rx);
                brush.SetRadiusY(ry);
                brush.SetOpacity(if light { strength * 0.65 } else { strength });
                self.ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: point(cx, cy),
                        radiusX: rx,
                        radiusY: ry,
                    },
                    brush,
                );
                if pushed_layer {
                    self.ctx.PopLayer();
                }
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

    /// Returns `(primary_rgb, secondary_rgb)` extracted from the current album artwork
    /// for Fluid Ambient Glow and dynamic lyric effects.
    pub fn active_media_palette(&self) -> (u32, u32) {
        let primary = self.album_accent.unwrap_or(0x60A5FA);
        let secondary = self
            .album_secondary_accent
            .unwrap_or_else(|| derive_secondary_rgb(primary));
        (primary, secondary)
    }

    /// Renders a soft, dual-orb flowing Fluid Ambient Glow inside `bounds` derived from
    /// album artwork colors with Gaussian radial falloff and self-contained orb bounds
    /// (zero hard rectangular clipping seams).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_fluid_ambient_glow(
        &self,
        bounds: Rect,
        primary_rgb: u32,
        secondary_rgb: u32,
        phase: f32,
        peak: f32,
        beat: f32,
        glow_scale: f32,
        light: bool,
    ) {
        let width = bounds.right - bounds.left;
        let height = bounds.bottom - bounds.top;
        if width <= 8.0 || height <= 8.0 {
            return;
        }
        let mut cached = self.fluid_glow.borrow_mut();
        if cached
            .as_ref()
            .is_none_or(|(p, s, _, _)| *p != primary_rgb || *s != secondary_rgb)
        {
            let make_brush = |rgb: u32| -> Option<ID2D1RadialGradientBrush> {
                unsafe {
                    let s = gaussian_radial_stops(&self.ctx, rgb).ok()?;
                    self.ctx
                        .CreateRadialGradientBrush(
                            &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                                radiusX: 160.0,
                                radiusY: 110.0,
                                ..Default::default()
                            },
                            None,
                            &s,
                        )
                        .ok()
                }
            };
            *cached = match (make_brush(primary_rgb), make_brush(secondary_rgb)) {
                (Some(b1), Some(b2)) => Some((primary_rgb, secondary_rgb, b1, b2)),
                _ => None,
            };
        }
        if let Some((_, _, b1, b2)) = &*cached {
            let energy = (peak.clamp(0.0, 1.0) * beat.clamp(0.0, 2.5)).clamp(0.0, 1.5);
            let base_alpha = if light { 0.14 } else { 0.21 } + 0.11 * energy;
            let op1 = base_alpha.clamp(0.09, if light { 0.28 } else { 0.36 });
            let op2 = (base_alpha * 0.84).clamp(0.07, if light { 0.22 } else { 0.30 });
            let sc = glow_scale.clamp(0.35, 2.0);
            let breath = (1.0 + 0.08 * energy.min(1.2)) * sc;

            let t1 = phase * 0.55;
            let t2 = phase * 0.43 + 1.9;
            // Allow orbs to grow smoothly across the full 0.35..=2.0 scale range while keeping
            // continuous fluid drift motion; soft rounded-rect mask prevents any hard rectangular cut.
            let cx1 = bounds.left + width * (0.36 + 0.11 * t1.sin());
            let cy1 = bounds.top + height * (0.48 + 0.10 * (t1 * 0.77).cos());
            let rx1 = (width * 0.28 * breath).max(16.0);
            let ry1 = (height * 0.36 * breath).max(10.0);

            let cx2 = bounds.left + width * (0.66 + 0.11 * t2.cos());
            let cy2 = bounds.top + height * (0.52 + 0.10 * (t2 * 0.83).sin());
            let rx2 = (width * 0.26 * breath).max(14.0);
            let ry2 = (height * 0.34 * breath).max(9.0);

            let mask_r = (width.min(height) * 0.16).clamp(12.0, 22.0);
            let clip_geom = self.cached_glow_clip_geom(bounds, mask_r);
            unsafe {
                let pushed_layer = if let Some(geom) = clip_geom.as_ref() {
                    let mut params = D2D1_LAYER_PARAMETERS1 {
                        contentBounds: d2rect(bounds),
                        geometricMask: std::mem::ManuallyDrop::new(geom.cast().ok()),
                        maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        maskTransform: identity(),
                        opacity: 1.0,
                        opacityBrush: std::mem::ManuallyDrop::new(None),
                        layerOptions: D2D1_LAYER_OPTIONS1_NONE,
                    };
                    self.ctx.PushLayer(&params, None);
                    std::mem::ManuallyDrop::drop(&mut params.geometricMask);
                    true
                } else {
                    false
                };
                if rx1 > 2.0 && ry1 > 2.0 {
                    b1.SetCenter(point(cx1, cy1));
                    b1.SetRadiusX(rx1);
                    b1.SetRadiusY(ry1);
                    b1.SetOpacity(op1);
                    self.ctx.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: point(cx1, cy1),
                            radiusX: rx1,
                            radiusY: ry1,
                        },
                        b1,
                    );
                }
                if rx2 > 2.0 && ry2 > 2.0 {
                    b2.SetCenter(point(cx2, cy2));
                    b2.SetRadiusX(rx2);
                    b2.SetRadiusY(ry2);
                    b2.SetOpacity(op2);
                    self.ctx.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: point(cx2, cy2),
                            radiusX: rx2,
                            radiusY: ry2,
                        },
                        b2,
                    );
                }
                if pushed_layer {
                    self.ctx.PopLayer();
                }
            }
        }
    }

    /// Draws a 6-arm crystalline snowflake glyph centered at `(cx, cy)`.
    pub fn draw_snowflake(
        &self,
        cx: f32,
        cy: f32,
        radius: f32,
        angle_rad: f32,
        fill: D2D1_COLOR_F,
    ) {
        if radius <= 0.8 || fill.a <= 0.01 {
            return;
        }
        let stroke_w = (radius * 0.24).clamp(0.75, 1.5);
        unsafe {
            self.brush.SetColor(&fill);
            for arm in 0..3 {
                let a = angle_rad + arm as f32 * (std::f32::consts::PI / 3.0);
                let (s, c) = a.sin_cos();
                let dx = c * radius;
                let dy = s * radius;
                self.ctx.DrawLine(
                    point(cx - dx, cy - dy),
                    point(cx + dx, cy + dy),
                    &self.brush,
                    stroke_w,
                    Some(&self.round_stroke),
                );
            }
            // Soft crystalline core dot
            self.ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: point(cx, cy),
                    radiusX: stroke_w * 0.9,
                    radiusY: stroke_w * 0.9,
                },
                &self.brush,
            );
        }
    }

    /// Draws a delicate notched sakura petal centered at `(cx, cy)` with rotation and 3D tumble scale.
    /// Reuses a cached unit `ID2D1PathGeometry` via matrix transform (zero per-petal COM allocations).
    pub fn draw_sakura_petal(
        &self,
        cx: f32,
        cy: f32,
        size: f32,
        angle_rad: f32,
        flip_scale: f32,
        fill: D2D1_COLOR_F,
    ) {
        if size <= 1.0 || fill.a <= 0.01 {
            return;
        }
        let geom = {
            let mut slot = self.sakura_unit_petal.borrow_mut();
            if slot.is_none() {
                if let Ok(path) = unsafe { self.factory.CreatePathGeometry() } {
                    if let Ok(sink) = unsafe { path.Open() } {
                        unsafe {
                            sink.BeginFigure(point(-1.0, 0.0), D2D1_FIGURE_BEGIN_FILLED);
                            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                                point1: point(-0.35, -1.18),
                                point2: point(0.58, -1.02),
                                point3: point(1.0, -0.24),
                            });
                            sink.AddLine(point(0.72, 0.0));
                            sink.AddLine(point(1.0, 0.24));
                            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                                point1: point(0.58, 1.02),
                                point2: point(-0.35, 1.18),
                                point3: point(-1.0, 0.0),
                            });
                            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                            let _ = sink.Close();
                        }
                        *slot = Some(path);
                    }
                }
            }
            slot.clone()
        };
        let Some(path) = geom else {
            return;
        };
        let sx = size;
        let sy = size * 0.64 * flip_scale.clamp(0.28, 1.0);
        let (sin_a, cos_a) = angle_rad.sin_cos();
        unsafe {
            let mut prior = Matrix3x2::default();
            self.ctx.GetTransform(&mut prior);
            let l11 = sx * cos_a;
            let l12 = sx * sin_a;
            let l21 = -sy * sin_a;
            let l22 = sy * cos_a;
            let combined = Matrix3x2 {
                M11: l11 * prior.M11 + l12 * prior.M21,
                M12: l11 * prior.M12 + l12 * prior.M22,
                M21: l21 * prior.M11 + l22 * prior.M21,
                M22: l21 * prior.M12 + l22 * prior.M22,
                M31: cx * prior.M11 + cy * prior.M21 + prior.M31,
                M32: cx * prior.M12 + cy * prior.M22 + prior.M32,
            };
            self.ctx.SetTransform(&combined);
            self.brush.SetColor(&fill);
            self.ctx.FillGeometry(&path, &self.brush, None);
            self.ctx.SetTransform(&prior);
        }
    }

    /// Measures exact DirectWrite bounding metrics for `text` and each UTF-16 `(start, len)` span
    /// inside `rect` (cached in an 8-slot LRU cache to eliminate per-frame layout churn).
    pub fn measure_lyric_word_spans(
        &self,
        text: &str,
        word_utf16_ranges: &[(u32, u32)],
        rect: Rect,
        font: Font,
        center: bool,
        scale: f32,
    ) -> LyricLineMetrics {
        let max_w = (rect.right - rect.left).max(1.0);
        let max_h = (rect.bottom - rect.top).max(1.0);
        let mut h = 0xcbf2_9ce4_8422_2325_u64;
        let mix = |acc: &mut u64, v: u64| {
            *acc ^= v;
            *acc = acc.wrapping_mul(0x0000_0100_0000_01b3);
        };
        for b in text.as_bytes() {
            mix(&mut h, u64::from(*b));
        }
        mix(&mut h, font as u64);
        mix(&mut h, u64::from(center));
        mix(&mut h, (rect.left * 4.0).round() as i32 as u64);
        mix(&mut h, (rect.top * 4.0).round() as i32 as u64);
        mix(&mut h, (max_w * 4.0).round() as i32 as u64);
        mix(&mut h, (max_h * 4.0).round() as i32 as u64);
        mix(&mut h, (scale * 100.0).round() as i32 as u64);
        mix(&mut h, word_utf16_ranges.len() as u64);
        for &(s, l) in word_utf16_ranges {
            mix(&mut h, (u64::from(s) << 16) ^ u64::from(l));
        }

        {
            let mut cache = self.lyric_metrics_cache.borrow_mut();
            if let Some(pos) = cache.iter().position(|(k, _)| *k == h) {
                let entry = cache.remove(pos);
                let out = entry.1.clone();
                cache.push(entry);
                return out;
            }
        }

        let utf16: Vec<u16> = text.encode_utf16().collect();
        let align = if center {
            DWRITE_TEXT_ALIGNMENT_CENTER
        } else {
            DWRITE_TEXT_ALIGNMENT_LEADING
        };
        let cx = (rect.left + rect.right) * 0.5;
        let cy = (rect.top + rect.bottom) * 0.5;
        let scale_pt = |x: f32, y: f32| (cx + (x - cx) * scale, cy + (y - cy) * scale);

        let eff_scale = scale.max(0.25);
        let layout_w = if eff_scale > 1.01 {
            (max_w / eff_scale).max(1.0)
        } else {
            max_w
        };
        let layout_left = if center {
            cx - layout_w * 0.5
        } else {
            rect.left
        };
        let result = unsafe {
            let format = &self.formats[font as usize];
            let _ = format.SetTextAlignment(align);
            if let Ok(layout) = self.write.CreateTextLayout(&utf16, format, layout_w, max_h) {
                let mut m = DWRITE_TEXT_METRICS::default();
                let _ = layout.GetMetrics(&mut m);
                let raw_left = layout_left + m.left;
                let raw_w = m.widthIncludingTrailingWhitespace.max(m.width);
                let raw_top = rect.top + m.top;
                let (scaled_left, _) = scale_pt(raw_left, raw_top);
                let scaled_w = raw_w * scale;
                let scaled_h = m.height * scale;

                let mut words = Vec::with_capacity(word_utf16_ranges.len());
                let mut hit_buf = [DWRITE_HIT_TEST_METRICS::default(); 4];
                let mut hit_vec: Vec<DWRITE_HIT_TEST_METRICS> = Vec::new();
                for &(start, len) in word_utf16_ranges {
                    if len == 0 {
                        words.push(TextWordMetric {
                            left: scaled_left,
                            top: rect.top,
                            width: 0.0,
                            height: scaled_h,
                        });
                        continue;
                    }
                    let mut actual = 0u32;
                    let res = layout.HitTestTextRange(
                        start,
                        len,
                        0.0,
                        0.0,
                        Some(&mut hit_buf),
                        &mut actual,
                    );
                    let hits_slice: &[DWRITE_HIT_TEST_METRICS] = if res.is_ok() && actual > 0 {
                        &hit_buf[..(actual as usize).min(hit_buf.len())]
                    } else if actual as usize > hit_buf.len() {
                        hit_vec.resize(actual as usize, DWRITE_HIT_TEST_METRICS::default());
                        let mut retry_actual = 0u32;
                        if layout
                            .HitTestTextRange(
                                start,
                                len,
                                0.0,
                                0.0,
                                Some(&mut hit_vec),
                                &mut retry_actual,
                            )
                            .is_ok()
                            && retry_actual > 0
                        {
                            &hit_vec[..(retry_actual as usize).min(hit_vec.len())]
                        } else {
                            &[]
                        }
                    } else {
                        &[]
                    };
                    if !hits_slice.is_empty() {
                        let mut min_x = f32::INFINITY;
                        let mut min_y = f32::INFINITY;
                        let mut max_x = f32::NEG_INFINITY;
                        let mut max_y = f32::NEG_INFINITY;
                        for hm in hits_slice {
                            min_x = min_x.min(layout_left + hm.left);
                            min_y = min_y.min(rect.top + hm.top);
                            max_x = max_x.max(layout_left + hm.left + hm.width);
                            max_y = max_y.max(rect.top + hm.top + hm.height);
                        }
                        let (sx0, sy0) = scale_pt(min_x, min_y);
                        let (sx1, sy1) = scale_pt(max_x, max_y);
                        words.push(TextWordMetric {
                            left: sx0,
                            top: sy0,
                            width: (sx1 - sx0).max(0.0),
                            height: (sy1 - sy0).max(1.0),
                        });
                    } else {
                        words.push(TextWordMetric {
                            left: scaled_left,
                            top: rect.top,
                            width: 0.0,
                            height: scaled_h,
                        });
                    }
                }
                LyricLineMetrics {
                    text_left: scaled_left,
                    text_width: scaled_w,
                    line_height: scaled_h.max(12.0),
                    words,
                }
            } else {
                LyricLineMetrics {
                    text_left: rect.left,
                    text_width: max_w,
                    line_height: max_h,
                    words: Vec::new(),
                }
            }
        };

        let mut cache = self.lyric_metrics_cache.borrow_mut();
        if cache.len() >= 48 {
            cache.remove(0);
        }
        cache.push((h, result.clone()));
        result
    }

    /// Draws soft defocused text (used by BlurFade and Ink diffusion transitions) with minimal
    /// multi-tap offsets reusing the existing crisp DirectWrite path.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_soft_blur_text(
        &self,
        text: &str,
        rect: Rect,
        font: Font,
        fill: D2D1_COLOR_F,
        center: bool,
        scale: f32,
        blur_dp: f32,
        light_bg: bool,
    ) {
        if fill.a <= 0.01 {
            return;
        }
        if blur_dp <= 0.35 {
            self.text_scaled_crisp(text, rect, font, fill, center, scale, light_bg);
            return;
        }
        let spread = blur_dp.clamp(0.4, 5.5);
        // Resolve adaptive RGB once, then draw blur taps via fast halo-free text_raw so
        // glass adaptive halos never turn soft defocused taps into 90%+ opaque double vision.
        let resolved_base = self
            .adaptive_decision_for_rect(rect, fill)
            .map_or(fill, |d| d.fill);
        let ghost = D2D1_COLOR_F {
            a: (fill.a * 0.24).clamp(0.0, 0.30),
            ..resolved_base
        };
        let align = if center {
            DWRITE_TEXT_ALIGNMENT_CENTER
        } else {
            DWRITE_TEXT_ALIGNMENT_LEADING
        };
        let prior_transform = if (scale - 1.0).abs() >= 0.005 {
            let cx = (rect.left + rect.right) * 0.5;
            let cy = (rect.top + rect.bottom) * 0.5;
            Some(self.push_anchor_transform_xy((cx, cy), (0.0, 0.0), scale, scale))
        } else {
            None
        };
        for (dx, dy) in [
            (-spread, 0.0),
            (spread, 0.0),
            (0.0, -spread * 0.72),
            (0.0, spread * 0.72),
        ] {
            let shifted = Rect {
                left: rect.left + dx,
                top: rect.top + dy,
                right: rect.right + dx,
                bottom: rect.bottom + dy,
            };
            self.text_raw(text, shifted, font, ghost, align);
        }
        if let Some(prior) = prior_transform {
            self.restore_transform(&prior);
        }
        let core = D2D1_COLOR_F {
            a: (fill.a * (1.0 - (spread / 10.0)).clamp(0.35, 0.92)).clamp(0.0, 1.0),
            ..fill
        };
        self.text_scaled_crisp(text, rect, font, core, center, scale, light_bg);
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

    fn draw_text_with_decision(
        &self,
        text: &str,
        rect: Rect,
        font: Font,
        decision: AdaptiveInkDecision,
        align: DWRITE_TEXT_ALIGNMENT,
    ) {
        let max_w = rect.right - rect.left;
        let max_h = rect.bottom - rect.top;
        if max_w <= 0.0 || max_h <= 0.0 {
            return;
        }
        let s = decision.halo_strength.clamp(0.0, 1.0);
        let halo_rgb = if decision.halo_dark {
            0x050810
        } else {
            0xFFFFFF
        };

        // O(1) HashMap 缓存 + 精确文本/字体/对齐/尺寸校验，消除 O(N) 搬移与 64-bit 哈希碰撞串字风险
        let w_q = (max_w * 4.0).round() as i32;
        let h_q = (max_h * 4.0).round() as i32;
        let font_id = font as u8;
        let align_id = align.0;
        let layout_key = {
            let mut h = 0xcbf2_9ce4_8422_2325_u64;
            let mix = |acc: &mut u64, v: u64| {
                *acc ^= v;
                *acc = acc.wrapping_mul(0x0000_0100_0000_01b3);
            };
            for b in text.as_bytes() {
                mix(&mut h, u64::from(*b));
            }
            mix(&mut h, u64::from(font_id));
            mix(&mut h, align_id as u64);
            mix(&mut h, w_q as u64);
            mix(&mut h, h_q as u64);
            h
        };
        let tick = self.text_layout_tick.get().wrapping_add(1);
        self.text_layout_tick.set(tick);
        let cached_layout: Option<IDWriteTextLayout> = {
            let mut cache = self.text_layout_cache.borrow_mut();
            cache.get_mut(&layout_key).and_then(|entry| {
                if entry.font == font_id
                    && entry.align == align_id
                    && entry.w_q == w_q
                    && entry.h_q == h_q
                    && entry.text == text
                {
                    entry.tick = tick;
                    Some(entry.layout.clone())
                } else {
                    None
                }
            })
        };
        unsafe {
            let layout = if let Some(hit) = cached_layout {
                hit
            } else {
                let mut stack_units = [0u16; 512];
                let mut heap_units: Vec<u16> = Vec::new();
                let utf16_slice: &[u16] = {
                    let mut len = 0usize;
                    let mut overflowed = false;
                    for unit in text.encode_utf16() {
                        if len < stack_units.len() {
                            stack_units[len] = unit;
                            len += 1;
                        } else {
                            overflowed = true;
                            break;
                        }
                    }
                    if overflowed {
                        heap_units.extend(text.encode_utf16());
                        &heap_units
                    } else {
                        &stack_units[..len]
                    }
                };
                let format = &self.formats[font as usize];
                let _ = format.SetTextAlignment(align);
                let Ok(built) = self
                    .write
                    .CreateTextLayout(utf16_slice, format, max_w, max_h)
                else {
                    self.text_raw(text, rect, font, decision.fill, align);
                    return;
                };
                let mut cache = self.text_layout_cache.borrow_mut();
                if cache.len() >= 512 {
                    let mut ticks: Vec<u64> = cache.values().map(|e| e.tick).collect();
                    let mid = ticks.len() / 2;
                    let (_, cutoff, _) = ticks.select_nth_unstable(mid);
                    let keep_ge = *cutoff;
                    cache.retain(|_, e| e.tick >= keep_ge);
                    if cache.len() >= 512 {
                        cache.clear();
                    }
                }
                cache.insert(
                    layout_key,
                    TextLayoutCacheEntry {
                        font: font_id,
                        align: align_id,
                        w_q,
                        h_q,
                        tick,
                        text: text.to_owned(),
                        layout: built.clone(),
                    },
                );
                built
            };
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
            let draw_pass = |dx: f32, dy: f32, fill: D2D1_COLOR_F| {
                self.brush.SetColor(&fill);
                self.ctx.DrawTextLayout(
                    point(rect.left + dx, rect.top + dy),
                    &layout,
                    &self.brush,
                    options,
                );
            };
            if s > 0.01 {
                if decision.radial_halo {
                    let outer_a = (decision.fill.a * s * 0.32).clamp(0.0, 0.42);
                    let side_a = (decision.fill.a * s * 0.38).clamp(0.0, 0.48);
                    let base_a = (decision.fill.a * s * 0.68).clamp(0.0, 0.82);
                    let outer = color(halo_rgb, outer_a);
                    let side = color(halo_rgb, side_a);
                    let base = color(halo_rgb, base_a);
                    for (dx, dy) in [(-0.85, -0.75), (0.85, -0.75), (-0.85, 0.85), (0.85, 0.85)] {
                        draw_pass(dx, dy, outer);
                    }
                    draw_pass(-0.95, 0.0, side);
                    draw_pass(0.95, 0.0, side);
                    draw_pass(0.0, 1.05, base);
                } else if decision.halo_dark {
                    let upper = color(halo_rgb, (decision.fill.a * s * 0.38).clamp(0.0, 0.28));
                    let lower = color(halo_rgb, (decision.fill.a * s * 1.15).clamp(0.0, 0.70));
                    draw_pass(0.0, -0.35, upper);
                    draw_pass(0.0, 0.90, lower);
                } else {
                    let glow = color(halo_rgb, (decision.fill.a * s * 1.10).clamp(0.0, 0.62));
                    draw_pass(0.0, 0.85, glow);
                }
            }
            draw_pass(0.0, 0.0, decision.fill);
            if let Some(prev) = prev_aa {
                if prev != D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE {
                    self.ctx.SetTextAntialiasMode(prev);
                }
            }
        }
    }

    pub fn text(&self, text: &str, rect: Rect, font: Font, fill: D2D1_COLOR_F, center: bool) {
        let align = if center {
            DWRITE_TEXT_ALIGNMENT_CENTER
        } else {
            DWRITE_TEXT_ALIGNMENT_LEADING
        };
        if let Some(decision) = self.adaptive_decision_for_rect(rect, fill) {
            self.draw_text_with_decision(text, rect, font, decision, align);
        } else {
            self.text_raw(text, rect, font, fill, align);
        }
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
        let align = if center {
            DWRITE_TEXT_ALIGNMENT_CENTER
        } else {
            DWRITE_TEXT_ALIGNMENT_LEADING
        };
        if let Some(decision) = self.adaptive_decision_for_rect(rect, fill) {
            self.draw_text_with_decision(text, rect, font, decision, align);
            return;
        }
        let fallback = AdaptiveInkDecision {
            fill,
            halo_dark: !light_bg,
            halo_strength: 0.52,
            radial_halo: false,
        };
        self.draw_text_with_decision(text, rect, font, fallback, align);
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
        if (scale - 1.0).abs() < 0.005 {
            self.text_crisp(text, rect, font, fill, center, light_bg);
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
        self.text_crisp(text, rect, font, fill, center, light_bg);
        unsafe { self.ctx.SetTransform(&prior) };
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
        if let Some(decision) = self.adaptive_decision_for_rect(rect, fill) {
            self.draw_text_with_decision(
                text,
                rect,
                font,
                decision,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
            );
        } else {
            self.text_raw(text, rect, font, fill, DWRITE_TEXT_ALIGNMENT_TRAILING);
        }
    }
    pub fn text_right_crisp(
        &self,
        text: &str,
        rect: Rect,
        font: Font,
        fill: D2D1_COLOR_F,
        light_bg: bool,
    ) {
        if let Some(decision) = self.adaptive_decision_for_rect(rect, fill) {
            self.draw_text_with_decision(
                text,
                rect,
                font,
                decision,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
            );
            return;
        }
        let fallback = AdaptiveInkDecision {
            fill,
            halo_dark: !light_bg,
            halo_strength: 0.52,
            radial_halo: false,
        };
        self.draw_text_with_decision(text, rect, font, fallback, DWRITE_TEXT_ALIGNMENT_TRAILING);
    }
    fn text_raw(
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
        let mut stack_units = [0u16; 1024];
        let mut heap_units: Vec<u16> = Vec::new();
        let slice: &[u16] = {
            let mut len = 0usize;
            let mut overflowed = false;
            for unit in text.encode_utf16() {
                if len < stack_units.len() {
                    stack_units[len] = unit;
                    len += 1;
                } else {
                    overflowed = true;
                    break;
                }
            }
            if overflowed {
                heap_units.extend(text.encode_utf16());
                &heap_units
            } else {
                &stack_units[..len]
            }
        };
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
                slice,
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
    pub fn icon_cache_generation(&self) -> u64 {
        self.icon_cache_gen
    }

    #[allow(dead_code)]
    pub fn cache_icon_bgra(&mut self, key: String, width: u32, height: u32, bgra: &[u8]) -> bool {
        if width == 0 || height == 0 || bgra.len() < (width * height * 4) as usize {
            return false;
        }
        let _gpu = self.gpu_lock.lock();
        if self.icon_cache.len() >= 256 {
            // Evict the oldest half under `gpu_lock` so D2D bitmap teardown is serialized.
            let mut ticks: Vec<u64> = self.icon_cache.values().map(|(t, _, _)| *t).collect();
            ticks.sort_unstable();
            let cutoff = ticks[ticks.len() / 2];
            self.icon_cache.retain(|_, (t, _, _)| *t > cutoff);
            self.icon_cache_gen = self.icon_cache_gen.wrapping_add(1);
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
            let brush_props = D2D1_BITMAP_BRUSH_PROPERTIES1 {
                extendModeX: D2D1_EXTEND_MODE_CLAMP,
                extendModeY: D2D1_EXTEND_MODE_CLAMP,
                interpolationMode: D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
            };
            let brush = unsafe {
                self.ctx
                    .CreateBitmapBrush(&bitmap, Some(&brush_props), None)
                    .ok()
            };
            self.icon_cache_tick = self.icon_cache_tick.wrapping_add(1);
            self.icon_cache
                .insert(key, (self.icon_cache_tick, bitmap, brush));
            true
        } else {
            false
        }
    }

    #[allow(dead_code)]
    pub fn draw_cached_icon(&self, key: &str, dest: Rect, radius: f32) -> bool {
        let Some((_, bitmap, cached_brush)) = self.icon_cache.get(key) else {
            return false;
        };
        let target = d2rect(dest);
        unsafe {
            if radius > 0.5 {
                let bmp_size = bitmap.GetSize();
                let dest_w = (dest.right - dest.left).max(0.5);
                let dest_h = (dest.bottom - dest.top).max(0.5);
                if bmp_size.width > 0.5 && bmp_size.height > 0.5 {
                    let sx = dest_w / bmp_size.width;
                    let sy = dest_h / bmp_size.height;
                    let mat = Matrix3x2 {
                        M11: sx,
                        M12: 0.0,
                        M21: 0.0,
                        M22: sy,
                        M31: dest.left,
                        M32: dest.top,
                    };
                    if let Some(brush) = cached_brush {
                        brush.SetTransform(&mat);
                        self.ctx.FillRoundedRectangle(&rounded(dest, radius), brush);
                        return true;
                    }
                    let brush_props = D2D1_BITMAP_BRUSH_PROPERTIES1 {
                        extendModeX: D2D1_EXTEND_MODE_CLAMP,
                        extendModeY: D2D1_EXTEND_MODE_CLAMP,
                        interpolationMode: D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                    };
                    let xform = D2D1_BRUSH_PROPERTIES {
                        opacity: 1.0,
                        transform: mat,
                    };
                    if let Ok(brush) =
                        self.ctx
                            .CreateBitmapBrush(bitmap, Some(&brush_props), Some(&xform))
                    {
                        self.ctx
                            .FillRoundedRectangle(&rounded(dest, radius), &brush);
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
        let hash = if bytes.is_empty() {
            0
        } else {
            xz_core::fnv1a_64(bytes)
        };
        self.artwork_hash != hash || self.artwork_len != bytes.len()
    }

    /// Lock-free check for whether `update_artwork_for_track` would actually decode/upload new
    /// cover art. Callers can inspect this while briefly holding `RuntimeState` and only clone
    /// `thumbnail_bytes` on change, then perform the GPU upload after releasing `RuntimeState`.
    pub fn artwork_changed_for_track(
        &self,
        track_sig: &str,
        artwork_hash: u64,
        bytes: &[u8],
    ) -> bool {
        let computed = if artwork_hash != 0 {
            artwork_hash
        } else if bytes.is_empty() {
            0
        } else {
            xz_core::fnv1a_64(bytes)
        };
        self.artwork_track_sig != track_sig
            || self.artwork_hash != computed
            || self.artwork_len != bytes.len()
    }

    /// Strict track-aware artwork update: clears stale artwork immediately on track/session
    /// change even if the new track has empty bytes, preventing cover art mismatch.
    pub fn update_artwork_for_track(&mut self, track_sig: &str, artwork_hash: u64, bytes: &[u8]) {
        let computed = if artwork_hash != 0 {
            artwork_hash
        } else if bytes.is_empty() {
            0
        } else {
            xz_core::fnv1a_64(bytes)
        };
        if self.artwork_track_sig == track_sig
            && self.artwork_hash == computed
            && self.artwork_len == bytes.len()
        {
            return;
        }
        self.artwork_track_sig = track_sig.to_owned();
        self.artwork_hash = computed;
        self.artwork_len = bytes.len();
        if bytes.is_empty() {
            self.artwork = None;
            self.album_accent = None;
            self.album_secondary_accent = None;
            self.ambient = None;
            return;
        }
        let (bitmap, accent, secondary) = self
            .decode(bytes)
            .map(|(b, a, s)| (Some(b), a, s))
            .unwrap_or_default();
        self.artwork = bitmap;
        self.album_secondary_accent = secondary;
        if self.album_accent != accent {
            self.album_accent = accent;
            self.ambient = accent.and_then(|rgb| {
                let _gpu = self.gpu_lock.lock();
                unsafe {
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
                }
            });
        }
    }

    pub fn update_artwork(&mut self, bytes: &[u8]) {
        self.artwork_track_sig.clear();
        let hash = if bytes.is_empty() {
            0
        } else {
            xz_core::fnv1a_64(bytes)
        };
        if self.artwork_hash == hash && self.artwork_len == bytes.len() {
            return;
        }
        self.artwork_hash = hash;
        self.artwork_len = bytes.len();
        if bytes.is_empty() {
            self.artwork = None;
            self.album_accent = None;
            self.album_secondary_accent = None;
            self.ambient = None;
            return;
        }
        let (bitmap, accent, secondary) = self
            .decode(bytes)
            .map(|(b, a, s)| (Some(b), a, s))
            .unwrap_or_default();
        self.artwork = bitmap;
        self.album_secondary_accent = secondary;
        if self.album_accent != accent {
            self.album_accent = accent;
            self.ambient = accent.and_then(|rgb| {
                let _gpu = self.gpu_lock.lock();
                unsafe {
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
                }
            });
        }
    }

    fn decode(&self, bytes: &[u8]) -> Result<(ID2D1Bitmap1, Option<u32>, Option<u32>)> {
        let wic = self
            .wic
            .as_ref()
            .filter(|_| !bytes.is_empty() && bytes.len() <= 8 * 1024 * 1024)
            .ok_or_else(|| Error::from_hresult(E_FAIL))?;
        unsafe {
            let stream = wic.CreateStream()?;
            stream.InitializeFromMemory(bytes)?;
            let decoder = wic
                .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
                .or_else(|_| {
                    let s2 = wic.CreateStream()?;
                    s2.InitializeFromMemory(bytes)?;
                    wic.CreateDecoderFromStream(&s2, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
                })?;
            let frame = decoder.GetFrame(0)?;
            let (mut width, mut height) = (0, 0);
            frame.GetSize(&mut width, &mut height)?;
            if width.max(height) > 8192 || width.min(height) == 0 {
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
            let (accent, secondary) = (|| -> Result<(Option<u32>, Option<u32>)> {
                let scaler = wic.CreateBitmapScaler()?;
                scaler.Initialize(&converter, 16, 16, WICBitmapInterpolationModeFant)?;
                let mut bgra = [0u8; 1024];
                scaler.CopyPixels(std::ptr::null(), 64, &mut bgra)?;
                Ok(dominant_palette(&bgra))
            })()
            .ok()
            .unwrap_or((None, None));
            let _gpu = self.gpu_lock.lock();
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
            Ok((bitmap, accent, secondary))
        }
    }

    /// Renders crisp rounded album art directly over Liquid Glass without any overflowing
    /// radial ambient halo or opaque gray backing patch behind loaded covers.
    pub fn album_clean(&self, rect: Rect, radius: f32, fallback_well: D2D1_COLOR_F) {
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
            self.mask_bounded(&shape, rect, 1.);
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
            self.rounded(rect, radius, fallback_well);
            let (x, y) = ((rect.left + rect.right) / 2., (rect.top + rect.bottom) / 2.);
            let ink = color(0xF4F6FA, 0.92);
            self.line((x - 5., y + 4.), (x - 5., y - 4.), 1.5, ink);
            self.line((x - 5., y - 4.), (x + 4., y - 6.), 1.5, ink);
            self.line((x + 4., y - 6.), (x + 4., y + 2.), 1.5, ink);
            self.rounded(Rect::xywh(x - 9., y + 2., 5., 4.), 2., ink);
            self.rounded(Rect::xywh(x, y, 5., 4.), 2., ink);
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
            self.mask_bounded(&shape, rect, 1.);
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

    /// Crisp macOS 27-inspired custom vector icons for App Launcher built-in shortcuts.
    pub fn draw_launcher_vector_icon(&self, target: &str, rect: Rect, light: bool) -> bool {
        let low = target.trim().to_ascii_lowercase();
        let (cx, cy) = (
            (rect.left + rect.right) * 0.5,
            (rect.top + rect.bottom) * 0.5,
        );
        let s = (rect.right - rect.left).min(rect.bottom - rect.top);
        let r = s * 0.28;
        let white = color(0xFFFFFF, 0.96);
        let draw_tile = |bg_rgb: u32| {
            self.rounded(rect, r, color(bg_rgb, if light { 0.92 } else { 0.88 }));
            self.border_width(
                rect,
                r,
                0.8,
                color(0xFFFFFF, if light { 0.38 } else { 0.20 }),
            );
        };
        if low.contains("explorer") {
            draw_tile(0x2563EB);
            // Folder tab + body
            self.rounded(
                Rect::xywh(cx - s * 0.27, cy - s * 0.20, s * 0.22, s * 0.12),
                2.5,
                color(0xDBEAFE, 0.96),
            );
            self.rounded(
                Rect::xywh(cx - s * 0.27, cy - s * 0.12, s * 0.54, s * 0.34),
                3.5,
                white,
            );
            return true;
        }
        if low.contains("msedge") || low.contains("chrome") || low.contains("http") {
            draw_tile(0x0EA5E9);
            self.stroke_circle(cx, cy, s * 0.25, 2.0, white);
            self.line(
                (cx - s * 0.24, cy),
                (cx + s * 0.24, cy),
                1.4,
                color(0xBAE6FD, 0.92),
            );
            self.line(
                (cx, cy - s * 0.24),
                (cx, cy + s * 0.24),
                1.4,
                color(0xBAE6FD, 0.92),
            );
            return true;
        }
        if low == "wt.exe" || low.contains("powershell") || low.contains("cmd.exe") {
            draw_tile(0x1E293B);
            self.line(
                (cx - s * 0.22, cy - s * 0.13),
                (cx - s * 0.05, cy),
                2.0,
                color(0x38BDF8, 1.0),
            );
            self.line(
                (cx - s * 0.05, cy),
                (cx - s * 0.22, cy + s * 0.13),
                2.0,
                color(0x38BDF8, 1.0),
            );
            self.line(
                (cx + s * 0.02, cy + s * 0.13),
                (cx + s * 0.22, cy + s * 0.13),
                2.0,
                white,
            );
            return true;
        }
        if low.contains("notepad") {
            draw_tile(0xF59E0B);
            self.rounded(
                Rect::xywh(cx - s * 0.21, cy - s * 0.25, s * 0.42, s * 0.50),
                3.0,
                white,
            );
            for dy in [-0.10_f32, 0.0, 0.10] {
                self.line(
                    (cx - s * 0.12, cy + s * dy),
                    (cx + s * 0.12, cy + s * dy),
                    1.5,
                    color(0xD97706, 0.90),
                );
            }
            return true;
        }
        if low.contains("calc") {
            draw_tile(0x10B981);
            self.rounded(
                Rect::xywh(cx - s * 0.20, cy - s * 0.24, s * 0.40, s * 0.13),
                2.0,
                color(0xD1FAE5, 0.96),
            );
            for gx in [-0.13_f32, 0.0, 0.13] {
                for gy in [0.01_f32, 0.15] {
                    self.fill_circle(cx + s * gx, cy + s * gy, s * 0.042, white);
                }
            }
            return true;
        }
        if low.contains("taskmgr") {
            draw_tile(0x6366F1);
            // Heartbeat / telemetry pulse polyline
            self.line(
                (cx - s * 0.27, cy + s * 0.06),
                (cx - s * 0.11, cy + s * 0.06),
                1.9,
                white,
            );
            self.line(
                (cx - s * 0.11, cy + s * 0.06),
                (cx - s * 0.03, cy - s * 0.17),
                1.9,
                white,
            );
            self.line(
                (cx - s * 0.03, cy - s * 0.17),
                (cx + s * 0.08, cy + s * 0.16),
                1.9,
                white,
            );
            self.line(
                (cx + s * 0.08, cy + s * 0.16),
                (cx + s * 0.16, cy - s * 0.02),
                1.9,
                white,
            );
            self.line(
                (cx + s * 0.16, cy - s * 0.02),
                (cx + s * 0.27, cy - s * 0.02),
                1.9,
                white,
            );
            return true;
        }
        if low.starts_with("ms-settings:") {
            draw_tile(0x475569);
            self.stroke_circle(cx, cy, s * 0.14, 2.2, white);
            for i in 0..8 {
                let ang = (i as f32) * std::f32::consts::TAU / 8.0;
                let (sa, ca) = ang.sin_cos();
                self.line(
                    (cx + ca * s * 0.18, cy + sa * s * 0.18),
                    (cx + ca * s * 0.27, cy + sa * s * 0.27),
                    2.0,
                    white,
                );
            }
            return true;
        }
        if low.starts_with("ms-screenclip:") || low.contains("snipping") {
            draw_tile(0xEC4899);
            // Viewfinder corners + center shutter dot
            let d = s * 0.22;
            let arm = s * 0.11;
            for (sx, sy) in [(-1.0_f32, -1.0_f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                self.line(
                    (cx + sx * d, cy + sy * d),
                    (cx + sx * (d - arm), cy + sy * d),
                    1.9,
                    white,
                );
                self.line(
                    (cx + sx * d, cy + sy * d),
                    (cx + sx * d, cy + sy * (d - arm)),
                    1.9,
                    white,
                );
            }
            self.fill_circle(cx, cy, s * 0.06, color(0xFCE7F3, 0.96));
            return true;
        }
        false
    }

    /// Refined brand vector icons for Notification Center cards (fallback when native exe icon
    /// is still loading or unavailable).
    pub fn draw_notif_brand_icon(
        &self,
        app_name: &str,
        raw_source: &str,
        from_phone_link: bool,
        rect: Rect,
    ) {
        let low = format!("{app_name} {raw_source}").to_ascii_lowercase();
        let s = (rect.right - rect.left).min(rect.bottom - rect.top);
        let (cx, cy) = (
            (rect.left + rect.right) * 0.5,
            (rect.top + rect.bottom) * 0.5,
        );
        let r = s * 0.29;
        let white = color(0xFFFFFF, 0.97);

        if low.contains("wechat") || low.contains("weixin") || low.contains("微信") {
            // WeChat iconic dual chat bubbles
            self.rounded(rect, r, color(0x07C160, 0.96));
            self.border_width(rect, r, 0.8, color(0xFFFFFF, 0.24));
            let b1 = Rect::xywh(cx - s * 0.29, cy - s * 0.21, s * 0.38, s * 0.28);
            self.rounded(b1, s * 0.13, white);
            self.fill_circle(
                b1.left + s * 0.13,
                b1.top + s * 0.13,
                s * 0.032,
                color(0x07C160, 1.0),
            );
            self.fill_circle(
                b1.left + s * 0.25,
                b1.top + s * 0.13,
                s * 0.032,
                color(0x07C160, 1.0),
            );
            let b2 = Rect::xywh(cx - s * 0.06, cy - s * 0.04, s * 0.34, s * 0.25);
            self.rounded(b2, s * 0.12, color(0xDCFCE7, 0.98));
            self.fill_circle(
                b2.left + s * 0.11,
                b2.top + s * 0.12,
                s * 0.028,
                color(0x07C160, 1.0),
            );
            self.fill_circle(
                b2.left + s * 0.23,
                b2.top + s * 0.12,
                s * 0.028,
                color(0x07C160, 1.0),
            );
        } else if low.contains("qq") {
            // QQ penguin silhouette with iconic red scarf
            self.rounded(rect, r, color(0x12B7F5, 0.96));
            self.border_width(rect, r, 0.8, color(0xFFFFFF, 0.26));
            self.fill_circle(cx, cy - s * 0.11, s * 0.16, color(0x0F172A, 0.95));
            self.rounded(
                Rect::xywh(cx - s * 0.18, cy - s * 0.04, s * 0.36, s * 0.28),
                s * 0.16,
                white,
            );
            // Red scarf
            self.rounded(
                Rect::xywh(cx - s * 0.17, cy - s * 0.02, s * 0.34, s * 0.08),
                3.0,
                color(0xEF4444, 0.98),
            );
            // Eyes
            self.fill_circle(cx - s * 0.06, cy - s * 0.13, s * 0.032, white);
            self.fill_circle(cx + s * 0.06, cy - s * 0.13, s * 0.032, white);
            // Beak
            self.rounded(
                Rect::xywh(cx - s * 0.07, cy - s * 0.08, s * 0.14, s * 0.055),
                2.5,
                color(0xF59E0B, 1.0),
            );
        } else if low.contains("telegram") {
            self.rounded(rect, r, color(0x229ED9, 0.96));
            self.line(
                (cx - s * 0.23, cy + s * 0.02),
                (cx + s * 0.22, cy - s * 0.18),
                2.2,
                white,
            );
            self.line(
                (cx + s * 0.22, cy - s * 0.18),
                (cx + s * 0.10, cy + s * 0.20),
                2.2,
                white,
            );
            self.line(
                (cx + s * 0.10, cy + s * 0.20),
                (cx - s * 0.04, cy + s * 0.07),
                2.0,
                white,
            );
        } else if low.contains("dingtalk") || low.contains("钉钉") {
            self.rounded(rect, r, color(0x0089FF, 0.96));
            self.line(
                (cx - s * 0.18, cy - s * 0.14),
                (cx + s * 0.20, cy - s * 0.02),
                2.4,
                white,
            );
            self.line(
                (cx - s * 0.14, cy + s * 0.02),
                (cx + s * 0.16, cy + s * 0.02),
                2.1,
                white,
            );
            self.line(
                (cx - s * 0.02, cy + s * 0.02),
                (cx - s * 0.12, cy + s * 0.20),
                2.1,
                white,
            );
        } else if low.contains("feishu") || low.contains("lark") || low.contains("飞书") {
            self.rounded(rect, r, color(0x00D6B9, 0.96));
            self.rounded(
                Rect::xywh(cx - s * 0.20, cy - s * 0.18, s * 0.36, s * 0.20),
                6.0,
                white,
            );
            self.rounded(
                Rect::xywh(cx - s * 0.10, cy - s * 0.02, s * 0.30, s * 0.18),
                6.0,
                color(0x2563EB, 0.92),
            );
        } else if low.contains("mail")
            || low.contains("outlook")
            || low.contains("imap")
            || low.contains("邮件")
        {
            self.rounded(rect, r, color(0x2563EB, 0.96));
            let env = Rect::xywh(cx - s * 0.26, cy - s * 0.17, s * 0.52, s * 0.34);
            self.rounded(env, 4.0, white);
            self.line(
                (env.left + 3.0, env.top + 3.0),
                (cx, cy + 2.0),
                1.7,
                color(0x2563EB, 0.95),
            );
            self.line(
                (env.right - 3.0, env.top + 3.0),
                (cx, cy + 2.0),
                1.7,
                color(0x2563EB, 0.95),
            );
        } else if low.contains("sms") || low.contains("短信") {
            self.rounded(rect, r, color(0x10B981, 0.96));
            let b = Rect::xywh(cx - s * 0.25, cy - s * 0.19, s * 0.50, s * 0.34);
            self.rounded(b, 8.0, white);
            for dx in [-0.11_f32, 0.0, 0.11] {
                self.fill_circle(cx + s * dx, cy - s * 0.02, s * 0.036, color(0x10B981, 1.0));
            }
        } else if from_phone_link || low.contains("phone") || low.contains("yourphone") {
            self.rounded(rect, r, color(0x3B82F6, 0.96));
            let ph = Rect::xywh(cx - s * 0.16, cy - s * 0.25, s * 0.32, s * 0.50);
            self.rounded(ph, 5.0, white);
            self.rounded(
                Rect::xywh(
                    ph.left + 2.5,
                    ph.top + 4.0,
                    (ph.right - ph.left) - 5.0,
                    (ph.bottom - ph.top) - 10.0,
                ),
                2.5,
                color(0x1D4ED8, 0.92),
            );
            self.fill_circle(cx, ph.bottom - 3.0, 1.4, color(0x1D4ED8, 0.92));
        } else {
            // Crisp bell glyph
            self.rounded(rect, r, color(0x6366F1, 0.95));
            self.rounded(
                Rect::xywh(cx - s * 0.17, cy - s * 0.20, s * 0.34, s * 0.30),
                s * 0.14,
                white,
            );
            self.rounded(
                Rect::xywh(cx - s * 0.23, cy + s * 0.06, s * 0.46, s * 0.07),
                3.0,
                white,
            );
            self.fill_circle(cx, cy + s * 0.18, s * 0.055, color(0xE0E7FF, 0.96));
        }

        if from_phone_link && !low.contains("phone") && !low.contains("yourphone") {
            let sub_r = Rect::xywh(rect.right - 13.0, rect.bottom - 13.0, 15.0, 15.0);
            self.rounded(sub_r, 5.0, color(0x0F172A, 0.94));
            self.border_width(sub_r, 5.0, 0.8, color(0xFFFFFF, 0.45));
            self.rounded(
                Rect::xywh(sub_r.left + 4.5, sub_r.top + 2.5, 6.0, 10.0),
                1.5,
                color(0x60A5FA, 1.0),
            );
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

pub(crate) fn gaussian_radial_stops(
    ctx: &ID2D1DeviceContext,
    rgb: u32,
) -> Result<ID2D1GradientStopCollection> {
    unsafe {
        ID2D1RenderTarget::CreateGradientStopCollection(
            ctx,
            &[
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: color(rgb, 1.0),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.26,
                    color: color(rgb, 0.62),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.54,
                    color: color(rgb, 0.22),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.80,
                    color: color(rgb, 0.04),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: color(rgb, 0.0),
                },
            ],
            D2D1_GAMMA_2_2,
            D2D1_EXTEND_MODE_CLAMP,
        )
    }
}

/// Fits a radial glow ellipse strictly inside `bounds` so its outer perimeter reaches
/// `alpha = 0` before touching any edge, eliminating harsh rectangular clipping lines.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn fit_soft_orb(
    bounds: Rect,
    desired_cx: f32,
    desired_cy: f32,
    desired_rx: f32,
    desired_ry: f32,
) -> (f32, f32, f32, f32) {
    let w = (bounds.right - bounds.left).max(0.0);
    let h = (bounds.bottom - bounds.top).max(0.0);
    if w <= 2.0 || h <= 2.0 {
        return (bounds.left, bounds.top, 0.0, 0.0);
    }
    let rx = desired_rx.clamp(0.0, w * 0.5);
    let ry = desired_ry.clamp(0.0, h * 0.5);
    let cx = desired_cx.clamp(bounds.left + rx, bounds.right - rx);
    let cy = desired_cy.clamp(bounds.top + ry, bounds.bottom - ry);
    (cx, cy, rx, ry)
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

fn derive_secondary_rgb(primary: u32) -> u32 {
    let r = ((primary >> 16) & 0xFF) as f32 / 255.0;
    let g = ((primary >> 8) & 0xFF) as f32 / 255.0;
    let b = (primary & 0xFF) as f32 / 255.0;
    // Gentle analogous hue shift (+~48 deg via RGB channel rotation + subtle lift).
    let nr = (r * 0.62 + b * 0.38 + 0.06).clamp(0.0, 1.0);
    let ng = (g * 0.66 + r * 0.34 + 0.05).clamp(0.0, 1.0);
    let nb = (b * 0.62 + g * 0.38 + 0.08).clamp(0.0, 1.0);
    (((nr * 255.0).round() as u32) << 16)
        | (((ng * 255.0).round() as u32) << 8)
        | ((nb * 255.0).round() as u32)
}

fn dominant_palette(pixels: &[u8]) -> (Option<u32>, Option<u32>) {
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
    let mut candidates: Vec<(u64, u32, [i32; 3])> = bins
        .into_iter()
        .filter(|bin| bin[0] > 0)
        .map(|[n, r, g, b]| {
            let rr = (r / n) as i32;
            let gg = (g / n) as i32;
            let bb = (b / n) as i32;
            let chroma = rr.max(gg).max(bb) - rr.min(gg).min(bb);
            let luma = (299 * rr + 587 * gg + 114 * bb) / 1000;
            // Gently prefer vivid non-extreme buckets while respecting high pixel frequency.
            let vivid_bonus = if (28..=232).contains(&luma) {
                100 + (chroma as u64) * 2
            } else {
                55
            };
            let score = u64::from(n) * vivid_bonus;
            let rgb = ((rr as u32) << 16) | ((gg as u32) << 8) | (bb as u32);
            (score, rgb, [rr, gg, bb])
        })
        .collect();
    if candidates.is_empty() {
        return (None, None);
    }
    candidates.sort_by_key(|a| std::cmp::Reverse(a.0));
    let (_, primary, p_rgb) = candidates[0];
    let secondary = candidates
        .iter()
        .skip(1)
        .find(|(_, _, c_rgb)| {
            let dr = c_rgb[0] - p_rgb[0];
            let dg = c_rgb[1] - p_rgb[1];
            let db = c_rgb[2] - p_rgb[2];
            dr * dr + dg * dg + db * db >= 52 * 52
        })
        .map(|(_, rgb, _)| *rgb)
        .or_else(|| Some(derive_secondary_rgb(primary)));
    (Some(primary), secondary)
}

#[cfg(test)]
#[test]
fn gpu_lock_serializes_threads_without_deadlock() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let lock = GpuLock::new();
    let active = Arc::new(AtomicUsize::new(0));
    let overlap_seen = Arc::new(AtomicUsize::new(0));
    let mut workers = Vec::new();
    for _ in 0..4 {
        let lock = lock.clone();
        let active = active.clone();
        let overlap_seen = overlap_seen.clone();
        workers.push(std::thread::spawn(move || {
            for _ in 0..64 {
                let _guard = lock.lock();
                if active.fetch_add(1, Ordering::SeqCst) != 0 {
                    overlap_seen.fetch_add(1, Ordering::SeqCst);
                }
                std::thread::yield_now();
                active.fetch_sub(1, Ordering::SeqCst);
            }
        }));
    }
    for worker in workers {
        worker.join().expect("worker should not panic");
    }
    assert_eq!(overlap_seen.load(Ordering::SeqCst), 0);
}

#[cfg(test)]
#[test]
fn content_layer_click_bounce_cycle_never_deadlocks() -> Result<()> {
    use std::sync::mpsc;
    use std::time::Duration;
    use windows::Win32::{
        Foundation::{HINSTANCE, LPARAM, LRESULT, WPARAM},
        System::{
            Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED},
            LibraryLoader::GetModuleHandleW,
        },
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, WNDCLASSW,
            WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_POPUP,
        },
    };

    unsafe extern "system" fn test_wndproc(
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> LRESULT {
        unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
    }

    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let res = (|| -> Result<()> {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            let inst = HINSTANCE(unsafe { GetModuleHandleW(None)? }.0);
            let cls = w!("XzIsland.Test.ContentLayerCycle");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(test_wndproc),
                hInstance: inst,
                lpszClassName: cls,
                ..Default::default()
            };
            unsafe {
                let _ = RegisterClassW(&wc);
            }
            let hwnd = unsafe {
                CreateWindowExW(
                    WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW,
                    cls,
                    w!("XzIsland ContentLayer Test"),
                    WS_POPUP,
                    0,
                    0,
                    160,
                    96,
                    None,
                    None,
                    inst,
                    None,
                )?
            };
            // Exercise both standalone Graphics and SharedGpuCore Graphics through a full
            // click-bounce offscreen content_layer frame cycle (begin -> begin_content_layer ->
            // composite_content_layer -> present).
            {
                let mut g = Graphics::new(
                    hwnd,
                    160,
                    96,
                    96,
                    GpuPreference::Auto,
                    1.0,
                    false,
                    FontPreset::ModernMix,
                    "",
                )?;
                g.begin();
                assert!(g.begin_content_layer()?);
                g.rounded(
                    Rect::xywh(8.0, 8.0, 120.0, 48.0),
                    12.0,
                    color(0x3B82F6, 0.9),
                );
                g.composite_content_layer(None, (80.0, 48.0), 0.985, 1.0)?;
                g.present()?;
            }
            {
                let core = SharedGpuCore::new(GpuPreference::Auto)?;
                let mut g = Graphics::new_shared(
                    &core,
                    hwnd,
                    160,
                    96,
                    96,
                    1.0,
                    false,
                    FontPreset::ModernMix,
                    "",
                )?;
                g.begin();
                assert!(g.begin_content_layer()?);
                g.rounded(
                    Rect::xywh(8.0, 8.0, 120.0, 48.0),
                    12.0,
                    color(0x22C55E, 0.9),
                );
                g.composite_content_layer(None, (80.0, 48.0), 0.985, 1.0)?;
                g.present()?;
            }
            unsafe {
                let _ = DestroyWindow(hwnd);
                CoUninitialize();
            }
            Ok(())
        })();
        let _ = tx.send(res);
    });
    rx.recv_timeout(Duration::from_secs(10))
        .expect("begin_content_layer click-bounce cycle timed out (deadlock regression)")
}

fn create_notch_path(
    factory: &ID2D1Factory,
    rect: Rect,
    geom: &NotchGeometry,
    tilt: f32,
    filled: bool,
) -> Result<ID2D1PathGeometry> {
    let (left_top, right_top, eh, corner, ch) = radii(rect, geom, tilt);
    let flush = flush_notch(rect, geom);
    let (l, r, t, b) = (rect.left, rect.right, rect.top, rect.bottom);
    unsafe {
        let path = factory.CreatePathGeometry()?;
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

/// Computes the exact D2D layer `contentBounds` covering `path` (including concave top ear wings
/// that extend outside the nominal notch `bounds`), padded slightly for anti-aliased edges.
fn path_layer_bounds(path: &ID2D1PathGeometry, fallback: Rect) -> Rect {
    const PAD: f32 = 1.5;
    unsafe { path.GetBounds(None) }
        .ok()
        .filter(|b| {
            b.left.is_finite()
                && b.top.is_finite()
                && b.right.is_finite()
                && b.bottom.is_finite()
                && b.right > b.left
                && b.bottom > b.top
        })
        .map(|b| Rect {
            left: b.left.min(fallback.left) - PAD,
            top: b.top.min(fallback.top) - PAD,
            right: b.right.max(fallback.right) + PAD,
            bottom: b.bottom.max(fallback.bottom) + PAD,
        })
        .unwrap_or(Rect {
            left: fallback.left - 32.0,
            top: fallback.top - 2.0,
            right: fallback.right + 32.0,
            bottom: fallback.bottom + 2.0,
        })
}

#[cfg(test)]
#[test]
fn flush_notch_layer_bounds_include_both_concave_ear_wings() -> Result<()> {
    let factory: ID2D1Factory =
        unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
    let rect = Rect::xywh(30.0, 0.0, 420.0, 140.0);
    let geom = NotchGeometry {
        width: 420.0,
        height: 140.0,
        ear_radius: 14.0,
        bottom_radius: 24.0,
        top_radius: 0.0,
        top_offset: 0.0,
        detach: 0.0,
    };
    let fill_path = create_notch_path(&factory, rect, &geom, 0.0, true)?;
    let layer_bounds = path_layer_bounds(&fill_path, rect);
    assert!(
        layer_bounds.left <= rect.left - geom.ear_radius,
        "left ear wing clipped: layer_bounds={layer_bounds:?}, rect={rect:?}"
    );
    assert!(
        layer_bounds.right >= rect.right + geom.ear_radius,
        "right ear wing clipped: layer_bounds={layer_bounds:?}, rect={rect:?}"
    );
    assert!(
        layer_bounds.top <= -1.5,
        "top seam overlap clipped: layer_bounds={layer_bounds:?}"
    );
    Ok(())
}

#[cfg(test)]
#[test]
fn spatial_adaptive_text_resolves_mixed_wallpaper_boundary_accents_and_opaque_occluders() {
    // Simulated desktop wallpaper matching Figure 1:
    // col 0 (left) = pitch-black sky (0.04), cols 1..2 (center) = blazing-white anime hair (0.86),
    // col 3 (right) = dark magenta (0.15).
    let grid = [
        0.04, 0.84, 0.88, 0.15, 0.04, 0.86, 0.90, 0.15, 0.05, 0.84, 0.86, 0.16, 0.05, 0.82, 0.84,
        0.16,
    ];
    let bounds = Rect::xywh(0.0, 0.0, 600.0, 260.0);
    let ctx = AdaptiveTextContext::new(bounds, grid, false);

    // 1. Left tab ("主页") sitting over pitch-black sky -> stays crisp ice-white.
    let left_local = sample_rect_local_luma(&ctx, Rect::xywh(16.0, 12.0, 80.0, 28.0), &[]).unwrap();
    let left_dec = resolve_adaptive_ink(color(0xF4F7FC, 0.96), left_local, false);
    assert!(left_dec.fill.r > 0.90 && left_dec.halo_dark && !left_dec.radial_halo);

    // 2. Center clock ("19:xx" / "12月14日") sitting squarely on blazing-white anime hair
    //    -> automatically flips to deep slate ink (#0F172A) + white optical halo!
    let center_local =
        sample_rect_local_luma(&ctx, Rect::xywh(240.0, 80.0, 140.0, 70.0), &[]).unwrap();
    let center_dec = resolve_adaptive_ink(color(0xF4F7FC, 0.96), center_local, false);
    assert!(
        center_dec.fill.r < 0.15 && center_dec.fill.g < 0.15 && !center_dec.halo_dark,
        "text over bright center hair must flip to deep slate ink, got {:?}",
        center_dec.fill
    );

    // 3. Right column ("快捷速记") sitting over dark magenta -> stays crisp ice-white.
    let right_local =
        sample_rect_local_luma(&ctx, Rect::xywh(500.0, 60.0, 88.0, 28.0), &[]).unwrap();
    let right_dec = resolve_adaptive_ink(color(0xF4F7FC, 0.96), right_local, false);
    assert!(right_dec.fill.r > 0.90 && right_dec.halo_dark);

    // 4. Long song title crossing pitch-black left into blazing-white center
    //    -> engages 5-tap cinema-grade radial optical halo so both ends stay sharp.
    let spanning_local =
        sample_rect_local_luma(&ctx, Rect::xywh(20.0, 120.0, 260.0, 24.0), &[]).unwrap();
    let spanning_dec = resolve_adaptive_ink(color(0xF4F7FC, 0.96), spanning_local, false);
    assert!(
        spanning_dec.radial_halo && spanning_dec.halo_strength >= 0.50,
        "boundary-crossing text must activate 5-tap radial halo: {spanning_dec:?}"
    );

    // 5. Bright semantic accent (#60A5FA) sitting on bright white hair -> deepens for readability.
    let accent_dec = resolve_adaptive_ink(color(0x60A5FA, 1.0), center_local, false);
    assert!(
        color_luma(accent_dec.fill) < color_luma(color(0x60A5FA, 1.0)) * 0.72,
        "bright accent over white backdrop must deepen lightness: {:?}",
        accent_dec.fill
    );

    // 6. White label inside an opaque solid blue calendar circle (#3B82F6) or dark tooltip
    //    (#232631) over pure white wallpaper -> occluder shields it (returns None) so caller's
    //    exact white ink is preserved untouched!
    let white_ctx = AdaptiveTextContext::new(bounds, [0.96; 16], true);
    let blue_circle = Rect::xywh(280.0, 100.0, 28.0, 28.0);
    let occluders = [(blue_circle, color_luma(color(0x3B82F6, 1.0)), 1.0)];
    assert!(
        sample_rect_local_luma(&white_ctx, blue_circle, &occluders).is_none(),
        "opaque solid badge/circle must bypass wallpaper adaptive inversion"
    );
}

#[cfg(test)]
#[test]
fn chromatic_and_tint_aware_adaptive_text_prevents_hue_clash_and_pastel_washout() {
    let bounds = Rect::xywh(0.0, 0.0, 400.0, 200.0);
    let rect = Rect::xywh(40.0, 40.0, 180.0, 28.0);

    // 1. Pastel sky-blue / warm-yellow backdrops (sRGB luma ~0.55..0.90, WCAG L_rel >> 0.18)
    //    must immediately switch monochrome white text to deep ink instead of faint white.
    for pastel_rgb in [[0.45, 0.82, 1.0], [1.0, 0.93, 0.35], [1.0, 0.72, 0.82]] {
        let l = 0.2126 * pastel_rgb[0] + 0.7152 * pastel_rgb[1] + 0.0722 * pastel_rgb[2];
        let ctx = AdaptiveTextContext::new(bounds, [l; 16], false)
            .with_rgb_and_tint([pastel_rgb; 16], [0.0; 4]);
        let local = sample_rect_local_luma(&ctx, rect, &[]).unwrap();
        let dec = resolve_adaptive_ink(color(0xFFFFFF, 0.96), local, false);
        assert!(
            dec.fill.r < 0.16 && dec.fill.g < 0.16 && !dec.halo_dark,
            "pastel backdrop {pastel_rgb:?} must switch white text to deep ink, got {:?}",
            dec.fill
        );
    }

    // 2. Saturated blue accent text (#3B82F6) over a matching saturated blue backdrop must
    //    resolve chromatic clash with high-contrast lightening/darkening + 7-tap radial halo.
    let blue_bg = [0.14, 0.44, 0.95];
    let blue_l = 0.2126 * blue_bg[0] + 0.7152 * blue_bg[1] + 0.0722 * blue_bg[2];
    let blue_ctx = AdaptiveTextContext::new(bounds, [blue_l; 16], false)
        .with_rgb_and_tint([blue_bg; 16], [0.0; 4]);
    let blue_local = sample_rect_local_luma(&blue_ctx, rect, &[]).unwrap();
    let blue_dec = resolve_adaptive_ink(color(0x3B82F6, 1.0), blue_local, false);
    assert!(
        blue_dec.radial_halo && blue_dec.halo_strength >= 0.65,
        "same-hue blue-on-blue must activate strong radial halo: {blue_dec:?}"
    );
    let blue_dist =
        redmean_color_distance([blue_dec.fill.r, blue_dec.fill.g, blue_dec.fill.b], blue_bg);
    assert!(
        blue_dist > 0.75,
        "resolved ink must separate perceptually from blue backdrop (dist={blue_dist:.3})"
    );

    // 3. Saturated green accent (#22C55E) over a green backdrop must deepen cleanly & stay legible.
    let green_bg = [0.12, 0.74, 0.30];
    let green_l = 0.2126 * green_bg[0] + 0.7152 * green_bg[1] + 0.0722 * green_bg[2];
    let green_ctx = AdaptiveTextContext::new(bounds, [green_l; 16], false)
        .with_rgb_and_tint([green_bg; 16], [0.0; 4]);
    let green_local = sample_rect_local_luma(&green_ctx, rect, &[]).unwrap();
    let green_dec = resolve_adaptive_ink(color(0x22C55E, 1.0), green_local, false);
    assert!(
        wcag_contrast(
            relative_luma_srgb([green_dec.fill.r, green_dec.fill.g, green_dec.fill.b]),
            green_local.mean_rel
        ) >= 4.5,
        "green-on-green ink must reach WCAG AA contrast: {green_dec:?}"
    );

    // 4. High-opacity dark glass tint (85% dark slate, max user opacity) over a pure-white webpage
    //    lowers the composited linear surface luminance below the WCAG black/white crossover
    //    (~0.179), keeping text crisp ice-white instead of inverting against the hidden white page.
    let dark_tint_ctx = AdaptiveTextContext::new(bounds, [0.98; 16], true)
        .with_rgb_and_tint([[0.98; 3]; 16], [0.04, 0.06, 0.10, 0.85]);
    let dark_tint_local = sample_rect_local_luma(&dark_tint_ctx, rect, &[]).unwrap();
    assert!(
        dark_tint_local.mean_rel < 0.175,
        "composited dark glass tint must lower perceived surface luminance below 0.179: {}",
        dark_tint_local.mean_rel
    );
    let tint_dec = resolve_adaptive_ink(color(0xFFFFFF, 0.96), dark_tint_local, true);
    assert!(
        tint_dec.fill.r > 0.90 && tint_dec.halo_dark,
        "opaque dark glass over white page must preserve white text, got {:?}",
        tint_dec.fill
    );
}

#[cfg(test)]
#[test]
fn gpu_frame_lock_allows_nested_locks_and_serializes_threads() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    let lock = GpuLock::new();
    {
        let _frame = lock.lock_frame();
        assert!(lock.is_held_by_current_thread());
        // Nested lock() inside an active frame lock must succeed without debug_assert panic.
        let _inner1 = lock.lock();
        let _inner2 = lock.lock();
    }
    assert!(!lock.is_held_by_current_thread());

    let in_cs = Arc::new(AtomicUsize::new(0));
    let max_seen = Arc::new(AtomicUsize::new(0));
    let mut handles = Vec::new();
    for _ in 0..4 {
        let l = lock.clone();
        let cur = in_cs.clone();
        let peak = max_seen.clone();
        handles.push(std::thread::spawn(move || {
            for _ in 0..80 {
                let _frame = l.lock_frame();
                let now = cur.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(now, Ordering::SeqCst);
                let _inner = l.lock();
                std::thread::yield_now();
                drop(_inner);
                cur.fetch_sub(1, Ordering::SeqCst);
            }
        }));
    }
    for h in handles {
        h.join().expect("worker thread panicked");
    }
    assert_eq!(max_seen.load(Ordering::SeqCst), 1);
}

#[cfg(test)]
#[test]
fn shared_gpu_core_multithreaded_concurrent_frames_do_not_corrupt_or_fail() -> Result<()> {
    use std::sync::{Arc, Barrier};
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_POPUP,
    };

    let core = Arc::new(SharedGpuCore::new(GpuPreference::Auto)?);
    let barrier = Arc::new(Barrier::new(4));
    let mut handles = Vec::new();

    for tid in 0..4u32 {
        let core_c = core.clone();
        let bar = barrier.clone();
        handles.push(std::thread::spawn(move || -> Result<()> {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            }
            let instance = unsafe { GetModuleHandleW(None)? };
            let hwnd = unsafe {
                CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP,
                    w!("STATIC"),
                    w!("XzIslandMtFrameTest"),
                    WS_POPUP,
                    0,
                    0,
                    220,
                    140,
                    None,
                    None,
                    instance,
                    None,
                )?
            };
            let mut g = Graphics::new_shared(
                &core_c,
                hwnd,
                220,
                140,
                96,
                1.0,
                false,
                FontPreset::ModernMix,
                "",
            )?;
            bar.wait();
            let rect = [tid as i32 * 40, 20, tid as i32 * 40 + 220, 160];
            for step in 0..24u32 {
                g.prepare_gpu_wallpaper(rect);
                let _frame = g.lock_gpu_frame();
                g.ensure_surface_size(220, 140, 96)?;
                let params = LiquidGlassParams {
                    bounds_px: [0.0, 0.0, 220.0, 140.0],
                    widget_screen_pos_px: [rect[0], rect[1]],
                    dpi_scale: 1.0,
                    corner_radius_px: 24.0,
                    shadow_alpha: 0.0,
                    ..LiquidGlassParams::default()
                };
                if g.render_gpu_liquid_glass(rect, false, 0.016, params)
                    .is_some()
                {
                    g.begin_over_gpu();
                } else {
                    g.begin();
                }
                g.album_clean(
                    Rect::xywh(14.0, 14.0, 64.0, 64.0),
                    14.0,
                    color(0xFFFFFF, 0.1),
                );
                g.rounded(
                    Rect::xywh(90.0, 18.0 + (step % 4) as f32, 110.0, 24.0),
                    12.0,
                    color(0x38BDF8, 0.25),
                );
                g.text(
                    "Liquid Glass MT",
                    Rect::xywh(90.0, 52.0, 116.0, 24.0),
                    Font::Ui,
                    color(0xF8FAFC, 0.96),
                    false,
                );
                g.present()?;
            }
            // Shared GPU trim must be safe and non-disruptive to sibling threads.
            g.trim_idle_light();
            // Drop Graphics (COM WIC/DComp/D2D/DXGI handles) BEFORE DestroyWindow & CoUninitialize.
            drop(g);
            unsafe {
                let _ = DestroyWindow(hwnd);
                CoUninitialize();
            }
            Ok(())
        }));
    }

    for h in handles {
        h.join().expect("MT graphics worker panicked")?;
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn measure_lyric_word_spans_produces_monotonic_mixed_cjk_latin_metrics_and_caches() -> Result<()> {
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_POPUP,
    };

    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let instance = unsafe { GetModuleHandleW(None)? };
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP,
            w!("STATIC"),
            w!("XzIslandLyricMetricsTest"),
            WS_POPUP,
            0,
            0,
            420,
            80,
            None,
            None,
            instance,
            None,
        )?
    };
    let g = Graphics::new(
        hwnd,
        420,
        80,
        96,
        GpuPreference::Auto,
        1.0,
        false,
        FontPreset::ModernMix,
        "",
    )?;
    let line = "七里香 Orange 窗外";
    let words = ["七", "里", "香", " ", "Orange", " ", "窗", "外"];
    let mut ranges = Vec::new();
    let mut u16_pos = 0u32;
    for w in words {
        let len = w.encode_utf16().count() as u32;
        ranges.push((u16_pos, len));
        u16_pos += len;
    }
    let rect = Rect::xywh(16.0, 12.0, 388.0, 44.0);
    let m1 = g.measure_lyric_word_spans(line, &ranges, rect, Font::LyricHero, true, 1.0);
    let m2 = g.measure_lyric_word_spans(line, &ranges, rect, Font::LyricHero, true, 1.0);
    assert!(m1.text_width > 60.0 && m1.text_width <= 388.0);
    assert_eq!(m1.words.len(), words.len());
    assert_eq!(m2.words.len(), m1.words.len());
    assert!((m1.text_width - m2.text_width).abs() < 0.01);
    for pair in m1.words.windows(2) {
        assert!(
            pair[1].left + 0.25 >= pair[0].left,
            "word left coordinates must be monotonic: {:?} vs {:?}",
            pair[0],
            pair[1]
        );
    }
    assert!(m1.words[0].width > 4.0);
    assert!(m1.words[4].width > 18.0);
    // Scaled measurement (> 1.0) must keep total width within container bounds without clipping.
    let m_scaled = g.measure_lyric_word_spans(line, &ranges, rect, Font::LyricHero, true, 1.6);
    assert!(m_scaled.text_width > m1.text_width * 1.15);
    drop(g);
    unsafe {
        let _ = DestroyWindow(hwnd);
        CoUninitialize();
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn resolve_adaptive_ink_preserves_low_alpha_and_scales_halo() {
    let sample = LocalLuma {
        min: 0.72,
        max: 0.84,
        mean_rel: 0.58,
        min_rel: 0.48,
        max_rel: 0.68,
        mean_rgb: [0.80, 0.82, 0.86],
        max_chroma: 0.06,
    };
    let ghost = resolve_adaptive_ink(color(0xFFFFFF, 0.18), sample, true);
    assert!(
        (ghost.fill.a - 0.18).abs() < 0.005,
        "low alpha ghost must not be forced opaque, got {}",
        ghost.fill.a
    );
    assert!(ghost.halo_strength < 0.25);

    let accent_ghost = resolve_adaptive_ink(color(0x38BDF8, 0.24), sample, true);
    assert!(
        (accent_ghost.fill.a - 0.24).abs() < 0.005,
        "low alpha accent must preserve alpha, got {}",
        accent_ghost.fill.a
    );

    let solid = resolve_adaptive_ink(color(0xFFFFFF, 0.95), sample, true);
    assert!(solid.fill.a >= 0.95);
}

#[cfg(test)]
#[test]
fn gpu_lock_and_runtime_disjoint_snapshot_never_deadlocks_under_contention() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let gpu_lock = GpuLock::new();
    let runtime = Arc::new(Mutex::new((0u64, vec![1u8; 64])));
    let stop = Arc::new(AtomicBool::new(false));
    let mut handles = Vec::new();

    // Simulate 4 background workers continuously mutating `RuntimeState`.
    for w in 0..4u64 {
        let rt = runtime.clone();
        let stop_flag = stop.clone();
        handles.push(std::thread::spawn(move || {
            let mut tick = 0u64;
            while !stop_flag.load(Ordering::Relaxed) && tick < 600 {
                if let Ok(mut guard) = rt.lock() {
                    guard.0 = guard.0.wrapping_add(1 + w);
                    guard.1[0] = (tick & 0xFF) as u8;
                }
                tick += 1;
                std::thread::yield_now();
            }
        }));
    }

    // Simulate 6 concurrent desktop widget UI threads using the disjoint pattern:
    // (1) brief runtime snapshot -> release runtime -> (2) optional artwork GPU upload -> (3) lock_gpu_frame().
    for _ in 0..6 {
        let gl = gpu_lock.clone();
        let rt = runtime.clone();
        handles.push(std::thread::spawn(move || {
            assert!(!current_thread_holds_gpu_lock());
            for _ in 0..250 {
                assert!(!current_thread_holds_gpu_lock());
                let (seq, maybe_bytes) = {
                    let guard = rt.lock().unwrap();
                    (guard.0, guard.0.is_multiple_of(7).then(|| guard.1.clone()))
                };
                if let Some(_bytes) = maybe_bytes {
                    let _upload = gl.lock();
                    assert!(current_thread_holds_gpu_lock());
                }
                assert!(!current_thread_holds_gpu_lock());
                {
                    let _frame = gl.lock_frame();
                    assert!(current_thread_holds_gpu_lock());
                    let _nested = gl.lock();
                    let _ = seq;
                }
                assert!(!current_thread_holds_gpu_lock());
            }
        }));
    }

    for h in handles.drain(4..) {
        h.join()
            .expect("widget thread must finish without deadlock");
    }
    stop.store(true, Ordering::Relaxed);
    for h in handles {
        h.join().expect("worker thread must finish cleanly");
    }
    assert!(!current_thread_holds_gpu_lock());
}

#[test]
fn fit_soft_orb_stays_strictly_inside_bounds_without_clipping() {
    let bounds = Rect::xywh(6.0, 8.0, 520.0, 260.0);
    for (dcx, dcy, drx, dry) in [
        (50.0, 30.0, 300.0, 200.0),
        (510.0, 250.0, 240.0, 180.0),
        (266.0, 138.0, 180.0, 110.0),
    ] {
        let (cx, cy, rx, ry) = fit_soft_orb(bounds, dcx, dcy, drx, dry);
        assert!(cx - rx >= bounds.left - 1e-3);
        assert!(cx + rx <= bounds.right + 1e-3);
        assert!(cy - ry >= bounds.top - 1e-3);
        assert!(cy + ry <= bounds.bottom + 1e-3);
        assert!(rx > 0.0 && ry > 0.0);
    }
}

#[test]
fn integrated_gpu_score_prefers_igpu_over_discrete_and_virtual_adapters() {
    let amd_610m = integrated_gpu_score(0x1002, 512 * 1024 * 1024, "AMD Radeon(TM) 610M");
    let intel_uhd = integrated_gpu_score(0x8086, 128 * 1024 * 1024, "Intel(R) UHD Graphics");
    let rtx_5070 = integrated_gpu_score(
        0x10DE,
        8 * 1024 * 1024 * 1024,
        "NVIDIA GeForce RTX 5070 Laptop GPU",
    );
    let amd_rx = integrated_gpu_score(0x1002, 8 * 1024 * 1024 * 1024, "AMD Radeon RX 7700S");
    let virtual_disp = integrated_gpu_score(0x0000, 0, "GameViewer Virtual Display Adapter");
    assert!(amd_610m >= 100);
    assert!(intel_uhd >= 100);
    assert_eq!(rtx_5070, 0);
    assert_eq!(amd_rx, 0);
    assert_eq!(virtual_disp, 0);
}
