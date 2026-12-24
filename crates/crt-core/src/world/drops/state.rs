//! Per-stack state (`damage`, `charges`, `contents`, `container`) for live
//! monsters' death drops, stored separately from `Monster::loot` so monster
//! records and older checkpoints remain unchanged.
use std::{collections::BTreeMap, sync::Arc};

use anyhow::Result;

use super::World;
use crate::{
    character::StartingItem,
    mapgen::FoundPiece,
    random::Random,
    world::{gates, items::stays_inside},
    Catalog, MonsterDefinition,
};

/// Dedicated stream so stateful death drops never perturb existing loot or
/// combat RNG draws.
const DEATH_LOOT_STATE_SEED: u64 = 0x646c_7374_6174_6501;

/// Side table mapping `(zone, spawn_index)` to the monster's stateful death
/// drops. Empty for old waves and monsters without death drops.
pub(in crate::world) type DropStates = Arc<BTreeMap<(String, usize), Vec<StartingItem>>>;

fn clamped_damage(world: &World<'_>, data: &Catalog, id: &str, damage: u32) -> Option<u32> {
    if damage == 0 {
        return None;
    }
    let kind = data.item_kind(id)?;
    let def = data.definition_for_item(kind)?;
    if def.count_by_charges {
        return None;
    }
    let max = data
        .combat_durability(kind)
        .or_else(|| def.fist_weapon.filter(|_| world.fist_gear).map(|(_, d)| d))
        .map_or(0, |d| d.max_damage)
        .max(world.armor_profile(kind).map_or(0, |d| d.max_damage))
        .max(world.additional_damage_limit(kind))
        .max(def.pet_armor.as_ref().map_or(0, |a| a.max_damage))
        .max(if world.advanced_gun_mods_enabled() {
            def.gun_durability.map_or(0, |d| d.max_damage)
        } else {
            0
        });
    (max > 0).then(|| damage.min(max))
}

fn convert_piece(
    world: &World<'_>,
    data: &Catalog,
    piece: &FoundPiece,
    out: &mut Vec<StartingItem>,
) {
    let Some(def) = data.item_definition(&piece.id) else {
        return;
    };
    let mut gear = StartingItem {
        id: piece.id.clone(),
        count: 1,
        charges: piece.charges.map(|n| n.min(u32::from(u16::MAX))),
        damage: clamped_damage(world, data, &piece.id, piece.damage),
        ..Default::default()
    };
    if let Some(cell) = def.battery {
        gear.charges = gear.charges.map(|n| n.min(cell.capacity));
    } else if def.tool_capacity > 0 {
        gear.charges = gear.charges.map(|n| n.min(def.tool_capacity));
    }
    if piece.inside.is_empty() {
        out.push(gear);
        return;
    }
    // Single liquid inside a watertight vessel uses StartingItem::container.
    if piece.inside.len() == 1 {
        let child = &piece.inside[0];
        if let (Some(slot), Some(cdef)) = (
            def.container.filter(|s| s.watertight),
            data.item_definition(&child.id)
                .filter(|d| d.liquid && d.count_by_charges),
        ) {
            let charges = child
                .charges
                .unwrap_or(u32::from(cdef.default_charges))
                .min(u32::from(u16::MAX));
            if !def.count_by_charges
                && charges > 0
                && cdef.volume_for(charges as u16) <= slot.capacity_ml
            {
                let mut drink = StartingItem {
                    id: child.id.clone(),
                    count: 1,
                    charges: Some(charges),
                    container: Some(piece.id.clone()),
                    ..Default::default()
                };
                if !slot.seals && def.unseals_into.is_some() {
                    drink.flags.insert("bn_sealed".into());
                }
                out.push(drink);
                return;
            }
        }
    }
    let mut extra = Vec::new();
    for child in &piece.inside {
        let mut converted = Vec::new();
        convert_piece(world, data, child, &mut converted);
        for item in converted {
            let inside = data
                .item_definition(&item.id)
                .is_some_and(|cdef| stays_inside(def, cdef, &item));
            if inside {
                gear.contents.push(item);
            } else {
                extra.push(item);
            }
        }
    }
    out.push(gear);
    out.extend(extra);
}

impl World<'_> {
    /// Roll and attach stateful death drops for a newly spawned monster when
    /// `gates::ITEMS_DEATH_LOOT` is open. Hallucinations never drop loot.
    pub(in crate::world) fn record_drop_state(
        &mut self,
        slot: usize,
        def: &MonsterDefinition,
        seed: u64,
    ) -> Result<()> {
        if !self.in_wave(gates::ITEMS_DEATH_LOOT)
            || def.flags.contains("HALLUCINATION")
            || (def.death_drops.is_none() && def.extra_death_drops.is_empty())
        {
            return Ok(());
        }
        let data = self.map.catalog();
        let pieces = data.death_drop_pieces(def, &mut Random(seed ^ DEATH_LOOT_STATE_SEED))?;
        let mut items = Vec::new();
        for piece in &pieces {
            convert_piece(self, data, piece, &mut items);
        }
        if !items.is_empty() {
            let key = (self.active_zone().to_owned(), slot);
            Arc::make_mut(&mut self.drop_states).insert(key, items);
        }
        Ok(())
    }

    pub(in crate::world) fn drop_state_for(
        &self,
        zone: &str,
        slot: usize,
    ) -> Option<&[StartingItem]> {
        self.drop_states
            .get(&(zone.to_owned(), slot))
            .map(Vec::as_slice)
    }

    pub(in crate::world) fn remove_drop_state(&mut self, zone: &str, slot: usize) {
        if self.drop_states.is_empty() {
            return;
        }
        let key = (zone.to_owned(), slot);
        if self.drop_states.contains_key(&key) {
            Arc::make_mut(&mut self.drop_states).remove(&key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MapSpec, Point, Wave};
    use serde_json::{json, Value};

    const HOME: Point = Point { x: 1, y: 1 };
    const FOE: Point = Point { x: 2, y: 1 };

    fn catalog(records_extra: Vec<Value>) -> Catalog {
        let mut records = vec![
            json!({"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2}),
            json!({
                "type":"ARMOR",
                "id":"test_shirt",
                "name":{"str":"test shirt"},
                "symbol":"[",
                "material":["cotton"],
                "volume":"500 ml",
                "weight":"200 g",
                "coverage":50,
                "covers":["torso"],
                "encumbrance":5,
                "material_thickness":1,
                "damage_states":[0,4]
            }),
            json!({
                "type":"TOOL",
                "id":"test_lamp",
                "name":{"str":"test lamp"},
                "symbol":";",
                "weight":"100 g",
                "volume":"250 ml",
                "max_charges":20,
                "initial_charges":20
            }),
            json!({
                "type":"GENERIC",
                "id":"test_box",
                "name":{"str":"test box"},
                "symbol":"b",
                "weight":"100 g",
                "volume":"1 L",
                "container_data":{"contains":"1 L"}
            }),
            json!({"type":"GENERIC","id":"test_rock","name":{"str":"test rock"},"symbol":"*","weight":"50 g","volume":"50 ml"}),
            json!({"type":"GENERIC","id":"test_clue","name":{"str":"test clue"},"symbol":"?","weight":"10 g","volume":"10 ml","flags":["MISSION_ITEM"]}),
            json!({
                "type":"item_group",
                "id":"styled_drops",
                "subtype":"collection",
                "entries":[
                    {"item":"test_shirt","damage":[2,2]},
                    {"item":"test_lamp","charges":[5,5]},
                    {"item":"test_box","contents-item":["test_rock"]}
                ]
            }),
            json!({
                "type":"item_group",
                "id":"mixed_rates",
                "subtype":"collection",
                "entries":[
                    {"item":"test_rock"},
                    {"item":"test_clue"}
                ]
            }),
            json!({
                "type":"MONSTER",
                "id":"carrier_foe",
                "name":"carrier foe",
                "symbol":"z",
                "hp":10,
                "speed":100,
                "vision_night":3,
                "default_faction":"zombie",
                "melee_dice":1,
                "melee_dice_sides":2,
                "death_drops":"styled_drops"
            }),
            json!({
                "type":"MONSTER",
                "id":"clue_foe",
                "name":"clue foe",
                "symbol":"c",
                "hp":10,
                "speed":100,
                "vision_night":3,
                "default_faction":"zombie",
                "melee_dice":1,
                "melee_dice_sides":2,
                "death_drops":"mixed_rates"
            }),
        ];
        records.extend(records_extra);
        Catalog::from_json(&serde_json::to_string(&records).unwrap()).unwrap()
    }

    fn yard<'a>(data: &'a Catalog, wave: Wave) -> World<'a> {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows": vec!["....."; 5], "fill_ter": "floor"})).unwrap();
        let mut w = World::new(spec.build(data).unwrap(), HOME).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(crate::Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w
    }

    /// Checks that death loot preserves item damage, tool charges, and nested
    /// contents across snapshot save/restore while the monster is alive, and
    /// that pre-wave games omit `drop_state`.
    #[test]
    fn death_loot_keeps_damage_charges_and_contents_and_round_trips() {
        let data = catalog(vec![]);
        let mut w = yard(&data, Wave::CURRENT);
        w.items.native_inventory = true;
        w.spawn_monster(FOE, "carrier_foe").unwrap();
        let slot = w.monsters()[0].slot();
        assert!(w.drop_state_for(w.active_zone(), slot).is_some());

        let snap = w.snapshot().unwrap();
        let raw = serde_json::to_value(&snap).unwrap();
        assert!(
            raw["zones"][0]["monsters"][0]["drop_state"]
                .as_array()
                .is_some_and(|a| !a.is_empty()),
            "live monster snapshot must include drop_state"
        );

        let mut restored = w.clone();
        restored
            .restore_snapshot(&snap, |_| unreachable!())
            .unwrap();
        assert_eq!(
            restored.drop_state_for(restored.active_zone(), slot),
            w.drop_state_for(w.active_zone(), slot)
        );

        // Drop via the same path as death and verify item states on the ground.
        let state = restored
            .drop_state_for(restored.active_zone(), slot)
            .unwrap()
            .to_vec();
        restored
            .drop_monster_items(FOE, &[], &state, &[], &[])
            .unwrap();
        let shirt = restored
            .instances()
            .find(|it| restored.item_id(it.kind) == "test_shirt")
            .expect("dropped shirt");
        assert!(
            restored.armor_damage(shirt.id).unwrap_or(0) > 0,
            "shirt must retain rolled damage"
        );
        let lamp = restored
            .instances()
            .find(|it| restored.item_id(it.kind) == "test_lamp")
            .expect("dropped lamp");
        assert_eq!(restored.tool_charges(lamp.id), Some(5));
        let box_it = restored
            .instances()
            .find(|it| restored.item_id(it.kind) == "test_box")
            .expect("dropped box");
        assert_eq!(
            restored.nested(box_it.id).count(),
            1,
            "box must retain its nested rock"
        );

        // Pre-wave games must never record drop_state.
        let mut old = yard(&data, Wave::of_release("0.209.0").unwrap());
        old.spawn_monster(FOE, "carrier_foe").unwrap();
        let old_raw = serde_json::to_value(old.snapshot().unwrap()).unwrap();
        assert!(old_raw["zones"][0]["monsters"][0]
            .get("drop_state")
            .is_none());
    }

    /// Checks that global `ITEM_SPAWNRATE` filters ordinary death loot while
    /// preserving `MISSION_ITEM` entries unconditionally.
    #[test]
    fn death_loot_applies_spawn_rates_and_keeps_mission_items() {
        let data = catalog(vec![json!({
            "type": "EXTERNAL_OPTION",
            "name": "ITEM_SPAWNRATE",
            "stype": "float",
            "value": 0.0
        })]);
        let mut w = yard(&data, Wave::CURRENT);
        w.spawn_monster(FOE, "clue_foe").unwrap();
        let slot = w.monsters()[0].slot();
        let state = w
            .drop_state_for(w.active_zone(), slot)
            .expect("mission item survives 0.0 spawn rate");
        assert_eq!(state.len(), 1);
        assert_eq!(state[0].id, "test_clue");
    }

    /// Checks that older snapshots without `drop_state` restore cleanly and
    /// that adding `drop_state` to a pre-wave snapshot is rejected.
    #[test]
    fn old_snapshot_without_drop_state_reads_bare_loot_unchanged() {
        let data = catalog(vec![]);
        let mut old = yard(&data, Wave::of_release("0.209.0").unwrap());
        old.spawn_monster(FOE, "carrier_foe").unwrap();
        let snap = old.snapshot().unwrap();
        let mut raw = serde_json::to_value(&snap).unwrap();
        assert!(raw["zones"][0]["monsters"][0].get("drop_state").is_none());

        let mut back = old.clone();
        back.restore_snapshot(&snap, |_| unreachable!()).unwrap();
        assert!(back
            .drop_state_for(back.active_zone(), back.monsters()[0].slot())
            .is_none());

        raw["zones"][0]["monsters"][0]["drop_state"] = serde_json::to_value(vec![StartingItem {
            id: "test_rock".into(),
            count: 1,
            ..Default::default()
        }])
        .unwrap();
        let tampered: crate::WorldSnapshot = serde_json::from_value(raw).unwrap();
        assert!(old
            .clone()
            .restore_snapshot(&tampered, |_| unreachable!())
            .is_err());
    }
}
