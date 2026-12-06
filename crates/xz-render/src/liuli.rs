use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use xz_core::WallpaperPalette;

#[allow(dead_code)] // Wired by feat/ui.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LiuliSurface {
    pub light: bool,
    pub acrylic_tint: D2D1_COLOR_F,
    pub rim_top: D2D1_COLOR_F,
    pub rim_bottom: D2D1_COLOR_F,
    pub glow_color: D2D1_COLOR_F,
    pub shadow_alpha: f32,
    pub brand: D2D1_COLOR_F,
    pub ink: D2D1_COLOR_F,
    pub secondary: D2D1_COLOR_F,
    pub sub_surface: D2D1_COLOR_F,
    pub hover_tint: D2D1_COLOR_F,
    pub active_tint: D2D1_COLOR_F,
    pub border_hairline: D2D1_COLOR_F,
}

#[allow(dead_code)] // Wired by feat/ui.
pub(crate) fn resolve_liuli_surface(
    light: bool,
    is_pure_black: bool,
    opacity: f32,
    rim_glow: f32,
    dynamic_color: bool,
    palette: &WallpaperPalette,
) -> LiuliSurface {
    let palette = if dynamic_color {
        *palette
    } else {
        WallpaperPalette::default()
    };
    let opacity = if opacity.is_nan() { 0.52 } else { opacity };
    let rim_glow = if rim_glow.is_nan() {
        1.0
    } else {
        rim_glow.clamp(0.0, 1.5)
    };

    if light {
        LiuliSurface {
            light,
            acrylic_tint: color(palette.tint_light_rgb, (opacity + 0.05).clamp(0.18, 0.88)),
            rim_top: color(0xFFFFFF, 0.56 * rim_glow),
            rim_bottom: color(0x42474E, 0.14 * rim_glow),
            glow_color: color(palette.brand_light_rgb, 0.10 * rim_glow),
            shadow_alpha: 0.24,
            brand: color(palette.brand_light_rgb, 1.0),
            ink: color(0x1A1C1E, 1.0),
            secondary: color(0x42474E, 1.0),
            sub_surface: color(0x1A1C1E, 0.045),
            hover_tint: color(palette.brand_light_rgb, 0.08),
            active_tint: color(palette.brand_light_rgb, 0.16),
            border_hairline: color(0x72777F, 0.20),
        }
    } else {
        let tint = if is_pure_black {
            0x000000
        } else {
            palette.tint_dark_rgb
        };
        LiuliSurface {
            light,
            acrylic_tint: color(tint, opacity.clamp(0.18, 0.88)),
            rim_top: color(0xFFFFFF, 0.30 * rim_glow),
            rim_bottom: color(0xFFFFFF, 0.09 * rim_glow),
            glow_color: color(palette.brand_dark_rgb, 0.18 * rim_glow),
            shadow_alpha: 0.45,
            brand: color(palette.brand_dark_rgb, 1.0),
            ink: color(0xE2E2E5, 1.0),
            secondary: color(0xC2C7CF, 1.0),
            sub_surface: color(0xFFFFFF, 0.055),
            hover_tint: color(palette.brand_dark_rgb, 0.08),
            active_tint: color(palette.brand_dark_rgb, 0.16),
            border_hairline: color(0xFFFFFF, 0.13),
        }
    }
}

fn color(rgb: u32, alpha: f32) -> D2D1_COLOR_F {
    let [_, r, g, b] = rgb.to_be_bytes();
    D2D1_COLOR_F {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a: alpha,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_uses_the_palette_for_its_polarity_and_honors_dynamic_color() {
        let palette = WallpaperPalette {
            tint_dark_rgb: 0x30251E,
            tint_light_rgb: 0xEDE5DD,
            brand_dark_rgb: 0xFFCB99,
            brand_light_rgb: 0x8D4810,
            ..WallpaperPalette::default()
        };
        let dark = resolve_liuli_surface(false, false, 0.52, 1.0, true, &palette);
        let light = resolve_liuli_surface(true, false, 0.52, 1.0, true, &palette);
        assert_eq!(dark.acrylic_tint, color(0x30251E, 0.52));
        assert_eq!(dark.brand, color(0xFFCB99, 1.0));
        assert_eq!(light.acrylic_tint, color(0xEDE5DD, 0.57));
        assert_eq!(light.brand, color(0x8D4810, 1.0));
        let fixed = resolve_liuli_surface(true, false, 0.52, 1.0, false, &palette);
        assert_eq!(fixed.acrylic_tint, color(0xDDE5ED, 0.57));
        assert_eq!(fixed.brand, color(0x00629D, 1.0));
    }

    #[test]
    fn surface_clamps_opacity_and_rim_and_respects_pure_black() {
        let palette = WallpaperPalette::default();
        let dark = resolve_liuli_surface(false, true, -1.0, 0.0, true, &palette);
        assert_eq!(dark.acrylic_tint, color(0x000000, 0.18));
        assert_eq!(dark.rim_top.a, 0.0);
        assert_eq!(dark.rim_bottom.a, 0.0);
        assert_eq!(dark.glow_color.a, 0.0);
        let light = resolve_liuli_surface(true, false, 1.0, 2.0, true, &palette);
        assert_eq!(light.acrylic_tint.a, 0.88);
        assert_eq!(light.rim_top.a, 0.56 * 1.5);
    }
}
