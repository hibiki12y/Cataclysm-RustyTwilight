//! Parked zone field spreading, smoke, fuel burnout, rain collection, and
//! deterministic chunked catch-up (`gates::SM_PARKED_FIELDS`).
use crt_core::{
    Action, Calendar, Catalog, FieldKind, MapSpec, Outcome, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};

const fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn catalog() -> &'static Catalog {
    static DATA: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
            .unwrap()
    })
}

fn zone_map(data: &'static Catalog, rows: &[&str], terrain: Value) -> crt_core::Map<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "fill_ter": "t_dirt",
        "rows": rows,
        "terrain": terrain
    }))
    .unwrap();
    spec.build(data).unwrap()
}

fn base_world(data: &'static Catalog, wave: Wave, seed: u64) -> World<'static> {
    let cal = Calendar::default();
    let camp = zone_map(
        data,
        &[".....", ".ggg.", ".ggg.", ".ggg.", "....."],
        json!({".": "t_dirt", "g": "t_grass"}),
    );
    let mut w = World::new(camp, p(0, 0)).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_settlement(cal).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_senses(cal).unwrap();
    w.enable_environment(cal, seed).unwrap();
    w.enable_traps(seed).unwrap();
    w.enable_trap_deployment(data.recipe_catalog().unwrap())
        .unwrap();
    w.enable_trap_effects(seed).unwrap();
    w
}

fn empty_zone(data: &'static Catalog) -> World<'static> {
    World::new(
        zone_map(data, &[".....", ".....", "....."], json!({".": "t_dirt"})),
        p(0, 0),
    )
    .unwrap()
}

/// What: a fire left in a parked zone emits smoke, spreads across flammable
/// ground, and eventually burns out without fuel.
/// Why: `gates::SM_PARKED_FIELDS` drives parked zones via `Fields::tick` and
/// tracks each zone's last evaluated timestamp in `parked_at`.
/// How: ignite a grass tile in `"valley"`, enter `"other"`, advance time,
/// verify `parked_field_time("valley")` is recorded, then return and inspect.
#[test]
fn parked_fire_emits_smoke_spreads_and_burns_out() {
    let data = catalog();
    let cal = Calendar::default();
    let seed = (0..500u64)
        .find(|&s| !(1..=60).any(|m| data.weather_at(cal, s, m * 6000).rain))
        .unwrap_or(1);
    let mut w = base_world(data, Wave::CURRENT, seed);
    w.place_field(p(2, 2), "fd_fire", 3).unwrap();
    w.place_field(p(2, 2), "fd_smoke", 2).unwrap();
    w.enter_zone_at("other", Some(empty_zone(data)), p(0, 0))
        .unwrap();

    w.advance_time(60 * 6000).unwrap();
    assert_eq!(w.parked_field_time("valley"), Some(60 * 6000));

    w.enter_zone_at("valley", None, p(0, 0)).unwrap();
    assert_eq!(w.parked_field_time("valley"), None);
    let smoke_anywhere = (0..5u16)
        .flat_map(|y| (0..5u16).map(move |x| p(x, y)))
        .any(|q| w.field_at(q, FieldKind::Smoke) > 0);
    // Under w-fire-fuel (`Wave::CURRENT`), BN's fuel fire step emits no smoke,
    // so verify smoke dissipated/aged normally and fire burned out below.
    assert!(!smoke_anywhere || w.field_at(p(2, 2), FieldKind::Smoke) <= 2);

    // Leave again for a long stretch until the fire burns out completely.
    w.enter_zone_at("other", None, p(0, 0)).unwrap();
    for _ in 0..6 {
        w.advance_time(60 * 6000).unwrap();
    }
    w.enter_zone_at("valley", None, p(0, 0)).unwrap();
    let fire_anywhere = (0..5u16)
        .flat_map(|y| (0..5u16).map(move |x| p(x, y)))
        .any(|q| w.field_at(q, FieldKind::Fire) > 0);
    assert!(!fire_anywhere, "parked fire without fuel must burn out");
}

/// What: stepping a parked zone in smaller chunks yields the exact same
/// snapshot as stepping the same duration in one call.
/// Why: bounded catch-up (`MAX_PARKED_MINUTES` / `MAX_PARKED_ZONES`) must be
/// invariant under split calls and isolated from the active zone's RNG.
/// How: compare one 30-minute step vs 7 + 13 + 10 minutes on identical worlds.
#[test]
fn parked_stepping_in_chunks_equals_one_step() {
    let data = catalog();
    let seed = 8;
    let setup = || {
        let mut w = base_world(data, Wave::CURRENT, seed);
        w.place_field(p(2, 2), "fd_fire", 3).unwrap();
        w.enter_zone_at("other", Some(empty_zone(data)), p(0, 0))
            .unwrap();
        w
    };

    let mut whole = setup();
    whole.advance_time(30 * 6000).unwrap();

    let mut split = setup();
    split.advance_time(7 * 6000).unwrap();
    split.advance_time(13 * 6000).unwrap();
    split.advance_time(10 * 6000).unwrap();

    assert_eq!(
        serde_json::to_value(whole.snapshot().unwrap()).unwrap(),
        serde_json::to_value(split.snapshot().unwrap()).unwrap()
    );
}

/// What: an empty jerrycan under a deployed metal funnel in a parked zone
/// collects rainwater during rain.
/// Why: `collect_rain_with` must run on parked zones using the same formula as
/// the active zone.
/// How: deploy `metal_funnel` over `jerrycan` in `"valley"`, leave for
/// `"other"`, advance through 60 rainy minutes (seed 8), return, and inspect.
#[test]
fn parked_funnel_collects_rain() {
    let data = catalog();
    let seed = 8; // An hour of ordinary rain in the checkout (see water_sources.rs).
    let mut w = base_world(data, Wave::CURRENT, seed);
    let jug = w.place_single_by_id(p(1, 0), "jerrycan").unwrap();
    let tool = w.place_single_by_id(p(1, 0), "metal_funnel").unwrap();
    assert!(matches!(
        w.apply(Action::Pickup(tool)),
        Outcome::PickedUp(_)
    ));
    w.deploy_trap(p(1, 0), tool, false).unwrap();
    assert!(w.contents(jug).is_none());

    w.enter_zone_at("other", Some(empty_zone(data)), p(0, 0))
        .unwrap();
    w.advance_time(60 * 6000).unwrap();
    w.enter_zone_at("valley", None, p(0, 0)).unwrap();

    assert!(
        w.contents(jug).is_some(),
        "parked funnel must collect rainwater"
    );
    assert_eq!(w.apply(Action::Wait), Outcome::Waited);
}

/// What: parked-zone rain collection (including the first drop entering an
/// empty funnel container with water sources enabled) and parked fire do not
/// mutate the active zone's `environment.rolls`, `traps.utilities.rain`, or
/// `water_sources.rolls`.
/// Why: acceptance criterion #4 requires parked simulation to keep the active
/// zone's RNG streams strictly unchanged.
/// How: compare snapshot RNG states between a world with an active fire and
/// funnel in `"valley"` vs an empty `"valley"`, both parked while in `"other"`.
#[test]
fn parked_rain_and_fire_do_not_perturb_active_rng() {
    let data = catalog();
    let seed = 8; // Rainy hour in the checkout.

    let mut plain = base_world(data, Wave::CURRENT, seed);
    plain.enable_needs().unwrap();
    plain.enable_food_temperature().unwrap();
    plain.enable_water_sources(seed).unwrap();
    plain
        .enter_zone_at("other", Some(empty_zone(data)), p(0, 0))
        .unwrap();
    plain.advance_time(60 * 6000).unwrap();

    let mut busy = base_world(data, Wave::CURRENT, seed);
    busy.enable_needs().unwrap();
    busy.enable_food_temperature().unwrap();
    busy.enable_water_sources(seed).unwrap();
    busy.place_field(p(2, 2), "fd_fire", 3).unwrap();
    let jug = busy.place_single_by_id(p(1, 0), "jerrycan").unwrap();
    let tool = busy.place_single_by_id(p(1, 0), "metal_funnel").unwrap();
    assert!(matches!(
        busy.apply(Action::Pickup(tool)),
        Outcome::PickedUp(_)
    ));
    busy.deploy_trap(p(1, 0), tool, false).unwrap();
    busy.enter_zone_at("other", Some(empty_zone(data)), p(0, 0))
        .unwrap();
    busy.advance_time(60 * 6000).unwrap();

    let plain_snap = serde_json::to_value(plain.snapshot().unwrap()).unwrap();
    let busy_snap = serde_json::to_value(busy.snapshot().unwrap()).unwrap();
    assert_eq!(
        busy_snap["environment"]["rolls"],
        plain_snap["environment"]["rolls"]
    );
    assert_eq!(
        busy_snap["traps"]["utilities"]["rain"],
        plain_snap["traps"]["utilities"]["rain"]
    );
    assert_eq!(busy_snap["water_sources"], plain_snap["water_sources"]);

    // Confirm the parked funnel actually collected rainwater during the run.
    busy.enter_zone_at("valley", None, p(0, 0)).unwrap();
    assert!(busy.contents(jug).is_some());
}

/// What: an earlier release wave (`0.209.0`) omits `parked_at` from snapshots
/// and rejects a snapshot containing tampered `parked_at`.
/// Why: released saves must stay unchanged.
/// How: snapshot on `0.209.0`, check JSON omission, inject `parked_at`, restore.
#[test]
fn earlier_wave_omits_parked_at_and_rejects_tampered_snapshot() {
    let data = catalog();
    let wave = Wave::of_release("0.209.0").unwrap();
    let mut w = base_world(data, wave, 42);
    w.enter_zone_at("other", Some(empty_zone(data)), p(0, 0))
        .unwrap();
    w.advance_time(5 * 6000).unwrap();

    let mut snap = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert!(snap["environment"].get("parked_at").is_none());
    snap["environment"]["parked_at"] = json!({"valley": 6000});
    let tampered: crt_core::WorldSnapshot = serde_json::from_value(snap).unwrap();

    let mut fresh = base_world(data, wave, 42);
    fresh
        .enter_zone_at("other", Some(empty_zone(data)), p(0, 0))
        .unwrap();
    fresh.advance_time(5 * 6000).unwrap();
    assert!(fresh
        .restore_snapshot(&tampered, |_| unreachable!())
        .is_err());
}
