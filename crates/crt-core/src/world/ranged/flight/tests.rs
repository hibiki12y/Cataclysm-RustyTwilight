use crate::{Catalog, MapSpec, MonsterAttitude, Point, World};
use serde_json::json;

fn data() -> Catalog {
    let monster = |id: &str, flags: &[&str], dodge: u16| {
        json!({"type":"MONSTER","id":id,"hp":50,"speed":100,"flags":flags,"dodge":dodge})
    };
    Catalog::from_json(
        &serde_json::to_string(&[
            json!({"type":"terrain","id":"floor","name":"floor","move_cost":2,"symbol":".",
                "flags":"TRANSPARENT"}),
            monster("dodger", &[], 4),
            monster("quick", &[], 3),
            monster("worm", &["DIGS"], 0),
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
    assert_eq!(
        w.zombies[0].attitude(w.player),
        MonsterAttitude::Friend
    );
    let at = |x| Point { x, y: 0 };
    assert!(w.passes_over(0, at(1)));
    assert!(!w.passes_over(1, at(2)));
    assert!(w.passes_over(2, at(3)));
    assert!(!w.passes_over(2, at(1)));
}
