//! Tools of furniture: what they count for in a craft, how a craft pays them
//! and what their examination does. A small pack with one grid and one forge
//! keeps every charge under control. The numbers follow BN.
use crt_core::{
    character::CharacterProfile,
    crafting::{Component, CraftStop, RecipeCatalog, Requirements},
    work::{Answer, Order, Target, WorkEnd, Worker},
    Calendar, Catalog, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::sync::OnceLock;

/// The survivor stands at `ME`. Around it are the welder, the sealed forge and
/// the battery, two squares away is nothing but floor.
const ME: Point = Point { x: 1, y: 1 };
const WELD: Point = Point { x: 2, y: 1 };
const FORGE: Point = Point { x: 0, y: 1 };
const SIDE: Point = Point { x: 1, y: 2 };

fn pack() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let tool = |id: &str, more: Value| {
            let mut row = json!({"type":"TOOL","id":id,"name":id,"weight":"1 g","volume":"1 ml",
                "flags":["USES_GRID_POWER"]});
            row.as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            row
        };
        let furniture = |id: &str, symbol: &str, more: Value| {
            let mut row = json!({"type":"furniture","id":id,"name":id,"symbol":symbol,
                "move_cost_mod":0,"required_str":5,"flags":["TRANSPARENT"]});
            row.as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            row
        };
        let rows = json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,
                "flags":["TRANSPARENT","FLAT"]},
            furniture("f_store", "B", json!({"active":["battery",{"max_stored":100}]})),
            furniture("f_weld", "W", json!({"crafting_pseudo_item":["fake_weld","fake_iron"],
                "examine_action":"use_furn_fake_item"})),
            furniture("f_forge", "F", json!({"crafting_pseudo_item":"char_forge",
                "examine_action":"reload_furniture",
                "flags":["TRANSPARENT","SEALED","NOITEM"]})),
            furniture("f_small", "s", json!({"crafting_pseudo_item":"char_forge",
                "examine_action":"reload_furniture","max_volume":"2 L",
                "flags":["TRANSPARENT","SEALED","NOITEM"]})),
            furniture("f_fish", "S", json!({"crafting_pseudo_item":"fake_fish",
                "examine_action":"use_furn_fake_item"})),
            tool("fake_weld", json!({"qualities":[["WELD",2]],"charges_per_use":5,
                "use_action":{"type":"repair_item","item_action_type":"repair_metal",
                    "materials":["steel"],"skill":"fabrication","cost_scaling":1,
                    "tool_quality":10,"move_cost":500}})),
            tool("fake_iron", json!({})),
            tool("fake_fish", json!({"charges_per_use":1,
                "use_action":[{"type":"manualnoise","moves":100,"noise":50}]})),
            tool("char_forge", json!({"flags":[],"sub":"forge","ammo":["charcoal","coal"],
                "charges_per_use":8,
                "use_action":{"type":"repair_item","item_action_type":"repair_metal",
                    "materials":["steel"],"skill":"fabrication","move_cost":500}})),
            // Carried tools: one nearly empty, one empty and one full.
            tool("kit", json!({"flags":[],"max_charges":100,"initial_charges":39})),
            tool("spare_kit", json!({"flags":[],"max_charges":100,"initial_charges":0})),
            tool("last_kit", json!({"flags":[],"max_charges":100,"initial_charges":1})),
            tool("full_kit", json!({"flags":[],"max_charges":100,"initial_charges":100})),
            {"type":"recipe","result":"box","id_suffix":"mixed","time":"1 m",
                "tools":[[["fake_weld",50],["spare_kit",10],["last_kit",10]]],
                "components":[[["plank",1]]]},
            {"type":"recipe","result":"box","id_suffix":"carried","time":"1 m",
                "tools":[[["kit",40],["full_kit",40]]],
                "components":[[["plank",1]]]},
            tool("forge", json!({"flags":[]})),
            tool("welder", json!({"flags":[]})),
            {"type":"ammunition_type","id":"charcoal","name":"charcoal","default":"charcoal"},
            {"type":"ammunition_type","id":"coal","name":"coal","default":"coal_lump"},
            {"type":"AMMO","id":"charcoal","name":"charcoal","ammo_type":"charcoal",
                "weight":"1 g","volume":"250 ml","stack_size":10,"count":30},
            {"type":"AMMO","id":"coal_lump","name":"coal","ammo_type":"coal",
                "weight":"1 g","volume":"250 ml","stack_size":10,"count":20},
            {"type":"material","id":"steel","name":"steel","repaired_with":"scrap","chip_resist":8,
                "bash_resist":3,"cut_resist":6,"bullet_resist":5,"acid_resist":2,"fire_resist":2,"density":7},
            {"type":"GENERIC","id":"scrap","name":"scrap","weight":"1 g","volume":"1 ml"},
            {"type":"GENERIC","id":"plank","name":"plank","weight":"1 g","volume":"1 ml"},
            {"type":"GENERIC","id":"box","name":"box","weight":"1 g","volume":"1 ml"},
            {"type":"GENERIC","id":"blade","name":"blade","material":["steel"],
                "weight":"500 g","volume":"250 ml","bashing":8},
            {"type":"recipe","result":"blade","time":"1 m","skill_used":"fabrication",
                "difficulty":3,"components":[[["scrap",1]]]},
            {"type":"recipe","result":"box","id_suffix":"plain","time":"1 m",
                "components":[[["plank",1]]]},
            {"type":"recipe","result":"box","time":"1 m","tools":[[["fake_weld",40]]],
                "components":[[["plank",1]]]},
        ]);
        let dir = std::env::temp_dir().join(format!("crt-furniture-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("furniture.json");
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

fn empty(wave: Wave) -> World<'static> {
    standing(wave, ME)
}

fn standing(wave: Wave, at: Point) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":[".B....", "FxW...", "s....."],"fill_ter":"t_floor",
        "terrain":{"x":"t_floor"},
        "furniture":{"B":"f_store","W":"f_weld","F":"f_forge","s":"f_small"}
    }))
    .unwrap();
    let mut w = World::new(spec.build(pack()).unwrap(), at).unwrap();
    w.enable_wave(wave).unwrap();
    let calendar = Calendar::new(0, 12, 14).unwrap();
    w.enable_senses(calendar).unwrap();
    w.enable_settlement(calendar).unwrap();
    w
}

/// The world with this much energy in its one battery.
fn charged(w: &World<'static>, kj: u64) -> World<'static> {
    let mut state = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    state["settlement"]["zones"]["valley"]["stored_kj"] = json!(kj);
    // Only a world without elapsed time can receive a save.
    if w.elapsed_moves() == 0 {
        restore(w, state)
    } else {
        restore(&empty(w.wave().unwrap()), state)
    }
}

/// Load the state into a world with the rules of `recipient`.
fn restore(recipient: &World<'static>, state: Value) -> World<'static> {
    let mut new = recipient.clone();
    new.restore_snapshot(&serde_json::from_value(state).unwrap(), |_| unreachable!())
        .unwrap();
    new
}

fn room(wave: Wave, kj: u64) -> World<'static> {
    let mut w = empty(wave);
    w.place_item_by_id(SIDE, "plank", 1).unwrap();
    charged(&w, kj)
}

fn earlier() -> Wave {
    Wave::of_release("0.209.0").unwrap()
}

fn energy(w: &World) -> u64 {
    w.grid_at(WELD).unwrap().stored_kj
}

fn part(id: &str, count: i32) -> Component {
    Component {
        id: id.into(),
        count,
        recoverable: false,
    }
}

fn tools(list: &[(&str, i32)]) -> Requirements {
    Requirements {
        components: Vec::new(),
        tools: list.iter().map(|&(id, n)| vec![part(id, n)]).collect(),
        qualities: Vec::new(),
    }
}

fn meets(w: &World, needs: &Requirements) -> bool {
    w.check_requirements(recipes(), needs, 1).is_ok()
}

/// BN counts a tool of furniture as present, with its qualities, even without
/// power, and only for requirements within reach. It is never a component.
#[test]
fn a_tool_of_furniture_is_there_without_power_and_is_never_used_up() {
    let w = room(Wave::CURRENT, 0);
    assert!(meets(&w, &tools(&[("fake_weld", -1)])));
    let quality = |level| Requirements {
        components: Vec::new(),
        tools: Vec::new(),
        qualities: vec![vec![serde_json::from_value(
            json!({"id":"WELD","level":level,"amount":1}),
        )
        .unwrap()]],
    };
    assert!(meets(&w, &quality(2)));
    assert!(!meets(&w, &quality(3)));
    assert!(!meets(&w, &tools(&[("fake_weld", 1)])));
    assert!(!meets(&w, &tools(&[("welder", 1)])));
    let mut component = tools(&[]);
    component.components = vec![vec![part("fake_weld", 1)]];
    assert!(!meets(&w, &component));
    // Three squares away there is no tool.
    let far = standing(Wave::CURRENT, Point { x: 5, y: 1 });
    assert!(!meets(&far, &tools(&[("fake_weld", -1)])));
}

/// BN's own furniture_fuel_test: 30 charcoal and 20 coal on a sealed forge
/// give 50 charges, one for one, and a payment takes them from the stacks.
#[test]
fn a_forge_pays_from_the_fuel_on_it() {
    let mut w = empty(Wave::CURRENT);
    w.place_single_by_id(FORGE, "charcoal").unwrap();
    w.place_single_by_id(FORGE, "coal_lump").unwrap();
    assert!(meets(&w, &tools(&[("char_forge", 50)])));
    assert!(!meets(&w, &tools(&[("char_forge", 51)])));
    let mut component = tools(&[]);
    component.components = vec![vec![part("charcoal", 1)]];
    assert!(!meets(&w, &component), "a sealed stack is no component");
    let paid = w
        .consume_requirements(recipes(), &tools(&[("char_forge", 40)]), 1)
        .unwrap();
    assert_eq!(paid.charges(), 40);
    assert_eq!(paid.fixtures.len(), 1);
    assert!(paid.reusable.is_empty());
    assert!(meets(&w, &tools(&[("char_forge", 10)])));
    w.consume_requirements(recipes(), &tools(&[("char_forge", 5)]), 1)
        .unwrap();
    assert!(meets(&w, &tools(&[("char_forge", 5)])));
    assert!(!meets(&w, &tools(&[("char_forge", 6)])));
}

/// Two tools of one grid draw from one store, so their sum must fit.
#[test]
fn one_grid_is_one_store() {
    let needs = tools(&[("fake_weld", 6), ("fake_iron", 6)]);
    assert!(!meets(&room(Wave::CURRENT, 10), &needs));
    let mut w = room(Wave::CURRENT, 12);
    w.consume_requirements(recipes(), &needs, 1).unwrap();
    assert_eq!(energy(&w), 0);
}

/// A craft that can pay all 40 at its start goes on when the power is cut.
#[test]
fn a_prepaid_craft_does_not_ask_the_grid_again() {
    let mut w = room(Wave::CURRENT, 100);
    let first = w.craft_for(recipes(), "box", 1, 100).unwrap();
    assert_eq!(first.consumption.charges(), 40);
    assert_eq!(energy(&w), 60);
    assert!(!w.craft_instalments(recipes(), "box", 1));
    let mut w = charged(&w, 0);
    assert!(w.craft(recipes(), "box", 1).unwrap().completed);
}

/// With 39 kJ the start pays 40/20 = 2 and each twentieth 2 more. After 18 of
/// them 1 kJ is left, the 19th stops the work at 95 percent and is not asked
/// again. With 2 kJ the last one is paid and the craft ends: 40 in all. A save
/// in the middle gives the same bytes as none.
#[test]
fn a_craft_that_cannot_pay_at_once_pays_each_twentieth() {
    let mut w = room(Wave::CURRENT, 39);
    let avail = w.craft_availability(recipes(), "box", 1).unwrap();
    assert!(avail.owing);
    assert_eq!(
        avail.moves,
        w.craft_preview(recipes(), "box", 1).unwrap().moves
    );
    assert!(w.craft_instalments(recipes(), "box", 1));
    let first = w.craft_for(recipes(), "box", 1, 1000).unwrap();
    assert_eq!(first.consumption.charges(), 2 + 3 * 2);
    assert_eq!(energy(&w), 39 - 8);
    let state = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert!(state.to_string().contains("\"owing\":true"));
    let mut resumed = restore(&empty(Wave::CURRENT), state);
    let stopped = w.craft(recipes(), "box", 1).unwrap();
    assert_eq!(resumed.craft(recipes(), "box", 1).unwrap(), stopped);
    assert_eq!(
        serde_json::to_vec(&resumed.snapshot().unwrap()).unwrap(),
        serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
    );
    assert_eq!(stopped.outcome.unwrap().stop, Some(CraftStop::Charges));
    assert_eq!(energy(&w), 1);
    assert_eq!(w.current_craft().unwrap().remaining(), 300);
    let mut w = charged(&w, 2);
    let done = w.craft(recipes(), "box", 1).unwrap();
    assert!(done.completed);
    assert_eq!((done.consumption.charges(), energy(&w)), (2, 0));
}

/// Cut power stops such a craft: the next request is refused before any
/// time passes, and nothing is lost.
#[test]
fn lost_power_refuses_the_next_step() {
    let mut w = room(Wave::CURRENT, 30);
    w.craft_for(recipes(), "box", 1, 600).unwrap();
    assert_eq!(energy(&w), 30 - 6);
    let mut w = charged(&w, 0);
    let before = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    assert!(w.craft(recipes(), "box", 1).is_err());
    assert_eq!(serde_json::to_vec(&w.snapshot().unwrap()).unwrap(), before);
}

/// A campaign of an earlier release does not see the furniture: the recipe is
/// refused as before and no job is offered.
#[test]
fn an_earlier_campaign_does_not_change() {
    let w = room(earlier(), 100);
    assert!(!meets(&w, &tools(&[("fake_weld", -1)])));
    assert!(w.craft_preview(recipes(), "box", 1).is_err());
    for at in [WELD, FORGE, SIDE] {
        assert!(w
            .work_offers(Worker::Survivor, &Target::Square(at))
            .is_empty());
    }
}

fn order(at: Point, pick: &str, answer: Answer) -> Order {
    Order {
        worker: Worker::Survivor,
        target: Target::Square(at),
        pick: pick.into(),
        tool: None,
        answer,
    }
}

/// Refuelling takes charcoal from the ground, puts one stack on the sealed
/// forge in 500 moves, and the stack can be taken out again.
#[test]
fn fuel_goes_in_and_comes_out() {
    let mut w = empty(Wave::CURRENT);
    w.place_single_by_id(SIDE, "charcoal").unwrap();
    w.place_single_by_id(FORGE, "charcoal").unwrap();
    let offers = w.work_offers(Worker::Survivor, &Target::Square(FORGE));
    let fuel = offers
        .iter()
        .find(|o| o.job.id == "furniture_fuel" && o.order.pick == "charcoal")
        .unwrap();
    assert_eq!(fuel.ask, crt_core::work::Ask::Amount { most: 30 });
    let report = w
        .start_work(
            "furniture_fuel",
            order(FORGE, "charcoal", Answer::Amount(25)),
            10_000,
        )
        .unwrap();
    assert_eq!((report.moves, report.end), (500, WorkEnd::Finished));
    assert_eq!(report.said[0].en, "It contains 55 charcoal.");
    assert_eq!(report.said[0].ko, "charcoal 55개가 들어 있습니다.");
    assert!(meets(&w, &tools(&[("char_forge", 55)])));
    assert_saves(&w, &empty(Wave::CURRENT));
    let stack = w
        .work_offers(Worker::Survivor, &Target::Square(FORGE))
        .into_iter()
        .find(|o| o.job.id == "furniture_unload")
        .unwrap();
    w.start_work("furniture_unload", stack.order, 10_000)
        .unwrap();
    assert!(!meets(&w, &tools(&[("char_forge", 1)])));
    let carried: u32 = w
        .instances()
        .filter(|it| it.position.is_none() && w.item_id(it.kind) == "charcoal")
        .map(|it| u32::from(w.pack_charges(it.id).unwrap()))
        .sum();
    assert_eq!(carried, 55);
    assert_saves(&w, &empty(Wave::CURRENT));
}

/// A save of this world loads and gives the same bytes again.
fn assert_saves(w: &World<'static>, recipient: &World<'static>) -> World<'static> {
    let state = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let new = restore(recipient, state);
    assert_eq!(
        serde_json::to_vec(&new.snapshot().unwrap()).unwrap(),
        serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
    );
    new
}

/// A survivor of fabrication 4 beside the welder with 100 kJ, a blade with
/// one step of damage and three scraps.
fn smith(wave: Wave) -> (World<'static>, u64) {
    let mut w = empty(wave);
    let mut profile = CharacterProfile::valley(Survivor::new(pack()), 0);
    profile.skills.insert("fabrication".into(), 4);
    w.set_survivor(profile.survivor(pack())).unwrap();
    w.enable_training(&profile).unwrap();
    w.enable_repair_outcomes(7).unwrap();
    w.place_item_by_id(SIDE, "scrap", 3).unwrap();
    let blade = w
        .give_starting_item(pack().item_kind("blade").unwrap())
        .unwrap();
    assert_eq!(w.damage_weapon(blade), Some(false));
    (charged(&w, 100), blade)
}

fn repair_offer(w: &World) -> Option<crt_core::work::Offer> {
    w.work_offers(Worker::Survivor, &Target::Square(WELD))
        .into_iter()
        .find(|o| o.job.id == "furniture_repair")
}

/// The numbers of BN at the grid welder: quality 10 doubles the skill of 4,
/// the difficulty is 3 of the known recipe plus 1 for the damage, so
/// 10 + 16 - 8 = 18 percent in 500 moves for 5 kJ. An unknown recipe adds one
/// level: 16 percent. The ordinary repair beside the welder says the same. A
/// save in the middle of the job gives the same result as none.
#[test]
fn a_repair_at_the_welder_uses_the_grid() {
    let (mut w, blade) = smith(Wave::CURRENT);
    let note = repair_offer(&w).unwrap().plan.unwrap();
    assert_eq!(note.moves, 500);
    assert_eq!(note.note.unwrap().en, "Success 16.0%  damage 0.0%");
    w.know_recipes(["blade".to_owned()].into());
    let offer = repair_offer(&w).unwrap();
    let note = offer.plan.clone().unwrap().note.unwrap();
    assert_eq!(note.ko, "성공 18.0%  손상 0.0%");
    let known = ["blade".to_owned()].into();
    let ordinary = w.repair_preview(recipes(), blade, &known).unwrap();
    assert_eq!(
        (ordinary.tool.as_str(), ordinary.success),
        ("fake_weld", 1800)
    );
    let mut whole = w.clone();
    let report = whole
        .start_work("furniture_repair", offer.order.clone(), 10_000)
        .unwrap();
    assert_eq!((report.moves, report.end), (500, WorkEnd::Finished));
    assert_eq!(energy(&whole), 95);
    let part = w.start_work("furniture_repair", offer.order, 200).unwrap();
    assert_eq!(part.end, WorkEnd::Spent);
    let mut resumed = restore(
        &smith(Wave::CURRENT).0,
        serde_json::to_value(w.snapshot().unwrap()).unwrap(),
    );
    resumed.know_recipes(["blade".to_owned()].into());
    let rest = resumed.continue_work(10_000).unwrap();
    assert_eq!((rest.moves, rest.said), (300, report.said));
    assert_eq!(
        serde_json::to_vec(&resumed.snapshot().unwrap()).unwrap(),
        serde_json::to_vec(&whole.snapshot().unwrap()).unwrap()
    );
}

/// With 4 kJ the welder cannot work, and an earlier campaign is offered
/// nothing.
#[test]
fn no_repair_without_charges_or_in_an_earlier_campaign() {
    let (w, _) = smith(Wave::CURRENT);
    let w = charged(&w, 4);
    let refused = repair_offer(&w).unwrap().plan.unwrap_err();
    assert_eq!(refused.en, "Not enough charges: 4/5");
    let (w, _) = smith(earlier());
    assert!(repair_offer(&w).is_none());
}

/// Only a game with this rule, and only a craft that could owe, can hold the
/// mark of payment in parts.
#[test]
fn a_forged_mark_of_owing_is_refused() {
    for wave in [earlier(), Wave::CURRENT] {
        let mut w = empty(wave);
        w.place_item_by_id(SIDE, "plank", 1).unwrap();
        w.enable_repair_outcomes(1).unwrap();
        // This recipe has no tool, so nothing can be owed.
        w.craft_for(recipes(), "box_plain", 1, 100).unwrap();
        let mut state = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        assert!(mark_owing(&mut state), "no job");
        let mut new = empty(wave);
        new.enable_repair_outcomes(1).unwrap();
        assert!(new
            .restore_snapshot(&serde_json::from_value(state).unwrap(), |_| unreachable!())
            .is_err());
    }
}

/// Set the mark on the record of the ingredients, wherever it is kept.
fn mark_owing(value: &mut Value) -> bool {
    match value {
        Value::Object(map) if map.contains_key("groups") && map.contains_key("rolls") => {
            map.insert("owing".into(), json!(true));
            true
        }
        Value::Object(map) => map.values_mut().any(mark_owing),
        Value::Array(list) => list.iter_mut().any(mark_owing),
        _ => false,
    }
}

fn crafting(wave: Wave, kj: u64, carried: &[&str]) -> World<'static> {
    let mut w = room(wave, kj);
    for id in carried {
        w.give_starting_item(pack().item_kind(id).unwrap()).unwrap();
    }
    w
}

/// BN keeps the tool that it selected at the start and charges it at each
/// twentieth, although another tool of the group would cost nothing there:
/// the welder pays 50/20 = 2 kJ and the kit 10/20 = 0. So an empty grid stops
/// the work. A resumed craft selects another tool only if that one has a
/// charge. A save keeps the selection, and a forged one is refused.
#[test]
fn only_the_selected_tool_pays_and_a_new_one_needs_a_charge() {
    let mut w = crafting(Wave::CURRENT, 30, &["spare_kit"]);
    w.craft_for(recipes(), "box_mixed", 1, 600).unwrap();
    assert_eq!(energy(&w), 30 - 12 - 2 * 2);
    let mut w = assert_saves(&w, &empty(Wave::CURRENT));
    let state = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let text = state.to_string();
    assert!(text.contains(r#""tools":["fake_weld"]"#), "{text}");
    let forged = text.replace(r#""tools":["fake_weld"]"#, r#""tools":["kit"]"#);
    assert!(empty(Wave::CURRENT)
        .restore_snapshot(&serde_json::from_str(&forged).unwrap(), |_| unreachable!())
        .is_err());
    let stopped = w.craft(recipes(), "box_mixed", 1).unwrap();
    assert_eq!(stopped.outcome.unwrap().stop, Some(CraftStop::Charges));
    assert!(!stopped.completed);
    assert!(w.craft(recipes(), "box_mixed", 1).is_err());
    w.place_single_by_id(SIDE, "last_kit").unwrap();
    assert!(w.craft(recipes(), "box_mixed", 1).unwrap().completed);
}

/// The payment in parts is a rule of this package also for carried tools: an
/// earlier campaign refuses a craft of 40 charges with 39, and it cannot hold
/// the mark of a craft that owes.
#[test]
fn an_earlier_campaign_pays_carried_tools_at_once() {
    let mut old = crafting(earlier(), 0, &["kit"]);
    assert!(old.craft_for(recipes(), "box_carried", 1, 100).is_err());
    let mut new = crafting(Wave::CURRENT, 0, &["kit"]);
    new.craft_for(recipes(), "box_carried", 1, 100).unwrap();
    assert!(serde_json::to_string(&new.snapshot().unwrap())
        .unwrap()
        .contains("\"owing\":true"));
    for wave in [earlier(), Wave::CURRENT] {
        let mut w = crafting(wave, 0, &["full_kit"]);
        w.enable_repair_outcomes(1).unwrap();
        w.craft_for(recipes(), "box_carried", 1, 100).unwrap();
        let mut state = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        assert!(mark_owing(&mut state), "no job");
        let state = state
            .to_string()
            .replace(r#""owing":true"#, r#""owing":true,"tools":["full_kit"]"#);
        let state: Value = serde_json::from_str(&state).unwrap();
        let mut recipient = empty(wave);
        recipient.enable_repair_outcomes(1).unwrap();
        let loaded =
            recipient.restore_snapshot(&serde_json::from_value(state).unwrap(), |_| unreachable!());
        assert_eq!(loaded.is_ok(), wave == Wave::CURRENT, "{loaded:?}");
    }
}

/// BN offers no repair at a forge: its examination only takes fuel. So there
/// is no job for it, and the ordinary repair does not burn its coal.
#[test]
fn a_forge_offers_no_repair() {
    let (w, blade) = smith(Wave::CURRENT);
    let mut w = charged(&w, 0);
    w.place_single_by_id(FORGE, "charcoal").unwrap();
    assert!(meets(&w, &tools(&[("char_forge", 8)])));
    let jobs: Vec<_> = w
        .work_offers(Worker::Survivor, &Target::Square(FORGE))
        .into_iter()
        .map(|o| o.job.id)
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    assert_eq!(jobs, ["furniture_fuel", "furniture_unload"]);
    let known = ["blade".to_owned()].into();
    let preview = w.repair_preview(recipes(), blade, &known);
    assert!(preview.map_or(true, |p| p.tool != "char_forge"));
}

fn forge_save(w: &World<'static>, change: impl Fn(&mut Value)) -> Value {
    let mut state = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert!(find_work(&mut state, &change), "no work in the save");
    state
}

fn find_work(value: &mut Value, change: &impl Fn(&mut Value)) -> bool {
    match value {
        Value::Object(map) if map.contains_key("job") && map.contains_key("order") => {
            change(value);
            true
        }
        Value::Object(map) => map.values_mut().any(|v| find_work(v, change)),
        Value::Array(list) => list.iter_mut().any(|v| find_work(v, change)),
        _ => false,
    }
}

fn loads(recipient: &World<'static>, state: Value) -> bool {
    recipient
        .clone()
        .restore_snapshot(&serde_json::from_value(state).unwrap(), |_| unreachable!())
        .is_ok()
}

/// A saved job holds only what its job can write. A stack or a fuel that is
/// no longer on the furniture is refused when the work goes on.
#[test]
fn a_forged_job_of_furniture_is_refused() {
    let mut w = empty(Wave::CURRENT);
    w.place_single_by_id(FORGE, "charcoal").unwrap();
    let plank = w.place_single_by_id(SIDE, "plank").unwrap();
    let unload = w
        .work_offers(Worker::Survivor, &Target::Square(FORGE))
        .into_iter()
        .find(|o| o.job.id == "furniture_unload")
        .unwrap();
    w.start_work("furniture_unload", unload.order, 50).unwrap();
    let fresh = empty(Wave::CURRENT);
    assert!(loads(&fresh, forge_save(&w, |_| {})));
    for (path, value) in [
        ("/total", json!(1)),
        ("/order/pick", json!("plank")),
        ("/order/pick", json!("999")),
        ("/order/answer", json!({"amount":1})),
        ("/job", json!("furniture_closed")),
        ("/job", json!("furniture_noise")),
        ("/job", json!("furniture_repair")),
        ("/job", json!("furniture_fuel")),
    ] {
        let state = forge_save(&w, |work| {
            match work.pointer_mut(path) {
                Some(old) => *old = value.clone(),
                None => work["order"]["answer"] = value.clone(),
            };
        });
        assert!(!loads(&fresh, state), "{path} {value}");
    }
    let other = forge_save(&w, |work| work["order"]["pick"] = json!(plank.to_string()));
    let mut other = restore(&fresh, other);
    let _ = other.continue_work(10_000);
    assert!(other
        .instances()
        .any(|it| it.id == plank && it.position == Some(SIDE)));
}

/// Two litres hold 80 charges of charcoal, so 30 leave room for 50. A stack
/// that the survivor cannot take with him stays on the forge.
#[test]
fn the_furniture_and_the_hands_limit_the_fuel() {
    const SMALL: Point = Point { x: 0, y: 2 };
    let mut w = empty(Wave::CURRENT);
    w.place_single_by_id(SMALL, "charcoal").unwrap();
    w.place_item_by_id(SIDE, "charcoal", 3).unwrap();
    let fuel = w
        .work_offers(Worker::Survivor, &Target::Square(SMALL))
        .into_iter()
        .find(|o| o.job.id == "furniture_fuel")
        .unwrap();
    assert_eq!(fuel.ask, crt_core::work::Ask::Amount { most: 50 });
    let (mut w, _) = smith(Wave::CURRENT);
    w.set_manual_pickup(true);
    w.place_item_by_id(FORGE, "charcoal", 200).unwrap();
    let unload = w
        .work_offers(Worker::Survivor, &Target::Square(FORGE))
        .into_iter()
        .find(|o| o.job.id == "furniture_unload")
        .unwrap();
    assert!(unload.plan.is_err(), "{:?}", unload.plan);
}

/// A stored report names only payments that a craft can write: energy of a
/// grid tool or fuel of a fuel tool, never of an ordinary item, both or none.
/// An earlier campaign has none of them.
#[test]
fn a_report_holds_only_possible_payments_of_furniture() {
    let mut w = room(Wave::CURRENT, 20);
    w.place_single_by_id(FORGE, "charcoal").unwrap();
    let needs = tools(&[("fake_weld", 5), ("char_forge", 5)]);
    let paid = w.consume_requirements(recipes(), &needs, 1).unwrap();
    assert_eq!(paid.fixtures.len(), 2);
    assert!(w.furniture_report_fits(&paid, Some(CraftStop::Charges)));
    assert!(!room(earlier(), 0).furniture_report_fits(&paid, None));
    assert!(!room(earlier(), 0).furniture_report_fits(&Default::default(), Some(CraftStop::Tool)));
    let index = |tool: &str| paid.fixtures.iter().position(|f| f.tool == tool).unwrap();
    let (grid, fuel) = (index("fake_weld"), index("char_forge"));
    let fuel_used = paid.fixtures[fuel].fuel[0].clone();
    let refused = |change: &dyn Fn(&mut crt_core::crafting::Consumption)| {
        let mut forged = paid.clone();
        change(&mut forged);
        assert!(!w.furniture_report_fits(&forged, None), "{forged:?}");
    };
    refused(&|p| p.fixtures[grid].tool = "plank".into());
    refused(&|p| p.fixtures[grid].tool = "welder".into());
    refused(&|p| p.fixtures[grid].kj = 0);
    refused(&|p| p.fixtures[grid].fuel = vec![fuel_used.clone()]);
    refused(&|p| p.fixtures[fuel].kj = 1);
    refused(&|p| p.fixtures[fuel].fuel.clear());
    refused(&|p| p.fixtures[fuel].fuel[0].count = 0);
    refused(&|p| p.fixtures[fuel].fuel[0].id = 0);
    refused(&|p| p.fixtures[fuel].fuel[0].kind = "plank".into());
    refused(&|p| p.fixtures.push(p.fixtures[0].clone()));
    let mut huge = paid.clone();
    huge.fixtures[grid].kj = u32::MAX;
    assert_eq!(huge.total_charges(), u64::from(u32::MAX) + 5);
    assert_eq!(huge.charges(), u32::MAX);
}

/// The noise of the mounted fish costs a charge and is heard at its square.
/// Without the charge it is refused before any time passes.
#[test]
fn the_noise_costs_a_charge_and_is_heard() {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":[".BS"],"fill_ter":"t_floor","furniture":{"B":"f_store","S":"f_fish"}
    }))
    .unwrap();
    let mut w = World::new(spec.build(pack()).unwrap(), ME_FISH).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    let calendar = Calendar::new(0, 12, 14).unwrap();
    w.enable_senses(calendar).unwrap();
    w.enable_settlement(calendar).unwrap();
    let at = Point { x: 2, y: 0 };
    let press = order(at, "", Answer::None);
    assert!(w
        .start_work("furniture_noise", press.clone(), 1000)
        .is_err());
    let mut state = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    state["settlement"]["zones"]["valley"]["stored_kj"] = json!(3);
    let mut w = restore(&w, state);
    let report = w.start_work("furniture_noise", press, 1000).unwrap();
    assert_eq!((report.moves, report.end), (100, WorkEnd::Finished));
    assert_eq!(w.grid_at(at).unwrap().stored_kj, 2);
    let state = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let sounds = state["senses"]["zones"]["valley"]["sounds"]
        .as_array()
        .unwrap();
    assert!(
        sounds
            .iter()
            .any(|s| s["position"] == json!({"x":2,"y":0}) && s["volume"] == 50),
        "{sounds:?}"
    );
}

const ME_FISH: Point = Point { x: 1, y: 0 };
