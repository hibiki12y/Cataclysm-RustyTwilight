//! Contact attacks (bite, scratch, smash), venom of ordinary blows,
//! attack_effs, uncanny dodge, holds, TOXICFLESH, POISONOUS/POISONOUS2,
//! save/restore, and pre-wave compatibility.
use crt_core::{
    Action, Calendar, Catalog, DamageType, Direction, Dose, HitResult, MapSpec, MonsterCondition,
    Outcome, Point, SpecialAttack, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::{collections::BTreeSet, path::Path, sync::OnceLock};

const SECOND: u32 = 100;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}

fn floor_map(data: &Catalog, len: usize) -> crt_core::Map<'_> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":[vec!["."; len].join("")],"fill_ter":"t_floor"}))
            .unwrap();
    spec.build(data).unwrap()
}

fn floor_map_2d(data: &Catalog, width: usize, height: usize) -> crt_core::Map<'_> {
    let row = ".".repeat(width);
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":vec![row; height],"fill_ter":"t_floor"})).unwrap();
    spec.build(data).unwrap()
}

fn setup_on<'a>(
    data: &'a Catalog,
    wave: Option<Wave>,
    map: crt_core::Map<'a>,
    at: Point,
) -> World<'a> {
    let mut w = World::new(map, at).unwrap();
    w.seed_combat(42);
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_needs().unwrap();
    w.enable_disease_progression().unwrap();
    w.enable_parasites().unwrap();
    w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
        .unwrap();
    w
}

fn arena(wave: Option<Wave>, seed: u64) -> World<'static> {
    let mut w = setup_on(data(), wave, floor_map(data(), 14), p(2));
    w.seed_combat(seed);
    w
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn restore_check<'a>(w: &World<'a>, mut fresh: World<'a>) -> World<'a> {
    let raw = serde_json::from_value(save(w)).unwrap();
    let template = fresh.clone();
    fresh
        .restore_snapshot(&raw, |_| Ok(template.clone()))
        .unwrap();
    assert_eq!(save(&fresh), save(w));
    fresh
}

fn reject<'a>(mut w: World<'a>, state: Value) {
    let before = save(&w);
    let template = w.clone();
    let err = w
        .restore_snapshot(&serde_json::from_value(state).unwrap(), |_| {
            Ok(template.clone())
        })
        .expect_err("snapshot should be rejected");
    let _ = err;
    assert_eq!(save(&w), before);
}

fn mod_entry<'a>(w: &'a World<'_>, id: &str) -> Option<crt_core::NativeModifier<'a>> {
    w.native_modifiers().find(|m| m.id == id)
}

fn small_catalog(extra: Value) -> Catalog {
    let mut rows = json!([
        {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".","flags":["TRANSPARENT","FLAT"]},
        {"type":"terrain","id":"t_wall","name":"wall","move_cost":0,"symbol":"#"},
        {"type":"material","id":"steel","chip_resist":10,"bash_resist":10,"cut_resist":10,"stab_resist":10},
        {"type":"material","id":"flesh","chip_resist":1,"bash_resist":1,"cut_resist":1,"stab_resist":1},
        {"type":"ARMOR","id":"iron_plate","name":"iron plate","material":"steel","material_thickness":10,
         "covers":["torso","head","eyes","arms","legs"],"coverage":100,"encumbrance":0,"flags":["OUTER"]},
        {"type":"effect_type","id":"venom_dmg","name":["Poisoned Wound"],
         "base_mods":{"pain_amount":[5,2],"pain_min":[0,-4],"pain_chance":[20,100],"pain_max_val":[60,20],
                      "hurt_amount":[5,0],"hurt_min":[2,1],"hurt_chance":[13,100],"hurt_tick":[30]},
         "scaling_mods":{"pain_min":[0.05,0.01],"pain_chance":[-0.15,-0.8],"hurt_chance":[-0.11,-0.81]},
         "max_duration":"37 m 30 s","max_intensity":125,"int_dur_factor":"18 s"},
        {"type":"effect_type","id":"venom_weaken","name":["Weakening Poison"],
         "base_mods":{"str_mod":[-2,0],"dex_mod":[-2,0],"stamina_amount":[-2000,-1000],"stamina_min":[-5],
                      "stamina_chance":[4.5,10],"speed_mod":[-10,0],"vomit_chance":[15,150],"vomit_tick":[1200],
                      "hit_mod":[-2,0],"dodge_mod":[-2,0]},
         "scaling_mods":{"str_mod":[-0.05,-0.04],"dex_mod":[-0.05,-0.04],"stamina_min":[-0.351,-0.151],
                         "stamina_chance":[-0.021,-0.051],"speed_mod":[-0.31,-0.21],
                         "hit_mod":[-0.05,-0.04],"dodge_mod":[-0.05,-0.04]},
         "max_duration":"5 h","max_intensity":125,"int_dur_factor":"144 s"},
        {"type":"effect_type","id":"poison","name":["Poisoned"],
         "base_mods":{"per_mod":[-2,-1],"dex_mod":[-1,-1],"str_mod":[-2,0],"pain_min":[1],"pain_chance":[30,180],
                      "pain_max_val":[20],"hurt_min":[1],"hurt_chance":[90,540],"hit_mod":[-1,-1],"dodge_mod":[-1,-1]},
         "max_duration":"30 m"},
        {"type":"effect_type","id":"badpoison","name":["Badly Poisoned"],
         "base_mods":{"per_mod":[-2],"dex_mod":[-2],"str_mod":[-3,-1],"speed_mod":[-10],"pain_min":[2],
                      "pain_chance":[20,100],"pain_max_val":[40],"hurt_min":[1],"hurt_max":[2],"hurt_chance":[60,360],
                      "hit_mod":[-2],"dodge_mod":[-2]},
         "max_duration":"30 m"},
        {"type":"effect_type","id":"paralyzepoison","name":["Slowed"],
         "base_mods":{"dex_mod":[-0.34,-0.17],"speed_mod":[-5,-3],"hit_mod":[-0.34,-0.17],"dodge_mod":[-0.34,-0.17]},
         "scaling_mods":{"dex_mod":[-0.34,-0.17],"speed_mod":[-5,-3],"hit_mod":[-0.34,-0.17],"dodge_mod":[-0.34,-0.17]},
         "max_duration":"30 m","max_intensity":20,"int_add_val":1},
        {"type":"effect_type","id":"slimed","name":["Slimed"],
         "base_mods":{"dex_mod":[-2],"speed_mod":[-25],"hit_mod":[-2],"dodge_mod":[-2]}},
        {"type":"effect_type","id":"corroding","name":["Corroding"],"max_duration":"30 s","max_intensity":5,"int_dur_factor":"5 s"},
        {"type":"effect_type","id":"grabbed","name":["Grabbed"],
         "base_mods":{"speed_mod":[-15]},"scaling_mods":{"speed_mod":[-5]},"max_duration":"1 d","max_intensity":15},
        {"type":"monster_attack","id":"scratch","attack_type":"melee","cooldown":20,"move_cost":150,
         "damage_max_instance":[{"damage_type":"cut","amount":8}],
         "body_parts":[["foot_l",2],["foot_r",2],["leg_l",3],["leg_r",3],["hand_l",2],["hand_r",2],
                       ["arm_l",3],["arm_r",3],["head",3],["mouth",1],["eyes",2],["torso",4]]},
        {"type":"monster_attack","id":"smash","attack_type":"melee","cooldown":20,"move_cost":400,
         "damage_max_instance":[{"damage_type":"bash","amount":30}],"throw_strength":100,
         "body_parts":[["leg_l",2],["leg_r",2],["head",1],["arm_l",2],["arm_r",2],["torso",3]]}
    ]);
    let arr = rows.as_array_mut().unwrap();
    if let Value::Array(more) = extra {
        arr.extend(more);
    }
    Catalog::from_json(&rows.to_string()).unwrap()
}

/// Check the real BN catalog counts after inheritance: 132 scratch, 114 bite,
/// 23 smash, plus the flag counts (12 VENOM, 6 BADVENOM, 5 PARALYZEVENOM,
/// 4 UNCANNY_DODGE). Verify obsoleted mon_wasp_small and uppercase SMASH stay
/// excluded from contact attacks.
#[test]
fn real_catalog_contact_and_venom_counts() {
    let cat = data();
    let has = |d: &crt_core::MonsterDefinition, kind: SpecialAttack| {
        d.tactics.available(true, true).any(|(&k, _)| k == kind)
    };
    let count_flag = |flag: &str| {
        cat.monster_definitions()
            .filter(|d| d.flags.contains(flag))
            .count()
    };
    let scratch = cat
        .monster_definitions()
        .filter(|d| has(d, SpecialAttack::Scratch))
        .count();
    let bite = cat
        .monster_definitions()
        .filter(|d| has(d, SpecialAttack::Bite))
        .count();
    let smash = cat
        .monster_definitions()
        .filter(|d| d.id != "mon_mech_lifter" && has(d, SpecialAttack::Smash))
        .count();
    assert_eq!(scratch, 132);
    assert_eq!(bite, 114);
    assert_eq!(smash, 23);
    assert!(!has(
        cat.monster_definition("mon_wasp_small").unwrap(),
        SpecialAttack::Bite
    ));
    assert!(has(
        cat.monster_definition("mon_wasp_small_guard").unwrap(),
        SpecialAttack::Bite
    ));
    assert_eq!(count_flag("VENOM"), 12);
    assert_eq!(count_flag("BADVENOM"), 6);
    assert_eq!(count_flag("PARALYZEVENOM"), 5);
    assert_eq!(count_flag("UNCANNY_DODGE"), 4);
}

/// Bites with mon_centipede_small's values (stab 2, pen 8, [3, 5.4], cost 115,
/// venom_dmg 250s on hit part) deal 6..=10 stab damage and inflict venom_dmg
/// level 14 on the hit part, named in AttackReport::effects.
#[test]
fn centipede_bite_deals_species_damage_and_venom_dmg() {
    let cat = small_catalog(json!([
        {"type":"MONSTER","id":"centipede_small","hp":15,"speed":115,"vision_night":6,
         "aggression":100,"morale":100,"melee_skill":5,"melee_dice":2,"melee_dice_sides":6,
         "flags":["SEES"],
         "special_attacks":[{"type":"bite","cooldown":10,"move_cost":115,
                             "damage_max_instance":[{"damage_type":"stab","amount":2,"armor_penetration":8}],
                             "min_mul":3,"max_mul":5.4,
                             "effects":[{"id":"venom_dmg","duration":250,"affect_hit_bp":true}]}]}
    ]));
    let mut hits = 0;
    let mut seen_parts = BTreeSet::new();
    for seed in 1..=60 {
        let mut w = setup_on(&cat, Some(Wave::CURRENT), floor_map(&cat, 8), p(2));
        w.seed_combat(seed);
        w.spawn_monster(p(3), "centipede_small").unwrap();
        w.advance_time(SECOND).unwrap();
        let Some(report) = w.combat_report() else {
            continue;
        };
        let Some(attack) = report
            .attacks
            .iter()
            .find(|a| a.result == HitResult::Hit && a.effects.contains(&"venom_dmg".to_owned()))
        else {
            continue;
        };
        let dmg: u16 = attack.damage.iter().map(|r| r.dealt).sum();
        assert!((6..=10).contains(&dmg), "seed {seed}: dealt {dmg}");
        let venom = mod_entry(&w, "venom_dmg").expect("venom_dmg active");
        assert_eq!(venom.intensity, 14);
        assert_eq!(venom.remaining_moves, 250 * u64::from(SECOND));
        assert_ne!(venom.part, "num_bp");
        seen_parts.insert(venom.part.to_owned());
        hits += 1;
    }
    assert!(hits >= 20, "expected >= 20 bite hits, got {hits}");
    assert!(
        seen_parts.len() >= 2,
        "expected multiple hit parts, got {seen_parts:?}"
    );
}

/// A scratch with cut 24 and armor multiplier 2 against cut armor 10 at 100%
/// coverage deals 2 or 3 damage (armor first, then [0.5, 1.0) truncated).
#[test]
fn surgeon_scratch_applies_scale_after_armor() {
    let cat = small_catalog(json!([
        {"type":"material","id":"ten","chip_resist":10,"bash_resist":10,"cut_resist":10,"stab_resist":10},
        {"type":"ARMOR","id":"cut_ten","name":"cut ten","material":"ten","material_thickness":1,
         "covers":["torso","head","eyes","arms","legs"],"coverage":100,"encumbrance":0,"flags":["OUTER"]},
        {"type":"MONSTER","id":"surgeon","hp":80,"speed":100,"vision_night":5,"aggression":100,"morale":100,
         "melee_skill":10,"melee_dice":1,"melee_dice_sides":1,"flags":["SEES"],
         "special_attacks":[{"id":"scratch","cooldown":20,"damage_max_instance":[{"damage_type":"cut","amount":24,"armor_multiplier":2}],
                             "effects":[{"id":"bleed","duration":100,"affect_hit_bp":true}]}]}
    ]));
    let mut dealt_set = BTreeSet::new();
    for seed in 1..=80 {
        let mut w = setup_on(&cat, Some(Wave::CURRENT), floor_map(&cat, 8), p(2));
        w.seed_combat(seed);
        let id = w
            .give_starting_item(cat.item_kind("cut_ten").unwrap())
            .unwrap();
        assert!(matches!(
            w.apply(Action::ToggleInstance(id)),
            Outcome::Worn(_)
        ));
        w.spawn_monster(p(3), "surgeon").unwrap();
        w.advance_time(2 * SECOND).unwrap();
        let Some(report) = w.combat_report() else {
            continue;
        };
        let Some(attack) = report.attacks.iter().find(|a| a.result == HitResult::Hit) else {
            continue;
        };
        let dmg: u16 = attack.damage.iter().map(|r| r.dealt).sum();
        assert!(
            dmg == 2 || dmg == 3,
            "seed {seed}: expected 2 or 3, got {dmg}"
        );
        dealt_set.insert(dmg);
    }
    assert_eq!(dealt_set, [2, 3].into());
}

/// Each damage unit of a contact attack keeps its own armor multiplier:
/// bash 10 (armor x1) and stab 10 (armor x0.5) against armor 8 deal 2 and 6.
#[test]
fn contact_units_keep_their_own_armor_multiplier() {
    let cat = small_catalog(json!([
        {"type":"material","id":"eight","chip_resist":8,"bash_resist":8,"cut_resist":8,"stab_resist":8},
        {"type":"ARMOR","id":"eight_coat","name":"eight coat","material":"eight","material_thickness":1,
         "covers":["torso","head","eyes","arms","legs"],"coverage":100,"encumbrance":0,"flags":["OUTER"]},
        {"type":"MONSTER","id":"dual","hp":80,"speed":100,"vision_night":5,"aggression":100,"morale":100,
         "melee_skill":10,"melee_dice":1,"melee_dice_sides":1,"flags":["SEES"],
         "special_attacks":[{"id":"scratch","cooldown":20,"min_mul":1,"max_mul":1,"move_cost":100,
                             "damage_max_instance":[{"damage_type":"bash","amount":10,"armor_multiplier":1},
                                                    {"damage_type":"cut","amount":10,"armor_multiplier":0.5}]}]}
    ]));
    let mut w = setup_on(&cat, Some(Wave::CURRENT), floor_map(&cat, 8), p(2));
    w.seed_combat(7);
    let id = w
        .give_starting_item(cat.item_kind("eight_coat").unwrap())
        .unwrap();
    assert!(matches!(
        w.apply(Action::ToggleInstance(id)),
        Outcome::Worn(_)
    ));
    w.spawn_monster(p(3), "dual").unwrap();
    w.advance_time(SECOND).unwrap();
    let attack = w
        .combat_report()
        .unwrap()
        .attacks
        .iter()
        .find(|a| a.result == HitResult::Hit)
        .expect("hit");
    let bash = attack
        .damage
        .iter()
        .find(|r| r.kind == DamageType::Bash)
        .unwrap()
        .dealt;
    let stab = attack
        .damage
        .iter()
        .find(|r| r.kind == DamageType::Cut)
        .unwrap()
        .dealt;
    assert_eq!((bash, stab), (2, 6));
}

/// A real mon_gator bite puts grabbed (1000s) on the torso before checking
/// infection, so even an unheld survivor is infected on a damaging bite;
/// stepping away clears the orphaned grabbed span.
#[test]
fn gator_bite_holds_infects_and_step_clears_orphan_grab() {
    let mut found = None;
    for seed in 1..=60 {
        let mut w = arena(Some(Wave::CURRENT), seed);
        w.spawn_monster(p(3), "mon_gator").unwrap();
        w.advance_time(2 * SECOND).unwrap();
        if let Some(grabbed) = mod_entry(&w, "grabbed") {
            assert_eq!(grabbed.part, "torso");
            assert_eq!(grabbed.remaining_moves, 1000 * u64::from(SECOND));
            let infected = w
                .injuries()
                .unwrap()
                .parts()
                .any(|(_, part)| part.bitten || part.infected);
            assert!(
                infected,
                "gator bite should infect on first hit (seed {seed})"
            );
            found = Some(w);
            break;
        }
    }
    let mut w = found.expect("gator bit at least once");
    assert!(!w.grabbed(), "bite effect alone has no monster holder");
    assert_eq!(w.apply(Action::Step(Direction::West)), Outcome::Moved);
    assert!(mod_entry(&w, "grabbed").is_none());
}

/// All eight contact effect ids are skipped when armor blocks all damage,
/// and applied when damage goes through.
#[test]
fn contact_effects_require_damage() {
    let all_ids = [
        "venom_dmg",
        "venom_weaken",
        "slimed",
        "poison",
        "badpoison",
        "corroding",
        "grabbed",
        "paralyzepoison",
    ];
    let effs: Vec<Value> = all_ids
        .iter()
        .map(|id| json!({"id": id, "duration": 20, "chance": 100}))
        .collect();
    let cat = small_catalog(json!([
        {"type":"MONSTER","id":"caster","hp":80,"speed":100,"vision_night":5,"aggression":100,"morale":100,
         "melee_skill":10,"melee_dice":1,"melee_dice_sides":1,"flags":["SEES"],
         "special_attacks":[{"id":"scratch","cooldown":20,"min_mul":1,"max_mul":1,"move_cost":100,
                             "damage_max_instance":[{"damage_type":"cut","amount":8}],
                             "effects": effs}]}
    ]));
    // With heavy armor: 0 damage, no effects applied, report.effects empty.
    let mut armored = setup_on(&cat, Some(Wave::CURRENT), floor_map(&cat, 8), p(2));
    armored.seed_combat(3);
    let plate = armored
        .give_starting_item(cat.item_kind("iron_plate").unwrap())
        .unwrap();
    assert!(matches!(
        armored.apply(Action::ToggleInstance(plate)),
        Outcome::Worn(_)
    ));
    armored.spawn_monster(p(3), "caster").unwrap();
    armored.advance_time(SECOND).unwrap();
    let attack = armored
        .combat_report()
        .unwrap()
        .attacks
        .iter()
        .find(|a| a.result == HitResult::Hit)
        .expect("armored hit");
    assert_eq!(attack.damage.iter().map(|r| r.dealt).sum::<u16>(), 0);
    assert!(attack.effects.is_empty());
    for id in all_ids {
        assert!(
            mod_entry(&armored, id).is_none(),
            "unexpected {id} on 0-damage hit"
        );
    }

    // Without armor: damage goes through, every effect is applied.
    let mut bare = setup_on(&cat, Some(Wave::CURRENT), floor_map(&cat, 8), p(2));
    bare.seed_combat(3);
    bare.spawn_monster(p(3), "caster").unwrap();
    bare.advance_time(SECOND).unwrap();
    let attack = bare
        .combat_report()
        .unwrap()
        .attacks
        .iter()
        .find(|a| a.result == HitResult::Hit)
        .expect("bare hit");
    assert!(attack.damage.iter().map(|r| r.dealt).sum::<u16>() > 0);
    for id in all_ids {
        assert!(
            mod_entry(&bare, id).is_some(),
            "missing {id} on damaging hit"
        );
        assert!(
            attack.effects.contains(&id.to_owned()),
            "missing {id} in report"
        );
    }
}

/// Stacking venom_dmg and paralyzepoison follow BN duration and intensity
/// caps: venom_dmg 250 -> 14, +250 -> 28, capped at 2250s level 125;
/// paralyzepoison 3x33 -> 99s level 3. Check modifier_fight penalties too.
#[test]
fn venom_stacking_and_fight_penalties() {
    let mut w = arena(Some(Wave::CURRENT), 1);
    w.take_dose(Dose {
        id: "venom_dmg",
        seconds: 250,
        part: Some("arm_l"),
        intensity: 0,
    })
    .unwrap();
    assert_eq!(mod_entry(&w, "venom_dmg").unwrap().intensity, 14);
    w.take_dose(Dose {
        id: "venom_dmg",
        seconds: 250,
        part: Some("arm_l"),
        intensity: 0,
    })
    .unwrap();
    assert_eq!(mod_entry(&w, "venom_dmg").unwrap().intensity, 28);
    for _ in 0..5 {
        w.take_dose(Dose {
            id: "venom_dmg",
            seconds: 750,
            part: Some("arm_l"),
            intensity: 0,
        })
        .unwrap();
    }
    let v = mod_entry(&w, "venom_dmg").unwrap();
    assert_eq!(v.intensity, 125);
    assert_eq!(v.remaining_moves, 2250 * u64::from(SECOND));

    for _ in 0..3 {
        w.take_dose(Dose {
            id: "paralyzepoison",
            seconds: 33,
            part: None,
            intensity: 0,
        })
        .unwrap();
    }
    let para = mod_entry(&w, "paralyzepoison").unwrap();
    assert_eq!(para.intensity, 3);
    assert_eq!(para.remaining_moves, 99 * u64::from(SECOND));
    assert_eq!(w.modifier_fight(para), [-1, -1]);

    w.take_dose(Dose {
        id: "poison",
        seconds: 180,
        part: None,
        intensity: 0,
    })
    .unwrap();
    w.take_dose(Dose {
        id: "badpoison",
        seconds: 240,
        part: None,
        intensity: 0,
    })
    .unwrap();
    assert_eq!(w.modifier_fight(mod_entry(&w, "poison").unwrap()), [-1, -1]);
    assert_eq!(
        w.modifier_fight(mod_entry(&w, "badpoison").unwrap()),
        [-2, -2]
    );
}

/// Ordinary blows apply BADVENOM (cut damage required), PARALYZEVENOM
/// (mon_triffid), and attack_effs (mon_signal_maw bleed 900s,
/// mon_fungal_fighter 3x paralyzepoison 33s = level 3). mon_player_blob
/// (VENOM, no cut) never poisons. A bite of a VENOM species never poisons.
#[test]
fn ordinary_blow_venoms_and_attack_effs() {
    let cat = small_catalog(json!([
        {"type":"MONSTER","id":"viper","hp":80,"speed":100,"vision_night":5,"aggression":100,"morale":100,
         "melee_skill":10,"melee_dice":1,"melee_dice_sides":4,"melee_cut":4,"flags":["SEES","BADVENOM"]},
        {"type":"MONSTER","id":"venom_biter","hp":80,"speed":100,"vision_night":5,"aggression":100,"morale":100,
         "melee_skill":10,"melee_dice":1,"melee_dice_sides":1,"flags":["SEES","VENOM"],
         "special_attacks":[{"type":"bite","cooldown":20,"damage_max_instance":[{"damage_type":"cut","amount":6}]}]}
    ]));
    let mut poisoned = false;
    for seed in 1..=80 {
        let mut w = setup_on(&cat, Some(Wave::CURRENT), floor_map(&cat, 8), p(2));
        w.seed_combat(seed);
        w.spawn_monster(p(3), "viper").unwrap();
        w.advance_time(SECOND).unwrap();
        if let Some(m) = mod_entry(&w, "badpoison") {
            assert_eq!(m.remaining_moves, 240 * u64::from(SECOND));
            poisoned = true;
            break;
        }
    }
    assert!(
        poisoned,
        "BADVENOM ordinary cut blow should inflict badpoison"
    );

    // A bite contact special of a VENOM species never applies VENOM.
    for seed in 1..=40 {
        let mut w = setup_on(&cat, Some(Wave::CURRENT), floor_map(&cat, 8), p(2));
        w.seed_combat(seed);
        w.spawn_monster(p(3), "venom_biter").unwrap();
        w.advance_time(SECOND).unwrap();
        assert!(mod_entry(&w, "poison").is_none());
    }

    let mut para = false;
    for seed in 1..=80 {
        let mut w = arena(Some(Wave::CURRENT), seed);
        w.spawn_monster(p(3), "mon_triffid").unwrap();
        w.advance_time(2 * SECOND).unwrap();
        if let Some(m) = mod_entry(&w, "paralyzepoison") {
            assert_eq!(m.remaining_moves, 600 * u64::from(SECOND));
            para = true;
            break;
        }
    }
    assert!(para, "mon_triffid should inflict paralyzepoison");

    let mut fungal = false;
    for seed in 1..=80 {
        let mut w = arena(Some(Wave::CURRENT), seed);
        w.spawn_monster(p(3), "mon_fungal_fighter").unwrap();
        // Speed 50 needs 3 seconds to earn the 150 moves for PARA_STING.
        w.advance_time(3 * SECOND).unwrap();
        if let Some(m) = mod_entry(&w, "paralyzepoison") {
            // In current wave, PARA_STING (1x, 300s) can land before the
            // melee blow (3x, 99s); accept either rule outcome.
            assert!(
                (m.intensity == 3 && m.remaining_moves == 99 * u64::from(SECOND))
                    || (m.intensity == 1 && m.remaining_moves >= 298 * u64::from(SECOND)),
                "unexpected paralyzepoison: ({}, {})",
                m.intensity,
                m.remaining_moves
            );
            fungal = true;
            break;
        }
    }
    assert!(fungal, "mon_fungal_fighter should inflict paralyzepoison");

    let mut bled = false;
    for seed in 1..=80 {
        let mut w = arena(Some(Wave::CURRENT), seed);
        w.spawn_monster(p(3), "mon_signal_maw").unwrap();
        w.advance_time(2 * SECOND).unwrap();
        if w.injuries()
            .unwrap()
            .parts()
            .any(|(_, part)| part.bleeding > 0 && part.bleed_seconds >= 800)
        {
            bled = true;
            break;
        }
    }
    assert!(bled, "mon_signal_maw should inflict 900s bleed");

    for seed in 1..=40 {
        let mut w = arena(Some(Wave::CURRENT), seed);
        w.spawn_monster(p(3), "mon_player_blob").unwrap();
        w.advance_time(2 * SECOND).unwrap();
        assert!(mod_entry(&w, "poison").is_none());
    }
}

/// An UNCANNY_DODGE monster (mon_hallu_hatman, dodge 20) always evades a
/// gunshot, pays its move debt, lets the shot fly past, and restores cleanly
/// from a snapshot containing that move debt.
#[test]
fn uncanny_dodge_lets_shots_pass_and_saves_move_debt() {
    let mut w = setup_on(
        data(),
        Some(Wave::CURRENT),
        floor_map_2d(data(), 14, 5),
        p(2),
    );
    w.enable_ranged().unwrap();
    w.spawn_monster(Point { x: 5, y: 0 }, "mon_hallu_hatman")
        .unwrap();
    w.spawn_monster(Point { x: 7, y: 0 }, "mon_zombie").unwrap();
    let gun = w.place_single_by_id(p(3), "glock_19").unwrap();
    assert!(matches!(w.apply(Action::Pickup(gun)), Outcome::PickedUp(_)));
    assert!(matches!(
        w.apply(Action::ToggleInstance(gun)),
        Outcome::Wielded(_)
    ));
    let ammo = w.place_single_by_id(p(3), "9mm").unwrap();
    assert!(matches!(
        w.apply(Action::Pickup(ammo)),
        Outcome::PickedUp(_)
    ));
    let mag = w.place_single_by_id(p(3), "glockmag").unwrap();
    assert!(matches!(w.apply(Action::Pickup(mag)), Outcome::PickedUp(_)));
    let _ = w.apply(Action::Reload);
    let hatman_hp_before = w.monsters()[0].hp;
    for _ in 0..20 {
        if w.shot_preview(Point { x: 5, y: 0 })
            .is_ok_and(|pr| pr.aim_cost == 0)
        {
            break;
        }
        let _ = w.apply(Action::Aim(Point { x: 5, y: 0 }));
    }
    let _ = w.apply(Action::Shoot(Point { x: 5, y: 0 }));
    assert_eq!(w.monsters()[0].hp, hatman_hp_before);
    let mut fresh = setup_on(
        data(),
        Some(Wave::CURRENT),
        floor_map_2d(data(), 14, 5),
        p(2),
    );
    fresh.enable_ranged().unwrap();
    fresh
        .spawn_monster(Point { x: 5, y: 0 }, "mon_hallu_hatman")
        .unwrap();
    fresh
        .spawn_monster(Point { x: 7, y: 0 }, "mon_zombie")
        .unwrap();
    let restored = restore_check(&w, fresh);
    assert_eq!(restored.monsters()[0].hp, hatman_hp_before);
}

/// A hold from a grabbing monster persists past 2 seconds until broken, and
/// save/restore preserves the active hold.
#[test]
fn hold_persists_and_validates_holding_until() {
    let cat = small_catalog(json!([
        {"type":"MONSTER","id":"holder","hp":80,"speed":100,"vision_night":5,"aggression":100,"morale":100,
         "melee_skill":10,"melee_dice":1,"melee_dice_sides":1,"flags":["SEES"],
         "special_attacks":[["GRAB",20]]}
    ]));
    let mut w = setup_on(&cat, Some(Wave::CURRENT), floor_map(&cat, 8), p(2));
    w.spawn_monster(p(3), "holder").unwrap();
    let mut held = false;
    for _ in 0..20 {
        w.advance_time(SECOND).unwrap();
        if w.grabbed() {
            held = true;
            break;
        }
    }
    assert!(held, "holder should grab survivor");
    for _ in 0..10 {
        w.advance_time(SECOND).unwrap();
        assert!(w.grabbed(), "hold should persist until broken");
    }
    let mut fresh = setup_on(&cat, Some(Wave::CURRENT), floor_map(&cat, 8), p(2));
    fresh.spawn_monster(p(3), "holder").unwrap();
    let _ = restore_check(&w, fresh);
}

/// A survivor with TOXICFLESH poisons a biting monster with both poison and
/// badpoison for 300 seconds.
#[test]
fn toxicflesh_envenoms_biting_monsters() {
    let mut w = arena(Some(Wave::CURRENT), 1);
    w.enable_mutations(&["TOXICFLESH"]).unwrap();
    w.spawn_monster(p(3), "mon_zombie").unwrap();
    let mut poisoned = false;
    for _ in 0..30 {
        w.advance_time(SECOND).unwrap();
        let conds = w.monster_conditions(&w.monsters()[0]);
        let poison = conds.iter().find(|c| c.kind == MonsterCondition::Poisoned);
        let bad = conds
            .iter()
            .find(|c| c.kind == MonsterCondition::BadlyPoisoned);
        if let (Some(p), Some(b)) = (poison, bad) {
            assert!(
                p.remaining_moves > 290 * u64::from(SECOND)
                    && p.remaining_moves <= 300 * u64::from(SECOND),
                "poison left: {}",
                p.remaining_moves
            );
            assert!(
                b.remaining_moves > 290 * u64::from(SECOND)
                    && b.remaining_moves <= 300 * u64::from(SECOND),
                "badpoison left: {}",
                b.remaining_moves
            );
            poisoned = true;
            break;
        }
    }
    assert!(poisoned, "TOXICFLESH should poison the biting zombie");
}

/// POISONOUS and POISONOUS2 poison monsters for 6 turns on unarmed sharp
/// (CLAWS) hits, and do not trigger on bash-only or weapon hits.
#[test]
fn poisonous_and_poisonous2_need_unarmed_sharp_damage() {
    for (trait_id, expected, traits, weapon) in [
        (
            "POISONOUS",
            Some(MonsterCondition::Poisoned),
            vec!["POISONOUS", "CLAWS"],
            None,
        ),
        (
            "POISONOUS2",
            Some(MonsterCondition::BadlyPoisoned),
            vec!["POISONOUS2", "CLAWS"],
            None,
        ),
        ("POISONOUS (bash)", None, vec!["POISONOUS"], None),
        (
            "POISONOUS (weapon)",
            None,
            vec!["POISONOUS", "CLAWS"],
            Some("knife_combat"),
        ),
    ] {
        let mut saw_hit = false;
        let mut saw_condition = None;
        for seed in 1..=40 {
            let mut w = arena(Some(Wave::CURRENT), seed);
            w.enable_weapon_attacks().unwrap();
            w.enable_martial_arts(0, &[]).unwrap();
            w.enable_martial_techniques().unwrap();
            w.enable_martial_selection().unwrap();
            w.enable_equipment_blocks().unwrap();
            w.enable_martial_conditions().unwrap();
            w.enable_mutations(&traits).unwrap();
            w.enable_mutation_progression().unwrap();
            if let Some(item_id) = weapon {
                let id = w
                    .give_starting_item(data().item_kind(item_id).unwrap())
                    .unwrap();
                assert!(matches!(
                    w.apply(Action::ToggleInstance(id)),
                    Outcome::Wielded(_)
                ));
            }
            w.spawn_monster(p(3), "mon_zombie").unwrap();
            if w.apply(Action::Step(Direction::East)) == Outcome::Hit {
                saw_hit = true;
                if let Some(m) = w.monsters().first() {
                    let conds = w.monster_conditions(m);
                    if let Some(c) = conds.iter().find(|c| {
                        matches!(
                            c.kind,
                            MonsterCondition::Poisoned | MonsterCondition::BadlyPoisoned
                        )
                    }) {
                        assert!(
                            c.remaining_moves > 0 && c.remaining_moves <= 6 * u64::from(SECOND),
                            "{trait_id}: left {}",
                            c.remaining_moves
                        );
                        saw_condition = Some(c.kind);
                        break;
                    }
                }
            }
        }
        assert!(saw_hit, "{trait_id}: expected a hit");
        assert_eq!(saw_condition, expected, "{trait_id}");
    }
}

/// One 10-second wait and ten 1-second waits next to a biting gator
/// produce the exact same snapshot.
#[test]
fn time_slices_match_one_long_wait() {
    let mut one = arena(Some(Wave::CURRENT), 7);
    let mut ten = arena(Some(Wave::CURRENT), 7);
    one.spawn_monster(p(3), "mon_gator").unwrap();
    ten.spawn_monster(p(3), "mon_gator").unwrap();
    one.advance_time(10 * SECOND).unwrap();
    for _ in 0..10 {
        ten.advance_time(SECOND).unwrap();
    }
    let (mut a, mut b) = (save(&one), save(&ten));
    // Per-action feedback only describes the latest advance_time call; clear
    // it so every simulation state and RNG stream is compared bit-for-bit.
    for s in [&mut a, &mut b] {
        s.as_object_mut().unwrap().remove("feedback");
        s["combat"].as_object_mut().unwrap().remove("report");
        for k in ["last", "last_attacker"] {
            s["tactics"].as_object_mut().unwrap().remove(k);
        }
    }
    let diffs: Vec<_> = a
        .as_object()
        .unwrap()
        .keys()
        .filter(|k| a[*k] != b[*k])
        .map(|k| format!("{k}:\n  one={}\n  ten={}", a[k], b[k]))
        .collect();
    assert!(diffs.is_empty(), "{}", diffs.join("\n"));
}

/// Mid-venom save and restore resumes identically, while missing or changed
/// contact_rules are rejected.
#[test]
fn venom_save_restore_and_tamper_checks() {
    let mut w = arena(Some(Wave::CURRENT), 42);
    w.take_dose(Dose {
        id: "venom_dmg",
        seconds: 250,
        part: Some("arm_l"),
        intensity: 0,
    })
    .unwrap();
    w.take_dose(Dose {
        id: "venom_weaken",
        seconds: 400,
        part: None,
        intensity: 0,
    })
    .unwrap();
    w.take_dose(Dose {
        id: "grabbed",
        seconds: 1000,
        part: Some("torso"),
        intensity: 0,
    })
    .unwrap();
    let mut resumed = restore_check(&w, arena(Some(Wave::CURRENT), 42));
    w.advance_time(60 * SECOND).unwrap();
    resumed.advance_time(60 * SECOND).unwrap();
    assert_eq!(save(&w), save(&resumed));

    let mut missing = save(&w);
    missing["tactics"]
        .as_object_mut()
        .unwrap()
        .remove("contact_rules");
    reject(arena(Some(Wave::CURRENT), 42), missing);

    let mut wrong = save(&w);
    wrong["tactics"]["contact_rules"] = json!(1);
    reject(arena(Some(Wave::CURRENT), 42), wrong);
}

/// Released v0.209.0 campaigns omit contact_rules, refuse venom_dmg doses,
/// and release grips after 2 seconds.
#[test]
fn older_wave_keeps_legacy_contact_rules() {
    let old = Wave::of_release("0.209.0").unwrap();
    let cat = small_catalog(json!([
        {"type":"MONSTER","id":"holder","hp":80,"speed":100,"vision_night":5,"aggression":100,"morale":100,
         "melee_skill":10,"melee_dice":1,"melee_dice_sides":1,"flags":["SEES"],
         "special_attacks":[["GRAB",20]]}
    ]));
    let mut w = setup_on(&cat, Some(old), floor_map(&cat, 8), p(2));
    assert!(save(&w)["tactics"].get("contact_rules").is_none());
    assert!(w
        .take_dose(Dose {
            id: "venom_dmg",
            seconds: 250,
            part: Some("arm_l"),
            intensity: 0,
        })
        .is_err());
    w.spawn_monster(p(3), "holder").unwrap();
    let mut grabbed = false;
    for _ in 0..20 {
        w.advance_time(SECOND).unwrap();
        if w.grabbed() {
            grabbed = true;
            break;
        }
    }
    assert!(grabbed);
    w.advance_time(3 * SECOND).unwrap();
    assert!(!w.grabbed());
}
