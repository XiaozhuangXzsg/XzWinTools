use super::{Action, Hit, Widget, HEADER, ROW};
use crate::{
    dcomp::{color, d2rect, linear, point, rounded, stops, Font, Graphics, Icon},
    geometry::Rect,
};
use std::time::Instant;
use windows::{
    core::{Interface, Result},
    Win32::Graphics::Direct2D::{Common::*, *},
};
use xz_core::{TextRole, UiNode, WidgetTheme};

use super::cleaner::{Cleaner, Operation};

#[derive(Clone, Copy)]
pub(super) struct ThemeColors {
    top: D2D1_COLOR_F,
    bottom: D2D1_COLOR_F,
    rim: D2D1_COLOR_F,
    ink: D2D1_COLOR_F,
    muted: D2D1_COLOR_F,
    accent: D2D1_COLOR_F,
    button: D2D1_COLOR_F,
    button_ink: D2D1_COLOR_F,
    warn: D2D1_COLOR_F,
    split: f32,
}

fn fade(color: D2D1_COLOR_F, alpha: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        a: color.a * alpha,
        ..color
    }
}

impl ThemeColors {
    pub(super) fn from_theme(theme: WidgetTheme) -> Self {
        let (surface, upper, ink, muted, accent, chip, chip_ink, warn, split) = match theme {
            WidgetTheme::LiquidGlassDark => (
                0x11202A, 0x334855, 0xF1F8F8, 0xAEC2CC, 0x95E2CB, 0xA3E5CB, 0x122D27, 0xFFCD84, 0.,
            ),
            WidgetTheme::LiquidGlassLight => (
                0xE1E9ED, 0xF8FBFC, 0x132A36, 0x456270, 0x276C5E, 0x245A4E, 0xF1FFF4, 0x8B4A13, 0.,
            ),
            WidgetTheme::ObsidianMinimal => (
                0x14181B, 0x242B30, 0xEBF1F3, 0xB5BEC5, 0xC5D7E0, 0xCFDAE0, 0x20292E, 0xEFC58A, 0.,
            ),
            WidgetTheme::PureBlackGlass => (
                0x000000, 0x141B23, 0xF6F7FA, 0xA9BAC5, 0xA5E7D5, 0xACEDD8, 0x122821, 0xFFE0A0, 0.,
            ),
            WidgetTheme::FrostedSplit => (
                0x212B2C, 0x53666B, 0xEEF6F2, 0xBED1D4, 0xB5E1BB, 0xCAE5C1, 0x263729, 0xFFD293, 1.,
            ),
        };
        Self {
            top: color(upper, 1.),
            bottom: color(surface, 1.),
            rim: color(
                if theme == WidgetTheme::LiquidGlassLight {
                    0xFAFFFF
                } else {
                    0xD7ECF6
                },
                0.36,
            ),
            ink: color(ink, 1.),
            muted: color(muted, 1.),
            accent: color(accent, 1.),
            button: color(chip, 1.),
            button_ink: color(chip_ink, 1.),
            warn: color(warn, 1.),
            split,
        }
    }

    pub(super) fn mix(self, next: Self, t: f32) -> Self {
        let lerp = |a: f32, b: f32| a + (b - a) * t;
        let mix = |a: D2D1_COLOR_F, b: D2D1_COLOR_F| D2D1_COLOR_F {
            r: lerp(a.r, b.r),
            g: lerp(a.g, b.g),
            b: lerp(a.b, b.b),
            a: lerp(a.a, b.a),
        };
        Self {
            top: mix(self.top, next.top),
            bottom: mix(self.bottom, next.bottom),
            rim: mix(self.rim, next.rim),
            ink: mix(self.ink, next.ink),
            muted: mix(self.muted, next.muted),
            accent: mix(self.accent, next.accent),
            button: mix(self.button, next.button),
            button_ink: mix(self.button_ink, next.button_ink),
            warn: mix(self.warn, next.warn),
            split: lerp(self.split, next.split),
        }
    }
}

pub(super) struct Layout {
    bounds: Rect,
    width: f32,
    height: f32,
    radius: f32,
    open: f32,
}

impl Layout {
    pub(super) fn new(width: f32, height: f32, radius: f32, morph: f32) -> Self {
        let t = ((morph - 0.14) / 0.68).clamp(0., 1.);
        Self {
            bounds: Rect::xywh(0., 0., width, height),
            width,
            height,
            radius,
            open: t * t * (3. - 2. * t),
        }
    }
}

type GlassBrush = (D2D1_COLOR_F, D2D1_COLOR_F, ID2D1LinearGradientBrush);

pub(super) struct Painter {
    graphics: Graphics,
    glass: Option<GlassBrush>,
    rim: ID2D1LinearGradientBrush,
    nodal_light: ID2D1RadialGradientBrush,
    sweep: ID2D1LinearGradientBrush,
}

impl Painter {
    pub(super) fn new(graphics: Graphics) -> Result<Self> {
        let ctx = &graphics.ctx;
        let ice = color(0xCEF3F8, 0.13);
        let rim = linear(ctx, color(0xDCEEF5, 0.45), color(0xDCEEF5, 0.))?;
        let peak = color(0xD0F0FB, 0.21);
        let nodal_light = unsafe {
            ctx.CreateRadialGradientBrush(
                &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                    radiusX: 90.,
                    radiusY: 65.,
                    ..Default::default()
                },
                None,
                &stops(ctx, ice, fade(ice, 0.))?,
            )?
        };
        let sweep = unsafe {
            let stops = ID2D1RenderTarget::CreateGradientStopCollection(
                ctx,
                &[
                    D2D1_GRADIENT_STOP {
                        position: 0.,
                        color: fade(peak, 0.),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 0.40,
                        color: color(0xB7F7DD, 0.08),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 0.63,
                        color: peak,
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.,
                        color: fade(peak, 0.),
                    },
                ],
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            ctx.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES::default(),
                None,
                &stops,
            )?
        };
        Ok(Self {
            graphics,
            glass: None,
            rim,
            nodal_light,
            sweep,
        })
    }

    pub(super) fn draw(
        &mut self,
        layout: &Layout,
        widget: &mut Widget,
        theme: ThemeColors,
        now: Instant,
    ) -> Result<()> {
        let Self {
            graphics: g,
            glass,
            rim,
            nodal_light,
            sweep,
        } = self;
        let alpha = if widget.acrylic {
            widget.config.opacity
        } else {
            1.
        };
        let top = D2D1_COLOR_F {
            a: (alpha * 0.85).clamp(0., 1.),
            ..theme.top
        };
        let bottom = D2D1_COLOR_F {
            a: alpha,
            ..theme.bottom
        };
        if glass
            .as_ref()
            .is_none_or(|(a, b, _)| (*a, *b) != (top, bottom))
        {
            *glass = Some((top, bottom, linear(&g.ctx, top, bottom)?));
        }
        let glass = &glass.as_ref().expect("initialized gradient").2;
        let bounds = layout.bounds;
        let shell = rounded(bounds, layout.radius);
        let mask: ID2D1Geometry =
            unsafe { g.factory.CreateRoundedRectangleGeometry(&shell) }?.cast()?;
        g.begin();
        unsafe {
            glass.SetStartPoint(point(0., bounds.top));
            glass.SetEndPoint(point(0., bounds.bottom));
            g.ctx.FillRoundedRectangle(&shell, glass);
            rim.SetOpacity(theme.rim.a);
            rim.SetStartPoint(point(0., 0.));
            rim.SetEndPoint(point(0., (layout.height * 0.45).min(44.)));
            g.ctx.DrawRoundedRectangle(&shell, &*rim, 1.4, None);
        }

        g.mask(&mask, 1.);
        if theme.split > 0. && layout.height > HEADER {
            g.rounded(
                Rect::xywh(7., HEADER, layout.width - 14., layout.height - HEADER - 6.),
                12.,
                fade(theme.bottom, theme.split * 0.87 * layout.open),
            );
        }
        if let Some((x, y)) = widget.pointer.filter(|_| widget.hover.value > 0.) {
            unsafe {
                nodal_light.SetCenter(point(x, y));
                nodal_light.SetOpacity(widget.hover.value.clamp(0., 1.));
                g.ctx.FillRectangle(&d2rect(bounds), &*nodal_light);
            }
        }
        if let Some(cleaner) = &widget.cleaner {
            if cleaner.cleaning() {
                let x = -130. + (layout.width + 240.) * cleaner.phase(now);
                unsafe {
                    sweep.SetStartPoint(point(x, 0.));
                    sweep.SetEndPoint(point(x + 95., 72.));
                    g.ctx.FillRectangle(&d2rect(bounds), &*sweep);
                }
            }
            let pulse = cleaner.pulse(now);
            if pulse > 0. {
                for (offset, amount) in [(1., 0.48), (3., 0.25), (6., 0.12), (10., 0.05)] {
                    g.border(
                        Rect::xywh(
                            offset,
                            offset,
                            layout.width - 2. * offset,
                            layout.height - 2. * offset,
                        ),
                        (layout.radius - offset).max(4.),
                        color(0x6DE5B2, pulse * amount),
                        false,
                    );
                }
            }
        }

        let mut ui = Content {
            g,
            theme,
            pointer: widget.pointer,
            pressed: widget.pressed,
            recoil: widget.recoil.value,
            hits: &mut widget.hits,
            interactive: layout.open <= 0.5,
        };
        if layout.open < 1. {
            g.fade_layer(bounds, 1. - layout.open);
            ui.compact(
                layout,
                &widget.plugin.manifest.name,
                &widget.plugin.badge_text,
                widget.cleaner.as_ref(),
            );
            g.pop();
        }
        if layout.open > 0. {
            ui.interactive = layout.open > 0.5;
            g.fade_layer(bounds, layout.open);
            ui.header(
                layout,
                &widget.plugin.manifest.name,
                widget.config.always_on_top,
            );
            if let Some(cleaner) = &widget.cleaner {
                ui.cleaner(layout, cleaner, widget.status.as_deref());
            } else {
                ui.plugin(
                    layout,
                    &widget.plugin,
                    widget.scroll,
                    widget.status.as_deref(),
                );
            }
            g.pop();
        }
        g.pop();
        g.present()
    }
}

struct Content<'a> {
    g: &'a Graphics,
    theme: ThemeColors,
    pointer: Option<(f32, f32)>,
    pressed: Option<Action>,
    recoil: f32,
    hits: &'a mut Vec<Hit>,
    interactive: bool,
}

impl Content<'_> {
    fn hovered(&self, rect: Rect) -> bool {
        self.interactive && self.pointer.is_some_and(|(x, y)| rect.contains(x, y))
    }

    fn hit(&mut self, rect: Rect, action: Action, enabled: bool) {
        if self.interactive && enabled {
            self.hits.push(Hit(rect, action));
        }
    }

    fn button(&mut self, rect: Rect, label: &str, action: Action, enabled: bool, prominent: bool) {
        self.hit(rect, action, enabled);
        let hovered = enabled && self.hovered(rect);
        let scale = if self.pressed == Some(action) || (hovered && self.pressed.is_none()) {
            1. - 0.085 * self.recoil.clamp(-0.33, 1.)
        } else {
            1.
        };
        let cx = (rect.left + rect.right) * 0.5;
        let cy = (rect.top + rect.bottom) * 0.5;
        let (w, h) = (
            (rect.right - rect.left) * scale,
            (rect.bottom - rect.top) * scale,
        );
        let rect = Rect::xywh(cx - w * 0.5, cy - h * 0.5, w, h);
        let ink = if prominent {
            self.theme.button_ink
        } else {
            self.theme.ink
        };
        let fill = if prominent {
            fade(
                self.theme.button,
                if !enabled {
                    0.55
                } else if hovered {
                    1.
                } else {
                    0.89
                },
            )
        } else {
            fade(self.theme.rim, if hovered { 0.55 } else { 0.23 })
        };
        self.g.rounded(rect, if prominent { 14. } else { 8. }, fill);
        if prominent {
            self.g.line(
                (rect.left + 13., rect.top + 0.75),
                (rect.right - 13., rect.top + 0.75),
                0.65,
                fade(self.theme.rim, if hovered { 0.8 } else { 0.36 }),
            );
        }
        self.g.text_scaled(
            label,
            rect,
            if prominent { Font::Ui } else { Font::Small },
            fade(ink, if enabled { 1. } else { 0.65 }),
            true,
            scale,
        );
    }

    fn control(&mut self, rect: Rect, action: Action, active: bool) {
        self.hit(rect, action, true);
        if self.hovered(rect) || active {
            self.g.rounded(
                rect,
                7.,
                fade(self.theme.rim, if active { 0.40 } else { 0.25 }),
            );
        }
        let x = (rect.left + rect.right) * 0.5;
        let y = (rect.top + rect.bottom) * 0.5;
        let ink = if active || self.hovered(rect) {
            self.theme.accent
        } else {
            self.theme.muted
        };
        match action {
            Action::NextTheme => {
                self.g
                    .rounded(Rect::xywh(x - 3.25, y - 3.25, 6.5, 6.5), 3.25, ink);
                self.g.ring((x, y), 5., 0., ink, ink);
            }
            Action::Pin => self.g.symbol(Icon::Pin, x, y, 0.57, ink),
            Action::Fold => {
                self.g
                    .line((x - 4.2, y + 1.5), (x + 4.2, y + 1.5), 1.35, ink);
            }
            Action::Close => {
                self.g
                    .line((x - 3.1, y - 3.1), (x + 3.1, y + 3.1), 1.25, ink);
                self.g
                    .line((x - 3.1, y + 3.1), (x + 3.1, y - 3.1), 1.25, ink);
            }
            _ => {}
        }
    }

    fn header(&mut self, layout: &Layout, title: &str, pinned: bool) {
        let width = layout.width;
        self.g.text(
            title,
            Rect::xywh(14., 7., width - 121., 28.),
            Font::Title,
            self.theme.ink,
            false,
        );
        for (i, action) in [Action::NextTheme, Action::Pin, Action::Fold, Action::Close]
            .into_iter()
            .enumerate()
        {
            self.control(
                Rect::xywh(width - 103. + i as f32 * 23., 9.5, 21., 22.),
                action,
                action == Action::Pin && pinned,
            );
        }
        self.g.line(
            (14., HEADER),
            (width - 14., HEADER),
            0.7,
            fade(self.theme.rim, 0.39),
        );
    }

    fn compact(&mut self, layout: &Layout, title: &str, badge: &str, cleaner: Option<&Cleaner>) {
        let width = layout.width;
        if let Some(cleaner) = cleaner {
            let ink = if cleaner.warning() {
                self.theme.warn
            } else {
                self.theme.accent
            };
            self.g.rounded(Rect::xywh(13., 19., 6., 6.), 3., ink);
            self.g.text(
                "%TEMP%",
                Rect::xywh(27., 5., 90., 14.),
                Font::MicroMono,
                self.theme.muted,
                false,
            );
            self.g.text(
                &format!("{} MB", cleaner.volume_text()),
                Rect::xywh(27., 18., 95., 20.),
                Font::BoldMono,
                self.theme.ink,
                false,
            );
            self.button(
                Rect::xywh(width - 68., 8., 58., 28.),
                if cleaner.cleaning() {
                    "清理中"
                } else {
                    "清理"
                },
                Action::Clean(Operation::Clean),
                cleaner.can_clean() && !cleaner.busy(),
                true,
            );
        } else {
            self.g
                .rounded(Rect::xywh(13., 19., 6., 6.), 3., self.theme.accent);
            self.g.text(
                title,
                Rect::xywh(26., 8., width - 60., 16.),
                Font::Ui,
                self.theme.ink,
                false,
            );
            self.g.text(
                badge,
                Rect::xywh(26., 24., width - 60., 13.),
                Font::MicroMono,
                self.theme.muted,
                false,
            );
            self.button(
                Rect::xywh(width - 48., 10., 39., 24.),
                "展开",
                Action::Fold,
                true,
                false,
            );
        }
    }

    fn cleaner(&mut self, layout: &Layout, cleaner: &Cleaner, status: Option<&str>) {
        let width = layout.width;
        let y = layout.height - 42.;
        let g = self.g;
        let warning = cleaner.warning();
        g.text(
            "TEMP 缓存",
            Rect::xywh(15., 47., 82., 17.),
            Font::Small,
            self.theme.muted,
            false,
        );
        if warning {
            g.rounded(
                Rect::xywh(width - 89., 49., 74., 17.),
                6.,
                fade(self.theme.warn, 0.11),
            );
            g.text(
                if cleaner.over_limit() {
                    "超过 500 MB"
                } else {
                    "需要关注"
                },
                Rect::xywh(width - 89., 49., 74., 17.),
                Font::Small,
                self.theme.warn,
                true,
            );
        }
        let volume = cleaner.volume_text();
        g.text(
            &volume,
            Rect::xywh(13., 65., width - 32., 39.),
            Font::Clock,
            self.theme.ink,
            false,
        );
        let unit_x = (15. + volume.chars().count() as f32 * 24.2).min(width - 44.);
        g.text(
            "MB",
            Rect::xywh(unit_x, 78., 34., 23.),
            Font::BoldMono,
            self.theme.muted,
            false,
        );
        let details = format!(
            "{} · {}",
            cleaner.count_text(),
            status.unwrap_or_else(|| cleaner.status())
        );
        g.text(
            &details,
            Rect::xywh(15., 104., width - 30., 18.),
            Font::Small,
            if warning {
                self.theme.warn
            } else {
                self.theme.muted
            },
            false,
        );
        if y > 120. {
            if cleaner.can_scan() {
                self.button(
                    Rect::xywh(14., y + 3., 60., 25.),
                    "重新扫描",
                    Action::Clean(Operation::Scan),
                    !cleaner.busy(),
                    false,
                );
            }
            if cleaner.can_deep_clean() {
                self.button(
                    Rect::xywh(80., y + 3., 86., 25.),
                    "深度提权清理",
                    Action::Clean(Operation::Elevated),
                    !cleaner.busy(),
                    false,
                );
            }
            self.button(
                Rect::xywh(width - 110., y, 96., 32.),
                if cleaner.cleaning() {
                    "清理中…"
                } else {
                    "一键极净"
                },
                Action::Clean(Operation::Clean),
                cleaner.can_clean() && !cleaner.busy(),
                true,
            );
        }
    }

    fn plugin(
        &mut self,
        layout: &Layout,
        plugin: &xz_core::PluginCardSnapshot,
        scroll: f32,
        status: Option<&str>,
    ) {
        let (g, width) = (self.g, layout.width);
        let badge_width = (plugin.badge_text.chars().count() as f32 * 7. + 14.).clamp(26., 92.);
        g.rounded(
            Rect::xywh(14., 48., badge_width, 17.),
            6.,
            fade(self.theme.rim, 0.35),
        );
        g.text(
            &plugin.badge_text,
            Rect::xywh(14., 48., badge_width, 17.),
            Font::MicroMono,
            self.theme.accent,
            true,
        );
        g.text(
            &plugin.summary_text,
            Rect::xywh(badge_width + 21., 47., width - badge_width - 35., 19.),
            Font::Small,
            self.theme.muted,
            false,
        );
        let bottom = layout.height - if status.is_some() { 26. } else { 8. };
        let clip = Rect::xywh(10., 70., width - 20., (bottom - 70.).max(0.));
        if bottom > 70. {
            g.with_clip(clip, || {
                // Skip rows above the viewport even when the plugin has a long node list.
                let first = (scroll / ROW).floor() as usize;
                for (index, node) in plugin.nodes.iter().enumerate().skip(first) {
                    let y = 70. + index as f32 * ROW - scroll;
                    if y >= bottom {
                        break;
                    }
                    self.node(node, index, Rect::xywh(14., y, width - 28., ROW - 3.), clip);
                }
            });
        }
        if let Some(status) = status {
            g.line(
                (14., bottom + 1.),
                (width - 14., bottom + 1.),
                0.7,
                fade(self.theme.rim, 0.39),
            );
            g.text(
                status,
                Rect::xywh(14., bottom + 4., width - 28., 17.),
                Font::Small,
                self.theme.accent,
                false,
            );
        }
    }

    fn node(&mut self, node: &UiNode, index: usize, rect: Rect, clip: Rect) {
        let g = self.g;
        let ink = self.theme.ink;
        let width = rect.right - rect.left;
        match node {
            UiNode::Text { text, role } => {
                let (font, ink) = match role {
                    TextRole::Title => (Font::Title, ink),
                    TextRole::Body => (Font::Ui, ink),
                    TextRole::Muted => (Font::Small, self.theme.muted),
                    TextRole::Mono => (Font::Mono, ink),
                };
                g.text(text, rect, font, ink, false);
            }
            UiNode::Metric { label, value, unit } => {
                g.text(
                    label,
                    Rect {
                        right: rect.left + width * 0.43,
                        ..rect
                    },
                    Font::Small,
                    self.theme.muted,
                    false,
                );
                let value = if unit.is_empty() {
                    value.clone()
                } else {
                    format!("{value} {unit}")
                };
                g.text_right(
                    &value,
                    Rect {
                        left: rect.left + width * 0.46,
                        ..rect
                    },
                    Font::Mono,
                    ink,
                );
            }
            UiNode::Progress { label, percent } => {
                let fraction = if percent.is_finite() {
                    (*percent / 100.).clamp(0., 1.)
                } else {
                    0.
                };
                g.text(
                    label,
                    Rect {
                        right: rect.right - 54.,
                        bottom: rect.top + 15.,
                        ..rect
                    },
                    Font::Small,
                    self.theme.muted,
                    false,
                );
                g.text_right(
                    &format!("{:.0}%", fraction * 100.),
                    Rect {
                        left: rect.right - 51.,
                        bottom: rect.top + 15.,
                        ..rect
                    },
                    Font::MicroMono,
                    ink,
                );
                let bar = Rect::xywh(rect.left, rect.top + 17., width, 3.);
                g.rounded(bar, 1.5, fade(self.theme.rim, 0.60));
                g.rounded(
                    Rect {
                        right: rect.left + width * fraction,
                        ..bar
                    },
                    1.5,
                    self.theme.accent,
                );
            }
            UiNode::Action { label, command, .. } => {
                let enabled = matches!(command.as_str(), "open_url" | "copy_text");
                let action = Action::Node(index);
                let interactive = self.interactive;
                self.interactive = false;
                self.button(rect, label, action, enabled, false);
                self.interactive = interactive;
                let hit = Rect {
                    top: rect.top.max(clip.top),
                    bottom: rect.bottom.min(clip.bottom),
                    ..rect
                };
                self.hit(hit, action, enabled);
                if enabled && self.hovered(hit) {
                    self.g.border(rect, 8., fade(self.theme.rim, 0.46), false);
                }
            }
        }
    }
}
