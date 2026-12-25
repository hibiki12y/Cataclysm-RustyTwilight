//! `W15:fixtures`: plumbed fixtures, the water purifier, the electric well
//! pump and the rain collector on a fluid network.

use crt_core::{
    work::{Target, Worker},
    Calendar, Catalog, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::json;
use std::path::Path;
use std::sync::OnceLock;

/// Moves of ten minutes.
const PERIOD: u32 = 60_000;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_with_start_maps(&root).unwrap().0
    })
}

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}

/// A row of furniture under the open sky. The survivor stands below `row[1]`.
fn world(wave: Wave, row: &str, hour: u8) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [row, ".".repeat(row.len())],
        "fill_ter": "t_dirt",
        "furniture": {
            "K": "f_sink", "H": "f_shower", "A": "f_bathtub",
            "T": "f_standing_tank_plumbed", "P": "f_electric_well_pump_on",
            "U": "f_water_purifier_on", "R": "f_rain_collector_plumbed",
            "B": "f_battery", "S": "f_solar_unit", "E": "f_standing_tank",
        },
    }))
    .unwrap();
    let start = Point { x: 1, y: 1 };
    let mut w = World::new(spec.build(data()).unwrap(), start).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_needs().unwrap();
    w.enable_settlement(Calendar::new(0, hour, 14).unwrap())
        .unwrap();
    w
}

fn water(w: &World<'_>, id: &str) -> u64 {
    let omt = w.fluid_omt_of(p(0));
    w.fluid_storage_stats_at(omt)
        .stored_by_type
        .get(id)
        .copied()
        .unwrap_or(0)
}

fn give(w: &mut World<'_>, id: &str) -> u64 {
    w.give_starting_item(data().item_kind(id).unwrap()).unwrap()
}

/// Start the named job at a square and run it to its end.
fn run(w: &mut World<'_>, job: &str, at: Point) {
    let offer = w
        .work_offers(Worker::Survivor, &Target::Square(at))
        .into_iter()
        .find(|o| o.job.id == job)
        .unwrap_or_else(|| panic!("no offer of {job}"));
    w.start_work(job, offer.order, PERIOD).unwrap();
}

fn offered(w: &World<'_>, at: Point) -> Vec<&'static str> {
    w.work_offers(Worker::Survivor, &Target::Square(at))
        .into_iter()
        .map(|o| o.job.id)
        .filter(|id| id.starts_with("fixture_"))
        .collect()
}

fn resumed(w: &World<'_>, row: &str, hour: u8) -> World<'static> {
    let snap = w.snapshot().unwrap();
    let mut copy = world(Wave::CURRENT, row, hour);
    let bytes = serde_json::to_vec(&snap).unwrap();
    copy.restore_snapshot(&serde_json::from_slice(&bytes).unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(
        serde_json::to_vec(&copy.snapshot().unwrap()).unwrap(),
        bytes
    );
    copy
}

/// A sink, a shower and a bathtub give out the liquid of their network once
/// a hose plumbs them to it: assign with the menu jobs, drink, fill a bottle,
/// and unassign. A save in between keeps the assignment.
#[test]
fn fixtures_give_and_serve_the_liquid_of_the_network() {
    for row in ["KT.", "HT.", "AT."] {
        let mut w = world(Wave::CURRENT, row, 12);
        let omt = w.fluid_omt_of(p(0));
        w.fluid_add_liquid_charges(omt, "water", 40).unwrap();
        let full = water(&w, "water");
        // Without a plumbing kit and a hose nothing is plumbed.
        assert!(w.assign_fixture_liquid(p(0), "water").is_err());
        give(&mut w, "plumber_toolkit");
        give(&mut w, "hose");
        let bottle = give(&mut w, "bottle_plastic");
        assert_eq!(offered(&w, p(0)), ["fixture_assign"]);
        run(&mut w, "fixture_assign", p(0));
        assert_eq!(w.fixture_assigned_liquid(p(0)), Some("water"));
        assert_eq!(w.count(data().item_kind("hose").unwrap()), 0);

        let mut w = resumed(&w, row, 12);
        assert_eq!(w.fixture_assigned_liquid(p(0)), Some("water"));
        run(&mut w, "fixture_drink", p(0));
        assert_eq!(full - water(&w, "water"), 250);
        run(&mut w, "fixture_fill", p(0));
        assert_eq!(w.contents(bottle).unwrap().charges, 2);
        assert_eq!(full - water(&w, "water"), 750);
        assert_eq!(
            w.draw_from_fixture(p(0), 3).unwrap(),
            ("water".to_owned(), 3)
        );

        run(&mut w, "fixture_unassign", p(0));
        assert_eq!(w.fixture_assigned_liquid(p(0)), None);
        assert_eq!(w.items_at(Point { x: 1, y: 1 }).len(), 1);
        let raw = serde_json::to_string(&w.snapshot().unwrap()).unwrap();
        assert!(!raw.contains("fluid_fixtures"));
    }
}

/// The electric well pump adds five litres each ten minutes that the grid
/// pays for, up to the room of the tanks, and in one long wait as much as in
/// short ones. Without energy it switches off and pumps nothing.
#[test]
fn well_pump_fills_the_tanks_while_the_grid_pays() {
    let row = "PTBS";
    let mut w = world(Wave::CURRENT, row, 12);
    w.advance_time(PERIOD - 1).unwrap();
    assert_eq!(water(&w, "water"), 0);
    w.advance_time(1).unwrap();
    assert_eq!(water(&w, "water"), 5_000);
    let mut copy = resumed(&w, row, 12);
    copy.advance_time(3 * PERIOD).unwrap();
    for _ in 0..30 {
        w.advance_time(PERIOD / 10).unwrap();
    }
    assert_eq!(water(&w, "water"), 20_000);
    assert_eq!(water(&copy, "water"), 20_000);

    // 75 periods would give 375 L, but the tank holds 300 L.
    let mut full = world(Wave::CURRENT, "PTBSSSS", 8);
    for _ in 0..75 {
        full.advance_time(PERIOD).unwrap();
    }
    assert_eq!(water(&full, "water"), 300_000);

    let mut dark = world(Wave::CURRENT, "PTB.", 0);
    dark.advance_time(6 * PERIOD).unwrap();
    assert_eq!(water(&dark, "water"), 0);
    assert_eq!(
        dark.map().at(p(0)).unwrap().furniture.unwrap().id,
        "f_electric_well_pump"
    );
}

/// The purifier turns one litre of water into clean water in each period
/// with power, and nothing without it. Needs a free tank for the clean water
/// because BN assigns the first tank to `water` on fill.
#[test]
fn purifier_cleans_one_litre_each_powered_period() {
    let mut w = world(Wave::CURRENT, "UTTBS", 12);
    let omt = w.fluid_omt_of(p(0));
    w.fluid_add_liquid_charges(omt, "water", 10).unwrap();
    let before = water(&w, "water");
    w.advance_time(2 * PERIOD).unwrap();
    assert_eq!(water(&w, "water_clean"), 2_000);
    assert_eq!(water(&w, "water"), before - 2_000);
    w.advance_time(2 * PERIOD).unwrap();
    assert_eq!(water(&w, "water_clean"), before);
    assert_eq!(water(&w, "water"), 0);

    let mut dark = world(Wave::CURRENT, "UTTB.", 0);
    dark.fluid_add_liquid_charges(omt, "water", 10).unwrap();
    dark.advance_time(2 * PERIOD).unwrap();
    assert_eq!(water(&dark, "water_clean"), 0);
}

/// The charges that BN gives a collector of one square metre for the ten
/// minutes from the start, before the random rounding.
fn expected_rain(seed: u64) -> u64 {
    let calendar = Calendar::new(0, 12, 14).unwrap();
    let depth: u64 = (0..10)
        .map(|minute| {
            let weather = data().weather_at(calendar, seed, minute * 6_000);
            if weather.rain && !weather.acidic {
                [0, 1, 4, 6, 8][usize::from(weather.precipitation)] * 60
            } else {
                0
            }
        })
        .sum();
    depth / 900
}

fn under_weather(wave: Wave, seed: u64) -> World<'static> {
    let mut w = world(wave, "RT.", 12);
    w.enable_environment(Calendar::new(0, 12, 14).unwrap(), seed)
        .unwrap();
    w
}

/// The rain collector feeds the tank according to the rain of the period: the
/// stronger the rain the more, and nothing in dry weather. A save in the
/// middle of a period does not change the catch.
#[test]
fn rain_collector_follows_the_intensity_of_the_rain() {
    let dry = (0..4_000).find(|&s| expected_rain(s) == 0).unwrap();
    let wet = (0..4_000).find(|&s| expected_rain(s) >= 2).unwrap();
    let mut w = under_weather(Wave::CURRENT, dry);
    w.advance_time(PERIOD).unwrap();
    assert_eq!(water(&w, "water"), 0);

    let mut w = under_weather(Wave::CURRENT, wet);
    w.advance_time(PERIOD / 2).unwrap();
    assert_eq!(water(&w, "water"), 0);
    let snap = w.snapshot().unwrap();
    let mut copy = under_weather(Wave::CURRENT, wet);
    copy.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    w.advance_time(PERIOD / 2).unwrap();
    copy.advance_time(PERIOD / 2).unwrap();
    let caught = water(&w, "water") / 250;
    assert!((expected_rain(wet)..=expected_rain(wet) + 1).contains(&caught));
    assert_eq!(water(&copy, "water"), water(&w, "water"));
}

/// Time on another floor counts once: the pump of the floor that was left
/// runs in step with the clock, and coming back adds nothing.
#[test]
fn time_away_counts_once() {
    let mut w = world(Wave::CURRENT, "PTBS", 10);
    w.enable_environment(Calendar::new(0, 10, 14).unwrap(), 42)
        .unwrap();
    // The grid of a floor that was left runs only with this rule.
    w.enable_food_temperature().unwrap();
    let omt = w.fluid_omt_of(p(0));
    w.enter_zone("forest", Some(world(Wave::CURRENT, "....", 10)))
        .unwrap();
    let left = w.elapsed_moves() / u64::from(PERIOD);
    w.advance_time(6 * PERIOD).unwrap();
    let periods = w.elapsed_moves() / u64::from(PERIOD) - left;
    let away = w.fluid_storage_stats_at(omt).stored_ml;
    assert_eq!(away, periods * 5_000);
    let now = w.elapsed_moves();
    w.enter_zone("valley", None).unwrap();
    assert_eq!(w.elapsed_moves(), now);
    assert_eq!(w.fluid_storage_stats_at(omt).stored_ml, away);
}

/// A game of an earlier wave has no fixture jobs, its machines move no
/// liquid and its save has no new field.
#[test]
fn an_older_campaign_does_not_change() {
    let old = Wave::of_release("0.209.0").unwrap();
    let mut w = world(old, "KTPBS", 12);
    w.advance_time(3 * PERIOD).unwrap();
    assert_eq!(offered(&w, p(0)), Vec::<&str>::new());
    assert!(w.fixture_liquids(p(0)).is_empty());
    assert_eq!(water(&w, "water"), 0);
    let raw = serde_json::to_string(&w.snapshot().unwrap()).unwrap();
    assert!(!raw.contains("fluid"));
}

/// A plumbed tank gives out its assigned liquid on the spot: one drink takes
/// one charge of the network and quenches, and a bottle takes what it has
/// room for. The menu offers neither before the tank has a liquid. A save in
/// between keeps the store.
#[test]
fn a_tank_is_drunk_from_and_fills_a_bottle() {
    let row = "T..";
    let mut w = world(Wave::CURRENT, row, 12);
    let omt = w.fluid_omt_of(p(0));
    let taps = |w: &World<'_>| -> Vec<&str> {
        w.work_offers(Worker::Survivor, &Target::Square(p(0)))
            .into_iter()
            .map(|o| o.job.id)
            .filter(|&id| id == "tank_drink" || id == "tank_fill")
            .collect()
    };
    assert!(taps(&w).is_empty());
    w.fluid_assign_tank_liquid(p(0), "water_clean").unwrap();
    w.fluid_add_liquid_charges(omt, "water_clean", 40).unwrap();
    let full = water(&w, "water_clean");
    let bottle = give(&mut w, "bottle_plastic");
    assert_eq!(taps(&w), ["tank_drink", "tank_fill"]);
    let thirst = w.needs().unwrap().thirst;
    run(&mut w, "tank_drink", p(0));
    assert_eq!(full - water(&w, "water_clean"), 250);
    assert!(w.needs().unwrap().thirst < thirst);

    let mut w = resumed(&w, row, 12);
    run(&mut w, "tank_fill", p(0));
    assert_eq!(w.contents(bottle).unwrap().charges, 2);
    assert_eq!(full - water(&w, "water_clean"), 750);

    // Gate closed: a game without the network rules has no tap.
    let old = world(Wave::of_release("0.209.0").unwrap(), row, 12);
    assert!(old
        .work_offers(Worker::Survivor, &Target::Square(p(0)))
        .iter()
        .all(|o| !o.job.id.starts_with("tank_")));
}

/// BN per-liquid room: a tank takes the liquid that the network gets (the
/// autofill of BN), so a pump makes a free tank drinkable without a hose, a
/// second liquid gets only the other tank, and a broken tank loses its name
/// and spills what the other tanks cannot hold. A save keeps the names.
#[test]
fn tanks_take_names_limit_liquids_and_lose_them_when_broken() {
    let row = "PTBS";
    let mut w = world(Wave::CURRENT, row, 12);
    let tank = p(1);
    assert_eq!(w.fluid_assigned_tank_liquid(tank), None);
    w.advance_time(PERIOD).unwrap();
    assert_eq!(w.fluid_assigned_tank_liquid(tank), Some("water"));
    assert!(w
        .work_offers(Worker::Survivor, &Target::Square(tank))
        .iter()
        .any(|o| o.job.id == "tank_drink"));

    // 300 litres for each tank: the acid cannot use the water's tank.
    let row = "TT.";
    let mut w = world(Wave::CURRENT, row, 12);
    let omt = w.fluid_omt_of(p(0));
    assert_eq!(w.fluid_add_liquid_charges(omt, "water", 4).unwrap(), 4);
    assert_eq!(w.fluid_assigned_tank_liquid(p(0)), Some("water"));
    assert_eq!(w.fluid_assigned_tank_liquid(p(1)), None);
    let acid = w.fluid_add_liquid_charges(omt, "acid", u32::MAX).unwrap();
    assert_eq!(w.fluid_assigned_tank_liquid(p(1)), Some("acid"));
    assert_eq!(w.fluid_add_liquid_charges(omt, "acid", 1).unwrap(), 0);
    assert!(acid > 0);
    let mut w = resumed(&w, row, 12);
    let sledge = give(&mut w, "hammer_sledge");
    w.wield_starting_item(sledge).unwrap();
    for _ in 0..400 {
        if w.map().at(p(0)).unwrap().furniture.is_none() {
            break;
        }
        w.bash_at(p(0)).unwrap();
    }
    assert!(w.map().at(p(0)).unwrap().furniture.is_none(), "not broken");
    w.advance_time(100).unwrap();
    assert_eq!(water(&w, "water"), 0);
    let spilled = data().item_kind("water").unwrap();
    assert!(w.items_at(p(0)).iter().any(|i| i.0 == spilled));
    let raw = serde_json::to_string(&w.snapshot().unwrap()).unwrap();
    assert_eq!(raw.matches("\"acid\"").count(), 2, "{raw}");
}

/// BN `keg`, "Add to fluid grid" and "Disconnect": with the plumber's kit a
/// standing tank becomes a tank of the network with its liquid in the store,
/// and comes off again while the other tanks can hold what is stored.
#[test]
fn a_standing_tank_is_plumbed_and_unplumbed() {
    let row = "ET.";
    let mut w = world(Wave::CURRENT, row, 12);
    let omt = w.fluid_omt_of(p(0));
    w.place_single_by_id(p(0), "water").unwrap();
    let kit = |w: &World<'_>, job: &str| {
        w.work_offers(Worker::Survivor, &Target::Square(p(0)))
            .into_iter()
            .any(|o| o.job.id == job)
    };
    assert!(!kit(&w, "tank_connect"), "needs the kit");
    give(&mut w, "plumber_toolkit");
    run(&mut w, "tank_connect", p(0));
    assert_eq!(
        w.map().at(p(0)).unwrap().furniture.unwrap().id,
        "f_standing_tank_plumbed"
    );
    assert_eq!(w.fluid_assigned_tank_liquid(p(0)), Some("water"));
    let held = w.fluid_storage_stats_at(omt).stored_by_type["water"];
    assert!(held > 0);

    let mut w = resumed(&w, row, 12);
    // The other tank takes the water over.
    run(&mut w, "tank_disconnect", p(0));
    assert_eq!(
        w.map().at(p(0)).unwrap().furniture.unwrap().id,
        "f_standing_tank"
    );
    assert_eq!(w.fluid_assigned_tank_liquid(p(1)), Some("water"));
    assert_eq!(w.fluid_storage_stats_at(omt).stored_by_type["water"], held);
}

/// What: breaking a tank full of a 1 ml/charge liquid spills more than
/// `u16::MAX` charges (up to BN's 300 L cap), and breaking an unassigned tank
/// clamps the store on a sub-minute tick. Why: `u16::MAX` truncated gasoline
/// spills and `clamp_fluid_stores` waited for a 60 s machine tick. How: fill
/// one tank with gasoline, smash it, then smash one of two unassigned tanks
/// and step 1 s.
#[test]
fn breaking_a_gas_tank_spills_past_u16_and_unassigned_clamps_immediately() {
    let row = "T..";
    let mut w = world(Wave::CURRENT, row, 12);
    let omt = w.fluid_omt_of(p(0));
    let added = w
        .fluid_add_liquid_charges(omt, "gasoline", 300_000)
        .unwrap();
    assert_eq!(added, 300_000);
    let sledge = give(&mut w, "hammer_sledge");
    w.wield_starting_item(sledge).unwrap();
    for _ in 0..400 {
        if w.map().at(p(0)).unwrap().furniture.is_none() {
            break;
        }
        w.bash_at(p(0)).unwrap();
    }
    assert!(w.map().at(p(0)).unwrap().furniture.is_none());
    w.advance_time(100).unwrap();
    let gas = data().item_kind("gasoline").unwrap();
    let spilled: u64 = w
        .instances()
        .filter(|it| it.position.is_some() && it.kind == gas)
        .map(|it| u64::from(w.pack_charges(it.id).map_or(u32::from(it.count), u32::from)))
        .sum();
    assert!(spilled > u64::from(u16::MAX), "spilled={spilled}");
    assert_eq!(spilled, 300_000);

    // Unassigned tank smashed: store clamps on a 1-second tick.
    let mut u = world(Wave::CURRENT, "TT.", 12);
    let u_omt = u.fluid_omt_of(p(0));
    u.fluid_add_liquid_charges(u_omt, "gasoline", 350_000)
        .unwrap();
    u.fluid_unassign_tank_liquid(p(0)).unwrap_err();
    let mut raw = serde_json::to_value(u.snapshot().unwrap()).unwrap();
    raw["settlement"]["fluid_networks"]
        .as_object_mut()
        .unwrap()
        .remove("assigned");
    let mut u = world(Wave::CURRENT, "TT.", 12);
    u.restore_snapshot(&serde_json::from_value(raw).unwrap(), |_| unreachable!())
        .unwrap();
    let sledge = give(&mut u, "hammer_sledge");
    u.wield_starting_item(sledge).unwrap();
    for _ in 0..400 {
        if u.map().at(p(0)).unwrap().furniture.is_none() {
            break;
        }
        u.bash_at(p(0)).unwrap();
    }
    assert!(u.map().at(p(0)).unwrap().furniture.is_none());
    u.advance_time(100).unwrap();
    assert_eq!(u.fluid_storage_stats_at(u_omt).stored_ml, 300_000);
}

/// What: sparse `Site::fluid_tanks` and `Site::fluid_rules` stay in sync with
/// map furniture after snapshot restore and smashing a tank and pump, matching
/// an uninterrupted run. Why: `[SAFE-3]` caches tank capacities and machine
/// rules in `#[serde(skip)]` maps so multi-hour ticks skip full-map scans.
/// How: run pump + purifier + two tanks across a snapshot restore, smash one
/// tank and the pump, restore again, and compare tank stats against a
/// continuous run with identical actions.
#[test]
fn fluid_index_stays_in_sync_across_restore_and_smash() {
    let row = "TTPUBS";
    let mut continuous = world(Wave::CURRENT, row, 12);
    let mut reloaded = world(Wave::CURRENT, row, 12);
    let omt = continuous.fluid_omt_of(p(0));
    for w in [&mut continuous, &mut reloaded] {
        let sledge = give(w, "hammer_sledge");
        w.wield_starting_item(sledge).unwrap();
    }
    continuous.advance_time(3 * PERIOD).unwrap();
    reloaded.advance_time(3 * PERIOD).unwrap();
    reloaded = resumed(&reloaded, row, 12);

    // Verify pump and purifier keep ticking identically after restore.
    continuous.advance_time(6 * PERIOD).unwrap();
    reloaded.advance_time(6 * PERIOD).unwrap();
    assert_eq!(
        reloaded.fluid_storage_stats_at(omt),
        continuous.fluid_storage_stats_at(omt)
    );

    // Smash one tank and the well pump on both worlds, restore `reloaded`, and advance again.
    for w in [&mut continuous, &mut reloaded] {
        for target in [p(0), p(2)] {
            for _ in 0..400 {
                if w.map().at(target).unwrap().furniture.is_none() {
                    break;
                }
                w.bash_at(target).unwrap();
            }
            assert!(w.map().at(target).unwrap().furniture.is_none());
        }
    }
    reloaded = resumed(&reloaded, row, 12);
    continuous.advance_time(6 * PERIOD).unwrap();
    reloaded.advance_time(6 * PERIOD).unwrap();
    assert_eq!(
        reloaded.fluid_storage_stats_at(omt),
        continuous.fluid_storage_stats_at(omt)
    );
    assert_eq!(reloaded.fluid_storage_stats_at(omt).capacity_ml, 300_000);
}
