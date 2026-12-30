//! Where the lamps of a vehicle shine (`vehicle_lighting.h` and the vehicles in
//! `map::generate_lightmap`): along the direction in which they are mounted,
//! around in circles or only every other turn. Which of them are on is told by
//! `lamps`.

use std::sync::Arc;

use anyhow::{ensure, Context, Result};
use serde::Deserialize;

use super::{
    fittings::permit,
    lamps,
    systems::{Case, System},
    PartDefinition, Vehicle, VehicleCatalog, World,
};
use crate::{
    catalog::flags::PartFlags,
    world::{gates, senses::Beacon},
    Direction, Point, MOVES_PER_TURN,
};

pub(super) const AIM: System = System {
    name: "aim",
    wave: gates::SENSES_LIGHT,
    reads: &["rotating_light"],
    check: Some(check),
    ..System::NONE
};

fn check(case: &Case<'_, '_>) -> Result<()> {
    let turned = case.vehicle.parts.iter().filter_map(|p| {
        let aim = p.systems.aim?;
        Some(aim < 360 && aim > 0 && turns(case.data.parts().get(&p.part)?))
    });
    ensure!(turned.into_iter().all(|ok| ok), "a lamp that cannot turn");
    Ok(())
}

/// `vpart_rotating_light`. A part names only what differs from its parent, and
/// the parent has these values.
#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
struct Rotating {
    arc: u16,
    step: i64,
    phase: i64,
    period: serde_json::Value,
    beams: u16,
}

impl Default for Rotating {
    fn default() -> Self {
        Self {
            arc: 30,
            step: 90,
            phase: 0,
            period: 1.into(),
            beams: 2,
        }
    }
}

impl Rotating {
    fn of(def: &PartDefinition) -> Option<Self> {
        def.extra.get("rotating_light").ok().flatten()
    }

    /// `direction_at`: how far it has turned, in degrees.
    fn turned(&self, turn: u64) -> i64 {
        let period = match self.period.as_i64() {
            Some(turns) => turns,
            None => crate::catalog::duration(&self.period).unwrap_or(1),
        };
        let gcd = |mut a: i64, mut b: i64| {
            while b != 0 {
                (a, b) = (b, a % b);
            }
            a
        };
        let states = match self.step.abs() {
            0 => 1,
            step => 360 / gcd(360, step * i64::from(self.beams.max(1))),
        };
        self.phase + self.step * (turn as i64 / period.max(1) % states)
    }
}

/// How wide a lamp shines that points somewhere (`arc_width`).
fn width(def: &PartDefinition) -> Option<u16> {
    let has = |flag| def.flags.contains(flag);
    if has("CONE_LIGHT") {
        Some(45)
    } else if has("WIDE_CONE_LIGHT") {
        Some(90)
    } else {
        has("HALF_CIRCLE_LIGHT").then_some(180)
    }
}

/// Whether the direction of the mount matters.
pub(in crate::world) fn turns(def: &PartDefinition) -> bool {
    width(def).is_some() || Rotating::of(def).is_some()
}

/// Degrees from the east toward the south.
fn degrees(facing: Direction) -> i64 {
    match facing {
        Direction::East => 0,
        Direction::SouthEast => 45,
        Direction::South => 90,
        Direction::SouthWest => 135,
        Direction::West => 180,
        Direction::NorthWest => 225,
        Direction::North => 270,
        Direction::NorthEast => 315,
    }
}

/// A lamp that is on.
#[derive(Clone, Debug)]
pub(super) struct Lantern {
    at: Point,
    power: f32,
    /// The width of the beam and its direction on the map.
    beam: Option<(u16, i64)>,
    rotating: Option<Rotating>,
    /// It shines only in odd or only in even turns.
    odd: Option<bool>,
    /// All squares of the vehicle, for a lamp outside of it.
    carrier: Arc<Vec<Point>>,
}

impl Lantern {
    fn beacons(&self, turn: u64, [dx, dy]: [i32; 2]) -> impl Iterator<Item = Beacon> + '_ {
        let place = move |p: Point| [i32::from(p.x) + dx, i32::from(p.y) + dy];
        // `once_every` holds on the turns that the period divides.
        let dark = self.odd.is_some_and(|odd| odd != (turn % 2 == 0));
        let (count, arc) = match (&self.rotating, self.beam) {
            (Some(light), Some((_, base))) => {
                let count = light.beams.max(1);
                (count, Some((light.arc.max(1), base + light.turned(turn))))
            }
            (None, Some(beam)) => (1, Some(beam)),
            (_, None) => (u16::from(!dark), None),
        };
        (0..count).map(move |i| Beacon {
            at: place(self.at),
            power: self.power,
            arc: arc.map(|(width, angle)| {
                let angle = angle + 360 * i64::from(i) / i64::from(count);
                [angle.rem_euclid(360) as u16, width]
            }),
            carrier: Arc::new(self.carrier.iter().map(|&p| place(p)).collect()),
        })
    }
}

fn lanterns(v: &Vehicle, data: &VehicleCatalog, supplied: bool, out: &mut Vec<Lantern>) {
    let first = out.len();
    let mut carrier: Option<Arc<Vec<Point>>> = None;
    let (mut sum, mut share) = (0., 1.);
    for part in v.parts.iter().filter(|p| p.hp > 0) {
        let def = data.part_def(part);
        let wired = supplied && def.epower < 0 && def.flag_bits.has(PartFlags::ANY_LIGHT);
        if !wired && part.systems.lit.is_none() {
            continue;
        }
        let Some(at) = v.position(part.offset) else {
            continue;
        };
        let power = lamps::power(def) as f32;
        let (rotating, width) = (Rotating::of(def), width(def));
        let outside = def.location == "on_roof" || rotating.is_some() || width.is_some();
        let has = |flag| def.flags.contains(flag);
        // `veh_luminance`: every headlight shines with the light of all of them,
        // where each one after the first adds a little less.
        if width.is_some_and(|w| w < 180) {
            sum += power / share;
            share *= 1.1;
        }
        let ahead = degrees(v.facing) + i64::from(part.systems.aim.unwrap_or(0));
        out.push(Lantern {
            at,
            power,
            beam: width
                .or(rotating.as_ref().map(|r| r.arc))
                .map(|width| (width, ahead)),
            odd: match (has("ODDTURN"), has("EVENTURN")) {
                (true, false) => Some(true),
                (false, true) => Some(false),
                _ => None,
            },
            // BN asks for a cone first, then for a rotating lamp.
            rotating: rotating.filter(|_| width.map_or(true, |w| w == 180)),
            carrier: if outside {
                carrier
                    .get_or_insert_with(|| {
                        let squares = v.parts.iter().filter_map(|p| v.position(p.offset));
                        let squares: std::collections::BTreeSet<_> =
                            squares.map(|p| (p.y, p.x)).collect();
                        Arc::new(squares.into_iter().map(|(y, x)| Point { x, y }).collect())
                    })
                    .clone()
            } else {
                Arc::default()
            },
        });
    }
    for lamp in &mut out[first..] {
        if lamp.rotating.is_none() && lamp.beam.is_some_and(|(width, _)| width < 180) {
            lamp.power = sum;
        }
    }
}

impl World<'_> {
    /// The working lamps of a vehicle that shine to one side, each with its part
    /// and its direction on the map: degrees from the east toward the south.
    pub fn lamp_aims(&self, id: u32) -> Vec<(usize, u16)> {
        let Some((v, fleet)) = self.vehicle(id).zip(self.fleet.as_ref()) else {
            return Vec::new();
        };
        if !self.in_wave(gates::SENSES_LIGHT) {
            return Vec::new();
        }
        let parts = v.parts.iter().enumerate();
        parts
            .filter(|(_, p)| p.hp > 0 && width(fleet.data.part_def(p)).is_some())
            .map(|(i, p)| {
                let angle = degrees(v.facing) + i64::from(p.systems.aim.unwrap_or(0));
                (i, angle.rem_euclid(360) as u16)
            })
            .collect()
    }

    /// Turn a lamp toward a square. BN asks for it when the lamp is installed
    /// (`veh_interact::do_install`), and it takes a turn here.
    pub fn aim_lamp(&mut self, id: u32, part: usize, toward: Point) -> Result<()> {
        ensure!(
            self.lamp_aims(id).iter().any(|&(i, _)| i == part),
            "no lamp that turns"
        );
        let v = self.vehicle(id).context("unknown vehicle")?;
        let at = v.position(v.parts[part].offset);
        let at = at.context("part outside map")?;
        permit!(
            v.speed == 0,
            "먼저 차량을 세우세요.",
            "Stop the vehicle first."
        );
        permit!(
            super::harness::within_reach(self, id, at),
            "손이 닿지 않습니다.",
            "It is out of reach."
        );
        permit!(
            toward != at,
            "비출 방향의 칸을 고르십시오.",
            "Choose a square in the direction of the light."
        );
        let [x, y] = [
            f64::from(toward.x) - f64::from(at.x),
            f64::from(toward.y) - f64::from(at.y),
        ];
        let angle = y.atan2(x).to_degrees().round() as i64 - degrees(v.facing);
        let aim = angle.rem_euclid(360) as u16;
        let mut next = self.clone();
        next.vehicle_mut(id).parts[part].systems.aim = (aim > 0).then_some(aim);
        next.refresh_vehicle_sight();
        next.advance_time(MOVES_PER_TURN)?;
        *self = next;
        Ok(())
    }

    pub(super) fn lanterns(&self, zone: &str) -> Vec<Lantern> {
        let mut out = Vec::new();
        let Some(fleet) = self
            .fleet
            .as_ref()
            .filter(|_| self.in_wave(gates::SENSES_LIGHT))
        else {
            return out;
        };
        for v in self.vehicles().filter(|v| v.zone == zone && v.shines()) {
            let supplied = v.lights_on && self.vehicle_supplied(&fleet.state, v);
            lanterns(v, &fleet.data, supplied, &mut out);
        }
        out
    }

    /// The beams and lamps of all vehicles of an area in this turn. `offset` is
    /// where the area begins on the active map.
    pub(in crate::world) fn beacons(&self, zone: &str, turn: u64, offset: [i32; 2]) -> Vec<Beacon> {
        let Some(fleet) = &self.fleet else {
            return Vec::new();
        };
        let parked;
        let lamps = if zone == self.active_zone() {
            &fleet.sight.lanterns
        } else {
            parked = self.lanterns(zone);
            &parked
        };
        lamps.iter().flat_map(|l| l.beacons(turn, offset)).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::{catalog::checkout::data, Calendar, Cell, Map, Wave};

    /// A new vehicle that faces north on open ground at a moonless midnight.
    fn parked(id: &str) -> (World<'static>, u32) {
        let ground = Cell {
            terrain: data().terrain("t_dirt").unwrap(),
            furniture: None,
        };
        let map = Map::from_cells(data(), 132, 132, vec![ground; 132 * 132]);
        let mut w = World::new(map, Point { x: 65, y: 65 }).unwrap();
        let midnight = Calendar::new(60, 0, 30).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_senses(midnight).unwrap();
        w.enable_vehicles(data().vehicle_catalog().unwrap(), midnight)
            .unwrap();
        let at = Point { x: 77, y: 65 };
        let v = w.spawn_vehicle(id, at, Direction::North, 100).unwrap();
        (w, v)
    }

    fn change(w: &mut World<'_>, id: u32, f: impl Fn(&mut Vehicle)) {
        let vehicles = &mut w.fleet.as_mut().unwrap().state.vehicles;
        f(vehicles.iter_mut().find(|v| v.id == id).unwrap());
        w.refresh_vehicle_sight();
    }

    /// The squares within 60 that are brighter than the night.
    fn lit(w: &World<'_>) -> BTreeSet<[i32; 2]> {
        let pass = w.sight_pass();
        let light = pass.light.as_ref().unwrap();
        (5..=125)
            .flat_map(|y| (5..=125).map(move |x| [x, y]))
            .filter(|&p| light.at(p) > 3.71)
            .collect()
    }

    /// The same vehicles stood in BN with all lamps on, and a probe counted the
    /// squares in their light. The end of a beam is off by a square here and
    /// there, see `cast::beam`. The lights of an ambulance turn by a quarter
    /// every turn, and with two beams they come back after two turns.
    #[test]
    fn vehicles_light_the_squares_of_bn() {
        for (id, turn, squares) in [
            ("car", 0, 1671_usize),
            ("motorcycle", 0, 1551),
            ("policecar", 0, 2714),
            ("policecar", 1, 2714),
            ("ambulance", 0, 2254),
            ("ambulance", 1, 2772),
            ("ambulance", 2, 2254),
            ("fire_truck", 0, 2157),
            ("fire_truck", 1, 2528),
            ("truck_swat", 0, 2755),
        ] {
            let (mut w, v) = parked(id);
            assert!(lit(&w).is_empty(), "{id} is dark");
            change(&mut w, v, |v| v.lights_on = true);
            w.elapsed_moves = turn * 100;
            let found = lit(&w).len();
            assert!(
                found.abs_diff(squares) * 50 <= squares,
                "{id} in turn {turn}: {found}, not {squares}"
            );
        }
    }

    /// A headlight shines where it was mounted to shine, and it keeps that
    /// against the vehicle when the vehicle turns.
    #[test]
    fn a_headlight_shines_where_it_points() {
        let (mut w, v) = parked("motorcycle");
        change(&mut w, v, |v| v.lights_on = true);
        let ahead = lit(&w);
        assert!(ahead.contains(&[77, 40]) && !ahead.contains(&[77, 90]));
        change(&mut w, v, |v| {
            for part in &mut v.parts {
                if turns(data().vehicle_catalog().unwrap().part_def(part)) {
                    part.systems.aim = Some(180);
                }
            }
        });
        let behind = lit(&w);
        assert!(!behind.contains(&[77, 40]) && behind.contains(&[77, 90]));
        change(&mut w, v, |v| v.facing = Direction::East);
        assert!(lit(&w).contains(&[50, 65]));
    }

    /// The survivor turns a lamp in reach toward a square. The direction stays
    /// with the part, through a save too. A lamp out of reach, its own square, a
    /// part that is no lamp and a game without these rules are refused, and
    /// nothing changes.
    #[test]
    fn a_lamp_in_reach_is_turned_toward_a_square() {
        let (mut w, v) = parked("motorcycle");
        let fresh = w.clone();
        change(&mut w, v, |v| v.lights_on = true);
        let (part, aim) = w.lamp_aims(v)[0];
        assert_eq!(aim, 270, "north");
        let vehicle = w.vehicle(v).unwrap();
        let lamp = vehicle.position(vehicle.parts[part].offset).unwrap();
        let south = Point { x: lamp.x, y: 120 };
        assert!(w.aim_lamp(v, part, south).is_err(), "out of reach");
        w.player = Point {
            x: lamp.x + 1,
            y: lamp.y,
        };
        let other = (0..vehicle_parts(&w, v)).find(|&i| i != part).unwrap();
        for (part, at) in [(part, lamp), (other, south), (usize::MAX, south)] {
            assert!(w.aim_lamp(v, part, at).is_err());
        }
        let before = w.elapsed_moves;
        w.aim_lamp(v, part, south).unwrap();
        assert_eq!(w.elapsed_moves, before + u64::from(MOVES_PER_TURN));
        assert_eq!(w.lamp_aims(v)[0], (part, 90));
        assert!(lit(&w).contains(&[77, 90]));
        let saved = w.snapshot().unwrap();
        let mut again = fresh;
        again.restore_snapshot(&saved, |_| unreachable!()).unwrap();
        assert_eq!(again.lamp_aims(v), w.lamp_aims(v));
        assert_eq!(lit(&again), lit(&w));
        w.aim_lamp(v, part, Point { x: lamp.x, y: 9 }).unwrap();
        assert_eq!(w.vehicle(v).unwrap().parts[part].systems.aim, None);
    }

    fn vehicle_parts(w: &World<'_>, id: u32) -> usize {
        w.vehicle(id).unwrap().parts.len()
    }
}
