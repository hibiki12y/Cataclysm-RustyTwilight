//! The normalized world must own its clock, even after the native files
//! are removed. Active, archived and queued actors share the same schema.
use super::*;

fn options(f: &Files, rows: Value) {
    fs::write(f.0.join("worldoptions.json"), rows.to_string()).unwrap();
}

fn normalized(raw: &Value) -> anyhow::Result<BnSave> {
    let save: BnSave = serde_json::from_value(raw.clone())?;
    save.validate()?;
    Ok(save)
}

/// Import BN's signed day shift and literal strings, then remove the
/// source files. A disabled archived actor can still have a prior deadline.
#[test]
fn native_evolution_preserves_each_clock_and_original_deadline() {
    let f = Files::new();
    edit_native(&f, "test.sav", |s| {
        s["calendar_start"] = json!(37);
        let m = &mut s["active_monsters"][0];
        m["upgrades"] = json!(true);
        m["upgrade_time"] = json!(38);
        m["last_updated"] = json!(119);
    });
    edit_native(&f, "master.gsav", |s| {
        s["evolution_day_offset"] = json!(-77)
    });
    edit_native(&f, "o.-1.-1", |o| {
        o["monster_map"] = json!([[359,359,0],{"typeid":"mon_zombie","pos_abs":[-11,-10,0],
            "hp":22,"upgrades":false,"upgrade_time":287,"last_updated":-1}]);
    });
    let mut m = map();
    m[0]["spawns"] = json!([["mon_zombie", 1, 8, 8, -1, -1, false, "NONE"]]);
    f.map(&m);
    options(
        &f,
        json!([
            {"name":"MONSTER_UPGRADE_FACTOR","value":"0.17"},
            {"name":"EVOLVE_MAX_ITERS","value":"200"},
            {"name":"ALWAYS_EVOLVE","value":"true"},
            {"name":"ANIMAL_LIFE_CYCLE_SCALING","value":"125%"},
            {"name":"SEASON_LENGTH","value":"91"},
            {"name":"OTHER_WORLD_OPTION","value":"unrelated"}
        ]),
    );
    let save = f.load().unwrap();
    drop(f);
    assert!(save.includes_native_evolution());
    let raw = serde_json::to_value(save).unwrap();
    let clock = &raw["missions"]["evolution"];
    assert_eq!(
        clock,
        &json!({"turn":123,"calendar_start":37,"day_offset":-77,
        "factor":17,"max_iters":200,"always_evolve":true,"animal_scaling":125,"season_days":91})
    );
    let actors = raw["nearby"]["actors"]["states"].as_array().unwrap();
    assert_eq!(actors.len(), 3);
    assert_eq!(
        actors[0]["evolution"],
        json!({"upgrades":true,"upgrade_time":38,"last_updated":119})
    );
    assert_eq!(actors[1]["archived"], true);
    assert_eq!(
        actors[1]["evolution"],
        json!({"upgrades":false,"upgrade_time":287,"last_updated":-1})
    );
    // A delayed spawn rolls its first deadline at materialization.
    let queued = &actors[2]["evolution"];
    assert_eq!(queued["last_updated"], 123);
    assert_eq!(queued["upgrades"], true);
    assert!(queued["upgrade_time"].as_i64().unwrap() >= 1);
    let copy = normalized(&raw).unwrap();
    assert_eq!(start(&copy).monsters().len(), 3);
    assert_eq!(serde_json::to_value(copy).unwrap(), raw);
}

/// The missing file uses the BN default. A literal zero must disable
/// evolution, and an immediate day-zero deadline must not be rerolled.
#[test]
fn native_evolution_zero_and_missing_values_are_distinct() {
    let f = Files::new();
    let raw = serde_json::to_value(f.load().unwrap()).unwrap();
    assert_eq!(
        raw["missions"]["evolution"],
        json!({"turn":123,"calendar_start":0,
        "day_offset":0,"factor":200,"max_iters":5,"always_evolve":false,"animal_scaling":0,"season_days":30})
    );
    let state = &raw["nearby"]["actors"]["states"][0];
    assert_eq!(
        state["evolution"],
        json!({"upgrades":true,"upgrade_time":-1,"last_updated":123})
    );
    options(
        &f,
        json!([{"name":"MONSTER_UPGRADE_FACTOR","value":"0.00"}]),
    );
    edit_native(&f, "test.sav", |s| {
        s["active_monsters"][0]["upgrade_time"] = json!(0)
    });
    edit_native(&f, "master.gsav", |s| {
        s["evolution_day_offset"] = json!(9999)
    });
    let raw = serde_json::to_value(f.load().unwrap()).unwrap();
    assert_eq!(raw["missions"]["evolution"]["factor"], 0);
    assert_eq!(raw["missions"]["evolution"]["day_offset"], 3650);
    assert_eq!(
        raw["nearby"]["actors"]["states"][0]["evolution"]["upgrade_time"],
        0
    );
}

/// Reject invalid values both in the source and after normalization.
/// Removing the global and per-actor clocks together restores legacy mode.
#[test]
fn native_evolution_rejects_mixed_versions_and_forged_dates() {
    let f = Files::new();
    let mut raw = serde_json::to_value(f.load().unwrap()).unwrap();
    for (field, value) in [
        ("/missions/evolution/day_offset", json!(3651)),
        ("/missions/evolution/calendar_start", json!(1)),
        ("/missions/evolution/turn", json!(124)),
        ("/missions/evolution/factor", json!(10001)),
        ("/missions/evolution/max_iters", json!(201)),
        ("/missions/evolution/season_days", json!(13)),
        ("/missions/evolution/animal_scaling", json!(1001)),
        ("/missions/native_carriers", json!(false)),
        ("/nearby/actors/states/0/evolution/last_updated", json!(124)),
        ("/nearby/actors/states/0/evolution/upgrade_time", json!(-2)),
    ] {
        let mut altered = raw.clone();
        *altered.pointer_mut(field).unwrap() = value;
        assert!(normalized(&altered).is_err(), "{field}");
    }
    let mut incomplete = raw.clone();
    incomplete["nearby"]["actors"]["states"][0]
        .as_object_mut()
        .unwrap()
        .remove("evolution")
        .unwrap();
    assert!(normalized(&incomplete).is_err());
    let mut mixed = raw.clone();
    let journal = mixed["missions"].as_object_mut().unwrap();
    journal.remove("evolution").unwrap();
    assert!(normalized(&mixed).is_err());
    mixed["nearby"] = incomplete["nearby"].clone();
    assert!(normalized(&mixed).is_err());
    rewind(&mut raw, "0.178.0");
    let old = normalized(&raw).unwrap();
    assert!(!old.includes_native_evolution());
    assert_eq!(serde_json::to_value(old).unwrap(), raw);
    for value in ["-0.01", "100.01", "1.234", "NaN"] {
        options(&f, json!([{"name":"MONSTER_UPGRADE_FACTOR","value":value}]));
        assert!(f.load().is_err(), "{value}");
    }
    options(
        &f,
        json!([{"name":"MONSTER_UPGRADE_FACTOR","value":"2.00"},
        {"name":"MONSTER_UPGRADE_FACTOR","value":"3.00"}]),
    );
    assert!(f.load().is_err());
    options(&f, json!([]));
    for (key, value) in [
        ("upgrade_time", -2),
        ("last_updated", -2),
        ("last_updated", 124),
    ] {
        edit_native(&f, "test.sav", |s| {
            let actor = &mut s["active_monsters"][0];
            actor["upgrade_time"] = json!(-1);
            actor[key] = json!(value);
        });
        assert!(f.load().is_err(), "{key}");
    }
}

/// A friendly animal and a pet can share a species and deadline. Only
/// the original effect should authorize active growth between map loads.
#[test]
fn native_evolution_distinguishes_the_pet_effect_from_friendliness() {
    let files = Files::new();
    edit_native(&files, "test.sav", |save| {
        save["active_monsters"] = json!([
            {"typeid":"mon_dog_pup","pos_abs":[-10,-10,0],"hp":3,"friendly":-1,"upgrade_time":100},
            {"typeid":"mon_dog_pup","pos_abs":[-11,-10,0],"hp":3,"friendly":-1,"upgrade_time":100,
             "effects":{"pet":{"12":{"eff_type":"pet","bp":"num_bp","duration":1,"intensity":1}},
                        "well_fed":{"12":{"eff_type":"well_fed","bp":"num_bp","duration":1234,"intensity":1}}}}
        ]);
    });
    let raw = serde_json::to_value(files.load().unwrap()).unwrap();
    let states = &raw["nearby"]["actors"]["states"];
    assert_eq!(states[0]["mood"]["friendly"], true);
    assert!(states[0]["evolution"].get("effect_pet").is_none());
    assert_eq!(states[1]["evolution"]["effect_pet"], true);
    assert_eq!(states[1]["well_fed"], 1234);
    assert_eq!(
        serde_json::to_value(normalized(&raw).unwrap()).unwrap(),
        raw
    );
    edit_native(&files, "test.sav", |save| {
        save["active_monsters"][1]["effects"]["pet"]["12"]["intensity"] = json!(2);
    });
    assert!(files.load().is_err());
}

/// Only a dormant actor is old enough for the initial batch. The imported
/// adult must not be aged a second time when the first snapshot is read.
#[test]
fn native_evolution_reloads_a_day_zero_archive_exactly_once() {
    let files = Files::new();
    edit_native(&files, "test.sav", |row| {
        row["active_monsters"] = json!([{"typeid":"mon_dog_pup","pos_abs":[-10,-10,0],
            "hp":8,"upgrades":true,"upgrade_time":0,"last_updated":0}]);
    });
    edit_native(&files, "o.-1.-1", |m| {
        m["monster_map"] = json!([[359,359,0],{"typeid":"mon_dog_pup","pos_abs":[-11,-10,0],
            "hp":4,"upgrades":true,"upgrade_time":0,"last_updated":0}]);
    });
    let save = files.load().unwrap();
    drop(files);
    let w = tactical(&save);
    let adult = data().monster_definition("mon_dog").unwrap();
    assert_eq!(w.monsters()[0].kind.id(), "mon_dog_pup");
    assert_eq!(w.monsters()[1].kind.id(), "mon_dog");
    assert_eq!(w.monsters()[1].hp, adult.hp / 2);
    let state = w.snapshot().unwrap();
    let mut copy = tactical(&save);
    copy.restore_snapshot(&state, |_| unreachable!()).unwrap();
    assert_eq!(
        serde_json::to_value(copy.snapshot().unwrap()).unwrap(),
        serde_json::to_value(&state).unwrap()
    );
}

/// Dormant zombies on their last hit point become boomers on arrival and
/// die of it. The bursts delay their neighbors before the first action, and
/// a save from that moment has to load.
#[test]
fn native_evolution_accounts_for_bursts_during_the_import() {
    let files = Files::new();
    let mut fat = Vec::new();
    let mut neighbors = Vec::new();
    for (x, y) in [(-11, -11), (-2, -11), (-11, -2), (-2, -2)] {
        fat.push(json!([359, 359, 0]));
        fat.push(json!({"typeid":"mon_zombie_fat","pos_abs":[x,y,0],"hp":1,
            "upgrades":true,"upgrade_time":0,"last_updated":0}));
        neighbors
            .push(json!({"typeid":"mon_zombie","pos_abs":[x,y+1,0],"hp":80,"speed":1,"moves":0}));
    }
    edit_native(&files, "test.sav", |row| {
        row["active_monsters"] = json!(neighbors);
    });
    edit_native(&files, "o.-1.-1", |m| m["monster_map"] = json!(fat));
    let save = files.load().unwrap();
    drop(files);
    let start = || {
        let mut w = save.build_nearby(data()).unwrap();
        w.enable_wave(crt_core::Wave::CURRENT).unwrap();
        w.import_bn_save(&save).unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        w.enable_lifecycle(81).unwrap();
        w.enable_death_effects().unwrap();
        w.enable_vehicles(data().vehicle_catalog().unwrap(), save.calendar())
            .unwrap();
        save.populate_nearby(&mut w).unwrap();
        w
    };
    let w = start();
    let delayed = |m: &&crt_core::Monster<'_>| m.move_debt_hundredths() > 0;
    assert!(w.monsters().iter().filter(delayed).count() > 0);
    let state = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let mut copy = start();
    copy.restore_snapshot(
        &serde_json::from_value(state.clone()).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    assert_eq!(
        serde_json::to_value(copy.snapshot().unwrap()).unwrap(),
        state
    );
}

/// A friendly original without the pet effect is checked on map arrival
/// only. The pet grows during an ordinary move without waiting a day.
#[test]
fn native_evolution_processes_only_a_real_pet_on_active_turns() {
    let files = Files::new();
    edit_native(&files, "test.sav", |row| {
        row["active_monsters"] = json!([
            {"typeid":"mon_dog_pup","pos_abs":[-10,-10,0],"hp":8,"friendly":-1,"upgrade_time":0},
            {"typeid":"mon_dog_pup","pos_abs":[-11,-10,0],"hp":4,"friendly":-1,"upgrade_time":0,
             "effects":{"pet":{"12":{"eff_type":"pet","bp":"num_bp","duration":1,"intensity":1}}}}
        ]);
    });
    let save = files.load().unwrap();
    let mut w = tactical(&save);
    assert_eq!(w.monsters()[1].kind.id(), "mon_dog_pup");
    w.advance_time(100).unwrap();
    assert_eq!(w.monsters()[0].kind.id(), "mon_dog_pup");
    assert_eq!(w.monsters()[1].kind.id(), "mon_dog");
    assert_eq!(
        w.monsters()[1].hp,
        data().monster_definition("mon_dog").unwrap().hp / 2
    );
    let state = w.snapshot().unwrap();
    let mut copy = tactical(&save);
    copy.restore_snapshot(&state, |_| unreachable!()).unwrap();
    assert_eq!(
        serde_json::to_value(copy.snapshot().unwrap()).unwrap(),
        serde_json::to_value(&state).unwrap()
    );
}

fn calendar(files: &Files, turn: i64, offset: i32) {
    edit_native(files, "test.sav", |s| s["turn"] = json!(turn));
    edit_native(files, "master.gsav", |s| {
        s["active_missions"][0]["deadline"] = json!(0);
        s["evolution_day_offset"] = json!(offset);
    });
}

fn reload(save: &BnSave, w: &World<'_>) -> World<'static> {
    let mut resumed = tactical(save);
    let snapshot = w.snapshot().unwrap();
    resumed
        .restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert_eq!(
        serde_json::to_vec(&resumed.snapshot().unwrap()).unwrap(),
        serde_json::to_vec(&snapshot).unwrap()
    );
    resumed
}

/// At 125%, 42 days become 53. A well-fed puppy matures in 37 days.
/// Compare BN's last second of day 136 with day 137 and keep an identical
/// puppy without the pet effect as a control, even with a +365 day offset.
#[test]
fn native_evolution_midnight_keeps_the_saved_fraction_and_the_pet_clock() {
    let files = Files::new();
    calendar(&files, 137 * 86400 - 1, 365);
    options(
        &files,
        json!([{"name":"ANIMAL_LIFE_CYCLE_SCALING","value":"125%"}]),
    );
    let mut pup = json!({"typeid":"mon_dog_pup","pos_abs":[-10,-10,0],"hp":3,"friendly":-1,"upgrade_time":153,
        "effects":{"well_fed":{"12":{"eff_type":"well_fed","bp":"num_bp","duration":1234,"intensity":1}}}});
    let control = pup.clone();
    pup["pos_abs"] = json!([-11, -10, 0]);
    pup["effects"]["pet"] =
        json!({"12":{"eff_type":"pet","bp":"num_bp","duration":1,"intensity":1}});
    actors(&files, json!([control, pup]));
    let save = files.load().unwrap();
    drop(files);
    let mut direct = tactical(&save);
    direct.advance_time(100).unwrap();
    let mut split = tactical(&save);
    split.advance_time(99).unwrap();
    assert!(split
        .monsters()
        .iter()
        .all(|m| m.kind.id() == "mon_dog_pup" && m.hp == 3));
    let mut split = reload(&save, &split);
    split.advance_time(1).unwrap();
    let adult = &split.monsters()[1];
    assert_eq!(
        (adult.kind.id(), adult.hp, adult.native_upgrade_time()),
        ("mon_dog", 11, Some(518))
    );
    assert_eq!(split.monsters()[0].kind.id(), "mon_dog_pup");
    let copy = reload(&save, &split);
    assert_eq!(
        serde_json::to_value(copy.snapshot().unwrap()).unwrap(),
        serde_json::to_value(direct.snapshot().unwrap()).unwrap()
    );
    let raw = serde_json::to_value(copy.snapshot().unwrap()).unwrap();
    let checks = "/lifecycle/zones/valley/changed/1/native_checks";
    assert_eq!(raw.pointer(checks).unwrap(), &json!([100]));
    for (field, value) in [
        (checks, json!([0])),
        (checks, json!([99])),
        (checks, json!([101])),
        (checks, json!([100, 100])),
        ("/lifecycle/native_evolution/factor", json!(0)),
        ("/lifecycle/native_evolution/day_offset", json!(0)),
    ] {
        let mut altered = raw.clone();
        *altered.pointer_mut(field).unwrap() = value;
        let snapshot = serde_json::from_value(altered).unwrap();
        assert!(
            tactical(&save)
                .restore_snapshot(&snapshot, |_| unreachable!())
                .is_err(),
            "{field}"
        );
    }
}

/// A dormant monster with even one second to batch may use the shifted
/// clock. The same creature just saved this turn must keep its old form.
#[test]
fn native_evolution_dormant_batches_require_time_and_an_enabled_clock() {
    for (offset, factor, expected) in [
        (5, "2.00", "mon_zombie_surgeon"),
        (5, "0.00", "mon_zombie_nurse"),
        (-1, "2.00", "mon_zombie_nurse"),
    ] {
        let files = Files::new();
        let turn = 100 * 86400;
        calendar(&files, turn, offset);
        options(
            &files,
            json!([{"name":"MONSTER_UPGRADE_FACTOR","value":factor},
            {"name":"EVOLVE_MAX_ITERS","value":0},{"name":"ALWAYS_EVOLVE","value":false}]),
        );
        actors(&files, json!([]));
        edit_native(&files, "o.-1.-1", |s| {
            s["monster_map"] = json!([
              [359,359,0],{"typeid":"mon_zombie_nurse","hp":80,"pos_abs":[-11,-10,0],"upgrade_time":105,"last_updated":turn-1},
              [359,359,0],{"typeid":"mon_zombie_nurse","hp":80,"pos_abs":[-10,-10,0],"upgrade_time":105,"last_updated":turn}
            ]);
        });
        let save = files.load().unwrap();
        let w = tactical(&save);
        let resumed = reload(&save, &w);
        let actors = resumed.monsters();
        assert_eq!(actors.len(), 2);
        assert_eq!(
            (actors[0].kind.id(), actors[0].hp),
            (
                expected,
                if expected == "mon_zombie_surgeon" {
                    150
                } else {
                    80
                }
            )
        );
        assert_eq!(
            (actors[1].kind.id(), actors[1].hp),
            ("mon_zombie_nurse", 80)
        );
        assert_eq!(actors[0].native_upgrade_time(), Some(105));
        if expected == "mon_zombie_surgeon" {
            assert!(!actors[0].native_upgrades_enabled());
            assert!(actors[0]
                .special_ready_at(crt_core::SpecialAttack::Scratch)
                .is_some_and(|t| t > 0));
        }
    }
}

/// A long-delayed submap ages on the cataclysm clock. Force one-day
/// half-lives to check catch-up and compare an identical disabled world.
#[test]
fn native_evolution_late_submap_can_cross_more_than_one_stage() {
    for (factor, expected, deadline) in [
        ("2.00", "mon_zombie_vivisector", 2),
        ("0.00", "mon_zombie_nurse", -1),
    ] {
        let files = Files::new();
        calendar(&files, 100 * 86400, 5);
        options(
            &files,
            json!([{"name":"MONSTER_UPGRADE_FACTOR","value":factor},
            {"name":"EVOLVE_MAX_ITERS","value":0},{"name":"ALWAYS_EVOLVE","value":true}]),
        );
        actors(&files, json!([]));
        let mut tiles = map();
        tiles[0]["spawns"] = json!([["mon_zombie_nurse", 1, 8, 8, -1, -1, false, "NONE"]]);
        files.map(&tiles);
        let save = files.load().unwrap();
        let w = tactical(&save);
        let actor = &w.monsters()[0];
        assert_eq!(actor.kind.id(), expected);
        assert_eq!(actor.native_upgrade_time(), Some(deadline));
        assert_eq!(actor.hp, data().monster_definition(expected).unwrap().hp);
        reload(&save, &w);
    }
}

/// BN truncates a transformed monster's HP. Some one-HP tough zombies
/// become smaller monsters and die while a loaded area is catching up.
/// The original slots still count once when that area is regenerated.
#[test]
fn native_evolution_keeps_initial_deaths_in_the_source_population() {
    let files = Files::new();
    actors(&files, json!([]));
    let mut archive = vec![];
    for i in 0..32 {
        archive.push(json!([359, 359, 0]));
        archive.push(
            json!({"typeid":"mon_zombie_tough","hp":1,"pos_abs":[-12+i%8,-12+i/8,0],
            "upgrades":true,"upgrade_time":0,"last_updated":0}),
        );
    }
    edit_native(&files, "o.-1.-1", |o| o["monster_map"] = json!(archive));
    let save = files.load().unwrap();
    let w = tactical(&save);
    assert!(w.kills() > 0 && w.kills() < 32);
    assert_eq!(w.monsters().len() + w.kills() as usize, 32);
    assert!(w.monsters().iter().all(|m| m.hp > 0));
    assert!(w.corpses().all(|c| c.died_at == 0));
    let mut copy = reload(&save, &w);
    copy.advance_time(100).unwrap();
    reload(&save, &copy);
}

/// What: a BN-imported monster with a native evolution clock that dies,
/// revives (clearing `native`), and later evolves on CRT's clock reloads
/// cleanly, while tampering `Raises` to a later stage still rejects with
/// `"mixed evolution clocks"`.
/// Why: fixes `#46` P0-2 (`todo.md:1970`).
/// How: import a `mon_zombie` with `upgrade_time` far in the future so
/// `native_checks` stays empty, kill it, advance past the 6h revival and CRT
/// evolution days, reload, and verify moving `Raises` to stage 1 fails.
#[test]
fn revived_native_monster_evolves_on_crt_clock_and_reloads() {
    let files = Files::new();
    calendar(&files, 0, 0);
    options(
        &files,
        json!([{"name":"MONSTER_UPGRADE_FACTOR","value":"1.00"},
        {"name":"EVOLVE_MAX_ITERS","value":0},{"name":"ALWAYS_EVOLVE","value":false}]),
    );
    let mut tiles = map();
    tiles[0]["terrain"] = json!([
        ["t_floor", 48],
        ["t_wall", 5],
        "t_door_o",
        ["t_wall", 6],
        ["t_floor", 84]
    ]);
    tiles[0]["furniture"] = json!([]);
    tiles[0]["vehicles"] = json!([]);
    tiles[0]["items"] = json!([]);
    files.map(&tiles);
    edit_native(&files, "test.sav", |s| {
        s["player"]["stored_calories"] = json!(100_000);
        s["player"]["inv"] = json!([
            {"typeid":"55gal_drum","contents":{"items":[{"typeid":"water_clean","charges":800}]}},
            {"typeid":"pemmican","charges":200}
        ]);
    });
    edit_native(&files, "o.-1.-1", |o| o["npcs"] = json!([]));
    actors(
        &files,
        json!([{"typeid":"mon_zombie","pos_abs":[-7,-9,0],"hp":1,"speed":1,
            "upgrades":true,"upgrade_time":10_000,"last_updated":0}]),
    );
    let save = files.load().unwrap();
    let mut w = tactical(&save);
    assert!(w.monsters()[0].native_upgrades_enabled());
    // Step into the open doorway at (-7,-8), strike the 1-HP zombie at (-7,-9),
    // step back and shut the door so the revived zombie waits safely behind it.
    use crt_core::{Action, Direction, Outcome};
    assert_eq!(w.apply(Action::Step(Direction::North)), Outcome::Moved);
    for _ in 0..20 {
        if w.monsters().is_empty() {
            break;
        }
        w.apply(Action::Step(Direction::North));
    }
    assert!(w.monsters().is_empty());
    assert_eq!(w.corpses().count(), 1);
    assert_eq!(w.apply(Action::Step(Direction::South)), Outcome::Moved);
    assert_eq!(w.apply(Action::Close(Direction::North)), Outcome::Closed);
    let find_item = |world: &World<'_>, name: &str| {
        world
            .instances()
            .find(|it| world.item_id(it.kind) == name)
            .map(|it| it.id)
    };
    let quarter_day = 6 * 3600 * crt_core::MOVES_PER_TURN;
    let mut evolved = false;
    for _ in 0..720 {
        while w.needs().is_some_and(|n| n.thirst >= 200) {
            let before = w.needs().unwrap().thirst;
            let water = find_item(&w, "55gal_drum").expect("55gal_drum");
            let outcome = w.apply(Action::Consume(water));
            assert!(
                w.needs().unwrap().thirst < before,
                "water failed: {outcome:?}"
            );
        }
        if w.needs()
            .is_some_and(|n| n.stored_kcal + n.stomach_kcal < 40_000)
        {
            if let Some(food) = find_item(&w, "pemmican") {
                w.apply(Action::Consume(food));
            }
        }
        w.advance_time(quarter_day).unwrap();
        if w.monsters()
            .first()
            .is_some_and(|m| m.kind.id() != "mon_zombie")
        {
            evolved = true;
            break;
        }
    }
    assert!(evolved, "revived zombie never evolved: {:?}", w.monsters());
    let copy = reload(&save, &w);
    assert_eq!(copy.monsters()[0].kind.id(), w.monsters()[0].kind.id());

    let mut tampered = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    tampered["lifecycle"]["zones"]["valley"]["changed"]["0"]["body"][0]["stage"] = json!(1);
    let snap = serde_json::from_value(tampered).unwrap();
    let err = tactical(&save)
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap_err();
    assert!(
        format!("{err:#}").contains("mixed evolution clocks"),
        "{err:#}"
    );
}
