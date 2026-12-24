//! World options that change the rules of CRT. Each test edits only
//! `worldoptions.json` of the synthetic world, because BN gives no other
//! evidence for options that nobody changed in a native game.
use super::*;
use crt_core::Season;

fn write_options(f: &Files, rows: Value) {
    fs::write(f.0.join("worldoptions.json"), rows.to_string()).unwrap();
}

fn row(name: &str, value: &str) -> Value {
    json!({"name": name, "value": value})
}

fn load(rows: &[Value]) -> (BnSave, World<'static>) {
    let f = Files::new();
    actors(&f, json!([]));
    write_options(&f, json!(rows));
    let save = f.load().unwrap();
    let world = tactical(&save);
    (save, world)
}

fn options_of(save: &BnSave) -> Value {
    serde_json::to_value(save).unwrap()["missions"]["evolution"]["options"].clone()
}

/// A world with default values saves no option state, so checkpoints of
/// earlier releases read back unchanged. Only the changed values are kept
/// and they survive a snapshot taken after the files are gone.
#[test]
fn only_non_default_world_options_are_saved() {
    let (plain, _) = load(&[row("ROT_RATE", "1.00"), row("CONSTRUCTION_SCALING", "100")]);
    assert_eq!(options_of(&plain), Value::Null);
    let (save, world) = load(&[
        row("ROT_RATE", "0.50"),
        row("CRAFTING_SPEED_MULT", "200"),
        row("RAD_MUTATION", "false"),
    ]);
    assert_eq!(
        options_of(&save),
        json!({"rot": 50, "construction": 100, "crafting": 200, "eternal": null,
            "no_radiation_mutation": true})
    );
    let copy: BnSave = serde_json::from_value(serde_json::to_value(&save).unwrap()).unwrap();
    copy.validate().unwrap();
    assert_eq!(options_of(&copy), options_of(&save));
    let snapshot = world.snapshot().unwrap();
    let mut resumed = tactical(&copy);
    resumed
        .restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
}

/// CRAFTING_SPEED_MULT and CONSTRUCTION_SCALING divide or multiply the time of
/// a job, and zero makes it as short as the clock allows.
#[test]
fn crafting_and_construction_times_follow_their_options() {
    let (_, plain) = load(&[]);
    assert_eq!(
        (plain.craft_time(1000), plain.construction_time(1000)),
        (1000, 1000)
    );
    for (setting, moves) in [("50", 500), ("200", 2000), ("0", 1)] {
        let (_, w) = load(&[
            row("CRAFTING_SPEED_MULT", setting),
            row("CONSTRUCTION_SCALING", setting),
        ]);
        assert_eq!(
            (w.craft_time(1000), w.construction_time(1000)),
            (moves, moves)
        );
    }
}

/// SEASON_LENGTH moves the seasons, and ETERNAL_SEASON stops them at the
/// initial season of the save. The same save without the options keeps the
/// 30-day seasons of earlier releases.
#[test]
fn season_options_change_the_calendar() {
    let f = Files::new();
    edit_native(&f, "test.sav", |s| s["initial_season"] = json!(2));
    let day = 24 * 3600 * u64::from(crt_core::MOVES_PER_TURN);
    let seasons =
        |save: &BnSave| [0, 20, 40, 200, 1000].map(|days| save.calendar().at(days * day).season);
    let plain = f.load().unwrap();
    assert_eq!(plain.calendar().season_days(), 30);
    write_options(&f, json!([row("SEASON_LENGTH", "14")]));
    let short = f.load().unwrap();
    assert_eq!(short.calendar().season_days(), 14);
    assert_ne!(seasons(&short), seasons(&plain));
    write_options(&f, json!([row("ETERNAL_SEASON", "true")]));
    let eternal = f.load().unwrap();
    assert_eq!(seasons(&eternal), [Season::Autumn; 5]);
    assert!(seasons(&plain).contains(&Season::Spring));
}

/// Settings that CRT reads and does not play give one notice, but only when
/// they differ from the default.
#[test]
fn unplayed_options_warn_only_when_changed() {
    let notice = |save: &BnSave| {
        save.warnings()
            .iter()
            .filter(|w| w.starts_with("The world option"))
            .cloned()
            .collect::<Vec<_>>()
    };
    let (plain, _) = load(&[row("SPAWN_DENSITY", "1.00"), row("ROT_RATE", "2.00")]);
    assert!(notice(&plain).is_empty());
    let (save, _) = load(&[row("SPAWN_DENSITY", "3.00"), row("ROT_RATE", "2.00")]);
    assert_eq!(
        notice(&save),
        ["The world option SPAWN_DENSITY is read, but it has no effect here."]
    );
}

/// ROT_RATE scales the rot of food and its remaining time, and zero stops it.
#[test]
fn rot_rate_scales_food_spoilage() {
    let hour = |rate: &str| {
        let (save, mut w) = load(&[row("ROT_RATE", rate)]);
        w.enable_environment(save.calendar(), 42).unwrap();
        w.enable_food_temperature().unwrap();
        let spot = w.player();
        let id = w
            .place_single_by_id(
                Point {
                    x: spot.x + 1,
                    ..spot
                },
                "pear",
            )
            .unwrap();
        let t = w.food(id).unwrap().temperature.unwrap();
        w.advance_time(3600 * 100).unwrap();
        (t.rot_per_hour, w.food(id).unwrap().age_seconds)
    };
    let (rate, age) = hour("1.00");
    assert!(rate > 0);
    let (fast, fast_age) = hour("2.00");
    assert_eq!(fast, rate * 2);
    // Each side truncates its own seconds.
    assert!(fast_age.abs_diff(age * 2) <= 1);
    assert_eq!(hour("0.00"), (0, 0));
}
