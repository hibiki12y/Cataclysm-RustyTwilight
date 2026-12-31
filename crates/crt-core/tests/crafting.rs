//! Exercise the same requirement and physical inventory paths used during play.
use crt_core::{crafting::RecipeCatalog, Action, Catalog, Item, MapSpec, Outcome, Point, World};
use serde_json::json;
use std::{collections::BTreeMap, path::Path, sync::OnceLock};

fn data() -> (&'static Catalog, &'static RecipeCatalog) {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    let data = DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_for_mission(&root).unwrap()
    });
    (data, data.recipe_catalog().unwrap())
}

fn pos(x: u16) -> Point {
    Point { x, y: 0 }
}
fn fresh<'a>(data: &'a Catalog, terrain: &str) -> World<'a> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["...."],"fill_ter":terrain})).unwrap();
    World::new(spec.build(data).unwrap(), pos(0)).unwrap()
}
fn bytes(w: &World<'_>) -> Vec<u8> {
    serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
}

/// A starter made late in a campaign must wait just as long as the first.
/// Craft both recipes an hour in and compare all their timers after reload.
#[test]
fn a_crafted_starter_waits_from_completion() {
    use crt_core::{character::CharacterProfile, Survivor, UseDenial, Wave, MOVES_PER_TURN};

    let (data, recipes) = data();
    let mut base = fresh(data, "t_floor");
    base.enable_wave(Wave::CURRENT).unwrap();
    let mut profile = CharacterProfile::valley(Survivor::new(data), 15);
    profile.skills.insert("cooking".into(), 10);
    base.set_survivor(profile.survivor(data)).unwrap();
    base.enable_training(&profile).unwrap();
    let bottle = base.place_single_by_id(pos(1), "bottle_plastic").unwrap();
    base.place_liquid(bottle, data.item_kind("water_clean").unwrap(), 2)
        .unwrap();
    for name in ["flour", "pot", "sourdough_starter_uncovered"] {
        base.place_single_by_id(pos(1), name).unwrap();
    }
    for (recipe, delay, count) in [
        ("sourdough_young_uncovered", 200_000, 1),
        ("sourdough_split_uncovered", 180_000, 2),
    ] {
        let mut w = base.clone();
        w.advance_time(3600 * MOVES_PER_TURN).unwrap();
        let made = w.craft(recipes, recipe, 1).unwrap();
        assert!(made.completed);
        assert_eq!(made.produced.len(), count);
        let finished = w.elapsed_moves();
        for &id in &made.produced {
            if w.instance(id).unwrap().position.is_some() {
                assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
            }
        }
        let mut resumed = base.clone();
        resumed
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        let elapsed = (w.elapsed_moves() - finished) as u32 / MOVES_PER_TURN;
        for game in [&w, &resumed] {
            let uses = game.item_uses();
            for &id in &made.produced {
                let action = uses.iter().find(|a| a.item == id).unwrap();
                assert_eq!(
                    action.denial,
                    Some(UseDenial::NotReady(delay - elapsed)),
                    "{recipe}"
                );
            }
        }
    }
}

/// Match the settled C++ dictionary, including overridden recipes, compact
/// duration units, item migrations, alternate heat sources and batch discounts.
#[test]
fn real_recipes_resolve_to_checked_bn_values() {
    let (data, recipes) = data();
    assert_eq!(recipes.recipes.len(), 3238);
    assert_eq!(recipes.known_at_start(&BTreeMap::new()).len(), 314);
    assert!(recipes.recipes.values().all(|r| r.output(data, 1).is_ok()));
    let water = recipes.get("water_clean").unwrap();
    assert_eq!(water.batch_time(1).unwrap(), 30000);
    assert_eq!(water.batch_time(6).unwrap(), 76890);
    assert_eq!(water.output(data, 6).unwrap(), 6);
    assert_eq!(water.requirements.qualities[0][0].id, "BOIL");
    let heat = &water.requirements.tools[0];
    assert_eq!(heat.len(), 23);
    for (id, n) in [("hotplate", 3), ("fake_oven", 3), ("fire", -1)] {
        assert!(heat.iter().any(|c| c.id == id && c.count == n));
    }
    let spear = recipes.get("spear_wood").unwrap();
    let mut skills = BTreeMap::from([("fabrication".to_owned(), 2)]);
    assert!(!spear.can_learn(&skills));
    skills.insert("survival".to_owned(), 1);
    assert!(spear.can_learn(&skills));
    assert_eq!(spear.autolearn.as_ref().unwrap(), &skills);
    assert_eq!(
        recipes.get("mex_chocolate").unwrap().book_learn["family_cookbook"],
        2
    );
    assert_eq!(recipes.get("ai_module").unwrap().time_moves, 540_000);
    assert_eq!(recipes.get("lemonlime_syrup").unwrap().time_moves, 450_000);
    assert_eq!(
        recipes.get("25mm_slug").unwrap().requirements.components[2].len(),
        1
    );
    assert!(recipes
        .get("urban_ghillie")
        .unwrap()
        .requirements
        .components[4]
        .iter()
        .any(|c| c.id == "ballistic_vest_esapi"));
    assert_eq!(recipes.quality("pan", "COOK"), Some(2));
    assert_eq!(recipes.quality("pan", "BOIL"), Some(2));
    assert_eq!(recipes.quality("pan", "HAMMER"), Some(1));
}

/// Copy the external requirements but replace, rather than concatenate,
/// a parent's inline components. Check recursive LIST scaling and duplicate
/// choices against the lower-count alternative.
#[test]
fn inherited_external_lists_and_knowledge_rules() {
    let catalog=RecipeCatalog::from_json(&json!([
        {"type":"recipe","result":"new","id_suffix":"variant","copy-from":"old","components":[[["final",2,"NO_RECOVER"]]]},
        {"type":"recipe","abstract":"old","using":[["base",4]],"time":"1m5s","components":[[["discard",1]]],"byproducts":[["slag"],["slag",2]]},
        {"type":"recipe","result":"secret","flags":["SECRET"],"autolearn":true},
        {"type":"recipe","result":"blocked","never_learn":true},
        {"type":"requirement","id":"base","tools":["knife"],"qualities":[{"id":"CUT","level":-1,"amount":2}],"components":[[["mid",3,"LIST"],["wire",11]]]},
        {"type":"requirement","id":"mid","components":[[["strand",2,"LIST"]],[["unused",1]]]},
        {"type":"requirement","id":"strand","components":[[["wire",2],["rope",1]]]}
    ]).to_string()).unwrap();
    let r = catalog.get("new_variant").unwrap();
    assert_eq!(r.time_moves, 6500);
    assert_eq!(r.byproducts["slag"], 3);
    let needs = &r.requirements;
    assert_eq!(needs.components.len(), 2);
    assert_eq!(
        needs.components[0]
            .iter()
            .map(|c| (c.id.as_str(), c.count))
            .collect::<Vec<_>>(),
        [("wire", 44), ("rope", 24)]
    );
    assert_eq!(needs.components[1][0].id, "final");
    assert!(!needs.components[1][0].recoverable);
    assert_eq!(needs.tools[0][0].count, -1);
    assert_eq!(needs.qualities[0][0].amount, 2);
    assert_eq!(
        catalog
            .known_at_start(&BTreeMap::new())
            .into_iter()
            .collect::<Vec<_>>(),
        ["new_variant"]
    );
}

/// Fail invalid recipes before play. Both inheritance graphs and repeated
/// requirement lists can be cyclic, and scaling must never wrap the count.
#[test]
fn invalid_recipes_reject_cycles_and_overflow() {
    for row in [
        json!({"type":"recipe","result":"x","copy-from":"x"}),
        json!({"type":"recipe","result":"x","tools":[[["foo",0]]]}),
        json!({"type":"recipe","result":"x","components":[[["foo",-1]]]}),
        json!({"type":"recipe","result":"x","using":"missing"}),
        json!({"type":"recipe","result":"x","qualities":[{"id":"CUT","amount":0}]}),
        json!({"type":"recipe","result":"x","time":"3 frogs"}),
        json!({"type":"recipe","result":"x","time":"50000000d"}),
        json!({"type":"requirement","id":"a","components":[[["a",1,"LIST"]]]}),
        json!([{"type":"requirement","id":"a","components":[[["b",2,"LIST"]]]},{"type":"requirement","id":"b","components":[[["z",2147483647]]]}]),
    ] {
        assert!(RecipeCatalog::from_json(&row.to_string()).is_err(), "{row}");
    }
}

/// A knife in hand supplies CUT. Two sticks within reach become separate
/// output ids, while a stick farther away stays exactly where it was.
#[test]
fn batch_crafting_consumes_exact_physical_ids_and_time() {
    let (data, recipes) = data();
    let mut w = fresh(data, "t_floor");
    let knife = w
        .give_starting_item(data.item_kind("pockknife").unwrap())
        .unwrap();
    w.set_survivor(crt_core::Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.wield_starting_item(knife).unwrap();
    let far = w.place_single_by_id(pos(2), "stick").unwrap();
    let before = bytes(&w);
    assert!(w.craft(recipes, "pointy_stick", 1).is_err());
    assert_eq!(before, bytes(&w));
    w.place_item_by_id(pos(1), "stick", 3).unwrap();
    let mut load = w.clone();
    let before = bytes(&w);
    let preview = w.craft_preview(recipes, "pointy_stick", 2).unwrap();
    assert_eq!(before, bytes(&w));
    let made = w.craft(recipes, "pointy_stick", 2).unwrap();
    assert_eq!(preview, made);
    assert_eq!(w.elapsed_moves(), 9600);
    assert_eq!(made.produced.len(), 2);
    assert_eq!(made.consumption.components.len(), 2);
    assert!(made.consumption.reusable.contains(&knife));
    assert_eq!(w.weapon_instance(), Some(knife));
    assert_eq!(w.instance(far).unwrap().position, Some(pos(2)));
    assert_eq!(w.items_at(pos(1)), [(data.item_kind("stick").unwrap(), 1)]);
    assert!(made
        .produced
        .iter()
        .all(|&id| w.item_id(w.instance(id).unwrap().kind) == "pointy_stick"));
    load.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&load), bytes(&w));
}

/// Use real bandage ingredients. Only the chosen charges of the tape and
/// disinfectant are spent, and a plain world can save those opened packs.
#[test]
fn partial_materials_and_bandages_survive_checkpoint() {
    let (data, recipes) = data();
    let mut w = fresh(data, "t_floor");
    w.place_item_by_id(pos(1), "rag", 3).unwrap();
    let tape = w.place_single_by_id(pos(1), "duct_tape").unwrap();
    let cleaner = w.place_single_by_id(pos(1), "disinfectant").unwrap();
    let report = w.craft(recipes, "bandages", 1).unwrap();
    assert_eq!(w.pack_charges(tape), Some(180));
    assert_eq!(w.pack_charges(cleaner), Some(5));
    let bandages = report.produced[0];
    assert_eq!(w.pack_charges(bandages), Some(3));
    assert_eq!(w.instance(bandages).unwrap().kind, Item::Bandage);
    let mut load = fresh(data, "t_floor");
    load.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&load), bytes(&w));
    assert_eq!(
        load.apply(Action::Pickup(bandages)),
        Outcome::PickedUp(Item::Bandage)
    );
    assert_eq!(load.count(Item::Bandage), 3);
}

/// Boil water with a real battery-powered hotplate and a pan. A missing
/// empty vessel blocks the first attempt without using power or water.
#[test]
fn liquid_output_reuses_empty_vessel_and_drains_only_matching_cell() {
    let (data, recipes) = data();
    let mut w = fresh(data, "t_floor");
    let bottle = w.place_single_by_id(pos(1), "bottle_plastic").unwrap();
    let water = w
        .place_liquid(bottle, data.item_kind("water").unwrap(), 2)
        .unwrap();
    let pan = w.place_single_by_id(pos(1), "pan").unwrap();
    let heater = w.place_single_by_id(pos(1), "hotplate").unwrap();
    let cell = w.give_starting_item(Item::Battery).unwrap();
    w.set_charger(pos(1)).unwrap();
    assert!(matches!(
        w.apply(Action::Charge {
            id: cell,
            amount: 20
        }),
        Outcome::Charged(_)
    ));
    let initial = w.battery(cell).unwrap().charges;
    let before = bytes(&w);
    assert!(w.craft(recipes, "water_clean", 1).is_err());
    assert_eq!(bytes(&w), before);
    let report = w.craft(recipes, "water_clean", 2).unwrap();
    assert_eq!(report.consumption.components[0].id, water);
    assert!(report.consumption.reusable.contains(&pan));
    assert!(report.consumption.reusable.contains(&heater));
    let drink = w.contents(bottle).unwrap();
    assert_ne!(drink.id, water);
    assert_eq!(report.produced, [drink.id]);
    assert_eq!(drink.charges, 2);
    assert_eq!(w.item_id(drink.kind), "water_clean");
    assert_eq!(w.battery(cell).unwrap().charges, initial - 6);
}

fn workshop() -> (Catalog, RecipeCatalog) {
    let rows=json!([
        {"type":"terrain","id":"floor","name":"floor","move_cost":2,"symbol":".","flags":["TRANSPARENT"]},
        {"type":"GENERIC","id":"a","weight":"1 g","volume":"1 ml","qualities":[["CUT",1]]},
        {"type":"GENERIC","id":"b","weight":"1 g","volume":"1 ml"},
        {"type":"GENERIC","id":"made","weight":"1 g","volume":"1 ml"},
        {"type":"TOOL","id":"tool","weight":"1 g","volume":"1 ml","max_charges":8,"initial_charges":7},
        {"type":"TOOL","id":"other","copy-from":"tool","sub":"tool","charge_factor":2},
        {"type":"recipe","result":"made","time":17,"components":[[["a",1],["b",1,"NO_RECOVER"]],[["a",1]]],"tools":[[["tool",3]]],"byproducts":[["b",2]]},
        {"type":"recipe","result":"made","id_suffix":"quality","time":10,"components":[[["a",1]]],"qualities":[{"id":"CUT","level":1}]},
        {"type":"recipe","result":"made","id_suffix":"power","time":10,"tools":[[["tool",4]],[["tool",4]]]},
        {"type":"recipe","result":"made","id_suffix":"death","time":"1 m","components":[[["a",1]]]},
        {"type":"TOOL","id":"mine","weight":"100 g","volume":"50 ml","use_action":{"type":"transform","active":true,"target":"armed","target_charges":2}},
        {"type":"TOOL","id":"armed","use_action":{"type":"explosion","explosion":{"damage":500,"radius":4}}}
    ]).to_string();
    (
        Catalog::from_json(&rows).unwrap(),
        RecipeCatalog::from_json(&rows).unwrap(),
    )
}

/// The greedy first choice would consume the sole A twice. Allocate B before
/// A, drain the substitute's scaled charges and create both byproducts.
#[test]
fn alternatives_backtrack_and_tool_power_is_persistent() {
    let (data, recipes) = workshop();
    let mut w = fresh(&data, "floor");
    let a = w.place_single_by_id(pos(1), "a").unwrap();
    let b = w.place_single_by_id(pos(1), "b").unwrap();
    let tool = w.place_single_by_id(pos(1), "other").unwrap();
    let mut saved = w.clone();
    let report = w.craft(&recipes, "made", 1).unwrap();
    assert_eq!(report.moves, 17);
    let inputs = &report.consumption.components;
    assert_eq!((inputs[0].id, inputs[1].id), (b, a));
    assert!(!inputs[0].recoverable);
    assert_eq!(report.byproducts.len(), 2);
    assert!(report
        .byproducts
        .iter()
        .all(|&id| w.item_id(w.instance(id).unwrap().kind) == "b"));
    assert!(w.instance(a).is_none() && w.instance(b).is_none());
    assert_eq!(w.tool_charges(tool), Some(1));
    saved
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&w), bytes(&saved));
}

/// A single tool cannot both disappear into a product and supply its quality.
/// Likewise, two requirements must reserve distinct charges of a shared tool.
#[test]
fn consumed_tool_or_insufficient_shared_charges_cannot_be_reused() {
    let (data, recipes) = workshop();
    let mut w = fresh(&data, "floor");
    let a = w.place_single_by_id(pos(1), "a").unwrap();
    let tool = w.place_single_by_id(pos(1), "tool").unwrap();
    let before = bytes(&w);
    for id in ["made_quality", "made_power", "unknown"] {
        assert!(w.craft(&recipes, id, 1).is_err());
        assert_eq!(bytes(&w), before);
    }
    let spare = w.place_single_by_id(pos(1), "a").unwrap();
    let report = w.craft(&recipes, "made_quality", 1).unwrap();
    assert_eq!(report.consumption.components[0].id, a);
    assert!(report.consumption.reusable.contains(&spare));
    assert_eq!(w.tool_charges(tool), Some(7));
    let second = w.place_single_by_id(pos(1), "tool").unwrap();
    w.craft(&recipes, "made_power", 1).unwrap();
    assert_eq!(w.tool_charges(tool), Some(0));
    assert_eq!(w.tool_charges(second), Some(6));
}

/// A pending explosion must interrupt the ordinary clock while working.
/// The spent material stays gone and a dead crafter receives no product.
#[test]
fn death_interrupts_work_before_output() {
    let (data, recipes) = workshop();
    let mut w = fresh(&data, "floor");
    w.set_survivor(crt_core::Survivor::new(&data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    let a = w.place_single_by_id(pos(1), "a").unwrap();
    let mine = w
        .give_starting_item(data.item_kind("mine").unwrap())
        .unwrap();
    assert_eq!(
        w.apply(Action::Throw {
            id: mine,
            target: pos(1)
        }),
        Outcome::Thrown
    );
    let report = w.craft(&recipes, "made_death", 1).unwrap();
    assert!(!report.completed);
    assert_eq!(w.hp(), 0);
    assert_eq!(w.elapsed_moves(), 200);
    assert!(w.instance(a).is_none());
    assert!(report.produced.is_empty());
}

/// Save a partially completed recipe, walk away and come back. Resuming
/// requires the same site and unchanged recipe and consumes the inputs once.
#[test]
fn work_resumes_from_a_saved_partial_move() {
    let (data, recipes) = workshop();
    let mut w = fresh(&data, "floor");
    let material = w.place_single_by_id(pos(1), "a").unwrap();
    let report = w.craft_for(&recipes, "made_death", 1, 333).unwrap();
    assert_eq!(report.moves, 333);
    assert!(!report.completed);
    assert!(w.instance(material).is_some());
    assert_eq!(w.current_craft().unwrap().remaining(), 5667);
    let mut resumed = fresh(&data, "floor");
    resumed
        .restore_snapshot(
            &serde_json::from_slice(&bytes(&w)).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    assert_eq!(bytes(&resumed), bytes(&w));
    let changed = RecipeCatalog::from_json(
        r#"{"type":"recipe","result":"made","id_suffix":"death","time":"1 m"}"#,
    )
    .unwrap();
    assert!(resumed.craft(&changed, "made_death", 1).is_err());
    assert_eq!(bytes(&resumed), bytes(&w));
    resumed.apply(Action::Step(crt_core::Direction::East));
    let before = bytes(&resumed);
    assert!(resumed.craft(&recipes, "made_death", 1).is_err());
    assert_eq!(bytes(&resumed), before);
    resumed.apply(Action::Step(crt_core::Direction::West));
    let report = resumed.craft(&recipes, "made_death", 1).unwrap();
    assert_eq!(report.moves, 5667);
    assert!(report.completed);
    assert!(resumed.current_craft().is_none());
    assert!(resumed.instance(material).is_none());
    assert!(resumed.craft(&recipes, "made_death", 1).is_err());
}

/// A canceled project leaves tools and ingredients untouched. Corrupted
/// elapsed progress must fail before replacing the receiving world.
#[test]
fn cancel_and_invalid_progress_do_not_issue_products() {
    let (data, recipes) = workshop();
    let mut w = fresh(&data, "floor");
    let material = w.place_single_by_id(pos(1), "a").unwrap();
    w.craft_for(&recipes, "made_death", 1, 13).unwrap();
    let mut save = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    save["inventory"]["craft"]["worked"] = json!(14);
    let mut other = fresh(&data, "floor");
    let before = bytes(&other);
    assert!(other
        .restore_snapshot(&serde_json::from_value(save).unwrap(), |_| unreachable!())
        .is_err());
    assert_eq!(bytes(&other), before);
    assert_eq!(w.cancel_craft().unwrap().unwrap().worked, 13);
    assert!(w.instance(material).is_some());
    assert_eq!(w.instances().count(), 1);
    assert!(w.current_craft().is_none());
}

/// Contained recipes create one vessel per craft. Even if both charges
/// would fit together, two completed crafts must provide two distinct ids.
#[test]
fn packaged_liquid_batch_uses_individual_containers() {
    let rows=json!([
        {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2},
        {"type":"CONTAINER","id":"jar","weight":"10 g","volume":"500 ml","contains":"500 ml","seals":true,"watertight":true},
        {"type":"COMESTIBLE","id":"drink","weight":"100 g","volume":"100 ml","phase":"liquid","container":"jar"},
        {"type":"recipe","result":"drink","time":"5 s","contained":true}
    ]).to_string();
    let data = Catalog::from_json(&rows).unwrap();
    let recipes = RecipeCatalog::from_json(&rows).unwrap();
    let mut w = fresh(&data, "floor");
    let report = w.craft(&recipes, "drink", 2).unwrap();
    let stacks: Vec<_> = w.instances().map(|it| w.contents(it.id).unwrap()).collect();
    assert_eq!(stacks.len(), 2);
    assert!(stacks.iter().all(|s| s.charges == 1));
    assert_eq!(report.produced, [stacks[0].id, stacks[1].id]);
}

/// Disassembly uses one reachable physical copy, not every identical
/// pillow in the pile. The remaining pillow keeps its original id.
#[test]
fn recover_real_components_and_respect_access() {
    use crt_core::crafting::ItemWork;
    let (data, recipes) = data();
    eprintln!(
        "{} disassembly recipes, {} books, {} repair tools",
        recipes.disassembly_count(),
        recipes.book_count(),
        recipes.repair_tool_count()
    );
    assert_eq!(
        (
            recipes.disassembly_count(),
            recipes.book_count(),
            recipes.repair_tool_count()
        ),
        (1878, 332, 22)
    );
    assert!(recipes.disassembly("xlsurvivor_suit").is_none());
    assert!(recipes.disassembly("xlhsurvivor_suit").is_none());
    let mut w = fresh(data, "t_floor");
    let far = w.place_single_by_id(pos(2), "pillow").unwrap();
    let pillow = w.place_single_by_id(pos(1), "pillow").unwrap();
    let keep = w.place_single_by_id(pos(1), "pillow").unwrap();
    let snapshot = bytes(&w);
    assert!(w.item_work(recipes, pillow, ItemWork::Dismantle).is_err());
    assert_eq!(snapshot, bytes(&w));
    let knife = w.place_single_by_id(pos(1), "pockknife").unwrap();
    assert!(w.item_work(recipes, far, ItemWork::Dismantle).is_err());
    let made = w.item_work(recipes, pillow, ItemWork::Dismantle).unwrap();
    assert!(made.completed);
    assert!(made.consumption.reusable.contains(&knife));
    assert_eq!(made.moves, 6000);
    assert!(w.instance(pillow).is_none());
    assert!(w.instance(keep).is_some() && w.instance(far).is_some());
    let recovered = |id: &str| {
        made.produced
            .iter()
            .filter(|&&p| w.item_id(w.instance(p).unwrap().kind) == id)
            .map(|&p| u32::from(w.pack_charges(p).unwrap_or(1)))
            .sum::<u32>()
    };
    assert_eq!(recovered("rag"), 4);
    assert_eq!(recovered("cotton_ball"), 20);
    let mut other = fresh(data, "t_floor");
    other
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&w), bytes(&other));
}

/// A repair spends charges and actual wood only if the damaged copy,
/// matching kit and enough splinters can all be reserved together.
#[test]
fn repair_one_worn_bat_and_preserve_its_identity() {
    use crt_core::crafting::ItemWork;
    let (data, recipes) = data();
    let mut w = fresh(data, "t_floor");
    let bat = w.give_starting_item(Item::Bat).unwrap();
    let spare = w.give_starting_item(Item::Bat).unwrap();
    let kit = w.place_single_by_id(pos(1), "misc_repairkit").unwrap();
    w.set_initial_charge(kit, 20).unwrap();
    assert_eq!(w.damage_weapon(bat), Some(false));
    let snapshot = bytes(&w);
    assert!(w.item_work(recipes, bat, ItemWork::Repair).is_err());
    assert_eq!(snapshot, bytes(&w));
    w.place_item_by_id(pos(1), "splinter", 6).unwrap();
    let result = w.item_work(recipes, bat, ItemWork::Repair).unwrap();
    assert_eq!(result.moves, 1000);
    assert_eq!(w.tool_charges(kit), Some(15));
    assert_eq!(w.weapon_condition(bat).unwrap().damage, 0);
    assert_eq!(w.weapon_condition(spare).unwrap().damage, 0);
    assert_eq!(result.consumption.components[0].kind, "splinter");
    let snapshot = bytes(&w);
    assert!(w.item_work(recipes, bat, ItemWork::Repair).is_err());
    assert_eq!(snapshot, bytes(&w));
    let mut other = fresh(data, "t_floor");
    other
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&w), bytes(&other));
}

/// A cookbook has a real chapter length, learning ceiling and book-only
/// recipes. A low reading skill or an inaccessible book cannot spend a turn.
#[test]
fn study_a_chapter_and_recover_book_paper() {
    use crt_core::crafting::ItemWork;
    let (data, recipes) = data();
    let mut w = fresh(data, "t_floor");
    let profile = crt_core::character::CharacterProfile::valley(crt_core::Survivor::new(data), 15);
    let id = w.place_single_by_id(pos(1), "cookbook").unwrap();
    assert!(w.item_work(recipes, id, ItemWork::Study).is_err());
    w.set_survivor(profile.survivor(data)).unwrap();
    w.enable_training(&profile).unwrap();
    // GENERIC manuals inherit the reading time separately from the style.
    let manual = recipes.chapter("manual_aikido").unwrap();
    assert_eq!((manual.intelligence, manual.moves), (9, 60_000));
    assert_eq!(manual.martial_art.as_deref(), Some("style_aikido"));
    let chapter = recipes.chapter("cookbook").unwrap();
    assert_eq!((chapter.max_level, chapter.moves), (3, 60_000));
    let lesson = w.item_work(recipes, id, ItemWork::Study).unwrap();
    assert!(lesson.learned.contains("liver_onion"));
    assert_eq!(lesson.practice, 40);
    assert_eq!(w.elapsed_moves(), 60_000);
    assert!(w.instance(id).is_some());
    let made = w.item_work(recipes, id, ItemWork::Dismantle).unwrap();
    assert_eq!(made.moves, 800);
    assert!(w.instance(id).is_none());
    let pages = made
        .produced
        .iter()
        .map(|&p| u32::from(w.pack_charges(p).unwrap_or(1)))
        .sum::<u32>();
    assert_eq!(pages, 80);
}

/// What: boiling raw water with a remainder fills an empty carried vessel
/// before empty floor vessels, fails cleanly when no vessel fits, and solid
/// crafts enter a carried bag when space allows (`LP-BUG-02`, `LP-BUG-05`).
/// Why: multi-day crafting must never bury boiled water on the ground or drop
/// fresh food and bandages at the player's feet despite ample free storage.
/// How: carry a raw-water bottle (2 charges), empty canteen, empty bottle,
/// duffelbag, and place an empty bottle on the floor; boil 1 clean water,
/// check `water_clean` lands in the carried canteen while source keeps 1 raw
/// charge; also craft `bandages_makeshift` into the bag and verify snapshot
/// round-trip.
#[test]
fn water_clean_prefers_carried_vessel_and_solid_crafts_stow_in_bag() {
    let (data, recipes) = data();
    let water = data.item_kind("water").unwrap();
    let clean = data.item_kind("water_clean").unwrap();
    let setup = |wave: crt_core::Wave| {
        let mut w = fresh(data, "t_floor");
        w.enable_wave(wave).unwrap();
        w.set_survivor(crt_core::Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_needs().unwrap();
        let bag_kind = data.item_kind("duffelbag").unwrap();
        let bag = w.give_starting_item(bag_kind).unwrap();
        (w, bag, bag_kind)
    };

    let (mut w, bag, bag_kind) = setup(crt_core::Wave::CURRENT);
    let source = w.place_single_by_id(pos(1), "bottle_plastic").unwrap();
    w.place_liquid(source, water, 2).unwrap();
    let canteen = w
        .give_starting_item(data.item_kind("canteen").unwrap())
        .unwrap();
    let carried_empty = w
        .give_starting_item(data.item_kind("bottle_plastic").unwrap())
        .unwrap();
    assert_eq!(
        w.apply(Action::ToggleInstance(bag)),
        Outcome::Worn(bag_kind)
    );
    assert!(matches!(
        w.apply(Action::Pickup(source)),
        Outcome::PickedUp(_)
    ));
    let ground_empty = w.place_single_by_id(pos(1), "bottle_plastic").unwrap();
    w.place_single_by_id(pos(1), "pan").unwrap();
    let hotplate = w.place_single_by_id(pos(1), "hotplate").unwrap();
    let cell = w.place_single_by_id(pos(1), "medium_battery_cell").unwrap();
    assert!(matches!(
        w.apply(Action::Pickup(cell)),
        Outcome::PickedUp(_)
    ));
    w.set_charger(pos(1)).unwrap();
    assert_eq!(
        w.apply(Action::Charge {
            id: cell,
            amount: 10
        }),
        Outcome::Charged(10)
    );
    assert!(hotplate > 0);
    let report = w.craft(recipes, "water_clean", 1).unwrap();
    assert!(report.completed);
    assert_eq!(
        w.contents(source).map(|s| (s.kind, s.charges)),
        Some((water, 1))
    );
    assert_eq!(
        w.contents(canteen).map(|s| (s.kind, s.charges)),
        Some((clean, 1))
    );
    assert!(w.contents(carried_empty).is_none());
    assert!(w.contents(ground_empty).is_none());

    // Without any empty vessel, crafting refuses cleanly without draining source water.
    // A later game pours it into the pan on the ground, as BN offers.
    let old = crt_core::Wave::of_release("0.210.0").unwrap();
    let (mut full, full_bag, full_bag_kind) = setup(old);
    let only = full.place_single_by_id(pos(1), "bottle_plastic").unwrap();
    full.place_liquid(only, water, 2).unwrap();
    assert_eq!(
        full.apply(Action::ToggleInstance(full_bag)),
        Outcome::Worn(full_bag_kind)
    );
    assert!(matches!(
        full.apply(Action::Pickup(only)),
        Outcome::PickedUp(_)
    ));
    full.place_single_by_id(pos(1), "pan").unwrap();
    full.place_single_by_id(pos(1), "hotplate").unwrap();
    let full_cell = full
        .place_single_by_id(pos(1), "medium_battery_cell")
        .unwrap();
    assert!(matches!(
        full.apply(Action::Pickup(full_cell)),
        Outcome::PickedUp(_)
    ));
    full.set_charger(pos(1)).unwrap();
    full.apply(Action::Charge {
        id: full_cell,
        amount: 10,
    });
    let before = bytes(&full);
    assert!(full.craft(recipes, "water_clean", 1).is_err());
    assert_eq!(bytes(&full), before);

    // Crafted solid items enter carried storage when space allows.
    w.place_item_by_id(pos(1), "rag", 3).unwrap();
    let made = w.craft(recipes, "bandages_makeshift", 1).unwrap();
    assert!(made.completed);
    let bandage = made.produced[0];
    assert_eq!(w.instance(bandage).unwrap().position, None);
    let mut loaded = fresh(data, "t_floor");
    loaded.enable_wave(crt_core::Wave::CURRENT).unwrap();
    loaded.set_survivor(crt_core::Survivor::new(data)).unwrap();
    loaded.enable_injuries().unwrap();
    loaded.enable_combat().unwrap();
    loaded.enable_needs().unwrap();
    loaded.set_charger(pos(1)).unwrap();
    loaded
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&loaded), bytes(&w));
    assert_eq!(loaded.instance(bandage).unwrap().position, None);

    // Closed-wave (0.209.0) campaigns keep crafting output on the floor.
    let (mut old, old_bag, old_bag_kind) = setup(crt_core::Wave::of_release("0.209.0").unwrap());
    assert_eq!(
        old.apply(Action::ToggleInstance(old_bag)),
        Outcome::Worn(old_bag_kind)
    );
    old.place_item_by_id(pos(1), "rag", 1).unwrap();
    let old_made = old.craft(recipes, "bandages_makeshift", 1).unwrap();
    assert_eq!(
        old.instance(old_made.produced[0]).unwrap().position,
        Some(pos(0))
    );

    // Closed-wave (0.209.0) campaigns also keep ground-first liquid vessel order.
    let (mut old2, old2_bag, old2_bag_kind) = setup(crt_core::Wave::of_release("0.209.0").unwrap());
    let old_carried = old2
        .give_starting_item(data.item_kind("canteen").unwrap())
        .unwrap();
    assert_eq!(
        old2.apply(Action::ToggleInstance(old2_bag)),
        Outcome::Worn(old2_bag_kind)
    );
    let old_src = old2.place_single_by_id(pos(1), "bottle_plastic").unwrap();
    old2.place_liquid(old_src, water, 2).unwrap();
    let old_ground = old2.place_single_by_id(pos(1), "bottle_plastic").unwrap();
    old2.place_single_by_id(pos(1), "pan").unwrap();
    old2.place_single_by_id(pos(1), "hotplate").unwrap();
    let old_cell = old2
        .place_single_by_id(pos(1), "medium_battery_cell")
        .unwrap();
    assert!(matches!(
        old2.apply(Action::Pickup(old_cell)),
        Outcome::PickedUp(_)
    ));
    old2.set_charger(pos(1)).unwrap();
    old2.apply(Action::Charge {
        id: old_cell,
        amount: 10,
    });
    assert!(old2.craft(recipes, "water_clean", 1).unwrap().completed);
    assert_eq!(
        old2.contents(old_ground).map(|s| (s.kind, s.charges)),
        Some((clean, 1))
    );
    assert!(old2.contents(old_carried).is_none());

    // An overburdened survivor of an older game falls back to an empty ground
    // vessel instead of failing. New games do not look at the weight.
    let (mut heavy, hbag, hbag_kind) = setup(crt_core::Wave::of_release("0.211.0").unwrap());
    heavy.set_manual_pickup(true);
    let h_canteen = heavy
        .give_starting_item(data.item_kind("canteen").unwrap())
        .unwrap();
    assert_eq!(
        heavy.apply(Action::ToggleInstance(hbag)),
        Outcome::Worn(hbag_kind)
    );
    let h_cell = heavy
        .place_single_by_id(pos(1), "medium_battery_cell")
        .unwrap();
    assert!(matches!(
        heavy.apply(Action::Pickup(h_cell)),
        Outcome::PickedUp(_)
    ));
    heavy.set_charger(pos(1)).unwrap();
    heavy.apply(Action::Charge {
        id: h_cell,
        amount: 10,
    });
    while heavy.load().can_lift(250_000, false) {
        let piece = heavy.place_single_by_id(pos(1), "rock").unwrap();
        if !matches!(heavy.apply(Action::Pickup(piece)), Outcome::PickedUp(_)) {
            break;
        }
    }
    assert!(!heavy.load().can_lift(250_000, false));
    let h_src = heavy.place_single_by_id(pos(1), "bottle_plastic").unwrap();
    heavy.place_liquid(h_src, water, 2).unwrap();
    let h_ground = heavy.place_single_by_id(pos(1), "bottle_plastic").unwrap();
    heavy.place_single_by_id(pos(1), "pan").unwrap();
    heavy.place_single_by_id(pos(1), "hotplate").unwrap();
    assert!(heavy.craft(recipes, "water_clean", 1).unwrap().completed);
    assert!(heavy.contents(h_canteen).is_none());
    assert_eq!(
        heavy.contents(h_ground).map(|s| (s.kind, s.charges)),
        Some((clean, 1))
    );
}

#[path = "crafting/workshop.rs"]
mod workshop;

#[path = "crafting/ingredients.rs"]
mod ingredients;

#[path = "crafting/outcome.rs"]
mod outcome;

#[path = "crafting/held_parts.rs"]
mod held_parts;

#[path = "crafting/furniture.rs"]
mod furniture;

#[path = "crafting/learning.rs"]
mod learning;

#[path = "crafting/resume.rs"]
mod resume;

#[path = "crafting/salvage.rs"]
mod salvage;

/// What: water in a bucket is an ingredient, clean water goes into the glass
/// in the hand and not into the one in the bag, and a full pot boils nothing.
/// Why: BN `crafting.cpp` fills open vessels in the hand or on the ground, and
/// `item::get_quality` gives BOIL only to an empty vessel.
/// How: stand beside a bucket of water with a full pot as the only thing to
/// boil in, then add a pan and craft.
#[test]
fn open_vessels_supply_and_receive_the_liquid_of_a_recipe() {
    let (data, recipes) = data();
    let kind = |id: &str| data.item_kind(id).unwrap();
    let mut w = fresh(data, "t_floor");
    w.enable_wave(crt_core::Wave::CURRENT).unwrap();
    w.set_survivor(crt_core::Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    let held = w.give_starting_item(kind("wine_glass")).unwrap();
    let stowed = w.give_starting_item(kind("wine_glass")).unwrap();
    let cell = w.give_starting_item(kind("medium_battery_cell")).unwrap();
    w.wield_starting_item(held).unwrap();
    let bucket = w.place_single_by_id(pos(1), "bucket").unwrap();
    w.place_liquid(bucket, kind("water"), 3).unwrap();
    let pot = w.place_single_by_id(pos(1), "pot").unwrap();
    w.place_liquid(pot, kind("water"), 1).unwrap();
    w.place_single_by_id(pos(1), "hotplate").unwrap();
    w.set_charger(pos(1)).unwrap();
    let said = w.apply(Action::Charge {
        id: cell,
        amount: 10,
    });
    assert_eq!(said, Outcome::Charged(10));

    assert!(
        w.craft(recipes, "water_clean", 1).is_err(),
        "the pot is full"
    );
    w.place_single_by_id(pos(1), "pan").unwrap();
    assert!(w.craft(recipes, "water_clean", 1).unwrap().completed);
    let left = |id| w.contents(id).map(|s| (s.kind, s.charges));
    assert_eq!(left(held), Some((kind("water_clean"), 1)));
    assert_eq!(left(stowed), None);
    let water = [bucket, pot].map(|id| left(id).map_or(0, |(_, n)| n));
    assert_eq!(water.iter().sum::<u16>(), 3);
    let copy: crt_core::WorldSnapshot = serde_json::from_slice(&bytes(&w)).unwrap();
    assert_eq!(serde_json::to_vec(&copy).unwrap(), bytes(&w));
}

/// What: a reader needs light. Why: BN refuses a book in the dark
/// (`avatar::get_book_reader`) and reads slower in dim light
/// (`avatar::time_to_read`), and a game of an older release goes on without
/// it. How: read a chapter at noon and at midnight in the open. Then wait for
/// the dusk and open the book in its last light: the chapter takes longer and
/// is read to its end after dark, but the next one cannot be opened.
#[test]
fn a_book_needs_light() {
    use crt_core::{
        character::CharacterProfile, crafting::ItemWork, Action, Calendar, Survivor, Wave,
    };
    let (data, recipes) = data();
    let reader = |wave: Wave, hour| {
        let mut w = fresh(data, "t_grass");
        w.enable_wave(wave).unwrap();
        let profile = CharacterProfile::valley(Survivor::new(data), 15);
        w.set_survivor(profile.survivor(data)).unwrap();
        w.enable_training(&profile).unwrap();
        w.enable_senses(Calendar::new(0, hour, 30).unwrap())
            .unwrap();
        w.enable_repair_outcomes(7).unwrap();
        let id = w.place_single_by_id(pos(1), "cookbook").unwrap();
        (w, id)
    };
    let study = |w: &mut World<'_>, id, budget| {
        w.item_work_for(recipes, id, ItemWork::Study, budget, &Default::default())
    };
    let old = Wave::of_release("0.219.0").unwrap();
    let noon = 60_000;
    for (wave, hour) in [(old, 12), (old, 0), (Wave::CURRENT, 12)] {
        let (mut w, id) = reader(wave, hour);
        assert_eq!(study(&mut w, id, u32::MAX).unwrap().moves, noon);
    }
    let refused = |w: &mut World<'_>, id| {
        let before = bytes(w);
        let error = study(w, id, u32::MAX).unwrap_err();
        assert_eq!(error.to_string(), "too dark to read");
        assert_eq!(bytes(w), before);
    };
    let (mut w, id) = reader(Wave::CURRENT, 0);
    refused(&mut w, id);
    let (mut w, id) = reader(Wave::CURRENT, 19);
    while w.lit_reading_minute(0) <= 2 * w.reading_minute(0) {
        assert!(w.elapsed_moves() < 2 * 360_000, "no dusk");
        w.apply(Action::Wait);
    }
    assert!(!w.too_dark_to_read());
    let first = study(&mut w, id, 6_000).unwrap();
    let total = first.moves + first.remaining.unwrap();
    assert!((2 * noon + 1..=4 * noon).contains(&total), "{total}");
    while !w.too_dark_to_read() {
        assert!(!study(&mut w, id, 6_000).unwrap().completed);
    }
    assert!(study(&mut w, id, u32::MAX).unwrap().completed);
    refused(&mut w, id);
}

/// What: the mood of a book. Why: BN pays for the time of reading with joy,
/// `get_book_fun_for`, and a game of an older release goes on without it. How:
/// ask for the joy of four books by the traits of the reader, then read five
/// chapters of a novel, before and after the rule. The mood comes at the end
/// of a chapter, and it can hold that of three chapters.
#[test]
fn a_book_gives_the_mood_of_bn() {
    use crt_core::{character::CharacterProfile, crafting::ItemWork, Survivor, Wave};
    let (data, recipes) = data();
    let reader = |wave: &str, traits: &[&str]| {
        let mut w = fresh(data, "t_floor");
        w.enable_wave(Wave::of_release(wave).unwrap()).unwrap();
        let mut profile = CharacterProfile::valley(Survivor::new(data), 15);
        profile
            .traits
            .extend(traits.iter().map(|&id| id.to_owned()));
        w.set_survivor(profile.survivor(data)).unwrap();
        w.enable_training(&profile).unwrap();
        w.enable_repair_outcomes(7).unwrap();
        w
    };
    let books = [
        "novel_scifi",
        "holybook_bible1",
        "cookbook_human",
        "manual_pistol",
    ];
    for (traits, joys) in [
        (&[][..], [2, 1, -5, 0]),
        (&["SPIRITUAL"], [2, 3, -5, 0]),
        (&["CANNIBAL", "LOVES_BOOKS"], [3, 2, 6, 1]),
    ] {
        let w = reader("0.212.0", traits);
        assert_eq!(books.map(|id| w.book_fun(recipes, id)), joys, "{traits:?}");
        let w = reader("0.211.0", traits);
        assert_eq!(books.map(|id| w.book_fun(recipes, id)), [0; 4]);
    }
    for (wave, first) in [("0.212.0", Some(10)), ("0.211.0", None)] {
        let mut w = reader(wave, &[]);
        let id = w.place_single_by_id(pos(1), "novel_scifi").unwrap();
        let mood = |w: &World<'_>| {
            let mut all = w.training().unwrap().morale_sources().into_iter();
            all.find(|row| row.kind == "morale_book")
                .map(|row| row.points)
        };
        let study = |w: &mut World<'_>, budget| {
            let action = ItemWork::Study;
            w.item_work_for(recipes, id, action, budget, &Default::default())
                .unwrap()
        };
        assert!(!study(&mut w, 6_000).completed);
        assert_eq!(mood(&w), None);
        let mut moods = Vec::new();
        for _ in 0..5 {
            assert!(study(&mut w, u32::MAX).completed);
            moods.push(mood(&w));
        }
        assert_eq!(moods[0], first);
        assert_eq!(moods[1] > first, first.is_some());
        assert!(moods.iter().all(|&points| points <= Some(30)));
    }
}

/// What: per-copy chapter tracking halves `fun` (> 1) after all chapters are
/// read (`BOOK_CHAPTERS`, `#229`). Why: matches BN `get_book_fun_for` for mod
/// books like Aftershock's `afs_librarian_book` (`chapters: 30, fun: 6`).
/// How: read a 2-chapter fun-6 book twice (still 6), verify a third read halves
/// to 3, a second unread copy stays 6, snapshot round-trips, and `0.230.0` stays 6.
#[test]
fn book_fun_halves_after_reading_all_chapters() {
    use crt_core::{
        character::CharacterProfile,
        crafting::{ItemWork, RecipeCatalog},
        Catalog, MapSpec, Survivor, Wave,
    };
    let records = serde_json::json!([
        {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2},
        {"type":"morale_type","id":"morale_book","text":"Enjoyed reading %s"},
        {"type":"BOOK","id":"mod_novel","name":{"str":"Housefly"},"symbol":"?",
         "weight":"700 g","volume":"750 ml","intelligence":8,"time":1,"chapters":2,"fun":6}
    ]);
    let temp = std::env::temp_dir().join(format!("crt-book-chapters-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp);
    std::fs::create_dir_all(&temp).unwrap();
    std::fs::write(temp.join("books.json"), records.to_string()).unwrap();
    let data = Catalog::load_for_mission(&temp).unwrap();
    let recipes = RecipeCatalog::load(&temp).unwrap();
    let make = |wave: Wave| {
        let spec: MapSpec =
            serde_json::from_value(serde_json::json!({"rows":["..."],"fill_ter":"t_floor"}))
                .unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(wave).unwrap();
        let profile = CharacterProfile::valley(Survivor::new(&data), 15);
        w.set_survivor(profile.survivor(&data)).unwrap();
        w.enable_training(&profile).unwrap();
        w.enable_repair_outcomes(7).unwrap();
        let a = w
            .give_starting_item(data.item_kind("mod_novel").unwrap())
            .unwrap();
        let b = w
            .give_starting_item(data.item_kind("mod_novel").unwrap())
            .unwrap();
        (w, a, b)
    };
    let study = |w: &mut World<'_>, id: u64| {
        w.item_work_for(&recipes, id, ItemWork::Study, u32::MAX, &Default::default())
            .unwrap()
    };

    let (mut w, a, b) = make(Wave::CURRENT);
    assert_eq!(w.book_fun_for(&recipes, a, "mod_novel"), 6);
    assert!(study(&mut w, a).completed);
    assert_eq!(w.book_fun_for(&recipes, a, "mod_novel"), 6);
    assert!(study(&mut w, a).completed);
    assert_eq!(w.book_fun_for(&recipes, a, "mod_novel"), 3);
    assert_eq!(w.book_fun_for(&recipes, b, "mod_novel"), 6);

    let snap = w.snapshot().unwrap();
    let (mut restored, _, _) = make(Wave::CURRENT);
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    assert_eq!(restored.book_fun_for(&recipes, a, "mod_novel"), 3);
    assert_eq!(restored.book_fun_for(&recipes, b, "mod_novel"), 6);

    let (mut old, old_a, _) = make(Wave::of_release("0.230.0").unwrap());
    assert!(study(&mut old, old_a).completed);
    assert!(study(&mut old, old_a).completed);
    assert_eq!(old.book_fun_for(&recipes, old_a, "mod_novel"), 6);
    let _ = std::fs::remove_dir_all(&temp);
}
