//! The same world clock drives exposure, weather, power, sight and saves.

use crt_core::{
    Action, Calendar, Catalog, Direction, EnvironmentalHarm, FieldKind,
    FieldKind::{Fire, NuclearGas, Smoke, ToxicGas},
    MapSpec, Outcome, Point, Survivor, World,
};
use serde_json::{json, Value};
use std::{collections::BTreeSet, path::Path, sync::OnceLock};

const SECOND: u32 = 100;
const MINUTE: u32 = 60 * SECOND;
fn p(x: u16) -> Point {
    Point { x, y: 0 }
}

fn fixture(temp: i16, rain: bool) -> Catalog {
    let condition = if rain { "downpour" } else { "clear" };
    Catalog::from_json(&json!([
        {"type":"MONSTER","abstract":"dummy","hp":12,"speed":100,"melee_dice":1,"melee_dice_sides":1,"flags":["IMMOBILE"]},
        {"type":"MONSTER","id":"target","copy-from":"dummy"},
        {"type":"MONSTER","id":"proof","copy-from":"dummy","flags":["IMMOBILE","FIREPROOF"]},
        {"type":"terrain","id":"t_dirt","name":"outside","move_cost":2,"symbol":".","flags":["TRANSPARENT","PLOWABLE"]},
        {"type":"terrain","id":"t_floor","copy-from":"t_dirt","roof":"r1","symbol":"i"},
        {"type":"terrain","id":"wall","copy-from":"t_dirt","move_cost":0,"flags":["BLOCK_WIND"],"symbol":"#"},
        {"type":"terrain","id":"t_lava","copy-from":"t_dirt"},
        {"type":"terrain","id":"up","copy-from":"t_floor","flags":["TRANSPARENT","GOES_UP"]},
        {"type":"terrain","id":"down","copy-from":"t_floor","flags":["TRANSPARENT","GOES_DOWN"]},
        {"type":"furniture","id":"solar","name":"panel","move_cost_mod":0,"symbol":"S","active":["solar",{"power":100}]},
        {"type":"furniture","id":"battery","name":"storage","move_cost_mod":0,"symbol":"B","active":["battery",{"max_stored":1000}]},
        {"type":"furniture","id":"wind","name":"turbine","move_cost_mod":0,"symbol":"W","active":["wind",{"power":20}]},
        {"type":"base_weather","id":"default","spring_temp":temp,"summer_temp":temp,"autumn_temp":temp,"winter_temp":temp,
           "base_wind":"0 km/h","base_wind_season_variation":100,"temperature_noise_amplitude":0,"temperature_daily_amplitude":0,
           "weather_types":[condition]},
        {"type":"weather_type","id":"downpour","precip":"heavy","rains":true,"light_modifier":-40,"sound_attn":8,"sight_penalty":1.2,"ranged_penalty":4},
        {"type":"weather_type","id":"clear","precip":"none"},
        {"type":"field_type","id":"fd_toxic_gas","half_life":"10 minutes","percent_spread":100},
        {"type":"ARMOR","id":"jacket_leather","name":"rain coat","weight":"500 g","volume":"1 L","material_thickness":3,
           "covers":["torso","arms"],"coverage":100,"warmth":50,"flags":["WATERPROOF"]}
    ]).to_string()).unwrap()
}
fn bare<'a>(data: &'a Catalog, row: &str) -> World<'a> {
    let mut tiles =
        json!({"rows":[row],"fill_ter":"t_dirt","terrain":{"i":"t_floor","L":"t_lava"}});
    if data.terrain("wall").is_some() {
        tiles["terrain"]["#"] = json!("wall");
        if data.terrain("up").is_some() {
            tiles["terrain"]["<"] = json!("up");
            tiles["terrain"][">"] = json!("down");
        }
        tiles["furniture"] = json!({"S":"solar","B":"battery","W":"wind"});
    }
    let spec: MapSpec = serde_json::from_value(tiles).unwrap();
    World::new(spec.build(data).unwrap(), p(0)).unwrap()
}
fn game<'a>(data: &'a Catalog, row: &str, seed: u64) -> World<'a> {
    let mut world = bare(data, row);
    let calendar = Calendar::new(0, 12, 14).unwrap();
    world.enable_environment(calendar, seed).unwrap();
    world.enable_senses(calendar).unwrap();
    world.enable_settlement(calendar).unwrap();
    world
}
fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// Actual BN weather conditions must come from the ordered requirement table.
/// Check the seasonal crossover, day-only sun and deterministic six-hour wind.
#[test]
fn bn_forecasts_follow_season_and_precipitation_rules() {
    let data = bn();
    let mut types = BTreeSet::new();
    let mut summer = 0.;
    let mut winter = 0.;
    for day in 0..120 {
        for hour in [0, 6, 12, 18] {
            let clock = Calendar::new(day, hour, 30).unwrap();
            let a = data.weather_at(clock, 41, 0);
            assert_eq!(a, data.weather_at(clock, 41, 0));
            assert_eq!(
                a.wind_degrees,
                data.weather_at(clock, 41, 3599 * 100).wind_degrees
            );
            if a.id == "sunny" {
                assert!(clock.at(0).is_day);
            }
            if a.id.starts_with("snow") {
                assert!(!a.rain && a.precipitation > 0 && a.temperature_c < 1.);
            }
            if (30..60).contains(&day) {
                summer += a.temperature_c;
            }
            if day >= 90 {
                winter += a.temperature_c;
            }
            types.insert(a.id);
        }
    }
    assert!(summer > winter + 120. * 15.);
    assert!(
        types.contains("snowstorm") && types.contains("rain") && types.contains("sunny"),
        "{types:?}"
    );
}

fn bn() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load_for_mission(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
            .unwrap()
    })
}

/// Starting with a charged, actual gas mask should prevent poisoning and spend
/// one charge at each ten-second boundary. The filter survives a save/load.
#[test]
fn bn_gas_mask_consumes_physical_filter_charges() {
    let data = bn();
    let start = || {
        let mut w = bare(data, "..");
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_environment(Calendar::default(), 35).unwrap();
        w
    };
    let mut w = start();
    let kind = data.item_kind("mask_gas").unwrap();
    let id = w.give_starting_item(kind).unwrap();
    assert_eq!(w.apply(Action::ToggleInstance(id)), Outcome::Worn(kind));
    assert_eq!(w.tool_charges(id), Some(100));
    w.add_field(p(0), ToxicGas, 3).unwrap();
    let hp = w.hp();
    w.advance_time(20 * SECOND).unwrap();
    assert_eq!(w.tool_charges(id), Some(98));
    assert_eq!(w.hp(), hp);
    assert_eq!(w.exposure().unwrap().poison, 0);
    let mut next = start();
    next.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(save(&w), save(&next));
    next.apply(Action::ToggleInstance(id));
    next.advance_time(5 * SECOND).unwrap();
    assert!(next.hp() < hp && next.exposure().unwrap().poison > 0);
}

/// Roofs block rain. A waterproof jacket should stay dry in the same rain,
/// and a survivor worn down by the cold can seek shelter before freezing.
#[test]
fn roofs_and_worn_layers_change_exposure() {
    let data = fixture(-12, true);
    let mut outside = game(&data, "...", 4);
    let mut indoors = game(&data, "iii", 4);
    let mut coated = outside.clone();
    let jacket = data.item_kind("jacket_leather").unwrap();
    let id = coated.give_starting_item(jacket).unwrap();
    assert_eq!(
        coated.apply(Action::ToggleInstance(id)),
        Outcome::Worn(jacket)
    );
    for w in [&mut outside, &mut indoors, &mut coated] {
        w.advance_time(20 * MINUTE).unwrap();
    }
    let cold = outside.exposure().unwrap();
    assert_eq!(cold.wetness, 100);
    for x in [indoors.exposure().unwrap(), coated.exposure().unwrap()] {
        assert_eq!(x.wetness, 0);
        assert!(x.body_temp_centi_c > cold.body_temp_centi_c);
    }
    assert!(outside.speed() < indoors.speed());
    outside.advance_time(240 * MINUTE).unwrap();
    assert_eq!(outside.hp(), 0);
    assert!(outside.elapsed_moves() < u64::from(260 * MINUTE));
}

/// Calendar noon, local rain and a windless day determine generated energy.
/// The same weather also attenuates an emitted noise before it propagates.
#[test]
fn storm_modifies_sound_light_and_grid() {
    let data = fixture(15, true);
    let mut w = game(&data, ".SBW", 7);
    assert_eq!(w.ambient_light(), 60);
    w.emit_sound(p(0), 55).unwrap();
    assert_eq!(w.sound_at(p(0)), 47);
    let power = w.grid().unwrap();
    assert_eq!((power.solar_watts, power.wind_watts), (60, 0));
    w.advance_time(10 * MINUTE).unwrap();
    assert_eq!(w.grid().unwrap().stored_kj, 36);
}

/// A cloud blocks targets behind it but remains visible itself. It must thin
/// after its half-life. Gas diffusion cannot cross a solid boundary.
#[test]
fn dense_smoke_obscures_and_walls_stop_gas() {
    let data = fixture(15, false);
    let mut w = game(&data, "...#.", 1);
    assert!(w.can_see(p(2)));
    w.add_field(p(1), Smoke, 2).unwrap();
    assert!(w.can_see(p(1)) && !w.can_see(p(2)));
    w.advance_time(2 * MINUTE).unwrap();
    assert!(w.can_see(p(2)));
    w.add_field(p(2), ToxicGas, 3).unwrap();
    w.advance_time(MINUTE).unwrap();
    assert_eq!(w.field_at(p(1), ToxicGas), 1);
    assert_eq!(w.field_at(p(3), ToxicGas), 0);
    assert_eq!(w.field_at(p(4), ToxicGas), 0);
}

/// Enter real liquid terrain. Even a long wait must stop at the first fatal
/// second rather than silently granting more time to other simulation systems.
#[test]
fn lava_burns_and_interrupts_a_long_wait() {
    let mut w = bare(bn(), ".L");
    w.enable_environment(Calendar::default(), 9).unwrap();
    assert_eq!(w.field_at(p(1), Fire), 3);
    assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
    assert!(w.hp() < 100);
    w.advance_time(90 * MINUTE).unwrap();
    assert_eq!(w.hp(), 0);
    assert_eq!(w.elapsed_moves(), 900);
}

/// The loss of health alone does not tell what caused it. Stand in each gas
/// until it hurts and ask for the cause. Then stand in clean air until the
/// illness hurts, when no gas is left to blame. The next action forgets it.
#[test]
fn damage_without_an_attacker_has_a_cause() {
    use EnvironmentalHarm::{Poison, Radiation, Smoke};
    let data = fixture(15, false);
    let hurt = |w: &mut World<'_>| {
        for _ in 0..600 {
            w.advance_time(100).unwrap();
            if w.damage_taken() > 0 {
                return w.environmental_harm();
            }
            assert_eq!(w.environmental_harm(), None);
        }
        panic!("no damage");
    };
    for (field, level, harm) in [
        (FieldKind::Smoke, 3, Smoke),
        (FieldKind::ToxicGas, 3, Poison),
        (FieldKind::NuclearGas, 3, Radiation),
    ] {
        let mut w = game(&data, "i", 1);
        w.add_field(p(0), field, level).unwrap();
        assert_eq!(hurt(&mut w), Some(harm), "{field:?}");
    }
    for (sick, harm) in [
        ("smoke", Smoke),
        ("poison", Poison),
        ("radiation", Radiation),
    ] {
        let mut w = game(&data, "i", 1);
        let mut state = save(&w);
        state["environment"]["exposure"][sick] = json!(200);
        w.restore_snapshot(&serde_json::from_value(state).unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(hurt(&mut w), Some(harm), "{sick}");
        w.advance_time(100).unwrap();
        assert_eq!((w.damage_taken(), w.environmental_harm()), (0, None));
    }
}

/// Radiation and field age use the global clock, including partial seconds.
/// Replaying a saved suffix must not resample past exposure.
#[test]
fn radiation_replays_and_parked_clouds_decay() {
    let data = fixture(15, false);
    let mut w = game(&data, "ii", 43);
    w.add_field(p(0), NuclearGas, 2).unwrap();
    w.add_field(p(1), Smoke, 2).unwrap();
    w.advance_time(853).unwrap();
    let mut other = game(&data, "ii", 43);
    other
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    w.advance_time(1394).unwrap();
    for n in [44, 300, 200, 850] {
        other.advance_time(n).unwrap();
    }
    assert!(w.exposure().unwrap().radiation > 0);
    assert_eq!(save(&w), save(&other));
    w.enter_zone("shed", Some(bare(&data, ".."))).unwrap();
    assert_eq!(w.fields_at(p(0)).count(), 0);
    w.advance_time(5 * MINUTE).unwrap();
    let mut copy = game(&data, "ii", 43);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| Ok(bare(&data, "..")))
        .unwrap();
    copy.enter_zone("valley", None).unwrap();
    assert_eq!(copy.field_at(p(1), Smoke), 0);
    assert_eq!(copy.field_at(p(0), NuclearGas), 2);
}

/// Invalid age, dose, map locations and incompatible generation seeds are
/// rejected before replacing a fresh receiving world.
#[test]
fn invalid_environment_is_rejected_atomically() {
    let data = fixture(15, false);
    let mut w = game(&data, "...", 1);
    let clean = save(&w);
    assert!(w.add_field(p(3), Fire, 2).is_err());
    assert!(w.add_field(p(1), Smoke, 0).is_err());
    assert_eq!(save(&w), clean);
    w.add_field(p(2), Fire, 2).unwrap();
    for (field, n) in [
        ("/environment/exposure/wetness", 101),
        ("/environment/here/2/fd_fire/intensity", 4),
        ("/environment/here/2/fd_fire/age", 1800),
    ] {
        let mut broken = save(&w);
        *broken.pointer_mut(field).unwrap() = json!(n);
        let mut fresh = game(&data, "...", 1);
        assert!(fresh
            .restore_snapshot(&serde_json::from_value(broken).unwrap(), |_| unreachable!())
            .is_err());
        assert_eq!(save(&fresh), clean);
    }
    let mut fresh = game(&data, "...", 2);
    assert!(fresh
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .is_err());
}

/// Fire casts light on its surroundings and uses a monster's innate heat
/// protection. A stationary fireproof target survives beside a regular one.
#[test]
fn a_fire_does_not_harm_a_fireproof_monster() {
    let data = fixture(15, false);
    let mut w = bare(&data, "........");
    let clock = Calendar::new(0, 0, 14).unwrap();
    w.enable_senses(clock).unwrap();
    w.enable_environment(clock, 1).unwrap();
    w.spawn_monster(p(5), "target").unwrap();
    w.spawn_monster(p(6), "proof").unwrap();
    assert!(!w.can_see(p(5)));
    w.add_field(p(5), Fire, 3).unwrap();
    w.add_field(p(6), Fire, 3).unwrap();
    assert_eq!(w.light_at(p(5)), 160);
    assert!(w.can_see(p(5)));
    w.advance_time(SECOND).unwrap();
    assert_eq!(w.monsters().len(), 1);
    assert_eq!(w.monsters()[0].position, p(6));
    assert_eq!(w.monsters()[0].hp, 12);
}

/// Enabling perception before or after climate must remember identical
/// terrain. Clearing the glyphs without their cache used to erase it all.
#[test]
fn climate_order_and_resume_preserve_starting_map_memory() {
    let data = fixture(15, true);
    let clock = Calendar::default();
    let start = |first| {
        let mut w = bare(&data, "....................");
        if first {
            w.enable_senses(clock).unwrap();
        }
        w.enable_environment(clock, 42).unwrap();
        if !first {
            w.enable_senses(clock).unwrap();
        }
        w
    };
    let first = start(true);
    let mut second = start(false);
    assert!(first.known_tiles() > 0);
    assert_eq!(save(&first), save(&second));
    second
        .restore_snapshot(&first.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(save(&first), save(&second));
}

/// A spent matchbook cannot start a fire. A burning tile with two fields
/// keeps its smoke after the last flame is doused, and lava cannot be doused.
#[test]
fn fire_work_validates_fuel_water_and_lava_before_spending_turns() {
    let data = bn();
    let mut w = game(data, "..L", 42);
    let book = w.place_single_by_id(p(1), "matches").unwrap();
    w.set_initial_charge(book, 0).unwrap();
    let fuel = w.place_single_by_id(p(1), "stick").unwrap();
    let initial = save(&w);
    assert!(w.ignite_at(p(1)).is_err());
    assert!(w.instance(fuel).is_some());
    assert_eq!(initial, save(&w));
    w.add_field(p(1), Fire, 2).unwrap();
    w.add_field(p(1), Smoke, 1).unwrap();
    let before = save(&w);
    assert!(w.extinguish_at(p(1)).is_err());
    assert_eq!(before, save(&w));
    let bottle = w.place_single_by_id(p(1), "bottle_plastic").unwrap();
    let liquid = w
        .place_liquid(bottle, data.item_kind("water").unwrap(), 2)
        .unwrap();
    w.extinguish_at(p(1)).unwrap();
    assert_eq!(w.contents(bottle).unwrap().id, liquid);
    assert_eq!(w.field_at(p(1), Fire), 1);
    w.extinguish_at(p(1)).unwrap();
    assert!(w.contents(bottle).is_none());
    assert_eq!(w.field_at(p(1), Fire), 0);
    assert_eq!(w.field_at(p(1), Smoke), 1);
    let mut lava = game(data, "..L", 42);
    let bottle = lava.place_single_by_id(p(1), "bottle_plastic").unwrap();
    lava.place_liquid(bottle, data.item_kind("water").unwrap(), 2)
        .unwrap();
    assert_eq!(lava.apply(Action::Step(Direction::East)), Outcome::Moved);
    let before = save(&lava);
    assert!(lava.extinguish_at(p(2)).is_err());
    assert_eq!(before, save(&lava));
}

/// Rain extinguishes an outdoor fire while the survivor is away. An inside
/// fire ages only once after reload, also dimming the opposite stair.
#[test]
fn layered_floors_age_parked_fields_on_the_weather_clock() {
    let data = fixture(15, true);
    let initial = || {
        let mut w = game(&data, ">ii#.", 1);
        w.enable_layered_floors(None).unwrap();
        w
    };
    let lower = || bare(&data, "<iiii");
    let mut w = initial();
    w.add_field(p(0), Fire, 2).unwrap();
    w.add_field(p(4), Fire, 1).unwrap();
    w.enter_zone_at("level/0/0/-1", Some(lower()), p(0))
        .unwrap();
    assert_eq!(w.light_at(p(0)), 30);
    w.advance_time(29 * MINUTE + 1).unwrap();
    let state = save(&w);
    let above = &state["environment"]["parked"]["valley"];
    assert_eq!(above["0"]["fd_fire"]["age"], 1740);
    assert!(above.get("4").is_none());
    let mut other = initial();
    other
        .restore_snapshot(&w.snapshot().unwrap(), |_| Ok(lower()))
        .unwrap();
    for zone in [&mut w, &mut other] {
        zone.advance_time(MINUTE - 1).unwrap();
        assert_eq!(zone.light_at(p(0)), 10);
        zone.enter_zone_at("valley", None, p(0)).unwrap();
        assert_eq!(zone.field_at(p(0), Fire), 1);
        assert_eq!(zone.field_age_at(p(0), Fire), Some(0));
        assert_eq!(zone.field_at(p(4), Fire), 0);
    }
    assert_eq!(save(&w), save(&other));
}
