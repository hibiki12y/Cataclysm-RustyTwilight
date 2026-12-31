//! A shelter window and the yard on the next submap to the north.
use super::{edit_native, fs, json, start, BnSave, Files};
use crt_core::{Action, Direction, Outcome};

fn shelter(y: i32, opening: &str, above_yard: &str) -> BnSave {
    let files = Files::new();
    edit_native(&files, "test.sav", |row| {
        row["player"]["abs_pos"] = json!([-7, y, 0]);
        row["active_monsters"] = json!([]);
    });
    files.map(&json!([
        {"version":30,"coordinates":[-1,-1,0],
         "terrain":[["t_wall",5],opening,["t_wall",6],["t_floor",132]],
         "furniture":[[5,1,"f_bench"]]},
        {"version":30,"coordinates":[-1,-2,0],"terrain":[["t_grass",144]]}
    ]));
    let roof = files.0.join("maps/-1.-1.1");
    fs::create_dir_all(&roof).unwrap();
    fs::write(
        roof.join("-1.-1.1.map"),
        json!([
            {"version":30,"coordinates":[-1,-1,1],"terrain":[["t_flat_roof",144]]},
            {"version":30,"coordinates":[-1,-2,1],"terrain":[[above_yard,144]]}
        ])
        .to_string(),
    )
    .unwrap();
    files.load().unwrap()
}

/// The yard exposes the wall across a submap edge, but the next row is indoors.
/// Open both layers from the bench, reload, close them and try from the grass.
#[test]
fn a_saved_roof_keeps_the_bench_inside_the_window() {
    let save = shelter(-11, "t_curtains", "t_open_air");
    let mut w = start(&save);
    let bench = w.player();
    let window = bench.neighbor(Direction::North).unwrap();
    assert_eq!(w.map().at(bench).unwrap().furniture.unwrap().id, "f_bench");
    assert!(!w.map().inside(window));
    for id in ["t_window_domestic", "t_window_open"] {
        let before = w.elapsed_moves();
        assert_eq!(w.apply(Action::Open(Direction::North)), Outcome::Opened);
        assert_eq!(w.elapsed_moves() - before, 100);
        assert_eq!(w.map().at(window).unwrap().terrain.id, id);
    }
    let snapshot = w.snapshot().unwrap();
    let mut resumed = start(&save);
    resumed
        .restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    for id in ["t_window_domestic", "t_curtains"] {
        let before = resumed.elapsed_moves();
        assert_eq!(
            resumed.apply(Action::Close(Direction::North)),
            Outcome::Closed
        );
        assert_eq!(resumed.elapsed_moves() - before, 90);
        assert_eq!(resumed.map().at(window).unwrap().terrain.id, id);
    }
    assert_eq!(w.apply(Action::Step(Direction::North)), Outcome::Moved);
    assert_eq!(w.player(), window);
    assert_eq!(w.apply(Action::Step(Direction::North)), Outcome::Moved);
    assert_eq!(w.map().at(w.player()).unwrap().terrain.id, "t_grass");
    let before = w.elapsed_moves();
    assert_eq!(w.apply(Action::Close(Direction::South)), Outcome::Blocked);
    assert_eq!(w.elapsed_moves(), before);
}

/// A saved patch of open sky on the opposite side of the same boundary must
/// still block opening the curtains from outside, even on a bump.
#[test]
fn the_yard_side_of_an_imported_window_stays_latched() {
    let mut w = start(&shelter(-13, "t_curtains", "t_open_air"));
    for action in [
        Action::Open(Direction::South),
        Action::Step(Direction::South),
    ] {
        assert_eq!(w.apply(action), Outcome::Blocked);
        assert_eq!(w.elapsed_moves(), 0);
    }
}

/// BN can omit the upper submap. A gap next to a roofed floor must still put
/// the actor outside when the import has no cached answer for this submap.
#[test]
fn a_missing_ceiling_uses_the_neighboring_terrain() {
    let files = Files::new();
    files.map(&json!([{"version":30,"coordinates":[-1,-1,0],
        "terrain":[["t_floor",52],"t_grass","t_curtains",["t_floor",90]]}]));
    let mut w = start(&files.load().unwrap());
    assert_eq!(w.apply(Action::Open(Direction::North)), Outcome::Blocked);
    assert_eq!(w.elapsed_moves(), 0);
}

/// Existing imports could close ordinary doors and windows under an overhang.
/// Repeat those actions to guard the elapsed time of their saved games.
#[test]
fn earlier_closes_keep_their_cost_on_imported_maps() {
    for (opening, above_yard) in [
        ("t_door_o", "t_open_air"),
        ("t_window_open", "t_flat_roof"),
        ("t_window_domestic", "t_flat_roof"),
    ] {
        let mut w = start(&shelter(-11, opening, above_yard));
        assert_eq!(w.apply(Action::Close(Direction::North)), Outcome::Closed);
        assert_eq!(w.elapsed_moves(), 100, "{opening}");
    }
}
