//! Import BN per-item extra state (`I20`): components, irradiation,
//! techniques, light, snippet id, frequency and weapon bonuses.
//! Reuses `NativeItemState.burnt` (from `w-fire-fuel`) and
//! `NativeItemState.vars["item_label"]` (from `b-item-labels`).

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Context, Result};
use serde_json::Value;

use crate::character::{ItemBonuses, ItemComponent, ItemLight, NativeItemState, StartingItem};
use crate::DamageType;

/// The damage types in the order of BN's `damage_type`. The first is no damage.
const DAMAGE_TYPES: [Option<DamageType>; 14] = [
    None,
    Some(DamageType::True),
    Some(DamageType::Biological),
    Some(DamageType::Bash),
    Some(DamageType::Cut),
    Some(DamageType::Acid),
    Some(DamageType::Stab),
    Some(DamageType::Heat),
    Some(DamageType::Cold),
    Some(DamageType::Dark),
    Some(DamageType::Light),
    Some(DamageType::Psi),
    Some(DamageType::Electric),
    Some(DamageType::Bullet),
];

/// Read BN's `serialize_damage_instance`.
fn damage_values(value: &Value, id: &str, field: &str) -> Result<BTreeMap<String, i32>> {
    let mut out = BTreeMap::new();
    let entries = value
        .as_array()
        .with_context(|| format!("invalid BN item {id}: {field}"))?;
    for entry in entries {
        // An entry is `[type, amount, penetration, ..]` with BN's number of the
        // damage type.
        let kind = entry
            .get(0)
            .and_then(Value::as_u64)
            .and_then(|n| DAMAGE_TYPES.get(usize::try_from(n).ok()?))
            .with_context(|| format!("invalid BN item {id}: {field} type"))?;
        let Some(kind) = kind else { continue };
        let amount = entry
            .get(1)
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite())
            .with_context(|| format!("invalid BN item {id}: {field} amount"))?;
        let rounded = amount.round() as i32;
        if rounded != 0 {
            let slot = out.entry(kind.id().to_owned()).or_insert(0_i32);
            *slot = slot.saturating_add(rounded);
        }
    }
    Ok(out)
}

fn read_components(raw: &Value, id: &str) -> Result<Vec<ItemComponent>> {
    let Some(list) = raw.get("components") else {
        return Ok(Vec::new());
    };
    let entries = list
        .as_array()
        .with_context(|| format!("invalid BN item {id}: components"))?;
    let mut counts = BTreeMap::<String, u32>::new();
    for entry in entries {
        let comp_id = entry
            .get("typeid")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .with_context(|| format!("invalid BN item {id}: component typeid"))?;
        let count = match entry.get("charges") {
            Some(v) => v
                .as_i64()
                .filter(|&n| n >= 0)
                .map(|n| n.min(i64::from(u32::MAX)) as u32)
                .with_context(|| format!("invalid BN item {id}: component charges"))?,
            None => 1,
        };
        if count > 0 {
            let slot = counts.entry(comp_id.to_owned()).or_insert(0);
            *slot = slot.saturating_add(count);
        }
    }
    Ok(counts
        .into_iter()
        .map(|(id, count)| ItemComponent { id, count })
        .collect())
}

fn read_techniques(raw: &Value, id: &str) -> Result<BTreeSet<String>> {
    let Some(list) = raw.get("techniques") else {
        return Ok(BTreeSet::new());
    };
    let entries = list
        .as_array()
        .with_context(|| format!("invalid BN item {id}: techniques"))?;
    let mut out = BTreeSet::new();
    for entry in entries {
        let tech = entry
            .as_str()
            .filter(|s| !s.is_empty())
            .with_context(|| format!("invalid BN item {id}: techniques entry"))?;
        out.insert(tech.to_owned());
    }
    Ok(out)
}

fn read_light(raw: &Value, id: &str) -> Result<Option<ItemLight>> {
    let Some(val) = raw.get("light") else {
        return Ok(None);
    };
    let intensity = val
        .as_i64()
        .with_context(|| format!("invalid BN item {id}: light"))?;
    ensure!(intensity >= 0, "invalid BN item {id}: negative light");
    if intensity == 0 {
        return Ok(None);
    }
    let width = match raw.get("light_width") {
        Some(v) => v
            .as_i64()
            .and_then(|n| u16::try_from(n).ok())
            .with_context(|| format!("invalid BN item {id}: light_width"))?,
        None => 0,
    };
    let dir = match raw.get("light_dir") {
        Some(v) => v
            .as_i64()
            .and_then(|n| i16::try_from(n).ok())
            .with_context(|| format!("invalid BN item {id}: light_dir"))?,
        None => 0,
    };
    Ok(Some(ItemLight {
        intensity: intensity.min(i64::from(u32::MAX)) as u32,
        width,
        dir,
    }))
}

fn read_bonuses(raw: &Value, id: &str) -> Result<Option<ItemBonuses>> {
    let mut bonuses = ItemBonuses::default();
    if let Some(v) = raw.get("melee_damage_bonus") {
        bonuses.melee_damage = damage_values(v, id, "melee_damage_bonus")?;
    }
    if let Some(v) = raw.get("ranged_damage_bonus") {
        let map = damage_values(v, id, "ranged_damage_bonus")?;
        bonuses.ranged_damage = map.values().copied().fold(0_i32, i32::saturating_add);
    }
    let int_field = |key: &str| -> Result<i32> {
        match raw.get(key) {
            Some(v) => v
                .as_i64()
                .and_then(|n| i32::try_from(n).ok())
                .with_context(|| format!("invalid BN item {id}: {key}")),
            None => Ok(0),
        }
    };
    bonuses.range = int_field("range_bonus")?;
    bonuses.dispersion = int_field("dispersion_bonus")?;
    bonuses.recoil = int_field("recoil_bonus")?;
    Ok((!bonuses.is_empty()).then_some(bonuses))
}

/// BN `item::io` writes `irradiation` under this misspelled key.
const IRRADIATION: &str = "irridation";

/// Whether `raw` carries any `I20` extra field that requires a `NativeItemState`.
pub(in crate::world::bn_save) fn has_item_extras(raw: &Value) -> bool {
    raw.get("components").is_some()
        || raw
            .get(IRRADIATION)
            .and_then(Value::as_i64)
            .is_some_and(|n| n > 0)
        || raw
            .get("techniques")
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty())
        || raw
            .get("light")
            .and_then(Value::as_i64)
            .is_some_and(|n| n > 0)
        || raw
            .get("snip_id")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.is_empty())
        || raw
            .get("frequency")
            .and_then(Value::as_i64)
            .is_some_and(|n| n != 0)
        || raw.get("melee_damage_bonus").is_some()
        || raw.get("ranged_damage_bonus").is_some()
        || raw
            .get("range_bonus")
            .and_then(Value::as_i64)
            .is_some_and(|n| n != 0)
        || raw
            .get("dispersion_bonus")
            .and_then(Value::as_i64)
            .is_some_and(|n| n != 0)
        || raw
            .get("recoil_bonus")
            .and_then(Value::as_i64)
            .is_some_and(|n| n != 0)
}

/// Read `I20` extra state fields onto `gear.native`, validating malformed
/// values with the item id in the error message.
pub(in crate::world::bn_save) fn read_item_extras(
    raw: &Value,
    id: &str,
    gear: &mut StartingItem,
) -> Result<()> {
    let components = read_components(raw, id)?;
    let recipe_charges = match raw.get("recipe_charges") {
        Some(v) => {
            let n = v
                .as_i64()
                .filter(|&n| n >= 1)
                .map(|n| n.min(i64::from(u32::MAX)) as u32)
                .with_context(|| format!("invalid BN item {id}: recipe_charges"))?;
            if n > 1 {
                n
            } else {
                0
            }
        }
        None => 0,
    };
    let irradiation = match raw.get(IRRADIATION) {
        Some(v) => {
            let n = v
                .as_i64()
                .with_context(|| format!("invalid BN item {id}: irradiation"))?;
            ensure!(n >= 0, "invalid BN item {id}: negative irradiation");
            n.min(i64::from(u32::MAX)) as u32
        }
        None => 0,
    };
    let techniques = read_techniques(raw, id)?;
    let light = read_light(raw, id)?;
    let snip_id = match raw.get("snip_id") {
        Some(v) => {
            let s = v
                .as_str()
                .with_context(|| format!("invalid BN item {id}: snip_id"))?;
            (!s.is_empty()).then(|| s.to_owned())
        }
        None => None,
    };
    let frequency = match raw.get("frequency") {
        Some(v) => v
            .as_i64()
            .and_then(|n| i32::try_from(n).ok())
            .with_context(|| format!("invalid BN item {id}: frequency"))?,
        None => 0,
    };
    let bonuses = read_bonuses(raw, id)?;

    if components.is_empty()
        && recipe_charges == 0
        && irradiation == 0
        && techniques.is_empty()
        && light.is_none()
        && snip_id.is_none()
        && frequency == 0
        && bonuses.is_none()
    {
        return Ok(());
    }
    let state = gear.native.get_or_insert_with(NativeItemState::default);
    state.components = components;
    state.recipe_charges = recipe_charges;
    state.irradiation = irradiation;
    state.techniques = techniques;
    state.light = light;
    state.snip_id = snip_id;
    state.frequency = frequency;
    state.bonuses = bonuses;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// What: parses all `I20` extra fields cleanly and omits defaults.
    /// Why: ensures BN save fields round-trip without bloating plain items.
    /// How: feed synthetic JSON rows matching `import_state_test.cpp`.
    #[test]
    fn parses_import_state_fields_and_rejects_bad_values() {
        let raw = json!({
            "typeid": "sheet",
            "components": [
                {"typeid": "rag"},
                {"typeid": "rag"},
                {"typeid": "felt_patch"}
            ],
            "irridation": 45,
            "techniques": ["RAPID", "WBLOCK_1"],
            "light": 300,
            "light_width": 30,
            "light_dir": 90,
            "snip_id": "survnote_1",
            "frequency": 7,
            "melee_damage_bonus": [[4, 5.0, 0.0, 1.0, 1.0], [0, 9.0, 0.0, 1.0, 1.0]],
            "ranged_damage_bonus": [[13, 7.0, 2.0, 1.0, 1.0]],
            "range_bonus": 3,
            "dispersion_bonus": -50,
            "recoil_bonus": -100
        });
        assert!(has_item_extras(&raw));
        let comps = read_components(&raw, "sheet").unwrap();
        assert_eq!(
            comps,
            vec![
                ItemComponent {
                    id: "felt_patch".into(),
                    count: 1
                },
                ItemComponent {
                    id: "rag".into(),
                    count: 2
                }
            ]
        );
        assert_eq!(
            read_light(&raw, "sheet").unwrap(),
            Some(ItemLight {
                intensity: 300,
                width: 30,
                dir: 90
            })
        );
        let bonuses = read_bonuses(&raw, "sheet").unwrap().unwrap();
        assert_eq!(bonuses.melee_damage.get("cut").copied(), Some(5));
        assert_eq!(bonuses.ranged_damage, 7);
        assert_eq!(bonuses.range, 3);
        assert_eq!(bonuses.dispersion, -50);
        assert_eq!(bonuses.recoil, -100);

        // Plain item has no extras.
        let plain = json!({"typeid": "rock"});
        assert!(!has_item_extras(&plain));

        // Malformed values name the item id.
        let bad = json!({"typeid": "bad_rock", "light": -5});
        let err = read_light(&bad, "bad_rock").unwrap_err().to_string();
        assert!(err.contains("bad_rock"), "{err}");
    }

    /// What: `recipe_charges` parses values above 1, normalizes 1 to 0, rejects
    /// 0 and negative numbers, and treats any non-zero saved value as import
    /// state while rejecting non-canonical 1. Why: a tampered `0.209.0` save
    /// must not smuggle `recipe_charges: 1` past `valid()` or
    /// `ITEMS_IMPORT_STATE`. How: call `read_item_extras`, `valid()`, and
    /// `carries_import_state()` on each case.
    #[test]
    fn recipe_charges_normalizes_and_validates() {
        let parse = |raw: Value| {
            let mut gear = StartingItem {
                id: "soup_veggy".into(),
                ..Default::default()
            };
            read_item_extras(&raw, "soup_veggy", &mut gear).map(|()| gear.native)
        };
        let four = parse(json!({"recipe_charges": 4})).unwrap().unwrap();
        assert_eq!(four.recipe_charges, 4);
        assert!(four.valid());
        assert!(four.carries_import_state());

        assert!(parse(json!({"recipe_charges": 1})).unwrap().is_none());
        assert!(parse(json!({"recipe_charges": 0})).is_err());
        assert!(parse(json!({"recipe_charges": -1})).is_err());

        let one = NativeItemState {
            recipe_charges: 1,
            ..Default::default()
        };
        assert!(!one.valid());
        assert!(one.carries_import_state());
        assert!(!NativeItemState::default().carries_import_state());
    }

    /// What: `I20` state roundtrips snapshots on `Wave::CURRENT`, applies
    /// per-type melee bash (not cut/stab) and ranged bonuses, and is rejected
    /// before `ITEMS_IMPORT_STATE`.
    /// Why: covers acceptance #1, #3 and #5 end to end.
    /// How: attach `ItemBonuses` and `components` to placed items, check stats,
    /// roundtrip snapshot, and attempt restore on wave 2.
    #[test]
    fn bonuses_and_snapshot_roundtrip_respect_wave_gate() {
        use crate::{
            catalog::checkout::data, Cell, Map, Point, Survivor, Wave, World, WorldSnapshot,
        };

        let make = |wave: Wave| {
            let data = data();
            let floor = Cell {
                terrain: data.terrain("t_floor").unwrap(),
                furniture: None,
            };
            let map = Map::from_cells(data, 6, 4, vec![floor; 24]);
            let mut w = World::new(map, Point { x: 1, y: 1 }).unwrap();
            w.enable_wave(wave).unwrap();
            w.set_survivor(Survivor::new(data)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w
        };

        let mut w = make(Wave::CURRENT);
        let knife = w
            .place_single_by_id(Point { x: 2, y: 1 }, "knife_combat")
            .unwrap();
        let gun = w
            .place_single_by_id(Point { x: 3, y: 1 }, "glock_19")
            .unwrap();
        let base_bash = w.weapon_condition(knife).unwrap().bashing;
        let base_gun = w.fitted_gun_stats(gun).unwrap().into_owned();
        let mut melee_damage = BTreeMap::new();
        melee_damage.insert("bash".into(), 2);
        melee_damage.insert("cut".into(), 5);
        melee_damage.insert("stab".into(), 4);
        w.update_item_state(knife, |s| {
            s.bonuses = Some(ItemBonuses {
                melee_damage: melee_damage.clone(),
                ..ItemBonuses::default()
            });
            s.components = vec![
                ItemComponent {
                    id: "rag".into(),
                    count: 3,
                },
                ItemComponent {
                    id: "felt_patch".into(),
                    count: 1,
                },
            ];
            s.frequency = 7;
            s.irradiation = 45;
            s.snip_id = Some("survnote_1".into());
            s.techniques.insert("RAPID".into());
            s.light = Some(ItemLight {
                intensity: 300,
                width: 30,
                dir: 90,
            });
        })
        .unwrap();
        w.update_item_state(gun, |s| {
            s.bonuses = Some(ItemBonuses {
                ranged_damage: 7,
                range: 3,
                dispersion: -50,
                recoil: -100,
                ..ItemBonuses::default()
            });
        })
        .unwrap();

        // Only bash (+2) enters WeaponCondition::bashing, NOT cut (+5) or stab (+4).
        assert_eq!(w.weapon_condition(knife).unwrap().bashing, base_bash + 2);
        let boosted = w.fitted_gun_stats(gun).unwrap();
        assert!(boosted.gun_dispersion(None) <= base_gun.gun_dispersion(None));

        let saved = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
        let saved: WorldSnapshot = serde_json::from_slice(&saved).unwrap();
        let mut copy = make(Wave::CURRENT);
        copy.place_single_by_id(Point { x: 2, y: 1 }, "knife_combat")
            .unwrap();
        copy.place_single_by_id(Point { x: 3, y: 1 }, "glock_19")
            .unwrap();
        copy.restore_snapshot(&saved, |_| panic!("one map"))
            .unwrap();
        assert_eq!(copy.item_state(knife).unwrap().frequency, 7);
        assert_eq!(copy.item_state(knife).unwrap().irradiation, 45);
        assert_eq!(copy.item_state(knife).unwrap().components.len(), 2);

        // Pre-gate world refuses snapshot carrying I20 state.
        let mut old = make(Wave::try_from(2).unwrap());
        old.place_single_by_id(Point { x: 2, y: 1 }, "knife_combat")
            .unwrap();
        old.place_single_by_id(Point { x: 3, y: 1 }, "glock_19")
            .unwrap();
        assert!(old.restore_snapshot(&saved, |_| panic!("one map")).is_err());
    }
}
