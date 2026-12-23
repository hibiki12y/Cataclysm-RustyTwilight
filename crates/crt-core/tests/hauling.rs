//! Hauling: the loose items underfoot come along with every step, down stairs
//! and over map edges, at the price of BN's pickup::cost_to_move_item.
use crt_core::{
    Action, Calendar, Catalog, Direction::East, HaulBlock, ItemInstance, MapSpec, Outcome, Point,
    Posture, Survivor, TransferPlace as Place, TransferWhat as What, Wave, World,
};
use serde_json::{json, Value};

const HERE: Point = Point { x: 3, y: 3 };
const NEXT: Point = Point { x: 4, y: 3 };
const THIRD: Point = Point { x: 5, y: 3 };

fn things() -> Catalog {
    let item = |id: &str, weight: &str, volume: &str| json!({"type":"GENERIC","id":id,"name":id,"weight":weight,"volume":volume,"bashing":2});
    Catalog::from_json(
        &json!([
            {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".","flags":["FLAT","TRANSPARENT"]},
            {"type":"terrain","id":"deep","copy-from":"t_floor","flags":["TRANSPARENT","DEEP_WATER"]},
            {"type":"terrain","id":"bare","copy-from":"t_floor","flags":["TRANSPARENT","NOITEM"]},
            {"type":"furniture","id":"small","name":"small","symbol":"s","move_cost_mod":0,"max_volume":"1 L","flags":["TRANSPARENT"]},
            item("brick", "969 g", "500 ml"),
            item("anvil", "54 kg", "4 L"),
            item("cudgel_", "1 kg", "1 L"),
            {"type":"COMESTIBLE","id":"pear","comestible_type":"FOOD","calories":90,"weight":"100 g","volume":"100 ml","spoils_in":"1 hour"},
            {"type":"material","id":"flesh","rotting":true,"chip_resist":1},
            {"type":"base_weather","id":"default","spring_temp":10,"summer_temp":10,"autumn_temp":10,"winter_temp":10,
             "base_wind":"0 km/h","base_wind_season_variation":100,"temperature_noise_amplitude":0,"temperature_daily_amplitude":0,"weather_types":["clear"]},
            {"type":"weather_type","id":"clear","precip":"none"}
        ])
        .to_string(),
    )
    .unwrap()
}

/// A floor of 8 by 8 with the given terrain or furniture on the third square
/// of the row of the survivor.
fn floor<'a>(data: &'a Catalog, at_next: char, start: Point) -> World<'a> {
    let mut rows = vec![".".repeat(8); 8];
    rows[3].replace_range(4..5, &at_next.to_string());
    let spec: MapSpec = serde_json::from_value(json!({"rows":rows,"fill_ter":"t_floor",
        "terrain":{"d":"deep","b":"bare"},"furniture":{"s":"small"}}))
    .unwrap();
    World::new(spec.build(data).unwrap(), start).unwrap()
}

fn survivor<'a>(data: &'a Catalog, at_next: char, wave: Option<Wave>) -> World<'a> {
    let mut w = floor(data, at_next, HERE);
    w.seed_combat(42);
    w.set_survivor(Survivor::new(data)).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w
}

/// A survivor with `items` on the ground underfoot.
fn over<'a>(data: &'a Catalog, at_next: char, items: &[&str]) -> World<'a> {
    let mut w = survivor(data, at_next, Some(Wave::CURRENT));
    pile(&mut w, items);
    w
}

fn pile(w: &mut World<'_>, items: &[&str]) {
    for id in items {
        let kind = w.map().catalog().item_kind(id).unwrap();
        w.give_starting_item(kind).unwrap();
    }
    if !items.is_empty() {
        w.transfer(Place::Bag, What::Everything, Place::Ground(HERE))
            .unwrap();
    }
}

fn at(w: &World<'_>, p: Point) -> Vec<ItemInstance> {
    w.instances().filter(|it| it.position == Some(p)).collect()
}

fn step(w: &mut World<'_>) -> u64 {
    let before = w.elapsed_moves();
    assert_eq!(w.apply(Action::Step(East)), Outcome::Moved);
    w.elapsed_moves() - before
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// Three bricks follow a step and cost 50 moves each above the step itself,
/// 70 each with a weapon in hand. An anvil of 54 kg over a limit of 45 kg
/// costs 140.
#[test]
fn a_step_takes_the_pile_along_at_bn_prices() {
    let data = things();
    for (items, armed, extra) in [
        (vec!["brick"; 3], false, 150),
        (vec!["brick"; 3], true, 210),
        (vec!["anvil"], false, 140),
    ] {
        let mut w = survivor(&data, '.', Some(Wave::CURRENT));
        let weapon = armed.then(|| {
            let kind = data.item_kind("cudgel_").unwrap();
            w.give_starting_item(kind).unwrap()
        });
        for id in &items {
            let kind = data.item_kind(id).unwrap();
            w.give_starting_item(kind).unwrap();
        }
        w.transfer(Place::Bag, What::Everything, Place::Ground(HERE))
            .unwrap_or_else(|_| unreachable!());
        if let Some(weapon) = weapon {
            // The cudgel went down with the rest: pick it up and wield it.
            assert_eq!(
                w.apply(Action::Pickup(weapon)),
                Outcome::PickedUp(w.instance(weapon).unwrap().kind)
            );
            w.apply(Action::ToggleInstance(weapon));
            assert_eq!(w.weapon_instance(), Some(weapon));
        }
        let mut twin = w.clone();
        assert!(w.toggle_haul().unwrap());
        let plain = step(&mut twin);
        assert_eq!(step(&mut w), plain + extra, "{items:?} {armed}");
        assert_eq!(at(&w, NEXT).len(), items.len());
        assert!(at(&w, HERE).is_empty());
        assert_eq!(w.haul_report().unwrap().moved as usize, items.len());
        assert!(w.hauling());
    }
}

/// An item that already lies ahead joins from the next step on, and the
/// automatic pickup leaves it alone.
#[test]
fn what_lies_ahead_comes_from_the_third_square_on() {
    let data = things();
    let mut w = over(&data, '.', &["brick"]);
    let ahead = w.place_single_by_id(NEXT, "brick").unwrap();
    w.toggle_haul().unwrap();
    step(&mut w);
    assert_eq!(at(&w, NEXT).len(), 2);
    assert!(w.instance(ahead).unwrap().position.is_some());
    step(&mut w);
    assert_eq!(at(&w, THIRD).len(), 2);
}

/// A full square spills to a neighbour, and the price is the same.
#[test]
fn a_full_square_spills_and_keeps_every_item() {
    let data = things();
    let mut w = over(&data, 's', &["brick"; 3]);
    let mut twin = w.clone();
    w.toggle_haul().unwrap();
    let plain = step(&mut twin);
    assert_eq!(step(&mut w), plain + 150);
    assert_eq!(at(&w, NEXT).len(), 2);
    let report = *w.haul_report().unwrap();
    assert_eq!((report.moved, report.spilled, report.lost), (2, 1, 0));
    assert_eq!(w.instances().count(), 3);
}

/// Deep water and a square that takes no items end the haul before the step,
/// and the items stay where they were.
#[test]
fn a_square_that_takes_no_items_ends_the_haul() {
    let data = things();
    for ahead in ['d', 'b'] {
        let mut w = over(&data, ahead, &["brick"]);
        w.toggle_haul().unwrap();
        w.apply(Action::Step(East));
        assert!(!w.hauling(), "{ahead}");
        assert!(w.haul_report().unwrap().stopped);
        assert_eq!(at(&w, HERE).len(), 1);
        assert!(save(&w)["features"].get("haul").is_none(), "{ahead}");
    }
}

/// BN's refusals in BN's order, and what a haul survives: it starts while
/// running or prone, but switching either on stops it.
#[test]
fn running_and_lying_down_stop_a_haul() {
    let data = things();
    let mut w = over(&data, '.', &[]);
    assert_eq!(w.haul_check(), Err(HaulBlock::Nothing));
    assert!(w.toggle_haul().is_err());
    let mut w = over(&data, '.', &["brick"]);
    w.apply(Action::ToggleRun);
    assert!(w.toggle_haul().unwrap(), "starts while running");
    w.apply(Action::ToggleRun);
    assert!(w.hauling(), "walking again keeps it");
    w.apply(Action::ToggleRun);
    assert!(!w.hauling());
    assert!(w.haul_report().unwrap().stopped);

    let mut w = survivor(&data, '.', Some(Wave::CURRENT));
    w.enable_mobility(0).unwrap();
    pile(&mut w, &["brick"]);
    assert!(w.toggle_haul().unwrap());
    w.set_posture(Posture::Crouching).unwrap();
    assert!(w.hauling());
    w.set_posture(Posture::Prone).unwrap();
    assert!(!w.hauling());
    assert!(w.toggle_haul().unwrap(), "starts while prone");
    assert!(!w.toggle_haul().unwrap(), "and switches off");
}

/// When the last step left nothing to take, hauling ends.
#[test]
fn an_emptied_pile_ends_the_haul() {
    let data = things();
    let mut w = over(&data, '.', &["brick"]);
    w.toggle_haul().unwrap();
    let id = at(&w, HERE)[0].id;
    w.apply(Action::Pickup(id));
    step(&mut w);
    assert!(!w.hauling());
}

/// A save in the middle of a haul restores it, and the next step of both
/// copies ends in the same game.
#[test]
fn a_haul_survives_a_save() {
    let data = things();
    let start = || survivor(&data, '.', Some(Wave::CURRENT));
    let mut w = start();
    pile(&mut w, &["brick"; 2]);
    w.toggle_haul().unwrap();
    step(&mut w);
    let snapshot = w.snapshot().unwrap();
    let mut copy = start();
    for _ in 0..2 {
        copy.give_starting_item(data.item_kind("brick").unwrap())
            .unwrap();
    }
    copy.restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert_eq!(save(&copy), save(&w));
    assert!(copy.hauling());
    assert_eq!(step(&mut copy), step(&mut w));
    assert_eq!(save(&copy), save(&w));

    let mut broken = save(&w);
    broken["features"]["haul"]["at"] = json!({"x":50,"y":50});
    let broken = serde_json::from_value(broken).unwrap();
    assert!(start()
        .restore_snapshot(&broken, |_| unreachable!())
        .is_err());
}

/// A change of map brings the items along once the landing is paid: 50 moves
/// for each brick on top of the crossing. Food keeps the rot of the time on
/// the floor that it left, although its pile is divided.
#[test]
fn a_change_of_map_takes_the_pile_along() {
    let data = things();
    let time = Calendar::new(0, 12, 14).unwrap();
    let start = || {
        let mut w = floor(&data, '.', HERE);
        w.seed_combat(42);
        w.set_survivor(Survivor::new(&data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_environment(time, 42).unwrap();
        w.enable_food_temperature().unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        // One placement, so the three pears are one batch with one rot clock.
        w.set_manual_pickup(true);
        w.place_item_by_id(NEXT, "pear", 3).unwrap();
        w
    };
    let mut w = start();
    step(&mut w);
    w.toggle_haul().unwrap();
    let mut twin = w.clone();
    twin.toggle_haul().unwrap();
    for game in [&mut w, &mut twin] {
        let other = floor(&data, '.', THIRD);
        game.enter_zone_at("cellar", Some(other), THIRD).unwrap();
        game.advance_travel(6000).unwrap();
    }
    assert_eq!(w.elapsed_moves(), twin.elapsed_moves() + 150);
    let pears = at(&w, THIRD);
    assert_eq!(pears.len(), 3);
    let ages: Vec<_> = pears
        .iter()
        .map(|it| w.food(it.id).map(|food| food.age_seconds))
        .collect();
    // At 10 degrees BN rot runs at 1880 of 3600 an hour, so the minute of the
    // crossing adds about 31 s of age and not 60 s.
    assert!(ages.iter().all(|&age| age == ages[0]), "{ages:?}");
    assert!(ages[0].is_some_and(|age| age < 45), "{ages:?}");
    assert!(w.hauling());
    assert_eq!(w.haul_report().unwrap().moved, 3);
    let mut copy = start();
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| Ok(floor(&data, '.', THIRD)))
        .unwrap();
    assert_eq!(save(&copy), save(&w));
    assert!(copy.hauling());
}

/// An earlier campaign has no hauling, and a step leaves the pile behind.
#[test]
fn an_earlier_game_leaves_the_pile() {
    let data = things();
    for wave in [None, Some(Wave::of_release("0.208.0").unwrap())] {
        let mut w = survivor(&data, '.', wave);
        w.set_manual_pickup(true);
        let brick = data.item_kind("brick").unwrap();
        let id = w.give_starting_item(brick).unwrap();
        // A pile underfoot, so that only the rules of the game refuse it.
        w.apply(Action::Drop {
            id,
            count: 1,
            position: HERE,
        });
        assert_eq!(at(&w, HERE).len(), 1);
        assert!(w.toggle_haul().is_err());
        step(&mut w);
        assert_eq!(at(&w, HERE).len(), 1);
        assert!(save(&w)["features"].get("haul").is_none());
    }
}

/// Make the item `id` one that a spell of the BN save gave `turns` of 100
/// moves each.
fn conjure(w: &mut World<'_>, id: u64, turns: u64) {
    w.update_item_state(id, |s| s.conjured = Some(turns as u32))
        .unwrap();
}

/// A conjured item whose time ends while the brick before it is paid for is
/// gone, costs nothing and takes no other item's place, on a step and on a
/// parked floor. The item with the lowest id is taken last.
#[test]
fn an_item_that_ends_during_the_haul_is_skipped() {
    let data = things();
    let mut w = over(&data, '.', &["brick"; 4]);
    let gone = at(&w, HERE)[0].id;
    let mut twin = w.clone();
    let plain = step(&mut twin);
    let turns = (w.elapsed_moves() + plain) / 100 + 1;
    conjure(&mut w, gone, turns);
    w.toggle_haul().unwrap();
    assert_eq!(step(&mut w), plain + 150);
    assert!(w.instance(gone).is_none());
    assert_eq!(at(&w, NEXT).len(), 3);
    assert_eq!(w.haul_report().unwrap().moved, 3);

    let mut w = over(&data, '.', &["brick"; 4]);
    let gone = at(&w, HERE)[0].id;
    let turns = (w.elapsed_moves() + 6000) / 100 + 1;
    conjure(&mut w, gone, turns);
    w.toggle_haul().unwrap();
    let cellar = floor(&data, '.', THIRD);
    w.enter_zone_at("cellar", Some(cellar), THIRD).unwrap();
    let before = w.elapsed_moves();
    w.advance_travel(6000).unwrap();
    assert_eq!(w.elapsed_moves() - before, 6150);
    assert!(w.instance(gone).is_none());
    assert_eq!(at(&w, THIRD).len(), 3);
    assert_eq!(w.instances().count(), 3);
    w.snapshot().unwrap();
}

/// BN stops a haul before a step over a map edge into deep water or onto a
/// square without items. The pile stays, and the player is told.
#[test]
fn a_map_edge_into_water_ends_the_haul() {
    let data = things();
    for ahead in ['d', 'b'] {
        let mut w = over(&data, '.', &["brick"]);
        w.toggle_haul().unwrap();
        let other = floor(&data, ahead, THIRD);
        w.enter_zone_at("east", Some(other), NEXT).unwrap();
        w.advance_travel(100).unwrap();
        assert!(!w.hauling(), "{ahead}");
        assert!(w.haul_report().unwrap().stopped, "{ahead}");
        assert_eq!(w.instances().count(), 0, "{ahead}");
        assert!(save(&w)["features"].get("haul").is_none(), "{ahead}");
        w.enter_zone_at("valley", None, HERE).unwrap();
        assert_eq!(at(&w, HERE).len(), 1, "{ahead}");
    }
}

/// A crossing that is paid as plain time brings the pile along as well.
#[test]
fn a_crossing_paid_as_time_takes_the_pile_along() {
    let data = things();
    let mut w = over(&data, '.', &["brick"]);
    w.toggle_haul().unwrap();
    let other = floor(&data, '.', THIRD);
    w.enter_zone_at("east", Some(other), THIRD).unwrap();
    w.advance_time(100).unwrap();
    assert_eq!(at(&w, THIRD).len(), 1);
    assert!(w.hauling());
}

/// A save between the change of map and the payment of the landing keeps the
/// trail of the pile. Check: restore it, pay in both games and compare.
#[test]
fn an_unpaid_crossing_survives_a_save() {
    let data = things();
    let start = || {
        let mut w = survivor(&data, '.', Some(Wave::CURRENT));
        w.set_manual_pickup(true);
        w
    };
    let mut w = start();
    pile(&mut w, &["brick"; 2]);
    w.toggle_haul().unwrap();
    let other = floor(&data, '.', THIRD);
    w.enter_zone_at("cellar", Some(other), THIRD).unwrap();
    let snapshot = w.snapshot().unwrap();
    let mut copy = start();
    for _ in 0..2 {
        copy.give_starting_item(data.item_kind("brick").unwrap())
            .unwrap();
    }
    copy.restore_snapshot(&snapshot, |_| Ok(floor(&data, '.', THIRD)))
        .unwrap();
    assert_eq!(save(&copy), save(&w));
    for game in [&mut w, &mut copy] {
        game.advance_travel(100).unwrap();
        assert_eq!(at(game, THIRD).len(), 2);
    }
    assert_eq!(save(&copy), save(&w));
}
