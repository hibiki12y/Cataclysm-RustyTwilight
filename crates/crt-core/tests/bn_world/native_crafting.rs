//! Unfinished items of a BN save. The numbers are those of the capture
//! `crafting`: a pot helmet takes 12,000 moves, four rags and one pot.
use super::*;
use crt_core::{character::UnfinishedCraft, crafting::RecipeCatalog};
use std::collections::BTreeMap;

const NO_RECIPE: &str = "An unfinished item without a readable recipe was kept without its work.";
const LOST_PARTS: &str = "Some ingredients of an unfinished item were omitted.";
const OMITTED: &str = "The BN activity in progress was omitted: crafting.";

fn recipes() -> &'static RecipeCatalog {
    data().recipe_catalog().unwrap()
}

/// A pot helmet half way, as BN wrote it.
fn helmet(counter: u32) -> Value {
    json!({"typeid":"craft","id":77,"charges":1,"item_counter":counter,
    "item_vars":{"craft_tools_fully_prepaid":"1","item_label":"Hat"},
    "components":[{"typeid":"rag","charges":4},{"typeid":"pot"}],
    "craft_data":{"making":"pot_helmet","next_failure_point":20000000,"tools_to_continue":true,
        "comps_used":[{"type":"rag","count":4,"recoverable":true},
            {"type":"pot","count":1,"recoverable":true}],
        "cached_tool_selections":[]}})
}

fn activity(target: u64, counter: u32) -> Value {
    json!({"type":"ACT_CRAFT","targets":[target],"auto_resume":false,
    "actor":{"actor_type":"ACT_CRAFT","actor_data":
        {"recipe":"pot_helmet","batch_size":1,"craft_counter":counter}}})
}

/// The stacks of the map, at the survivor's square (5,5) or beside it.
fn floor(files: &Files, stacks: &[(u16, u16, Value)]) {
    let mut top = map();
    let flat: Vec<Value> = stacks
        .iter()
        .flat_map(|(x, y, items)| [json!(x), json!(y), items.clone()])
        .collect();
    top[0]["items"] = json!(flat);
    files.map(&top);
}

fn player(files: &Files, members: &[(&str, Value)]) {
    edit_native(files, "test.sav", |s| {
        for (key, value) in members {
            s["player"][*key] = value.clone();
        }
    });
}

/// The work of every unfinished item of a world, carried ones first.
fn works(w: &World<'_>) -> Vec<(bool, UnfinishedCraft)> {
    let mut found: Vec<_> = w
        .instances()
        .filter_map(|it| {
            let work = w.item_state(it.id)?.craft.as_deref()?;
            Some((it.position.is_some(), work.clone()))
        })
        .collect();
    found.sort_by_key(|(floor, work)| (*floor, work.counter));
    found
}

fn count(w: &World<'_>, id: &str) -> usize {
    w.instances().filter(|it| w.item_id(it.kind) == id).count()
}

fn start_running(save: &BnSave) -> World<'static> {
    let mut w = start(save);
    let work = save.running_craft().expect("a running craft").clone();
    assert!(w.start_imported_craft(recipes(), &work).unwrap());
    w
}

fn moves_left(w: &World<'_>) -> u32 {
    w.current_craft().expect("a job").remaining()
}

/// The next steps of a restored copy give the same bytes.
fn same_after_reload(save: &BnSave, w: &mut World<'static>, budget: u32) {
    let text = serde_json::to_vec(save).unwrap();
    let save: BnSave = serde_json::from_slice(&text).unwrap();
    let mut other = start(&save);
    other
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    for world in [&mut *w, &mut other] {
        world.craft_for(recipes(), "pot_helmet", 1, budget).unwrap();
    }
    assert_eq!(
        serde_json::to_value(w.snapshot().unwrap()).unwrap(),
        serde_json::to_value(other.snapshot().unwrap()).unwrap()
    );
}

/// What: an item that BN left unfinished, carried or on the floor, comes with
/// its recipe, progress, batch and consumed ingredients. Why: without them
/// the work and the materials are lost. How: one of each, then a checkpoint.
#[test]
fn unfinished_items_keep_recipe_progress_and_ingredients() {
    let files = Files::new();
    let mut second = helmet(1_234_567);
    second["charges"] = json!(2);
    second["components"] = json!([{"typeid":"rag","charges":8},{"typeid":"pot"},{"typeid":"pot"}]);
    second["craft_data"]["comps_used"] = json!([{"type":"rag","count":8},{"type":"pot","count":2}]);
    second["craft_data"]["next_failure_point"] = json!(1_000_000);
    floor(&files, &[(6, 5, json!([second]))]);
    player(
        &files,
        &[
            ("worn", json!([{"typeid":"backpack_giant"}])),
            ("inv", json!([helmet(5_000_000)])),
        ],
    );
    let save = files.load().unwrap();
    assert!(!save
        .warnings()
        .iter()
        .any(|w| w.contains("Active tools") || w.contains("ingredients")));
    let mut w = start(&save);
    let found = works(&w);
    assert_eq!(found.len(), 2);
    let (carried, lying) = (&found[0].1, &found[1].1);
    assert!(!found[0].0 && found[1].0);
    let needed = |rag, pot| BTreeMap::from([("rag".to_owned(), rag), ("pot".to_owned(), pot)]);
    assert_eq!(
        (carried.recipe.as_str(), carried.batch, carried.counter),
        ("pot_helmet", 1, 5_000_000)
    );
    assert_eq!((carried.failure, carried.prepaid), (None, true));
    assert_eq!(carried.needed, needed(4, 1));
    let kinds = |work: &UnfinishedCraft| {
        work.parts
            .iter()
            .map(|p| (p.id.clone(), p.charges))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        kinds(carried),
        [("rag".into(), Some(4)), ("pot".into(), None)]
    );
    assert_eq!((lying.batch, lying.counter), (2, 1_234_567));
    assert_eq!(lying.failure, Some(1_000_000));
    assert_eq!(lying.needed, needed(8, 2));
    assert_eq!(lying.parts.len(), 3);
    let labelled = w
        .instances()
        .filter_map(|it| w.item_state(it.id))
        .filter(|s| s.craft.is_some());
    for state in labelled {
        assert_eq!(
            state.vars,
            BTreeMap::from([("item_label".to_owned(), "Hat".to_owned())])
        );
    }
    assert!(save.running_craft().is_none());
    let snapshot = w.snapshot().unwrap();
    let text = serde_json::to_vec(&save).unwrap();
    let save: BnSave = serde_json::from_slice(&text).unwrap();
    w = start(&save);
    w.restore_snapshot(&snapshot, |_| unreachable!()).unwrap();
    assert_eq!(works(&w), found);
}

/// What: a craft that was running goes on at once as the current job, with
/// the moves that are left. Why: the acceptance of the package. How: the
/// capture's case on the own square, half of 12,000 moves; finish it and
/// compare a reload before and in the middle of the rest.
#[test]
fn a_running_craft_goes_on_at_once() {
    let files = Files::new();
    floor(&files, &[(5, 5, json!([helmet(5_000_000)]))]);
    player(&files, &[("activity", activity(77, 5_000_000))]);
    let save = files.load().unwrap();
    assert!(!save.warnings().iter().any(|w| w.contains("BN activity")));
    let mut w = start_running(&save);
    assert_eq!(count(&w, "craft"), 0);
    let job = w.current_craft().unwrap();
    assert_eq!((job.recipe.as_str(), job.worked), ("pot_helmet", 0));
    assert_eq!((moves_left(&w), w.elapsed_moves()), (6000, 0));
    same_after_reload(&save, &mut w, 100);
    assert_eq!(moves_left(&w), 5900);
    same_after_reload(&save, &mut w, 100);
    while w.current_craft().is_some() {
        let report = w.craft_for(recipes(), "pot_helmet", 1, 60_000).unwrap();
        assert!(report.consumption.components.is_empty());
    }
    assert!(w.current_craft().is_none());
    assert_eq!(
        (count(&w, "pot_helmet"), count(&w, "rag"), count(&w, "pot")),
        (1, 0, 0)
    );
}

/// What: progress that is no round number. Why: BN keeps ten-millionths and
/// CRT counts moves. How: 4,123,456 of 12,000 moves leaves 7,051.86.
#[test]
fn uneven_progress_keeps_its_fraction() {
    let files = Files::new();
    floor(&files, &[(5, 5, json!([helmet(4_123_456)]))]);
    player(&files, &[("activity", activity(77, 4_123_456))]);
    let w = start_running(&files.load().unwrap());
    assert_eq!(moves_left(&w), 7052);
}

/// What: the counter of the item counts, not the copy in the activity. Why:
/// a mistake lowers the item after BN made the copy. How: they differ.
#[test]
fn the_item_counts_not_the_activity() {
    let files = Files::new();
    floor(&files, &[(5, 5, json!([helmet(3_000_000)]))]);
    player(&files, &[("activity", activity(77, 5_000_000))]);
    let w = start_running(&files.load().unwrap());
    assert_eq!(moves_left(&w), 8400);
}

/// What: the item is found without its number, also beside the survivor.
/// Why: CRT keeps no number of a floor item. How: a named target on the own
/// square and next to it; of two crafts the one with the activity's progress.
/// Without a named target BN looks at the own square only.
#[test]
fn a_craft_on_the_floor_is_found_by_its_recipe() {
    let mut lying = helmet(5_000_000);
    lying.as_object_mut().unwrap().remove("id");
    let mut other = lying.clone();
    other["item_counter"] = json!(2_000_000);
    for (square, stack, target, expected) in [
        (5, json!([lying]), 4711, Some(6000)),
        (6, json!([lying]), 4711, Some(6000)),
        (6, json!([other, lying]), 4711, Some(6000)),
        (6, json!([lying]), 0, None),
        (5, json!([lying]), 0, Some(6000)),
        (7, json!([lying]), 4711, None),
    ] {
        let files = Files::new();
        floor(&files, &[(square, 5, stack)]);
        player(&files, &[("activity", activity(target, 5_000_000))]);
        let save = files.load().unwrap();
        assert_eq!(
            save.warnings().contains(OMITTED),
            expected.is_none(),
            "{square} {target}"
        );
        match expected {
            Some(moves) => assert_eq!(moves_left(&start_running(&save)), moves),
            None => assert!(save.running_craft().is_none()),
        }
    }
}

/// What: with no usable number, BN takes the first craft of the recipe in
/// weapon, worn, pack. Why: the profile holds the worn items first. How: a
/// craft as weapon and one in the pack; a target of another recipe is not
/// taken.
#[test]
fn a_carried_craft_is_found_in_the_order_of_bn() {
    let files = Files::new();
    let mut held = helmet(2_000_000);
    held["id"] = json!(5);
    let mut stored = helmet(8_000_000);
    stored["id"] = json!(6);
    let mut box_work = helmet(1_000_000);
    box_work["craft_data"]["making"] = json!("another");
    player(
        &files,
        &[
            ("weapon", held),
            ("worn", json!([{"typeid":"backpack"}])),
            ("inv", json!([stored, box_work])),
        ],
    );
    for (target, counter) in [(0, 2_000_000), (6, 8_000_000), (77, 2_000_000)] {
        player(&files, &[("activity", activity(target, 1))]);
        let save = files.load().unwrap();
        assert_eq!(save.running_craft().unwrap().counter, counter, "{target}");
    }
}

/// What: interrupted work waits for the player, unless BN stopped only for
/// breath. Why: BN restarts a queued activity only with `auto_resume`. How:
/// the capture's `queued` save, then the pause for breath. No notice for an
/// item that came.
#[test]
fn interrupted_work_waits() {
    let files = Files::new();
    floor(&files, &[(5, 5, json!([helmet(5_000_000)]))]);
    let mut waiting = activity(77, 5_000_000);
    player(
        &files,
        &[
            ("activity", json!({"type":"ACT_NULL"})),
            ("backlog", json!([waiting])),
        ],
    );
    let save = files.load().unwrap();
    assert!(save.running_craft().is_none());
    assert!(!save.warnings().iter().any(|w| w.contains("crafting")));
    assert_eq!(works(&start(&save)).len(), 1);
    waiting["auto_resume"] = json!(true);
    player(
        &files,
        &[
            ("activity", json!({"type":"ACT_WAIT_STAMINA"})),
            ("backlog", json!([waiting])),
        ],
    );
    let save = files.load().unwrap();
    assert_eq!(save.running_craft().unwrap().counter, 5_000_000);
}

/// What: a craft that the survivor cannot reach is named, and keeps its work.
/// Why: CRT cannot go on with it. How: in the cargo of the bicycle.
#[test]
fn a_craft_out_of_reach_is_named() {
    let files = Files::new();
    let mut top = map();
    top[0]["vehicles"][0]["parts"][1]["items"] = json!([helmet(5_000_000)]);
    files.map(&top);
    player(&files, &[("activity", activity(77, 5_000_000))]);
    let save = files.load().unwrap();
    assert!(save.warnings().contains(OMITTED));
    assert!(save.running_craft().is_none());
    let text = serde_json::to_string(&save).unwrap();
    assert!(text.contains("\"recipe\":\"pot_helmet\""));
}

/// An unfinished craft freezes the rot of each part. Take it apart after
/// time has passed and check both a loose fruit and a contained drink.
#[test]
fn negative_rot_in_parts_waits_until_the_craft_is_taken_apart() {
    let files = Files::new();
    let job = json!({"typeid":"craft","craft_data":{"making":"milkshake"},"components":[
        {"typeid":"apple","rot":-37},
        {"typeid":"bottle_plastic","contents":{"items":[{"typeid":"milk","charges":1,"rot":-23}]}}
    ]});
    player(&files, &[("inv", json!([job]))]);
    let save = files.load().unwrap();
    let make = || {
        let mut w = start(&save);
        w.enable_ingredient_age().unwrap();
        w
    };
    let mut w = make();
    let craft = w
        .instances()
        .find(|i| w.item_id(i.kind) == "craft")
        .unwrap()
        .id;
    w.advance_time(2_300).unwrap();
    w.take_apart_craft(craft).unwrap();
    let mut copy = make();
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    for (kind, bonus) in [("apple", 37), ("bottle_plastic", 23)] {
        let id = copy
            .instances()
            .find(|i| copy.item_id(i.kind) == kind)
            .unwrap()
            .id;
        let held = copy.food(id).unwrap();
        assert_eq!(
            held.remaining_seconds(),
            Some(held.stats.spoils_seconds + bonus)
        );
    }
}

/// What: an ingredient that CRT cannot take never stops the import. Why: such
/// a save loaded before the work was read. How: an unknown id, poisoned meat,
/// poisoned water and a mission object among good ones; then a work without a
/// readable recipe.
#[test]
fn bad_ingredients_never_stop_the_import() {
    let files = Files::new();
    let mut item = helmet(5_000_000);
    item["components"] = json!([
        {"typeid":"no_such_thing"},
        {"typeid":"rag","item_tags":["HIDDEN_POISON"]},
        {"typeid":"meat_cooked","item_tags":["HIDDEN_POISON"]},
        {"typeid":"water","charges":1,"poison":3},
        {"typeid":"rag","mission_id":7},
        {"typeid":"pot"}
    ]);
    item["item_tags"] = json!(["HIDDEN_POISON"]);
    item["active"] = json!(true);
    player(&files, &[("inv", json!([item]))]);
    let save = files.load().unwrap();
    assert!(save.warnings().contains(LOST_PARTS));
    let w = start(&save);
    let work = works(&w).remove(0).1;
    let ids: Vec<_> = work.parts.iter().map(|p| p.id.as_str()).collect();
    // b-tainted-food keeps poisoned food with its mark; gear cannot hold one.
    assert_eq!(ids, ["meat_cooked", "water", "rag", "pot"]);
    assert!(work.parts[0]
        .native
        .as_ref()
        .is_some_and(|s| s.marks.hidden_poison));
    assert!(work
        .parts
        .iter()
        .all(|p| p.water_poison.is_none() && p.mission_uid.is_none()));
    assert_eq!(work.needed["rag"], 4);
    let mut unread = helmet(1);
    unread["charges"] = json!(-4);
    unread["craft_data"]["making"] = json!("");
    player(&files, &[("inv", json!([unread]))]);
    let save = files.load().unwrap();
    assert!(save.warnings().contains(NO_RECIPE));
    assert!(works(&start(&save)).is_empty());
}

/// What: ingredients have room of their own. Why: they must not push a save
/// over the limits of its items. How: 4,097 parts keep 4,096, and variables
/// of more than 1 MiB leave the part without them.
#[test]
fn ingredients_have_their_own_limits() {
    let files = Files::new();
    let mut item = helmet(1);
    item["components"] = json!(vec![json!({"typeid":"pot"}); 4097]);
    player(&files, &[("inv", json!([item]))]);
    let save = files.load().unwrap();
    assert!(save.warnings().contains(LOST_PARTS));
    assert_eq!(works(&start(&save))[0].1.parts.len(), 4096);
    let mut item = helmet(1);
    item["components"] = json!([{"typeid":"pot","item_vars":{"note":"x".repeat(1 << 20)}}]);
    player(&files, &[("inv", json!([item]))]);
    let save = files.load().unwrap();
    let work = works(&start(&save)).remove(0).1;
    assert_eq!(work.parts.len(), 1);
    assert_eq!(work.parts[0].native, None);
}

/// What: cargo keeps the work of an item, without conjured ingredients. Why:
/// nothing in a vehicle counts the turns of a conjured item. How: one in the
/// bicycle with a conjured rag.
#[test]
fn vehicles_keep_unfinished_items() {
    let files = Files::new();
    let mut item = helmet(5_000_000);
    item["components"] = json!([{"typeid":"rag","item_tags":["ETHEREAL_ITEM"]},{"typeid":"pot"}]);
    let mut top = map();
    top[0]["vehicles"][0]["parts"][1]["items"] = json!([item]);
    files.map(&top);
    let save = files.load().unwrap();
    assert!(save
        .warnings()
        .contains("Conjured items in vehicles and with residents were omitted."));
    let value = serde_json::to_string(&save).unwrap();
    assert!(value.contains("\"recipe\":\"pot_helmet\""));
    assert!(!value.contains("\"conjured\""));
}

/// What: a checkpoint with a work that no import writes is refused. Why: the
/// stored import never passes the BN reader again. How: change one value of
/// the normalized JSON at a time.
#[test]
fn broken_imports_are_refused() {
    let files = Files::new();
    floor(&files, &[(5, 5, json!([helmet(5_000_000)]))]);
    player(&files, &[("activity", activity(77, 5_000_000))]);
    let good = serde_json::to_value(files.load().unwrap()).unwrap();
    let craft = good["nearby"]["ground"][0][1][0].clone();
    assert!(craft["native"]["craft"].is_object(), "{craft}");
    let refused = |change: &dyn Fn(&mut Value)| {
        let mut value = good.clone();
        change(&mut value);
        serde_json::from_value::<BnSave>(value).map_or(true, |save| save.validate().is_err())
    };
    assert!(!refused(&|_| {}));
    let item = |v: &mut Value, key: &str, new: Value| v["nearby"]["ground"][0][1][0][key] = new;
    assert!(refused(&|v| item(v, "id", json!("rag"))));
    assert!(refused(&|v| item(v, "charges", json!(1))));
    assert!(refused(&|v| v["craft"]["ground"]["index"] = json!(9)));
    assert!(refused(&|v| v["craft"]["ground"]["at"]["x"] = json!(67)));
    assert!(refused(&|v| v["craft"] = json!({"carried":{"slot":0}})));
    assert!(refused(&|v| {
        v["nearby"]["ground"][0][1][0]["native"]["craft"]["counter"] = json!(10_000_001);
    }));
    assert!(refused(&|v| {
        v["nearby"]["ground"][0][1][0]["native"]["craft"]["parts"][0] = craft.clone();
    }));
    assert!(refused(&|v| {
        v["nearby"]["ground"][0][1][0]["native"]["craft"]["parts"][0]["water_poison"] = json!(1);
    }));
}

/// What: an import of an earlier release has no work and keeps its bytes. Why:
/// released campaigns replay unchanged. How: rewind an import without crafts,
/// then one with work, which is refused; a plain `craft` item stays plain.
#[test]
fn older_campaigns_keep_a_plain_item() {
    let files = Files::new();
    player(&files, &[("inv", json!([{"typeid":"craft","charges":1}]))]);
    let save = files.load().unwrap();
    let mut value = serde_json::to_value(&save).unwrap();
    assert!(value.get("craft").is_none());
    rewind(&mut value, "0.209.0");
    let old: BnSave = serde_json::from_value(value).unwrap();
    old.validate().unwrap();
    assert!(works(&start(&old)).is_empty());
    player(&files, &[("inv", json!([helmet(1)]))]);
    let mut value = serde_json::to_value(files.load().unwrap()).unwrap();
    rewind(&mut value, "0.209.0");
    let newer: BnSave = serde_json::from_value(value).unwrap();
    assert!(newer.validate().is_err());
}
