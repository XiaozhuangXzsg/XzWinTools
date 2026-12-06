use crate::{
    backdrop::ScreenRect,
    dcomp::{color, Font, GlassStyle, Graphics, Icon},
    geometry::Rect,
};
use windows::{
    core::{Interface, Result},
    Win32::{
        Foundation::{BOOL, FILETIME, SYSTEMTIME},
        Graphics::Direct2D::{Common::D2D1_COLOR_F, ID2D1Geometry},
        System::SystemInformation::GetLocalTime,
    },
};
use xz_bridges::{
    lyrics::{active_lyric_index, track_key},
    system::format_rate_bps,
    MediaCommand,
};
use xz_core::{
    AudioDeviceKind, HomeModuleKind, LyricsStatus, MediaVisualEffect, NotchGeometry, NotchState,
    NotchTab, NotificationEntry, PeekModuleKind, PluginCardSnapshot, QuickTileKind,
    RuntimeSnapshot, TextRole, ThemeMode, UiNode, WorkbenchView,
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
    TabScrub,
    ToggleLyrics,
    TogglePeekPin,
    CycleSession(isize),
    SelectSession(usize),
    CycleSleepTimer,
    ToggleAudioOutputs,
    AudioList(f32),
    AudioOutputIndex(usize),
    ActivateMediaSource,
    Pin,
    Settings,
    MarkAllRead,
    Media(MediaCommand),
    Seek,
    SeekTo(f64),
    ToggleHover,
    ToggleClickThrough,
    Mute,
    Focus,
    Copy(String),
    Page(isize),
    #[allow(dead_code)] // Emitted by Batch 2 workbench and HUD controls.
    WorkbenchView(WorkbenchView),
    #[allow(dead_code)]
    PomodoroStartPause,
    #[allow(dead_code)]
    PomodoroReset,
    #[allow(dead_code)]
    PomodoroPreset(u16),
    #[allow(dead_code)]
    ShelfOpen(usize),
    #[allow(dead_code)]
    ShelfReveal(usize),
    #[allow(dead_code)]
    ShelfRemove(usize),
    #[allow(dead_code)]
    NoteAddQuick,
    #[allow(dead_code)]
    NoteToggle(usize),
    #[allow(dead_code)]
    NoteRemove(usize),
    #[allow(dead_code)]
    CopyOtp(String),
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

pub(crate) const TABS: [NotchTab; 5] = [
    NotchTab::Home,
    NotchTab::Notifications,
    NotchTab::System,
    NotchTab::Clipboard,
    NotchTab::Plugins,
];
pub(crate) const CLIPBOARD_ROW_HEIGHT: f32 = 48.;

pub(crate) fn tab_rects(width: f32, slide: f32, lyrics_mode: bool) -> [Rect; TABS.len()] {
    let mut left = if lyrics_mode { width / 2. - 60. } else { 16. };
    std::array::from_fn(|i| {
        let weight = (1. - (i as f32 - slide).abs()).max(0.);
        let width = if lyrics_mode { 24. } else { 36. + 48. * weight };
        let rect = Rect::xywh(left, 10., width, 30.);
        left += width + if lyrics_mode { 0. } else { 4. };
        rect
    })
}

pub(crate) fn push_tab_strip(hits: &mut Vec<Hit>, rects: [Rect; TABS.len()]) {
    hits.extend(TABS.into_iter().zip(rects).map(|(tab, rect)| Hit {
        rect,
        action: Action::Tab(tab),
    }));
    hits.push(Hit {
        rect: Rect {
            right: rects[TABS.len() - 1].right,
            ..rects[0]
        },
        action: Action::TabScrub,
    });
}

pub(crate) struct MediaControls {
    area: Rect,
    seek: Rect,
    transport: [Rect; 3],
    lyrics: Option<Rect>,
    sleep_timer: Option<Rect>,
    audio_outputs: Option<Rect>,
    mute: Option<Rect>,
}

impl MediaControls {
    pub fn new(area: Rect, expanded: bool) -> Self {
        let x = area.left + if expanded { 16. } else { 12. };
        let w = (area.right - x - if expanded { 16. } else { 12. }).max(110.);
        let slot_at = |center_x: f32, cy: f32, bw: f32, bh: f32| {
            Rect::xywh(center_x - bw / 2., cy - bh / 2., bw, bh)
        };
        let transport = if expanded {
            let cx = x + w * 0.5;
            let gap = (w * 0.24).clamp(42., 62.);
            [-gap, 0., gap].map(|dx| slot_at(cx + dx, 192., 36., 36.))
        } else {
            [0.20, 0.50, 0.80]
                .map(|fraction| slot_at(x + w * fraction, 198., 34_f32.min(w * 0.28), 34.))
        };
        Self {
            area,
            seek: Rect::xywh(x, if expanded { 140. } else { 146. }, w, 18.),
            transport,
            lyrics: expanded.then(|| slot_at(x + w * 0.16, 232., 34., 28.)),
            sleep_timer: expanded.then(|| slot_at(x + w * 0.387, 232., 34., 28.)),
            audio_outputs: expanded.then(|| slot_at(x + w * 0.613, 232., 34., 28.)),
            mute: expanded.then(|| slot_at(x + w * 0.84, 232., 34., 28.)),
        }
    }

    pub fn push_hits(&self, hits: &mut Vec<Hit>, seekable: bool) {
        if seekable {
            hits.push(Hit {
                rect: self.seek,
                action: Action::Seek,
            });
        }
        for (rect, command) in self.transport.into_iter().zip([
            MediaCommand::Previous,
            MediaCommand::TogglePlayPause,
            MediaCommand::Next,
        ]) {
            hits.push(Hit {
                rect,
                action: Action::Media(command),
            });
        }
        if let Some(rect) = self.sleep_timer {
            hits.push(Hit {
                rect,
                action: Action::CycleSleepTimer,
            });
        }
        if let Some(rect) = self.audio_outputs {
            hits.push(Hit {
                rect,
                action: Action::ToggleAudioOutputs,
            });
        }
        if let Some(rect) = self.mute {
            hits.push(Hit {
                rect,
                action: Action::Mute,
            });
        }
        // Keep the catch-all after every transport action. The column slot can still be held.
        hits.push(Hit {
            rect: self.area,
            action: Action::ToggleLyrics,
        });
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Frame {
    pub state: NotchState,
    pub bounds: Rect,
    pub opacity: f32,
    pub dpi_scale: f32,
    pub theme: ThemeMode,
    pub liquid_light: bool,
    pub specular_glint: bool,
    pub pointer: Option<(f32, f32)>,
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
    pub lyrics_mode: bool,
    pub lyrics_blend: f32,
    pub audio_pane: bool,
    pub immersive_music: bool,
    pub peek_pinned: bool,
    pub seek_preview: Option<f32>,
    pub audio_scroll: f32,
    pub clipboard_scroll: f32,
    pub audio_drag_index: Option<usize>,
    pub lyric_index: Option<usize>,
    pub lyric_scroll: f32,
    pub lyric_pop: f32,
    pub aurora_phase: f32,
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
    fn colors(self, light_surface: bool) -> (D2D1_COLOR_F, D2D1_COLOR_F) {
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
        if light_surface {
            (color(light, 1.), color(light_ink, 1.))
        } else {
            (color(dark, 1.), color(dark_ink, 1.))
        }
    }
}

struct Palette {
    glass: GlassStyle,
    light: bool,
    border: D2D1_COLOR_F,
    well: D2D1_COLOR_F,
    ink: D2D1_COLOR_F,
    secondary: D2D1_COLOR_F,
    accent: D2D1_COLOR_F,
}

impl Palette {
    fn new(s: &RuntimeSnapshot, theme: ThemeMode, liquid_light: bool) -> Self {
        let p = &s.config.personalization;
        let accent = p
            .accent_hex
            .strip_prefix('#')
            .filter(|s| s.len() == 6)
            .and_then(|s| u32::from_str_radix(s, 16).ok())
            .unwrap_or(0x3B82F6);
        if theme == ThemeMode::LiquidGlass {
            let (tint, rim_top, rim_bottom, bevel_top, glint, well, ink, secondary) =
                if liquid_light {
                    (
                        color(0xF4F8FF, (p.glass_opacity * 0.62).clamp(0.32, 0.68)),
                        0.94,
                        0.45,
                        color(0x38BDF8, 0.30),
                        0.32,
                        0.58,
                        0x0B1220,
                        0x334155,
                    )
                } else {
                    (
                        color(0x0F1522, (p.glass_opacity * 0.58).clamp(0.28, 0.62)),
                        0.78,
                        0.24,
                        color(0xBAE6FD, 0.42),
                        0.20,
                        0.11,
                        0xF8FAFC,
                        0xCBD5E1,
                    )
                };
            Self {
                glass: GlassStyle {
                    is_liquid: true,
                    light: liquid_light,
                    refraction: p.glass_refraction,
                    tint,
                    outline: color(0x101218, if liquid_light { 0.16 } else { 0.28 }),
                    rim_top: color(0xFFFFFF, rim_top),
                    rim_bottom: color(0xFFFFFF, rim_bottom),
                    bevel_top,
                    bevel_bottom: D2D1_COLOR_F {
                        a: 0.06,
                        ..bevel_top
                    },
                    glint_color: color(0xFFFFFF, glint),
                },
                light: liquid_light,
                border: color(if liquid_light { 0x0F172A } else { 0xFFFFFF }, 0.12),
                well: color(0xFFFFFF, well),
                ink: color(ink, 1.),
                secondary: color(secondary, 1.),
                accent: color(accent, 1.),
            }
        } else if theme == ThemeMode::Light {
            Self {
                light: true,
                glass: GlassStyle {
                    light: true,
                    tint: color(0xEEF0F5, (p.glass_opacity + 0.10).min(0.98)),
                    outline: color(0x101218, 0.16),
                    rim_top: color(0xFFFFFF, 0.78),
                    rim_bottom: color(0xFFFFFF, 0.24),
                    ..GlassStyle::default()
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
                    color(0xFFFFFF, 0.085),
                ),
                ThemeMode::Light | ThemeMode::LiquidGlass => unreachable!(),
            };
            Self {
                light: false,
                glass: GlassStyle {
                    tint: color(tint, opacity),
                    outline: color(0x101218, 0.28),
                    rim_top: color(0xFFFFFF, rim_top),
                    rim_bottom: color(0xFFFFFF, rim_bottom),
                    ..GlassStyle::default()
                },
                border: color(
                    0xFFFFFF,
                    if matches!(theme, ThemeMode::Auto | ThemeMode::Dark) {
                        0.12
                    } else {
                        0.07
                    },
                ),
                well,
                ink: color(0xF4F6FA, 1.),
                secondary: color(0xA1A9B8, 1.),
                accent: color(accent, 1.),
            }
        }
    }

    fn semantic(&self, role: Semantic) -> (D2D1_COLOR_F, D2D1_COLOR_F) {
        let (tint, ink) = role.colors(self.light);
        let ink = if self.glass.is_liquid && !self.light && matches!(role, Semantic::Gpu) {
            color(0xB8BEFF, 1.)
        } else {
            ink
        };
        (tint, ink)
    }

    fn lyric_ink(&self, emphasis: f32) -> D2D1_COLOR_F {
        // Secondary text provides a contrast floor for dimmed lyrics.
        let mix = |quiet, strong| quiet + (strong - quiet) * emphasis;
        D2D1_COLOR_F {
            r: mix(self.secondary.r, self.ink.r),
            g: mix(self.secondary.g, self.ink.g),
            b: mix(self.secondary.b, self.ink.b),
            a: 1.,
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
    let p = Palette::new(s, frame.theme, frame.liquid_light);
    let rect = frame.bounds;
    let (path, rim) = graphics.shell_paths(rect, geom, frame.tilt)?;
    let mask: ID2D1Geometry = path.cast()?;
    graphics.glass_layered(
        (&path, &rim),
        &p.glass,
        rect,
        frame.pointer.filter(|_| frame.specular_glint),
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
            let y = (rect.top + rect.bottom) * 0.5;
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
            rect.top + center_y + frame.reveal_y,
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
                pointer: frame
                    .pointer
                    .map(|(x, y)| ((x - origin.left) / scale, (y - origin.top) / scale)),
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

const AUDIO_VISIBLE_ROWS: usize = 4;
const AUDIO_ROW_HEIGHT: f32 = 36.;

pub(crate) fn max_audio_scroll(s: &RuntimeSnapshot) -> f32 {
    s.audio_outputs.len().saturating_sub(AUDIO_VISIBLE_ROWS) as f32
}

pub(crate) fn pages(s: &RuntimeSnapshot, cards: &[PluginCardSnapshot]) -> usize {
    match s.active_tab {
        NotchTab::Notifications => s.notifications.len().div_ceil(4),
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
        self.well_fill(rect, radius, self.p.well);
    }

    fn well_fill(&self, rect: Rect, radius: f32, fill: D2D1_COLOR_F) {
        if self.p.glass.is_liquid {
            self.g.liquid_capsule(
                rect,
                radius,
                fill,
                self.p.glass.rim_top,
                self.p.glass.rim_bottom,
            );
        } else {
            self.g.rounded(rect, radius, fill);
        }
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
        self.p.semantic(role)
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
        let pin_hit = Rect::xywh(self.width - 30., 6., 24., 30.);
        self.hits.push(Hit {
            rect: pin_hit,
            action: Action::TogglePeekPin,
        });
        let show_pin = self
            .frame
            .pointer
            .is_some_and(|(px, _)| px >= self.width - 54.);
        if show_pin {
            let hovered = self
                .frame
                .pointer
                .is_some_and(|(px, py)| pin_hit.contains(px, py));
            if hovered || self.frame.peek_pinned {
                self.g.rounded(
                    Rect::xywh(self.width - 28., 11., 20., 20.),
                    10.,
                    D2D1_COLOR_F {
                        a: if self.frame.peek_pinned { 0.16 } else { 0.08 },
                        ..self.p.ink
                    },
                );
            }
            self.g.symbol(
                Icon::Pin,
                self.width - 18.,
                21.,
                0.68,
                if self.frame.peek_pinned {
                    self.p.ink
                } else {
                    self.p.secondary
                },
            );
        }
        if self.frame.peek_pinned {
            self.g.rounded(
                Rect::xywh(self.width * 0.5 - 6., 38., 12., 2.),
                1.,
                D2D1_COLOR_F {
                    a: 0.34,
                    ..self.p.ink
                },
            );
        }
        if self.frame.immersive_music {
            self.g
                .album(Rect::xywh(18., 8., 26., 26.), 7., color(0xFFFFFF, 0.08));
            let controls_right = self.width - if show_pin { 32. } else { 18. };
            let controls_left = controls_right - 88.;
            let commands = [
                MediaCommand::Previous,
                MediaCommand::TogglePlayPause,
                MediaCommand::Next,
            ];
            for (i, command) in commands.into_iter().enumerate() {
                let rect = Rect::xywh(controls_left + i as f32 * 30., 7., 28., 28.);
                let (cx, cy) = center(rect);
                self.control_surface(rect, 0.94, self.p.ink, false);
                self.g
                    .playback_icon(i, s.media.is_playing, cx, cy, 0.80, self.p.ink);
                self.hits.push(Hit {
                    rect,
                    action: Action::Media(command),
                });
            }
            let (_, lines) = current_lyrics(s);
            let active = active_lyric_index(lines, lyric_position_ms(s));
            let (clean_title, _) =
                xz_core::clean_media_metadata(&s.media.title, &s.media.artist, &s.media.source_app);
            let label = active
                .map(|i| lines[i].text.as_str())
                .filter(|t| !t.is_empty())
                .unwrap_or(if clean_title.is_empty() {
                    "正在聆听"
                } else {
                    clean_title.as_str()
                });
            let pop = self.frame.lyric_pop;
            let text_left = 54.;
            let text_w = (controls_left - text_left - 10.).max(40.);
            self.g.text_scaled(
                label,
                Rect::xywh(text_left, 6. + (1. - pop) * 1.5, text_w, 30.),
                Font::Ui,
                D2D1_COLOR_F {
                    a: 0.88 + 0.12 * pop,
                    ..self.p.ink
                },
                true,
                1.0 + 0.025 * pop,
            );
            return;
        }
        let mut used = 0.;
        let mut slots = [(0, MiniMedia, 0.); PeekModuleKind::ALL.len()];
        let mut count = 0;
        let available = (self.width - 44.).max(0.);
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
                Pomodoro | BluetoothBattery | Privacy => continue,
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
            let r = Rect::xywh(x, 4., w, 34.);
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
            Pomodoro | BluetoothBattery | Privacy => {}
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
                Rect::xywh(r.left, cy - 18. + i as f32 * 18., r.right - r.left, 18.),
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
            self.g.symbol(Icon::NetUp, r.left + 8., cy - 9., 0.65, ink);
            self.g
                .symbol(Icon::NetDown, r.left + 8., cy + 9., 0.65, ink);
        } else {
            self.g.symbol(Icon::DiskDrive, r.left + 4., cy, 0.44, ink);
            for (i, label) in ["R", "W"].into_iter().enumerate() {
                self.g.text(
                    label,
                    Rect::xywh(r.left + 9., cy - 18. + i as f32 * 18., 9., 18.),
                    Font::MicroMono,
                    ink,
                    true,
                );
            }
        }
    }

    fn panel(&mut self, s: &RuntimeSnapshot, cards: &[PluginCardSnapshot], page: usize) {
        let t = self.frame.tab_slide.clamp(0., 4.);
        let lyrics_mode = self.frame.lyrics_mode && s.active_tab == NotchTab::Home;
        let rects = tab_rects(self.width, t, lyrics_mode);
        let light = self.p.light;
        let frosted = if light {
            color(0x0F172A, 0.10)
        } else {
            color(0xFFFFFF, 0.16)
        };
        let rim = color(0xFFFFFF, if light { 0.58 } else { 0.24 });
        let blend = self.frame.lyrics_blend.clamp(0., 1.);
        let header = Rect::xywh(0., 0., self.width, 48.);
        self.fading_content(header, 1. - blend, false, |c| {
            c.navigation_tabs(s, t, tab_rects(c.width, t, false), frosted, rim);
        });
        self.fading_content(header, blend, false, |c| {
            c.lyrics_header(s, tab_rects(c.width, t, true));
        });
        push_tab_strip(self.hits, rects);
        for (i, (icon, action)) in [(Icon::Pin, Action::Pin), (Icon::Settings, Action::Settings)]
            .into_iter()
            .enumerate()
        {
            let rect = Rect::xywh(self.width - 85. + i as f32 * 38., 10., 34., 30.);
            let (x, y) = center(rect);
            if (i == 0 && s.toggles.pinned)
                || self
                    .frame
                    .hovered_tip
                    .is_some_and(|(tip, _)| Some(tip) == action.tip())
            {
                let highlight = Rect::xywh(x - 15., y - 15., 30., 30.);
                self.g.rounded(highlight, 15., frosted);
                self.g.border(outset(highlight, -0.7), 14.3, rim, false);
            }
            self.g.symbol(icon, x, y, 1., self.p.ink);
            self.hits.push(Hit { rect, action });
        }
        let body = Rect::xywh(0., 48., self.width, self.height - 48.);
        self.fading_content(body, 1. - blend, !lyrics_mode, |c| match s.active_tab {
            NotchTab::Home => c.home(s),
            NotchTab::Notifications => c.notifications(s, page),
            NotchTab::System => c.system(s),
            NotchTab::Clipboard => c.clipboard(s),
            NotchTab::Plugins => c.plugins(cards, page),
            NotchTab::Workbench => c.empty("效率工作台"),
        });
        self.fading_content(body, blend, lyrics_mode, |c| c.full_span_lyrics(s));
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

    fn fading_content(
        &mut self,
        rect: Rect,
        opacity: f32,
        hit_test: bool,
        draw: impl FnOnce(&mut Self),
    ) {
        if opacity == 0. {
            return;
        }
        let hit_count = self.hits.len();
        if opacity < 1. {
            self.g.fade_layer(rect, opacity);
        }
        draw(self);
        if opacity < 1. {
            self.g.pop();
        }
        if !hit_test {
            self.hits.truncate(hit_count);
        }
    }

    fn navigation_tabs(
        &self,
        s: &RuntimeSnapshot,
        slide: f32,
        rects: [Rect; TABS.len()],
        frosted: D2D1_COLOR_F,
        rim: D2D1_COLOR_F,
    ) {
        let pill = Rect::xywh(16. + slide * 40., 10., 84., 30.);
        if self.p.glass.is_liquid {
            self.well(pill, 15.);
        } else {
            self.g.rounded(pill, 15., frosted);
            self.g.border(outset(pill, -0.7), 14.3, rim, false);
        }
        for (i, ((icon, label), rect)) in [
            (Icon::Home, "主页"),
            (Icon::Notifications, "消息"),
            (Icon::System, "系统"),
            (Icon::Clipboard, "剪贴板"),
            (Icon::Plugins, "插件"),
        ]
        .into_iter()
        .zip(rects)
        .enumerate()
        {
            let weight = (1. - (i as f32 - slide).abs()).max(0.);
            let label_width =
                label.chars().count() as f32 * 11.5 * s.config.personalization.font_scale;
            let (middle, y) = center(rect);
            let x = middle - weight * (label_width + 6.) * 0.5;
            self.g.symbol(icon, x, y, 1., self.p.ink);
            let label_left = x + 14.;
            if rect.right - label_left >= label_width {
                let mut ink = self.p.ink;
                ink.a *= ((weight - 0.5) * 2.).clamp(0., 1.);
                self.g.text(
                    label,
                    Rect::xywh(label_left, 10., label_width + 1., 30.),
                    Font::Small,
                    ink,
                    false,
                );
            }
            if i == NotchTab::Notifications as usize && self.frame.unread > 0 {
                self.g
                    .rounded(Rect::xywh(x + 5., y - 11., 6., 6.), 3., color(0xFF4D4F, 1.));
            }
        }
    }

    fn lyrics_header(&self, s: &RuntimeSnapshot, rects: [Rect; TABS.len()]) {
        let t = unsafe { GetLocalTime() };
        let weekday = ["日", "一", "二", "三", "四", "五", "六"][usize::from(t.wDayOfWeek).min(6)];
        self.text(
            &format!("{:02}:{:02}", t.wHour, t.wMinute),
            Rect::xywh(20., 10., 65., 30.),
            Font::BoldMono,
            false,
        );
        self.secondary(
            &format!("{}月{}日 周{weekday}", t.wMonth, t.wDay),
            Rect::xywh(88., 10., self.width / 2. - 153., 30.),
            Font::Small,
        );
        for rect in rects {
            let (x, y) = center(rect);
            self.g.rounded(
                Rect::xywh(x - 2., y - 2., 4., 4.),
                2.,
                D2D1_COLOR_F {
                    a: 0.38,
                    ..self.p.ink
                },
            );
        }
        let (x, y) = center(rects[0]);
        let x = x + 24. * self.frame.tab_slide.clamp(0., 4.);
        self.g
            .rounded(Rect::xywh(x - 9., y - 2., 18., 4.), 2., self.p.ink);

        let audio = if s.media.is_playing {
            self.semantic(Semantic::Home).1
        } else {
            self.p.secondary
        };
        let (mic, ink) = if s.system.mic_muted {
            (Icon::MicMuted, self.semantic(Semantic::Notification).1)
        } else if s.system.mic_active {
            (Icon::Microphone, self.semantic(Semantic::Network).1)
        } else {
            (Icon::Microphone, self.p.secondary)
        };
        self.g
            .symbol(Icon::Waveform, self.width - 124., 25., 0.9, audio);
        self.g.symbol(mic, self.width - 99., 25., 0.9, ink);
    }

    fn home_surface(&self) -> Rect {
        let body = Rect::xywh(14., 52., self.width - 28., self.height - 84.);
        let alpha = if self.p.glass.is_liquid {
            if self.p.light {
                0.30
            } else {
                0.05
            }
        } else if self.p.light {
            0.20
        } else {
            0.025
        };
        self.g.rounded(body, 16., color(0xFFFFFF, alpha));
        if self.p.glass.is_liquid {
            self.g.line(
                (body.left + 16., body.top + 0.7),
                (body.right - 16., body.top + 0.7),
                1.0,
                D2D1_COLOR_F {
                    a: self.p.glass.rim_top.a * 0.22,
                    ..self.p.glass.rim_top
                },
            );
        }
        body
    }

    fn home_divider(&self, x: f32, body: Rect) {
        self.g.line(
            (x, body.top + 18.),
            (x, body.bottom - 18.),
            1.,
            D2D1_COLOR_F {
                a: 0.085,
                ..self.p.ink
            },
        );
    }

    fn home(&mut self, s: &RuntimeSnapshot) {
        let body = self.home_surface();
        let width = (body.right - body.left) / 3.;
        for i in [1., 2.] {
            self.home_divider(body.left + i * width, body);
        }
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
                let r = Rect::xywh(
                    body.left + i as f32 * width,
                    body.top,
                    width,
                    body.bottom - body.top,
                );
                self.slot(r, 16., slot, |c| match module {
                    HomeModuleKind::Media => c.media(s, r),
                    HomeModuleKind::ClockTelemetry => c.clock(s, r),
                    HomeModuleKind::QuickTiles => c.tiles(s, r),
                });
            }
        }
    }

    fn media(&mut self, s: &RuntimeSnapshot, r: Rect) {
        let x = r.left + 12.;
        let width = r.right - x - 12.;
        let art_x = (r.left + r.right) * 0.5 - 26.;
        self.g
            .album(Rect::xywh(art_x, 60., 52., 52.), 12., color(0xFFFFFF, 0.08));
        let count = s.media_sessions.len();
        if count > 1 {
            let dot_w = 10.;
            let total = count as f32 * dot_w;
            let start_x = (r.left + r.right - total) * 0.5;
            for idx in 0..count.min(5) {
                let active = idx == s.active_media_session;
                let dot_x = start_x + idx as f32 * dot_w;
                let dot_rect = Rect::xywh(dot_x, 114., 8., 8.);
                self.g.rounded(
                    Rect::xywh(
                        dot_x + if active { 0. } else { 2. },
                        116.,
                        if active { 8. } else { 4. },
                        4.,
                    ),
                    2.,
                    D2D1_COLOR_F {
                        a: if active { 0.92 } else { 0.34 },
                        ..self.p.ink
                    },
                );
                self.hits.push(Hit {
                    rect: dot_rect,
                    action: Action::SelectSession(idx),
                });
            }
        }
        self.text(
            if s.media.title.is_empty() {
                "等待媒体播放"
            } else {
                &s.media.title
            },
            Rect::xywh(x, 122., width, 24.),
            Font::Ui,
            true,
        );
        self.media_controls(s, r, false);
    }

    fn media_controls(&mut self, s: &RuntimeSnapshot, area: Rect, expanded: bool) {
        let controls = MediaControls::new(area, expanded);
        let x = controls.seek.left;
        let width = controls.seek.right - x;
        let d = s.media.duration_sec.max(0.);
        let position = self
            .frame
            .seek_preview
            .map_or(s.media.position_sec, |ratio| f64::from(ratio) * d);
        let seek_hovered = self.frame.seek_preview.is_some()
            || self
                .frame
                .pointer
                .is_some_and(|(px, py)| controls.seek.contains(px, py));
        let bar_y = if expanded { 147. } else { 152. };
        self.progress_bar(
            Rect::xywh(x, bar_y, width, 3.2),
            if d > 0. { (position / d) as f32 } else { 0. },
            expanded && d > 0.,
            seek_hovered,
        );
        let times = Rect::xywh(x, bar_y + 7., width, 18.);
        self.secondary(&stamp(position), times, Font::MicroMono);
        let end = if expanded && d > 0. {
            format!("-{}", stamp((d - position).max(0.)))
        } else {
            stamp(d)
        };
        self.g
            .text_right(&end, times, Font::MicroMono, self.p.secondary);
        for (i, rect) in controls.transport.into_iter().enumerate() {
            let (cx, cy) = center(rect);
            let scale = self.frame.press[i];
            if i == 1 {
                let rad = (if expanded { 17.5 } else { 16.0 }) * scale;
                let ring = Rect::xywh(cx - rad, cy - rad, rad * 2., rad * 2.);
                self.g.rounded(
                    ring,
                    rad,
                    D2D1_COLOR_F {
                        a: if self.p.light { 0.12 } else { 0.14 },
                        ..self.p.ink
                    },
                );
            } else {
                self.control_surface(rect, scale, self.p.ink, false);
            }
            self.g
                .playback_icon(i, s.media.is_playing, cx, cy, scale * 0.92, self.p.ink);
        }
        if let (Some(lyrics), Some(sleep_btn), Some(audio_btn), Some(mute)) = (
            controls.lyrics,
            controls.sleep_timer,
            controls.audio_outputs,
            controls.mute,
        ) {
            self.control_surface(lyrics, 1., self.p.ink, true);
            let (lx, ly) = center(lyrics);
            self.g.symbol(Icon::Lyrics, lx, ly, 0.90, self.p.ink);

            let (sx, sy) = center(sleep_btn);
            let timer_active = s.sleep_timer_remaining_sec.is_some();
            self.control_surface(sleep_btn, 1., self.p.ink, timer_active);
            self.g.symbol(
                Icon::SleepTimer,
                sx,
                sy,
                0.90,
                if timer_active {
                    self.p.ink
                } else {
                    self.p.secondary
                },
            );
            if let Some(sec) = s.sleep_timer_remaining_sec {
                let badge = if sec >= 60 {
                    format!("{}m", sec.div_ceil(60))
                } else {
                    format!("{sec}s")
                };
                self.g.text(
                    &badge,
                    Rect::xywh(sleep_btn.left - 1., sleep_btn.bottom - 9., 36., 11.),
                    Font::MicroMono,
                    self.p.ink,
                    true,
                );
            }

            let (ax, ay) = center(audio_btn);
            self.control_surface(audio_btn, 1., self.p.ink, self.frame.audio_pane);
            self.g.symbol(
                Icon::Headphones,
                ax,
                ay,
                0.90,
                if self.frame.audio_pane {
                    self.p.ink
                } else {
                    self.p.secondary
                },
            );

            let (mx, my) = center(mute);
            let (tint, alert) = self.semantic(Semantic::Notification);
            self.control_surface(mute, 1., tint, s.toggles.muted);
            if s.toggles.muted {
                self.g.tile_icon(QuickTileKind::Mute, mx, my, 0.88, alert);
            } else {
                self.g.symbol(Icon::Volume, mx, my, 0.88, self.p.ink);
            }
        }
        controls.push_hits(self.hits, d > 0.);
    }

    fn control_surface(&self, rect: Rect, scale: f32, tint: D2D1_COLOR_F, active: bool) {
        let (x, y) = center(rect);
        let hovered = self.frame.pointer.is_some_and(|(x, y)| rect.contains(x, y));
        if active || hovered {
            let w = (rect.right - rect.left) * scale;
            let h = (rect.bottom - rect.top) * scale;
            let fill = if active {
                D2D1_COLOR_F {
                    a: if hovered { 0.16 } else { 0.10 },
                    ..tint
                }
            } else {
                D2D1_COLOR_F {
                    a: 0.065,
                    ..self.p.ink
                }
            };
            self.g.rounded(
                Rect::xywh(x - w / 2., y - h / 2., w, h),
                w.min(h) / 2.,
                fill,
            );
        }
    }

    fn full_span_lyrics(&mut self, s: &RuntimeSnapshot) {
        let body = self.home_surface();
        let split = (self.width * 0.48).clamp(256., 340.);
        let x = body.left + 16.;
        let cover = Rect::xywh(x, 66., 58., 58.);
        let p = &s.config.personalization;
        let rgb = self.g.active_media_rgb();
        match p.media_visual_effect {
            MediaVisualEffect::AlbumContour => self.g.media_contour_glow(
                body,
                rgb,
                s.audio_peak,
                p.media_beat_intensity,
                self.p.light,
            ),
            MediaVisualEffect::AuroraWave => self.g.media_aurora_wave(
                body,
                self.frame.aurora_phase,
                s.audio_peak,
                p.media_beat_intensity,
                rgb,
                self.p.light,
            ),
            MediaVisualEffect::SpectrumBars => self.g.media_spectrum_bars(
                body,
                self.frame.aurora_phase,
                s.audio_peak,
                p.media_beat_intensity,
                rgb,
                self.p.light,
            ),
            MediaVisualEffect::PulseRings => self.g.media_pulse_rings(
                center(cover),
                self.frame.aurora_phase,
                s.audio_peak,
                p.media_beat_intensity,
                rgb,
                self.p.light,
            ),
            MediaVisualEffect::SilkRibbon => self.g.media_silk_ribbon(
                body,
                self.frame.aurora_phase,
                s.audio_peak,
                p.media_beat_intensity,
                rgb,
                self.p.light,
            ),
            MediaVisualEffect::Minimal => {}
        }
        self.home_divider(split, body);
        let media = Rect {
            right: split,
            ..body
        };
        self.g.album(cover, 12., color(0xFFFFFF, 0.08));
        self.hits.push(Hit {
            rect: cover,
            action: Action::ActivateMediaSource,
        });

        let label_x = x + 70.;
        let width = split - label_x - 12.;
        let mut title_top = 70.;
        if s.media_sessions.len() > 1 {
            let prev = Rect::xywh(label_x, 58., 18., 18.);
            let next = Rect::xywh(split - 30., 58., 18., 18.);
            let (px, py) = center(prev);
            let (nx, ny) = center(next);
            self.g
                .symbol(Icon::ChevronLeft, px, py, 0.75, self.p.secondary);
            self.g
                .symbol(Icon::ChevronRight, nx, ny, 0.75, self.p.secondary);
            self.g.text(
                &format!("{}/{}", s.active_media_session + 1, s.media_sessions.len()),
                Rect::xywh(label_x + 20., 58., (width - 42.).max(16.), 18.),
                Font::MicroMono,
                self.p.secondary,
                true,
            );
            self.hits.push(Hit {
                rect: prev,
                action: Action::CycleSession(-1),
            });
            self.hits.push(Hit {
                rect: next,
                action: Action::CycleSession(1),
            });
            title_top = 77.;
        }
        let is_music = xz_core::is_music_player_source(&s.media.source_app);
        let (clean_title, clean_artist) =
            xz_core::clean_media_metadata(&s.media.title, &s.media.artist, &s.media.source_app);
        let title = if clean_title.is_empty() {
            "等待媒体播放"
        } else {
            &clean_title
        };
        self.text(
            title,
            Rect::xywh(label_x, title_top, width, 26.),
            Font::Title,
            false,
        );
        let subtitle = if is_music && !clean_artist.is_empty() {
            clean_artist.as_str()
        } else if !s.media.album.trim().is_empty() {
            s.media.album.trim()
        } else {
            ""
        };
        if !subtitle.is_empty() {
            self.secondary(
                subtitle,
                Rect::xywh(label_x, title_top + 25., width, 22.),
                Font::Ui,
            );
        }
        self.media_controls(s, media, true);

        let region = Rect::xywh(
            split + 14.,
            body.top,
            body.right - split - 28.,
            body.bottom - body.top,
        );
        if self.frame.audio_pane {
            self.audio_outputs_pane(s, region);
            return;
        }
        let (status, lines) = current_lyrics(s);
        let cy = center(region).1;
        let r = |y, h| Rect::xywh(region.left, y, region.right - region.left, h);
        if status == LyricsStatus::Synced && !lines.is_empty() {
            let pos = lyric_position_ms(s);
            let active = active_lyric_index(lines, pos);
            let active_slice_idx = active.unwrap_or(0) as f32;
            let smooth_offset = self
                .frame
                .lyric_index
                .map_or(0., |full_idx| self.frame.lyric_scroll - full_idx as f32);
            let smooth_pos = active_slice_idx + smooth_offset;
            let row = 30.;
            self.g.with_clip(region, || {
                for (i, line) in lines.iter().enumerate() {
                    let delta = i as f32 - smooth_pos;
                    let abs_d = delta.abs();
                    if abs_d > 3.6 {
                        continue;
                    }
                    let y = cy - row * 0.5 + delta * row;
                    let current = Some(i) == active;
                    let fade = (1. - (abs_d / 3.4)).clamp(0.06, 1.0).powf(1.45);
                    let ink = if current {
                        D2D1_COLOR_F {
                            a: (0.94 + 0.06 * self.frame.lyric_pop).clamp(0., 1.),
                            ..self.p.ink
                        }
                    } else {
                        let base = self.p.lyric_ink(if abs_d < 1.35 { 0.34 } else { 0.08 });
                        D2D1_COLOR_F {
                            a: (base.a * fade).clamp(0.10, 0.90),
                            ..base
                        }
                    };
                    let row_rect = r(y, row);
                    if current {
                        self.g.rounded(
                            Rect::xywh(
                                row_rect.left + 8.,
                                row_rect.top + 1.,
                                row_rect.right - row_rect.left - 16.,
                                row - 2.,
                            ),
                            10.,
                            D2D1_COLOR_F {
                                a: 0.055 * (0.65 + 0.35 * self.frame.lyric_pop),
                                ..self.p.ink
                            },
                        );
                    }
                    let scale = if abs_d < 0.75 {
                        1.0 + 0.095 * (1. - abs_d / 0.75) * (0.72 + 0.28 * self.frame.lyric_pop)
                    } else {
                        (1.0 - (abs_d - 0.75) * 0.045).clamp(0.86, 1.0)
                    };
                    self.g.text_scaled(
                        &line.text,
                        row_rect,
                        if current { Font::Title } else { Font::Ui },
                        ink,
                        true,
                        scale,
                    );
                    if row_rect.bottom > region.top && row_rect.top < region.bottom {
                        self.hits.push(Hit {
                            rect: row_rect,
                            action: Action::SeekTo(line.time_ms as f64 / 1000.),
                        });
                    }
                }
            });
        } else {
            let label = match status {
                LyricsStatus::Instrumental => "纯音乐，请欣赏",
                LyricsStatus::Loading => "正在匹配同步歌词...",
                _ => "暂无同步歌词",
            };
            let mut metadata = Vec::new();
            if is_music && !clean_artist.is_empty() {
                metadata.push(("歌手", clean_artist.as_str()));
            }
            if !s.media.album.trim().is_empty() {
                metadata.push(("专辑", s.media.album.trim()));
            }
            if !s.media.source_app.trim().is_empty() {
                metadata.push(("来源", s.media.source_app.trim()));
            }
            let top = cy - (32. + metadata.len() as f32 * 23.) / 2.;
            self.text(label, r(top, 32.), Font::Title, true);
            for (i, (name, value)) in metadata.into_iter().enumerate() {
                self.g.text(
                    &format!("{name}：{value}"),
                    r(top + 32. + i as f32 * 23., 23.),
                    Font::Small,
                    self.p.secondary,
                    true,
                );
            }
        }
    }

    fn audio_outputs_pane(&mut self, s: &RuntimeSnapshot, region: Rect) {
        self.text(
            "音频输出设备",
            Rect::xywh(
                region.left + 4.,
                region.top + 10.,
                region.right - region.left - 110.,
                22.,
            ),
            Font::Ui,
            false,
        );
        self.g.text_right(
            "拖动或滚轮切换",
            Rect::xywh(
                region.left + 4.,
                region.top + 12.,
                region.right - region.left - 8.,
                18.,
            ),
            Font::MicroMono,
            self.p.secondary,
        );
        if s.audio_outputs.is_empty() {
            self.secondary(
                "未检测到活跃音频输出端点",
                Rect::xywh(
                    region.left,
                    center(region).1 - 12.,
                    region.right - region.left,
                    24.,
                ),
                Font::Small,
            );
            return;
        }
        let list = Rect::xywh(
            region.left,
            region.top + 38.,
            region.right - region.left,
            AUDIO_VISIBLE_ROWS as f32 * AUDIO_ROW_HEIGHT,
        );
        self.hits.push(Hit {
            rect: list,
            action: Action::AudioList(AUDIO_ROW_HEIGHT * self.scale),
        });
        let scroll = self.frame.audio_scroll.clamp(0., max_audio_scroll(s));
        self.g.with_clip(list, || {
            for (i, dev) in s
                .audio_outputs
                .iter()
                .enumerate()
                .skip(scroll.floor() as usize)
                .take(AUDIO_VISIBLE_ROWS + 1)
            {
                let row_rect = Rect::xywh(
                    list.left,
                    list.top + (i as f32 - scroll) * AUDIO_ROW_HEIGHT,
                    list.right - list.left,
                    32.,
                );
                let hit_rect = Rect {
                    top: row_rect.top.max(list.top),
                    bottom: row_rect.bottom.min(list.bottom),
                    ..row_rect
                };
                if hit_rect.bottom <= hit_rect.top {
                    continue;
                }
                let hovered = self.frame.audio_drag_index == Some(i)
                    || self
                        .frame
                        .pointer
                        .is_some_and(|(x, y)| hit_rect.contains(x, y));
                if dev.is_default || hovered {
                    self.g.rounded(
                        row_rect,
                        9.,
                        D2D1_COLOR_F {
                            a: if dev.is_default { 0.12 } else { 0.06 },
                            ..self.p.ink
                        },
                    );
                }
                let icon = match dev.kind {
                    AudioDeviceKind::Bluetooth => Icon::Bluetooth,
                    AudioDeviceKind::Headphones => Icon::Headphones,
                    AudioDeviceKind::Speaker | AudioDeviceKind::Display => Icon::Volume,
                };
                let cy = center(row_rect).1;
                self.g.symbol(
                    icon,
                    row_rect.left + 15.,
                    cy,
                    0.85,
                    if dev.is_default {
                        self.p.ink
                    } else {
                        self.p.secondary
                    },
                );
                self.g.text(
                    &dev.name,
                    Rect::xywh(
                        row_rect.left + 30.,
                        row_rect.top,
                        row_rect.right - row_rect.left - 48.,
                        32.,
                    ),
                    Font::Small,
                    if dev.is_default {
                        self.p.ink
                    } else {
                        self.p.secondary
                    },
                    false,
                );
                if dev.is_default {
                    self.g.rounded(
                        Rect::xywh(row_rect.right - 14., cy - 3., 6., 6.),
                        3.,
                        self.p.ink,
                    );
                }
                self.hits.push(Hit {
                    rect: hit_rect,
                    action: Action::AudioOutputIndex(i),
                });
            }
        });
    }

    fn clock(&self, s: &RuntimeSnapshot, r: Rect) {
        let t = unsafe { GetLocalTime() };
        let w = r.right - r.left;
        let weekday = ["日", "一", "二", "三", "四", "五", "六"][usize::from(t.wDayOfWeek).min(6)];
        self.text(
            &format!("{:02}:{:02}", t.wHour, t.wMinute),
            Rect::xywh(r.left, 78., w, 62.),
            Font::Clock,
            true,
        );
        self.g.text(
            &format!("{}月{}日 · 周{weekday}", t.wMonth, t.wDay),
            Rect::xywh(r.left, 144., w, 22.),
            Font::Small,
            self.p.secondary,
            true,
        );
        let stats = &s.system;
        let summary = if let Some(bat) = stats.battery_percent {
            format!(
                "CPU {:.0}%  ·  RAM {:.0}%  ·  {bat}%",
                stats.cpu_percent, stats.memory_percent
            )
        } else {
            format!(
                "CPU {:.0}%  ·  RAM {:.0}%",
                stats.cpu_percent, stats.memory_percent
            )
        };
        self.g.text(
            &summary,
            Rect::xywh(r.left + 6., 196., w - 12., 20.),
            Font::MicroMono,
            self.p.secondary,
            true,
        );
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
            let cy = r.top + radius + if large { 9. } else { 5. };
            let value = percent(pct);
            let pod = Rect::xywh(x - w / 2. + 2., r.top, w - 4., r.bottom - r.top);
            let ink = self.semantic(role).1;
            let fraction = pct.unwrap_or(0.) / 100.;
            self.g
                .tangible_pod(pod, if large { 14. } else { 9. }, self.p.light);
            self.g
                .gauge_arc((x, cy), radius, fraction, self.p.border, ink);
            self.g.text(
                if large { &value } else { label },
                Rect::xywh(pod.left, cy - 8., w - 4., 16.),
                if large { Font::Mono } else { Font::MicroMono },
                self.p.ink,
                true,
            );
            let label_y = cy + radius + if large { 0. } else { 1. };
            self.g.text(
                if large { label } else { &value },
                Rect::xywh(pod.left, label_y, w - 4., 14.),
                Font::MicroMono,
                self.p.ink,
                true,
            );
            if large && !detail.is_empty() {
                self.g.text(
                    &detail,
                    Rect::xywh(pod.left, label_y + 15., w - 4., 15.),
                    if matches!(role, Semantic::Battery) {
                        Font::Small
                    } else {
                        Font::Mono
                    },
                    self.p.secondary,
                    true,
                );
            }
            let span = (w * 0.66).min(72.);
            self.g.segmented_bar(
                Rect::xywh(
                    x - span / 2.,
                    pod.bottom - if large { 13. } else { 10. },
                    span,
                    if large { 4. } else { 3. },
                ),
                fraction,
                self.p.border,
                ink,
            );
        }
    }

    fn tiles(&mut self, s: &RuntimeSnapshot, card: Rect) {
        let w = (card.right - card.left - 24.) / 2.;
        let h = 76.;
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
                let (on, label, action) = match kind {
                    QuickTileKind::HoverExpand => {
                        (s.toggles.hover_expand, "悬停展开", Action::ToggleHover)
                    }
                    QuickTileKind::ClickThrough => (
                        s.toggles.click_through,
                        "可穿透",
                        Action::ToggleClickThrough,
                    ),
                    QuickTileKind::Mute => (s.toggles.muted, "静音", Action::Mute),
                    QuickTileKind::FocusMode => (s.toggles.focus_mode, "专注模式", Action::Focus),
                };
                let rect = Rect::xywh(
                    card.left + 8. + (i % 2) as f32 * (w + 8.),
                    68. + (i / 2) as f32 * (h + 8.),
                    w,
                    h,
                );
                self.hits.push(Hit { rect, action });
                self.slot(rect, 12., slot, |c| {
                    let (x, y) = center(rect);
                    let scale = c.frame.press[i + 3];
                    let hovered = c
                        .frame
                        .pointer
                        .is_some_and(|(px, py)| rect.contains(px, py));
                    if on || hovered {
                        let r = if on { 16.5 } else { 15.0 } * scale;
                        c.g.rounded(
                            Rect::xywh(x - r, y - 8. - r, r * 2., r * 2.),
                            r,
                            D2D1_COLOR_F {
                                a: if on { 0.12 } else { 0.065 },
                                ..c.p.ink
                            },
                        );
                    }
                    let ink = if on { c.p.ink } else { c.p.secondary };
                    c.g.tile_icon(kind, x, y - 8., 1.04 * scale, ink);
                    c.g.text(
                        label,
                        Rect::xywh(rect.left, y + 12., w, 18.),
                        Font::Small,
                        ink,
                        true,
                    );
                });
            }
        }
    }

    fn progress(&self, r: Rect, fraction: f32) {
        self.progress_bar(r, fraction, false, false);
    }

    fn progress_bar(&self, r: Rect, fraction: f32, show_thumb: bool, active: bool) {
        let rad = (r.bottom - r.top) * 0.5;
        self.g.rounded(
            r,
            rad,
            D2D1_COLOR_F {
                a: 0.15,
                ..self.p.ink
            },
        );
        let w = (r.right - r.left) * fraction.clamp(0., 1.);
        if w > 0. {
            self.g.rounded(
                Rect {
                    right: r.left + w,
                    ..r
                },
                rad,
                self.p.ink,
            );
        }
        if show_thumb {
            let cy = (r.top + r.bottom) * 0.5;
            let tx = r.left + w;
            let tr = if active { 5.2 } else { 3.8 };
            if active {
                self.g.rounded(
                    Rect::xywh(tx - 8., cy - 8., 16., 16.),
                    8.,
                    D2D1_COLOR_F {
                        a: 0.18,
                        ..self.p.ink
                    },
                );
            }
            self.g.rounded(
                Rect::xywh(tx - tr, cy - tr, tr * 2., tr * 2.),
                tr,
                self.p.ink,
            );
        }
    }
    fn legacy_rect(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        let scale = self.width / 640.;
        Rect::xywh(x * scale, y, w * scale, h)
    }

    fn notifications(&mut self, s: &RuntimeSnapshot, page: usize) {
        if s.notifications.is_empty() {
            self.empty("暂无通知");
            return;
        }
        let mut recent: Vec<_> = s.notifications.iter().collect();
        recent.sort_by_key(|entry| std::cmp::Reverse(entry.timestamp_ms));
        let width = (self.width - 52.) / 3.;
        for (i, (entry, count)) in notification_groups(&recent)
            .into_iter()
            .flatten()
            .enumerate()
        {
            let x = 18. + i as f32 * (width + 8.);
            let (badge, semantic, icon) = notification_style(&entry.app_name);
            self.well(Rect::xywh(x, 52., width, 66.), 14.);
            self.g
                .rounded(Rect::xywh(x + 8., 60., 24., 24.), 12., color(badge, 1.));
            self.g.symbol(icon, x + 20., 72., 0.84, color(0x101218, 1.));
            self.text(
                &entry.app_name,
                Rect::xywh(x + 38., 60., width - 44., 24.),
                Font::Ui,
                false,
            );
            self.g.text(
                &count.to_string(),
                Rect::xywh(x + 10., 88., width - 62., 25.),
                Font::Title,
                self.semantic(semantic).1,
                false,
            );
            self.g.text_right(
                &notification_time(entry.timestamp_ms),
                Rect::xywh(x + width - 58., 88., 48., 25.),
                Font::Small,
                self.p.secondary,
            );
        }
        let button = Rect::xywh(self.width - 120., 123., 102., 24.);
        self.well(button, 12.);
        self.g
            .symbol(Icon::Check, button.left + 17., 135., 0.8, self.p.ink);
        self.text(
            "全部已读",
            Rect::xywh(button.left + 30., 123., 66., 24.),
            Font::Small,
            false,
        );
        self.hits.push(Hit {
            rect: button,
            action: Action::MarkAllRead,
        });

        let app_width = (self.width * 0.22).clamp(68., 140.);
        for (i, entry) in recent.iter().skip(page * 4).take(4).enumerate() {
            let y = 153. + i as f32 * 23.;
            let (badge, _, _) = notification_style(&entry.app_name);
            self.well(Rect::xywh(18., y, self.width - 36., 22.), 8.);
            self.g.rounded(
                Rect::xywh(26., y + 8., 6., 6.),
                3.,
                color(badge, if entry.read { 0.42 } else { 1. }),
            );
            self.text(
                &entry.app_name,
                Rect::xywh(39., y, app_width - 8., 22.),
                Font::Ui,
                false,
            );
            let summary = if entry.title.trim().is_empty() {
                &entry.body
            } else {
                &entry.title
            };
            self.g.text(
                &one_line(summary),
                Rect::xywh(39. + app_width, y, self.width - 113. - app_width, 22.),
                Font::Ui,
                if entry.read {
                    self.p.secondary
                } else {
                    self.p.ink
                },
                false,
            );
            self.g.text_right(
                &notification_time(entry.timestamp_ms),
                Rect::xywh(self.width - 72., y, 46., 22.),
                Font::Small,
                self.p.secondary,
            );
        }
    }

    fn system(&self, s: &RuntimeSnapshot) {
        self.hardware(s, Rect::xywh(17., 57., self.width - 34., 107.), true);
        let width = (self.width - 46.) / 2.;
        for (i, (label, network)) in [("网络", true), ("磁盘", false)].into_iter().enumerate() {
            let x = 17. + i as f32 * (width + 12.);
            self.g
                .tangible_pod(Rect::xywh(x, 176., width, 66.), 12., self.p.light);
            self.secondary(label, Rect::xywh(x + 12., 183., width - 24., 19.), Font::Ui);
            self.rates(s, Rect::xywh(x + 12., 203., width - 24., 36.), network);
        }
    }

    fn clipboard(&mut self, s: &RuntimeSnapshot) {
        if s.clipboard.is_empty() {
            self.empty("剪贴板为空");
            return;
        }
        let scroll = self
            .frame
            .clipboard_scroll
            .clamp(0., max_clipboard_scroll(s));
        let viewport = self.legacy_rect(18., 58., 604., 189.);
        let graphics = self.g;
        graphics.with_clip(viewport, || {
            for (i, entry) in s
                .clipboard
                .iter()
                .enumerate()
                .skip(scroll.floor() as usize)
                .take(5)
            {
                let y = 58. + (i as f32 - scroll) * CLIPBOARD_ROW_HEIGHT;
                let rect = self.legacy_rect(18., y, 604., 45.);
                let hit = Rect {
                    top: rect.top.max(viewport.top),
                    bottom: rect.bottom.min(viewport.bottom),
                    ..rect
                };
                if hit.bottom <= hit.top {
                    continue;
                }
                self.well(rect, 9.);
                self.text(
                    &one_line(&entry.text),
                    self.legacy_rect(30., y + 1., 517., 23.),
                    Font::Ui,
                    false,
                );
                self.secondary(
                    &entry.source_app,
                    self.legacy_rect(30., y + 24., 517., 19.),
                    Font::Small,
                );
                self.text("复制", self.legacy_rect(558., y, 52., 45.), Font::Ui, true);
                self.hits.push(Hit {
                    rect: hit,
                    action: Action::Copy(entry.id.clone()),
                });
            }
        });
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
            self.well(self.legacy_rect(18., 56., 604., 190.), 14.);
            self.text(
                &card.manifest.name,
                self.legacy_rect(31., 63., 565., 30.),
                Font::Title,
                false,
            );
            self.secondary(
                &card.summary_text,
                self.legacy_rect(31., 94., 565., 25.),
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
                if self.p.light { 0x182940 } else { 0xFFFFFF },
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
                    Rect::xywh(20., self.height - 28., 58., 24.),
                    false,
                    Action::Page(-1),
                );
            }
            self.text(
                &format!("{} / {}", page + 1, page_count),
                Rect::xywh(82., self.height - 28., 77., 24.),
                Font::Mono,
                true,
            );
            if page + 1 < page_count {
                self.button(
                    "下一页",
                    Rect::xywh(166., self.height - 28., 58., 24.),
                    false,
                    Action::Page(1),
                );
            }
        }
        if s.config.performance.show_perf_overlay {
            let x = self.width * 0.5 + 28.;
            let width = self.width - x - 16.;
            self.g.text_right(
                &format!(
                    "{:.0} FPS | {:.1} ms | {:.0} MB",
                    s.perf.current_fps, s.perf.frame_time_ms, s.perf.process_memory_mb
                ),
                Rect::xywh(x, self.height - 32., width, 16.),
                Font::MicroMono,
                self.p.secondary,
            );
            self.g.text_right(
                &self.g.active_gpu_name,
                Rect::xywh(x, self.height - 16., width, 16.),
                Font::MicroMono,
                self.p.secondary,
            );
        }
    }
}

pub(crate) fn max_clipboard_scroll(s: &RuntimeSnapshot) -> f32 {
    s.clipboard.len().saturating_sub(4) as f32
}

fn notification_groups<'a>(
    recent: &[&'a NotificationEntry],
) -> [Option<(&'a NotificationEntry, usize)>; 3] {
    let mut groups: [Option<(&NotificationEntry, usize)>; 3] = [None; 3];
    for &entry in recent {
        for group in &mut groups {
            match group {
                Some((latest, count)) if latest.app_name == entry.app_name => {
                    *count += 1;
                    break;
                }
                None => {
                    *group = Some((entry, 1));
                    break;
                }
                _ => {}
            }
        }
    }
    groups
}

fn notification_style(app: &str) -> (u32, Semantic, Icon) {
    let lowercase = app.to_ascii_lowercase();
    let styles = [
        (0x0EA5E9, Semantic::Cpu, Icon::Notifications),
        (0x22C55E, Semantic::Battery, Icon::Notifications),
        (0xF59E0B, Semantic::Network, Icon::Mail),
    ];
    let index = if lowercase.contains("mail")
        || app.contains("邮件")
        || app.contains("邮箱")
        || lowercase.contains("outlook")
    {
        2
    } else if lowercase.contains("wechat") || app.contains("微信") {
        1
    } else if lowercase.contains("qq") {
        0
    } else {
        let index = lowercase
            .bytes()
            .fold(0, |index, byte| (index + usize::from(byte)) % styles.len());
        let (color, semantic, _) = styles[index];
        return (color, semantic, Icon::Notifications);
    };
    styles[index]
}

fn notification_time(timestamp_ms: u64) -> String {
    #[link(name = "kernel32")]
    extern "system" {
        fn FileTimeToSystemTime(time: *const FILETIME, system: *mut SYSTEMTIME) -> BOOL;
        fn SystemTimeToTzSpecificLocalTime(
            zone: *const std::ffi::c_void,
            utc: *const SYSTEMTIME,
            local: *mut SYSTEMTIME,
        ) -> BOOL;
    }
    let Some(ticks) = timestamp_ms
        .checked_add(11_644_473_600_000)
        .and_then(|millis| millis.checked_mul(10_000))
        .filter(|_| timestamp_ms != 0)
    else {
        return "--:--".into();
    };
    let filetime = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    if unsafe {
        FileTimeToSystemTime(&filetime, &mut utc).as_bool()
            && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local).as_bool()
    } {
        format!("{:02}:{:02}", local.wHour, local.wMinute)
    } else {
        "--:--".into()
    }
}

pub(crate) fn center(r: Rect) -> (f32, f32) {
    ((r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5)
}

fn percent(pct: Option<f32>) -> String {
    pct.map_or_else(|| "--".into(), |value| format!("{value:.0}%"))
}

pub(crate) fn current_lyrics(s: &RuntimeSnapshot) -> (LyricsStatus, &[xz_core::LyricLine]) {
    if !s.lyrics.track_key.is_empty() {
        let (title, artist) =
            xz_core::clean_media_metadata(&s.media.title, &s.media.artist, &s.media.source_app);
        if s.lyrics.track_key == track_key(&title, &artist) {
            return (s.lyrics.status, &s.lyrics.lines);
        }
    }
    (LyricsStatus::Idle, &[])
}

pub(crate) fn lyric_position_ms(s: &RuntimeSnapshot) -> u64 {
    (s.media.position_sec * 1000.) as u64
}

pub(crate) fn visible_lyric_range(len: usize, active: Option<usize>) -> std::ops::Range<usize> {
    let start = active
        .unwrap_or(0)
        .saturating_sub(3)
        .min(len.saturating_sub(7));
    start..(start + 7).min(len)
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
    fn notification_groups_keep_recent_order_and_count_matching_apps() {
        let entries = [
            ("QQ", 6),
            ("Mail", 5),
            ("QQ", 4),
            ("WeChat", 3),
            ("Other", 2),
            ("Mail", 1),
        ]
        .map(|(app, timestamp_ms)| NotificationEntry {
            id: timestamp_ms.to_string(),
            app_name: app.into(),
            title: String::new(),
            body: String::new(),
            timestamp_ms,
            read: false,
        });
        let groups = notification_groups(&entries.each_ref()).map(|group| {
            group.map(|(entry, count)| (entry.app_name.as_str(), entry.timestamp_ms, count))
        });
        assert_eq!(
            groups,
            [
                Some(("QQ", 6, 2)),
                Some(("Mail", 5, 2)),
                Some(("WeChat", 3, 1))
            ]
        );
    }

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
        let snapshot = RuntimeSnapshot::with_config(Default::default());
        for (theme, liquid_light, backdrop) in [
            (ThemeMode::Light, false, None),
            (ThemeMode::Dark, false, None),
            (ThemeMode::Auto, false, None),
            (ThemeMode::PureBlack, false, None),
            (ThemeMode::PureBlackGlass, false, None),
            (ThemeMode::LiquidGlass, false, Some(0x232936)),
            (ThemeMode::LiquidGlass, true, Some(0xDCE5EF)),
        ] {
            let palette = Palette::new(&snapshot, theme, liquid_light);
            let tint = palette.glass.tint;
            let base = backdrop.map_or(D2D1_COLOR_F { a: 1., ..tint }, |rgb| {
                blend(color(rgb, 1.), tint, tint.a)
            });
            let well = blend(base, palette.well, palette.well.a);
            let home = blend(
                base,
                color(0xFFFFFF, 1.),
                if palette.light { 0.20 } else { 0.038 },
            );
            let pod = blend(
                home,
                color(0x101218, 1.),
                if palette.light { 0.075 } else { 0.26 },
            );
            for surface in [home, pod] {
                for ink in [
                    palette.ink,
                    palette.secondary,
                    palette.lyric_ink(0.04),
                    palette.lyric_ink(0.22),
                ] {
                    let (a, b) = (luminance(surface), luminance(ink));
                    let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                    assert!(
                        ratio >= 4.5,
                        "text contrast {ratio:.2} in {theme:?}, light surface = {}",
                        palette.light
                    );
                }
            }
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
                let (tint, ink) = palette.semantic(role);
                for surface in [base, well, blend(base, tint, 0.18), blend(well, tint, 0.18)] {
                    let (a, b) = (luminance(surface), luminance(ink));
                    let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                    assert!(
                        ratio >= 4.5,
                        "contrast {ratio:.2} in {theme:?}, light surface = {}",
                        palette.light
                    );
                }
            }
        }
    }
}
