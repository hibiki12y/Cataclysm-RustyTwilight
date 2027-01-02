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

/// An earlier-wave save cannot carry non-default world options, while
/// removing the omitted default field keeps it valid.
#[test]
fn earlier_wave_rejects_non_default_world_options() {
    let (save, _) = load(&[row("ROT_RATE", "0.50")]);
    let mut raw = serde_json::to_value(&save).unwrap();
    rewind(&mut raw, "0.209.0");
    let old: BnSave = serde_json::from_value(raw.clone()).unwrap();
    assert!(old.validate().is_err());
    raw["missions"]["evolution"]
        .as_object_mut()
        .unwrap()
        .remove("options");
    let clean: BnSave = serde_json::from_value(raw).unwrap();
    clean.validate().unwrap();
}

/// Negative or out-of-range numeric world options fail load instead of
/// falling back to the default.
#[test]
fn negative_and_out_of_range_world_options_are_rejected() {
    for (name, value) in [
        ("ROT_RATE", "-1"),
        ("CONSTRUCTION_SCALING", "-1"),
        ("CRAFTING_SPEED_MULT", "-1"),
        ("CONSTRUCTION_SCALING", "1001"),
        ("CRAFTING_SPEED_MULT", "1001"),
    ] {
        let f = Files::new();
        actors(&f, json!([]));
        write_options(&f, json!([row(name, value)]));
        assert!(f.load().is_err(), "{name}={value} should be rejected");
    }
}

/// With ROT_RATE = 0 and no food temperature clock, a rotting corpse keeps
/// zero age after time passes and restores cleanly from a snapshot.
#[test]
fn zero_rot_rate_keeps_corpse_age_zero_across_restore() {
    let f = Files::new();
    actors(&f, json!([]));
    write_options(&f, json!([row("ROT_RATE", "0.00")]));
    let save = f.load().unwrap();
    let mut w = tactical(&save);
    w.enable_corpse_decay().unwrap();
    w.advance_time(3600 * crt_core::MOVES_PER_TURN).unwrap();
    let snapshot = w.snapshot().unwrap();
    let mut resumed = tactical(&save);
    resumed.enable_corpse_decay().unwrap();
    resumed
        .restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert!(resumed.corpses().all(|c| c.age_seconds.unwrap_or(0) == 0));
}

/// RANDOM_NPC and NPC_DENSITY of the world turn random residents on without a
/// start option, and no notice calls them dead. BN leaves them off.
#[test]
fn random_residents_follow_the_world_options() {
    let (off, mut world) = load(&[row("NPC_DENSITY", "24.00")]);
    assert_eq!(options_of(&off), Value::Null);
    world.start_random_npcs(false, 1).unwrap();
    assert!(!world.random_npcs_enabled());
    let (save, mut world) = load(&[row("RANDOM_NPC", "true"), row("NPC_DENSITY", "24.00")]);
    assert_eq!(options_of(&save)["random_npcs"], 24000);
    assert!(!save.warnings().iter().any(|w| w.contains("NPC_")));
    world.start_random_npcs(false, 1).unwrap();
    assert!(world.random_npcs_enabled() && !world.random_npcs_chosen());

    // Out-of-range NPC_DENSITY fails import.
    for bad in ["-1.00", "101.00"] {
        let f = Files::new();
        actors(&f, json!([]));
        write_options(
            &f,
            json!([row("RANDOM_NPC", "true"), row("NPC_DENSITY", bad)]),
        );
        assert!(f.load().is_err(), "{bad}");
    }

    // Tampered random_npcs > 100_000 and closed-gate 0.209.0 saves fail validate().
    let mut forged: Value = serde_json::to_value(&save).unwrap();
    forged["missions"]["evolution"]["options"]["random_npcs"] = json!(100_001);
    let parsed: crt_core::BnSave = serde_json::from_value(forged).unwrap();
    assert!(parsed.validate().is_err());

    let mut closed: Value = serde_json::to_value(&save).unwrap();
    closed["wave"] = json!(crt_core::Wave::of_release("0.209.0").unwrap());
    let parsed: crt_core::BnSave = serde_json::from_value(closed).unwrap();
    assert!(parsed.validate().is_err());
}

/// Saves with high or low `ROT_RATE` in `worldoptions.json` reload cleanly
/// after warm summer food aging, while tampered food `rot_delta` is rejected.
#[test]
fn rot_rate_saves_reload_and_reject_forged_food_age() {
    let summer = crt_core::Calendar::new(135, 14, 91).unwrap();
    let hour = 3600 * crt_core::MOVES_PER_TURN;
    let setup = |rate: &str| {
        let (save, mut w) = load(&[row("ROT_RATE", rate)]);
        w.enable_environment(summer, 42).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_hazard_fields().unwrap();
        w.enable_food_temperature().unwrap();
        (save, w)
    };
    let fresh = |save: &BnSave| {
        let mut w = tactical(save);
        w.enable_environment(summer, 42).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_hazard_fields().unwrap();
        w.enable_food_temperature().unwrap();
        w
    };

    // High ROT_RATE crosses unscaled HOT (21240): ambient summer weather at 10x,
    // and fire-heated food at 2x and 5x.
    for (rate, mult, with_fire) in [
        ("10.00", 10_i128, false),
        ("2.00", 2, true),
        ("5.00", 5, true),
    ] {
        let (save, mut w) = setup(rate);
        let spot = w.player();
        let at = Point {
            x: spot.x + 1,
            ..spot
        };
        let id = w.place_single_by_id(at, "pear").unwrap();
        if with_fire {
            w.add_field(
                Point {
                    x: spot.x + 2,
                    ..spot
                },
                crt_core::FieldKind::Fire,
                3,
            )
            .unwrap();
        }
        assert!(
            w.food(id).unwrap().temperature.unwrap().rot_per_hour > 21240,
            "ROT_RATE={rate} should exceed unscaled HOT (got {:?})",
            w.food(id).unwrap().temperature
        );
        w.advance_time(if with_fire { 600 } else { hour }).unwrap();
        let snap = w.snapshot().unwrap();
        let mut resumed = fresh(&save);
        resumed
            .restore_snapshot(&snap, |_| unreachable!())
            .unwrap_or_else(|e| panic!("ROT_RATE={rate} reload failed: {e:#}"));
        assert_eq!(resumed.food(id), w.food(id));

        let mut broken = serde_json::to_value(&snap).unwrap();
        let elapsed = i128::from(w.elapsed_moves());
        let pear = broken["zones"][0]["ground"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|entry| entry["object"]["id"] == json!(id))
            .unwrap();
        pear["object"]["rot_delta"] = json!(elapsed * (21240 * mult - 3600) + 1);
        let err = fresh(&save)
            .restore_snapshot(&serde_json::from_value(broken).unwrap(), |_| unreachable!())
            .unwrap_err();
        assert!(
            format!("{err:#}").contains("invalid temperature-adjusted food age"),
            "ROT_RATE={rate}: {err:#}"
        );
    }

    // Low and zero ROT_RATE keep both initial and newly placed food reloadable,
    // while still rejecting forged rot_delta above the clamped ceiling.
    for (rate, max_rate) in [("0.00", 3600_i128), ("0.10", 3600), ("0.50", 21240 / 2)] {
        let (save, mut w) = setup(rate);
        let spot = w.player();
        let at = Point {
            x: spot.x + 1,
            ..spot
        };
        let early = w.place_single_by_id(at, "pear").unwrap();
        w.advance_time(hour / 2).unwrap();
        let late = w.place_single_by_id(at, "pear").unwrap();
        w.advance_time(hour / 2).unwrap();
        let snap = w.snapshot().unwrap();
        let mut resumed = fresh(&save);
        resumed
            .restore_snapshot(&snap, |_| unreachable!())
            .unwrap_or_else(|e| panic!("ROT_RATE={rate} reload failed: {e:#}"));
        assert_eq!(resumed.food(early), w.food(early));
        assert_eq!(resumed.food(late), w.food(late));
        if rate == "0.00" {
            assert_eq!(resumed.food(early).unwrap().age_seconds, 0);
            assert_eq!(resumed.food(late).unwrap().age_seconds, 0);
        }

        let mut broken = serde_json::to_value(&snap).unwrap();
        let elapsed = i128::from(w.elapsed_moves());
        let pear = broken["zones"][0]["ground"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|entry| entry["object"]["id"] == json!(early))
            .unwrap();
        pear["object"]["rot_delta"] = json!(elapsed * (max_rate - 3600) + 1);
        let err = fresh(&save)
            .restore_snapshot(&serde_json::from_value(broken).unwrap(), |_| unreachable!())
            .unwrap_err();
        assert!(
            format!("{err:#}").contains("invalid temperature-adjusted food age"),
            "ROT_RATE={rate}: {err:#}"
        );
    }
}
