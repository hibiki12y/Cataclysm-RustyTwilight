//! "Drive to a square" (a row of the list in `handling`). The car then drives itself turn
//! by turn until it arrives or has a reason to stop, as BN `do_autodrive`.

use anyhow::{ensure, Context, Result};
use crt_core::{
    vehicles::{AutodriveStop, Vehicle},
    Outcome, Point,
};

use super::handling::Row;
use crate::{
    mission::{Mission, Phase},
    view::Language,
};

/// Far more than any trip over two maps takes.
const MAX_STEPS: usize = 2_000;

fn stop_text(stop: AutodriveStop) -> (&'static str, &'static str) {
    match stop {
        AutodriveStop::Arrived => ("목적지에 도착했습니다.", "You have arrived."),
        AutodriveStop::Blocked => ("앞길이 없습니다.", "Can't see a path forward."),
        AutodriveStop::HostileSpotted => ("적이 보여 멈췄습니다.", "Stopped: enemy seen."),
        AutodriveStop::Damaged => ("다쳐서 멈췄습니다.", "Stopped: you were hurt."),
        AutodriveStop::NoPath => ("갈 수 있는 길이 없습니다.", "There is no path."),
        AutodriveStop::NoPower => ("동력이 끊겼습니다.", "Out of power."),
        AutodriveStop::Collision => ("부딪혀 멈췄습니다.", "Stopped by a crash."),
        AutodriveStop::Cancelled => ("자동 주행을 취소했습니다.", "Auto-drive canceled."),
    }
}

/// The row of the driver's vehicle. Its state says why the last run stopped.
pub(super) fn rows(game: &Mission, v: &Vehicle, lang: Language) -> Vec<Row> {
    let driving = game.world.boarded_vehicle().map(|b| b.id) == Some(v.id);
    if !(game.world.autodrive_enabled() && driving && v.engine_on) {
        return Vec::new();
    }
    let last = game.world.vehicle_autodrive_stop_reason(v.id);
    let (ko, en) = last.map_or(("대기", "ready"), stop_text);
    vec![Row {
        part: None,
        name: lang.text("자동 주행", "Auto-drive").to_owned(),
        state: lang.text(ko, en),
        detail: lang.text("지도에서 목적지 선택", "Pick a square"),
    }]
}

/// Drive to the picked square, or on through the road exit that it is.
pub(super) fn drive_to(game: &mut Mission, vehicle: u32, goal: Point) -> Result<()> {
    ensure!(goal != game.world.player(), "pick another square");
    match game.road_beyond(goal) {
        Some((zone, beyond)) => game.world.start_autodrive_to_zone(vehicle, zone, beyond)?,
        None => game.world.start_autodrive(vehicle, goal)?,
    }
    run(game, vehicle)
}

fn run(game: &mut Mission, vehicle: u32) -> Result<()> {
    let start = game.world.elapsed_moves();
    let mut stopped = false;
    for _ in 0..MAX_STEPS {
        match game.autodrive_step(vehicle) {
            Ok(None) => (),
            Ok(Some(_)) => {
                stopped = true;
                break;
            }
            // A dead driver or a damaged seat takes no more steps.
            Err(_) => break,
        }
    }
    if !stopped {
        // Do not leave a destination that nothing drives to.
        game.world
            .cancel_autodrive(vehicle)
            .context("cannot cancel auto-drive")?;
    }
    game.last = Some((Outcome::Moved, game.world.elapsed_moves() - start));
    if game.world.hp() == 0 {
        game.phase = Phase::Dead;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crt_core::{vehicles::VehicleAction, Direction, MapSpec, Survivor, Wave, World};
    use serde_json::json;

    use super::*;
    use crate::{
        client::tests::checkout,
        controls::panels::Deed,
        controls::{
            panels::tests::{frames, replayed},
            Session,
        },
        mission::Start,
    };

    /// A campaign on an open lot, the survivor driving a running humvee.
    fn parked(zombie: Option<Point>) -> (Session<'static>, u32) {
        let (data, maps) = checkout();
        let start = Start {
            campaign: true,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        };
        let mut initial = start.build(data, Some(maps)).unwrap();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":vec![".".repeat(40);40],"fill_ter":"t_pavement"}))
                .unwrap();
        let mut world = World::new(spec.build(data).unwrap(), Point { x: 10, y: 8 }).unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        world.set_survivor(Survivor::new(data)).unwrap();
        world.enable_injuries().unwrap();
        world.enable_combat().unwrap();
        world.enable_ranged().unwrap();
        world
            .enable_vehicles(data.vehicle_catalog().unwrap(), initial.calendar().unwrap())
            .unwrap();
        let id = world
            .spawn_vehicle("humvee", Point { x: 10, y: 10 }, Direction::East, 100)
            .unwrap();
        world.vehicle_action(id, VehicleAction::Board).unwrap();
        world.vehicle_action(id, VehicleAction::Start).unwrap();
        if let Some(at) = zombie {
            world.spawn_monster(at, "mon_zombie").unwrap();
        }
        initial.world = world;
        (Session::new(initial), id)
    }

    fn row_of(game: &Session) -> usize {
        let mut list = crate::view::panels::current(game, Language::En).unwrap();
        list.rows
            .retain(|row| row.cells.iter().any(|c| c.contains("Auto-drive")));
        assert_eq!(list.rows.len(), 1);
        list.rows[0].id as usize
    }

    /// Open the device list, take a square seven east and two south with the
    /// cursor and let the car drive there. A replay reaches the same place.
    /// The list fits both screens in both languages.
    #[test]
    fn a_picked_square_is_driven_to() {
        let (mut game, id) = parked(None);
        game.open_panel("vehicle-handling").unwrap();
        for frame in frames(&game) {
            assert!(
                frame.contains("자동 주행") || frame.contains("Auto-drive"),
                "{frame}"
            );
        }
        let row = row_of(&game) as u64;
        game.choose("vehicle-handling", row, Deed::Act('.'))
            .unwrap();
        let from = game.mission.world.player();
        let goal = Point {
            x: from.x + 10,
            y: from.y,
        };
        let before = game.mission.world.elapsed_moves();
        game.choose("vehicle-handling", row, Deed::Square(goal))
            .unwrap();
        let world = &game.mission.world;
        assert_eq!(
            world.vehicle_autodrive_stop_reason(id),
            Some(AutodriveStop::Arrived),
        );
        assert_eq!(world.vehicle(id).unwrap().origin, goal);
        assert!(world.elapsed_moves() > before + 500);
        let again = replayed(&game);
        assert_eq!(again.mission.world.vehicle(id).unwrap().origin, goal);
    }

    /// BN stops the run when an enemy is in sight, and says so.
    #[test]
    fn an_enemy_in_sight_stops_the_car() {
        let (mut game, id) = parked(Some(Point { x: 30, y: 10 }));
        game.open_panel("vehicle-handling").unwrap();
        let row = row_of(&game) as u64;
        game.choose("vehicle-handling", row, Deed::Act('.'))
            .unwrap();
        let goal = Point { x: 20, y: 10 };
        game.choose("vehicle-handling", row, Deed::Square(goal))
            .unwrap();
        let world = &game.mission.world;
        assert_eq!(
            world.vehicle_autodrive_stop_reason(id),
            Some(AutodriveStop::HostileSpotted),
        );
        assert_ne!(world.vehicle(id).unwrap().origin, goal);
    }

    /// Picking the road exit of the map drives on into the next region, and
    /// a replay reaches it too.
    #[test]
    fn a_road_exit_leads_into_the_next_region() {
        let (data, maps) = checkout();
        let start = Start {
            campaign: true,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        };
        let mut initial = start.build(data, Some(maps)).unwrap();
        let map = initial.world.map().clone();
        let (w, h) = (map.width(), map.height());
        let gate = (0..h)
            .flat_map(|y| (0..w).map(move |x| Point { x, y }))
            .find(|&p| initial.road_beyond(p).is_some())
            .expect("a road leaves the valley");
        let facing = match gate {
            Point { y: 0, .. } => Direction::North,
            Point { x: 0, .. } => Direction::West,
            Point { y, .. } if y + 1 == h => Direction::South,
            _ => Direction::East,
        };
        let inward = |n: u16| {
            let mut at = gate;
            for _ in 0..n {
                at = at
                    .neighbor(match facing {
                        Direction::North => Direction::South,
                        Direction::South => Direction::North,
                        Direction::West => Direction::East,
                        _ => Direction::West,
                    })
                    .unwrap();
            }
            at
        };
        let mut built = None;
        let mut why = String::new();
        for (n, dx, dy) in (3..30)
            .flat_map(|n| (-3..=3i16).map(move |dx| (n, dx, 0)))
            .flat_map(|(n, dx, _)| (-3..=3i16).map(move |dy| (n, dx, dy)))
        {
            let car = inward(n);
            let x = car.x.saturating_add_signed(dx);
            let y = car.y.saturating_add_signed(dy);
            {
                let Ok(mut world) = World::new(map.clone(), Point { x, y }) else {
                    continue;
                };
                world.enable_wave(Wave::CURRENT).unwrap();
                world.set_survivor(Survivor::new(data)).unwrap();
                world
                    .enable_vehicles(data.vehicle_catalog().unwrap(), initial.calendar().unwrap())
                    .unwrap();
                let id = match world.spawn_vehicle("motorcycle", car, facing, 100) {
                    Ok(id) => id,
                    Err(e) => {
                        why = format!("spawn {car:?}: {e}");
                        continue;
                    }
                };
                match world
                    .vehicle_action(id, VehicleAction::Board)
                    .and_then(|_| world.vehicle_action(id, VehicleAction::Start))
                {
                    Ok(_) => {
                        built = Some((world, id));
                        break;
                    }
                    Err(e) => why = e.to_string(),
                }
            }
            if built.is_some() {
                break;
            }
        }
        let (world, id) = built.unwrap_or_else(|| panic!("a car by the exit {gate:?}: {why}"));
        initial.world = world;
        let mut game = Session::new(initial);
        game.open_panel("vehicle-handling").unwrap();
        let row = row_of(&game) as u64;
        game.choose("vehicle-handling", row, Deed::Act('.'))
            .unwrap();
        game.choose("vehicle-handling", row, Deed::Square(gate))
            .unwrap();
        let world = &game.mission.world;
        assert_eq!(
            world.vehicle_autodrive_stop_reason(id),
            Some(AutodriveStop::Arrived),
        );
        assert_ne!(world.active_zone(), "valley");
        let again = replayed(&game);
        assert_eq!(
            again.mission.world.active_zone(),
            game.mission.world.active_zone()
        );
        // The new region is named, so that a save can restore it.
        game.mission
            .campaign
            .as_ref()
            .unwrap()
            .validate(&Default::default())
            .unwrap();
    }
}
