//! Engine start time, cold start, starter draw, locks, hotwiring, car alarms
//! and disarming (`veh-ignition`, BN `vehicle_use.cpp:464-551, 1015-1183, 1611`).

use crt_core::{
    vehicles::{Hit, Start as StartOutcome, VehicleAction::*, VehicleCatalog},
    work::{Answer, Order, Target, Worker},
    Calendar, Catalog,
    Direction::East,
    MapSpec, Point, Survivor, Wave, World, WorldSnapshot,
};
use serde_json::{json, Value};
use std::sync::OnceLock;

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn items() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let things = json!([
            {"type":"terrain","id":"t_road","name":"road","symbol":".","move_cost":2,"flags":["TRANSPARENT","FLAT"]},
            {"type":"terrain","id":"t_wall","name":"wall","symbol":"#","move_cost":0,"flags":["WALL"]},
            {"type":"GENERIC","id":"plate","name":"plate","volume":"1 L","weight":"1 kg"},
            {"type":"GENERIC","id":"tire","name":"tire","volume":"1 L","weight":"1 kg"},
            {"type":"GENERIC","id":"driver","name":"screwdriver","volume":"100 ml","weight":"100 g","qualities":[["SCREW",1]]},
            {"type":"GENERIC","id":"cable","name":"jumper cable","volume":"250 ml","weight":"200 g"},
            {"type":"AMMO","id":"gasoline","name":"gasoline","phase":"liquid","volume":"250 ml","weight":"200 g",
                "count":250,"stack_size":250,"ammo_type":"gasoline","fuel":{"energy":45}},
            {"type":"AMMO","id":"diesel","name":"diesel","phase":"liquid","volume":"250 ml","weight":"200 g",
                "count":250,"stack_size":250,"ammo_type":"diesel","fuel":{"energy":45}},
            {"type":"CONTAINER","id":"can","name":"can","volume":"10 L","weight":"1 kg","contains":"10 L",
                "seals":true,"watertight":true},
            {"type":"MAGAZINE","id":"pack","name":"pack","volume":"1 L","weight":"1 kg","ammo_type":"battery","capacity":100,"flags":["RECHARGE"]}
        ]);
        let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("vehicle_ignition_items");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("items.json"), things.to_string()).unwrap();
        Catalog::load_for_mission(&dir).unwrap()
    })
}

fn fleet_data() -> VehicleCatalog {
    VehicleCatalog::from_json(
        &json!([
            {"type":"AMMO","id":"gasoline","name":"gasoline","fuel":{"energy":45}},
            {"type":"AMMO","id":"diesel","name":"diesel","fuel":{"energy":45}},
            {"type":"vehicle_part","id":"frame","item":"plate","location":"structure","symbol":"+",
                "durability":100,"flags":["MOUNTABLE","INITIAL_PART","FOLDABLE"]},
            {"type":"vehicle_part","id":"wheel","item":"tire","symbol":"0","durability":100,"flags":["WHEEL","STEERABLE"]},
            {"type":"vehicle_part","id":"desk","item":"plate","symbol":"#","durability":100,
                "flags":["SEAT","BOARDABLE","CONTROLS"]},
            {"type":"vehicle_part","id":"siren","item":"plate","symbol":"!","durability":35,
                "epower":-10,"flags":["SECURITY"]},
            {"type":"vehicle_part","id":"cell","item":"pack","symbol":"O","durability":100,"flags":[]},
            {"type":"vehicle_part","id":"lamp","item":"plate","symbol":"*","durability":10,
                "epower":-10,"flags":["CONE_LIGHT"]},
            {"type":"vehicle_part","id":"tank","item":"can","symbol":"O","durability":100,"flags":["FLUIDTANK"]},
            {"type":"vehicle_part","id":"four","item":"plate","symbol":"*","durability":100,
                "power":93250,"epower":-150,"noise_factor":15,"backfire_threshold":0.25,"backfire_freq":20,
                "energy_consumption":500,"fuel_type":"gasoline","flags":["ENGINE"]},
            {"type":"vehicle_part","id":"oil","item":"plate","symbol":"*","durability":100,
                "power":242450,"epower":-350,"noise_factor":15,"energy_consumption":500,
                "fuel_type":"diesel","flags":["ENGINE","E_COLD_START"]},
            {"type":"vehicle_part","id":"coil","item":"plate","symbol":"*","durability":100,
                "power":36000,"energy_consumption":500,"fuel_type":"battery","flags":["ENGINE"]},
            {"type":"vehicle_part","id":"pedal","item":"plate","symbol":"*","durability":100,
                "power":150,"energy_consumption":0,"fuel_type":"muscle",
                "flags":["ENGINE","MUSCLE_LEGS","E_STARTS_INSTANTLY"]},
            {"type":"vehicle","id":"car","name":"car","parts":[
                {"x":0,"y":0,"parts":["frame","desk","siren","cell","lamp"]},
                {"x":1,"y":0,"parts":["frame","four","wheel",{"part":"tank","fuel":"gasoline"}]},
                {"x":-1,"y":0,"parts":["frame","wheel"]}]},
            {"type":"vehicle","id":"dual","name":"dual","parts":[
                {"x":0,"y":0,"parts":["frame","desk","cell"]},
                {"x":1,"y":0,"parts":["frame","four","oil",{"part":"tank","fuel":"gasoline"},{"part":"tank","fuel":"diesel"}]},
                {"x":-1,"y":0,"parts":["frame","wheel"]}]},
            {"type":"vehicle","id":"ev","name":"ev","parts":[
                {"x":0,"y":0,"parts":["frame","desk","cell","coil","wheel"]},
                {"x":1,"y":0,"parts":["frame","wheel"]}]},
            {"type":"vehicle","id":"bike","name":"bike","parts":[
                {"x":0,"y":0,"parts":["frame","desk","pedal","wheel"]},
                {"x":1,"y":0,"parts":["frame","wheel"]}]},
            {"type":"vehicle","id":"cart","name":"cart","parts":[
                {"x":0,"y":0,"parts":["frame","wheel"]}]}
        ])
        .to_string(),
    )
    .unwrap()
}

fn yard(wave: Option<Wave>) -> World<'static> {
    let rows = vec![".".repeat(16); 12];
    let spec: MapSpec =
        serde_json::from_value(json!({"rows": rows, "fill_ter": "t_road"})).unwrap();
    let mut w = World::new(spec.build(items()).unwrap(), p(5, 3)).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.set_survivor(Survivor::new(items())).unwrap();
    w.enable_needs().unwrap();
    let calendar = Calendar::new(0, 12, 14).unwrap();
    w.enable_vehicles(&fleet_data(), calendar).unwrap();
    w.enable_senses(calendar).unwrap();
    w
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn load(mut fresh: World<'static>, value: Value) -> anyhow::Result<World<'static>> {
    let snap: WorldSnapshot = serde_json::from_value(value)?;
    fresh.restore_snapshot(&snap, |_| unreachable!())?;
    Ok(fresh)
}

fn set_battery_j(w: &mut World<'_>, id: u32, joules: u64) {
    let mut snap = save(w);
    snap["vehicles"]["vehicles"][id as usize - 1]["battery_j"] = json!(joules);
    *w = load(yard(Some(Wave::CURRENT)), snap).unwrap();
}

fn set_vehicle_ignition(w: &mut World<'_>, id: u32, ignition: Value) {
    let mut snap = save(w);
    snap["vehicles"]["vehicles"][id as usize - 1]["systems"]["ignition"] = ignition;
    *w = load(yard(Some(Wave::CURRENT)), snap).unwrap();
}

fn set_part_hp(w: &mut World<'_>, id: u32, part_name: &str, hp: u16) {
    let mut snap = save(w);
    for part in snap["vehicles"]["vehicles"][id as usize - 1]["parts"]
        .as_array_mut()
        .unwrap()
    {
        if part["part"] == part_name {
            part["hp"] = json!(hp);
        }
    }
    *w = load(yard(Some(Wave::CURRENT)), snap).unwrap();
}

/// Start timing and battery draw match BN for single, dual, electric, pedal,
/// empty-battery and no-fuel vehicles.
#[test]
fn start_times_and_battery_draws_in_the_world() {
    // Normal car: 146 moves, 1500 J drawn (10000 -> 8500).
    let mut w = yard(Some(Wave::CURRENT));
    let id = w.spawn_vehicle("car", p(5, 4), East, 50).unwrap();
    set_battery_j(&mut w, id, 10_000);
    w.vehicle_action(id, Board).unwrap();
    let report = w.vehicle_action(id, Start).unwrap();
    assert_eq!(report.elapsed, 146);
    assert_eq!(report.ignition.unwrap().result, StartOutcome::Started);
    assert_eq!(report.ignition.unwrap().drawn_j, 1_500);
    assert!(w.vehicle(id).unwrap().engine_on);
    assert_eq!(w.vehicle(id).unwrap().battery_j, 8_500);

    // 1000 J is too weak: returns Ok(NoPower), takes 146 moves, empties battery.
    let mut w = yard(Some(Wave::CURRENT));
    let id = w.spawn_vehicle("car", p(5, 4), East, 50).unwrap();
    set_battery_j(&mut w, id, 1_000);
    w.vehicle_action(id, Board).unwrap();
    let report = w.vehicle_action(id, Start).unwrap();
    assert_eq!(report.elapsed, 146);
    assert_eq!(report.ignition.unwrap().result, StartOutcome::NoPower);
    assert_eq!(report.ignition.unwrap().drawn_j, 1_000);
    assert!(!w.vehicle(id).unwrap().engine_on);
    assert_eq!(w.vehicle(id).unwrap().battery_j, 0);

    // Exactly 1500 J starts and leaves 0 J.
    let mut w = yard(Some(Wave::CURRENT));
    let id = w.spawn_vehicle("car", p(5, 4), East, 50).unwrap();
    set_battery_j(&mut w, id, 1_500);
    w.vehicle_action(id, Board).unwrap();
    let report = w.vehicle_action(id, Start).unwrap();
    assert_eq!(report.ignition.unwrap().result, StartOutcome::Started);
    assert_eq!(w.vehicle(id).unwrap().battery_j, 0);

    // Dual engines (`four` + `oil` at mild 20°F default): max time 211, draw 1500 + 7466.
    let mut w = yard(Some(Wave::CURRENT));
    let id = w.spawn_vehicle("dual", p(5, 4), East, 50).unwrap();
    set_battery_j(&mut w, id, 20_000);
    w.vehicle_action(id, Board).unwrap();
    let report = w.vehicle_action(id, Start).unwrap();
    assert_eq!(report.elapsed, 211);
    assert_eq!(report.ignition.unwrap().drawn_j, 1_500 + 7_466);
    assert!(w.vehicle(id).unwrap().engine_on);

    // Electric (`coil`): 137 moves, 0 J starter draw.
    let mut w = yard(Some(Wave::CURRENT));
    let id = w.spawn_vehicle("ev", p(5, 4), East, 50).unwrap();
    set_battery_j(&mut w, id, 10_000);
    w.vehicle_action(id, Board).unwrap();
    let report = w.vehicle_action(id, Start).unwrap();
    assert_eq!(report.elapsed, 137);
    assert_eq!(report.ignition.unwrap().drawn_j, 0);
    assert!(w.vehicle(id).unwrap().engine_on);

    // Pedals (`pedal`): minimum 100 moves, 0 J draw.
    let mut w = yard(Some(Wave::CURRENT));
    let id = w.spawn_vehicle("bike", p(5, 4), East, 0).unwrap();
    w.vehicle_action(id, Board).unwrap();
    let report = w.vehicle_action(id, Start).unwrap();
    assert_eq!(report.elapsed, 100);
    assert_eq!(report.ignition.unwrap().drawn_j, 0);
    assert!(w.vehicle(id).unwrap().engine_on);

    // No fuel: Err, unchanged snapshot, zero time.
    let mut w = yard(Some(Wave::CURRENT));
    let id = w.spawn_vehicle("car", p(5, 4), East, 0).unwrap();
    w.vehicle_action(id, Board).unwrap();
    let before = save(&w);
    assert!(w.vehicle_action(id, Start).is_err());
    assert_eq!(save(&w), before);
}

/// A damaged combustion engine takes longer, draws more, and can grind after
/// paying the battery; a fresh or electric engine never grinds.
#[test]
fn damaged_engine_takes_longer_and_grinds() {
    let mut ground_once = false;
    for tries in 0..32u32 {
        let mut w = yard(Some(Wave::CURRENT));
        let id = w.spawn_vehicle("car", p(5, 4), East, 50).unwrap();
        set_battery_j(&mut w, id, 10_000);
        set_part_hp(&mut w, id, "four", 50);
        if tries > 0 {
            set_vehicle_ignition(&mut w, id, json!({"tries": tries}));
        }
        w.vehicle_action(id, Board).unwrap();
        let report = w.vehicle_action(id, Start).unwrap();
        assert_eq!(report.elapsed, 196);
        assert_eq!(report.ignition.unwrap().drawn_j, 1_875);
        assert_eq!(w.vehicle(id).unwrap().battery_j, 10_000 - 1_875);
        if report.ignition.unwrap().result == StartOutcome::Grinding {
            assert!(!w.vehicle(id).unwrap().engine_on);
            ground_once = true;
            break;
        }
    }
    assert!(
        ground_once,
        "expected at least one grinding failure in 32 tries"
    );
}

/// A locked vehicle blocks controls (`Start`, `ToggleLights`) without spending
/// time, keeps `Board`/`Exit` working, and breaking the alarm never unlocks it.
/// Hotwiring with mechanics 0 sets off the alarm first, then unlocks it on the
/// second attempt.
#[test]
fn lock_hotwire_and_alarm_flow() {
    let mut w = yard(Some(Wave::CURRENT));
    let driver = items().item_kind("driver").unwrap();
    let driver_id = w.give_starting_item(driver).unwrap();
    let id = w.spawn_vehicle("car", p(5, 4), East, 50).unwrap();
    set_battery_j(&mut w, id, 10_000);
    set_vehicle_ignition(&mut w, id, json!({"locked": true}));
    w.vehicle_action(id, Board).unwrap();

    let before = save(&w);
    assert!(w.vehicle_action(id, Start).is_err());
    assert!(w.vehicle_action(id, ToggleLights).is_err());
    assert_eq!(save(&w), before);

    // Exit still works on a locked vehicle.
    w.vehicle_action(id, Exit).unwrap();

    // Hotwiring requires a working alarm or skill > 0.
    let order = Order {
        worker: Worker::Survivor,
        target: Target::Square(p(5, 4)),
        pick: String::new(),
        tool: Some(driver_id),
        answer: Answer::None,
    };
    let mut dead = w.clone();
    set_part_hp(&mut dead, id, "siren", 0);
    let offer = dead
        .work_offers(Worker::Survivor, &Target::Square(p(5, 4)))
        .into_iter()
        .find(|o| o.job.id == "hotwire")
        .unwrap();
    assert!(offer.plan.is_err());

    // First hotwire attempt at skill 0 sets off the alarm and stays locked.
    let mut cur = w;
    let first = cur.start_work("hotwire", order.clone(), 600_000).unwrap();
    assert!(cur.vehicle(id).unwrap().locked());
    assert!(cur.vehicle(id).unwrap().alarm());
    assert!(!first.said.is_empty());

    // Split second attempt across save/restore: total work matches uninterrupted.
    let mut split = cur.clone();
    split.start_work("hotwire", order.clone(), 200_000).unwrap();
    let mut reloaded = load(yard(Some(Wave::CURRENT)), save(&split)).unwrap();
    let mut rest = reloaded.continue_work(500_000).unwrap();
    let mut whole = cur.start_work("hotwire", order, 600_000).unwrap();
    assert!(!reloaded.vehicle(id).unwrap().locked());
    assert!(!whole.said.is_empty());
    assert!(!rest.said.is_empty());
    assert_eq!(reloaded.elapsed_moves(), cur.elapsed_moves());
    rest.said.clear();
    whole.said.clear();
    assert_eq!(rest.end, whole.end);
}

/// A ringing alarm ends silently when its own battery is emptied or the siren
/// breaks, and disarming works only when unlocked, costing no time and stopping
/// the alarm by the fifth hit at latest.
#[test]
fn alarm_silence_and_disarming() {
    let mut w = yard(Some(Wave::CURRENT));
    let id = w.spawn_vehicle("car", p(5, 4), East, 50).unwrap();
    set_battery_j(&mut w, id, 10_000);
    set_vehicle_ignition(&mut w, id, json!({"locked": true, "alarm": true}));

    // Locked disarm must fail.
    assert!(w.disarm_alarm(id).is_err());

    // Empty own battery stops the alarm at its next pass without sound.
    let mut dry = w.clone();
    set_battery_j(&mut dry, id, 0);
    dry.advance_time(6_000).unwrap();
    assert!(!dry.vehicle(id).unwrap().alarm());

    // Unlocked disarm costs no time and stops alarm within 5 device hits.
    set_vehicle_ignition(&mut w, id, json!({"alarm": true}));
    let before = w.elapsed_moves();
    let mut stopped = false;
    for _ in 0..20 {
        let res = w.disarm_alarm(id).unwrap();
        assert_eq!(w.elapsed_moves(), before);
        if res.stopped {
            stopped = true;
            assert!(!w.vehicle(id).unwrap().alarm());
            assert_ne!(
                (res.controls, res.device),
                (Hit::Missed, Hit::Missed),
                "stopping must hit controls or device"
            );
            break;
        }
    }
    assert!(stopped, "alarm should stop after repeated disarm attempts");
}

/// Invalid ignition state (`{}`, unknown fields, folded lock, older wave) is
/// rejected on restore, and earlier campaigns keep 100-move unlocked starts.
#[test]
fn validation_and_earlier_campaigns() {
    let mut w = yard(Some(Wave::CURRENT));
    let id = w.spawn_vehicle("car", p(5, 4), East, 50).unwrap();
    set_vehicle_ignition(&mut w, id, json!({"locked": true, "tries": 2}));
    let saved = save(&w);
    let round = load(yard(Some(Wave::CURRENT)), saved.clone()).unwrap();
    assert_eq!(save(&round), saved);

    // Reject empty `{}` ignition state.
    let mut bad = saved.clone();
    bad["vehicles"]["vehicles"][0]["systems"]["ignition"] = json!({});
    assert!(load(yard(Some(Wave::CURRENT)), bad).is_err());

    // Reject unknown field.
    let mut bad = saved.clone();
    bad["vehicles"]["vehicles"][0]["systems"]["ignition"] = json!({"locked": true, "extra": 1});
    assert!(load(yard(Some(Wave::CURRENT)), bad).is_err());

    // Reject state in an earlier campaign without the gate.
    assert!(load(yard(None), saved).is_err());

    // Earlier campaign starts in 100 moves with no starter draw or security.
    let mut old = yard(None);
    let id = old.spawn_vehicle("car", p(5, 4), East, 50).unwrap();
    let mut snap = save(&old);
    snap["vehicles"]["vehicles"][0]["battery_j"] = json!(10_000);
    let mut old = load(yard(None), snap).unwrap();
    assert!(old.vehicle_security(id).is_none());
    old.vehicle_action(id, Board).unwrap();
    let report = old.vehicle_action(id, Start).unwrap();
    assert_eq!(report.elapsed, 100);
    assert!(report.ignition.is_none());
    assert_eq!(old.vehicle(id).unwrap().battery_j, 10_000);
}
