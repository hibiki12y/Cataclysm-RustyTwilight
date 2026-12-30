//! The starter of a scooter and work on a bicycle, beside an enemy that never
//! moves. Before, both ran to their end whatever came.
use super::{
    books::{cemetery, ignore_all, watch},
    *,
};

/// A vehicle in the cemetery, on the first square where `ready` can use it.
fn parked<T>(
    rules: CampaignRules,
    kind: &str,
    ready: impl Fn(&mut World<'static>, u32) -> Option<T>,
) -> (Session<'static>, u32, T) {
    let mut game = cemetery(rules);
    let world = &mut game.mission.world;
    let here = world.player();
    let near = |v: u16| v.saturating_sub(3)..=v + 3;
    let squares = near(here.y).flat_map(|y| near(here.x).map(move |x| Point { x, y }));
    for at in squares {
        for facing in [Direction::East, Direction::South] {
            let mut trial = world.clone();
            let Ok(id) = trial.spawn_vehicle(kind, at, facing, 100) else {
                continue;
            };
            if let Some(found) = ready(&mut trial, id) {
                *world = trial;
                watch(world);
                return (game, id, found);
            }
        }
    }
    panic!("no place for a {kind}");
}

fn keys(table: &mut Table, game: &mut Session<'static>, keys: &str) {
    for key in keys.chars() {
        table.press(Input::Char(key), game);
    }
}

/// The open question with its verb, which its save keeps as it is.
fn asks(game: &Session, en: &str, ko: &str) {
    let asked = [Language::En, Language::Ko].map(|language| title(game, language));
    let [Some(asked), Some(korean)] = asked else {
        panic!("no question");
    };
    assert!(asked.ends_with(&format!(" Stop {en}?")), "{asked}");
    assert!(
        korean.ends_with(&format!(" {ko}(을)를 멈춥니까?")),
        "{korean}"
    );
    check_frames(game, |language| title(game, language).into_iter().collect());
    let open = &game.scenario_controls.interrupted;
    let text = serde_json::to_string(open).unwrap();
    assert_eq!(
        serde_json::from_str::<Option<Interruption>>(&text).unwrap(),
        *open
    );
}

/// What: the starter asks, and Ignore starts the engine.
/// Why: the player could not break off when an enemy came.
/// How: turn the key of a scooter beside an enemy.
#[test]
fn a_disturbed_starter_asks() {
    use crt_core::vehicles::VehicleAction;
    let (mut game, id, ()) = parked(Default::default(), "scooter", |world, id| {
        world.vehicle_action(id, VehicleAction::Board).ok()?;
        let started = world.clone().vehicle_action(id, VehicleAction::Start);
        started.ok().map(drop)
    });
    let mut table = Table::new(&game);
    keys(&mut table, &mut game, "$e");
    asks(&game, "trying to start the vehicle", "시동걸기");
    ignore_all(&mut table, &mut game);
    assert!(game.mission.world.vehicle(id).unwrap().engine_on);
    let report = game.mission.vehicle_report().unwrap();
    assert_eq!(report.ignition, Some(crt_core::vehicles::Start::Started));
}

/// What: work on a part asks. Yes leaves it for later, and the same choice
/// goes on with it.
/// Why: BN's work on a vehicle asks and stays in the backlog.
/// How: take the horn off a bicycle, answer Yes, and choose it again.
#[test]
fn work_on_a_part_asks_and_waits() {
    let horn = |world: &World, id| {
        let parts = &world.vehicle(id).unwrap().parts;
        parts.iter().position(|part| part.part == "horn_bicycle")
    };
    let (mut game, id, row) = parked(Default::default(), "bicycle", |world, id| {
        let here = world.player();
        for tool in ["wrench", "screwdriver", "hammer"] {
            let kind = world.map().catalog().item_kind(tool).unwrap();
            world.give_starting_item(kind).ok()?;
        }
        let index = horn(world, id)?;
        let part = world.vehicle(id)?.parts[index].offset;
        let at = world.vehicle(id)?.position(part)?;
        let near = here.x.abs_diff(at.x).max(here.y.abs_diff(at.y)) == 1;
        near.then_some(index + 1)
    });
    let take_off = format!("$x{row}.");
    let mut table = Table::new(&game);
    keys(&mut table, &mut game, &take_off);
    asks(&game, "interacting with the vehicle", "차량과 상호작용하기");
    table.press(Input::Char('y'), &mut game);
    assert!(title(&game, Language::En).is_none());
    assert!(horn(&game.mission.world, id).is_some());

    keys(&mut table, &mut game, &take_off);
    ignore_all(&mut table, &mut game);
    assert!(horn(&game.mission.world, id).is_none());
    assert!(!game.mission.vehicle_report().unwrap().interrupted);
}

/// What: a game of 0.211.0 starts the scooter without a question.
/// Why: a started game keeps its rules.
/// How: turn the same key under those rules.
#[test]
fn an_older_game_starts_without_a_question() {
    use crt_core::vehicles::VehicleAction;
    let rules = CampaignRules::Wave(Wave::of_release("0.211.0").unwrap());
    let (mut game, id, ()) = parked(rules, "scooter", |world, id| {
        world
            .vehicle_action(id, VehicleAction::Board)
            .ok()
            .map(drop)
    });
    let mut table = Table::new(&game);
    keys(&mut table, &mut game, "$e");
    assert_eq!(title(&game, Language::En), None);
    assert!(game.mission.world.vehicle(id).unwrap().engine_on);
}
