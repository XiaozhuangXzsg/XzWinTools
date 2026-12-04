use super::*;
use xz_core::QuickTileKind;

pub(super) struct PanelIcons {
    expand: ID2D1PathGeometry,
    pointer: ID2D1PathGeometry,
    mute: ID2D1PathGeometry,
    moon: ID2D1PathGeometry,
    previous: ID2D1PathGeometry,
    next: ID2D1PathGeometry,
    play: ID2D1PathGeometry,
    pause: ID2D1PathGeometry,
}

impl PanelIcons {
    pub(super) fn new(factory: &ID2D1Factory) -> Result<Self> {
        let path = |draw: &dyn Fn(&ID2D1GeometrySink)| unsafe {
            let geometry = factory.CreatePathGeometry()?;
            let sink = geometry.Open()?;
            draw(&sink);
            sink.Close()?;
            Ok::<_, Error>(geometry)
        };
        let figure = |sink: &ID2D1GeometrySink, vertices: &[(f32, f32)], closed: bool| unsafe {
            let (x, y) = vertices[0];
            sink.BeginFigure(point(x, y), D2D1_FIGURE_BEGIN_FILLED);
            for &(x, y) in &vertices[1..] {
                sink.AddLine(point(x, y));
            }
            sink.EndFigure(if closed {
                D2D1_FIGURE_END_CLOSED
            } else {
                D2D1_FIGURE_END_OPEN
            });
        };
        let skip = |direction: f32| {
            path(&|s| {
                figure(
                    s,
                    &[
                        (-6. * direction, -6.),
                        (3. * direction, 0.),
                        (-6. * direction, 6.),
                    ],
                    true,
                );
                figure(
                    s,
                    &[
                        (4. * direction, -6.),
                        (6. * direction, -6.),
                        (6. * direction, 6.),
                        (4. * direction, 6.),
                    ],
                    true,
                );
            })
        };
        Ok(Self {
            expand: path(&|s| {
                for (x, y) in [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)] {
                    figure(
                        s,
                        &[(3. * x, 8. * y), (8. * x, 8. * y), (8. * x, 3. * y)],
                        false,
                    );
                    figure(s, &[(8. * x, 8. * y), (3. * x, 3. * y)], false);
                }
            })?,
            pointer: path(&|s| {
                figure(
                    s,
                    &[
                        (-6., -9.),
                        (8., 1.),
                        (2., 2.),
                        (5., 8.),
                        (2., 9.),
                        (-1., 3.),
                        (-5., 7.),
                    ],
                    true,
                )
            })?,
            mute: path(&|s| {
                figure(
                    s,
                    &[
                        (-8., -3.),
                        (-5., -3.),
                        (0., -7.),
                        (0., 7.),
                        (-5., 3.),
                        (-8., 3.),
                    ],
                    true,
                );
                figure(s, &[(4., -3.), (6., 0.), (5., 2.)], false);
                figure(s, &[(-7., -9.), (8., 8.)], false);
            })?,
            moon: path(&|s| unsafe {
                s.BeginFigure(point(0., -9.), D2D1_FIGURE_BEGIN_FILLED);
                for (a, b, c) in [
                    ((-12., -7.), (-11., 9.), (1., 9.)),
                    ((5., 9.), (8., 7.), (9., 4.)),
                    ((0., 7.), (-6., -2.), (0., -9.)),
                ] {
                    s.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: point(a.0, a.1),
                        point2: point(b.0, b.1),
                        point3: point(c.0, c.1),
                    });
                }
                s.EndFigure(D2D1_FIGURE_END_CLOSED);
            })?,
            previous: skip(-1.)?,
            next: skip(1.)?,
            play: path(&|s| figure(s, &[(-5., -8.), (8., 0.), (-5., 8.)], true))?,
            pause: path(&|s| {
                for x in [-6., 2.] {
                    figure(s, &[(x, -7.), (x + 4., -7.), (x + 4., 7.), (x, 7.)], true);
                }
            })?,
        })
    }
}

impl Graphics {
    pub fn tile_icon(&self, kind: QuickTileKind, x: f32, y: f32, scale: f32, ink: D2D1_COLOR_F) {
        let path = match kind {
            QuickTileKind::HoverExpand => &self.icons.expand,
            QuickTileKind::ClickThrough => &self.icons.pointer,
            QuickTileKind::Mute => &self.icons.mute,
            QuickTileKind::FocusMode => &self.icons.moon,
        };
        self.draw_icon(path, (x, y), scale, ink, kind == QuickTileKind::FocusMode);
    }

    pub fn playback_icon(
        &self,
        index: usize,
        playing: bool,
        x: f32,
        y: f32,
        scale: f32,
        ink: D2D1_COLOR_F,
    ) {
        let path = match index {
            0 => &self.icons.previous,
            2 => &self.icons.next,
            _ if playing => &self.icons.pause,
            _ => &self.icons.play,
        };
        self.draw_icon(path, (x, y), scale, ink, true);
    }

    fn draw_icon(
        &self,
        path: &ID2D1PathGeometry,
        (x, y): (f32, f32),
        scale: f32,
        ink: D2D1_COLOR_F,
        filled: bool,
    ) {
        unsafe {
            let mut prev = Matrix3x2::default();
            self.ctx.GetTransform(&mut prev);
            self.ctx.SetTransform(&Matrix3x2 {
                M11: prev.M11 * scale,
                M12: prev.M12 * scale,
                M21: prev.M21 * scale,
                M22: prev.M22 * scale,
                M31: prev.M31 + x * prev.M11 + y * prev.M21,
                M32: prev.M32 + x * prev.M12 + y * prev.M22,
            });
            self.brush.SetColor(&ink);
            if filled {
                self.ctx.FillGeometry(path, &self.brush, None);
            } else {
                self.ctx.DrawGeometry(path, &self.brush, 1.65, None);
            }
            self.ctx.SetTransform(&prev);
        }
    }
}
