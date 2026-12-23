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

fn earlier(raw: Value) -> World<'static> {
    let mut world = fresh();
    world.import_bn_save(&before_last_turns(raw)).unwrap();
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
    assert_eq!(catalog.modifier_rules().len(), 39);
    let count: usize = catalog
        .modifier_rules()
        .map(|(_, rule)| 10 * usize::from(rule.max_intensity))
        .sum();
    assert_eq!(count, 1890);
    let poison = catalog.modifier_rule("poison").unwrap();
    assert_eq!(poison.values(1, false), [-2, -1, -2, 0, 0]);
    assert_eq!(poison.values(1, true), [0, -1, -1, 0, 0]);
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
    let mut world = earlier(raw.clone());
    assert!(check(&world, "badpoison").resisted);
    assert_eq!(world.load().capacity_mg, 41_000_000);
    assert_eq!(world.perception(), 6);
    assert_eq!(world.speed(), 72);
    world.advance_time(199).unwrap();
    assert_eq!(check(&world, "antitoxin").remaining_moves, 1);
    assert!(world.native_modifier_active("antitoxin"));
    let mut resumed = earlier(raw.clone());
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
    let mut resistant = earlier(raw);
    resistant.advance_time(200).unwrap();
    assert_eq!(resistant.speed(), 72);
    assert_eq!(resistant.load().capacity_mg, 41_000_000);
}

/// From wave 2 an effect still acts in the second in which its time runs out,
/// as in BN. Import one save under both rules and compare them second by
/// second. The adrenaline also restores stamina once more.
#[test]
fn imported_effects_gain_the_last_second_of_bn() {
    let rows = [
        ("antitoxin", 12, 2, 1),
        ("badpoison", 12, 3, 1),
        ("paralyzepoison", 12, 4, 6),
    ];
    let (mut new, mut old) = (start(source(&rows)), earlier(source(&rows)));
    for second in 0..6 {
        for (id, _, seconds, _) in rows {
            assert_eq!(new.native_modifier_active(id), second <= seconds, "{id}");
            assert_eq!(old.native_modifier_active(id), second < seconds, "{id}");
        }
        assert_eq!(
            new.native_modifiers().any(|e| e.resisted),
            (0..=2).contains(&second)
        );
        for world in [&mut new, &mut old] {
            world.advance_time(100).unwrap();
        }
    }
    assert_eq!(new.native_modifiers().count(), 0);

    let raw = source(&[("adrenaline", 12, 1, 1)]);
    let regen = data().stamina_rules().regen;
    for (mut world, last) in [(start(raw.clone()), 2), (earlier(raw), 1)] {
        world.advance_time(last * 100).unwrap();
        assert_eq!(world.survivor().unwrap().stamina, 7654 + last * (regen + 2));
        assert_eq!(check(&world, "adrenaline_comedown").remaining_moves, 6000);
        assert_eq!(world.native_modifiers().count(), 1);
    }
}

/// Countdown effects use their saved level at import. The first whole turn
/// recalculates it and every part contributes independently until expiry.
#[test]
fn duration_scaled_effects_and_each_body_part() {
    let mut world = earlier(source(&[
        ("stimpack", 12, 51, 1),
        ("blisters", 4, 1, 1),
        ("blisters", 5, 2, 1),
    ]));
    // Isolate stat scaling from the independent pain of the two blisters.
    world.seed_combat(15);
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
        let mut world = earlier(raw.clone());
        assert_eq!(world.speed(), if prior == 0 { 120 } else { 110 });
        world.advance_time(199).unwrap();
        if prior != 0 {
            assert_eq!(
                check(&world, "adrenaline_comedown").remaining_moves,
                u64::from(prior) * 100 - 199
            );
        }
        let mut copy = earlier(raw);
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
/// below 25 or perception below one. A permanent effect has no behaviour.
#[test]
fn protected_stat_bounds_and_unsupported_effects() {
    let mut raw = source(&[
        ("zapped", 12, 1, 1),
        ("teargas", 12, 1, 1),
        ("dazed", 12, 5, 7),
        ("cig", 12, 3, 1),
    ]);
    raw["player"]["effects"]["cig"]["12"]["permanent"] = json!(true);
    let save = BnSave::parse(&encoded(raw.clone()), data()).unwrap();
    assert!(save
        .warnings()
        .iter()
        .any(|s| s.contains("kept without their behaviour")));
    assert!(save
        .warnings()
        .iter()
        .any(|s| s.contains("additional behavior")));
    let kept = start(raw.clone());
    assert!(kept
        .dormant_effects()
        .any(|e| e.id == "cig" && e.remaining_seconds.is_none()));
    let mut world = earlier(raw);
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

fn seeded(raw: Value, seed: u64) -> World<'static> {
    let mut w = start(raw);
    w.seed_combat(seed);
    w
}

fn patient(w: &World<'_>) -> crt_core::EffectSymptoms {
    w.needs().unwrap().effect_symptoms.unwrap()
}

/// Compare the actual BN odds, including both numerator and denominator,
/// the tick interval, a negative chance and the zero amount display rule.
#[test]
fn symptom_profiles_distinguish_rolls_from_numeric_changes() {
    let profiles = |id: &str, level, reduced| {
        data()
            .modifier_rule(id)
            .unwrap()
            .symptom_profiles(level, reduced)
    };
    let migo = profiles("migo_atmosphere", 2, false);
    assert_eq!(migo["COUGH"], [0, 0, 0, 4000, 0, 0]);
    assert_eq!(migo["VOMIT"], [0, 0, 0, 4000, 0, 0]);
    let reduced = profiles("migo_atmosphere", 2, true);
    assert_eq!(reduced["COUGH"][3], 2000);
    assert_eq!(reduced["VOMIT"][3], 1000);
    assert!(profiles("migo_atmosphere", 1, false).is_empty());
    assert_eq!(profiles("drunk", 1, false)["SLEEP"], [18000, 0, 0, 0, 0, 0]);
    assert_eq!(
        profiles("badpoison", 1, true)["HURT"],
        [1, 0, 0, 2778, 1, 0]
    );
    assert_eq!(
        profiles("smoke", 1, false)["COUGH"],
        [0, 0, 0, 100000, 0, 1]
    );
    assert_eq!(
        profiles("adrenaline", 1, false)["STAMINA"],
        [2, 0, 0, 0, 0, 0]
    );
    let mut fields = 0;
    for (_, rule) in data().modifier_rules() {
        for level in 1..=rule.max_intensity {
            for resisted in [false, true] {
                fields += 6 * rule.symptom_profiles(level, resisted).len();
            }
        }
    }
    assert_eq!(fields, 648);
    assert_eq!(
        profiles("poison", 1, false)["PAIN"],
        [1, 0, 20, 33333, 1, 0]
    );
    assert_eq!(profiles("poison", 1, true)["HURT"], [1, 0, 0, 1852, 1, 0]);
}

/// The final active second must still restore two stamina. The comedown
/// subtracts two on its first second, including after a partial-turn load.
#[test]
fn symptom_stamina_uses_the_effect_before_expiry() {
    let raw = source(&[("adrenaline", 12, 1, 1)]);
    let regen = data().stamina_rules().regen;
    let mut w = earlier(raw.clone());
    let mut direct = w.clone();
    direct.advance_time(200).unwrap();
    w.advance_time(99).unwrap();
    let mut copy = earlier(raw);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    copy.advance_time(1).unwrap();
    assert_eq!(copy.survivor().unwrap().stamina, 7654 + regen + 2);
    assert!(copy.native_modifier_active("adrenaline_comedown"));
    copy.advance_time(100).unwrap();
    assert_eq!(copy.survivor().unwrap().stamina, 7654 + 2 * regen);
    assert_eq!(bytes(&direct), bytes(&copy));
    let mut rush = seeded(source(&[("stimpack", 12, 51, 1)]), 42);
    assert!(rush.modifier_symptoms(check(&rush, "stimpack")).is_empty());
    rush.advance_time(100).unwrap();
    assert_eq!(rush.survivor().unwrap().stamina, 7654 + regen);
    assert_eq!(
        rush.modifier_symptoms(check(&rush, "stimpack")),
        [crt_core::Symptom::Stamina]
    );
    rush.advance_time(100).unwrap();
    assert!((4..=8).contains(&(rush.survivor().unwrap().stamina - 7654 - 2 * regen)));
    assert!(rush.modifier_symptoms(check(&rush, "stimpack")).is_empty());
}

/// Check raw health, health target, fatigue and pain relief at the actual
/// imported turn. Fatigue changes stop while sleeping. Recovery continues
/// on calendar boundaries even when every imported effect has expired.
#[test]
fn symptom_ticks_use_the_native_calendar_and_do_not_reapply_initial_amounts() {
    let mut raw = source(&[("meth", 12, 1, 1)]);
    raw["turn"] = json!(7199);
    let mut w = start(raw.clone());
    w.advance_time(99).unwrap();
    let n = w.needs().unwrap();
    assert_eq!((n.health, patient(&w).health_target, n.fatigue), (0, 0, 90));
    w.advance_time(1).unwrap();
    let n = w.needs().unwrap();
    assert_eq!(
        (n.health, patient(&w).health_target, n.fatigue),
        (-1, -1, 80)
    );
    let mut sleeping = start(raw);
    sleeping.sleep(100).unwrap();
    assert_eq!(sleeping.needs().unwrap().fatigue, 90);
    let mut raw = source(&[("drunk", 12, 100, 1)]);
    raw["turn"] = json!(269);
    raw["player"]["pain"] = json!(17);
    raw["player"]["pkill"] = json!(2);
    let mut w = start(raw);
    assert_eq!(w.perceived_pain(), 15);
    assert_eq!(
        w.modifier_symptoms(check(&w, "drunk")),
        [crt_core::Symptom::Painkiller]
    );
    w.advance_time(100).unwrap();
    assert_eq!((patient(&w).painkiller, w.perceived_pain()), (3, 14));
    w.advance_time(3000).unwrap();
    assert_eq!(patient(&w).painkiller, 2);
    w.advance_time(7000).unwrap();
    assert_eq!(patient(&w).painkiller, 3);
    assert_eq!(w.native_modifiers().count(), 0);
    w.advance_time(23100).unwrap();
    assert_eq!(patient(&w).painkiller, 2);
    assert_eq!(patient(&w).last_sleep_turn, 0);
}

/// A blister can hurt the right arm through a jacket and a dressing.
/// Its pain cap cannot reduce existing pain. The same injury on a vital
/// body part can kill, and an empty arm fractures without killing.
#[test]
fn symptom_damage_preserves_dressings_and_uses_the_named_part() {
    let mut raw = source(&[("blisters", 5, 1, 1), ("bandaged", 5, 200, 1)]);
    let mut w = seeded(raw.clone(), 7);
    let arm = w.injuries().unwrap().part(BodyPart::ArmR).hp;
    w.advance_time(100).unwrap();
    let inj = w.injuries().unwrap();
    assert_eq!(inj.pain(), 1);
    assert_eq!(inj.part(BodyPart::ArmR).hp, arm - 1);
    assert_eq!(inj.part(BodyPart::ArmR).bandage_seconds, 199);
    assert!(inj.part(BodyPart::ArmR).bandaged);
    assert_eq!(
        (patient(&w).last_pain_turn, patient(&w).last_hurt_turn),
        (1, 1)
    );
    raw["player"]["pain"] = json!(41);
    raw["player"]["body"]["arm_r"]["hp_cur"] = json!(1);
    let mut fractured = seeded(raw, 7);
    fractured.advance_time(100).unwrap();
    assert!(fractured.injuries().unwrap().part(BodyPart::ArmR).fractured);
    assert_eq!(fractured.injuries().unwrap().pain(), 41);
    assert!(fractured.hp() > 0);
    let mut raw = source(&[("blisters", 12, 1, 1)]);
    raw["player"]["body"]["torso"]["hp_cur"] = json!(1);
    let mut fatal = seeded(raw, 7);
    fatal.advance_time(1000).unwrap();
    assert_eq!((fatal.hp(), fatal.elapsed_moves()), (0, 100));
}

/// Keep the final second of antitoxin and cough suppression effective.
/// Identical seeded rolls outside the protected interval must still fire.
#[test]
fn symptom_resistance_and_suppression_end_on_the_correct_second() {
    for resistant in [false, true] {
        let mut raw = source(&[("badpoison", 12, 1, 1)]);
        if resistant {
            raw["player"]["effects"]["antitoxin"] =
                source(&[("antitoxin", 12, 1, 1)])["player"]["effects"]["antitoxin"].clone();
        }
        let mut w = seeded(raw, 1);
        w.advance_time(100).unwrap();
        assert_eq!(w.injuries().unwrap().pain(), if resistant { 0 } else { 2 });
    }
    let mut w = seeded(
        source(&[("smoke", 12, 2, 1), ("cough_suppress", 12, 1, 1)]),
        36,
    );
    let regen = data().stamina_rules().regen;
    w.advance_time(100).unwrap();
    assert_eq!(patient(&w).last_harmful_cough, 0);
    assert_eq!(w.survivor().unwrap().stamina, 7654 + regen);
    w.advance_time(100).unwrap();
    assert_eq!(patient(&w).last_harmful_cough, 2);
    assert_eq!(w.needs().unwrap().infestation.unwrap().last_cough_turn, 2);
    assert_eq!(
        w.survivor().unwrap().stamina,
        7654 + regen * 2 - w.stamina_max() / 20
    );
    for thirsty in [19, 20, 25] {
        let mut raw = source(&[("datura", 12, 1, 1)]);
        raw["player"]["thirst"] = json!(thirsty);
        let mut w = seeded(raw, 36);
        w.advance_time(100).unwrap();
        assert_eq!(w.needs().unwrap().thirst, thirsty.max(20));
    }
}

/// Time a resisted and an unresisted migo roll against the same saved
/// second. A separate vomiting event must wake the sleeper and empty food.
#[test]
fn symptom_nausea_uses_the_effect_interval_and_wakes_a_sleeper() {
    for resistant in [false, true] {
        let mut raw = source(&[("migo_atmosphere", 12, 6, 2)]);
        raw["turn"] = json!(99);
        raw["player"]["stomach"]["calories"] = json!(95);
        if resistant {
            raw["player"]["traits"] = json!(["POISRESIST"]);
        }
        let mut w = seeded(raw, 113);
        w.advance_time(100).unwrap();
        assert_eq!(
            w.needs().unwrap().stomach_kcal,
            if resistant { 95 } else { 0 }
        );
    }
    let mut raw = source(&[("fetid_goop", 12, 1, 1)]);
    raw["player"]["stomach"]["calories"] = json!(95);
    let mut w = seeded(raw.clone(), 26);
    w.advance_time(99).unwrap();
    let mut copy = seeded(raw, 26);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    copy.sleep(3000).unwrap();
    assert_eq!(copy.elapsed_moves(), 100);
    let n = copy.needs().unwrap();
    assert_eq!(
        (n.stomach_kcal, n.infestation.unwrap().last_vomit_turn),
        (0, 1)
    );
}

/// Two independent coughs in one paid action cost 80 moves each. During
/// work only the first affected second is credited and the item remains.
#[test]
fn symptom_cough_costs_stack_and_work_stops_before_spending_components() {
    use crt_core::{crafting::RecipeCatalog, Action, Outcome};
    let raw = source(&[("smoke", 12, 1, 1), ("teargas", 12, 1, 1)]);
    let mut w = earlier(raw);
    w.seed_combat(189);
    // Tear gas slows the initial wait. Both effects expire before the
    // two coughing penalties are paid at full speed.
    assert_eq!(w.elapsed_cost(100), 112);
    assert_eq!(w.apply(Action::Wait), Outcome::Waited);
    assert_eq!(w.elapsed_moves(), 112 + 2 * 80);
    let mut w = seeded(source(&[("smoke", 12, 1, 1)]), 36);
    w.enable_mobility(0).unwrap();
    let recipes = RecipeCatalog::from_json(
        r#"{"type":"recipe","result":"rag","time":"1m","components":[[["rock",1]]]}"#,
    )
    .unwrap();
    let rock = data().item_kind("rock").unwrap();
    let item = w.instances().find(|i| i.kind == rock).unwrap();
    assert_eq!(w.count(rock), 1);
    assert!(!w.craft(&recipes, "rag", 1).unwrap().completed);
    assert_eq!(w.current_craft().unwrap().worked, 100);
    assert_eq!(w.instance(item.id), Some(item));
}

/// A blackout stops work on the first second. Resolve the same pending
/// sleep from a snapshot and ensure the sleep does not repeat on waking.
#[test]
fn symptom_blackout_can_be_resumed_once() {
    let raw = source(&[("drunk", 12, 1, 4)]);
    let mut w = seeded(raw.clone(), 197);
    w.advance_time(5000).unwrap();
    assert_eq!((patient(&w).last_sleep_turn, w.elapsed_moves()), (1, 100));
    let mut copy = seeded(raw, 197);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    for world in [&mut w, &mut copy] {
        assert!(world.resolve_effect_sleep().unwrap());
        assert!(world.elapsed_moves() > 100);
        assert!(!world.resolve_effect_sleep().unwrap());
    }
    assert_eq!(bytes(&w), bytes(&copy));
}

/// Do not accept an invented event in the future or a changed baseline,
/// and keep the live world unchanged after each failed restore.
#[test]
fn symptom_snapshot_and_baseline_are_validated_before_replacement() {
    let raw = source(&[("smoke", 12, 2, 1)]);
    let save = BnSave::parse(&encoded(raw.clone()), data()).unwrap();
    assert!(save.includes_effect_symptoms());
    let mut bad = serde_json::to_value(&save).unwrap();
    bad["actors"]["modifiers"]["symptoms"]["painkiller"] = json!(40);
    let mut w = fresh();
    assert!(w
        .import_bn_save(&serde_json::from_value(bad).unwrap())
        .is_err());
    let mut w = start(raw);
    let first = bytes(&w);
    let mut bad: Value = serde_json::from_slice(&first).unwrap();
    bad["needs"]["effect_symptoms"]["painkiller"] = json!(42);
    assert!(w
        .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
        .is_err());
    assert_eq!(first, bytes(&w));
    w.advance_time(100).unwrap();
    let before = bytes(&w);
    for (key, value) in [
        ("health_target", 201),
        ("last_hurt_turn", 2),
        ("pending_sleep_seconds", 120),
        ("health_fraction", -10000),
        ("target_fraction", 10000),
    ] {
        let mut bad: Value = serde_json::from_slice(&before).unwrap();
        bad["needs"]["effect_symptoms"][key] = json!(value);
        assert!(
            w.restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
                .is_err(),
            "{key}"
        );
        assert_eq!(before, bytes(&w));
    }
}
