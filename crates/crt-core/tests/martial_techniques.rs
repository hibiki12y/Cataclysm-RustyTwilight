//! Exercise BN's real style and technique definitions through the combat clock.
use crt_core::{
    Action::{Step, ToggleInstance, Wait},
    Catalog,
    Direction::{East, West},
    HitResult, MapSpec, Outcome, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}
fn root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")
}
fn catalog() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(||{
        let mut rows=vec![
            json!({"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".","flags":["FLAT","TRANSPARENT"]}),
            json!({"type":"terrain","id":"t_wall","name":"wall","move_cost":0,"symbol":"#","flags":["WALL"]}),
            json!({"type":"MONSTER","id":"target","hp":1500,"speed":0,"vision_day":10,"vision_night":10,"aggression":100,"morale":100,"melee_skill":50,"melee_dice":3,"melee_dice_sides":1,"flags":["SEES"]}),
            json!({"type":"MONSTER","id":"attacker","copy-from":"target","speed":100}),
            json!({"type":"MONSTER","id":"punch","copy-from":"attacker","melee_dice":8}),
            json!({"type":"MONSTER","id":"delayed","copy-from":"attacker","speed":80}),
            json!({"type":"MONSTER","id":"acid","copy-from":"attacker","special_attacks":[["ACID",20]]}),
            json!({"type":"MONSTER","id":"grabber","copy-from":"attacker","special_attacks":[["GRAB",7]]}),
            json!({"type":"MONSTER","id":"shock","copy-from":"grabber","hp":1,"melee_dice_sides":0,
                  "melee_damage":[{"damage_type":"electric","amount":3}]}),
            json!({"type":"MONSTER","id":"unsteady","copy-from":"attacker","melee_skill":2}),
            json!({"type":"MONSTER","id":"agile","copy-from":"target","dodge":100}),
            json!({"type":"GENERIC","id":"baton","weapon_category":["BATONS"],"weight":"100 g","volume":"50 ml","attacks":[
             {"id":"BASH","damage":{"damage_type":"bash","amount":8}},
             {"id":"TIP","damage":{"damage_type":"stab","amount":25}}]}),
            json!({"type":"GENERIC","id":"steel_baton","copy-from":"baton","flags":["CONDUCTIVE"],"techniques":["WBLOCK_1"]}),
            json!({"type":"ARMOR","id":"jacket_leather","covers":["torso"],"material_thickness":3,"coverage":100,"encumbrance":5,"weight":"1 kg","volume":"1 L"}),
            json!({"type":"monster_attack","id":"slam","attack_type":"melee","min_mul":1,"body_parts":[["torso",1]],
                  "damage_max_instance":[{"damage_type":"bash","amount":10}]}),
            json!({"type":"GENERIC","id":"staff","weapon_category":["QUARTERSTAVES"],"bashing":10,"weight":"100 g","volume":"50 ml"}),
            json!({"type":"GENERIC","id":"hook","weapon_category":["HOOKED_POLES"],"bashing":10,"weight":"100 g","volume":"50 ml"}),
        ];
        for id in ["bite","scratch","smash","SMASH","ACID_BARF","LUNGE","TAZER","slam","BOOMER","GRAB_DRAG","RANGED_PULL"] {
            rows.push(json!({"type":"MONSTER","id":id,"copy-from":"attacker","special_attacks":[{"id":id,"move_cost":100}]}));
        }
        for file in ["martialarts.json","martialarts_fictional.json","techniques.json","bionics.json","body_parts.json","materials.json","items/armor/shields.json"]{
            let src=std::fs::read_to_string(root().join(file)).unwrap();
            rows.extend(serde_json::from_str::<Vec<Value>>(&src).unwrap());
        }
        Catalog::from_json(&serde_json::to_string(&rows).unwrap()).unwrap()
    })
}
fn world<'a>(data: &'a Catalog, style: &str, seed: u64, current: bool) -> World<'a> {
    let fighter = Survivor {
        strength: 20,
        dexterity: 20,
        melee: 10,
        ..Survivor::new(data)
    };
    world_with_fighter(data, style, seed, current, fighter)
}
fn world_with_fighter<'a>(
    data: &'a Catalog,
    style: &str,
    seed: u64,
    current: bool,
    fighter: Survivor,
) -> World<'a> {
    let spec: MapSpec = serde_json::from_value(
        json!({"rows":["#........"],"fill_ter":"t_floor","terrain":{"#":"t_wall"}}),
    )
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), p(2)).unwrap();
    w.set_survivor(fighter).unwrap();
    w.enable_injuries().unwrap();
    w.seed_combat(seed);
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_weapon_attacks().unwrap();
    w.enable_martial_arts(5, &[style]).unwrap();
    if current {
        w.enable_martial_techniques().unwrap();
    }
    w.set_martial_style(Some(style)).unwrap();
    w
}
fn game(style: &str) -> World<'static> {
    world(catalog(), style, 42, true)
}
fn save(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn restore(w: &mut World, s: &Value) -> anyhow::Result<()> {
    w.restore_snapshot(&serde_json::from_value(s.clone())?, |_| unreachable!())
}
fn has(w: &World, id: &str) -> bool {
    w.available_techniques().any(|t| t.id == id)
}
fn wield(w: &mut World, name: &str) -> u64 {
    let item = w.map().catalog().item_kind(name).unwrap();
    let id = w.give_starting_item(item).unwrap();
    assert_eq!(w.apply(ToggleInstance(id)), Outcome::Wielded(item));
    id
}
fn used<'a>(w: &'a World<'_>) -> Option<&'a str> {
    w.combat_report().unwrap().attacks[0].technique.as_deref()
}

/// An unmet move remains inspectable. The timed selection must sleep through
/// expiry, save and reload, then wake only when another step grants momentum.
#[test]
fn capoeira_requires_movement_and_a_live_momentum_stack() {
    let mut w = game("style_capoeira");
    let sweep = "tec_capoeira_sweepkick";
    assert!(!has(&w, sweep));
    assert!(w.technique_choices().any(|t| t.id == sweep));
    assert!(w.set_technique(Some(sweep)).is_err());
    assert_eq!(w.apply(Step(East)), Outcome::Moved);
    let base = w.attack_cost();
    w.set_technique(Some(sweep)).unwrap();
    assert_eq!(w.attack_cost(), base * 75 / 100);
    w.advance_time(299).unwrap();
    assert!(w.active_technique().is_some());
    let mut resumed = game("style_capoeira");
    restore(&mut resumed, &save(&w)).unwrap();
    for a in [&mut resumed, &mut w] {
        a.advance_time(1).unwrap();
        assert!(a.active_technique().is_none());
        assert_eq!(a.attack_cost(), base);
    }
    assert_eq!(save(&w), save(&resumed));
    let mut next = game("style_capoeira");
    restore(&mut next, &save(&w)).unwrap();
    assert_eq!(next.selected_technique().unwrap().id, sweep);
    next.apply(Step(West));
    assert_eq!(next.active_technique().unwrap().id, sweep);
    next.spawn_monster(p(3), "target").unwrap();
    let now = next.elapsed_moves();
    let expected = next.elapsed_cost(next.attack_cost());
    assert_eq!(next.apply(Step(East)), Outcome::Hit);
    assert_eq!(used(&next), Some(sweep));
    assert_eq!(next.elapsed_moves() - now, u64::from(expected));
    assert!(next.monsters()[0].down_until() > next.elapsed_moves());
    let valid = save(&next);
    let mut after = game("style_capoeira");
    after.spawn_monster(p(3), "target").unwrap();
    let mut forged = after.clone();
    restore(&mut after, &valid).unwrap();
    assert_eq!(save(&after), valid);
    let mut attack = valid.clone();
    attack["combat"]["report"]["attacks"][0]["technique"] = json!("tec_dragon_dodgecounter");
    assert!(restore(&mut forged, &attack).is_err());
}

/// A real pause grants Tai Chi's opening. Passing the same time without the
/// wait action does not. Lizard techniques depend on the current wall tile.
#[test]
fn only_a_pause_or_a_wall_unlocks_the_corresponding_stance() {
    let mut tai = game("style_tai_chi");
    tai.advance_time(100).unwrap();
    assert!(!has(&tai, "tec_taichi_palm"));
    tai.apply(Wait);
    assert!(has(&tai, "tec_taichi_palm") && has(&tai, "tec_taichi_precise"));
    let mut lizard = game("style_lizard");
    assert!(!has(&lizard, "tec_lizard_tail"));
    lizard.apply(Step(West));
    assert!(has(&lizard, "tec_lizard_wallcounter"));
    lizard.set_technique(Some("tec_lizard_tail")).unwrap();
    lizard.apply(Step(East));
    assert!(lizard.active_technique().is_none());
    assert!(!has(&lizard, "tec_lizard_wallcounter"));
}

/// The medieval hook is a scalar req_buffs value. A missed swing supplies
/// exactly one turn of opportunity. A successful hit unlocks Dragon counters.
#[test]
fn misses_and_hits_feed_different_combinations() {
    let mut w = game("style_medievalpole");
    wield(&mut w, "hook");
    assert!(!has(&w, "tec_medievalpole_hook"));
    w.spawn_monster(p(3), "agile").unwrap();
    assert_eq!(w.apply(Step(East)), Outcome::Missed);
    assert!(has(&w, "tec_medievalpole_hook"));
    w.advance_time(100).unwrap();
    assert!(!has(&w, "tec_medievalpole_hook"));
    let mut dragon = game("style_dragon");
    assert!(!has(&dragon, "tec_dragon_blockcounter"));
    dragon.spawn_monster(p(3), "target").unwrap();
    assert_eq!(dragon.apply(Step(East)), Outcome::Hit);
    assert!(has(&dragon, "tec_dragon_blockcounter") && has(&dragon, "tec_dragon_dodgecounter"));
}

/// Eskrima needs a suitable category and eight points of actual bash on the
/// chosen attack. Changing the named attack and damaging the copy suspend it.
#[test]
fn attack_profile_category_and_wear_gate_the_weapon() {
    let id = "tec_eskrima_puno";
    let mut staff = game("style_eskrima");
    wield(&mut staff, "staff");
    assert!(!has(&staff, id));
    let mut w = game("style_eskrima");
    let baton = wield(&mut w, "baton");
    w.set_weapon_attack(Some("BASH")).unwrap();
    w.set_technique(Some(id)).unwrap();
    w.set_weapon_attack(Some("TIP")).unwrap();
    assert!(w.active_technique().is_none());
    let mut resumed = game("style_eskrima");
    restore(&mut resumed, &save(&w)).unwrap();
    assert!(resumed.active_technique().is_none());
    resumed.set_weapon_attack(Some("BASH")).unwrap();
    assert_eq!(resumed.active_technique().unwrap().id, id);
    assert_eq!(resumed.damage_weapon(baton), Some(false));
    assert!(!has(&resumed, id));
}

/// Strike the same target once while standing and once after a critical
/// Pankration kick. A half-price knee is possible only during the stun.
#[test]
fn an_unstunned_opponent_does_not_discount_an_attack() {
    let mut w = game("style_pankration");
    w.spawn_monster(p(3), "target").unwrap();
    let base = w.attack_cost();
    w.set_technique(Some("tec_pankration_grabknee")).unwrap();
    let start = w.elapsed_moves();
    w.apply(Step(East));
    assert_eq!(used(&w), None);
    assert_eq!(w.elapsed_moves() - start, u64::from(w.elapsed_cost(base)));
    w.set_technique(Some("tec_pankration_kick")).unwrap();
    for _ in 0..40 {
        w.apply(Step(East));
        if w.monsters()[0].stunned_until() > w.elapsed_moves() {
            break;
        }
    }
    assert_eq!(used(&w), Some("tec_pankration_kick"));
    assert_eq!(
        w.combat_report().unwrap().attacks[0].result,
        HitResult::Critical
    );
    w.set_technique(Some("tec_pankration_grabknee")).unwrap();
    let mut other = game("style_pankration");
    other.spawn_monster(p(3), "target").unwrap();
    restore(&mut other, &save(&w)).unwrap();
    let before = w.elapsed_moves();
    for a in [&mut w, &mut other] {
        assert_eq!(a.apply(Step(East)), Outcome::Hit);
        assert_eq!(used(a), Some("tec_pankration_grabknee"));
        assert_eq!(
            a.elapsed_moves() - before,
            u64::from(a.elapsed_cost(base / 2))
        );
    }
    assert_eq!(save(&w), save(&other));
}

/// Biojutsu has no ordinary block level. With either type of installed
/// alloy plating the same incoming hit allows a real defensive counter.
#[test]
fn installed_plating_enables_a_limb_guard() {
    for (modules, expected) in [
        (&[][..], [false, false]),
        (&["bio_armor_arms"][..], [true, false]),
        (&["bio_armor_legs"][..], [false, true]),
    ] {
        let mut w = game("style_biojutsu");
        w.enable_bionics(modules, 0).unwrap();
        assert_eq!(w.martial_plating(), expected);
        w.spawn_monster(p(3), "attacker").unwrap();
        w.apply(Wait);
        assert_eq!(
            w.last_counter().map(|t| t.id.as_str()),
            (!modules.is_empty()).then_some("tec_biojutsu_counter")
        );
    }
}

/// A live CBM has no physical weapon instance. Switching between a blade and
/// a wire must change maneuvers and retain the chosen discipline on reload.
#[test]
fn the_real_bionic_weapon_selects_impale_or_wrap() {
    let mut data = Catalog::load_for_mission(&root()).unwrap();
    data.enable_implant_rules();
    let fresh = || {
        let mut w = world(&data, "style_biojutsu", 42, true);
        w.enable_surgery(
            &["bio_power_storage", "bio_blade", "bio_monowire"],
            5000,
            20,
        )
        .unwrap();
        w
    };
    let mut w = fresh();
    w.set_bionic("bio_blade", true).unwrap();
    assert!(has(&w, "tec_biojutsu_impale") && !has(&w, "tec_biojutsu_wrap"));
    w.set_technique(Some("tec_biojutsu_impale")).unwrap();
    w.set_bionic("bio_blade", false).unwrap();
    w.set_bionic("bio_monowire", true).unwrap();
    assert!(has(&w, "tec_biojutsu_wrap") && !has(&w, "tec_biojutsu_impale"));
    let mut restored = fresh();
    restore(&mut restored, &save(&w)).unwrap();
    assert!(restored.active_technique().is_none());
    assert_eq!(
        restored.selected_technique().unwrap().id,
        "tec_biojutsu_impale"
    );
    assert_eq!(save(&w), save(&restored));
}

/// Bind the new requirements hash only to the new campaign rules. Legacy
/// saves cannot acquire a conditional selection or an extended footprint.
#[test]
fn old_rules_keep_the_original_technique_list_and_hash() {
    let old = || world(catalog(), "style_capoeira", 42, false);
    let new = || game("style_capoeira");
    let mut w = old();
    w.apply(Step(East));
    assert!(!has(&w, "tec_capoeira_sweepkick"));
    let legacy = save(&w);
    assert!(legacy["arts"].get("requirements").is_none());
    restore(&mut old(), &legacy).unwrap();
    assert!(restore(&mut new(), &legacy).is_err());
    let mut current = save(&new());
    assert!(restore(&mut old(), &current).is_err());
    current["arts"]["requirements"] = json!(1);
    assert!(restore(&mut new(), &current).is_err());
}

/// Audit the original style references, including both scalar and list
/// prerequisites, without counting unsupported or unreferenced moves.
#[test]
fn original_technique_requirements_are_reachable_from_styles() {
    let d = catalog();
    let conditional: Vec<_> = d
        .techniques()
        .filter(|t| t.requirements.conditional())
        .collect();
    assert_eq!(conditional.len(), 34);
    assert_eq!(
        conditional
            .iter()
            .filter(|t| !t.requirements.req_buffs.is_empty())
            .count(),
        17
    );
    for t in &conditional {
        assert!(t.supported_with_requirements(), "{}", t.id);
        let style = d
            .martial_styles()
            .find(|s| s.techniques.contains(&t.id))
            .unwrap();
        for req in &t.requirements.req_buffs {
            assert!(style.buff_ids().any(|id| id == req), "{} {req}", t.id);
        }
    }
    assert_eq!(
        conditional.iter().filter(|t| !t.supported_in(true)).count(),
        33
    );
}

/// Compare matching combat rolls across real spin kicks. The cheaper move
/// applies only to a critical hit. An ordinary hit keeps the basic damage.
#[test]
fn a_failed_critical_condition_does_not_change_damage_or_time() {
    let mut observed = [false; 2];
    for seed in 0..32 {
        let mut w = world(catalog(), "style_capoeira", seed, true);
        w.apply(Step(West));
        w.spawn_monster(p(2), "target").unwrap();
        let mut plain = w.clone();
        let before = w.elapsed_moves();
        let normal = w.attack_cost();
        w.set_technique(Some("tec_capoeira_spinkick")).unwrap();
        let critical_time = w.elapsed_cost(normal * 75 / 100);
        assert_eq!(w.apply(Step(East)), plain.apply(Step(East)));
        let blow = &w.combat_report().unwrap().attacks[0];
        match blow.result {
            HitResult::Critical => {
                observed[0] = true;
                assert_eq!(used(&w), Some("tec_capoeira_spinkick"));
                assert_eq!(w.elapsed_moves() - before, u64::from(critical_time));
            }
            HitResult::Hit => {
                observed[1] = true;
                assert_eq!(used(&w), None);
                assert_eq!(w.elapsed_moves(), plain.elapsed_moves());
                assert_eq!(w.combat_report(), plain.combat_report());
            }
            _ => {}
        }
        if observed == [true, true] {
            break;
        }
    }
    assert_eq!(observed, [true, true]);
}

/// Plating never repairs a broken arm. A second arm is sufficient for the
/// guard until both are broken, even though the module remains installed.
#[test]
fn a_bionic_guard_still_needs_one_working_limb() {
    use crt_core::BodyPart::{ArmL, ArmR};
    for both in [false, true] {
        let mut w = game("style_biojutsu");
        w.enable_bionics(&["bio_armor_arms"], 0).unwrap();
        w.injure(ArmL, 200).unwrap();
        if both {
            w.injure(ArmR, 200).unwrap();
        }
        w.spawn_monster(p(3), "attacker").unwrap();
        w.apply(Wait);
        assert_eq!(w.last_counter().is_none(), both);
    }
}

/// Change only a technique prerequisite in an otherwise identical registry.
/// The old rules never used it and must still accept their existing snapshot.
#[test]
fn changing_a_prerequisite_invalidates_only_new_campaigns() {
    let make = |buff: &str| {
        Catalog::from_json(&json!([
        {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2},
        {"type":"terrain","id":"t_wall","name":"wall","symbol":"#","move_cost":0},
        {"type":"martial_art","id":"style_capoeira","techniques":["tec_capoeira_sweepkick"],
          "onmove_buffs":[{"id":"buff_capoeira_onmove","unarmed_allowed":true,"buff_duration":3}],
          "onmiss_buffs":[{"id":"buff_capoeira_onmiss","unarmed_allowed":true,"buff_duration":2}]},
        {"type":"technique","id":"tec_capoeira_sweepkick","unarmed_allowed":true,
          "down_dur":1,"req_buffs":[buff]}
    ]).to_string()).unwrap()
    };
    let a = make("buff_capoeira_onmove");
    let b = make("buff_capoeira_onmiss");
    for current in [false, true] {
        let original = world(&a, "style_capoeira", 42, current);
        let mut changed = world(&b, "style_capoeira", 42, current);
        let before = save(&changed);
        let loaded = restore(&mut changed, &save(&original));
        assert_eq!(loaded.is_err(), current);
        assert_eq!(before, save(&changed));
    }
}

#[path = "martial_techniques/selection.rs"]
mod selection;

#[path = "martial_techniques/conditions.rs"]
mod conditions;
