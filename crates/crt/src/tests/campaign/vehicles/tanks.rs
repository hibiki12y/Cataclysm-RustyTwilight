//! The storage tank, hose and destination are actual BN items. The
//! checkpoint helper removes the source world before any menu is opened.
use super::*;
use crate::mission::CampaignRules::{TankLiquids, VehicleCables};

fn parked(rules: CampaignRules, liquid: Value, items: Value) -> Session<'static> {
    let mut base = json!({"typeid":"jerrycan"});
    if !liquid.is_null() {
        base["contents"] = json!({"items":[liquid]});
    }
    let vehicle = json!({"type":"none","name":"Dawn","posx":5,"posy":4,"faceDir":0,
    "parts":[
        {"id":"frame_vertical","mount_dx":0,"mount_dy":0,"base":{"typeid":"frame"}},
        {"id":"tank_small","mount_dx":0,"mount_dy":0,"base":base}
    ]});
    parked_vehicles(rules, 7_905_600, items, json!([vehicle]))
}

fn kit() -> Value {
    json!([{"typeid":"hose"},{"typeid":"bottle_plastic"}])
}

/// Draw one portion through the hose, reload, then pour it back. The
/// quantity prompt and the vessel id must survive every save boundary.
#[test]
fn vehicle_tanks_ui_moves_one_portion_in_both_directions() {
    let mut run = parked(
        TankLiquids,
        json!({"typeid":"water_clean","charges":12}),
        kit(),
    );
    let mut replay = Session::new(run.mission.clone());
    run.key('$').unwrap();
    panel(&run, &[("- 탱크", "- tanks"), ("F 주유", "F refuel")]);
    assert!(Language::En
        .actions(&run)
        .1
        .contains(&('-', "Liquid tanks")));
    run.replay("-1*").unwrap();
    assert!(run.key('.').is_err());
    run.key('1').unwrap();
    let mut run = resume(&run);
    let menu = run.vehicle_info();
    assert_eq!(menu["amount"], 1);
    assert_eq!(menu["rows"], 1);
    let choice = &menu["tank_options"][0];
    assert_eq!(choice["part"], 1);
    assert_eq!(choice["liquid"], "water_clean");
    assert_eq!(choice["drain"], true);
    assert_eq!(choice["available"], 2);
    let item = choice["item"].as_u64().unwrap();
    assert_eq!(run.mission.world.elapsed_moves(), 0);
    panel(
        &run,
        &[
            ("꺼내기 #2", "Drain #2"),
            ("water_clean ×12", "water_clean ×12"),
            ("* 수량 1", "* amount 1"),
            ("bottle_plastic", "bottle_plastic"),
        ],
    );
    run.key('.').unwrap();
    let mut run = resume(&run);
    assert_eq!(run.commands(), "$-1*1.");
    let world = &run.mission.world;
    assert_eq!(world.contents(item).unwrap().charges, 1);
    assert_eq!(world.vehicle(1).unwrap().parts[1].charges, 11);
    let report = &crate::report(&run.mission)["vehicle_report"];
    assert_eq!(report["transferred"], 1);
    assert_eq!(report["tank"], json!({"part":1,"item":item,"drain":true}));
    panel(&run, &[("탱크에서 꺼냄 #2", "Drained tank #2")]);
    run.replay("$-").unwrap();
    let row = run.vehicle_info()["tank_options"]
        .as_array()
        .unwrap()
        .iter()
        .position(|v| v["item"] == item && v["drain"] == false)
        .unwrap();
    run.replay(&(row + 1).to_string()).unwrap();
    let mut run = resume(&run);
    panel(&run, &[("채우기 #2", "Fill #2")]);
    run.key('.').unwrap();
    let run = resume(&run);
    let world = &run.mission.world;
    assert!(world.instance(item).is_some());
    assert!(world.contents(item).is_none());
    assert_eq!(world.vehicle(1).unwrap().parts[1].charges, 12);
    panel(&run, &[("탱크에 채움 #2", "Filled tank #2")]);
    replay.replay(run.commands()).unwrap();
    assert_eq!(crate::report(&run.mission), crate::report(&replay.mission));
    let mut wrong = run;
    let report = wrong
        .mission
        .campaign
        .as_mut()
        .unwrap()
        .vehicle_report
        .as_mut()
        .unwrap();
    report.transferred = 3;
    let (data, maps) = checkout();
    let bytes = checkpoint::encode(data, &wrong).unwrap();
    assert!(checkpoint::decode_with_maps(&bytes, data, maps).is_err());
}

/// A stored milk age and a water contamination value have distinct
/// meanings. Read both from native tanks at the original BN clock.
#[test]
fn vehicle_tanks_ui_shows_the_stored_clock_and_contamination() {
    for (liquid, poison, age) in [("milk", 0, 90), ("water", 3, 0)] {
        let mut run = parked(
            TankLiquids,
            json!({"typeid":liquid, "charges":12,
            "rot":age, "last_rot_check":7_905_600, "poison":poison}),
            kit(),
        );
        run.replay("$-").unwrap();
        let run = resume(&run);
        let menu = run.vehicle_info();
        let tank = &menu["tanks"][0];
        assert_eq!(tank["part"], 1);
        assert_eq!(tank["fuel"], liquid);
        assert_eq!(tank["liquid"]["poison"], poison);
        assert_eq!(tank["liquid"]["rot_seconds"], age);
        assert_eq!(tank["liquid"]["last_rot_check"], 7_905_600);
        let temp = format!(
            "{}°C",
            tank["temperature"]["temperature_c"].as_i64().unwrap()
        );
        panel(
            &run,
            &[
                (liquid, liquid),
                (&temp, &temp),
                (&format!("독성 {poison}"), &format!("Poison {poison}")),
                (&format!("부패 {age}s"), &format!("Rot {age}s")),
                ("점검 7905600s", "Checked 7905600s"),
            ],
        );
    }
    // Non-food sewage has no food clock. Its poison must be visible
    // even when the player has no vessel or hose for the transfer.
    let mut run = parked(
        TankLiquids,
        json!({"typeid":"water_sewage","charges":12,"poison":7}),
        json!([]),
    );
    run.replay("$-").unwrap();
    let run = resume(&run);
    assert_eq!(run.vehicle_info()["rows"], 0);
    panel(
        &run,
        &[
            ("독성 7", "Poison 7"),
            ("water_sewage ×12", "water_sewage ×12"),
        ],
    );
}

/// Drain all the water, then reopen the tank menu after a reload.
/// Its empty tank must not hide the poison in the selected bottle.
#[test]
fn vehicle_tanks_ui_shows_poison_on_the_selected_vessel() {
    let mut run = parked(
        TankLiquids,
        json!({"typeid":"water","charges":2,"poison":4}),
        kit(),
    );
    run.replay("$-1.").unwrap();
    let mut run = resume(&run);
    run.replay("$-").unwrap();
    panel(
        &run,
        &[
            ("탱크 #2  비어 있음", "Tank #2  empty"),
            ("채우기 #2", "Fill #2"),
            ("독성 4  bottle_plastic ×2", "Poison 4  bottle_plastic ×2"),
        ],
    );
}

/// Without a hose the tank can still be filled. A missing drain row,
/// oversized amount and a forged legacy tab must not spend any turns.
#[test]
fn vehicle_tanks_ui_requires_a_hose_only_when_draining() {
    let full = json!({"typeid":"water_clean","charges":12});
    let mut run = parked(
        TankLiquids,
        full.clone(),
        json!([{"typeid":"bottle_plastic"}]),
    );
    run.replay("$-").unwrap();
    let mut run = resume(&run);
    assert_eq!(run.vehicle_info()["rows"], 0);
    assert!(run.key('*').is_err());
    assert!(run.key('.').is_err());
    check_empty_transfer(&run);
    panel(
        &run,
        &[("호스", "hose"), ("water_clean ×12", "water_clean ×12")],
    );
    assert_eq!(run.mission.world.elapsed_moves(), 0);
    let mut run = parked(
        TankLiquids,
        Value::Null,
        json!([{"typeid":"bottle_plastic",
        "contents":{"items":[{"typeid":"water_clean","charges":2}]}}]),
    );
    run.replay("$-1*6553").unwrap();
    assert!(run.key('6').is_err());
    assert_eq!(run.vehicle.amount, Some(6553));
    run.replay("-1.").unwrap();
    let run = resume(&run);
    assert_eq!(run.mission.world.vehicle(1).unwrap().parts[1].charges, 2);
    let mut old = parked(VehicleCables, full, kit());
    old.key('$').unwrap();
    assert!(old.key('-').is_err());
    old.vehicle.input = VehicleInput::Tanks;
    let (data, maps) = checkout();
    let bytes = checkpoint::encode(data, &old).unwrap();
    assert!(checkpoint::decode_with_maps(&bytes, data, maps).is_err());
}

/// Empty the tank, then return the entire bottle. Both empty endpoints
/// must reload, but a hose or a frame cannot replace a vessel or tank.
#[test]
fn vehicle_tanks_ui_checks_both_ends_of_the_saved_transfer() {
    let mut run = parked(
        TankLiquids,
        json!({"typeid":"water_clean","charges":2}),
        kit(),
    );
    run.replay("$-1.").unwrap();
    let mut run = resume(&run);
    assert_eq!(run.mission.world.vehicle(1).unwrap().parts[1].charges, 0);
    run.replay("$-1.").unwrap();
    let mut run = resume(&run);
    let world = &run.mission.world;
    let hose = world
        .instances()
        .find(|it| world.item_id(it.kind) == "hose")
        .unwrap()
        .id;
    let original = *run.mission.vehicle_report().unwrap();
    assert_eq!(original.transferred, 2);
    assert!(world.contents(original.tank.unwrap().item).is_none());
    let (data, maps) = checkout();
    let mut invalid = |report| {
        run.mission.campaign.as_mut().unwrap().vehicle_report = Some(report);
        let bytes = checkpoint::encode(data, &run).unwrap();
        assert!(checkpoint::decode_with_maps(&bytes, data, maps).is_err());
    };
    let mut wrong = original;
    wrong.tank.as_mut().unwrap().item = hose;
    invalid(wrong);
    let mut wrong = original;
    wrong.tank.as_mut().unwrap().part = 0;
    invalid(wrong);
}

/// Use the tank's own switch before and after loading. It must not
/// become cargo space or turn off the fridge on the next frame.
#[test]
fn vehicle_tanks_ui_switches_a_tank_and_preserves_the_cargo_fridge() {
    let vehicle = json!({"type":"none","name":"Dawn","posx":5,"posy":4,"faceDir":0,
    "parts":[
        {"id":"frame_vertical","mount_dx":0,"mount_dy":0,"base":{"typeid":"frame"}},
        {"id":"fridgetank","mount_dx":0,"mount_dy":0,"enabled":true,"base":{"typeid":"fridgetank",
            "contents":{"items":[{"typeid":"milk","charges":12,"rot":90,"last_rot_check":7_905_600}]}}},
        {"id":"storage_battery","mount_dx":0,"mount_dy":0,
          "base":{"typeid":"storage_battery","contents":{"items":[{"typeid":"battery","charges":100}]}}},
        {"id":"frame_vertical","mount_dx":1,"mount_dy":0,"base":{"typeid":"frame"}},
        {"id":"minifridge","mount_dx":1,"mount_dy":0,"enabled":true,"base":{"typeid":"minifridge"}}
    ]});
    let mut run = parked_vehicles(TankLiquids, 7_905_600, json!([]), json!([vehicle]));
    run.key('$').unwrap();
    panel(
        &run,
        &[("J 냉장·냉동", "J coolers"), ("60/60 W", "60/60 W")],
    );
    assert!(Language::En.actions(&run).1.contains(&('j', "Coolers")));
    run.replay("j1").unwrap();
    let mut run = resume(&run);
    let menu = run.vehicle_info();
    assert_eq!(menu["rows"], 2);
    assert_eq!(menu["cooler"], 1);
    assert_eq!(menu["coolers"][0]["name"], "fridgetank");
    assert_eq!(menu["coolers"][1]["part"], 4);
    assert_eq!(menu["holds"].as_array().unwrap().len(), 1);
    assert_eq!(menu["holds"][0]["part"], 4);
    panel(
        &run,
        &[
            ("fridgetank", "fridgetank"),
            ("minifridge", "minifridge"),
            ("> 1   #2 켬", "> 1   #2 on"),
        ],
    );
    run.key('.').unwrap();
    let mut run = resume(&run);
    assert_eq!(run.mission.vehicle_report().unwrap().cooler, Some(1));
    let vehicle = run.mission.world.vehicle(1).unwrap();
    assert_eq!(vehicle.cooling_parts, [4].into());
    assert_eq!(vehicle.parts[1].charges, 12);
    run.key('$').unwrap();
    panel(&run, &[("일부 켬", "partial"), ("30/60 W", "30/60 W")]);
    run.replay("j1.").unwrap();
    let mut run = resume(&run);
    assert_eq!(
        run.mission.world.vehicle(1).unwrap().cooling_parts,
        [1, 4].into()
    );
    run.mission
        .campaign
        .as_mut()
        .unwrap()
        .vehicle_report
        .as_mut()
        .unwrap()
        .cooler = Some(2);
    let (data, maps) = checkout();
    let bytes = checkpoint::encode(data, &run).unwrap();
    assert!(checkpoint::decode_with_maps(&bytes, data, maps).is_err());
}
