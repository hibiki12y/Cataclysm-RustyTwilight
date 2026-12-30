//! Building on a vehicle: a deck begins with a frame and ends with it.
use super::*;
use crate::{
    crafting::RecipeCatalog,
    vehicles::{VehicleReport, VehicleWork},
};
use std::collections::BTreeMap;

const BESIDE: Point = Point { x: 5, y: 6 };

/// The survivor beside a parked vehicle, with frames and parts in hand.
fn shop(model: &str) -> (World<'static>, u32) {
    let mut w = yard(Wave::CURRENT);
    let id = w.spawn_vehicle(model, HOME, Direction::East, 0).unwrap();
    for _ in 0..4 {
        for item in ["frame", "light"] {
            w.place_single_by_id(BESIDE, item).unwrap();
        }
    }
    w.player = BESIDE;
    w.refresh_vehicle_sight();
    (w, id)
}

fn work(w: &mut World<'static>, id: u32, work: VehicleWork) -> anyhow::Result<VehicleReport> {
    w.vehicle_work(id, work, &RecipeCatalog::default(), &BTreeMap::new())
}

fn install(part: &str, offset: [i16; 2]) -> VehicleWork {
    VehicleWork::Install {
        part: part.into(),
        offset,
    }
}

fn raise(part: &str, offset: [i16; 2]) -> VehicleWork {
    VehicleWork::Raise {
        part: part.into(),
        offset,
    }
}

fn part_at(w: &World<'_>, id: u32, part: &str, offset: [i16; 2]) -> usize {
    let v = w.vehicle(id).unwrap();
    let found = v
        .parts
        .iter()
        .position(|p| p.part == part && p.offset == offset);
    found.unwrap()
}

/// What: a frame on top of a flat vehicle begins a deck, and taking the last
/// frame off ends it. Why: BN builds in six directions. How: build, extend
/// sideways over open air, take all off again, and reload after each step.
#[test]
fn a_deck_begins_and_ends_with_its_frames() {
    let (mut w, id) = shop("flat");
    assert!(work(&mut w, id, raise("aisle", [0, 0])).is_err());
    assert!(work(&mut w, id, raise("frame", [1, 0])).is_err(), "loose");
    work(&mut w, id, raise("frame", [0, 0])).unwrap();
    let up = w.decks(id).nth(1).unwrap().id;
    assert_eq!(w.vehicle(up).unwrap().zone, upstairs());
    let mut w = reload(&w);
    work(&mut w, up, install("frame", [1, 0])).unwrap();
    work(&mut w, up, install("aisle", [1, 0])).unwrap();
    let mut w = reload(&w);
    assert!(w.deck_floor_at(&upstairs(), Point { x: 6, y: 5 }));

    // The frame over the vehicle holds the other one.
    let inner = part_at(&w, up, "frame", [0, 0]);
    assert!(work(&mut w, up, VehicleWork::Remove(inner)).is_err());
    for (part, offset) in [("aisle", [1, 0]), ("frame", [1, 0]), ("frame", [0, 0])] {
        let index = part_at(&w, up, part, offset);
        work(&mut w, up, VehicleWork::Remove(index)).unwrap();
    }
    let w = reload(&w);
    assert_eq!(w.decks(id).count(), 1);
    assert!(!w.vehicle(id).unwrap().has_decks());
    assert!(w.vehicle(up).unwrap().folded_item.is_some());
}

/// What: the mount rules between decks. Why: BN keeps wheels on the lowest
/// deck and never puts a frame over a roof or a roof under a frame. How: ask
/// for each forbidden part and for one that is allowed.
#[test]
fn a_part_goes_only_where_the_decks_allow_it() {
    let (mut w, id) = shop("bus");
    let up = w.decks(id).nth(1).unwrap().id;
    let refused = |w: &mut World<'static>, deck, job, why| {
        let said = work(w, deck, job).unwrap_err().to_string();
        assert!(said.contains(why), "{said}");
    };
    refused(&mut w, up, install("wheel", [0, 0]), "lowest level");
    refused(&mut w, id, install("roof", [0, 0]), "deck above");
    // Two decks up is out of reach from the ground.
    refused(&mut w, id, raise("frame", [0, 0]), "park and leave");
    walk_to_stairs(&mut w);
    w.climb_vehicle(Vertical::Up, None, None).unwrap();
    for _ in 0..2 {
        w.place_single_by_id(HOME, "frame").unwrap();
    }
    refused(&mut w, up, raise("frame", [0, 0]), "roof of the deck below");
    let top = part_at(&w, up, "roof", [0, 0]);
    work(&mut w, up, VehicleWork::Remove(top)).unwrap();
    work(&mut w, up, raise("frame", [0, 0])).unwrap();
    assert_eq!(w.decks(id).count(), 3);
    reload(&w);
}

/// What: things on a deck fall when its floor is taken away, and nobody who
/// stands there loses the frame. Why: a vehicle floor is a floor. How: put an
/// item and then a friend upstairs and take the parts under them.
#[test]
fn a_floor_is_not_taken_from_under_anybody() {
    let (mut w, id) = parked(Wave::CURRENT);
    let up = w.decks(id).nth(1).unwrap().id;
    walk_to_stairs(&mut w);
    w.climb_vehicle(Vertical::Up, None, None).unwrap();
    for part in ["trunk", "roof"] {
        let index = part_at(&w, up, part, [0, 0]);
        work(&mut w, up, VehicleWork::Remove(index)).unwrap();
    }
    let lies = w.place_single_by_id(HOME, "light").unwrap();
    let index = part_at(&w, up, "aisle", [0, 0]);
    work(&mut w, up, VehicleWork::Remove(index)).unwrap();
    assert!(w.items_at(HOME).is_empty());
    w.climb_vehicle(Vertical::Down, None, None).unwrap();
    assert!(w.instance(lies).unwrap().position == Some(HOME));
}

/// What: a vehicle with decks neither folds nor goes on a rack. Why: BN says
/// so in its description. How: ask for a bus whose parts all fold.
#[test]
fn a_vehicle_with_decks_does_not_fold() {
    let (mut w, id) = shop("tent");
    let refused = w.fold_vehicle(id).unwrap_err().to_string();
    assert!(refused.contains("several decks"), "{refused}");
}

/// What: building or removing frames must keep all decks connected in 3D,
/// across 2-deck vertical links, upper-deck bridges, and 3-deck stacks, and
/// `start_vehicle_work` handles `VehicleWork::Raise`. Why: removing the sole
/// vertical or bridge support would leave a floating deck or split the chassis.
/// How: build 2-deck and 3-deck frames, try each disconnecting removal and
/// detached install/raise, then dismantle cleanly from the top deck down.
#[test]
fn disconnected_decks_are_refused_when_building() {
    let (mut w, id) = shop("flat");
    let frame = data().item_kind("frame").unwrap();
    w.insert_items(frame, 16, Some(BESIDE)).unwrap();
    // Raise deck 1 through the interruptible `start_vehicle_work` path too.
    w.start_vehicle_work(
        id,
        raise("frame", [0, 0]),
        &RecipeCatalog::default(),
        &BTreeMap::new(),
    )
    .unwrap();
    let d1 = w.decks(id).nth(1).unwrap().id;
    // Detached frame on deck 1 (no horizontal or vertical neighbor) is refused.
    assert!(work(&mut w, d1, install("frame", [2, 0])).is_err());

    // Extend deck 0 to [1,0] and [2,0], and deck 1 to [1,0] and [2,0].
    w.player = Point { x: 6, y: 6 };
    w.insert_items(frame, 12, Some(Point { x: 6, y: 6 }))
        .unwrap();
    work(&mut w, id, install("frame", [1, 0])).unwrap();
    work(&mut w, id, install("frame", [2, 0])).unwrap();
    work(&mut w, d1, install("frame", [1, 0])).unwrap();
    work(&mut w, d1, install("frame", [2, 0])).unwrap();
    let mut w = reload(&w);

    // Removing [1,0] on deck 0 is allowed because deck 1 bridges [0,0]-[1,0]-[2,0].
    let mid0 = part_at(&w, id, "frame", [1, 0]);
    work(&mut w, id, VehicleWork::Remove(mid0)).unwrap();
    let mut w = reload(&w);

    // Now removing [1,0] on deck 1 would split [0,0] from [2,0] -> refused!
    let mid1 = part_at(&w, d1, "frame", [1, 0]);
    let err = work(&mut w, d1, VehicleWork::Remove(mid1))
        .unwrap_err()
        .to_string();
    assert!(err.contains("disconnect"), "{err}");

    // Removing [2,0] on deck 1 while [2,0] on deck 0 has no other link -> refused!
    let far1 = part_at(&w, d1, "frame", [2, 0]);
    let err = work(&mut w, d1, VehicleWork::Remove(far1))
        .unwrap_err()
        .to_string();
    assert!(err.contains("disconnect"), "{err}");

    // Remove [2,0] on deck 0 first, then [2,0] and [1,0] on deck 1 -> all valid.
    let far0 = part_at(&w, id, "frame", [2, 0]);
    work(&mut w, id, VehicleWork::Remove(far0)).unwrap();
    for offset in [[2, 0], [1, 0]] {
        let idx = part_at(&w, d1, "frame", offset);
        work(&mut w, d1, VehicleWork::Remove(idx)).unwrap();
    }
    work(&mut w, id, install("frame", [1, 0])).unwrap();
    work(&mut w, d1, install("frame", [1, 0])).unwrap();
    reload(&w);

    // 3-deck stack on a bus: removing the sole deck-1 support under deck 2 is refused.
    let (mut b, bid) = shop("bus");
    let b1 = b.decks(bid).nth(1).unwrap().id;
    walk_to_stairs(&mut b);
    b.climb_vehicle(Vertical::Up, None, None).unwrap();
    b.insert_items(frame, 4, Some(HOME)).unwrap();
    let roof0 = part_at(&b, b1, "roof", [0, 0]);
    work(&mut b, b1, VehicleWork::Remove(roof0)).unwrap();
    // Raising deck 2 at an offset without a frame on deck 1 is refused.
    assert!(work(&mut b, b1, raise("frame", [2, 0])).is_err());
    work(&mut b, b1, raise("frame", [0, 0])).unwrap();
    let b2 = b.decks(bid).nth(2).unwrap().id;
    let mut b = reload(&b);

    // Clear non-structural parts on [0,0] of deck 1 so only its frame supports deck 2.
    for part in ["trunk", "aisle"] {
        let idx = part_at(&b, b1, part, [0, 0]);
        work(&mut b, b1, VehicleWork::Remove(idx)).unwrap();
    }
    // Removing [0,0]'s frame on deck 1 would strand deck 2 at [0,0] -> refused!
    let support = part_at(&b, b1, "frame", [0, 0]);
    let err = work(&mut b, b1, VehicleWork::Remove(support))
        .unwrap_err()
        .to_string();
    assert!(err.contains("disconnect"), "{err}");

    // Removing deck 2's last frame ends deck 2 cleanly while keeping deck 1 intact.
    let top_frame = part_at(&b, b2, "frame", [0, 0]);
    work(&mut b, b2, VehicleWork::Remove(top_frame)).unwrap();
    let b = reload(&b);
    assert_eq!(b.decks(bid).count(), 2);
    assert!(b.vehicle(b2).unwrap().folded_item.is_some());
}
