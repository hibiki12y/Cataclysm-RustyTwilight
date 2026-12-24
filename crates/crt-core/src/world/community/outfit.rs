//! Starting outfits for newly spawned residents (`N08:gear`) and item
//! classification for imported resident inventories (`N04:gear`).
//!
//! Reuses [`NpcGear`] (`weapon`, `worn`, `carried`) and `community/kit.rs`
//! directly — no second equipment slot table is introduced.
//!
//! All spawning rolls use a dedicated RNG stream derived from `(seed, id)` so
//! existing NPC strength, shop stock and restock streams never shift.
use anyhow::Result;

use super::{super::gates, NpcGear, World};
use crate::{catalog::ItemDefinition, random::Random, Item};

/// Dedicated tag mixed into the outfit RNG stream.
const OUTFIT_TAG: u64 = 0x6f75_7466_6974_5f31;

/// BN `starting_clothes` default slot groups (in BN order).
const CLOTHING_SLOTS: &[&str] = &[
    "pants",
    "shirt",
    "underwear_top",
    "underwear_bottom",
    "underwear_feet",
    "shoes",
    "gloves",
    "coat",
    "vest",
    "masks",
    "glasses",
    "hat",
    "scarf",
    "storage",
    "holster",
    "belt",
    "wrist",
    "extra",
];

/// BN fallback weapon categories when a class has no `weapon_override`.
const WEAPON_FALLBACK_GROUPS: &[&str] = &[
    "npc_melee",
    "npc_pistol",
    "npc_rifle",
    "npc_shotgun",
    "npc_smg",
    "npc_gun",
];

/// True when an imported resident item is a weapon, ammo, or tool that must
/// stay in the resident's physical `NpcGear.carried` instead of being turned
/// into abstract trader `stock`.
pub(in crate::world) fn is_resident_gear(def: &ItemDefinition) -> bool {
    matches!(
        def.kind.as_str(),
        "GUN" | "AMMO" | "TOOL" | "TOOLMOD" | "MAGAZINE" | "COMESTIBLE_TOOL"
    ) || def.bashing > 0
        || def.cutting > 0
        || def.tool_capacity > 0
        || def.battery.is_some()
        || !def.uses.is_empty()
}

fn spawn_stored_item(world: &mut World<'_>, kind: Item) -> Result<u64> {
    let id = world.give_starting_item(kind)?;
    world.store_cargo(id)?;
    Ok(id)
}

fn pick_group(world: &World<'_>, class_id: &str, slot: &str) -> Option<String> {
    let groups = &world.map.catalog().item_groups;
    let specific = format!("{class_id}_{slot}");
    if groups.contains(&specific) {
        return Some(specific);
    }
    let generic = if slot == "glasses" {
        "npc_eyes".to_owned()
    } else {
        format!("npc_{slot}")
    };
    groups.contains(&generic).then_some(generic)
}

impl World<'_> {
    /// Roll a newly spawned resident's starting weapon, worn clothes and
    /// carried items under `gates::NPC_STARTING_GEAR`.
    ///
    /// Returns `Ok(None)` for older waves or when the class groups produce no
    /// items. Never touches `npc.stock` or existing spawn/shop RNG streams.
    pub(super) fn roll_npc_outfit(
        &mut self,
        class_id: &str,
        npc_id: u32,
        seed: u64,
    ) -> Result<Option<NpcGear>> {
        if !self.in_wave(gates::NPC_STARTING_GEAR) {
            return Ok(None);
        }
        let mut rolls = Random(seed ^ OUTFIT_TAG ^ u64::from(npc_id));
        let overrides = self.map.catalog().npc_class_gear(class_id).cloned();
        let mut gear = NpcGear::default();

        // 1. Weapon (`weapon_override` or BN fallback category group).
        let weapon_group = overrides
            .as_ref()
            .and_then(|o| o.weapon_override.clone())
            .or_else(|| {
                let groups = &self.map.catalog().item_groups;
                WEAPON_FALLBACK_GROUPS
                    .iter()
                    .find(|g| groups.contains(g))
                    .map(|g| (*g).to_owned())
            });
        if let Some(group) = weapon_group.filter(|g| g != "EMPTY_GROUP") {
            if self.map.catalog().item_groups.contains(&group) {
                let dropped = self
                    .map
                    .catalog()
                    .roll_death_drops(Some(&group), &[], &mut rolls)?;
                if let Some((item_id, _)) = dropped.into_iter().next() {
                    if let Some(kind) = self.map.catalog().item_kind(&item_id) {
                        let id = spawn_stored_item(self, kind)?;
                        gear.weapon = Some(id);
                    }
                }
            }
        }

        // 2. Worn clothing (`worn_override` or standard BN clothing slots).
        let worn_group = overrides.as_ref().and_then(|o| o.worn_override.clone());
        let mut worn_items: Vec<String> = Vec::new();
        if let Some(group) = worn_group {
            if group != "EMPTY_GROUP" && self.map.catalog().item_groups.contains(&group) {
                for (item_id, count) in
                    self.map
                        .catalog()
                        .roll_death_drops(Some(&group), &[], &mut rolls)?
                {
                    for _ in 0..count.min(4) {
                        worn_items.push(item_id.clone());
                    }
                }
            }
        } else {
            for slot in CLOTHING_SLOTS {
                let Some(group) = pick_group(self, class_id, slot) else {
                    continue;
                };
                let rolled = self
                    .map
                    .catalog()
                    .roll_death_drops(Some(&group), &[], &mut rolls)?;
                if let Some((item_id, _)) = rolled.into_iter().next() {
                    worn_items.push(item_id);
                }
            }
        }
        for item_id in worn_items {
            if let Some(kind) = self.map.catalog().item_kind(&item_id) {
                let id = spawn_stored_item(self, kind)?;
                gear.worn.push(id);
            }
        }

        // 3. Carried items (`carry_override` or default lighter).
        let carry_group = overrides.as_ref().and_then(|o| o.carry_override.clone());
        let mut carry_items: Vec<String> = Vec::new();
        if let Some(group) = carry_group {
            if group != "EMPTY_GROUP" && self.map.catalog().item_groups.contains(&group) {
                for (item_id, count) in
                    self.map
                        .catalog()
                        .roll_death_drops(Some(&group), &[], &mut rolls)?
                {
                    for _ in 0..count.min(8) {
                        carry_items.push(item_id.clone());
                    }
                }
            }
        } else if self.map.catalog().item_kind("lighter").is_some() {
            carry_items.push("lighter".to_owned());
        }
        for item_id in carry_items {
            if let Some(kind) = self.map.catalog().item_kind(&item_id) {
                let id = spawn_stored_item(self, kind)?;
                gear.carried.push(id);
            }
        }

        let has_any = gear.ids().next().is_some();
        Ok(has_any.then_some(gear))
    }
}
