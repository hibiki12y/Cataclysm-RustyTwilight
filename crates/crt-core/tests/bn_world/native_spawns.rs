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
    assert!(pending(json!([
        ["mon_zombie", 4096, 0, 0, -1, -1, false, "NONE"],
        good
    ]))
    .load()
    .is_err());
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
