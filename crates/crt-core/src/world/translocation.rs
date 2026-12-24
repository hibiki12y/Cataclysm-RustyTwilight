//! Registered translocator gates and travel between them in the same world.
//!
//! Matches BN `iexamine::translocator` and `spell_effect::translocate` for
//! registration, naming, deactivation and persistence. One deliberate CRT
//! difference: [`World::translocate_to`] leaves the registered list untouched
//! when a destination gate is missing or obstructed, instead of removing it.

use anyhow::{bail, ensure, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

use super::{features::subsystem::Subsystem, gates, World};
use crate::{Cell, Map, Point};

/// Maximum number of gates a survivor may register.
const MAX_GATES: usize = 256;
/// Maximum UTF-8 byte length of a gate's name.
const MAX_GATE_NAME: usize = 128;

/// Where a registered translocator gate stands: its zone id and local tile.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TranslocatorLocation {
    pub zone: String,
    pub position: Point,
}

/// One registered translocator gate and the name the survivor gave it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Translocator {
    pub zone: String,
    pub position: Point,
    pub name: String,
}

impl Translocator {
    pub fn location(&self) -> TranslocatorLocation {
        TranslocatorLocation {
            zone: self.zone.clone(),
            position: self.position,
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Translocators {
    gates: Vec<Translocator>,
}

impl Subsystem for Translocators {
    fn wave() -> u16 {
        gates::SM_TRANSLOCATOR
    }

    fn validate(&self, world: &World<'_>, _initial: &World<'_>) -> Result<()> {
        ensure!(!self.gates.is_empty(), "empty translocator list");
        ensure!(
            self.gates.len() <= MAX_GATES,
            "too many registered translocator gates"
        );
        let mut seen = BTreeSet::new();
        for gate in &self.gates {
            ensure!(!gate.zone.trim().is_empty(), "empty translocator zone id");
            ensure!(
                world.active_zone() == gate.zone || world.zones.parked.contains_key(&gate.zone),
                "translocator zone {} has not been visited",
                gate.zone
            );
            validate_name(&gate.name)?;
            let key = gate_key(&gate.zone, gate.position);
            if let Some(prev) = seen.last() {
                ensure!(*prev < key, "translocator gates must be sorted and unique");
            }
            seen.insert(key);
        }
        Ok(())
    }
}

/// BN furniture carrying `TRANSLOCATOR` is a valid destination gate.
fn is_destination_gate(cell: Cell<'_>) -> bool {
    cell.furniture
        .is_some_and(|furn| furn.flags.contains("TRANSLOCATOR"))
}

/// Examining a gate accepts either the `examine_action` id or the flag.
fn is_translocator_cell(cell: Cell<'_>) -> bool {
    cell.furniture.is_some_and(|furn| {
        furn.site.examine.as_deref() == Some("translocator") || furn.flags.contains("TRANSLOCATOR")
    })
}

/// What keeps the survivor from a registered gate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TravelBlock {
    Unregistered,
    Dead,
    Shell,
    Riding,
    Webbed,
    Grabbed,
    Aboard,
    /// The gate is gone or cannot be stood on.
    Missing,
    /// A creature or a vehicle stands on the gate.
    Occupied,
}

impl TravelBlock {
    fn message(self) -> &'static str {
        match self {
            Self::Unregistered => "translocator gate is not registered",
            Self::Dead => "the survivor is dead",
            Self::Shell => "leave the shell first",
            Self::Riding => "dismount first",
            Self::Webbed => "escape the web first",
            Self::Grabbed => "break the grab first",
            Self::Aboard => "leave the vehicle first",
            Self::Missing => "translocator gate is missing",
            Self::Occupied => "translocator gate is occupied",
        }
    }
}

fn validate_name(name: &str) -> Result<()> {
    ensure!(name.len() <= MAX_GATE_NAME, "translocator name is too long");
    ensure!(
        !name.chars().any(char::is_control),
        "translocator name contains control characters"
    );
    Ok(())
}

fn within_reach(player: Point, target: Point) -> bool {
    player.x.abs_diff(target.x) <= 1 && player.y.abs_diff(target.y) <= 1
}

fn gate_key(zone: &str, position: Point) -> (&str, u16, u16) {
    (zone, position.y, position.x)
}

fn gate_index(gates: &[Translocator], zone: &str, position: Point) -> Option<usize> {
    let key = gate_key(zone, position);
    gates
        .binary_search_by(|gate| gate_key(&gate.zone, gate.position).cmp(&key))
        .ok()
}

fn check_gate_tile(map: &Map<'_>, position: Point) -> Result<()> {
    let cell = map
        .at(position)
        .ok_or_else(|| anyhow::anyhow!("translocator position {position:?} is off map"))?;
    ensure!(
        is_destination_gate(cell),
        "translocator gate at {position:?} is missing"
    );
    ensure!(
        map.standing_cost(position).is_some(),
        "translocator gate at {position:?} is blocked"
    );
    Ok(())
}

impl<'a> World<'a> {
    /// Registered translocator gates in deterministic `(zone, position)` order.
    pub fn translocators(&self) -> &[Translocator] {
        if !self.in_wave(gates::SM_TRANSLOCATOR) {
            return &[];
        }
        self.features
            .translocators
            .as_deref()
            .map_or(&[], |state| state.gates.as_slice())
    }

    /// Whether a translocator gate at `position` in `zone` is registered.
    pub fn knows_translocator(&self, zone: &str, position: Point) -> bool {
        gate_index(self.translocators(), zone, position).is_some()
    }

    /// Whether the active map has a translocator gate at `position`.
    pub fn has_translocator_at(&self, position: Point) -> bool {
        self.map().at(position).is_some_and(is_translocator_cell)
    }

    /// Examine and register a translocator gate within reach on the active map.
    /// Rejects duplicates, out-of-reach tiles, non-gate tiles and invalid names
    /// without changing world state.
    pub fn register_translocator(&mut self, position: Point, name: &str) -> Result<()> {
        ensure!(
            self.in_wave(gates::SM_TRANSLOCATOR),
            "translocator gates require newer rules"
        );
        ensure!(self.hp > 0, "the survivor is dead");
        ensure!(
            within_reach(self.player, position),
            "translocator gate is out of reach"
        );
        let cell = self
            .map()
            .at(position)
            .ok_or_else(|| anyhow::anyhow!("translocator position {position:?} is off map"))?;
        ensure!(
            is_translocator_cell(cell),
            "no translocator gate at {position:?}"
        );
        let trimmed = name.trim();
        validate_name(trimmed)?;
        let zone = self.active_zone().to_owned();
        let count = self
            .features
            .translocators
            .as_deref()
            .map_or(0, |state| state.gates.len());
        ensure!(count < MAX_GATES, "too many registered translocator gates");
        if let Some(state) = self.features.translocators.as_deref() {
            ensure!(
                gate_index(&state.gates, &zone, position).is_none(),
                "translocator gate is already registered"
            );
        }
        let state = self.features.translocators.get_or_insert_with(Box::default);
        let key = gate_key(&zone, position);
        let at = state
            .gates
            .binary_search_by(|gate| gate_key(&gate.zone, gate.position).cmp(&key))
            .unwrap_err();
        state.gates.insert(
            at,
            Translocator {
                zone,
                position,
                name: trimmed.to_owned(),
            },
        );
        Ok(())
    }

    /// Remove a registered translocator gate. Omits empty state once the last
    /// gate is unregistered.
    pub fn unregister_translocator(&mut self, zone: &str, position: Point) -> Result<()> {
        ensure!(
            self.in_wave(gates::SM_TRANSLOCATOR),
            "translocator gates require newer rules"
        );
        ensure!(self.hp > 0, "the survivor is dead");
        let empty = {
            let state = self
                .features
                .translocators
                .as_deref_mut()
                .ok_or_else(|| anyhow::anyhow!("translocator gate is not registered"))?;
            let index = gate_index(&state.gates, zone, position)
                .ok_or_else(|| anyhow::anyhow!("translocator gate is not registered"))?;
            state.gates.remove(index);
            state.gates.is_empty()
        };
        if empty {
            self.features.translocators = None;
        }
        Ok(())
    }

    /// Why a trip to the gate cannot be made now, if it cannot.
    pub fn translocation_block(&self, zone: &str, position: Point) -> Option<TravelBlock> {
        use TravelBlock::*;
        if !self.in_wave(gates::SM_TRANSLOCATOR) || !self.knows_translocator(zone, position) {
            return Some(Unregistered);
        }
        let held = [
            (self.hp == 0, Dead),
            (self.mutation_powered("SHELL2"), Shell),
            (self.is_riding(), Riding),
            (self.webbed() != 0, Webbed),
            (self.grabbed(), Grabbed),
            (self.boarded_vehicle().is_some(), Aboard),
        ];
        if let Some(&(_, block)) = held.iter().find(|(is, _)| *is) {
            return Some(block);
        }
        let (map, monster) = if zone == self.active_zone() {
            let monster = self.zombies.iter().any(|a| a.position == position);
            (self.map(), monster)
        } else {
            match self.zones.parked.get(zone) {
                Some(parked) => {
                    let monster = parked.monsters.iter().any(|a| a.position == position);
                    (&parked.map, monster)
                }
                None => return Some(Missing),
            }
        };
        if check_gate_tile(map, position).is_err() {
            Some(Missing)
        } else if monster
            || self.npc_in_zone(zone, position).is_some()
            || self.vehicle_in_zone(zone, position).is_some()
        {
            Some(Occupied)
        } else {
            None
        }
    }

    /// Travel to a registered translocator gate in the active zone or a visited
    /// parked zone. Cross-zone travel delegates to [`World::enter_zone_at`].
    ///
    /// Unlike BN's `teleporter_list::translocate`, a missing or obstructed gate
    /// returns an error without deactivating the gate or altering any state.
    pub fn translocate_to(&mut self, zone: &str, position: Point) -> Result<()> {
        if let Some(block) = self.translocation_block(zone, position) {
            bail!("{}", block.message());
        }
        if zone == self.active_zone() {
            self.player = position;
            self.stop_haul();
            self.enter_player_web();
            self.running = false;
            self.reset_aim();
            self.refresh_senses();
            Ok(())
        } else {
            self.enter_zone_at(zone, None, position)
        }
    }
}
