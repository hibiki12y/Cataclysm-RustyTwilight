//! Whole flights: every action is followed by a save and a load.
use super::super::{ClimbRefusal, VehicleAction::*};
use crate::world::settlement::construction::aloft;
use crate::{
    catalog::checkout::checkout,
    overmap::Vertical,
    vehicles::{Blocker, VehicleAction},
    Calendar, Cell, Direction, FieldKind, Map, MapLibrary, Point, Survivor, Wave, World,
};
use anyhow::{Context, Result};
use std::collections::BTreeSet;

const AT: Point = Point { x: 30, y: 30 };
const UP: VehicleAction = Climb { up: true };
const DOWN: VehicleAction = Climb { up: false };
const GO: VehicleAction = Drive {
    steer: 0,
    throttle: 1,
};

/// A paved field of 60 squares with a flat house of 13 by 13 squares in the
/// north, all of it floor under a roof.
fn field() -> World<'static> {
    field_of(Wave::CURRENT)
}

fn field_of(wave: Wave) -> World<'static> {
    let data = &checkout().0;
    let cell = |id| Cell {
        terrain: data.terrain(id).unwrap(),
        furniture: None,
    };
    let house = |p: &(u16, u16)| (24..37).contains(&p.0) && (2..15).contains(&p.1);
    let squares = (0..60).flat_map(|y| (0..60).map(move |x| (x, y)));
    let cells = squares
        .map(|p| cell(if house(&p) { "t_floor" } else { "t_pavement" }))
        .collect();
    let mut w = World::new(Map::from_cells(data, 60, 60, cells), Point { x: 1, y: 1 }).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.seed_combat(42);
    w.enable_wave(wave).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_lifecycle(42).unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_vehicles(data.vehicle_catalog().unwrap(), Calendar::default())
        .unwrap();
    w.enable_traps(42).unwrap();
    w.enable_vehicle_hazards(42).unwrap();
    w
}

/// Somebody at the controls who saves and loads after every action.
struct Pilot {
    initial: World<'static>,
    world: World<'static>,
}

impl Pilot {
    fn new(craft: &str, fuel: u8) -> Result<Self> {
        Self::at(craft, (AT, Direction::North), fuel)
    }

    fn at(craft: &str, place: (Point, Direction), fuel: u8) -> Result<Self> {
        Self::over(field(), craft, place, fuel)
    }

    fn over(
        initial: World<'static>,
        craft: &str,
        (at, facing): (Point, Direction),
        fuel: u8,
    ) -> Result<Self> {
        let mut world = initial.clone();
        let id = world.spawn_vehicle(craft, at, facing, fuel)?;
        // From whatever square beside it the door opens to.
        let near = (0..60).flat_map(|y| (0..60).map(move |x| Point { x, y }));
        let world = near
            .filter(|&p| world.vehicle_at(p).is_none())
            .find_map(|p| {
                let mut there = world.clone();
                there.player = p;
                there.vehicle_action(id, Board).ok().map(|_| there)
            })
            .context("no way in")?;
        let mut pilot = Self { initial, world };
        pilot.reload()?;
        if pilot.world.vehicle_action(1, Start).is_ok() {
            pilot.reload()?;
        }
        Ok(pilot)
    }

    fn act(&mut self, action: VehicleAction) -> Result<()> {
        self.world.vehicle_action(1, action)?;
        self.reload()
    }

    fn reload(&mut self) -> Result<()> {
        let text = serde_json::to_string(&self.world.snapshot()?)?;
        let mut fresh = self.initial.clone();
        fresh.restore_snapshot(&serde_json::from_str(&text)?, |_| unreachable!())?;
        assert_eq!(serde_json::to_string(&fresh.snapshot()?)?, text);
        self.world = fresh;
        Ok(())
    }

    fn height(&self) -> i8 {
        self.world.map().elevation()
    }

    fn speed(&self) -> i8 {
        self.world.vehicle(1).expect("the aircraft").speed
    }

    fn refusal(&mut self, action: VehicleAction) -> ClimbRefusal {
        let error = self.world.vehicle_action(1, action).unwrap_err();
        error
            .downcast::<ClimbRefusal>()
            .expect("a refusal with a reason")
    }

    fn wait(&mut self, turns: u32) -> Result<()> {
        for _ in 0..turns {
            self.world.advance_wait(100)?;
            self.reload()?;
        }
        Ok(())
    }
}

/// What: a helicopter takes off, hangs in the air, flies and lands again.
/// Why: this is the whole of BN's flight in one go, and each state has to
/// load again. How: two floors up, wait, north and back, and down.
#[test]
fn a_helicopter_takes_off_flies_and_lands() -> Result<()> {
    let mut p = Pilot::new("2seater2", 100)?;
    assert_eq!(p.refusal(DOWN), ClimbRefusal::Landed);
    p.act(UP)?;
    p.act(UP)?;
    assert_eq!((p.height(), p.speed()), (2, 0));
    p.wait(3)?;
    assert_eq!(p.height(), 2);
    let from = p.world.vehicle(1).context("craft")?.origin;
    p.act(Drive {
        steer: 0,
        throttle: 1,
    })?;
    assert!(p.world.vehicle(1).context("craft")?.origin.y < from.y);
    p.act(Brake)?;
    assert_eq!(p.speed(), 0);
    p.act(DOWN)?;
    p.act(DOWN)?;
    assert_eq!((p.height(), p.speed()), (0, 0));
    assert_eq!(p.refusal(DOWN), ClimbRefusal::Landed);
    assert!(p
        .world
        .vehicle(1)
        .context("craft")?
        .parts
        .iter()
        .all(|x| x.hp > 0));
    // Nobody keeps floors of plain air.
    assert!(p
        .world
        .visited_zones()
        .all(|id| p.world.zone_map(id).is_some_and(|m| m.elevation() == 0
            || !p.world.is_bare_floor(id)
            || m.elevation() == 1)));
    Ok(())
}

/// What: hovering burns fuel, more than an idle engine, and climbing burns
/// more than hovering. Why: BN's helicopters must come down some day.
#[test]
fn hanging_in_the_air_burns_fuel() -> Result<()> {
    let mut p = Pilot::new("2seater2", 100)?;
    let fuel = |p: &Pilot| -> u64 {
        let v = p.world.vehicle(1).expect("craft");
        v.parts.iter().map(|x| u64::from(x.charges)).sum()
    };
    let start = fuel(&p);
    p.wait(20)?;
    let idle = start - fuel(&p);
    p.act(UP)?;
    let climbed = fuel(&p);
    p.wait(20)?;
    let hover = climbed - fuel(&p);
    assert!(hover > idle, "hover {hover}, idle {idle}");
    // The C++ probe: about 5.8 units in a turn for this one.
    assert!((60..=240).contains(&hover), "{hover}");
    Ok(())
}

/// What: without fuel the machine drops to the ground at once, breaks and
/// hurts the pilot. Why: BN `check_falling_or_floating`. How: empty the tanks
/// two floors up and wait for one turn.
#[test]
fn an_empty_tank_ends_in_a_crash() -> Result<()> {
    let mut p = Pilot::new("2seater2", 100)?;
    p.act(UP)?;
    p.act(UP)?;
    for part in &mut p.world.vehicle_mut(1).parts {
        part.charges = 0;
        part.liquid = None;
        part.fuel = None;
    }
    let before: u32 = p
        .world
        .vehicle(1)
        .context("craft")?
        .parts
        .iter()
        .map(|x| u32::from(x.hp))
        .sum();
    p.world.advance_wait(100)?;
    p.world.advance_wait(100)?;
    let plunge = p.world.plunge();
    p.reload()?;
    assert_eq!(p.height(), 0);
    let v = p.world.vehicle(1).context("craft")?;
    let after: u32 = v.parts.iter().map(|x| u32::from(x.hp)).sum();
    assert!(after < before, "{after} of {before}");
    assert_eq!((v.speed, v.engine_on), (0, false));
    if let Some(plunge) = plunge {
        assert_eq!((plunge.vehicle, plunge.floors), (1, 2));
    }
    Ok(())
}

/// What: the reasons that BN gives for staying on the ground. How: a car, a
/// helicopter with a stopped engine, and one under a roof.
#[test]
fn every_refusal_has_its_reason() -> Result<()> {
    let mut p = Pilot::new("car", 100)?;
    assert_eq!(p.refusal(UP), ClimbRefusal::NoLift);
    let mut p = Pilot::new("2seater2", 100)?;
    p.act(Stop)?;
    assert_eq!(p.refusal(UP), ClimbRefusal::Weak);
    p.act(Start)?;
    p.act(UP)?;
    assert!(
        p.world.vehicle_action(1, Stop).is_err(),
        "the rotors carry it"
    );
    // A roof over one of its squares.
    let mut p = Pilot::new("2seater2", 100)?;
    let at = p.world.vehicle(1).context("craft")?.origin;
    let zone = p.world.active_zone().to_owned();
    let floor = Cell {
        terrain: checkout().0.terrain("t_floor").context("floor")?,
        furniture: None,
    };
    p.world.edit_floor(&zone, at, floor)?;
    assert!(matches!(
        p.refusal(UP),
        ClimbRefusal::Blocked {
            by: Blocker::Ceiling,
            ..
        }
    ));
    Ok(())
}

/// What: a helicopter lands on the roof of a house and starts from it again.
/// Why: its skids must find the roof, stop there, and leave it.
#[test]
fn a_helicopter_lands_on_a_roof() -> Result<()> {
    let mut p = Pilot::new("2seater2", 100)?;
    p.act(UP)?;
    p.act(UP)?;
    let mut turns = 0;
    while p.world.vehicle(1).context("craft")?.origin.y > 9 {
        let throttle = i8::from(p.speed() < 2);
        p.act(Drive { steer: 0, throttle })?;
        turns += 1;
        assert!(turns < 60);
    }
    while p.speed() != 0 {
        p.act(Brake)?;
    }
    p.act(DOWN)?;
    assert_eq!((p.height(), p.speed()), (1, 0));
    assert_eq!(p.refusal(DOWN), ClimbRefusal::Landed);
    p.act(Stop)?;
    p.wait(2)?;
    assert_eq!(p.height(), 1);
    p.act(Start)?;
    p.act(UP)?;
    assert_eq!(p.height(), 2);
    Ok(())
}

/// What: a plane needs a run before it leaves the ground, and falls when it
/// gets too slow. Why: only its wings carry it (BN `get_takeoff_speed`). How:
/// ask for a climb each turn of the run, then brake in the air.
#[test]
fn a_plane_needs_a_run_and_stalls() -> Result<()> {
    let runway = (Point { x: 9, y: 45 }, Direction::East);
    let mut p = Pilot::at("plane_small", runway, 100)?;
    let mut speeds = vec![];
    loop {
        assert!(speeds.len() < 8, "{speeds:?}");
        speeds.push(p.speed());
        match p.world.climb_refusal(1, true) {
            None => break,
            Some(refusal) => assert_eq!(refusal, ClimbRefusal::Weak),
        }
        p.act(GO)?;
    }
    // BN: 2092 cm/s, which is 11.7 squares in a turn.
    assert!(p.speed() >= 11, "{speeds:?}");
    assert!(speeds.windows(2).all(|w| w[0] < w[1]), "{speeds:?}");
    let report = p.world.vehicle_action(1, UP)?;
    let state = |p: &Pilot| {
        (
            p.speed(),
            p.world.vehicle(1).map(|v| v.origin),
            p.world.plunge(),
        )
    };
    assert_eq!(p.height(), 1, "{speeds:?} {report:?} {:?}", state(&p));
    p.reload()?;
    for _ in 0..4 {
        if p.height() == 0 {
            break;
        }
        p.act(Brake)?;
    }
    assert_eq!((p.height(), p.speed()), (0, 0));
    Ok(())
}

/// What: a blimp stays up with its engine off and with nobody at the
/// controls. Why: BN lets balloons alone carry it.
#[test]
fn a_blimp_hangs_without_an_engine() -> Result<()> {
    let mut p = Pilot::at("blimp", (Point { x: 30, y: 38 }, Direction::North), 100)?;
    p.act(UP)?;
    p.act(Stop)?;
    p.wait(5)?;
    assert_eq!(p.height(), 1);
    p.act(Release)?;
    p.wait(5)?;
    assert_eq!(p.height(), 1);
    assert_eq!(p.world.plunge(), None);
    Ok(())
}

/// What: a helicopter that is let go keeps hanging, or glides on until the
/// air has stopped it. Why: as in BN, the rotors turn on with the engine.
#[test]
fn a_released_helicopter_keeps_flying() -> Result<()> {
    let mut p = Pilot::new("2seater2", 100)?;
    p.act(UP)?;
    p.act(GO)?;
    let from = p.world.vehicle(1).context("craft")?.origin;
    p.act(Release)?;
    p.wait(6)?;
    assert_eq!(p.height(), 1);
    assert!(p.world.vehicle(1).context("craft")?.origin.y < from.y);
    Ok(())
}

/// What: a helicopter that runs its nose into a wall is damaged and hangs in
/// front of it, but one that hits with a rotor loses it and falls. Why: BN
/// `part_collision` breaks the blade alone, and no crash stops an engine. How:
/// a row of walls one floor up, and then the same without the parts that are
/// in front of the rotor.
#[test]
fn a_wall_hurts_the_nose_or_breaks_the_rotor() -> Result<()> {
    let wall = Cell {
        terrain: checkout().0.terrain("t_brick_wall").context("wall")?,
        furniture: None,
    };
    let data = checkout().0.vehicle_catalog()?;
    for bare in [false, true] {
        let mut p = Pilot::new("2seater2", 100)?;
        p.act(UP)?;
        let is_rotor = |x: &crate::vehicles::VehiclePart| data.part_def(x).has_flag("ROTOR");
        let craft = p.world.vehicle_mut(1);
        let rotor = craft.parts.iter().find(|x| is_rotor(x)).context("rotor")?;
        let mount = rotor.offset;
        if bare {
            craft
                .parts
                .retain(|x| x.offset[1] != mount[1] || x.offset[0] <= mount[0]);
        }
        let column = craft.position(mount).context("over the field")?.x;
        let zone = p.world.active_zone().to_owned();
        p.world
            .edit_floor(&zone, Point { x: column, y: 20 }, wall)?;
        p.world.invalidate_visibility();
        p.world.refresh_senses();
        let hit = (0..12).any(|_| {
            let report = p.world.vehicle_action(1, GO);
            report.is_ok_and(|r| r.collision)
        });
        assert!(hit);
        p.reload()?;
        p.wait(2)?;
        let v = p.world.vehicle(1).context("craft")?;
        let broken = v.parts.iter().any(|x| is_rotor(x) && x.hp == 0);
        assert_eq!((broken, v.speed), (bare, 0));
        assert_eq!(p.height(), i8::from(!bare));
        assert!(v.parts.iter().any(|x| x.hp < data.part_def(x).durability));
    }
    Ok(())
}

/// A new world with somebody at the controls of a small helicopter that faces
/// east near the shelter: the world to load from, the world and the machine.
fn new_world() -> Result<(World<'static>, World<'static>, u32, &'static MapLibrary)> {
    let (mut world, maps) = aloft::tests::shelter(Wave::CURRENT)?;
    let data = &checkout().0;
    world.enable_injuries()?;
    world.enable_combat()?;
    world.enable_ranged()?;
    world.enable_lifecycle(42)?;
    world.enable_vehicles(data.vehicle_catalog()?, Calendar::default())?;
    world.enable_traps(42)?;
    world.enable_vehicle_hazards(42)?;
    let initial = world.clone();
    let squares = || (6..114).flat_map(|y| (6..114).map(move |x| Point { x, y }));
    let start = squares().find_map(|at| {
        let mut w = world.clone();
        let id = w
            .spawn_vehicle("SmallFlier1", at, Direction::East, 100)
            .ok()?;
        w.climb_refusal(id, true)
            .filter(|r| *r == ClimbRefusal::Weak)?;
        let beside = squares().filter(|p| p.x.abs_diff(at.x) < 8 && p.y.abs_diff(at.y) < 8);
        beside.into_iter().find_map(|p| {
            let mut w = w.clone();
            w.player = p;
            w.vehicle_action(id, Board).ok()?;
            Some((w, id))
        })
    });
    let (mut world, id) = start.context("a clear place")?;
    world.vehicle_action(id, Start)?;
    Ok((initial, world, id, maps))
}

/// What: a helicopter flies east over three areas of a new world, lands and
/// loads at every step. Why: the ground of an area that nobody has seen is
/// drawn while the aircraft is over it, and the air between the two heights
/// has to exist and to go away again. How: two floors up over the shelter,
/// then on until the third area.
#[test]
fn a_flight_over_unseen_ground() -> Result<()> {
    let (initial, mut world, id, maps) = new_world()?;
    let act = |world: &mut World<'static>, action| -> Result<()> {
        world.drive_scenario_vehicle(maps, action)?;
        *world = aloft::tests::reload(&initial, world, maps)?;
        Ok(())
    };
    act(&mut world, UP)?;
    act(&mut world, UP)?;
    let mut areas = vec![world.active_zone().to_owned()];
    for _ in 0..80 {
        act(&mut world, GO)?;
        assert_eq!(world.map().elevation(), 2);
        if areas.last().map(String::as_str) != Some(world.active_zone()) {
            areas.push(world.active_zone().to_owned());
        }
        if areas.len() == 3 {
            break;
        }
    }
    assert_eq!(areas.len(), 3, "{areas:?}");
    while world.vehicle(id).context("craft")?.speed > 0 {
        act(&mut world, Brake)?;
    }
    // Only the air around the machine is left.
    let bare = world
        .visited_zones()
        .filter(|z| world.is_bare_floor(z))
        .count();
    assert!(bare <= 2, "{bare}");
    Ok(())
}

/// What: a roof that begins right behind a border stops the skids of a
/// helicopter that comes over it. Why: a crossing ends the move of a turn, and
/// without the check the machine stood on the roof with its speed left, unable
/// to go on or to stop. How: two floors up, put a roof on the first squares of
/// the next area, and fly east.
#[test]
fn a_roof_behind_a_border_stops_the_skids() -> Result<()> {
    let (_, mut world, id, maps) = new_world()?;
    world.drive_scenario_vehicle(maps, UP)?;
    world.drive_scenario_vehicle(maps, UP)?;
    world.open_air_beside(Some(maps), Direction::East)?;
    let origin = |map: &Map<'_>| map.native.as_ref().map(|n| n.origin);
    let [x, y, z] = origin(world.map()).context("native")?;
    let next = world
        .visited_zones()
        .find(|id| world.zone_map(id).and_then(origin) == Some([x + 120, y, z]))
        .context("next area")?
        .to_owned();
    let roof = Cell {
        terrain: checkout().0.terrain("t_flat_roof").context("roof")?,
        furniture: None,
    };
    for y in 0..120 {
        for x in 0..40 {
            world.edit_floor(&next, Point { x, y }, roof)?;
        }
    }
    for _ in 0..60 {
        world.drive_scenario_vehicle(maps, GO)?;
        if world.active_zone() == next.as_str() {
            break;
        }
    }
    assert_eq!(world.active_zone(), next.as_str());
    assert_eq!(world.climb_refusal(id, false), Some(ClimbRefusal::Landed));
    assert_eq!(world.vehicle(id).context("craft")?.speed, 0);
    world.drive_scenario_vehicle(maps, UP)?;
    assert_eq!(world.map().elevation(), 3);
    Ok(())
}

/// What: a helicopter flies on a diagonal until it has left the first area to
/// the east and to the south, and loads at every step. Where its skids touch a
/// roof it stops, and it can start again. Why: it crosses two borders in one
/// turn or one after the other, and a roof can wait right behind a border.
/// How: turn by 45 degrees one floor up, go on, and climb off every roof.
#[test]
fn a_diagonal_flight_crosses_both_borders() -> Result<()> {
    let (initial, mut world, id, maps) = new_world()?;
    let act = |world: &mut World<'static>, action| -> Result<()> {
        world.drive_scenario_vehicle(maps, action)?;
        *world = aloft::tests::reload(&initial, world, maps)?;
        Ok(())
    };
    let origin = |world: &World<'_>| world.map().native.as_ref().expect("native").origin;
    let [x, y, _] = origin(&world);
    act(&mut world, UP)?;
    act(
        &mut world,
        Drive {
            steer: 1,
            throttle: 1,
        },
    )?;
    assert_eq!(
        world.vehicle(id).context("craft")?.facing,
        Direction::SouthEast
    );
    let mut roofs = 0;
    for _ in 0..60 {
        let [east, south, _] = origin(&world);
        if east > x && south > y {
            assert!(roofs > 0, "no roof on the way");
            return Ok(());
        }
        if world.climb_refusal(id, false) == Some(ClimbRefusal::Landed) {
            assert_eq!(world.vehicle(id).context("craft")?.speed, 0);
            roofs += 1;
            act(&mut world, UP)?;
        }
        act(&mut world, GO)?;
    }
    anyhow::bail!("still at {:?}", origin(&world));
}

/// What: the autopilot flies a hovering helicopter over a house to a square,
/// burns fuel for it and leaves it hanging there. A plane in the air refuses.
/// Why: BN lets its autopilot fly over open air, but each stop is a full one,
/// which would bring a plane down. How: the house is one floor high, and the
/// machine two floors up.
#[test]
fn the_autopilot_flies_what_can_hover() -> Result<()> {
    let mut p = Pilot::new("2seater2", 100)?;
    p.act(UP)?;
    p.act(UP)?;
    let from = p.world.vehicle(1).context("craft")?.origin;
    let goal = Point { x: from.x, y: 8 };
    p.world.start_autodrive(1, goal)?;
    let fuel = |p: &Pilot| -> u64 {
        let v = p.world.vehicle(1).expect("craft");
        v.parts.iter().map(|x| u64::from(x.charges)).sum()
    };
    let before = fuel(&p);
    let mut stop = None;
    let mut fastest = 0;
    for _ in 0..80 {
        stop = p.world.step_autodrive(1)?;
        fastest = fastest.max(p.speed());
        p.reload()?;
        assert_eq!(p.height(), 2);
        if stop.is_some() {
            break;
        }
    }
    assert_eq!(stop, Some(super::super::AutodriveStop::Arrived));
    assert_eq!(p.world.vehicle(1).context("craft")?.origin, goal);
    assert!((4..=30).contains(&fastest), "{fastest}");
    assert!(fuel(&p) < before);
    p.wait(2)?;
    assert_eq!((p.height(), p.speed()), (2, 0));

    let runway = (Point { x: 9, y: 45 }, Direction::East);
    let mut p = Pilot::at("plane_small", runway, 100)?;
    while p.world.climb_refusal(1, true).is_some() {
        p.act(GO)?;
    }
    p.act(UP)?;
    let ahead = Point { x: 55, y: 45 };
    assert!(p.world.start_autodrive(1, ahead).is_err());
    Ok(())
}

/// What: a zombie under a falling helicopter takes the blow. Why: BN hits
/// whatever is below. How: the machine is one floor up when its tanks empty.
#[test]
fn a_falling_machine_hits_what_is_below() -> Result<()> {
    let mut ground = field();
    ground.spawn_monster(Point { x: 2, y: 58 }, "mon_zombie")?;
    let full = ground.monsters().first().context("zombie")?.hp;
    let mut p = Pilot::over(ground, "2seater2", (AT, Direction::North), 100)?;
    p.act(UP)?;
    let v = p.world.vehicle(1).context("craft")?;
    // Under a part that nobody sits on.
    let at = v
        .parts
        .iter()
        .filter_map(|x| v.position(x.offset))
        .find(|&at| at != p.world.player)
        .context("a mount")?;
    let ground = p
        .world
        .floor_id(p.world.active_zone(), Vertical::Down)
        .context("ground")?;
    // It walks under the machine after the start.
    p.world
        .with_parked_area(&ground, |w| w.zombies[0].position = at)
        .context("parked ground")?;
    for part in &mut p.world.vehicle_mut(1).parts {
        part.charges = 0;
        part.liquid = None;
        part.fuel = None;
    }
    p.wait(2)?;
    assert_eq!(p.height(), 0);
    let left = p.world.monsters().iter().map(|m| m.hp).max().unwrap_or(0);
    assert!(left < full, "{left} of {full}");
    Ok(())
}

/// What: a game that began before this wave has no flight. Its helicopter
/// refuses to climb, and no climb changes the world. Why: old games play on
/// as they were, random draws included.
#[test]
fn older_games_stay_on_the_ground() -> Result<()> {
    for release in [
        "0.209.0", "0.211.0", "0.213.0", "0.216.0", "0.218.0", "0.219.0", "0.220.0", "0.221.0",
    ] {
        let mut w = field_of(Wave::of_release(release).context("release")?);
        assert!(!w.flight_enabled(), "{release}");
        let id = w.spawn_vehicle("2seater2", AT, Direction::North, 100)?;
        assert!(w.flight_report(id).is_none());
        assert_eq!(w.climb_refusal(id, true), Some(ClimbRefusal::NoLift));
        let before = serde_json::to_string(&w.snapshot()?)?;
        assert!(w.vehicle_action(id, UP).is_err());
        assert_eq!(serde_json::to_string(&w.snapshot()?)?, before);
    }
    Ok(())
}

/// What: smoke halfway down hides the ground behind it, and nothing else.
/// Why: a look passes floors of plain air without a test, so a floor with
/// anything in it must not count as one. How: fly three floors up, count the
/// ground in view, put thick smoke on the floor below and count again.
#[test]
fn smoke_under_a_helicopter_hides_the_ground() -> Result<()> {
    let mut field = field();
    field.enable_environment(Calendar::default(), 42)?;
    let mut p = Pilot::over(field, "2seater2", (AT, Direction::North), 100)?;
    for _ in 0..3 {
        p.act(UP)?;
    }
    let mut world = p.world;
    let seen = |world: &World<'static>| -> BTreeSet<Point> {
        let below = world.gaze().openings();
        below.iter().map(|o| o.at).collect()
    };
    let clear = seen(&world);
    let home = world.active_zone().to_owned();
    let under = world
        .floor_id(&home, Vertical::Down)
        .context("floor below")?;
    let at = Point {
        x: world.player.x + 6,
        y: world.player.y,
    };
    let smoke = world.with_parked_area(&under, |w| w.thicken_field(at, FieldKind::Smoke, 3));
    smoke.context("parked floor")??;
    let hazy = seen(&world);
    assert!(hazy.len() < clear.len() && hazy.len() * 10 > clear.len() * 9);
    assert!(hazy.is_subset(&clear));
    for &p in clear.difference(&hazy) {
        assert!(p.x > world.player.x, "{p:?} is behind the eyes");
    }
    Ok(())
}

/// What: a neighbour whose floor is only air is not drawn, and a drawing would
/// show the same. Why: looking across a border drew every floor of the air at
/// full speed. How: ask for the drawing of the floors above the start and its
/// neighbours, and compare each that counts as air.
#[test]
fn a_floor_of_air_needs_no_drawing() -> Result<()> {
    let (_, world, _, maps) = new_world()?;
    let [x, y, _] = world.map().native.as_ref().context("native")?.origin;
    let mut plain = 0;
    for (dx, dy, z) in [-120, 0, 120]
        .into_iter()
        .flat_map(|dx| [-120, 0, 120].map(|dy| (dx, dy)))
        .flat_map(|(dx, dy)| [1, 2, 5].map(|z| (dx, dy, z)))
    {
        let origin = [x + dx, y + dy, z];
        if world.all_air(origin) {
            let drawn = world.scenario_preview(maps, origin).context("drawing")?;
            assert_eq!(*drawn.palette, [("t_open_air".to_owned(), None)]);
            plain += 1;
        }
    }
    assert!(plain >= 9, "{plain}");
    Ok(())
}

/// What: from the air one sees the ground of the next area before crossing
/// the border, and it is the ground that is there. Why: the simulation knows
/// one area at a time, but BN shows no border, and a roof there must not
/// give away the room below it. How: fly close to the border, note each
/// square that shows, cross, and compare it with the floors of the new area.
#[test]
fn the_ground_shows_across_a_border() -> Result<()> {
    let (_, mut world, _, maps) = new_world()?;
    let look = |world: &World<'static>| {
        let gaze = world.gaze();
        gaze.edge_openings(maps, &gaze.scenario_edges(maps))
    };
    assert!(look(&world).is_empty(), "nobody looks down on the ground");
    world.drive_scenario_vehicle(maps, UP)?;
    world.drive_scenario_vehicle(maps, UP)?;
    let home = world.active_zone().to_owned();
    let mut shown = Vec::new();
    for _ in 0..80 {
        let seen: Vec<_> = look(&world)
            .into_iter()
            .filter(|o| (120..240).contains(&o.at[0]) && (0..120).contains(&o.at[1]))
            .map(|o| {
                assert!(o.at[0] == o.opening.at.x as i16 + 120);
                let id = o.opening.cell.terrain.id.clone();
                (o.opening.at, o.opening.depth, id)
            })
            .collect();
        if !seen.is_empty() {
            shown = seen;
        }
        world.drive_scenario_vehicle(maps, GO)?;
        if world.active_zone() != home {
            break;
        }
    }
    assert!(shown.len() > 500, "{}", shown.len());
    let mut floors = vec![world.active_zone().to_owned()];
    while let Some(next) = world.floor_id(&floors[floors.len() - 1], Vertical::Down) {
        floors.push(next);
        if floors.len() == 3 {
            break;
        }
    }
    for (at, depth, id) in shown {
        for (level, floor) in floors.iter().enumerate().take(usize::from(depth) + 1) {
            let Some(cell) = world.zone_map(floor).and_then(|m| m.at(at)) else {
                continue;
            };
            if level == usize::from(depth) {
                assert_eq!(cell.terrain.id, id, "{at:?}");
            } else {
                // A transparent treetop lets the pilot see the ground just
                // like an opening, even though it can support a creature.
                assert!(
                    cell.terrain.has_flag("NO_FLOOR") || cell.terrain.has_flag("Z_TRANSPARENT"),
                    "opaque {} at {at:?} on level {level}",
                    cell.terrain.id
                );
            }
        }
    }
    Ok(())
}

/// What: an airship and airboat spawn with solid coal in their bunkers, fly
/// under steam power, burn coal, and refuel from loose coal or charcoal stacks,
/// while pre-flight waves leave bunkers empty and reject solid refueling.
/// Why: `fuel_bunker` is a `MAGAZINE` part whose solid fuel is gated on
/// `V_FLIGHT`. How: fly `airship` and `airboat` via `Pilot` (which saves and
/// reloads after every action), top up from a ground coal stack, empty a bunker
/// and load charcoal, then verify the same flow stays gated off on `0.221.0`.
#[test]
fn airship_and_airboat_fly_burn_coal_and_refuel_with_solid_fuel() -> Result<()> {
    let data = &checkout().0;
    let coal = data.item_kind("coal_lump").context("coal_lump")?;
    let charcoal = data.item_kind("charcoal").context("charcoal")?;

    for (craft, expected_cap) in [("airship", 6000_u64), ("airboat", 4000_u64)] {
        let mut w = field();
        let id = w.spawn_vehicle(craft, AT, Direction::North, 100)?;
        assert_eq!(
            w.vehicle_gauge(id),
            Some(("coal_lump".to_owned(), expected_cap, expected_cap)),
            "{craft} gauge at full"
        );
        let mut p = Pilot::over(
            field(),
            craft,
            (Point { x: 20, y: 35 }, Direction::East),
            100,
        )?;
        p.act(UP)?;
        p.act(UP)?;
        assert!(
            p.world.flight_report(1).context("flight")?.flying,
            "{craft} should lift off"
        );
        let fuel_before = p.world.vehicle(1).context("craft")?.fuel("coal_lump");
        for _ in 0..4 {
            p.act(GO)?;
        }
        assert!(p.speed() > 0, "{craft} should accelerate under steam");
        assert!(
            p.world.vehicle(1).context("craft")?.fuel("coal_lump") < fuel_before,
            "{craft} should burn coal in flight"
        );
        while p.speed() != 0 {
            p.act(Brake)?;
        }
        p.act(DOWN)?;
        p.act(DOWN)?;
        assert!(
            !p.world.flight_report(1).context("flight")?.flying,
            "{craft} should land"
        );
    }

    // Refuel a half-full airboat with coal_lump, and an empty airboat with charcoal.
    let mut w = field();
    let id = w.spawn_vehicle("airboat", AT, Direction::North, 50)?;
    let initial = w.clone();
    assert_eq!(
        w.vehicle_gauge(id),
        Some(("coal_lump".to_owned(), 2000, 4000))
    );
    let near = Point {
        x: AT.x,
        y: AT.y + 4,
    };
    while w.player.y < near.y {
        w.apply(crate::Action::Step(Direction::South));
    }
    while w.player.x < near.x {
        w.apply(crate::Action::Step(Direction::East));
    }
    // Walk right beside the vehicle and drop loose coal to refuel.
    let beside = w
        .vehicle(id)
        .context("airboat")?
        .parts
        .iter()
        .filter_map(|p| w.vehicle(id)?.position(p.offset))
        .find_map(|p| {
            [
                Direction::North,
                Direction::South,
                Direction::East,
                Direction::West,
            ]
            .into_iter()
            .filter_map(|d| p.neighbor(d))
            .find(|&q| w.vehicle_at(q).is_none() && w.map().standing_cost(q).is_some())
        })
        .context("tile beside airboat")?;
    w.place_item(beside, coal, 1)?;
    // Move survivor to `beside`.
    while w.player.x < beside.x {
        w.apply(crate::Action::Step(Direction::East));
    }
    while w.player.x > beside.x {
        w.apply(crate::Action::Step(Direction::West));
    }
    while w.player.y < beside.y {
        w.apply(crate::Action::Step(Direction::South));
    }
    while w.player.y > beside.y {
        w.apply(crate::Action::Step(Direction::North));
    }
    let coal_id = w
        .instances()
        .find(|it| it.kind == coal)
        .context("placed coal")?
        .id;
    assert!(w.solid_fuel_item(id, coal_id));
    let before_charges = w.pack_charges(coal_id).context("coal charges")?;
    let report = w.vehicle_action(
        id,
        Refuel {
            item: coal_id,
            amount: 100,
        },
    )?;
    assert_eq!(report.transferred, 100);
    assert_eq!(w.vehicle(id).context("airboat")?.fuel("coal_lump"), 2100);
    assert_eq!(w.pack_charges(coal_id), Some(before_charges - 100));
    // Save and reload after refueling.
    let snap = w.snapshot()?;
    let mut reloaded = initial;
    reloaded.restore_snapshot(&snap, |_| unreachable!())?;
    assert_eq!(
        reloaded
            .vehicle(id)
            .context("reloaded airboat")?
            .fuel("coal_lump"),
        2100
    );

    // Empty bunkers accept charcoal too.
    let mut empty = field();
    let eid = empty.spawn_vehicle("airboat", AT, Direction::North, 0)?;
    assert_eq!(
        empty.vehicle_gauge(eid),
        Some(("coal_lump".to_owned(), 0, 4000))
    );
    let ebeside = empty
        .vehicle(eid)
        .context("empty airboat")?
        .parts
        .iter()
        .filter_map(|p| empty.vehicle(eid)?.position(p.offset))
        .find_map(|p| {
            [
                Direction::North,
                Direction::South,
                Direction::East,
                Direction::West,
            ]
            .into_iter()
            .filter_map(|d| p.neighbor(d))
            .find(|&q| empty.vehicle_at(q).is_none() && empty.map().standing_cost(q).is_some())
        })
        .context("tile beside empty airboat")?;
    empty.place_item(ebeside, charcoal, 1)?;
    while empty.player.x < ebeside.x {
        empty.apply(crate::Action::Step(Direction::East));
    }
    while empty.player.x > ebeside.x {
        empty.apply(crate::Action::Step(Direction::West));
    }
    while empty.player.y < ebeside.y {
        empty.apply(crate::Action::Step(Direction::South));
    }
    while empty.player.y > ebeside.y {
        empty.apply(crate::Action::Step(Direction::North));
    }
    let ch_id = empty
        .instances()
        .find(|it| it.kind == charcoal)
        .context("placed charcoal")?
        .id;
    assert!(empty.solid_fuel_item(eid, ch_id));
    let ch_qty = empty.pack_charges(ch_id).context("charcoal charges")?;
    let rep = empty.vehicle_action(
        eid,
        Refuel {
            item: ch_id,
            amount: ch_qty,
        },
    )?;
    assert_eq!(rep.transferred, u32::from(ch_qty));
    assert!(empty.instance(ch_id).is_none(), "emptied stack is consumed");
    assert_eq!(
        empty.vehicle(eid).context("airboat")?.fuel("charcoal"),
        u64::from(ch_qty)
    );

    // Pre-flight wave (`0.221.0`) leaves bunkers empty and refuses solid refueling.
    let mut old = field_of(Wave::of_release("0.221.0").context("0.221.0")?);
    let oid = old.spawn_vehicle("airboat", AT, Direction::North, 100)?;
    assert_eq!(
        old.vehicle(oid).context("old airboat")?.fuel("coal_lump"),
        0
    );
    assert_eq!(old.vehicle_gauge(oid), None);
    let obeside = old
        .vehicle(oid)
        .context("old airboat")?
        .parts
        .iter()
        .filter_map(|p| old.vehicle(oid)?.position(p.offset))
        .find_map(|p| {
            [
                Direction::North,
                Direction::South,
                Direction::East,
                Direction::West,
            ]
            .into_iter()
            .filter_map(|d| p.neighbor(d))
            .find(|&q| old.vehicle_at(q).is_none() && old.map().standing_cost(q).is_some())
        })
        .context("tile beside old airboat")?;
    old.place_item(obeside, coal, 1)?;
    while old.player.x < obeside.x {
        old.apply(crate::Action::Step(Direction::East));
    }
    while old.player.x > obeside.x {
        old.apply(crate::Action::Step(Direction::West));
    }
    while old.player.y < obeside.y {
        old.apply(crate::Action::Step(Direction::South));
    }
    while old.player.y > obeside.y {
        old.apply(crate::Action::Step(Direction::North));
    }
    let ocoal = old
        .instances()
        .find(|it| it.kind == coal)
        .context("old coal")?
        .id;
    assert!(!old.solid_fuel_item(oid, ocoal));
    assert!(old
        .vehicle_action(
            oid,
            Refuel {
                item: ocoal,
                amount: 10,
            },
        )
        .is_err());
    Ok(())
}

/// Checks: `open_air_beside` leaves visited zones and drawn areas unchanged when
/// `ensure_floor` fails after `ground_beside` has already drawn the neighboring
/// ground. Why: without atomic staging, a mid-climb failure leaks partial ground
/// or lower air floors into the live world. How: climb two floors up, prove on a
/// clone that `ground_beside` succeeds, drop `settlement` so `ensure_floor` fails,
/// call `open_air_beside`, and assert zones and `unsaved_state` match exactly.
#[test]
fn open_air_beside_rolls_back_on_error() -> Result<()> {
    let (_, mut world, _, maps) = new_world()?;
    world.drive_scenario_vehicle(maps, UP)?;
    world.drive_scenario_vehicle(maps, UP)?;
    world.settlement = None;
    let mut probe = world.clone();
    let drawn = probe.ground_beside(Some(maps), Direction::East)?;
    assert!(
        drawn.is_some(),
        "ground_beside must succeed to exercise rollback"
    );
    assert!(probe.visited_zones().count() > world.visited_zones().count());

    let zones_before: Vec<String> = world.visited_zones().map(str::to_owned).collect();
    let unsaved_before = serde_json::to_vec(&world.unsaved_state())?;
    let err = world
        .open_air_beside(Some(maps), Direction::East)
        .unwrap_err();
    assert!(err.to_string().contains("no settlement"), "{err}");
    let zones_after: Vec<String> = world.visited_zones().map(str::to_owned).collect();
    let unsaved_after = serde_json::to_vec(&world.unsaved_state())?;
    assert_eq!(zones_after, zones_before);
    assert_eq!(unsaved_after, unsaved_before);
    Ok(())
}
