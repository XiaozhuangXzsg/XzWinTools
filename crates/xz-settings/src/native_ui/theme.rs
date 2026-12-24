use xz_core::{CoreThemeFamily, LiquidGlassTone, SettingsUiTheme};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Rgba {
    pub const fn hex(rgb: u32, a: f32) -> Self {
        Self {
            r: ((rgb >> 16) & 0xFF) as f32 / 255.0,
            g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
            b: (rgb & 0xFF) as f32 / 255.0,
            a,
        }
    }

    pub const fn rgb(rgb: u32) -> Self {
        Self::hex(rgb, 1.0)
    }

    pub const fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    pub fn arr(self) -> [f32; 4] {
        [self.r, self.g, self.b, self.a]
    }

    pub fn lerp(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        Self {
            r: self.r + (other.r - self.r) * t,
            g: self.g + (other.g - self.g) * t,
            b: self.b + (other.b - self.b) * t,
            a: self.a + (other.a - self.a) * t,
        }
    }

    #[cfg(windows)]
    pub fn d2d(self) -> windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
        windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
            r: self.r,
            g: self.g,
            b: self.b,
            a: self.a,
        }
    }
}

fn blend_wallpaper(base_rgb: u32, wallpaper_rgb: Option<u32>, weight: f32, alpha: f32) -> Rgba {
    let base = Rgba::hex(base_rgb, alpha);
    let Some(wp) = wallpaper_rgb else {
        return base;
    };
    let wp_c = Rgba::hex(wp, alpha);
    let w = weight.clamp(0.0, 0.35);
    Rgba {
        r: base.r * (1.0 - w) + wp_c.r * w,
        g: base.g * (1.0 - w) + wp_c.g * w,
        b: base.b * (1.0 - w) + wp_c.b * w,
        a: alpha,
    }
}

/// 纯原生 Win32 + DirectComposition 设置中心色板（左 208px 实时磨砂/液态折射 · 右直切纯实体）
#[derive(Clone, Copy, Debug)]
pub struct NativeTheme {
    pub family: CoreThemeFamily,
    pub is_light: bool,
    pub is_liquid: bool,
    // 左侧 208px 实时 GPU 背景参数
    pub sidebar_tint: Rgba,
    pub sidebar_rim_top: Rgba,
    pub sidebar_rim_bottom: Rgba,
    pub sidebar_blur_sigma: f32,
    pub sidebar_saturation: f32,
    pub sidebar_ior: f32,
    pub sidebar_dispersion: f32,
    pub sidebar_divider: Rgba,
    pub nav_active_fill: Rgba,
    pub nav_active_border: Rgba,
    pub nav_hover_fill: Rgba,
    pub nav_text_active: Rgba,
    pub nav_text_inactive: Rgba,
    pub nav_text_shadow: Rgba,
    // 右侧全高无缝直切纯实体画布
    pub canvas_bg: Rgba,
    pub card_bg: Rgba,
    pub card_border: Rgba,
    pub card_top_highlight: Rgba,
    pub row_hover_bg: Rgba,
    pub row_divider: Rgba,
    // 控件与文字
    pub control_bg: Rgba,
    pub control_hover_bg: Rgba,
    pub control_border: Rgba,
    pub segment_track: Rgba,
    pub segment_thumb: Rgba,
    pub segment_thumb_border: Rgba,
    pub badge_bg: Rgba,
    pub pressed_overlay: Rgba,
    pub popup_bg: Rgba,
    pub popup_border: Rgba,
    pub accent: Rgba,
    pub accent_fill: Rgba,
    pub accent_soft: Rgba,
    pub link_blue: Rgba,
    pub text_primary: Rgba,
    pub text_secondary: Rgba,
    pub text_muted: Rgba,
    pub toggle_off_bg: Rgba,
    pub toggle_knob: Rgba,
    pub slider_track: Rgba,
    pub success: Rgba,
    pub danger: Rgba,
    pub close_hover_bg: Rgba,
}

impl NativeTheme {
    pub fn resolve(
        ui_theme: SettingsUiTheme,
        tone: LiquidGlassTone,
        glass_opacity: f32,
        system_light: bool,
        wallpaper_rgb: Option<u32>,
    ) -> Self {
        let family = ui_theme.core_family();
        let is_light = family != CoreThemeFamily::PureBlack && tone.resolve_is_light(system_light);
        let op = glass_opacity.clamp(0.45, 0.92);

        match (family, is_light) {
            // 1. 极夜纯黑：左栏深暗微透磨砂，右侧纯正 OLED #000000 实体
            (CoreThemeFamily::PureBlack, _) => Self {
                family,
                is_light: false,
                is_liquid: false,
                sidebar_tint: Rgba::hex(0x090A0E, (op * 0.72).clamp(0.42, 0.68)),
                sidebar_rim_top: Rgba::hex(0xFFFFFF, 0.05),
                sidebar_rim_bottom: Rgba::hex(0xFFFFFF, 0.02),
                sidebar_blur_sigma: 6.8,
                sidebar_saturation: 1.18,
                sidebar_ior: 1.0,
                sidebar_dispersion: 0.0,
                sidebar_divider: Rgba::hex(0xFFFFFF, 0.06),
                nav_active_fill: Rgba::hex(0xFFFFFF, 0.10),
                nav_active_border: Rgba::hex(0xFFFFFF, 0.0),
                nav_hover_fill: Rgba::hex(0xFFFFFF, 0.055),
                nav_text_active: Rgba::hex(0xEEF1F7, 0.96),
                nav_text_inactive: Rgba::hex(0xADB4C2, 0.90),
                nav_text_shadow: Rgba::hex(0x000000, 0.0),
                canvas_bg: Rgba::rgb(0x000000),
                card_bg: Rgba::rgb(0x101216),
                card_border: Rgba::hex(0xFFFFFF, 0.07),
                card_top_highlight: Rgba::hex(0xFFFFFF, 0.045),
                row_hover_bg: Rgba::hex(0xFFFFFF, 0.045),
                row_divider: Rgba::hex(0xFFFFFF, 0.065),
                control_bg: Rgba::rgb(0x1B1E25),
                control_hover_bg: Rgba::rgb(0x252933),
                control_border: Rgba::hex(0xFFFFFF, 0.11),
                segment_track: Rgba::hex(0xFFFFFF, 0.065),
                segment_thumb: Rgba::rgb(0x282D38),
                segment_thumb_border: Rgba::hex(0xFFFFFF, 0.12),
                badge_bg: Rgba::hex(0xFFFFFF, 0.08),
                pressed_overlay: Rgba::hex(0x000000, 0.22),
                popup_bg: Rgba::rgb(0x181B22),
                popup_border: Rgba::hex(0xFFFFFF, 0.14),
                accent: Rgba::rgb(0x0A84FF),
                accent_fill: Rgba::rgb(0x0974DF),
                accent_soft: Rgba::hex(0x0A84FF, 0.18),
                link_blue: Rgba::rgb(0x4DA3FF),
                text_primary: Rgba::rgb(0xF5F6FA),
                text_secondary: Rgba::rgb(0xA8B1C0),
                text_muted: Rgba::rgb(0x848E9F),
                toggle_off_bg: Rgba::rgb(0x383C46),
                toggle_knob: Rgba::rgb(0xFFFFFF),
                slider_track: Rgba::hex(0xFFFFFF, 0.16),
                success: Rgba::rgb(0x30D158),
                danger: Rgba::rgb(0xFF453A),
                close_hover_bg: Rgba::rgb(0xE81123),
            },
            // 2. 新版液态玻璃 · 深：左栏与灵动岛完全同源清澈中性折射，右侧 Apple 深蓝石墨实体阶梯
            (CoreThemeFamily::LiquidGlass, false) => Self {
                family,
                is_light: false,
                is_liquid: true,
                sidebar_tint: blend_wallpaper(
                    0x161920,
                    wallpaper_rgb,
                    0.12,
                    (op * 0.28).clamp(0.06, 0.22),
                ),
                sidebar_rim_top: Rgba::hex(0xFFFFFF, 0.20),
                sidebar_rim_bottom: Rgba::hex(0xFFFFFF, 0.06),
                sidebar_blur_sigma: 3.3,
                sidebar_saturation: 1.32,
                sidebar_ior: 1.48,
                sidebar_dispersion: 0.14,
                sidebar_divider: Rgba::hex(0xFFFFFF, 0.075),
                nav_active_fill: Rgba::hex(0xFFFFFF, 0.14),
                nav_active_border: Rgba::hex(0xFFFFFF, 0.0),
                nav_hover_fill: Rgba::hex(0xFFFFFF, 0.075),
                nav_text_active: Rgba::hex(0xF4F7FC, 0.98),
                nav_text_inactive: Rgba::hex(0xCCD5E3, 0.92),
                nav_text_shadow: Rgba::hex(0x000000, 0.36),
                canvas_bg: Rgba::rgb(0x0F131C),
                card_bg: Rgba::rgb(0x171E2C),
                card_border: Rgba::hex(0xB8D8FF, 0.10),
                card_top_highlight: Rgba::hex(0xBAE6FD, 0.08),
                row_hover_bg: Rgba::hex(0xFFFFFF, 0.045),
                row_divider: Rgba::hex(0xB8D8FF, 0.07),
                control_bg: Rgba::rgb(0x1F2A3E),
                control_hover_bg: Rgba::rgb(0x2A3852),
                control_border: Rgba::hex(0xB8D8FF, 0.15),
                segment_track: Rgba::hex(0x0A0E17, 0.55),
                segment_thumb: Rgba::rgb(0x2B3A54),
                segment_thumb_border: Rgba::hex(0xBAE6FD, 0.18),
                badge_bg: Rgba::hex(0xB8D8FF, 0.10),
                pressed_overlay: Rgba::hex(0x000000, 0.22),
                popup_bg: Rgba::rgb(0x1B2435),
                popup_border: Rgba::hex(0xB8D8FF, 0.20),
                accent: Rgba::rgb(0x0A84FF),
                accent_fill: Rgba::rgb(0x0974DF),
                accent_soft: Rgba::hex(0x0A84FF, 0.20),
                link_blue: Rgba::rgb(0x52A8FF),
                text_primary: Rgba::rgb(0xF4F7FD),
                text_secondary: Rgba::rgb(0xB0C1DA),
                text_muted: Rgba::rgb(0x889AB5),
                toggle_off_bg: Rgba::rgb(0x36445C),
                toggle_knob: Rgba::rgb(0xFFFFFF),
                slider_track: Rgba::hex(0xB8D8FF, 0.20),
                success: Rgba::rgb(0x30D158),
                danger: Rgba::rgb(0xFF453A),
                close_hover_bg: Rgba::rgb(0xE81123),
            },
            // 3. 新版液态玻璃 · 浅：左栏与灵动岛完全同源清澈冰晶折射，右侧 Apple 冰瓷实体阶梯
            (CoreThemeFamily::LiquidGlass, true) => Self {
                family,
                is_light: true,
                is_liquid: true,
                sidebar_tint: blend_wallpaper(
                    0xEEF3F9,
                    wallpaper_rgb,
                    0.10,
                    (op * 0.30).clamp(0.08, 0.22),
                ),
                sidebar_rim_top: Rgba::hex(0xFFFFFF, 0.36),
                sidebar_rim_bottom: Rgba::hex(0x42474E, 0.09),
                sidebar_blur_sigma: 3.3,
                sidebar_saturation: 1.28,
                sidebar_ior: 1.48,
                sidebar_dispersion: 0.14,
                sidebar_divider: Rgba::hex(0x0F172A, 0.075),
                nav_active_fill: Rgba::hex(0xFFFFFF, 0.68),
                nav_active_border: Rgba::hex(0x0F172A, 0.0),
                nav_hover_fill: Rgba::hex(0xFFFFFF, 0.40),
                nav_text_active: Rgba::hex(0x121824, 0.96),
                nav_text_inactive: Rgba::hex(0x3A4456, 0.92),
                nav_text_shadow: Rgba::hex(0xFFFFFF, 0.45),
                canvas_bg: Rgba::rgb(0xF1F5FB),
                card_bg: Rgba::rgb(0xFFFFFF),
                card_border: Rgba::hex(0x1D4ED8, 0.08),
                card_top_highlight: Rgba::hex(0xFFFFFF, 0.92),
                row_hover_bg: Rgba::hex(0x0F172A, 0.03),
                row_divider: Rgba::hex(0x0F172A, 0.06),
                control_bg: Rgba::rgb(0xECF1F9),
                control_hover_bg: Rgba::rgb(0xE1E9F6),
                control_border: Rgba::hex(0x0F172A, 0.11),
                segment_track: Rgba::hex(0x0F172A, 0.055),
                segment_thumb: Rgba::rgb(0xFFFFFF),
                segment_thumb_border: Rgba::hex(0x0F172A, 0.08),
                badge_bg: Rgba::hex(0x0F172A, 0.055),
                pressed_overlay: Rgba::hex(0x0F172A, 0.08),
                popup_bg: Rgba::rgb(0xFFFFFF),
                popup_border: Rgba::hex(0x0F172A, 0.13),
                accent: Rgba::rgb(0x007AFF),
                accent_fill: Rgba::rgb(0x0071EC),
                accent_soft: Rgba::hex(0x007AFF, 0.12),
                link_blue: Rgba::rgb(0x0062CE),
                text_primary: Rgba::rgb(0x151B28),
                text_secondary: Rgba::rgb(0x475569),
                text_muted: Rgba::rgb(0x5B6678),
                toggle_off_bg: Rgba::rgb(0xCBD5E1),
                toggle_knob: Rgba::rgb(0xFFFFFF),
                slider_track: Rgba::hex(0x0F172A, 0.13),
                success: Rgba::rgb(0x1F9D55),
                danger: Rgba::rgb(0xD92D20),
                close_hover_bg: Rgba::rgb(0xE81123),
            },
            // 4. 琉璃磨砂 · 深（默认）：左栏柔和磨砂透背景，右侧 macOS 深曜石墨三层阶梯
            (CoreThemeFamily::LiuliFrosted, false) => Self {
                family,
                is_light: false,
                is_liquid: false,
                sidebar_tint: blend_wallpaper(
                    0x1E1D21,
                    wallpaper_rgb,
                    0.14,
                    (op * 0.54).clamp(0.28, 0.50),
                ),
                sidebar_rim_top: Rgba::hex(0xFFFFFF, 0.04),
                sidebar_rim_bottom: Rgba::hex(0xFFFFFF, 0.01),
                sidebar_blur_sigma: 7.2,
                sidebar_saturation: 1.28,
                sidebar_ior: 1.0,
                sidebar_dispersion: 0.0,
                sidebar_divider: Rgba::hex(0xFFFFFF, 0.065),
                nav_active_fill: Rgba::hex(0xFFFFFF, 0.11),
                nav_active_border: Rgba::hex(0xFFFFFF, 0.0),
                nav_hover_fill: Rgba::hex(0xFFFFFF, 0.06),
                nav_text_active: Rgba::hex(0xEDF0F6, 0.96),
                nav_text_inactive: Rgba::hex(0xAEB5C2, 0.90),
                nav_text_shadow: Rgba::hex(0x000000, 0.16),
                canvas_bg: Rgba::rgb(0x14161B),
                card_bg: Rgba::rgb(0x1C1F26),
                card_border: Rgba::hex(0xFFFFFF, 0.06),
                card_top_highlight: Rgba::hex(0xFFFFFF, 0.055),
                row_hover_bg: Rgba::hex(0xFFFFFF, 0.04),
                row_divider: Rgba::hex(0xFFFFFF, 0.065),
                control_bg: Rgba::rgb(0x262A34),
                control_hover_bg: Rgba::rgb(0x313643),
                control_border: Rgba::hex(0xFFFFFF, 0.11),
                segment_track: Rgba::hex(0x000000, 0.28),
                segment_thumb: Rgba::rgb(0x343946),
                segment_thumb_border: Rgba::hex(0xFFFFFF, 0.12),
                badge_bg: Rgba::hex(0xFFFFFF, 0.075),
                pressed_overlay: Rgba::hex(0x000000, 0.22),
                popup_bg: Rgba::rgb(0x21242D),
                popup_border: Rgba::hex(0xFFFFFF, 0.14),
                accent: Rgba::rgb(0x0A84FF),
                accent_fill: Rgba::rgb(0x0974DF),
                accent_soft: Rgba::hex(0x0A84FF, 0.18),
                link_blue: Rgba::rgb(0x4DA3FF),
                text_primary: Rgba::rgb(0xF5F6FA),
                text_secondary: Rgba::rgb(0xA7B0C0),
                text_muted: Rgba::rgb(0x8892A4),
                toggle_off_bg: Rgba::rgb(0x3E434F),
                toggle_knob: Rgba::rgb(0xFFFFFF),
                slider_track: Rgba::hex(0xFFFFFF, 0.16),
                success: Rgba::rgb(0x30D158),
                danger: Rgba::rgb(0xFF453A),
                close_hover_bg: Rgba::rgb(0xE81123),
            },
            // 5. 琉璃磨砂 · 浅：左栏柔雾冰瓷透背景，右侧 macOS 经典 #F3F4F7 / #FFFFFF 分组阶梯
            (CoreThemeFamily::LiuliFrosted, true) => Self {
                family,
                is_light: true,
                is_liquid: false,
                sidebar_tint: blend_wallpaper(
                    0xEDF1F7,
                    wallpaper_rgb,
                    0.10,
                    (op * 0.66).clamp(0.36, 0.60),
                ),
                sidebar_rim_top: Rgba::hex(0xFFFFFF, 0.60),
                sidebar_rim_bottom: Rgba::hex(0x000000, 0.02),
                sidebar_blur_sigma: 7.2,
                sidebar_saturation: 1.22,
                sidebar_ior: 1.0,
                sidebar_dispersion: 0.0,
                sidebar_divider: Rgba::hex(0x0F172A, 0.08),
                nav_active_fill: Rgba::hex(0xFFFFFF, 0.64),
                nav_active_border: Rgba::hex(0x0F172A, 0.0),
                nav_hover_fill: Rgba::hex(0xFFFFFF, 0.36),
                nav_text_active: Rgba::hex(0x1A202C, 0.94),
                nav_text_inactive: Rgba::hex(0x4B5362, 0.90),
                nav_text_shadow: Rgba::hex(0xFFFFFF, 0.24),
                canvas_bg: Rgba::rgb(0xF3F4F7),
                card_bg: Rgba::rgb(0xFFFFFF),
                card_border: Rgba::hex(0x0F172A, 0.065),
                card_top_highlight: Rgba::hex(0xFFFFFF, 0.88),
                row_hover_bg: Rgba::hex(0x0F172A, 0.03),
                row_divider: Rgba::hex(0x0F172A, 0.06),
                control_bg: Rgba::rgb(0xF0F2F6),
                control_hover_bg: Rgba::rgb(0xE5E8F0),
                control_border: Rgba::hex(0x0F172A, 0.11),
                segment_track: Rgba::hex(0x0F172A, 0.055),
                segment_thumb: Rgba::rgb(0xFFFFFF),
                segment_thumb_border: Rgba::hex(0x0F172A, 0.08),
                badge_bg: Rgba::hex(0x0F172A, 0.055),
                pressed_overlay: Rgba::hex(0x0F172A, 0.08),
                popup_bg: Rgba::rgb(0xFFFFFF),
                popup_border: Rgba::hex(0x0F172A, 0.12),
                accent: Rgba::rgb(0x007AFF),
                accent_fill: Rgba::rgb(0x0071EC),
                accent_soft: Rgba::hex(0x007AFF, 0.12),
                link_blue: Rgba::rgb(0x0062CE),
                text_primary: Rgba::rgb(0x1D1D1F),
                text_secondary: Rgba::rgb(0x525866),
                text_muted: Rgba::rgb(0x616876),
                toggle_off_bg: Rgba::rgb(0xCBD2DC),
                toggle_knob: Rgba::rgb(0xFFFFFF),
                slider_track: Rgba::hex(0x0F172A, 0.13),
                success: Rgba::rgb(0x1F9D55),
                danger: Rgba::rgb(0xD92D20),
                close_hover_bg: Rgba::rgb(0xE81123),
            },
        }
    }

    /// 将左侧栏 GPU 材质参数与灵动岛主岛（`xz_render::liuli::resolve_liuli_surface`）完全拉齐，
    /// 保证「液态玻璃」与「琉璃磨砂」左栏的实时背景通透度、模糊度、动态壁纸取色与柔边高光同源一致。
    #[cfg(windows)]
    pub fn sync_island_glass_surface(
        &mut self,
        p: &xz_core::PersonalizationConfig,
        palette: &xz_core::WallpaperPalette,
    ) {
        let is_pure_black = self.family == CoreThemeFamily::PureBlack;
        let liuli = xz_render::liuli::resolve_liuli_surface(
            self.is_light,
            is_pure_black,
            p.liuli_glass_opacity,
            p.liuli_rim_glow,
            p.liuli_dynamic_color,
            palette,
        );
        match self.family {
            CoreThemeFamily::LiquidGlass => {
                // 严格对齐 renderer.rs 主岛液态玻璃参数，实时响应用户液态玻璃不透明度与折射度
                self.sidebar_tint = Rgba {
                    r: liuli.acrylic_tint.r,
                    g: liuli.acrylic_tint.g,
                    b: liuli.acrylic_tint.b,
                    a: xz_render::liquid_shader::liquid_glass_tint_alpha(
                        p.liquid_glass_opacity,
                        self.is_light,
                    ),
                };
                let optics = xz_render::liquid_shader::resolve_liquid_optics(
                    p.effective_liquid_glass_engine(),
                    p.liuli_blur_strength,
                    p.glass_refraction,
                );
                self.sidebar_blur_sigma = optics.blur_sigma;
                self.sidebar_saturation = p.liuli_saturation.clamp(1.12, 2.05);
                self.sidebar_ior = optics.ior;
                self.sidebar_dispersion = optics.dispersion;
                self.sidebar_rim_top = Rgba {
                    r: liuli.rim_top.r,
                    g: liuli.rim_top.g,
                    b: liuli.rim_top.b,
                    a: (liuli.rim_top.a * 0.65).clamp(0.0, 0.46),
                };
                self.sidebar_rim_bottom = Rgba {
                    r: liuli.rim_bottom.r,
                    g: liuli.rim_bottom.g,
                    b: liuli.rim_bottom.b,
                    a: (liuli.rim_bottom.a * 0.60).clamp(0.0, 0.34),
                };
            }
            CoreThemeFamily::LiuliFrosted => {
                // 与灵动岛琉璃磨砂同源：高刷实时模糊桌面内容 + 动态壁纸琉璃底色
                self.sidebar_tint = Rgba {
                    r: liuli.acrylic_tint.r,
                    g: liuli.acrylic_tint.g,
                    b: liuli.acrylic_tint.b,
                    a: (liuli.acrylic_tint.a * 0.86).clamp(0.24, 0.66),
                };
                self.sidebar_blur_sigma =
                    ((p.liuli_blur_strength - 4.0) / 32.0 * 5.2 + 3.4).clamp(3.0, 8.8);
                self.sidebar_saturation = p.liuli_saturation.clamp(1.08, 1.85);
                self.sidebar_ior = 1.0;
                self.sidebar_dispersion = 0.0;
                self.sidebar_rim_top = Rgba::hex(0xFFFFFF, if self.is_light { 0.14 } else { 0.03 });
                self.sidebar_rim_bottom = Rgba::hex(0xFFFFFF, 0.01);
            }
            CoreThemeFamily::PureBlack => {
                self.sidebar_tint =
                    Rgba::hex(0x090A0E, (p.liuli_glass_opacity * 0.82).clamp(0.42, 0.72));
                self.sidebar_blur_sigma =
                    ((p.liuli_blur_strength - 4.0) / 32.0 * 5.2 + 3.6).clamp(3.2, 8.8);
                self.sidebar_saturation = 1.15;
                self.sidebar_ior = 1.0;
                self.sidebar_dispersion = 0.0;
                self.sidebar_rim_top = Rgba::hex(0xFFFFFF, 0.03);
                self.sidebar_rim_bottom = Rgba::hex(0xFFFFFF, 0.01);
            }
        }
    }

    /// 带滞回防闪烁的左栏文字极性判定：`luma > 0.56` 切深墨字，`luma < 0.44` 切冰白字。
    pub fn resolve_sidebar_dark_ink(luma: f32, prev_dark_ink: bool) -> bool {
        let luma = luma.clamp(0.0, 1.0);
        if prev_dark_ink {
            luma >= 0.44
        } else {
            luma > 0.56
        }
    }

    /// 根据左栏背后实时采样桌面亮度 `luma`（0.0..=1.0）与滞回极性 `dark_ink`，
    /// 对「液态玻璃」与「琉璃磨砂」左栏统一执行智能反色自适应（通透优先）：
    /// - 亮色/纯白背景：自动转为深岩墨文字、清澈柔白薄雾底膜与柔和深色胶囊；
    /// - 暗色背景：自动转为冰白文字、清澈暗雾底膜与柔和亮白胶囊。
    pub fn apply_adaptive_sidebar_legibility(&mut self, luma: f32, dark_ink: bool) {
        if self.family == CoreThemeFamily::PureBlack {
            return;
        }
        let luma = luma.clamp(0.0, 1.0);
        if dark_ink {
            // 纯白或高亮度背景：文字与图标切换为高对比深岩墨色，底膜保持清澈浅雾不发脏
            let mid_boost = ((0.68 - luma) / 0.24).clamp(0.0, 1.0);
            self.nav_text_active = Rgba::hex(0x0F172A, 0.96);
            self.nav_text_inactive = Rgba::hex(0x1E293B, 0.84);
            self.nav_text_shadow = Rgba::hex(0xFFFFFF, 0.30 + mid_boost * 0.14);
            self.nav_active_fill = Rgba::hex(0x0F172A, 0.10 + mid_boost * 0.03);
            self.nav_active_border = if self.is_liquid {
                Rgba::hex(0x0F172A, 0.10)
            } else {
                Rgba::hex(0x0F172A, 0.0)
            };
            self.nav_hover_fill = Rgba::hex(0x0F172A, 0.055);
            let light_mist = Rgba::hex(0xF5F8FC, 1.0);
            if self.is_liquid {
                let target_a = (self.sidebar_tint.a + mid_boost * 0.06).clamp(0.0, 0.68);
                self.sidebar_tint = self.sidebar_tint.lerp(light_mist, 0.72);
                self.sidebar_tint.a = target_a;
            } else {
                // 琉璃磨砂在纯白背景上转译为清透冰雾，绝不蒙出浑浊脏灰或过白乳雾
                let target_a = (0.26 + mid_boost * 0.14).clamp(0.24, 0.40);
                self.sidebar_tint = self.sidebar_tint.lerp(light_mist, 0.70);
                self.sidebar_tint.a = target_a;
            }
        } else {
            // 暗色背景：文字与图标切换为清晰冰白/柔银，深色背景绝不发白发灰
            let mid_boost = ((luma - 0.30) / 0.26).clamp(0.0, 1.0);
            self.nav_text_active = Rgba::hex(0xF4F7FC, 0.96);
            self.nav_text_inactive = Rgba::hex(0xCBD5E1, 0.88);
            self.nav_text_shadow = Rgba::hex(0x000000, 0.24 + mid_boost * 0.12);
            self.nav_active_fill = Rgba::hex(0xFFFFFF, 0.13 + mid_boost * 0.03);
            self.nav_active_border = if self.is_liquid {
                Rgba::hex(0xFFFFFF, 0.12)
            } else {
                Rgba::hex(0xFFFFFF, 0.0)
            };
            self.nav_hover_fill = Rgba::hex(0xFFFFFF, 0.07);
            let dark_mist = Rgba::hex(0x0A0E16, 1.0);
            if self.is_light || mid_boost > 0.04 || self.sidebar_tint.r > 0.35 {
                if self.is_liquid {
                    let target_a = (self.sidebar_tint.a + mid_boost * 0.06).clamp(0.0, 0.85);
                    self.sidebar_tint = dark_mist.with_alpha(target_a);
                } else {
                    let mix = if self.is_light {
                        0.92
                    } else {
                        (0.45 + mid_boost * 0.35).clamp(0.45, 0.85)
                    };
                    let target_a = if self.is_light {
                        (0.28 + mid_boost * 0.10).clamp(0.24, 0.40)
                    } else {
                        (self.sidebar_tint.a + mid_boost * 0.06).clamp(0.20, 0.44)
                    };
                    self.sidebar_tint = self.sidebar_tint.lerp(dark_mist, mix);
                    self.sidebar_tint.a = target_a;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_settings_themes_keep_translucent_sidebar_and_solid_right_canvas() {
        for (ui_theme, tone, sys_light, expect_light) in [
            (
                SettingsUiTheme::FrostedSplit,
                LiquidGlassTone::Dark,
                false,
                false,
            ),
            (
                SettingsUiTheme::FrostedSplit,
                LiquidGlassTone::Light,
                false,
                true,
            ),
            (
                SettingsUiTheme::FrostedSplit,
                LiquidGlassTone::Auto,
                true,
                true,
            ),
            (
                SettingsUiTheme::LiquidGlass,
                LiquidGlassTone::Dark,
                false,
                false,
            ),
            (
                SettingsUiTheme::LiquidGlass,
                LiquidGlassTone::Light,
                false,
                true,
            ),
            (
                SettingsUiTheme::PureBlack,
                LiquidGlassTone::Light,
                true,
                false,
            ),
        ] {
            let t = NativeTheme::resolve(ui_theme, tone, 0.68, sys_light, Some(0x3B82F6));
            assert_eq!(t.is_light, expect_light);
            assert!(
                t.sidebar_tint.a < 0.70,
                "left sidebar must stay genuinely translucent over live desktop backdrop"
            );
            assert_eq!(
                t.canvas_bg.a, 1.0,
                "right canvas must stay 100% opaque solid"
            );
            assert_eq!(t.card_bg.a, 1.0, "right cards must stay 100% opaque solid");
            assert_eq!(
                t.nav_active_border.a, 0.0,
                "sidebar nav pill must stay soft without harsh border"
            );
            assert!(
                t.nav_text_active.a >= 0.94 && t.nav_text_inactive.a >= 0.88,
                "sidebar nav text must remain clearly legible over translucent glass"
            );
            if ui_theme == SettingsUiTheme::LiquidGlass {
                assert!(t.is_liquid && t.sidebar_ior > 1.2);
                assert!(
                    t.sidebar_tint.a <= 0.24,
                    "liquid glass sidebar must stay crystal-clear like the main island"
                );
                assert!(
                    t.nav_text_shadow.a > 0.25,
                    "liquid glass sidebar text should carry a subtle legibility shadow"
                );
                let mut adapted = t;
                let dark_ink = NativeTheme::resolve_sidebar_dark_ink(
                    if expect_light { 0.08 } else { 0.94 },
                    expect_light,
                );
                adapted.apply_adaptive_sidebar_legibility(
                    if expect_light { 0.08 } else { 0.94 },
                    dark_ink,
                );
                assert_eq!(dark_ink, !expect_light);
                assert!(adapted.sidebar_tint.a <= 0.34);
                if dark_ink {
                    assert!(adapted.nav_text_active.r < 0.2 && adapted.nav_text_inactive.r < 0.25);
                } else {
                    assert!(adapted.nav_text_active.r > 0.85 && adapted.nav_text_inactive.r > 0.70);
                }
            }
            if ui_theme == SettingsUiTheme::FrostedSplit {
                let mut white_bg = t;
                let dark_ink = NativeTheme::resolve_sidebar_dark_ink(0.95, false);
                assert!(dark_ink);
                white_bg.apply_adaptive_sidebar_legibility(0.95, dark_ink);
                assert!(
                    white_bg.nav_text_active.r < 0.2 && white_bg.nav_text_inactive.r < 0.25,
                    "frosted sidebar over pure white must switch to crisp dark ink"
                );
                assert!(white_bg.sidebar_tint.a <= 0.48);
            }
            if ui_theme == SettingsUiTheme::PureBlack {
                assert_eq!(t.canvas_bg, Rgba::rgb(0x000000));
            }
        }
        // Hysteresis prevents flicker around neutral gray (0.50)
        assert!(!NativeTheme::resolve_sidebar_dark_ink(0.50, false));
        assert!(NativeTheme::resolve_sidebar_dark_ink(0.50, true));
    }

    fn rel_luma(c: Rgba) -> f32 {
        let lin = |ch: f32| {
            if ch <= 0.03928 {
                ch / 12.92
            } else {
                ((ch + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
    }

    fn contrast(a: Rgba, b: Rgba) -> f32 {
        let (l1, l2) = (rel_luma(a), rel_luma(b));
        let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn apple_hig_right_pane_palettes_meet_wcag_aa_contrast() {
        for (ui_theme, tone) in [
            (SettingsUiTheme::FrostedSplit, LiquidGlassTone::Dark),
            (SettingsUiTheme::FrostedSplit, LiquidGlassTone::Light),
            (SettingsUiTheme::LiquidGlass, LiquidGlassTone::Dark),
            (SettingsUiTheme::LiquidGlass, LiquidGlassTone::Light),
            (SettingsUiTheme::PureBlack, LiquidGlassTone::Dark),
        ] {
            let t = NativeTheme::resolve(ui_theme, tone, 0.68, false, None);
            assert!(
                contrast(t.text_primary, t.card_bg) >= 10.0,
                "primary ink contrast too low on {ui_theme:?}/{tone:?}"
            );
            assert!(
                contrast(t.text_secondary, t.card_bg) >= 6.0,
                "secondary ink contrast too low on {ui_theme:?}/{tone:?}"
            );
            assert!(
                contrast(t.text_muted, t.card_bg) >= 4.5,
                "muted ink contrast {:.2} < 4.5 on {ui_theme:?}/{tone:?}",
                contrast(t.text_muted, t.card_bg)
            );
            assert!(
                contrast(t.link_blue, t.card_bg) >= 4.5,
                "link_blue contrast {:.2} < 4.5 on {ui_theme:?}/{tone:?}",
                contrast(t.link_blue, t.card_bg)
            );
            assert!(
                contrast(Rgba::rgb(0xFFFFFF), t.accent_fill) >= 4.5,
                "white on accent_fill contrast {:.2} < 4.5 on {ui_theme:?}/{tone:?}",
                contrast(Rgba::rgb(0xFFFFFF), t.accent_fill)
            );
        }
    }
}
