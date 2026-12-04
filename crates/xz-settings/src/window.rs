use std::borrow::Cow;

use iced::{
    border,
    widget::{
        button, checkbox, column, container, horizontal_space, row, scrollable, slider, text,
        vertical_space,
    },
    Alignment, Background, Border, Color, Element, Font, Length, Padding, Task, Theme,
};
use xz_bridges::{
    clipboard::write_clipboard_text,
    environment::{broadcast_reload_config, get_autostart, set_autostart},
};
use xz_core::{
    config_path, load_config, plugins_dir, save_config, AppConfig, FpsMode, MonitorStrategy,
    PluginCardSnapshot, ThemeMode, MANUAL_FPS_PRESETS,
};
use xz_plugins::{load_external_plugins, render_agent_prompt, AgentPromptKind};

const MSYH_TTC_PATH: &str = r"C:\Windows\Fonts\msyh.ttc";
const APP_ICON_PNG: &[u8] = include_bytes!("../../../assets/icons/128x128.png");

// Calibrated Obsidian Liquid Glass palette (docs/DESIGN.md)
const BG_CANVAS: Color = Color::from_rgb(0.055, 0.063, 0.086); // #0E1016
const BG_SIDEBAR: Color = Color::from_rgb(0.071, 0.082, 0.110); // #12151C
const BG_CARD: Color = Color::from_rgb(0.098, 0.114, 0.153); // #191D27
const BG_CONTROL: Color = Color::from_rgb(0.137, 0.161, 0.216); // #232937
const BORDER_HAIRLINE: Color = Color::from_rgba(1.0, 1.0, 1.0, 0.10);
const INK_PRIMARY: Color = Color::from_rgb(0.957, 0.965, 0.980); // #F4F6FA
const INK_SECONDARY: Color = Color::from_rgb(0.631, 0.663, 0.722); // #A1A9B8
const INK_MUTED: Color = Color::from_rgb(0.451, 0.486, 0.561); // #737C8F
const ACCENT_BLUE: Color = Color::from_rgb(0.231, 0.510, 0.965); // #3B82F6
const ACCENT_SOFT: Color = Color::from_rgba(0.231, 0.510, 0.965, 0.18);
const SUCCESS_GREEN: Color = Color::from_rgb(0.133, 0.773, 0.369);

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
}

#[derive(Clone, Debug)]
pub enum Message {
    SelectTab(SettingsTab),
    // General
    ToggleAutostart(bool),
    ToggleIslandVisible(bool),
    // Personalization
    DormantWidthChanged(f32),
    DormantHeightChanged(f32),
    HoverWidthChanged(f32),
    ExpandedWidthChanged(f32),
    ExpandedHeightChanged(f32),
    HoverDelayChanged(u32),
    EarRadiusChanged(f32),
    CornerRadiusChanged(f32),
    GlassOpacityChanged(f32),
    SetThemeMode(ThemeMode),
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

struct SettingsApp {
    active_tab: SettingsTab,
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

    fn persist_and_broadcast(&mut self) {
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
            Message::DormantWidthChanged(v) => {
                self.config.personalization.dormant_width = v.round();
                self.persist_and_broadcast();
            }
            Message::DormantHeightChanged(v) => {
                self.config.personalization.dormant_height = v.round();
                self.persist_and_broadcast();
            }
            Message::HoverWidthChanged(v) => {
                self.config.personalization.hover_width = v.round();
                self.persist_and_broadcast();
            }
            Message::ExpandedWidthChanged(v) => {
                self.config.personalization.expanded_width = v.round();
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
            Message::SetThemeMode(mode) => {
                self.config.personalization.theme_mode = mode;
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
                self.status_banner = Some(("已恢复推荐三态微刘海几何参数".into(), true));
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
        let sidebar = self.view_sidebar();
        let content = self.view_content();

        container(
            row![sidebar, content]
                .spacing(0)
                .height(Length::Fill)
                .width(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(BG_CANVAS)),
            text_color: Some(INK_PRIMARY),
            ..Default::default()
        })
        .into()
    }

    fn view_sidebar(&self) -> Element<'_, Message> {
        let header = column![
            text("XzIsland 设置中心").size(16).color(INK_PRIMARY),
            text("Pure Rust Native").size(11).color(INK_MUTED),
        ]
        .spacing(2);

        let mut nav = column![].spacing(6);
        for tab in SettingsTab::ALL {
            let active = self.active_tab == tab;
            let btn = button(
                row![text(tab.title()).size(13.5)]
                    .align_y(Alignment::Center)
                    .padding([2, 6]),
            )
            .width(Length::Fill)
            .padding([9, 12])
            .style(move |_, status| button::Style {
                background: Some(Background::Color(if active {
                    ACCENT_SOFT
                } else if matches!(status, button::Status::Hovered) {
                    Color::from_rgba(1.0, 1.0, 1.0, 0.05)
                } else {
                    Color::TRANSPARENT
                })),
                text_color: if active { INK_PRIMARY } else { INK_SECONDARY },
                border: Border {
                    color: if active {
                        Color::from_rgba(0.231, 0.510, 0.965, 0.45)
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
            FpsMode::Auto => "智能自适应 · 0–240Hz".to_string(),
            FpsMode::Manual(fps) => format!("手动锁定 · {fps} FPS"),
        };

        let footer = glass_card(
            column![
                text(format!("v2.0.0 · {:.1} MB", self.memory_mb))
                    .size(11.5)
                    .color(INK_SECONDARY),
                text(fps_label).size(11).color(INK_MUTED),
            ]
            .spacing(3)
            .into(),
        );

        container(
            column![
                header,
                vertical_space().height(16),
                nav,
                vertical_space(),
                footer
            ]
            .width(Length::Fixed(218.0))
            .height(Length::Fill)
            .padding(18),
        )
        .style(|_| container::Style {
            background: Some(Background::Color(BG_SIDEBAR)),
            border: Border {
                color: BORDER_HAIRLINE,
                width: 1.0,
                radius: border::radius(0),
            },
            ..Default::default()
        })
        .into()
    }

    fn view_content(&self) -> Element<'_, Message> {
        let banner: Element<'_, Message> = if let Some((msg, ok)) = &self.status_banner {
            container(text(msg.clone()).size(12.5).color(if *ok {
                SUCCESS_GREEN
            } else {
                Color::from_rgb(0.95, 0.45, 0.45)
            }))
            .padding([8, 12])
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(if *ok {
                    Color::from_rgba(0.133, 0.773, 0.369, 0.12)
                } else {
                    Color::from_rgba(0.95, 0.35, 0.35, 0.14)
                })),
                border: Border {
                    color: BORDER_HAIRLINE,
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
            SettingsTab::General => self.view_general(),
            SettingsTab::Personalization => self.view_personalization(),
            SettingsTab::Performance => self.view_performance(),
            SettingsTab::Plugins => self.view_plugins(),
            SettingsTab::Display => self.view_display(),
            SettingsTab::About => self.view_about(),
        };

        scrollable(
            column![banner, body]
                .spacing(14)
                .padding(Padding::from([24, 28]))
                .width(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    fn view_general(&self) -> Element<'_, Message> {
        column![
            section_heading("常规设置", "管理启动行为、常驻显示与配置文件生命周期"),
            glass_card(
                column![
                    checkbox("Windows 开机自动启动（托盘静默常驻）", self.autostart)
                        .on_toggle(Message::ToggleAutostart)
                        .text_size(13.5),
                    checkbox("在屏幕中央顶部显示灵动岛", self.config.general.island_visible)
                        .on_toggle(Message::ToggleIslandVisible)
                        .text_size(13.5),
                ]
                .spacing(12)
                .into(),
            ),
            glass_card(
                column![
                    text("内存生命周期策略").size(14).color(INK_PRIMARY),
                    text("主程序采用纯 Win32 + DirectComposition 渲染并驻留托盘；本设置中心按需独立启动，关闭窗口即自动退出释放 100% 设置页显存与内存。")
                        .size(12.5)
                        .color(INK_SECONDARY),
                ]
                .spacing(6)
                .into(),
            ),
        ]
        .spacing(14)
        .into()
    }

    fn view_personalization(&self) -> Element<'_, Message> {
        let p = &self.config.personalization;
        column![
            row![
                section_heading(
                    "个性化外观与三态几何",
                    "实时调节贴顶微刘海、悬停胶囊（图 1）与点击大面板（图 2）手感"
                ),
                horizontal_space(),
                pill_button("恢复默认", false, Message::ResetPersonalization),
            ]
            .align_y(Alignment::Center),
            glass_card(
                column![
                    text("主题材质").size(13.5).color(INK_PRIMARY),
                    row![
                        pill_button(
                            "自动适配",
                            p.theme_mode == ThemeMode::Auto,
                            Message::SetThemeMode(ThemeMode::Auto)
                        ),
                        pill_button(
                            "深曜玻璃",
                            p.theme_mode == ThemeMode::Dark,
                            Message::SetThemeMode(ThemeMode::Dark)
                        ),
                        pill_button(
                            "浅雾白",
                            p.theme_mode == ThemeMode::Light,
                            Message::SetThemeMode(ThemeMode::Light)
                        ),
                    ]
                    .spacing(8),
                    slider_row(
                        "玻璃不透明度",
                        format!("{:.0}%", p.glass_opacity * 100.0),
                        0.42..=0.96,
                        p.glass_opacity,
                        0.02,
                        Message::GlassOpacityChanged
                    ),
                ]
                .spacing(10)
                .into(),
            ),
            glass_card(
                column![
                    text("三态尺寸与凹弧曲线 (dp)")
                        .size(13.5)
                        .color(INK_PRIMARY),
                    slider_row(
                        "默认微刘海宽度",
                        format!("{:.0} px", p.dormant_width),
                        56.0..=220.0,
                        p.dormant_width,
                        2.0,
                        Message::DormantWidthChanged
                    ),
                    slider_row(
                        "默认微刘海厚度",
                        format!("{:.0} px", p.dormant_height),
                        4.0..=14.0,
                        p.dormant_height,
                        1.0,
                        Message::DormantHeightChanged
                    ),
                    slider_row(
                        "悬停胶囊宽度（图 1）",
                        format!("{:.0} px", p.hover_width),
                        240.0..=520.0,
                        p.hover_width,
                        4.0,
                        Message::HoverWidthChanged
                    ),
                    slider_row(
                        "点击大面板宽度（图 2）",
                        format!("{:.0} px", p.expanded_width),
                        480.0..=860.0,
                        p.expanded_width,
                        8.0,
                        Message::ExpandedWidthChanged
                    ),
                    slider_row(
                        "点击大面板高度（图 2）",
                        format!("{:.0} px", p.expanded_height),
                        240.0..=460.0,
                        p.expanded_height,
                        8.0,
                        Message::ExpandedHeightChanged
                    ),
                    slider_row(
                        "顶部内凹耳翼半径",
                        format!("{:.0} px", p.ear_radius),
                        6.0..=28.0,
                        p.ear_radius,
                        1.0,
                        Message::EarRadiusChanged
                    ),
                    slider_row(
                        "底部圆角半径",
                        format!("{:.0} px", p.bottom_radius),
                        12.0..=32.0,
                        p.bottom_radius,
                        1.0,
                        Message::CornerRadiusChanged
                    ),
                ]
                .spacing(10)
                .into(),
            ),
            glass_card(
                column![
                    text("悬停交互触发").size(13.5).color(INK_PRIMARY),
                    slider_row(
                        "鼠标悬停弹出防误触延迟",
                        format!("{} ms", p.hover_delay_ms),
                        0.0..=400.0,
                        p.hover_delay_ms as f32,
                        10.0,
                        |v| Message::HoverDelayChanged(v.round() as u32),
                    ),
                    checkbox("悬停时支持鼠标滚轮切换模块摘要", p.enable_wheel_cycle)
                        .on_toggle(Message::ToggleWheelCycle)
                        .text_size(13),
                    checkbox("新音乐或通知到达时在微刘海展示提示", p.peek_on_activity)
                        .on_toggle(Message::TogglePeekOnActivity)
                        .text_size(13),
                ]
                .spacing(10)
                .into(),
            ),
        ]
        .spacing(14)
        .into()
    }

    fn view_performance(&self) -> Element<'_, Message> {
        let perf = &self.config.performance;
        let is_auto = matches!(perf.fps_mode, FpsMode::Auto);

        let mut fps_buttons = row![pill_button(
            "智能自适应",
            is_auto,
            Message::SetFpsMode(FpsMode::Auto)
        )]
        .spacing(8);
        for fps in MANUAL_FPS_PRESETS {
            let active = perf.fps_mode == FpsMode::Manual(fps);
            fps_buttons = fps_buttons.push(pill_button(
                format!("{fps} FPS"),
                active,
                Message::SetFpsMode(FpsMode::Manual(fps)),
            ));
        }

        column![
            section_heading(
                "性能与帧率引擎",
                "支持智能自适应高刷与手动锁定 30–240 FPS，默认微刘海静态零功耗休眠"
            ),
            glass_card(
                column![
                    text("渲染帧率策略").size(13.5).color(INK_PRIMARY),
                    fps_buttons,
                    text(if is_auto {
                        "当前模式：弹簧动画期自动同步显示器原生高刷（最高 240Hz），静态浏览自动降频，微刘海静止 0 FPS 事件阻塞休眠。"
                    } else {
                        "当前模式：活动窗口期间按选定帧率上限稳定驱动 DirectComposition 合成器。"
                    })
                    .size(12)
                    .color(INK_SECONDARY),
                ]
                .spacing(10)
                .into(),
            ),
            glass_card(
                column![
                    text("精细省电与监控开关").size(13.5).color(INK_PRIMARY),
                    checkbox("默认微刘海静态时进入 0 FPS 事件阻塞休眠（推荐）", perf.dormant_zero_fps_sleep)
                        .on_toggle(Message::ToggleZeroFpsSleep)
                        .text_size(13),
                    checkbox("笔记本电池供电时自动限制动画峰值帧率以延长续航", perf.battery_saver_throttle)
                        .on_toggle(Message::ToggleBatteryThrottle)
                        .text_size(13),
                    checkbox("全屏游戏或全屏视频时暂停渲染与动画", perf.fullscreen_pause)
                        .on_toggle(Message::ToggleFullscreenPause)
                        .text_size(13),
                    checkbox("在展开面板角标显示实时 FPS / 帧耗时 / 内存微监控", perf.show_perf_overlay)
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

    fn view_plugins(&self) -> Element<'_, Message> {
        let mut plugin_list = column![].spacing(8);
        if self.plugins.is_empty() {
            plugin_list = plugin_list.push(
                container(
                    text("暂未发现外部插件。复制下方任意 AI Agent Prompt 模板，即可自动生成 TOML 卡片 / MCP 桥接 / WASM 插件到插件目录。")
                        .size(12.5)
                        .color(INK_SECONDARY),
                )
                .padding(14)
                .width(Length::Fill)
                .style(|_| container::Style {
                    background: Some(Background::Color(BG_CONTROL)),
                    border: Border {
                        color: BORDER_HAIRLINE,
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
                                        .color(INK_PRIMARY),
                                    container(text(kind_label).size(10.5).color(ACCENT_BLUE))
                                        .padding([2, 8])
                                        .style(|_| container::Style {
                                            background: Some(Background::Color(ACCENT_SOFT)),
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
                                    .color(INK_MUTED),
                            ]
                            .spacing(3),
                            horizontal_space(),
                            pill_button(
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
                    .style(|_| container::Style {
                        background: Some(Background::Color(BG_CONTROL)),
                        border: Border {
                            color: BORDER_HAIRLINE,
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
                    "插件中心与 AI 扩展工作室",
                    "由宿主 Direct2D 统一渲染声明式液态玻璃卡片，安全隔离且风格统一"
                ),
                horizontal_space(),
                pill_button("打开插件目录", false, Message::OpenPluginsFolder),
                pill_button("热重载插件", false, Message::ReloadPlugins),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            glass_card(plugin_list.into()),
            glass_card(
                column![
                    row![
                        text("用 AI Agent 快捷生成插件 (Prompt 模板)").size(14).color(INK_PRIMARY),
                        horizontal_space(),
                        pill_button("TOML 卡片", self.prompt_kind == AgentPromptKind::TomlCard, Message::SelectPromptKind(AgentPromptKind::TomlCard)),
                        pill_button("MCP 工具接入", self.prompt_kind == AgentPromptKind::McpBridge, Message::SelectPromptKind(AgentPromptKind::McpBridge)),
                        pill_button("WASM 插件", self.prompt_kind == AgentPromptKind::WasmPlugin, Message::SelectPromptKind(AgentPromptKind::WasmPlugin)),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                    container(
                        scrollable(text(prompt_text).size(12).color(INK_SECONDARY))
                            .height(Length::Fixed(185.0))
                            .width(Length::Fill),
                    )
                    .padding(12)
                    .width(Length::Fill)
                    .style(|_| container::Style {
                        background: Some(Background::Color(BG_CANVAS)),
                        border: Border {
                            color: BORDER_HAIRLINE,
                            width: 1.0,
                            radius: border::radius(10),
                        },
                        ..Default::default()
                    }),
                    row![
                        text("支持 Antigravity / Codex / Claude Code 等主流 Agent，填好最后一行需求即可直接生成插件。")
                            .size(11.5)
                            .color(INK_MUTED),
                        horizontal_space(),
                        primary_button("一键复制给 AI Agent", Message::CopyAgentPrompt),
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

    fn view_display(&self) -> Element<'_, Message> {
        let d = &self.config.display;
        column![
            section_heading(
                "多屏定位与防打扰",
                "控制灵动岛在多显示器间的停靠位置与全屏退避策略"
            ),
            glass_card(
                column![
                    text("显示屏幕策略").size(13.5).color(INK_PRIMARY),
                    row![
                        pill_button(
                            "仅主显示器",
                            d.monitor_strategy == MonitorStrategy::Primary,
                            Message::SetMonitorStrategy(MonitorStrategy::Primary),
                        ),
                        pill_button(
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
                column![
                    checkbox(
                        "检测到全屏游戏或全屏视频时自动隐藏灵动岛",
                        d.hide_in_fullscreen
                    )
                    .on_toggle(Message::ToggleHideFullscreen)
                    .text_size(13),
                    checkbox(
                        "微刘海凹弧边缘外区域强制启用鼠标穿透（不误触浏览器标签页）",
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

    fn view_about(&self) -> Element<'_, Message> {
        column![
            section_heading("关于 XzIsland Native", "100% 纯 Rust 原生 Windows 灵动岛与插件扩展平台"),
            glass_card(
                column![
                    text("架构栈：Win32 + DirectComposition + Direct2D/DirectWrite（灵动岛） + Iced/wgpu（设置中心）")
                        .size(13)
                        .color(INK_PRIMARY),
                    text(format!("配置文件路径：{}", config_path().display()))
                        .size(12)
                        .color(INK_SECONDARY),
                    text(format!("外部插件目录：{}", plugins_dir().display()))
                        .size(12)
                        .color(INK_SECONDARY),
                    text(format!("当前设置窗口进程内存：{:.1} MB（关闭窗口即完全释放）", self.memory_mb))
                        .size(12)
                        .color(INK_MUTED),
                ]
                .spacing(8)
                .into(),
            ),
        ]
        .spacing(14)
        .into()
    }
}

fn section_heading<'a>(title: &'a str, subtitle: &'a str) -> Element<'a, Message> {
    column![
        text(title).size(19).color(INK_PRIMARY),
        text(subtitle).size(12).color(INK_SECONDARY),
    ]
    .spacing(3)
    .into()
}

fn glass_card<'a>(content: Element<'a, Message>) -> Element<'a, Message> {
    container(content)
        .padding(16)
        .width(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(BG_CARD)),
            border: Border {
                color: BORDER_HAIRLINE,
                width: 1.0,
                radius: border::radius(16),
            },
            ..Default::default()
        })
        .into()
}

fn pill_button<'a>(
    label: impl Into<String>,
    active: bool,
    on_press: Message,
) -> Element<'a, Message> {
    let text_str: String = label.into();
    button(text(text_str).size(12.5))
        .padding([6, 12])
        .style(move |_, status| button::Style {
            background: Some(Background::Color(if active {
                ACCENT_SOFT
            } else if matches!(status, button::Status::Hovered) {
                Color::from_rgba(1.0, 1.0, 1.0, 0.09)
            } else {
                BG_CONTROL
            })),
            text_color: if active { ACCENT_BLUE } else { INK_PRIMARY },
            border: Border {
                color: if active {
                    Color::from_rgba(0.231, 0.510, 0.965, 0.48)
                } else {
                    BORDER_HAIRLINE
                },
                width: 1.0,
                radius: border::radius(999),
            },
            ..Default::default()
        })
        .on_press(on_press)
        .into()
}

fn primary_button<'a>(label: &'a str, on_press: Message) -> Element<'a, Message> {
    button(text(label).size(12.5))
        .padding([8, 16])
        .style(|_, status| button::Style {
            background: Some(Background::Color(
                if matches!(status, button::Status::Hovered) {
                    Color::from_rgb(0.30, 0.57, 0.98)
                } else {
                    ACCENT_BLUE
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
    label: &'a str,
    value_label: String,
    range: std::ops::RangeInclusive<f32>,
    value: f32,
    step: f32,
    on_change: impl Fn(f32) -> Message + 'a,
) -> Element<'a, Message> {
    column![
        row![
            text(label).size(12.5).color(INK_SECONDARY),
            horizontal_space(),
            text(value_label).size(12.5).color(INK_PRIMARY),
        ],
        slider(range, value, on_change).step(step),
    ]
    .spacing(4)
    .into()
}

fn load_cjk_font_bytes() -> Option<Vec<u8>> {
    std::fs::read(MSYH_TTC_PATH).ok()
}

fn load_window_icon() -> Option<iced::window::Icon> {
    let rgba = image::load_from_memory(APP_ICON_PNG).ok()?.into_rgba8();
    let (w, h) = rgba.dimensions();
    iced::window::icon::from_rgba(rgba.into_raw(), w, h).ok()
}

pub fn run_settings_window() -> Result<(), String> {
    let mut builder =
        iced::application("XzIsland 设置中心", SettingsApp::update, SettingsApp::view)
            .theme(|_| Theme::Dark)
            .window(iced::window::Settings {
                size: iced::Size::new(1020.0, 680.0),
                min_size: Some(iced::Size::new(820.0, 560.0)),
                icon: load_window_icon(),
                ..Default::default()
            });

    if let Some(bytes) = load_cjk_font_bytes() {
        builder = builder
            .font(Cow::Owned(bytes))
            .default_font(Font::with_name("Microsoft YaHei UI"));
    }

    builder
        .run_with(SettingsApp::boot)
        .map_err(|e| format!("Iced settings window failed: {e}"))
}
