//! Map coordinates always refer to a footprint on the ground. Sprites may
//! extend above that footprint. SDL delivers events in logical canvas pixels.
use crt_core::Point;
use sdl2::rect::Rect;
use std::ops::Range;

pub(super) fn map_rect() -> Rect {
    Rect::new(20, 86, 924, 600)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Projection {
    Square,
    Isometric,
}

impl Projection {
    /// BN player_to_screen uses the tile width on both axes. A step east
    /// goes up-right, a step south goes down-right.
    pub fn offset(self, width: i32, x: i32, y: i32) -> (i32, i32) {
        match self {
            Self::Square => (x * width, y * width),
            Self::Isometric => ((x + y) * width / 2, (y - x) * width / 4),
        }
    }

    /// Return coordinates in units of 1/width of a tile. Round once after
    /// undoing the projection, so neighboring diamonds share exact edges.
    fn unproject(self, x: i32, y: i32) -> (i32, i32) {
        match self {
            Self::Square => (x, y),
            Self::Isometric => (x - 2 * y, x + 2 * y),
        }
    }

    pub fn reproject_pan(
        self,
        pan: (i32, i32),
        width: i32,
        next: Self,
        new_width: i32,
    ) -> (i32, i32) {
        let (x, y) = self.unproject(pan.0, pan.1);
        let (x, y) = next.offset(new_width, x, y);
        let round = |n: i32| (n + width / 2).div_euclid(width).clamp(-65536, 65536);
        (round(x), round(y))
    }
}

#[derive(Clone, Copy)]
pub(super) struct Viewport {
    pub projection: Projection,
    pub width: i32,
    origin: (i32, i32),
    pub motion: (i32, i32),
}

impl Viewport {
    pub fn new(
        projection: Projection,
        focus: Point,
        width: i32,
        pan: (i32, i32),
        motion: (i32, i32),
        fixed: bool,
    ) -> Self {
        let center = map_rect().center();
        let (x, y) = projection.offset(width, i32::from(focus.x), i32::from(focus.y));
        let drift = if fixed { (0, 0) } else { motion };
        Self {
            projection,
            width,
            origin: (
                center.x - x + pan.0 + drift.0,
                center.y - y + pan.1 + drift.1,
            ),
            motion,
        }
    }

    pub fn square(self, pos: Point) -> Rect {
        let (x, y) = self
            .projection
            .offset(self.width, i32::from(pos.x), i32::from(pos.y));
        let h = if self.projection == Projection::Isometric {
            self.width / 2
        } else {
            self.width
        };
        Rect::new(
            self.origin.0 + x - self.width / 2,
            self.origin.1 + y - h / 2,
            self.width as u32,
            h as u32,
        )
    }

    fn local(self, pixel: (i32, i32)) -> (i32, i32) {
        let (x, y) = self
            .projection
            .unproject(pixel.0 - self.origin.0, pixel.1 - self.origin.1);
        let cell = |n: i32| (n + self.width / 2).div_euclid(self.width);
        (cell(x), cell(y))
    }

    pub fn pick(self, pixel: (i32, i32)) -> Option<Point> {
        if !map_rect().contains_point(pixel) {
            return None;
        }
        let (x, y) = self.local(pixel);
        Some(Point {
            x: u16::try_from(x).ok()?,
            y: u16::try_from(y).ok()?,
        })
    }

    /// Invert the corners of the padded clip rectangle. Even at the furthest
    /// zoom the work is bounded by the viewport, independent of world size.
    pub fn visible(self, width: u16, height: u16, margin: i32) -> impl Iterator<Item = Point> {
        let panel = map_rect();
        let left = panel.left() - margin;
        let top = panel.top() - margin;
        let right = panel.right() + margin;
        let bottom = panel.bottom() + margin;
        let corners =
            [(left, top), (left, bottom), (right, top), (right, bottom)].map(|p| self.local(p));
        let span = |values: [i32; 4], limit: u16| -> Range<u16> {
            let bound = |n: i32| n.clamp(0, i32::from(limit)) as u16;
            bound(*values.iter().min().unwrap())..bound(values.iter().max().unwrap() + 1)
        };
        let xs = span(corners.map(|p| p.0), width);
        let ys = span(corners.map(|p| p.1), height);
        let clip = Rect::new(left, top, (right - left) as u32, (bottom - top) as u32);
        ys.flat_map(move |y| xs.clone().map(move |x| Point { x, y }))
            .filter(move |&p| clip.has_intersection(self.square(p)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphics::settings::ZOOMS;
    use crt_core::Direction;

    /// Round-trip a moved camera and all eight neighbors at every scale.
    /// The same on-screen center must pick the rendered footprint.
    #[test]
    fn pick_uses_the_rendered_transform() {
        let focus = Point { x: 16, y: 35 };
        for zoom in ZOOMS {
            for projection in [Projection::Square, Projection::Isometric] {
                for fixed in [false, true] {
                    let view =
                        Viewport::new(projection, focus, zoom as i32, (13, -8), (-11, 4), fixed);
                    for dir in Direction::ALL {
                        let p = focus.neighbor(dir).unwrap();
                        let r = view.square(p);
                        let c = r.center();
                        assert_eq!(view.pick((c.x, c.y)), Some(p));
                        if projection == Projection::Square {
                            assert_eq!(view.pick((r.left(), r.top())), Some(p));
                            assert_eq!(view.pick((r.right() - 1, r.bottom() - 1)), Some(p));
                            assert_ne!(view.pick((r.right(), r.bottom())), Some(p));
                        } else {
                            for dx in -(r.width() as i32) / 2..r.width() as i32 / 2 {
                                for dy in -(r.height() as i32) / 2..r.height() as i32 / 2 {
                                    let d = dx.abs() + 2 * dy.abs();
                                    if d != zoom as i32 / 2 {
                                        assert_eq!(
                                            view.pick((c.x + dx, c.y + dy)) == Some(p),
                                            d < zoom as i32 / 2
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// The BN basis has an eastward rise and a southward descent. Check
    /// the four front/back corners and the tie rule at negative coordinates.
    #[test]
    fn isometric_orientation_and_ties_match_the_map() {
        let p = Point { x: 0, y: 0 };
        let v = Viewport::new(Projection::Isometric, p, 48, (0, 0), (0, 0), false);
        let center = map_rect().center();
        let pick = |x, y| v.pick((center.x + x, center.y + y));
        assert_eq!(pick(24, -12), Some(Point { x: 1, y: 0 }));
        assert_eq!(pick(24, 12), Some(Point { x: 0, y: 1 }));
        assert_eq!(pick(24, 0), Some(Point { x: 1, y: 1 }));
        assert_eq!(pick(23, 0), Some(p));
        assert_eq!(pick(-24, 0), Some(p));
        assert_eq!(pick(-25, 0), None);
        assert_eq!(pick(0, -13), None);
        assert_eq!(pick(0, 13), None);
    }

    /// Every footprint touched by the clip rectangle must be visited,
    /// including the map edge after panning past the top-left corner.
    #[test]
    fn clipped_ranges_cover_the_panel_and_exclude_ui() {
        let panel = map_rect();
        for projection in [Projection::Square, Projection::Isometric] {
            for zoom in ZOOMS {
                for pan in [(0, 0), (-379, 150), (385, -277), (65536, 65536)] {
                    let v = Viewport::new(
                        projection,
                        Point { x: 0, y: 0 },
                        zoom as i32,
                        pan,
                        (0, 0),
                        false,
                    );
                    let visible: std::collections::HashSet<_> = v.visible(83, 71, 0).collect();
                    for i in (panel.top()..panel.bottom()).step_by(13) {
                        for j in (panel.left()..panel.right()).step_by(11) {
                            if let Some(p) = v.pick((j, i)).filter(|p| p.x < 83 && p.y < 71) {
                                assert!(visible.contains(&p));
                            }
                        }
                    }
                    for pixel in [
                        (panel.right(), panel.top()),
                        (panel.left() - 1, panel.top()),
                        (panel.left(), panel.bottom()),
                        (panel.right() - 1, panel.top() - 1),
                    ] {
                        assert_eq!(v.pick(pixel), None);
                    }
                    if pan == (65536, 65536) {
                        assert!(visible.is_empty());
                    }
                }
            }
        }
    }
}
