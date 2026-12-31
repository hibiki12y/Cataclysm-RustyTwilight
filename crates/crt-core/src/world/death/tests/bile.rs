//! Shelter from a bile burst that a sword fight cannot set up.
use super::*;
use crate::{
    community::CommunityCatalog,
    vehicles::{VehicleAction, VehicleCatalog},
    Calendar, CombatCondition, Direction, ExplosionStats, PulseRadii, Survivor, Wave,
    MOVES_PER_TURN,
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

/// One seat, with or without an NBC seal.
fn cart(seal: &str) -> VehicleCatalog {
    VehicleCatalog::from_json(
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
    .unwrap()
}

/// An open cart does not protect its driver. The same seat with an NBC seal
/// does.
#[test]
fn only_a_sealed_cabin_keeps_the_driver_clean() {
    use CombatCondition::*;
    for (seal, expected) in [("", vec![Blinded, Glowing]), ("NOFIELDS", vec![])] {
        let mut w = game(1);
        w.player = Point { x: 4, y: 5 };
        w.enable_vehicles(&cart(seal), Calendar::default()).unwrap();
        let id = w
            .spawn_vehicle("cart", Point { x: 5, y: 5 }, Direction::East, 0)
            .unwrap();
        w.vehicle_action(id, VehicleAction::Board).unwrap();
        assert_eq!(w.player, Point { x: 5, y: 5 });
        assert!(w.kill_monster(0));
        assert_eq!(effects(&w), expected, "{seal}");
    }
}

fn people() -> CommunityCatalog {
    CommunityCatalog::from_json(
        &json!([
            {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
            {"type":"faction","id":"gang","name":"gang","likes_u":0,"respects_u":0,
             "relations":{"your_followers":{"kill on sight":true}}},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
            {"type":"npc","id":"guard","name_suffix":"guard","class":"helper","faction":"camp"},
            {"type":"npc","id":"thug","name_suffix":"thug","class":"helper","faction":"gang"}
        ])
        .to_string(),
    )
    .unwrap()
}

/// The pressure breaks planks over deep water, but never under a person. The
/// guard and the survivor keep their planks in every death, and the free
/// squares beside them lose theirs in some.
#[test]
fn planks_hold_under_people() {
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
        w.enable_community(&people()).unwrap();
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
    // A mine kills every cow beside the boomer, so nobody would be left to
    // look at. Hulks survive it.
    let neighbor = mine.map_or("mon_cow", |_| "mon_zombie_hulk");
    for &at in cows {
        w.spawn_monster(at, neighbor).unwrap();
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

/// Out of reach of the survivor, with one resident beside it and one at two
/// squares.
const LAIR: Point = Point { x: 9, y: 5 };
const BESIDE: Point = Point { x: 9, y: 4 };
const APART: Point = Point { x: 9, y: 7 };

/// A boomer in its lair and residents at the given places.
fn camp(seed: u64, source: &str, residents: &[(&str, Point)]) -> World<'static> {
    let mut w = seeded(4, seed);
    w.zombies.clear();
    w.spawn_monster(LAIR, source).unwrap();
    w.enable_community(&people()).unwrap();
    for &(who, at) in residents {
        let id = w.spawn_npc(who, at).unwrap();
        w.clear_npc_gear(id);
    }
    w
}

/// A huge boomer blinds the resident beside it for 25 seconds and makes them
/// glow for four minutes, as in BN. An ordinary boomer leaves residents
/// clean. The effects survive a reload and leave nothing behind in the save.
#[test]
fn a_huge_burst_soils_the_residents_beside_it() {
    use CombatCondition::*;
    let residents = [("guard", BESIDE), ("guard", APART)];
    let mut plain = camp(5, "mon_boomer", &residents);
    assert!(plain.kill_monster(0));
    assert!(plain.resident_conditions(1).is_empty());

    let start = camp(5, "mon_boomer_huge", &residents);
    let mut w = start.clone();
    assert!(w.kill_monster(0));
    let expected = [(Blinded, 2500), (Glowing, 24_000)];
    assert!(w.resident_conditions(1).into_iter().eq(expected));
    assert!(w.resident_conditions(2).is_empty());
    let mut w = resume(start.clone(), &w);
    w.advance_time(2400).unwrap();
    assert!(w
        .resident_conditions(1)
        .into_iter()
        .eq([(Blinded, 100), (Glowing, 21_600)]));
    w.advance_time(100).unwrap();
    let mut w = resume(start.clone(), &w);
    assert!(w.resident_conditions(1).into_iter().eq([(Glowing, 21_500)]));
    w.advance_time(21_500).unwrap();
    let w = resume(start, &w);
    assert!(w.resident_conditions(1).is_empty());
    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert!(saved["community"]["npcs"][0].get("features").is_none());
}

/// No burst can explain a longer effect, an effect without bile, one that is
/// already over or one on a dead resident. The same save loads unchanged.
#[test]
fn impossible_bile_on_a_resident_is_refused() {
    let start = camp(5, "mon_boomer_huge", &[("guard", BESIDE)]);
    let mut w = start.clone();
    assert!(w.kill_monster(0));
    w.advance_time(300).unwrap();
    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let load = |row: Option<Value>, hp: Option<u16>| {
        let mut saved = saved.clone();
        let npc = &mut saved["community"]["npcs"][0];
        if let Some(row) = row {
            npc["features"]["bile"] = row;
        }
        if let Some(hp) = hp {
            npc["hp"] = json!(hp);
        }
        let mut next = start.clone();
        next.restore_snapshot(&serde_json::from_value(saved)?, |_| unreachable!())
    };
    load(None, None).unwrap();
    load(Some(json!({"blinded":2800,"glowing":24_300})), None).unwrap();
    for row in [
        json!({"blinded":2801}),
        json!({"glowing":24_301}),
        json!({"blinded":300}),
        json!({"dazed":400}),
        json!({}),
    ] {
        let error = load(Some(row.clone()), None).unwrap_err().to_string();
        assert_eq!(error, "invalid bile on a resident", "{row}");
    }
    assert!(load(None, Some(0)).is_err());
}

/// A resident who dies with bile on them loses it at once, not with the next
/// passing of time. A save made in between must load.
#[test]
fn the_dead_lose_their_bile_at_once() {
    let start = camp(5, "mon_boomer_huge", &[("guard", BESIDE)]);
    let mut w = start.clone();
    assert!(w.kill_monster(0));
    assert!(!w.resident_conditions(1).is_empty());
    w.hurt_npc(1, u16::MAX);
    let w = resume(start, &w);
    assert!(w.resident_conditions(1).is_empty());
}

/// A robber with bile in the eyes stands still until it wears off. Beside an
/// ordinary boomer the same robber comes at once.
#[test]
fn a_blinded_robber_loses_sight_of_the_survivor() {
    let after = |source: &str, moves: &[u32]| {
        let mut w = camp(5, source, &[("thug", BESIDE)]);
        assert!(w.kill_monster(0));
        assert!(w.npc(1).unwrap().hostile);
        for &moves in moves {
            w.advance_time(moves).unwrap();
        }
        w.npc(1).unwrap().position
    };
    assert_ne!(after("mon_boomer", &[300]), BESIDE);
    assert_eq!(after("mon_boomer_huge", &[2400]), BESIDE);
    assert_ne!(after("mon_boomer_huge", &[2400, 300]), BESIDE);
}

/// Somebody at work notices a robber close by after one turn. Bile in the eyes
/// of the robber must not change that. Otherwise the whole job passes in one
/// step, and the robber recovers and kills the survivor in the middle of it.
#[test]
fn work_stops_beside_a_blinded_robber() {
    let start = camp(5, "mon_boomer_huge", &[("thug", BESIDE)]);
    for blind in [false, true] {
        for timed in [false, true] {
            let mut w = start.clone();
            if timed {
                w.enable_death_spawns().unwrap();
            }
            if blind {
                assert!(w.kill_monster(0));
            } else {
                w.zombies.clear();
            }
            let (now, hp) = (w.elapsed_moves, w.hp());
            assert!(!w.advance_guided_activity(60_000, |_| true).unwrap());
            assert_eq!(w.elapsed_moves - now, 100, "{blind} {timed}");
            assert_eq!(w.hp(), hp, "{blind} {timed}");
        }
    }
}

/// The goo shows a resident in the dark. The survivor sees them six squares
/// away, two more than a moonless night allows, until the glow ends, but not
/// the one who stood apart.
#[test]
fn a_glowing_resident_can_be_seen_at_night() {
    let mut w = camp(5, "mon_boomer_huge", &[("guard", BESIDE), ("guard", APART)]);
    w.player = Point { x: 3, y: 4 };
    w.enable_senses(Calendar::new(0, 0, 14).unwrap()).unwrap();
    assert!(!w.can_see(BESIDE));
    assert!(w.kill_monster(0));
    assert!(w.can_see(BESIDE));
    assert!(!w.can_see(APART));
    w.advance_time(24_000).unwrap();
    assert!(!w.can_see(BESIDE));
}

/// The survivor waits in the dark while a companion beside the boomer starts to
/// glow and later walks closer. Each time the light shows new ground, and the
/// map memory must keep it at once. A reload looks around afresh, so `resume`
/// finds every square that the running game forgot. The world has no passive
/// lights, because the glow must not depend on that rule.
#[test]
fn the_light_of_a_glowing_resident_fills_the_map_memory() {
    // A companion walks over in the dark. A robber cannot see the survivor.
    let mut start = camp(5, "mon_boomer_huge", &[("guard", BESIDE)]);
    start.npc_mut(1).duty = crate::community::Duty::Follow;
    start.player = Point { x: 3, y: 9 };
    start
        .enable_senses(Calendar::new(0, 0, 14).unwrap())
        .unwrap();
    let known = |w: &World<'_>| {
        let state = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let trace = &state["senses"]["zones"][w.active_zone()];
        let legacy = trace["memory"].as_object().map_or(0, serde_json::Map::len);
        let rle: usize = trace["memory_runs"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|run| run[1].as_u64().unwrap() as usize)
            .sum();
        legacy + rle
    };
    let mut w = start.clone();
    let dark = known(&w);
    assert!(w.kill_monster(0));
    w.advance_time(100).unwrap();
    let glowing = known(&resume(start.clone(), &w));
    assert!(glowing > dark);

    // Three more steps lead towards the survivor, before the first blow.
    w.advance_time(2300).unwrap();
    for _ in 0..3 {
        w.advance_time(100).unwrap();
        resume(start.clone(), &w);
    }
    assert_ne!(w.npc(1).unwrap().position, BESIDE);
    assert!(known(&w) > glowing);
}

/// Goggles keep the bile out of the eyes, but the goo finds bare skin. A
/// passenger in a sealed cabin stays clean, one in an open cart does not.
#[test]
fn gear_and_a_sealed_cabin_protect_residents() {
    use CombatCondition::*;
    let mut blinded = [0; 2];
    for seed in 0..40 {
        for goggles in [false, true] {
            let mut w = camp(seed, "mon_boomer_huge", &[("guard", BESIDE)]);
            w.enable_vehicles(&cart(""), Calendar::default()).unwrap();
            if goggles {
                let id = w
                    .place_single_by_id(Point { x: 5, y: 6 }, "survivor_goggles")
                    .unwrap();
                w.store_cargo(id).unwrap();
                w.npc_mut(1).gear = Some(crate::world::community::NpcGear {
                    worn: vec![id],
                    ..Default::default()
                });
            }
            assert!(w.kill_monster(0));
            let effects = w.resident_conditions(1);
            blinded[usize::from(goggles)] += u32::from(effects.contains_key(&Blinded));
            assert!(effects.contains_key(&Glowing));
        }
    }
    assert_eq!(blinded, [40, 0]);

    for (seal, clean) in [("", false), ("NOFIELDS", true)] {
        let mut w = camp(5, "mon_boomer_huge", &[("guard", BESIDE)]);
        w.enable_vehicles(&cart(seal), Calendar::default()).unwrap();
        w.npc_mut(1).position = APART;
        w.spawn_vehicle("cart", BESIDE, Direction::East, 0).unwrap();
        w.npc_mut(1).position = BESIDE;
        let seat = w.vehicle_at(BESIDE).unwrap().parts[0].offset;
        let fleet = w.fleet.as_mut().unwrap();
        fleet.state.passengers.insert(1, seat);
        assert!(w.kill_monster(0));
        assert_eq!(w.resident_conditions(1).is_empty(), clean, "{seal}");
    }
}

/// A spinning strike hits everybody who stood beside the survivor when it
/// began. The boomer dies first or second, and its burst can stagger a zombie
/// out of reach before the blow on that zombie. BN strikes it all the same.
/// The outcome is equal for bare hands and for a weapon with named attacks,
/// and the save with the reported attack loads.
#[test]
fn a_sweep_hits_the_neighbors_that_its_burst_staggers() {
    let spin = checkout().technique("SPIN").unwrap();
    let ring = [(6, 5), (6, 4), (6, 6)].map(|(x, y)| Point { x, y });
    for weapon in [None, Some("radiant_blade")] {
        for boomer in 0..2 {
            let mut escaped = 0;
            for seed in 0..80 {
                let mut start = seeded(4, seed);
                start.zombies.clear();
                start.enable_weapon_attacks().unwrap();
                if let Some(id) = weapon {
                    let kind = checkout().item_kind(id).unwrap();
                    let id = start.give_starting_item(kind).unwrap();
                    start.wield_starting_item(id).unwrap();
                }
                for (i, at) in ring.into_iter().enumerate() {
                    let kind = ["mon_zombie", "mon_boomer"][usize::from(i == boomer)];
                    start.spawn_monster(at, kind).unwrap();
                }
                start.zombies[boomer].hp = 1;
                let mut w = start.clone();
                w.combat_state().rolls = crate::random::Random(seed);
                let outcome = w.strike_with_technique(0, Some(spin), 0, Some(&mut 0), false, None);
                if outcome == Outcome::Missed {
                    continue;
                }
                let attacks = &w.combat_report().unwrap().attacks;
                assert_eq!(attacks.len(), 3, "{weapon:?} {boomer} {seed}");
                escaped += w
                    .monsters()
                    .iter()
                    .filter(|m| m.position.x.abs_diff(w.player.x) > 1)
                    .count();
                resume(start, &w);
            }
            assert!(escaped > 0, "{weapon:?} {boomer}");
        }
    }
}

/// Pressure reaches everybody at once. A boomer that dies in it may push its
/// neighbors aside, but they must be hurt as they stood when the blast went
/// off, neither spared nor hit harder. A yard without the boomer shows how
/// much each square takes.
#[test]
fn a_burst_does_not_move_anyone_through_the_same_blast() {
    let center = Point { x: 9, y: 5 };
    let mut pushed = 0;
    for seed in 0..60 {
        let mut w = seeded(1, seed);
        w.player = Point { x: 0, y: 11 };
        w.zombies[0].hp = 1;
        for p in [
            (5, 4),
            (5, 5),
            (5, 6),
            (6, 4),
            (6, 6),
            (7, 4),
            (7, 5),
            (7, 6),
        ] {
            w.spawn_monster(Point { x: p.0, y: p.1 }, "mon_zombie")
                .unwrap();
        }
        let mut calm = w.clone();
        calm.zombies.remove(0);
        let stood: Vec<_> = calm.zombies.iter().map(|m| m.position).collect();
        for w in [&mut w, &mut calm] {
            w.blast_at(center, ExplosionStats::pressure(30, 3), 0);
        }
        let health = |w: &World<'_>| w.zombies.iter().map(|m| m.hp).collect::<Vec<_>>();
        assert_eq!(health(&w), health(&calm), "{seed}");
        assert!(calm.zombies.iter().any(|m| m.hp < 80));
        assert!(calm.zombies.iter().any(|m| m.hp == 80));
        let moved = w.zombies.iter().zip(&stood);
        pushed += moved.filter(|(m, &p)| m.position != p).count();
    }
    assert!(pushed > 20, "{pushed}");
}

/// The same holds for an electromagnetic pulse. It destroys a robot whose
/// explosion bursts a boomer, and the boomer pushes another robot from the
/// last square of the pulse. That robot must still be hit.
#[test]
fn a_burst_does_not_move_a_robot_out_of_the_pulse() {
    let center = Point { x: 2, y: 5 };
    let radii = PulseRadii {
        emp: Some(5),
        scrambler: None,
    };
    let mut pushed = 0;
    for seed in 0..60 {
        let mut w = seeded(4, seed);
        w.player = Point { x: 0, y: 11 };
        w.enable_ranged().unwrap();
        w.enable_robot_pulses(seed).unwrap();
        w.zombies.clear();
        w.enable_death_spawns().unwrap();
        w.enable_death_blasts().unwrap();
        let edge = Point { x: 7, y: 5 };
        for (x, id) in [
            (5, "mon_hazmatbot"),
            (6, "mon_boomer"),
            (7, "mon_hazmatbot"),
        ] {
            w.spawn_monster(Point { x, y: 5 }, id).unwrap();
        }
        w.zombies[0].hp = 1;
        w.zombies[1].hp = 1;
        w.zombies[2].hp = 5000;
        w.apply_pulses(center, radii, 0, true);
        let [robot] = &w.zombies[..] else {
            panic!("{seed}: {:?}", w.zombies)
        };
        // Ten dice of the pulse, or 20 from the explosion of the other robot.
        let pulse = w.combat_report().unwrap().attacks.iter().filter(|a| {
            a.damage
                .iter()
                .any(|d| d.kind == crate::DamageType::Electric)
        });
        assert_eq!(pulse.count(), 2, "{seed}");
        pushed += usize::from(robot.position != edge);
    }
    assert!(pushed > 0);
}

/// A summoned creature dies without a body, without a record and also without
/// a burst. A load allows owed moves only for recorded deaths, so a summoned
/// boomer may delay nobody. An ordinary one on the same square does, and the
/// game loads after either death.
#[test]
fn a_summoned_boomer_delays_nobody() {
    let near = Point { x: 10, y: 5 };
    for summoned in [true, false] {
        let mut start = seeded(4, 5);
        start.spawn_monster(near, "mon_zombie").unwrap();
        let mut w = start.clone();
        let mut dying = 0;
        if summoned {
            dying = w.zombies.len();
            let slot = crate::world::lifecycle::SlotRange::Summons.start();
            let def = checkout().monster_definition("mon_boomer_huge").unwrap();
            let mut boomer = Monster::from_definition(slot, Point { x: 10, y: 6 }, def);
            let spell = json!({"friendly":true,"spell":"call","level":1,"cast_at":0,"until":6000});
            boomer.summon = Some(serde_json::from_value(spell).unwrap());
            w.zombies.push(boomer);
        }
        assert!(w.kill_monster(dying));
        let neighbor = w.zombies.iter().find(|m| m.kind.id() == "mon_zombie");
        assert_eq!(neighbor.unwrap().move_debt_hundredths() == 0, summoned);
        resume(start, &w);
    }
}

/// What: a revived boomer that upgrades to a non-boomer species still keeps
/// its prior bile-burst debt bound on reload, and `validate_move_balance`
/// allows gait debt stacked with boomer daze.
/// Why: matches `#44` P0-2 / `#46` P0-1 (`todo.md:1975`).
/// How: kill a `mon_boomer` beside a `mon_zombie`, pick a seed where it
/// upgrades to `mon_gas_zombie`/`mon_zomballoon`, advance past revival and
/// upgrade, inject the boomer `BURST_DAZE` debt onto the neighbor in the saved
/// JSON, verify reload succeeds, and check `gait + BURST_DAZE` directly.
#[test]
fn revived_upgraded_boomer_and_gait_daze_save_reload() {
    static MINI: OnceLock<Catalog> = OnceLock::new();
    let data = MINI.get_or_init(|| {
        Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_dirt","name":"dirt","move_cost":2,"symbol":".",
                    "flags":["TRANSPARENT"]},
                {"type":"terrain","id":"t_wall","name":"wall","move_cost":0,"symbol":"#",
                    "flags":["NOITEM"]},
                {"type":"MONSTER","id":"gas_z","default_faction":"zombie","hp":40,"speed":55,
                    "aggression":100,"morale":100,"melee_dice":1,"melee_dice_sides":1,
                    "flags":["REVIVES","SEES"]},
                {"type":"MONSTER","id":"boomer","default_faction":"zombie","hp":40,"speed":55,
                    "aggression":100,"morale":100,"melee_dice":1,"melee_dice_sides":1,
                    "death_function":["BOOMER","NORMAL"],
                    "upgrades":{"age_grow":1,"into":"gas_z"},"flags":["REVIVES","SEES"]},
                {"type":"MONSTER","id":"zombie","default_faction":"zombie","hp":40,"speed":70,
                    "aggression":100,"morale":100,"melee_dice":1,"melee_dice_sides":1,
                    "flags":["REVIVES","SEES","CLIMBS"]}
            ])
            .to_string(),
        )
        .unwrap()
    });
    let mut cells = vec![
        Cell {
            terrain: data.terrain("t_dirt").unwrap(),
            furniture: None,
        };
        144
    ];
    let wall = data.terrain("t_wall").unwrap();
    for x in 0..12 {
        cells[4 * 12 + x].terrain = wall;
    }
    let mut start = World::new(Map::from_cells(data, 12, 12, cells), Point { x: 0, y: 0 }).unwrap();
    start.enable_wave(Wave::CURRENT).unwrap();
    start.set_survivor(Survivor::new(data)).unwrap();
    start.enable_injuries().unwrap();
    start.enable_combat().unwrap();
    start.enable_monster_tactics().unwrap();
    start.enable_advanced_tactics().unwrap();
    start.enable_lifecycle(7).unwrap();
    start.enable_death_effects().unwrap();
    start.spawn_monster(Point { x: 8, y: 8 }, "boomer").unwrap();
    start.spawn_monster(Point { x: 9, y: 8 }, "zombie").unwrap();

    let mut w = start.clone();
    assert!(w.kill_monster(0));
    assert_eq!(w.corpses().count(), 1);
    assert_eq!(
        w.zombies[0].move_debt_hundredths(),
        u64::from(BURST_DAZE) * u64::from(MOVES_PER_TURN)
    );
    // Advance past the 6h revival and 1-day upgrade behind the wall.
    let wait = 2 * 24 * 3600 * MOVES_PER_TURN;
    w.advance_time(wait).unwrap();
    assert!(w.hp > 0);
    let upgraded = w.zombies.iter().find(|m| m.spawn_index == 0).unwrap();
    assert_eq!(upgraded.kind.id(), "gas_z");
    assert_eq!(upgraded.definition.unwrap().bile_bursts(), 0);
    let mut raw = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let zombie = raw["zones"][0]["monsters"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|m| m["slot"] == 1)
        .unwrap();
    zombie["credit"] = json!(0);
    zombie["timers"] = json!({
        "ready": {},
        "holding_until": 0,
        "pet_push_debt": u64::from(BURST_DAZE) * u64::from(MOVES_PER_TURN)
    });
    let snap = serde_json::from_value(raw).unwrap();
    let mut resumed = start.clone();
    resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();

    // Direct gait + daze sum check: a monster holding both gait debt and one
    // boomer burst daze must pass `validate_move_balance`, and +1 must fail.
    let mut gait_world = start;
    gait_world.elapsed_moves = 1000;
    let gait = gait_world.gait_debt_limit(&gait_world.zombies[1]);
    assert!(gait > 0);
    let daze = u64::from(BURST_DAZE) * u64::from(MOVES_PER_TURN);
    let mut m = gait_world.zombies[1].clone();
    m.credit = 0;
    m.timers.move_debt = gait + daze;
    assert!(gait_world.validate_move_balance(&m, 1).is_ok());
    m.timers.move_debt = gait + daze + 1;
    assert!(gait_world.validate_move_balance(&m, 1).is_err());
}
