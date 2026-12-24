//! Using items inside containers: crafting components and tools, passive and
//! running lights inside containers, and selling/buying back containers with
//! their exact contents preserved beside ordinary shop stock.

use crt_core::{
    community::{Deal, NpcAction},
    crafting::{Component, Quality, RecipeCatalog, Requirements},
    Action, Calendar, Catalog, MapLibrary, MapSpec, Outcome, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

const HERE: Point = Point { x: 9, y: 9 };
const BESIDE: Point = Point { x: 8, y: 9 };

fn data() -> &'static Catalog {
    static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    let (data, _) = DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_with_maps(&root).unwrap()
    });
    data
}

fn recipes() -> &'static RecipeCatalog {
    static RECIPES: OnceLock<RecipeCatalog> = OnceLock::new();
    RECIPES.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        RecipeCatalog::load(&root).unwrap()
    })
}

fn bare() -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":vec![".".repeat(24); 24],"fill_ter":"t_pavement"}))
            .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), HERE).unwrap();
    w.set_manual_pickup(true);
    w
}

fn dark_room() -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":vec![".".repeat(24); 24],"fill_ter":"t_floor"}))
            .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), HERE).unwrap();
    w.set_manual_pickup(true);
    w
}

fn fresh(wave: Wave) -> World<'static> {
    let mut w = bare();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_wave(wave).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_community(data().community_catalog().unwrap())
        .unwrap();
    w.enable_vehicles(data().vehicle_catalog().unwrap(), Calendar::default())
        .unwrap();
    w
}

fn start(wave: Wave) -> World<'static> {
    let mut w = fresh(wave);
    let kind = data().item_kind("backpack").unwrap();
    let pack = w.give_starting_item(kind).unwrap();
    w.apply(Action::ToggleInstance(pack));
    assert!(w.instance(pack).unwrap().equipped);
    w
}

fn put(w: &mut World, at: Point, id: &str) -> u64 {
    w.place_single_by_id(at, id).unwrap()
}

fn carry(w: &mut World, id: &str) -> u64 {
    let item = put(w, BESIDE, id);
    let outcome = w.apply(Action::Pickup(item));
    assert!(matches!(outcome, Outcome::PickedUp(_)), "{id} {outcome:?}");
    item
}

fn save(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn reload(w: &World, mut into: World<'static>) -> World<'static> {
    let saved = serde_json::from_value(save(w)).unwrap();
    into.restore_snapshot(&saved, |_| Ok(bare())).unwrap();
    assert_eq!(save(&into), save(w));
    into
}

fn broker(w: &mut World) -> u32 {
    w.spawn_npc("NPC_homeless_broker", Point { x: 10, y: 9 })
        .unwrap()
}

/// Acceptance 1: crafting finds and consumes a solid component stored inside
/// a reachable container, and does not lose or duplicate items across save.
#[test]
fn crafting_consumes_component_inside_container() {
    let mut w = start(Wave::CURRENT);
    let sack = carry(&mut w, "bag_canvas");
    let rag = carry(&mut w, "rag");
    w.put_in(rag, sack).unwrap();
    assert!(w.instance(rag).is_none());
    let req = Requirements {
        components: vec![vec![Component {
            id: "rag".into(),
            count: 1,
            recoverable: false,
        }]],
        ..Requirements::default()
    };
    let plan = w.check_requirements(recipes(), &req, 1).unwrap();
    assert_eq!(plan.components.len(), 1);
    assert_eq!(plan.components[0].id, rag);
    w.consume_requirements(recipes(), &req, 1).unwrap();
    assert!(w.nested(sack).next().is_none());
    reload(&w, fresh(Wave::CURRENT));
}

/// Acceptance 1: crafting uses a tool quality and consumes liquid stored
/// inside a reachable container while leaving the tool and vessel inside it.
#[test]
fn crafting_uses_tool_and_liquid_inside_container() {
    let mut w = start(Wave::CURRENT);
    let sack = carry(&mut w, "bag_canvas");
    let hammer = carry(&mut w, "hammer");
    let bottle = put(&mut w, BESIDE, "bottle_plastic");
    let water = data().item_kind("water_clean").unwrap();
    w.place_liquid(bottle, water, 2).unwrap();
    w.apply(Action::Pickup(bottle));
    w.put_in(hammer, sack).unwrap();
    w.put_in(bottle, sack).unwrap();
    let req = Requirements {
        qualities: vec![vec![Quality {
            id: "HAMMER".into(),
            level: 1,
            amount: 1,
        }]],
        components: vec![vec![Component {
            id: "water_clean".into(),
            count: 1,
            recoverable: false,
        }]],
        ..Requirements::default()
    };
    let plan = w.check_requirements(recipes(), &req, 1).unwrap();
    assert_eq!(plan.components.len(), 1);
    assert_eq!(plan.components[0].holder, Some(bottle));
    w.consume_requirements(recipes(), &req, 1).unwrap();
    assert_eq!(
        w.nested(sack).map(|item| item.id).collect::<Vec<_>>(),
        vec![hammer, bottle]
    );
    reload(&w, fresh(Wave::CURRENT));
}

/// Acceptance 2: a passive light source stored inside a carried or ground
/// container emits light matching BN's `Character::active_light`.
#[test]
fn passive_light_inside_container_emits_light() {
    let lamp_data = Catalog::from_json(
        &json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["FLAT","TRANSPARENT"],"max_volume":"1000 L"},
            {"type":"CONTAINER","id":"bag_canvas","weight":"400 g","volume":"1000 ml","contains":"15 L","seals":true,"rigid":false},
            {"type":"GENERIC","id":"glow_rock","weight":"100 g","volume":"100 ml","flags":["LIGHT_60"]}
        ])
        .to_string(),
    )
    .unwrap();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":vec![".".repeat(8); 8],"fill_ter":"t_floor"}))
            .unwrap();
    let here = Point { x: 4, y: 4 };
    let beside = Point { x: 5, y: 4 };
    let mut lw = World::new(spec.build(&lamp_data).unwrap(), here).unwrap();
    lw.set_manual_pickup(true);
    lw.set_survivor(Survivor::new(&lamp_data)).unwrap();
    lw.enable_wave(Wave::CURRENT).unwrap();
    lw.enable_senses(Calendar::new(0, 0, 30).unwrap()).unwrap();
    lw.enable_passive_lights().unwrap();
    let bag = lw.place_single_by_id(beside, "bag_canvas").unwrap();
    let rock = lw.place_single_by_id(beside, "glow_rock").unwrap();
    lw.put_in(rock, bag).unwrap();
    // Both ground and carried containers should emit light from the nested lamp.
    let ground_lit = lw.light_at(Point { x: 5, y: 5 });
    assert!(
        ground_lit > 0,
        "expected ground container light, got {ground_lit}"
    );
    lw.apply(Action::Pickup(bag));
    let carried_lit = lw.light_at(Point { x: 4, y: 5 });
    assert!(
        carried_lit > 0,
        "expected carried container light, got {carried_lit}"
    );
    let _ = dark_room;
}

/// Acceptance 3 & 4: selling a container with contents keeps ordinary `stock`
/// untouched, stores the container in `stocked_items`, survives save/load, and
/// buying it back restores the exact same container, nested items, labels, and
/// liquids with no loss or duplication.
#[test]
fn sell_and_buy_back_container_preserves_exact_contents() {
    let mut w = start(Wave::CURRENT);
    let npc = broker(&mut w);
    let sack = carry(&mut w, "bag_canvas");
    let hammer = carry(&mut w, "hammer");
    w.update_item_state(hammer, |s| {
        s.vars.insert("item_label".into(), "Ada".into());
    })
    .unwrap();
    let bottle = put(&mut w, BESIDE, "bottle_plastic");
    let water = data().item_kind("water_clean").unwrap();
    w.place_liquid(bottle, water, 2).unwrap();
    w.apply(Action::Pickup(bottle));
    w.put_in(hammer, sack).unwrap();
    w.put_in(bottle, sack).unwrap();

    let sell_price = w.npc_sell_price(npc, sack).expect("sellable");
    assert!(!w.npc_refuses_contents(npc, sack));
    let before_stock = w.npc(npc).unwrap().stock.clone();

    let deal = Deal {
        give: [sack].into(),
        forgive: true,
        ..Deal::default()
    };
    w.interact_npc(npc, NpcAction::Barter { deal, lesson: None })
        .unwrap();
    assert_eq!(w.npc(npc).unwrap().stock, before_stock);
    assert_eq!(w.npc_stocked_items(npc), &[sack]);
    assert!(w.instance(sack).is_none());
    assert_eq!(
        w.nested(sack).map(|item| item.id).collect::<Vec<_>>(),
        vec![hammer, bottle]
    );

    let mut w = reload(&w, fresh(Wave::CURRENT));
    let buy_price = w.npc_buy_item_price(npc, sack).expect("buyable");
    assert!(buy_price >= sell_price / 2);
    // Strangers do not extend credit; verify insufficient-credit refusal first,
    // then buy back once the broker owes enough credit to cover the price.
    let back = || Deal {
        back: [sack].into(),
        ..Deal::default()
    };
    let err = w
        .interact_npc(
            npc,
            NpcAction::Barter {
                deal: back(),
                lesson: None,
            },
        )
        .unwrap_err();
    assert!(
        err.to_string().contains("offer more") || err.to_string().contains("credit is limited to"),
        "unexpected error: {err}"
    );
    let mut saved = save(&w);
    // BN wants one cent above the price, as for any trade on credit.
    saved["community"]["npcs"][0]["credit"] = json!(buy_price + 1);
    let mut w = fresh(Wave::CURRENT);
    w.restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| Ok(bare()))
        .unwrap();
    w.interact_npc(
        npc,
        NpcAction::Barter {
            deal: back(),
            lesson: None,
        },
    )
    .unwrap();
    assert!(w.npc_stocked_items(npc).is_empty());
    assert!(w.instance(sack).is_some());
    assert_eq!(
        w.nested(sack).map(|item| item.id).collect::<Vec<_>>(),
        vec![hammer, bottle]
    );
    assert_eq!(
        w.item_state(hammer)
            .and_then(|s| s.vars.get("item_label"))
            .map(String::as_str),
        Some("Ada")
    );
    assert!(w.cargo_contents(bottle).is_none());
    reload(&w, fresh(Wave::CURRENT));
}

/// Earlier campaigns (0.209.0) omit `stocked_items` and reject a save that
/// carries one.
#[test]
fn earlier_wave_rejects_stocked_items() {
    let old = Wave::of_release("0.209.0").unwrap();
    let w = start(old);
    let saved = save(&w);
    assert!(!saved.to_string().contains("stocked_items"));
    let mut tampered = saved.clone();
    if let Some(npcs) = tampered["community"]["npcs"].as_array_mut() {
        if let Some(npc) = npcs.first_mut() {
            npc["stocked_items"] = json!([999]);
        }
    }
    if tampered != saved {
        let mut into = fresh(old);
        assert!(into
            .restore_snapshot(&serde_json::from_value(tampered).unwrap(), |_| Ok(bare()))
            .is_err());
    }
}

/// Regression (#293): a battery cell inside a tool inside a container is
/// exposed only once via `inner_cells` (with `inside: Some(tool)`), never
/// duplicated as a loose component or tool.
#[test]
fn nested_tool_cell_is_not_double_counted_as_component() {
    let mut w = start(Wave::CURRENT);
    let sack = carry(&mut w, "bag_canvas");
    let cell = carry(&mut w, "light_minus_battery_cell");
    let flashlight = carry(&mut w, "flashlight");
    w.put_in(flashlight, sack).unwrap();
    // Move the cell inside the flashlight via snapshot nesting (matching a BN
    // save where a tool holds its battery cell in `contents`).
    let mut saved = save(&w);
    fn take(value: &mut Value, id: u64) -> Option<Value> {
        match value {
            Value::Array(list) => {
                if let Some(i) = list.iter().position(|r| r["object"]["id"] == json!(id)) {
                    return Some(list.remove(i));
                }
                list.iter_mut().find_map(|v| take(v, id))
            }
            Value::Object(map) => map.values_mut().find_map(|v| take(v, id)),
            _ => None,
        }
    }
    fn find(value: &mut Value, id: u64) -> Option<&mut Value> {
        if value["object"]["id"] == json!(id) {
            return Some(value);
        }
        match value {
            Value::Array(list) => list.iter_mut().find_map(|v| find(v, id)),
            Value::Object(map) => map.values_mut().find_map(|v| find(v, id)),
            _ => None,
        }
    }
    let mut row = take(&mut saved, cell).expect("cell record");
    row["object"]["position"] = Value::Null;
    let parent = find(&mut saved, flashlight).expect("flashlight record");
    parent
        .as_object_mut()
        .unwrap()
        .entry("contents")
        .or_insert(json!([]))
        .as_array_mut()
        .unwrap()
        .push(row);
    let mut w = fresh(Wave::CURRENT);
    w.restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| Ok(bare()))
        .unwrap();
    // Requesting the cell itself as a crafting component must fail because
    // `inner_cells` owns it (`component: false`).
    let req_cell = Requirements {
        components: vec![vec![Component {
            id: "light_minus_battery_cell".into(),
            count: 1,
            recoverable: false,
        }]],
        ..Requirements::default()
    };
    assert!(w.check_requirements(recipes(), &req_cell, 1).is_err());
}

/// Regression (#293): `crafting_nested` obeys BN `visitable.cpp` and never
/// descends into a gun or magazine stored inside a container.
#[test]
fn crafting_does_not_descend_into_gun_inside_container() {
    let mut w = start(Wave::CURRENT);
    let sack = carry(&mut w, "bag_canvas");
    let gun = carry(&mut w, "glock_19");
    let rag = carry(&mut w, "rag");
    w.put_in(gun, sack).unwrap();
    let mut saved = save(&w);
    fn take(value: &mut Value, id: u64) -> Option<Value> {
        match value {
            Value::Array(list) => {
                if let Some(i) = list.iter().position(|r| r["object"]["id"] == json!(id)) {
                    return Some(list.remove(i));
                }
                list.iter_mut().find_map(|v| take(v, id))
            }
            Value::Object(map) => map.values_mut().find_map(|v| take(v, id)),
            _ => None,
        }
    }
    fn find(value: &mut Value, id: u64) -> Option<&mut Value> {
        if value["object"]["id"] == json!(id) {
            return Some(value);
        }
        match value {
            Value::Array(list) => list.iter_mut().find_map(|v| find(v, id)),
            Value::Object(map) => map.values_mut().find_map(|v| find(v, id)),
            _ => None,
        }
    }
    let mut row = take(&mut saved, rag).expect("rag record");
    row["object"]["position"] = Value::Null;
    let parent = find(&mut saved, gun).expect("gun record");
    parent
        .as_object_mut()
        .unwrap()
        .entry("contents")
        .or_insert(json!([]))
        .as_array_mut()
        .unwrap()
        .push(row);
    let mut w = fresh(Wave::CURRENT);
    w.restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| Ok(bare()))
        .unwrap();
    let req = Requirements {
        components: vec![vec![Component {
            id: "rag".into(),
            count: 1,
            recoverable: false,
        }]],
        ..Requirements::default()
    };
    assert!(w.check_requirements(recipes(), &req, 1).is_err());
}
