//! The open air above real places of the BN data.
use anyhow::{Context, Result};

use super::*;
use crate::{catalog::checkout::checkout, overmap::ScenarioStart, Calendar, Survivor, Wave};

const NONE: FloorSource<'static> = FloorSource::Bare;

/// The usual start of a new game: a shelter in its overmap.
pub(in crate::world) fn shelter(wave: Wave) -> Result<(World<'static>, &'static MapLibrary)> {
    let (data, maps) = checkout();
    let (mut world, _) = World::new_scenario(
        data,
        maps,
        ScenarioStart {
            seed: 42,
            location: data
                .character_catalog()?
                .start_location("sloc_shelter")
                .context("shelter")?,
            bordered: false,
            map_extra: None,
            survivor: Survivor::new(data),
            wave,
        },
    )?;
    world.clear_starting_monsters(world.player())?;
    world.enable_senses(Calendar::new(15, 12, 30)?)?;
    if world.settlement.is_none() {
        world.enable_settlement(Calendar::default())?;
    }
    Ok((world, maps))
}

/// The surface of a game that starts in or on it.
fn ground(world: &World<'_>) -> String {
    let id = world
        .visited_zones()
        .find(|id| world.zone_map(id).is_some_and(|m| m.elevation() == 0));
    id.expect("the ground").to_owned()
}

fn json(world: &World<'_>) -> Result<String> {
    Ok(serde_json::to_string(&world.snapshot()?)?)
}

pub(in crate::world) fn reload(
    initial: &World<'static>,
    world: &World<'static>,
    maps: &MapLibrary,
) -> Result<World<'static>> {
    let text = json(world)?;
    let saved = serde_json::from_str(&text)?;
    let mut fresh = initial.clone();
    fresh.redraw_native_areas(&saved, maps)?;
    fresh.restore_snapshot(&saved, |_| unreachable!())?;
    assert_eq!(json(&fresh)?, text);
    Ok(fresh)
}

/// What: the floor above a new shelter carries its roofs, and only air next
/// to them. Why: an aircraft must be able to land on a roof and must not find
/// ground in the air. How: compare each square with the roof of the terrain
/// below, and with what `floor_square` told before the floor existed.
#[test]
fn the_floor_above_has_the_roofs_of_the_squares_below() -> Result<()> {
    let (mut world, maps) = shelter(Wave::CURRENT)?;
    let home = ground(&world);
    let peek = |w: &World<'static>, p| w.floor_square(&home, Vertical::Up, p);
    let before = world.clone();
    let id = world.ensure_floor(&home, Vertical::Up, FloorSource::Maps(maps))?;
    let (low, high) = (
        world.zone_map(&home).context("low")?,
        world.zone_map(&id).context("high")?,
    );
    assert_eq!(high.elevation(), 1);
    let (mut roofs, mut air) = (0, 0);
    for p in (0..low.height()).flat_map(|y| (0..low.width()).map(move |x| Point { x, y })) {
        let up = high.at(p).context("square")?;
        if let Some(told) = peek(&before, p) {
            assert_eq!(told.terrain.id, up.terrain.id, "{p:?}");
        }
        let roof = low.at(p).and_then(|c| c.terrain.roof.as_deref());
        if up.terrain.id == "t_open_air" {
            assert!(roof.map_or(true, |r| r == "t_null"), "{p:?} {roof:?}");
            assert!(!high.supported(up));
            air += 1;
        } else {
            roofs += 1;
        }
    }
    assert!(roofs > 0 && air > roofs, "{roofs} {air}");
    // Asking again gives the same floor.
    let once = json(&world)?;
    assert_eq!(world.ensure_floor(&home, Vertical::Up, NONE)?, id);
    assert_eq!(json(&world)?, once);
    Ok(())
}

/// What: floors far above the ground, with nothing on them, load again and
/// cost nothing once swept. Why: a flight over many areas may not fill the
/// save. How: climb five floors, reload, sweep and compare with the save from
/// before the climb.
#[test]
fn empty_air_loads_again_and_leaves_nothing_behind() -> Result<()> {
    let (initial, maps) = shelter(Wave::CURRENT)?;
    let mut world = initial.clone();
    let home = ground(&world);
    let first = world.ensure_floor(&home, Vertical::Up, FloorSource::Maps(maps))?;
    let kept = !world.is_bare_floor(&first);
    let before = json(&world)?;
    let mut at = first;
    for z in 2..=5 {
        at = world.ensure_floor(&at, Vertical::Up, FloorSource::Maps(maps))?;
        assert_eq!(world.zone_map(&at).context("air")?.elevation(), z);
        assert!(world.is_bare_floor(&at));
    }
    let mut loaded = reload(&initial, &world, maps)?;
    for w in [&mut world, &mut loaded] {
        w.sweep_air();
        // Item ids and random numbers never moved, so the save is the same.
        if kept {
            assert_eq!(json(w)?, before);
        }
        assert!(w.zone_map(&at).is_none());
        reload(&initial, w, maps)?;
    }
    Ok(())
}

/// What: an air floor that holds an item stays, with those below it. Why:
/// what a flight leaves on a roof may not vanish. How: put a rock there,
/// sweep, and load.
#[test]
fn an_item_keeps_its_floor() -> Result<()> {
    let (initial, maps) = shelter(Wave::CURRENT)?;
    let mut world = initial.clone();
    let home = ground(&world);
    let low = world.ensure_floor(&home, Vertical::Up, FloorSource::Maps(maps))?;
    let high = world.ensure_floor(&low, Vertical::Up, FloorSource::Maps(maps))?;
    let rock = checkout().0.item_kind("rock").context("rock")?;
    world.place_remains(&high, Point { x: 3, y: 3 }, rock, 1, 0);
    world.sweep_air();
    assert!(world.zone_map(&low).is_some() && world.zone_map(&high).is_some());
    reload(&initial, &world, maps)?;
    Ok(())
}

/// What: no floor beyond +10, none in a game of an older release, and a
/// refusal changes nothing. How: climb to the limit and compare the save
/// around the refusals.
#[test]
fn the_air_ends_at_the_limit_and_at_old_games() -> Result<()> {
    let (mut world, _) = shelter(Wave::CURRENT)?;
    let mut at = ground(&world);
    for _ in 0..10 {
        at = world.ensure_floor(&at, Vertical::Up, NONE)?;
    }
    let before = json(&world)?;
    assert!(world.ensure_floor(&at, Vertical::Up, NONE).is_err());
    assert_eq!(json(&world)?, before);

    let old = Wave::of_release("0.208.0").context("release")?;
    let (mut world, _) = shelter(old)?;
    let home = ground(&world);
    let before = json(&world)?;
    assert!(world.ensure_floor(&home, Vertical::Up, NONE).is_err());
    world.sweep_air();
    assert_eq!(json(&world)?, before);
    Ok(())
}

/// What: over the old campaign's valley the stairs of its tower describe the
/// floor above, so the generator draws it and nobody makes it up. The floor
/// over that one is open air. Why: both kinds must load in the same save.
/// How: ask without and with the generator, then load.
#[test]
fn the_campaign_draws_what_its_stairs_describe() -> Result<()> {
    use crate::overmap::Overmap;
    let (data, maps) = checkout();
    let plan = Frontier::new(42);
    let surface = Overmap::new(42);
    let make = || -> Result<World<'static>> {
        let at = surface.vertical_access(Vertical::Up).context("stairs")?;
        let mut world = World::new(surface.generate_layered(data)?, at)?;
        world.enable_wave(Wave::CURRENT)?;
        world.enable_senses(Calendar::default())?;
        world.enable_settlement(Calendar::default())?;
        Ok(world)
    };
    let mut world = make()?;
    let before = json(&world)?;
    assert!(world.ensure_floor("valley", Vertical::Up, NONE).is_err());
    assert_eq!(json(&world)?, before);
    let source = FloorSource::Campaign(&plan, maps);
    let tower = world.ensure_floor("valley", Vertical::Up, source)?;
    assert!(!world.is_bare_floor(&tower));
    assert_eq!((world.active_zone(), world.elapsed_moves()), ("valley", 0));
    let mut top = tower;
    while !world.is_bare_floor(&top) {
        top = world.ensure_floor(&top, Vertical::Up, source)?;
    }
    world.validate_layered_zones()?;
    let mut fresh = make()?;
    fresh.restore_snapshot(&world.snapshot()?, |id| {
        let at = LevelCoord::from_zone_id(id).context("floor")?;
        Ok(plan.generate_level(data, maps, at)?.world)
    })?;
    assert_eq!(json(&fresh)?, json(&world)?);
    assert!(fresh.zone_map(&top).is_some());
    Ok(())
}

/// What: a save in which the survivor stands in the open air is refused.
/// Why: only a vehicle can hold somebody there. How: enter the air floor
/// with the survivor on an empty square and load that save.
#[test]
fn nobody_stands_in_the_air() -> Result<()> {
    let (initial, maps) = shelter(Wave::CURRENT)?;
    let mut world = initial.clone();
    let home = ground(&world);
    let mut at = home;
    for _ in 0..2 {
        at = world.ensure_floor(&at, Vertical::Up, FloorSource::Maps(maps))?;
    }
    world.enter_zone(&at, None)?;
    let saved = world.snapshot()?;
    let mut fresh = initial.clone();
    fresh.redraw_native_areas(&saved, maps)?;
    let error = fresh.restore_snapshot(&saved, |_| unreachable!());
    let text = format!("{:#}", error.err().context("loaded")?);
    assert!(text.contains("in the air"), "{text}");
    Ok(())
}

/// What: over an imported area, which has no overmap, the made floor has a
/// roof only where BN saw a ceiling. Why: a roof with a hole would hold a
/// vehicle over nothing. How: two walls, one under a saved hole, then load.
#[test]
fn an_import_has_roofs_only_under_its_ceiling() -> Result<()> {
    let (data, _) = checkout();
    let tile = |id: &str| Cell {
        terrain: data.terrain(id).unwrap(),
        furniture: None,
    };
    let make = || -> Result<World<'static>> {
        let mut cells = vec![tile("t_dirt"); 24 * 12];
        let walls = [Point { x: 5, y: 5 }, Point { x: 17, y: 5 }];
        for p in walls {
            cells[usize::from(p.y) * 24 + usize::from(p.x)] = tile("t_brick_wall");
        }
        let mut map = Map::from_cells(data, 24, 12, cells);
        map.native = Some(std::sync::Arc::new(crate::map::NativeFloor {
            origin: [0, 0, 0],
            saved: (1 << 100) - 1,
            connections: [0; 6],
            offsets: Default::default(),
            // BN calls the first submap outside, the second one covered.
            sky: [((0, 0), [0xfff; 12]), ((1, 0), [0; 12])].into(),
            sites: Default::default(),
            bare: Default::default(),
        }));
        let mut world = World::new(map, Point { x: 1, y: 1 })?;
        world.enable_wave(Wave::CURRENT)?;
        world.enable_senses(Calendar::default())?;
        world.enable_settlement(Calendar::default())?;
        Ok(world)
    };
    let mut world = make()?;
    let up = world.ensure_floor("valley", Vertical::Up, NONE)?;
    assert_eq!(up, "bn/1");
    let id = |x| {
        world
            .zone_map(&up)?
            .at(Point { x, y: 5 })
            .map(|c| &*c.terrain.id)
    };
    assert_eq!(
        [id(5), id(17), id(20)],
        [Some("t_open_air"), Some("t_flat_roof"), Some("t_open_air")]
    );
    let mut fresh = make()?;
    fresh.restore_snapshot(&world.snapshot()?, |_| unreachable!())?;
    assert_eq!(json(&fresh)?, json(&world)?);
    Ok(())
}
