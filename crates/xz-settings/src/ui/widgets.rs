use iced::{
    border, mouse,
    widget::{
        button, canvas, column, container, horizontal_space, mouse_area, row, slider, stack, text,
        vertical_space, Canvas,
    },
    Alignment, Background, Border, Color, Element, Length, Point, Rectangle, Shadow, Size, Theme,
    Vector,
};
use xz_core::{HomeLayoutConfig, HomeModuleKind, NotchState, SettingsUiTheme, ThemeMode};

use super::theme::ThemeTokens;

const KAPPA: f32 = 0.552_284_8;

pub fn card_box<'a, M: 'a>(
    tokens: ThemeTokens,
    highlighted: bool,
    content: Element<'a, M>,
) -> Element<'a, M> {
    container(content)
        .padding(16)
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(tokens.card_bg)),
            border: Border {
                color: if highlighted {
                    tokens.active_border
                } else {
                    tokens.border_subtle
                },
                width: 1.0,
                radius: border::radius(tokens.card_radius),
            },
            shadow: if highlighted && tokens.kind == SettingsUiTheme::ObsidianGlass {
                Shadow {
                    color: tokens.active_glow,
                    offset: Vector::new(0.0, 2.0),
                    blur_radius: 14.0,
                }
            } else {
                Shadow::default()
            },
            ..Default::default()
        })
        .into()
}

pub fn heading<'a, M: 'a>(
    tokens: ThemeTokens,
    title: &'a str,
    subtitle: &'a str,
) -> Element<'a, M> {
    column![
        text(title).size(20).color(tokens.text_primary),
        text(subtitle).size(12.5).color(tokens.text_secondary),
    ]
    .spacing(4)
    .into()
}

pub fn secondary_button<'a, M: Clone + 'a>(
    tokens: ThemeTokens,
    label: &'a str,
    active: bool,
    on_press: M,
) -> Element<'a, M> {
    button(text(label).size(12.5))
        .padding([7, 14])
        .style(move |_, status| button::Style {
            background: Some(Background::Color(if active {
                tokens.nav_active_bg
            } else if matches!(status, button::Status::Hovered) {
                tokens.control_hover_bg
            } else {
                tokens.control_bg
            })),
            text_color: if active {
                tokens.accent_bright
            } else {
                tokens.text_primary
            },
            border: Border {
                color: if active {
                    tokens.active_border
                } else {
                    tokens.border_subtle
                },
                width: 1.0,
                radius: border::radius(tokens.control_radius),
            },
            ..Default::default()
        })
        .on_press(on_press)
        .into()
}

pub fn primary_button<'a, M: Clone + 'a>(
    tokens: ThemeTokens,
    label: &'a str,
    on_press: M,
) -> Element<'a, M> {
    button(text(label).size(12.5))
        .padding([8, 16])
        .style(move |_, status| {
            let hovered = matches!(status, button::Status::Hovered);
            let bg = if hovered {
                Color {
                    a: 0.92,
                    ..tokens.accent_bright
                }
            } else {
                tokens.primary_btn_bg
            };
            button::Style {
                background: Some(Background::Color(bg)),
                text_color: tokens.primary_btn_fg,
                border: Border {
                    color: Color::from_rgba(1.0, 1.0, 1.0, 0.16),
                    width: 1.0,
                    radius: border::radius(tokens.control_radius),
                },
                shadow: if tokens.kind == SettingsUiTheme::ObsidianGlass {
                    Shadow {
                        color: tokens.active_glow,
                        offset: Vector::new(0.0, 3.0),
                        blur_radius: 12.0,
                    }
                } else {
                    Shadow::default()
                },
            }
        })
        .on_press(on_press)
        .into()
}

pub fn divider_line<'a, M: 'a>(tokens: ThemeTokens) -> Element<'a, M> {
    container(vertical_space().height(0))
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(tokens.border_divider)),
            ..Default::default()
        })
        .into()
}

pub fn thin_slider_row<'a, M: Clone + 'a>(
    tokens: ThemeTokens,
    label: &'a str,
    value_label: String,
    range: std::ops::RangeInclusive<f32>,
    value: f32,
    step: f32,
    on_change: impl Fn(f32) -> M + 'a,
) -> Element<'a, M> {
    let is_mica = tokens.kind == SettingsUiTheme::FluentMica;
    column![
        row![
            text(label).size(12.5).color(tokens.text_secondary),
            horizontal_space(),
            text(value_label).size(12.5).color(tokens.text_primary),
        ],
        slider(range, value, on_change)
            .step(step)
            .style(move |_, status| {
                let active = matches!(status, slider::Status::Hovered | slider::Status::Dragged);
                let dragged = matches!(status, slider::Status::Dragged);
                slider::Style {
                    rail: slider::Rail {
                        backgrounds: (
                            Background::Color(if active {
                                tokens.accent_bright
                            } else {
                                tokens.accent
                            }),
                            Background::Color(tokens.slider_rail),
                        ),
                        width: 4.0,
                        border: Border {
                            color: Color::TRANSPARENT,
                            width: 0.0,
                            radius: border::radius(999),
                        },
                    },
                    handle: slider::Handle {
                        shape: slider::HandleShape::Circle {
                            radius: if dragged {
                                8.0
                            } else if active {
                                7.5
                            } else {
                                6.8
                            },
                        },
                        background: Background::Color(if is_mica {
                            tokens.slider_knob_outer
                        } else {
                            Color::WHITE
                        }),
                        border_width: if is_mica { 2.5 } else { 0.0 },
                        border_color: if is_mica {
                            tokens.slider_knob_inner
                        } else {
                            Color::TRANSPARENT
                        },
                    },
                }
            }),
    ]
    .spacing(5)
    .into()
}

struct ToggleProgram {
    tokens: ThemeTokens,
    progress: f32,
    stretch: f32,
}

impl<M> canvas::Program<M> for ToggleProgram {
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
        let p = self.progress.clamp(0.0, 1.0);
        let stretch = self.stretch.clamp(0.0, 1.0);

        let bg = Color {
            r: self.tokens.toggle_off_bg.r
                + (self.tokens.accent.r - self.tokens.toggle_off_bg.r) * p,
            g: self.tokens.toggle_off_bg.g
                + (self.tokens.accent.g - self.tokens.toggle_off_bg.g) * p,
            b: self.tokens.toggle_off_bg.b
                + (self.tokens.accent.b - self.tokens.toggle_off_bg.b) * p,
            a: self.tokens.toggle_off_bg.a + (1.0 - self.tokens.toggle_off_bg.a) * p,
        };
        let track_path = rounded_rect_path(0.5, 0.5, w - 1.0, h - 1.0, (h - 1.0) / 2.0);
        frame.fill(&track_path, bg);

        let border_alpha = (1.0 - p) * self.tokens.toggle_off_border.a;
        if border_alpha > 0.01 {
            frame.stroke(
                &track_path,
                canvas::Stroke::default()
                    .with_color(Color {
                        a: border_alpha,
                        ..self.tokens.toggle_off_border
                    })
                    .with_width(1.2),
            );
        }

        // Jelly horizontal squash-stretch (18px -> 23px when pressed)
        let knob_h = h - 6.0;
        let knob_w = knob_h + 5.0 * stretch;
        let travel = (w - 6.0 - knob_w).max(0.0);
        let kx = 3.0 + travel * p;
        let ky = 3.0;

        let knob_color = Color {
            r: self.tokens.toggle_off_knob.r
                + (self.tokens.toggle_on_knob.r - self.tokens.toggle_off_knob.r) * p,
            g: self.tokens.toggle_off_knob.g
                + (self.tokens.toggle_on_knob.g - self.tokens.toggle_off_knob.g) * p,
            b: self.tokens.toggle_off_knob.b
                + (self.tokens.toggle_on_knob.b - self.tokens.toggle_off_knob.b) * p,
            a: 1.0,
        };
        let knob_path = rounded_rect_path(kx, ky, knob_w, knob_h, knob_h / 2.0);
        frame.fill(&knob_path, knob_color);
        vec![frame.into_geometry()]
    }
}

#[allow(clippy::too_many_arguments)]
pub fn toggle_row<'a, M: Clone + 'a>(
    tokens: ThemeTokens,
    title: &'a str,
    description: &'a str,
    on: bool,
    progress: f32,
    stretch: f32,
    on_press: M,
    on_down: M,
    on_up: M,
) -> Element<'a, M> {
    let switch = Canvas::new(ToggleProgram {
        tokens,
        progress,
        stretch,
    })
    .width(Length::Fixed(44.0))
    .height(Length::Fixed(24.0));

    let _ = on;
    mouse_area(
        row![
            column![
                text(title).size(13).color(tokens.text_primary),
                text(description).size(11.5).color(tokens.text_muted),
            ]
            .spacing(2)
            .width(Length::Fill),
            switch,
        ]
        .spacing(14)
        .align_y(Alignment::Center)
        .padding([10, 4]),
    )
    .on_press(on_down)
    .on_release(on_press)
    .on_exit(on_up)
    .into()
}

struct SegmentedBackdrop {
    tokens: ThemeTokens,
    count: usize,
    pos: f32,
    vel: f32,
}

impl<M> canvas::Program<M> for SegmentedBackdrop {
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
        let outer = rounded_rect_path(0.0, 0.0, w, h, tokens_radius(self.tokens));
        frame.fill(&outer, self.tokens.nested_bg);
        frame.stroke(
            &outer,
            canvas::Stroke::default()
                .with_color(self.tokens.border_subtle)
                .with_width(1.0),
        );

        let n = self.count.max(1) as f32;
        let pad = 3.0;
        let slot_w = (w - pad * 2.0) / n;
        let stretch = (self.vel.abs() * 0.45).min(6.0);
        let x = pad + self.pos * slot_w - stretch * 0.5;
        let pill = rounded_rect_path(
            x.clamp(pad, w - pad - slot_w),
            pad,
            (slot_w + stretch).min(w - pad * 2.0),
            (h - pad * 2.0).max(4.0),
            (tokens_radius(self.tokens) - 2.0).max(4.0),
        );
        frame.fill(&pill, self.tokens.nav_active_bg);
        frame.stroke(
            &pill,
            canvas::Stroke::default()
                .with_color(self.tokens.active_border)
                .with_width(1.0),
        );

        vec![frame.into_geometry()]
    }
}

fn tokens_radius(tokens: ThemeTokens) -> f32 {
    tokens.control_radius
}

pub fn segmented_control<'a, M: Clone + 'a>(
    tokens: ThemeTokens,
    items: Vec<(&'a str, bool, M)>,
    spring_pos: f32,
    spring_vel: f32,
) -> Element<'a, M> {
    let count = items.len().max(1);
    let mut buttons = row![].spacing(0).width(Length::Fill).height(Length::Fill);
    for (label, active, msg) in items {
        buttons = buttons.push(
            button(
                container(text(label).size(12).color(if active {
                    tokens.text_primary
                } else {
                    tokens.text_secondary
                }))
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill),
            )
            .width(Length::FillPortion(1))
            .height(Length::Fill)
            .padding(0)
            .style(|_, _| button::Style {
                background: None,
                text_color: Color::TRANSPARENT,
                border: Border::default(),
                ..Default::default()
            })
            .on_press(msg),
        );
    }

    stack![
        Canvas::new(SegmentedBackdrop {
            tokens,
            count,
            pos: spring_pos,
            vel: spring_vel,
        })
        .width(Length::Fill)
        .height(Length::Fill),
        buttons,
    ]
    .width(Length::Fill)
    .height(Length::Fixed(34.0))
    .into()
}

pub struct SidebarPillBackdrop {
    pub tokens: ThemeTokens,
    pub index_pos: f32,
    pub index_vel: f32,
    pub row_height: f32,
    pub spacing: f32,
}

impl<M> canvas::Program<M> for SidebarPillBackdrop {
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
        let stride = self.row_height + self.spacing;
        let y = self.index_pos * stride;
        let stretch = (self.index_vel.abs() * 0.5).min(6.0);
        let pill = rounded_rect_path(
            0.0,
            y,
            bounds.width,
            self.row_height,
            self.tokens.control_radius,
        );
        frame.fill(&pill, self.tokens.nav_active_bg);

        if self.tokens.kind == SettingsUiTheme::ObsidianGlass {
            frame.stroke(
                &pill,
                canvas::Stroke::default()
                    .with_color(self.tokens.active_border)
                    .with_width(1.0),
            );
        } else {
            // FluentMica left 3x16 rounded sky-blue vertical bar that stretches slightly during glide
            let bar_h = 16.0 + stretch;
            let bar_y = y + (self.row_height - bar_h) / 2.0;
            let bar = rounded_rect_path(2.0, bar_y, 3.0, bar_h, 1.5);
            frame.fill(&bar, self.tokens.nav_indicator);
        }

        vec![frame.into_geometry()]
    }
}

pub struct PreviewStage<'a> {
    pub cache: &'a canvas::Cache,
    pub ui_theme: SettingsUiTheme,
    pub tokens: ThemeTokens,
    pub notch_theme: ThemeMode,
    pub preview_state: NotchState,
    pub anim_height: f32,
    pub anim_ear: f32,
    pub anim_bottom: f32,
    pub island_width: f32,
    pub glass_opacity: f32,
    pub blur_downscale: u32,
    pub layout: HomeLayoutConfig,
}

impl<M> canvas::Program<M> for PreviewStage<'_> {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &iced::Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let geometry = self.cache.draw(renderer, bounds.size(), |frame| {
            let w = bounds.width;
            let h = bounds.height;

            // Simulated atmospheric desktop wallpaper (zero blocky rectangles)
            let (base_top, base_bot, glow_a, glow_b) = match (self.ui_theme, self.notch_theme) {
                (_, ThemeMode::Light) => (
                    Color::from_rgb8(194, 212, 236),
                    Color::from_rgb8(216, 226, 240),
                    Color::from_rgba(0.29, 0.56, 0.96, 0.28),
                    Color::from_rgba(0.18, 0.72, 0.92, 0.20),
                ),
                (SettingsUiTheme::FluentMica, _) => (
                    Color::from_rgb8(15, 25, 44), // Win11 Bloom deep silk blue
                    Color::from_rgb8(24, 42, 72),
                    Color::from_rgba(0.24, 0.68, 0.98, 0.24),
                    Color::from_rgba(0.15, 0.45, 0.88, 0.22),
                ),
                (SettingsUiTheme::ObsidianGlass, _) => (
                    Color::from_rgb8(11, 15, 26),
                    Color::from_rgb8(19, 28, 48),
                    Color::from_rgba(0.22, 0.48, 0.96, 0.26),
                    Color::from_rgba(0.10, 0.65, 0.92, 0.16),
                ),
            };
            frame.fill_rectangle(Point::ORIGIN, Size::new(w, h), base_top);
            frame.fill_rectangle(Point::new(0.0, h * 0.42), Size::new(w, h * 0.58), base_bot);

            // Soft layered curved bloom aura behind the glass notch
            frame.fill(
                &canvas::Path::circle(Point::new(w * 0.34, h * 0.55), h * 0.75),
                glow_a,
            );
            frame.fill(
                &canvas::Path::circle(Point::new(w * 0.68, h * 0.48), h * 0.68),
                glow_b,
            );
            frame.fill(
                &canvas::Path::circle(Point::new(w * 0.50, 10.0), h * 0.45),
                Color::from_rgba(0.38, 0.75, 1.0, 0.08),
            );

            // Proportional notch geometry driven by spring values
            let scale = ((w - 72.0) / self.island_width.max(360.0))
                .min((h - 26.0) / 276.0)
                .clamp(0.34, 0.66);

            let nw = self.island_width * scale;
            let nh = (self.anim_height * scale).max(4.5);
            let ear = (self.anim_ear * scale).max(4.0);
            let corner = (self.anim_bottom * scale).min(nw / 2.0);
            let squash = (nh / (ear + corner).max(1.0)).min(1.0);
            let eh = ear * squash;
            let ch = corner * squash;

            let cx = w / 2.0;
            let l = cx - nw / 2.0;
            let r = cx + nw / 2.0;
            let b = nh;

            let fill_path = notch_fill_path(l, r, b, ear, eh, corner, ch);
            let rim_path = notch_rim_path(l, r, b, ear, eh, corner, ch);

            if self.notch_theme != ThemeMode::PureBlack {
                let frost_alpha = (0.16 * (self.blur_downscale as f32 / 12.0)).clamp(0.08, 0.28);
                frame.fill(&fill_path, Color::from_rgba(0.35, 0.58, 0.94, frost_alpha));
            }

            let fill_color = match self.notch_theme {
                ThemeMode::PureBlack => Color::BLACK,
                ThemeMode::PureBlackGlass => Color::from_rgba(0.0, 0.0, 0.0, self.glass_opacity),
                ThemeMode::Dark | ThemeMode::Auto => {
                    Color::from_rgba8(11, 14, 21, self.glass_opacity.max(0.84))
                }
                ThemeMode::Light => Color::from_rgba8(238, 240, 245, self.glass_opacity.max(0.78)),
            };
            frame.fill(&fill_path, fill_color);

            let rim_color = match self.notch_theme {
                ThemeMode::PureBlack => Color::from_rgba(1.0, 1.0, 1.0, 0.09),
                ThemeMode::Light => Color::from_rgba(0.06, 0.09, 0.16, 0.18),
                _ => Color::from_rgba(1.0, 1.0, 1.0, 0.16),
            };
            frame.stroke(
                &rim_path,
                canvas::Stroke::default()
                    .with_color(rim_color)
                    .with_width(1.1),
            );

            let accent = self.tokens.accent_bright;
            let ink = if self.notch_theme == ThemeMode::Light {
                Color::from_rgb8(16, 18, 24)
            } else {
                Color::from_rgb8(244, 246, 250)
            };
            let card = if self.notch_theme == ThemeMode::Light {
                Color::from_rgba(1.0, 1.0, 1.0, 0.60)
            } else {
                Color::from_rgba(1.0, 1.0, 1.0, 0.06)
            };

            if nh < 14.0 {
                let bar_w = (nw * 0.16).clamp(24.0, 58.0);
                frame.fill_rectangle(
                    Point::new(cx - bar_w / 2.0, (nh - 2.0).max(1.5) * 0.5),
                    Size::new(bar_w, 2.0),
                    accent,
                );
            } else if self.preview_state != NotchState::ExpandedPanel && nh < 64.0 {
                let cover = (nh - 8.0).clamp(10.0, 22.0);
                let cover_path = rounded_rect_path(l + 10.0, (nh - cover) / 2.0, cover, cover, 4.0);
                frame.fill(&cover_path, accent);

                let text_bar = rounded_rect_path(
                    l + 18.0 + cover,
                    nh * 0.38,
                    nw * 0.36,
                    (nh * 0.22).max(3.5),
                    2.0,
                );
                frame.fill(&text_bar, Color::from_rgba(ink.r, ink.g, ink.b, 0.72));

                for i in 0..8 {
                    let bh = [0.35, 0.65, 0.48, 0.80, 0.56, 0.72, 0.40, 0.58][i] * nh * 0.65;
                    let bar = rounded_rect_path(
                        r - 56.0 + i as f32 * 5.2,
                        (nh - bh) / 2.0,
                        2.5,
                        bh,
                        1.25,
                    );
                    frame.fill(&bar, accent);
                }
            } else if b > 52.0 {
                // Top nav preview pills
                let nav_pill = rounded_rect_path(l + 12.0, 7.0, 38.0, 13.0, 5.0);
                frame.fill(
                    &nav_pill,
                    Color::from_rgba(accent.r, accent.g, accent.b, 0.28),
                );
                for i in 1..5 {
                    let p =
                        rounded_rect_path(l + 55.0 + (i - 1) as f32 * 24.0, 8.0, 18.0, 11.0, 4.0);
                    frame.fill(&p, card);
                }

                // 3 Bento preview columns matching home_layout.columns
                let body_y = 26.0;
                let body_h = (b - body_y - 14.0).max(20.0);
                let inner_w = nw - 24.0;
                let gap = 7.0;
                let col_w = ((inner_w - gap * 2.0) / 3.0).max(16.0);
                for (slot_idx, kind) in self.layout.columns.iter().enumerate() {
                    let x = l + 12.0 + slot_idx as f32 * (col_w + gap);
                    let card_p = rounded_rect_path(x, body_y, col_w, body_h, 8.0);
                    frame.fill(&card_p, card);
                    frame.stroke(
                        &card_p,
                        canvas::Stroke::default()
                            .with_color(Color::from_rgba(1.0, 1.0, 1.0, 0.08))
                            .with_width(0.8),
                    );
                    match kind {
                        HomeModuleKind::Media => {
                            let cov = rounded_rect_path(x + 7.0, body_y + 7.0, 22.0, 22.0, 4.0);
                            frame.fill(&cov, Color::from_rgba(accent.r, accent.g, accent.b, 0.65));
                            let prog = rounded_rect_path(
                                x + 7.0,
                                body_y + body_h * 0.56,
                                col_w - 14.0,
                                3.0,
                                1.5,
                            );
                            frame.fill(&prog, accent);
                            frame.fill(
                                &canvas::Path::circle(
                                    Point::new(x + col_w / 2.0, body_y + body_h - 14.0),
                                    8.0,
                                ),
                                accent,
                            );
                        }
                        HomeModuleKind::ClockTelemetry => {
                            let clk = rounded_rect_path(
                                x + col_w * 0.22,
                                body_y + 12.0,
                                col_w * 0.56,
                                12.0,
                                4.0,
                            );
                            frame.fill(&clk, Color::from_rgba(ink.r, ink.g, ink.b, 0.78));
                            for ring in 0..2 {
                                let rx = x + col_w * (0.30 + ring as f32 * 0.40);
                                let ry = body_y + body_h - 20.0;
                                frame.stroke(
                                    &canvas::Path::circle(Point::new(rx, ry), 11.0),
                                    canvas::Stroke::default().with_color(accent).with_width(2.2),
                                );
                            }
                        }
                        HomeModuleKind::QuickTiles => {
                            let tw = (col_w - 18.0) / 2.0;
                            let th = (body_h - 18.0) / 2.0;
                            for ti in 0..4 {
                                let tx = x + 6.0 + (ti % 2) as f32 * (tw + 6.0);
                                let ty = body_y + 6.0 + (ti / 2) as f32 * (th + 6.0);
                                let tile_p = rounded_rect_path(tx, ty, tw, th, 6.0);
                                let tile_bg = if ti == 0 || ti == 3 {
                                    Color::from_rgba(accent.r, accent.g, accent.b, 0.72)
                                } else {
                                    Color::from_rgba(1.0, 1.0, 1.0, 0.09)
                                };
                                frame.fill(&tile_p, tile_bg);
                            }
                        }
                    }
                }

                // Centered 36x4 bottom pill handle
                let handle = rounded_rect_path(cx - 14.0, b - 7.0, 28.0, 3.0, 1.5);
                frame.fill(&handle, Color::from_rgba(1.0, 1.0, 1.0, 0.24));
            }
        });
        vec![geometry]
    }
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, radius: f32) -> canvas::Path {
    let r = radius.min(w / 2.0).min(h / 2.0).max(0.0);
    canvas::Path::new(|b| {
        b.move_to(Point::new(x + r, y));
        b.line_to(Point::new(x + w - r, y));
        b.bezier_curve_to(
            Point::new(x + w - r * (1.0 - KAPPA), y),
            Point::new(x + w, y + r * (1.0 - KAPPA)),
            Point::new(x + w, y + r),
        );
        b.line_to(Point::new(x + w, y + h - r));
        b.bezier_curve_to(
            Point::new(x + w, y + h - r * (1.0 - KAPPA)),
            Point::new(x + w - r * (1.0 - KAPPA), y + h),
            Point::new(x + w - r, y + h),
        );
        b.line_to(Point::new(x + r, y + h));
        b.bezier_curve_to(
            Point::new(x + r * (1.0 - KAPPA), y + h),
            Point::new(x, y + h - r * (1.0 - KAPPA)),
            Point::new(x, y + h - r),
        );
        b.line_to(Point::new(x, y + r));
        b.bezier_curve_to(
            Point::new(x, y + r * (1.0 - KAPPA)),
            Point::new(x + r * (1.0 - KAPPA), y),
            Point::new(x + r, y),
        );
        b.close();
    })
}

#[allow(clippy::too_many_arguments)]
fn notch_fill_path(
    l: f32,
    r: f32,
    b: f32,
    ear: f32,
    eh: f32,
    corner: f32,
    ch: f32,
) -> canvas::Path {
    canvas::Path::new(|builder| {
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
    })
}

#[allow(clippy::too_many_arguments)]
fn notch_rim_path(l: f32, r: f32, b: f32, ear: f32, eh: f32, corner: f32, ch: f32) -> canvas::Path {
    canvas::Path::new(|builder| {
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
    })
}
