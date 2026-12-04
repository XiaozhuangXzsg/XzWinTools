use xz_core::NotchGeometry;

#[derive(Clone, Copy, Debug)]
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

pub(crate) fn radii(rect: Rect, geom: &NotchGeometry) -> (f32, f32, f32, f32) {
    let ear = geom.ear_radius.max(0.);
    let corner = geom.bottom_radius.min((rect.right - rect.left) / 2.);
    // Compress the vertical radii when the two curves meet in the shallow dormant state.
    let squash = ((rect.bottom - rect.top).max(0.) / (ear + corner).max(f32::EPSILON)).min(1.);
    (ear, ear * squash, corner, corner * squash)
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
    let (ear, _, _, _) = radii(rect, geom);
    if !(rect.top..=rect.bottom).contains(&py)
        || !(rect.left - ear + tilt..=rect.right + ear + tilt).contains(&px)
    {
        return false;
    }

    let (left, right) = horizontal_edges(rect, geom, py, tilt);
    (left..=right).contains(&px)
}

pub(crate) fn horizontal_edges(rect: Rect, geom: &NotchGeometry, y: f32, tilt: f32) -> (f32, f32) {
    let (ear, ear_height, corner, corner_height) = radii(rect, geom);
    let y = y - rect.top;
    let height = rect.bottom - rect.top;
    if y < ear_height || y == 0. {
        let t = if ear_height > 0. { y / ear_height } else { 0. };
        let reach = 1. - quarter_at_height(t);
        (
            rect.left - (ear - tilt) * reach,
            rect.right + (ear + tilt) * reach,
        )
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
            let (_, join, _, _) = radii(rect, &geom);
            assert!(point_in_notch(50., join, rect, &geom));
        }
    }
}
