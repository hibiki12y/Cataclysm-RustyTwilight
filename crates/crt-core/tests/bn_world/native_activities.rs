//! Every activity of a BN survivor that CRT does not resume is named.
use super::*;
use std::collections::BTreeSet;

/// The warnings of the dispatcher, without those of the seven readers.
pub(crate) fn notices(save: &BnSave) -> Vec<&str> {
    save.warnings()
        .iter()
        .map(String::as_str)
        .filter(|w| w.contains("BN activity ") || w.contains("BN activities "))
        .collect()
}

fn with_player(members: &[(&str, Value)]) -> Files {
    let files = Files::new();
    edit_native(&files, "test.sav", |s| {
        for (key, value) in members {
            s["player"][*key] = value.clone();
        }
    });
    files
}

fn survivor_only(files: &Files) -> BnSave {
    BnSave::load(&files.0.join("test.sav"), data()).unwrap()
}

fn set<'a>(rows: impl IntoIterator<Item = &'a str>) -> BTreeSet<&'a str> {
    rows.into_iter().collect()
}

fn row(id: &str) -> Value {
    json!({"type": id})
}

fn damaged(id: &str) -> Value {
    json!({"type": id, "moves_total": 1, "moves_left": 1})
}

fn unread() -> Files {
    let queue = [
        "ACT_DIG",
        "ACT_CHOP_TREE",
        "ACT_CHOP_TREE",
        "ACT_NULL",
        "ACT_FORAGE",
        "ACT_FORAGE",
    ];
    with_player(&[
        ("activity", json!({"type":"ACT_FORAGE","moves_left":100})),
        ("destination_activity", row("ACT_MULTIPLE_FARM")),
        ("backlog", json!(queue.map(row))),
    ])
}

/// Running, planned and queued activities that CRT cannot resume each get
/// one warning with the BN verb, also two with the same verb. Both kinds of
/// import must say so.
#[test]
fn each_unread_activity_is_named_once() {
    let files = unread();
    let expected = [
        "The BN activity in progress was omitted: foraging.",
        "The BN activity planned at a destination was omitted: farming.",
        "A suspended BN activity was omitted: digging.",
        "Suspended BN activity 2 was omitted: chopping down a tree.",
        "Suspended BN activity 3 was omitted: chopping down a tree.",
        "Suspended BN activity 5 was omitted: foraging.",
        "Suspended BN activity 6 was omitted: foraging.",
    ];
    for save in [files.load().unwrap(), survivor_only(&files)] {
        assert_eq!(notices(&save).len(), expected.len());
        assert_eq!(set(notices(&save)), set(expected));
    }
}

/// BN writes idle and cancelled rows that name nothing. A type of a mod
/// that is not loaded keeps its id, and an id that cannot be shown must not
/// refuse the save. BN writes a null actor_data for driving.
#[test]
fn idle_rows_and_strange_names() {
    let cancelled = json!({"type":"ACT_MIGRATION_CANCEL","moves_left":0});
    for idle in [row("ACT_NULL"), cancelled, json!({})] {
        let save = with_player(&[
            ("activity", idle.clone()),
            ("destination_activity", idle),
            ("backlog", json!([])),
        ])
        .load()
        .unwrap();
        assert!(notices(&save).is_empty());
    }
    assert!(notices(&Files::new().load().unwrap()).is_empty());
    let long = "X".repeat(65);
    let driving = json!({"type":"ACT_AUTODRIVE","moves_total":0,"moves_left":0,
        "actor":{"actor_type":"ACT_AUTODRIVE","actor_data":null}});
    for (activity, name) in [
        (row("ACT_OF_A_MOD"), "ACT_OF_A_MOD"),
        (row("ACT_\n"), "unnamed activity"),
        (row(&long), "unnamed activity"),
        (driving, "driving"),
    ] {
        let files = with_player(&[("activity", activity)]);
        let expected = format!("The BN activity in progress was omitted: {name}.");
        for save in [files.load().unwrap(), survivor_only(&files)] {
            assert_eq!(notices(&save), [expected.as_str()]);
        }
    }
}

const SEVEN: [(&str, &str, &str); 7] = [
    ("ACT_TRAIN", "lesson or a lesson", "training"),
    ("ACT_STUDY_SPELL", "spell study", "studying"),
    (
        "ACT_PLAY_WITH_PET",
        "pet play activity",
        "playing with your pet",
    ),
    (
        "ACT_TRAIN_PET",
        "pet training activity",
        "training your pet",
    ),
    ("ACT_MILK", "milking or shearing", "milking an animal"),
    ("ACT_SHEAR", "milking or shearing", "shearing an animal"),
    ("ACT_STASH", "pet stash activity", "stashing"),
];

fn warned(save: &BnSave, part: &str) -> usize {
    let warnings = save.warnings().iter();
    warnings.filter(|w| w.contains(part)).count()
}

/// The seven readers keep their own warnings for a damaged activity and
/// get no second one. A survivor-only import reads none of them, so it
/// names all seven.
#[test]
fn the_seven_readers_keep_their_warnings() {
    for (id, specific, verb) in SEVEN {
        let files = with_player(&[("activity", damaged(id))]);
        let world = files.load().unwrap();
        assert_eq!(warned(&world, specific), 1, "{id}");
        assert!(notices(&world).is_empty(), "{id}");
        let alone = survivor_only(&files);
        assert_eq!(warned(&alone, specific), 0, "{id}");
        let expected = format!("The BN activity in progress was omitted: {verb}.");
        assert_eq!(notices(&alone), [expected.as_str()]);
    }
    for (id, specific, _) in [SEVEN[0], SEVEN[2], SEVEN[3]] {
        let files = with_player(&[
            ("activity", row("ACT_NULL")),
            ("backlog", json!([damaged(id)])),
        ]);
        let save = files.load().unwrap();
        assert_eq!(warned(&save, specific), 1, "{id}");
        assert!(notices(&save).is_empty(), "{id}");
    }
}

/// A reader takes the running activity, or else the front of the queue.
/// Everything else is named: rows behind the front, the planned activity and
/// types that are read only while running. An idle row in front counts.
#[test]
fn only_the_front_of_the_queue_is_resumed() {
    let load = |current: Value, planned: Value, queue: Value| {
        with_player(&[
            ("activity", current),
            ("destination_activity", planned),
            ("backlog", queue),
        ])
        .load()
        .unwrap()
    };
    let idle = || row("ACT_NULL");
    let save = load(idle(), idle(), json!([row("ACT_FORAGE"), row("ACT_TRAIN")]));
    assert!(save.native_lesson().is_none());
    assert_eq!(
        set(notices(&save)),
        set([
            "A suspended BN activity was omitted: foraging.",
            "Suspended BN activity 2 was omitted: training."
        ])
    );
    let train = || damaged("ACT_TRAIN");
    let save = load(train(), idle(), json!([train()]));
    assert_eq!(warned(&save, "lesson or a lesson"), 1);
    assert_eq!(
        notices(&save),
        ["A suspended BN activity was omitted: training."]
    );
    for (id, specific, verb) in [SEVEN[1], SEVEN[6]] {
        let save = load(idle(), idle(), json!([damaged(id)]));
        assert_eq!(warned(&save, specific), 0);
        let expected = format!("A suspended BN activity was omitted: {verb}.");
        assert_eq!(notices(&save), [expected.as_str()]);
    }
    let save = load(idle(), idle(), json!([idle(), train()]));
    assert_eq!(warned(&save, "lesson or a lesson"), 0);
    assert_eq!(
        notices(&save),
        ["Suspended BN activity 2 was omitted: training."]
    );
    let save = load(idle(), train(), json!([train()]));
    assert_eq!(warned(&save, "lesson or a lesson"), 1);
    assert_eq!(
        notices(&save),
        ["The BN activity planned at a destination was omitted: training."]
    );
    // Both pet activities share one reader: the running one wins.
    for (current, queued) in [(SEVEN[2], SEVEN[3]), (SEVEN[3], SEVEN[2])] {
        let save = load(damaged(current.0), idle(), json!([damaged(queued.0)]));
        assert_eq!(warned(&save, current.1), 1);
        assert_eq!(warned(&save, queued.1), 0);
        let expected = format!("A suspended BN activity was omitted: {}.", queued.2);
        assert_eq!(notices(&save), [expected.as_str()]);
    }
}

/// A lesson that CRT resumes is imported and is not named as omitted,
/// whether it was running or suspended.
#[test]
fn a_resumed_lesson_is_not_named() {
    for paused in [false, true] {
        let files = crate::style_training::source();
        edit_native(&files, "test.sav", |s| {
            let work = json!({"type":"ACT_TRAIN","index":2,"actor":null,"name":"speech",
                "moves_total":8500,"moves_left":21,"values":[1],"position":0});
            let player = &mut s["player"];
            player["skills"]["speech"] = json!({"level":1,"exercise":73});
            if paused {
                player["activity"] = row("ACT_NULL");
                player["backlog"] = json!([work]);
            } else {
                player["activity"] = work;
            }
        });
        edit_native(&files, "o.-1.-1", |o| {
            o["npcs"][0]["skills"] = json!({"speech":{"level":5}});
        });
        let save = files.load().unwrap();
        assert_eq!(save.native_lesson().unwrap().paused, paused);
        assert!(notices(&save).is_empty());
    }
}

fn reload(save: &BnSave) -> BnSave {
    let bytes = serde_json::to_vec(save).unwrap();
    let copy: BnSave = serde_json::from_slice(&bytes).unwrap();
    copy.validate().unwrap();
    assert_eq!(serde_json::to_vec(&copy).unwrap(), bytes);
    assert_eq!(copy.warnings(), save.warnings());
    copy
}

/// The warnings are part of a saved import: they must load again byte for
/// byte, and the loaded import must still start a game.
#[test]
fn notices_survive_a_checkpoint() {
    let save = unread().load().unwrap();
    assert_eq!(notices(&save).len(), 7);
    start(&reload(&save));
}

/// A checkpoint has a size limit, so only 1024 queued rows are named one by
/// one and one sentence counts the rest.
#[test]
fn a_long_queue_still_fits_into_a_save() {
    let id = format!("ACT_{}", "X".repeat(60));
    for (rows, total) in [(1100, 1025), (1024, 1024)] {
        let queue = vec![row(&id); rows];
        let save = with_player(&[("backlog", json!(queue))]).load().unwrap();
        let found = set(notices(&save));
        assert_eq!(found.len(), total);
        let last = format!("Suspended BN activity 1024 was omitted: {id}.");
        assert!(found.contains(last.as_str()));
        assert_eq!(
            found.contains("Further suspended BN activities were omitted: 76."),
            rows == 1100
        );
        reload(&save);
    }
}

/// A campaign of an earlier release has its warnings already. Restoring it
/// never reads the BN file again, so it gains none.
#[test]
fn an_earlier_import_keeps_its_warnings() {
    let save = Files::new().load().unwrap();
    let mut value = serde_json::to_value(&save).unwrap();
    rewind(&mut value, "0.208.0");
    let old = "An unsupported BN spell study activity was omitted.";
    value["warnings"].as_array_mut().unwrap().push(json!(old));
    let stored: BTreeSet<String> = serde_json::from_value(value["warnings"].clone()).unwrap();
    let restored: BnSave = serde_json::from_value(value).unwrap();
    restored.validate().unwrap();
    assert_eq!(restored.warnings(), &stored);
    assert!(notices(&restored).is_empty());
}

/// Activity records were skipped before. A record that the small reader
/// cannot take must never refuse data that loaded until now.
#[test]
fn odd_activity_records_never_refuse_the_data() {
    let rows = [
        r#"{"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2}"#,
        r#"{"type":"activity_type","id":"ACT_A","verb":"baking","rest_amount":1e999}"#,
        r#"{"type":"activity_type","id":"ACT_B","verb":{"str":"rowing"}}"#,
        r#"{"type":"activity_type","id":"ACT_C"}"#,
        r#"{"type":"activity_type","id":"ACT_C","verb":"second"}"#,
        r#"{"type":"activity_type","id":7}"#,
        r#"{"type":"activity_type"}"#,
        r#"{"type":"activity_type","id":"ACT_D","verb":"\ud800"}"#,
    ];
    let data = Catalog::from_json(&format!("[{}]", rows.join(","))).unwrap();
    for (id, verb) in [
        ("ACT_A", Some("baking")),
        ("ACT_B", Some("rowing")),
        ("ACT_C", Some("ACT_C")),
        ("ACT_D", None),
    ] {
        assert_eq!(data.activity_verb(id), verb, "{id}");
    }
}
