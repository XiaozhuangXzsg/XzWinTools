use std::collections::HashMap;

use xz_bridges::{
    dnd::DndStatus, environment::GpuAdapterInfo, updater::ReleaseInfo, weather::WeatherSnapshot,
};
use xz_core::{
    current_clock_datetime, qr::QrMatrix, AppConfig, BrowserCcSnapshot, ClockTimezone,
    CoreThemeFamily, FontPreset, FpsMode, GpuPreference, GuardSensitivityPreset, IslandSizePreset,
    IslandStyle, LiquidGlassEngine, LiquidGlassTone, MaterialClarityPreset, MediaVisualEffect,
    MonitorStrategy, PeekModuleKind, PluginCardSnapshot, QuickNote, SpringChannel, ThemeMode,
    WallpaperPalette, WidgetInstanceConfig, COLLAPSE_DELAY_MS_RANGE, EXPANDED_HEIGHT_RANGE,
    FLUID_GLOW_SCALE_RANGE, GITHUB_RELEASES_URL, GLASS_REFRACTION_RANGE, HOVER_HEIGHT_RANGE,
    LIQUID_GLASS_OPACITY_RANGE, MAX_TRIGGER_SPEED_RANGE, MEDIA_BEAT_INTENSITY_RANGE,
    TIMEZONE_PRESETS,
};
use xz_plugins::MarketplaceIndex;
use xz_render::{
    dcomp::{color, Font, Graphics},
    geometry::Rect,
};

use super::{
    theme::NativeTheme,
    widgets::{
        draw_action_row, draw_appearance_hero_card, draw_card_frame, draw_compact_button,
        draw_disclosure_row, draw_dropdown_row, draw_inline_editor_drawer, draw_qr_matrix,
        draw_section_footer, draw_section_label, draw_segmented_control_anim,
        draw_segmented_row_anim, draw_slider_row_fluid, draw_system_hero_card,
        draw_thumbnail_choice_ex, draw_toggle_row, draw_toggle_row_ex, Action, DropdownId, HitBox,
        InlineEditField, InlineEditorState, OpenDropdownState, SettingsTab, SliderId, ThumbKind,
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
    pub tab_enter_dir: f32,
    pub widget_drawer_t: f32,
    pub slider_drag_t: f32,
    pub banner_t: f32,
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
    pub toggle_progress: &'a HashMap<&'static str, SpringChannel>,
    pub segment_progress: &'a HashMap<&'static str, SpringChannel>,
    pub hovered: Option<&'a Action>,
    pub pressed: Option<&'a Action>,
    pub dragging_slider: Option<SliderId>,
    pub view_rect: Rect,
    pub dnd_status: DndStatus,
    pub companion_dir_text: &'a str,
    pub data_dir_text: &'a str,
    pub open_dropdown: Option<&'a OpenDropdownState>,
    pub inline_editor: Option<&'a InlineEditorState>,
    pub open_widget_ids: &'a [String],
    pub status_banner: Option<&'a (String, bool)>,
}

impl<'a> PageCtx<'a> {
    pub fn tog(&self, key: &'static str, fallback: bool) -> f32 {
        self.toggle_progress
            .get(key)
            .map(|s| s.value)
            .unwrap_or(if fallback { 1.0 } else { 0.0 })
    }

    pub fn seg(&self, key: &'static str, fallback: usize) -> f32 {
        self.segment_progress
            .get(key)
            .map(|s| s.value)
            .unwrap_or(fallback as f32)
    }

    pub fn slider_t(&self, id: SliderId) -> f32 {
        if self.dragging_slider == Some(id) {
            self.slider_drag_t.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    pub fn is_hov(&self, act: &Action) -> bool {
        self.hovered == Some(act)
    }

    pub fn is_pre(&self, act: &Action) -> bool {
        self.pressed == Some(act)
    }

    pub fn is_slider_active(&self, id: SliderId) -> bool {
        self.dragging_slider == Some(id)
    }

    pub fn is_drop_hov(&self, id: DropdownId) -> bool {
        matches!(self.hovered, Some(Action::OpenDropdown(h, _)) if *h == id)
    }

    pub fn row_h(&self) -> f32 {
        let s = self.config.personalization.font_scale.clamp(1.0, 1.25);
        (54.0 * (1.0 + (s - 1.0) * 0.45)).round()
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
    let enter_t = ctx.tab_enter_t.clamp(0.0, 1.0);
    let enter_dy = (1.0 - enter_t) * 12.0 * ctx.tab_enter_dir;
    let origin = y_start - scroll;
    let mut y = origin + enter_dy;

    if let Some((msg, ok)) = ctx.status_banner {
        let bt = ctx.banner_t.clamp(0.0, 1.0);
        if bt > 0.02 {
            let anim_h = (36.0 * bt).max(1.0);
            let slide_dy = (1.0 - bt) * -8.0;
            let b_rect = Rect::xywh(x, y + slide_dy, w, 36.0);
            let clip_r = Rect::xywh(x, y, w, anim_h);
            g.with_clip(clip_r, || {
                let bg = if *ok {
                    t.success
                        .with_alpha((if t.is_light { 0.12 } else { 0.16 }) * bt)
                } else {
                    t.danger
                        .with_alpha((if t.is_light { 0.12 } else { 0.16 }) * bt)
                };
                let fg = (if *ok { t.success } else { t.danger }).with_alpha(bt);
                g.rounded(b_rect, 10.0, bg.d2d());
                g.border_width(b_rect, 10.0, 1.0, fg.with_alpha(0.26 * bt).d2d());
                g.fill_circle(b_rect.left + 14.0, b_rect.top + 18.0, 3.2, fg.d2d());
                g.text(
                    msg,
                    Rect::xywh(b_rect.left + 26.0, b_rect.top, (w - 64.0).max(40.0), 36.0),
                    Font::Small,
                    t.text_primary.with_alpha(bt).d2d(),
                    false,
                );
                let close_r = Rect::xywh(b_rect.right - 30.0, b_rect.top + 6.0, 24.0, 24.0);
                let close_act = Action::DismissStatusBanner;
                if ctx.is_hov(&close_act) {
                    g.rounded(close_r, 6.0, t.row_hover_bg.with_alpha(bt).d2d());
                }
                let cx = (close_r.left + close_r.right) * 0.5;
                let cy = (close_r.top + close_r.bottom) * 0.5;
                g.line(
                    (cx - 3.6, cy - 3.6),
                    (cx + 3.6, cy + 3.6),
                    1.3,
                    t.text_secondary.with_alpha(bt).d2d(),
                );
                g.line(
                    (cx + 3.6, cy - 3.6),
                    (cx - 3.6, cy + 3.6),
                    1.3,
                    t.text_secondary.with_alpha(bt).d2d(),
                );
                if bt > 0.6 {
                    hits.push(HitBox {
                        rect: close_r,
                        action: close_act,
                        overlay: false,
                    });
                }
            });
            y += 48.0 * bt;
        }
    }

    match tab {
        SettingsTab::Appearance => draw_appearance_page(g, t, ctx, x, &mut y, w, hits),
        SettingsTab::Island => draw_island_page(g, t, ctx, x, &mut y, w, hits),
        SettingsTab::Widgets => draw_widgets_page(g, t, ctx, x, &mut y, w, hits),
        SettingsTab::Notifications => draw_notifications_page(g, t, ctx, x, &mut y, w, hits),
        SettingsTab::Plugins => draw_plugins_page(g, t, ctx, x, &mut y, w, hits),
        SettingsTab::System => draw_system_page(g, t, ctx, x, &mut y, w, hits),
    }

    // 扣除 enter_dy，避免切页动画期间 max_scroll 与滚动条滑块抖动
    (y - enter_dy - origin + 32.0).max(0.0)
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
    let row_h = ctx.row_h();

    // 0. 顶部克制 Hero 实时微缩桌面预览卡（对标 Stitch 深色基准）
    let engine_short = match p.effective_liquid_glass_engine() {
        LiquidGlassEngine::Crystal => "Crystal",
        LiquidGlassEngine::AquaCapsule => "超透凸镜",
        LiquidGlassEngine::Liquid => "Liquid",
        LiquidGlassEngine::Glisse => "Glisse",
        LiquidGlassEngine::Lens => "Lens",
        LiquidGlassEngine::Classic => "Classic",
    };
    let mat_badge = match family {
        CoreThemeFamily::LiquidGlass => format!("液态玻璃 · {engine_short}"),
        CoreThemeFamily::LiuliFrosted => "琉璃磨砂".to_owned(),
        CoreThemeFamily::PureBlack => match p.theme_mode {
            ThemeMode::PureBlackGlass => "极夜纯黑 · 毛玻璃".to_owned(),
            _ => "极夜纯黑 · OLED".to_owned(),
        },
    };
    let tone_badge = if family == CoreThemeFamily::PureBlack {
        "深邃纯黑"
    } else {
        match p.settings_liquid_tone {
            LiquidGlassTone::Light => "浅色外观",
            LiquidGlassTone::Dark => "深色外观",
            LiquidGlassTone::Auto => {
                if is_light_now {
                    "跟随系统 · 浅色"
                } else {
                    "跟随系统 · 深色"
                }
            }
        }
    };
    let hero_h = 108.0;
    draw_appearance_hero_card(
        g,
        t,
        Rect::xywh(x, *y, w, hero_h),
        p.island_style,
        &mat_badge,
        tone_badge,
        ctx.wallpaper_palette.source_rgb,
    );
    *y += hero_h + 22.0;

    // 1. 核心材质与外观（上区 3 联等宽铺满材质缩略图 + 下区发丝分隔 Segmented 外观模式）
    draw_section_label(g, t, x, *y, w, "核心材质与外观");
    *y += 28.0;
    let thumb_area_h = 128.0;
    let card1_h = thumb_area_h + row_h;
    let card1 = Rect::xywh(x, *y, w, card1_h);
    draw_card_frame(g, t, card1);
    let pad_x = 16.0;
    let gap = 14.0;
    let tw = ((w - pad_x * 2.0 - gap * 2.0) / 3.0).max(96.0);
    let ty0 = *y + 16.0;
    let th = 96.0;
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
        let r = Rect::xywh(x + pad_x + i as f32 * (tw + gap), ty0, tw, th);
        let act = Action::SetCoreTheme(fam);
        let display_lbl = if family == fam {
            format!("{label} · 使用中")
        } else {
            label.to_owned()
        };
        draw_thumbnail_choice_ex(
            g,
            t,
            r,
            &display_lbl,
            None,
            family == fam,
            ctx.is_hov(&act),
            ctx.is_pre(&act),
            kind,
            act,
            hits,
        );
    }
    // 卡片内部水平发丝分隔
    g.line(
        (x + pad_x, *y + thumb_area_h),
        (x + w - pad_x, *y + thumb_area_h),
        1.0,
        t.row_divider.d2d(),
    );
    let mode_row = Rect::xywh(x, *y + thumb_area_h, w, row_h);
    if family == CoreThemeFamily::PureBlack {
        let sel = usize::from(p.theme_mode == ThemeMode::PureBlackGlass);
        let opts = [
            (
                "纯黑物理刘海",
                Action::SetPureBlackVariant(ThemeMode::PureBlack),
            ),
            (
                "暗夜纯黑毛玻璃",
                Action::SetPureBlackVariant(ThemeMode::PureBlackGlass),
            ),
        ];
        draw_segmented_row_anim(
            g,
            t,
            mode_row,
            "灵动岛纯黑形态",
            Some("物理刘海零背景模糊开销，毛玻璃保留暗夜透底"),
            &opts,
            sel,
            ctx.seg("pure_black_variant", sel),
            ctx.hovered,
            ctx.pressed,
            false,
            hits,
        );
    } else {
        let sel = match p.settings_liquid_tone {
            LiquidGlassTone::Light => 0,
            LiquidGlassTone::Dark => 1,
            LiquidGlassTone::Auto => 2,
        };
        let opts = [
            ("浅色", Action::SetUnifiedTone(LiquidGlassTone::Light)),
            ("深色", Action::SetUnifiedTone(LiquidGlassTone::Dark)),
            ("跟随系统", Action::SetUnifiedTone(LiquidGlassTone::Auto)),
        ];
        draw_segmented_row_anim(
            g,
            t,
            mode_row,
            "外观模式",
            None,
            &opts,
            sel,
            ctx.seg("unified_tone", sel),
            ctx.hovered,
            ctx.pressed,
            false,
            hits,
        );
    }
    *y += card1_h + 22.0;

    // 2. 光学质感与折射（Apple 分组表单 + 渐进披露）
    draw_section_label(g, t, x, *y, w, "光学质感与折射");
    *y += 28.0;
    let adv_mat_t = ctx.adv_material_t.clamp(0.0, 1.0);
    let adv_slider_h = 50.0;
    let adv_full_h = 7.0 * adv_slider_h + row_h;
    let adv_anim_h = if adv_mat_t > 0.01 {
        (adv_full_h * adv_mat_t).max(1.0)
    } else {
        0.0
    };
    let opt_card_h = row_h * 4.0 + 50.0 * 2.0 + adv_anim_h;
    draw_card_frame(g, t, Rect::xywh(x, *y, w, opt_card_h));
    let mut cur = *y;

    // 材质通透度 Segmented（轻透 | 均衡 | 浓郁）
    let clarity_idx = match p.material_clarity_preset() {
        MaterialClarityPreset::Light => 0,
        MaterialClarityPreset::Balanced => 1,
        MaterialClarityPreset::Rich => 2,
    };
    let clarity_opts = [
        (
            "轻透",
            Action::SelectDropdownOption(DropdownId::MaterialClarity, 0),
        ),
        (
            "均衡",
            Action::SelectDropdownOption(DropdownId::MaterialClarity, 1),
        ),
        (
            "浓郁",
            Action::SelectDropdownOption(DropdownId::MaterialClarity, 2),
        ),
    ];
    draw_segmented_row_anim(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "材质通透度",
        Some("统一调节左栏磨砂与灵动岛玻璃通透感"),
        &clarity_opts,
        clarity_idx,
        ctx.seg("material_clarity", clarity_idx),
        ctx.hovered,
        ctx.pressed,
        true,
        hits,
    );
    cur += row_h;

    // 液态玻璃光学引擎
    let engine_label = match p.liquid_glass_engine {
        LiquidGlassEngine::Crystal => "Crystal · 水晶透镜",
        LiquidGlassEngine::AquaCapsule => "AquaCapsule · 超透凸镜",
        LiquidGlassEngine::Liquid => "Liquid · 边缘膨胀高透",
        LiquidGlassEngine::Glisse => "Glisse · iOS 26 折射",
        LiquidGlassEngine::Lens => "Lens · 光学透镜色散",
        LiquidGlassEngine::Classic => "Classic · 经典毛玻璃",
    };
    draw_dropdown_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "液态玻璃光学引擎",
        Some("全局实时切换灵动岛、悬浮窗、设置栏与程序坞的 HLSL 折射管线"),
        engine_label,
        DropdownId::LiquidGlassEngine,
        ctx.is_drop_open(DropdownId::LiquidGlassEngine),
        ctx.is_drop_hov(DropdownId::LiquidGlassEngine),
        true,
        hits,
    );
    cur += row_h;

    // 独立一键开关：超透凸镜折射玻璃（零雾度中心 + 强弧边凸镜弯曲折射）
    draw_toggle_row_ex(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "超透凸镜折射玻璃（实验模式）",
        Some("零雾度清晰核心 + 强边缘凸透镜包裹折射 + 极细银白轮廓，关闭即恢复上方引擎"),
        ctx.tog("ultra_clear_lens_glass", p.ultra_clear_lens_glass),
        ctx.is_hov(&Action::ToggleUltraClearLensGlass),
        ctx.is_pre(&Action::ToggleUltraClearLensGlass),
        0.0,
        true,
        Action::ToggleUltraClearLensGlass,
        hits,
    );
    cur += row_h;

    // 液态玻璃不透明度 & 折射度（macOS 同行右置滑块）
    let (op_min, op_max) = LIQUID_GLASS_OPACITY_RANGE;
    draw_slider_row_fluid(
        g,
        t,
        Rect::xywh(x, cur, w, 50.0),
        "液态玻璃不透明度",
        &format!("{:.0}%", p.liquid_glass_opacity * 100.0),
        ((p.liquid_glass_opacity - op_min) / (op_max - op_min)).clamp(0.0, 1.0),
        SliderId::LiquidGlassOpacity,
        ctx.slider_t(SliderId::LiquidGlassOpacity),
        true,
        hits,
    );
    cur += 50.0;

    let (rf_min, rf_max) = GLASS_REFRACTION_RANGE;
    draw_slider_row_fluid(
        g,
        t,
        Rect::xywh(x, cur, w, 50.0),
        "液态玻璃折射度",
        &format!("{:.0}%", p.glass_refraction * 100.0),
        ((p.glass_refraction - rf_min) / (rf_max - rf_min)).clamp(0.0, 1.0),
        SliderId::GlassRefraction,
        ctx.slider_t(SliderId::GlassRefraction),
        true,
        hits,
    );
    cur += 50.0;

    // 渐进披露行：高级材质微调（右侧安静附带「恢复默认」）
    draw_disclosure_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "高级材质微调",
        Some("模糊强度、背景提鲜、边缘微光与指针追光高光"),
        Some("8 项参数"),
        ctx.adv_material_open,
        Some(("恢复默认", Action::ResetPersonalization)),
        ctx.hovered,
        ctx.pressed,
        adv_anim_h > 1.0,
        Action::ToggleAdvMaterial,
        hits,
    );
    cur += row_h;

    if adv_anim_h > 1.0 {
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
        let clip_rect = Rect::xywh(x, cur, w, adv_anim_h);
        g.with_clip(clip_rect, || {
            let mut inner_hits = Vec::new();
            for (idx, (title, val, norm, sid)) in sliders.iter().enumerate() {
                let r = Rect::xywh(x, cur + idx as f32 * adv_slider_h, w, adv_slider_h);
                draw_slider_row_fluid(
                    g,
                    t,
                    r,
                    title,
                    val,
                    *norm,
                    *sid,
                    ctx.slider_t(*sid),
                    true,
                    &mut inner_hits,
                );
            }
            let gl_r = Rect::xywh(x, cur + sliders.len() as f32 * adv_slider_h, w, row_h);
            draw_toggle_row_ex(
                g,
                t,
                gl_r,
                "指针追光折射高光",
                Some("悬停展开时随指针流动高光，待机保持 0 FPS 休眠"),
                ctx.tog("glass_glint", p.glass_specular_glint),
                ctx.is_hov(&Action::ToggleGlassGlint),
                ctx.is_pre(&Action::ToggleGlassGlint),
                0.0,
                false,
                Action::ToggleGlassGlint,
                &mut inner_hits,
            );
            if adv_mat_t > 0.7 {
                hits.extend(inner_hits);
            }
        });
        cur += adv_anim_h;
    }
    *y = cur + 22.0;

    // 3. 主题联动与字体排布
    draw_section_label(g, t, x, *y, w, "主题联动与字体排布");
    *y += 28.0;

    let extra_sync_rows = if p.sync_theme_with_island { 0 } else { 2 };
    let extra_custom_font = usize::from(p.font_preset == FontPreset::Custom);
    let total_rows = 5 + extra_sync_rows + extra_custom_font;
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

    // 同步灵动岛开关
    let (r, div) = next_row(&mut rem);
    draw_toggle_row_ex(
        g,
        t,
        r,
        "灵动岛与设置界面同步主题",
        Some("关闭后可分别为灵动岛指定独立材质与明暗"),
        ctx.tog("sync_theme_with_island", p.sync_theme_with_island),
        ctx.is_hov(&Action::ToggleSyncTheme),
        ctx.is_pre(&Action::ToggleSyncTheme),
        0.0,
        div,
        Action::ToggleSyncTheme,
        hits,
    );

    if !p.sync_theme_with_island {
        let (r, div) = next_row(&mut rem);
        let fam_idx = match p.island_core_family() {
            CoreThemeFamily::LiuliFrosted => 0,
            CoreThemeFamily::LiquidGlass => 1,
            CoreThemeFamily::PureBlack => 2,
        };
        let fam_opts = [
            (
                "琉璃磨砂",
                Action::SetIslandCoreTheme(CoreThemeFamily::LiuliFrosted),
            ),
            (
                "液态玻璃",
                Action::SetIslandCoreTheme(CoreThemeFamily::LiquidGlass),
            ),
            (
                "极夜纯黑",
                Action::SetIslandCoreTheme(CoreThemeFamily::PureBlack),
            ),
        ];
        draw_segmented_row_anim(
            g,
            t,
            r,
            "灵动岛独立主题",
            None,
            &fam_opts,
            fam_idx,
            ctx.seg("island_core_family", fam_idx),
            ctx.hovered,
            ctx.pressed,
            div,
            hits,
        );

        let (r, div) = next_row(&mut rem);
        let tone_idx = match p.island_tone() {
            LiquidGlassTone::Light => 0,
            LiquidGlassTone::Dark => 1,
            LiquidGlassTone::Auto => 2,
        };
        let tone_opts = [
            ("浅色", Action::SetIslandTone(LiquidGlassTone::Light)),
            ("深色", Action::SetIslandTone(LiquidGlassTone::Dark)),
            ("自动", Action::SetIslandTone(LiquidGlassTone::Auto)),
        ];
        draw_segmented_row_anim(
            g,
            t,
            r,
            "灵动岛独立明暗",
            None,
            &tone_opts,
            tone_idx,
            ctx.seg("island_tone", tone_idx),
            ctx.hovered,
            ctx.pressed,
            div,
            hits,
        );
    }

    // 桌面壁纸动态取色（预留 34dp 放置独立壁纸色点，绝不与文本重叠且带悬停外环反馈）
    let (r, div) = next_row(&mut rem);
    let wp_sub = format!(
        "当前壁纸主色 #{:06X}（点击右侧色点可立即重采样）",
        ctx.wallpaper_palette.source_rgb
    );
    draw_toggle_row_ex(
        g,
        t,
        r,
        "桌面壁纸动态取色",
        Some(&wp_sub),
        ctx.tog("liuli_dynamic_color", p.liuli_dynamic_color),
        ctx.is_hov(&Action::ToggleWallpaperDynamicColor),
        ctx.is_pre(&Action::ToggleWallpaperDynamicColor),
        34.0,
        div,
        Action::ToggleWallpaperDynamicColor,
        hits,
    );
    let dot_r = Rect::xywh(r.right - 92.0, (r.top + r.bottom - 24.0) * 0.5, 24.0, 24.0);
    let dot_hov = ctx.is_hov(&Action::RefreshWallpaperPalette);
    if dot_hov {
        g.stroke_circle(
            dot_r.left + 12.0,
            dot_r.top + 12.0,
            10.5,
            1.5,
            t.accent.with_alpha(0.75).d2d(),
        );
    }
    g.fill_circle(
        dot_r.left + 12.0,
        dot_r.top + 12.0,
        7.5,
        color(ctx.wallpaper_palette.source_rgb, 1.0),
    );
    g.stroke_circle(
        dot_r.left + 12.0,
        dot_r.top + 12.0,
        7.5,
        1.1,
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

    // 全局字号档位 Segmented（标准 | 舒适 | 宽松）
    let (r, div) = next_row(&mut rem);
    let fs_idx = if p.font_scale >= 1.16 {
        2
    } else if p.font_scale >= 1.05 {
        1
    } else {
        0
    };
    let fs_opts = [
        (
            "标准",
            Action::SelectDropdownOption(DropdownId::FontScale, 0),
        ),
        (
            "舒适",
            Action::SelectDropdownOption(DropdownId::FontScale, 1),
        ),
        (
            "宽松",
            Action::SelectDropdownOption(DropdownId::FontScale, 2),
        ),
    ];
    draw_segmented_row_anim(
        g,
        t,
        r,
        "全局字号档位",
        Some("100% / 110% / 120% 等比缩放，动态适配行高"),
        &fs_opts,
        fs_idx,
        ctx.seg("font_scale", fs_idx),
        ctx.hovered,
        ctx.pressed,
        div,
        hits,
    );

    // 高对比加粗
    let (r, div) = next_row(&mut rem);
    draw_toggle_row_ex(
        g,
        t,
        r,
        "高对比加粗字体",
        Some("增强半透明玻璃层上的文字与数字锐度"),
        ctx.tog("bold_text", p.bold_text),
        ctx.is_hov(&Action::ToggleBoldText),
        ctx.is_pre(&Action::ToggleBoldText),
        0.0,
        div,
        Action::ToggleBoldText,
        hits,
    );

    *y = cur + 22.0;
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
    let row_h = ctx.row_h();
    let slider_h = 50.0;

    // 1. 形态与交互预览（对称等宽双联大预览卡，对标 Stitch 浅色基准）
    draw_section_label(g, t, x, *y, w, "形态与交互预览");
    *y += 28.0;
    let card1 = Rect::xywh(x, *y, w, 152.0);
    draw_card_frame(g, t, card1);
    let pad_x = 16.0;
    let gap = 14.0;
    let tw = ((w - pad_x * 2.0 - gap) * 0.5).max(120.0);
    let ty0 = *y + 16.0;
    for (i, (style, label, sub, kind)) in [
        (
            IslandStyle::Notch,
            "贴顶刘海",
            "贴合屏幕顶部边缘，待机可 0 FPS 静默休眠",
            ThumbKind::FormNotch,
        ),
        (
            IslandStyle::Capsule,
            "悬浮胶囊",
            "独立悬浮于屏幕上沿，常驻柔和显示状态",
            ThumbKind::FormCapsule,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let r = Rect::xywh(x + pad_x + i as f32 * (tw + gap), ty0, tw, 122.0);
        let act = Action::SetIslandStyle(style);
        draw_thumbnail_choice_ex(
            g,
            t,
            r,
            label,
            Some(sub),
            p.island_style == style,
            ctx.is_hov(&act),
            ctx.is_pre(&act),
            kind,
            act,
            hits,
        );
    }
    *y += 174.0;

    // 2. 尺寸与触发保护（Segmented + 同行滑块 + 6 开关 + 渐进披露 10 项参数）
    draw_section_label(g, t, x, *y, w, "尺寸与触发保护");
    *y += 28.0;
    let adv_isl_t = ctx.adv_island_t.clamp(0.0, 1.0);
    let adv_full_h = 10.0 * slider_h;
    let adv_anim_h = if adv_isl_t > 0.01 {
        (adv_full_h * adv_isl_t).max(1.0)
    } else {
        0.0
    };
    let card2_h = row_h * 9.0 + slider_h + adv_anim_h;
    draw_card_frame(g, t, Rect::xywh(x, *y, w, card2_h));
    let mut cur = *y;

    let size_idx = match p.island_size_preset() {
        IslandSizePreset::Compact => 0,
        IslandSizePreset::Standard => 1,
        IslandSizePreset::Wide => 2,
    };
    let size_opts = [
        (
            "紧凑",
            Action::SelectDropdownOption(DropdownId::IslandSizePreset, 0),
        ),
        (
            "标准",
            Action::SelectDropdownOption(DropdownId::IslandSizePreset, 1),
        ),
        (
            "宽屏",
            Action::SelectDropdownOption(DropdownId::IslandSizePreset, 2),
        ),
    ];
    draw_segmented_row_anim(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "岛体尺寸预设",
        Some("一键联动待机、悬停与展开三态几何"),
        &size_opts,
        size_idx,
        ctx.seg("island_size", size_idx),
        ctx.hovered,
        ctx.pressed,
        true,
        hits,
    );
    cur += row_h;

    draw_slider_row_fluid(
        g,
        t,
        Rect::xywh(x, cur, w, slider_h),
        "统一岛体宽度",
        &format!("{:.0} px", p.island_width),
        (p.island_width - 360.0) / 600.0,
        SliderId::IslandWidth,
        ctx.slider_t(SliderId::IslandWidth),
        true,
        hits,
    );
    cur += slider_h;

    let guard_idx = match d.guard_sensitivity_preset(p.hover_delay_ms) {
        GuardSensitivityPreset::Gentle => 0,
        GuardSensitivityPreset::Standard => 1,
        GuardSensitivityPreset::Snappy => 2,
    };
    let guard_opts = [
        (
            "温和",
            Action::SelectDropdownOption(DropdownId::GuardSensitivity, 0),
        ),
        (
            "标准",
            Action::SelectDropdownOption(DropdownId::GuardSensitivity, 1),
        ),
        (
            "灵敏",
            Action::SelectDropdownOption(DropdownId::GuardSensitivity, 2),
        ),
    ];
    draw_segmented_row_anim(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "触发与防误触灵敏度",
        Some("联动核心热区、横扫过滤与弹出延时"),
        &guard_opts,
        guard_idx,
        ctx.seg("guard_sensitivity", guard_idx),
        ctx.hovered,
        ctx.pressed,
        true,
        hits,
    );
    cur += row_h;

    for (key, title, sub, val, act) in [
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
    ] {
        draw_toggle_row_ex(
            g,
            t,
            Rect::xywh(x, cur, w, row_h),
            title,
            sub,
            ctx.tog(key, val),
            ctx.is_hov(&act),
            ctx.is_pre(&act),
            0.0,
            true,
            act,
            hits,
        );
        cur += row_h;
    }

    // Apple 渐进披露行：高级尺寸与延时微调
    draw_disclosure_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "高级尺寸与延时微调",
        Some("细调三态高度、圆角半径、悬停/收起延时与横扫过滤"),
        Some("10 项参数"),
        ctx.adv_island_open,
        None,
        ctx.hovered,
        ctx.pressed,
        adv_anim_h > 1.0,
        Action::ToggleAdvIsland,
        hits,
    );
    cur += row_h;

    if adv_anim_h > 1.0 {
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
        let clip_rect = Rect::xywh(x, cur, w, adv_anim_h);
        g.with_clip(clip_rect, || {
            let mut inner_hits = Vec::new();
            for (i, (title, val, norm, sid)) in sliders.iter().enumerate() {
                draw_slider_row_fluid(
                    g,
                    t,
                    Rect::xywh(x, cur + i as f32 * slider_h, w, slider_h),
                    title,
                    val,
                    *norm,
                    *sid,
                    ctx.slider_t(*sid),
                    i + 1 < sliders.len(),
                    &mut inner_hits,
                );
            }
            if adv_isl_t > 0.7 {
                hits.extend(inner_hits);
            }
        });
        cur += adv_anim_h;
    }
    *y = cur + 22.0;

    // 3. 媒体中枢与歌词体验（独立清爽分组卡）
    draw_section_label(g, t, x, *y, w, "媒体中枢与歌词体验");
    *y += 28.0;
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
    ];
    // 2 下拉 + 1 时间轴微调行 + 1 光圈滑块 + 6 开关
    let card_media_h = row_h * (3 + media_toggles.len()) as f32 + slider_h;
    draw_card_frame(g, t, Rect::xywh(x, *y, w, card_media_h));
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
        ctx.is_drop_hov(DropdownId::MediaVisualEffect),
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
        ctx.is_drop_hov(DropdownId::LyricTransitionMode),
        true,
        hits,
    );
    cur += row_h;

    // 歌词时间轴微调步进栏（精确留足空间，窄窗绝不截断）
    {
        let r = Rect::xywh(x, cur, w, row_h);
        let cy = (r.top + r.bottom) * 0.5;
        let offset_val = if p.lyric_offset_ms == 0 {
            "0 ms".to_owned()
        } else {
            format!("{:+} ms", p.lyric_offset_ms)
        };
        let mut bx = r.right - 16.0;
        let btn_h = 26.0;
        let btn_y = cy - btn_h * 0.5;
        for (lbl, bw, act) in [
            ("归零", 44.0_f32, Action::ResetLyricOffset),
            ("+200", 46.0, Action::StepLyricOffset(200)),
            ("+50", 42.0, Action::StepLyricOffset(50)),
            ("-50", 42.0, Action::StepLyricOffset(-50)),
            ("-200", 46.0, Action::StepLyricOffset(-200)),
        ] {
            bx -= bw;
            draw_compact_button(
                g,
                t,
                Rect::xywh(bx, btn_y, bw, btn_h),
                lbl,
                false,
                ctx.is_hov(&act),
                act,
                hits,
            );
            bx -= 5.0;
        }
        // 中央等宽数值胶囊
        let pill_w = 62.0;
        bx -= pill_w + 2.0;
        let pill_r = Rect::xywh(bx, btn_y, pill_w, btn_h);
        g.rounded(pill_r, 6.0, t.badge_bg.d2d());
        g.text(&offset_val, pill_r, Font::Mono, t.text_primary.d2d(), true);
        let title_w = (pill_r.left - (r.left + 16.0) - 10.0).max(80.0);
        g.text(
            "歌词时间轴微调",
            Rect::xywh(r.left + 16.0, cy - 19.0, title_w, 20.0),
            Font::Ui,
            t.text_primary.d2d(),
            false,
        );
        g.text(
            "已含 +160ms 基础校准，支持 ±50ms 极细调节",
            Rect::xywh(r.left + 16.0, cy + 2.0, title_w, 17.0),
            Font::Small,
            t.text_muted.d2d(),
            false,
        );
        g.line(
            (r.left + 16.0, r.bottom),
            (r.right - 16.0, r.bottom),
            1.0,
            t.row_divider.d2d(),
        );
        cur += row_h;
    }

    let (fg_min, fg_max) = FLUID_GLOW_SCALE_RANGE;
    let last_media_idx = media_toggles.len().saturating_sub(1);
    for (idx, (key, title, sub, val, act)) in media_toggles.into_iter().enumerate() {
        draw_toggle_row_ex(
            g,
            t,
            Rect::xywh(x, cur, w, row_h),
            title,
            sub,
            ctx.tog(key, val),
            ctx.is_hov(&act),
            ctx.is_pre(&act),
            0.0,
            idx < last_media_idx || key == "enable_fluid_ambient_glow",
            act,
            hits,
        );
        cur += row_h;
        if key == "enable_fluid_ambient_glow" {
            let norm = ((p.fluid_glow_scale - fg_min) / (fg_max - fg_min)).clamp(0.0, 1.0);
            draw_slider_row_fluid(
                g,
                t,
                Rect::xywh(x, cur, w, slider_h),
                "歌词背景光圈大小",
                &format!("{:.0}%", p.fluid_glow_scale * 100.0),
                norm,
                SliderId::FluidGlowScale,
                ctx.slider_t(SliderId::FluidGlowScale),
                true,
                hits,
            );
            cur += slider_h;
        }
    }
    *y = cur + 22.0;

    // 4. 独立桌面歌词悬浮条（独立小卡）
    draw_section_label(g, t, x, *y, w, "独立桌面歌词悬浮条");
    *y += 28.0;
    let dl_toggles = [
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
            Some("开启后鼠标完全穿透歌词条，按全局快捷键 Ctrl+Alt+L 可随时解锁"),
            p.desktop_lyrics_locked,
            Action::ToggleDesktopLyricsLocked,
        ),
        (
            "desktop_lyrics_transparent",
            "全透明无边框背景（QQ 音乐风格）",
            Some("纯透明底 + 双层高对比描边投影，关闭可切回液态玻璃胶囊底"),
            p.desktop_lyrics_transparent,
            Action::ToggleDesktopLyricsTransparent,
        ),
        (
            "desktop_lyrics_karaoke",
            "卡拉 OK 逐字进度扫色",
            None,
            p.desktop_lyrics_karaoke,
            Action::ToggleDesktopLyricsKaraoke,
        ),
    ];
    let dl_len = dl_toggles.len();
    draw_card_frame(g, t, Rect::xywh(x, *y, w, dl_len as f32 * row_h));
    let mut cur = *y;
    for (idx, (key, title, sub, val, act)) in dl_toggles.into_iter().enumerate() {
        draw_toggle_row_ex(
            g,
            t,
            Rect::xywh(x, cur, w, row_h),
            title,
            sub,
            ctx.tog(key, val),
            ctx.is_hov(&act),
            ctx.is_pre(&act),
            0.0,
            idx + 1 < dl_len,
            act,
            hits,
        );
        cur += row_h;
    }
    *y = cur + 22.0;

    // 5. 世界时钟、文件中转架与硬件感知（独立分组卡）
    draw_section_label(g, t, x, *y, w, "时钟、工作台与硬件感知");
    *y += 28.0;
    let util_toggles = [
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
            "文件中转架（原生 OLE 拖入与拖出）",
            Some("默认复制不删原文件，按住 Shift 拖出为移动"),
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
    let util_len = util_toggles.len();
    draw_card_frame(g, t, Rect::xywh(x, *y, w, (1 + util_len) as f32 * row_h));
    let mut cur = *y;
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
        ctx.is_drop_hov(DropdownId::ClockTimezone),
        true,
        hits,
    );
    cur += row_h;
    for (idx, (key, title, sub, val, act)) in util_toggles.into_iter().enumerate() {
        draw_toggle_row_ex(
            g,
            t,
            Rect::xywh(x, cur, w, row_h),
            title,
            sub,
            ctx.tog(key, val),
            ctx.is_hov(&act),
            ctx.is_pre(&act),
            0.0,
            idx + 1 < util_len,
            act,
            hits,
        );
        cur += row_h;
    }
    *y = cur + 22.0;

    // 6. 状态栏微模块与速记便签
    draw_section_label(g, t, x, *y, w, "状态栏微模块与速记便签");
    *y += 28.0;
    let peek_items: Vec<_> = p
        .peek_bar
        .items
        .iter()
        .filter(|it| it.kind != PeekModuleKind::Pomodoro)
        .collect();
    let cols = if w >= 520.0 { 4usize } else { 3usize };
    let rows = peek_items.len().div_ceil(cols);
    let shown_notes = ctx.notes.len().min(3);
    let notes_list_h = shown_notes as f32 * 36.0;
    let card_peek_h = 44.0 + rows as f32 * 36.0 + 10.0 + row_h + notes_list_h;
    draw_card_frame(g, t, Rect::xywh(x, *y, w, card_peek_h));
    let mut cur = *y + 10.0;

    // 顶部微模块头行：说明 + 重置排布
    let reset_act = Action::ResetPeekBar;
    let reset_w = 78.0;
    draw_compact_button(
        g,
        t,
        Rect::xywh(x + w - 16.0 - reset_w, cur + 1.0, reset_w, 26.0),
        "重置排布",
        false,
        ctx.is_hov(&reset_act),
        reset_act,
        hits,
    );
    g.text(
        "点击开关胶囊微模块，长按灵动岛本身可自由拖拽排序",
        Rect::xywh(x + 16.0, cur, (w - 32.0 - reset_w - 10.0).max(80.0), 28.0),
        Font::Small,
        t.text_muted.d2d(),
        false,
    );
    cur += 34.0;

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
    cur += rows as f32 * 36.0 + 10.0;
    g.line(
        (x + 16.0, cur),
        (x + w - 16.0, cur),
        1.0,
        t.row_divider.d2d(),
    );
    draw_action_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        &format!("速记便签（共 {} 条）", ctx.notes.len()),
        Some(if ctx.notes.is_empty() {
            "暂无速记，点击右侧新增后会实时同步至灵动岛工作台"
        } else {
            "下方展示最近 3 条，可一键移除"
        }),
        "新增便签",
        false,
        ctx.is_hov(&Action::PromptAddNote),
        shown_notes > 0,
        Action::PromptAddNote,
        hits,
    );
    cur += row_h;
    for (idx, note) in ctx.notes.iter().take(3).enumerate() {
        let nr = Rect::xywh(x, cur, w, 36.0);
        let del_act = Action::RemoveNote(idx);
        let del_r = Rect::xywh(x + w - 16.0 - 52.0, cur + 6.0, 52.0, 24.0);
        g.text(
            &format!("·  {}", note.text),
            Rect::xywh(x + 18.0, cur, (del_r.left - x - 28.0).max(60.0), 36.0),
            Font::Small,
            t.text_secondary.d2d(),
            false,
        );
        draw_compact_button(
            g,
            t,
            del_r,
            "删除",
            false,
            ctx.is_hov(&del_act),
            del_act,
            hits,
        );
        if idx + 1 < shown_notes {
            g.line(
                (x + 16.0, nr.bottom),
                (x + w - 16.0, nr.bottom),
                1.0,
                t.row_divider.d2d(),
            );
        }
        cur += 36.0;
    }
    *y = cur + 22.0;

    // 7. YouTube / B站三通道实时字幕捕捉（关闭总开关时渐进收起，降低视觉噪声）
    draw_section_label(g, t, x, *y, w, "YouTube / B站实时字幕捕捉");
    *y += 28.0;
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
        "优先级：MV3 伴侣扩展（后台/双语）> 原生 UIA > Win11 实时字幕".to_owned()
    };
    let cc_rows = if cc_cfg.enabled { 9usize } else { 1usize };
    draw_card_frame(g, t, Rect::xywh(x, *y, w, cc_rows as f32 * row_h));
    let mut cur = *y;
    draw_toggle_row_ex(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "启用 YouTube / B站实时字幕捕捉",
        Some(cc_status_sub.as_str()),
        ctx.tog("browser_cc_enabled", cc_cfg.enabled),
        ctx.is_hov(&Action::ToggleBrowserCc),
        ctx.is_pre(&Action::ToggleBrowserCc),
        0.0,
        cc_cfg.enabled,
        Action::ToggleBrowserCc,
        hits,
    );
    cur += row_h;
    if cc_cfg.enabled {
        for (key, title, sub, val, act) in [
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
                Some("按 Win+Ctrl+L 开启系统实时字幕后，无 CC 的视频与直播也能上岛"),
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
            draw_toggle_row_ex(
                g,
                t,
                Rect::xywh(x, cur, w, row_h),
                title,
                sub,
                ctx.tog(key, val),
                ctx.is_hov(&act),
                ctx.is_pre(&act),
                0.0,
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
        let companion_hint = format!(
            "在扩展页开启开发者模式后加载目录：{}",
            ctx.companion_dir_text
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
    }
    *y = cur + 22.0;

    // 8. Gemini AI 对话助手（关闭总开关时渐进收起）
    draw_section_label(
        g,
        t,
        x,
        *y,
        w,
        "Gemini AI 对话助手（灵动岛 AI 页签 & 悬浮窗）",
    );
    *y += 28.0;
    let ai = &ctx.config.ai;
    let ai_has_key = ctx.gemini_has_key;
    let inline_t = ctx.inline_drawer_t.clamp(0.0, 1.0);
    let ai_drawer_open = ai.enabled
        && (ctx.inline_for(InlineEditField::GeminiApiKey).is_some()
            || ctx.inline_for(InlineEditField::GeminiBaseUrl).is_some()
            || ctx.inline_for(InlineEditField::GeminiModel).is_some()
            || ctx
                .inline_for(InlineEditField::GeminiSystemPrompt)
                .is_some());
    let ai_drawer_h = if ai_drawer_open {
        INLINE_EDITOR_HEIGHT * inline_t
    } else {
        0.0
    };
    let ai_card_h = if ai.enabled {
        6.0 * row_h + ai_drawer_h
    } else {
        row_h
    };
    draw_card_frame(g, t, Rect::xywh(x, *y, w, ai_card_h));
    let mut ay = *y;
    draw_toggle_row_ex(
        g,
        t,
        Rect::xywh(x, ay, w, row_h),
        "启用 Gemini AI 对话助手",
        Some("开启后在灵动岛顶栏显示 AI 页签并允许独立 AI 悬浮窗（支持流式回复）"),
        ctx.tog("gemini_ai_enabled", ai.enabled),
        ctx.is_hov(&Action::ToggleGeminiEnabled),
        ctx.is_pre(&Action::ToggleGeminiEnabled),
        0.0,
        ai.enabled,
        Action::ToggleGeminiEnabled,
        hits,
    );
    ay += row_h;
    if ai.enabled {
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
            if dh > 1.0 {
                let d_rect = Rect::xywh(x, ay, w, dh);
                g.with_clip(d_rect, || {
                    let mut local_hits = Vec::new();
                    draw_inline_editor_drawer(
                        g,
                        t,
                        Rect::xywh(x, ay, w, INLINE_EDITOR_HEIGHT),
                        ed,
                        ctx.hovered,
                        true,
                        &mut local_hits,
                    );
                    if inline_t > 0.7 {
                        hits.extend(local_hits);
                    }
                });
            }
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
        if let Some(ed) = ctx.inline_for(InlineEditField::GeminiModel) {
            let dh = INLINE_EDITOR_HEIGHT * inline_t;
            if dh > 1.0 {
                let d_rect = Rect::xywh(x, ay, w, dh);
                g.with_clip(d_rect, || {
                    let mut local_hits = Vec::new();
                    draw_inline_editor_drawer(
                        g,
                        t,
                        Rect::xywh(x, ay, w, INLINE_EDITOR_HEIGHT),
                        ed,
                        ctx.hovered,
                        true,
                        &mut local_hits,
                    );
                    if inline_t > 0.7 {
                        hits.extend(local_hits);
                    }
                });
            }
            ay += dh;
        }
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
            if dh > 1.0 {
                let d_rect = Rect::xywh(x, ay, w, dh);
                g.with_clip(d_rect, || {
                    let mut local_hits = Vec::new();
                    draw_inline_editor_drawer(
                        g,
                        t,
                        Rect::xywh(x, ay, w, INLINE_EDITOR_HEIGHT),
                        ed,
                        ctx.hovered,
                        true,
                        &mut local_hits,
                    );
                    if inline_t > 0.7 {
                        hits.extend(local_hits);
                    }
                });
            }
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
            if dh > 1.0 {
                let d_rect = Rect::xywh(x, ay, w, dh);
                g.with_clip(d_rect, || {
                    let mut local_hits = Vec::new();
                    draw_inline_editor_drawer(
                        g,
                        t,
                        Rect::xywh(x, ay, w, INLINE_EDITOR_HEIGHT),
                        ed,
                        ctx.hovered,
                        true,
                        &mut local_hits,
                    );
                    if inline_t > 0.7 {
                        hits.extend(local_hits);
                    }
                });
            }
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
        ay += row_h;
    }
    *y = ay + 22.0;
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
    let row_h = ctx.row_h();
    let slider_h = 50.0;

    // 统一顶部「全局悬浮窗偏好」单卡（天气数据源 + macOS 27 通透度滑块）
    draw_section_label(
        g,
        t,
        x,
        *y,
        w,
        xz_core::tr(lang, "全局悬浮窗偏好", "Global Widget Preferences"),
    );
    *y += 28.0;
    let card_h = row_h + slider_h;
    draw_card_frame(g, t, Rect::xywh(x, *y, w, card_h));
    draw_dropdown_row(
        g,
        t,
        Rect::xywh(x, *y, w, row_h),
        xz_core::tr(lang, "天气预报数据源平台", "Weather Forecast Platform"),
        Some(xz_core::tr(
            lang,
            "零 Key 实时切换中国气象局 CMA / Open-Meteo / MET Norway / Wttr.in",
            "Switch CMA China / Open-Meteo / MET Norway / Wttr.in with automatic failover",
        )),
        prov.label(lang),
        DropdownId::WeatherProvider,
        ctx.is_drop_open(DropdownId::WeatherProvider),
        ctx.is_drop_hov(DropdownId::WeatherProvider),
        true,
        hits,
    );
    let clarity = ctx.config.personalization.liquid_glass_clarity;
    let clarity_tag = if clarity < 0.30 {
        format!("清透 {:.0}%", clarity * 100.0)
    } else if clarity > 0.72 {
        format!("柔雾 {:.0}%", clarity * 100.0)
    } else {
        format!("均衡 {:.0}%", clarity * 100.0)
    };
    draw_slider_row_fluid(
        g,
        t,
        Rect::xywh(x, *y + row_h, w, slider_h),
        xz_core::tr(
            lang,
            "macOS 27 液态玻璃通透度",
            "macOS 27 Liquid Glass Clarity",
        ),
        &clarity_tag,
        clarity,
        SliderId::LiquidGlassClarity,
        ctx.slider_t(SliderId::LiquidGlassClarity),
        false,
        hits,
    );
    *y += card_h + 22.0;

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
    let row_h = ctx.row_h();
    let inline_t = ctx.inline_drawer_t.clamp(0.0, 1.0);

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
    *y += 28.0;
    let show_wav_row = n.sound_preset == xz_core::NotificationSoundPreset::CustomWav;
    let wav_open = show_wav_row && ctx.inline_for(InlineEditField::SoundCustomWav).is_some();
    let wav_drawer_h = if wav_open {
        INLINE_EDITOR_HEIGHT * inline_t
    } else {
        0.0
    };
    let sound_rows = if show_wav_row { 9 } else { 8 };
    let sound_card_h = sound_rows as f32 * row_h + wav_drawer_h;
    draw_card_frame(g, t, Rect::xywh(x, *y, w, sound_card_h));
    let mut sy = *y;
    let dnd_sub = match ctx.dnd_status {
        DndStatus::ActiveManaged => xz_core::tr(
            lang,
            "已接管：系统勿扰生效中（仍接收全部通知，退出自动还原）",
            "Active: System DND enabled (notifications still received, restored on exit)",
        ),
        DndStatus::Unsupported => xz_core::tr(
            lang,
            "当前系统版本不支持自动勿扰 WNF 接口",
            "System WNF DND interface unavailable on this build",
        ),
        DndStatus::Inactive => xz_core::tr(
            lang,
            "运行时自动开启系统勿扰隐藏右下角弹窗与系统音，退出软件自动还原",
            "Auto-enable Windows DND while running to hide native banners & chimes, restored on exit",
        ),
    };
    draw_toggle_row_ex(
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
        ctx.is_pre(&Action::ToggleSuppressSystemToasts),
        0.0,
        true,
        Action::ToggleSuppressSystemToasts,
        hits,
    );
    sy += row_h;
    draw_toggle_row_ex(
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
        ctx.is_pre(&Action::ToggleInterceptToastWindows),
        0.0,
        true,
        Action::ToggleInterceptToastWindows,
        hits,
    );
    sy += row_h;
    draw_toggle_row_ex(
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
        ctx.is_pre(&Action::ToggleSuppressChatPopups),
        0.0,
        true,
        Action::ToggleSuppressChatPopups,
        hits,
    );
    sy += row_h;
    draw_toggle_row_ex(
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
        ctx.is_pre(&Action::ToggleNotifySound),
        0.0,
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
        ctx.is_drop_hov(DropdownId::NotifySoundPreset),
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
    draw_toggle_row_ex(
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
        ctx.is_pre(&Action::ToggleNotifySoundDiff),
        0.0,
        true,
        Action::ToggleNotifySoundDiff,
        hits,
    );
    sy += row_h;
    draw_slider_row_fluid(
        g,
        t,
        Rect::xywh(x, sy, w, row_h),
        xz_core::tr(lang, "提示音独立音量", "Notification Sound Volume"),
        &format!("{}%", n.sound_volume_percent),
        f32::from(n.sound_volume_percent) / 100.0,
        SliderId::NotifySoundVolume,
        ctx.slider_t(SliderId::NotifySoundVolume),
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
            if wav_drawer_h > 1.0 {
                let d_rect = Rect::xywh(x, sy, w, wav_drawer_h);
                g.with_clip(d_rect, || {
                    let mut local_hits = Vec::new();
                    draw_inline_editor_drawer(
                        g,
                        t,
                        Rect::xywh(x, sy, w, INLINE_EDITOR_HEIGHT),
                        ed,
                        ctx.hovered,
                        false,
                        &mut local_hits,
                    );
                    if inline_t > 0.7 {
                        hits.extend(local_hits);
                    }
                });
            }
        }
    }
    *y += sound_card_h + 22.0;

    draw_section_label(
        g,
        t,
        x,
        *y,
        w,
        xz_core::tr(
            lang,
            "手机消息双通道模式（自制接力 App + Phone Link）",
            "Dual Phone Messaging (Companion App + Phone Link)",
        ),
    );
    *y += 28.0;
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
        ctx.is_drop_hov(DropdownId::PhoneMessageMode),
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
        row_h + 184.0 + if sms_inline.is_some() { drawer_h } else { 0.0 }
    } else {
        row_h
    };
    draw_card_frame(g, t, Rect::xywh(x, *y, w, sms_h));
    let mut cur = *y;
    draw_toggle_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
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
        cur += row_h;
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
    let multi_h = row_h * multi_rows as f32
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
        Rect::xywh(x, cur, w, row_h),
        "局域网 UDP 自动发现最新 IP",
        Some("路由器 DHCP 换 IP 后安卓伴侣自动重寻电脑地址（绝不广播安全令牌）"),
        ctx.tog("notify_lan_udp", n.lan_sms_udp_discovery),
        ctx.is_hov(&Action::ToggleLanSmsUdpDiscovery),
        true,
        Action::ToggleLanSmsUdpDiscovery,
        hits,
    );
    cur += row_h;
    draw_toggle_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "蓝牙 RFCOMM 免代理直连服务",
        Some("彻底免疫全局 TUN 代理 · UUID: 8A4F7C10-5B3E-4E2A-9D61-787A69736C61"),
        ctx.tog("notify_bt_sms", n.bt_sms_enabled),
        ctx.is_hov(&Action::ToggleBtSms),
        true,
        Action::ToggleBtSms,
        hits,
    );
    cur += row_h;
    draw_toggle_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "可选自定义 HTTPS 中继轮询（5G / 强代理兜底）",
        Some("支持自建 Cloudflare Worker（见 docs/cloudflare-worker-relay.js）"),
        ctx.tog("notify_relay_sms", n.relay_sms_enabled),
        ctx.is_hov(&Action::ToggleRelaySms),
        n.relay_sms_enabled,
        Action::ToggleRelaySms,
        hits,
    );
    if n.relay_sms_enabled {
        cur += row_h;
        let url_act = Action::ToggleInlineEdit(InlineEditField::RelaySmsUrl);
        let url_open = relay_inline;
        draw_action_row(
            g,
            t,
            Rect::xywh(x, cur, w, row_h),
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
        cur += row_h;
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
            Rect::xywh(x, cur, w, row_h),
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
        row_h * 7.0
            + if imap_open_field.is_some() {
                drawer_h
            } else {
                0.0
            }
    } else {
        row_h
    };
    draw_card_frame(g, t, Rect::xywh(x, *y, w, imap_h));
    let mut cur = *y;
    draw_toggle_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "启用本地直连 IMAP 轮询",
        Some("密码通过 Windows DPAPI 本机加密存储，永不明文落盘"),
        ctx.tog("notify_imap", n.imap_enabled),
        ctx.is_hov(&Action::ToggleImap),
        n.imap_enabled,
        Action::ToggleImap,
        hits,
    );
    if n.imap_enabled {
        cur += row_h;
        let (preset_lbl, preset_hint) = imap_preset_label_and_hint(&n.imap_host, n.imap_port);
        draw_dropdown_row(
            g,
            t,
            Rect::xywh(x, cur, w, row_h),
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
        cur += row_h;

        let host_act = Action::ToggleInlineEdit(InlineEditField::ImapHost);
        let host_open = ctx.inline_for(InlineEditField::ImapHost);
        draw_action_row(
            g,
            t,
            Rect::xywh(x, cur, w, row_h),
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
        cur += row_h;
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
            Rect::xywh(x, cur, w, row_h),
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
        cur += row_h;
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
            Rect::xywh(x, cur, w, row_h),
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
        cur += row_h;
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
            Rect::xywh(x, cur, w, row_h),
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
        cur += row_h;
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
            Rect::xywh(x, cur, w, row_h),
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
    // 顶部操作栏：左置 Apple Segmented Control，右置 3 枚自适应宽工具按钮
    let installed_lbl = format!("已安装 ({})", ctx.plugins.len());
    let seg_opts = [
        (installed_lbl.as_str(), Action::SetPluginsSubTab(0)),
        ("开源市场", Action::SetPluginsSubTab(1)),
    ];
    let seg_w = 204.0_f32.min((w * 0.42).max(168.0));
    draw_segmented_control_anim(
        g,
        t,
        Rect::xywh(x, *y, seg_w, 32.0),
        &seg_opts,
        ctx.plugins_subtab.min(1),
        ctx.seg("plugins_subtab", ctx.plugins_subtab.min(1)),
        ctx.hovered,
        ctx.pressed,
        hits,
    );
    let mut rx = x + w;
    for (lbl, act) in [
        ("打开目录", Action::OpenPluginsFolder),
        ("导入插件", Action::ImportLocalPluginFolder),
        ("热重载", Action::ReloadPlugins),
    ] {
        let bw = (g.measure_text_width(lbl, Font::Small) + 22.0).clamp(62.0, 96.0);
        rx -= bw;
        draw_compact_button(
            g,
            t,
            Rect::xywh(rx, *y + 1.0, bw, 30.0),
            lbl,
            false,
            ctx.is_hov(&act),
            act,
            hits,
        );
        rx -= 8.0;
    }
    *y += 48.0;

    if ctx.plugins_subtab == 0 {
        draw_section_label(g, t, x, *y, w, "本地已安装插件");
        *y += 28.0;
        if ctx.plugins.is_empty() {
            let empty = Rect::xywh(x, *y, w, 78.0);
            draw_card_frame(g, t, empty);
            g.text(
                "当前暂无外部插件，可点击右上角「导入插件」或切换至「开源市场」一键安装。",
                empty,
                Font::Small,
                t.text_muted.d2d(),
                true,
            );
            *y += 96.0;
        } else {
            let rh = 62.0;
            let card = Rect::xywh(x, *y, w, ctx.plugins.len() as f32 * rh);
            draw_card_frame(g, t, card);
            for (i, plug) in ctx.plugins.iter().enumerate() {
                let r = Rect::xywh(x, *y + i as f32 * rh, w, rh);
                let sub = format!("{} · v{}", plug.manifest.id, plug.manifest.version);
                let tog_act = Action::TogglePluginEnabled(plug.manifest.id.clone());
                // 全宽渲染开关行以保证完整发丝分割线与整行悬停高亮，右侧为卸载按钮留出 68dp
                let del_w = 56.0;
                draw_toggle_row_ex(
                    g,
                    t,
                    r,
                    &plug.manifest.name,
                    Some(&sub),
                    if plug.enabled { 1.0 } else { 0.0 },
                    ctx.is_hov(&tog_act),
                    ctx.is_pre(&tog_act),
                    del_w + 14.0,
                    i + 1 < ctx.plugins.len(),
                    tog_act,
                    hits,
                );
                let del_act = Action::UninstallPlugin(plug.manifest.id.clone());
                // 放在开关左侧，独立命中区后 push 优先响应
                draw_compact_button(
                    g,
                    t,
                    Rect::xywh(
                        r.right - 16.0 - 40.0 - 12.0 - del_w,
                        r.top + 17.0,
                        del_w,
                        28.0,
                    ),
                    "卸载",
                    false,
                    ctx.is_hov(&del_act),
                    del_act,
                    hits,
                );
            }
            *y += card.bottom - card.top + 10.0;
            draw_section_footer(
                g,
                t,
                x,
                *y,
                w,
                "独立 plugins/ 目录热加载；启用或卸载立即同步至灵动岛与桌面悬浮窗。",
            );
            *y += 28.0;
        }
    } else {
        draw_section_label(g, t, x, *y, w, "官方开源插件市场（SHA-256 签名校验）");
        *y += 28.0;
        let bar = Rect::xywh(x, *y, w, 50.0);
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
        *y += 64.0;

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
                *y += 82.0;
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
                *y += 82.0;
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
                let rh = 62.0;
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
                *y += card.bottom - card.top + 22.0;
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
    let row_h = ctx.row_h();
    let lang = xz_core::UiLang::from_code(&ctx.config.general.language);

    // 0. 顶部 Apple「关于本机」风精炼摘要 Hero 卡
    let (hero_btn, hero_primary) = match ctx.update_state {
        UpdateCheckState::Idle => ("检查更新", false),
        UpdateCheckState::Checking => ("检查中…", false),
        UpdateCheckState::UpToDate(_) => ("已是最新", false),
        UpdateCheckState::Available(_) => ("发现新版本", true),
        UpdateCheckState::Error(_) => ("重试检查", false),
    };
    let hero_h = 84.0;
    draw_system_hero_card(
        g,
        t,
        Rect::xywh(x, *y, w, hero_h),
        env!("CARGO_PKG_VERSION"),
        &g.active_gpu_name,
        ctx.memory_mb,
        hero_btn,
        hero_primary,
        ctx.hovered,
        ctx.pressed,
        hits,
    );
    *y += hero_h + 22.0;

    // 1. 启动、语言与显示
    draw_section_label(
        g,
        t,
        x,
        *y,
        w,
        xz_core::tr(lang, "启动、语言与显示", "Startup, Language & Display"),
    );
    *y += 28.0;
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
        ctx.is_drop_hov(DropdownId::UiLanguage),
        true,
        hits,
    );
    cur += row_h;
    draw_toggle_row_ex(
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
        ctx.is_pre(&Action::ToggleAutostart),
        0.0,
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
    draw_toggle_row_ex(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "在屏幕顶部显示灵动岛",
        None,
        ctx.tog("island_visible", ctx.config.general.island_visible),
        ctx.is_hov(&Action::ToggleIslandVisible),
        ctx.is_pre(&Action::ToggleIslandVisible),
        0.0,
        true,
        Action::ToggleIslandVisible,
        hits,
    );
    cur += row_h;
    let mon_idx = usize::from(d.monitor_strategy == MonitorStrategy::ActiveCursor);
    let mon_opts = [
        (
            "仅主显示器",
            Action::SelectDropdownOption(DropdownId::MonitorStrategy, 0),
        ),
        (
            "跟随光标屏幕",
            Action::SelectDropdownOption(DropdownId::MonitorStrategy, 1),
        ),
    ];
    draw_segmented_row_anim(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "多显示器停靠策略",
        None,
        &mon_opts,
        mon_idx,
        ctx.seg("monitor_strategy", mon_idx),
        ctx.hovered,
        ctx.pressed,
        false,
        hits,
    );
    *y = cur + row_h + 22.0;

    // 2. 性能与渲染
    draw_section_label(
        g,
        t,
        x,
        *y,
        w,
        "性能与渲染引擎（100% 纯原生 DirectComposition + Direct2D）",
    );
    *y += 28.0;
    draw_card_frame(g, t, Rect::xywh(x, *y, w, row_h * 8.0));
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

    let backdrop_fps_label = match perf.backdrop_max_fps {
        30 => "30 FPS · 省电".to_owned(),
        60 => "60 FPS · 均衡推荐".to_owned(),
        120 => "120 FPS · 原生高刷".to_owned(),
        v => format!("{v} FPS（自定义）"),
    };
    draw_dropdown_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "动态背景折射帧率",
        Some("控制静止时动态壁纸的被动折射帧率；交互拖拽始终原生 60–240Hz"),
        &backdrop_fps_label,
        DropdownId::BackdropMaxFps,
        ctx.is_drop_open(DropdownId::BackdropMaxFps),
        ctx.is_drop_hov(DropdownId::BackdropMaxFps),
        true,
        hits,
    );
    cur += row_h;

    let gpu_label = match perf.gpu_preference {
        GpuPreference::Auto => "系统自动（智能零跨卡）".to_string(),
        GpuPreference::LowPower => "优先核显（省电）".to_string(),
        GpuPreference::HighPerformance => "优先独显（高性能）".to_string(),
        GpuPreference::AdapterLuid(luid) => ctx
            .gpu_adapters
            .iter()
            .find(|a| a.luid == luid)
            .map(|a| a.name.clone())
            .unwrap_or_else(|| format!("指定显卡 ({luid:#x})")),
    };
    let active_gpu_sub = if g.active_gpu_name.trim().is_empty() {
        Some("切换显卡偏好后，设置窗与已开悬浮窗需重开生效".to_owned())
    } else {
        Some(format!(
            "当前渲染：{}（切换偏好后设置/悬浮窗需重开生效）",
            g.active_gpu_name
        ))
    };
    draw_dropdown_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "GPU 渲染适配器",
        active_gpu_sub.as_deref(),
        &gpu_label,
        DropdownId::GpuPreference,
        ctx.is_drop_open(DropdownId::GpuPreference),
        ctx.is_drop_hov(DropdownId::GpuPreference),
        true,
        hits,
    );
    cur += row_h;

    for (idx, (key, title, sub, val, act)) in [
        (
            "zero_fps_sleep",
            "隐藏微刘海静态 0 FPS 事件休眠",
            None,
            perf.dormant_zero_fps_sleep,
            Action::ToggleZeroFpsSleep,
        ),
        (
            "pause_occluded_widgets",
            "桌面悬浮窗被完全遮挡时自动休眠",
            Some("被上层全屏/最大化窗口盖住时自动停掉 WGC 壁纸捕获与 GPU 渲染"),
            perf.pause_occluded_widgets,
            Action::TogglePauseOccludedWidgets,
        ),
        (
            "battery_throttle",
            "电池供电时自动节能降频",
            None,
            perf.battery_saver_throttle,
            Action::ToggleBatteryThrottle,
        ),
        (
            "fullscreen_pause",
            "全屏应用运行时暂停后台渲染",
            None,
            perf.fullscreen_pause,
            Action::ToggleFullscreenPause,
        ),
        (
            "perf_overlay",
            "显示实时帧率 / 渲染耗时调试角标",
            None,
            perf.show_perf_overlay,
            Action::TogglePerfOverlay,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        draw_toggle_row_ex(
            g,
            t,
            Rect::xywh(x, cur, w, row_h),
            title,
            sub,
            ctx.tog(key, val),
            ctx.is_hov(&act),
            ctx.is_pre(&act),
            0.0,
            idx < 4,
            act,
            hits,
        );
        cur += row_h;
    }
    *y = cur + 22.0;

    // 3. 跨版本独立配置与备份
    draw_section_label(g, t, x, *y, w, "跨版本独立配置与备份");
    *y += 28.0;
    draw_card_frame(g, t, Rect::xywh(x, *y, w, row_h * 3.0));
    let mut cur = *y;
    draw_action_row(
        g,
        t,
        Rect::xywh(x, cur, w, row_h),
        "独立用户配置目录（跨版本共享，升级不丢失）",
        Some(ctx.data_dir_text),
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
    *y = cur + row_h + 22.0;

    // 4. 关于与版本更新
    draw_section_label(g, t, x, *y, w, "版本更新与开源社区");
    *y += 28.0;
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
    *y = cur + row_h + 22.0;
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
