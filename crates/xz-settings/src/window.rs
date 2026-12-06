use std::{sync::mpsc, time::Instant};

use iced::{
    alignment::Vertical,
    border,
    widget::{
        button, column, container, horizontal_space, mouse_area, row, scrollable, stack, text,
        text_input, vertical_space,
    },
    Alignment, Background, Border, Color, Element, Font, Length, Padding, Subscription, Task,
};
use xz_bridges::{
    clipboard::write_clipboard_text,
    environment::{
        apply_settings_window_backdrop_kind, broadcast_reload_config, enumerate_gpu_adapters,
        get_autostart, set_autostart, trim_working_set, GpuAdapterInfo, SettingsBackdropKind,
    },
    imap_mail::test_imap_connection,
    lan_sms::{build_lan_sms_pairing_payload, send_local_test_sms},
    secrets::{
        detect_local_lan_ipv4, load_imap_password, load_or_create_lan_sms_token,
        rotate_lan_sms_token, save_imap_password,
    },
    updater::{check_github_release, ReleaseInfo},
    wallpaper::sample_current_wallpaper,
};
use xz_core::{
    ai_dir, app_data_dir, app_root_dir, config_path, current_clock_datetime, load_config,
    load_notes, load_widget_config, plugins_dir, qr::encode_qr, save_config, save_notes,
    save_widget_config, unix_time_ms, validate_public_https_url, AppConfig, ClockTimezone,
    FontPreset, FpsMode, GpuPreference, HomeLayoutConfig, HomeModuleKind, IslandStyle,
    LiquidGlassTone, MediaVisualEffect, ModuleSizeTier, MonitorStrategy, NotchState, PeekBarConfig,
    PeekModuleKind, PluginCardSnapshot, QuickNote, QuickTileKind, SettingsRendererMode,
    SettingsUiTheme, ThemeMode, WallpaperPalette, GITHUB_RELEASES_URL, GITHUB_REPO,
    MANUAL_FPS_PRESETS, NOTES_LIMIT, TIMEZONE_PRESETS,
};
use xz_plugins::{
    fetch_marketplace_index, import_local_plugin_dir, install_marketplace_plugin,
    load_external_plugins, render_agent_prompt, uninstall_plugin_by_id, AgentPromptKind,
    MarketplaceIndex, MarketplacePlugin,
};

use crate::ui::{
    icons::NavIcon,
    motion::{MotionController, SpringValue, LIQUID_PILL},
    theme::ThemeTokens,
    widgets::{
        card_box, compact_icon_button, grouped_well, heading, peek_kind_color, preview_stage_view,
        primary_button, qr_matrix_view, secondary_button, segmented_control, sidebar_pill_backdrop,
        thin_slider_row, toggle_row, window_caption_button, CaptionIconKind,
    },
};

const APP_ICON_PNG: &[u8] = include_bytes!("../../../assets/icons/128x128.png");
const BUNDLED_MARKETPLACE_JSON: &str = include_str!("../../../marketplace/registry.json");
const SETTINGS_TITLE: &str = "XzIsland 设置中心";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingsTab {
    General,
    Personalization,
    Widgets,
    Notifications,
    Performance,
    Plugins,
    Display,
    About,
}

impl SettingsTab {
    const ALL: [Self; 8] = [
        Self::General,
        Self::Personalization,
        Self::Widgets,
        Self::Notifications,
        Self::Performance,
        Self::Plugins,
        Self::Display,
        Self::About,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::General => "常规",
            Self::Personalization => "个性化",
            Self::Widgets => "桌面悬浮窗",
            Self::Notifications => "通知与短信",
            Self::Performance => "性能与帧率",
            Self::Plugins => "插件中心",
            Self::Display => "多屏与防打扰",
            Self::About => "关于",
        }
    }

    fn index(self) -> usize {
        match self {
            Self::General => 0,
            Self::Personalization => 1,
            Self::Widgets => 2,
            Self::Notifications => 3,
            Self::Performance => 4,
            Self::Plugins => 5,
            Self::Display => 6,
            Self::About => 7,
        }
    }

    fn icon(self) -> NavIcon {
        match self {
            Self::General => NavIcon::General,
            Self::Personalization => NavIcon::Personalization,
            Self::Widgets => NavIcon::Widgets,
            Self::Notifications => NavIcon::Notifications,
            Self::Performance => NavIcon::Performance,
            Self::Plugins => NavIcon::Plugins,
            Self::Display => NavIcon::Display,
            Self::About => NavIcon::About,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Message {
    Tick(Instant),
    TitlebarPress,
    MinimizeWindow,
    ToggleMaximize,
    CloseWindow,
    WindowMaximized(bool),
    SelectTab(SettingsTab),
    SetUiTheme(SettingsUiTheme),
    SetSettingsLiquidTone(LiquidGlassTone),
    SettingsGlassOpacityChanged(f32),
    GlassRefractionChanged(f32),
    ToggleGlassSpecularGlint(bool),
    SetPreviewState(NotchState),
    TogglePress(&'static str, bool),
    CardPress(&'static str, bool),
    // General
    ToggleAutostart(bool),
    ToggleIslandVisible(bool),
    // Personalization
    SetFontScale(f32),
    ToggleBoldText(bool),
    SetFontPreset(FontPreset),
    CustomFontChanged(String),
    ApplyCustomFont,
    IslandWidthChanged(f32),
    DormantHeightChanged(f32),
    HoverHeightChanged(f32),
    ExpandedHeightChanged(f32),
    HoverDelayChanged(u32),
    CollapseDelayChanged(u32),
    EarRadiusChanged(f32),
    CornerRadiusChanged(f32),
    GlassOpacityChanged(f32),
    BlurDownscaleChanged(u32),
    ToggleLiuliDynamicColor(bool),
    LiuliBlurStrengthChanged(f32),
    LiuliGlassOpacityChanged(f32),
    LiuliSaturationChanged(f32),
    LiuliRimGlowChanged(f32),
    RefreshWallpaperPalette,
    SetThemeMode(ThemeMode),
    SetIslandStyle(IslandStyle),
    SetMediaVisualEffect(MediaVisualEffect),
    MediaBeatIntensityChanged(f32),
    TogglePeekPinned(bool),
    ToggleSmartImmersiveLyrics(bool),
    ToggleWheelResizeIsland(bool),
    ToggleLiquidMotion(bool),
    ToggleWheelCycle(bool),
    TogglePeekOnActivity(bool),
    ToggleOnlineLyrics(bool),
    ToggleForceSimplifiedLyrics(bool),
    StepLyricOffsetMs(i32),
    ResetLyricOffsetMs,
    ToggleDesktopLyrics(bool),
    ToggleDesktopLyricsLocked(bool),
    // Modular Desktop Widgets (v4.0 DeskBox-style)
    WidgetCycleTheme(String),
    WidgetToggleTopmost(String),
    WidgetToggleAutoStart(String),
    WidgetToggleGridSnap(String),
    WidgetResetLayout(String),
    FileBoxPathChanged(String, String),
    SaveFileBoxPath(String),
    // Notification Hub, LAN SMS & Local IMAP (v4.0)
    ToggleNotifyWpnDb(bool),
    ToggleNotifyUiaChat(bool),
    ToggleNotifyQq(bool),
    ToggleNotifyWechat(bool),
    ToggleNotifyEmailToast(bool),
    ToggleNotifyPhoneLink(bool),
    ToggleNotifyAutoCopyOtp(bool),
    ToggleLanSmsEnabled(bool),
    LanSmsPortDraftChanged(String),
    SaveLanSmsPort,
    RotateLanSmsToken,
    CopyLanSmsTemplate(&'static str),
    SendTestLanSms,
    ToggleImapEnabled(bool),
    ApplyImapPreset(&'static str, u16),
    ImapHostDraftChanged(String),
    ImapPortDraftChanged(String),
    ImapUserDraftChanged(String),
    ImapPassDraftChanged(String),
    SaveImapSettings,
    TestImapConnection,
    // Toolbox & Efficiency Workbench
    ToggleWorkbenchTab(bool),
    TogglePomodoro(bool),
    PomodoroMinutesChanged(u16),
    ToggleFileShelf(bool),
    ToggleScratchpad(bool),
    ToggleTransientHud(bool),
    TogglePrivacyDots(bool),
    ToggleOtpDetect(bool),
    ToggleBluetoothBattery(bool),
    NoteDraftChanged(String),
    AddSettingsNote,
    RemoveSettingsNote(usize),
    TogglePeekModule(PeekModuleKind),
    MovePeekModule(usize, isize),
    ResetPeekBar,
    MoveColumn(usize, isize),
    MoveTile(usize, isize),
    ResetHomeLayout,
    ResetModuleProportions,
    SetClockTimezone(Option<i16>, &'static str),
    StepClockOffset(i16),
    ToggleClock24h(bool),
    ToggleClockSeconds(bool),
    ToggleClockTzTag(bool),
    ResetPersonalization,
    // Performance & FPS
    SetFpsMode(FpsMode),
    SetGpuPreference(GpuPreference),
    SetSettingsRenderer(SettingsRendererMode),
    ToggleZeroFpsSleep(bool),
    ToggleBatteryThrottle(bool),
    ToggleFullscreenPause(bool),
    TogglePerfOverlay(bool),
    // Plugins, Marketplace, Floating Widgets & AI Studio
    SelectPluginsSubTab(PluginsSubTab),
    SetPluginCategoryFilter(Option<xz_core::PluginCategory>),
    TogglePlugin(String),
    ReloadPlugins,
    OpenPluginsFolder,
    LaunchFloatingWidget(String),
    UninstallPlugin(String),
    RefreshMarketplace,
    MarketplaceQueryChanged(String),
    MarketplaceUrlChanged(String),
    SaveMarketplaceUrl,
    InstallMarketplacePlugin(MarketplacePlugin),
    LocalImportPathChanged(String),
    ImportLocalPlugin,
    SelectPromptKind(AgentPromptKind),
    CopyAgentPrompt,
    // About & Release Updater
    CheckForUpdates,
    OpenAiFolder,
    CopyAiContext,
    OpenPublicUrl(String),
    // Display & Anti-disturb
    SetMonitorStrategy(MonitorStrategy),
    ToggleHideFullscreen(bool),
    ToggleClickThrough(bool),
    ToggleBrowserSmartGuard(bool),
    HoverTriggerWidthChanged(f32),
    BrowserDwellChanged(u32),
    MaxTriggerSpeedChanged(f32),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PluginsSubTab {
    Installed,
    Marketplace,
    PromptStudio,
}

#[derive(Clone, Debug)]
enum MarketplaceFetchState {
    Idle,
    Loading,
    Loaded {
        index: MarketplaceIndex,
        source: String,
    },
    Error(String),
}

#[derive(Clone, Debug)]
enum UpdateCheckState {
    Idle,
    Checking,
    UpToDate(ReleaseInfo),
    Available(ReleaseInfo),
    Error(String),
}

struct SettingsApp {
    active_tab: SettingsTab,
    preview_state: NotchState,
    config: AppConfig,
    autostart: bool,
    plugins: Vec<PluginCardSnapshot>,
    gpu_adapters: Vec<GpuAdapterInfo>,
    gpu_adapter_labels: Vec<(u64, &'static str)>,
    active_renderer_label: &'static str,
    window_maximized: bool,
    last_titlebar_click: Option<Instant>,
    trim_on_settle: bool,
    prompt_kind: AgentPromptKind,
    status_banner: Option<(String, bool)>,
    memory_mb: f32,
    motion: MotionController,
    backdrop_synced: bool,
    transparent_backdrop: bool,
    from_tokens: ThemeTokens,
    liquid_tone_seg: SpringValue,
    island_style_seg: SpringValue,
    media_fx_seg: SpringValue,
    font_preset_seg: SpringValue,
    fps_seg_pos: crate::ui::motion::SpringValue,
    preview_seg_pos: crate::ui::motion::SpringValue,
    font_seg_pos: crate::ui::motion::SpringValue,
    renderer_seg_pos: crate::ui::motion::SpringValue,
    notes: Vec<QuickNote>,
    note_draft: String,
    plugins_subtab: PluginsSubTab,
    plugin_category_filter: Option<xz_core::PluginCategory>,
    plugin_subtab_seg: SpringValue,
    marketplace_state: MarketplaceFetchState,
    marketplace_rx: Option<mpsc::Receiver<Result<(MarketplaceIndex, String), String>>>,
    marketplace_op_rx: Option<mpsc::Receiver<(String, Result<PluginCardSnapshot, String>)>>,
    installing_plugin_id: Option<String>,
    marketplace_query: String,
    marketplace_url_draft: String,
    local_import_draft: String,
    update_state: UpdateCheckState,
    update_rx: Option<mpsc::Receiver<Result<ReleaseInfo, String>>>,
    file_box_path_draft: String,
    work_file_box_path_draft: String,
    lan_sms_token: String,
    lan_sms_ip: String,
    lan_sms_port_draft: String,
    imap_host_draft: String,
    imap_port_draft: String,
    imap_user_draft: String,
    imap_pass_draft: String,
    imap_has_saved_password: bool,
    wallpaper_palette: WallpaperPalette,
}

impl SettingsApp {
    fn boot(config: AppConfig, transparent_backdrop: bool) -> (Self, Task<Message>) {
        let plugins = load_external_plugins(&config.plugins);
        let notes = load_notes();
        let gpu_adapters = enumerate_gpu_adapters();
        let gpu_adapter_labels = gpu_adapters
            .iter()
            .map(|adapter| {
                let kind_tag = if adapter.is_integrated {
                    "核显"
                } else {
                    "独显"
                };
                let s: &'static str = Box::leak(
                    format!(
                        "{} · {} ({} MB)",
                        adapter.name, kind_tag, adapter.dedicated_vram_mb
                    )
                    .into_boxed_str(),
                );
                (adapter.luid, s)
            })
            .collect();
        let autostart = get_autostart();
        let p = &config.personalization;
        let style_index = settings_style_index(p.settings_ui_theme);
        let tone_index = liquid_tone_index(p.settings_liquid_tone);
        let island_style_index = island_style_index(p.island_style);
        let media_fx_index = media_fx_index(p.media_visual_effect);
        let font_preset_idx = font_preset_index(p.font_preset);
        let from_tokens = ThemeTokens::for_theme(p.settings_ui_theme);
        let preview_dims = preview_target(NotchState::HoverPeek, p);
        let fps_idx = fps_preset_index(config.performance.fps_mode) as f32;
        let font_idx = font_scale_index(p.font_scale) as f32;
        let renderer_idx = match config.performance.settings_renderer {
            SettingsRendererMode::AutoGpu => 0.0,
            SettingsRendererMode::SoftwareLight => 1.0,
        };
        let active_renderer_label =
            if std::env::var("ICED_BACKEND").ok().as_deref() == Some("tiny-skia") {
                "轻量软件渲染"
            } else {
                "wgpu GPU 加速"
            };
        let mut motion = MotionController::new(style_index, preview_dims);
        motion.theme_blend = SpringValue::settled(1.0);
        motion.trigger_page_enter();
        trim_working_set();
        let initial_mem = xz_bridges::system::current_process_memory_mb();
        let marketplace_url_draft = config.plugins.marketplace_url.clone();
        let file_box_path_draft = load_widget_config("builtin.file_box")
            .folder_path
            .unwrap_or_default();
        let work_file_box_path_draft = load_widget_config("builtin.file_box:work")
            .folder_path
            .unwrap_or_default();
        let lan_sms_token = load_or_create_lan_sms_token();
        let lan_sms_ip = detect_local_lan_ipv4();
        let lan_sms_port_draft = config.notifications.lan_sms_port.to_string();
        let imap_host_draft = config.notifications.imap_host.clone();
        let imap_port_draft = config.notifications.imap_port.to_string();
        let imap_user_draft = config.notifications.imap_user.clone();
        let imap_has_saved_password = load_imap_password().is_some();
        let wallpaper_palette = sample_current_wallpaper();
        let mut app = Self {
            active_tab: SettingsTab::Personalization,
            preview_state: NotchState::HoverPeek,
            config,
            autostart,
            plugins,
            gpu_adapters,
            gpu_adapter_labels,
            active_renderer_label,
            window_maximized: false,
            last_titlebar_click: None,
            trim_on_settle: true,
            prompt_kind: AgentPromptKind::TomlCard,
            status_banner: None,
            memory_mb: initial_mem,
            motion,
            backdrop_synced: false,
            transparent_backdrop,
            from_tokens,
            liquid_tone_seg: SpringValue::settled(tone_index),
            island_style_seg: SpringValue::settled(island_style_index),
            media_fx_seg: SpringValue::settled(media_fx_index),
            font_preset_seg: SpringValue::settled(font_preset_idx),
            fps_seg_pos: crate::ui::motion::SpringValue::settled(fps_idx),
            preview_seg_pos: crate::ui::motion::SpringValue::settled(1.0),
            font_seg_pos: crate::ui::motion::SpringValue::settled(font_idx),
            renderer_seg_pos: crate::ui::motion::SpringValue::settled(renderer_idx),
            notes,
            note_draft: String::new(),
            plugins_subtab: PluginsSubTab::Installed,
            plugin_category_filter: None,
            plugin_subtab_seg: SpringValue::settled(0.0),
            marketplace_state: MarketplaceFetchState::Idle,
            marketplace_rx: None,
            marketplace_op_rx: None,
            installing_plugin_id: None,
            marketplace_query: String::new(),
            marketplace_url_draft,
            local_import_draft: String::new(),
            update_state: UpdateCheckState::Idle,
            update_rx: None,
            file_box_path_draft,
            work_file_box_path_draft,
            lan_sms_token,
            lan_sms_ip,
            lan_sms_port_draft,
            imap_host_draft,
            imap_port_draft,
            imap_user_draft,
            imap_pass_draft: String::new(),
            imap_has_saved_password,
            wallpaper_palette,
        };
        app.sync_all_toggles();
        (app, Task::none())
    }

    fn sync_all_toggles(&mut self) {
        let g = &self.config.general;
        let p = &self.config.personalization;
        let perf = &self.config.performance;
        let d = &self.config.display;
        let tb = &self.config.toolbox;
        let notif = &self.config.notifications;
        self.motion.sync_toggle("autostart", self.autostart);
        self.motion.sync_toggle("island_visible", g.island_visible);
        self.motion.sync_toggle("bold_text", p.bold_text);
        self.motion
            .sync_toggle("glass_glint", p.glass_specular_glint);
        self.motion
            .sync_toggle("liuli_dynamic_color", p.liuli_dynamic_color);
        self.motion.sync_toggle("peek_pinned", p.peek_pinned);
        self.motion
            .sync_toggle("smart_immersive_lyrics", p.smart_immersive_lyrics);
        self.motion
            .sync_toggle("wheel_resize_island", p.wheel_resize_island);
        self.motion
            .sync_toggle("liquid_motion", p.enable_liquid_motion);
        self.motion.sync_toggle("wheel_cycle", p.enable_wheel_cycle);
        self.motion.sync_toggle("peek_activity", p.peek_on_activity);
        self.motion
            .sync_toggle("online_lyrics", p.enable_online_lyrics);
        self.motion
            .sync_toggle("force_simplified_lyrics", p.force_simplified_chinese_lyrics);
        self.motion
            .sync_toggle("desktop_lyrics", p.enable_desktop_lyrics);
        self.motion
            .sync_toggle("desktop_lyrics_locked", p.desktop_lyrics_locked);
        self.motion
            .sync_toggle("notify_wpn_db", notif.enable_wpn_db);
        self.motion
            .sync_toggle("notify_uia_chat", notif.enable_uia_chat);
        self.motion.sync_toggle("notify_qq", notif.enable_qq);
        self.motion
            .sync_toggle("notify_wechat", notif.enable_wechat);
        self.motion
            .sync_toggle("notify_email_toast", notif.enable_email_toast);
        self.motion
            .sync_toggle("notify_phone_link", notif.enable_phone_link);
        self.motion
            .sync_toggle("notify_auto_copy_otp", notif.auto_copy_otp);
        self.motion
            .sync_toggle("notify_lan_sms", notif.lan_sms_enabled);
        self.motion.sync_toggle("notify_imap", notif.imap_enabled);
        self.motion
            .sync_toggle("workbench_tab", tb.enable_workbench_tab);
        self.motion.sync_toggle("pomodoro", tb.enable_pomodoro);
        self.motion.sync_toggle("file_shelf", tb.enable_file_shelf);
        self.motion.sync_toggle("scratchpad", tb.enable_scratchpad);
        self.motion
            .sync_toggle("transient_hud", tb.enable_transient_hud);
        self.motion
            .sync_toggle("privacy_dots", tb.enable_privacy_dots);
        self.motion.sync_toggle("otp_detect", tb.enable_otp_detect);
        self.motion
            .sync_toggle("bluetooth_battery", tb.enable_bluetooth_battery);
        self.motion
            .sync_toggle("zero_fps_sleep", perf.dormant_zero_fps_sleep);
        self.motion
            .sync_toggle("battery_throttle", perf.battery_saver_throttle);
        self.motion
            .sync_toggle("fullscreen_pause", perf.fullscreen_pause);
        self.motion.sync_toggle("clock_24h", p.clock.use_24h);
        self.motion
            .sync_toggle("clock_seconds", p.clock.show_seconds);
        self.motion.sync_toggle("clock_tz_tag", p.clock.show_tz_tag);
        self.motion
            .sync_toggle("perf_overlay", perf.show_perf_overlay);
        self.motion
            .sync_toggle("hide_fullscreen", d.hide_in_fullscreen);
        self.motion
            .sync_toggle("click_through", d.click_through_when_dormant);
        self.motion
            .sync_toggle("browser_smart_guard", d.browser_smart_guard);
        for key in [
            "autostart",
            "island_visible",
            "bold_text",
            "peek_pinned",
            "smart_immersive_lyrics",
            "wheel_resize_island",
            "liquid_motion",
            "glass_glint",
            "liuli_dynamic_color",
            "wheel_cycle",
            "peek_activity",
            "online_lyrics",
            "force_simplified_lyrics",
            "desktop_lyrics",
            "desktop_lyrics_locked",
            "notify_wpn_db",
            "notify_uia_chat",
            "notify_qq",
            "notify_wechat",
            "notify_email_toast",
            "notify_phone_link",
            "notify_auto_copy_otp",
            "notify_lan_sms",
            "notify_imap",
            "workbench_tab",
            "pomodoro",
            "file_shelf",
            "scratchpad",
            "transient_hud",
            "privacy_dots",
            "otp_detect",
            "bluetooth_battery",
            "zero_fps_sleep",
            "battery_throttle",
            "fullscreen_pause",
            "perf_overlay",
            "hide_fullscreen",
            "click_through",
            "browser_smart_guard",
        ] {
            self.motion.toggle_stretch(key, false);
        }
    }

    fn target_tokens(&self) -> ThemeTokens {
        let p = &self.config.personalization;
        let mut tokens = ThemeTokens::for_settings(
            p.settings_ui_theme,
            p.settings_liquid_tone,
            p.settings_glass_opacity,
            self.transparent_backdrop,
        );
        if p.liuli_dynamic_color {
            let rgb = if tokens.is_light {
                self.wallpaper_palette.brand_light_rgb
            } else {
                self.wallpaper_palette.brand_dark_rgb
            };
            let [_, r, g, b] = rgb.to_be_bytes();
            let brand = Color::from_rgb8(r, g, b);
            tokens.accent = Color::from_rgba(
                tokens.accent.r * 0.45 + brand.r * 0.55,
                tokens.accent.g * 0.45 + brand.g * 0.55,
                tokens.accent.b * 0.45 + brand.b * 0.55,
                1.0,
            );
            tokens.accent_bright = Color::from_rgba(
                tokens.accent_bright.r * 0.35 + brand.r * 0.65,
                tokens.accent_bright.g * 0.35 + brand.g * 0.65,
                tokens.accent_bright.b * 0.35 + brand.b * 0.65,
                1.0,
            );
            tokens.nav_indicator = tokens.accent_bright;
        }
        tokens
    }

    fn tokens(&self) -> ThemeTokens {
        ThemeTokens::lerp(
            self.from_tokens,
            self.target_tokens(),
            self.motion.theme_blend.value,
        )
    }

    fn transition_settings_palette(&mut self, from: ThemeTokens) {
        self.from_tokens = from;
        self.motion.theme_blend = SpringValue::settled(0.0);
        self.motion.theme_blend.set_target(1.0);
        self.apply_backdrop();
    }

    fn apply_backdrop(&self) {
        let p = &self.config.personalization;
        let kind = match (
            p.settings_ui_theme,
            p.settings_liquid_tone,
            self.transparent_backdrop,
        ) {
            (
                SettingsUiTheme::ObsidianGlass
                | SettingsUiTheme::PureBlack
                | SettingsUiTheme::LiquidGlass
                | SettingsUiTheme::FrostedSplit,
                _,
                false,
            ) => SettingsBackdropKind::Obsidian,
            (SettingsUiTheme::ObsidianGlass | SettingsUiTheme::PureBlack, _, true) => {
                SettingsBackdropKind::LiquidGlassDark
            }
            (SettingsUiTheme::FluentMica, _, _) => SettingsBackdropKind::Mica,
            (SettingsUiTheme::LiquidGlass, LiquidGlassTone::Dark, true) => {
                SettingsBackdropKind::LiquidGlassDark
            }
            (SettingsUiTheme::LiquidGlass, LiquidGlassTone::Light, true) => {
                SettingsBackdropKind::LiquidGlassLight
            }
            (SettingsUiTheme::FrostedSplit, LiquidGlassTone::Dark, true) => {
                SettingsBackdropKind::FrostedSplitDark
            }
            (SettingsUiTheme::FrostedSplit, LiquidGlassTone::Light, true) => {
                SettingsBackdropKind::FrostedSplitLight
            }
        };
        apply_settings_window_backdrop_kind(SETTINGS_TITLE, kind);
    }

    fn refresh_preview_targets(&mut self) {
        let dims = preview_target(self.preview_state, &self.config.personalization);
        self.motion.preview_height.set_target(dims.0);
        self.motion.preview_ear.set_target(dims.1);
        self.motion.preview_bottom.set_target(dims.2);
    }

    fn persist_and_broadcast(&mut self) {
        self.config.sanitize();
        self.sync_all_toggles();
        self.refresh_preview_targets();
        self.memory_mb = xz_bridges::system::current_process_memory_mb();
        if let Err(err) = save_config(&self.config) {
            self.status_banner = Some((format!("保存失败: {err}"), false));
            return;
        }
        broadcast_reload_config();
    }

    fn subscription(&self) -> Subscription<Message> {
        let animating = self.motion.is_animating()
            || self.fps_seg_pos.is_moving()
            || self.preview_seg_pos.is_moving()
            || self.font_seg_pos.is_moving()
            || self.renderer_seg_pos.is_moving()
            || self.liquid_tone_seg.is_moving()
            || self.island_style_seg.is_moving()
            || self.media_fx_seg.is_moving()
            || self.font_preset_seg.is_moving()
            || self.plugin_subtab_seg.is_moving()
            || self.marketplace_rx.is_some()
            || self.marketplace_op_rx.is_some()
            || self.update_rx.is_some();
        if animating {
            iced::window::frames().map(Message::Tick)
        } else {
            Subscription::none()
        }
    }

    fn update(&mut self, msg: Message) -> Task<Message> {
        if !self.backdrop_synced {
            self.backdrop_synced = true;
            self.apply_backdrop();
        }

        match msg {
            Message::TitlebarPress => {
                let now = Instant::now();
                if self
                    .last_titlebar_click
                    .is_some_and(|prev| now.duration_since(prev).as_millis() < 320)
                {
                    self.last_titlebar_click = None;
                    return iced::window::get_latest().and_then(|id| {
                        Task::batch([
                            iced::window::toggle_maximize(id),
                            iced::window::get_maximized(id).map(Message::WindowMaximized),
                        ])
                    });
                }
                self.last_titlebar_click = Some(now);
                return iced::window::get_latest().and_then(iced::window::drag);
            }
            Message::MinimizeWindow => {
                return iced::window::get_latest().and_then(|id| iced::window::minimize(id, true));
            }
            Message::ToggleMaximize => {
                return iced::window::get_latest().and_then(|id| {
                    Task::batch([
                        iced::window::toggle_maximize(id),
                        iced::window::get_maximized(id).map(Message::WindowMaximized),
                    ])
                });
            }
            Message::CloseWindow => {
                return iced::window::get_latest().and_then(iced::window::close);
            }
            Message::WindowMaximized(v) => {
                self.window_maximized = v;
            }
            Message::Tick(now) => {
                let dt = self
                    .motion
                    .last_tick
                    .map_or(1.0 / 120.0, |prev| now.duration_since(prev).as_secs_f32());
                self.motion.step(now);
                self.liquid_tone_seg.step(dt, LIQUID_PILL);
                self.island_style_seg.step(dt, LIQUID_PILL);
                self.media_fx_seg.step(dt, LIQUID_PILL);
                self.font_preset_seg.step(dt, LIQUID_PILL);
                self.plugin_subtab_seg.step(dt, LIQUID_PILL);
                self.fps_seg_pos.step(dt, crate::ui::motion::LIQUID_PILL);
                self.preview_seg_pos
                    .step(dt, crate::ui::motion::LIQUID_PILL);
                self.font_seg_pos.step(dt, crate::ui::motion::LIQUID_PILL);
                self.renderer_seg_pos
                    .step(dt, crate::ui::motion::LIQUID_PILL);
                if !self.motion.is_animating() {
                    if self.trim_on_settle {
                        self.trim_on_settle = false;
                        trim_working_set();
                    }
                    self.memory_mb = xz_bridges::system::current_process_memory_mb();
                }
                if let Some(rx) = &self.update_rx {
                    match rx.try_recv() {
                        Ok(res) => {
                            self.update_rx = None;
                            self.update_state = match res {
                                Ok(info) if info.has_update => UpdateCheckState::Available(info),
                                Ok(info) => UpdateCheckState::UpToDate(info),
                                Err(err) => UpdateCheckState::Error(err),
                            };
                        }
                        Err(mpsc::TryRecvError::Disconnected) => {
                            self.update_rx = None;
                            self.update_state =
                                UpdateCheckState::Error("更新检查后台通道意外中断".into());
                        }
                        Err(mpsc::TryRecvError::Empty) => {}
                    }
                }
                if let Some(rx) = &self.marketplace_rx {
                    match rx.try_recv() {
                        Ok(res) => {
                            self.marketplace_rx = None;
                            self.marketplace_state = match res {
                                Ok((index, source)) => {
                                    MarketplaceFetchState::Loaded { index, source }
                                }
                                Err(err) => MarketplaceFetchState::Error(err),
                            };
                        }
                        Err(mpsc::TryRecvError::Disconnected) => {
                            self.marketplace_rx = None;
                            self.marketplace_state =
                                MarketplaceFetchState::Error("插件市场后台请求意外中断".into());
                        }
                        Err(mpsc::TryRecvError::Empty) => {}
                    }
                }
                if let Some(rx) = &self.marketplace_op_rx {
                    match rx.try_recv() {
                        Ok((plugin_id, res)) => {
                            self.marketplace_op_rx = None;
                            self.installing_plugin_id = None;
                            match res {
                                Ok(card) => {
                                    self.config
                                        .plugins
                                        .disabled_plugin_ids
                                        .retain(|id| id != &plugin_id);
                                    self.plugins = load_external_plugins(&self.config.plugins);
                                    self.persist_and_broadcast();
                                    self.status_banner = Some((
                                        format!(
                                            "已通过 SHA-256 校验安装插件「{}」并热重载生效",
                                            card.manifest.name
                                        ),
                                        true,
                                    ));
                                }
                                Err(err) => {
                                    self.status_banner =
                                        Some((format!("安装插件失败: {err}"), false));
                                }
                            }
                        }
                        Err(mpsc::TryRecvError::Disconnected) => {
                            self.marketplace_op_rx = None;
                            self.installing_plugin_id = None;
                            self.status_banner = Some(("插件安装任务意外中断".into(), false));
                        }
                        Err(mpsc::TryRecvError::Empty) => {}
                    }
                }
            }
            Message::SelectTab(tab) => {
                if self.active_tab != tab {
                    self.active_tab = tab;
                    self.motion.nav_index.set_target(tab.index() as f32);
                    self.motion.trigger_page_enter();
                }
                self.memory_mb = xz_bridges::system::current_process_memory_mb();
            }
            Message::SetUiTheme(theme) => {
                let from = self.tokens();
                self.config.personalization.settings_ui_theme = theme;
                self.motion
                    .style_seg
                    .set_target(settings_style_index(theme));
                self.transition_settings_palette(from);
                self.persist_and_broadcast();
            }
            Message::SetSettingsLiquidTone(tone) => {
                let from = self.tokens();
                self.config.personalization.settings_liquid_tone = tone;
                self.liquid_tone_seg.set_target(liquid_tone_index(tone));
                self.transition_settings_palette(from);
                self.persist_and_broadcast();
            }
            Message::SettingsGlassOpacityChanged(v) => {
                self.config.personalization.settings_glass_opacity = v;
                self.motion.theme_blend = SpringValue::settled(1.0);
                self.persist_and_broadcast();
            }
            Message::GlassRefractionChanged(v) => {
                self.config.personalization.glass_refraction = v;
                self.persist_and_broadcast();
            }
            Message::ToggleGlassSpecularGlint(v) => {
                self.config.personalization.glass_specular_glint = v;
                self.persist_and_broadcast();
            }
            Message::SetPreviewState(state) => {
                self.preview_state = state;
                let idx = match state {
                    NotchState::Dormant => 0.0,
                    NotchState::HoverPeek => 1.0,
                    NotchState::ExpandedPanel => 2.0,
                };
                self.preview_seg_pos.set_target(idx);
                self.refresh_preview_targets();
            }
            Message::TogglePress(key, down) => {
                self.motion.toggle_stretch(key, down);
            }
            Message::CardPress(key, down) => {
                self.motion.card_scale(key, down);
            }
            Message::ToggleAutostart(val) => match set_autostart(val) {
                Ok(()) => {
                    self.autostart = val;
                    self.config.general.launch_on_startup = val;
                    self.persist_and_broadcast();
                    self.status_banner = Some(("开机自启设置已更新".into(), true));
                }
                Err(e) => {
                    self.status_banner = Some((format!("写入开机自启失败: {e}"), false));
                }
            },
            Message::ToggleIslandVisible(val) => {
                self.config.general.island_visible = val;
                self.persist_and_broadcast();
            }
            Message::SetFontScale(scale) => {
                self.config.personalization.font_scale = scale;
                self.font_seg_pos.set_target(font_scale_index(scale) as f32);
                self.persist_and_broadcast();
            }
            Message::ToggleBoldText(v) => {
                self.config.personalization.bold_text = v;
                self.persist_and_broadcast();
            }
            Message::SetFontPreset(preset) => {
                self.config.personalization.font_preset = preset;
                self.font_preset_seg.set_target(font_preset_index(preset));
                self.persist_and_broadcast();
                self.status_banner = Some((
                    "主岛字体已实时更新（设置中心字体重启设置窗后生效）".into(),
                    true,
                ));
            }
            Message::CustomFontChanged(family) => {
                self.config.personalization.custom_font_family = family;
            }
            Message::ApplyCustomFont => {
                self.config.personalization.font_preset = FontPreset::Custom;
                self.font_preset_seg
                    .set_target(font_preset_index(FontPreset::Custom));
                self.persist_and_broadcast();
                self.status_banner = Some((
                    "已保存自定义字体配置（主岛即时生效，设置页重开后应用）".into(),
                    true,
                ));
            }
            Message::IslandWidthChanged(v) => {
                self.config.personalization.island_width = v.round();
                self.persist_and_broadcast();
            }
            Message::DormantHeightChanged(v) => {
                self.config.personalization.dormant_height = v.round();
                self.persist_and_broadcast();
            }
            Message::HoverHeightChanged(v) => {
                self.config.personalization.hover_height = v.round();
                self.persist_and_broadcast();
            }
            Message::ExpandedHeightChanged(v) => {
                self.config.personalization.expanded_height = v.round();
                self.persist_and_broadcast();
            }
            Message::HoverDelayChanged(v) => {
                self.config.personalization.hover_delay_ms = v;
                self.persist_and_broadcast();
            }
            Message::CollapseDelayChanged(v) => {
                self.config.personalization.collapse_delay_ms = v;
                self.persist_and_broadcast();
            }
            Message::EarRadiusChanged(v) => {
                self.config.personalization.ear_radius = v.round();
                self.persist_and_broadcast();
            }
            Message::CornerRadiusChanged(v) => {
                self.config.personalization.bottom_radius = v.round();
                self.persist_and_broadcast();
            }
            Message::GlassOpacityChanged(v) => {
                self.config.personalization.glass_opacity = (v * 100.0).round() / 100.0;
                self.persist_and_broadcast();
            }
            Message::BlurDownscaleChanged(v) => {
                self.config.personalization.blur_downscale = v;
                self.persist_and_broadcast();
            }
            Message::ToggleLiuliDynamicColor(v) => {
                let from = self.tokens();
                self.config.personalization.liuli_dynamic_color = v;
                self.persist_and_broadcast();
                self.transition_settings_palette(from);
            }
            Message::LiuliBlurStrengthChanged(v) => {
                self.config.personalization.liuli_blur_strength = v.round().clamp(4.0, 36.0);
                self.persist_and_broadcast();
            }
            Message::LiuliGlassOpacityChanged(v) => {
                self.config.personalization.liuli_glass_opacity =
                    ((v * 100.0).round() / 100.0).clamp(0.18, 0.88);
                self.persist_and_broadcast();
            }
            Message::LiuliSaturationChanged(v) => {
                self.config.personalization.liuli_saturation =
                    ((v * 20.0).round() / 20.0).clamp(1.0, 2.2);
                self.persist_and_broadcast();
            }
            Message::LiuliRimGlowChanged(v) => {
                self.config.personalization.liuli_rim_glow =
                    ((v * 20.0).round() / 20.0).clamp(0.0, 1.5);
                self.persist_and_broadcast();
            }
            Message::RefreshWallpaperPalette => {
                let from = self.tokens();
                self.wallpaper_palette = sample_current_wallpaper();
                self.transition_settings_palette(from);
                self.persist_and_broadcast();
                self.status_banner = Some((
                    format!(
                        "已重新提取桌面壁纸琉璃色板（主色 #{:06X}）并同步至灵动岛与所有悬浮窗",
                        self.wallpaper_palette.source_rgb
                    ),
                    true,
                ));
            }
            Message::SetThemeMode(mode) => {
                self.config.personalization.theme_mode = mode;
                self.persist_and_broadcast();
            }
            Message::SetIslandStyle(style) => {
                self.config.personalization.island_style = style;
                self.island_style_seg.set_target(island_style_index(style));
                self.persist_and_broadcast();
            }
            Message::SetMediaVisualEffect(effect) => {
                self.config.personalization.media_visual_effect = effect;
                self.media_fx_seg.set_target(media_fx_index(effect));
                self.persist_and_broadcast();
            }
            Message::MediaBeatIntensityChanged(v) => {
                self.config.personalization.media_beat_intensity = (v * 100.0).round() / 100.0;
                self.persist_and_broadcast();
            }
            Message::TogglePeekPinned(v) => {
                self.config.personalization.peek_pinned = v;
                self.persist_and_broadcast();
            }
            Message::ToggleSmartImmersiveLyrics(v) => {
                self.config.personalization.smart_immersive_lyrics = v;
                self.persist_and_broadcast();
            }
            Message::ToggleWheelResizeIsland(v) => {
                self.config.personalization.wheel_resize_island = v;
                self.persist_and_broadcast();
            }
            Message::ToggleLiquidMotion(v) => {
                self.config.personalization.enable_liquid_motion = v;
                self.persist_and_broadcast();
            }
            Message::ToggleWheelCycle(v) => {
                self.config.personalization.enable_wheel_cycle = v;
                self.persist_and_broadcast();
            }
            Message::TogglePeekOnActivity(v) => {
                self.config.personalization.peek_on_activity = v;
                self.persist_and_broadcast();
            }
            Message::ToggleOnlineLyrics(v) => {
                self.config.personalization.enable_online_lyrics = v;
                self.persist_and_broadcast();
            }
            Message::ToggleForceSimplifiedLyrics(v) => {
                self.config.personalization.force_simplified_chinese_lyrics = v;
                self.persist_and_broadcast();
            }
            Message::StepLyricOffsetMs(delta) => {
                let next = (self.config.personalization.lyric_offset_ms + delta).clamp(-5000, 5000);
                self.config.personalization.lyric_offset_ms = next;
                self.persist_and_broadcast();
            }
            Message::ResetLyricOffsetMs => {
                self.config.personalization.lyric_offset_ms = 0;
                self.persist_and_broadcast();
            }
            Message::ToggleDesktopLyrics(v) => {
                self.config.personalization.enable_desktop_lyrics = v;
                self.persist_and_broadcast();
                if v {
                    if let Ok(exe) = std::env::current_exe() {
                        let _ = std::process::Command::new(exe)
                            .args(["--widget", "builtin.desktop_lyrics"])
                            .spawn();
                    }
                }
            }
            Message::ToggleDesktopLyricsLocked(v) => {
                self.config.personalization.desktop_lyrics_locked = v;
                self.persist_and_broadcast();
            }
            Message::WidgetCycleTheme(id) => {
                let mut cfg = load_widget_config(&id);
                cfg.theme = cfg.theme.next();
                match save_widget_config(&cfg) {
                    Ok(()) => {
                        broadcast_reload_config();
                        self.status_banner = Some((
                            format!("已切换悬浮窗（{id}）主题为 {}", cfg.theme.label()),
                            true,
                        ));
                    }
                    Err(e) => {
                        self.status_banner = Some((format!("保存悬浮窗配置失败: {e}"), false))
                    }
                }
            }
            Message::WidgetToggleTopmost(id) => {
                let mut cfg = load_widget_config(&id);
                cfg.always_on_top = !cfg.always_on_top;
                if let Err(e) = save_widget_config(&cfg) {
                    self.status_banner = Some((format!("保存悬浮窗配置失败: {e}"), false));
                } else {
                    broadcast_reload_config();
                }
            }
            Message::WidgetToggleAutoStart(id) => {
                let mut cfg = load_widget_config(&id);
                cfg.auto_start = !cfg.auto_start;
                if let Err(e) = save_widget_config(&cfg) {
                    self.status_banner = Some((format!("保存悬浮窗配置失败: {e}"), false));
                } else {
                    broadcast_reload_config();
                    self.status_banner = Some((
                        if cfg.auto_start {
                            format!("悬浮窗（{id}）已设为随灵动岛自启")
                        } else {
                            format!("悬浮窗（{id}）已取消随岛自启")
                        },
                        true,
                    ));
                }
            }
            Message::WidgetToggleGridSnap(id) => {
                let mut cfg = load_widget_config(&id);
                cfg.grid_snap = !cfg.grid_snap;
                if let Err(e) = save_widget_config(&cfg) {
                    self.status_banner = Some((format!("保存悬浮窗配置失败: {e}"), false));
                } else {
                    broadcast_reload_config();
                }
            }
            Message::WidgetResetLayout(id) => {
                let mut cfg = load_widget_config(&id);
                cfg.x = None;
                cfg.y = None;
                cfg.width = None;
                cfg.height = None;
                cfg.collapsed = false;
                if let Err(e) = save_widget_config(&cfg) {
                    self.status_banner = Some((format!("重置悬浮窗失败: {e}"), false));
                } else {
                    broadcast_reload_config();
                    self.status_banner =
                        Some((format!("已恢复悬浮窗（{id}）默认尺寸与位置"), true));
                }
            }
            Message::FileBoxPathChanged(id, value) => {
                if id == "builtin.file_box:work" {
                    self.work_file_box_path_draft = value;
                } else {
                    self.file_box_path_draft = value;
                }
            }
            Message::SaveFileBoxPath(id) => {
                let raw = if id == "builtin.file_box:work" {
                    self.work_file_box_path_draft.trim().to_string()
                } else {
                    self.file_box_path_draft.trim().to_string()
                };
                if !raw.is_empty() && !std::path::Path::new(&raw).is_dir() {
                    self.status_banner = Some((format!("目录不存在或不可访问：{raw}"), false));
                } else {
                    let mut cfg = load_widget_config(&id);
                    cfg.folder_path = if raw.is_empty() { None } else { Some(raw) };
                    match save_widget_config(&cfg) {
                        Ok(()) => {
                            broadcast_reload_config();
                            self.status_banner = Some((
                                format!("已更新收纳盒（{id}）绑定目录，新开/刷新后立即生效"),
                                true,
                            ));
                        }
                        Err(e) => {
                            self.status_banner = Some((format!("保存目录失败: {e}"), false));
                        }
                    }
                }
            }
            Message::ToggleNotifyWpnDb(v) => {
                self.config.notifications.enable_wpn_db = v;
                self.persist_and_broadcast();
            }
            Message::ToggleNotifyUiaChat(v) => {
                self.config.notifications.enable_uia_chat = v;
                self.persist_and_broadcast();
            }
            Message::ToggleNotifyQq(v) => {
                self.config.notifications.enable_qq = v;
                self.persist_and_broadcast();
            }
            Message::ToggleNotifyWechat(v) => {
                self.config.notifications.enable_wechat = v;
                self.persist_and_broadcast();
            }
            Message::ToggleNotifyEmailToast(v) => {
                self.config.notifications.enable_email_toast = v;
                self.persist_and_broadcast();
            }
            Message::ToggleNotifyPhoneLink(v) => {
                self.config.notifications.enable_phone_link = v;
                self.persist_and_broadcast();
            }
            Message::ToggleNotifyAutoCopyOtp(v) => {
                self.config.notifications.auto_copy_otp = v;
                self.persist_and_broadcast();
            }
            Message::ToggleLanSmsEnabled(v) => {
                self.config.notifications.lan_sms_enabled = v;
                self.lan_sms_ip = detect_local_lan_ipv4();
                self.persist_and_broadcast();
            }
            Message::LanSmsPortDraftChanged(v) => {
                self.lan_sms_port_draft = v;
            }
            Message::SaveLanSmsPort => match self.lan_sms_port_draft.trim().parse::<u16>() {
                Ok(port) if port >= 1024 => {
                    self.config.notifications.lan_sms_port = port;
                    self.lan_sms_port_draft = port.to_string();
                    self.persist_and_broadcast();
                    self.status_banner = Some((format!("局域网短信监听端口已更新为 {port}"), true));
                }
                _ => {
                    self.status_banner = Some(("请输入 1024–65535 之间的有效端口号".into(), false));
                }
            },
            Message::RotateLanSmsToken => match rotate_lan_sms_token() {
                Ok(new_token) => {
                    self.lan_sms_token = new_token;
                    broadcast_reload_config();
                    self.status_banner = Some((
                        "已轮换局域网短信配对密钥（DPAPI 加密保存），请重新扫码或更新快捷指令"
                            .into(),
                        true,
                    ));
                }
                Err(e) => {
                    self.status_banner = Some((format!("轮换配对密钥失败: {e}"), false));
                }
            },
            Message::CopyLanSmsTemplate(kind) => {
                let port = self.config.notifications.lan_sms_port;
                let url = format!("http://{}:{}/v1/sms", self.lan_sms_ip, port);
                let snippet = match kind {
                    "url" => url,
                    "ios" => format!(
                        "iOS 快捷指令（收到短信自动化）:\nURL: {url}\n方法: POST\n请求头:\n  X-XzIsland-Token: {}\n  Content-Type: application/json\n请求体 (JSON):\n  {{\"sender\": \"短信发件人\", \"body\": \"短信内容\"}}",
                        self.lan_sms_token
                    ),
                    "android" => format!(
                        "Android SmsForwarder Webhook:\nWebServer: {url}\nHeaders:\n  X-XzIsland-Token: {}\n  Content-Type: application/json\nBody:\n  {{\"sender\": \"[from]\", \"body\": \"[org_content]\"}}",
                        self.lan_sms_token
                    ),
                    _ => build_lan_sms_pairing_payload(&self.lan_sms_ip, port, &self.lan_sms_token),
                };
                match write_clipboard_text(snippet) {
                    Ok(()) => {
                        self.status_banner =
                            Some(("已复制局域网短信配对模板到剪贴板".into(), true));
                    }
                    Err(e) => {
                        self.status_banner = Some((format!("写入剪贴板失败: {e}"), false));
                    }
                }
            }
            Message::SendTestLanSms => {
                if !self.config.notifications.lan_sms_enabled {
                    self.status_banner = Some((
                        "请先开启「局域网手机短信验证码接收」开关，并确保灵动岛主程序正在运行"
                            .into(),
                        false,
                    ));
                } else {
                    match send_local_test_sms(
                        self.config.notifications.lan_sms_port,
                        &self.lan_sms_token,
                    ) {
                        Ok(msg) => {
                            self.status_banner = Some((format!("测试短信已送达：{msg}"), true));
                        }
                        Err(e) => {
                            self.status_banner = Some((format!("测试短信发送失败: {e}"), false));
                        }
                    }
                }
            }
            Message::ToggleImapEnabled(v) => {
                self.config.notifications.imap_enabled = v;
                self.persist_and_broadcast();
            }
            Message::ApplyImapPreset(host, port) => {
                self.imap_host_draft = host.to_string();
                self.imap_port_draft = port.to_string();
            }
            Message::ImapHostDraftChanged(v) => {
                self.imap_host_draft = v;
            }
            Message::ImapPortDraftChanged(v) => {
                self.imap_port_draft = v;
            }
            Message::ImapUserDraftChanged(v) => {
                self.imap_user_draft = v;
            }
            Message::ImapPassDraftChanged(v) => {
                self.imap_pass_draft = v;
            }
            Message::SaveImapSettings => {
                let port = self
                    .imap_port_draft
                    .trim()
                    .parse::<u16>()
                    .unwrap_or(993)
                    .clamp(1, 65535);
                self.config.notifications.imap_host = self.imap_host_draft.trim().to_string();
                self.config.notifications.imap_port = port;
                self.config.notifications.imap_user = self.imap_user_draft.trim().to_string();
                self.imap_port_draft = port.to_string();
                if !self.imap_pass_draft.trim().is_empty() {
                    match save_imap_password(self.imap_pass_draft.trim()) {
                        Ok(()) => {
                            self.imap_pass_draft.clear();
                            self.imap_has_saved_password = true;
                        }
                        Err(e) => {
                            self.status_banner =
                                Some((format!("DPAPI 加密保存邮箱授权码失败: {e}"), false));
                            return Task::none();
                        }
                    }
                }
                self.persist_and_broadcast();
                self.status_banner = Some((
                    "已保存本地加密邮箱 IMAPS 配置（授权码仅存放于 DPAPI 密文）".into(),
                    true,
                ));
            }
            Message::TestImapConnection => {
                let host = self.imap_host_draft.trim();
                let port = self.imap_port_draft.trim().parse::<u16>().unwrap_or(993);
                let user = self.imap_user_draft.trim();
                let pass = if !self.imap_pass_draft.trim().is_empty() {
                    Some(self.imap_pass_draft.trim().to_string())
                } else {
                    load_imap_password()
                };
                match pass {
                    Some(password) if !host.is_empty() && !user.is_empty() => {
                        match test_imap_connection(host, port, user, &password) {
                            Ok(info) => {
                                self.status_banner =
                                    Some((format!("IMAPS 连接测试成功：{info}"), true));
                            }
                            Err(e) => {
                                self.status_banner = Some((format!("IMAPS 测试失败：{e}"), false));
                            }
                        }
                    }
                    _ => {
                        self.status_banner =
                            Some(("请先填写完整的 IMAPS 主机、账号与邮箱授权码".into(), false));
                    }
                }
            }
            Message::ToggleWorkbenchTab(v) => {
                self.config.toolbox.enable_workbench_tab = v;
                self.persist_and_broadcast();
            }
            Message::TogglePomodoro(v) => {
                self.config.toolbox.enable_pomodoro = v;
                self.persist_and_broadcast();
            }
            Message::PomodoroMinutesChanged(mins) => {
                self.config.toolbox.pomodoro_default_minutes = mins.clamp(1, 180);
                self.persist_and_broadcast();
            }
            Message::ToggleFileShelf(v) => {
                self.config.toolbox.enable_file_shelf = v;
                self.persist_and_broadcast();
            }
            Message::ToggleScratchpad(v) => {
                self.config.toolbox.enable_scratchpad = v;
                self.persist_and_broadcast();
            }
            Message::ToggleTransientHud(v) => {
                self.config.toolbox.enable_transient_hud = v;
                self.persist_and_broadcast();
            }
            Message::TogglePrivacyDots(v) => {
                self.config.toolbox.enable_privacy_dots = v;
                self.persist_and_broadcast();
            }
            Message::ToggleOtpDetect(v) => {
                self.config.toolbox.enable_otp_detect = v;
                self.persist_and_broadcast();
            }
            Message::ToggleBluetoothBattery(v) => {
                self.config.toolbox.enable_bluetooth_battery = v;
                self.persist_and_broadcast();
            }
            Message::NoteDraftChanged(text) => {
                self.note_draft = text;
            }
            Message::AddSettingsNote => {
                let text = self.note_draft.trim().to_string();
                if !text.is_empty() {
                    let now_ms = unix_time_ms();
                    self.notes.insert(
                        0,
                        QuickNote {
                            id: format!("note-{now_ms}"),
                            text,
                            done: false,
                            created_ms: now_ms,
                        },
                    );
                    self.notes.truncate(NOTES_LIMIT);
                    self.note_draft.clear();
                    if let Err(err) = save_notes(&self.notes) {
                        self.status_banner = Some((format!("保存速记失败: {err}"), false));
                    } else {
                        broadcast_reload_config();
                    }
                }
            }
            Message::RemoveSettingsNote(idx) => {
                if idx < self.notes.len() {
                    self.notes.remove(idx);
                    if let Err(err) = save_notes(&self.notes) {
                        self.status_banner = Some((format!("保存速记失败: {err}"), false));
                    } else {
                        broadcast_reload_config();
                    }
                }
            }
            Message::TogglePeekModule(kind) => {
                if let Some(item) = self
                    .config
                    .personalization
                    .peek_bar
                    .items
                    .iter_mut()
                    .find(|item| item.kind == kind)
                {
                    item.enabled = !item.enabled;
                    self.persist_and_broadcast();
                }
            }
            Message::MovePeekModule(idx, delta) => {
                let len = self.config.personalization.peek_bar.items.len() as isize;
                let target = idx as isize + delta;
                if (0..len).contains(&target) {
                    self.config
                        .personalization
                        .peek_bar
                        .items
                        .swap(idx, target as usize);
                    self.persist_and_broadcast();
                }
            }
            Message::ResetPeekBar => {
                self.config.personalization.peek_bar = PeekBarConfig::default();
                self.persist_and_broadcast();
                self.status_banner = Some(("第一层悬停胶囊微模块已恢复默认组合".into(), true));
            }
            Message::MoveColumn(idx, delta) => {
                let target = idx as isize + delta;
                if (0..3).contains(&target) {
                    let target = target as usize;
                    self.config
                        .personalization
                        .home_layout
                        .columns
                        .swap(idx, target);
                    let modules = &mut self.config.personalization.home_layout.modules;
                    if idx < modules.len() && target < modules.len() {
                        modules.swap(idx, target);
                    }
                    self.persist_and_broadcast();
                }
            }
            Message::MoveTile(idx, delta) => {
                let target = idx as isize + delta;
                if (0..4).contains(&target) {
                    self.config
                        .personalization
                        .home_layout
                        .quick_tiles
                        .swap(idx, target as usize);
                    self.persist_and_broadcast();
                }
            }
            Message::ResetHomeLayout => {
                self.config.personalization.home_layout = HomeLayoutConfig::default();
                self.persist_and_broadcast();
                self.status_banner = Some(("悬浮窗主页模块与快捷磁贴排布已恢复默认".into(), true));
            }
            Message::ResetModuleProportions => {
                let p = &mut self.config.personalization;
                for item in &mut p.peek_bar.items {
                    item.size_tier = ModuleSizeTier::Auto;
                    item.width_weight = 1.0;
                }
                for item in &mut p.home_layout.modules {
                    item.size_tier = ModuleSizeTier::Auto;
                    item.width_weight = 1.0;
                }
                self.persist_and_broadcast();
                self.status_banner =
                    Some(("灵动岛全部模块宽度比例与宽态档位已恢复自动".into(), true));
            }
            Message::SetClockTimezone(minutes, label) => {
                self.config.personalization.clock.timezone = match minutes {
                    Some(offset) => ClockTimezone::UtcOffset {
                        minutes: offset,
                        label: label.to_owned(),
                    },
                    None => ClockTimezone::System,
                };
                self.persist_and_broadcast();
            }
            Message::StepClockOffset(delta) => {
                let current = match &self.config.personalization.clock.timezone {
                    ClockTimezone::System => 480,
                    ClockTimezone::UtcOffset { minutes, .. } => *minutes,
                };
                let next = (current + delta).clamp(-720, 840);
                let sign = if next < 0 { '-' } else { '+' };
                let abs = next.unsigned_abs();
                let label = if abs % 60 == 0 {
                    format!("UTC{sign}{}", abs / 60)
                } else {
                    format!("UTC{sign}{}:{:02}", abs / 60, abs % 60)
                };
                self.config.personalization.clock.timezone = ClockTimezone::UtcOffset {
                    minutes: next,
                    label,
                };
                self.persist_and_broadcast();
            }
            Message::ToggleClock24h(v) => {
                self.config.personalization.clock.use_24h = v;
                self.persist_and_broadcast();
            }
            Message::ToggleClockSeconds(v) => {
                self.config.personalization.clock.show_seconds = v;
                self.persist_and_broadcast();
            }
            Message::ToggleClockTzTag(v) => {
                self.config.personalization.clock.show_tz_tag = v;
                self.persist_and_broadcast();
            }
            Message::ResetPersonalization => {
                let p = &self.config.personalization;
                self.config.personalization = xz_core::PersonalizationConfig {
                    settings_ui_theme: p.settings_ui_theme,
                    settings_liquid_tone: p.settings_liquid_tone,
                    settings_glass_opacity: p.settings_glass_opacity,
                    enable_online_lyrics: p.enable_online_lyrics,
                    ..Default::default()
                };
                self.font_seg_pos.set_target(1.0);
                self.font_preset_seg.set_target(0.0);
                self.island_style_seg.set_target(0.0);
                self.media_fx_seg.set_target(0.0);
                self.persist_and_broadcast();
                self.persist_and_broadcast();
                self.status_banner = Some(("已恢复推荐 560 px 三态参数".into(), true));
            }
            Message::SetGpuPreference(pref) => {
                self.config.performance.gpu_preference = pref;
                self.persist_and_broadcast();
                self.status_banner = Some((
                    format!(
                        "灵动岛 GPU 渲染适配器已切换为：{}",
                        gpu_pref_label(pref, &self.gpu_adapters)
                    ),
                    true,
                ));
            }
            Message::SetSettingsRenderer(mode) => {
                self.config.performance.settings_renderer = mode;
                self.renderer_seg_pos.set_target(match mode {
                    SettingsRendererMode::AutoGpu => 0.0,
                    SettingsRendererMode::SoftwareLight => 1.0,
                });
                self.persist_and_broadcast();
                self.status_banner = Some((
                    "已保存设置中心渲染引擎，重新打开设置窗口后生效".into(),
                    true,
                ));
            }
            Message::SetFpsMode(mode) => {
                self.config.performance.fps_mode = mode;
                self.fps_seg_pos.set_target(fps_preset_index(mode) as f32);
                self.persist_and_broadcast();
                self.status_banner = Some((
                    match mode {
                        FpsMode::Auto => "已切换至智能自适应帧率".into(),
                        FpsMode::Manual(f) => format!("已手动锁定渲染上限为 {f} FPS"),
                    },
                    true,
                ));
            }
            Message::ToggleZeroFpsSleep(v) => {
                self.config.performance.dormant_zero_fps_sleep = v;
                self.persist_and_broadcast();
            }
            Message::ToggleBatteryThrottle(v) => {
                self.config.performance.battery_saver_throttle = v;
                self.persist_and_broadcast();
            }
            Message::ToggleFullscreenPause(v) => {
                self.config.performance.fullscreen_pause = v;
                self.persist_and_broadcast();
            }
            Message::TogglePerfOverlay(v) => {
                self.config.performance.show_perf_overlay = v;
                self.persist_and_broadcast();
            }
            Message::TogglePlugin(id) => {
                let disabled = &mut self.config.plugins.disabled_plugin_ids;
                if disabled.contains(&id) {
                    disabled.retain(|x| x != &id);
                } else {
                    disabled.push(id);
                }
                self.plugins = load_external_plugins(&self.config.plugins);
                self.persist_and_broadcast();
            }
            Message::ReloadPlugins => {
                self.plugins = load_external_plugins(&self.config.plugins);
                broadcast_reload_config();
                self.status_banner = Some((
                    format!("热重载完成，当前发现 {} 个外部扩展插件", self.plugins.len()),
                    true,
                ));
            }
            Message::SelectPluginsSubTab(subtab) => {
                self.plugins_subtab = subtab;
                let idx = match subtab {
                    PluginsSubTab::Installed => 0.0,
                    PluginsSubTab::Marketplace => 1.0,
                    PluginsSubTab::PromptStudio => 2.0,
                };
                self.plugin_subtab_seg.set_target(idx);
                if subtab == PluginsSubTab::Marketplace
                    && matches!(self.marketplace_state, MarketplaceFetchState::Idle)
                {
                    self.start_marketplace_fetch();
                }
            }
            Message::SetPluginCategoryFilter(filter) => {
                self.plugin_category_filter = filter;
            }
            Message::OpenPluginsFolder => {
                let dir = xz_plugins::ensure_plugins_dir();
                let _ = std::process::Command::new("explorer.exe").arg(dir).spawn();
            }
            Message::LaunchFloatingWidget(id) => match std::env::current_exe() {
                Ok(exe) => match std::process::Command::new(exe)
                    .args(["--widget", &id])
                    .spawn()
                {
                    Ok(_) => {
                        self.status_banner = Some((
                            format!("已开启插件独立悬浮窗（{id}），支持拖动与独立切换 5 套主题"),
                            true,
                        ));
                    }
                    Err(err) => {
                        self.status_banner = Some((format!("启动悬浮窗失败: {err}"), false));
                    }
                },
                Err(err) => {
                    self.status_banner = Some((format!("无法定位主程序路径: {err}"), false));
                }
            },
            Message::UninstallPlugin(id) => match uninstall_plugin_by_id(&id, &plugins_dir()) {
                Ok(()) => {
                    self.config
                        .plugins
                        .disabled_plugin_ids
                        .retain(|disabled| disabled != &id);
                    self.plugins = load_external_plugins(&self.config.plugins);
                    self.persist_and_broadcast();
                    self.status_banner = Some((format!("已卸载插件 {id}"), true));
                }
                Err(err) => {
                    self.status_banner = Some((format!("卸载插件失败: {err}"), false));
                }
            },
            Message::RefreshMarketplace => {
                self.start_marketplace_fetch();
            }
            Message::MarketplaceQueryChanged(q) => {
                self.marketplace_query = q;
            }
            Message::MarketplaceUrlChanged(url) => {
                self.marketplace_url_draft = url;
            }
            Message::SaveMarketplaceUrl => {
                let trimmed = self.marketplace_url_draft.trim().to_string();
                if trimmed.is_empty() || validate_public_https_url(&trimmed).is_ok() {
                    self.config.plugins.marketplace_url = trimmed;
                    self.marketplace_url_draft = self.config.plugins.marketplace_url.clone();
                    self.persist_and_broadcast();
                    self.start_marketplace_fetch();
                    self.status_banner = Some(("已更新市场加速源并重新拉取清单".into(), true));
                } else {
                    self.status_banner = Some((
                        "市场加速源必须为公开 https:// 地址（或留空恢复双默认源）".into(),
                        false,
                    ));
                }
            }
            Message::InstallMarketplacePlugin(entry) => {
                if self.marketplace_op_rx.is_none() {
                    let id = entry.id.clone();
                    self.installing_plugin_id = Some(id.clone());
                    let custom = self.config.plugins.marketplace_url.clone();
                    let target_dir = plugins_dir();
                    let fallback_dir = app_root_dir()
                        .join("marketplace")
                        .join("plugins")
                        .join(&entry.slug);
                    let (tx, rx) = mpsc::channel();
                    self.marketplace_op_rx = Some(rx);
                    std::thread::spawn(move || {
                        let custom_opt = (!custom.trim().is_empty()).then_some(custom.as_str());
                        let mut res =
                            install_marketplace_plugin(&entry, custom_opt, &target_dir, None);
                        if res.is_err() && fallback_dir.is_dir() {
                            res = install_marketplace_plugin(
                                &entry,
                                custom_opt,
                                &target_dir,
                                Some(&fallback_dir),
                            );
                        }
                        let _ = tx.send((id, res));
                    });
                }
            }
            Message::LocalImportPathChanged(path) => {
                self.local_import_draft = path;
            }
            Message::ImportLocalPlugin => {
                let raw = self.local_import_draft.trim().trim_matches('"');
                if raw.is_empty() {
                    self.status_banner = Some(("请先填写本地插件目录路径".into(), false));
                } else {
                    match import_local_plugin_dir(std::path::Path::new(raw), &plugins_dir()) {
                        Ok(card) => {
                            self.local_import_draft.clear();
                            self.config
                                .plugins
                                .disabled_plugin_ids
                                .retain(|id| id != &card.manifest.id);
                            self.plugins = load_external_plugins(&self.config.plugins);
                            self.persist_and_broadcast();
                            self.status_banner = Some((
                                format!(
                                    "已安全导入本地插件「{}」到独立 plugins/ 目录",
                                    card.manifest.name
                                ),
                                true,
                            ));
                        }
                        Err(err) => {
                            self.status_banner = Some((format!("导入本地插件失败: {err}"), false));
                        }
                    }
                }
            }
            Message::SelectPromptKind(kind) => {
                self.prompt_kind = kind;
            }
            Message::CopyAgentPrompt => {
                let prompt = render_agent_prompt(self.prompt_kind);
                match write_clipboard_text(prompt) {
                    Ok(()) => {
                        self.status_banner = Some((
                            format!(
                                "已复制「{}」Prompt 模板到剪贴板，可直接发给 AI Agent",
                                self.prompt_kind.label()
                            ),
                            true,
                        ));
                    }
                    Err(e) => {
                        self.status_banner = Some((format!("写入剪贴板失败: {e}"), false));
                    }
                }
            }
            Message::CheckForUpdates => {
                if self.update_rx.is_none() {
                    let (tx, rx) = mpsc::channel();
                    self.update_rx = Some(rx);
                    self.update_state = UpdateCheckState::Checking;
                    std::thread::spawn(move || {
                        let res = check_github_release(env!("CARGO_PKG_VERSION"), GITHUB_REPO);
                        let _ = tx.send(res);
                    });
                }
            }
            Message::OpenAiFolder => {
                let target = if ai_dir().exists() {
                    ai_dir()
                } else {
                    app_root_dir()
                };
                let _ = std::process::Command::new("explorer.exe")
                    .arg(target)
                    .spawn();
            }
            Message::CopyAiContext => {
                let payload = serde_json::json!({
                    "name": "XzIsland Native",
                    "version": env!("CARGO_PKG_VERSION"),
                    "repository": GITHUB_REPO,
                    "releases_url": GITHUB_RELEASES_URL,
                    "paths": {
                        "app_root": app_root_dir(),
                        "plugins_dir": plugins_dir(),
                        "data_dir": app_data_dir(),
                        "ai_dir": ai_dir(),
                        "config_path": config_path(),
                    },
                    "plugins": self.plugins.iter().map(|p| {
                        serde_json::json!({
                            "id": p.manifest.id,
                            "name": p.manifest.name,
                            "kind": p.manifest.kind,
                            "enabled": p.enabled,
                        })
                    }).collect::<Vec<_>>(),
                    "quickstart": "Run `xz-island.exe --ai-context` or read `<app_root>/ai/AI_QUICKSTART.md`",
                });
                let text_out =
                    serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string());
                match write_clipboard_text(text_out) {
                    Ok(()) => {
                        self.status_banner = Some((
                            "已复制 JSON 格式 AI 上手上下文到剪贴板，可直接粘贴给任意 AI Agent"
                                .into(),
                            true,
                        ));
                    }
                    Err(e) => {
                        self.status_banner = Some((format!("写入剪贴板失败: {e}"), false));
                    }
                }
            }
            Message::OpenPublicUrl(raw_url) => match validate_public_https_url(&raw_url) {
                Ok(safe_url) => {
                    let _ = std::process::Command::new("rundll32.exe")
                        .args(["url.dll,FileProtocolHandler", &safe_url])
                        .spawn();
                }
                Err(err) => {
                    self.status_banner = Some((format!("已拦截不安全外链: {err}"), false));
                }
            },
            Message::SetMonitorStrategy(strategy) => {
                self.config.display.monitor_strategy = strategy;
                self.persist_and_broadcast();
            }
            Message::ToggleHideFullscreen(v) => {
                self.config.display.hide_in_fullscreen = v;
                self.persist_and_broadcast();
            }
            Message::ToggleClickThrough(v) => {
                self.config.display.click_through_when_dormant = v;
                self.persist_and_broadcast();
            }
            Message::ToggleBrowserSmartGuard(v) => {
                self.config.display.browser_smart_guard = v;
                self.persist_and_broadcast();
            }
            Message::HoverTriggerWidthChanged(v) => {
                self.config.display.hover_trigger_width_ratio = (v * 100.0).round() / 100.0;
                self.persist_and_broadcast();
            }
            Message::BrowserDwellChanged(v) => {
                self.config.display.browser_dwell_ms = v;
                self.persist_and_broadcast();
            }
            Message::MaxTriggerSpeedChanged(v) => {
                self.config.display.max_trigger_speed_px_s = v.round();
                self.persist_and_broadcast();
            }
        }
        Task::none()
    }

    fn view_panel_topbar(&self, tokens: ThemeTokens) -> Element<'_, Message> {
        let drag_strip = mouse_area(
            container(
                row![
                    horizontal_space(),
                    text(self.active_renderer_label)
                        .size(11.0)
                        .color(tokens.text_muted),
                ]
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .padding([0, 12])
            .align_y(Vertical::Center),
        )
        .on_press(Message::TitlebarPress);

        let max_icon = if self.window_maximized {
            CaptionIconKind::Restore
        } else {
            CaptionIconKind::Maximize
        };

        let controls = row![
            window_caption_button(
                tokens,
                CaptionIconKind::Minimize,
                false,
                Message::MinimizeWindow,
            ),
            window_caption_button(tokens, max_icon, false, Message::ToggleMaximize),
            window_caption_button(tokens, CaptionIconKind::Close, true, Message::CloseWindow),
        ]
        .spacing(2)
        .padding(Padding {
            top: 4.0,
            right: 8.0,
            bottom: 0.0,
            left: 0.0,
        })
        .align_y(Alignment::Center);

        container(row![drag_strip, controls].align_y(Alignment::Center))
            .width(Length::Fill)
            .height(Length::Fixed(40.0))
            .into()
    }

    fn view(&self) -> Element<'_, Message> {
        let tokens = self.tokens();
        let sidebar = self.view_sidebar(tokens);
        let topbar = self.view_panel_topbar(tokens);
        let content = self.view_content(tokens);

        let floating_panel = container(
            column![topbar, content]
                .spacing(0)
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(tokens.canvas_bg)),
            border: Border {
                color: if tokens.is_liquid {
                    tokens.border_subtle
                } else {
                    Color::TRANSPARENT
                },
                width: if tokens.is_liquid { 0.65 } else { 0.0 },
                radius: border::radius(18.0),
            },
            shadow: iced::Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, if tokens.is_light { 0.07 } else { 0.24 }),
                offset: iced::Vector::new(0.0, 6.0),
                blur_radius: 22.0,
            },
            ..Default::default()
        });

        let workspace_frame = container(floating_panel)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(Padding {
                top: 8.0,
                right: 10.0,
                bottom: 10.0,
                left: 0.0,
            });

        container(
            row![sidebar, workspace_frame]
                .spacing(0)
                .height(Length::Fill)
                .width(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(tokens.shell_bg)),
            text_color: Some(tokens.text_primary),
            ..Default::default()
        })
        .into()
    }

    fn view_sidebar(&self, tokens: ThemeTokens) -> Element<'_, Message> {
        let brand = mouse_area(
            column![
                row![
                    container(vertical_space().height(0))
                        .width(Length::Fixed(18.0))
                        .height(Length::Fixed(6.0))
                        .style(move |_| container::Style {
                            background: Some(Background::Color(tokens.accent)),
                            border: Border {
                                radius: border::radius(999),
                                ..Default::default()
                            },
                            ..Default::default()
                        }),
                    text("XzIsland Native")
                        .size(14.0)
                        .color(tokens.text_primary),
                    container(
                        text(concat!("v", env!("CARGO_PKG_VERSION")))
                            .size(10.0)
                            .line_height(text::LineHeight::Relative(1.0))
                            .color(tokens.accent_bright),
                    )
                    .padding([2, 6])
                    .style(move |_| container::Style {
                        background: Some(Background::Color(tokens.nav_active_bg)),
                        border: Border {
                            radius: border::radius(999),
                            ..Default::default()
                        },
                        ..Default::default()
                    }),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
                text("Pure Rust · DirectComposition")
                    .size(11)
                    .color(tokens.text_muted),
            ]
            .spacing(5),
        )
        .on_press(Message::TitlebarPress);

        let row_h = 38.0;
        let row_gap = 6.0;
        let mut nav_rows = column![].spacing(row_gap).width(Length::Fill);
        for tab in SettingsTab::ALL {
            let active = self.active_tab == tab;
            let icon_color = if active {
                tokens.accent_bright
            } else {
                tokens.text_secondary
            };
            let btn = button(
                container(
                    row![
                        tab.icon().view(icon_color, 16.0),
                        text(tab.title())
                            .size(13.5)
                            .line_height(text::LineHeight::Relative(1.0))
                            .align_y(Vertical::Center)
                            .color(if active {
                                tokens.text_primary
                            } else {
                                tokens.text_secondary
                            }),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .padding(Padding {
                    top: 1.0,
                    right: 12.0,
                    bottom: 0.0,
                    left: 14.0,
                })
                .width(Length::Fill)
                .height(Length::Fill)
                .align_y(Vertical::Center),
            )
            .width(Length::Fill)
            .height(Length::Fixed(row_h))
            .padding(0)
            .style(move |_, status| button::Style {
                background: if !active && matches!(status, button::Status::Hovered) {
                    Some(Background::Color(Color::from_rgba(1.0, 1.0, 1.0, 0.04)))
                } else {
                    None
                },
                text_color: if active {
                    tokens.text_primary
                } else {
                    tokens.text_secondary
                },
                border: Border {
                    radius: border::radius(tokens.control_radius),
                    ..Default::default()
                },
                ..Default::default()
            })
            .on_press(Message::SelectTab(tab));

            nav_rows = nav_rows.push(btn);
        }

        let nav_total_h =
            SettingsTab::ALL.len() as f32 * row_h + (SettingsTab::ALL.len() - 1) as f32 * row_gap;

        let nav_stack = stack![
            sidebar_pill_backdrop(
                tokens,
                self.motion.nav_index.value,
                self.motion.nav_index.velocity,
                row_h,
                row_gap,
                nav_total_h,
            ),
            nav_rows,
        ]
        .width(Length::Fill)
        .height(Length::Fixed(nav_total_h));

        let fps_label = match self.config.performance.fps_mode {
            FpsMode::Auto => "自动调频 · 0–240Hz".to_string(),
            FpsMode::Manual(fps) => format!("锁定上限 · {fps} FPS"),
        };

        let footer = container(
            column![
                row![
                    container(vertical_space().height(0))
                        .width(Length::Fixed(7.0))
                        .height(Length::Fixed(7.0))
                        .style(move |_| container::Style {
                            background: Some(Background::Color(tokens.success)),
                            border: Border {
                                radius: border::radius(999),
                                ..Default::default()
                            },
                            ..Default::default()
                        }),
                    text(format!("设置进程 {:.1} MB", self.memory_mb))
                        .size(11.5)
                        .color(tokens.text_primary),
                ]
                .spacing(7)
                .align_y(Alignment::Center),
                text(fps_label).size(11).color(tokens.text_muted),
                text(theme_mode_label(self.config.personalization.theme_mode))
                    .size(11)
                    .color(tokens.accent_bright),
            ]
            .spacing(4),
        )
        .padding(12)
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(if tokens.is_light {
                Color::from_rgba(1.0, 1.0, 1.0, 0.36)
            } else {
                Color::from_rgba(1.0, 1.0, 1.0, 0.045)
            })),
            border: Border {
                radius: border::radius(tokens.control_radius + 2.0),
                ..Default::default()
            },
            ..Default::default()
        });

        container(
            column![
                brand,
                vertical_space().height(18),
                nav_stack,
                vertical_space(),
                footer
            ]
            .width(Length::Fixed(214.0))
            .height(Length::Fill)
            .padding(Padding {
                top: 18.0,
                right: 16.0,
                bottom: 18.0,
                left: 18.0,
            }),
        )
        .style(move |_| container::Style {
            background: Some(Background::Color(tokens.sidebar_bg)),
            ..Default::default()
        })
        .into()
    }

    fn view_content(&self, tokens: ThemeTokens) -> Element<'_, Message> {
        let banner: Element<'_, Message> = if let Some((msg, ok)) = &self.status_banner {
            container(text(msg.clone()).size(12.5).color(if *ok {
                tokens.success
            } else {
                tokens.danger
            }))
            .padding([8, 14])
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(if *ok {
                    Color::from_rgba(0.133, 0.773, 0.369, 0.12)
                } else {
                    Color::from_rgba(0.937, 0.267, 0.267, 0.12)
                })),
                border: Border {
                    radius: border::radius(tokens.control_radius),
                    ..Default::default()
                },
                ..Default::default()
            })
            .into()
        } else {
            vertical_space().height(0).into()
        };

        let body: Element<'_, Message> = match self.active_tab {
            SettingsTab::General => self.view_general(tokens),
            SettingsTab::Personalization => self.view_personalization(tokens),
            SettingsTab::Widgets => self.view_widgets(tokens),
            SettingsTab::Notifications => self.view_notifications(tokens),
            SettingsTab::Performance => self.view_performance(tokens),
            SettingsTab::Plugins => self.view_plugins(tokens),
            SettingsTab::Display => self.view_display(tokens),
            SettingsTab::About => self.view_about(tokens),
        };

        let top_settle = 10.0 + (1.0 - self.motion.page_enter.value.clamp(0.0, 1.0)) * 10.0;

        scrollable(
            column![banner, body]
                .spacing(16)
                .padding(Padding {
                    top: top_settle,
                    right: 26.0,
                    bottom: 24.0,
                    left: 24.0,
                })
                .width(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new()
                .width(5.0)
                .scroller_width(5.0)
                .margin(3.0),
        ))
        .style(move |theme, status| {
            let mut style = scrollable::default(theme, status);
            style.container.background = None;
            style.vertical_rail.background = None;
            style.vertical_rail.border = Border::default();
            style.vertical_rail.scroller.border = Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: border::radius(999),
            };
            style.vertical_rail.scroller.color = match status {
                scrollable::Status::Dragged {
                    is_vertical_scrollbar_dragged: true,
                    ..
                } => tokens.scrollbar_thumb_drag,
                scrollable::Status::Hovered {
                    is_vertical_scrollbar_hovered: true,
                    ..
                } => tokens.scrollbar_thumb_hover,
                _ => tokens.scrollbar_thumb,
            };
            style
        })
        .into()
    }

    fn toggle_item<'a>(
        &self,
        tokens: ThemeTokens,
        key: &'static str,
        title: &'a str,
        desc: &'a str,
        val: bool,
        on_toggle: fn(bool) -> Message,
    ) -> Element<'a, Message> {
        let prog = self
            .motion
            .toggles
            .get(key)
            .map_or(if val { 1.0 } else { 0.0 }, |s| s.value);
        let stretch = self.motion.toggle_press.get(key).map_or(0.0, |s| s.value);
        toggle_row(
            tokens,
            title,
            desc,
            val,
            prog,
            stretch,
            on_toggle(!val),
            Message::TogglePress(key, true),
            Message::TogglePress(key, false),
        )
    }

    fn view_general(&self, tokens: ThemeTokens) -> Element<'_, Message> {
        let info_card = container(
            row![
                container(vertical_space().height(0))
                    .width(Length::Fixed(3.0))
                    .height(Length::Fixed(42.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(tokens.accent)),
                        border: Border {
                            radius: border::radius(999),
                            ..Default::default()
                        },
                        ..Default::default()
                    }),
                NavIcon::Memory.view(tokens.accent_bright, 20.0),
                column![
                    text("内存生命周期策略").size(14).color(tokens.text_primary),
                    text("主程序采用纯 Win32 + DirectComposition 渲染并驻留托盘；本设置中心按需独立启动，关闭窗口即自动退出释放 100% 设置页显存与内存。")
                        .size(12.5)
                        .color(tokens.text_secondary),
                ]
                .spacing(4),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        )
        .padding(18)
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(tokens.card_bg)),
            border: Border {
                radius: border::radius(tokens.card_radius),
                ..Default::default()
            },
            shadow: iced::Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, tokens.card_shadow_alpha),
                offset: iced::Vector::new(0.0, 6.0),
                blur_radius: 18.0,
            },
            ..Default::default()
        });

        column![
            heading(
                tokens,
                "常规设置",
                "管理启动行为、常驻显示与配置文件生命周期"
            ),
            card_box(
                tokens,
                false,
                column![
                    grouped_well(
                        tokens,
                        self.toggle_item(
                            tokens,
                            "autostart",
                            "Windows 开机自动启动（托盘静默常驻）",
                            "写入当前用户 HKCU 注册表自启项，不请求管理员权限",
                            self.autostart,
                            Message::ToggleAutostart,
                        ),
                    ),
                    grouped_well(
                        tokens,
                        self.toggle_item(
                            tokens,
                            "island_visible",
                            "在屏幕中央顶部显示灵动岛",
                            "关闭后主守护与托盘菜单仍保持可用，可随时重新唤出",
                            self.config.general.island_visible,
                            Message::ToggleIslandVisible,
                        ),
                    ),
                ]
                .spacing(8)
                .into(),
            ),
            info_card,
        ]
        .spacing(16)
        .into()
    }

    fn view_personalization(&self, tokens: ThemeTokens) -> Element<'_, Message> {
        let p = &self.config.personalization;
        let preview_height = match self.preview_state {
            NotchState::Dormant => p.dormant_height,
            NotchState::HoverPeek => p.hover_height,
            NotchState::ExpandedPanel => p.expanded_height,
        };

        let style_label = match p.island_style {
            IslandStyle::Notch => "贴顶刘海 · 等宽纯纵向弹出",
            IslandStyle::Capsule => "悬浮胶囊 · 自由可配 · 拖顶即归位",
        };
        let preview_card = container(
            column![
                preview_stage_view(
                    p.settings_ui_theme,
                    tokens,
                    p.island_style,
                    p.theme_mode,
                    self.preview_state,
                    self.motion.preview_height.value,
                    self.motion.preview_ear.value,
                    self.motion.preview_bottom.value,
                    p.island_width,
                    p.glass_opacity,
                    p.blur_downscale,
                    p.home_layout.clone(),
                    p.peek_bar.clone(),
                ),
                container(
                    row![
                        container(segmented_control(
                            tokens,
                            vec![
                                (
                                    "待机细边",
                                    self.preview_state == NotchState::Dormant,
                                    Message::SetPreviewState(NotchState::Dormant),
                                ),
                                (
                                    "悬停胶囊",
                                    self.preview_state == NotchState::HoverPeek,
                                    Message::SetPreviewState(NotchState::HoverPeek),
                                ),
                                (
                                    "展开大窗",
                                    self.preview_state == NotchState::ExpandedPanel,
                                    Message::SetPreviewState(NotchState::ExpandedPanel),
                                ),
                            ],
                            self.preview_seg_pos.value,
                            self.preview_seg_pos.velocity,
                        ))
                        .width(Length::Fixed(276.0)),
                        horizontal_space(),
                        text(format!(
                            "{:.0} × {:.0} px · {style_label}",
                            p.island_width, preview_height
                        ))
                        .size(11.5)
                        .color(tokens.text_secondary),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .padding([10, 14]),
            ]
            .spacing(0),
        )
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(tokens.card_bg)),
            border: Border {
                color: if tokens.is_liquid {
                    tokens.border_subtle
                } else {
                    Color::TRANSPARENT
                },
                width: if tokens.is_liquid { 0.65 } else { 0.0 },
                radius: border::radius(tokens.card_radius),
            },
            shadow: iced::Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, tokens.card_shadow_alpha),
                offset: iced::Vector::new(0.0, 6.0),
                blur_radius: 18.0,
            },
            ..Default::default()
        });

        let style_switcher = row![
            text("设置界面风格（独立设置）")
                .size(12.5)
                .color(tokens.text_secondary),
            horizontal_space(),
            secondary_button(tokens, "恢复默认", false, Message::ResetPersonalization),
        ]
        .spacing(12)
        .align_y(Alignment::Center);
        let style_controls = column![
            style_switcher,
            container(segmented_control(
                tokens,
                vec![
                    (
                        "暗夜玻璃",
                        p.settings_ui_theme == SettingsUiTheme::ObsidianGlass,
                        Message::SetUiTheme(SettingsUiTheme::ObsidianGlass),
                    ),
                    (
                        "Win11云母",
                        p.settings_ui_theme == SettingsUiTheme::FluentMica,
                        Message::SetUiTheme(SettingsUiTheme::FluentMica),
                    ),
                    (
                        "液态玻璃",
                        p.settings_ui_theme == SettingsUiTheme::LiquidGlass,
                        Message::SetUiTheme(SettingsUiTheme::LiquidGlass),
                    ),
                    (
                        "磨砂分体",
                        p.settings_ui_theme == SettingsUiTheme::FrostedSplit,
                        Message::SetUiTheme(SettingsUiTheme::FrostedSplit),
                    ),
                    (
                        "极夜纯黑",
                        p.settings_ui_theme == SettingsUiTheme::PureBlack,
                        Message::SetUiTheme(SettingsUiTheme::PureBlack),
                    ),
                ],
                self.motion.style_seg.value,
                self.motion.style_seg.velocity,
            ))
            .width(Length::Fill),
        ]
        .spacing(8)
        .push_maybe(
            (p.settings_ui_theme == SettingsUiTheme::LiquidGlass
                || p.settings_ui_theme == SettingsUiTheme::FrostedSplit)
                .then(|| {
                    card_box(
                        tokens,
                        false,
                        column![
                            row![
                                text(if p.settings_ui_theme == SettingsUiTheme::FrostedSplit {
                                    "磨砂分体极性色调（左真磨砂 · 右实体）"
                                } else {
                                    "设置极性色调"
                                })
                                .size(12.5)
                                .color(tokens.text_secondary),
                                container(segmented_control(
                                    tokens,
                                    vec![
                                        (
                                            "深邃极光",
                                            p.settings_liquid_tone == LiquidGlassTone::Dark,
                                            Message::SetSettingsLiquidTone(LiquidGlassTone::Dark),
                                        ),
                                        (
                                            "澄澈瓷白",
                                            p.settings_liquid_tone == LiquidGlassTone::Light,
                                            Message::SetSettingsLiquidTone(LiquidGlassTone::Light),
                                        ),
                                    ],
                                    self.liquid_tone_seg.value,
                                    self.liquid_tone_seg.velocity,
                                ))
                                .width(Length::Fixed(192.0)),
                            ]
                            .spacing(12)
                            .align_y(Alignment::Center),
                            thin_slider_row(
                                tokens,
                                "左侧磨砂穿透度",
                                format!("{:.0}%", p.settings_glass_opacity * 100.0),
                                0.45..=0.92,
                                p.settings_glass_opacity,
                                0.01,
                                Message::SettingsGlassOpacityChanged,
                            ),
                        ]
                        .spacing(8)
                        .push_maybe((!self.transparent_backdrop).then(|| {
                            text("当前为轻量软件模式，自动采用内景磨砂底板；切换 GPU 加速可享 Win11 真桌透底")
                                .size(11)
                                .color(tokens.text_secondary)
                        }))
                        .into(),
                    )
                }),
        );

        let first_theme_row = row![
            self.swatch_card(
                tokens,
                "sw_auto",
                "自动适应",
                "3s 亮度滞回",
                Color::from_rgb8(34, 42, 60),
                p.theme_mode == ThemeMode::Auto,
                Message::SetThemeMode(ThemeMode::Auto),
            ),
            self.swatch_card(
                tokens,
                "sw_liquid",
                "iOS 27 液态玻璃",
                "光学折射 + 追光",
                Color::from_rgb8(56, 189, 248),
                p.theme_mode == ThemeMode::LiquidGlass,
                Message::SetThemeMode(ThemeMode::LiquidGlass),
            ),
            self.swatch_card(
                tokens,
                "sw_pb",
                "纯黑物理刘海",
                "#000000 无模糊",
                Color::BLACK,
                p.theme_mode == ThemeMode::PureBlack,
                Message::SetThemeMode(ThemeMode::PureBlack),
            ),
        ]
        .spacing(10)
        .width(Length::Fill);

        let second_theme_row = row![
            self.swatch_card(
                tokens,
                "sw_pbg",
                "暗夜纯黑毛玻璃",
                "#000000 + 模糊",
                Color::from_rgb8(10, 12, 16),
                p.theme_mode == ThemeMode::PureBlackGlass,
                Message::SetThemeMode(ThemeMode::PureBlackGlass),
            ),
            self.swatch_card(
                tokens,
                "sw_dark",
                "深色毛玻璃",
                "Wisland Dark",
                Color::from_rgb8(28, 28, 34),
                p.theme_mode == ThemeMode::Dark,
                Message::SetThemeMode(ThemeMode::Dark),
            ),
            self.swatch_card(
                tokens,
                "sw_light",
                "浅色毛玻璃",
                "Wisland Light",
                Color::from_rgb8(238, 240, 245),
                p.theme_mode == ThemeMode::Light,
                Message::SetThemeMode(ThemeMode::Light),
            ),
        ]
        .spacing(10)
        .width(Length::Fill);

        // Layout reorder card (Level-1 modular peek bar + Level-2 Home grid, synchronized with live 360ms drag)
        let mut peek_rows = column![].spacing(6).width(Length::Fill);
        let peek_items = &p.peek_bar.items;
        for chunk_start in (0..peek_items.len()).step_by(2) {
            let mut r = row![].spacing(8).width(Length::Fill);
            let chunk_end = (chunk_start + 2).min(peek_items.len());
            for (offset, &item) in peek_items[chunk_start..chunk_end].iter().enumerate() {
                let idx = chunk_start + offset;
                let dot_color = peek_kind_color(item.kind);
                let title = peek_module_label(item.kind);
                let pill_label = if item.enabled { "显示" } else { "隐藏" };
                r = r.push(
                    container(
                        row![
                            container(vertical_space().height(0))
                                .width(Length::Fixed(8.0))
                                .height(Length::Fixed(8.0))
                                .style(move |_| container::Style {
                                    background: Some(Background::Color(if item.enabled {
                                        dot_color
                                    } else {
                                        tokens.text_muted
                                    })),
                                    border: Border {
                                        radius: border::radius(999),
                                        ..Default::default()
                                    },
                                    ..Default::default()
                                }),
                            text(title)
                                .size(12.5)
                                .line_height(text::LineHeight::Relative(1.0))
                                .color(if item.enabled {
                                    tokens.text_primary
                                } else {
                                    tokens.text_muted
                                }),
                            horizontal_space(),
                            compact_icon_button(
                                tokens,
                                pill_label,
                                item.enabled,
                                Message::TogglePeekModule(item.kind),
                            ),
                            compact_icon_button(
                                tokens,
                                "←",
                                false,
                                Message::MovePeekModule(idx, -1),
                            ),
                            compact_icon_button(
                                tokens,
                                "→",
                                false,
                                Message::MovePeekModule(idx, 1)
                            ),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                    )
                    .padding([6, 10])
                    .width(Length::FillPortion(1))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(if item.enabled {
                            tokens.nested_bg
                        } else {
                            Color {
                                a: tokens.nested_bg.a * 0.55,
                                ..tokens.nested_bg
                            }
                        })),
                        border: Border {
                            radius: border::radius(tokens.control_radius),
                            ..Default::default()
                        },
                        ..Default::default()
                    }),
                );
            }
            if chunk_start + 1 >= peek_items.len() {
                r = r.push(container(vertical_space().height(0)).width(Length::FillPortion(1)));
            }
            peek_rows = peek_rows.push(r);
        }

        let mut col_row = row![].spacing(10).width(Length::Fill);
        for (idx, &kind) in p.home_layout.columns.iter().enumerate() {
            let label = match kind {
                HomeModuleKind::Media => "媒体播放卡",
                HomeModuleKind::ClockTelemetry => "时钟与硬件环",
                HomeModuleKind::QuickTiles => "2×2 快捷控制中心",
                HomeModuleKind::SystemRings => "系统遥测",
                HomeModuleKind::Pomodoro => "番茄钟",
                HomeModuleKind::Notes => "便笺",
            };
            let slot_name = ["左栏", "中栏", "右栏"][idx];
            col_row = col_row.push(
                container(
                    column![
                        text(slot_name).size(11).color(tokens.text_muted),
                        text(label).size(12.5).color(tokens.text_primary),
                        row![
                            compact_icon_button(tokens, "←", false, Message::MoveColumn(idx, -1)),
                            compact_icon_button(tokens, "→", false, Message::MoveColumn(idx, 1)),
                        ]
                        .spacing(6),
                    ]
                    .spacing(6)
                    .align_x(Alignment::Center),
                )
                .padding(10)
                .width(Length::FillPortion(1))
                .style(move |_| container::Style {
                    background: Some(Background::Color(tokens.nested_bg)),
                    border: Border {
                        radius: border::radius(tokens.control_radius),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
            );
        }

        let mut tile_row = row![].spacing(8).width(Length::Fill);
        for (idx, &tile) in p.home_layout.quick_tiles.iter().enumerate() {
            let tlabel = match tile {
                QuickTileKind::HoverExpand => "悬停展开",
                QuickTileKind::ClickThrough => "可穿透",
                QuickTileKind::Mute => "静音",
                QuickTileKind::FocusMode => "专注模式",
            };
            tile_row = tile_row.push(
                container(
                    row![
                        text(format!("{}. {tlabel}", idx + 1))
                            .size(12)
                            .line_height(text::LineHeight::Relative(1.0))
                            .color(tokens.text_primary),
                        horizontal_space(),
                        compact_icon_button(tokens, "↑", false, Message::MoveTile(idx, -1)),
                        compact_icon_button(tokens, "↓", false, Message::MoveTile(idx, 1)),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center),
                )
                .padding([6, 8])
                .width(Length::FillPortion(1))
                .style(move |_| container::Style {
                    background: Some(Background::Color(tokens.nested_bg)),
                    border: Border {
                        radius: border::radius(tokens.control_radius),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
            );
        }

        column![
            heading(
                tokens,
                "个性化与外观",
                "v5.0.0 纯净丝滑琉璃、WASAPI 实时频谱律动、DeskBox 真实图标文件盒与插件三类路由"
            ),
            style_controls,
            preview_card,
            card_box(
                tokens,
                false,
                column![
                    row![
                        column![
                            text("灵动岛形态与 MediaDeck 媒体中枢视觉")
                                .size(14)
                                .color(tokens.text_primary),
                            text("桌面顶边长按向下拖拽 >=38dp 可撕离为悬浮胶囊；胶囊拖回顶边 <=14dp 自动吸附还原")
                                .size(11.5)
                                .color(tokens.text_muted),
                        ]
                        .spacing(2),
                        horizontal_space(),
                    ],
                    row![
                        text("默认显示形态").size(12.5).color(tokens.text_secondary),
                        container(segmented_control(
                            tokens,
                            vec![
                                ("贴顶刘海", p.island_style == IslandStyle::Notch, Message::SetIslandStyle(IslandStyle::Notch)),
                                ("悬浮胶囊", p.island_style == IslandStyle::Capsule, Message::SetIslandStyle(IslandStyle::Capsule)),
                            ],
                            self.island_style_seg.value,
                            self.island_style_seg.velocity,
                        ))
                        .width(Length::Fixed(210.0)),
                        horizontal_space(),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center),
                    column![
                        text("媒体中枢视觉特效（支持横向拖动或点击切换 6 种动感样式）")
                            .size(12.5)
                            .color(tokens.text_secondary),
                        container(segmented_control(
                            tokens,
                            vec![
                                ("专辑轮廓", p.media_visual_effect == MediaVisualEffect::AlbumContour, Message::SetMediaVisualEffect(MediaVisualEffect::AlbumContour)),
                                ("极光波浪", p.media_visual_effect == MediaVisualEffect::AuroraWave, Message::SetMediaVisualEffect(MediaVisualEffect::AuroraWave)),
                                ("频谱律动", p.media_visual_effect == MediaVisualEffect::SpectrumBars, Message::SetMediaVisualEffect(MediaVisualEffect::SpectrumBars)),
                                ("同心声波", p.media_visual_effect == MediaVisualEffect::PulseRings, Message::SetMediaVisualEffect(MediaVisualEffect::PulseRings)),
                                ("丝绸光带", p.media_visual_effect == MediaVisualEffect::SilkRibbon, Message::SetMediaVisualEffect(MediaVisualEffect::SilkRibbon)),
                                ("极简纯净", p.media_visual_effect == MediaVisualEffect::Minimal, Message::SetMediaVisualEffect(MediaVisualEffect::Minimal)),
                            ],
                            self.media_fx_seg.value,
                            self.media_fx_seg.velocity,
                        ))
                        .width(Length::Fill),
                    ]
                    .spacing(8),
                    thin_slider_row(
                        tokens,
                        "WASAPI 音频律动响应强度",
                        format!("{:.0}%", p.media_beat_intensity * 100.0),
                        0.0..=3.0,
                        p.media_beat_intensity,
                        0.05,
                        Message::MediaBeatIntensityChanged,
                    ),
                ]
                .spacing(12)
                .into(),
            ),
            card_box(
                tokens,
                false,
                column![
                    row![
                        column![
                            text("全局琉璃磨砂质感（Liuli Glass · 灵动岛与全部悬浮窗全局生效）")
                                .size(14)
                                .color(tokens.text_primary),
                            text("单层承载防叠玻璃 · 窗后实时模糊提鲜 · 1px 琉璃高光 · MCU 壁纸动态取色")
                                .size(11.5)
                                .color(tokens.text_muted),
                        ]
                        .spacing(2),
                        horizontal_space(),
                        {
                            let [_, sr, sg, sb] = self.wallpaper_palette.source_rgb.to_be_bytes();
                            row![
                                container(vertical_space().height(0))
                                    .width(Length::Fixed(18.0))
                                    .height(Length::Fixed(18.0))
                                    .style(move |_| container::Style {
                                        background: Some(Background::Color(Color::from_rgb8(sr, sg, sb))),
                                        border: Border {
                                            radius: border::radius(999),
                                            color: tokens.border_subtle,
                                            width: 1.0,
                                        },
                                        ..Default::default()
                                    }),
                                text(format!("#{:06X}", self.wallpaper_palette.source_rgb))
                                    .size(11.5)
                                    .color(tokens.text_secondary),
                                secondary_button(
                                    tokens,
                                    "重新取色",
                                    false,
                                    Message::RefreshWallpaperPalette,
                                ),
                            ]
                            .spacing(8)
                            .align_y(Alignment::Center)
                        },
                    ]
                    .align_y(Alignment::Center),
                    grouped_well(
                        tokens,
                        self.toggle_item(
                            tokens,
                            "liuli_dynamic_color",
                            "开启桌面壁纸动态取色（自动派生暗/亮柔和琉璃色阶）",
                            "自动读取当前 Windows 桌面壁纸主色；关闭后回退纯净琉璃蓝 (#1D9BF0)",
                            p.liuli_dynamic_color,
                            Message::ToggleLiuliDynamicColor,
                        ),
                    ),
                    row![
                        thin_slider_row(
                            tokens,
                            "琉璃模糊度",
                            format!("{:.0} px", p.liuli_blur_strength),
                            4.0..=36.0,
                            p.liuli_blur_strength,
                            1.0,
                            Message::LiuliBlurStrengthChanged,
                        ),
                        thin_slider_row(
                            tokens,
                            "琉璃不透明度",
                            format!("{:.0}%", p.liuli_glass_opacity * 100.0),
                            0.18..=0.88,
                            p.liuli_glass_opacity,
                            0.01,
                            Message::LiuliGlassOpacityChanged,
                        ),
                    ]
                    .spacing(18),
                    row![
                        thin_slider_row(
                            tokens,
                            "琉璃背景色彩提鲜",
                            format!("{:.2}x", p.liuli_saturation),
                            1.0..=2.2,
                            p.liuli_saturation,
                            0.05,
                            Message::LiuliSaturationChanged,
                        ),
                        thin_slider_row(
                            tokens,
                            "1px 琉璃高光与微光强度",
                            format!("{:.0}%", p.liuli_rim_glow * 100.0),
                            0.0..=1.5,
                            p.liuli_rim_glow,
                            0.05,
                            Message::LiuliRimGlowChanged,
                        ),
                    ]
                    .spacing(18),
                ]
                .spacing(10)
                .into(),
            ),
            card_box(
                tokens,
                false,
                column![
                    text("灵动岛主题与毛玻璃材质（独立设置）").size(14).color(tokens.text_primary),
                    first_theme_row,
                    second_theme_row,
                    row![
                        thin_slider_row(
                            tokens,
                            "毛玻璃不透明度",
                            format!("{:.0}%", p.glass_opacity * 100.0),
                            0.35..=0.98,
                            p.glass_opacity,
                            0.01,
                            Message::GlassOpacityChanged,
                        ),
                        thin_slider_row(
                            tokens,
                            "背景降采样模糊强度",
                            format!("{}x", p.blur_downscale),
                            6.0..=20.0,
                            p.blur_downscale as f32,
                            1.0,
                            |v| Message::BlurDownscaleChanged(v.round() as u32),
                        ),
                    ]
                    .spacing(18),
                    thin_slider_row(
                        tokens,
                        "液态玻璃折射与镜面高光强度",
                        format!("{:.0}%", p.glass_refraction * 100.0),
                        0.0..=1.0,
                        p.glass_refraction,
                        0.01,
                        Message::GlassRefractionChanged,
                    ),
                    self.toggle_item(
                        tokens,
                        "glass_glint",
                        "启用鼠标指针追光折射 (.interactive())",
                        "悬停或展开交互时高亮随指针柔和折射，静止待机仍维持 0 FPS 休眠",
                        p.glass_specular_glint,
                        Message::ToggleGlassSpecularGlint,
                    ),
                ]
                .spacing(12)
                .into(),
            ),
            card_box(
                tokens,
                false,
                column![
                    text("现代字体混排与字号缩放")
                        .size(14)
                        .color(tokens.text_primary),
                    column![
                        text("字体体系预设（主岛实时切换；西文 Segoe UI Variable + 思源黑体 + Cascadia Mono）")
                            .size(12)
                            .color(tokens.text_secondary),
                        container(segmented_control(
                            tokens,
                            vec![
                                ("现代混排", p.font_preset == FontPreset::ModernMix, Message::SetFontPreset(FontPreset::ModernMix)),
                                ("思源黑体", p.font_preset == FontPreset::NotoSans, Message::SetFontPreset(FontPreset::NotoSans)),
                                ("系统雅黑", p.font_preset == FontPreset::SystemClassic, Message::SetFontPreset(FontPreset::SystemClassic)),
                                ("自定义", p.font_preset == FontPreset::Custom, Message::SetFontPreset(FontPreset::Custom)),
                            ],
                            self.font_preset_seg.value,
                            self.font_preset_seg.velocity,
                        ))
                        .width(Length::Fill),
                    ]
                    .spacing(8),
                    row![
                        text("全局字号档位").size(12.5).color(tokens.text_secondary),
                        container(segmented_control(
                            tokens,
                            vec![
                                ("标准 100%", (p.font_scale - 1.0).abs() < 0.04, Message::SetFontScale(1.0)),
                                ("偏大 110%", (p.font_scale - 1.1).abs() < 0.04, Message::SetFontScale(1.1)),
                                ("大号 120%", p.font_scale >= 1.16, Message::SetFontScale(1.2)),
                            ],
                            self.font_seg_pos.value,
                            self.font_seg_pos.velocity,
                        ))
                        .width(Length::Fixed(276.0)),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center),
                    self.toggle_item(
                        tokens,
                        "bold_text",
                        "启用清晰加粗字体（高对比字重与等宽数字增强）",
                        "搭配 DirectWrite 混排回退链，自动防方框同时提高透明磨砂层可读性",
                        p.bold_text,
                        Message::ToggleBoldText,
                    ),
                ]
                .spacing(10)
                .push_maybe((p.font_preset == FontPreset::Custom).then(|| {
                    Element::from(
                        row![
                            text_input(
                                "输入本机已安装字体名称（如 MiSans / DengXian / Microsoft YaHei UI）",
                                &p.custom_font_family,
                            )
                            .on_input(Message::CustomFontChanged)
                            .on_submit(Message::ApplyCustomFont)
                            .padding([7, 10])
                            .size(12.5)
                            .width(Length::Fill),
                            secondary_button(tokens, "应用字体", true, Message::ApplyCustomFont),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                    )
                }))
                .into(),
            ),
            card_box(
                tokens,
                false,
                column![
                    text("三态严格同宽与纵向几何 (dp)")
                        .size(14)
                        .color(tokens.text_primary),
                    thin_slider_row(
                        tokens,
                        "统一灵动岛宽度（待机 / 悬停 / 展开全程同宽 · 建议 660+ 展示完整硬件栏）",
                        format!("{:.0} px", p.island_width),
                        360.0..=960.0,
                        p.island_width,
                        4.0,
                        Message::IslandWidthChanged,
                    ),
                    row![
                        column![
                            thin_slider_row(
                                tokens,
                                "微刘海厚度",
                                format!("{:.0} px", p.dormant_height),
                                4.0..=14.0,
                                p.dormant_height,
                                1.0,
                                Message::DormantHeightChanged,
                            ),
                            thin_slider_row(
                                tokens,
                                "悬停胶囊高度",
                                format!("{:.0} px", p.hover_height),
                                32.0..=56.0,
                                p.hover_height,
                                1.0,
                                Message::HoverHeightChanged,
                            ),
                            thin_slider_row(
                                tokens,
                                "展开大窗高度",
                                format!("{:.0} px", p.expanded_height),
                                240.0..=460.0,
                                p.expanded_height,
                                8.0,
                                Message::ExpandedHeightChanged,
                            ),
                            thin_slider_row(
                                tokens,
                                "内凹耳翼半径",
                                format!("{:.0} px", p.ear_radius),
                                6.0..=28.0,
                                p.ear_radius,
                                1.0,
                                Message::EarRadiusChanged,
                            ),
                        ]
                        .spacing(10)
                        .width(Length::FillPortion(1)),
                        column![
                            thin_slider_row(
                                tokens,
                                "底部大圆角",
                                format!("{:.0} px", p.bottom_radius),
                                12.0..=32.0,
                                p.bottom_radius,
                                1.0,
                                Message::CornerRadiusChanged,
                            ),
                            thin_slider_row(
                                tokens,
                                "悬停弹出延时",
                                format!("{} ms", p.hover_delay_ms),
                                0.0..=500.0,
                                p.hover_delay_ms as f32,
                                10.0,
                                |v| Message::HoverDelayChanged(v.round() as u32),
                            ),
                            thin_slider_row(
                                tokens,
                                "移出收起延时",
                                format!("{} ms", p.collapse_delay_ms),
                                120.0..=1200.0,
                                p.collapse_delay_ms as f32,
                                20.0,
                                |v| Message::CollapseDelayChanged(v.round() as u32),
                            ),
                        ]
                        .spacing(10)
                        .width(Length::FillPortion(1)),
                    ]
                    .spacing(18),
                    grouped_well(
                        tokens,
                        column![
                            self.toggle_item(
                                tokens,
                                "peek_pinned",
                                "普通刘海常驻固定（悬停右端隐形微图钉 / 中键一键切换）",
                                "开启后离开普通刘海也不缩回隐藏细边；展开顶栏右键可直退至此常驻态",
                                p.peek_pinned,
                                Message::TogglePeekPinned,
                            ),
                            self.toggle_item(
                                tokens,
                                "smart_immersive_lyrics",
                                "智能识别 QQ 音乐 / 网易云沉浸式歌词胶囊",
                                "播放音乐软件时自动切换左封面·中歌词·右极简三键，悬停右键可随时换回微模块",
                                p.smart_immersive_lyrics,
                                Message::ToggleSmartImmersiveLyrics,
                            ),
                            self.toggle_item(
                                tokens,
                                "wheel_resize_island",
                                "鼠标悬停灵动岛区域支持滚轮展开 / 缩小",
                                "向下滚轮逐级展开、向上滚轮缩小；展开页内通知/剪贴板/设备列表优先滚动列表",
                                p.wheel_resize_island,
                                Message::ToggleWheelResizeIsland,
                            ),
                            self.toggle_item(
                                tokens,
                                "liquid_motion",
                                "启用 240Hz 果冻弹性与指针微牵引",
                                "指针靠近顶边微吸出及点击弹性按压回弹",
                                p.enable_liquid_motion,
                                Message::ToggleLiquidMotion,
                            ),
                            self.toggle_item(
                                tokens,
                                "wheel_cycle",
                                "悬停时支持鼠标滚轮切换模块",
                                "快速在媒体、系统状态、剪贴板与通知间切换",
                                p.enable_wheel_cycle,
                                Message::ToggleWheelCycle,
                            ),
                            self.toggle_item(
                                tokens,
                                "peek_activity",
                                "新音乐播放或通知到达时在微刘海点亮呼吸提示线",
                                "保持待机静默功耗的同时传达关键动态",
                                p.peek_on_activity,
                                Message::TogglePeekOnActivity,
                            ),
                            self.toggle_item(
                                tokens,
                                "online_lyrics",
                                "开启在线低延迟同步歌词（网易云 / QQ 音乐 / LRCLIB）",
                                "中文歌曲优先命中网易云与 QQ 音乐时间轴，本地自动缓存 .lrc 并支持 60Hz 插值",
                                p.enable_online_lyrics,
                                Message::ToggleOnlineLyrics,
                            ),
                            self.toggle_item(
                                tokens,
                                "force_simplified_lyrics",
                                "强制简体中文歌词（内置纯 Rust 繁转简）",
                                "将繁体歌词自动转为简体中文显示，拒绝乱码与简繁混排",
                                p.force_simplified_chinese_lyrics,
                                Message::ToggleForceSimplifiedLyrics,
                            ),
                            self.toggle_item(
                                tokens,
                                "desktop_lyrics",
                                "开启独立桌面歌词悬浮条（居中实体底板）",
                                "大号加粗简体中文同步歌词，支持拖动与鼠标穿透锁定",
                                p.enable_desktop_lyrics,
                                Message::ToggleDesktopLyrics,
                            ),
                            self.toggle_item(
                                tokens,
                                "desktop_lyrics_locked",
                                "桌面歌词鼠标穿透锁定",
                                "开启后桌面歌词不阻挡点击下方窗口，可随时在此或托盘解除",
                                p.desktop_lyrics_locked,
                                Message::ToggleDesktopLyricsLocked,
                            ),
                            row![
                                column![
                                    text("歌词时间轴校准偏移")
                                        .size(13)
                                        .color(tokens.text_primary),
                                    text(format!(
                                        "当前偏移：{:+} ms（负值提前显示，正值延后显示）",
                                        p.lyric_offset_ms
                                    ))
                                    .size(11.5)
                                    .color(tokens.text_muted),
                                ]
                                .spacing(2),
                                horizontal_space(),
                                row![
                                    secondary_button(tokens, "-100ms", false, Message::StepLyricOffsetMs(-100)),
                                    secondary_button(tokens, "归零", false, Message::ResetLyricOffsetMs),
                                    secondary_button(tokens, "+100ms", false, Message::StepLyricOffsetMs(100)),
                                    primary_button(
                                        tokens,
                                        "启动桌面歌词条",
                                        Message::LaunchFloatingWidget("builtin.desktop_lyrics".into()),
                                    ),
                                ]
                                .spacing(6),
                            ]
                            .align_y(Alignment::Center)
                            .padding([4, 2]),
                        ]
                        .spacing(6)
                        .into(),
                    ),
                ]
                .spacing(10)
                .into(),
            ),
            card_box(
                tokens,
                false,
                column![
                    row![
                        column![
                            text("灵动岛组件自定义与排布").size(14).color(tokens.text_primary),
                            text("在灵动岛上长按任意模块进入 iOS 编辑态（删/加/调比例/设时区）；空余空间自动展开宽态")
                                .size(11.5)
                                .color(tokens.text_muted),
                        ]
                        .spacing(2),
                        horizontal_space(),
                        row![
                            secondary_button(tokens, "默认比例", false, Message::ResetModuleProportions),
                            secondary_button(tokens, "默认微模块", false, Message::ResetPeekBar),
                            secondary_button(tokens, "默认主页排布", false, Message::ResetHomeLayout),
                        ]
                        .spacing(8),
                    ]
                    .align_y(Alignment::Center),
                    text("第一层悬停胶囊 & 悬浮胶囊微模块（14 类自由开关换序，含番茄钟·蓝牙电量·隐私微灯）")
                        .size(12.5)
                        .color(tokens.text_secondary),
                    peek_rows,
                    vertical_space().height(4),
                    text("第二层展开面板三栏与 2×2 快捷控制中心")
                        .size(12.5)
                        .color(tokens.text_secondary),
                    col_row,
                    tile_row,
                ]
                .spacing(10)
                .into(),
            ),
            self.clock_timezone_card(tokens),
            self.toolbox_card(tokens),
        ]
        .spacing(14)
        .into()
    }

    fn clock_timezone_card(&self, tokens: ThemeTokens) -> Element<'_, Message> {
        let clock = &self.config.personalization.clock;
        let preview = current_clock_datetime(clock);
        let live_text = format!(
            "{} · {} ({})",
            preview.tz_short,
            preview.format_time(clock, clock.show_seconds),
            preview.format_tz_tag()
        );
        let mut preset_row1 = row![].spacing(8).width(Length::Fill);
        let mut preset_row2 = row![].spacing(8).width(Length::Fill);
        for (i, &(label, minutes)) in TIMEZONE_PRESETS.iter().enumerate() {
            let active = match (&clock.timezone, minutes) {
                (ClockTimezone::System, None) => true,
                (ClockTimezone::UtcOffset { minutes: cur, .. }, Some(m)) => *cur == m,
                _ => false,
            };
            let btn = secondary_button(
                tokens,
                label,
                active,
                Message::SetClockTimezone(minutes, label),
            );
            if i < 6 {
                preset_row1 = preset_row1.push(btn);
            } else {
                preset_row2 = preset_row2.push(btn);
            }
        }
        card_box(
            tokens,
            false,
            column![
                row![
                    column![
                        text("世界时钟时区与显示格式")
                            .size(14)
                            .color(tokens.text_primary),
                        text("纯 Rust 零依赖计算，与灵动岛 iOS 编辑态内联时钟浮层实时双向同步")
                            .size(11.5)
                            .color(tokens.text_muted),
                    ]
                    .spacing(2),
                    horizontal_space(),
                    container(
                        text(live_text)
                            .size(12)
                            .font(Font::MONOSPACE)
                            .color(tokens.accent_bright),
                    )
                    .padding([5, 10])
                    .style(move |_| container::Style {
                        background: Some(Background::Color(tokens.nested_bg)),
                        border: Border {
                            radius: border::radius(tokens.control_radius),
                            ..Default::default()
                        },
                        ..Default::default()
                    }),
                ]
                .align_y(Alignment::Center),
                preset_row1,
                preset_row2,
                grouped_well(
                    tokens,
                    column![
                        row![
                            column![
                                text("自定义 UTC 偏移微调 (UTC-12:00 ~ UTC+14:00)")
                                    .size(12.5)
                                    .color(tokens.text_primary),
                                text("支持任意整点与半小时时区偏移")
                                    .size(11)
                                    .color(tokens.text_muted),
                            ]
                            .spacing(2),
                            horizontal_space(),
                            row![
                                compact_icon_button(
                                    tokens,
                                    "-30m",
                                    false,
                                    Message::StepClockOffset(-30)
                                ),
                                text(preview.format_tz_tag())
                                    .size(12)
                                    .font(Font::MONOSPACE)
                                    .color(tokens.text_secondary),
                                compact_icon_button(
                                    tokens,
                                    "+30m",
                                    false,
                                    Message::StepClockOffset(30)
                                ),
                            ]
                            .spacing(8)
                            .align_y(Alignment::Center),
                        ]
                        .align_y(Alignment::Center),
                        self.toggle_item(
                            tokens,
                            "clock_24h",
                            "启用 24 小时制",
                            "关闭后以 AM/PM 12 小时格式呈现",
                            clock.use_24h,
                            Message::ToggleClock24h,
                        ),
                        self.toggle_item(
                            tokens,
                            "clock_seconds",
                            "显示秒数 (1 Hz 轻唤醒)",
                            "关闭时维持每分钟仅刷新 1 次的极致低功耗",
                            clock.show_seconds,
                            Message::ToggleClockSeconds,
                        ),
                        self.toggle_item(
                            tokens,
                            "clock_tz_tag",
                            "在标准/宽态显示城市与 UTC 时区标签",
                            "灵动岛进入宽态或空间充裕时展示如「东京 · 15:48:22 · UTC+9」",
                            clock.show_tz_tag,
                            Message::ToggleClockTzTag,
                        ),
                    ]
                    .spacing(10)
                    .into(),
                ),
            ]
            .spacing(10)
            .into(),
        )
    }

    fn toolbox_card(&self, tokens: ThemeTokens) -> Element<'_, Message> {
        let tb = &self.config.toolbox;
        let mut note_rows = column![].spacing(6).width(Length::Fill);
        for (i, note) in self.notes.iter().take(4).enumerate() {
            note_rows = note_rows.push(
                container(
                    row![
                        text(&note.text)
                            .size(12)
                            .color(if note.done {
                                tokens.text_muted
                            } else {
                                tokens.text_primary
                            })
                            .width(Length::Fill),
                        compact_icon_button(tokens, "删除", false, Message::RemoveSettingsNote(i),),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .padding([6, 10])
                .style(move |_| container::Style {
                    background: Some(Background::Color(tokens.nested_bg)),
                    border: Border {
                        radius: border::radius(tokens.control_radius),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
            );
        }

        card_box(
            tokens,
            false,
            column![
                column![
                    text("效率工作台与无感增强能力（全部支持独立开关与定制）")
                        .size(14)
                        .color(tokens.text_primary),
                    text("融合专注番茄钟、文件中转架（拖入文件暂存）、快捷速记、音量瞬态 HUD、2FA 验证码识别、麦/摄隐私微灯与蓝牙电量")
                        .size(11.5)
                        .color(tokens.text_muted),
                ]
                .spacing(2),
                grouped_well(
                    tokens,
                    column![
                        self.toggle_item(
                            tokens,
                            "workbench_tab",
                            "启用顶栏「效率工作台」聚合页",
                            "集成番茄钟、文件中转架与快捷速记，支持工作台内左右拖动切换",
                            tb.enable_workbench_tab,
                            Message::ToggleWorkbenchTab,
                        ),
                        self.toggle_item(
                            tokens,
                            "pomodoro",
                            "专注番茄钟 / 倒计时模块",
                            "支持 5/15/25/45 分钟预设，运行中可在胶囊微模块实时显示倒计时",
                            tb.enable_pomodoro,
                            Message::TogglePomodoro,
                        ),
                        thin_slider_row(
                            tokens,
                            "番茄钟默认聚焦时长",
                            format!("{} 分钟", tb.pomodoro_default_minutes),
                            5.0..=90.0,
                            f32::from(tb.pomodoro_default_minutes),
                            5.0,
                            |v| Message::PomodoroMinutesChanged(v.round() as u16),
                        ),
                        self.toggle_item(
                            tokens,
                            "file_shelf",
                            "文件中转架（支持从桌面拖入文件到灵动岛暂存）",
                            "接收桌面拖入文件/文件夹路径并持久化，点击直达打开或定位目录",
                            tb.enable_file_shelf,
                            Message::ToggleFileShelf,
                        ),
                        self.toggle_item(
                            tokens,
                            "scratchpad",
                            "快捷速记便签",
                            "一键摘录剪贴板或记录临时待办事项，持久化存储",
                            tb.enable_scratchpad,
                            Message::ToggleScratchpad,
                        ),
                    ]
                    .spacing(6)
                    .into(),
                ),
                grouped_well(
                    tokens,
                    column![
                        self.toggle_item(
                            tokens,
                            "transient_hud",
                            "系统音量变化瞬态胶囊 HUD",
                            "系统音量改变时在灵动岛弹出 1.6 秒极简细进度条，随后自动隐退",
                            tb.enable_transient_hud,
                            Message::ToggleTransientHud,
                        ),
                        self.toggle_item(
                            tokens,
                            "otp_detect",
                            "剪贴板 2FA 验证码智能识别与一键复制",
                            "复制到手机/邮箱一次性验证码时在胶囊弹出 5 秒快捷复制条",
                            tb.enable_otp_detect,
                            Message::ToggleOtpDetect,
                        ),
                        self.toggle_item(
                            tokens,
                            "privacy_dots",
                            "摄像头 / 麦克风调用隐私提示微灯",
                            "监听系统 ConsentStore 活跃调用，在边角显示极微绿点（摄）与橙点（麦）",
                            tb.enable_privacy_dots,
                            Message::TogglePrivacyDots,
                        ),
                        self.toggle_item(
                            tokens,
                            "bluetooth_battery",
                            "蓝牙外设电量低频监测",
                            "低功耗读取支持电量上报的蓝牙音频/外设，可勾选显示在胶囊或系统页",
                            tb.enable_bluetooth_battery,
                            Message::ToggleBluetoothBattery,
                        ),
                    ]
                    .spacing(6)
                    .into(),
                ),
                column![
                    text("速记便签管理（实时同步至灵动岛工作台）")
                        .size(12.5)
                        .color(tokens.text_secondary),
                    row![
                        text_input("输入临时便签或待办事项...", &self.note_draft)
                            .on_input(Message::NoteDraftChanged)
                            .on_submit(Message::AddSettingsNote)
                            .padding([7, 10])
                            .size(12.5)
                            .width(Length::Fill),
                        secondary_button(tokens, "添加速记", true, Message::AddSettingsNote),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                    note_rows,
                ]
                .spacing(8),
            ]
            .spacing(10)
            .into(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn swatch_card<'a>(
        &self,
        tokens: ThemeTokens,
        key: &'static str,
        title: &'a str,
        subtitle: &'a str,
        swatch_color: Color,
        active: bool,
        on_press: Message,
    ) -> Element<'a, Message> {
        let scale = self.motion.card_press.get(key).map_or(1.0, |s| s.value);
        let pad_v = 10.0 * scale;
        let pad_h = 10.0 * scale;
        mouse_area(
            button(
                column![
                    container(vertical_space().height(0))
                        .width(Length::Fill)
                        .height(Length::Fixed(28.0 * scale))
                        .style(move |_| container::Style {
                            background: Some(Background::Color(swatch_color)),
                            border: Border {
                                radius: border::radius(8.0),
                                ..Default::default()
                            },
                            ..Default::default()
                        }),
                    text(title).size(12.5).color(tokens.text_primary),
                    text(subtitle).size(10.5).color(tokens.text_muted),
                ]
                .spacing(6),
            )
            .width(Length::FillPortion(1))
            .padding(Padding {
                top: pad_v,
                right: pad_h,
                bottom: pad_v,
                left: pad_h,
            })
            .style(move |_, status| button::Style {
                background: Some(Background::Color(if active {
                    tokens.nav_active_bg
                } else if matches!(status, button::Status::Hovered) {
                    tokens.card_hover_bg
                } else {
                    tokens.control_bg
                })),
                text_color: tokens.text_primary,
                border: Border {
                    color: if active {
                        tokens.active_border
                    } else {
                        Color::TRANSPARENT
                    },
                    width: if active { 1.4 } else { 0.0 },
                    radius: border::radius(tokens.control_radius + 2.0),
                },
                ..Default::default()
            })
            .on_press(on_press),
        )
        .on_press(Message::CardPress(key, true))
        .on_release(Message::CardPress(key, false))
        .on_exit(Message::CardPress(key, false))
        .into()
    }

    fn view_performance(&self, tokens: ThemeTokens) -> Element<'_, Message> {
        let perf = &self.config.performance;
        let is_auto = matches!(perf.fps_mode, FpsMode::Auto);

        let mut seg_items = vec![("智能", is_auto, Message::SetFpsMode(FpsMode::Auto))];
        let labels = ["30", "60", "90", "120", "144", "165", "240"];
        for (&fps, &lbl) in MANUAL_FPS_PRESETS.iter().zip(labels.iter()) {
            seg_items.push((
                lbl,
                perf.fps_mode == FpsMode::Manual(fps),
                Message::SetFpsMode(FpsMode::Manual(fps)),
            ));
        }

        let mut gpu_adapter_buttons = row![
            secondary_button(
                tokens,
                "系统自动",
                perf.gpu_preference == GpuPreference::Auto,
                Message::SetGpuPreference(GpuPreference::Auto),
            ),
            secondary_button(
                tokens,
                "优先核显（省电）",
                perf.gpu_preference == GpuPreference::LowPower,
                Message::SetGpuPreference(GpuPreference::LowPower),
            ),
            secondary_button(
                tokens,
                "优先独显（高性能）",
                perf.gpu_preference == GpuPreference::HighPerformance,
                Message::SetGpuPreference(GpuPreference::HighPerformance),
            ),
        ]
        .spacing(8);

        let mut physical_gpus = column![].spacing(8).width(Length::Fill);
        if self.gpu_adapter_labels.is_empty() {
            physical_gpus = physical_gpus.push(
                text("未枚举到独立 DXGI 物理适配器，将按系统默认显卡运行")
                    .size(12)
                    .color(tokens.text_muted),
            );
        } else {
            for pair in self.gpu_adapter_labels.chunks(2) {
                let mut row_items = row![].spacing(8).width(Length::Fill);
                for &(luid, label) in pair {
                    let selected = perf.gpu_preference == GpuPreference::AdapterLuid(luid);
                    row_items = row_items.push(secondary_button(
                        tokens,
                        label,
                        selected,
                        Message::SetGpuPreference(GpuPreference::AdapterLuid(luid)),
                    ));
                }
                physical_gpus = physical_gpus.push(row_items);
            }
        }
        gpu_adapter_buttons = gpu_adapter_buttons.align_y(Alignment::Center);

        column![
            heading(
                tokens,
                "性能与帧率引擎",
                "支持智能自适应高刷与手动锁定 30–240 FPS，默认微刘海静态零功耗休眠"
            ),
            card_box(
                tokens,
                false,
                column![
                    text("GPU 渲染适配器（核显 / 独显切换）")
                        .size(14)
                        .color(tokens.text_primary),
                    gpu_adapter_buttons,
                    physical_gpus,
                    grouped_well(
                        tokens,
                        row![
                            column![
                                text("设置中心渲染引擎（内存与流畅度平衡）")
                                    .size(13)
                                    .color(tokens.text_primary),
                                text("GPU 硬件加速提供零残影高刷体验；切换引擎后重新打开设置窗口生效")
                                    .size(11.5)
                                    .color(tokens.text_muted),
                            ]
                            .spacing(2)
                            .width(Length::Fill),
                            container(segmented_control(
                                tokens,
                                vec![
                                    (
                                        "GPU 加速",
                                        perf.settings_renderer == SettingsRendererMode::AutoGpu,
                                        Message::SetSettingsRenderer(SettingsRendererMode::AutoGpu),
                                    ),
                                    (
                                        "轻量软件",
                                        perf.settings_renderer
                                            == SettingsRendererMode::SoftwareLight,
                                        Message::SetSettingsRenderer(
                                            SettingsRendererMode::SoftwareLight,
                                        ),
                                    ),
                                ],
                                self.renderer_seg_pos.value,
                                self.renderer_seg_pos.velocity,
                            ))
                            .width(Length::Fixed(190.0)),
                        ]
                        .spacing(12)
                        .align_y(Alignment::Center)
                        .into(),
                    ),
                ]
                .spacing(10)
                .into(),
            ),
            card_box(
                tokens,
                false,
                column![
                    text("渲染帧率策略 (FPS)").size(14).color(tokens.text_primary),
                    segmented_control(
                        tokens,
                        seg_items,
                        self.fps_seg_pos.value,
                        self.fps_seg_pos.velocity,
                    ),
                    text(if is_auto {
                        "当前模式：弹簧动画期自动同步显示器原生高刷（最高 240Hz），静态浏览自动降频，微刘海静止 0 FPS 事件阻塞休眠。"
                    } else {
                        "当前模式：活动窗口期间按选定帧率上限稳定驱动 DirectComposition 合成器。"
                    })
                    .size(12)
                    .color(tokens.text_secondary),
                ]
                .spacing(12)
                .into(),
            ),
            card_box(
                tokens,
                false,
                column![
                    text("精细省电与监控开关").size(14).color(tokens.text_primary),
                    grouped_well(
                        tokens,
                        self.toggle_item(
                            tokens,
                            "zero_fps_sleep",
                            "默认微刘海静态时进入 0 FPS 事件阻塞休眠（推荐）",
                            "动画收敛后零 GPU 提交、零背景采样线程唤醒",
                            perf.dormant_zero_fps_sleep,
                            Message::ToggleZeroFpsSleep,
                        ),
                    ),
                    grouped_well(
                        tokens,
                        self.toggle_item(
                            tokens,
                            "battery_throttle",
                            "笔记本电池供电时自动限制动画峰值帧率以延长续航",
                            "直流电源下自动上限封顶以降低整机功耗",
                            perf.battery_saver_throttle,
                            Message::ToggleBatteryThrottle,
                        ),
                    ),
                    grouped_well(
                        tokens,
                        self.toggle_item(
                            tokens,
                            "fullscreen_pause",
                            "全屏游戏或全屏视频时暂停渲染与动画",
                            "保持低干扰并释放显存带宽",
                            perf.fullscreen_pause,
                            Message::ToggleFullscreenPause,
                        ),
                    ),
                    grouped_well(
                        tokens,
                        self.toggle_item(
                            tokens,
                            "perf_overlay",
                            "在展开面板角标显示实时 FPS / 帧耗时 / 内存微监控",
                            "右下角极简等宽数值角标",
                            perf.show_perf_overlay,
                            Message::TogglePerfOverlay,
                        ),
                    ),
                ]
                .spacing(8)
                .into(),
            ),
        ]
        .spacing(14)
        .into()
    }

    fn start_marketplace_fetch(&mut self) {
        if self.marketplace_rx.is_some() {
            return;
        }
        let custom = self.config.plugins.marketplace_url.clone();
        let (tx, rx) = mpsc::channel();
        self.marketplace_rx = Some(rx);
        self.marketplace_state = MarketplaceFetchState::Loading;
        std::thread::spawn(move || {
            let custom_opt = (!custom.trim().is_empty()).then_some(custom.as_str());
            let res = fetch_marketplace_index(custom_opt, Some(BUNDLED_MARKETPLACE_JSON));
            let _ = tx.send(res);
        });
    }

    fn view_plugins(&self, tokens: ThemeTokens) -> Element<'_, Message> {
        let permission_tag = |perm: xz_core::PluginPermission| -> &'static str {
            match perm {
                xz_core::PluginPermission::NetworkHttps => "HTTPS 请求",
                xz_core::PluginPermission::SystemStats => "系统状态",
                xz_core::PluginPermission::SystemCleanTemp => "清理 %TEMP%",
                xz_core::PluginPermission::SystemFlushDns => "刷新 DNS",
                xz_core::PluginPermission::MediaRead => "媒体信息",
                xz_core::PluginPermission::ClipboardRead => "剪贴板读取",
                xz_core::PluginPermission::McpInvoke => "MCP 桥接",
                xz_core::PluginPermission::StorageLocal => "本地存储",
            }
        };

        let subtab_bar = container(segmented_control(
            tokens,
            vec![
                (
                    "已安装插件",
                    self.plugins_subtab == PluginsSubTab::Installed,
                    Message::SelectPluginsSubTab(PluginsSubTab::Installed),
                ),
                (
                    "开源插件市场",
                    self.plugins_subtab == PluginsSubTab::Marketplace,
                    Message::SelectPluginsSubTab(PluginsSubTab::Marketplace),
                ),
                (
                    "AI Prompt 工作室",
                    self.plugins_subtab == PluginsSubTab::PromptStudio,
                    Message::SelectPluginsSubTab(PluginsSubTab::PromptStudio),
                ),
            ],
            self.plugin_subtab_seg.value,
            self.plugin_subtab_seg.velocity,
        ))
        .max_width(480.0);

        let make_category_filter_bar = || -> Element<'_, Message> {
            row![
                secondary_button(
                    tokens,
                    "全部分类",
                    self.plugin_category_filter.is_none(),
                    Message::SetPluginCategoryFilter(None),
                ),
                secondary_button(
                    tokens,
                    "桌面悬浮窗",
                    self.plugin_category_filter == Some(xz_core::PluginCategory::DesktopWidget),
                    Message::SetPluginCategoryFilter(Some(xz_core::PluginCategory::DesktopWidget)),
                ),
                secondary_button(
                    tokens,
                    "灵动岛模块",
                    self.plugin_category_filter == Some(xz_core::PluginCategory::IslandModule),
                    Message::SetPluginCategoryFilter(Some(xz_core::PluginCategory::IslandModule)),
                ),
                secondary_button(
                    tokens,
                    "双栖插件",
                    self.plugin_category_filter == Some(xz_core::PluginCategory::Hybrid),
                    Message::SetPluginCategoryFilter(Some(xz_core::PluginCategory::Hybrid)),
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .into()
        };

        let body: Element<'_, Message> = match self.plugins_subtab {
            PluginsSubTab::Installed => {
                let mut plugin_list = column![make_category_filter_bar()].spacing(8);
                let visible_plugins: Vec<&PluginCardSnapshot> = self
                    .plugins
                    .iter()
                    .filter(|card| {
                        self.plugin_category_filter
                            .is_none_or(|f| card.category() == f)
                    })
                    .collect();
                if visible_plugins.is_empty() {
                    plugin_list = plugin_list.push(grouped_well(
                        tokens,
                        text(if self.plugins.is_empty() {
                            "暂未发现独立插件，请前往「开源插件市场」一键安装或下方导入本地插件。"
                        } else {
                            "当前分类下暂无已安装插件，可切换上方分类筛选查看。"
                        })
                        .size(12.5)
                        .color(tokens.text_secondary)
                        .into(),
                    ));
                } else {
                    for card in visible_plugins {
                        let id = card.manifest.id.clone();
                        let id_widget = id.clone();
                        let id_uninstall = id.clone();
                        let kind_label = match card.manifest.kind {
                            xz_core::PluginKind::TomlCard => "TOML",
                            xz_core::PluginKind::McpBridge => "MCP",
                            xz_core::PluginKind::Wasm => "WASM",
                        };
                        let cat_label = card.category().label_zh();
                        let mut badge_row = row![
                            text(card.manifest.name.clone())
                                .size(13.5)
                                .color(tokens.text_primary),
                            container(text(kind_label).size(10.5).color(tokens.accent_bright))
                                .padding([2, 8])
                                .style(move |_| container::Style {
                                    background: Some(Background::Color(tokens.nav_active_bg)),
                                    border: Border {
                                        radius: border::radius(999),
                                        ..Default::default()
                                    },
                                    ..Default::default()
                                }),
                            container(text(cat_label).size(10.5).color(tokens.text_secondary))
                                .padding([2, 8])
                                .style(move |_| container::Style {
                                    background: Some(Background::Color(tokens.control_bg)),
                                    border: Border {
                                        radius: border::radius(999),
                                        ..Default::default()
                                    },
                                    ..Default::default()
                                }),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center);
                        for perm in card.manifest.permissions.iter().take(2) {
                            badge_row = badge_row.push(
                                text(permission_tag(*perm))
                                    .size(10.5)
                                    .color(tokens.text_muted),
                            );
                        }

                        plugin_list = plugin_list.push(grouped_well(
                            tokens,
                            row![
                                column![
                                    badge_row,
                                    text(format!(
                                        "{} · v{} · {}",
                                        card.manifest.id,
                                        card.manifest.version,
                                        card.manifest.description
                                    ))
                                    .size(11.5)
                                    .color(tokens.text_muted),
                                ]
                                .spacing(4)
                                .width(Length::Fill),
                                row![
                                    secondary_button(
                                        tokens,
                                        "独立悬浮窗",
                                        false,
                                        Message::LaunchFloatingWidget(id_widget),
                                    ),
                                    secondary_button(
                                        tokens,
                                        if card.enabled {
                                            "已启用"
                                        } else {
                                            "已停用"
                                        },
                                        card.enabled,
                                        Message::TogglePlugin(id),
                                    ),
                                    compact_icon_button(
                                        tokens,
                                        "卸载",
                                        false,
                                        Message::UninstallPlugin(id_uninstall),
                                    ),
                                ]
                                .spacing(6)
                                .align_y(Alignment::Center),
                            ]
                            .spacing(10)
                            .align_y(Alignment::Center)
                            .into(),
                        ));
                    }
                }

                let local_import_card = card_box(
                    tokens,
                    false,
                    column![
                        text("从本地文件夹导入插件")
                            .size(13.5)
                            .color(tokens.text_primary),
                        text("输入包含 manifest.toml 或 manifest.json 的插件文件夹路径，校验后复制到独立 plugins/ 目录。")
                            .size(11.5)
                            .color(tokens.text_muted),
                        row![
                            text_input(
                                "例如 D:\\Plugins\\my-custom-card",
                                &self.local_import_draft,
                            )
                            .on_input(Message::LocalImportPathChanged)
                            .on_submit(Message::ImportLocalPlugin)
                            .padding([8, 12])
                            .size(12.5)
                            .width(Length::Fill),
                            primary_button(tokens, "安全导入", Message::ImportLocalPlugin),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                    ]
                    .spacing(8)
                    .into(),
                );

                column![
                    card_box(tokens, false, plugin_list.into()),
                    local_import_card,
                ]
                .spacing(12)
                .into()
            }
            PluginsSubTab::Marketplace => {
                let source_label = match &self.marketplace_state {
                    MarketplaceFetchState::Idle => "等待刷新",
                    MarketplaceFetchState::Loading => "正在拉取清单...",
                    MarketplaceFetchState::Loaded { source, .. } => source.as_str(),
                    MarketplaceFetchState::Error(_) => "拉取失败",
                };

                let toolbar = card_box(
                    tokens,
                    false,
                    column![
                        row![
                            text("GitHub 开源插件市场")
                                .size(14.0)
                                .color(tokens.text_primary),
                            container(
                                text(format!("源: {source_label}"))
                                    .size(10.5)
                                    .color(tokens.accent_bright),
                            )
                            .padding([2, 8])
                            .style(move |_| container::Style {
                                background: Some(Background::Color(tokens.nav_active_bg)),
                                border: Border {
                                    radius: border::radius(999),
                                    ..Default::default()
                                },
                                ..Default::default()
                            }),
                            horizontal_space(),
                            secondary_button(
                                tokens,
                                "刷新市场",
                                false,
                                Message::RefreshMarketplace,
                            ),
                            secondary_button(
                                tokens,
                                "投稿插件 (PR)",
                                false,
                                Message::OpenPublicUrl(format!(
                                    "https://github.com/{GITHUB_REPO}/tree/main/marketplace"
                                )),
                            ),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                        row![
                            text_input("按名称、作者或标签搜索插件...", &self.marketplace_query)
                                .on_input(Message::MarketplaceQueryChanged)
                                .padding([8, 12])
                                .size(12.5)
                                .width(Length::Fill),
                            text_input(
                                "可选自定义镜像 registry.json URL（留空使用 GitHub Raw + jsDelivr 双源）",
                                &self.marketplace_url_draft,
                            )
                            .on_input(Message::MarketplaceUrlChanged)
                            .on_submit(Message::SaveMarketplaceUrl)
                            .padding([8, 12])
                            .size(12.0)
                            .width(Length::Fill),
                            secondary_button(tokens, "应用源", false, Message::SaveMarketplaceUrl),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                    ]
                    .spacing(10)
                    .into(),
                );

                let list_panel: Element<'_, Message> = match &self.marketplace_state {
                    MarketplaceFetchState::Idle | MarketplaceFetchState::Loading => card_box(
                        tokens,
                        false,
                        text("正在通过 GitHub Raw / jsDelivr CDN 双源同步开源插件列表...")
                            .size(12.5)
                            .color(tokens.text_secondary)
                            .into(),
                    ),
                    MarketplaceFetchState::Error(err) => card_box(
                        tokens,
                        false,
                        row![
                            text(format!("拉取市场失败: {err}"))
                                .size(12.5)
                                .color(Color::from_rgb(0.95, 0.58, 0.56))
                                .width(Length::Fill),
                            secondary_button(tokens, "重试", false, Message::RefreshMarketplace),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center)
                        .into(),
                    ),
                    MarketplaceFetchState::Loaded { index, .. } => {
                        let q = self.marketplace_query.trim().to_ascii_lowercase();
                        let mut cards = column![].spacing(10);
                        let filtered: Vec<&MarketplacePlugin> = index
                            .plugins
                            .iter()
                            .filter(|p| {
                                let matches_cat = self
                                    .plugin_category_filter
                                    .is_none_or(|f| p.resolved_category() == f);
                                let matches_q = q.is_empty()
                                    || p.name.to_ascii_lowercase().contains(&q)
                                    || p.description.to_ascii_lowercase().contains(&q)
                                    || p.author.to_ascii_lowercase().contains(&q)
                                    || p.tags.iter().any(|t| t.to_ascii_lowercase().contains(&q));
                                matches_cat && matches_q
                            })
                            .collect();
                        cards = cards.push(make_category_filter_bar());
                        if filtered.is_empty() {
                            cards = cards.push(grouped_well(
                                tokens,
                                text("当前分类或关键词下没有匹配的插件。")
                                    .size(12.5)
                                    .color(tokens.text_muted)
                                    .into(),
                            ));
                        } else {
                            for entry in filtered {
                                let installed =
                                    self.plugins.iter().find(|p| p.manifest.id == entry.id);
                                let is_installing =
                                    self.installing_plugin_id.as_deref() == Some(entry.id.as_str());
                                let kind_label = match entry.kind {
                                    xz_core::PluginKind::TomlCard => "TOML",
                                    xz_core::PluginKind::McpBridge => "MCP",
                                    xz_core::PluginKind::Wasm => "WASM",
                                };
                                let cat_label = entry.resolved_category().label_zh();
                                let meta_row = row![
                                    text(entry.name.clone())
                                        .size(14.0)
                                        .color(tokens.text_primary),
                                    container(
                                        text(format!("v{} · {kind_label}", entry.version))
                                            .size(10.5)
                                            .color(tokens.accent_bright),
                                    )
                                    .padding([2, 8])
                                    .style(move |_| {
                                        container::Style {
                                            background: Some(Background::Color(
                                                tokens.nav_active_bg,
                                            )),
                                            border: Border {
                                                radius: border::radius(999),
                                                ..Default::default()
                                            },
                                            ..Default::default()
                                        }
                                    }),
                                    container(
                                        text(cat_label).size(10.5).color(tokens.text_secondary),
                                    )
                                    .padding([2, 8])
                                    .style(move |_| {
                                        container::Style {
                                            background: Some(Background::Color(tokens.control_bg)),
                                            border: Border {
                                                radius: border::radius(999),
                                                ..Default::default()
                                            },
                                            ..Default::default()
                                        }
                                    }),
                                ]
                                .spacing(8)
                                .align_y(Alignment::Center);
                                let perms_summary = if entry.permissions.is_empty() {
                                    "零特殊权限".to_string()
                                } else {
                                    entry
                                        .permissions
                                        .iter()
                                        .map(|p| permission_tag(*p))
                                        .collect::<Vec<_>>()
                                        .join(" / ")
                                };

                                let mut actions = row![].spacing(6).align_y(Alignment::Center);
                                if let Some(inst) = installed {
                                    let needs_update = inst.manifest.version != entry.version;
                                    actions = actions.push(secondary_button(
                                        tokens,
                                        "打开悬浮窗",
                                        false,
                                        Message::LaunchFloatingWidget(entry.id.clone()),
                                    ));
                                    actions = actions.push(secondary_button(
                                        tokens,
                                        if is_installing {
                                            "校验中..."
                                        } else if needs_update {
                                            "更新版本"
                                        } else {
                                            "校验覆盖"
                                        },
                                        false,
                                        Message::InstallMarketplacePlugin(entry.clone()),
                                    ));
                                    actions = actions.push(compact_icon_button(
                                        tokens,
                                        "卸载",
                                        false,
                                        Message::UninstallPlugin(entry.id.clone()),
                                    ));
                                } else {
                                    actions = actions.push(primary_button(
                                        tokens,
                                        if is_installing {
                                            "安装校验中..."
                                        } else {
                                            "一键安装"
                                        },
                                        Message::InstallMarketplacePlugin(entry.clone()),
                                    ));
                                }

                                cards = cards.push(grouped_well(
                                    tokens,
                                    row![
                                        column![
                                            meta_row,
                                            text(entry.description.clone())
                                                .size(12.0)
                                                .color(tokens.text_secondary),
                                            text(format!(
                                                "作者: {} · 权限: {} · SHA-256 已签名校验",
                                                entry.author, perms_summary
                                            ))
                                            .size(11.0)
                                            .color(tokens.text_muted),
                                        ]
                                        .spacing(4)
                                        .width(Length::Fill),
                                        actions,
                                    ]
                                    .spacing(10)
                                    .align_y(Alignment::Center)
                                    .into(),
                                ));
                            }
                        }
                        card_box(tokens, false, cards.into())
                    }
                };

                column![toolbar, list_panel].spacing(12).into()
            }
            PluginsSubTab::PromptStudio => {
                let prompt_text = render_agent_prompt(self.prompt_kind);
                card_box(
                    tokens,
                    false,
                    column![
                        row![
                            text("用 AI Agent 快捷生成插件 (Prompt 模板)")
                                .size(14)
                                .color(tokens.text_primary),
                            horizontal_space(),
                            secondary_button(
                                tokens,
                                "TOML 卡片",
                                self.prompt_kind == AgentPromptKind::TomlCard,
                                Message::SelectPromptKind(AgentPromptKind::TomlCard),
                            ),
                            secondary_button(
                                tokens,
                                "MCP 工具接入",
                                self.prompt_kind == AgentPromptKind::McpBridge,
                                Message::SelectPromptKind(AgentPromptKind::McpBridge),
                            ),
                            secondary_button(
                                tokens,
                                "WASM 插件",
                                self.prompt_kind == AgentPromptKind::WasmPlugin,
                                Message::SelectPromptKind(AgentPromptKind::WasmPlugin),
                            ),
                            secondary_button(
                                tokens,
                                "源码维护",
                                self.prompt_kind == AgentPromptKind::RepoMaintenance,
                                Message::SelectPromptKind(AgentPromptKind::RepoMaintenance),
                            ),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                        container(
                            scrollable(
                                text(prompt_text)
                                    .size(12)
                                    .font(Font::with_name("Cascadia Mono"))
                                    .color(tokens.text_secondary),
                            )
                            .height(Length::Fixed(220.0))
                            .width(Length::Fill),
                        )
                        .padding(14)
                        .width(Length::Fill)
                        .style(move |_| container::Style {
                            background: Some(Background::Color(tokens.nested_bg)),
                            border: Border {
                                radius: border::radius(tokens.control_radius),
                                ..Default::default()
                            },
                            ..Default::default()
                        }),
                        row![
                            text("支持任意 AI Coding Agent，写完放入独立 plugins/ 目录后点击「热重载插件」即可打开独立悬浮窗。")
                                .size(11.5)
                                .color(tokens.text_muted),
                            horizontal_space(),
                            primary_button(tokens, "一键复制给 AI Agent", Message::CopyAgentPrompt),
                        ]
                        .align_y(Alignment::Center),
                    ]
                    .spacing(10)
                    .into(),
                )
            }
        };

        column![
            row![
                heading(
                    tokens,
                    "插件中心与开源插件市场",
                    "独立 plugins/ 目录托管 · 一键拉起桌面悬浮窗 · 支持 GitHub 市场与本地文件夹导入"
                ),
                horizontal_space(),
                secondary_button(tokens, "打开插件目录", false, Message::OpenPluginsFolder),
                secondary_button(tokens, "热重载插件", false, Message::ReloadPlugins),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            subtab_bar,
            body,
        ]
        .spacing(14)
        .into()
    }

    fn view_display(&self, tokens: ThemeTokens) -> Element<'_, Message> {
        let d = &self.config.display;
        column![
            heading(
                tokens,
                "多屏定位与防打扰",
                "控制灵动岛在多显示器间的停靠位置与全屏退避策略"
            ),
            card_box(
                tokens,
                false,
                column![
                    text("显示屏幕策略").size(14).color(tokens.text_primary),
                    row![
                        secondary_button(
                            tokens,
                            "仅主显示器",
                            d.monitor_strategy == MonitorStrategy::Primary,
                            Message::SetMonitorStrategy(MonitorStrategy::Primary),
                        ),
                        secondary_button(
                            tokens,
                            "跟随当前光标所在屏幕",
                            d.monitor_strategy == MonitorStrategy::ActiveCursor,
                            Message::SetMonitorStrategy(MonitorStrategy::ActiveCursor),
                        ),
                    ]
                    .spacing(8),
                ]
                .spacing(10)
                .into(),
            ),
            card_box(
                tokens,
                false,
                column![
                    grouped_well(
                        tokens,
                        self.toggle_item(
                            tokens,
                            "hide_fullscreen",
                            "检测到全屏游戏或全屏视频时自动隐藏灵动岛",
                            "通过 SHQueryUserNotificationState 与桌面矩形智能判定",
                            d.hide_in_fullscreen,
                            Message::ToggleHideFullscreen,
                        ),
                    ),
                    grouped_well(
                        tokens,
                        self.toggle_item(
                            tokens,
                            "click_through",
                            "凹弧边缘外区域强制启用鼠标穿透（绝不误触网页标签页）",
                            "精确依据三阶贝塞尔几何实时切换 WS_EX_TRANSPARENT",
                            d.click_through_when_dormant,
                            Message::ToggleClickThrough,
                        ),
                    ),
                ]
                .spacing(8)
                .into(),
            ),
            card_box(
                tokens,
                false,
                column![
                    text("浏览器换标签页智能防误触")
                        .size(14)
                        .color(tokens.text_primary),
                    self.toggle_item(
                        tokens,
                        "browser_smart_guard",
                        "最大化浏览器位于前台时启用防误触（顶边中央驻留或单击唤出）",
                        "开启后切换网页标签页不会轻易误唤出；直接左键单击微刘海仍可立即展开",
                        d.browser_smart_guard,
                        Message::ToggleBrowserSmartGuard,
                    ),
                    thin_slider_row(
                        tokens,
                        "悬停触发核心热区宽度（仅中央比例内触发）",
                        format!("{:.0}%", d.hover_trigger_width_ratio * 100.0),
                        0.25..=1.0,
                        d.hover_trigger_width_ratio,
                        0.05,
                        Message::HoverTriggerWidthChanged,
                    ),
                    row![
                        thin_slider_row(
                            tokens,
                            "最大化浏览器顶边驻留延时",
                            format!("{} ms", d.browser_dwell_ms),
                            150.0..=1000.0,
                            d.browser_dwell_ms as f32,
                            10.0,
                            |v| Message::BrowserDwellChanged(v.round() as u32),
                        ),
                        thin_slider_row(
                            tokens,
                            "快速横扫过滤速度阈值",
                            format!("{:.0} px/s", d.max_trigger_speed_px_s),
                            100.0..=1200.0,
                            d.max_trigger_speed_px_s,
                            20.0,
                            Message::MaxTriggerSpeedChanged,
                        ),
                    ]
                    .spacing(18),
                ]
                .spacing(10)
                .into(),
            ),
        ]
        .spacing(14)
        .into()
    }

    fn view_widgets(&self, tokens: ThemeTokens) -> Element<'_, Message> {
        let mut catalog: Vec<(String, String, String, String)> = vec![
            (
                "builtin.file_box".into(),
                "桌面文件收纳盒（主实例）".into(),
                "DeskBox 风格真实系统图标与图片缩略图、网格/列表切换、子目录导航、拖拽收纳与贴边自动收起".into(),
                "桌面悬浮窗".into(),
            ),
            (
                "builtin.file_box:work".into(),
                "桌面文件收纳盒（工作区实例）".into(),
                "多实例隔离绑定第二个常用项目目录，独立主题、视图与尺寸记忆".into(),
                "桌面悬浮窗".into(),
            ),
            (
                "builtin.notes_todo".into(),
                "便签与待办清单".into(),
                "与灵动岛共享 data/todos.toml，支持勾选完成与一键从剪贴板新建待办".into(),
                "桌面悬浮窗".into(),
            ),
            (
                "builtin.sys_monitor".into(),
                "硬件性能监控卡片".into(),
                "CPU / GPU / 内存圆环仪表、实时上下行网速与 24 点趋势折线".into(),
                "桌面悬浮窗".into(),
            ),
            (
                "builtin.mini_media".into(),
                "极简音乐悬浮卡片".into(),
                "封面缩略图、当前简体中文同步歌词、三键播控与进度条点击拖拽".into(),
                "桌面悬浮窗".into(),
            ),
            (
                "com.xzisland.temp_dns_cleaner".into(),
                "XzClean 液态清理胶囊".into(),
                "极简无字胶囊设计，点击后流动展示释放 MB 与 DNS 清理反馈，右下角自由拉伸".into(),
                "双栖插件".into(),
            ),
        ];
        // Auto-route all installed external DesktopWidget / Hybrid plugins into this management page.
        for card in &self.plugins {
            if card.enabled
                && card.category().supports_desktop_widget()
                && !catalog
                    .iter()
                    .any(|(cid, _, _, _)| cid == &card.manifest.id)
            {
                catalog.push((
                    card.manifest.id.clone(),
                    card.manifest.name.clone(),
                    if card.manifest.description.is_empty() {
                        card.summary_text.clone()
                    } else {
                        card.manifest.description.clone()
                    },
                    card.category().label_zh().into(),
                ));
            }
        }

        let mut cards = column![].spacing(12);
        for (id, name, desc, badge) in catalog {
            let cfg = load_widget_config(&id);
            let id_owned = id.clone();
            let auto_label = if cfg.auto_start {
                "随岛自启：开"
            } else {
                "随岛自启：关"
            };
            let snap_label = if cfg.grid_snap {
                "松手磁吸：开"
            } else {
                "松手磁吸：关"
            };

            let theme_label = match cfg.theme {
                xz_core::WidgetTheme::LiquidGlassDark => "主题：深邃液态玻璃",
                xz_core::WidgetTheme::LiquidGlassLight => "主题：冰晶浅色玻璃",
                xz_core::WidgetTheme::ObsidianMinimal => "主题：黑曜极简",
                xz_core::WidgetTheme::PureBlackGlass => "主题：极夜纯黑",
                xz_core::WidgetTheme::FrostedSplit => "主题：磨砂分体",
            };
            let mut card_col = column![
                row![
                    column![
                        row![
                            text(name).size(14).color(tokens.text_primary),
                            container(text(badge).size(10.5).color(tokens.accent_bright))
                                .padding([2, 8])
                                .style(move |_| container::Style {
                                    background: Some(Background::Color(tokens.nav_active_bg)),
                                    border: Border {
                                        radius: border::radius(999),
                                        ..Default::default()
                                    },
                                    ..Default::default()
                                }),
                            container(text("桌面层驻留").size(10.5).color(tokens.text_secondary))
                                .padding([2, 8])
                                .style(move |_| container::Style {
                                    background: Some(Background::Color(tokens.control_bg)),
                                    border: Border {
                                        radius: border::radius(999),
                                        ..Default::default()
                                    },
                                    ..Default::default()
                                }),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                        text(desc).size(11.5).color(tokens.text_muted),
                    ]
                    .spacing(3),
                    horizontal_space(),
                    primary_button(
                        tokens,
                        "弹出悬浮窗",
                        Message::LaunchFloatingWidget(id_owned.clone()),
                    ),
                ]
                .align_y(Alignment::Center)
                .spacing(12),
                row![
                    secondary_button(
                        tokens,
                        theme_label,
                        false,
                        Message::WidgetCycleTheme(id_owned.clone()),
                    ),
                    secondary_button(
                        tokens,
                        auto_label,
                        false,
                        Message::WidgetToggleAutoStart(id_owned.clone()),
                    ),
                    secondary_button(
                        tokens,
                        snap_label,
                        false,
                        Message::WidgetToggleGridSnap(id_owned.clone()),
                    ),
                    secondary_button(
                        tokens,
                        "恢复默认尺寸",
                        false,
                        Message::WidgetResetLayout(id_owned.clone()),
                    ),
                ]
                .spacing(8),
            ]
            .spacing(10);

            if id == "builtin.file_box" || id == "builtin.file_box:work" {
                let draft = if id == "builtin.file_box:work" {
                    &self.work_file_box_path_draft
                } else {
                    &self.file_box_path_draft
                };
                let id_change = id_owned.clone();
                card_col = card_col.push(
                    row![
                        text_input(
                            "留空默认绑定桌面（Desktop），或输入本地文件夹绝对路径...",
                            draft,
                        )
                        .on_input(move |val| Message::FileBoxPathChanged(id_change.clone(), val))
                        .padding([8, 12])
                        .size(12.5)
                        .width(Length::Fill),
                        secondary_button(
                            tokens,
                            "保存目录",
                            false,
                            Message::SaveFileBoxPath(id_owned),
                        ),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                );
            }

            cards = cards.push(card_box(tokens, false, card_col.into()));
        }

        column![
            heading(
                tokens,
                "模块化桌面悬浮窗（v5.0 DeskBox 高度还原）",
                "100% 纯 Rust 丝滑琉璃引擎 · 严格桌面底层驻留（不遮挡应用）· 真实系统图标与自研动态右键菜单",
            ),
            card_box(
                tokens,
                false,
                row![
                    column![
                        text("桌面独立歌词悬浮条（builtin.desktop_lyrics）")
                            .size(14)
                            .color(tokens.text_primary),
                        text("屏幕底部居中大号加粗简体中文同步歌词，支持鼠标穿透锁定与 ±100ms 微调")
                            .size(11.5)
                            .color(tokens.text_muted),
                    ]
                    .spacing(2),
                    horizontal_space(),
                    primary_button(
                        tokens,
                        "弹出桌面歌词条",
                        Message::LaunchFloatingWidget("builtin.desktop_lyrics".into()),
                    ),
                ]
                .align_y(Alignment::Center)
                .into(),
            ),
            cards,
        ]
        .spacing(14)
        .into()
    }

    fn view_notifications(&self, tokens: ThemeTokens) -> Element<'_, Message> {
        let n = &self.config.notifications;
        let payload =
            build_lan_sms_pairing_payload(&self.lan_sms_ip, n.lan_sms_port, &self.lan_sms_token);
        let qr_widget: Element<'_, Message> = match encode_qr(&payload) {
            Some(matrix) => qr_matrix_view(matrix.size, matrix.modules, 4.2),
            None => container(text("二维码生成失败").size(12).color(tokens.text_muted))
                .padding(16)
                .into(),
        };
        let endpoint_url = format!("http://{}:{}/v1/sms", self.lan_sms_ip, n.lan_sms_port);

        column![
            heading(
                tokens,
                "三路通知聚合与局域网手机短信验证码",
                "覆盖 NTQQ / 微信 / 邮件 / Phone Link 与局域网手机短信，自动提取验证码与安全验证链接",
            ),
            card_box(
                tokens,
                false,
                column![
                    text("桌面通知监听通道").size(14).color(tokens.text_primary),
                    grouped_well(
                        tokens,
                        column![
                            self.toggle_item(
                                tokens,
                                "notify_wpn_db",
                                "Windows 通知中心只读快照（wpndatabase.db）",
                                "原生调用 winsqlite3.dll 零锁定读取系统 Toast，免 MSIX 签名即可监听",
                                n.enable_wpn_db,
                                Message::ToggleNotifyWpnDb,
                            ),
                            self.toggle_item(
                                tokens,
                                "notify_uia_chat",
                                "传统桌面版 QQ / 微信独立气泡兜底监听（Win32 UIA）",
                                "当旧版客户端不走系统通知中心时，自动捕获右下角消息气泡",
                                n.enable_uia_chat,
                                Message::ToggleNotifyUiaChat,
                            ),
                            self.toggle_item(
                                tokens,
                                "notify_qq",
                                "聚合 QQ 消息与登录验证提醒",
                                "提取 QQ 消息摘要、安全验证码与登录验证链接",
                                n.enable_qq,
                                Message::ToggleNotifyQq,
                            ),
                            self.toggle_item(
                                tokens,
                                "notify_wechat",
                                "聚合微信消息通知",
                                "支持 NT 架构微信与经典桌面版微信气泡通知",
                                n.enable_wechat,
                                Message::ToggleNotifyWechat,
                            ),
                            self.toggle_item(
                                tokens,
                                "notify_email_toast",
                                "聚合桌面邮件客户端与网页邮箱通知",
                                "优先筛选验证码与确认/激活验证链接（严格限制公开 HTTPS）",
                                n.enable_email_toast,
                                Message::ToggleNotifyEmailToast,
                            ),
                            self.toggle_item(
                                tokens,
                                "notify_phone_link",
                                "聚合 Windows 手机连接（Phone Link）短信通知",
                                "同步手机连接转发的验证码短信到灵动岛一键复制",
                                n.enable_phone_link,
                                Message::ToggleNotifyPhoneLink,
                            ),
                            self.toggle_item(
                                tokens,
                                "notify_auto_copy_otp",
                                "识别到验证码时自动写入系统剪贴板",
                                "默认关闭保护隐私；开启后收到验证码即刻 Ctrl+V 可用",
                                n.auto_copy_otp,
                                Message::ToggleNotifyAutoCopyOtp,
                            ),
                        ]
                        .spacing(6)
                        .into(),
                    ),
                ]
                .spacing(10)
                .into(),
            ),
            card_box(
                tokens,
                false,
                column![
                    text("局域网手机短信验证码网关（iOS 快捷指令 / Android SmsForwarder）")
                        .size(14)
                        .color(tokens.text_primary),
                    grouped_well(
                        tokens,
                        self.toggle_item(
                            tokens,
                            "notify_lan_sms",
                            "启用纯 Rust 局域网短信接收服务（仅限局域网 + 配对密钥校验）",
                            "仅筛选含验证码或安全验证链接的短信入岛，绝不落盘无关个人短信",
                            n.lan_sms_enabled,
                            Message::ToggleLanSmsEnabled,
                        ),
                    ),
                    row![
                        container(qr_widget)
                            .padding(8)
                            .style(move |_| container::Style {
                                background: Some(Background::Color(Color::from_rgba(1.0, 1.0, 1.0, 0.04))),
                                border: Border {
                                    radius: border::radius(12),
                                    color: tokens.border_subtle,
                                    width: 1.0,
                                },
                                ..Default::default()
                            }),
                        column![
                            text(format!("接收地址：{endpoint_url}"))
                                .size(12.5)
                                .color(tokens.text_primary),
                            text(format!("配对密钥（X-XzIsland-Token）：{}", self.lan_sms_token))
                                .size(11.5)
                                .color(tokens.text_secondary),
                            row![
                                text("监听端口").size(12).color(tokens.text_muted),
                                text_input("37921", &self.lan_sms_port_draft)
                                    .on_input(Message::LanSmsPortDraftChanged)
                                    .padding([6, 10])
                                    .size(12.5)
                                    .width(Length::Fixed(96.0)),
                                secondary_button(tokens, "保存端口", false, Message::SaveLanSmsPort),
                                secondary_button(tokens, "轮换密钥", false, Message::RotateLanSmsToken),
                            ]
                            .spacing(8)
                            .align_y(Alignment::Center),
                            row![
                                secondary_button(
                                    tokens,
                                    "复制 iOS 快捷指令模板",
                                    false,
                                    Message::CopyLanSmsTemplate("ios"),
                                ),
                                secondary_button(
                                    tokens,
                                    "复制 Android 模板",
                                    false,
                                    Message::CopyLanSmsTemplate("android"),
                                ),
                                primary_button(
                                    tokens,
                                    "发送本机测试短信",
                                    Message::SendTestLanSms,
                                ),
                            ]
                            .spacing(8),
                        ]
                        .spacing(10)
                        .width(Length::Fill),
                    ]
                    .spacing(16)
                    .align_y(Alignment::Center),
                ]
                .spacing(10)
                .into(),
            ),
            card_box(
                tokens,
                false,
                column![
                    text("可选本地直连邮箱（IMAPS 993 · Windows DPAPI 本地加密）")
                        .size(14)
                        .color(tokens.text_primary),
                    grouped_well(
                        tokens,
                        self.toggle_item(
                            tokens,
                            "notify_imap",
                            "启用后台 IMAPS 验证码邮件轮询（Schannel 原生 TLS）",
                            "不依赖第三方云中转，仅提取验证码与公开 HTTPS 验证链接入岛",
                            n.imap_enabled,
                            Message::ToggleImapEnabled,
                        ),
                    ),
                    row![
                        text("快捷预设：").size(12).color(tokens.text_muted),
                        secondary_button(tokens, "QQ 邮箱", false, Message::ApplyImapPreset("imap.qq.com", 993)),
                        secondary_button(tokens, "163 邮箱", false, Message::ApplyImapPreset("imap.163.com", 993)),
                        secondary_button(tokens, "Gmail", false, Message::ApplyImapPreset("imap.gmail.com", 993)),
                        secondary_button(tokens, "Outlook", false, Message::ApplyImapPreset("outlook.office365.com", 993)),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                    row![
                        text_input("IMAPS 主机（如 imap.qq.com）", &self.imap_host_draft)
                            .on_input(Message::ImapHostDraftChanged)
                            .padding([8, 10])
                            .size(12.5)
                            .width(Length::FillPortion(3)),
                        text_input("993", &self.imap_port_draft)
                            .on_input(Message::ImapPortDraftChanged)
                            .padding([8, 10])
                            .size(12.5)
                            .width(Length::FillPortion(1)),
                    ]
                    .spacing(8),
                    row![
                        text_input("邮箱账号（例如 name@qq.com）", &self.imap_user_draft)
                            .on_input(Message::ImapUserDraftChanged)
                            .padding([8, 10])
                            .size(12.5)
                            .width(Length::FillPortion(2)),
                        text_input(
                            if self.imap_has_saved_password {
                                "已通过 DPAPI 安全保存授权码（留空保持不变）"
                            } else {
                                "输入邮箱 IMAP 授权码（非登录密码）"
                            },
                            &self.imap_pass_draft,
                        )
                        .secure(true)
                        .on_input(Message::ImapPassDraftChanged)
                        .padding([8, 10])
                        .size(12.5)
                        .width(Length::FillPortion(2)),
                    ]
                    .spacing(8),
                    row![
                        primary_button(tokens, "保存邮箱配置", Message::SaveImapSettings),
                        secondary_button(tokens, "测试 IMAPS 连接", false, Message::TestImapConnection),
                    ]
                    .spacing(8),
                ]
                .spacing(10)
                .into(),
            ),
        ]
        .spacing(14)
        .into()
    }

    fn view_about(&self, tokens: ThemeTokens) -> Element<'_, Message> {
        let kv_row = |k: &'static str, v: String| -> Element<'_, Message> {
            row![
                text(k)
                    .size(12.5)
                    .color(tokens.text_muted)
                    .width(Length::Fixed(130.0)),
                text(v)
                    .size(12.5)
                    .color(tokens.text_primary)
                    .width(Length::Fill),
            ]
            .spacing(12)
            .padding([8, 4])
            .align_y(Alignment::Center)
            .into()
        };

        let is_checking = matches!(self.update_state, UpdateCheckState::Checking);
        let update_detail: Element<'_, Message> = match &self.update_state {
            UpdateCheckState::Idle => text(format!(
                "当前版本 v{} · 开源仓库 {GITHUB_REPO}",
                env!("CARGO_PKG_VERSION")
            ))
            .size(12.0)
            .color(tokens.text_muted)
            .into(),
            UpdateCheckState::Checking => text("正在连接 GitHub Releases 查询最新版本...")
                .size(12.0)
                .color(tokens.accent_bright)
                .into(),
            UpdateCheckState::UpToDate(info) => row![
                text(format!("已是最新版本（{}）", info.tag_name))
                    .size(12.0)
                    .color(tokens.text_primary),
                horizontal_space(),
                secondary_button(
                    tokens,
                    "查看 Release",
                    false,
                    Message::OpenPublicUrl(info.html_url.clone()),
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .into(),
            UpdateCheckState::Available(info) => {
                let download_url = info
                    .installer_url
                    .clone()
                    .unwrap_or_else(|| info.html_url.clone());
                let mut col = column![row![
                    text(format!(
                        "发现新版本 {}（当前 v{}）",
                        info.tag_name,
                        env!("CARGO_PKG_VERSION")
                    ))
                    .size(12.5)
                    .color(tokens.accent_bright),
                    horizontal_space(),
                    primary_button(
                        tokens,
                        "下载新版安装包",
                        Message::OpenPublicUrl(download_url),
                    ),
                    secondary_button(
                        tokens,
                        "Release 详情",
                        false,
                        Message::OpenPublicUrl(info.html_url.clone()),
                    ),
                ]
                .spacing(8)
                .align_y(Alignment::Center)]
                .spacing(6);
                if !info.body_excerpt.trim().is_empty() {
                    col = col.push(
                        text(info.body_excerpt.clone())
                            .size(11.5)
                            .color(tokens.text_secondary),
                    );
                }
                col.into()
            }
            UpdateCheckState::Error(err) => row![
                text(err.clone())
                    .size(12.0)
                    .color(Color::from_rgb(0.95, 0.58, 0.56)),
                horizontal_space(),
                secondary_button(
                    tokens,
                    "打开 Releases 页面",
                    false,
                    Message::OpenPublicUrl(GITHUB_RELEASES_URL.to_string()),
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .into(),
        };

        column![
            heading(
                tokens,
                "关于 XzIsland Native",
                "100% 纯 Rust 原生 Windows 灵动岛与开放插件扩展平台（MIT 开源）"
            ),
            card_box(
                tokens,
                false,
                column![
                    grouped_well(
                        tokens,
                        kv_row(
                            "渲染与底层栈",
                            format!(
                                "Win32 + DirectComposition + Direct2D + Wisland 模糊 + Iced ({})",
                                self.active_renderer_label
                            ),
                        ),
                    ),
                    grouped_well(
                        tokens,
                        kv_row("软件安装根目录", app_root_dir().display().to_string())
                    ),
                    grouped_well(
                        tokens,
                        kv_row("独立插件目录", plugins_dir().display().to_string())
                    ),
                    grouped_well(
                        tokens,
                        kv_row("本地数据目录", app_data_dir().display().to_string())
                    ),
                    grouped_well(
                        tokens,
                        kv_row("AI 上手引导目录", ai_dir().display().to_string())
                    ),
                    grouped_well(
                        tokens,
                        kv_row("配置文件路径", config_path().display().to_string())
                    ),
                    grouped_well(
                        tokens,
                        kv_row(
                            "当前设置进程内存",
                            format!("{:.1} MB（关闭窗口即完全释放）", self.memory_mb),
                        ),
                    ),
                ]
                .spacing(8)
                .into(),
            ),
            card_box(
                tokens,
                false,
                column![
                    row![
                        column![
                            text("版本更新与开放 AI 协同")
                                .size(14.0)
                                .color(tokens.text_primary),
                            text(
                                "手动查询 GitHub Releases 更新，或快速提取内置 AI 引导与工程上下文"
                            )
                            .size(11.5)
                            .color(tokens.text_muted),
                        ]
                        .spacing(3),
                        horizontal_space(),
                    ],
                    row![
                        primary_button(
                            tokens,
                            if is_checking {
                                "检查中..."
                            } else {
                                "检查 GitHub 更新"
                            },
                            Message::CheckForUpdates,
                        ),
                        secondary_button(tokens, "打开 AI 引导目录", false, Message::OpenAiFolder,),
                        secondary_button(
                            tokens,
                            "复制 AI 上手上下文",
                            false,
                            Message::CopyAiContext,
                        ),
                        secondary_button(
                            tokens,
                            "打开 GitHub 仓库",
                            false,
                            Message::OpenPublicUrl(format!("https://github.com/{GITHUB_REPO}")),
                        ),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                    grouped_well(tokens, update_detail),
                ]
                .spacing(10)
                .into(),
            ),
        ]
        .spacing(14)
        .into()
    }
}

fn preview_target(state: NotchState, p: &xz_core::PersonalizationConfig) -> (f32, f32, f32) {
    match state {
        NotchState::Dormant => (
            p.dormant_height,
            (p.ear_radius * 0.55).clamp(5.0, 14.0),
            p.dormant_height,
        ),
        NotchState::HoverPeek => (
            p.hover_height,
            (p.ear_radius * 0.85).clamp(8.0, 20.0),
            (p.hover_height * 0.48).clamp(14.0, 22.0),
        ),
        NotchState::ExpandedPanel => (p.expanded_height, p.ear_radius, p.bottom_radius),
    }
}

fn fps_preset_index(mode: FpsMode) -> usize {
    match mode {
        FpsMode::Auto => 0,
        FpsMode::Manual(fps) => MANUAL_FPS_PRESETS
            .iter()
            .position(|&p| p == fps)
            .map_or(0, |i| i + 1),
    }
}

fn font_scale_index(scale: f32) -> usize {
    if scale >= 1.16 {
        2
    } else if scale >= 1.05 {
        1
    } else {
        0
    }
}

fn gpu_pref_label(pref: GpuPreference, adapters: &[GpuAdapterInfo]) -> String {
    match pref {
        GpuPreference::Auto => "系统自动".to_string(),
        GpuPreference::LowPower => "优先核显（省电）".to_string(),
        GpuPreference::HighPerformance => "优先独显（高性能）".to_string(),
        GpuPreference::AdapterLuid(luid) => adapters
            .iter()
            .find(|a| a.luid == luid)
            .map(|a| a.name.clone())
            .unwrap_or_else(|| format!("指定显卡 ({luid:#x})")),
    }
}

fn peek_module_label(kind: PeekModuleKind) -> &'static str {
    match kind {
        PeekModuleKind::MiniMedia => "迷你媒体",
        PeekModuleKind::Waveform => "频谱波形",
        PeekModuleKind::Microphone => "麦克风",
        PeekModuleKind::Battery => "电量环",
        PeekModuleKind::Cpu => "CPU 负载与主频",
        PeekModuleKind::Gpu => "GPU 负载与显存",
        PeekModuleKind::Memory => "内存占用",
        PeekModuleKind::Network => "网速 ↑↓",
        PeekModuleKind::DiskIo => "磁盘读写 R/W",
        PeekModuleKind::Clock => "数字时钟",
        PeekModuleKind::PluginRings => "插件微环",
        PeekModuleKind::Pomodoro => "番茄钟计时",
        PeekModuleKind::BluetoothBattery => "蓝牙电量",
        PeekModuleKind::Privacy => "麦/摄隐私点",
    }
}

fn theme_mode_label(mode: ThemeMode) -> &'static str {
    match mode {
        ThemeMode::Auto => "岛体：自动亮度滞回",
        ThemeMode::PureBlack => "岛体：纯黑物理刘海",
        ThemeMode::PureBlackGlass => "岛体：暗夜纯黑毛玻璃",
        ThemeMode::Dark => "岛体：深色毛玻璃",
        ThemeMode::Light => "岛体：浅色毛玻璃",
        ThemeMode::LiquidGlass => "岛体：iOS 27 液态玻璃",
    }
}

fn load_window_icon() -> Option<iced::window::Icon> {
    let rgba = image::load_from_memory(APP_ICON_PNG).ok()?.into_rgba8();
    let (w, h) = rgba.dimensions();
    iced::window::icon::from_rgba(rgba.into_raw(), w, h).ok()
}

fn settings_style_index(theme: SettingsUiTheme) -> f32 {
    match theme {
        SettingsUiTheme::ObsidianGlass => 0.0,
        SettingsUiTheme::FluentMica => 1.0,
        SettingsUiTheme::LiquidGlass => 2.0,
        SettingsUiTheme::FrostedSplit => 3.0,
        SettingsUiTheme::PureBlack => 4.0,
    }
}

fn font_preset_index(preset: FontPreset) -> f32 {
    match preset {
        FontPreset::ModernMix => 0.0,
        FontPreset::NotoSans => 1.0,
        FontPreset::SystemClassic => 2.0,
        FontPreset::Custom => 3.0,
    }
}

fn resolve_settings_font(preset: FontPreset, custom: &str) -> &'static str {
    let custom = custom.trim();
    match preset {
        FontPreset::Custom if !custom.is_empty() => Box::leak(custom.to_owned().into_boxed_str()),
        FontPreset::NotoSans if std::path::Path::new(r"C:\Windows\Fonts\Deng.ttf").is_file() => {
            "DengXian"
        }
        // iced 0.13 / cosmic-text 对部分 CFF2 可变中文字体存在字形缺位，设置中心稳妥使用等线 / 微软雅黑防方框；
        // 主岛 DirectWrite 仍完整启用 Segoe UI Variable Text + Noto Sans SC + Cascadia Mono 原生混排。
        _ => "Microsoft YaHei UI",
    }
}

fn liquid_tone_index(tone: LiquidGlassTone) -> f32 {
    match tone {
        LiquidGlassTone::Dark => 0.0,
        LiquidGlassTone::Light => 1.0,
    }
}

fn island_style_index(style: IslandStyle) -> f32 {
    match style {
        IslandStyle::Notch => 0.0,
        IslandStyle::Capsule => 1.0,
    }
}

fn media_fx_index(effect: MediaVisualEffect) -> f32 {
    match effect {
        MediaVisualEffect::AlbumContour => 0.0,
        MediaVisualEffect::AuroraWave => 1.0,
        MediaVisualEffect::SpectrumBars => 2.0,
        MediaVisualEffect::PulseRings => 3.0,
        MediaVisualEffect::SilkRibbon => 4.0,
        MediaVisualEffect::Minimal => 5.0,
    }
}

pub fn run_settings_window() -> Result<(), String> {
    let config = load_config();
    if std::env::var_os("ICED_BACKEND").is_none() {
        let backend = match config.performance.settings_renderer {
            SettingsRendererMode::AutoGpu => "wgpu",
            SettingsRendererMode::SoftwareLight => "tiny-skia",
        };
        std::env::set_var("ICED_BACKEND", backend);
    }
    if config.performance.settings_renderer == SettingsRendererMode::AutoGpu
        && std::env::var_os("WGPU_POWER_PREFERENCE").is_none()
    {
        let pref = match config.performance.gpu_preference {
            GpuPreference::LowPower => Some("low"),
            GpuPreference::HighPerformance => Some("high"),
            GpuPreference::AdapterLuid(luid) => enumerate_gpu_adapters()
                .into_iter()
                .find(|a| a.luid == luid)
                .map(|a| if a.is_integrated { "low" } else { "high" }),
            GpuPreference::Auto => None,
        };
        if let Some(val) = pref {
            std::env::set_var("WGPU_POWER_PREFERENCE", val);
        }
    }

    let transparent_backdrop = config.performance.settings_renderer
        == SettingsRendererMode::AutoGpu
        && std::env::var("ICED_BACKEND").ok().as_deref() != Some("tiny-skia");

    let default_font = resolve_settings_font(
        config.personalization.font_preset,
        &config.personalization.custom_font_family,
    );

    iced::application(SETTINGS_TITLE, SettingsApp::update, SettingsApp::view)
        .theme(|_| ThemeTokens::iced_theme())
        .style(|app: &SettingsApp, _| {
            let tokens = app.tokens();
            iced::application::Appearance {
                background_color: if app.transparent_backdrop {
                    Color::TRANSPARENT
                } else {
                    tokens.canvas_bg
                },
                text_color: tokens.text_primary,
            }
        })
        .subscription(SettingsApp::subscription)
        .window(iced::window::Settings {
            size: iced::Size::new(1080.0, 720.0),
            min_size: Some(iced::Size::new(860.0, 600.0)),
            decorations: false,
            transparent: transparent_backdrop,
            icon: load_window_icon(),
            ..Default::default()
        })
        .default_font(Font::with_name(default_font))
        .run_with(move || SettingsApp::boot(config, transparent_backdrop))
        .map_err(|e| format!("Iced settings window failed: {e}"))
}
