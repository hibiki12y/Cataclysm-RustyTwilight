//! Exercise construction, field work and power with physical game items.

use crt_core::{
    crafting::RecipeCatalog, Action, Calendar, Catalog, CropStage, Direction, MapSpec, Outcome,
    Point, Wave, World,
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path, sync::OnceLock};

const SECOND: u32 = 100;
const MINUTE: u32 = 60 * SECOND;
const HOUR: u32 = 60 * MINUTE;

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}
fn farm() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(||Catalog::from_json(&json!([
        {"type":"terrain","id":"t_dirt","name":"soil","symbol":".","move_cost":2,"flags":["PLOWABLE","FLAT","TRANSPARENT"]},
        {"type":"terrain","id":"t_dirtmound","copy-from":"t_dirt","flags":["PLANTABLE","TRANSPARENT"]},
        {"type":"terrain","id":"closed","name":"door","symbol":"+","move_cost":0,"open":"open","bash":{"str_min":4,"str_max":7,"ter_set":"t_dirt","items":[{"item":"splinter","count":2}]}},
        {"type":"terrain","id":"open","copy-from":"t_dirt","close":"closed"},
        {"type":"furniture","id":"chair","name":"chair","move_cost_mod":0,"symbol":"c","required_str":5,"flags":"TRANSPARENT"},
        {"type":"furniture","id":"f_plant_seed","copy-from":"chair","flags":["PLANT","TRANSPARENT","SEALED"]},
        {"type":"furniture","id":"f_plant_seedling","copy-from":"f_plant_seed"},
        {"type":"furniture","id":"f_plant_mature","copy-from":"f_plant_seed"},
        {"type":"furniture","id":"f_plant_harvest","copy-from":"f_plant_seed"},
        {"type":"furniture","id":"store","copy-from":"chair","active":["battery",{"max_stored":100}]},
        {"type":"furniture","id":"sun","copy-from":"chair","active":["solar",{"power":80}]},
        {"type":"furniture","id":"charger","copy-from":"chair","active":["charger",{"power":60}]},
        {"type":"furniture","id":"generator","copy-from":"chair","active":["steady_consumer",{"power":-10,"consume_every":"300 s"}]},
        {"type":"furniture","id":"off","copy-from":"chair","transforms_into":"lamp"},
        {"type":"furniture","id":"lamp","copy-from":"chair","transforms_into":"off","active":["charge_watcher",{"min_power":5,"transform":{"id":"lit"}}]},
        {"type":"furniture","id":"lit","copy-from":"chair","transforms_into":"off","light_emitted":160,"active":["steady_consumer",{"power":3,"consume_every":"300 s","transform":{"id":"lamp"}}]},
        {"type":"MAGAZINE","id":"battery","ammo_type":"battery","capacity":100,"flags":"RECHARGE","weight":"1 g","volume":"5 ml"},
        {"type":"GENERIC","id":"plank","weight":"20 g","volume":"20 ml"},
        {"type":"GENERIC","id":"splinter"},
        {"type":"COMESTIBLE","id":"corn","comestible_type":"FOOD","weight":"40 g","volume":"50 ml","calories":120,"spoils_in":"2 days"},
        {"type":"COMESTIBLE","id":"seed","copy-from":"corn","charges":4,"seed_data":{"fruit":"corn","grow":"3 h","byproducts":["splinter"]}},
        {"type":"construction","id":"door","time":"2m","pre_special":"check_empty","components":[[["plank",2]]],"required_skills":[["fabrication",1]],"post_terrain":"closed"}
    ]).to_string()).unwrap())
}

fn bare(row: &str) -> World<'static> {
    let map:MapSpec=serde_json::from_value(json!({"rows":[row,".".repeat(row.len())],"fill_ter":"t_dirt",
        "terrain":{"+":"closed"},"furniture":{"B":"store","S":"sun","G":"generator","L":"lamp","C":"charger","c":"chair"}})).unwrap();
    World::new(map.build(farm()).unwrap(), p(0)).unwrap()
}

fn game(row: &str, hour: u8) -> World<'static> {
    let mut w = bare(row);
    let calendar = Calendar::new(0, hour, 14).unwrap();
    w.enable_senses(calendar).unwrap();
    w.enable_settlement(calendar).unwrap();
    w
}
fn saved(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn restore(w: &World<'_>, row: &str, hour: u8) -> World<'static> {
    let mut copy = game(row, hour);
    let bytes = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    copy.restore_snapshot(&serde_json::from_slice(&bytes).unwrap(), |_| {
        Ok(bare("..."))
    })
    .unwrap();
    assert_eq!(saved(&copy), saved(w));
    copy
}

/// Build and open a door, then load its terrain and the later door delta.
/// Destroying it must reopen the sight line and spawn exactly two splinters.
#[test]
fn constructing_then_bashing_a_door_preserves_the_correct_base_tile() {
    let mut w = game("........", 12);
    let recipes = RecipeCatalog::default();
    let skills = BTreeMap::from([("fabrication".into(), 1)]);
    let plank = farm().item_kind("plank").unwrap();
    w.give_starting_item(plank).unwrap();
    w.give_starting_item(plank).unwrap();
    let before = saved(&w);
    assert!(w
        .construct(p(1), "door", &BTreeMap::new(), &recipes)
        .is_err());
    assert!(w.construct(p(3), "door", &skills, &recipes).is_err());
    let plan = w
        .construction_preview(p(1), "door", &skills, &recipes)
        .unwrap();
    assert_eq!(saved(&w), before);
    assert_eq!(plan.moves, 2 * MINUTE);
    let report = w.construct(p(1), "door", &skills, &recipes).unwrap();
    assert!(report.completed);
    assert_eq!(report.consumed, plan.consumed);
    assert_eq!(w.count(plank), 0);
    assert_eq!(w.elapsed_moves(), u64::from(2 * MINUTE));
    assert!(!w.can_see(p(2)));
    assert_eq!(w.apply(Action::Open(Direction::East)), Outcome::Opened);
    let mut copy = restore(&w, "........", 12);
    assert!(copy.can_see(p(2)));
    assert_eq!(copy.apply(Action::Close(Direction::East)), Outcome::Closed);
    assert!(copy.bash_at(p(1)).unwrap());
    assert_eq!(copy.map().at(p(1)).unwrap().terrain.id, "t_dirt");
    assert_eq!(
        copy.items_at(p(1)),
        &[(farm().item_kind("splinter").unwrap(), 2)]
    );
    assert!(copy.can_see(p(2)));
    restore(&copy, "........", 12);
}

/// Moving one chair leaves the original tile free and does not allow a
/// mounted battery or the survivor to be used as a destination.
#[test]
fn furniture_moves_between_two_free_neighbors() {
    let mut w = game(".c.B", 12);
    let to = Point { x: 1, y: 1 };
    assert!(w.move_furniture(p(1), p(0)).is_err());
    w.move_furniture(p(1), to).unwrap();
    let loaded = restore(&w, ".c.B", 12);
    assert_eq!(loaded.map().at(to).unwrap().furniture.unwrap().id, "chair");
    assert!(loaded.map().at(p(1)).unwrap().furniture.is_none());
    let mut packed = game(".B.", 12);
    assert!(packed.move_furniture(p(1), to).is_err());
}

/// Take exactly one charge from a four-seed pack. A different zone may be
/// active during maturation. Harvest yields a fresh fruit, seed and debris.
#[test]
fn plants_mature_on_the_global_clock_while_their_map_is_parked() {
    let mut w = game("...", 12);
    let id = w
        .give_starting_item(farm().item_kind("seed").unwrap())
        .unwrap();
    assert!(w.sow(p(1), id).is_err());
    w.till(p(1)).unwrap();
    w.sow(p(1), id).unwrap();
    assert_eq!(w.pack_charges(id), Some(3));
    assert_eq!(w.crop_at(p(1)).unwrap().stage, CropStage::Seed);
    assert!(w.harvest(p(1), 0).is_err());
    w.advance_time(HOUR).unwrap();
    assert_eq!(w.crop_at(p(1)).unwrap().stage, CropStage::Seedling);
    w.enter_zone("forest", Some(bare("..."))).unwrap();
    w.advance_time(2 * HOUR - 1).unwrap();
    let mut copy = restore(&w, "...", 12);
    copy.enter_zone("valley", None).unwrap();
    assert_eq!(copy.crop_at(p(1)).unwrap().stage, CropStage::Mature);
    copy.advance_time(1).unwrap();
    assert_eq!(copy.crop_at(p(1)).unwrap().stage, CropStage::Harvest);
    let ids = copy.harvest(p(1), 0).unwrap();
    assert_eq!(ids.len(), 3);
    assert!(copy.crop_at(p(1)).is_none());
    assert!(copy.harvest(p(1), 0).is_err());
    assert_eq!(copy.pack_charges(id), Some(3));
    assert_eq!(copy.items_at(p(1)).len(), 3);
    restore(&copy, "...", 12);
}

/// A ten-minute panel tick charges a mounted battery. A physical carried
/// battery can draw only the remaining grid reserve. At night output is zero.
#[test]
fn solar_power_is_integrated_and_charging_cannot_create_energy() {
    let row = ".CBS";
    let mut w = game(row, 12);
    let id = w
        .give_starting_item(farm().item_kind("battery").unwrap())
        .unwrap();
    assert!(!w.near_charger());
    w.advance_time(10 * MINUTE - 1).unwrap();
    assert_eq!(w.grid().unwrap().stored_kj, 0);
    w.advance_time(1).unwrap();
    assert_eq!(w.grid().unwrap().stored_kj, 48);
    let mut copy = restore(&w, row, 12);
    assert!(copy.near_charger());
    assert_eq!(
        copy.apply(Action::Charge { id, amount: 99 }),
        Outcome::Charged(48)
    );
    assert_eq!(copy.grid().unwrap().stored_kj, 0);
    assert_eq!(copy.battery(id).unwrap().charges, 48);
    assert_eq!(
        copy.apply(Action::Charge { id, amount: 1 }),
        Outcome::NoCharger
    );
    let mut dark = game(row, 0);
    dark.advance_time(HOUR).unwrap();
    assert_eq!(dark.grid().unwrap().stored_kj, 0);
    w.advance_time(HOUR).unwrap();
    assert_eq!(w.grid().unwrap().stored_kj, 100);
}

/// A powered lamp changes the real furniture and light field. Turning
/// it off prevents the next five-minute consumer tick, including on reload.
#[test]
fn a_generator_and_lamp_keep_their_local_grid_after_a_save() {
    let mut w = game(".LBG", 0);
    assert!(w.light_at(p(1)) < 10);
    w.advance_time(5 * MINUTE).unwrap();
    assert_eq!(w.light_at(p(1)), 160);
    assert_eq!(w.grid().unwrap().stored_kj, 10);
    w.advance_time(5 * MINUTE).unwrap();
    assert_eq!(w.grid().unwrap().stored_kj, 17);
    let mut copy = restore(&w, ".LBG", 0);
    copy.switch_appliance(p(1)).unwrap();
    assert!(copy.light_at(p(1)) < 10);
    copy.advance_time(5 * MINUTE).unwrap();
    assert_eq!(copy.grid().unwrap().stored_kj, 27);
}

/// Keep unavailable energy and forged terrain out of the loaded game.
/// Failed restoration must leave the original recipient unchanged.
#[test]
fn corrupt_grid_or_crop_is_rejected() {
    let mut w = game("..B", 12);
    let id = w
        .give_starting_item(farm().item_kind("seed").unwrap())
        .unwrap();
    w.till(p(1)).unwrap();
    w.sow(p(1), id).unwrap();
    let mut fresh = game("..B", 12);
    let before = saved(&fresh);
    for (field, value) in [
        ("/settlement/zones/valley/stored_kj", json!(101)),
        ("/settlement/zones/valley/crops/1/stage", json!("harvest")),
        (
            "/settlement/zones/valley/changes/1/original/terrain",
            json!("closed"),
        ),
    ] {
        let mut snapshot = saved(&w);
        *snapshot.pointer_mut(field).unwrap() = value;
        assert!(fresh
            .restore_snapshot(
                &serde_json::from_value(snapshot).unwrap(),
                |_| unreachable!()
            )
            .is_err());
        assert_eq!(saved(&fresh), before);
    }
}

/// Fill the six-portion canteen after a smaller bottle already contains
/// water. Boiling six must release the whole canteen for the output.
#[test]
fn a_pump_refills_a_physical_canteen_without_mixing_batches() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let data = Catalog::load_for_mission(&path).unwrap();
    let recipes = data.recipe_catalog().unwrap();
    let map: MapSpec = serde_json::from_value(json!({
        "rows": ["..p."], "fill_ter": "t_dirt", "terrain": {"p": "t_water_pump"}
    }))
    .unwrap();
    let mut w = World::new(map.build(&data).unwrap(), p(1)).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    let raw = data.item_kind("water").unwrap();
    let bottle = w.place_single_by_id(p(0), "bottle_plastic").unwrap();
    let old = w.place_liquid(bottle, raw, 2).unwrap();
    let canteen = w
        .give_starting_item(data.item_kind("canteen").unwrap())
        .unwrap();
    let remote = w.place_single_by_id(p(3), "bottle_plastic").unwrap();
    let cell = w
        .give_starting_item(data.item_kind("medium_battery_cell").unwrap())
        .unwrap();
    let before = saved(&w);
    assert!(w.fill_from_source(p(2), remote).is_err());
    assert!(w.fill_from_source(p(2), bottle).is_err());
    assert!(w.fill_from_source(p(0), canteen).is_err());
    assert_eq!(before, saved(&w));
    assert_eq!(w.fill_from_source(p(2), canteen).unwrap(), 6);
    assert_eq!(w.elapsed_moves(), 600);
    let filled = w.contents(canteen).unwrap();
    assert_eq!(filled.kind, raw);
    assert_ne!(old, filled.id);
    for name in ["pan", "hotplate"] {
        w.place_single_by_id(p(0), name).unwrap();
    }
    w.set_charger(p(1)).unwrap();
    assert_eq!(
        w.apply(Action::Charge {
            id: cell,
            amount: 18
        }),
        Outcome::Charged(18)
    );
    let report = w.craft(recipes, "water_clean", 6).unwrap();
    assert!(report.completed);
    let clean = w.contents(canteen).unwrap();
    assert_eq!(clean.kind, data.item_kind("water_clean").unwrap());
    assert_eq!(clean.charges, 6);
    assert_ne!(clean.id, filled.id);
    assert_eq!(w.contents(bottle).unwrap().id, old);
    assert_eq!(w.contents(bottle).unwrap().charges, 2);
    assert_eq!(w.battery(cell).unwrap().charges, 0);
    assert!(w.fill_from_source(p(2), canteen).is_err());
}

/// Resolve real BN recipes and seeds. Build a chair with carpenter's
/// tools, then grow and harvest carrots using the default seasonal scaling.
#[test]
fn real_bn_carpentry_and_horticulture_share_the_ordinary_inventory() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let data = Catalog::load_for_mission(&path).unwrap();
    let recipes = data.recipe_catalog().unwrap();
    let seeds = data
        .item_ids()
        .filter(|&id| data.item_definition(id).unwrap().seed.is_some())
        .count();
    assert_eq!(data.constructions().count(), 549);
    assert_eq!(seeds, 69);
    for plan in data.constructions() {
        recipes
            .resolve(&plan.requirements)
            .unwrap_or_else(|e| panic!("{}: {e:#}", plan.id));
    }
    let chair = data.construction("constr_chair").unwrap();
    assert_eq!(chair.duration_moves, 30 * MINUTE);
    let map: MapSpec =
        serde_json::from_value(json!({"rows":["...","..."],"fill_ter":"t_dirt"})).unwrap();
    let mut w = World::new(map.build(&data).unwrap(), p(0)).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    for name in ["2x4", "2x4", "2x4", "2x4", "hammer", "nail"] {
        w.give_starting_item(data.item_kind(name).unwrap()).unwrap();
    }
    let seed = w
        .give_starting_item(data.item_kind("seed_carrot").unwrap())
        .unwrap();
    let skills = BTreeMap::from([("fabrication".into(), 2)]);
    let site = Point { x: 0, y: 1 };
    let build = w.construct(site, "constr_chair", &skills, recipes).unwrap();
    assert!(build.completed);
    assert_eq!(w.map().at(site).unwrap().furniture.unwrap().id, "f_chair");
    assert_eq!(w.count(data.item_kind("2x4").unwrap()), 0);
    assert_eq!(w.count(data.item_kind("hammer").unwrap()), 1);
    w.till(p(1)).unwrap();
    w.sow(p(1), seed).unwrap();
    w.advance_time(21 * 24 * HOUR).unwrap();
    assert_eq!(w.crop_at(p(1)).unwrap().stage, CropStage::Mature);
    w.advance_time(24 * HOUR).unwrap();
    assert_eq!(w.crop_at(p(1)).unwrap().stage, CropStage::Harvest);
    let out = w.harvest(p(1), 0).unwrap();
    assert!(out
        .iter()
        .any(|&id| w.instance(id).unwrap().kind == data.item_kind("carrot").unwrap()));
}

/// What: a marloss plant of a campaign before planted crops is still
/// harvested, and a new campaign refuses it.
/// Why: CRT has no harvest of its own for it, and a released campaign must
/// replay as it did.
/// How: sow one with the BN data, wait until it is ripe and harvest it.
#[test]
fn only_new_campaigns_refuse_the_marloss_harvest() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let data = Catalog::load(&path).unwrap();
    for wave in [None, Wave::of_release("0.209.0"), Some(Wave::CURRENT)] {
        let map: MapSpec =
            serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_dirt"})).unwrap();
        let mut w = World::new(map.build(&data).unwrap(), p(0)).unwrap();
        if let Some(wave) = wave {
            w.enable_wave(wave).unwrap();
        }
        w.enable_settlement(Calendar::default()).unwrap();
        let seed = w
            .give_starting_item(data.item_kind("marloss_seed").unwrap())
            .unwrap();
        w.till(p(1)).unwrap();
        w.sow(p(1), seed).unwrap();
        w.advance_time(30 * 24 * HOUR).unwrap();
        assert_eq!(w.crop_at(p(1)).unwrap().stage, CropStage::Harvest);
        let out = w.harvest(p(1), 0);
        assert_eq!(out.is_err(), wave == Some(Wave::CURRENT), "{wave:?}");
        assert_eq!(w.crop_at(p(1)).is_some(), out.is_err());
    }
}
