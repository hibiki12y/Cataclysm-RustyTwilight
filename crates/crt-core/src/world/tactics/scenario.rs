use super::*;
use crate::{
    catalog::checkout::checkout, overmap::ScenarioStart, Direction, Outcome, Survivor, Wave,
};
use std::collections::BTreeSet;

/// Pin the holder's next attack outside the turn under test. A successful
/// pause can then be distinguished from the zombie simply grabbing again.
fn held(x: u16) -> Result<World<'static>> {
    let (data, maps) = checkout();
    let (mut world, _) = World::new_scenario(
        data,
        maps,
        ScenarioStart {
            seed: 42,
            location: data
                .character_catalog()?
                .start_location("sloc_shelter")
                .unwrap(),
            bordered: false,
            map_extra: None,
            survivor: Survivor::new(data),
            wave: Wave::CURRENT,
        },
    )?;
    world.clear_starting_monsters(world.player())?;
    world.enable_injuries()?;
    world.enable_combat()?;
    world.enable_monster_tactics()?;
    world.player = Point { x, y: 60 };
    let holder = world.spawn_native_monster(Point { x: x - 1, y: 60 }, "mon_zombie", false)?;
    world.zombies[holder].timers.holding_until = 5 * SECOND;
    world.zombies[holder].timers.stunned_until = 3 * SECOND;
    assert!(world.grabbed());
    Ok(world)
}

/// Compare the same grip rolls for wait and movement. A failed roll uses
/// one turn, while a successful one allows a full step on that turn.
#[test]
fn scenario_wait_and_steps_attempt_escape() -> Result<()> {
    let mut game = held(118)?;
    let origin = game.player();
    let mut results = BTreeSet::new();
    for seed in 0..64 {
        game.tactics.as_mut().unwrap().rolls = Random(seed);
        let mut wait = game.clone();
        let mut walk = game.clone();
        assert_eq!(wait.apply(Action::Wait), Outcome::Waited);
        assert_eq!(wait.elapsed_moves(), SECOND);
        let outcome = walk.apply(Action::Step(Direction::East));
        if wait.grabbed() {
            assert_eq!(outcome, Outcome::Waited);
            assert_eq!(walk.player(), origin);
            assert_eq!(walk.elapsed_moves(), SECOND);
        } else {
            assert_eq!(outcome, Outcome::Moved);
            assert_eq!(Some(walk.player()), origin.neighbor(Direction::East));
        }
        results.insert(wait.grabbed());
        if results.len() == 2 {
            break;
        }
    }
    assert_eq!(results.len(), 2);
    let attack = game.apply(Action::Step(Direction::West));
    assert!(matches!(
        attack,
        Outcome::Hit | Outcome::Killed | Outcome::Missed
    ));
    Ok(())
}

/// An unsuccessful step across the eastern edge consumes a turn without
/// creating a destination. A passing roll leaves travel to charge the step.
#[test]
fn scenario_grip_is_checked_before_crossing_the_border() -> Result<()> {
    let game = held(119)?;
    let mut results = BTreeSet::new();
    for seed in 0..64 {
        let mut step = game.clone();
        step.tactics.as_mut().unwrap().rolls = Random(seed);
        let stopped = step.struggle_before_crossing(Direction::East);
        assert_eq!(step.visited_zones().count(), 1);
        assert_eq!(step.player(), game.player());
        assert_eq!(step.grabbed(), stopped);
        assert_eq!(step.elapsed_moves(), if stopped { SECOND } else { 0 });
        results.insert(stopped);
        if results.len() == 2 {
            break;
        }
    }
    assert_eq!(results.len(), 2);
    Ok(())
}
