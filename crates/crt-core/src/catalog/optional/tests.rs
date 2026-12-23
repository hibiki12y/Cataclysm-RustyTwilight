use std::fmt::Debug;

use serde_json::json;

use super::*;
use crate::{
    catalog::Sources, character::CharacterCatalog, community::CommunityCatalog,
    crafting::RecipeCatalog, vehicles::VehicleCatalog,
};

type Files = Vec<(PathBuf, Arc<DataFile>)>;

/// Build a catalog twice: from the projected records of split files, and from
/// complete JSON values. An error counts as a result as well.
fn both<T: Debug>(files: &[Files; 2], build: impl Fn(Layers) -> Result<T>) -> [String; 2] {
    files.clone().map(|base| {
        let extra = Vec::new();
        let files = DataFiles { base, extra };
        match build(Layers::Files(&files)) {
            Ok(catalog) => format!("{catalog:?}"),
            Err(e) => format!("error: {e:#}"),
        }
    })
}

fn split_and_whole(texts: impl IntoIterator<Item = (PathBuf, String)>) -> [Files; 2] {
    let mut files = [Files::new(), Files::new()];
    for (path, text) in texts {
        let split = DataFile::new(text.clone());
        assert!(matches!(split, DataFile::Split(_)), "{}", path.display());
        files[0].push((path.clone(), Arc::new(split)));
        files[1].push((path, Arc::new(DataFile::Whole(text))));
    }
    files
}

/// The catalogs decode only the members that they use, and usual records
/// straight from the text. With the data of the game they have to equal the
/// catalogs from complete values, or a checksum in a save would change.
#[test]
fn projected_records_give_the_same_catalogs() {
    let mut paths = Vec::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    collect_files(&root, &mut paths).unwrap();
    assert!(paths.windows(2).all(|pair| pair[0] < pair[1]));
    let texts = paths.into_iter().map(|path| {
        let text = read_data_file(&path).unwrap();
        (path, text)
    });
    let files = split_and_whole(texts);
    let same = |name: &str, [split, whole]: [String; 2]| {
        assert!(!split.starts_with("error"), "{name}: {split}");
        assert!(split == whole, "{name} catalogs differ");
    };
    same("recipe", both(&files, RecipeCatalog::load_layers));
    same("vehicle", both(&files, VehicleCatalog::load_layers));
    same("character", both(&files, CharacterCatalog::load_layers));
    let community = |data: Layers| CommunityCatalog::load_layers(data, None);
    let from_files = both(&files, community);
    // The item groups that the main catalog has already read replace those rows.
    let data = crate::Catalog::load(&root).unwrap();
    let shared = format!("{:?}", data.community_catalog().unwrap());
    assert!(shared == from_files[0], "shared item groups differ");
    same("community", from_files);
}

/// Forms that the typed readers leave to the general decoder, and records
/// with errors, must keep their meaning and their messages.
#[test]
fn unusual_records_keep_their_result_and_error() {
    let recipe = |extra: Value| {
        let mut row = json!({"type": "recipe", "result": "rock", "time": "1 m"});
        row.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        row
    };
    let rock = json!({"type": "GENERIC", "id": "rock"});
    let list = json!({"type": "requirement", "id": "stones", "components": [[["rock", 2]]]});
    let recipes = [
        json!({}),
        json!({"components": [[["rock", 1]], [["stones", 2, "LIST"]]]}),
        json!({"components": [[["rock", 1, "NO_RECOVER", "other"]], []]}),
        json!({"components": [[["rock", 0]]]}),
        json!({"components": [[["rock", -1]]]}),
        json!({"components": [[["rock"]]]}),
        json!({"components": [["rock"]]}),
        json!({"components": [["rock", 1]]}),
        json!({"components": {"rock": 1}}),
        json!({"components": [[["missing", 1, "LIST"]]]}),
        json!({"tools": ["rock"]}),
        json!({"tools": [["rock", ["rock", 5]], [["rock", -1]]]}),
        json!({"tools": [[["rock", 1.5]]]}),
        json!({"tools": null}),
        json!({"qualities": [{"id": "CUT", "level": 2}]}),
        json!({"qualities": [[{"id": "CUT"}, {"id": "SAW", "amount": 2}], []]}),
        json!({"qualities": [{"id": "CUT", "amount": 0}]}),
        json!({"qualities": [{"id": ""}]}),
        json!({"qualities": [{"level": 1}]}),
        json!({"qualities": {"id": "CUT"}}),
        json!({"using": [["stones", 3]], "components": [[["r\"ock", 1]]]}),
        json!({"copy-from": "rock"}),
    ];
    for extra in recipes {
        let text = json!([rock, list, recipe(extra)]).to_string();
        let files = split_and_whole([(PathBuf::from("recipes.json"), text.clone())]);
        let [split, whole] = both(&files, RecipeCatalog::load_layers);
        assert_eq!(split, whole, "{text}");
    }

    let part = json!({"type": "vehicle_part", "id": "frame", "name": "frame", "item": "rock"});
    let vehicles = [
        json!({"name": "cart", "parts": [{"x": 0, "y": 1, "part": "frame"}]}),
        json!({"name": {"str": "cart"}, "parts": [
            {"x": 0, "y": 0, "parts": ["frame", {"part": "frame", "fuel": "rock", "ammo": 3}]}
        ]}),
        json!({"name": "cart", "parts": [{"x": 0, "y": 0, "part": "frame", "parts": ["frame"]}]}),
        json!({"name": "cart", "parts": [{"x": 0, "y": 0}]}),
        json!({"name": "cart", "parts": [{"x": 0, "part": "frame"}]}),
        json!({"name": "cart", "parts": [{"x": 0, "y": 0, "parts": [{"fuel": "rock"}]}]}),
        json!({"name": "cart", "parts": [{"x": 0, "y": 0, "part": "missing"}]}),
        json!({"name": "cart", "parts": [{"x": 70000, "y": 0, "part": "frame"}]}),
        json!({"name": "cart", "parts": {}}),
        json!({"parts": [{"x": 0, "y": 0, "part": "frame"}]}),
        json!({"name": "cart", "parts": [[0, 0, "frame", null, null]]}),
        json!({"name": "cart", "parts": [[0, 0, null, null, ["frame"]]]}),
        json!({"name": "cart", "parts": [{"x": 0, "y": 0, "parts": [["frame", null]]}]}),
        json!({"name": "cart"}),
        json!({"name": "cart", "//": 1, "items": [{"x": 0}], "parts": [
            {"x": 0, "y": 0, "part": "frame", "fuel": "rock", "ammo": 7, "//": "full"},
            {"x": 0, "y": 1, "ammo": 1, "parts": ["frame", {"part": "frame", "ammo": 2, "x": 3}]},
        ]}),
    ];
    for mut vehicle in vehicles {
        vehicle["type"] = "vehicle".into();
        vehicle["id"] = "cart".into();
        let text = json!([rock, part, vehicle]).to_string();
        let files = split_and_whole([(PathBuf::from("vehicles.json"), text.clone())]);
        let [split, whole] = both(&files, VehicleCatalog::load_layers);
        assert_eq!(split, whole, "{text}");
    }
}

/// A number out of range or half a surrogate makes a file invalid, also in a
/// member that no rule reads. The typed readers skip such a member, so they
/// must not see the file. Damage a record of each kind and expect the error of
/// the JSON decoder. The same record without the damage has to load.
#[test]
fn damage_in_an_unused_member_is_reported() {
    let read = |text: String| {
        let mut sources = Sources {
            maps: Some(crate::MapLibrary::with_start_maps()),
            ..Sources::default()
        };
        sources.read(text, Path::new("data.json")).map(|_| ())
    };
    let special = r#""overmaps": [{"overmap": "a", "point": [0, 0, 0]}]"#;
    for (kind, body) in [
        ("item_group", r#""items": [["rock", 1]]"#),
        ("city_building", special),
        ("overmap_special", special),
    ] {
        let record = |comment: &str| {
            format!(r#"[{{"type": "{kind}", "id": "a", "//": {comment}, {body}}}]"#)
        };
        read(record("1e9")).unwrap();
        for (comment, message) in [
            ("1e999", "number out of range"),
            (r#""\ud800""#, "unexpected end of hex escape"),
        ] {
            let error = format!("{:#}", read(record(comment)).unwrap_err());
            assert!(error.starts_with("entry 1: "), "{kind}: {error}");
            assert!(error.contains(message), "{kind}: {error}");
        }
    }
}

fn rows(rows: Value) -> BTreeMap<String, Value> {
    serde_json::from_value(rows).unwrap()
}

/// A child can come before its parent in the table, and a chain has to be
/// filled from its complete end. Rows without a parent stay untouched.
#[test]
fn copies_are_resolved_from_the_parent_down() {
    let done = inherit(
        rows(json!({
            "a": {"id": "a", "copy-from": "b", "x": 1},
            "b": {"id": "b", "copy-from": "z", "y": 2},
            "c": {"id": "c", "copy-from": "b"},
            "z": {"id": "z", "x": 9, "y": 9, "z": 9},
        })),
        fill_missing,
    );
    let expected = rows(json!({
        "a": {"id": "a", "copy-from": "b", "x": 1, "y": 2, "z": 9},
        "b": {"id": "b", "copy-from": "z", "x": 9, "y": 2, "z": 9},
        "c": {"id": "c", "copy-from": "b", "x": 9, "y": 2, "z": 9},
        "z": {"id": "z", "x": 9, "y": 9, "z": 9},
    }));
    assert_eq!(done.unwrap(), expected);
}

/// Broken chains are reported with the id that a modder has to look for.
#[test]
fn broken_copies_name_the_record() {
    let error = |table| inherit(rows(table), fill_missing).unwrap_err().to_string();
    assert_eq!(
        error(json!({"a": {"copy-from": "b"}, "b": {"copy-from": "a"}})),
        "copy-from cycle at a"
    );
    assert_eq!(
        error(json!({"a": {"copy-from": "a"}})),
        "copy-from cycle at a"
    );
    assert_eq!(
        error(json!({"a": {"copy-from": "b"}})),
        "missing copy-from parent b"
    );
    assert_eq!(error(json!({"a": {"copy-from": 1}})), "invalid copy-from");
    assert_eq!(error(json!({"a": {"copy-from": "b"}, "b": 3})), "copying a");
}
