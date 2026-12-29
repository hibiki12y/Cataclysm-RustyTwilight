//! "Drive to a square" (a row of the list in `handling`). The car then drives itself turn
//! by turn until it arrives or has a reason to stop, as BN `do_autodrive`.

use anyhow::{ensure, Context, Result};
use crt_core::{
    vehicles::{AutodriveStop, Vehicle},
    Outcome, Point,
};

use super::handling::Row;
use crate::{
    controls::{Mode, Session},
    messages::Message,
    mission::{Mission, Phase},
    view::{marks::Tone, Language},
};

fn stop_text(stop: AutodriveStop) -> (&'static str, &'static str) {
    match stop {
        AutodriveStop::Arrived => ("목적지에 도착했습니다.", "You have arrived."),
        AutodriveStop::Blocked => ("나아갈 길을 찾을 수 없습니다.", "Can't see a path forward."),
        AutodriveStop::HostileSpotted => ("적이 보여 멈췄습니다.", "Stopped: enemy seen."),
        AutodriveStop::Damaged => ("다쳐서 멈췄습니다.", "Stopped: you were hurt."),
        AutodriveStop::NoPath => ("갈 수 있는 길이 없습니다.", "There is no path."),
        AutodriveStop::NoPower => ("동력이 끊겼습니다.", "Out of power."),
        AutodriveStop::Collision => ("부딪혀 멈췄습니다.", "Stopped by a crash."),
        AutodriveStop::Cancelled => ("자동운전 취소됨", "Auto-drive canceled."),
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

/// Set out for the picked square, or on through the road exit that it is. As BN's
/// `ACT_AUTODRIVE`, the trip then goes on one turn at a time until it ends or a key
/// stops it.
pub(super) fn drive_to(game: &mut Mission, vehicle: u32, goal: Point) -> Result<()> {
    ensure!(goal != game.world.player(), "pick another square");
    match game.road_beyond(goal) {
        Some((zone, beyond)) => game.world.start_autodrive_to_zone(vehicle, zone, beyond)?,
        None => game.world.start_autodrive(vehicle, goal)?,
    }
    Ok(())
}

/// What the player reads while the car drives toward `goal`.
pub(super) fn under_way(goal: Point) -> Message {
    Message::new(
        Tone::Good,
        &format!(
            "자동 주행 중 ({},{}) · 아무 키나 누르면 멈춥니다.",
            goal.x, goal.y
        ),
        &format!(
            "Auto-driving to ({},{}). Press a key to stop.",
            goal.x, goal.y
        ),
    )
}

impl Session<'_> {
    /// The vehicle that drives itself with the survivor at the wheel.
    pub(crate) fn autodriving(&self) -> Option<u32> {
        if self.mode != Mode::Move || self.mission.phase.finished() {
            return None;
        }
        let world = &self.mission.world;
        let id = world.boarded_vehicle()?.id;
        world.vehicle_autodrive_destination(id).map(|_| id)
    }

    /// Whether this key belongs to the drive: all but those that only look at
    /// something, which BN allows meanwhile.
    pub(crate) fn autodrive_takes(&self, key: char) -> bool {
        self.autodriving().is_some() && !matches!(key, 'm' | 'i' | '%' | '?' | '#' | 'r')
    }

    /// `Command::Stride {}` sends `'.'` to advance one turn of the drive;
    /// `keys::interrupt` maps any manual player key (including `'.'` and `Esc`)
    /// to `'\u{1b}'` so it stops the car and is recorded as Esc.
    pub(crate) fn autodrive_key(&mut self, key: char) -> Result<()> {
        let vehicle = self.autodriving().context("not auto-driving")?;
        let goal = self
            .mission
            .world
            .vehicle_autodrive_destination(vehicle)
            .map(|(_, at)| at);
        let before = self.mission.world.elapsed_moves();
        self.mission.last = None;
        self.mission.clear_work_reports();
        self.mission.world.clear_action_feedback();
        let turn = if matches!(key, '.' | '5') {
            // A dead driver or a damaged seat takes no more turns.
            self.mission.autodrive_step(vehicle).ok()
        } else {
            None
        };
        let (record, stop) = match turn {
            Some(stop) => ('.', stop),
            None => {
                self.mission
                    .world
                    .cancel_autodrive(vehicle)
                    .context("cannot cancel auto-drive")?;
                ('\u{1b}', Some(AutodriveStop::Cancelled))
            }
        };
        self.legacy_pickup = None;
        self.commands.truncate(self.committed);
        self.commands.push(record);
        let cost = self.mission.world.elapsed_moves() - before;
        self.mission.last = Some((Outcome::Moved, cost));
        self.commit_commands();
        let message = stop.map_or_else(
            || {
                let target = goal.unwrap_or_else(|| self.mission.world.player());
                under_way(target)
            },
            |stop| {
                let (ko, en) = stop_text(stop);
                Message::new(Tone::Good, ko, en)
            },
        );
        self.tell(message);
        if self.mission.world.hp() == 0 {
            self.mission.phase = Phase::Dead;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crt_core::{vehicles::VehicleAction, Direction, MapSpec, Survivor, Wave, World};
    use serde_json::json;

    use super::*;
    use crate::{
        client::{
            tests::{assert_same, checkout, Table},
            Command, Input,
        },
        controls::panels::Deed,
        controls::{
            panels::tests::{frames, replayed},
            Session,
        },
        mission::Start,
    };

    /// A campaign on an open lot, the survivor beside a parked humvee (before
    /// boarding or starting it, so `restore_snapshot` accepts it as initial).
    fn parked_fresh(zombie: Option<Point>) -> (Mission<'static>, u32) {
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
        if let Some(at) = zombie {
            world.spawn_monster(at, "mon_zombie").unwrap();
        }
        initial.world = world;
        (initial, id)
    }

    /// A campaign on an open lot, the survivor driving a running humvee.
    fn parked(zombie: Option<Point>) -> (Session<'static>, u32) {
        let (mut initial, id) = parked_fresh(zombie);
        initial
            .world
            .vehicle_action(id, VehicleAction::Board)
            .unwrap();
        initial
            .world
            .vehicle_action(id, VehicleAction::Start)
            .unwrap();
        (Session::new(initial), id)
    }

    fn row_of(game: &Session) -> usize {
        let mut list = crate::view::panels::current(game, Language::En).unwrap();
        list.rows
            .retain(|row| row.cells.iter().any(|c| c.contains("Auto-drive")));
        assert_eq!(list.rows.len(), 1);
        list.rows[0].id as usize
    }

    /// Let turns pass until the car stops, as a front end does.
    fn drive(game: &mut Session) {
        for _ in 0..2_000 {
            if game.autodriving().is_none() {
                return;
            }
            game.key('.').unwrap();
        }
        panic!("the car never stopped");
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
        // The map shows again, with the car under way and no time passed.
        assert_eq!(game.mode, Mode::Move);
        assert_eq!(game.autodriving(), Some(id));
        assert_eq!(game.mission.world.elapsed_moves(), before);
        for frame in frames(&game) {
            assert!(
                frame.contains("자동 주행 중") || frame.contains("Auto-driving"),
                "{frame}"
            );
        }
        // The browser shows a loaded Korean, not `Language::Ko`.
        let view = crate::view::View {
            language: crate::translate::Tongue::bundled_korean(),
            color: false,
        };
        let frame = view.frame(&game, 80, 24);
        assert!(frame.contains("자동 주행 중"), "{frame}");
        drive(&mut game);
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

    /// What it checks: a trip goes on turn by turn, a key stops it, and a save
    /// in the middle goes on. How: the front end sends Stride for each turn and
    /// the player presses a driving key and then Esc.
    #[test]
    fn a_key_stops_the_car() {
        let (mut game, id) = parked(None);
        game.open_panel("vehicle-handling").unwrap();
        let row = row_of(&game) as u64;
        game.choose("vehicle-handling", row, Deed::Act('.'))
            .unwrap();
        let goal = Point { x: 30, y: 10 };
        game.choose("vehicle-handling", row, Deed::Square(goal))
            .unwrap();
        let mut table = Table::new(&game);
        for _ in 0..3 {
            table.done(Command::Stride {}, &mut game);
        }
        let under_way = game.mission.world.vehicle(id).unwrap().origin;
        assert!(under_way.x > 10 && under_way != goal);
        // The save of the world keeps the trip.
        let snapshot =
            |g: &Session| serde_json::to_value(g.mission.world.snapshot().unwrap()).unwrap();
        let saved = serde_json::from_value(snapshot(&game)).unwrap();
        let (mut mission, _) = parked_fresh(None);
        mission
            .world
            .restore_snapshot(&saved, |_| unreachable!())
            .unwrap();
        let mut loaded = Session::new(mission);
        assert_eq!(loaded.autodriving(), Some(id));
        table.done(Command::Stride {}, &mut game);
        loaded.key('.').unwrap();
        assert_eq!(snapshot(&game), snapshot(&loaded));
        // Looking at the map does not stop the car.
        table.press(Input::Char('m'), &mut game);
        table.press(Input::Char('m'), &mut game);
        assert_eq!(game.autodriving(), Some(id));
        // Even the wait key only stops it, and no time passes.
        for key in [Input::Char('.'), Input::Esc] {
            let mut stopped = replayed(&game);
            let before = stopped.mission.world.elapsed_moves();
            table.press(key, &mut stopped);
            let world = &stopped.mission.world;
            assert_eq!(world.elapsed_moves(), before);
            assert_eq!(world.vehicle(id).unwrap().speed, 0);
            assert_eq!(
                world.vehicle_autodrive_stop_reason(id),
                Some(AutodriveStop::Cancelled),
            );
            assert!(stopped.autodriving().is_none());
            assert_same(&stopped, &replayed(&stopped), "replay of a stop");
            for frame in frames(&stopped) {
                assert!(
                    frame.contains("취소") || frame.contains("canceled"),
                    "{frame}"
                );
            }
        }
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
        drive(&mut game);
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
        drive(&mut game);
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

    /// What: an active auto-drive displays a destination marker in both TUI
    /// (`panels::signs`) and graphical/web (`Snapshot.scene.marks`) views and
    /// keeps a persistent header status indicator even after inspection keys
    /// clear `session.notice`, and clears both when canceled.
    /// Why: `play-crt-2` `BUG-15`.
    /// How: start auto-drive on a humvee, assert mark & notice, press `m`
    /// twice to clear the one-shot notice, check header & mark persist, then
    /// cancel with `Esc` and verify both disappear.
    #[test]
    fn autodrive_shows_destination_mark_and_persistent_header() {
        let (mut game, _id) = parked(None);
        game.open_panel("vehicle-handling").unwrap();
        let row = row_of(&game) as u64;
        game.choose("vehicle-handling", row, Deed::Act('.'))
            .unwrap();
        let goal = Point { x: 24, y: 10 };
        game.choose("vehicle-handling", row, Deed::Square(goal))
            .unwrap();
        assert!(crate::view::panels::signs(&game)
            .iter()
            .any(|m| m.at == goal));
        let snap = crate::view::snapshot::Snapshot::new(
            &game,
            crate::client::status::Status::default(),
            Language::En,
        );
        assert!(snap.scene.marks.iter().any(|m| m.at == goal));
        let mut table = Table::new(&game);
        // Opening and closing the overmap clears the one-shot notice; the
        // persistent header and map marker must still reflect auto-drive.
        table.press(Input::Char('m'), &mut game);
        table.press(Input::Char('m'), &mut game);
        assert!(game.notice.is_none());
        assert!(game.autodriving().is_some());
        assert!(crate::view::panels::signs(&game)
            .iter()
            .any(|m| m.at == goal));
        for frame in frames(&game) {
            assert!(
                frame.contains("24,10")
                    && (frame.contains("자동 주행 중") || frame.contains("Auto-driving")),
                "{frame}"
            );
        }
        // Canceling clears both marker and header.
        table.press(Input::Esc, &mut game);
        assert!(game.autodriving().is_none());
        assert!(!crate::view::panels::signs(&game)
            .iter()
            .any(|m| m.at == goal));
    }

    /// What: a pedal-powered bicycle on the Dusk Valley map auto-drives
    /// multiple tiles cleanly via `Command::Stride {}` to its destination.
    /// Why: `play-crt-2` `BUG-15` repro used a Dusk Valley bicycle.
    /// How: spawn a bicycle on clear pavement beside the survivor, board,
    /// start, pick a square 6 tiles east, drive with `Command::Stride {}`, and
    /// assert arrival with clear marker teardown.
    #[test]
    fn dusk_valley_bicycle_autodrives_via_stride() {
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
        let mut world = World::new(spec.build(data).unwrap(), Point { x: 10, y: 9 }).unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        world.set_survivor(Survivor::new(data)).unwrap();
        world.enable_injuries().unwrap();
        world.enable_combat().unwrap();
        world.enable_ranged().unwrap();
        world
            .enable_vehicles(data.vehicle_catalog().unwrap(), initial.calendar().unwrap())
            .unwrap();
        let id = world
            .spawn_vehicle("bicycle", Point { x: 10, y: 10 }, Direction::East, 0)
            .unwrap();
        world.vehicle_action(id, VehicleAction::Board).unwrap();
        world.vehicle_action(id, VehicleAction::Start).unwrap();
        initial.world = world;
        let mut game = Session::new(initial);
        game.open_panel("vehicle-handling").unwrap();
        let row = row_of(&game) as u64;
        game.choose("vehicle-handling", row, Deed::Act('.'))
            .unwrap();
        let goal = Point { x: 16, y: 10 };
        game.choose("vehicle-handling", row, Deed::Square(goal))
            .unwrap();
        let mut table = Table::new(&game);
        for _ in 0..40 {
            if game.autodriving().is_none() {
                break;
            }
            table.done(Command::Stride {}, &mut game);
        }
        assert_eq!(
            game.mission.world.vehicle_autodrive_stop_reason(id),
            Some(AutodriveStop::Arrived),
        );
        assert_eq!(game.mission.world.vehicle(id).unwrap().origin, goal);
    }
}
