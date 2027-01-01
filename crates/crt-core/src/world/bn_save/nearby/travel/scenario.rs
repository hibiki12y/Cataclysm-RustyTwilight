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
    shelter_with_outfits(seed, true)
}

fn shelter_with_outfits(seed: u64, packed: bool) -> Result<(World<'static>, &'static MapLibrary)> {
    shelter_in_wave(seed, packed, Wave::CURRENT)
}

fn shelter_in_wave(
    seed: u64,
    packed: bool,
    wave: Wave,
) -> Result<(World<'static>, &'static MapLibrary)> {
    let (data, maps) = checkout();
    let characters = data.character_catalog()?;
    let start = ScenarioStart {
        seed,
        location: characters.start_location("sloc_shelter").unwrap(),
        bordered: false,
        map_extra: None,
        survivor: Survivor::new(data),
        wave,
    };
    let (mut world, _) = if packed {
        World::new_scenario(data, maps, start)?
    } else {
        World::new_scenario_with_outfits(data, maps, start, false, false)?
    };
    world.clear_starting_monsters(world.player())?;
    Ok((world, maps))
}

fn spawn_mercenary(world: &mut World<'_>) -> Result<u32> {
    let at = world.player();
    crate::Direction::ALL
        .into_iter()
        .filter_map(|direction| at.neighbor(direction))
        .find_map(|position| world.spawn_npc("robofac_merc_1", position).ok())
        .context("mercenary position")
}

/// A new mercenary should wear the sheath with the knife inside it. Save
/// and restore the arrival and check both ids and the absence of loose copies.
#[test]
fn scenario_mercenary_keeps_the_knife_inside_the_worn_sheath() -> Result<()> {
    let (mut start, _) = shelter(42)?;
    let data = start.map.catalog();
    start.enable_community(data.community_catalog()?)?;
    let mut world = start.clone();
    let npc = spawn_mercenary(&mut world)?;
    let check = |game: &World<'_>| {
        let worn = game.npc(npc).unwrap().worn_ids();
        let kind = |id| game.cargo_item(id).unwrap().kind;
        assert!(worn
            .iter()
            .all(|&id| game.item_id(kind(id)) != "knife_combat"));
        let sheath = *worn
            .iter()
            .find(|&&id| game.item_id(kind(id)) == "bootsheath")
            .unwrap();
        let mut nested = game.nested(sheath);
        let knife = nested.next().unwrap();
        assert_eq!(game.item_id(knife.kind), "knife_combat");
        assert!(nested.next().is_none());
        assert!(game.instance(knife.id).is_none() && game.cargo_item(knife.id).is_none());
        (sheath, knife.id)
    };
    let before = check(&world);
    start.restore_snapshot(&world.snapshot()?, |_| unreachable!())?;
    assert_eq!(check(&start), before);
    Ok(())
}

/// Repeat an old mercenary's arrival before and after loading a web game.
/// The loose knife and every subsequent item must keep the same physical id.
#[test]
fn legacy_scenario_outfits_preserve_arrival_and_starting_ids() -> Result<()> {
    let (mut start, _) = shelter_with_outfits(42, false)?;
    let data = start.map.catalog();
    start.enable_community(data.community_catalog()?)?;
    let arrival = |w: &mut World<'_>| -> Result<_> {
        let npc = spawn_mercenary(w)?;
        let gear = w.npc(npc).unwrap().gear.clone().unwrap();
        let kind = |id| w.item_id(w.cargo_item(id).unwrap().kind);
        assert!(gear.worn.iter().any(|&id| kind(id) == "knife_combat"));
        assert!(!gear.ids().any(|id| kind(id) == "bootsheath"));
        let floor = crate::Direction::ALL
            .into_iter()
            .filter_map(|dir| w.player().neighbor(dir))
            .find(|&p| {
                w.map.standing_cost(p).is_some() && w.can_drop_at(p) && w.npc_at(p).is_none()
            })
            .context("free floor for the next item")?;
        let next = w.place_single_by_id(floor, "rock")?;
        Ok((gear, next))
    };
    let mut original = start.clone();
    let expected = arrival(&mut original)?;
    let mut resumed = start.clone();
    resumed.restore_snapshot(&start.snapshot()?, |_| unreachable!())?;
    assert_eq!(arrival(&mut resumed)?, expected);
    let after = original.snapshot()?;
    // An initial resident is validated against regenerated gear. An arrival
    // has no such reference and must instead match the legacy declaration.
    for mut fresh in [start, resumed] {
        fresh.restore_snapshot(&after, |_| unreachable!())?;
        assert_eq!(fresh.npc(1).unwrap().gear.as_ref(), Some(&expected.0));
        assert_eq!(fresh.last_item_id(), expected.1);
    }
    Ok(())
}

/// The old exception is limited to one original knife. Check both the
/// new rules and inconsistent old gear without duplicating any physical id.
#[test]
fn legacy_scenario_outfits_reject_loose_knives_with_other_provenance() -> Result<()> {
    let (mut start, _) = shelter_with_outfits(42, false)?;
    let data = start.map.catalog();
    start.enable_community(data.community_catalog()?)?;
    let mut old = start.clone();
    let npc = spawn_mercenary(&mut old)?;
    let knife = *old
        .npc(npc)
        .unwrap()
        .worn_ids()
        .iter()
        .find(|&&id| old.item_id(old.cargo_item(id).unwrap().kind) == "knife_combat")
        .context("legacy knife")?;
    let saved = old.snapshot()?;
    let reject = |mut world: World<'_>, snapshot: &crate::WorldSnapshot| {
        let error = world
            .restore_snapshot(snapshot, |_| unreachable!())
            .unwrap_err();
        assert!(
            format!("{error:#}").contains("non-armor worn by arriving companion"),
            "{error:#}"
        );
    };
    let (mut current, _) = shelter(42)?;
    current.enable_community(data.community_catalog()?)?;
    reject(current, &saved);

    let mut traded = serde_json::to_value(&saved)?;
    traded["community"]["npcs"][0]["features"]["kit"] = serde_json::json!({"got": [knife]});
    reject(start.clone(), &serde_json::from_value(traded)?);
    for item in ["bootsheath", "knife_combat"] {
        let mut extra = old.clone();
        let id = extra.insert_items(data.item_kind(item).unwrap(), 1, None)?;
        extra.shelve(id);
        extra.npc_mut(npc).gear.as_mut().unwrap().carried.push(id);
        reject(start.clone(), &extra.snapshot()?);
    }
    Ok(())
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

// Open ground at the east edge of seed 42. The northeast corner has an
// elm after the cargo ship was added to overmap generation.
const EAST_PARKING: Point = Point { x: LAST - 2, y: 60 };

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
    let id = w.spawn_vehicle("car", EAST_PARKING, East, 50)?;
    w.player = Point {
        y: EAST_PARKING.y + 2,
        ..EAST_PARKING
    };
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

/// Three refugees list their blade among their clothes, and Bright Nights
/// leaves out what nobody can wear. It was saved as worn, and such a save
/// did not open again. Meet every resident of the game, in a new world, in
/// one from before packed outfits and in one of release 0.210.0. Each world
/// must open again, and only the older ones may have a blade as clothing.
#[test]
fn a_world_opens_with_every_resident_it_can_meet() -> Result<()> {
    for (packed, wave) in [(true, 4), (false, 4), (true, 3), (false, 3u16)] {
        let (mut start, _) = shelter_in_wave(42, packed, Wave::try_from(wave)?)?;
        let community = start.map.catalog().community_catalog()?;
        start.enable_community(community)?;
        let at = crate::Direction::ALL
            .into_iter()
            .filter_map(|direction| start.player().neighbor(direction))
            .find(|&p| start.clone().spawn_npc("robofac_merc_1", p).is_ok())
            .context("free floor")?;
        let mut blades = 0;
        for template in community.templates().keys() {
            let mut world = start.clone();
            let Ok(id) = world.spawn_npc(template, at) else {
                continue;
            };
            let singh = template.ends_with("Singh");
            blades += world
                .npc(id)
                .unwrap()
                .worn_ids()
                .iter()
                .map(|&id| world.cargo_item(id).unwrap().kind)
                .filter(|&kind| {
                    let def = world.item_definition(kind).unwrap();
                    singh && !def.kind.contains("ARMOR")
                })
                .count();
            start
                .clone()
                .restore_snapshot(&world.snapshot()?, |_| unreachable!())
                .with_context(|| format!("{template} packed {packed} wave {wave}"))?;
        }
        assert_eq!(blades, if wave == 3 { 3 } else { 0 });
    }
    Ok(())
}
