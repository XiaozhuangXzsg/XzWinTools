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
    HomeModuleKind, HoverCycleView, NotchGeometry, NotchState, NotchTab, PluginCardSnapshot,
    QuickTileKind, RuntimeSnapshot, TextRole, ThemeMode, UiNode,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Slot {
    Column(usize),
    Tile(usize),
}
pub(crate) enum Action {
    Layout,
    Collapse,
    Slot(Slot),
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
    pub edit_layout: bool,
    pub drop_target: Option<Slot>,
    pub tab_slide: f32,
    pub telemetry: [f32; 2],
    pub press: [f32; 7],
    pub handle_hover: bool,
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
                ThemeMode::Auto | ThemeMode::Dark => (
                    0x0B0E15,
                    (p.glass_opacity + 0.10).min(0.98),
                    0.14,
                    0.04,
                    color(0xFFFFFF, 0.045),
                ),
                ThemeMode::Light => unreachable!(),
            };
            Self {
                glass: GlassStyle {
                    tint: color(tint, opacity),
                    outline: color(0x101218, 0.28),
                    rim_top: color(0xFFFFFF, rim_top),
                    rim_bottom: color(0xFFFFFF, rim_bottom),
                },
                border: color(0xFFFFFF, 0.07),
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
    let (path, rim) = graphics.shell_paths(rect, geom, frame.tilt)?;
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
            (s.config.personalization.island_width.max(520.), 276.)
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
            width: canvas_w,
            height: (geom.height / scale.max(0.001)).max(canvas_h),
            frame,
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
    width: f32,
    height: f32,
    frame: Frame,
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
        self.g.rounded(rect, 10., fill);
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
        let unit = (self.width - 28. - 35. - 12.) / 8.25;
        let nav = |i: usize| {
            Rect::xywh(
                14. + i as f32 * (unit + 5.)
                    + if i > 3 { unit * 0.25 } else { 0. }
                    + if i >= 5 { 12. } else { 0. },
                10.,
                unit * if i == 3 { 1.25 } else { 1. },
                30.,
            )
        };
        for i in 0..5 {
            self.well(nav(i), 10.);
        }
        let t = self.frame.tab_slide.clamp(0., 4.);
        let a = nav(t.floor() as usize);
        let b = nav(t.ceil() as usize);
        let pill = Rect {
            left: a.left + (b.left - a.left) * t.fract(),
            right: a.right + (b.right - a.right) * t.fract(),
            ..a
        };
        self.g.rounded(outset(pill, 2.), 12., color(0x4F8BFF, 0.08));
        self.g.rounded(pill, 10., color(0x4F8BFF, 0.24));
        self.g.border(pill, 10., color(0x78AFFF, 0.55), false);
        for (i, (tab, label)) in tabs.into_iter().enumerate() {
            let rect = nav(i);
            self.text(label, rect, Font::Ui, true);
            self.hits.push(Hit {
                rect,
                action: Action::Tab(tab),
            });
        }
        for (i, (label, on, action)) in [
            ("布局", self.frame.edit_layout, Action::Layout),
            ("固定", s.toggles.pinned, Action::Pin),
            ("设置", false, Action::Settings),
        ]
        .into_iter()
        .enumerate()
        {
            self.button(label, nav(i + 5), on, action);
        }
        match s.active_tab {
            NotchTab::Home => self.home(s),
            NotchTab::Notifications => self.notifications(s, page),
            NotchTab::System => self.system(s),
            NotchTab::Clipboard => self.clipboard(s, page),
            NotchTab::Plugins => self.plugins(cards, page),
        }
        self.footer(s, cards, page);
    }

    fn home(&mut self, s: &RuntimeSnapshot) {
        let width = (self.width - 52.) / 3.;
        for (i, module) in s
            .config
            .personalization
            .home_layout
            .columns
            .into_iter()
            .enumerate()
        {
            let r = Rect::xywh(14. + i as f32 * (width + 12.), 52., width, 192.);
            self.well(r, 16.);
            self.g.border(r, 16., self.p.border, false);
            match module {
                HomeModuleKind::Media => self.media(s, r),
                HomeModuleKind::ClockTelemetry => self.clock(r),
                HomeModuleKind::QuickTiles => self.tiles(s, r),
            }
            self.edit_slot(r, 16., Slot::Column(i));
        }
    }
    fn edit_slot(&mut self, rect: Rect, radius: f32, slot: Slot) {
        if self.frame.edit_layout {
            let target = self.frame.drop_target == Some(slot);
            if target {
                self.g.rounded(rect, radius, color(0x4F8BFF, 0.15));
                self.g
                    .border(outset(rect, 2.), radius + 2., color(0x4F8BFF, 0.3), false);
            }
            self.g.border(
                rect,
                radius,
                color(0x78AFFF, if target { 0.95 } else { 0.65 }),
                !target,
            );
            self.hits.push(Hit {
                rect,
                action: Action::Slot(slot),
            });
        }
    }
    fn media(&mut self, s: &RuntimeSnapshot, r: Rect) {
        let x = r.left + 12.;
        let width = r.right - x - 12.;
        self.g
            .album(Rect::xywh(x, 64., 42., 42.), 10., color(0x5277B4, 0.43));
        for (i, level) in self.frame.waveform.iter().take(5).enumerate() {
            let h = if s.media.is_playing {
                4. + level.clamp(0., 1.) * 17.
            } else {
                [3., 6., 8., 5., 3.][i]
            };
            self.g.rounded(
                Rect::xywh(r.right - 41. + i as f32 * 5., 85. - h / 2., 2.6, h),
                1.3,
                self.p.accent,
            );
        }
        self.text(
            if s.media.title.is_empty() {
                "等待媒体播放"
            } else {
                &s.media.title
            },
            Rect::xywh(x, 109., width, 21.),
            Font::Title,
            false,
        );
        self.secondary(&s.media.artist, Rect::xywh(x, 130., width, 17.), Font::Ui);
        let d = s.media.duration_sec.max(0.);
        self.progress(
            Rect::xywh(x, 155., width, 4.),
            if d > 0. {
                (s.media.position_sec / d) as f32
            } else {
                0.
            },
        );
        if d > 0. && !self.frame.edit_layout {
            self.hits.push(Hit {
                rect: Rect::xywh(x, 150., width, 15.),
                action: Action::Seek,
            });
        }
        let times = Rect::xywh(x, 164., width, 17.);
        self.secondary(&stamp(s.media.position_sec), times, Font::Mono);
        self.g
            .text_right(&stamp(d), times, Font::Mono, self.p.secondary);
        for (i, cmd) in [
            MediaCommand::Previous,
            MediaCommand::TogglePlayPause,
            MediaCommand::Next,
        ]
        .into_iter()
        .enumerate()
        {
            let cx = x + width * [0.16, 0.50, 0.84][i];
            let cy = 212.;
            let scale = self.frame.press[i];
            let rect = Rect::xywh(cx - 20., cy - 20., 40., 40.);
            if i == 1 {
                let radius = 20. * scale;
                let button = Rect::xywh(cx - radius, cy - radius, radius * 2., radius * 2.);
                self.g
                    .rounded(outset(button, 2.), radius + 2., color(0x4185FF, 0.18));
                self.g.rounded(button, radius, color(0x357AF0, 1.));
            }
            self.g.playback_icon(
                i,
                s.media.is_playing,
                cx,
                cy,
                scale,
                if i == 1 {
                    color(0xFFFFFF, 1.)
                } else {
                    self.p.ink
                },
            );
            if !self.frame.edit_layout {
                self.hits.push(Hit {
                    rect,
                    action: Action::Media(cmd),
                });
            }
        }
    }
    fn clock(&self, r: Rect) {
        let t = unsafe { GetLocalTime() };
        let w = r.right - r.left;
        self.text(
            &format!("{:02}:{:02}", t.wHour, t.wMinute),
            Rect::xywh(r.left, 62., w, 52.),
            Font::Clock,
            true,
        );
        self.g.text(
            &format!("{:04}.{:02}.{:02}", t.wYear, t.wMonth, t.wDay),
            Rect::xywh(r.left, 111., w, 20.),
            Font::Mono,
            if self.frame.theme == ThemeMode::Light {
                self.p.secondary
            } else {
                color(0x8A94A6, 1.)
            },
            true,
        );
        for (i, label) in ["CPU", "VOL"].into_iter().enumerate() {
            let x = r.left + w * [0.285, 0.715][i];
            let fraction = self.frame.telemetry[i].clamp(0., 1.);
            let track = if self.frame.theme == ThemeMode::Light {
                color(0x152D4F, 0.14)
            } else {
                color(0xFFFFFF, 0.10)
            };
            self.g.ring(x, 177., 24., fraction, track);
            self.text(
                &format!("{:.0}%", fraction * 100.),
                Rect::xywh(x - 23., 166., 46., 22.),
                Font::Mono,
                true,
            );
            self.g.text(
                label,
                Rect::xywh(x - 26., 207., 52., 18.),
                Font::Mono,
                self.p.secondary,
                true,
            );
        }
    }
    fn tiles(&mut self, s: &RuntimeSnapshot, card: Rect) {
        let w = (card.right - card.left - 30.) / 2.;
        let h = 81.;
        for (i, kind) in s
            .config
            .personalization
            .home_layout
            .quick_tiles
            .into_iter()
            .enumerate()
        {
            let (label, on, action) = match kind {
                QuickTileKind::HoverExpand => {
                    ("悬停展开", s.toggles.hover_expand, Action::ToggleHover)
                }
                QuickTileKind::ClickThrough => (
                    "可穿透",
                    s.toggles.click_through,
                    Action::ToggleClickThrough,
                ),
                QuickTileKind::Mute => ("静音", s.toggles.muted, Action::Mute),
                QuickTileKind::FocusMode => ("专注模式", s.toggles.focus_mode, Action::Focus),
            };
            let rect = Rect::xywh(
                card.left + 10. + (i % 2) as f32 * (w + 10.),
                62. + (i / 2) as f32 * (h + 10.),
                w,
                h,
            );
            let scale = self.frame.press[i + 3];
            let cx = (rect.left + rect.right) * 0.5;
            let cy = (rect.top + rect.bottom) * 0.5;
            let surface = Rect::xywh(
                cx - w * scale / 2.,
                cy - h * scale / 2.,
                w * scale,
                h * scale,
            );
            if on {
                self.g
                    .rounded(outset(surface, 2.), 16., color(0x3B82F6, 0.12));
                self.g.gradient(surface, 14., true);
                self.g.line(
                    (surface.left + 13., surface.top + 0.6),
                    (surface.right - 13., surface.top + 0.6),
                    1.,
                    color(0x93C5FD, 0.60),
                );
            } else {
                self.g.rounded(
                    surface,
                    14.,
                    if self.frame.theme == ThemeMode::Light {
                        color(0x152D4F, 0.06)
                    } else {
                        color(0xFFFFFF, 0.06)
                    },
                );
                self.g.border(surface, 14., self.p.border, false);
            }
            let ink = if on { color(0xFFFFFF, 1.) } else { self.p.ink };
            self.g.tile_icon(kind, cx, cy - 9. * scale, scale, ink);
            self.g.text(
                label,
                Rect::xywh(surface.left, cy + 6. * scale, w * scale, 22.),
                Font::Ui,
                ink,
                true,
            );
            if self.frame.edit_layout {
                self.edit_slot(rect, 14., Slot::Tile(i));
            } else {
                self.hits.push(Hit { rect, action });
            }
        }
    }
    fn progress(&self, r: Rect, fraction: f32) {
        self.g.rounded(r, 2., self.p.border);
        let w = (r.right - r.left) * fraction.clamp(0., 1.);
        if w > 0. {
            self.g.gradient(
                Rect {
                    right: r.left + w,
                    ..r
                },
                2.,
                false,
            );
        }
    }
    fn legacy_rect(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        let scale = self.width / 640.;
        Rect::xywh(x * scale, y, w * scale, h)
    }

    fn notifications(&self, s: &RuntimeSnapshot, page: usize) {
        if s.notifications.is_empty() {
            self.empty("暂无通知");
        }
        for (i, n) in s.notifications.iter().skip(page * 4).take(4).enumerate() {
            let y = 58. + i as f32 * 48.;
            self.well(self.legacy_rect(18., y, 604., 43.), 9.);
            if !n.read {
                self.g.rounded(
                    self.legacy_rect(29., y + 11., 5., 5.),
                    2.5,
                    color(0x22C55E, 1.),
                );
            }
            self.text(
                &format!("{} · {}", n.app_name, one_line(&n.title)),
                self.legacy_rect(42., y + 2., 566., 20.),
                Font::Ui,
                false,
            );
            self.secondary(
                &one_line(&n.body),
                self.legacy_rect(42., y + 21., 566., 18.),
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
            self.well(self.legacy_rect(x, y, 192., 86.), 10.);
            self.secondary(
                label,
                self.legacy_rect(x + 13., y + 12., 165., 22.),
                Font::Ui,
            );
            self.text(
                &value,
                self.legacy_rect(x + 13., y + 39., 165., 29.),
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
            let rect = self.legacy_rect(18., y, 604., 43.);
            self.well(rect, 9.);
            self.text(
                &one_line(&entry.text),
                self.legacy_rect(30., y + 2., 517., 21.),
                Font::Ui,
                false,
            );
            self.secondary(
                &entry.source_app,
                self.legacy_rect(30., y + 21., 517., 18.),
                Font::Small,
            );
            self.text("复制", self.legacy_rect(558., y, 52., 43.), Font::Ui, true);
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
            self.well(self.legacy_rect(18., 59., 604., 188.), 12.);
            self.text(
                &card.manifest.name,
                self.legacy_rect(31., 65., 565., 29.),
                Font::Title,
                false,
            );
            self.secondary(
                &card.summary_text,
                self.legacy_rect(31., 95., 565., 24.),
                Font::Ui,
            );
            for (i, node) in card.nodes.iter().skip(page * 4).take(4).enumerate() {
                let y = 122. + i as f32 * 29.;
                let r = self.legacy_rect(31., y, 575., 27.);
                match node {
                    UiNode::Text { text, role } => match role {
                        TextRole::Title => self.text(text, r, Font::Title, false),
                        TextRole::Body => self.text(text, r, Font::Ui, false),
                        TextRole::Muted => self.secondary(text, r, Font::Ui),
                        TextRole::Mono => self.text(text, r, Font::Mono, false),
                    },
                    UiNode::Metric { label, value, unit } => {
                        self.text(label, self.legacy_rect(31., y, 273., 27.), Font::Ui, false);
                        self.text(
                            &format!("{value} {unit}"),
                            self.legacy_rect(316., y, 290., 27.),
                            Font::Mono,
                            false,
                        );
                    }
                    UiNode::Progress { label, percent } => {
                        self.text(label, self.legacy_rect(31., y, 273., 27.), Font::Ui, false);
                        self.progress(self.legacy_rect(316., y + 11., 215., 4.), percent / 100.);
                        self.text(
                            &format!("{percent:.0}%"),
                            self.legacy_rect(544., y, 62., 27.),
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
            self.legacy_rect(18., 60., 604., 187.),
            Font::Ui,
            self.p.secondary,
            true,
        );
    }

    fn footer(&mut self, s: &RuntimeSnapshot, cards: &[PluginCardSnapshot], page: usize) {
        let r = Rect::xywh(self.width * 0.5 - 18., self.height - 20., 36., 4.);
        self.g.rounded(
            r,
            2.,
            color(
                if self.frame.theme == ThemeMode::Light {
                    0x182940
                } else {
                    0xFFFFFF
                },
                if self.frame.handle_hover { 0.65 } else { 0.22 },
            ),
        );
        self.hits.push(Hit {
            rect: outset(r, 7.),
            action: Action::Collapse,
        });
        let page_count = pages(s, cards);
        if page_count > 1 {
            if page > 0 {
                self.button(
                    "上一页",
                    Rect::xywh(20., self.height - 28., 56., 23.),
                    false,
                    Action::Page(-1),
                );
            }
            self.text(
                &format!("{} / {}", page + 1, page_count),
                Rect::xywh(82., self.height - 28., 77., 23.),
                Font::Mono,
                true,
            );
            if page + 1 < page_count {
                self.button(
                    "下一页",
                    Rect::xywh(166., self.height - 28., 56., 23.),
                    false,
                    Action::Page(1),
                );
            }
        }
        if s.config.performance.show_perf_overlay {
            self.secondary(
                &format!(
                    "{:.0} FPS | {:.1} ms | {:.0} MB",
                    s.perf.current_fps, s.perf.frame_time_ms, s.perf.process_memory_mb
                ),
                Rect::xywh(self.width - 197., self.height - 28., 183., 20.),
                Font::Mono,
            );
        }
    }
}

fn outset(r: Rect, d: f32) -> Rect {
    Rect {
        left: r.left - d,
        right: r.right + d,
        top: r.top - d,
        bottom: r.bottom + d,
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
