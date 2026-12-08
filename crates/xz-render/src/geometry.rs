use xz_core::NotchGeometry;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Rect {
    pub fn xywh(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            left: x,
            top: y,
            right: x + width,
            bottom: y + height,
        }
    }

    pub fn contains(self, x: f32, y: f32) -> bool {
        (self.left..=self.right).contains(&x) && (self.top..=self.bottom).contains(&y)
    }
}

pub(crate) const KAPPA: f32 = 0.552_284_8;

pub(crate) fn flush_notch(rect: Rect, geom: &NotchGeometry) -> bool {
    geom.detach < 0.02 && rect.top <= 0.5 && geom.top_radius <= 0.5
}

pub(crate) fn radii(rect: Rect, geom: &NotchGeometry, tilt: f32) -> (f32, f32, f32, f32, f32) {
    let half_width = (rect.right - rect.left) / 2.;
    let height = rect.bottom - rect.top;
    let flush = flush_notch(rect, geom);
    // Fade the ears into the inset top corners before the shell leaves the screen edge.
    let flare = if flush {
        1.
    } else if geom.detach < 0.5 && rect.top <= 1. {
        (1. - geom.detach.max(0.) * 1.8).max(0.) * (1. - rect.top / 0.5).clamp(0., 1.)
    } else {
        0.
    };
    let ear = geom.ear_radius.max(0.) * flare;
    let top = if flush {
        0.
    } else {
        geom.top_radius.clamp(0., half_width.min(height / 2.))
    };
    let corner = geom.bottom_radius.min(half_width);
    let bottom_height = if rect.top > 0.5 {
        corner.min(height / 2.)
    } else {
        corner
    };
    let top_height = ear.max(top);
    let squash = (height / (top_height + bottom_height).max(f32::EPSILON)).min(1.);
    (
        (ear - tilt * flare).max(0.) - top,
        (ear + tilt * flare).max(0.) - top,
        top_height * squash,
        corner,
        bottom_height * squash,
    )
}

pub fn point_in_notch(px: f32, py: f32, rect: Rect, geom: &NotchGeometry) -> bool {
    point_in_tilted_notch(px, py, rect, geom, 0.)
}

pub(crate) fn point_in_tilted_notch(
    px: f32,
    py: f32,
    rect: Rect,
    geom: &NotchGeometry,
    tilt: f32,
) -> bool {
    if !(rect.top..=rect.bottom).contains(&py) {
        return false;
    }

    let (left, right) = horizontal_edges(rect, geom, py, tilt);
    (left..=right).contains(&px)
}

pub(crate) fn horizontal_edges(rect: Rect, geom: &NotchGeometry, y: f32, tilt: f32) -> (f32, f32) {
    let (left_top, right_top, top_height, corner, corner_height) = radii(rect, geom, tilt);
    let y = y - rect.top;
    let height = rect.bottom - rect.top;
    if y < top_height || y == 0. {
        let t = if top_height > 0. { y / top_height } else { 0. };
        let reach = 1. - quarter_at_height(t);
        (rect.left - left_top * reach, rect.right + right_top * reach)
    } else if y > height - corner_height {
        let inset = corner * (1. - quarter_at_height((height - y) / corner_height));
        (rect.left + inset, rect.right - inset)
    } else {
        (rect.left, rect.right)
    }
}

// x on the same quarter-ellipse cubic used by Direct2D, where y runs from 0 to 1.
fn quarter_at_height(y: f32) -> f32 {
    if y <= 0. {
        return 0.;
    }
    if y >= 1. {
        return 1.;
    }
    let mut lo = 0.;
    let mut hi = 1.;
    for _ in 0..18 {
        let t = (lo + hi) / 2.;
        let u = 1. - t;
        let py = 3. * u * t * t * (1. - KAPPA) + t * t * t;
        if py < y {
            lo = t;
        } else {
            hi = t;
        }
    }
    let t = (lo + hi) / 2.;
    let u = 1. - t;
    3. * u * u * t * KAPPA + 3. * u * t * t + t * t * t
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geometry(height: f32) -> (Rect, NotchGeometry) {
        (
            Rect::xywh(50., 0., 100., height),
            NotchGeometry {
                width: 100.,
                height,
                ear_radius: 10.,
                bottom_radius: 10.,
                ..NotchGeometry::default()
            },
        )
    }

    #[test]
    fn ears_are_flush_at_top_and_transparent_outside_the_curve() {
        let (rect, geom) = geometry(40.);
        for x in [40., 160.] {
            assert!(point_in_notch(x, 0., rect, &geom));
        }
        for (outer, inner) in [(42., 49.), (158., 151.)] {
            assert!(!point_in_notch(outer, 3., rect, &geom));
            assert!(point_in_notch(inner, 3., rect, &geom));
            assert!(!point_in_notch(inner, 10., rect, &geom));
        }
        assert!(point_in_notch(50., 10., rect, &geom));
        assert!(!point_in_notch(100., -0.01, rect, &geom));
        assert!(!point_in_notch(100., 40.01, rect, &geom));
    }

    #[test]
    fn capsule_rejects_screen_gap_and_corners_at_both_edges() {
        let (_, mut geom) = geometry(40.);
        geom.top_radius = 20.;
        geom.bottom_radius = 20.;
        geom.detach = 1.;
        let rect = Rect::xywh(50., 10., 100., 40.);
        assert_eq!(horizontal_edges(rect, &geom, 10., 2.5), (70., 130.));
        assert_eq!(horizontal_edges(rect, &geom, 50., 2.5), (70., 130.));
        assert!(point_in_notch(100., 10., rect, &geom));
        assert!(point_in_notch(50., 30., rect, &geom));
        assert!(!point_in_notch(100., 9.99, rect, &geom));
        assert!(!point_in_notch(50., 10., rect, &geom));
        assert!(!point_in_notch(150., 50., rect, &geom));
    }

    #[test]
    fn detached_morph_keeps_the_top_edge_inside_the_shell_bounds() {
        let (_, mut geom) = geometry(40.);
        geom.top_radius = 4.;
        geom.detach = 0.2;
        let rect = Rect::xywh(50., 2., 100., 40.);
        assert_eq!(horizontal_edges(rect, &geom, 2., 2.5), (54., 146.));
        assert!(!point_in_tilted_notch(49., 2., rect, &geom, 2.5));
        assert!(!point_in_tilted_notch(100., 1., rect, &geom, 2.5));
    }

    #[test]
    fn tilt_changes_only_the_ears() {
        let (rect, geom) = geometry(40.);
        assert_eq!(horizontal_edges(rect, &geom, 0., 2.5), (42.5, 162.5));
        assert_eq!(horizontal_edges(rect, &geom, 10., 2.5), (50., 150.));
        assert!(point_in_tilted_notch(162., 0., rect, &geom, 2.5));
        assert!(!point_in_tilted_notch(41., 0., rect, &geom, 2.5));
    }

    #[test]
    fn bottom_corners_round_out_and_remain_continuous_when_shallow() {
        for height in [6., 40.] {
            let (rect, geom) = geometry(height);
            for x in [50., 150.] {
                assert!(!point_in_notch(x, height, rect, &geom));
            }
            for x in [60., 100., 140.] {
                assert!(point_in_notch(x, height, rect, &geom));
            }
            let (_, _, join, _, _) = radii(rect, &geom, 0.);
            assert!(point_in_notch(50., join, rect, &geom));
        }
    }
}
