use crate::{
    random::Random,
    world::{
        combat::{Marksman, Target},
        ranged::Dispersion,
    },
    Catalog, HitResult, MapSpec, MonsterAttitude, Point, World,
};
use serde_json::json;

fn data() -> Catalog {
    let monster = |id: &str, flags: &[&str], dodge: u16| json!({"type":"MONSTER","id":id,"hp":50,"speed":100,"volume":"62500 ml","flags":flags,"dodge":dodge});
    Catalog::from_json(
        &serde_json::to_string(&[
            json!({"type":"terrain","id":"floor","name":"floor","move_cost":2,"symbol":".",
                "flags":"TRANSPARENT"}),
            monster("dodger", &[], 4),
            monster("quick", &[], 3),
            monster("worm", &["DIGS"], 0),
            monster("plain", &[], 0),
        ])
        .unwrap(),
    )
    .unwrap()
}

fn world<'a>(data: &'a Catalog, at: &[(u16, &str)]) -> World<'a> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["......"],"fill_ter":"floor"})).unwrap();
    let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    for &(x, id) in at {
        w.spawn_monster(Point { x, y: 0 }, id).unwrap();
    }
    w
}

/// BN Creature::dodge_roll of a monster: whole fifths of a point, half when
/// tied, nothing while down. A stun alone does not stop it. The state of the
/// monster is set directly, because only martial effects and traps set it.
#[test]
fn dodge_follows_the_state_of_the_monster() {
    let data = data();
    let mut w = world(&data, &[(2, "dodger"), (3, "quick")]);
    assert_eq!((w.shot_dodge(0), w.shot_dodge(1)), (4.0, 3.0));
    w.zombies[0].timers.stunned_until = 1000;
    assert_eq!(w.shot_dodge(0), 4.0);
    w.zombies[0].timers.work_tie = true;
    w.zombies[1].timers.work_tie = true;
    // 1.5 points give a roll of int(7.5) = 7, so 1.4.
    assert_eq!((w.shot_dodge(0), w.shot_dodge(1)), (2.0, 1.4));
    w.zombies[0].timers.down_until = 1000;
    assert_eq!(w.shot_dodge(0), 0.0);
}

/// BN passes over a friend only next to the shooter and over a digging
/// monster only further away.
#[test]
fn friends_and_diggers_are_passed_over_by_distance() {
    let data = data();
    let mut w = world(&data, &[(1, "dodger"), (2, "quick"), (3, "worm")]);
    w.zombies[0].timers.friendly_until = Some(1000);
    w.zombies[1].timers.friendly_until = Some(1000);
    assert_eq!(w.zombies[0].attitude(w.player), MonsterAttitude::Friend);
    let at = |x| Point { x, y: 0 };
    assert!(w.passes_over(w.player, 0, at(1)));
    assert!(!w.passes_over(w.player, 1, at(2)));
    assert!(w.passes_over(w.player, 2, at(3)));
    assert!(!w.passes_over(w.player, 2, at(1)));
}

/// Shares of 5,000 flights, in percent: hit, critical, good, normal, graze.
fn shares(w: &World<'_>, distance: u16, dispersion: f64, struck: usize) -> [f64; 5] {
    let target = Point { x: distance, y: 0 };
    let by = Marksman::survivor(16, 0, true, true);
    let mut rolls = Random(11);
    let mut n = [0_u32; 5];
    for _ in 0..5000 {
        let delta = Dispersion {
            weapon: dispersion,
            linear: [0.0; 5],
            multiplier: 1.0,
        }
        .roll(&mut rolls);
        let muzzle = w.hand_muzzle();
        let line = w.aim_line(muzzle.from, target, delta);
        let flight = w.flight(muzzle, target, &line, false, 1000, Some(&by), &mut rolls);
        for c in &flight.contacts {
            if c.actor != Target::Monster(w.zombies[struck].spawn_index)
                || c.result != HitResult::Hit
            {
                continue;
            }
            let grade = c.grade.unwrap();
            let goodhit = f64::from(c.error) / f64::from(c.size);
            n[0] += 1;
            n[match () {
                () if grade.critical => 1,
                () if grade.graze => 4,
                () if goodhit <= 0.5 => 2,
                () => 3,
            }] += 1;
        }
    }
    n.map(|n| f64::from(n) / 50.0)
}

/// BN measured whole flights at a fixed distance (capture
/// combat_shot_grading, part B, 5,000 shots each) with the dispersion of a
/// plain shooter. CRT flies the same shots at a medium monster and must give
/// the same share of each grade within 2 points. A zombie next to the shooter
/// is struck by 1,864 of 5,000 shots aimed past it.
#[test]
fn flight_grades_match_the_bn_capture() {
    let data = data();
    for (distance, dispersion, counts) in [
        (1, 172.0, [5000, 5000, 0, 0, 0]),
        (1, 600.0, [5000, 3108, 1892, 0, 0]),
        (6, 172.0, [5000, 1289, 3257, 454, 0]),
        (6, 600.0, [2333, 268, 466, 894, 705]),
        (12, 172.0, [4545, 432, 1429, 1808, 876]),
        (12, 600.0, [744, 208, 154, 207, 175]),
    ] {
        let mut w = wide_world(&data);
        w.spawn_monster(Point { x: distance, y: 0 }, "plain")
            .unwrap();
        let got = shares(&w, distance, dispersion, 0);
        for (got, bn) in got.into_iter().zip(counts) {
            let bn = f64::from(bn) / 50.0;
            assert!(
                (got - bn).abs() < 2.0,
                "{distance} {dispersion}: {got} {bn}"
            );
        }
    }
    let mut w = wide_world(&data);
    w.spawn_monster(Point { x: 1, y: 0 }, "plain").unwrap();
    w.spawn_monster(Point { x: 6, y: 0 }, "plain").unwrap();
    let bystander = shares(&w, 6, 172.0, 0)[0];
    assert!((bystander - 37.28).abs() < 2.0, "{bystander}");
}

fn wide_world(data: &Catalog) -> World<'_> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows": vec![".".repeat(20); 3], "fill_ter":"floor"}))
            .unwrap();
    World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap()
}

/// What: which projectiles BN counts as a shot to the head. Why: the
/// statistics count them. A shot or pellet counts within a tenth of its
/// final miss, struck or not (`ranged.cpp:1460`); a hit counts after the
/// dodge; a throw also needs a creature (`:1981`). How: trace single
/// projectiles with a chosen miss.
#[test]
fn a_headshot_follows_bn_miss_after_the_dodge() {
    let data = data();
    // A pellet or an exact shot at an empty square.
    let w = world(&data, &[]);
    let flight = |w: &World<'_>, target: u16, end: u16, error: f64| {
        let to = (i32::from(end), 0);
        let line = super::Line {
            aim: to,
            end: to,
            error,
        };
        let by = Marksman::survivor(16, 0, true, true);
        let target = Point { x: target, y: 0 };
        w.flight(
            w.hand_muzzle(),
            target,
            &line,
            true,
            1000,
            Some(&by),
            &mut Random(3),
        )
    };
    let empty = flight(&w, 3, 3, 0.0);
    assert!(empty.shot_to_head() && !empty.throw_to_head());
    assert!(!flight(&w, 3, 3, 0.02).shot_to_head());
    // A pellet strikes the one who stands on its own square.
    let w = world(&data, &[(3, "plain")]);
    let other = flight(&w, 5, 3, 0.0);
    assert!(other.shot_to_head() && other.throw_to_head());
    // A miss of a tenth of the target or less, then more.
    assert!(flight(&w, 3, 3, 0.04).throw_to_head());
    assert!(!flight(&w, 3, 3, 0.2).shot_to_head());
    // A partial dodge takes the head away from a hit.
    let mut dodged = flight(&w, 3, 3, 0.0);
    dodged.contacts[0].goodhit = 0.25;
    assert!(!dodged.shot_to_head() && !dodged.throw_to_head());
    // A full dodge leaves the miss of the aim.
    dodged.contacts[0].result = HitResult::Dodge;
    assert!(dodged.shot_to_head() && !dodged.throw_to_head());
}

/// A light dart keeps its stab damage and gains a new bash unit at speed 6.
/// Knock the thrower down so that only speed and penetration lose five skill.
#[test]
fn downed_throwing_changes_the_projectile_but_not_the_price() {
    use crate::{character::CharacterProfile, DamageType, Survivor, Wave};
    let data = Catalog::from_json(&json!([
        {"type":"terrain","id":"floor","name":"floor","move_cost":2,"symbol":".","flags":"TRANSPARENT"},
        {"type":"GENERIC","id":"dart","weight":"100 g","volume":"50 ml",
            "thrown_damage":[{"damage_type":"stab","amount":9}]}
    ]).to_string()).unwrap();
    let mut w = world(&data, &[]);
    let survivor = Survivor::new(&data);
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(survivor).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_ranged().unwrap();
    let mut profile = CharacterProfile::valley(survivor, 0);
    profile.skills.insert("throw".into(), 8);
    w.enable_training(&profile).unwrap();
    let kind = data.item_kind("dart").unwrap();
    let id = w.give_starting_item(kind).unwrap();
    let check = |w: &World<'_>, skill, speed, expected: &[(DamageType, u16)]| {
        let launch = w.throw_launch(kind, 100_000);
        assert_eq!((launch.skill, launch.speed), (skill, speed));
        let card = w.throw_estimate(id).unwrap();
        assert_eq!(card.damage, launch.damage);
        assert_eq!((card.moves, card.stamina), (44, 48));
        let units: Vec<_> = card.damage.iter().map(|u| (u.kind, u.amount)).collect();
        assert_eq!(units, expected);
    };
    check(&w, 8, 6, &[(DamageType::Stab, 9), (DamageType::Bash, 1)]);
    w.force_downed_silent(0, 1);
    check(&w, 3, 4, &[(DamageType::Stab, 9)]);
}
