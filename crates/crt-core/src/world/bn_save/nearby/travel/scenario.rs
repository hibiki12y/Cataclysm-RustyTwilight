//! Exercise the actual 5×5 area generation and the saved-area graph together.
mod melee;
mod neighbors;

use super::{Direction::*, World, LAST};
use crate::{
    catalog::checkout::checkout, overmap::ScenarioStart, vehicles::VehicleAction, Action, Calendar,
    MapLibrary, Point, Survivor, Wave,
};
use anyhow::{Context, Result};

fn shelter(seed: u64) -> Result<(World<'static>, &'static MapLibrary)> {
    let (data, maps) = checkout();
    let (mut world, _) = World::new_scenario(
        data,
        maps,
        ScenarioStart {
            seed,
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
    Ok((world, maps))
}

/// A diagonal can cross one side or two. Verify absolute positions both
/// ways and reopen the save while the original area is parked.
#[test]
fn scenario_diagonal_steps_across_sides_and_corners() -> Result<()> {
    let (mut initial, maps) = shelter(42)?;
    initial.enable_senses(Calendar::default())?;
    for y in [60, 0] {
        let mut w = initial.clone();
        w.apply(Action::Wait);
        w.player = Point { x: LAST, y };
        let origin = w.map.absolute_position(w.player()).unwrap();
        let [x, y, z] = origin;
        let to = [x + 1, y - 1, z];
        assert_eq!(w.native_exit(NorthEast), Some((w.player(), to)));
        w.draw_native_neighbor(maps, NorthEast)?;
        assert_eq!(w.native_exit(NorthEast), Some((w.player(), to)));
        let before = w.elapsed_moves();
        w.travel_native_horizontal(NorthEast)?;
        assert!(w.elapsed_moves() > before);
        assert_eq!(w.map.absolute_position(w.player()), Some(to));
        let saved = w.snapshot()?;
        let mut resumed = initial.clone();
        resumed.redraw_native_areas(&saved, maps)?;
        resumed.restore_snapshot(&saved, |_| unreachable!())?;
        assert_eq!(resumed.map.absolute_position(resumed.player()), Some(to));
        resumed.travel_native_horizontal(SouthWest)?;
        assert_eq!(resumed.active_zone(), "bn/start");
        assert_eq!(
            resumed.map.absolute_position(resumed.player()),
            Some(origin)
        );
    }
    Ok(())
}

/// Use a car at the east edge. The legacy import path cannot enter an
/// undrawn area, while a new scenario draws it before testing every mount.
#[test]
fn scenario_driving_generates_the_next_area_on_demand() -> Result<()> {
    let (mut initial, maps) = shelter(42)?;
    initial.enable_vehicles(
        initial.map.catalog().vehicle_catalog()?,
        Calendar::default(),
    )?;
    let drive = VehicleAction::Drive {
        steer: 0,
        throttle: 1,
    };
    let mut w = initial;
    let id = w.spawn_vehicle("car", Point { x: 117, y: 4 }, East, 50)?;
    w.player = Point { x: 117, y: 6 };
    w.vehicle_action(id, VehicleAction::Board)?;
    w.vehicle_action(id, VehicleAction::Start)?;
    let before = w.elapsed_moves();
    assert!(w.drive_native_vehicle(drive).is_err());
    assert_eq!(w.elapsed_moves(), before);
    assert_eq!(w.visited_zones().count(), 1);
    let report = w.drive_scenario_vehicle(maps, drive)?;
    assert_eq!(report.edge, Some(East));
    assert_eq!(w.visited_zones().count(), 2);
    assert_ne!(w.active_zone(), "bn/start");
    assert_eq!(w.boarded_vehicle().context("driver left behind")?.id, id);
    Ok(())
}
