//! Unit tests for watch, thermometer and alarm clock rules (`ui-clock-alarm`).

use std::{path::Path, sync::OnceLock};

use serde_json::{json, Value};

use crate::{BnSave, BodyPart, Calendar, Catalog, MapSpec, Point, Wave, World, MOVES_PER_TURN};

const HOME: Point = Point { x: 3, y: 3 };

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn world(wave: Option<Wave>) -> World<'static> {
    let rows = vec![".......".to_owned(); 7];
    let spec: MapSpec =
        serde_json::from_value(json!({"rows": rows, "fill_ter": "t_dirt"})).unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), HOME).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w
}

fn import_items(w: &mut World<'static>, inv: Value) {
    let mut root = json!({
        "turn": 0,
        "player": {
            "name": "Tester",
            "str_max": 8, "dex_max": 8, "int_max": 8, "per_max": 8,
            "base_age": 25,
            "thirst": 0,
            "fatigue": 0,
            "stamina": 10_000,
            "stored_calories": 17_500,
            "worn": [{"typeid": "backpack"}],
            "inv": inv
        }
    });
    for part in BodyPart::MAIN {
        root["player"]["body"][part.id()] = json!({"hp_cur": 84, "hp_max": 84});
    }
    let save = BnSave::parse(&format!("# version 30\n{root}"), data()).unwrap();
    w.import_bn_save(&save).unwrap();
}

/// Without a watch or thermometer, the current wave hides exact time and
/// temperature, while earlier waves keep showing both.
#[test]
fn watch_and_thermometer_gate_exact_readings_by_wave() {
    let mut w = world(Some(Wave::CURRENT));
    import_items(&mut w, json!([]));
    assert!(!w.shows_exact_time());
    assert!(!w.shows_temperature());

    let reading = Calendar::default().at(0);
    assert_eq!(World::approx_time_label(reading, false), "Morning");
    assert_eq!(World::approx_time_label(reading, true), "아침");

    let mut with_watch = world(Some(Wave::CURRENT));
    import_items(&mut with_watch, json!([{"typeid": "wristwatch"}]));
    assert!(with_watch.shows_exact_time());
    assert!(!with_watch.shows_temperature());

    let mut with_therm = world(Some(Wave::CURRENT));
    import_items(&mut with_therm, json!([{"typeid": "thermometer"}]));
    assert!(!with_therm.shows_exact_time());
    assert!(with_therm.shows_temperature());

    let old = world(Some(Wave::of_release("0.209.0").unwrap()));
    assert!(old.shows_exact_time());
    assert!(old.shows_temperature());
}

/// Setting an alarm requires an `ALARMCLOCK` item, persists across snapshot
/// restore, rings at the scheduled time, and is omitted when unset and rejected
/// on earlier waves.
#[test]
fn alarm_persists_rings_and_rejects_earlier_wave() {
    let mut w = world(Some(Wave::CURRENT));
    import_items(&mut w, json!([{"typeid": "crowbar"}]));
    assert!(w.set_alarm(6).is_err());

    let mut empty = world(Some(Wave::CURRENT));
    import_items(&mut empty, json!([{"typeid": "wristwatch"}]));
    let empty_raw: Value = serde_json::to_value(empty.snapshot().unwrap()).unwrap();
    assert!(empty_raw.get("alarm_at").is_none());
    assert!(empty_raw["needs"].get("alarm_at").is_none());

    let at = empty.set_alarm(1).unwrap();
    assert_eq!(at, 3_600 * u64::from(MOVES_PER_TURN));
    assert!(!empty.alarm_rings());

    let snap = empty.snapshot().unwrap();
    let snap_raw: Value = serde_json::to_value(&snap).unwrap();
    assert_eq!(snap_raw["alarm_at"], json!(at));
    assert!(snap_raw["needs"].get("alarm_at").is_none());
    let mut resumed = world(Some(Wave::CURRENT));
    import_items(&mut resumed, json!([{"typeid": "wristwatch"}]));
    resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert_eq!(resumed.alarm_at(), Some(at));

    // Advancing past the alarm time fires check_alarm() inside advance_needs_part.
    resumed.advance_time(3_600 * MOVES_PER_TURN).unwrap();
    assert_eq!(resumed.alarm_at(), None);

    // Pre-wave world rejects tampered alarm_at.
    let mut old = world(Some(Wave::of_release("0.209.0").unwrap()));
    old.set_survivor(crate::Survivor::new(data())).unwrap();
    old.enable_injuries().unwrap();
    old.enable_needs().unwrap();
    let mut tampered: Value = serde_json::to_value(&snap).unwrap();
    tampered["wave"] = json!(2);
    let parsed: crate::WorldSnapshot = serde_json::from_value(tampered).unwrap();
    assert!(old.restore_snapshot(&parsed, |_| unreachable!()).is_err());
}

/// A sleeping survivor wakes when a due alarm fires during `advance_time`.
#[test]
fn sleeping_survivor_wakes_on_alarm() {
    let mut w = world(Some(Wave::CURRENT));
    import_items(&mut w, json!([{"typeid": "wristwatch"}]));
    w.set_alarm(1).unwrap();
    if let Some(needs) = &mut w.needs {
        needs.sleeping = true;
    }
    while w.elapsed_moves() < 3_600 * u64::from(MOVES_PER_TURN) {
        w.advance_time(3_600 * MOVES_PER_TURN).unwrap();
    }
    assert_eq!(w.alarm_at(), None);
    assert!(!w.needs.as_ref().unwrap().sleeping);
}
