//! Real actions put the held weapon, selected damage source and free hands
//! through the same combat and checkpoint paths as a campaign.
use super::*;
use crt_core::{
    Action::{Reach, SetShieldSide},
    BodyPart::{ArmL, ArmR},
    Side, WeaponWear,
};

fn checkout() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| Catalog::load(&root()).unwrap())
}
fn enable(w: &mut World<'_>) {
    w.enable_martial_selection().unwrap();
    w.enable_equipment_blocks().unwrap();
    w.enable_martial_conditions().unwrap();
}
fn current(style: &str) -> World<'static> {
    let mut w = game(style);
    enable(&mut w);
    w
}

/// BN accepts both Taekwondo buffs and its kicks with an occupied hand.
/// A selected stab keeps its id but contributes no damage, timing or wear.
#[test]
fn taekwondo_keeps_the_weapon_but_uses_a_bare_swing() {
    let mut w = current("style_taekwondo");
    assert!(w.known_styles().any(|s| s.id == "style_kicks"));
    let mut old = game("style_taekwondo");
    old.enable_martial_selection().unwrap();
    old.enable_equipment_blocks().unwrap();
    wield(&mut old, "baton");
    let kick = "tec_taekwondo_sweep";
    assert!(!has(&old, kick));
    let id = wield(&mut w, "baton");
    w.set_weapon_attack(Some("TIP")).unwrap();
    w.set_technique(Some(kick)).unwrap();
    assert_eq!(w.martial_buffs().len(), 2);
    assert_eq!(w.attack_damage(), w.attack_damage_for(None));
    assert_eq!(w.attack_cost(), w.attack_cost_for(None));
    assert_eq!(w.stamina_cost(), w.stamina_cost_for(None));
    assert_eq!(w.weapon_attack_damage("TIP").unwrap().len(), 1);
    w.set_weapon_wear(WeaponWear::Always);
    w.spawn_monster(p(3), "target").unwrap();
    let mut resumed = current("style_taekwondo");
    resumed.set_weapon_wear(WeaponWear::Always);
    resumed.spawn_monster(p(3), "target").unwrap();
    restore(&mut resumed, &save(&w)).unwrap();
    for game in [&mut w, &mut resumed] {
        assert_eq!(game.apply(Step(East)), Outcome::Hit);
        assert_eq!(used(game), Some(kick));
        let attack = &game.combat_report().unwrap().attacks[0];
        assert!(attack.weapon_attack.is_none());
        assert_eq!(attack.damage.len(), 1);
        assert_eq!(game.weapon_instance(), Some(id));
        assert_eq!(game.last_weapon_wear(), None);
        game.set_martial_style(None).unwrap();
        assert_eq!(game.selected_weapon_attack().unwrap().id, "TIP");
        assert_eq!(game.weapon_attack_damage("TIP").unwrap().len(), 2);
    }
    assert_eq!(save(&w), save(&resumed));
}

/// A kick is eligible with a fist weapon even when the style itself does
/// not force bare attacks. Only that kick loses the weapon's cutting edge.
#[test]
fn a_single_kick_drops_the_edge_only_for_its_own_hit() {
    let mut w = world(checkout(), "style_muay_thai", 42, true);
    enable(&mut w);
    let id = wield(&mut w, "knuckle_katar");
    assert_eq!(w.melee_natural_hands(), 1);
    let kick = "tec_muay_thai_kick";
    assert!(has(&w, kick));
    w.set_technique(Some(kick)).unwrap();
    assert_eq!(w.attack_damage(), w.attack_damage_for(None));
    w.spawn_monster(p(3), "mon_zombie").unwrap();
    assert!(matches!(
        w.apply(Step(East)),
        Outcome::Hit | Outcome::Killed
    ));
    let report = &w.combat_report().unwrap().attacks[0];
    assert_eq!(report.technique.as_deref(), Some(kick));
    assert!(report
        .damage
        .iter()
        .all(|r| r.kind == crt_core::DamageType::Bash));
    assert_eq!(w.weapon_instance(), Some(id));
    w.set_technique(None).unwrap();
    assert_ne!(w.attack_damage(), w.attack_damage_for(None));
}

/// A reach command explicitly uses the held quarterstaff. The same staff
/// must not hit an adjacent target during an ordinary kicking stance strike.
#[test]
fn reach_uses_the_weapon_even_in_a_kicking_stance() {
    let mut w = world(checkout(), "style_kicks", 42, true);
    enable(&mut w);
    let id = wield(&mut w, "q_staff");
    w.set_weapon_attack(Some("BASH_REACH")).unwrap();
    w.set_weapon_wear(WeaponWear::Always);
    w.select_automatic_techniques().unwrap();
    assert_eq!(w.weapon_techniques().count(), 0);
    w.spawn_monster(p(4), "mon_zombie").unwrap();
    assert!(matches!(
        w.apply(Reach(East)),
        Outcome::Hit | Outcome::Killed
    ));
    let attack = &w.combat_report().unwrap().attacks[0];
    assert_eq!(attack.weapon_attack.as_ref().unwrap().id, "BASH_REACH");
    assert!(attack.technique.is_none());
    assert_eq!(w.last_weapon_wear().unwrap().id, id);
}

/// Check the same five garments and two hand states as the native probe.
/// NAILS adds three cut per available hand before the cutting skill scale.
#[test]
fn natural_attacks_follow_hand_coverage_and_shield_side() {
    let data = checkout();
    let mut base = world(data, "style_none", 42, true);
    enable(&mut base);
    base.enable_environment(crt_core::Calendar::default(), 42)
        .unwrap();
    base.enable_thermoregulation().unwrap();
    base.enable_mutations(&["NAILS"]).unwrap();
    let bare = base.attack_damage();
    for (gear, free) in [
        ("gloves_leather", 0),
        ("gloves_fingerless", 2),
        ("shield_riot", 1),
        ("shield_targe_wooden", 2),
    ] {
        let mut w = base.clone();
        let clothing = w.give_starting_item(data.item_kind(gear).unwrap()).unwrap();
        let fist = w
            .give_starting_item(data.item_kind("knuckle_brass").unwrap())
            .unwrap();
        assert!(
            matches!(w.apply(ToggleInstance(clothing)), Outcome::Worn(_)),
            "{gear}"
        );
        assert_eq!(w.melee_natural_hands(), free, "{gear}");
        assert_eq!(w.attack_damage() + u16::from(2 - free) * 2, bare, "{gear}");
        assert!(matches!(w.apply(ToggleInstance(fist)), Outcome::Wielded(_)));
        assert_eq!(w.melee_natural_hands(), u8::from(free == 2), "{gear}");
        if gear == "shield_riot" {
            let before = w.attack_damage();
            assert_eq!(
                w.apply(SetShieldSide(clothing, Side::Right)),
                Outcome::ShieldSide(Side::Right)
            );
            assert_eq!(w.melee_natural_hands(), 1);
            assert_eq!(w.attack_damage(), before + 2);
            let mut next = base.clone();
            restore(&mut next, &save(&w)).unwrap();
            assert_eq!(next.melee_natural_hands(), 1);
            assert_eq!(next.attack_damage(), w.attack_damage());
        }
    }
}

/// A bookcase diagonally next to the player is impassable despite lacking
/// the WALL terrain flag. Moving away suspends both the buff and the tail.
#[test]
fn a_diagonal_bookcase_unlocks_lizard_moves_without_a_wall_flag() {
    let data = checkout();
    let spec: MapSpec = serde_json::from_value(
        json!({"rows":[".......","...b..."],"fill_ter":"t_floor","furniture":{"b":"f_bookcase"}}),
    )
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), p(2)).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_weapon_attacks().unwrap();
    w.enable_martial_arts(5, &["style_lizard"]).unwrap();
    w.enable_martial_techniques().unwrap();
    w.set_martial_style(Some("style_lizard")).unwrap();
    let tail = "tec_lizard_tail";
    assert!(!has(&w, tail));
    enable(&mut w);
    w.set_technique(Some(tail)).unwrap();
    assert!(w
        .martial_buffs()
        .iter()
        .any(|b| b.id == "buff_lizard_static"));
    assert_eq!(w.apply(Step(West)), Outcome::Moved);
    assert!(w.active_technique().is_none());
    assert!(w.martial_buffs().is_empty());
    w.apply(Step(East));
    assert_eq!(w.active_technique().unwrap().id, tail);
    assert!(w
        .martial_buffs()
        .iter()
        .any(|b| b.id == "buff_lizard_onmove"));
}

/// BN disables attacks at one eighth arm HP. With both arms disabled an
/// ordinary blow deals one tenth damage, but a dormant move stays selected.
#[test]
fn both_arms_at_the_threshold_suspend_attacks_and_preserve_the_selection() {
    let mut w = current("style_taekwondo");
    let kick = "tec_taekwondo_sweep";
    let baseline = w.attack_damage();
    w.set_technique(Some(kick)).unwrap();
    for (part, count) in [(ArmL, 1), (ArmR, 0)] {
        let hp = w.injuries().unwrap().part(part).max_hp;
        w.injure(part, hp - hp / 8 - 1).unwrap();
        assert!(w.active_technique().is_some());
        w.injure(part, 1).unwrap();
        assert_eq!(w.working_arms(), count);
    }
    assert!(w.active_technique().is_none());
    assert_eq!(w.selected_technique().unwrap().id, kick);
    assert_eq!(w.attack_damage(), baseline / 10);
    let mut restored = current("style_taekwondo");
    restore(&mut restored, &save(&w)).unwrap();
    assert_eq!(save(&restored), save(&w));
    let mut bad = save(&w);
    bad["arts"]["conditions"] = json!(1);
    assert!(restore(&mut restored, &bad).is_err());
    assert_eq!(save(&restored), save(&w));
}

/// At zero stamina the BN damage multiplier is 0.5. The quarter-stamina
/// boundary must already give the full average rather than a rounded loss.
#[test]
fn exhausted_damage_scales_up_to_one_quarter_stamina() {
    let data = catalog();
    let survivor = Survivor {
        strength: 20,
        dexterity: 20,
        melee: 10,
        ..Survivor::new(data)
    };
    let damage = |stamina| {
        let mut w = world_with_fighter(
            data,
            "style_none",
            42,
            true,
            Survivor {
                stamina,
                ..survivor
            },
        );
        enable(&mut w);
        w.attack_damage()
    };
    let full = damage(survivor.stamina);
    assert_eq!(damage(survivor.stamina / 4), full);
    assert_eq!(damage(0), full / 2);
    assert!((full / 2 + 1..full).contains(&damage(survivor.stamina / 8)));
}

/// Compare every concrete item under both campaign rules. Only BN's two
/// physical fist weapons with a missing original volume gain eligibility.
#[test]
fn implicit_volume_changes_only_the_two_fist_weapons() {
    let data = checkout();
    let mut old = world(data, "style_none", 42, true);
    old.enable_martial_selection().unwrap();
    old.enable_equipment_blocks().unwrap();
    let mut w = old.clone();
    w.enable_martial_conditions().unwrap();
    let mut new = Vec::new();
    for id in data.item_ids() {
        let item = data.item_kind(id).unwrap();
        let old_stats = old.weapon_stats(item);
        assert_eq!(old_stats, data.profiled_weapon_stats(item), "{id}");
        if w.weapon_stats(item) != old_stats {
            assert_eq!(old_stats, None);
            assert_eq!(data.item_definition(id).unwrap().volume_ml, 1);
            new.push(id);
        }
    }
    new.sort_unstable();
    assert_eq!(new, ["bagh_nakha", "knuckle_brass"]);
    let id = wield(&mut w, "knuckle_brass");
    assert_eq!(w.weapon_stats(w.weapon().unwrap()).unwrap().attack_cost, 70);
    assert_eq!(w.damage_weapon(id), Some(false));
    let mut resumed = old.clone();
    resumed.enable_martial_conditions().unwrap();
    restore(&mut resumed, &save(&w)).unwrap();
    assert_eq!(resumed.weapon_condition(id).unwrap().level, 1);
    assert_eq!(save(&w), save(&resumed));
    assert!(restore(&mut old, &save(&w)).is_err());
}

/// BN's has_weapon() follows used_weapon(). All five held items permit
/// Taekwondo's snatch in the new rules, without changing old saves.
#[test]
fn snatching_uses_the_stance_instead_of_the_held_item() {
    let snatch = "tec_taekwondo_disarm";
    let mut original = world(checkout(), "style_taekwondo", 42, true);
    enable(&mut original);
    let mut current = original.clone();
    current.enable_technique_checks().unwrap();
    assert!(current.enable_technique_checks().is_err());
    assert!(has(&original, snatch));
    assert!(has(&current, snatch));
    for name in [
        "2x4",
        "knuckle_brass",
        "knife_combat",
        "katana",
        "spear_wood",
    ] {
        let mut old = original.clone();
        let mut w = current.clone();
        wield(&mut old, name);
        let held = wield(&mut w, name);
        assert!(!has(&old, snatch), "{name}");
        assert!(w.character_techniques().any(|t| t.id == snatch), "{name}");
        w.set_technique(Some(snatch)).unwrap();
        assert_eq!(w.weapon_instance(), Some(held));
        assert!(w.force_unarmed());
    }
    assert!(restore(&mut original, &save(&current)).is_err());
    let mut forged = save(&current);
    forged["arts"]["technique_checks"] = json!(1);
    let before = save(&current);
    assert!(restore(&mut current, &forged).is_err());
    assert_eq!(save(&current), before);
}

/// Strike a real feral and a zombie after reloading. The feral drops one
/// physical pipe and the survivor keeps the knife. A second hit cannot
/// disarm the same target again or duplicate its weapon.
#[test]
fn taekwondo_drops_one_pipe_only_from_an_armed_feral() {
    let d = checkout();
    let snatch = "tec_taekwondo_disarm";
    let pipe = d.item_kind("pipe").unwrap();
    for (enemy, armed) in [("mon_feral_human_pipe", true), ("mon_zombie", false)] {
        let mut start = world(d, "style_taekwondo", 42, true);
        enable(&mut start);
        start.enable_technique_checks().unwrap();
        let mut w = start.clone();
        let held = wield(&mut w, "knife_combat");
        w.set_technique(Some(snatch)).unwrap();
        w.spawn_monster(p(3), enemy).unwrap();
        start.spawn_monster(p(3), enemy).unwrap();
        let mut resumed = start.clone();
        restore(&mut resumed, &save(&w)).unwrap();
        for game in [&mut w, &mut resumed] {
            assert_eq!(game.apply(Step(East)), Outcome::Hit, "{enemy}");
            assert_eq!(used(game), armed.then_some(snatch), "{enemy}");
            assert_eq!(game.monsters()[0].disarmed(), armed);
            assert_eq!(game.weapon_instance(), Some(held));
            if armed {
                assert_eq!(game.items_at(p(3)), &[(pipe, 1)]);
            } else {
                assert!(game.items_at(p(3)).is_empty());
            }
        }
        assert_eq!(save(&w), save(&resumed));
        restore(&mut start, &save(&w)).unwrap();
        assert_eq!(save(&start), save(&w));
        if armed {
            start.apply(Step(East));
            assert_ne!(used(&start), Some(snatch));
            assert_eq!(
                start.items_at(p(3)).iter().find(|it| it.0 == pipe),
                Some(&(pipe, 1))
            );
        }
    }
}

/// BN tests counter availability before the hit roll. Critical-only Toad
/// Slam is visible for inspection but an ordinary block forces Toad Smack.
#[test]
fn a_critical_counter_cannot_replace_the_normal_block_counter() {
    let slam = "tec_toad_critcounter";
    let smack = "tec_toad_counter";
    let mut w = current("style_toad");
    assert!(!w.technique_choices().any(|t| t.id == slam));
    w.enable_technique_checks().unwrap();
    let critical = w.character_techniques().find(|t| t.id == slam).unwrap();
    assert!(critical.permits_counter(true));
    assert!(!critical.permits_counter(false));
    assert!(w.technique_choices().any(|t| t.id == slam));
    assert!(!has(&w, slam));
    assert!(w.set_technique(Some(slam)).is_err());
    w.spawn_monster(p(3), "attacker").unwrap();
    let mut fresh = w.clone();
    w.apply(Wait);
    assert_eq!(w.last_counter().unwrap().id, smack);
    let state = save(&w);
    restore(&mut fresh, &state).unwrap();
    assert_eq!(save(&fresh), state);
    let mut forged = state.clone();
    forged["arts"]["last_counter"] = json!(slam);
    assert!(restore(&mut fresh, &forged).is_err());
    assert_eq!(save(&fresh), state);
    let mut report = state.clone();
    let counter = report["combat"]["report"]["attacks"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|a| a["technique"] == smack)
        .unwrap();
    counter["technique"] = json!(slam);
    assert!(restore(&mut fresh, &report).is_err());
    assert_eq!(save(&fresh), state);
}

/// Only an explicitly supplied debug style has these character checks.
/// Unsupported developer effects stay out of every selectable attack list.
#[test]
fn debug_requirements_do_not_unlock_debug_techniques() {
    let mut ordinary = current("style_toad");
    ordinary.enable_technique_checks().unwrap();
    assert!(!ordinary.known_styles().any(|s| s.id == "style_debug"));
    assert!(ordinary.set_martial_style(Some("style_debug")).is_err());
    let mut debug = current("style_debug");
    debug.enable_technique_checks().unwrap();
    assert_eq!(
        debug
            .character_techniques()
            .map(|t| t.id.as_str())
            .collect::<Vec<_>>(),
        ["tec_debug_slow", "tec_debug_arpen"]
    );
    assert_eq!(debug.technique_choices().count(), 0);
    assert!(debug.set_technique(Some("tec_debug_slow")).is_err());
    assert!(debug.set_technique(Some("tec_debug_arpen")).is_err());
}
