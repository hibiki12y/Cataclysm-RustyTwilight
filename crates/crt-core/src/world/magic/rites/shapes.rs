//! The tiles of a blast, a cone and a line. All three reach the wall that
//! stops them and nothing behind it.
use super::super::{Point, SpellPreview, World};
use crate::{Distance, SpellShape};

/// A tile relative to the caster. It can lie outside the map.
type Offset = (i32, i32);

/// BN adds a ray to a coordinate of about this size before it cuts off the
/// fraction. Small errors of the cosine vanish in that sum.
const FAR: f64 = 64.;

pub(super) fn sort(cells: &mut Vec<Point>) {
    cells.sort_unstable_by_key(|p| (p.x, p.y));
    cells.dedup();
}

fn from(origin: Point, (x, y): Offset) -> Option<Point> {
    Some(Point {
        x: u16::try_from(i32::from(origin.x) + x).ok()?,
        y: u16::try_from(i32::from(origin.y) + y).ok()?,
    })
}

fn between(a: Point, b: Point) -> Offset {
    (
        i32::from(b.x) - i32::from(a.x),
        i32::from(b.y) - i32::from(a.y),
    )
}

/// The tiles from the origin to `end`, without the origin.
fn path(end: Offset) -> impl Iterator<Item = Offset> {
    let origin = Point {
        x: 1 << 15,
        y: 1 << 15,
    };
    from(origin, end)
        .into_iter()
        .filter(move |_| end != (0, 0))
        .flat_map(move |end| origin.line_to(end))
        .map(move |p| between(origin, p))
}

/// On which side of the line from `a` to `b` a tile lies: 1 is clockwise.
fn side(a: Offset, b: Offset, c: Offset) -> i32 {
    ((b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)).signum()
}

/// The path to the target, repeated without end in both directions.
struct Track {
    steps: Vec<Offset>,
    delta: Offset,
    origin: Offset,
    index: usize,
}

impl Track {
    fn new(delta: Offset) -> Self {
        let mut steps = vec![(0, 0)];
        steps.extend(path(delta).filter(|&p| p != delta));
        Self {
            steps,
            delta,
            origin: (0, 0),
            index: 0,
        }
    }
    fn at(&self) -> Offset {
        let (x, y) = self.steps[self.index];
        (self.origin.0 + x, self.origin.1 + y)
    }
    fn next(&mut self) {
        self.index = (self.index + 1) % self.steps.len();
        if self.index == 0 {
            self.origin = (self.origin.0 + self.delta.0, self.origin.1 + self.delta.1);
        }
    }
    fn back(&mut self) {
        if self.index == 0 {
            self.origin = (self.origin.0 - self.delta.0, self.origin.1 - self.delta.1);
            self.index = self.steps.len();
        }
        self.index -= 1;
    }
}

/// A band of parallel tracks. `clockwise` and `counter` are the numbers of
/// extra tracks beside the one to the target.
fn band(delta: Offset, clockwise: i32, counter: i32, wall: impl Fn(Offset) -> bool) -> Vec<Offset> {
    let mut cells = Vec::new();
    if delta == (0, 0) {
        return cells;
    }
    let across = (-delta.1, delta.0);
    let far = (delta.0 + across.0, delta.1 + across.1);
    let mut run = |track: &mut Track| loop {
        let p = track.at();
        if side((0, 0), across, p) == 1 || side(delta, far, p) == -1 {
            break;
        }
        cells.push(p);
        if wall(p) {
            break;
        }
        track.next();
    };
    let mut track = Track::new(delta);
    run(&mut track);
    let axis = if delta.0.abs() > delta.1.abs() {
        (delta.0, 0)
    } else {
        (0, delta.1)
    };
    let unit = (-axis.1.signum(), axis.0.signum());
    let lean = side((0, 0), axis, delta);
    for (turn, width) in [(1, clockwise), (-1, counter)] {
        for p in path((unit.0 * turn * width, unit.1 * turn * width)) {
            track.origin = p;
            track.index = 0;
            // Beside a slanted line the first tile is not level with the
            // caster. Move it along its own track until it is.
            if lean == -turn {
                while side((0, 0), across, track.at()) == 1 {
                    track.next();
                }
            } else if lean == turn {
                while side((0, 0), across, track.at()) != 1 {
                    track.back();
                }
                track.next();
            }
            if wall(p) {
                break;
            }
            run(&mut track);
        }
    }
    cells
}

/// The ends of the rays of a cone, half a degree apart.
fn rays(delta: Offset, width: u16, range: u16, distance: Distance) -> Vec<Offset> {
    use std::f64::consts::{FRAC_PI_4, TAU};
    let aim = f64::from(delta.1).atan2(f64::from(delta.0));
    let aim = if aim < 0. { aim + TAU } else { aim };
    let half = (f64::from(width) / 2.).to_radians();
    let range = f64::from(range);
    let cut = |n: f64| ((FAR + n).trunc() - FAR) as i32;
    let mut ends = Vec::new();
    let mut angle = aim - half;
    while angle <= aim + half {
        let a = angle.rem_euclid(TAU);
        ends.push(match distance {
            Distance::Circular => (cut(range * a.cos()), cut(range * a.sin())),
            // Without round distances every ray ends on the edge of a square.
            Distance::Square => {
                let octant = (a / FRAC_PI_4) as u8;
                let sign = if (3..7).contains(&octant) { -1. } else { 1. };
                if matches!(octant, 0 | 3 | 4 | 7) {
                    (cut(range * sign), cut(range * a.tan() * sign))
                } else {
                    (cut(range / a.tan() * sign), cut(range * sign))
                }
            }
        });
        angle += 0.5_f64.to_radians();
    }
    ends.sort_unstable();
    ends.dedup();
    ends
}

impl World<'_> {
    /// The tiles of a shape on the map. `open` spells pass through walls.
    pub(super) fn shape_cells(
        &self,
        shape: SpellShape,
        cast: SpellPreview,
        open: bool,
    ) -> Vec<Point> {
        let mut cells = Vec::new();
        let origin = self.player;
        let delta = between(origin, cast.target);
        let wall = |p| !open && from(origin, p).map_or(true, |p| self.spell_wall(p));
        match shape {
            SpellShape::Blast | SpellShape::Projectile => {
                let center = cast.impact;
                cells.extend(self.nearby_squares(center, cast.radius).filter(|&p| {
                    self.distance_to(center, p) <= cast.radius
                        && (open || center.line_to(p).all(|q| q == p || !self.spell_wall(q)))
                }));
            }
            SpellShape::Cone if delta != (0, 0) => {
                let range = cast.range.saturating_add(1);
                for end in rays(delta, cast.radius, range, self.distance) {
                    for p in path(end) {
                        cells.extend(from(origin, p));
                        if wall(p) {
                            break;
                        }
                    }
                }
            }
            SpellShape::Cone => {}
            SpellShape::Line => {
                let radius = i32::from(cast.radius);
                let mut widths = [radius - radius / 2, radius / 2];
                let length = delta.0.abs().max(delta.1.abs());
                if self.distance == Distance::Square && length > 0 {
                    let sum = delta.0.abs() + delta.1.abs();
                    widths = widths.map(|n| n * sum / length);
                }
                let band = band(delta, widths[0], widths[1], wall);
                cells.extend(band.into_iter().filter_map(|p| from(origin, p)));
            }
        }
        if matches!(shape, SpellShape::Cone | SpellShape::Line) {
            cells.retain(|&p| p != origin);
        }
        cells.retain(|&p| self.map.at(p).is_some());
        sort(&mut cells);
        cells
    }
}
