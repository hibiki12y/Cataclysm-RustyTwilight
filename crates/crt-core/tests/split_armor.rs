//! BN armor_portion_data: what split garments cover, hinder and warm, how
//! they are imported and saved, and what older campaigns keep.

use std::{path::Path, sync::OnceLock};

use crt_core::{
    character::{CharacterOptions, CharacterProfile, StartingItem},
    Action, BnSave, BodyPart, BodySite, Calendar, Catalog, CoverPart, MapSpec, Outcome, Point,
    Side, Survivor, Wave, World,
};
use serde_json::{json, Value};

#[path = "common/older.rs"]
pub(crate) mod older;

const START: Point = Point { x: 0, y: 0 };
const SUPPLIES: Point = Point { x: 1, y: 0 };

/// The ten BN items: id, average coverage, average encumbrance, covered parts.
const SPLIT: [(&str, u8, u16, u8); 10] = [
    ("tshirt", 50, 0, 3),
    ("linuxtshirt", 50, 0, 3),
    ("tshirt_text", 50, 0, 3),
    ("tshirt_tour", 50, 0, 3),
    ("alohashirt", 50, 0, 3),
    ("tshirt_cropped", 35, 0, 3),
    ("wetsuit_spring", 66, 5, 5),
    ("swat_armor", 95, 25, 5),
    ("ballistic_vest_heavy", 52, 7, 5),
    ("oldguard_armor", 96, 10, 5),
];

fn real() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_for_mission(&root).unwrap()
    })
}

fn synthetic(items: Value) -> anyhow::Result<Catalog> {
    let mut records = vec![
        json!({"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2}),
        json!({"type":"material","id":"cloth","chip_resist":6,"bash_resist":1,"cut_resist":1,
            "bullet_resist":1,"soft":true}),
    ];
    records.extend(items.as_array().unwrap().iter().cloned());
    Catalog::from_json(&Value::from(records).to_string())
}

/// A garment with the given portions and other fields.
fn garment(id: &str, portions: Value, extra: Value) -> Value {
    let mut row = json!({"type":"ARMOR","id":id,"material_thickness":1,"material":"cloth",
        "weight":"200 g","volume":"500 ml","armor_portion_data":portions});
    for (key, value) in extra.as_object().unwrap() {
        row[key] = value.clone();
    }
    row
}

fn bare(data: &Catalog) -> World<'_> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"})).unwrap();
    World::new(spec.build(data).unwrap(), START).unwrap()
}

/// A fighting survivor of the given rules with the named items at hand.
fn world<'a>(data: &'a Catalog, wave: Option<Wave>, ids: &[&str]) -> World<'a> {
    let mut w = bare(data);
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.set_manual_pickup(true);
    for id in ids {
        w.place_single_by_id(SUPPLIES, id).unwrap();
    }
    w
}

fn current<'a>(data: &'a Catalog, ids: &[&str]) -> World<'a> {
    world(data, Some(Wave::CURRENT), ids)
}

/// Pick up each supply and put it on, unless it lies in the pack because a
/// place is taken. Without pockets a pickup dresses the survivor at once.
fn take_all(w: &mut World, count: u64) {
    for id in 1..=count {
        assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
        let kind = w.instance(id).unwrap().kind;
        let free = w.armor_stats(kind).is_some() && !w.instance(id).unwrap().equipped;
        let layer = w.armor_profile(kind).map(|p| p.layer);
        let taken = w.worn_armor_ids().any(|old| {
            let old = w.instance(old).unwrap().kind;
            w.armor_profile(old).map(|p| p.layer) == layer
        });
        if free && !taken {
            assert_eq!(w.apply(Action::ToggleInstance(id)), Outcome::Worn(kind));
        }
    }
}

fn earlier() -> Wave {
    Wave::of_release("0.209.0").unwrap()
}

fn torso_arms_legs(w: &World) -> [u32; 3] {
    [BodyPart::Torso, BodyPart::ArmL, BodyPart::LegR].map(|p| w.clothing_encumbrance(p))
}

/// What: every split item of data/json is wearable with BN's averages and
/// part count. Why: they were loot before. How: compare the table, then put
/// each one on and take it off.
#[test]
fn every_split_garment_is_wearable() {
    let data = real();
    for (id, coverage, encumbrance, parts) in SPLIT {
        let kind = data.item_kind(id).unwrap();
        let split = data.split_armor(kind).unwrap_or_else(|| panic!("{id}"));
        assert_eq!(
            (split.stats.coverage, split.stats.encumbrance),
            (coverage, encumbrance),
            "{id}"
        );
        assert_eq!(split.profile.covered_parts, parts, "{id}");
        assert_eq!(data.combat_armor_stats(kind), None, "{id}");
        assert_eq!(data.armor_profile(kind), None, "{id}");
        let mut w = current(data, &["backpack", id]);
        take_all(&mut w, 2);
        assert_eq!(w.worn_armor_ids().count(), 2, "{id}");
        // The old guard armor is larger than a backpack.
        let off = w.apply(Action::ToggleInstance(2));
        if id == "oldguard_armor" {
            assert_eq!(off, Outcome::NoStorage);
        } else {
            assert_eq!(off, Outcome::Removed(kind), "{id}");
        }
    }
    let split = data
        .item_definitions()
        .filter(|d| data.split_armor(data.item_kind(&d.id).unwrap()).is_some());
    assert_eq!(split.count(), 10);
}

/// What: portions inherit as Item_factory::load does, and forms that CRT
/// cannot wear stay loot. Why: children of split items must not mix old
/// single values with portions. How: small records with BN's edits.
#[test]
fn inherited_portions_follow_the_item_factory() {
    let one = json!([{"covers":["torso","arms"],"coverage":95,"encumbrance":25}]);
    let two = json!([{"covers":"torso","coverage":90,"encumbrance":4},
        {"covers":"legs","coverage":30}]);
    let data = synthetic(json!([
        garment("one", one.clone(), json!({})),
        {"type":"ARMOR","id":"edited","copy-from":"one",
            "proportional":{"encumbrance":2},"relative":{"coverage":-5}},
        garment("two", two.clone(), json!({})),
        {"type":"ARMOR","id":"moved","copy-from":"two","covers":["head"]},
        {"type":"ARMOR","id":"cleared","copy-from":"one","armor_portion_data":[]},
        {"type":"ARMOR","id":"single","copy-from":"cleared","covers":"torso",
            "coverage":80,"encumbrance":3},
        {"type":"ARMOR","id":"worded","copy-from":"one","armor_portion_data":"none"},
        {"type":"ARMOR","id":"plain","material_thickness":1,"material":"cloth",
            "covers":"legs","coverage":50,"weight":"1 g","volume":"1 ml"},
        garment("replaced", one.clone(), json!({"copy-from":"plain"})),
        garment("sided", json!([{"covers":"arm_either","coverage":50},
            {"covers":"legs","coverage":50}]), json!({})),
        {"type":"ARMOR","id":"still_sided","copy-from":"sided","covers":"torso"},
        garment("slotted", one.clone(), json!({"consumed_slots":["X"]})),
        garment("exo", one.clone(), json!({"flags":["POWERARMOR_EXO"]})),
    ]))
    .unwrap();
    let split = |id| data.split_armor(data.item_kind(id).unwrap());
    let edited = split("edited").unwrap().stats;
    assert_eq!(edited.encumbrance_on(BodyPart::ArmL), 50);
    assert_eq!(edited.coverage_on(BodyPart::Torso), 90);
    let moved = split("moved").unwrap().stats;
    assert!(moved.covers(BodyPart::Head) && !moved.covers(BodyPart::Torso));
    assert_eq!(moved.coverage_on(BodyPart::LegL), 30);
    assert!(split("cleared").is_none());
    let single = data.item_kind("single").unwrap();
    let single = data.combat_armor_stats(single).unwrap();
    assert_eq!((single.coverage, single.encumbrance), (80, 3));
    assert_eq!(split("worded").unwrap().stats.coverage, 95);
    let replaced = split("replaced").unwrap().stats;
    assert!(!replaced.covers(BodyPart::LegL));
    for id in ["sided", "still_sided", "slotted", "exo"] {
        assert!(split(id).is_none(), "{id}");
    }
    let error = synthetic(json!([
        garment("two", two, json!({})),
        {"type":"ARMOR","id":"bad","copy-from":"two","coverage":10},
    ]))
    .unwrap_err();
    assert!(
        format!("{error:#}").contains("several armor portions"),
        "{error:#}"
    );
}

/// What: zero thickness is wearable, and a jacket or named glove with
/// portions is not read by the old special forms. Why: BN's own test items
/// have no thickness, and the old reader would cover everything. How: load
/// them and ask the old lookups.
#[test]
fn zero_thickness_and_legacy_ids() {
    let portions = json!([{"covers":"torso","coverage":50,"encumbrance":5}]);
    let data = synthetic(json!([
        {"type":"ARMOR","id":"cloth_only","material":"cloth","weight":"1 g","volume":"1 ml",
            "armor_portion_data":portions.clone()},
        garment("jacket_leather", portions.clone(), json!({})),
        garment("gloves_leather", json!([{"covers":"hands","coverage":80}]), json!({})),
    ]))
    .unwrap();
    let thin = data
        .split_armor(data.item_kind("cloth_only").unwrap())
        .unwrap();
    assert_eq!((thin.stats.protection, thin.profile.covered_parts), (0, 1));
    assert_eq!(thin.profile.resistance(crt_core::DamageType::Cut, 0), 0);
    assert!(!thin.stats.is_shield());
    for id in ["jacket_leather", "gloves_leather"] {
        let kind = data.item_kind(id).unwrap();
        assert_eq!(data.combat_armor_stats(kind), None, "{id}");
        assert!(data.split_armor(kind).is_some(), "{id}");
        assert_eq!(world(&data, Some(earlier()), &[]).armor_stats(kind), None);
    }
}

/// What: the hit part's encumbrance, not the average, costs attack moves and
/// stamina, and slows walking and running by feet and legs. Why: BN
/// run_cost, attack cost and stamina cost ask each part. How: numbers from
/// those formulas for a survivor 8/8 without melee skill.
#[test]
fn each_part_hinders_its_own_actions() {
    let data = real();
    for (id, torso_arm_leg, attack, stamina, walk) in [
        ("tshirt", [0, 0, 0], 56, 50, [100, 50, 141, 70, 200]),
        (
            "ballistic_vest_heavy",
            [13, 6, 6],
            69,
            74,
            [101, 50, 144, 72, 201],
        ),
        ("swat_armor", [25, 25, 25], 81, 150, [107, 53, 152, 76, 207]),
        (
            "oldguard_armor",
            [13, 10, 10],
            69,
            90,
            [103, 51, 146, 73, 203],
        ),
    ] {
        let mut w = current(data, &[id]);
        take_all(&mut w, 1);
        assert_eq!(torso_arms_legs(&w), torso_arm_leg, "{id}");
        assert_eq!(
            (w.attack_cost_for(None), w.stamina_cost_for(None)),
            (attack, stamina),
            "{id}"
        );
        let costs = [
            w.movement_cost(100, false, false),
            w.movement_cost(100, false, true),
            w.movement_cost(142, true, false),
            w.movement_cost(142, true, true),
            w.movement_cost(200, false, false),
        ];
        assert_eq!(costs, walk, "{id}");
    }
}

/// What: swimming pays for the vest and SWAT armor. Why: the swim formula
/// asks arms, legs and torso separately. How: compare worn with carried in
/// deep water.
#[test]
fn swimming_asks_each_part() {
    let data = real();
    for (id, added) in [("ballistic_vest_heavy", 770), ("swat_armor", 1450)] {
        let cost = |worn: bool| {
            let mut w = current(data, &["backpack", id]);
            w.enable_mobility(0).unwrap();
            take_all(&mut w, 1);
            assert!(matches!(w.apply(Action::Pickup(2)), Outcome::PickedUp(_)));
            if worn {
                w.apply(Action::ToggleInstance(2));
            }
            assert_eq!(w.instance(2).unwrap().equipped, worn);
            w.swim_cost().unwrap()
        };
        assert_eq!(cost(true) - cost(false), added, "{id}");
    }
}

/// What: hands, feet, mouth and eyes of one garment count on their own.
/// Why: no BN item has them, so only a test item shows the rule. How: a
/// garment with other values on each, with gloves beside it.
#[test]
fn hands_feet_mouth_and_eyes() {
    let data = synthetic(json!([garment(
        "frogsuit",
        json!([
            {"covers":"arms","coverage":100,"encumbrance":6},
            {"covers":"hands","coverage":90,"encumbrance":20},
            {"covers":"feet","coverage":80,"encumbrance":20},
            {"covers":"mouth","coverage":70,"encumbrance":12},
            {"covers":"eyes","coverage":60,"encumbrance":9},
        ]),
        json!({})
    ),]))
    .unwrap();
    let mut w = current(&data, &["frogsuit"]);
    take_all(&mut w, 1);
    assert_eq!(w.hand_encumbrance(Side::Left), 20);
    assert_eq!(w.hand_encumbrance(Side::Right), 20);
    // 100 moves, 25 for 500 ml and the lower of the two hands.
    assert_eq!(w.handling_cost(1), Some(145));
    assert_eq!(w.clothing_encumbrance(BodyPart::Eyes), 9);
    assert_eq!(
        (w.attack_cost_for(None), w.stamina_cost_for(None)),
        (76, 74)
    );
    assert_eq!(w.movement_cost(100, false, false), 110);
    assert_eq!(w.movement_cost(100, false, true), 55);
    let stats = w.armor_instance_stats(1).unwrap();
    let survivor = Survivor::new(&data);
    assert_eq!(
        survivor.attack_cost(None, Some(stats), survivor.stamina),
        76
    );
    assert_eq!(survivor.stamina_cost(None, Some(stats)), 74);
    let mouth = stats
        .portion_groups()
        .into_iter()
        .find(|g| g.0.contains(&CoverPart::Mouth))
        .unwrap();
    assert_eq!((mouth.1, mouth.2), (70, 12));
}

/// What: split garments on one layer hinder each other on hands or mouth
/// alone. Why: BN wears both and adds the penalty on the parts they share, of
/// all twelve. How: two garments that share only one hand or only the mouth,
/// and one on another layer.
#[test]
fn one_layer_adds_a_penalty_on_any_of_the_twelve_parts() {
    let part = |names: Value| json!([{"covers":names,"coverage":50}]);
    let pockets = || json!({"storage":"2 L"});
    let data = synthetic(json!([
        garment("a", part(json!(["torso", "hand_l", "mouth"])), pockets()),
        garment("hand", part(json!(["legs", "hand_l"])), pockets()),
        garment("mouth", part(json!(["arms", "mouth"])), pockets()),
        garment(
            "under",
            part(json!(["torso", "mouth"])),
            json!({"flags":["SKINTIGHT"]})
        ),
    ]))
    .unwrap();
    for (other, shared) in [("hand", BodySite::HandL), ("mouth", BodySite::Mouth)] {
        let mut w = current(&data, &["a", other, "under"]);
        take_all(&mut w, 3);
        assert_eq!(w.worn_armor_ids().collect::<Vec<_>>(), [1, 3], "{other}");
        w.apply(Action::ToggleInstance(2));
        assert_eq!(w.worn_armor_ids().collect::<Vec<_>>(), [1, 3, 2], "{other}");
        for site in BodySite::ALL {
            let expected = if site == shared { 2 } else { 0 };
            assert_eq!(w.layer_penalty(site), expected, "{other} {site:?}");
        }
    }
}

/// What: wind and warmth use the coverage of each part, and a mask keeps its
/// single value on the mouth. Why: BN's wind_resistance_from_item_list asks
/// get_coverage( bp ). How: a T-shirt, a wetsuit and a dust mask under the
/// default wind resistance of 99.
#[test]
fn wind_and_warmth_ask_each_part() {
    let data = real();
    let layers = |wave, id| {
        let mut w = world(data, Some(wave), &[id]);
        w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
            .unwrap();
        w.enable_thermoregulation().unwrap();
        take_all(&mut w, 1);
        w.thermal_clothing().unwrap()
    };
    let shirt = layers(Wave::CURRENT, "tshirt");
    // Torso, head, arms, legs, mouth.
    assert_eq!(
        [0, 1, 2, 4, 6].map(|i| shirt[i].wind_resist),
        [89, 0, 29, 0, 0]
    );
    assert_eq!([0, 2, 4].map(|i| shirt[i].warmth), [5, 5, 0]);
    let suit = layers(Wave::CURRENT, "wetsuit_spring");
    assert_eq!([0, 2, 4].map(|i| suit[i].wind_resist), [89, 89, 29]);
    for wave in [earlier(), Wave::CURRENT] {
        assert_eq!(layers(wave, "mask_dust")[6].wind_resist, 99);
    }
}

/// What: a campaign of 0.209.0 and one without rules keep split items as
/// loot, and single-value stats serialize as before. Why: released saves and
/// their hashes must not move. How: ask the world, try damaged starting
/// gear, and compare the JSON of a jacket.
#[test]
fn earlier_campaigns_keep_loot_and_the_same_stats() {
    let data = real();
    for wave in [None, Some(earlier())] {
        for (id, ..) in SPLIT {
            let w = world(data, wave, &[]);
            let kind = data.item_kind(id).unwrap();
            assert_eq!(w.split_armor(kind), None);
            assert_eq!(w.armor_stats(kind), None);
            assert_eq!(w.armor_profile(kind), None);
        }
        // Without pockets a survivor cannot even pick up loot.
        let mut w = world(data, wave, &["tshirt"]);
        assert_eq!(w.apply(Action::Pickup(1)), Outcome::NoStorage);
        assert_eq!(w.worn_armor_ids().count(), 0);
        assert_eq!(w.movement_cost(100, false, false), 100);
    }
    let jacket = data.item_kind("jacket_leather").unwrap();
    assert_eq!(
        serde_json::to_string(&data.combat_armor_stats(jacket).unwrap()).unwrap(),
        r#"{"protection":3,"coverage":90,"encumbrance":15,"parts":[true,false,false,true,true,false,false]}"#
    );
}

/// What: worn split armor and its damage survive a save in the middle, and a
/// world of the earlier rules refuses that save unchanged. Why: the item
/// keeps the only state. How: dress, restore into both worlds, compare.
#[test]
fn a_save_restores_worn_split_armor() {
    let data = real();
    let ids = ["swat_armor", "tshirt", "wetsuit_spring"];
    let mut w = current(data, &ids);
    take_all(&mut w, 3);
    let worn: Vec<_> = w.worn_armor_ids().collect();
    assert_eq!(worn, [1, 3], "the shirt stays in the pack");
    w.apply(Action::Step(crt_core::Direction::East));
    let photo = w.snapshot().unwrap();
    let mut copy = current(data, &ids);
    copy.restore_snapshot(&photo, |_| unreachable!()).unwrap();
    assert_eq!(copy.worn_armor_ids().collect::<Vec<_>>(), worn);
    assert_eq!(
        serde_json::to_vec(&copy.snapshot().unwrap()).unwrap(),
        serde_json::to_vec(&photo).unwrap()
    );
    assert_eq!(
        copy.movement_cost(100, false, false),
        w.movement_cost(100, false, false)
    );
    let mut old = world(data, Some(earlier()), &ids);
    let before = serde_json::to_vec(&old.snapshot().unwrap()).unwrap();
    assert!(old.restore_snapshot(&photo, |_| unreachable!()).is_err());
    assert_eq!(
        serde_json::to_vec(&old.snapshot().unwrap()).unwrap(),
        before
    );
}

fn import(worn: Value, inventory: Value) -> String {
    let mut save = json!({"turn":90062,"player":{"name":"CRT","abs_pos":[-300,60,0],
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"base_age":25,
        "profession":"unemployed","scenario":"evacuee","thirst":0,"fatigue":0,
        "stamina":7000,"stored_calories":17500,"skills":{},"worn":worn,"inv":inventory}});
    for part in BodyPart::MAIN {
        save["player"]["body"][part.id()] = json!({"hp_cur":84,"hp_max":84});
    }
    format!("# version 30\n{save}")
}

fn imported(data: &Catalog, text: &str) -> anyhow::Result<World<'static>> {
    let save = BnSave::parse(text, data)?;
    let mut w = bare(real());
    w.set_manual_pickup(true);
    w.import_bn_save(&save)?;
    Ok(w)
}

/// What: BN imports wear split armor with its damage, and the four old
/// oldguard ids arrive as the armor of today. Why: BN migrates them when it
/// loads. How: import each one worn and damaged, and one other migrated id.
#[test]
fn bn_saves_bring_split_armor_and_old_ids() {
    let data = real();
    let suit = data.item_kind("oldguard_armor").unwrap();
    for id in [
        "swat_armor",
        "oldguard_armor_ceramic",
        "oldguard_armor_hardsteel",
        "oldguard_armor_steel",
        "oldguard_armor_superalloy",
    ] {
        let text = import(json!([{"typeid":id,"damaged":2000}]), json!([]));
        let w = imported(data, &text).unwrap_or_else(|e| panic!("{id}: {e:#}"));
        let worn: Vec<_> = w.worn_armor_ids().collect();
        assert_eq!(worn.len(), 1, "{id}");
        assert_eq!(w.armor_damage(worn[0]), Some(2), "{id}");
        if id != "swat_armor" {
            assert_eq!(w.instance(worn[0]).unwrap().kind, suit, "{id}");
        }
    }
    let gone = import(json!([{"typeid":"dragonskinempty"}]), json!([]));
    let error = BnSave::parse(&gone, data).unwrap_err();
    assert!(
        format!("{error:#}").contains("unknown BN item"),
        "{error:#}"
    );
    let high = import(json!([{"typeid":"swat_armor","damaged":4001}]), json!([]));
    assert!(BnSave::parse(&high, data).is_err());
}

/// What: an import that an earlier release normalized keeps split items as
/// loot. Why: released imports must replay unchanged. How: rewind the
/// normalized import to 0.209.0.
#[test]
fn an_earlier_import_keeps_split_items_as_loot() {
    let data = real();
    let text = import(json!([{"typeid":"swat_armor"}]), json!([]));
    let save = BnSave::parse(&text, data).unwrap();
    let mut save = serde_json::to_value(save).unwrap();
    older::rewind(&mut save, "0.209.0");
    let save: BnSave = serde_json::from_value(save).unwrap();
    let mut w = bare(data);
    w.set_manual_pickup(true);
    w.import_bn_save(&save).unwrap();
    assert_eq!(w.worn_armor_ids().count(), 0);
}

/// What: a new character wears all the clothes of the profession, also two on
/// one layer. Why: BN puts on every garment of the outfit, and the
/// sheltered survivor starts with a T-shirt and a sweater. How: create that
/// character and look at what is on.
#[test]
fn starting_clothes_go_over_each_other() {
    let data = real();
    let profile = data
        .character_catalog()
        .unwrap()
        .create(
            data,
            &CharacterOptions {
                scenario: "ambushed".into(),
                profession: "sheltered_survivor".into(),
                ..Default::default()
            },
            42,
        )
        .unwrap();
    let mut w = bare(data);
    w.enable_wave(Wave::CURRENT).unwrap();
    w.equip_profile(&profile).unwrap();
    let worn: Vec<_> = w
        .worn_armor_ids()
        .map(|id| w.item_id(w.instance(id).unwrap().kind).to_owned())
        .collect();
    assert!(worn.iter().any(|id| id == "sweater"), "{worn:?}");
    assert!(worn.iter().any(|id| id == "tshirt"), "{worn:?}");
}

/// What: damaged split gear can be issued only under the new rules. Why: an
/// older world refuses such a save on restore, so it must not create one.
/// How: the same starting T-shirt with one wear step in both worlds.
#[test]
fn damaged_starting_gear_needs_the_new_rules() {
    let data = real();
    let mut profile = CharacterProfile::valley(Survivor::new(data), 0);
    profile.items = vec![StartingItem {
        id: "tshirt".into(),
        count: 1,
        damage: Some(1),
        ..Default::default()
    }];
    let mut old = bare(data);
    old.enable_wave(earlier()).unwrap();
    assert!(old.equip_profile(&profile).is_err());
    let mut w = bare(data);
    w.enable_wave(Wave::CURRENT).unwrap();
    let kit = w.equip_profile(&profile).unwrap();
    assert_eq!(w.armor_damage(kit.worn[0]), Some(1));
}
