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
    ) || def.tool_capacity > 0
        || def.battery.is_some()
        || !def.weapon_categories.is_empty()
        || def.flags.contains("DURABLE_MELEE")
        || def
            .category
            .as_deref()
            .is_some_and(|c| c == "tools" || c.starts_with("tools_") || c == "weapons")
        || (!matches!(def.kind.as_str(), "COMESTIBLE" | "BOOK" | "GENERIC") && def.cutting > 0)
}

/// Insert one item directly into `items.cargo` at any simulation time without
/// using `give_starting_item` (which fails after `elapsed_moves > 0`).
/// Skips liquids and `NO_DROP` items that require a container.
fn spawn_stored_item(world: &mut World<'_>, kind: Item) -> Result<Option<u64>> {
    if world
        .item_definition(kind)
        .is_some_and(|def| def.liquid || def.flags.contains("NO_DROP"))
    {
        return Ok(None);
    }
    let id = world.insert_items(kind, 1, None)?;
    world.shelve(id);
    Ok(Some(id))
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
                        if let Some(id) = spawn_stored_item(self, kind)? {
                            gear.weapon = Some(id);
                        }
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
                if let Some(id) = spawn_stored_item(self, kind)? {
                    gear.worn.push(id);
                }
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
                if let Some(id) = spawn_stored_item(self, kind)? {
                    gear.carried.push(id);
                }
            }
        }

        let has_any = gear.ids().next().is_some();
        Ok(has_any.then_some(gear))
    }

    #[cfg(test)]
    pub(in crate::world) fn clear_npc_gear(&mut self, id: u32) {
        if let Some(gear) = self.npc_mut(id).gear.take() {
            for item_id in gear.ids() {
                if let Some(batch) = self.items.cargo.remove(&item_id) {
                    if let Some(q) = self.items.quantities.get_mut(&batch.kind) {
                        q.total = q.total.saturating_sub(u32::from(batch.count));
                    }
                    self.items.forget(item_id);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::data, Calendar, Cell, Map, Point, Survivor, Wave};

    /// `spawn_stored_item` must skip liquids/uncontainerized items cleanly
    /// instead of failing mid-game `spawn_npc`.
    #[test]
    fn spawn_stored_item_skips_liquids_cleanly() {
        let data = data();
        let floor = Cell {
            terrain: data.terrain("t_floor").unwrap(),
            furniture: None,
        };
        let mut w = World::new(
            Map::from_cells(data, 3, 3, vec![floor; 9]),
            Point { x: 1, y: 1 },
        )
        .unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 1)
            .unwrap();
        let water = data.item_kind("water").unwrap();
        assert_eq!(spawn_stored_item(&mut w, water).unwrap(), None);
        assert!(w.items.cargo.is_empty());
    }
}
