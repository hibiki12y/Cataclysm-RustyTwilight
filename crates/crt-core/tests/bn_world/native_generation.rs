//! Ground that BN never saved is drawn from the overmap and the seed of the game.
use super::*;
use crt_core::{overmap::Vertical, Action, Direction, MapLibrary, Outcome, WorldNews};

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

/// What: a terrain that CRT cannot draw is open ground and named once. Why: the game must
/// say what it left out. How: read the news, save, resume and draw another area with it.
#[test]
fn a_terrain_that_cannot_be_drawn_is_open_ground_and_named_once() {
    let (_, maps) = checkout();
    let files = outpost(json!([["sewer_ns", 32400]]), |_| {});
    let save = import(&files);
    let mut w = drawn(&save, 7);
    assert_eq!(
        w.map().at(Point { x: 3, y: 3 }).unwrap().terrain.id,
        "t_dirt"
    );
    let name = vec![WorldNews::OpenGround("sewer_ns".into())];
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
