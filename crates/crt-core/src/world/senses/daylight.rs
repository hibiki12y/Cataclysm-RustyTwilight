//! The light of the sky under a roof (`map::build_sunlight_cache` and the
//! openings in `map::generate_lightmap_worker`).
use super::{
    field::{falloff, Light},
    index, points, VIEW,
};
use crate::{Distance, Map, Point};

/// `LIGHT_TRANSPARENCY_OPEN_AIR`: how much of the light each square swallows.
pub(super) const OPEN_AIR: f32 = 0.038_376_418;
/// Daylight spreads this many squares from the open sky, around corners too.
const SPREAD: u16 = 16;
/// Beyond this distance a cone is darker than `LIGHT_AMBIENT_LOW`.
const CONE: u16 = 15;
/// A changed square moves the light as far as a cone behind an opening whose
/// outer square lost its open neighbor.
const REACH: u16 = SPREAD + 1;
/// The first whole number above `LIGHT_AMBIENT_LOW`. A dark sky may have the
/// number below, and a room must not count as open ground.
pub(super) const DARKEST: u8 = 4;
const SIDES: [(i32, i32); 4] = [(0, -1), (-1, 0), (1, 0), (0, 1)];

/// How the eyes and the light measure squares, and which rule the sky follows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::world) struct Optics {
    pub(in crate::world) shape: Distance,
    /// Older worlds let the sky shine four squares into a building.
    pub(in crate::world) indoors: bool,
}

impl Optics {
    /// Whether the sky lights this square directly.
    pub(super) fn exposed(self, map: &Map<'_>, p: Point) -> bool {
        if self.indoors {
            map.uncovered(p)
        } else {
            map.admits_daylight(p)
        }
    }

    /// The light of a lamp or a fire this far away. BN ends it where it falls
    /// below `LIGHT_AMBIENT_LOW`. Older worlds lost it with the square of the
    /// distance and ended it after `older` squares.
    pub(in crate::world) fn lamp(self, power: u16, range: u16, older: u16) -> u8 {
        if !self.indoors {
            return if range > older {
                0
            } else {
                falloff(power, range)
            };
        }
        // Each square takes at least its share, so most need no exponential.
        if range > VIEW || u32::from(power) * 4 < u32::from(range) * 15 {
            return 0;
        }
        // Squares hold whole numbers: the last ones go to the nearer of 3.5,
        // which is no light of a lamp, and 4.
        let light = shine(power, range);
        if light < 3.75 {
            0
        } else {
            light.max(f32::from(DARKEST)) as u8
        }
    }

    /// The farthest square that this lamp lights.
    pub(in crate::world) fn span(self, power: u16, older: u16) -> u16 {
        if !self.indoors {
            return older;
        }
        (1..=VIEW)
            .take_while(|&range| self.lamp(power, range, older) > 0)
            .last()
            .unwrap_or(0)
    }
}

fn step(map: &Map<'_>, p: Point, (dx, dy): (i32, i32)) -> Option<Point> {
    let x = u16::try_from(i32::from(p.x) + dx).ok()?;
    let y = u16::try_from(i32::from(p.y) + dy).ok()?;
    (x < map.width() && y < map.height()).then_some(Point { x, y })
}

/// Percent of the daylight after this many steps from the open sky. BN takes
/// sixteen passes that each lose less than the one before.
fn spread(steps: u16) -> u8 {
    let share = (-OPEN_AIR * f32::from(steps)).exp() * f32::from(SPREAD + 1 - steps);
    (share * 100. / f32::from(SPREAD)) as u8
}

/// `light_calc`: what is left of a light this far from its source.
pub(super) fn shine(power: u16, range: u16) -> f32 {
    let range = f32::from(range);
    (-OPEN_AIR * range).exp() * f32::from(power) / range.max(1.)
}

/// Percent of the daylight this far behind an opening.
fn cone(range: u16) -> u8 {
    shine(100, range.max(1)) as u8
}

/// The whole map, whose squares already know their `exposed` and `transparent`.
pub(super) fn fill(lights: &mut [Light], map: &Map<'_>, shape: Distance) {
    if map.width() > 0 && map.height() > 0 {
        let end = Point {
            x: map.width() - 1,
            y: map.height() - 1,
        };
        light_box(lights, map, shape, [Point { x: 0, y: 0 }, end]);
    }
}

/// The squares that a change of `door` can brighten or darken.
pub(super) fn update(lights: &mut [Light], map: &Map<'_>, shape: Distance, door: Point) {
    let start = Point {
        x: door.x.saturating_sub(REACH),
        y: door.y.saturating_sub(REACH),
    };
    let end = Point {
        x: (door.x + REACH).min(map.width() - 1),
        y: (door.y + REACH).min(map.height() - 1),
    };
    light_box(lights, map, shape, [start, end]);
}

/// Every source that can reach the box lies within `SPREAD` squares of it.
fn light_box(lights: &mut [Light], map: &Map<'_>, shape: Distance, [start, end]: [Point; 2]) {
    let inside = |p: Point| p.x >= start.x && p.x <= end.x && p.y >= start.y && p.y <= end.y;
    let near = points(map)
        .skip(usize::from(start.y.saturating_sub(SPREAD)) * usize::from(map.width()))
        .take_while(|p| p.y <= end.y.saturating_add(SPREAD))
        .filter(|p| p.x + SPREAD >= start.x && p.x <= end.x.saturating_add(SPREAD));
    let at = |p| index(map, p) as usize;
    let mut openings = Vec::new();
    let mut edge = Vec::new();
    for p in near {
        let i = at(p);
        if inside(p) {
            lights[i].sky = if lights[i].exposed { 100 } else { 0 };
            lights[i].spread = 0;
        }
        if lights[i].exposed {
            continue;
        }
        for side in SIDES {
            let Some(out) = step(map, p, side).filter(|&q| lights[at(q)].exposed) else {
                continue;
            };
            if inside(p) {
                lights[i].sky = 100;
            }
            if !lights[i].transparent {
                break;
            }
            if lights[at(out)].transparent {
                edge.push(p);
            }
            // A hole in the roof lights its rim only.
            if SIDES
                .iter()
                .any(|&s| step(map, out, s).is_some_and(|q| q != p && lights[at(q)].exposed))
            {
                openings.push((p, side));
            }
        }
    }
    for (p, (dx, dy)) in openings {
        for ahead in 1..=i32::from(CONE) {
            for aside in -ahead..=ahead {
                let to = (aside * dy - ahead * dx, aside * dx - ahead * dy);
                let Some(q) = step(map, p, to).filter(|&q| inside(q)) else {
                    continue;
                };
                let range = shape.between(p, q);
                let value = cone(range);
                if range > CONE || value <= lights[at(q)].sky {
                    continue;
                }
                if p.line_to(q).all(|r| r == q || lights[at(r)].transparent) {
                    lights[at(q)].sky = value;
                }
            }
        }
    }
    let mut seen = vec![false; lights.len()];
    for steps in 1..=SPREAD {
        let mut next = Vec::new();
        for p in edge {
            let i = at(p);
            if seen[i] {
                continue;
            }
            seen[i] = true;
            if inside(p) {
                lights[i].spread = spread(steps);
            }
            next.extend(SIDES.iter().filter_map(|&side| {
                step(map, p, side).filter(|&q| {
                    let light = lights[at(q)];
                    light.transparent && !light.exposed && !seen[at(q)]
                })
            }));
        }
        edge = next;
    }
}

#[cfg(test)]
/// The same light, asked square by square without boxes or sweeps.
pub(super) fn naive(map: &Map<'_>, shape: Distance, p: Point) -> (u8, u8) {
    let exposed = |q| map.uncovered(q);
    let clear = |q| map.at(q).is_some_and(|c| c.transparent());
    let sides = |q| {
        SIDES
            .iter()
            .filter_map(move |&s| Some((s, step(map, q, s)?)))
    };
    if exposed(p) {
        return (100, 0);
    }
    let mut sky = 0;
    for t in points(map).filter(|&t| !exposed(t)) {
        for (_, out) in sides(t).filter(|&(_, q)| exposed(q)) {
            if t == p {
                sky = 100;
            }
            let away = [
                i32::from(t.x) - i32::from(out.x),
                i32::from(t.y) - i32::from(out.y),
            ];
            let to = [
                i32::from(p.x) - i32::from(t.x),
                i32::from(p.y) - i32::from(t.y),
            ];
            let ahead = to[0] * away[0] + to[1] * away[1];
            let aside = (to[0] * away[1] - to[1] * away[0]).abs();
            let range = shape.between(t, p);
            if clear(t)
                && (1..=i32::from(CONE)).contains(&ahead)
                && aside <= ahead
                && range <= CONE
                && sides(out).any(|(_, q)| q != t && exposed(q))
                && map.sees(t, p)
            {
                sky = sky.max(cone(range));
            }
        }
    }
    let mut around = vec![p];
    let mut seen = std::collections::BTreeSet::new();
    for steps in 1..=SPREAD {
        around.retain(|&q| clear(q) && !exposed(q) && seen.insert((q.x, q.y)));
        if around
            .iter()
            .any(|&q| sides(q).any(|(_, o)| exposed(o) && clear(o)))
        {
            return (sky, spread(steps));
        }
        around = around
            .iter()
            .flat_map(|&q| sides(q).map(|(_, o)| o))
            .collect();
    }
    (sky, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The numbers of BN's sixteen passes, played one after the other. The
    /// formula in `spread` must give the same light at every distance.
    #[test]
    fn the_formula_equals_the_sixteen_passes() {
        let mut row = [0_f64; 18];
        row[0] = 1.;
        for pass in 0..16_u32 {
            let decay = f64::from(pass.max(1)) * f64::from(-OPEN_AIR).exp() / f64::from(pass + 1);
            let last = row;
            for i in 1..18 {
                row[i] = last[i].max(last[i - 1] * decay);
            }
        }
        for steps in 1..=SPREAD {
            let want = row[usize::from(steps)] * 100.;
            assert!(
                (want - f64::from(spread(steps))).abs() < 1.01,
                "{steps}: {want}"
            );
        }
    }

    /// The numbers that BN 4852a1b25e gives beside a survivor with a lit
    /// flashlight (`ambient_light_at` at midnight). The light ends before the
    /// whole number of a dark sky. Older worlds keep their twelve squares.
    #[test]
    fn a_flashlight_fades_as_in_bright_nights() {
        let shape = Distance::Square;
        let [now, old] = [true, false].map(|indoors| Optics { shape, indoors });
        for (range, light) in [(2, 138), (5, 49), (12, 15), (21, 6), (27, 4), (28, 0)] {
            assert_eq!(now.lamp(300, range, 12), light, "{range}");
        }
        assert_eq!(now.span(300, 12), 27);
        assert_eq!([now.span(8000, 12), now.span(3, 12)], [VIEW, 0]);
        assert_eq!([old.lamp(300, 12, 12), old.lamp(300, 13, 12)], [8, 0]);
        assert_eq!(old.span(8000, 12), 12);
    }

    /// The mask of an imported area counts the squares below the rim of a roof
    /// as outside. An 8×8 roof on 12×12 squares leaves a mask with a 6×6 hole.
    /// The walls below the rim catch the sun and the closed room stays dark.
    #[test]
    fn the_rim_of_an_imported_roof_keeps_the_room_dark() {
        let data = crate::catalog::checkout::data();
        let cell = |id| crate::Cell {
            terrain: data.terrain(id).unwrap(),
            furniture: None,
        };
        let within = |p: Point, a, b| (a..=b).contains(&p.x) && (a..=b).contains(&p.y);
        let cells = (0..144).map(|i| Point {
            x: i % 12,
            y: i / 12,
        });
        let cells = cells.map(|p| match (within(p, 2, 9), within(p, 3, 8)) {
            (_, true) => cell("t_floor"),
            (true, _) => cell("t_wall"),
            _ => cell("t_grass"),
        });
        let mut map = Map::from_cells(data, 12, 12, cells.collect());
        let mut sky = [0xfff; 12];
        sky[3..=8].fill(0xfff & !(0b11_1111 << 3));
        map.native = Some(std::sync::Arc::new(crate::map::NativeFloor {
            bare: Default::default(),
            origin: [0; 3],
            saved: 1,
            connections: [0; 6],
            offsets: Default::default(),
            sky: [((0, 0), sky)].into(),
            sites: Default::default(),
        }));
        let optics = Optics {
            shape: Distance::Square,
            indoors: true,
        };
        let (lights, _) = super::super::field::lighting(&map, optics);
        for p in points(&map) {
            let light = lights[index(&map, p) as usize];
            let room = within(p, 3, 8);
            assert_eq!(
                (light.sky, light.spread),
                (if room { 0 } else { 100 }, 0),
                "{p:?}"
            );
            assert_eq!(light.exposed, !within(p, 2, 9), "{p:?}");
        }
    }
}
