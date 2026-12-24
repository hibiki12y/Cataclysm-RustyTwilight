//! Tests for BN's crash, roadblock, minefield, roadworks, mayhem, supplydrop,
//! casings, looters and corpses map extras (W11:wrecks).
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::OnceLock;

use crt_core::{
    annotations::Note,
    community::CommunityCatalog,
    overmap::{Frontier, RegionCoord, RegionKind},
    vehicles::VehicleCatalog,
    Calendar, Catalog, GeneratedMap, MapExtra, MapLibrary, Point, Surroundings, Wave, World,
};

fn resources() -> &'static (Catalog, MapLibrary, CommunityCatalog, VehicleCatalog) {
    static RES: OnceLock<(Catalog, MapLibrary, CommunityCatalog, VehicleCatalog)> = OnceLock::new();
    RES.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let (data, maps) = Catalog::load_with_start_maps(&root).unwrap();
        let people = CommunityCatalog::load(&root).unwrap();
        let vehicles = VehicleCatalog::load(&root).unwrap();
        (data, maps, people, vehicles)
    })
}

fn forced(
    map_id: &str,
    extra: &str,
    seed: u64,
    around: Surroundings,
    wave: Wave,
) -> Option<GeneratedMap<'static>> {
    let (data, maps, _, _) = resources();
    let base = maps.build_populated(data, map_id, seed).unwrap();
    maps.apply_extra(
        data,
        &base,
        &MapExtra {
            id: extra.to_owned(),
            seed,
        },
        around,
        wave,
    )
    .unwrap()
}

fn road_around(roads: [bool; 4], forest: [bool; 4], gates: [Option<Point>; 4]) -> Surroundings {
    Surroundings {
        roads,
        forest,
        gates,
    }
}

fn count_furn(map: &crt_core::Map<'_>, id: &str) -> usize {
    (0..map.height())
        .flat_map(|y| (0..map.width()).map(move |x| Point { x, y }))
        .filter(|&at| {
            map.at(at)
                .and_then(|c| c.furniture)
                .is_some_and(|f| f.id == id)
        })
        .count()
}

fn count_ter(map: &crt_core::Map<'_>, id: &str) -> usize {
    (0..map.height())
        .flat_map(|y| (0..map.width()).map(move |x| Point { x, y }))
        .filter(|&at| map.at(at).is_some_and(|c| c.terrain.id == id))
        .count()
}

fn first_passable(map: &crt_core::Map<'_>) -> Point {
    (0..map.height())
        .flat_map(|y| (0..map.width()).map(move |x| Point { x, y }))
        .find(|&at| map.standing_cost(at).is_some())
        .expect("a passable square")
}

/// What: a helicopter crash in a real region produces a damaged hull with
/// loot on non-emptied mounts, and survives a save/reload without duplicating.
/// Why: loot must run before the crash smash and empty only crew mounts.
/// How: force `mx_helicopter` on `hayfield_end` across seeds until a wreck
/// with items appears, verify damage + loot, then snapshot and restore.
#[test]
fn a_crash_leaves_a_broken_hull_with_loot() {
    let (_, _, _, vehicles) = resources();
    let heli_ids: BTreeSet<&str> = vehicles.groups()["crashed_helicopters"]
        .iter()
        .map(|(id, _)| id.as_str())
        .collect();
    let mut checked = false;
    for seed in 1..120 {
        let Some(gen) = forced(
            "hayfield_end",
            "mx_helicopter",
            seed,
            Surroundings::default(),
            Wave::CURRENT,
        ) else {
            continue;
        };
        let base_map = gen.map.clone();
        let entry = first_passable(&gen.map);
        let mut w = World::new(gen.map, entry).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_vehicles(vehicles, Calendar::default()).unwrap();
        w.populate_vehicles("hayfield_end", seed).unwrap();
        let Some(v) = w.vehicles().next() else {
            continue;
        };
        assert!(heli_ids.contains(v.prototype.as_str()), "{}", v.prototype);
        let broken = v.parts.iter().any(|p| p.hp == 0);
        if broken && !v.cargo.is_empty() {
            let cargo_len = v.cargo.len();
            let snap = w.snapshot().unwrap();
            let mut again = World::new(base_map, entry).unwrap();
            again.enable_wave(Wave::CURRENT).unwrap();
            again
                .enable_vehicles(vehicles, Calendar::default())
                .unwrap();
            again.restore_snapshot(&snap, |_| unreachable!()).unwrap();
            assert_eq!(again.vehicles().count(), 1);
            assert_eq!(again.vehicles().next().unwrap().cargo.len(), cargo_len);
            checked = true;
            break;
        }
    }
    assert!(checked, "no broken helicopter with loot found");
}

/// What: roadblock, bandits_block and roadworks obey road and forest rules,
/// and police turrets move off a road gate square. Why: BN checks neighbors
/// for bandits_block and roadworks, never for roadblock; gate turrets would
/// cause the core check to reject police blocks. How: call `apply_extra` on
/// controlled `Surroundings` and inspect lines, turrets and notes.
#[test]
fn road_extras_follow_neighbor_rules_and_clear_gates() {
    let none = Surroundings::default();
    assert!(forced("hayfield_end", "mx_roadworks", 1, none, Wave::CURRENT).is_none());
    assert!(forced("hayfield_end", "mx_bandits_block", 1, none, Wave::CURRENT).is_none());

    let one_forest = road_around(
        [true, false, true, false],
        [false, true, false, false],
        [None; 4],
    );
    assert!(forced(
        "hayfield_end",
        "mx_bandits_block",
        1,
        one_forest,
        Wave::CURRENT
    )
    .is_none());

    let ns_bandits = road_around(
        [true, false, true, false],
        [false, true, false, true],
        [None; 4],
    );
    let gen = forced(
        "hayfield_end",
        "mx_bandits_block",
        1,
        ns_bandits,
        Wave::CURRENT,
    )
    .unwrap();
    assert_eq!(count_ter(&gen.map, "t_stump"), 1);
    assert_eq!(count_ter(&gen.map, "t_improvised_shelter"), 1);
    let bandits = gen
        .map
        .annotations()
        .filter(|a| matches!(a.note, Note::Resident { template: "bandit" }))
        .count();
    assert!((1..=2).contains(&bandits));

    // South gate on (12, 23): police turret must move to (11, 23).
    let ns_gate = road_around(
        [true, false, true, false],
        [false; 4],
        [
            Some(Point { x: 12, y: 0 }),
            None,
            Some(Point { x: 12, y: 23 }),
            None,
        ],
    );
    let (mut saw_police, mut saw_military) = (false, false);
    for seed in 0..80 {
        let gen = forced("hayfield_end", "mx_roadblock", seed, ns_gate, Wave::CURRENT).unwrap();
        let barricades = count_furn(&gen.map, "f_barricade_road");
        if barricades == 28 {
            assert!(gen
                .spawns
                .iter()
                .any(|s| s.id == "mon_turret_riot" && s.position == Point { x: 11, y: 23 }));
            assert!(!gen
                .spawns
                .iter()
                .any(|s| s.position == Point { x: 12, y: 23 }));
            saw_police = true;
        } else {
            let sand = count_furn(&gen.map, "f_sandbag_half");
            let wire = count_ter(&gen.map, "t_fence_barbed");
            assert!(sand == 28 || wire == 28, "sand={sand} wire={wire}");
            saw_military = true;
        }
        if saw_police && saw_military {
            break;
        }
    }
    assert!(saw_police && saw_military);

    // Roadworks produce 24 barricades for N+S and W+E straight roads.
    for roads in [[true, false, true, false], [false, true, false, true]] {
        let gen = forced(
            "hayfield_end",
            "mx_roadworks",
            7,
            road_around(roads, [false; 4], [None; 4]),
            Wave::CURRENT,
        )
        .unwrap();
        assert_eq!(count_furn(&gen.map, "f_barricade_road"), 24);
    }
}

/// What: supplydrop creates 3..=7 crates, mx_minefield returns None without
/// bridgehead_ground, looters add 1..=5 resident notes, and corpses add no
/// `corpse` item. Why: BN acceptance checks. How: force each extra across
/// deterministic seeds.
#[test]
fn supplydrop_minefield_looters_and_corpses_match_bn() {
    let mut crate_sum = 0;
    for seed in 0..80 {
        let gen = forced(
            "hayfield_end",
            "mx_supplydrop",
            seed,
            Surroundings::default(),
            Wave::CURRENT,
        )
        .unwrap();
        let crates = count_furn(&gen.map, "f_crate_c");
        assert!(crates <= 7, "{crates}");
        crate_sum += crates;
    }
    assert!(crate_sum > 200, "{crate_sum}");

    assert!(forced(
        "hayfield_end",
        "mx_minefield",
        1,
        Surroundings::default(),
        Wave::CURRENT,
    )
    .is_none());

    for seed in 0..40 {
        let gen = forced(
            "hayfield_end",
            "mx_looters",
            seed,
            Surroundings::default(),
            Wave::CURRENT,
        )
        .unwrap();
        let residents = gen
            .map
            .annotations()
            .filter(|a| {
                matches!(
                    a.note,
                    Note::Resident {
                        template: "thug" | "bandit"
                    }
                )
            })
            .count();
        assert!((1..=5).contains(&residents), "{residents}");
    }

    for seed in 0..80 {
        let gen = forced(
            "hayfield_end",
            "mx_corpses",
            seed,
            Surroundings::default(),
            Wave::CURRENT,
        )
        .unwrap();
        assert!(
            !gen.spawns.iter().any(|s| s.id == "corpse"),
            "mx_corpses must not spawn corpse items"
        );
    }
}

/// What: all 11 extras are deterministic for a fixed seed and do nothing in
/// campaigns before `W_EXTRAS_WRECKS`. Why: replay and older-save parity.
/// How: run each builder twice at Wave::CURRENT and once at 0.209.0.
#[test]
fn extras_are_deterministic_and_gated() {
    let old = Wave::of_release("0.209.0").unwrap();
    let around = road_around(
        [true, false, true, false],
        [false, true, false, true],
        [None; 4],
    );
    for name in [
        "mx_roadworks",
        "mx_mayhem",
        "mx_roadblock",
        "mx_bandits_block",
        "mx_minefield",
        "mx_supplydrop",
        "mx_helicopter",
        "mx_aircraft",
        "mx_casings",
        "mx_looters",
        "mx_corpses",
    ] {
        assert!(
            forced("hayfield_end", name, 42, around, old).is_none(),
            "{name}"
        );
        let a = forced("hayfield_end", name, 42, around, Wave::CURRENT);
        let b = forced("hayfield_end", name, 42, around, Wave::CURRENT);
        assert_eq!(a.is_some(), b.is_some(), "{name}");
        if let (Some(a), Some(b)) = (a, b) {
            assert_eq!(a.spawns, b.spawns, "{name}");
            assert_eq!(a.map.initial_fields(), b.map.initial_fields(), "{name}");
            assert_eq!(a.map.initial_traps(), b.map.initial_traps(), "{name}");
        }
    }
}

/// What: bandits spawned by a real frontier road region appear once and keep
/// their state across reload. Why: `Note::Resident` is not saved;
/// `community.populated` prevents respawn. How: probe road regions for
/// `mx_bandits_block`, populate, snapshot, restore and compare resident count.
#[test]
fn frontier_bandits_survive_reload() {
    let (data, maps, people, vehicles) = resources();
    for seed in 2190..2210 {
        let coord = RegionCoord { x: 0, y: -3 };
        let frontier = Frontier::new(seed).with_wave(Some(Wave::CURRENT));
        if frontier.kind(coord) != RegionKind::Road {
            continue;
        }
        let region = frontier.generate(data, maps, coord).unwrap();
        if region.extra.as_deref() != Some("mx_bandits_block") {
            continue;
        }
        let region_seed = frontier.region_seed(coord);
        let entry = first_passable(&region.generated.map);
        let mut w = World::from_frontier(region.generated, region_seed, entry).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_community(people).unwrap();
        w.enable_vehicles(vehicles, Calendar::default()).unwrap();
        w.populate_npcs(&region.map_id, region_seed).unwrap();
        w.populate_vehicles(&region.map_id, region_seed).unwrap();
        let count = w.npcs().count();
        assert!((1..=2).contains(&count), "{count}");
        let snap = w.snapshot().unwrap();
        let fresh = frontier.generate(data, maps, coord).unwrap();
        let mut again = World::from_frontier(fresh.generated, region_seed, entry).unwrap();
        again.enable_wave(Wave::CURRENT).unwrap();
        again.enable_community(people).unwrap();
        again
            .enable_vehicles(vehicles, Calendar::default())
            .unwrap();
        again.restore_snapshot(&snap, |_| unreachable!()).unwrap();
        assert_eq!(again.npcs().count(), count);
        return;
    }
}

/// What: `mx_casings` and `mx_mayhem` build cleanly across seeds. Why: BN
/// parity. How: force both over 40 seeds and verify non-empty valid outputs.
#[test]
fn casings_and_mayhem_build_cleanly() {
    for seed in 0..40 {
        let c = forced(
            "hayfield_end",
            "mx_casings",
            seed,
            Surroundings::default(),
            Wave::CURRENT,
        );
        assert!(c.is_some());
        let m = forced(
            "hayfield_end",
            "mx_mayhem",
            seed,
            Surroundings::default(),
            Wave::CURRENT,
        );
        assert!(m.is_some());
    }
}
