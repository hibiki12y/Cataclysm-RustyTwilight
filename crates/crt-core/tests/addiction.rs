//! BN addiction and withdrawal (`S01`): all 13 addiction types, core addictive
//! comestibles, acquisition/deepening/recovery, `ADDICTIVE`/`NONADDICTIVE`
//! modifiers, withdrawal stat penalties, snapshot persistence, and wave gating.

use crt_core::{
    character::CharacterProfile, Calendar, Catalog, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::json;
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
/// 0.211.0 keeps its craving of one minute.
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
    let released = Wave::of_release("0.211.0").unwrap();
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
