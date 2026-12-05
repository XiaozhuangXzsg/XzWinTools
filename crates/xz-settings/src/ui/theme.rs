use iced::{Color, Theme};
use xz_core::SettingsUiTheme;

#[derive(Clone, Copy, Debug)]
pub struct ThemeTokens {
    pub kind: SettingsUiTheme,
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
        match kind {
            SettingsUiTheme::ObsidianGlass | SettingsUiTheme::LiquidGlass => Self {
                kind,
                sidebar_bg: Color::from_rgb8(9, 11, 16), // #090B10
                canvas_bg: Color::from_rgb8(12, 15, 22), // #0C0F16
                canvas_bottom_bg: Color::from_rgb8(10, 13, 20),
                card_bg: Color::from_rgb8(18, 22, 32), // #121620
                card_hover_bg: Color::from_rgb8(23, 28, 40), // #171C28
                nested_bg: Color::from_rgb8(13, 16, 23), // #0D1017
                control_bg: Color::from_rgb8(24, 29, 42),
                control_hover_bg: Color::from_rgb8(33, 40, 58),
                card_radius: 14.0,
                control_radius: 10.0,
                border_subtle: Color::from_rgba(1.0, 1.0, 1.0, 0.07),
                border_divider: Color::from_rgba(1.0, 1.0, 1.0, 0.05),
                active_border: Color::from_rgba(0.388, 0.569, 1.0, 0.45),
                active_glow: Color::from_rgba(0.231, 0.510, 0.965, 0.22),
                nav_active_bg: Color::from_rgba(0.231, 0.510, 0.965, 0.16),
                nav_indicator: Color::from_rgb8(79, 139, 255), // #4F8BFF
                accent: Color::from_rgb8(79, 139, 255),        // #4F8BFF
                accent_bright: Color::from_rgb8(107, 161, 255), // #6BA1FF
                primary_btn_bg: Color::from_rgb8(79, 139, 255),
                primary_btn_fg: Color::WHITE,
                text_primary: Color::from_rgb8(241, 245, 249), // #F1F5F9
                text_secondary: Color::from_rgb8(138, 148, 166), // #8A94A6
                text_muted: Color::from_rgb8(91, 100, 117),    // #5B6475
                success: Color::from_rgb8(34, 197, 94),
                danger: Color::from_rgb8(239, 68, 68),
                toggle_off_bg: Color::from_rgba(1.0, 1.0, 1.0, 0.08),
                toggle_off_border: Color::from_rgba(1.0, 1.0, 1.0, 0.12),
                toggle_off_knob: Color::from_rgb8(168, 178, 196),
                toggle_on_knob: Color::WHITE,
                slider_rail: Color::from_rgba(1.0, 1.0, 1.0, 0.12),
                slider_knob_outer: Color::WHITE,
                slider_knob_inner: Color::WHITE,
            },
            SettingsUiTheme::FluentMica => Self {
                kind,
                sidebar_bg: Color::from_rgb8(26, 29, 36),
                canvas_bg: Color::from_rgb8(28, 31, 38), // #1C1F26
                canvas_bottom_bg: Color::from_rgb8(24, 28, 36),
                card_bg: Color::from_rgb8(36, 40, 48), // #242830
                card_hover_bg: Color::from_rgb8(43, 48, 58), // #2B303A
                nested_bg: Color::from_rgb8(26, 30, 38),
                control_bg: Color::from_rgb8(46, 51, 61),
                control_hover_bg: Color::from_rgb8(56, 62, 74),
                card_radius: 12.0,
                control_radius: 8.0,
                border_subtle: Color::from_rgba(1.0, 1.0, 1.0, 0.075),
                border_divider: Color::from_rgba(1.0, 1.0, 1.0, 0.05),
                active_border: Color::from_rgb8(96, 205, 255), // #60CDFF
                active_glow: Color::from_rgba(0.376, 0.804, 1.0, 0.14),
                nav_active_bg: Color::from_rgba(1.0, 1.0, 1.0, 0.08),
                nav_indicator: Color::from_rgb8(96, 205, 255), // #60CDFF
                accent: Color::from_rgb8(96, 205, 255),        // #60CDFF
                accent_bright: Color::from_rgb8(130, 218, 255),
                primary_btn_bg: Color::from_rgb8(76, 194, 255), // #4CC2FF
                primary_btn_fg: Color::from_rgb8(10, 20, 26),   // #0A141A
                text_primary: Color::from_rgba(1.0, 1.0, 1.0, 0.96),
                text_secondary: Color::from_rgb8(166, 176, 191), // #A6B0BF
                text_muted: Color::from_rgb8(116, 126, 140),     // #747E8C
                success: Color::from_rgb8(54, 211, 153),
                danger: Color::from_rgb8(255, 114, 114),
                toggle_off_bg: Color::TRANSPARENT,
                toggle_off_border: Color::from_rgba(1.0, 1.0, 1.0, 0.45),
                toggle_off_knob: Color::from_rgb8(186, 194, 206),
                toggle_on_knob: Color::from_rgb8(10, 20, 26),
                slider_rail: Color::from_rgba(1.0, 1.0, 1.0, 0.16),
                slider_knob_outer: Color::from_rgb8(50, 54, 63), // #32363F
                slider_knob_inner: Color::from_rgb8(96, 205, 255),
            },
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
