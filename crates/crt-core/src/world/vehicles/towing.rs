//! Tow lines, after BN `iuse::tow_attach`, `vehicle::do_towing_move`,
//! `set_tow_directions`, `tow_cable_too_far` and `invalidate_towing`.
//!
//! Each end of a line is a mounted part of the cable's kind, as in BN, so that
//! damage reaches it like any other part. The one physical cable stays in the
//! cargo registry until the line is detached, snaps or breaks.
use super::{
    systems::{Ride, Step, System},
    BrokenPart, TowLine, Vehicle, VehicleCatalog, World, FACINGS,
};
use crate::{world::gates, Point};
use anyhow::Result;

/// BN `no_towing_slack`: the line starts to pull at this distance.
const SLACK: u16 = 8;
/// From this distance BN gives the towed vehicle 1.8 times the speed.
const SPRINT: u16 = 12;
/// BN `tow_cable_too_far`: the line snaps at this distance.
pub(super) const SNAP: u16 = 25;
/// BN's floor for the speed, in cm/s, at which acceleration is taken. CRT
/// computes no maximum speed that could raise it.
const TARGET_CMPS: i64 = 447;

pub(super) const ROW: System = System {
    name: "tow_hook",
    wave: gates::VEH_TOW,
    reads: &[
        "damaged_power_factor",
        "muscle_power_factor",
        "weight_modifier",
        "cargo_weight_modifier",
    ],
    check: Some(|case| {
        // A working hook without its line would be a cable out of nothing.
        let linked = case
            .saved
            .tows()
            .iter()
            .any(|t| t.involves(case.vehicle.id));
        anyhow::ensure!(
            linked
                || !case
                    .vehicle
                    .parts
                    .iter()
                    .any(|p| p.systems.tow_hook && p.hp > 0),
            "tow hook without a line"
        );
        Ok(())
    }),
    step: pull,
    broken: part_broke,
    detach: |v, part| {
        let p = &v.parts[part];
        anyhow::ensure!(
            !p.systems.tow_hook || p.hp == 0,
            "detach the tow line first"
        );
        Ok(())
    },
    ..System::NONE
};

/// The end of a towed vehicle that faces its hook, after BN
/// `set_tow_directions`. It is fixed when the line is tied, so later work on
/// the frame does not change it.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Pull {
    Front,
    Side,
    Back,
}

/// `hook` is the x mount of the hook, `min` and `max` those of the vehicle.
fn pull_end(hook: i16, min: i16, max: i16) -> Pull {
    let length = i32::from(max) - i32::from(min) + 1;
    let along = (i32::from(hook) - i32::from(min)).abs();
    let third = length / 3;
    if length < 3 || along > third * 2 {
        Pull::Front
    } else if along > third {
        Pull::Side
    } else {
        Pull::Back
    }
}

/// The integer watts per kilogram of both vehicles, as BN takes them.
fn power_ratio(watts: u64, mass_mg: u64) -> i64 {
    i64::try_from(u128::from(watts) * 1_000_000 / u128::from(mass_mg.max(1))).unwrap_or(i64::MAX)
}

/// BN `thrust` refuses a tower that moves forward with less than 89 cm/s of
/// acceleration per turn.
fn struggles(watts: u64, mass_mg: u64) -> bool {
    power_ratio(watts, mass_mg).saturating_mul(10_000) / TARGET_CMPS < 89
}

/// The one of the eight directions that is nearest to the given offset.
fn nearest(dx: i32, dy: i32) -> usize {
    let (ax, ay) = (i64::from(dx.abs()), i64::from(dy.abs()));
    // tan 22.5 degrees is close to 0.414.
    let x = if ax * 1000 < ay * 414 { 0 } else { dx.signum() };
    let y = if ay * 1000 < ax * 414 { 0 } else { dy.signum() };
    heading(x, y)
}

/// The index in [`FACINGS`] of a unit step.
fn heading(x: i32, y: i32) -> usize {
    match (x, y) {
        (1, 1) => 1,
        (0, 1) => 2,
        (-1, 1) => 3,
        (-1, 0) => 4,
        (-1, -1) => 5,
        (0, -1) => 6,
        (1, -1) => 7,
        _ => 0,
    }
}

/// One 45 degree step from `from` towards `to`, clockwise on a tie.
fn turn_towards(from: usize, to: usize) -> usize {
    match (to + 8 - from) % 8 {
        0 => from,
        1..=4 => (from + 1) % 8,
        _ => (from + 7) % 8,
    }
}

impl Vehicle {
    /// Where a working hook holds the line.
    pub(super) fn tow_hook(&self) -> Option<(usize, Point)> {
        let (index, part) = self
            .parts
            .iter()
            .enumerate()
            .find(|(_, p)| p.systems.tow_hook && p.hp > 0)?;
        Some((index, self.position(part.offset)?))
    }

    /// Take working hooks off. The cable itself is not their part's item.
    pub(super) fn unhook(&mut self) {
        while let Some((index, _)) = self.tow_hook() {
            // A hook holds no cargo, so the compartments only shift.
            if self.release_mount(index).is_err() {
                return;
            }
            self.parts.remove(index);
        }
    }

    pub(super) fn pulled_by(&self) -> Option<Pull> {
        let (index, _) = self.tow_hook()?;
        let xs = || self.parts.iter().map(|p| p.offset[0]);
        Some(pull_end(
            self.parts[index].offset[0],
            xs().min()?,
            xs().max()?,
        ))
    }
}

impl Vehicle {
    /// Whether BN `steering_effectiveness` lets `selfdrive` turn the vehicle.
    /// Steerable and tracked parts steer. Under `VEH_ANIMAL_ENGINE`, a lone
    /// animal hitch steers while an animal is harnessed to it.
    pub(super) fn tow_steers(&self, data: &VehicleCatalog, animal: bool) -> bool {
        let steering: Vec<_> = self
            .parts
            .iter()
            .map(|p| (p.hp > 0, &data.parts()[&p.part]))
            .filter(|(working, d)| d.has_flag("TRACKED") || *working && d.has_flag("STEERABLE"))
            .collect();
        let lone_hitch = matches!(&steering[..], [(_, d)] if d.fuels.iter().any(|f| f == "animal"))
            && !(animal && self.has_harnessed_animal(data));
        !lone_hitch && steering.iter().any(|&(working, _)| working)
    }
}

/// Which power of the engines is asked for.
#[derive(Clone, Copy)]
pub(super) struct Gauge {
    /// Only engines that have fuel now.
    pub fueled: bool,
    /// What the engines give without harm to them.
    pub safe: bool,
}

impl World<'_> {
    /// The vehicle that `id` pulls, if any.
    pub(super) fn towed_by_vehicle(&self, id: u32) -> Option<&Vehicle> {
        let line = self.vehicle_tows().iter().find(|t| t.tower == id)?;
        self.vehicle(line.towed)
    }

    /// BN `total_power_w` with a running engine, or `ideal_engine_power`.
    pub(super) fn engine_power(&self, v: &Vehicle, data: &VehicleCatalog, gauge: Gauge) -> u64 {
        let mut power = 0_i64;
        let mut decaying = 0_i64;
        let wind = self.in_wave(gates::VEH_WIND_ENGINE);
        let animal = self.in_wave(gates::VEH_ANIMAL_ENGINE);
        let hitched = animal && v.has_harnessed_animal(data);
        let fueled = |def: &super::PartDefinition| {
            !gauge.fueled
                || def.fuels.iter().any(|fuel| match fuel.as_str() {
                    "muscle" => true,
                    "wind" if wind => true,
                    "animal" if hitched => true,
                    "battery" => v.battery_j > 0,
                    _ => v.fuel(fuel) > 0,
                })
        };
        for (part, def) in v.working(data) {
            // BN `is_alternator_on`: only beside an engine that can run.
            if def.has_flag("ALTERNATOR")
                && def.power < 0
                && !v.belt_broken_at(data, part.offset)
                && v.working(data).any(|(engine, d)| {
                    engine.offset == part.offset
                        && !engine.systems.engine_off
                        && d.has_flag("ENGINE")
                        && fueled(d)
                })
            {
                power += i64::from(def.power);
            }
            if part.systems.engine_off || !def.has_flag("ENGINE") || def.power <= 0 {
                continue;
            }
            if !fueled(def) {
                continue;
            }
            let mut watts = i64::from(def.power);
            if v.position(part.offset) == Some(self.player) {
                let factor: i64 = def
                    .extra
                    .get("muscle_power_factor")
                    .ok()
                    .flatten()
                    .unwrap_or(0);
                let strength = self.survivor.as_ref().map_or(8, |s| i64::from(s.strength));
                watts += (strength - 8) * factor;
            }
            let floor: f64 = def
                .extra
                .get("damaged_power_factor")
                .ok()
                .flatten()
                .unwrap_or(0.0);
            let health = f64::from(part.hp) / f64::from(def.durability);
            // BN `engine_m2c`: the share of the power that does no harm.
            let share: i64 = def.extra.get("m2c").ok().flatten().unwrap_or(1);
            let share = if gauge.safe { share } else { 100 };
            power += (watts as f64
                * (floor + (1.0 - floor) * health)
                * super::faults::power_factor(part)) as i64
                * share
                / 100;
            decaying += i64::from(!def.has_flag("E_NO_POWER_DECAY"));
        }
        if hitched {
            power = power.saturating_add(self.animal_pull_watts(v, data));
        }
        power = power.max(0);
        if decaying > 1 {
            power = power * 4 / (4 + decaying - 1);
        }
        power as u64
    }

    /// Parts, tank contents and cargo of all decks, and any racked vehicles, as BN
    /// `calc_mass_center` adds them.
    pub(super) fn vehicle_mass_mg(&self, v: &Vehicle, data: &VehicleCatalog) -> u64 {
        match &self.fleet {
            Some(fleet) => self.vehicle_mass_mg_in(&fleet.state, v, data),
            None => self.own_vehicle_mass_mg(v, data),
        }
    }

    pub(super) fn vehicle_mass_mg_in(
        &self,
        state: &super::State,
        v: &Vehicle,
        data: &VehicleCatalog,
    ) -> u64 {
        let mut mass = self.own_vehicle_mass_mg(v, data);
        if v.has_decks() {
            for deck in state.decks(v.id).filter(|deck| deck.id != v.id) {
                mass = mass.saturating_add(self.own_vehicle_mass_mg(deck, data));
            }
        }
        if self.in_wave(crate::world::gates::VEH_RACK) {
            for other in &state.vehicles {
                if other
                    .systems
                    .racked
                    .as_ref()
                    .is_some_and(|m| m.carrier == v.id)
                {
                    mass = mass.saturating_add(self.own_vehicle_mass_mg(other, data));
                }
            }
        }
        mass
    }

    pub(super) fn own_vehicle_mass_mg(&self, v: &Vehicle, data: &VehicleCatalog) -> u64 {
        let items = self.map.catalog();
        let percent = |def: &super::PartDefinition, name| -> u64 {
            def.extra.get(name).ok().flatten().unwrap_or(100)
        };
        let mut mass = 0_u64;
        for part in &v.parts {
            let def = &data.parts()[&part.part];
            let own = items
                .item_definition(&def.item)
                .map_or(0, |d| d.weight_for(1));
            mass = mass.saturating_add(own.saturating_mul(percent(def, "weight_modifier")) / 100);
            if let Some(fuel) = part.fuel.as_deref().and_then(|f| items.item_definition(f)) {
                let each = fuel.weight_mg.max(0) as u64;
                let per = super::generators::charges_per_item(&fuel.id);
                mass = mass.saturating_add(each.saturating_mul(u64::from(part.charges)) / per);
            }
            if let Some(id) = part.systems.animal {
                mass = mass.saturating_add(self.occupant_weight(id, 1));
            }
        }
        for (row, &id) in v.cargo.iter().enumerate() {
            let held = v
                .cargo_parts
                .get(row)
                .and_then(|&i| v.parts.get(i))
                .map_or(100, |p| {
                    percent(&data.parts()[&p.part], "cargo_weight_modifier")
                });
            let weight = self.cargo_dimensions(id).map_or(0, |(weight, _)| weight);
            mass = mass.saturating_add(weight.saturating_mul(held) / 100);
        }
        mass
    }

    /// The body and gear of the people aboard, as BN `calc_mass_center` adds
    /// the weight of the passenger of each seat.
    pub(super) fn aboard_mass_mg(&self) -> u64 {
        self.aboard_mass_mg_in(self.fleet.as_ref().map(|f| &f.state))
    }

    pub(super) fn aboard_mass_mg_in(&self, state: Option<&super::State>) -> u64 {
        // Without the rules of mounts nobody has a height. BN's default.
        let body = |cm: u64| cm * cm * 2500;
        let cm = if self.mounts.is_some() {
            self.rider_size().1
        } else {
            175
        };
        let mut mass = body(cm).saturating_add(self.load().weight_mg);
        let seated = state.into_iter().flat_map(|s| s.passengers.keys());
        for npc in self.npcs().filter(|n| seated.clone().any(|&id| id == n.id)) {
            let gear = npc.gear.iter().flat_map(|g| g.ids());
            mass = gear
                .filter_map(|id| self.cargo_dimensions(id))
                .fold(mass.saturating_add(body(175)), |sum, (weight, _)| {
                    sum.saturating_add(weight)
                });
        }
        mass
    }

    /// The power of a tower and the mass of both vehicles of its line.
    pub(super) fn tow_load(&self, id: u32) -> Option<(u64, u64)> {
        let v = self.vehicle(id)?;
        let towed = self.towed_by_vehicle(id)?;
        let data = &self.fleet.as_ref()?.data;
        let mut mass = self
            .vehicle_mass_mg(v, data)
            .saturating_add(self.vehicle_mass_mg(towed, data));
        if self.is_aboard(id) {
            mass = mass.saturating_add(self.aboard_mass_mg());
        }
        let gauge = Gauge {
            fueled: true,
            safe: false,
        };
        Some((self.engine_power(&self.whole(v), data, gauge), mass))
    }

    /// Whether the vehicle pulls too much to gain speed.
    pub fn vehicle_tow_struggles(&self, id: u32) -> bool {
        self.tow_load(id)
            .is_some_and(|(watts, mass)| struggles(watts, mass))
    }

    /// The speed after the throttle. With less than one watt per kilogram BN
    /// gives no acceleration at all. A struggling tower does not speed up while
    /// it rolls forward. Both can still brake, unlike in BN.
    pub(super) fn tow_limited_speed(&self, id: u32, old: i8, wanted: i8) -> Result<i8> {
        let Some((watts, mass)) = self.tow_load(id) else {
            return Ok(wanted);
        };
        let faster = wanted.unsigned_abs() > old.unsigned_abs();
        if faster && power_ratio(watts, mass) == 0 {
            anyhow::ensure!(old != 0, "too heavy for its engine(s) to pull");
            return Ok(old);
        }
        if old > 0 && faster && struggles(watts, mass) {
            return Ok(old);
        }
        Ok(wanted)
    }

    /// Whether the towed vehicle can go from one pose to the other.
    fn tow_path_open(&self, from: &Vehicle, to: &Vehicle) -> bool {
        from.parts.iter().all(|part| {
            let (Some(start), Some(end)) = (from.position(part.offset), to.position(part.offset))
            else {
                return false;
            };
            let mut previous = start;
            start.line_to(end).all(|at| {
                let corners = previous.x == at.x
                    || previous.y == at.y
                    || [
                        Point {
                            x: previous.x,
                            y: at.y,
                        },
                        Point {
                            x: at.x,
                            y: previous.y,
                        },
                    ]
                    .into_iter()
                    .all(|side| self.open_square(to, side).is_some());
                previous = at;
                corners && self.open_square(to, at).is_some()
            })
        })
    }

    /// One square of BN `do_towing_move` for the towed vehicle. It stays where
    /// it is if something is in the way.
    fn tow_step(&mut self, id: u32, toward: Point, end: Pull) -> bool {
        let Some(towed) = self.vehicle(id).cloned() else {
            return false;
        };
        let Some((_, hook)) = towed.tow_hook() else {
            return false;
        };
        let dx = i32::from(toward.x) - i32::from(hook.x);
        let dy = i32::from(toward.y) - i32::from(hook.y);
        let facing = FACINGS
            .iter()
            .position(|&d| d == towed.facing)
            .expect("heading");
        let moved = |turned: usize, travel: usize| {
            let mut next = towed.clone();
            next.facing = FACINGS[turned];
            next.origin = towed.origin.neighbor(FACINGS[travel])?;
            self.map.at(next.origin)?;
            (self.tow_path_open(&towed, &next) && self.high_obstacle(&next).is_none())
                .then_some(next)
        };
        // BN `selfdrive` cannot turn a vehicle without working steering, which
        // then rolls straight on.
        let steers = self.fleet.as_ref().is_some_and(|fleet| {
            towed.tow_steers(&fleet.data, self.in_wave(gates::VEH_ANIMAL_ENGINE))
        });
        let turn = |to| {
            if steers {
                turn_towards(facing, to)
            } else {
                facing
            }
        };
        let next = match end {
            // Dragged sideways without a turn of the wheels.
            Pull::Side => {
                let second = hook.line_to(toward).nth(1).unwrap_or(toward);
                let x = (i32::from(toward.x) - i32::from(second.x)).signum();
                let y = (i32::from(toward.y) - i32::from(second.y)).signum();
                let (x, y) = if (x, y) == (0, 0) {
                    (dx.signum(), dy.signum())
                } else {
                    (x, y)
                };
                moved(facing, heading(x, y))
            }
            Pull::Front => {
                let turned = turn(nearest(dx, dy));
                moved(turned, turned).or_else(|| moved(facing, facing))
            }
            Pull::Back => {
                let turned = turn(nearest(-dx, -dy));
                moved(turned, (turned + 4) % 8).or_else(|| moved(facing, (facing + 4) % 8))
            }
        };
        let Some(next) = next else {
            return false;
        };
        self.carry_decks(&next);
        *self.vehicle_mut(id) = next;
        self.refresh_vehicle_sight();
        true
    }

    /// Take the line of `id` away and return it.
    fn cut_tow(&mut self, id: u32) -> Option<TowLine> {
        let line = self.vehicle_tows().iter().find(|t| t.involves(id))?.clone();
        self.tows_mut().retain(|t| t.item != line.item);
        for end in [line.tower, line.towed] {
            self.unhook_or_defer(end);
        }
        Some(line)
    }
}

/// BN moves the towed vehicle after each square of a tower that goes forward,
/// and checks the length after each move.
fn pull(world: &mut World<'_>, v: &mut Vehicle, ride: &mut Ride<'_>, step: Step) -> Result<()> {
    let Some(line) = world.vehicle_tows().iter().find(|t| t.tower == v.id) else {
        return Ok(());
    };
    let (towed, item, end) = (line.towed, line.item, line.pull);
    let Some((_, hook)) = v.tow_hook() else {
        return Ok(());
    };
    let far = |world: &World<'_>| {
        world
            .vehicle(towed)
            .and_then(Vehicle::tow_hook)
            .map(|(_, at)| (at, world.distance_to(hook, at)))
    };
    if step == Step::Square && v.speed > 0 {
        if let Some((_, distance)) = far(world).filter(|&(_, d)| d >= SLACK) {
            world.settle_drive(v, ride.data)?;
            // UNMOUNT_ON_MOVE cables leave a vehicle that is dragged away.
            ride.report
                .produced
                .extend(world.shed_vehicle_cables(towed));
            for _ in 0..if distance >= SPRINT { 2 } else { 1 } {
                if !world.tow_step(towed, hook, end) {
                    break;
                }
            }
        }
    }
    if let Some((at, _)) = far(world).filter(|&(_, d)| d >= SNAP) {
        world.settle_drive(v, ride.data)?;
        let zone = v.zone.clone();
        world.cut_tow(towed);
        v.unhook();
        world.drop_stored_items(&zone, at, std::iter::once(item));
        ride.report.produced.push(item);
    }
    Ok(())
}

/// BN drops one cable where a hook breaks, takes the other hook off and
/// leaves the broken one on its vehicle.
fn part_broke(world: &mut World<'_>, broken: &BrokenPart) {
    let hook = world
        .vehicle(broken.vehicle)
        .and_then(|v| v.parts.get(broken.part))
        .is_some_and(|p| p.systems.tow_hook);
    if !hook {
        return;
    }
    if let Some(line) = world.cut_tow(broken.vehicle) {
        world.drop_stored_items(&broken.zone, broken.position, std::iter::once(line.item));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// BN trisects the length from the lowest x mount: rear hooks pull the
    /// vehicle backwards, middle ones drag it and front ones steer it. Short
    /// vehicles always count as front.
    #[test]
    fn hook_position_chooses_the_pull() {
        // Length 6, third 2: mounts -3..=2.
        for (x, pull) in [
            (-3, Pull::Back),
            (-1, Pull::Back),
            (0, Pull::Side),
            (1, Pull::Side),
            (2, Pull::Front),
        ] {
            assert_eq!(pull_end(x, -3, 2), pull, "{x}");
        }
        assert_eq!(pull_end(0, 0, 1), Pull::Front);
    }

    /// The limit is BN's `accel < 89` with 100 * 100 * ratio / 447: three
    /// whole watts per kilogram give 67, four give 89.
    #[test]
    fn four_watts_per_kilogram_pull_freely() {
        let tonne = 1_000_000_000;
        assert!(struggles(3999, tonne));
        assert!(!struggles(4000, tonne));
        assert!(struggles(0, 0));
    }

    /// The towed vehicle turns one eighth a square towards its tower.
    #[test]
    fn headings_turn_one_step_towards_the_line() {
        assert_eq!(nearest(5, 1), 0);
        assert_eq!(nearest(3, 3), 1);
        assert_eq!(nearest(0, -4), 6);
        assert_eq!(turn_towards(0, 2), 1);
        assert_eq!(turn_towards(0, 6), 7);
        assert_eq!(turn_towards(7, 0), 0);
        assert_eq!(turn_towards(3, 3), 3);
    }

    /// What: breaking a tow hook alongside a higher-index part in the same
    /// batch defers `unhook()` until `settle_broken_parts` drains `waiting`.
    /// Why: `audit-world` P0-5 (`parts.remove` shifted queued indices).
    /// How: hold blows on a tower with `[frame, tow_hook, tank]`, break both
    /// the hook (index 1) and tank (index 2), release blows, and assert both
    /// indices settle and the partner's working hook is removed afterward.
    #[test]
    fn deferred_unhook_preserves_queued_broken_part_indices() {
        use crate::{Calendar, Catalog, Direction, MapSpec, Survivor, Wave};
        use serde_json::json;
        use std::path::Path;

        let data =
            Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap();
        let spec: MapSpec = serde_json::from_value(
            json!({"rows": vec![".".repeat(12); 12], "fill_ter": "t_pavement"}),
        )
        .unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), Point { x: 1, y: 1 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(&data)).unwrap();
        w.enable_vehicles(data.vehicle_catalog().unwrap(), Calendar::default())
            .unwrap();
        w.enable_vehicle_cables().unwrap();
        let vdata = w.fleet.as_ref().unwrap().data.clone();
        let mut tower = Vehicle::new(1, "car", "valley", Point { x: 4, y: 4 }, Direction::East);
        let mut hook1 = super::super::VehiclePart::new("frame_vertical", [0, 0], 100);
        hook1.systems.tow_hook = true;
        let mut tank = super::super::VehiclePart::new("tank", [0, 0], 100);
        tank.fuel = Some("gasoline".into());
        tank.charges = 50;
        tower.parts = vec![
            super::super::VehiclePart::new("frame_vertical", [0, 0], 100),
            hook1,
            tank,
        ];
        let mut towed = Vehicle::new(2, "car", "valley", Point { x: 2, y: 4 }, Direction::East);
        let mut hook2 = super::super::VehiclePart::new("frame_vertical", [0, 0], 100);
        hook2.systems.tow_hook = true;
        towed.parts = vec![
            super::super::VehiclePart::new("frame_vertical", [0, 0], 100),
            hook2,
        ];
        let item = w
            .place_single_by_id(Point { x: 2, y: 1 }, "hd_tow_cable")
            .unwrap();
        w.store_cargo(item).unwrap();
        w.fleet.as_mut().unwrap().state.vehicles = vec![tower, towed];
        w.tows_mut().push(TowLine {
            tower: 1,
            towed: 2,
            item,
            cable: "hd_tow_cable".into(),
            pull: Pull::Front,
        });

        w.hold_blows();
        let mut copy = w.vehicle(1).unwrap().clone();
        w.strike_part(&mut copy, &vdata, 1, super::super::damage::Blow::crash(200));
        w.strike_part(&mut copy, &vdata, 2, super::super::damage::Blow::crash(200));
        *w.vehicle_mut(1) = copy;
        let settled = w.release_blows();
        let indices: Vec<_> = settled.iter().map(|b| (b.vehicle, b.part)).collect();
        assert_eq!(indices, vec![(1, 1), (1, 2)]);
        assert!(w.vehicle_tows().is_empty());
        assert!(w.vehicle(2).unwrap().tow_hook().is_none());
        assert_eq!(w.vehicle(1).unwrap().parts[2].charges, 0);
        assert!(w.snapshot().is_ok());
    }
}
