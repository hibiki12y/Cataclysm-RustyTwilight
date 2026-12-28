//! The two floor traps of the strange temple (BN `trapfunc::temple_flood` and
//! `trapfunc::temple_toggle`). Only a survivor on foot sets them off.
use super::{TrapEffect, TrapEvent, TrapOutcome};
use crate::{
    gates,
    world::{senses::square, settlement::point},
    Cell, Point, Trap, World,
};

const FLOOD_TRAP: &str = "tr_temple_flood";
/// BN adds the first flood stage for three turns later.
const FLOOD_DELAY: u32 = 3;

/// The traps that act on nobody but a survivor on foot.
pub(super) fn from_temple(t: &Trap) -> bool {
    matches!(t.action.as_str(), "temple_flood" | "temple_toggle")
}

/// The coloured rock of the temple. BN lets it close over a creature, so
/// a creature of a BN save can stand inside it.
pub(in crate::world) fn temple_rock(cell: Cell<'_>) -> bool {
    matches!(
        cell.terrain.id.as_str(),
        "t_rock_red" | "t_rock_green" | "t_rock_blue"
    )
}

/// The floor and the rock that change places for the tile underfoot: always
/// those of the next colour, never of the colour that was stepped on.
fn swapped_by(underfoot: &str) -> Option<[&'static str; 2]> {
    match underfoot {
        "t_floor_red" => Some(["t_floor_green", "t_rock_green"]),
        "t_floor_green" => Some(["t_floor_blue", "t_rock_blue"]),
        "t_floor_blue" => Some(["t_floor_red", "t_rock_red"]),
        _ => None,
    }
}

impl<'a> World<'a> {
    pub(super) fn temple_traps_enabled(&self) -> bool {
        // A changed tile and the flood need a site that is saved.
        self.in_wave(gates::COMBAT_TEMPLE_TRAPS) && self.settlement_enabled()
    }

    /// Search and set off the trap underfoot. BN looks around first, so that
    /// a flood trap which the next action removes can still be spotted. Only
    /// the temple traps take that order: the draws of the others stay.
    pub(in crate::world) fn meet_traps(&mut self) {
        let temple = self
            .active_trap(self.player)
            .is_some_and(|t| from_temple(t) && self.trap_active(t));
        if temple {
            self.search_traps();
            self.on_player_trap();
        } else {
            self.on_player_trap();
            self.search_traps();
        }
    }

    /// The whole work of `trigger_trap` for these two traps. `p` is the square
    /// of the trap, which differs from the survivor's when a trap is placed.
    pub(super) fn spring_temple_trap(&mut self, p: Point, t: &Trap, actor: Option<usize>) {
        if actor.is_some() || self.is_riding() {
            return;
        }
        let effect = if t.action == "temple_flood" {
            match self.spring_flood() {
                Some(effect) => effect,
                None => return,
            }
        } else {
            self.shift_rock(p)
        };
        // `trap_note` hides always invisible traps, but the toggle is heard.
        self.traps.as_mut().expect("enabled").last = Some(TrapEvent {
            zone: None,
            attempted_from: None,
            position: p,
            id: t.id.clone(),
            outcome: TrapOutcome::Triggered,
            monster: None,
            recovered: 0,
            effect: Some(effect),
        });
    }

    /// Queue the flood and take every flood trap off this floor. Nothing
    /// changes if the event is refused.
    fn spring_flood(&mut self) -> Option<TrapEffect> {
        self.start_temple_flood(FLOOD_DELAY).ok()?;
        let area = self.trap_area()?;
        let sprung: Vec<u32> = area
            .placed
            .iter()
            .filter(|(key, id)| {
                // A trap of the terrain hides the placed one.
                id.as_str() == FLOOD_TRAP
                    && area
                        .active(&self.map, point(&self.map, **key))
                        .is_some_and(|t| t.id == FLOOD_TRAP)
            })
            .map(|(key, _)| *key)
            .collect();
        for key in sprung {
            self.trap_area_mut().remove(key);
        }
        Some(TrapEffect::Flooding)
    }

    /// Swap the rock and floor of the colour that follows the one at `p`.
    /// Unlike BN, the rock never closes over a creature, the survivor, a
    /// vehicle or a camp.
    fn shift_rock(&mut self, p: Point) -> TrapEffect {
        let data = self.map.catalog();
        let Some([floor, rock]) = self.map.at(p).and_then(|cell| swapped_by(&cell.terrain.id))
        else {
            return TrapEffect::RockShift;
        };
        let (Some(floor), Some(rock)) = (data.terrain(floor), data.terrain(rock)) else {
            return TrapEffect::RockShift;
        };
        // Each square is decided once, from the map before the change.
        let changes = square(&self.map, p, u16::MAX)
            .filter_map(|at| {
                let cell = self.map.at(at)?;
                let terrain = match &cell.terrain.id {
                    id if *id == rock.id => floor,
                    id if *id == floor.id => rock,
                    _ => return None,
                };
                Some((at, Cell { terrain, ..cell }))
            })
            .collect();
        self.set_temple_tiles(changes);
        TrapEffect::RockShift
    }

    /// Change floor and rock of the temple at once and return the number of
    /// changed squares. Rock pushes a creature off its square. It leaves the
    /// floor under the survivor, a vehicle, a camp and a creature that has no
    /// place to go: a creature inside rock could not be saved.
    pub(in crate::world) fn set_temple_tiles(&mut self, tiles: Vec<(Point, Cell<'a>)>) -> usize {
        let camp = self.camp().map(|c| c.position);
        let mut changes = Vec::new();
        let mut occupied = Vec::new();
        for (at, cell) in tiles {
            if !cell.terrain.id.starts_with("t_rock_") {
                changes.push((at, cell));
            } else if at == self.player || camp == Some(at) || self.vehicle_at(at).is_some() {
                continue;
            } else if self.npc_at(at).is_some() || self.zombies.iter().any(|m| m.position == at) {
                occupied.push((at, cell));
            } else {
                changes.push((at, cell));
            }
        }
        let mut changed = changes.len();
        self.edit_sites(changes);
        // The map changes at once, so that the next one cannot land here.
        for (at, cell) in occupied {
            if self.push_from_rock(at) {
                self.edit_site(at, cell);
                changed += 1;
            }
        }
        changed
    }

    /// Move the creature at `from` to the nearest free square of the floor.
    /// Without one it stays, and so does the floor under it.
    fn push_from_rock(&mut self, from: Point) -> bool {
        let resident = self.npc_at(from).map(|n| n.id);
        let monster = self.zombies.iter().position(|m| m.position == from);
        let definition = monster.and_then(|i| {
            let m = &self.zombies[i];
            m.definition.or_else(|| self.monster_definition(m.kind))
        });
        let Some(to) = square(&self.map, from, u16::MAX)
            .filter(|&to| {
                self.free_square(to)
                    && if resident.is_some() {
                        !self.deep(to)
                    } else {
                        definition.map_or(true, |d| {
                            self.map.at(to).is_some_and(|c| d.allows_water_depth(c))
                        })
                    }
            })
            .min_by_key(|&to| (self.distance_to(from, to), to.y, to.x))
        else {
            return false;
        };
        if let Some(id) = resident {
            self.npc_mut(id).position = to;
        } else if let Some(i) = monster {
            self.zombies[i].position = to;
            self.release_grabs(Some(i));
        }
        true
    }
}

#[cfg(test)]
mod tests;
