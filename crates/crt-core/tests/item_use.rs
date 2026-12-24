//! Using and consuming items: the checks and effects around one serving, the
//! values of comestibles, and what the use menu leaves out.

use std::{path::Path, sync::OnceLock};

use crt_core::{
    Action::{Consume, ConsumeAnyway},
    Catalog, Item, MapSpec, Outcome, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};

const HERE: Point = Point { x: 0, y: 0 };

fn real() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&root).unwrap()
    })
}

fn released() -> Wave {
    Wave::of_release("0.209.0").unwrap()
}

fn kind(data: &Catalog, id: &str) -> Item {
    data.item_kind(id).unwrap_or_else(|| panic!("{id}"))
}

fn game(data: &Catalog, wave: Wave) -> World<'_> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["....."],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(data).unwrap(), HERE).unwrap();
    w.enable_wave(wave).unwrap();
    w.seed_combat(42);
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_combat().unwrap();
    w.enable_disease_progression().unwrap();
    w
}

fn give(w: &mut World<'_>, data: &Catalog, id: &str) -> u64 {
    w.give_starting_item(kind(data, id)).unwrap()
}

fn saved(w: &World<'_>) -> String {
    serde_json::to_string(&w.snapshot().unwrap()).unwrap()
}

fn load(from: &World<'_>, mut into: World<'_>) {
    let save = from.snapshot().unwrap();
    into.restore_snapshot(&save, |_| unreachable!("one zone"))
        .unwrap();
    assert_eq!(saved(&into), serde_json::to_string(&save).unwrap());
}

/// The tables replaced fixed code, so a meal and the oral medicines must give
/// what they gave before, in a released campaign and in a new one. An apple
/// gives 95 kcal and 1 health. The antibiotics and the antiparasitic give the
/// health of their records. The view before eating shows the same health and
/// stomach as eating, and one serving costs 250 moves.
#[test]
fn one_serving_keeps_its_results() {
    for wave in [released(), Wave::CURRENT] {
        for (id, health) in [
            ("apple", 1),
            ("weak_antibiotic", -2),
            ("antibiotics", 0),
            ("strong_antibiotic", -5),
            ("antiparasitic", -5),
        ] {
            let mut w = game(real(), wave);
            let item = give(&mut w, real(), id);
            let eaten = Outcome::Consumed(kind(real(), id));
            assert_eq!(w.consume_preview(item), eaten, "{id}");
            assert_eq!(w.consume_cost(item), Some(250), "{id}");
            let shown = w.after_consuming(item).unwrap();
            let before = w.needs().unwrap().clone();
            assert_eq!(shown.health, before.health + health, "{id}");
            let food = if id == "apple" { 95 } else { 0 };
            assert_eq!(shown.stomach_kcal, before.stomach_kcal + food, "{id}");
            assert_eq!(w.apply(ConsumeAnyway(item)), eaten, "{id}");
            assert_eq!(w.needs().unwrap().health, shown.health, "{id}");
        }
    }
}

/// Drugs without a supported rule stay refused. `heroin`, `aspirin` and `cig`
/// are now handled by `sm-drugs`; `bandages` stays `NotFood`.
#[test]
fn unsupported_drugs_are_still_no_food() {
    let mut w = game(real(), Wave::CURRENT);
    let item = give(&mut w, real(), "bandages");
    assert_eq!(w.consume_preview(item), Outcome::NotFood, "bandages");
    let old = game(real(), released());
    for id in ["heroin", "aspirin", "cig", "bandages"] {
        let mut old = old.clone();
        let item = give(&mut old, real(), id);
        assert_eq!(old.consume_preview(item), Outcome::NotFood, "{id}");
    }
}

/// Actions without a rule are not offered by the menu and a direct use says
/// which rule is missing and changes nothing. `ecig` (`consume_drug`) is now
/// handled by `sm-drugs`, and `banjo` (`musical_instrument`) and the practice of
/// a `laptop` (`train_skill`) by `sm-recreation`.
#[test]
fn actions_without_a_rule_are_not_offered() {
    let mut w = game(real(), Wave::CURRENT);
    let (id, action) = ("laptop", "EINKTABLETPC");
    let item = give(&mut w, real(), id);
    let uses = &real().item_definition(id).unwrap().uses;
    let slot = uses.values().position(|u| u.action == action).unwrap();
    let listed = w.item_uses();
    assert!(!listed.iter().any(|u| u.action.action == action), "{id}");
    let before = saved(&w);
    let error = w.use_item(item, slot).unwrap_err().to_string();
    assert!(error.contains(&format!("no rule for {action}")), "{error}");
    assert_eq!(saved(&w), before, "{id}");
}

/// A small catalog: a floor, a meal, an antibiotic and two items that can
/// change their type, one of them medicine.
fn small(change: impl FnOnce(&mut Vec<Value>)) -> Catalog {
    let change_type = json!({"type": "transform", "target": "lid"});
    let mut rows = vec![
        json!({"type": "terrain", "id": "t_floor", "name": "floor", "move_cost": 2,
            "symbol": ".", "flags": "TRANSPARENT"}),
        json!({"type": "COMESTIBLE", "id": "meal", "name": "meal", "comestible_type": "FOOD",
            "weight": "100 g", "volume": "250 ml", "calories": 400, "fun": 2,
            "use_action": {"type": "consume_drug", "moves": 50}}),
        json!({"type": "COMESTIBLE", "id": "pill", "name": "pill", "comestible_type": "MED",
            "weight": "1 g", "volume": "1 ml", "healthy": -1, "charges": 4,
            "use_action": ["ANTIBIOTIC"]}),
        json!({"type": "COMESTIBLE", "abstract": "liniment", "comestible_type": "MED",
            "weight": "1 g", "volume": "1 ml", "use_action": change_type}),
        // Not counted by charges, so iuse_transform has no other obstacle.
        json!({"type": "GENERIC", "id": "drops", "name": "drops", "copy-from": "liniment",
            "stackable": false, "symbol": "!"}),
        json!({"type": "TOOL", "id": "box", "name": "box", "symbol": "/",
            "weight": "1 g", "volume": "1 ml", "use_action": change_type}),
        json!({"type": "GENERIC", "id": "lid", "name": "lid", "symbol": "/",
            "weight": "1 g", "volume": "1 ml"}),
    ];
    change(&mut rows);
    Catalog::from_json(&json!(rows).to_string()).unwrap()
}

/// BN consumes medication even if it has a use action, so the use menu of a
/// new campaign lists the tool and not the medicine. A released campaign
/// lists both, as before.
#[test]
fn medicine_goes_by_mouth_and_not_to_the_use_menu() {
    let data = small(|_| {});
    for (wave, listed) in [(Wave::CURRENT, 1), (released(), 2)] {
        let mut w = game(&data, wave);
        let drops = give(&mut w, &data, "drops");
        give(&mut w, &data, "box");
        assert_eq!(w.item_uses().len(), listed, "{wave:?}");
        assert_eq!(w.use_item(drops, 0).is_err(), listed == 1);
    }
}

/// The food values enter no fingerprint: in a released campaign drug
/// parameters are also un-fingerprinted, while `sm-drugs` binds `consume_drug`
/// rules (such as `moves`) on `Wave::CURRENT`.
#[test]
fn food_values_and_drug_parameters_are_not_fingerprinted() {
    let data = small(|_| {});
    let other_food = small(|rows| {
        rows[1]["fun"] = json!(-9);
        rows[1]["addiction_type"] = json!("caffeine");
        rows[1]["addiction_potential"] = json!(5);
        rows[1]["vitamins"] = json!([["iron", 3]]);
    });
    let other_drug = small(|rows| {
        rows[1]["use_action"]["moves"] = json!(900);
    });
    let meal = kind(&data, "meal");
    assert_ne!(data.food_details(meal), other_food.food_details(meal));
    for wave in [released(), Wave::CURRENT] {
        let mut w = game(&data, wave);
        give(&mut w, &data, "meal");
        load(&w, game(&other_food, wave));
    }
    let mut w = game(&data, released());
    give(&mut w, &data, "meal");
    load(&w, game(&other_drug, released()));
}

/// Save in the middle of a course of medicine, after a meal, and load. The
/// next dose must give the same bytes in the old and in the loaded world.
#[test]
fn a_course_of_medicine_continues_after_loading() {
    let data = small(|_| {});
    for wave in [released(), Wave::CURRENT] {
        let mut w = game(&data, wave);
        let meal = give(&mut w, &data, "meal");
        let pill = give(&mut w, &data, "pill");
        assert!(matches!(w.apply(ConsumeAnyway(meal)), Outcome::Consumed(_)));
        assert!(matches!(w.apply(Consume(pill)), Outcome::Consumed(_)));
        let mut copy = game(&data, wave);
        copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!("one zone"))
            .unwrap();
        assert_eq!(saved(&copy), saved(&w));
        for next in [&mut w, &mut copy] {
            assert!(matches!(next.apply(Consume(pill)), Outcome::Consumed(_)));
        }
        assert_eq!(saved(&copy), saved(&w));
    }
}

fn values(id: &str) -> crt_core::FoodDetails {
    real().food_details(kind(real(), id)).unwrap().clone()
}

fn vitamins(id: &str) -> Vec<(String, i32)> {
    values(id).vitamins.into_iter().collect()
}

fn named(rows: &[(&str, i32)]) -> Vec<(String, i32)> {
    rows.iter().map(|&(id, n)| (id.to_owned(), n)).collect()
}

/// Real items against their records in data/json and BN's finalize: own
/// vitamin lists, a relative list, lists that BN ignores, defaults from the
/// materials, allergy flags, junk monotony, addiction and the needed tool.
#[test]
fn comestible_values_are_those_of_bn() {
    let apple = values("apple");
    assert_eq!((apple.category.as_str(), apple.fun), ("FOOD", 3));
    assert_eq!((apple.monotony_penalty, apple.addiction), (2, None));
    assert_eq!(
        vitamins("apple"),
        named(&[
            ("fruit_allergen", 1),
            ("iron", 1),
            ("vitA", 2),
            ("vitC", 14)
        ])
    );
    assert_eq!(apple.allergens, ["ALLERGEN_FRUIT".to_owned()].into());
    let cola = values("cola");
    assert_eq!((cola.fun, cola.monotony_penalty), (5, 0));
    assert_eq!(cola.addiction.as_deref(), Some("caffeine"));
    assert_eq!(cola.addiction_potential, 2);
    let cig = values("cig");
    assert_eq!((cig.category.as_str(), cig.fun), ("MED", 5));
    assert_eq!((cig.addiction_potential, cig.serving.healthy), (50, -2));
    assert_eq!((cig.serving.stimulant, cig.serving.portions), (1, 20));
    // BAD_TASTE takes 5 from the -15.
    assert_eq!(values("mutant_bug_organs").fun, -20);
    assert_eq!(vitamins("mutant_bug_organs"), vitamins("offal"));
    assert!(vitamins("offal").contains(&("meat_allergen".to_owned(), 1)));
    assert_eq!(
        vitamins("honeycomb"),
        named(&[("calcium", 1), ("iron", 2), ("vitC", 1)])
    );
    assert_eq!(
        values("honeycomb").allergens,
        ["URSINE_HONEY".to_owned()].into()
    );
    let clam = values("clam");
    assert!(clam.allergens.contains("ALLERGEN_MEAT"));
    assert!(!clam.vitamins.contains_key("meat_allergen"));
    let flesh = values("human_flesh");
    assert_eq!(flesh.materials, ["flesh".to_owned()].into());
    assert!(real()
        .item_definition("human_flesh")
        .unwrap()
        .materials
        .contains("hflesh"));
    assert!(values("antifungal").materials.is_empty());
    assert_eq!(values("aspirin").materials, ["powder".to_owned()].into());
    assert_eq!(values("iv_mutagen").tool.as_deref(), Some("syringe"));
    assert_eq!(values("fungal_seeds").category, "FOOD");
    assert!(real().food_details(kind(real(), "rag")).is_none());
    let count = |test: fn(&crt_core::FoodDetails) -> bool| {
        let ids = real().item_ids();
        ids.filter_map(|id| real().food_details(real().item_kind(id)?))
            .filter(|d| test(d))
            .count()
    };
    assert_eq!(count(|_| true), 1128);
    assert_eq!(count(|d| d.addiction.is_some()), 175);
}

/// The finalize rules that need a fixture: each material is rounded up by
/// itself, an own list keeps the materials out, a relative number raises every
/// vitamin, and NO_VITAMINS removes only vitamins of the type "vitamin".
#[test]
fn vitamin_defaults_edits_and_the_option() {
    let build = |off: bool| {
        let vitamin = |id: &str, kind: &str| json!({"type": "vitamin", "id": id, "vit_type": kind, "name": id});
        let material = |id: &str, edible: bool| {
            json!({"type": "material", "id": id, "name": id, "chip_resist": 1,
                "edible": edible, "vitamins": [["iron", 0.1], ["iron", 9]]})
        };
        let food = |id: &str, more: Value| {
            let mut row = json!({"type": "COMESTIBLE", "id": id, "name": id,
                "comestible_type": "FOOD", "weight": "1 g", "volume": "1 ml",
                "material": ["a", "b", "stone"]});
            row.as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            row
        };
        let mut rows = vec![
            vitamin("iron", "vitamin"),
            vitamin("toxin", "toxin"),
            material("a", true),
            material("b", true),
            material("stone", false),
            food("plain", json!({})),
            food("listed", json!({"vitamins": [["toxin", 2]]})),
            food(
                "more",
                json!({"copy-from": "listed", "relative": {"vitamins": 1}}),
            ),
        ];
        if off {
            rows.push(json!({"type": "EXTERNAL_OPTION", "name": "NO_VITAMINS",
                "stype": "bool", "value": true, "info": "x", "page": "general"}));
        }
        Catalog::from_json(&json!(rows).to_string()).unwrap()
    };
    let of = |data: &Catalog, id: &str| {
        let details = data.food_details(kind(data, id)).unwrap();
        let vitamins = details.vitamins.clone().into_iter().collect::<Vec<_>>();
        (vitamins, details.materials.len())
    };
    let data = build(false);
    // ceil(0.1 * 10 / 2) for each of the two edible materials.
    assert_eq!(of(&data, "plain"), (named(&[("iron", 2)]), 2));
    assert_eq!(of(&data, "listed"), (named(&[("toxin", 2)]), 3));
    assert_eq!(of(&data, "more"), (named(&[("iron", 1), ("toxin", 3)]), 3));
    let data = build(true);
    assert_eq!(of(&data, "plain"), (vec![], 3));
    assert_eq!(of(&data, "more"), (named(&[("toxin", 3)]), 3));
}
