//! Fitting belongs to one physical garment. Reinforcement is a single BN
//! wear step below pristine condition and gives the wearer no extra armor.
use super::{Item, World};
use crate::{
    crafting::{Adjustment, Alterations, GarmentSize},
    ArmorStats,
};

fn fitted_encumbrance(value: u16) -> u16 {
    (value / 2).max(value.saturating_sub(10))
}

impl World<'_> {
    /// Report explicit tailoring on a stored garment without making someone
    /// else's equipment available for the survivor's own repair actions.
    pub fn stored_garment_adjustments(&self, id: u64) -> Option<Alterations> {
        self.cargo_item(id)?;
        self.items.alterations.get(&id).copied()
    }

    pub fn garment_adjustments(&self, id: u64) -> Option<Alterations> {
        let kind = self.instance(id)?.kind;
        let mut current = self.adjustments_of(kind, self.items.alterations.get(&id).copied())?;
        // BN reads a resizing mod like the flag of a garment made that size.
        if self.garment_sizing_enabled() && self.in_wave(crate::world::gates::ITEMS_CLOTHING_MODS) {
            let has = |flag| {
                self.item_state(id)
                    .is_some_and(|s| s.clothing_mods.contains(flag))
            };
            if has("resized_small") {
                if current.size != Some(GarmentSize::Undersize) {
                    current.size = Some(GarmentSize::ResizedSmall);
                }
            } else if has("resized_large") && current.size.is_none() {
                current.size = Some(GarmentSize::ResizedLarge);
            }
        }
        Some(current)
    }

    /// The same for a garment that need not be in the inventory.
    fn adjustments_of(&self, kind: Item, altered: Option<Alterations>) -> Option<Alterations> {
        let def = self.item_definition(kind)?;
        // Multi-coverage clothing can still be cut up or recovered by a
        // recipe before the combat model supports wearing it.
        if !matches!(def.kind.as_str(), "ARMOR" | "TOOL_ARMOR") {
            self.armor_stats(kind)?;
        }
        let mut current = altered.unwrap_or_default();
        current.fitted |=
            self.tailoring_enabled() && def.flags.contains("VARSIZE") && def.flags.contains("FIT");
        if self.garment_sizing_enabled() && current.size.is_none() {
            current.size = if def.flags.contains("UNDERSIZE") {
                Some(GarmentSize::Undersize)
            } else if def.flags.contains("resized_small") {
                Some(GarmentSize::ResizedSmall)
            } else if def.flags.contains("OVERSIZE") {
                Some(GarmentSize::Oversize)
            } else if def.flags.contains("resized_large") {
                Some(GarmentSize::ResizedLarge)
            } else {
                None
            };
        }
        Some(current)
    }

    /// BN treats only TINY as a different clothing size. SMALL is still
    /// human-sized for this calculation. Fit precedes the size penalty.
    pub(in crate::world) fn tiny_wearer(&self) -> bool {
        self.garment_sizing_enabled()
            && self.mutations().find_map(|m| m.body_size.as_deref()) == Some("TINY")
    }

    fn garment_encumbrance(&self, base: u16, a: Alterations) -> u16 {
        let fitted = if a.fitted {
            fitted_encumbrance(base)
        } else {
            base
        };
        fitted.saturating_mul(self.size_multiplier(a))
    }

    fn size_multiplier(&self, a: Alterations) -> u16 {
        let small = matches!(
            a.size,
            Some(GarmentSize::Undersize | GarmentSize::ResizedSmall)
        );
        match (self.tiny_wearer(), small) {
            (true, false) => 2,
            (false, true) => 3,
            _ => 1,
        }
    }

    /// Encumbrance penalty for the selected garment and current body.
    /// An unencumbering layer has no size in BN.
    pub fn garment_size_multiplier(&self, id: u64) -> Option<u16> {
        if !self.garment_sizing_enabled() || !self.armor_stats(self.instance(id)?.kind)?.is_sized()
        {
            return None;
        }
        Some(self.size_multiplier(self.garment_adjustments(id)?))
    }

    /// Unlike armor_stats, resolves the actual fitted copy before applying
    /// per-limb attack, stamina, encumbrance and handling penalties.
    pub fn armor_instance_stats(&self, id: u64) -> Option<ArmorStats> {
        let mut stats = self.armor_stats(self.instance(id)?.kind)?;
        stats = self.with_burden(id, stats);
        if self.tailoring_enabled() {
            let adjustments = self.garment_adjustments(id)?;
            stats = stats.map_encumbrance(|n| self.garment_encumbrance(n, adjustments));
        }
        if self.in_wave(crate::world::gates::ITEMS_CLOTHING_MODS) {
            let extra = self.clothing_mod_stats(id).encumbrance.round() as i32;
            if extra != 0 {
                stats = stats.map_encumbrance(|n| (i32::from(n) + extra).max(0) as u16);
            }
        }
        Some(stats)
    }

    /// The same for a garment in cargo.
    pub(in crate::world) fn cargo_armor_stats(&self, id: u64) -> Option<ArmorStats> {
        let kind = self.items.cargo.get(&id)?.kind;
        let mut stats = self.armor_stats(kind)?;
        if self.tailoring_enabled() {
            let altered = self.items.alterations.get(&id).copied();
            stats.encumbrance =
                self.garment_encumbrance(stats.encumbrance, self.adjustments_of(kind, altered)?);
        }
        Some(stats)
    }

    pub(super) fn valid_alterations(&self, kind: Item, damage: u32, a: Alterations) -> bool {
        let Some(def) = self.item_definition(kind) else {
            return false;
        };
        // An accurized gun. BN needs no material for it, and any gun of a
        // save may have negative damage. It has no part in the tailoring rules.
        if def.kind == "GUN" && self.gun_upkeep() {
            return damage == 0 && a.reinforced && !a.fitted && a.size.is_none();
        }
        if !self.tailoring_enabled() {
            return false;
        }
        let variable = def.flags.contains("VARSIZE")
            && !def.flags.contains("FIT")
            && (matches!(def.kind.as_str(), "ARMOR" | "TOOL_ARMOR")
                || self.armor_stats(kind).is_some());
        // A stick is counted by charges, but BN reinforces its stack.
        let sturdy = a.reinforced && self.can_reinforce_weapon(kind);
        (a.fitted || a.reinforced || a.size.is_some())
            && (!def.count_by_charges || (sturdy && !a.fitted && a.size.is_none()))
            && (a.size.is_none()
                || (self.garment_sizing_enabled()
                    && matches!(def.kind.as_str(), "ARMOR" | "TOOL_ARMOR")
                    && (a.size != Some(GarmentSize::Undersize)
                        || (def.flags.contains("VARSIZE") && !def.flags.contains("OVERSIZE")))))
            && (!a.fitted || variable)
            && (!a.reinforced
                || (damage == 0
                    && !def.flags.contains("NO_REPAIR")
                    && (self.armor_stats(kind).is_some() || sturdy)
                    && def.reinforceable
                    && (!variable || a.fitted)
                    && !def.flags.contains("PRIMITIVE_RANGED_WEAPON")))
    }

    /// BN creates variable-size clothing already fitted. NO_RESIZE recipes
    /// carry the fit of the last variable-size component through the craft.
    pub(super) fn craft_fits<'p>(
        &self,
        recipe: &crate::crafting::Recipe,
        parts: impl DoubleEndedIterator<Item = (&'p str, Option<Alterations>)>,
    ) -> bool {
        if !self.tailoring_enabled() {
            return false;
        }
        if !recipe.flags.contains("NO_RESIZE") {
            return true;
        }
        parts
            .rev()
            .find_map(|(id, altered)| {
                let kind = self.map.catalog().item_kind(id)?;
                self.item_definition(kind)?
                    .flags
                    .contains("VARSIZE")
                    .then(|| self.adjustments_of(kind, altered).is_some_and(|a| a.fitted))
            })
            .unwrap_or(true)
    }

    /// BN's nanofabricator sets FIT on a garment of variable size.
    pub(in crate::world) fn fit_new_garment(&mut self, id: u64) {
        let varsize = self
            .instance(id)
            .and_then(|it| self.item_definition(it.kind))
            .is_some_and(|d| d.flags.contains("VARSIZE"));
        if varsize && self.tailoring_enabled() {
            self.fit_products(&[id]);
        }
    }

    /// The same fitting rule applies to byproducts and to variable-size
    /// components taken from an already fitted item.
    pub(super) fn fit_products(&mut self, ids: &[u64]) {
        let fit = Alterations {
            fitted: true,
            ..Alterations::default()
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
        if let Some(action) = self.weapon_adjustment(id) {
            return Some((action, 0, 0));
        }
        if !self.tailoring_enabled() || self.armor_damage(id)? != 0 {
            return None;
        }
        let kind = self.instance(id)?.kind;
        let alterations = self.items.alterations.get(&id).copied().unwrap_or_default();
        let armor = self.armor_stats(kind)?;
        // A split item shows the average, taken after the change per part.
        let shown = |a| {
            armor
                .map_encumbrance(|n| self.garment_encumbrance(n, a))
                .encumbrance
        };
        let effective = self.garment_adjustments(id)?;
        let current = shown(effective);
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
            let after = shown(Alterations {
                fitted: true,
                ..effective
            });
            return Some((Adjustment::Refit, current, after));
        }
        let def = self.item_definition(kind)?;
        if self.garment_sizing_enabled()
            && armor.is_sized()
            && effective.fitted
            && !def.flags.contains("OVERSIZE")
            && !def.flags.contains("UNDERSIZE")
        {
            let change = match (self.tiny_wearer(), effective.size) {
                (true, None) => Some(Adjustment::Downsize),
                (false, Some(GarmentSize::Undersize)) => Some(Adjustment::Upsize),
                _ => None,
            };
            if let Some(action) = change {
                let after = armor.map_encumbrance(fitted_encumbrance).encumbrance;
                return Some((action, current, after));
            }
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

    /// Fitted encumbrance that a tailoring action computes for `id`, including
    /// split armor whose non-zero average can rise when a low portion drops to
    /// zero.
    pub fn tailoring_after(&self, id: u64, action: Adjustment) -> Option<u16> {
        let kind = self.instance(id)?.kind;
        let armor = self.armor_stats(kind)?;
        let effective = self.garment_adjustments(id)?;
        match action {
            Adjustment::Refit => Some(
                armor
                    .map_encumbrance(|n| {
                        self.garment_encumbrance(
                            n,
                            Alterations {
                                fitted: true,
                                ..effective
                            },
                        )
                    })
                    .encumbrance,
            ),
            Adjustment::Downsize | Adjustment::Upsize => {
                Some(armor.map_encumbrance(fitted_encumbrance).encumbrance)
            }
            Adjustment::Reinforce => None,
        }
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
        if !altered.fitted && altered.size.is_none() {
            self.items.alterations.remove(&id);
        }
        wear - 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MapSpec, Point, Wave};
    use serde_json::json;

    /// What: `tailoring_after` returns the exact fitted average for split armor
    /// even when refitting drops a small portion to zero and raises the non-zero
    /// average. Why: `mission/crafting.rs` used to reject `t.after > t.encumbrance`.
    /// How: fit a synthetic split garment with portions `[1, 100]` (avg `50` -> `90`).
    #[test]
    fn split_armor_refit_after_handles_rising_average() {
        let raw = json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2},
            {"type":"material","id":"cotton","name":"cotton","density":1,"specific_heat_liquid":1,"specific_heat_solid":1,"latent_heat":1,"bash_resist":1,"cut_resist":1,"bullet_resist":1,"elec_resist":1,"fire_resist":1,"chip_resist":1},
            {
                "type":"ARMOR",
                "id":"split_odd",
                "name":"split odd",
                "material":["cotton"],
                "volume":"1 L",
                "weight":"100 g",
                "material_thickness":1,
                "flags":["VARSIZE"],
                "armor_portion_data":[
                    {"covers":["arm_l"],"coverage":100,"encumbrance":1},
                    {"covers":["torso"],"coverage":100,"encumbrance":100}
                ]
            }
        ]);
        let dir = std::env::temp_dir().join("crt_b1_split_armor_refit");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("items.json"), raw.to_string()).unwrap();
        let data = crate::Catalog::load_for_mission(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["."],"terrain":{".":"t_floor"}})).unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(crate::Survivor::new(&data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        let kind = data.item_kind("split_odd").unwrap();
        let id = w.give_starting_item(kind).unwrap();
        w.items.workshop = None;
        w.enable_repair_outcomes(1).unwrap();
        w.enable_tailoring_adjustments().unwrap();
        let before = w.armor_instance_stats(id).unwrap().encumbrance;
        let after = w.tailoring_after(id, Adjustment::Refit).unwrap();
        assert_eq!(before, 50);
        assert_eq!(after, 90);
        assert!(after > before);
    }
}
