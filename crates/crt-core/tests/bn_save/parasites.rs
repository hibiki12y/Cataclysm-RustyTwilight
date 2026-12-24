//! Drive native effects, actual foods and elapsed time through public APIs.
use super::*;
use crt_core::{crafting::RecipeCatalog, Action, Infestation, Outcome};

const ALL: [&str; 4] = ["tapeworm", "bloodworms", "brainworms", "paincysts"];

fn patient(effects: &[&str]) -> Value {
    let mut raw = fixture();
    let p = &mut raw["player"];
    p["inv"] = json!([{"typeid":"antiparasitic","charges":2},{"typeid":"apple"}]);
    for &id in effects {
        let duration = match id {
            "foodpoison" => 3600,
            "nausea" => 300,
            "cough_suppress" => 1,
            _ => 1,
        };
        p["effects"][id]["12"] = json!({"eff_type":id,"bp":12,"duration":duration,"intensity":1});
    }
    raw
}

fn start(raw: Value, seed: u64) -> World<'static> {
    open(BnSave::parse(&encoded(raw), data()).unwrap(), seed)
}

fn open(imported: BnSave, seed: u64) -> World<'static> {
    assert!(imported.includes_parasites());
    let mut w = fresh();
    w.seed_combat(seed);
    w.import_bn_save(&imported).unwrap();
    w
}

fn pack(w: &World<'_>, name: &str) -> u64 {
    w.instances()
        .find(|it| w.item_id(it.kind) == name)
        .unwrap()
        .id
}

fn state(w: &World<'_>) -> Infestation {
    w.needs().unwrap().infestation.unwrap()
}

fn species(i: Infestation) -> [bool; 4] {
    [i.tapeworm, i.bloodworms, i.brainworms, i.paincysts]
}

/// The same raw fish has a 1/32 risk. Select four hazard hits whose separate
/// species draws differ, then check real meal energy and the cure preview.
#[test]
fn parasites_from_fish_affect_energy_and_treatment_by_species() {
    for (index, seed) in [15, 21, 102, 192].into_iter().enumerate() {
        let mut w = start(patient(&[]), seed);
        let fish = w.place_single_by_id(Point { x: 0, y: 0 }, "fish").unwrap();
        assert_eq!(w.food(fish).unwrap().stats.parasites, 32);
        let before = bytes(&w);
        let first = w.after_consuming(fish).unwrap();
        assert!(!first.parasites);
        assert_eq!(before, bytes(&w));
        assert!(matches!(
            w.apply(Action::ConsumeAnyway(fish)),
            Outcome::Consumed(_)
        ));
        let mut expected = [false; 4];
        expected[index] = true;
        assert_eq!(species(state(&w)), expected);
        assert_eq!(w.needs().unwrap().stomach_kcal, first.stomach_kcal);
        assert_eq!(
            w.needs().unwrap().treatment_pain_rolls(),
            u8::from(index % 2 == 0)
        );
        let w = start(patient(&[ALL[index]]), seed);
        let preview = w.after_consuming(pack(&w, "apple")).unwrap();
        assert_eq!(preview.stomach_kcal, if index == 0 { 47 } else { 95 });
    }
}

/// Two species hurt independently when a dose clears all four. Check the
/// first dose, an extra tablet, and NOPAIN's suppression of both pain rolls.
#[test]
fn parasites_mixed_clearance_spends_one_tablet_and_rolls_twice() {
    for (effects, painless, min, max) in [
        (&ALL[..], false, 16, 48),
        (&ALL[..], true, 0, 0),
        (&["bloodworms", "paincysts"][..], false, 0, 0),
        (&["brainworms"][..], false, 8, 24),
    ] {
        let mut raw = patient(effects);
        if painless {
            raw["player"]["traits"] = json!(["NOPAIN"]);
        }
        let mut w = start(raw, 42);
        let pills = pack(&w, "antiparasitic");
        let before = bytes(&w);
        let preview = w.after_consuming(pills).unwrap();
        assert_eq!(species(preview.infestation.unwrap()), [false; 4]);
        assert!(!preview.parasites);
        assert_eq!(bytes(&w), before);
        assert!(matches!(
            w.apply(Action::Consume(pills)),
            Outcome::Consumed(_)
        ));
        assert_eq!(species(state(&w)), [false; 4]);
        assert_eq!(w.food(pills).unwrap().portions, 1);
        let pain = w.injuries().unwrap().pain();
        assert!((min..=max).contains(&pain), "{pain}");
        assert!(matches!(
            w.apply(Action::Consume(pills)),
            Outcome::Consumed(_)
        ));
        assert_eq!(w.injuries().unwrap().pain(), pain);
        assert!(w.instance(pills).is_none());
    }
}

/// Check next-turn trait removal independently of food immunity. A digestive
/// implant prevents future exposure without curing an existing infestation.
#[test]
fn parasites_respect_immune_traits_and_digestive_implants() {
    for (name, expected) in [
        ("PARAIMMUNE", [false; 4]),
        ("ACIDBLOOD", [true, false, false, true]),
        ("EATHEALTH", [false, true, true, true]),
    ] {
        let mut raw = patient(&ALL);
        raw["player"]["traits"] = json!([name]);
        let mut w = start(raw, 15);
        assert!(w.has_mutation(name));
        w.advance_time(99).unwrap();
        assert_eq!(species(state(&w)), [true; 4]);
        w.advance_time(1).unwrap();
        assert_eq!(species(state(&w)), expected);
    }
    for implant in [false, true] {
        let mut raw = patient(&["brainworms"]);
        if implant {
            raw["player"]["my_bionics"] = json!([{"id":"bio_digestion"}]);
        } else {
            raw["player"]["traits"] = json!(["PARAIMMUNE"]);
        }
        let mut w = start(raw, 15);
        assert_eq!(w.has_bionic("bio_digestion"), implant);
        let food = w.place_single_by_id(Point { x: 0, y: 0 }, "fish").unwrap();
        assert_eq!(w.food(food).unwrap().stats.parasites, 0);
        assert!(matches!(
            w.apply(Action::ConsumeAnyway(food)),
            Outcome::Consumed(_)
        ));
        assert_eq!(species(state(&w)), [false, false, implant, false]);
    }
}

/// BN's tenth-minute boundary comes from the imported turn. A single cough
/// interrupts an actual recipe. Before 0.209.0 no component has been spent by
/// then. Now the paused work holds the apple and gives it back.
#[test]
fn parasites_cough_pauses_work_and_suppression_expires_after_the_turn() {
    let mut raw = patient(&["bloodworms"]);
    raw["turn"] = json!(90599);
    let import = BnSave::parse(&encoded(raw), data()).unwrap();
    let recipes = RecipeCatalog::from_json(
        r#"{"type":"recipe","result":"rag","time":"1m","components":[[["apple",1]]]}"#,
    )
    .unwrap();
    for release in ["0.208.0", "0.209.0"] {
        let mut import = serde_json::to_value(&import).unwrap();
        older::rewind(&mut import, release);
        let mut w = open(serde_json::from_value(import).unwrap(), 89);
        w.enable_mobility(0).unwrap();
        let apple = pack(&w, "apple");
        let result = w.craft(&recipes, "rag", 1).unwrap();
        assert!(!result.completed);
        assert_eq!(w.current_craft().unwrap().worked, 100);
        assert_eq!(w.instance(apple).is_some(), release == "0.208.0");
        assert_eq!(state(&w).last_cough_turn, 1);
        assert_eq!(w.needs().unwrap().thirst, 31);
        w.cancel_craft().unwrap().unwrap();
        pack(&w, "apple");
    }
    let mut suppressed = start(patient(&["bloodworms", "cough_suppress"]), 89);
    suppressed.advance_time(100).unwrap();
    assert_eq!(state(&suppressed).last_cough_turn, 0);
    assert_eq!(state(&suppressed).cough_suppress_seconds, 0);
    let mut moving = start(patient(&["bloodworms"]), 89);
    assert_eq!(moving.apply(Action::Wait), Outcome::Waited);
    assert_eq!(moving.elapsed_moves(), 180);
}

/// Trigger vomiting on the first active second, including across a partial
/// snapshot. Retching on an empty stomach and a resisted roll do not wake.
#[test]
fn parasites_food_poison_vomiting_interrupts_sleep_and_lowers_the_clock() {
    let mut raw = patient(&["foodpoison"]);
    raw["player"]["stomach"]["calories"] = json!(95);
    raw["player"]["thirst"] = json!(-5);
    let mut w = start(raw.clone(), 1564);
    let mut direct = w.clone();
    direct.sleep(10000).unwrap();
    w.advance_time(99).unwrap();
    let mut loaded = start(raw.clone(), 1564);
    loaded
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    loaded.sleep(9901).unwrap();
    assert_eq!(bytes(&loaded), bytes(&direct));
    assert_eq!(direct.elapsed_moves(), 100);
    let n = direct.needs().unwrap();
    assert_eq!((n.stomach_kcal, n.thirst, n.sickness_seconds), (0, 0, 1799));
    assert_eq!(state(&direct).last_vomit_turn, 1);
    assert_eq!(state(&direct).nausea_seconds, 855);
    raw["player"]["traits"] = json!(["POISRESIST"]);
    for raw in [raw, patient(&["foodpoison"])] {
        let mut other = start(raw, 1564);
        other.sleep(150).unwrap();
        assert_eq!(other.elapsed_moves(), 150);
        assert_eq!(other.needs().unwrap().sickness_seconds, 3599);
        assert_eq!(state(&other).last_vomit_turn, 0);
    }
}

/// Pin rare symptom rolls to exercise the actual head, pain, fatigue and
/// visibility paths, then let blindness expire after treatment.
#[test]
fn parasites_neural_and_muscle_symptoms_survive_clock_splitting() {
    let mut w = start(patient(&["brainworms"]), 15927);
    let hp = w.injuries().unwrap().part(BodyPart::Head).hp;
    let far = Point { x: 3, y: 0 };
    assert!(w.can_see(far));
    w.advance_time(100).unwrap();
    let blind = state(&w).blind_seconds;
    assert!((5..=20).contains(&blind));
    assert!(!w.can_see(far));
    assert!(w.injuries().unwrap().part(BodyPart::Head).hp < hp);
    let pills = pack(&w, "antiparasitic");
    w.apply(Action::Consume(pills));
    assert!(!state(&w).brainworms && state(&w).blind_seconds > 0);
    w.advance_time(u32::from(blind) * 100).unwrap();
    assert_eq!(state(&w).blind_seconds, 0);
    assert!(w.can_see(far));
    let mut w = start(patient(&["paincysts"]), 67457);
    w.advance_time(100).unwrap();
    assert_eq!(w.needs().unwrap().fatigue, 91);
    assert!((1..=4).contains(&w.injuries().unwrap().pain()));
    let mut w = start(patient(&ALL), 2026);
    let mut split = w.clone();
    w.advance_time(62010).unwrap();
    for amount in [113, 8908, 17002, 80, 35907] {
        split.advance_time(amount).unwrap();
    }
    assert_eq!(bytes(&w), bytes(&split));
}

/// Native effect bounds and cross-version membership are checked before
/// applying any changes. An old aggregate-only save retains its own rules.
#[test]
fn parasites_reject_forged_effects_and_legacy_snapshot_mixing() {
    for (id, field, value) in [
        ("nausea", "duration", json!(901)),
        ("nausea", "intensity", json!(4)),
        ("cough_suppress", "permanent", json!(true)),
        ("bloodworms", "duration", json!(-1)),
        ("brainworms", "intensity", json!(2)),
        ("paincysts", "bp", json!(4)),
    ] {
        let mut raw = patient(&[id]);
        raw["player"]["effects"][id]["12"][field] = value;
        assert!(BnSave::parse(&encoded(raw), data()).is_err(), "{id}");
    }
    let raw = patient(&["tapeworm"]);
    let mut w = start(raw.clone(), 9);
    let first = bytes(&w);
    for (key, value) in [
        ("tapeworm", json!(false)),
        ("brainworms", json!(true)),
        ("blind_seconds", json!(21)),
        ("nausea_seconds", json!(901)),
        ("last_cough_turn", json!(1)),
    ] {
        let mut s = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        s["needs"]["infestation"][key] = value;
        assert!(w
            .restore_snapshot(&serde_json::from_value(s).unwrap(), |_| unreachable!())
            .is_err());
        assert_eq!(bytes(&w), first);
    }
    let old = BnSave::parse(&encoded(raw), data()).unwrap();
    let mut saved = serde_json::to_value(old).unwrap();
    // v0.100 was written before both modifiers and parasite species.
    saved["actors"].as_object_mut().unwrap().remove("modifiers");
    let illness = &mut saved["actors"]["effects"]["illness"];
    illness.as_object_mut().unwrap().remove("parasites");
    illness["phase"] = json!(90062 % 4);
    let mut legacy = fresh();
    legacy
        .import_bn_save(&serde_json::from_value(saved).unwrap())
        .unwrap();
    assert!(!legacy.parasites_enabled());
    assert_eq!(
        legacy
            .after_consuming(pack(&legacy, "apple"))
            .unwrap()
            .stomach_kcal,
        47
    );
    assert!(w
        .restore_snapshot(&legacy.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    assert_eq!(bytes(&w), first);
}

/// The final active nausea second can empty the stomach without a second
/// dose of food poisoning. Strong stomach prevents residual nausea.
#[test]
fn parasites_nausea_and_resistance_use_the_last_active_second() {
    let mut raw = patient(&["nausea"]);
    raw["player"]["effects"]["nausea"]["12"]["duration"] = json!(1);
    raw["player"]["stomach"]["calories"] = json!(80);
    let mut w = start(raw, 14);
    w.advance_time(100).unwrap();
    assert_eq!(w.needs().unwrap().stomach_kcal, 0);
    assert_eq!(state(&w).last_vomit_turn, 1);
    assert_eq!(state(&w).nausea_seconds, 0);
    let mut raw = patient(&["foodpoison"]);
    raw["player"]["traits"] = json!(["STRONGSTOMACH"]);
    raw["player"]["stomach"]["calories"] = json!(95);
    let mut w = start(raw, 1564);
    w.advance_time(100).unwrap();
    assert_eq!(state(&w).last_vomit_turn, 1);
    assert_eq!(state(&w).nausea_seconds, 0);
    let mut raw = patient(&["foodpoison"]);
    let mut w = start(raw.clone(), 89);
    w.advance_time(100).unwrap();
    assert_eq!(w.injuries().unwrap().pain(), 1);
    raw["player"]["traits"] = json!(["POISRESIST"]);
    let mut resistant = start(raw, 89);
    resistant.advance_time(100).unwrap();
    assert_eq!(resistant.injuries().unwrap().pain(), 0);
}

/// A bloodworm tick at noon crosses a calendar minute after one second
/// of play. The live forecast must agree with a reload before the first
/// full minute of field and temperature exposure has elapsed.
#[test]
fn parasites_calendar_boundary_preserves_live_weather_after_restore() {
    let mut raw = patient(&["bloodworms"]);
    raw["turn"] = json!(43199);
    let imported = BnSave::parse(&encoded(raw), data()).unwrap();
    let clock = imported.calendar();
    let setup = || {
        let mut w = fresh();
        w.import_bn_save(&imported).unwrap();
        w.enable_environment(clock, 42).unwrap();
        w
    };
    let mut w = setup();
    let before = w.weather().unwrap().clone();
    w.advance_time(99).unwrap();
    assert_eq!(w.weather().unwrap(), &before);
    w.advance_time(1).unwrap();
    let expected = data().weather_at(clock, 42, 100);
    assert_ne!(before, expected);
    assert_eq!(w.weather().unwrap(), &expected);
    assert_eq!(w.needs().unwrap().thirst, 31);
    let mut restored = setup();
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(w.weather(), restored.weather());
    assert_eq!(bytes(&w), bytes(&restored));
}
