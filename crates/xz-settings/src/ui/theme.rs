use iced::{Color, Theme};
use xz_core::{LiquidGlassTone, SettingsUiTheme};

#[derive(Clone, Copy, Debug)]
pub struct ThemeTokens {
    pub kind: SettingsUiTheme,
    pub is_liquid: bool,
    pub is_frosted_split: bool,
    pub is_light: bool,
    pub glass_top_rim: Color,
    pub glass_bottom_rim: Color,
    pub shell_bg: Color,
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
    pub pill_grad_top: Color,
    pub pill_grad_bottom: Color,
    pub pill_rim: Color,
    pub pill_shadow_alpha: f32,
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
    pub scrollbar_thumb: Color,
    pub scrollbar_thumb_hover: Color,
    pub scrollbar_thumb_drag: Color,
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
                is_frosted_split: false,
                is_light: false,
                glass_top_rim: Color::from_rgba8(255, 255, 255, 0.08),
                glass_bottom_rim: Color::from_rgba8(255, 255, 255, 0.02),
                // 半透明磨砂外框/侧栏（Acrylic 透底） + 右侧 18px 圆角浮动实体工作区
                shell_bg: if transparent_backdrop {
                    Color::from_rgba8(8, 12, 20, 0.54)
                } else {
                    Color::from_rgb8(8, 11, 17)
                },
                sidebar_bg: Color::TRANSPARENT,
                canvas_bg: Color::from_rgb8(15, 19, 28),
                canvas_bottom_bg: Color::from_rgb8(11, 14, 22),
                card_bg: Color::from_rgb8(22, 27, 39),
                card_hover_bg: Color::from_rgb8(28, 35, 50),
                nested_bg: Color::from_rgb8(16, 20, 30),
                control_bg: Color::from_rgb8(28, 35, 50),
                control_hover_bg: Color::from_rgb8(37, 46, 66),
                card_radius: 16.0,
                control_radius: 11.0,
                card_shadow_alpha: 0.28,
                border_subtle: Color::from_rgba(1.0, 1.0, 1.0, 0.045),
                border_divider: Color::from_rgba(1.0, 1.0, 1.0, 0.025),
                active_border: Color::from_rgba(0.388, 0.569, 1.0, 0.45),
                active_glow: Color::from_rgba(0.231, 0.510, 0.965, 0.22),
                nav_active_bg: Color::from_rgba(0.36, 0.56, 0.98, 0.24),
                pill_grad_top: Color::from_rgba(0.47, 0.66, 1.0, 0.30),
                pill_grad_bottom: Color::from_rgba(0.22, 0.42, 0.84, 0.16),
                pill_rim: Color::from_rgba(0.75, 0.87, 1.0, 0.18),
                pill_shadow_alpha: 0.28,
                nav_indicator: Color::from_rgb8(79, 139, 255),
                accent: Color::from_rgb8(79, 139, 255),
                accent_bright: Color::from_rgb8(147, 197, 253),
                primary_btn_bg: Color::from_rgb8(79, 139, 255),
                primary_btn_fg: Color::WHITE,
                text_primary: Color::from_rgb8(244, 247, 252),
                text_secondary: Color::from_rgb8(158, 173, 196),
                text_muted: Color::from_rgb8(108, 123, 146),
                success: Color::from_rgb8(34, 197, 94),
                danger: Color::from_rgb8(239, 68, 68),
                toggle_off_bg: Color::from_rgba(1.0, 1.0, 1.0, 0.10),
                toggle_off_border: Color::from_rgba(1.0, 1.0, 1.0, 0.07),
                toggle_off_knob: Color::from_rgb8(168, 178, 196),
                toggle_on_knob: Color::WHITE,
                slider_rail: Color::from_rgba(1.0, 1.0, 1.0, 0.13),
                slider_knob_outer: Color::WHITE,
                slider_knob_inner: Color::WHITE,
                scrollbar_thumb: Color::from_rgba(1.0, 1.0, 1.0, 0.16),
                scrollbar_thumb_hover: Color::from_rgba(1.0, 1.0, 1.0, 0.34),
                scrollbar_thumb_drag: Color::from_rgb8(107, 161, 255),
            },
            SettingsUiTheme::PureBlack => Self {
                kind,
                is_liquid: false,
                is_frosted_split: false,
                is_light: false,
                glass_top_rim: Color::from_rgba8(255, 255, 255, 0.06),
                glass_bottom_rim: Color::from_rgba8(255, 255, 255, 0.02),
                // 极夜纯黑：外框与侧栏维持极暗半透明磨砂，主区浮动为纯正 OLED #000000 实体面板
                shell_bg: if transparent_backdrop {
                    Color::from_rgba8(6, 8, 12, 0.50)
                } else {
                    Color::from_rgb8(6, 7, 11)
                },
                sidebar_bg: Color::TRANSPARENT,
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
                border_subtle: Color::from_rgba(1.0, 1.0, 1.0, 0.045),
                border_divider: Color::from_rgba(1.0, 1.0, 1.0, 0.025),
                active_border: Color::from_rgba(0.231, 0.510, 0.965, 0.45),
                active_glow: Color::from_rgba(0.231, 0.510, 0.965, 0.22),
                nav_active_bg: Color::from_rgba(0.231, 0.510, 0.965, 0.22),
                pill_grad_top: Color::from_rgba(0.36, 0.56, 1.0, 0.28),
                pill_grad_bottom: Color::from_rgba(0.16, 0.32, 0.68, 0.14),
                pill_rim: Color::from_rgba(0.68, 0.82, 1.0, 0.16),
                pill_shadow_alpha: 0.24,
                nav_indicator: Color::from_rgb8(59, 130, 246),
                accent: Color::from_rgb8(59, 130, 246),
                accent_bright: Color::from_rgb8(147, 197, 253),
                primary_btn_bg: Color::from_rgb8(37, 99, 235),
                primary_btn_fg: Color::WHITE,
                text_primary: Color::from_rgb8(248, 250, 252),
                text_secondary: Color::from_rgb8(158, 173, 196),
                text_muted: Color::from_rgb8(105, 120, 142),
                success: Color::from_rgb8(34, 197, 94),
                danger: Color::from_rgb8(239, 68, 68),
                toggle_off_bg: Color::from_rgba(1.0, 1.0, 1.0, 0.11),
                toggle_off_border: Color::from_rgba(1.0, 1.0, 1.0, 0.07),
                toggle_off_knob: Color::from_rgb8(168, 178, 196),
                toggle_on_knob: Color::WHITE,
                slider_rail: Color::from_rgba(1.0, 1.0, 1.0, 0.14),
                slider_knob_outer: Color::WHITE,
                slider_knob_inner: Color::WHITE,
                scrollbar_thumb: Color::from_rgba(1.0, 1.0, 1.0, 0.16),
                scrollbar_thumb_hover: Color::from_rgba(1.0, 1.0, 1.0, 0.34),
                scrollbar_thumb_drag: Color::from_rgb8(96, 165, 250),
            },
            SettingsUiTheme::FluentMica => Self {
                kind,
                is_liquid: false,
                is_frosted_split: false,
                is_light: false,
                glass_top_rim: Color::from_rgba8(255, 255, 255, 0.08),
                glass_bottom_rim: Color::from_rgba8(255, 255, 255, 0.03),
                shell_bg: if transparent_backdrop {
                    Color::from_rgba8(20, 24, 31, 0.72)
                } else {
                    Color::from_rgb8(20, 23, 30)
                },
                sidebar_bg: Color::TRANSPARENT,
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
                active_border: Color::from_rgba(0.376, 0.804, 1.0, 0.55),
                active_glow: Color::from_rgba(0.376, 0.804, 1.0, 0.16),
                nav_active_bg: Color::from_rgba(1.0, 1.0, 1.0, 0.11),
                pill_grad_top: Color::from_rgba(0.38, 0.80, 1.0, 0.22),
                pill_grad_bottom: Color::from_rgba(0.24, 0.58, 0.86, 0.10),
                pill_rim: Color::from_rgba(0.70, 0.90, 1.0, 0.18),
                pill_shadow_alpha: 0.20,
                nav_indicator: Color::from_rgb8(96, 205, 255),
                accent: Color::from_rgb8(96, 205, 255),
                accent_bright: Color::from_rgb8(148, 224, 255),
                primary_btn_bg: Color::from_rgb8(76, 194, 255),
                primary_btn_fg: Color::from_rgb8(10, 20, 26),
                text_primary: Color::from_rgba(1.0, 1.0, 1.0, 0.96),
                text_secondary: Color::from_rgb8(166, 176, 191),
                text_muted: Color::from_rgb8(116, 126, 140),
                success: Color::from_rgb8(54, 211, 153),
                danger: Color::from_rgb8(255, 114, 114),
                toggle_off_bg: Color::from_rgba(1.0, 1.0, 1.0, 0.09),
                toggle_off_border: Color::from_rgba(1.0, 1.0, 1.0, 0.18),
                toggle_off_knob: Color::from_rgb8(186, 194, 206),
                toggle_on_knob: Color::from_rgb8(10, 20, 26),
                slider_rail: Color::from_rgba(1.0, 1.0, 1.0, 0.16),
                slider_knob_outer: Color::from_rgb8(50, 54, 63),
                slider_knob_inner: Color::from_rgb8(96, 205, 255),
                scrollbar_thumb: Color::from_rgba(1.0, 1.0, 1.0, 0.16),
                scrollbar_thumb_hover: Color::from_rgba(1.0, 1.0, 1.0, 0.34),
                scrollbar_thumb_drag: Color::from_rgb8(96, 205, 255),
            },
            SettingsUiTheme::LiquidGlass if liquid_tone == LiquidGlassTone::Dark => {
                // Apple iOS 26 / macOS Tahoe 深邃液态玻璃：低不透明度深海琉璃基底 + 无白框微沉降层级 + 银蓝光学折射胶囊
                let shell_bg = if transparent_backdrop {
                    Color::from_rgba8(8, 13, 24, (glass_opacity * 0.26).clamp(0.11, 0.28))
                } else {
                    Color::from_rgb8(10, 15, 28)
                };
                let canvas_bg = if transparent_backdrop {
                    Color::from_rgba8(17, 26, 46, (glass_opacity * 0.56).clamp(0.24, 0.56))
                } else {
                    Color::from_rgb8(15, 23, 41)
                };
                Self {
                    kind,
                    is_liquid: true,
                    is_frosted_split: false,
                    is_light: false,
                    shell_bg,
                    sidebar_bg: Color::TRANSPARENT,
                    canvas_bg,
                    canvas_bottom_bg: canvas_bg,
                    card_bg: Color::from_rgba8(255, 255, 255, 0.048),
                    card_hover_bg: Color::from_rgba8(255, 255, 255, 0.085),
                    nested_bg: Color::from_rgba8(8, 12, 22, 0.42),
                    control_bg: Color::from_rgba8(255, 255, 255, 0.075),
                    control_hover_bg: Color::from_rgba8(255, 255, 255, 0.135),
                    card_radius: 18.0,
                    control_radius: 12.0,
                    card_shadow_alpha: 0.22,
                    border_subtle: Color::from_rgba8(190, 214, 255, 0.075),
                    border_divider: Color::from_rgba8(255, 255, 255, 0.035),
                    glass_top_rim: Color::from_rgba8(210, 230, 255, 0.14),
                    glass_bottom_rim: Color::from_rgba8(148, 185, 255, 0.055),
                    active_border: Color::from_rgba(0.49, 0.78, 1.0, 0.52),
                    active_glow: Color::from_rgba8(56, 189, 248, 0.26),
                    nav_active_bg: Color::from_rgba(0.45, 0.65, 1.0, 0.24),
                    pill_grad_top: Color::from_rgba(0.58, 0.72, 1.0, 0.28),
                    pill_grad_bottom: Color::from_rgba(0.29, 0.45, 0.78, 0.16),
                    pill_rim: Color::from_rgba(0.82, 0.90, 1.0, 0.22),
                    pill_shadow_alpha: 0.34,
                    nav_indicator: Color::from_rgb8(125, 211, 252),
                    accent: Color::from_rgb8(56, 189, 248),
                    accent_bright: Color::from_rgb8(204, 236, 255),
                    primary_btn_bg: Color::from_rgb8(37, 130, 238),
                    primary_btn_fg: Color::from_rgb8(248, 250, 252),
                    text_primary: Color::from_rgb8(248, 250, 252),
                    text_secondary: Color::from_rgb8(203, 214, 234),
                    text_muted: Color::from_rgb8(148, 165, 192),
                    success: Color::from_rgb8(34, 197, 94),
                    danger: Color::from_rgb8(239, 68, 68),
                    toggle_off_bg: Color::from_rgba8(255, 255, 255, 0.11),
                    toggle_off_border: Color::from_rgba8(255, 255, 255, 0.12),
                    toggle_off_knob: Color::from_rgb8(196, 206, 222),
                    toggle_on_knob: Color::WHITE,
                    slider_rail: Color::from_rgba8(255, 255, 255, 0.18),
                    slider_knob_outer: Color::WHITE,
                    slider_knob_inner: Color::WHITE,
                    scrollbar_thumb: Color::from_rgba(1.0, 1.0, 1.0, 0.22),
                    scrollbar_thumb_hover: Color::from_rgba(1.0, 1.0, 1.0, 0.44),
                    scrollbar_thumb_drag: Color::from_rgb8(125, 211, 252),
                }
            }
            SettingsUiTheme::LiquidGlass => {
                // Apple iOS 26 澄澈冰晶浅色液态玻璃：高亮冰晶透底 + 无生硬漂白线条 + 亮冰蓝折射胶囊
                let shell_bg = if transparent_backdrop {
                    Color::from_rgba8(236, 243, 254, (glass_opacity * 0.78).clamp(0.46, 0.78))
                } else {
                    Color::from_rgb8(232, 239, 250)
                };
                let canvas_bg = if transparent_backdrop {
                    Color::from_rgba8(248, 251, 255, (glass_opacity * 0.96).clamp(0.56, 0.86))
                } else {
                    Color::from_rgb8(223, 233, 247)
                };
                Self {
                    kind,
                    is_liquid: true,
                    is_frosted_split: false,
                    is_light: true,
                    shell_bg,
                    sidebar_bg: Color::TRANSPARENT,
                    canvas_bg,
                    canvas_bottom_bg: canvas_bg,
                    card_bg: Color::from_rgba8(255, 255, 255, 0.62),
                    card_hover_bg: Color::from_rgba8(255, 255, 255, 0.80),
                    nested_bg: Color::from_rgba8(226, 235, 248, 0.56),
                    control_bg: Color::from_rgba8(255, 255, 255, 0.66),
                    control_hover_bg: Color::from_rgba8(255, 255, 255, 0.88),
                    card_radius: 18.0,
                    control_radius: 12.0,
                    card_shadow_alpha: 0.08,
                    border_subtle: Color::from_rgba(0.55, 0.68, 0.86, 0.24),
                    border_divider: Color::from_rgba(0.06, 0.09, 0.16, 0.05),
                    glass_top_rim: Color::from_rgba8(255, 255, 255, 0.72),
                    glass_bottom_rim: Color::from_rgba(0.45, 0.66, 0.90, 0.16),
                    active_border: Color::from_rgba(0.02, 0.52, 0.78, 0.62),
                    active_glow: Color::from_rgba8(2, 132, 199, 0.18),
                    nav_active_bg: Color::from_rgba(1.0, 1.0, 1.0, 0.72),
                    pill_grad_top: Color::from_rgba(1.0, 1.0, 1.0, 0.90),
                    pill_grad_bottom: Color::from_rgba(0.84, 0.91, 0.99, 0.64),
                    pill_rim: Color::from_rgba(0.40, 0.62, 0.92, 0.28),
                    pill_shadow_alpha: 0.10,
                    nav_indicator: Color::from_rgb8(2, 132, 199),
                    accent: Color::from_rgb8(2, 132, 199),
                    accent_bright: Color::from_rgb8(3, 105, 161),
                    primary_btn_bg: Color::from_rgb8(2, 132, 199),
                    primary_btn_fg: Color::WHITE,
                    text_primary: Color::from_rgb8(10, 16, 28),
                    text_secondary: Color::from_rgb8(36, 48, 68),
                    text_muted: Color::from_rgb8(64, 78, 98),
                    success: Color::from_rgb8(5, 150, 105),
                    danger: Color::from_rgb8(220, 38, 38),
                    toggle_off_bg: Color::from_rgba8(15, 23, 42, 0.12),
                    toggle_off_border: Color::from_rgba8(15, 23, 42, 0.16),
                    toggle_off_knob: Color::from_rgb8(248, 250, 252),
                    toggle_on_knob: Color::WHITE,
                    slider_rail: Color::from_rgba8(15, 23, 42, 0.16),
                    slider_knob_outer: Color::WHITE,
                    slider_knob_inner: Color::from_rgb8(2, 132, 199),
                    scrollbar_thumb: Color::from_rgba(0.06, 0.09, 0.16, 0.22),
                    scrollbar_thumb_hover: Color::from_rgba(0.06, 0.09, 0.16, 0.40),
                    scrollbar_thumb_drag: Color::from_rgb8(2, 132, 199),
                }
            }
            SettingsUiTheme::FrostedSplit if liquid_tone == LiquidGlassTone::Dark => {
                // 磨砂分体·深：左侧真实半透明 Acrylic 透底，右侧 100% 纯净石墨实体工作区（彻底告别亮白玻璃框）
                let shell_bg = if transparent_backdrop {
                    Color::from_rgba8(10, 15, 28, (glass_opacity * 0.56).clamp(0.24, 0.54))
                } else {
                    Color::from_rgb8(11, 16, 28)
                };
                Self {
                    kind,
                    is_liquid: false,
                    is_frosted_split: true,
                    is_light: false,
                    shell_bg,
                    sidebar_bg: Color::TRANSPARENT,
                    canvas_bg: Color::from_rgb8(16, 20, 30),
                    canvas_bottom_bg: Color::from_rgb8(12, 15, 23),
                    card_bg: Color::from_rgb8(23, 28, 41),
                    card_hover_bg: Color::from_rgb8(30, 36, 52),
                    nested_bg: Color::from_rgb8(17, 21, 31),
                    control_bg: Color::from_rgb8(29, 36, 51),
                    control_hover_bg: Color::from_rgb8(39, 47, 67),
                    card_radius: 18.0,
                    control_radius: 11.0,
                    card_shadow_alpha: 0.28,
                    border_subtle: Color::from_rgba(1.0, 1.0, 1.0, 0.045),
                    border_divider: Color::from_rgba(1.0, 1.0, 1.0, 0.025),
                    glass_top_rim: Color::from_rgba8(255, 255, 255, 0.12),
                    glass_bottom_rim: Color::from_rgba(1.0, 1.0, 1.0, 0.03),
                    active_border: Color::from_rgba(0.388, 0.569, 1.0, 0.48),
                    active_glow: Color::from_rgba(0.231, 0.510, 0.965, 0.22),
                    nav_active_bg: Color::from_rgba(0.38, 0.58, 1.0, 0.24),
                    pill_grad_top: Color::from_rgba(0.52, 0.69, 1.0, 0.28),
                    pill_grad_bottom: Color::from_rgba(0.24, 0.42, 0.80, 0.15),
                    pill_rim: Color::from_rgba(0.75, 0.87, 1.0, 0.19),
                    pill_shadow_alpha: 0.30,
                    nav_indicator: Color::from_rgb8(96, 165, 250),
                    accent: Color::from_rgb8(59, 130, 246),
                    accent_bright: Color::from_rgb8(168, 212, 255),
                    primary_btn_bg: Color::from_rgb8(59, 130, 246),
                    primary_btn_fg: Color::WHITE,
                    text_primary: Color::from_rgb8(244, 247, 252),
                    text_secondary: Color::from_rgb8(168, 179, 198),
                    text_muted: Color::from_rgb8(116, 130, 152),
                    success: Color::from_rgb8(34, 197, 94),
                    danger: Color::from_rgb8(239, 68, 68),
                    toggle_off_bg: Color::from_rgba(1.0, 1.0, 1.0, 0.11),
                    toggle_off_border: Color::from_rgba(1.0, 1.0, 1.0, 0.08),
                    toggle_off_knob: Color::from_rgb8(176, 186, 204),
                    toggle_on_knob: Color::WHITE,
                    slider_rail: Color::from_rgba(1.0, 1.0, 1.0, 0.14),
                    slider_knob_outer: Color::WHITE,
                    slider_knob_inner: Color::WHITE,
                    scrollbar_thumb: Color::from_rgba(1.0, 1.0, 1.0, 0.18),
                    scrollbar_thumb_hover: Color::from_rgba(1.0, 1.0, 1.0, 0.36),
                    scrollbar_thumb_drag: Color::from_rgb8(96, 165, 250),
                }
            }
            SettingsUiTheme::FrostedSplit => {
                // 磨砂分体·浅：左栏透出浅色冰晶磨砂模糊，右侧 100% 实体纯净瓷白工作区（无硬白边）
                let shell_bg = if transparent_backdrop {
                    Color::from_rgba8(236, 243, 254, (glass_opacity * 0.62).clamp(0.30, 0.56))
                } else {
                    Color::from_rgb8(232, 239, 250)
                };
                Self {
                    kind,
                    is_liquid: false,
                    is_frosted_split: true,
                    is_light: true,
                    shell_bg,
                    sidebar_bg: Color::TRANSPARENT,
                    canvas_bg: Color::from_rgb8(248, 250, 253),
                    canvas_bottom_bg: Color::from_rgb8(242, 245, 250),
                    card_bg: Color::from_rgb8(255, 255, 255),
                    card_hover_bg: Color::from_rgb8(249, 251, 255),
                    nested_bg: Color::from_rgb8(238, 243, 250),
                    control_bg: Color::from_rgb8(236, 241, 248),
                    control_hover_bg: Color::from_rgb8(226, 233, 244),
                    card_radius: 18.0,
                    control_radius: 11.0,
                    card_shadow_alpha: 0.055,
                    border_subtle: Color::from_rgba(0.06, 0.09, 0.16, 0.06),
                    border_divider: Color::from_rgba(0.06, 0.09, 0.16, 0.045),
                    glass_top_rim: Color::from_rgba8(255, 255, 255, 0.72),
                    glass_bottom_rim: Color::from_rgba(0.45, 0.66, 0.90, 0.14),
                    active_border: Color::from_rgba(0.145, 0.388, 0.922, 0.52),
                    active_glow: Color::from_rgba8(37, 99, 235, 0.16),
                    nav_active_bg: Color::from_rgba(1.0, 1.0, 1.0, 0.78),
                    pill_grad_top: Color::from_rgba(1.0, 1.0, 1.0, 0.96),
                    pill_grad_bottom: Color::from_rgba(0.88, 0.93, 1.0, 0.76),
                    pill_rim: Color::from_rgba(0.24, 0.45, 0.90, 0.24),
                    pill_shadow_alpha: 0.09,
                    nav_indicator: Color::from_rgb8(37, 99, 235),
                    accent: Color::from_rgb8(37, 99, 235),
                    accent_bright: Color::from_rgb8(29, 78, 216),
                    primary_btn_bg: Color::from_rgb8(37, 99, 235),
                    primary_btn_fg: Color::WHITE,
                    text_primary: Color::from_rgb8(15, 23, 42),
                    text_secondary: Color::from_rgb8(51, 65, 85),
                    text_muted: Color::from_rgb8(100, 116, 139),
                    success: Color::from_rgb8(5, 150, 105),
                    danger: Color::from_rgb8(220, 38, 38),
                    toggle_off_bg: Color::from_rgba8(15, 23, 42, 0.13),
                    toggle_off_border: Color::from_rgba8(15, 23, 42, 0.16),
                    toggle_off_knob: Color::WHITE,
                    toggle_on_knob: Color::WHITE,
                    slider_rail: Color::from_rgba8(15, 23, 42, 0.16),
                    slider_knob_outer: Color::WHITE,
                    slider_knob_inner: Color::from_rgb8(37, 99, 235),
                    scrollbar_thumb: Color::from_rgba(0.06, 0.09, 0.16, 0.20),
                    scrollbar_thumb_hover: Color::from_rgba(0.06, 0.09, 0.16, 0.38),
                    scrollbar_thumb_drag: Color::from_rgb8(37, 99, 235),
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
            is_frosted_split: if t >= 0.5 {
                b.is_frosted_split
            } else {
                a.is_frosted_split
            },
            is_light: if t >= 0.5 { b.is_light } else { a.is_light },
            glass_top_rim: mix(a.glass_top_rim, b.glass_top_rim),
            glass_bottom_rim: mix(a.glass_bottom_rim, b.glass_bottom_rim),
            shell_bg: mix(a.shell_bg, b.shell_bg),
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
            pill_grad_top: mix(a.pill_grad_top, b.pill_grad_top),
            pill_grad_bottom: mix(a.pill_grad_bottom, b.pill_grad_bottom),
            pill_rim: mix(a.pill_rim, b.pill_rim),
            pill_shadow_alpha: mix_f(a.pill_shadow_alpha, b.pill_shadow_alpha),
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
            scrollbar_thumb: mix(a.scrollbar_thumb, b.scrollbar_thumb),
            scrollbar_thumb_hover: mix(a.scrollbar_thumb_hover, b.scrollbar_thumb_hover),
            scrollbar_thumb_drag: mix(a.scrollbar_thumb_drag, b.scrollbar_thumb_drag),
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
        assert!((dark.shell_bg.a - 0.117).abs() < 0.001);
        assert!((dark.canvas_bg.a - 0.252).abs() < 0.001);
        assert!(dark.shell_bg.a < dark.canvas_bg.a);
        assert!((light.canvas_bg.a - 0.86).abs() < 0.001);

        // Dark liquid glass must never expose harsh white wireframes
        assert!(dark.border_subtle.a <= 0.10);
        assert!(dark.glass_top_rim.a <= 0.18);
        assert!(dark.pill_grad_top.a > dark.pill_grad_bottom.a);

        let midpoint = ThemeTokens::lerp(dark, light, 0.5);
        assert!(midpoint.is_liquid && midpoint.is_light);
        assert!(!ThemeTokens::lerp(dark, light, 0.49).is_light);
        assert!((midpoint.glass_top_rim.a - 0.43).abs() < 0.01);

        let fallback = ThemeTokens::for_settings(kind, LiquidGlassTone::Light, 0.45, false);
        assert_eq!(fallback.shell_bg, Color::from_rgb8(232, 239, 250));
        assert_eq!(fallback.canvas_bg, Color::from_rgb8(223, 233, 247));
        assert_eq!(
            ThemeTokens::for_theme(kind).canvas_bg,
            Color::from_rgb8(15, 23, 41)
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
            gpu.shell_bg.a < 0.70,
            "frosted shell should stay translucent in GPU mode"
        );
        assert!(gpu.card_bg.r > gpu.canvas_bg.r && gpu.card_bg.b > gpu.nested_bg.b);

        let sw = ThemeTokens::for_settings(
            SettingsUiTheme::PureBlack,
            LiquidGlassTone::Dark,
            0.68,
            false,
        );
        assert_eq!(sw.shell_bg.a, 1.0);
        assert_eq!(sw.canvas_bg, Color::BLACK);
    }

    #[test]
    fn frosted_split_keeps_translucent_sidebar_and_opaque_solid_canvas() {
        for tone in [LiquidGlassTone::Dark, LiquidGlassTone::Light] {
            let tokens = ThemeTokens::for_settings(SettingsUiTheme::FrostedSplit, tone, 0.68, true);
            assert!(tokens.is_frosted_split);
            assert!(
                !tokens.is_liquid,
                "FrostedSplit right canvas must stay solid without harsh glass wireframes"
            );
            assert!(
                tokens.shell_bg.a < 0.60,
                "left frosted sidebar must reveal blurred desktop beneath"
            );
            assert_eq!(tokens.sidebar_bg, Color::TRANSPARENT);
            assert_eq!(tokens.canvas_bg.a, 1.0);
            assert_eq!(tokens.card_bg.a, 1.0);
            assert_eq!(tokens.is_light, tone == LiquidGlassTone::Light);
        }
    }
}
