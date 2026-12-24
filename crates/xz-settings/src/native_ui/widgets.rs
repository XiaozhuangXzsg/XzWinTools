use xz_render::{
    dcomp::{color, Font, Graphics},
    geometry::Rect,
};

use super::theme::{NativeTheme, Rgba};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingsTab {
    Appearance,
    Island,
    Widgets,
    Notifications,
    Plugins,
    System,
}

impl SettingsTab {
    pub const ALL: [Self; 6] = [
        Self::Appearance,
        Self::Island,
        Self::Widgets,
        Self::Notifications,
        Self::Plugins,
        Self::System,
    ];

    pub const fn title(self) -> &'static str {
        match self {
            Self::Appearance => "外观与主题",
            Self::Island => "灵动岛与交互",
            Self::Widgets => "桌面悬浮窗",
            Self::Notifications => "通知与接力",
            Self::Plugins => "插件生态",
            Self::System => "系统与关于",
        }
    }

    pub fn title_for(self, lang: xz_core::UiLang) -> &'static str {
        if !lang.is_en() {
            return self.title();
        }
        match self {
            Self::Appearance => "Appearance",
            Self::Island => "Island & Motion",
            Self::Widgets => "Desktop Widgets",
            Self::Notifications => "Notices & Relay",
            Self::Plugins => "Plugins",
            Self::System => "System & About",
        }
    }

    pub const fn index(self) -> usize {
        match self {
            Self::Appearance => 0,
            Self::Island => 1,
            Self::Widgets => 2,
            Self::Notifications => 3,
            Self::Plugins => 4,
            Self::System => 5,
        }
    }

    pub fn step(self, delta: isize) -> Self {
        let len = Self::ALL.len() as isize;
        let idx = (self.index() as isize + delta).rem_euclid(len) as usize;
        Self::ALL[idx]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Minimize,
    ToggleMaximize,
    Close,
    DismissStatusBanner,
    SelectTab(SettingsTab),
    // 外观与主题
    SetCoreTheme(xz_core::CoreThemeFamily),
    SetUnifiedTone(xz_core::LiquidGlassTone),
    SetPureBlackVariant(xz_core::ThemeMode),
    ToggleSyncTheme,
    SetIslandCoreTheme(xz_core::CoreThemeFamily),
    SetIslandTone(xz_core::LiquidGlassTone),
    ToggleAdvMaterial,
    OpenDropdown(DropdownId, Rect),
    SelectDropdownOption(DropdownId, usize),
    ToggleWallpaperDynamicColor,
    RefreshWallpaperPalette,
    ToggleBoldText,
    PromptCustomFont,
    ResetPersonalization,
    ToggleGlassGlint,
    ToggleUltraClearLensGlass,
    // 灵动岛与交互
    SetIslandStyle(xz_core::IslandStyle),
    ToggleBrowserGuard,
    ToggleHideFullscreen,
    ToggleClickThrough,
    TogglePeekPinned,
    ToggleWheelResize,
    ToggleLiquidMotion,
    ToggleWheelCycle,
    TogglePeekActivity,
    ToggleSmartLyrics,
    ToggleLyricTransition,
    ToggleFluidAmbientGlow,
    ToggleOnlineLyrics,
    ToggleLyricTranslation,
    ToggleSimplifiedLyrics,
    ToggleDesktopLyrics,
    ToggleDesktopLyricsLocked,
    StepLyricOffset(i32),
    ResetLyricOffset,
    TogglePeekModule(xz_core::PeekModuleKind),
    ResetPeekBar,
    ResetModuleProportions,
    ToggleClock24h,
    ToggleClockSeconds,
    ToggleClockTzTag,
    ToggleWorkbenchTab,
    ToggleFileShelf,
    ToggleScratchpad,
    ToggleTransientHud,
    TogglePrivacyDots,
    ToggleOtpDetect,
    ToggleBluetoothBattery,
    PromptAddNote,
    RemoveNote(usize),
    ToggleAdvIsland,
    // 桌面悬浮窗
    ToggleWidgetWindow(String),
    WidgetCycleTheme(String),
    WidgetToggleTopmost(String),
    WidgetToggleAutoStart(String),
    WidgetToggleGridSnap(String),
    WidgetResetLayout(String),
    WidgetPickFolder(String),
    WidgetEditCity(String),
    WidgetToggleCompactStyle(String),
    SetWidgetFilter(usize),
    ToggleWidgetExpand(String),
    // 通知与接力
    ToggleNotifyWpnDb,
    ToggleNotifyUiaChat,
    ToggleNotifyQq,
    ToggleNotifyWechat,
    ToggleNotifyEmailToast,
    ToggleNotifyPhoneLink,
    ToggleSuppressSystemToasts,
    ToggleInterceptToastWindows,
    ToggleSuppressChatPopups,
    ToggleNotifySound,
    ToggleNotifySoundDiff,
    PreviewNotifySound,
    ToggleDesktopLyricsTransparent,
    ToggleDesktopLyricsKaraoke,
    ToggleBrowserCc,
    ToggleBrowserCcShowOnIsland,
    ToggleBrowserCcAutoPop,
    ToggleBrowserCcUiaFallback,
    ToggleBrowserCcLiveCaptionsFallback,
    ToggleBrowserCcHidePageCaptions,
    StartBrowserCcPairing,
    OpenBrowserCcFolder,
    CopyBrowserCcToken,
    ToggleGeminiEnabled,
    TestGeminiConnection,
    ToggleShelfAutoRemove,
    StepHealthCheckSecs(i16),
    ToggleNotifyAutoCopyOtp,
    ToggleLanSms,
    ToggleLanSmsUdpDiscovery,
    ToggleBtSms,
    ToggleRelaySms,
    TestRelaySms,
    ToggleInlineEdit(InlineEditField),
    FocusInlineInput,
    CommitInlineEdit,
    CancelInlineEdit,
    ToggleInlinePasswordReveal,
    RotateLanSmsToken,
    CopyLanSmsTemplate(&'static str),
    SendTestLanSms,
    AllowLanSmsFirewall,
    ToggleImap,
    ApplyImapPreset(&'static str, u16),
    TestImap,
    // 插件生态
    SetPluginsSubTab(usize),
    ReloadPlugins,
    ImportLocalPluginFolder,
    OpenPluginsFolder,
    TogglePluginEnabled(String),
    UninstallPlugin(String),
    RefreshMarketplace,
    PromptMarketplaceSearch,
    InstallMarketplacePlugin(String),
    // 系统与关于
    ToggleUiLanguage,
    ToggleAutostart,
    ToggleAppRegistration,
    ToggleIslandVisible,
    ToggleZeroFpsSleep,
    ToggleBatteryThrottle,
    ToggleFullscreenPause,
    TogglePauseOccludedWidgets,
    TogglePerfOverlay,
    CheckUpdates,
    OpenPublicUrl(String),
    OpenDataFolder,
    ExportProfileBundle,
    ImportProfileBundle,
    CopyAiContext,
    // 滑块（拖拽或点击触发）
    Slider(SliderId),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum InlineEditField {
    LanSmsPort,
    RelaySmsUrl,
    ImapHost,
    ImapPort,
    ImapUser,
    ImapPass,
    SoundCustomWav,
    GeminiApiKey,
    GeminiBaseUrl,
    GeminiModel,
    GeminiSystemPrompt,
}

#[derive(Clone, Debug)]
pub struct InlineEditorState {
    pub field: InlineEditField,
    pub value: String,
    pub cursor: usize,
    pub is_password: bool,
    pub reveal_password: bool,
    pub placeholder: &'static str,
    pub hint: &'static str,
    /// 最近一次绘制时文本区域左上角逻辑坐标与当前可见窗口起始字符下标（供点击定位光标与 IME 锚定）。
    pub text_left_dp: std::cell::Cell<f32>,
    pub text_bottom_dp: std::cell::Cell<f32>,
    pub visible_start: std::cell::Cell<usize>,
}

pub const INLINE_EDITOR_HEIGHT: f32 = 86.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum DropdownId {
    MaterialClarity,
    LiquidGlassEngine,
    FontPreset,
    FontScale,
    IslandSizePreset,
    GuardSensitivity,
    MediaVisualEffect,
    LyricTransitionMode,
    ClockTimezone,
    GeminiModelPreset,
    ImapPreset,
    PhoneMessageMode,
    NotifySoundPreset,
    UiLanguage,
    MonitorStrategy,
    FpsMode,
    BackdropMaxFps,
    GpuPreference,
    WeatherProvider,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum SliderId {
    IslandWidth,
    LiquidGlassClarity,
    LiquidGlassOpacity,
    SettingsGlassOpacity,
    GlassRefraction,
    LiuliBlurStrength,
    LiuliGlassOpacity,
    LiuliSaturation,
    LiuliRimGlow,
    GlassOpacity,
    BlurDownscale,
    DormantHeight,
    HoverHeight,
    ExpandedHeight,
    EarRadius,
    BottomRadius,
    HoverDelayMs,
    CollapseDelayMs,
    MediaBeatIntensity,
    FluidGlowScale,
    HoverTriggerWidth,
    MaxTriggerSpeed,
    NotifySoundVolume,
}

#[derive(Clone, Debug)]
pub struct HitBox {
    pub rect: Rect,
    pub action: Action,
    pub overlay: bool,
}

#[derive(Clone, Debug)]
pub struct DropdownOption {
    pub label: String,
    pub selected: bool,
}

#[derive(Clone, Debug)]
pub struct OpenDropdownState {
    pub id: DropdownId,
    pub anchor: Rect,
    pub options: Vec<DropdownOption>,
    pub scroll: f32,
    pub active_idx: Option<usize>,
}

pub fn draw_nav_icon(g: &Graphics, tab: SettingsTab, cx: f32, cy: f32, stroke: Rgba) {
    let c = stroke.d2d();
    match tab {
        SettingsTab::Appearance => {
            // 极简调色圆环与微点
            g.stroke_circle(cx, cy, 6.1, 1.2, c);
            g.fill_circle(cx - 2.0, cy - 1.5, 1.05, c);
            g.fill_circle(cx + 2.1, cy - 1.2, 1.05, c);
            g.fill_circle(cx - 1.2, cy + 2.1, 1.05, c);
        }
        SettingsTab::Island => {
            // 灵动岛胶囊线条
            g.border_width(Rect::xywh(cx - 7.4, cy - 3.5, 14.8, 7.0), 3.5, 1.2, c);
            g.fill_circle(cx + 3.3, cy, 1.15, c);
        }
        SettingsTab::Widgets => {
            // 2x2 精致小组件圆角网格
            g.border_width(Rect::xywh(cx - 6.1, cy - 6.1, 5.1, 5.1), 1.4, 1.2, c);
            g.border_width(Rect::xywh(cx + 1.0, cy - 6.1, 5.1, 5.1), 1.4, 1.2, c);
            g.border_width(Rect::xywh(cx - 6.1, cy + 1.0, 5.1, 5.1), 1.4, 1.2, c);
            g.border_width(Rect::xywh(cx + 1.0, cy + 1.0, 5.1, 5.1), 1.4, 1.2, c);
        }
        SettingsTab::Notifications => {
            // 铃铛轮廓
            g.border_width(Rect::xywh(cx - 4.7, cy - 5.3, 9.4, 8.6), 4.1, 1.2, c);
            g.line((cx - 6.2, cy + 3.3), (cx + 6.2, cy + 3.3), 1.2, c);
            g.line((cx - 1.6, cy + 5.6), (cx + 1.6, cy + 5.6), 1.2, c);
        }
        SettingsTab::Plugins => {
            // 扩展模块双层方块
            g.border_width(Rect::xywh(cx - 5.5, cy - 5.5, 8.0, 8.0), 2.0, 1.2, c);
            g.border_width(Rect::xywh(cx - 2.0, cy - 2.0, 7.8, 7.8), 2.0, 1.2, c);
        }
        SettingsTab::System => {
            // 系统信息圆环 i
            g.stroke_circle(cx, cy, 6.1, 1.2, c);
            g.fill_circle(cx, cy - 2.4, 0.95, c);
            g.line((cx, cy - 0.3), (cx, cy + 3.3), 1.25, c);
        }
    }
}

pub fn draw_caption_buttons(
    g: &Graphics,
    t: &NativeTheme,
    win_w: f32,
    maximized: bool,
    hovered: Option<&Action>,
    hits: &mut Vec<HitBox>,
) {
    let btn_w = 42.0;
    let btn_h = 34.0;
    let close_rect = Rect::xywh(win_w - btn_w, 0.0, btn_w, btn_h);
    let max_rect = Rect::xywh(win_w - btn_w * 2.0, 0.0, btn_w, btn_h);
    let min_rect = Rect::xywh(win_w - btn_w * 3.0, 0.0, btn_w, btn_h);

    for (rect, act, is_close) in [
        (min_rect, Action::Minimize, false),
        (max_rect, Action::ToggleMaximize, false),
        (close_rect, Action::Close, true),
    ] {
        let is_hov = hovered == Some(&act);
        if is_hov {
            let bg = if is_close {
                t.close_hover_bg
            } else {
                t.row_hover_bg
            };
            g.fill_rect(rect, bg.d2d());
        }
        let fg = if is_hov && is_close {
            color(0xFFFFFF, 1.0)
        } else {
            t.text_secondary.d2d()
        };
        let cx = (rect.left + rect.right) * 0.5;
        let cy = (rect.top + rect.bottom) * 0.5;
        match act {
            Action::Minimize => {
                g.line((cx - 5.5, cy), (cx + 5.5, cy), 1.2, fg);
            }
            Action::ToggleMaximize => {
                if maximized {
                    g.border_width(Rect::xywh(cx - 4.5, cy - 2.5, 7.5, 7.5), 1.0, 1.15, fg);
                    g.line((cx - 2.5, cy - 4.5), (cx + 5.0, cy - 4.5), 1.15, fg);
                    g.line((cx + 5.0, cy - 4.5), (cx + 5.0, cy + 3.0), 1.15, fg);
                } else {
                    g.border_width(Rect::xywh(cx - 4.8, cy - 4.8, 9.6, 9.6), 1.2, 1.2, fg);
                }
            }
            Action::Close => {
                g.line((cx - 4.6, cy - 4.6), (cx + 4.6, cy + 4.6), 1.25, fg);
                g.line((cx + 4.6, cy - 4.6), (cx - 4.6, cy + 4.6), 1.25, fg);
            }
            _ => {}
        }
        hits.push(HitBox {
            rect,
            action: act,
            overlay: false,
        });
    }
}

pub fn draw_section_label(g: &Graphics, t: &NativeTheme, x: f32, y: f32, w: f32, title: &str) {
    g.text(
        title,
        Rect::xywh(x + 4.0, y, (w - 8.0).max(20.0), 22.0),
        Font::Section,
        t.text_primary.with_alpha(0.86).d2d(),
        false,
    );
}

pub fn draw_section_footer(g: &Graphics, t: &NativeTheme, x: f32, y: f32, w: f32, text: &str) {
    g.text(
        text,
        Rect::xywh(x + 6.0, y, (w - 12.0).max(20.0), 18.0),
        Font::Small,
        t.text_muted.d2d(),
        false,
    );
}

pub fn draw_card_frame(g: &Graphics, t: &NativeTheme, rect: Rect) {
    const RADIUS: f32 = 12.0;
    if t.is_light {
        g.soft_shadow_rounded(rect, RADIUS, 1.5, 0.045);
    }
    g.rounded(rect, RADIUS, t.card_bg.d2d());
    if t.card_top_highlight.a > 0.005 {
        g.rounded_top_highlight(rect, RADIUS, t.card_top_highlight.d2d());
    }
    if t.card_border.a > 0.005 {
        g.border_width(rect, RADIUS, 1.0, t.card_border.d2d());
    }
}

/// 渲染「外观与材质」顶部克制 Hero 实时微缩桌面预览卡（对标 Stitch 深色基准）。
#[allow(clippy::too_many_arguments)]
pub fn draw_appearance_hero_card(
    g: &Graphics,
    t: &NativeTheme,
    rect: Rect,
    island_style: xz_core::IslandStyle,
    material_badge: &str,
    tone_badge: &str,
    wallpaper_rgb: u32,
) {
    const RADIUS: f32 = 12.0;
    draw_card_frame(g, t, rect);

    let stage = Rect::xywh(
        rect.left + 1.0,
        rect.top + 1.0,
        (rect.right - rect.left - 2.0).max(40.0),
        (rect.bottom - rect.top - 2.0).max(40.0),
    );
    let stage_r = (RADIUS - 1.0).max(4.0);
    g.with_clip(stage, || {
        // 柔和地平线微缩桌面氛围底色（随当前深/浅外观与壁纸主色轻微呼吸，零霓虹）
        let sky = if t.is_light {
            Rgba::rgb(0xE8EEF8).lerp(Rgba::rgb(wallpaper_rgb), 0.14)
        } else {
            Rgba::rgb(0x161D2C).lerp(Rgba::rgb(wallpaper_rgb), 0.16)
        };
        let horizon = if t.is_light {
            Rgba::rgb(0xF5F7FB)
        } else {
            Rgba::rgb(0x121620)
        };
        g.rounded(stage, stage_r, sky.d2d());
        let h = stage.bottom - stage.top;
        g.fill_rect(
            Rect::xywh(
                stage.left,
                stage.top + h * 0.56,
                stage.right - stage.left,
                h * 0.44,
            ),
            horizon.with_alpha(0.72).d2d(),
        );
        // 顶部柔和微光带
        g.fill_rect(
            Rect::xywh(stage.left, stage.top, stage.right - stage.left, h * 0.30),
            if t.is_light {
                color(0xFFFFFF, 0.24)
            } else {
                color(0x94B8FF, 0.05)
            },
        );

        // 顶部中央灵动岛微缩形态（贴顶刘海 vs 悬浮胶囊）
        let cx = (stage.left + stage.right) * 0.5;
        let pill_w = 186.0_f32.min((stage.right - stage.left) * 0.44);
        let pill_h = 26.0;
        let is_notch = island_style == xz_core::IslandStyle::Notch;
        let pill_y = if is_notch {
            stage.top - 2.0
        } else {
            stage.top + 13.0
        };
        let pill_r = if is_notch { 10.0 } else { 13.0 };
        let pill = Rect::xywh(cx - pill_w * 0.5, pill_y, pill_w, pill_h);
        g.soft_shadow_rounded(pill, pill_r, 3.0, if t.is_light { 0.14 } else { 0.36 });
        let island_fill = if t.family == xz_core::CoreThemeFamily::PureBlack {
            color(0x000000, 1.0)
        } else if t.is_light {
            color(0x14171F, 0.88)
        } else {
            color(0x090C12, 0.90)
        };
        g.rounded(pill, pill_r, island_fill);
        g.border_width(
            pill,
            pill_r,
            1.0,
            if t.is_liquid {
                color(0xBAE6FD, 0.32)
            } else {
                color(0xFFFFFF, 0.14)
            },
        );
        // 灵动岛内状态点、短标签与 3 柱极简音频波形
        let py_mid = pill.top + pill_h * 0.5 + if is_notch { 1.0 } else { 0.0 };
        g.fill_circle(pill.left + 15.0, py_mid, 3.0, t.accent.d2d());
        g.text(
            material_badge,
            Rect::xywh(pill.left + 25.0, pill.top, pill_w - 60.0, pill_h),
            Font::MicroMono,
            color(0xF1F5F9, 0.92),
            false,
        );
        let bx = pill.right - 24.0;
        for (idx, bh) in [6.0_f32, 11.0, 7.5].into_iter().enumerate() {
            g.rounded(
                Rect::xywh(bx + idx as f32 * 4.2, py_mid - bh * 0.5, 2.2, bh),
                1.1,
                color(0xE2E8F0, 0.78),
            );
        }

        // 左下两枚精致状态徽标
        let badge_y = stage.bottom - 32.0;
        let badge_h = 22.0;
        let b1_w =
            (g.measure_text_width(material_badge, Font::MicroMono) + 26.0).clamp(76.0, 220.0);
        let b1 = Rect::xywh(stage.left + 16.0, badge_y, b1_w, badge_h);
        let badge_fill = if t.is_light {
            color(0xFFFFFF, 0.76)
        } else {
            color(0x0B0E16, 0.52)
        };
        let badge_border = if t.is_light {
            color(0x0F172A, 0.08)
        } else {
            color(0xFFFFFF, 0.10)
        };
        g.rounded(b1, 11.0, badge_fill);
        g.border_width(b1, 11.0, 1.0, badge_border);
        g.fill_circle(b1.left + 11.0, badge_y + badge_h * 0.5, 2.8, t.accent.d2d());
        g.text(
            material_badge,
            Rect::xywh(b1.left + 19.0, badge_y, b1_w - 24.0, badge_h),
            Font::MicroMono,
            t.text_primary.d2d(),
            false,
        );

        let b2_w = (g.measure_text_width(tone_badge, Font::MicroMono) + 20.0).clamp(64.0, 150.0);
        let b2 = Rect::xywh(b1.right + 8.0, badge_y, b2_w, badge_h);
        g.rounded(b2, 11.0, badge_fill);
        g.border_width(b2, 11.0, 1.0, badge_border);
        g.text(
            tone_badge,
            b2,
            Font::MicroMono,
            t.text_secondary.d2d(),
            true,
        );
    });
}

/// 渲染「系统与关于」顶部 Apple 风格运行摘要 Hero 卡。
#[allow(clippy::too_many_arguments)]
pub fn draw_system_hero_card(
    g: &Graphics,
    t: &NativeTheme,
    rect: Rect,
    version: &str,
    gpu_name: &str,
    memory_mb: f32,
    update_btn_label: &str,
    update_primary: bool,
    hovered: Option<&Action>,
    pressed: Option<&Action>,
    hits: &mut Vec<HitBox>,
) {
    draw_card_frame(g, t, rect);
    let pad_x = 18.0;
    let cy = (rect.top + rect.bottom) * 0.5;
    // 左侧品牌圆角图标徽章
    let icon_r = Rect::xywh(rect.left + pad_x, cy - 22.0, 44.0, 44.0);
    g.rounded(icon_r, 11.0, t.accent_soft.d2d());
    g.border_width(icon_r, 11.0, 1.0, t.accent.with_alpha(0.32).d2d());
    // 灵动岛标志线条
    g.rounded(
        Rect::xywh(icon_r.left + 8.0, cy - 6.0, 28.0, 12.0),
        6.0,
        t.accent.d2d(),
    );
    g.fill_circle(icon_r.right - 13.0, cy, 2.2, color(0xFFFFFF, 0.95));

    let btn_w = (g.measure_text_width(update_btn_label, Font::Small) + 26.0).clamp(84.0, 148.0);
    let btn_h = 30.0;
    let btn_r = Rect::xywh(rect.right - pad_x - btn_w, cy - btn_h * 0.5, btn_w, btn_h);
    let tx = icon_r.right + 14.0;
    let tw = (btn_r.left - tx - 14.0).max(80.0);

    let title = format!("XzIsland Native  v{version}");
    g.text(
        &title,
        Rect::xywh(tx, cy - 20.0, tw, 22.0),
        Font::Title,
        t.text_primary.d2d(),
        false,
    );
    let gpu_short = if gpu_name.trim().is_empty() {
        "DirectComposition GPU"
    } else {
        gpu_name.trim()
    };
    let meta = format!("{gpu_short}  ·  设置中心内存 {memory_mb:.1} MB");
    g.text(
        &meta,
        Rect::xywh(tx, cy + 4.0, tw, 18.0),
        Font::Small,
        t.text_muted.d2d(),
        false,
    );

    let act = Action::CheckUpdates;
    draw_compact_button_ex(
        g,
        t,
        btn_r,
        update_btn_label,
        update_primary,
        hovered == Some(&act),
        pressed == Some(&act),
        act,
        hits,
    );
}

/// Apple macOS 凹槽式水平分段控件（Segmented Control），适合 2–4 项互斥选项。
#[allow(clippy::too_many_arguments)]
pub fn draw_segmented_control(
    g: &Graphics,
    t: &NativeTheme,
    rect: Rect,
    options: &[(&str, Action)],
    selected_idx: usize,
    hovered: Option<&Action>,
    pressed: Option<&Action>,
    hits: &mut Vec<HitBox>,
) {
    draw_segmented_control_anim(
        g,
        t,
        rect,
        options,
        selected_idx,
        selected_idx as f32,
        hovered,
        pressed,
        hits,
    );
}

/// 带连续滑动弹簧药丸的 Apple macOS 凹槽式水平分段控件（Segmented Control）。
#[allow(clippy::too_many_arguments)]
pub fn draw_segmented_control_anim(
    g: &Graphics,
    t: &NativeTheme,
    rect: Rect,
    options: &[(&str, Action)],
    selected_idx: usize,
    thumb_pos: f32,
    hovered: Option<&Action>,
    pressed: Option<&Action>,
    hits: &mut Vec<HitBox>,
) {
    if options.is_empty() {
        return;
    }
    let track_r = 7.5;
    g.rounded(rect, track_r, t.segment_track.d2d());
    let pad = 2.5;
    let inner_w = (rect.right - rect.left - pad * 2.0).max(12.0);
    let inner_h = (rect.bottom - rect.top - pad * 2.0).max(16.0);
    let seg_w = inner_w / options.len() as f32;

    // 1. 先绘制非选中项的悬停/按压轻底色
    for (idx, (_, act)) in options.iter().enumerate() {
        let sx = rect.left + pad + idx as f32 * seg_w;
        let seg_r = Rect::xywh(sx, rect.top + pad, seg_w, inner_h);
        if idx != selected_idx {
            if pressed == Some(act) {
                g.rounded(seg_r, 5.5, t.pressed_overlay.d2d());
            } else if hovered == Some(act) {
                g.rounded(seg_r, 5.5, t.row_hover_bg.d2d());
            }
        }
    }

    // 2. 连续物理弹簧滑动药丸（可中断且自动限幅在槽内）
    let max_idx = (options.len().saturating_sub(1)) as f32;
    let clamped_pos = thumb_pos.clamp(0.0, max_idx);
    let active_pressed = options
        .get(selected_idx)
        .is_some_and(|(_, a)| pressed == Some(a));
    let press_inset = if active_pressed { 0.8 } else { 0.0 };
    let thumb_r = Rect::xywh(
        rect.left + pad + clamped_pos * seg_w + press_inset,
        rect.top + pad + press_inset,
        (seg_w - press_inset * 2.0).max(4.0),
        (inner_h - press_inset * 2.0).max(4.0),
    );
    if t.is_light {
        g.soft_shadow_rounded(thumb_r, 5.5, 1.0, 0.08);
    }
    g.rounded(thumb_r, 5.5, t.segment_thumb.d2d());
    if t.segment_thumb_border.a > 0.005 {
        g.border_width(thumb_r, 5.5, 0.85, t.segment_thumb_border.d2d());
    }

    // 3. 绘制文字与命中区域（文字颜色随药丸中心平滑高亮）
    for (idx, (label, act)) in options.iter().enumerate() {
        let sx = rect.left + pad + idx as f32 * seg_w;
        let seg_r = Rect::xywh(sx, rect.top + pad, seg_w, inner_h);
        let proximity = (1.0 - (clamped_pos - idx as f32).abs()).clamp(0.0, 1.0);
        let is_hov = hovered == Some(act);
        let fg = if proximity > 0.05 {
            t.text_secondary.lerp(t.text_primary, proximity)
        } else if is_hov {
            t.text_primary.with_alpha(0.88)
        } else {
            t.text_secondary
        };
        g.text(label, seg_r, Font::Small, fg.d2d(), true);
        hits.push(HitBox {
            rect: seg_r,
            action: act.clone(),
            overlay: false,
        });
    }
}

/// 标准 Apple 分组表单中的分段控制行（左标题/副标题 + 右侧自适应宽度 Segmented Control）。
#[allow(clippy::too_many_arguments)]
pub fn draw_segmented_row(
    g: &Graphics,
    t: &NativeTheme,
    rect: Rect,
    title: &str,
    subtitle: Option<&str>,
    options: &[(&str, Action)],
    selected_idx: usize,
    hovered: Option<&Action>,
    pressed: Option<&Action>,
    show_divider: bool,
    hits: &mut Vec<HitBox>,
) {
    draw_segmented_row_anim(
        g,
        t,
        rect,
        title,
        subtitle,
        options,
        selected_idx,
        selected_idx as f32,
        hovered,
        pressed,
        show_divider,
        hits,
    );
}

/// 带连续滑动弹簧药丸的 Apple 分组表单分段控制行。
#[allow(clippy::too_many_arguments)]
pub fn draw_segmented_row_anim(
    g: &Graphics,
    t: &NativeTheme,
    rect: Rect,
    title: &str,
    subtitle: Option<&str>,
    options: &[(&str, Action)],
    selected_idx: usize,
    thumb_pos: f32,
    hovered: Option<&Action>,
    pressed: Option<&Action>,
    show_divider: bool,
    hits: &mut Vec<HitBox>,
) {
    let pad_x = 16.0;
    let max_opt_w = options
        .iter()
        .map(|(l, _)| g.measure_text_width(l, Font::Small) + 22.0)
        .fold(48.0_f32, f32::max);
    let total_avail = (rect.right - rect.left - pad_x * 2.0).max(160.0);
    let seg_w =
        (max_opt_w * options.len() as f32 + 6.0).clamp(124.0, (total_avail * 0.56).max(150.0));
    let seg_h = 30.0;
    let seg_rect = Rect::xywh(
        rect.right - pad_x - seg_w,
        (rect.top + rect.bottom - seg_h) * 0.5,
        seg_w,
        seg_h,
    );
    let text_w = (seg_rect.left - rect.left - pad_x - 12.0).max(40.0);
    if let Some(sub) = subtitle {
        let mid = (rect.top + rect.bottom) * 0.5;
        g.text(
            title,
            Rect::xywh(rect.left + pad_x, mid - 19.0, text_w, 20.0),
            Font::Ui,
            t.text_primary.d2d(),
            false,
        );
        g.text(
            sub,
            Rect::xywh(rect.left + pad_x, mid + 2.0, text_w, 17.0),
            Font::Small,
            t.text_muted.d2d(),
            false,
        );
    } else {
        g.text(
            title,
            Rect::xywh(rect.left + pad_x, rect.top, text_w, rect.bottom - rect.top),
            Font::Ui,
            t.text_primary.d2d(),
            false,
        );
    }

    draw_segmented_control_anim(
        g,
        t,
        seg_rect,
        options,
        selected_idx,
        thumb_pos,
        hovered,
        pressed,
        hits,
    );

    if show_divider {
        g.line(
            (rect.left + pad_x, rect.bottom),
            (rect.right - pad_x, rect.bottom),
            1.0,
            t.row_divider.d2d(),
        );
    }
}

/// Apple 风格渐进披露行（Disclosure Row）：支持参数计数微胶囊、平滑方向箭头与可选次级文字操作。
#[allow(clippy::too_many_arguments)]
pub fn draw_disclosure_row(
    g: &Graphics,
    t: &NativeTheme,
    rect: Rect,
    title: &str,
    subtitle: Option<&str>,
    badge_text: Option<&str>,
    expanded: bool,
    secondary_action: Option<(&str, Action)>,
    hovered: Option<&Action>,
    pressed: Option<&Action>,
    show_divider: bool,
    toggle_action: Action,
    hits: &mut Vec<HitBox>,
) {
    let pad_x = 16.0;
    let is_hov = hovered == Some(&toggle_action);
    let is_pre = pressed == Some(&toggle_action);
    if is_pre || is_hov {
        g.rounded(
            Rect::xywh(
                rect.left + 4.0,
                rect.top + 3.0,
                rect.right - rect.left - 8.0,
                rect.bottom - rect.top - 6.0,
            ),
            8.0,
            if is_pre {
                t.pressed_overlay.d2d()
            } else {
                t.row_hover_bg.d2d()
            },
        );
    }

    let cy = (rect.top + rect.bottom) * 0.5;
    // 最右侧精致 chevron
    let chev_x = rect.right - pad_x - 6.0;
    let chev_c = t.text_secondary.d2d();
    if expanded {
        g.line((chev_x - 4.0, cy - 1.8), (chev_x, cy + 2.2), 1.35, chev_c);
        g.line((chev_x, cy + 2.2), (chev_x + 4.0, cy - 1.8), 1.35, chev_c);
    } else {
        g.line((chev_x - 1.8, cy - 4.0), (chev_x + 2.2, cy), 1.35, chev_c);
        g.line((chev_x + 2.2, cy), (chev_x - 1.8, cy + 4.0), 1.35, chev_c);
    }

    let mut right_cursor = chev_x - 12.0;

    // 可选计数微胶囊
    if let Some(badge) = badge_text {
        let bw = (g.measure_text_width(badge, Font::MicroMono) + 16.0).clamp(48.0, 120.0);
        let bh = 21.0;
        let br = Rect::xywh(right_cursor - bw, cy - bh * 0.5, bw, bh);
        g.rounded(br, 10.5, t.badge_bg.d2d());
        g.text(badge, br, Font::MicroMono, t.text_secondary.d2d(), true);
        right_cursor = br.left - 10.0;
    }

    // 整行披露热区（先注册，若存在次级文字按钮则后注册覆盖局部热区）
    hits.push(HitBox {
        rect,
        action: toggle_action,
        overlay: false,
    });

    // 可选次级安静操作（例如「恢复默认」）
    if let Some((sec_label, sec_act)) = secondary_action {
        let sw = (g.measure_text_width(sec_label, Font::Small) + 14.0).clamp(54.0, 120.0);
        let sh = 24.0;
        let sr = Rect::xywh(right_cursor - sw, cy - sh * 0.5, sw, sh);
        let sec_hov = hovered == Some(&sec_act);
        if sec_hov {
            g.rounded(sr, 6.0, t.row_hover_bg.d2d());
        }
        g.text(
            sec_label,
            sr,
            Font::Small,
            if sec_hov {
                t.link_blue.d2d()
            } else {
                t.text_muted.d2d()
            },
            true,
        );
        hits.push(HitBox {
            rect: sr,
            action: sec_act,
            overlay: false,
        });
        right_cursor = sr.left - 10.0;
    }

    let text_w = (right_cursor - rect.left - pad_x).max(40.0);
    if let Some(sub) = subtitle {
        g.text(
            title,
            Rect::xywh(rect.left + pad_x, cy - 19.0, text_w, 20.0),
            Font::Ui,
            t.text_primary.d2d(),
            false,
        );
        g.text(
            sub,
            Rect::xywh(rect.left + pad_x, cy + 2.0, text_w, 17.0),
            Font::Small,
            t.text_muted.d2d(),
            false,
        );
    } else {
        g.text(
            title,
            Rect::xywh(rect.left + pad_x, rect.top, text_w, rect.bottom - rect.top),
            Font::Ui,
            t.text_primary.d2d(),
            false,
        );
    }

    if show_divider {
        g.line(
            (rect.left + pad_x, rect.bottom),
            (rect.right - pad_x, rect.bottom),
            1.0,
            t.row_divider.d2d(),
        );
    }
}

/// 横排等宽缩略图卡片（Apple Appearance 风格：连续圆角、焦点蓝框与可选「使用中」/副标题）
#[allow(clippy::too_many_arguments)]
pub fn draw_thumbnail_choice(
    g: &Graphics,
    t: &NativeTheme,
    rect: Rect,
    label: &str,
    selected: bool,
    hovered: bool,
    kind: ThumbKind,
    action: Action,
    hits: &mut Vec<HitBox>,
) {
    draw_thumbnail_choice_ex(
        g, t, rect, label, None, selected, hovered, false, kind, action, hits,
    );
}

#[allow(clippy::too_many_arguments)]
pub fn draw_thumbnail_choice_ex(
    g: &Graphics,
    t: &NativeTheme,
    rect: Rect,
    label: &str,
    subtitle: Option<&str>,
    selected: bool,
    hovered: bool,
    pressed: bool,
    kind: ThumbKind,
    action: Action,
    hits: &mut Vec<HitBox>,
) {
    let label_area_h = if subtitle.is_some() { 42.0 } else { 26.0 };
    let thumb_h_raw = (rect.bottom - rect.top - label_area_h).max(52.0);
    let press_pad = if pressed { 1.4 } else { 0.0 };
    let thumb = Rect::xywh(
        rect.left + press_pad,
        rect.top + press_pad,
        (rect.right - rect.left - press_pad * 2.0).max(20.0),
        (thumb_h_raw - press_pad * 2.0).max(20.0),
    );
    let thumb_h = thumb.bottom - thumb.top;

    match kind {
        ThumbKind::LiuliFrosted(light) => {
            let left_c = if light { 0xD6E2F0 } else { 0x2F2A35 };
            let right_c = if light { 0xF3F4F7 } else { 0x15171C };
            let row_c = if light { 0xFFFFFF } else { 0x22252D };
            draw_split_window_thumb(g, thumb, left_c, right_c, row_c, 0x0A84FF, false);
        }
        ThumbKind::LiquidGlass(light) => {
            let left_c = if light { 0xCFE5FA } else { 0x15355C };
            let right_c = if light { 0xF1F5FB } else { 0x101624 };
            let row_c = if light { 0xFFFFFF } else { 0x1D283D };
            draw_split_window_thumb(g, thumb, left_c, right_c, row_c, 0x38BDF8, true);
        }
        ThumbKind::PureBlack => {
            draw_split_window_thumb(g, thumb, 0x0B0C10, 0x000000, 0x14161C, 0x0A84FF, false);
        }
        ThumbKind::ToneLight => {
            draw_split_window_thumb(g, thumb, 0xE6EBF3, 0xF7F8FA, 0xFFFFFF, 0x007AFF, false);
        }
        ThumbKind::ToneDark => {
            draw_split_window_thumb(g, thumb, 0x2B2830, 0x141518, 0x222429, 0x0A84FF, false);
        }
        ThumbKind::ToneAuto => {
            let mid = (thumb.left + thumb.right) * 0.5;
            g.rounded(thumb, 9.0, color(0x16181C, 1.0));
            g.with_clip(
                Rect::xywh(thumb.left, thumb.top, mid - thumb.left, thumb_h),
                || {
                    g.rounded(thumb, 9.0, color(0xF3F5F8, 1.0));
                    g.rounded(
                        Rect::xywh(
                            thumb.left + 8.0,
                            thumb.top + 10.0,
                            mid - thumb.left - 14.0,
                            12.0,
                        ),
                        3.5,
                        color(0xFFFFFF, 1.0),
                    );
                    g.rounded(
                        Rect::xywh(
                            thumb.left + 8.0,
                            thumb.top + 28.0,
                            mid - thumb.left - 18.0,
                            18.0,
                        ),
                        3.5,
                        color(0xE2E8F0, 1.0),
                    );
                },
            );
            g.rounded(
                Rect::xywh(mid + 6.0, thumb.top + 10.0, thumb.right - mid - 14.0, 12.0),
                3.5,
                color(0x262932, 1.0),
            );
            g.rounded(
                Rect::xywh(mid + 6.0, thumb.top + 28.0, thumb.right - mid - 18.0, 18.0),
                3.5,
                color(0x1E2027, 1.0),
            );
            g.line(
                (mid, thumb.top + 2.0),
                (mid, thumb.bottom - 2.0),
                1.0,
                color(0x64748B, 0.35),
            );
        }
        ThumbKind::FormNotch => {
            let stage_bg = if t.is_light {
                color(0xECEFF4, 1.0)
            } else {
                color(0x141720, 1.0)
            };
            g.rounded(thumb, 9.0, stage_bg);
            let nw = ((thumb.right - thumb.left) * 0.48).clamp(72.0, 136.0);
            let cx = (thumb.left + thumb.right) * 0.5;
            let n_rect = Rect::xywh(cx - nw * 0.5, thumb.top + 1.0, nw, 18.0);
            g.rounded(n_rect, 7.0, color(0x0B0D12, 1.0));
            g.border_width(n_rect, 7.0, 1.0, color(0x60A5FA, 0.45));
            g.fill_circle(n_rect.left + 12.0, thumb.top + 10.0, 3.0, t.accent.d2d());
            g.rounded(
                Rect::xywh(n_rect.right - 28.0, thumb.top + 8.0, 18.0, 4.0),
                2.0,
                color(0xE2E8F0, 0.72),
            );
        }
        ThumbKind::FormCapsule => {
            let stage_bg = if t.is_light {
                color(0xECEFF4, 1.0)
            } else {
                color(0x141720, 1.0)
            };
            g.rounded(thumb, 9.0, stage_bg);
            let nw = ((thumb.right - thumb.left) * 0.48).clamp(72.0, 136.0);
            let cx = (thumb.left + thumb.right) * 0.5;
            let c_rect = Rect::xywh(cx - nw * 0.5, thumb.top + 18.0, nw, 20.0);
            g.soft_shadow_rounded(c_rect, 10.0, 2.0, 0.16);
            g.rounded(c_rect, 10.0, color(0x0B0D12, 1.0));
            g.border_width(c_rect, 10.0, 1.0, color(0x60A5FA, 0.45));
            g.fill_circle(c_rect.left + 12.0, c_rect.top + 10.0, 3.2, t.accent.d2d());
            g.rounded(
                Rect::xywh(c_rect.left + 22.0, c_rect.top + 8.0, nw - 34.0, 4.0),
                2.0,
                color(0xE2E8F0, 0.75),
            );
        }
    }

    if pressed {
        g.rounded(thumb, 9.0, t.pressed_overlay.d2d());
    }

    if selected {
        g.border_width(
            Rect::xywh(
                thumb.left - 1.5,
                thumb.top - 1.5,
                thumb.right - thumb.left + 3.0,
                thumb_h + 3.0,
            ),
            10.5,
            2.5,
            t.accent.with_alpha(0.22).d2d(),
        );
    }
    let border_col = if selected {
        t.accent.d2d()
    } else if hovered {
        t.text_muted.d2d()
    } else {
        t.control_border.d2d()
    };
    g.border_width(thumb, 9.0, if selected { 2.0 } else { 1.0 }, border_col);

    // 底部标签（选中态以语义蓝高亮，可选单行说明）
    g.text(
        label,
        Rect::xywh(rect.left, thumb.bottom + 6.0, rect.right - rect.left, 18.0),
        Font::Small,
        if selected {
            t.link_blue.d2d()
        } else {
            t.text_primary.d2d()
        },
        true,
    );
    if let Some(sub) = subtitle {
        g.text(
            sub,
            Rect::xywh(
                rect.left + 4.0,
                thumb.bottom + 24.0,
                (rect.right - rect.left - 8.0).max(20.0),
                16.0,
            ),
            Font::MicroMono,
            t.text_muted.d2d(),
            true,
        );
    }

    hits.push(HitBox {
        rect,
        action,
        overlay: false,
    });
}

#[derive(Clone, Copy)]
pub enum ThumbKind {
    LiuliFrosted(bool),
    LiquidGlass(bool),
    PureBlack,
    ToneLight,
    ToneDark,
    ToneAuto,
    FormNotch,
    FormCapsule,
}

fn draw_split_window_thumb(
    g: &Graphics,
    thumb: Rect,
    left_rgb: u32,
    right_rgb: u32,
    card_rgb: u32,
    accent_rgb: u32,
    liquid_rim: bool,
) {
    let w = thumb.right - thumb.left;
    let h = thumb.bottom - thumb.top;
    let split = thumb.left + w * 0.30;
    g.rounded(thumb, 9.0, color(right_rgb, 1.0));
    g.with_clip(
        Rect::xywh(thumb.left, thumb.top, split - thumb.left, h),
        || {
            g.rounded(thumb, 9.0, color(left_rgb, 1.0));
            g.rounded(
                Rect::xywh(
                    thumb.left + 6.0,
                    thumb.top + 10.0,
                    split - thumb.left - 12.0,
                    6.0,
                ),
                3.0,
                color(accent_rgb, 0.85),
            );
            g.rounded(
                Rect::xywh(
                    thumb.left + 6.0,
                    thumb.top + 21.0,
                    split - thumb.left - 16.0,
                    4.0,
                ),
                2.0,
                color(0x94A3B8, 0.45),
            );
            g.rounded(
                Rect::xywh(
                    thumb.left + 6.0,
                    thumb.top + 30.0,
                    split - thumb.left - 14.0,
                    4.0,
                ),
                2.0,
                color(0x94A3B8, 0.35),
            );
        },
    );
    // 右侧卡片条
    let rx = split + 7.0;
    let rw = (thumb.right - rx - 7.0).max(10.0);
    g.rounded(
        Rect::xywh(rx, thumb.top + 10.0, rw, 15.0),
        4.0,
        color(card_rgb, 1.0),
    );
    g.rounded(
        Rect::xywh(rx, thumb.top + 30.0, rw, 22.0),
        4.0,
        color(card_rgb, 1.0),
    );
    if liquid_rim {
        g.border_width(
            Rect::xywh(rx, thumb.top + 10.0, rw, 15.0),
            4.0,
            0.8,
            color(0xBAE6FD, 0.45),
        );
        g.border_width(
            Rect::xywh(rx, thumb.top + 30.0, rw, 22.0),
            4.0,
            0.8,
            color(0xBAE6FD, 0.45),
        );
    }
    g.fill_circle(rx + rw - 8.0, thumb.top + 17.5, 2.6, color(accent_rgb, 1.0));
}

/// Apple macOS 风格单行开关行（立体微影开关 + 按压微拉长形变）
#[allow(clippy::too_many_arguments)]
pub fn draw_toggle_row(
    g: &Graphics,
    t: &NativeTheme,
    rect: Rect,
    title: &str,
    subtitle: Option<&str>,
    progress: f32,
    hovered: bool,
    show_divider: bool,
    action: Action,
    hits: &mut Vec<HitBox>,
) {
    draw_toggle_row_ex(
        g,
        t,
        rect,
        title,
        subtitle,
        progress,
        hovered,
        false,
        0.0,
        show_divider,
        action,
        hits,
    );
}

#[allow(clippy::too_many_arguments)]
pub fn draw_toggle_row_ex(
    g: &Graphics,
    t: &NativeTheme,
    rect: Rect,
    title: &str,
    subtitle: Option<&str>,
    progress: f32,
    hovered: bool,
    pressed: bool,
    extra_right_reserve: f32,
    show_divider: bool,
    action: Action,
    hits: &mut Vec<HitBox>,
) {
    if pressed || hovered {
        g.rounded(
            Rect::xywh(
                rect.left + 4.0,
                rect.top + 3.0,
                rect.right - rect.left - 8.0,
                rect.bottom - rect.top - 6.0,
            ),
            8.0,
            if pressed {
                t.pressed_overlay.d2d()
            } else {
                t.row_hover_bg.d2d()
            },
        );
    }
    let pad_x = 16.0;
    let sw_w = 40.0;
    let sw_h = 22.0;
    let text_w =
        (rect.right - rect.left - pad_x * 2.0 - sw_w - 16.0 - extra_right_reserve).max(40.0);
    if let Some(sub) = subtitle {
        let mid = (rect.top + rect.bottom) * 0.5;
        g.text(
            title,
            Rect::xywh(rect.left + pad_x, mid - 19.0, text_w, 20.0),
            Font::Ui,
            t.text_primary.d2d(),
            false,
        );
        g.text(
            sub,
            Rect::xywh(rect.left + pad_x, mid + 2.0, text_w, 17.0),
            Font::Small,
            t.text_muted.d2d(),
            false,
        );
    } else {
        g.text(
            title,
            Rect::xywh(rect.left + pad_x, rect.top, text_w, rect.bottom - rect.top),
            Font::Ui,
            t.text_primary.d2d(),
            false,
        );
    }

    let sw_x = rect.right - pad_x - sw_w;
    let sw_y = (rect.top + rect.bottom - sw_h) * 0.5;
    let p = progress.clamp(0.0, 1.0);
    let track_col = t.toggle_off_bg.lerp(t.accent, p);
    g.rounded(
        Rect::xywh(sw_x, sw_y, sw_w, sw_h),
        sw_h * 0.5,
        track_col.d2d(),
    );
    // Apple Tahoe 质感圆钮：带极轻立体底影，按下时朝目标方向微拉长
    let knob_d = 18.0;
    let stretch = if pressed { 3.2 } else { 0.0 };
    let knob_w = knob_d + stretch;
    let travel = sw_w - 4.0 - knob_w;
    let knob_x = sw_x + 2.0 + p * travel;
    let knob_y = sw_y + 2.0;
    let knob_rect = Rect::xywh(knob_x, knob_y, knob_w, knob_d);
    g.soft_shadow_rounded(knob_rect, knob_d * 0.5, 1.0, 0.22);
    g.rounded(knob_rect, knob_d * 0.5, t.toggle_knob.d2d());

    if show_divider {
        g.line(
            (rect.left + pad_x, rect.bottom),
            (rect.right - pad_x, rect.bottom),
            1.0,
            t.row_divider.d2d(),
        );
    }
    hits.push(HitBox {
        rect,
        action,
        overlay: false,
    });
}

/// Apple macOS 风格弹窗选择行（Pop-Up Button：自适应内容宽度 + 双上下箭头 ⌃⌄）
#[allow(clippy::too_many_arguments)]
pub fn draw_dropdown_row(
    g: &Graphics,
    t: &NativeTheme,
    rect: Rect,
    title: &str,
    subtitle: Option<&str>,
    value_label: &str,
    dropdown_id: DropdownId,
    is_open: bool,
    hovered: bool,
    show_divider: bool,
    hits: &mut Vec<HitBox>,
) {
    let pad_x = 16.0;
    let row_w = (rect.right - rect.left - pad_x * 2.0).max(160.0);
    let measured = g.measure_text_width(value_label, Font::Small);
    let box_w = (measured + 38.0).clamp(112.0, (row_w * 0.48).clamp(150.0, 232.0));
    let box_h = 30.0;
    let box_rect = Rect::xywh(
        rect.right - pad_x - box_w,
        (rect.top + rect.bottom - box_h) * 0.5,
        box_w,
        box_h,
    );
    let text_w = (box_rect.left - rect.left - pad_x - 14.0).max(40.0);
    if let Some(sub) = subtitle {
        let mid = (rect.top + rect.bottom) * 0.5;
        g.text(
            title,
            Rect::xywh(rect.left + pad_x, mid - 19.0, text_w, 20.0),
            Font::Ui,
            t.text_primary.d2d(),
            false,
        );
        g.text(
            sub,
            Rect::xywh(rect.left + pad_x, mid + 2.0, text_w, 17.0),
            Font::Small,
            t.text_muted.d2d(),
            false,
        );
    } else {
        g.text(
            title,
            Rect::xywh(rect.left + pad_x, rect.top, text_w, rect.bottom - rect.top),
            Font::Ui,
            t.text_primary.d2d(),
            false,
        );
    }

    let bg = if is_open || hovered {
        t.control_hover_bg
    } else {
        t.control_bg
    };
    if t.is_light && !is_open {
        g.soft_shadow_rounded(box_rect, 7.0, 0.8, 0.04);
    }
    g.rounded(box_rect, 7.0, bg.d2d());
    g.border_width(
        box_rect,
        7.0,
        if is_open { 1.4 } else { 1.0 },
        if is_open {
            t.accent.d2d()
        } else {
            t.control_border.d2d()
        },
    );
    g.text(
        value_label,
        Rect::xywh(box_rect.left + 11.0, box_rect.top, box_w - 32.0, box_h),
        Font::Small,
        t.text_primary.d2d(),
        false,
    );
    // macOS Pop-Up Button 标志性双上下箭头（⌃⌄）
    let ax = box_rect.right - 13.0;
    let ay = (box_rect.top + box_rect.bottom) * 0.5;
    let ac = if is_open {
        t.link_blue.d2d()
    } else {
        t.text_secondary.d2d()
    };
    g.line((ax - 3.0, ay - 1.8), (ax, ay - 4.8), 1.2, ac);
    g.line((ax, ay - 4.8), (ax + 3.0, ay - 1.8), 1.2, ac);
    g.line((ax - 3.0, ay + 1.8), (ax, ay + 4.8), 1.2, ac);
    g.line((ax, ay + 4.8), (ax + 3.0, ay + 1.8), 1.2, ac);

    if show_divider {
        g.line(
            (rect.left + pad_x, rect.bottom),
            (rect.right - pad_x, rect.bottom),
            1.0,
            t.row_divider.d2d(),
        );
    }
    hits.push(HitBox {
        rect: box_rect,
        action: Action::OpenDropdown(dropdown_id, box_rect),
        overlay: false,
    });
}

/// Apple 风格单行右侧操作按钮行（真实文本测宽 + WCAG 主按钮色）
#[allow(clippy::too_many_arguments)]
pub fn draw_action_row(
    g: &Graphics,
    t: &NativeTheme,
    rect: Rect,
    title: &str,
    subtitle: Option<&str>,
    btn_label: &str,
    primary: bool,
    hovered: bool,
    show_divider: bool,
    action: Action,
    hits: &mut Vec<HitBox>,
) {
    let pad_x = 16.0;
    let btn_w = (g.measure_text_width(btn_label, Font::Small) + 26.0).clamp(68.0, 180.0);
    let btn_h = 30.0;
    let btn_rect = Rect::xywh(
        rect.right - pad_x - btn_w,
        (rect.top + rect.bottom - btn_h) * 0.5,
        btn_w,
        btn_h,
    );
    let text_w = (btn_rect.left - rect.left - pad_x - 14.0).max(40.0);
    if let Some(sub) = subtitle {
        let mid = (rect.top + rect.bottom) * 0.5;
        g.text(
            title,
            Rect::xywh(rect.left + pad_x, mid - 19.0, text_w, 20.0),
            Font::Ui,
            t.text_primary.d2d(),
            false,
        );
        g.text(
            sub,
            Rect::xywh(rect.left + pad_x, mid + 2.0, text_w, 17.0),
            Font::Small,
            t.text_muted.d2d(),
            false,
        );
    } else {
        g.text(
            title,
            Rect::xywh(rect.left + pad_x, rect.top, text_w, rect.bottom - rect.top),
            Font::Ui,
            t.text_primary.d2d(),
            false,
        );
    }

    draw_compact_button(g, t, btn_rect, btn_label, primary, hovered, action, hits);

    if show_divider {
        g.line(
            (rect.left + pad_x, rect.bottom),
            (rect.right - pad_x, rect.bottom),
            1.0,
            t.row_divider.d2d(),
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_compact_button(
    g: &Graphics,
    t: &NativeTheme,
    rect: Rect,
    label: &str,
    primary: bool,
    hovered: bool,
    action: Action,
    hits: &mut Vec<HitBox>,
) {
    draw_compact_button_ex(g, t, rect, label, primary, hovered, false, action, hits);
}

#[allow(clippy::too_many_arguments)]
pub fn draw_compact_button_ex(
    g: &Graphics,
    t: &NativeTheme,
    rect: Rect,
    label: &str,
    primary: bool,
    hovered: bool,
    pressed: bool,
    action: Action,
    hits: &mut Vec<HitBox>,
) {
    let draw_r = if pressed {
        Rect {
            left: rect.left + 0.8,
            top: rect.top + 0.8,
            right: (rect.right - 0.8).max(rect.left + 2.0),
            bottom: (rect.bottom - 0.8).max(rect.top + 2.0),
        }
    } else {
        rect
    };
    let bg = if primary {
        if pressed {
            t.accent_fill.lerp(Rgba::rgb(0x000000), 0.14)
        } else if hovered {
            t.accent_fill.lerp(Rgba::rgb(0xFFFFFF), 0.10)
        } else {
            t.accent_fill
        }
    } else if pressed {
        t.control_bg
            .lerp(Rgba::rgb(0x000000), if t.is_light { 0.08 } else { 0.16 })
    } else if hovered {
        t.control_hover_bg
    } else {
        t.control_bg
    };
    if t.is_light && !primary && !pressed {
        g.soft_shadow_rounded(draw_r, 7.0, 0.8, 0.04);
    }
    g.rounded(draw_r, 7.0, bg.d2d());
    if !primary {
        g.border_width(draw_r, 7.0, 1.0, t.control_border.d2d());
    }
    g.text(
        label,
        draw_r,
        Font::Small,
        if primary {
            color(0xFFFFFF, 1.0)
        } else {
            t.text_primary.d2d()
        },
        true,
    );
    hits.push(HitBox {
        rect,
        action,
        overlay: false,
    });
}

/// Apple macOS 风格滑块行：宽裕空间采用经典同行右置布局（左标题 · 中右精致轨道与纯白微影圆钮 · 右对齐等宽读数）。
#[allow(clippy::too_many_arguments)]
pub fn draw_slider_row(
    g: &Graphics,
    t: &NativeTheme,
    rect: Rect,
    title: &str,
    value_text: &str,
    norm: f32,
    slider_id: SliderId,
    show_divider: bool,
    hits: &mut Vec<HitBox>,
) {
    draw_slider_row_ex(
        g,
        t,
        rect,
        title,
        value_text,
        norm,
        slider_id,
        false,
        show_divider,
        hits,
    );
}

#[allow(clippy::too_many_arguments)]
pub fn draw_slider_row_ex(
    g: &Graphics,
    t: &NativeTheme,
    rect: Rect,
    title: &str,
    value_text: &str,
    norm: f32,
    slider_id: SliderId,
    active_drag: bool,
    show_divider: bool,
    hits: &mut Vec<HitBox>,
) {
    draw_slider_row_fluid(
        g,
        t,
        rect,
        title,
        value_text,
        norm,
        slider_id,
        if active_drag { 1.0 } else { 0.0 },
        show_divider,
        hits,
    );
}

/// 带 Apple 流体拖拽弹簧反馈的滑块行（拇指微放大、柔蓝光环与上方等宽数值微胶囊）。
#[allow(clippy::too_many_arguments)]
pub fn draw_slider_row_fluid(
    g: &Graphics,
    t: &NativeTheme,
    rect: Rect,
    title: &str,
    value_text: &str,
    norm: f32,
    slider_id: SliderId,
    drag_t: f32,
    show_divider: bool,
    hits: &mut Vec<HitBox>,
) {
    let pad_x = 16.0;
    let inner_w = (rect.right - rect.left - pad_x * 2.0).max(120.0);
    let n = norm.clamp(0.0, 1.0);
    let dt = drag_t.clamp(0.0, 1.0);
    let active_drag = dt > 0.08;
    let val_w = (g.measure_text_width(value_text, Font::Mono) + 8.0).clamp(52.0, 96.0);
    let use_inline = inner_w >= 410.0;
    let track_h = 4.0 + dt * 1.0;

    let (track, ky) = if use_inline {
        let cy = (rect.top + rect.bottom) * 0.5;
        let track_w = (inner_w * 0.36).clamp(136.0, 220.0);
        let val_rect = Rect::xywh(rect.right - pad_x - val_w, cy - 10.0, val_w, 20.0);
        let track_r = val_rect.left - 14.0;
        let track_l = track_r - track_w;
        let title_w = (track_l - (rect.left + pad_x) - 14.0).max(60.0);
        g.text(
            title,
            Rect::xywh(rect.left + pad_x, rect.top, title_w, rect.bottom - rect.top),
            Font::Ui,
            t.text_primary.d2d(),
            false,
        );
        g.text_right(
            value_text,
            val_rect,
            Font::Mono,
            t.text_secondary.lerp(t.link_blue, dt).d2d(),
        );
        (
            Rect::xywh(track_l, cy - track_h * 0.5, track_w, track_h),
            cy,
        )
    } else {
        let top_y = rect.top + 8.0;
        g.text(
            title,
            Rect::xywh(
                rect.left + pad_x,
                top_y,
                (inner_w - val_w - 8.0).max(40.0),
                18.0,
            ),
            Font::Ui,
            t.text_primary.d2d(),
            false,
        );
        g.text_right(
            value_text,
            Rect::xywh(rect.right - pad_x - val_w, top_y, val_w, 18.0),
            Font::Mono,
            t.text_secondary.lerp(t.link_blue, dt).d2d(),
        );
        let ty = rect.bottom - 15.0;
        (
            Rect::xywh(rect.left + pad_x, ty - dt * 0.5, inner_w, track_h),
            ty + 2.0,
        )
    };

    let tw = (track.right - track.left).max(1.0);
    g.rounded(track, track_h * 0.5, t.slider_track.d2d());
    if n > 0.002 {
        let fill_w = (tw * n).max(3.5);
        g.rounded(
            Rect::xywh(track.left, track.top, fill_w, track_h),
            track_h * 0.5,
            t.accent.d2d(),
        );
    }
    let kx = track.left + tw * n;
    let kr = 7.4 + dt * 1.6;
    if dt > 0.02 {
        g.fill_circle(kx, ky, kr + 4.0 * dt, t.accent.with_alpha(0.18 * dt).d2d());
    }
    let knob_r = Rect::xywh(kx - kr, ky - kr, kr * 2.0, kr * 2.0);
    g.soft_shadow_rounded(
        knob_r,
        kr,
        1.2 + dt * 0.8,
        if t.is_light {
            0.20 + dt * 0.08
        } else {
            0.38 + dt * 0.12
        },
    );
    g.fill_circle(kx, ky, kr, t.toggle_knob.d2d());
    g.stroke_circle(
        kx,
        ky,
        kr,
        0.8 + dt * 0.7,
        if active_drag {
            t.accent.with_alpha(0.35 + 0.65 * dt).d2d()
        } else if t.is_light {
            color(0x0F172A, 0.14)
        } else {
            color(0xFFFFFF, 0.20)
        },
    );

    // 拖拽期拇指上方浮出紧凑等宽数值微胶囊（自动夹紧在行边界内）
    if dt > 0.08 {
        let pill_w = (g.measure_text_width(value_text, Font::MicroMono) + 14.0).clamp(40.0, 92.0);
        let pill_h = 18.0;
        let pill_x = (kx - pill_w * 0.5).clamp(rect.left + 8.0, rect.right - 8.0 - pill_w);
        let pill_y = (ky - kr - pill_h - 3.0 - 2.0 * dt).max(rect.top - 12.0);
        let pill_r = Rect::xywh(pill_x, pill_y, pill_w, pill_h);
        g.rounded(
            pill_r,
            9.0,
            if t.is_light {
                color(0x1D1D1F, 0.88 * dt)
            } else {
                color(0xF5F5F7, 0.92 * dt)
            },
        );
        g.text(
            value_text,
            pill_r,
            Font::MicroMono,
            if t.is_light {
                color(0xFFFFFF, dt)
            } else {
                color(0x111318, dt)
            },
            true,
        );
    }

    if show_divider {
        g.line(
            (rect.left + pad_x, rect.bottom),
            (rect.right - pad_x, rect.bottom),
            1.0,
            t.row_divider.d2d(),
        );
    }
    hits.push(HitBox {
        rect: Rect::xywh(track.left - 8.0, ky - 14.0, tw + 16.0, 28.0),
        action: Action::Slider(slider_id),
        overlay: false,
    });
}

/// 顶层浮动下拉菜单（自适应最长选项宽度、支持键盘高亮、垂直边缘渐变模糊与弹簧展开）
pub fn dropdown_viewport_height(win_h: f32) -> f32 {
    (win_h - 60.0).clamp(80.0, 272.0)
}

pub fn dropdown_max_scroll(item_count: usize, win_h: f32) -> f32 {
    let total_h = item_count as f32 * 32.0 + 12.0;
    let max_h = dropdown_viewport_height(win_h);
    (total_h - max_h).max(0.0)
}

pub fn draw_dropdown_popup(
    g: &Graphics,
    t: &NativeTheme,
    popup: &OpenDropdownState,
    open_t: f32,
    win_h: f32,
    hovered: Option<&Action>,
    hits: &mut Vec<HitBox>,
) -> Rect {
    let ease = open_t.clamp(0.04, 1.0);
    let row_h = 32.0;
    let pad = 6.0;
    let total_h = popup.options.len() as f32 * row_h + pad * 2.0;
    let max_h = dropdown_viewport_height(win_h);
    let full_h = total_h.min(max_h);
    let h = (full_h * ease).max(20.0);
    let longest_opt = popup
        .options
        .iter()
        .map(|o| g.measure_text_width(&o.label, Font::Small) + 42.0)
        .fold(168.0_f32, f32::max);
    let w = (popup.anchor.right - popup.anchor.left)
        .max(longest_opt)
        .clamp(168.0, 348.0);
    let x = (popup.anchor.right - w).max(220.0);
    let open_upward = popup.anchor.bottom + 4.0 + full_h > win_h - 14.0;
    let base_y = if open_upward {
        (popup.anchor.top - full_h - 4.0).max(42.0)
    } else {
        popup.anchor.bottom + 4.0
    };
    let y = if open_upward {
        base_y + (full_h - h) + (1.0 - ease) * 4.0
    } else {
        base_y - (1.0 - ease) * 4.0
    };
    let menu_rect = Rect::xywh(x, y, w, h);

    // 柔和两层阴影 + 10dp Apple 浮层菜单本体
    g.soft_shadow_rounded(
        menu_rect,
        10.0,
        4.0,
        (if t.is_light { 0.16 } else { 0.44 }) * ease,
    );
    g.rounded(
        menu_rect,
        10.0,
        t.popup_bg.with_alpha(t.popup_bg.a * ease).d2d(),
    );
    g.border_width(
        menu_rect,
        10.0,
        1.0,
        t.popup_border.with_alpha(t.popup_border.a * ease).d2d(),
    );

    let inner = Rect::xywh(x + pad, y + pad, w - pad * 2.0, (h - pad * 2.0).max(1.0));
    let scrollable = total_h > max_h + 1.0;
    let top_fade = if scrollable && popup.scroll > 1.0 {
        14.0
    } else {
        0.0
    };
    let bot_fade = if scrollable && popup.scroll < (total_h - full_h - 1.0) {
        14.0
    } else {
        0.0
    };
    g.with_vertical_fade_clip(inner, top_fade, bot_fade, || {
        for (idx, opt) in popup.options.iter().enumerate() {
            let ry = inner.top + idx as f32 * row_h - popup.scroll;
            if ry + row_h < inner.top || ry > inner.bottom {
                continue;
            }
            let r = Rect::xywh(inner.left, ry, inner.right - inner.left, row_h);
            let act = Action::SelectDropdownOption(popup.id, idx);
            let is_hov = hovered == Some(&act) || popup.active_idx == Some(idx);
            if opt.selected {
                g.rounded(r, 6.0, t.accent_soft.d2d());
            } else if is_hov {
                g.rounded(r, 6.0, t.row_hover_bg.d2d());
            }
            g.text(
                &opt.label,
                Rect::xywh(r.left + 10.0, r.top, r.right - r.left - 30.0, row_h),
                Font::Small,
                if opt.selected {
                    t.link_blue.d2d()
                } else {
                    t.text_primary.d2d()
                },
                false,
            );
            if opt.selected {
                let cx = r.right - 14.0;
                let cy = (r.top + r.bottom) * 0.5;
                g.line((cx - 3.5, cy), (cx - 1.0, cy + 2.8), 1.5, t.accent.d2d());
                g.line(
                    (cx - 1.0, cy + 2.8),
                    (cx + 4.0, cy - 2.8),
                    1.5,
                    t.accent.d2d(),
                );
            }
            let hit_rect = Rect {
                left: r.left,
                top: r.top.max(inner.top),
                right: r.right,
                bottom: r.bottom.min(inner.bottom),
            };
            if hit_rect.bottom > hit_rect.top {
                hits.push(HitBox {
                    rect: hit_rect,
                    action: act,
                    overlay: true,
                });
            }
        }
    });

    menu_rect
}

pub fn draw_inline_editor_drawer(
    g: &Graphics,
    t: &NativeTheme,
    rect: Rect,
    editor: &InlineEditorState,
    hovered: Option<&Action>,
    show_divider: bool,
    hits: &mut Vec<HitBox>,
) {
    let pad_x = 16.0;
    let bg = if t.is_light {
        Rgba::hex(0x0F172A, 0.025)
    } else {
        Rgba::hex(0x000000, 0.18)
    };
    g.fill_rect(rect, bg.d2d());

    let save_w = 58.0;
    let cancel_w = 54.0;
    let btn_gap = 8.0;
    let btn_h = 32.0;
    let top_y = rect.top + 12.0;
    let cancel_rect = Rect::xywh(rect.right - pad_x - cancel_w, top_y, cancel_w, btn_h);
    let save_rect = Rect::xywh(cancel_rect.left - btn_gap - save_w, top_y, save_w, btn_h);
    let input_w = (save_rect.left - btn_gap - (rect.left + pad_x)).max(120.0);
    let input_rect = Rect::xywh(rect.left + pad_x, top_y, input_w, btn_h);

    g.rounded(input_rect, 7.5, t.control_bg.d2d());
    g.border_width(
        Rect::xywh(
            input_rect.left - 1.5,
            input_rect.top - 1.5,
            input_w + 3.0,
            btn_h + 3.0,
        ),
        9.0,
        2.0,
        t.accent.with_alpha(0.22).d2d(),
    );
    g.border_width(input_rect, 7.5, 1.35, t.accent.d2d());

    let reveal_w = if editor.is_password { 44.0 } else { 0.0 };
    let text_rect = Rect::xywh(
        input_rect.left + 10.0,
        input_rect.top,
        (input_w - 20.0 - reveal_w).max(40.0),
        btn_h,
    );
    let avail_w = (text_rect.right - text_rect.left - 4.0).max(24.0);

    let chars: Vec<char> = editor.value.chars().collect();
    let cursor_chars = editor.cursor.min(chars.len());
    let display_chars: Vec<char> = if editor.is_password && !editor.reveal_password {
        vec!['•'; chars.len()]
    } else {
        chars
    };
    let text_font = if editor.is_password && !editor.reveal_password {
        Font::Small
    } else {
        Font::Mono
    };

    editor.text_left_dp.set(text_rect.left);
    editor.text_bottom_dp.set(input_rect.bottom);

    if display_chars.is_empty() {
        editor.visible_start.set(0);
        g.text(
            editor.placeholder,
            text_rect,
            Font::Small,
            t.text_muted.d2d(),
            false,
        );
        g.line(
            (text_rect.left + 1.0, input_rect.top + 8.0),
            (text_rect.left + 1.0, input_rect.bottom - 8.0),
            1.4,
            t.accent.d2d(),
        );
    } else {
        // 使用二分查找 + 缓存的真实 DirectWrite 测宽计算可见切片（O(log N)，编辑长密钥/提示词零卡顿）
        let prefix_limit = (avail_w - 10.0).max(12.0);
        let mut lo = 0usize;
        let mut hi = cursor_chars;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let s: String = display_chars[mid..cursor_chars].iter().collect();
            if g.measure_text_width(&s, text_font) > prefix_limit {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        let start = lo;
        let mut elo = cursor_chars;
        let mut ehi = display_chars.len();
        while elo < ehi {
            let mid = elo + (ehi - elo).div_ceil(2);
            let s: String = display_chars[start..mid].iter().collect();
            if g.measure_text_width(&s, text_font) <= avail_w {
                elo = mid;
            } else {
                ehi = mid - 1;
            }
        }
        let end = elo.max(cursor_chars);
        editor.visible_start.set(start);
        let visible: String = display_chars[start..end].iter().collect();
        let before_cursor: String = display_chars[start..cursor_chars].iter().collect();
        g.text(&visible, text_rect, text_font, t.text_primary.d2d(), false);
        let cursor_px = g.measure_text_width(&before_cursor, text_font);
        let cx = (text_rect.left + cursor_px).clamp(text_rect.left + 1.0, text_rect.right - 2.0);
        g.line(
            (cx, input_rect.top + 8.0),
            (cx, input_rect.bottom - 8.0),
            1.4,
            t.accent.d2d(),
        );
    }

    hits.push(HitBox {
        rect: Rect::xywh(
            input_rect.left,
            input_rect.top,
            (input_w - reveal_w).max(40.0),
            btn_h,
        ),
        action: Action::FocusInlineInput,
        overlay: false,
    });

    if editor.is_password {
        let rev_rect = Rect::xywh(input_rect.right - 42.0, top_y + 4.0, 36.0, 24.0);
        let rev_hov = hovered == Some(&Action::ToggleInlinePasswordReveal);
        if rev_hov {
            g.rounded(rev_rect, 5.0, t.row_hover_bg.d2d());
        }
        g.text(
            if editor.reveal_password {
                "隐藏"
            } else {
                "显示"
            },
            rev_rect,
            Font::Small,
            t.link_blue.d2d(),
            true,
        );
        hits.push(HitBox {
            rect: rev_rect,
            action: Action::ToggleInlinePasswordReveal,
            overlay: false,
        });
    }

    draw_compact_button(
        g,
        t,
        save_rect,
        "保存",
        true,
        hovered == Some(&Action::CommitInlineEdit),
        Action::CommitInlineEdit,
        hits,
    );
    draw_compact_button(
        g,
        t,
        cancel_rect,
        "取消",
        false,
        hovered == Some(&Action::CancelInlineEdit),
        Action::CancelInlineEdit,
        hits,
    );

    g.text(
        editor.hint,
        Rect::xywh(
            rect.left + pad_x,
            top_y + btn_h + 8.0,
            rect.right - rect.left - pad_x * 2.0,
            18.0,
        ),
        Font::Small,
        t.text_muted.d2d(),
        false,
    );

    if show_divider {
        g.line(
            (rect.left + pad_x, rect.bottom),
            (rect.right - pad_x, rect.bottom),
            1.0,
            t.row_divider.d2d(),
        );
    }
}

pub fn draw_qr_matrix(g: &Graphics, rect: Rect, size: usize, modules: &[bool]) {
    g.rounded(rect, 8.0, color(0xFFFFFF, 1.0));
    if size == 0 || modules.len() < size * size {
        return;
    }
    let side = (rect.right - rect.left).min(rect.bottom - rect.top);
    let cell = (side / (size + 4) as f32).max(1.0);
    let ox = rect.left + (rect.right - rect.left - cell * size as f32) * 0.5;
    let oy = rect.top + (rect.bottom - rect.top - cell * size as f32) * 0.5;
    let ink = color(0x0F172A, 1.0);
    for row in 0..size {
        for col in 0..size {
            if modules[row * size + col] {
                g.fill_rect(
                    Rect::xywh(
                        ox + col as f32 * cell,
                        oy + row as f32 * cell,
                        cell + 0.15,
                        cell + 0.15,
                    ),
                    ink,
                );
            }
        }
    }
}
