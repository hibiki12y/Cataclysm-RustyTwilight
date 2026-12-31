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
use crate::{world::gates, Point};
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
            self.deck_holds(zone, at)
                || self
                    .zone_map(zone)
                    .is_some_and(|map| map.standing_cost(at).is_some())
                || self.in_wave(gates::V_FLIGHT)
                    && self.zone_map(zone).is_some_and(|map| map.elevation() > 0)
                    && self
                        .vehicle_in_zone(zone, at)
                        .zip(self.fleet.as_ref())
                        .is_some_and(|(v, f)| v.has_lift(&f.data))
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
