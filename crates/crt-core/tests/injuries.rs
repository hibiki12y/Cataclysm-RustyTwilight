//! Exercise injury mode through the same actions, clock and inventory used in play.

use crt_core::{
    Action::{self, Bandage, Pickup, Step, ToggleRun, Treat, Wait},
    BodyPart::{self, *},
    Catalog, Direction, Distance,
    InjuryKind::{self, *},
    Item, MapSpec, Outcome, Point, Survivor, World, ZombieStats,
};
use serde_json::{json, Value};

const ATTACKER: ZombieStats = ZombieStats {
    hp: 100,
    speed: 100,
    attack_cost: 100,
    vision_night: 1,
    melee_dice: 5,
    melee_dice_sides: 1,
};

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}

fn records() -> Vec<Value> {
    vec![
        json!({"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":"TRANSPARENT"}),
        json!({"type":"terrain","id":"shut","copy-from":"floor","move_cost":0,"open":"floor"}),
        json!({"type":"COMESTIBLE","id":"bandages","charges":3,"stack_size":9,
            "use_action":{"type":"heal","bandages_power":4,"bleed":1.0,"move_cost":300}}),
    ]
}

fn catalog(rows: Vec<Value>) -> Catalog {
    Catalog::from_json(&serde_json::to_string(&rows).unwrap()).unwrap()
}

fn world(data: &Catalog) -> World<'_> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":["..+.."], "fill_ter":"floor","terrain":{"+":"shut"}
    }))
    .unwrap();
    World::new(spec.build(data).unwrap(), p(0)).unwrap()
}

fn patient(data: &Catalog) -> World<'_> {
    let mut w = world(data);
    w.seed_combat(42);
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w
}

fn supplies(w: &mut World<'_>) {
    w.place_item(p(1), Item::Bandage, 3).unwrap();
    assert_eq!(w.apply(Pickup(1)), Outcome::PickedUp(Item::Bandage));
}

/// Existing characters must keep single-pool damage and instant healing, even
/// when trying an unavailable body-part command after picking up a bandage.
#[test]
fn opt_in_cannot_reset_a_live_character() {
    let data = catalog(records());
    let mut w = world(&data);
    assert!(w.enable_injuries().is_err());
    assert!(w.injure(Head, 1).is_err());
    w.set_survivor(Survivor::new(&data)).unwrap();
    supplies(&mut w);
    assert!(w.enable_injuries().is_err());
    assert_eq!(w.apply(Treat(ArmL)), Outcome::Blocked);
    assert_eq!((w.elapsed_moves(), w.count(Item::Bandage)), (100, 3));
    w.spawn_zombie(p(1), ATTACKER).unwrap();
    w.apply(Wait);
    assert_eq!(w.hp(), 95);
    assert_eq!(w.apply(Bandage), Outcome::Bandaged);
    assert_eq!((w.healed(), w.hp()), (5, 85));
    assert!(w.injuries().is_none());
}

/// Six separate pools scale with strength. Eye damage reduces the head, while
/// a broken limb does not count against either vital part, even after overkill.
#[test]
fn head_and_torso_alone_determine_survival() {
    let data = catalog(records());
    for (strength, max) in [(1, 63), (8, 84), (20, 120)] {
        let mut w = world(&data);
        let survivor = Survivor {
            strength,
            ..Survivor::new(&data)
        };
        w.set_survivor(survivor).unwrap();
        w.enable_injuries().unwrap();
        let health = w.injuries().unwrap();
        assert_eq!(health.parts().len(), 6);
        assert!(health.parts().all(|(_, s)| (s.hp, s.max_hp) == (max, max)));
        assert!(w.injure(Head, 0).is_err());
        assert_eq!(w.injure(ArmR, u16::MAX).unwrap(), max);
        assert_eq!(w.injure(ArmR, 5).unwrap(), 0);
        assert!(w.injuries().unwrap().part(ArmR).fractured);
        assert_eq!(w.hp(), 100);
        assert!(w.enable_injuries().is_err());
        assert!(w.set_survivor(survivor).is_err());
        w.injure(Eyes, max - 1).unwrap();
        assert_eq!(w.last_hit_part(), Some(Eyes));
        assert_eq!(w.injuries().unwrap().part(Head).hp, 1);
        assert_eq!(w.hp(), 100u16.div_ceil(max));
        for vital in [Torso, Head, Eyes] {
            let mut fatal = w.clone();
            fatal.injure(vital, max).unwrap();
            assert_eq!(fatal.hp(), 0);
            assert!(!fatal.can_run());
            assert!(fatal.injure(ArmL, 1).is_err());
            assert!(fatal.advance_time(100).is_err());
            assert_eq!(fatal.apply(Wait), Outcome::Blocked);
            assert_eq!(fatal.elapsed_moves(), 0);
        }
    }
}

/// Fix the hit roll to the left arm. The jacket and shield absorb a weak hit
/// completely and the stronger attack only damages that arm by the excess.
#[test]
fn armor_stops_damage_before_applying_pain_or_wounds() {
    let mut rows = records();
    rows.push(
        json!({"type":"ARMOR","id":"jacket_leather","material_thickness":3,
        "storage":"1 L","covers":["arms"],"coverage":100}),
    );
    rows.push(
        json!({"type":"ARMOR","id":"shield_wooden","material_thickness":2,
        "covers":["arm_either"],"coverage":100}),
    );
    for part in BodyPart::ALL {
        rows.push(json!({"type":"body_part","id":part.id(),"hit_size_relative":[0,u8::from(part==ArmL),0]}));
    }
    let data = catalog(rows);
    let mut w = patient(&data);
    w.place_item(p(1), Item::Jacket, 1).unwrap();
    let shield = w.place_single_by_id(p(1), "shield_wooden").unwrap();
    for action in [
        Pickup(1),
        Action::ToggleGear(Item::Jacket),
        Pickup(shield),
        Action::ToggleInstance(shield),
    ] {
        assert_ne!(w.apply(action), Outcome::Blocked);
    }
    for (rolled, net) in [(5, 0), (15, 10)] {
        let mut trial = w.clone();
        trial
            .spawn_zombie(
                p(1),
                ZombieStats {
                    melee_dice: rolled,
                    ..ATTACKER
                },
            )
            .unwrap();
        trial.apply(Wait);
        assert_eq!(
            (trial.last_hit_part(), trial.last_hit_blocked()),
            (Some(ArmL), 5)
        );
        assert_eq!(trial.damage_taken(), net);
        let health = trial.injuries().unwrap();
        assert_eq!(health.part(ArmL).hp, 84 - net);
        assert_eq!((health.pain(), trial.hp()), (net * 7 / 10, 100));
        assert_eq!(health.part(ArmL).bleeding, 0);
    }
}

/// An isolated injury stream must not shift attack dice or hit locations.
/// Advance by fixed wall time so pain cannot change the number of attacks.
#[test]
fn wounds_do_not_advance_combat_randomness() {
    let data = catalog(records());
    let mut a = patient(&data);
    let mut b = a.clone();
    b.injure_with(LegL, 17, Cut).unwrap();
    for w in [&mut a, &mut b] {
        w.spawn_zombie(
            p(1),
            ZombieStats {
                melee_dice: 1,
                melee_dice_sides: 6,
                ..ATTACKER
            },
        )
        .unwrap();
    }
    for _ in 0..12 {
        let previous = b.injuries().unwrap().clone();
        a.advance_time(100).unwrap();
        b.advance_time(100).unwrap();
        let part = a.last_hit_part().unwrap();
        assert_eq!(b.last_hit_part(), Some(part));
        if part != LegL {
            assert_eq!(
                previous.part(part).hp - b.injuries().unwrap().part(part).hp,
                a.damage_taken()
            );
        }
    }
}

/// BN adds leg impairment before halving run cost and restoring diagonal
/// distance. Breaking a running character's leg stops the run immediately.
#[test]
fn injured_legs_change_cost_and_stop_running_when_broken() {
    let data = catalog(records());
    let mut w = patient(&data);
    w.distance = Distance::Circular;
    w.injure(LegL, 42).unwrap();
    assert_eq!(w.injuries().unwrap().leg_penalty(), 25);
    assert_eq!(w.movement_cost(100, false, false), 125);
    assert_eq!(w.movement_cost(142, true, false), 177);
    assert_eq!(w.movement_cost(142, true, true), 88);
    assert_eq!(w.apply(ToggleRun), Outcome::Running);
    let elapsed = w.elapsed_cost(62);
    assert_eq!(w.apply(Step(Direction::East)), Outcome::Moved);
    assert_eq!(w.elapsed_moves(), u64::from(elapsed));
    w.injure(LegL, 42).unwrap();
    assert!(w.stopped_running() && !w.is_running() && !w.can_run());
    assert_eq!(w.apply(ToggleRun), Outcome::TooTired);
    w.injure(LegR, 42).unwrap();
    assert_eq!(w.movement_cost(100, false, false), 175);
}

/// Compare route estimates with a real walk through a closed door over the
/// five-minute regeneration boundary. Planning must never advance the live clock.
#[test]
fn pain_and_load_apply_once_to_actions_and_route_estimates() {
    let mut rows = records();
    rows.push(json!({"type":"GENERIC","id":"weight","weight":"54 kg","volume":"1 L"}));
    let data = catalog(rows);
    let mut w = patient(&data);
    w.place_item_by_id(p(1), "weight", 1).unwrap();
    w.apply(Pickup(1));
    w.injure(LegL, 40).unwrap();
    assert_eq!(
        (w.injuries().unwrap().pain(), w.load().speed(), w.speed()),
        (28, 95, 85)
    );
    w.advance_time(29_850).unwrap();
    let original = w.injuries().unwrap().clone();
    let route = w.walking_route(p(4)).unwrap();
    assert_eq!(route.steps, vec![Direction::East; 5]);
    assert_eq!(w.elapsed_moves(), 29_950);
    assert_eq!(w.injuries(), Some(&original));
    let mut trial = w.navigation_copy();
    for step in route.steps {
        trial.apply(Step(step));
    }
    assert_eq!(trial.player(), p(4));
    assert_eq!(route.moves, trial.elapsed_moves() - w.elapsed_moves());
    w.place_item_by_id(p(1), "weight", 4).unwrap();
    w.apply(Step(Direction::East));
    w.apply(Step(Direction::West));
    w.injure(ArmL, u16::MAX).unwrap();
    assert_eq!(
        (
            w.injuries().unwrap().speed_penalty(),
            w.speed(),
            w.elapsed_cost(100)
        ),
        (30, 25, 400)
    );
}

/// Check the C++ hit thresholds and per-application timer bounds. Blunt attacks
/// of the same size must not open a wound or apply a deep bite.
#[test]
fn penetrating_wounds_have_discrete_bleeding_levels() {
    let data = catalog(records());
    for kind in [Bash, Cut, Stab, Bullet] {
        for (amount, level) in [(15, 0), (16, 1), (49, 1), (50, 2), (74, 2), (75, 3)] {
            let mut w = patient(&data);
            w.injure_with(ArmL, amount, kind).unwrap();
            let state = w.injuries().unwrap().part(ArmL);
            let level = if kind == InjuryKind::Bash { 0 } else { level };
            assert_eq!(state.bleeding, level);
            let hits = u32::from(level);
            assert!((hits * 60..=hits * 60 * u32::from(amount)).contains(&state.bleed_seconds));
            assert_eq!(state.bleed_seconds % 60, 0);
            assert!(!state.bitten);
        }
    }
}

/// The stock effect has no duration cap. Passing a two-minute boundary does
/// not lower its intensity. Fractional time advances must replay the same rolls.
#[test]
fn bleed_damage_and_expiration_follow_elapsed_seconds() {
    let data = catalog(records());
    let mut w = patient(&data);
    w.injure_with(LegR, 50, Stab).unwrap();
    let seconds = w.injuries().unwrap().part(LegR).bleed_seconds;
    assert!(seconds > 120);
    let mut split = w.clone();
    w.advance_time(12_000).unwrap();
    for count in [1, 98, 50, 10_000, 1851] {
        split.advance_time(count).unwrap();
    }
    assert_eq!(w.injuries(), split.injuries());
    assert_eq!(w.survivor(), split.survivor());
    let state = w.injuries().unwrap().part(LegR);
    assert_eq!((state.bleeding, state.bleed_seconds), (2, seconds - 120));
    assert!(state.hp < 34);
    assert_eq!(w.damage_taken(), 34 - state.hp);
    assert_eq!(w.hp(), 100);
    w.advance_time((seconds - 120) * 100).unwrap();
    let state = w.injuries().unwrap().part(LegR);
    assert_eq!((state.bleeding, state.bleed_seconds), (0, 0));
}

/// Targeted first aid spends one physical charge. Auto-selection favors
/// bleeding and then the greatest untreated deficit. Failed requests are free.
#[test]
fn treatment_uses_the_requested_part_and_preserves_the_pack() {
    let data = catalog(records());
    let mut w = patient(&data);
    assert_eq!(w.apply(Treat(Head)), Outcome::NoBandage);
    supplies(&mut w);
    w.injure_with(LegL, 18, Cut).unwrap();
    w.injure(ArmL, 50).unwrap();
    w.injure(Eyes, 5).unwrap();
    assert_eq!(w.injuries().unwrap().treatment_target(), Some(LegL));
    assert_eq!(w.apply(Treat(ArmR)), Outcome::FullHealth);
    assert_eq!(w.elapsed_moves(), 100);
    let cost = u64::from(w.treatment_cost().unwrap());
    assert_eq!(w.apply(Treat(Eyes)), Outcome::Bandaged);
    assert_eq!(
        (w.elapsed_moves(), w.healed(), w.last_treated()),
        (100 + cost, 0, Some(Head))
    );
    let head = w.injuries().unwrap().part(Head);
    assert_eq!(head.hp, 79);
    assert!(head.bandaged && !head.needs_treatment());
    assert_eq!(w.instance(1).unwrap().count, 2);
    assert_eq!(w.apply(Treat(Head)), Outcome::FullHealth);
    assert_eq!((w.elapsed_moves(), w.last_treated()), (100 + cost, None));
    for part in [LegL, ArmL] {
        assert_eq!(w.apply(Bandage), Outcome::Bandaged);
        assert_eq!(w.last_treated(), Some(part));
        assert_eq!(w.injuries().unwrap().part(part).bleeding, 0);
    }
    assert_eq!(w.count(Item::Bandage), 0);
    assert_eq!(w.instance(1), None);
    assert_eq!(w.injuries().unwrap().treatment_target(), None);
}

/// A dressing applied while under attack must retain the feedback and time
/// of the original treatment, while new hits weaken it before the next action.
#[test]
fn treatment_can_be_damaged_by_attacks_during_the_action() {
    let mut rows = records();
    for part in BodyPart::ALL {
        rows.push(json!({"type":"body_part","id":part.id(),"hit_size_relative":[0,u8::from(part==Head),0]}));
    }
    let data = catalog(rows);
    let mut w = patient(&data);
    supplies(&mut w);
    w.injure(Head, 10).unwrap();
    w.spawn_zombie(p(1), ATTACKER).unwrap();
    let before = w.elapsed_moves();
    let cost = w.treatment_cost().unwrap();
    assert_eq!(w.apply(Treat(Head)), Outcome::Bandaged);
    assert_eq!(w.elapsed_moves() - before, u64::from(cost));
    assert_eq!(
        (w.last_treated(), w.last_hit_part(), w.damage_taken()),
        (Some(Head), Some(Head), 15)
    );
    let state = w.injuries().unwrap().part(Head);
    assert_eq!((state.hp, state.bandage_seconds), (59, 6 * 3600 - 3));
    assert!(state.bandaged && state.needs_treatment());
    assert_eq!(w.injuries().unwrap().treatment_target(), Some(Head));
    assert!(w.treatment_cost().unwrap() > cost);
}

/// Force immediate healing and disinfection. The preview must match the
/// clamped gain, and a fractured leg cannot benefit from instant healing.
#[test]
fn treatment_preview_matches_effect_and_respects_fractures() {
    let mut rows = records();
    let action = &mut rows[2]["use_action"];
    action["limb_power"] = json!(10);
    action["bite"] = json!(1.0);
    let data = catalog(rows);
    let mut w = patient(&data);
    supplies(&mut w);
    w.injure_with(Head, 3, Bite).unwrap();
    w.injure(Torso, 20).unwrap();
    w.injure(LegL, 84).unwrap();
    for (part, gain) in [(Head, 3), (Torso, 15), (LegL, 0)] {
        assert_eq!(w.treatment_healing(part), gain);
        assert_eq!(w.apply(Treat(part)), Outcome::Bandaged);
        assert_eq!(w.healed(), gain);
    }
    let health = w.injuries().unwrap();
    assert!(!health.part(Head).bitten);
    assert_eq!((health.part(Head).hp, health.part(Torso).hp), (84, 79));
    let leg = health.part(LegL);
    assert!(leg.fractured);
    assert_eq!(
        leg.healing_per_day_x100(LegL, w.bandage_treatment().unwrap()),
        100
    );
}

/// Set the medicine rate to one HP each five minutes so the boundary check
/// is exact. The remaining wrap expires after one day even with damage left.
#[test]
fn treatment_recovers_on_regen_ticks_and_expires() {
    let mut rows = records();
    rows.push(
        json!({"type":"effect_type","id":"bandaged","int_dur_factor":"6 hours",
        "max_intensity":16,"base_mods":{"healing_rate":[288]}}),
    );
    let data = catalog(rows);
    let mut w = patient(&data);
    supplies(&mut w);
    w.injure(ArmL, 10).unwrap();
    w.apply(Bandage);
    w.advance_time(29_999 - w.elapsed_moves() as u32).unwrap();
    assert_eq!(w.injuries().unwrap().part(ArmL).hp, 74);
    w.advance_time(1).unwrap();
    assert_eq!(w.injuries().unwrap().part(ArmL).hp, 75);
    w.advance_time(9 * 30_000).unwrap();
    let arm = w.injuries().unwrap().part(ArmL);
    assert_eq!(arm.hp, 84);
    assert!(!arm.bandaged);

    let data = catalog(records());
    let mut w = patient(&data);
    supplies(&mut w);
    w.injure(ArmR, 75).unwrap();
    w.apply(Bandage);
    let seconds = w.injuries().unwrap().part(ArmR).bandage_seconds;
    w.advance_time(seconds * 100).unwrap();
    let arm = w.injuries().unwrap().part(ArmR);
    assert!(arm.hp < arm.max_hp && !arm.bandaged && arm.needs_treatment());
    assert_eq!(arm.bandage_seconds, 0);
}

/// Repeated deep bites advance the current wound by 40 minutes, then by
/// 25 minutes once infected. A fatal infection interrupts a long wait.
#[test]
fn a_neglected_limb_bite_can_kill_through_infection() {
    let data = catalog(records());
    let mut w = patient(&data);
    for _ in 0..10 {
        w.injure_with(ArmR, 1, Bite).unwrap();
    }
    let arm = w.injuries().unwrap().part(ArmR);
    assert!(arm.bitten && !arm.infected);
    assert_eq!(arm.wound_seconds, 6 * 3600 + 1);
    w.advance_time(100).unwrap();
    let arm = w.injuries().unwrap().part(ArmR);
    assert!(arm.infected && !arm.bitten);
    assert_eq!(arm.wound_seconds, 1);
    for _ in 0..58 {
        w.injure_with(ArmR, 1, Bite).unwrap();
    }
    assert_eq!(
        w.injuries().unwrap().part(ArmR).wound_seconds,
        1 + 58 * 25 * 60
    );
    assert_eq!(w.hp(), 100);
    w.advance_time(1_000_000).unwrap();
    assert_eq!((w.hp(), w.elapsed_moves()), (0, 200));
    assert!(w.injuries().unwrap().parts().all(|(_, s)| s.hp == 0));
}

/// What: fatal 24h sepsis sets `needs.death = Some(NeedDeath::Sepsis)`,
/// round-trips cleanly across `snapshot`/`restore_snapshot`, and rejects a
/// forged `death: "sepsis"` save when no fatal infection occurred.
/// Why: P1-8 survival UX requires memorials and death notices to record fatal
/// sepsis while preserving strict snapshot validation.
/// How: enable `needs` on a patient, trigger 24h sepsis, check `NeedDeath::Sepsis`
/// and snapshot round-trip, then tamper an alive save with `"sepsis"`.
#[test]
fn fatal_sepsis_sets_need_death_roundtrips_and_rejects_forged_sepsis() {
    let data = catalog(records());
    let fresh = || {
        let mut w = patient(&data);
        w.enable_needs().unwrap();
        w
    };
    let mut w = fresh();
    for _ in 0..10 {
        w.injure_with(ArmR, 1, Bite).unwrap();
    }
    w.advance_time(100).unwrap();
    for _ in 0..58 {
        w.injure_with(ArmR, 1, Bite).unwrap();
    }
    w.advance_time(1_000_000).unwrap();
    assert_eq!(w.hp(), 0);
    assert_eq!(w.needs().unwrap().death, Some(crt_core::NeedDeath::Sepsis));

    let snap = w.snapshot().unwrap();
    let mut restored = fresh();
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    assert_eq!(
        serde_json::to_vec(&restored.snapshot().unwrap()).unwrap(),
        serde_json::to_vec(&snap).unwrap()
    );

    let mut forged = serde_json::to_value(fresh().snapshot().unwrap()).unwrap();
    forged["needs"]["death"] = json!("sepsis");
    let forged_snap: crt_core::WorldSnapshot = serde_json::from_value(forged).unwrap();
    assert!(fresh()
        .restore_snapshot(&forged_snap, |_| unreachable!())
        .is_err());
}
