use crate::{
    backdrop::ScreenRect,
    dcomp::{color, Font, GlassStyle, Graphics, Icon},
    geometry::Rect,
};
use windows::{
    core::{Interface, Result},
    Win32::{
        Graphics::Direct2D::{Common::D2D1_COLOR_F, ID2D1Geometry},
        System::SystemInformation::GetLocalTime,
    },
};
use xz_bridges::{system::format_rate_bps, MediaCommand};
use xz_core::{
    HomeModuleKind, NotchGeometry, NotchState, NotchTab, PeekModuleKind, PluginCardSnapshot,
    QuickTileKind, RuntimeSnapshot, TextRole, ThemeMode, UiNode,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Slot {
    Peek(usize),
    Column(usize),
    Tile(usize),
}
impl Slot {
    pub const COUNT: usize = PeekModuleKind::ALL.len() + 7;

    pub fn index(self) -> usize {
        match self {
            Self::Peek(i) => i,
            Self::Column(i) => PeekModuleKind::ALL.len() + i,
            Self::Tile(i) => PeekModuleKind::ALL.len() + 3 + i,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct SlotVisual {
    pub offset: (f32, f32),
    pub scale: f32,
    pub tilt: f32,
}

pub(crate) enum Action {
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

impl Action {
    pub fn tip(&self) -> Option<&'static str> {
        match self {
            Self::Tab(NotchTab::Home) => Some("主页"),
            Self::Tab(NotchTab::Notifications) => Some("通知中心"),
            Self::Tab(NotchTab::System) => Some("系统监控"),
            Self::Tab(NotchTab::Clipboard) => Some("剪贴板"),
            Self::Tab(NotchTab::Plugins) => Some("扩展插件"),
            Self::Pin => Some("置顶固定"),
            Self::Settings => Some("打开设置"),
            _ => None,
        }
    }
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
    pub mic_pulse: f32,
    pub backdrop: Option<(u64, ScreenRect)>,
    pub page: usize,
    pub slots: [SlotVisual; Slot::COUNT],
    pub lifted: Option<Slot>,
    pub hovered_tip: Option<(&'static str, Rect)>,
    pub unread: usize,
    pub drop_target: Option<Slot>,
    pub tab_slide: f32,
    pub press: [f32; 7],
    pub handle_hover: bool,
}

#[derive(Clone, Copy)]
enum Semantic {
    Home,
    Cpu,
    Gpu,
    Memory,
    Battery,
    Network,
    Disk,
    Notification,
}

impl Semantic {
    fn colors(self, theme: ThemeMode) -> (D2D1_COLOR_F, D2D1_COLOR_F) {
        let (dark, light, dark_ink, light_ink) = match self {
            Self::Home => (0x4F8BFF, 0x2563EB, 0x91BBFF, 0x1D4ED8),
            Self::Cpu => (0x38BDF8, 0x0284C7, 0x67D0FF, 0x075985),
            Self::Gpu => (0x818CF8, 0x4F46E5, 0xAAB1FF, 0x4338CA),
            Self::Memory => (0x60A5FA, 0x2563EB, 0x99C7FF, 0x1D4ED8),
            Self::Battery => (0x34D399, 0x059669, 0x56E0AD, 0x065F46),
            Self::Network => (0xFBBF24, 0xD97706, 0xFBBF24, 0x854D0E),
            Self::Disk => (0x2DD4BF, 0x0D9488, 0x5EEAD4, 0x115E59),
            Self::Notification => (0xFB7185, 0xE11D48, 0xFFA4B1, 0x9F1239),
        };
        if theme == ThemeMode::Light {
            (color(light, 1.), color(light_ink, 1.))
        } else {
            (color(dark, 1.), color(dark_ink, 1.))
        }
    }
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
                    0x1C1C22,
                    (p.glass_opacity + 0.10).min(0.98),
                    0.24,
                    0.05,
                    color(0xFFFFFF, 0.10),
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
        if s.media.is_playing || frame.unread > 0 {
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
            (geom.width, 42.)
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
            frame: Frame {
                hovered_tip: frame.hovered_tip.map(|(tip, rect)| {
                    (
                        tip,
                        Rect::xywh(
                            (rect.left - origin.left) / scale,
                            (rect.top - origin.top) / scale,
                            (rect.right - rect.left) / scale,
                            (rect.bottom - rect.top) / scale,
                        ),
                    )
                }),
                ..frame
            },
            scale,
        };
        if frame.state == NotchState::HoverPeek {
            canvas.peek(s, plugins);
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
    scale: f32,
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

    fn semantic(&self, role: Semantic) -> (D2D1_COLOR_F, D2D1_COLOR_F) {
        role.colors(self.frame.theme)
    }

    fn highlight(&self, rect: Rect, radius: f32, tint: D2D1_COLOR_F) {
        self.g.rounded(
            outset(rect, 2.),
            radius + 2.,
            D2D1_COLOR_F { a: 0.09, ..tint },
        );
        self.g
            .rounded(rect, radius, D2D1_COLOR_F { a: 0.18, ..tint });
        self.g
            .border(rect, radius, D2D1_COLOR_F { a: 0.55, ..tint }, false);
    }

    fn slot(&mut self, rect: Rect, radius: f32, slot: Slot, draw: impl FnOnce(&mut Self)) {
        if self.frame.drop_target == Some(slot) {
            self.highlight(rect, radius, self.semantic(Semantic::Home).0);
        }
        let v = self.frame.slots[slot.index()];
        // Offsets use window dp so they survive changes in the panel's content scale.
        let old = self.g.slot_transform(
            center(rect),
            (v.offset.0 / self.scale, v.offset.1 / self.scale),
            v.scale,
            v.tilt,
        );
        if self.frame.lifted == Some(slot) {
            let shadow = Rect::xywh(
                rect.left,
                rect.top + 3.,
                rect.right - rect.left,
                rect.bottom - rect.top,
            );
            self.g
                .rounded(outset(shadow, 2.), radius + 2., color(0x101218, 0.42));
            self.highlight(rect, radius, self.semantic(Semantic::Home).0);
        }
        draw(self);
        unsafe { self.g.ctx.SetTransform(&old) };
        self.hits.push(Hit {
            rect,
            action: Action::Slot(slot),
        });
    }

    fn peek(&mut self, s: &RuntimeSnapshot, cards: &[PluginCardSnapshot]) {
        use PeekModuleKind::*;
        let mut used = 0.;
        let mut slots = [(0, MiniMedia, 0.); PeekModuleKind::ALL.len()];
        let mut count = 0;
        let available = (self.width - 40.).max(0.);
        for (i, item) in s
            .config
            .personalization
            .peek_bar
            .items
            .iter()
            .enumerate()
            .take(Slot::COUNT - 7)
        {
            if !item.enabled || item.kind == Battery && s.system.battery_percent.is_none() {
                continue;
            }
            let w = match item.kind {
                MiniMedia => 96.,
                Waveform => 33.,
                Microphone => 22.,
                Battery => 38.,
                Cpu | Gpu | Memory => 68.,
                Network | DiskIo => 86.,
                Clock => 40.,
                PluginRings => 45.,
            };
            if used + w > available {
                break;
            }
            slots[count] = (i, item.kind, w);
            count += 1;
            used += w + 6.;
        }
        let slots = &mut slots[..count];
        if let Some((_, _, width)) = slots.iter_mut().find(|(_, kind, _)| *kind == MiniMedia) {
            *width += (available - used + 6.).clamp(0., 112.);
        }
        // Render the lifted module last so it stays above its neighbors.
        let mut lifted = None;
        let mut x = 20.;
        for &(i, kind, w) in slots.iter() {
            let r = Rect::xywh(x, 5., w, 32.);
            if self.frame.lifted == Some(Slot::Peek(i)) {
                lifted = Some((i, kind, r));
            } else {
                self.slot(r, 10., Slot::Peek(i), |c| c.peek_module(s, cards, kind, r));
            }
            x += w + 6.;
        }
        if let Some((i, kind, r)) = lifted {
            self.slot(r, 10., Slot::Peek(i), |c| c.peek_module(s, cards, kind, r));
        }
    }

    fn peek_module(
        &self,
        s: &RuntimeSnapshot,
        cards: &[PluginCardSnapshot],
        kind: PeekModuleKind,
        r: Rect,
    ) {
        use PeekModuleKind::*;
        let sys = &s.system;
        let (cx, cy) = center(r);
        let x = r.left;
        match kind {
            MiniMedia => {
                self.g.album(
                    Rect::xywh(x, 8., 26., 26.),
                    6.,
                    self.semantic(Semantic::Home).0,
                );
                let title = s
                    .media
                    .title
                    .lines()
                    .next()
                    .filter(|line| !line.is_empty())
                    .unwrap_or("等待播放");
                self.text(
                    title,
                    Rect::xywh(x + 32., 8., r.right - x - 32., 26.),
                    Font::Ui,
                    false,
                );
            }
            Waveform => {
                for (i, level) in self.frame.waveform.into_iter().enumerate() {
                    let h = 3. + 14. * level.clamp(0., 1.);
                    self.g.rounded(
                        Rect::xywh(x + 2. + i as f32 * 5.5, cy - h / 2., 2.5, h),
                        1.25,
                        self.semantic(Semantic::Home).1,
                    );
                }
            }
            Microphone => {
                let (icon, ink) = if sys.mic_muted {
                    (Icon::MicMuted, self.semantic(Semantic::Notification).1)
                } else if sys.mic_active {
                    let (tint, ink) = self.semantic(Semantic::Network);
                    let alpha = 0.1 + 0.15 * self.frame.mic_pulse;
                    self.g.rounded(
                        Rect::xywh(cx - 10., cy - 10., 20., 20.),
                        10.,
                        D2D1_COLOR_F { a: alpha, ..tint },
                    );
                    (Icon::Microphone, ink)
                } else {
                    (Icon::Microphone, self.p.secondary)
                };
                self.g.symbol(icon, cx, cy, 0.9, ink);
            }
            Battery => {
                let pct = sys.battery_percent.unwrap_or_default();
                self.hardware_ring(
                    (x + 14., cy),
                    12.,
                    Some(f32::from(pct)),
                    &format!("{pct}%"),
                    Semantic::Battery,
                );
                if sys.battery_charging {
                    self.g.symbol(
                        Icon::BatteryBolt,
                        r.right - 5.,
                        cy,
                        0.56,
                        self.semantic(Semantic::Battery).1,
                    );
                }
            }
            Cpu | Gpu | Memory => {
                let (label, pct, detail, role) = match kind {
                    Cpu => (
                        "C",
                        Some(sys.cpu_percent),
                        format!("{:.1}GHz", sys.cpu_freq_ghz),
                        Semantic::Cpu,
                    ),
                    Gpu => (
                        "G",
                        sys.gpu_percent,
                        format!("{:.1}G", sys.gpu_vram_used_gb),
                        Semantic::Gpu,
                    ),
                    _ => (
                        "M",
                        Some(sys.memory_percent),
                        format!("{:.1}G", sys.memory_used_gb),
                        Semantic::Memory,
                    ),
                };
                self.hardware_ring((x + 12., cy), 10., pct, label, role);
                let value = percent(pct);
                self.metric_pair(
                    Rect::xywh(x + 27., cy - 14., r.right - x - 27., 28.),
                    [&value, &detail],
                );
            }
            Network | DiskIo => self.rates(s, r, kind == Network),
            Clock => {
                let t = unsafe { GetLocalTime() };
                self.text(
                    &format!("{:02}:{:02}", t.wHour, t.wMinute),
                    r,
                    Font::Mono,
                    true,
                );
            }
            PluginRings => {
                for (i, card) in cards.iter().take(3).enumerate() {
                    let (fraction, ink) = if card.enabled {
                        (
                            1.,
                            self.semantic([Semantic::Gpu, Semantic::Cpu, Semantic::Battery][i])
                                .1,
                        )
                    } else {
                        (0., self.p.secondary)
                    };
                    self.g.ring(
                        (x + 7. + i as f32 * 14., cy),
                        4.4,
                        fraction,
                        self.p.secondary,
                        ink,
                    );
                }
            }
        }
    }

    fn hardware_ring(
        &self,
        at: (f32, f32),
        radius: f32,
        pct: Option<f32>,
        label: &str,
        role: Semantic,
    ) {
        let ink = self.semantic(role).1;
        self.g.ring(
            at,
            radius,
            pct.unwrap_or(0.) / 100.,
            D2D1_COLOR_F { a: 0.25, ..ink },
            ink,
        );
        self.g.text(
            label,
            Rect::xywh(at.0 - radius - 1., at.1 - 9., 2. * radius + 2., 18.),
            if radius <= 12. {
                Font::MicroMono
            } else {
                Font::Mono
            },
            ink,
            true,
        );
    }

    fn metric_pair(&self, r: Rect, values: [&str; 2]) {
        let cy = center(r).1;
        for (i, value) in values.into_iter().enumerate() {
            self.text(
                value,
                Rect::xywh(r.left, cy - 14. + i as f32 * 14., r.right - r.left, 14.),
                if r.right - r.left < 66. {
                    Font::MicroMono
                } else {
                    Font::Mono
                },
                false,
            );
        }
    }

    fn rates(&self, s: &RuntimeSnapshot, r: Rect, network: bool) {
        let sys = &s.system;
        let (first, second, role) = if network {
            (sys.upload_bps, sys.download_bps, Semantic::Network)
        } else {
            (sys.disk_read_bps, sys.disk_write_bps, Semantic::Disk)
        };
        let ink = self.semantic(role).1;
        let cy = center(r).1;
        self.metric_pair(
            Rect {
                left: r.left + 18.,
                ..r
            },
            [&format_rate_bps(first), &format_rate_bps(second)],
        );
        if network {
            self.g.symbol(Icon::NetUp, r.left + 8., cy - 7., 0.65, ink);
            self.g
                .symbol(Icon::NetDown, r.left + 8., cy + 7., 0.65, ink);
        } else {
            self.g.symbol(Icon::DiskDrive, r.left + 4., cy, 0.44, ink);
            for (i, label) in ["R", "W"].into_iter().enumerate() {
                self.g.text(
                    label,
                    Rect::xywh(r.left + 9., cy - 14. + i as f32 * 14., 8., 14.),
                    Font::Mono,
                    ink,
                    true,
                );
            }
        }
    }

    fn panel(&mut self, s: &RuntimeSnapshot, cards: &[PluginCardSnapshot], page: usize) {
        let tabs = [
            (NotchTab::Home, Icon::Home, Semantic::Home),
            (
                NotchTab::Notifications,
                Icon::Notifications,
                Semantic::Notification,
            ),
            (NotchTab::System, Icon::System, Semantic::Cpu),
            (NotchTab::Clipboard, Icon::Clipboard, Semantic::Network),
            (NotchTab::Plugins, Icon::Plugins, Semantic::Gpu),
        ];
        let nav = |i: f32| Rect::xywh(16. + i * 43., 10., 38., 30.);
        let t = self.frame.tab_slide.clamp(0., 4.);
        let active_color = self.semantic(tabs[s.active_tab as usize].2).0;
        self.highlight(nav(t), 10., active_color);
        for (i, (tab, icon, role)) in tabs.into_iter().enumerate() {
            let rect = nav(i as f32);
            let (x, y) = center(rect);
            self.g.symbol(icon, x, y, 1., self.semantic(role).1);
            if tab == NotchTab::Notifications && self.frame.unread > 0 {
                let badge = Rect::xywh(x + 8., y - 13., 6., 6.);
                self.g.rounded(outset(badge, 1.), 4., self.p.ink);
                self.g.rounded(badge, 3., self.semantic(role).1);
            }
            self.hits.push(Hit {
                rect,
                action: Action::Tab(tab),
            });
        }
        for (i, (icon, role, action)) in [
            (Icon::Pin, Semantic::Disk, Action::Pin),
            (Icon::Settings, Semantic::Home, Action::Settings),
        ]
        .into_iter()
        .enumerate()
        {
            let rect = Rect::xywh(self.width - 97. + i as f32 * 43., 10., 38., 30.);
            if i == 0 && s.toggles.pinned {
                self.highlight(rect, 10., self.semantic(role).0);
            }
            let (x, y) = center(rect);
            self.g.symbol(icon, x, y, 1., self.semantic(role).1);
            self.hits.push(Hit { rect, action });
        }
        match s.active_tab {
            NotchTab::Home => self.home(s),
            NotchTab::Notifications => self.notifications(s, page),
            NotchTab::System => self.system(s),
            NotchTab::Clipboard => self.clipboard(s, page),
            NotchTab::Plugins => self.plugins(cards, page),
        }
        self.footer(s, cards, page);
        if let Some((tip, rect)) = self.frame.hovered_tip {
            let w = tip.chars().count() as f32 * 14. + 16.;
            let x = (center(rect).0 - w * 0.5).clamp(8., self.width - w - 8.);
            let r = Rect::xywh(x, rect.bottom + 4., w, 24.);
            self.g.rounded(outset(r, 2.), 10., color(0x101218, 0.28));
            self.g.rounded(r, 8., color(0x232631, 0.98));
            self.g.border(r, 8., color(0xFFFFFF, 0.18), false);
            self.g.text(tip, r, Font::Ui, color(0xF4F6FA, 1.), true);
        }
    }

    fn home(&mut self, s: &RuntimeSnapshot) {
        let width = (self.width - 52.) / 3.;
        for lifted_pass in [false, true] {
            for (i, module) in s
                .config
                .personalization
                .home_layout
                .columns
                .into_iter()
                .enumerate()
            {
                let slot = Slot::Column(i);
                if (self.frame.lifted == Some(slot)) != lifted_pass {
                    continue;
                }
                let r = Rect::xywh(14. + i as f32 * (width + 12.), 52., width, 192.);
                self.slot(r, 16., slot, |c| {
                    c.well(r, 16.);
                    c.g.border(r, 16., c.p.border, false);
                    match module {
                        HomeModuleKind::Media => c.media(s, r),
                        HomeModuleKind::ClockTelemetry => c.clock(s, r),
                        HomeModuleKind::QuickTiles => c.tiles(s, r),
                    }
                });
            }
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
        if d > 0. {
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
            self.hits.push(Hit {
                rect,
                action: Action::Media(cmd),
            });
        }
    }
    fn clock(&self, s: &RuntimeSnapshot, r: Rect) {
        let t = unsafe { GetLocalTime() };
        let w = r.right - r.left;
        self.text(
            &format!("{:02}:{:02}", t.wHour, t.wMinute),
            Rect::xywh(r.left, 61., w, 51.),
            Font::Clock,
            true,
        );
        self.g.text(
            &format!("{:04}.{:02}.{:02}", t.wYear, t.wMonth, t.wDay),
            Rect::xywh(r.left, 110., w, 18.),
            Font::Mono,
            self.p.secondary,
            true,
        );
        self.hardware(s, Rect::xywh(r.left + 6., 134., w - 12., 63.), false);
        let half = w * 0.5;
        self.rates(s, Rect::xywh(r.left + 5., 204., half - 6., 28.), true);
        self.rates(s, Rect::xywh(r.left + half, 204., half - 5., 28.), false);
    }

    fn hardware(&self, s: &RuntimeSnapshot, r: Rect, large: bool) {
        let stats = &s.system;
        let count = if stats.battery_percent.is_some() {
            4
        } else {
            3
        };
        let w = (r.right - r.left) / count as f32;
        let radius = if large { 23. } else { 11. };
        for (i, (label, pct, detail, role)) in [
            (
                "CPU",
                Some(stats.cpu_percent),
                format!("{:.1} GHz", stats.cpu_freq_ghz),
                Semantic::Cpu,
            ),
            (
                "GPU",
                stats.gpu_percent,
                format!("{:.1} GB", stats.gpu_vram_used_gb),
                Semantic::Gpu,
            ),
            (
                "RAM",
                Some(stats.memory_percent),
                format!("{:.1} GB", stats.memory_used_gb),
                Semantic::Memory,
            ),
            (
                "BAT",
                stats.battery_percent.map(f32::from),
                if stats.battery_charging {
                    "充电中".into()
                } else {
                    String::new()
                },
                Semantic::Battery,
            ),
        ]
        .into_iter()
        .take(count)
        .enumerate()
        {
            let x = r.left + w * (i as f32 + 0.5);
            let cy = r.top + radius + 5.;
            let value = percent(pct);
            self.hardware_ring(
                (x, cy),
                radius,
                pct,
                if large { &value } else { label },
                role,
            );
            let rect = Rect::xywh(x - w / 2., cy + radius + 4., w, 16.);
            if large {
                self.text(label, rect, Font::Mono, true);
                self.text(
                    &detail,
                    Rect::xywh(rect.left, rect.bottom + 2., w, 16.),
                    Font::Mono,
                    true,
                );
            } else {
                self.text(&value, rect, Font::MicroMono, true);
            }
        }
    }

    fn tiles(&mut self, s: &RuntimeSnapshot, card: Rect) {
        let w = (card.right - card.left - 30.) / 2.;
        let h = 81.;
        for lifted_pass in [false, true] {
            for (i, kind) in s
                .config
                .personalization
                .home_layout
                .quick_tiles
                .into_iter()
                .enumerate()
            {
                let slot = Slot::Tile(i);
                if (self.frame.lifted == Some(slot)) != lifted_pass {
                    continue;
                }
                let (on, role, action) = match kind {
                    QuickTileKind::HoverExpand => {
                        (s.toggles.hover_expand, Semantic::Home, Action::ToggleHover)
                    }
                    QuickTileKind::ClickThrough => (
                        s.toggles.click_through,
                        Semantic::Disk,
                        Action::ToggleClickThrough,
                    ),
                    QuickTileKind::Mute => (s.toggles.muted, Semantic::Notification, Action::Mute),
                    QuickTileKind::FocusMode => {
                        (s.toggles.focus_mode, Semantic::Gpu, Action::Focus)
                    }
                };
                let rect = Rect::xywh(
                    card.left + 10. + (i % 2) as f32 * (w + 10.),
                    62. + (i / 2) as f32 * (h + 10.),
                    w,
                    h,
                );
                self.hits.push(Hit { rect, action });
                self.slot(rect, 14., slot, |c| {
                    let (x, y) = center(rect);
                    let (tint, ink) = c.semantic(role);
                    let scale = c.frame.press[i + 3];
                    let surface =
                        Rect::xywh(x - w * scale / 2., y - h * scale / 2., w * scale, h * scale);
                    if on {
                        c.highlight(surface, 14., tint);
                    } else {
                        c.g.rounded(surface, 14., c.p.border);
                        c.g.border(surface, 14., c.p.border, false);
                    }
                    c.g.tile_icon(kind, x, y - 5., 1.65 * scale, ink);
                    c.g.rounded(
                        Rect::xywh(x - 2.5, y + 23., 5., 5.),
                        2.5,
                        if on { ink } else { c.p.secondary },
                    );
                });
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
        let hardware = Rect::xywh(17., 55., self.width - 34., 111.);
        self.well(hardware, 14.);
        self.hardware(s, Rect::xywh(25., 65., self.width - 50., 100.), true);
        let width = (self.width - 46.) / 2.;
        for (i, (label, network)) in [("网络", true), ("磁盘", false)].into_iter().enumerate() {
            let x = 17. + i as f32 * (width + 12.);
            self.well(Rect::xywh(x, 176., width, 66.), 12.);
            self.secondary(label, Rect::xywh(x + 12., 183., width - 24., 19.), Font::Ui);
            self.rates(s, Rect::xywh(x + 12., 205., width - 24., 28.), network);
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

pub(crate) fn center(r: Rect) -> (f32, f32) {
    ((r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5)
}

fn percent(pct: Option<f32>) -> String {
    pct.map_or_else(|| "--".into(), |value| format!("{value:.0}%"))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semantic_ink_meets_contrast_on_reference_glass_and_active_wells() {
        let luminance = |c: D2D1_COLOR_F| {
            [c.r, c.g, c.b]
                .into_iter()
                .zip([0.2126, 0.7152, 0.0722])
                .map(|(v, weight)| {
                    weight
                        * if v <= 0.04045 {
                            v / 12.92
                        } else {
                            ((v + 0.055) / 1.055).powf(2.4)
                        }
                })
                .sum::<f32>()
        };
        let blend = |base: D2D1_COLOR_F, tint: D2D1_COLOR_F, alpha: f32| D2D1_COLOR_F {
            r: base.r + (tint.r - base.r) * alpha,
            g: base.g + (tint.g - base.g) * alpha,
            b: base.b + (tint.b - base.b) * alpha,
            a: 1.,
        };
        for (theme, base, well, alpha) in [
            (ThemeMode::Light, 0xEEF0F5, 0xFFFFFF, 0.62),
            (ThemeMode::Dark, 0x1C1C22, 0xFFFFFF, 0.10),
            (ThemeMode::PureBlack, 0x000000, 0x161922, 0.72),
            (ThemeMode::PureBlackGlass, 0x000000, 0x161922, 0.72),
        ] {
            let base = color(base, 1.);
            let well = blend(base, color(well, 1.), alpha);
            for role in [
                Semantic::Home,
                Semantic::Cpu,
                Semantic::Gpu,
                Semantic::Memory,
                Semantic::Battery,
                Semantic::Network,
                Semantic::Disk,
                Semantic::Notification,
            ] {
                let (tint, ink) = role.colors(theme);
                for surface in [base, well, blend(base, tint, 0.18), blend(well, tint, 0.18)] {
                    let (a, b) = (luminance(surface), luminance(ink));
                    let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                    assert!(ratio >= 4.5, "contrast {ratio:.2} in {theme:?}");
                }
            }
        }
    }
}
