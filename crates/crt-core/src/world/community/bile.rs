//! What the goo of a huge boomer does to a resident beside it. Bile in the
//! eyes leaves sight for one square, and the glow lights the ground around
//! the resident. BN has no such effect for an ordinary boomer.
use super::features::Feature;
use super::{Npc, World};
use crate::{world::tactics::GOO_GLOW, CombatCondition, Point, MOVES_PER_TURN};
use anyhow::ensure;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// When each effect ends, on the clock of the world.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(transparent)]
pub(super) struct Bile(BTreeMap<CombatCondition, u64>);

pub(super) const BILE: Feature = Feature {
    name: "bile",
    wave: 1,
    check: Some(|case| {
        let now = case.world.elapsed_moves;
        let Some(Bile(effects)) = &case.npc.features.bile else {
            return Ok(());
        };
        let left = |until: u64| until.checked_sub(now).filter(|&n| n > 0);
        ensure!(
            case.npc.alive()
                && !effects.is_empty()
                && effects.iter().all(|(&kind, &until)| {
                    left(until).is_some_and(|n| n <= moves(kind.burst_seconds()))
                }),
            "invalid bile on a resident"
        );
        Ok(())
    }),
    pass: |w, id, _| w.wear_off_bile(id),
    // An enemy can see again within this action, so time passes turn by turn.
    busy: |w, npc| npc.hostile && w.blind_resident(npc),
    ..Feature::NONE
};

fn moves(seconds: u16) -> u64 {
    u64::from(seconds) * u64::from(MOVES_PER_TURN)
}

impl Npc {
    fn suffers(&self, kind: CombatCondition, now: u64) -> bool {
        let bile = self.features.bile.as_ref();
        bile.and_then(|Bile(effects)| effects.get(&kind))
            .is_some_and(|&until| until > now)
    }
}

impl World<'_> {
    pub(in crate::world) fn soil_resident(&mut self, id: u32, kind: CombatCondition) {
        self.soil_resident_for(id, kind, kind.burst_seconds().into());
    }

    /// The same for some seconds, at most as many as a burst gives.
    pub(in crate::world) fn soil_resident_for(
        &mut self,
        id: u32,
        kind: CombatCondition,
        seconds: u64,
    ) {
        if self.is_hallu_npc_id(id) {
            return;
        }
        let seconds = seconds.min(kind.burst_seconds().into()) as u16;
        if seconds == 0 {
            return;
        }
        let until = self.elapsed_moves + moves(seconds);
        let Bile(effects) = self
            .npc_mut(id)
            .features
            .bile
            .get_or_insert_with(Bile::default);
        let end = effects.entry(kind).or_default();
        *end = until.max(*end);
    }

    /// The effects of a bile burst on a resident and the moves they last.
    pub fn resident_conditions(&self, id: u32) -> BTreeMap<CombatCondition, u64> {
        let bile = self.npc(id).and_then(|n| n.features.bile.as_ref());
        bile.into_iter()
            .flat_map(|Bile(effects)| effects)
            .filter_map(|(&kind, &until)| {
                let left = until.checked_sub(self.elapsed_moves)?;
                (left > 0).then_some((kind, left))
            })
            .collect()
    }

    pub(in crate::world) fn blind_resident(&self, npc: &Npc) -> bool {
        npc.suffers(CombatCondition::Blinded, self.elapsed_moves)
    }

    /// Residents on the player's floor who light the ground around them.
    pub(in crate::world) fn glowing_residents(&self) -> impl Iterator<Item = (Point, u16)> + '_ {
        let glows = |n: &&Npc| n.suffers(CombatCondition::Glowing, self.elapsed_moves);
        self.npcs()
            .filter(|n| n.alive() && n.zone == self.active_zone())
            .filter(glows)
            .map(|n| (n.position, GOO_GLOW))
    }

    pub(super) fn wear_off_bile(&mut self, id: u32) {
        let now = self.elapsed_moves;
        let npc = self.npc_mut(id);
        let Some(Bile(effects)) = &mut npc.features.bile else {
            return;
        };
        effects.retain(|_, until| *until > now);
        if effects.is_empty() {
            npc.features.bile = None;
        }
    }
}
