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
    pub row_hover_bg: Rgba,
    pub row_divider: Rgba,
    // 控件与文字
    pub control_bg: Rgba,
    pub control_hover_bg: Rgba,
    pub control_border: Rgba,
    pub popup_bg: Rgba,
    pub popup_border: Rgba,
    pub accent: Rgba,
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
                card_bg: Rgba::rgb(0x111216),
                card_border: Rgba::hex(0xFFFFFF, 0.06),
                row_hover_bg: Rgba::hex(0xFFFFFF, 0.045),
                row_divider: Rgba::hex(0xFFFFFF, 0.06),
                control_bg: Rgba::rgb(0x1B1D23),
                control_hover_bg: Rgba::rgb(0x252831),
                control_border: Rgba::hex(0xFFFFFF, 0.10),
                popup_bg: Rgba::rgb(0x181A20),
                popup_border: Rgba::hex(0xFFFFFF, 0.12),
                accent: Rgba::rgb(0x1677FF),
                accent_soft: Rgba::hex(0x1677FF, 0.18),
                link_blue: Rgba::rgb(0x3B82F6),
                text_primary: Rgba::rgb(0xF5F6FA),
                text_secondary: Rgba::rgb(0xA6AEBC),
                text_muted: Rgba::rgb(0x737B8B),
                toggle_off_bg: Rgba::rgb(0x3A3D46),
                toggle_knob: Rgba::rgb(0xFFFFFF),
                slider_track: Rgba::hex(0xFFFFFF, 0.15),
                success: Rgba::rgb(0x22C55E),
                danger: Rgba::rgb(0xEF4444),
                close_hover_bg: Rgba::rgb(0xE81123),
            },
            // 2. 新版液态玻璃 · 深：左栏与灵动岛完全同源清澈中性折射，右侧微润纯实体无缝直切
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
                sidebar_divider: Rgba::hex(0xFFFFFF, 0.07),
                nav_active_fill: Rgba::hex(0xFFFFFF, 0.14),
                nav_active_border: Rgba::hex(0xFFFFFF, 0.0),
                nav_hover_fill: Rgba::hex(0xFFFFFF, 0.075),
                nav_text_active: Rgba::hex(0xF4F7FC, 0.98),
                nav_text_inactive: Rgba::hex(0xCCD5E3, 0.92),
                nav_text_shadow: Rgba::hex(0x000000, 0.36),
                canvas_bg: Rgba::rgb(0x10141D),
                card_bg: Rgba::rgb(0x181F2D),
                card_border: Rgba::hex(0xB8D8FF, 0.11),
                row_hover_bg: Rgba::hex(0xFFFFFF, 0.045),
                row_divider: Rgba::hex(0xB8D8FF, 0.07),
                control_bg: Rgba::rgb(0x202A3D),
                control_hover_bg: Rgba::rgb(0x2A364E),
                control_border: Rgba::hex(0xB8D8FF, 0.15),
                popup_bg: Rgba::rgb(0x1B2434),
                popup_border: Rgba::hex(0xB8D8FF, 0.20),
                accent: Rgba::rgb(0x1677FF),
                accent_soft: Rgba::hex(0x38BDF8, 0.20),
                link_blue: Rgba::rgb(0x60A5FA),
                text_primary: Rgba::rgb(0xF3F7FD),
                text_secondary: Rgba::rgb(0xB2C2DA),
                text_muted: Rgba::rgb(0x7C8FA9),
                toggle_off_bg: Rgba::rgb(0x39465D),
                toggle_knob: Rgba::rgb(0xFFFFFF),
                slider_track: Rgba::hex(0xB8D8FF, 0.20),
                success: Rgba::rgb(0x22C55E),
                danger: Rgba::rgb(0xEF4444),
                close_hover_bg: Rgba::rgb(0xE81123),
            },
            // 3. 新版液态玻璃 · 浅：左栏与灵动岛完全同源清澈冰晶折射，右侧微润高对比冰白实体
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
                canvas_bg: Rgba::rgb(0xF3F7FD),
                card_bg: Rgba::rgb(0xFFFFFF),
                card_border: Rgba::hex(0x3B82F6, 0.12),
                row_hover_bg: Rgba::hex(0x0F172A, 0.03),
                row_divider: Rgba::hex(0x0F172A, 0.065),
                control_bg: Rgba::rgb(0xEEF3FA),
                control_hover_bg: Rgba::rgb(0xE2EAF6),
                control_border: Rgba::hex(0x0F172A, 0.12),
                popup_bg: Rgba::rgb(0xFFFFFF),
                popup_border: Rgba::hex(0x0F172A, 0.14),
                accent: Rgba::rgb(0x1677FF),
                accent_soft: Rgba::hex(0x1677FF, 0.12),
                link_blue: Rgba::rgb(0x1677FF),
                text_primary: Rgba::rgb(0x111827),
                text_secondary: Rgba::rgb(0x475569),
                text_muted: Rgba::rgb(0x64748B),
                toggle_off_bg: Rgba::rgb(0xCBD5E1),
                toggle_knob: Rgba::rgb(0xFFFFFF),
                slider_track: Rgba::hex(0x0F172A, 0.15),
                success: Rgba::rgb(0x059669),
                danger: Rgba::rgb(0xDC2626),
                close_hover_bg: Rgba::rgb(0xE81123),
            },
            // 4. 琉璃磨砂 · 深（默认，严格对标 NTQQ 参考图）：左栏柔和磨砂透背景，右侧直切纯炭黑实体 #111215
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
                sidebar_divider: Rgba::hex(0xFFFFFF, 0.06),
                nav_active_fill: Rgba::hex(0xFFFFFF, 0.11),
                nav_active_border: Rgba::hex(0xFFFFFF, 0.0),
                nav_hover_fill: Rgba::hex(0xFFFFFF, 0.06),
                nav_text_active: Rgba::hex(0xEDF0F6, 0.96),
                nav_text_inactive: Rgba::hex(0xAEB5C2, 0.90),
                nav_text_shadow: Rgba::hex(0x000000, 0.16),
                canvas_bg: Rgba::rgb(0x111215),
                card_bg: Rgba::rgb(0x1C1D21),
                card_border: Rgba::hex(0xFFFFFF, 0.045),
                row_hover_bg: Rgba::hex(0xFFFFFF, 0.04),
                row_divider: Rgba::hex(0xFFFFFF, 0.06),
                control_bg: Rgba::rgb(0x26282E),
                control_hover_bg: Rgba::rgb(0x31343C),
                control_border: Rgba::hex(0xFFFFFF, 0.10),
                popup_bg: Rgba::rgb(0x22242A),
                popup_border: Rgba::hex(0xFFFFFF, 0.12),
                accent: Rgba::rgb(0x1677FF),
                accent_soft: Rgba::hex(0x1677FF, 0.18),
                link_blue: Rgba::rgb(0x3B82F6),
                text_primary: Rgba::rgb(0xF2F3F5),
                text_secondary: Rgba::rgb(0xA3A8B4),
                text_muted: Rgba::rgb(0x747A86),
                toggle_off_bg: Rgba::rgb(0x3F424A),
                toggle_knob: Rgba::rgb(0xFFFFFF),
                slider_track: Rgba::hex(0xFFFFFF, 0.16),
                success: Rgba::rgb(0x22C55E),
                danger: Rgba::rgb(0xEF4444),
                close_hover_bg: Rgba::rgb(0xE81123),
            },
            // 5. 琉璃磨砂 · 浅：左栏柔雾冰瓷透背景，右侧直切纯白实体 #F5F6F8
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
                canvas_bg: Rgba::rgb(0xF5F6F8),
                card_bg: Rgba::rgb(0xFFFFFF),
                card_border: Rgba::hex(0x0F172A, 0.06),
                row_hover_bg: Rgba::hex(0x0F172A, 0.03),
                row_divider: Rgba::hex(0x0F172A, 0.065),
                control_bg: Rgba::rgb(0xF1F3F6),
                control_hover_bg: Rgba::rgb(0xE5E9F0),
                control_border: Rgba::hex(0x0F172A, 0.12),
                popup_bg: Rgba::rgb(0xFFFFFF),
                popup_border: Rgba::hex(0x0F172A, 0.12),
                accent: Rgba::rgb(0x1677FF),
                accent_soft: Rgba::hex(0x1677FF, 0.12),
                link_blue: Rgba::rgb(0x1677FF),
                text_primary: Rgba::rgb(0x14171F),
                text_secondary: Rgba::rgb(0x525866),
                text_muted: Rgba::rgb(0x808796),
                toggle_off_bg: Rgba::rgb(0xCBD2DC),
                toggle_knob: Rgba::rgb(0xFFFFFF),
                slider_track: Rgba::hex(0x0F172A, 0.15),
                success: Rgba::rgb(0x059669),
                danger: Rgba::rgb(0xDC2626),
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
                // 严格对齐 renderer.rs 主岛液态玻璃参数，彻底去除深蓝偏色与刺眼蓝边
                self.sidebar_tint = Rgba {
                    r: liuli.acrylic_tint.r,
                    g: liuli.acrylic_tint.g,
                    b: liuli.acrylic_tint.b,
                    a: (liuli.acrylic_tint.a * 0.42).clamp(0.06, 0.22),
                };
                self.sidebar_blur_sigma =
                    ((p.liuli_blur_strength - 4.0) / 32.0 * 4.8 + 1.8).clamp(1.6, 7.2);
                self.sidebar_saturation = p.liuli_saturation.clamp(1.12, 2.05);
                self.sidebar_ior = 1.48;
                self.sidebar_dispersion = 0.14;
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

    /// 根据左栏背后实时采样桌面亮度 `luma`（0.0..=1.0）温和补偿液态玻璃护眼底膜，
    /// 确保透出极亮或极暗窗口时左栏文字仍保持高可读性，同时守住清澈通透上限。
    pub fn apply_adaptive_sidebar_legibility(&mut self, luma: f32) {
        if !self.is_liquid {
            return;
        }
        let luma = luma.clamp(0.0, 1.0);
        if !self.is_light && luma > 0.48 {
            let t = ((luma - 0.48) / 0.45).clamp(0.0, 1.0);
            let shield = Rgba::hex(0x0F141F, 1.0);
            self.sidebar_tint = self.sidebar_tint.lerp(shield, t * 0.42);
            self.sidebar_tint.a = (self.sidebar_tint.a + t * 0.14).clamp(0.08, 0.34);
            self.nav_text_shadow.a = (self.nav_text_shadow.a + t * 0.14).clamp(0.28, 0.50);
            self.nav_active_fill.a = (self.nav_active_fill.a + t * 0.04).clamp(0.12, 0.20);
        } else if self.is_light && luma < 0.48 {
            let t = ((0.48 - luma) / 0.48).clamp(0.0, 1.0);
            let shield = Rgba::hex(0xF2F6FC, 1.0);
            self.sidebar_tint = self.sidebar_tint.lerp(shield, t * 0.45);
            self.sidebar_tint.a = (self.sidebar_tint.a + t * 0.16).clamp(0.10, 0.38);
            self.nav_text_shadow.a = (self.nav_text_shadow.a + t * 0.14).clamp(0.36, 0.58);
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
                adapted.apply_adaptive_sidebar_legibility(if expect_light { 0.08 } else { 0.92 });
                assert!(adapted.sidebar_tint.a > t.sidebar_tint.a);
                assert!(adapted.sidebar_tint.a <= 0.38);
            }
            if ui_theme == SettingsUiTheme::PureBlack {
                assert_eq!(t.canvas_bg, Rgba::rgb(0x000000));
            }
        }
    }
}
