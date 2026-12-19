use super::*;

fn exposed(raw: &Value, seed: u64, terrain: &str) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":["...."],"fill_ter":terrain
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap();
    w.set_manual_pickup(true);
    setup_patient(raw, seed, w)
}

/// A cough on the first turn in haze spends stamina after that turn's
/// recovery. A two-second action must leave the same stamina as separate
/// seconds, even when the survivor starts at the stamina cap.
#[test]
fn fungal_first_haze_cough_recovers_stamina_once_per_second() {
    let mut raw = patient(0, 0, &[]);
    let rules = data().stamina_rules();
    raw["player"]["stamina"] = json!(rules.maximum);
    raw["player"]["speed"] = json!(50);
    let start = exposed(&raw, 1579, "t_floor");
    let mut all = start.clone();
    all.add_field(all.player(), FungalHaze, 1).unwrap();
    let mut split = all.clone();
    assert_eq!(all.elapsed_cost(100), 200);
    assert_eq!(all.apply(Action::Wait), Outcome::Waited);
    let elapsed = all.elapsed_moves();
    assert!(elapsed > 200);
    split.advance_time(99).unwrap();
    let mut split = resume(&start, &split);
    split.advance_time(1).unwrap();
    assert_eq!(
        split.needs().unwrap().infestation.unwrap().last_cough_turn,
        1
    );
    assert_eq!(
        split.survivor().unwrap().stamina,
        rules.maximum - rules.maximum / 20
    );
    split.advance_time((elapsed - 100) as u32).unwrap();
    let expected = rules.maximum - rules.maximum / 20 + (elapsed as u32 / 100 - 1) * rules.regen;
    assert_eq!(split.survivor().unwrap().stamina, expected);
    assert_eq!(all.survivor().unwrap().stamina, expected);
    assert_eq!(all.fungal_infection(), split.fungal_infection());
    resume(&start, &all);
}

/// Compare each stage-two symptom alone with a turn where both fire.
/// BN charges both torso hits but emesis sets the remaining delay to
/// 200 moves. It does not trigger the ordinary stomach-emptying effect.
#[test]
fn fungal_stage_two_emesis_replaces_same_turn_spasm_delay() {
    for (seed, damage, severity, delay) in [
        (6998, 5, 0, 100),
        (6920, 1, 6, 200),
        (13_140_439, 6, 3, 200),
    ] {
        let start = exposed(&patient(3602, 2, &[]), seed, "t_floor");
        let base = start.elapsed_cost(100);
        let mut clock = start.clone();
        clock.advance_time(base).unwrap();
        let expected = u64::from(base + clock.elapsed_cost(delay));
        let mut w = start.clone();
        assert_eq!(w.apply(Action::Wait), Outcome::Waited);
        let n = w.needs().unwrap();
        assert_eq!(
            w.injuries().unwrap().part(BodyPart::Torso).hp,
            84 - damage,
            "seed {seed}"
        );
        assert_eq!(n.stored_kcal, 17500 - 10 * severity);
        assert_eq!(n.thirst, 30 + severity);
        assert_eq!(n.infestation.unwrap().last_vomit_turn, 0);
        assert_eq!(w.elapsed_moves(), expected, "seed {seed}");
        let copy = resume(&start, &w);
        stage(&copy, 3602 + (expected / 100) as u32, 2);
    }
}

/// On a fungal bed the permanent infection no longer causes nausea.
/// Elsewhere each new episode adds five minutes up to the 15-minute cap.
#[test]
fn fungal_stage_three_nausea_respects_the_floor_and_duration_cap() {
    for (floor, prior, expected) in [
        ("t_floor", 0, 299),
        ("t_floor", 1, 300),
        ("t_floor", 299, 598),
        ("t_floor", 300, 599),
        ("t_floor", 450, 749),
        ("t_floor", 600, 899),
        ("t_floor", 900, 899),
        ("t_floor", 860, 899),
        ("t_fungus", 0, 0),
        ("t_fungus", 450, 449),
    ] {
        let mut raw = patient(21602, 3, &[]);
        if prior > 0 {
            raw["player"]["effects"]["nausea"]["12"] = json!({
                "bp":12,"eff_type":"nausea","duration":prior,"intensity":1
            });
        }
        let start = exposed(&raw, 1224, floor);
        let mut w = start.clone();
        w.advance_time(100).unwrap();
        let copy = resume(&start, &w);
        stage(&copy, 21602, 3);
        assert_eq!(
            copy.needs().unwrap().infestation.unwrap().nausea_seconds,
            expected,
            "{floor} {prior}"
        );
    }
}

/// BN disallows both powders and tablets while submerged, even with
/// Water Sleep. Trying a dose must not spend power, medicine or time.
#[test]
fn fungal_submerged_treatments_keep_the_dose_and_clock() {
    for traits in [&[][..], &["WATERSLEEP"][..]] {
        let mut w = exposed(&patient(200, 1, traits), 29, "t_water_cube");
        w.enable_mobility(0).unwrap();
        assert!(w.oxygen().is_some());
        let before = bytes(&w);
        for name in ["antifungal", "fungicide"] {
            let id = item(&w, name);
            assert_eq!(w.consume_preview(id), Outcome::Blocked);
            assert!(w.after_consuming(id).is_none());
            assert_eq!(w.apply(Action::Consume(id)), Outcome::Blocked);
            assert_eq!(bytes(&w), before);
        }
    }
}

/// With food in the stomach these seeds roll 15, 25 and 35 out of
/// 120. Compare the old ceiling rule and the BN five-minute boundaries
/// one move after restoring a patient from the same original record.
#[test]
fn fungal_nausea_intensity_changes_at_exact_five_minute_intervals() {
    for (seconds, seed, current, legacy) in [
        (299, 133, false, false),
        (300, 133, true, false),
        (301, 133, true, true),
        (599, 67, false, false),
        (600, 67, true, false),
        (601, 67, true, true),
        (900, 82, false, false),
    ] {
        let mut raw = patient(0, 0, &[]);
        raw["player"]["stomach"]["calories"] = json!(80);
        raw["player"]["effects"]["nausea"]["12"] = json!({
            "bp":12, "eff_type":"nausea", "duration":seconds, "intensity":(1 + seconds / 300).min(3)
        });
        let source = BnSave::parse(&encoded(raw.clone()), data()).unwrap();
        let mut old = fresh();
        old.import_bn_save(&source).unwrap();
        for (mut start, expected) in [(game(&raw), current), (old, legacy)] {
            start.seed_combat(seed);
            let mut w = start.clone();
            w.advance_time(99).unwrap();
            let mut copy = resume(&start, &w);
            copy.advance_time(1).unwrap();
            let n = copy.needs().unwrap();
            assert_eq!(n.stomach_kcal == 0, expected, "duration {seconds}");
            assert_eq!(n.infestation.unwrap().last_vomit_turn, u64::from(expected));
        }
    }
}
