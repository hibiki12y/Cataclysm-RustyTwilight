//! A companion's armor order changes which garment a blow meets first.
//! The dressing record is separate: it explains where each physical item
//! came from and must replay unchanged when loading the resident's gear.

mod dressing;

use super::features::{Case, Feature};
use super::{distance, Npc, RestView, World};
use crate::{world::gates, BodySite, MOVES_PER_TURN};
use anyhow::{ensure, Result};
use std::collections::BTreeSet;

pub(super) const LAYERS: Feature = Feature {
    name: "armor_order",
    wave: gates::NPC_ORDERS,
    check: Some(check),
    ..Feature::NONE
};

fn permutation(worn: &[u64], order: &[u64]) -> bool {
    if worn.len() != order.len() {
        return false;
    }
    let mut remaining: BTreeSet<_> = worn.iter().copied().collect();
    order.iter().all(|id| remaining.remove(id))
}

impl Npc {
    pub(in crate::world) fn worn_ids(&self) -> &[u64] {
        self.gear.as_ref().map_or(&[], |gear| gear.worn.as_slice())
    }

    pub(in crate::world) fn chosen_armor_order(&self) -> Option<&[u64]> {
        self.features.armor_order.as_deref()
    }

    /// A historical body can have lost items since it was captured. Its
    /// own list of worn ids, not today's cargo index, defines its order.
    pub(super) fn valid_armor_order(&self) -> bool {
        self.chosen_armor_order().map_or(true, |order| {
            self.alive() && !order.is_empty() && permutation(self.worn_ids(), order)
        })
    }
}

fn check(case: &Case<'_, '_>) -> Result<()> {
    if let Some(order) = case.npc.chosen_armor_order() {
        ensure!(
            case.world.armor_order_enabled()
                && case.npc.valid_armor_order()
                && order.iter().all(|&id| case.world.cargo_item(id).is_some()),
            "invalid companion armor order"
        );
    }
    Ok(())
}

impl World<'_> {
    /// BN offers this to an awake player ally in the adjacent NPC menu.
    /// Escorts and the body left behind when taking control are ineligible.
    pub fn can_sort_companion_armor(&self, id: u32) -> bool {
        let Some(npc) = self.npc(id) else {
            return false;
        };
        self.hp > 0
            && self.orders_enabled()
            && self.armor_order_enabled()
            && self.is_ally(npc)
            && !self.is_left_body(id)
            && !self.is_hallu_npc(id)
            && npc.zone == self.active_zone()
            && distance(self.player, npc.position) == 1
            && !self.is_riding()
            && !self.boarded_vehicle().is_some_and(|v| v.speed != 0)
            && !self.mutation_powered("SHELL2")
            && !self.vehicle_wall(self.player, npc.position)
            && self.can_see(npc.position)
            && !npc.needs.sleeping
            && !matches!(
                self.companion_rest(id),
                Some(RestView::Lying | RestView::Asleep)
            )
            && !self
                .resident_effects(id)
                .iter()
                .any(|e| matches!(e.id, "sleep" | "lying_down" | "npc_suspend"))
    }

    /// Physical garment ids, inner first. A resident may wear an item
    /// without a modeled armor profile; it still belongs to the permutation.
    pub fn companion_armor_order(&self, id: u32) -> Vec<u64> {
        let Some(npc) = self.npc(id) else {
            return Vec::new();
        };
        if let Some(order) = npc.chosen_armor_order() {
            return order.to_vec();
        }
        self.order_garments(npc.worn_ids().iter().copied(), &[])
    }

    /// Burden on the specified body site of this resident's worn copy.
    pub fn companion_armor_cover(&self, id: u32, item: u64, site: BodySite) -> Option<u32> {
        let npc = self.npc(id)?;
        npc.worn_ids().contains(&item).then_some(())?;
        self.stored_site_cover(item, site, self.companion_is_tiny(npc))
    }

    fn companion_is_tiny(&self, npc: &Npc) -> bool {
        self.garment_sizing_enabled()
            && npc
                .profile()
                .into_iter()
                .flat_map(|p| &p.mutations)
                .filter(|(_, m)| m.current)
                .find_map(|(name, _)| self.map.catalog().mutation(name)?.body_size.as_deref())
                == Some("TINY")
    }

    /// Actual wear for a garment the companion has on.
    pub fn companion_armor_damage(&self, id: u32, item: u64) -> Option<u32> {
        self.npc(id)?.worn_ids().contains(&item).then_some(())?;
        self.cargo_damage(item)
    }

    /// The equip list previews a specific copy in this companion's pockets.
    pub fn companion_carried_armor_damage(&self, id: u32, item: u64) -> Option<u32> {
        let gear = self.npc(id)?.gear.as_ref()?;
        gear.carried.contains(&item).then_some(())?;
        self.armor_profile(self.cargo_item(item)?.kind)?;
        self.cargo_damage(item)
    }

    /// Update the menu's uncommitted draft after taking off or putting on
    /// a garment. Keep each surviving garment once, in the edited order.
    pub fn refreshed_companion_armor_order(&self, id: u32, draft: &[u64]) -> Vec<u64> {
        let Some(npc) = self.npc(id) else {
            return Vec::new();
        };
        self.merge_companion_layers(npc.worn_ids(), draft)
    }

    fn merge_companion_layers(&self, worn: &[u64], chosen: &[u64]) -> Vec<u64> {
        let mut remaining: BTreeSet<_> = worn.iter().copied().collect();
        let kept: Vec<_> = chosen
            .iter()
            .copied()
            .filter(|id| remaining.remove(id))
            .collect();
        self.order_garments(worn.iter().copied(), &kept)
    }

    /// Keep just the non-default order. When an outfit changes, put each
    /// new piece below the first higher layer and drop departed ids.
    pub(super) fn layer_override(&self, worn: &[u64], chosen: &[u64]) -> Option<Vec<u64>> {
        if chosen.is_empty() {
            return None;
        }
        let order = self.merge_companion_layers(worn, chosen);
        let default = self.order_garments(worn.iter().copied(), &[]);
        (order != default).then_some(order)
    }

    pub(super) fn refresh_companion_layers(&mut self, id: u32) {
        let npc = self.resident(id);
        let Some(chosen) = npc.chosen_armor_order() else {
            return;
        };
        let order = self.layer_override(npc.worn_ids(), chosen);
        self.npc_mut(id).remember_armor_order(order);
    }

    /// Both the menu checkpoint and the committed command must name
    /// exactly the live worn items of the same reachable resident.
    pub fn valid_companion_armor_order(&self, id: u32, order: &[u64]) -> bool {
        self.can_sort_companion_armor(id)
            && permutation(self.resident(id).worn_ids(), order)
            && order.iter().all(|&item| self.cargo_item(item).is_some())
    }

    /// Validate the entire draft before committing any movement. The UI
    /// keeps its uncommitted selection separate, including across a reload.
    pub fn set_companion_armor_order(&mut self, id: u32, order: &[u64]) -> Result<()> {
        ensure!(
            self.valid_companion_armor_order(id, order),
            "invalid companion armor order"
        );
        let npc = self.resident(id);
        let order = self.layer_override(npc.worn_ids(), order);
        if order != npc.features.armor_order {
            self.npc_mut(id).remember_armor_order(order);
        }
        Ok(())
    }

    /// BN charges one hundred moves on leaving the NPC armor screen,
    /// including a visit during which the survivor changed nothing.
    pub fn finish_companion_armor(&mut self, id: u32) -> Result<()> {
        ensure!(
            self.can_sort_companion_armor(id),
            "cannot arrange this resident's armor"
        );
        self.advance_time(self.elapsed_cost(MOVES_PER_TURN))
    }
}
