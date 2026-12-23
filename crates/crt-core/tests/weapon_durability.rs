//! BN melee damage, material resistance and the lifetime of individual weapons.

use crt_core::{
    Action::{Drop, Pickup, Step, ToggleInstance},
    Catalog, Direction, DurabilityStats, Item, MapSpec, Outcome, Point, Survivor, WeaponCondition,
    WeaponWear, World, PLAYER_DAMAGE,
};
use serde_json::{json, Value};

const START: Point = Point { x: 0, y: 0 };
const EAST: Point = Point { x: 1, y: 0 };

fn catalog(records: Value) -> anyhow::Result<Catalog> {
    let mut rows = vec![json!({
        "type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2
    })];
    rows.extend(records.as_array().unwrap().iter().cloned());
    Catalog::from_json(&serde_json::to_string(&rows)?)
}

fn world(data: &Catalog) -> World<'_> {
    let map: MapSpec = serde_json::from_value(json!({
        "rows":["..."],"fill_ter":"t_floor"
    }))
    .unwrap();
    let mut w = World::new(map.build(data).unwrap(), START).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w
}

/// A bat at its damage limit still delivers a reduced blow. Drop and recover
/// just the middle copy, then check its two neighbors after the fifth increment.
#[test]
fn only_the_selected_bat_loses_damage_and_breaks() {
    let data = catalog(json!([{"type":"GENERIC","id":"bat","bashing":26}])).unwrap();
    let mut w = world(&data);
    w.place_item(EAST, Item::Bat, 3).unwrap();
    assert_eq!(w.apply(Step(Direction::East)), Outcome::Moved);
    assert_eq!(w.apply(ToggleInstance(2)), Outcome::Wielded(Item::Bat));
    let spare = w.weapon_condition(1).unwrap();
    for (level, bashing) in [26, 23, 20, 18, 15].into_iter().enumerate() {
        let condition = WeaponCondition {
            damage: level as u32,
            max_damage: 4,
            level: level as u8,
            bashing,
        };
        assert_eq!(w.weapon_condition(2), Some(condition));
        assert_eq!(w.weapon_instance(), Some(2));
        assert_eq!(w.attack_damage(), PLAYER_DAMAGE + bashing);
        if level == 4 {
            assert_eq!(
                w.apply(Drop {
                    id: 2,
                    count: 1,
                    position: START
                }),
                Outcome::Dropped(Item::Bat)
            );
            assert_eq!(w.damage_weapon(2), None);
            assert_eq!(w.weapon_condition(2), Some(condition));
            assert_eq!(w.apply(Pickup(2)), Outcome::PickedUp(Item::Bat));
            assert_eq!(w.attack_damage_for(Some(Item::Bat)), PLAYER_DAMAGE + 26);
            assert_eq!(w.apply(ToggleInstance(2)), Outcome::Wielded(Item::Bat));
            assert_eq!(w.attack_damage(), PLAYER_DAMAGE + 15);
        }
        let before = w.elapsed_moves();
        assert_eq!(w.damage_weapon(2), Some(level == 4));
        assert_eq!(w.elapsed_moves(), before);
    }
    assert_eq!(w.weapon_instance(), None);
    assert_eq!(w.attack_damage(), PLAYER_DAMAGE);
    assert_eq!(w.instance(2), None);
    assert_eq!(w.weapon_condition(2), None);
    assert_eq!(w.count(Item::Bat), 2);
    assert_eq!(w.weapon_condition(1), Some(spare));
    assert_eq!(w.weapon_condition(3), Some(spare));
    assert_eq!(w.place_single_by_id(START, "bat").unwrap(), 4);
}

/// BN maps the entire damage interval to four levels before truncating bash.
/// Compare both ordinary and reduced bashing across short and long lifetimes.
#[test]
fn custom_damage_limits_change_level_boundaries() {
    for levels in [&[0][..], &[0, 4], &[0, 2, 4], &[0, 1, 1, 2, 2, 3, 4]] {
        let limit = levels.len() - 1;
        for reduced in [false, true] {
            let flags = if reduced {
                vec!["REDUCED_BASHING"]
            } else {
                vec![]
            };
            let data = catalog(json!([
                {"type":"GENERIC","id":"bat","damage_states":[0,limit],"bashing":17,"flags":flags}
            ]))
            .unwrap();
            let mut w = world(&data);
            let divisor = if reduced { 2 } else { 1 };
            assert_eq!(
                w.attack_damage_for(Some(Item::Bat)),
                PLAYER_DAMAGE + 17 / divisor
            );
            w.place_item(EAST, Item::Bat, 1).unwrap();
            assert_eq!(w.apply(Pickup(1)), Outcome::PickedUp(Item::Bat));
            for (hits, &level) in levels.iter().enumerate() {
                let condition = w.weapon_condition(1).unwrap();
                assert_eq!(condition.level, level);
                assert_eq!(
                    condition.bashing,
                    [17, 15, 13, 11, 10][level as usize] / divisor
                );
                assert_eq!(w.damage_weapon(1), Some(hits == limit));
            }
            assert_eq!(w.count(Item::Bat), 0);
        }
    }
}

/// Splitting a full placement to break an unwielded copy must free one
/// placement slot and preserve the higher ids and the wielded copy.
#[test]
fn destruction_frees_one_slot_without_renumbering_the_batch() {
    let data = catalog(json!([
        {"type":"GENERIC","id":"bat","bashing":1,"damage_states":[0,0]}
    ]))
    .unwrap();
    let mut w = world(&data);
    w.place_item(EAST, Item::Bat, u16::MAX).unwrap();
    assert_eq!(w.apply(Step(Direction::East)), Outcome::Moved);
    assert_eq!(w.apply(ToggleInstance(1)), Outcome::Wielded(Item::Bat));
    assert!(w.place_item(START, Item::Bat, 1).is_err());
    assert_eq!(w.damage_weapon(10), Some(true));
    assert_eq!(w.damage_weapon(10), None);
    assert_eq!(w.weapon_instance(), Some(1));
    assert_eq!(w.count(Item::Bat), u32::from(u16::MAX - 1));
    for id in [9, 11, u64::from(u16::MAX)] {
        assert_eq!(w.instance(id).unwrap().kind, Item::Bat);
    }
    assert_eq!(w.place_single_by_id(START, "bat").unwrap(), 65_536);
}

/// Exercise a material defined after its first use, item inheritance and
/// replacement. The fragile and durable flags affect the one-in-N denominator.
#[test]
fn wear_uses_the_strongest_material_and_the_weapons_own_flags() {
    let data = catalog(json!([
        {"type":"GENERIC","abstract":"club","weight":"100 g","volume":"100 ml","bashing":12,
         "damage_states":[-1,6],"material":["oak","iron"]},
        {"type":"GENERIC","copy-from":"club","id":"mixed","flags":"DURABLE_MELEE"},
        {"type":"GENERIC","copy-from":"club","id":"wooden","material":"oak","flags":"FRAGILE_MELEE"},
        {"type":"GENERIC","copy-from":"club","id":"soft","material":"foam"},
        {"type":"GENERIC","copy-from":"club","id":"bare","material":[]},
        {"type":"GENERIC","copy-from":"club","id":"eternal","flags":"UNBREAKABLE_MELEE"},
        {"type":"GENERIC","id":"spare"},
        {"type":"material","id":"oak","copy-from":"wood"},
        {"type":"material","abstract":"wood","chip_resist":10},
        {"type":"material","id":"iron","chip_resist":20},
        {"type":"material","id":"foam","chip_resist":-1}
    ])).unwrap();
    let kind = |name| data.item_kind(name).unwrap();
    let mut w = world(&data);
    for (id, chip_resistance, denominator) in [
        ("mixed", 20, 960),
        ("wooden", 10, 20),
        ("soft", 0, 1),
        ("bare", 2, 24),
    ] {
        assert_eq!(
            data.item_definition(id).unwrap().durability,
            Some(DurabilityStats {
                max_damage: 6,
                chip_resistance
            })
        );
        assert_eq!(w.wear_chance(kind(id)), Some(denominator));
    }
    for id in ["eternal", "spare"] {
        w.place_single_by_id(EAST, id).unwrap();
        assert_eq!(w.wear_chance(kind(id)), None);
    }
    assert_eq!(w.apply(Step(Direction::East)), Outcome::Moved);
    w.set_weapon_wear(WeaponWear::Always);
    assert_eq!(w.wear_chance(kind("eternal")), None);
    for id in [0, 1, 2, u64::MAX] {
        assert_eq!(w.damage_weapon(id), None);
    }
    assert_eq!(w.weapon_condition(1).unwrap().damage, 0);
    assert_eq!(w.weapon_condition(2), None);
    assert_eq!(w.instances().count(), 2);
}

/// Explicitly redefining a material should affect later copies only.
/// A forward copy waits until the end of the initial loading pass.
#[test]
fn material_copies_keep_the_parent_value_seen_at_load_time() {
    let data = catalog(json!([
        {"type":"material","id":"deferred","copy-from":"wood"},
        {"type":"material","id":"wood","chip_resist":7},
        {"type":"material","id":"early","copy-from":"wood"},
        {"type":"material","id":"wood","copy-from":"wood","chip_resist":13},
        {"type":"GENERIC","id":"bat","bashing":15,"material":"early"},
        {"type":"GENERIC","id":"cudgel","bashing":10,"material":"deferred"}
    ]))
    .unwrap();
    let resistance = |id| {
        data.item_definition(id)
            .unwrap()
            .durability
            .unwrap()
            .chip_resistance
    };
    assert_eq!(resistance("bat"), 7);
    assert_eq!(resistance("cudgel"), 13);
}

/// Reject invalid bounds before scaling to BN thousandths, and distinguish
/// unreadable material data from missing parents and cyclic inheritance.
#[test]
fn malformed_durability_names_the_problem_in_the_catalog() {
    for states in [
        json!(4),
        json!([0]),
        json!([0, 1, 2]),
        json!([1, 3]),
        json!([-1, -1]),
        json!([0, 2.5]),
        json!([-2147484, 0]),
        json!([0, 2147484]),
    ] {
        let result = catalog(json!([
            {"type":"GENERIC","id":"bat","bashing":12,"damage_states":states}
        ]));
        let error = format!("{:#}", result.unwrap_err());
        assert!(
            error.contains("bat") && error.contains("damage_states"),
            "{error}"
        );
    }
    for (records, needle) in [
        (
            json!([{"type":"material","id":"oak","chip_resist":"hard"}]),
            "chip_resist",
        ),
        (
            json!([{"type":"material","id":"oak","copy-from":"wood"}]),
            "missing parent wood",
        ),
        (
            json!([{"type":"material","id":"oak","copy-from":"wood"},
                {"type":"material","id":"wood","copy-from":"oak"}]),
            "cycle",
        ),
    ] {
        let error = format!("{:#}", catalog(records).unwrap_err());
        assert!(error.contains(needle), "{error}");
    }
}

/// Breaking a flexible weapon also spills the two charges inside it. Only the
/// jacket and empty spare should count towards weight and storage afterwards.
#[test]
fn breaking_a_filled_weapon_removes_its_contents_and_mass() {
    let data = catalog(json!([
        {"type":"ARMOR","id":"jacket_leather","weight":"100 g","volume":"2 L","storage":"1 L","material_thickness":1},
        {"type":"GENERIC","id":"cup","weight":"100 g","volume":"100 ml","bashing":1,"rigid":false,
         "damage_states":[0,1],"container_data":{"contains":"500 ml","watertight":true,"seals":true}},
        {"type":"COMESTIBLE","id":"water","phase":"liquid","weight":"250 g","volume":"250 ml"}
    ])).unwrap();
    let cup = data.item_kind("cup").unwrap();
    let water = data.item_kind("water").unwrap();
    let mut w = world(&data);
    w.set_manual_pickup(true);
    w.place_item(EAST, Item::Jacket, 1).unwrap();
    w.place_item(EAST, cup, 2).unwrap();
    assert_eq!(w.place_liquid(2, water, 2).unwrap(), 4);
    for (id, kind) in [(1, Item::Jacket), (2, cup), (3, cup)] {
        assert_eq!(w.apply(Pickup(id)), Outcome::PickedUp(kind));
    }
    assert_eq!((w.load().weight_mg, w.load().volume_ml), (800_000, 700));
    assert_eq!(w.apply(ToggleInstance(2)), Outcome::Wielded(cup));
    assert_eq!(w.damage_weapon(2), Some(false));
    assert_eq!((w.load().weight_mg, w.load().volume_ml), (800_000, 100));
    assert_eq!(w.contents(2).unwrap().id, 4);
    assert_eq!(w.damage_weapon(2), Some(true));
    assert_eq!((w.load().weight_mg, w.load().volume_ml), (200_000, 100));
    assert_eq!(w.load().storage_ml, 1000);
    assert_eq!(w.weapon_instance(), None);
    assert_eq!(w.armor_instance(), Some(1));
    assert_eq!(w.count(cup), 1);
    assert_eq!(w.contents(2), None);
    assert_eq!(w.weapon_condition(3).unwrap().damage, 0);
    assert_eq!(w.place_single_by_id(EAST, "cup").unwrap(), 5);
}

/// Read the project data to check that only supported weapons gain durability
/// and that the wood and steel in BN's two bats produce different chances.
#[test]
fn all_supported_bn_weapons_have_durability() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let data = Catalog::load_for_mission(&path).unwrap();
    let mut weapons = 0;
    for id in data.item_ids() {
        let def = data.item_definition(id).unwrap();
        let is_weapon = data.weapon_stats(data.item_kind(id).unwrap()).is_some();
        assert_eq!(def.durability.is_some(), is_weapon, "{id}");
        weapons += usize::from(is_weapon);
    }
    assert_eq!(weapons, 717);
    let w = world(&data);
    assert_eq!(w.wear_chance(Item::Bat), Some(480));
    assert_eq!(
        w.wear_chance(data.item_kind("bwirebat").unwrap()),
        Some(960)
    );
    for id in ["jacket_leather", "medium_battery_cell", "water_clean"] {
        let fields = serde_json::to_value(data.item_definition(id).unwrap()).unwrap();
        assert!(fields.get("durability").is_none(), "{id}");
    }
}
