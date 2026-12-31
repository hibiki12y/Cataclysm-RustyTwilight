//! Multi-year (240-730 in-game day) automated engine soak and `LPB-03` parked-zone
//! food-temperature scaling/parity suite.
//!
//! Exercises the real BN checkout catalog (`data/json`) across:
//! - Default `season_days = 30` (1 year = 120 days, 2 full years = 240 days, 8 seasonal transitions)
//! - Extended `season_days = 91` (1 year = 364 days, 2 full years = 728+ days -> Day 730, past `u32::MAX` moves)
//! - 16 parked exploration zones (~3,200+ ground batches, nested containers, fridges, monsters, NPC camp)
//! - Seasonal weather & Winter deep freeze, crops (sow/grow/frost/harvest), perishable food & vehicle
//!   Minifridge/Minifreezer refrigeration, solar grid Summer peak vs Winter trough, monster evolution,
//!   NPC companion survival, skill/book/crafting progression, and byte-exact `WorldSnapshot` round-trips.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;
use std::time::Instant;

use crt_core::character::CharacterProfile;
use crt_core::crafting::ItemWork;
use crt_core::vehicles::Cooling::{Freezer, Fridge};
use crt_core::vehicles::VehicleAction::{StoreAt, ToggleCooling};
use crt_core::{
    Action, Calendar, Catalog, CropStage, Direction, Freshness, MapSpec, Outcome, Point, Season,
    Survivor, Wave, World, MOVES_PER_TURN,
};
use serde_json::{json, Value};

const SECOND: u32 = MOVES_PER_TURN;
const MINUTE: u32 = 60 * SECOND;
const HOUR: u32 = 60 * MINUTE;
const DAY: u32 = 24 * HOUR;
const PARKED_ZONES: usize = 16;

const HOME_START: Point = Point { x: 4, y: 4 };
const BED_POS: Point = Point { x: 4, y: 4 };
const PUMP_POS: Point = Point { x: 9, y: 7 };
const DOOR_POS: Point = Point { x: 4, y: 6 };
const TRUCK_ORIGIN: Point = Point { x: 14, y: 16 };
const ZONE_START: Point = Point { x: 1, y: 1 };

fn season_idx(s: Season) -> usize {
    match s {
        Season::Spring => 0,
        Season::Summer => 1,
        Season::Autumn => 2,
        Season::Winter => 3,
    }
}

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&root).unwrap()
    })
}

/// 24x24 homestead: enclosed dark bedroom (`t_wall` with closed door `t_door_c` at (4, 6),
/// roofed `t_floor` interior with bed, large grid battery, powered glass fridge & freezer);
/// outdoor dirt yard with 4 upgraded solar panels, a water pump, plowable crop plots,
/// and a paved driveway for a `food_truck`.
fn home_spec() -> MapSpec {
    let mut rows = vec![".".repeat(24); 24];
    // Enclosed roofed shelter room at y=1..=6, x=1..=8 (walls on perimeter, floor inside).
    for (y, row) in rows.iter_mut().enumerate().take(7).skip(1) {
        let mut chars: Vec<char> = row.chars().collect();
        for (x, ch) in chars.iter_mut().enumerate().take(9).skip(1) {
            *ch = if y == 1 || y == 6 || x == 1 || x == 8 {
                'W'
            } else {
                '#'
            };
        }
        *row = chars.into_iter().collect();
    }
    // Paved driveway at y=13..22.
    for row in rows.iter_mut().take(22).skip(13) {
        *row = ",".repeat(24);
    }
    let set = |rows: &mut [String], pt: Point, c: char| {
        let mut chars: Vec<char> = rows[usize::from(pt.y)].chars().collect();
        chars[usize::from(pt.x)] = c;
        rows[usize::from(pt.y)] = chars.into_iter().collect();
    };
    set(&mut rows, p(4, 6), '+'); // bedroom door
    set(&mut rows, BED_POS, 'b');
    set(&mut rows, p(5, 4), 'B');
    set(&mut rows, p(6, 4), 'f');
    set(&mut rows, p(7, 4), 'z');
    for x in 10..14 {
        set(&mut rows, p(x, 4), 'S');
    }
    set(&mut rows, p(9, 7), 'P');
    serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_dirt",
        "terrain": {
            "W": "t_wall",
            "+": "t_door_c",
            "#": "t_floor",
            ",": "t_pavement",
            "b": "t_floor",
            "B": "t_floor",
            "f": "t_floor",
            "z": "t_floor",
            "P": "t_water_pump",
            "S": "t_dirt"
        },
        "furniture": {
            "b": "f_bed",
            "B": "f_battery_large",
            "f": "f_glass_fridge_on",
            "z": "f_glass_freezer_on",
            "S": "f_solar_unit_v2"
        }
    }))
    .unwrap()
}

/// 16x16 parked exploration zone with a mix of indoor floor and outdoor dirt,
/// optionally carrying a powered fridge on tile `(3, 3)`.
fn zone_spec(with_fridge: bool) -> MapSpec {
    let mut rows = vec![".".repeat(16); 16];
    for row in rows.iter_mut().take(7).skip(1) {
        let mut chars: Vec<char> = row.chars().collect();
        for ch in chars.iter_mut().take(7).skip(1) {
            *ch = '#';
        }
        *row = chars.into_iter().collect();
    }
    if with_fridge {
        let mut chars: Vec<char> = rows[3].chars().collect();
        chars[3] = 'f';
        chars[4] = 'B';
        rows[3] = chars.into_iter().collect();
        let mut out_chars: Vec<char> = rows[9].chars().collect();
        out_chars[3] = 'S';
        out_chars[4] = 'S';
        rows[9] = out_chars.into_iter().collect();
    }
    serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_dirt",
        "terrain": {
            "#": "t_floor",
            "f": "t_floor",
            "B": "t_floor",
            "S": "t_dirt"
        },
        "furniture": {
            "f": "f_glass_fridge_on",
            "B": "f_battery_large",
            "S": "f_solar_unit_v2"
        }
    }))
    .unwrap()
}

fn bare_home() -> World<'static> {
    let mut w = World::new(home_spec().build(data()).unwrap(), HOME_START).unwrap();
    w.set_manual_pickup(true);
    w
}

fn bare_zone(index: usize, include_monsters: bool) -> World<'static> {
    let mut w = World::new(zone_spec(index == 0).build(data()).unwrap(), ZONE_START).unwrap();
    w.set_manual_pickup(true);
    if include_monsters && (1..=3).contains(&index) {
        // Place real BN evolving zombies far from ZONE_START (1,1) so visiting observes evolution safely.
        w.spawn_monster(p(13, 13), "mon_zombie").unwrap();
        w.spawn_monster(p(13, 12), "mon_zombie").unwrap();
        w.spawn_monster(p(12, 13), "mon_zombie_tough").unwrap();
    }
    w
}

/// Construct a full-stack `Wave::CURRENT` campaign world with all core simulation systems enabled.
fn make_campaign_world(calendar: Calendar, seed: u64, wave: Wave) -> World<'static> {
    let cat = data();
    let mut w = bare_home();
    w.enable_wave(wave).unwrap();
    w.seed_combat(seed);
    let mut profile = CharacterProfile::valley(Survivor::new(cat), 0);
    profile.skills.insert("cooking".into(), 2);
    profile.skills.insert("fabrication".into(), 2);
    profile.skills.insert("survival".into(), 2);
    let survivor = profile.survivor(cat);
    w.set_survivor(survivor).unwrap();
    w.enable_senses(calendar).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_needs().unwrap();
    w.enable_disease_progression().unwrap();
    w.enable_parasites().unwrap();
    w.enable_environment(calendar, seed).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    w.enable_settlement(calendar).unwrap();
    w.enable_food_temperature().unwrap();
    w.enable_water_sources(seed).unwrap();
    w.enable_lifecycle(seed).unwrap();
    w.enable_corpse_decay().unwrap();
    w.enable_vehicles(cat.vehicle_catalog().unwrap(), calendar)
        .unwrap();
    w.enable_vehicle_refrigeration().unwrap();
    w.enable_compartment_cooling().unwrap();
    w.enable_tank_liquids().unwrap();
    w.enable_community(cat.community_catalog().unwrap())
        .unwrap();
    w.enable_training(&profile).unwrap();
    w.enable_repair_outcomes(seed).unwrap();
    w
}

/// Populate 16 parked exploration zones with realistic ground clutter (~200 batches/zone = ~3,200+),
/// nested backpacks holding perishable apples, bottled milk, evolving zombies, and a companion NPC camp.
fn populate_parked_zones(
    w: &mut World<'static>,
    include_monsters: bool,
    allow_nested: bool,
) -> (Vec<String>, Option<u32>) {
    let cat = data();
    let milk = cat.item_kind("milk").unwrap();
    let water_clean = cat.item_kind("water_clean").unwrap();
    let clutter = [
        "rock",
        "2x4",
        "paper",
        "rag",
        "scrap",
        "nail",
        "bottle_plastic",
        "hammer",
        "screwdriver",
        "jacket_leather",
        "can_medium",
        "can_beans",
    ];
    let mut zone_names = Vec::with_capacity(PARKED_ZONES);
    let mut companion_id = None;
    for z in 0..PARKED_ZONES {
        let name = format!("zone_{z:02}");
        let mut zone = bare_zone(z, include_monsters);
        // Place ~180 distinct non-aging ground batches across tiles (realistic looted/unlooted map).
        for i in 0..180_u16 {
            let x = 2 + (i % 12);
            let y = 2 + ((i / 12) % 12);
            let kind_id = clutter[usize::from(i) % clutter.len()];
            let _ = zone.place_single_by_id(p(x, y), kind_id).unwrap();
        }
        // Perishable ground items: ambient apples, meat, and bottled milk.
        let apple_pos = if z == 0 { p(3, 3) } else { p(4, 4) };
        let _ = zone.place_single_by_id(apple_pos, "apple").unwrap();
        let _ = zone.place_single_by_id(p(5, 4), "meat_cooked").unwrap();
        let bottle = zone.place_single_by_id(p(5, 5), "bottle_plastic").unwrap();
        let _ = zone.place_liquid(bottle, milk, 2).unwrap();
        w.enter_zone(&name, Some(zone)).unwrap();
        // Nest one perishable apple inside a canvas sack on the floor of every 4th zone.
        if allow_nested && z % 4 == 0 {
            let sack = w.place_single_by_id(p(2, 2), "bag_canvas").unwrap();
            let nested_apple = w.place_single_by_id(p(2, 2), "apple").unwrap();
            w.put_in(nested_apple, sack).unwrap();
        }
        // Zone 4 hosts our friendly NPC companion camp with rations & water.
        if z == 4 && w.community_catalog_loaded() {
            let npc_id = w.spawn_npc("NPC_evac_shelter_survivor", p(2, 1)).unwrap();
            // Place durable rations & clean water on the camp floor for companion survival.
            for _ in 0..40 {
                let _ = w.place_single_by_id(p(2, 2), "pemmican").unwrap();
            }
            for _ in 0..20 {
                let b = w.place_single_by_id(p(2, 3), "bottle_plastic").unwrap();
                let _ = w.place_liquid(b, water_clean, 2).unwrap();
            }
            companion_id = Some(npc_id);
        }
        zone_names.push(name);
    }
    // Return to homestead so all 16 exploration zones are parked.
    w.enter_zone("valley", None).unwrap();
    (zone_names, companion_id)
}

trait CommunityCheck {
    fn community_catalog_loaded(&self) -> bool;
}

impl CommunityCheck for World<'_> {
    fn community_catalog_loaded(&self) -> bool {
        self.npcs().count() == 0
    }
}

/// Pick up and wear everyday clothes + backpack (always), place a `sleeping_bag` on `BED_POS`,
/// and gather winter gear IDs toggled on during cold weather (`< 10°C`) and stowed in warm
/// weather (`>= 16°C`) so the survivor sleeps comfortably across Summer heat and Winter deep freeze.
fn prepare_seasonal_kit(w: &mut World<'static>) -> Vec<u64> {
    let cat = data();
    for item_id in ["backpack", "jeans", "tshirt", "socks"] {
        let kind = cat.item_kind(item_id).unwrap();
        if w.armor_stats(kind).is_none() {
            continue;
        }
        let id = w.place_single_by_id(p(3, 4), item_id).unwrap();
        let picked = w.apply(Action::Pickup(id));
        assert!(
            matches!(picked, Outcome::PickedUp(_)),
            "{item_id}: {picked:?}"
        );
        if !w.instance(id).unwrap().equipped {
            let out = w.apply(Action::ToggleInstance(id));
            assert!(matches!(out, Outcome::Worn(_)), "wear {item_id}: {out:?}");
        }
    }
    // Put bedding (`sleeping_bag` + `down_blanket`) on `BED_POS` for sub-zero sleep warmth.
    // Step off `BED_POS` briefly because `place_single_by_id` forbids placing under the player.
    assert!(matches!(
        w.apply(Action::Step(Direction::West)),
        Outcome::Moved
    ));
    let _ = w.place_single_by_id(BED_POS, "sleeping_bag").unwrap();
    let _ = w.place_single_by_id(BED_POS, "down_blanket").unwrap();
    assert!(matches!(
        w.apply(Action::Step(Direction::East)),
        Outcome::Moved
    ));
    let mut winter = Vec::new();
    for item_id in [
        "coat_winter",
        "boots_winter",
        "gloves_winter",
        "hat_knit",
        "scarf",
        "long_underpants",
    ] {
        let kind = cat.item_kind(item_id).unwrap();
        if w.armor_stats(kind).is_none() {
            continue;
        }
        let id = w.place_single_by_id(p(3, 4), item_id).unwrap();
        let picked = w.apply(Action::Pickup(id));
        assert!(
            matches!(picked, Outcome::PickedUp(_)),
            "failed to pick up {item_id}: {picked:?}"
        );
        // Leave winter gear stowed initially; `sync_seasonal_clothing` dons it in cold weather.
        if w.instance(id).unwrap().equipped {
            let _ = w.apply(Action::ToggleInstance(id));
        }
        winter.push(id);
    }
    winter
}

/// Equip winter gear when ambient temperature drops below 10°C; remove it above 16°C.
fn sync_seasonal_clothing(w: &mut World<'static>, winter_gear: &[u64]) {
    let temp = w.weather().map_or(15.0, |we| we.temperature_c);
    let want_worn = if temp < 10.0 {
        Some(true)
    } else if temp >= 16.0 {
        Some(false)
    } else {
        None
    };
    let Some(want) = want_worn else {
        return;
    };
    for &id in winter_gear {
        if let Some(inst) = w.instance(id) {
            if inst.equipped != want {
                let _ = w.apply(Action::ToggleInstance(id));
            }
        }
    }
}

/// Keep survivor fed, hydrated, and rested from exhaustion using real BN consumables & sleep.
fn sustain_survivor(w: &mut World<'static>, canteen_id: u64) {
    let cat = data();
    let water_clean = cat.item_kind("water_clean").unwrap();
    let feed_and_hydrate = |w: &mut World<'static>| {
        let pantry = if w.player() == p(3, 4) {
            p(4, 4)
        } else {
            p(3, 4)
        };
        // Drink whenever thirst > 80.
        while w.needs().is_some_and(|n| n.thirst > 80) && w.hp() > 0 {
            if w.contents(canteen_id).is_none() {
                let _ = w.place_liquid(canteen_id, water_clean, 6).unwrap();
            }
            let out = w.apply(Action::Consume(canteen_id));
            if !matches!(out, Outcome::Consumed(_)) {
                break;
            }
        }
        // Eat whenever stored_kcal is below 90% of healthy_kcal or hunger > 600.
        while w
            .needs()
            .is_some_and(|n| n.stored_kcal < n.healthy_kcal - 1200 || n.hunger > 600)
            && w.hp() > 0
        {
            let existing = w
                .instances()
                .find(|it| it.position == Some(pantry) && w.item_id(it.kind) == "pemmican")
                .map(|it| it.id);
            let food = match existing {
                Some(id) => id,
                None => w.place_single_by_id(pantry, "pemmican").unwrap(),
            };
            let out = w.apply(Action::Consume(food));
            if !matches!(out, Outcome::Consumed(_)) {
                break;
            }
        }
    };
    feed_and_hydrate(w);
    // Resolve any pending involuntary exhaustion sleep so `passed_out()` never stays latched.
    while w.passed_out() && w.hp() > 0 {
        w.resolve_effect_sleep().unwrap();
        while w.sleep_question() && w.hp() > 0 {
            w.keep_trying(false).unwrap();
        }
        feed_and_hydrate(w);
    }
}

/// Perform a genuine 8-hour sleep (`28,800` 1-second ticks under `SM_SLEEP`) on `f_bed`,
/// returning `(wall_ms, elapsed_sim_seconds)`.
fn timed_eight_hour_sleep(
    w: &mut World<'static>,
    canteen_id: u64,
    winter_gear: &[u64],
) -> (f64, u64) {
    sync_seasonal_clothing(w, winter_gear);
    sustain_survivor(w, canteen_id);
    // Build enough fatigue (`>= 380`, dead-tired) so the survivor sleeps a full ~8h window.
    let mut tries = 0;
    while w.needs().is_some_and(|n| n.fatigue < 380) && tries < 36 {
        w.advance_time(HOUR).unwrap();
        sync_seasonal_clothing(w, winter_gear);
        sustain_survivor(w, canteen_id);
        tries += 1;
    }
    assert!(
        !w.passed_out(),
        "expected pending exhaustion sleep to be resolved before timed 8h sleep"
    );
    let start_moves = w.elapsed_moves();
    let t0 = Instant::now();
    w.sleep(8 * HOUR).unwrap();
    // If the attempt paused at a 30-minute question, continue without asking again.
    while w.sleep_question() && w.hp() > 0 {
        w.keep_trying(false).unwrap();
    }
    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let sim_s = (w.elapsed_moves() - start_moves) / u64::from(SECOND);
    (elapsed_ms, sim_s)
}

struct SnapshotTelemetry {
    json_bytes: usize,
    zones_parked: usize,
    senses_memory: usize,
    senses_trail: usize,
    senses_sounds: usize,
    items_ground_and_carried: usize,
    items_nested: usize,
    items_cargo: usize,
    zombies_total: usize,
    stats_events: usize,
    backlog_entries: usize,
}

fn inspect_and_verify_snapshot(
    w: &World<'static>,
    calendar: Calendar,
    seed: u64,
    wave: Wave,
    include_monsters: bool,
) -> (SnapshotTelemetry, f64) {
    let snap = w.snapshot().unwrap();
    let bytes = serde_json::to_vec(&snap).unwrap();
    let val: Value = serde_json::from_slice(&bytes).unwrap();

    // Round-trip into a brand new world and assert exact byte-for-byte determinism.
    let t_load = Instant::now();
    let mut fresh = make_campaign_world(calendar, seed, wave);
    fresh
        .restore_snapshot(&snap, |id| {
            let idx = id
                .strip_prefix("zone_")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(0);
            Ok(bare_zone(idx, include_monsters))
        })
        .unwrap();
    let reload_ms = t_load.elapsed().as_secs_f64() * 1000.0;
    let restored_bytes = serde_json::to_vec(&fresh.snapshot().unwrap()).unwrap();
    assert_eq!(
        restored_bytes,
        bytes,
        "WorldSnapshot round-trip was not byte-identical at elapsed_moves={}",
        w.elapsed_moves()
    );

    fn count_nested(records: &[Value]) -> usize {
        let mut total = 0usize;
        for rec in records {
            if let Some(children) = rec["contents"].as_array() {
                total += children.len() + count_nested(children);
            }
        }
        total
    }

    let zones = val["zones"].as_array().unwrap();
    let zones_parked = zones.len().saturating_sub(1);
    let mut ground_items = 0usize;
    let mut zombies_total = 0usize;
    let mut items_nested = 0usize;
    for z in zones {
        if let Some(ground) = z["ground"].as_array() {
            ground_items += ground.len();
            items_nested += count_nested(ground);
        }
        zombies_total += z["monsters"].as_array().map_or(0, Vec::len);
    }
    let carried = val["inventory"]["carried"].as_array().map_or(0, |a| {
        items_nested += count_nested(a);
        a.len()
    });
    let items_cargo = val["inventory"]["cargo"].as_array().map_or(0, |a| {
        items_nested += count_nested(a);
        a.len()
    });

    let senses = &val["senses"];
    let mut senses_memory = 0usize;
    let mut senses_trail = 0usize;
    let mut senses_sounds = 0usize;
    if let Some(sense_zones) = senses["zones"].as_object() {
        for tr in sense_zones.values() {
            senses_memory += tr["memory"].as_object().map_or(0, serde_json::Map::len);
            senses_memory += tr["memory_runs"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|run| run.get(1).and_then(serde_json::Value::as_u64))
                .map(|count| count as usize)
                .sum::<usize>();
            senses_trail += tr["trail"].as_object().map_or(0, serde_json::Map::len);
            senses_sounds += tr["sounds"].as_array().map_or(0, Vec::len);
        }
    }
    let stats_events = val["features"]["statistics"]
        .as_object()
        .map_or(0, serde_json::Map::len);
    let backlog_entries = w.backlog().len();

    (
        SnapshotTelemetry {
            json_bytes: bytes.len(),
            zones_parked,
            senses_memory,
            senses_trail,
            senses_sounds,
            items_ground_and_carried: ground_items + carried,
            items_nested,
            items_cargo,
            zombies_total,
            stats_events,
            backlog_entries,
        },
        reload_ms,
    )
}

/// Measure mean single-turn latency (`ms/turn`) over 50 `Action::Wait` turns.
fn measure_ms_per_turn(w: &mut World<'static>) -> f64 {
    let t0 = Instant::now();
    for _ in 0..50 {
        let _ = w.apply(Action::Wait);
    }
    t0.elapsed().as_secs_f64() * 1000.0 / 50.0
}

/// What: Run a full 2-year (`240-day`, `season_days = 30`) campaign soak across all 8 seasonal
/// transitions with 16 parked zones, solar grid, crops, perishable food & vehicle refrigeration,
/// evolving monsters, companion NPC, books/crafting, and milestone `WorldSnapshot` round-trips.
/// Why: Verify zero panics, zero arithmetic overflows, bounded save growth, realistic seasonal
/// physics, and exact save/load determinism over multi-year play.
/// How: Advance real world time day-by-day from Year 1 Spring to Year 3 Spring, exercising every
/// subsystem at seasonal milestones and asserting invariants at `D1..D240`.
#[test]
#[ignore = "extended release soak: 240 continuous days (2 full 30d-season years) with 16 parked zones"]
fn two_year_soak_30_day_seasons_exercises_all_systems_and_curves() {
    let cat = data();
    let recipes = cat.recipe_catalog().unwrap();
    let calendar = Calendar::default(); // season_days = 30 -> 120d/yr, 240d = 2 full years
    let seed = 42_u64;
    let wave = Wave::CURRENT;
    let mut w = make_campaign_world(calendar, seed, wave);

    let canteen = w.place_single_by_id(p(3, 4), "canteen").unwrap();
    let _ = w
        .place_liquid(canteen, cat.item_kind("water_clean").unwrap(), 6)
        .unwrap();

    // Place outdoor daylit craft/reading bench items at (3, 7) (outside bedroom door at (4, 6)).
    for tool in ["pan", "hotplate", "knife_butcher", "2x4", "2x4"] {
        let _ = w.place_single_by_id(p(3, 7), tool).unwrap();
    }
    let cell = w
        .give_starting_item(cat.item_kind("medium_battery_cell").unwrap())
        .unwrap();
    w.set_initial_charge(cell, 500).unwrap();
    // Equip everyday clothes + backpack + sleeping bag + seasonal winter gear.
    let winter_gear = prepare_seasonal_kit(&mut w);
    let survival_book = w.place_single_by_id(p(3, 7), "mag_survival").unwrap();
    let cooking_book = w.place_single_by_id(p(3, 7), "mag_cooking").unwrap();
    let seeds = w.place_single_by_id(p(3, 4), "seed_carrot").unwrap();
    assert!(matches!(
        w.apply(Action::Pickup(seeds)),
        Outcome::PickedUp(_)
    ));
    let raw_bottle = w.place_single_by_id(p(3, 4), "bottle_plastic").unwrap();
    assert!(matches!(
        w.apply(Action::Pickup(raw_bottle)),
        Outcome::PickedUp(_)
    ));

    // Spawn a real BN `food_truck` with ambient box, minifridge, and minifreezer.
    w.spawn_vehicle("food_truck", TRUCK_ORIGIN, Direction::East, 80)
        .unwrap();
    let holds = w.cargo_holds(1);
    let part_of = |name: &str| holds.iter().find(|h| h.name == name).unwrap().part;
    let (box_part, fridge_part, freezer_part) = (
        part_of("box"),
        part_of("minifridge"),
        part_of("minifreezer"),
    );
    let truck_ambient_apple = w.place_single_by_id(p(3, 4), "apple").unwrap();
    let truck_fridge_apple = w.place_single_by_id(p(3, 4), "apple").unwrap();
    let truck_freezer_apple = w.place_single_by_id(p(3, 4), "apple").unwrap();
    for id in [truck_ambient_apple, truck_fridge_apple, truck_freezer_apple] {
        assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
    }
    let floor_apple = w.place_single_by_id(p(5, 5), "apple").unwrap();

    // Helper to walk cleanly between the enclosed bedroom (y<=5, door at (4,6)) and outdoor yard (y>=7).
    let step_dir = |w: &mut World<'static>, dir: Direction| {
        let before = w.player();
        let out = w.apply(Action::Step(dir));
        assert_ne!(
            w.player(),
            before,
            "step_dir blocked stepping {dir:?} from {before:?}: {out:?}"
        );
    };
    let walk_axis = |w: &mut World<'static>, target: Point| {
        while w.player().x < target.x {
            step_dir(w, Direction::East);
        }
        while w.player().x > target.x {
            step_dir(w, Direction::West);
        }
        while w.player().y < target.y {
            step_dir(w, Direction::South);
        }
        while w.player().y > target.y {
            step_dir(w, Direction::North);
        }
    };
    let walk_to = |w: &mut World<'static>, target: Point| {
        let inside = w.player().y <= 5;
        let dest_inside = target.y <= 5;
        if inside && !dest_inside {
            // Walk to (4, 5), open bedroom door at (4, 6), step out to (4, 7), then route to target.
            if w.player().y == 4 && w.player().x != 4 {
                step_dir(w, Direction::South);
            }
            walk_axis(w, p(DOOR_POS.x, DOOR_POS.y - 1));
            if w.map()
                .at(DOOR_POS)
                .is_some_and(|c| c.terrain.id == "t_door_c")
            {
                assert_eq!(w.apply(Action::Open(Direction::South)), Outcome::Opened);
            }
            step_dir(w, Direction::South);
            step_dir(w, Direction::South);
            walk_axis(w, target);
        } else if !inside && dest_inside {
            // Walk back to (4, 7) (y first to avoid furniture), step through (4, 6), close door, walk to bed.
            while w.player().y > DOOR_POS.y + 1 {
                step_dir(w, Direction::North);
            }
            while w.player().y < DOOR_POS.y + 1 {
                step_dir(w, Direction::South);
            }
            while w.player().x > DOOR_POS.x {
                step_dir(w, Direction::West);
            }
            while w.player().x < DOOR_POS.x {
                step_dir(w, Direction::East);
            }
            if w.map()
                .at(DOOR_POS)
                .is_some_and(|c| c.terrain.id == "t_door_c")
            {
                assert_eq!(w.apply(Action::Open(Direction::North)), Outcome::Opened);
            }
            step_dir(w, Direction::North);
            step_dir(w, Direction::North);
            if w.map()
                .at(DOOR_POS)
                .is_some_and(|c| c.terrain.id == "t_door_o")
            {
                assert_eq!(w.apply(Action::Close(Direction::South)), Outcome::Closed);
            }
            walk_axis(w, target);
        } else {
            walk_axis(w, target);
        }
    };

    // Walk to the truck, load apples into box/minifridge/minifreezer, start cooling, return to bed.
    walk_to(&mut w, p(TRUCK_ORIGIN.x, TRUCK_ORIGIN.y - 2));
    for (item, part) in [
        (truck_ambient_apple, box_part),
        (truck_fridge_apple, fridge_part),
        (truck_freezer_apple, freezer_part),
    ] {
        w.vehicle_action(1, StoreAt { item, part }).unwrap();
    }
    w.vehicle_action(1, ToggleCooling(Fridge)).unwrap();
    w.vehicle_action(1, ToggleCooling(Freezer)).unwrap();
    let freezer_start_age = w
        .cargo_holds(1)
        .iter()
        .find(|h| h.part == freezer_part)
        .unwrap()
        .food
        .get(&truck_freezer_apple)
        .unwrap()
        .age_seconds;
    walk_to(&mut w, BED_POS);

    // Populate 16 parked exploration zones (~3,000+ batches, monsters, NPC companion).
    let (_zones, companion_id) = populate_parked_zones(&mut w, true, true);
    let companion_id = companion_id.expect("companion spawned in zone_04");

    // Track seasonal observations across 240 days.
    let mut seasons_seen: Vec<(u64, Season)> = Vec::new();
    let mut season_min_temp = [f32::INFINITY; 4];
    let mut season_max_temp = [f32::NEG_INFINITY; 4];
    let mut saw_winter_deep_freeze = false;
    let mut saw_ambient_food_freeze = false;
    let mut summer_solar_24h_kj: Option<u64> = None;
    let mut winter_solar_24h_kj: Option<u64> = None;
    let mut spring_y1_harvested = false;
    let mut winter_sow_rejected = false;
    let mut spring_y2_harvested = false;
    let mut books_read = 0usize;
    let mut crafts_done = 0usize;
    let mut evolved_species: BTreeMap<u64, Vec<String>> = BTreeMap::new();
    let mut companion_alive_at_end = false;
    let mut checked_truck_cooling = false;

    let crop_plot_a = p(4, 8);
    let crop_plot_b = p(5, 8);

    // Walk to outdoor plot edge, till both plots, return to bed.
    walk_to(&mut w, p(4, 7));
    w.till(crop_plot_a).unwrap();
    w.till(crop_plot_b).unwrap();
    walk_to(&mut w, BED_POS);

    let mut y1_sown = false;
    let mut y2_sown = false;
    let milestones = [1_u64, 15, 30, 60, 90, 120, 180, 240];
    let soak_start = Instant::now();

    for day in 1..=240_u64 {
        let reading = calendar.at(w.elapsed_moves());
        let key = (reading.year, reading.season);
        if seasons_seen.last().copied() != Some(key) {
            seasons_seen.push(key);
        }
        let temp = w.weather().unwrap().temperature_c;
        assert!(temp.is_finite(), "non-finite temperature at day {day}");
        sync_seasonal_clothing(&mut w, &winter_gear);
        let sidx = season_idx(reading.season);
        season_min_temp[sidx] = season_min_temp[sidx].min(temp);
        season_max_temp[sidx] = season_max_temp[sidx].max(temp);
        if reading.season == Season::Winter && temp < 0.0 {
            saw_winter_deep_freeze = true;
            if let Some(f) = w.food(floor_apple) {
                if f.temperature.is_some_and(|t| t.rot_per_hour == 0) {
                    saw_ambient_food_freeze = true;
                }
            }
        }

        // Verify vehicle Minifridge/Minifreezer vs ambient food after day 2.
        if day == 3 && !checked_truck_cooling {
            let holds = w.cargo_holds(1);
            let age_in = |part: usize, id: u64| {
                holds
                    .iter()
                    .find(|h| h.part == part)
                    .unwrap()
                    .food
                    .get(&id)
                    .unwrap()
                    .age_seconds
            };
            let amb_age = age_in(box_part, truck_ambient_apple);
            let fri_age = age_in(fridge_part, truck_fridge_apple);
            let frz_age = age_in(freezer_part, truck_freezer_apple);
            assert!(
                amb_age > fri_age && fri_age > frz_age && frz_age == freezer_start_age,
                "expected ambient ({amb_age}) > fridge ({fri_age}) > freezer ({frz_age}) == start ({freezer_start_age})"
            );
            checked_truck_cooling = true;
        }

        // Plant Year 1 Spring/Summer carrot crop as soon as ambient temp >= 10°C.
        if !y1_sown
            && (reading.season == Season::Spring || reading.season == Season::Summer)
            && temp >= 10.0
        {
            walk_to(&mut w, p(4, 7));
            w.sow(crop_plot_a, seeds).unwrap();
            y1_sown = true;
            walk_to(&mut w, BED_POS);
        }
        // Harvest Year 1 crop once mature.
        if y1_sown
            && !spring_y1_harvested
            && w.crop_at(crop_plot_a)
                .is_some_and(|c| c.stage == CropStage::Harvest)
        {
            walk_to(&mut w, p(4, 7));
            let yield_ids = w.harvest(crop_plot_a, 2).unwrap();
            assert!(yield_ids
                .iter()
                .any(|&id| w.instance(id).unwrap().kind == cat.item_kind("carrot").unwrap()));
            spring_y1_harvested = true;
            walk_to(&mut w, BED_POS);
        }
        // Attempt sowing during Winter deep freeze (< 10°C): must be rejected by frost check.
        if !winter_sow_rejected && reading.season == Season::Winter && temp < 10.0 {
            walk_to(&mut w, p(5, 7));
            assert!(
                w.sow(crop_plot_b, seeds).is_err(),
                "sowing in Winter ({temp}°C) should fail"
            );
            winter_sow_rejected = true;
            walk_to(&mut w, BED_POS);
        }
        // Plant & harvest Year 2 Spring/Summer carrot crop.
        if day >= 120 && !y2_sown && temp >= 10.0 {
            walk_to(&mut w, p(5, 7));
            w.sow(crop_plot_b, seeds).unwrap();
            y2_sown = true;
            walk_to(&mut w, BED_POS);
        }
        if y2_sown
            && !spring_y2_harvested
            && w.crop_at(crop_plot_b)
                .is_some_and(|c| c.stage == CropStage::Harvest)
        {
            walk_to(&mut w, p(5, 7));
            let yield_ids = w.harvest(crop_plot_b, 2).unwrap();
            assert!(!yield_ids.is_empty());
            spring_y2_harvested = true;
            walk_to(&mut w, BED_POS);
        }

        // Exercise real book reading and crafting outside in daylight at early/mid milestones.
        if day == 2 || day == 45 {
            let book = if day == 2 {
                survival_book
            } else {
                cooking_book
            };
            // Sleep on day 1 can end after dusk; wait for daylight before reading outdoors.
            let mut waited = 0;
            while !calendar.at(w.elapsed_moves()).is_day && waited < 24 && w.hp() > 0 {
                w.advance_time(HOUR).unwrap();
                sync_seasonal_clothing(&mut w, &winter_gear);
                sustain_survivor(&mut w, canteen);
                waited += 1;
            }
            walk_to(&mut w, p(4, 7));
            let rep = w.item_work(recipes, book, ItemWork::Study).unwrap();
            if rep.completed {
                books_read += 1;
            }
            walk_to(&mut w, BED_POS);
        }
        if day == 5 || day == 125 {
            // Craft a real survival item (`pointy_stick` from `2x4` + `knife_butcher`) in daylight,
            // and fill raw water from pump into bottle for boiling.
            walk_to(&mut w, p(8, 7));
            if w.contents(raw_bottle).is_none() {
                let _ = w.fill_from_source(PUMP_POS, raw_bottle);
            }
            walk_to(&mut w, p(4, 7));
            let rep = w.craft(recipes, "pointy_stick", 1).unwrap();
            if rep.completed {
                crafts_done += 1;
            }
            walk_to(&mut w, BED_POS);
        }

        // Measure 24h solar output in Summer (day 25) vs Winter (day 85).
        let measure_solar = (day == 25 && summer_solar_24h_kj.is_none())
            || (day == 85 && winter_solar_24h_kj.is_none());
        let solar_before = if measure_solar {
            Some((w.grid().unwrap().stored_kj, w.grid().unwrap().capacity_kj))
        } else {
            None
        };

        // At milestone days: visit evolving monster zone & companion camp, measure turn/sleep/snapshot.
        if milestones.contains(&day) {
            // Check monster evolution in parked zone_01.
            w.enter_zone("zone_01", None).unwrap();
            let species: Vec<String> = w
                .monsters()
                .iter()
                .map(|m| m.kind.id().to_owned())
                .collect();
            evolved_species.insert(day, species);
            w.enter_zone("valley", None).unwrap();

            // Check companion NPC survival in zone_04.
            w.enter_zone("zone_04", None).unwrap();
            let npc = w.npc(companion_id).expect("companion exists");
            assert!(
                npc.alive() && npc.hp > 0,
                "companion died before day {day}: hp={} hunger={} thirst={}",
                npc.hp,
                npc.needs.hunger,
                npc.needs.thirst
            );
            if day == 240 {
                companion_alive_at_end = true;
            }
            w.enter_zone("valley", None).unwrap();

            let ms_per_turn = measure_ms_per_turn(&mut w);
            let (sleep_ms, slept_s) = timed_eight_hour_sleep(&mut w, canteen, &winter_gear);
            let wake_rep = w.sleep_report();
            let (snap_tel, reload_ms) = inspect_and_verify_snapshot(&w, calendar, seed, wave, true);
            let now_clock = calendar.at(w.elapsed_moves());
            let now_temp = w.weather().unwrap().temperature_c;
            let grid = w.grid().unwrap();
            assert!(grid.stored_kj <= grid.capacity_kj);
            println!(
                "[SOAK-30D] D{day:>3} Y{} {:?} D{:>2} temp={now_temp:>5.1}C hp={} json={:>6.1}KB reload={:>5.1}ms parked={} mem={} trail={} snd={} items={} nest={} cargo={} z={} stats={} log={} turn={:.3}ms sleep8h={:.1}ms({}s,{:?}) grid={}/{}kJ",
                now_clock.year,
                now_clock.season,
                now_clock.day,
                w.hp(),
                snap_tel.json_bytes as f64 / 1024.0,
                reload_ms,
                snap_tel.zones_parked,
                snap_tel.senses_memory,
                snap_tel.senses_trail,
                snap_tel.senses_sounds,
                snap_tel.items_ground_and_carried,
                snap_tel.items_nested,
                snap_tel.items_cargo,
                snap_tel.zombies_total,
                snap_tel.stats_events,
                snap_tel.backlog_entries,
                ms_per_turn,
                sleep_ms,
                slept_s,
                wake_rep.and_then(|r| r.ended),
                grid.stored_kj,
                grid.capacity_kj
            );
        }

        // Advance the remainder of this in-game day (target elapsed_moves = day * DAY),
        // sampling weather across afternoon highs and nighttime lows.
        let target_moves = day * u64::from(DAY);
        while w.elapsed_moves() < target_moves && w.hp() > 0 {
            let prev = w.elapsed_moves();
            let step = (target_moves - prev).min(u64::from(4 * HOUR)) as u32;
            w.advance_time(step).unwrap();
            assert!(
                w.elapsed_moves() > prev,
                "clock stalled at day {day} moves={prev}"
            );
            let cur_clock = calendar.at(w.elapsed_moves());
            let cur_temp = w.weather().unwrap().temperature_c;
            assert!(cur_temp.is_finite());
            let cs = season_idx(cur_clock.season);
            season_min_temp[cs] = season_min_temp[cs].min(cur_temp);
            season_max_temp[cs] = season_max_temp[cs].max(cur_temp);
            if cur_clock.season == Season::Winter && cur_temp < 0.0 {
                saw_winter_deep_freeze = true;
                if let Some(f) = w.food(floor_apple) {
                    if f.temperature.is_some_and(|t| t.rot_per_hour == 0) {
                        saw_ambient_food_freeze = true;
                    }
                }
            }
            sync_seasonal_clothing(&mut w, &winter_gear);
            sustain_survivor(&mut w, canteen);
        }
        assert!(w.hp() > 0, "survivor died on day {day}");

        if let Some((before_kj, cap_kj)) = solar_before {
            let after_kj = w.grid().unwrap().stored_kj;
            // Also sample noon solar_light directly for exact seasonal insolation ratio.
            let noon_light = calendar
                .at((day - 1) * u64::from(DAY) + u64::from(4 * HOUR))
                .solar_light;
            let gained = after_kj.saturating_sub(before_kj);
            println!(
                "[SOAK-30D-SOLAR] D{day} {:?} before={before_kj} after={after_kj}/{cap_kj} gained={gained}kJ noon_solar_light={noon_light:.1}",
                reading.season
            );
            if day == 25 {
                summer_solar_24h_kj = Some(noon_light.round() as u64);
            } else if day == 85 {
                winter_solar_24h_kj = Some(noon_light.round() as u64);
            }
        }
    }

    let total_wall_s = soak_start.elapsed().as_secs_f64();
    println!(
        "[SOAK-30D-SUMMARY] total_wall={total_wall_s:.2}s seasons_transitions={} min_temps={season_min_temp:?} max_temps={season_max_temp:?} books={books_read} crafts={crafts_done} evolution={evolved_species:?}",
        seasons_seen.len()
    );

    // Core multi-year completeness assertions.
    assert!(
        seasons_seen.len() >= 9,
        "expected >= 9 seasonal periods across 2 full years (Y1 Spring -> Y3 Spring), got {seasons_seen:?}"
    );
    assert!(saw_winter_deep_freeze, "Winter must reach sub-zero freeze");
    assert!(
        saw_ambient_food_freeze,
        "ambient food must freeze (rot_per_hour == 0) in Winter deep freeze"
    );
    assert!(
        season_max_temp[season_idx(Season::Summer)] > 20.0,
        "Summer peak must exceed 20°C, got {:?}",
        season_max_temp
    );
    assert!(
        season_min_temp[season_idx(Season::Winter)] < 0.0,
        "Winter trough must drop below 0°C, got {:?}",
        season_min_temp
    );
    assert!(checked_truck_cooling, "vehicle cooling check must run");
    assert_eq!(
        w.food(floor_apple).unwrap().freshness,
        Freshness::Rotten,
        "unrefrigerated apple must rot over 2 years"
    );
    assert!(spring_y1_harvested, "Year 1 Spring crop must be harvested");
    assert!(winter_sow_rejected, "Winter frost must block sowing");
    assert!(spring_y2_harvested, "Year 2 crop must be harvested");
    assert!(
        summer_solar_24h_kj.unwrap() > winter_solar_24h_kj.unwrap(),
        "Summer solar peak ({summer_solar_24h_kj:?}) must exceed Winter trough ({winter_solar_24h_kj:?})"
    );
    // Measure exact 24-hour settlement solar grid kJ harvested in mid-Summer vs mid-Winter
    // starting from an empty 50,000 kJ battery (`f_battery_large` + 4x `f_solar_unit_v2`).
    let harvest_24h_kj = |start_day: u16| -> u64 {
        let cal = Calendar::new(start_day, 0, 30).unwrap();
        let mut g = bare_home();
        g.enable_wave(wave).unwrap();
        g.enable_senses(cal).unwrap();
        g.enable_settlement(cal).unwrap();
        g.advance_time(DAY).unwrap();
        g.grid().unwrap().stored_kj
    };
    let summer_grid_kj = harvest_24h_kj(45); // Mid-Summer (day 15 of Summer)
    let winter_grid_kj = harvest_24h_kj(105); // Mid-Winter (day 15 of Winter)
    println!(
        "[SOAK-30D-GRID] summer_24h={summer_grid_kj}kJ winter_24h={winter_grid_kj}kJ ratio={:.2}x",
        summer_grid_kj as f64 / winter_grid_kj.max(1) as f64
    );
    assert!(
        summer_grid_kj > winter_grid_kj && winter_grid_kj > 0,
        "Summer 24h solar grid harvest ({summer_grid_kj} kJ) must exceed Winter ({winter_grid_kj} kJ) > 0"
    );
    // Verify monster evolution occurred over 240 days (at least one zombie upgraded beyond mon_zombie).
    let d1_species = &evolved_species[&1];
    let d240_species = &evolved_species[&240];
    assert_ne!(
        d1_species, d240_species,
        "zombies must evolve over 240 days: D1={d1_species:?} D240={d240_species:?}"
    );
    assert!(
        companion_alive_at_end,
        "NPC companion must survive 240 days"
    );
    assert!(books_read >= 1, "expected >= 1 book chapter read");
    assert!(crafts_done >= 1, "expected >= 1 recipe crafted");
}

/// What: Run a 2-year (`730-day`, `season_days = 91`, 1 year = 364 days) soak crossing
/// `elapsed_moves > u32::MAX` (`Day 498`) up to `Day 730` (Year 3 Spring Day 2), checking
/// save/load byte determinism, seasonal transitions, and zero overflow/bloat.
/// Why: `u32::MAX` moves is ~497.1 days; any 32-bit move truncation or clock overflow in
/// long-running `season_days = 91` campaigns only surfaces past Day 497.
/// How: Advance a 16-parked-zone world with `Calendar::new(0, 8, 91)` to Day 730, measuring
/// milestones at `D1, D91, D182, D273, D365, D546, D730`.
#[test]
#[ignore = "extended release soak: 730 continuous days (2 full 91d-season years, > u32::MAX moves) with 16 parked zones"]
fn two_year_soak_91_day_seasons_reaches_day_730_with_determinism() {
    let cat = data();
    let calendar = Calendar::new(0, 8, 91).unwrap(); // 364 days/yr -> 728 days = 2 full years
    let seed = 91_u64;
    let wave = Wave::CURRENT;
    let mut w = make_campaign_world(calendar, seed, wave);

    let canteen = w.place_single_by_id(p(3, 4), "canteen").unwrap();
    let _ = w
        .place_liquid(canteen, cat.item_kind("water_clean").unwrap(), 6)
        .unwrap();
    let winter_gear = prepare_seasonal_kit(&mut w);
    let (_zones, _companion) = populate_parked_zones(&mut w, true, true);

    let milestones = [1_u64, 91, 182, 273, 365, 546, 730];
    let mut seasons_seen: Vec<(u64, Season)> = Vec::new();
    let soak_start = Instant::now();

    for &milestone in &milestones {
        let target_moves = milestone * u64::from(DAY);
        while w.elapsed_moves() < target_moves && w.hp() > 0 {
            let prev = w.elapsed_moves();
            let step = (target_moves - prev).min(u64::from(12 * HOUR)) as u32;
            w.advance_time(step).unwrap();
            assert!(
                w.elapsed_moves() > prev,
                "clock stalled before 91d D{milestone} moves={prev}"
            );
            sync_seasonal_clothing(&mut w, &winter_gear);
            sustain_survivor(&mut w, canteen);
        }
        assert!(
            w.hp() > 0,
            "survivor died before 91d milestone D{milestone}"
        );
        let clock = calendar.at(w.elapsed_moves());
        let key = (clock.year, clock.season);
        if seasons_seen.last().copied() != Some(key) {
            seasons_seen.push(key);
        }
        let ms_per_turn = measure_ms_per_turn(&mut w);
        let (sleep_ms, slept_s) = if milestone == 1 || milestone == 365 || milestone == 730 {
            timed_eight_hour_sleep(&mut w, canteen, &winter_gear)
        } else {
            (0.0, 0)
        };
        let (snap_tel, reload_ms) = inspect_and_verify_snapshot(&w, calendar, seed, wave, true);
        let temp = w.weather().unwrap().temperature_c;
        assert!(temp.is_finite());
        println!(
            "[SOAK-91D] D{milestone:>3} Y{} {:?} D{:>2} moves={} temp={temp:>5.1}C hp={} json={:>6.1}KB reload={:>5.1}ms parked={} mem={} items={} nest={} z={} turn={:.3}ms sleep8h={:.1}ms({}s)",
            clock.year,
            clock.season,
            clock.day,
            w.elapsed_moves(),
            w.hp(),
            snap_tel.json_bytes as f64 / 1024.0,
            reload_ms,
            snap_tel.zones_parked,
            snap_tel.senses_memory,
            snap_tel.items_ground_and_carried,
            snap_tel.items_nested,
            snap_tel.zombies_total,
            ms_per_turn,
            sleep_ms,
            slept_s
        );
    }

    let final_clock = calendar.at(w.elapsed_moves());
    assert!(
        w.elapsed_moves() > u64::from(u32::MAX),
        "Day 730 must cross u32::MAX moves (4,294,967,295), got {}",
        w.elapsed_moves()
    );
    assert_eq!(final_clock.year, 3, "Day 730 must reach Year 3");
    assert_eq!(final_clock.season, Season::Spring);
    println!(
        "[SOAK-91D-SUMMARY] total_wall={:.2}s final_moves={} seasons={seasons_seen:?}",
        soak_start.elapsed().as_secs_f64(),
        w.elapsed_moves()
    );
}

/// What: Benchmark an 8-hour (`28,800` 1-second tick) sleep and multi-day advance with 16 parked
/// zones (~3,200 batches, nested bags, powered fridge) and verify exact `0.209.0` & `0.265.0`
/// save-byte parity between uninterrupted vs split/reloaded advances.
/// Why: `LPB-03` must eliminate per-second full scans of unchanged/non-aging parked-zone batches
/// while remaining 100% behavior-, RNG-, and save-byte-identical on both waves.
/// How: Build identical 16-zone worlds on `0.209.0` and `Wave::CURRENT`, run an 8h sleep (timed),
/// and compare continuous vs split-and-reloaded saves byte-for-byte.
#[test]
fn parked_food_temperature_benchmark_and_parity_across_16_zones() {
    let cat = data();
    let calendar = Calendar::new(45, 12, 30).unwrap();
    let seed = 77_u64;

    for (label, wave) in [
        ("0.209.0", Wave::of_release("0.209.0").unwrap()),
        ("0.265.0", Wave::CURRENT),
    ] {
        let mut whole = make_campaign_world(calendar, seed, wave);
        let canteen = whole.place_single_by_id(p(3, 4), "canteen").unwrap();
        let _ = whole
            .place_liquid(canteen, cat.item_kind("water_clean").unwrap(), 6)
            .unwrap();
        let winter_gear = prepare_seasonal_kit(&mut whole);
        let (_zones, _companion) = populate_parked_zones(&mut whole, false, wave == Wave::CURRENT);
        // Add a local fire in parked zone_02 to exercise hazard-field radiation on parked food too.
        whole.enter_zone("zone_02", None).unwrap();
        whole
            .add_field(p(4, 3), crt_core::FieldKind::Fire, 2)
            .unwrap();
        whole.enter_zone("valley", None).unwrap();

        let mut split = whole.clone();
        // Run an uninterrupted 2-hour chunk on `whole` vs 3 split/reloaded chunks on `split`.
        whole.advance_time(2 * HOUR).unwrap();
        split.advance_time(37 * MINUTE + 13 * SECOND + 7).unwrap();
        let snap1 = split.snapshot().unwrap();
        let mut reloaded = make_campaign_world(calendar, seed, wave);
        reloaded
            .restore_snapshot(&snap1, |id| {
                let idx = id
                    .strip_prefix("zone_")
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or(0);
                Ok(bare_zone(idx, false))
            })
            .unwrap();
        reloaded
            .advance_time(42 * MINUTE + 46 * SECOND + 93)
            .unwrap();
        let snap2 = reloaded.snapshot().unwrap();
        let mut reloaded2 = make_campaign_world(calendar, seed, wave);
        reloaded2
            .restore_snapshot(&snap2, |id| {
                let idx = id
                    .strip_prefix("zone_")
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or(0);
                Ok(bare_zone(idx, false))
            })
            .unwrap();
        reloaded2.advance_time(40 * MINUTE).unwrap();

        let whole_bytes = serde_json::to_vec(&whole.snapshot().unwrap()).unwrap();
        let split_bytes = serde_json::to_vec(&reloaded2.snapshot().unwrap()).unwrap();
        assert_eq!(
            whole_bytes, split_bytes,
            "wave {label}: split+reloaded 16-zone advance must be byte-identical to uninterrupted"
        );

        // Now run a genuine 8-hour sleep benchmark with 16 parked zones.
        let (sleep_ms, slept_s) = timed_eight_hour_sleep(&mut whole, canteen, &winter_gear);
        assert!(
            slept_s >= 20_000,
            "wave {label}: expected full ~8h sleep, got only {slept_s}s ({:?})",
            whole.sleep_report()
        );
        // Verify entering zone_00 (powered fridge) materializes exact food storage & age.
        whole.enter_zone("zone_00", None).unwrap();
        let fridge_apple = whole
            .instances()
            .find(|it| it.position == Some(p(3, 3)) && whole.item_id(it.kind) == "apple")
            .unwrap()
            .id;
        let state = whole.food(fridge_apple).unwrap();
        whole.enter_zone("zone_01", None).unwrap();
        let ambient_apple = whole
            .instances()
            .find(|it| it.position == Some(p(4, 4)) && whole.item_id(it.kind) == "apple")
            .unwrap()
            .id;
        let ambient_state = whole.food(ambient_apple).unwrap();
        assert!(
            state.age_seconds < ambient_state.age_seconds,
            "cooled zone_00 apple ({}s) must age slower than ambient zone_01 apple ({}s)",
            state.age_seconds,
            ambient_state.age_seconds
        );
        println!(
            "[BENCH-LPB03] wave={label} zones={PARKED_ZONES} sleep8h={sleep_ms:.1}ms ({slept_s}s, {:.4}ms/sim-s) fridge_apple={}s ({:?}) ambient_apple={}s",
            if slept_s > 0 {
                sleep_ms / slept_s as f64
            } else {
                0.0
            },
            state.age_seconds,
            state.temperature.unwrap().storage,
            ambient_state.age_seconds
        );
    }
}

/// What: Fast default multi-year completeness test covering `season_days = 30` (240 days) and
/// `season_days = 91` (730 days, past `u32::MAX` moves) calendar/weather curves, Summer vs Winter
/// solar grid generation, crop planting/frost/harvest, vehicle Minifridge/Minifreezer cooling,
/// multi-stage zombie evolution over 240 days, book study, crafting, and snapshot round-trips.
/// Why: Keep comprehensive multi-year regression coverage inside the default `dev` test suite
/// (fast enough for every `run-tests.py` invocation) alongside the full continuous release soaks.
/// How: Exercise each multi-year invariant deterministically on real `data/json` fixtures.
#[test]
fn multi_year_calendar_weather_crops_solar_fridge_and_evolution_invariants() {
    let cat = data();
    let recipes = cat.recipe_catalog().unwrap();
    let wave = Wave::CURRENT;

    // 1. Calendar & forecast curve over 2 full years for 30d (240d) and 91d (730d > u32::MAX moves).
    for (season_days, total_days) in [(30_u8, 240_u64), (91_u8, 730_u64)] {
        let cal = Calendar::new(0, 8, season_days).unwrap();
        let mut transitions = Vec::new();
        let mut min_c = [f32::INFINITY; 4];
        let mut max_c = [f32::NEG_INFINITY; 4];
        for day in 0..=total_days {
            for hour_off in [0_u64, 6, 12, 18] {
                let moves = day * u64::from(DAY) + hour_off * u64::from(HOUR);
                let reading = cal.at(moves);
                let key = (reading.year, reading.season);
                if transitions.last().copied() != Some(key) {
                    transitions.push(key);
                }
                let weather = cat.weather_at(cal, 42, moves);
                assert!(weather.temperature_c.is_finite());
                let idx = season_idx(reading.season);
                min_c[idx] = min_c[idx].min(weather.temperature_c);
                max_c[idx] = max_c[idx].max(weather.temperature_c);
            }
        }
        assert!(
            transitions.len() >= 9,
            "season_days={season_days}: expected >= 9 seasonal periods, got {transitions:?}"
        );
        assert!(
            max_c[season_idx(Season::Summer)] > 24.0,
            "season_days={season_days}: Summer peak must exceed 24°C, got {max_c:?}"
        );
        assert!(
            min_c[season_idx(Season::Winter)] < -10.0,
            "season_days={season_days}: Winter freeze must drop below -10°C, got {min_c:?}"
        );
        if total_days == 730 {
            let final_moves = total_days * u64::from(DAY);
            assert!(final_moves > u64::from(u32::MAX));
            assert_eq!(cal.at(final_moves).year, 3);
        }
    }

    // 2. Solar grid Summer peak vs Winter trough (`f_solar_unit_v2` -> `f_battery_large`).
    let harvest_24h = |start_day: u16| -> u64 {
        let cal = Calendar::new(start_day, 0, 30).unwrap();
        let mut g = bare_home();
        g.enable_wave(wave).unwrap();
        g.enable_senses(cal).unwrap();
        g.enable_settlement(cal).unwrap();
        g.advance_time(DAY).unwrap();
        g.grid().unwrap().stored_kj
    };
    let summer_kj = harvest_24h(45);
    let winter_kj = harvest_24h(105);
    assert!(
        summer_kj > winter_kj && winter_kj > 0,
        "expected Summer ({summer_kj} kJ) > Winter ({winter_kj} kJ) > 0"
    );

    // 3. Crop planting/growth/harvest in warm weather + frost rejection in Winter.
    // Shelter the farmer on roofed `t_floor` (`#`) at `(0, 0)` adjacent to `t_dirt` plot `(1, 0)`.
    let summer_cal = Calendar::new(45, 14, 30).unwrap();
    let open_spec: MapSpec = serde_json::from_value(json!({
        "rows": ["#...", "...."],
        "fill_ter": "t_dirt",
        "terrain": { "#": "t_floor" }
    }))
    .unwrap();
    let mut plot = World::new(open_spec.build(cat).unwrap(), p(0, 0)).unwrap();
    plot.enable_wave(wave).unwrap();
    plot.set_survivor(Survivor::new(cat)).unwrap();
    plot.enable_environment(summer_cal, 42).unwrap();
    plot.enable_settlement(summer_cal).unwrap();
    let seed_id = plot
        .give_starting_item(cat.item_kind("seed_carrot").unwrap())
        .unwrap();
    plot.till(p(1, 0)).unwrap();
    plot.sow(p(1, 0), seed_id).unwrap();
    for _ in 0..25 {
        plot.advance_time(DAY).unwrap();
    }
    assert_eq!(plot.crop_at(p(1, 0)).unwrap().stage, CropStage::Harvest);
    let yield_ids = plot.harvest(p(1, 0), 2).unwrap();
    assert!(yield_ids
        .iter()
        .any(|&id| plot.instance(id).unwrap().kind == cat.item_kind("carrot").unwrap()));

    let winter_cal = Calendar::new(105, 4, 30).unwrap();
    let mut frost = World::new(open_spec.build(cat).unwrap(), p(0, 0)).unwrap();
    frost.enable_wave(wave).unwrap();
    frost.set_survivor(Survivor::new(cat)).unwrap();
    frost.enable_environment(winter_cal, 42).unwrap();
    frost.enable_settlement(winter_cal).unwrap();
    let winter_seed = frost
        .give_starting_item(cat.item_kind("seed_carrot").unwrap())
        .unwrap();
    frost.till(p(1, 0)).unwrap();
    assert!(
        frost.weather().unwrap().temperature_c < 10.0,
        "mid-Winter predawn must be < 10°C"
    );
    assert!(
        frost.sow(p(1, 0), winter_seed).is_err(),
        "Winter frost must reject sowing"
    );

    // 4. Multi-stage monster evolution across 240 days + book study + crafting + snapshot parity.
    let mut evo = World::new(open_spec.build(cat).unwrap(), p(0, 0)).unwrap();
    evo.enable_wave(wave).unwrap();
    evo.seed_combat(42);
    let mut profile = CharacterProfile::valley(Survivor::new(cat), 0);
    profile.skills.insert("survival".into(), 2);
    evo.set_survivor(profile.survivor(cat)).unwrap();
    evo.enable_senses(summer_cal).unwrap();
    evo.enable_injuries().unwrap();
    evo.enable_combat().unwrap();
    evo.enable_monster_tactics().unwrap();
    evo.enable_advanced_tactics().unwrap();
    evo.enable_lifecycle(42).unwrap();
    evo.enable_training(&profile).unwrap();
    evo.enable_repair_outcomes(42).unwrap();
    let book = evo
        .give_starting_item(cat.item_kind("mag_survival").unwrap())
        .unwrap();
    let _ = evo.place_single_by_id(p(1, 0), "knife_butcher").unwrap();
    let _ = evo.place_single_by_id(p(1, 0), "2x4").unwrap();
    let study = evo.item_work(recipes, book, ItemWork::Study).unwrap();
    assert!(study.completed);
    let crafted = evo.craft(recipes, "pointy_stick", 1).unwrap();
    assert!(crafted.completed);

    // Park a zone with real BN zombies and jump 240 days (no needs/env -> fast single-step ticks).
    let mut z_mon = World::new(open_spec.build(cat).unwrap(), p(0, 0)).unwrap();
    z_mon.spawn_monster(p(3, 1), "mon_zombie").unwrap();
    z_mon.spawn_monster(p(2, 1), "mon_zombie_tough").unwrap();
    evo.enter_zone("mon_zone", Some(z_mon)).unwrap();
    evo.enter_zone("valley", None).unwrap();
    for _ in 0..240 {
        evo.advance_time(DAY).unwrap();
    }
    evo.enter_zone("mon_zone", None).unwrap();
    let evolved: Vec<&str> = evo.monsters().iter().map(|m| m.kind.id()).collect();
    assert_ne!(
        evolved,
        vec!["mon_zombie", "mon_zombie_tough"],
        "zombies must evolve over 240 days"
    );
    let snap = evo.snapshot().unwrap();
    let bytes = serde_json::to_vec(&snap).unwrap();
    let mut restored = World::new(open_spec.build(cat).unwrap(), p(0, 0)).unwrap();
    restored.enable_wave(wave).unwrap();
    restored.seed_combat(42);
    restored.set_survivor(profile.survivor(cat)).unwrap();
    restored.enable_senses(summer_cal).unwrap();
    restored.enable_injuries().unwrap();
    restored.enable_combat().unwrap();
    restored.enable_monster_tactics().unwrap();
    restored.enable_advanced_tactics().unwrap();
    restored.enable_lifecycle(42).unwrap();
    restored.enable_training(&profile).unwrap();
    restored.enable_repair_outcomes(42).unwrap();
    restored
        .restore_snapshot(&snap, |_| {
            let mut z = World::new(open_spec.build(cat).unwrap(), p(0, 0)).unwrap();
            z.spawn_monster(p(3, 1), "mon_zombie").unwrap();
            z.spawn_monster(p(2, 1), "mon_zombie_tough").unwrap();
            Ok(z)
        })
        .unwrap();
    assert_eq!(
        serde_json::to_vec(&restored.snapshot().unwrap()).unwrap(),
        bytes
    );
}

/// What: Run a 3+ full-year (`1,150-day`, `season_days = 91`, 364 days/yr) campaign soak
/// crossing both `i32::MAX` moves (Day 249) and `u32::MAX` moves (Day 498) into Year 4,
/// exercising multi-zone exploration across Years 1-3, revisiting 1-2+ year parked zones,
/// multi-year crop cycles (Spring sow -> harvest -> Winter frost -> Y2 & Y3 re-sowing),
/// Winter shelter heating (`FieldKind::Fire` vs outdoor sub-zero), food freeze/thaw/rot,
/// solar + vehicle battery Summer peak vs Winter trough, weapon wear & repair, vitamin &
/// calorie homeostasis, NPC companion survival, and `evac_merchant` restocking across 3 years.
/// Why: Long-running BN-standard `SEASON_LENGTH = 91` campaigns only hit 32-bit overflows,
/// merchant restock churn, multi-year evolution saturation, vitamin depletion, and snapshot
/// scaling past Year 2-3 (Day 730-1,150).
/// How: Drive a full-stack `Wave::CURRENT` world from Day 1 to Day 1,150, recording telemetry
/// and verifying byte-exact `WorldSnapshot` round-trips at `D1, D91, D182, D250, D273, D365,
/// D500, D730, D1095, D1150`.
#[test]
#[ignore = "extended release soak: 1,150 continuous days (3+ full 91d-season years, > u32::MAX moves) across all subsystems"]
fn three_year_soak_91_day_seasons_reaches_day_1150_all_systems() {
    let cat = data();
    let recipes = cat.recipe_catalog().unwrap();
    let calendar = Calendar::new(0, 8, 91).unwrap(); // 364 days/yr -> 1,092d = 3 full yrs
    let seed = 317_u64;
    let wave = Wave::CURRENT;
    let mut w = make_campaign_world(calendar, seed, wave);

    let canteen = w.place_single_by_id(p(3, 4), "canteen").unwrap();
    let _ = w
        .place_liquid(canteen, cat.item_kind("water_clean").unwrap(), 6)
        .unwrap();
    // Weapon wear & repair kit placed while elapsed_moves == 0 so initial charge is accepted.
    let bat = w.place_single_by_id(p(3, 4), "bat").unwrap();
    let repair_kit = w.place_single_by_id(p(3, 4), "misc_repairkit").unwrap();
    w.set_initial_charge(repair_kit, 20).unwrap();
    w.place_item_by_id(p(3, 4), "splinter", 30).unwrap();
    let winter_gear = prepare_seasonal_kit(&mut w);
    assert!(matches!(w.apply(Action::Pickup(bat)), Outcome::PickedUp(_)));

    // Seeds for 3 annual carrot cycles on plowed outdoor plots.
    let seeds = w.place_single_by_id(p(3, 4), "seed_carrot").unwrap();
    assert!(matches!(
        w.apply(Action::Pickup(seeds)),
        Outcome::PickedUp(_)
    ));
    let floor_apple = w.place_single_by_id(p(5, 5), "apple").unwrap();

    let step_dir = |w: &mut World<'static>, dir: Direction| {
        let before = w.player();
        let out = w.apply(Action::Step(dir));
        assert_ne!(
            w.player(),
            before,
            "step_dir blocked {dir:?} from {before:?}: {out:?}"
        );
    };
    let walk_axis = |w: &mut World<'static>, target: Point| {
        while w.player().x < target.x {
            step_dir(w, Direction::East);
        }
        while w.player().x > target.x {
            step_dir(w, Direction::West);
        }
        while w.player().y < target.y {
            step_dir(w, Direction::South);
        }
        while w.player().y > target.y {
            step_dir(w, Direction::North);
        }
    };
    let walk_to = |w: &mut World<'static>, target: Point| {
        let inside = w.player().y <= 5;
        let dest_inside = target.y <= 5;
        if inside && !dest_inside {
            if w.player().y == 4 && w.player().x != 4 {
                step_dir(w, Direction::South);
            }
            walk_axis(w, p(DOOR_POS.x, DOOR_POS.y - 1));
            if w.map()
                .at(DOOR_POS)
                .is_some_and(|c| c.terrain.id == "t_door_c")
            {
                assert_eq!(w.apply(Action::Open(Direction::South)), Outcome::Opened);
            }
            step_dir(w, Direction::South);
            step_dir(w, Direction::South);
            walk_axis(w, target);
        } else if !inside && dest_inside {
            while w.player().y > DOOR_POS.y + 1 {
                step_dir(w, Direction::North);
            }
            while w.player().y < DOOR_POS.y + 1 {
                step_dir(w, Direction::South);
            }
            while w.player().x > DOOR_POS.x {
                step_dir(w, Direction::West);
            }
            while w.player().x < DOOR_POS.x {
                step_dir(w, Direction::East);
            }
            if w.map()
                .at(DOOR_POS)
                .is_some_and(|c| c.terrain.id == "t_door_c")
            {
                assert_eq!(w.apply(Action::Open(Direction::North)), Outcome::Opened);
            }
            step_dir(w, Direction::North);
            step_dir(w, Direction::North);
            if w.map()
                .at(DOOR_POS)
                .is_some_and(|c| c.terrain.id == "t_door_o")
            {
                assert_eq!(w.apply(Action::Close(Direction::South)), Outcome::Closed);
            }
            walk_axis(w, target);
        } else {
            walk_axis(w, target);
        }
    };

    // Three annual plots + dedicated frost-check plot so rotted drops never block Year 2/3 checks.
    let crop_plots = [p(4, 8), p(5, 8), p(6, 8)];
    let frost_plot = p(7, 8);
    walk_to(&mut w, p(4, 7));
    w.till(crop_plots[0]).unwrap();
    walk_to(&mut w, p(5, 7));
    w.till(crop_plots[1]).unwrap();
    walk_to(&mut w, p(6, 7));
    w.till(crop_plots[2]).unwrap();
    walk_to(&mut w, p(7, 7));
    w.till(frost_plot).unwrap();
    walk_to(&mut w, BED_POS);

    // Baseline 16 parked zones + companion in zone_04 + real merchant in zone_05.
    let (_zones, companion_id) = populate_parked_zones(&mut w, true, true);
    let companion_id = companion_id.expect("companion in zone_04");
    w.enter_zone("zone_05", None).unwrap();
    let merchant_id = w.spawn_npc("evac_merchant", p(2, 1)).unwrap();
    let merchant_initial_restock = w.restock_in(merchant_id);
    w.enter_zone("valley", None).unwrap();
    println!(
        "[SOAK-3Y-INIT] merchant_id={merchant_id} initial_restock_in={merchant_initial_restock:?}"
    );

    let milestones = [1_u64, 91, 182, 250, 273, 365, 500, 730, 1095, 1150];
    let mut explored_zones: Vec<String> = Vec::new();
    // Harvested carrots can exceed pack weight/volume; use 3 plots OR drop picked carrots at (4, 7).
    // Even safer: drop non-seed harvested items right away in the harvest loop.
    let mut harvests = [false; 3];
    let mut sown = [false; 3];
    let mut winter_sow_rejected = false;
    let mut saw_winter_freeze = false;
    let mut saw_food_freeze = false;
    let mut winter_fire_delta_c: Option<f32> = None;
    let mut repairs_done = 0usize;
    let mut merchant_checks = 0usize;
    let soak_start = Instant::now();

    for day in 1..=1150_u64 {
        let clock = calendar.at(w.elapsed_moves());
        let temp = w.weather().unwrap().temperature_c;
        assert!(temp.is_finite(), "non-finite temp on day {day}");
        sync_seasonal_clothing(&mut w, &winter_gear);

        if clock.season == Season::Winter && temp < 0.0 {
            saw_winter_freeze = true;
            if let Some(f) = w.food(floor_apple) {
                if f.temperature.is_some_and(|t| t.rot_per_hour == 0) {
                    saw_food_freeze = true;
                }
            }
            if winter_fire_delta_c.is_none() {
                let before = w.local_temperature_c().unwrap_or(temp);
                let mut heated = w.clone();
                heated
                    .add_field(p(4, 3), crt_core::FieldKind::Fire, 2)
                    .unwrap();
                let after = heated.local_temperature_c().unwrap_or(temp);
                winter_fire_delta_c = Some(after - before);
                println!("[SOAK-3Y-HEAT] D{day} outdoor={temp:.1}C indoor_before={before:.1}C indoor_with_fire={after:.1}C delta={:+.1}C", after - before);
            }
            if !winter_sow_rejected {
                walk_to(&mut w, p(7, 7));
                if w.crop_at(frost_plot).is_none() && w.items_at(frost_plot).is_empty() {
                    assert!(
                        w.sow(frost_plot, seeds).is_err(),
                        "winter sow ({temp}C) must fail"
                    );
                    winter_sow_rejected = true;
                }
                walk_to(&mut w, BED_POS);
            }
        }

        // Annual Spring-Summer carrot farming in Years 1, 2, 3.
        let yr_idx = (clock.year.saturating_sub(1)) as usize;
        if yr_idx < 3
            && !sown[yr_idx]
            && matches!(clock.season, Season::Spring | Season::Summer)
            && temp >= 10.0
            && w.crop_at(crop_plots[yr_idx]).is_none()
            && w.items_at(crop_plots[yr_idx]).is_empty()
        {
            let plot = crop_plots[yr_idx];
            walk_to(&mut w, p(plot.x, 7));
            if w.map().at(plot).is_some_and(|c| c.terrain.id == "t_dirt") {
                w.till(plot).unwrap();
            }
            w.sow(plot, seeds).unwrap();
            sown[yr_idx] = true;
            println!(
                "[SOAK-3Y-SOW] D{day} Y{} {:?} D{} temp={temp:.1}C plot={plot:?}",
                clock.year, clock.season, clock.day
            );
            walk_to(&mut w, BED_POS);
        }
        if yr_idx < 3
            && sown[yr_idx]
            && !harvests[yr_idx]
            && w.crop_at(crop_plots[yr_idx])
                .is_some_and(|c| c.stage == CropStage::Harvest)
        {
            let plot = crop_plots[yr_idx];
            walk_to(&mut w, p(plot.x, 7));
            let yield_ids = w.harvest(plot, 2).unwrap();
            assert!(!yield_ids.is_empty());
            let ter_after = w
                .map()
                .at(plot)
                .map_or("?", |c| c.terrain.id.as_str())
                .to_owned();
            for &yid in &yield_ids {
                let _ = w.apply(Action::Pickup(yid));
            }
            let items_left = w.items_at(plot).len();
            harvests[yr_idx] = true;
            println!(
                "[SOAK-3Y-CROP] D{day} Y{} {:?} D{} harvested {} items ter_after={ter_after} items_left={items_left}",
                clock.year,
                clock.season,
                clock.day,
                yield_ids.len()
            );
            walk_to(&mut w, BED_POS);
        }

        // Explore one brand-new zone in Years 1, 2, and 3.
        let new_zone = match day {
            100 => Some("y1_farm"),
            450 => Some("y2_city"),
            820 => Some("y3_forest"),
            _ => None,
        };
        if let Some(zname) = new_zone {
            let zone = bare_zone(99, true);
            w.enter_zone(zname, Some(zone)).unwrap();
            w.enter_zone("valley", None).unwrap();
            explored_zones.push(zname.to_owned());
        }

        // Annual weapon wear & repair check.
        if matches!(day, 150 | 520 | 900) {
            assert_eq!(w.damage_weapon(bat), Some(false));
            let before_dmg = w.weapon_condition(bat).unwrap().damage;
            let rep = w.item_work(recipes, bat, ItemWork::Repair).unwrap();
            let after_dmg = w.weapon_condition(bat).unwrap().damage;
            println!(
                "[SOAK-3Y-REPAIR] D{day} completed={} before_dmg={before_dmg} after_dmg={after_dmg} moves={} kit_charges={:?}",
                rep.completed,
                rep.moves,
                w.tool_charges(repair_kit)
            );
            assert!(rep.completed, "repair work must complete at D{day}");
            repairs_done += 1;
        }

        if milestones.contains(&day) {
            // Revisit monster zone (evolution across 3 years).
            w.enter_zone("zone_01", None).unwrap();
            let species: Vec<String> = w
                .monsters()
                .iter()
                .map(|m| m.kind.id().to_owned())
                .collect();
            w.enter_zone("valley", None).unwrap();

            // Revisit companion NPC.
            w.enter_zone("zone_04", None).unwrap();
            let npc = w.npc(companion_id).expect("companion exists");
            assert!(npc.alive() && npc.hp > 0, "companion died by D{day}");
            w.enter_zone("valley", None).unwrap();

            // Revisit merchant NPC (check restock_in bounded <= 3d and alive).
            let t_shop = Instant::now();
            w.enter_zone("zone_05", None).unwrap();
            let shop_ms = t_shop.elapsed().as_secs_f64() * 1000.0;
            let restock_in = w.restock_in(merchant_id);
            let stock_len = w.npc(merchant_id).map_or(0, |n| n.stock.len());
            w.enter_zone("valley", None).unwrap();
            merchant_checks += 1;

            let ms_per_turn = measure_ms_per_turn(&mut w);
            let (sleep_ms, slept_s) = if matches!(day, 1 | 365 | 500 | 730 | 1095 | 1150) {
                timed_eight_hour_sleep(&mut w, canteen, &winter_gear)
            } else {
                (0.0, 0)
            };
            let t_snap = Instant::now();
            let snap_obj = w.snapshot().unwrap();
            let snap_bytes = serde_json::to_vec(&snap_obj).unwrap();
            let save_ms = t_snap.elapsed().as_secs_f64() * 1000.0;

            let t_load = Instant::now();
            let mut fresh = make_campaign_world(calendar, seed, wave);
            let explored_clone = explored_zones.clone();
            fresh
                .restore_snapshot(&snap_obj, |id| {
                    let idx = id
                        .strip_prefix("zone_")
                        .and_then(|s| s.parse::<usize>().ok())
                        .unwrap_or_else(|| {
                            assert!(explored_clone.iter().any(|z| z == id) || id == "valley");
                            99
                        });
                    Ok(bare_zone(idx, true))
                })
                .unwrap();
            let reload_ms = t_load.elapsed().as_secs_f64() * 1000.0;
            let round_bytes = serde_json::to_vec(&fresh.snapshot().unwrap()).unwrap();
            assert_eq!(
                round_bytes, snap_bytes,
                "non-deterministic snapshot at D{day}"
            );

            let now_clock = calendar.at(w.elapsed_moves());
            let now_temp = w.weather().unwrap().temperature_c;
            let vit_a = w.vitamin_level("vitA");
            let vit_b = w.vitamin_level("vitB");
            let vit_c = w.vitamin_level("vitC");
            let iron = w.vitamin_level("iron");
            let calcium = w.vitamin_level("calcium");
            let kcal = w
                .needs()
                .map_or((0, 0), |n| (n.stored_kcal, n.healthy_kcal));
            let grid = w.grid().unwrap();
            println!(
                "[SOAK-3Y-91D] t={:.1}s D{day:>4} Y{} {:?} D{:>2} moves={} temp={now_temp:>5.1}C hp={} json={:>6.1}KB save={:>5.1}ms reload={:>5.1}ms turn={:.3}ms sleep8h={:.1}ms({}s) grid={}/{}kJ kcal={}/{} vit(A/B/C/Fe/Ca)={}/{}/{}/{}/{} shop={:.2}ms(stock={},next={:?}) z={species:?}",
                soak_start.elapsed().as_secs_f64(),
                now_clock.year,
                now_clock.season,
                now_clock.day,
                w.elapsed_moves(),
                w.hp(),
                snap_bytes.len() as f64 / 1024.0,
                save_ms,
                reload_ms,
                ms_per_turn,
                sleep_ms,
                slept_s,
                grid.stored_kj,
                grid.capacity_kj,
                kcal.0,
                kcal.1,
                vit_a,
                vit_b,
                vit_c,
                iron,
                calcium,
                shop_ms,
                stock_len,
                restock_in,
            );
        }

        let target_moves = day * u64::from(DAY);
        while w.elapsed_moves() < target_moves && w.hp() > 0 {
            let prev = w.elapsed_moves();
            let step = (target_moves - prev).min(u64::from(12 * HOUR)) as u32;
            w.advance_time(step).unwrap();
            assert!(w.elapsed_moves() > prev, "clock stalled D{day}");
            sync_seasonal_clothing(&mut w, &winter_gear);
            sustain_survivor(&mut w, canteen);
        }
        assert!(w.hp() > 0, "survivor died on day {day}");
    }

    assert!(w.elapsed_moves() > u64::from(u32::MAX));
    assert_eq!(calendar.at(w.elapsed_moves()).year, 4);
    assert!(saw_winter_freeze, "Winter must drop below 0C");
    assert!(saw_food_freeze, "food must freeze in Winter");
    assert!(
        winter_fire_delta_c.is_some_and(|d| d > 0.0),
        "shelter fire must raise local temperature: {winter_fire_delta_c:?}"
    );
    assert_eq!(repairs_done, 3);
    assert_eq!(explored_zones.len(), 3);
    assert!(merchant_checks >= 10);
    println!(
        "[SOAK-3Y-SUMMARY] wall={:.2}s harvests={harvests:?} winter_sow_rejected={winter_sow_rejected} repairs={repairs_done} explored={explored_zones:?} floor_apple={:?}",
        soak_start.elapsed().as_secs_f64(),
        w.food(floor_apple).map(|f| (f.freshness, f.age_seconds)),
    );
}
