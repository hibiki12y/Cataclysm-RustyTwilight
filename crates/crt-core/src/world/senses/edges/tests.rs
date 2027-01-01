use super::*;
use crate::{
    catalog::checkout::checkout, overmap::ScenarioStart, Action, Calendar, Direction, Survivor,
    Wave,
};
use anyhow::{Context, Result};

fn shelter() -> Result<(World<'static>, &'static MapLibrary)> {
    let (data, maps) = checkout();
    let (mut world, _) = World::new_scenario(
        data,
        maps,
        ScenarioStart {
            seed: 42,
            location: data
                .character_catalog()?
                .start_location("sloc_shelter")
                .unwrap(),
            bordered: false,
            map_extra: None,
            survivor: Survivor::new(data),
            wave: Wave::CURRENT,
        },
    )?;
    world.clear_starting_monsters(world.player())?;
    world.enable_senses(Calendar::new(15, 12, 30).unwrap())?;
    Ok((world, maps))
}

fn shown<'a>(squares: &[EdgeSquare<'a>], target: [i16; 2]) -> Option<Cell<'a>> {
    squares.iter().find_map(|s| match *s {
        EdgeSquare::Shown { at, cell, .. } if at == target => Some(cell),
        _ => None,
    })
}

/// Two dark rooms on adjacent native areas, with one uninterrupted floor.
fn rooms(
    player: Point,
    lamp: Option<Point>,
) -> Result<(World<'static>, Map<'static>, &'static MapLibrary)> {
    let (scenario, maps) = shelter()?;
    let data = scenario.map.catalog();
    let tile = |id| Cell {
        terrain: data.terrain(id).unwrap(),
        furniture: None,
    };
    let mut west = Map::from_cells(data, 120, 120, vec![tile("t_floor"); 120 * 120]);
    west.native = scenario.map.native.clone();
    Arc::make_mut(west.native.as_mut().unwrap()).sky.clear();
    let mut east = west.clone();
    Arc::make_mut(east.native.as_mut().unwrap()).origin[0] += 120;
    if let Some(at) = lamp {
        west.rebuild_tile(at, tile("t_floor_olight"));
    }
    let mut world = World::new(west, player)?;
    world.unsaved = scenario.unsaved;
    world.zones.active = Some(world.initial_zone_id().into());
    world.set_survivor(Survivor::new(data))?;
    Ok((world, east, maps))
}

/// An overhead light reaches across the seam at its actual distance, whether
/// its room is active or parked. A curtain still blocks the light and sight.
#[test]
fn crossing_a_lit_border_preserves_falloff_in_both_directions() -> Result<()> {
    let west = Point { x: 119, y: 60 };
    let east = Point { x: 0, y: 60 };
    let lamp = Point { x: 117, y: 60 };
    let (mut world, next, maps) = rooms(west, Some(lamp))?;
    let power = world.map.at(lamp).unwrap().terrain.light_emitted;
    world.enable_senses(Calendar::new(15, 0, 91)?)?;
    world.enter_zone_at("east", Some(World::new(next, east)?), east)?;
    let target = Point { x: 3, y: 60 };
    assert_eq!(world.light_at(target), field::falloff(power, 6));
    assert!(world.can_see(target));
    let curtain = Cell {
        terrain: world.map.catalog().terrain("t_curtains").unwrap(),
        furniture: None,
    };
    let mut blocked = world.clone();
    Arc::make_mut(blocked.zones.parked.get_mut("bn/start").unwrap())
        .map
        .rebuild_tile(west, curtain);
    blocked.observe();
    assert_eq!(blocked.light_at(target), 0);
    assert!(!blocked.can_see(target));
    assert!(blocked.remembered(target).is_some());
    world.enter_zone_at("bn/start", None, west)?;
    let there = [123, 60];
    assert!(shown(&world.gaze().scenario_edges(maps), there).is_some());
    Arc::make_mut(world.zones.parked.get_mut("east").unwrap())
        .map
        .rebuild_tile(east, curtain);
    assert!(shown(&world.gaze().scenario_edges(maps), there).is_none());
    Ok(())
}

/// The round view of open ground goes on beyond the border of the area. Stand
/// close to it by day and compare every square of the next area with BN's
/// rounded distance. The square view of an earlier release reached the corners.
#[test]
fn the_view_stays_round_across_a_border() -> Result<()> {
    let at = Point { x: 110, y: 60 };
    for (release, round) in [("0.209.0", false), ("0.210.0", true)] {
        let (mut world, next, maps) = rooms(at, None)?;
        world.enable_wave(crate::Wave::of_release(release).unwrap())?;
        world.map.light_interior();
        world.enable_senses(Calendar::new(15, 12, 30)?)?;
        let east = Point { x: 0, y: 60 };
        let mut next = World::new(next, east)?;
        next.map.light_interior();
        world.enter_zone_at("east", Some(next), east)?;
        world.enter_zone_at("bn/start", None, at)?;
        let view = world.gaze().scenario_edges(maps);
        for x in 120..175 {
            for y in 0..120 {
                let (dx, dy) = (f64::from(x - 110), f64::from(y - 60));
                let gap = if round {
                    dx.hypot(dy).round()
                } else {
                    dx.abs().max(dy.abs())
                };
                assert_eq!(
                    shown(&view, [x, y]).is_some(),
                    gap <= f64::from(VIEW),
                    "{release} {x},{y}"
                );
            }
        }
    }
    Ok(())
}

/// Look back across the seam at a discovered trap in overlapping fields and
/// an undiscovered mine. Closing the curtain leaves only the old terrain.
#[test]
fn parked_hazards_require_sight_and_trap_discovery() -> Result<()> {
    let west = Point { x: 119, y: 60 };
    let east = Point { x: 0, y: 60 };
    let fire = Point { x: 118, y: 60 };
    let hidden = Point { x: 119, y: 61 };
    let (mut world, next, maps) = rooms(west, None)?;
    let clock = Calendar::new(15, 12, 30)?;
    world.seed_combat(42);
    world.enable_injuries()?;
    world.enable_combat()?;
    world.enable_ranged()?;
    world.enable_senses(clock)?;
    world.enable_environment(clock, 42)?;
    world.enable_traps(42)?;
    world.add_field(fire, FieldKind::Smoke, 1)?;
    world.add_field(fire, FieldKind::Fire, 2)?;
    world.put_trap(fire, "tr_beartrap");
    world.lay_anomaly(hidden, "tr_landmine_buried");
    assert!(world.traps_on(hidden).any(|t| t.id == "tr_landmine_buried"));
    assert!(world.known_trap(hidden).is_none());
    let field = world.shown_field(fire);
    assert_eq!(field, Some((FieldKind::Fire, 2)));
    let glyph = world.remembered(fire).context("remembered floor")?;
    world.enter_zone_at("east", Some(World::new(next, east)?), east)?;
    let view = world.gaze().scenario_edges(maps);
    let contents = |target| {
        view.iter().find_map(|square| match *square {
            EdgeSquare::Shown { at, objects, .. } if at == target => Some(objects),
            _ => None,
        })
    };
    let hazard = contents([-2, 60]).context("visible fire")?;
    assert_eq!(hazard.field, field);
    assert_eq!(hazard.trap.context("known trap")?.id, "tr_beartrap");
    assert!(contents([-1, 61]).context("visible floor")?.trap.is_none());
    let curtain = Cell {
        terrain: world.map.catalog().terrain("t_curtains").unwrap(),
        furniture: None,
    };
    Arc::make_mut(world.zones.parked.get_mut("bn/start").unwrap())
        .map
        .rebuild_tile(west, curtain);
    let view = world.gaze().scenario_edges(maps);
    assert!(shown(&view, [-2, 60]).is_none());
    assert!(view.iter().any(|s| matches!(*s,
        EdgeSquare::Memory { at: [-2, 60], glyph: remembered, .. } if remembered == glyph
    )));
    Ok(())
}

/// The working headlamp of a parked bicycle uses the same directed beam
/// and range as the lamp on the active map, including after a zone change.
#[test]
fn a_vehicle_beam_keeps_its_heading_at_a_border() -> Result<()> {
    let west = Point { x: 113, y: 59 };
    let (mut world, east, maps) = rooms(west, None)?;
    let clock = Calendar::new(15, 0, 91)?;
    world.enable_vehicles(world.map.catalog().vehicle_catalog()?, clock)?;
    let id = world.spawn_vehicle(
        "bicycle_electric",
        Point { x: 114, y: 60 },
        Direction::East,
        70,
    )?;
    world.enable_senses(clock)?;
    let ahead = [125, 60];
    let arrival = Point { x: 0, y: 60 };
    world.enter_zone_at("east", Some(World::new(east, arrival)?), arrival)?;
    world.enter_zone_at("bn/start", None, west)?;
    assert!(shown(&world.gaze().scenario_edges(maps), ahead).is_none());
    world.vehicle_action(id, crate::vehicles::VehicleAction::ToggleLights)?;
    assert!(shown(&world.gaze().scenario_edges(maps), ahead).is_some());
    world.enter_zone_at("east", None, arrival)?;
    assert_eq!(world.light_at(Point { x: 5, y: 60 }), 100);
    assert_eq!(world.light_at(Point { x: 5, y: 80 }), 0);
    Ok(())
}

/// Check the real terrain ahead, then cross, reload and look back. Neither
/// the view nor its cache may register a visit, item or random draw.
#[test]
fn a_scenario_edge_matches_travel_and_preserves_the_checkpoint() -> Result<()> {
    let (initial, maps) = shelter()?;
    assert!(initial.gaze().scenario_edges(maps).is_empty());
    let mut world = initial.clone();
    world.apply(Action::Wait);
    let mut probe = world.clone();
    probe.draw_native_neighbor(maps, Direction::East)?;
    let (border, _) = probe.native_exit(Direction::East).context("east border")?;
    world.player = border;
    world.observe();
    let before = serde_json::to_vec(&world.snapshot()?)?;
    let squares = world.gaze().scenario_edges(maps);
    let arrival = [120, border.y as i16];
    assert!(shown(&squares, arrival).is_some());
    let [x, y, z] = world.map.native.as_ref().unwrap().origin;
    let east = [x + 120, y, z];
    let cached = world.scenario_preview(maps, east).unwrap();
    assert!(Arc::ptr_eq(
        &cached,
        &world.clone().scenario_preview(maps, east).unwrap()
    ));
    assert_eq!(world.visited_zones().count(), 1);
    assert_eq!(serde_json::to_vec(&world.snapshot()?)?, before);

    world.draw_native_neighbor(maps, Direction::East)?;
    world.travel_native_horizontal(Direction::East)?;
    for square in squares {
        if let EdgeSquare::Shown {
            at: [x, y], cell, ..
        } = square
        {
            if x >= 120 && (0..120).contains(&y) {
                let there = world
                    .map
                    .at(Point {
                        x: (x - 120) as u16,
                        y: y as u16,
                    })
                    .unwrap();
                assert!(std::ptr::eq(there.terrain, cell.terrain));
                assert_eq!(
                    there.furniture.map(|f| &f.id),
                    cell.furniture.map(|f| &f.id)
                );
            }
        }
    }
    let home = [-1, border.y as i16];
    let saved = world.snapshot()?;
    let mut restored = initial;
    restored.redraw_native_areas(&saved, maps)?;
    restored.restore_snapshot(&saved, |_| unreachable!())?;
    for game in [&world, &restored] {
        let view = game.gaze().scenario_edges(maps);
        assert!(shown(&view, home).is_some());
        assert!(!view
            .iter()
            .any(|s| matches!(s, EdgeSquare::Memory { at, .. } if *at == home)));
        let mut pass = game.sight_pass();
        pass.blindfold = true;
        // The survivor walks far enough into the new area that the old one
        // is beyond VIEW. Known terrain remains in the fixed western margin.
        pass.player.x = 80;
        assert!(game.visible_scenario_edges_at(&pass, maps).is_empty());
        let remembered = game.scenario_edges_at(&pass, maps);
        assert!(remembered
            .iter()
            .all(|s| matches!(s, EdgeSquare::Memory { .. })));
        assert!(remembered
            .iter()
            .any(|s| matches!(s, EdgeSquare::Memory { at, .. } if *at == home)));
    }

    // A change to parked terrain must override any previously cached drawing.
    let area = Arc::make_mut(restored.zones.parked.get_mut("bn/start").unwrap());
    let wall = area.map.catalog().terrain("t_wall").unwrap();
    area.map.rebuild_tile(
        border,
        Cell {
            terrain: wall,
            furniture: None,
        },
    );
    let changed = restored.gaze().scenario_edges(maps);
    assert!(std::ptr::eq(shown(&changed, home).unwrap().terrain, wall));
    assert!(shown(&changed, [-2, border.y as i16]).is_none());
    Ok(())
}

/// A remembered corner at the extreme edge of the northwest margin must
/// survive. The next row or column out, and other floors, stay hidden.
#[test]
fn parked_memory_clips_to_the_fixed_margin() {
    let mut trace = Trace::default();
    for (x, y, glyph) in [
        (59u32, 60u32, 'a'),
        (60, 59, 'b'),
        (60, 60, 'c'),
        (119, 119, 'd'),
    ] {
        trace.memory.insert(y * 120 + x, glyph);
    }
    let mut shown = Vec::new();
    for origin in [[-120, -120, 0], [-120, -120, 1], [-240, -120, 0]] {
        trace.edge_memories([0; 3], origin, [120; 2], |at, glyph, _| {
            shown.push((at, glyph))
        });
    }
    assert_eq!(shown, [([-60, -60], 'c'), ([-1, -1], 'd')]);
}

/// A single list of light sources must produce the same result as separate
/// parked-floor queries, including smoke between a fire and the observer.
#[test]
fn parked_firelight_matches_individual_queries() -> Result<()> {
    let data = crate::catalog::checkout::data();
    let ground = Cell {
        terrain: data.terrain("t_dirt").unwrap(),
        furniture: None,
    };
    let map = Map::from_cells(data, 9, 9, vec![ground; 9 * 9]);
    let start = Point { x: 8, y: 4 };
    let fire = Point { x: 3, y: 4 };
    let mut world = World::new(map.clone(), start)?;
    world.enable_environment(Calendar::new(0, 12, 14)?, 42)?;
    world.add_field(fire, crate::FieldKind::Fire, 2)?;
    world.add_field(Point { x: 4, y: 4 }, crate::FieldKind::Smoke, 3)?;
    let old = world.active_zone().to_owned();
    world.enter_zone_at("east", Some(World::new(map, start)?), start)?;
    let map = world.zone_map(&old).unwrap();
    let env = world.environment.as_ref().unwrap();
    let glow = world.field_glow();
    let optics = world.optics();
    let sources = env.parked_glowing_fields(&old, map, glow);
    let light = env.parked_light_pass(&old, map, &sources, optics);
    assert!(light(fire) > 0);
    for p in super::super::points(map) {
        assert_eq!(
            light(p),
            env.parked_light(&old, map, p, glow, optics, |_| 0),
            "{p:?}"
        );
    }
    Ok(())
}

/// The light of a lamp has the same strength on both sides of a map border.
/// A floodlight 23 squares from the target lights it with the formula of BN,
/// and a world of an earlier release still ends the lamp after 16 squares.
#[test]
fn a_strong_lamp_reaches_far_across_a_border() -> Result<()> {
    let west = Point { x: 119, y: 60 };
    let lamp = Point { x: 100, y: 60 };
    for (wave, light) in [("0.211.0", 7), ("0.210.0", 0), ("0.209.0", 0)] {
        let (mut world, next, _) = rooms(west, None)?;
        let mut home = world.map.clone();
        let data = home.catalog();
        home.rebuild_tile(
            lamp,
            Cell {
                terrain: data.terrain("t_floor").unwrap(),
                furniture: data.furniture("f_grid_floodlight_on"),
            },
        );
        world.map = home;
        world.enable_wave(crate::Wave::of_release(wave).unwrap())?;
        world.enable_senses(Calendar::new(15, 0, 91)?)?;
        let entry = Point { x: 0, y: 60 };
        world.enter_zone_at("east", Some(World::new(next, entry)?), entry)?;
        let target = Point { x: 3, y: 60 };
        assert_eq!(world.light_at(target), light, "{wave}");
        assert_eq!(light, world.optics().lamp(400, 23, FIXED), "{wave}");
    }
    Ok(())
}

/// Check that parked items and creatures obey a closed curtain even when
/// two worlds share a lighting cache and change different squares.
#[test]
fn parked_objects_and_lighting_follow_the_actual_curtain() -> Result<()> {
    let data = crate::catalog::checkout::data();
    let cell = |id| Cell {
        terrain: data.terrain(id).unwrap(),
        furniture: None,
    };
    let map = Map::from_cells(data, 120, 120, vec![cell("t_dirt"); 120 * 120]);
    let actor = Point { x: 118, y: 60 };
    let opening = Point { x: 119, y: 60 };
    let arrival = Point { x: 0, y: 60 };
    let mut w = World::new(map.clone(), opening)?;
    w.enable_senses(Calendar::new(15, 12, 30)?)?;
    w.place_item(actor, Item::Battery, 1)?;
    w.spawn_monster(actor, "mon_zombie")?;
    let old = w.active_zone().to_owned();
    w.enter_zone_at("east", Some(World::new(map, arrival)?), arrival)?;
    let cache = EdgeCache::default();
    let origin = [-120, 0, 0];
    let render = |game: &World<'static>| {
        let pass = game.sight_pass();
        let mut window = Window::new(game, &pass, None);
        let patch = Patch::new([-60, 0], [120, 120]).unwrap();
        let map = game.zone_map(&old).unwrap();
        let light = cache.parked_lights(origin, map, game.optics(), 0);
        assert!(Arc::ptr_eq(
            &light,
            &cache.parked_lights(origin, map, game.optics(), 0)
        ));
        assert_eq!(*light, field::lighting(map, game.optics()).0);
        window.fill(game, &pass, &patch, map, &light, Some(&old));
        window.cast_sources();
        window.parked_objects(game, &patch, &old);
        window.edges([120, 120])
    };
    let mut closed = w.clone();
    Arc::make_mut(closed.zones.parked.get_mut(&old).unwrap())
        .map
        .rebuild_tile(opening, cell("t_curtains"));
    Arc::make_mut(w.zones.parked.get_mut(&old).unwrap())
        .map
        .rebuild_tile(Point { x: 119, y: 61 }, cell("t_curtains"));
    for game in [&w, &closed, &w] {
        let view = render(game);
        let target = view.iter().find_map(|s| match *s {
            EdgeSquare::Shown {
                at: [-2, 60],
                objects,
                ..
            } => Some(objects),
            _ => None,
        });
        if std::ptr::eq(game, &closed) {
            assert!(target.is_none());
        } else {
            let objects = target.context("visible beyond the open square")?;
            assert_eq!(objects.item, Some(Item::Battery));
            assert_eq!(objects.monster.unwrap().id(), "mon_zombie");
        }
    }
    Ok(())
}

/// Test light and occlusion independently on a known open strip. A dark
/// neighbor, a lit square behind a wall and a blindfold all hide the target.
#[test]
fn an_unbroken_ray_and_enough_light_are_required_across_a_border() -> Result<()> {
    let data = crate::catalog::checkout::data();
    let ground = Cell {
        terrain: data.terrain("t_dirt").unwrap(),
        furniture: None,
    };
    let map = Map::from_cells(data, 120, 120, vec![ground; 120 * 120]);
    let mut w = World::new(map, Point { x: 119, y: 60 })?;
    w.enable_senses(Calendar::new(15, 12, 30).unwrap())?;
    let mut pass = w.sight_pass();
    let mut window = Window::new(&w, &pass, None);
    let area = Patch::new([61, 0], [120, 120]).unwrap();
    let lights = &w.senses.as_ref().unwrap().lights;
    let target = [65, 60];
    window.fill(&w, &pass, &area, &w.map, lights, None);
    assert!(window.visible(target, ground));
    window.opaque.set(61, 60, true);
    assert!(!window.visible(target, ground));
    window.opaque.set(61, 60, false);
    pass.sky = 0;
    window.fill(&w, &pass, &area, &w.map, lights, None);
    assert!(window.visible([62, 60], ground));
    assert!(!window.visible(target, ground));
    window.lamp = LAMP;
    assert!(window.visible(target, ground));
    pass.blindfold = true;
    assert!(!Window::new(&w, &pass, None).visible([61, 60], ground));
    Ok(())
}

/// The colors must not change at an invisible map border. Compare the squares
/// past the edge with the light that the same lamp gives at their distance,
/// then turn the lamp off: the nearest squares stay visible, without colors.
#[test]
fn low_light_hides_colors_across_a_border() -> Result<()> {
    let west = Point { x: 119, y: 60 };
    for lamp in [Some(Point { x: 117, y: 60 }), None] {
        let (mut world, next, maps) = rooms(west, lamp)?;
        let power = lamp.map_or(0, |at| world.map.at(at).unwrap().terrain.light_emitted);
        world.enable_senses(Calendar::new(15, 0, 91)?)?;
        let entry = Point { x: 0, y: 60 };
        world.enter_zone_at("east", Some(World::new(next, entry)?), entry)?;
        let home = world.initial_zone_id().to_string();
        world.enter_zone_at(&home, None, west)?;
        let row: Vec<_> = world
            .gaze()
            .scenario_edges(maps)
            .into_iter()
            .filter_map(|square| match square {
                EdgeSquare::Shown {
                    at: [x, 60], dim, ..
                } if x >= 120 => Some((x, dim)),
                _ => None,
            })
            .collect();
        assert!(row.len() >= 2, "{row:?}");
        for &(x, dim) in &row {
            let light = field::falloff(power, x as u16 - 117);
            assert_eq!(dim, light <= 10, "x {x}, light {light}");
        }
        assert_eq!(row[0], (120, lamp.is_none()));
    }
    Ok(())
}

/// A gracken on a parked map must see the same survivor effects as a
/// local one. Look back west across the boundary before and after a dose.
#[test]
fn gracken_beyond_the_west_edge_tracks_attention() -> Result<()> {
    use crate::{MonsterAttitude, Rank};
    let west = Point { x: 119, y: 60 };
    let east = Point { x: 0, y: 60 };
    let (mut world, next, maps) = rooms(Point { x: 118, y: 60 }, Some(Point { x: 117, y: 60 }))?;
    world.enable_wave(Wave::CURRENT)?;
    world.enable_injuries()?;
    world.enable_needs()?;
    world.enable_disease_progression()?;
    world.enable_parasites()?;
    world.enable_senses(Calendar::new(15, 12, 42)?)?;
    world.spawn_monster(west, "mon_gracke")?;
    world.enter_zone_at("east", Some(World::new(next, east)?), east)?;
    let check = |w: &World<'_>, rank| {
        let visible = w.visible_edge_creatures(maps);
        let foe = visible.iter().find(|m| m.at == [-1, 60]).unwrap();
        assert_eq!(foe.rank, Some(rank));
        let EdgeSubject::Monster { attitude, .. } = foe.subject else {
            panic!("expected the parked gracken");
        };
        assert_eq!(attitude == MonsterAttitude::Attack, rank == Rank::Hostile);
    };
    check(&world, Rank::Neutral);
    world.apply_timed("attention", 3600, 1);
    check(&world, Rank::Hostile);
    Ok(())
}

/// What: Two `mon_zombie` actors receive distinct deterministic `visual_seed`s
/// that stay identical across movement steps and zone-edge projection.
/// Why: Frontend sprite selection and facing rely on a stable per-actor seed
/// instead of tile coordinates that flicker as monsters walk or cross borders.
/// How: Spawn two `mon_zombie` actors in a lit neighboring zone, move both,
/// park the neighbor, and compare `objects.monster_seed` against `visual_seed`.
#[test]
fn monsters_keep_distinct_visual_seeds_across_steps_and_zone_edges() -> Result<()> {
    let west = Point { x: 119, y: 60 };
    let (mut world, next, maps) = rooms(west, Some(Point { x: 117, y: 60 }))?;
    let home = world.initial_zone_id().to_string();
    let entry = Point { x: 0, y: 60 };
    let mut east_world = World::new(next, entry)?;
    east_world.spawn_monster(Point { x: 1, y: 60 }, "mon_zombie")?;
    east_world.spawn_monster(Point { x: 2, y: 60 }, "mon_zombie")?;
    assert_eq!(east_world.zombies.len(), 2);
    let seed_a = east_world.zombies[0].visual_seed();
    let seed_b = east_world.zombies[1].visual_seed();
    assert_ne!(
        seed_a, seed_b,
        "two mon_zombie actors must have distinct seeds"
    );

    east_world.zombies[0].position = Point { x: 1, y: 61 };
    east_world.zombies[1].position = Point { x: 3, y: 60 };
    assert_eq!(east_world.zombies[0].visual_seed(), seed_a);
    assert_eq!(east_world.zombies[1].visual_seed(), seed_b);

    world.enable_senses(Calendar::new(15, 0, 91)?)?;
    world.enter_zone_at("east", Some(east_world), entry)?;
    world.enter_zone_at(&home, None, west)?;

    let mut seen_seeds = std::collections::BTreeMap::new();
    for square in world.gaze().scenario_edges(maps) {
        if let EdgeSquare::Shown { at, objects, .. } = square {
            if objects.monster.is_some() {
                seen_seeds.insert(at, objects.monster_seed);
            }
        }
    }
    assert_eq!(seen_seeds.get(&[121, 61]), Some(&seed_a));
    assert_eq!(seen_seeds.get(&[123, 60]), Some(&seed_b));
    Ok(())
}

/// What: adjacent-area dark tiles shown across a map boundary must not be
/// dimmed monochrome while debug clairvoyance is active. Why: completes #487
/// coverage for `Window::dim`.
#[test]
fn debug_clairvoyance_clears_dim_on_adjacent_dark_edge() -> Result<()> {
    let (mut world, east, maps) = rooms(Point { x: 119, y: 60 }, None)?;
    world.enable_wave(Wave::CURRENT)?;
    world.enable_senses(Calendar::new(15, 0, 91)?)?;
    let entry = Point { x: 0, y: 60 };
    let east_world = World::new(east, entry)?;
    world.enter_zone_at("east", Some(east_world), entry)?;
    let home = world.initial_zone_id().to_owned();
    world.enter_zone_at(&home, None, Point { x: 119, y: 60 })?;

    let edge_dim = |w: &World<'_>| {
        w.gaze()
            .scenario_edges(maps)
            .into_iter()
            .find_map(|s| match s {
                EdgeSquare::Shown {
                    at: [120, 60], dim, ..
                } => Some(dim),
                _ => None,
            })
    };
    assert_eq!(edge_dim(&world), Some(true));
    world.unlock_debug_menu();
    assert!(world.debug_toggle_clairvoyance()?);
    assert_eq!(edge_dim(&world), Some(false));
    assert!(!world.debug_toggle_clairvoyance()?);
    assert_eq!(edge_dim(&world), Some(true));
    Ok(())
}
