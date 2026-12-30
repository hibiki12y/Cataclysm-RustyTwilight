//! Light and sight that cross a floor (`shadowcasting.cpp`). Both go out from
//! one square in eight sectors, split a sector where the air changes and
//! average the air on the way. So smoke and rain dim what lies behind them,
//! and a wall hides a clean wedge.

use crate::Distance;

/// `LIGHT_TRANSPARENCY_OPEN_AIR`: how much of the light each square swallows.
pub(super) const OPEN_AIR: f32 = 0.038_376_418;
/// `LIGHT_AMBIENT_LOW`: weaker light ends.
pub(super) const LOW: f32 = 3.5;
/// `MAX_VIEW_DISTANCE`: neither light nor sight goes farther.
pub(super) const FAR: i32 = 60;

/// One number for each square of a rectangle, row by row.
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::world) struct Grid {
    pub(super) width: i32,
    pub(super) height: i32,
    pub(super) squares: Vec<f32>,
}

impl Grid {
    pub(super) fn new(width: i32, height: i32, value: f32) -> Self {
        Self {
            width,
            height,
            squares: vec![value; (width * height) as usize],
        }
    }

    pub(super) fn slot(&self, [x, y]: [i32; 2]) -> Option<usize> {
        ((0..self.width).contains(&x) && (0..self.height).contains(&y))
            .then(|| (y * self.width + x) as usize)
    }

    pub(super) fn at(&self, p: [i32; 2]) -> f32 {
        self.slot(p).map_or(0., |i| self.squares[i])
    }
}

/// How a sector lies on the map: `dx` and `dy` of the sector give `x` and `y`.
type Sector = [i32; 4];

const SECTORS: [Sector; 8] = [
    [0, 1, 1, 0],
    [1, 0, 0, 1],
    [0, -1, 1, 0],
    [-1, 0, 0, 1],
    [0, 1, -1, 0],
    [1, 0, 0, -1],
    [0, -1, -1, 0],
    [-1, 0, 0, -1],
];

fn turn([xx, xy, yx, yy]: Sector, dx: i32, dy: i32) -> [i32; 2] {
    [dx * xx + dy * xy, dx * yx + dy * yy]
}

/// The running average of the air after `distance` squares.
fn mix(air: f32, next: f32, distance: i32) -> f32 {
    ((distance - 1) as f32 * air + next) / distance as f32
}

/// Schraudolph's approximation. BN lights with it, and it gives the same bits
/// on every machine.
fn fast_exp(x: f32) -> f32 {
    let up = (6_051_102. * x + 1_056_478_197_f32) as i64 as u32;
    let down = (1_056_478_197_f32 - 6_051_102. * x) as i64 as u32;
    f32::from_bits(up) / f32::from_bits(down)
}

/// What air of one density leaves after each distance (`exp_lookup`).
struct Table {
    air: f32,
    left: [f32; 2 * FAR as usize],
}

impl Table {
    fn new(air: f32) -> Self {
        Self {
            air,
            left: std::array::from_fn(|i| 1. / (air * i as f32).exp()),
        }
    }
}

/// `fast_rl_dist`: the distance behind air of one density is cut to a whole
/// square, while `rl_dist` rounds it.
fn cut(shape: Distance, dx: i32, dy: i32) -> i32 {
    match shape {
        Distance::Square => dx.abs().max(dy.abs()),
        Distance::Circular => ((dx * dx + dy * dy) as f32).sqrt() as i32,
    }
}

fn round(shape: Distance, dx: i32, dy: i32) -> i32 {
    i32::from(shape.length(dx.unsigned_abs() as u16, dy.unsigned_abs() as u16))
}

/// The sides of a square that a light can leave, as bits of [`SECTORS`].
pub(super) const ALL: u8 = 0xff;

/// The two sectors on this side: `[0, -1]` is north.
pub(super) fn side(to: [i32; 2]) -> u8 {
    match to {
        [0, -1] => 0x0a,
        [1, 0] => 0x44,
        [0, 1] => 0xa0,
        _ => 0x11,
    }
}

struct Lamp<'a, F> {
    air: &'a Grid,
    at: [i32; 2],
    power: f32,
    shape: Distance,
    lit: F,
}

/// `castLightOctants` with `light_calc`. The square of the lamp is not asked.
/// `haze` is the air under the open sky in this weather.
pub(super) fn shine(
    air: &Grid,
    at: [i32; 2],
    power: f32,
    sides: u8,
    shape: Distance,
    haze: f32,
    lit: impl FnMut(usize, f32),
) {
    thread_local! {
        static OPEN: Table = Table::new(OPEN_AIR);
        static WEATHER: std::cell::RefCell<Table> = std::cell::RefCell::new(Table::new(OPEN_AIR));
    }
    let mut lamp = Lamp {
        air,
        at,
        power,
        shape,
        lit,
    };
    OPEN.with(|open| {
        WEATHER.with(|weather| {
            if weather.borrow().air != haze {
                *weather.borrow_mut() = Table::new(haze);
            }
            let weather = weather.borrow();
            for (i, &sector) in SECTORS.iter().enumerate() {
                if sides & (1 << i) == 0 {
                    continue;
                }
                let [x, y] = turn(sector, 0, -1);
                let first = air.at([at[0] + x, at[1] + y]);
                let table = [open, &*weather].into_iter().find(|t| t.air == first);
                lamp.sector(sector, 1, 1., 0., OPEN_AIR, table);
            }
        });
    });
}

impl<F: FnMut(usize, f32)> Lamp<'_, F> {
    fn sector(
        &mut self,
        sector: Sector,
        row: i32,
        mut start: f32,
        end: f32,
        mut mean: f32,
        table: Option<&Table>,
    ) {
        if start < end {
            return;
        }
        let mut light = 0.;
        for distance in row..=FAR {
            let row = distance as f32;
            let mut air = None;
            let from = ((-row - 0.5) * start - 0.5).max(-row).ceil() as i32;
            let to = ((-row + 0.5) * end - 0.5).min(0.).floor() as i32 + 1;
            for dx in from..=to {
                let [x, y] = turn(sector, dx, -distance);
                let Some(i) = self.air.slot([self.at[0] + x, self.at[1] + y]) else {
                    continue;
                };
                let next = self.air.squares[i];
                let current = *air.get_or_insert(next);
                light = match table {
                    Some(table) => {
                        let gap = cut(self.shape, dx, distance);
                        self.power * table.left[gap as usize] / gap as f32
                    }
                    None => {
                        let gap = round(self.shape, dx, distance) as f32;
                        self.power / (fast_exp(mean * gap) * gap)
                    }
                };
                (self.lit)(i, light);
                if next == current {
                    continue;
                }
                let edge = (dx as f32 - 0.5) / (-row + 0.5);
                if current > 0. && light > LOW {
                    let mean = mix(table.map_or(mean, |t| t.air), current, distance);
                    let table = table.filter(|t| t.air == current);
                    self.sector(sector, distance + 1, start, edge, mean, table);
                    start = edge;
                } else {
                    start = (dx as f32 - 0.5) / (-row - 0.5);
                }
                if start < end {
                    return;
                }
                air = Some(next);
            }
            let Some(current) = air.filter(|&a| a > 0. && light > LOW) else {
                return;
            };
            match table {
                Some(table) if table.air == current => {}
                Some(table) => {
                    let mean = mix(table.air, current, distance);
                    return self.sector(sector, distance + 1, start, end, mean, None);
                }
                None => mean = mix(mean, current, distance),
            }
        }
    }
}

/// `cast_zlight` on the floor of the eyes: the share of the light of each
/// square that reaches them, or 0 for a hidden square.
pub(super) fn look(air: &Grid, eyes: [i32; 2]) -> Grid {
    let mut seen = Grid::new(air.width, air.height, 0.);
    if let Some(i) = seen.slot(eyes) {
        seen.squares[i] = 1.;
    }
    for sector in SECTORS {
        glance(air, eyes, sector, &mut seen, 1, [0., 1.], OPEN_AIR, None);
    }
    seen
}

#[allow(clippy::too_many_arguments)]
fn glance(
    air: &Grid,
    eyes: [i32; 2],
    sector: Sector,
    seen: &mut Grid,
    row: i32,
    [start, mut end]: [f32; 2],
    mut mean: f32,
    mut skip: Option<i32>,
) {
    if start > end {
        return;
    }
    for distance in row..=FAR {
        let row = distance as f32;
        let from = skip
            .take()
            .unwrap_or_else(|| (((row - 0.5) * start - 0.5).ceil() as i32).max(0));
        let to = (((row + 0.5) * end + 0.5).ceil() as i32 - 1).min(distance);
        let mut current = None;
        for dx in from..=to {
            let [x, y] = turn(sector, dx, distance);
            let Some(i) = air.slot([eyes[0] + x, eyes[1] + y]) else {
                continue;
            };
            let next = air.squares[i];
            let old = *current.get_or_insert(next);
            // `zdist_lookup` measures a circle whatever the option says.
            let gap = ((dx * dx + distance * distance) as f32).sqrt().round();
            let share = 1. / (mean * gap).exp();
            seen.squares[i] = seen.squares[i].max(share);
            if next == old {
                continue;
            }
            let side = if old < next { row - 0.5 } else { row + 0.5 };
            let middle = (dx as f32 - 0.5) / side;
            let rest = [middle.max(start), end];
            glance(air, eyes, sector, seen, distance, rest, mean, Some(dx));
            if dx == from {
                return;
            }
            end = end.min(middle);
            if start >= end {
                return;
            }
            break;
        }
        let Some(current) = current.filter(|&a| a > 0.) else {
            return;
        };
        mean = mix(mean, current, distance);
    }
}

/// `LIGHT_RANGE`: the length of a beam in open air.
fn range(power: f32) -> i32 {
    (-(LOW / power).ln() / OPEN_AIR) as i32
}

/// `apply_light_arc`: rays from the lamp `at` over `width` degrees around
/// `angle`, close enough to touch every square between them.
pub(super) fn beam(
    air: &Grid,
    at: [i32; 2],
    [angle, width]: [f64; 2],
    power: f32,
    shape: Distance,
    mut lit: impl FnMut(usize, f32),
) {
    let range = f64::from(range(power));
    let half = width.to_radians() / 2.;
    let angle = angle.rem_euclid(360.).to_radians();
    let mut done = vec![false; air.squares.len()];
    // BN cuts the end toward the corner of its loaded area, so there a beam
    // turns a little when that area moves. Rounding down keeps it still.
    let end = |angle: f64, range: f64| {
        let side = |at: i32, part: f64| (f64::from(at) + range * part).floor() as i32;
        [side(at[0], angle.cos()), side(at[1], angle.sin())]
    };
    let ahead = end(angle, range);
    let rim = end(angle + half, range);
    let mut draw = |to| ray(air, at, to, power, shape, &mut done, &mut lit);
    draw(ahead);
    let across = f64::from(ahead[0] - rim[0]).hypot(f64::from(ahead[1] - rim[1])) as f32;
    if across <= 0.5 {
        return;
    }
    let step = half / (f64::from(across) * std::f64::consts::SQRT_2);
    let mut aside = step;
    while aside <= half {
        let range = match shape {
            Distance::Circular => range - aside * std::f64::consts::FRAC_PI_2 / half * 2.,
            Distance::Square => range,
        };
        draw(end(angle + aside, range));
        draw(end(angle - aside, range));
        aside += step;
    }
}

/// `apply_light_ray`: the first ray that touches a square lights it.
fn ray(
    air: &Grid,
    from: [i32; 2],
    to: [i32; 2],
    power: f32,
    shape: Distance,
    done: &mut [bool],
    lit: &mut impl FnMut(usize, f32),
) {
    let delta = [0, 1].map(|i| (to[i] - from[i]).abs() * 2);
    let step = [0, 1].map(|i| if from[i] < to[i] { 1 } else { -1 });
    if delta == [0, 0] {
        return;
    }
    let long = usize::from(delta[0] <= delta[1]);
    let short = 1 - long;
    let scale = round(shape, delta[0] / 2, delta[1] / 2) as f32 / (delta[long] / 2) as f32;
    let (mut p, mut distance, mut mean) = (from, 1_f32, OPEN_AIR);
    let mut error = delta[short] - delta[long] / 2;
    while p != to {
        if error >= 0 {
            p[short] += step[short];
            error -= delta[long];
        }
        p[long] += step[long];
        error += delta[short];
        let Some(i) = air.slot(p) else { return };
        let next = air.squares[i];
        if !std::mem::replace(&mut done[i], true) {
            lit(i, power / (fast_exp(mean * distance) * distance));
        }
        if next <= 0. {
            return;
        }
        mean = ((f64::from(distance) - 1.) * f64::from(mean) + f64::from(next)) as f32 / distance;
        distance += scale;
    }
}
