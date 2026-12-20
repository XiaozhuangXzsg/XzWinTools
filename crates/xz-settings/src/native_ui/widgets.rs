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
}

pub const INLINE_EDITOR_HEIGHT: f32 = 82.0;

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
        Rect::xywh(x + 2.0, y, w - 4.0, 20.0),
        Font::Small,
        t.text_secondary.d2d(),
        false,
    );
}

pub fn draw_card_frame(g: &Graphics, t: &NativeTheme, rect: Rect) {
    g.rounded(rect, 10.0, t.card_bg.d2d());
    if t.card_border.a > 0.005 {
        g.border_width(rect, 10.0, 1.0, t.card_border.d2d());
    }
}

/// 横排缩略图卡片（对标参考图「界面模式 / 外观设置」：蓝框选中 + 居中下方标签）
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
    let thumb_h = (rect.bottom - rect.top - 24.0).max(48.0);
    let thumb = Rect::xywh(rect.left, rect.top, rect.right - rect.left, thumb_h);

    match kind {
        ThumbKind::LiuliFrosted(light) => {
            let left_c = if light { 0xD6E2F0 } else { 0x2F2A33 };
            let right_c = if light { 0xF5F6F8 } else { 0x15171B };
            let row_c = if light { 0xFFFFFF } else { 0x22242A };
            draw_split_window_thumb(g, thumb, left_c, right_c, row_c, 0x1677FF, false);
        }
        ThumbKind::LiquidGlass(light) => {
            let left_c = if light { 0xCFE5FA } else { 0x15355C };
            let right_c = if light { 0xF3F7FD } else { 0x101624 };
            let row_c = if light { 0xFFFFFF } else { 0x1D283D };
            draw_split_window_thumb(g, thumb, left_c, right_c, row_c, 0x38BDF8, true);
        }
        ThumbKind::PureBlack => {
            draw_split_window_thumb(g, thumb, 0x0B0C10, 0x000000, 0x14161C, 0x3B82F6, false);
        }
        ThumbKind::ToneLight => {
            draw_split_window_thumb(g, thumb, 0xE6EBF3, 0xF7F8FA, 0xFFFFFF, 0x1677FF, false);
        }
        ThumbKind::ToneDark => {
            draw_split_window_thumb(g, thumb, 0x2B2830, 0x141518, 0x222429, 0x1677FF, false);
        }
        ThumbKind::ToneAuto => {
            // 左浅右深对半拼接，还原参考图「跟随系统」缩略图
            let mid = (thumb.left + thumb.right) * 0.5;
            g.rounded(thumb, 7.0, color(0x16181C, 1.0));
            g.with_clip(
                Rect::xywh(thumb.left, thumb.top, mid - thumb.left, thumb_h),
                || {
                    g.rounded(thumb, 7.0, color(0xF3F5F8, 1.0));
                    g.rounded(
                        Rect::xywh(
                            thumb.left + 8.0,
                            thumb.top + 10.0,
                            mid - thumb.left - 14.0,
                            12.0,
                        ),
                        3.0,
                        color(0xFFFFFF, 1.0),
                    );
                    g.rounded(
                        Rect::xywh(
                            thumb.left + 8.0,
                            thumb.top + 28.0,
                            mid - thumb.left - 18.0,
                            18.0,
                        ),
                        3.0,
                        color(0xE2E8F0, 1.0),
                    );
                },
            );
            g.rounded(
                Rect::xywh(mid + 6.0, thumb.top + 10.0, thumb.right - mid - 14.0, 12.0),
                3.0,
                color(0x262932, 1.0),
            );
            g.rounded(
                Rect::xywh(mid + 6.0, thumb.top + 28.0, thumb.right - mid - 18.0, 18.0),
                3.0,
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
            g.rounded(thumb, 7.0, color(0x181B22, 1.0));
            let nw = (thumb.right - thumb.left) * 0.56;
            let cx = (thumb.left + thumb.right) * 0.5;
            g.rounded(
                Rect::xywh(cx - nw * 0.5, thumb.top + 1.0, nw, 15.0),
                6.0,
                color(0x0B0D12, 1.0),
            );
            g.border_width(
                Rect::xywh(cx - nw * 0.5, thumb.top + 1.0, nw, 15.0),
                6.0,
                1.0,
                color(0x60A5FA, 0.55),
            );
            g.fill_circle(cx + nw * 0.3, thumb.top + 8.5, 2.5, color(0x38BDF8, 1.0));
        }
        ThumbKind::FormCapsule => {
            g.rounded(thumb, 7.0, color(0x181B22, 1.0));
            let nw = (thumb.right - thumb.left) * 0.56;
            let cx = (thumb.left + thumb.right) * 0.5;
            g.rounded(
                Rect::xywh(cx - nw * 0.5, thumb.top + 14.0, nw, 17.0),
                8.5,
                color(0x0B0D12, 1.0),
            );
            g.border_width(
                Rect::xywh(cx - nw * 0.5, thumb.top + 14.0, nw, 17.0),
                8.5,
                1.0,
                color(0x60A5FA, 0.55),
            );
            g.fill_circle(cx - nw * 0.25, thumb.top + 22.5, 3.0, color(0x38BDF8, 1.0));
            g.rounded(
                Rect::xywh(cx - nw * 0.08, thumb.top + 20.5, nw * 0.36, 4.0),
                2.0,
                color(0xE2E8F0, 0.75),
            );
        }
    }

    let border_col = if selected {
        t.accent.d2d()
    } else if hovered {
        t.text_muted.d2d()
    } else {
        t.control_border.d2d()
    };
    g.border_width(thumb, 7.0, if selected { 2.0 } else { 1.0 }, border_col);

    g.text(
        label,
        Rect::xywh(rect.left, thumb.bottom + 6.0, rect.right - rect.left, 18.0),
        Font::Small,
        if selected {
            t.text_primary.d2d()
        } else {
            t.text_secondary.d2d()
        },
        true,
    );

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
    g.rounded(thumb, 7.0, color(right_rgb, 1.0));
    g.with_clip(
        Rect::xywh(thumb.left, thumb.top, split - thumb.left, h),
        || {
            g.rounded(thumb, 7.0, color(left_rgb, 1.0));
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

/// 扁平单行开关行（左标题+可选副标题，右侧顺滑蓝色开关）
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
    if hovered {
        g.rounded(
            Rect::xywh(
                rect.left + 4.0,
                rect.top + 2.0,
                rect.right - rect.left - 8.0,
                rect.bottom - rect.top - 4.0,
            ),
            6.0,
            t.row_hover_bg.d2d(),
        );
    }
    let pad_x = 16.0;
    let text_w = (rect.right - rect.left - pad_x * 2.0 - 54.0).max(40.0);
    if let Some(sub) = subtitle {
        let mid = (rect.top + rect.bottom) * 0.5;
        g.text(
            title,
            Rect::xywh(rect.left + pad_x, mid - 18.0, text_w, 20.0),
            Font::Ui,
            t.text_primary.d2d(),
            false,
        );
        g.text(
            sub,
            Rect::xywh(rect.left + pad_x, mid + 2.0, text_w, 16.0),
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

    let sw_w = 38.0;
    let sw_h = 20.0;
    let sw_x = rect.right - pad_x - sw_w;
    let sw_y = (rect.top + rect.bottom - sw_h) * 0.5;
    let p = progress.clamp(0.0, 1.0);
    let track_col = t.toggle_off_bg.lerp(t.accent, p);
    g.rounded(
        Rect::xywh(sw_x, sw_y, sw_w, sw_h),
        sw_h * 0.5,
        track_col.d2d(),
    );
    let knob_r = 7.8;
    let knob_cx = sw_x + 10.0 + p * (sw_w - 20.0);
    let knob_cy = sw_y + sw_h * 0.5;
    g.fill_circle(knob_cx, knob_cy, knob_r, t.toggle_knob.d2d());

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

/// 扁平单行右侧下拉选择行（对标参考图「发送消息 [Ctrl + Enter ⌄]」）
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
    let box_w = 158.0;
    let box_h = 30.0;
    let box_rect = Rect::xywh(
        rect.right - pad_x - box_w,
        (rect.top + rect.bottom - box_h) * 0.5,
        box_w,
        box_h,
    );
    let text_w = (box_rect.left - rect.left - pad_x - 12.0).max(40.0);
    if let Some(sub) = subtitle {
        let mid = (rect.top + rect.bottom) * 0.5;
        g.text(
            title,
            Rect::xywh(rect.left + pad_x, mid - 18.0, text_w, 20.0),
            Font::Ui,
            t.text_primary.d2d(),
            false,
        );
        g.text(
            sub,
            Rect::xywh(rect.left + pad_x, mid + 2.0, text_w, 16.0),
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
    g.rounded(box_rect, 6.0, bg.d2d());
    g.border_width(
        box_rect,
        6.0,
        1.0,
        if is_open {
            t.accent.d2d()
        } else {
            t.control_border.d2d()
        },
    );
    g.text(
        value_label,
        Rect::xywh(box_rect.left + 10.0, box_rect.top, box_w - 30.0, box_h),
        Font::Small,
        t.text_primary.d2d(),
        false,
    );
    // 右侧精致下箭头
    let ax = box_rect.right - 14.0;
    let ay = (box_rect.top + box_rect.bottom) * 0.5;
    let ac = t.text_secondary.d2d();
    if is_open {
        g.line((ax - 3.8, ay + 1.8), (ax, ay - 2.0), 1.25, ac);
        g.line((ax, ay - 2.0), (ax + 3.8, ay + 1.8), 1.25, ac);
    } else {
        g.line((ax - 3.8, ay - 1.8), (ax, ay + 2.0), 1.25, ac);
        g.line((ax, ay + 2.0), (ax + 3.8, ay - 1.8), 1.25, ac);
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
        rect: box_rect,
        action: Action::OpenDropdown(dropdown_id, box_rect),
        overlay: false,
    });
}

/// 扁平单行右侧操作按钮行（如选择文件夹、编辑文字、检测更新等）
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
    let btn_w = (btn_label.chars().count() as f32 * 13.0 + 26.0).clamp(76.0, 158.0);
    let btn_h = 29.0;
    let btn_rect = Rect::xywh(
        rect.right - pad_x - btn_w,
        (rect.top + rect.bottom - btn_h) * 0.5,
        btn_w,
        btn_h,
    );
    let text_w = (btn_rect.left - rect.left - pad_x - 12.0).max(40.0);
    if let Some(sub) = subtitle {
        let mid = (rect.top + rect.bottom) * 0.5;
        g.text(
            title,
            Rect::xywh(rect.left + pad_x, mid - 18.0, text_w, 20.0),
            Font::Ui,
            t.text_primary.d2d(),
            false,
        );
        g.text(
            sub,
            Rect::xywh(rect.left + pad_x, mid + 2.0, text_w, 16.0),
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
    let bg = if primary {
        if hovered {
            t.accent.lerp(Rgba::rgb(0xFFFFFF), 0.12)
        } else {
            t.accent
        }
    } else if hovered {
        t.control_hover_bg
    } else {
        t.control_bg
    };
    g.rounded(rect, 6.0, bg.d2d());
    if !primary {
        g.border_width(rect, 6.0, 1.0, t.control_border.d2d());
    }
    g.text(
        label,
        rect,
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
    let pad_x = 16.0;
    let top_y = rect.top + 8.0;
    let inner_w = rect.right - rect.left - pad_x * 2.0;
    g.text(
        title,
        Rect::xywh(rect.left + pad_x, top_y, inner_w - 76.0, 18.0),
        Font::Ui,
        t.text_primary.d2d(),
        false,
    );
    g.text_right(
        value_text,
        Rect::xywh(rect.right - pad_x - 80.0, top_y, 80.0, 18.0),
        Font::Mono,
        t.text_secondary.d2d(),
    );

    let track_y = rect.bottom - 16.0;
    let track = Rect::xywh(rect.left + pad_x, track_y, inner_w, 4.0);
    let n = norm.clamp(0.0, 1.0);
    g.rounded(track, 2.0, t.slider_track.d2d());
    let fill_w = (inner_w * n).max(4.0);
    g.rounded(
        Rect::xywh(track.left, track.top, fill_w, 4.0),
        2.0,
        t.accent.d2d(),
    );
    let kx = track.left + inner_w * n;
    let ky = track_y + 2.0;
    g.fill_circle(kx, ky, 6.5, t.toggle_knob.d2d());
    g.stroke_circle(kx, ky, 6.5, 1.4, t.accent.d2d());

    if show_divider {
        g.line(
            (rect.left + pad_x, rect.bottom),
            (rect.right - pad_x, rect.bottom),
            1.0,
            t.row_divider.d2d(),
        );
    }
    hits.push(HitBox {
        rect: Rect::xywh(track.left - 8.0, track_y - 10.0, inner_w + 16.0, 24.0),
        action: Action::Slider(slider_id),
        overlay: false,
    });
}

/// 顶层浮动下拉菜单（支持垂直边缘渐变模糊、鼠标滚轮与弹簧展开动效）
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
    let pad = 5.0;
    let total_h = popup.options.len() as f32 * row_h + pad * 2.0;
    let max_h = (win_h - 60.0).clamp(80.0, 264.0);
    let full_h = total_h.min(max_h);
    let h = (full_h * ease).max(20.0);
    let w = (popup.anchor.right - popup.anchor.left).max(168.0);
    let x = popup.anchor.right - w;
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

    // 柔和暗影底板 + 菜单本体
    g.rounded(
        Rect::xywh(x, y + 3.0, w, h),
        8.0,
        color(0x000000, (if t.is_light { 0.14 } else { 0.42 }) * ease),
    );
    g.rounded(
        menu_rect,
        8.0,
        t.popup_bg.with_alpha(t.popup_bg.a * ease).d2d(),
    );
    g.border_width(
        menu_rect,
        8.0,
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
            let is_hov = hovered == Some(&act);
            if opt.selected {
                g.rounded(r, 5.0, t.accent_soft.d2d());
            } else if is_hov {
                g.rounded(r, 5.0, t.row_hover_bg.d2d());
            }
            g.text(
                &opt.label,
                Rect::xywh(r.left + 10.0, r.top, r.right - r.left - 28.0, row_h),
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
        Rgba::hex(0x0F172A, 0.028)
    } else {
        Rgba::hex(0x000000, 0.16)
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

    g.rounded(input_rect, 7.0, t.control_bg.d2d());
    g.border_width(input_rect, 7.0, 1.35, t.accent.d2d());

    let reveal_w = if editor.is_password { 44.0 } else { 0.0 };
    let text_rect = Rect::xywh(
        input_rect.left + 10.0,
        input_rect.top,
        (input_w - 20.0 - reveal_w).max(40.0),
        btn_h,
    );

    let chars: Vec<char> = editor.value.chars().collect();
    let cursor_chars = editor.cursor.min(chars.len());
    let display_chars: Vec<char> = if editor.is_password && !editor.reveal_password {
        vec!['•'; chars.len()]
    } else {
        chars
    };

    if display_chars.is_empty() {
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
        // 根据宽度估算可见尾部窗口，避免超长邮箱/授权码溢出输入框
        let max_vis = ((text_rect.right - text_rect.left) / 8.0).floor().max(8.0) as usize;
        let start = cursor_chars.saturating_sub(max_vis.saturating_sub(2));
        let end = (start + max_vis).min(display_chars.len());
        let visible: String = display_chars[start..end].iter().collect();
        let before_cursor: String = display_chars[start..cursor_chars].iter().collect();
        g.text(
            &visible,
            text_rect,
            if editor.is_password && !editor.reveal_password {
                Font::Small
            } else {
                Font::Mono
            },
            t.text_primary.d2d(),
            false,
        );
        let approx_px: f32 = before_cursor
            .chars()
            .map(|c| if c.is_ascii() { 7.4 } else { 12.6 })
            .sum();
        let cx = (text_rect.left + approx_px).clamp(text_rect.left + 1.0, text_rect.right - 2.0);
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
            top_y + btn_h + 7.0,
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
