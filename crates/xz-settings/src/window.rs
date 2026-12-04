use iced::{
    border, mouse,
    widget::{
        button, canvas, checkbox, column, container, horizontal_space, row, scrollable, slider,
        text, vertical_space, Canvas,
    },
    Alignment, Background, Border, Color, Element, Font, Length, Padding, Point, Rectangle, Size,
    Task, Theme,
};
use xz_bridges::{
    clipboard::write_clipboard_text,
    environment::{broadcast_reload_config, get_autostart, set_autostart},
};
use xz_core::{
    config_path, load_config, plugins_dir, save_config, AppConfig, FpsMode, MonitorStrategy,
    NotchState, PluginCardSnapshot, ThemeMode, MANUAL_FPS_PRESETS,
};
use xz_plugins::{load_external_plugins, render_agent_prompt, AgentPromptKind};

const APP_ICON_PNG: &[u8] = include_bytes!("../../../assets/icons/128x128.png");
const KAPPA: f32 = 0.552_284_8;

#[derive(Clone, Copy)]
struct SettingsPalette {
    is_light: bool,
    bg_canvas: Color,
    bg_sidebar: Color,
    bg_card: Color,
    bg_control: Color,
    bg_control_hover: Color,
    border: Color,
    border_strong: Color,
    ink_primary: Color,
    ink_secondary: Color,
    ink_muted: Color,
    accent: Color,
    accent_soft: Color,
    success: Color,
    danger: Color,
}

impl SettingsPalette {
    fn for_theme(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::PureBlack | ThemeMode::PureBlackGlass => Self {
                is_light: false,
                bg_canvas: Color::from_rgb8(5, 6, 8),
                bg_sidebar: Color::from_rgb8(10, 11, 15),
                bg_card: Color::from_rgb8(16, 18, 24),
                bg_control: Color::from_rgb8(24, 27, 36),
                bg_control_hover: Color::from_rgb8(33, 38, 50),
                border: Color::from_rgba(1.0, 1.0, 1.0, 0.09),
                border_strong: Color::from_rgba(0.231, 0.510, 0.965, 0.65),
                ink_primary: Color::from_rgb8(244, 246, 250),
                ink_secondary: Color::from_rgb8(152, 162, 179),
                ink_muted: Color::from_rgb8(102, 112, 133),
                accent: Color::from_rgb8(59, 130, 246),
                accent_soft: Color::from_rgba(0.231, 0.510, 0.965, 0.20),
                success: Color::from_rgb8(34, 197, 94),
                danger: Color::from_rgb8(239, 68, 68),
            },
            ThemeMode::Dark | ThemeMode::Auto => Self {
                is_light: false,
                bg_canvas: Color::from_rgb8(11, 13, 18),
                bg_sidebar: Color::from_rgb8(16, 19, 26),
                bg_card: Color::from_rgb8(21, 25, 35),
                bg_control: Color::from_rgb8(30, 36, 51),
                bg_control_hover: Color::from_rgb8(40, 48, 68),
                border: Color::from_rgba(1.0, 1.0, 1.0, 0.10),
                border_strong: Color::from_rgba(0.231, 0.510, 0.965, 0.65),
                ink_primary: Color::from_rgb8(244, 246, 250),
                ink_secondary: Color::from_rgb8(154, 163, 181),
                ink_muted: Color::from_rgb8(108, 118, 137),
                accent: Color::from_rgb8(59, 130, 246),
                accent_soft: Color::from_rgba(0.231, 0.510, 0.965, 0.18),
                success: Color::from_rgb8(34, 197, 94),
                danger: Color::from_rgb8(239, 68, 68),
            },
            ThemeMode::Light => Self {
                is_light: true,
                bg_canvas: Color::from_rgb8(242, 244, 248),
                bg_sidebar: Color::from_rgb8(233, 237, 244),
                bg_card: Color::from_rgb8(255, 255, 255),
                bg_control: Color::from_rgb8(240, 243, 248),
                bg_control_hover: Color::from_rgb8(226, 232, 242),
                border: Color::from_rgba(0.059, 0.090, 0.165, 0.10),
                border_strong: Color::from_rgba(0.184, 0.435, 0.878, 0.65),
                ink_primary: Color::from_rgb8(16, 18, 24),
                ink_secondary: Color::from_rgb8(75, 85, 101),
                ink_muted: Color::from_rgb8(114, 123, 142),
                accent: Color::from_rgb8(47, 111, 224),
                accent_soft: Color::from_rgba(0.184, 0.435, 0.878, 0.14),
                success: Color::from_rgb8(8, 135, 90),
                danger: Color::from_rgb8(212, 44, 37),
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingsTab {
    General,
    Personalization,
    Performance,
    Plugins,
    Display,
    About,
}

impl SettingsTab {
    const ALL: [Self; 6] = [
        Self::General,
        Self::Personalization,
        Self::Performance,
        Self::Plugins,
        Self::Display,
        Self::About,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::General => "常规",
            Self::Personalization => "个性化",
            Self::Performance => "性能与帧率",
            Self::Plugins => "插件中心",
            Self::Display => "多屏与防打扰",
            Self::About => "关于",
        }
    }

    fn tag(self) -> &'static str {
        match self {
            Self::General => "01",
            Self::Personalization => "02",
            Self::Performance => "03",
            Self::Plugins => "04",
            Self::Display => "05",
            Self::About => "06",
        }
    }
}

#[derive(Clone, Debug)]
pub enum Message {
    SelectTab(SettingsTab),
    SetPreviewState(NotchState),
    // General
    ToggleAutostart(bool),
    ToggleIslandVisible(bool),
    // Personalization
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
    SetThemeMode(ThemeMode),
    ToggleLiquidMotion(bool),
    ToggleWheelCycle(bool),
    TogglePeekOnActivity(bool),
    ResetPersonalization,
    // Performance & FPS
    SetFpsMode(FpsMode),
    ToggleZeroFpsSleep(bool),
    ToggleBatteryThrottle(bool),
    ToggleFullscreenPause(bool),
    TogglePerfOverlay(bool),
    // Plugins & AI Studio
    TogglePlugin(String),
    ReloadPlugins,
    OpenPluginsFolder,
    SelectPromptKind(AgentPromptKind),
    CopyAgentPrompt,
    // Display & Anti-disturb
    SetMonitorStrategy(MonitorStrategy),
    ToggleHideFullscreen(bool),
    ToggleClickThrough(bool),
}

struct PreviewStage {
    theme_mode: ThemeMode,
    preview_state: NotchState,
    island_width: f32,
    dormant_height: f32,
    hover_height: f32,
    expanded_height: f32,
    ear_radius: f32,
    bottom_radius: f32,
    glass_opacity: f32,
    blur_downscale: u32,
}

impl canvas::Program<Message> for PreviewStage {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &iced::Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let w = bounds.width;
        let h = bounds.height;

        // Subtle simulated desktop wallpaper horizon (slate/cobalt tones, never purple)
        let sky_color = match self.theme_mode {
            ThemeMode::Light => Color::from_rgb8(204, 217, 236),
            _ => Color::from_rgb8(24, 34, 52),
        };
        let ground_color = match self.theme_mode {
            ThemeMode::Light => Color::from_rgb8(226, 232, 242),
            _ => Color::from_rgb8(34, 49, 72),
        };
        let accent_bar = match self.theme_mode {
            ThemeMode::Light => Color::from_rgba(0.184, 0.435, 0.878, 0.28),
            _ => Color::from_rgba(0.231, 0.510, 0.965, 0.28),
        };

        frame.fill_rectangle(Point::ORIGIN, Size::new(w, h), sky_color);
        frame.fill_rectangle(
            Point::new(0.0, h * 0.48),
            Size::new(w, h * 0.52),
            ground_color,
        );
        // Backdrop depth bands so PureBlack vs PureBlackGlass vs Dark/Light blur difference is obvious
        frame.fill_rectangle(
            Point::new(w * 0.14, 18.0),
            Size::new(w * 0.30, h - 42.0),
            accent_bar,
        );
        frame.fill_rectangle(
            Point::new(w * 0.52, 10.0),
            Size::new(w * 0.28, h - 34.0),
            Color::from_rgba(
                1.0,
                1.0,
                1.0,
                if self.theme_mode == ThemeMode::Light {
                    0.38
                } else {
                    0.08
                },
            ),
        );

        let (logical_h, target_ear, target_bottom) = match self.preview_state {
            NotchState::Dormant => (
                self.dormant_height,
                (self.ear_radius * 0.55).clamp(5.0, 14.0),
                self.dormant_height,
            ),
            NotchState::HoverPeek => (
                self.hover_height,
                (self.ear_radius * 0.85).clamp(8.0, 20.0),
                (self.hover_height * 0.48).clamp(14.0, 22.0),
            ),
            NotchState::ExpandedPanel => {
                (self.expanded_height, self.ear_radius, self.bottom_radius)
            }
        };

        // Scale proportionally inside preview stage while preserving true aspect ratios
        let scale = ((w - 84.0) / self.island_width.max(360.0))
            .min((h - 46.0) / self.expanded_height.max(240.0))
            .clamp(0.32, 0.72);

        let nw = self.island_width * scale;
        let nh = (logical_h * scale).max(4.5);
        let ear = (target_ear * scale).max(4.0);
        let corner = (target_bottom * scale).min(nw / 2.0);
        let squash = (nh / (ear + corner).max(1.0)).min(1.0);
        let eh = ear * squash;
        let ch = corner * squash;

        let cx = w / 2.0;
        let l = cx - nw / 2.0;
        let r = cx + nw / 2.0;
        let b = nh;

        // Same Wisland y = -1.5 top extension as xz-render so top edge has zero seam
        let fill_path = canvas::Path::new(|builder| {
            builder.move_to(Point::new(l - ear, -1.5));
            builder.line_to(Point::new(r + ear, -1.5));
            builder.line_to(Point::new(r + ear, 0.0));
            builder.bezier_curve_to(
                Point::new(r + ear * (1.0 - KAPPA), 0.0),
                Point::new(r, eh * (1.0 - KAPPA)),
                Point::new(r, eh),
            );
            builder.line_to(Point::new(r, b - ch));
            builder.bezier_curve_to(
                Point::new(r, b - ch * (1.0 - KAPPA)),
                Point::new(r - corner * (1.0 - KAPPA), b),
                Point::new(r - corner, b),
            );
            builder.line_to(Point::new(l + corner, b));
            builder.bezier_curve_to(
                Point::new(l + corner * (1.0 - KAPPA), b),
                Point::new(l, b - ch * (1.0 - KAPPA)),
                Point::new(l, b - ch),
            );
            builder.line_to(Point::new(l, eh));
            builder.bezier_curve_to(
                Point::new(l, eh * (1.0 - KAPPA)),
                Point::new(l - ear * (1.0 - KAPPA), 0.0),
                Point::new(l - ear, 0.0),
            );
            builder.close();
        });

        let open_rim_path = canvas::Path::new(|builder| {
            builder.move_to(Point::new(r + ear, 0.0));
            builder.bezier_curve_to(
                Point::new(r + ear * (1.0 - KAPPA), 0.0),
                Point::new(r, eh * (1.0 - KAPPA)),
                Point::new(r, eh),
            );
            builder.line_to(Point::new(r, b - ch));
            builder.bezier_curve_to(
                Point::new(r, b - ch * (1.0 - KAPPA)),
                Point::new(r - corner * (1.0 - KAPPA), b),
                Point::new(r - corner, b),
            );
            builder.line_to(Point::new(l + corner, b));
            builder.bezier_curve_to(
                Point::new(l + corner * (1.0 - KAPPA), b),
                Point::new(l, b - ch * (1.0 - KAPPA)),
                Point::new(l, b - ch),
            );
            builder.line_to(Point::new(l, eh));
            builder.bezier_curve_to(
                Point::new(l, eh * (1.0 - KAPPA)),
                Point::new(l - ear * (1.0 - KAPPA), 0.0),
                Point::new(l - ear, 0.0),
            );
        });

        // Simulated frosted backdrop inside notch when blur-enabled theme is chosen
        let blur_active = self.theme_mode != ThemeMode::PureBlack;
        if blur_active {
            let frosted_tint = match self.theme_mode {
                ThemeMode::Light => Color::from_rgba(0.88, 0.92, 0.97, 0.45),
                _ => Color::from_rgba(
                    0.26,
                    0.37,
                    0.56,
                    (0.32 * (self.blur_downscale as f32 / 12.0).clamp(0.6, 1.3)).min(0.45),
                ),
            };
            frame.fill(&fill_path, frosted_tint);
        }

        let fill_color = match self.theme_mode {
            ThemeMode::PureBlack => Color::BLACK,
            ThemeMode::PureBlackGlass => Color::from_rgba(0.0, 0.0, 0.0, self.glass_opacity),
            ThemeMode::Dark | ThemeMode::Auto => Color::from_rgba8(28, 28, 34, self.glass_opacity),
            ThemeMode::Light => Color::from_rgba8(238, 240, 245, self.glass_opacity.max(0.76)),
        };
        frame.fill(&fill_path, fill_color);

        let rim_color = match self.theme_mode {
            ThemeMode::PureBlack => Color::from_rgba(1.0, 1.0, 1.0, 0.08),
            ThemeMode::PureBlackGlass | ThemeMode::Dark | ThemeMode::Auto => {
                Color::from_rgba(1.0, 1.0, 1.0, 0.22)
            }
            ThemeMode::Light => Color::from_rgba(0.06, 0.09, 0.16, 0.18),
        };
        frame.stroke(
            &open_rim_path,
            canvas::Stroke::default()
                .with_color(rim_color)
                .with_width(1.2),
        );

        // Preview mock internals proportional to current state
        let ink = if self.theme_mode == ThemeMode::Light {
            Color::from_rgb8(16, 18, 24)
        } else {
            Color::from_rgb8(244, 246, 250)
        };
        let well = if self.theme_mode == ThemeMode::Light {
            Color::from_rgba(1.0, 1.0, 1.0, 0.62)
        } else {
            Color::from_rgba(1.0, 1.0, 1.0, 0.11)
        };
        let cobalt = Color::from_rgb8(59, 130, 246);

        match self.preview_state {
            NotchState::Dormant => {
                let bar_w = (nw * 0.14).clamp(24.0, 56.0);
                frame.fill_rectangle(
                    Point::new(cx - bar_w / 2.0, (nh - 2.0).max(1.5) * 0.5),
                    Size::new(bar_w, 2.0),
                    cobalt,
                );
            }
            NotchState::HoverPeek => {
                let cover = (nh - 10.0).max(12.0);
                frame.fill_rectangle(
                    Point::new(l + 10.0, (nh - cover) / 2.0),
                    Size::new(cover, cover),
                    cobalt,
                );
                frame.fill_rectangle(
                    Point::new(l + 18.0 + cover, nh * 0.38),
                    Size::new(nw * 0.42, (nh * 0.24).max(4.0)),
                    Color::from_rgba(ink.r, ink.g, ink.b, 0.78),
                );
                for i in 0..6 {
                    let bh = [0.35, 0.62, 0.48, 0.70, 0.42, 0.55][i] * nh * 0.75;
                    frame.fill_rectangle(
                        Point::new(r - 48.0 + i as f32 * 4.5, (nh - bh) / 2.0),
                        Size::new(2.2, bh),
                        cobalt,
                    );
                }
            }
            NotchState::ExpandedPanel => {
                // Top nav pill bar
                frame.fill_rectangle(
                    Point::new(l + 14.0, 8.0),
                    Size::new(42.0, 14.0),
                    Color::from_rgba(cobalt.r, cobalt.g, cobalt.b, 0.28),
                );
                for i in 1..5 {
                    frame.fill_rectangle(
                        Point::new(l + 64.0 + (i - 1) as f32 * 26.0, 10.0),
                        Size::new(16.0, 10.0),
                        well,
                    );
                }
                // 3-column Home preview cards
                let body_y = 30.0;
                let col_h = (b - body_y - 26.0).max(24.0);
                let inner_w = nw - 28.0;
                let col_w = (inner_w - 16.0) / 3.0;
                for c in 0..3 {
                    let x = l + 14.0 + c as f32 * (col_w + 8.0);
                    frame.fill_rectangle(Point::new(x, body_y), Size::new(col_w, col_h), well);
                }
                // Bottom plugin strip
                frame.fill_rectangle(
                    Point::new(l + 14.0, b - 18.0),
                    Size::new(inner_w, 10.0),
                    well,
                );
            }
        }

        vec![frame.into_geometry()]
    }
}

struct SettingsApp {
    active_tab: SettingsTab,
    preview_state: NotchState,
    config: AppConfig,
    autostart: bool,
    plugins: Vec<PluginCardSnapshot>,
    prompt_kind: AgentPromptKind,
    status_banner: Option<(String, bool)>,
    memory_mb: f32,
}

impl SettingsApp {
    fn boot() -> (Self, Task<Message>) {
        let config = load_config();
        let plugins = load_external_plugins(&config.plugins);
        let autostart = get_autostart();
        let memory_mb = xz_bridges::system::current_process_memory_mb();
        (
            Self {
                active_tab: SettingsTab::Personalization,
                preview_state: NotchState::HoverPeek,
                config,
                autostart,
                plugins,
                prompt_kind: AgentPromptKind::TomlCard,
                status_banner: None,
                memory_mb,
            },
            Task::none(),
        )
    }

    fn palette(&self) -> SettingsPalette {
        SettingsPalette::for_theme(self.config.personalization.theme_mode)
    }

    fn iced_theme(&self) -> Theme {
        if self.config.personalization.theme_mode == ThemeMode::Light {
            Theme::Light
        } else {
            Theme::Dark
        }
    }

    fn persist_and_broadcast(&mut self) {
        self.config.sanitize();
        if let Err(err) = save_config(&self.config) {
            self.status_banner = Some((format!("保存失败: {err}"), false));
            return;
        }
        broadcast_reload_config();
    }

    fn update(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::SelectTab(tab) => {
                self.active_tab = tab;
                self.memory_mb = xz_bridges::system::current_process_memory_mb();
            }
            Message::SetPreviewState(state) => {
                self.preview_state = state;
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
            Message::SetThemeMode(mode) => {
                self.config.personalization.theme_mode = mode;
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
            Message::ResetPersonalization => {
                self.config.personalization = Default::default();
                self.persist_and_broadcast();
                self.status_banner = Some(("已恢复 560 px 等宽三态默认参数".into(), true));
            }
            Message::SetFpsMode(mode) => {
                self.config.performance.fps_mode = mode;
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
            Message::OpenPluginsFolder => {
                let dir = xz_plugins::ensure_plugins_dir();
                let _ = std::process::Command::new("explorer.exe").arg(dir).spawn();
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
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Message> {
        let pal = self.palette();
        let sidebar = self.view_sidebar(pal);
        let content = self.view_content(pal);

        container(
            row![sidebar, content]
                .spacing(0)
                .height(Length::Fill)
                .width(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(pal.bg_canvas)),
            text_color: Some(pal.ink_primary),
            ..Default::default()
        })
        .into()
    }

    fn view_sidebar(&self, pal: SettingsPalette) -> Element<'_, Message> {
        let header = column![
            row![
                container(vertical_space().height(0))
                    .width(Length::Fixed(18.0))
                    .height(Length::Fixed(6.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(pal.accent)),
                        border: Border {
                            radius: border::radius(999),
                            ..Default::default()
                        },
                        ..Default::default()
                    }),
                text("XzIsland Native").size(16).color(pal.ink_primary),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            text("v2.1 · Pure Rust & DirectComposition")
                .size(11)
                .color(pal.ink_muted),
        ]
        .spacing(4);

        let mut nav = column![].spacing(5);
        for tab in SettingsTab::ALL {
            let active = self.active_tab == tab;
            let hover_bg = if pal.is_light {
                Color::from_rgba(0.0, 0.0, 0.0, 0.05)
            } else {
                Color::from_rgba(1.0, 1.0, 1.0, 0.05)
            };
            let btn = button(
                row![
                    text(tab.tag())
                        .size(11)
                        .color(if active { pal.accent } else { pal.ink_muted }),
                    text(tab.title()).size(13.5),
                ]
                .spacing(10)
                .align_y(Alignment::Center)
                .padding([1, 4]),
            )
            .width(Length::Fill)
            .padding([9, 12])
            .style(move |_, status| button::Style {
                background: Some(Background::Color(if active {
                    pal.accent_soft
                } else if matches!(status, button::Status::Hovered) {
                    hover_bg
                } else {
                    Color::TRANSPARENT
                })),
                text_color: if active {
                    pal.ink_primary
                } else {
                    pal.ink_secondary
                },
                border: Border {
                    color: if active {
                        pal.border_strong
                    } else {
                        Color::TRANSPARENT
                    },
                    width: 1.0,
                    radius: border::radius(10),
                },
                ..Default::default()
            })
            .on_press(Message::SelectTab(tab));

            nav = nav.push(btn);
        }

        let fps_label = match self.config.performance.fps_mode {
            FpsMode::Auto => "自动调频 · 0–240Hz".to_string(),
            FpsMode::Manual(fps) => format!("锁定上限 · {fps} FPS"),
        };

        let footer = glass_card(
            pal,
            column![
                row![
                    container(vertical_space().height(0))
                        .width(Length::Fixed(7.0))
                        .height(Length::Fixed(7.0))
                        .style(move |_| container::Style {
                            background: Some(Background::Color(pal.success)),
                            border: Border {
                                radius: border::radius(999),
                                ..Default::default()
                            },
                            ..Default::default()
                        }),
                    text(format!("设置进程 {:.1} MB", self.memory_mb))
                        .size(11.5)
                        .color(pal.ink_primary),
                ]
                .spacing(7)
                .align_y(Alignment::Center),
                text(fps_label).size(11).color(pal.ink_muted),
                text(theme_mode_label(self.config.personalization.theme_mode))
                    .size(11)
                    .color(pal.accent),
            ]
            .spacing(4)
            .into(),
        );

        container(
            column![
                header,
                vertical_space().height(18),
                nav,
                vertical_space(),
                footer
            ]
            .width(Length::Fixed(228.0))
            .height(Length::Fill)
            .padding(18),
        )
        .style(move |_| container::Style {
            background: Some(Background::Color(pal.bg_sidebar)),
            border: Border {
                color: pal.border,
                width: 1.0,
                radius: border::radius(0),
            },
            ..Default::default()
        })
        .into()
    }

    fn view_content(&self, pal: SettingsPalette) -> Element<'_, Message> {
        let banner: Element<'_, Message> = if let Some((msg, ok)) = &self.status_banner {
            container(text(msg.clone()).size(12.5).color(if *ok {
                pal.success
            } else {
                pal.danger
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
                    color: pal.border,
                    width: 1.0,
                    radius: border::radius(10),
                },
                ..Default::default()
            })
            .into()
        } else {
            vertical_space().height(0).into()
        };

        let body: Element<'_, Message> = match self.active_tab {
            SettingsTab::General => self.view_general(pal),
            SettingsTab::Personalization => self.view_personalization(pal),
            SettingsTab::Performance => self.view_performance(pal),
            SettingsTab::Plugins => self.view_plugins(pal),
            SettingsTab::Display => self.view_display(pal),
            SettingsTab::About => self.view_about(pal),
        };

        scrollable(
            column![banner, body]
                .spacing(16)
                .padding(Padding::from([24, 28]))
                .width(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    fn view_general(&self, pal: SettingsPalette) -> Element<'_, Message> {
        column![
            section_heading(
                pal,
                "常规设置",
                "管理开机行为、顶边常驻显示与低功耗独立设置进程策略"
            ),
            glass_card(
                pal,
                column![
                    checkbox("Windows 开机自动启动（托盘静默常驻）", self.autostart)
                        .on_toggle(Message::ToggleAutostart)
                        .text_size(13.5),
                    checkbox(
                        "在屏幕中央顶部显示灵动岛",
                        self.config.general.island_visible
                    )
                    .on_toggle(Message::ToggleIslandVisible)
                    .text_size(13.5),
                ]
                .spacing(12)
                .into(),
            ),
            glass_card(
                pal,
                column![
                    text("内存生命周期策略").size(14).color(pal.ink_primary),
                    text("主灵动岛运行于独立 Win32 + DirectComposition 通道；本设置中心按需子进程启动，关闭窗口即刻释放全部 UI 与 wgpu 显存。")
                        .size(12.5)
                        .color(pal.ink_secondary),
                ]
                .spacing(6)
                .into(),
            ),
        ]
        .spacing(14)
        .into()
    }

    fn view_personalization(&self, pal: SettingsPalette) -> Element<'_, Message> {
        let p = &self.config.personalization;
        let preview = PreviewStage {
            theme_mode: p.theme_mode,
            preview_state: self.preview_state,
            island_width: p.island_width,
            dormant_height: p.dormant_height,
            hover_height: p.hover_height,
            expanded_height: p.expanded_height,
            ear_radius: p.ear_radius,
            bottom_radius: p.bottom_radius,
            glass_opacity: p.glass_opacity,
            blur_downscale: p.blur_downscale,
        };

        let preview_height = match self.preview_state {
            NotchState::Dormant => p.dormant_height,
            NotchState::HoverPeek => p.hover_height,
            NotchState::ExpandedPanel => p.expanded_height,
        };

        let preview_card = container(
            column![
                Canvas::new(preview)
                    .width(Length::Fill)
                    .height(Length::Fixed(186.0)),
                container(
                    row![
                        pill_button(
                            pal,
                            "待机细边",
                            self.preview_state == NotchState::Dormant,
                            Message::SetPreviewState(NotchState::Dormant),
                        ),
                        pill_button(
                            pal,
                            "悬停胶囊",
                            self.preview_state == NotchState::HoverPeek,
                            Message::SetPreviewState(NotchState::HoverPeek),
                        ),
                        pill_button(
                            pal,
                            "展开大窗",
                            self.preview_state == NotchState::ExpandedPanel,
                            Message::SetPreviewState(NotchState::ExpandedPanel),
                        ),
                        horizontal_space(),
                        text(format!(
                            "{:.0} × {:.0} px · 等宽纯纵向弹出",
                            p.island_width, preview_height
                        ))
                        .size(11.5)
                        .color(pal.ink_secondary),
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
            background: Some(Background::Color(pal.bg_card)),
            border: Border {
                color: pal.border,
                width: 1.0,
                radius: border::radius(14),
            },
            ..Default::default()
        });

        let theme_cards = row![
            theme_swatch_card(
                pal,
                "自动适应",
                "3s 亮度滞回",
                Color::from_rgb8(34, 42, 60),
                p.theme_mode == ThemeMode::Auto,
                Message::SetThemeMode(ThemeMode::Auto),
            ),
            theme_swatch_card(
                pal,
                "纯黑物理刘海",
                "#000000 无模糊",
                Color::BLACK,
                p.theme_mode == ThemeMode::PureBlack,
                Message::SetThemeMode(ThemeMode::PureBlack),
            ),
            theme_swatch_card(
                pal,
                "暗夜纯黑毛玻璃",
                "#000000 + 模糊",
                Color::from_rgb8(10, 12, 16),
                p.theme_mode == ThemeMode::PureBlackGlass,
                Message::SetThemeMode(ThemeMode::PureBlackGlass),
            ),
            theme_swatch_card(
                pal,
                "深色毛玻璃",
                "Wisland Dark",
                Color::from_rgb8(28, 28, 34),
                p.theme_mode == ThemeMode::Dark,
                Message::SetThemeMode(ThemeMode::Dark),
            ),
            theme_swatch_card(
                pal,
                "浅色毛玻璃",
                "Wisland Light",
                Color::from_rgb8(238, 240, 245),
                p.theme_mode == ThemeMode::Light,
                Message::SetThemeMode(ThemeMode::Light),
            ),
        ]
        .spacing(10)
        .width(Length::Fill);

        column![
            row![
                section_heading(
                    pal,
                    "个性化与外观",
                    "实时调节灵动岛材质、三态等宽几何与 240Hz 纵向果冻动效"
                ),
                horizontal_space(),
                pill_button(pal, "恢复默认", false, Message::ResetPersonalization),
            ]
            .align_y(Alignment::Center),
            preview_card,
            glass_card(
                pal,
                column![
                    text("主题与毛玻璃材质").size(14).color(pal.ink_primary),
                    theme_cards,
                    row![
                        slider_row(
                            pal,
                            "毛玻璃不透明度",
                            format!("{:.0}%", p.glass_opacity * 100.0),
                            0.35..=0.98,
                            p.glass_opacity,
                            0.01,
                            Message::GlassOpacityChanged,
                        ),
                        slider_row(
                            pal,
                            "背景降采样模糊强度",
                            format!("{}x", p.blur_downscale),
                            6.0..=20.0,
                            p.blur_downscale as f32,
                            1.0,
                            |v| Message::BlurDownscaleChanged(v.round() as u32),
                        ),
                    ]
                    .spacing(18),
                ]
                .spacing(12)
                .into(),
            ),
            glass_card(
                pal,
                column![
                    text("三态严格同宽与纵向几何 (dp)")
                        .size(14)
                        .color(pal.ink_primary),
                    slider_row(
                        pal,
                        "统一灵动岛宽度（待机 / 悬停 / 展开全程同宽）",
                        format!("{:.0} px", p.island_width),
                        360.0..=760.0,
                        p.island_width,
                        4.0,
                        Message::IslandWidthChanged,
                    ),
                    row![
                        column![
                            slider_row(
                                pal,
                                "微刘海厚度",
                                format!("{:.0} px", p.dormant_height),
                                4.0..=14.0,
                                p.dormant_height,
                                1.0,
                                Message::DormantHeightChanged,
                            ),
                            slider_row(
                                pal,
                                "悬停胶囊高度",
                                format!("{:.0} px", p.hover_height),
                                32.0..=56.0,
                                p.hover_height,
                                1.0,
                                Message::HoverHeightChanged,
                            ),
                            slider_row(
                                pal,
                                "展开大窗高度",
                                format!("{:.0} px", p.expanded_height),
                                240.0..=460.0,
                                p.expanded_height,
                                8.0,
                                Message::ExpandedHeightChanged,
                            ),
                            slider_row(
                                pal,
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
                            slider_row(
                                pal,
                                "底部大圆角",
                                format!("{:.0} px", p.bottom_radius),
                                12.0..=32.0,
                                p.bottom_radius,
                                1.0,
                                Message::CornerRadiusChanged,
                            ),
                            slider_row(
                                pal,
                                "悬停弹出延时",
                                format!("{} ms", p.hover_delay_ms),
                                0.0..=500.0,
                                p.hover_delay_ms as f32,
                                10.0,
                                |v| Message::HoverDelayChanged(v.round() as u32),
                            ),
                            slider_row(
                                pal,
                                "移出收起延时",
                                format!("{} ms", p.collapse_delay_ms),
                                120.0..=1200.0,
                                p.collapse_delay_ms as f32,
                                20.0,
                                |v| Message::CollapseDelayChanged(v.round() as u32),
                            ),
                            column![
                                checkbox("启用 240Hz 果冻弹性与指针微牵引", p.enable_liquid_motion)
                                    .on_toggle(Message::ToggleLiquidMotion)
                                    .text_size(12.5),
                                checkbox("悬停时支持鼠标滚轮切换模块", p.enable_wheel_cycle)
                                    .on_toggle(Message::ToggleWheelCycle)
                                    .text_size(12.5),
                            ]
                            .spacing(8),
                        ]
                        .spacing(10)
                        .width(Length::FillPortion(1)),
                    ]
                    .spacing(18),
                    checkbox(
                        "新音乐播放或通知到达时在微刘海点亮呼吸提示线",
                        p.peek_on_activity
                    )
                    .on_toggle(Message::TogglePeekOnActivity)
                    .text_size(12.5),
                ]
                .spacing(12)
                .into(),
            ),
        ]
        .spacing(14)
        .into()
    }

    fn view_performance(&self, pal: SettingsPalette) -> Element<'_, Message> {
        let perf = &self.config.performance;
        let is_auto = matches!(perf.fps_mode, FpsMode::Auto);

        let mut fps_buttons = row![pill_button(
            pal,
            "智能自适应",
            is_auto,
            Message::SetFpsMode(FpsMode::Auto)
        )]
        .spacing(8);
        for fps in MANUAL_FPS_PRESETS {
            let active = perf.fps_mode == FpsMode::Manual(fps);
            fps_buttons = fps_buttons.push(pill_button(
                pal,
                format!("{fps} FPS"),
                active,
                Message::SetFpsMode(FpsMode::Manual(fps)),
            ));
        }

        column![
            section_heading(
                pal,
                "性能与帧率引擎",
                "支持智能自适应高刷与手动锁定 30–240 FPS，待机静态零功耗 0 FPS 休眠"
            ),
            glass_card(
                pal,
                column![
                    text("渲染帧率策略").size(13.5).color(pal.ink_primary),
                    fps_buttons,
                    text(if is_auto {
                        "当前模式：240Hz 弹簧动效期同步显示器原生高刷，展开静止降频，微刘海待机即刻进入 0 FPS 零 GPU 提交休眠。"
                    } else {
                        "当前模式：活动窗口期间按选定帧率上限驱动 DirectComposition 合成器。"
                    })
                    .size(12)
                    .color(pal.ink_secondary),
                ]
                .spacing(10)
                .into(),
            ),
            glass_card(
                pal,
                column![
                    text("精细省电与监控开关").size(13.5).color(pal.ink_primary),
                    checkbox(
                        "默认微刘海静态时进入 0 FPS 事件阻塞休眠（推荐）",
                        perf.dormant_zero_fps_sleep
                    )
                    .on_toggle(Message::ToggleZeroFpsSleep)
                    .text_size(13),
                    checkbox(
                        "笔记本电池供电时自动限制动画峰值帧率",
                        perf.battery_saver_throttle
                    )
                    .on_toggle(Message::ToggleBatteryThrottle)
                    .text_size(13),
                    checkbox(
                        "全屏游戏或全屏视频时暂停渲染与背景采样",
                        perf.fullscreen_pause
                    )
                    .on_toggle(Message::ToggleFullscreenPause)
                    .text_size(13),
                    checkbox(
                        "在展开面板角标显示实时 FPS / 帧耗时 / 内存微监控",
                        perf.show_perf_overlay
                    )
                    .on_toggle(Message::TogglePerfOverlay)
                    .text_size(13),
                ]
                .spacing(10)
                .into(),
            ),
        ]
        .spacing(14)
        .into()
    }

    fn view_plugins(&self, pal: SettingsPalette) -> Element<'_, Message> {
        let mut plugin_list = column![].spacing(8);
        if self.plugins.is_empty() {
            plugin_list = plugin_list.push(
                container(
                    text("暂未发现外部插件。复制下方任意 AI Agent Prompt 模板，即可生成 TOML 卡片 / MCP 桥接 / WASM 插件到插件目录。")
                        .size(12.5)
                        .color(pal.ink_secondary),
                )
                .padding(14)
                .width(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(Background::Color(pal.bg_control)),
                    border: Border {
                        color: pal.border,
                        width: 1.0,
                        radius: border::radius(12),
                    },
                    ..Default::default()
                }),
            );
        } else {
            for card in &self.plugins {
                let id = card.manifest.id.clone();
                let kind_label = match card.manifest.kind {
                    xz_core::PluginKind::TomlCard => "TOML",
                    xz_core::PluginKind::McpBridge => "MCP",
                    xz_core::PluginKind::Wasm => "WASM",
                };
                plugin_list = plugin_list.push(
                    container(
                        row![
                            column![
                                row![
                                    text(card.manifest.name.clone())
                                        .size(13.5)
                                        .color(pal.ink_primary),
                                    container(text(kind_label).size(10.5).color(pal.accent))
                                        .padding([2, 8])
                                        .style(move |_| container::Style {
                                            background: Some(Background::Color(pal.accent_soft)),
                                            border: Border {
                                                color: Color::TRANSPARENT,
                                                width: 0.0,
                                                radius: border::radius(999),
                                            },
                                            ..Default::default()
                                        }),
                                ]
                                .spacing(8)
                                .align_y(Alignment::Center),
                                text(format!("{} · v{}", card.manifest.id, card.manifest.version))
                                    .size(11.5)
                                    .color(pal.ink_muted),
                            ]
                            .spacing(3),
                            horizontal_space(),
                            pill_button(
                                pal,
                                if card.enabled {
                                    "已启用"
                                } else {
                                    "已停用"
                                },
                                card.enabled,
                                Message::TogglePlugin(id),
                            ),
                        ]
                        .align_y(Alignment::Center),
                    )
                    .padding([10, 14])
                    .width(Length::Fill)
                    .style(move |_| container::Style {
                        background: Some(Background::Color(pal.bg_control)),
                        border: Border {
                            color: pal.border,
                            width: 1.0,
                            radius: border::radius(12),
                        },
                        ..Default::default()
                    }),
                );
            }
        }

        let prompt_text = render_agent_prompt(self.prompt_kind);

        column![
            row![
                section_heading(
                    pal,
                    "插件中心与 AI 扩展工作室",
                    "由宿主 Direct2D 统一渲染声明式液态玻璃卡片，安全隔离且风格一致"
                ),
                horizontal_space(),
                pill_button(pal, "打开插件目录", false, Message::OpenPluginsFolder),
                pill_button(pal, "热重载插件", false, Message::ReloadPlugins),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            glass_card(pal, plugin_list.into()),
            glass_card(
                pal,
                column![
                    row![
                        text("用 AI Agent 快捷生成插件 (Prompt 模板)")
                            .size(14)
                            .color(pal.ink_primary),
                        horizontal_space(),
                        pill_button(
                            pal,
                            "TOML 卡片",
                            self.prompt_kind == AgentPromptKind::TomlCard,
                            Message::SelectPromptKind(AgentPromptKind::TomlCard)
                        ),
                        pill_button(
                            pal,
                            "MCP 工具接入",
                            self.prompt_kind == AgentPromptKind::McpBridge,
                            Message::SelectPromptKind(AgentPromptKind::McpBridge)
                        ),
                        pill_button(
                            pal,
                            "WASM 插件",
                            self.prompt_kind == AgentPromptKind::WasmPlugin,
                            Message::SelectPromptKind(AgentPromptKind::WasmPlugin)
                        ),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                    container(
                        scrollable(text(prompt_text).size(12).color(pal.ink_secondary))
                            .height(Length::Fixed(185.0))
                            .width(Length::Fill),
                    )
                    .padding(12)
                    .width(Length::Fill)
                    .style(move |_| container::Style {
                        background: Some(Background::Color(pal.bg_canvas)),
                        border: Border {
                            color: pal.border,
                            width: 1.0,
                            radius: border::radius(10),
                        },
                        ..Default::default()
                    }),
                    row![
                        text("支持 Antigravity / Codex / Claude Code 等主流 Agent，填好最后一行需求即可直接生成插件。")
                            .size(11.5)
                            .color(pal.ink_muted),
                        horizontal_space(),
                        primary_button(pal, "一键复制给 AI Agent", Message::CopyAgentPrompt),
                    ]
                    .align_y(Alignment::Center),
                ]
                .spacing(10)
                .into(),
            ),
        ]
        .spacing(14)
        .into()
    }

    fn view_display(&self, pal: SettingsPalette) -> Element<'_, Message> {
        let d = &self.config.display;
        column![
            section_heading(
                pal,
                "多屏定位与防打扰",
                "控制灵动岛在多显示器间的停靠位置与全屏退避策略"
            ),
            glass_card(
                pal,
                column![
                    text("显示屏幕策略").size(13.5).color(pal.ink_primary),
                    row![
                        pill_button(
                            pal,
                            "仅主显示器",
                            d.monitor_strategy == MonitorStrategy::Primary,
                            Message::SetMonitorStrategy(MonitorStrategy::Primary),
                        ),
                        pill_button(
                            pal,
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
            glass_card(
                pal,
                column![
                    checkbox(
                        "检测到全屏游戏或全屏视频时自动隐藏灵动岛",
                        d.hide_in_fullscreen
                    )
                    .on_toggle(Message::ToggleHideFullscreen)
                    .text_size(13),
                    checkbox(
                        "凹弧边缘外区域强制启用鼠标穿透（绝不误触网页标签页）",
                        d.click_through_when_dormant
                    )
                    .on_toggle(Message::ToggleClickThrough)
                    .text_size(13),
                ]
                .spacing(10)
                .into(),
            ),
        ]
        .spacing(14)
        .into()
    }

    fn view_about(&self, pal: SettingsPalette) -> Element<'_, Message> {
        column![
            section_heading(
                pal,
                "关于 XzIsland Native",
                "100% 纯 Rust 原生 Windows 灵动岛与插件扩展平台"
            ),
            glass_card(
                pal,
                column![
                    text("架构栈：Win32 + DirectComposition + Direct2D/DirectWrite + Wisland 降采样模糊 + Iced/wgpu")
                        .size(13)
                        .color(pal.ink_primary),
                    text(format!("配置文件路径：{}", config_path().display()))
                        .size(12)
                        .color(pal.ink_secondary),
                    text(format!("外部插件目录：{}", plugins_dir().display()))
                        .size(12)
                        .color(pal.ink_secondary),
                    text(format!(
                        "当前设置窗口进程内存：{:.1} MB（关闭窗口即完全释放）",
                        self.memory_mb
                    ))
                    .size(12)
                    .color(pal.ink_muted),
                ]
                .spacing(8)
                .into(),
            ),
        ]
        .spacing(14)
        .into()
    }
}

fn theme_mode_label(mode: ThemeMode) -> &'static str {
    match mode {
        ThemeMode::Auto => "主题：自动亮度滞回",
        ThemeMode::PureBlack => "主题：纯黑物理刘海",
        ThemeMode::PureBlackGlass => "主题：暗夜纯黑毛玻璃",
        ThemeMode::Dark => "主题：深色毛玻璃",
        ThemeMode::Light => "主题：浅色毛玻璃",
    }
}

fn theme_swatch_card<'a>(
    pal: SettingsPalette,
    title: &'a str,
    subtitle: &'a str,
    swatch_color: Color,
    active: bool,
    on_press: Message,
) -> Element<'a, Message> {
    button(
        column![
            container(vertical_space().height(0))
                .width(Length::Fill)
                .height(Length::Fixed(28.0))
                .style(move |_| container::Style {
                    background: Some(Background::Color(swatch_color)),
                    border: Border {
                        color: pal.border,
                        width: 1.0,
                        radius: border::radius(8),
                    },
                    ..Default::default()
                }),
            text(title).size(12.5).color(pal.ink_primary),
            text(subtitle).size(10.5).color(pal.ink_muted),
        ]
        .spacing(6),
    )
    .width(Length::FillPortion(1))
    .padding(10)
    .style(move |_, status| button::Style {
        background: Some(Background::Color(if active {
            pal.accent_soft
        } else if matches!(status, button::Status::Hovered) {
            pal.bg_control_hover
        } else {
            pal.bg_control
        })),
        text_color: pal.ink_primary,
        border: Border {
            color: if active { pal.accent } else { pal.border },
            width: if active { 1.5 } else { 1.0 },
            radius: border::radius(12),
        },
        ..Default::default()
    })
    .on_press(on_press)
    .into()
}

fn section_heading<'a>(
    pal: SettingsPalette,
    title: &'a str,
    subtitle: &'a str,
) -> Element<'a, Message> {
    column![
        text(title).size(19).color(pal.ink_primary),
        text(subtitle).size(12).color(pal.ink_secondary),
    ]
    .spacing(3)
    .into()
}

fn glass_card<'a>(pal: SettingsPalette, content: Element<'a, Message>) -> Element<'a, Message> {
    container(content)
        .padding(16)
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(pal.bg_card)),
            border: Border {
                color: pal.border,
                width: 1.0,
                radius: border::radius(14),
            },
            ..Default::default()
        })
        .into()
}

fn pill_button<'a>(
    pal: SettingsPalette,
    label: impl Into<String>,
    active: bool,
    on_press: Message,
) -> Element<'a, Message> {
    let text_str: String = label.into();
    button(text(text_str).size(12))
        .padding([6, 12])
        .style(move |_, status| button::Style {
            background: Some(Background::Color(if active {
                pal.accent_soft
            } else if matches!(status, button::Status::Hovered) {
                pal.bg_control_hover
            } else {
                pal.bg_control
            })),
            text_color: if active { pal.accent } else { pal.ink_primary },
            border: Border {
                color: if active {
                    pal.border_strong
                } else {
                    pal.border
                },
                width: 1.0,
                radius: border::radius(999),
            },
            ..Default::default()
        })
        .on_press(on_press)
        .into()
}

fn primary_button<'a>(
    pal: SettingsPalette,
    label: &'a str,
    on_press: Message,
) -> Element<'a, Message> {
    button(text(label).size(12.5))
        .padding([8, 16])
        .style(move |_, status| button::Style {
            background: Some(Background::Color(
                if matches!(status, button::Status::Hovered) {
                    Color::from_rgb(0.30, 0.57, 0.98)
                } else {
                    pal.accent
                },
            )),
            text_color: Color::WHITE,
            border: Border {
                color: Color::from_rgba(1.0, 1.0, 1.0, 0.2),
                width: 1.0,
                radius: border::radius(999),
            },
            ..Default::default()
        })
        .on_press(on_press)
        .into()
}

fn slider_row<'a>(
    pal: SettingsPalette,
    label: &'a str,
    value_label: String,
    range: std::ops::RangeInclusive<f32>,
    value: f32,
    step: f32,
    on_change: impl Fn(f32) -> Message + 'a,
) -> Element<'a, Message> {
    column![
        row![
            text(label).size(12.5).color(pal.ink_secondary),
            horizontal_space(),
            text(value_label).size(12.5).color(pal.ink_primary),
        ],
        slider(range, value, on_change).step(step),
    ]
    .spacing(4)
    .into()
}

fn load_window_icon() -> Option<iced::window::Icon> {
    let rgba = image::load_from_memory(APP_ICON_PNG).ok()?.into_rgba8();
    let (w, h) = rgba.dimensions();
    iced::window::icon::from_rgba(rgba.into_raw(), w, h).ok()
}

pub fn run_settings_window() -> Result<(), String> {
    iced::application("XzIsland 设置中心", SettingsApp::update, SettingsApp::view)
        .theme(SettingsApp::iced_theme)
        .window(iced::window::Settings {
            size: iced::Size::new(1080.0, 720.0),
            min_size: Some(iced::Size::new(860.0, 600.0)),
            icon: load_window_icon(),
            ..Default::default()
        })
        // Rely on Windows system fontdb discovery instead of blocking on a 20MB TTC read
        .default_font(Font::with_name("Microsoft YaHei UI"))
        .run_with(SettingsApp::boot)
        .map_err(|e| format!("Iced settings window failed: {e}"))
}
