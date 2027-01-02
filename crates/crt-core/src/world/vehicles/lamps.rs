//! Lamps that shine on their own, the light switch and the devices that a BN
//! vehicle brings switched on. BN saves a switch for every lamp
//! (`vehicle_lighting.h`, `vehicle::power_parts`), so a lamp can be lit while
//! the rest of the vehicle is dark.

use super::{
    noise,
    systems::{Case, System},
    BrokenPart, PartDefinition, Vehicle, VehicleCatalog, VehiclePart, World,
};
use crate::{world::gates, Distance};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

/// BN `vehicle_part::is_light`.
const KINDS: [&str; 7] = [
    "CONE_LIGHT",
    "WIDE_CONE_LIGHT",
    "HALF_CIRCLE_LIGHT",
    "CIRCLE_LIGHT",
    "AISLE_LIGHT",
    "DOME_LIGHT",
    "ATOMIC_LIGHT",
];

/// The farthest square that a lamp of CRT lights.
const FAR: u16 = 12;

/// Devices of BN that have no rules in CRT yet. A package that brings one
/// takes its flag from this list and adds a row to [`arrive`].
const UNRULED: [&str; 9] = [
    "SPACE_HEATER",
    "COOLER",
    "CAMERA",
    "RECHARGE",
    "ROCKWHEEL",
    "ROADHEAD",
    "AUTOPILOT",
    "TURRET",
    "ENABLED_DRAINS_EPOWER",
];

pub(super) const LIT: System = System {
    name: "lit",
    wave: gates::B_VEHICLE_PARTS,
    reads: &["bonus"],
    check: Some(check),
    load,
    dark,
    broken,
    ..System::NONE
};

/// Where a lamp takes its power from. The switch-off at a blackout sees no
/// part data, so the state says it.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Current {
    Battery,
    Own,
}

/// How a lamp gets its power, or `None` for a part that is no lamp.
fn current(def: &PartDefinition) -> Option<Current> {
    KINDS
        .iter()
        .any(|&kind| def.flags.contains(kind))
        .then_some(if def.epower < 0 {
            Current::Battery
        } else {
            Current::Own
        })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Spread {
    /// A cone of 45 degrees.
    Narrow,
    /// A cone of 90 degrees.
    Quarter,
    Half,
    Circle,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Beam {
    pub reach: u16,
    pub spread: Spread,
}

impl Beam {
    /// Whether the square `[dx, dy]` from the lamp lies in the beam of a
    /// vehicle that heads `[hx, hy]`.
    pub(super) fn covers(self, [dx, dy]: [i32; 2], [hx, hy]: [i32; 2], shape: Distance) -> bool {
        let ahead = dx * hx + dy * hy;
        shape.length(dx.unsigned_abs() as u16, dy.unsigned_abs() as u16) <= self.reach
            && match self.spread {
                Spread::Circle => true,
                // tan 22.5° = 0.4142
                Spread::Narrow => ahead * 4142 >= (dy * hx - dx * hy).abs() * 10_000,
                Spread::Half => ahead >= 0,
                Spread::Quarter => ahead >= (dy * hx - dx * hy).abs(),
            }
    }
}

/// The last whole square, at most 12, that BN lights above 3.5 in open air
/// (`lightmap.cpp`, `light_calc` and LIGHT_AMBIENT_LOW).
fn reach(bonus: f64) -> u16 {
    (1..=FAR)
        .take_while(|&d| {
            let d = f64::from(d);
            bonus / ((0.038_376_418_216 * d).exp() * d) > 3.5
        })
        .last()
        .unwrap_or(0)
}

/// BN `vpart_info::bonus`: how bright the lamp is.
pub(super) fn power(def: &PartDefinition) -> f64 {
    let bonus = def.extra.get::<f64>("bonus").ok().flatten();
    bonus.unwrap_or(0.0)
}

/// `narrow` gives a plain headlight the width of BN's `arc_width`. Older worlds
/// light a quarter of the circle with every cone.
pub(super) fn beam(def: &PartDefinition, narrow: bool) -> Beam {
    let has = |flag| def.flags.contains(flag);
    Beam {
        reach: reach(power(def)),
        spread: if narrow && has("CONE_LIGHT") {
            Spread::Narrow
        } else if has("CONE_LIGHT") || has("WIDE_CONE_LIGHT") {
            Spread::Quarter
        } else if has("HALF_CIRCLE_LIGHT") {
            Spread::Half
        } else {
            Spread::Circle
        },
    }
}

/// Switch on what BN saved as `enabled` on a part, or leave it off. `false`
/// for a device that works in BN and has no rules here yet, so that the
/// import can name it. Broken parts stay off.
pub(in crate::world) fn arrive(part: &mut VehiclePart, def: &PartDefinition) -> bool {
    if part.hp == 0 {
        return true;
    }
    if let Some(current) = current(def) {
        part.systems.lit = Some(current);
    } else if def.flags.contains("STEREO") || def.flags.contains("CHIMES") {
        noise::play(part, def);
    } else if super::farming::is_farming_part(def) {
        part.systems.farming = true;
    } else if def.cooler().is_none() {
        // Fridges and freezers are switched on by the import of the cargo.
        let reactor = def.flags.contains("REACTOR") && !def.flags.contains("PERPETUAL");
        return !(reactor || UNRULED.iter().any(|&flag| def.flags.contains(flag)));
    }
    true
}

impl Vehicle {
    /// Whether any lamp is on.
    pub fn shines(&self) -> bool {
        self.lights_on || self.parts.iter().any(|p| p.systems.lit.is_some())
    }

    /// Whether this deck has a working lamp that `ToggleLights` can switch.
    /// When `own` is true (`B_VEHICLE_PARTS`+), self-powered lamps such as
    /// `ATOMIC_LIGHT` count alongside battery-powered lamps.
    pub(super) fn has_working_lamp(&self, data: &VehicleCatalog, own: bool) -> bool {
        self.lamp_watts(data) > 0
            || own
                && self
                    .working(data)
                    .any(|(_, def)| current(def) == Some(Current::Own))
    }

    /// Whether a lamp that burns battery power shines by itself.
    pub(super) fn lamps_on_battery(&self) -> bool {
        self.parts
            .iter()
            .any(|p| p.systems.lit == Some(Current::Battery))
    }

    /// The light switch: everything off while anything shines, else every
    /// lamp on. `powered` is whether the network of the vehicle has charge.
    /// Atomic lamps need none.
    pub(super) fn switch_lamps(&mut self, data: &VehicleCatalog, powered: bool) -> Result<()> {
        if self.shines() {
            self.lights_on = false;
            for part in &mut self.parts {
                part.systems.lit = None;
            }
            return Ok(());
        }
        let wired = powered && self.lamp_watts(data) > 0;
        let mut own = false;
        for part in &mut self.parts {
            if part.hp > 0 && current(&data.parts()[&part.part]) == Some(Current::Own) {
                part.systems.lit = Some(Current::Own);
                own = true;
            }
        }
        ensure!(wired || own, "lights unavailable");
        self.lights_on = wired;
        Ok(())
    }
}

impl World<'_> {
    /// Whether any deck of the vehicle is currently lit or has a working lamp
    /// (battery-powered or self-powered such as `ATOMIC_LIGHT`) that
    /// `ToggleLights` can switch.
    pub fn vehicle_has_lights(&self, id: u32) -> bool {
        if self.vehicle_shines(id) {
            return true;
        }
        let Some(fleet) = self.fleet.as_ref() else {
            return false;
        };
        let own = self.in_wave(gates::B_VEHICLE_PARTS);
        self.decks(id)
            .any(|deck| deck.has_working_lamp(&fleet.data, own))
    }

    /// The same switch for the lamps of all decks.
    pub(super) fn switch_deck_lamps(
        &mut self,
        id: u32,
        data: &VehicleCatalog,
        powered: bool,
    ) -> Result<()> {
        let shone = self.decks(id).any(Vehicle::shines);
        let mut switched = false;
        for deck in self.deck_ids(id) {
            let v = self.vehicle_mut(deck);
            if v.shines() == shone {
                switched |= v.switch_lamps(data, powered).is_ok();
            }
        }
        ensure!(switched, "lights unavailable");
        Ok(())
    }
}

fn load(v: &Vehicle, data: &VehicleCatalog) -> u64 {
    v.parts
        .iter()
        .filter(|p| p.hp > 0 && p.systems.lit == Some(Current::Battery))
        .map(|p| u64::from(data.part_def(p).epower.unsigned_abs()))
        .sum()
}

fn dark(v: &mut Vehicle) {
    for part in &mut v.parts {
        if part.systems.lit == Some(Current::Battery) {
            part.systems.lit = None;
        }
    }
}

/// A broken lamp stays off after its repair.
fn broken(world: &mut World<'_>, part: &BrokenPart) {
    let lamp = world.vehicle_mut(part.vehicle).parts.get_mut(part.part);
    if lamp.is_some_and(|p| p.systems.lit.take().is_some()) {
        world.refresh_vehicle_sight();
    }
}

/// Whether a lit lamp is one, works and is not packed. The supply of those on
/// battery power is checked with the light switch, after the cables.
fn check(case: &Case<'_, '_>) -> Result<()> {
    let v = case.vehicle;
    for part in &v.parts {
        let Some(lit) = part.systems.lit else {
            continue;
        };
        ensure!(
            case.data.parts().get(&part.part).and_then(current) == Some(lit)
                && part.hp > 0
                && v.folded_item.is_none()
                && !(lit == Current::Battery && v.lights_on),
            "a lamp that cannot shine"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reach follows BN `light_calc`: a square at distance d is lit while
    /// bonus / (e^(0.038376418216 d) d) is above 3.5. Check the lamps of the
    /// data against distances calculated by hand.
    #[test]
    fn weak_lamps_end_early() {
        for (bonus, squares) in [
            (0.0, 0),
            (-1.0, 0),
            (f64::NAN, 0),
            (5.0, 1),
            (10.0, 2),
            (30.0, 6),
            (500.0, 12),
            (8000.0, 12),
        ] {
            assert_eq!(reach(bonus), squares, "{bonus}");
        }
    }

    /// A headlight lights 22 degrees to each side of the heading (three squares
    /// ahead and one aside, not two and one), a wide one 45, a half circle
    /// everything that is not behind, a circle all around; none beyond the
    /// reach. Ask squares ahead, beside, behind and too far.
    #[test]
    fn each_spread_covers_its_side() {
        let at =
            |spread, square| Beam { reach: 3, spread }.covers(square, [1, 0], Distance::Square);
        for (square, narrow, quarter, half, circle) in [
            ([3, 0], true, true, true, true),
            ([3, 1], true, true, true, true),
            ([2, 1], false, true, true, true),
            ([2, 2], false, true, true, true),
            ([0, 1], false, false, true, true),
            ([-1, 0], false, false, false, true),
            ([4, 0], false, false, false, false),
        ] {
            assert_eq!(at(Spread::Narrow, square), narrow, "{square:?}");
            assert_eq!(at(Spread::Quarter, square), quarter, "{square:?}");
            assert_eq!(at(Spread::Half, square), half, "{square:?}");
            assert_eq!(at(Spread::Circle, square), circle, "{square:?}");
        }
    }

    /// What: `World::vehicle_has_lights` reports true for working battery and
    /// `ATOMIC_LIGHT` lamps across all decks as well as any currently lit
    /// vehicle, while rejecting non-lamp `*_LIGHT` wheel flags, broken lamps,
    /// and pre-`B_VEHICLE_PARTS` self-powered lamps (`#599`). Why: vehicle
    /// controls must match `ToggleLights` across multi-deck vehicles and
    /// self-powered lamps without falsely matching `WHEEL_MOUNT_LIGHT` /
    /// `NEEDS_WHEEL_MOUNT_LIGHT`. How: build real catalog worlds at current and
    /// pre-`B_VEHICLE_PARTS` waves with `bicycle`, `car`, `atomic_lamp`,
    /// `atomic_light`, and `bus_double_decker`.
    #[test]
    fn vehicle_has_lights_checks_decks_atomic_lamps_and_wave() {
        use crate::{
            catalog::checkout::checkout,
            overmap::RegionCoord,
            vehicles::{PartSystems, VehiclePart},
            Calendar, Direction, MapSpec, Point, Survivor, Wave,
        };
        use serde_json::json;

        let data = &checkout().0;
        let parts = data.vehicle_catalog().unwrap();
        let spec: MapSpec = serde_json::from_value(
            json!({"rows": vec![".".repeat(50); 50], "fill_ter": "t_pavement"}),
        )
        .unwrap();
        let make_world = |wave: Wave| {
            let mut w = World::new(spec.build(data).unwrap(), Point { x: 2, y: 2 }).unwrap();
            w.enable_wave(wave).unwrap();
            w.set_survivor(Survivor::new(data)).unwrap();
            w.enable_settlement(Calendar::default()).unwrap();
            w.enable_vehicles(parts, Calendar::default()).unwrap();
            w
        };

        let test_part = |part: &str, hp: u16| VehiclePart {
            part: part.into(),
            part_id: Default::default(),
            offset: [0, 0],
            hp,
            fuel: None,
            charges: 0,
            liquid: None,
            contents: Vec::new(),
            systems: PartSystems::default(),
        };

        // Plain bicycle has WHEEL_MOUNT_LIGHT / NEEDS_WHEEL_MOUNT_LIGHT, no lamps.
        let mut w = make_world(Wave::CURRENT);
        let bike = w
            .spawn_vehicle("bicycle", Point { x: 10, y: 10 }, Direction::East, 0)
            .unwrap();
        assert!(!w.vehicle_has_lights(bike));

        // Working ATOMIC_LIGHT lamps count on B_VEHICLE_PARTS+ waves; broken ones do not.
        for lamp in ["atomic_lamp", "atomic_light"] {
            let mut w = make_world(Wave::CURRENT);
            let bike = w
                .spawn_vehicle("bicycle", Point { x: 10, y: 10 }, Direction::East, 0)
                .unwrap();
            w.vehicle_mut(bike).parts.push(test_part(lamp, 20));
            w.vehicle_mut(bike).sync_part_ids(parts);
            assert!(w.vehicle_has_lights(bike), "{lamp}");
            w.vehicle_mut(bike).parts.last_mut().unwrap().hp = 0;
            assert!(!w.vehicle_has_lights(bike), "broken {lamp}");
        }

        // Pre-B_VEHICLE_PARTS wave ignores self-powered lamps (matching ToggleLights).
        let old = Wave::try_from(gates::B_VEHICLE_PARTS - 1).unwrap();
        let mut w_old = make_world(old);
        let bike_old = w_old
            .spawn_vehicle("bicycle", Point { x: 10, y: 10 }, Direction::East, 0)
            .unwrap();
        w_old
            .vehicle_mut(bike_old)
            .parts
            .push(test_part("atomic_lamp", 20));
        w_old.vehicle_mut(bike_old).sync_part_ids(parts);
        assert!(!w_old.vehicle_has_lights(bike_old));

        // Individually lit battery lamp (lights_on == false) still shines and counts.
        let mut w_car = make_world(Wave::CURRENT);
        let car = w_car
            .spawn_vehicle("car", Point { x: 20, y: 20 }, Direction::East, 0)
            .unwrap();
        assert!(w_car.vehicle_has_lights(car));
        for p in &mut w_car.vehicle_mut(car).parts {
            if current(parts.part_def(p)).is_some() {
                p.hp = 0;
            }
        }
        assert!(!w_car.vehicle_has_lights(car));
        let lamp_idx = w_car
            .vehicle(car)
            .unwrap()
            .parts
            .iter()
            .position(|p| current(parts.part_def(p)) == Some(Current::Battery))
            .unwrap();
        let part = &mut w_car.vehicle_mut(car).parts[lamp_idx];
        part.hp = 20;
        part.systems.lit = Some(Current::Battery);
        assert!(!w_car.vehicle(car).unwrap().lights_on);
        assert!(w_car.vehicle_shines(car));
        assert!(w_car.vehicle_has_lights(car));

        // Multi-deck bus_double_decker: headlights on z=0 count from z=1, and
        // an atomic_lamp on z=1 counts from z=0 even when z=0 lamps are broken.
        let mut w_bus = make_world(Wave::CURRENT);
        let region = RegionCoord::new(1, 0).zone_id();
        let map = World::new(spec.build(data).unwrap(), Point { x: 2, y: 2 }).unwrap();
        w_bus.enter_zone(&region, Some(map)).unwrap();
        let lower = w_bus
            .spawn_vehicle(
                "bus_double_decker",
                Point { x: 25, y: 25 },
                Direction::East,
                100,
            )
            .unwrap();
        let upper = w_bus
            .decks(lower)
            .find(|d| d.is_upper_deck())
            .expect("upper deck")
            .id;
        assert!(w_bus.vehicle_has_lights(lower));
        assert!(w_bus.vehicle_has_lights(upper));
        for p in &mut w_bus.vehicle_mut(lower).parts {
            if current(parts.part_def(p)).is_some() {
                p.hp = 0;
            }
        }
        assert!(!w_bus.vehicle_has_lights(lower));
        assert!(!w_bus.vehicle_has_lights(upper));
        w_bus
            .vehicle_mut(upper)
            .parts
            .push(test_part("atomic_lamp", 20));
        w_bus.vehicle_mut(upper).sync_part_ids(parts);
        assert!(w_bus.vehicle_has_lights(lower));
        assert!(w_bus.vehicle_has_lights(upper));
    }
}
