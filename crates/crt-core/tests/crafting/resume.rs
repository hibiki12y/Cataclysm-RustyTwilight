//! An unfinished item of BN: go on with it or take it apart. The rows of a
//! small pack keep the time at 60 turns and the speed at 100 %.
use super::*;
use crt_core::{
    character::{CachedTool, CharacterProfile, StartingItem, UnfinishedCraft},
    crafting::{CraftReport, CraftStop},
    Calendar, ResumeDenial, Survivor, Wave,
};
use serde_json::Value;

fn pack() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let rows = json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT","FLAT"]},
            {"type":"GENERIC","id":"craft","name":"in progress craft","weight":"1 g","volume":"250 ml","price":"0 cent",
                "use_action":"CRAFT","flags":["NO_SALVAGE","TRADER_AVOID","CAN_HAVE_CHARGES","ALLOWS_REMOTE_USE"]},
            {"type":"GENERIC","id":"plank","weight":"1 g","volume":"1 ml"},
            {"type":"COMESTIBLE","id":"glue","comestible_type":"MED","weight":"1 g","volume":"1 ml","charges":10},
            {"type":"GENERIC","id":"saw","weight":"1 g","volume":"1 ml","qualities":[["CUT",1]]},
            {"type":"TOOL","id":"lamp","weight":"1 g","volume":"1 ml","max_charges":50,"initial_charges":50},
            {"type":"TOOL","id":"torch","weight":"1 g","volume":"1 ml","max_charges":50,"initial_charges":50},
            {"type":"COMESTIBLE","id":"apple","comestible_type":"FOOD","weight":"100 g","volume":"100 ml",
                "spoils_in":"4 hours","calories":20},
            {"type":"GENERIC","id":"box","weight":"1 g","volume":"1 ml"},
            {"type":"COMESTIBLE","id":"pills","comestible_type":"MED","weight":"1 g","volume":"100 ml","charges":3,
                "stack_size":3},
            {"type":"recipe","result":"box","id_suffix":"oiled","time":"1 m","tools":[[["glue",-1]]],
                "components":[[["plank",4]]]},
            {"type":"recipe","result":"box","id_suffix":"shared","time":"1 m",
                "tools":[[["lamp",40]],[["lamp",40],["torch",20]]],"components":[[["plank",4]]]},
            {"type":"CONTAINER","id":"jar","weight":"10 g","volume":"500 ml","contains":"500 ml","seals":true,"watertight":true},
            {"type":"COMESTIBLE","id":"juice","comestible_type":"DRINK","phase":"liquid","weight":"1 g","volume":"100 ml",
                "charges":1,"spoils_in":"4 hours","calories":5},
            {"type":"recipe","result":"box","time":"1 m","skill_used":"fabrication","difficulty":3,
                "qualities":[{"id":"CUT","level":1}],"tools":[[["lamp",10]]],"components":[[["plank",4]],[["glue",5]]]},
            {"type":"recipe","result":"box","id_suffix":"power","time":"1 m","tools":[[["lamp",40]]],
                "components":[[["plank",4]],[["glue",5]]]},
            {"type":"recipe","result":"box","id_suffix":"either","time":"1 m","tools":[[["torch",20],["lamp",40]]],
                "components":[[["plank",4]]]},
            {"type":"recipe","result":"box","id_suffix":"paste","time":"1 m","tools":[[["glue",20]]],
                "components":[[["plank",4]]]},
            {"type":"recipe","result":"box","id_suffix":"instant","components":[[["plank",4]]]},
            {"type":"recipe","result":"box","id_suffix":"twice","time":"1 m",
                "components":[[["plank",2],["saw",1]],[["plank",3]]]},
            {"type":"recipe","result":"box","id_suffix":"drink","time":"1 m",
                "components":[[["plank",4]],[["juice",1]]]},
            {"type":"recipe","result":"box","id_suffix":"apple","time":"1 m","components":[[["apple",1]]]}
        ]);
        let dir = std::env::temp_dir().join(format!("crt-resume-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("resume.json");
        std::fs::write(&file, rows.to_string()).unwrap();
        let data = Catalog::load_for_mission(&dir).unwrap();
        data.recipe_catalog().unwrap();
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(dir).unwrap();
        data
    })
}

fn recipes() -> &'static RecipeCatalog {
    pack().recipe_catalog().unwrap()
}

/// A room at noon with the rules of `release`, or the newest ones.
fn room_of(release: Option<&str>, skill: u8) -> World<'static> {
    let data = pack();
    let mut w = fresh(data, "t_floor");
    w.seed_combat(1);
    let mut profile = CharacterProfile::valley(Survivor::new(data), 0);
    profile.skills.insert("fabrication".into(), skill);
    w.set_survivor(profile.survivor(data)).unwrap();
    w.enable_training(&profile).unwrap();
    w.enable_repair_outcomes(7).unwrap();
    w.enable_senses(Calendar::new(0, 12, 30).unwrap()).unwrap();
    w.enable_wave(release.map_or(Wave::CURRENT, |r| Wave::of_release(r).unwrap()))
        .unwrap();
    w.enable_needs().unwrap();
    w.enable_ingredient_age().unwrap();
    w
}

fn room() -> World<'static> {
    room_of(None, 3)
}

fn part(id: &str, count: u32) -> StartingItem {
    StartingItem {
        id: id.into(),
        count,
        ..Default::default()
    }
}

/// `n` charges of a stack in one row.
fn stack(id: &str, n: u32) -> StartingItem {
    StartingItem {
        charges: Some(n),
        ..part(id, 1)
    }
}

/// A craft of `recipe` at `counter` with everything that the job needs
/// inside and no mistake ahead.
fn craft(recipe: &str, counter: u32) -> UnfinishedCraft {
    let mut needed = BTreeMap::new();
    let mut parts = Vec::new();
    match recipe {
        "box" | "box_power" => {
            needed.extend([("plank".into(), 4), ("glue".into(), 5)]);
            parts.extend([part("plank", 4), stack("glue", 5)]);
        }
        _ => {
            needed.insert("plank".into(), 4);
            parts.push(part("plank", 4));
        }
    }
    UnfinishedCraft {
        recipe: recipe.into(),
        batch: 1,
        counter,
        failure: None,
        needed,
        parts,
        tools: Vec::new(),
        prepaid: false,
    }
}

fn tool(id: &str, count: i32) -> CachedTool {
    CachedTool {
        id: id.into(),
        count,
    }
}

/// Lay the unfinished item on the square next to the survivor.
fn item(w: &mut World<'static>, state: UnfinishedCraft) -> u64 {
    let id = w.place_single_by_id(pos(1), "craft").unwrap();
    w.update_item_state(id, |s| s.craft = Some(Box::new(state)))
        .unwrap();
    id
}

/// Place one object and set its charges.
fn charged(w: &mut World<'static>, kind: &str, charges: u32) -> u64 {
    let id = w.place_single_by_id(pos(1), kind).unwrap();
    w.set_initial_charge(id, charges).unwrap();
    id
}

fn loose(w: &World<'_>, kind: &str) -> u32 {
    w.instances()
        .filter(|it| w.item_id(it.kind) == kind)
        .map(|it| w.pack_charges(it.id).map_or(1, u32::from))
        .sum()
}

fn resume(w: &mut World<'static>, id: u64, budget: u32) -> CraftReport {
    w.resume_item(recipes(), id, budget).unwrap()
}

fn denial(w: &World<'static>, id: u64) -> Option<ResumeDenial> {
    let list = w.unfinished_items(recipes());
    list.into_iter().find(|it| it.id == id).unwrap().denial
}

/// Nothing happens at all.
fn refused(w: &mut World<'static>, id: u64) {
    let before = bytes(w);
    assert!(w.resume_item(recipes(), id, 6_000).is_err());
    assert!(bytes(w) == before);
}

fn load(state: &[u8], release: Option<&str>, skill: u8) -> anyhow::Result<World<'static>> {
    let mut w = room_of(release, skill);
    w.restore_snapshot(&serde_json::from_slice(state)?, |_| unreachable!())?;
    Ok(w)
}

fn reload(w: &World<'_>) -> World<'static> {
    let new = load(&bytes(w), None, 3).unwrap();
    assert!(bytes(&new) == bytes(w));
    new
}

/// What: only the work that is left is done, and nothing inside is taken
/// again. Why: acceptance 1, and BN starts the activity at the counter.
/// How: a half done box with spare planks on the floor.
#[test]
fn going_on_takes_only_the_work_that_is_left() {
    let mut w = room();
    let mut state = craft("box", 5_000_000);
    state.prepaid = true;
    let id = item(&mut w, state);
    w.place_item_by_id(pos(1), "saw", 1).unwrap();
    charged(&mut w, "lamp", 50);
    w.place_item_by_id(pos(1), "plank", 40).unwrap();
    let mut w = reload(&w);
    let report = resume(&mut w, id, 6_000);
    assert!(report.completed);
    assert_eq!(report.moves, 3_000);
    assert!(report.consumption.components.is_empty() && report.consumption.tools.is_empty());
    assert_eq!(loose(&w, "plank"), 40);
    assert_eq!(loose(&w, "box"), 1);
    assert_eq!(loose(&w, "craft"), 0);
    assert!(w.current_craft().is_none());
}

/// What: a counter that is no whole move. Why: progress counts
/// ten-thousandths of a move, so 1,234,567 leaves 5,259.2598 moves.
/// How: compare the moves of the list and of the report.
#[test]
fn an_uneven_counter_keeps_its_fraction() {
    let mut w = room();
    let id = item(&mut w, craft("box_instant", 0));
    assert_eq!(w.unfinished_items(recipes())[0].moves, Some(0));
    w.take_apart_craft(id).unwrap();
    let id = item(&mut w, craft("box_either", 1_234_567));
    charged(&mut w, "torch", 50);
    assert_eq!(w.unfinished_items(recipes())[0].moves, Some(5_260));
    assert_eq!(resume(&mut w, id, 6_000).moves, 5_260);
}

/// What: an abandoned continued job returns its solid parts once. Why:
/// acceptance 2, a rule of CRT (BN keeps the item). How: one plank of the
/// four is replaced, the job works for a while and is abandoned twice.
#[test]
fn cancelling_returns_the_rest_once() {
    let mut w = room();
    let mut state = craft("box", 5_000_000);
    state.prepaid = true;
    state.parts[0].count = 3;
    let id = item(&mut w, state);
    w.place_item_by_id(pos(1), "saw", 1).unwrap();
    charged(&mut w, "lamp", 50);
    w.place_item_by_id(pos(1), "plank", 1).unwrap();
    assert!(!resume(&mut w, id, 100).completed);
    assert_eq!(loose(&w, "plank"), 0);
    let mut w = reload(&w);
    assert!(w.cancel_craft().unwrap().is_some());
    assert_eq!((loose(&w, "plank"), loose(&w, "glue")), (4, 5));
    let before = bytes(&w);
    assert!(w.cancel_craft().unwrap().is_none());
    assert!(bytes(&w) == before);
    assert_eq!(loose(&w, "craft"), 0);
}

/// What: taking an item apart returns what it holds, once, in no time. Why:
/// acceptance 2 for an item that was never continued. How: twice.
#[test]
fn taking_an_item_apart_returns_the_rest_once() {
    let mut w = room();
    let mut state = craft("box", 5_000_000);
    state.parts[0].count = 3;
    let id = item(&mut w, state);
    w.place_item_by_id(pos(1), "plank", 1).unwrap();
    let before = w.elapsed_moves();
    w.take_apart_craft(id).unwrap();
    assert_eq!((loose(&w, "plank"), loose(&w, "glue")), (4, 5));
    assert_eq!(w.elapsed_moves(), before);
    let saved = bytes(&w);
    assert!(w.take_apart_craft(id).is_err());
    assert!(bytes(&w) == saved);
}

/// What: only the lost ingredient is taken. Why: acceptance 1. How: three of
/// four planks inside, first without and then with one in reach.
#[test]
fn lost_ingredients_are_replaced_first() {
    let mut w = room();
    let mut state = craft("box_instant", 5_000_000);
    state.parts[0].count = 3;
    let id = item(&mut w, state);
    refused(&mut w, id);
    w.place_item_by_id(pos(1), "plank", 2).unwrap();
    let list = w.unfinished_items(recipes());
    assert_eq!(list[0].missing, [("plank".to_owned(), 1)]);
    let report = resume(&mut w, id, 6_000);
    let spent: u32 = report.consumption.components.iter().map(|u| u.count).sum();
    assert_eq!(spent, 1);
    assert_eq!(loose(&w, "plank"), 1);
}

/// The charges left in the lamp after going on.
fn lamp_after(counter: u32, prepaid: bool, tools: Vec<CachedTool>, lamp: u32) -> u32 {
    let mut w = room();
    let mut state = craft("box_power", counter);
    (state.prepaid, state.tools) = (prepaid, tools);
    let id = item(&mut w, state);
    let lamp = charged(&mut w, "lamp", lamp);
    resume(&mut w, id, 6_000);
    w.tool_charges(lamp).unwrap()
}

/// What: the charges of the twentieths that are left, at once. Why: BN takes
/// 40 / 20 = 2 for each, counting twentieths as counter / 500,000. How: the
/// borders of a step, a prepaid craft and too few charges.
#[test]
fn tools_take_only_the_charges_still_owed() {
    for tools in [vec![], vec![tool("lamp", 40)]] {
        assert_eq!(lamp_after(5_000_000, false, tools.clone(), 50), 30);
        assert_eq!(lamp_after(5_250_000, false, tools.clone(), 50), 30);
        assert_eq!(lamp_after(4_999_999, false, tools, 50), 28);
    }
    assert_eq!(lamp_after(5_000_000, true, vec![tool("lamp", 40)], 50), 50);
    assert_eq!(lamp_after(5_000_000, true, vec![tool("lamp", 40)], 0), 0);
    let mut w = room();
    let id = item(&mut w, craft("box_power", 5_000_000));
    charged(&mut w, "lamp", 19);
    assert_eq!(denial(&w, id), Some(ResumeDenial::Charges));
    refused(&mut w, id);
    // Batch 2: 80 / 20 = 4 for each of 15 steps.
    let mut state = craft("box_power", 2_500_000);
    state.batch = 2;
    state
        .needed
        .extend([("plank".into(), 8), ("glue".into(), 10)]);
    state.parts = vec![part("plank", 8), stack("glue", 10)];
    let mut w = room();
    let id = item(&mut w, state);
    charged(&mut w, "lamp", 50);
    assert_eq!(denial(&w, id), Some(ResumeDenial::Charges));
    refused(&mut w, id);
}

/// What: the tool that BN selected goes on paying, at its own count. Why:
/// `cached_tool_selections`. How: a cheaper tool lies first in the recipe,
/// and a missing kept tool of a prepaid craft is replaced by one that pays.
#[test]
fn a_kept_tool_goes_on_paying() {
    let after = |tools: Vec<CachedTool>, prepaid: bool, torch: bool| {
        let mut w = room();
        let mut state = craft("box_either", 5_000_000);
        (state.tools, state.prepaid) = (tools, prepaid);
        let id = item(&mut w, state);
        let torch = torch.then(|| charged(&mut w, "torch", 50));
        let lamp = charged(&mut w, "lamp", 50);
        resume(&mut w, id, 6_000);
        (
            torch.map(|t| w.tool_charges(t).unwrap()),
            w.tool_charges(lamp).unwrap(),
        )
    };
    assert_eq!(after(vec![tool("lamp", 40)], false, true), (Some(50), 30));
    assert_eq!(after(vec![tool("torch", 20)], false, true), (Some(40), 50));
    assert_eq!(after(vec![tool("torch", 20)], true, false), (None, 30));
}

/// What: a kept tool of a step that costs nothing may be empty, a new one
/// needs a charge and keeps it. Why: can_continue_craft, lamp 10 / 20 = 0.
/// How: three states of the lamp.
#[test]
fn an_empty_kept_tool_is_enough() {
    let go = |tools: Vec<CachedTool>, charges: u32| {
        let mut w = room();
        let mut state = craft("box", 5_000_000);
        state.tools = tools;
        let id = item(&mut w, state);
        w.place_item_by_id(pos(1), "saw", 1).unwrap();
        let lamp = charged(&mut w, "lamp", charges);
        let ok = w.resume_item(recipes(), id, 6_000).is_ok();
        (ok, w.tool_charges(lamp).unwrap())
    };
    assert_eq!(go(vec![tool("lamp", 10)], 0), (true, 0));
    assert_eq!(go(vec![], 0), (false, 0));
    assert_eq!(go(vec![], 1), (true, 1));
}

/// What: a paid stack of a tool counted by charges may be used up. Why:
/// tests/craft_continue_test.cpp. How: glue as the tool, prepaid or paying
/// its last 10 charges, then a pause, a reload and the end without glue.
#[test]
fn a_paid_stack_may_be_used_up() {
    for (count, prepaid) in [(20, true), (0, false)] {
        let mut w = room();
        let mut state = craft("box_paste", 5_000_000);
        (state.tools, state.prepaid) = (vec![tool("glue", count)], prepaid);
        let id = item(&mut w, state);
        assert!(resume(&mut w, id, 6_000).completed);
    }
    let mut w = room();
    let mut state = craft("box_paste", 5_000_000);
    state.tools = vec![tool("glue", 20)];
    let id = item(&mut w, state.clone());
    w.place_item_by_id(pos(1), "glue", 1).unwrap();
    assert!(!resume(&mut w, id, 100).completed);
    assert_eq!(loose(&w, "glue"), 0);
    let mut w = reload(&w);
    let report = w.craft_for(recipes(), "box_paste", 1, 6_000).unwrap();
    assert!(report.completed);
    assert_eq!(report.moves, 2_900);
    let mut w = room();
    let id = item(&mut w, state);
    let glue = w.place_single_by_id(pos(1), "glue").unwrap();
    w.consume_requirements(recipes(), &single("glue", 1), 1)
        .unwrap();
    assert_eq!(w.pack_charges(glue), Some(9));
    assert_eq!(denial(&w, id), Some(ResumeDenial::Charges));
}

fn single(kind: &str, count: i32) -> crt_core::crafting::Requirements {
    let mut needs = crt_core::crafting::Requirements::default();
    needs.components.push(vec![crt_core::crafting::Component {
        id: kind.into(),
        count,
        recoverable: true,
    }]);
    needs
}

/// What: a recipe without time ends in the request that continues it. Why:
/// BN works for one move, CRT crafts of such recipes take none. How: at two
/// counters.
#[test]
fn work_without_time_ends_at_once() {
    for counter in [0, 5_000_000] {
        let mut w = room();
        let id = item(&mut w, craft("box_instant", counter));
        let report = resume(&mut w, id, 1);
        assert!(report.completed && report.moves == 0);
        assert!(w.current_craft().is_none());
        assert_eq!(loose(&w, "box"), 1);
    }
}

/// What: the failure point of the item is used, not a new roll. Why: BN
/// rolls at the start and after a mistake only. How: a point 300 moves
/// ahead, one behind the counter and none, for a survivor without skill.
#[test]
fn a_stored_mistake_still_happens() {
    let start = |counter: u32, failure: Option<u32>| {
        let mut w = room_of(None, 0);
        let mut state = craft("box", counter);
        (state.failure, state.prepaid) = (failure, true);
        let id = item(&mut w, state);
        w.place_item_by_id(pos(1), "saw", 1).unwrap();
        charged(&mut w, "lamp", 50);
        (w, id)
    };
    let (mut w, id) = start(4_000_000, Some(4_500_000));
    assert_eq!(resume(&mut w, id, 299).outcome, None);
    let report = w.craft_for(recipes(), "box", 1, 1).unwrap();
    let outcome = report.outcome.unwrap();
    assert_eq!(outcome.stop, Some(CraftStop::Materials));
    assert!(outcome.setback >= 1_125, "{outcome:?}");
    let (mut w, id) = start(5_000_000, Some(4_500_000));
    let report = resume(&mut w, id, 100);
    assert_eq!(report.outcome.unwrap().stop, Some(CraftStop::Materials));
    let (mut w, id) = start(5_000_000, None);
    let report = resume(&mut w, id, 6_000);
    assert!(report.completed && report.outcome.is_none());
}

/// What: a save in the middle of a continued job changes nothing. Why: the
/// job starts with no work of its own. How: compare with work in one go.
#[test]
fn saving_in_the_middle_of_a_continued_job_changes_nothing() {
    let start = || {
        let mut w = room_of(None, 2);
        let mut state = craft("box", 1_000_000);
        (state.failure, state.prepaid) = (Some(3_000_000), true);
        let id = item(&mut w, state);
        w.place_item_by_id(pos(1), "saw", 1).unwrap();
        w.place_item_by_id(pos(1), "plank", 400).unwrap();
        w.place_item_by_id(pos(1), "glue", 80).unwrap();
        charged(&mut w, "lamp", 50);
        (w, id)
    };
    for budget in [1, 333, 700] {
        let (mut plain, id) = start();
        resume(&mut plain, id, budget);
        let (mut saved, id) = start();
        resume(&mut saved, id, budget);
        for _ in 0..200 {
            if plain.current_craft().is_none() {
                break;
            }
            saved = load(&bytes(&saved), None, 2).unwrap();
            let step = 333 + budget;
            let a = plain.craft_for(recipes(), "box", 1, step);
            let b = saved.craft_for(recipes(), "box", 1, step);
            assert_eq!(a.ok(), b.ok());
            assert!(bytes(&plain) == bytes(&saved));
        }
        assert!(plain.current_craft().is_none());
    }
}

/// What: the same item type in two groups. Why: `comps_used` adds them up.
/// How: each sum fits one choice of alternatives, or none.
#[test]
fn shared_types_find_their_groups() {
    let listed = |needed: &[(&str, u32)], parts: Vec<StartingItem>| {
        let mut w = room();
        let mut state = craft("box_twice", 0);
        state.batch = 2;
        state.needed = needed.iter().map(|&(k, n)| (k.into(), n)).collect();
        state.parts = parts;
        let id = item(&mut w, state);
        denial(&w, id)
    };
    assert_eq!(listed(&[("plank", 10)], vec![part("plank", 10)]), None);
    let both = vec![part("saw", 2), part("plank", 6)];
    assert_eq!(listed(&[("saw", 2), ("plank", 6)], both), None);
    let changed = Some(ResumeDenial::RecipeChanged);
    assert_eq!(listed(&[("plank", 9)], vec![part("plank", 9)]), changed);
    assert_eq!(listed(&[], vec![]), changed);
}

/// What: the item weighs and bulks what it holds, not the 1 g and 250 ml of
/// its type. Why: acceptance 3, item::weight and item::volume of a craft.
/// How: the load of the survivor with a carried item.
#[test]
fn an_unfinished_item_weighs_what_it_holds() {
    for (parts, mass, volume) in [
        (vec![part("plank", 4), stack("glue", 5)], 9_000, 5),
        (vec![part("apple", 1)], 100_000, 100),
        (vec![], 0, 0),
    ] {
        let mut w = room();
        let before = w.load();
        let kind = pack().item_kind("craft").unwrap();
        let id = w.give_starting_item(kind).unwrap();
        let mut state = craft("box", 0);
        state.parts = parts;
        w.update_item_state(id, |s| s.craft = Some(Box::new(state)))
            .unwrap();
        let after = w.load();
        assert_eq!(after.weight_mg - before.weight_mg, mass);
        assert_eq!(after.volume_ml - before.volume_ml, volume);
        let mut other = room();
        other
            .restore_snapshot(
                &serde_json::from_slice(&bytes(&w)).unwrap(),
                |_| unreachable!(),
            )
            .unwrap();
        assert_eq!(other.load(), after);
    }
}

fn apple(rot: i32) -> UnfinishedCraft {
    let mut state = craft("box_apple", 0);
    state.needed = [("apple".into(), 1)].into();
    state.parts = vec![StartingItem {
        rot_seconds: Some(rot),
        ..part("apple", 1)
    }];
    state
}

fn apple_age(w: &World<'_>) -> u64 {
    let found = w.instances().find(|it| w.item_id(it.kind) == "apple");
    w.food(found.unwrap().id).unwrap().age_seconds
}

/// What: food inside does not age, and rotten food stays rotten. Why: BN
/// freezes the rot of components. How: hours pass before the item is taken
/// apart or the job abandoned.
#[test]
fn food_keeps_its_age() {
    for rot in [3_600, 20_000] {
        let mut w = room();
        let id = item(&mut w, apple(rot));
        w.advance_time(3_600 * 100).unwrap();
        let mut left = reload(&w);
        left.take_apart_craft(id).unwrap();
        assert_eq!(apple_age(&left), u64::try_from(rot).unwrap());
        assert!(!resume(&mut w, id, 100).completed);
        let mut w = reload(&w);
        w.cancel_craft().unwrap();
        assert_eq!(apple_age(&w), u64::try_from(rot).unwrap());
    }
}

/// What: a drink in its jar, which a job cannot hold, keeps its age when the
/// item is taken apart. Why: the importer places rows as of turn zero, but
/// BN froze their rot until now. How: take it apart after one hour.
#[test]
fn a_part_with_contents_keeps_its_age() {
    let mut w = room();
    let mut state = craft("box_instant", 0);
    state.parts.push(StartingItem {
        container: Some("jar".into()),
        charges: Some(1),
        rot_seconds: Some(3_600),
        ..part("juice", 1)
    });
    let id = item(&mut w, state);
    w.advance_time(3_600 * 100).unwrap();
    assert_eq!(denial(&w, id), Some(ResumeDenial::Parts));
    w.take_apart_craft(id).unwrap();
    let age = |w: &World<'_>| {
        let jar = w
            .instances()
            .find(|it| w.item_id(it.kind) == "jar")
            .unwrap();
        assert!(w.contents(jar.id).is_some());
        w.food(jar.id).unwrap().age_seconds
    };
    assert_eq!(age(&w), 3_600);
    assert_eq!(age(&reload(&w)), 3_600);
}

/// What: rows that a job cannot hold, an unknown recipe and too many parts.
/// Why: such an item must stay usable for its ingredients. How: each is
/// listed with its reason and can be taken apart.
#[test]
fn what_a_job_cannot_hold_stays_an_item() {
    let mut unknown = craft("box_instant", 0);
    unknown.recipe = "gone".into();
    let mut extra = craft("box_instant", 0);
    extra.parts.push(part("plank", 1));
    let mut loaded = craft("box_instant", 0);
    loaded.parts[0].contents = vec![part("saw", 1)];
    for (state, why, planks) in [
        (unknown, ResumeDenial::UnknownRecipe, 4),
        (extra, ResumeDenial::RecipeChanged, 5),
        (loaded, ResumeDenial::Parts, 4),
    ] {
        let mut w = room();
        let id = item(&mut w, state);
        assert_eq!(denial(&w, id), Some(why));
        refused(&mut w, id);
        w.take_apart_craft(id).unwrap();
        assert_eq!(loose(&w, "plank"), planks);
    }
}

/// What: a kept stack that the recipe only wants present can be saved. Why:
/// BN asks nothing of a kept stack with a count of 0 or more, also when the
/// recipe has a negative count. How: continue for a while and load.
#[test]
fn a_kept_stack_of_a_present_tool_can_be_saved() {
    for count in [0, 20] {
        let mut w = room();
        let mut state = craft("box_oiled", 5_000_000);
        (state.tools, state.prepaid) = (vec![tool("glue", count)], true);
        let id = item(&mut w, state);
        assert!(!resume(&mut w, id, 100).completed);
        let mut w = reload(&w);
        let report = w.craft_for(recipes(), "box_oiled", 1, 6_000).unwrap();
        assert!(report.completed);
    }
}

/// What: one kept tool stands for every group that lists it. Why: BN selects a
/// new tool only for a group without a kept one. How: two groups share the
/// lamp, with one and with two selections of it.
#[test]
fn one_kept_tool_serves_two_groups() {
    for (tools, left) in [
        (vec![tool("lamp", 40)], 30),
        (vec![tool("lamp", 40), tool("lamp", 40)], 10),
    ] {
        let mut w = room();
        let mut state = craft("box_shared", 5_000_000);
        state.tools = tools;
        let id = item(&mut w, state);
        let lamp = charged(&mut w, "lamp", 50);
        assert!(resume(&mut w, id, 6_000).completed);
        assert_eq!(w.tool_charges(lamp), Some(left));
    }
}

/// What: taking an item with a drink apart gives a save that loads, with and
/// without a stored rot. Why: without one the importer already dates the drink
/// to now. How: one hour passes, then take apart and reload.
#[test]
fn a_fresh_drink_in_a_part_can_be_saved() {
    for rot in [None, Some(3_600)] {
        let mut w = room();
        let mut state = craft("box_instant", 0);
        state.parts.push(StartingItem {
            container: Some("jar".into()),
            charges: Some(1),
            rot_seconds: rot,
            ..part("juice", 1)
        });
        let id = item(&mut w, state);
        w.advance_time(3_600 * 100).unwrap();
        w.take_apart_craft(id).unwrap();
        let w = reload(&w);
        let found = w.instances().find(|it| w.item_id(it.kind) == "jar");
        let age = w.food(found.unwrap().id).unwrap().age_seconds;
        assert_eq!(age, u64::try_from(rot.unwrap_or(0)).unwrap());
    }
}

/// What: a loose liquid is warned about and lost, a liquid in a container is
/// neither. Why: acceptance 2, a rule of CRT. How: take apart and abandon.
#[test]
fn only_a_loose_liquid_is_lost() {
    let spills = |w: &World<'_>| w.unfinished_items(recipes())[0].spills;
    let state = |vessel: Option<&str>| {
        let mut state = craft("box_instant", 0);
        state.parts.push(StartingItem {
            container: vessel.map(Into::into),
            charges: Some(1),
            rot_seconds: Some(0),
            ..part("juice", 1)
        });
        state
    };
    let mut w = room();
    item(&mut w, state(Some("jar")));
    assert!(!spills(&w));
    let mut w = room();
    let id = item(&mut w, state(None));
    assert!(spills(&w));
    w.take_apart_craft(id).unwrap();
    assert_eq!((loose(&w, "plank"), loose(&w, "juice")), (4, 0));
    assert!(w.instances().all(|it| w.contents(it.id).is_none()));
    // The same for a job that is abandoned.
    let mut w = room();
    let mut state = craft("box_either", 0);
    state.needed.insert("juice".into(), 1);
    state.parts.push(StartingItem {
        charges: Some(1),
        rot_seconds: Some(0),
        ..part("juice", 1)
    });
    state.recipe = "box_drink".into();
    let id = item(&mut w, state);
    assert!(!resume(&mut w, id, 100).completed);
    w.cancel_craft().unwrap();
    assert_eq!((loose(&w, "plank"), loose(&w, "juice")), (4, 0));
    assert!(w.instances().all(|it| w.contents(it.id).is_none()));
}

/// What: each stack rounds its volume up on its own. Why: item::volume of a
/// craft adds the volumes of its parts. How: two stacks of one charge in packs
/// of three, in two rows and in one, then a stack above the limit of one part.
#[test]
fn every_stack_rounds_its_own_volume() {
    let copies = StartingItem {
        charges: Some(1),
        ..part("pills", 2)
    };
    for (parts, volume) in [
        (vec![stack("pills", 1), stack("pills", 1)], 68),
        (vec![copies], 68),
        (vec![stack("pills", 72_001)], 2_400_034),
    ] {
        let mut w = room();
        let before = w.load();
        let kind = pack().item_kind("craft").unwrap();
        let id = w.give_starting_item(kind).unwrap();
        let mut state = craft("box", 0);
        state.parts = parts;
        w.update_item_state(id, |s| s.craft = Some(Box::new(state)))
            .unwrap();
        assert_eq!(w.load().volume_ml - before.volume_ml, volume);
    }
}

/// What: one current job at a time. Why: CRT has one. How: two items.
#[test]
fn one_job_at_a_time() {
    let mut w = room();
    let first = item(&mut w, craft("box_either", 0));
    let second = item(&mut w, craft("box_instant", 0));
    charged(&mut w, "torch", 50);
    resume(&mut w, first, 100);
    assert_eq!(denial(&w, second), Some(ResumeDenial::Busy));
    refused(&mut w, second);
    w.take_apart_craft(second).unwrap();
}

/// What: stacks beyond the limit of one part keep every charge. Why: six
/// diesel engines of BN need 72,000 oil. How: around 65,535.
#[test]
fn large_stacks_keep_their_size() {
    for n in [65_535u32, 65_536, 72_000] {
        let mut w = room();
        let mut state = craft("box_instant", 0);
        state.parts = vec![stack("glue", n)];
        let id = item(&mut w, state);
        assert_eq!(denial(&w, id), Some(ResumeDenial::RecipeChanged));
        w.take_apart_craft(id).unwrap();
        assert_eq!(loose(&w, "glue"), n);
    }
}

/// What: a save that no game can write is refused. Why: saves can be edited.
/// How: one change at a time on a continued job and on an item.
#[test]
fn impossible_saves_are_refused() {
    let mut w = room();
    let id = item(&mut w, craft("box_either", 5_000_000));
    item(&mut w, craft("box_instant", 0));
    charged(&mut w, "torch", 50);
    resume(&mut w, id, 100);
    let good: Value = serde_json::from_slice(&bytes(&w)).unwrap();
    let text = |v: &Value| serde_json::to_vec(v).unwrap();
    load(&text(&good), None, 3).unwrap();
    let text_of = String::from_utf8(text(&good)).unwrap();
    for (from, to) in [
        (format!("\"imported\":{id}"), "\"imported\":0".to_owned()),
        (format!("\"imported\":{id}"), "\"imported\":999".to_owned()),
        (
            "\"counter\":0".to_owned(),
            "\"counter\":10000001".to_owned(),
        ),
        (
            "\"batch\":1,\"counter\"".to_owned(),
            "\"batch\":0,\"counter\"".to_owned(),
        ),
        (
            "\"recipe\":\"box_instant\"".to_owned(),
            "\"recipe\":\"\"".to_owned(),
        ),
        (
            "\"rolls\":".to_owned(),
            "\"spent_tools\":[0],\"rolls\":".to_owned(),
        ),
    ] {
        assert!(text_of.contains(&from), "{from}");
        let bad = text_of.replacen(&from, &to, 1);
        assert!(load(bad.as_bytes(), None, 3).is_err(), "{to}");
    }
    // A job that has not worked yet can only come from an item.
    let idle = text_of.replacen("\"worked\":100", "\"worked\":0", 1);
    load(idle.as_bytes(), None, 3).unwrap();
    let orphan = idle.replacen(&format!("\"imported\":{id},"), "", 1);
    let orphan = orphan.replacen(&format!(",\"imported\":{id}"), "", 1);
    assert!(load(orphan.as_bytes(), None, 3).is_err());
}

/// What: a campaign of 0.209.0 gets no work inside items, and a plain craft
/// item keeps its bytes. Why: the gate. How: the same calls under the older
/// rules.
#[test]
fn an_earlier_campaign_has_no_unfinished_items() {
    let mut w = room_of(Some("0.209.0"), 3);
    let id = w.place_single_by_id(pos(1), "craft").unwrap();
    let before = bytes(&w);
    let state = craft("box_instant", 0);
    assert!(w
        .update_item_state(id, |s| s.craft = Some(Box::new(state)))
        .is_err());
    assert!(w.unfinished_items(recipes()).is_empty());
    assert!(w.take_apart_craft(id).is_err());
    assert!(w.resume_item(recipes(), id, 100).is_err());
    assert!(bytes(&w) == before);
    assert!(bytes(&load(&before, Some("0.209.0"), 3).unwrap()) == before);
}

/// What: an ingredient that only an unfinished item holds is part of the
/// fingerprint of the items. Why: its weight decides the load. How: save
/// with such a part and without, and compare.
#[test]
fn parts_belong_to_the_fingerprint_of_the_items() {
    let rules = |parts: Vec<StartingItem>| {
        let mut w = room();
        let mut state = craft("box_instant", 0);
        state.parts = parts;
        item(&mut w, state);
        serde_json::to_value(w.snapshot().unwrap()).unwrap()["item_rules"].clone()
    };
    assert_ne!(rules(vec![]), rules(vec![part("saw", 1)]));
}

/// What: the start of an imported craft takes the charges that are still owed
/// and no time, and a refusal or a later game changes nothing. Why: BN takes a
/// twentieth of the tool charges with each step. How: a half done box without
/// prepayment needs (20 - 10) * 40 / 20 = 20 of the lamp.
#[test]
fn an_imported_craft_starts_once_and_pays_its_charges() {
    let mut state = craft("box_power", 5_000_000);
    state.tools = vec![tool("lamp", 40)];
    for (charges, expected) in [(50, Ok(true)), (19, Err(ResumeDenial::Charges))] {
        let mut w = room();
        let id = item(&mut w, state.clone());
        let lamp = charged(&mut w, "lamp", charges);
        let before = bytes(&w);
        assert_eq!(w.start_imported_craft(recipes(), &state), expected);
        if expected.is_ok() {
            assert_eq!(w.tool_charges(lamp), Some(30));
            assert!(w.instance(id).is_none());
            assert_eq!(w.elapsed_moves(), 0);
        } else {
            assert!(bytes(&w) == before);
        }
    }
    let mut w = room();
    item(&mut w, state.clone());
    charged(&mut w, "lamp", 50);
    w.advance_time(100).unwrap();
    let before = bytes(&w);
    assert_eq!(w.start_imported_craft(recipes(), &state), Ok(false));
    assert!(bytes(&w) == before);
}
