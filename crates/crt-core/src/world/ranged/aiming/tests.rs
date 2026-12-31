use super::*;
use crate::{catalog::checkout::data, Cell, Map, Survivor, Wave, ZombieStats};

const TARGET: Point = Point { x: 11, y: 3 };

fn range() -> World<'static> {
    let data = data();
    let floor = Cell {
        terrain: data.terrain("t_floor").unwrap(),
        furniture: None,
    };
    let mut w = World::new(
        Map::from_cells(data, 16, 7, vec![floor; 112]),
        Point { x: 1, y: 3 },
    )
    .unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.seed_combat(42);
    for item in ["glock_19", "glockmag", "9mm"] {
        w.give_starting_item(data.item_kind(item).unwrap()).unwrap();
    }
    w.wield_starting_item(1).unwrap();
    w.spawn_zombie(
        TARGET,
        ZombieStats {
            hp: 1000,
            speed: 1,
            vision_night: 1,
            melee_dice: 1,
            melee_dice_sides: 1,
            attack_cost: 100,
        },
    )
    .unwrap();
    assert_eq!(w.apply(Action::Reload), Outcome::Reloaded);
    w
}

/// Compare BN's three stops with the recoil of the actual shot. More aim
/// must cost more time, and each choice must still fire just one round.
#[test]
fn each_sight_threshold_spends_its_own_time_and_fires_once() {
    let start = range();
    assert_eq!(
        start.shot_aims(),
        [ShotAim::Regular, ShotAim::Careful, ShotAim::Precise]
    );
    let shot = start.shot(TARGET).unwrap();
    let kick = shot.stats.recoil;
    let sight = u32::from(start.aimed_gun().unwrap().sight_dispersion) + 14;
    let mut previous = u64::from(start.elapsed_cost(shot.preview.move_cost));
    let mut recoil = 3000;
    for (aim, stop) in [
        (ShotAim::Regular, sight + (3000 - sight) / 10),
        (ShotAim::Careful, sight + (3000 - sight) / 20),
        (ShotAim::Precise, sight),
    ] {
        let mut w = start.clone();
        assert_eq!(
            w.apply(Action::AimedShot {
                target: TARGET,
                aim
            }),
            Outcome::Fired
        );
        assert_eq!(w.wielded_ranged().unwrap().rounds, 14);
        assert_eq!(w.ranged_report().unwrap().target, TARGET);
        let cost = w.elapsed_moves() - start.elapsed_moves();
        let before_kick = w.recoil() - kick;
        assert!(
            cost > previous && before_kick < recoil,
            "{aim:?} {cost} {before_kick}"
        );
        assert!((sight..=stop).contains(&before_kick));
        previous = cost;
        recoil = before_kick;
    }
    assert_eq!(recoil, sight);
}

/// An empty nearby square is as wide as the tile, making every threshold
/// ready at the same time. A settled sight adds no extra aim moves.
#[test]
fn tile_cap_and_an_already_steady_sight_short_circuit_aim() {
    let start = range();
    let tile = Point { x: 2, y: 3 };
    let mut costs = Vec::new();
    for aim in start.shot_aims() {
        let mut w = start.clone();
        assert_eq!(
            w.apply(Action::AimedShot { target: tile, aim }),
            Outcome::Fired
        );
        costs.push(w.elapsed_moves() - start.elapsed_moves());
    }
    assert_eq!(costs, [costs[0]; 3]);
    let mut w = start;
    while w.shot_preview(TARGET).unwrap().aim_cost > 0 {
        assert_eq!(w.apply(Action::Aim(TARGET)), Outcome::Aimed);
    }
    let expected = w.elapsed_cost(w.shot_preview(TARGET).unwrap().move_cost);
    let before = w.elapsed_moves();
    assert_eq!(
        w.apply(Action::AimedShot {
            target: TARGET,
            aim: ShotAim::Precise
        }),
        Outcome::Fired
    );
    assert_eq!(w.elapsed_moves() - before, u64::from(expected));
}

/// Losing a tracked creature cannot target its replacement. Follow the same
/// spawn to a different tile, then remove it and check both target kinds.
#[test]
fn tracking_uses_the_original_actor_and_not_a_replacement() {
    let mut w = range();
    let other = Point { x: 10, y: 4 };
    let tracked = w.aim_focus(TARGET);
    assert!(matches!(tracked, Focus::Monster(_)));
    let square = w.aim_focus(other);
    w.zombies[0].position = other;
    assert_eq!(w.follow_aim(tracked), Some(other));
    assert_eq!(w.follow_aim(square), None);
    w.spawn_enemy(TARGET, crate::ZombieKind::Basic).unwrap();
    w.zombies[0].hp = 0;
    assert_eq!(w.follow_aim(tracked), None);
}

/// Refuse the shot before any time passes when its initial target is invalid
/// or its magazine is missing. Duplicate sight thresholds have no extra keys.
#[test]
fn impossible_shots_never_pay_for_aim_or_discharge() {
    let mut w = range();
    let before = w.elapsed_moves();
    assert_eq!(
        w.apply(Action::AimedShot {
            target: w.player(),
            aim: ShotAim::Careful
        }),
        Outcome::OutOfRange
    );
    assert_eq!(w.elapsed_moves(), before);
    assert_eq!(w.wielded_ranged().unwrap().rounds, 15);
    assert_eq!(w.apply(Action::Unload), Outcome::Unloaded);
    let before = w.elapsed_moves();
    assert_eq!(
        w.apply(Action::AimedShot {
            target: TARGET,
            aim: ShotAim::Precise
        }),
        Outcome::NoMagazine
    );
    assert_eq!(w.elapsed_moves(), before);
    assert!(w.ranged_report().is_none());
    assert_eq!(
        thresholds(2999.).collect::<Vec<_>>(),
        [(ShotAim::Regular, 2999.)]
    );
    assert_eq!(
        thresholds(2990.).collect::<Vec<_>>(),
        [(ShotAim::Regular, 2991.), (ShotAim::Careful, 2990.)]
    );
}
