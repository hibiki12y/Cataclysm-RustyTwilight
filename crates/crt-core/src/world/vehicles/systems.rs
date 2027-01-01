//! What a vehicle keeps and does beyond the chassis, the battery and the
//! wheels in [`Vehicle`].
//!
//! Every feature is one row of [`SYSTEMS`]. A new one brings its rules in its
//! own module, adds an optional field to [`VehicleSystems`] or [`PartSystems`]
//! if it keeps something, and adds a row to the table. Driving, the power
//! clock and the check of a save call the rows, so those files stay as they
//! are. The client lists its switches in the same way, in `DEVICES` of
//! `controls/vehicles.rs`.
//!
//! - A row works only in games with the rules of its wave. In older ones it is
//!   never called, and a save that holds its state cannot be loaded.
//! - State that belongs to one part goes in [`PartSystems`]. It then moves
//!   with the part when another part is removed and all later indices shift.
//! - Empty state stays out of the snapshot.
//! - Include a new load or source in the idle check in `Vehicle::needs_power_tick`.
//!   It must still run when a parked vehicle changes its battery independently.
use super::{BrokenPart, State, Vehicle, VehicleCatalog, VehicleReport, World};
use crate::{world::gates, Map, Point, Wave};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

/// In the order in which they act.
const SYSTEMS: &[System] = &[
    super::towing::ROW,
    super::animals::ROW,
    super::turrets::ROW,
    super::generators::ROW,
    super::harness::ROW,
    WRECK,
    DOORS,
    super::access::LOCKS,
    super::noise::NOISE,
    super::ignition::IGNITION,
    super::engines::ROW,
    super::faults::ROW,
    super::seats::COAST,
    BRAKE_HOLD,
    super::tracking::ROW,
    super::autopilot::ROW,
    super::autodrive::ROW,
    STOWAWAYS,
    super::lamps::LIT,
    super::beacons::AIM,
    super::comfort::COMFORT,
    super::stains::BLOOD,
    super::labels::LABEL,
    super::labels::CUSTOM_NAME,
    super::looks::SHAPE,
    super::loot::ROW,
    super::rack::ROW,
    super::links::SUMMONED,
    super::links::ZONES,
    super::links::CREW,
    super::flight::ROW,
    super::propulsion::ROW,
    super::farming::ROW,
    super::decks::DECK,
    #[cfg(test)]
    tests::IDLE,
    #[cfg(test)]
    tests::DRILL,
];

/// Monsters on the mounts ride along. Their rules are in `nudge`.
const STOWAWAYS: System = System {
    name: "stowaways",
    wave: gates::COMBAT_MONSTER_VEHICLES,
    reads: &["weight_modifier", "cargo_weight_modifier"],
    depart: |world, v, _| {
        world.note_stowaways(v);
        Ok(())
    },
    step: |world, v, _, step| {
        // The monsters stay on the map that the vehicle leaves.
        if step == Step::Crossing {
            world.forget_stowaways();
        } else {
            world.carry_stowaways(v);
        }
        Ok(())
    },
    arrive: |world, _, _| {
        world.forget_stowaways();
        Ok(())
    },
    ..System::NONE
};

/// Doors and curtains. Their rules are in `access`.
const DOORS: System = System {
    name: "open",
    wave: gates::VEH_ACCESS_DOORS,
    check: Some(check_doors),
    ..System::NONE
};

fn check_doors(case: &Case<'_, '_>) -> Result<()> {
    ensure!(
        case.vehicle
            .parts
            .iter()
            .all(|p| !p.systems.open || case.data.parts()[&p.part].flags.contains("OPENABLE")),
        "only a door or a curtain can stand open"
    );
    Ok(())
}

/// State of a whole vehicle. One optional field for each system, left out of
/// the snapshot while it is empty.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct VehicleSystems {
    /// A player rename. The original BN identity remains part of the import.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::present"
    )]
    pub(super) custom_name: Option<String>,
    /// Mapgen joined several vehicles into this one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) wreck: bool,
    /// The last backfire.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::present"
    )]
    pub(super) noise: Option<super::noise::Backfire>,
    /// Lock, car alarm and start/disarm roll counter.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::present"
    )]
    pub(super) ignition: Option<super::ignition::Ignition>,
    /// The vehicle rolls and nobody drives it.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::present"
    )]
    pub(super) coast: Option<super::seats::Coast>,
    /// Parking brake hold (`#247`, BN `brake_hold`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) brake_hold: bool,
    /// BN remembers the vehicle as a whole, even while it moves.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) tracking_on: bool,
    /// Cruise control, autopilot and remote control.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::present"
    )]
    pub(super) autopilot: Option<super::autopilot::Autopilot>,
    /// Stored on another vehicle's `BIKE_RACK_VEH` parts.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::present"
    )]
    pub(super) racked: Option<super::rack::RackMount>,
    /// The move at which a summoned vehicle disappears. Zero once it has.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::present"
    )]
    pub(super) summoned: Option<u64>,
    /// Zones that go with this vehicle.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) vehicle_zones: Vec<super::links::VehicleZone>,
    /// Destination-directed autodrive state.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::present"
    )]
    pub(super) autodrive: Option<super::autodrive::Autodrive>,
    /// The place among the decks of a vehicle that has several.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::present"
    )]
    pub(super) deck: Option<super::decks::Deck>,
    #[cfg(test)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    drill: Option<tests::Drill>,
}

/// State of one mounted part, by the same rules.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PartSystems {
    /// This part holds one end of a tow line.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) tow_hook: bool,
    /// A switched-on vehicle heater, cooler or camera (`veh-comfort`).
    /// Curtains reuse `open` from `veh-access-doors`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) comfort_on: bool,
    /// The gun of a turret that was used, and its chosen liquid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) turret: Option<super::turrets::TurretState>,
    /// The cargo item id holding a creature captured in this part.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::present"
    )]
    pub(super) animal: Option<u64>,
    /// A door or curtain that stands open. Closed parts are left out.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    open: bool,
    /// A door lock that is engaged. Unlocked parts are left out.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    locked: bool,
    /// This loudspeaker plays.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::present"
    )]
    pub(super) noise: Option<super::noise::Playing>,
    /// A lamp that shines by itself, whatever the light switch of the vehicle
    /// says.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::present"
    )]
    pub(super) lit: Option<super::lamps::Current>,
    /// The direction of a lamp against that of the vehicle, in degrees
    /// clockwise. Lamps that shine ahead leave it out.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::present"
    )]
    pub(in crate::world) aim: Option<u16>,
    /// Stains, in BN units.
    #[serde(default, skip_serializing_if = "unstained")]
    pub(in crate::world) blood: u32,
    /// An alternate appearance of this part. Its physical definition never changes.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::present"
    )]
    pub(super) shape: Option<String>,
    /// What somebody wrote on this mount.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::present"
    )]
    pub(in crate::world) label: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "super::generators::Generator::is_empty"
    )]
    pub(super) generator: super::generators::Generator,
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub(in crate::world) faults: std::collections::BTreeSet<String>,
    /// The resident assigned to this seat.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::present"
    )]
    pub(super) crew: Option<u32>,
    /// `spawn_index` of the tame animal hitched to this harness part.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::present"
    )]
    pub(super) harness: Option<usize>,
    /// Enabled farming or street-sweeping attachment (`TRANSFORM_TERRAIN`,
    /// `PLANTER`, `REAPER`, `SCOOP`). Disabled parts are omitted.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) farming: bool,
    /// Player switched this individual engine off (`#247`, BN `part.enabled = false`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) engine_off: bool,
    #[cfg(test)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    drill: Option<u16>,
}

impl Vehicle {
    /// Test the switches and possible generators in one pass. Recheck on each
    /// tick so a repair, a blackout or a changed mount needs no cache invalidation.
    pub(super) fn needs_power_tick(&self, data: &VehicleCatalog) -> bool {
        use crate::catalog::flags::PartFlags;
        #[cfg(test)]
        if self.systems.drill.is_some() {
            return true;
        }
        self.engine_on
            || self.lights_on
            || !self.cooling_parts.is_empty()
            || self.systems.autopilot.is_some()
            || self.parts.iter().any(|p| {
                let switches = &p.systems;
                switches.noise.is_some()
                    || switches.lit.is_some()
                    || switches.comfort_on
                    || switches.farming
                    || switches.generator.on
                    || data
                        .part_def(p)
                        .flag_bits
                        .has(PartFlags::SOLAR_PANEL | PartFlags::PASSIVE_POWER)
            })
    }
}

impl VehicleSystems {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

impl PartSystems {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Whether this door or curtain stands open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Whether this door's lock is engaged.
    pub fn is_locked(&self) -> bool {
        self.locked
    }

    /// How bloody this part is.
    pub fn blood(&self) -> u32 {
        self.blood
    }

    /// The text written on the mount, if this part holds it.
    pub fn label(&self) -> Option<&str> {
        self.label.as_deref()
    }

    pub(in crate::world) fn set_open(&mut self, open: bool) {
        self.open = open;
    }

    pub(in crate::world) fn set_locked(&mut self, locked: bool) {
        self.locked = locked;
    }
}

fn unstained(blood: &u32) -> bool {
    *blood == 0
}

/// One row of the table. The defaults in [`System::NONE`] do nothing.
pub(super) struct System {
    /// The same as its fields in [`VehicleSystems`] and [`PartSystems`].
    pub name: &'static str,
    /// The first wave whose games have this system. Never zero.
    pub wave: u16,
    /// BN fields of parts, models and mounts that it takes from `extra`. The
    /// rules fingerprint of a game with this system covers them.
    pub reads: &'static [&'static str],
    /// Runs for every vehicle of a loaded save, with or without state. Only a
    /// system that keeps no state can do without.
    pub check: Option<fn(&Case<'_, '_>) -> Result<()>>,
    /// Before the first turn or square of a drive.
    pub depart: fn(&mut World<'_>, &mut Vehicle, &mut Ride<'_>) -> Result<()>,
    /// After each accepted piece of it, with the vehicle in its new pose.
    pub step: fn(&mut World<'_>, &mut Vehicle, &mut Ride<'_>, Step) -> Result<()>,
    /// At its end, after the engine is paid and a crash has done its damage.
    pub arrive: fn(&mut World<'_>, &mut Vehicle, &mut Ride<'_>) -> Result<()>,
    /// Time has passed since the given moment. Called after every action for
    /// each vehicle that is not folded, on every floor.
    pub pass: fn(&mut World<'_>, u32, u64),
    /// Watts drawn right now.
    pub load: fn(&Vehicle, &VehicleCatalog) -> u64,
    /// Watts given at a second of the game, or `None` without any source. It
    /// is asked once for each minute, always at its first second, so a long
    /// wait gives the same as many short ones. The world has no vehicles
    /// meanwhile: ask only its maps, weather and clock.
    pub supply: fn(&World<'_>, &Vehicle, &VehicleCatalog, u64) -> Option<u64>,
    /// The power is gone. Switch off all that draws.
    pub dark: fn(&mut Vehicle),
    /// Whether this vehicle can drive onto a square, or be set down there, on
    /// the given map. The first row with an answer decides, else only dry
    /// ground carries it. The answer may depend on parts and load.
    pub ground: fn(&World<'_>, &Vehicle, &Map<'_>, Point) -> Option<Ground>,
    /// Squares beside dry ground where some vehicle can come to lie. `ground`
    /// can open only these. A save may have any vehicle there, because a boat
    /// can lose its hull or take on too much load on the lake. So the vehicle
    /// is no argument: a row that wants more of it asks in `check`.
    pub rest: fn(&Map<'_>, Point) -> bool,
    /// A part broke. The vehicle is back in the world, already without it,
    /// and still in its place, even if `ground` would no longer let it in.
    pub broken: fn(&mut World<'_>, &BrokenPart),
    /// Why part `usize` cannot be taken off, for example because it is full.
    pub detach: fn(&Vehicle, usize) -> Result<()>,
}

/// Parking brake toggle (`#247`, BN `vehicle::brake_hold`).
const BRAKE_HOLD: System = System {
    name: "brake_hold",
    wave: gates::VEH_BRAKE_HOLD,
    check: Some(|_| Ok(())),
    ..System::NONE
};

/// Only mapgen sets the flag, on the vehicle that absorbed others.
const WRECK: System = System {
    name: "wreck",
    wave: crate::world::gates::W_MAPGEN_VEHICLES,
    check: Some(|case| {
        ensure!(
            !case.vehicle.systems.wreck || case.vehicle.prototype != "none",
            "an assembled vehicle is no wreck"
        );
        Ok(())
    }),
    ..System::NONE
};

/// What the hooks of a drive share. During a drive the world still has the
/// vehicle where it set off: `settle_drive` puts the moving copy in place
/// before a question about what stands where. A hook hits the moving copy at
/// once with `strike_part`; blows by `damage_vehicle_part` land after the
/// drive. A drive whose hook breaks the engine or the driver's seat fails as a
/// whole.
#[cfg_attr(not(test), allow(dead_code))] // Until the first system.
pub(super) struct Ride<'a> {
    pub data: &'a VehicleCatalog,
    pub report: &'a mut VehicleReport,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Step {
    /// One turn by 45 degrees on the spot.
    Turn,
    Square,
    /// Onto another map, where the vehicle and its crew already are.
    Crossing,
}

#[cfg_attr(not(test), allow(dead_code))] // Until the first system.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Ground {
    Barred,
    /// With a move cost. Dry road has two.
    Open(u16),
}

/// One vehicle of a save that is being loaded.
#[cfg_attr(not(test), allow(dead_code))] // Until the first system.
pub(super) struct Case<'a, 'd> {
    /// The loaded floors, monsters and items, but the starting vehicles.
    pub world: &'a World<'d>,
    pub saved: &'a State,
    pub vehicle: &'a Vehicle,
    pub data: &'a VehicleCatalog,
}

impl System {
    pub const NONE: Self = Self {
        name: "",
        wave: 0,
        reads: &[],
        check: None,
        depart: |_, _, _| Ok(()),
        step: |_, _, _, _| Ok(()),
        arrive: |_, _, _| Ok(()),
        pass: |_, _, _| {},
        load: |_, _| 0,
        supply: |_, _, _, _| None,
        dark: |_| {},
        ground: |_, _, _, _| None,
        rest: |_, _| false,
        broken: |_, _| {},
        detach: |_, _| Ok(()),
    };
}

/// The rows that one game has. A copy, so that a hook can change the world.
#[derive(Clone, Copy)]
pub(super) struct Systems(Option<Wave>);

impl Systems {
    pub fn of(wave: Option<Wave>) -> Self {
        Self(wave)
    }

    fn rows(self) -> impl Iterator<Item = &'static System> {
        SYSTEMS
            .iter()
            .filter(move |row| self.0.is_some_and(|wave| wave.reaches(row.wave)))
    }

    pub fn is_empty(self) -> bool {
        self.rows().next().is_none()
    }

    pub fn reads(self) -> Vec<&'static str> {
        self.rows().flat_map(|row| row.reads).copied().collect()
    }

    pub fn depart(self, world: &mut World<'_>, v: &mut Vehicle, ride: &mut Ride<'_>) -> Result<()> {
        self.rows().try_for_each(|row| (row.depart)(world, v, ride))
    }

    pub fn step(
        self,
        world: &mut World<'_>,
        v: &mut Vehicle,
        ride: &mut Ride<'_>,
        step: Step,
    ) -> Result<()> {
        self.rows()
            .try_for_each(|row| (row.step)(world, v, ride, step))
    }

    pub fn arrive(self, world: &mut World<'_>, v: &mut Vehicle, ride: &mut Ride<'_>) -> Result<()> {
        self.rows().try_for_each(|row| (row.arrive)(world, v, ride))
    }

    pub fn load(self, v: &Vehicle, data: &VehicleCatalog) -> u64 {
        self.rows()
            .fold(0, |sum: u64, row| sum.saturating_add((row.load)(v, data)))
    }

    pub fn supply(
        self,
        world: &World<'_>,
        v: &Vehicle,
        data: &VehicleCatalog,
        second: u64,
    ) -> Option<u64> {
        self.rows()
            .filter_map(|row| (row.supply)(world, v, data, second))
            .reduce(u64::saturating_add)
    }

    pub fn dark(self, v: &mut Vehicle) {
        self.rows().for_each(|row| (row.dark)(v));
    }

    pub fn broken(self, world: &mut World<'_>, part: &BrokenPart) {
        self.rows().for_each(|row| (row.broken)(world, part));
    }

    pub fn detach(self, v: &Vehicle, part: usize) -> Result<()> {
        self.rows().try_for_each(|row| (row.detach)(v, part))
    }
}

/// The row that answers for a field of the saved state. Without one, nobody
/// would check that state, so it cannot be loaded.
fn keeper(field: &str) -> Result<&'static System> {
    SYSTEMS
        .iter()
        .find(|row| row.name == field && row.wave > 0 && row.check.is_some())
        .with_context(|| format!("vehicle state {field} has no row with a wave and a check"))
}

impl Case<'_, '_> {
    pub fn check(&self) -> Result<()> {
        let parts = self.vehicle.parts.iter().map(|p| &p.systems);
        let mut kept = parts
            .filter(|state| !state.is_empty())
            .map(serde_json::to_value)
            .collect::<Result<Vec<_>, _>>()?;
        if !self.vehicle.systems.is_empty() {
            kept.push(serde_json::to_value(&self.vehicle.systems)?);
        }
        for name in kept
            .iter()
            .flat_map(|state| state.as_object().expect("a struct").keys())
        {
            let wave = keeper(name)?.wave;
            ensure!(
                self.world.in_wave(wave),
                "vehicle state {name} needs the rules of wave {wave}"
            );
        }
        self.world
            .systems()
            .rows()
            .filter_map(|row| row.check)
            .try_for_each(|check| check(self))
    }
}

impl World<'_> {
    pub(super) fn systems(&self) -> Systems {
        Systems::of(self.wave)
    }

    /// The move cost of a square for a vehicle, or `None` if it cannot drive
    /// there. Who stands on the square is another question.
    pub(super) fn rolling_cost(&self, v: &Vehicle, map: &Map<'_>, at: Point) -> Option<u16> {
        let answer = self
            .systems()
            .rows()
            .find_map(|row| (row.ground)(self, v, map, at));
        match answer {
            Some(Ground::Open(cost)) => self.can_lie(map, at).then_some(cost),
            Some(Ground::Barred) => None,
            None => map.standing_cost(at).filter(|_| super::road(map, at)),
        }
    }

    /// Whether a vehicle of this game can be on a square at all. This holds
    /// wherever one can drive or be set down, whatever happens to it there.
    pub(super) fn can_lie(&self, map: &Map<'_>, at: Point) -> bool {
        super::road(map, at) || self.systems().rows().any(|row| (row.rest)(map, at))
    }

    /// Let each system use the time since `start`.
    pub(super) fn pass_vehicle_systems(&mut self, start: u64) {
        let systems = self.systems();
        if systems.is_empty() {
            return;
        }
        let count = self.fleet.as_ref().map_or(0, |f| f.state.vehicles.len());
        for id in 1..=count as u32 {
            for row in systems.rows() {
                if self.vehicle(id).is_some_and(|v| v.folded_item.is_none()) {
                    (row.pass)(self, id, start);
                }
            }
        }
    }
}

#[cfg(test)]
pub(super) mod tests;
