//! Follow a deferred submap spawn from BN into a live CRT population.
use super::*;
use crt_core::community::NativeObjective;

fn pending(rows: Value) -> Files {
    let f = Files::new();
    edit_native(&f, "test.sav", |p| p["active_monsters"] = json!([]));
    edit_native(&f, "o.-1.-1", |o| {
        o["npcs"][0]["chatbin"]["missions_assigned"] = json!([7]);
        o["layers"][10] = json!([["field", 32399], ["forest", 1]]);
    });
    f.write(
        "master.gsav",
        json!({"next_mission_id":8,"active_missions":[{
            "uid":7,"type_id":"MISSION_KILL_HORDE_MASTER","npc_id":2,"player_id":1,
            "status":"in_progress","deadline":0,"value":250000,"step":0,"target":[-1,-1,0]
        }]}),
    );
    let mut m = map();
    m[0]["spawns"] = rows;
    f.map(&m);
    f
}

/// A same-named active monster and the pending leader are different
/// actors. Reload their slots twice and check that only the latter counts.
#[test]
fn native_spawn_keeps_the_name_separate_from_the_target_uid() {
    let f = pending(json!([[
        "mon_zombie_master",
        1,
        9,
        7,
        -1,
        7,
        false,
        "Demonic Soul"
    ]]));
    edit_native(&f, "test.sav", |p| {
        p["active_monsters"] = json!([{
            "typeid":"mon_zombie_master", "pos_abs":[-6,-7,0], "hp":1, "mission_id":-1,
            "unique_name":"Demonic Soul", "speed":1
        }])
    });
    let s = f.load().unwrap();
    assert!(s.includes_native_horde());
    let raw = serde_json::to_value(&s).unwrap();
    drop(f);
    let actors = &raw["nearby"]["actors"];
    assert_eq!(actors["states"][0]["name"], "Demonic Soul");
    assert!(actors["states"][0]["mission"].is_null());
    assert_eq!(actors["states"][1]["mission"], json!([7, [-3, -5, 0]]));
    assert_eq!(actors["states"][1]["spawn_center"], json!({"x":69,"y":67}));
    let mut w = event_start(&s);
    assert_eq!(w.monsters().len(), 2);
    assert!(w
        .monsters()
        .iter()
        .all(|m| w.mission_monster_name(m) == Some("Demonic Soul")));
    assert!(matches!(
        w.native_objective(7),
        Some(NativeObjective::Hunt { slain: 0, total: 1 })
    ));
    for _ in 0..20 {
        if w.apply(crt_core::Action::Step(crt_core::Direction::East)) == crt_core::Outcome::Killed {
            break;
        }
    }
    assert_eq!(w.kills(), 1);
    let w = restored(&s, &w);
    assert_eq!(w.monsters().len(), 1);
    assert!(!w.quest_ready(1));
    assert!(matches!(
        w.native_objective(7),
        Some(NativeObjective::Hunt { slain: 0, total: 1 })
    ));
    let w = restored(&s, &w);
    assert_eq!(w.monsters().len(), 1);
}

/// Keep the center for the first member and choose distinct alternatives
/// for the rest. Occupied player, NPC and vehicle squares stay unavailable.
#[test]
fn native_spawn_distributes_packs_in_the_saved_three_square_radius() {
    let f = pending(json!([["mon_zombie", 12, 6, 6, -1, -1, false, "NONE"]]));
    let s = f.load().unwrap();
    assert_eq!(
        serde_json::to_vec(&s).unwrap(),
        serde_json::to_vec(&f.load().unwrap()).unwrap()
    );
    let w = start(&s);
    let center = Point { x: 66, y: 66 };
    assert_eq!(w.monsters()[0].position, center);
    let mut seen = std::collections::HashSet::new();
    for m in w.monsters() {
        let p = m.position;
        assert!(p.x.abs_diff(center.x) <= 3 && p.y.abs_diff(center.y) <= 3);
        assert!(
            seen.insert(p) && p != w.player() && w.npc_at(p).is_none() && w.vehicle_at(p).is_none()
        );
    }
    assert_eq!(seen.len(), 12);
    let bad = s.mission_info().unwrap();
    assert_eq!(
        bad["records"]["7"]["read_only"],
        "world target or scripted progress"
    );
}

/// No source map or favorable catalog can turn a truncated marker,
/// invalid count, foreign coordinate, control character or UID 0 into a kill.
#[test]
fn native_spawn_rejects_invalid_markers_before_creating_a_world() {
    let good = json!(["mon_zombie", 1, 2, 3, -1, 7, false, "NONE"]);
    pending(json!([good])).load().unwrap();
    for (index, value) in [
        (0, json!("unknown_spawn")),
        (1, json!(4097)),
        (1, json!(0)),
        (2, json!(12)),
        (3, json!(-1)),
        (5, json!(0)),
        (6, json!(1)),
        (7, json!("a\nb")),
    ] {
        let mut bad = good.clone();
        bad[index] = value;
        assert!(pending(json!([bad])).load().is_err(), "index {index}");
    }
    assert!(pending(json!([["mon_zombie", 1, 2, 3, -1, 7, false]]))
        .load()
        .is_err());
    // Several markers may together name more than one of them holds. The
    // markers of an import are capped as its monsters are.
    let full = json!(["mon_zombie", 4096, 0, 0, -1, -1, false, "NONE"]);
    pending(json!([full, good])).load().unwrap();
    let error = pending(json!(vec![good.clone(); 32_769]))
        .load()
        .unwrap_err();
    let refused = error.downcast_ref::<crt_core::LimitExceeded>();
    assert_eq!(
        refused.map(|e| e.limit),
        Some(crt_core::ImportLimit::Monsters)
    );
}

/// A new import uses the original overmap search range. Walkable edges
/// connect the west side of tile −1 to the forest ten tiles east of it.
#[test]
fn native_horde_forest_checks_range_and_all_four_saved_quadrants() {
    let f = Files::new();
    let path = f.0.join("maps/0.-1.0");
    fs::create_dir_all(&path).unwrap();
    for tile in 0..=9 {
        let mut chunks = vec![];
        for sy in [-2, -1] {
            for sx in tile * 2..tile * 2 + 2 {
                chunks.push(
                    json!({"version":30,"coordinates":[sx,sy,0],"terrain":[["t_floor",144]]}),
                );
            }
        }
        fs::write(
            path.join(format!("{tile}.-1.0.map")),
            json!(chunks).to_string(),
        )
        .unwrap();
    }
    let select = |x: i32, kind: &str| {
        let i = 179 * 180 + x;
        f.write(
            "o.0.-1",
            json!({"layers":vec![json!([["field",i],[kind,1],["field",32400-i-1]]);21]}),
        );
        f.load().unwrap().native_horde_forest(data(), 317).unwrap()
    };
    assert_eq!(select(8, "forest"), None);
    assert_eq!(select(9, "forest_water"), None);
    assert_eq!(select(9, "forest"), Some([9, -1, 0]));
    let p = path.join("9.-1.0.map");
    let mut cells: Vec<Value> = serde_json::from_slice(&fs::read(&p).unwrap()).unwrap();
    cells.pop();
    fs::write(p, json!(cells).to_string()).unwrap();
    assert_eq!(select(9, "forest"), None);
}

/// The seeded native split leaves two 48 HP fragments despite the 40 HP
/// species template. Preserve that ceiling across damage and a second load.
#[test]
fn small_blob_health_is_bound_to_the_saved_split_speed() {
    let files = Files::new();
    let save = |kind: &str, hp: u16, speed: Option<u16>| {
        edit_native(&files, "test.sav", |row| {
            let m = &mut row["active_monsters"][0];
            m["typeid"] = json!(kind);
            m["hp"] = json!(hp);
            m["speed"] = json!(speed);
        });
        files.load()
    };
    let s = save("mon_blob_small", 48, Some(48)).unwrap();
    let mut w = start(&s);
    let m = &w.monsters()[0];
    assert_eq!((m.hp, m.max_hp(), m.native_speed()), (48, 48, Some(48)));
    let mut state = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    state["zones"][0]["monsters"][0]["hp"] = json!(37);
    w.restore_snapshot(
        &serde_json::from_value(state.clone()).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    assert_eq!((w.monsters()[0].hp, w.monsters()[0].max_hp()), (37, 48));
    state["zones"][0]["monsters"][0]["hp"] = json!(49);
    assert!(start(&s)
        .restore_snapshot(&serde_json::from_value(state).unwrap(), |_| unreachable!())
        .is_err());
    for (id, hp, speed) in [
        ("mon_blob_small", 41, None),
        ("mon_blob_small", 49, Some(48)),
        ("mon_blob_small", 50, Some(50)),
        ("mon_blob_small", 41, Some(u16::MAX)),
        ("mon_blob_small", 0, Some(48)),
        ("mon_halfworm", 48, Some(48)),
        ("mon_blob", 81, Some(81)),
    ] {
        if hp == 0 {
            let err = save(id, hp, speed).unwrap_err();
            assert_eq!(err.root_cause().to_string(), "invalid BN monster");
            continue;
        }
        // A blob that absorbed meat is above its maximum. It loads at the
        // maximum.
        let w = start(&save(id, hp, speed).unwrap());
        let actor = &w.monsters()[0];
        assert_eq!(actor.hp, actor.max_hp(), "{id} {hp} {speed:?}");
        assert!(actor.hp < hp, "{id} {hp} {speed:?}");
    }
}

/// Strike the original creature and replay from both sides of the hit. As in
/// BN a step changes places with a friend and a throw flies past one that is
/// near, so use a spear from two squares away. A split shares the original
/// deadline, while an ordinary brood is wild.
#[test]
fn split_allegiance_is_inherited_without_pet_ownership() {
    use crt_core::{Action, Direction, MonsterAttitude, Outcome};
    for (kind, side) in [
        ("mon_blob", -1),
        ("mon_blob", 9),
        ("mon_worm", -1),
        ("mon_worm", 9),
    ] {
        let files = Files::new();
        edit_native(&files, "test.sav", |row| {
            row["player"]["weapon"] = json!({"typeid":"spear_steel"});
            row["active_monsters"] = json!([{"typeid":kind, "hp":1, "pos_abs":[-5,-7,0],
                "friendly":side, "no_extra_death_drops":true, "effects":{"stunned":{
                "12":{"bp":"num_bp","eff_type":"stunned","duration":60,"intensity":1}}}}]);
        });
        let save = files.load().unwrap();
        drop(files);
        let setup = || {
            let mut w = tactical(&save);
            w.enable_death_effects().unwrap();
            w.enable_death_spawns().unwrap();
            w
        };
        let mut w = setup();
        let mut copy = setup();
        copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        let strike = Action::Reach(Direction::East);
        for _ in 0..3 {
            let result = w.apply(strike);
            assert_eq!(copy.apply(strike), result);
            if result == Outcome::Killed {
                break;
            }
        }
        assert_eq!(w.kills(), 1, "{kind}, side {side}");
        assert_eq!(w.monsters(), copy.monsters());
        assert_eq!(w.monsters().len(), 2);
        let split = kind == "mon_blob";
        let until = (split && side > 0).then_some(900 - w.elapsed_moves());
        for m in w.monsters() {
            assert_eq!(m.bn_friendly(), split && side < 0);
            assert_eq!(m.attitude(w.player()) == MonsterAttitude::Friend, split);
            assert_eq!(w.temporary_friendship_moves(m), until);
            assert!(!m.bn_pet_effect());
            assert!(m.native_speed().is_none());
            assert!(m.offspring_speed().is_some());
        }
        let mut resumed = setup();
        resumed
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(resumed.monsters(), w.monsters());
        if let Some(left) = until {
            for deadline in [None, Some(899), Some(901)] {
                let mut altered = serde_json::to_value(w.snapshot().unwrap()).unwrap();
                let timers = altered["zones"][0]["monsters"][0]["timers"]
                    .as_object_mut()
                    .unwrap();
                assert_eq!(timers.remove("friendly_until").unwrap(), 900);
                if let Some(t) = deadline {
                    timers.insert("friendly_until".into(), json!(t));
                }
                let bad = serde_json::from_value(altered).unwrap();
                let err = setup()
                    .restore_snapshot(&bad, |_| unreachable!())
                    .unwrap_err();
                assert_eq!(
                    err.root_cause().to_string(),
                    if deadline.is_some() {
                        "invalid temporary allegiance"
                    } else {
                        "missing temporary allegiance"
                    }
                );
            }
            resumed.advance_time(left as u32 - 1).unwrap();
            let mut last = setup();
            last.restore_snapshot(&resumed.snapshot().unwrap(), |_| unreachable!())
                .unwrap();
            assert!(last
                .monsters()
                .iter()
                .all(|m| last.temporary_friendship_moves(m) == Some(1)));
            last.advance_time(1).unwrap();
            assert!(last
                .monsters()
                .iter()
                .all(|m| m.attitude(last.player()) != MonsterAttitude::Friend));
            setup()
                .restore_snapshot(&last.snapshot().unwrap(), |_| unreachable!())
                .unwrap();
        }
    }
}
