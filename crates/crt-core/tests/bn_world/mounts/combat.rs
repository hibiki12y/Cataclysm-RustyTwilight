//! An ordinary riding animal cannot replace its rider as the attacker.
//! Use the same creature and combat stream for both rule revisions.
use super::*;
use crt_core::{Combatant, HitResult, SpecialAttack};

fn legacy(s: &BnSave) -> World<'static> {
    with_pets(fear::game(s))
}

fn with_pets(mut w: World<'static>) -> World<'static> {
    w.enable_native_pet_orders().unwrap();
    w.enable_native_pet_bags().unwrap();
    w.enable_native_pet_storage().unwrap();
    w.enable_native_pet_stairs().unwrap();
    w.enable_native_mount_stairs().unwrap();
    w.enable_native_pet_stash().unwrap();
    w.enable_native_pet_stash_activity().unwrap();
    w
}

pub(super) fn game(s: &BnSave) -> World<'static> {
    complete(fear::game(s))
}

pub(super) fn complete(w: World<'static>) -> World<'static> {
    let mut w = with_pets(w);
    w.enable_native_mounted_combat().unwrap();
    w
}

fn restore(s: &BnSave, w: &World) -> World<'static> {
    let mut resumed = game(s);
    let snap: WorldSnapshot = serde_json::from_value(state(w)).unwrap();
    resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert_eq!(state(&resumed), state(w));
    resumed
}

fn encounter() -> Value {
    let mut raw = fear::pair();
    raw["player"]["skills"]["dodge"] = json!(6);
    // A battle-trained horse cannot throw its rider during the comparison.
    raw["active_monsters"][0]["monster_flags"] = json!([143]);
    let z = &mut raw["active_monsters"][1];
    z["pos_abs"] = json!([-6, -7, 0]);
    z["speed"] = json!(200);
    z["special_attacks"] = json!({
        "bite":{"cooldown":5,"enabled":true},
        "scratch":{"cooldown":20,"enabled":true},
        "GRAB":{"cooldown":7,"enabled":true}
    });
    raw
}

/// The same attack falls between the two dodge scores. It must hit the
/// rider only under the new rules and never use the animal's dodge score.
#[test]
fn mounted_combat_deducts_four_before_rolling_the_rider_defense() {
    let s = native(encounter()).unwrap();
    assert!(s.includes_native_mounted_combat());
    let mut old = legacy(&s);
    let mut current = game(&s);
    for w in [&mut old, &mut current] {
        w.seed_combat(0);
        assert_eq!(w.skill("dodge"), 6);
        w.advance_time(50).unwrap();
        assert!(w.is_riding());
        assert_eq!(w.ridden_animal().unwrap().hp, 40);
        assert_eq!(w.last_special_attack(), None);
    }
    let prior = &old.combat_report().unwrap().attacks[0];
    let hit = &current.combat_report().unwrap().attacks[0];
    assert_eq!(
        (prior.attack_roll, prior.dodge_roll, prior.result),
        (30, 40, HitResult::Dodge)
    );
    assert_eq!(
        (hit.attack_roll, hit.dodge_roll, hit.result),
        (30, 20, HitResult::Hit)
    );
    assert_eq!(hit.defender, Combatant::Player);
    assert_eq!(hit.attacker, Combatant::Monster("mon_zombie".into()));
    assert_eq!(old.damage_taken(), 0);
    assert!(current.damage_taken() > 0);
    let mut replay = restore(&s, &current);
    current.advance_time(50).unwrap();
    replay.advance_time(50).unwrap();
    assert_eq!(state(&current), state(&replay));
}

/// A quarter stamina halves the already penalized score. A beginner or
/// an exhausted rider cannot accumulate a negative dodge roll.
#[test]
fn mounted_combat_scales_with_stamina_and_clamps_at_zero() {
    let maximum = data().stamina_rules().maximum;
    for (skill, stamina, expected) in [
        (6, maximum, 20),
        (6, maximum / 4, 10),
        (6, 0, 0),
        (1, maximum, 0),
    ] {
        let mut raw = encounter();
        raw["player"]["skills"]["dodge"] = json!(skill);
        raw["player"]["stamina"] = json!(stamina);
        let s = native(raw).unwrap();
        let mut w = game(&s);
        w.advance_time(50).unwrap();
        assert_eq!(
            w.combat_report().unwrap().attacks[0].dodge_roll,
            expected,
            "skill {skill}, stamina {stamina}"
        );
    }
}

/// Two attacks in one fraction of a second share the dodge budget.
/// A following second resets only the repeated-dodge part of the penalty.
#[test]
fn mounted_combat_repeated_dodges_keep_the_original_turn_budget() {
    let mut raw = encounter();
    raw["active_monsters"][1]["speed"] = json!(400);
    let s = native(raw).unwrap();
    let mut w = game(&s);
    w.seed_combat(42);
    w.advance_time(50).unwrap();
    let hits = &w.combat_report().unwrap().attacks;
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].result, HitResult::Dodge);
    assert_eq!((hits[0].dodge_roll, hits[1].dodge_roll), (20, 10));
    let mut resumed = restore(&s, &w);
    resumed.advance_time(50).unwrap();
    assert_eq!(resumed.combat_report().unwrap().attacks[0].dodge_roll, 20);
}

/// A bite uses the same defense path as a normal swing. It still records
/// the original special attack and a player defender after restoring.
#[test]
fn mounted_combat_special_attacks_use_the_same_dodge_budget() {
    let mut raw = encounter();
    raw["active_monsters"][1]["special_attacks"]["bite"]["cooldown"] = json!(0);
    let s = native(raw).unwrap();
    let mut w = game(&s);
    w.advance_time(50).unwrap();
    assert_eq!(w.last_special_attack(), Some(SpecialAttack::Bite));
    let w = restore(&s, &w);
    let hit = &w.combat_report().unwrap().attacks[0];
    assert_eq!(hit.defender, Combatant::Player);
    assert_eq!(hit.dodge_roll, 20);
}

/// A horse cannot choose the rider's weapon or swing on the same action.
/// Compare a normal bump and a reach thrust with the earlier campaign.
#[test]
fn mounted_combat_uses_the_riders_weapon_stamina_and_attack_clock() {
    for (weapon, action, x) in [
        ("knife_combat", Action::Step(East), -6),
        ("spear_wood", Action::Reach(East), -5),
    ] {
        let mut raw = fear::pair();
        raw["player"]["weapon"] = json!({"typeid":weapon});
        raw["active_monsters"][1]["pos_abs"] = json!([x, -7, 0]);
        let s = native(raw).unwrap();
        let mut w = game(&s);
        let mut prior = legacy(&s);
        assert_eq!(w.item_id(w.weapon().unwrap()), weapon);
        let from = w.player();
        let stamina = w.survivor().unwrap().stamina;
        let burn = w.stamina_cost();
        for world in [&mut w, &mut prior] {
            world.seed_combat(2);
        }
        let outcome = w.apply(action);
        assert!(
            matches!(outcome, Outcome::Hit | Outcome::Killed | Outcome::Missed),
            "{weapon}"
        );
        assert_eq!(outcome, prior.apply(action));
        assert_eq!(w.combat_report(), prior.combat_report());
        assert_eq!(w.elapsed_moves(), prior.elapsed_moves());
        assert!(w.elapsed_moves() > 0 && w.elapsed_moves() < 100);
        assert_eq!(w.survivor().unwrap().stamina, stamina - burn);
        assert_eq!(w.player(), from);
        assert!(!w.last_mount_refusal());
        let hits = &w.combat_report().unwrap().attacks;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].attacker, Combatant::Player);
        assert_eq!(hits[0].defender, Combatant::Monster("mon_zombie".into()));
        let w = restore(&s, &w);
        assert_eq!(w.ridden_animal().unwrap().position, from);
    }
}

/// Dismount and remount the same horse, then reject a forged rule marker
/// without altering the original world or enabling an older campaign.
#[test]
fn mounted_combat_is_revision_bound_and_ends_on_dismount() {
    let mut raw = encounter();
    raw["active_monsters"].as_array_mut().unwrap().truncate(1);
    let s = native(raw).unwrap();
    let mut w = game(&s);
    let mut old = legacy(&s);
    assert!(w.native_mounted_combat_enabled());
    assert_eq!(
        (w.mounted_dodge_penalty(), old.mounted_dodge_penalty()),
        (4, 0)
    );
    assert!(w.enable_native_mounted_combat().is_err());
    let before = state(&w);
    assert!(w
        .restore_snapshot(&old.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    assert!(old
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    assert_eq!(state(&w), before);
    let mut previous = serde_json::to_value(&s).unwrap();
    rewind(&mut previous, "0.195.0");
    let earlier: BnSave = serde_json::from_value(previous.clone()).unwrap();
    assert!(!earlier.includes_native_mounted_combat());
    earlier.build_nearby(data()).unwrap();
    assert_eq!(serde_json::to_value(&earlier).unwrap(), previous);
    let mut bad = serde_json::to_value(&s).unwrap();
    bad.as_object_mut()
        .unwrap()
        .remove("native_pet_stash_activity");
    assert!(serde_json::from_value::<BnSave>(bad)
        .unwrap()
        .build_nearby(data())
        .is_err());
    w.dismount_animal(West).unwrap();
    assert_eq!(w.mounted_dodge_penalty(), 0);
    let mut w = restore(&s, &w);
    w.mount_animal(East).unwrap();
    let mut w = restore(&s, &w);
    assert_eq!(w.mounted_dodge_penalty(), 0);
    assert_eq!(w.next_mounted_dodge_penalty(), 4);
    let delay = 100 - w.elapsed_moves() as u32 % 100;
    w.advance_time(delay - 1).unwrap();
    assert_eq!(w.mounted_dodge_penalty(), 0);
    let mut w = restore(&s, &w);
    w.advance_time(1).unwrap();
    assert_eq!(restore(&s, &w).mounted_dodge_penalty(), 4);
}

/// In BN a 100-speed rider falls to 2 dodge at DEX 8 and skill 4.
/// Match both the raw cost of an unarmed swing and the horse's faster clock.
#[test]
fn mounted_combat_unarmed_attack_uses_the_riders_cost_and_horse_speed() {
    let mut raw = encounter();
    raw["player"]["skills"]["dodge"] = json!(4);
    raw["player"]["stamina"] = json!(10000);
    raw["active_monsters"][1]["speed"] = json!(1);
    let s = native(raw).unwrap();
    let mut w = game(&s);
    assert_eq!(
        (w.speed(), w.attack_cost(), w.stamina_cost()),
        (300, 56, 50)
    );
    let at = w.player();
    let action = w.apply(Action::Step(East));
    assert!(matches!(
        action,
        Outcome::Hit | Outcome::Killed | Outcome::Missed
    ));
    let w = restore(&s, &w);
    assert_eq!(w.elapsed_moves(), 19);
    assert_eq!(w.survivor().unwrap().stamina, 9950);
    assert_eq!(w.player(), at);
    let attacks = &w.combat_report().unwrap().attacks;
    assert_eq!(attacks.len(), 1);
    assert_eq!(attacks[0].attacker, Combatant::Player);
    assert_eq!(w.ridden_animal().unwrap().hp, 40);
}

/// The rider falls before process_turn removes the penalty. With the
/// same RNG the old rule absorbs ten points of the roll, the new one three.
#[test]
fn mounted_combat_fall_uses_the_cached_rider_dodge_before_reset() {
    let mut raw = fear::pair();
    raw["player"]["skills"]["dodge"] = json!(4);
    let s = native(raw).unwrap();
    for (mut w, expected) in [(legacy(&s), 2), (game(&s), 9)] {
        let mut initial = state(&w);
        initial["mounts"]["fear"]["rolls"] = json!(9937);
        w.restore_snapshot(
            &serde_json::from_value(initial).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
        w.advance_time(100).unwrap();
        let fall = w.last_mount_fall().unwrap();
        assert_eq!(fall.damage, expected);
        assert!(!w.is_riding());
        assert_eq!(
            (w.mounted_dodge_penalty(), w.next_mounted_dodge_penalty()),
            (0, 0)
        );
        if w.native_mounted_combat_enabled() {
            restore(&s, &w);
        }
    }
}

/// A restored game must retain the cached defense. Reject a missing
/// value, an invalid initial value and a cache grafted onto older rules.
#[test]
fn mounted_combat_rejects_a_mismatched_saved_dodge_cache() {
    let s = native(encounter()).unwrap();
    let mut w = game(&s);
    let mut old = legacy(&s);
    let original = state(&w);
    let mut missing = original.clone();
    missing["mounts"]
        .as_object_mut()
        .unwrap()
        .remove("rider_dodge")
        .unwrap();
    let mut disabled = original.clone();
    disabled["mounts"]["rider_dodge"] = json!(false);
    for raw in [missing, disabled] {
        let bad: WorldSnapshot = serde_json::from_value(raw).unwrap();
        assert!(w.restore_snapshot(&bad, |_| unreachable!()).is_err());
        assert_eq!(state(&w), original);
    }
    let before = state(&old);
    let mut invalid = before.clone();
    invalid["mounts"]["rider_dodge"] = json!(true);
    let bad: WorldSnapshot = serde_json::from_value(invalid).unwrap();
    assert!(old.restore_snapshot(&bad, |_| unreachable!()).is_err());
    assert_eq!(state(&old), before);
}

fn just_fallen() -> Value {
    let mut raw = rider();
    raw["player"]["moves"] = json!(-150);
    raw["player"]["dodge_bonus"] = json!(-4.0);
    raw["player"]["skills"]["dodge"] = json!(4);
    let horse = &mut raw["active_monsters"][0];
    horse["mounted_player_id"] = json!(-1);
    horse["effects"]["pet"] = effect("pet", 1);
    horse["effects"]["ai_waiting"] = effect("ai_waiting", 1);
    horse["effects"]["ai_waiting"]["12"]["duration"] = json!(5);
    raw
}

/// BN saves after mount_creature and forced_dismount can precede the
/// next process_turn. Check the two opposite transitions on either side
/// of a CRT save, then verify that one second restores the usual score.
#[test]
fn mounted_combat_imports_the_first_turn_after_a_ride_change() {
    let mut fresh = encounter();
    fresh["player"]["moves"] = json!(0);
    fresh["player"]["dodge_bonus"] = json!(0.0);
    fresh["player"]["skills"]["dodge"] = json!(4);
    for (raw, now, next) in [(fresh, 0, 4), (just_fallen(), 4, 0)] {
        let s = native(raw).unwrap();
        let mut w = game(&s);
        assert_eq!(w.is_riding(), next == 4);
        assert_eq!(
            (w.mounted_dodge_penalty(), w.next_mounted_dodge_penalty()),
            (now, next)
        );
        let mut changed = state(&w);
        changed["mounts"]["rider_dodge"] = json!(now == 0);
        let bad: WorldSnapshot = serde_json::from_value(changed).unwrap();
        assert!(w.restore_snapshot(&bad, |_| unreachable!()).is_err());
        let mut w = restore(&s, &w);
        w.advance_time(50).unwrap();
        if w.is_riding() {
            assert_eq!(w.combat_report().unwrap().attacks[0].dodge_roll, 30);
        }
        w.advance_time(49).unwrap();
        assert_eq!(w.mounted_dodge_penalty(), now);
        let mut w = restore(&s, &w);
        w.advance_time(1).unwrap();
        assert_eq!(restore(&s, &w).mounted_dodge_penalty(), next);
    }
}

/// A total bonus of -4 alone cannot identify a previous ride. Vary
/// equipment, mutations, the creature link and the five-turn wait.
#[test]
fn mounted_combat_does_not_infer_a_fall_from_an_unrelated_dodge_bonus() {
    for (path, value) in [
        ("/player/dodge_bonus", json!(0)),
        ("/player/moves", json!(100)),
        ("/active_monsters", json!([])),
        ("/active_monsters/0/pos_abs", json!([-5, -7, 0])),
        ("/active_monsters/0/mounted_player_id", json!(7)),
        (
            "/active_monsters/0/effects/ai_waiting/12/duration",
            json!(4),
        ),
    ] {
        let mut raw = just_fallen();
        *raw.pointer_mut(path).unwrap() = value;
        let s = native(raw).unwrap();
        let w = game(&s);
        assert_eq!(w.mounted_dodge_penalty(), 0, "{path}");
    }
    for (key, value) in [
        ("worn", json!([{"typeid":"jacket_leather"}])),
        ("mutations", json!({"WHISKERS":{}})),
        (
            "martial_arts_data",
            json!({"ma_styles":["style_crane"],"style_selected":"style_crane"}),
        ),
    ] {
        let mut raw = just_fallen();
        raw["player"][key] = value;
        let s = native(raw).unwrap();
        let w = game(&s);
        assert_eq!(w.mounted_dodge_penalty(), 0, "{key}");
    }
    let s = native(rider()).unwrap();
    let mut w = game(&s);
    let mut forged = state(&w);
    forged["mounts"]["rider_dodge"] = json!(true);
    let bad: WorldSnapshot = serde_json::from_value(forged).unwrap();
    assert!(w.restore_snapshot(&bad, |_| unreachable!()).is_err());
}

/// Reject a normalized transition moved away from the original horse,
/// stripped of its revision marker or changed to a positive move balance.
#[test]
fn mounted_combat_rechecks_the_saved_transition_against_the_source_pet() {
    let s = native(just_fallen()).unwrap();
    let original = serde_json::to_value(s).unwrap();
    for (path, change) in [
        ("/actors/effects/rider_change/moves", json!(100)),
        ("/actors/effects/rider_change/at/x", json!(u16::MAX)),
        ("/actors/effects/rider_change/fallen", json!(false)),
        ("/native_mounted_combat", json!(false)),
    ] {
        let mut invalid = original.clone();
        *invalid.pointer_mut(path).unwrap() = change;
        let bad: BnSave = serde_json::from_value(invalid).unwrap();
        assert!(bad.build_nearby(data()).is_err(), "{path}");
    }
}

/// BN hauls nothing while riding: after a ride the haul does not come back.
#[test]
fn mounting_ends_a_haul() {
    let mut raw = encounter();
    raw["player"]["worn"] = json!([{"typeid":"backpack"}]);
    raw["player"]["inv"] = json!([{"typeid":"rock","charges":1}]);
    let s = native(raw).unwrap();
    let mut w = game(&s);
    w.enable_wave(crt_core::Wave::CURRENT).unwrap();
    w.dismount_animal(West).unwrap();
    let rock = w
        .instances()
        .find(|it| it.position.is_none() && w.item_id(it.kind) == "rock")
        .unwrap()
        .id;
    let here = w.player();
    w.apply(crt_core::Action::Drop {
        id: rock,
        count: 1,
        position: here,
    });
    assert!(w.toggle_haul().unwrap(), "{:?}", w.haul_check());
    w.mount_animal(East).unwrap();
    assert!(!w.hauling());
    w.advance_time(100).unwrap();
    w.dismount_animal(West).unwrap();
    assert!(!w.hauling());
}

/// A load judges an attempt to sleep by the saved rider, not by the fresh
/// import: a survivor who got off the horse may load the question, and one
/// written back into the saddle is refused.
#[test]
fn an_attempt_is_checked_against_the_saved_rider() {
    let mut raw = encounter();
    raw["active_monsters"].as_array_mut().unwrap().truncate(1);
    let s = native(raw).unwrap();
    let mut w = game(&s);
    let riding = state(&w);
    w.dismount_animal(West).unwrap();
    w.sleep(3600 * 100).unwrap();
    assert!(w.sleep_question());
    let w = restore(&s, &w);
    let mut forged = riding;
    forged["needs"]["sleep"] = json!({"attempt":{"until":w.elapsed_moves() + 100,"ask":true}});
    let snap: WorldSnapshot = serde_json::from_value(forged).unwrap();
    let error = game(&s)
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap_err();
    assert_eq!(error.to_string(), "invalid sleep state");
}

/// BN lets the greatest sleep debt fell a rider too, although a rider cannot
/// choose to sleep.
#[test]
fn a_rider_collapses_from_sleep_debt() {
    let mut raw = encounter();
    raw["active_monsters"].as_array_mut().unwrap().truncate(1);
    raw["player"]["sleep_deprivation"] = json!(8640);
    let s = native(raw).unwrap();
    let mut w = game(&s);
    assert!(w.sleep(100).is_err());
    for _ in 0..12 {
        w.advance_time(300 * 100).unwrap();
        if w.passed_out() {
            break;
        }
    }
    assert!(w.resolve_effect_sleep().unwrap());
    assert!(w.is_riding());
    assert_eq!(
        w.sleep_report().unwrap().cause,
        Some(crt_core::Drowse::Collapse)
    );
}
