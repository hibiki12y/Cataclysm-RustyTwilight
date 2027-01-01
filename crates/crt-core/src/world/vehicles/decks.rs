//! Vehicles with several decks, as in BN 10803. Each deck is a vehicle record
//! of its own on its own floor, in the pose of the lowest one. So all code
//! that asks what stands on a square of a floor sees only the deck of that
//! floor. The lowest deck has the wheels and the motion; a question about the
//! whole vehicle goes over [`World::decks`].
//!
//! The floor of an upper deck need not have been visited. Nobody is there
//! then, and the deck only follows the lowest one.
mod arrivals;
mod build;
mod crew;
pub(super) mod engines;
mod floors;
pub(super) mod helm;
mod ride;
mod stairs;
pub(in crate::world) use arrivals::{Drive, Rider, Waiting};
pub use stairs::StairBlock;

use super::{
    place::Condition, systems::Case, systems::System, PartDefinition, State, Vehicle,
    VehicleCatalog, World, MAX_VEHICLES,
};
use crate::{fingerprint::Fingerprint, random::Random, world::gates, Point, SpawnKind};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

/// The place of a deck in its vehicle.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Deck {
    /// The record of the lowest deck.
    base: u32,
    /// The lowest deck is 0.
    level: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    above: Option<u32>,
    /// Whether initial shipboard monsters were already rolled for this deck (`#435`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    crew_spawned: bool,
}

/// How mapgen used up a vehicle. Its upper decks are made like the lowest.
#[derive(Clone, Copy, Debug)]
pub(super) enum Finish {
    /// Percent of the stores and of the health.
    Worn { fuel: u8, wear: u16 },
    /// The rolls of BN for the whole vehicle, and a stream for these decks.
    Rolled { condition: Condition, seed: u64 },
}

pub(super) const DECK: System = System {
    name: "deck",
    wave: gates::VEH_DECKS,
    check: Some(check),
    ..System::NONE
};

impl Vehicle {
    /// The height of this deck in its vehicle, from 0.
    pub fn level(&self) -> u8 {
        self.systems.deck.map_or(0, |d| d.level)
    }

    /// The lowest deck of the vehicle, which can be this one.
    pub fn base(&self) -> u32 {
        self.systems.deck.map_or(self.id, |d| d.base)
    }

    pub fn is_upper_deck(&self) -> bool {
        self.level() > 0
    }

    pub fn has_decks(&self) -> bool {
        self.systems.deck.is_some()
    }

    /// BN: an unbroken `BOARDABLE` part above the lowest deck is a floor.
    pub(super) fn is_floor(&self, data: &VehicleCatalog, mount: [i16; 2]) -> bool {
        self.is_upper_deck()
            && self
                .working(data)
                .any(|(p, d)| p.offset == mount && d.has_flag("BOARDABLE"))
    }
}

impl State {
    pub(super) fn get(&self, id: u32) -> Option<&Vehicle> {
        self.vehicles.get((id as usize).checked_sub(1)?)
    }

    /// All decks of the vehicle that `id` belongs to, from the lowest up.
    pub(super) fn decks(&self, id: u32) -> impl Iterator<Item = &Vehicle> + '_ {
        let base = self.get(id).and_then(|v| self.get(v.base()));
        // A save that is not checked yet can point back.
        std::iter::successors(base, |v| {
            let next = self.get(v.systems.deck?.above?);
            next.filter(|next| next.level() > v.level())
        })
    }

    /// The pairs of decks that touch, for the cables of the power index.
    pub(super) fn joined_decks(&self) -> Vec<[u32; 2]> {
        self.vehicles
            .iter()
            .filter_map(|v| Some([v.id, v.systems.deck?.above?]))
            .collect()
    }
}

/// The decks of one save agree with each other. A deck of its own, out of
/// line or on a wrong floor would lose who stands on it.
fn check(case: &Case<'_, '_>) -> Result<()> {
    let v = case.vehicle;
    let Some(deck) = v.systems.deck else {
        return Ok(());
    };
    let base = case.saved.get(deck.base).context("missing lowest deck")?;
    let level = |v: &Vehicle| v.systems.deck.map(|d| (d.base, d.level));
    ensure!(
        level(base) == Some((base.id, 0)) && (deck.level == 0) == (base.id == v.id),
        "a vehicle deck without a lowest deck"
    );
    ensure!(
        deck.level > 0 || deck.above.is_some(),
        "a lowest deck without another one"
    );
    if let Some(above) = deck.above {
        let next = case.saved.get(above).context("missing upper deck")?;
        ensure!(
            level(next) == deck.level.checked_add(1).map(|n| (deck.base, n)),
            "vehicle decks out of order"
        );
    }
    ensure!(
        case.saved.decks(deck.base).any(|other| other.id == v.id),
        "a vehicle deck that no other one carries"
    );
    ensure!(
        (base.origin, base.facing, base.speed) == (v.origin, v.facing, v.speed),
        "vehicle decks apart"
    );
    ensure!(
        v.folded_item.is_none() && v.systems.racked.is_none(),
        "a folded or racked vehicle deck"
    );
    ensure!(
        deck.level > 0 || case.saved.frames_joined(v),
        "disconnected vehicle decks"
    );
    if deck.level > 0 {
        ensure!(
            case.world.deck_zone(&base.zone, deck.level).as_deref() == Some(&v.zone),
            "a vehicle deck on a wrong floor"
        );
        ensure!(!v.engine_on, "an engine switch on an upper deck");
        ensure!(v.systems.autopilot.is_none(), "autopilot on an upper deck");
        ensure!(v.systems.autodrive.is_none(), "autodrive on an upper deck");
        ensure!(
            v.systems.ignition.is_none(),
            "ignition state on an upper deck"
        );
        ensure!(
            !v.parts.iter().any(|p| {
                let d = case.data.part_def(p);
                d.has_flag("WHEEL") || d.has_flag("FLOATS")
            }),
            "wheels or floats on an upper deck"
        );
        ensure!(
            !case.saved.tows().iter().any(|t| t.involves(v.id)),
            "a tow line on an upper deck"
        );
    }
    Ok(())
}

impl World<'_> {
    /// All decks of the vehicle that `id` belongs to, from the lowest up.
    pub fn decks(&self, id: u32) -> impl Iterator<Item = &Vehicle> + '_ {
        self.fleet.iter().flat_map(move |f| f.state.decks(id))
    }

    /// It has the owner, the name and the motion of the whole vehicle.
    pub fn lowest_deck(&self, id: u32) -> Option<&Vehicle> {
        self.decks(id).next()
    }

    /// The deck on the floor of the survivor, or this one if there is none.
    pub fn deck_here<'v>(&'v self, v: &'v Vehicle) -> &'v Vehicle {
        if v.zone == self.active_zone() || !v.has_decks() {
            return v;
        }
        let mut decks = self.decks(v.id);
        decks.find(|d| d.zone == self.active_zone()).unwrap_or(v)
    }

    /// The record with the engine switch, the lock, the alarm, the owner and
    /// the wheels of this vehicle: its lowest deck, or itself.
    pub fn lead_deck<'v>(&'v self, v: &'v Vehicle) -> &'v Vehicle {
        let base = v.is_upper_deck().then(|| self.vehicle(v.base()));
        base.flatten().unwrap_or(v)
    }

    /// The floor of the wheels of the vehicle in which the survivor is, else
    /// the floor of the survivor.
    pub fn wheels_zone(&self) -> &str {
        self.boarded_vehicle()
            .map_or(self.active_zone(), |v| &self.lead_deck(v).zone)
    }

    /// The lowest deck of a running vehicle that has the survivor upstairs.
    pub(in crate::world) fn ride_below(&self) -> Option<&Vehicle> {
        let own = self.boarded_vehicle().filter(|v| v.is_upper_deck())?;
        Some(self.lead_deck(own)).filter(|v| v.speed != 0 || v.engine_on)
    }

    /// Whether any lamp of the vehicle is on.
    pub fn vehicle_shines(&self, id: u32) -> bool {
        self.decks(id).any(Vehicle::shines)
    }

    pub(super) fn deck_ids(&self, id: u32) -> Vec<u32> {
        self.decks(id).map(|v| v.id).collect()
    }

    /// It rolls, or its engine runs, whichever deck is asked.
    pub fn under_way(&self, v: &Vehicle) -> bool {
        let base = self.vehicle(v.base()).filter(|_| v.is_upper_deck());
        let v = base.unwrap_or(v);
        v.speed != 0 || v.engine_on
    }

    /// The floor whose sky is over this vehicle. An upper deck whose floor
    /// nobody has visited lies under the sky of the lowest one.
    pub(super) fn sky_zone<'v>(&'v self, v: &'v Vehicle) -> &'v str {
        let base = self.vehicle(v.base()).filter(|_| v.is_upper_deck());
        let aloft = base.filter(|_| self.zone_map(&v.zone).is_none());
        &aloft.unwrap_or(v).zone
    }

    /// The deck right above this one.
    pub(super) fn deck_above(&self, v: &Vehicle) -> Option<&Vehicle> {
        self.vehicle(v.systems.deck?.above?)
    }

    /// Whether the square itself lets one be in a vehicle there. A deck
    /// carries whoever stands on it over open air, and a floating boat carries
    /// walkers over deep water.
    pub(super) fn vehicle_ground(&self, map: &crate::Map<'_>, v: &Vehicle, at: Point) -> bool {
        if v.is_upper_deck() {
            self.open_for_deck(map, at)
        } else if super::road(map, at) {
            true
        } else {
            self.in_wave(gates::VEH_BOAT_DECK_WALK)
                && super::afloat(map, at)
                && v.is_in_deep_water(map)
                && v.can_float(
                    self.parts_data(),
                    self.propulsion_mass_kg(v, self.parts_data()),
                )
        }
    }

    /// Whether a floating, boardable boat deck carries whoever stands at `p`
    /// above water (BN `map::is_divable`).
    pub(in crate::world) fn on_floating_deck(&self, p: Point) -> bool {
        if !self.in_wave(gates::VEH_BOAT_DECK_DRY) {
            return false;
        }
        let Some(v) = self.vehicle_at(p) else {
            return false;
        };
        let data = self.parts_data();
        v.can_float(data, self.propulsion_mass_kg(v, data))
            && v.flagged(data, "BOARDABLE")
                .any(|part| v.position(part.offset) == Some(p))
    }

    /// Whether any upper deck lies on `zone`.
    pub(in crate::world) fn zone_has_upper_deck(&self, zone: &str) -> bool {
        self.fleet.as_ref().is_some_and(|f| {
            f.state
                .vehicles
                .iter()
                .any(|v| v.is_upper_deck() && v.zone == zone)
        })
    }

    /// Whether any vehicle lies on `zone`.
    pub(in crate::world) fn zone_has_vehicle(&self, zone: &str) -> bool {
        self.fleet
            .as_ref()
            .is_some_and(|f| f.state.vehicles.iter().any(|v| v.zone == zone))
    }

    #[cfg(test)]
    pub(in crate::world) fn set_vehicle_zone_for_test(&mut self, id: u32, zone: String) -> bool {
        let moved = self
            .fleet
            .as_mut()
            .and_then(|f| f.state.vehicles.iter_mut().find(|v| v.id == id))
            .map(|v| v.zone = zone)
            .is_some();
        if moved {
            self.refresh_vehicle_sight();
        }
        moved
    }

    /// Whether the floor of an upper deck lies on this square.
    pub(in crate::world) fn deck_floor_at(&self, zone: &str, at: Point) -> bool {
        self.fleet.as_ref().is_some_and(|f| {
            f.state.vehicles.iter().any(|v| {
                v.is_upper_deck()
                    && v.zone == zone
                    && v.occupies(at)
                    && v.mount_at(at)
                        .is_some_and(|mount| v.is_floor(&f.data, mount))
            })
        })
    }

    /// Ground, or the floor of an upper deck on this floor.
    pub(in crate::world) fn has_floor(&self, cell: crate::Cell<'_>, at: Point) -> bool {
        self.map.supported(cell) || self.deck_floor_at(self.active_zone(), at)
    }

    /// Whether a save can have somebody on this square. The vehicles come
    /// later, and [`Self::validate_deck_riders`] asks for the deck then.
    pub(in crate::world) fn stands_or_rides(&self, map: &crate::Map<'_>, at: Point) -> bool {
        map.standing_cost(at).is_some()
            || self.vehicles_enabled()
                && self.in_wave(gates::VEH_DECKS)
                && self.open_for_deck(map, at)
    }

    /// Only a deck or a flying vehicle holds a person up in the air. The square
    /// to which one returns on another floor can be left behind by its vehicle.
    pub(super) fn validate_deck_riders(&self) -> Result<()> {
        let holds = |zone: &str, at| {
            self.vehicle_supports_in_air(zone, at)
                || self
                    .zone_map(zone)
                    .is_some_and(|map| map.standing_cost(at).is_some())
        };
        let mut people = self.npcs().filter(|n| n.alive());
        ensure!(people.all(|n| holds(&n.zone, n.position)), "NPC in the air");
        // Dug ground has a rule of its own.
        ensure!(
            !self.map.at(self.player).is_some_and(|c| {
                c.terrain.flags.contains("NO_FLOOR") && self.map.elevation() != 0
            }) || holds(self.active_zone(), self.player),
            "survivor in the air"
        );
        Ok(())
    }

    /// Whether an upper deck or an aloft lift vehicle holds a person up at `at`.
    pub(in crate::world) fn vehicle_supports_in_air(&self, zone: &str, at: Point) -> bool {
        self.deck_holds(zone, at)
            || self.in_wave(gates::V_FLIGHT)
                && self.zone_map(zone).is_some_and(|map| map.elevation() > 0)
                && self
                    .vehicle_in_zone(zone, at)
                    .zip(self.fleet.as_ref())
                    .is_some_and(|(v, f)| v.has_lift(&f.data))
    }

    /// Whether a deck holds up who stands on this square, with or without a
    /// floor for things.
    pub(in crate::world) fn deck_holds(&self, zone: &str, at: Point) -> bool {
        self.vehicle_in_zone(zone, at)
            .is_some_and(Vehicle::is_upper_deck)
    }

    /// The upper decks show the speed of the lowest one. A floor that was
    /// found to have another size than the one below does not hold them.
    pub(super) fn sync_decks(&mut self) {
        let Some(fleet) = &self.fleet else { return };
        let state = &fleet.state;
        if !state.vehicles.iter().any(Vehicle::is_upper_deck) {
            return;
        }
        let decks: Vec<_> = state
            .vehicles
            .iter()
            .filter(|v| v.is_upper_deck())
            .filter_map(|v| {
                let base = state.get(v.base())?;
                let zone = self.deck_zone(&base.zone, v.level());
                Some((v.id, base.speed, zone.filter(|zone| *zone != v.zone)))
            })
            .collect();
        for (id, speed, zone) in decks {
            let deck = self.vehicle_mut(id);
            deck.speed = speed;
            if let Some(zone) = zone {
                deck.zone = zone;
            }
        }
    }

    /// Whether the decks that the data puts on this vehicle find room above it.
    pub(super) fn has_deck_room(&self, v: &Vehicle) -> bool {
        let Some(fleet) = &self.fleet else {
            return false;
        };
        let Some(model) = fleet.data.prototypes().get(&v.prototype) else {
            return true;
        };
        model.decks.is_empty()
            || self.in_wave(gates::VEH_DECKS)
                && (1..).zip(&model.decks).all(|(level, mounts)| {
                    self.zone_over(&v.zone, level).is_some_and(|zone| {
                        mounts
                            .iter()
                            .all(|m| self.deck_square_is_free(v, &zone, m.offset))
                    })
                })
    }

    /// Whether a new part can hang over this mount of the lowest deck. Only a
    /// visited floor can have anything in the way.
    pub(super) fn deck_square_is_free(&self, v: &Vehicle, zone: &str, offset: [i16; 2]) -> bool {
        let Some(at) = v.position(offset) else {
            return false;
        };
        let inside = |map: &crate::Map<'_>| map.at(at).is_some();
        match self.zone_map(zone) {
            None => self.zone_map(&v.zone).is_some_and(inside),
            Some(map) => {
                self.open_for_deck(map, at)
                    && self.npc_in_zone(zone, at).is_none()
                    && self.vehicle_in_zone(zone, at).is_none()
                    && !(self.active_zone() == zone && self.player == at)
                    && !self.monsters_in(zone).iter().any(|m| m.position == at)
            }
        }
    }

    /// BN: air, or a floor that one can stand on.
    pub(super) fn open_for_deck(&self, map: &crate::Map<'_>, at: Point) -> bool {
        map.at(at).is_some_and(|cell| {
            cell.terrain.flags.contains("NO_FLOOR") || map.standing_cost(at).is_some()
        })
    }

    pub(super) fn monsters_in(&self, zone: &str) -> &[crate::world::Zombie<'_>] {
        if self.active_zone() == zone {
            &self.zombies
        } else {
            self.zones.parked.get(zone).map_or(&[], |z| &z.monsters)
        }
    }

    /// Make the decks above a new vehicle, in the state of the lowest one. The
    /// caller has asked [`World::has_deck_room`].
    pub(super) fn raise_decks(&mut self, id: u32, finish: Finish) -> Result<()> {
        let v = self.vehicle(id).context("no such vehicle")?;
        let data = self.fleet.as_ref().expect("has a vehicle").data.clone();
        let Some(model) = data
            .prototypes()
            .get(&v.prototype)
            .filter(|m| !m.decks.is_empty())
        else {
            return Ok(());
        };
        let v = v.clone();
        ensure!(
            self.in_wave(gates::VEH_DECKS) && !v.has_decks() && v.folded_item.is_none(),
            "a vehicle cannot get decks"
        );
        for (level, mounts) in (1..).zip(&model.decks) {
            let zone = self
                .zone_over(&v.zone, level)
                .context("no floor above the vehicle")?;
            let mut deck = Vehicle {
                zone,
                identity: v.identity.clone(),
                rotation: v.rotation,
                ..Vehicle::new(0, &v.prototype, "", v.origin, v.facing)
            };
            let fuel = match finish {
                Finish::Worn { fuel, .. } => fuel,
                Finish::Rolled { .. } => 0,
            };
            self.furnish_mounts(&mut deck, mounts, fuel)?;
            let deck = finish.apply(deck, level, &data, self.map.catalog());
            self.add_deck(id, deck)?;
        }
        let seed = match finish {
            Finish::Rolled { seed, .. } => seed,
            Finish::Worn { .. } => self.scenario_seed().unwrap_or(0),
        };
        self.spawn_deck_monsters(id, seed)?;
        Ok(())
    }

    /// Spawn creatures declared in `VehiclePrototype.extra["monsters"]` on
    /// `deck_id`'s floor when `W_FLOATING_CARGO_SHIP` is active, skipping stair
    /// mounts, blocking barriers, and occupied tiles.
    pub(super) fn spawn_deck_monsters(&mut self, deck_id: u32, seed: u64) -> Result<()> {
        if !self.in_wave(gates::W_FLOATING_CARGO_SHIP)
            || self.on_practice_ground()
            || self.lifecycle.is_none()
        {
            return Ok(());
        }
        let Some(deck) = self.vehicle(deck_id).cloned() else {
            return Ok(());
        };
        if deck.zone != self.active_zone() || deck.systems.deck.is_some_and(|d| d.crew_spawned) {
            return Ok(());
        }
        let data = self.fleet.as_ref().expect("has a vehicle").data.clone();
        let Some(model) = data.prototypes().get(&deck.prototype) else {
            return Ok(());
        };
        let entries = model.ship_monsters()?;
        if entries.is_empty() {
            return Ok(());
        }
        if let Some(meta) = self.vehicle_mut(deck_id).systems.deck.as_mut() {
            meta.crew_spawned = true;
        }
        let target_z = i16::from(model.lowest) + i16::from(deck.level());
        let zone = deck.zone.clone();
        self.count_population(&zone);
        for (idx, entry) in entries.into_iter().enumerate() {
            if i16::from(entry.z) != target_z {
                continue;
            }
            let offset = [entry.x, entry.y];
            let Some(at) = deck.position(offset) else {
                continue;
            };
            let is_stair = deck.parts.iter().any(|p| {
                if p.offset != offset {
                    return false;
                }
                let def = data.part_def(p);
                def.has_flag("VEHICLE_STAIRS_UP") || def.has_flag("VEHICLE_STAIRS_DOWN")
            });
            if is_stair
                || deck.barrier(&data, offset).is_some()
                || self.map.at(at).is_none()
                || self.player == at
                || self.npc_in_zone(&zone, at).is_some()
                || self.zombies.iter().any(|m| m.position == at)
            {
                continue;
            }
            let mut hash = Fingerprint::new();
            hash.record(&(
                "ship_crew",
                seed,
                deck.id,
                &deck.prototype,
                deck.level(),
                idx as u32,
            ))?;
            let mut rng = Random(hash.finish());
            if entry.chance < 100 && rng.below(100) >= u64::from(entry.chance) {
                continue;
            }
            let catalog = self.map.catalog();
            let mon_id = match (entry.monster.as_deref(), entry.group.as_deref()) {
                (Some(id), None) => Some(id.to_owned()),
                (None, Some(group)) => catalog
                    .groups
                    .population(group, 1, &mut rng)?
                    .into_iter()
                    .next()
                    .map(|s| s.id),
                _ => None,
            };
            let Some(mon_id) = mon_id else {
                continue;
            };
            if !catalog.spawn_enabled(SpawnKind::Monster, &mon_id)
                || catalog.monster_definition(&mon_id).is_none()
            {
                continue;
            }
            self.spawn_ship_crew(at, &mon_id)?;
        }
        Ok(())
    }

    /// Put a deck without a number on top of the vehicle.
    pub(super) fn add_deck(&mut self, base: u32, mut deck: Vehicle) -> Result<u32> {
        let state = &mut self.fleet.as_mut().context("vehicles disabled")?.state;
        ensure!(state.vehicles.len() < MAX_VEHICLES, "too many vehicles");
        let top = state.decks(base).last().context("no such vehicle")?;
        let (below, level) = (top.id, top.level());
        let id = state.vehicles.len() as u32 + 1;
        deck.id = id;
        deck.systems.deck = Some(Deck {
            base,
            level: level.checked_add(1).context("too many decks")?,
            above: None,
            crew_spawned: false,
        });
        let below = &mut state.vehicles[below as usize - 1];
        deck.speed = below.speed;
        below
            .systems
            .deck
            .get_or_insert(Deck {
                base,
                level: 0,
                above: None,
                crew_spawned: false,
            })
            .above = Some(id);
        state.vehicles.push(deck);
        state.join_decks();
        Ok(id)
    }
}

impl Finish {
    fn apply(
        self,
        mut deck: Vehicle,
        level: u8,
        data: &super::VehicleCatalog,
        items: &crate::Catalog,
    ) -> Vehicle {
        match self {
            Self::Worn { wear: 100, .. } => deck,
            Self::Worn { wear, .. } => {
                for part in &mut deck.parts {
                    part.hp = (u32::from(part.hp) * u32::from(wear) / 100).max(1) as u16;
                }
                deck
            }
            Self::Rolled { condition, seed } => {
                condition.finish_deck(deck, data, items, seed ^ u64::from(level))
            }
        }
    }
}

/// A roof, or a part that lies on one: nothing can stand on top of it.
pub(super) fn on_top(def: &PartDefinition) -> bool {
    def.has_flag("ROOF") || def.location == "on_roof"
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod cargo_ship_tests {
    use super::*;
    use crate::{
        catalog::checkout::checkout,
        overmap::{SiteSection, Vertical},
        vehicles::{VehicleCatalog, MAX_PARTS},
        Calendar, Cell, Direction, Map, Survivor, Wave,
    };

    const LAKE_SIDE: u16 = 120;
    const LAKE_REGION: crate::overmap::RegionCoord = crate::overmap::RegionCoord::new(1, 0);

    fn lake_map_world() -> World<'static> {
        let data = &checkout().0;
        let deep = Cell {
            terrain: data.terrain("t_water_dp").expect("t_water_dp"),
            furniture: None,
        };
        let cells = vec![deep; usize::from(LAKE_SIDE) * usize::from(LAKE_SIDE)];
        let map = Map::from_cells(data, LAKE_SIDE, LAKE_SIDE, cells);
        World::new(map, Point { x: 2, y: 2 }).unwrap()
    }

    fn fresh_lake_world(wave: Wave) -> World<'static> {
        let data = &checkout().0;
        let mut w = lake_map_world();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.seed_combat(42);
        w.enable_wave(wave).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_ranged().unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        w.enable_lifecycle(42).unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        let cars = VehicleCatalog::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"),
        )
        .unwrap();
        w.enable_vehicles(&cars, Calendar::default()).unwrap();
        w.enable_vehicle_cables().unwrap();
        w
    }

    fn lake_world(wave: Wave) -> World<'static> {
        let mut w = fresh_lake_world(wave);
        w.enter_zone(&LAKE_REGION.zone_id(), Some(lake_map_world()))
            .unwrap();
        w
    }

    /// What: the real `cargo_ship` prototype loads with `<= MAX_PARTS`, stays
    /// joined and buoyant with generous reserve, spawns shipboard zombies across
    /// all 3 decks without blocking stairs, climbs `Z+0 <-> Z+1 <-> Z+2`, sails
    /// and turns from the `Z+2` helm carrying crew and cargo, and round-trips a
    /// snapshot cleanly. Why: `W_FLOATING_CARGO_SHIP` end-to-end invariant test.
    /// How: spawn `cargo_ship` on a `120x120` `t_water_dp` lake and exercise
    /// invariants, climbing, engine ignition, driving/turning, and reload.
    #[test]
    fn cargo_ship_floats_climbs_sails_and_reloads() {
        let data = &checkout().0;
        let cars = data.vehicle_catalog().unwrap();
        let proto = cars.prototypes().get("cargo_ship").expect("cargo_ship");
        let total_mounts = proto.parts.len() + proto.decks.iter().map(Vec::len).sum::<usize>();
        assert!(
            total_mounts <= MAX_PARTS,
            "cargo_ship has {total_mounts} mounts (> {MAX_PARTS})"
        );
        assert_eq!(proto.decks.len(), 2, "expected 3 decks (z=0,1,2)");
        for (level, mounts) in std::iter::once(&proto.parts)
            .chain(&proto.decks)
            .enumerate()
        {
            for m in mounts {
                let def = &cars.parts()[&m.part];
                if level > 0 {
                    assert!(
                        !def.has_flag("FLOATS"),
                        "FLOATS on upper deck z={level}: {}",
                        m.part
                    );
                }
                if on_top(def) {
                    if let Some(above) = proto.decks.get(level) {
                        assert!(
                            !above.iter().any(|a| a.offset == m.offset),
                            "roof/on_roof {} at {:?} z={level} under z+1",
                            m.part,
                            m.offset
                        );
                    }
                    assert!(
                        !mounts.iter().any(|s| s.offset == m.offset
                            && cars.parts()[&s.part].has_flag("VEHICLE_STAIRS_UP")),
                        "roof/on_roof {} on stair at {:?} z={level}",
                        m.part,
                        m.offset
                    );
                }
            }
        }

        // Verify real catalog wave filtering omits cargo_ship before W_FLOATING_CARGO_SHIP.
        let pre_ship = cars.of_wave(Wave::try_from(gates::W_FLOATING_CARGO_SHIP - 1).ok());
        assert!(!pre_ship.prototypes().contains_key("cargo_ship"));
        assert_ne!(cars.0.hash, pre_ship.0.hash);
        assert!(cars
            .of_wave(Some(Wave::CURRENT))
            .prototypes()
            .contains_key("cargo_ship"));

        let mut w = lake_world(Wave::CURRENT);
        let start = Point { x: 55, y: 60 };
        let id = w
            .spawn_vehicle("cargo_ship", start, Direction::East, 85)
            .expect("cargo_ship spawns on deep water");
        w.stock_vehicles(&[id], 77).unwrap();
        let decks: Vec<_> = w.decks(id).cloned().collect();
        assert_eq!(decks.len(), 3);
        assert!(w.fleet.as_ref().unwrap().state.frames_joined(&decks[0]));

        let vdata = w.fleet.as_ref().unwrap().data.clone();
        // `vehicle_mass_mg` already sums every deck of the vehicle.
        let total_mass_kg = w.vehicle_mass_mg(&decks[0], &vdata) as f64 / 1_000_000.0;
        let metrics = decks[0].water_metrics(&vdata, total_mass_kg);
        let stability = w.vehicle_stability(id).unwrap();
        assert!(
            metrics.can_float,
            "cargo_ship must float (mass={total_mass_kg:.1} kg, max_buoyancy_n={:.1})",
            metrics.max_buoyancy_n
        );
        assert!(
            metrics.max_buoyancy_n > total_mass_kg * super::super::propulsion::GRAVITY * 1.5,
            "expected generous buoyancy reserve: {metrics:?}"
        );
        eprintln!(
            "cargo_ship metrics: mounts={total_mounts} (z0={}, z1={}, z2={}), mass_kg={total_mass_kg:.1}, max_float_kg={:.1}, draft_m={:.3}, hull_cov={:.2}, water_drag={:.1}, stability={stability}%",
            decks[0].parts.len(),
            decks[1].parts.len(),
            decks[2].parts.len(),
            metrics.max_buoyancy_n / super::super::propulsion::GRAVITY,
            metrics.draft_m,
            metrics.hull_coverage,
            metrics.water_drag,
        );
        assert_eq!(w.monsters_in(&decks[0].zone).len(), 7, "z0 ship monsters");
        assert!(
            !decks[0].cargo.is_empty(),
            "expected cargo loaded on z0 hold"
        );

        // Climb Z+0 -> Z+1 -> Z+2 via vehicle_stairs / vehicle_stair_landing.
        let stair_01 = decks[0].position([-15, -1]).unwrap();
        let stair_12 = decks[1].position([-15, 1]).unwrap();
        w.player = stair_01;
        w.climb_vehicle(Vertical::Up, None, None).unwrap();
        assert_eq!(w.elevation(), 1);
        assert_eq!(w.monsters_in(&decks[1].zone).len(), 6, "z1 ship monsters");
        assert!(!w.vehicle(decks[1].id).unwrap().cargo.is_empty());

        w.player = stair_12;
        w.climb_vehicle(Vertical::Up, None, None).unwrap();
        assert_eq!(w.elevation(), 2);
        assert_eq!(w.monsters_in(&decks[2].zone).len(), 2, "z2 ship monsters");
        assert!(!w.vehicle(decks[2].id).unwrap().cargo.is_empty());

        // Descent round-trip Z+2 -> Z+1 -> Z+0.
        w.climb_vehicle(Vertical::Down, None, None).unwrap();
        assert_eq!(w.elevation(), 1);
        w.player = stair_01;
        w.climb_vehicle(Vertical::Down, None, None).unwrap();
        assert_eq!(w.elevation(), 0);
        w.climb_vehicle(Vertical::Up, None, None).unwrap();
        w.player = stair_12;
        w.climb_vehicle(Vertical::Up, None, None).unwrap();
        assert_eq!(w.elevation(), 2);

        // Board helm on Z+2, start engine, sail forward and turn.
        let helm = w.vehicle(decks[2].id).unwrap().position([-13, 0]).unwrap();
        w.player = helm;
        w.vehicle_action(decks[2].id, crate::vehicles::VehicleAction::Board)
            .unwrap();
        w.vehicle_action(decks[2].id, crate::vehicles::VehicleAction::Start)
            .unwrap();
        assert!(w.vehicle(id).unwrap().engine_on);
        let z0_before = w.vehicle(id).unwrap().origin;
        let report_fwd = w
            .vehicle_action(
                decks[2].id,
                crate::vehicles::VehicleAction::Drive {
                    steer: 0,
                    throttle: 1,
                },
            )
            .unwrap();
        assert!(
            !report_fwd.collision,
            "forward sail collided: {report_fwd:?}"
        );
        let z0_after = w.vehicle(id).unwrap().origin;
        assert_ne!(z0_after, z0_before, "ship must advance across deep water");
        let report_turn = w
            .vehicle_action(
                decks[2].id,
                crate::vehicles::VehicleAction::Drive {
                    steer: 1,
                    throttle: 0,
                },
            )
            .unwrap();
        assert!(!report_turn.collision, "turn collided: {report_turn:?}");
        let moved_base = w.vehicle(id).unwrap().clone();
        assert!(w.fleet.as_ref().unwrap().state.frames_joined(&moved_base));

        // Verify all 15 shipboard monsters rode along on their decks (a z=1
        // zombie may chase the survivor up the stairwell onto z=2).
        let counts_after: Vec<usize> = (0..3)
            .map(|idx| {
                let d = w.vehicle(decks[idx].id).unwrap();
                let list = w.monsters_in(&d.zone);
                for m in list {
                    assert!(
                        d.occupies(m.position),
                        "monster {:?} fell off deck z={idx}",
                        m.position
                    );
                }
                list.len()
            })
            .collect();
        assert_eq!(counts_after.iter().sum::<usize>(), 15, "total ship crew");

        // Snapshot and restore on Z+2 while aboard the helm.
        let snap = w.snapshot().unwrap();
        let mut reloaded = fresh_lake_world(Wave::CURRENT);
        reloaded
            .restore_snapshot(&snap, |_| Ok(lake_map_world()))
            .unwrap();
        assert_eq!(reloaded.elevation(), 2);
        assert!(reloaded
            .fleet
            .as_ref()
            .unwrap()
            .state
            .frames_joined(reloaded.vehicle(id).unwrap()));
        for (idx, expected) in counts_after.iter().enumerate() {
            assert_eq!(
                reloaded.monsters_in(&decks[idx].zone).len(),
                *expected,
                "reloaded deck z={idx} monster count"
            );
        }

        // Verify 3x1 mapgen placement (`lake_floating_cargo.json`) populates cargo_ship cleanly
        // even when a lake fish spawns at the dead center of the 15-wide hull.
        let mut mapgen_world = lake_world(Wave::CURRENT);
        mapgen_world
            .spawn_ship_crew(Point { x: 60, y: 60 }, "mon_fish_pbass")
            .unwrap();
        let sections = [
            SiteSection {
                map: "floating_cargo_ship_a".into(),
                origin: Point { x: 24, y: 48 },
                turns: 0,
            },
            SiteSection {
                map: "floating_cargo_ship_b".into(),
                origin: Point { x: 48, y: 48 },
                turns: 0,
            },
            SiteSection {
                map: "floating_cargo_ship_c".into(),
                origin: Point { x: 72, y: 48 },
                turns: 0,
            },
        ];
        let spawned = mapgen_world
            .populate_vehicle_sections(Some(&sections), 42)
            .unwrap();
        assert_eq!(spawned.len(), 1, "expected 1 cargo_ship from 3x1 mapgen");
        let ship = mapgen_world.vehicle(spawned[0]).unwrap();
        assert_eq!(ship.prototype, "cargo_ship");
        assert_eq!(mapgen_world.decks(ship.id).count(), 3);
        assert_eq!(ship.origin, Point { x: 60, y: 60 });
        let fish = mapgen_world
            .monsters_in(&ship.zone)
            .iter()
            .find(|m| m.kind == crate::catalog::ZombieKind::Dynamic("mon_fish_pbass"))
            .expect("displaced lake fish should survive outside the hull");
        assert!(
            !ship.occupies(fish.position),
            "displaced fish {:?} must sit outside the cargo ship hull",
            fish.position
        );
    }

    /// What: a moving floating watercraft (`kayak` and `cargo_ship` from its
    /// bridge) saves and reloads cleanly on deep water, while moving a boat on
    /// dry ground is still rejected (`#422`).
    /// Why: `restore_vehicles` checked `v.rolling_limit`, which is `0` for
    /// wheelless hulls even though `drive` grants floating craft limit `4`.
    /// How: sail both vessels forward and reverse, round-trip through
    /// `snapshot` + `restore_snapshot`, and verify a boat placed on dry
    /// pavement fails restore with `invalid wheel support or drive power`.
    #[test]
    fn moving_watercraft_reloads_on_deep_water_and_rejects_dry_ground() {
        let hazard_world = |wave: Wave| {
            let mut w = fresh_lake_world(wave);
            w.enable_traps(42).unwrap();
            w.enable_vehicle_hazards(42).unwrap();
            w
        };
        let mut w = hazard_world(Wave::CURRENT);
        w.enter_zone(&LAKE_REGION.zone_id(), Some(lake_map_world()))
            .unwrap();
        let hull = w
            .spawn_vehicle("cargo_ship", Point { x: 55, y: 60 }, Direction::East, 85)
            .unwrap();
        let decks: Vec<_> = w.decks(hull).map(|d| d.id).collect();
        let (deck1, bridge) = (decks[1], decks[2]);
        w.player = w.vehicle(hull).unwrap().position([-15, -1]).unwrap();
        w.climb_vehicle(Vertical::Up, None, None).unwrap();
        w.player = w.vehicle(deck1).unwrap().position([-15, 1]).unwrap();
        w.climb_vehicle(Vertical::Up, None, None).unwrap();
        w.player = w.vehicle(bridge).unwrap().position([-13, 0]).unwrap();
        w.vehicle_action(bridge, crate::vehicles::VehicleAction::Board)
            .unwrap();
        w.vehicle_action(bridge, crate::vehicles::VehicleAction::Start)
            .unwrap();
        for throttle in [1, -1] {
            if throttle == -1 {
                w.vehicle_action(bridge, crate::vehicles::VehicleAction::Brake)
                    .unwrap();
            }
            w.vehicle_action(
                bridge,
                crate::vehicles::VehicleAction::Drive { steer: 0, throttle },
            )
            .unwrap();
            assert_eq!(w.vehicle(hull).unwrap().speed, throttle);
            let snap = w.snapshot().unwrap();
            let mut reloaded = hazard_world(Wave::CURRENT);
            reloaded
                .restore_snapshot(&snap, |_| Ok(lake_map_world()))
                .expect("moving cargo_ship must reload");
            assert_eq!(reloaded.vehicle(hull).unwrap().speed, throttle);
        }

        // Single-deck floating kayak moving forward and reverse on deep water.
        let mut k = hazard_world(Wave::CURRENT);
        k.enter_zone(&LAKE_REGION.zone_id(), Some(lake_map_world()))
            .unwrap();
        let kayak = k
            .spawn_vehicle("kayak", Point { x: 55, y: 60 }, Direction::East, 100)
            .unwrap();
        let seat = k
            .vehicle(kayak)
            .unwrap()
            .parts
            .iter()
            .find(|p| k.parts_data().part_def(p).has_flag("CONTROLS"))
            .unwrap()
            .offset;
        k.player = k.vehicle(kayak).unwrap().position(seat).unwrap();
        k.vehicle_action(kayak, crate::vehicles::VehicleAction::Board)
            .unwrap();
        k.vehicle_action(kayak, crate::vehicles::VehicleAction::Start)
            .unwrap();
        k.vehicle_action(
            kayak,
            crate::vehicles::VehicleAction::Drive {
                steer: 0,
                throttle: 1,
            },
        )
        .unwrap();
        assert_eq!(k.vehicle(kayak).unwrap().speed, 1);
        let snap = k.snapshot().unwrap();
        let mut reloaded = hazard_world(Wave::CURRENT);
        reloaded
            .restore_snapshot(&snap, |_| Ok(lake_map_world()))
            .expect("moving kayak must reload");
        assert_eq!(reloaded.vehicle(kayak).unwrap().speed, 1);

        // Moving a wheelless boat onto dry pavement must still fail restore.
        let dry_map = || {
            let data = &checkout().0;
            let flat = Cell {
                terrain: data.terrain("t_pavement").expect("t_pavement"),
                furniture: None,
            };
            World::new(
                Map::from_cells(
                    data,
                    LAKE_SIDE,
                    LAKE_SIDE,
                    vec![flat; usize::from(LAKE_SIDE) * usize::from(LAKE_SIDE)],
                ),
                Point { x: 2, y: 2 },
            )
            .unwrap()
        };
        let mut dry = hazard_world(Wave::CURRENT);
        dry.enter_zone(&LAKE_REGION.zone_id(), Some(dry_map()))
            .unwrap();
        let dry_kayak = dry
            .spawn_vehicle("kayak", Point { x: 55, y: 60 }, Direction::East, 100)
            .unwrap();
        let dry_seat = dry
            .vehicle(dry_kayak)
            .unwrap()
            .parts
            .iter()
            .find(|p| dry.parts_data().part_def(p).has_flag("CONTROLS"))
            .unwrap()
            .offset;
        dry.player = dry.vehicle(dry_kayak).unwrap().position(dry_seat).unwrap();
        dry.vehicle_action(dry_kayak, crate::vehicles::VehicleAction::Board)
            .unwrap();
        dry.vehicle_action(dry_kayak, crate::vehicles::VehicleAction::Start)
            .unwrap();
        dry.vehicle_mut(dry_kayak).speed = 1;
        let dry_snap = dry.snapshot().unwrap();
        let mut bad = hazard_world(Wave::CURRENT);
        let err = bad
            .restore_snapshot(&dry_snap, |_| Ok(dry_map()))
            .expect_err("moving kayak on dry pavement must fail");
        assert!(
            err.to_string().contains("invalid wheel support"),
            "unexpected error: {err:#}"
        );
    }

    /// What: sailing a `cargo_ship` across a region boundary clears any
    /// off-screen clock for the active bridge floor (`#427`), still accepts
    /// older saves that carry a valid stale active upper-deck clock (while
    /// rejecting invalid clocks), and does not duplicate crew on newly created
    /// upper-deck floors even when `crew_spawned` is false (`#435`).
    /// Why: `leave_wheels` called `visit_floor_over` (triggering crew spawns)
    /// and `exchange_floor` without waking the destination zone's clock.
    /// How: sail east from `LAKE_REGION` into `(2, 0)`, brake, inspect/reload
    /// the snapshot (plus injected legacy clock and bogus clock cases), then
    /// clear `crew_spawned` and crew, cross into `(3, 0)`, and assert `0` crew.
    #[test]
    fn cargo_ship_border_crossing_wakes_clock_and_keeps_crew_once() {
        let next_region = crate::overmap::RegionCoord::new(2, 0);
        let third_region = crate::overmap::RegionCoord::new(3, 0);
        let mut w = fresh_lake_world(Wave::CURRENT);
        w.enable_needs().unwrap();
        w.unlock_debug_menu();
        w.debug_toggle_god_mode().unwrap();
        w.enter_zone(&third_region.zone_id(), Some(lake_map_world()))
            .unwrap();
        w.enter_zone(&next_region.zone_id(), Some(lake_map_world()))
            .unwrap();
        w.enter_zone(&LAKE_REGION.zone_id(), Some(lake_map_world()))
            .unwrap();
        let hull = w
            .spawn_vehicle("cargo_ship", Point { x: 88, y: 60 }, Direction::East, 85)
            .unwrap();
        let decks: Vec<_> = w.decks(hull).map(|d| d.id).collect();
        let (deck1, bridge) = (decks[1], decks[2]);
        w.player = w.vehicle(hull).unwrap().position([-15, -1]).unwrap();
        w.climb_vehicle(Vertical::Up, None, None).unwrap();
        assert_eq!(w.monsters_in(&w.vehicle(deck1).unwrap().zone).len(), 6);
        w.player = w.vehicle(deck1).unwrap().position([-15, 1]).unwrap();
        w.climb_vehicle(Vertical::Up, None, None).unwrap();
        assert_eq!(w.monsters_in(&w.vehicle(bridge).unwrap().zone).len(), 2);
        w.player = w.vehicle(bridge).unwrap().position([-13, 0]).unwrap();
        w.vehicle_action(bridge, crate::vehicles::VehicleAction::Board)
            .unwrap();
        w.vehicle_action(bridge, crate::vehicles::VehicleAction::Start)
            .unwrap();

        let side = |x| Some(Point { x, y: 60 });
        let drive_east = crate::vehicles::VehicleAction::Drive {
            steer: 0,
            throttle: 1,
        };
        let crossed = (0..40).any(|_| {
            let report = crate::overmap::Frontier::new(42).drive_with_gates(
                &mut w,
                &checkout().1,
                drive_east,
                |r| {
                    let east = (r == LAKE_REGION || r == next_region).then(|| side(LAKE_SIDE - 1));
                    let west = (r == next_region || r == third_region).then(|| side(0));
                    Some([None, east.flatten(), None, west.flatten()])
                },
            );
            report.unwrap().edge.is_some()
        });
        assert!(crossed, "expected cargo_ship to cross into next_region");
        while w.vehicle(hull).unwrap().speed != 0 {
            w.vehicle_action(bridge, crate::vehicles::VehicleAction::Brake)
                .unwrap();
        }
        assert_eq!(w.wheels_zone(), next_region.zone_id());
        assert!(w.faction_fights(), "off-screen clocks must be active");
        let active = w.active_zone().to_owned();
        assert!(
            w.offscreen_turns_left(&active).is_none(),
            "active bridge floor {active} must have no off-screen clock"
        );
        let d1_zone = w.vehicle(deck1).unwrap().zone.clone();
        let d2_zone = w.vehicle(bridge).unwrap().zone.clone();
        let z1_count = w.monsters_in(&d1_zone).len();
        let z2_count = w.monsters_in(&d2_zone).len();
        assert_eq!(
            z1_count + z2_count,
            8,
            "crossing border must not duplicate upper-deck crew (z1={z1_count}, z2={z2_count})"
        );
        for d_id in [deck1, bridge] {
            let d = w.vehicle(d_id).unwrap();
            for m in w.monsters_in(&d.zone) {
                assert!(
                    d.occupies(m.position),
                    "crew monster {:?} left deck {}",
                    m.position,
                    d.level()
                );
            }
        }

        // Verify clean save/reload, legacy stale clock repair, and bogus clock rejection.
        let snap = w.snapshot().unwrap();
        let mut reloaded = fresh_lake_world(Wave::CURRENT);
        reloaded.enable_needs().unwrap();
        reloaded
            .restore_snapshot(&snap, |_| Ok(lake_map_world()))
            .unwrap();
        let mut legacy = serde_json::to_value(&snap).unwrap();
        let ticked =
            w.elapsed_moves / u64::from(crate::MOVES_PER_TURN) * u64::from(crate::MOVES_PER_TURN);
        let inject_clock = |val: &mut serde_json::Value, left: u32| {
            let lifecycle = val
                .pointer_mut("/lifecycle")
                .and_then(serde_json::Value::as_object_mut)
                .expect("lifecycle object");
            let offscreen = lifecycle
                .entry("offscreen")
                .or_insert_with(|| serde_json::json!({}))
                .as_object_mut()
                .expect("offscreen table");
            offscreen.insert(
                active.clone(),
                serde_json::json!({ "ticked": ticked, "left": left }),
            );
        };
        inject_clock(&mut legacy, 120);
        let legacy_snap = serde_json::from_value(legacy.clone()).unwrap();
        let mut repaired = fresh_lake_world(Wave::CURRENT);
        repaired.enable_needs().unwrap();
        repaired
            .restore_snapshot(&legacy_snap, |_| Ok(lake_map_world()))
            .expect("legacy save with valid stale bridge clock must load");
        assert!(repaired.offscreen_turns_left(&active).is_none());

        inject_clock(&mut legacy, 999);
        let bogus_snap = serde_json::from_value(legacy).unwrap();
        let mut rejected = fresh_lake_world(Wave::CURRENT);
        rejected.enable_needs().unwrap();
        let err = rejected
            .restore_snapshot(&bogus_snap, |_| Ok(lake_map_world()))
            .expect_err("corrupt off-screen clock must still be rejected");
        assert!(
            err.to_string().contains("invalid off-screen clock"),
            "unexpected error: {err:#}"
        );

        // Also accept a legacy stale clock after stopping and leaving the helm on the bridge.
        let mut exited = w.clone();
        exited
            .vehicle_action(bridge, crate::vehicles::VehicleAction::Stop)
            .unwrap();
        exited
            .vehicle_action(bridge, crate::vehicles::VehicleAction::Exit)
            .unwrap();
        let mut exited_val = serde_json::to_value(exited.snapshot().unwrap()).unwrap();
        inject_clock(&mut exited_val, 120);
        let exited_snap = serde_json::from_value(exited_val).unwrap();
        let mut repaired_exited = fresh_lake_world(Wave::CURRENT);
        repaired_exited.enable_needs().unwrap();
        repaired_exited
            .restore_snapshot(&exited_snap, |_| Ok(lake_map_world()))
            .expect("legacy save standing on bridge without boarding must load");
        assert!(repaired_exited.offscreen_turns_left(&active).is_none());

        // Simulate a 0.244.0-0.246.0 save where crew_spawned was false on cleared decks.
        for d_id in [deck1, bridge] {
            if let Some(meta) = w.vehicle_mut(d_id).systems.deck.as_mut() {
                meta.crew_spawned = false;
            }
        }
        w.zombies.clear();
        if let Some(z) = w.zones.parked.get_mut(&d1_zone) {
            std::sync::Arc::make_mut(z).monsters.clear();
        }
        w.vehicle_mut(hull).origin.x = 92;
        w.sync_decks();
        let crossed_third = (0..40).any(|_| {
            let report = crate::overmap::Frontier::new(43).drive_with_gates(
                &mut w,
                &checkout().1,
                drive_east,
                |r| {
                    let east = (r == next_region).then(|| side(LAKE_SIDE - 1));
                    let west = (r == third_region).then(|| side(0));
                    Some([None, east.flatten(), None, west.flatten()])
                },
            );
            report.unwrap().edge.is_some()
        });
        assert!(crossed_third, "expected crossing into third_region");
        let new_d1 = w.vehicle(deck1).unwrap().zone.clone();
        let new_d2 = w.vehicle(bridge).unwrap().zone.clone();
        assert_eq!(w.monsters_in(&new_d1).len(), 0);
        assert_eq!(w.monsters_in(&new_d2).len(), 0);
    }

    /// What: `floating_cargo_ship_*` aligns `cargo_ship` with its three marked
    /// overmap tiles and puts both stair mounts inside those tiles in all four
    /// orientations (`#442`), while pre-gate waves keep the legacy heading.
    /// Why: `lake_floating_cargo.json` uses `rotation: 0`, which rotates the
    /// 49-tile hull perpendicular to the `_east` horizontal special.
    /// How: populate 3x1 `floating_cargo_ship_{a,b,c}_{dir}` sections for
    /// `turns = 0..4` and check hull direction, bounds, and stair mounts.
    #[test]
    fn floating_cargo_ship_heading_matches_overmap_markers() {
        let cases = [
            (
                0u16,
                "north",
                Direction::North,
                [(48, 72), (48, 48), (48, 24)],
                (48, 72, 24, 96),
            ),
            (
                1u16,
                "east",
                Direction::East,
                [(24, 48), (48, 48), (72, 48)],
                (24, 96, 48, 72),
            ),
            (
                2u16,
                "south",
                Direction::South,
                [(48, 24), (48, 48), (48, 72)],
                (48, 72, 24, 96),
            ),
            (
                3u16,
                "west",
                Direction::West,
                [(72, 48), (48, 48), (24, 48)],
                (24, 96, 48, 72),
            ),
        ];
        for (turns, dir_name, expected, origins, (min_x, max_x, min_y, max_y)) in cases {
            let mut w = lake_world(Wave::CURRENT);
            let sections: Vec<SiteSection> = ["a", "b", "c"]
                .iter()
                .zip(origins)
                .map(|(slot, (x, y))| SiteSection {
                    map: format!("floating_cargo_ship_{slot}"),
                    origin: Point { x, y },
                    turns,
                })
                .collect();
            let spawned = w.populate_vehicle_sections(Some(&sections), 42).unwrap();
            assert_eq!(spawned.len(), 1);
            let ship = w.vehicle(spawned[0]).unwrap();
            assert_eq!(ship.facing, expected, "dir={dir_name}");
            for p in &ship.parts {
                let at = ship.position(p.offset).unwrap();
                assert!(
                    (min_x..max_x).contains(&at.x) && (min_y..max_y).contains(&at.y),
                    "dir={dir_name} mount {at:?} left marked tiles"
                );
            }
            for deck in w.decks(ship.id) {
                for p in &deck.parts {
                    let def = w.parts_data().part_def(p);
                    if def.has_flag("VEHICLE_STAIRS_UP") || def.has_flag("VEHICLE_STAIRS_DOWN") {
                        let at = deck.position(p.offset).unwrap();
                        assert!(
                            (min_x..max_x).contains(&at.x) && (min_y..max_y).contains(&at.y),
                            "dir={dir_name} stair {at:?} left marked tiles"
                        );
                    }
                }
            }
        }

        // Pre-gate worlds preserve the legacy perpendicular heading.
        let mut old = lake_world(Wave::try_from(gates::W_CARGO_SHIP_HEADING - 1).unwrap());
        let sections = [
            SiteSection {
                map: "floating_cargo_ship_a".into(),
                origin: Point { x: 48, y: 72 },
                turns: 0,
            },
            SiteSection {
                map: "floating_cargo_ship_b".into(),
                origin: Point { x: 48, y: 48 },
                turns: 0,
            },
            SiteSection {
                map: "floating_cargo_ship_c".into(),
                origin: Point { x: 48, y: 24 },
                turns: 0,
            },
        ];
        let spawned = old.populate_vehicle_sections(Some(&sections), 42).unwrap();
        assert_eq!(old.vehicle(spawned[0]).unwrap().facing, Direction::East);
    }
}
