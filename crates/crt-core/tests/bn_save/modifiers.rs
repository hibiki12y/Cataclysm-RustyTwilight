//! The saved BN turn fixes the phase of effect clocks. Check observable
//! character values as well as the timers, including partial-second restores.
use super::*;

fn source(rows: &[(&str, u8, u32, u16)]) -> Value {
    let mut raw = fixture();
    for &(id, part, seconds, intensity) in rows {
        raw["player"]["effects"][id][part.to_string()] = json!({
            "eff_type":id, "bp":part, "duration":seconds, "intensity":intensity, "start_turn":70
        });
    }
    raw
}

fn start(raw: Value) -> World<'static> {
    let save = BnSave::parse(&encoded(raw), data()).unwrap();
    assert!(save.includes_native_modifiers());
    let mut world = fresh();
    world.import_bn_save(&save).unwrap();
    world
}

fn check<'a>(world: &'a World<'_>, id: &str) -> crt_core::NativeModifier<'a> {
    world.native_modifiers().find(|e| e.id == id).unwrap()
}

/// Read both original columns for every intensity. Verify a fractional
/// penalty is truncated only after the base and scaling values are summed.
#[test]
fn effect_table_and_fractional_penalties() {
    let catalog = data();
    assert_eq!(catalog.modifier_rules().len(), 38);
    let count: usize = catalog
        .modifier_rules()
        .map(|(_, rule)| 10 * usize::from(rule.max_intensity))
        .sum();
    assert_eq!(count, 1880);
    let toxin = catalog.modifier_rule("paralyzepoison").unwrap();
    assert_eq!(toxin.values(6, false), [0, -2, 0, 0, -30]);
    assert_eq!(toxin.values(6, true), [0, -1, 0, 0, -18]);
    assert!(catalog.modifier_rule("blind").is_none());
}

/// Losing antitoxin changes both the strength-dependent carrying limit and
/// speed on the exact boundary. A matching trait works independently.
#[test]
fn antitoxin_expires_before_both_poisons() {
    let mut raw = source(&[
        ("antitoxin", 12, 2, 1),
        ("badpoison", 12, 3, 1),
        ("paralyzepoison", 12, 4, 6),
    ]);
    let mut world = start(raw.clone());
    assert!(check(&world, "badpoison").resisted);
    assert_eq!(world.load().capacity_mg, 41_000_000);
    assert_eq!(world.perception(), 6);
    assert_eq!(world.speed(), 72);
    world.advance_time(199).unwrap();
    assert_eq!(check(&world, "antitoxin").remaining_moves, 1);
    assert!(world.native_modifier_active("antitoxin"));
    let mut resumed = start(raw.clone());
    resumed
        .restore_snapshot(&world.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    resumed.advance_time(1).unwrap();
    assert!(!resumed.native_modifier_active("antitoxin"));
    assert_eq!(resumed.load().capacity_mg, 33_000_000);
    assert_eq!(resumed.speed(), 60);
    assert!(!check(&resumed, "badpoison").resisted);
    resumed.advance_time(100).unwrap();
    assert_eq!(resumed.speed(), 70);
    assert_eq!(resumed.perception(), 8);
    resumed.advance_time(100).unwrap();
    assert_eq!(resumed.speed(), 100);
    assert_eq!(resumed.native_modifiers().count(), 0);
    raw["player"]["traits"] = json!(["POISRESIST"]);
    let mut resistant = start(raw);
    resistant.advance_time(200).unwrap();
    assert_eq!(resistant.speed(), 72);
    assert_eq!(resistant.load().capacity_mg, 41_000_000);
}

/// Countdown effects use their saved level at import. The first whole turn
/// recalculates it and every part contributes independently until expiry.
#[test]
fn duration_scaled_effects_and_each_body_part() {
    let mut world = start(source(&[
        ("stimpack", 12, 51, 1),
        ("blisters", 4, 1, 1),
        ("blisters", 5, 2, 1),
    ]));
    assert_eq!(world.perception(), 5);
    assert_eq!(world.speed(), 95);
    world.advance_time(99).unwrap();
    assert_eq!(world.native_modifiers().count(), 3);
    world.advance_time(1).unwrap();
    assert_eq!(check(&world, "stimpack").intensity, 2);
    assert_eq!(check(&world, "blisters").part, "arm_r");
    assert_eq!(world.perception(), 10);
    assert_eq!(world.speed(), 110);
    world.advance_time(100).unwrap();
    assert_eq!(check(&world, "stimpack").intensity, 1);
    assert_eq!(world.perception(), 7);
    assert_eq!(world.speed(), 95);
}

/// The first calendar boundary decays a partly spent timer. A timer at its
/// maximum skips that boundary and decays at the following one.
#[test]
fn calendar_decay_uses_import_turn_and_full_timer_guard() {
    let mut raw = source(&[("spores", 4, 3599, 3), ("spores", 5, 3600, 3)]);
    raw["turn"] = json!(719);
    let mut world = start(raw.clone());
    world.advance_time(100).unwrap();
    assert_eq!(
        world
            .native_modifiers()
            .map(|m| m.intensity)
            .collect::<Vec<_>>(),
        [2, 3]
    );
    let mut split = start(raw.clone());
    split
        .restore_snapshot(&world.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    split.advance_time(71999).unwrap();
    assert_eq!(
        split
            .native_modifiers()
            .map(|m| m.intensity)
            .collect::<Vec<_>>(),
        [2, 3]
    );
    split.advance_time(1).unwrap();
    assert_eq!(
        split
            .native_modifiers()
            .map(|m| m.intensity)
            .collect::<Vec<_>>(),
        [1, 2]
    );
    let mut direct = start(raw);
    direct.advance_time(72100).unwrap();
    assert_eq!(bytes(&direct), bytes(&split));
}

/// Enter the one-minute comedown after the final fraction of adrenaline.
/// A pre-existing comedown is extended only when the dose expires.
#[test]
fn adrenaline_followup_is_not_applied_or_extended_early() {
    for prior in [0, 5, 298] {
        let mut raw = source(&[("adrenaline", 12, 2, 1)]);
        if prior != 0 {
            raw["player"]["effects"]["adrenaline_comedown"] =
                source(&[("adrenaline_comedown", 12, prior, 1)])["player"]["effects"]
                    ["adrenaline_comedown"]
                    .clone();
        }
        let mut world = start(raw.clone());
        assert_eq!(world.speed(), if prior == 0 { 120 } else { 110 });
        world.advance_time(199).unwrap();
        if prior != 0 {
            assert_eq!(
                check(&world, "adrenaline_comedown").remaining_moves,
                u64::from(prior) * 100 - 199
            );
        }
        let mut copy = start(raw);
        copy.restore_snapshot(&world.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        copy.advance_time(1).unwrap();
        let left = prior.saturating_sub(2).saturating_add(60).min(300);
        assert_eq!(copy.native_modifiers().count(), 1);
        assert_eq!(
            check(&copy, "adrenaline_comedown").remaining_moves,
            u64::from(left) * 100
        );
        assert_eq!(copy.speed(), 90);
        copy.advance_time(left * 100).unwrap();
        assert_eq!(copy.speed(), 100);
    }
}

/// Stacking large electric and gas penalties cannot reduce CRT speed
/// below 25 or perception below one. Permanent effects stay unsupported.
#[test]
fn protected_stat_bounds_and_unsupported_effects() {
    let mut raw = source(&[
        ("zapped", 12, 1, 1),
        ("teargas", 12, 1, 1),
        ("dazed", 12, 5, 7),
        ("cig", 12, 3, 1),
    ]);
    raw["player"]["effects"]["cig"]["12"]["permanent"] = json!(true);
    let save = BnSave::parse(&encoded(raw), data()).unwrap();
    assert!(save
        .warnings()
        .iter()
        .any(|s| s.contains("Unsupported temporary")));
    assert!(save.warnings().iter().any(|s| s.contains("Other symptoms")));
    let mut world = fresh();
    world.import_bn_save(&save).unwrap();
    assert_eq!(world.speed(), 25);
    assert_eq!(world.perception(), 1);
    assert!(!world.native_modifier_active("cig"));
    world.advance_time(100).unwrap();
    assert_eq!(world.speed(), 82);
    assert_eq!(world.perception(), 3);
}

/// Reject invalid clocks, body parts, duplicate records, reordering and
/// modified rule hashes before replacing any part of the recipient world.
#[test]
fn corrupt_source_and_normalized_modifiers_are_atomic() {
    let raw = source(&[("zapped", 12, 2, 1), ("badpoison", 12, 5, 1)]);
    for (key, value) in [
        ("duration", 3),
        ("duration", -1),
        ("intensity", 2),
        ("bp", 10),
    ] {
        let mut changed = raw.clone();
        changed["player"]["effects"]["zapped"]["12"][key] = json!(value);
        assert!(BnSave::parse(&encoded(changed), data()).is_err());
    }
    let save = BnSave::parse(&encoded(raw), data()).unwrap();
    let normalized = serde_json::to_value(&save).unwrap();
    let mut old = normalized.clone();
    old["actors"].as_object_mut().unwrap().remove("modifiers");
    let old: BnSave = serde_json::from_value(old).unwrap();
    assert!(!old.includes_native_modifiers());
    let mut legacy = fresh();
    legacy.import_bn_save(&old).unwrap();
    assert_eq!(legacy.speed(), 100);
    assert!(!serde_json::to_value(legacy.snapshot().unwrap())
        .unwrap()
        .as_object()
        .unwrap()
        .contains_key("native_modifiers"));
    for alteration in 0..9 {
        let mut bad = normalized.clone();
        let init = &mut bad["actors"]["modifiers"];
        match alteration {
            0 => init["turn"] = json!(5),
            1 => init["rules"] = json!(0),
            2 => init["entries"][0]["part"] = json!("elbow"),
            3 => init["entries"][0]["id"] = json!("webbed"),
            4 => init["entries"][0]["seconds"] = json!(4),
            5 => init["entries"][0]["intensity"] = json!(2),
            6 => init["entries"][1] = init["entries"][0].clone(),
            7 => init["entries"].as_array_mut().unwrap().reverse(),
            _ => *init = Value::Null,
        }
        let mut world = fresh();
        if let Ok(bad) = serde_json::from_value::<BnSave>(bad) {
            assert!(world.import_bn_save(&bad).is_err(), "{alteration}");
        } else {
            assert_eq!(alteration, 8);
        }
        assert_eq!(bytes(&world), bytes(&fresh()));
    }
    let mut world = fresh();
    world.import_bn_save(&save).unwrap();
    let before = bytes(&world);
    let mut snapshot: Value = serde_json::from_slice(&before).unwrap();
    snapshot["native_modifiers"] = json!(0);
    let snapshot = serde_json::from_value(snapshot).unwrap();
    assert!(world
        .restore_snapshot(&snapshot, |_| unreachable!())
        .is_err());
    assert_eq!(bytes(&world), before);
    assert!(legacy
        .restore_snapshot(&world.snapshot().unwrap(), |_| unreachable!())
        .is_err());
}
