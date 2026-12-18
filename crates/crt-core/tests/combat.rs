//! Exercise the same turn resolver used by the terminal, on small deterministic maps.

use std::sync::OnceLock;

use crt_core::{
    Action::{Close, Open, Step, Wait},
    Catalog,
    Direction::*,
    Distance, MapSpec, Outcome, Point, World, ZombieStats, PLAYER_MAX_HP,
};
use serde_json::json;

const BASIC: ZombieStats = ZombieStats {
    hp: 80,
    speed: 100,
    attack_cost: 100,
    vision_night: 3,
    melee_dice: 1,
    melee_dice_sides: 1,
};

const fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn world(rows: &[&str], player: Point) -> World<'static> {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    let catalog = CATALOG.get_or_init(|| {
        Catalog::from_json(
            r##"[
              {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":"TRANSPARENT"},
              {"type":"terrain","id":"water","copy-from":"floor","move_cost":5},
              {"type":"terrain","id":"wall","name":"wall","symbol":"#","move_cost":0},
              {"type":"terrain","id":"window","copy-from":"wall","flags":"TRANSPARENT"},
              {"type":"terrain","id":"shut","copy-from":"wall","open":"open"},
              {"type":"terrain","id":"open","copy-from":"floor","close":"shut"}
            ]"##,
        )
        .unwrap()
    });
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":rows, "fill_ter":"floor",
        "terrain":{"#":"wall", "w":"window", "+":"shut", "'":"open", "~":"water"}
    }))
    .unwrap();
    World::new(spec.build(catalog).unwrap(), player).unwrap()
}

/// Reject invalid stats, blocked terrain, duplicate actors and squares outside the world.
#[test]
fn spawn_checks_both_occupancy_and_stats() {
    let mut w = world(&["..#."], p(0, 0));
    w.spawn_zombie(p(1, 0), BASIC).unwrap();
    for x in [0, 1, 2, 4] {
        assert!(w.spawn_zombie(p(x, 0), BASIC).is_err());
    }
    for stats in [
        ZombieStats { speed: 0, ..BASIC },
        ZombieStats { hp: 0, ..BASIC },
        ZombieStats {
            attack_cost: 0,
            ..BASIC
        },
        ZombieStats {
            vision_night: 0,
            ..BASIC
        },
        ZombieStats {
            melee_dice: 0,
            ..BASIC
        },
        ZombieStats {
            melee_dice_sides: 0,
            ..BASIC
        },
    ] {
        assert!(w.spawn_zombie(p(3, 0), stats).is_err());
    }
    assert_eq!(w.zombies().len(), 1);
    assert_eq!(w.elapsed_moves(), 0);
}

/// The first hit leaves a survivor who can retaliate. The killing blow never also walks.
#[test]
fn strike_resolves_before_retaliation_and_clamps_damage() {
    let mut w = world(&[".."], p(0, 0));
    w.spawn_zombie(p(1, 0), ZombieStats { hp: 51, ..BASIC })
        .unwrap();
    assert_eq!(w.apply(Step(East)), Outcome::Hit);
    assert_eq!((w.damage_dealt(), w.damage_taken()), (40, 1));
    assert_eq!((w.zombies()[0].hp, w.kills()), (11, 0));
    assert_eq!(w.apply(Step(West)), Outcome::Blocked);
    assert_eq!((w.damage_dealt(), w.damage_taken()), (0, 0));
    assert_eq!(w.elapsed_moves(), 100);
    assert_eq!(w.apply(Step(East)), Outcome::Killed);
    assert_eq!((w.damage_dealt(), w.damage_taken()), (11, 0));
    assert_eq!((w.hp(), w.kills(), w.elapsed_moves()), (99, 1, 200));
    assert!(w.zombies().is_empty());
    assert_eq!(w.player(), p(0, 0));
    assert_eq!(w.apply(Step(East)), Outcome::Moved);
    assert_eq!((w.player(), w.elapsed_moves()), (p(1, 0), 300));
}

/// Speeds above and below 100 earn independent budgets and can produce several attacks per turn.
#[test]
fn monsters_share_elapsed_time_but_keep_their_own_credit() {
    let mut w = world(&["..."], p(1, 0));
    w.spawn_zombie(p(0, 0), ZombieStats { speed: 70, ..BASIC })
        .unwrap();
    w.spawn_zombie(
        p(2, 0),
        ZombieStats {
            speed: 200,
            ..BASIC
        },
    )
    .unwrap();
    for expected in [2, 3, 3, 2, 3, 3, 2, 3, 3, 3] {
        w.apply(Wait);
        assert_eq!(w.damage_taken(), expected);
    }
    assert_eq!((w.hp(), w.elapsed_moves()), (73, 1000));
}

/// Each diagonal gives a speed-64 enemy 90.88 moves. Rounding each action would lose one hit.
#[test]
fn fractional_move_credit_survives_diagonal_steps() {
    let mut w = world(&["..", ".."], p(0, 0));
    w.spawn_zombie(p(1, 0), ZombieStats { speed: 64, ..BASIC })
        .unwrap();
    for i in 0..21 {
        let dir = if i % 2 == 0 { SouthEast } else { NorthWest };
        assert_eq!(w.apply(Step(dir)), Outcome::Moved);
    }
    assert_eq!(w.elapsed_moves(), 21 * 142);
    assert_eq!(w.hp(), 81);
}

/// A closed door blocks detection. Opening it cannot release stored turns or crush its occupant.
#[test]
fn idle_actors_do_not_bank_time_and_cannot_be_shut_in_doors() {
    let mut w = world(&[".+."], p(0, 0));
    w.spawn_zombie(p(2, 0), BASIC).unwrap();
    for _ in 0..20 {
        w.apply(Wait);
    }
    assert_eq!(w.zombies()[0].position, p(2, 0));
    assert_eq!(w.map().at(p(1, 0)).unwrap().terrain.id, "shut");
    assert_eq!(w.apply(Open(East)), Outcome::Opened);
    assert_eq!(w.zombies()[0].position, p(1, 0));
    for action in [Close(East), Open(East)] {
        assert_eq!(w.apply(action), Outcome::Blocked);
        assert_eq!(w.map().at(p(1, 0)).unwrap().terrain.id, "open");
    }
    assert_eq!((w.hp(), w.elapsed_moves()), (PLAYER_MAX_HP, 2100));
    w.apply(Wait);
    assert_eq!(w.damage_taken(), 1);
}

/// The zombie sees through glass, but must pay for a diagonal step around the window.
#[test]
fn pursuit_pays_terrain_and_diagonal_costs() {
    let mut w = world(&[".w.", "..."], p(0, 0));
    w.spawn_zombie(p(2, 0), BASIC).unwrap();
    let mut square = w.clone();
    square.distance = Distance::Square;
    square.apply(Wait);
    assert_eq!(square.zombies()[0].position, p(1, 1));
    w.apply(Wait);
    assert_eq!(w.zombies()[0].position, p(2, 0));
    w.apply(Wait);
    assert_eq!(w.zombies()[0].position, p(1, 1));
    assert_eq!(w.damage_taken(), 0);
    w.apply(Wait);
    assert_eq!(w.damage_taken(), 1);

    let mut slow = world(&[".~."], p(0, 0));
    slow.spawn_zombie(
        p(2, 0),
        ZombieStats {
            speed: 170,
            ..BASIC
        },
    )
    .unwrap();
    slow.apply(Wait);
    assert_eq!(slow.zombies()[0].position, p(2, 0));
    slow.apply(Wait);
    assert_eq!(slow.zombies()[0].position, p(1, 0));
    assert_eq!(slow.damage_taken(), 1);
}

/// Once the player outruns sight, a slow pursuer follows its last observation for five seconds.
#[test]
fn tracking_expires_outside_night_vision() {
    let mut w = world(&[".........."], p(3, 0));
    w.spawn_zombie(p(0, 0), ZombieStats { speed: 50, ..BASIC })
        .unwrap();
    w.apply(Wait);
    for _ in 0..6 {
        w.apply(Step(East));
    }
    assert_eq!(w.player(), p(9, 0));
    assert_eq!(w.zombies()[0].position, p(3, 0));
    for _ in 0..10 {
        w.apply(Wait);
    }
    assert_eq!(w.zombies()[0].position, p(3, 0));
    assert_eq!(w.hp(), PLAYER_MAX_HP);
}

/// A narrow hall lets only one adjacent zombie attack. A dead actor vacates its square immediately.
#[test]
fn monsters_cannot_stack_or_walk_through_the_leader() {
    let mut w = world(&["...."], p(0, 0));
    for x in [2, 3] {
        w.spawn_zombie(p(x, 0), BASIC).unwrap();
    }
    for _ in 0..4 {
        w.apply(Wait);
        assert_eq!(w.zombies()[0].position, p(1, 0));
        assert_eq!(w.zombies()[1].position, p(2, 0));
    }
    assert_eq!(w.hp(), 97);
    assert_eq!(w.apply(Step(East)), Outcome::Hit);
    assert_eq!(w.apply(Step(East)), Outcome::Killed);
    assert_eq!(w.zombies().len(), 1);
    assert_eq!(w.damage_taken(), 0);
    assert_eq!(w.zombies()[0].position, p(1, 0));
}

/// Random melee follows the world's seed. Cloning and previewing a route consume no live rolls.
#[test]
fn replay_preserves_dice_stream_and_navigation_is_isolated() {
    let mut w = world(&[".."], p(0, 0));
    w.spawn_zombie(
        p(1, 0),
        ZombieStats {
            melee_dice: 3,
            melee_dice_sides: 3,
            ..BASIC
        },
    )
    .unwrap();
    w.seed_combat(42);
    let mut other = w.clone();
    other.seed_combat(43);
    let mut preview = w.navigation_copy();
    assert!(preview.zombies().is_empty());
    assert_eq!(preview.apply(Step(East)), Outcome::Moved);
    assert_eq!(w.player(), p(0, 0));
    assert_eq!(w.elapsed_moves(), 0);
    let rolls = |w: &mut World| {
        std::array::from_fn::<_, 6, _>(|_| {
            w.apply(Wait);
            w.damage_taken()
        })
    };
    assert_eq!(rolls(&mut w.clone()), [5, 4, 7, 8, 8, 7]);
    assert_eq!(rolls(&mut w), [5, 4, 7, 8, 8, 7]);
    assert_eq!(rolls(&mut other), [5, 7, 3, 5, 5, 7]);
}

/// Stop resolving the remaining actors when a lethal hit lands. Ignore all subsequent actions.
#[test]
fn lethal_damage_caps_at_remaining_hp_and_freezes_the_world() {
    let mut w = world(&["...."], p(1, 0));
    w.spawn_zombie(
        p(0, 0),
        ZombieStats {
            melee_dice: 125,
            ..BASIC
        },
    )
    .unwrap();
    w.spawn_zombie(p(3, 0), BASIC).unwrap();
    w.apply(Wait);
    assert_eq!((w.hp(), w.damage_taken()), (0, PLAYER_MAX_HP));
    let before = w.zombies().to_vec();
    assert_eq!(before[1].position, p(3, 0));
    for action in [Wait, Step(West), Step(East)] {
        assert_eq!(w.apply(action), Outcome::Blocked);
        assert_eq!(w.zombies(), before);
        assert_eq!((w.player(), w.elapsed_moves(), w.hp()), (p(1, 0), 100, 0));
    }
}

/// One action on slow terrain can give a fast actor several attacks and leave partial credit.
#[test]
fn slow_player_steps_advance_every_enemy_turn() {
    let mut w = world(&[".~", ".."], p(0, 0));
    w.spawn_zombie(
        p(0, 1),
        ZombieStats {
            speed: 200,
            ..BASIC
        },
    )
    .unwrap();
    assert_eq!(w.apply(Step(East)), Outcome::Moved);
    assert_eq!((w.elapsed_moves(), w.damage_taken()), (175, 3));
    assert_eq!(w.apply(Step(West)), Outcome::Moved);
    assert_eq!((w.elapsed_moves(), w.damage_taken()), (350, 4));
}

/// During a 175-point step, the second zombie moves before the first can land its lethal second hit.
#[test]
fn slow_steps_interleave_monster_actions_before_death() {
    let mut w = world(&[".~..", "...."], p(0, 0));
    w.spawn_zombie(
        p(0, 1),
        ZombieStats {
            speed: 150,
            melee_dice: 50,
            ..BASIC
        },
    )
    .unwrap();
    w.spawn_zombie(p(3, 0), BASIC).unwrap();
    assert_eq!(w.apply(Step(East)), Outcome::Moved);
    assert_eq!((w.hp(), w.elapsed_moves()), (0, 175));
    assert_eq!(w.zombies()[1].position, p(2, 0));
}

/// An opaque obstacle hides the player even when a route around it is available.
#[test]
fn vision_requires_an_unobstructed_line() {
    let mut w = world(&[".#.", "..."], p(0, 0));
    w.spawn_zombie(p(2, 0), BASIC).unwrap();
    for _ in 0..3 {
        w.apply(Wait);
        assert_eq!(w.zombies()[0].position, p(2, 0));
    }
    w.apply(Step(SouthEast));
    assert_eq!(w.damage_taken(), 1);
}

/// After the player outruns its sight, the pursuer stops on the last observed square.
#[test]
fn losing_sight_does_not_reveal_the_players_new_position() {
    let mut w = world(&["........"], p(2, 0));
    w.spawn_zombie(
        p(0, 0),
        ZombieStats {
            speed: 50,
            vision_night: 2,
            ..BASIC
        },
    )
    .unwrap();
    w.apply(Wait);
    for _ in 0..5 {
        w.apply(Step(East));
    }
    assert_eq!(w.player(), p(7, 0));
    assert_eq!(w.zombies()[0].position, p(3, 0));
    for _ in 0..8 {
        w.apply(Wait);
    }
    assert_eq!(w.zombies()[0].position, p(3, 0));
}
