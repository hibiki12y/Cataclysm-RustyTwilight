//! Small native character files with the same body-part keys and seconds
//! as the full SQLite survivors. Use the public action and restore paths.
use super::*;
use crt_core::{
    Action, CombatCondition,
    FieldKind::{FungalHaze, FungicidalGas},
    FungalInfection, Outcome,
};

fn patient(seconds: u32, level: u8, traits: &[&str]) -> Value {
    let mut raw = fixture();
    raw["turn"] = json!(43200);
    raw["player"]["traits"] = json!(traits);
    raw["player"]["worn"] = json!([]);
    raw["player"]["inv"] = json!([
        {"typeid":"antifungal","charges":5},
        {"typeid":"fungicide","charges":400}
    ]);
    if seconds > 0 {
        raw["player"]["effects"]["fungus"]["12"] = json!({
            "eff_type":"fungus","bp":"num_bp","duration":seconds,"intensity":level
        });
    }
    raw
}

fn game(raw: &Value) -> World<'static> {
    setup_patient(raw, 29, fresh())
}

/// The patient under the rules of 0.208.0, see `before_last_turns`.
fn earlier_game(raw: &Value) -> World<'static> {
    setup_import(&before_last_turns(raw.clone()), 29, fresh())
}

fn setup_patient(raw: &Value, seed: u64, w: World<'static>) -> World<'static> {
    let save = BnSave::parse(&encoded(raw.clone()), data()).unwrap();
    setup_import(&save, seed, w)
}

fn setup_import(save: &BnSave, seed: u64, mut w: World<'static>) -> World<'static> {
    w.import_bn_save(save).unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    save.apply_combat_conditions(&mut w).unwrap();
    w.enable_lifecycle(81).unwrap();
    w.enable_environment(save.calendar(), seed).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    w.enable_fungal_monsters().unwrap();
    w.enable_fungal_infections().unwrap();
    w
}

fn resume(start: &World<'static>, w: &World<'_>) -> World<'static> {
    let mut copy = start.clone();
    copy.restore_snapshot(
        &serde_json::from_slice(&bytes(w)).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    assert_eq!(bytes(&copy), bytes(w));
    copy
}

fn item(w: &World<'_>, name: &str) -> u64 {
    w.instances()
        .find(|i| w.item_id(i.kind) == name)
        .unwrap()
        .id
}

fn stage(w: &World<'_>, seconds: u32, intensity: u8) {
    assert_eq!(
        w.fungal_infection(),
        Some(FungalInfection { seconds, intensity })
    );
}

/// BN compares the old duration strictly against one or six hours.
/// Save one move before a boundary, then check both the transition and
/// the permanent stage, which stops advancing after the last transition.
#[test]
fn fungal_clock_preserves_partial_seconds_and_strict_boundaries() {
    for (level, threshold) in [(1, 3600), (2, 21600)] {
        let start = game(&patient(threshold - 1, level, &[]));
        let mut w = start.clone();
        assert_eq!(w.speed(), 90);
        w.advance_time(299).unwrap();
        stage(&w, threshold + 1, level);
        let mut copy = resume(&start, &w);
        copy.advance_time(1).unwrap();
        stage(&copy, threshold + 2, level + 1);
        let mut all = start.clone();
        all.advance_time(300).unwrap();
        assert_eq!(bytes(&all), bytes(&copy));
        if level == 2 {
            copy.advance_time(1000).unwrap();
            stage(&resume(&start, &copy), 21602, 3);
        }
    }
}

/// Resistance halves the speed penalty without delaying promotion.
/// Antitoxin can wear off between two adjacent saved seconds.
#[test]
fn fungal_resistance_tracks_the_patient_and_the_effect_expiry() {
    let mut resistant = game(&patient(3601, 1, &["POISRESIST"]));
    assert_eq!(resistant.speed(), 95);
    resistant.advance_time(100).unwrap();
    stage(&resistant, 3602, 2);
    let mut raw = patient(3600, 1, &[]);
    raw["player"]["effects"]["antitoxin"]["12"] =
        json!({"bp":12,"eff_type":"antitoxin","duration":2,"intensity":1});
    let initial = earlier_game(&raw);
    let mut w = initial.clone();
    w.advance_time(199).unwrap();
    assert_eq!(w.speed(), 95);
    let mut copy = resume(&initial, &w);
    copy.advance_time(1).unwrap();
    assert_eq!(resume(&initial, &copy).speed(), 90);
    stage(&copy, 3602, 2);
}

/// Unprotected eyes and mouth each add 600 seconds. Haze resets even a
/// late infection to stage one, then one tick may promote it only once.
#[test]
fn fungal_haze_resets_the_stage_and_respects_immunity() {
    for (seconds, level, after, next) in [(0, 0, 1201, 1), (3602, 2, 4803, 2), (21602, 3, 22803, 2)]
    {
        let start = game(&patient(seconds, level, &[]));
        let mut w = start.clone();
        w.add_field(w.player(), FungalHaze, 1).unwrap();
        w.advance_time(99).unwrap();
        assert_eq!(w.fungal_infection(), start.fungal_infection());
        let mut copy = resume(&start, &w);
        copy.advance_time(1).unwrap();
        stage(&copy, after, next);
        let mut again = resume(&start, &copy);
        again.advance_time(100).unwrap();
        stage(&again, after + 1201, next);
    }
    let mut w = game(&patient(0, 0, &["M_IMMUNE"]));
    w.add_field(w.player(), FungalHaze, 3).unwrap();
    assert_eq!(w.field_exposure(FungalHaze), 0);
    w.advance_time(200).unwrap();
    assert!(w.fungal_infection().is_none());
    let mut mycus = game(&patient(3600, 1, &["THRESH_MYCUS"]));
    mycus.advance_time(100).unwrap();
    assert!(mycus.fungal_infection().is_none());
    assert_eq!(mycus.exposure().unwrap().fungal_penalty, 0);
}

/// Antifungal tablets clear the infection while both local spore clocks
/// keep running. A second tablet still consumes exactly one dose.
#[test]
fn fungal_tablets_preserve_spores_and_the_remaining_packet_on_reload() {
    let mut raw = patient(21599, 2, &[]);
    raw["player"]["effects"]["spores"] = json!({
        "0":{"bp":"torso","eff_type":"spores","duration":540,"intensity":2},
        "4":{"bp":"arm_l","eff_type":"spores","duration":340,"intensity":3}
    });
    let start = game(&raw);
    let mut w = start.clone();
    let id = item(&w, "antifungal");
    for remaining in [4, 3] {
        assert_eq!(
            w.apply(Action::Consume(id)),
            Outcome::Consumed(data().item_kind("antifungal").unwrap())
        );
        let copy = resume(&start, &w);
        assert_eq!(
            copy.native_modifiers().filter(|m| m.id == "spores").count(),
            2
        );
        assert_eq!(copy.food(id).unwrap().portions, remaining);
        assert!(copy.fungal_infection().is_none());
        assert_eq!(copy.exposure().unwrap().fungal_penalty, 0);
        w = copy;
    }
}

/// Oral agricultural powder uses the medicine's own health and stimulant
/// modifiers, including the three-dose stimulant cap, even after a cure.
#[test]
fn fungal_powder_treats_each_dose_as_a_physical_consumable() {
    let start = game(&patient(3600, 1, &[]));
    let mut w = start.clone();
    let id = item(&w, "fungicide");
    let stats = w.food(id).unwrap().stats;
    assert_eq!(
        (stats.healthy, stats.stimulant, stats.portions),
        (-7, -7, 400)
    );
    for i in 1..=4 {
        let expected = -7 * i.min(3);
        assert_eq!(w.after_consuming(id).unwrap().stimulant, expected);
        assert_eq!(
            w.apply(Action::Consume(id)),
            Outcome::Consumed(data().item_kind("fungicide").unwrap())
        );
        w = resume(&start, &w);
        assert_eq!(w.needs().unwrap().stimulant, expected);
        assert_eq!(w.food(id).unwrap().portions, 400 - i as u16);
        assert_eq!(
            w.training().unwrap().effective_morale(),
            [-15, -21, -25, -29][i as usize - 1]
        );
    }
}

/// Fungicidal gas poisons a human. Crossing the fungal threshold adds
/// severe poisoning and whole-body damage, never a venom debuff.
#[test]
fn fungal_gas_distinguishes_a_mycus_patient_and_poison_clocks() {
    for traits in [&[][..], &["THRESH_MYCUS"][..]] {
        let start = game(&patient(0, 0, traits));
        let mut w = start.clone();
        w.add_field(w.player(), FungicidalGas, 2).unwrap();
        w.advance_time(100).unwrap();
        let conditions = resume(&start, &w).combat_conditions();
        assert_eq!(conditions[&CombatCondition::Poisoned], 2000);
        assert_eq!(
            conditions.contains_key(&CombatCondition::BadlyPoisoned),
            !traits.is_empty()
        );
        assert!(!conditions.contains_key(&CombatCondition::Weakened));
        assert_eq!(w.damage_taken() > 0, !traits.is_empty());
    }
}

/// Reject edits to the time, amount, resulting stage and derived speed.
/// A failed restore must leave the receiving world unchanged.
#[test]
fn fungal_history_rejects_inconsistent_contacts_and_penalties_atomically() {
    let start = game(&patient(0, 0, &[]));
    let mut w = start.clone();
    w.add_field(w.player(), FungalHaze, 1).unwrap();
    w.advance_time(100).unwrap();
    for (field, value) in [
        ("/hazards/fungus/history/0/at", json!(2)),
        ("/hazards/fungus/history/0/cause/haze", json!(3)),
        ("/hazards/fungus/history/0/result/seconds", json!(1)),
        ("/hazards/fungus/history/0/result/intensity", json!(2)),
        ("/hazards/fungus/last_spasm", json!(2)),
        ("/exposure/fungal_penalty", json!(5)),
    ] {
        let mut edited: Value = serde_json::from_slice(&bytes(&w)).unwrap();
        *edited["environment"].pointer_mut(field).unwrap() = value;
        let mut other = start.clone();
        assert!(
            other
                .restore_snapshot(&serde_json::from_value(edited).unwrap(), |_| unreachable!())
                .is_err(),
            "{field}"
        );
        assert_eq!(bytes(&other), bytes(&start));
    }
}

fn powder_memory(minutes: u32) -> Value {
    let mut raw = patient(0, 0, &[]);
    raw["player"]["morale"] = json!([
        {"type":"morale_food_bad", "subtype":{"subtype_type":"by_item","item_type":"other"}, "bonus":-2},
        {"type":"morale_food_bad","subtype":{"subtype_type":"by_item","item_type":"fungicide"},
         "bonus":-15,"duration":43200,"decay_start":21600,"age":minutes*60}
    ]);
    raw
}

/// Import a powder dose from nine hours ago, then consume another one.
/// The previous seven points contribute to a new sixteen-point penalty. The
/// dose of a former follower can have any age in seconds, but no other clock.
#[test]
fn fungal_morale_reapplies_the_net_penalty_and_checks_the_native_clock() {
    let start = game(&powder_memory(540));
    let mut w = start.clone();
    assert_eq!(w.training().unwrap().effective_morale(), -7);
    let id = item(&w, "fungicide");
    assert!(matches!(w.apply(Action::Consume(id)), Outcome::Consumed(_)));
    assert_eq!(
        resume(&start, &w).training().unwrap().effective_morale(),
        -16
    );
    for (key, value) in [
        ("bonus", json!(-91)),
        ("bonus", json!(0)),
        ("duration", json!(0)),
        ("decay_start", json!(21601)),
        ("age", json!(43200)),
        ("age", json!(-1)),
    ] {
        let mut bad = powder_memory(540);
        bad["player"]["morale"][1][key] = value;
        assert!(BnSave::parse(&encoded(bad), data()).is_err(), "{key}");
    }
    let mut follower = powder_memory(0);
    follower["player"]["morale"][1]["age"] = json!(1);
    let w = game(&follower);
    assert_eq!(w.training().unwrap().effective_morale(), -15);
    let mut duplicate = powder_memory(0);
    let row = duplicate["player"]["morale"][1].clone();
    duplicate["player"]["morale"]
        .as_array_mut()
        .unwrap()
        .push(row);
    assert!(BnSave::parse(&encoded(duplicate), data()).is_err());
}

/// A partial BN minute counts only after its last move. The old dose
/// expires in the same tick whether or not the survivor saved at move 99.
#[test]
fn fungal_morale_ages_on_native_calendar_boundaries() {
    for (minutes, before, after) in [(360, -15, -14), (719, 0, 0)] {
        let mut raw = powder_memory(minutes);
        raw["turn"] = json!(43_259);
        let start = game(&raw);
        let mut w = start.clone();
        w.advance_time(99).unwrap();
        assert_eq!(w.training().unwrap().effective_morale(), before);
        let mut copy = resume(&start, &w);
        copy.advance_time(1).unwrap();
        assert_eq!(copy.training().unwrap().effective_morale(), after);
        let mut all = start.clone();
        all.advance_time(100).unwrap();
        assert_eq!(bytes(&all), bytes(&resume(&start, &copy)));
        let saved: Value = serde_json::from_slice(&bytes(&copy)).unwrap();
        assert_eq!(
            saved["training"]["ledger"].get("entries").is_none(),
            minutes == 719
        );
    }
}

/// Gourmands receive half the penalty per dose, truncated toward zero,
/// and the normal single dose sets the cap for their repeated use.
#[test]
fn fungal_morale_gourmand_caps_the_stacked_penalty() {
    let start = game(&patient(0, 0, &["GOURMAND"]));
    let mut w = start.clone();
    let id = item(&w, "fungicide");
    for expected in [-7, -9, -11, -13, -14, -15, -15] {
        assert!(matches!(w.apply(Action::Consume(id)), Outcome::Consumed(_)));
        assert_eq!(w.training().unwrap().effective_morale(), expected);
    }
    resume(&start, &w);
}

/// Two independent exposures extend each clock. Save partway through
/// the second contact and check both the BN attributes and final expiry
/// after leaving the cloud. A zero-duration BN effect lasts one last turn.
#[test]
fn fungal_gas_doses_stack_and_expire_outside_the_cloud() {
    for (traits, strength, perception, severe) in [
        (&[][..], 6, 6, false),
        (&["POISRESIST"][..], 8, 7, false),
        (&["THRESH_MYCUS"][..], 3, 4, true),
        (&["THRESH_MARLOSS", "POISRESIST"][..], 7, 5, true),
    ] {
        let start = game(&patient(0, 0, traits));
        let mut w = start.clone();
        w.add_field(w.player(), FungicidalGas, 2).unwrap();
        w.advance_time(199).unwrap();
        let mut copy = resume(&start, &w);
        copy.advance_time(1).unwrap();
        w.advance_time(1).unwrap();
        assert_eq!(bytes(&copy), bytes(&w));
        let conditions = copy.combat_conditions();
        assert_eq!(conditions[&CombatCondition::Poisoned], 3900);
        assert_eq!(
            conditions.get(&CombatCondition::BadlyPoisoned).copied(),
            severe.then_some(3900)
        );
        assert_eq!(copy.load().capacity_mg, (13 + strength * 4) * 1_000_000);
        assert_eq!(copy.perception(), perception);
        assert_eq!(
            copy.speed() + copy.injuries().unwrap().speed_penalty(),
            if severe { 90 } else { 100 }
        );
        assert_eq!(
            copy.apply(Action::Step(crt_core::Direction::East)),
            Outcome::Moved
        );
        let until = copy.combat_conditions()[&CombatCondition::Poisoned];
        copy.advance_time((until - 1) as u32).unwrap();
        let mut tail = resume(&start, &copy);
        assert_eq!(tail.combat_conditions()[&CombatCondition::Poisoned], 1);
        tail.advance_time(1).unwrap();
        assert!(tail.combat_conditions().is_empty());
        assert_eq!(tail.load().capacity_mg, start.load().capacity_mg);
        assert_eq!(resume(&start, &tail).perception(), start.perception());
    }
}

/// An existing antitoxin wears off inside an exposure. Imported badpoison
/// contributes only once until the longer gas dose takes over its clock.
#[test]
fn fungal_gas_resistance_and_imported_poison_do_not_double_count() {
    let mut raw = patient(0, 0, &["THRESH_MARLOSS"]);
    for (id, duration) in [("antitoxin", 2), ("poison", 2), ("badpoison", 3)] {
        raw["player"]["effects"][id]["12"] =
            json!({"bp":12,"eff_type":id,"duration":duration,"intensity":1});
    }
    let start = earlier_game(&raw);
    let mut w = start.clone();
    w.add_field(w.player(), FungicidalGas, 1).unwrap();
    w.advance_time(100).unwrap();
    assert_eq!(w.load().capacity_mg, 41_000_000);
    assert_eq!(w.perception(), 5);
    assert_eq!(w.combat_conditions()[&CombatCondition::Poisoned], 1200);
    assert_eq!(w.combat_conditions()[&CombatCondition::BadlyPoisoned], 1300);
    w = resume(&start, &w);
    w.advance_time(100).unwrap();
    assert_eq!(w.load().capacity_mg, 25_000_000);
    assert_eq!(w.perception(), 4);
    w.advance_time(100).unwrap();
    assert!(w.native_modifier_active("badpoison"));
    assert_eq!(w.load().capacity_mg, 25_000_000);
    w.advance_time(100).unwrap();
    assert!(!w.native_modifier_active("badpoison"));
    assert_eq!(w.load().capacity_mg, 25_000_000);
    assert_eq!(resume(&start, &w).perception(), 4);
}

/// Whole-body contact rolls a single amount. The six matching wounds
/// account for one pain increase, independently of normal poison pulses.
#[test]
fn fungal_gas_hurtall_applies_pain_once_for_six_parts() {
    let start = game(&patient(0, 0, &["THRESH_MYCUS", "POISRESIST"]));
    let mut w = start.clone();
    w.add_field(w.player(), FungicidalGas, 3).unwrap();
    w.advance_time(100).unwrap();
    let inj = w.injuries().unwrap();
    let lost = 84 - inj.part(BodyPart::Head).hp;
    assert!((3..=6).contains(&lost));
    for part in BodyPart::MAIN {
        assert_eq!(inj.part(part).hp, 84 - lost);
    }
    assert_eq!(inj.pain(), lost);
    assert_eq!(w.damage_taken(), 6 * lost);
    // With the same seed, the unresisted severe poison draws a separate
    // two-point pain pulse. It does not change the six wound amounts.
    let mut ordinary = game(&patient(0, 0, &["THRESH_MYCUS"]));
    ordinary
        .add_field(ordinary.player(), FungicidalGas, 3)
        .unwrap();
    ordinary.advance_time(100).unwrap();
    assert_eq!(ordinary.damage_taken(), w.damage_taken());
    assert_eq!(ordinary.injuries().unwrap().pain(), lost + 2);
    assert_eq!(
        ordinary
            .needs()
            .unwrap()
            .effect_symptoms
            .unwrap()
            .last_pain_turn,
        1
    );
    let mut saved: Value = serde_json::from_slice(&bytes(&w)).unwrap();
    let conditions = &mut saved["tactics"]["effects"]["conditions"];
    assert!(conditions.get("poisoned").is_some());
    for kind in ["poisoned", "badly_poisoned"] {
        let mut bad = saved.clone();
        bad["tactics"]["effects"]["conditions"][kind] = json!(180_101);
        let mut dst = start.clone();
        assert!(dst
            .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
            .is_err());
        assert_eq!(bytes(&dst), bytes(&start));
    }
}

/// An unprotected survivor can live long enough to hit the thirty-minute
/// gas cap. A very long dose must still inflict random pain and torso injury.
#[test]
fn fungal_gas_pulses_and_cap_survive_a_split_wait() {
    let start = game(&patient(0, 0, &[]));
    let mut w = start.clone();
    w.add_field(w.player(), FungicidalGas, 3).unwrap();
    w.advance_time(6500).unwrap();
    assert_eq!(w.combat_conditions()[&CombatCondition::Poisoned], 180000);
    assert_eq!(
        w.apply(Action::Step(crt_core::Direction::East)),
        Outcome::Moved
    );
    let mut all = w.clone();
    all.advance_time(60000).unwrap();
    w.advance_time(30099).unwrap();
    let mut copy = resume(&start, &w);
    copy.advance_time(29901).unwrap();
    let state = copy.needs().unwrap().effect_symptoms.unwrap();
    assert!(state.last_hurt_turn > 0 && state.last_pain_turn > 0);
    assert!(copy.injuries().unwrap().part(BodyPart::Torso).hp < 84);
    assert_eq!(all.injuries(), copy.injuries());
    assert_eq!(all.combat_conditions(), copy.combat_conditions());
    assert_eq!(all.needs().unwrap().effect_symptoms, Some(state));
    resume(&start, &copy);
}

/// The imported poisons use BN's full thirty-minute limit and resistance
/// table. No attack clock may shorten the duration or double their damage.
#[test]
fn fungal_native_poison_respects_both_duration_limits() {
    for trait_id in [None, Some("POISRESIST")] {
        let traits: Vec<_> = trait_id.into_iter().collect();
        let mut raw = patient(0, 0, &traits);
        for id in ["poison", "badpoison"] {
            raw["player"]["effects"][id]["12"] =
                json!({"bp":12,"eff_type":id,"duration":1800,"intensity":1});
        }
        let start = game(&raw);
        let mut w = start.clone();
        assert!(w.combat_conditions().is_empty());
        assert_eq!(w.native_modifiers().count(), 2);
        assert_eq!(
            w.load().capacity_mg,
            if traits.is_empty() {
                25_000_000
            } else {
                41_000_000
            }
        );
        assert_eq!(w.perception(), if traits.is_empty() { 4 } else { 5 });
        assert_eq!(w.speed(), 90);
        w.advance_time(99).unwrap();
        let mut copy = resume(&start, &w);
        copy.advance_time(1).unwrap();
        for e in copy.native_modifiers() {
            assert_eq!(e.remaining_moves, 179_900);
            assert_eq!(e.resisted, !traits.is_empty());
            assert_eq!(
                copy.modifier_symptoms(e),
                [crt_core::Symptom::Pain, crt_core::Symptom::Damage]
            );
        }
        for id in ["poison", "badpoison"] {
            for n in [-1, 1801] {
                let mut bad = raw.clone();
                bad["player"]["effects"][id]["12"]["duration"] = json!(n);
                assert!(BnSave::parse(&encoded(bad), data()).is_err());
            }
        }
    }
}

/// A fast native survivor can swallow an antifungal tablet before the
/// next whole second. Restore that treatment before advancing another tick.
#[test]
fn fungal_cure_before_the_first_whole_second_keeps_the_spent_dose() {
    let mut raw = patient(120, 1, &[]);
    raw["player"]["speed"] = json!(400);
    let start = game(&raw);
    let mut w = start.clone();
    let id = item(&w, "antifungal");
    assert!(matches!(w.apply(Action::Consume(id)), Outcome::Consumed(_)));
    assert!(
        (1..100).contains(&w.elapsed_moves()),
        "elapsed {}",
        w.elapsed_moves()
    );
    assert!(w.fungal_infection().is_none());
    let mut copy = resume(&start, &w);
    assert_eq!(copy.food(id).unwrap().portions, 4);
    copy.advance_time(100).unwrap();
    assert!(resume(&start, &copy).fungal_infection().is_none());
}

/// This dose dislodges spores five moves into the first second without
/// spawning a monster. The next second is still too late for that dose.
#[test]
fn fungal_powder_can_clear_spores_between_whole_seconds() {
    let mut raw = patient(0, 0, &[]);
    raw["player"]["speed"] = json!(400);
    raw["player"]["effects"]["spores"]["0"] =
        json!({"bp":"torso","eff_type":"spores","duration":540,"intensity":2});
    let start = game(&raw);
    let mut w = start.clone();
    w.advance_time(5).unwrap();
    assert!(w.native_modifier_active("spores"));
    let id = item(&w, "fungicide");
    assert!(matches!(w.apply(Action::Consume(id)), Outcome::Consumed(_)));
    assert!((6..100).contains(&w.elapsed_moves()));
    assert!(!w.native_modifier_active("spores"));
    assert!(w.monsters().is_empty());
    let copy = resume(&start, &w);
    assert!(!copy.native_modifier_active("spores"));
    assert_eq!(copy.food(id).unwrap().portions, 399);
    for future in [1, u64::MAX] {
        let mut changed: Value = serde_json::from_slice(&bytes(&w)).unwrap();
        changed["environment"]["hazards"]["fungus"]["cleared_spores"] = json!(future);
        let mut other = start.clone();
        assert!(other
            .restore_snapshot(
                &serde_json::from_value(changed).unwrap(),
                |_| unreachable!()
            )
            .is_err());
        assert_eq!(bytes(&other), bytes(&start));
    }
}

/// BN leaves a zero-duration row in the effects map for one active
/// turn. Reload at that boundary and distinguish the absent row.
#[test]
fn fungal_native_poison_zero_stays_active_until_the_next_decay() {
    for id in ["poison", "badpoison"] {
        for duration in [0, 1] {
            let mut raw = patient(0, 0, &[]);
            raw["player"]["effects"][id]["12"] =
                json!({"bp":12,"eff_type":id,"duration":duration,"intensity":1});
            let start = game(&raw);
            let mut w = start.clone();
            if duration > 0 {
                w.advance_time(100).unwrap();
            }
            assert!(w.native_modifier_active(id));
            assert_eq!(w.native_modifiers().next().unwrap().remaining_moves, 0);
            assert_eq!(w.perception(), 6);
            w.advance_time(99).unwrap();
            let mut copy = resume(&start, &w);
            assert!(copy.native_modifier_active(id));
            copy.advance_time(1).unwrap();
            assert!(!copy.native_modifier_active(id));
            assert_eq!(resume(&start, &copy).perception(), 8);
        }
    }
}

/// Fungicide clears the spores of its whole second. A new contact starts a
/// fresh cover, which the old treatment must not hide. Spores that a fungal
/// record points at stay in the save when they are over, here those that the
/// powder took off, and all others are forgotten. Reload at every step.
#[test]
fn fungal_powder_does_not_clear_later_spores() {
    let mut raw = patient(0, 0, &[]);
    raw["player"]["speed"] = json!(400);
    let start = game(&raw);
    let mut w = start.clone();
    let spores = |w: &mut World<'_>, seconds| {
        w.take_dose(crt_core::Dose {
            id: "spores",
            part: Some("hand_l"),
            seconds,
            ..Default::default()
        })
        .unwrap()
    };
    spores(&mut w, 40);
    assert!(w.native_modifier_active("spores"));
    w = resume(&start, &w);
    let id = item(&w, "fungicide");
    assert!(matches!(w.apply(Action::Consume(id)), Outcome::Consumed(_)));
    assert!(w.elapsed_moves() < 100 && !w.native_modifier_active("spores"));
    // The powder still works for the rest of this second.
    assert_eq!(spores(&mut w, 10), crt_core::DoseOutcome::Started);
    assert!(!w.native_modifier_active("spores"));
    w = resume(&start, &w);
    w.advance_time(100).unwrap();
    assert!(w.native_modifier_active("spores"));
    for _ in 0..5 {
        assert_eq!(spores(&mut w, 10), crt_core::DoseOutcome::Extended);
        w.advance_time(200).unwrap();
        w = resume(&start, &w);
    }
    w.advance_time(6_000).unwrap();
    assert!(!w.native_modifier_active("spores"));
    let state: Value = serde_json::from_slice(&bytes(&resume(&start, &w))).unwrap();
    let rows = state["ailments"]["spans"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");
    // Without its witness the record of the treatment is not credible.
    let mut forged = state.clone();
    forged["ailments"]["spans"]
        .as_array_mut()
        .unwrap()
        .remove(0);
    assert!(start
        .clone()
        .restore_snapshot(&serde_json::from_value(forged).unwrap(), |_| unreachable!())
        .is_err());
}

const PARTS: [&str; 6] = ["head", "torso", "arm_l", "arm_r", "leg_l", "leg_r"];

/// Cover the whole survivor with an hour of the thickest spores.
fn cover(w: &mut World<'_>) {
    for part in PARTS {
        w.take_dose(crt_core::Dose {
            id: "spores",
            part: Some(part),
            seconds: 3600,
            intensity: 3,
        })
        .unwrap();
    }
}

fn history(w: &World<'_>) -> Value {
    let state: Value = serde_json::from_slice(&bytes(w)).unwrap();
    state["environment"]["hazards"]["fungus"].clone()
}

/// Spores that return after a fungicide can infect like the first ones. The
/// save then holds an infection that is younger than the treatment. Play
/// several games until that happens, reload before and after the spores are
/// over, and refuse an infection from a second without spores.
#[test]
fn fungal_spores_can_infect_after_a_treatment() {
    let mut infected = 0;
    for seed in 0..40 {
        let start = setup_patient(&patient(0, 0, &[]), seed, fresh());
        let mut w = start.clone();
        cover(&mut w);
        let id = item(&w, "fungicide");
        assert!(matches!(w.apply(Action::Consume(id)), Outcome::Consumed(_)));
        if w.native_modifier_active("spores") {
            continue;
        }
        w.advance_time(300).unwrap();
        let clean = w.elapsed_moves() / 100 - 1;
        cover(&mut w);
        for _ in 0..12 {
            w.advance_time(30_000).unwrap();
            w = resume(&start, &w);
        }
        let record = history(&w);
        let Some(first) = record["history"].get(0) else {
            continue;
        };
        infected += 1;
        assert!(first["at"].as_u64() > record["cleared_spores"].as_u64());
        w.advance_time(30_000).unwrap();
        assert!(!w.native_modifier_active("spores"));
        w = resume(&start, &w);
        let mut bad: Value = serde_json::from_slice(&bytes(&w)).unwrap();
        bad["environment"]["hazards"]["fungus"]["history"][0]["at"] = json!(clean);
        let error = start
            .clone()
            .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
            .unwrap_err();
        assert_eq!(error.root_cause().to_string(), "invalid spore contact");
        if infected == 3 {
            break;
        }
    }
    assert_eq!(infected, 3, "too few seeds infect after the powder");
}

/// Each powder that works dislodges spores, also when spores have returned
/// since the last one. The first release has its own record and later ones are
/// ordinary births, so the creatures of both must live side by side. Treat
/// several patients four times, reload after each step, kill what came out
/// and refuse a birth that no powder can explain.
#[test]
fn fungal_powder_works_again_when_spores_return() {
    let mut twice = 0;
    for seed in 0..12 {
        let start = setup_patient(&patient(0, 0, &[]), seed, fresh());
        let mut w = start.clone();
        let id = item(&w, "fungicide");
        let mut cleared = 0;
        for _ in 0..4 {
            cover(&mut w);
            w = resume(&start, &w);
            let before = w.monsters().len();
            assert!(matches!(w.apply(Action::Consume(id)), Outcome::Consumed(_)));
            w = resume(&start, &w);
            if w.native_modifier_active("spores") {
                assert_eq!(w.monsters().len(), before);
            } else {
                cleared += 1;
            }
            w.advance_time(300).unwrap();
            w = resume(&start, &w);
        }
        let good: Value = serde_json::from_slice(&bytes(&w)).unwrap();
        let zone = &good["lifecycle"]["zones"]["valley"];
        let Some(births) = zone["births"].as_array() else {
            continue;
        };
        assert!(cleared > 1 && w.monsters().len() >= births.len());
        twice += 1;
        for (key, value) in [
            ("kind", json!("mon_zombie")),
            ("maker", json!("mon_zombie")),
            ("side", json!("Friendly")),
            ("at", json!(w.elapsed_moves() + 1)),
        ] {
            let mut bad = good.clone();
            bad["lifecycle"]["zones"]["valley"]["births"][0][key] = value;
            let bad = serde_json::from_value(bad).unwrap();
            let mut copy = start.clone();
            assert!(copy.restore_snapshot(&bad, |_| unreachable!()).is_err());
        }
        let living = w.monsters().len() as u32;
        for x in 0..4 {
            w.add_field(Point { x, y: 0 }, FungicidalGas, 3).unwrap();
        }
        w.advance_time(100).unwrap();
        w = resume(&start, &w);
        assert_eq!((w.monsters().len(), w.kills()), (0, living));
    }
    assert!(twice > 0, "no seed releases spores twice");
}

/// The speed penalty of an infection is kept in the save. An antidote taken
/// in play has to change it at once, or that save would contradict itself.
#[test]
fn fungal_penalty_follows_an_antidote_from_play() {
    let start = game(&patient(3601, 1, &[]));
    let mut w = start.clone();
    assert_eq!(w.speed(), 90);
    w.take_dose(crt_core::Dose {
        id: "antitoxin",
        seconds: 5,
        ..Default::default()
    })
    .unwrap();
    assert_eq!(resume(&start, &w).speed(), 95);
    assert!(w.end_effect("antitoxin", None).unwrap());
    assert_eq!(resume(&start, &w).speed(), 90);
}

/// The same dose can produce a living spore and permanently change the
/// zone's population. Restore before and after killing it and reject
/// changes to its origin, inhabitable directions and creation time.
#[test]
fn fungal_powder_restores_new_spores_and_their_deaths() {
    let mut raw = patient(0, 0, &[]);
    raw["player"]["effects"]["spores"]["0"] =
        json!({"bp":"torso","eff_type":"spores","duration":540,"intensity":2});
    let start = game(&raw);
    let mut w = start.clone();
    let id = item(&w, "fungicide");
    assert!(matches!(w.apply(Action::Consume(id)), Outcome::Consumed(_)));
    assert_eq!(w.monsters().len(), 1);
    assert_eq!(w.monsters()[0].kind.id(), "mon_spore");
    assert!(!w.native_modifier_active("spores"));
    let mut copy = resume(&start, &w);
    let slot = copy.monster_origin(&copy.monsters()[0]).1;
    let original: Value = serde_json::from_slice(&bytes(&copy)).unwrap();
    let birth = &original["lifecycle"]["zones"]["valley"]["spores"];
    assert_eq!(birth["directions"], 64);
    for (key, value) in [
        ("directions", json!(0)),
        ("directions", json!(1)),
        ("directions", json!(255)),
        ("at", json!(u64::MAX)),
        ("center", json!({"x":500,"y":0})),
    ] {
        let mut bad = original.clone();
        bad["lifecycle"]["zones"]["valley"]["spores"][key] = value;
        let mut dst = start.clone();
        assert!(
            dst.restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
                .is_err(),
            "{key}"
        );
        assert_eq!(bytes(&dst), bytes(&start));
    }
    for x in [0, 2, 3] {
        copy.add_field(Point { x, y: 0 }, FungicidalGas, 3).unwrap();
    }
    copy.advance_time(100).unwrap();
    assert!(copy.monsters().is_empty());
    let again = resume(&start, &copy);
    assert_eq!(again.kills(), 1);
    assert!(again.monsters().is_empty());
    let saved: Value = serde_json::from_slice(&bytes(&again)).unwrap();
    assert_eq!(
        saved["lifecycle"]["zones"]["valley"]["changed"][slot.to_string()]["dead"],
        true
    );
}

/// A normal BN surgeon's patient can bring an active taste modifier
/// without Lua. Check exact energy, one joule above it, and a manual
/// toggle. Previewing a dose must not spend power or change morale.
#[test]
fn fungal_taste_modifier_keeps_the_native_switch_and_strict_power_threshold() {
    const TASTE: &str = "bio_taste_blocker";
    for (traits, cost) in [(&[][..], 15_000u64), (&["GOURMAND"][..], 7_000)] {
        for (powered, energy, toggle) in [
            (true, cost, false),
            (true, cost + 1, false),
            (false, cost + 1, false),
            (false, cost + 1, true),
            (true, cost + 1, true),
        ] {
            let mut raw = patient(0, 0, traits);
            let p = &mut raw["player"];
            p["my_bionics"] = json!([{"id":"bio_power_storage"}, {"id":TASTE,"powered":powered}]);
            p["power_level"] = json!(format!("{energy} J"));
            p["max_power_level"] = json!("100 kJ");
            let start = game(&raw);
            assert!(start.has_bionic(TASTE));
            assert_eq!(start.bionic_slots_used("mouth"), 1);
            assert_eq!(start.bionic_active(TASTE), powered);
            let mut w = start.clone();
            if toggle {
                w.set_bionic(TASTE, !powered).unwrap();
            }
            let active = powered != toggle;
            assert_eq!(w.bionic_active(TASTE), active);
            let id = item(&w, "fungicide");
            assert!(w.after_consuming(id).is_some());
            assert_eq!(w.bionic_power_j(), energy);
            assert_eq!(w.training().unwrap().effective_morale(), 0);
            assert!(matches!(w.apply(Action::Consume(id)), Outcome::Consumed(_)));
            let copy = resume(&start, &w);
            let paid = active && energy > cost;
            assert_eq!(copy.bionic_active(TASTE), active);
            assert_eq!(
                copy.bionic_power_j(),
                if paid { energy - cost } else { energy }
            );
            assert_eq!(
                copy.training().unwrap().effective_morale(),
                if paid { 0 } else { -((cost / 1000) as i16) }
            );
            assert_eq!(copy.needs().unwrap().stimulant, -7);
            assert_eq!(copy.food(id).unwrap().portions, 399);
        }
    }
}

#[path = "fungal_patients/symptoms.rs"]
mod symptoms;
fn protected_patient(outfit: Value, traits: &[&str], fungal: bool) -> World<'static> {
    let mut raw = patient(0, 0, traits);
    raw["player"]["worn"] = outfit;
    let save = BnSave::parse(&encoded(raw), data()).unwrap();
    let mut w = fresh();
    if fungal {
        w.prepare_filter_gear().unwrap();
    }
    w.prepare_radiation_gear().unwrap();
    w.enable_environment(save.calendar(), 29).unwrap();
    w.import_bn_save(&save).unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    save.apply_combat_conditions(&mut w).unwrap();
    w.enable_lifecycle(81).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_radiation(0).unwrap();
    w.enable_hazard_fields().unwrap();
    if fungal {
        w.enable_fungal_monsters().unwrap();
        w.enable_fungal_infections().unwrap();
    }
    w
}

/// A sealed suit protects the eyes through head coverage. The native
/// Marloss survivor still takes full-body damage until the mouth is covered.
#[test]
fn fungal_gas_requires_a_suit_and_both_protected_airways() {
    for (mask, sealed) in [
        (None, false),
        (Some(json!({"typeid":"rebreather_on","charges":60})), true),
        (Some(json!({"typeid":"mask_gas","charges":0})), false),
        (Some(json!({"typeid":"mask_gas","charges":100})), false),
        (
            Some(json!({"typeid":"mask_gas","charges":100,"active":true,
            "item_vars":{"overwrite_env_resist":"16"}})),
            true,
        ),
    ] {
        let mut outfit = vec![json!({"typeid":"hazmat_suit"})];
        outfit.extend(mask);
        let count = outfit.len();
        let start = protected_patient(json!(outfit), &["THRESH_MARLOSS"], true);
        let mut w = start.clone();
        assert_eq!(w.worn_armor_ids().count(), count);
        w.add_field(w.player(), FungicidalGas, 1).unwrap();
        assert_eq!(w.field_exposure(FungicidalGas), u8::from(!sealed));
        w.advance_time(100).unwrap();
        let copy = resume(&start, &w);
        assert_eq!(copy.damage_taken() == 0, sealed);
        for condition in [CombatCondition::Poisoned, CombatCondition::BadlyPoisoned] {
            assert_eq!(copy.combat_conditions().contains_key(&condition), !sealed);
        }
    }
}

/// A ten-point hood and SEESLEEP together protect the eyes. With a
/// mouth-only respirator, only new campaigns credit that combination.
#[test]
fn fungal_haze_combines_the_hood_and_trait_only_in_new_campaigns() {
    for (fungal, seesleep, blocked) in [
        (true, true, true),
        (true, false, false),
        (false, true, false),
    ] {
        let traits: &[&str] = if seesleep { &["SEESLEEP"] } else { &[] };
        let start = protected_patient(
            json!([
                {"typeid":"hood_fsurvivor"},
                {"typeid":"rebreather_on","charges":60}
            ]),
            traits,
            fungal,
        );
        let mut w = start.clone();
        assert_eq!(w.worn_armor_ids().count(), 2);
        w.add_field(w.player(), FungalHaze, 1).unwrap();
        assert_eq!(w.field_exposure(FungalHaze), u8::from(!blocked));
        w.advance_time(100).unwrap();
        let after = resume(&start, &w);
        if blocked {
            assert!(after.fungal_infection().is_none());
        } else if !fungal {
            assert_eq!(after.exposure().unwrap().fungal_penalty, 10);
        }
    }
}

/// The native test character wears a jacket and a hazmat suit on the
/// same layer. Preserve both physical items when selecting one to wear.
#[test]
fn fungal_native_gas_suit_takes_precedence_over_an_outer_jacket() {
    let outfit = json!([
        {"typeid":"rebreather_on","charges":60},
        {"typeid":"jacket_leather"},
        {"typeid":"hazmat_suit"},
        {"typeid":"backpack"}
    ]);
    let mut raw = patient(0, 0, &["THRESH_MARLOSS"]);
    raw["player"]["worn"] = outfit.clone();
    let save = BnSave::parse(&encoded(raw), data()).unwrap();
    let mut old = fresh();
    old.prepare_radiation_gear().unwrap();
    old.import_bn_save(&save).unwrap();
    let worn = |w: &World<'_>, name: &str| w.worn_armor_ids().any(|id| id == item(w, name));
    assert!(worn(&old, "jacket_leather"));
    assert!(!worn(&old, "hazmat_suit"));
    let start = protected_patient(outfit, &["THRESH_MARLOSS"], true);
    let mut w = start.clone();
    assert!(worn(&w, "hazmat_suit") && worn(&w, "rebreather_on"));
    assert!(!worn(&w, "jacket_leather"));
    w.add_field(w.player(), FungicidalGas, 1).unwrap();
    assert_eq!(w.field_exposure(FungicidalGas), 0);
    w.advance_time(100).unwrap();
    let copy = resume(&start, &w);
    assert_eq!(copy.damage_taken(), 0);
    assert_eq!(
        item(&copy, "jacket_leather"),
        item(&start, "jacket_leather")
    );
}

#[path = "fungal_patients/filters.rs"]
mod filters;
