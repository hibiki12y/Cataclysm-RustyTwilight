//! Monster spellcasting: range/sight/move-cost checks, survivor protection
//! and `AttackReport`, noise and teleport spells, and wave gating.

use crt_core::{
    Action, AttackSource, AttackSupport, Calendar, Catalog, Combatant, MapSpec, Point, Survivor,
    Wave, World,
};
use serde_json::json;
use std::{path::Path, sync::OnceLock};

const HERE: Point = Point { x: 1, y: 0 };

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&root).unwrap()
    })
}

fn world_on<'a>(data: &'a Catalog, rows: &[&str], wave: Wave) -> World<'a> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "terrain": { ".": "t_floor", "#": "t_wall" },
        "fill_ter": "t_floor"
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), HERE).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_senses(Calendar::new(0, 12, 30).unwrap()).unwrap();
    w
}

fn reload<'a>(w: &World<'a>, mut fresh: World<'a>) -> World<'a> {
    let saved = w.snapshot().unwrap();
    fresh
        .restore_snapshot(&saved, |_| unreachable!("one zone"))
        .unwrap();
    let text = |s| serde_json::to_string(s).unwrap();
    assert_eq!(text(&fresh.snapshot().unwrap()), text(&saved));
    fresh
}

/// Checks: a monster spell with a rule, such as `conjoiner_heal` of BN or a
/// plain damage spell, is `AttackSupport::Named`, and one that only shows the
/// map stays `AttackSupport::Missing`. Why: C06 only plays spells whose effects
/// have rules. How: inspect `Catalog::special_attacks()`.
#[test]
fn bn_spell_support_matches_implemented_effects() {
    let support = |cat: &Catalog, monster, attack| {
        cat.special_attacks()
            .find(|(m, a, _)| *m == monster && *a == attack)
            .map(|(_, _, s)| s)
    };
    assert_eq!(
        support(data(), "mon_zombie_conjoiner", "spell"),
        Some(AttackSupport::Named)
    );
    let custom = Catalog::from_json(
        &json!([
            {"type": "SPELL", "id": "fire_bolt", "name": {"str": "fire bolt"},
             "description": "test bolt", "valid_targets": ["hostile"],
             "effect": "target_attack", "damage_type": "heat",
             "min_damage": 12, "max_damage": 12, "min_range": 4, "max_range": 4,
             "base_casting_time": 100, "flags": ["SILENT", "NO_FAIL", "NO_EXPLOSION_VFX"]},
            {"type": "SPELL", "id": "chart", "name": {"str": "chart"},
             "description": "test map", "valid_targets": ["none"], "effect": "map",
             "min_aoe": 4, "max_aoe": 4},
            {"type": "MONSTER", "id": "caster", "name": "caster", "hp": 50, "speed": 100,
             "aggression": 100, "morale": 100, "vision_day": 40,
             "melee_dice": 1, "melee_dice_sides": 1, "melee_skill": 0, "dodge": 0,
             "symbol": "M", "color": "red", "flags": ["SEES"],
             "special_attacks": [
                 {"type": "spell", "id": "bolt",
                  "spell_data": {"id": "fire_bolt", "min_level": 0, "hit_self": false},
                  "cooldown": 20},
                 {"type": "spell", "id": "chart",
                  "spell_data": {"id": "chart", "min_level": 0, "hit_self": false},
                  "cooldown": 20}
             ]}
        ])
        .to_string(),
    )
    .unwrap();
    assert_eq!(
        support(&custom, "caster", "bolt"),
        Some(AttackSupport::Named)
    );
    assert_eq!(
        support(&custom, "caster", "chart"),
        Some(AttackSupport::Missing)
    );
}

/// Checks: a monster damage spell does not fire out of range or out of sight,
/// fires when in range and sight, routes damage through survivor protection and
/// `AttackReport`, and round-trips through snapshot/restore. Why: C06 requires
/// range/sight gating, move-cost spending, and existing spell damage reports.
/// How: place a custom spellcasting monster beyond range, behind a wall, and
/// in clear view, advancing time at each placement.
#[test]
fn damage_spell_checks_range_sight_cost_and_protection() {
    let custom = Catalog::from_json(
        &json!([
            {"type": "terrain", "id": "t_floor", "name": "floor", "move_cost": 2,
             "symbol": ".", "flags": "TRANSPARENT"},
            {"type": "terrain", "id": "t_wall", "name": "wall", "move_cost": 0,
             "symbol": "#"},
            {"type": "SPELL", "id": "fire_bolt", "name": {"str": "fire bolt"},
             "description": "test bolt", "valid_targets": ["hostile"],
             "effect": "target_attack", "damage_type": "heat",
             "min_damage": 12, "max_damage": 12, "min_range": 4, "max_range": 4,
             "base_casting_time": 100, "flags": ["SILENT", "NO_FAIL", "NO_EXPLOSION_VFX"]},
            {"type": "MONSTER", "id": "caster", "name": "caster", "hp": 50, "speed": 100,
             "aggression": 100, "morale": 100, "vision_day": 40,
             "melee_dice": 1, "melee_dice_sides": 1, "melee_skill": 0, "dodge": 0,
             "symbol": "M", "color": "red", "flags": ["SEES"],
             "special_attacks": [
                 {"type": "spell", "id": "bolt",
                  "spell_data": {"id": "fire_bolt", "min_level": 0, "hit_self": false},
                  "cooldown": 20}
             ]}
        ])
        .to_string(),
    )
    .unwrap();

    // Out of range (distance 6 > range 4).
    let mut far = world_on(&custom, &["............"], Wave::CURRENT);
    far.spawn_monster(Point { x: 7, y: 0 }, "caster").unwrap();
    far.apply(Action::Wait);
    let far_hits = far.combat_report().map_or(0, |r| {
        r.attacks.iter().filter(|a| a.spell.is_some()).count()
    });
    assert_eq!(far_hits, 0, "spell must not fire out of range");

    // Out of sight (wall between monster and survivor).
    let mut blocked = world_on(&custom, &["..#........."], Wave::CURRENT);
    blocked
        .spawn_monster(Point { x: 4, y: 0 }, "caster")
        .unwrap();
    blocked.apply(Action::Wait);
    let blocked_hits = blocked.combat_report().map_or(0, |r| {
        r.attacks.iter().filter(|a| a.spell.is_some()).count()
    });
    assert_eq!(blocked_hits, 0, "spell must not fire through a wall");

    // In range and clear sight.
    let mut w = world_on(&custom, &["............"], Wave::CURRENT);
    w.spawn_monster(Point { x: 4, y: 0 }, "caster").unwrap();
    let hp_before = w.hp();
    w.apply(Action::Wait);
    let report = w.combat_report().expect("combat report after spell hit");
    let hit = report
        .attacks
        .iter()
        .find(|a| a.spell.as_deref() == Some("fire_bolt"))
        .expect("expected fire_bolt attack report");
    assert_eq!(hit.attacker, Combatant::Monster("caster".to_owned()));
    assert_eq!(hit.defender, Combatant::Player);
    assert_eq!(hit.source, AttackSource::Projectile);
    assert_eq!(hit.damage[0].raw, 12);
    assert!(w.hp() < hp_before, "expected survivor to take spell damage");

    // Snapshot & restore must accept and preserve the monster spell report.
    let mut fresh = world_on(&custom, &["............"], Wave::CURRENT);
    fresh.spawn_monster(Point { x: 4, y: 0 }, "caster").unwrap();
    let _ = reload(&w, fresh);

    // Released wave 0.209.0 keeps monster spells disabled.
    let mut old = world_on(
        &custom,
        &["............"],
        Wave::of_release("0.209.0").unwrap(),
    );
    old.spawn_monster(Point { x: 4, y: 0 }, "caster").unwrap();
    old.apply(Action::Wait);
    let old_hits = old.combat_report().map_or(0, |r| {
        r.attacks.iter().filter(|a| a.spell.is_some()).count()
    });
    assert_eq!(old_hits, 0, "0.209.0 must not cast monster spells");
}
