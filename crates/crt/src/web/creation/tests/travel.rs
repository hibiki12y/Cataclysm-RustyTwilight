use super::*;
use crate::controls::step_key;
use crt_core::{
    character::OvermapOrigin,
    overmap::{ScenarioStart, Vertical},
    Direction, Wave, World,
};
use std::collections::BTreeSet;

fn shelter(seed: u64) -> Session<'static> {
    let (data, maps) = checkout();
    let options = CharacterOptions {
        name: Some("Lee".into()),
        location: Some("sloc_shelter".into()),
        map_start: true,
        ..Default::default()
    };
    Session::new(start(data, seed, &options).build(data, Some(maps)).unwrap())
}

fn position(game: &Session<'_>) -> [i32; 3] {
    let world = &game.mission.world;
    world.map().absolute_position(world.player()).unwrap()
}

fn reload(game: &Session<'_>) -> Session<'static> {
    let (data, maps) = checkout();
    let bytes = checkpoint::encode(data, game).unwrap();
    let loaded = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(loaded.commands(), game.commands());
    assert_eq!(position(&loaded), position(game));
    assert_eq!(loaded.mission.region_name(), game.mission.region_name());
    assert_eq!(
        loaded.mission.world.active_zone(),
        game.mission.world.active_zone()
    );
    assert!(bytes == checkpoint::encode(data, &loaded).unwrap());
    loaded
}

pub(super) fn walk_to(game: &mut Session<'_>, at: Point) {
    let route = game
        .mission
        .world
        .walking_route(at)
        .expect("a route from the shelter");
    for step in route.steps {
        game.key(step_key(step)).unwrap();
    }
    assert_eq!(game.mission.world.player(), at);
}

/// The same character can land in each of BN's three evac shelters.
/// Check the actual terrain and its rotated basement and roof, then
/// regenerate each distinct layout from a new game's checkpoint.
#[test]
fn shelter_seeds_select_all_three_buildings() {
    let mut seen = BTreeSet::new();
    for seed in [42, 0, 6, 1, 7, 3, 8, 9, 4, 10, 11, 12] {
        let game = shelter(seed);
        let world = &game.mission.world;
        let [x, y, z] = world.scenario_origin().unwrap();
        assert_eq!(z, 0);
        assert_eq!(world.atlas_position(), [x, y]);
        let id = world.drawn_terrain(world.player()).unwrap();
        let (kind, facing) = id.rsplit_once('_').unwrap();
        assert!(matches!(facing, "north" | "east" | "south" | "west"));
        let suffix = kind.strip_prefix("shelter").unwrap();
        assert_eq!(world.scenario_terrain([x, y, 0]), Some(id));
        assert_eq!(
            world.scenario_terrain([x, y, -1]).unwrap(),
            format!("shelter_under_{facing}")
        );
        assert_eq!(
            world.scenario_terrain([x, y, 1]).unwrap(),
            format!("shelter_roof{suffix}_{facing}")
        );
        if seen.insert(kind.to_owned()) {
            assert_eq!(
                reload(&game).mission.world.scenario_origin(),
                Some([x, y, 0])
            );
        }
        if seen.len() == 3 {
            break;
        }
    }
    assert_eq!(
        seen,
        BTreeSet::from(["shelter", "shelter_1", "shelter_2"].map(String::from))
    );
}

fn assert_reported_exit(game: &Session<'_>, direction: &str, landing: [i32; 3]) {
    let report = crate::report(&game.mission);
    let exit = report["exits"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["direction"] == direction)
        .unwrap();
    let [x, y, _] = landing;
    assert_eq!(exit["kind"], "scenario");
    assert_eq!(exit["landing"], serde_json::json!(landing));
    assert_eq!(
        exit["region"],
        serde_json::json!([x.div_euclid(24), y.div_euclid(24)])
    );
}

/// Walk off a 120-square map using normal movement keys. Check the
/// replay's destination from inside the shelter and after reloading
/// on the opposite edge, one square away from the original area.
#[test]
fn shelter_boundary_is_one_step_in_both_directions() {
    let mut game = shelter(42);
    let home = game.mission.world.scenario_origin();
    let map = game.mission.world.map();
    assert_eq!((map.width(), map.height()), (120, 120));
    let (edge, landing) = game.mission.world.native_exit(Direction::East).unwrap();
    assert_eq!(edge.x, 119);
    assert_reported_exit(&game, "east", landing);
    walk_to(&mut game, edge);
    let departure = position(&game);
    assert_eq!(landing, [departure[0] + 1, departure[1], 0]);
    let before = game.mission.world.elapsed_moves();
    game.key('6').unwrap();
    assert!(game.mission.world.elapsed_moves() > before);
    assert_eq!(position(&game), landing);
    assert_eq!(game.mission.world.player(), Point { x: 0, y: edge.y });
    assert_ne!(game.mission.world.active_zone(), "bn/start");
    let mut returned = reload(&game);
    assert_reported_exit(&returned, "west", departure);
    returned.key('4').unwrap();
    assert_eq!(position(&returned), departure);
    assert_eq!(returned.mission.world.active_zone(), "bn/start");
    assert_eq!(returned.mission.world.player(), edge);
    assert_eq!(reload(&returned).mission.world.scenario_origin(), home);
}

/// Place a shelter on a negative overmap. Check adjacent squares on
/// opposite sides of the tile boundaries where division toward zero
/// would otherwise place the survivor in the wrong overmap tile.
#[test]
fn negative_shelter_coordinates_use_whole_overmap_tiles() {
    let (data, maps) = checkout();
    let characters = data.character_catalog().unwrap();
    let mut location = characters.start_location("sloc_shelter").unwrap().clone();
    location.absolute_place_location = OvermapOrigin { x: -4, y: -4 };
    let (world, _) = World::new_scenario(
        data,
        maps,
        ScenarioStart {
            seed: 42,
            location: &location,
            bordered: false,
            map_extra: None,
            survivor: Survivor::new(data),
            wave: Wave::CURRENT,
        },
    )
    .unwrap();
    let [x, y, z] = world.scenario_origin().unwrap();
    assert!(x < 0 && y < 0);
    assert_eq!(world.atlas_position(), [x, y]);
    for (offset, delta) in [(0, -2), (47, -1), (48, 0), (71, 0), (72, 1), (119, 2)] {
        let p = Point {
            x: offset,
            y: offset,
        };
        assert_eq!(world.atlas_tile(p), [x + delta, y + delta]);
        assert_eq!(
            world.drawn_terrain(p),
            world.scenario_terrain([x + delta, y + delta, z])
        );
    }
}

/// Descend the shelter stairs and climb its roof ladder. Restore on
/// each destination before taking the reverse stair, so both restored
/// floors must reconnect to the same starting tile.
#[test]
fn shelter_stairs_return_from_both_saved_floors() {
    let mut game = shelter(42);
    let [x, y, _] = game.mission.world.scenario_origin().unwrap();
    for (dir, out, back, z) in [(Vertical::Down, '>', '<', -1), (Vertical::Up, '<', '>', 1)] {
        let world = &game.mission.world;
        let stair = (48..72)
            .flat_map(|y| (48..72).map(move |x| Point { x, y }))
            .filter(|&p| dir.available(world.map().at(p).unwrap()))
            .find(|&p| world.walking_route(p).is_some())
            .expect("reachable shelter stairs");
        walk_to(&mut game, stair);
        assert!(game.mission.can_travel_vertical(dir));
        game.key(out).unwrap();
        let world = &game.mission.world;
        assert_eq!(position(&game)[2], z);
        assert_eq!(world.atlas_position(), [x, y]);
        assert_eq!(
            world.drawn_terrain(world.player()),
            world.scenario_terrain([x, y, z])
        );
        game = reload(&game);
        game.key(back).unwrap();
        assert_eq!(position(&game)[2], 0);
        assert_eq!(game.mission.world.active_zone(), "bn/start");
        assert_eq!(game.mission.world.atlas_position(), [x, y]);
    }
    assert_eq!(reload(&game).mission.world.visited_zones().count(), 3);
}

/// Resolve every location advertised by the editor on the real map. This
/// smaller pass covers rare start terrain before the full profession matrix.
#[test]
#[ignore = "draws every distinct starting location in the checkout"]
fn every_web_location_has_a_playable_map() {
    use crt_core::parallel::{par_map_indexed, Options, PoolKind};
    let (data, maps) = checkout();
    let characters = data.character_catalog().unwrap();
    let mut seen = BTreeSet::new();
    let mut cases = Vec::new();
    for scene in characters.scenarios_in_order() {
        let job = characters
            .professions_in_order()
            .filter(|job| characters.permits(&scene.id, &job.id))
            .min_by_key(|job| (job.id != "unemployed", job.points))
            .unwrap();
        for location in &scene.allowed_locs {
            if seen.insert(location) {
                cases.push((&scene.id, &job.id, location));
            }
        }
    }
    let results = par_map_indexed(
        &cases,
        Options::new(PoolKind::Batch),
        |_, &(scenario, profession, location)| -> Result<()> {
            let _turn = crt_core::parallel::scoped_turn_threads(1);
            let options = CharacterOptions {
                name: Some("Morgan".into()),
                scenario: scenario.clone(),
                profession: profession.clone(),
                location: Some(location.clone()),
                map_start: true,
                freeform: true,
                ..Default::default()
            };
            let mission = start(data, 42, &options).build(data, Some(maps))?;
            let w = &mission.world;
            let at = w.scenario_origin().context("no scenario overmap")?;
            let id = w.drawn_terrain(w.player()).context("no starting terrain")?;
            let sections = w.scenario_sections().unwrap();
            let mut missing = Vec::new();
            for y in 0..5 {
                for x in 0..5 {
                    if !sections.iter().any(|s| {
                        s.origin
                            == Point {
                                x: x * 24,
                                y: y * 24,
                            }
                    }) {
                        missing.push(
                            w.scenario_terrain([
                                at[0] + i32::from(x) - 2,
                                at[1] + i32::from(y) - 2,
                                at[2],
                            ])
                            .unwrap_or("?"),
                        );
                    }
                }
            }
            ensure!(
                missing.is_empty(),
                "missing sections around {id} at {at:?}: {missing:?}"
            );
            ensure!(
                w.atlas_position() == [at[0], at[1]] && i32::from(w.elevation()) == at[2],
                "wrong starting tile"
            );
            ensure!(
                w.map().standing_cost(w.player()).is_some(),
                "unwalkable start"
            );
            let mut game = Session::new(mission);
            game.key('.')?;
            let bytes = checkpoint::encode(data, &game)?;
            let restored = checkpoint::decode_with_maps(&bytes, data, maps)?;
            ensure!(
                restored.mission.world.scenario_origin() == Some(at),
                "changed placement"
            );
            Ok(())
        },
    );
    let errors = cases
        .iter()
        .zip(results)
        .filter_map(|((scene, job, place), result)| {
            result
                .err()
                .map(|e| format!("{scene}/{job}/{place}: {e:#}"))
        })
        .collect::<Vec<_>>();
    eprintln!("{} locations, {} failures", cases.len(), errors.len());
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}
