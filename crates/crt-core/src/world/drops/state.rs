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

fn max_damage_for(world: &World<'_>, data: &Catalog, kind: crate::Item) -> u32 {
    let Some(def) = data.definition_for_item(kind) else {
        return 0;
    };
    if def.count_by_charges {
        return 0;
    }
    data.combat_durability(kind)
        .or_else(|| def.fist_weapon.filter(|_| world.fist_gear).map(|(_, d)| d))
        .map_or(0, |d| d.max_damage)
        .max(world.armor_profile(kind).map_or(0, |d| d.max_damage))
        .max(world.additional_damage_limit(kind))
        .max(def.pet_armor.as_ref().map_or(0, |a| a.max_damage))
        .max(if world.advanced_gun_mods_enabled() {
            def.gun_durability.map_or(0, |d| d.max_damage)
        } else {
            0
        })
}

fn clamped_damage(world: &World<'_>, data: &Catalog, id: &str, damage: u32) -> Option<u32> {
    if damage == 0 {
        return None;
    }
    let kind = data.item_kind(id)?;
    let max = max_damage_for(world, data, kind);
    (max > 0).then(|| damage.min(max))
}

fn validate_item(world: &World<'_>, data: &Catalog, item: &StartingItem, depth: u8) -> Result<()> {
    anyhow::ensure!(depth < 32, "death loot nesting too deep");
    let kind = data
        .item_kind(&item.id)
        .ok_or_else(|| anyhow::anyhow!("unknown death loot item {}", item.id))?;
    let def = data
        .definition_for_item(kind)
        .ok_or_else(|| anyhow::anyhow!("missing death loot definition {}", item.id))?;
    anyhow::ensure!(
        (1..=u32::from(u16::MAX)).contains(&item.count),
        "invalid death loot count for {}",
        item.id
    );
    if let Some(damage) = item.damage {
        let max = max_damage_for(world, data, kind);
        anyhow::ensure!(
            max > 0 && (1..=max).contains(&damage),
            "invalid death loot damage for {}",
            item.id
        );
    }
    if let Some(charges) = item.charges {
        anyhow::ensure!(
            charges <= u32::from(u16::MAX),
            "invalid death loot charges for {}",
            item.id
        );
        if let Some(cell) = def.battery {
            anyhow::ensure!(charges <= cell.capacity, "death loot battery over capacity");
        } else if def.tool_capacity > 0 {
            anyhow::ensure!(
                charges <= def.tool_capacity,
                "death loot tool over capacity"
            );
        }
    }
    if let Some(container) = &item.container {
        let vessel = data
            .item_kind(container)
            .and_then(|k| data.definition_for_item(k))
            .ok_or_else(|| anyhow::anyhow!("unknown death loot container {container}"))?;
        anyhow::ensure!(
            vessel.container.is_some_and(|s| s.watertight) && def.liquid && def.count_by_charges,
            "invalid death loot container {container}"
        );
    }
    for child in &item.contents {
        validate_item(world, data, child, depth + 1)?;
    }
    Ok(())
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
        // Always record an entry for monsters with death drops under
        // ITEMS_DEATH_LOOT, even when filtered to empty by spawn rates, so
        // death does not fall back to the unfiltered legacy `actor.loot`.
        let key = (self.active_zone().to_owned(), slot);
        Arc::make_mut(&mut self.drop_states).insert(key, items);
        Ok(())
    }

    /// Validate deserialized `drop_state` items before restoring into a live
    /// or contained monster.
    pub(in crate::world) fn validate_drop_state(&self, items: &[StartingItem]) -> Result<()> {
        let data = self.map.catalog();
        for item in items {
            validate_item(self, data, item, 0)?;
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

    pub(in crate::world) fn move_drop_state(
        &mut self,
        from_zone: &str,
        from_slot: usize,
        to_zone: &str,
        to_slot: usize,
    ) {
        move_drop_state(
            &mut self.drop_states,
            from_zone,
            from_slot,
            to_zone,
            to_slot,
        );
    }

    /// Move death-drop states recorded on a freshly built zone world into this
    /// campaign under `zone`.
    pub(in crate::world) fn adopt_drop_states(&mut self, from: &World<'_>, zone: &str) {
        if from.drop_states.is_empty() {
            return;
        }
        let dst = Arc::make_mut(&mut self.drop_states);
        for ((_, slot), items) in from.drop_states.iter() {
            dst.insert((zone.to_owned(), *slot), items.clone());
        }
    }
}

/// Rekey a monster's stateful death drops when it migrates between zones or
/// slots, avoiding stale entries at the old key.
pub(in crate::world) fn move_drop_state(
    drop_states: &mut DropStates,
    from_zone: &str,
    from_slot: usize,
    to_zone: &str,
    to_slot: usize,
) {
    if drop_states.is_empty() || (from_zone == to_zone && from_slot == to_slot) {
        return;
    }
    let old_key = (from_zone.to_owned(), from_slot);
    if !drop_states.contains_key(&old_key) {
        return;
    }
    let states = Arc::make_mut(drop_states);
    if let Some(items) = states.remove(&old_key) {
        states.insert((to_zone.to_owned(), to_slot), items);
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

        // A monster with only non-mission items records `Some([])` so killing
        // it drops nothing instead of falling back to unfiltered `actor.loot`.
        w.spawn_monster(Point { x: 3, y: 1 }, "carrier_foe")
            .unwrap();
        let non_mission_slot = w
            .monsters()
            .iter()
            .find(|m| m.kind.id() == "carrier_foe")
            .unwrap()
            .slot();
        assert_eq!(
            w.drop_state_for(w.active_zone(), non_mission_slot),
            Some(&[][..])
        );
        let snap = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let carrier_json = snap["zones"][0]["monsters"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["slot"] == non_mission_slot)
            .unwrap();
        assert_eq!(carrier_json["drop_state"], json!([]));
        let idx = w
            .monsters()
            .iter()
            .position(|m| m.slot() == non_mission_slot)
            .unwrap();
        assert!(w.kill_monster(idx));
        assert!(
            w.instances()
                .all(|it| it.position != Some(Point { x: 3, y: 1 })),
            "filtered-empty death loot must not fall back to actor.loot"
        );
    }

    /// Checks that tampered `drop_state` entries (unknown id, zero count, or
    /// invalid damage) are rejected during `restore_snapshot`.
    #[test]
    fn tampered_drop_state_is_rejected_on_restore() {
        let data = catalog(vec![]);
        let mut w = yard(&data, Wave::CURRENT);
        w.spawn_monster(FOE, "carrier_foe").unwrap();
        let base = serde_json::to_value(w.snapshot().unwrap()).unwrap();

        for bad in [
            vec![StartingItem {
                id: "no_such_item".into(),
                count: 1,
                ..Default::default()
            }],
            vec![StartingItem {
                id: "test_rock".into(),
                count: 0,
                ..Default::default()
            }],
            vec![StartingItem {
                id: "test_shirt".into(),
                count: 1,
                damage: Some(99),
                ..Default::default()
            }],
        ] {
            let mut copy = base.clone();
            copy["zones"][0]["monsters"][0]["drop_state"] = serde_json::to_value(&bad).unwrap();
            let tampered: crate::WorldSnapshot = serde_json::from_value(copy).unwrap();
            assert!(
                w.clone()
                    .restore_snapshot(&tampered, |_| unreachable!())
                    .is_err(),
                "tampered drop_state must be rejected: {bad:?}"
            );
        }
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

    /// Checks that non-liquid canned solid death drops (`can_beans` in `can_medium`)
    /// remain sealed and fresh past Week 2 on `Wave::CURRENT`, unseal fresh into
    /// `can_medium_unsealed`, and then rot normally — while `0.209.0` leaves them unsealed.
    #[test]
    fn canned_solid_death_drop_stays_sealed_past_week_two_and_unseals_fresh() {
        let data = catalog(vec![
            json!({
                "type": "CONTAINER",
                "id": "can_medium",
                "name": {"str": "medium tin can"},
                "symbol": ")",
                "weight": "50 g",
                "volume": "500 ml",
                "contains": "500 ml",
                "watertight": true,
                "seals": false,
                "preserves": true,
                "unseals_into": "can_medium_unsealed"
            }),
            json!({
                "type": "CONTAINER",
                "id": "can_medium_unsealed",
                "name": {"str": "medium tin can (opened)"},
                "symbol": ")",
                "weight": "50 g",
                "volume": "500 ml",
                "contains": "500 ml",
                "watertight": true,
                "seals": false,
                "preserves": false
            }),
            json!({
                "type": "COMESTIBLE",
                "id": "can_beans",
                "name": {"str": "pork and beans"},
                "symbol": "%",
                "comestible_type": "FOOD",
                "calories": 300,
                "weight": "100 g",
                "volume": "250 ml",
                "charges": 2,
                "container": "can_medium",
                "spoils_in": "2 days"
            }),
            json!({
                "type": "COMESTIBLE",
                "id": "ration",
                "name": {"str": "survival ration"},
                "symbol": "%",
                "comestible_type": "FOOD",
                "calories": 500,
                "quench": 100,
                "weight": "50 g",
                "volume": "50 ml",
                "flags": ["NO_BLOAT"],
                "spoils_in": 0
            }),
            json!({
                "type": "item_group",
                "id": "canned_drops",
                "subtype": "collection",
                "entries": [{"item": "can_beans"}]
            }),
            json!({
                "type": "MONSTER",
                "id": "pantry_foe",
                "name": "pantry foe",
                "symbol": "z",
                "hp": 10,
                "speed": 100,
                "vision_night": 3,
                "default_faction": "zombie",
                "melee_dice": 1,
                "melee_dice_sides": 2,
                "death_drops": "canned_drops"
            }),
            json!({
                "type": "base_weather",
                "id": "default",
                "spring_temp": 18,
                "summer_temp": 18,
                "autumn_temp": 18,
                "winter_temp": 18,
                "base_wind": "0 km/h",
                "base_wind_season_variation": 100,
                "temperature_noise_amplitude": 0,
                "temperature_daily_amplitude": 0,
                "weather_types": ["clear"]
            }),
            json!({"type": "weather_type", "id": "clear", "precip": "none"}),
        ]);
        let setup = |wave: Wave| {
            let mut w = yard(&data, wave);
            w.enable_needs().unwrap();
            let cal = crate::Calendar::new(0, 12, 14).unwrap();
            w.enable_environment(cal, 7).unwrap();
            w.enable_food_temperature().unwrap();
            w.spawn_monster(FOE, "pantry_foe").unwrap();
            w
        };
        let day = 86_400 * crate::MOVES_PER_TURN;

        let pantry_tile = Point { x: 1, y: 2 };
        let pass_days = |w: &mut World<'_>, days: u32| {
            for _ in 0..days {
                w.advance_time(day).unwrap();
                while w
                    .needs()
                    .is_some_and(|n| n.thirst > 80 || n.stored_kcal < n.healthy_kcal - 1500)
                {
                    let ration = w.place_single_by_id(pantry_tile, "ration").unwrap();
                    let out = w.apply(crate::Action::ConsumeAnyway(ration));
                    assert!(
                        matches!(out, crate::Outcome::Consumed(_)),
                        "expected ration consumed, got {out:?}"
                    );
                }
            }
        };
        let mut cur = setup(Wave::CURRENT);
        let initial = cur.clone();
        assert!(cur.kill_monster(0));
        let can_id = cur
            .instances()
            .find(|it| cur.item_id(it.kind) == "can_medium")
            .expect("sealed can_medium dropped")
            .id;
        assert_eq!(cur.nested(can_id).count(), 1);
        pass_days(&mut cur, 20);
        let snap = cur.snapshot().unwrap();
        let mut restored = initial;
        restored
            .restore_snapshot(&snap, |_| unreachable!())
            .unwrap();
        assert_eq!(restored.nested(can_id).count(), 1);
        let beans_id = restored.nested(can_id).next().unwrap().id;
        assert_eq!(
            restored.item_id(restored.nested(can_id).next().unwrap().kind),
            "can_beans"
        );
        // Empty/unseal the can on Day 20: beans must start fresh, not rotten!
        restored.empty_container(can_id).unwrap();
        assert_eq!(
            restored.item_id(restored.instance(can_id).unwrap().kind),
            "can_medium_unsealed"
        );
        let fresh = restored.food(beans_id).unwrap();
        assert!(
            fresh.age_seconds <= 10,
            "unsealed beans on Day 20 should start fresh, got age_seconds={}",
            fresh.age_seconds
        );
        assert_eq!(fresh.freshness, crate::Freshness::Fresh);
        // After unsealing, the 2-day shelf life ages and rots normally.
        pass_days(&mut restored, 3);
        assert_eq!(
            restored.food(beans_id).unwrap().freshness,
            crate::Freshness::Rotten
        );

        // Pre-wave 0.209.0 does not seal solid cans.
        let mut old = setup(Wave::of_release("0.209.0").unwrap());
        assert!(old.kill_monster(0));
        let loose_beans = old
            .instances()
            .find(|it| old.item_id(it.kind) == "can_beans")
            .expect("loose can_beans on 0.209.0")
            .id;
        pass_days(&mut old, 3);
        assert_eq!(
            old.food(loose_beans).unwrap().freshness,
            crate::Freshness::Rotten
        );
    }
}
