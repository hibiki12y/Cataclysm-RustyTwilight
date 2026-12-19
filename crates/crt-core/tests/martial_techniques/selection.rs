//! Resolve real BN attacks through the ordinary action path and combat RNG.
use super::*;

fn selected(style: &str, seed: u64) -> World<'static> {
    let mut w = world(catalog(), style, seed, true);
    w.enable_martial_selection().unwrap();
    w
}

fn auto(style: &str, seed: u64) -> World<'static> {
    let mut w = selected(style, seed);
    w.select_automatic_techniques().unwrap();
    w
}

/// Validate a newly priced critical and an ordinary attack against the same
/// rolls. An invalid manual choice must fall back to the unchanged basic hit.
#[test]
fn manual_attacks_do_not_substitute_an_automatic_move() {
    let mut observed = [false; 2];
    for seed in 0..32 {
        let mut w = auto("style_boxing", seed);
        w.spawn_monster(p(3), "target").unwrap();
        w.set_technique(Some("tec_boxing_rapid")).unwrap();
        assert!(!w.automatic_techniques());
        let mut plain = w.clone();
        plain.set_technique(None).unwrap();
        let expected = w.elapsed_cost(plain.attack_cost() * 75 / 100);
        assert_eq!(w.apply(Step(East)), plain.apply(Step(East)));
        match w.combat_report().unwrap().attacks[0].result {
            HitResult::Critical => {
                assert_eq!(used(&w), None);
                assert_eq!(w.elapsed_moves(), plain.elapsed_moves());
                assert_eq!(w.combat_report(), plain.combat_report());
                observed[0] = true;
            }
            HitResult::Hit => {
                assert_eq!(used(&w), Some("tec_boxing_rapid"));
                assert_eq!(w.elapsed_moves(), u64::from(expected));
                observed[1] = true;
            }
            _ => {}
        }
        if observed == [true; 2] {
            break;
        }
    }
    assert_eq!(observed, [true; 2]);
}

/// Exercise different positive weights across fixed seeds. Only moves in
/// the actual hit class qualify, and each sweep charges the discounted time.
#[test]
fn momentum_weights_and_critical_classes_apply_after_the_hit() {
    let mut seen = [0; 4];
    for seed in 0..128 {
        let mut w = auto("style_capoeira", seed);
        w.apply(Step(West));
        w.spawn_monster(p(2), "target").unwrap();
        let before = w.elapsed_moves();
        let base = w.attack_cost();
        w.apply(Step(East));
        let report = &w.combat_report().unwrap().attacks[0];
        let slot = match (report.result, used(&w)) {
            (HitResult::Hit, Some("tec_capoeira_pushkick")) => 0,
            (HitResult::Hit, Some("tec_capoeira_sweepkick")) => 1,
            (HitResult::Critical, Some("tec_capoeira_circlekick")) => 2,
            (HitResult::Critical, Some("tec_capoeira_spinkick")) => 3,
            (HitResult::Miss | HitResult::Dodge, Some("tec_capoeira_feint")) => continue,
            other => panic!("unexpected {other:?} seed {seed}"),
        };
        seen[slot] += 1;
        if slot == 1 || slot == 3 {
            assert_eq!(
                w.elapsed_moves() - before,
                u64::from(w.elapsed_cost(base * 75 / 100))
            );
        }
    }
    assert!(seen.iter().all(|&n| n > 0), "{seen:?}");
    assert!(seen[1] + seen[3] > seen[0] + seen[2], "{seen:?}");
}

/// Deployed weapons do not need a learned style for innate techniques.
/// A real weapon's eligible attack must survive the combat report reload.
#[test]
fn the_catalogs_knife_can_supply_an_automatic_attack() {
    let data = Catalog::load(&root()).unwrap();
    let setup = |seed| {
        let mut w = world(&data, "style_boxing", seed, true);
        w.enable_martial_selection().unwrap();
        w.set_martial_style(None).unwrap();
        w.spawn_monster(p(3), "mon_zombie").unwrap();
        w.select_automatic_techniques().unwrap();
        w
    };
    for seed in 0..32 {
        let mut w = setup(seed);
        wield(&mut w, "knife_combat");
        let candidates: Vec<_> = w.weapon_techniques().map(|t| t.id.clone()).collect();
        assert!(!candidates.is_empty());
        w.apply(Step(East));
        if let Some(id) = used(&w) {
            assert!(candidates.iter().any(|x| x == id));
            let mut resumed = setup(seed);
            restore(&mut resumed, &save(&w)).unwrap();
            assert_eq!(save(&resumed), save(&w));
            return;
        }
    }
    panic!("the knife never triggered");
}

/// The feint halves the full cost of a miss. It is passive, cannot be
/// selected as an attack and does not spend a weighted choice roll.
#[test]
fn missed_attacks_recover_without_spending_a_selection_roll() {
    let mut w = selected("style_capoeira", 42);
    w.spawn_monster(p(3), "agile").unwrap();
    assert!(w.set_technique(Some("tec_capoeira_feint")).is_err());
    let mut other = w.clone();
    other.select_automatic_techniques().unwrap();
    let expected = w.elapsed_cost(w.attack_cost() / 2);
    for game in [&mut w, &mut other] {
        assert_eq!(game.apply(Step(East)), Outcome::Missed);
        assert_eq!(used(game), Some("tec_capoeira_feint"));
        assert_eq!(game.elapsed_moves(), u64::from(expected));
    }
    assert_eq!(save(&w)["combat"], save(&other)["combat"]);
    let valid = save(&other);
    let mut resumed = selected("style_capoeira", 42);
    resumed.spawn_monster(p(3), "agile").unwrap();
    restore(&mut resumed, &valid).unwrap();
    assert_eq!(save(&resumed), valid);
    let mut forged = valid;
    forged["combat"]["report"]["attacks"][0]["technique"] = json!("tec_capoeira_sweepkick");
    assert!(restore(&mut resumed, &forged).is_err());
}

/// A second sweep against a downed target must use basic damage and time.
/// Compare the same ordinary hit with and without a manual selection.
#[test]
fn a_downed_victim_does_not_take_another_sweep() {
    for seed in 0..64 {
        let mut w = selected("style_capoeira", seed);
        w.apply(Step(West));
        w.spawn_monster(p(2), "target").unwrap();
        w.set_technique(Some("tec_capoeira_sweepkick")).unwrap();
        w.apply(Step(East));
        if used(&w).is_none() || w.monsters()[0].down_until() <= w.elapsed_moves() {
            continue;
        }
        let mut plain = w.clone();
        plain.set_technique(None).unwrap();
        w.apply(Step(East));
        plain.apply(Step(East));
        if w.combat_report().unwrap().attacks[0].result != HitResult::Hit {
            continue;
        }
        assert_eq!(used(&w), None);
        assert_eq!(w.combat_report(), plain.combat_report());
        assert_eq!(w.elapsed_moves(), plain.elapsed_moves());
        return;
    }
    panic!("no two ordinary hits");
}

/// Judo turns the opponent around before knockback. An occupied square
/// behind the player must never be overwritten by a throw.
#[test]
fn the_back_throw_respects_both_sides_of_the_survivor() {
    for occupied in [false, true] {
        let mut thrown = false;
        for seed in 0..32 {
            let mut w = selected("style_judo", seed);
            w.spawn_monster(p(3), "target").unwrap();
            if occupied {
                w.spawn_monster(p(1), "target").unwrap();
            }
            w.set_technique(Some("tec_judo_backthrow")).unwrap();
            w.apply(Step(East));
            if used(&w).is_none() {
                continue;
            }
            assert_eq!(w.monsters()[0].position, if occupied { p(4) } else { p(1) });
            assert!(w.monsters()[0].down_until() > 0 && w.monsters()[0].stunned_until() > 0);
            if occupied {
                assert_eq!(w.monsters()[1].position, p(1));
            }
            thrown = true;
            break;
        }
        assert!(thrown);
    }
}

/// Bind the new selection mode to its rule set. A simultaneous manual
/// choice must fail without changing the loaded world or its combat stream.
#[test]
fn a_saved_automatic_fight_replays_the_same_hits_and_rolls() {
    let mut w = auto("style_boxing", 42);
    w.spawn_monster(p(3), "target").unwrap();
    let mut fresh = w.clone();
    w.apply(Step(East));
    let valid = save(&w);
    let before = save(&fresh);
    for (path, value) in [
        ("attack", json!("tec_boxing_rapid")),
        ("selection", json!(null)),
    ] {
        let mut edited = valid.clone();
        edited["arts"][path] = value;
        assert!(restore(&mut fresh, &edited).is_err());
        assert_eq!(save(&fresh), before);
    }
    restore(&mut fresh, &valid).unwrap();
    assert!(fresh.automatic_techniques());
    for _ in 0..10 {
        assert_eq!(w.apply(Step(East)), fresh.apply(Step(East)));
        assert_eq!(save(&w), save(&fresh));
    }
}

/// Hit-triggered Dragon counters must be chosen after the guard. The same
/// attack without the prerequisite hit has no automatic counter.
#[test]
fn real_block_counters_observe_the_buff_and_turn_limit() {
    let mut w = selected("style_dragon", 42);
    w.spawn_monster(p(3), "attacker").unwrap();
    w.apply(Wait);
    assert!(w.last_counter().is_none());
    for _ in 0..5 {
        w.apply(Step(East));
        if let Some(t) = w.last_counter() {
            assert_eq!(t.id, "tec_dragon_blockcounter");
            assert_eq!(
                w.combat_report()
                    .unwrap()
                    .attacks
                    .iter()
                    .filter(|a| a.technique.as_deref() == Some(t.id.as_str()))
                    .count(),
                1
            );
            return;
        }
    }
    panic!("a buffed guard never countered");
}

/// A weighted dodge counter at a wall can use either Lizard response.
/// The same style away from the wall can never perform its wall counter.
#[test]
fn wall_counters_follow_a_real_dodge_and_the_adjacent_tile() {
    let mut seen = [false; 2];
    for seed in 0..256 {
        for wall in [false, true] {
            let mut w = selected("style_lizard", seed);
            if wall {
                w.apply(Step(West));
            }
            w.spawn_monster(if wall { p(2) } else { p(3) }, "unsteady")
                .unwrap();
            w.apply(Wait);
            if let Some(counter) = w.last_counter() {
                assert_eq!(
                    w.combat_report().unwrap().attacks[0].result,
                    HitResult::Dodge
                );
                if !wall {
                    assert_eq!(counter.id, "tec_lizard_counter");
                } else {
                    seen[usize::from(counter.id == "tec_lizard_wallcounter")] = true;
                }
            }
        }
        if seen == [true; 2] {
            break;
        }
    }
    assert_eq!(seen, [true; 2]);
}

/// Negative weighting is a one-in-N gate before the weighted choice. Exercise
/// the same skill, target and combat seeds with manual and automatic attacks.
#[test]
fn roundhouse_weight_does_not_gate_a_manual_attack() {
    let id = "tec_kickboxing_roundhouse";
    let mut ordinary = 0;
    let mut critical = 0;
    let mut other = 0;
    for seed in 0..128 {
        let mut w = auto("style_kickboxing", seed);
        w.spawn_monster(p(3), "target").unwrap();
        let mut manual = w.clone();
        manual.set_technique(Some(id)).unwrap();
        w.apply(Step(East));
        manual.apply(Step(East));
        let result = w.combat_report().unwrap().attacks[0].result;
        if !matches!(result, HitResult::Hit | HitResult::Critical) {
            continue;
        }
        assert_eq!(used(&manual), Some(id));
        if used(&w) == Some(id) {
            if result == HitResult::Critical {
                critical += 1;
            } else {
                ordinary += 1;
            }
        } else {
            other += 1;
        }
    }
    assert!(ordinary > 0 && critical > 0 && ordinary + critical < other);
}

/// A weight-only data change must invalidate a new save without changing
/// older snapshots or their deterministic combat rolls.
#[test]
fn old_fights_ignore_new_selection_fields_and_randomness() {
    let data = |weight| {
        Catalog::from_json(&json!([
        {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2},
        {"type":"terrain","id":"t_wall","name":"wall","symbol":"#","move_cost":0},
        {"type":"MONSTER","id":"target","hp":1000,"speed":0,"melee_skill":1,"melee_dice":1,"melee_dice_sides":1},
        {"type":"martial_art","id":"style","techniques":["rapid"]},
        {"type":"technique","id":"rapid","unarmed_allowed":true,"weighting":weight,
            "mult_bonuses":[{"stat":"movecost","scale":0.75}]}
    ]).to_string()).unwrap()
    };
    let a = data(-2);
    let b = data(3);
    for current in [false, true] {
        let mut w = world(&a, "style", 42, true);
        let mut other = world(&b, "style", 42, true);
        for game in [&mut w, &mut other] {
            if current {
                game.enable_martial_selection().unwrap();
                game.select_automatic_techniques().unwrap();
            } else {
                assert!(game.select_automatic_techniques().is_err());
                game.set_technique(Some("rapid")).unwrap();
            }
            game.spawn_monster(p(3), "target").unwrap();
        }
        let valid = save(&w);
        assert_eq!(restore(&mut other, &valid).is_err(), current);
        if !current {
            assert!(valid["arts"].get("selection").is_none());
            for _ in 0..8 {
                assert_eq!(w.apply(Step(East)), other.apply(Step(East)));
                assert_eq!(save(&w), save(&other));
            }
        }
    }
}
