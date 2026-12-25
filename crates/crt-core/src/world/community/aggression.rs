//! A resident whom the survivor aims at turns hostile, hit or not, as in
//! npc::make_angry.
use super::{features::Feature, Duty, Reputation, World};
use crate::{
    gates::{COMBAT_LINE_OF_FIRE, NPC_AGGRESSION},
    Point,
};
use anyhow::ensure;
use serde::{Deserialize, Serialize};

/// The survivor attacked this resident first.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Grudge {
    pub since: u64,
}

pub(super) const GRUDGE: Feature = Feature {
    name: "grudge",
    wave: COMBAT_LINE_OF_FIRE,
    check: Some(|case| {
        if let Some(grudge) = case.npc.features.grudge {
            ensure!(
                grudge.since <= case.world.elapsed_moves && case.npc.duty == Duty::Guard,
                "invalid grudge of {}",
                case.npc.name
            );
        }
        anyhow::Ok(())
    }),
    hostile: |npc| npc.features.grudge.map(|_| true),
    ..Feature::NONE
};

impl World<'_> {
    pub(in crate::world) fn ally_at(&self, p: Point) -> bool {
        self.npc_at(p).is_some_and(|n| self.is_ally(n))
    }

    /// Turn a resident against the survivor, once. An ally leaves first and
    /// costs the survivor's own faction; anybody else costs theirs.
    pub(in crate::world) fn anger(&mut self, id: u32) {
        if (!self.in_wave(COMBAT_LINE_OF_FIRE) && !self.in_wave(NPC_AGGRESSION))
            || self.is_hallu_npc_id(id)
        {
            return;
        }
        let Some(npc) = self.npc(id).filter(|n| n.alive() && !n.hostile) else {
            return;
        };
        let ally = self.is_ally(npc);
        let faction = npc.faction.clone();
        if ally {
            // npc::mutiny
            self.lower_standing("your_followers", |shown| Reputation {
                likes: (shown.likes / 2 + 10).max(0),
                respect: shown.respect.saturating_sub(5),
                ..shown
            });
        } else if faction != "no_faction" && faction != "amf" {
            let lower = |n: i16| n.saturating_sub(5).min(-15);
            self.lower_standing(&faction, |shown| Reputation {
                likes: lower(shown.likes),
                respect: lower(shown.respect),
                ..shown
            });
        }
        self.drop_mission_talk(id);
        let since = self.elapsed_moves;
        let npc = self.npc_mut(id);
        npc.duty = Duty::Guard;
        npc.hostile = true;
        npc.features.grudge = Some(Grudge { since });
    }

    /// BN knows one number for each standing: the one the player sees. The
    /// save keeps it without what the missions have earned.
    /// BN `avatar::add_faction_warning`: a theft that was seen costs one
    /// point of liking and of respect.
    pub(in crate::world) fn resent_theft(&mut self, faction: &str) {
        self.lower_standing(faction, |shown| Reputation {
            likes: shown.likes.saturating_sub(1),
            respect: shown.respect.saturating_sub(1),
            ..shown
        });
    }

    fn lower_standing(&mut self, faction: &str, change: impl Fn(Reputation) -> Reputation) {
        let Some(shown) = self.reputation(faction) else {
            return;
        };
        let new = change(shown);
        let state = &mut self.community.as_mut().expect("known standing").state;
        let gain = state
            .events
            .as_ref()
            .and_then(|events| events.standing_gain(faction))
            .unwrap_or(0);
        let store = |n: i16| {
            (i32::from(n).saturating_sub(gain)).clamp(i16::MIN.into(), i16::MAX.into()) as i16
        };
        let base = state.trust_mut(faction);
        base.likes = store(new.likes);
        base.respect = store(new.respect);
    }
}
