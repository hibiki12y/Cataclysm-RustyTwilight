//! Check player-only movement costs, run transitions and navigation forecasts.

use crt_core::{
    Action::{Close, Step, ToggleRun, Wait},
    Catalog,
    Direction::{East, North, NorthEast, SouthEast, West},
    Distance, MapSpec, Outcome, Point, Survivor, World, ZombieStats,
};
use serde_json::json;

fn catalog(minimum: i32) -> Catalog {
    Catalog::from_json(
        &json!([
            {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":"TRANSPARENT"},
            {"type":"terrain","id":"rough","name":"rough","symbol":"~","move_cost":7},
            {"type":"terrain","id":"closed","name":"closed","symbol":"+","move_cost":0,"open":"open"},
            {"type":"terrain","id":"open","name":"open","symbol":"'","move_cost":2,"close":"closed"},
            {"type":"EXTERNAL_OPTION","name":"MIN_MOVE_COST","stype":"int","value":minimum}
        ])
        .to_string(),
    )
    .unwrap()
}

fn plain_world<'a>(data: &'a Catalog, rows: &[&str]) -> World<'a> {
    let map: MapSpec = serde_json::from_value(json!({
        "rows":rows, "fill_ter":"floor", "terrain":{"+":"closed","~":"rough"}
    }))
    .unwrap();
    World::new(map.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap()
}

fn world<'a>(data: &'a Catalog, rows: &[&str], stamina: u32) -> World<'a> {
    let mut w = plain_world(data, rows);
    w.set_survivor(Survivor {
        stamina,
        ..Survivor::new(data)
    })
    .unwrap();
    w
}

fn stamina(w: &World<'_>) -> u32 {
    w.survivor().unwrap().stamina
}

const GUARD: ZombieStats = ZombieStats {
    hp: 80,
    speed: 100,
    vision_night: 4,
    melee_dice: 1,
    melee_dice_sides: 1,
    attack_cost: 100,
};

/// Crossing 10% requires an actual recovery turn. Neither toggle consumes moves,
/// and a rejected toggle cannot grant recovery or advance a nearby guard.
#[test]
fn only_rested_survivors_can_start_running() {
    let data = catalog(20);
    let mut w = world(&data, &[".."], 1000);
    w.spawn_zombie(Point { x: 1, y: 0 }, GUARD).unwrap();
    assert!(!w.can_run());
    assert_eq!(w.apply(ToggleRun), Outcome::TooTired);
    assert!(!w.is_running());
    assert_eq!((w.elapsed_moves(), stamina(&w), w.hp()), (0, 1000, 100));
    assert_eq!(w.apply(Wait), Outcome::Waited);
    assert!(w.can_run());
    assert_eq!(w.apply(ToggleRun), Outcome::Running);
    assert!(w.is_running());
    assert_eq!(w.apply(Step(North)), Outcome::Blocked);
    assert!(w.is_running());
    assert_eq!(w.apply(ToggleRun), Outcome::Walking);
    assert!(!w.is_running() && !w.stopped_running());
    assert_eq!((w.elapsed_moves(), stamina(&w), w.hp()), (100, 1020, 99));
}

/// A survivor with exactly 1,000 points after the second step stops before
/// recovering 20 points. One more starting point keeps the survivor running.
#[test]
fn running_ends_before_regeneration_and_never_resumes_automatically() {
    let data = catalog(20);
    for (initial, expected, running) in [(1116, 1020, false), (1117, 1021, true)] {
        let mut w = world(&data, &[".."], initial);
        assert_eq!(w.apply(ToggleRun), Outcome::Running);
        assert_eq!(w.apply(Step(East)), Outcome::Moved);
        assert_eq!(w.elapsed_moves(), 50);
        assert!(w.is_running() && !w.stopped_running());
        assert_eq!(w.apply(Step(West)), Outcome::Moved);
        assert_eq!((w.elapsed_moves(), stamina(&w)), (100, expected));
        assert!(w.can_run());
        assert_eq!(w.is_running(), running);
        assert_eq!(w.stopped_running(), !running);
        w.apply(Wait);
        assert_eq!(w.is_running(), running);
        assert!(!w.stopped_running());
    }
}

/// Use the same terrain in all three cases to isolate player rounding, run
/// speed and the square-distance option. Only the walk earns a recovery tick.
#[test]
fn diagonal_speed_and_burn_follow_the_paid_duration() {
    let data = catalog(20);
    for (distance, running, moves, left) in [
        (Distance::Circular, false, 141, 9999),
        (Distance::Circular, true, 70, 9853),
        (Distance::Square, true, 50, 9895),
    ] {
        let mut w = world(&data, &["..", ".."], 10_000);
        w.distance = distance;
        if running {
            w.apply(ToggleRun);
        }
        assert_eq!(w.apply(Step(SouthEast)), Outcome::Moved);
        assert_eq!((w.elapsed_moves(), stamina(&w)), (moves, left));
    }
    let mut plain = plain_world(&data, &["..", ".."]);
    assert_eq!(plain.apply(ToggleRun), Outcome::Blocked);
    assert_eq!(plain.apply(Step(SouthEast)), Outcome::Moved);
    assert_eq!(plain.elapsed_moves(), 142);
}

/// A stationary melee strike can leave too little stamina to start a new run.
/// The current run ends only after stepping into the defeated guard's square.
#[test]
fn melee_uses_normal_swing_costs_during_a_run() {
    let data = catalog(20);
    let mut w = world(&data, &[".."], 1001);
    w.spawn_zombie(Point { x: 1, y: 0 }, GUARD).unwrap();
    assert_eq!(w.apply(ToggleRun), Outcome::Running);
    assert_eq!(w.apply(Step(East)), Outcome::Hit);
    assert_eq!((w.elapsed_moves(), stamina(&w)), (75, 951));
    assert!(w.is_running() && !w.can_run());
    assert_eq!(w.apply(Step(East)), Outcome::Killed);
    assert_eq!((w.elapsed_moves(), stamina(&w)), (150, 921));
    assert!(w.is_running() && !w.stopped_running());
    assert_eq!(w.apply(Step(East)), Outcome::Moved);
    assert_eq!((w.elapsed_moves(), stamina(&w)), (200, 884));
    assert!(!w.is_running() && w.stopped_running());
}

/// A guard can strike once after two quick steps. Toggling between steps
/// cannot consume leftover movement credit or give the guard an extra turn.
#[test]
fn enemy_credit_uses_actual_run_time() {
    let data = catalog(20);
    let mut w = world(&data, &["...", "..."], 10_000);
    w.spawn_zombie(Point { x: 1, y: 0 }, GUARD).unwrap();
    w.apply(ToggleRun);
    w.apply(Step(SouthEast));
    assert_eq!((w.hp(), w.elapsed_moves()), (100, 70));
    w.apply(ToggleRun);
    w.apply(ToggleRun);
    w.apply(Step(NorthEast));
    assert_eq!((w.hp(), w.elapsed_moves()), (99, 140));
}

/// The minimum applies to travel, including the normalized diagonal. A door
/// bump and manual close are always ordinary one-turn actions with no burn.
#[test]
fn minimum_move_cost_and_run_speed_do_not_change_door_actions() {
    let data = catalog(180);
    assert_eq!(data.stamina_rules().move_cost(142, true, true), 254);
    let mut w = world(&data, &[".+"], 10_000);
    let route = w.walking_route(Point { x: 1, y: 0 }).unwrap();
    assert_eq!((route.steps, route.moves), (vec![East, East], 280));
    w.apply(ToggleRun);
    assert_eq!(w.apply(Step(East)), Outcome::Opened);
    assert_eq!((w.elapsed_moves(), stamina(&w)), (100, 10_000));
    assert_eq!(w.apply(Close(East)), Outcome::Closed);
    assert_eq!((w.elapsed_moves(), stamina(&w)), (200, 10_000));
    assert_eq!(w.apply(Step(East)), Outcome::Opened);
    assert_eq!(w.apply(Step(East)), Outcome::Moved);
    assert_eq!((w.elapsed_moves(), stamina(&w)), (480, 9642));
    assert!(w.is_running());
}

/// The normal path skirts high-cost ground. Raising the minimum makes the two
/// diagonal steps more expensive than walking straight across that ground.
#[test]
fn walking_route_uses_character_costs_for_path_selection() {
    let target = Point { x: 2, y: 0 };
    for (minimum, directions, moves) in
        [(20, [SouthEast, NorthEast], 282), (300, [East, East], 600)]
    {
        let data = catalog(minimum);
        let mut w = world(&data, &[".~.", "..."], 10_000);
        let route = w.walking_route(target).unwrap();
        assert_eq!(route.steps, directions);
        assert_eq!(route.moves, moves);
        for step in route.steps {
            assert_eq!(w.apply(Step(step)), Outcome::Moved);
        }
        assert_eq!((w.elapsed_moves(), w.player()), (moves, target));
    }
}

/// A forecast keeps the half-turn already paid but ignores the live guard.
/// The simulated survivor tires on the first step and walks the second.
#[test]
fn navigation_copy_preserves_running_and_turn_remainder() {
    let data = catalog(20);
    let mut w = world(&data, &["...."], 1116);
    w.apply(ToggleRun);
    w.apply(Step(East));
    w.spawn_zombie(Point { x: 2, y: 0 }, GUARD).unwrap();
    let to = Point { x: 3, y: 0 };
    let route = w.walking_route(to).unwrap();
    assert_eq!(route.moves, 200);
    let mut trial = w.navigation_copy();
    for dir in route.steps {
        assert_eq!(trial.apply(Step(dir)), Outcome::Moved);
    }
    assert_eq!(trial.player(), to);
    assert_eq!(trial.elapsed_moves() - w.elapsed_moves(), 150);
    assert_eq!(stamina(&trial), 1032);
    assert!(!trial.is_running());
    assert!(w.is_running());
    assert_eq!(
        (w.elapsed_moves(), stamina(&w), w.zombies().len()),
        (50, 1058, 1)
    );
}
