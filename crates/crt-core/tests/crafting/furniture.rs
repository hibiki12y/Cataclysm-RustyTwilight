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
            furniture("f_fish", "S", json!({"crafting_pseudo_item":"fake_fish",
                "examine_action":"use_furn_fake_item"})),
            tool("fake_weld", json!({"qualities":[["WELD",2]],"charges_per_use":5,
                "use_action":{"type":"repair_item","item_action_type":"repair_metal",
                    "materials":["steel"],"skill":"fabrication","cost_scaling":1,
                    "tool_quality":10,"move_cost":500}})),
            tool("fake_iron", json!({})),
            tool("fake_fish", json!({"flags":[],"use_action":["manualnoise"]})),
            tool("char_forge", json!({"flags":[],"sub":"forge","ammo":["charcoal","coal"]})),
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
        "rows":[".B....", "FxW...", "......"],"fill_ter":"t_floor",
        "terrain":{"x":"t_floor"},
        "furniture":{"B":"f_store","W":"f_weld","F":"f_forge"}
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
    let stack = w
        .work_offers(Worker::Survivor, &Target::Square(FORGE))
        .into_iter()
        .find(|o| o.job.id == "furniture_unload")
        .unwrap();
    w.start_work("furniture_unload", stack.order, 10_000)
        .unwrap();
    assert!(!meets(&w, &tools(&[("char_forge", 1)])));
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
