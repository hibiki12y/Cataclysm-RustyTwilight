//! Read the BN style registry, then use paid moves and real combat rolls.
use crt_core::{
    Action::{Pickup, Step, ToggleInstance, Wait},
    Calendar, Catalog, DamageType,
    Direction::{East, West},
    HitResult, MapSpec, Outcome, Point, Survivor, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};
fn p(x: u16) -> Point {
    Point { x, y: 1 }
}
fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(||{
        let mut rows=vec![
            json!({"type":"terrain","id":"floor","name":"floor","move_cost":2,"symbol":".","flags":["FLAT","TRANSPARENT"]}),
            json!({"type":"terrain","id":"wall","name":"wall","move_cost":0,"symbol":"#","flags":["WALL"]}),
            json!({"type":"GENERIC","id":"club","weapon_category":["BATONS"],"bashing":8,"weight":"100 g","volume":"50 ml"}),
            json!({"type":"MONSTER","abstract":"base","hp":500,"speed":100,"vision_day":10,"vision_night":10,"aggression":100,"morale":100,"melee_skill":50,"melee_dice":3,"melee_dice_sides":1,"flags":["SEES"]}),
            json!({"type":"MONSTER","id":"actor","copy-from":"base"}),
            json!({"type":"MONSTER","id":"holder","copy-from":"base","special_attacks":[["GRAB",7]]}),
            json!({"type":"MONSTER","id":"weak","copy-from":"base","speed":0,"hp":1,"flags":["IMMOBILE"]}),
            json!({"type":"MONSTER","id":"target","copy-from":"weak","hp":500}),
            json!({"type":"MONSTER","id":"agile","copy-from":"weak","dodge":100}),
            json!({"type":"MONSTER","id":"inaccurate","copy-from":"base","melee_skill":2}),
            json!({"type":"MONSTER","id":"brute","copy-from":"base","special_attacks":[{"id":"smash","move_cost":100,"throw_strength":100}]}),
            json!({"type":"martial_art","id":"guard","arm_block":0,"static_buffs":[{"id":"stance","unarmed_allowed":true,"bonus_blocks":1}],
                "onblock_buffs":[{"id":"blocked","unarmed_allowed":true,"max_stacks":2,"buff_duration":3,"mult_bonuses":[{"stat":"movecost","scale":0.95}]}],
                "ongethit_buffs":[{"id":"hurt","unarmed_allowed":true,"buff_duration":2}]}),
        ];
        let root=Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        for file in ["martialarts.json","martialarts_fictional.json","techniques.json"]{
            let src=std::fs::read_to_string(root.join(file)).unwrap();
            rows.extend(serde_json::from_str::<Vec<Value>>(&src).unwrap());
        }
        Catalog::from_json(&serde_json::to_string(&rows).unwrap()).unwrap()
    })
}
fn setup(style: &str, level: u8, seed: u64, enabled: bool) -> World<'static> {
    let d = data();
    let spec:MapSpec=serde_json::from_value(json!({"rows":["........",".......#","........"],"fill_ter":"floor","terrain":{"#":"wall"}})).unwrap();
    let mut w = World::new(spec.build(d).unwrap(), p(2)).unwrap();
    w.set_survivor(Survivor {
        strength: 20,
        dexterity: 20,
        melee: 10,
        ..Survivor::new(d)
    })
    .unwrap();
    w.enable_injuries().unwrap();
    w.seed_combat(seed);
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    if enabled {
        w.enable_combat_effects().unwrap();
    }
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_martial_arts(level, &[style]).unwrap();
    w.set_martial_style(Some(style)).unwrap();
    w
}
fn game(style: &str) -> World<'static> {
    setup(style, 5, 42, true)
}
fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn restore(mut w: World<'static>, saved: Value) -> World<'static> {
    w.restore_snapshot(
        &serde_json::from_value(saved.clone()).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    assert_eq!(save(&w), saved);
    w
}
fn stacks(w: &World<'_>, id: &str) -> u8 {
    w.martial_buffs()
        .iter()
        .find(|b| b.id == id)
        .map_or(0, |b| b.stacks)
}

/// Boxing's static bonus must appear in the attack preview, suspend with
/// a club, and stay absent from the earlier rules even when the style is known.
#[test]
fn static_damage_checks_the_previewed_weapon_and_campaign() {
    let d = data();
    assert!(
        d.martial_styles()
            .filter(|s| s.id != "guard")
            .map(|s| s.buff_ids().count())
            .sum::<usize>()
            >= 97
    );
    let mut w = game("style_boxing");
    let mut old = setup("style_boxing", 5, 42, false);
    assert!(w.attack_damage() > old.attack_damage());
    assert_eq!(w.martial_buffs()[0].remaining, None);
    let club = d.item_kind("club").unwrap();
    assert_eq!(
        w.attack_damage_for(Some(club)),
        old.attack_damage_for(Some(club))
    );
    let id = w.place_single_by_id(p(3), "club").unwrap();
    w.apply(Pickup(id));
    w.apply(ToggleInstance(id));
    assert!(w.martial_buffs().is_empty());
    w.apply(ToggleInstance(id));
    assert_eq!(stacks(&w, "buff_boxing_static"), 1);
    old.apply(Step(East));
    assert!(old.martial_buffs().is_empty());
    assert!(save(&old)["arts"].get("buffs").is_none());
}

/// One move cannot enable its own prerequisite. A second move stacks a
/// different buff, and no failed step, elapsed work or style swap refreshes it.
#[test]
fn chains_stacks_and_static_wall_bonuses_use_the_player_position() {
    let mut w = game("style_leopard");
    w.apply(Step(East));
    let first = w.attack_damage();
    assert_eq!(stacks(&w, "buff_leopard_onmove2"), 0);
    w.apply(Step(East));
    assert_eq!(stacks(&w, "buff_leopard_onmove2"), 1);
    assert!(w.attack_damage() > first);
    let mut w = game("style_lizard");
    for _ in 0..3 {
        w.apply(Step(East));
    }
    assert!(w.martial_buffs().is_empty());
    w.apply(Step(East));
    assert_eq!(w.martial_buffs().len(), 2);
    let before = w.martial_buffs();
    assert_eq!(w.apply(Step(East)), Outcome::Blocked);
    assert_eq!(w.martial_buffs(), before);
    w.apply(Step(West));
    assert_eq!(stacks(&w, "buff_lizard_static"), 0);
    let mut w = game("style_boxing");
    for step in [East, West, East] {
        w.apply(Step(step));
    }
    assert_eq!(stacks(&w, "buff_boxing_onmove"), 2);
    let mut w = restore(game("style_boxing"), save(&w));
    w.advance_time(99).unwrap();
    assert_eq!(stacks(&w, "buff_boxing_onmove"), 2);
    w.advance_time(1).unwrap();
    assert_eq!(stacks(&w, "buff_boxing_onmove"), 0);
    w.apply(Step(East));
    w.set_martial_style(None).unwrap();
    w.set_martial_style(Some("style_boxing")).unwrap();
    assert_eq!(stacks(&w, "buff_boxing_onmove"), 0);
    let mut novice = setup("style_boxing", 2, 42, true);
    novice.apply(Step(East));
    assert_eq!(stacks(&novice, "buff_boxing_onmove"), 0);
}

/// The first attack pays its advertised cost. Repeated hits shorten only
/// later attacks and the four-stack cap survives a mid-combo checkpoint.
#[test]
fn a_combo_changes_only_subsequent_attack_costs() {
    let start = || {
        let mut w = game("style_centipede");
        w.spawn_monster(p(3), "target").unwrap();
        w
    };
    let mut w = start();
    let base = w.attack_cost();
    for i in 1..=5 {
        let now = w.elapsed_moves();
        let paid = w.elapsed_cost(w.attack_cost());
        assert_eq!(w.apply(Step(East)), Outcome::Hit);
        assert_eq!(w.elapsed_moves() - now, u64::from(paid));
        assert_eq!(w.attack_cost(), base - 4 * i.min(4));
        assert_eq!(stacks(&w, "buff_centipede_onhit"), i.min(4) as u8);
    }
    let mut resumed = restore(start(), save(&w));
    resumed.advance_time(300).unwrap();
    assert_eq!(resumed.attack_cost(), base);
}

/// Miss, kill and dodge paths must grant distinct effects. A quiet
/// ninjutsu kill also changes speed and suppresses the strike sound.
#[test]
fn attack_results_drive_real_bonuses_and_noise() {
    let mut w = game("style_capoeira");
    w.spawn_monster(p(3), "agile").unwrap();
    assert_eq!(w.apply(Step(East)), Outcome::Missed);
    assert_eq!(stacks(&w, "buff_capoeira_onmiss"), 1);
    let mut w = game("style_ninjutsu");
    w.apply(Step(East));
    assert_eq!(w.sound_at(w.player()), 0);
    w.spawn_monster(p(4), "weak").unwrap();
    let speed = w.speed();
    let damage = w.attack_damage();
    assert_eq!(w.apply(Step(East)), Outcome::Killed);
    assert_eq!(w.speed(), speed + 10);
    assert!(w.attack_damage() < damage);
    assert_eq!(w.sound_at(w.player()), 0);
    let mut w = setup("style_boxing", 5, 0, true);
    w.spawn_monster(p(3), "inaccurate").unwrap();
    w.apply(Wait);
    assert_eq!(
        w.combat_report().unwrap().attacks[0].result,
        HitResult::Dodge
    );
    assert_eq!(stacks(&w, "buff_boxing_ondodge"), 1);
    assert_eq!(w.last_counter().unwrap().id, "tec_boxing_counter");
}

/// Three simultaneous hits spend a guard and a bonus guard. Only the
/// third inflicts damage. Both guard count and timing survive a reload.
#[test]
fn extra_guards_are_spent_without_granting_extra_counters() {
    let start = || {
        let mut w = game("guard");
        for pos in [p(1), p(3), Point { x: 2, y: 0 }] {
            w.spawn_monster(pos, "actor").unwrap();
        }
        w
    };
    let mut w = start();
    let base = w.attack_cost();
    w.advance_time(100).unwrap();
    assert_eq!(w.damage_taken(), 3);
    assert_eq!(w.blocked_damage(), 6);
    assert_eq!(stacks(&w, "blocked"), 2);
    assert_eq!(stacks(&w, "hurt"), 1);
    assert_eq!(w.attack_cost(), (base as f32 * 0.90) as u32);
    let mut w = restore(start(), save(&w));
    w.advance_time(100).unwrap();
    assert_eq!(w.damage_taken(), 3);
}

/// Explicit waiting grants Toad's armor. Time spent on other tasks cannot
/// retrigger it. An independent Judo stance prevents a real smash displacement.
#[test]
fn pause_and_throw_immunity_affect_incoming_damage() {
    let mut w = game("style_toad");
    w.advance_time(500).unwrap();
    assert_eq!(stacks(&w, "buff_toad_onpause"), 0);
    w.spawn_monster(p(3), "actor").unwrap();
    w.apply(Wait);
    assert_eq!(stacks(&w, "buff_toad_onpause"), 1);
    assert_eq!(
        w.combat_report().unwrap().attacks[0].damage[0].kind,
        DamageType::Bash
    );
    assert_eq!(w.damage_taken(), 0);
    w.advance_time(200).unwrap();
    assert_eq!(stacks(&w, "buff_toad_onpause"), 0);
    for (enabled, x) in [(false, 0), (true, 2)] {
        let mut w = setup("style_judo", 5, 42, enabled);
        w.spawn_monster(p(3), "brute").unwrap();
        w.advance_time(100).unwrap();
        assert_eq!(w.player(), p(x));
    }
}

/// Reject a static effect smuggled in as a timer, future and excessive
/// stacks, missing skill and old-rule campaigns, leaving the fresh world intact.
#[test]
fn malformed_or_cross_era_buffs_never_restore() {
    let mut w = game("style_boxing");
    w.apply(Step(East));
    let bad = |mut fresh: World<'static>, state: Value| {
        let before = save(&fresh);
        assert!(fresh
            .restore_snapshot(&serde_json::from_value(state).unwrap(), |_| unreachable!())
            .is_err());
        assert_eq!(save(&fresh), before);
    };
    for (id, count, until) in [
        ("buff_boxing_onmove", 3, 200),
        ("buff_boxing_onmove", 1, 201),
        ("buff_boxing_onmove", 1, 100),
        ("buff_boxing_static", 1, 200),
        ("buff_karate_onhit", 1, 200),
    ] {
        let mut state = save(&w);
        state["arts"]["buffs"] = json!({(id):{"count":count,"until":until}});
        bad(game("style_boxing"), state);
    }
    for (level, enabled) in [(2, true), (5, false)] {
        let start = || setup("style_boxing", level, 42, enabled);
        let mut fresh = start();
        fresh.apply(Step(East));
        let mut state = save(&fresh);
        state["arts"]["buffs"] = save(&w)["arts"]["buffs"].clone();
        bad(start(), state);
    }
}

/// Movement weakens Toad armor by one point per stack. A low skill level
/// prevents an arm guard from masking the signed adjustment to protection.
#[test]
fn movement_can_cancel_static_armor() {
    for (steps, damage) in [(0, 0), (4, 1), (6, 3)] {
        let mut w = setup("style_toad", 2, 42, true);
        for i in 0..steps {
            assert_eq!(
                w.apply(Step(if i % 2 == 0 { East } else { West })),
                Outcome::Moved
            );
        }
        assert_eq!(stacks(&w, "buff_toad_onmove"), steps);
        w.spawn_monster(p(3), "actor").unwrap();
        w.advance_time(100).unwrap();
        assert_eq!(w.damage_taken(), damage);
    }
}

/// Grip escape spends a turn without meditating. An explicit wait in
/// the same encounter must grant the Snake style's accuracy effect.
#[test]
fn escape_is_not_a_pause() {
    let mut w = game("style_snake");
    w.spawn_monster(p(3), "holder").unwrap();
    w.advance_time(100).unwrap();
    assert!(w.grabbed());
    w.break_grab().unwrap();
    assert_eq!(stacks(&w, "buff_snake_onpause"), 0);
    w.apply(Wait);
    assert_eq!(stacks(&w, "buff_snake_onpause"), 1);
}
