//! Reduced submaps with the variables that the native capture tile_vars
//! holds. BN keeps one set of named texts for the furniture of a square and
//! another for its terrain, each in a flat list for the whole submap.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

type Variables = BTreeMap<String, String>;
/// How a test spoils a normalized import, and the expected error.
type Damage = (fn(&mut Value), &'static str);

const CELLAR: &str = "maps/-1.-1.-1/-1.-1.-1.map";

fn vars(row: Value) -> Variables {
    serde_json::from_value(row).unwrap()
}

/// The cooker while it works on meat_cooked, as BN saved it.
fn cooker() -> Value {
    json!({"ACTIVE":"true", "BATCHCOUNT":"1",
        "CATEGORYIDS":"[ \"CSC_FOOD_MEAT\", \"CSC_FOOD_VEGGI\", \"CSC_FOOD_PASTA\" ]",
        "CHARGE_PER_MIN":"7", "CHARGE_START":"10", "COOKTIME":"900",
        "PAID_PER_MIN":"10.000000000000000", "RECIPE":"meat_cooked",
        "RESULT":"meat_cooked", "STARTTIME":"43200"})
}

fn odd_texts() -> Value {
    json!({"empty":"", "key with space":" padded ",
        "quoted":"He wrote \"no\".\\\nThen he left.", "unicode":"caf\u{e9} \u{bb38}"})
}

/// Four submaps around the point where they meet at (-12, -12), and one more
/// in the cellar. The twins share a position in two different submaps.
fn labelled() -> Files {
    let files = native_column();
    let submap =
        |x: i32, y: i32| json!({"version":30,"coordinates":[x,y,0],"terrain":[["t_floor",144]]});
    let mut home: Value =
        serde_json::from_str(&fs::read_to_string(files.0.join(MAP)).unwrap()).unwrap();
    let paint = json!({"note":"table","tint_color_fg":"#c82828ff","tint_color_bg":"#0a141e80"});
    home[0]["furniture_vars"] =
        json!([[3, 7], {"twin":"east"}, [2, 2], paint, [2, 0], odd_texts()]);
    home[0]["terrain_vars"] = json!([[11, 11], {"corner":"last"},
        [2, 2], {"note":"floor","tint_color":"#c82828ff"}, [0, 0], {"corner":"first"}]);
    let mut west = submap(-2, -1);
    west["furniture_vars"] = json!([[3, 7], {"twin":"west"}]);
    let mut north = submap(-1, -2);
    north["furniture_vars"] = json!([[1, 10], {"label":"winter coats"}]);
    let mut corner = submap(-2, -2);
    corner["furniture"] = json!([[10, 10, "f_multicooker"]]);
    corner["furniture_vars"] = json!([[10, 10], cooker()]);
    // An empty set comes from a look at a square. BN does not save it.
    corner["terrain_vars"] = json!([[10, 10], {}]);
    for submap in [west, north, corner] {
        home.as_array_mut().unwrap().push(submap);
    }
    files.map(&home);
    edit_submaps(&files, CELLAR, |rows| {
        rows[0]["terrain_vars"] = json!([[2, 2], {"note":"cellar"}]);
    });
    files
}

fn edit_submaps(files: &Files, path: &str, edit: impl FnOnce(&mut Value)) {
    let path = files.0.join(path);
    let mut rows: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    edit(&mut rows);
    fs::write(path, rows.to_string()).unwrap();
}

/// Every record and its BN position, and the neighbours that have none.
fn check(save: &BnSave) {
    let paint = json!({"note":"table","tint_color_fg":"#c82828ff","tint_color_bg":"#0a141e80"});
    for (at, expected) in [
        ([-14, -14, 0], cooker()),
        ([-11, -14, 0], json!({"label":"winter coats"})),
        ([-10, -10, 0], paint),
        ([-10, -12, 0], odd_texts()),
        ([-21, -5, 0], json!({"twin":"west"})),
        ([-9, -5, 0], json!({"twin":"east"})),
    ] {
        assert_eq!(save.furniture_vars(at), Some(&vars(expected)), "{at:?}");
    }
    for (at, expected) in [
        (
            [-10, -10, 0],
            json!({"note":"floor","tint_color":"#c82828ff"}),
        ),
        ([-12, -12, 0], json!({"corner":"first"})),
        ([-1, -1, 0], json!({"corner":"last"})),
        ([-10, -10, -1], json!({"note":"cellar"})),
    ] {
        assert_eq!(save.terrain_vars(at), Some(&vars(expected)), "{at:?}");
    }
    for at in [[-14, -13, 0], [-14, -14, -1], [500, 500, 0], [-14, -14, 1]] {
        assert_eq!(save.furniture_vars(at), None, "{at:?}");
        assert_eq!(save.terrain_vars(at), None, "{at:?}");
    }
    assert_eq!(save.terrain_vars([-14, -14, 0]), None);
    assert_eq!(
        save.world_info().unwrap()["tile_vars"],
        json!({"furniture":6, "terrain":4})
    );
}

fn reload(save: &BnSave) -> BnSave {
    let save: BnSave = serde_json::from_slice(&serde_json::to_vec(save).unwrap()).unwrap();
    save.validate().unwrap();
    save
}

/// Each text must stay on its own square when BN is gone. Import two floors,
/// play for two and a half turns, save, resume from the saved import alone
/// and play on. A game without the break must end in the same world.
#[test]
fn tile_variables_keep_their_squares_through_a_resumed_game() {
    let files = labelled();
    let save = files.load().unwrap();
    drop(files);
    check(&save);
    let mut nonstop = layered(&save);
    nonstop.advance_time(250).unwrap();
    let middle = serde_json::to_vec(&nonstop.snapshot().unwrap()).unwrap();
    let resumed = reload(&save);
    check(&resumed);
    assert_eq!(
        serde_json::to_vec(&resumed).unwrap(),
        serde_json::to_vec(&save).unwrap()
    );
    let mut w = layered(&resumed);
    w.restore_snapshot(
        &serde_json::from_slice(&middle).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    for world in [&mut nonstop, &mut w] {
        world.advance_time(350).unwrap();
    }
    assert_eq!(
        serde_json::to_value(w.snapshot().unwrap()).unwrap(),
        serde_json::to_value(nonstop.snapshot().unwrap()).unwrap()
    );
}

/// BN writes the squares of a submap in the order of a hash table, which may
/// differ between two saves of one world. The import must not depend on it.
#[test]
fn the_order_of_the_native_list_does_not_matter() {
    let files = labelled();
    let first = serde_json::to_vec(&files.load().unwrap()).unwrap();
    edit_submaps(&files, MAP, |rows| {
        let list = rows[0]["terrain_vars"].as_array_mut().unwrap();
        list.rotate_left(2);
    });
    let again = serde_json::to_vec(&files.load().unwrap()).unwrap();
    assert_eq!(first, again);
}

/// A damaged list must stop the import and name the variables. Try positions
/// outside the submap, a square that comes twice, a list without its last
/// value and values that BN cannot read, for furniture and for terrain.
#[test]
fn malformed_tile_variables_are_rejected() {
    let files = Files::new();
    for list in ["furniture_vars", "terrain_vars"] {
        for (rows, error) in [
            (json!([[12, 0], {"a":"b"}]), "outside submap"),
            (json!([[0, 12], {"a":"b"}]), "outside submap"),
            (json!([[-1, 0], {"a":"b"}]), "variable position"),
            (json!([[1], {"a":"b"}]), "variable position"),
            (json!([[1, 1, 0], {"a":"b"}]), "variable position"),
            (
                json!([[1, 1], {"a":"b"}, [2, 1], {"a":"b"}, [1, 1], {"c":"d"}]),
                "duplicate BN tile variables",
            ),
            (json!([[1, 1], {}, [1, 1], {}]), "duplicate BN tile"),
            (json!([[1, 1], {"a":"b"}, [2, 1]]), "truncated BN tile"),
            (json!([[1, 1], {"a":7}]), "invalid BN tile variables"),
            (json!([[1, 1], ["a", "b"]]), "invalid BN tile variables"),
        ] {
            let mut input = map();
            input[0][list] = rows.clone();
            files.map(&input);
            let found = format!("{:#}", files.load().unwrap_err());
            assert!(found.contains(error), "{list} {rows}: {found}");
        }
    }
}

/// The texts of a whole world share one limit of 16 MiB, or they could fill
/// the memory. Long texts on two floors fit, and a third record passes the
/// limit. A line break needs two characters in a save and counts twice.
#[test]
fn overlong_tile_variables_are_rejected() {
    const EAST: &str = "maps/0.-1.0/0.-1.0.map";
    let files = native_column();
    fs::create_dir_all(files.0.join("maps/0.-1.0")).unwrap();
    let floor = json!([{"version":30,"coordinates":[0,-1,0],"terrain":[["t_floor",144]]}]);
    fs::write(files.0.join(EAST), floor.to_string()).unwrap();
    let write = |path: &str, text: String| {
        edit_submaps(&files, path, |rows| {
            rows[0]["terrain_vars"] = json!([[1, 1], {"note":text}]);
        });
    };
    let long = "x".repeat(6 << 20);
    write(MAP, long.clone());
    write(CELLAR, long.clone());
    let save = files.load().unwrap();
    assert_eq!(save.terrain_vars([-11, -11, 0]).unwrap()["note"], long);
    for text in [long, "\n".repeat(3 << 20)] {
        for path in [MAP, CELLAR, EAST] {
            write(path, text.clone());
        }
        let error = format!("{:#}", files.load().unwrap_err());
        assert!(error.contains("tile variables exceed 16 MiB"), "{error}");
    }
}

/// A checkpoint can be edited by hand. Spoil the normalized records in every
/// way the importer never writes them, and expect a refusal each time.
#[test]
fn damaged_tile_variables_in_a_checkpoint_are_rejected() {
    let good = serde_json::to_value(labelled().load().unwrap()).unwrap();
    let list = |raw: &Value| raw["nearby"]["extras"]["furniture_vars"].clone();
    assert_eq!(list(&good).as_array().unwrap().len(), 6);
    let damages: [Damage; 7] = [
        (
            // The square lies in the area, but BN never saved its submap.
            |raw| raw["nearby"]["extras"]["furniture_vars"][0][0] = json!({"x":0,"y":0}),
            "invalid or duplicate BN tile variables",
        ),
        (
            |raw| raw["nearby"]["extras"]["furniture_vars"][5][0] = json!({"x":120,"y":119}),
            "invalid or duplicate BN tile variables",
        ),
        (
            |raw| {
                let rows = &mut raw["nearby"]["extras"]["furniture_vars"];
                rows[1] = rows[0].clone();
            },
            "invalid or duplicate BN tile variables",
        ),
        (
            |raw| {
                let rows = &mut raw["nearby"]["extras"]["furniture_vars"];
                rows.as_array_mut().unwrap().swap(0, 1);
            },
            "invalid or duplicate BN tile variables",
        ),
        (
            |raw| raw["nearby"]["extras"]["terrain_vars"][0][1] = json!({}),
            "invalid or duplicate BN tile variables",
        ),
        (|raw| raw["nearby"]["extras"] = json!({}), "empty BN extras"),
        (
            |raw| {
                let note = &mut raw["nearby"]["extras"]["terrain_vars"][0][1]["corner"];
                *note = json!("x".repeat(16 << 20));
            },
            "The BN tile variables exceed 16 MiB",
        ),
    ];
    for (i, (spoil, error)) in damages.into_iter().enumerate() {
        let mut raw = good.clone();
        spoil(&mut raw);
        let save: BnSave = serde_json::from_value(raw).unwrap();
        let found = format!("{:#}", save.validate().unwrap_err());
        assert!(found.contains(error), "{i}: {found}");
    }
    for extras in [json!(null), json!({"scribbles":[]})] {
        let mut raw = good.clone();
        raw["nearby"]["extras"] = extras;
        assert!(serde_json::from_value::<BnSave>(raw).is_err());
    }
}

/// A world without variables must be saved as before, and an import of the
/// last release must load, report and save unchanged. That release could not
/// have written variables, so an old import that has some is refused.
#[test]
fn an_import_without_tile_variables_is_saved_as_before() {
    let files = Files::new();
    let plain = files.load().unwrap();
    let new = serde_json::to_value(&plain).unwrap();
    let mut input = map();
    input[0]["furniture_vars"] = json!([]);
    input[0]["terrain_vars"] = json!([[1, 1], {}]);
    files.map(&input);
    assert_eq!(serde_json::to_value(files.load().unwrap()).unwrap(), new);

    let mut raw = new;
    rewind(&mut raw, "0.208.0");
    let text = serde_json::to_string(&raw).unwrap();
    let old = reload(&serde_json::from_str(&text).unwrap());
    assert!(old.in_wave(1) && !old.in_wave(2));
    let again = serde_json::to_value(&old).unwrap();
    assert_eq!(again, raw);
    let keys =
        |row: &Value| -> BTreeSet<String> { row.as_object().unwrap().keys().cloned().collect() };
    assert_eq!(
        keys(&again["nearby"]),
        [
            "origin",
            "chunks",
            "conditions",
            "actors",
            "fleet",
            "ground"
        ]
        .map(String::from)
        .into()
    );
    let info = old.world_info().unwrap();
    assert!(info.get("tile_vars").is_none());
    assert_eq!(info, plain.world_info().unwrap());
    let mut w = start(&old);
    w.advance_time(100).unwrap();
    start(&old)
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();

    raw["nearby"]["extras"] = json!({"terrain_vars":[[{"x":61,"y":61}, {"note":"floor"}]]});
    let forged: BnSave = serde_json::from_value(raw).unwrap();
    let error = forged.validate().unwrap_err().to_string();
    assert!(error.contains("rules of wave 2"), "{error}");
}
