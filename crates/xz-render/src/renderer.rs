use crate::{
    backdrop::ScreenRect,
    dcomp::{color, Font, GlassStyle, Graphics},
    geometry::Rect,
};
use windows::{
    core::{Interface, Result},
    Win32::{
        Graphics::Direct2D::{Common::D2D1_COLOR_F, ID2D1Geometry},
        System::SystemInformation::GetLocalTime,
    },
};
use xz_bridges::MediaCommand;
use xz_core::{
    HoverCycleView, NotchGeometry, NotchState, NotchTab, PluginCardSnapshot, RuntimeSnapshot,
    TextRole, ThemeMode, UiNode,
};

pub(crate) enum Action {
    Tab(NotchTab),
    Pin,
    Settings,
    Media(MediaCommand),
    Seek,
    ToggleHover,
    ToggleClickThrough,
    Mute,
    Focus,
    Copy(String),
    Page(isize),
    Plugin(String),
}

pub(crate) struct Hit {
    pub rect: Rect,
    pub action: Action,
}

#[derive(Clone, Copy)]
pub(crate) struct Frame {
    pub state: NotchState,
    pub bounds: Rect,
    pub opacity: f32,
    pub dpi_scale: f32,
    pub theme: ThemeMode,
    pub tilt: f32,
    pub reveal_y: f32,
    pub pulse: f32,
    pub glow: f32,
    pub waveform: [f32; 6],
    pub backdrop: Option<(u64, ScreenRect)>,
    pub page: usize,
}

struct Palette {
    glass: GlassStyle,
    border: D2D1_COLOR_F,
    well: D2D1_COLOR_F,
    ink: D2D1_COLOR_F,
    secondary: D2D1_COLOR_F,
    accent: D2D1_COLOR_F,
}

impl Palette {
    fn new(s: &RuntimeSnapshot, theme: ThemeMode) -> Self {
        let p = &s.config.personalization;
        let accent = p
            .accent_hex
            .strip_prefix('#')
            .filter(|s| s.len() == 6)
            .and_then(|s| u32::from_str_radix(s, 16).ok())
            .unwrap_or(0x3B82F6);
        if theme == ThemeMode::Light {
            Self {
                glass: GlassStyle {
                    tint: color(0xEEF0F5, (p.glass_opacity + 0.10).min(0.98)),
                    outline: color(0x101218, 0.16),
                    rim_top: color(0xFFFFFF, 0.78),
                    rim_bottom: color(0xFFFFFF, 0.24),
                },
                border: color(0x0F172A, 0.12),
                well: color(0xFFFFFF, 0.62),
                ink: color(0x101218, 1.),
                secondary: color(0x4B5565, 1.),
                accent: color(accent, 1.),
            }
        } else {
            let (tint, opacity, rim_top, rim_bottom, well) = match theme {
                ThemeMode::PureBlack => (0x000000, 1., 0.06, 0.02, color(0x161922, 0.72)),
                ThemeMode::PureBlackGlass => {
                    (0x000000, p.glass_opacity, 0.18, 0.04, color(0x161922, 0.72))
                }
                ThemeMode::Auto | ThemeMode::Dark => {
                    (0x1C1C22, p.glass_opacity, 0.24, 0.05, color(0xFFFFFF, 0.10))
                }
                ThemeMode::Light => unreachable!(),
            };
            Self {
                glass: GlassStyle {
                    tint: color(tint, opacity),
                    outline: color(0x101218, 0.28),
                    rim_top: color(0xFFFFFF, rim_top),
                    rim_bottom: color(0xFFFFFF, rim_bottom),
                },
                border: color(0xFFFFFF, 0.14),
                well,
                ink: color(0xF4F6FA, 1.),
                secondary: color(0xA1A9B8, 1.),
                accent: color(accent, 1.),
            }
        }
    }
}

pub(crate) fn draw(
    graphics: &mut Graphics,
    s: &RuntimeSnapshot,
    plugins: &[PluginCardSnapshot],
    geom: &NotchGeometry,
    frame: Frame,
) -> Result<Vec<Hit>> {
    let p = Palette::new(s, frame.theme);
    let rect = frame.bounds;
    let path = graphics.outline(rect, geom, frame.tilt)?;
    let rim = graphics.rim_outline(rect, geom, frame.tilt)?;
    let mask: ID2D1Geometry = path.cast()?;
    graphics.glass_layered(
        &path,
        &rim,
        &p.glass,
        rect.bottom,
        frame.dpi_scale,
        frame.backdrop,
    )?;
    let mut hits = Vec::new();
    if frame.state == NotchState::Dormant {
        if s.media.is_playing || s.notifications.iter().any(|entry| !entry.read) {
            let rgb = if s.media.is_playing {
                0x3B82F6
            } else {
                0x22C55E
            };
            let x = (rect.left + rect.right) / 2.;
            let y = rect.bottom * 0.5;
            graphics.rounded(
                Rect::xywh(x - 20., y - 2., 40., 4.),
                2.,
                color(rgb, 0.15 * frame.glow),
            );
            graphics.rounded(
                Rect::xywh(x - 14., y - 0.75, 28., 1.5),
                0.75,
                color(rgb, frame.glow),
            );
        }
    } else {
        let (canvas_w, canvas_h) = if frame.state == NotchState::HoverPeek {
            (560., 42.)
        } else {
            (640., 308.)
        };
        let scale = (geom.width / canvas_w).min(geom.height / canvas_h).min(
            if frame.state == NotchState::HoverPeek {
                1.
            } else {
                1.55
            },
        ) * (1. + 0.012 * frame.pulse);
        let center_y = if frame.state == NotchState::HoverPeek {
            (geom.height - canvas_h * scale).max(0.) * 0.5
        } else {
            0.
        };
        let origin = Rect::xywh(
            (rect.left + rect.right - canvas_w * scale) / 2.,
            center_y + frame.reveal_y,
            0.,
            0.,
        );
        graphics.mask(
            &mask,
            (frame.opacity * (0.97 + 0.03 * frame.pulse)).clamp(0., 1.),
        );
        graphics.transform(origin, scale);
        let mut canvas = Canvas {
            g: graphics,
            p,
            hits: &mut hits,
        };
        if frame.state == NotchState::HoverPeek {
            canvas.peek(s, frame.waveform);
        } else {
            canvas.panel(s, plugins, frame.page);
        }
        graphics.transform(Rect::xywh(0., 0., 0., 0.), 1.);
        graphics.pop();
        for hit in &mut hits {
            let r = &mut hit.rect;
            *r = Rect::xywh(
                origin.left + r.left * scale,
                origin.top + r.top * scale,
                (r.right - r.left) * scale,
                (r.bottom - r.top) * scale,
            );
        }
    }
    graphics.present()?;
    Ok(hits)
}

pub(crate) fn pages(s: &RuntimeSnapshot, cards: &[PluginCardSnapshot]) -> usize {
    match s.active_tab {
        NotchTab::Notifications => s.notifications.len().div_ceil(4),
        NotchTab::Clipboard => s.clipboard.len().div_ceil(4),
        NotchTab::Plugins => cards
            .iter()
            .filter(|c| c.enabled && c.manifest.surfaces.expanded.enabled)
            .map(|c| c.nodes.len().max(1).div_ceil(4))
            .sum(),
        _ => 1,
    }
    .max(1)
}

struct Canvas<'a> {
    g: &'a Graphics,
    p: Palette,
    hits: &'a mut Vec<Hit>,
}

impl Canvas<'_> {
    fn text(&self, label: &str, rect: Rect, font: Font, center: bool) {
        self.g.text(label, rect, font, self.p.ink, center);
    }

    fn secondary(&self, label: &str, rect: Rect, font: Font) {
        self.g.text(label, rect, font, self.p.secondary, false);
    }

    fn well(&self, rect: Rect, radius: f32) {
        self.g.rounded(rect, radius, self.p.well);
    }

    fn button(&mut self, label: &str, rect: Rect, active: bool, action: Action) {
        let fill = if active {
            D2D1_COLOR_F {
                a: 0.26,
                ..self.p.accent
            }
        } else {
            self.p.well
        };
        self.g.rounded(rect, 9., fill);
        self.text(label, rect, Font::Ui, true);
        self.hits.push(Hit { rect, action });
    }

    fn peek(&self, s: &RuntimeSnapshot, waveform: [f32; 6]) {
        let unread = s.notifications.iter().filter(|item| !item.read).count();
        let badge = Rect::xywh(16., 7., 28., 28.);
        let (label, font, symbol) = match s.hover_view {
            HoverCycleView::Media => {
                self.g.album(
                    badge,
                    6.,
                    D2D1_COLOR_F {
                        a: 0.5,
                        ..self.p.accent
                    },
                );
                let label = if s.media.title.is_empty() {
                    "等待媒体播放".into()
                } else if s.media.artist.is_empty() {
                    s.media.title.clone()
                } else {
                    format!("{} · {}", s.media.title, s.media.artist)
                };
                (label, Font::Ui, "")
            }
            HoverCycleView::System => (
                format!(
                    "CPU {:>3.0}%   RAM {:.1} GB",
                    s.system.cpu_percent, s.system.memory_used_gb
                ),
                Font::Mono,
                "系",
            ),
            HoverCycleView::Clipboard => (
                s.clipboard
                    .first()
                    .map_or_else(|| "剪贴板为空".into(), |c| one_line(&c.text)),
                Font::Ui,
                "剪",
            ),
            HoverCycleView::Notifications => (
                s.notifications
                    .first()
                    .map_or_else(|| "暂无通知".into(), |n| one_line(&n.title)),
                Font::Ui,
                "讯",
            ),
        };
        if !symbol.is_empty() {
            self.well(badge, 6.);
            self.text(symbol, badge, Font::Ui, true);
        }
        self.text(
            &one_line(&label),
            Rect::xywh(55., 0., 391., 42.),
            font,
            false,
        );
        for (i, level) in waveform.into_iter().enumerate() {
            let h = 3. + 13. * level.clamp(0., 1.);
            self.g.rounded(
                Rect::xywh(456. + i as f32 * 6., 21. - h / 2., 3., h),
                1.5,
                self.p.accent,
            );
        }
        for (i, (rgb, on)) in [
            (0x38BDF8, s.media.is_playing),
            (0x22C55E, unread > 0),
            (0xF59E0B, s.on_battery),
        ]
        .into_iter()
        .enumerate()
        {
            self.g.rounded(
                Rect::xywh(508. + i as f32 * 11., 19., 4., 4.),
                2.,
                color(rgb, if on { 1. } else { 0.23 }),
            );
        }
    }

    fn panel(&mut self, s: &RuntimeSnapshot, cards: &[PluginCardSnapshot], page: usize) {
        let tabs = [
            (NotchTab::Home, "主页"),
            (NotchTab::Notifications, "通知"),
            (NotchTab::System, "系统"),
            (NotchTab::Clipboard, "剪贴板"),
            (NotchTab::Plugins, "插件"),
        ];
        for (i, (tab, label)) in tabs.into_iter().enumerate() {
            let r = Rect::xywh(17. + i as f32 * 74., 10., 68., 30.);
            self.button("", r, s.active_tab == tab, Action::Tab(tab));
            self.icon(i, r.left + 11., r.top + 10.);
            self.text(
                label,
                Rect::xywh(r.left + 27., r.top, 38., 30.),
                Font::Ui,
                false,
            );
        }
        for (i, label, active, action) in [
            (5, "固定", s.toggles.pinned, Action::Pin),
            (6, "设置", false, Action::Settings),
        ] {
            let x = 484. + (i - 5) as f32 * 70.;
            self.button("", Rect::xywh(x, 10., 66., 30.), active, action);
            self.icon(i, x + 11., 20.);
            self.text(label, Rect::xywh(x + 27., 10., 34., 30.), Font::Ui, false);
        }
        self.g.line((18., 48.), (622., 48.), 1., self.p.border);
        match s.active_tab {
            NotchTab::Home => self.home(s),
            NotchTab::Notifications => self.notifications(s, page),
            NotchTab::System => self.system(s),
            NotchTab::Clipboard => self.clipboard(s, page),
            NotchTab::Plugins => self.plugins(cards, page),
        }
        self.footer(s, cards, page);
    }

    fn icon(&self, icon: usize, x: f32, y: f32) {
        let line = |x1, y1, x2, y2| {
            self.g
                .line((x + x1, y + y1), (x + x2, y + y2), 1.1, self.p.secondary)
        };
        type Segment = ((f32, f32), (f32, f32));
        let segments: &[Segment] = match icon {
            0 => &[
                ((0., 5.), (5., 0.)),
                ((5., 0.), (10., 5.)),
                ((1., 4.), (1., 10.)),
                ((1., 10.), (9., 10.)),
                ((9., 10.), (9., 4.)),
            ],
            1 => &[
                ((0., 8.), (10., 8.)),
                ((2., 8.), (2., 3.)),
                ((2., 3.), (5., 1.)),
                ((5., 1.), (8., 3.)),
                ((8., 3.), (8., 8.)),
                ((4., 10.), (6., 10.)),
            ],
            2 => &[
                ((0., 1.), (10., 1.)),
                ((10., 1.), (10., 8.)),
                ((10., 8.), (0., 8.)),
                ((0., 8.), (0., 1.)),
                ((3., 10.), (7., 10.)),
            ],
            3 => &[
                ((3., 1.), (0., 1.)),
                ((0., 1.), (0., 10.)),
                ((0., 10.), (9., 10.)),
                ((9., 10.), (9., 1.)),
                ((9., 1.), (6., 1.)),
                ((3., 0.), (6., 0.)),
                ((2., 5.), (7., 5.)),
                ((2., 7.), (7., 7.)),
            ],
            4 => &[
                ((0., 2.), (3., 2.)),
                ((7., 2.), (10., 2.)),
                ((0., 7.), (3., 7.)),
                ((7., 7.), (10., 7.)),
                ((1., 0.), (1., 9.)),
                ((9., 0.), (9., 9.)),
            ],
            5 => &[
                ((2., 0.), (8., 0.)),
                ((3., 0.), (3., 5.)),
                ((7., 0.), (7., 5.)),
                ((1., 5.), (9., 5.)),
                ((5., 5.), (5., 10.)),
            ],
            _ => &[
                ((2., 2.), (8., 2.)),
                ((8., 2.), (8., 8.)),
                ((8., 8.), (2., 8.)),
                ((2., 8.), (2., 2.)),
                ((5., 0.), (5., 2.)),
                ((5., 8.), (5., 10.)),
                ((0., 5.), (2., 5.)),
                ((8., 5.), (10., 5.)),
            ],
        };
        for &((x1, y1), (x2, y2)) in segments {
            line(x1, y1, x2, y2);
        }
    }

    fn home(&mut self, s: &RuntimeSnapshot) {
        for x in [18., 224., 430.] {
            self.well(Rect::xywh(x, 60., 192., 187.), 14.);
        }
        self.g.album(
            Rect::xywh(30., 72., 58., 58.),
            9.,
            D2D1_COLOR_F {
                a: 0.46,
                ..self.p.accent
            },
        );
        let title = if s.media.title.is_empty() {
            "等待媒体播放"
        } else {
            &s.media.title
        };
        self.text(title, Rect::xywh(97., 79., 103., 25.), Font::Ui, false);
        self.secondary(
            &s.media.artist,
            Rect::xywh(97., 105., 103., 18.),
            Font::Small,
        );
        let duration = s.media.duration_sec.max(0.);
        let fraction = if duration > 0. {
            (s.media.position_sec / duration).clamp(0., 1.) as f32
        } else {
            0.
        };
        let progress = Rect::xywh(30., 146., 168., 4.);
        self.progress(progress, fraction);
        if duration > 0. {
            self.hits.push(Hit {
                rect: Rect::xywh(30., 140., 168., 16.),
                action: Action::Seek,
            });
        }
        self.secondary(
            &format!("{} / {}", stamp(s.media.position_sec), stamp(duration)),
            Rect::xywh(30., 157., 168., 19.),
            Font::Mono,
        );
        for (i, (name, command)) in [
            ("上一曲", MediaCommand::Previous),
            (
                if s.media.is_playing {
                    "暂停"
                } else {
                    "播放"
                },
                MediaCommand::TogglePlayPause,
            ),
            ("下一曲", MediaCommand::Next),
        ]
        .into_iter()
        .enumerate()
        {
            self.button(
                name,
                Rect::xywh(30. + i as f32 * 57., 198., 54., 32.),
                i == 1,
                Action::Media(command),
            );
        }

        let time = unsafe { GetLocalTime() };
        self.text(
            &format!("{:02}:{:02}", time.wHour, time.wMinute),
            Rect::xywh(224., 72., 192., 52.),
            Font::Clock,
            true,
        );
        self.text(
            &format!("{:04}.{:02}.{:02}", time.wYear, time.wMonth, time.wDay),
            Rect::xywh(224., 121., 192., 20.),
            Font::Mono,
            true,
        );
        self.ring(
            276.,
            s.system.cpu_percent / 100.,
            "CPU",
            format!("{:.0}%", s.system.cpu_percent),
        );
        self.ring(
            364.,
            f32::from(s.system.volume_percent) / 100.,
            "VOL",
            format!("{}%", s.system.volume_percent),
        );

        for (i, (label, active, action)) in [
            ("悬停展开", s.toggles.hover_expand, Action::ToggleHover),
            (
                "可穿透",
                s.toggles.click_through,
                Action::ToggleClickThrough,
            ),
            ("静音", s.toggles.muted, Action::Mute),
            ("专注模式", s.toggles.focus_mode, Action::Focus),
        ]
        .into_iter()
        .enumerate()
        {
            let x = 441. + (i % 2) as f32 * 87.;
            let y = 76. + (i / 2) as f32 * 78.;
            self.button(label, Rect::xywh(x, y, 82., 70.), active, action);
        }
    }

    fn progress(&self, rect: Rect, fraction: f32) {
        self.g.rounded(rect, 2., self.p.border);
        let filled = Rect::xywh(
            rect.left,
            rect.top,
            (rect.right - rect.left) * fraction.clamp(0., 1.),
            rect.bottom - rect.top,
        );
        self.g.rounded(filled, 2., self.p.accent);
    }

    fn ring(&self, x: f32, fraction: f32, label: &str, value: String) {
        let at = |t: f32| {
            let angle = t * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
            (x + angle.cos() * 25., 190. + angle.sin() * 25.)
        };
        for i in 0..48 {
            let t = i as f32 / 48.;
            self.g.line(
                at(t),
                at((i + 1) as f32 / 48.),
                2.,
                if t < fraction {
                    self.p.accent
                } else {
                    self.p.border
                },
            );
        }
        self.text(
            &value,
            Rect::xywh(x - 24., 178., 48., 23.),
            Font::Mono,
            true,
        );
        self.text(label, Rect::xywh(x - 25., 218., 50., 18.), Font::Mono, true);
    }

    fn notifications(&self, s: &RuntimeSnapshot, page: usize) {
        if s.notifications.is_empty() {
            self.empty("暂无通知");
        }
        for (i, n) in s.notifications.iter().skip(page * 4).take(4).enumerate() {
            let y = 58. + i as f32 * 48.;
            self.well(Rect::xywh(18., y, 604., 43.), 9.);
            if !n.read {
                self.g
                    .rounded(Rect::xywh(29., y + 11., 5., 5.), 2.5, color(0x22C55E, 1.));
            }
            self.text(
                &format!("{} · {}", n.app_name, one_line(&n.title)),
                Rect::xywh(42., y + 2., 566., 20.),
                Font::Ui,
                false,
            );
            self.secondary(
                &one_line(&n.body),
                Rect::xywh(42., y + 21., 566., 18.),
                Font::Small,
            );
        }
    }

    fn system(&self, s: &RuntimeSnapshot) {
        let stats = &s.system;
        for (i, (label, value)) in [
            ("处理器", format!("{:.1} %", stats.cpu_percent)),
            (
                "内存",
                format!(
                    "{:.1} / {:.1} GB",
                    stats.memory_used_gb, stats.memory_total_gb
                ),
            ),
            ("下载", format!("{:.2} Mbps", stats.download_mbps)),
            ("上传", format!("{:.2} Mbps", stats.upload_mbps)),
            ("输出音量", format!("{} %", stats.volume_percent)),
            ("显示刷新率", format!("{} Hz", s.monitor_refresh_hz)),
        ]
        .into_iter()
        .enumerate()
        {
            let x = 18. + (i % 3) as f32 * 206.;
            let y = 60. + (i / 3) as f32 * 95.;
            self.well(Rect::xywh(x, y, 192., 86.), 10.);
            self.secondary(label, Rect::xywh(x + 13., y + 12., 165., 22.), Font::Ui);
            self.text(
                &value,
                Rect::xywh(x + 13., y + 39., 165., 29.),
                Font::Mono,
                false,
            );
        }
    }

    fn clipboard(&mut self, s: &RuntimeSnapshot, page: usize) {
        if s.clipboard.is_empty() {
            self.empty("剪贴板为空");
        }
        for (i, entry) in s.clipboard.iter().enumerate().skip(page * 4).take(4) {
            let y = 58. + (i % 4) as f32 * 48.;
            let rect = Rect::xywh(18., y, 604., 43.);
            self.well(rect, 9.);
            self.text(
                &one_line(&entry.text),
                Rect::xywh(30., y + 2., 517., 21.),
                Font::Ui,
                false,
            );
            self.secondary(
                &entry.source_app,
                Rect::xywh(30., y + 21., 517., 18.),
                Font::Small,
            );
            self.text("复制", Rect::xywh(558., y, 52., 43.), Font::Ui, true);
            self.hits.push(Hit {
                rect,
                action: Action::Copy(entry.id.clone()),
            });
        }
    }

    fn plugins(&self, cards: &[PluginCardSnapshot], mut page: usize) {
        for card in cards
            .iter()
            .filter(|card| card.enabled && card.manifest.surfaces.expanded.enabled)
        {
            let count = card.nodes.len().max(1).div_ceil(4);
            if page >= count {
                page -= count;
                continue;
            }
            self.well(Rect::xywh(18., 59., 604., 188.), 12.);
            self.text(
                &card.manifest.name,
                Rect::xywh(31., 65., 565., 29.),
                Font::Title,
                false,
            );
            self.secondary(
                &card.summary_text,
                Rect::xywh(31., 95., 565., 24.),
                Font::Ui,
            );
            for (i, node) in card.nodes.iter().skip(page * 4).take(4).enumerate() {
                let y = 122. + i as f32 * 29.;
                let r = Rect::xywh(31., y, 575., 27.);
                match node {
                    UiNode::Text { text, role } => match role {
                        TextRole::Title => self.text(text, r, Font::Title, false),
                        TextRole::Body => self.text(text, r, Font::Ui, false),
                        TextRole::Muted => self.secondary(text, r, Font::Ui),
                        TextRole::Mono => self.text(text, r, Font::Mono, false),
                    },
                    UiNode::Metric { label, value, unit } => {
                        self.text(label, Rect::xywh(31., y, 273., 27.), Font::Ui, false);
                        self.text(
                            &format!("{value} {unit}"),
                            Rect::xywh(316., y, 290., 27.),
                            Font::Mono,
                            false,
                        );
                    }
                    UiNode::Progress { label, percent } => {
                        self.text(label, Rect::xywh(31., y, 273., 27.), Font::Ui, false);
                        self.progress(Rect::xywh(316., y + 11., 215., 4.), percent / 100.);
                        self.text(
                            &format!("{percent:.0}%"),
                            Rect::xywh(544., y, 62., 27.),
                            Font::Mono,
                            false,
                        );
                    }
                    UiNode::Action { label, .. } => self.secondary(label, r, Font::Ui),
                }
            }
            return;
        }
        self.empty("暂无启用的面板插件");
    }

    fn empty(&self, label: &str) {
        self.g.text(
            label,
            Rect::xywh(18., 60., 604., 187.),
            Font::Ui,
            self.p.secondary,
            true,
        );
    }

    fn footer(&mut self, s: &RuntimeSnapshot, cards: &[PluginCardSnapshot], page: usize) {
        self.g.line((18., 259.), (622., 259.), 1., self.p.border);
        let page_count = pages(s, cards);
        if page_count > 1 {
            if page > 0 {
                self.button(
                    "上一页",
                    Rect::xywh(20., 268., 56., 23.),
                    false,
                    Action::Page(-1),
                );
            }
            self.text(
                &format!("{} / {}", page + 1, page_count),
                Rect::xywh(82., 268., 77., 23.),
                Font::Mono,
                true,
            );
            if page + 1 < page_count {
                self.button(
                    "下一页",
                    Rect::xywh(166., 268., 56., 23.),
                    false,
                    Action::Page(1),
                );
            }
        } else if s.active_tab == NotchTab::Home {
            let max = if s.config.performance.show_perf_overlay {
                4
            } else {
                6
            };
            for (i, card) in cards
                .iter()
                .filter(|card| card.enabled)
                .take(max)
                .enumerate()
            {
                let label = if card.badge_text.is_empty() {
                    &card.manifest.name
                } else {
                    &card.badge_text
                };
                self.button(
                    label,
                    Rect::xywh(20. + i as f32 * 99., 268., 94., 23.),
                    false,
                    Action::Plugin(card.manifest.id.clone()),
                );
            }
        }
        if s.config.performance.show_perf_overlay {
            self.secondary(
                &format!(
                    "{:.0} FPS | {:.1} ms | {:.0} MB",
                    s.perf.current_fps, s.perf.frame_time_ms, s.perf.process_memory_mb
                ),
                Rect::xywh(431., 268., 189., 23.),
                Font::Mono,
            );
        }
    }
}

fn stamp(seconds: f64) -> String {
    let seconds = seconds.max(0.) as u64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn one_line(text: &str) -> String {
    text.chars()
        .take(300)
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect()
}
