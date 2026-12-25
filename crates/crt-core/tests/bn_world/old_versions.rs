use super::*;

/// The same world in the layout that BN `version` wrote. The files are made by
/// hand: BN cannot write an old version any more. `own` is the submap version.
/// Every change here undoes one conversion of the importer.
fn world(version: u8, own: u8) -> Files {
    let files = Files::new();
    // Before version 26 a turn had 6 seconds, before 27 so had item times.
    let turns = |n: i64| if version < 26 { n / 6 } else { n };
    let times = |n: i64, at: u8| if at < 27 { n / 6 } else { n };
    let meat = |at: u8| {
        json!({"typeid":"meat","bday":times(1200, at),"rot":times(600, at),
            "last_rot_check":times(3000, at)})
    };
    let write = |file: &str, row: Value| {
        fs::write(files.0.join(file), format!("# version {version}\n{row}")).unwrap();
    };
    let old = version < 29;
    let mut player = json!({"id":1,"name":"Explorer","str_max":8,"dex_max":8,"int_max":8,
        "per_max":8,"stamina":8000,"active_missions":[7],
        // BN 0.C names the mission by its place in the list.
        "active_mission": if version <= 23 { 0 } else { 7 },
        "inv":[meat(version)]});
    let mut zombie = json!({"typeid":"mon_zombie","hp":41});
    let pools = |hp: &mut Value| {
        if old {
            // head, torso, arm_l, arm_r, leg_l, leg_r
            hp["hp_cur"] = json!([80, 43, 70, 70, 75, 75]);
            hp["hp_max"] = json!([87, 87, 87, 87, 87, 87]);
        } else {
            hp["body"] = json!({"head":{"hp_cur":80,"hp_max":87},"torso":{"hp_cur":43,"hp_max":87},
                "arm_l":{"hp_cur":70,"hp_max":87},"arm_r":{"hp_cur":70,"hp_max":87},
                "leg_l":{"hp_cur":75,"hp_max":87},"leg_r":{"hp_cur":75,"hp_max":87}});
        }
    };
    pools(&mut player);
    if old {
        // The loaded area starts at (-72, -72). Positions count from there.
        player["posx"] = json!(65);
        player["posy"] = json!(65);
        zombie["posx"] = json!(62);
        zombie["posy"] = json!(62);
        zombie["posz"] = json!(0);
    } else {
        player["abs_pos"] = json!([-7, -7, 0]);
        zombie["pos_abs"] = json!([-10, -10, 0]);
    }
    write(
        "test.sav",
        json!({"turn":turns(6000),"calendar_start":turns(600),"levx":354,"levy":354,"levz":0,
            "om_x":-1,"om_y":-1,"player":player,"active_monsters":[zombie]}),
    );
    let mut mission = json!({"uid":7,"type_id":"MISSION_GET_ANTIBIOTICS","npc_id":2,
        "status":"in_progress","deadline":92300});
    if version > 23 {
        mission["player_id"] = json!(1);
    }
    write("master.gsav", json!({"active_missions":[mission]}));
    let mut npc = json!({"name":"Neighbor","id":2,"my_fac":"no_faction","myclass":"NC_SCAVENGER",
        "attitude":1,"str_max":9,"inv":[{"typeid":"hammer"}, meat(version)],
        "chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR","missions_assigned":[7],
            "mission_selected": if version <= 23 { 0 } else { 7 }}});
    pools(&mut npc);
    if old {
        npc["posx"] = json!(64);
        npc["posy"] = json!(65);
        npc["omz"] = json!(0);
        npc["submap_coords"] = json!([-1, -1]);
    } else {
        npc["abs_pos"] = json!([-8, -7, 0]);
    }
    write(
        "o.-1.-1",
        json!({"layers":vec![json!([["field",32399],["house_01",1]]);21],"npcs":[npc]}),
    );
    let mut input = map();
    input[0]["version"] = json!(own);
    // BN moves a lying item of an old submap even in a newer save.
    input[0]["items"] = json!([2, 2, [meat(version.min(own))]]);
    // Before version 25 no wheel was steerable.
    let front = if version < 25 {
        "wheel"
    } else {
        "wheel_steerable"
    };
    input[0]["vehicles"][0]["parts"] = json!([
        {"id":"xlframe_vertical_2","base":{"typeid":"xlframe"},"mount_dx":0,"mount_dy":0},
        {"id":"wheel","base":{"typeid":"wheel"},"mount_dx":0,"mount_dy":0},
        {"id":front,"base":{"typeid":"wheel"},"mount_dx":1,"mount_dy":0}]);
    // Before version 29 speeds were in hundredths of a mile per hour.
    input[0]["vehicles"][0]["cruise_velocity"] = json!(if old { 1000 } else { 447 });
    files.map(&input);
    files
}

fn import(files: &Files) -> Value {
    let save = files.load().unwrap();
    let mut state = serde_json::to_value(save).unwrap();
    state.as_object_mut().unwrap().remove("version");
    state
}

/// Each version on both sides of every BN conversion branch gives the same
/// import as the current layout of the same world.
#[test]
fn every_accepted_version_imports_as_the_current_one() {
    let current = import(&world(30, 30));
    // The records that the conversions touch are in the import.
    let text = current.to_string();
    for record in [
        r#""cruise_velocity":447"#,
        r#""wheel_steerable""#,
        r#""rot_seconds":600"#,
        r#""active_mission":7"#,
        r#""mission_selected":7"#,
    ] {
        assert!(text.contains(record), "{record}");
    }
    for version in [11, 20, 21, 23, 24, 25, 26, 27, 28, 29] {
        let old = import(&world(version, version));
        assert_eq!(old, current, "version {version}");
    }
}

/// BN keeps the old version of a submap that it did not write again. Only its
/// lying items change then.
#[test]
fn an_old_submap_of_a_current_save_keeps_its_other_records() {
    assert_eq!(import(&world(30, 26)), import(&world(30, 30)));
}

/// An import of the oldest version plays, and its own save restores without
/// the BN files.
#[test]
fn an_oldest_version_world_plays_and_resumes() {
    let files = world(11, 11);
    let stored = serde_json::to_vec(&files.load().unwrap()).unwrap();
    drop(files);
    let save: BnSave = serde_json::from_slice(&stored).unwrap();
    save.validate().unwrap();
    assert_eq!(save.version(), 11);
    let mut w = start(&save);
    assert_eq!(w.player(), Point { x: 65, y: 65 });
    assert_eq!(w.monsters()[0].hp, 41);
    assert_eq!(w.npc(1).unwrap().hp, 43);
    assert_eq!(w.apply(crt_core::Action::Wait), crt_core::Outcome::Waited);
    let mut restored = start(&save);
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(restored.vehicle(1), w.vehicle(1));
}

/// The refusal names the version, for each kind of record.
#[test]
fn versions_outside_the_range_are_refused_by_number() {
    let refusal = |files: &Files| format!("{:#}", files.load().unwrap_err());
    for version in [0, 10, 31] {
        let text = refusal(&world(version, 30));
        assert!(text.contains("CRT reads 11 to 30"), "{text}");
    }
    let files = world(30, 30);
    for (file, kind) in [("test.sav", "save"), ("master.gsav", "world")] {
        let good = fs::read_to_string(files.0.join(file)).unwrap();
        let bad = good.replacen("# version 30", "# version 10", 1);
        fs::write(files.0.join(file), bad).unwrap();
        let text = refusal(&files);
        let wanted = format!("unsupported BN {kind} version 10");
        assert!(text.contains(&wanted), "{text}");
        fs::write(files.0.join(file), good).unwrap();
    }
    let text = refusal(&world(30, 10));
    assert!(text.contains("unsupported BN submap version 10"), "{text}");
    let text = BnSave::parse("# version 10\n{}", data()).unwrap_err();
    assert!(format!("{text:#}").contains("unsupported BN save version 10"));
    let text = BnSave::parse("# version 300\n{}", data()).unwrap_err();
    assert!(format!("{text:#}").contains("unsupported BN save version 300"));
}
