//! BN addiction and withdrawal (`S01`): all 13 addiction types, core addictive
//! comestibles, acquisition/deepening/recovery, `ADDICTIVE`/`NONADDICTIVE`
//! modifiers, withdrawal stat penalties, snapshot persistence, and wave gating.

use crt_core::{
    character::CharacterProfile, Action, BnSave, Calendar, Catalog, Dose, MapSpec, Point, Survivor,
    Wave, World,
};
use serde_json::{json, Value};
use std::{collections::BTreeSet, path::Path, sync::OnceLock};

const HERE: Point = Point { x: 1, y: 0 };

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&root).unwrap()
    })
}

fn world(wave: Wave) -> World<'static> {
    let cat = data();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows": ["............"], "fill_ter": "t_floor"})).unwrap();
    let mut w = World::new(spec.build(cat).unwrap(), HERE).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(cat)).unwrap();
    w.enable_needs().unwrap();
    w.enable_senses(Calendar::new(0, 12, 30).unwrap()).unwrap();
    w
}

/// Checks: all 13 BN addiction types load from `addiction_types.json`, and
/// every core comestible with an addiction type and positive potential maps to
/// one of those 13 types. Why: S01 requires supporting all 13 types and the
/// core addictive items after `copy-from` resolution. How: inspect
/// `Catalog::addiction_types()` and `Catalog::food_details(kind)` across all
/// loaded items.
#[test]
fn all_13_addiction_types_and_core_addictive_items_load() {
    let cat = data();
    let expected = BTreeSet::from([
        "alcohol",
        "amphetamine",
        "caffeine",
        "cocaine",
        "crack",
        "diazepam",
        "marloss_b",
        "marloss_r",
        "marloss_y",
        "mutagen",
        "nicotine",
        "opiate",
        "sleeping pill",
    ]);
    let loaded: BTreeSet<_> = cat.addiction_types().map(|t| t.id.as_str()).collect();
    assert_eq!(loaded, expected);

    let mut with_type = 0;
    let mut with_potential = 0;
    for id in cat.item_ids() {
        let Some(kind) = cat.item_kind(id) else {
            continue;
        };
        let Some(details) = cat.food_details(kind) else {
            continue;
        };
        let Some(add_type) = details.addiction.as_deref() else {
            continue;
        };
        assert!(
            cat.addiction_type(add_type).is_some(),
            "{id}: unknown addiction type {add_type}"
        );
        with_type += 1;
        if details.addiction_potential > 0 {
            with_potential += 1;
        }
    }
    assert_eq!(
        with_type, 175,
        "expected 175 core items with addiction type, got {with_type}"
    );
    assert_eq!(
        with_potential, 169,
        "expected 169 core items with positive addiction potential, got {with_potential}"
    );
}

/// Checks: addiction starts on doses with sufficient strength, deepens up to
/// the cap, clears when sated time passes the recovery threshold, and omits
/// empty state from snapshots. Why: S01 requires acquisition, deepening, and
/// recovery matching BN `add_addiction`/`suffer_from_addictions`. How: apply
/// strong caffeine doses, verify intensity rises, remove and check snapshot.
#[test]
fn acquisition_deepening_and_recovery_work() {
    let mut w = world(Wave::CURRENT);
    // Repeated high-strength doses guarantee acquisition and deepening.
    for _ in 0..40 {
        w.add_addiction("caffeine", 101);
    }
    let entry = &w.addictions().expect("addictions active")["caffeine"];
    assert!(
        entry.intensity >= 3,
        "expected intensity >= 3, got {}",
        entry.intensity
    );
    assert!(w.has_addiction("caffeine"));

    w.rem_addiction("caffeine");
    assert!(w.addictions().is_none());
    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert!(saved
        .get("features")
        .and_then(|f| f.get("addictions"))
        .is_none());
}

/// Checks: withdrawal stat penalties match BN `addict_effect` across active
/// addiction types and stay zero while sated or below `MIN_ADDICTION_LEVEL`.
/// Why: S01 requires per-type attribute penalties during withdrawal. How:
/// check each type's `[str, dex, per, int]` delta after `sated_secs <= 0`.
#[test]
fn withdrawal_stat_penalties_match_bn_types() {
    let cases = [
        ("nicotine", [0, 0, 0, -1]),
        ("alcohol", [0, 0, -1, -1]),
        ("diazepam", [0, 0, -1, -1]),
        ("opiate", [-1, -1, -1, 0]),
        ("amphetamine", [-1, 0, 0, -1]),
        ("cocaine", [0, 0, -1, -1]),
        ("crack", [0, 0, -1, -1]),
        ("caffeine", [0, 0, 0, 0]),
        ("sleeping pill", [0, 0, 0, 0]),
        ("mutagen", [0, 0, 0, 0]),
        ("marloss_r", [0, 0, 0, 0]),
    ];
    for (kind, expected) in cases {
        let mut w = world(Wave::CURRENT);
        w.add_addiction(kind, 101);
        for _ in 0..20 {
            w.add_addiction(kind, 101);
        }
        // Still sated right after dosing: no withdrawal penalty yet.
        assert_eq!(w.addiction_stat_penalties(), [0, 0, 0, 0], "{kind} sated");
        // Advance past the sated window (default 2 h; extra doses add time).
        let sated = w.addictions().unwrap()[kind].sated_secs as u32;
        w.advance_time((sated + 1) * 100).unwrap();
        assert!(w.has_addiction(kind), "{kind} must remain active");
        assert_eq!(w.addiction_stat_penalties(), expected, "{kind}");
    }
}

/// Checks: `addictions` persist across snapshot/restore with exact intensity
/// and timers, and released wave `0.209.0` leaves addictions gated off. Why:
/// S01 must round-trip saved addiction state without changing released saves.
/// How: snapshot and reload an addicted world, then run `add_addiction` in
/// `0.209.0`.
#[test]
fn snapshot_round_trips_addictions_and_older_wave_disables_them() {
    let mut w = world(Wave::CURRENT);
    for _ in 0..10 {
        w.add_addiction("nicotine", 101);
    }
    let before = w.addictions().unwrap()["nicotine"].clone();
    let saved = w.snapshot().unwrap();
    let mut fresh = world(Wave::CURRENT);
    fresh
        .restore_snapshot(&saved, |_| unreachable!("one zone"))
        .unwrap();
    assert_eq!(fresh.addictions().unwrap()["nicotine"], before);

    let mut old = world(Wave::of_release("0.209.0").unwrap());
    old.add_addiction("nicotine", 101);
    assert!(old.addictions().is_none());
    assert_eq!(old.addiction_stat_penalties(), [0, 0, 0, 0]);
}

/// Checks: tampered addiction snapshots are rejected on restore (`0.209.0`
/// carrying addictions, empty `entries`, unknown addiction type, and
/// `intensity` outside `1..=20`). Why: `Addictions::validate` must refuse
/// unreachable or pre-wave states. How: mutate the saved snapshot JSON and
/// assert `restore_snapshot` returns `Err`.
#[test]
fn tampered_addictions_snapshot_is_rejected() {
    let mut w = world(Wave::CURRENT);
    for _ in 0..10 {
        w.add_addiction("nicotine", 101);
    }
    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();

    // Empty entries map rejected.
    let mut empty = saved.clone();
    empty["features"]["addictions"]["entries"] = json!({});
    let snap: crt_core::WorldSnapshot = serde_json::from_value(empty).unwrap();
    assert!(world(Wave::CURRENT)
        .restore_snapshot(&snap, |_| unreachable!("one zone"))
        .is_err());

    // Unknown addiction type rejected.
    let mut unknown = saved.clone();
    unknown["features"]["addictions"]["entries"] = json!({
        "bogus": { "kind": "bogus", "intensity": 3, "sated_secs": 0 }
    });
    let snap: crt_core::WorldSnapshot = serde_json::from_value(unknown).unwrap();
    assert!(world(Wave::CURRENT)
        .restore_snapshot(&snap, |_| unreachable!("one zone"))
        .is_err());

    // Intensity 0 and > 20 rejected.
    for bad in [0, 21] {
        let mut edited = saved.clone();
        edited["features"]["addictions"]["entries"]["nicotine"]["intensity"] = json!(bad);
        let snap: crt_core::WorldSnapshot = serde_json::from_value(edited).unwrap();
        assert!(
            world(Wave::CURRENT)
                .restore_snapshot(&snap, |_| unreachable!("one zone"))
                .is_err(),
            "intensity {bad} must be rejected"
        );
    }

    // Earlier wave 0.209.0 carrying addictions rejected.
    let snap: crt_core::WorldSnapshot = serde_json::from_value(saved).unwrap();
    assert!(world(Wave::of_release("0.209.0").unwrap())
        .restore_snapshot(&snap, |_| unreachable!("one zone"))
        .is_err());
}

/// Checks: `ADDICTIVE` increases acquisition rate while `NONADDICTIVE` lowers
/// it. Why: S01 acceptance requires trait modifiers from `mutations.json`.
/// How: grant each trait to worlds with the same caffeine doses across 120
/// time offsets and compare acquisition counts.
#[test]
fn addictive_and_nonaddictive_traits_change_acquisition() {
    let sample = |trait_id: Option<&str>| {
        let mut got = 0;
        for step in 0..120_u32 {
            let mut w = world(Wave::CURRENT);
            if let Some(id) = trait_id {
                w.enable_mutations(&[id]).unwrap();
            }
            w.advance_time(step * 100).unwrap();
            w.add_addiction("caffeine", 30);
            if w.addictions().is_some() {
                got += 1;
            }
        }
        got
    };
    let resistant = sample(Some("NONADDICTIVE"));
    let plain = sample(None);
    let addictive = sample(Some("ADDICTIVE"));
    assert!(
        resistant < plain && plain < addictive,
        "expected resistant ({resistant}) < plain ({plain}) < addictive ({addictive})"
    );
}

/// Checks: the bad mood of a craving lasts one hour and starts to fade after
/// 30 minutes, as `Character::add_morale` does without a time. A world of
/// 0.213.0 keeps its craving of one minute.
/// Why: the times were given in minutes where seconds are counted, so each
/// craving was gone at the next minute.
/// How: go second by second to the first craving of a long user of speed, read
/// its clock in the save, load it and look at the mood half an hour later.
#[test]
fn a_craving_lasts_for_an_hour() {
    const KIND: &str = "morale_craving_speed";
    let start = |wave| {
        let mut w = world(wave);
        let profile = CharacterProfile::valley(Survivor::new(data()), 0);
        w.enable_training(&profile).unwrap();
        w
    };
    let released = Wave::of_release("0.213.0").unwrap();
    for (wave, clock) in [(Wave::CURRENT, [3600, 1800]), (released, [60, 30])] {
        let mut w = start(wave);
        for _ in 0..40 {
            w.add_addiction("amphetamine", 101);
        }
        let sated = w.addictions().unwrap()["amphetamine"].sated_secs as u32;
        w.advance_time((sated - 1) * 100).unwrap();
        let points = |w: &World<'_>| {
            let sources = w.training().unwrap().morale_sources();
            let mut cravings = sources.iter().filter(|s| s.kind == KIND);
            cravings.next().map_or(0, |s| s.points)
        };
        let waited = (0..3600).find(|_| {
            w.advance_time(100).unwrap();
            points(&w) != 0
        });
        waited.expect("a craving within the hour");
        assert_eq!(points(&w), -25);
        let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let entries = &saved["training"]["ledger"]["entries"];
        let mut entries = entries.as_array().unwrap().iter();
        let entry = entries.find(|e| e["kind"] == KIND).unwrap();
        assert_eq!([&entry["duration"], &entry["decay_start"]], clock);

        let mut fresh = start(wave);
        let snapshot = serde_json::from_value(saved).unwrap();
        fresh
            .restore_snapshot(&snapshot, |_| unreachable!("one zone"))
            .unwrap();
        fresh.advance_time(1800 * 100).unwrap();
        if clock[0] == 3600 {
            assert!(points(&fresh) <= -25, "{}", points(&fresh));
        }
    }
}

/// Build an imported BN v30 survivor already in active withdrawal with fixed
/// seed `42`, full injuries/needs/parasites/ailments/training, and optional
/// extra player JSON fields (e.g. `pkill`, `stomach`, `traits`, `focus_pool`).
fn import_withdrawing(kind: &str, intensity: i32, sated: i64, extra: Value) -> World<'static> {
    let mut player = json!({
        "name": "Test",
        "str_max": 8,
        "dex_max": 8,
        "int_max": 8,
        "per_max": 8,
        "stamina": 10000,
        "pain": 0,
        "pkill": 0,
        "addictions": [{"type": kind, "intensity": intensity, "sated": sated}]
    });
    if let (Some(dst), Some(src)) = (player.as_object_mut(), extra.as_object()) {
        for (k, v) in src {
            dst.insert(k.clone(), v.clone());
        }
    }
    let raw = json!({"turn": 43200, "player": player});
    let save = BnSave::parse(&format!("# version 30\n{raw}"), data()).unwrap();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows": ["............"], "fill_ter": "t_floor"})).unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), HERE).unwrap();
    w.seed_combat(42);
    w.import_bn_save(&save).unwrap();
    w
}

/// Checks: opiate withdrawal drains painkiller tolerance above `20 - in`, pins
/// recovery while `painkiller >= 35`, raises pain up to `in * 2` (unless
/// `NOPAIN`), lowers `health_target` (clamped at `-200`), triggers `shakes`,
/// and vomits stomach contents while remaining snapshot-valid.
#[test]
fn opiate_withdrawal_drains_painkiller_raises_pain_lowers_health_shakes_and_vomits() {
    let mut w = import_withdrawing(
        "opiate",
        20,
        -60,
        json!({"pkill": 40, "thirst": -100, "stomach": {"calories": 500}}),
    );
    assert_eq!(w.needs().unwrap().effect_symptoms.unwrap().painkiller, 40);
    assert_eq!(w.injuries().unwrap().pain(), 0);

    // 5 minutes: natural 300s decay alone would leave painkiller at 39;
    // opiate tolerance drain every `100 - 4*20 = 20s` brings it well below 35
    // and starts raising withdrawal pain.
    w.advance_time(300 * 100).unwrap();
    let pkill_5m = w.needs().unwrap().effect_symptoms.unwrap().painkiller;
    assert!(
        pkill_5m <= 25,
        "expected opiate tolerance drain to lower painkiller <= 25, got {pkill_5m}"
    );
    assert!(
        w.injuries().unwrap().pain() > 0,
        "expected opiate withdrawal pain once painkiller dropped below 35"
    );

    // Advance the rest of 6 hours in 1-minute slices to observe shakes & vomit.
    let mut saw_shakes = false;
    let mut max_pain = w.injuries().unwrap().pain();
    for _ in 0..(6 * 60 - 5) {
        w.advance_time(60 * 100).unwrap();
        max_pain = max_pain.max(w.injuries().unwrap().pain());
        if w.native_modifiers().any(|m| m.id == "shakes") {
            saw_shakes = true;
        }
    }
    let needs = w.needs().unwrap();
    let symptoms = needs.effect_symptoms.unwrap();
    assert_eq!(max_pain, 40, "opiate pain should cap at intensity * 2");
    assert_eq!(symptoms.painkiller, 0);
    assert!(
        (-200..0).contains(&symptoms.health_target),
        "expected negative clamped health_target, got {}",
        symptoms.health_target
    );
    assert!(saw_shakes, "expected opiate withdrawal shakes within 6h");
    assert!(
        needs.infestation.unwrap().last_vomit_turn > 0 && needs.stomach_kcal == 0,
        "expected opiate withdrawal vomiting to empty stomach and record last_vomit_turn"
    );

    // Snapshot round-trip validates all mutated needs/ailments/injuries.
    let saved = w.snapshot().unwrap();
    let mut fresh = import_withdrawing(
        "opiate",
        20,
        -60,
        json!({"pkill": 40, "thirst": -100, "stomach": {"calories": 500}}),
    );
    fresh
        .restore_snapshot(&saved, |_| unreachable!("one zone"))
        .unwrap();

    // NOPAIN suppresses opiate withdrawal pain while keeping health penalty.
    let mut nopain = import_withdrawing("opiate", 20, -60, json!({"traits": ["NOPAIN"]}));
    nopain.advance_time(3600 * 100).unwrap();
    assert_eq!(nopain.injuries().unwrap().pain(), 0);
    assert!(
        nopain
            .needs()
            .unwrap()
            .effect_symptoms
            .unwrap()
            .health_target
            < 0
    );
}

/// Checks: amphetamine withdrawal lowers `health_target` down to `-in`,
/// triggers `shakes`, causes 300-move bewilderment delays on normal actions,
/// inflicts 6-hour `hallu`, and is suppressed while `meth` is active.
#[test]
fn amphetamine_withdrawal_causes_health_penalty_shakes_bewilderment_and_hallu() {
    let mut w = import_withdrawing("amphetamine", 20, -60, json!({}));
    let mut saw_shakes = false;
    let mut saw_hallu = false;
    let mut saw_bewilderment = false;
    for _ in 0..(6 * 3600) {
        let before = w.elapsed_moves();
        w.apply(Action::Wait);
        if w.elapsed_moves() - before >= 400 {
            saw_bewilderment = true;
        }
        if w.native_modifiers().any(|m| m.id == "shakes") {
            saw_shakes = true;
        }
        if w.native_modifiers().any(|m| m.id == "hallu") {
            saw_hallu = true;
        }
        if saw_shakes && saw_hallu && saw_bewilderment {
            break;
        }
    }
    let h_target = w.needs().unwrap().effect_symptoms.unwrap().health_target;
    assert!(
        (-20..0).contains(&h_target),
        "expected amphetamine health_target in -20..-1, got {h_target}"
    );
    assert!(saw_shakes, "expected amphetamine withdrawal shakes");
    assert!(saw_hallu, "expected amphetamine withdrawal hallucinations");
    assert!(
        saw_bewilderment,
        "expected amphetamine 300-move bewilderment delay"
    );

    // Active `meth` suppresses amphetamine withdrawal symptoms.
    let mut on_meth = import_withdrawing("amphetamine", 20, -60, json!({}));
    on_meth
        .take_dose(Dose {
            id: "meth",
            seconds: 1800,
            ..Dose::default()
        })
        .unwrap();
    on_meth.advance_time(600 * 100).unwrap();
    assert_eq!(
        on_meth
            .needs()
            .unwrap()
            .effect_symptoms
            .unwrap()
            .health_target,
        0
    );
    assert_eq!(on_meth.needs().unwrap().stimulant, 0);
    assert!(!on_meth.native_modifiers().any(|m| m.id == "shakes"));
    assert!(!on_meth.native_modifiers().any(|m| m.id == "hallu"));
}

/// Checks: alcohol and diazepam withdrawal lower `health_target` and cause
/// 5-minute `shakes`; active `took_antinarcoleptic` (GHB) halves alcohol
/// craving morale (`-18` vs `-35`) and shortens alcohol shakes to 2 minutes,
/// while leaving diazepam unchanged.
#[test]
fn alcohol_and_diazepam_withdrawal_lower_health_target_shake_and_respect_ghb() {
    let mut alc = import_withdrawing("alcohol", 20, -60, json!({}));
    let mut alc_max_shake = 0_u64;
    for _ in 0..(6 * 60) {
        alc.advance_time(60 * 100).unwrap();
        if let Some(m) = alc.native_modifiers().find(|m| m.id == "shakes") {
            alc_max_shake = alc_max_shake.max(m.remaining_moves);
        }
    }
    assert!(alc.needs().unwrap().effect_symptoms.unwrap().health_target < 0);
    assert!(
        alc_max_shake > 120 * 100,
        "expected 5-minute alcohol shakes, got max remaining {alc_max_shake}"
    );

    // GHB (`took_antinarcoleptic`) halves alcohol morale penalty and shakes duration.
    let mut ghb = import_withdrawing("alcohol", 20, -60, json!({}));
    ghb.take_dose(Dose {
        id: "took_antinarcoleptic",
        seconds: 12 * 3600,
        ..Dose::default()
    })
    .unwrap();
    let mut first_craving = None;
    let mut ghb_shake_moves = None;
    for _ in 0..(12 * 3600) {
        ghb.advance_time(100).unwrap();
        if first_craving.is_none() {
            if let Some(s) = ghb
                .training()
                .unwrap()
                .morale_sources()
                .iter()
                .find(|s| s.kind == "morale_craving_alcohol")
            {
                first_craving = Some(s.points);
            }
        }
        if ghb_shake_moves.is_none() {
            if let Some(m) = ghb.native_modifiers().find(|m| m.id == "shakes") {
                ghb_shake_moves = Some(m.remaining_moves);
            }
        }
        if first_craving.is_some() && ghb_shake_moves.is_some() {
            break;
        }
    }
    assert_eq!(first_craving, Some(-18), "GHB should halve alcohol craving");
    assert_eq!(
        ghb_shake_moves,
        Some(120 * 100),
        "GHB should reduce alcohol shakes to 2 minutes"
    );

    // Diazepam is not mitigated by GHB.
    let mut diaz = import_withdrawing("diazepam", 20, -60, json!({}));
    diaz.take_dose(Dose {
        id: "took_antinarcoleptic",
        seconds: 12 * 3600,
        ..Dose::default()
    })
    .unwrap();
    let mut diaz_craving = None;
    let mut diaz_shake = None;
    for _ in 0..(6 * 3600) {
        diaz.advance_time(100).unwrap();
        if diaz_craving.is_none() {
            if let Some(s) = diaz
                .training()
                .unwrap()
                .morale_sources()
                .iter()
                .find(|s| s.kind == "morale_craving_diazepam")
            {
                diaz_craving = Some(s.points);
            }
        }
        if diaz_shake.is_none() {
            if let Some(m) = diaz.native_modifiers().find(|m| m.id == "shakes") {
                diaz_shake = Some(m.remaining_moves);
            }
        }
        if diaz_craving.is_some() && diaz_shake.is_some() {
            break;
        }
    }
    assert_eq!(diaz_craving, Some(-35));
    assert_eq!(diaz_shake, Some(300 * 100));
    diaz.advance_time(3 * 3600 * 100).unwrap();
    assert!(diaz.needs().unwrap().effect_symptoms.unwrap().health_target < 0);
}

/// Checks: crack/cocaine trigger `-3` stim bursts down to `-150`, nicotine adds
/// fatigue, caffeine triggers 2-minute `shakes`, `MUT_JUNKIE` intensifies
/// mutagen cravings and drains focus, and marloss cravings drain focus.
#[test]
fn crack_cocaine_nicotine_caffeine_mutagen_and_marloss_physical_withdrawal() {
    for kind in ["crack", "cocaine"] {
        let mut w = import_withdrawing(kind, 20, -60, json!({}));
        w.advance_time(2 * 3600 * 100).unwrap();
        let stim = w.needs().unwrap().stimulant;
        assert!(
            (-200..=-150).contains(&stim),
            "expected {kind} -3 stim bursts down to -150, got {stim}"
        );
    }

    // Nicotine adds fatigue during withdrawal cravings compared to a baseline survivor.
    let mut nic = import_withdrawing("nicotine", 20, -60, json!({}));
    let mut baseline = import_withdrawing("nicotine", 1, 100_000, json!({}));
    nic.advance_time(6 * 3600 * 100).unwrap();
    baseline.advance_time(6 * 3600 * 100).unwrap();
    assert!(
        nic.needs().unwrap().fatigue > baseline.needs().unwrap().fatigue,
        "expected nicotine withdrawal fatigue ({}) > baseline ({})",
        nic.needs().unwrap().fatigue,
        baseline.needs().unwrap().fatigue
    );

    // Caffeine triggers 2-minute shakes on severe withdrawal.
    let mut caf = import_withdrawing("caffeine", 20, -60, json!({}));
    let mut caf_shakes = None;
    for _ in 0..(24 * 60) {
        caf.advance_time(60 * 100).unwrap();
        if let Some(m) = caf.native_modifiers().find(|m| m.id == "shakes") {
            caf_shakes = Some(m.remaining_moves);
            break;
        }
    }
    assert!(
        caf_shakes.is_some_and(|m| (1..=120 * 100).contains(&m)),
        "expected caffeine withdrawal shakes (<= 120s), got {caf_shakes:?}"
    );

    // MUT_JUNKIE applies stronger mutagen cravings (-20/-200) and drains focus.
    let mut junkie = import_withdrawing(
        "mutagen",
        20,
        -60,
        json!({"traits": ["MUT_JUNKIE"], "focus_pool": 100}),
    );
    let mut saw_focus_drop = false;
    for _ in 0..3600 {
        let before = junkie.training().unwrap().focus;
        junkie.advance_time(100).unwrap();
        let after = junkie.training().unwrap().focus;
        if before.saturating_sub(after) >= 15 {
            saw_focus_drop = true;
            break;
        }
    }
    let morale = junkie
        .training()
        .unwrap()
        .morale_sources()
        .iter()
        .find(|s| s.kind == "morale_craving_mutagen")
        .map_or(0, |s| s.points);
    assert!(
        morale < -50,
        "expected MUT_JUNKIE craving below plain -50 cap, got {morale}"
    );
    assert!(saw_focus_drop, "expected MUT_JUNKIE mutagen focus drain");

    // Marloss withdrawal drains focus when craving triggers above 40 focus.
    let mut marloss = import_withdrawing("marloss_r", 20, -60, json!({"focus_pool": 100}));
    let mut saw_marloss_focus = false;
    for _ in 0..3600 {
        let before = marloss.training().unwrap().focus;
        marloss.advance_time(100).unwrap();
        let after = marloss.training().unwrap().focus;
        if before.saturating_sub(after) >= 15 {
            saw_marloss_focus = true;
            break;
        }
    }
    assert!(saw_marloss_focus, "expected marloss withdrawal focus drain");
}

/// Checks: pre-wave-78 (`0.284.0`) saves preserve legacy addiction withdrawal
/// behavior (no pain, health-target, or crack stim-burst changes) so older
/// checkpoint replays stay deterministic on upgrade.
#[test]
fn pre_gate_0_284_0_save_keeps_legacy_addiction_withdrawal() {
    let old_wave = Wave::of_release("0.284.0").unwrap();
    for kind in ["opiate", "crack"] {
        let mut w = world(old_wave);
        w.enable_injuries().unwrap();
        for _ in 0..40 {
            w.add_addiction(kind, 101);
        }
        let sated = w.addictions().unwrap()[kind].sated_secs as u32;
        w.advance_time((sated + 3600) * 100).unwrap();
        assert_eq!(w.injuries().unwrap().pain(), 0, "{kind} legacy pain");
        assert_eq!(
            w.needs().unwrap().effect_symptoms.unwrap().health_target,
            0,
            "{kind} legacy health_target"
        );
        assert_eq!(w.needs().unwrap().stimulant, 0, "{kind} legacy stimulant");
    }
}
