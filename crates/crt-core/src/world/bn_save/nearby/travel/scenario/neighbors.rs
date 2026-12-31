#[path = "neighbors/doors/tests.rs"]
mod doors;
mod furniture;
mod transfer;

use super::*;
use crate::{EdgeSquare, Outcome};

const EDGE: Point = Point { x: LAST, y: 60 };

fn daylight() -> Result<(World<'static>, &'static MapLibrary)> {
    let (mut world, maps) = shelter(42)?;
    let calendar = Calendar::new(15, 12, 30).unwrap();
    world.enable_senses(calendar)?;
    Ok((world, maps))
}

/// Trigger an actual spear snare across the border. Damage belongs to the
/// survivor, while the spent trap and reserved return square stay in the east.
#[test]
fn scenario_neighbor_trap_misfire_hurts_the_survivor_without_moving_either_map() -> Result<()> {
    use crate::TrapOutcome;
    let (mut initial, maps) = daylight()?;
    initial.enable_injuries()?;
    initial.enable_combat()?;
    initial.enable_ranged()?;
    initial.player = EDGE;
    initial.draw_native_neighbor(maps, East)?;
    initial.refresh_senses();
    let (id, at) = initial.scenario_neighbor(East).context("east square")?;
    let reserved = initial.zones.parked[&id].player;
    let home = initial.active_zone().to_owned();
    // Try independent rolls, without depending on the number of random
    // draws consumed during an earlier search for visible traps.
    let mut hurt = None;
    let cost = u64::from(initial.elapsed_cost(crate::MOVES_PER_TURN));
    for seed in 0..16 {
        let mut w = initial.clone();
        w.prepare_traps(seed)?;
        w.with_parked_area(&id, |w| w.put_trap(at, "tr_snare_spear"))
            .context("east floor")?;
        assert_eq!(w.neighbor_disarm_target(East).unwrap().id, "tr_snare_spear");
        if w.disarm_neighbor_trap(East)? == TrapOutcome::Misfire {
            hurt = Some(w);
            break;
        }
    }
    let mut w = hurt.context("expected a spear snare misfire")?;
    assert_eq!(w.elapsed_moves(), cost);
    assert!(w.damage_taken() > 0);
    let event = w.trap_event().context("misfire")?;
    assert_eq!(event.outcome, TrapOutcome::Misfire);
    assert_eq!(event.zone.as_deref(), Some(id.as_str()));
    assert_eq!(event.position, at);
    assert_eq!(w.player(), EDGE);
    assert_eq!(w.active_zone(), home);
    assert_eq!(w.zones.parked[&id].player, reserved);
    assert!(w.neighbor_disarm_target(East).is_none());
    assert!(w.disarm_neighbor_trap(East).is_err());
    assert_eq!(w.elapsed_moves(), cost);
    // A single-square operation must not take apart a multi-square engine
    // or partially resolve a field on only one side of the border.
    initial.prepare_traps(8)?;
    for trap in ["tr_engine", "tr_mine_incendiary", "tr_landmine"] {
        initial
            .with_parked_area(&id, |w| w.put_trap(at, trap))
            .context("east floor")?;
        assert!(initial.neighbor_disarm_target(East).is_none(), "{trap}");
        assert!(initial.disarm_neighbor_trap(East).is_err());
        assert_eq!(initial.elapsed_moves(), 0);
    }
    Ok(())
}

/// Reveal the first playable square east of the shelter. The map is
/// populated once, but the survivor stays put until actually walking east.
#[test]
fn visible_neighbor_is_playable_before_entry_and_after_reload() -> Result<()> {
    let (mut initial, maps) = daylight()?;
    let calendar = Calendar::new(15, 12, 30).unwrap();
    let data = initial.map.catalog();
    initial.enable_injuries()?;
    initial.enable_combat()?;
    initial.enable_ranged()?;
    initial.enable_environment(calendar, 42)?;
    initial.enable_radiation(0)?;
    initial.enable_settlement(calendar)?;
    initial.enable_traps(42)?;
    initial.enable_lifecycle(42)?;
    initial.enable_community(data.community_catalog()?)?;
    initial.enable_vehicles(data.vehicle_catalog()?, calendar)?;
    let sections = initial.scenario_sections();
    initial.populate_residents(sections.as_deref(), 42)?;
    initial.populate_vehicle_sections(sections.as_deref(), 42)?;
    let mut world = initial.clone();
    world.apply(Action::Wait);
    world.player = EDGE;
    world.observe();
    let [x, y, z] = world.map.absolute_position(EDGE).unwrap();
    let landing = [(x + 1).div_euclid(24), y.div_euclid(24), z];
    let far = [landing[0] + 4, landing[1], z];
    assert!(!world.remembered_overmap_tile(landing));
    assert_eq!(world.visited_zones().count(), 1);
    let time = world.elapsed_moves();
    world.update_scenario_neighborhood(maps);
    assert_eq!(world.player(), EDGE);
    assert_eq!(world.active_zone(), initial.active_zone());
    assert_eq!(world.elapsed_moves(), time);
    // In bright daylight the 60-square radius may also meet the southern edge.
    let (id, arrival) = world
        .scenario_neighbor(East)
        .context("missing eastern neighbor")?;
    assert_eq!(arrival, Point { x: 0, y: EDGE.y });
    let area = &world.zones.parked[&id];
    assert_eq!(
        area.map.absolute_position(Point { x: 0, y: EDGE.y }),
        Some([x + 1, y, z])
    );
    assert!(area.map.overmap_tile_bounds(far).is_some());
    let ground = world
        .with_parked_area(&id, |w| {
            w.instances()
                .filter(|item| item.position.is_some())
                .collect::<Vec<_>>()
        })
        .context("missing populated neighbor")?;
    assert!(!ground.is_empty(), "exercise real generated loot");
    let visible_loot = |game: &World<'_>| {
        game.gaze()
            .scenario_edges(maps)
            .into_iter()
            .filter_map(|cell| match cell {
                EdgeSquare::Shown { at, objects, .. } => Some((at, objects.item?)),
                EdgeSquare::Memory { .. } => None,
            })
            .collect::<Vec<_>>()
    };
    let shown = visible_loot(&world);
    assert!(!shown.is_empty(), "show actual items across the seam");
    let saved = world.snapshot()?;
    let bytes = serde_json::to_vec(&saved)?;
    world.update_scenario_neighborhood(maps);
    assert!(
        bytes == serde_json::to_vec(&world.snapshot()?)?,
        "second observation changed the save"
    );
    let mut resumed = initial;
    resumed.redraw_native_areas(&saved, maps)?;
    resumed.restore_snapshot(&saved, |_| unreachable!())?;
    for game in [&mut world, &mut resumed] {
        game.validate_resident_zones()?;
        game.validate_vehicle_zones()?;
        assert_eq!(visible_loot(game), shown);
        assert!(game.remembered_overmap_tile(landing));
        assert!(!game.remembered_overmap_tile(far));
        assert_eq!(game.elapsed_moves(), time);
        assert_eq!(game.player(), EDGE);
        assert_eq!(game.active_zone(), "bn/start");
        game.travel_native_horizontal(East)?;
        assert_eq!(game.active_zone(), id);
        assert_eq!(
            game.map.absolute_position(game.player()),
            Some([x + 1, y, z])
        );
        assert!(game.elapsed_moves() > time);
        assert!(ground
            .iter()
            .all(|item| game.instance(item.id) == Some(*item)));
        assert!(!game.remembered_overmap_tile(far));
    }
    Ok(())
}

/// Stage a ready-to-deliver mission between pickup and the turn's objective
/// check. A parked floor's reserved return square must never claim the dose.
#[test]
fn generating_a_neighbor_does_not_complete_the_survivors_mission() -> Result<()> {
    let (mut world, maps) = daylight()?;
    let data = world.map.catalog();
    world.enable_community(data.community_catalog()?)?;
    world.start_scenario_mission("MISSION_INFECTED_START_FIND_ANTIBIOTICS")?;
    let drug = data.item_kind("antibiotics").context("antibiotics")?;
    let id = world.give_starting_item(drug)?;
    world.player = EDGE;
    world.observe();
    assert_eq!(world.drop_item(id, 1, EDGE), Outcome::Dropped(drug));
    world.apply(Action::Wait);
    assert_eq!(world.pickup(id), Outcome::PickedUp(drug));
    let mission = world
        .scenario_mission()
        .context("starting mission")?
        .clone();
    assert!(mission.completed_at.is_none());
    let dose = world.instance(id).context("carried dose")?;
    world.update_scenario_neighborhood(maps);
    assert!(world.scenario_neighbor(East).is_some());
    assert_eq!(world.scenario_mission(), Some(&mission));
    assert_eq!(world.instance(id), Some(dose));
    world.apply(Action::Wait);
    assert!(world.scenario_mission().unwrap().completed_at.is_some());
    Ok(())
}

/// An older release should still remember the eastern margin without
/// allocating new actor or item identities while replaying its actions.
#[test]
fn older_campaigns_keep_scenario_neighbors_as_terrain_previews() -> Result<()> {
    let (mut world, maps) = daylight()?;
    world.wave = Wave::of_release("0.209.0");
    world.player = EDGE;
    world.observe();
    let [x, y, z] = world.map.absolute_position(EDGE).unwrap();
    let landing = [(x + 1).div_euclid(24), y.div_euclid(24), z];
    assert!(!world.remembered_overmap_tile(landing));
    world.update_scenario_neighborhood(maps);
    assert!(world.remembered_overmap_tile(landing));
    assert_eq!(world.visited_zones().count(), 1);
    Ok(())
}

fn door_action(w: &mut World<'_>, action: Action, expected: Outcome, moves: u32) {
    let player = w.player();
    let before = w.elapsed_moves();
    let cost = u64::from(w.elapsed_cost(moves));
    assert_eq!(w.apply(action), expected);
    assert_eq!(w.elapsed_moves() - before, cost, "{action:?}");
    assert_eq!(w.player(), player);
}

/// Operate an ordinary shelter door in both directions. Only a successful
/// close costs 90 moves, and the previous rules still charge a full turn.
#[test]
fn scenario_door_prices_open_close_and_refusal() -> Result<()> {
    let (mut w, _) = daylight()?;
    w.enable_settlement(Calendar::default())?;
    let at = w.player().neighbor(East).context("shelter door")?;
    let door = crate::Cell {
        terrain: w.map.catalog().terrain("t_door_o").unwrap(),
        furniture: None,
    };
    w.set_site_tile(at, door);
    let mut older = w.clone();
    older.wave = Wave::of_release("0.209.0");
    door_action(&mut older, Action::Close(East), Outcome::Closed, 100);
    door_action(&mut w, Action::Open(East), Outcome::Blocked, 0);
    door_action(&mut w, Action::Close(East), Outcome::Closed, 90);
    door_action(&mut w, Action::Close(East), Outcome::Blocked, 0);
    door_action(&mut w, Action::Open(East), Outcome::Opened, 100);
    door_action(&mut w, Action::Close(East), Outcome::Closed, 90);
    door_action(&mut w, Action::Step(East), Outcome::Opened, 100);
    Ok(())
}

/// Draw the entire west face of the eastern neighbor as an opaque wall.
/// The midpoint of each side stays in place under mapgen rotations.
fn walled_neighbor(world: &World<'_>, opening: &str) -> Result<MapLibrary> {
    let [x, y, z] = world.scenario_origin().context("scenario start")?;
    let mut ids = std::collections::BTreeSet::new();
    for dy in -2..=2 {
        let id = world
            .scenario_terrain([x + 3, y + dy, z])
            .context("eastern overmap terrain")?;
        ids.insert(id);
        for suffix in ["_north", "_east", "_south", "_west"] {
            if let Some(base) = id.strip_suffix(suffix) {
                ids.insert(base);
            }
        }
    }
    let rows: [_; 24] = std::array::from_fn(|y| match y {
        0 | 23 => "###########++###########",
        11 | 12 => "+......................+",
        _ => "#......................#",
    });
    let text = serde_json::json!({
        "type": "mapgen",
        "method": "json",
        "om_terrain": ids,
        "object": {
            "rows": rows,
            "terrain": {".": "t_floor", "#": "t_wall", "+": opening}
        }
    })
    .to_string();
    let mut maps = MapLibrary::with_start_maps();
    maps.add(
        &crate::catalog::optional::Row::Whole(&text),
        std::path::Path::new("closed-edge.json"),
        0,
    )?;
    maps.finish(world.map.catalog());
    Ok(maps)
}

/// A visible door is the only possible crossing. Merely looking or recalling
/// it must leave the zone unpopulated until a real observation sees it.
#[test]
fn visible_closed_neighbor_door_can_open_before_entry_and_after_reload() -> Result<()> {
    let (initial, _) = daylight()?;
    let maps = walled_neighbor(&initial, "t_door_c")?;
    let mut world = initial.clone();
    world.apply(Action::Wait);
    world.player = EDGE;
    world.observe();
    let [x, y, z] = world.map.absolute_position(EDGE).unwrap();
    let landing = [(x + 1).div_euclid(24), y.div_euclid(24), z];
    let before = serde_json::to_vec(&world.snapshot()?)?;
    let preview = world.gaze().scenario_edges(&maps);
    assert!(preview.iter().any(|square| matches!(square,
        EdgeSquare::Shown { at: [120, 60], cell, .. } if cell.terrain.id == "t_door_c"
    )));
    assert!(!preview.iter().any(|square| matches!(square,
        EdgeSquare::Shown { at: [120..=239, 0..=119], cell, .. } if cell.move_cost().is_some()
    )));
    assert!(before == serde_json::to_vec(&world.snapshot()?)?);
    world.observe_scenario_edges(&maps);
    assert!(world.remembered_overmap_tile(landing));
    assert_eq!(world.visited_zones().count(), 1);
    world.player = initial.player();
    world.observe();
    assert!(world
        .gaze()
        .scenario_edges(&maps)
        .iter()
        .any(|square| { matches!(square, EdgeSquare::Memory { at: [120, 60], .. }) }));
    world.update_scenario_neighborhood(&maps);
    world.player = EDGE;
    world.observe();
    assert!(world.scenario_neighbor(East).is_none());

    let time = world.elapsed_moves();
    world.update_scenario_neighborhood(&maps);
    let (id, at) = world.scenario_neighbor(East).context("unpopulated door")?;
    assert!(world.zone_map(&id).unwrap().standing_cost(at).is_none());
    let saved = world.snapshot()?;
    world.update_scenario_neighborhood(&maps);
    assert!(serde_json::to_vec(&saved)? == serde_json::to_vec(&world.snapshot()?)?);
    let mut resumed = initial;
    resumed.redraw_native_areas(&saved, &maps)?;
    resumed.restore_snapshot(&saved, |_| unreachable!())?;
    for game in [&mut world, &mut resumed] {
        assert_eq!(game.player(), EDGE);
        assert_eq!(game.elapsed_moves(), time);
        assert!(game.remembered_overmap_tile(landing));
        assert!(!game.remembered_overmap_tile([landing[0] + 4, landing[1], z]));
        assert!(game.can_operate_neighbor_door(East, true));
        assert!(game.travel_native_horizontal(East).is_err());
        assert_eq!(game.elapsed_moves(), time);
        assert_eq!(game.apply(Action::Open(East)), Outcome::Opened);
        assert_eq!(game.player(), EDGE);
        game.travel_native_horizontal(East)?;
        assert_eq!(game.active_zone(), id);
        assert_eq!(game.player(), at);
    }
    Ok(())
}

/// An opaque wall has no opening transition. Neither a view nor an attempted
/// generation may connect its unreachable interior to the scenario.
#[test]
fn sealed_neighbor_wall_does_not_connect_floors() -> Result<()> {
    let (mut world, _) = daylight()?;
    let maps = walled_neighbor(&world, "t_wall")?;
    world.player = EDGE;
    world.observe();
    assert!(world
        .gaze()
        .scenario_edges(&maps)
        .iter()
        .any(|square| matches!(square,
            EdgeSquare::Shown { at: [120, 60], cell, .. } if cell.terrain.id == "t_wall"
        )));
    assert!(world.draw_native_neighbor(&maps, East).is_err());
    world.update_scenario_neighborhood(&maps);
    assert!(world.scenario_neighbor(East).is_none());
    Ok(())
}

/// Look through a closed curtain one square east of the active map. Saving
/// while peeking must keep the sight line, and tearing it down must change
/// only the parked window and yield one set of supplies at the survivor.
#[test]
fn scenario_neighbor_curtains_keep_the_view_and_reward_after_reload() -> Result<()> {
    use crate::work::{Target, Worker};
    let (mut initial, maps) = daylight()?;
    initial.enable_settlement(Calendar::default())?;
    let mut w = initial.clone();
    w.apply(Action::Wait);
    w.player = EDGE;
    w.draw_native_neighbor(maps, East)?;
    let (id, at) = w.scenario_neighbor(East).context("the east floor")?;
    let data = w.map.catalog();
    let cell = |name| crate::Cell {
        terrain: data.terrain(name).unwrap(),
        furniture: None,
    };
    let offer = |game: &World<'_>, job: &str| {
        game.work_offers(Worker::Survivor, &Target::Neighbor(East))
            .into_iter()
            .find(|o| o.job.id == job && o.plan.is_ok())
            .map(|o| o.order)
    };
    let beyond = |game: &World<'_>| {
        game.gaze()
            .scenario_edges(maps)
            .iter()
            .any(|square| matches!(square, EdgeSquare::Shown { at: [121, 60], .. }))
    };
    let next = at.neighbor(East).unwrap();
    w.edit_floor(&id, next, cell("t_dirt"))?;
    std::sync::Arc::make_mut(w.zones.parked.get_mut(&id).unwrap()).player = next;
    w.edit_floor(&id, at, cell("t_curtains"))?;
    w.set_site_tile(EDGE, cell("t_dirt"));
    assert!(offer(&w, "curtain_peek").is_none());
    assert!(offer(&w, "curtain_tear").is_none());
    for y in EDGE.y - 1..=EDGE.y + 1 {
        for x in EDGE.x - 1..=EDGE.x {
            w.set_site_tile(Point { x, y }, cell("t_floor"));
        }
    }
    w.refresh_senses();
    assert!(!beyond(&w));
    let before = w.elapsed_moves();
    let cost = u64::from(w.elapsed_cost(200));
    let peek = offer(&w, "curtain_peek").context("peek from inside")?;
    w.start_work("curtain_peek", peek, u32::MAX)?;
    assert_eq!(w.elapsed_moves() - before, cost);
    let saved = w.snapshot()?;
    let mut resumed = initial.clone();
    resumed.redraw_native_areas(&saved, maps)?;
    resumed.restore_snapshot(&saved, |_| unreachable!())?;
    for game in [&mut w, &mut resumed] {
        assert_eq!(game.player(), EDGE);
        assert_eq!(game.peeked_edge(), Some([120, 60]));
        assert!(beyond(game));
        game.end_peek();
        assert!(!beyond(game));
    }

    let count = |game: &World<'_>, item: &str| {
        game.ground_instances_at(EDGE)
            .filter(|it| game.item_id(it.kind) == item)
            .map(|it| game.item_units(it.id))
            .sum::<u32>()
    };
    let materials = [("nail", 4), ("sheet", 2), ("stick", 1), ("string_36", 1)];
    let previous = materials.map(|(item, _)| count(&resumed, item));
    let before = resumed.elapsed_moves();
    let cost = u64::from(resumed.elapsed_cost(1000));
    let tear = offer(&resumed, "curtain_tear").context("remove the curtains")?;
    resumed.start_work("curtain_tear", tear.clone(), u32::MAX)?;
    assert_eq!(resumed.elapsed_moves() - before, cost);
    let saved = resumed.snapshot()?;
    initial.redraw_native_areas(&saved, maps)?;
    initial.restore_snapshot(&saved, |_| unreachable!())?;
    for game in [&mut resumed, &mut initial] {
        assert_eq!(game.player(), EDGE);
        assert_eq!(game.map.at(EDGE).unwrap().terrain.id, "t_floor");
        assert_eq!(
            game.zone_map(&id).unwrap().at(at).unwrap().terrain.id,
            "t_window_no_curtains"
        );
        assert!(beyond(game));
        assert!(offer(game, "curtain_tear").is_none());
        assert!(game
            .start_work("curtain_tear", tear.clone(), u32::MAX)
            .is_err());
        for ((item, gain), n) in materials.into_iter().zip(previous) {
            assert_eq!(count(game, item), n + gain, "{item}");
        }
    }
    Ok(())
}

/// Removing curtains from a passable window closes the opening. If it was
/// the parked floor's return square, the save must use a free square instead.
#[test]
fn scenario_neighbor_curtains_preserve_a_valid_return_square() -> Result<()> {
    use crate::work::{Target, Worker};
    let (mut initial, maps) = daylight()?;
    initial.enable_settlement(Calendar::default())?;
    let mut w = initial.clone();
    w.apply(Action::Wait);
    w.player = EDGE;
    w.draw_native_neighbor(maps, East)?;
    let (id, at) = w.scenario_neighbor(East).context("the east floor")?;
    let window = crate::Cell {
        terrain: w.map.catalog().terrain("t_window_open").unwrap(),
        furniture: None,
    };
    w.edit_floor(&id, at, window)?;
    std::sync::Arc::make_mut(w.zones.parked.get_mut(&id).unwrap()).player = at;
    let jobs = w.work_offers(Worker::Survivor, &Target::Neighbor(East));
    let [tear] = jobs.as_slice() else {
        anyhow::bail!("expected only curtain removal on an open window");
    };
    assert_eq!(tear.job.id, "curtain_tear");
    w.start_work(tear.job.id, tear.order.clone(), u32::MAX)?;
    assert_ne!(w.zones.parked[&id].player, at);
    let saved = w.snapshot()?;
    initial.redraw_native_areas(&saved, maps)?;
    initial.restore_snapshot(&saved, |_| unreachable!())?;
    assert_eq!(initial.player(), EDGE);
    assert_eq!(initial.zones.parked[&id].player, w.zones.parked[&id].player);
    Ok(())
}

/// Close an open door in the last square of a parked area. The survivor
/// stays in place and the new closed tile cannot be the resume position.
#[test]
fn scenario_neighbor_door_uses_the_real_side_and_survives_reload() -> Result<()> {
    let (mut initial, maps) = daylight()?;
    initial.enable_settlement(Calendar::default())?;
    let mut w = initial.clone();
    w.apply(Action::Wait);
    w.player = EDGE;
    w.draw_native_neighbor(maps, East)?;
    let (id, at) = w.scenario_neighbor(East).context("the east floor")?;
    let door = crate::Cell {
        terrain: w.map.catalog().terrain("t_door_o").unwrap(),
        furniture: None,
    };
    w.edit_floor(&id, at, door)?;
    std::sync::Arc::make_mut(w.zones.parked.get_mut(&id).unwrap()).player = at;
    assert!(w.can_operate_neighbor_door(East, false));
    assert!(!w.can_operate_neighbor_door(East, true));
    door_action(&mut w, Action::Open(East), Outcome::Blocked, 0);
    door_action(&mut w, Action::Close(East), Outcome::Closed, 90);
    assert_eq!(w.player(), EDGE);
    assert_eq!(
        w.zone_map(&id).unwrap().at(at).unwrap().terrain.id,
        "t_door_c"
    );
    assert_ne!(w.zones.parked[&id].player, at);
    door_action(&mut w, Action::Close(East), Outcome::Blocked, 0);
    let saved = w.snapshot()?;
    let mut resumed = initial;
    resumed.redraw_native_areas(&saved, maps)?;
    resumed.restore_snapshot(&saved, |_| unreachable!())?;
    assert_eq!(w.elapsed_moves(), resumed.elapsed_moves());
    for game in [&mut w, &mut resumed] {
        assert!(game.can_operate_neighbor_door(East, true));
        door_action(game, Action::Step(East), Outcome::Opened, 100);
        assert_eq!(game.player(), EDGE);
        door_action(game, Action::Close(East), Outcome::Closed, 90);
        door_action(game, Action::Open(East), Outcome::Opened, 100);
        game.travel_native_horizontal(East)?;
        assert_eq!(game.player(), at);
    }
    Ok(())
}
