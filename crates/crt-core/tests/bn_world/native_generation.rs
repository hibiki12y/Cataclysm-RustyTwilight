//! Ground that BN never saved is drawn from the overmap and the seed of the game.
use super::*;
use crt_core::{overmap::Vertical, Action, Direction, MapLibrary, Outcome, WorldNews};
use std::collections::BTreeSet;

fn checkout() -> &'static (Catalog, MapLibrary) {
    static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load_with_start_maps(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"),
        )
        .unwrap()
    })
}

/// One saved submap of floor under the survivor, at the end of the overmap. The other
/// three submaps of its overmap terrain square and everything around were never saved.
fn outpost(layer: Value, edit: impl FnOnce(&mut Value)) -> Files {
    let files = Files::new();
    let character = json!({"turn":123,"player":{"id":1,"name":"Explorer","abs_pos":[-7,-7,0],
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000},"active_monsters":[]});
    files.write("test.sav", character);
    files.write("master.gsav", json!({"active_missions":[]}));
    files.write("o.-1.-1", json!({"layers":vec![layer;21]}));
    let mut map = json!([{"version":30,"coordinates":[-1,-1,0],"terrain":[["t_floor",144]]}]);
    edit(&mut map);
    files.map(&map);
    files
}

fn import(files: &Files) -> BnSave {
    let (data, _) = checkout();
    let save = BnSave::load_world(&files.0.join("test.sav"), data).unwrap();
    // The checkpoint of a game holds the import.
    serde_json::from_slice(&serde_json::to_vec(&save).unwrap()).unwrap()
}

fn drawn(save: &BnSave, seed: u64) -> World<'static> {
    let (data, maps) = checkout();
    let mut w = save.build_nearby_with_seed(data, seed).unwrap();
    w.import_bn_save(save).unwrap();
    w.enable_vehicles(data.vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    save.populate_nearby_drawing(&mut w, maps, seed).unwrap();
    w
}

fn resumed(save: &BnSave, seed: u64, w: &World<'_>) -> World<'static> {
    let (_, maps) = checkout();
    let snapshot = w.snapshot().unwrap();
    let mut other = drawn(save, seed);
    other.redraw_native_areas(&snapshot, maps).unwrap();
    other
        .restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert_eq!(
        serde_json::to_value(other.snapshot().unwrap()).unwrap(),
        serde_json::to_value(&snapshot).unwrap()
    );
    other
}

/// Terrain, furniture and ground items of the whole area.
fn picture(w: &World<'_>) -> Vec<String> {
    (0..120)
        .flat_map(|y| (0..120).map(move |x| Point { x, y }))
        .map(|p| {
            let cell = w.map().at(p).unwrap();
            let items: Vec<_> = w
                .items_at(p)
                .iter()
                .map(|&(item, n)| format!("{}x{n}", w.item_id(item)))
                .collect();
            format!(
                "{}/{}/{items:?}",
                cell.terrain.id,
                cell.furniture.map_or("", |f| f.id.as_str())
            )
        })
        .collect()
}

fn fields() -> Value {
    json!([["field", 32399], ["house_01", 1]])
}

/// What: the three unsaved submaps of the start square become the house that the overmap
/// names, and the rest becomes field. Why: CRT blocked them with rock. How: compare the
/// squares, the saved submap too, and the same map and items after a second load and a
/// reload of the checkpoint.
#[test]
fn unsaved_ground_follows_the_overmap() {
    let files = outpost(fields(), |_| {});
    let save = import(&files);
    drop(files);
    assert!(save.warnings().iter().all(|w| !w.contains("rock")));
    let w = drawn(&save, 7);
    let (rock, other) = (
        picture(&w)
            .iter()
            .filter(|c| c.starts_with("t_rock/"))
            .count(),
        picture(&drawn(&save, 8)),
    );
    assert_eq!(rock, 0);
    assert_ne!(picture(&w), other);
    assert_eq!(picture(&w), picture(&drawn(&save, 7)));
    // The saved submap is the 12×12 floor from 60,60.
    for y in 60..72 {
        for x in 60..72 {
            assert_eq!(w.map().at(Point { x, y }).unwrap().terrain.id, "t_floor");
        }
    }
    // The house stands on the rest of its overmap terrain square.
    let house = (48..72)
        .flat_map(|y| (48..72).map(move |x| Point { x, y }))
        .filter(|&p| w.map().at(p).unwrap().terrain.id.starts_with("t_wall"))
        .count();
    assert!(house > 10, "{house}");
    assert_eq!(picture(&resumed(&save, 7, &w)), picture(&w));
}

/// What: walking over the seam between the saved submap and drawn ground, and on to the
/// next area, which did not exist. Why: the border of the imported world must not be a
/// wall. How: an overmap of roads, walked west; save, resume and walk back.
#[test]
fn a_road_leads_into_an_area_that_is_drawn_on_the_way() {
    let (_, maps) = checkout();
    let files = outpost(json!([["road_ew", 32400]]), |_| {});
    let save = import(&files);
    let mut w = drawn(&save, 7);
    for _ in 0..65 {
        assert_eq!(w.apply(Action::Step(Direction::West)), Outcome::Moved);
    }
    assert_eq!(w.player(), Point { x: 0, y: 65 });
    let (from, to) = w.native_exit(Direction::West).unwrap();
    assert_eq!((from, to), (w.player(), [-73, -7, 0]));
    assert_eq!(w.visited_zones().count(), 1);
    w.draw_native_neighbor(maps, Direction::West).unwrap();
    w.travel_native_horizontal(Direction::West).unwrap();
    assert_eq!(w.active_zone(), "bn/-192/-72/0");
    assert_eq!(w.player(), Point { x: 119, y: 65 });
    assert_eq!(w.map().at(w.player()).unwrap().terrain.id, "t_pavement");
    assert_eq!(w.drawn_terrain(w.player()), Some("road_ew"));
    let mut again = resumed(&save, 7, &w);
    assert_eq!(picture(&again), picture(&w));
    again.travel_native_horizontal(Direction::East).unwrap();
    assert_eq!(again.active_zone(), "valley");
    assert_eq!(again.player(), Point { x: 0, y: 65 });
}

/// What: stairs down from the saved floor lead into a basement that BN never saved. Why:
/// the areas below are drawn like those beside. How: take the stairs, save and resume.
#[test]
fn stairs_lead_into_a_drawn_floor() {
    let (_, maps) = checkout();
    let files = outpost(json!([["basement", 32400]]), |map| {
        map[0]["terrain"] = json!([["t_floor", 65], "t_stairs_down", ["t_floor", 78]]);
    });
    let save = import(&files);
    let mut w = drawn(&save, 7);
    // The survivor stands on the stairs.
    assert!(!w.can_travel_native(Vertical::Down));
    assert!(w.can_draw_native_floor(Vertical::Down));
    w.draw_native_floor(maps, Vertical::Down).unwrap();
    w.travel_native(Vertical::Down).unwrap();
    assert_eq!(w.elevation(), -1);
    let back = resumed(&save, 7, &w);
    assert_eq!(back.elevation(), -1);
}

fn manhole() -> Files {
    let files = outpost(fields(), |map| {
        map[0]["terrain"] = json!([["t_pavement", 65], "t_manhole", ["t_pavement", 78]]);
    });
    let mut layers = vec![json!([["empty_rock", 32400]]); 21];
    layers[10] = json!([["field", 32399], ["road_nesw_manhole", 1]]);
    layers[9] = json!([["empty_rock", 32399], ["sewer_end_south", 1]]);
    files.write("o.-1.-1", json!({"layers": layers}));
    files
}

/// An open manhole must reach the ladder below it, even if BN saved only the road.
/// Draw the sewer on descent, check its closed south end, then resume and climb back.
#[test]
fn an_unsaved_sewer_connects_to_the_manhole_above() {
    let (_, maps) = checkout();
    let save = import(&manhole());
    let mut w = drawn(&save, 42);
    let start = w.player();
    assert!(w.can_draw_native_floor(Vertical::Down));
    w.draw_native_floor(maps, Vertical::Down).unwrap();
    w.travel_native(Vertical::Down).unwrap();
    assert_eq!(w.elevation(), -1);
    assert_eq!(w.map().at(w.player()).unwrap().terrain.id, "t_ladder_up");
    assert_eq!(
        w.map().at(Point { x: 59, y: 48 }).unwrap().terrain.id,
        "t_sewage"
    );
    assert_eq!(
        w.map().at(Point { x: 59, y: 71 }).unwrap().terrain.id,
        "t_rock"
    );
    assert!(w.take_news().is_empty());
    let mut back = resumed(&save, 42, &w);
    assert_eq!(picture(&back), picture(&w));
    back.travel_native(Vertical::Up).unwrap();
    assert_eq!(back.elevation(), 0);
    assert_eq!(back.player(), start);
    assert_eq!(back.map().at(start).unwrap().terrain.id, "t_manhole");
}

/// Sewer walls used to turn into walkable dirt. Check the four edges of each
/// channel and walk from the saved quadrant into the rock of a closed end.
#[test]
fn an_unsaved_sewer_keeps_its_direction_and_saved_quadrant() {
    for (id, exits) in [
        ("sewer_end_east", "w"),
        ("sewer_end_west", "e"),
        ("sewer_end_north", "s"),
        ("sewer_ns", "ns"),
        ("sewer_es", "es"),
        ("sewer_nsw", "nsw"),
        ("sewer_nesw", "nesw"),
    ] {
        let files = outpost(json!([["empty_rock", 32399], [id, 1]]), |_| {});
        let save = import(&files);
        let mut w = drawn(&save, 42);
        for (side, x, y) in [('n', 59, 48), ('e', 71, 59), ('s', 59, 71), ('w', 48, 59)] {
            let expected = if exits.contains(side) {
                "t_sewage"
            } else {
                "t_rock"
            };
            assert_eq!(
                w.map().at(Point { x, y }).unwrap().terrain.id,
                expected,
                "{id} {side}"
            );
        }
        assert_eq!(w.map().at(w.player()).unwrap().terrain.id, "t_floor");
        assert!(w.take_news().is_empty());
        if id == "sewer_end_east" {
            for _ in 0..5 {
                assert_eq!(w.apply(Action::Step(Direction::North)), Outcome::Moved);
            }
            assert_eq!(w.apply(Action::Step(Direction::North)), Outcome::Blocked);
            assert_eq!(w.player(), Point { x: 65, y: 60 });
        }
    }
}

/// A saved landing takes precedence over generation. Put a ladder off center
/// in a fully saved sewer, descend and check the original rock floor after reload.
#[test]
fn a_saved_sewer_keeps_its_ladder_and_floor() {
    let files = manhole();
    let dir = files.0.join("maps/-1.-1.-1");
    fs::create_dir_all(&dir).unwrap();
    let mut floor = Vec::new();
    for x in [-2, -1] {
        for y in [-2, -1] {
            let tiles = if (x, y) == (-1, -1) {
                json!([["t_rock_floor", 65], "t_ladder_up", ["t_rock_floor", 78]])
            } else {
                json!([["t_rock_floor", 144]])
            };
            floor.push(json!({"version":30, "coordinates":[x,y,-1], "terrain":tiles}));
        }
    }
    fs::write(
        dir.join("-1.-1.-1.map"),
        serde_json::to_vec(&floor).unwrap(),
    )
    .unwrap();
    let save = import(&files);
    let mut w = drawn(&save, 42);
    assert!(!w.can_draw_native_floor(Vertical::Down));
    w.travel_native(Vertical::Down).unwrap();
    assert_eq!(w.player(), Point { x: 65, y: 65 });
    let back = resumed(&save, 42, &w);
    for y in 48..72 {
        for x in 48..72 {
            let p = Point { x, y };
            let expected = if p == back.player() {
                "t_ladder_up"
            } else {
                "t_rock_floor"
            };
            assert_eq!(back.map().at(p).unwrap().terrain.id, expected);
        }
    }
}

/// Old imports could walk on dirt inside a sewer. Remove the new direction
/// data and resume on a square that would otherwise become solid rock.
#[test]
fn an_older_import_keeps_its_open_ground_inside_a_sewer() {
    let files = outpost(json!([["empty_rock", 32399], ["sewer_ns", 1]]), |_| {});
    let mut raw = serde_json::to_value(import(&files)).unwrap();
    let atlas = raw["atlas"].as_object_mut().unwrap();
    assert_eq!(
        atlas.remove("sewers").unwrap(),
        json!({"sewer_ns": [true,false,true,false]})
    );
    assert_eq!(atlas.remove("scenario_tiles"), Some(json!(true)));
    let old: BnSave = serde_json::from_value(raw.clone()).unwrap();
    assert_eq!(serde_json::to_value(&old).unwrap(), raw);
    let mut w = drawn(&old, 42);
    assert_eq!(w.take_news(), [WorldNews::OpenGround("sewer_ns".into())]);
    for _ in 0..6 {
        assert_eq!(w.apply(Action::Step(Direction::North)), Outcome::Moved);
    }
    let mut back = resumed(&old, 42, &w);
    assert_eq!(back.player(), Point { x: 65, y: 59 });
    assert_eq!(back.map().at(back.player()).unwrap().terrain.id, "t_dirt");
    assert!(back.take_news().is_empty());
}

/// Only BN's linear sewer ids can claim exits. Check a lookalike id on import
/// and reject checkpoints that rename a channel or reverse its connections.
#[test]
fn an_unknown_sewer_id_cannot_claim_directions() {
    let files = outpost(
        json!([["empty_rock", 32398], ["sewer_ns", 1], ["sewer_service", 1]]),
        |_| {},
    );
    let save = import(&files);
    let mut w = drawn(&save, 42);
    assert_eq!(
        w.take_news(),
        [WorldNews::OpenGround("sewer_service".into())]
    );
    for wrong in [
        json!({"sewer_service": [true,false,true,false]}),
        json!({"sewer_ns": [false,true,false,true]}),
    ] {
        let mut raw = serde_json::to_value(&save).unwrap();
        raw["atlas"]["sewers"] = wrong;
        assert!(serde_json::from_value::<BnSave>(raw)
            .unwrap()
            .validate()
            .is_err());
    }
}

/// The survivor starts at the east edge of BN's saved straight track on z = -2.
/// The next 24 squares belong to the missing section.
fn subway(id: &str) -> Files {
    let files = Files::new();
    fs::remove_file(files.0.join(MAP)).unwrap();
    fs::remove_file(files.0.join("o.-1.-1")).unwrap();
    let player = json!({"id":1, "name":"Explorer", "abs_pos":[23,21,-2], "stamina":8000,
        "str_max":8, "dex_max":8, "int_max":8, "per_max":8});
    files.write(
        "test.sav",
        json!({"turn":1324800, "player":player, "active_monsters":[]}),
    );
    files.write("master.gsav", json!({"active_missions":[]}));
    let mut layers = vec![json!([["empty_rock", 32400]]); 21];
    layers[8] = json!([["subway_ew", 1], [id, 1], ["empty_rock", 32398]]);
    files.write("o.0.0", json!({"layers":layers}));
    let dir = files.0.join("maps/0.0.-2");
    fs::create_dir_all(&dir).unwrap();
    let floor = [[0, 0, -2], [0, 1, -2], [1, 0, -2], [1, 1, -2]]
        .map(|at| json!({"version":30, "coordinates":at, "terrain":[["t_rock_floor",144]]}));
    fs::write(dir.join("0.0.-2.map"), serde_json::to_vec(&floor).unwrap()).unwrap();
    files
}

/// A west-to-north bend used to be walkable dirt. Step east across the BN
/// boundary, check the rock that stops the eighth step and reload by the rail.
#[test]
fn an_unsaved_subway_bend_blocks_the_eighth_step() {
    let save = import(&subway("subway_wn"));
    let mut w = drawn(&save, 42);
    let start = w.player();
    for _ in 0..7 {
        assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
    }
    assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Blocked);
    assert_eq!(save.world_position(w.player()), Some([30, 21, -2]));
    assert_eq!(w.elapsed_moves(), 700);
    let at = |x, y| Point {
        x: start.x + 1 + x,
        y: start.y - 21 + y,
    };
    assert_eq!(w.map().at(at(7, 21)).unwrap().terrain.id, "t_rock");
    assert_eq!(
        w.map().at(at(0, 4)).unwrap().terrain.id,
        "t_railroad_track_d"
    );
    assert!(w.take_news().is_empty());
    assert_eq!(picture(&resumed(&save, 42, &w)), picture(&w));
}

/// Check the BN templates at a rail, a diagonal or a terminal wall in each
/// rotation. In a dead end the suffix names the blocked side.
#[test]
fn an_unsaved_subway_follows_the_overmap_directions() {
    for (id, x, y, terrain) in [
        ("subway_end_east", 23, 12, "t_rock"),
        ("subway_end_south", 12, 23, "t_rock"),
        ("subway_end_west", 0, 12, "t_rock"),
        ("subway_end_north", 12, 0, "t_rock"),
        ("subway_ns", 4, 0, "t_railroad_track"),
        ("subway_ew", 23, 4, "t_railroad_track"),
        ("subway_ne", 4, 0, "t_railroad_track_d"),
        ("subway_es", 23, 4, "t_railroad_track_d"),
        ("subway_sw", 19, 23, "t_railroad_track_d"),
        ("subway_new", 3, 0, "t_railroad_track_d"),
        ("subway_nes", 23, 3, "t_railroad_track_d"),
        ("subway_esw", 20, 23, "t_railroad_track_d"),
        ("subway_nsw", 0, 20, "t_railroad_track_d"),
        ("subway_nesw", 4, 4, "t_railroad_track_d"),
    ] {
        let save = import(&subway(id));
        let mut w = drawn(&save, 42);
        let p = Point {
            x: 72 + x,
            y: 48 + y,
        };
        assert_eq!(w.map().at(p).unwrap().terrain.id, terrain, "{id}");
        assert!(w.take_news().is_empty(), "{id}");
    }
}

/// A partially saved tunnel must keep its original quadrant. Check an
/// off-center stair and both sides of the sewer passage after reloading.
#[test]
fn subway_generation_keeps_saved_tiles_and_connects_to_sewers() {
    for (sewer, link) in [("sewer_ns", "t_door_metal_c"), ("sewer_ew", "t_sewage")] {
        let files = outpost(
            json!([["empty_rock", 32398], [sewer, 1], ["subway_ns", 1]]),
            |map| {
                map[0]["terrain"] = json!([["t_floor", 65], "t_stairs_up", ["t_floor", 78]]);
            },
        );
        let save = import(&files);
        let w = drawn(&save, 42);
        let back = resumed(&save, 42, &w);
        let tile = |x, y| back.map().at(Point { x, y }).unwrap().terrain.id.as_str();
        assert_eq!(tile(65, 65), "t_stairs_up");
        assert_eq!(tile(67, 60), "t_floor");
        assert_eq!(tile(67, 48), "t_railroad_track");
        assert_eq!(tile(51, 59), link);
        assert_eq!(tile(38, 59), link);
    }
}

/// An older survivor could stand in today's solid wall. Replay both legacy
/// import formats, with and without the sewer directions, and resume there.
#[test]
fn older_subway_imports_keep_their_ground_and_sewer_layout() {
    let files = outpost(
        json!([["empty_rock", 32398], ["sewer_ns", 1], ["subway_wn", 1]]),
        |_| {},
    );
    let mut raw = serde_json::to_value(import(&files)).unwrap();
    let atlas = raw["atlas"].as_object_mut().unwrap();
    assert_eq!(atlas.remove("subways"), Some(json!(true)));
    assert_eq!(atlas.remove("scenario_tiles"), Some(json!(true)));
    for (with_sewer, expected) in [(true, "t_sewage"), (false, "t_dirt")] {
        if !with_sewer {
            raw["atlas"]
                .as_object_mut()
                .unwrap()
                .remove("sewers")
                .unwrap();
        }
        let old: BnSave = serde_json::from_value(raw.clone()).unwrap();
        assert_eq!(serde_json::to_value(&old).unwrap(), raw);
        let mut w = drawn(&old, 42);
        assert!(w
            .take_news()
            .contains(&WorldNews::OpenGround("subway_wn".into())));
        for _ in 0..6 {
            assert_eq!(w.apply(Action::Step(Direction::West)), Outcome::Moved);
        }
        let mut back = resumed(&old, 42, &w);
        assert_eq!(back.player(), Point { x: 59, y: 65 });
        assert_eq!(back.map().at(back.player()).unwrap().terrain.id, "t_dirt");
        assert_eq!(
            back.map().at(Point { x: 35, y: 48 }).unwrap().terrain.id,
            expected
        );
        assert!(back.take_news().is_empty());
    }
}

/// No import can enable rail generation without a real track or lose only
/// the sewer directions. Check both inconsistent records at load time.
#[test]
fn subway_generation_rejects_inconsistent_atlas_records() {
    for id in [
        "subway_service",
        "subway_nesw_manhole",
        "subway_isolated",
        "subway_ns",
    ] {
        let files = outpost(
            json!([["empty_rock", 32398], ["sewer_ew", 1], [id, 1]]),
            |_| {},
        );
        let mut raw = serde_json::to_value(import(&files)).unwrap();
        if id == "subway_ns" {
            raw["atlas"]
                .as_object_mut()
                .unwrap()
                .remove("sewers")
                .unwrap();
        } else {
            raw["atlas"]["subways"] = json!(true);
        }
        assert!(
            serde_json::from_value::<BnSave>(raw)
                .unwrap()
                .validate()
                .is_err(),
            "{id}"
        );
    }
}

/// A saved patch of dirt ends one step west of the south-facing house.
/// The distant track also occurs in imports from before backyard generation.
fn beside_coop() -> Files {
    let files = outpost(
        json!([
            ["subway_ew", 1],
            ["field", 32398],
            ["house_coop01_1_south", 1]
        ]),
        |map| {
            map[0]["coordinates"] = json!([-3, -1, 0]);
            map[0]["terrain"] = json!([["t_dirt", 144]]);
        },
    );
    fs::rename(files.0.join(MAP), files.0.join("maps/-1.-1.0/-2.-1.0.map")).unwrap();
    files.write(
        "test.sav",
        json!({"turn":1324800,"player":{"id":1,"name":"Walker",
        "abs_pos":[-25,-12,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000},
        "active_monsters":[]}),
    );
    files
}

/// BN skips out-of-bounds kayak placements, not the entire house. Walk up
/// to the rotated wall, then check the basement stairs and coop after reload.
#[test]
fn an_unsaved_coop_house_stops_the_third_step() {
    let save = import(&beside_coop());
    let mut w = drawn(&save, 42);
    let start = w.player();
    for _ in 0..2 {
        assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
    }
    assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Blocked);
    assert_eq!(save.world_position(w.player()), Some([-23, -12, 0]));
    assert_eq!(w.elapsed_moves(), 200);
    assert!(w.take_news().is_empty());
    let back = resumed(&save, 42, &w);
    let tile = |x, y| {
        back.map()
            .at(Point {
                x: start.x + 1 + x,
                y: start.y - 12 + y,
            })
            .unwrap()
            .terrain
            .id
            .as_str()
    };
    assert_eq!(tile(2, 12), "t_wall_r");
    assert_eq!(tile(20, 13), "t_wood_stairs_down");
    assert_eq!(tile(9, 5), "t_chickenwire_fence");
    assert_eq!(picture(&back), picture(&w));
}

/// The saved southeast quadrant must win over the north-facing house. The showroom
/// beside it needs another repair of the new map rules and is drawn as well.
#[test]
fn an_unsaved_backyard_keeps_saved_tiles_beside_a_showroom() {
    let files = outpost(
        json!([
            ["field", 32398],
            ["cs_car_showroom", 1],
            ["house_coop01_1_north", 1]
        ]),
        |_| {},
    );
    let save = import(&files);
    let mut w = drawn(&save, 42);
    let tile = |x, y| w.map().at(Point { x, y }).unwrap().terrain.id.as_str();
    assert_eq!(tile(69, 59), "t_wall_r");
    assert_eq!(tile(51, 58), "t_wood_stairs_down");
    assert_eq!(tile(69, 60), "t_floor");
    let lot = (24..48).flat_map(|x| (48..72).map(move |y| (x, y)));
    let ground: BTreeSet<_> = lot.map(|(x, y)| tile(x, y)).collect();
    assert!(ground.len() > 3, "{ground:?}");
    assert!(w.take_news().is_empty());
}

/// A survivor from a previous import could stand inside today's wall.
/// Remove just the new rule and resume on that square without a second warning.
#[test]
fn an_older_import_keeps_its_open_ground_inside_a_coop_house() {
    let mut raw = serde_json::to_value(import(&beside_coop())).unwrap();
    assert_eq!(raw["atlas"]["subways"], true);
    assert_eq!(
        raw["atlas"]
            .as_object_mut()
            .unwrap()
            .remove("scenario_tiles"),
        Some(json!(true))
    );
    let old: BnSave = serde_json::from_value(raw.clone()).unwrap();
    assert_eq!(serde_json::to_value(&old).unwrap(), raw);
    let mut w = drawn(&old, 42);
    assert_eq!(
        w.take_news(),
        [WorldNews::OpenGround("house_coop01_1".into())]
    );
    for _ in 0..3 {
        assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
    }
    let mut back = resumed(&old, 42, &w);
    assert_eq!(old.world_position(back.player()), Some([-22, -12, 0]));
    assert_eq!(back.map().at(back.player()).unwrap().terrain.id, "t_dirt");
    assert!(back.take_news().is_empty());
}

/// What: a terrain that CRT cannot draw is open ground and named once. Why: the game must
/// say what it left out. How: read the news, save, resume and draw another area with it.
#[test]
fn a_terrain_that_cannot_be_drawn_is_open_ground_and_named_once() {
    let (_, maps) = checkout();
    let files = outpost(json!([["subway_service", 32400]]), |_| {});
    let save = import(&files);
    let mut w = drawn(&save, 7);
    assert_eq!(
        w.map().at(Point { x: 3, y: 3 }).unwrap().terrain.id,
        "t_dirt"
    );
    let name = vec![WorldNews::OpenGround("subway_service".into())];
    assert_eq!(w.take_news(), name);
    let mut back = resumed(&save, 7, &w);
    assert_eq!(back.take_news(), []);
    for _ in 0..65 {
        assert_eq!(back.apply(Action::Step(Direction::West)), Outcome::Moved);
    }
    back.draw_native_neighbor(maps, Direction::West).unwrap();
    assert_eq!(back.take_news(), []);
}

/// What: an import that was read before the overmap was kept keeps its rock. Why: saved
/// games must replay unchanged. How: take the overmap record out of the import.
#[test]
fn an_import_without_the_overmap_keeps_its_rock() {
    let files = outpost(fields(), |_| {});
    let mut old = serde_json::to_value(import(&files)).unwrap();
    rewind(&mut old, "0.209.0");
    let old: BnSave = serde_json::from_value(old).unwrap();
    let w = drawn(&old, 7);
    assert_eq!(
        w.map().at(Point { x: 3, y: 3 }).unwrap().terrain.id,
        "t_rock"
    );
    assert_eq!(w.native_exit(Direction::West), None);
}

/// What: a disconnected saved BN area adjacent to the imported world is held so drawing
/// never overwrites it, and a tampered snapshot cannot force `redraw_native_areas` onto it.
/// Why: BN's saved submaps must stay intact across exploration and reload. How: place a
/// wall-enclosed saved submap in the west neighbor area, walk to the west border, check
/// exit/draw refusal, and try redrawing that origin from a tampered snapshot.
#[test]
fn a_held_saved_area_is_not_overwritten_or_redrawn() {
    let (_, maps) = checkout();
    let files = outpost(json!([["road_ew", 32400]]), |_| {});
    let west = json!([{"version":30,"coordinates":[-11,-1,0],"terrain":[["t_wall",144]]}]);
    fs::write(files.0.join("maps/-1.-1.0/-6.-1.0.map"), west.to_string()).unwrap();
    let save = import(&files);
    assert_eq!(save.floor_heights(), [0]);
    assert!(!save.includes_regions());
    let mut w = drawn(&save, 7);
    for _ in 0..65 {
        assert_eq!(w.apply(Action::Step(Direction::West)), Outcome::Moved);
    }
    assert_eq!(w.native_exit(Direction::West), None);
    w.draw_native_neighbor(maps, Direction::West).unwrap();
    assert_eq!(w.visited_zones().count(), 1);
    let mut snap = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    snap["unsaved"] = json!({"areas": [[-192, -72, 0]]});
    let snap = serde_json::from_value(snap).unwrap();
    let mut other = drawn(&save, 7);
    assert!(other.redraw_native_areas(&snap, maps).is_err());
}

/// What: closed-gate saves reject `atlas`/`unsaved`, truncated overmaps fail import, and
/// malformed `atlas` or `told` entries fail validation. Why: untrusted save records must
/// not bypass wave gating or corrupt drawn worlds. How: tamper `BnSave` and `WorldSnapshot`
/// JSON directly and check each rejection.
#[test]
fn closed_gate_and_invalid_unsaved_records_are_rejected() {
    let (data, _) = checkout();
    let files = outpost(fields(), |_| {});
    let raw = serde_json::to_value(import(&files)).unwrap();
    let mut old_with_atlas = raw.clone();
    rewind(&mut old_with_atlas, "0.209.0");
    old_with_atlas["atlas"] = raw["atlas"].clone();
    assert!(serde_json::from_value::<BnSave>(old_with_atlas)
        .unwrap()
        .validate()
        .is_err());

    let mut bad_empty = raw.clone();
    bad_empty["atlas"]["layers"] = json!([]);
    assert!(serde_json::from_value::<BnSave>(bad_empty)
        .unwrap()
        .validate()
        .is_err());
    let mut bad_zero_run = raw.clone();
    bad_zero_run["atlas"]["layers"][0][1] = json!([[0, 0], [0, 32400]]);
    assert!(serde_json::from_value::<BnSave>(bad_zero_run)
        .unwrap()
        .validate()
        .is_err());
    let mut bad_z = raw.clone();
    bad_z["atlas"]["layers"][0][0][2] = json!(11);
    assert!(serde_json::from_value::<BnSave>(bad_z)
        .unwrap()
        .validate()
        .is_err());
    let mut bad_dup = raw.clone();
    let first = bad_dup["atlas"]["layers"][0][0].clone();
    bad_dup["atlas"]["layers"][1][0] = first;
    assert!(serde_json::from_value::<BnSave>(bad_dup)
        .unwrap()
        .validate()
        .is_err());
    let mut bad_held = raw;
    bad_held["atlas"]["held"] = json!([[0, 0, -11]]);
    assert!(serde_json::from_value::<BnSave>(bad_held)
        .unwrap()
        .validate()
        .is_err());

    let trunc = outpost(fields(), |_| {});
    trunc.write("o.-1.-1", json!({"layers": vec![fields(); 20]}));
    assert!(BnSave::load_world(&trunc.0.join("test.sav"), data).is_err());

    let save = import(&files);
    let w = drawn(&save, 7);
    let mut old_save = serde_json::to_value(&save).unwrap();
    rewind(&mut old_save, "0.209.0");
    let old_save: BnSave = serde_json::from_value(old_save).unwrap();
    let mut old_world = drawn(&old_save, 7);
    let mut bad_old_snap = serde_json::to_value(old_world.snapshot().unwrap()).unwrap();
    bad_old_snap["unsaved"] = json!({"told": ["sewer_ns"]});
    assert!(old_world
        .restore_snapshot(
            &serde_json::from_value(bad_old_snap).unwrap(),
            |_| unreachable!()
        )
        .is_err());

    for bad in ["", "bad\nid"] {
        let mut bad_told = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        bad_told["unsaved"] = json!({"told": [bad]});
        let mut other = drawn(&save, 7);
        assert!(other
            .restore_snapshot(
                &serde_json::from_value(bad_told).unwrap(),
                |_| unreachable!()
            )
            .is_err());
    }
}
