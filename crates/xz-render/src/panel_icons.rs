use super::*;
use xz_core::QuickTileKind;

#[derive(Clone, Copy)]
pub(crate) enum Icon {
    Home,
    Notifications,
    System,
    Clipboard,
    Plugins,
    Pin,
    Settings,
    Microphone,
    MicMuted,
    BatteryBolt,
    NetUp,
    NetDown,
    DiskDrive,
}

pub(super) struct PanelIcons {
    symbols: [ID2D1PathGeometry; 13],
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
        let outline = |lines: &[&[(f32, f32)]]| {
            path(&|s| {
                for vertices in lines {
                    figure(s, vertices, false);
                }
            })
        };
        let arrow = |d: f32| {
            outline(&[
                &[(0., 7. * d), (0., -7. * d)],
                &[(-5., -2. * d), (0., -7. * d), (5., -2. * d)],
            ])
        };
        let mic = |muted| {
            path(&|s| {
                figure(
                    s,
                    &[
                        (-3., -6.),
                        (-2., -8.),
                        (2., -8.),
                        (3., -6.),
                        (3., 0.),
                        (2., 2.),
                        (-2., 2.),
                        (-3., 0.),
                    ],
                    true,
                );
                figure(
                    s,
                    &[
                        (-6., -1.),
                        (-6., 2.),
                        (-3., 5.),
                        (3., 5.),
                        (6., 2.),
                        (6., -1.),
                    ],
                    false,
                );
                figure(s, &[(0., 5.), (0., 8.)], false);
                figure(s, &[(-3., 8.), (3., 8.)], false);
                if muted {
                    figure(s, &[(-8., -9.), (8., 8.)], false);
                }
            })
        };
        Ok(Self {
            symbols: [
                outline(&[
                    &[(-9., -1.), (0., -9.), (9., -1.)],
                    &[
                        (-7., -2.),
                        (-7., 8.),
                        (-2., 8.),
                        (-2., 2.),
                        (2., 2.),
                        (2., 8.),
                        (7., 8.),
                        (7., -2.),
                    ],
                ])?,
                outline(&[
                    &[
                        (-8., 4.),
                        (-6., 1.),
                        (-6., -3.),
                        (-4., -7.),
                        (0., -8.),
                        (4., -7.),
                        (6., -3.),
                        (6., 1.),
                        (8., 4.),
                        (-8., 4.),
                    ],
                    &[(-2., 7.), (0., 8.), (2., 7.)],
                ])?,
                path(&|s| {
                    figure(s, &[(-6., -6.), (6., -6.), (6., 6.), (-6., 6.)], true);
                    figure(
                        s,
                        &[(-3., 0.), (-1., 0.), (0., -3.), (2., 3.), (3., 0.)],
                        false,
                    );
                    for d in [-1., 1.] {
                        for p in [-3., 3.] {
                            figure(s, &[(p, 6. * d), (p, 9. * d)], false);
                            figure(s, &[(6. * d, p), (9. * d, p)], false);
                        }
                    }
                })?,
                outline(&[
                    &[
                        (-4., -6.),
                        (-7., -6.),
                        (-7., 8.),
                        (7., 8.),
                        (7., -6.),
                        (4., -6.),
                    ],
                    &[(-4., -8.), (4., -8.), (4., -4.), (-4., -4.), (-4., -8.)],
                    &[(-3., 0.), (3., 0.)],
                    &[(-3., 4.), (2., 4.)],
                ])?,
                path(&|s| {
                    for x in [-8., 2.] {
                        for y in [-8., 2.] {
                            figure(
                                s,
                                &[(x, y), (x + 6., y), (x + 6., y + 6.), (x, y + 6.)],
                                true,
                            );
                        }
                    }
                })?,
                outline(&[
                    &[
                        (-2., -9.),
                        (7., 0.),
                        (4., 1.),
                        (1., 0.),
                        (-1., 5.),
                        (-7., -1.),
                        (-2., -3.),
                        (-3., -6.),
                        (-2., -9.),
                    ],
                    &[(-4., 2.), (-9., 8.)],
                ])?,
                path(&|s| {
                    let teeth: [(f32, f32); 32] = std::array::from_fn(|i| {
                        let angle = i as f32 * std::f32::consts::TAU / 32.;
                        let r = if matches!(i % 4, 1 | 2) { 8.5 } else { 6.6 };
                        (r * angle.cos(), r * angle.sin())
                    });
                    figure(s, &teeth, true);
                    let center: [(f32, f32); 12] = std::array::from_fn(|i| {
                        let a = i as f32 * std::f32::consts::TAU / 12.;
                        (2.7 * a.cos(), 2.7 * a.sin())
                    });
                    figure(s, &center, true);
                })?,
                mic(false)?,
                mic(true)?,
                path(&|s| {
                    figure(
                        s,
                        &[
                            (1., -9.),
                            (-6., 1.),
                            (-1., 1.),
                            (-2., 9.),
                            (6., -2.),
                            (1., -2.),
                        ],
                        true,
                    )
                })?,
                arrow(1.)?,
                arrow(-1.)?,
                outline(&[
                    &[
                        (-8., 0.),
                        (-5., -5.),
                        (5., -5.),
                        (8., 0.),
                        (8., 5.),
                        (-8., 5.),
                        (-8., 0.),
                        (8., 0.),
                    ],
                    &[(3., 2.5), (5., 2.5)],
                ])?,
            ],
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

    pub(crate) fn symbol(&self, icon: Icon, x: f32, y: f32, scale: f32, ink: D2D1_COLOR_F) {
        self.draw_icon(
            &self.icons.symbols[icon as usize],
            (x, y),
            scale,
            ink,
            matches!(icon, Icon::BatteryBolt),
        );
    }

    pub(crate) fn slot_transform(
        &self,
        center: (f32, f32),
        offset: (f32, f32),
        scale: f32,
        tilt: f32,
    ) -> Matrix3x2 {
        let mut prev = Matrix3x2::default();
        unsafe { self.ctx.GetTransform(&mut prev) };
        let (sin, cos) = tilt.sin_cos();
        let (a, b) = (scale * cos, scale * sin);
        let tx = center.0 + offset.0 - a * center.0 + b * center.1;
        let ty = center.1 + offset.1 - b * center.0 - a * center.1;
        unsafe {
            self.ctx.SetTransform(&Matrix3x2 {
                M11: a * prev.M11 + b * prev.M21,
                M12: a * prev.M12 + b * prev.M22,
                M21: a * prev.M21 - b * prev.M11,
                M22: a * prev.M22 - b * prev.M12,
                M31: prev.M31 + tx * prev.M11 + ty * prev.M21,
                M32: prev.M32 + tx * prev.M12 + ty * prev.M22,
            })
        };
        prev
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
