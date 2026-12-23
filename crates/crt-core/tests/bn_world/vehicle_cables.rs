//! A BN vehicle cable is a pair of independently saved parts. The two
//! absolute targets need not point to the same square on a long chassis.
use super::*;

fn clip(x: i32, y: i32, pivot_y: i32) -> Value {
    json!({
        "id":"jumper_cable","base":{"typeid":"jumper_cable","charges":3,"active":true},
        "mount_dx":0,"mount_dy":0,"flags":0,
        "target_first_x":x,"target_first_y":y,"target_first_z":0,
        "target_second_x":x,"target_second_y":pivot_y,"target_second_z":0
    })
}

fn input() -> Value {
    let frame =
        |x, y| json!({"id":"frame_vertical","base":{"typeid":"frame"},"mount_dx":x,"mount_dy":y});
    let battery = |x, y, charges| {
        json!({"id":"storage_battery","mount_dx":x,"mount_dy":y,
        "base":{"typeid":"storage_battery","contents":{"items":[{"typeid":"battery","charges":charges}]}}})
    };
    let mut a = clip(-3, -7, -8);
    a["mount_dx"] = json!(3);
    a["mount_dy"] = json!(1);
    let mut b = clip(-6, -7, -7);
    b["mount_dy"] = json!(1);
    json!([{
        "version":30,"coordinates":[-1,-1,0],"terrain":[["t_floor",144]],
        "vehicles":[
            {"type":"none","posx":6,"posy":5,"faceDir":0,"pivot":[3,1,0],"parts":[
                frame(3,1),a,battery(3,1,100)]},
            {"type":"none","posx":9,"posy":4,"faceDir":0,"parts":[
                frame(0,0),frame(0,1),battery(0,0,200),b]}
        ]
    }])
}

fn source(row: Value) -> Files {
    let files = Files::new();
    files.write("test.sav", json!({"turn":43200,"player":{
        "id":1,"name":"Mechanic","abs_pos":[-7,-7,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
        "stamina":8000,"active_missions":[7],"worn":[{"typeid":"backpack"}],
        "inv":[{"typeid":"jumper_cable_heavy","charges":20},{"typeid":"hd_tow_cable","charges":6}]
    }}));
    files.map(&row);
    files
}

fn game(save: &BnSave, cables: bool) -> anyhow::Result<World<'static>> {
    let mut w = save.build_nearby(data())?;
    w.import_bn_save(save)?;
    w.enable_vehicles(data().vehicle_catalog()?, save.calendar())?;
    w.enable_vehicle_assembly()?;
    if cables {
        w.enable_vehicle_cables()?;
    }
    save.populate_nearby(&mut w)?;
    Ok(w)
}

/// The power cable rows of the tab. The tow rows use the other cable item.
fn power(w: &World, id: u32) -> Vec<crt_core::vehicles::CableOption> {
    w.vehicle_cable_options(id)
        .into_iter()
        .filter(|o| !o.tow)
        .collect()
}

fn snapshot(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn resume(save: &BnSave, world: &World) -> World<'static> {
    let bytes = serde_json::to_vec(&world.snapshot().unwrap()).unwrap();
    let mut w = game(save, true).unwrap();
    w.restore_snapshot(&serde_json::from_slice(&bytes).unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(serde_json::to_vec(&w.snapshot().unwrap()).unwrap(), bytes);
    w
}

/// Supply a nonzero pivot and an off-center remote clip. After removing
/// the source, detach and reattach exactly the same item through a reload.
#[test]
fn native_cable_pairs_clips_and_preserves_the_physical_spool() {
    let files = source(input());
    let encoded = serde_json::to_vec(&files.load().unwrap()).unwrap();
    drop(files);
    let save: BnSave = serde_json::from_slice(&encoded).unwrap();
    assert!(save.has_vehicle_cables());
    assert!(game(&save, false).is_err());
    let mut w = game(&save, true).unwrap();
    assert_eq!(
        w.vehicles()
            .map(|v| (v.parts.len(), v.charge()))
            .collect::<Vec<_>>(),
        [(2, 100), (3, 200)]
    );
    assert_eq!(w.vehicle_cables().len(), 1);
    let link = &w.vehicle_cables()[0];
    assert_eq!(
        (link.a, link.mount_a, link.b, link.mount_b, link.reach),
        (1, [0, 0], 2, [0, 1], 3)
    );
    let id = link.item;
    assert_eq!(w.item_id(w.cargo_item(id).unwrap().kind), "jumper_cable");
    assert!(w.instance(id).is_none());
    assert!(w.vehicle_cable_options(2).is_empty());
    let actions = power(&w, 1);
    assert_eq!(actions.len(), 1);
    // The tow cable of the pack is offered beside them.
    assert!(w.vehicle_cable_options(1).iter().any(|o| o.tow));
    let choice = actions[0].clone();
    assert_eq!(
        (choice.item, choice.disconnect, choice.distance),
        (id, true, 3)
    );
    let report = w.vehicle_cable_action(1, choice.clone()).unwrap();
    assert_eq!((report.elapsed, report.produced), (500, vec![id]));
    assert!(w.vehicle_cables().is_empty() && w.cargo_item(id).is_none());
    assert_eq!(w.instance(id).unwrap().position, None);
    assert_eq!(w.tool_charges(id), Some(3));
    let mut w = resume(&save, &w);
    let before = snapshot(&w);
    assert!(w.vehicle_cable_action(1, choice).is_err());
    let options = power(&w, 1);
    assert_eq!(options.len(), 2);
    assert!(options
        .iter()
        .any(|o| o.cable == "jumper_cable_heavy" && o.reach == 20));
    let attach = options.into_iter().find(|o| o.item == id).unwrap();
    let mut forged = attach.clone();
    forged.reach += 1;
    assert!(w.vehicle_cable_action(1, forged).is_err());
    assert_eq!(snapshot(&w), before);
    assert_eq!(w.vehicle_cable_action(1, attach).unwrap().elapsed, 30);
    assert_eq!(resume(&save, &w).vehicle_cables()[0].item, id);
}

/// Check normalized source and live snapshot independently. A wrong
/// endpoint or orphaned item must not change a fresh world's state.
#[test]
fn native_cable_rejects_orphans_and_tampered_mounts() {
    let files = source(input());
    let save = files.load().unwrap();
    let mut source = serde_json::to_value(&save).unwrap();
    source["nearby"]["fleet"][0]["cables"][0]["other"] = json!(0);
    assert!(serde_json::from_value::<BnSave>(source)
        .unwrap()
        .validate()
        .is_err());
    let initial = game(&save, true).unwrap();
    let before = snapshot(&initial);
    for (pointer, value) in [
        ("/vehicles/cables/links/0/a", json!(2)),
        ("/vehicles/cables/links/0/b", json!(99)),
        ("/vehicles/cables/links/0/mount_a", json!([0, 8])),
        ("/vehicles/cables/links/0/reach", json!(20)),
        ("/vehicles/cables/links/0/item", json!(0)),
        ("/vehicles/cables/links/0/cable", json!("hd_tow_cable")),
        ("/vehicles/cables/links", json!([])),
        ("/vehicles/cables/rules", json!(0)),
    ] {
        let mut changed = before.clone();
        *changed.pointer_mut(pointer).unwrap() = value;
        let mut copy = initial.clone();
        assert!(
            copy.restore_snapshot(
                &serde_json::from_value(changed).unwrap(),
                |_| unreachable!()
            )
            .is_err(),
            "{pointer}"
        );
        assert_eq!(snapshot(&copy), before);
    }
    let mut row = input();
    row[0]["vehicles"][0]["parts"][1]["target_second_y"] = json!(-7);
    files.map(&row);
    assert!(files.load().is_err());
}

/// Vehicles hold no conjured item, and a spool is cargo between two of them.
/// Mark both ends of a working connection as conjured. The import must go on
/// without the cable and say why, instead of refusing the world.
#[test]
fn native_cable_from_a_spell_is_left_out() {
    let mut row = input();
    for (car, part) in [(0, 1), (1, 3)] {
        let base = &mut row[0]["vehicles"][car]["parts"][part]["base"];
        assert_eq!(base["typeid"], "jumper_cable");
        base["item_tags"] = json!(["ETHEREAL_ITEM"]);
    }
    let save = source(row).load().unwrap();
    assert!(!save.has_vehicle_cables());
    assert!(save
        .warnings()
        .contains("Conjured items in vehicles and with residents were omitted."));
    let world = game(&save, true).unwrap();
    assert!(world.vehicle_cables().is_empty());
    assert_eq!(world.vehicles().count(), 2);
}

/// Vehicle::shed_loose_parts can leave an active ground item whose
/// remaining end still names a vehicle. Ensure it cannot power anything.
#[test]
fn native_cable_loose_and_one_sided_connections_are_not_power_sources() {
    let mut row = input();
    row[0]["vehicles"][1]["parts"].as_array_mut().unwrap().pop();
    row[0]["items"] = json!([5,6,[{"typeid":"jumper_cable","active":true,"charges":2,
        "item_vars":{"p2":"5","source_p2":"[-3,-7,0]"}}]]);
    let save = source(row).load().unwrap();
    assert!(!save.has_vehicle_cables());
    assert!(save
        .warnings()
        .iter()
        .any(|s| s.contains("unmatched BN power cable")));
    assert!(save
        .warnings()
        .iter()
        .any(|s| s.contains("Loose active cables")));
    let world = game(&save, true).unwrap();
    assert!(world.vehicle_cables().is_empty());
    let spools = world
        .instances()
        .filter(|it| world.item_id(it.kind) == "jumper_cable")
        .collect::<Vec<_>>();
    assert_eq!(spools.len(), 1);
    assert_eq!(spools[0].position, Some(Point { x: 65, y: 66 }));
    assert_eq!(world.tool_charges(spools[0].id), Some(2));
    assert!(power(&world, 1)
        .iter()
        .all(|opt| opt.cable == "jumper_cable_heavy"));
    resume(&save, &world);
}

/// A farther chassis can be reached by the longer inherited item. Legacy
/// saves omit cable rules entirely and cannot silently acquire them.
#[test]
fn native_cable_range_and_rules_gate_use_the_selected_spool() {
    let mut row = input();
    for (car, part) in [(0, 1), (1, 3)] {
        row[0]["vehicles"][car]["parts"]
            .as_array_mut()
            .unwrap()
            .remove(part);
    }
    row[0]["vehicles"][1]["posx"] = json!(11);
    let files = source(row);
    edit_native(&files, "test.sav", |s| {
        s["player"]["inv"]
            .as_array_mut()
            .unwrap()
            .push(json!({"typeid":"jumper_cable","charges":3}))
    });
    let save = files.load().unwrap();
    let mut old = game(&save, false).unwrap();
    let mut new = game(&save, true).unwrap();
    assert!(snapshot(&old)["vehicles"].get("cables").is_none());
    assert!(old.vehicle_cable_options(1).is_empty());
    assert!(new
        .restore_snapshot(&old.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    assert!(old
        .restore_snapshot(&new.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    let mut options = power(&new, 1);
    assert_eq!(options.len(), 1);
    let choice = options.pop().unwrap();
    assert_eq!(
        (choice.cable.as_str(), choice.distance, choice.reach),
        ("jumper_cable_heavy", 5, 20)
    );
    new.vehicle_cable_action(1, choice).unwrap();
    assert_eq!(resume(&save, &new).vehicle_cables()[0].reach, 20);
}

/// Both mounts fit the same cable, and both batteries have room for one
/// more joule. The original checkpoint must keep the actual clip and cell.
#[test]
fn native_cable_initial_power_and_clip_match_the_source() {
    let save = source(input()).load().unwrap();
    let initial = game(&save, true).unwrap();
    let before = snapshot(&initial);
    for (pointer, value) in [
        ("/vehicles/cables/links/0/mount_b", json!([0, 0])),
        ("/vehicles/vehicles/0/battery_j", json!(100_001)),
    ] {
        let mut changed = before.clone();
        *changed.pointer_mut(pointer).unwrap() = value;
        let mut copy = initial.clone();
        let result = copy.restore_snapshot(
            &serde_json::from_value(changed).unwrap(),
            |_| unreachable!(),
        );
        assert!(result.is_err(), "accepted {pointer}");
        assert_eq!(snapshot(&copy), before);
    }
}

/// BN saves the hook part of each tied vehicle, and CRT imports it without
/// its line. A healthy hook keeps the vehicle out of the tow rows, and a
/// broken one gives its mount to the new hook. Both games must still load.
#[test]
fn an_imported_tow_hook_does_not_spoil_the_save() {
    for damaged in [0, 4000] {
        let mut row = input();
        for car in [0, 1] {
            let parts = row[0]["vehicles"][car]["parts"].as_array_mut().unwrap();
            let mounts: std::collections::BTreeSet<_> = parts
                .iter()
                .map(|p| (p["mount_dx"].as_i64(), p["mount_dy"].as_i64()))
                .collect();
            for (x, y) in mounts {
                parts.push(json!({"id":"hd_tow_cable","mount_dx":x,"mount_dy":y,
                    "base":{"typeid":"hd_tow_cable","damaged":damaged}}));
            }
        }
        let save = source(row).load().unwrap();
        let mut w = game(&save, true).unwrap();
        let tow = w.vehicle_cable_options(1).into_iter().find(|o| o.tow);
        if damaged == 0 {
            assert!(tow.is_none(), "{tow:?}");
        } else {
            w.vehicle_cable_action(1, tow.unwrap()).unwrap();
            assert_eq!(w.vehicle_tows().len(), 1);
            resume(&save, &w);
        }
    }
}
