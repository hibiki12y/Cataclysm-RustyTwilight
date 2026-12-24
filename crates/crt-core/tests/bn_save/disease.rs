//! Exercise the live BN loader, medicine catalog, action clocks and snapshots.
use super::*;
use crt_core::{Action, Disease, Medicine, Outcome, Survivor};

fn patient(effects: &[(&str, u32)]) -> Value {
    let mut raw = fixture();
    let p = &mut raw["player"];
    p["inv"] = json!([]);
    for &(id, seconds) in effects {
        let bp = if matches!(id, "bite" | "infected") {
            4
        } else {
            12
        };
        p["effects"][id][bp.to_string()] = json!({
            "bp":bp,"eff_type":id,"duration":seconds,"intensity":1,"start_turn":300
        });
    }
    raw
}

fn start(raw: Value) -> World<'static> {
    let source = BnSave::parse(&encoded(raw), data()).unwrap();
    assert!(source.includes_disease_progression());
    let mut w = fresh();
    w.import_bn_save(&source).unwrap();
    w
}

fn clocks(w: &World<'_>) -> Disease {
    w.needs().unwrap().disease.unwrap()
}

fn age(w: &World<'_>) -> u32 {
    w.injuries().unwrap().part(BodyPart::ArmL).wound_seconds
}

fn pack(w: &World<'_>, name: &str) -> u64 {
    w.instances()
        .find(|it| w.item_id(it.kind) == name)
        .unwrap()
        .id
}

/// A 90,062 start puts the four-turn tick on the second elapsed second.
/// Check strongest-first fallback, split waits, sub-turn reload and expiry.
#[test]
fn simultaneous_doses_keep_separate_timers_and_calendar_phase() {
    let raw = patient(&[
        ("bite", 37),
        ("weak_antibiotic", 8),
        ("antibiotic", 4),
        ("strong_antibiotic", 2),
        ("recover", 9),
    ]);
    let mut w = start(raw.clone());
    let mut direct = w.clone();
    direct.advance_time(913).unwrap();
    w.advance_time(199).unwrap();
    assert_eq!(age(&w), 36);
    assert_eq!(clocks(&w).strong_antibiotic_seconds, 1);
    let mut r = start(raw);
    r.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    for (time, expected) in [
        (1, 35),
        (200, 35),
        (100, 35),
        (100, 36),
        (200, 36),
        (113, 37),
    ] {
        r.advance_time(time).unwrap();
        assert_eq!(age(&r), expected);
    }
    assert_eq!(clocks(&r), Disease::default());
    assert_eq!(bytes(&r), bytes(&direct));
}

/// An old bite crosses into infection before reversal. Resistance prevents
/// that transition, and a critically ill patient survives only until expiry.
#[test]
fn stage_transition_and_lethal_boundary_follow_bn_order() {
    let mut raw = patient(&[("bite", 21601), ("strong_antibiotic", 2)]);
    let mut w = start(raw.clone());
    w.advance_time(100).unwrap();
    assert!(w.injuries().unwrap().part(BodyPart::ArmL).infected);
    assert_eq!(age(&w), 1);
    w.advance_time(100).unwrap();
    assert_eq!(age(&w), 0);
    assert!(!w.injuries().unwrap().part(BodyPart::ArmL).infected);
    raw["player"]["traits"] = json!(["INFRESIST"]);
    let mut w = start(raw);
    w.advance_time(100).unwrap();
    assert!(w.injuries().unwrap().part(BodyPart::ArmL).bitten);
    assert_eq!(age(&w), 21600);
    let mut w = start(patient(&[("infected", 86401), ("antibiotic", 1)]));
    w.advance_time(199).unwrap();
    assert!(w.hp() > 0);
    assert_eq!(age(&w), 86401);
    assert_eq!(clocks(&w).antibiotic_seconds, 0);
    w.advance_time(1).unwrap();
    assert_eq!(w.hp(), 0);
}

/// Control the first injury draw to distinguish the health and recovery
/// modifiers. Natural recovery adds four times infection age to the timer.
#[test]
fn health_recent_infection_and_grade_change_the_recovery_roll() {
    let run = |effects: &[(&str, u32)], healthy, seed| {
        let mut raw = patient(effects);
        raw["player"]["healthy"] = json!(healthy);
        let mut w = start(raw);
        w.seed_combat(seed);
        w.advance_time(100).unwrap();
        w
    };
    // Draw 106 for a bite, then 94 on a separate seed.
    assert_eq!(age(&run(&[("bite", 10)], 0, 31980)), 11);
    assert_eq!(age(&run(&[("bite", 10)], 70, 31980)), 0);
    assert_eq!(age(&run(&[("bite", 10)], 0, 110183)), 0);
    assert_eq!(
        age(&run(&[("bite", 10), ("recover", 6 * 3600)], 0, 110183)),
        11
    );
    // A draw of 450 needs strong treatment. Weaker bonuses do not stack.
    for (drug, next) in [("antibiotic", 100), ("strong_antibiotic", 0)] {
        let w = run(
            &[
                ("infected", 100),
                ("recover", 13),
                ("weak_antibiotic", 20),
                (drug, 15),
            ],
            0,
            11494,
        );
        assert_eq!(age(&w), next);
        assert_eq!(clocks(&w).recover_seconds, if next == 0 { 412 } else { 12 });
    }
    let mut recovered = run(&[("infected", 100)], 0, 4629);
    assert_eq!(age(&recovered), 0);
    assert_eq!(clocks(&recovered).recover_seconds, 399);
    recovered.advance_time(39899).unwrap();
    assert_eq!(clocks(&recovered).recover_seconds, 1);
    recovered.advance_time(1).unwrap();
    assert_eq!(clocks(&recovered).recover_seconds, 0);
}

/// Parse the real string and object actions, consume an imported partial
/// pack, and prove a second dose adds to the first without replenishing it.
#[test]
fn medicine_preview_and_actions_share_the_same_pack_and_dose() {
    for (id, drug, health) in [
        ("weak_antibiotic", Medicine::WeakAntibiotic, -2),
        ("antibiotics", Medicine::Antibiotic, 0),
        ("strong_antibiotic", Medicine::StrongAntibiotic, -5),
    ] {
        let mut raw = patient(&[]);
        raw["player"]["inv"] = json!([{"typeid":id,"charges":2}]);
        let mut w = start(raw.clone());
        let item = pack(&w, id);
        let kind = w.instance(item).unwrap().kind;
        assert_eq!(w.medicine(kind), Some(drug));
        assert_eq!(w.food(item).unwrap().portions, 2);
        let before = bytes(&w);
        let preview = w.after_consuming(item).unwrap();
        assert_eq!(preview.health, health);
        let time = |d: Disease| match drug {
            Medicine::WeakAntibiotic => d.weak_antibiotic_seconds,
            Medicine::Antibiotic => d.antibiotic_seconds,
            Medicine::StrongAntibiotic => d.strong_antibiotic_seconds,
            _ => unreachable!(),
        };
        assert_eq!(time(preview.disease.unwrap()), 43200);
        assert_eq!(bytes(&w), before);
        assert_eq!(w.apply(Action::Consume(item)), Outcome::Consumed(kind));
        assert_eq!(w.food(item).unwrap().portions, 1);
        assert_eq!(w.needs().unwrap().health, health);
        assert_eq!(time(clocks(&w)), 43200 - (w.elapsed_moves() / 100) as u32);
        let mut r = start(raw);
        r.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        for g in [&mut r, &mut w] {
            assert_eq!(g.apply(Action::Consume(item)), Outcome::Consumed(kind));
            assert!(g.instance(item).is_none());
            assert_eq!(g.needs().unwrap().health, 2 * health);
            assert_eq!(time(clocks(g)), 86400 - (g.elapsed_moves() / 100) as u32);
        }
        assert_eq!(bytes(&r), bytes(&w));
    }
}

/// Imported food poisoning expires independently of permanent tapeworm.
/// A cure restores meal energy and causes pain only once, except for NOPAIN.
#[test]
fn poisoning_tapeworm_and_cure_affect_real_meals() {
    for painless in [false, true] {
        let mut raw = patient(&[("tapeworm", 1), ("foodpoison", 3)]);
        let p = &mut raw["player"];
        p["effects"]["tapeworm"]["12"]["permanent"] = json!(true);
        if painless {
            p["traits"] = json!(["NOPAIN"]);
        }
        p["inv"] = json!([{"typeid":"apple"},{"typeid":"antiparasitic","charges":2}]);
        let mut w = start(raw);
        let apple = pack(&w, "apple");
        let pills = pack(&w, "antiparasitic");
        assert_eq!(w.needs().unwrap().speed_penalty(), 20);
        w.advance_time(299).unwrap();
        assert_eq!(w.needs().unwrap().sickness_seconds, 1);
        w.advance_time(1).unwrap();
        assert_eq!(w.needs().unwrap().speed_penalty(), 0);
        assert_eq!(w.after_consuming(apple).unwrap().stomach_kcal, 47);
        assert!(!w.after_consuming(pills).unwrap().parasites);
        assert!(w.needs().unwrap().parasites);
        assert_eq!(w.injuries().unwrap().pain(), 0);
        assert!(matches!(
            w.apply(Action::Consume(pills)),
            Outcome::Consumed(_)
        ));
        let pain = w.injuries().unwrap().pain();
        assert!(if painless {
            pain == 0
        } else {
            (8..=24).contains(&pain)
        });
        assert!(!w.needs().unwrap().parasites);
        assert_eq!(w.needs().unwrap().health, -5);
        assert!(matches!(
            w.apply(Action::Consume(pills)),
            Outcome::Consumed(_)
        ));
        assert_eq!(w.injuries().unwrap().pain(), pain);
        assert!(matches!(
            w.apply(Action::ConsumeAnyway(apple)),
            Outcome::Consumed(_)
        ));
        assert_eq!(w.needs().unwrap().stomach_kcal, 95);
    }
}

/// Liquid cures use the selected vessel. Emptying it retains the bottle,
/// applies its contents' thirst change and removes the parasite once.
#[test]
fn antiparasitic_drinks_and_oil_preserve_the_physical_container() {
    for (name, thirst) in [("tea_bark", 65), ("mugwort_oil", 80)] {
        let mut raw = patient(&[("tapeworm", 1)]);
        raw["player"]["inv"] =
            json!([{"typeid":"bottle_plastic","contents":[{"typeid":name,"charges":1}]}]);
        let mut w = start(raw);
        let id = pack(&w, "bottle_plastic");
        let before = w.contents(id).unwrap();
        assert_eq!(w.food(id).unwrap().id, before.id);
        assert_eq!(w.medicine(before.kind), Some(Medicine::Antiparasitic));
        assert_eq!(w.after_consuming(id).unwrap().thirst, thirst);
        assert_eq!(w.apply(Action::Consume(id)), Outcome::Consumed(before.kind));
        assert_eq!(w.needs().unwrap().thirst, thirst);
        assert!(!w.needs().unwrap().parasites);
        assert!(w.instance(id).is_some() && w.contents(id).is_none());
    }
}

/// Both the raw and normalized forms must reject invalid clocks and slots.
/// Omitted timers on a genuine legacy import keep medicine disabled.
#[test]
fn disease_state_is_bounded_and_cannot_cross_a_legacy_snapshot() {
    let mut raw = patient(&[("antibiotic", 2), ("foodpoison", 10), ("recover", 8)]);
    raw["player"]["inv"] = json!([{"typeid":"antibiotics","charges":2}]);
    for (id, key, n) in [
        ("antibiotic", "permanent", json!(true)),
        ("foodpoison", "duration", json!(86401)),
        ("foodpoison", "intensity", json!(2)),
        ("recover", "duration", json!(-1)),
        ("recover", "intensity", json!(4)),
        ("antibiotic", "duration", json!(2147483648u32)),
    ] {
        let mut bad = raw.clone();
        bad["player"]["effects"][id]["12"][key] = n;
        assert!(BnSave::parse(&encoded(bad), data()).is_err(), "{id}.{key}");
    }
    let mut bad = raw.clone();
    bad["player"]["effects"]["antibiotic"] =
        json!({"4":{"bp":"arm_l","duration":10,"intensity":1,"eff_type":"antibiotic"}});
    assert!(BnSave::parse(&encoded(bad), data()).is_err());
    for flag in ["NO_INGEST", "INEDIBLE"] {
        let mut bad = raw.clone();
        bad["player"]["inv"][0]["item_tags"] = json!([flag]);
        assert!(BnSave::parse(&encoded(bad), data()).is_err());
    }
    let initial = BnSave::parse(&encoded(raw.clone()), data()).unwrap();
    let mut normalized = serde_json::to_value(initial).unwrap();
    for (path, n) in [
        ("/health", 201u32),
        ("/foodpoison", 86401),
        ("/phase", 1),
        ("/timers/recover_seconds", u32::MAX),
    ] {
        let mut bad = normalized.clone();
        *bad["actors"]["effects"]["illness"]
            .pointer_mut(path)
            .unwrap() = json!(n);
        let bad: BnSave = serde_json::from_value(bad).unwrap();
        assert!(bad.validate().is_err(), "{path}");
    }
    normalized["actors"]["effects"]
        .as_object_mut()
        .unwrap()
        .remove("illness");
    let mixed: BnSave = serde_json::from_value(normalized.clone()).unwrap();
    assert!(mixed.validate().is_err());
    // This revision predates the modifier table and its rule fingerprint.
    normalized["actors"]
        .as_object_mut()
        .unwrap()
        .remove("modifiers");
    let legacy: BnSave = serde_json::from_value(normalized).unwrap();
    let mut old = fresh();
    old.import_bn_save(&legacy).unwrap();
    assert!(!old.disease_progression_enabled());
    assert_eq!(
        old.consume_preview(pack(&old, "antibiotics")),
        Outcome::NotFood
    );
    let mut live = start(raw);
    let mut edited = serde_json::to_value(live.snapshot().unwrap()).unwrap();
    edited["needs"]["disease"]["antibiotic_seconds"] = json!(3);
    let edited = serde_json::from_value(edited).unwrap();
    assert!(live.restore_snapshot(&edited, |_| unreachable!()).is_err());
    let baseline = bytes(&live);
    for field in [
        "weak_antibiotic_seconds",
        "antibiotic_seconds",
        "strong_antibiotic_seconds",
        "recover_seconds",
    ] {
        let mut bad: Value = serde_json::from_slice(&baseline).unwrap();
        bad["needs"]["disease"][field] = json!(u32::MAX);
        let bad = serde_json::from_value(bad).unwrap();
        assert!(live.restore_snapshot(&bad, |_| unreachable!()).is_err());
        assert_eq!(baseline, bytes(&live));
    }
    let mut bad: Value = serde_json::from_slice(&baseline).unwrap();
    bad["needs"].as_object_mut().unwrap().remove("disease");
    let bad = serde_json::from_value(bad).unwrap();
    assert!(live.restore_snapshot(&bad, |_| unreachable!()).is_err());
    assert!(old
        .restore_snapshot(&live.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    assert!(live
        .restore_snapshot(&old.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    assert_eq!(baseline, bytes(&live));
}

fn med_catalog(action: Value, healthy: i32) -> Catalog {
    Catalog::from_json(&json!([
        {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["FLAT","TRANSPARENT"]},
        {"type":"COMESTIBLE","abstract":"dose","name":"tablet","comestible_type":"MED","charges":2,"healthy":healthy,"use_action":action,"volume":"2 ml","weight":"1 g"},
        {"type":"COMESTIBLE","id":"tablet","copy-from":"dose"},
        {"type":"COMESTIBLE","id":"forbidden","copy-from":"dose","flags":["NO_INGEST"]},
        {"type":"COMESTIBLE","id":"inedible","copy-from":"dose","flags":["INEDIBLE"]},
        {"type":"COMESTIBLE","id":"injection","copy-from":"dose","tool":"syringe"},
        {"type":"COMESTIBLE","id":"choices","copy-from":"dose","use_action":["ANTIBIOTIC","ANTIPARASITIC"]}
    ]).to_string()).unwrap()
}

fn clinic(d: &Catalog, modern: bool) -> World<'_> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(d).unwrap(), Point { x: 1, y: 0 }).unwrap();
    w.set_survivor(Survivor::new(d)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    if modern {
        w.enable_disease_progression().unwrap();
    }
    w
}

/// Inherited medicine rules stay bound after the last tablet is gone.
/// A different action or health value must leave legacy snapshots usable.
#[test]
fn inherited_actions_and_flags_are_checked_even_after_depletion() {
    let base = med_catalog(json!([{"type":"ANTIBIOTIC"}]), -2);
    let mut w = clinic(&base, true);
    for id in ["forbidden", "inedible", "choices", "injection"] {
        let item = w.place_single_by_id(Point { x: 0, y: 0 }, id).unwrap();
        assert_eq!(w.consume_preview(item), Outcome::NotFood);
    }
    let item = w
        .place_single_by_id(Point { x: 0, y: 0 }, "tablet")
        .unwrap();
    for _ in 0..2 {
        assert!(matches!(
            w.apply(Action::Consume(item)),
            Outcome::Consumed(_)
        ));
    }
    assert!(w.instance(item).is_none());
    assert_eq!(w.needs().unwrap().health, -4);
    assert!(clocks(&w).antibiotic_seconds > 86000);
    let saved = w.snapshot().unwrap();
    let old = clinic(&base, false).snapshot().unwrap();
    for alt in [
        med_catalog(json!("STRONG_ANTIBIOTIC"), -2),
        med_catalog(json!("ANTIBIOTIC"), -5),
    ] {
        assert!(clinic(&alt, true)
            .restore_snapshot(&saved, |_| unreachable!())
            .is_err());
        clinic(&alt, false)
            .restore_snapshot(&old, |_| unreachable!())
            .unwrap();
    }
}

/// A submerged survivor cannot spend a dose or advance time by trying it.
/// Use a real BN water cube so the production oxygen rules set the state.
#[test]
fn submerged_treatment_is_rejected_before_spending_the_dose() {
    let mut raw = patient(&[("tapeworm", 1)]);
    raw["player"]["inv"] = json!([{"typeid":"antiparasitic"},{"typeid":"antibiotics"}]);
    let source = BnSave::parse(&encoded(raw), data()).unwrap();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_water_cube"})).unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap();
    w.import_bn_save(&source).unwrap();
    w.enable_mobility(0).unwrap();
    assert!(w.oxygen().is_some());
    let before = bytes(&w);
    for id in ["antiparasitic", "antibiotics"] {
        let item = pack(&w, id);
        assert_eq!(w.consume_preview(item), Outcome::Blocked);
        assert!(w.after_consuming(item).is_none());
        assert_eq!(w.apply(Action::Consume(item)), Outcome::Blocked);
        assert_eq!(before, bytes(&w));
    }
}

/// An unwounded survivor may sleep across the last dose. Compare split
/// sleep against one request to cover the injury loop's early exit.
#[test]
fn sleep_advances_idle_disease_timers_on_the_shared_clock() {
    let mut w = start(patient(&[
        ("weak_antibiotic", 317),
        ("antibiotic", 301),
        ("recover", 600),
        ("foodpoison", 300),
    ]));
    let mut r = w.clone();
    w.sleep(30099).unwrap();
    assert_eq!(clocks(&w).antibiotic_seconds, 1);
    assert_eq!(w.needs().unwrap().sickness_seconds, 0);
    w.sleep(100).unwrap();
    r.sleep(30199).unwrap();
    assert_eq!(
        clocks(&w),
        Disease {
            weak_antibiotic_seconds: 16,
            recover_seconds: 299,
            ..Default::default()
        }
    );
    // The statistics count each waking: two sleeps here, one there.
    let rest = |w: &World<'_>| {
        let mut save = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let features = save["features"].as_object_mut().unwrap();
        features.remove("statistics").unwrap();
        save
    };
    assert_eq!(rest(&w), rest(&r));
}
