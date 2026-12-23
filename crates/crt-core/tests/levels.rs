//! Campaign floors, travel costs, parked supplies and vertical save recovery.
use crt_core::{
    overmap::{
        Frontier, LevelCoord, Overmap, RegionCoord,
        Vertical::{self, Down, Up},
    },
    Action, Catalog, Cell, Direction, Distance, MapLibrary, Outcome, Point, World,
};
use std::{path::Path, sync::OnceLock};

fn checkout() -> &'static (Catalog, MapLibrary) {
    static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load_with_maps(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
            .unwrap()
    })
}

const fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn valley(seed: u64, dir: Vertical) -> World<'static> {
    let home = Overmap::new(seed);
    let map = home.generate_layered(&checkout().0).unwrap();
    let mut world = World::new(map, home.vertical_access(dir).unwrap()).unwrap();
    world.set_manual_pickup(true);
    world
}

fn bytes(world: &World<'_>) -> Vec<u8> {
    serde_json::to_vec(&world.snapshot().unwrap()).unwrap()
}

fn walk(world: &mut World<'_>, goal: Point) {
    let route = world.walking_route(goal).unwrap();
    for step in route.steps {
        assert!(matches!(
            world.apply(Action::Step(step)),
            Outcome::Moved | Outcome::Opened
        ));
    }
    assert_eq!(world.player(), goal);
}

fn restore(world: &World<'_>, seed: u64) -> World<'static> {
    let plan = Frontier::new(seed);
    let (data, maps) = checkout();
    let mut restored = valley(seed, Down);
    restored
        .restore_snapshot(&serde_json::from_slice(&bytes(world)).unwrap(), |id| {
            let coord = LevelCoord::from_zone_id(id).unwrap();
            if coord.z == 0 {
                let surface = plan.generate(data, maps, coord.region)?;
                World::from_sector(surface.generated, surface.seed)
            } else {
                Ok(plan.generate_level(data, maps, coord)?.world)
            }
        })
        .unwrap();
    restored.validate_layered_zones().unwrap();
    assert_eq!(bytes(&restored), bytes(world));
    restored
}

/// Round-trip signed coordinates, preserving legacy ground ids while
/// rejecting aliases, out-of-range heights and wraparound.
#[test]
fn canonical_floor_ids() {
    let home = LevelCoord::surface(RegionCoord::VALLEY);
    assert_eq!(home.zone_id(), "valley");
    let surface = LevelCoord::surface(RegionCoord::new(-3, 8));
    assert_eq!(surface.zone_id(), "frontier/-3/8");
    for z in -10..=10 {
        let floor = LevelCoord { z, ..surface };
        assert_eq!(LevelCoord::from_zone_id(&floor.zone_id()), Some(floor));
        assert_eq!(floor.neighbor(Up).is_none(), z == 10);
        assert_eq!(floor.neighbor(Down).is_none(), z == -10);
    }
    for id in [
        "level/0/0/0",
        "level/0/0/-0",
        "level/0/00/1",
        "level/+1/2/3",
        "level/1/2/+1",
        "level/3/-0/1",
        "level/1/2/-11",
        "level/1/2/11",
        "level/1/2/1/",
        "level/1/2/01",
        "level/1/2",
    ] {
        assert!(LevelCoord::from_zone_id(id).is_none(), "{id}");
    }
}

/// Compare all 14,400 squares and reject dives, air, ordinary floors and
/// the wrong direction. A rejected jump cannot even clear feedback.
#[test]
fn opt_in_access_changes_two_squares_only() {
    let (data, maps) = checkout();
    let om = Overmap::new(42);
    let old = om.generate_homestead(data).unwrap();
    let mut world = valley(42, Down);
    let mut changes = Vec::new();
    for y in 0..old.height() {
        for x in 0..old.width() {
            let at = p(x, y);
            let a = old.at(at).unwrap();
            let b = world.map().at(at).unwrap();
            assert_eq!(a.furniture.map(|f| &f.id), b.furniture.map(|f| &f.id));
            if a.terrain.id != b.terrain.id {
                changes.push((at, b.terrain.id.as_str()));
            }
        }
    }
    assert_eq!(
        changes,
        [(p(115, 28), "t_ladder_up"), (p(100, 76), "t_stairs_down")]
    );
    for id in [
        "t_water_dp",
        "t_open_air",
        "t_floor",
        "t_wood_stairs_up_broken",
    ] {
        let cell = Cell {
            terrain: data.terrain(id).unwrap(),
            furniture: None,
        };
        assert!(!Up.available(cell) && !Down.available(cell), "{id}");
    }
    assert!(world.can_travel_vertical(Down));
    assert!(!world.can_travel_vertical(Up));
    let before = bytes(&world);
    assert!(Frontier::new(42)
        .travel_vertical(&mut world, maps, Up)
        .is_err());
    assert_eq!(bytes(&world), before);
}

/// Walk through a real shelter door, leave a numbered battery downstairs,
/// return to the surface, save, then descend again to recover the same item.
#[test]
fn basement_keeps_the_door_and_physical_item() {
    let (data, maps) = checkout();
    let plan = Frontier::new(42);
    let mut world = valley(42, Down);
    let item = data.item_kind("light_disposable_cell").unwrap();
    let id = world.give_starting_item(item).unwrap();
    let outside = world.player();
    assert_eq!(plan.travel_vertical(&mut world, maps, Down).unwrap().z, -1);
    assert_eq!(world.elapsed_moves(), 100);
    let inside = world.player();
    assert_eq!(inside, p(11, 15));
    let door = p(14, 15);
    assert_eq!(world.map().standing_cost(door), None);
    walk(&mut world, p(15, 15));
    assert!(world.map().standing_cost(door).is_some());
    walk(&mut world, inside);
    assert_eq!(
        world.apply(Action::Drop {
            id,
            count: 1,
            position: inside
        }),
        Outcome::Dropped(item)
    );
    assert_eq!(world.instance(id).unwrap().position, Some(inside));
    assert_eq!(plan.travel_vertical(&mut world, maps, Up).unwrap().z, 0);
    assert_eq!(world.player(), outside);
    assert!(world.instance(id).is_none());
    let mut old = World::new(Overmap::new(42).generate(data).unwrap(), outside).unwrap();
    old.set_manual_pickup(true);
    assert!(old
        .restore_snapshot(&world.snapshot().unwrap(), |id| {
            Ok(plan
                .generate_level(data, maps, LevelCoord::from_zone_id(id).unwrap())?
                .world)
        })
        .is_err());
    let mut fresh = restore(&world, 42);
    for w in [&mut world, &mut fresh] {
        plan.travel_vertical(w, maps, Down).unwrap();
        assert_eq!(w.player(), inside);
        assert!(w.map().standing_cost(door).is_some());
        assert_eq!(w.instance(id).unwrap().position, Some(inside));
        assert_eq!(w.apply(Action::Pickup(id)), Outcome::PickedUp(item));
    }
    assert_eq!(bytes(&world), bytes(&fresh));
}

/// Ascend all six tower levels, resume midway and prove a missing seventh
/// floor leaves the clock and state untouched before the reverse trip.
#[test]
fn radio_tower_round_trip_and_resume() {
    let (_, maps) = checkout();
    let mut world = valley(42, Up);
    let plan = Frontier::new(42);
    let start = world.player();
    for z in 1..=3 {
        assert_eq!(plan.travel_vertical(&mut world, maps, Up).unwrap().z, z);
    }
    let mut fresh = restore(&world, 42);
    for w in [&mut world, &mut fresh] {
        for z in 4..=6 {
            assert_eq!(plan.travel_vertical(w, maps, Up).unwrap().z, z);
            assert_eq!(w.player(), p(11, 7));
        }
        assert_eq!(w.visited_zones().count(), 7);
        let before = bytes(w);
        assert!(plan.travel_vertical(w, maps, Up).is_err());
        assert_eq!(bytes(w), before);
        for z in (0..6).rev() {
            assert_eq!(plan.travel_vertical(w, maps, Down).unwrap().z, z);
        }
        assert_eq!(w.player(), start);
        assert_eq!(w.elapsed_moves(), 1200);
        w.validate_layered_zones().unwrap();
    }
    assert_eq!(bytes(&world), bytes(&fresh));
}

/// Test an actual turbine's gap beside a ladder. Sight crosses air, but
/// a step, route, spawn, drop or edited save cannot leave an actor there.
#[test]
fn open_air_is_not_a_walkable_floor() {
    let (data, maps) = checkout();
    let plan = Frontier::new(42);
    let coord = LevelCoord {
        region: RegionCoord::new(1, 2),
        z: 1,
    };
    let made = plan.generate_level(data, maps, coord).unwrap();
    let gap = p(12, 11);
    let ladder = p(13, 11);
    let map = made.world.map();
    assert_eq!(map.at(gap).unwrap().terrain.id, "t_open_air");
    assert!(map.sees(ladder, p(11, 11)));
    assert!(map.step_cost(ladder, gap, Distance::Circular).is_none());
    assert!(World::new(map.clone(), gap).is_err());
    let mut local = World::new(map.clone(), ladder).unwrap();
    assert!(!local.can_drop_at(gap));
    assert!(local.walking_route(gap).is_none());
    assert!(local.spawn_monster(gap, "mon_zombie").is_err());
    assert_eq!(local.apply(Action::Step(Direction::West)), Outcome::Blocked);
    assert_eq!(local.player(), ladder);
    let mut s = serde_json::to_value(local.snapshot().unwrap()).unwrap();
    s["zones"][0]["player"] = serde_json::to_value(gap).unwrap();
    let edited = serde_json::from_value(s).unwrap();
    assert!(local.restore_snapshot(&edited, |_| unreachable!()).is_err());
}

/// Use the seeded town footprints rather than guessed id suffixes. Walk
/// back down every turbine level and confirm the same region gets resumed.
#[test]
fn frontier_house_office_and_nine_storey_turbine() {
    let (data, maps) = checkout();
    let plan = Frontier::new(42);
    for (region, at, dir, height, expected) in [
        (
            RegionCoord::new(0, 1),
            p(8, 11),
            Down,
            1,
            "house_gardener_basement",
        ),
        (
            RegionCoord::new(-1, 0),
            p(15, 19),
            Up,
            1,
            "office_doctor_roof_1",
        ),
        (
            RegionCoord::new(1, 2),
            p(13, 11),
            Up,
            9,
            "wind_turbine_roof",
        ),
    ] {
        let mut w = valley(42, Down);
        let surface = plan.generate(data, maps, region).unwrap();
        let z = if dir == Up { height } else { -height };
        assert_eq!(maps.level_id(&surface.map_id, z), Some(expected));
        let other = if dir == Up { Down } else { Up };
        let dest = World::from_sector(surface.generated, surface.seed).unwrap();
        w.enter_zone_at(&region.zone_id(), Some(dest), at).unwrap();
        for _ in 0..height {
            plan.travel_vertical(&mut w, maps, dir).unwrap();
        }
        assert_eq!(w.level_coord(), Some(LevelCoord { region, z }));
        let mut w = restore(&w, 42);
        for _ in 0..height {
            plan.travel_vertical(&mut w, maps, other).unwrap();
        }
        assert_eq!(w.player(), at);
        assert_eq!(w.active_zone(), region.zone_id());
        assert_eq!(w.elapsed_moves(), 200 * height as u64);
    }
    let roof = LevelCoord {
        region: RegionCoord::new(0, 1),
        z: 1,
    };
    assert!(plan.generate_level(data, maps, roof).is_err());
}

/// An isolated top floor must fail validation even if the map and zone id
/// are otherwise valid and it has a downward ladder.
#[test]
fn disconnected_floor_is_invalid() {
    let (data, maps) = checkout();
    let second = LevelCoord {
        region: RegionCoord::VALLEY,
        z: 2,
    };
    let floor = Frontier::new(42)
        .generate_level(data, maps, second)
        .unwrap();
    let mut world = valley(42, Up);
    world
        .enter_zone(&second.zone_id(), Some(floor.world))
        .unwrap();
    assert!(world.validate_layered_zones().is_err());
}

/// Exercise mirrored shelter and relay footprints over a wider seed set.
#[test]
#[ignore = "extra layered campaign sweep"]
fn layered_valley_seed_sweep() {
    let (_, maps) = checkout();
    for seed in (0..16).chain([42, 54, 63, u64::MAX]) {
        let plan = Frontier::new(seed);
        for (dir, other, levels) in [(Down, Up, 1), (Up, Down, 6)] {
            let mut w = valley(seed, dir);
            let start = w.player();
            for _ in 0..levels {
                plan.travel_vertical(&mut w, maps, dir).unwrap();
            }
            let mut w = restore(&w, seed);
            for _ in 0..levels {
                plan.travel_vertical(&mut w, maps, other).unwrap();
            }
            assert_eq!(w.player(), start);
        }
    }
}

/// What: moves over stairs. Why: BN counts a move after every change of
/// level, and no ordinary step. How: climb two floors of the radio tower by
/// its stairs and come down one.
#[test]
fn each_flight_of_stairs_is_one_move() {
    let (_, maps) = checkout();
    let mut w = valley(42, Up);
    w.enable_wave(crt_core::Wave::CURRENT).unwrap();
    let plan = Frontier::new(42);
    for dir in [Up, Up, Down] {
        plan.travel_vertical(&mut w, maps, dir).unwrap();
    }
    let moves: Vec<_> = w
        .statistics()
        .unwrap()
        .rows()
        .filter_map(|(event, n)| match event {
            crt_core::Happening::Move { z, .. } => Some((*z, n)),
            _ => None,
        })
        .collect();
    assert_eq!(moves.iter().map(|&(_, n)| n).sum::<u64>(), 3);
    assert_eq!(moves.iter().map(|&(z, _)| z).max(), Some(2));
}
