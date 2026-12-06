use iced::{
    advanced::{
        layout, renderer,
        widget::{tree, Tree},
        Clipboard, Layout, Shell, Widget,
    },
    alignment::{Horizontal, Vertical},
    border, event, gradient, mouse,
    widget::{button, column, container, horizontal_space, mouse_area, row, slider, text},
    Alignment, Background, Border, Color, Element, Gradient, Length, Padding, Point, Radians,
    Rectangle, Shadow, Size, Theme,
};
use xz_core::{
    HomeLayoutConfig, HomeModuleKind, IslandStyle, NotchState, PeekBarConfig, PeekModuleKind,
    SettingsUiTheme, ThemeMode,
};

use super::theme::ThemeTokens;

fn refractive_pill_bg(tokens: ThemeTokens) -> Background {
    let grad = gradient::Linear::new(Radians(std::f32::consts::FRAC_PI_2))
        .add_stop(0.0, tokens.pill_grad_top)
        .add_stop(1.0, tokens.pill_grad_bottom);
    Background::Gradient(Gradient::Linear(grad))
}

pub fn card_box<'a, M: 'a>(
    tokens: ThemeTokens,
    highlighted: bool,
    content: Element<'a, M>,
) -> Element<'a, M> {
    container(content)
        .padding(18)
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(tokens.card_bg)),
            border: Border {
                color: if highlighted {
                    tokens.active_border
                } else if tokens.is_liquid {
                    tokens.border_subtle
                } else {
                    Color::TRANSPARENT
                },
                width: if highlighted {
                    1.0
                } else if tokens.is_liquid {
                    0.75
                } else {
                    0.0
                },
                radius: border::radius(tokens.card_radius),
            },
            shadow: Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, tokens.card_shadow_alpha),
                offset: iced::Vector::new(0.0, 6.0),
                blur_radius: 20.0,
            },
            ..Default::default()
        })
        .into()
}

pub fn grouped_well<'a, M: 'a>(tokens: ThemeTokens, content: Element<'a, M>) -> Element<'a, M> {
    container(content)
        .padding([6, 12])
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(tokens.nested_bg)),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: border::radius(tokens.control_radius + 1.0),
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

fn centered_label<'a, M: 'a>(
    label: &'a str,
    size: f32,
    pad_h: f32,
    height: f32,
    color: Option<Color>,
) -> Element<'a, M> {
    let mut txt = text(label)
        .size(size)
        .line_height(text::LineHeight::Relative(1.0))
        .align_x(Horizontal::Center)
        .align_y(Vertical::Center);
    if let Some(c) = color {
        txt = txt.color(c);
    }
    container(txt)
        .padding(Padding {
            top: 1.0,
            right: pad_h,
            bottom: 0.0,
            left: pad_h,
        })
        .height(Length::Fixed(height))
        .center_x(Length::Shrink)
        .center_y(Length::Fixed(height))
        .into()
}

pub fn secondary_button<'a, M: Clone + 'a>(
    tokens: ThemeTokens,
    label: &'a str,
    active: bool,
    on_press: M,
) -> Element<'a, M> {
    button(centered_label(label, 12.5, 14.0, 32.0, None))
        .padding(0)
        .style(move |_, status| button::Style {
            background: Some(if active {
                refractive_pill_bg(tokens)
            } else if matches!(status, button::Status::Hovered) {
                Background::Color(tokens.control_hover_bg)
            } else {
                Background::Color(tokens.control_bg)
            }),
            text_color: if active && !tokens.is_light {
                Color::WHITE
            } else if active {
                tokens.accent_bright
            } else {
                tokens.text_primary
            },
            border: Border {
                color: if active {
                    tokens.pill_rim
                } else {
                    Color::TRANSPARENT
                },
                width: if active { 0.75 } else { 0.0 },
                radius: border::radius(tokens.control_radius),
            },
            shadow: if active {
                Shadow {
                    color: Color::from_rgba(0.0, 0.0, 0.0, tokens.pill_shadow_alpha * 0.65),
                    offset: iced::Vector::new(0.0, 3.0),
                    blur_radius: 10.0,
                }
            } else {
                Shadow::default()
            },
        })
        .on_press(on_press)
        .into()
}

pub fn compact_icon_button<'a, M: Clone + 'a>(
    tokens: ThemeTokens,
    label: &'a str,
    active: bool,
    on_press: M,
) -> Element<'a, M> {
    button(centered_label(label, 12.0, 9.0, 26.0, None))
        .padding(0)
        .style(move |_, status| button::Style {
            background: Some(if active {
                refractive_pill_bg(tokens)
            } else if matches!(status, button::Status::Hovered) {
                Background::Color(tokens.control_hover_bg)
            } else {
                Background::Color(tokens.control_bg)
            }),
            text_color: if active && !tokens.is_light {
                Color::WHITE
            } else if active {
                tokens.accent_bright
            } else {
                tokens.text_primary
            },
            border: Border {
                color: if active {
                    tokens.pill_rim
                } else {
                    Color::TRANSPARENT
                },
                width: if active { 0.75 } else { 0.0 },
                radius: border::radius((tokens.control_radius - 2.0).max(4.0)),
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
    button(centered_label(label, 12.5, 16.0, 34.0, None))
        .padding(0)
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
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: border::radius(tokens.control_radius),
                },
                shadow: Shadow::default(),
            }
        })
        .on_press(on_press)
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

#[derive(Clone, Copy)]
struct ToggleQuad {
    tokens: ThemeTokens,
    progress: f32,
    stretch: f32,
}

impl<M, Renderer> Widget<M, Theme, Renderer> for ToggleQuad
where
    Renderer: renderer::Renderer,
{
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(44.0), Length::Fixed(24.0))
    }

    fn layout(
        &self,
        _tree: &mut Tree,
        _renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.resolve(Length::Fixed(44.0), Length::Fixed(24.0), Size::ZERO))
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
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
        let border_alpha = (1.0 - p) * self.tokens.toggle_off_border.a;
        renderer.fill_quad(
            renderer::Quad {
                bounds,
                border: Border {
                    color: if border_alpha > 0.01 {
                        Color {
                            a: border_alpha,
                            ..self.tokens.toggle_off_border
                        }
                    } else {
                        Color::TRANSPARENT
                    },
                    width: if border_alpha > 0.01 { 1.2 } else { 0.0 },
                    radius: border::radius(h / 2.0),
                },
                shadow: Shadow::default(),
            },
            Background::Color(bg),
        );

        // Jelly horizontal squash-stretch (18px -> 23px when pressed)
        let knob_h = (h - 6.0).max(4.0);
        let knob_w = knob_h + 5.0 * stretch;
        let travel = (w - 6.0 - knob_w).max(0.0);
        let kx = bounds.x + 3.0 + travel * p;
        let ky = bounds.y + 3.0;
        let knob_color = Color {
            r: self.tokens.toggle_off_knob.r
                + (self.tokens.toggle_on_knob.r - self.tokens.toggle_off_knob.r) * p,
            g: self.tokens.toggle_off_knob.g
                + (self.tokens.toggle_on_knob.g - self.tokens.toggle_off_knob.g) * p,
            b: self.tokens.toggle_off_knob.b
                + (self.tokens.toggle_on_knob.b - self.tokens.toggle_off_knob.b) * p,
            a: 1.0,
        };
        renderer.fill_quad(
            renderer::Quad {
                bounds: Rectangle::new(Point::new(kx, ky), Size::new(knob_w, knob_h)),
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: border::radius(knob_h / 2.0),
                },
                shadow: Shadow::default(),
            },
            Background::Color(knob_color),
        );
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
    let _ = on;
    let switch: Element<'a, M> = Element::new(ToggleQuad {
        tokens,
        progress,
        stretch,
    });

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

#[derive(Clone, Copy, Debug, Default)]
struct SegmentedDragState {
    pressed: bool,
    dragging: bool,
    drag_pos: f32,
    drag_vel: f32,
    origin_x: f32,
    last_x: f32,
    last_emitted: Option<usize>,
}

struct DraggableSegmented<'a, M> {
    tokens: ThemeTokens,
    messages: Vec<M>,
    children: Vec<Element<'a, M>>,
    pos: f32,
    vel: f32,
}

impl<M> DraggableSegmented<'_, M> {
    fn slot_geometry(bounds: Rectangle, count: usize) -> (f32, f32) {
        let pad = 3.0;
        let slot_w = ((bounds.width - pad * 2.0) / count.max(1) as f32).max(1.0);
        (pad, slot_w)
    }

    fn position_for_x(bounds: Rectangle, count: usize, x: f32) -> f32 {
        let (pad, slot_w) = Self::slot_geometry(bounds, count);
        let max_idx = count.saturating_sub(1) as f32;
        (((x - bounds.x - pad) / slot_w) - 0.5).clamp(0.0, max_idx)
    }

    fn click_index_for_x(bounds: Rectangle, count: usize, x: f32) -> usize {
        let (pad, slot_w) = Self::slot_geometry(bounds, count);
        let raw = ((x - bounds.x - pad) / slot_w).floor() as isize;
        raw.clamp(0, count.saturating_sub(1) as isize) as usize
    }
}

impl<M: Clone + 'static> Widget<M, Theme, iced::Renderer> for DraggableSegmented<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<SegmentedDragState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(SegmentedDragState::default())
    }

    fn children(&self) -> Vec<Tree> {
        self.children.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.children);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fixed(34.0))
    }

    fn layout(
        &self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let size = limits.resolve(Length::Fill, Length::Fixed(34.0), Size::ZERO);
        let count = self.children.len().max(1);
        let pad = 3.0;
        let slot_w = ((size.width - pad * 2.0) / count as f32).max(1.0);
        let slot_h = (size.height - pad * 2.0).max(1.0);
        let child_limits =
            layout::Limits::new(Size::new(slot_w, slot_h), Size::new(slot_w, slot_h));

        let nodes = self
            .children
            .iter()
            .zip(tree.children.iter_mut())
            .enumerate()
            .map(|(i, (child, child_tree))| {
                child
                    .as_widget()
                    .layout(child_tree, renderer, &child_limits)
                    .move_to(Point::new(pad + i as f32 * slot_w, pad))
            })
            .collect();

        layout::Node::with_children(size, nodes)
    }

    fn on_event(
        &mut self,
        tree: &mut Tree,
        event: iced::Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        _viewport: &Rectangle,
    ) -> event::Status {
        let bounds = layout.bounds();
        let count = self.messages.len();
        if count == 0 {
            return event::Status::Ignored;
        }
        let state = tree.state.downcast_mut::<SegmentedDragState>();
        let (_, slot_w) = Self::slot_geometry(bounds, count);

        match event {
            iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(p) = cursor.position_in(bounds) {
                    let abs_x = bounds.x + p.x;
                    state.pressed = true;
                    state.dragging = false;
                    state.origin_x = abs_x;
                    state.last_x = abs_x;
                    state.drag_pos = self.pos;
                    state.drag_vel = 0.0;
                    state.last_emitted = None;
                    return event::Status::Captured;
                }
            }
            iced::Event::Mouse(mouse::Event::CursorMoved { position }) if state.pressed => {
                if !state.dragging && (position.x - state.origin_x).abs() >= 3.0 {
                    state.dragging = true;
                }
                if state.dragging {
                    let next_pos = Self::position_for_x(bounds, count, position.x);
                    let delta_slots = (position.x - state.last_x) / slot_w;
                    state.drag_vel =
                        (state.drag_vel * 0.55 + delta_slots * 14.0).clamp(-18.0, 18.0);
                    state.drag_pos = next_pos;
                    state.last_x = position.x;
                    let target_idx = (next_pos.round() as usize).min(count - 1);
                    if state.last_emitted != Some(target_idx) {
                        state.last_emitted = Some(target_idx);
                        shell.publish(self.messages[target_idx].clone());
                    }
                }
                return event::Status::Captured;
            }
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                if state.pressed =>
            {
                let release_x = cursor.position().map_or(state.last_x, |p| p.x);
                let target_idx = if state.dragging {
                    (Self::position_for_x(bounds, count, release_x).round() as usize).min(count - 1)
                } else {
                    Self::click_index_for_x(bounds, count, release_x)
                };
                let already_sent = state.dragging && state.last_emitted == Some(target_idx);
                state.pressed = false;
                state.dragging = false;
                state.drag_vel = 0.0;
                state.last_emitted = None;
                if !already_sent {
                    shell.publish(self.messages[target_idx].clone());
                }
                return event::Status::Captured;
            }
            _ => {}
        }
        event::Status::Ignored
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<SegmentedDragState>();
        if state.dragging {
            mouse::Interaction::Grabbing
        } else if cursor.is_over(layout.bounds()) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;

        let bounds = layout.bounds();
        let w = bounds.width;
        let h = bounds.height;
        let state = tree.state.downcast_ref::<SegmentedDragState>();
        let (pos, vel) = if state.dragging {
            (state.drag_pos, state.drag_vel)
        } else {
            (self.pos, self.vel)
        };

        renderer.fill_quad(
            renderer::Quad {
                bounds,
                border: Border {
                    color: if self.tokens.is_liquid {
                        self.tokens.border_subtle
                    } else {
                        Color::TRANSPARENT
                    },
                    width: if self.tokens.is_liquid { 0.65 } else { 0.0 },
                    radius: border::radius(self.tokens.control_radius),
                },
                shadow: Shadow::default(),
            },
            Background::Color(self.tokens.nested_bg),
        );

        let n = self.children.len().max(1) as f32;
        let pad = 3.0;
        let slot_w = ((w - pad * 2.0) / n).max(4.0);
        let stretch = (vel.abs() * 0.65).min(10.0) + if state.dragging { 2.5 } else { 0.0 };
        let x = bounds.x + (pad + pos * slot_w - stretch * 0.5).clamp(pad, w - pad - slot_w);
        let pill_w = (slot_w + stretch).min((w - pad * 2.0).max(4.0));
        let pill_h = (h - pad * 2.0).max(4.0);
        let pill_bounds = Rectangle::new(Point::new(x, bounds.y + pad), Size::new(pill_w, pill_h));
        renderer.fill_quad(
            renderer::Quad {
                bounds: pill_bounds,
                border: Border {
                    color: self.tokens.pill_rim,
                    width: 0.75,
                    radius: border::radius((self.tokens.control_radius - 2.0).max(4.0)),
                },
                shadow: Shadow {
                    color: Color::from_rgba(0.0, 0.0, 0.0, self.tokens.pill_shadow_alpha),
                    offset: iced::Vector::new(0.0, 3.0),
                    blur_radius: 12.0,
                },
            },
            refractive_pill_bg(self.tokens),
        );

        for ((child, child_tree), child_layout) in self
            .children
            .iter()
            .zip(tree.children.iter())
            .zip(layout.children())
        {
            child.as_widget().draw(
                child_tree,
                renderer,
                theme,
                style,
                child_layout,
                cursor,
                viewport,
            );
        }
    }
}

pub fn segmented_control<'a, M: Clone + 'static>(
    tokens: ThemeTokens,
    items: Vec<(&'a str, bool, M)>,
    spring_pos: f32,
    spring_vel: f32,
) -> Element<'a, M> {
    let mut messages = Vec::with_capacity(items.len());
    let mut children = Vec::with_capacity(items.len());
    for (label, active, msg) in items {
        messages.push(msg);
        children.push(
            container(
                text(label)
                    .size(12)
                    .line_height(text::LineHeight::Relative(1.0))
                    .align_x(Horizontal::Center)
                    .align_y(Vertical::Center)
                    .color(if active {
                        tokens.text_primary
                    } else {
                        tokens.text_secondary
                    }),
            )
            .padding(Padding {
                top: 1.0,
                right: 0.0,
                bottom: 0.0,
                left: 0.0,
            })
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .into(),
        );
    }

    Element::new(DraggableSegmented {
        tokens,
        messages,
        children,
        pos: spring_pos,
        vel: spring_vel,
    })
}

#[derive(Clone, Copy)]
struct SidebarPillQuad {
    tokens: ThemeTokens,
    index_pos: f32,
    index_vel: f32,
    row_height: f32,
    spacing: f32,
}

impl<M, Renderer> Widget<M, Theme, Renderer> for SidebarPillQuad
where
    Renderer: renderer::Renderer,
{
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &self,
        _tree: &mut Tree,
        _renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.resolve(Length::Fill, Length::Fill, Size::ZERO))
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let stride = self.row_height + self.spacing;
        let y = bounds.y + self.index_pos * stride;
        let stretch = (self.index_vel.abs() * 0.5).min(6.0);

        let pill_bounds = Rectangle::new(
            Point::new(bounds.x, y),
            Size::new(bounds.width, self.row_height),
        );
        renderer.fill_quad(
            renderer::Quad {
                bounds: pill_bounds,
                border: Border {
                    color: self.tokens.pill_rim,
                    width: 0.75,
                    radius: border::radius(self.tokens.control_radius),
                },
                shadow: Shadow {
                    color: Color::from_rgba(0.0, 0.0, 0.0, self.tokens.pill_shadow_alpha),
                    offset: iced::Vector::new(0.0, 4.0),
                    blur_radius: 14.0,
                },
            },
            refractive_pill_bg(self.tokens),
        );

        if matches!(
            self.tokens.kind,
            SettingsUiTheme::FluentMica | SettingsUiTheme::PureBlack
        ) {
            let bar_h = 16.0 + stretch;
            let bar_y = y + (self.row_height - bar_h) / 2.0;
            renderer.fill_quad(
                renderer::Quad {
                    bounds: Rectangle::new(
                        Point::new(bounds.x + 2.0, bar_y),
                        Size::new(3.0, bar_h),
                    ),
                    border: Border {
                        color: Color::TRANSPARENT,
                        width: 0.0,
                        radius: border::radius(1.5),
                    },
                    shadow: Shadow::default(),
                },
                Background::Color(self.tokens.nav_indicator),
            );
        }
    }
}

pub fn sidebar_pill_backdrop<'a, M: 'a>(
    tokens: ThemeTokens,
    index_pos: f32,
    index_vel: f32,
    row_height: f32,
    spacing: f32,
    total_height: f32,
) -> Element<'a, M> {
    container(Element::new(SidebarPillQuad {
        tokens,
        index_pos,
        index_vel,
        row_height,
        spacing,
    }))
    .width(Length::Fill)
    .height(Length::Fixed(total_height))
    .into()
}

#[derive(Clone)]
struct PreviewStageQuad {
    ui_theme: SettingsUiTheme,
    tokens: ThemeTokens,
    island_style: IslandStyle,
    notch_theme: ThemeMode,
    preview_state: NotchState,
    anim_height: f32,
    anim_ear: f32,
    anim_bottom: f32,
    island_width: f32,
    glass_opacity: f32,
    blur_downscale: u32,
    layout: HomeLayoutConfig,
    peek_bar: PeekBarConfig,
}

#[allow(clippy::too_many_arguments)]
fn qrect<Renderer: renderer::Renderer>(
    renderer: &mut Renderer,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: border::Radius,
    bg: Background,
    border_color: Color,
    border_width: f32,
    shadow: Shadow,
) {
    if w <= 0.2 || h <= 0.2 {
        return;
    }
    renderer.fill_quad(
        renderer::Quad {
            bounds: Rectangle::new(Point::new(x, y), Size::new(w, h)),
            border: Border {
                color: border_color,
                width: border_width,
                radius,
            },
            shadow,
        },
        bg,
    );
}

pub fn peek_kind_color(kind: PeekModuleKind) -> Color {
    match kind {
        PeekModuleKind::MiniMedia | PeekModuleKind::Waveform => Color::from_rgb8(79, 139, 255),
        PeekModuleKind::Microphone => Color::from_rgb8(251, 113, 133),
        PeekModuleKind::Battery => Color::from_rgb8(52, 211, 153),
        PeekModuleKind::Cpu => Color::from_rgb8(56, 189, 248),
        PeekModuleKind::Gpu | PeekModuleKind::PluginRings => Color::from_rgb8(129, 140, 248),
        PeekModuleKind::Memory | PeekModuleKind::Clock => Color::from_rgb8(96, 165, 250),
        PeekModuleKind::Network => Color::from_rgb8(251, 191, 36),
        PeekModuleKind::DiskIo => Color::from_rgb8(45, 212, 191),
        PeekModuleKind::Pomodoro => Color::from_rgb8(244, 63, 94),
        PeekModuleKind::BluetoothBattery => Color::from_rgb8(56, 189, 248),
        PeekModuleKind::Privacy => Color::from_rgb8(34, 197, 94),
    }
}

impl<M, Renderer> Widget<M, Theme, Renderer> for PreviewStageQuad
where
    Renderer: renderer::Renderer,
{
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fixed(186.0))
    }

    fn layout(
        &self,
        _tree: &mut Tree,
        _renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.resolve(Length::Fill, Length::Fixed(186.0), Size::ZERO))
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let b = layout.bounds();
        let w = b.width;
        let h = b.height;

        let anim_pulse = 0.0002 * (self.anim_height % 2.0);
        let (base_top, base_bot, mid_silk) = match (self.ui_theme, self.notch_theme) {
            (_, ThemeMode::Light) => (
                Color::from_rgb8(186, 206, 232),
                Color::from_rgb8(216, 228, 244),
                Color::from_rgba(0.29, 0.56, 0.96, 0.34 + anim_pulse),
            ),
            (SettingsUiTheme::FluentMica, _) => (
                Color::from_rgb8(11, 19, 34),
                Color::from_rgb8(22, 40, 68),
                Color::from_rgba(0.18, 0.56, 0.88, 0.32 + anim_pulse),
            ),
            (SettingsUiTheme::PureBlack, _) => (
                Color::from_rgb8(4, 6, 12),
                Color::from_rgb8(11, 18, 34),
                Color::from_rgba(0.18, 0.44, 0.90, 0.24 + anim_pulse),
            ),
            (
                SettingsUiTheme::ObsidianGlass
                | SettingsUiTheme::LiquidGlass
                | SettingsUiTheme::FrostedSplit,
                _,
            ) => (
                Color::from_rgb8(9, 13, 22),
                Color::from_rgb8(16, 26, 46),
                Color::from_rgba(0.22, 0.48, 0.96, 0.30 + anim_pulse),
            ),
        };

        renderer.with_layer(b, |renderer| {
            let wp_grad = gradient::Linear::new(Radians(std::f32::consts::FRAC_PI_4 * 1.15))
                .add_stop(0.0, base_top)
                .add_stop(0.52, mid_silk)
                .add_stop(1.0, base_bot);
            qrect(
                renderer,
                b.x,
                b.y,
                w,
                h,
                border::radius(self.tokens.card_radius),
                Background::Gradient(Gradient::Linear(wp_grad)),
                Color::TRANSPARENT,
                0.0,
                Shadow::default(),
            );

            let scale = ((w - 56.0) / self.island_width.max(360.0))
                .min((h - 22.0) / 276.0)
                .clamp(0.32, 0.66);
            let nw = self.island_width * scale;
            let nh = (self.anim_height * scale).max(5.0);
            let ear = (self.anim_ear * scale).max(4.0);
            let corner = (self.anim_bottom * scale).min(nw / 2.0);
            let is_capsule = self.island_style == IslandStyle::Capsule;
            let top_corner = if is_capsule {
                corner.min(nh / 2.0)
            } else {
                0.0
            };
            let shell_radius = border::Radius {
                top_left: top_corner,
                top_right: top_corner,
                bottom_left: if is_capsule && nh < 48.0 {
                    corner.min(nh / 2.0)
                } else {
                    corner
                },
                bottom_right: if is_capsule && nh < 48.0 {
                    corner.min(nh / 2.0)
                } else {
                    corner
                },
            };
            let cx = b.x + w / 2.0;
            let l = cx - nw / 2.0;
            let r = cx + nw / 2.0;
            let top = if is_capsule {
                b.y + (10.0 * scale).clamp(4.0, 9.0)
            } else {
                b.y
            };

            let is_liquid = self.notch_theme == ThemeMode::LiquidGlass;
            if self.notch_theme != ThemeMode::PureBlack {
                let frost_alpha = (0.18 * (self.blur_downscale as f32 / 12.0)).clamp(0.08, 0.28);
                qrect(
                    renderer,
                    l,
                    top,
                    nw,
                    nh,
                    shell_radius,
                    Background::Color(if is_liquid {
                        Color::from_rgba8(56, 189, 248, frost_alpha * 1.15)
                    } else {
                        Color::from_rgba(0.32, 0.56, 0.94, frost_alpha)
                    }),
                    Color::TRANSPARENT,
                    0.0,
                    Shadow::default(),
                );
            }

            let fill_color = match self.notch_theme {
                ThemeMode::PureBlack => Color::BLACK,
                ThemeMode::PureBlackGlass => Color::from_rgba(0.0, 0.0, 0.0, self.glass_opacity),
                ThemeMode::LiquidGlass => Color::from_rgba8(22, 34, 58, self.glass_opacity * 0.62),
                ThemeMode::Dark | ThemeMode::Auto => Color {
                    r: 11.0 / 255.0,
                    g: 14.0 / 255.0,
                    b: 21.0 / 255.0,
                    a: self.glass_opacity.max(0.86),
                },
                ThemeMode::Light => Color {
                    r: 238.0 / 255.0,
                    g: 240.0 / 255.0,
                    b: 245.0 / 255.0,
                    a: self.glass_opacity.max(0.80),
                },
            };
            let rim_color = match self.notch_theme {
                ThemeMode::LiquidGlass => Color::from_rgba(1.0, 1.0, 1.0, 0.46),
                ThemeMode::PureBlack => Color::from_rgba(1.0, 1.0, 1.0, 0.06),
                ThemeMode::Light => Color::from_rgba(0.06, 0.09, 0.16, 0.12),
                _ => Color::from_rgba(1.0, 1.0, 1.0, 0.10),
            };
            // Soft outer feathered drop halo across all 6 island themes (hollow outer rings keep glass center pure)
            for (expand, f_alpha) in [(9.0_f32, 0.04_f32), (5.0, 0.08), (2.2, 0.13)] {
                let halo_alpha = if self.notch_theme == ThemeMode::Light {
                    f_alpha * 0.65
                } else {
                    f_alpha
                };
                qrect(
                    renderer,
                    l - expand,
                    top - expand,
                    nw + expand * 2.0,
                    nh + expand * 2.0,
                    border::Radius {
                        top_left: if is_capsule {
                            top_corner + expand * 0.85
                        } else {
                            0.0
                        },
                        top_right: if is_capsule {
                            top_corner + expand * 0.85
                        } else {
                            0.0
                        },
                        bottom_left: corner + expand * 0.85,
                        bottom_right: corner + expand * 0.85,
                    },
                    Background::Color(Color::TRANSPARENT),
                    Color::from_rgba(0.02, 0.03, 0.06, halo_alpha),
                    expand,
                    Shadow::default(),
                );
            }
            if !is_capsule {
                let ear_w = (ear * 0.7).clamp(2.0, 14.0);
                qrect(
                    renderer,
                    l - ear_w,
                    top,
                    nw + ear_w * 2.0,
                    (nh * 0.22).clamp(2.0, 8.0),
                    border::Radius {
                        top_left: 0.0,
                        top_right: 0.0,
                        bottom_left: 4.0,
                        bottom_right: 4.0,
                    },
                    Background::Color(Color {
                        a: (fill_color.a * 0.72).clamp(0.15, 0.9),
                        ..fill_color
                    }),
                    Color::TRANSPARENT,
                    0.0,
                    Shadow::default(),
                );
            }
            qrect(
                renderer,
                l,
                top,
                nw,
                nh,
                shell_radius,
                Background::Color(fill_color),
                rim_color,
                1.1,
                Shadow::default(),
            );

            if is_liquid {
                qrect(
                    renderer,
                    l + 2.0,
                    top + 2.0,
                    nw - 4.0,
                    nh - 4.0,
                    border::Radius {
                        top_left: if is_capsule {
                            (top_corner - 2.0).max(0.0)
                        } else {
                            0.0
                        },
                        top_right: if is_capsule {
                            (top_corner - 2.0).max(0.0)
                        } else {
                            0.0
                        },
                        bottom_left: (corner - 2.0).max(0.0),
                        bottom_right: (corner - 2.0).max(0.0),
                    },
                    Background::Color(Color::TRANSPARENT),
                    Color::from_rgba8(186, 230, 253, 0.35),
                    1.0,
                    Shadow::default(),
                );
            }

            let accent = if is_liquid {
                Color::from_rgb8(125, 211, 252)
            } else {
                self.tokens.accent_bright
            };
            let ink = if self.notch_theme == ThemeMode::Light {
                Color::from_rgb8(16, 18, 24)
            } else {
                Color::from_rgb8(244, 246, 250)
            };
            let card = match self.notch_theme {
                ThemeMode::Light => Color::from_rgba(1.0, 1.0, 1.0, 0.60),
                ThemeMode::LiquidGlass => Color::from_rgba(1.0, 1.0, 1.0, 0.20),
                _ => Color::from_rgba(1.0, 1.0, 1.0, 0.065),
            };

            if nh < 14.0 {
                let bar_w = (nw * 0.16).clamp(24.0, 58.0);
                qrect(
                    renderer,
                    cx - bar_w / 2.0,
                    top + (nh - 2.2).max(1.2) * 0.5,
                    bar_w,
                    2.2,
                    border::radius(999),
                    Background::Color(accent),
                    Color::TRANSPARENT,
                    0.0,
                    Shadow::default(),
                );
            } else if self.preview_state != NotchState::ExpandedPanel && nh < 64.0 {
                let mut cursor_x = l + 10.0;
                let limit_r = r - 8.0;
                for item in self.peek_bar.items.iter().filter(|item| item.enabled) {
                    let col = peek_kind_color(item.kind);
                    let slot_w = match item.kind {
                        PeekModuleKind::MiniMedia => 76.0,
                        PeekModuleKind::Waveform => 28.0,
                        PeekModuleKind::Microphone | PeekModuleKind::Battery => 18.0,
                        PeekModuleKind::Cpu | PeekModuleKind::Gpu | PeekModuleKind::Memory => 34.0,
                        PeekModuleKind::Network | PeekModuleKind::DiskIo => 38.0,
                        PeekModuleKind::Clock => 28.0,
                        PeekModuleKind::PluginRings => 30.0,
                        PeekModuleKind::Pomodoro => 34.0,
                        PeekModuleKind::BluetoothBattery => 30.0,
                        PeekModuleKind::Privacy => 16.0,
                    };
                    if cursor_x + slot_w > limit_r {
                        break;
                    }
                    match item.kind {
                        PeekModuleKind::MiniMedia => {
                            let cover = (nh - 8.0).clamp(10.0, 18.0);
                            qrect(
                                renderer,
                                cursor_x,
                                top + (nh - cover) / 2.0,
                                cover,
                                cover,
                                border::radius(4),
                                Background::Color(col),
                                Color::TRANSPARENT,
                                0.0,
                                Shadow::default(),
                            );
                            qrect(
                                renderer,
                                cursor_x + cover + 5.0,
                                top + nh * 0.40,
                                (slot_w - cover - 9.0).max(14.0),
                                (nh * 0.22).max(3.5),
                                border::radius(2),
                                Background::Color(Color { a: 0.72, ..ink }),
                                Color::TRANSPARENT,
                                0.0,
                                Shadow::default(),
                            );
                        }
                        PeekModuleKind::Waveform => {
                            for (i, amp) in [0.35_f32, 0.72, 0.50, 0.84, 0.44].iter().enumerate() {
                                let bh = (*amp * nh * 0.58).max(3.0);
                                qrect(
                                    renderer,
                                    cursor_x + i as f32 * 4.8,
                                    top + (nh - bh) / 2.0,
                                    2.4,
                                    bh,
                                    border::radius(999),
                                    Background::Color(col),
                                    Color::TRANSPARENT,
                                    0.0,
                                    Shadow::default(),
                                );
                            }
                        }
                        PeekModuleKind::Microphone | PeekModuleKind::Battery => {
                            let rs = 13.0;
                            qrect(
                                renderer,
                                cursor_x + 2.0,
                                top + (nh - rs) / 2.0,
                                rs,
                                rs,
                                border::radius(999),
                                Background::Color(Color::TRANSPARENT),
                                col,
                                1.8,
                                Shadow::default(),
                            );
                        }
                        PeekModuleKind::Cpu | PeekModuleKind::Gpu | PeekModuleKind::Memory => {
                            let rs = 14.0;
                            let ry = top + (nh - rs) / 2.0;
                            qrect(
                                renderer,
                                cursor_x,
                                ry,
                                rs,
                                rs,
                                border::radius(999),
                                Background::Color(Color::TRANSPARENT),
                                col,
                                1.9,
                                Shadow::default(),
                            );
                            qrect(
                                renderer,
                                cursor_x + 17.0,
                                ry + 2.0,
                                13.0,
                                3.5,
                                border::radius(2),
                                Background::Color(Color { a: 0.80, ..ink }),
                                Color::TRANSPARENT,
                                0.0,
                                Shadow::default(),
                            );
                            qrect(
                                renderer,
                                cursor_x + 17.0,
                                ry + 8.5,
                                11.0,
                                3.0,
                                border::radius(2),
                                Background::Color(Color { a: 0.55, ..col }),
                                Color::TRANSPARENT,
                                0.0,
                                Shadow::default(),
                            );
                        }
                        PeekModuleKind::Network | PeekModuleKind::DiskIo => {
                            let ry = top + nh * 0.28;
                            qrect(
                                renderer,
                                cursor_x + 2.0,
                                ry,
                                slot_w - 6.0,
                                3.2,
                                border::radius(2),
                                Background::Color(col),
                                Color::TRANSPARENT,
                                0.0,
                                Shadow::default(),
                            );
                            qrect(
                                renderer,
                                cursor_x + 2.0,
                                ry + 6.8,
                                slot_w - 10.0,
                                3.2,
                                border::radius(2),
                                Background::Color(Color { a: 0.68, ..ink }),
                                Color::TRANSPARENT,
                                0.0,
                                Shadow::default(),
                            );
                        }
                        PeekModuleKind::Clock => {
                            qrect(
                                renderer,
                                cursor_x + 2.0,
                                top + (nh - 7.0) * 0.5,
                                slot_w - 4.0,
                                7.0,
                                border::radius(3),
                                Background::Color(Color { a: 0.78, ..ink }),
                                Color::TRANSPARENT,
                                0.0,
                                Shadow::default(),
                            );
                        }
                        PeekModuleKind::PluginRings => {
                            for ri in 0..3 {
                                let c = [
                                    Color::from_rgb8(129, 140, 248),
                                    Color::from_rgb8(52, 211, 153),
                                    Color::from_rgb8(56, 189, 248),
                                ][ri];
                                qrect(
                                    renderer,
                                    cursor_x + ri as f32 * 9.5,
                                    top + (nh - 9.0) * 0.5,
                                    8.0,
                                    8.0,
                                    border::radius(999),
                                    Background::Color(Color::TRANSPARENT),
                                    c,
                                    1.6,
                                    Shadow::default(),
                                );
                            }
                        }
                        PeekModuleKind::Pomodoro | PeekModuleKind::BluetoothBattery => {
                            qrect(
                                renderer,
                                cursor_x + 1.0,
                                top + (nh - 6.0) * 0.5,
                                6.0,
                                6.0,
                                border::radius(999),
                                Background::Color(col),
                                Color::TRANSPARENT,
                                0.0,
                                Shadow::default(),
                            );
                            qrect(
                                renderer,
                                cursor_x + 10.0,
                                top + (nh - 6.0) * 0.5,
                                (slot_w - 12.0).max(10.0),
                                6.0,
                                border::radius(3),
                                Background::Color(Color { a: 0.72, ..ink }),
                                Color::TRANSPARENT,
                                0.0,
                                Shadow::default(),
                            );
                        }
                        PeekModuleKind::Privacy => {
                            qrect(
                                renderer,
                                cursor_x + 1.0,
                                top + (nh - 5.5) * 0.5,
                                5.5,
                                5.5,
                                border::radius(999),
                                Background::Color(Color::from_rgb8(34, 197, 94)),
                                Color::TRANSPARENT,
                                0.0,
                                Shadow::default(),
                            );
                            qrect(
                                renderer,
                                cursor_x + 9.0,
                                top + (nh - 5.5) * 0.5,
                                5.5,
                                5.5,
                                border::radius(999),
                                Background::Color(Color::from_rgb8(245, 158, 11)),
                                Color::TRANSPARENT,
                                0.0,
                                Shadow::default(),
                            );
                        }
                    }
                    cursor_x += slot_w + 5.0;
                }
            } else if nh > 52.0 {
                let nav_colors = [
                    Color::from_rgb8(241, 245, 249),
                    Color::from_rgb8(148, 163, 184),
                    Color::from_rgb8(148, 163, 184),
                    Color::from_rgb8(148, 163, 184),
                    Color::from_rgb8(148, 163, 184),
                ];
                let mut nav_x = l + 12.0;
                for (i, c) in nav_colors.into_iter().enumerate() {
                    let active = i == 0;
                    let pill_w = if active { 34.0 } else { 15.0 };
                    if active {
                        qrect(
                            renderer,
                            nav_x,
                            top + 7.0,
                            pill_w,
                            13.0,
                            border::radius(999),
                            Background::Color(Color::from_rgba(
                                1.0,
                                1.0,
                                1.0,
                                if is_liquid { 0.27 } else { 0.16 },
                            )),
                            Color::from_rgba(1.0, 1.0, 1.0, if is_liquid { 0.58 } else { 0.24 }),
                            0.8,
                            Shadow::default(),
                        );
                        qrect(
                            renderer,
                            nav_x + 5.0,
                            top + 10.5,
                            6.0,
                            6.0,
                            border::radius(2),
                            Background::Color(Color::TRANSPARENT),
                            ink,
                            1.2,
                            Shadow::default(),
                        );
                        qrect(
                            renderer,
                            nav_x + 14.0,
                            top + 12.0,
                            14.0,
                            3.0,
                            border::radius(1.5),
                            Background::Color(Color { a: 0.90, ..ink }),
                            Color::TRANSPARENT,
                            0.0,
                            Shadow::default(),
                        );
                    } else {
                        qrect(
                            renderer,
                            nav_x + 4.0,
                            top + 10.5,
                            6.0,
                            6.0,
                            border::radius(2),
                            Background::Color(Color::TRANSPARENT),
                            c,
                            1.1,
                            Shadow::default(),
                        );
                        if i == 1 {
                            qrect(
                                renderer,
                                nav_x + 9.0,
                                top + 8.5,
                                3.5,
                                3.5,
                                border::radius(999),
                                Background::Color(Color::from_rgb8(255, 77, 79)),
                                Color::TRANSPARENT,
                                0.0,
                                Shadow::default(),
                            );
                        }
                    }
                    nav_x += pill_w + 4.0;
                }
                // Right-side Pin & Settings minimal outline icons
                for i in 0..2 {
                    let x = r - 12.0 - 15.0 - i as f32 * 18.0;
                    qrect(
                        renderer,
                        x + 4.0,
                        top + 10.5,
                        6.5,
                        6.5,
                        border::radius(if i == 0 { 3.5 } else { 2.0 }),
                        Background::Color(Color::TRANSPARENT),
                        Color::from_rgba(0.92, 0.95, 1.0, 0.80),
                        1.1,
                        Shadow::default(),
                    );
                }

                let body_y = top + 26.0;
                let body_h = (nh - 40.0).max(20.0);
                let inner_w = nw - 24.0;
                // Unified continuous glass surface (Tracel-inspired) with delicate 1px vertical hairlines
                qrect(
                    renderer,
                    l + 12.0,
                    body_y,
                    inner_w,
                    body_h,
                    border::radius(10),
                    Background::Color(card),
                    Color::TRANSPARENT,
                    0.0,
                    Shadow::default(),
                );
                let col_w = (inner_w / 3.0).max(16.0);
                for div_i in 1..3 {
                    let dx = l + 12.0 + div_i as f32 * col_w;
                    qrect(
                        renderer,
                        dx,
                        body_y + 8.0,
                        1.0,
                        (body_h - 16.0).max(6.0),
                        border::radius(0),
                        Background::Color(Color::from_rgba(
                            1.0,
                            1.0,
                            1.0,
                            if self.notch_theme == ThemeMode::Light {
                                0.20
                            } else {
                                0.11
                            },
                        )),
                        Color::TRANSPARENT,
                        0.0,
                        Shadow::default(),
                    );
                }
                for (slot_idx, kind) in self.layout.columns.iter().enumerate() {
                    let x = l + 12.0 + slot_idx as f32 * col_w;
                    match kind {
                        HomeModuleKind::Media => {
                            qrect(
                                renderer,
                                x + 7.0,
                                body_y + 7.0,
                                22.0,
                                22.0,
                                border::radius(4),
                                Background::Color(Color { a: 0.78, ..accent }),
                                Color::TRANSPARENT,
                                0.0,
                                Shadow::default(),
                            );
                            qrect(
                                renderer,
                                x + 7.0,
                                body_y + body_h * 0.56,
                                col_w - 14.0,
                                3.0,
                                border::radius(999),
                                Background::Color(accent),
                                Color::TRANSPARENT,
                                0.0,
                                Shadow::default(),
                            );
                            qrect(
                                renderer,
                                x + col_w / 2.0 - 8.0,
                                body_y + body_h - 22.0,
                                16.0,
                                16.0,
                                border::radius(999),
                                Background::Color(accent),
                                Color::TRANSPARENT,
                                0.0,
                                Shadow::default(),
                            );
                        }
                        HomeModuleKind::ClockTelemetry => {
                            qrect(
                                renderer,
                                x + col_w * 0.22,
                                body_y + 12.0,
                                col_w * 0.56,
                                12.0,
                                border::radius(4),
                                Background::Color(Color { a: 0.78, ..ink }),
                                Color::TRANSPARENT,
                                0.0,
                                Shadow::default(),
                            );
                            for (ring, rc) in [
                                Color::from_rgb8(56, 189, 248),
                                Color::from_rgb8(129, 140, 248),
                                Color::from_rgb8(96, 165, 250),
                            ]
                            .into_iter()
                            .enumerate()
                            {
                                let rx = x + col_w * (0.22 + ring as f32 * 0.28) - 8.5;
                                let ry = body_y + body_h - 32.0;
                                // Recessed BrimDeck-style gauge pod + luminous arc + mini segmented LEDs
                                qrect(
                                    renderer,
                                    rx - 2.0,
                                    ry - 2.0,
                                    21.0,
                                    25.0,
                                    border::radius(5),
                                    Background::Color(Color::from_rgba(0.03, 0.04, 0.08, 0.34)),
                                    Color::TRANSPARENT,
                                    0.0,
                                    Shadow::default(),
                                );
                                qrect(
                                    renderer,
                                    rx,
                                    ry,
                                    17.0,
                                    17.0,
                                    border::radius(999),
                                    Background::Color(Color::TRANSPARENT),
                                    rc,
                                    2.2,
                                    Shadow::default(),
                                );
                                qrect(
                                    renderer,
                                    rx + 2.0,
                                    ry + 19.0,
                                    13.0,
                                    2.2,
                                    border::radius(1),
                                    Background::Color(Color { a: 0.72, ..rc }),
                                    Color::TRANSPARENT,
                                    0.0,
                                    Shadow::default(),
                                );
                            }
                        }
                        HomeModuleKind::QuickTiles => {
                            let tw = (col_w - 14.0) / 2.0;
                            let th = (body_h - 14.0) / 2.0;
                            for ti in 0..4 {
                                let tx = x + 6.0 + (ti % 2) as f32 * (tw + 4.0);
                                let ty = body_y + 5.0 + (ti / 2) as f32 * (th + 4.0);
                                let cx_tile = tx + tw * 0.5;
                                let glyph_y = ty + (th * 0.24).max(2.0);
                                let stroke_c = if ti == 0 {
                                    ink
                                } else {
                                    Color { a: 0.62, ..ink }
                                };
                                qrect(
                                    renderer,
                                    cx_tile - 5.5,
                                    glyph_y,
                                    11.0,
                                    11.0,
                                    border::radius(3.5),
                                    Background::Color(Color::TRANSPARENT),
                                    stroke_c,
                                    1.2,
                                    Shadow::default(),
                                );
                                qrect(
                                    renderer,
                                    cx_tile - 8.5,
                                    glyph_y + 13.5,
                                    17.0,
                                    2.2,
                                    border::radius(1.1),
                                    Background::Color(Color {
                                        a: 0.55,
                                        ..stroke_c
                                    }),
                                    Color::TRANSPARENT,
                                    0.0,
                                    Shadow::default(),
                                );
                            }
                        }
                        HomeModuleKind::SystemRings
                        | HomeModuleKind::Pomodoro
                        | HomeModuleKind::Notes => {}
                    }
                }
                qrect(
                    renderer,
                    cx - 14.0,
                    top + nh - 7.0,
                    28.0,
                    3.0,
                    border::radius(999),
                    Background::Color(Color::from_rgba(1.0, 1.0, 1.0, 0.28)),
                    Color::TRANSPARENT,
                    0.0,
                    Shadow::default(),
                );
            }
        });
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CaptionIconKind {
    Minimize,
    Maximize,
    Restore,
    Close,
}

#[derive(Clone, Copy)]
struct CaptionIconQuad {
    kind: CaptionIconKind,
    color: Color,
}

impl<M, Renderer> Widget<M, Theme, Renderer> for CaptionIconQuad
where
    Renderer: renderer::Renderer,
{
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(12.0), Length::Fixed(12.0))
    }

    fn layout(
        &self,
        _tree: &mut Tree,
        _renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.resolve(Length::Fixed(12.0), Length::Fixed(12.0), Size::ZERO))
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let b = layout.bounds();
        let cx = b.x + b.width * 0.5;
        let cy = b.y + b.height * 0.5;
        match self.kind {
            CaptionIconKind::Minimize => {
                qrect(
                    renderer,
                    cx - 5.0,
                    cy - 0.6,
                    10.0,
                    1.3,
                    border::radius(1),
                    Background::Color(self.color),
                    Color::TRANSPARENT,
                    0.0,
                    Shadow::default(),
                );
            }
            CaptionIconKind::Maximize => {
                qrect(
                    renderer,
                    cx - 4.75,
                    cy - 4.75,
                    9.5,
                    9.5,
                    border::radius(1.5),
                    Background::Color(Color::TRANSPARENT),
                    self.color,
                    1.2,
                    Shadow::default(),
                );
            }
            CaptionIconKind::Restore => {
                qrect(
                    renderer,
                    cx - 2.5,
                    cy - 4.5,
                    7.0,
                    7.0,
                    border::radius(1.2),
                    Background::Color(Color::TRANSPARENT),
                    Color {
                        a: self.color.a * 0.72,
                        ..self.color
                    },
                    1.1,
                    Shadow::default(),
                );
                qrect(
                    renderer,
                    cx - 4.5,
                    cy - 2.5,
                    7.0,
                    7.0,
                    border::radius(1.2),
                    Background::Color(Color::TRANSPARENT),
                    self.color,
                    1.2,
                    Shadow::default(),
                );
            }
            CaptionIconKind::Close => {
                for step in -4..=4 {
                    let s = step as f32;
                    qrect(
                        renderer,
                        cx + s - 0.7,
                        cy + s - 0.7,
                        1.45,
                        1.45,
                        border::radius(0.4),
                        Background::Color(self.color),
                        Color::TRANSPARENT,
                        0.0,
                        Shadow::default(),
                    );
                    qrect(
                        renderer,
                        cx + s - 0.7,
                        cy - s - 0.7,
                        1.45,
                        1.45,
                        border::radius(0.4),
                        Background::Color(self.color),
                        Color::TRANSPARENT,
                        0.0,
                        Shadow::default(),
                    );
                }
            }
        }
    }
}

pub fn window_caption_button<'a, M: Clone + 'a>(
    tokens: ThemeTokens,
    kind: CaptionIconKind,
    is_close: bool,
    on_press: M,
) -> Element<'a, M> {
    let icon = container(Element::new(CaptionIconQuad {
        kind,
        color: tokens.text_primary,
    }))
    .width(Length::Fill)
    .height(Length::Fill)
    .center_x(Length::Fill)
    .center_y(Length::Fill);

    button(icon)
        .width(Length::Fixed(42.0))
        .height(Length::Fixed(34.0))
        .padding(0)
        .style(move |_, status| {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            let bg = if hovered && is_close {
                Color::from_rgba(0.91, 0.14, 0.22, 0.90)
            } else if hovered {
                tokens.control_hover_bg
            } else {
                Color::TRANSPARENT
            };
            button::Style {
                background: Some(Background::Color(bg)),
                text_color: tokens.text_primary,
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: border::radius(if is_close { 8.0 } else { 7.0 }),
                },
                ..Default::default()
            }
        })
        .on_press(on_press)
        .into()
}

#[allow(clippy::too_many_arguments)]
pub fn preview_stage_view<'a, M: 'a>(
    ui_theme: SettingsUiTheme,
    tokens: ThemeTokens,
    island_style: IslandStyle,
    notch_theme: ThemeMode,
    preview_state: NotchState,
    anim_height: f32,
    anim_ear: f32,
    anim_bottom: f32,
    island_width: f32,
    glass_opacity: f32,
    blur_downscale: u32,
    layout: HomeLayoutConfig,
    peek_bar: PeekBarConfig,
) -> Element<'a, M> {
    Element::new(PreviewStageQuad {
        ui_theme,
        tokens,
        island_style,
        notch_theme,
        preview_state,
        anim_height,
        anim_ear,
        anim_bottom,
        island_width,
        glass_opacity,
        blur_downscale,
        layout,
        peek_bar,
    })
}

/// Renders a crisp quiet-zone QR matrix directly via `iced` quads (zero external dependencies).
struct QrMatrixQuad {
    size: usize,
    modules: Vec<bool>,
    pixel_size: f32,
}

impl<M, R: renderer::Renderer> Widget<M, Theme, R> for QrMatrixQuad {
    fn size(&self) -> Size<Length> {
        let side = (self.size + 4) as f32 * self.pixel_size;
        Size::new(Length::Fixed(side), Length::Fixed(side))
    }

    fn layout(&self, _tree: &mut Tree, _renderer: &R, limits: &layout::Limits) -> layout::Node {
        let side = (self.size + 4) as f32 * self.pixel_size;
        layout::Node::new(limits.resolve(Length::Fixed(side), Length::Fixed(side), Size::ZERO))
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut R,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        renderer.fill_quad(
            renderer::Quad {
                bounds,
                border: Border {
                    color: Color::from_rgba(0.0, 0.0, 0.0, 0.08),
                    width: 1.0,
                    radius: border::radius(10.0),
                },
                shadow: Shadow::default(),
            },
            Background::Color(Color::WHITE),
        );
        if self.size == 0 || self.modules.len() < self.size * self.size {
            return;
        }
        let cell = (bounds.width.min(bounds.height) / (self.size + 4) as f32).max(1.0);
        let ox = bounds.x + cell * 2.0;
        let oy = bounds.y + cell * 2.0;
        let dark = Background::Color(Color::from_rgb8(0x0F, 0x17, 0x2A));
        for row in 0..self.size {
            for col in 0..self.size {
                if self.modules[row * self.size + col] {
                    renderer.fill_quad(
                        renderer::Quad {
                            bounds: Rectangle {
                                x: ox + col as f32 * cell,
                                y: oy + row as f32 * cell,
                                width: cell + 0.15,
                                height: cell + 0.15,
                            },
                            border: Border::default(),
                            shadow: Shadow::default(),
                        },
                        dark,
                    );
                }
            }
        }
    }
}

pub fn qr_matrix_view<'a, M: 'a>(
    size: usize,
    modules: Vec<bool>,
    pixel_size: f32,
) -> Element<'a, M> {
    Element::new(QrMatrixQuad {
        size,
        modules,
        pixel_size,
    })
}
