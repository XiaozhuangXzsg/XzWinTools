use std::collections::HashMap;

use xz_bridges::{
    environment::GpuAdapterInfo, lan_sms::build_lan_sms_pairing_payload, updater::ReleaseInfo,
};
use xz_core::{
    app_data_dir, current_clock_datetime, load_widget_config, qr::encode_qr, AppConfig,
    ClockTimezone, CoreThemeFamily, FontPreset, FpsMode, GpuPreference, GuardSensitivityPreset,
    IslandSizePreset, IslandStyle, LiquidGlassTone, MaterialClarityPreset, MediaVisualEffect,
    MonitorStrategy, PeekModuleKind, PluginCardSnapshot, QuickNote, ThemeMode, WallpaperPalette,
    GITHUB_RELEASES_URL, TIMEZONE_PRESETS,
};
use xz_plugins::MarketplaceIndex;
use xz_render::{
    dcomp::{color, Font, Graphics},
    geometry::Rect,
};

use super::{
    theme::NativeTheme,
    widgets::{
        draw_action_row, draw_card_frame, draw_compact_button, draw_dropdown_row,
        draw_inline_editor_drawer, draw_qr_matrix, draw_section_label, draw_slider_row,
        draw_thumbnail_choice, draw_toggle_row, Action, DropdownId, HitBox, InlineEditField,
        InlineEditorState, OpenDropdownState, SettingsTab, SliderId, ThumbKind,
        INLINE_EDITOR_HEIGHT,
    },
};

pub const IMAP_PRESETS: &[(&str, &str, u16, &str)] = &[
    (
        "QQ 邮箱",
        "imap.qq.com",
        993,
        "请在 QQ 邮箱网页版设置中开启 IMAP 并生成 16 位授权码",
    ),
    (
        "网易 163 邮箱",
        "imap.163.com",
        993,
        "请开启 IMAP/SMTP 服务并使用客户端授权密码",
    ),
    (
        "网易 126 邮箱",
        "imap.126.com",
        993,
        "请开启 IMAP/SMTP 服务并使用客户端授权密码",
    ),
    (
        "Gmail",
        "imap.gmail.com",
        993,
        "需开启 Google 两步验证并创建 16 位应用专用密码",
    ),
    (
        "Outlook / Hotmail",
        "outlook.office365.com",
        993,
        "标准 IMAPS 993（个人与 Microsoft 365 账户通用）",
    ),
    (
        "iCloud 邮箱",
        "imap.mail.me.com",
        993,
        "请在 appleid.apple.com 生成 App 专用密码",
    ),
    (
        "Proton Mail (Bridge)",
        "127.0.0.1",
        1143,
        "需在本地运行 Proton Mail Bridge 并启用 SSL 模式（1143）",
    ),
    (
        "阿里邮箱",
        "imap.aliyun.com",
        993,
        "阿里云个人/企业邮箱标准 IMAPS 993",
    ),
    (
        "新浪邮箱",
        "imap.sina.com",
        993,
        "请在网页版邮箱开启 IMAP 并使用客户端授权码",
    ),
    (
        "Yahoo Mail",
        "imap.mail.yahoo.com",
        993,
        "请在账户安全中生成应用专用密码登录",
    ),
    (
        "Fastmail",
        "imap.fastmail.com",
        993,
        "请在 Settings → Privacy & Security 生成应用密码",
    ),
    (
        "自定义服务器",
        "",
        993,
        "在下方手动填写任意支持 SSL/TLS 的 IMAP 服务器与端口",
    ),
];

pub fn imap_preset_label_and_hint(host: &str, port: u16) -> (&'static str, &'static str) {
    let trimmed = host.trim();
    if let Some((name, _, _, hint)) = IMAP_PRESETS
        .iter()
        .find(|(_, h, p, _)| !h.is_empty() && h.eq_ignore_ascii_case(trimmed) && *p == port)
    {
        return (name, hint);
    }
    if let Some((name, _, _, hint)) = IMAP_PRESETS
        .iter()
        .find(|(_, h, _, _)| !h.is_empty() && h.eq_ignore_ascii_case(trimmed))
    {
        return (name, hint);
    }
    if trimmed.is_empty() {
        return ("选择主流邮箱", "一键填入主流邮箱 IMAP 地址与默认 TLS 端口");
    }
    ("自定义服务器", "已使用自定义 IMAP 服务器配置")
}

#[derive(Clone, Debug)]
pub enum UpdateCheckState {
    Idle,
    Checking,
    UpToDate(ReleaseInfo),
    Available(ReleaseInfo),
    Error(String),
}

#[derive(Clone, Debug)]
pub enum MarketplaceFetchState {
    Idle,
    Loading,
    Loaded {
        index: MarketplaceIndex,
        source: String,
    },
    Error(String),
}

pub struct PageCtx<'a> {
    pub config: &'a AppConfig,
    pub autostart: bool,
    pub app_registered: bool,
    pub system_light: bool,
    pub wallpaper_palette: &'a WallpaperPalette,
    pub gpu_adapters: &'a [GpuAdapterInfo],
    pub plugins: &'a [PluginCardSnapshot],
    pub notes: &'a [QuickNote],
    pub memory_mb: f32,
    pub adv_material_open: bool,
    pub adv_material_t: f32,
    pub adv_island_open: bool,
    pub adv_island_t: f32,
    pub inline_drawer_t: f32,
    pub tab_enter_t: f32,
    pub plugins_subtab: usize,
    pub marketplace_query: &'a str,
    pub marketplace_state: &'a MarketplaceFetchState,
    pub installing_plugin_id: Option<&'a str>,
    pub update_state: &'a UpdateCheckState,
    pub lan_sms_token: &'a str,
    pub lan_sms_ip: &'a str,
    pub lan_sms_candidates: &'a [String],
    pub tailscale_ip: Option<&'a str>,
    pub imap_has_password: bool,
    pub toggle_progress: &'a HashMap<&'static str, f32>,
    pub hovered: Option<&'a Action>,
    pub open_dropdown: Option<&'a OpenDropdownState>,
    pub inline_editor: Option<&'a InlineEditorState>,
    pub open_widget_ids: &'a [String],
    pub status_banner: Option<&'a (String, bool)>,
}

impl<'a> PageCtx<'a> {
    fn tog(&self, key: &'static str, fallback: bool) -> f32 {
        self.toggle_progress
            .get(key)
            .copied()
            .unwrap_or(if fallback { 1.0 } else { 0.0 })
    }

    fn is_hov(&self, act: &Action) -> bool {
        self.hovered == Some(act)
    }

    fn is_drop_open(&self, id: DropdownId) -> bool {
        self.open_dropdown.is_some_and(|d| d.id == id)
    }

    fn inline_for(&self, field: InlineEditField) -> Option<&'a InlineEditorState> {
        self.inline_editor.filter(|ed| ed.field == field)
    }

    fn is_widget_open(&self, id: &str) -> bool {
        self.open_widget_ids.iter().any(|w| w == id)
    }
}

/// 绘制右侧内容区，返回内容总逻辑高度以便弹簧滚动条限幅。
#[allow(clippy::too_many_arguments)]
pub fn draw_active_page(
    g: &Graphics,
    t: &NativeTheme,
    tab: SettingsTab,
    ctx: &PageCtx<'_>,
    x: f32,
    y_start: f32,
    w: f32,
    scroll: f32,
    hits: &mut Vec<HitBox>,
) -> f32 {
    let enter_dy = (1.0 - ctx.tab_enter_t.clamp(0.0, 1.0)) * 10.0;
    let mut y = y_start - scroll + enter_dy;
    let origin = y - enter_dy;

    if let Some((msg, ok)) = ctx.status_banner {
        let b_rect = Rect::xywh(x, y, w, 34.0);
        let bg = if *ok {
            t.success.with_alpha(0.14)
        } else {
            t.danger.with_alpha(0.14)
        };
        let fg = if *ok { t.success } else { t.danger };
        g.rounded(b_rect, 8.0, bg.d2d());
        g.text(
            msg,
            Rect::xywh(b_rect.left + 12.0, b_rect.top, w - 24.0, 34.0),
            Font::Small,
            fg.d2d(),
            false,
        );
        y += 44.0;
    }

    match tab {
        SettingsTab::Appearance => draw_appearance_page(g, t, ctx, x, &mut y, w, hits),
        SettingsTab::Island => draw_island_page(g, t, ctx, x, &mut y, w, hits),
        SettingsTab::Widgets => draw_widgets_page(g, t, ctx, x, &mut y, w, hits),
        SettingsTab::Notifications => draw_notifications_page(g, t, ctx, x, &mut y, w, hits),
        SettingsTab::Plugins => draw_plugins_page(g, t, ctx, x, &mut y, w, hits),
        SettingsTab::System => draw_system_page(g, t, ctx, x, &mut y, w, hits),
    }

    (y - origin + 28.0).max(0.0)
}

fn draw_appearance_page(
    g: &Graphics,
    t: &NativeTheme,
    ctx: &PageCtx<'_>,
    x: f32,
    y: &mut f32,
    w: f32,
    hits: &mut Vec<HitBox>,
) {
    let p = &ctx.config.personalization;
    let family = p.settings_ui_theme.core_family();
    let is_light_now = p.settings_liquid_tone.resolve_is_light(ctx.system_light);

    // 1. 核心主题（3 联横排缩略图卡）
    draw_section_label(g, t, x, *y, w, "核心主题");
    *y += 26.0;
    let card1 = Rect::xywh(x, *y, w, 120.0);
    draw_card_frame(g, t, card1);
    let tw = 116.0_f32.min((w - 64.0) / 3.0);
    let gap = 14.0;
    let tx0 = x + 16.0;
    let ty0 = *y + 14.0;
    let th = 92.0;
    for (i, (fam, label, kind)) in [
        (
            CoreThemeFamily::LiuliFrosted,
            "琉璃磨砂",
            ThumbKind::LiuliFrosted(is_light_now),
        ),
        (
            CoreThemeFamily::LiquidGlass,
            "液态玻璃",
            ThumbKind::LiquidGlass(is_light_now),
        ),
        (CoreThemeFamily::PureBlack, "极夜纯黑", ThumbKind::PureBlack),
    ]
    .into_iter()
    .enumerate()
    {
        let r = Rect::xywh(tx0 + i as f32 * (tw + gap), ty0, tw, th);
        let act = Action::SetCoreTheme(fam);
        draw_thumbnail_choice(
            g,
            t,
            r,
            label,
            family == fam,
            ctx.is_hov(&act),
            kind,
            act,
            hits,
        );
    }
    *y += 136.0;

    // 2. 外观模式（白天/夜间/跟随系统 三联缩略图，或极夜纯黑双联）
    draw_section_label(
        g,
        t,
        x,
        *y,
        w,
        if family == CoreThemeFamily::PureBlack {
            "灵动岛纯黑形态"
        } else {
            "外观设置"
        },
    );
    *y += 26.0;
    let card2 = Rect::xywh(x, *y, w, 120.0);
    draw_card_frame(g, t, card2);
    let ty1 = *y + 14.0;
    if family == CoreThemeFamily::PureBlack {
        for (i, (mode, label, kind)) in [
            (ThemeMode::PureBlack, "纯黑物理刘海", ThumbKind::PureBlack),
            (
                ThemeMode::PureBlackGlass,
                "暗夜纯黑毛玻璃",
                ThumbKind::ToneDark,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let r = Rect::xywh(tx0 + i as f32 * (tw + gap), ty1, tw, th);
            let act = Action::SetPureBlackVariant(mode);
            draw_thumbnail_choice(
                g,
                t,
                r,
                label,
                p.theme_mode == mode,
                ctx.is_hov(&act),
                kind,
                act,
                hits,
            );
        }
    } else {
        for (i, (tone, label, kind)) in [
            (LiquidGlassTone::Light, "浅色", ThumbKind::ToneLight),
            (LiquidGlassTone::Dark, "深色", ThumbKind::ToneDark),
            (LiquidGlassTone::Auto, "跟随系统", ThumbKind::ToneAuto),
        ]
        .into_iter()
        .enumerate()
        {
            let r = Rect::xywh(tx0 + i as f32 * (tw + gap), ty1, tw, th);
            let act = Action::SetUnifiedTone(tone);
            draw_thumbnail_choice(
                g,
                t,
                r,
                label,
                p.settings_liquid_tone == tone,
                ctx.is_hov(&act),
                kind,
                act,
                hits,
            );
        }
    }
    *y += 126.0;

    // 参考图风格的蓝色文字链：「高级材质微调」与「恢复默认外观」
    let adv_label = if ctx.adv_material_open {
        "收起高级材质微调 ▾"
    } else {
        "高级材质微调 ▸"
    };
    let adv_rect = Rect::xywh(x + 2.0, *y, 132.0, 22.0);
    g.text(adv_label, adv_rect, Font::Small, t.link_blue.d2d(), false);
    hits.push(HitBox {
        rect: adv_rect,
        action: Action::ToggleAdvMaterial,
        overlay: false,
    });
    let reset_rect = Rect::xywh(x + w - 94.0, *y, 92.0, 22.0);
    g.text_right("恢复默认参数", reset_rect, Font::Small, t.text_muted.d2d());
    hits.push(HitBox {
        rect: reset_rect,
        action: Action::ResetPersonalization,
        overlay: false,
    });
    *y += 32.0;

    // 若展开高级材质微调（弹簧平滑高度 + 裁剪展开/收起）
    let adv_mat_t = ctx.adv_material_t.clamp(0.0, 1.0);
    if adv_mat_t > 0.01 {
        let sliders: [(&str, String, f32, SliderId); 8] = [
            (
                "左侧磨砂穿透度",
                format!("{:.0}%", p.settings_glass_opacity * 100.0),
                (p.settings_glass_opacity - 0.45) / (0.92 - 0.45),
                SliderId::SettingsGlassOpacity,
            ),
            (
                "液态玻璃折射与高光",
                format!("{:.0}%", p.glass_refraction * 100.0),
                p.glass_refraction,
                SliderId::GlassRefraction,
            ),
            (
                "琉璃模糊强度",
                format!("{:.0} px", p.liuli_blur_strength),
                (p.liuli_blur_strength - 4.0) / 32.0,
                SliderId::LiuliBlurStrength,
            ),
            (
                "琉璃不透明度",
                format!("{:.0}%", p.liuli_glass_opacity * 100.0),
                (p.liuli_glass_opacity - 0.18) / 0.70,
                SliderId::LiuliGlassOpacity,
            ),
            (
                "琉璃背景提鲜",
                format!("{:.2}x", p.liuli_saturation),
                (p.liuli_saturation - 1.0) / 1.2,
                SliderId::LiuliSaturation,
            ),
            (
                "边缘高光微光",
                format!("{:.0}%", p.liuli_rim_glow * 100.0),
                p.liuli_rim_glow / 1.5,
                SliderId::LiuliRimGlow,
            ),
            (
                "灵动岛毛玻璃不透明度",
                format!("{:.0}%", p.glass_opacity * 100.0),
                (p.glass_opacity - 0.35) / 0.63,
                SliderId::GlassOpacity,
            ),
            (
                "背景降采样模糊倍数",
                format!("{}x", p.blur_downscale),
                (p.blur_downscale as f32 - 6.0) / 14.0,
                SliderId::BlurDownscale,
            ),
        ];
        let sh = 56.0;
        let full_h = sliders.len() as f32 * sh + 52.0;
        let anim_h = (full_h * adv_mat_t).max(1.0);
        let clip_rect = Rect::xywh(x, *y, w, anim_h);
        g.with_clip(clip_rect, || {
            draw_card_frame(g, t, clip_rect);
            let mut inner_hits = Vec::new();
            for (idx, (title, val, norm, sid)) in sliders.iter().enumerate() {
                let r = Rect::xywh(x, *y + idx as f32 * sh, w, sh);
                draw_slider_row(g, t, r, title, val, *norm, *sid, true, &mut inner_hits);
            }
            let gl_r = Rect::xywh(x, *y + sliders.len() as f32 * sh, w, 52.0);
            draw_toggle_row(
                g,
                t,
                gl_r,
                "指针追光折射高光",
                Some("悬停展开时随指针流动高光，待机保持 0 FPS 休眠"),
                ctx.tog("glass_glint", p.glass_specular_glint),
                ctx.is_hov(&Action::ToggleGlassGlint),
                false,
                Action::ToggleGlassGlint,
                &mut inner_hits,
            );
            if adv_mat_t > 0.7 {
                hits.extend(inner_hits);
            }
        });
        *y += anim_h + 18.0 * adv_mat_t;
    }

    // 3. 材质与排版（单层扁平表单分组）
    draw_section_label(g, t, x, *y, w, "材质与排版");
    *y += 26.0;

    let extra_sync_rows = if p.sync_theme_with_island { 0 } else { 2 };
    let extra_custom_font = usize::from(p.font_preset == FontPreset::Custom);
    let total_rows = 6 + extra_sync_rows + extra_custom_font;
    let row_h = 52.0;
    let card3 = Rect::xywh(x, *y, w, total_rows as f32 * row_h);
    draw_card_frame(g, t, card3);

    let mut cur = *y;
    let mut rem = total_rows;
    let mut next_row = |rem: &mut usize| -> (Rect, bool) {
        *rem -= 1;
        let r = Rect::xywh(x, cur, w, row_h);
        cur += row_h;
        (r, *rem > 0)
    };

    // 材质通透度下拉
    let (r, div) = next_row(&mut rem);
    let clarity_label = match p.material_clarity_preset() {
        MaterialClarityPreset::Light => "轻透",
        MaterialClarityPreset::Balanced => "均衡",
        MaterialClarityPreset::Rich => "浓郁",
    };
    draw_dropdown_row(
        g,
        t,
        r,
        "材质通透度",
        Some("统一调节左栏磨砂与灵动岛玻璃通透感"),
        clarity_label,
        DropdownId::MaterialClarity,
        ctx.is_drop_open(DropdownId::MaterialClarity),
        ctx.is_hov(&Action::OpenDropdown(DropdownId::MaterialClarity, r)),
        div,
        hits,
    );

    // 同步灵动岛开关
    let (r, div) = next_row(&mut rem);
    draw_toggle_row(
        g,
        t,
        r,
        "灵动岛与设置界面同步主题",
        Some("关闭后可分别为灵动岛指定不同主题与明暗"),
        ctx.tog("sync_theme_with_island", p.sync_theme_with_island),
        ctx.is_hov(&Action::ToggleSyncTheme),
        div,
        Action::ToggleSyncTheme,
        hits,
    );

    if !p.sync_theme_with_island {
        let (r, div) = next_row(&mut rem);
        let isl_fam = p.island_core_family();
        let next_fam = match isl_fam {
            CoreThemeFamily::LiuliFrosted => CoreThemeFamily::LiquidGlass,
            CoreThemeFamily::LiquidGlass => CoreThemeFamily::PureBlack,
            CoreThemeFamily::PureBlack => CoreThemeFamily::LiuliFrosted,
        };
        let fam_name = match isl_fam {
            CoreThemeFamily::LiuliFrosted => "琉璃磨砂",
            CoreThemeFamily::LiquidGlass => "液态玻璃",
            CoreThemeFamily::PureBlack => "极夜纯黑",
        };
        let act = Action::SetIslandCoreTheme(next_fam);
        draw_action_row(
            g,
            t,
            r,
            "灵动岛独立主题",
            Some("点击循环切换灵动岛核心材质"),
            fam_name,
            false,
            ctx.is_hov(&act),
            div,
            act,
            hits,
        );

        let (r, div) = next_row(&mut rem);
        let isl_tone = p.island_tone();
        let next_tone = match isl_tone {
            LiquidGlassTone::Auto => LiquidGlassTone::Dark,
            LiquidGlassTone::Dark => LiquidGlassTone::Light,
            LiquidGlassTone::Light => LiquidGlassTone::Auto,
        };
        let tone_name = match isl_tone {
            LiquidGlassTone::Auto => "跟随背景自动",
            LiquidGlassTone::Dark => "深色",
            LiquidGlassTone::Light => "浅色",
        };
        let act = Action::SetIslandTone(next_tone);
        draw_action_row(
            g,
            t,
            r,
            "灵动岛独立明暗",
            Some("控制灵动岛在琉璃/液态玻璃下的明暗极性"),
            tone_name,
            false,
            ctx.is_hov(&act),
            div,
            act,
            hits,
        );
    }

    // 桌面壁纸动态取色
    let (r, div) = next_row(&mut rem);
    let wp_sub = format!("当前壁纸主色 #{:06X}", ctx.wallpaper_palette.source_rgb);
    draw_toggle_row(
        g,
        t,
        r,
        "桌面壁纸动态取色",
        Some(&wp_sub),
        ctx.tog("liuli_dynamic_color", p.liuli_dynamic_color),
        ctx.is_hov(&Action::ToggleWallpaperDynamicColor),
        div,
        Action::ToggleWallpaperDynamicColor,
        hits,
    );
    // 在开关左侧放一颗壁纸色圆点（点击刷新取色）
    let dot_r = Rect::xywh(r.right - 92.0, (r.top + r.bottom - 22.0) * 0.5, 22.0, 22.0);
    g.fill_circle(
        dot_r.left + 11.0,
        dot_r.top + 11.0,
        7.5,
        color(ctx.wallpaper_palette.source_rgb, 1.0),
    );
    g.stroke_circle(
        dot_r.left + 11.0,
        dot_r.top + 11.0,
        7.5,
        1.2,
        t.control_border.d2d(),
    );
    hits.push(HitBox {
        rect: dot_r,
        action: Action::RefreshWallpaperPalette,
        overlay: false,
    });

    // 字体预设下拉
    let (r, div) = next_row(&mut rem);
    let fp_label = match p.font_preset {
        FontPreset::ModernMix => "现代混排",
        FontPreset::NotoSans => "思源黑体",
        FontPreset::SystemClassic => "系统雅黑",
        FontPreset::Custom => "自定义字体",
    };
    draw_dropdown_row(
        g,
        t,
        r,
        "字体体系预设",
        Some("DirectWrite 原生混排 + Cascadia Mono 等宽数字"),
        fp_label,
        DropdownId::FontPreset,
        ctx.is_drop_open(DropdownId::FontPreset),
        ctx.is_hov(&Action::OpenDropdown(DropdownId::FontPreset, r)),
        div,
        hits,
    );

    if p.font_preset == FontPreset::Custom {
        let (r, div) = next_row(&mut rem);
        let cur_font = if p.custom_font_family.trim().is_empty() {
            "未设置（点击输入本机字体名）"
        } else {
            p.custom_font_family.as_str()
        };
        draw_action_row(
            g,
            t,
            r,
            "自定义字体名称",
            Some(cur_font),
            "编辑字体",
            false,
            ctx.is_hov(&Action::PromptCustomFont),
            div,
            Action::PromptCustomFont,
            hits,
        );
    }

    // 字号档位下拉
    let (r, div) = next_row(&mut rem);
    let fs_label = if p.font_scale >= 1.16 {
        "宽松 (120%)"
    } else if p.font_scale >= 1.05 {
        "舒适 (110%)"
    } else {
        "标准 (100%)"
    };
    draw_dropdown_row(
        g,
        t,
        r,
        "全局字号档位",
        None,
        fs_label,
        DropdownId::FontScale,
        ctx.is_drop_open(DropdownId::FontScale),
        ctx.is_hov(&Action::OpenDropdown(DropdownId::FontScale, r)),
        div,
        hits,
    );

    // 高对比加粗
    let (r, div) = next_row(&mut rem);
    draw_toggle_row(
        g,
        t,
        r,
        "高对比加粗字体",
        Some("增强半透明玻璃层上的文字与数字锐度"),
        ctx.tog("bold_text", p.bold_text),
        ctx.is_hov(&Action::ToggleBoldText),
        div,
        Action::ToggleBoldText,
        hits,
    );

    *y = cur + 18.0;
}

fn draw_island_page(
    g: &Graphics,
    t: &NativeTheme,
    ctx: &PageCtx<'_>,
    x: f32,
    y: &mut f32,
    w: f32,
    hits: &mut Vec<HitBox>,
) {
    let p = &ctx.config.personalization;
    let d = &ctx.config.display;
    let tb = &ctx.config.toolbox;

    // 1. 界面形态（双联横排缩略图卡）
    draw_section_label(g, t, x, *y, w, "灵动岛形态");
    *y += 26.0;
    let card1 = Rect::xywh(x, *y, w, 120.0);
    draw_card_frame(g, t, card1);
    let tw = 126.0_f32.min((w - 50.0) / 2.0);
    let tx0 = x + 16.0;
    let ty0 = *y + 14.0;
    for (i, (style, label, kind)) in [
        (IslandStyle::Notch, "贴顶刘海", ThumbKind::FormNotch),
        (IslandStyle::Capsule, "悬浮胶囊", ThumbKind::FormCapsule),
    ]
    .into_iter()
    .enumerate()
    {
        let r = Rect::xywh(tx0 + i as f32 * (tw + 16.0), ty0, tw, 92.0);
        let act = Action::SetIslandStyle(style);
        draw_thumbnail_choice(
            g,
            t,
            r,
            label,
            p.island_style == style,
            ctx.is_hov(&act),
            kind,
            act,
            hits,
        );
    }
    *y += 136.0;

    // 2. 尺寸与防误触（扁平分组表，仅保留 1 条岛体宽度滑块）
    draw_section_label(g, t, x, *y, w, "尺寸与防误触");
    *y += 26.0;
    let row_h = 52.0;
    let card2_h = row_h * 8.0 + 58.0;
    draw_card_frame(g, t, Rect::xywh(x, *y, w, card2_h));
    let mut cur = *y;

    let size_label = match p.island_size_preset() {
        IslandSizePreset::Compact => "紧凑",
        IslandSizePreset::Standard => "标准",
        IslandSizePreset::Wide => "宽屏",
    };
    draw_dropdown_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "岛体尺寸预设",
        Some("一键联动待机、悬停与展开三态几何"),
        size_label,
        DropdownId::IslandSizePreset,
        ctx.is_drop_open(DropdownId::IslandSizePreset),
        false,
        true,
        hits,
    );
    cur += row_h;

    draw_slider_row(
        g,
        t,
        Rect::xywh(x, cur, w, 58.0),
        "统一岛体宽度",
        &format!("{:.0} px", p.island_width),
        (p.island_width - 360.0) / 600.0,
        SliderId::IslandWidth,
        true,
        hits,
    );
    cur += 58.0;

    let guard_label = match d.guard_sensitivity_preset(p.hover_delay_ms) {
        GuardSensitivityPreset::Gentle => "温和（强防误触）",
        GuardSensitivityPreset::Standard => "标准",
        GuardSensitivityPreset::Snappy => "灵敏",
    };
    draw_dropdown_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "触发与防误触灵敏度",
        Some("联动核心热区、横扫过滤与弹出延时"),
        guard_label,
        DropdownId::GuardSensitivity,
        ctx.is_drop_open(DropdownId::GuardSensitivity),
        false,
        true,
        hits,
    );
    cur += row_h;

    for (idx, (key, title, sub, val, act)) in [
        (
            "browser_smart_guard",
            "浏览器防误触保护",
            Some("贴顶浏览器前台时待机刘海点击穿透，改用滚轮唤出"),
            d.browser_smart_guard,
            Action::ToggleBrowserGuard,
        ),
        (
            "hide_fullscreen",
            "全屏游戏 / 视频自动静默隐藏",
            Some("全屏独占或全屏播放时自动隐藏并阻止误触"),
            d.hide_in_fullscreen,
            Action::ToggleHideFullscreen,
        ),
        (
            "click_through",
            "凹弧外区鼠标穿透",
            None,
            d.click_through_when_dormant,
            Action::ToggleClickThrough,
        ),
        (
            "peek_pinned",
            "常驻固定悬停胶囊",
            Some("鼠标离开不缩回隐藏细边，中键可随时切换"),
            p.peek_pinned,
            Action::TogglePeekPinned,
        ),
        (
            "wheel_resize_island",
            "滚轮快捷展开 / 缩小",
            None,
            p.wheel_resize_island,
            Action::ToggleWheelResize,
        ),
        (
            "liquid_motion",
            "240Hz 果冻弹性动效与指针微牵引",
            None,
            p.enable_liquid_motion,
            Action::ToggleLiquidMotion,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        draw_toggle_row(
            g,
            t,
            Rect::xywh(x, cur, w, row_h),
            title,
            sub,
            ctx.tog(key, val),
            ctx.is_hov(&act),
            idx < 5,
            act,
            hits,
        );
        cur += row_h;
    }
    *y = cur + 8.0;

    // 高级尺寸与延时微调蓝色链
    let adv_lbl = if ctx.adv_island_open {
        "收起高级尺寸与延时微调 ▾"
    } else {
        "高级尺寸与延时微调 ▸"
    };
    let adv_r = Rect::xywh(x + 2.0, *y, 176.0, 22.0);
    g.text(adv_lbl, adv_r, Font::Small, t.link_blue.d2d(), false);
    hits.push(HitBox {
        rect: adv_r,
        action: Action::ToggleAdvIsland,
        overlay: false,
    });
    *y += 30.0;

    let adv_isl_t = ctx.adv_island_t.clamp(0.0, 1.0);
    if adv_isl_t > 0.01 {
        let sliders: [(&str, String, f32, SliderId); 10] = [
            (
                "微刘海厚度",
                format!("{:.0} px", p.dormant_height),
                (p.dormant_height - 4.0) / 10.0,
                SliderId::DormantHeight,
            ),
            (
                "悬停胶囊高度",
                format!("{:.0} px", p.hover_height),
                (p.hover_height - 32.0) / 32.0,
                SliderId::HoverHeight,
            ),
            (
                "展开大窗高度",
                format!("{:.0} px", p.expanded_height),
                (p.expanded_height - 200.0) / 160.0,
                SliderId::ExpandedHeight,
            ),
            (
                "内凹耳翼半径",
                format!("{:.0} px", p.ear_radius),
                (p.ear_radius - 6.0) / 22.0,
                SliderId::EarRadius,
            ),
            (
                "底部大圆角",
                format!("{:.0} px", p.bottom_radius),
                (p.bottom_radius - 12.0) / 20.0,
                SliderId::BottomRadius,
            ),
            (
                "悬停弹出延时",
                format!("{} ms", p.hover_delay_ms),
                p.hover_delay_ms as f32 / 500.0,
                SliderId::HoverDelayMs,
            ),
            (
                "移出收起延时",
                format!("{} ms", p.collapse_delay_ms),
                (p.collapse_delay_ms as f32 - 120.0) / 1080.0,
                SliderId::CollapseDelayMs,
            ),
            (
                "悬停核心热区宽度",
                format!("{:.0}%", d.hover_trigger_width_ratio * 100.0),
                (d.hover_trigger_width_ratio - 0.25) / 0.75,
                SliderId::HoverTriggerWidth,
            ),
            (
                "快速横扫过滤速度",
                format!("{:.0} px/s", d.max_trigger_speed_px_s),
                (d.max_trigger_speed_px_s - 100.0) / 1100.0,
                SliderId::MaxTriggerSpeed,
            ),
            (
                "音频律动响应强度",
                format!("{:.0}%", p.media_beat_intensity * 100.0),
                p.media_beat_intensity / 2.0,
                SliderId::MediaBeatIntensity,
            ),
        ];
        let sh = 56.0;
        let full_h = sliders.len() as f32 * sh;
        let anim_h = (full_h * adv_isl_t).max(1.0);
        let clip_rect = Rect::xywh(x, *y, w, anim_h);
        g.with_clip(clip_rect, || {
            draw_card_frame(g, t, clip_rect);
            let mut inner_hits = Vec::new();
            for (i, (title, val, norm, sid)) in sliders.iter().enumerate() {
                draw_slider_row(
                    g,
                    t,
                    Rect::xywh(x, *y + i as f32 * sh, w, sh),
                    title,
                    val,
                    *norm,
                    *sid,
                    i + 1 < sliders.len(),
                    &mut inner_hits,
                );
            }
            if adv_isl_t > 0.7 {
                hits.extend(inner_hits);
            }
        });
        *y += anim_h + 18.0 * adv_isl_t;
    }

    // 3. 媒体歌词与时钟工具箱
    draw_section_label(g, t, x, *y, w, "媒体歌词、时钟与工作台");
    *y += 26.0;
    let card3_rows = 12;
    draw_card_frame(g, t, Rect::xywh(x, *y, w, card3_rows as f32 * row_h));
    let mut cur = *y;

    let fx_label = match p.media_visual_effect {
        MediaVisualEffect::AlbumContour => "专辑轮廓",
        MediaVisualEffect::AuroraWave => "极光波浪",
        MediaVisualEffect::SpectrumBars => "频谱律动",
        MediaVisualEffect::PulseRings => "同心声波",
        MediaVisualEffect::SilkRibbon => "丝绸光带",
        MediaVisualEffect::Minimal => "极简静默",
    };
    draw_dropdown_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "媒体中枢视觉特效",
        None,
        fx_label,
        DropdownId::MediaVisualEffect,
        ctx.is_drop_open(DropdownId::MediaVisualEffect),
        false,
        true,
        hits,
    );
    cur += row_h;

    let clock_preview = current_clock_datetime(&p.clock);
    let tz_label = match &p.clock.timezone {
        ClockTimezone::System => "跟随系统时区".to_string(),
        ClockTimezone::UtcOffset { label, .. } => label.clone(),
    };
    draw_dropdown_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "世界时钟时区",
        Some(&format!(
            "当前：{} ({})",
            clock_preview.format_time(&p.clock, p.clock.show_seconds),
            clock_preview.format_tz_tag()
        )),
        &tz_label,
        DropdownId::ClockTimezone,
        ctx.is_drop_open(DropdownId::ClockTimezone),
        false,
        true,
        hits,
    );
    cur += row_h;

    for (idx, (key, title, sub, val, act)) in [
        (
            "smart_immersive_lyrics",
            "智能沉浸式歌词胶囊",
            Some("播放音乐时悬停自动呈现左封面·中歌词·右三键"),
            p.smart_immersive_lyrics,
            Action::ToggleSmartLyrics,
        ),
        (
            "online_lyrics",
            "在线同步歌词（网易云 / QQ 音乐 / LRCLIB）",
            None,
            p.enable_online_lyrics,
            Action::ToggleOnlineLyrics,
        ),
        (
            "force_simplified_lyrics",
            "强制简体中文歌词",
            None,
            p.force_simplified_chinese_lyrics,
            Action::ToggleSimplifiedLyrics,
        ),
        (
            "desktop_lyrics",
            "独立桌面歌词悬浮条",
            Some("大号高对比简体同步歌词，支持拖动与鼠标穿透"),
            p.enable_desktop_lyrics,
            Action::ToggleDesktopLyrics,
        ),
        (
            "desktop_lyrics_locked",
            "桌面歌词鼠标穿透锁定",
            None,
            p.desktop_lyrics_locked,
            Action::ToggleDesktopLyricsLocked,
        ),
        (
            "clock_24h",
            "24 小时制数字时钟",
            None,
            p.clock.use_24h,
            Action::ToggleClock24h,
        ),
        (
            "clock_seconds",
            "时钟显示秒数",
            None,
            p.clock.show_seconds,
            Action::ToggleClockSeconds,
        ),
        (
            "file_shelf",
            "文件中转架（拖入刘海/胶囊即暂放，打开锁定不缩回）",
            None,
            tb.enable_file_shelf,
            Action::ToggleFileShelf,
        ),
        (
            "bluetooth_battery",
            "2.4G / 蓝牙无线外设电量监控",
            Some("支持英菲克、RK、罗技、雷蛇 2.4G HID 与蓝牙耳机"),
            tb.enable_bluetooth_battery,
            Action::ToggleBluetoothBattery,
        ),
        (
            "privacy_dots",
            "麦克风 / 摄像头隐私指示灯",
            None,
            tb.enable_privacy_dots,
            Action::TogglePrivacyDots,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        draw_toggle_row(
            g,
            t,
            Rect::xywh(x, cur, w, row_h),
            title,
            sub,
            ctx.tog(key, val),
            ctx.is_hov(&act),
            idx < 9,
            act,
            hits,
        );
        cur += row_h;
    }
    *y = cur + 18.0;

    // 4. 歌词偏移与微模块快捷管理
    draw_section_label(g, t, x, *y, w, "悬停微模块与速记便签");
    *y += 26.0;
    let peek_items: Vec<_> = p
        .peek_bar
        .items
        .iter()
        .filter(|it| it.kind != PeekModuleKind::Pomodoro)
        .collect();
    let cols = 3usize;
    let rows = peek_items.len().div_ceil(cols);
    let card4_h = 46.0 + rows as f32 * 36.0 + 52.0;
    draw_card_frame(g, t, Rect::xywh(x, *y, w, card4_h));
    let mut cur = *y + 10.0;
    // 顶部一行：歌词偏移 + 重置排布
    g.text(
        &format!("歌词时间轴偏移：{:+} ms", p.lyric_offset_ms),
        Rect::xywh(x + 16.0, cur, 190.0, 28.0),
        Font::Mono,
        t.text_secondary.d2d(),
        false,
    );
    let mut bx = x + w - 16.0;
    for (lbl, act) in [
        ("重置排布", Action::ResetPeekBar),
        ("+100ms", Action::StepLyricOffset(100)),
        ("归零", Action::ResetLyricOffset),
        ("-100ms", Action::StepLyricOffset(-100)),
    ] {
        let bw = if lbl == "重置排布" { 74.0 } else { 62.0 };
        bx -= bw;
        draw_compact_button(
            g,
            t,
            Rect::xywh(bx, cur, bw, 26.0),
            lbl,
            false,
            ctx.is_hov(&act),
            act,
            hits,
        );
        bx -= 6.0;
    }
    cur += 38.0;

    let chip_w = (w - 32.0 - (cols - 1) as f32 * 8.0) / cols as f32;
    for (i, item) in peek_items.iter().enumerate() {
        let r_idx = i / cols;
        let c_idx = i % cols;
        let cr = Rect::xywh(
            x + 16.0 + c_idx as f32 * (chip_w + 8.0),
            cur + r_idx as f32 * 36.0,
            chip_w,
            28.0,
        );
        let act = Action::TogglePeekModule(item.kind);
        draw_compact_button(
            g,
            t,
            cr,
            peek_module_label(item.kind),
            item.enabled,
            ctx.is_hov(&act),
            act,
            hits,
        );
    }
    cur += rows as f32 * 36.0 + 4.0;
    draw_action_row(
        g,
        t,
        Rect::xywh(x, cur, w, 48.0),
        &format!("速记便签（当前 {} 条）", ctx.notes.len()),
        ctx.notes.first().map(|n| n.text.as_str()),
        "新增便签",
        false,
        ctx.is_hov(&Action::PromptAddNote),
        false,
        Action::PromptAddNote,
        hits,
    );
    *y = cur + 58.0;
}

fn draw_widgets_page(
    g: &Graphics,
    t: &NativeTheme,
    ctx: &PageCtx<'_>,
    x: f32,
    y: &mut f32,
    w: f32,
    hits: &mut Vec<HitBox>,
) {
    draw_section_label(
        g,
        t,
        x,
        *y,
        w,
        "内置桌面悬浮窗（支持 120–240Hz 高刷与屏幕四边磁吸）",
    );
    *y += 26.0;

    let catalog = [
        ("builtin.file_box", "桌面文件收纳盒（主实例）", true),
        ("builtin.file_box:work", "工作区文件收纳盒", true),
        (
            "builtin.sys_monitor",
            "系统监控悬浮窗（含 2.4G/蓝牙外设）",
            false,
        ),
        ("builtin.notes_todo", "桌面速记与待办悬浮窗", false),
        ("builtin.mini_media", "迷你音乐播放悬浮窗", false),
        ("builtin.desktop_lyrics", "独立桌面歌词条", false),
    ];

    let mut entries: Vec<(String, String, bool)> = catalog
        .into_iter()
        .map(|(id, title, has_folder)| (id.to_string(), title.to_string(), has_folder))
        .collect();
    for pl in ctx.plugins {
        if pl.enabled && pl.manifest.surfaces.floating_widget.enabled {
            entries.push((
                pl.manifest.id.clone(),
                format!("{}（插件悬浮窗）", pl.manifest.name),
                false,
            ));
        }
    }

    for (id, title, has_folder) in entries {
        let wcfg = load_widget_config(&id);
        let is_open = ctx.is_widget_open(&id);
        let theme_name = format!("{:?}", wcfg.theme);
        let rows = if has_folder { 4 } else { 3 };
        let rh = 46.0;
        let card = Rect::xywh(x, *y, w, 40.0 + rows as f32 * rh);
        draw_card_frame(g, t, card);

        // 状态小圆点 + 悬浮窗标题
        let dot_color = if is_open {
            t.success
        } else {
            t.text_muted.with_alpha(0.45)
        };
        g.fill_circle(x + 20.0, *y + 20.0, 3.6, dot_color.d2d());
        g.text(
            &title,
            Rect::xywh(x + 30.0, *y + 9.0, (w - 226.0).max(120.0), 22.0),
            Font::Ui,
            t.text_primary.d2d(),
            false,
        );

        let reset_act = Action::WidgetResetLayout(id.clone());
        let reset_rect = Rect::xywh(x + w - 88.0, *y + 8.0, 74.0, 24.0);
        let toggle_act = Action::ToggleWidgetWindow(id.clone());
        let toggle_rect = Rect::xywh(reset_rect.left - 98.0, *y + 8.0, 90.0, 24.0);
        draw_compact_button(
            g,
            t,
            toggle_rect,
            if is_open {
                "隐藏悬浮窗"
            } else {
                "显示悬浮窗"
            },
            !is_open,
            ctx.is_hov(&toggle_act),
            toggle_act,
            hits,
        );
        draw_compact_button(
            g,
            t,
            reset_rect,
            "重置位置",
            false,
            ctx.is_hov(&reset_act),
            reset_act,
            hits,
        );

        let mut cur = *y + 40.0;
        let cyc_act = Action::WidgetCycleTheme(id.clone());
        draw_action_row(
            g,
            t,
            Rect::xywh(x, cur, w, rh),
            "悬浮窗材质主题",
            Some(&format!("当前：{theme_name}")),
            "切换主题",
            false,
            ctx.is_hov(&cyc_act),
            true,
            cyc_act,
            hits,
        );
        cur += rh;

        let top_act = Action::WidgetToggleTopmost(id.clone());
        draw_toggle_row(
            g,
            t,
            Rect::xywh(x, cur, w, rh),
            "始终置顶于普通窗口之上",
            None,
            if wcfg.always_on_top { 1.0 } else { 0.0 },
            ctx.is_hov(&top_act),
            true,
            top_act,
            hits,
        );
        cur += rh;

        let auto_act = Action::WidgetToggleAutoStart(id.clone());
        draw_toggle_row(
            g,
            t,
            Rect::xywh(x, cur, w, rh),
            "随主程序启动自动展开",
            None,
            if wcfg.auto_start { 1.0 } else { 0.0 },
            ctx.is_hov(&auto_act),
            has_folder,
            auto_act,
            hits,
        );
        cur += rh;

        if has_folder {
            let folder_sub = wcfg
                .folder_path
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("默认映射桌面目录（点击选择文件夹）");
            let pick_act = Action::WidgetPickFolder(id.clone());
            draw_action_row(
                g,
                t,
                Rect::xywh(x, cur, w, rh),
                "映射目录路径",
                Some(folder_sub),
                "选择文件夹",
                false,
                ctx.is_hov(&pick_act),
                false,
                pick_act,
                hits,
            );
        }

        *y += card.bottom - card.top + 14.0;
    }
}

fn draw_notifications_page(
    g: &Graphics,
    t: &NativeTheme,
    ctx: &PageCtx<'_>,
    x: f32,
    y: &mut f32,
    w: f32,
    hits: &mut Vec<HitBox>,
) {
    let n = &ctx.config.notifications;
    let row_h = 50.0;

    draw_section_label(g, t, x, *y, w, "系统与聊天通知聚合");
    *y += 26.0;
    let toggles = [
        (
            "notify_wpn_db",
            "Windows 通知数据库抓取 (WPN DB)",
            n.enable_wpn_db,
            Action::ToggleNotifyWpnDb,
        ),
        (
            "notify_uia_chat",
            "聊天窗口 UIA 智能监听",
            n.enable_uia_chat,
            Action::ToggleNotifyUiaChat,
        ),
        (
            "notify_qq",
            "接收 NTQQ 消息提醒",
            n.enable_qq,
            Action::ToggleNotifyQq,
        ),
        (
            "notify_wechat",
            "接收微信消息提醒",
            n.enable_wechat,
            Action::ToggleNotifyWechat,
        ),
        (
            "notify_email_toast",
            "接收邮件提醒",
            n.enable_email_toast,
            Action::ToggleNotifyEmailToast,
        ),
        (
            "notify_phone_link",
            "接收手机连接 (Phone Link) 提醒",
            n.enable_phone_link,
            Action::ToggleNotifyPhoneLink,
        ),
        (
            "notify_auto_copy_otp",
            "检测到验证码自动复制到剪贴板",
            n.auto_copy_otp,
            Action::ToggleNotifyAutoCopyOtp,
        ),
    ];
    let toggles_len = toggles.len();
    draw_card_frame(g, t, Rect::xywh(x, *y, w, toggles_len as f32 * row_h));
    for (i, (key, title, val, act)) in toggles.into_iter().enumerate() {
        draw_toggle_row(
            g,
            t,
            Rect::xywh(x, *y + i as f32 * row_h, w, row_h),
            title,
            None,
            ctx.tog(key, val),
            ctx.is_hov(&act),
            i + 1 < toggles_len,
            act,
            hits,
        );
    }
    *y += toggles_len as f32 * row_h + 18.0;

    // 局域网短信接力
    draw_section_label(
        g,
        t,
        x,
        *y,
        w,
        "局域网手机短信接力（iOS 快捷指令 / Android 转发）",
    );
    *y += 26.0;
    let inline_t = ctx.inline_drawer_t.clamp(0.0, 1.0);
    let drawer_h = INLINE_EDITOR_HEIGHT * inline_t;
    let sms_inline = n
        .lan_sms_enabled
        .then(|| ctx.inline_for(InlineEditField::LanSmsPort))
        .flatten();
    let sms_h = if n.lan_sms_enabled {
        236.0 + if sms_inline.is_some() { drawer_h } else { 0.0 }
    } else {
        52.0
    };
    draw_card_frame(g, t, Rect::xywh(x, *y, w, sms_h));
    let mut cur = *y;
    draw_toggle_row(
        g,
        t,
        Rect::xywh(x, cur, w, 52.0),
        "启用本地局域网短信接收服务",
        Some(&format!(
            "http://{}:{}/pair（扫码打开配对助手）",
            ctx.lan_sms_ip, n.lan_sms_port
        )),
        ctx.tog("notify_lan_sms", n.lan_sms_enabled),
        ctx.is_hov(&Action::ToggleLanSms),
        n.lan_sms_enabled,
        Action::ToggleLanSms,
        hits,
    );
    if n.lan_sms_enabled {
        cur += 52.0;
        let payload =
            build_lan_sms_pairing_payload(ctx.lan_sms_ip, n.lan_sms_port, ctx.lan_sms_token);
        if let Some(qr) = encode_qr(&payload) {
            draw_qr_matrix(
                g,
                Rect::xywh(x + 16.0, cur + 14.0, 146.0, 146.0),
                qr.size,
                &qr.modules,
            );
        }
        let rx = x + 178.0;
        let rw = (w - 194.0).max(160.0);
        g.text(
            "手机微信/相机扫码打开配对页，若收不到请先放行防火墙端口：",
            Rect::xywh(rx, cur + 12.0, rw, 20.0),
            Font::Small,
            t.text_secondary.d2d(),
            false,
        );
        let port_act = Action::ToggleInlineEdit(InlineEditField::LanSmsPort);
        let col_gap = 8.0;
        let col_w = ((rw - col_gap) * 0.5).clamp(112.0, 168.0);
        let row1_y = cur + 38.0;
        draw_compact_button(
            g,
            t,
            Rect::xywh(rx, row1_y, col_w, 28.0),
            if sms_inline.is_some() {
                "收起端口编辑"
            } else {
                "修改监听端口"
            },
            false,
            ctx.is_hov(&port_act),
            port_act,
            hits,
        );
        draw_compact_button(
            g,
            t,
            Rect::xywh(rx + col_w + col_gap, row1_y, col_w, 28.0),
            "轮换安全令牌",
            false,
            ctx.is_hov(&Action::RotateLanSmsToken),
            Action::RotateLanSmsToken,
            hits,
        );
        let row2_y = row1_y + 36.0;
        draw_compact_button(
            g,
            t,
            Rect::xywh(rx, row2_y, col_w, 28.0),
            "发送本地测试短信",
            true,
            ctx.is_hov(&Action::SendTestLanSms),
            Action::SendTestLanSms,
            hits,
        );
        draw_compact_button(
            g,
            t,
            Rect::xywh(rx + col_w + col_gap, row2_y, col_w, 28.0),
            "放行防火墙端口",
            false,
            ctx.is_hov(&Action::AllowLanSmsFirewall),
            Action::AllowLanSmsFirewall,
            hits,
        );
        let row3_y = row2_y + 36.0;
        let full_btn_w = (col_w * 2.0 + col_gap).min(rw);
        draw_compact_button(
            g,
            t,
            Rect::xywh(rx, row3_y, full_btn_w, 28.0),
            "复制 iOS 快捷指令 / Android 转发配置",
            false,
            ctx.is_hov(&Action::CopyLanSmsTemplate("ios")),
            Action::CopyLanSmsTemplate("ios"),
            hits,
        );
        let ip_hint = if let Some(ts) = ctx.tailscale_ip {
            format!(
                "物理局域网：{}:{} · Tailscale：{}:{}",
                ctx.lan_sms_ip, n.lan_sms_port, ts, n.lan_sms_port
            )
        } else if ctx.lan_sms_candidates.len() > 1 {
            format!(
                "检测到多个局域网地址：{}",
                ctx.lan_sms_candidates.join(" · ")
            )
        } else {
            format!(
                "当前首选物理局域网地址：{}:{}",
                ctx.lan_sms_ip, n.lan_sms_port
            )
        };
        g.text(
            &ip_hint,
            Rect::xywh(rx, row3_y + 34.0, rw, 18.0),
            Font::Small,
            t.text_muted.d2d(),
            false,
        );
        if let Some(ed) = sms_inline {
            if drawer_h > 1.0 {
                let d_rect = Rect::xywh(x, cur + 184.0, w, drawer_h);
                g.with_clip(d_rect, || {
                    let mut inner_hits = Vec::new();
                    draw_inline_editor_drawer(
                        g,
                        t,
                        Rect::xywh(x, cur + 184.0, w, INLINE_EDITOR_HEIGHT),
                        ed,
                        ctx.hovered,
                        false,
                        &mut inner_hits,
                    );
                    if inline_t > 0.7 {
                        hits.extend(inner_hits);
                    }
                });
            }
        }
    }
    *y += sms_h + 18.0;

    // 防代理阻断三通道接力（UDP 自动发现 / 蓝牙 RFCOMM / 可选 HTTPS 中继）
    draw_section_label(g, t, x, *y, w, "防代理阻断多通道接力（无需关闭手机代理）");
    *y += 26.0;
    let relay_inline = n
        .relay_sms_enabled
        .then(|| ctx.inline_for(InlineEditField::RelaySmsUrl))
        .flatten();
    let multi_rows = if n.relay_sms_enabled { 5 } else { 3 };
    let multi_h = 52.0 * multi_rows as f32
        + if relay_inline.is_some() {
            drawer_h
        } else {
            0.0
        };
    draw_card_frame(g, t, Rect::xywh(x, *y, w, multi_h));
    let mut cur = *y;
    draw_toggle_row(
        g,
        t,
        Rect::xywh(x, cur, w, 52.0),
        "局域网 UDP 自动发现最新 IP",
        Some("路由器 DHCP 换 IP 后安卓伴侣自动重寻电脑地址（绝不广播安全令牌）"),
        ctx.tog("notify_lan_udp", n.lan_sms_udp_discovery),
        ctx.is_hov(&Action::ToggleLanSmsUdpDiscovery),
        true,
        Action::ToggleLanSmsUdpDiscovery,
        hits,
    );
    cur += 52.0;
    draw_toggle_row(
        g,
        t,
        Rect::xywh(x, cur, w, 52.0),
        "蓝牙 RFCOMM 免代理直连服务",
        Some("彻底免疫全局 TUN 代理 · UUID: 8A4F7C10-5B3E-4E2A-9D61-787A69736C61"),
        ctx.tog("notify_bt_sms", n.bt_sms_enabled),
        ctx.is_hov(&Action::ToggleBtSms),
        true,
        Action::ToggleBtSms,
        hits,
    );
    cur += 52.0;
    draw_toggle_row(
        g,
        t,
        Rect::xywh(x, cur, w, 52.0),
        "可选自定义 HTTPS 中继轮询（5G / 强代理兜底）",
        Some("支持自建 Cloudflare Worker（见 docs/cloudflare-worker-relay.js）"),
        ctx.tog("notify_relay_sms", n.relay_sms_enabled),
        ctx.is_hov(&Action::ToggleRelaySms),
        n.relay_sms_enabled,
        Action::ToggleRelaySms,
        hits,
    );
    if n.relay_sms_enabled {
        cur += 52.0;
        let url_act = Action::ToggleInlineEdit(InlineEditField::RelaySmsUrl);
        let url_open = relay_inline;
        draw_action_row(
            g,
            t,
            Rect::xywh(x, cur, w, 52.0),
            "HTTPS 中继地址",
            Some(if n.relay_sms_url.trim().is_empty() {
                "未填写（例如 https://xz-relay.yourname.workers.dev）"
            } else {
                &n.relay_sms_url
            }),
            if url_open.is_some() {
                "收起"
            } else {
                "编辑网址"
            },
            url_open.is_some(),
            ctx.is_hov(&url_act),
            url_open.is_none(),
            url_act,
            hits,
        );
        cur += 52.0;
        if let Some(ed) = url_open {
            if drawer_h > 1.0 {
                let d_rect = Rect::xywh(x, cur, w, drawer_h);
                g.with_clip(d_rect, || {
                    let mut inner_hits = Vec::new();
                    draw_inline_editor_drawer(
                        g,
                        t,
                        Rect::xywh(x, cur, w, INLINE_EDITOR_HEIGHT),
                        ed,
                        ctx.hovered,
                        true,
                        &mut inner_hits,
                    );
                    if inline_t > 0.7 {
                        hits.extend(inner_hits);
                    }
                });
            }
            cur += drawer_h;
        }
        draw_action_row(
            g,
            t,
            Rect::xywh(x, cur, w, 52.0),
            "中继连通性校验",
            Some(&format!(
                "每 {} 秒轮询一次 /v1/pull，使用同一安全令牌鉴权",
                n.relay_sms_poll_secs
            )),
            "测试中继",
            true,
            ctx.is_hov(&Action::TestRelaySms),
            false,
            Action::TestRelaySms,
            hits,
        );
    }
    *y += multi_h + 18.0;

    // 本地 IMAP 邮箱监听（内置主流邮箱一键预设 + 原地手风琴展开填写）
    draw_section_label(g, t, x, *y, w, "本地直连 IMAP 邮箱验证码监听");
    *y += 26.0;
    let imap_open_field = ctx.inline_editor.map(|ed| ed.field).filter(|f| {
        matches!(
            f,
            InlineEditField::ImapHost
                | InlineEditField::ImapPort
                | InlineEditField::ImapUser
                | InlineEditField::ImapPass
        )
    });
    let imap_h = if n.imap_enabled {
        52.0 * 7.0
            + if imap_open_field.is_some() {
                drawer_h
            } else {
                0.0
            }
    } else {
        52.0
    };
    draw_card_frame(g, t, Rect::xywh(x, *y, w, imap_h));
    let mut cur = *y;
    draw_toggle_row(
        g,
        t,
        Rect::xywh(x, cur, w, 52.0),
        "启用本地直连 IMAP 轮询",
        Some("密码通过 Windows DPAPI 本机加密存储，永不明文落盘"),
        ctx.tog("notify_imap", n.imap_enabled),
        ctx.is_hov(&Action::ToggleImap),
        n.imap_enabled,
        Action::ToggleImap,
        hits,
    );
    if n.imap_enabled {
        cur += 52.0;
        let (preset_lbl, preset_hint) = imap_preset_label_and_hint(&n.imap_host, n.imap_port);
        draw_dropdown_row(
            g,
            t,
            Rect::xywh(x, cur, w, 52.0),
            "常用邮箱预设",
            Some(preset_hint),
            preset_lbl,
            DropdownId::ImapPreset,
            ctx.is_drop_open(DropdownId::ImapPreset),
            ctx.hovered
                .is_some_and(|a| matches!(a, Action::OpenDropdown(DropdownId::ImapPreset, _))),
            true,
            hits,
        );
        cur += 52.0;

        let host_act = Action::ToggleInlineEdit(InlineEditField::ImapHost);
        let host_open = ctx.inline_for(InlineEditField::ImapHost);
        draw_action_row(
            g,
            t,
            Rect::xywh(x, cur, w, 52.0),
            "IMAP 服务器地址",
            Some(if n.imap_host.is_empty() {
                "未填写（可从上方预设一键选择）"
            } else {
                &n.imap_host
            }),
            if host_open.is_some() {
                "收起"
            } else {
                "编辑地址"
            },
            host_open.is_some(),
            ctx.is_hov(&host_act),
            host_open.is_none(),
            host_act,
            hits,
        );
        cur += 52.0;
        if let Some(ed) = host_open {
            if drawer_h > 1.0 {
                let d_rect = Rect::xywh(x, cur, w, drawer_h);
                g.with_clip(d_rect, || {
                    let mut inner_hits = Vec::new();
                    draw_inline_editor_drawer(
                        g,
                        t,
                        Rect::xywh(x, cur, w, INLINE_EDITOR_HEIGHT),
                        ed,
                        ctx.hovered,
                        true,
                        &mut inner_hits,
                    );
                    if inline_t > 0.7 {
                        hits.extend(inner_hits);
                    }
                });
            }
            cur += drawer_h;
        }

        let port_act = Action::ToggleInlineEdit(InlineEditField::ImapPort);
        let port_open = ctx.inline_for(InlineEditField::ImapPort);
        draw_action_row(
            g,
            t,
            Rect::xywh(x, cur, w, 52.0),
            "TLS 端口",
            Some(&n.imap_port.to_string()),
            if port_open.is_some() {
                "收起"
            } else {
                "编辑端口"
            },
            port_open.is_some(),
            ctx.is_hov(&port_act),
            port_open.is_none(),
            port_act,
            hits,
        );
        cur += 52.0;
        if let Some(ed) = port_open {
            if drawer_h > 1.0 {
                let d_rect = Rect::xywh(x, cur, w, drawer_h);
                g.with_clip(d_rect, || {
                    let mut inner_hits = Vec::new();
                    draw_inline_editor_drawer(
                        g,
                        t,
                        Rect::xywh(x, cur, w, INLINE_EDITOR_HEIGHT),
                        ed,
                        ctx.hovered,
                        true,
                        &mut inner_hits,
                    );
                    if inline_t > 0.7 {
                        hits.extend(inner_hits);
                    }
                });
            }
            cur += drawer_h;
        }

        let user_act = Action::ToggleInlineEdit(InlineEditField::ImapUser);
        let user_open = ctx.inline_for(InlineEditField::ImapUser);
        draw_action_row(
            g,
            t,
            Rect::xywh(x, cur, w, 52.0),
            "邮箱账号",
            Some(if n.imap_user.is_empty() {
                "未填写"
            } else {
                &n.imap_user
            }),
            if user_open.is_some() {
                "收起"
            } else {
                "编辑账号"
            },
            user_open.is_some(),
            ctx.is_hov(&user_act),
            user_open.is_none(),
            user_act,
            hits,
        );
        cur += 52.0;
        if let Some(ed) = user_open {
            if drawer_h > 1.0 {
                let d_rect = Rect::xywh(x, cur, w, drawer_h);
                g.with_clip(d_rect, || {
                    let mut inner_hits = Vec::new();
                    draw_inline_editor_drawer(
                        g,
                        t,
                        Rect::xywh(x, cur, w, INLINE_EDITOR_HEIGHT),
                        ed,
                        ctx.hovered,
                        true,
                        &mut inner_hits,
                    );
                    if inline_t > 0.7 {
                        hits.extend(inner_hits);
                    }
                });
            }
            cur += drawer_h;
        }

        let pass_act = Action::ToggleInlineEdit(InlineEditField::ImapPass);
        let pass_open = ctx.inline_for(InlineEditField::ImapPass);
        draw_action_row(
            g,
            t,
            Rect::xywh(x, cur, w, 52.0),
            "应用授权码",
            Some(if ctx.imap_has_password {
                "已加密保存（点击原地更新）"
            } else {
                "尚未设置"
            }),
            if pass_open.is_some() {
                "收起"
            } else {
                "输入授权码"
            },
            pass_open.is_some(),
            ctx.is_hov(&pass_act),
            pass_open.is_none(),
            pass_act,
            hits,
        );
        cur += 52.0;
        if let Some(ed) = pass_open {
            if drawer_h > 1.0 {
                let d_rect = Rect::xywh(x, cur, w, drawer_h);
                g.with_clip(d_rect, || {
                    let mut inner_hits = Vec::new();
                    draw_inline_editor_drawer(
                        g,
                        t,
                        Rect::xywh(x, cur, w, INLINE_EDITOR_HEIGHT),
                        ed,
                        ctx.hovered,
                        true,
                        &mut inner_hits,
                    );
                    if inline_t > 0.7 {
                        hits.extend(inner_hits);
                    }
                });
            }
            cur += drawer_h;
        }

        draw_action_row(
            g,
            t,
            Rect::xywh(x, cur, w, 52.0),
            "连通性校验",
            Some("测试登录与收件箱读取"),
            "测试连接",
            true,
            ctx.is_hov(&Action::TestImap),
            false,
            Action::TestImap,
            hits,
        );
    }
    *y += imap_h + 18.0;
}

fn draw_plugins_page(
    g: &Graphics,
    t: &NativeTheme,
    ctx: &PageCtx<'_>,
    x: f32,
    y: &mut f32,
    w: f32,
    hits: &mut Vec<HitBox>,
) {
    // 顶部操作栏
    let tab0 = Rect::xywh(x, *y, 108.0, 30.0);
    let tab1 = Rect::xywh(x + 116.0, *y, 108.0, 30.0);
    draw_compact_button(
        g,
        t,
        tab0,
        &format!("已安装 ({})", ctx.plugins.len()),
        ctx.plugins_subtab == 0,
        ctx.is_hov(&Action::SetPluginsSubTab(0)),
        Action::SetPluginsSubTab(0),
        hits,
    );
    draw_compact_button(
        g,
        t,
        tab1,
        "开源市场",
        ctx.plugins_subtab == 1,
        ctx.is_hov(&Action::SetPluginsSubTab(1)),
        Action::SetPluginsSubTab(1),
        hits,
    );
    let mut rx = x + w;
    for (lbl, act) in [
        ("打开目录", Action::OpenPluginsFolder),
        ("导入插件", Action::ImportLocalPluginFolder),
        ("热重载", Action::ReloadPlugins),
    ] {
        let bw = 76.0;
        rx -= bw;
        draw_compact_button(
            g,
            t,
            Rect::xywh(rx, *y, bw, 30.0),
            lbl,
            false,
            ctx.is_hov(&act),
            act,
            hits,
        );
        rx -= 8.0;
    }
    *y += 46.0;

    if ctx.plugins_subtab == 0 {
        draw_section_label(g, t, x, *y, w, "本地已安装插件（独立 plugins/ 目录热加载）");
        *y += 26.0;
        if ctx.plugins.is_empty() {
            let empty = Rect::xywh(x, *y, w, 72.0);
            draw_card_frame(g, t, empty);
            g.text(
                "当前暂无外部插件，可点击右上角「导入插件」或切换至「开源市场」一键安装。",
                empty,
                Font::Small,
                t.text_muted.d2d(),
                true,
            );
            *y += 88.0;
        } else {
            let rh = 60.0;
            let card = Rect::xywh(x, *y, w, ctx.plugins.len() as f32 * rh);
            draw_card_frame(g, t, card);
            for (i, plug) in ctx.plugins.iter().enumerate() {
                let r = Rect::xywh(x, *y + i as f32 * rh, w, rh);
                let sub = format!("{} · v{}", plug.manifest.id, plug.manifest.version);
                let tog_act = Action::TogglePluginEnabled(plug.manifest.id.clone());
                draw_toggle_row(
                    g,
                    t,
                    Rect::xywh(r.left, r.top, w - 72.0, rh),
                    &plug.manifest.name,
                    Some(&sub),
                    if plug.enabled { 1.0 } else { 0.0 },
                    ctx.is_hov(&tog_act),
                    i + 1 < ctx.plugins.len(),
                    tog_act,
                    hits,
                );
                let del_act = Action::UninstallPlugin(plug.manifest.id.clone());
                draw_compact_button(
                    g,
                    t,
                    Rect::xywh(x + w - 72.0, r.top + 16.0, 56.0, 28.0),
                    "卸载",
                    false,
                    ctx.is_hov(&del_act),
                    del_act,
                    hits,
                );
            }
            *y += card.bottom - card.top + 18.0;
        }
    } else {
        draw_section_label(g, t, x, *y, w, "官方开源插件市场（SHA-256 签名校验）");
        *y += 26.0;
        let bar = Rect::xywh(x, *y, w, 46.0);
        draw_card_frame(g, t, bar);
        let q_text = if ctx.marketplace_query.trim().is_empty() {
            "全部插件（点击搜索关键词）".to_string()
        } else {
            format!("筛选：{}", ctx.marketplace_query)
        };
        draw_action_row(
            g,
            t,
            bar,
            &q_text,
            None,
            "搜索 / 刷新",
            false,
            ctx.is_hov(&Action::PromptMarketplaceSearch),
            false,
            Action::PromptMarketplaceSearch,
            hits,
        );
        *y += 58.0;

        match ctx.marketplace_state {
            MarketplaceFetchState::Idle | MarketplaceFetchState::Loading => {
                let box_r = Rect::xywh(x, *y, w, 64.0);
                draw_card_frame(g, t, box_r);
                draw_action_row(
                    g,
                    t,
                    box_r,
                    "正在拉取插件市场目录…",
                    None,
                    "立即刷新",
                    true,
                    ctx.is_hov(&Action::RefreshMarketplace),
                    false,
                    Action::RefreshMarketplace,
                    hits,
                );
                *y += 80.0;
            }
            MarketplaceFetchState::Error(err) => {
                let box_r = Rect::xywh(x, *y, w, 64.0);
                draw_card_frame(g, t, box_r);
                draw_action_row(
                    g,
                    t,
                    box_r,
                    "拉取插件市场失败",
                    Some(err),
                    "重试",
                    true,
                    ctx.is_hov(&Action::RefreshMarketplace),
                    false,
                    Action::RefreshMarketplace,
                    hits,
                );
                *y += 80.0;
            }
            MarketplaceFetchState::Loaded { index, .. } => {
                let q = ctx.marketplace_query.trim().to_ascii_lowercase();
                let list: Vec<_> = index
                    .plugins
                    .iter()
                    .filter(|pl| {
                        q.is_empty()
                            || pl.name.to_ascii_lowercase().contains(&q)
                            || pl.description.to_ascii_lowercase().contains(&q)
                    })
                    .collect();
                let rh = 60.0;
                let card = Rect::xywh(x, *y, w, (list.len().max(1)) as f32 * rh);
                draw_card_frame(g, t, card);
                if list.is_empty() {
                    g.text("无匹配插件", card, Font::Small, t.text_muted.d2d(), true);
                } else {
                    for (i, pl) in list.iter().enumerate() {
                        let installed = ctx.plugins.iter().any(|p| p.manifest.id == pl.id);
                        let busy = ctx.installing_plugin_id == Some(pl.id.as_str());
                        let lbl = if busy {
                            "安装中…"
                        } else if installed {
                            "重装/更新"
                        } else {
                            "一键安装"
                        };
                        let act = Action::InstallMarketplacePlugin(pl.id.clone());
                        draw_action_row(
                            g,
                            t,
                            Rect::xywh(x, *y + i as f32 * rh, w, rh),
                            &format!("{} · v{}", pl.name, pl.version),
                            Some(&pl.description),
                            lbl,
                            !installed,
                            ctx.is_hov(&act),
                            i + 1 < list.len(),
                            act,
                            hits,
                        );
                    }
                }
                *y += card.bottom - card.top + 18.0;
            }
        }
    }
}

fn draw_system_page(
    g: &Graphics,
    t: &NativeTheme,
    ctx: &PageCtx<'_>,
    x: f32,
    y: &mut f32,
    w: f32,
    hits: &mut Vec<HitBox>,
) {
    let d = &ctx.config.display;
    let perf = &ctx.config.performance;
    let row_h = 52.0;

    // 1. 启动与显示
    draw_section_label(g, t, x, *y, w, "启动与显示");
    *y += 26.0;
    draw_card_frame(g, t, Rect::xywh(x, *y, w, row_h * 4.0));
    let mut cur = *y;
    draw_toggle_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "Windows 开机自动启动",
        Some("写入当前用户注册表自启项，托盘静默常驻"),
        ctx.tog("autostart", ctx.autostart),
        ctx.is_hov(&Action::ToggleAutostart),
        true,
        Action::ToggleAutostart,
        hits,
    );
    cur += row_h;
    draw_action_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "Windows 正式软件注册表登记",
        Some(if ctx.app_registered {
            "已登记到「已安装的应用」、App Paths 与开始菜单快捷方式（免 UAC）"
        } else {
            "尚未登记到当前用户 HKCU 注册表（点击立即登记）"
        }),
        if ctx.app_registered {
            "取消登记"
        } else {
            "立即登记"
        },
        !ctx.app_registered,
        ctx.is_hov(&Action::ToggleAppRegistration),
        true,
        Action::ToggleAppRegistration,
        hits,
    );
    cur += row_h;
    draw_toggle_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "在屏幕顶部显示灵动岛",
        None,
        ctx.tog("island_visible", ctx.config.general.island_visible),
        ctx.is_hov(&Action::ToggleIslandVisible),
        true,
        Action::ToggleIslandVisible,
        hits,
    );
    cur += row_h;
    let mon_label = match d.monitor_strategy {
        MonitorStrategy::Primary => "仅主显示器",
        MonitorStrategy::ActiveCursor => "跟随当前光标屏幕",
    };
    draw_dropdown_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "多显示器停靠策略",
        None,
        mon_label,
        DropdownId::MonitorStrategy,
        ctx.is_drop_open(DropdownId::MonitorStrategy),
        false,
        false,
        hits,
    );
    *y = cur + row_h + 18.0;

    // 2. 性能与渲染
    draw_section_label(
        g,
        t,
        x,
        *y,
        w,
        "性能与渲染引擎（100% 纯原生 DirectComposition + Direct2D）",
    );
    *y += 26.0;
    draw_card_frame(g, t, Rect::xywh(x, *y, w, row_h * 6.0));
    let mut cur = *y;
    let fps_label = match perf.fps_mode {
        FpsMode::Auto => "智能自适应高刷",
        FpsMode::Manual(f) => match f {
            30 => "锁定 30 FPS",
            60 => "锁定 60 FPS",
            90 => "锁定 90 FPS",
            120 => "锁定 120 FPS",
            144 => "锁定 144 FPS",
            165 => "锁定 165 FPS",
            _ => "锁定 240 FPS",
        },
    };
    draw_dropdown_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "渲染帧率上限",
        Some("静态待机自动进入 0 FPS 阻塞休眠"),
        fps_label,
        DropdownId::FpsMode,
        ctx.is_drop_open(DropdownId::FpsMode),
        false,
        true,
        hits,
    );
    cur += row_h;

    let gpu_label = match perf.gpu_preference {
        GpuPreference::Auto => "系统自动".to_string(),
        GpuPreference::LowPower => "优先核显（省电）".to_string(),
        GpuPreference::HighPerformance => "优先独显（高性能）".to_string(),
        GpuPreference::AdapterLuid(luid) => ctx
            .gpu_adapters
            .iter()
            .find(|a| a.luid == luid)
            .map(|a| a.name.clone())
            .unwrap_or_else(|| format!("指定显卡 ({luid:#x})")),
    };
    draw_dropdown_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "GPU 渲染适配器",
        None,
        &gpu_label,
        DropdownId::GpuPreference,
        ctx.is_drop_open(DropdownId::GpuPreference),
        false,
        true,
        hits,
    );
    cur += row_h;

    for (idx, (key, title, val, act)) in [
        (
            "zero_fps_sleep",
            "隐藏微刘海静态 0 FPS 事件休眠",
            perf.dormant_zero_fps_sleep,
            Action::ToggleZeroFpsSleep,
        ),
        (
            "battery_throttle",
            "电池供电时自动节能降频",
            perf.battery_saver_throttle,
            Action::ToggleBatteryThrottle,
        ),
        (
            "fullscreen_pause",
            "全屏应用运行时暂停后台渲染",
            perf.fullscreen_pause,
            Action::ToggleFullscreenPause,
        ),
        (
            "perf_overlay",
            "显示实时帧率 / 渲染耗时调试角标",
            perf.show_perf_overlay,
            Action::TogglePerfOverlay,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        draw_toggle_row(
            g,
            t,
            Rect::xywh(x, cur, w, row_h),
            title,
            None,
            ctx.tog(key, val),
            ctx.is_hov(&act),
            idx < 3,
            act,
            hits,
        );
        cur += row_h;
    }
    *y = cur + 18.0;

    // 3. 跨版本独立配置与备份
    draw_section_label(g, t, x, *y, w, "跨版本独立配置与备份");
    *y += 26.0;
    draw_card_frame(g, t, Rect::xywh(x, *y, w, row_h * 3.0));
    let mut cur = *y;
    let data_dir_str = app_data_dir().to_string_lossy().to_string();
    draw_action_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "独立用户配置目录（跨版本共享，升级不丢失）",
        Some(&data_dir_str),
        "打开目录",
        false,
        ctx.is_hov(&Action::OpenDataFolder),
        true,
        Action::OpenDataFolder,
        hits,
    );
    cur += row_h;
    draw_action_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "导出整包配置备份 (TOML)",
        Some("打包主配置、IMAP 设置、悬浮窗布局与插件自定义参数（不含明文密码）"),
        "导出配置",
        false,
        ctx.is_hov(&Action::ExportProfileBundle),
        true,
        Action::ExportProfileBundle,
        hits,
    );
    cur += row_h;
    draw_action_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "导入配置备份",
        Some("从备份文件恢复全部设置并自动热重载"),
        "导入配置",
        false,
        ctx.is_hov(&Action::ImportProfileBundle),
        false,
        Action::ImportProfileBundle,
        hits,
    );
    *y = cur + row_h + 18.0;

    // 4. 关于与版本更新
    draw_section_label(g, t, x, *y, w, "关于 XzIsland Native");
    *y += 26.0;
    draw_card_frame(g, t, Rect::xywh(x, *y, w, row_h * 3.0));
    let mut cur = *y;
    let ver_sub = format!(
        "v{} · 当前设置进程 {:.1} MB · MIT 开源",
        env!("CARGO_PKG_VERSION"),
        ctx.memory_mb
    );
    let (upd_btn, upd_sub) = match ctx.update_state {
        UpdateCheckState::Idle => ("检查更新", ver_sub),
        UpdateCheckState::Checking => ("检查中…", "正在查询 GitHub Releases 最新版本…".to_string()),
        UpdateCheckState::UpToDate(info) => {
            ("已是最新", format!("当前 v{} 已为最新版本", info.tag_name))
        }
        UpdateCheckState::Available(info) => (
            "前往下载",
            format!("发现新版本 {}，点击打开 GitHub 发布页", info.tag_name),
        ),
        UpdateCheckState::Error(e) => ("重试检查", format!("检查失败：{e}")),
    };
    let upd_act = match ctx.update_state {
        UpdateCheckState::Available(info) => Action::OpenPublicUrl(info.html_url.clone()),
        _ => Action::CheckUpdates,
    };
    draw_action_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "版本与在线更新",
        Some(&upd_sub),
        upd_btn,
        matches!(ctx.update_state, UpdateCheckState::Available(_)),
        ctx.is_hov(&upd_act),
        true,
        upd_act,
        hits,
    );
    cur += row_h;

    draw_action_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "导出 AI 上手上下文 (JSON)",
        Some("复制运行目录与插件快照供 AI Agent 快速协作"),
        "复制 JSON",
        false,
        ctx.is_hov(&Action::CopyAiContext),
        true,
        Action::CopyAiContext,
        hits,
    );
    cur += row_h;

    let gh_act = Action::OpenPublicUrl(GITHUB_RELEASES_URL.to_string());
    draw_action_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "GitHub 开源仓库与发布页",
        Some("github.com/XiaozhuangXzsg/XzWinTools"),
        "访问仓库",
        false,
        ctx.is_hov(&gh_act),
        false,
        gh_act,
        hits,
    );
    *y = cur + row_h + 18.0;
}

pub fn peek_module_label(kind: PeekModuleKind) -> &'static str {
    match kind {
        PeekModuleKind::MiniMedia => "迷你媒体",
        PeekModuleKind::Waveform => "频谱波形",
        PeekModuleKind::Microphone => "麦克风",
        PeekModuleKind::Battery => "电量环",
        PeekModuleKind::Cpu => "CPU 负载",
        PeekModuleKind::Gpu => "GPU 负载",
        PeekModuleKind::Memory => "内存占用",
        PeekModuleKind::Network => "网速 ↑↓",
        PeekModuleKind::DiskIo => "磁盘 R/W",
        PeekModuleKind::Clock => "数字时钟",
        PeekModuleKind::PluginRings => "插件微环",
        PeekModuleKind::Pomodoro => "计时",
        PeekModuleKind::BluetoothBattery => "2.4G/蓝牙电量",
        PeekModuleKind::Privacy => "隐私灯",
    }
}

pub fn timezone_options_for_dropdown(cur: &ClockTimezone) -> Vec<(String, bool)> {
    TIMEZONE_PRESETS
        .iter()
        .map(|&(label, minutes)| {
            let selected = match (cur, minutes) {
                (ClockTimezone::System, None) => true,
                (ClockTimezone::UtcOffset { minutes: m, .. }, Some(x)) => *m == x,
                _ => false,
            };
            (label.to_string(), selected)
        })
        .collect()
}
