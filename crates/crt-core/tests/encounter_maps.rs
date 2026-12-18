//! Extended check of the transition from a BN map preview to a live encounter.

use std::collections::{BTreeSet, HashSet};
use std::path::Path;

use crt_core::{Action, Catalog, GeneratedMap, Outcome, Point, SpawnKind, Survivor, World};

const SEED: u64 = 42;
const SOLID_ROCK: [&str; 3] = ["necropolis_b_67", "necropolis_b_7", "necropolis_b_77"];

/// The b_67 wanderers and zombie are surrounded by rock. In b_7 and b_77
/// the technician and both hazmat zombies also have only rock in range.
/// The radius at (4, 2) stops at the north edge of each standalone section.
/// BN's monster::will_move_to allows none of them to enter solid rock.
fn check_rock_markers(data: &Catalog, id: &str, generated: &GeneratedMap<'_>) {
    let map = &generated.map;
    let mut markers = 0;
    for spawn in &generated.spawns {
        if spawn.kind != SpawnKind::Monster {
            continue;
        }
        markers += 1;
        assert_eq!(spawn.count, 1, "{id}: {spawn:?}");
        let actor = data.monster_definition(&spawn.id).unwrap();
        for flag in ["CLIMBS", "FLIES", "DIGS", "CAN_DIG"] {
            assert!(!actor.flags.contains(flag), "{id}: {} {flag}", spawn.id);
        }
        let Point { x, y } = spawn.position;
        for y in y.saturating_sub(3)..=(y + 3).min(map.height() - 1) {
            for x in x.saturating_sub(3)..=(x + 3).min(map.width() - 1) {
                let cell = map.at(Point { x, y }).unwrap();
                assert_eq!(cell.terrain.id, "t_rock", "{id}: ({x}, {y})");
                assert_eq!(cell.move_cost(), None, "{id}: ({x}, {y})");
            }
        }
    }
    assert_eq!(markers, 3, "{id}");
}

/// Inspect actual placements against BN's water flags both before and after
/// movement. A flying monster can cross deep water without submerging.
fn check_positions(id: &str, world: &World<'_>) -> (usize, usize) {
    let mut occupied = HashSet::from([world.player()]);
    let mut aquatic = 0;
    let mut deep = 0;
    for actor in world.monsters() {
        let p = actor.position;
        assert!(occupied.insert(p), "{id}: collision at {p:?}");
        let cell = world.map().at(p).unwrap();
        let terrain_has = |flag: &str| {
            cell.terrain.flags.contains(flag)
                || cell.furniture.is_some_and(|f| f.flags.contains(flag))
        };
        let def = actor.definition.unwrap();
        assert!(
            cell.move_cost().is_some(),
            "{id}: {} on blocked tile {p:?}",
            def.id
        );
        if def.flags.contains("AQUATIC") {
            aquatic += 1;
            assert!(
                terrain_has("SWIMMABLE"),
                "{id}: {} on land at {p:?}",
                def.id
            );
        }
        if terrain_has("DEEP_WATER") {
            deep += 1;
            if !def.flags.contains("FLIES") {
                assert!(
                    !def.flags.contains("ELECTRONIC"),
                    "{id}: {} at {p:?}",
                    def.id
                );
                assert!(
                    ["AQUATIC", "SWIMS", "NO_BREATHE"]
                        .iter()
                        .any(|&flag| def.flags.contains(flag)),
                    "{id}: {} cannot submerge at {p:?}",
                    def.id
                );
            }
        }
    }
    (aquatic, deep)
}

/// Start every populated section at seed 42. Count all placements, including
/// crowded packs, and check the survivor and actors after three enemy phases.
#[test]
#[ignore = "extended release check for all populated BN encounters"]
fn encounter_map_sweep() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let (data, maps) = Catalog::load_with_maps(&root).unwrap();
    assert_eq!(maps.ids().len(), 2261);
    let mut populated = 0;
    let mut playable = 0;
    let mut rejected = Vec::new();
    let mut actors = 0;
    let mut kinds = BTreeSet::new();
    let mut items = 0;
    let mut crowded = 0;
    let mut unplaced = 0;
    let mut aquatic = 0;
    let mut deep = 0;
    let mut moved = [0; 3];
    for id in maps.ids() {
        let generated = maps
            .build_populated(&data, id, SEED)
            .unwrap_or_else(|err| panic!("{id}: {err:#}"));
        let mut requested = 0_u64;
        let mut supplies = 0_u64;
        for spawn in &generated.spawns {
            match spawn.kind {
                SpawnKind::Monster => requested += u64::from(spawn.count),
                SpawnKind::Item => supplies += u64::from(spawn.count),
            }
        }
        if requested == 0 {
            continue;
        }
        populated += 1;
        if SOLID_ROCK.contains(&id) {
            check_rock_markers(&data, id, &generated);
            let Err(err) = World::from_encounter(generated, SEED) else {
                panic!("{id}: monster placed despite solid rock");
            };
            assert_eq!(
                err.to_string(),
                "no room for any monsters on this map",
                "{id}"
            );
            rejected.push(id);
            continue;
        }
        let mut world =
            World::from_encounter(generated, SEED).unwrap_or_else(|err| panic!("{id}: {err:#}"));
        world.set_survivor(Survivor::new(&data)).unwrap();
        let start = world.player();
        assert!(world.map().at(start).unwrap().move_cost().is_some(), "{id}");
        assert!(world.items_at(start).is_empty(), "{id}");
        let count = world.monsters().len();
        let missed = world.unplaced_monsters();
        assert!(count > 0, "{id}");
        assert_eq!(count as u64 + missed, requested, "{id}");
        let instances = world.instances().count();
        assert_eq!(instances as u64, supplies, "{id}");
        playable += 1;
        actors += count;
        items += instances;
        crowded += usize::from(missed > 0);
        unplaced += missed;
        kinds.extend(world.monsters().iter().map(|actor| actor.kind.id()));
        let (aquatic_here, deep_here) = check_positions(id, &world);
        aquatic += aquatic_here;
        deep += deep_here;
        for changes in &mut moved {
            let before: Vec<_> = world
                .monsters()
                .iter()
                .map(|actor| actor.position)
                .collect();
            let expected = if world.hp() == 0 {
                Outcome::Blocked
            } else {
                Outcome::Waited
            };
            assert_eq!(world.apply(Action::Wait), expected, "{id}");
            assert_eq!(world.player(), start, "{id}");
            assert_eq!(world.monsters().len(), count, "{id}");
            assert_eq!(check_positions(id, &world).0, aquatic_here, "{id}");
            *changes += before
                .into_iter()
                .zip(world.monsters())
                .filter(|(old, actor)| *old != actor.position)
                .count();
        }
    }
    assert_eq!(populated, 581);
    assert_eq!(rejected, SOLID_ROCK);
    assert_eq!(playable, 578);
    assert_eq!(actors, 4202);
    assert_eq!(kinds.len(), 132);
    assert_eq!(items, 22_625);
    assert_eq!(crowded, 17);
    assert_eq!(unplaced, 107);
    assert_eq!(aquatic, 52);
    assert_eq!(deep, 44);
    // Count actors ending each wait on a different square.
    assert_eq!(moved, [28, 131, 124]);
}
