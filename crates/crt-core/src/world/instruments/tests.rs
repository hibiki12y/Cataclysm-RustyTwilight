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
    import_person(w, inv, json!({}));
}

fn import_person(w: &mut World<'static>, inv: Value, more: Value) {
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
    for (key, value) in more.as_object().unwrap() {
        root["player"][key] = value.clone();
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

/// What: an alarm that a deaf sleeper cannot hear rings again after ten
/// minutes, over a save, and the waking says that it was slept through. Why:
/// BN snoozes instead of dropping the alarm without a word. How: sleep past
/// the alarm with the DEAF trait, resume, then wake.
#[test]
fn a_deaf_sleeper_sleeps_through_and_hears_of_it() {
    let deaf = || {
        let mut w = world(Some(Wave::CURRENT));
        w.enable_senses(Calendar::default()).unwrap();
        let traits = json!({"mutations": {"DEAF": {}}});
        import_person(&mut w, json!([{"typeid": "wristwatch"}]), traits);
        assert!(w.is_deaf());
        w
    };
    let mut w = deaf();
    w.set_alarm(1).unwrap();
    w.needs.as_mut().unwrap().sleeping = true;
    let hour = 3_600 * MOVES_PER_TURN;
    while w.elapsed_moves() < u64::from(hour) {
        let left = u64::from(hour) - w.elapsed_moves();
        w.advance_time(left as u32).unwrap();
    }
    let snoozed = u64::from(hour) + u64::from(hour) / 6;
    assert_eq!(w.alarm_at(), Some(snoozed));
    assert!(w.needs.as_ref().unwrap().sleeping);
    assert!(
        w.heard_between(HOME, u64::from(hour), u64::from(hour) + 1)
            .iter()
            .any(|heard| heard.emitted == 70),
        "expected volume 70 alarm noise when deaf sleeper snoozes"
    );

    let mut resumed = deaf();
    resumed
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    resumed.drop_alarm_on_waking();
    let news = resumed.take_body_news();
    assert!(news.slept_through && !news.early, "{news:?}");
    assert_eq!(resumed.alarm_at(), None);
}

/// What: tampered `slept_through: true` without a scheduled alarm is refused
/// on both current and closed-gate saves, and resident `Needs::validate` also
/// rejects it. Why: `slept_through` is only meaningful behind an active snooze.
/// How: mutate a snapshot's `needs.slept_through` and test `restore_snapshot`
/// and `Needs::validate`.
#[test]
fn slept_through_without_alarm_and_on_residents_is_rejected() {
    let mut resident = crate::world::needs::Needs::new(7);
    resident.slept_through = true;
    assert!(resident.validate(84).is_err());

    let mut current = world(Some(Wave::CURRENT));
    import_items(&mut current, json!([{"typeid": "wristwatch"}]));
    let mut raw: Value = serde_json::to_value(current.snapshot().unwrap()).unwrap();
    raw["needs"]["slept_through"] = json!(true);
    let tampered: crate::WorldSnapshot = serde_json::from_value(raw.clone()).unwrap();
    let mut into = world(Some(Wave::CURRENT));
    import_items(&mut into, json!([{"typeid": "wristwatch"}]));
    assert!(into
        .restore_snapshot(&tampered, |_| unreachable!())
        .is_err());

    let mut old = world(Some(Wave::of_release("0.209.0").unwrap()));
    old.set_survivor(crate::Survivor::new(data())).unwrap();
    old.enable_injuries().unwrap();
    old.enable_needs().unwrap();
    raw["wave"] = serde_json::to_value(Wave::of_release("0.209.0").unwrap()).unwrap();
    let old_tampered: crate::WorldSnapshot = serde_json::from_value(raw).unwrap();
    assert!(old
        .restore_snapshot(&old_tampered, |_| unreachable!())
        .is_err());
}
