//! Style selection, automatic responses and replay with the BN melee resolver.

use crt_core::{
    Action::{Pickup, Step, ToggleInstance, Wait},
    Catalog, Combatant, DamageType,
    Direction::East,
    HitResult, MapSpec, Outcome, Point, Survivor, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}
fn root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")
}
fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(||{
        let mut rows=vec![
            json!({"type":"terrain","id":"ground","name":"ground","move_cost":2,"symbol":".","flags":["TRANSPARENT","FLAT"]}),
            json!({"type":"terrain","id":"wall","name":"wall","move_cost":0,"symbol":"#"}),
            json!({"type":"GENERIC","id":"club","weapon_category":["BATONS"],"bashing":8,"weight":"100 g","volume":"50 ml"}),
            json!({"type":"MONSTER","abstract":"base","hp":90,"speed":100,"vision_day":10,"vision_night":10,"aggression":100,"morale":100,"melee_skill":50,"melee_dice":3,"melee_dice_sides":1,"flags":["SEES"]}),
            json!({"type":"MONSTER","id":"actor","copy-from":"base"}),
            json!({"type":"MONSTER","id":"inaccurate","copy-from":"base","melee_skill":2}),
            json!({"type":"MONSTER","id":"grabber","copy-from":"base","special_attacks":[["GRAB",7]],"grab_strength":240}),
            json!({"type":"MONSTER","id":"weak","copy-from":"grabber","hp":1}),
        ];
        for name in ["martialarts.json","techniques.json"]{
            let src=std::fs::read_to_string(root().join(name)).unwrap();
            rows.extend(serde_json::from_str::<Vec<Value>>(&src).unwrap());
        }
        Catalog::from_json(&serde_json::to_string(&rows).unwrap()).unwrap()
    })
}
fn setup(row: &str, level: u8, seed: u64) -> World<'static> {
    let data = data();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":[row],"fill_ter":"ground","terrain":{"#":"wall"}}))
            .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), p(1)).unwrap();
    w.set_survivor(Survivor {
        strength: 20,
        dexterity: 20,
        melee: 10,
        ..Survivor::new(data)
    })
    .unwrap();
    w.enable_injuries().unwrap();
    w.seed_combat(seed);
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_martial_arts(
        level,
        &[
            "style_boxing",
            "style_karate",
            "style_aikido",
            "style_fencing",
        ],
    )
    .unwrap();
    w
}
fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// Check that mission loading includes the real style and its referenced
/// techniques, including the automatic skill gate and unsupported disarms.
#[test]
fn bn_melee_profiles() {
    let data = Catalog::load_for_mission(&root()).unwrap();
    assert_eq!(
        data.martial_style("style_brawling")
            .unwrap()
            .autolearn_melee,
        Some(1)
    );
    let counter = data.technique("tec_boxing_counter").unwrap();
    assert!(counter.supported && counter.dodge_counter && !counter.attack());
    assert_eq!(
        (
            counter.unarmed,
            counter.knockback,
            counter.damage_percent(DamageType::Bash)
        ),
        (5, 1, 125)
    );
    assert!(!data.technique("tec_aikido_dodgedisarm").unwrap().supported);
}

/// Compare the action cost to its preview and ensure that switching to an
/// incompatible weapon suspends, then restores, a learned unarmed technique.
#[test]
fn learned_styles_and_weapon_requirements() {
    let mut w = setup("....", 1, 0);
    assert!(w.known_styles().any(|s| s.id == "style_brawling"));
    assert!(w.set_martial_style(Some("style_judo")).is_err());
    w.set_martial_style(Some("style_boxing")).unwrap();
    assert!(w.set_technique(Some("tec_boxing_rapid")).is_err());
    let base = w.attack_damage();
    w.set_technique(Some("tec_boxing_cross")).unwrap();
    assert!(w.attack_damage() > base);
    let club = w.place_single_by_id(p(2), "club").unwrap();
    assert!(matches!(w.apply(Pickup(club)), Outcome::PickedUp(_)));
    assert!(matches!(w.apply(ToggleInstance(club)), Outcome::Wielded(_)));
    assert!(w.active_technique().is_none());
    w.apply(ToggleInstance(club));
    assert_eq!(w.active_technique().unwrap().id, "tec_boxing_cross");
    w.set_martial_style(None).unwrap();
    assert!(w.active_technique().is_none());

    let mut w = setup("....", 5, 42);
    w.set_martial_style(Some("style_boxing")).unwrap();
    let normal = w.attack_cost();
    assert!(w.set_technique(Some("tec_boxing_counter")).is_err());
    w.set_technique(Some("tec_boxing_rapid")).unwrap();
    assert_eq!(w.attack_cost(), normal * 3 / 4);
    w.spawn_monster(p(2), "actor").unwrap();
    let cost = w.attack_cost();
    w.apply(Step(East));
    assert_eq!(w.elapsed_moves(), u64::from(cost));
}

/// A baton is valid for fencing. The same technique must be unavailable
/// with empty hands even when the survivor meets its melee requirement.
#[test]
fn a_weapon_category_enables_fencing() {
    let mut w = setup("....", 5, 42);
    w.set_martial_style(Some("style_fencing")).unwrap();
    assert!(w.set_technique(Some("tec_fencing_lunge")).is_err());
    let club = w.place_single_by_id(p(2), "club").unwrap();
    w.apply(Pickup(club));
    w.apply(ToggleInstance(club));
    let base = w.attack_cost();
    w.set_technique(Some("tec_fencing_lunge")).unwrap();
    assert_eq!(w.attack_cost(), base * 4 / 5);
}

/// A roundhouse changes actual rolled damage and pushes the target only
/// when the next square is passable and empty.
#[test]
fn knockback_respects_walls_and_other_monsters() {
    for (row, occupied, expected) in [("....", false, 3), ("...#", false, 2), ("....", true, 2)] {
        let mut w = setup(row, 5, 42);
        w.spawn_monster(p(2), "actor").unwrap();
        if occupied {
            w.spawn_monster(p(3), "actor").unwrap();
        }
        let mut baseline = w.clone();
        assert_eq!(baseline.apply(Step(East)), Outcome::Hit);
        w.set_martial_style(Some("style_karate")).unwrap();
        w.set_technique(Some("tec_karate_roundhouse")).unwrap();
        assert_eq!(w.apply(Step(East)), Outcome::Hit);
        assert!(
            (2 * baseline.damage_dealt()..=2 * baseline.damage_dealt() + 1)
                .contains(&w.damage_dealt())
        );
        assert_eq!(w.monsters()[0].position, p(expected));
    }
}

/// A killing counter must not transfer the old attacker's grip or skip the
/// second actor. The guard can absorb only the first attack in the turn.
#[test]
fn killing_counter_during_a_grab_keeps_the_next_actor() {
    let start = || {
        let mut w = setup("....", 5, 42);
        w.set_martial_style(Some("style_karate")).unwrap();
        w.enable_lifecycle(8).unwrap();
        w.spawn_monster(p(2), "weak").unwrap();
        w.spawn_monster(p(0), "actor").unwrap();
        w
    };
    let mut w = start();
    let stamina = w.survivor().unwrap().stamina;
    w.apply(Wait);
    assert_eq!(w.last_counter().unwrap().id, "tec_karate_counter");
    assert_eq!(
        (w.kills(), w.corpses().count(), w.monsters().len()),
        (1, 1, 1)
    );
    assert!(!w.grabbed());
    let attacks = &w.combat_report().unwrap().attacks;
    assert_eq!(attacks.len(), 3);
    assert_eq!(
        (attacks[0].damage[0].blocked, attacks[2].damage[0].dealt),
        (3, 3)
    );
    assert_eq!(attacks[1].attacker, Combatant::Player);
    assert_eq!(attacks[2].attacker, Combatant::Monster("actor".into()));
    assert!(w.survivor().unwrap().stamina < stamina);
    let mut copy = start();
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(save(&copy), save(&w));
    w.apply(Wait);
    copy.apply(Wait);
    assert_eq!(save(&copy), save(&w));
}

/// Compare a trained escape to a low-level survivor facing the same strong
/// grip and random stream. Both attempts should still spend a turn.
#[test]
fn aikido_can_escape_a_grip() {
    for level in [2, 3] {
        let mut w = setup("...#", level, 42);
        w.set_martial_style(Some("style_aikido")).unwrap();
        w.spawn_monster(p(2), "grabber").unwrap();
        w.apply(Wait);
        assert!(w.grabbed());
        assert_eq!(w.break_grab().unwrap(), level == 3);
        assert_eq!(w.elapsed_moves(), 200);
    }
}

/// Check that a real dodge can trigger boxing without making random misses
/// count as successful dodges, and that the counter consumes stamina.
#[test]
fn boxing_responds_to_a_dodge() {
    for (seed, result) in [
        (0, HitResult::Dodge),
        (6, HitResult::Miss),
        (2, HitResult::Hit),
    ] {
        let mut w = setup("....", 5, seed);
        w.set_martial_style(Some("style_boxing")).unwrap();
        w.spawn_monster(p(2), "inaccurate").unwrap();
        w.apply(Wait);
        let attacks = &w.combat_report().unwrap().attacks;
        assert_eq!(attacks[0].result, result);
        if result == HitResult::Dodge {
            assert_eq!(attacks.len(), 2);
            assert_eq!(w.last_counter().unwrap().id, "tec_boxing_counter");
            assert!(w.survivor().unwrap().stamina < w.stamina_max());
        } else {
            assert_eq!(attacks.len(), 1);
            assert!(w.last_counter().is_none());
        }
    }
}

/// Reject a technique from a different style, future guard and increased
/// skill without changing the original world on failed restore.
#[test]
fn reject_edited_martial_state() {
    let start = || setup("....", 5, 42);
    let mut w = start();
    w.set_martial_style(Some("style_boxing")).unwrap();
    w.set_technique(Some("tec_boxing_rapid")).unwrap();
    for (field, value) in [
        ("attack", json!("tec_karate_roundhouse")),
        ("guarded", json!(1)),
        ("unarmed", json!(9)),
        ("style", json!("style_judo")),
    ] {
        let mut edited = save(&w);
        edited["arts"][field] = value;
        let mut fresh = start();
        let previous = save(&fresh);
        assert!(fresh
            .restore_snapshot(&serde_json::from_value(edited).unwrap(), |_| unreachable!())
            .is_err());
        assert_eq!(previous, save(&fresh));
    }
}

/// A roundhouse cannot put the opponent on top of a resident or a
/// vehicle. Resume both strikes to catch illegal positions in the save.
#[test]
fn a_kick_cannot_displace_a_guard_or_a_vehicle() {
    use crt_core::{community::CommunityCatalog, vehicles::VehicleCatalog, Calendar};
    let people = CommunityCatalog::from_json(
        &json!([
            {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
            {"type":"npc","id":"guard","name_suffix":"guard","class":"helper","faction":"camp"}
        ])
        .to_string(),
    )
    .unwrap();
    let cars = VehicleCatalog::from_json(
        &json!([
            {"type":"vehicle_part","id":"frame","item":"frame","durability":40},
            {"type":"vehicle","id":"cart","parts":[{"x":0,"y":0,"part":"frame"}]}
        ])
        .to_string(),
    )
    .unwrap();
    for guard in [true, false] {
        let mut w = setup("....", 5, 42);
        if guard {
            w.enable_community(&people).unwrap();
            w.spawn_npc("guard", p(3)).unwrap();
        } else {
            w.enable_vehicles(&cars, Calendar::default()).unwrap();
            w.spawn_vehicle("cart", p(3), East, 0).unwrap();
        }
        w.spawn_monster(p(2), "actor").unwrap();
        let mut original = w.clone();
        w.set_martial_style(Some("style_karate")).unwrap();
        w.set_technique(Some("tec_karate_roundhouse")).unwrap();
        assert_eq!(w.apply(Step(East)), Outcome::Hit);
        assert_eq!(w.monsters()[0].position, p(2));
        original
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(save(&original), save(&w));
    }
}

/// A roundhouse can drive a monster into webs without a pursuit step.
/// The target should carry the effect and the cleared tile should be visible.
#[test]
fn roundhouse_knockback_triggers_web_contact() {
    use crt_core::{Calendar, FieldKind::Web};
    let mut w = setup(".....", 5, 42);
    w.spawn_monster(p(2), "actor").unwrap();
    w.enable_environment(Calendar::default(), 42).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    w.enable_web_fields().unwrap();
    w.add_field(p(3), Web, 3).unwrap();
    assert!(!w.can_see(p(4)));
    w.set_martial_style(Some("style_karate")).unwrap();
    w.set_technique(Some("tec_karate_roundhouse")).unwrap();
    assert_eq!(w.apply(Step(East)), Outcome::Hit);
    assert_eq!(w.monsters()[0].position, p(3));
    assert_eq!(w.monsters()[0].webbed(), 3);
    assert_eq!(w.field_at(p(3), Web), 0);
    assert!(w.can_see(p(4)));
}
