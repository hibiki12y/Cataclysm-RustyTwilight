//! BN `Character::recalc_hp` for a resident: the traits of the class change
//! the health of every part. The traits stay out of the save, so a loaded
//! value must be the one that they give.
use super::{features::Feature, Npc, World};
use crate::world::{gates, mutations::Mutations};
use anyhow::ensure;

pub(super) const BUILD: Feature = Feature {
    name: "build",
    wave: gates::NPC_TRAIT_HEALTH,
    check: Some(|case| {
        let saved = case.npc.features.build;
        ensure!(
            // The record of an exchanged body holds the health of somebody else.
            if case.npc.exchanged() {
                saved.map_or(true, |hp| (1..=10_000).contains(&hp))
            } else {
                saved == case.world.trait_health(case.npc)
            },
            "invalid resident health limit"
        );
        Ok(())
    }),
    ..Feature::NONE
};

impl World<'_> {
    /// The health per part with the traits of the class, if they change it.
    fn trait_health(&self, npc: &Npc) -> Option<u16> {
        if !self.in_wave(gates::NPC_TRAIT_HEALTH) || !self.teacher_skills_enabled() {
            return None;
        }
        let data = self.map.catalog();
        let traits = self.class_traits(npc);
        let traits = traits.iter().filter_map(|id| data.mutation(id));
        let body = Mutations::combined_modifiers(traits.map(|m| m.modifiers));
        let plain = npc.plain_hp();
        Some(body.vitality(plain)).filter(|&limit| limit != plain)
    }

    /// Give a resident who has just come into the world the health of its
    /// traits. The rolls need the seed of the residents.
    pub(super) fn settle_build(&mut self, id: u32) {
        let Some(npc) = self.npc(id) else { return };
        let Some(limit) = self.trait_health(npc) else {
            return;
        };
        let npc = self.npc_mut(id);
        let share = u32::from(npc.hp) * u32::from(limit);
        npc.hp = share.div_ceil(u32::from(npc.max_hp())) as u16;
        npc.features.build = Some(limit);
    }

    /// Those who came before the seed was known.
    pub(super) fn settle_builds(&mut self) {
        let ids: Vec<u32> = self.npcs().map(|npc| npc.id).collect();
        ids.into_iter().for_each(|id| self.settle_build(id));
    }
}
