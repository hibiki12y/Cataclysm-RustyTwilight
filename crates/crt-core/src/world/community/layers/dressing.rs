//! BN's armor screen changes the companion's own clothing. Only leaving
//! the menu costs the survivor time, while each change costs the wearer.

use super::{Npc, World};
use crate::world::{injuries::splints::SPLINT_OFF_MOVES, items::has_flag};
use crate::{ArmorLayer, BodyPart, BodySite, Item, Side};
use anyhow::{ensure, Context, Result};

enum Destination {
    Inventory,
    Ground,
}

impl World<'_> {
    fn companion_takeoff_destination(&self, id: u32, item: u64) -> Option<Destination> {
        if !self.can_sort_companion_armor(id) {
            return None;
        }
        let npc = self.resident(id);
        let worn = npc.worn_ids();
        worn.contains(&item).then_some(())?;
        self.check_companion_takeoff(item, worn).ok()?;
        let (storage, carried, _) = self.companion_load(npc);
        let pockets = self
            .item_definition(self.cargo_item(item)?.kind)?
            .storage_ml;
        let (_, volume) = self.cargo_dimensions(item)?;
        if carried.saturating_add(volume) <= storage.saturating_sub(pockets) {
            Some(Destination::Inventory)
        } else {
            self.can_drop_at(npc.position)
                .then_some(Destination::Ground)
        }
    }

    /// Whether the selected copy can come off, including a possible drop.
    pub fn can_remove_companion_armor(&self, id: u32, item: u64) -> bool {
        self.companion_takeoff_destination(id, item).is_some()
    }

    /// Keep the copy in the wearer's remaining pockets, or drop it on
    /// their own square. Neither path hands anything to the survivor.
    pub fn remove_companion_armor(&mut self, id: u32, item: u64) -> Result<()> {
        let destination = self
            .companion_takeoff_destination(id, item)
            .context("cannot take off this companion garment")?;
        match destination {
            Destination::Inventory => {
                let mut worn = self.resident(id).worn_ids().to_vec();
                worn.retain(|&other| other != item);
                self.npc_mut(id)
                    .features
                    .kit
                    .get_or_insert_with(Default::default)
                    .worn = Some(worn);
                self.rebuild_companion_gear(id, None, None);
            }
            Destination::Ground => {
                let npc = self.npc_mut(id);
                let (zone, position) = (npc.zone.clone(), npc.position);
                let kit = npc.features.kit.get_or_insert_with(Default::default);
                kit.lose(item, true);
                if kit.is_empty() {
                    npc.features.kit = None;
                }
                self.rebuild_companion_gear(id, None, Some(item));
                self.drop_stored_items(&zone, position, std::iter::once(item));
            }
        }
        self.spend_moves(id, SPLINT_OFF_MOVES);
        Ok(())
    }

    /// In the armor menu the candidate must already be in this resident's
    /// inventory. Dressing here never silently takes a different garment off.
    pub fn can_wear_companion_armor(&self, id: u32, item: u64) -> bool {
        if !self.can_sort_companion_armor(id) {
            return false;
        }
        let npc = self.resident(id);
        let Some(gear) = npc.gear.as_ref().filter(|g| g.carried.contains(&item)) else {
            return false;
        };
        let Some(kind) = self.cargo_item(item).map(|it| it.kind) else {
            return false;
        };
        let Some(def) = self.item_definition(kind) else {
            return false;
        };
        if !self.resident_clothing(kind)
            || def.has_flag("SPLINT")
            || def.splint.is_some()
            || def.has_flag("FLOTATION")
                && self
                    .map
                    .at(npc.position)
                    .is_some_and(|c| has_flag(c, "WATER_CUBE"))
        {
            return false;
        }
        let worn: Vec<_> = gear
            .worn
            .iter()
            .filter_map(|&other| Some(self.cargo_item(other)?.kind))
            .collect();
        if worn.len() != gear.worn.len()
            || !self.companion_layers_fit(kind, &worn)
            || self.wear_denial_over(kind, &worn).is_some()
        {
            return false;
        }
        if def.has_flag("RESTRICT_HANDS")
            && ([BodyPart::ArmL, BodyPart::ArmR]
                .into_iter()
                .any(|part| npc.part_hp(part) <= npc.part_max(part) / 8)
                || npc
                    .profile()
                    .and_then(|p| p.mutations.get("SHELL2"))
                    .is_some_and(|m| m.active)
                || worn.iter().any(|&old| {
                    self.item_definition(old)
                        .is_some_and(|d| d.has_flag("RESTRICT_HANDS"))
                })
                || gear
                    .weapon
                    .is_some_and(|weapon| self.companion_needs_both_hands(npc, weapon)))
        {
            return false;
        }
        self.companion_garment_fits(npc, item, kind)
    }

    /// BN permits two ordinary garments on the same layer. The player's
    /// automatic change of clothes can replace overlapping footwear, but
    /// the companion's armor menu always keeps the existing pair on.
    pub(in crate::world::community) fn companion_layers_fit(
        &self,
        kind: Item,
        worn: &[Item],
    ) -> bool {
        let Some(def) = self.item_definition(kind) else {
            return false;
        };
        let same = worn.iter().filter(|&&old| old == kind).count();
        if same >= 2 || same > 0 && def.has_flag("ONLY_ONE") {
            return false;
        }
        let Some(new) = self.armor_stats(kind) else {
            return true;
        };
        let free = ["BELTED", "PERSONAL", "AURA", "SEMITANGIBLE", "SKINTIGHT"];
        if free.iter().any(|flag| def.has_flag(flag))
            || def.has_flag("OVERSIZE") && def.has_flag("OUTER")
            || def.has_flag("POWERARMOR_PLATING")
        {
            return true;
        }
        !worn.iter().any(|&old| {
            let Some(on) = self.armor_stats(old) else {
                return false;
            };
            [Side::Left, Side::Right]
                .into_iter()
                .any(|side| new.covers_foot(side) && on.covers_foot(side))
                && self
                    .item_definition(old)
                    .is_some_and(|d| !free.iter().any(|flag| d.has_flag(flag)))
        })
    }

    /// Check the wearer's mutations and the BN limits on rigid helmets
    /// and soft headgear, using the actual stored copy for fit and size.
    fn companion_garment_fits(&self, npc: &Npc, item: u64, kind: Item) -> bool {
        let def = self.item_definition(kind).expect("checked garment");
        if def.has_flag("SEMITANGIBLE") {
            return true;
        }
        let tiny = self.companion_is_tiny(npc);
        let cover = |site| self.stored_site_cover(item, site, tiny);
        let head = cover(BodySite::Head);
        for (name, state) in npc.profile().into_iter().flat_map(|p| &p.mutations) {
            if !state.current {
                continue;
            }
            if head.is_some()
                && matches!(name.as_str(), "HORNS_POINTED" | "ANTENNAE" | "ANTLERS")
                && !["wool", "cotton", "nomex", "leather"]
                    .iter()
                    .any(|&m| def.materials.contains(m))
            {
                return false;
            }
            let Some(mutation) = self.map.catalog().mutation(name) else {
                continue;
            };
            let limits = &mutation.limits;
            if !limits.allowed_items.is_disjoint(&def.flags)
                || !BodySite::ALL
                    .into_iter()
                    .any(|site| limits.restricts_gear.contains(site.id()) && cover(site).is_some())
            {
                continue;
            }
            if def.has_flag("OVERSIZE") || def.has_flag("resized_large") {
                if limits.allowed_items_only {
                    return false;
                }
            } else if !(limits.allow_soft_gear
                && (def.soft || self.split_armor(kind).is_some_and(|s| s.soft)))
            {
                return false;
            }
        }
        let Some(mut cloth) = head else {
            return true;
        };
        let soft = |d: &crate::catalog::ItemDefinition| {
            d.has_flag("HELMET_COMPAT") || d.has_flag("SKINTIGHT")
        };
        let rigid = |d: &crate::catalog::ItemDefinition| {
            !soft(d)
                && !["PERSONAL", "AURA", "SEMITANGIBLE", "OVERSIZE"]
                    .iter()
                    .any(|flag| d.has_flag(flag))
        };
        for &other in npc.worn_ids() {
            let Some(burden) = self.stored_site_cover(other, BodySite::Head, tiny) else {
                continue;
            };
            let old = self
                .item_definition(self.cargo_item(other).expect("checked outfit").kind)
                .expect("stored garment");
            if rigid(def) && !self.power_piece(kind) && rigid(old) {
                return false;
            }
            if soft(old) && !old.has_flag("SEMITANGIBLE") {
                cloth = cloth.saturating_add(burden);
            }
        }
        !soft(def) || cloth <= 40
    }

    fn companion_needs_both_hands(&self, npc: &Npc, item: u64) -> bool {
        self.cargo_item(item)
            .and_then(|it| self.item_definition(it.kind))
            .is_some_and(|d| d.has_flag("ALWAYS_TWOHAND"))
            || self
                .cargo_dimensions(item)
                .is_some_and(|(weight, _)| weight / 113_000 > u64::from(npc.strength) * 4)
    }

    /// BN Character::item_handling_cost and item_wear_cost. The survivor's
    /// strength, hands, clothing and effects do not enter either calculation.
    fn companion_wear_moves(&self, npc: &Npc, item: u64) -> u32 {
        let tiny = self.companion_is_tiny(npc);
        let hand = |site| {
            npc.worn_ids()
                .iter()
                .filter_map(|&id| self.stored_site_cover(id, site, tiny))
                .sum::<u32>()
        };
        let (left, right) = (hand(BodySite::HandL), hand(BodySite::HandR));
        let hands = if self.companion_needs_both_hands(npc, item) {
            left.saturating_add(right)
        } else {
            left.min(right)
        };
        let weapon = npc
            .gear
            .as_ref()
            .and_then(|g| g.weapon)
            .and_then(|id| self.cargo_item(id));
        let penalty = if weapon.is_some_and(|it| self.item_id(it.kind) == "e_handcuffs") {
            4
        } else if self
            .resident_effects(npc.id)
            .iter()
            .any(|effect| effect.id == "grabbed")
        {
            2
        } else {
            1
        };
        let (_, volume) = self.cargo_dimensions(item).expect("checked garment");
        let handling = (100 + (volume / 20).min(200) as u32) * penalty;
        let moves = f64::from(handling.saturating_add(hands).min(400));
        let kind = self.cargo_item(item).expect("checked garment").kind;
        let moves = match self.armor_profile(kind).map(|p| p.layer) {
            Some(ArmorLayer::Underwear) => moves * 1.5,
            Some(ArmorLayer::Waist | ArmorLayer::Outer) => moves / 1.5,
            Some(ArmorLayer::Belted) => moves / 2.,
            _ => moves,
        };
        let (sum, count) = BodySite::ALL
            .into_iter()
            .filter_map(|site| self.stored_site_cover(item, site, tiny))
            .filter(|&value| value > 0)
            .fold((0, 0), |(sum, count), value| (sum + value, count + 1));
        (moves * (f64::from(sum / count.max(1)) / 10.).max(1.)) as u32
    }

    /// Keep production, save replay and control swaps on the same dressing
    /// record. Newly fetched copies become part of the kit exactly once.
    pub fn wear_companion_armor(&mut self, id: u32, item: u64) -> Result<()> {
        ensure!(
            self.can_wear_companion_armor(id, item),
            "cannot wear this companion garment"
        );
        let cost = self.companion_wear_moves(self.resident(id), item);
        let mut worn = self.resident(id).worn_ids().to_vec();
        worn.push(item);
        let acquired = self.take_fetched(id, item) || self.take_survival_found(id, item);
        let kit = self
            .npc_mut(id)
            .features
            .kit
            .get_or_insert_with(Default::default);
        if acquired {
            kit.gain(item, false);
        }
        kit.worn = Some(worn);
        self.rebuild_companion_gear(id, None, None);
        self.spend_moves(id, cost);
        Ok(())
    }
}
