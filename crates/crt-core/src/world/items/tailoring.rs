//! Fitting belongs to one physical garment. Reinforcement is a single BN
//! wear step below pristine condition and gives the wearer no extra armor.
use super::{Item, World};
use crate::{
    crafting::{Adjustment, Alterations},
    ArmorStats,
};

fn fitted_encumbrance(value: u16) -> u16 {
    (value / 2).max(value.saturating_sub(10))
}

impl World<'_> {
    pub fn garment_adjustments(&self, id: u64) -> Option<Alterations> {
        let item = self.instance(id)?;
        let def = self.item_definition(item.kind)?;
        // Multi-coverage clothing can still be cut up or recovered by a
        // recipe before the combat model supports wearing it.
        if !matches!(def.kind.as_str(), "ARMOR" | "TOOL_ARMOR") {
            self.armor_stats(item.kind)?;
        }
        let mut current = self.items.alterations.get(&id).copied().unwrap_or_default();
        current.fitted |=
            self.tailoring_enabled() && def.flags.contains("VARSIZE") && def.flags.contains("FIT");
        Some(current)
    }

    /// Unlike armor_stats, resolves the actual fitted copy before applying
    /// per-limb attack, stamina, encumbrance and handling penalties.
    pub fn armor_instance_stats(&self, id: u64) -> Option<ArmorStats> {
        let mut stats = self.armor_stats(self.instance(id)?.kind)?;
        if self.tailoring_enabled() && self.garment_adjustments(id)?.fitted {
            stats.encumbrance = fitted_encumbrance(stats.encumbrance);
        }
        Some(stats)
    }

    pub(super) fn valid_alterations(&self, kind: Item, damage: u32, a: Alterations) -> bool {
        if !self.tailoring_enabled() {
            return false;
        }
        let Some(def) = self.item_definition(kind) else {
            return false;
        };
        let variable = def.flags.contains("VARSIZE")
            && !def.flags.contains("FIT")
            && (matches!(def.kind.as_str(), "ARMOR" | "TOOL_ARMOR")
                || self.armor_stats(kind).is_some());
        (a.fitted || a.reinforced)
            && !def.count_by_charges
            && (!a.fitted || variable)
            && (!a.reinforced
                || (damage == 0
                    && !def.flags.contains("NO_REPAIR")
                    && self.armor_stats(kind).is_some()
                    && def.reinforceable
                    && (!variable || a.fitted)
                    && !def.flags.contains("PRIMITIVE_RANGED_WEAPON")))
    }

    /// BN creates variable-size clothing already fitted. NO_RESIZE recipes
    /// carry the fit of the last variable-size component through the craft.
    pub(super) fn craft_fits(
        &self,
        recipe: &crate::crafting::Recipe,
        usage: &crate::crafting::Consumption,
    ) -> bool {
        if !self.tailoring_enabled() {
            return false;
        }
        if !recipe.flags.contains("NO_RESIZE") {
            return true;
        }
        usage
            .components
            .iter()
            .rev()
            .find_map(|c| {
                let def = self.item_definition(self.instance(c.id)?.kind)?;
                def.flags
                    .contains("VARSIZE")
                    .then(|| self.garment_adjustments(c.id).is_some_and(|a| a.fitted))
            })
            .unwrap_or(true)
    }

    /// The same fitting rule applies to byproducts and to variable-size
    /// components taken from an already fitted item.
    pub(super) fn fit_products(&mut self, ids: &[u64]) {
        let fit = Alterations {
            fitted: true,
            reinforced: false,
        };
        for &id in ids {
            if self
                .instance(id)
                .is_some_and(|it| self.valid_alterations(it.kind, 0, fit))
            {
                self.items.isolate(id);
                self.items.alterations.entry(id).or_default().fitted = true;
            }
        }
    }

    pub(super) fn next_adjustment(&self, id: u64) -> Option<(Adjustment, u16, u16)> {
        if !self.tailoring_enabled() || self.armor_damage(id)? != 0 {
            return None;
        }
        let kind = self.instance(id)?.kind;
        let alterations = self.items.alterations.get(&id).copied().unwrap_or_default();
        let current = self.armor_instance_stats(id)?.encumbrance;
        if !alterations.fitted
            && self.valid_alterations(
                kind,
                0,
                Alterations {
                    fitted: true,
                    ..alterations
                },
            )
        {
            return Some((Adjustment::Refit, current, fitted_encumbrance(current)));
        }
        if !alterations.reinforced
            && self.valid_alterations(
                kind,
                0,
                Alterations {
                    reinforced: true,
                    ..alterations
                },
            )
        {
            return Some((Adjustment::Reinforce, current, current));
        }
        None
    }

    pub(in crate::world) fn garment_reinforced(&self, id: u64) -> bool {
        self.items
            .alterations
            .get(&id)
            .is_some_and(|a| a.reinforced)
    }

    pub(in crate::world) fn absorb_reinforcement(&mut self, id: u64, wear: u32) -> u32 {
        let Some(altered) = self.items.alterations.get_mut(&id) else {
            return wear;
        };
        if !altered.reinforced || wear == 0 {
            return wear;
        }
        altered.reinforced = false;
        if !altered.fitted {
            self.items.alterations.remove(&id);
        }
        wear - 1
    }
}
