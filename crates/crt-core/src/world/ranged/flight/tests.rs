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
    assert!(w.passes_over(0, at(1)));
    assert!(!w.passes_over(1, at(2)));
    assert!(w.passes_over(2, at(3)));
    assert!(!w.passes_over(2, at(1)));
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
        let line = w.aim_line(target, delta);
        let flight = w.flight(target, &line, false, 1000, Some(&by), &mut rolls);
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

/// What: which hits BN counts as a shot to the head. Why: the statistics
/// count them. How: contacts of one shell with a miss distance on each side of
/// a tenth, for a bullet and for a pellet.
#[test]
fn a_headshot_is_a_hit_within_a_tenth() {
    let contact = |result, missed| super::Contact {
        actor: Target::Monster(0),
        result,
        size: 500,
        error: 0,
        total: 0.0,
        grade: None,
        missed,
    };
    let near = contact(HitResult::Hit, Some(0.1));
    let far = contact(HitResult::Hit, Some(0.11));
    let way = contact(HitResult::Hit, None);
    let dodged = contact(HitResult::Dodge, Some(0.0));
    assert!(super::headshot(std::slice::from_ref(&near), false));
    assert!(!super::headshot(std::slice::from_ref(&far), false));
    assert!(super::headshot(std::slice::from_ref(&far), true));
    assert!(!super::headshot(&[way, dodged], true));
}
