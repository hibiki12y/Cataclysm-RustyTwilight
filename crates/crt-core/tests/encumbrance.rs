//! Filled-storage garment encumbrance and BN's per-part penalties (`I12:burden`).

use std::{path::Path, sync::OnceLock};

use crt_core::{
    Action, BodyPart, BodySite, Calendar, Catalog, MapSpec, Outcome, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};

const START: Point = Point { x: 0, y: 0 };
const AT: Point = Point { x: 1, y: 0 };

fn real() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_for_mission(&root).unwrap()
    })
}

fn synthetic(items: Value) -> Catalog {
    let mut records = vec![
        json!({"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2}),
        json!({"type":"material","id":"cloth","chip_resist":6,"bash_resist":1,"cut_resist":1,
            "bullet_resist":1,"soft":true}),
    ];
    records.extend(items.as_array().unwrap().iter().cloned());
    Catalog::from_json(&Value::from(records).to_string()).unwrap()
}

fn world_on(data: &Catalog, wave: Wave) -> World<'_> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["......","......","......"],"fill_ter":"t_floor"}))
            .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), START).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    w
}

fn world(wave: Wave) -> World<'static> {
    let mut w = world_on(real(), wave);
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_environment(Calendar::default(), 42).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w
}

/// What: a single-value garment with `max_encumbrance` gains burden in
/// proportion to contained volume.
/// Why: BN `item::get_encumber_when_containing` scales `enc..=max_enc` by
/// `contents / capacity` before fit/size penalties.
/// How: build a 4 L pack (10..50 enc), nest a 2 L brick, check 10 -> 30,
/// and verify wave 2 stays at 10.
#[test]
fn filled_storage_scales_encumbrance_and_respects_wave_gate() {
    let data = synthetic(json!([
        {
            "type": "ARMOR",
            "id": "test_pack",
            "name": {"str": "test pack"},
            "weight": "500 g",
            "volume": "1 L",
            "storage": "4 L",
            "container_data": {"contains": "4 L"},
            "rigid": false,
            "covers": ["torso"],
            "coverage": 50,
            "encumbrance": 10,
            "max_encumbrance": 50,
            "material": ["cloth"],
            "material_thickness": 1,
            "flags": ["BELTED", "VARSIZE"]
        },
        {
            "type": "GENERIC",
            "id": "test_brick",
            "name": {"str": "test brick"},
            "weight": "200 g",
            "volume": "2 L",
            "material": ["cloth"]
        }
    ]));

    let mut w = world_on(&data, Wave::CURRENT);
    let pack = w.place_single_by_id(AT, "test_pack").unwrap();
    let brick = w.place_single_by_id(AT, "test_brick").unwrap();
    assert!(matches!(
        w.apply(Action::Pickup(pack)),
        Outcome::PickedUp(_) | Outcome::Worn(_)
    ));
    assert!(matches!(
        w.apply(Action::Pickup(brick)),
        Outcome::PickedUp(_)
    ));
    assert_eq!(w.armor_instance_stats(pack).unwrap().encumbrance, 10);
    w.put_in(brick, pack).unwrap();
    assert_eq!(w.armor_instance_stats(pack).unwrap().encumbrance, 30);

    // Pre-gate world ignores filled-storage burden.
    let mut old = world_on(&data, Wave::try_from(2).unwrap());
    let old_pack = old.place_single_by_id(AT, "test_pack").unwrap();
    let old_brick = old.place_single_by_id(AT, "test_brick").unwrap();
    old.apply(Action::Pickup(old_pack));
    old.apply(Action::Pickup(old_brick));
    let _ = old.put_in(old_brick, old_pack);
    assert_eq!(old.armor_instance_stats(old_pack).unwrap().encumbrance, 10);
}

/// What: foot and leg encumbrance raise walking cost for all worn garments in
/// the new wave only. Why: BN `Character::run_cost` uses total foot/leg burden.
/// How: wear a non-split leg garment and compare `movement_cost` across waves.
#[test]
fn foot_and_leg_encumbrance_adjusts_walking_cost_in_new_wave_only() {
    let mut new_w = world(Wave::CURRENT);
    let mut old_w = world(Wave::try_from(2).unwrap());
    let base_new = new_w.movement_cost(100, false, false);
    let base_old = old_w.movement_cost(100, false, false);

    let jeans_new = new_w.place_single_by_id(AT, "jeans").unwrap();
    let jeans_old = old_w.place_single_by_id(AT, "jeans").unwrap();
    assert!(matches!(
        new_w.apply(Action::Pickup(jeans_new)),
        Outcome::PickedUp(_) | Outcome::Worn(_)
    ));
    assert!(matches!(
        old_w.apply(Action::Pickup(jeans_old)),
        Outcome::PickedUp(_) | Outcome::Worn(_)
    ));
    new_w.apply(Action::ToggleInstance(jeans_new));
    old_w.apply(Action::ToggleInstance(jeans_old));

    let legs =
        new_w.clothing_encumbrance(BodyPart::LegL) + new_w.clothing_encumbrance(BodyPart::LegR);
    let expected_add = (legs as f32 * 1.5 / 10.0) as u32;
    assert!(legs > 0);
    assert!(new_w.movement_cost(100, false, false) >= base_new + expected_add);
    assert_eq!(old_w.movement_cost(100, false, false), base_old);
}

/// What: wearing a garment with mouth coverage burdens `BodySite::Mouth` and
/// allows shouting without blocking `Action::Shout`.
/// Why: BN applies mouth encumbrance to breathing and shouting.
/// How: pick up and wear `mask_gas` and confirm mouth encumbrance is positive.
#[test]
fn mouth_encumbrance_is_tracked_for_mask_gas() {
    let mut w = world(Wave::CURRENT);
    let mask = w.place_single_by_id(AT, "mask_gas").unwrap();
    w.apply(Action::Pickup(mask));
    w.apply(Action::ToggleInstance(mask));
    assert!(w.site_encumbrance(BodySite::Mouth) > 0);
    assert_eq!(w.apply(Action::Shout), Outcome::Shouted);
}
