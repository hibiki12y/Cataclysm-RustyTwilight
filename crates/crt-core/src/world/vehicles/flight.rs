//! What lifts an aircraft and how fast it goes, after BN `total_lift`,
//! `thrust_of_rotorcraft`, `coeff_air_drag` and their neighbours.
//!
//! Nothing here is saved. A vehicle flies when it is above the ground floor
//! and nothing under any of its parts holds it, so the state cannot disagree
//! with the map.
mod climb;
mod fall;

pub use climb::{Blocker, ClimbRefusal};
pub use fall::Plunge;
pub(super) use fall::ROTOR_BLOW;

use super::{
    propulsion::GRAVITY,
    systems::{Ground, System},
    towing::Gauge,
    PartDefinition, Vehicle, VehicleCatalog, World,
};
use crate::{catalog::flags::PartFlags, world::gates, Map, Point};
use std::{collections::BTreeMap, f64::consts::PI};

/// BN `vehicles::cmps_per_tile` in m/s: one square in each turn.
pub(super) const SQUARE_MPS: f64 = 1.788_16;
/// BN `air_density` in kg/m^3.
const AIR_DENSITY: f64 = 1.29;
/// No aircraft goes faster, in squares in a turn. The fastest helicopters of
/// BN reach about this, its jets twice as much. It is the side of an area, so
/// that a turn never leaves the next one, and what the saved field can hold.
const TOP_SPEED: i8 = 120;
/// The speeds that a save of BN can give to a vehicle in the air. Reverse is
/// a quarter of the top speed, as in BN.
pub(in crate::world) const AIR_SPEEDS: std::ops::RangeInclusive<i8> = -TOP_SPEED / 4..=TOP_SPEED;

pub(super) const ROW: System = System {
    name: "flight",
    wave: gates::V_FLIGHT,
    reads: &[
        "propeller_diameter",
        "lift_coff",
        "height",
        "m2c",
        "damage_modifier",
        "bonus",
    ],
    ground,
    rest: in_the_air,
    pass: |world, id, _| world.settle_flight(id),
    ..System::NONE
};

/// A square over the ground without a floor and without an obstacle.
fn in_the_air(map: &Map<'_>, at: Point) -> bool {
    map.elevation() != 0
        && map
            .resident(at)
            .is_some_and(|c| !map.supported(c) && c.move_cost().is_some())
}

/// The open air bears whatever can lift itself. Whether the lift is enough
/// shows after the move, so that an aircraft can start from a roof.
fn ground(world: &World<'_>, v: &Vehicle, map: &Map<'_>, at: Point) -> Option<Ground> {
    if map.elevation() == 0 || !in_the_air(map, at) {
        return None;
    }
    let data = &world.fleet.as_ref()?.data;
    v.has_lift(data).then_some(Ground::Open(2))
}

/// The parts that fly and what they carry. The mass is a separate question,
/// because it depends on the cargo and on who is aboard.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Airframe {
    /// Swept squares in m^2 of the working rotors and propellers.
    pub rotors: f64,
    pub propellers: f64,
    /// Newton that the balloons lift without any engine.
    pub balloon: f64,
    /// Newton for each (m/s)^2 of speed.
    pub wing: f64,
    /// Newton for each (m/s)^2 of speed that hold it back.
    pub drag: f64,
}

/// What the driver can read about an aircraft, in the units of BN.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
pub struct FlightReport {
    /// The floor that the vehicle is on. Zero is the ground.
    pub altitude: i8,
    /// Nothing under the vehicle holds it.
    pub flying: bool,
    /// Newton: the weight, the lift of the engines, balloons and wings at the
    /// present speed, and the lift of the balloons alone.
    pub weight: u32,
    pub lift: u32,
    pub idle_lift: u32,
    /// Squares in a turn from which the wings carry the vehicle. Zero without
    /// wings, or when it lifts off on the spot.
    pub takeoff: u16,
    /// Centimetres in a second.
    pub safe_speed: u32,
    pub max_speed: u32,
    pub acceleration: u32,
}

impl World<'_> {
    /// Whether aircraft leave the ground in this game.
    pub fn flight_enabled(&self) -> bool {
        self.in_wave(gates::V_FLIGHT) && self.fleet.is_some()
    }

    /// Whether the vehicle of the player hangs in the air.
    pub fn hovers(&self) -> bool {
        self.in_wave(gates::V_FLIGHT)
            && self
                .boarded_vehicle()
                .is_some_and(|v| v.speed == 0 && self.adrift(v))
    }

    /// What the instruments of an aircraft show. `None` for other vehicles.
    pub fn flight_report(&self, id: u32) -> Option<FlightReport> {
        let v = self.vehicle(id)?;
        let data = &self.fleet.as_ref()?.data;
        self.report(v, &self.aircraft(v, data)?)
    }

    /// The figures of BN's vehicle window. While the engine is off they are
    /// those that it would have with full tanks.
    pub fn flight_sheet(&self, id: u32) -> Option<FlightReport> {
        let v = self.vehicle(id)?;
        let data = &self.fleet.as_ref()?.data;
        let mut craft = self.aircraft(v, data)?;
        if !v.engine_on {
            let safe = Gauge {
                fueled: false,
                safe: true,
            };
            craft.watts = craft.ideal_watts;
            craft.safe_watts = self.engine_power(v, data, safe);
        }
        self.report(v, &craft)
    }

    fn report(&self, v: &Vehicle, craft: &Flight) -> Option<FlightReport> {
        Some(FlightReport {
            altitude: self.zone_map(&v.zone)?.elevation(),
            flying: self.adrift(v),
            weight: craft.weight as u32,
            lift: craft.lift_at(v.speed) as u32,
            idle_lift: craft.frame.balloon as u32,
            takeoff: craft.takeoff(),
            safe_speed: craft.top_speed(craft.safe_watts) as u32,
            max_speed: craft.top_speed(craft.watts) as u32,
            acceleration: craft.acceleration() as u32,
        })
    }
}

fn number(def: &PartDefinition, name: &str) -> f64 {
    def.extra.get(name).ok().flatten().unwrap_or(0.0)
}

fn disc(diameter: f64) -> f64 {
    PI * (diameter / 2.0).powi(2)
}

/// BN `thrust_of_rotorcraft` and `foward_thrust_of_propellers`, in newton.
fn thrust(area: f64, watts: u64) -> f64 {
    if area <= 0.0 || watts == 0 {
        return 0.0;
    }
    let watts = watts as f64;
    0.8642 * watts * (watts / area).powf(-0.3107)
}

/// Whether a part is one that BN `has_lift` looks for.
pub(super) fn lifts(def: &PartDefinition) -> bool {
    def.flag_bits.has(PartFlags::ANY_LIFT)
}

impl Vehicle {
    /// BN `has_lift`: a working rotor, wing or balloon, strong enough or not.
    pub(super) fn has_lift(&self, data: &VehicleCatalog) -> bool {
        self.working(data).any(|(_, d)| lifts(d))
    }

    pub(super) fn airframe(&self, data: &VehicleCatalog) -> Airframe {
        let mut frame = Airframe {
            drag: self.air_drag(data, true),
            ..Airframe::default()
        };
        for (_, def) in self.working(data) {
            if def.has_flag("ROTOR") {
                frame.rotors += disc(f64::from(def.rotor_diameter));
            }
            if def.has_flag("PROPELLER") {
                frame.propellers += disc(number(def, "propeller_diameter"));
            }
            if def.has_flag("BALLOON") {
                frame.balloon += GRAVITY * number(def, "height");
            }
            if def.has_flag("WING") {
                frame.wing += 0.5 * number(def, "lift_coff");
            }
        }
        frame
    }

    /// BN `coeff_air_drag`: every column of the vehicle from its front to its
    /// back, compared with the shape that the wind likes best. `covered` is
    /// false for a vehicle that nobody has looked into yet: BN then takes all
    /// of its seats for open ones.
    fn air_drag(&self, data: &VehicleCatalog, covered: bool) -> f64 {
        let mut mounts = BTreeMap::<[i16; 2], Vec<_>>::new();
        for part in &self.parts {
            let def = data.part_def(part);
            mounts.entry(part.offset).or_default().push((part, def));
        }
        let xs = || mounts.keys().map(|o| o[0]);
        let ys = || mounts.keys().map(|o| o[1]);
        let (Some(back), Some(front)) = (xs().min(), xs().max()) else {
            return 0.1;
        };
        let (left, right) = (ys().min().unwrap_or(0), ys().max().unwrap_or(0));
        let width = right - left + 1;
        let mut columns = BTreeMap::<i16, Column>::new();
        for (offset, parts) in &mounts {
            if !parts.iter().any(|(_, d)| d.location == "structure") {
                continue;
            }
            let x = offset[0] - back;
            let column = columns.entry(offset[1]).or_default();
            for (part, def) in parts {
                let has = |flag| def.has_flag(flag);
                let mark = |test: bool, seen: &mut Option<i16>| {
                    if test {
                        *seen = (*seen).max(Some(x));
                    }
                };
                mark(has("HALF_BOARD"), &mut column.half_board);
                mark(has("FULL_BOARD"), &mut column.full_board);
                mark(has("AISLE"), &mut column.aisle);
                mark(has("WINDSHIELD") && part.hp > 0, &mut column.shield);
                mark(has("SEAT") || has("BED"), &mut column.seat);
                mark(
                    def.location == "on_roof" && !has("SOLAR_PANEL") && !has("WING"),
                    &mut column.turret,
                );
                mark(has("ROOF"), &mut column.roof);
                mark(has("SOLAR_PANEL"), &mut column.panel);
                mark(has("WIND_TURBINE"), &mut column.windmill);
                mark(has("ROTOR"), &mut column.rotor);
                mark(has("WIND_POWERED"), &mut column.sail);
                let bare = def.location == "center"
                    && !["EXTENDABLE", "NO_ROOF_NEEDED", "WINDSHIELD", "OPENABLE"]
                        .iter()
                        .any(|f| def.has_flag(f))
                    && !(covered && self.mount_inside(data, *offset));
                mark(bare, &mut column.exposed);
                if has("LOW_FINAL_AIR_DRAG") || has("HALF_BOARD") {
                    column.last = Some(column.last.map_or(x, |last| last.min(x)));
                }
            }
        }
        let long = 2 * (front - back) > width;
        // A column without any frame counts in full, as in BN.
        let (height, shape) = (left..=right)
            .map(|y| columns.remove(&y).unwrap_or_default().drag(long, back))
            .fold((0.0, 0.0), |sum, one| (sum.0 + one.0, sum.1 + one.1));
        let tiles = f64::from(width);
        let across = match width {
            ..=5 => 0.5 + 0.4 * tiles,
            _ => 2.5 + 0.15 * (tiles - 5.0),
        };
        // BN raises the volume of the balloons to the power of 2 / 3, which
        // is zero in whole numbers.
        let balloon = self.working(data).any(|(_, d)| d.has_flag("BALLOON"));
        let shape = shape / tiles + if balloon { 1.0 } else { 0.0 };
        (shape * (height / tiles) * across * 0.5 * AIR_DENSITY).max(0.1)
    }

    /// BN `refresh_insides`: a working roof with a roof, a board or a closed
    /// door on each of the four sides.
    fn mount_inside(&self, data: &VehicleCatalog, offset: [i16; 2]) -> bool {
        let on = |at: [i16; 2]| {
            self.parts
                .iter()
                .filter(move |p| p.offset == at && p.hp > 0)
                .map(|p| (p, data.part_def(p)))
        };
        let roofed = |at| on(at).any(|(_, d)| d.flag_bits.has(PartFlags::ROOF));
        let walled = |at| {
            on(at).any(|(p, d)| {
                d.flag_bits.has(PartFlags::OBSTACLE)
                    && !(d.flag_bits.has(PartFlags::OPENABLE) && p.systems.is_open())
            })
        };
        let [x, y] = offset;
        roofed(offset)
            && [[x + 1, y], [x - 1, y], [x, y + 1], [x, y - 1]]
                .into_iter()
                .all(|at| roofed(at) || walled(at))
    }
}

/// The foremost square of each kind of part in one column, counted from the
/// back of the vehicle. `None` is behind every square. BN also means to look
/// at rams, but its comparison never holds.
#[derive(Clone, Copy, Debug, Default)]
struct Column {
    half_board: Option<i16>,
    full_board: Option<i16>,
    aisle: Option<i16>,
    seat: Option<i16>,
    exposed: Option<i16>,
    roof: Option<i16>,
    shield: Option<i16>,
    turret: Option<i16>,
    panel: Option<i16>,
    windmill: Option<i16>,
    sail: Option<i16>,
    rotor: Option<i16>,
    /// The hindmost half board or trunk door.
    last: Option<i16>,
}

impl Column {
    /// The height in metres and the drag of the shape.
    fn drag(self, long: bool, back: i16) -> (f64, f64) {
        let add = |test: bool, value: f64| if test { value } else { 0.0 };
        let front = self.half_board.max(self.full_board).max(self.shield);
        let shape = 0.25 + add(front != self.half_board, 0.2)
            + add(self.shield < self.seat, 0.3)
            + add(self.exposed.is_some(), 0.3)
            - add(long, 0.1)
            // BN compares a square counted from the back with one that is not.
            - add(self.last == Some(back), 0.1)
            + add(self.turret.is_some(), 0.3)
            + add(self.windmill.is_some(), 0.5)
            + add(self.rotor.is_some(), 0.6)
            + add(self.sail.is_some(), 0.7);
        let height = 1.4
            + add(self.roof.is_some(), 0.1)
            + add(self.aisle.is_some(), 0.6)
            + add(self.full_board.is_some(), 0.5)
            + add(self.turret.is_some(), 0.2)
            + add(self.panel.is_some(), 0.1)
            + add(self.windmill.is_some(), 0.7)
            + add(self.rotor.is_some(), 0.6)
            + add(self.sail.is_some(), 0.8);
        (height, shape)
    }
}

/// An aircraft with the mass and the engines that it has now.
#[derive(Clone, Copy, Debug)]
pub(super) struct Flight {
    pub frame: Airframe,
    /// Newton.
    pub weight: f64,
    /// Watts with the fuel at hand, zero while the engine is off, and those
    /// that do no harm to it.
    pub watts: u64,
    pub safe_watts: u64,
    /// Watts of the engines with full tanks.
    ideal_watts: u64,
    /// Squares in a turn.
    pub speed: i8,
}

impl Flight {
    fn wing_lift(&self, speed: i8) -> f64 {
        self.frame.wing * (f64::from(speed) * SQUARE_MPS).powi(2)
    }

    pub fn rotor_lift(&self) -> f64 {
        thrust(self.frame.rotors, self.watts)
    }

    /// BN `total_lift` at a speed in squares.
    pub fn lift_at(&self, speed: i8) -> f64 {
        self.rotor_lift() + self.frame.balloon + self.wing_lift(speed)
    }

    /// BN `has_sufficient_lift`.
    pub fn flies_at(&self, speed: i8) -> bool {
        self.lift_at(speed) > self.weight
    }

    /// BN `has_sufficient_lift( false, true )`: it hangs on its balloons.
    pub fn hangs(&self) -> bool {
        self.frame.balloon > self.weight
    }

    /// BN offers no switch for the engine of a flying rotorcraft that its
    /// balloons do not carry.
    pub fn needs_rotors(&self) -> bool {
        self.frame.rotors > 0.0 && !self.hangs()
    }

    /// BN `total_thrust`, in newton.
    fn thrust(&self, watts: u64) -> f64 {
        thrust(self.frame.rotors, watts) + thrust(self.frame.propellers, watts)
    }

    /// Centimetres in a second after one second of full thrust.
    pub fn acceleration(&self) -> f64 {
        100.0 * self.thrust(self.watts) / (self.weight / GRAVITY).max(1.0)
    }

    /// The same on wheels (BN `ground_acceleration`), without the resistance
    /// of the ground in the top speed.
    fn run_up(&self) -> f64 {
        let watts = self.watts as f64;
        let ratio = (watts * GRAVITY / self.weight.max(1.0)).floor();
        let top = 100.0 * (watts / self.frame.drag).cbrt();
        let now = f64::from(self.speed.unsigned_abs()) * 100.0 * SQUARE_MPS;
        1e4 * ratio / now.max(447.0).max(top / 4.0)
    }

    /// Centimetres in a second at which the drag equals the thrust.
    pub fn top_speed(&self, watts: u64) -> f64 {
        100.0 * (self.thrust(watts) / self.frame.drag).sqrt()
    }

    /// BN `get_takeoff_speed( "t/t" )`: squares in a turn, zero without wings
    /// or when the rotors and balloons lift the vehicle.
    pub fn takeoff(&self) -> u16 {
        let missing =
            self.weight - thrust(self.frame.rotors, self.ideal_watts) - self.frame.balloon;
        if self.frame.wing < 1.0 || missing <= 0.0 {
            return 0;
        }
        let kmh = (missing.trunc() / self.frame.wing).sqrt() * 3.6;
        (kmh / 1.609 / 4.0).ceil() as u16
    }

    /// Squares in a turn that the thrust allows, forward and in reverse.
    pub fn limits(&self) -> (i8, i8) {
        let squares = (self.top_speed(self.watts) / 100.0 / SQUARE_MPS) as i64;
        let forward = squares.clamp(0, i64::from(TOP_SPEED)) as i8;
        (forward, (forward / 4).max(forward.min(1)))
    }

    /// The speed after a turn with this throttle. CRT gives one square more
    /// or less up to four, as on the ground, and then as many as the thrust
    /// allows. What is over the limit fades.
    pub fn next_speed(&self, throttle: i8, flying: bool) -> i8 {
        let now = self.speed;
        let (forward, reverse) = self.limits();
        let gain = if flying {
            self.acceleration()
        } else {
            self.run_up()
        };
        let quick = (gain / 100.0 / SQUARE_MPS).clamp(1.0, 4.0) as i8;
        let step = match throttle.signum() * now.signum() {
            // Slower, and exactly back to four.
            -1 if now.abs() > 4 => (now.abs() - 4).min(4),
            1 if now.abs() >= 4 => quick,
            _ => 1,
        };
        let wanted = now + throttle * step;
        if wanted > forward {
            (now - 4).max(forward)
        } else {
            wanted
                .max(-reverse)
                .max(now.min(-reverse) + i8::from(now < -reverse))
        }
    }

    /// Thousandths of full throttle for a turn that began at `before`.
    pub fn throttle(&self, before: i8, after: i8) -> u32 {
        let load = if after.unsigned_abs() > before.unsigned_abs() {
            1000.0
        } else if after == before {
            let share = f64::from(after) * SQUARE_MPS * 100.0 / self.top_speed(self.watts).max(1.0);
            1000.0 * share.powi(2)
        } else {
            0.0
        };
        (load.min(1000.0) as u32).max(self.cruise_load(false))
    }

    /// Centimetres in a second that the air takes from `speed` cm/s in a turn
    /// without thrust.
    pub fn slowdown(&self, speed: u32) -> u32 {
        let mps = f64::from(speed) / 100.0;
        let mass = (self.weight / GRAVITY).max(1.0);
        (100.0 * self.frame.drag * mps * mps / mass).max(1.0) as u32
    }

    /// The part of the rotor lift that the weight takes, between 0 and 1 in
    /// the air. `None` without a rotor that lifts.
    fn rotor_share(&self) -> Option<f64> {
        let lift = self.rotor_lift();
        (lift > 0.0).then(|| {
            let carried = (self.weight - self.frame.balloon - self.wing_lift(self.speed)).max(0.0);
            carried / lift
        })
    }

    /// BN `idle` in the air: thousandths of full throttle that keep a
    /// rotorcraft up.
    pub fn hover_load(&self) -> u32 {
        self.rotor_share().map_or(0, |share| (100.0 * share) as u32)
    }

    /// BN `thrust` in the air: what a rotorcraft spends at least to go on, or
    /// to climb.
    pub fn cruise_load(&self, climbs: bool) -> u32 {
        let factor = if climbs { 200.0 } else { 50.0 };
        self.rotor_share()
            .map_or(0, |share| (factor * share) as u32)
    }
}

impl World<'_> {
    /// The aircraft that `v` is with its load, or `None` when it has nothing
    /// that lifts and in the games before V_FLIGHT.
    pub(super) fn aircraft(&self, v: &Vehicle, data: &VehicleCatalog) -> Option<Flight> {
        if !self.in_wave(gates::V_FLIGHT) || !v.has_lift(data) {
            return None;
        }
        let watts = |fueled, safe| self.engine_power(v, data, Gauge { fueled, safe });
        let running = |safe| if v.engine_on { watts(true, safe) } else { 0 };
        Some(Flight {
            frame: v.airframe(data),
            weight: self.propulsion_mass_kg(v, data) * GRAVITY,
            watts: running(false),
            safe_watts: running(true),
            ideal_watts: watts(false, false),
            speed: v.speed,
        })
    }
}

#[cfg(test)]
mod flying;
#[cfg(test)]
mod tests;
