use iced::{
    advanced::{layout, renderer, widget::Tree, Layout, Widget},
    border, mouse, Background, Border, Color, Element, Length, Point, Rectangle, Shadow, Size,
    Theme,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NavIcon {
    General,
    Personalization,
    Widgets,
    Notifications,
    Performance,
    Plugins,
    Display,
    About,
    Memory,
}

impl NavIcon {
    pub fn view<'a, M: 'a>(self, color: Color, size: f32) -> Element<'a, M> {
        Element::new(NavIconQuad {
            kind: self,
            color,
            size,
        })
    }
}

#[derive(Clone, Copy)]
struct NavIconQuad {
    kind: NavIcon,
    color: Color,
    size: f32,
}

fn fill_solid<Renderer: renderer::Renderer>(
    renderer: &mut Renderer,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    color: Color,
) {
    renderer.fill_quad(
        renderer::Quad {
            bounds: Rectangle::new(Point::new(x, y), Size::new(w, h)),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: border::radius(radius),
            },
            shadow: Shadow::default(),
        },
        Background::Color(color),
    );
}

#[allow(clippy::too_many_arguments)]
fn stroke_box<Renderer: renderer::Renderer>(
    renderer: &mut Renderer,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    width: f32,
    color: Color,
) {
    renderer.fill_quad(
        renderer::Quad {
            bounds: Rectangle::new(Point::new(x, y), Size::new(w, h)),
            border: Border {
                color,
                width,
                radius: border::radius(radius),
            },
            shadow: Shadow::default(),
        },
        Background::Color(Color::TRANSPARENT),
    );
}

impl<M, Renderer> Widget<M, Theme, Renderer> for NavIconQuad
where
    Renderer: renderer::Renderer,
{
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(self.size), Length::Fixed(self.size))
    }

    fn layout(
        &self,
        _tree: &mut Tree,
        _renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.resolve(
            Length::Fixed(self.size),
            Length::Fixed(self.size),
            Size::ZERO,
        ))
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
        let x = b.x;
        let y = b.y;
        let s = b.width.min(b.height);
        let c = self.color;
        let muted = Color { a: c.a * 0.45, ..c };
        let stroke = (s * 0.095).max(1.3);

        match self.kind {
            NavIcon::General => {
                for (ry, kx) in [(0.24_f32, 0.34_f32), (0.50, 0.66), (0.76, 0.42)] {
                    let ly = y + s * ry - stroke * 0.5;
                    fill_solid(renderer, x + s * 0.10, ly, s * 0.80, stroke, 999.0, muted);
                    let r = stroke * 1.45;
                    fill_solid(
                        renderer,
                        x + s * kx - r,
                        y + s * ry - r,
                        r * 2.0,
                        r * 2.0,
                        999.0,
                        c,
                    );
                }
            }
            NavIcon::Personalization => {
                stroke_box(
                    renderer,
                    x + s * 0.10,
                    y + s * 0.14,
                    s * 0.56,
                    s * 0.56,
                    3.0,
                    stroke,
                    muted,
                );
                stroke_box(
                    renderer,
                    x + s * 0.32,
                    y + s * 0.32,
                    s * 0.58,
                    s * 0.58,
                    3.0,
                    stroke,
                    c,
                );
                fill_solid(
                    renderer,
                    x + s * 0.50,
                    y + s * 0.50,
                    s * 0.22,
                    s * 0.22,
                    999.0,
                    c,
                );
            }
            NavIcon::Performance => {
                for (i, amp) in [0.34_f32, 0.58, 0.82, 0.52].iter().enumerate() {
                    let bw = s * 0.14;
                    let gap = s * 0.09;
                    let bx = x + s * 0.09 + i as f32 * (bw + gap);
                    let bh = s * (*amp);
                    let by = y + s * 0.88 - bh;
                    let col = if i == 2 { c } else { muted };
                    fill_solid(renderer, bx, by, bw, bh, 999.0, col);
                }
            }
            NavIcon::Plugins => {
                let cell = s * 0.34;
                stroke_box(
                    renderer,
                    x + s * 0.12,
                    y + s * 0.12,
                    cell,
                    cell,
                    2.2,
                    stroke,
                    c,
                );
                fill_solid(renderer, x + s * 0.56, y + s * 0.10, cell, cell, 2.2, c);
                stroke_box(
                    renderer,
                    x + s * 0.12,
                    y + s * 0.54,
                    cell,
                    cell,
                    2.2,
                    stroke,
                    muted,
                );
                stroke_box(
                    renderer,
                    x + s * 0.54,
                    y + s * 0.54,
                    cell,
                    cell,
                    2.2,
                    stroke,
                    c,
                );
            }
            NavIcon::Display => {
                stroke_box(
                    renderer,
                    x + s * 0.08,
                    y + s * 0.16,
                    s * 0.84,
                    s * 0.54,
                    2.6,
                    stroke,
                    c,
                );
                fill_solid(
                    renderer,
                    x + s * 0.43,
                    y + s * 0.70,
                    s * 0.14,
                    s * 0.12,
                    0.0,
                    muted,
                );
                fill_solid(
                    renderer,
                    x + s * 0.28,
                    y + s * 0.82,
                    s * 0.44,
                    stroke,
                    999.0,
                    c,
                );
            }
            NavIcon::About => {
                stroke_box(
                    renderer,
                    x + s * 0.10,
                    y + s * 0.10,
                    s * 0.80,
                    s * 0.80,
                    999.0,
                    stroke,
                    c,
                );
                fill_solid(
                    renderer,
                    x + s * 0.44,
                    y + s * 0.27,
                    s * 0.12,
                    s * 0.12,
                    999.0,
                    c,
                );
                fill_solid(
                    renderer,
                    x + s * 0.44,
                    y + s * 0.46,
                    s * 0.12,
                    s * 0.28,
                    999.0,
                    c,
                );
            }
            NavIcon::Widgets => {
                stroke_box(
                    renderer,
                    x + s * 0.12,
                    y + s * 0.12,
                    s * 0.34,
                    s * 0.34,
                    2.2,
                    stroke,
                    c,
                );
                fill_solid(
                    renderer,
                    x + s * 0.54,
                    y + s * 0.12,
                    s * 0.34,
                    s * 0.34,
                    2.2,
                    muted,
                );
                fill_solid(
                    renderer,
                    x + s * 0.12,
                    y + s * 0.54,
                    s * 0.34,
                    s * 0.34,
                    2.2,
                    muted,
                );
                stroke_box(
                    renderer,
                    x + s * 0.54,
                    y + s * 0.54,
                    s * 0.34,
                    s * 0.34,
                    2.2,
                    stroke,
                    c,
                );
            }
            NavIcon::Notifications => {
                stroke_box(
                    renderer,
                    x + s * 0.22,
                    y + s * 0.16,
                    s * 0.56,
                    s * 0.52,
                    4.5,
                    stroke,
                    c,
                );
                fill_solid(
                    renderer,
                    x + s * 0.16,
                    y + s * 0.64,
                    s * 0.68,
                    stroke,
                    1.0,
                    c,
                );
                fill_solid(
                    renderer,
                    x + s * 0.40,
                    y + s * 0.78,
                    s * 0.20,
                    s * 0.12,
                    999.0,
                    c,
                );
                fill_solid(
                    renderer,
                    x + s * 0.66,
                    y + s * 0.14,
                    s * 0.18,
                    s * 0.18,
                    999.0,
                    muted,
                );
            }
            NavIcon::Memory => {
                stroke_box(
                    renderer,
                    x + s * 0.22,
                    y + s * 0.22,
                    s * 0.56,
                    s * 0.56,
                    2.2,
                    stroke,
                    c,
                );
                fill_solid(
                    renderer,
                    x + s * 0.36,
                    y + s * 0.36,
                    s * 0.28,
                    s * 0.28,
                    1.2,
                    muted,
                );
                for pin in [0.35_f32, 0.65] {
                    fill_solid(
                        renderer,
                        x + s * pin - stroke * 0.5,
                        y + s * 0.08,
                        stroke,
                        s * 0.14,
                        1.0,
                        c,
                    );
                    fill_solid(
                        renderer,
                        x + s * pin - stroke * 0.5,
                        y + s * 0.78,
                        stroke,
                        s * 0.14,
                        1.0,
                        c,
                    );
                    fill_solid(
                        renderer,
                        x + s * 0.08,
                        y + s * pin - stroke * 0.5,
                        s * 0.14,
                        stroke,
                        1.0,
                        c,
                    );
                    fill_solid(
                        renderer,
                        x + s * 0.78,
                        y + s * pin - stroke * 0.5,
                        s * 0.14,
                        stroke,
                        1.0,
                        c,
                    );
                }
            }
        }
    }
}
