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
