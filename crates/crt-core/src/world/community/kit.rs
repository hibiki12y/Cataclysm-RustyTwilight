//! Changes to a resident's gear handed between the survivor and a companion
//! (N09). Other packages that add or remove a resident's gear reuse [`Kit`].

use super::super::gates;
use super::features::{Case, Feature};
use super::{Npc, NpcGear, World};
use crate::{Item, Outcome, WearDenial, MOVES_PER_TURN};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const GIVE_COST: u32 = MOVES_PER_TURN;
const TAKE_COST: u32 = MOVES_PER_TURN;
const BASE_CARRY_MG: u64 = 13_000_000;
const STR_CARRY_MG: u64 = 4_000_000;

/// What the player and the resident handed to each other.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Kit {
    /// Starting items the player took.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    gone: BTreeSet<u64>,
    /// Items that arrived later.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub(super) got: BTreeSet<u64>,
    /// The worn layers in dressing order, after the first change of clothes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) worn: Option<Vec<u64>>,
}

impl Kit {
    pub(super) fn is_empty(&self) -> bool {
        self.gone.is_empty() && self.got.is_empty() && self.worn.is_none()
    }

    /// Apply this kit's changes to a starting gear record.
    pub(super) fn apply(&self, gear: &mut NpcGear) {
        let keep = |id: &u64| !self.gone.contains(id);
        gear.weapon = gear.weapon.filter(keep);
        gear.worn.retain(keep);
        gear.carried.retain(keep);
        for &id in &self.got {
            if gear.weapon != Some(id) && !gear.worn.contains(&id) && !gear.carried.contains(&id) {
                gear.carried.push(id);
            }
        }
        if let Some(worn) = &self.worn {
            for id in std::mem::take(&mut gear.worn) {
                if !worn.contains(&id) {
                    gear.carried.push(id);
                }
            }
            gear.carried.retain(|id| !worn.contains(id));
            if gear.weapon.is_some_and(|w| worn.contains(&w)) {
                gear.weapon = None;
            }
            gear.worn = worn.clone();
        }
        gear.carried.sort_unstable();
    }

    /// Record an item leaving the resident (`start_has`: whether the starting gear held it).
    #[allow(dead_code)]
    pub(super) fn lose(&mut self, id: u64, start_has: bool) {
        if !self.got.remove(&id) && start_has {
            self.gone.insert(id);
        }
        if let Some(worn) = &mut self.worn {
            worn.retain(|&w| w != id);
        }
    }

    /// Record an item entering the resident (`start_has`: whether the starting gear held it).
    #[allow(dead_code)]
    pub(super) fn gain(&mut self, id: u64, start_has: bool) {
        if !self.gone.remove(&id) && !start_has {
            self.got.insert(id);
        }
    }
}

impl Npc {
    /// Remove the lost copy from the dressing history. A garment the
    /// survivor supplied was never part of the initial defense record.
    pub(super) fn forget_ruined_garment(&mut self, id: u64) -> bool {
        let Some(kit) = &mut self.features.kit else {
            return false;
        };
        let supplied = kit.got.contains(&id);
        kit.lose(id, false);
        if kit.is_empty() {
            self.features.kit = None;
        }
        supplied
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Handover {
    Carry,
    Wield,
    Wear,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KitRefusal {
    Asleep,
    OutOfReach,
    CannotLetGo,
    Dangerous,
    Temporary,
    NoWeapon,
    WeakerWeapon {
        new: i32,
        held: i32,
    },
    NotClothing,
    NoRoom {
        free_ml: u64,
    },
    TooHeavy,
    HeldFast,
    /// A rule of BN `can_wear` or `can_takeoff`.
    CannotWear(WearDenial),
}

pub(super) const KIT: Feature = Feature {
    name: "kit",
    wave: gates::NPC_ORDERS,
    check: Some(check),
    gear: |npc, gear| {
        if let Some(kit) = &npc.features.kit {
            kit.apply(gear);
        }
    },
    ..Feature::NONE
};

impl Case<'_, '_> {
    fn late_gear(&self) -> bool {
        self.start.is_none() && self.world.in_wave(gates::NPC_STARTING_GEAR)
    }

    /// Earlier outfit rolls saved a sheath's contents in the worn slot, and
    /// whatever else the class lists among its clothes.
    /// Require the actual class declaration and a single original copy.
    /// Traded items must pass the same clothing check as the dressing menu.
    fn original_accessory(&self, id: u64, kind: Item) -> bool {
        if !self.late_gear()
            || self.npc.exchanged()
            || self.npc.template.starts_with(super::random::TEAM)
            || self.npc.template.starts_with("bn_resident_")
            || self.world.holds_solids(id)
            || self.world.cargo_contents(id).is_some()
            || self
                .world
                .item_definition(kind)
                .is_some_and(|d| d.liquid || d.flags.contains("NO_DROP"))
            || !self
                .world
                .cargo_item(id)
                .is_some_and(|item| item.count == 1)
        {
            return false;
        }
        let Some(community) = self.world.community.as_ref() else {
            return false;
        };
        let Some(template) = community.data.templates().get(&self.npc.template) else {
            return false;
        };
        let data = self.world.map.catalog();
        let Some(group) = data
            .npc_class_gear(&template.class)
            .and_then(|g| g.worn_override.as_deref())
        else {
            return false;
        };
        // Pickups and handovers have their own provenance. They neither
        // justify wearing a loose knife nor duplicate an original one.
        let mut added = NpcGear::default();
        (super::survival::SURVIVAL.gear)(self.npc, &mut added);
        (super::fetched::FETCHED.gear)(self.npc, &mut added);
        let acquired = |item| {
            added.carried.contains(&item)
                || self
                    .npc
                    .features
                    .kit
                    .as_ref()
                    .is_some_and(|kit| kit.got.contains(&item))
        };
        if acquired(id) {
            return false;
        }
        let Some(holder) = self.world.outfit_holder(group, kind) else {
            // Three refugees list the blade that they may also wield.
            return data
                .item_groups
                .members(group)
                .is_some_and(|kinds| kinds.iter().any(|k| k == data.item_id(kind)));
        };
        if self.world.scenario_outfits() {
            return false;
        }
        let duplicate = |k| k == kind || k == holder;
        self.npc.equipment_ids().all(|other| {
            other == id
                || acquired(other)
                || !self
                    .world
                    .cargo_item(other)
                    .is_some_and(|it| duplicate(it.kind))
                    && !self.world.nested(other).any(|it| duplicate(it.kind))
        })
    }

    /// Arrivals have no starting inventory to replay. A spent or ruined
    /// copy must have existed, be gone everywhere and have exactly one
    /// loss record, including across residents and across the two causes.
    pub(super) fn late_gear_loss(&self, id: u64) -> bool {
        self.late_gear()
            && (1..=self.world.last_item_id()).contains(&id)
            && self.world.kind_anywhere(id).is_none()
            && !self
                .world
                .npcs()
                .any(|n| n.equipment_ids().any(|held| held == id))
            && !self
                .npc
                .features
                .kit
                .as_ref()
                .is_some_and(|kit| kit.got.contains(&id) || kit.gone.contains(&id))
            && self
                .saved
                .npcs
                .iter()
                .map(|n| {
                    let ruined = n
                        .features
                        .defense
                        .as_ref()
                        .is_some_and(|d| d.ruined.contains(&id));
                    usize::from(ruined) + usize::from(n.spent_gear(id))
                })
                .sum::<usize>()
                == 1
    }
}

fn check(case: &Case<'_, '_>) -> Result<()> {
    let npc = case.npc;
    // An arrival has no immutable starting outfit. Its saved worn list
    // alone cannot turn arbitrary cargo into a garment.
    if case.late_gear() && !npc.exchanged() {
        ensure!(
            npc.worn_ids().iter().all(|&id| case
                .world
                .cargo_item(id)
                .is_some_and(|it| case.world.resident_clothing(it.kind)
                    || case.original_accessory(id, it.kind))),
            "non-armor worn by arriving companion"
        );
    }
    let Some(kit) = &npc.features.kit else {
        return Ok(());
    };
    ensure!(npc.alive() && !kit.is_empty(), "invalid companion kit");
    let (start_ids, start_worn): (BTreeSet<_>, BTreeSet<_>) =
        if let Some(outfit) = case.world.exchanged_outfit(npc) {
            (
                outfit.ids().collect(),
                outfit.worn.iter().copied().collect(),
            )
        } else if let Some(gear) = case.start.and_then(|s| s.gear.as_ref()) {
            (gear.ids().collect(), gear.worn.iter().copied().collect())
        } else if case.late_gear() {
            // The saved gear is the physical inventory of a later arrival.
            // Undo trades to identify the pieces it kept, including any
            // original pair which the class outfit allowed on the same layer.
            let mut ids: BTreeSet<_> = npc.gear.iter().flat_map(NpcGear::ids).collect();
            ensure!(
                kit.worn
                    .as_deref()
                    .map_or(true, |worn| worn == npc.worn_ids())
                    && kit.got.iter().all(|id| ids.remove(id))
                    && kit
                        .gone
                        .iter()
                        .all(|&id| (1..=case.world.last_item_id()).contains(&id) && ids.insert(id)),
                "inconsistent equipment of arriving companion"
            );
            let worn = npc
                .worn_ids()
                .iter()
                .copied()
                .filter(|id| ids.contains(id))
                .collect();
            (ids, worn)
        } else {
            Default::default()
        };
    ensure!(
        kit.gone.iter().all(|id| start_ids.contains(id))
            && kit.got.iter().all(|id| !start_ids.contains(id))
            && kit.gone.is_disjoint(&kit.got),
        "invalid companion kit membership"
    );
    if let Some(worn) = &kit.worn {
        let mut seen = BTreeSet::new();
        let mut kinds = Vec::with_capacity(worn.len());
        for &id in worn {
            ensure!(
                seen.insert(id)
                    && (start_ids.contains(&id) || kit.got.contains(&id))
                    && !kit.gone.contains(&id),
                "invalid worn companion item"
            );
            let item = case
                .world
                .cargo_item(id)
                .ok_or_else(|| anyhow::anyhow!("missing worn companion cargo"))?;
            // A known starting outfit may include accessories without
            // combat stats. A new layer follows the same rule as the menu.
            ensure!(
                case.start
                    .is_some_and(|initial| initial.worn_ids().contains(&id))
                    || case.world.resident_clothing(item.kind)
                    || case.original_accessory(id, item.kind),
                "non-armor worn by companion"
            );
            ensure!(
                start_worn.contains(&id) || case.world.companion_layers_fit(item.kind, &kinds),
                "clashing garments worn by companion"
            );
            kinds.push(item.kind);
        }
    }
    Ok(())
}

impl World<'_> {
    /// BN accessories can be real clothing without a combat profile.
    pub(super) fn resident_clothing(&self, kind: Item) -> bool {
        self.armor_stats(kind).is_some()
            || self.item_definition(kind).is_some_and(|def| {
                matches!(def.kind.as_str(), "ARMOR" | "TOOL_ARMOR")
                    && !def.count_by_charges
                    && !def.liquid
            })
    }

    /// Free volume in ml and free weight in mg for a companion.
    pub fn companion_room(&self, id: u32) -> (u64, u64) {
        let Some(npc) = self.npc(id) else {
            return (0, 0);
        };
        let (storage, carried_vol, total_wt) = self.companion_load(npc);
        let limit = BASE_CARRY_MG.saturating_add(STR_CARRY_MG * u64::from(npc.strength));
        (
            storage.saturating_sub(carried_vol),
            limit.saturating_sub(total_wt),
        )
    }

    pub(super) fn companion_load(&self, npc: &Npc) -> (u64, u64, u64) {
        let Some(gear) = npc.gear.as_ref() else {
            return (0, 0, 0);
        };
        let storage: u64 = gear
            .worn
            .iter()
            .filter_map(|&id| self.item_definition(self.cargo_item(id)?.kind))
            .map(|d| d.storage_ml)
            .sum();
        let mut weight = 0_u64;
        let mut volume = 0_u64;
        for id in gear.ids() {
            let (w, v) = self.cargo_dimensions(id).unwrap_or_default();
            weight = weight.saturating_add(w);
            if gear.carried.contains(&id) {
                volume = volume.saturating_add(v);
            }
        }
        (storage, volume, weight)
    }

    fn is_dangerous(&self, id: u64, kind: Item) -> bool {
        let flagged = |k| {
            self.item_definition(k)
                .is_some_and(|d| d.flags.contains("DANGEROUS"))
        };
        flagged(kind) || self.nested(id).any(|inner| flagged(inner.kind))
    }

    fn check_companion_contact(&self, id: u32) -> std::result::Result<(), KitRefusal> {
        let npc = self.npc(id).ok_or(KitRefusal::OutOfReach)?;
        if !self.orders_enabled()
            || !self.obeys(npc)
            || self.hp == 0
            || npc.zone != self.active_zone()
            || !self.npc_in_reach(npc)
        {
            return Err(KitRefusal::OutOfReach);
        }
        if self.companion_is_asleep(id) {
            return Err(KitRefusal::Asleep);
        }
        Ok(())
    }

    /// Why not, before anything moves.
    pub fn handover(
        &self,
        id: u32,
        item: u64,
        how: Handover,
    ) -> std::result::Result<(), KitRefusal> {
        self.check_companion_contact(id)?;
        let it = self.instance(item).ok_or(KitRefusal::OutOfReach)?;
        if it.position.is_some() {
            return Err(KitRefusal::OutOfReach);
        }
        if !self.can_hand_over(it)
            || self.fuse_burning(item)
            || (it.equipped && !self.can_drop_at(self.player))
        {
            return Err(KitRefusal::CannotLetGo);
        }
        if self.conjured_seconds(item).is_some() {
            return Err(KitRefusal::Temporary);
        }
        if self.is_dangerous(item, it.kind) {
            return Err(KitRefusal::Dangerous);
        }
        let npc = self.npc(id).expect("checked");
        let (item_wt, item_vol) = self.dimensions(it);
        let (storage, carried_vol, total_wt) = self.companion_load(npc);
        let weight_limit = BASE_CARRY_MG.saturating_add(STR_CARRY_MG * u64::from(npc.strength));
        match how {
            Handover::Carry => {
                if carried_vol.saturating_add(item_vol) > storage {
                    return Err(KitRefusal::NoRoom {
                        free_ml: storage.saturating_sub(carried_vol),
                    });
                }
                if total_wt.saturating_add(item_wt) > weight_limit {
                    return Err(KitRefusal::TooHeavy);
                }
            }
            Handover::Wield => {
                let held = npc.gear.as_ref().and_then(|g| g.weapon);
                let new_val = self.resident_weapon_value_of(id, it.kind, self.item_damage(item));
                let held_val = held
                    .and_then(|h| {
                        let c = self.cargo_item(h)?;
                        Some(self.resident_weapon_value_of(
                            id,
                            c.kind,
                            self.cargo_damage(h).unwrap_or(0),
                        ))
                    })
                    .unwrap_or_else(|| self.resident_unarmed_value(id));
                if new_val <= held_val {
                    return Err(KitRefusal::WeakerWeapon {
                        new: new_val.round() as i32,
                        held: held_val.round() as i32,
                    });
                }
            }
            Handover::Wear => {
                let stats = self.armor_stats(it.kind).ok_or(KitRefusal::NotClothing)?;
                let is_splint = self
                    .item_definition(it.kind)
                    .is_some_and(|d| d.flags.contains("SPLINT") || d.id.contains("splint"));
                if is_splint {
                    return Err(KitRefusal::NotClothing);
                }
                let worn_ids = npc.gear.as_ref().map(|g| g.worn.as_slice()).unwrap_or(&[]);
                let mut new_storage = self.item_definition(it.kind).map_or(0u64, |d| d.storage_ml);
                let mut displaced_vol = 0u64;
                if self.in_wave(gates::ITEMS_POWER_ARMOR) {
                    let staying: Vec<_> = worn_ids
                        .iter()
                        .filter_map(|&old| Some(self.cargo_item(old)?.kind))
                        .filter(|&old| !self.garments_clash(old, it.kind, stats))
                        .collect();
                    if let Some(why) = self.wear_denial_over(it.kind, &staying) {
                        return Err(KitRefusal::CannotWear(why));
                    }
                }
                for &old_id in worn_ids {
                    let Some(old_item) = self.cargo_item(old_id) else {
                        continue;
                    };
                    if self.garments_clash(old_item.kind, it.kind, stats) {
                        self.check_companion_takeoff(old_id, worn_ids)?;
                        let (_, v) = self.cargo_dimensions(old_id).unwrap_or_default();
                        displaced_vol = displaced_vol.saturating_add(v);
                    } else if let Some(def) = self.item_definition(old_item.kind) {
                        new_storage = new_storage.saturating_add(def.storage_ml);
                    }
                }
                if carried_vol.saturating_add(displaced_vol) > new_storage {
                    return Err(KitRefusal::NoRoom {
                        free_ml: new_storage.saturating_sub(carried_vol),
                    });
                }
                if total_wt.saturating_add(item_wt) > weight_limit {
                    return Err(KitRefusal::TooHeavy);
                }
            }
        }
        Ok(())
    }

    pub fn give_companion(
        &mut self,
        id: u32,
        item: u64,
        how: Handover,
    ) -> std::result::Result<(), KitRefusal> {
        self.handover(id, item, how)?;
        let mut next = self.clone();
        let it = next.instance(item).expect("checked");
        if it.equipped
            && !matches!(
                next.drop_item(item, it.count, next.player),
                Outcome::Dropped(_)
            )
        {
            return Err(KitRefusal::CannotLetGo);
        }
        if next.store_cargo(item).is_err() {
            return Err(KitRefusal::CannotLetGo);
        }
        *self = next;
        let kind = self.cargo_item(item).expect("stored").kind;
        let held_before = self
            .resident(id)
            .gear
            .as_ref()
            .and_then(|g| g.weapon)
            .is_some();
        let new_worn = if how == Handover::Wear {
            let stats = self.armor_stats(kind).expect("armor");
            let current: Vec<u64> = self
                .resident(id)
                .gear
                .as_ref()
                .map(|g| g.worn.clone())
                .unwrap_or_default();
            let mut next: Vec<u64> = current
                .into_iter()
                .filter(|&old_id| {
                    self.cargo_item(old_id)
                        .map_or(true, |o| !self.garments_clash(o.kind, kind, stats))
                })
                .collect();
            next.push(item);
            Some(next)
        } else {
            None
        };
        let npc = self.npc_mut(id);
        let kit = npc.features.kit.get_or_insert_with(Kit::default);
        let returned = kit.gone.remove(&item);
        if !returned {
            kit.got.insert(item);
        }
        if let Some(worn) = new_worn {
            kit.worn = Some(worn);
        }
        if kit.is_empty() {
            npc.features.kit = None;
        }
        if how == Handover::Wield {
            let debt = if held_before { 30 } else { 15 };
            self.set_resident_grip(id, Some(item), true, debt);
        }
        self.rebuild_companion_gear(id, returned.then_some(item), None);
        let cost = self.elapsed_cost(GIVE_COST);
        let _ = self.advance_time(cost);
        Ok(())
    }

    /// BN applies the same takeoff restrictions when replacing a garment
    /// and when retrieving it directly from the wearer.
    pub(super) fn check_companion_takeoff(
        &self,
        item: u64,
        worn: &[u64],
    ) -> std::result::Result<(), KitRefusal> {
        let kind = self.cargo_item(item).ok_or(KitRefusal::OutOfReach)?.kind;
        let others = worn
            .iter()
            .copied()
            .filter(|&id| id != item)
            .filter_map(|id| Some(self.cargo_item(id)?.kind));
        if self.holds_components(kind, others) {
            return Err(KitRefusal::CannotWear(WearDenial::ComponentsWorn));
        }
        if !self.armor_order_enabled()
            || self
                .item_definition(kind)
                .map_or(true, |d| d.flags.contains("NO_TAKEOFF"))
        {
            return Err(KitRefusal::CannotLetGo);
        }
        Ok(())
    }

    /// Whether an item currently held, carried or worn by `id` can be taken back.
    pub fn companion_can_take(&self, id: u32, item: u64) -> std::result::Result<(), KitRefusal> {
        self.check_companion_contact(id)?;
        let gear = self
            .npc(id)
            .and_then(|n| n.gear.as_ref())
            .ok_or(KitRefusal::HeldFast)?;
        if gear.carried.contains(&item) {
            return Ok(());
        }
        if gear.worn.contains(&item) {
            return self.check_companion_takeoff(item, &gear.worn);
        }
        if gear.weapon == Some(item) {
            let no_unwield = self
                .cargo_item(item)
                .and_then(|c| self.item_definition(c.kind))
                .is_some_and(|d| d.flags.contains("NO_UNWIELD"));
            if no_unwield {
                return Err(KitRefusal::HeldFast);
            }
            return Ok(());
        }
        Err(KitRefusal::OutOfReach)
    }

    pub fn take_from_companion(
        &mut self,
        id: u32,
        item: u64,
    ) -> std::result::Result<(), KitRefusal> {
        self.companion_can_take(id, item)?;
        let was_weapon = self.resident(id).gear.as_ref().and_then(|g| g.weapon) == Some(item);
        let was_worn = self
            .resident(id)
            .gear
            .as_ref()
            .is_some_and(|g| g.worn.contains(&item));
        let worn_left = was_worn.then(|| {
            self.resident(id)
                .gear
                .as_ref()
                .map(|g| {
                    g.worn
                        .iter()
                        .copied()
                        .filter(|&other| other != item)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        });
        let zone = self.active_zone().to_owned();
        let took_found = self.take_survival_found(id, item);
        let npc = self.npc_mut(id);
        if !took_found {
            let kit = npc.features.kit.get_or_insert_with(Kit::default);
            if !kit.got.remove(&item) {
                kit.gone.insert(item);
            }
            if let Some(worn) = worn_left {
                kit.worn = Some(worn);
            }
            if kit.is_empty() {
                npc.features.kit = None;
            }
        }
        if was_weapon {
            self.set_resident_grip(id, None, true, 0);
        }
        self.rebuild_companion_gear(id, None, Some(item));
        self.drop_stored_items(&zone, self.player, std::iter::once(item));
        let _ = self.receive_native_supply(item);
        let cost = self.elapsed_cost(TAKE_COST);
        let _ = self.advance_time(cost);
        Ok(())
    }

    /// Drop a resident's wielded weapon at `pos`, updating `kit` and `combat`
    /// grip state so `restore_community` stays valid.
    pub(super) fn drop_resident_weapon(&mut self, id: u32, pos: crate::Point) -> Option<u64> {
        let npc = self.npc(id)?;
        if !npc.alive() {
            return None;
        }
        let item = npc.gear.as_ref()?.weapon?;
        let zone = npc.zone.clone();
        let took_found = self.take_survival_found(id, item);
        let npc = self.npc_mut(id);
        if !took_found {
            let kit = npc.features.kit.get_or_insert_with(Kit::default);
            if !kit.got.remove(&item) {
                kit.gone.insert(item);
            }
            if kit.is_empty() {
                npc.features.kit = None;
            }
        }
        self.set_resident_grip(id, None, true, 0);
        self.rebuild_companion_gear(id, None, Some(item));
        self.drop_stored_items(&zone, pos, std::iter::once(item));
        Some(item)
    }

    pub(super) fn rebuild_companion_gear(
        &mut self,
        id: u32,
        add: Option<u64>,
        remove: Option<u64>,
    ) {
        let npc = self.resident(id);
        let mut gear = npc.gear.clone().unwrap_or_default();
        if let Some(item) = add {
            if gear.weapon != Some(item)
                && !gear.worn.contains(&item)
                && !gear.carried.contains(&item)
            {
                gear.carried.push(item);
            }
        }
        if let Some(item) = remove {
            if gear.weapon == Some(item) {
                gear.weapon = None;
            }
            gear.worn.retain(|&id| id != item);
            gear.carried.retain(|&id| id != item);
        }
        if let Some(kit) = &npc.features.kit {
            kit.apply(&mut gear);
        }
        Self::regrip_gear(npc, &mut gear);
        npc.order_survival_pickups(&mut gear);
        let any = gear.ids().next().is_some();
        self.npc_mut(id).gear = any.then_some(gear);
        self.refresh_companion_layers(id);
        self.put_away_resident_drinks(id);
    }
}
