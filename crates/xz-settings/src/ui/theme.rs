use iced::{Color, Theme};
use xz_core::{LiquidGlassTone, SettingsUiTheme};

#[derive(Clone, Copy, Debug)]
pub struct ThemeTokens {
    pub kind: SettingsUiTheme,
    pub is_liquid: bool,
    pub is_light: bool,
    pub glass_top_rim: Color,
    pub glass_bottom_rim: Color,
    pub sidebar_bg: Color,
    pub canvas_bg: Color,
    pub canvas_bottom_bg: Color,
    pub card_bg: Color,
    pub card_hover_bg: Color,
    pub nested_bg: Color,
    pub control_bg: Color,
    pub control_hover_bg: Color,
    pub card_radius: f32,
    pub control_radius: f32,
    pub card_shadow_alpha: f32,
    pub border_subtle: Color,
    pub border_divider: Color,
    pub active_border: Color,
    pub active_glow: Color,
    pub nav_active_bg: Color,
    pub nav_indicator: Color,
    pub accent: Color,
    pub accent_bright: Color,
    pub primary_btn_bg: Color,
    pub primary_btn_fg: Color,
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub success: Color,
    pub danger: Color,
    pub toggle_off_bg: Color,
    pub toggle_off_border: Color,
    pub toggle_off_knob: Color,
    pub toggle_on_knob: Color,
    pub slider_rail: Color,
    pub slider_knob_outer: Color,
    pub slider_knob_inner: Color,
}

impl ThemeTokens {
    pub fn for_theme(kind: SettingsUiTheme) -> Self {
        Self::for_settings(kind, LiquidGlassTone::Dark, 0.68, false)
    }

    pub fn for_settings(
        kind: SettingsUiTheme,
        liquid_tone: LiquidGlassTone,
        glass_opacity: f32,
        transparent_backdrop: bool,
    ) -> Self {
        match kind {
            SettingsUiTheme::ObsidianGlass => Self {
                kind,
                is_liquid: false,
                is_light: false,
                glass_top_rim: Color::from_rgba8(255, 255, 255, 0.08),
                glass_bottom_rim: Color::from_rgba8(255, 255, 255, 0.02),
                // 部分半透明磨砂侧栏 + 右侧实体内容层，靠明度阶梯和渐变过渡区分
                sidebar_bg: if transparent_backdrop {
                    Color::from_rgba8(10, 14, 23, 0.76)
                } else {
                    Color::from_rgb8(9, 12, 19)
                },
                canvas_bg: Color::from_rgb8(13, 16, 24),
                canvas_bottom_bg: Color::from_rgb8(10, 13, 20),
                card_bg: Color::from_rgb8(21, 26, 38),
                card_hover_bg: Color::from_rgb8(27, 34, 49),
                nested_bg: Color::from_rgb8(15, 19, 29),
                control_bg: Color::from_rgb8(27, 33, 48),
                control_hover_bg: Color::from_rgb8(36, 44, 64),
                card_radius: 16.0,
                control_radius: 11.0,
                card_shadow_alpha: 0.28,
                border_subtle: Color::from_rgba(1.0, 1.0, 1.0, 0.045),
                border_divider: Color::from_rgba(1.0, 1.0, 1.0, 0.03),
                active_border: Color::from_rgba(0.388, 0.569, 1.0, 0.52),
                active_glow: Color::from_rgba(0.231, 0.510, 0.965, 0.22),
                nav_active_bg: Color::from_rgba(0.231, 0.510, 0.965, 0.16),
                nav_indicator: Color::from_rgb8(79, 139, 255),
                accent: Color::from_rgb8(79, 139, 255),
                accent_bright: Color::from_rgb8(107, 161, 255),
                primary_btn_bg: Color::from_rgb8(79, 139, 255),
                primary_btn_fg: Color::WHITE,
                text_primary: Color::from_rgb8(241, 245, 249),
                text_secondary: Color::from_rgb8(148, 163, 184),
                text_muted: Color::from_rgb8(100, 116, 139),
                success: Color::from_rgb8(34, 197, 94),
                danger: Color::from_rgb8(239, 68, 68),
                toggle_off_bg: Color::from_rgba(1.0, 1.0, 1.0, 0.10),
                toggle_off_border: Color::from_rgba(1.0, 1.0, 1.0, 0.08),
                toggle_off_knob: Color::from_rgb8(168, 178, 196),
                toggle_on_knob: Color::WHITE,
                slider_rail: Color::from_rgba(1.0, 1.0, 1.0, 0.13),
                slider_knob_outer: Color::WHITE,
                slider_knob_inner: Color::WHITE,
            },
            SettingsUiTheme::PureBlack => Self {
                kind,
                is_liquid: false,
                is_light: false,
                glass_top_rim: Color::from_rgba8(255, 255, 255, 0.06),
                glass_bottom_rim: Color::from_rgba8(255, 255, 255, 0.015),
                // 极夜纯黑：左侧极暗磨砂透底，右侧纯正 OLED #000000 实体画布
                sidebar_bg: if transparent_backdrop {
                    Color::from_rgba8(7, 9, 14, 0.70)
                } else {
                    Color::from_rgb8(6, 7, 11)
                },
                canvas_bg: Color::BLACK,
                canvas_bottom_bg: Color::BLACK,
                card_bg: Color::from_rgb8(12, 14, 20),
                card_hover_bg: Color::from_rgb8(18, 22, 31),
                nested_bg: Color::from_rgb8(7, 9, 13),
                control_bg: Color::from_rgb8(20, 24, 34),
                control_hover_bg: Color::from_rgb8(29, 35, 48),
                card_radius: 16.0,
                control_radius: 11.0,
                card_shadow_alpha: 0.0,
                border_subtle: Color::from_rgba(1.0, 1.0, 1.0, 0.04),
                border_divider: Color::from_rgba(1.0, 1.0, 1.0, 0.025),
                active_border: Color::from_rgba(0.231, 0.510, 0.965, 0.58),
                active_glow: Color::from_rgba(0.231, 0.510, 0.965, 0.24),
                nav_active_bg: Color::from_rgba(0.231, 0.510, 0.965, 0.18),
                nav_indicator: Color::from_rgb8(59, 130, 246),
                accent: Color::from_rgb8(59, 130, 246),
                accent_bright: Color::from_rgb8(96, 165, 250),
                primary_btn_bg: Color::from_rgb8(37, 99, 235),
                primary_btn_fg: Color::WHITE,
                text_primary: Color::from_rgb8(248, 250, 252),
                text_secondary: Color::from_rgb8(148, 163, 184),
                text_muted: Color::from_rgb8(100, 116, 139),
                success: Color::from_rgb8(34, 197, 94),
                danger: Color::from_rgb8(239, 68, 68),
                toggle_off_bg: Color::from_rgba(1.0, 1.0, 1.0, 0.11),
                toggle_off_border: Color::from_rgba(1.0, 1.0, 1.0, 0.08),
                toggle_off_knob: Color::from_rgb8(168, 178, 196),
                toggle_on_knob: Color::WHITE,
                slider_rail: Color::from_rgba(1.0, 1.0, 1.0, 0.14),
                slider_knob_outer: Color::WHITE,
                slider_knob_inner: Color::WHITE,
            },
            SettingsUiTheme::FluentMica => Self {
                kind,
                is_liquid: false,
                is_light: false,
                glass_top_rim: Color::from_rgba8(255, 255, 255, 0.08),
                glass_bottom_rim: Color::from_rgba8(255, 255, 255, 0.03),
                sidebar_bg: if transparent_backdrop {
                    Color::from_rgba8(22, 26, 33, 0.84)
                } else {
                    Color::from_rgb8(22, 25, 32)
                },
                canvas_bg: Color::from_rgb8(27, 31, 39),
                canvas_bottom_bg: Color::from_rgb8(24, 28, 36),
                card_bg: Color::from_rgb8(36, 41, 51),
                card_hover_bg: Color::from_rgb8(43, 49, 60),
                nested_bg: Color::from_rgb8(29, 33, 42),
                control_bg: Color::from_rgb8(46, 52, 64),
                control_hover_bg: Color::from_rgb8(56, 63, 77),
                card_radius: 14.0,
                control_radius: 9.0,
                card_shadow_alpha: 0.20,
                border_subtle: Color::from_rgba(1.0, 1.0, 1.0, 0.05),
                border_divider: Color::from_rgba(1.0, 1.0, 1.0, 0.035),
                active_border: Color::from_rgb8(96, 205, 255),
                active_glow: Color::from_rgba(0.376, 0.804, 1.0, 0.16),
                nav_active_bg: Color::from_rgba(1.0, 1.0, 1.0, 0.09),
                nav_indicator: Color::from_rgb8(96, 205, 255),
                accent: Color::from_rgb8(96, 205, 255),
                accent_bright: Color::from_rgb8(130, 218, 255),
                primary_btn_bg: Color::from_rgb8(76, 194, 255),
                primary_btn_fg: Color::from_rgb8(10, 20, 26),
                text_primary: Color::from_rgba(1.0, 1.0, 1.0, 0.96),
                text_secondary: Color::from_rgb8(166, 176, 191),
                text_muted: Color::from_rgb8(116, 126, 140),
                success: Color::from_rgb8(54, 211, 153),
                danger: Color::from_rgb8(255, 114, 114),
                toggle_off_bg: Color::from_rgba(1.0, 1.0, 1.0, 0.09),
                toggle_off_border: Color::from_rgba(1.0, 1.0, 1.0, 0.20),
                toggle_off_knob: Color::from_rgb8(186, 194, 206),
                toggle_on_knob: Color::from_rgb8(10, 20, 26),
                slider_rail: Color::from_rgba(1.0, 1.0, 1.0, 0.16),
                slider_knob_outer: Color::from_rgb8(50, 54, 63),
                slider_knob_inner: Color::from_rgb8(96, 205, 255),
            },
            SettingsUiTheme::LiquidGlass if liquid_tone == LiquidGlassTone::Dark => {
                let canvas_bg = if transparent_backdrop {
                    Color::from_rgba8(11, 16, 28, (glass_opacity * 0.62).clamp(0.28, 0.68))
                } else {
                    Color::from_rgb8(12, 19, 34)
                };
                Self {
                    kind,
                    is_liquid: true,
                    is_light: false,
                    sidebar_bg: if transparent_backdrop {
                        Color::from_rgba8(14, 20, 34, (glass_opacity * 0.70).clamp(0.34, 0.74))
                    } else {
                        Color::from_rgb8(16, 23, 40)
                    },
                    canvas_bg,
                    canvas_bottom_bg: canvas_bg,
                    card_bg: Color::from_rgba8(255, 255, 255, 0.095),
                    card_hover_bg: Color::from_rgba8(255, 255, 255, 0.145),
                    nested_bg: Color::from_rgba8(255, 255, 255, 0.055),
                    control_bg: Color::from_rgba8(255, 255, 255, 0.105),
                    control_hover_bg: Color::from_rgba8(255, 255, 255, 0.175),
                    card_radius: 18.0,
                    control_radius: 12.0,
                    card_shadow_alpha: 0.22,
                    border_subtle: Color::from_rgba8(255, 255, 255, 0.15),
                    border_divider: Color::from_rgba8(255, 255, 255, 0.07),
                    glass_top_rim: Color::from_rgba8(255, 255, 255, 0.34),
                    glass_bottom_rim: Color::from_rgba8(255, 255, 255, 0.09),
                    active_border: Color::from_rgba(0.49, 0.83, 0.99, 0.76),
                    active_glow: Color::from_rgba8(56, 189, 248, 0.26),
                    nav_active_bg: Color::from_rgba(0.38, 0.75, 0.98, 0.22),
                    nav_indicator: Color::from_rgb8(125, 211, 252),
                    accent: Color::from_rgb8(56, 189, 248),
                    accent_bright: Color::from_rgb8(125, 211, 252),
                    primary_btn_bg: Color::from_rgb8(14, 165, 233),
                    primary_btn_fg: Color::from_rgb8(248, 250, 252),
                    text_primary: Color::from_rgb8(248, 250, 252),
                    text_secondary: Color::from_rgb8(203, 213, 225),
                    text_muted: Color::from_rgb8(148, 163, 184),
                    success: Color::from_rgb8(34, 197, 94),
                    danger: Color::from_rgb8(239, 68, 68),
                    toggle_off_bg: Color::from_rgba8(255, 255, 255, 0.14),
                    toggle_off_border: Color::from_rgba8(255, 255, 255, 0.22),
                    toggle_off_knob: Color::from_rgb8(168, 178, 196),
                    toggle_on_knob: Color::WHITE,
                    slider_rail: Color::from_rgba8(255, 255, 255, 0.20),
                    slider_knob_outer: Color::WHITE,
                    slider_knob_inner: Color::WHITE,
                }
            }
            SettingsUiTheme::LiquidGlass => {
                let canvas_bg = if transparent_backdrop {
                    Color::from_rgba8(232, 240, 252, (glass_opacity * 0.66).clamp(0.36, 0.76))
                } else {
                    Color::from_rgb8(223, 233, 247)
                };
                Self {
                    kind,
                    is_liquid: true,
                    is_light: true,
                    sidebar_bg: if transparent_backdrop {
                        Color::from_rgba8(242, 247, 255, (glass_opacity * 0.74).clamp(0.42, 0.82))
                    } else {
                        Color::from_rgb8(232, 239, 250)
                    },
                    canvas_bg,
                    canvas_bottom_bg: canvas_bg,
                    card_bg: Color::from_rgba8(255, 255, 255, 0.58),
                    card_hover_bg: Color::from_rgba8(255, 255, 255, 0.76),
                    nested_bg: Color::from_rgba8(255, 255, 255, 0.42),
                    control_bg: Color::from_rgba8(255, 255, 255, 0.62),
                    control_hover_bg: Color::from_rgba8(255, 255, 255, 0.85),
                    card_radius: 18.0,
                    control_radius: 12.0,
                    card_shadow_alpha: 0.08,
                    border_subtle: Color::from_rgba8(255, 255, 255, 0.68),
                    border_divider: Color::from_rgba(0.06, 0.09, 0.16, 0.06),
                    glass_top_rim: Color::from_rgba8(255, 255, 255, 0.86),
                    glass_bottom_rim: Color::from_rgba(0.45, 0.62, 0.85, 0.20),
                    active_border: Color::from_rgba(0.02, 0.52, 0.78, 0.78),
                    active_glow: Color::from_rgba8(2, 132, 199, 0.18),
                    nav_active_bg: Color::from_rgba(0.05, 0.65, 0.91, 0.16),
                    nav_indicator: Color::from_rgb8(2, 132, 199),
                    accent: Color::from_rgb8(2, 132, 199),
                    accent_bright: Color::from_rgb8(3, 105, 161),
                    primary_btn_bg: Color::from_rgb8(2, 132, 199),
                    primary_btn_fg: Color::WHITE,
                    text_primary: Color::from_rgb8(15, 23, 42),
                    text_secondary: Color::from_rgb8(51, 65, 85),
                    text_muted: Color::from_rgb8(100, 116, 139),
                    success: Color::from_rgb8(5, 150, 105),
                    danger: Color::from_rgb8(220, 38, 38),
                    toggle_off_bg: Color::from_rgba8(15, 23, 42, 0.12),
                    toggle_off_border: Color::from_rgba8(15, 23, 42, 0.16),
                    toggle_off_knob: Color::from_rgb8(248, 250, 252),
                    toggle_on_knob: Color::WHITE,
                    slider_rail: Color::from_rgba8(15, 23, 42, 0.16),
                    slider_knob_outer: Color::WHITE,
                    slider_knob_inner: Color::from_rgb8(2, 132, 199),
                }
            }
        }
    }

    pub fn lerp(a: Self, b: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        if t <= 0.001 {
            return a;
        }
        if t >= 0.999 {
            return b;
        }
        let mix = |ca: Color, cb: Color| Color {
            r: ca.r + (cb.r - ca.r) * t,
            g: ca.g + (cb.g - ca.g) * t,
            b: ca.b + (cb.b - ca.b) * t,
            a: ca.a + (cb.a - ca.a) * t,
        };
        let mix_f = |fa: f32, fb: f32| fa + (fb - fa) * t;
        Self {
            kind: if t >= 0.5 { b.kind } else { a.kind },
            is_liquid: if t >= 0.5 { b.is_liquid } else { a.is_liquid },
            is_light: if t >= 0.5 { b.is_light } else { a.is_light },
            glass_top_rim: mix(a.glass_top_rim, b.glass_top_rim),
            glass_bottom_rim: mix(a.glass_bottom_rim, b.glass_bottom_rim),
            sidebar_bg: mix(a.sidebar_bg, b.sidebar_bg),
            canvas_bg: mix(a.canvas_bg, b.canvas_bg),
            canvas_bottom_bg: mix(a.canvas_bottom_bg, b.canvas_bottom_bg),
            card_bg: mix(a.card_bg, b.card_bg),
            card_hover_bg: mix(a.card_hover_bg, b.card_hover_bg),
            nested_bg: mix(a.nested_bg, b.nested_bg),
            control_bg: mix(a.control_bg, b.control_bg),
            control_hover_bg: mix(a.control_hover_bg, b.control_hover_bg),
            card_radius: mix_f(a.card_radius, b.card_radius),
            control_radius: mix_f(a.control_radius, b.control_radius),
            card_shadow_alpha: mix_f(a.card_shadow_alpha, b.card_shadow_alpha),
            border_subtle: mix(a.border_subtle, b.border_subtle),
            border_divider: mix(a.border_divider, b.border_divider),
            active_border: mix(a.active_border, b.active_border),
            active_glow: mix(a.active_glow, b.active_glow),
            nav_active_bg: mix(a.nav_active_bg, b.nav_active_bg),
            nav_indicator: mix(a.nav_indicator, b.nav_indicator),
            accent: mix(a.accent, b.accent),
            accent_bright: mix(a.accent_bright, b.accent_bright),
            primary_btn_bg: mix(a.primary_btn_bg, b.primary_btn_bg),
            primary_btn_fg: mix(a.primary_btn_fg, b.primary_btn_fg),
            text_primary: mix(a.text_primary, b.text_primary),
            text_secondary: mix(a.text_secondary, b.text_secondary),
            text_muted: mix(a.text_muted, b.text_muted),
            success: mix(a.success, b.success),
            danger: mix(a.danger, b.danger),
            toggle_off_bg: mix(a.toggle_off_bg, b.toggle_off_bg),
            toggle_off_border: mix(a.toggle_off_border, b.toggle_off_border),
            toggle_off_knob: mix(a.toggle_off_knob, b.toggle_off_knob),
            toggle_on_knob: mix(a.toggle_on_knob, b.toggle_on_knob),
            slider_rail: mix(a.slider_rail, b.slider_rail),
            slider_knob_outer: mix(a.slider_knob_outer, b.slider_knob_outer),
            slider_knob_inner: mix(a.slider_knob_inner, b.slider_knob_inner),
        }
    }

    pub fn iced_theme() -> Theme {
        Theme::Dark
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn liquid_settings_blend_tones_and_keep_software_surfaces_opaque() {
        let kind = SettingsUiTheme::LiquidGlass;
        let dark = ThemeTokens::for_settings(kind, LiquidGlassTone::Dark, 0.45, true);
        let light = ThemeTokens::for_settings(kind, LiquidGlassTone::Light, 0.92, true);
        assert_eq!(dark.sidebar_bg.a, 0.34);
        assert_eq!(dark.canvas_bg.a, 0.28);
        assert!((light.canvas_bg.a - 0.6072).abs() < 0.0001);

        let midpoint = ThemeTokens::lerp(dark, light, 0.5);
        assert!(midpoint.is_liquid && midpoint.is_light);
        assert!(!ThemeTokens::lerp(dark, light, 0.49).is_light);
        assert!((midpoint.glass_top_rim.a - 0.60).abs() < 0.0001);
        assert!((midpoint.glass_bottom_rim.a - 0.145).abs() < 0.0001);

        let fallback = ThemeTokens::for_settings(kind, LiquidGlassTone::Light, 0.45, false);
        assert_eq!(fallback.sidebar_bg, Color::from_rgb8(232, 239, 250));
        assert_eq!(fallback.canvas_bg, Color::from_rgb8(223, 233, 247));
        assert_eq!(
            ThemeTokens::for_theme(kind).canvas_bg,
            Color::from_rgb8(12, 19, 34)
        );
    }

    #[test]
    fn pure_black_uses_oled_solid_canvas_with_frosted_sidebar_elevation() {
        let gpu = ThemeTokens::for_settings(
            SettingsUiTheme::PureBlack,
            LiquidGlassTone::Dark,
            0.68,
            true,
        );
        assert_eq!(gpu.canvas_bg, Color::BLACK);
        assert_eq!(gpu.canvas_bottom_bg, Color::BLACK);
        assert!(
            gpu.sidebar_bg.a < 0.85,
            "frosted sidebar should stay translucent in GPU mode"
        );
        assert!(gpu.card_bg.r > gpu.canvas_bg.r && gpu.card_bg.b > gpu.nested_bg.b);

        let sw = ThemeTokens::for_settings(
            SettingsUiTheme::PureBlack,
            LiquidGlassTone::Dark,
            0.68,
            false,
        );
        assert_eq!(sw.sidebar_bg.a, 1.0);
        assert_eq!(sw.canvas_bg, Color::BLACK);
    }
}
