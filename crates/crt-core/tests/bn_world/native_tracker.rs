//! A reserved job has no target until acceptance. Keep its eligibility
//! separate from the search for a cabin in the imported submaps.
use super::*;

fn offer() -> Files {
    let f = Files::new();
    edit_native(&f, "test.sav", |s| {
        s["player"]["active_missions"] = json!([]);
        s["active_monsters"] = json!([]);
    });
    edit_native(&f, "o.-1.-1", |o| {
        let chat = &mut o["npcs"][0]["chatbin"];
        chat["missions"] = json!([7]);
        chat["mission_selected"] = json!(7);
        o["layers"][10] = json!([["field", 32398], ["cabin_west", 1], ["cabin_north", 1]]);
    });
    f.write(
        "master.gsav",
        json!({"next_mission_id":8,"active_missions":[{
            "uid":7,"type_id":"MISSION_RECRUIT_TRACKER","npc_id":2,"player_id":-1,
            "status":"yet_to_start","deadline":0,"value":70000,"target":([i32::MIN;3]),
            "target_npc_id":-1,"step":0,"follow_up":"MISSION_KILL_HORDE_MASTER"
        }]}),
    );
    f
}

fn chunk(x: i32) -> Value {
    json!({"coordinates":[x,-2,0],"version":30,"terrain":[["t_floor",144]]})
}

/// The player's house is in submap (-1,-1). The cabin's (11,11) lies
/// one submap northwest. A missing quadrant must not create an actor.
#[test]
fn native_tracker_requires_the_actual_spawn_quadrant_and_exact_terrain_type() {
    let f = offer();
    let cabin = |f: &Files| f.load().unwrap().native_tracker_cabin(data(), 42).unwrap();
    assert_eq!(cabin(&f), None);
    fs::write(
        f.0.join("maps/-1.-1.0/-2.-1.0.map"),
        json!([chunk(-4)]).to_string(),
    )
    .unwrap();
    assert_eq!(cabin(&f), Some([-37, -13, 0]));
    let mut rows = map();
    rows.as_array_mut().unwrap().push(chunk(-2));
    f.map(&rows);
    assert_eq!(cabin(&f), Some([-13, -13, 0]));
    for id in [
        "cabin",
        "cabin_east",
        "cabin_south",
        "cabin_north",
        "cabin_west",
        "cabin_2",
        "cabin_basement",
    ] {
        edit_native(&f, "o.-1.-1", |o| {
            o["layers"][10] = json!([["field", 32399], [id, 1]])
        });
        let expected = (!matches!(id, "cabin_2" | "cabin_basement")).then_some([-13, -13, 0]);
        assert_eq!(cabin(&f), expected, "{id}");
    }
}

/// The overmap and master must reserve the same untouched offer. An
/// already assigned target, step, changed value or dimension is read-only.
#[test]
fn native_tracker_offers_retain_their_original_eligibility_checks() {
    let f = offer();
    let save = f.load().unwrap();
    let info = save.mission_info().unwrap();
    assert!(save.includes_native_tracker());
    assert!(info["records"]["7"]["read_only"].is_null());
    let w = start(&save);
    let q = w.npc(1).unwrap().quest.as_ref().unwrap();
    assert_eq!((q.native_uid, q.status), (Some(7), QuestStatus::Offered));
    for (key, value) in [
        ("value", json!(70001)),
        ("target_npc_id", json!(3)),
        ("target", json!([-1, -1, 0])),
        ("step", json!(1)),
        ("dimension_id", json!("elsewhere")),
    ] {
        let invalid = offer();
        edit_native(&invalid, "master.gsav", |m| {
            m["active_missions"][0][key] = value
        });
        let world = invalid.load().unwrap();
        assert!(
            world.mission_info().unwrap()["records"]["7"]["read_only"].is_string(),
            "{key}"
        );
        assert!(start(&world).npc(1).unwrap().quest.is_none(), "{key}");
    }
}

/// A v0.171 source record keeps the original read-only status, even after
/// its cabin becomes playable for new imports. Reject a forged offer.
#[test]
fn native_tracker_legacy_offer_cannot_be_unlocked_by_changing_its_status() {
    let f = offer();
    let mut raw = serde_json::to_value(f.load().unwrap()).unwrap();
    before_evolution(&mut raw);
    raw["missions"]
        .as_object_mut()
        .unwrap()
        .remove("native_carriers")
        .unwrap();
    raw["missions"]
        .as_object_mut()
        .unwrap()
        .remove("native_dogs")
        .unwrap();
    raw["missions"]
        .as_object_mut()
        .unwrap()
        .remove("native_city")
        .unwrap();
    raw["missions"]
        .as_object_mut()
        .unwrap()
        .remove("native_packs")
        .unwrap();
    raw["missions"]
        .as_object_mut()
        .unwrap()
        .remove("native_animals")
        .unwrap();
    raw["missions"]
        .as_object_mut()
        .unwrap()
        .remove("native_horde")
        .unwrap();
    raw["missions"]
        .as_object_mut()
        .unwrap()
        .remove("native_tracker")
        .unwrap();
    let changed: BnSave = serde_json::from_value(raw.clone()).unwrap();
    let mut w = changed.build_nearby(data()).unwrap();
    w.enable_vehicles(data().vehicle_catalog().unwrap(), changed.calendar())
        .unwrap();
    assert!(changed.populate_nearby(&mut w).is_err());
    raw["missions"]["records"]["7"]["read_only"] = json!("unsupported objective");
    let old: BnSave = serde_json::from_value(raw).unwrap();
    assert!(!old.includes_native_tracker());
    assert!(start(&old).npc(1).unwrap().quest.is_none());
}
