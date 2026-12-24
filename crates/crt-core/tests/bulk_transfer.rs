//! Moving several items between the bag, squares and cargo holds, with BN's
//! three prices: 100 moves for a pickup, item_handling_cost for a drop and
//! pickup::cost_to_move_item between two places.
use crt_core::{
    vehicles::VehicleCatalog, Calendar, Catalog, Direction::East, Distance, ItemInstance, MapSpec,
    Point, Survivor, TransferPlace as Place, TransferStays, TransferWhat as What, Wave, World,
};
use serde_json::{json, Value};

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

const HERE: Point = Point { x: 10, y: 10 };

fn things() -> Catalog {
    let item = |id: &str, weight: &str, volume: &str| json!({"type":"GENERIC","id":id,"name":id,"weight":weight,"volume":volume});
    Catalog::from_json(
        &json!([
            {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".","flags":["FLAT","TRANSPARENT"]},
            {"type":"furniture","id":"small","name":"small","symbol":"s","move_cost_mod":0,"max_volume":"5 L","flags":["TRANSPARENT"]},
            {"type":"furniture","id":"tiny","name":"tiny","symbol":"t","move_cost_mod":0,"max_volume":"100 ml","flags":["TRANSPARENT"]},
            item("brick", "969 g", "500 ml"),
            item("2x4", "2200 g", "4400 ml"),
            item("log", "30 kg", "50 L"),
            item("anvil", "54 kg", "4 L"),
            {"type":"GENERIC","id":"e_handcuffs","name":"cuffs","weight":"2 kg","volume":"250 ml","bashing":2},
            item("bucket", "725 g", "5 L"),
            {"type":"GENERIC","id":"laser","name":"laser","weight":"1 g","volume":"1 ml","flags":["NO_DROP"]},
            {"type":"AMMO","id":"nail","name":"nail","weight":"4 g","volume":"250 ml","count":100,"stack_size":100,"ammo_type":"nail"},
            {"type":"ARMOR","id":"jacket_leather","name":"sack","weight":"600 g","volume":"2 L","storage":"20 L","material_thickness":3},
            {"type":"ammunition_type","id":"nail","name":"nail","default":"nail"},
            {"type":"BATTERY","id":"pack","name":"pack","volume":"1 L","weight":"5 kg","max_capacity":500},
            {"type":"base_weather","id":"default","spring_temp":10,"summer_temp":10,"autumn_temp":10,"winter_temp":10,
             "base_wind":"0 km/h","base_wind_season_variation":100,"temperature_noise_amplitude":0,"temperature_daily_amplitude":0,"weather_types":["clear"]},
            {"type":"weather_type","id":"clear","precip":"none"}
        ])
        .to_string(),
    )
    .unwrap()
}

fn cars() -> VehicleCatalog {
    VehicleCatalog::from_json(
        &json!([
            {"type":"vehicle_part","id":"frame","item":"brick","location":"structure","symbol":"+",
                "durability":100,"flags":["MOUNTABLE","INITIAL_PART"]},
            {"type":"vehicle_part","id":"trunk","item":"brick","symbol":"#","durability":50,
                "size":"162500 ml","flags":["CARGO"]},
            {"type":"vehicle","id":"cart","name":"cart","parts":[{"x":0,"y":0,"parts":["frame","trunk"]}]}
        ])
        .to_string(),
    )
    .unwrap()
}

/// A survivor of strength 8 (45 kg) at (10, 10) with an unlimited bag, two
/// carts east and underfoot when `holds`, and no weight of pockets.
fn world<'a>(data: &'a Catalog, wave: Option<Wave>, holds: &[Point]) -> World<'a> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":vec![".".repeat(20); 20],"fill_ter":"t_floor"}))
            .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), HERE).unwrap();
    w.distance = Distance::Circular;
    w.seed_combat(42);
    w.set_survivor(Survivor::new(data)).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    if !holds.is_empty() {
        let time = Calendar::new(0, 12, 14).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_environment(time, 42).unwrap();
        w.enable_food_temperature().unwrap();
        w.enable_vehicles(&cars(), time).unwrap();
        w.enable_vehicle_refrigeration().unwrap();
        for &at in holds {
            w.spawn_vehicle("cart", at, East, 0).unwrap();
        }
    }
    w
}

fn open(data: &Catalog) -> World<'_> {
    world(data, Some(Wave::CURRENT), &[])
}

fn put(w: &mut World<'_>, at: Point, id: &str, n: u32) -> Vec<u64> {
    (0..n)
        .map(|_| w.place_single_by_id(at, id).unwrap())
        .collect()
}

fn give(w: &mut World<'_>, id: &str) -> u64 {
    let kind = w.map().catalog().item_kind(id).unwrap();
    w.give_starting_item(kind).unwrap()
}

fn move_all(w: &mut World<'_>, from: Place, to: Place) -> (u32, u32, Option<TransferStays>, u64) {
    let before = w.elapsed_moves();
    let report = w.transfer(from, What::Everything, to).unwrap();
    (
        report.moved,
        report.left,
        report.reason,
        w.elapsed_moves() - before,
    )
}

fn at(w: &World<'_>, p: Point) -> Vec<ItemInstance> {
    w.instances().filter(|it| it.position == Some(p)).collect()
}

fn held(w: &World<'_>, vehicle: u32) -> Vec<u64> {
    w.cargo_holds(vehicle)
        .into_iter()
        .flat_map(|h| h.items)
        .collect()
}

fn hold(vehicle: u32) -> Place {
    Place::Hold { vehicle, part: 1 }
}

/// Out of the bag each item costs BN's item_handling_cost, back into it 100
/// moves each. Ids stay the same both ways.
#[test]
fn out_of_the_bag_and_back_costs_as_in_bn() {
    let data = things();
    let mut w = open(&data);
    let ids: Vec<u64> = ["brick", "brick", "brick", "2x4"]
        .iter()
        .map(|id| give(&mut w, id))
        .collect();
    let down = move_all(&mut w, Place::Bag, Place::Ground(HERE));
    assert_eq!(down, (4, 0, None, 3 * 125 + 300));
    assert_eq!(at(&w, HERE).iter().map(|it| it.id).collect::<Vec<_>>(), ids);
    let up = move_all(&mut w, Place::Ground(HERE), Place::Bag);
    assert_eq!(up, (4, 0, None, 400));
    assert!(at(&w, HERE).is_empty());
}

/// Between squares the price is min(400, 50 + 20 when armed + 1 per 100 g over
/// the limit) times the circular distance.
#[test]
fn between_squares_the_distance_multiplies_the_price() {
    let data = things();
    for (from, to, id, armed, moves) in [
        (p(9, 10), p(11, 10), "brick", false, 100),
        (p(9, 10), p(11, 10), "brick", true, 140),
        (p(9, 9), p(11, 11), "brick", false, 150),
        (p(9, 9), p(11, 11), "brick", true, 210),
        (p(9, 10), p(11, 10), "anvil", false, 280),
    ] {
        let mut w = open(&data);
        if armed {
            let weapon = give(&mut w, "e_handcuffs");
            let done = w.apply(crt_core::Action::ToggleInstance(weapon));
            assert_eq!(w.weapon_instance(), Some(weapon), "{done:?}");
        }
        put(&mut w, from, id, 1);
        let spent = move_all(&mut w, Place::Ground(from), Place::Ground(to));
        assert_eq!(spent.3, moves, "{id} {armed} {from:?} {to:?}");
    }
}

/// Handcuffs in hand make a drop four times as slow, up to 400.
#[test]
fn handcuffs_make_a_drop_slow() {
    let data = things();
    let mut w = open(&data);
    let cuffs = give(&mut w, "e_handcuffs");
    give(&mut w, "brick");
    w.apply(crt_core::Action::ToggleInstance(cuffs));
    let spent = move_all(&mut w, Place::Bag, Place::Ground(HERE));
    assert_eq!(spent, (1, 0, None, 400));
}

/// Items go between holds and squares with their ids, and the lists of the
/// vehicles follow them.
#[test]
fn items_keep_their_ids_between_holds_and_squares() {
    let data = things();
    let mut w = world(&data, Some(Wave::CURRENT), &[p(11, 10), p(10, 11)]);
    assert_eq!(
        w.transfer_places()
            .iter()
            .filter(|p| matches!(p, Place::Hold { .. }))
            .count(),
        2
    );
    let brick = put(&mut w, p(9, 10), "brick", 1)[0];
    let ground = Place::Ground(p(9, 10));
    assert_eq!(move_all(&mut w, ground, hold(1)).3, 100);
    assert_eq!(held(&w, 1), [brick]);
    assert_eq!(move_all(&mut w, hold(1), hold(2)).3, 50);
    assert!(held(&w, 1).is_empty());
    assert_eq!(held(&w, 2), [brick]);
    assert_eq!(move_all(&mut w, hold(2), Place::Ground(p(11, 10))).3, 50);
    assert_eq!(at(&w, p(11, 10))[0].id, brick);
    move_all(&mut w, Place::Ground(p(11, 10)), hold(2));
    assert_eq!(move_all(&mut w, hold(2), Place::Bag).3, 100);
    assert!(w.instance(brick).unwrap().position.is_none());
    assert!(w.weapon().is_none(), "a transfer only stows");
    w.snapshot().unwrap();
}

/// Part of a pack of charges moves from a hold; the rest keeps the old id and
/// the totals keep the sum.
#[test]
fn part_of_a_pack_leaves_a_hold() {
    let data = things();
    for to in [Place::Bag, Place::Ground(p(9, 10)), hold(2)] {
        let mut w = world(&data, Some(Wave::CURRENT), &[p(11, 10), p(10, 11)]);
        let nails = put(&mut w, p(9, 10), "nail", 1)[0];
        assert_eq!(w.item_units(nails), 100);
        move_all(&mut w, Place::Ground(p(9, 10)), hold(1));
        let report = w
            .transfer(
                hold(1),
                What::Items {
                    ids: &[nails],
                    amount: Some(30),
                },
                to,
            )
            .unwrap();
        assert_eq!((report.moved, report.left), (30, 0));
        assert_eq!(held(&w, 1), [nails]);
        assert_eq!(w.item_units(nails), 70);
        let part = w.place_items(to);
        assert_eq!(part.len(), 1);
        assert_eq!(w.item_units(part[0]), 30);
    }
}

/// A square holds 5 L. The highest id goes first: one long board fits, two
/// stay and the brick still fits. What stays is counted and nothing is lost.
#[test]
fn what_has_no_room_stays_and_is_counted() {
    let data = things();
    let mut rows = vec![".".repeat(20); 20];
    rows[10].replace_range(11..12, "s");
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":rows,"fill_ter":"t_floor","furniture":{"s":"small"}}))
            .unwrap();
    let mut w = World::new(spec.build(&data).unwrap(), HERE).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    for id in ["brick", "2x4", "2x4", "2x4"] {
        give(&mut w, id);
    }
    move_all(&mut w, Place::Bag, Place::Ground(HERE));
    let result = move_all(&mut w, Place::Ground(HERE), Place::Ground(p(11, 10)));
    assert_eq!(result, (2, 2, Some(TransferStays::NoRoom), 100));
    assert_eq!(at(&w, p(11, 10)).len(), 2);
    assert_eq!(at(&w, HERE).len(), 2);
}

/// Only 40 of 100 nails fit in 100 ml: 100 moves to drop them and 5 for their
/// volume of 100 ml. The rest keeps the old id.
#[test]
fn a_pack_is_divided_to_fit() {
    let data = things();
    let mut rows = vec![".".repeat(20); 20];
    rows[10].replace_range(11..12, "t");
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":rows,"fill_ter":"t_floor","furniture":{"t":"tiny"}}))
            .unwrap();
    let mut w = World::new(spec.build(&data).unwrap(), HERE).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    let nails = give(&mut w, "nail");
    let result = move_all(&mut w, Place::Bag, Place::Ground(p(11, 10)));
    assert_eq!(result, (40, 60, Some(TransferStays::NoRoom), 105));
    assert_eq!(w.item_units(nails), 60);
    assert_eq!(w.item_units(at(&w, p(11, 10))[0].id), 40);
}

/// A trunk of 162.5 L takes three logs of 50 L.
#[test]
fn a_hold_takes_what_its_size_allows() {
    let data = things();
    let mut w = world(&data, Some(Wave::CURRENT), &[p(11, 10)]);
    for _ in 0..4 {
        give(&mut w, "log");
    }
    move_all(&mut w, Place::Bag, Place::Ground(HERE));
    let result = move_all(&mut w, Place::Ground(HERE), hold(1));
    assert_eq!(result, (3, 1, Some(TransferStays::NoRoom), 3 * 50));
}

/// BN lets the screen load four times the carrying capacity (180 kg): three
/// anvils of 54 kg fit and the fourth is too heavy.
#[test]
fn the_bag_takes_four_times_the_capacity() {
    let data = things();
    let mut w = open(&data);
    let sack = give(&mut w, "jacket_leather");
    let done = w.apply(crt_core::Action::ToggleInstance(sack));
    assert_eq!(w.worn_armor_ids().next(), Some(sack), "{done:?}");
    put(&mut w, p(11, 10), "anvil", 4);
    w.set_manual_pickup(true);
    let result = w
        .transfer(Place::Ground(p(11, 10)), What::Everything, Place::Bag)
        .unwrap();
    assert_eq!((result.moved, result.left), (3, 1));
    assert_eq!(result.reason, Some(TransferStays::TooHeavy));
    assert!(w.weapon().is_none());
}

/// Nothing moves into a bag without room: no time passes and nothing is worn.
#[test]
fn a_full_bag_moves_nothing_and_takes_no_time() {
    let data = things();
    let mut w = open(&data);
    put(&mut w, p(11, 10), "brick", 2);
    w.set_manual_pickup(true);
    let result = move_all(&mut w, Place::Ground(p(11, 10)), Place::Bag);
    assert_eq!(result, (0, 2, Some(TransferStays::NoRoom), 0));
}

/// An item that can never be put there stays: a NO_DROP item for the bag.
#[test]
fn fixed_items_stay() {
    let data = things();
    let mut w = world(&data, Some(Wave::CURRENT), &[p(11, 10)]);
    let laser = put(&mut w, p(9, 10), "laser", 1)[0];
    let result = move_all(&mut w, Place::Ground(p(9, 10)), Place::Bag);
    assert_eq!(result, (0, 1, Some(TransferStays::Fixed), 0));
    assert_eq!(at(&w, p(9, 10))[0].id, laser);
}

/// A save in the middle of a session restores the moved and divided items.
#[test]
fn moved_items_survive_a_save() {
    let data = things();
    let start = || world(&data, Some(Wave::CURRENT), &[p(11, 10)]);
    let mut w = start();
    give(&mut w, "brick");
    let nails = give(&mut w, "nail");
    w.transfer(
        Place::Bag,
        What::Items {
            ids: &[nails],
            amount: Some(10),
        },
        hold(1),
    )
    .unwrap();
    let saved: Value = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let mut copy = start();
    give(&mut copy, "brick");
    give(&mut copy, "nail");
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(
        serde_json::to_value(copy.snapshot().unwrap()).unwrap(),
        saved
    );
    assert_eq!(held(&copy, 1), held(&w, 1));
}

/// Campaigns of an earlier release and worlds without a wave have no
/// transfer, list no places and change nothing when asked.
#[test]
fn an_earlier_game_has_no_transfer() {
    let data = things();
    for wave in [None, Some(Wave::of_release("0.208.0").unwrap())] {
        let mut w = world(&data, wave, &[]);
        give(&mut w, "brick");
        w.place_single_by_id(p(11, 10), "brick").unwrap();
        w.set_manual_pickup(true);
        assert!(w.transfer_places().is_empty());
        let before = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        assert!(w
            .transfer(Place::Bag, What::Everything, Place::Ground(HERE))
            .is_err());
        assert!(w
            .transfer(
                Place::Ground(p(11, 10)),
                What::Everything,
                Place::Ground(HERE)
            )
            .is_err());
        assert_eq!(serde_json::to_value(w.snapshot().unwrap()).unwrap(), before);
    }
}

/// A hold takes a unit only where it has room for one.
#[test]
fn a_hold_without_room_does_not_fit() {
    let data = things();
    let mut w = world(&data, Some(Wave::CURRENT), &[p(11, 10), p(10, 11)]);
    let brick = give(&mut w, "brick");
    for _ in 0..4 {
        give(&mut w, "log");
    }
    move_all(&mut w, Place::Bag, Place::Ground(HERE));
    // Three logs of 50 L and one brick fit into 162.5 L, a fourth log not.
    move_all(&mut w, Place::Ground(HERE), hold(1));
    let log = w.place_items(Place::Ground(HERE))[0];
    assert!(!w.transfer_fits(&[log], hold(1)));
    assert!(w.transfer_fits(&[log], hold(2)));
    assert!(w.place_items(hold(1)).contains(&brick));
}

/// Rounds that merge on the ground may exceed one pack, as in BN. A save of a
/// game without shooting must load again. Check: move two full packs of nails
/// to one square, then save and restore.
#[test]
fn two_full_packs_that_merge_survive_a_save() {
    let data = things();
    let mut w = open(&data);
    let (west, east) = (p(9, 10), p(11, 10));
    put(&mut w, west, "nail", 2);
    move_all(&mut w, Place::Ground(west), Place::Ground(east));
    let merged = at(&w, east);
    assert_eq!(merged.len(), 1);
    assert_eq!(w.item_units(merged[0].id), 200);
    let snapshot = w.snapshot().unwrap();
    let mut copy = open(&data);
    copy.restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert_eq!(copy.item_units(merged[0].id), 200);
}

/// A game from before this rule answers no question about it either. Check:
/// ask for the items of a square and of the bag, and whether a haul can start.
#[test]
fn an_earlier_game_offers_nothing() {
    let data = things();
    let mut w = world(&data, Some(Wave::of_release("0.208.0").unwrap()), &[]);
    put(&mut w, p(9, 10), "brick", 1);
    give(&mut w, "brick");
    assert!(w.transfer_places().is_empty());
    assert!(w.place_items(Place::Ground(p(9, 10))).is_empty());
    assert!(w.place_groups(Place::Bag).is_empty());
    assert!(w.haul_check().is_err());
}
