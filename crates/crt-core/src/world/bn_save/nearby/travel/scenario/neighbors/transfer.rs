//! Advanced inventory on a real shelter map and its saved neighbors.
use super::*;
use crate::{Direction, NearbyPlace, TransferPlace as Place, TransferWhat as What};

fn edge(dir: Direction, place: Place) -> NearbyPlace {
    NearbyPlace {
        edge: Some(dir),
        place,
    }
}

fn selected(ids: &[u64]) -> What<'_> {
    What::Items { ids, amount: None }
}

/// Drop onto an empty neighboring square, then take a few charges back.
/// A favorite, both physical packs and the reserved return square survive
/// reloading the game and walking onto the far square.
#[test]
fn scenario_transfer_preserves_charges_and_favorites_across_reload() -> Result<()> {
    let (mut initial, maps) = daylight()?;
    initial.set_manual_pickup(false);
    let nail = initial.map.catalog().item_kind("nail").context("nails")?;
    let id = initial.give_starting_item(nail)?;
    let units = initial.item_units(id);
    assert!(units > 2);
    let mut w = initial.clone();
    w.apply(Action::Wait);
    w.player = EDGE;
    w.draw_native_neighbor(maps, East)?;
    let (zone, at) = w.scenario_neighbor(East).context("east")?;
    let reserved = w.zones.parked[&zone].player;
    let bag = Place::Bag.into();
    let floor = edge(East, Place::Ground(at));
    let before = w.elapsed_moves();
    let (view, p) = w.neighbor_transfer_view(East).context("an empty square")?;
    assert_eq!(p, at);
    assert!(view.place_items(floor.place).is_empty());
    assert!(w.neighbor_transfer_view(West).is_none());
    assert_eq!(w.elapsed_moves(), before);
    let dropped = w.transfer_nearby(bag, selected(&[id]), floor)?;
    assert_eq!((dropped.moved, dropped.left), (units, 0));
    assert!(w.elapsed_moves() > before);
    assert!(w.instance(id).is_none());
    let before = w.elapsed_moves();
    assert!(w.set_nearby_favorite(floor, &[id, u64::MAX], true).is_err());
    assert!(!w.neighbor_transfer_view(East).unwrap().0.item_favorite(id));
    w.set_nearby_favorite(floor, &[id], true)?;
    assert_eq!(w.elapsed_moves(), before);
    let cost = w.elapsed_cost(100);
    let moved = w.transfer_nearby(
        floor,
        What::Items {
            ids: &[id],
            amount: Some(2),
        },
        bag,
    )?;
    assert_eq!((moved.moved, moved.left), (2, 0));
    assert_eq!(w.elapsed_moves() - before, u64::from(cost));
    let portion = w
        .instances()
        .find(|it| it.kind == nail && it.position.is_none())
        .context("carried pack")?
        .id;
    assert_ne!(portion, id);
    let saved = w.snapshot()?;
    let mut resumed = initial;
    resumed.redraw_native_areas(&saved, maps)?;
    resumed.restore_snapshot(&saved, |_| unreachable!())?;
    for game in [&mut w, &mut resumed] {
        assert_eq!(game.player(), EDGE);
        assert_eq!(game.active_zone(), "bn/start");
        assert_eq!(game.zones.parked[&zone].player, reserved);
        assert_eq!(game.item_units(portion), 2);
        let (far, _) = game.neighbor_transfer_view(East).unwrap();
        assert_eq!(far.item_units(id), units - 2);
        assert!(far.item_favorite(id));
        game.travel_native_horizontal(East)?;
        assert_eq!(game.player(), at);
        assert_eq!(
            game.instance(id).context("original pack")?.position,
            Some(at)
        );
        assert_eq!(game.item_units(id) + game.item_units(portion), units);
    }
    Ok(())
}

/// A move through a seam costs one step. Reject another square of the same
/// neighboring view, a forged remote bag, and an older campaign.
#[test]
fn scenario_transfer_checks_the_exact_square_and_real_distance() -> Result<()> {
    let (mut w, maps) = daylight()?;
    let id = w.place_single_by_id(EDGE, "rag")?;
    w.apply(Action::Wait);
    w.player = EDGE;
    w.draw_native_neighbor(maps, East)?;
    let (_, at) = w.scenario_neighbor(East).context("east")?;
    let here = Place::Ground(EDGE).into();
    let there = edge(East, Place::Ground(at));
    let before = w.elapsed_moves();
    for wrong in [
        edge(East, Place::Ground(at.neighbor(East).unwrap())),
        edge(East, Place::Bag),
        edge(NorthEast, Place::Ground(at)),
        edge(West, Place::Ground(at)),
        here,
    ] {
        assert!(w.transfer_nearby(here, selected(&[id]), wrong).is_err());
    }
    assert!(w.transfer_nearby(there, selected(&[id]), here).is_err());
    let mut old = w.clone();
    old.wave = Wave::of_release("0.209.0");
    assert!(old.neighbor_transfer_view(East).is_none());
    assert!(old.transfer_nearby(here, selected(&[id]), there).is_err());
    assert_eq!(w.elapsed_moves(), before);
    for (source, target) in [(here, there), (there, here)] {
        let before = w.elapsed_moves();
        let cost = w.elapsed_cost(50);
        let report = w.transfer_nearby(source, selected(&[id]), target)?;
        assert_eq!((report.moved, report.left), (1, 0));
        assert_eq!(w.elapsed_moves() - before, u64::from(cost));
        assert_eq!(w.player(), EDGE);
        assert_eq!(w.active_zone(), "bn/start");
    }
    assert_eq!(w.instance(id).context("returned rag")?.position, Some(EDGE));
    Ok(())
}

/// Move a physical item to and from a cart on the other map. A part of a
/// moving cart or a cart on a different square must never accept that item.
#[test]
fn scenario_transfer_reaches_only_stationary_cargo_on_the_exact_square() -> Result<()> {
    let (mut w, maps) = daylight()?;
    let calendar = Calendar::new(15, 12, 30).unwrap();
    w.enable_needs()?;
    w.enable_environment(calendar, 42)?;
    w.enable_food_temperature()?;
    w.enable_vehicles(w.map.catalog().vehicle_catalog()?, calendar)?;
    w.enable_vehicle_refrigeration()?;
    // A cart on the original map must not have its cargo temperatures
    // evaluated in the temporary view of the far side.
    w.spawn_vehicle("shopping_cart", Point { x: 117, y: 4 }, East, 0)?;
    let id = w.place_single_by_id(EDGE, "rag")?;
    w.apply(Action::Wait);
    w.player = EDGE;
    w.draw_native_neighbor(maps, East)?;
    let (zone, at) = w.scenario_neighbor(East).context("east")?;
    let vehicle = w
        .with_parked_area(&zone, |floor| {
            floor.player = at.neighbor(East).unwrap();
            floor.refresh_vehicle_sight();
            floor.spawn_vehicle("shopping_cart", at, East, 0)
        })
        .context("drawn floor")??;
    w.refresh_vehicle_sight();
    let part = w.cargo_holds(vehicle).first().context("cart basket")?.part;
    let hold = edge(East, Place::Hold { vehicle, part });
    let ground = Place::Ground(EDGE).into();
    let bag = Place::Bag.into();
    let before = w.elapsed_moves();
    assert!(w
        .check_transfer_nearby(ground, edge(NorthEast, hold.place))
        .is_err());
    w.set_vehicle_speed(vehicle, 1);
    assert!(w.transfer_nearby(ground, selected(&[id]), hold).is_err());
    w.set_vehicle_speed(vehicle, 0);
    assert_eq!(w.elapsed_moves(), before);
    for (source, target) in [(ground, hold), (hold, bag), (bag, hold), (hold, ground)] {
        let report = w.transfer_nearby(source, selected(&[id]), target)?;
        assert_eq!((report.moved, report.left), (1, 0));
        let stored = target == hold;
        assert_eq!(w.cargo_item(id).is_some(), stored);
        assert_eq!(w.vehicle(vehicle).unwrap().cargo.contains(&id), stored);
        assert_eq!(w.player(), EDGE);
    }
    assert_eq!(w.instance(id).context("returned rag")?.position, Some(EDGE));
    Ok(())
}

/// A closed safe hides its contents even when viewed from a neighboring
/// floor. Neither moving items nor changing favorites may bypass the seal.
#[test]
fn scenario_transfer_respects_sealed_storage_on_the_far_map() -> Result<()> {
    let (mut w, maps) = daylight()?;
    w.enable_settlement(Calendar::default())?;
    let id = w.place_single_by_id(EDGE, "rag")?;
    w.apply(Action::Wait);
    w.player = EDGE;
    w.draw_native_neighbor(maps, East)?;
    let (zone, at) = w.scenario_neighbor(East).context("east")?;
    let here = Place::Ground(EDGE).into();
    let there = edge(East, Place::Ground(at));
    assert_eq!(w.transfer_nearby(here, selected(&[id]), there)?.moved, 1);
    let before = w.elapsed_moves();
    let mut safe = w.zone_map(&zone).unwrap().at(at).unwrap();
    safe.furniture = Some(w.map.catalog().furniture("f_safe_c").context("safe")?);
    w.edit_floor(&zone, at, safe)?;
    assert!(w.check_transfer_nearby(here, there).is_err());
    assert!(w.transfer_nearby(there, selected(&[id]), here).is_err());
    assert!(w.set_nearby_favorite(there, &[id], true).is_err());
    let (far, _) = w.neighbor_transfer_view(East).unwrap();
    assert!(far.place_items(there.place).is_empty());
    assert!(!far.item_favorite(id));
    assert_eq!(far.instance(id).context("sealed item")?.position, Some(at));
    assert_eq!(w.elapsed_moves(), before);
    Ok(())
}

/// A visible attacker interrupts an all-squares batch even when the first
/// source had only one item. The next square must not be processed.
#[test]
fn scenario_transfer_reports_an_interruption_after_the_last_item() -> Result<()> {
    let (mut w, maps) = daylight()?;
    w.enable_injuries()?;
    w.enable_combat()?;
    w.enable_lifecycle(42)?;
    w.set_manual_pickup(false);
    let id = w.place_single_by_id(EDGE, "rag")?;
    w.apply(Action::Wait);
    w.player = EDGE;
    w.draw_native_neighbor(maps, East)?;
    let (_, at) = w.scenario_neighbor(East).context("east")?;
    let floor = edge(East, Place::Ground(at));
    let here = Place::Ground(EDGE).into();
    assert_eq!(w.transfer_nearby(here, selected(&[id]), floor)?.moved, 1);
    w.observe();
    let nearby = Direction::ALL
        .into_iter()
        .filter_map(|dir| EDGE.neighbor(dir))
        .find(|&p| w.map.standing_cost(p).is_some() && w.can_see(p))
        .context("visible square for the attacker")?;
    w.spawn_tutorial_zombie(nearby)?;
    let report = w.transfer_nearby(floor, selected(&[id]), Place::Bag.into())?;
    assert_eq!((report.moved, report.left), (1, 0));
    assert_eq!(report.reason, Some(crate::TransferStays::Interrupted));
    assert_eq!(w.instance(id).context("carried rag")?.position, None);
    Ok(())
}
