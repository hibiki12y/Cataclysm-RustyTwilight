//! Physical identity, reach and carrying limits for single-charge transfers.

use crt_core::{
    Action::{Drop, Pickup, Pour, Step, ToggleInstance},
    Catalog, Direction, Item, LiquidStack, MapSpec, Outcome, Point, Survivor, World,
};
use serde_json::json;

const HERE: Point = Point { x: 1, y: 0 };
const EAST: Point = Point { x: 2, y: 0 };

fn catalog() -> Catalog {
    Catalog::from_json(&json!([
        {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2},
        {"type":"terrain","id":"sealed","copy-from":"floor","flags":"SEALED"},
        {"type":"ARMOR","id":"jacket_leather","weight":"100 g","volume":"2 L","storage":"1 L","material_thickness":1},
        {"type":"CONTAINER","id":"jar","weight":"100 g","volume":"500 ml","contains":"500 ml","seals":true,"watertight":true},
        {"type":"CONTAINER","id":"open","copy-from":"jar","seals":false},
        {"type":"CONTAINER","id":"leaky","copy-from":"jar","watertight":false},
        {"type":"CONTAINER","id":"tank","copy-from":"jar","contains":"2 L"},
        {"type":"GENERIC","id":"skin","copy-from":"jar","rigid":false,"weight":"10 g","volume":"50 ml","bashing":1},
        {"type":"CONTAINER","id":"tube","copy-from":"skin","contains":"250 ml"},
        {"type":"COMESTIBLE","id":"water","phase":"liquid","weight":"250 g","volume":"250 ml"},
        {"type":"COMESTIBLE","id":"water_clean","copy-from":"water"},
        {"type":"COMESTIBLE","id":"brandy","copy-from":"water","charges":7,"weight":"34 g"},
        {"type":"COMESTIBLE","id":"heavy","copy-from":"water","weight":"45 kg"}
    ]).to_string()).unwrap()
}

fn world(data: &Catalog) -> World<'_> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":["S..."], "fill_ter":"floor", "terrain":{"S":"sealed"}
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), HERE).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.set_manual_pickup(true);
    w
}

fn rejected(w: &mut World, from: u64, to: u64, reason: Outcome) {
    let state = |w: &World| {
        (
            w.contents(from),
            w.contents(to),
            w.load(),
            w.elapsed_moves(),
        )
    };
    let before = state(w);
    assert_eq!(w.pour_preview(from, to), reason);
    assert_eq!(w.apply(Pour { from, to }), reason);
    assert_eq!(state(w), before);
}

/// A split needs a new id. Moving the last charge keeps its id in an
/// empty vessel, while merging into another stack preserves the target id.
#[test]
fn liquid_ids_follow_splits_moves_and_merges() {
    let data = catalog();
    let mut w = world(&data);
    let water = data.item_kind("water_clean").unwrap();
    let jar = data.item_kind("jar").unwrap();
    w.place_item(EAST, jar, 3).unwrap();
    let original = w.place_liquid(2, water, 2).unwrap();
    assert_eq!(w.apply(Pour { from: 2, to: 1 }), Outcome::Poured(water));
    let split = w.contents(1).unwrap();
    assert!(split.id > original);
    assert_eq!((split.kind, split.charges), (water, 1));
    let last = LiquidStack {
        id: original,
        kind: water,
        charges: 1,
        poison: 0,
        marks: Default::default(),
    };
    assert_eq!(w.contents(2), Some(last));
    assert_eq!(w.apply(Pour { from: 2, to: 3 }), Outcome::Poured(water));
    assert_eq!(w.contents(2), None);
    assert_eq!(w.contents(3), Some(last));
    assert_eq!(w.apply(Pour { from: 3, to: 1 }), Outcome::Poured(water));
    assert_eq!(w.contents(3), None);
    assert_eq!(
        w.contents(1),
        Some(LiquidStack {
            charges: 2,
            ..split
        })
    );
    assert_eq!(w.items_at(EAST), [(jar, 3)]);
    assert_eq!(w.instances().count(), 3);
    assert!(w.instance(original).is_none() && w.instance(split.id).is_none());
    assert_eq!(w.place_liquid(3, water, 1).unwrap(), split.id + 1);
    assert_eq!(w.elapsed_moves(), 300);
}

/// Reject invalid initial contents and blocked transfers without consuming
/// an id, moving water or charging action time. Dirty water cannot top up clean.
#[test]
fn pouring_requires_a_compatible_vessel_with_room() {
    let data = catalog();
    let mut w = world(&data);
    let clean = data.item_kind("water_clean").unwrap();
    let dirty = data.item_kind("water").unwrap();
    w.place_item_by_id(EAST, "jar", 4).unwrap();
    for id in ["open", "leaky", "jacket_leather"] {
        w.place_item_by_id(EAST, id, 1).unwrap();
    }
    for (id, kind, n) in [
        (1, clean, 0),
        (1, clean, 3),
        (1, Item::Jacket, 1),
        (0, dirty, 1),
        (5, dirty, 1),
        (6, dirty, 1),
        (7, dirty, 1),
    ] {
        assert!(w.place_liquid(id, kind, n).is_err());
    }
    let child = w.place_liquid(1, clean, 1).unwrap();
    assert_eq!(child, 8);
    assert!(w.place_liquid(1, clean, 1).is_err());
    w.place_liquid(2, dirty, 1).unwrap();
    w.place_liquid(3, clean, 2).unwrap();
    for id in [2, 5, 6] {
        assert_eq!(w.remaining_charges(id, clean), 0);
        rejected(&mut w, 1, id, Outcome::IncompatibleLiquid);
    }
    rejected(&mut w, 1, 3, Outcome::ContainerFull);
    rejected(&mut w, 4, 1, Outcome::EmptyContainer);
    rejected(&mut w, 1, 7, Outcome::NotContainer);
    for id in [1, 0, child, u64::MAX] {
        rejected(&mut w, 1, id, Outcome::Blocked);
    }
    assert_eq!(w.apply(Pickup(7)), Outcome::PickedUp(Item::Jacket));
    assert!(matches!(w.apply(Pickup(4)), Outcome::PickedUp(_)));
    assert!(w.place_liquid(4, clean, 1).is_err());
}

/// Check both endpoints. A sealed neighbor and a vessel two squares
/// away have physical capacity but neither can supply or receive liquid.
#[test]
fn reach_is_checked_for_source_and_target() {
    let data = catalog();
    let mut w = world(&data);
    let water = data.item_kind("water").unwrap();
    for x in [2, 0, 3] {
        w.place_item_by_id(Point { x, y: 0 }, "jar", 1).unwrap();
    }
    for id in 1..=3 {
        w.place_liquid(id, water, 1).unwrap();
    }
    for id in [2, 3] {
        assert_eq!(w.remaining_charges(id, water), 1);
        rejected(&mut w, 1, id, Outcome::Blocked);
        rejected(&mut w, id, 1, Outcome::Blocked);
    }
    assert_eq!(w.apply(Step(Direction::East)), Outcome::Moved);
    assert_eq!(w.apply(Pour { from: 1, to: 3 }), Outcome::Poured(water));
}

/// Seven 34 g measures occupy exactly 250 ml together. Checking each
/// rounded unit separately would reject the last charge of a full tube.
#[test]
fn fractional_charges_round_once_per_vessel() {
    let data = catalog();
    let mut w = world(&data);
    let brandy = data.item_kind("brandy").unwrap();
    w.place_item_by_id(EAST, "jar", 1).unwrap();
    w.place_item_by_id(EAST, "tube", 1).unwrap();
    w.place_liquid(1, brandy, 8).unwrap();
    for (i, volume) in [36, 72, 108, 143, 179, 215, 250].into_iter().enumerate() {
        assert_eq!(w.remaining_charges(2, brandy), 7 - i as u16);
        assert_eq!(w.apply(Pour { from: 1, to: 2 }), Outcome::Poured(brandy));
        assert_eq!(
            w.dimensions(w.instance(2).unwrap()),
            (10_000 + 34_000 * (i as u64 + 1), 50 + volume)
        );
    }
    rejected(&mut w, 1, 2, Outcome::ContainerFull);
}

/// Several identical flexible vessels share a floor stack. Wielding
/// the filled copy instead of a spare changes storage but conserves mass.
#[test]
fn only_the_selected_vessel_is_excluded_from_storage() {
    let data = catalog();
    let mut w = world(&data);
    let skin = data.item_kind("skin").unwrap();
    let water = data.item_kind("water").unwrap();
    w.place_item(EAST, skin, 4).unwrap();
    w.place_item(EAST, Item::Jacket, 1).unwrap();
    w.place_liquid(3, water, 2).unwrap();
    w.set_manual_pickup(false);
    w.apply(Step(Direction::East));
    w.apply(ToggleInstance(5));
    w.set_manual_pickup(true);
    assert_eq!(w.count(skin), 4);
    assert_eq!(w.count(water), 0);
    for (id, volume) in [(3, 150), (2, 650)] {
        assert_eq!(w.apply(ToggleInstance(id)), Outcome::Wielded(skin));
        assert_eq!((w.load().weight_mg, w.load().volume_ml), (640_000, volume));
    }
    assert_eq!(w.drop_cost(3, 1), Ok(127));
    assert_eq!(
        w.apply(Drop {
            id: 3,
            count: 1,
            position: HERE
        }),
        Outcome::Dropped(skin)
    );
    assert_eq!((w.load().weight_mg, w.load().volume_ml), (130_000, 100));
    assert_eq!(w.apply(Pickup(3)), Outcome::PickedUp(skin));
    assert_eq!(w.contents(3).unwrap().charges, 2);
    assert_eq!(w.weapon_instance(), Some(2));
}

/// Two carried skins have only 150 ml to spare. BN checks room for
/// expansion before the source shrinks. Holding the target frees that space.
#[test]
fn stowed_target_needs_space_before_the_source_shrinks() {
    let data = catalog();
    let mut w = world(&data);
    let water = data.item_kind("water").unwrap();
    w.place_item(EAST, Item::Jacket, 1).unwrap();
    w.place_item_by_id(EAST, "skin", 2).unwrap();
    w.place_liquid(2, water, 2).unwrap();
    w.place_liquid(3, water, 1).unwrap();
    for id in 1..=3 {
        w.apply(Pickup(id));
    }
    assert_eq!(w.load().volume_ml, 850);
    rejected(&mut w, 2, 3, Outcome::NoStorage);
    w.apply(ToggleInstance(3));
    assert_eq!(w.apply(Pour { from: 2, to: 3 }), Outcome::Poured(water));
    assert_eq!((w.load().weight_mg, w.load().volume_ml), (870_000, 300));
}

/// Heavy test liquid stresses both weight limits with four transfers.
/// Only moving a charge onto the survivor increases the carried mass.
#[test]
fn pouring_from_the_ground_respects_safe_and_dangerous_weight_limits() {
    let data = catalog();
    let mut w = world(&data);
    let heavy = data.item_kind("heavy").unwrap();
    w.place_item(EAST, Item::Jacket, 1).unwrap();
    w.place_item_by_id(EAST, "tank", 2).unwrap();
    w.place_liquid(3, heavy, 4).unwrap();
    w.apply(Pickup(1));
    w.apply(Pickup(2));
    rejected(&mut w, 3, 2, Outcome::TooHeavy);
    w.set_dangerous_pickups(true);
    for (weight, cost) in [(45_200_000, 100), (90_200_000, 100), (135_200_000, 134)] {
        let before = w.elapsed_moves();
        assert_eq!(w.apply(Pour { from: 3, to: 2 }), Outcome::Poured(heavy));
        assert_eq!(w.elapsed_moves() - before, cost);
        assert_eq!(w.load().weight_mg, weight);
    }
    rejected(&mut w, 3, 2, Outcome::TooHeavy);
    w.set_dangerous_pickups(false);
    assert_eq!(w.apply(Pour { from: 2, to: 3 }), Outcome::Poured(heavy));
    assert_eq!(w.load().weight_mg, 90_200_000);
    // Picking up the filled tank must account for both charges as well.
    let tank = data.item_kind("tank").unwrap();
    let drop = Drop {
        id: 2,
        count: 1,
        position: EAST,
    };
    assert_eq!(w.apply(drop), Outcome::Dropped(tank));
    assert_eq!(w.apply(Pickup(2)), Outcome::TooHeavy);
    w.set_dangerous_pickups(true);
    assert_eq!(w.apply(Pickup(2)), Outcome::PickedUp(tank));
    assert_eq!(w.load().weight_mg, 90_200_000);
}
