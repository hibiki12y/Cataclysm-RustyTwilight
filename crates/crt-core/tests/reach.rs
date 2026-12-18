//! Directional attacks use the equipped weapon's range and leave walking to Step.

use std::sync::OnceLock;

use crt_core::{
    Action::{Reach, Step, ToggleGear},
    Catalog, Direction,
    Direction::{East, North},
    Item::{Bat, Cudgel, Flail},
    MapSpec, Outcome, Point, World, ZombieStats,
};
use serde_json::json;

const GUARD: ZombieStats = ZombieStats {
    hp: 80,
    speed: 100,
    attack_cost: 100,
    vision_night: 4,
    melee_dice: 3,
    melee_dice_sides: 1,
};

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn armed(rows: &[&str], position: Point) -> World<'static> {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    let data = CATALOG.get_or_init(|| {
        Catalog::from_json(
            r#"[
                {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":"TRANSPARENT"},
                {"type":"terrain","id":"window","copy-from":"floor","move_cost":0},
                {"type":"terrain","id":"opaque","name":"opaque","symbol":"o","move_cost":2},
                {"type":"terrain","id":"door","copy-from":"opaque","move_cost":0,"open":"floor"},
                {"type":"furniture","id":"cabinet","name":"cabinet","symbol":"c","move_cost_mod":-1,"flags":"TRANSPARENT"},
                {"type":"GENERIC","id":"bat","bashing":26},
                {"type":"GENERIC","id":"cudgel","bashing":8,"flags":["REACH_ATTACK","REACH3"]},
                {"type":"GENERIC","id":"2h_flail_wood","bashing":30,"weight":"1600 g","volume":"1850 ml","flags":["REACH_ATTACK"]}
            ]"#,
        )
        .unwrap()
    });
    let map: MapSpec = serde_json::from_value(json!({
        "rows":rows, "fill_ter":"floor", "terrain":{"w":"window","o":"opaque","+":"door"},
        "furniture":{"c":"cabinet"}
    }))
    .unwrap();
    let start = position.neighbor(Direction::West).unwrap();
    let mut w = World::new(map.build(data).unwrap(), start).unwrap();
    for item in [Flail, Bat, Cudgel] {
        w.place_item(position, item, 1).unwrap();
    }
    assert_eq!(w.apply(Step(East)), Outcome::Moved);
    assert_eq!(w.apply(ToggleGear(Flail)), Outcome::Wielded(Flail));
    w
}

/// The second square is in range in every direction, including the four diagonals.
#[test]
fn flail_strikes_at_two_squares_without_moving() {
    let center = p(3, 3);
    let original = armed(&["......."; 7], center);
    assert_eq!(original.reach(), 2);
    for direction in Direction::ALL {
        let mut w = original.clone();
        let target = center
            .neighbor(direction)
            .unwrap()
            .neighbor(direction)
            .unwrap();
        w.spawn_zombie(target, GUARD).unwrap();
        assert_eq!(w.apply(Reach(direction)), Outcome::Hit);
        assert_eq!(w.zombies()[0].hp, 10);
        assert_eq!((w.player(), w.elapsed_moves(), w.hp()), (center, 320, 100));
        assert_eq!(w.apply(Reach(direction)), Outcome::Killed);
        assert_eq!(
            (w.damage_dealt(), w.kills(), w.elapsed_moves()),
            (10, 1, 440)
        );
    }
}

/// An adjacent guard intercepts the swing even if the farther guard was spawned first.
/// The survivor takes one retaliation, then steps into the cleared square as usual.
#[test]
fn the_nearest_guard_intercepts_and_walking_stays_distinct() {
    let mut w = armed(&["...."], p(1, 0));
    w.spawn_zombie(p(3, 0), ZombieStats { speed: 1, ..GUARD })
        .unwrap();
    w.spawn_zombie(p(2, 0), GUARD).unwrap();
    assert_eq!(w.apply(Reach(East)), Outcome::Hit);
    assert_eq!((w.zombies()[0].hp, w.zombies()[1].hp), (80, 10));
    assert_eq!(w.damage_taken(), 3);
    assert_eq!(w.apply(Reach(East)), Outcome::Killed);
    assert_eq!(w.apply(Step(East)), Outcome::Moved);
    assert_eq!(w.player(), p(2, 0));
    assert_eq!(w.zombies()[0].hp, 80);
}

/// A transparent barrier, opaque path, closed door and blocking furniture all stop a
/// swing without opening the door, charging time or giving an adjacent enemy a turn.
#[test]
fn barriers_and_empty_rays_are_free() {
    for row in ["..w.", "..o.", "..+.", "..c."] {
        let mut w = armed(&[row], p(1, 0));
        w.spawn_zombie(p(3, 0), GUARD).unwrap();
        w.spawn_zombie(p(0, 0), GUARD).unwrap();
        for dir in [East, North] {
            assert_eq!(w.apply(Reach(dir)), Outcome::NoTarget, "{row}");
            assert_eq!(
                (w.hp(), w.elapsed_moves(), w.last_target()),
                (100, 200, None)
            );
        }
        if row == "..+." {
            assert_eq!(w.apply(Step(East)), Outcome::Opened);
        }
    }
}

/// A passable opaque door hides a guard behind it, but a guard on its own square is visible.
#[test]
fn opaque_destination_can_be_struck() {
    let mut w = armed(&["...o"], p(1, 0));
    let target = p(3, 0);
    w.spawn_zombie(target, GUARD).unwrap();
    assert!(w.map().sees(w.player(), target));
    assert_eq!(w.apply(Reach(East)), Outcome::Hit);
    assert_eq!(w.zombies()[0].hp, 10);
}

/// Switching gear changes the limit immediately, including the three-tile flag.
/// The adjacent guard still requires a normal bump with a short weapon or bare hands.
#[test]
fn a_reach_command_requires_a_long_weapon_and_a_target_in_range() {
    let mut w = armed(&["....."], p(1, 0));
    w.spawn_zombie(p(4, 0), ZombieStats { speed: 1, ..GUARD })
        .unwrap();
    assert_eq!(w.apply(Reach(East)), Outcome::NoTarget);
    assert_eq!(w.elapsed_moves(), 200);
    w.apply(ToggleGear(Cudgel));
    assert_eq!(w.reach(), 3);
    assert_eq!(w.apply(Reach(East)), Outcome::Hit);
    assert_eq!(w.zombies()[0].hp, 32);
    w.spawn_zombie(p(2, 0), GUARD).unwrap();
    for _ in 0..2 {
        w.apply(ToggleGear(Bat));
        assert_eq!(w.reach(), 1);
        let elapsed = w.elapsed_moves();
        assert_eq!(w.apply(Reach(East)), Outcome::NoTarget);
        assert_eq!(w.elapsed_moves(), elapsed);
        assert_eq!((w.last_target(), w.damage_dealt()), (None, 0));
    }
    assert_eq!(w.apply(Step(East)), Outcome::Hit);
    assert_eq!(w.zombies()[1].hp, 40);
}
