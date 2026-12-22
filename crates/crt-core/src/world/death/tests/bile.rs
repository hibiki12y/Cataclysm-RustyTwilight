//! Shelter from a bile burst that a sword fight cannot set up.
use super::*;
use crate::{
    community::CommunityCatalog,
    vehicles::{VehicleAction, VehicleCatalog},
    Calendar, CombatCondition, Direction, Survivor, Wave,
};

fn game(gap: u16) -> World<'static> {
    seeded(gap, 5)
}

fn seeded(gap: u16, seed: u64) -> World<'static> {
    let data = checkout();
    let cell = Cell {
        terrain: data.terrain("t_dirt").unwrap(),
        furniture: None,
    };
    let map = Map::from_cells(data, 12, 12, vec![cell; 144]);
    let mut w = World::new(map, Point { x: 5, y: 5 }).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_lifecycle(seed).unwrap();
    w.enable_death_effects().unwrap();
    w.spawn_monster(Point { x: 5 + gap, y: 5 }, "mon_boomer_huge")
        .unwrap();
    w
}

fn effects(w: &World<'_>) -> Vec<CombatCondition> {
    w.combat_conditions().into_keys().collect()
}

/// Bile reaches the squares beside the boomer and no farther. The survivor
/// keeps clean eyes at two squares, also in a world without weather, where
/// the burst leaves no cloud.
#[test]
fn one_free_square_keeps_the_bile_away() {
    use CombatCondition::*;
    for (gap, expected) in [(1, vec![Blinded, Glowing]), (2, vec![])] {
        let mut w = game(gap);
        assert!(w.kill_monster(0));
        assert_eq!(effects(&w), expected, "{gap}");
    }
}

/// An open cart does not protect its driver. The same seat with an NBC seal
/// does.
#[test]
fn only_a_sealed_cabin_keeps_the_driver_clean() {
    use CombatCondition::*;
    for (seal, expected) in [("", vec![Blinded, Glowing]), ("NOFIELDS", vec![])] {
        let cart = VehicleCatalog::from_json(
            &json!([
                {"type":"vehicle_part","id":"frame","item":"frame","durability":40},
                {"type":"vehicle_part","id":"seat","item":"frame","durability":40,
                 "flags":["BOARDABLE","CONTROLS"]},
                {"type":"vehicle_part","id":"seal","item":"frame","durability":40,
                 "flags":[seal]},
                {"type":"vehicle","id":"cart","parts":[
                    {"x":0,"y":0,"parts":["frame","seat","seal"]}
                ]}
            ])
            .to_string(),
        )
        .unwrap();
        let mut w = game(1);
        w.player = Point { x: 4, y: 5 };
        w.enable_vehicles(&cart, Calendar::default()).unwrap();
        let id = w
            .spawn_vehicle("cart", Point { x: 5, y: 5 }, Direction::East, 0)
            .unwrap();
        w.vehicle_action(id, VehicleAction::Board).unwrap();
        assert_eq!(w.player, Point { x: 5, y: 5 });
        assert!(w.kill_monster(0));
        assert_eq!(effects(&w), expected, "{seal}");
    }
}

/// The pressure breaks planks over deep water, but never under a person. The
/// guard and the survivor keep their planks in every death, and the free
/// squares beside them lose theirs in some.
#[test]
fn planks_hold_under_people() {
    let people = CommunityCatalog::from_json(
        &json!([
            {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
            {"type":"npc","id":"guard","name_suffix":"guard","class":"helper","faction":"camp"}
        ])
        .to_string(),
    )
    .unwrap();
    let guard = Point { x: 6, y: 4 };
    let mut broken = 0;
    for seed in 0..100 {
        let mut w = seeded(1, seed);
        w.enable_settlement(Calendar::default()).unwrap();
        let planks = Cell {
            terrain: checkout().terrain("t_pontoon_dp").unwrap(),
            furniture: None,
        };
        for p in (4..7).flat_map(|y| (5..8).map(move |x| Point { x, y })) {
            w.map.rebuild_tile(p, planks);
        }
        w.enable_community(&people).unwrap();
        w.spawn_npc("guard", guard).unwrap();
        assert!(w.kill_monster(0));
        assert!(w.npc_at(guard).is_some());
        for p in [guard, w.player] {
            assert_eq!(w.map.at(p).unwrap().terrain.id, "t_pontoon_dp", "{seed}");
        }
        broken += (4..7)
            .flat_map(|y| (5..8).map(move |x| Point { x, y }))
            .filter(|&p| w.map.at(p).unwrap().terrain.id == "t_water_dp")
            .count();
    }
    assert!(broken > 0);
}

/// Three-square bicycles with real parts. The first has its rider in the
/// middle. The other two carry the rider in front, without and with a seal.
fn garage() -> &'static VehicleCatalog {
    static DATA: OnceLock<VehicleCatalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json/vehicleparts");
        let mut rows = vec![];
        for file in std::fs::read_dir(root).unwrap() {
            let text = std::fs::read_to_string(file.unwrap().path()).unwrap();
            let parts: Vec<serde_json::Value> = serde_json::from_str(&text).unwrap();
            rows.extend(parts.into_iter().filter(|p| p["type"] == "vehicle_part"));
        }
        for (id, seat, seal) in [
            ("bicycle", 1, None),
            ("open", 2, None),
            ("sealed", 2, Some("NBC_seal")),
        ] {
            let saddle: Vec<_> = ["frame_vertical", "saddle", "foot_pedals", "controls"]
                .into_iter()
                .chain(seal)
                .collect();
            let wheel = ["frame_vertical", "wheel_bicycle"];
            rows.push(json!({"type":"vehicle","id":id,"parts":[
                {"x":0,"y":0,"parts":wheel},
                {"x":3 - seat,"y":0,"parts":wheel},
                {"x":seat,"y":0,"parts":saddle}
            ]}));
        }
        VehicleCatalog::from_json(&json!(rows).to_string()).unwrap()
    })
}

const COWS: [Point; 6] = [
    Point { x: 14, y: 9 },
    Point { x: 14, y: 11 },
    Point { x: 15, y: 9 },
    Point { x: 16, y: 9 },
    Point { x: 15, y: 11 },
    Point { x: 16, y: 11 },
];

/// A road with a bicycle on x = 10 to 12 that will drive east.
fn road(
    seed: u64,
    vehicle: &str,
    boomer: Point,
    cows: &[Point],
    mine: Option<Point>,
) -> World<'static> {
    let data = checkout();
    let cell = Cell {
        terrain: data.terrain("t_pavement").unwrap(),
        furniture: None,
    };
    let mut map = Map::from_cells(data, 24, 20, vec![cell; 480]);
    map.initial_traps
        .extend(mine.map(|position| crate::TrapPlacement {
            position,
            id: "tr_landmine",
        }));
    let mut w = World::new(map, Point { x: 10, y: 9 }).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_lifecycle(seed).unwrap();
    w.enable_death_effects().unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_vehicles(garage(), Calendar::default()).unwrap();
    if mine.is_some() {
        w.enable_ranged().unwrap();
        w.enable_traps(seed).unwrap();
        w.enable_vehicle_hazards(seed).unwrap();
    }
    w.spawn_monster(boomer, "mon_boomer").unwrap();
    for &at in cows {
        w.spawn_monster(at, "mon_cow").unwrap();
    }
    w.spawn_vehicle(vehicle, Point { x: 10, y: 10 }, Direction::East, 0)
        .unwrap();
    w
}

/// Roll one square, then accelerate to two. The other creatures stand still
/// until the collision. Return the squares of the second turn.
fn run_over(w: &mut World<'_>) -> u8 {
    for m in &mut w.zombies {
        m.stats.speed = 0;
    }
    let drive = VehicleAction::Drive {
        steer: 0,
        throttle: 1,
    };
    for action in [VehicleAction::Board, VehicleAction::Start, drive] {
        w.vehicle_action(1, action).unwrap();
        assert_eq!(w.kills(), 0);
    }
    let report = w.vehicle_action(1, drive).unwrap();
    assert!(w.kills() > 0);
    for m in &mut w.zombies {
        m.stats.speed = m.definition.unwrap().stats().speed;
    }
    report.moved
}

/// The bicycle rolls another square and then hits a boomer between cows. A cow
/// that staggers must not end up inside the bicycle, because such a save
/// cannot be loaded. The same drive over a mine kills the boomer beside it.
#[test]
fn nobody_staggers_into_a_moving_vehicle() {
    let boomer = Point { x: 15, y: 10 };
    for mine in [None, Some(Point { x: 14, y: 10 })] {
        let mut staggered = 0;
        for seed in 0..200 {
            let initial = road(seed, "bicycle", boomer, &COWS, mine);
            let mut w = initial.clone();
            assert_eq!(run_over(&mut w), 1);
            for m in w.monsters() {
                assert!(w.vehicle_at(m.position).is_none(), "{mine:?} {seed}");
                staggered += u32::from(!COWS.contains(&m.position));
            }
            let saved = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
            let mut copy = initial;
            copy.restore_snapshot(&serde_json::from_slice(&saved).unwrap(), |_| unreachable!())
                .unwrap();
            assert_eq!(
                serde_json::to_vec(&copy.snapshot().unwrap()).unwrap(),
                saved
            );
        }
        assert!(staggered > 0);
    }
}

/// The seal protects the seat where the vehicle is now, also when it rolled
/// before it hit the boomer in the same turn.
#[test]
fn a_seal_moves_with_the_vehicle() {
    for (vehicle, blind) in [("open", true), ("sealed", false)] {
        for (x, moved) in [(14, 0), (15, 1)] {
            let mut w = road(5, vehicle, Point { x, y: 10 }, &[], None);
            assert_eq!(run_over(&mut w), moved, "{vehicle} {x}");
            assert_eq!(!effects(&w).is_empty(), blind, "{vehicle} {x}");
        }
    }
}
