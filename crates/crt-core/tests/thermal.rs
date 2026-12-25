//! Minute-boundary exposure in the production weather and equipment paths.
use crt_core::{
    Action, BodyTemperature, Calendar, Catalog, Direction, EnvironmentalHarm, MapSpec, Outcome,
    Point, Survivor,
    ThermalPart::{self, *},
    World,
};
use serde_json::{json, Value};
use std::path::Path;

const MIN: u32 = 6000;

fn climate(temp: i16, rain: bool, wind_resist: u8) -> Catalog {
    let weather = if rain { "downpour" } else { "clear" };
    Catalog::from_json(&json!([
        {"type":"terrain","id":"t_dirt","name":"soil","move_cost":2,"symbol":".","flags":["TRANSPARENT"]},
        {"type":"terrain","id":"t_floor","copy-from":"t_dirt","roof":"roof"},
        {"type":"terrain","id":"t_water_sh","copy-from":"t_dirt","flags":["TRANSPARENT","SWIMMABLE"]},
        {"type":"terrain","id":"t_water_dp","copy-from":"t_dirt","flags":["TRANSPARENT","SWIMMABLE","DEEP_WATER"]},
        {"type":"base_weather","id":"default","spring_temp":temp,"summer_temp":temp,"autumn_temp":temp,"winter_temp":temp,
         "base_wind":"0 km/h","base_wind_season_variation":100,"temperature_noise_amplitude":0,"temperature_daily_amplitude":0,
         "weather_types":[weather]},
        {"type":"weather_type","id":"downpour","precip":"heavy","rains":true},
        {"type":"weather_type","id":"clear","precip":"none"},
        {"type":"material","id":"fabric","chip_resist":2,"wind_resist":wind_resist,"warmth_when_wet":0.5},
        {"type":"material","id":"cloth","copy-from":"fabric"},
        {"type":"ARMOR","id":"jacket_leather","name":"raincoat","weight":"500 g","volume":"1 L","material_thickness":3,
         "covers":["torso","arms"],"material":"fabric","coverage":100,"warmth":50,"flags":["WATERPROOF"]},
        {"type":"ARMOR","id":"mitten","name":"mitten","weight":"80 g","volume":"100 ml","material_thickness":1,
         "covers":"hand_l","material":"cloth","coverage":90,"warmth":60},
        {"type":"ARMOR","id":"boot","name":"boot","weight":"80 g","volume":"100 ml","material_thickness":1,
         "covers":"foot_r","material":"cloth","coverage":100,"warmth":25,"flags":["WATERPROOF"]}
    ]).to_string()).unwrap()
}
fn world<'a>(data: &'a Catalog, row: &str, regional: bool) -> World<'a> {
    let spec: MapSpec = serde_json::from_value(json!({"rows":[row],"fill_ter":"t_dirt",
        "terrain":{"i":"t_floor","s":"t_water_sh","d":"t_water_dp"}}))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    w.seed_combat(42);
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
        .unwrap();
    if regional {
        w.enable_thermoregulation().unwrap();
    }
    w
}
fn body(w: &World<'_>, p: ThermalPart) -> BodyTemperature {
    w.exposure().unwrap().parts.unwrap()[p as usize]
}
fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn restore(w: &mut World<'_>, data: &Value) -> anyhow::Result<()> {
    w.restore_snapshot(&serde_json::from_value(data.clone())?, |_| unreachable!())
}
fn dress(w: &mut World<'_>, gear: &[&str]) {
    let items = gear
        .iter()
        .map(|name| {
            let kind = w.map().catalog().item_kind(name).unwrap();
            (kind, w.give_starting_item(kind).unwrap())
        })
        .collect::<Vec<_>>();
    for (kind, id) in items {
        assert_eq!(w.apply(Action::ToggleInstance(id)), Outcome::Worn(kind));
    }
}

/// A roof keeps all parts dry, a raincoat only its sleeves and torso. A wet
/// left mitten retains half its warmth and shields just its own side from wind.
#[test]
fn rain_uses_coverage_material_and_layer_for_each_part() {
    let data = climate(12, true, 80);
    let mut w = world(&data, "..", true);
    let mut indoors = world(&data, "ii", true);
    dress(&mut w, &["jacket_leather", "mitten"]);
    assert_eq!(w.thermal_clothing().unwrap()[HandL as usize].warmth, 60);
    w.advance_time(15 * MIN).unwrap();
    indoors.advance_time(15 * MIN).unwrap();
    for part in ThermalPart::ALL {
        let wet = if matches!(part, Torso | ArmL | ArmR) {
            0
        } else {
            100
        };
        assert_eq!(body(&w, part).wetness, wet, "{part:?}");
        assert_eq!(body(&indoors, part).wetness, 0);
    }
    let before = save(&w);
    let layers = w.thermal_clothing().unwrap();
    assert_eq!(layers[HandL as usize].wind_resist, 70);
    assert_eq!(layers[HandL as usize].warmth, 30);
    assert_eq!(layers[HandR as usize].warmth, 0);
    assert!(body(&w, HandL).centi_c > body(&w, HandR).centi_c);
    assert_eq!(w.exposure().unwrap().wetness, 73);
    assert_eq!(save(&w), before);
}

/// Wading immerses only legs and feet, while deeper water soaks every
/// unprotected part. A waterproof right boot must not protect the left foot.
#[test]
fn depth_changes_the_immersed_parts() {
    let data = climate(12, false, 80);
    for row in ["ss", "dd"] {
        let mut w = world(&data, row, true);
        dress(&mut w, &["boot"]);
        w.advance_time(MIN).unwrap();
        for part in ThermalPart::ALL {
            let soaked = part != FootR && (row == "dd" || matches!(part, LegL | LegR | FootL));
            assert_eq!(
                body(&w, part).wetness,
                if soaked { 100 } else { 0 },
                "{row} {part:?}"
            );
        }
        assert!(body(&w, FootL).centi_c < body(&w, FootR).centi_c);
    }
}

/// Only exposed extremities suffer frostbite. Splitting time across a save
/// must preserve damage rolls, then sheltered recovery must thaw the hands.
#[test]
fn frostbite_tracks_the_clock_and_thawing_hurts() {
    let data = climate(-20, false, 80);
    let fresh = || world(&data, ".i", true);
    let mut whole = fresh();
    let mut partial = fresh();
    let speed = whole.speed();
    whole.advance_time(18 * MIN).unwrap();
    partial.advance_time(MIN - 1).unwrap();
    assert_eq!(body(&partial, FootL).centi_c, 3700);
    let mut resumed = fresh();
    restore(&mut resumed, &save(&partial)).unwrap();
    resumed.advance_time(1).unwrap();
    resumed.advance_time(17 * MIN).unwrap();
    assert_eq!(save(&whole), save(&resumed));
    assert!(whole.speed() < speed);
    assert!(whole.survivor().unwrap().stamina < whole.stamina_max());
    assert!(whole.hp() < 100);
    assert!(body(&whole, Torso).cold() >= 2);
    for part in ThermalPart::ALL {
        assert_eq!(
            body(&whole, part).frostbite(),
            if matches!(part, Mouth | HandL | HandR | FootL | FootR) {
                2
            } else {
                0
            }
        );
    }
    assert_eq!(resumed.apply(Action::Step(Direction::East)), Outcome::Moved);
    resumed.advance_time(5 * MIN).unwrap();
    assert!(body(&resumed, HandL).recovering);
    assert!(resumed.injuries().unwrap().pain() > 0);
    resumed.advance_time(20 * MIN).unwrap();
    assert_eq!(body(&resumed, HandL).frostbite_timer, 0);
    assert!(!body(&resumed, HandL).recovering);
}

/// The torso cools enough to wake a sleeper before any tissue damage.
#[test]
fn low_core_temperature_wakes_a_tired_survivor() {
    let data = climate(-20, false, 80);
    let mut w = world(&data, "..", true);
    let mut tired = save(&w);
    tired["needs"]["fatigue"] = json!(300);
    restore(&mut w, &tired).unwrap();
    w.sleep(30 * MIN).unwrap();
    assert!(w.elapsed_moves() < u64::from(10 * MIN));
    assert!(body(&w, Torso).centi_c <= 3400);
    assert_eq!(w.hp(), 100);
    assert!(w.needs().unwrap().fatigue > 0);
}

/// Compare an extreme heat wave with ordinary weather at the same clock
/// reading to isolate extra thirst, pain and reduced work capacity.
#[test]
fn overheating_raises_thirst_and_pain() {
    let heat = climate(65, false, 80);
    let mild = climate(19, false, 80);
    let mut hot = world(&heat, "..", true);
    let mut control = world(&mild, "..", true);
    for w in [&mut hot, &mut control] {
        w.advance_time(30 * MIN).unwrap();
    }
    assert!(body(&hot, Torso).hot() >= 2);
    assert!(hot.speed() < control.speed());
    assert!(hot.survivor().unwrap().stamina < control.survivor().unwrap().stamina);
    assert!(hot.needs().unwrap().thirst > control.needs().unwrap().thirst);
    assert!(hot.injuries().unwrap().pain() > control.injuries().unwrap().pain());
}

/// The limbs lose health a point at a time, which looks like any other wound.
/// The cause must be the body temperature, with one temperature for the whole
/// body as well as with one for each part.
#[test]
fn damage_from_the_body_temperature_names_cold_or_heat() {
    for (temp, harm) in [
        (-40, EnvironmentalHarm::Cold),
        (80, EnvironmentalHarm::Heat),
    ] {
        let data = climate(temp, false, 80);
        for regional in [false, true] {
            let mut w = world(&data, "..", regional);
            let hurt = (0..180).any(|_| {
                w.advance_time(MIN).unwrap();
                w.damage_taken() > 0
            });
            assert!(hurt, "{temp} {regional}");
            assert_eq!(w.environmental_harm(), Some(harm), "{temp} {regional}");
        }
    }
}

/// Thermal material changes invalidate only the new rules. No existing save
/// may silently gain, lose or reorder body parts or forge summary readings.
#[test]
fn saves_bind_the_temperature_model_and_its_materials() {
    let data = climate(12, false, 80);
    let other = climate(12, false, 60);
    let legacy = save(&world(&data, "..", false));
    assert!(legacy["environment"]["exposure"].get("parts").is_none());
    restore(&mut world(&other, "..", false), &legacy).unwrap();
    let mut w = world(&data, "..", true);
    w.advance_time(MIN).unwrap();
    let valid = save(&w);
    let fresh = || world(&data, "..", true);
    restore(&mut fresh(), &valid).unwrap();
    assert!(restore(&mut world(&other, "..", true), &valid).is_err());
    assert!(restore(&mut fresh(), &legacy).is_err());
    assert!(restore(&mut world(&data, "..", false), &valid).is_err());
    for (path, value) in [
        ("parts", Value::Null),
        ("parts/1/part", json!("torso")),
        ("parts/0/centi_c", json!(3700)),
        ("parts/1/centi_c", json!(5501)),
        ("parts/0/wetness", json!(101)),
        ("parts/1/frostbite_timer", json!(120)),
        ("parts/7/frostbite_timer", json!(4201)),
        ("parts/7/recovering", json!(true)),
        ("wetness", json!(20)),
    ] {
        let mut bad = valid.clone();
        *bad.pointer_mut(&format!("/environment/exposure/{path}"))
            .unwrap() = value;
        assert!(restore(&mut fresh(), &bad).is_err(), "{path}");
    }
}

/// Equip real winter clothing through inventory actions. Replacing boots
/// cannot double insulation or turn a glove into protection for the arm.
#[test]
fn bn_winter_gear_is_wearable_and_survives_reload() {
    let data =
        Catalog::load_for_mission(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
            .unwrap();
    let fresh = || world(&data, "..", true);
    let mut w = fresh();
    let boots = data.item_kind("boots_winter").unwrap();
    assert!(world(&data, "..", false).armor_stats(boots).is_none());
    let rubber = data.item_kind("boots_rubber").unwrap();
    let swap = w.give_starting_item(rubber).unwrap();
    dress(&mut w, &["boots_winter", "gloves_winter"]);
    let layers = w.thermal_clothing().unwrap();
    for part in [FootL, FootR] {
        assert_eq!(layers[part as usize].warmth, 80);
        assert!(layers[part as usize].waterproof);
    }
    for part in [HandL, HandR] {
        assert_eq!(layers[part as usize].warmth, 70);
    }
    assert_eq!(layers[ArmL as usize].warmth, 0);
    let mut resumed = fresh();
    restore(&mut resumed, &save(&w)).unwrap();
    assert_eq!(resumed.thermal_clothing().unwrap(), layers);
    assert_eq!(
        resumed.apply(Action::ToggleInstance(swap)),
        Outcome::Worn(rubber)
    );
    assert_eq!(
        resumed.thermal_clothing().unwrap()[FootL as usize].warmth,
        10
    );
    assert_eq!(resumed.worn_armor_ids().count(), 2);
}

/// Enter deep water before a minute boundary, save the immediate soaking
/// and compare drying beside a real fire with the same rest away from heat.
#[test]
fn swimming_soaks_immediately_and_a_nearby_fire_drives_off_water() {
    let data = climate(12, false, 80);
    let start = || {
        let mut w = world(&data, ".di.", true);
        w.enable_mobility(3).unwrap();
        w
    };
    let mut w = start();
    dress(&mut w, &["boot"]);
    assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
    assert!(w.elapsed_moves() < u64::from(MIN));
    assert!(w.swimming());
    assert_eq!(body(&w, FootR).wetness, 0);
    assert_eq!(body(&w, Torso).wetness, 100);
    let mut recovering = start();
    restore(&mut recovering, &save(&w)).unwrap();
    assert_eq!(
        recovering.apply(Action::Step(Direction::East)),
        Outcome::Moved
    );
    let mut control = recovering.clone();
    recovering
        .add_field(Point { x: 3, y: 0 }, crt_core::FieldKind::Fire, 1)
        .unwrap();
    for survivor in [&mut recovering, &mut control] {
        survivor.advance_time(5 * MIN).unwrap();
    }
    assert_eq!(body(&recovering, Torso).wetness, 85);
    assert_eq!(body(&control, Torso).wetness, 95);
    assert!(body(&recovering, Torso).centi_c > body(&control, Torso).centi_c);
}

/// What: cold HP damage emits `WorldNews::ColdHarm` (hypothermia for whole-body
/// exposure and frostbite on frozen extremities) and emits nothing when warm.
/// Why: P1-8 survival UX requires explicit hypothermia/frostbite warning logs
/// whenever cold deals HP damage.
/// How: advance in `-40C` weather for both `regional = false` and `true` until
/// HP drops, inspect `take_news()`, and verify mild `19C` weather stays silent.
#[test]
fn cold_damage_emits_hypothermia_and_frostbite_world_news() {
    let mild = climate(19, false, 80);
    let mut warm = world(&mild, "..", true);
    warm.advance_time(30 * MIN).unwrap();
    assert!(warm
        .take_news()
        .into_iter()
        .all(|n| !matches!(n, crt_core::WorldNews::ColdHarm { .. })));

    let cold = climate(-40, false, 80);
    let mut whole = world(&cold, "..", false);
    let mut saw_hypothermia = false;
    for _ in 0..180 {
        whole.advance_time(MIN).unwrap();
        let news = whole.take_news();
        if whole.damage_taken() > 0 {
            saw_hypothermia = news.iter().any(|n| {
                matches!(
                    n,
                    crt_core::WorldNews::ColdHarm {
                        part: crt_core::BodyPart::Torso,
                        frostbite: false
                    }
                )
            });
            break;
        }
    }
    assert!(saw_hypothermia, "expected hypothermia ColdHarm news");

    let mut regional = world(&cold, "..", true);
    let mut saw_frostbite = false;
    for _ in 0..180 {
        regional.advance_time(MIN).unwrap();
        let news = regional.take_news();
        if regional.damage_taken() > 0 {
            saw_frostbite = news.iter().any(|n| {
                matches!(
                    n,
                    crt_core::WorldNews::ColdHarm {
                        frostbite: true,
                        ..
                    }
                )
            });
            break;
        }
    }
    assert!(saw_frostbite, "expected frostbite ColdHarm news");
}
