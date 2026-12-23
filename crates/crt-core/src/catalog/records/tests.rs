use std::path::Path;

use serde::Deserialize;
use serde_json::{value::RawValue, Value};

use super::Records;

/// The slow way that every loader used before the scanner.
fn decoded(text: &str) -> Vec<(String, String)> {
    let rows: Vec<&RawValue> = if text.trim_start().starts_with('[') {
        serde_json::from_str(text).unwrap()
    } else {
        vec![serde_json::from_str(text).unwrap()]
    };
    rows.iter()
        .map(|row| {
            let value: Value = serde_json::from_str(row.get()).unwrap();
            (
                value["type"].as_str().unwrap().to_owned(),
                row.get().to_owned(),
            )
        })
        .collect()
}

/// Every file of the checkout takes the fast way, and the scanner finds the
/// same records, kinds and members as `serde_json`. Rebuilding each record from
/// its members checks their positions.
#[test]
fn records_match_the_decoder() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let mut files = Vec::new();
    crate::catalog::collect_files(&root, &mut files).unwrap();
    assert!(files.len() > 1000);
    for path in files {
        let text = crate::catalog::read_data_file(&path).unwrap();
        let expected = decoded(&text);
        let file =
            Records::split(text).unwrap_or_else(|_| panic!("{} is not split", path.display()));
        assert_eq!(file.iter().len(), expected.len());
        for (record, (kind, text)) in file.iter().zip(expected) {
            assert_eq!((record.kind(), record.text()), (&*kind, &*text));
            let value = record.value().unwrap();
            assert_eq!(record.pick(|_| true).unwrap(), value);
            if kind == "mapgen" && value["object"].is_object() {
                assert_eq!(record.pick_inner(|_| true).unwrap(), value["object"]);
            }
        }
    }
}

/// Text that `serde_json` refuses, or that this scanner does not understand
/// completely, must reach the old decoder so that its errors stay the same.
#[test]
fn unusual_text_is_left_to_the_decoder() {
    let deep = format!(
        r#"{{"type":"a","v":{}{}}}"#,
        "[".repeat(100),
        "]".repeat(100)
    );
    for text in [
        "",
        " ",
        "[",
        "1",
        "[1]",
        "[{}]",
        r#"{"type":"a"} x"#,
        r#"[{"type":"a"},]"#,
        r#"[{"type":"a"}"#,
        r#"{"type":"a",}"#,
        r#"{"type":1}"#,
        r#"{"type":"a","type":"b"}"#,
        r#"{"type":"a\n"}"#,
        r#"{"typ\u0065":"a"}"#,
        r#"{"type":"a","v":01}"#,
        r#"{"type":"a","v":+1}"#,
        r#"{"type":"a","v":1.}"#,
        r#"{"type":"a","v":1e999}"#,
        r#"{"type":"a","v":-}"#,
        r#"{"type":"a","v":tru}"#,
        r#"{"type":"a","v":[1}}"#,
        r#"{"type":"a","v":{"b"}}"#,
        r#"{"type":"a","v":"\ud800"}"#,
        r#"{"type":"a","v":"\x"}"#,
        "{\"type\":\"a\",\"v\":\"tab\there\"}",
        "\u{feff}{\"type\":\"a\"}",
        &deep,
    ] {
        assert!(Records::split(String::from(text)).is_err(), "{text:?}");
    }
}

/// The last of several equal keys counts, as in a decoded object. This holds
/// for the map in "object" too, and only mapgen records have such a map.
#[test]
fn last_member_wins() {
    let text = r#"[ {"type":"mapgen","n":1,"object":{"a":1},"n":2,"object":{"b":2,"b":3}},
        {"object":{"a":1},"type":"other"} ]"#;
    let file = Records::split(String::from(text)).unwrap();
    let rows: Vec<_> = file.iter().collect();
    assert_eq!(rows[0].get("n"), Some("2"));
    assert_eq!(rows[0].inner("a"), None);
    assert_eq!(rows[0].inner("b"), Some("3"));
    assert_eq!(rows[1].inner("a"), None);
    assert_eq!(rows[1].get("object"), Some(r#"{"a":1}"#));
}

/// A pass over some types may not change the order of the file. The runs of
/// equal types only spare it a look at every record.
#[test]
fn chosen_types_keep_the_order_of_the_file() {
    let kinds = ["a", "a", "b", "c", "a", "b", "b"];
    let rows: Vec<_> = kinds
        .iter()
        .enumerate()
        .map(|(n, kind)| serde_json::json!({"type": kind, "n": n}))
        .collect();
    let file = Records::split(Value::Array(rows).to_string()).unwrap();
    let chosen = |kinds: &[&str]| {
        let numbers = file.of(kinds).map(|row| row.get("n").unwrap().to_owned());
        numbers.collect::<Vec<_>>().concat()
    };
    assert_eq!(chosen(&["a"]), "014");
    assert_eq!(chosen(&["b", "a"]), "012456");
    assert_eq!(chosen(&["c"]), "3");
    assert_eq!(chosen(&["d"]), "");
}

/// Terrain is decoded member by member. All forms that a field can have must
/// give the same result as the whole text, and a skipped member cannot fail.
#[test]
fn typed_records_equal_the_whole_text() {
    #[derive(Debug, Deserialize, PartialEq)]
    #[serde(rename_all = "lowercase")]
    enum Mode {
        Open,
        Locked(u8),
    }
    #[derive(Debug, Deserialize, PartialEq)]
    struct Id(String);
    #[derive(Debug, Deserialize, PartialEq)]
    struct Flat {
        cost: i32,
    }
    #[derive(Debug, Deserialize, PartialEq)]
    struct Site {
        id: Id,
        none: Option<u8>,
        some: Option<Vec<f64>>,
        missing: Option<bool>,
        modes: Vec<Mode>,
        mode: Mode,
        other: Mode,
        #[serde(flatten)]
        flat: Flat,
    }
    let text = r#"{"type": "terrain", "id": "a\"b", "none": null, "some": [1, -2.5],
        "modes": ["open", {"locked": 3}], "mode": "open", "other": {"locked": 1},
        "cost": -4, "description": {"str": "x"}}"#;
    let file = Records::split(String::from(text)).unwrap();
    let record = file.get(0).unwrap();
    let whole: Site = serde_json::from_str(text).unwrap();
    assert_eq!(record.typed::<Site>(|_| true).unwrap(), whole);
    assert_eq!(record.typed::<Site>(|k| k != "description").unwrap(), whole);
    // Without a required member the caller falls back to the text.
    assert!(record.typed::<Site>(|k| k != "cost").is_err());
}
