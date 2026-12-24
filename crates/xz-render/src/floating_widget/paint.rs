use super::{Action, Hit, Widget, HEADER, MENU_RADIUS, ROW};
use crate::{
    dcomp::{color, d2rect, linear, point, rounded, stops, Font, Graphics, Icon},
    geometry::Rect,
};
use std::time::Instant;
use windows::{
    core::{Interface, Result},
    Win32::Graphics::Direct2D::{Common::*, *},
};
use xz_core::{TextRole, UiNode, WidgetInstanceConfig, WidgetTheme};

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
    fn from_theme(theme: WidgetTheme) -> Self {
        let (surface, upper, ink, muted, accent, chip, chip_ink, warn, split) = match theme {
            WidgetTheme::LiquidGlassDark => (
                0x101824, 0x263547, 0xF7F9FD, 0xCED8E6, 0x95E2CB, 0xA3E5CB, 0x122D27, 0xFFCD84, 0.,
            ),
            WidgetTheme::LiquidGlassLight => (
                0xEAF0F6, 0xF9FBFD, 0x101622, 0x334155, 0x1D6F63, 0x245A4E, 0xF1FFF4, 0x8B4A13, 0.,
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

    pub(super) fn for_widget(theme: WidgetTheme, cleaner: bool) -> Self {
        let mut colors = Self::from_theme(theme);
        if cleaner {
            let (top, bottom, ink) = match theme {
                WidgetTheme::LiquidGlassDark => (0x191E2A, 0x10131A, 0xDEE4F9),
                WidgetTheme::LiquidGlassLight => (0xEBEEF6, 0xC9D1E1, 0x273343),
                WidgetTheme::ObsidianMinimal => (0x172C3B, 0x101922, 0xDDEDFB),
                WidgetTheme::PureBlackGlass => (0x10221E, 0x000000, 0xD8F3E9),
                WidgetTheme::FrostedSplit => (0x2D2518, 0x191610, 0xF5E8D2),
            };
            colors.top = color(top, 1.);
            colors.bottom = color(bottom, 1.);
            colors.ink = color(ink, 1.);
            colors.muted = color(ink, 0.64);
            colors.rim.a = 0.54;
        }
        colors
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
    pub(super) bounds: Rect,
    width: f32,
    height: f32,
    pub(super) radius: f32,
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

pub(super) struct Painter {
    graphics: Graphics,
    nodal_light: ID2D1RadialGradientBrush,
    sweep: ID2D1LinearGradientBrush,
}

impl Painter {
    pub(super) fn new(graphics: Graphics) -> Result<Self> {
        let ctx = &graphics.ctx;
        let ice = color(0xCEF3F8, 0.13);
        let peak = color(0x81EAC4, 0.28);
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
            nodal_light,
            sweep,
        })
    }

    pub(super) fn update_backdrop(&mut self, frame: &crate::backdrop::BackdropFrame) -> Result<()> {
        self.graphics.update_backdrop(frame)
    }

    pub(super) fn poll_gpu_backdrop(&mut self, widget_phys_rect: [i32; 4]) -> bool {
        self.graphics.poll_gpu_backdrop(widget_phys_rect)
    }

    pub(super) fn set_passive_backdrop_fps(&mut self, fps: u32) {
        self.graphics.set_passive_backdrop_fps(fps);
    }

    pub(super) fn release_gpu_backdrop(&mut self) {
        self.graphics.release_gpu_backdrop();
    }

    pub(super) fn set_backdrop_source_mode(
        &mut self,
        mode: crate::gpu_backdrop::BackdropSourceMode,
    ) {
        self.graphics.set_backdrop_source_mode(mode);
    }

    pub(super) fn is_pure_wallpaper_active(&self) -> bool {
        self.graphics.is_pure_wallpaper_active()
    }

    pub(super) fn has_clean_liquid_blur(&self) -> bool {
        self.graphics.has_clean_liquid_blur()
    }

    pub(super) fn set_visual_presence_offset(
        &mut self,
        opacity: f32,
        scale: f32,
        translate_y_px: f32,
        center_px: (f32, f32),
    ) {
        self.graphics
            .set_visual_presence_offset(opacity, scale, translate_y_px, center_px);
    }

    pub(super) fn render_gpu_liquid(
        &mut self,
        widget_phys_rect: [i32; 4],
        want_live: bool,
        dt: f32,
        params: crate::liquid_shader::LiquidGlassParams,
    ) -> Option<crate::dcomp::GpuLiquidFeedback> {
        self.graphics
            .render_gpu_liquid_glass(widget_phys_rect, want_live, dt, params)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(
        &mut self,
        layout: &Layout,
        widget: &mut Widget,
        theme: ThemeColors,
        liuli: crate::liuli::LiuliSurface,
        backdrop: Option<(u64, crate::backdrop::ScreenRect)>,
        gpu_drawn: bool,
        luma_grid: Option<[f32; 16]>,
        rgb_grid: Option<[[f32; 3]; 16]>,
        tint_rgba: [f32; 4],
        dpi_scale: f32,
        now: Instant,
    ) -> Result<()> {
        let Self {
            graphics: g,
            nodal_light,
            sweep,
        } = self;
        let bounds = layout.bounds;
        let shell = rounded(bounds, layout.radius);
        let mask: ID2D1Geometry =
            unsafe { g.factory.CreateRoundedRectangleGeometry(&shell) }?.cast()?;
        if gpu_drawn {
            g.begin_over_gpu();
            if let Some(grid) = luma_grid {
                let mut ctx = crate::dcomp::AdaptiveTextContext::new(
                    bounds,
                    grid,
                    crate::dcomp::color_luma(theme.ink) < 0.45,
                );
                if let Some(rgb) = rgb_grid {
                    ctx = ctx.with_rgb_and_tint(rgb, tint_rgba);
                }
                g.set_adaptive_text_context(Some(ctx));
            }
        } else {
            g.begin();
            g.draw_liuli_rounded_card(
                bounds,
                layout.radius,
                backdrop,
                dpi_scale,
                liuli.acrylic_tint,
                liuli.rim_top,
                liuli.rim_bottom,
                liuli.glow_color,
                0.0,
            );
        }

        g.mask_bounded(&mask, bounds, 1.);
        if let Some(cleaner) = &widget.cleaner {
            let phase = cleaner.phase(now);
            if cleaner.showing_readout() && phase < 1. {
                let x = -100. + (layout.width + 110.) * phase;
                unsafe {
                    sweep.SetStartPoint(point(x - 45., 0.));
                    sweep.SetEndPoint(point(x + 50., layout.height * 0.48));
                    sweep.SetOpacity(if cleaner.cleaning() || cleaner.success() {
                        1.
                    } else {
                        0.
                    });
                    g.ctx.FillRectangle(&d2rect(bounds), &*sweep);
                }
            }
            draw_pill(g, layout, widget, cleaner, theme, now)?;
            g.pop();
            return g.present();
        }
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
            ui.plugin(
                layout,
                &widget.plugin,
                widget.scroll,
                widget.status.as_deref(),
            );
            g.pop();
        }
        g.pop();
        g.set_adaptive_text_context(None);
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

    fn compact(&mut self, layout: &Layout, title: &str, badge: &str) {
        let width = layout.width;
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
            let max_scroll =
                (plugin.nodes.len() as f32 * ROW + 70. + if status.is_some() { 26. } else { 8. }
                    - layout.height)
                    .max(0.);
            let fade_top = (scroll / 18.).clamp(0., 1.) * 18.;
            let fade_bottom = ((max_scroll - scroll) / 18.).clamp(0., 1.) * 18.;
            g.with_vertical_fade_clip(clip, fade_top, fade_bottom, || {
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

fn draw_pill(
    g: &Graphics,
    layout: &Layout,
    widget: &Widget,
    cleaner: &Cleaner,
    theme: ThemeColors,
    now: Instant,
) -> Result<()> {
    let (w, h) = (layout.width, layout.height);
    let (cx, cy) = (w * 0.5, h * 0.5);
    let reveal = ((widget.expand_spring.value - 16.) / 79.).clamp(0., 1.);
    let ring = w.min(h) * 0.42 * (1. - 0.08 * widget.recoil.value.clamp(0., 1.));
    let ring_radius = ring * 0.5;
    let status = if cleaner.scanning() {
        0x77BCEA
    } else if cleaner.warning() {
        0xFFC046
    } else {
        0x60DDB0
    };

    if reveal < 1. {
        let idle_alpha = 1. - reveal;
        g.ring(
            (cx, cy),
            ring_radius,
            cleaner.storage_fraction(),
            fade(theme.ink, 0.16 * idle_alpha),
            fade(theme.ink, 0.72 * idle_alpha),
        );
        draw_drop(g, cx, cy, ring * 0.28, fade(theme.ink, idle_alpha))?;

        let pulse = if cleaner.scanning() {
            0.7 + 0.3 * (cleaner.phase(now) * std::f32::consts::TAU).cos()
        } else {
            0.86 + 0.14 * widget.hover.value.clamp(0., 1.)
        };
        let mark = (ring * 0.19).clamp(3.5, 6.);
        let x = w - layout.radius * 0.86;
        let y = (h * 0.30).min(layout.radius * 0.64);
        for (spread, alpha) in [(3.5, 0.055), (1.8, 0.115), (0., 1.)] {
            let radius = mark * 0.5 + spread;
            g.rounded(
                Rect::xywh(x - radius, y - radius, radius * 2., radius * 2.),
                radius,
                color(status, alpha * idle_alpha * pulse),
            );
        }
    }

    if reveal > 0. {
        let mark_x = (w * 0.13).clamp(19., 38.);
        let success = cleaner.success();
        let mark_color = if success {
            0x61E4B3
        } else if cleaner.cleaning() {
            0x82CAE6
        } else {
            0xFFC046
        };
        let mark_ink = color(mark_color, reveal);
        for (radius, alpha) in [(14., 0.04), (11., 0.07), (8., 0.10)] {
            g.rounded(
                Rect::xywh(mark_x - radius, cy - radius, radius * 2., radius * 2.),
                radius,
                color(mark_color, reveal * alpha),
            );
        }
        g.ring((mark_x, cy), 5.5, 0., mark_ink, mark_ink);
        if success {
            g.symbol(Icon::Check, mark_x, cy, 0.49, mark_ink);
        } else {
            let fraction = if cleaner.cleaning() {
                (cleaner.phase(now) * std::f32::consts::TAU).sin() * 0.22 + 0.55
            } else {
                0.
            };
            g.ring((mark_x, cy), 3., fraction, fade(mark_ink, 0.35), mark_ink);
        }
        let text = cleaner.readout();
        let text_rect = Rect::xywh(mark_x + 13., 0., (w - mark_x - 40.).max(0.), h);
        let estimate = text
            .chars()
            .map(|c| if c.is_ascii() { 8.4 } else { 13. })
            .sum::<f32>();
        let scale = ((text_rect.right - text_rect.left) / estimate).clamp(0.55, 1.);
        let cx = (text_rect.left + text_rect.right) * 0.5;
        let width = (text_rect.right - text_rect.left) / scale;
        g.with_clip(text_rect, || {
            g.text_scaled(
                &text,
                Rect::xywh(cx - width * 0.5, 0., width, h),
                Font::BoldMono,
                fade(theme.ink, reveal),
                true,
                scale,
            );
        });
        if success {
            let spark_x = w - 21.;
            for (x, y, radius) in [
                (spark_x, cy, 3.5),
                (spark_x + 6., cy - 4.2, 1.6),
                (spark_x + 6., cy + 4., 1.6),
            ] {
                g.line((x - radius, y), (x + radius, y), 0.9, fade(mark_ink, 0.75));
                g.line((x, y - radius), (x, y + radius), 0.9, fade(mark_ink, 0.75));
            }
        }
    }

    if widget.resize_hover && reveal == 0. {
        let radius = (layout.radius - 4.).max(0.);
        let (x, y) = (w - layout.radius, h - layout.radius);
        let arc = |step: usize| {
            let angle = 0.54 + step as f32 * 0.062;
            (x + radius * angle.cos(), y + radius * angle.sin())
        };
        for step in 0..8 {
            g.line(arc(step), arc(step + 1), 1.1, fade(theme.muted, 0.85));
        }
    }
    Ok(())
}

fn draw_drop(g: &Graphics, x: f32, y: f32, r: f32, ink: D2D1_COLOR_F) -> Result<()> {
    let at = |dx: f32, dy: f32| point(x + dx * r, y + dy * r);
    unsafe {
        let path = g.factory.CreatePathGeometry()?;
        let sink = path.Open()?;
        sink.BeginFigure(at(0., -1.), D2D1_FIGURE_BEGIN_HOLLOW);
        for (a, b, c) in [
            ((0.25, -0.68), (0.69, -0.16), (0.69, 0.23)),
            ((0.69, 1.12), (-0.69, 1.12), (-0.69, 0.23)),
            ((-0.69, -0.16), (-0.25, -0.68), (0., -1.)),
        ] {
            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: at(a.0, a.1),
                point2: at(b.0, b.1),
                point3: at(c.0, c.1),
            });
        }
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        if let Ok(geom) = path.cast::<ID2D1Geometry>() {
            g.draw_geometry(&geom, (r * 0.22).clamp(1.15, 2.5), ink);
        }
    }
    g.line(
        (x - 0.29 * r, y + 0.24 * r),
        (x - 0.08 * r, y + 0.47 * r),
        0.9,
        fade(ink, 0.66),
    );
    Ok(())
}

pub(super) fn draw_menu(
    g: &Graphics,
    bounds: Rect,
    entries: &[Hit],
    config: &WidgetInstanceConfig,
    hovered: Option<Action>,
    deep_enabled: bool,
) -> Result<()> {
    let (width, height) = (bounds.right, bounds.bottom);
    let alpha = 0.92;
    let fill = linear(&g.ctx, color(0x1A1F2A, alpha), color(0x12151D, alpha))?;
    let rim = linear(&g.ctx, color(0xDCE6F6, 0.27), color(0xDCE6F6, 0.035))?;
    let radius = MENU_RADIUS.min(width.min(height) * 0.5);
    let inset = Rect::xywh(0.5, 0.5, width - 1., height - 1.);
    let mut swatch_index = 0;
    g.begin();
    unsafe {
        fill.SetStartPoint(point(0., 0.));
        fill.SetEndPoint(point(0., height));
        rim.SetStartPoint(point(0., 0.));
        rim.SetEndPoint(point(0., height * 0.56));
        g.ctx.FillRoundedRectangle(&rounded(bounds, radius), &fill);
        g.ctx
            .DrawRoundedRectangle(&rounded(inset, (radius - 0.5).max(0.)), &rim, 0.9, None);
    }
    for y in [height * 0.224, height * 0.774] {
        g.line(
            (width * 0.072, y),
            (width * 0.928, y),
            0.75,
            color(0xA2ABC4, 0.15),
        );
    }
    for &Hit(rect, action) in entries {
        let x = (rect.left + rect.right) * 0.5;
        let y = (rect.top + rect.bottom) * 0.5;
        if let Action::SetTheme(theme) = action {
            let swatch = [0x242F43, 0xCED4DF, 0x31A6CC, 0x2FB794, 0xD9A623][swatch_index];
            swatch_index += 1;
            let r = (rect.right - rect.left).min(rect.bottom - rect.top) * 0.26;
            g.rounded(
                Rect::xywh(x - r, y - r, r * 2., r * 2.),
                r,
                color(swatch, 1.),
            );
            if theme == config.theme || hovered == Some(action) {
                let ink = color(0xDEE4F9, if theme == config.theme { 0.76 } else { 0.35 });
                g.ring((x, y), r + 2.5, 0., ink, ink);
            }
            continue;
        }
        if hovered == Some(action) {
            g.rounded(rect, 8., color(0x9FAAC8, 0.10));
        }
        let (label, ink) = match action {
            Action::Pin => ("置顶窗口", color(0xDEE4F9, 1.)),
            Action::Clean(Operation::Elevated) => (
                "深度提权清理",
                color(0xDEE4F9, if deep_enabled { 1. } else { 0.38 }),
            ),
            Action::ResetSize => ("恢复默认尺寸", color(0xDEE4F9, 1.)),
            Action::Close => ("关闭", color(0xFC8079, 1.)),
            _ => continue,
        };
        g.text(
            label,
            Rect::xywh(
                rect.left + 10.,
                rect.top,
                rect.right - rect.left - 36.,
                rect.bottom - rect.top,
            ),
            Font::Ui,
            ink,
            false,
        );
        let x = rect.right - 16.;
        match action {
            Action::Pin if config.always_on_top => g.symbol(Icon::Check, x, y, 0.75, ink),
            Action::Pin => g.symbol(Icon::Pin, x, y, 0.68, fade(ink, 0.75)),
            Action::Clean(Operation::Elevated) => {
                let points = [
                    (x, y - 5.),
                    (x + 4., y - 3.5),
                    (x + 4., y + 2.),
                    (x, y + 5.),
                    (x - 4., y + 2.),
                    (x - 4., y - 3.5),
                    (x, y - 5.),
                ];
                for pair in points.windows(2) {
                    g.line(pair[0], pair[1], 1.05, fade(ink, 0.75));
                }
            }
            Action::ResetSize => g.symbol(Icon::Loop, x, y, 0.68, fade(ink, 0.75)),
            Action::Close => {
                g.line((x - 3.2, y - 3.2), (x + 3.2, y + 3.2), 1.15, ink);
                g.line((x - 3.2, y + 3.2), (x + 3.2, y - 3.2), 1.15, ink);
            }
            _ => {}
        }
    }
    g.present()
}
