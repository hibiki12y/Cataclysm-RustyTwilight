//! Temperature, location and power pass through the real clock and inventory.
use crt_core::{
    Action::{Consume, Drop, Pickup, Pour},
    Calendar, Catalog, FoodStorage, Freshness, MapSpec, Outcome, Point, Survivor, World,
};
use serde_json::{json, Value};

const MINUTE: u32 = 6000;
const HOUR: u32 = 60 * MINUTE;
fn p(x: u16) -> Point {
    Point { x, y: 0 }
}

fn catalog(temp: i16) -> Catalog {
    Catalog::from_json(&json!([
        {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".","flags":["FLAT","TRANSPARENT"]},
        {"type":"material","id":"flesh","rotting":true,"chip_resist":1},
        {"type":"MONSTER","id":"animal","material":"flesh","speed":0,"hp":1,"flags":["IMMOBILE"]},
        {"type":"terrain","id":"t_rootcellar","copy-from":"t_floor"},
        {"type":"furniture","id":"fridge","name":"fridge","symbol":"f","move_cost_mod":0,"flags":["TRANSPARENT","FRIDGE"]},
        {"type":"furniture","id":"freezer","copy-from":"fridge","flags":["TRANSPARENT","FRIDGE","FREEZER"]},
        {"type":"furniture","id":"bank","copy-from":"fridge","flags":"TRANSPARENT","active":["battery",{"max_stored":50}]},
        {"type":"furniture","id":"generator","copy-from":"bank","active":["steady_consumer",{"power":-10,"consume_every":"300 s"}]},
        {"type":"furniture","id":"idle","copy-from":"bank","active":["charge_watcher",{"min_power":10,"transform":{"id":"powered"}}]},
        {"type":"furniture","id":"powered","copy-from":"fridge","active":["steady_consumer",{"power":15,"consume_every":"120 s","transform":{"id":"idle"}}]},
        {"type":"COMESTIBLE","id":"pear","comestible_type":"FOOD","calories":90,"weight":"100 g","volume":"250 ml","spoils_in":"1 hour"},
        {"type":"COMESTIBLE","id":"milk","copy-from":"pear","phase":"liquid","comestible_type":"DRINK","quench":20},
        {"type":"COMESTIBLE","id":"water","copy-from":"milk"},
        {"type":"COMESTIBLE","id":"water_clean","copy-from":"water","spoils_in":0},
        {"type":"COMESTIBLE","id":"pur_tablets","comestible_type":"MED","weight":"1 g","volume":"250 ml","charges":15,"stack_size":100,"use_action":"WATER_PURIFIER"},
        {"type":"COMESTIBLE","id":"bread","copy-from":"pear","spoils_in":0},
        {"type":"GENERIC","id":"cup","weight":"20 g","volume":"100 ml","container_data":{"contains":"750 ml","seals":true,"watertight":true}},
        {"type":"base_weather","id":"default","spring_temp":temp,"summer_temp":temp,"autumn_temp":temp,"winter_temp":temp,
         "base_wind":"0 km/h","base_wind_season_variation":100,"temperature_noise_amplitude":0,"temperature_daily_amplitude":0,"weather_types":["clear"]},
        {"type":"weather_type","id":"clear","precip":"none"}
    ]).to_string()).unwrap()
}

fn bare<'a>(data: &'a Catalog, row: &str) -> World<'a> {
    let spec: MapSpec = serde_json::from_value(json!({"rows":[row],"fill_ter":"t_floor",
        "terrain":{"C":"t_rootcellar"},"furniture":{"f":"fridge","z":"freezer","C":"freezer","B":"bank","G":"generator","P":"idle"}})).unwrap();
    World::new(spec.build(data).unwrap(), p(0)).unwrap()
}

fn game<'a>(data: &'a Catalog, row: &str, enabled: bool) -> World<'a> {
    let mut w = bare(data, row);
    w.seed_combat(42);
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    let time = Calendar::new(0, 12, 14).unwrap();
    w.enable_environment(time, 42).unwrap();
    w.enable_settlement(time).unwrap();
    if enabled {
        w.enable_food_temperature().unwrap();
    }
    w
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn resume<'a>(data: &'a Catalog, row: &str, w: &World<'_>) -> World<'a> {
    let mut copy = game(data, row, true);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| Ok(bare(data, "...")))
        .unwrap();
    assert_eq!(save(&copy), save(w));
    copy
}

/// Check the BN hourly table at freezing, the reference point, the double
/// speed temperature and both sides of the high-temperature cutoff.
#[test]
fn food_clock_follows_temperature_and_controls_spoiled_consumption() {
    for (temp, rate) in [
        (-8, 0),
        (0, 0),
        (1, 372),
        (2, 744),
        (6, 1388),
        (18, 3600),
        (27, 7200),
        (40, 19501),
        (41, 21240),
    ] {
        let data = catalog(temp);
        let mut w = game(&data, "..", true);
        let id = w.place_single_by_id(p(1), "pear").unwrap();
        let start = w.food(id).unwrap();
        let t = start.temperature.unwrap();
        assert_eq!((t.temperature_c, u64::from(t.rot_per_hour)), (temp, rate));
        assert_eq!(
            start.remaining_seconds(),
            (3600_u64 * 3600).checked_div(rate)
        );
        w.advance_time(HOUR).unwrap();
        let after = w.food(id).unwrap();
        assert_eq!(after.age_seconds, rate);
        assert_eq!(after.freshness == Freshness::Rotten, rate > 3600);
        assert_eq!(w.consume_preview(id) == Outcome::Spoiled, rate > 3600);
        assert_eq!(resume(&data, "..", &w).food(id), Some(after));
    }
}

/// A cellar wins over cooling furniture. Picking up one member of a frozen
/// batch must neither thaw its neighbors nor inherit the tile's cooling.
#[test]
fn storage_precedence_and_split_batches_follow_the_physical_location() {
    use FoodStorage::*;
    let data = catalog(27);
    let mut w = game(&data, ".zfC", true);
    let pear = data.item_kind("pear").unwrap();
    w.place_item(p(1), pear, 3).unwrap();
    let fridge = w.place_single_by_id(p(2), "pear").unwrap();
    let cellar = w.place_single_by_id(p(3), "pear").unwrap();
    w.advance_time(HOUR).unwrap();
    for (id, storage, temp, age) in [
        (1, Freezer, -5, 0),
        (fridge, Fridge, 2, 744),
        (cellar, RootCellar, 6, 1388),
    ] {
        let f = w.food(id).unwrap();
        let t = f.temperature.unwrap();
        assert_eq!(
            (t.storage, t.temperature_c, f.age_seconds),
            (storage, temp, age)
        );
    }
    assert_eq!(w.food(1).unwrap().remaining_seconds(), None);
    assert_eq!(w.apply(Pickup(2)), Outcome::PickedUp(pear));
    w.advance_time(5 * MINUTE).unwrap();
    let mut copy = resume(&data, ".zfC", &w);
    let age = copy.food(2).unwrap().age_seconds;
    assert_eq!(age, (copy.elapsed_moves() - u64::from(HOUR)) * 2 / 100);
    assert_eq!(copy.food(2).unwrap().temperature.unwrap().storage, Ambient);
    assert_eq!(
        copy.apply(Drop {
            id: 2,
            count: 1,
            position: p(1)
        }),
        Outcome::Dropped(pear)
    );
    copy.advance_time(HOUR).unwrap();
    assert_eq!(
        [1, 2, 3].map(|id| copy.food(id).unwrap().age_seconds),
        [0, age, 0]
    );
}

/// Split at hundredths of a second and resume twice. Even the saved
/// fractional rot of an inactive map must agree with uninterrupted play.
#[test]
fn fractional_age_survives_parked_saves_and_reentry() {
    let data = catalog(27);
    let mut whole = game(&data, ".f", true);
    let id = whole.place_single_by_id(p(1), "pear").unwrap();
    whole
        .enter_zone("forest", Some(bare(&data, "...")))
        .unwrap();
    let mut split = whole.clone();
    whole.advance_time(HOUR).unwrap();
    split.advance_time(1).unwrap();
    let mut split = resume(&data, ".f", &split);
    split.advance_time(HOUR - 2).unwrap();
    let mut split = resume(&data, ".f", &split);
    split.advance_time(1).unwrap();
    assert_eq!(save(&whole), save(&split));
    for w in [&mut whole, &mut split] {
        w.enter_zone("valley", None).unwrap();
        assert_eq!(w.food(id).unwrap().age_seconds, 744);
        w.advance_time(HOUR).unwrap();
        assert_eq!(w.food(id).unwrap().age_seconds, 1488);
    }
    assert_eq!(save(&whole), save(&split));
}

/// The watcher starts when the generator pays at minute five. At minute
/// six the first unpaid interval ends cooling. Return must not pay twice.
#[test]
fn refrigeration_uses_the_same_grid_time_at_home_and_away() {
    let data = catalog(18);
    let row = ".PBG";
    let mut home = game(&data, row, true);
    let id = home.place_single_by_id(p(1), "pear").unwrap();
    let mut away = home.clone();
    away.enter_zone("forest", Some(bare(&data, "..."))).unwrap();
    home.advance_time(5 * MINUTE).unwrap();
    assert_eq!(home.grid().unwrap().stored_kj, 10);
    assert_eq!(
        home.food(id).unwrap().temperature.unwrap().storage,
        FoodStorage::Fridge
    );
    home.advance_time(4 * MINUTE).unwrap();
    away.advance_time(6 * MINUTE - 1).unwrap();
    let mut away = resume(&data, row, &away);
    away.advance_time(3 * MINUTE + 1).unwrap();
    away.enter_zone("valley", None).unwrap();
    for w in [&home, &away] {
        assert_eq!(w.grid().unwrap().stored_kj, 0);
        assert_eq!(
            w.food(id).unwrap().temperature.unwrap().storage,
            FoodStorage::Ambient
        );
        assert_eq!(w.food(id).unwrap().age_seconds, 8 * 60 + 744 / 60);
        resume(&data, row, w);
    }
    assert_eq!(home.food(id), away.food(id));
}

/// Blend two frozen servings and one warm one. Emptying and reusing the
/// first container must not transfer its cooling to a newly poured drink.
#[test]
fn split_mix_and_refill_keep_the_liquids_weighted_rot() {
    let data = catalog(27);
    let mut w = game(&data, ".z", true);
    let milk = data.item_kind("milk").unwrap();
    let cold = w.place_single_by_id(p(1), "cup").unwrap();
    let hot = w.place_single_by_id(p(1), "cup").unwrap();
    w.place_liquid(cold, milk, 2).unwrap();
    w.place_liquid(hot, milk, 1).unwrap();
    assert_eq!(
        w.apply(Pickup(hot)),
        Outcome::PickedUp(data.item_kind("cup").unwrap())
    );
    w.advance_time(15 * MINUTE - w.elapsed_moves() as u32)
        .unwrap();
    assert_eq!(w.food(cold).unwrap().age_seconds, 0);
    assert_eq!(w.food(hot).unwrap().age_seconds, 1800);
    assert_eq!(
        w.apply(Pour {
            from: cold,
            to: hot
        }),
        Outcome::Poured(milk)
    );
    let mut w = resume(&data, ".z", &w);
    let first = w.elapsed_moves() - u64::from(15 * MINUTE);
    assert_eq!(w.food(hot).unwrap().age_seconds, 900 + first * 2 / 100);
    assert_eq!(
        w.apply(Pour {
            from: cold,
            to: hot
        }),
        Outcome::Poured(milk)
    );
    let second = w.elapsed_moves() - u64::from(15 * MINUTE) - first;
    assert_eq!(
        w.food(hot).unwrap().age_seconds,
        600 + (first * 4 + second * 6) / 300
    );
    assert_eq!(w.contents(cold), None);
    w.place_liquid(cold, milk, 1).unwrap();
    assert_eq!(w.food(cold).unwrap().age_seconds, 0);
    let mut copy = resume(&data, ".z", &w);
    assert_eq!(copy.apply(Consume(cold)), Outcome::Consumed(milk));
    assert!(copy.contents(cold).is_none());
    resume(&data, ".z", &copy);
}

/// Legacy snapshots keep elapsed time as their food age. A save may not
/// inject a temperature correction into that ruleset or a nonperishable.
#[test]
fn legacy_rules_and_impossible_rot_corrections_are_rejected_atomically() {
    let data = catalog(27);
    let mut old = game(&data, ".z", false);
    let id = old.place_single_by_id(p(1), "pear").unwrap();
    old.advance_time(MINUTE).unwrap();
    assert!(old.enable_food_temperature().is_err());
    assert!(old.food(id).unwrap().temperature.is_none());
    assert_eq!(old.food(id).unwrap().age_seconds, 60);
    assert!(!save(&old).to_string().contains("rot_delta"));
    let mut w = game(&data, ".z", true);
    assert!(w.enable_food_temperature().is_err());
    w.place_single_by_id(p(1), "pear").unwrap();
    w.place_single_by_id(p(1), "bread").unwrap();
    w.place_single_by_id(p(1), "cup").unwrap();
    w.advance_time(MINUTE).unwrap();
    let mut fresh = game(&data, ".z", true);
    let before = save(&fresh);
    assert!(fresh
        .restore_snapshot(&old.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    for (index, delta) in [(0, i64::MAX), (0, i64::MIN), (1, 42), (2, -1)] {
        let mut broken = save(&w);
        broken["zones"][0]["ground"][index]["object"]["rot_delta"] = json!(delta);
        let damaged = serde_json::from_value(broken).unwrap();
        assert!(fresh
            .restore_snapshot(&damaged, |_| unreachable!())
            .is_err());
        assert_eq!(save(&fresh), before);
    }
}

/// Heat radiates to food at its own location. The survivor may stand
/// outside the fire's radius, including while the burning map is parked.
#[test]
fn local_fire_heats_only_food_within_range() {
    let data = catalog(18);
    let row = "..........";
    let mut w = game(&data, row, true);
    w.enable_combat().unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    let far = w.place_single_by_id(p(1), "pear").unwrap();
    let near = w.place_single_by_id(p(8), "pear").unwrap();
    w.add_field(p(9), crt_core::FieldKind::Fire, 3).unwrap();
    assert_eq!(w.food(far).unwrap().temperature.unwrap().temperature_c, 18);
    assert_eq!(
        w.food(near).unwrap().temperature.unwrap().rot_per_hour,
        21240
    );
    w.advance_time(1000).unwrap();
    w.enter_zone("forest", Some(bare(&data, "..."))).unwrap();
    w.advance_time(1000).unwrap();
    w.enter_zone("valley", None).unwrap();
    assert_eq!(w.food(far).unwrap().age_seconds, 20);
    assert_eq!(w.food(near).unwrap().age_seconds, 118);
}

/// Use the checkout's powered glass appliances and their inherited flags.
/// After the first unpaid ten-minute bill the same pieces of fruit warm up.
#[test]
fn bn_glass_appliances_lose_cooling_after_a_real_blackout() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let data = Catalog::load_for_mission(&root).unwrap();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":[".fz"],"fill_ter":"t_floor",
        "furniture":{"f":"f_glass_fridge_on","z":"f_glass_freezer_on"}
    }))
    .unwrap();
    let mut w = World::new(spec.build(&data).unwrap(), p(0)).unwrap();
    w.set_survivor(Survivor::new(&data)).unwrap();
    w.enable_needs().unwrap();
    let time = Calendar::new(45, 12, 30).unwrap();
    w.enable_environment(time, 42).unwrap();
    w.enable_settlement(time).unwrap();
    w.enable_food_temperature().unwrap();
    let fridge = w.place_single_by_id(p(1), "apple").unwrap();
    let freezer = w.place_single_by_id(p(2), "apple").unwrap();
    w.advance_time(10 * MINUTE - 1).unwrap();
    assert_eq!(
        w.food(fridge).unwrap().temperature.unwrap().storage,
        FoodStorage::Fridge
    );
    assert_eq!(
        w.food(freezer).unwrap().temperature.unwrap().storage,
        FoodStorage::Freezer
    );
    w.advance_time(1).unwrap();
    assert_eq!(w.food(fridge).unwrap().age_seconds, 124);
    assert_eq!(w.food(freezer).unwrap().age_seconds, 0);
    for id in [fridge, freezer] {
        assert_eq!(
            w.food(id).unwrap().temperature.unwrap().storage,
            FoodStorage::Ambient
        );
    }
    w.advance_time(MINUTE).unwrap();
    assert!(w.food(freezer).unwrap().age_seconds > 0);
    assert_eq!(
        w.food(fridge).unwrap().age_seconds,
        w.food(freezer).unwrap().age_seconds + 124
    );
}

/// Raw water can spoil in modified data. Cool it for one minute, purify
/// it and reload. A stable drink keeps its physical age, without rot.
#[test]
fn a_chilled_water_batch_can_become_a_stable_drink() {
    let data = catalog(27);
    for (row, age) in [(".z", 0), (".f", 12), ("..", 120)] {
        let mut w = game(&data, row, true);
        w.enable_water_sources(2).unwrap();
        let mut copy = w.clone();
        let vessel = w.place_single_by_id(p(1), "cup").unwrap();
        let id = w
            .place_liquid(vessel, data.item_kind("water").unwrap(), 2)
            .unwrap();
        w.give_starting_item(data.item_kind("pur_tablets").unwrap())
            .unwrap();
        w.advance_time(MINUTE).unwrap();
        assert_eq!(w.food(vessel).unwrap().age_seconds, age);
        w.purify_water(vessel).unwrap();
        let after = w.food(vessel).unwrap();
        assert_eq!((after.id, after.portions, after.age_seconds), (id, 2, 62));
        assert_eq!(after.freshness, Freshness::Stable);
        copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(save(&w), save(&copy));
    }
}

/// A body on the ground uses the tile's temperature while the survivor
/// is away. Save partway through a second and compare a continuous hour.
#[test]
fn corpse_decay_uses_its_own_location_and_keeps_fractional_rot() {
    let data = catalog(27);
    for (row, age) in [("..", 7200), (".f", 744), (".z", 0), (".C", 1388)] {
        let fresh = || {
            let mut w = game(&data, row, true);
            w.enable_lifecycle(42).unwrap();
            w.enable_corpse_decay().unwrap();
            w.spawn_monster(p(1), "animal").unwrap();
            w
        };
        let mut w = fresh();
        assert_eq!(
            w.apply(crt_core::Action::Step(crt_core::Direction::East)),
            Outcome::Killed
        );
        let mut uninterrupted = w.clone();
        uninterrupted
            .advance_time(HOUR - w.elapsed_moves() as u32)
            .unwrap();
        assert_eq!(
            uninterrupted.corpses().next().unwrap().age_seconds,
            Some(age),
            "{row}"
        );
        w.advance_time(137).unwrap();
        w.enter_zone("away", Some(bare(&data, "..."))).unwrap();
        w.advance_time(29_789).unwrap();
        let mut resumed = fresh();
        resumed
            .restore_snapshot(&w.snapshot().unwrap(), |_| Ok(bare(&data, "...")))
            .unwrap();
        assert_eq!(save(&resumed), save(&w));
        resumed
            .advance_time(HOUR - w.elapsed_moves() as u32)
            .unwrap();
        resumed.enter_zone("valley", None).unwrap();
        assert_eq!(
            resumed.corpses().next(),
            uninterrupted.corpses().next(),
            "{row}"
        );
    }
}
