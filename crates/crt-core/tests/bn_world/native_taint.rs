//! Tainted food and drink of a BN save: hidden poison, hallucinogenic food,
//! dirt and radioactivity. The numbers are those of the capture
//! `rusty_twilight_tainted_food` (tests/rusty_twilight/tainted_food_test.cpp).
use super::*;
use crt_core::{Action, CombatCondition, Outcome};

fn food(id: &str, flag: &str, poison: i32) -> Value {
    json!({"typeid":id,"charges":3,"poison":poison,"item_tags":[flag]})
}

/// The meals of the capture and a food with the flag that BN forgot.
fn meals() -> Value {
    json!([
        food("mushroom", "HIDDEN_POISON", 4),
        food("blueberries", "HIDDEN_POISON", 1),
        food("dry_mushroom", "HIDDEN_HALLU", 0),
        food("apple", "RADIOACTIVE", 0),
        food("meat_cooked", "DIRTY", 0),
        food("cracklins", "FILTHY", 0),
    ])
}

fn carry(files: &Files, inventory: Value) {
    edit_native(files, "test.sav", |save| {
        save["player"]["inv"] = inventory;
        save["player"]["worn"] = json!([{"typeid":"backpack"}]);
        save["player"]["stored_calories"] = json!(16000);
        save["player"]["thirst"] = json!(300);
        save["active_monsters"] = json!([]);
    });
}

fn save_with(inventory: Value) -> BnSave {
    let files = native_column();
    carry(&files, inventory);
    files.load().unwrap()
}

fn game(save: &BnSave) -> World<'static> {
    let mut w = save.build_nearby(data()).unwrap();
    w.seed_combat(42);
    w.import_bn_save(save).unwrap();
    // A BN world can have this rule already.
    let _ = w.enable_injuries();
    let _ = w.enable_combat();
    let _ = w.enable_monster_tactics();
    let _ = w.enable_advanced_tactics();
    let _ = w.enable_combat_effects();
    w.enable_environment(save.calendar(), 81).unwrap();
    w.enable_settlement(save.calendar()).unwrap();
    w.enable_food_temperature().unwrap();
    w.enable_water_sources(81).unwrap();
    w.enable_vehicles(data().vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    save.populate_nearby(&mut w).unwrap();
    w
}

fn item(w: &World<'_>, name: &str) -> u64 {
    w.instances()
        .find(|it| it.position.is_none() && w.item_id(it.kind) == name)
        .unwrap()
        .id
}

fn sickness(w: &World<'_>) -> u32 {
    w.needs().unwrap().sickness_seconds
}

fn poisoned(w: &World<'_>) -> Option<u64> {
    w.combat_conditions()
        .get(&CombatCondition::Poisoned)
        .copied()
}

fn bytes(w: &World<'_>) -> Vec<u8> {
    serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
}

fn resume(save: &BnSave, w: &World<'_>) -> World<'static> {
    let written = bytes(w);
    let mut next = game(save);
    next.restore_snapshot(
        &serde_json::from_slice(&written).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    assert_eq!(bytes(&next), written);
    next
}

/// The saved record of the item `id`.
fn record(w: &World<'_>, id: u64) -> Value {
    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let mut queue = vec![&saved];
    while let Some(value) = queue.pop() {
        match value {
            Value::Object(map) if value["id"] == id && map.contains_key("kind") => {
                return value.clone();
            }
            Value::Object(map) => queue.extend(map.values()),
            Value::Array(rows) => queue.extend(rows),
            _ => {}
        }
    }
    panic!("no record of {id}");
}

/// What: every taint flag imports, and only dirt shows.
/// Why: these saves stopped the import before, and hidden poison must not be
/// told to a survivor without the skill.
/// How: import the meals of the capture, then read names and records.
#[test]
fn tainted_food_imports_and_keeps_its_secret() {
    let save = save_with(meals());
    assert!(save
        .warnings()
        .contains("Hallucinogenic food keeps its mark, but CRT has no hallucinations yet."));
    let w = game(&save);
    for (name, poison, mark) in [
        ("mushroom", json!(4), "hidden_poison"),
        ("blueberries", json!(1), "hidden_poison"),
        ("dry_mushroom", Value::Null, "hidden_hallu"),
        ("apple", Value::Null, "radioactive"),
        ("meat_cooked", Value::Null, "dirty"),
    ] {
        let saved = record(&w, item(&w, name));
        assert_eq!(saved["native"]["poison"], poison, "{name}");
        assert_eq!(saved["native"]["marks"], json!({ mark: true }), "{name}");
        let tags = w.taint_tags(item(&w, name));
        assert_eq!(tags.dirty, name == "meat_cooked", "{name}");
        assert!(!tags.poisonous && !tags.hallucinogenic, "{name}");
    }
    // FILTHY is no flag of BN: the food is a plain one.
    assert_eq!(record(&w, item(&w, "cracklins"))["native"], Value::Null);
}

/// What: the effects of each meal, with a save in the middle.
/// Why: hidden poison acts when eaten, strong poison also poisons the body.
/// How: BN gave poison 4 `poison` 240 s and `foodpoison` 7200 s, poison 1 the
/// food poisoning of 1800 s alone, nothing for radioactive food, and refused
/// dirty meat.
#[test]
fn eating_tainted_food_does_what_bn_did() {
    let save = save_with(meals());
    let mut w = game(&save);
    let dirty = item(&w, "meat_cooked");
    let before = bytes(&w);
    assert_eq!(w.consume_preview(dirty), Outcome::Dirty);
    assert_eq!(w.apply(Action::Consume(dirty)), Outcome::Dirty);
    assert_eq!(bytes(&w), before);

    // Food that BN would have called filthy eats as ever.
    let filthy = item(&w, "cracklins");
    assert!(matches!(w.consume_preview(filthy), Outcome::Consumed(_)));
    let radioactive = item(&w, "apple");
    assert!(matches!(
        w.apply(Action::Consume(radioactive)),
        Outcome::Consumed(_)
    ));
    assert_eq!((sickness(&w), poisoned(&w)), (0, None));

    // Each meal below is measured alone, as the capture did.
    let mut w = game(&save);
    let mild = item(&w, "blueberries");
    assert!(matches!(
        w.apply(Action::Consume(mild)),
        Outcome::Consumed(_)
    ));
    assert_eq!(poisoned(&w), None);
    let left = sickness(&w);
    assert!(left > 1700 && left <= 1800, "{left}");

    let mut w = game(&save);
    let strong = item(&w, "mushroom");
    assert!(matches!(
        w.apply(Action::Consume(strong)),
        Outcome::Consumed(_)
    ));
    let mut w = resume(&save, &w);
    let left = sickness(&w);
    assert!(left > 7000 && left <= 7200, "{left}");
    let left = poisoned(&w).unwrap();
    assert!(left > 18_000 && left <= 24_000, "{left}");
    // The rest of the pack is as poisonous as before.
    assert_eq!(record(&w, item(&w, "mushroom"))["native"]["poison"], 4);
    w.advance_time(100).unwrap();
}

/// What: a meal of hallucinogenic food.
/// Why: CRT has no hallucinations yet; the mood of BN stays.
/// How: eat dried mushrooms: BN adds `morale_feeling_good` of 18 and no
/// poisoning.
#[test]
fn hallucinogenic_food_lifts_the_mood() {
    let save = save_with(meals());
    let mut w = game(&save);
    let dried = item(&w, "dry_mushroom");
    assert!(matches!(
        w.apply(Action::Consume(dried)),
        Outcome::Consumed(_)
    ));
    let w = resume(&save, &w);
    let mood = w.training().expect("imported skills").morale_sources();
    assert!(
        mood.iter()
            .any(|m| m.kind == "morale_feeling_good" && m.points == 18),
        "{mood:?}"
    );
    assert_eq!((sickness(&w), poisoned(&w)), (0, None));
}

/// What: cooking with a hidden-poisonous ingredient.
/// Why: BN `inherit_flags`, so that a recipe does not clean food.
/// How: make a honey sandwich from a poisoned comb and save it.
#[test]
fn a_dish_keeps_the_poison_of_its_ingredient() {
    let save = save_with(json!([
        {"typeid":"bread","charges":2},
        food("honeycomb", "HIDDEN_POISON", 3),
    ]));
    let mut w = game(&save);
    let recipes = data().recipe_catalog().unwrap();
    let report = w.craft(recipes, "sandwich_honey", 1).unwrap();
    let w = resume(&save, &w);
    for &id in &report.produced {
        let saved = record(&w, id);
        assert_eq!(saved["native"]["poison"], 3);
        assert_eq!(saved["native"]["marks"], json!({"hidden_poison": true}));
    }
    assert!(!report.produced.is_empty());
}

/// What: tainted water poured between a tank and vessels.
/// Why: the taint must not vanish when a drink is split. As BN, a liquid that
/// receives keeps its own values.
/// How: siphon a dirty poisoned tank into an empty bottle and save; the
/// bottle and the rest of the tank stay tainted.
#[test]
fn siphoned_water_keeps_the_taint_of_its_tank() {
    let tainted = json!({"typeid":"water","charges":20,"poison":5,"item_tags":["DIRTY"]});
    let files = native_column();
    carry(
        &files,
        json!([{"typeid":"hose"},{"typeid":"bottle_plastic"}]),
    );
    let mut maps = map();
    maps[0]["terrain"] = json!([["t_floor", 65], "t_stairs_down", ["t_floor", 78]]);
    maps[0]["vehicles"] = json!([{"type":"none","posx":6,"posy":5,"faceDir":0,"parts":[
        {"id":"frame_vertical","mount_dx":0,"mount_dy":0,"base":{"typeid":"frame"}},
        {"id":"tank_medium","mount_dx":0,"mount_dy":0,
            "base":{"typeid":"jerrycan_big","contents":{"items":[tainted]}}}
    ]}]);
    files.map(&maps);
    let save = files.load().unwrap();
    let start = |save: &BnSave| {
        let mut w = save.build_nearby(data()).unwrap();
        w.import_bn_save(save).unwrap();
        w.set_manual_pickup(true);
        w.enable_settlement(save.calendar()).unwrap();
        w.enable_environment(save.calendar(), 81).unwrap();
        w.enable_food_temperature().unwrap();
        w.enable_water_sources(81).unwrap();
        w.enable_vehicles(data().vehicle_catalog().unwrap(), save.calendar())
            .unwrap();
        w.enable_vehicle_assembly().unwrap();
        w.enable_vehicle_refrigeration().unwrap();
        w.enable_compartment_cooling().unwrap();
        w.enable_vehicle_cables().unwrap();
        w.enable_tank_liquids().unwrap();
        save.populate_nearby(&mut w).unwrap();
        w
    };
    let mut w = start(&save);
    let bottle = item(&w, "bottle_plastic");
    let draw = w
        .vehicle_tank_options(1)
        .into_iter()
        .find(|o| o.item == bottle && o.drain)
        .unwrap();
    w.vehicle_tank_action(1, draw, 1).unwrap();
    let written = bytes(&w);
    let mut w = start(&save);
    w.restore_snapshot(
        &serde_json::from_slice(&written).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    let drink = w.contents(bottle).unwrap();
    assert_eq!(drink.poison, 5);
    assert!(drink.marks.dirty);
    assert!(w.taint_tags(bottle).dirty);
    assert_eq!(w.consume_preview(bottle), Outcome::Dirty);
    let tank = w.vehicle(1).unwrap().parts[1].liquid.unwrap();
    assert_eq!((tank.poison, tank.marks), (5, drink.marks));
}
