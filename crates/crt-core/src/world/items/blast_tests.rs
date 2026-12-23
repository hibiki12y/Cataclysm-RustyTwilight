//! What a blast leaves of the things inside an item.
use super::*;
use crate::{catalog::checkout::data, Cell, Map, Wave, WorldSnapshot};

const AT: Point = Point { x: 2, y: 1 };

fn start() -> World<'static> {
    let data = data();
    let floor = Cell {
        terrain: data.terrain("t_floor").unwrap(),
        furniture: None,
    };
    let map = Map::from_cells(data, 5, 3, vec![floor; 15]);
    let mut w = World::new(map, Point { x: 0, y: 1 }).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(crate::Survivor::new(data)).unwrap();
    w.enable_needs().unwrap();
    w
}

fn spilled(w: &World<'_>, kind: Item) -> Vec<i128> {
    w.items
        .batches
        .values()
        .filter(|b| b.kind == kind)
        .map(|b| b.born_at)
        .collect()
}

/// A consumable gun mod counts its damage in thousandths already. A worn
/// suppressor must not be scaled a second time, or every blast would destroy
/// it, so it stays under a weak blast as a new one does.
#[test]
fn a_worn_suppressor_outlasts_a_weak_blast() {
    let mut w = start();
    let id = w.place_single_by_id(AT, "filter_suppressor").unwrap();
    w.items.isolate(id).damage = 3188;
    assert_eq!(w.blast_wear(id), (3188, 4000));
    let mut queue = Default::default();
    let mut rng = crate::random::Random(1);
    for _ in 0..50 {
        w.blast_items(AT, 23, 0, &mut rng, &mut queue);
    }
    assert!(w.instance(id).is_some());
}

/// A bottle that breaks leaves its liquid on the square. BN moves the same
/// liquid out, so milk that was old stays old, also after a save.
#[test]
fn spilled_milk_keeps_its_age() {
    let mut w = start();
    let bottle = w.place_single_by_id(AT, "bottle_glass").unwrap();
    let milk = w.map.catalog().item_kind("milk").unwrap();
    w.elapsed_moves = 2_000;
    w.fill_empty_vessel(bottle, milk, 2).unwrap();
    w.elapsed_moves = 700_000;
    w.drop_blast_contents(bottle, AT, true);
    w.dismiss_item(bottle);
    assert_eq!(spilled(&w, milk), [2_000]);
    let saved = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    let mut copy = start();
    let saved: WorldSnapshot = serde_json::from_slice(&saved).unwrap();
    copy.restore_snapshot(&saved, |_| panic!("one map"))
        .unwrap();
    assert_eq!(spilled(&copy, milk), [2_000]);
}

/// A factory seal stops the clock of a drink. When a blast breaks the sealed
/// vessel, the drink goes on from the age that it had, not from the start of
/// the campaign.
#[test]
fn a_drink_from_a_broken_seal_is_as_fresh_as_it_was() {
    let mut w = start();
    w.items.native_inventory = true;
    let jar = w.place_single_by_id(AT, "jar_glass_sealed").unwrap();
    let milk = w.map.catalog().item_kind("milk").unwrap();
    w.place_factory_drink(jar, milk, 1, false).unwrap();
    // The drink was some time old when it was sealed.
    w.items.isolate(jar).born_at = -5_000;
    w.elapsed_moves = 700_000;
    w.drop_blast_contents(jar, AT, true);
    assert_eq!(spilled(&w, milk), [695_000]);
}

/// A sack on the square with a hammer and a bag that holds a rock.
fn sack(w: &mut World<'static>) -> u64 {
    let ids = ["bag_canvas", "bag_plastic", "hammer", "rock"]
        .map(|id| w.place_single_by_id(AT, id).unwrap());
    let [outer, inner, hammer, rock] = ids;
    w.nest(rock, inner);
    w.nest(inner, outer);
    w.nest(hammer, outer);
    outer
}

fn on_square(w: &World<'_>) -> Vec<String> {
    let ids = w.blast_item_ids(AT).into_iter();
    let mut names: Vec<_> = ids
        .map(|id| w.item_id(w.instance(id).unwrap().kind).to_owned())
        .collect();
    names.sort_unstable();
    names
}

/// The solids in a sack stay when a blast or a fire takes the sack: BN moves
/// its direct contents to the square. The inner sack keeps what it holds, and
/// a save keeps that too.
#[test]
fn solids_outlast_the_sack_around_them() {
    for burnt in [false, true] {
        let mut w = start();
        let outer = sack(&mut w);
        if burnt {
            w.destroy_burnt_item(outer, AT);
        } else {
            w.drop_blast_contents(outer, AT, false);
            w.dismiss_item(outer);
        }
        assert_eq!(on_square(&w), ["bag_plastic", "hammer"]);
        let inner = w.blast_item_ids(AT)[0];
        assert_eq!(w.nested(inner).count(), 1);
        let saved = w.snapshot().unwrap();
        let mut copy = start();
        copy.restore_snapshot(&saved, |_| panic!("one map"))
            .unwrap();
        assert_eq!(on_square(&copy), on_square(&w));
    }
}
