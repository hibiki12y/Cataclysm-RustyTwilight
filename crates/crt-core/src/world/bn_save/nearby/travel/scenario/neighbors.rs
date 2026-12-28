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
    let before = w.elapsed_moves();
    let cost = u64::from(w.elapsed_cost(crate::MOVES_PER_TURN));
    assert_eq!(w.apply(Action::Close(East)), Outcome::Closed);
    assert_eq!(w.elapsed_moves() - before, cost);
    assert_eq!(w.player(), EDGE);
    assert_eq!(
        w.zone_map(&id).unwrap().at(at).unwrap().terrain.id,
        "t_door_c"
    );
    assert_ne!(w.zones.parked[&id].player, at);
    assert_eq!(w.apply(Action::Close(East)), Outcome::Blocked);
    assert_eq!(w.elapsed_moves() - before, cost);
    let saved = w.snapshot()?;
    let mut resumed = initial;
    resumed.redraw_native_areas(&saved, maps)?;
    resumed.restore_snapshot(&saved, |_| unreachable!())?;
    for game in [&mut w, &mut resumed] {
        assert!(game.can_operate_neighbor_door(East, true));
        assert_eq!(game.apply(Action::Step(East)), Outcome::Opened);
        assert_eq!(game.player(), EDGE);
        assert_eq!(game.apply(Action::Close(East)), Outcome::Closed);
        assert_eq!(game.apply(Action::Open(East)), Outcome::Opened);
        game.travel_native_horizontal(East)?;
        assert_eq!(game.player(), at);
    }
    Ok(())
}
