//! What the survivor remembered in BN. Every file below has the shape that
//! BN writes: `<player>.mm1/<x>.<y>.<z>.mmr` for the squares, `<player>.seen.<x>.<y>`
//! for the notes on an overmap, and `known_traps` in the character record.
//! The fixture survivor stands at -7,-7 and the first floor starts at -72,-72.
use super::*;
use crt_core::{OvermapNote, Visibility};

/// The player is `test`, the stem of `test.sav`.
const MM: &str = "test.mm1";
const ACS_VERTICAL: i64 = 4_194_424;
const ACS_HORIZONTAL: i64 = 4_194_417;

fn tile(symbol: i64) -> Value {
    json!(["", 0, 0, symbol])
}

/// A submap as BN writes it: runs of equal squares with their count.
fn submap(marks: &[(usize, usize, Value)]) -> Value {
    let mut squares = vec![tile(0); 144];
    for (x, y, run) in marks {
        squares[y * 12 + x] = run.clone();
    }
    let mut runs: Vec<Value> = Vec::new();
    let mut count = 0;
    for (i, square) in squares.iter().enumerate() {
        count += 1;
        if squares.get(i + 1) == Some(square) {
            continue;
        }
        let mut run = square.as_array().unwrap().clone();
        if count > 1 {
            run.push(json!(count));
        }
        runs.push(Value::Array(run));
        count = 0;
    }
    Value::Array(runs)
}

/// A region of 8×8 submaps, `null` where the survivor saw nothing.
fn region(marks: &[(usize, usize, Value)]) -> Value {
    let mut submaps = vec![Value::Null; 64];
    for (n, submap) in marks.iter().map(|(x, y, run)| (y * 8 + x, run)) {
        submaps[n] = submap.clone();
    }
    Value::Array(submaps)
}

fn put_region(files: &Files, name: &str, row: &Value) {
    fs::create_dir_all(files.0.join(MM)).unwrap();
    fs::write(files.0.join(MM).join(name), row.to_string()).unwrap();
}

fn layers(notes: &[(usize, Value)]) -> Value {
    let mut layers = vec![json!([]); 21];
    for (layer, note) in notes {
        layers[*layer].as_array_mut().unwrap().push(note.clone());
    }
    json!({"visible": [[[false, 32400]]], "notes": layers})
}

/// Two floors, the squares of each region that the survivor remembers, notes
/// in three of the four overmaps around him, and the traps that he knew.
fn remembering() -> Files {
    let files = native_column();
    let first = submap(&[
        (0, 0, tile(ACS_VERTICAL)),
        (1, 0, tile(ACS_HORIZONTAL)),
        (2, 0, json!(["f_chair", 0, 0, 0, "t_floor", 0, 0])),
        (3, 0, json!(["", 0, 0, 0, "t_grass", 0, 0])),
        (4, 0, json!(["no_such_thing", 0, 0, 0])),
    ]);
    // The survivor stands on this square: he sees it and BN's glyph is stale.
    let here = submap(&[(5, 5, tile('Z' as i64))]);
    put_region(
        &files,
        "-1.-1.0.mmr",
        &region(&[
            (2, 2, first),
            (7, 7, here),
            (0, 0, submap(&[(0, 0, tile('%' as i64))])),
        ]),
    );
    put_region(
        &files,
        "0.-1.0.mmr",
        &region(&[(0, 7, submap(&[(3, 7, tile('!' as i64))]))]),
    );
    put_region(
        &files,
        "-1.-1.-1.mmr",
        &region(&[(2, 2, submap(&[(1, 1, tile('*' as i64))]))]),
    );
    files.write(
        "test.seen.-1.-1",
        layers(&[
            (10, json!([177, 178, "cache", false, 0])),
            (9, json!([10, 10, "cellar stash", false, 0])),
        ]),
    );
    files.write(
        "test.seen.0.0",
        layers(&[(10, json!([1, 1, "zombies", true, 3]))]),
    );
    files.write(
        "test.seen.-1.0",
        layers(&[(10, json!([179, 0, "line\nbreak", false, 0]))]),
    );
    let mut top: Value = serde_json::from_slice(&fs::read(files.0.join(MAP)).unwrap()).unwrap();
    // Out of reach of the first look: the survivor searches five squares.
    top[0]["traps"] = json!([[11, 11, "tr_beartrap"], [11, 10, "tr_nailboard"]]);
    files.map(&top);
    let mut player: Value = serde_json::from_str(
        fs::read_to_string(files.0.join("test.sav"))
            .unwrap()
            .split_once('\n')
            .unwrap()
            .1,
    )
    .unwrap();
    player["player"]["known_traps"] = json!([
        {"x": -1, "y": -1, "z": 0, "trap": "tr_beartrap"},
        {"x": -1, "y": -3, "z": 0, "trap": "tr_beartrap"},
        {"x": -1, "y": -2, "z": 0, "trap": "tr_beartrap"},
        {"x": -1, "y": -1, "z": 0, "trap": "tr_nailboard"},
        {"x": 500, "y": 500, "z": 0, "trap": "tr_beartrap"},
        {"x": -2, "y": -2, "z": 0, "trap": "tr_no_such_trap"}
    ]);
    files.write("test.sav", player);
    files
}

fn glyph(id: &str) -> char {
    data().terrain(id).unwrap().symbol
}

/// A fresh campaign of the import with its senses and traps on.
fn campaign(save: &BnSave) -> World<'static> {
    let mut w = layered(save);
    w.enable_traps(81).unwrap();
    w
}

fn at(x: u16, y: u16) -> Point {
    Point { x, y }
}

/// Squares from regions on both sides of zero come back where BN had them,
/// whether BN stored a symbol, a line-drawing code or only the names of a
/// tile. The square in sight shows what is there now, and the squares that
/// the survivor never saw stay hidden.
#[test]
fn remembered_squares_return_to_their_places() {
    let files = remembering();
    let save = files.load().unwrap();
    drop(files);
    let w = campaign(&save);
    assert_eq!(w.remembered(at(0, 0)), Some('│'));
    assert_eq!(w.remembered(at(1, 0)), Some('─'));
    assert_eq!(
        w.remembered(at(2, 0)),
        data().furniture("f_chair").map(|f| f.symbol)
    );
    assert_eq!(w.remembered(at(3, 0)), Some(glyph("t_grass")));
    assert_eq!(w.remembered(at(4, 0)), None);
    // abs 3,-5 is 75,67 in this map, east of the floor of the room.
    assert_eq!(w.remembered(at(75, 67)), Some('!'));
    assert_eq!(w.visibility(at(75, 67)), Visibility::Remembered);
    assert_eq!(w.visibility(at(0, 0)), Visibility::Remembered);
    assert_eq!(w.visibility(at(10, 0)), Visibility::Unseen);
    assert_eq!(w.remembered(at(10, 0)), None);
    let here = w.player();
    assert_eq!(w.visibility(here), Visibility::Visible);
    assert_ne!(w.remembered(here), Some('Z'));
    assert!(w.remembered(here).is_some());
    // The square beyond the floors was not kept: three here, one in a region
    // of the other sign, one in the cellar, and the survivor's own.
    assert_eq!(save.world_info().unwrap()["memory"]["squares"], 7);
}

/// The other floor keeps its own memory until the survivor goes there.
#[test]
fn memory_of_another_floor_waits_for_its_zone() {
    use crt_core::overmap::Vertical;
    let files = remembering();
    let save = files.load().unwrap();
    drop(files);
    let mut w = campaign(&save);
    assert_eq!(w.remembered(at(1, 1)), None);
    w.travel_native(Vertical::Down).unwrap();
    assert_eq!(w.active_zone(), "bn/-1");
    assert_eq!(w.remembered(at(0, 0)), None);
    assert_eq!(w.remembered(at(1, 1)), Some('*'));
    w.travel_native(Vertical::Up).unwrap();
    assert_eq!(w.remembered(at(1, 1)), None);
    assert_eq!(w.remembered(at(0, 0)), Some('│'));
}

/// A note stays on its overmap square: the absolute square of BN, the
/// floor from the layer, notes on the layers below the ground and text that
/// spans lines. Only overmaps near the floors are read.
#[test]
fn notes_are_read_from_their_overmaps() {
    let files = remembering();
    let save = files.load().unwrap();
    drop(files);
    let w = campaign(&save);
    let note = |at: [i32; 3], text: &str, dangerous, radius| OvermapNote {
        at,
        text: text.into(),
        dangerous,
        radius,
    };
    assert_eq!(
        w.overmap_notes(),
        [
            note([-170, -170, -1], "cellar stash", false, 0),
            note([-3, -2, 0], "cache", false, 0),
            note([-1, 0, 0], "line\nbreak", false, 0),
            note([1, 1, 0], "zombies", true, 3),
        ]
    );
    assert_eq!(w.overmap_note([1, 1, 0]).unwrap().radius, 3);
    assert!(w.overmap_note([2, 1, 0]).is_none());
    assert_eq!(save.world_info().unwrap()["memory"]["notes"], 4);
}

/// A trap that the survivor knew shows at once. A trap that is gone, another
/// trap on its square, a square outside the map and a trap that no data
/// describes are ignored, and the import still succeeds.
#[test]
fn known_traps_show_from_the_start_and_vanished_ones_are_ignored() {
    let files = remembering();
    let save = files.load().unwrap();
    drop(files);
    assert!(save.warnings().iter().any(|w| w.contains("unknown kind")));
    assert_eq!(save.world_info().unwrap()["memory"]["traps"], 3);
    let w = campaign(&save);
    let known = w
        .known_traps()
        .map(|(p, trap)| (p, trap.id.clone()))
        .collect::<Vec<_>>();
    assert_eq!(known, [(at(71, 71), "tr_beartrap".to_owned())]);
    assert!(w.known_trap(at(71, 70)).is_none());
}

/// BN stores known traps by position, even under a plank. Import a covered
/// pit beside the survivor and lift the plank before any search can run.
#[test]
fn an_imported_pit_is_remembered_only_when_uncovered() {
    let files = native_column();
    let mut top = map();
    top[0]["terrain"] = json!([
        ["t_floor", 65],
        "t_stairs_down",
        "t_pit_covered",
        ["t_floor", 77]
    ]);
    files.map(&top);
    files.write(
        "test.sav",
        json!({"turn":43200, "player":{
            "id":1, "name":"Explorer", "abs_pos":[-7,-7,0],
            "str_max":8, "dex_max":8, "int_max":8, "per_max":8, "stamina":8000,
            "known_traps":[{"x":-6,"y":-7,"z":0,"trap":"tr_pit"}]
        }}),
    );
    let save = files.load().unwrap();
    drop(files);
    let mut w = campaign(&save);
    let east = at(66, 65);
    assert!(w.known_trap(east).is_none());
    let order = w
        .nearby_offers()
        .into_iter()
        .find(|offer| offer.job.id == "uncover_pit")
        .unwrap()
        .order;
    w.start_work("uncover_pit", order, u32::MAX).unwrap();
    assert_eq!(w.known_trap(east).unwrap().id, "tr_pit");
}

/// The restored game keeps the memory of the import without BN, and the
/// notes and traps do not depend on the world again.
#[test]
fn memory_survives_a_save() {
    let files = remembering();
    let save = files.load().unwrap();
    let saved = serde_json::to_vec(&save).unwrap();
    drop(files);
    let save: BnSave = serde_json::from_slice(&saved).unwrap();
    let w = campaign(&save);
    let value = saved_world(&w);
    let mut resumed = campaign(&save);
    resumed
        .restore_snapshot(&value, |_| unreachable!())
        .unwrap();
    assert_eq!(resumed.overmap_notes(), w.overmap_notes());
    assert_eq!(resumed.remembered(at(0, 0)), Some('│'));
    assert_eq!(resumed.remembered(at(75, 67)), Some('!'));
    assert_eq!(resumed.known_traps().count(), 1);
    assert_eq!(
        serde_json::to_value(resumed.snapshot().unwrap()).unwrap(),
        serde_json::to_value(&value).unwrap()
    );
}

fn saved_world(w: &World<'_>) -> crt_core::WorldSnapshot {
    w.snapshot().unwrap()
}

/// A world without any memory file imports as before: nothing is added to
/// the save, no note exists, and the traps wait to be found.
#[test]
fn missing_files_import_cleanly_and_leave_the_save_unchanged() {
    let files = native_column();
    let save = files.load().unwrap();
    drop(files);
    let value = serde_json::to_value(&save).unwrap();
    assert!(value.get("memory").is_none());
    assert!(save.world_info().unwrap().get("memory").is_none());
    let w = campaign(&save);
    assert!(w.overmap_notes().is_empty());
    assert_eq!(w.known_traps().count(), 0);
    assert_eq!(w.remembered(at(0, 0)), None);
    let snapshot = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert!(!snapshot.to_string().contains("\"notes\""));
}

/// BN skips a region that it cannot read, so does the import. It says so.
#[test]
fn a_damaged_file_is_left_out_with_a_warning() {
    let files = remembering();
    fs::write(files.0.join(MM).join("-1.-1.0.mmr"), "[[1,2").unwrap();
    files.write("test.seen.0.0", json!({"notes": "wrong"}));
    let save = files.load().unwrap();
    drop(files);
    assert!(save
        .warnings()
        .iter()
        .any(|w| w.contains("remembered squares")));
    assert!(save.warnings().iter().any(|w| w.contains("overmap notes")));
    let w = campaign(&save);
    assert_eq!(w.remembered(at(0, 0)), None);
    assert_eq!(w.remembered(at(75, 67)), Some('!'));
    assert_eq!(w.overmap_notes().len(), 3);
}

/// A region whose submaps do not add up to 144 squares is damaged too.
#[test]
fn runs_must_cover_the_submap() {
    let files = remembering();
    let mut short = submap(&[]);
    short.as_array_mut().unwrap()[0][4] = json!(100);
    put_region(&files, "0.-1.0.mmr", &region(&[(0, 7, short)]));
    let save = files.load().unwrap();
    assert!(save
        .warnings()
        .iter()
        .any(|w| w.contains("remembered squares")));
}

/// An edited import must not carry squares beyond its floors, notes of a
/// longer text than BN allows, or memory from before the rules.
#[test]
fn forged_memory_is_rejected() {
    let files = remembering();
    let save = files.load().unwrap();
    drop(files);
    let value = serde_json::to_value(&save).unwrap();
    let load = |edit: &dyn Fn(&mut Value)| {
        let mut value = value.clone();
        edit(&mut value);
        serde_json::from_value::<BnSave>(value).and_then(|s| {
            s.validate()
                .map(|_| ())
                .map_err(|e| serde::de::Error::custom(e.to_string()))
        })
    };
    assert!(load(&|_| {}).is_ok());
    assert!(load(&|v| v["memory"]["runs"][0]["at"] = json!([9000, 0, 0])).is_err());
    assert!(load(&|v| v["memory"]["runs"][0]["glyphs"] = json!("")).is_err());
    assert!(load(&|v| v["memory"]["runs"][0]["glyphs"] = json!("\u{7}")).is_err());
    assert!(load(&|v| v["memory"]["notes"][0]["text"] = json!("x".repeat(5000))).is_err());
    assert!(load(&|v| v["memory"]["notes"].as_array_mut().unwrap().reverse()).is_err());
    assert!(load(&|v| v["memory"]["traps"][0]["at"] = json!([9000, 0, 0])).is_err());
    assert!(load(&|v| v["memory"]["traps"][0]["id"] = json!("")).is_err());
    assert!(load(&|v| v["memory"]["extra"] = json!(1)).is_err());
    let mut older = value.clone();
    rewind(&mut older, "0.209.0");
    assert!(serde_json::from_value::<BnSave>(older).map_or(true, |s| s.validate().is_err()));
}

/// A database world keeps the same records in `<player>.sqlite3`, under the
/// names that BN gives them there. The import must read them from it
/// without writing to it, and give the same memory as the files.
#[cfg(feature = "bn-sqlite")]
#[test]
fn a_database_world_reads_the_memory_from_the_player_database() {
    use rusqlite::{params, Connection};
    let f = remembering();
    let expected = serde_json::to_value(f.load().unwrap()).unwrap();
    assert!(expected.get("memory").is_some());
    let table = "CREATE TABLE files(path TEXT PRIMARY KEY,compression TEXT,data BLOB);";
    let map_db = Connection::open(f.0.join("map.sqlite3")).unwrap();
    map_db.execute_batch(table).unwrap();
    for name in [MAP, "maps/-1.-1.-1/-1.-1.-1.map", "o.-1.-1"] {
        map_db
            .execute(
                "INSERT INTO files VALUES (?1,NULL,?2)",
                params![name, fs::read(f.0.join(name)).unwrap()],
            )
            .unwrap();
    }
    drop(map_db);
    let player_db = Connection::open(f.0.join("test.sqlite3")).unwrap();
    player_db.execute_batch(table).unwrap();
    let mut records = fs::read_dir(f.0.join(MM))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect::<Vec<_>>();
    records.extend(["-1.-1", "0.0", "-1.0"].map(|at| format!("test.seen.{at}")));
    for name in records {
        let (key, path) = match name.strip_prefix("test") {
            Some(rest) => (rest.to_owned(), f.0.join(&name)),
            None => (name.clone(), f.0.join(MM).join(&name)),
        };
        player_db
            .execute(
                "INSERT INTO files VALUES (?1,NULL,?2)",
                params![key, fs::read(path).unwrap()],
            )
            .unwrap();
    }
    drop(player_db);
    fs::remove_dir_all(f.0.join(MM)).unwrap();
    fs::remove_dir_all(f.0.join("maps")).unwrap();
    for name in [
        "o.-1.-1",
        "test.seen.-1.-1",
        "test.seen.0.0",
        "test.seen.-1.0",
    ] {
        fs::remove_file(f.0.join(name)).unwrap();
    }
    let before = fs::read(f.0.join("test.sqlite3")).unwrap();
    let loaded = serde_json::to_value(f.load().unwrap()).unwrap();
    assert_eq!(loaded["memory"], expected["memory"]);
    assert_eq!(fs::read(f.0.join("test.sqlite3")).unwrap(), before);
}
