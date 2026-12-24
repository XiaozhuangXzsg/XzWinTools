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
    Check,
    Mail,
    Lyrics,
    Waveform,
    Loop,
    Volume,
    LogOut,
    SleepTimer,
    Headphones,
    Bluetooth,
    ChevronLeft,
    ChevronRight,
    Workbench,
    Folder,
    Plus,
    Widgets,
    Spark,
    Lock,
    Moon,
    Sun,
    Reset,
    AudioRoute,
    SwapSource,
    MusicNote,
    CollapsePill,
    VolumeMuted,
}

pub(super) struct PanelIcons {
    symbols: [ID2D1PathGeometry; 39],
    expand: ID2D1PathGeometry,
    pointer: ID2D1PathGeometry,
    mute: ID2D1PathGeometry,
    moon: ID2D1PathGeometry,
    previous: ID2D1PathGeometry,
    next: ID2D1PathGeometry,
    play: ID2D1PathGeometry,
    pause: ID2D1PathGeometry,
}

fn line(sink: &ID2D1GeometrySink, vertices: &[(f32, f32)], closed: bool) {
    unsafe {
        sink.BeginFigure(
            point(vertices[0].0, vertices[0].1),
            D2D1_FIGURE_BEGIN_FILLED,
        );
        for &(x, y) in &vertices[1..] {
            sink.AddLine(point(x, y));
        }
        finish(sink, closed);
    }
}

fn finish(sink: &ID2D1GeometrySink, closed: bool) {
    unsafe {
        sink.EndFigure(if closed {
            D2D1_FIGURE_END_CLOSED
        } else {
            D2D1_FIGURE_END_OPEN
        })
    }
}

fn curve(sink: &ID2D1GeometrySink, first: (f32, f32), second: (f32, f32), end: (f32, f32)) {
    unsafe {
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: point(first.0, first.1),
            point2: point(second.0, second.1),
            point3: point(end.0, end.1),
        });
    }
}

fn rounded(sink: &ID2D1GeometrySink, left: f32, top: f32, width: f32, height: f32, radius: f32) {
    let right = left + width;
    let bottom = top + height;
    let tangent = radius * (1. - 0.552_284_8);
    unsafe {
        sink.BeginFigure(point(left + radius, top), D2D1_FIGURE_BEGIN_FILLED);
        sink.AddLine(point(right - radius, top));
        curve(
            sink,
            (right - tangent, top),
            (right, top + tangent),
            (right, top + radius),
        );
        sink.AddLine(point(right, bottom - radius));
        curve(
            sink,
            (right, bottom - tangent),
            (right - tangent, bottom),
            (right - radius, bottom),
        );
        sink.AddLine(point(left + radius, bottom));
        curve(
            sink,
            (left + tangent, bottom),
            (left, bottom - tangent),
            (left, bottom - radius),
        );
        sink.AddLine(point(left, top + radius));
        curve(
            sink,
            (left, top + tangent),
            (left + tangent, top),
            (left + radius, top),
        );
        finish(sink, true);
    }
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
        let outline = |lines: &[&[(f32, f32)]]| {
            path(&|sink| {
                for vertices in lines {
                    line(sink, vertices, false);
                }
            })
        };
        let arrow = |direction: f32| {
            outline(&[
                &[(0., 7. * direction), (0., -7. * direction)],
                &[
                    (-5., -2. * direction),
                    (0., -7. * direction),
                    (5., -2. * direction),
                ],
            ])
        };
        let triangle = |sink: &ID2D1GeometrySink, direction: f32, tip: f32| {
            line(
                sink,
                &[
                    (-5. * direction, -6.),
                    (tip * direction, 0.),
                    (-5. * direction, 6.),
                ],
                true,
            );
        };
        let skip = |direction: f32| {
            path(&|sink| {
                triangle(sink, direction, 3.);
                line(sink, &[(6. * direction, -6.), (6. * direction, 6.)], false);
            })
        };
        let mic = |muted| {
            path(&|sink| unsafe {
                rounded(sink, -3., -8., 6., 10., 3.);
                sink.BeginFigure(point(-6., -1.), D2D1_FIGURE_BEGIN_FILLED);
                curve(sink, (-6., 7.), (6., 7.), (6., -1.));
                finish(sink, false);
                line(sink, &[(0., 5.), (0., 8.)], false);
                line(sink, &[(-3., 8.), (3., 8.)], false);
                if muted {
                    line(sink, &[(-8., -9.), (8., 8.)], false);
                }
            })
        };
        Ok(Self {
            symbols: [
                path(&|sink| unsafe {
                    sink.BeginFigure(point(-8., -1.), D2D1_FIGURE_BEGIN_FILLED);
                    sink.AddLine(point(-1.3, -7.));
                    curve(sink, (-0.5, -7.7), (0.5, -7.7), (1.3, -7.));
                    sink.AddLine(point(8., -1.));
                    finish(sink, false);
                    sink.BeginFigure(point(-6., -2.5), D2D1_FIGURE_BEGIN_FILLED);
                    sink.AddLine(point(-6., 5.));
                    curve(sink, (-6., 6.4), (-5.4, 7.), (-4., 7.));
                    sink.AddLine(point(-2., 7.));
                    sink.AddLine(point(-2., 3.));
                    curve(sink, (-2., 0.4), (2., 0.4), (2., 3.));
                    sink.AddLine(point(2., 7.));
                    sink.AddLine(point(4., 7.));
                    curve(sink, (5.4, 7.), (6., 6.4), (6., 5.));
                    sink.AddLine(point(6., -2.5));
                    finish(sink, false);
                })?,
                path(&|sink| unsafe {
                    sink.BeginFigure(point(-7., 7.), D2D1_FIGURE_BEGIN_FILLED);
                    sink.AddLine(point(-6., 3.5));
                    curve(sink, (-7.2, 2.3), (-8., 0.8), (-8., -1.));
                    curve(sink, (-8., -8.9), (8., -8.9), (8., -1.));
                    curve(sink, (8., 4.), (3., 6.8), (-2.6, 5.));
                    finish(sink, true);
                })?,
                outline(&[&[(-8., 4.), (-2., -2.), (2., 2.), (8., -4.)]])?,
                path(&|sink| unsafe {
                    rounded(sink, -3.5, -8.5, 7., 4., 1.5);
                    sink.BeginFigure(point(3.5, -6.5), D2D1_FIGURE_BEGIN_FILLED);
                    curve(sink, (6., -6.5), (6.5, -6.), (6.5, -4.5));
                    sink.AddLine(point(6.5, 5.));
                    curve(sink, (6.5, 6.5), (6., 7.), (4.5, 7.));
                    sink.AddLine(point(-4.5, 7.));
                    curve(sink, (-6., 7.), (-6.5, 6.5), (-6.5, 5.));
                    sink.AddLine(point(-6.5, -4.5));
                    curve(sink, (-6.5, -6.), (-6., -6.5), (-3.5, -6.5));
                    finish(sink, false);
                    line(sink, &[(-2.5, -0.5), (2.5, -0.5)], false);
                    line(sink, &[(-2.5, 3.), (1., 3.)], false);
                })?,
                path(&|sink| {
                    for left in [-7.5, 1.5] {
                        for top in [-7.5, 1.5] {
                            rounded(sink, left, top, 6., 6., 1.3);
                        }
                    }
                })?,
                path(&|sink| unsafe {
                    sink.BeginFigure(point(1.5, -8.), D2D1_FIGURE_BEGIN_FILLED);
                    sink.AddLine(point(8., -1.5));
                    sink.AddLine(point(5., -1.));
                    sink.AddLine(point(2., 2.));
                    curve(sink, (2.5, 3.8), (2., 5.1), (1., 6.));
                    sink.AddLine(point(-6., -1.));
                    curve(sink, (-5.1, -2.), (-3.8, -2.5), (-2., -2.));
                    sink.AddLine(point(1., -5.));
                    finish(sink, true);
                    line(sink, &[(-2.5, 2.5), (-8., 8.)], false);
                })?,
                path(&|sink| unsafe {
                    let step = std::f32::consts::TAU / 16.;
                    let position = |index: usize| {
                        let (sin, cos) = (index as f32 * step).sin_cos();
                        let radius = if index.is_multiple_of(2) { 8.2 } else { 6.5 };
                        (radius * cos, radius * sin, sin, cos)
                    };
                    sink.BeginFigure(point(8.2, 0.), D2D1_FIGURE_BEGIN_FILLED);
                    for index in 0..16 {
                        let (x, y, sin, cos) = position(index);
                        let (next_x, next_y, next_sin, next_cos) = position(index + 1);
                        curve(
                            sink,
                            (x - sin * 1.1, y + cos * 1.1),
                            (next_x + next_sin * 1.1, next_y - next_cos * 1.1),
                            (next_x, next_y),
                        );
                    }
                    finish(sink, true);
                    rounded(sink, -2.6, -2.6, 5.2, 5.2, 2.6);
                })?,
                mic(false)?,
                mic(true)?,
                path(&|sink| {
                    line(
                        sink,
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
                path(&|sink| {
                    rounded(sink, -8., -1., 16., 6., 1.7);
                    line(sink, &[(-7.7, 0.), (-5., -5.), (5., -5.), (7.7, 0.)], false);
                    line(sink, &[(3., 2.), (5., 2.)], false);
                })?,
                outline(&[&[(-7., 0.), (-2., 5.), (7., -5.)]])?,
                path(&|sink| {
                    rounded(sink, -8., -6., 16., 12., 2.);
                    line(sink, &[(-7.5, -4.), (0., 1.), (7.5, -4.)], false);
                })?,
                outline(&[
                    &[(-7., -6.), (7., -6.)],
                    &[(-7., -1.), (7., -1.)],
                    &[(-7., 4.), (2., 4.)],
                    &[(5., 2.), (7., 4.), (5., 6.)],
                ])?,
                outline(&[
                    &[(-8., -2.), (-8., 2.)],
                    &[(-4., -5.), (-4., 5.)],
                    &[(0., -8.), (0., 8.)],
                    &[(4., -5.), (4., 5.)],
                    &[(8., -2.), (8., 2.)],
                ])?,
                outline(&[
                    &[(-7., -1.), (-7., -5.), (7., -5.)],
                    &[(4., -8.), (7., -5.), (4., -2.)],
                    &[(7., 1.), (7., 5.), (-7., 5.)],
                    &[(-4., 8.), (-7., 5.), (-4., 2.)],
                ])?,
                path(&|sink| unsafe {
                    line(
                        sink,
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
                    for (x, y) in [(3., 3.), (6., 6.)] {
                        sink.BeginFigure(point(x, -y), D2D1_FIGURE_BEGIN_HOLLOW);
                        curve(sink, (x + 2., -y * 0.5), (x + 2., y * 0.5), (x, y));
                        finish(sink, false);
                    }
                })?,
                // Lucide log-out: door, shaft and chevron.
                outline(&[
                    &[(0., -7.), (-7., -7.), (-7., 7.), (0., 7.)],
                    &[(-2., 0.), (8., 0.)],
                    &[(4., -4.), (8., 0.), (4., 4.)],
                ])?,
                // SleepTimer: clean clock ring + 12/3 o'clock hands.
                path(&|sink| {
                    rounded(sink, -7., -7., 14., 14., 7.);
                    line(sink, &[(0., -4.2), (0., 0.), (3.2, 1.5)], false);
                })?,
                // Headphones: arc + clean symmetric earcups.
                path(&|sink| unsafe {
                    sink.BeginFigure(point(-7., 1.), D2D1_FIGURE_BEGIN_FILLED);
                    curve(sink, (-7., -8.5), (7., -8.5), (7., 1.));
                    finish(sink, false);
                    rounded(sink, -7.5, 0., 3.5, 6.5, 1.6);
                    rounded(sink, 4., 0., 3.5, 6.5, 1.6);
                })?,
                // Bluetooth: crisp classic rune.
                outline(&[&[
                    (-3.5, -4.),
                    (3.5, 3.),
                    (0., 7.),
                    (0., -7.),
                    (3.5, -3.),
                    (-3.5, 4.),
                ]])?,
                outline(&[&[(2.5, -4.5), (-2.5, 0.), (2.5, 4.5)]])?,
                outline(&[&[(-2.5, -4.5), (2.5, 0.), (-2.5, 4.5)]])?,
                // Workbench: layered focus workspace tray + handle stroke.
                path(&|sink| {
                    rounded(sink, -7.5, -4.5, 15., 11., 2.2);
                    line(
                        sink,
                        &[(-3.2, -4.5), (-3.2, -7.), (3.2, -7.), (3.2, -4.5)],
                        false,
                    );
                    line(sink, &[(-7.2, 0.), (7.2, 0.)], false);
                })?,
                // Folder: clean rounded file shelf contour.
                path(&|sink| unsafe {
                    sink.BeginFigure(point(-7.5, -5.5), D2D1_FIGURE_BEGIN_FILLED);
                    sink.AddLine(point(-1.8, -5.5));
                    sink.AddLine(point(0.2, -3.5));
                    sink.AddLine(point(6., -3.5));
                    curve(sink, (7.2, -3.5), (7.5, -3.), (7.5, -1.8));
                    sink.AddLine(point(7.5, 4.8));
                    curve(sink, (7.5, 6.), (7., 6.5), (5.8, 6.5));
                    sink.AddLine(point(-5.8, 6.5));
                    curve(sink, (-7., 6.5), (-7.5, 6.), (-7.5, 4.8));
                    finish(sink, true);
                })?,
                // Plus: crisp centered hairline cross.
                outline(&[&[(-5., 0.), (5., 0.)], &[(0., -5.), (0., 5.)]])?,
                // Widgets: refined 2x2 rounded grid.
                path(&|sink| {
                    rounded(sink, -6.2, -6.2, 4.9, 4.9, 1.3);
                    rounded(sink, 1.3, -6.2, 4.9, 4.9, 1.3);
                    rounded(sink, -6.2, 1.3, 4.9, 4.9, 1.3);
                    rounded(sink, 1.3, 1.3, 4.9, 4.9, 1.3);
                })?,
                // Spark: Gemini four-point star.
                path(&|sink| unsafe {
                    sink.BeginFigure(point(0., -7.2), D2D1_FIGURE_BEGIN_FILLED);
                    curve(sink, (0.9, -2.0), (2.0, -0.9), (7.2, 0.));
                    curve(sink, (2.0, 0.9), (0.9, 2.0), (0., 7.2));
                    curve(sink, (-0.9, 2.0), (-2.0, 0.9), (-7.2, 0.));
                    curve(sink, (-2.0, -0.9), (-0.9, -2.0), (0., -7.2));
                    finish(sink, true);
                })?,
                // Lock: Apple SF-style padlock body + shackle arc.
                path(&|sink| unsafe {
                    rounded(sink, -5.8, -1.0, 11.6, 8.2, 2.2);
                    sink.BeginFigure(point(-3.4, -1.0), D2D1_FIGURE_BEGIN_HOLLOW);
                    sink.AddLine(point(-3.4, -4.0));
                    curve(sink, (-3.4, -8.0), (3.4, -8.0), (3.4, -4.0));
                    sink.AddLine(point(3.4, -1.0));
                    finish(sink, false);
                })?,
                // Moon: refined crescent for DND / Sleep Timer.
                path(&|sink| unsafe {
                    sink.BeginFigure(point(1.2, -7.2), D2D1_FIGURE_BEGIN_HOLLOW);
                    curve(sink, (-7.6, -6.4), (-7.6, 7.2), (1.4, 7.2));
                    curve(sink, (4.4, 7.2), (6.5, 5.4), (7.2, 3.0));
                    curve(sink, (0.4, 5.2), (-3.8, -1.6), (1.2, -7.2));
                    finish(sink, true);
                })?,
                // Sun: center disc + 8 crisp radial rays for display brightness.
                path(&|sink| {
                    rounded(sink, -3.2, -3.2, 6.4, 6.4, 3.2);
                    for &(x1, y1, x2, y2) in &[
                        (0.0, -7.8, 0.0, -5.6),
                        (0.0, 5.6, 0.0, 7.8),
                        (-7.8, 0.0, -5.6, 0.0),
                        (5.6, 0.0, 7.8, 0.0),
                        (-5.5, -5.5, -4.0, -4.0),
                        (4.0, 4.0, 5.5, 5.5),
                        (-5.5, 5.5, -4.0, 4.0),
                        (4.0, -4.0, 5.5, -5.5),
                    ] {
                        line(sink, &[(x1, y1), (x2, y2)], false);
                    }
                })?,
                // Reset: counter-clockwise arc + arrowhead for timer reset.
                path(&|sink| unsafe {
                    sink.BeginFigure(point(-5.4, -3.6), D2D1_FIGURE_BEGIN_HOLLOW);
                    curve(sink, (-2.6, -8.2), (6.4, -7.4), (6.8, 0.0));
                    curve(sink, (7.0, 6.8), (-1.4, 8.8), (-5.4, 4.2));
                    finish(sink, false);
                    line(sink, &[(-6.6, -7.2), (-5.4, -3.4), (-1.8, -4.2)], false);
                })?,
                // AudioRoute: AirPlay-style concentric broadcast arcs + upward triangle base.
                path(&|sink| unsafe {
                    sink.BeginFigure(point(-6.8, 1.8), D2D1_FIGURE_BEGIN_HOLLOW);
                    curve(sink, (-8.8, -6.2), (8.8, -6.2), (6.8, 1.8));
                    finish(sink, false);
                    sink.BeginFigure(point(-4.0, 1.4), D2D1_FIGURE_BEGIN_HOLLOW);
                    curve(sink, (-5.2, -2.6), (5.2, -2.6), (4.0, 1.4));
                    finish(sink, false);
                    line(sink, &[(-4.2, 6.8), (0.0, 1.8), (4.2, 6.8)], true);
                })?,
                // SwapSource: sleek bidirectional horizontal arrows for switching audio sessions.
                outline(&[
                    &[(-7.0, -3.2), (6.8, -3.2)],
                    &[(3.6, -6.2), (6.8, -3.2), (3.6, -0.2)],
                    &[(7.0, 3.2), (-6.8, 3.2)],
                    &[(-3.6, 0.2), (-6.8, 3.2), (-3.6, 6.2)],
                ])?,
                // MusicNote: clean beamed eighth-notes for empty media stage.
                path(&|sink| {
                    line(
                        sink,
                        &[(-3.2, 4.4), (-3.2, -5.4), (6.2, -7.2), (6.2, 2.8)],
                        false,
                    );
                    rounded(sink, -6.6, 2.8, 3.8, 3.2, 1.5);
                    rounded(sink, 2.8, 1.2, 3.8, 3.2, 1.5);
                })?,
                // CollapsePill: refined horizontal bar with upward tuck chevron for widget fold.
                outline(&[
                    &[(-5.6, 2.2), (5.6, 2.2)],
                    &[(-3.4, -1.6), (0.0, -4.8), (3.4, -1.6)],
                ])?,
                // VolumeMuted: speaker cone + clean diagonal cross slash.
                path(&|sink| {
                    line(
                        sink,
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
                    line(sink, &[(3.2, -2.6), (8.2, 2.4)], false);
                    line(sink, &[(8.2, -2.6), (3.2, 2.4)], false);
                })?,
            ],
            // Minimalist perception dome arc + center pupil dot (matches Image 3 hover icon).
            expand: path(&|sink| unsafe {
                sink.BeginFigure(point(-7.5, 3.5), D2D1_FIGURE_BEGIN_FILLED);
                curve(sink, (-3.5, -4.5), (3.5, -4.5), (7.5, 3.5));
                finish(sink, false);
                rounded(sink, -1.5, 0.8, 3.0, 3.0, 1.5);
            })?,
            pointer: path(&|sink| {
                line(
                    sink,
                    &[
                        (-6., -8.),
                        (7., 1.),
                        (2., 2.),
                        (4., 7.),
                        (1., 8.),
                        (-1., 3.),
                        (-5., 6.),
                    ],
                    true,
                )
            })?,
            mute: path(&|sink| {
                line(
                    sink,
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
                line(sink, &[(3.5, -2.5), (8.5, 2.5)], false);
                line(sink, &[(8.5, -2.5), (3.5, 2.5)], false);
            })?,
            moon: path(&|sink| unsafe {
                sink.BeginFigure(point(0., -8.), D2D1_FIGURE_BEGIN_FILLED);
                curve(sink, (-10., -7.), (-10., 8.), (1., 8.));
                curve(sink, (4., 8.), (7., 6.), (8., 3.));
                curve(sink, (0., 6.), (-5., -2.), (0., -8.));
                finish(sink, true);
            })?,
            previous: skip(-1.)?,
            next: skip(1.)?,
            play: path(&|sink| triangle(sink, 1., 7.))?,
            pause: outline(&[&[(-3., -6.), (-3., 6.)], &[(3., -6.), (3., 6.)]])?,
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
        self.draw_icon(path, (x, y), scale, ink, false);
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
        self.draw_icon(path, (x, y), scale, ink, false);
    }

    pub(crate) fn playback_icon_crisp(
        &self,
        index: usize,
        playing: bool,
        (x, y): (f32, f32),
        scale: f32,
        ink: D2D1_COLOR_F,
        light_bg: bool,
    ) {
        let icon_rect = Rect {
            left: x - 10. * scale,
            top: y - 10. * scale,
            right: x + 10. * scale,
            bottom: y + 10. * scale,
        };
        if let Some(decision) = self.adaptive_decision_for_rect(icon_rect, ink) {
            let halo_rgb = if decision.halo_dark {
                0x050810
            } else {
                0xFFFFFF
            };
            let shadow = color(
                halo_rgb,
                (decision.fill.a * decision.halo_strength * 1.05).clamp(0., 0.72),
            );
            if decision.radial_halo {
                let diag = color(
                    halo_rgb,
                    (decision.fill.a * decision.halo_strength * 0.42).clamp(0., 0.44),
                );
                for (dx, dy) in [(-0.8, -0.7), (0.8, -0.7), (-0.8, 0.8), (0.8, 0.8)] {
                    self.playback_icon(index, playing, x + dx, y + dy, scale, diag);
                }
            }
            self.playback_icon(index, playing, x, y + 0.85, scale, shadow);
            self.playback_icon(index, playing, x, y, scale, decision.fill);
            return;
        }
        let shadow = if light_bg {
            color(0xFFFFFF, (ink.a * 0.46).clamp(0., 0.56))
        } else {
            color(0x000000, (ink.a * 0.46).clamp(0., 0.58))
        };
        self.playback_icon(index, playing, x, y + 0.85, scale, shadow);
        self.playback_icon(index, playing, x, y, scale, ink);
    }

    fn symbol_raw(&self, icon: Icon, x: f32, y: f32, scale: f32, ink: D2D1_COLOR_F) {
        self.draw_icon(
            &self.icons.symbols[icon as usize],
            (x, y),
            scale,
            ink,
            matches!(icon, Icon::BatteryBolt),
        );
    }

    pub(crate) fn symbol(&self, icon: Icon, x: f32, y: f32, scale: f32, ink: D2D1_COLOR_F) {
        let icon_rect = Rect {
            left: x - 10. * scale,
            top: y - 10. * scale,
            right: x + 10. * scale,
            bottom: y + 10. * scale,
        };
        if let Some(decision) = self.adaptive_decision_for_rect(icon_rect, ink) {
            let halo_rgb = if decision.halo_dark {
                0x050810
            } else {
                0xFFFFFF
            };
            if decision.radial_halo {
                let diag = color(
                    halo_rgb,
                    (decision.fill.a * decision.halo_strength * 0.38).clamp(0., 0.40),
                );
                for (dx, dy) in [(-0.75, -0.65), (0.75, -0.65), (-0.75, 0.75), (0.75, 0.75)] {
                    self.symbol_raw(icon, x + dx, y + dy, scale, diag);
                }
            }
            let shadow = color(
                halo_rgb,
                (decision.fill.a * decision.halo_strength * 0.88).clamp(0., 0.62),
            );
            self.symbol_raw(icon, x, y + 0.75, scale, shadow);
            self.symbol_raw(icon, x, y, scale, decision.fill);
            return;
        }
        self.symbol_raw(icon, x, y, scale, ink);
    }

    pub(crate) fn symbol_crisp(
        &self,
        icon: Icon,
        x: f32,
        y: f32,
        scale: f32,
        ink: D2D1_COLOR_F,
        light_bg: bool,
    ) {
        let icon_rect = Rect {
            left: x - 10. * scale,
            top: y - 10. * scale,
            right: x + 10. * scale,
            bottom: y + 10. * scale,
        };
        if let Some(decision) = self.adaptive_decision_for_rect(icon_rect, ink) {
            let halo_rgb = if decision.halo_dark {
                0x050810
            } else {
                0xFFFFFF
            };
            if decision.radial_halo {
                let diag = color(
                    halo_rgb,
                    (decision.fill.a * decision.halo_strength * 0.42).clamp(0., 0.44),
                );
                for (dx, dy) in [(-0.8, -0.7), (0.8, -0.7), (-0.8, 0.8), (0.8, 0.8)] {
                    self.symbol_raw(icon, x + dx, y + dy, scale, diag);
                }
            }
            let shadow = color(
                halo_rgb,
                (decision.fill.a * decision.halo_strength * 1.05).clamp(0., 0.72),
            );
            self.symbol_raw(icon, x, y + 0.85, scale, shadow);
            self.symbol_raw(icon, x, y, scale, decision.fill);
            return;
        }
        let shadow = if light_bg {
            color(0xFFFFFF, (ink.a * 0.46).clamp(0., 0.56))
        } else {
            color(0x000000, (ink.a * 0.46).clamp(0., 0.58))
        };
        self.symbol_raw(icon, x, y + 0.85, scale, shadow);
        self.symbol_raw(icon, x, y, scale, ink);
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
                self.ctx
                    .DrawGeometry(path, &self.brush, 1.55, Some(&self.round_stroke));
            }
            self.ctx.SetTransform(&prev);
        }
    }

    /// Draws crisp pure-Direct2D official-style brand badges for video subtitle sources:
    /// - Bilibili: iconic `#FB7299` TV silhouette with dual 45° antennas and cute angled eyes;
    /// - YouTube: iconic `#FF0000` rounded play badge with centered white play triangle;
    /// - Other live caption channels: clean blue `CC` badge.
    pub(crate) fn draw_video_source_badge(&self, source: &str, rect: Rect, alpha: f32) {
        let lower = source.trim().to_ascii_lowercase();
        let a = alpha.clamp(0.0, 1.0);
        let w = (rect.right - rect.left).max(12.0);
        let h = (rect.bottom - rect.top).max(10.0);
        let cx = (rect.left + rect.right) * 0.5;
        let cy = (rect.top + rect.bottom) * 0.5;

        if lower.contains("bilibili") || lower.contains("哔哩") {
            let pink = color(0xFB7299, a);
            let white = color(0xFFFFFF, 0.98 * a);
            let body_h = (h * 0.76).clamp(9.0, 16.0);
            let body_w = (body_h * 1.28).min(w - 1.0);
            let body_top = cy - body_h * 0.5 + body_h * 0.12;
            let body = Rect::xywh(cx - body_w * 0.5, body_top, body_w, body_h);
            let ant_len = (body_h * 0.28).clamp(2.4, 4.2);
            let stroke_w = (body_h * 0.12).clamp(1.2, 1.8);

            // Dual 45-degree antennas rising from top edge of the TV body
            self.line(
                (cx - body_w * 0.22, body.top + 0.4),
                (cx - body_w * 0.22 - ant_len * 0.78, body.top - ant_len),
                stroke_w,
                pink,
            );
            self.line(
                (cx + body_w * 0.22, body.top + 0.4),
                (cx + body_w * 0.22 + ant_len * 0.78, body.top - ant_len),
                stroke_w,
                pink,
            );

            // Rounded pink TV body
            self.rounded(body, (body_h * 0.26).clamp(2.5, 4.2), pink);

            // Inner iconic playful slanted eyes
            let eye_y = body.top + body_h * 0.50;
            let eye_dx = body_w * 0.19;
            let eye_w = (body_w * 0.13).clamp(1.8, 2.8);
            let eye_tilt = (body_h * 0.08).clamp(0.7, 1.3);
            let eye_stroke = (body_h * 0.13).clamp(1.3, 1.9);
            self.line(
                (cx - eye_dx - eye_w * 0.5, eye_y - eye_tilt),
                (cx - eye_dx + eye_w * 0.5, eye_y + eye_tilt),
                eye_stroke,
                white,
            );
            self.line(
                (cx + eye_dx - eye_w * 0.5, eye_y + eye_tilt),
                (cx + eye_dx + eye_w * 0.5, eye_y - eye_tilt),
                eye_stroke,
                white,
            );
            return;
        }

        if lower.contains("youtube") {
            let red = color(0xFF0000, a);
            let white = color(0xFFFFFF, 0.98 * a);
            let body_h = (h * 0.84).clamp(10.0, 17.0);
            let body_w = (body_h * 1.42).min(w);
            let body = Rect::xywh(cx - body_w * 0.5, cy - body_h * 0.5, body_w, body_h);
            self.rounded(body, (body_h * 0.28).clamp(3.0, 5.0), red);

            // Crisp filled white play triangle optically centered (+5% right bias)
            let tri_h = body_h * 0.44;
            let tri_w = tri_h * 0.88;
            let left_x = cx - tri_w * 0.42;
            let right_x = cx + tri_w * 0.58;
            if let Ok(path) = unsafe { self.factory.CreatePathGeometry() } {
                if let Ok(sink) = unsafe { path.Open() } {
                    unsafe {
                        sink.BeginFigure(point(left_x, cy - tri_h * 0.5), D2D1_FIGURE_BEGIN_FILLED);
                        sink.AddLine(point(right_x, cy));
                        sink.AddLine(point(left_x, cy + tri_h * 0.5));
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        let _ = sink.Close();
                        self.brush.SetColor(&white);
                        self.ctx.FillGeometry(&path, &self.brush, None);
                    }
                }
            }
            return;
        }

        // Generic live captions fallback pill
        let blue = color(0x3B82F6, 0.24 * a);
        self.rounded(rect, 6.0, blue);
        self.border(rect, 6.0, color(0x3B82F6, 0.52 * a), false);
        self.text("CC", rect, Font::MicroMono, color(0xF8FAFC, 0.96 * a), true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Direct2D::{
        D2D1CreateFactory, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    };

    #[test]
    fn panel_icons_initializes_all_39_vector_geometries() {
        let factory: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) }
                .expect("D2D1 factory should initialize");
        let icons = PanelIcons::new(&factory).expect("all 39 vector icons should build cleanly");
        assert_eq!(icons.symbols.len(), 39);
        assert_eq!(Icon::VolumeMuted as usize, 38);
    }
}
