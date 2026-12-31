//! game::find_stairs returns aligned stairs before its occupancy prompt.
//! Only an offset stair needs the rider's consent to pass a hostile.
use super::{gates, Vertical, World, MOVES_PER_TURN};
use crate::{world::items::has_flag, MonsterAttitude, Point};
use anyhow::{ensure, Context, Result};

#[derive(Clone, Debug, Eq, PartialEq)]
enum Occupant {
    Monster {
        zone: String,
        slot: usize,
        health: u16,
        name: Option<String>,
    },
    Npc {
        id: u32,
        health: u16,
    },
}

/// Coordinates use BN absolute map squares. A UI may display this record
/// but cannot deserialize it as standing consent in a saved campaign.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct NativeStairPush {
    pub blocker: String,
    pub from: [i32; 3],
    pub landing: [i32; 3],
    pub to: [i32; 3],
    pub moves: u32,
    pub elapsed_moves: u32,
    #[serde(skip)]
    occupant: Occupant,
    #[serde(skip)]
    mount: Option<(String, usize, String)>,
    #[serde(skip)]
    clock: u64,
}

impl NativeStairPush {
    fn aligned(&self) -> bool {
        self.from[..2] == self.landing[..2]
    }
}

impl World<'_> {
    fn safe_stair_push(&self, id: &str, p: Point) -> bool {
        let map = &self.zones.parked[id].map;
        map.at(p).is_some_and(|cell| {
            (self.ridden_animal().is_none() || self.can_ride_on(cell))
                && ![
                    "NO_FLOOR",
                    "DEEP_WATER",
                    "WATER_CUBE",
                    "UNSTABLE",
                    "SHARP",
                    "ROUGH",
                ]
                .iter()
                .any(|f| has_flag(cell, f))
                && !self.unsafe_stair_trap(id, map, p)
                && !self.unsafe_stair_field(id, map, p)
        })
    }

    fn stair_push_plan(&self, dir: Vertical) -> Option<(NativeStairPush, String, Point)> {
        let mount = self.ridden_animal();
        if mount.is_none() && !self.in_wave(gates::W_HOSTILE_STAIRS_ON_FOOT) {
            return None;
        }
        let (id, at) = self.native_passage(dir)?;
        let zone = self.zones.parked.get(&id)?;
        let (blocker, occupant) = if let Some(n) = self.npc_in_zone(&id, at) {
            if !n.hostile {
                return None;
            }
            (
                n.name.clone(),
                Occupant::Npc {
                    id: n.id,
                    health: n.hp,
                },
            )
        } else {
            let foe = zone.monsters.iter().find(|m| m.position == at)?;
            if self.native_animal_following(foe).is_some()
                || foe.attitude(at) != MonsterAttitude::Attack
            {
                return None;
            }
            let (origin, slot) = self.monster_origin_in(&id, foe);
            (
                foe.kind.id().to_owned(),
                Occupant::Monster {
                    zone: origin.to_owned(),
                    slot,
                    health: foe.hp,
                    name: self.pet_display_name(foe).map(str::to_owned),
                },
            )
        };
        let to = self
            .stair_neighbors(&id, at)
            .find(|&p| self.safe_stair_push(&id, p))?;
        let mount = mount.map(|m| {
            let (home, slot) = self.monster_origin(m);
            (home.to_owned(), slot, m.kind.id().to_owned())
        });
        let moves = if mount.is_some() {
            20
        } else {
            MOVES_PER_TURN + 20
        };
        let preview = NativeStairPush {
            blocker,
            from: self.map.absolute_position(self.player)?,
            landing: zone.map.absolute_position(at)?,
            to: zone.map.absolute_position(to)?,
            moves,
            elapsed_moves: self.elapsed_cost(moves),
            occupant,
            mount,
            clock: self.elapsed_moves,
        };
        Some((preview, id, to))
    }

    /// An offset landing requires a fresh confirmation.
    pub fn native_stair_push(&self, dir: Vertical) -> Option<NativeStairPush> {
        let (preview, _, _) = self.stair_push_plan(dir)?;
        (!preview.aligned()).then_some(preview)
    }

    /// Whether an unvisited destination floor may be drawn before checking
    /// for a hostile blocking an offset landing (`#468`).
    pub fn can_prepare_stair_push(&self, dir: Vertical) -> bool {
        self.in_wave(gates::W_UNVISITED_STAIR_PUSH) && self.can_draw_native_floor(dir)
    }

    /// At matching map coordinates the ordinary stair key moves the rider
    /// to the free square beside the blocker, at the same cost as a push.
    pub fn native_stair_bypass(&self, dir: Vertical) -> Option<NativeStairPush> {
        let (preview, _, _) = self.stair_push_plan(dir)?;
        preview.aligned().then_some(preview)
    }

    /// Recheck the actors, both ends of the passage and the exact exit.
    /// A stale prompt or a failed transfer leaves the full world unchanged.
    pub fn confirm_native_stair_push(
        &mut self,
        dir: Vertical,
        preview: &NativeStairPush,
    ) -> Result<()> {
        self.pass_stair_blocker(dir, Some(preview))
    }

    pub(super) fn pass_stair_blocker(
        &mut self,
        dir: Vertical,
        consent: Option<&NativeStairPush>,
    ) -> Result<()> {
        let (current, id, to) = self.stair_push_plan(dir).context("no safe stair exit")?;
        if current.aligned() {
            ensure!(consent.is_none(), "stair crossing changed");
        } else {
            ensure!(
                consent == Some(&current),
                "stair crossing needs confirmation"
            );
        }
        let mut next = self.clone();
        if current.mount.is_some() {
            next.transfer_mount(&id, None, to)?;
            next.advance_travel(current.elapsed_moves)?;
        } else {
            next.enter_zone_at(&id, None, to)?;
            next.advance_time(current.elapsed_moves)?;
            next.follow_trail();
        }
        *self = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{overmap::ScenarioStart, Survivor, Wave};

    /// What: `can_prepare_stair_push` is false on pre-gate `0.258.0` saves and
    /// true on `Wave::CURRENT` for the unvisited offset stair in #468.
    /// Why: guarantees older saves/replays keep their original refusal path.
    #[test]
    fn pre_gate_0258_disables_unvisited_stair_push_prepare() {
        let (data, maps) = crate::catalog::checkout::checkout();
        let characters = data.character_catalog().unwrap();
        let make = |wave: Wave| {
            let start = ScenarioStart {
                seed: 123,
                location: characters.start_location("sloc_field").unwrap(),
                bordered: false,
                map_extra: None,
                survivor: Survivor::new(data),
                wave,
            };
            let (mut w, _) = World::new_scenario(data, maps, start).unwrap();
            w.unlock_debug_menu();
            w.debug_teleport_omt(maps, [44, -57, 0], None).unwrap();
            let stair = {
                let m = w.map();
                (0..m.height())
                    .flat_map(|y| (0..m.width()).map(move |x| Point { x, y }))
                    .find(|&p| m.absolute_position(p) == Some([1057, -1359, 0]))
                    .expect("offset stair (1057, -1359, 0)")
            };
            w.debug_teleport_local(stair).unwrap();
            w
        };
        assert!(!make(Wave::of_release("0.258.0").unwrap()).can_prepare_stair_push(Vertical::Down));
        assert!(make(Wave::CURRENT).can_prepare_stair_push(Vertical::Down));
    }
}
