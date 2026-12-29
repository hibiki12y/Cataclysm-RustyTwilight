//! Cash machines, vending machines, slot machines and gas stations (BN
//! `src/iexamine.cpp`), used as a client uses them: through the offers of the
//! work menu, on the stations and parks that map generation places.

use std::{path::Path, sync::OnceLock};

use crt_core::{
    work::{Answer, Offer, Target, WorkEnd},
    BnSave, Calendar, Catalog, Direction, MapLibrary, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::json;

fn data() -> &'static (Catalog, MapLibrary) {
    static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_with_maps(&root).unwrap()
    })
}

fn has(world: &World<'_>, at: Point, id: &str) -> bool {
    world.map().at(at).is_some_and(|cell| match cell.furniture {
        Some(furniture) => furniture.id == id,
        None => cell.terrain.id == id,
    })
}

fn squares(width: u16, height: u16) -> impl Iterator<Item = Point> {
    (0..height).flat_map(move |y| (0..width).map(move |x| Point { x, y }))
}

/// A survivor with a backpack and a cash card, as a BN save has them.
fn give_cash_card(world: &mut World<'static>, cents: u32) {
    let mut root = json!({
        "turn": 0,
        "player": {
            "name": "Tester",
            "str_max": 8, "dex_max": 8, "int_max": 8, "per_max": 8,
            "base_age": 25,
            "thirst": 0,
            "fatigue": 0,
            "stamina": 10_000,
            "stored_calories": 17_500,
            "worn": [{"typeid": "backpack"}],
            "inv": [{"typeid": "cash_card", "charges": cents}]
        }
    });
    for part in crt_core::BodyPart::MAIN {
        root["player"]["body"][part.id()] = json!({"hp_cur": 84, "hp_max": 84});
    }
    let save = BnSave::parse(&format!("# version 30\n{root}"), &data().0).unwrap();
    world.import_bn_save(&save).unwrap();
}

/// A generated map with the survivor beside the first `id` of it.
fn beside(mapgen: &str, id: &str, wave: Wave) -> (World<'static>, Point) {
    carrying(mapgen, id, wave, None)
}

/// As [`beside`], with this many cents on a carried card.
fn carrying(mapgen: &str, id: &str, wave: Wave, cents: Option<u32>) -> (World<'static>, Point) {
    let (catalog, maps) = data();
    for seed in 0..8 {
        let build = || maps.build_populated(catalog, mapgen, seed).unwrap();
        let map = build().map;
        let (width, height) = (map.width(), map.height());
        let at = squares(width, height).find(|&p| {
            map.at(p)
                .is_some_and(|cell| cell.furniture.map_or(cell.terrain.id == id, |f| f.id == id))
        });
        let Some(at) = at else { continue };
        let near = squares(width, height)
            .filter(|p| p.x.abs_diff(at.x) <= 1 && p.y.abs_diff(at.y) <= 1 && *p != at);
        for home in near {
            let Ok(mut world) = World::from_frontier(build(), seed, home) else {
                continue;
            };
            world.enable_wave(wave).unwrap();
            match cents {
                Some(cents) => give_cash_card(&mut world, cents),
                None => world.set_survivor(Survivor::new(catalog)).unwrap(),
            }
            assert!(has(&world, at, id));
            return (world, at);
        }
    }
    panic!("{mapgen} has no {id}");
}

fn offers(world: &World<'_>, job: &str, at: Point) -> Vec<Offer> {
    let all = world.nearby_offers().into_iter();
    all.filter(|o| o.job.id == job && o.order.target == Target::Square(at))
        .collect()
}

fn offer(world: &World<'_>, job: &str, at: Point, pick: &str) -> Offer {
    offers(world, job, at)
        .into_iter()
        .find(|o| o.order.pick == pick)
        .unwrap_or_else(|| panic!("no {job} {pick}"))
}

fn run(world: &mut World<'_>, job: &str, at: Point, pick: &str, amount: Option<u64>) {
    let mut order = offer(world, job, at, pick).order;
    if let Some(amount) = amount {
        order.answer = Answer::Amount(amount);
    }
    let report = world.start_work(job, order, 100_000).unwrap();
    assert_eq!(report.end, WorkEnd::Finished);
}

fn refused(world: &World<'_>, job: &str, at: Point, pick: &str) -> String {
    offer(world, job, at, pick).plan.unwrap_err().en
}

/// The units of this item on a square, or carried.
fn units(world: &World<'_>, name: &str, at: Option<Point>) -> u32 {
    let all = world.instances().filter(|it| it.position == at);
    all.filter(|it| world.item_id(it.kind) == name)
        .map(|it| u32::from(world.pack_charges(it.id).unwrap_or(it.count)))
        .sum()
}

fn reload(world: &World<'_>, fresh: World<'static>) -> World<'static> {
    let text = serde_json::to_string(&world.snapshot().unwrap()).unwrap();
    let mut copy = fresh;
    copy.restore_snapshot(&serde_json::from_str(&text).unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(
        serde_json::to_string(&copy.snapshot().unwrap()).unwrap(),
        text
    );
    copy
}

/// A cash card with this much on it, bought at an ATM.
fn card(world: &mut World<'_>, atm: Point, cents: u64) {
    world.set_bank_balance(1_000 + cents as i64).unwrap();
    run(world, "atm", atm, "purchase", None);
    run(world, "atm", atm, "withdraw_card", Some(cents));
}

/// What: the ATM of a generated market sells a card, moves cents and
/// $400 bundles both ways and keeps the account across a save. Why: BN
/// `atm_menu`. How: each line of the menu in turn.
#[test]
fn the_atm_of_a_generated_market_keeps_an_account() {
    let (mut world, atm) = beside("cs_market_small", "t_atm", Wave::CURRENT);
    assert!(refused(&world, "atm", atm, "purchase").contains("$10.00"));
    card(&mut world, atm, 5_000);
    assert_eq!(world.bank_balance(), 0);
    assert_eq!(world.cash_card_balance(), 5_000);
    run(&mut world, "atm", atm, "deposit_card", Some(3_000));
    assert_eq!(world.bank_balance(), 3_000);
    world.set_bank_balance(100_000).unwrap();
    run(&mut world, "atm", atm, "withdraw_cash", Some(2));
    assert_eq!(world.bank_balance(), 20_000);
    assert_eq!(units(&world, "money_bundle", None), 2);
    run(&mut world, "atm", atm, "deposit_cash", Some(1));
    assert_eq!(world.bank_balance(), 60_000);
    run(&mut world, "atm", atm, "purchase", None);
    run(&mut world, "atm", atm, "combine", None);
    assert_eq!(world.cash_card_balance(), 2_000);
    let copy = reload(&world, beside("cs_market_small", "t_atm", Wave::CURRENT).0);
    assert_eq!(copy.bank_balance(), 59_000);
}

/// What: the vending machine of a generated market offers the items that map
/// generation put in it, takes their BN price from a card and hands one over.
/// Why: BN `iexamine::vending`. How: the first row without money, then with a
/// charged card.
#[test]
fn a_generated_vending_machine_sells_its_stock() {
    let machine = |cents| carrying("cs_market_small", "f_vending_c", Wave::CURRENT, Some(cents));
    let (world, at) = machine(0);
    let stock = |w: &World<'_>| w.instances().filter(|it| it.position == Some(at)).count();
    assert!(stock(&world) > 0, "map generation left the machine empty");
    let first = offers(&world, "vending", at).remove(0);
    assert!(first
        .plan
        .unwrap_err()
        .en
        .contains("You need some money on a cash card"));

    let (mut world, _) = machine(100_000);
    let held = stock(&world);
    let row = offers(&world, "vending", at).remove(0);
    let label = row.label.unwrap().en;
    let id: u64 = row.order.pick.parse().unwrap();
    run(&mut world, "vending", at, &row.order.pick, None);
    assert_eq!(stock(&world), held - 1);
    assert!(world
        .instances()
        .any(|it| it.id == id && it.position.is_none()));
    let paid = 100_000 - world.cash_card_balance();
    let price = format!("${}.{:02} ", paid / 100, paid % 100);
    assert!(paid > 0 && label.starts_with(&price), "{label} {paid}");
    reload(&world, machine(100_000).0);
}

/// What: the console takes money for liters of the tank's gasoline, which
/// then lies in the pump; a carried can takes it there, and the rest goes
/// back for money. Why: BN `iexamine::pay_gas` and `gaspump`. No map that
/// generation supports has a station, so the data's terrain is laid by hand.
/// How: buy 3 liters, save, fill a jerrycan, refund.
#[test]
fn a_station_sells_the_fuel_of_its_tank() {
    let console = Point { x: 3, y: 1 };
    let pump = Point { x: 2, y: 2 };
    let tank = Point { x: 3, y: 2 };
    let fuel = |w: &World<'_>, at| units(w, "gasoline", Some(at));
    let make = || {
        let mut world = station(Wave::CURRENT);
        let can = data().0.item_kind("jerrycan").unwrap();
        let can = world.give_starting_item(can).unwrap();
        (world, can)
    };
    let (mut world, can) = make();
    let stock = fuel(&world, tank);
    assert!(stock >= 3_000, "{stock}");
    assert!(refused(&world, "pay_gas", console, "buy/1").contains("Not enough money"));
    assert!(refused(&world, "gas_pump", pump, "").contains("Out of order"));
    card(&mut world, Point { x: 1, y: 1 }, 10_000);
    assert_eq!(
        offer(&world, "pay_gas", console, "buy/1").ask,
        crt_core::work::Ask::Amount {
            most: u64::from(stock / 1_000).min(7)
        }
    );
    run(&mut world, "pay_gas", console, "buy/1", Some(3));
    assert_eq!(world.cash_card_balance(), 10_000 - 4_200);
    assert_eq!(
        (fuel(&world, tank), fuel(&world, pump)),
        (stock - 3_000, 3_000)
    );
    let mut world = reload(&world, make().0);

    run(&mut world, "gas_pump", pump, &can.to_string(), None);
    let left = fuel(&world, pump);
    let poured = world.contents(can).map_or(0, |s| u32::from(s.charges));
    assert!(left < 3_000, "{left}");
    if poured > 0 {
        assert_eq!(poured, 3_000 - left);
    } else {
        assert_eq!(fuel(&world, world.player()), 3_000 - left);
    }
    if left > 0 {
        run(&mut world, "pay_gas", console, "refund/1", None);
        assert_eq!(fuel(&world, tank), stock - 3_000 + left);
        let back = u64::from(left) * 1_400 / 1_000;
        assert_eq!(world.cash_card_balance(), 5_800 + back);
    }
}

fn station(wave: Wave) -> World<'static> {
    let map: MapSpec = serde_json::from_value(json!({
        "rows": [".....", ".A.C.", "..PT.", "....."],
        "fill_ter": "t_floor",
        "terrain": {"A": "t_atm", "P": "t_gas_pump", "T": "t_gas_tank"},
        "furniture": {"C": "f_aut_gas_console"},
        "place_item": [{"item": "gasoline", "x": 3, "y": 2, "repeat": 40}],
    }))
    .unwrap();
    let catalog = &data().0;
    let map = map.build_populated(catalog, 1).unwrap();
    let mut world = World::from_frontier(map, 1, Point { x: 2, y: 1 }).unwrap();
    world.enable_wave(wave).unwrap();
    world.set_survivor(Survivor::new(catalog)).unwrap();
    world
        .enable_settlement(Calendar::new(0, 12, 14).unwrap())
        .unwrap();
    world
}

/// What: the pump fills the tank of a vehicle beside the survivor. Why: BN
/// `handle_liquid` offers every vehicle one square around. How: pay at the
/// console, park a motorcycle by the survivor, pick its tank in the list of the
/// pump, and go on from a save.
#[test]
fn a_pump_fills_the_tank_of_a_vehicle_in_reach() {
    let park = || {
        let map: MapSpec = serde_json::from_value(json!({
            "rows": [".........", ".A.C.....", "..PT.....", ".........", "........."],
            "fill_ter": "t_floor",
            "terrain": {"A": "t_atm", "P": "t_gas_pump", "T": "t_gas_tank"},
            "furniture": {"C": "f_aut_gas_console"},
            "place_item": [{"item": "gasoline", "x": 3, "y": 2, "repeat": 40}],
        }))
        .unwrap();
        let catalog = &data().0;
        let map = map.build_populated(catalog, 1).unwrap();
        let mut world = World::from_frontier(map, 1, Point { x: 2, y: 1 }).unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        world.set_survivor(Survivor::new(catalog)).unwrap();
        let date = Calendar::new(0, 12, 14).unwrap();
        world.enable_settlement(date).unwrap();
        world
            .enable_vehicles(catalog.vehicle_catalog().unwrap(), date)
            .unwrap();
        world
    };
    let mut world = park();
    let car = world
        .spawn_vehicle("motorcycle", Point { x: 2, y: 0 }, Direction::East, 0)
        .unwrap();
    let pump = Point { x: 2, y: 2 };
    let console = Point { x: 3, y: 1 };
    let held = |world: &World<'_>| -> u32 {
        let car = world.vehicle(car).unwrap();
        car.parts.iter().map(|p| p.charges).sum()
    };
    assert_eq!(held(&world), 0);
    card(&mut world, Point { x: 1, y: 1 }, 10_000);
    run(&mut world, "pay_gas", console, "buy/1", Some(3));
    let pick = offers(&world, "gas_pump", pump)
        .into_iter()
        .map(|o| o.order.pick)
        .find(|pick| pick.starts_with("veh/"))
        .expect("the tank of the motorcycle is a row");
    let mut world = reload(&world, park());
    let before = world.elapsed_moves();
    run(&mut world, "gas_pump", pump, &pick, None);
    assert!(world.elapsed_moves() >= before + 1_000);
    let poured = held(&world);
    let spilled = units(&world, "gasoline", Some(world.player()));
    assert!(poured > 0 || spilled > 0);
    let left = units(&world, "gasoline", Some(pump));
    assert_eq!(poured + spilled + left, 3_000);
}

/// What: if the vehicle drives out of reach mid-fill, the paused `gas_pump`
/// job refuses to continue and leaves the pump fuel untouched. Why: `GAS_PUMP`
/// takes 10 turns for a vehicle with `Interruption::Resume`, so `ready` must
/// re-check target reach and fuel. How: start filling with budget 100, move
/// the motorcycle away in the checkpoint, reload, and verify refusal.
#[test]
fn a_pump_stops_if_the_vehicle_moves_away_mid_fill() {
    let park = || {
        let map: MapSpec = serde_json::from_value(json!({
            "rows": [".........", ".A.C.....", "..PT.....", ".........", "........."],
            "fill_ter": "t_floor",
            "terrain": {"A": "t_atm", "P": "t_gas_pump", "T": "t_gas_tank"},
            "furniture": {"C": "f_aut_gas_console"},
            "place_item": [{"item": "gasoline", "x": 3, "y": 2, "repeat": 40}],
        }))
        .unwrap();
        let catalog = &data().0;
        let map = map.build_populated(catalog, 1).unwrap();
        let mut world = World::from_frontier(map, 1, Point { x: 2, y: 1 }).unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        world.set_survivor(Survivor::new(catalog)).unwrap();
        let date = Calendar::new(0, 12, 14).unwrap();
        world.enable_settlement(date).unwrap();
        world
            .enable_vehicles(catalog.vehicle_catalog().unwrap(), date)
            .unwrap();
        world
    };
    let mut world = park();
    world
        .spawn_vehicle("motorcycle", Point { x: 2, y: 0 }, Direction::East, 0)
        .unwrap();
    let pump = Point { x: 2, y: 2 };
    let console = Point { x: 3, y: 1 };
    card(&mut world, Point { x: 1, y: 1 }, 10_000);
    run(&mut world, "pay_gas", console, "buy/1", Some(3));
    let offer = offers(&world, "gas_pump", pump)
        .into_iter()
        .find(|o| o.order.pick.starts_with("veh/"))
        .expect("the tank of the motorcycle is a row");
    world.start_work("gas_pump", offer.order, 100).unwrap();
    assert!(world.current_work().is_some());
    let mut snap = serde_json::to_value(world.snapshot().unwrap()).unwrap();
    snap["vehicles"]["vehicles"][0]["origin"] = json!({"x": 6, "y": 4});
    let mut moved = park();
    moved
        .restore_snapshot(&serde_json::from_value(snap).unwrap(), |_| unreachable!())
        .unwrap();
    let report = moved.continue_work(u32::MAX).unwrap();
    assert!(
        matches!(report.end, WorkEnd::Stopped(_)),
        "{:?}",
        report.end
    );
    assert_eq!(
        moved
            .vehicle(1)
            .unwrap()
            .parts
            .iter()
            .map(|p| p.charges)
            .sum::<u32>(),
        0
    );
    assert_eq!(units(&moved, "gasoline", Some(pump)), 3_000);
}

/// What: a campaign of the rules before this package offers none of these
/// jobs and saves no account. Why: released saves replay unchanged. How: the
/// released wave beside every machine.
#[test]
fn an_older_campaign_has_no_payment_jobs() {
    let world = station(Wave::of_release("0.209.0").unwrap());
    let jobs = ["atm", "vending", "slot_machine", "pay_gas", "gas_pump"];
    assert!(world
        .nearby_offers()
        .iter()
        .all(|o| !jobs.contains(&o.job.id)));
}
