use std::collections::HashMap;

use xz_bridges::{environment::GpuAdapterInfo, updater::ReleaseInfo, weather::WeatherSnapshot};
use xz_core::{
    app_data_dir, current_clock_datetime, qr::QrMatrix, AppConfig, BrowserCcSnapshot,
    ClockTimezone, CoreThemeFamily, FontPreset, FpsMode, GpuPreference, GuardSensitivityPreset,
    IslandSizePreset, IslandStyle, LiquidGlassEngine, LiquidGlassTone, MaterialClarityPreset,
    MediaVisualEffect, MonitorStrategy, PeekModuleKind, PluginCardSnapshot, QuickNote, ThemeMode,
    WallpaperPalette, WidgetInstanceConfig, COLLAPSE_DELAY_MS_RANGE, EXPANDED_HEIGHT_RANGE,
    GITHUB_RELEASES_URL, GLASS_REFRACTION_RANGE, HOVER_HEIGHT_RANGE, LIQUID_GLASS_OPACITY_RANGE,
    MAX_TRIGGER_SPEED_RANGE, MEDIA_BEAT_INTENSITY_RANGE, TIMEZONE_PRESETS,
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
    pub widget_filter: usize,
    pub expanded_widget_id: Option<&'a str>,
    pub marketplace_query: &'a str,
    pub marketplace_state: &'a MarketplaceFetchState,
    pub installing_plugin_id: Option<&'a str>,
    pub update_state: &'a UpdateCheckState,
    pub lan_sms_token: &'a str,
    pub lan_sms_ip: &'a str,
    pub lan_sms_candidates: &'a [String],
    pub tailscale_ip: Option<&'a str>,
    pub imap_has_password: bool,
    pub gemini_has_key: bool,
    pub cached_weather: &'a WeatherSnapshot,
    pub browser_cc: &'a BrowserCcSnapshot,
    pub cc_pair_remaining_secs: u64,
    pub lan_sms_qr: Option<&'a QrMatrix>,
    pub widget_configs: &'a HashMap<String, WidgetInstanceConfig>,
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

    pub fn is_hov(&self, act: &Action) -> bool {
        self.hovered == Some(act)
    }

    pub fn is_drop_hov(&self, id: DropdownId) -> bool {
        matches!(self.hovered, Some(Action::OpenDropdown(h, _)) if *h == id)
    }

    pub fn widget_config(&self, id: &str) -> WidgetInstanceConfig {
        self.widget_configs
            .get(id)
            .cloned()
            .unwrap_or_else(|| WidgetInstanceConfig {
                plugin_id: id.to_owned(),
                ..WidgetInstanceConfig::default()
            })
    }

    fn is_drop_open(&self, id: DropdownId) -> bool {
        self.open_dropdown.is_some_and(|d| d.id == id)
    }

    fn inline_for(&self, field: InlineEditField) -> Option<&'a InlineEditorState> {
        self.inline_editor.filter(|ed| ed.field == field)
    }

    pub fn is_widget_open(&self, id: &str) -> bool {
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
        let sliders: [(&str, String, f32, SliderId); 7] = [
            (
                "左侧磨砂穿透度",
                format!("{:.0}%", p.settings_glass_opacity * 100.0),
                (p.settings_glass_opacity - 0.45) / (0.92 - 0.45),
                SliderId::SettingsGlassOpacity,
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
    let total_rows = 9 + extra_sync_rows + extra_custom_font;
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
        ctx.is_drop_hov(DropdownId::MaterialClarity),
        div,
        hits,
    );

    // 液态玻璃光学引擎（Crystal / Liquid / Glisse / Lens / Classic 实时切换）
    let (r, div) = next_row(&mut rem);
    let engine_label = match p.liquid_glass_engine {
        LiquidGlassEngine::Crystal => "Crystal · 水晶透镜（高透折射）",
        LiquidGlassEngine::Liquid => "Liquid · 边缘膨胀高透",
        LiquidGlassEngine::Glisse => "Glisse · iOS 26 物理折射",
        LiquidGlassEngine::Lens => "Lens · 光学透镜色散",
        LiquidGlassEngine::Classic => "Classic · 经典毛玻璃",
    };
    draw_dropdown_row(
        g,
        t,
        r,
        "液态玻璃光学引擎",
        Some("全局实时切换灵动岛、悬浮窗、设置栏与程序坞的 HLSL 折射管线"),
        engine_label,
        DropdownId::LiquidGlassEngine,
        ctx.is_drop_open(DropdownId::LiquidGlassEngine),
        ctx.is_drop_hov(DropdownId::LiquidGlassEngine),
        div,
        hits,
    );

    // 液态玻璃不透明度（0% 全透水晶 ~ 85% 浓郁半实玻璃，全局实时同步）
    let (r, div) = next_row(&mut rem);
    let (op_min, op_max) = LIQUID_GLASS_OPACITY_RANGE;
    draw_slider_row(
        g,
        t,
        r,
        "液态玻璃不透明度",
        &format!("{:.0}%", p.liquid_glass_opacity * 100.0),
        ((p.liquid_glass_opacity - op_min) / (op_max - op_min)).clamp(0.0, 1.0),
        SliderId::LiquidGlassOpacity,
        div,
        hits,
    );

    // 液态玻璃折射度（0% 平面零畸变 ~ 100% 强水滴曲边折射，全局实时同步）
    let (r, div) = next_row(&mut rem);
    let (rf_min, rf_max) = GLASS_REFRACTION_RANGE;
    draw_slider_row(
        g,
        t,
        r,
        "液态玻璃折射度",
        &format!("{:.0}%", p.glass_refraction * 100.0),
        ((p.glass_refraction - rf_min) / (rf_max - rf_min)).clamp(0.0, 1.0),
        SliderId::GlassRefraction,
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
        ctx.is_drop_hov(DropdownId::FontPreset),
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
        ctx.is_drop_hov(DropdownId::FontScale),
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
        let (hh_min, hh_max) = HOVER_HEIGHT_RANGE;
        let (eh_min, eh_max) = EXPANDED_HEIGHT_RANGE;
        let (cd_min, cd_max) = COLLAPSE_DELAY_MS_RANGE;
        let (sp_min, sp_max) = MAX_TRIGGER_SPEED_RANGE;
        let (mb_min, mb_max) = MEDIA_BEAT_INTENSITY_RANGE;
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
                (p.hover_height - hh_min) / (hh_max - hh_min),
                SliderId::HoverHeight,
            ),
            (
                "展开大窗高度",
                format!("{:.0} px", p.expanded_height),
                (p.expanded_height - eh_min) / (eh_max - eh_min),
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
                (p.collapse_delay_ms as f32 - cd_min as f32) / (cd_max - cd_min) as f32,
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
                (d.max_trigger_speed_px_s - sp_min) / (sp_max - sp_min),
                SliderId::MaxTriggerSpeed,
            ),
            (
                "音频律动响应强度",
                format!("{:.0}%", p.media_beat_intensity * 100.0),
                (p.media_beat_intensity - mb_min) / (mb_max - mb_min),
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
    let card3_rows = 19;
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

    let lyric_tr_label = match p.lyric_transition_mode {
        xz_core::LyricTransitionMode::Random => "随机（每首歌切换）",
        xz_core::LyricTransitionMode::BlurFade => "模糊淡变（唱词进度）",
        xz_core::LyricTransitionMode::Slide => "滑动（唱词进度）",
        xz_core::LyricTransitionMode::Fade => "渐隐渐现（唱词进度）",
        xz_core::LyricTransitionMode::Flip => "翻牌（按字词播放）",
        xz_core::LyricTransitionMode::Typewriter => "打字机（按字词播放）",
        xz_core::LyricTransitionMode::Particles => "粒子（按字词播放）",
        xz_core::LyricTransitionMode::Ink => "墨水（按字词播放）",
        xz_core::LyricTransitionMode::Snowflake => "雪花（按字词播放）",
        xz_core::LyricTransitionMode::Sakura => "樱花瓣（按字词播放）",
    };
    draw_dropdown_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "灵动岛歌词转场动效",
        Some("随机覆盖全部 9 种转场；有逐字时间轴时自动切换唱词进度或逐字播放"),
        lyric_tr_label,
        DropdownId::LyricTransitionMode,
        ctx.is_drop_open(DropdownId::LyricTransitionMode),
        !p.enable_lyric_transition,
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

    let media_toggles = [
        (
            "smart_immersive_lyrics",
            "智能沉浸式歌词胶囊",
            Some("播放音乐时悬停自动呈现左封面·中歌词·右三键"),
            p.smart_immersive_lyrics,
            Action::ToggleSmartLyrics,
        ),
        (
            "enable_lyric_transition",
            "灵动岛歌词转场动画",
            Some("关闭后歌词直接切换，零粒子与转场开销"),
            p.enable_lyric_transition,
            Action::ToggleLyricTransition,
        ),
        (
            "enable_fluid_ambient_glow",
            "流体环境辉光（歌词动效联动取色）",
            Some("开启时翻牌/打字机/墨水/粒子随封面辉光取色，关闭切为高对比灰阶"),
            p.enable_fluid_ambient_glow,
            Action::ToggleFluidAmbientGlow,
        ),
        (
            "online_lyrics",
            "全语言在线同步歌词（网易云 / QQ 音乐 / LRCLIB）",
            Some("全面支持中/英/日/韩歌词模糊匹配与假名保护"),
            p.enable_online_lyrics,
            Action::ToggleOnlineLyrics,
        ),
        (
            "show_lyric_translation",
            "显示外语歌词双语翻译",
            Some("网易云/QQ 音乐含翻译轨时，副行柔和显示中文翻译"),
            p.show_lyric_translation,
            Action::ToggleLyricTranslation,
        ),
        (
            "force_simplified_lyrics",
            "仅中文歌词转简体（保护日语汉字）",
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
            "桌面歌词鼠标穿透锁定（全局快捷键 Ctrl+Alt+L 解锁）",
            Some("开启后鼠标完全穿透歌词条，可在托盘 / 灵动岛 / 设置或 Ctrl+Alt+L 解锁"),
            p.desktop_lyrics_locked,
            Action::ToggleDesktopLyricsLocked,
        ),
        (
            "desktop_lyrics_transparent",
            "桌面歌词全透明无边框背景（QQ 音乐风格）",
            Some("纯透明底 + 双层高对比描边投影，关闭可切回液态玻璃胶囊底"),
            p.desktop_lyrics_transparent,
            Action::ToggleDesktopLyricsTransparent,
        ),
        (
            "desktop_lyrics_karaoke",
            "桌面歌词卡拉 OK 逐字进度扫色",
            None,
            p.desktop_lyrics_karaoke,
            Action::ToggleDesktopLyricsKaraoke,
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
            "文件中转架（支持原生 OLE 拖入与拖出至微信/QQ/资源管理器）",
            Some("默认复制模式不删原文件，按住 Shift 拖出为移动"),
            tb.enable_file_shelf,
            Action::ToggleFileShelf,
        ),
        (
            "shelf_auto_remove",
            "拖出文件后自动移出暂存架",
            Some("关闭则保留暂存条目方便多次拖放"),
            tb.auto_remove_shelf_after_drag,
            Action::ToggleShelfAutoRemove,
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
    ];
    let last_media_toggle = media_toggles.len().saturating_sub(1);
    for (idx, (key, title, sub, val, act)) in media_toggles.into_iter().enumerate() {
        draw_toggle_row(
            g,
            t,
            Rect::xywh(x, cur, w, row_h),
            title,
            sub,
            ctx.tog(key, val),
            ctx.is_hov(&act),
            idx < last_media_toggle,
            act,
            hits,
        );
        cur += row_h;
    }
    *y = cur + 18.0;

    // 3.5 YouTube / B站三通道实时字幕捕捉
    draw_section_label(g, t, x, *y, w, "YouTube / B站实时字幕捕捉（三通道融合）");
    *y += 26.0;
    let cc_cfg = &ctx.config.browser_cc;
    let cc_live = ctx.browser_cc;
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
    let cc_fresh = cc_live.active
        && !cc_live.text.trim().is_empty()
        && (cc_live.updated_ms == 0 || now_ms.saturating_sub(cc_live.updated_ms) <= 6_500);
    let pair_rem = ctx.cc_pair_remaining_secs;
    let cc_status_sub = if cc_fresh {
        let ch = match cc_live.channel.as_str() {
            "extension" => "伴侣扩展",
            "uia" => "原生 UIA",
            "live_captions" => "Win11 实时字幕",
            _ => "CC",
        };
        format!(
            "活跃捕捉中：{}（{}） · {}",
            cc_live.source,
            ch,
            cc_live.text.chars().take(24).collect::<String>()
        )
    } else if pair_rem > 0 {
        format!("配对窗口已开启（剩余 {pair_rem} 秒）· 请点击浏览器扩展弹窗「一键自动配对」")
    } else {
        "优先级：MV3 伴侣扩展（后台/双语）> 原生 UIA（免装扩展）> Win11 实时字幕".to_owned()
    };
    let cc_rows = 9usize;
    draw_card_frame(g, t, Rect::xywh(x, *y, w, cc_rows as f32 * row_h));
    let mut cur = *y;
    for (key, title, sub, val, act) in [
        (
            "browser_cc_enabled",
            "启用 YouTube / B站实时字幕捕捉",
            Some(cc_status_sub.as_str()),
            cc_cfg.enabled,
            Action::ToggleBrowserCc,
        ),
        (
            "browser_cc_show_island",
            "灵动岛本体显示实时字幕",
            Some("胶囊/悬停窄岛单行展示，展开歌词页展示双语与近 6 条上下文"),
            cc_cfg.show_on_island,
            Action::ToggleBrowserCcShowOnIsland,
        ),
        (
            "browser_cc_auto_pop",
            "有字幕时未固定微刘海自动展开",
            Some("默认关闭不打扰；开启后有视频字幕自动拉宽，停止约 5 秒后缩回"),
            cc_cfg.auto_pop_dormant_notch,
            Action::ToggleBrowserCcAutoPop,
        ),
        (
            "browser_cc_uia",
            "免扩展原生 UIA 兜底",
            Some("扫描可见的 Chrome / Edge / Brave / Arc / Firefox / Vivaldi 视频窗口"),
            cc_cfg.enable_uia_fallback,
            Action::ToggleBrowserCcUiaFallback,
        ),
        (
            "browser_cc_live_captions",
            "Win11 系统实时字幕兜底（Live Captions）",
            Some("按 Win+Ctrl+L 开启系统实时字幕后，无 CC 的生肉视频与直播也能上岛"),
            cc_cfg.enable_live_captions_fallback,
            Action::ToggleBrowserCcLiveCaptionsFallback,
        ),
        (
            "browser_cc_hide_page",
            "通知伴侣扩展隐藏网页原字幕",
            Some("避免浏览器自带字幕与灵动岛/桌面歌词条重叠"),
            cc_cfg.hide_page_captions,
            Action::ToggleBrowserCcHidePageCaptions,
        ),
    ] {
        draw_toggle_row(
            g,
            t,
            Rect::xywh(x, cur, w, row_h),
            title,
            sub,
            ctx.tog(key, val),
            ctx.is_hov(&act),
            true,
            act,
            hits,
        );
        cur += row_h;
    }
    let pair_btn = if pair_rem > 0 {
        format!("配对中 ({pair_rem}s)")
    } else {
        "开启 60 秒配对".to_owned()
    };
    draw_action_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "浏览器伴侣一键自动配对",
        Some("仅放行本机 chrome-extension:// / edge-extension:// 来源自动获取令牌"),
        &pair_btn,
        pair_rem > 0,
        ctx.is_hov(&Action::StartBrowserCcPairing),
        true,
        Action::StartBrowserCcPairing,
        hits,
    );
    cur += row_h;
    let companion_dir = xz_core::browser_companion_dir();
    let companion_hint = format!(
        "在扩展页开启开发者模式后加载解压目录：{}",
        companion_dir.display()
    );
    draw_action_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "打开浏览器伴侣扩展目录",
        Some(&companion_hint),
        "打开目录",
        false,
        ctx.is_hov(&Action::OpenBrowserCcFolder),
        true,
        Action::OpenBrowserCcFolder,
        hits,
    );
    cur += row_h;
    let token_hint = format!(
        "本地桥接 127.0.0.1:{} · 如不方便自动配对，可复制令牌粘贴到扩展弹窗",
        cc_cfg.bridge_port
    );
    draw_action_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "手动复制伴侣扩展认证令牌（回退）",
        Some(&token_hint),
        "复制令牌",
        false,
        ctx.is_hov(&Action::CopyBrowserCcToken),
        false,
        Action::CopyBrowserCcToken,
        hits,
    );
    cur += row_h;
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
    *y = cur + 62.0;

    // 5. Gemini AI 聊天助手配置（纯 Rust WinHTTP 流式输出 + DPAPI 密钥加密 + 自定义反代）
    draw_section_label(
        g,
        t,
        x,
        *y,
        w,
        "Gemini AI 对话助手（灵动岛 AI 页签 & 桌面悬浮窗）",
    );
    *y += 26.0;
    let ai = &ctx.config.ai;
    let ai_has_key = ctx.gemini_has_key;
    let inline_t = ctx.inline_drawer_t.clamp(0.0, 1.0);
    let ai_drawer_open = ctx.inline_for(InlineEditField::GeminiApiKey).is_some()
        || ctx.inline_for(InlineEditField::GeminiBaseUrl).is_some()
        || ctx.inline_for(InlineEditField::GeminiModel).is_some()
        || ctx
            .inline_for(InlineEditField::GeminiSystemPrompt)
            .is_some();
    let ai_drawer_h = if ai_drawer_open {
        INLINE_EDITOR_HEIGHT * inline_t
    } else {
        0.0
    };
    let ai_card_h = 6.0 * row_h + ai_drawer_h;
    draw_card_frame(g, t, Rect::xywh(x, *y, w, ai_card_h));
    let mut ay = *y;
    draw_toggle_row(
        g,
        t,
        Rect::xywh(x, ay, w, row_h),
        "启用 Gemini AI 对话助手",
        Some("开启后在灵动岛顶栏显示 AI 页签并允许独立 AI 悬浮窗（支持原地中文输入与流式回复）"),
        ctx.tog("gemini_ai_enabled", ai.enabled),
        ctx.is_hov(&Action::ToggleGeminiEnabled),
        true,
        Action::ToggleGeminiEnabled,
        hits,
    );
    ay += row_h;
    let key_sub = if ai_has_key {
        "已通过 Windows DPAPI 加密保存于本地 secrets.toml（不会明文落盘）"
    } else {
        "尚未填写密钥：支持从 Google AI Studio 获取或配合第三方反代使用"
    };
    draw_action_row(
        g,
        t,
        Rect::xywh(x, ay, w, row_h),
        "Gemini API Key",
        Some(key_sub),
        if ai_has_key {
            "更新密钥"
        } else {
            "填写密钥"
        },
        !ai_has_key,
        ctx.is_hov(&Action::ToggleInlineEdit(InlineEditField::GeminiApiKey)),
        true,
        Action::ToggleInlineEdit(InlineEditField::GeminiApiKey),
        hits,
    );
    ay += row_h;
    if let Some(ed) = ctx.inline_for(InlineEditField::GeminiApiKey) {
        let dh = INLINE_EDITOR_HEIGHT * inline_t;
        let d_rect = Rect::xywh(x, ay, w, dh);
        g.with_clip(d_rect, || {
            let mut local_hits = Vec::new();
            draw_inline_editor_drawer(g, t, d_rect, ed, ctx.hovered, true, &mut local_hits);
            if inline_t > 0.7 {
                hits.extend(local_hits);
            }
        });
        ay += dh;
    }
    draw_dropdown_row(
        g,
        t,
        Rect::xywh(x, ay, w, row_h),
        "默认对话模型",
        Some("可在灵动岛 AI 页签或悬浮窗顶部随时一键切换"),
        &ai.model,
        DropdownId::GeminiModelPreset,
        ctx.is_drop_open(DropdownId::GeminiModelPreset),
        ctx.is_drop_hov(DropdownId::GeminiModelPreset),
        true,
        hits,
    );
    ay += row_h;
    draw_action_row(
        g,
        t,
        Rect::xywh(x, ay, w, row_h),
        "自定义反代 Base URL",
        Some(&ai.base_url),
        "编辑地址",
        false,
        ctx.is_hov(&Action::ToggleInlineEdit(InlineEditField::GeminiBaseUrl)),
        true,
        Action::ToggleInlineEdit(InlineEditField::GeminiBaseUrl),
        hits,
    );
    ay += row_h;
    if let Some(ed) = ctx.inline_for(InlineEditField::GeminiBaseUrl) {
        let dh = INLINE_EDITOR_HEIGHT * inline_t;
        let d_rect = Rect::xywh(x, ay, w, dh);
        g.with_clip(d_rect, || {
            let mut local_hits = Vec::new();
            draw_inline_editor_drawer(g, t, d_rect, ed, ctx.hovered, true, &mut local_hits);
            if inline_t > 0.7 {
                hits.extend(local_hits);
            }
        });
        ay += dh;
    }
    draw_action_row(
        g,
        t,
        Rect::xywh(x, ay, w, row_h),
        "系统角色提示词",
        Some(&ai.system_prompt),
        "编辑提示",
        false,
        ctx.is_hov(&Action::ToggleInlineEdit(
            InlineEditField::GeminiSystemPrompt,
        )),
        true,
        Action::ToggleInlineEdit(InlineEditField::GeminiSystemPrompt),
        hits,
    );
    ay += row_h;
    if let Some(ed) = ctx.inline_for(InlineEditField::GeminiSystemPrompt) {
        let dh = INLINE_EDITOR_HEIGHT * inline_t;
        let d_rect = Rect::xywh(x, ay, w, dh);
        g.with_clip(d_rect, || {
            let mut local_hits = Vec::new();
            draw_inline_editor_drawer(g, t, d_rect, ed, ctx.hovered, true, &mut local_hits);
            if inline_t > 0.7 {
                hits.extend(local_hits);
            }
        });
        ay += dh;
    }
    draw_action_row(
        g,
        t,
        Rect::xywh(x, ay, w, row_h),
        "连通性与密钥验证",
        Some("发送一次极短测试请求验证网络、代理与 API Key 是否可用"),
        "测试连接",
        true,
        ctx.is_hov(&Action::TestGeminiConnection),
        false,
        Action::TestGeminiConnection,
        hits,
    );
    *y = ay + row_h + 18.0;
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
    let lang = xz_core::UiLang::from_code(&ctx.config.general.language);
    let prov = ctx.config.personalization.weather_provider;
    let card_h = 54.0;
    let card = Rect::xywh(x, *y, w, card_h);
    draw_card_frame(g, t, card);
    draw_dropdown_row(
        g,
        t,
        card,
        xz_core::tr(lang, "天气预报数据源平台", "Weather Forecast Platform"),
        Some(xz_core::tr(
            lang,
            "零 Key 实时切换中国气象局 CMA / Open-Meteo / MET Norway / Wttr.in（支持国内区县搜索与故障自动切换）",
            "Switch CMA China / Open-Meteo / MET Norway / Wttr.in with automatic failover",
        )),
        prov.label(lang),
        DropdownId::WeatherProvider,
        ctx.is_drop_open(DropdownId::WeatherProvider),
        ctx.is_drop_hov(DropdownId::WeatherProvider),
        false,
        hits,
    );
    *y += card_h + 14.0;
    super::widget_gallery::draw_widgets_gallery_page(g, t, ctx, x, y, w, hits);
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

    let lang = xz_core::UiLang::from_code(&ctx.config.general.language);
    draw_section_label(
        g,
        t,
        x,
        *y,
        w,
        xz_core::tr(
            lang,
            "通知拦截接管与灵动岛提示音效",
            "Notification Takeover & Dynamic Island Sound",
        ),
    );
    *y += 26.0;
    let show_wav_row = n.sound_preset == xz_core::NotificationSoundPreset::CustomWav;
    let wav_open = show_wav_row && ctx.inline_for(InlineEditField::SoundCustomWav).is_some();
    let wav_drawer_h = if wav_open {
        INLINE_EDITOR_HEIGHT * ctx.inline_drawer_t
    } else {
        0.0
    };
    let sound_rows = if show_wav_row { 9 } else { 8 };
    let sound_card_h = sound_rows as f32 * row_h + wav_drawer_h;
    draw_card_frame(g, t, Rect::xywh(x, *y, w, sound_card_h));
    let mut sy = *y;
    let dnd_sub = match xz_bridges::dnd::current_dnd_status() {
        xz_bridges::dnd::DndStatus::ActiveManaged => xz_core::tr(
            lang,
            "已接管：系统勿扰生效中（仍接收全部通知，退出自动还原）",
            "Active: System DND enabled (notifications still received, restored on exit)",
        ),
        xz_bridges::dnd::DndStatus::Unsupported => xz_core::tr(
            lang,
            "当前系统版本不支持自动勿扰 WNF 接口",
            "System WNF DND interface unavailable on this build",
        ),
        xz_bridges::dnd::DndStatus::Inactive => xz_core::tr(
            lang,
            "运行时自动开启系统勿扰隐藏右下角弹窗与系统音，退出软件自动还原",
            "Auto-enable Windows DND while running to hide native banners & chimes, restored on exit",
        ),
    };
    draw_toggle_row(
        g,
        t,
        Rect::xywh(x, sy, w, row_h),
        xz_core::tr(
            lang,
            "接管 Windows 系统通知（避免双弹窗）",
            "Take Over Windows Notifications",
        ),
        Some(dnd_sub),
        ctx.tog("suppress_system_toasts", n.suppress_system_toasts),
        ctx.is_hov(&Action::ToggleSuppressSystemToasts),
        true,
        Action::ToggleSuppressSystemToasts,
        hits,
    );
    sy += row_h;
    draw_toggle_row(
        g,
        t,
        Rect::xywh(x, sy, w, row_h),
        xz_core::tr(
            lang,
            "强力隐身右下角系统 Toast 横幅（<5ms WinEventHook）",
            "Instant-Hide Native Toast Banners (<5ms Hook)",
        ),
        Some(xz_core::tr(
            lang,
            "三层协同拦截白名单穿透弹窗，完整保留 wpndatabase 记录（退出自动卸钩）",
            "Hides residual Windows toast banners while keeping wpndatabase logs intact",
        )),
        ctx.tog("intercept_toast_windows", n.intercept_toast_windows),
        ctx.is_hov(&Action::ToggleInterceptToastWindows),
        true,
        Action::ToggleInterceptToastWindows,
        hits,
    );
    sy += row_h;
    draw_toggle_row(
        g,
        t,
        Rect::xywh(x, sy, w, row_h),
        xz_core::tr(
            lang,
            "拦截并隐藏 QQ / 微信原生右下角弹窗",
            "Hide QQ / WeChat Native Popups",
        ),
        Some(xz_core::tr(
            lang,
            "捕获消息至灵动岛后自动隐藏原软件右下角小弹窗（不影响主窗口）",
            "Hide small chat toast popups after forwarding to Dynamic Island",
        )),
        ctx.tog("suppress_chat_popups", n.suppress_chat_popups),
        ctx.is_hov(&Action::ToggleSuppressChatPopups),
        true,
        Action::ToggleSuppressChatPopups,
        hits,
    );
    sy += row_h;
    draw_toggle_row(
        g,
        t,
        Rect::xywh(x, sy, w, row_h),
        xz_core::tr(lang, "启用灵动岛通知提示音", "Enable Notification Sound"),
        Some(xz_core::tr(
            lang,
            "纯 Rust 实时合成液态玻璃音效，零外部音频依赖",
            "Pure Rust synthesized Liquid Glass chimes",
        )),
        ctx.tog("notify_sound", n.sound_enabled),
        ctx.is_hov(&Action::ToggleNotifySound),
        true,
        Action::ToggleNotifySound,
        hits,
    );
    sy += row_h;
    draw_dropdown_row(
        g,
        t,
        Rect::xywh(x, sy, w, row_h),
        xz_core::tr(lang, "提示音风格预设", "Sound Preset"),
        None,
        n.sound_preset.label(lang),
        DropdownId::NotifySoundPreset,
        ctx.is_drop_open(DropdownId::NotifySoundPreset),
        false,
        true,
        hits,
    );
    sy += row_h;
    draw_action_row(
        g,
        t,
        Rect::xywh(x, sy, w, row_h),
        xz_core::tr(lang, "试听当前灵动岛提示音", "Preview Notification Sound"),
        Some(xz_core::tr(
            lang,
            "点击立刻播放当前风格与音量对应的合成提示音",
            "Play the active chime preset at the configured volume",
        )),
        xz_core::tr(lang, "试听", "Preview"),
        false,
        ctx.is_hov(&Action::PreviewNotifySound),
        true,
        Action::PreviewNotifySound,
        hits,
    );
    sy += row_h;
    draw_toggle_row(
        g,
        t,
        Rect::xywh(x, sy, w, row_h),
        xz_core::tr(
            lang,
            "按消息类型区分音调（验证码 / 聊天 / 普通）",
            "Differentiate Tone by Notice Kind",
        ),
        None,
        ctx.tog("notify_sound_diff", n.sound_differentiate_kinds),
        ctx.is_hov(&Action::ToggleNotifySoundDiff),
        true,
        Action::ToggleNotifySoundDiff,
        hits,
    );
    sy += row_h;
    draw_slider_row(
        g,
        t,
        Rect::xywh(x, sy, w, row_h),
        xz_core::tr(lang, "提示音独立音量", "Notification Sound Volume"),
        &format!("{}%", n.sound_volume_percent),
        f32::from(n.sound_volume_percent) / 100.0,
        SliderId::NotifySoundVolume,
        show_wav_row,
        hits,
    );
    sy += row_h;
    if show_wav_row {
        let wav_preview = if n.sound_custom_wav_path.is_empty() {
            xz_core::tr(
                lang,
                "未设置（自动回退至极简轻敲）",
                "Not set (falls back to Minimal Tap)",
            )
        } else {
            n.sound_custom_wav_path.as_str()
        };
        draw_action_row(
            g,
            t,
            Rect::xywh(x, sy, w, row_h),
            xz_core::tr(lang, "自定义本地 WAV 文件路径", "Custom Local WAV Path"),
            Some(wav_preview),
            xz_core::tr(lang, "编辑路径", "Edit Path"),
            false,
            ctx.is_hov(&Action::ToggleInlineEdit(InlineEditField::SoundCustomWav)),
            wav_open,
            Action::ToggleInlineEdit(InlineEditField::SoundCustomWav),
            hits,
        );
        sy += row_h;
        if let Some(ed) = ctx.inline_for(InlineEditField::SoundCustomWav) {
            let wav_t = ctx.inline_drawer_t.clamp(0.0, 1.0);
            let d_rect = Rect::xywh(x, sy, w, wav_drawer_h);
            g.with_clip(d_rect, || {
                let mut local_hits = Vec::new();
                draw_inline_editor_drawer(g, t, d_rect, ed, ctx.hovered, false, &mut local_hits);
                if wav_t > 0.7 {
                    hits.extend(local_hits);
                }
            });
        }
    }
    *y += sound_card_h + 18.0;

    draw_section_label(
        g,
        t,
        x,
        *y,
        w,
        xz_core::tr(
            lang,
            "手机消息双通道模式（自制接力 App + Windows Phone Link）",
            "Dual Phone Messaging (Companion App + Windows Phone Link)",
        ),
    );
    *y += 26.0;
    draw_card_frame(g, t, Rect::xywh(x, *y, w, row_h * 2.0));
    draw_dropdown_row(
        g,
        t,
        Rect::xywh(x, *y, w, row_h),
        xz_core::tr(lang, "手机消息接收模式", "Phone Message Mode"),
        Some(xz_core::tr(
            lang,
            "双通道并行择快、30 秒跨通道指纹去重，单边断连自动容灾切换",
            "Dual fastest-wins with 30s cross-channel dedup & automatic failover",
        )),
        n.phone_message_mode.label(lang),
        DropdownId::PhoneMessageMode,
        ctx.is_drop_open(DropdownId::PhoneMessageMode),
        false,
        true,
        hits,
    );
    let hc_row = Rect::xywh(x, *y + row_h, w, row_h);
    let hc_label = if lang.is_en() {
        format!(
            "Every {}s (LAN / BT / Phone Link)",
            n.health_check_interval_secs
        )
    } else {
        format!(
            "每 {} 秒巡检一次（自动择优低延迟通道）",
            n.health_check_interval_secs
        )
    };
    draw_action_row(
        g,
        t,
        hc_row,
        xz_core::tr(lang, "双通道健康检查周期", "Channel Health Check Interval"),
        Some(&hc_label),
        xz_core::tr(lang, "+10秒", "+10s"),
        false,
        ctx.is_hov(&Action::StepHealthCheckSecs(10)),
        false,
        Action::StepHealthCheckSecs(10),
        hits,
    );
    *y += row_h * 2.0 + 18.0;

    draw_section_label(
        g,
        t,
        x,
        *y,
        w,
        xz_core::tr(lang, "系统与聊天通知聚合", "System & Chat Notifications"),
    );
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
        if let Some(qr) = ctx.lan_sms_qr {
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

    let lang = xz_core::UiLang::from_code(&ctx.config.general.language);
    // 1. 启动、语言与显示
    draw_section_label(
        g,
        t,
        x,
        *y,
        w,
        xz_core::tr(lang, "启动、语言与显示", "Startup, Language & Display"),
    );
    *y += 26.0;
    draw_card_frame(g, t, Rect::xywh(x, *y, w, row_h * 5.0));
    let mut cur = *y;
    draw_dropdown_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        xz_core::tr(lang, "界面语言 / Language", "Interface Language"),
        Some(xz_core::tr(
            lang,
            "实时切换灵动岛、设置中心、悬浮窗与托盘的中英文界面",
            "Live bilingual switch across Dynamic Island, Settings, Widgets & Tray",
        )),
        lang.label(),
        DropdownId::UiLanguage,
        ctx.is_drop_open(DropdownId::UiLanguage),
        false,
        true,
        hits,
    );
    cur += row_h;
    draw_toggle_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        xz_core::tr(lang, "Windows 开机自动启动", "Launch on Windows Startup"),
        Some(xz_core::tr(
            lang,
            "写入当前用户注册表自启项，托盘静默常驻",
            "Writes HKCU Run entry for silent tray startup",
        )),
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
        FpsMode::Auto => "智能自适应高刷".to_owned(),
        FpsMode::Manual(f) => format!("锁定 {f} FPS"),
    };
    draw_dropdown_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "渲染帧率上限",
        Some("静态待机自动进入 0 FPS 阻塞休眠"),
        &fps_label,
        DropdownId::FpsMode,
        ctx.is_drop_open(DropdownId::FpsMode),
        ctx.is_drop_hov(DropdownId::FpsMode),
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
