//! Optional grid vehicles. Parts retain BN mount coordinates while the vehicle
//! rotates. All state, including parked vehicles, belongs to the campaign.
mod access;
pub use access::{
    DoorRefusal, MotorAction, MotorDoor, MotorRefusal, MotorReport, DOOR_MOTOR_COST_J,
};
pub(super) use access::{Walker, CLOSE_MOVES, OPEN_MOVES};
mod animals;
mod assembly;
mod autodrive;
pub use autodrive::{AutodriveAction, AutodriveStop, AUTODRIVE_MAX_NODES};
mod autopilot;
mod beacons;
pub use autopilot::AutopilotMode;
pub(in crate::world) use beacons::turns as lamp_turns;
mod boarding;
mod cables;
mod grid;
pub use cables::{CableOption, TowLine, VehicleCable};
pub(in crate::world) use grid::{Banks, Links, Pool, Step, Store};
pub use grid::{GridCable, GridEntry};
mod comfort;
mod damage;
pub use damage::BrokenPart;
pub(in crate::world) use damage::PartShot;
mod data;
mod decks;
mod engines;
pub use decks::{Deck, StairBlock};
pub(in crate::world) use decks::{Drive, Rider, Waiting};
pub use engines::VehicleEngine;
mod dismiss;
mod drive;
pub use drive::DriveRefusal;
mod farming;
mod faults;
mod fittings;
mod flight;
pub(in crate::world) use flight::AIR_SPEEDS;
pub use flight::{Blocker, ClimbRefusal, FlightReport, Plunge};
mod foldables;
pub(crate) use foldables::UnfoldVehicle;
mod generators;
pub use generators::{PowerSources, Reactor};
mod harness;
mod hazards;
mod ignition;
pub use ignition::{Ignition, IgnitionReport, Start};
mod jacks;
pub use faults::{engine_fault, EngineFault, ENGINE_FAULTS};
pub use fittings::{Fitting, FittingKind, FittingRefusal};
pub use jacks::Jacking;
mod labels;
mod lamps;
pub(in crate::world) use labels::readable;
pub(in crate::world) use lamps::arrive;
pub use stains::SOAKED;
mod leaks;
pub(crate) use leaks::{load_fuel_explosions, FuelExplosion};
mod links;
mod looks;
pub(in crate::world) use links::Imported as VehicleLinks;
pub use looks::DisplayedPart;
mod loot;
pub(in crate::world) mod mend;
pub use loot::LootEntry;
mod network;
mod noise;
pub use noise::{HornState, Ready, Speaker, SpeakerState};
mod nudge;
mod performance;
pub use performance::VehiclePerformance;
mod place;
mod power;
mod propulsion;
pub use propulsion::{PropulsionMode, WaterMetrics};
mod rack;
mod refrigeration;
pub(in crate::world) use refrigeration::HoldSnapshot;
pub use refrigeration::{CargoHold, Cooling, CoolingUnit};
mod riders;
mod rotation;
pub(crate) use rotation::MountRotation;
mod save;
mod seats;
pub(super) use seats::RiderStep;
pub use seats::{Rolled, SeatRefusal};
mod security;
pub(in crate::world) use security::HOTWIRE;
pub use security::{Disarm, Hit, Security};
mod shove;
pub(in crate::world) use autopilot::BnAutopilot;
pub(in crate::world) use shove::step_offset;
pub use shove::{FailedDrag, Obstacle, ShoveRefusal, VehicleGrab};
mod stains;
mod starting;
mod systems;
pub use systems::{PartSystems, VehicleSystems};
mod tanks;
pub use tanks::TankLiquid;
mod towing;
mod tracking;
mod transfer;
pub use transfer::{FluidPumpDest, FluidPumpOption, TankOption};
mod travel;
mod turrets;
pub(super) use turrets::TurretGun;
pub use turrets::{TurretFault, TurretPost, TurretRef, TurretView};
mod unload;
mod vision;
pub(super) use vision::{Lamp, VehicleSight};
mod work;
pub(crate) use data::RECORDS;
pub use data::{Extra, Mount, PartDefinition, VehicleCatalog, VehiclePrototype};
pub use drive::{VehicleAction, VehicleReport};
pub use work::{VehicleJob, VehicleWork};

use super::World;
use crate::{Calendar, Catalog, Direction, Map, Point};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const FACINGS: [Direction; 8] = [
    Direction::East,
    Direction::SouthEast,
    Direction::South,
    Direction::SouthWest,
    Direction::West,
    Direction::NorthWest,
    Direction::North,
    Direction::NorthEast,
];
const MAX_VEHICLES: usize = 4096;
const MAX_PARTS: usize = 4096;
/// The `folded_item` of a vehicle whose package was destroyed. Item ids
/// start at one.
const NO_PACKAGE: u64 = 0;

/// Non-fuel internal content preserved from a BN vehicle part (`b-vehicle-contents`).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PartContent {
    pub id: String,
    pub charges: u32,
}

/// Transient catalog index for `VehiclePart::part`; ignored by serde and equality.
#[derive(Clone, Copy, Debug, Default)]
pub struct PartCache(pub(crate) Option<u16>);

impl PartialEq for PartCache {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for PartCache {}

/// Read-only overview stats for `e -> Examine vehicle` (`#528`).
#[derive(Clone, Debug, PartialEq)]
pub struct VehicleOverview {
    pub performance: VehiclePerformance,
    /// `(part_id, power_watts, working, fuel_id)`.
    pub engines: Vec<(String, i32, bool, Option<String>)>,
    pub battery_count: usize,
    pub seats_total: usize,
    pub seats_working: usize,
    pub wheels_total: usize,
    pub wheels_working: usize,
    pub mass_kg: f64,
    /// `(part_id, hp, max_hp)` of the lowest-HP-ratio damaged part.
    pub most_damaged: Option<(String, u16, u16)>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct VehiclePart {
    pub part: String,
    #[serde(skip)]
    pub part_id: PartCache,
    pub offset: [i16; 2],
    pub hp: u16,
    pub fuel: Option<String>,
    pub charges: u32,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub liquid: Option<TankLiquid>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contents: Vec<PartContent>,
    #[serde(default, skip_serializing_if = "PartSystems::is_empty")]
    pub systems: PartSystems,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct VehicleIdentity {
    pub name: Option<String>,
    pub owner: Option<String>,
    pub old_owner: Option<String>,
    pub theft_time: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Vehicle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<VehicleIdentity>,
    pub id: u32,
    pub prototype: String,
    pub zone: String,
    pub origin: Point,
    pub facing: Direction,
    /// Derived from the campaign wave before resolving any saved mount.
    #[serde(skip)]
    pub(super) rotation: MountRotation,
    /// Signed squares travelled by one driving action.
    pub speed: i8,
    pub engine_on: bool,
    pub lights_on: bool,
    pub parts: Vec<VehiclePart>,
    pub cargo: Vec<u64>,
    /// One physical part per item, in cargo order. Legacy vehicles used a
    /// single shared capacity and omit both fields.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cargo_parts: Vec<usize>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub cooling_parts: BTreeSet<usize>,
    /// Store joules so a 10 watt lamp draws a full kJ after 100 seconds.
    pub battery_j: u64,
    /// A packed chassis keeps its fleet id, but occupies no map squares.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folded_item: Option<u64>,
    /// The `unfold_vehicle` item that a vehicle with other parts than
    /// foldable ones folds back into.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub converts_to: Option<String>,
    #[serde(default, skip_serializing_if = "VehicleSystems::is_empty")]
    pub systems: VehicleSystems,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct State {
    rules: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    assembly: Option<u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    refrigeration: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    compartment_cooling: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cables: Option<cables::Cables>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    tank_liquids: bool,
    vehicles: Vec<Vehicle>,
    boarded: Option<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    passenger_only: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) passengers: BTreeMap<u32, [i16; 2]>,
    /// Currently grabbed vehicle and part index for pushing/pulling by hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) grab: Option<VehicleGrab>,
    populated: BTreeSet<String>,
    /// Unfinished work of the survivor on a vehicle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    job: Option<VehicleJob>,
}

#[derive(Clone, Debug)]
pub(super) struct Fleet {
    data: VehicleCatalog,
    calendar: Calendar,
    /// Rebuilt with the character before the saved fleet is restored.
    starting: Option<starting::StartingVehicle>,
    pub(super) sight: vision::VehicleSight,
    pub(super) state: State,
    /// Only the starting passenger may occupy a non-driving position until exit.
    native_passenger: Option<NativePassenger>,
    breakage: damage::Breakage,
    /// Monsters that ride along while a vehicle moves.
    stowaways: Option<nudge::Stowaways>,
    /// Shoves of monsters in the last action, for the client.
    shoves: Vec<(String, u32)>,
    /// Grid cables that the import placed.
    imported_grid: usize,
    /// See `World::crew_square`. Only set while a drive is under way.
    crew: Option<[i16; 2]>,
    rolled: Option<seats::Rolled>,
    /// Only set while a drive from an upper deck runs.
    helm: Option<decks::helm::Helm>,
    /// The fall of the last action. Not saved.
    plunge: Option<flight::Plunge>,
    /// Incremented whenever a vehicle's cargo list may have changed. Not saved.
    cargo_epoch: u64,
}

#[derive(Clone, Debug)]
struct NativePassenger {
    vehicle: u32,
    position: Point,
    locked: bool,
}

impl VehiclePart {
    /// An empty part with nothing switched on.
    pub(super) fn new(part: impl Into<String>, offset: [i16; 2], hp: u16) -> Self {
        Self {
            part: part.into(),
            part_id: PartCache::default(),
            offset,
            hp,
            fuel: None,
            charges: 0,
            liquid: None,
            contents: Vec::new(),
            systems: PartSystems::default(),
        }
    }

    /// Take every preserved non-fuel content item out once.
    pub fn drain_contents(&mut self) -> Vec<PartContent> {
        std::mem::take(&mut self.contents)
    }
}

impl Vehicle {
    /// A parked chassis without parts, charge or cargo.
    pub(super) fn new(
        id: u32,
        prototype: impl Into<String>,
        zone: impl Into<String>,
        origin: Point,
        facing: Direction,
    ) -> Self {
        Self {
            identity: None,
            rotation: MountRotation::of(Some(crate::Wave::CURRENT)),
            id,
            prototype: prototype.into(),
            zone: zone.into(),
            origin,
            facing,
            speed: 0,
            engine_on: false,
            lights_on: false,
            parts: vec![],
            cargo: vec![],
            cargo_parts: vec![],
            cooling_parts: BTreeSet::new(),
            battery_j: 0,
            folded_item: None,
            converts_to: None,
            systems: VehicleSystems::default(),
        }
    }
    pub fn position(&self, mount: [i16; 2]) -> Option<Point> {
        let (dx, dy) = self.rotation.to_world(mount, self.facing);
        Some(Point {
            x: (i32::from(self.origin.x) + dx).try_into().ok()?,
            y: (i32::from(self.origin.y) + dy).try_into().ok()?,
        })
    }
    /// The mount that lies on a square, the inverse of `position`.
    pub fn mount_at(&self, at: Point) -> Option<[i16; 2]> {
        let d = [
            i32::from(at.x) - i32::from(self.origin.x),
            i32::from(at.y) - i32::from(self.origin.y),
        ];
        self.rotation.to_mount(d, self.facing)
    }
    /// Mapgen put several vehicles into each other. BN calls the result "Wreckage".
    pub fn is_wreck(&self) -> bool {
        self.systems.wreck
    }
    pub fn occupies(&self, at: Point) -> bool {
        self.folded_item.is_none()
            && self.systems.racked.is_none()
            && self
                .parts
                .iter()
                .any(|p| self.position(p.offset) == Some(at))
    }
    pub fn charge(&self) -> u64 {
        self.battery_j / 1000
    }
    pub fn fuel(&self, id: &str) -> u64 {
        self.parts
            .iter()
            .filter(|p| p.hp > 0 && p.fuel.as_deref() == Some(id))
            .map(|p| u64::from(p.charges))
            .sum()
    }
    pub(super) fn sync_part_ids(&mut self, data: &VehicleCatalog) {
        for part in &mut self.parts {
            part.part_id = PartCache(data.part_id(&part.part));
        }
    }
    fn working<'a>(
        &'a self,
        data: &'a VehicleCatalog,
    ) -> impl Iterator<Item = (&'a VehiclePart, &'a PartDefinition)> {
        self.parts
            .iter()
            .filter(|p| p.hp > 0)
            .map(|p| (p, data.part_def(p)))
    }
    /// The working parts with a flag.
    fn flagged<'a>(
        &'a self,
        data: &'a VehicleCatalog,
        flag: &'a str,
    ) -> impl Iterator<Item = &'a VehiclePart> {
        self.working(data)
            .filter(move |(_, d)| d.has_flag(flag))
            .map(|(p, _)| p)
    }
    /// Whether walls of this vehicle close the diagonal step between these two
    /// squares. BN blocks it when the walls sit on neighbouring mounts and one
    /// end of the step belongs to the vehicle. An open door is no wall.
    fn closes(&self, data: &VehicleCatalog, walls: [Point; 2], step: [Point; 2]) -> bool {
        let [Some(a), Some(b)] = walls.map(|p| self.mount_at(p)) else {
            return false;
        };
        a[0].abs_diff(b[0]) + a[1].abs_diff(b[1]) == 1
            && step.iter().any(|&p| self.occupies(p))
            && self.walls(data, a)
            && self.walls(data, b)
    }
    fn seat(&self, data: &VehicleCatalog) -> Option<Point> {
        self.seat_with_animal(data, false)
    }
    pub(super) fn seat_with_animal(&self, data: &VehicleCatalog, animal: bool) -> Option<Point> {
        use crate::catalog::flags::PartFlags;
        let hitched = animal && self.has_harnessed_animal(data);
        let mut boardables = Vec::new();
        let mut controls = BTreeSet::new();
        for (p, d) in self.working(data) {
            if d.flag_bits.has(PartFlags::BOARDABLE) {
                boardables.push(p.offset);
            }
            if d.flag_bits.has(PartFlags::CONTROLS) || hitched && d.flags.contains("CONTROL_ANIMAL")
            {
                controls.insert(p.offset);
            }
        }
        boardables
            .into_iter()
            .find(|off| controls.contains(off))
            .and_then(|off| self.position(off))
    }
    fn storage(&self, data: &VehicleCatalog) -> u64 {
        use crate::catalog::flags::PartFlags;
        // A damaged cargo compartment can still be unloaded.
        self.parts
            .iter()
            .map(|p| data.part_def(p))
            .filter(|d| d.flag_bits.has(PartFlags::CARGO))
            .fold(0_u64, |n, d| n.saturating_add(d.size_ml))
    }
}
/// Dry ground with a floor, for whoever cannot float. A driving vehicle asks
/// `World::rolling_cost`, where a system can answer first.
pub(in crate::world) fn road(map: &Map<'_>, p: Point) -> bool {
    map.standing_cost(p).is_some()
        && map
            .at(p)
            .is_some_and(|c| !c.terrain.has_flag("DEEP_WATER") && !c.terrain.has_flag("NO_FLOOR"))
}
/// A vehicle cannot drive on deep water, but BN can leave a boat there.
fn afloat(map: &Map<'_>, p: Point) -> bool {
    map.resident(p)
        .is_some_and(|c| c.terrain.has_flag("DEEP_WATER"))
}

impl World<'_> {
    pub(super) fn clear_rolled(&mut self) {
        if let Some(fleet) = &mut self.fleet {
            fleet.rolled = None;
            fleet.plunge = None;
        }
    }

    pub fn enable_vehicles(&mut self, data: &VehicleCatalog, calendar: Calendar) -> Result<()> {
        ensure!(
            self.fleet.is_none() && self.elapsed_moves == 0 && self.hp > 0,
            "vehicles need a live new world"
        );
        let data = data.of_wave(self.wave);
        let mut hash = crate::fingerprint::Fingerprint::new();
        hash.record(&(data.0.hash, calendar))?;
        let items = self.map.catalog();
        for part in data.parts().values() {
            if let Some(item) = items.item_definition(&part.item) {
                hash.record(&(&part.item, item.battery, item.container))?;
            }
        }
        if self.in_wave(crate::world::gates::W_MAPGEN_VEHICLES) {
            // Mapgen breaks an engine outright unless its item can get a fault. Only the
            // engines that can are recorded, so data without faults keeps its number.
            for part in data.parts().values() {
                if part.has_flag("ENGINE")
                    && items
                        .item_definition(&part.item)
                        .is_some_and(|i| !i.faults.is_empty())
                {
                    hash.record(&("faults", &part.item))?;
                }
            }
            // The start valley is made anew, with the walls that these rates let break.
            for name in ["VEHICLE_SPAWNRATE", "VEHICLE_DAMAGE"] {
                let rate = crate::mapgen::spawn_rates::vehicle_rate(items, name);
                if rate != 1.0 {
                    hash.record(&(name, rate.to_bits()))?;
                }
            }
        }
        let mut reads = self.systems().reads();
        // Shots read the stab and heat resistance and find rotors.
        if self.in_wave(crate::world::gates::COMBAT_COVER_DAMAGE) {
            reads.extend(["damage_reduction", "rotor_diameter"]);
        }
        if self.in_wave(super::gates::VEH_BEDDING) {
            for (id, part) in data.parts() {
                ensure!(part.bedding.is_some(), "invalid vehicle bedding for {id}");
            }
            reads.extend(data::BEDDING);
        }
        if !reads.is_empty() {
            data.record_extra(&mut hash, &reads)?;
        }
        self.fleet = Some(Fleet {
            imported_grid: 0,
            starting: None,
            crew: None,
            rolled: None,
            helm: None,
            plunge: None,
            cargo_epoch: 0,
            data: data.clone(),
            calendar,
            sight: Default::default(),
            native_passenger: None,
            breakage: Default::default(),
            stowaways: None,
            shoves: Vec::new(),
            state: State {
                rules: hash.finish(),
                ..State::default()
            },
        });
        Ok(())
    }
    pub fn vehicles_enabled(&self) -> bool {
        self.fleet.is_some()
    }
    pub fn vehicles(&self) -> impl Iterator<Item = &Vehicle> {
        self.fleet
            .iter()
            .flat_map(|f| &f.state.vehicles)
            .filter(|v| v.folded_item.is_none() && v.systems.racked.is_none())
    }
    pub fn vehicle(&self, id: u32) -> Option<&Vehicle> {
        self.fleet
            .as_ref()?
            .state
            .vehicles
            .get(id.checked_sub(1)? as usize)
    }
    pub(in crate::world) fn cargo_epoch(&self) -> u64 {
        self.fleet.as_ref().map_or(0, |f| f.cargo_epoch)
    }

    pub(in crate::world) fn vehicle_mut(&mut self, id: u32) -> &mut Vehicle {
        let fleet = self.fleet.as_mut().expect("enabled");
        fleet.cargo_epoch = fleet.cargo_epoch.wrapping_add(1);
        &mut fleet.state.vehicles[id as usize - 1]
    }
    pub(in crate::world) fn occupied_mounts(&self) -> impl Iterator<Item = Point> + '_ {
        self.vehicles()
            .filter(|v| v.zone == self.active_zone())
            .flat_map(|v| v.parts.iter().filter_map(move |p| v.position(p.offset)))
    }
    /// BN map::move_cost_internal gives only unobstructed vehicle aisles a cost of two.
    pub(super) fn vehicle_aisle(&self, v: &Vehicle, p: Point) -> bool {
        let data = &self.fleet.as_ref().expect("active vehicle").data;
        v.mount_at(p)
            .is_some_and(|offset| v.tread(data, offset) == Some(2))
    }
    /// The item of a part that the vehicle rules of this game have.
    pub(in crate::world) fn vehicle_part_item(&self, id: &str) -> Option<&str> {
        let part = self.fleet.as_ref()?.data.parts().get(id)?;
        Some(&part.item)
    }

    pub(in crate::world) fn vehicle_part_has_flag(&self, id: &str, flag: &str) -> bool {
        self.fleet
            .as_ref()
            .and_then(|f| f.data.parts().get(id))
            .is_some_and(|part| part.has_flag(flag))
    }

    /// The walls of one vehicle close the step, see [`Vehicle::closes`].
    pub(super) fn vehicle_closes(&self, walls: [Point; 2], step: [Point; 2]) -> bool {
        let Some(fleet) = &self.fleet else {
            return false;
        };
        if !fleet.sight.has_overlap {
            let (Some(ta), Some(tb)) =
                (fleet.sight.tile_at(walls[0]), fleet.sight.tile_at(walls[1]))
            else {
                return false;
            };
            if ta.vehicle_id != tb.vehicle_id {
                return false;
            }
            let (a, b) = (ta.mount, tb.mount);
            return a[0].abs_diff(b[0]) + a[1].abs_diff(b[1]) == 1
                && (ta.mask & vision::TILE_SLANT_WALL != 0)
                && (tb.mask & vision::TILE_SLANT_WALL != 0)
                && step.iter().any(|&p| {
                    fleet
                        .sight
                        .tile_at(p)
                        .is_some_and(|t| t.vehicle_id == ta.vehicle_id)
                });
        }
        self.vehicle_at(walls[0])
            .is_some_and(|vehicle| vehicle.closes(&fleet.data, walls, step))
    }
    /// A closed door or another part that blocks. An open door does not.
    pub(super) fn vehicle_obstacle(&self, p: Point) -> bool {
        self.fleet.as_ref().is_some_and(|f| {
            f.sight
                .tile_at(p)
                .is_some_and(|t| t.mask & vision::TILE_BARRIER != 0)
        })
    }
    /// Check vehicle barriers on either the active map or a parked neighbor zone.
    pub(in crate::world) fn vehicle_obstacle_in(&self, zone: &str, p: Point) -> bool {
        if zone == self.active_zone() {
            return self.vehicle_obstacle(p);
        }
        let Some(fleet) = &self.fleet else {
            return false;
        };
        self.vehicles().any(|v| {
            v.zone == zone
                && v.mount_at(p)
                    .is_some_and(|mount| v.barrier(&fleet.data, mount).is_some())
        })
    }
    /// Check diagonal vehicle-wall closure on either the active map or a parked neighbor zone.
    pub(in crate::world) fn vehicle_closes_in(
        &self,
        zone: &str,
        walls: [Point; 2],
        step: [Point; 2],
    ) -> bool {
        if zone == self.active_zone() {
            return self.vehicle_closes(walls, step);
        }
        self.fleet.as_ref().is_some_and(|f| {
            self.vehicles()
                .any(|v| v.zone == zone && v.closes(&f.data, walls, step))
        })
    }
    pub(super) fn vehicle_mount_flag(&self, p: Point, flag: &str) -> bool {
        if flag == "BOARDABLE" {
            return self.fleet.as_ref().is_some_and(|f| {
                f.sight
                    .tile_at(p)
                    .is_some_and(|t| t.mask & vision::TILE_BOARDABLE != 0)
            });
        }
        self.vehicle_at(p).is_some_and(|vehicle| {
            let data = &self.fleet.as_ref().expect("active vehicle").data;
            vehicle
                .flagged(data, flag)
                .any(|part| vehicle.position(part.offset) == Some(p))
        })
    }

    /// Whether the vehicle on this square has a working part with the flag
    /// anywhere.
    pub(super) fn vehicle_flag(&self, p: Point, flag: &str) -> bool {
        self.vehicle_at(p).is_some_and(|vehicle| {
            let data = &self.fleet.as_ref().expect("active vehicle").data;
            vehicle.working(data).any(|(_, def)| def.has_flag(flag))
        })
    }

    #[cfg(test)]
    pub(in crate::world) fn set_vehicle_speed_for_test(&mut self, speed: i8) {
        if let Some(v) = self
            .fleet
            .as_mut()
            .and_then(|f| f.state.vehicles.first_mut())
        {
            v.speed = speed;
        }
    }

    #[cfg(test)]
    pub(in crate::world) fn clear_vehicles_for_test(&mut self) {
        if let Some(f) = self.fleet.as_mut() {
            f.state.vehicles.clear();
        }
    }

    pub fn vehicle_at(&self, p: Point) -> Option<&Vehicle> {
        let id = self.fleet.as_ref()?.sight.tile_at(p)?.vehicle_id;
        self.vehicle(id)
    }
    #[cfg(test)]
    pub(in crate::world) fn set_vehicle_speed(&mut self, id: u32, speed: i8) {
        if let Some(fleet) = &mut self.fleet {
            if let Some(v) = fleet.state.vehicles.iter_mut().find(|v| v.id == id) {
                v.speed = speed;
            }
        }
    }
    pub(in crate::world) fn is_vehicle_controls(&self, v: &Vehicle, part_idx: usize) -> bool {
        let Some(fleet) = &self.fleet else {
            return false;
        };
        let hitched = self.in_wave(crate::world::gates::VEH_ANIMAL_ENGINE)
            && v.has_harnessed_animal(&fleet.data);
        v.parts.get(part_idx).is_some_and(|p| {
            p.hp > 0
                && fleet.data.parts().get(&p.part).is_some_and(|def| {
                    def.has_flag("CONTROLS") || hitched && def.has_flag("CONTROL_ANIMAL")
                })
        })
    }
    pub(super) fn vehicle_in_zone(&self, zone: &str, p: Point) -> Option<&Vehicle> {
        if zone == self.active_zone() {
            return self.vehicle_at(p);
        }
        self.vehicles().find(|v| v.zone == zone && v.occupies(p))
    }
    pub(in crate::world) fn vehicle_in_zone_has_flag(
        &self,
        zone: &str,
        p: Point,
        flag: &str,
    ) -> bool {
        let Some(fleet) = &self.fleet else {
            return false;
        };
        let Some(vehicle) = self.vehicle_in_zone(zone, p) else {
            return false;
        };
        vehicle
            .flagged(&fleet.data, flag)
            .any(|part| vehicle.position(part.offset) == Some(p))
    }
    /// BN allows an avatar to sit in a vehicle without taking the controls.
    pub fn passenger_only(&self) -> bool {
        self.fleet.as_ref().is_some_and(|f| f.state.passenger_only)
    }
    pub fn boarded_vehicle(&self) -> Option<&Vehicle> {
        self.vehicle(self.fleet.as_ref()?.state.boarded?)
    }
    /// Display name of a vehicle prototype from BN data.
    pub fn vehicle_prototype_name(&self, prototype: &str) -> Option<&str> {
        self.fleet
            .as_ref()?
            .data
            .prototypes()
            .get(prototype)
            .map(|p| p.name.as_str())
            .filter(|s| !s.is_empty())
    }
    /// Display name and optional gettext context of a vehicle part (falling
    /// back to its underlying item definition, matching BN `vpart_info::name`).
    pub fn vehicle_part_name(&self, part_id: &str) -> Option<(&str, Option<&str>)> {
        let def = self.fleet.as_ref()?.data.parts().get(part_id)?;
        if let Some(named) = def.display_name() {
            return Some(named);
        }
        let item = self.map.catalog().item_definition(&def.item)?;
        Some((item.name.as_str(), item.name_context.as_deref()))
    }
    /// Display description of a vehicle part (falling back to its underlying item).
    pub fn vehicle_part_description(&self, part_id: &str) -> Option<&str> {
        let def = self.fleet.as_ref()?.data.parts().get(part_id)?;
        if let Some(desc) = def.description() {
            return Some(desc);
        }
        self.map
            .catalog()
            .description(crate::Described::Item, &def.item)
            .filter(|s| !s.is_empty())
    }
    /// Read-only overview stats for the vehicle examine screen (`#528`).
    pub fn vehicle_overview(&self, id: u32) -> Option<VehicleOverview> {
        let fleet = self.fleet.as_ref()?;
        let data = &fleet.data;
        let v = self.vehicle(id)?;
        let mut engines = Vec::new();
        let mut battery_count = 0usize;
        let mut seats_total = 0usize;
        let mut seats_working = 0usize;
        let mut wheels_total = 0usize;
        let mut wheels_working = 0usize;
        let mut most_damaged: Option<(String, u16, u16, f64)> = None;
        let items = self.map.catalog();
        for deck in fleet.state.decks(v.base()) {
            for p in &deck.parts {
                let def = data.part_def(p);
                let max_hp = def.durability;
                let working = p.hp > 0;
                if def.has_flag("ENGINE") {
                    let fuel = p.fuel.clone().or_else(|| def.fuels.first().cloned());
                    engines.push((p.part.clone(), def.power, working, fuel));
                }
                if working
                    && items
                        .item_definition(&def.item)
                        .is_some_and(|it| it.battery.is_some())
                {
                    battery_count += 1;
                }
                if def.has_flag("SEAT") {
                    seats_total += 1;
                    if working {
                        seats_working += 1;
                    }
                }
                if def.has_flag("WHEEL") {
                    wheels_total += 1;
                    if working {
                        wheels_working += 1;
                    }
                }
                if max_hp > 0 && p.hp < max_hp {
                    let ratio = f64::from(p.hp) / f64::from(max_hp);
                    if most_damaged
                        .as_ref()
                        .map_or(true, |&(_, _, _, best)| ratio < best)
                    {
                        most_damaged = Some((p.part.clone(), p.hp, max_hp, ratio));
                    }
                }
            }
        }
        let base = self.lead_deck(v);
        let mass_kg = self.propulsion_mass_kg(base, data);
        Some(VehicleOverview {
            performance: self.vehicle_performance(base, data, mass_kg),
            engines,
            battery_count,
            seats_total,
            seats_working,
            wheels_total,
            wheels_working,
            mass_kg,
            most_damaged: most_damaged.map(|(part, hp, max_hp, _)| (part, hp, max_hp)),
        })
    }
    pub fn vehicle_capacity(&self, id: u32) -> Option<u64> {
        let v = self.whole(self.vehicle(id)?);
        Some(v.capacity(&self.fleet.as_ref()?.data, self.map.catalog()) / 1000)
    }
    /// What the batteries of all decks hold, in kJ.
    pub fn vehicle_charge(&self, id: u32) -> u64 {
        self.vehicle(id).map_or(0, |v| self.whole(v).charge())
    }
    /// Whether every engine across all decks is muscle-powered with no battery
    /// capacity or fuel tanks (`#513`).
    pub fn vehicle_is_pedal_only(&self, id: u32) -> bool {
        let Some(fleet) = self.fleet.as_ref() else {
            return false;
        };
        let Some(v) = self.vehicle(id) else {
            return false;
        };
        let data = &fleet.data;
        let mut saw_engine = false;
        for deck in fleet.state.decks(v.base()) {
            for p in &deck.parts {
                if p.fuel.is_some() {
                    return false;
                }
                let def = data.part_def(p);
                if def.has_flag("ENGINE") {
                    if !def.has_flag("MUSCLE_LEGS") && !def.has_flag("MUSCLE_ARMS") {
                        return false;
                    }
                    saw_engine = true;
                }
            }
        }
        saw_engine && self.vehicle_capacity(id).unwrap_or_default() == 0
    }
    pub fn vehicle_storage(&self, id: u32) -> Option<(u64, u64)> {
        let v = self.vehicle(id)?;
        Some((self.cargo_volume(v)?, v.storage(&self.fleet.as_ref()?.data)))
    }
    fn cargo_volume(&self, v: &Vehicle) -> Option<u64> {
        v.cargo
            .iter()
            .try_fold(0u64, |n, &id| n.checked_add(self.cargo_size(id)?))
    }
    fn nearby(&self, v: &Vehicle) -> bool {
        v.folded_item.is_none()
            && v.zone == self.active_zone()
            && v.parts
                .iter()
                .filter_map(|p| v.position(p.offset))
                .any(|p| p.x.abs_diff(self.player.x) <= 1 && p.y.abs_diff(self.player.y) <= 1)
    }
    fn vacant(&self, at: Point) -> bool {
        road(&self.map, at) && self.unoccupied(at)
    }
    /// Whether a mount of `v` can be set down on a square: on dry ground, also
    /// a boat, and elsewhere only what can drive there.
    fn has_room(&self, v: &Vehicle, at: Point) -> bool {
        self.vacant(at) || self.unoccupied(at) && self.rolling_cost(v, &self.map, at).is_some()
    }
    /// The same for a vehicle that unfolds. BN puts it under the survivor.
    fn unfolding_room(&self, v: &Vehicle, at: Point) -> bool {
        let under = v.origin == self.player
            && at == self.player
            && self.in_wave(super::gates::VEH_ACCESS_SEATS)
            && self.vehicle_at(at).is_none()
            && (road(&self.map, at) || self.rolling_cost(v, &self.map, at).is_some());
        under || self.has_room(v, at)
    }
    fn unoccupied(&self, at: Point) -> bool {
        self.player != at
            && self.npc_at(at).is_none()
            && !self.zombies.iter().any(|z| z.position == at)
            && self.vehicle_at(at).is_none()
    }

    pub fn spawn_vehicle(
        &mut self,
        prototype: &str,
        origin: Point,
        facing: Direction,
        fuel_pct: u8,
    ) -> Result<u32> {
        let id = self.set_down_vehicle(prototype, (origin, facing), fuel_pct, Self::has_room)?;
        let finish = decks::Finish::Worn {
            fuel: fuel_pct,
            wear: 100,
        };
        self.raise_decks(id, finish)?;
        Ok(id)
    }

    /// Number of vehicle records required to spawn `prototype`, including upper decks.
    pub(in crate::world) fn debug_vehicle_slot_count(&self, prototype: &str) -> Result<usize> {
        let fleet = self.fleet.as_ref().context("vehicles disabled")?;
        let proto = fleet
            .data
            .prototypes()
            .get(prototype)
            .with_context(|| format!("unknown vehicle prototype {prototype}"))?;
        let decks = if self.in_wave(crate::gates::VEH_DECKS) {
            proto.decks.len()
        } else {
            0
        };
        Ok(1 + decks)
    }

    /// Spawn a vehicle or multi-deck ship for debug testing near the survivor
    /// with full fuel/battery, upper decks raised, and water-hull placement.
    pub(in crate::world) fn spawn_debug_vehicle(
        &mut self,
        prototype: &str,
        facing: Direction,
    ) -> Result<(u32, Vec<u32>)> {
        let fleet = self.fleet.as_ref().context("vehicles disabled")?;
        let allow_water = fleet.data.prototypes().get(prototype).is_some_and(|proto| {
            proto.parts.iter().any(|m| {
                fleet
                    .data
                    .parts()
                    .get(&m.part)
                    .is_some_and(|d| d.has_flag("FLOATS"))
            })
        });
        let player = self.player;
        let room_fn: fn(&Self, &Vehicle, Point) -> bool = if allow_water {
            |w, _v, at| w.unoccupied(at) && (road(&w.map, at) || afloat(&w.map, at))
        } else {
            Self::has_room
        };
        let mut placed = None;
        'search: for radius in 0i32..=16 {
            for dy in -radius..=radius {
                for dx in -radius..=radius {
                    if dx.abs().max(dy.abs()) != radius {
                        continue;
                    }
                    let x = i32::from(player.x) + dx;
                    let y = i32::from(player.y) + dy;
                    if x < 0 || y < 0 {
                        continue;
                    }
                    let origin = Point {
                        x: x as u16,
                        y: y as u16,
                    };
                    if self.map.at(origin).is_none() {
                        continue;
                    }
                    if let Ok(id) = self.set_down_vehicle(prototype, (origin, facing), 100, room_fn)
                    {
                        placed = Some(id);
                        break 'search;
                    }
                }
            }
        }
        let id = placed.with_context(|| format!("no room near player to spawn {prototype}"))?;
        let finish = decks::Finish::Worn {
            fuel: 100,
            wear: 100,
        };
        self.raise_decks(id, finish)?;
        let deck_ids: Vec<u32> = self
            .fleet
            .as_ref()
            .map(|f| f.state.decks(id).map(|v| v.id).collect())
            .unwrap_or_else(|| vec![id]);
        self.stock_turrets(&deck_ids, self.scenario_seed().unwrap_or(0))?;
        Ok((id, deck_ids))
    }

    /// Safely unboard any vehicle and stop its engine, coast, and autodrive
    /// across all decks before a debug teleport (#454, #505).
    pub(in crate::world) fn debug_unboard_for_teleport(&mut self) {
        if let Some(fleet) = self.fleet.as_mut() {
            if let Some(vid) = fleet.state.boarded.take() {
                if let Some(base) = fleet.state.get(vid).map(Vehicle::base) {
                    for v in &mut fleet.state.vehicles {
                        if v.base() == base {
                            v.speed = 0;
                            v.engine_on = false;
                            v.systems.coast = None;
                            v.systems.autodrive = None;
                        }
                    }
                }
            }
            fleet.state.grab = None;
            fleet.state.passenger_only = false;
        }
    }

    /// Put a new vehicle where `room` allows each of its mounts.
    fn set_down_vehicle(
        &mut self,
        prototype: &str,
        (origin, facing): (Point, Direction),
        fuel_pct: u8,
        room: fn(&Self, &Vehicle, Point) -> bool,
    ) -> Result<u32> {
        let fleet = self.fleet.as_ref().context("vehicles disabled")?;
        ensure!(
            self.hp > 0
                && fleet.state.vehicles.len() < MAX_VEHICLES
                && fuel_pct <= 100
                && self.map.at(origin).is_some(),
            "invalid vehicle placement"
        );
        let id = fleet.state.vehicles.len() as u32 + 1;
        let mut vehicle = self.instantiate_vehicle(prototype, origin, facing, fuel_pct)?;
        vehicle.id = id;
        // Whether it floats depends on all of its parts.
        for part in &vehicle.parts {
            let at = vehicle
                .position(part.offset)
                .context("vehicle outside map")?;
            ensure!(room(self, &vehicle, at), "blocked vehicle mount {at:?}");
        }
        self.fleet
            .as_mut()
            .expect("enabled")
            .state
            .vehicles
            .push(vehicle);
        self.refresh_vehicle_sight();
        Ok(id)
    }

    /// A vehicle in working order that is not in the world yet. Its id is 0.
    fn instantiate_vehicle(
        &self,
        prototype: &str,
        origin: Point,
        facing: Direction,
        fuel_pct: u8,
    ) -> Result<Vehicle> {
        let fleet = self.fleet.as_ref().context("vehicles disabled")?;
        ensure!(
            fuel_pct <= 100 && self.map.at(origin).is_some(),
            "invalid vehicle placement"
        );
        let template = fleet
            .data
            .prototypes()
            .get(prototype)
            .context("unknown vehicle")?;
        ensure!(!template.parts.is_empty(), "empty vehicle");
        let mut vehicle = Vehicle::new(0, prototype, self.active_zone(), origin, facing);
        vehicle.rotation = MountRotation::of(self.wave());
        ensure!(self.has_deck_room(&vehicle), "no room for the upper decks");
        self.furnish_mounts(&mut vehicle, &template.parts, fuel_pct)?;
        Ok(vehicle)
    }

    /// Put new parts on the mounts of an empty vehicle or deck.
    fn furnish_mounts(&self, vehicle: &mut Vehicle, mounts: &[Mount], fuel_pct: u8) -> Result<()> {
        let fleet = self.fleet.as_ref().context("vehicles disabled")?;
        let flight = self.in_wave(crate::world::gates::V_FLIGHT);
        let room = |def: &PartDefinition, fuel: &str| {
            let liquid = tank_capacity(self.map.catalog(), def, fuel);
            if liquid > 0 {
                liquid
            } else if flight {
                bunker_capacity(self.map.catalog(), &fleet.data, def, fuel)
            } else {
                0
            }
        };
        for mount in mounts {
            let def = &fleet.data.parts()[&mount.part];
            let fuel = mount.fuel.as_deref().filter(|fuel| room(def, fuel) > 0);
            let charges = fuel.map_or(0, |fuel| {
                u64::from(room(def, fuel)) * u64::from(fuel_pct) / 100
            });
            vehicle.parts.push(VehiclePart {
                part_id: PartCache(fleet.data.part_id(&mount.part)),
                fuel: fuel.map(str::to_owned),
                charges: charges as u32,
                liquid: fuel
                    .filter(|_| {
                        charges != 0 && fleet.state.tank_liquids && def.has_flag("FLUIDTANK")
                    })
                    .and_then(|id| TankLiquid::fresh(self.map.catalog(), id, self.tank_turn())),
                ..VehiclePart::new(&mount.part, mount.offset, def.durability)
            });
        }
        self.stock_reactors(vehicle, fuel_pct);
        vehicle.battery_j =
            vehicle.capacity(&fleet.data, self.map.catalog()) * u64::from(fuel_pct) / 100;
        Ok(())
    }
}
fn tank_capacity(items: &Catalog, def: &PartDefinition, fuel: &str) -> u32 {
    if !def.has_flag("FLUIDTANK") {
        return 0;
    }
    let Some(liquid) = items
        .item_definition(fuel)
        .filter(|l| l.liquid && l.count_by_charges && l.volume_ml > 0)
    else {
        return 0;
    };
    let Some(container) = items.item_definition(&def.item).and_then(|it| it.container) else {
        return 0;
    };
    let capacity = u128::from(container.capacity_ml) * u128::from(liquid.stack_size)
        / liquid.volume_ml as u128;
    u32::try_from(capacity).unwrap_or(u32::MAX)
}

/// Capacity of a solid-fuel bunker (a non-battery, non-turret `MAGAZINE`
/// vehicle part such as `fuel_bunker`) for solid fuel `fuel`, or zero.
pub(in crate::world) fn bunker_capacity(
    items: &Catalog,
    data: &VehicleCatalog,
    def: &PartDefinition,
    fuel: &str,
) -> u32 {
    if def.has_flag("FLUIDTANK") || def.has_flag("REACTOR") || def.has_flag("TURRET") {
        return 0;
    }
    if !data.0.fuel_j.contains_key(fuel) {
        return 0;
    }
    let Some(part_kind) = items.item_kind(&def.item) else {
        return 0;
    };
    let Some(mag) = items.magazine_stats(part_kind) else {
        return 0;
    };
    let Some(fuel_kind) = items.item_kind(fuel) else {
        return 0;
    };
    if !items
        .item_definition(fuel)
        .is_some_and(|d| !d.liquid && d.count_by_charges)
    {
        return 0;
    }
    let Some(ammo) = items.ammo_stats(fuel_kind) else {
        return 0;
    };
    if !mag.accepts_ammo(ammo) {
        return 0;
    }
    if !def.fuels.is_empty() && !def.fuels.iter().any(|f| f == fuel || f == "null") {
        return 0;
    }
    u32::from(mag.capacity)
}

impl World<'_> {
    /// Try to stow overflowing ground items `ids` into a working cargo hold
    /// covering `at` under `gates::ROBOT_AMMO_OVERFLOW`.
    ///
    /// Loose liquids, conjured items, burning fuses, and equipped items are
    /// refused so `refrigeration::validate_compartments` invariants hold.
    /// CRT's `PartDefinition` models cargo volume (`size_ml`) without a
    /// separate weight cap, so hold capacity is enforced on `used_ml + total_ml`.
    pub(in crate::world) fn try_overflow_into_cargo(&mut self, at: Point, ids: &[u64]) -> bool {
        if !self.in_wave(crate::world::gates::ROBOT_AMMO_OVERFLOW)
            || !self.vehicle_refrigeration_enabled()
            || ids.is_empty()
        {
            return false;
        }
        let mut total_ml: u64 = 0;
        for &id in ids {
            let Some(it) = self.instance(id) else {
                return false;
            };
            if it.equipped
                || self.conjured_seconds(id).is_some()
                || self.fuse_burning(id)
                || self.holds_standing_drink(id)
                || self.item_definition(it.kind).is_some_and(|d| d.liquid)
            {
                return false;
            }
            let Some(next) = total_ml.checked_add(self.dimensions(it).1) else {
                return false;
            };
            total_ml = next;
        }
        let Some((vid, part)) = self
            .vehicles()
            .filter(|v| v.zone == self.active_zone() && v.folded_item.is_none())
            .find_map(|v| {
                self.cargo_holds(v.id).into_iter().find_map(|h| {
                    let pos = v.position(v.parts.get(h.part)?.offset)?;
                    (pos == at
                        && h.working
                        && h.capacity_ml > 0
                        && h.used_ml
                            .checked_add(total_ml)
                            .is_some_and(|u| u <= h.capacity_ml))
                    .then_some((v.id, h.part))
                })
            })
        else {
            return false;
        };
        for &id in ids {
            self.shelve(id);
            self.list_in_hold(id, vid, part);
        }
        true
    }
}

#[cfg(feature = "lua")]
impl World<'_> {
    /// Called only on an uncommitted world. Release all replaced footprints
    /// before checking new ones, and retain ids and orientation across a swap.
    pub(in crate::world) fn replace_generated_vehicles(
        &mut self,
        edits: &std::collections::BTreeMap<u32, String>,
        discard_cargo: bool,
    ) -> Result<()> {
        for &id in edits.keys() {
            let v = self.vehicle(id).context("missing generated vehicle")?;
            ensure!(
                v.zone == self.active_zone()
                    && !self.vehicle_has_cables(id)
                    && (discard_cargo || v.cargo.is_empty())
                    && !v.engine_on
                    && v.speed == 0
                    && self.boarded_vehicle().map(|v| v.id) != Some(id),
                "vehicle has a driver, cargo or motion"
            );
            let guns: Vec<_> = v
                .parts
                .iter()
                .filter_map(|p| Some(p.systems.turret.as_ref()?.gun))
                .collect();
            for gun in guns {
                self.discard_cargo_item(gun);
            }
            let v = self.vehicle_mut(id);
            v.parts.clear();
            v.cargo_parts.clear();
            let old = std::mem::take(&mut v.cargo);
            self.discard_cargo(&old);
        }
        for (&id, model) in edits {
            // Collision checks read the tile index. Drop the old footprints before
            // the first spawn and index each prior replacement under its final id.
            self.refresh_vehicle_sight();
            let v = self.vehicle(id).expect("checked");
            let prev_ignition = v.systems.ignition.clone();
            let (origin, facing) = (v.origin, v.facing);
            self.set_down_vehicle(model, (origin, facing), 0, Self::has_room)?;
            let mut replacement = self
                .fleet
                .as_mut()
                .expect("enabled")
                .state
                .vehicles
                .pop()
                .expect("just spawned");
            replacement.id = id;
            if let Some(ig) = prev_ignition {
                let data = &self.fleet.as_ref().expect("enabled").data;
                if ig.locked && ignition::lockable(&replacement, data) {
                    replacement.set_ignition(|cur| cur.locked = true);
                }
            }
            *self.vehicle_mut(id) = replacement;
            self.raise_decks(id, decks::Finish::Worn { fuel: 0, wear: 100 })?;
        }
        self.refresh_vehicle_sight();
        Ok(())
    }
}
