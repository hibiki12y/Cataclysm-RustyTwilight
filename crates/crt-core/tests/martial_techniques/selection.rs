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

/// Checks that a new game picks techniques by itself, as BN does without
/// `manual_combat_mode`, and that another style keeps the choice of the
/// player. A fixed move ends with its style. A game of release 0.211.0 starts
/// with plain attacks and returns to them with each style.
#[test]
fn a_new_game_picks_techniques_by_itself() {
    let start = |wave| {
        let mut w = world(catalog(), "style_boxing", 1, true);
        w.enable_wave(wave).unwrap();
        w.enable_martial_selection().unwrap();
        w
    };
    let restyle = |w: &mut World| w.set_martial_style(Some("style_boxing")).unwrap();
    let mut w = start(Wave::CURRENT);
    assert!(w.automatic_techniques());
    restyle(&mut w);
    assert!(w.automatic_techniques());
    w.set_technique(None).unwrap();
    restyle(&mut w);
    assert!(!w.automatic_techniques(), "the player chose plain attacks");
    w.set_technique(Some("tec_boxing_rapid")).unwrap();
    restyle(&mut w);
    assert!(w.automatic_techniques() && w.selected_technique().is_none());

    let mut old = start(Wave::of_release("0.211.0").unwrap());
    assert!(!old.automatic_techniques());
    old.select_automatic_techniques().unwrap();
    restyle(&mut old);
    assert!(!old.automatic_techniques());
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

/// Change one field at a time. Before equipment blocking, only the two
/// carried wooden shields affect item rules. Both versions still check
/// their original style and spell data, even when the new gear is absent.
#[test]
fn equipment_rules_do_not_replace_legacy_item_style_or_spell_checks() {
    fn campaign(data: &Catalog, blocks: bool) -> World<'_> {
        let mut w = world(data, "style", 42, true);
        w.enable_martial_selection().unwrap();
        if blocks {
            w.enable_equipment_blocks().unwrap();
        }
        w.enable_magic(8, &[("spell", 0)]).unwrap();
        for id in ["shield_wooden", "shield_targe_wooden"] {
            w.give_starting_item(data.item_kind(id).unwrap()).unwrap();
        }
        w
    }
    let mut rows = vec![
        json!({"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":"."}),
        json!({"type":"terrain","id":"t_wall","name":"wall","move_cost":0,"symbol":"#"}),
        json!({"type":"martial_art","id":"style","arm_block":1}),
        json!({"type":"SPELL","id":"spell","effect":"target_attack","valid_targets":["hostile"],
            "damage_type":"bash","min_damage":10,"max_damage":25,"min_range":4,"base_casting_time":75}),
    ];
    for file in ["shields", "arms_armor"] {
        let path = root().join(format!("items/armor/{file}.json"));
        let items: Vec<Value> = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        rows.extend(items.into_iter().filter(|item| {
            matches!(
                item["id"].as_str(),
                Some("shield_wooden" | "shield_targe_wooden" | "shield_riot" | "2byarm_guard")
            )
        }));
    }
    let catalog =
        |rows: &[Value]| Catalog::from_json(&serde_json::to_string(rows).unwrap()).unwrap();
    let base = catalog(&rows);
    for blocks in [false, true] {
        let mut source = campaign(&base, blocks);
        let saved = save(&source);
        restore(&mut source, &saved).unwrap();
        for (id, field, value) in [
            ("shield_wooden", "coverage", json!(89)),
            ("shield_targe_wooden", "coverage", json!(54)),
            ("shield_riot", "coverage", json!(99)),
            ("2byarm_guard", "coverage", json!(74)),
            ("style", "force_unarmed", json!(true)),
            ("style", "arm_block", json!(2)),
            ("spell", "min_damage", json!(11)),
        ] {
            let mut changed = rows.clone();
            changed.iter_mut().find(|row| row["id"] == id).unwrap()[field] = value;
            let other = catalog(&changed);
            let wooden = matches!(id, "shield_wooden" | "shield_targe_wooden");
            let defense = matches!(field, "coverage" | "force_unarmed");
            let mut target = campaign(&other, blocks);
            let current = save(&target);
            for (path, differs) in [
                ("/item_rules", wooden),
                ("/arts/blocking", blocks && defense),
                ("/arts/rules", field == "arm_block"),
                ("/arts/requirements", false),
                ("/arts/selection/rules", false),
                ("/magic/rules", field == "min_damage"),
            ] {
                assert_eq!(
                    saved.pointer(path) != current.pointer(path),
                    differs,
                    "{id}.{field} at {path}, blocks={blocks}"
                );
            }
            assert_eq!(
                restore(&mut target, &saved).is_err(),
                blocks || wooden || !defense,
                "{id}.{field}, blocks={blocks}"
            );
            assert_eq!(save(&target), current);
        }
    }
}

/// At strength eight, the stance and Determination each block four damage.
/// Without the new buff on this very hit the BN score of 20 lets two through.
#[test]
fn muay_thai_get_hit_protects_against_the_triggering_strike() {
    for blocks in [false, true] {
        let fighter = Survivor {
            melee: 7,
            ..Survivor::new(catalog())
        };
        let mut w = world_with_fighter(catalog(), "style_muay_thai", 42, true, fighter);
        w.enable_martial_selection().unwrap();
        if blocks {
            w.enable_equipment_blocks().unwrap();
        }
        w.spawn_monster(p(3), "punch").unwrap();
        w.apply(Wait);
        let damage = &w.combat_report().unwrap().attacks[0].damage[0];
        assert_eq!((damage.raw, damage.dealt), (8, 0));
        assert_eq!(
            w.martial_buffs()
                .iter()
                .any(|b| b.id == "buff_muay_thai_ongethit"),
            blocks
        );
    }
}

/// A conductive parry cannot stop electricity. Fencing still grants Parry
/// and kills the attacker with a riposte before the electrical hit resolves.
#[test]
fn a_zero_reduction_parry_can_still_trigger_a_riposte() {
    let mut w = selected("style_fencing", 42);
    w.enable_equipment_blocks().unwrap();
    w.set_weapon_wear(crt_core::WeaponWear::Off);
    let baton = w
        .give_starting_item(catalog().item_kind("steel_baton").unwrap())
        .unwrap();
    w.wield_starting_item(baton).unwrap();
    w.spawn_monster(p(3), "shock").unwrap();
    let mut alone = w.clone();
    alone.apply(Wait);
    assert!(alone.monsters().is_empty());
    assert_eq!(alone.damage_taken(), 3);
    w.spawn_monster(p(1), "target").unwrap();
    let mut resumed = w.clone();
    w.apply(Wait);
    assert_eq!(w.last_special_attack(), Some(crt_core::SpecialAttack::Grab));
    assert_eq!(w.monsters().len(), 1);
    assert_eq!(w.monsters()[0].kind.id(), "target");
    assert_eq!(w.monsters()[0].hp, 1500);
    assert!(!w.grabbed());
    assert_eq!(w.last_counter().unwrap().id, "tec_fencing_riposte");
    assert!(w
        .martial_buffs()
        .iter()
        .any(|b| b.id == "buff_fencing_onblock"));
    let attacks = &w.combat_report().unwrap().attacks;
    assert_eq!(attacks.len(), 2);
    assert_eq!(attacks[0].technique.as_deref(), Some("tec_fencing_riposte"));
    assert_eq!(attacks[1].block.as_ref().unwrap().prevented, 0);
    assert_eq!(attacks[1].damage[0].dealt, 3);
    assert_eq!(w.last_hit_blocked(), 0);
    restore(&mut resumed, &save(&w)).unwrap();
    assert_eq!(save(&resumed), save(&w));
}

/// Aikido throws the attacker out of reach before its grab can take hold.
/// The landed hit must still be recorded even after the attacker moves.
#[test]
fn a_counter_throw_interrupts_the_grab_but_preserves_the_hit() {
    let mut w = selected("style_aikido", 42);
    w.enable_equipment_blocks().unwrap();
    w.spawn_monster(p(3), "grabber").unwrap();
    w.apply(Wait);
    assert_eq!(w.last_counter().unwrap().id, "tec_aikido_blockthrow");
    assert_eq!(w.monsters()[0].position, p(4));
    assert!(!w.grabbed());
    let attacks = &w.combat_report().unwrap().attacks;
    assert_eq!(attacks.len(), 2);
    assert_eq!(attacks[1].damage[0].raw, 3);
}

/// Neither sleep nor a projectile enters BN's melee block routine. Compare
/// actual damage with the absence of Muay Thai's timed hit bonus.
#[test]
fn sleeping_and_ranged_hits_skip_melee_buffs() {
    let mut sleeping = selected("style_muay_thai", 42);
    sleeping.enable_equipment_blocks().unwrap();
    sleeping.enable_needs().unwrap();
    sleeping.spawn_monster(p(3), "attacker").unwrap();
    sleeping.sleep(100).unwrap();
    assert_eq!(sleeping.damage_taken(), 3);
    let mut ranged = selected("style_muay_thai", 42);
    ranged.enable_equipment_blocks().unwrap();
    ranged.spawn_monster(p(8), "acid").unwrap();
    ranged.advance_time(300).unwrap();
    assert_eq!(
        ranged.last_special_attack(),
        Some(crt_core::SpecialAttack::Acid)
    );
    assert_eq!(ranged.damage_taken(), 5);
    for w in [sleeping, ranged] {
        assert!(w.martial_buffs().iter().all(|b| b.remaining.is_none()));
    }
}

/// The slower attacker lands 25 moves after the only guard was spent.
/// Toad's armor absorbs the blow, but its five-turn hit bonus still refreshes.
#[test]
fn an_armored_hit_refreshes_toad_after_the_last_block() {
    let mut w = selected("style_toad", 42);
    w.enable_equipment_blocks().unwrap();
    w.spawn_monster(p(3), "attacker").unwrap();
    w.spawn_monster(p(1), "delayed").unwrap();
    for (elapsed, attacker, counter) in [(100, "attacker", true), (25, "delayed", false)] {
        w.advance_time(elapsed).unwrap();
        let attacks = &w.combat_report().unwrap().attacks;
        assert_eq!(w.last_counter().is_some(), counter);
        assert_eq!(
            attacks.last().unwrap().attacker,
            crt_core::Combatant::Monster(attacker.into())
        );
        assert_eq!(w.damage_taken(), 0);
        assert_eq!(
            w.martial_buffs()
                .iter()
                .find(|b| b.id == "toad_ongethit")
                .unwrap()
                .remaining,
            Some(500)
        );
    }
}

/// Direct monster attacks bypass block_hit. Check both a style with a
/// hit bonus and a fencer whose baton would otherwise parry and riposte.
#[test]
fn direct_specials_skip_melee_guards_and_martial_events() {
    use crt_core::SpecialAttack::*;
    let mut legacy = selected("style_muay_thai", 42);
    legacy.spawn_monster(p(3), "scratch").unwrap();
    legacy.advance_time(100).unwrap();
    assert_eq!(legacy.last_special_attack(), Some(Scratch));
    assert_eq!((legacy.blocked_damage(), legacy.damage_taken()), (8, 0));
    for (id, kind, x) in [
        ("bite", Bite, 3),
        ("scratch", Scratch, 3),
        ("smash", Smash, 3),
        ("SMASH", Smash, 3),
        ("ACID_BARF", AcidBarf, 3),
        ("LUNGE", Lunge, 3),
        ("TAZER", Tazer, 3),
        ("slam", Slam, 3),
        ("GRAB_DRAG", GrabDrag, 3),
        ("RANGED_PULL", RangedPull, 5),
    ] {
        for style in ["style_muay_thai", "style_fencing"] {
            let mut w = selected(style, 42);
            w.enable_equipment_blocks().unwrap();
            if style == "style_fencing" {
                w.set_weapon_wear(crt_core::WeaponWear::Always);
                wield(&mut w, "steel_baton");
            }
            w.spawn_monster(p(x), id).unwrap();
            w.advance_time(100).unwrap();
            assert_eq!(w.last_special_attack(), Some(kind), "{id}");
            let attacks = &w.combat_report().unwrap().attacks;
            assert_eq!(attacks.len(), 1, "{id} {style}");
            let hit = &attacks[0];
            assert_eq!(hit.result, HitResult::Hit, "{id}");
            assert!(
                hit.block.is_none() && w.last_weapon_wear().is_none(),
                "{id}"
            );
            assert!(w.last_counter().is_none(), "{id}");
            assert!(
                w.martial_buffs().iter().all(|b| b.remaining.is_none()),
                "{id}"
            );
            if !matches!(kind, GrabDrag | RangedPull) {
                assert!(w.damage_taken() > 0, "{id}");
                assert!(hit.damage.iter().all(|d| d.blocked == 0), "{id}");
            }
        }
    }
}

/// Armor still covers a scripted torso hit. The very next attacker in
/// the same turn must face the guard that the scripted hit did not spend.
#[test]
fn a_scripted_hit_keeps_passive_armor_and_leaves_the_guard_available() {
    let mut w = selected("style_fencing", 42);
    w.enable_equipment_blocks().unwrap();
    w.set_weapon_wear(crt_core::WeaponWear::Off);
    let jacket = catalog().item_kind("jacket_leather").unwrap();
    let id = w.give_starting_item(jacket).unwrap();
    let weapon = w
        .give_starting_item(catalog().item_kind("steel_baton").unwrap())
        .unwrap();
    w.wield_starting_item(weapon).unwrap();
    assert_eq!(w.apply(ToggleInstance(id)), Outcome::Worn(jacket));
    w.spawn_monster(p(3), "slam").unwrap();
    w.spawn_monster(p(1), "attacker").unwrap();
    w.advance_time(100).unwrap();
    let attacks = &w.combat_report().unwrap().attacks;
    assert_eq!(attacks.len(), 3);
    assert!(attacks[0].block.is_none());
    let hit = &attacks[0].damage[0];
    assert_eq!((hit.raw, hit.blocked, hit.dealt), (10, 3, 7));
    assert_eq!(attacks[1].technique.as_deref(), Some("tec_fencing_riposte"));
    assert_eq!(attacks[2].block.as_ref().unwrap().id, weapon);
}

/// Only an acid projectile can spend a shield interception. Bile reaches
/// the eyes without wearing the shield or granting a melee hit bonus.
#[test]
fn a_shield_intercepts_acid_but_not_boomer_bile() {
    use crt_core::{CombatCondition::Blinded, SpecialAttack::*};
    // Seed 41 puts the acid on the torso and within the riot shield's coverage.
    let mut w = selected("style_muay_thai", 41);
    w.enable_equipment_blocks().unwrap();
    w.set_weapon_wear(crt_core::WeaponWear::Always);
    let shield = catalog().item_kind("shield_riot").unwrap();
    let id = w.give_starting_item(shield).unwrap();
    assert_eq!(w.apply(ToggleInstance(id)), Outcome::Worn(shield));
    for (name, kind, cost) in [("acid", Acid, 300), ("BOOMER", Boomer, 100)] {
        let mut game = w.clone();
        game.spawn_monster(p(5), name).unwrap();
        game.advance_time(cost).unwrap();
        assert_eq!(game.last_special_attack(), Some(kind));
        let hit = &game.combat_report().unwrap().attacks[0];
        assert_eq!(hit.result, HitResult::Hit);
        assert!(game.martial_buffs().iter().all(|b| b.remaining.is_none()));
        if kind == Acid {
            let guard = hit.block.as_ref().unwrap();
            assert_eq!(guard.id, id);
            assert!(guard.intercepted && guard.prevented > 0);
            assert_eq!(game.armor_damage(id), Some(1));
        } else {
            assert!(hit.block.is_none());
            assert_eq!(game.armor_damage(id), Some(0));
            assert_eq!(game.combat_conditions()[&Blinded], 1200);
        }
    }
}

/// Replay the same grab with and without the new limb rules. The defender
/// raises the healthier arm before damage, but the grab itself still lands.
#[test]
fn a_grab_targets_the_healthier_arm_without_changing_the_hit_roll() {
    use crt_core::BodyPart::*;
    for seed in [0, 1, 2, 3, 42, 212] {
        let mut old = world_with_fighter(
            catalog(),
            "style_karate",
            seed,
            true,
            Survivor::new(catalog()),
        );
        old.enable_martial_selection().unwrap();
        old.set_martial_style(None).unwrap();
        let mut fresh = old.clone();
        fresh.enable_equipment_blocks().unwrap();
        let mut injured = fresh.clone();
        injured.injure(ArmL, 1).unwrap();
        for w in [&mut old, &mut fresh, &mut injured] {
            w.spawn_monster(p(3), "grabber").unwrap();
            w.apply(Wait);
            assert!(w.grabbed(), "seed {seed}");
            assert_eq!(w.last_special_attack(), Some(crt_core::SpecialAttack::Grab));
        }
        let original = &old.combat_report().unwrap().attacks[0];
        assert_eq!(original.damage[0].dealt, 3);
        for (w, arm) in [(&fresh, ArmL), (&injured, ArmR)] {
            let hit = &w.combat_report().unwrap().attacks[0];
            assert_eq!(hit.attack_roll, original.attack_roll);
            assert_eq!(hit.dodge_roll, original.dodge_roll);
            assert_eq!(hit.part, Some(arm), "seed {seed}");
            assert!(hit.block.is_none());
            assert_eq!(hit.damage[0].raw, original.damage[0].raw);
            assert_eq!(hit.damage[0].dealt, 2);
            assert_eq!(w.injuries().unwrap().part(arm).hp, 82);
        }
    }
}
