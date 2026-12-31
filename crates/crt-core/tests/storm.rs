//! Snow, thunder and lightning through the ordinary clock, clothes and saves.
use crt_core::{Action, Calendar, Catalog, MapSpec, Outcome, Point, Survivor, ThermalPart, World};
use crt_core::{ThermalPart::*, Wave};
use serde_json::{json, Value};

const SECOND: u32 = 100;
const MIN: u32 = 60 * SECOND;

/// One endless weather with the given effects.
fn sky(weather: Value) -> Catalog {
    let mut kind = json!({"type":"weather_type","id":"storm","precip":"heavy"});
    for (key, value) in weather.as_object().unwrap() {
        kind[key] = value.clone();
    }
    let coat = |id: &str, warmth: i32, flags: Value| {
        json!({"type":"ARMOR","id":id,"name":id,"weight":"500 g","volume":"1 L","material":"cloth",
            "material_thickness":3,"covers":["torso","arms"],"coverage":100,"warmth":warmth,"flags":flags})
    };
    Catalog::from_json(
        &json!([
            {"type":"terrain","id":"t_dirt","name":"soil","move_cost":2,"symbol":".","flags":["TRANSPARENT"]},
            {"type":"terrain","id":"t_floor","copy-from":"t_dirt","roof":"roof"},
            {"type":"base_weather","id":"default","spring_temp":-5,"summer_temp":-5,"autumn_temp":-5,"winter_temp":-5,
             "base_wind":"0 km/h","base_wind_season_variation":100,"temperature_noise_amplitude":0,"temperature_daily_amplitude":0,
             "weather_types":["storm"]},
            {"type":"material","id":"cloth","chip_resist":2,"wind_resist":80},
            kind,
            coat("jacket_leather", 0, json!(["WATERPROOF"])),
            coat("parka", 100, json!([])),
            coat("raincoat", 0, json!(["RAINPROOF"])),
            coat("earmuffs", 0, json!(["DEAF"])),
            {"type":"GENERIC","id":"umbrella","name":"umbrella","weight":"500 g","volume":"1 L",
             "longest_side":"80 cm","bashing":2,"flags":["RAIN_PROTECT"]}
        ])
        .to_string(),
    )
    .unwrap()
}
fn snow(wet: i32) -> Catalog {
    sky(json!({"effects":[{"name":"wet","intensity":wet}]}))
}
fn storm() -> Catalog {
    sky(json!({"rains":true,"light_modifier":-45,"effects":[
        {"name":"thunder","intensity":20},{"name":"lightning","intensity":40}]}))
}

#[derive(Clone, Copy)]
struct Setup {
    row: &'static str,
    seed: u64,
    wave: Option<Wave>,
}
const NEW: Setup = Setup {
    row: "...i",
    seed: 42,
    wave: Some(Wave::CURRENT),
};

/// A survivor on the first square at midnight.
fn world(data: &Catalog, with: Setup) -> anyhow::Result<World<'_>> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":[with.row],"fill_ter":"t_dirt","terrain":{"i":"t_floor"}
    }))?;
    let mut w = World::new(spec.build(data)?, Point { x: 0, y: 0 })?;
    if let Some(wave) = with.wave {
        w.enable_wave(wave)?;
    }
    w.seed_combat(42);
    w.set_survivor(Survivor::new(data))?;
    w.enable_injuries()?;
    w.enable_combat()?;
    let calendar = Calendar::new(0, 0, 14)?;
    w.enable_environment(calendar, with.seed)?;
    w.enable_thermoregulation()?;
    w.enable_senses(calendar)?;
    Ok(w)
}
fn wet(w: &World<'_>, part: ThermalPart) -> u8 {
    w.exposure().unwrap().parts.unwrap()[part as usize].wetness
}
fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn resume<'a>(data: &'a Catalog, with: Setup, saved: &Value) -> anyhow::Result<World<'a>> {
    let mut w = world(data, with)?;
    w.restore_snapshot(&serde_json::from_value(saved.clone())?, |_| unreachable!())?;
    Ok(w)
}
fn take(w: &mut World<'_>, id: &str) -> (crt_core::Item, u64) {
    let kind = w.map().catalog().item_kind(id).unwrap();
    (kind, w.give_starting_item(kind).unwrap())
}
fn wear(w: &mut World<'_>, id: &str) {
    let (kind, item) = take(w, id);
    assert_eq!(w.apply(Action::ToggleInstance(item)), Outcome::Worn(kind));
}

/// BN's snow wets the upper body to twice its intensity and goes on to the
/// legs only once the torso is half soaked. Wait through light and heavy
/// snow and compare the parts. Hands, feet and mouth stay dry in both.
#[test]
fn snow_soaks_the_body_up_to_its_own_limit() {
    for (intensity, body, legs) in [(10, 20, 0), (40, 80, 80)] {
        let data = snow(intensity);
        let mut w = world(&data, NEW).unwrap();
        let mut most = [0; 11];
        for _ in 0..200 {
            w.advance_time(6 * SECOND).unwrap();
            for part in ThermalPart::ALL {
                most[part as usize] = wet(&w, part).max(most[part as usize]);
            }
        }
        for part in ThermalPart::ALL {
            let limit = match part {
                Torso | Head | ArmL | ArmR => body,
                LegL | LegR => legs,
                _ => 0,
            };
            assert_eq!(most[part as usize], limit, "{intensity} {part:?}");
        }
    }
}

/// BN rolls once in six turns: 11 in 61 for a bare body in a snowstorm, and
/// 11 in 141 under a parka of warmth 100 on the torso. Take the first roll of
/// many seeds and check both rates.
#[test]
fn warm_clothes_slow_the_snow_down() {
    let data = snow(40);
    let soaked = |parka: bool| {
        (0..1500)
            .filter(|&seed| {
                let mut w = world(&data, Setup { seed, ..NEW }).unwrap();
                if parka {
                    wear(&mut w, "parka");
                }
                let before = w.elapsed_moves() as u32;
                assert!(before < 6 * SECOND, "dressing took too long");
                w.advance_time(5 * SECOND - before).unwrap();
                assert_eq!(wet(&w, Torso), 0);
                w.advance_time(SECOND).unwrap();
                wet(&w, Torso) > 0
            })
            .count()
    };
    // Expect 270 and 117, with standard deviations of 15 and 10.
    assert!((220..320).contains(&soaked(false)));
    assert!((80..155).contains(&soaked(true)));
}

/// A roof and an open umbrella keep all snow away. A waterproof jacket keeps
/// its own parts dry and leaves the head wet. A rain coat stops most rolls,
/// but BN lets one in fifty through.
#[test]
fn roofs_and_rain_gear_keep_snow_off() {
    let data = snow(40);
    let indoors = Setup { row: "ii", ..NEW };
    let mut w = world(&data, indoors).unwrap();
    w.advance_time(20 * MIN).unwrap();
    assert_eq!(w.exposure().unwrap().wetness, 0);

    let mut w = world(&data, NEW).unwrap();
    let (_, umbrella) = take(&mut w, "umbrella");
    w.apply(Action::ToggleInstance(umbrella));
    assert_eq!(w.weapon_instance(), Some(umbrella));
    w.advance_time(20 * MIN).unwrap();
    assert_eq!(w.exposure().unwrap().wetness, 0);

    let mut w = world(&data, NEW).unwrap();
    wear(&mut w, "jacket_leather");
    w.advance_time(20 * MIN).unwrap();
    assert_eq!((wet(&w, Torso), wet(&w, ArmL), wet(&w, LegL)), (0, 0, 0));
    assert!(wet(&w, Head) >= 78);

    let wet_minutes = |coat: Option<&str>| {
        let mut w = world(&data, NEW).unwrap();
        if let Some(coat) = coat {
            wear(&mut w, coat);
        }
        (0..120)
            .filter(|_| {
                w.advance_time(MIN).unwrap();
                wet(&w, Torso) == 79
            })
            .count()
    };
    let (bare, coated) = (wet_minutes(None), wet_minutes(Some("raincoat")));
    assert!(bare > 80 && (1..20).contains(&coated), "{bare} {coated}");
}

/// Lightning turns a dark night into BN's cloudy daylight for one turn. Wait
/// turn by turn at midnight. The light, the report and the dark turn after it
/// must agree, while the room beside the field gets no light of its own.
#[test]
fn a_flash_lights_the_open_sky_for_one_turn() {
    let data = storm();
    let mut w = world(&data, NEW).unwrap();
    let dark = w.ambient_light();
    assert!(dark < 10);
    let (mut flashes, mut rumbles) = (0, 0);
    let mut last = (None, None);
    while w.elapsed_moves() < 200_000 {
        // The cold slows the survivor, so a wait can end between two turns.
        w.apply(Action::Wait);
        let report = w.storm_report().unwrap_or_default();
        let flash = report.lightning == Some(w.elapsed_moves() / 100);
        assert_eq!(w.ambient_light(), if flash { 55 } else { dark });
        assert_eq!(w.light_at(Point { x: 1, y: 0 }), w.ambient_light());
        assert!(w.light_at(Point { x: 3, y: 0 }) <= w.ambient_light());
        flashes += u32::from(report.lightning != last.0);
        rumbles += u32::from(report.thunder != last.1);
        last = (report.lightning, report.thunder);
    }
    // One in forty and one in twenty of 2000 turns.
    assert!((25..80).contains(&flashes), "{flashes}");
    assert!((65..140).contains(&rumbles), "{rumbles}");
}

/// A long wait must meet the same storm as short ones. Compare the complete
/// saves, which hold wetness, health and every tile that a flash revealed.
#[test]
fn a_split_wait_sees_the_same_storm() {
    for data in [storm(), snow(40)] {
        let far = Setup {
            row: "..............................",
            ..NEW
        };
        let mut long = world(&data, far).unwrap();
        let before = long.known_tiles();
        let mut short = long.clone();
        long.advance_time(10 * MIN).unwrap();
        for _ in 0..240 {
            short.advance_time(250).unwrap();
        }
        assert_eq!(save(&long), save(&short));
        if data.weather_at(Calendar::default(), 1, 0).rain {
            assert!(long.known_tiles() > before);
        }
    }
}

/// Save during a flash and in the middle of a snowfall. The resumed game must
/// show the same light and report and then play on to the same result.
#[test]
fn a_resumed_storm_goes_on_unchanged() {
    let data = storm();
    let mut w = world(&data, NEW).unwrap();
    while w.storm_report().and_then(|r| r.lightning).is_none() {
        w.advance_time(SECOND).unwrap();
    }
    let snowfall = snow(40);
    let mut white = world(&snowfall, NEW).unwrap();
    white.advance_time(3 * MIN + 250).unwrap();
    assert!(wet(&white, Torso) > 0);
    for (data, mut w) in [(&data, w), (&snowfall, white)] {
        let saved = save(&w);
        let mut next = resume(data, NEW, &saved).unwrap();
        assert_eq!(save(&next), saved);
        assert_eq!(next.ambient_light(), w.ambient_light());
        assert_eq!(next.storm_report(), w.storm_report());
        for w in [&mut w, &mut next] {
            w.advance_time(50).unwrap();
            w.advance_time(4 * MIN).unwrap();
        }
        assert_eq!(save(&next), save(&w));
    }
}

/// The report names seconds, and the forecast tells which of them had a
/// storm. Reject a made-up second, an empty report and changed weather data.
#[test]
fn a_forged_storm_is_refused() {
    let data = storm();
    let mut w = world(&data, NEW).unwrap();
    w.advance_time(10 * MIN).unwrap();
    let saved = save(&w);
    let report = w.storm_report().unwrap();
    assert!(resume(&data, NEW, &saved).is_ok());
    for (key, second) in [("thunder", report.thunder), ("lightning", report.lightning)] {
        for forged in [second.unwrap() + 1, 0, 1_000_000] {
            let mut bad = saved.clone();
            bad["environment"]["storm"][key] = json!(forged);
            let error = resume(&data, NEW, &bad).expect_err("refused").to_string();
            assert!(error.contains("invalid storm report"), "{error}");
        }
    }
    let mut empty = saved.clone();
    empty["environment"]["storm"] = json!({});
    assert!(resume(&data, NEW, &empty).is_err());

    let other = sky(json!({"rains":true,"light_modifier":-45,"effects":[
        {"name":"thunder","intensity":20},{"name":"lightning","intensity":41}]}));
    let error = resume(&other, NEW, &saved).expect_err("refused");
    assert!(error.to_string().contains("rules changed"), "{error}");
}

/// Ear protection keeps thunder from the survivor, but not lightning.
#[test]
fn the_deaf_only_see_the_storm() {
    let data = storm();
    let mut w = world(&data, NEW).unwrap();
    let mut deaf = w.clone();
    wear(&mut deaf, "earmuffs");
    for w in [&mut w, &mut deaf] {
        w.advance_time(10 * MIN).unwrap();
    }
    assert!(w.storm_report().unwrap().thunder.is_some());
    let muffled = deaf.storm_report().unwrap();
    assert!(muffled.thunder.is_none() && muffled.lightning.is_some());
}

/// Games from before this wave get no snow, thunder or flash, and their saves
/// gain no field. Rain without other effects plays the same in both.
#[test]
fn older_games_and_plain_rain_do_not_change() {
    let wave_0 = Wave::of_release("0.207.0");
    for data in [storm(), snow(40)] {
        for wave in [None, wave_0] {
            let mut w = world(&data, Setup { wave, ..NEW }).unwrap();
            let dark = w.ambient_light();
            let raining = w.weather().unwrap().rain;
            for _ in 0..300 {
                w.advance_time(SECOND).unwrap();
                assert_eq!((w.ambient_light(), w.storm_report()), (dark, None));
                assert!(raining || w.exposure().unwrap().wetness == 0);
            }
            assert!(save(&w)["environment"].get("storm").is_none());
        }
    }
    for acidic in [false, true] {
        let data = sky(json!({"rains":true,"acidic":acidic}));
        // The new rules show one square more at night, so the map ends before it.
        let row = "..i";
        let [old, new] = [wave_0, NEW.wave].map(|wave| {
            let mut w = world(&data, Setup { row, wave, ..NEW }).unwrap();
            w.advance_time(30 * MIN + 250).unwrap();
            let mut saved = save(&w);
            saved.as_object_mut().unwrap().remove("wave").unwrap();
            saved.as_object_mut().unwrap().remove("faction_rules");
            // Wave 3 extends `item_rules` with `even_good()`.
            saved.as_object_mut().unwrap().remove("item_rules");
            // Only new campaigns count statistics, and no other such state
            // is here.
            if let Some(features) = saved.get_mut("features").and_then(Value::as_object_mut) {
                features.remove("statistics");
                assert!(features.is_empty(), "{features:?}");
                saved.as_object_mut().unwrap().remove("features");
            }
            // New games remember the kind of the ground beside its letter.
            let senses = saved["senses"].as_object_mut().unwrap();
            senses.remove("kinds");
            let here = senses["zones"]["valley"].as_object_mut().unwrap();
            here.remove("kinds");
            here.remove("kinds_b64");
            // `SENSES_MEMORY_RLE` stores non-empty map memory as delta-RLE runs.
            if let Some(runs) = here.remove("memory_runs") {
                let mut decoded = serde_json::Map::new();
                let mut cursor = 0u64;
                for run in runs.as_array().unwrap() {
                    let parts = run.as_array().unwrap();
                    cursor += parts[0].as_u64().unwrap();
                    let count = parts[1].as_u64().unwrap();
                    let glyph = parts[2].clone();
                    for idx in cursor..cursor + count {
                        decoded.insert(idx.to_string(), glyph.clone());
                    }
                    cursor += count;
                }
                here.insert("memory".to_owned(), Value::Object(decoded));
            }
            // The new rules have their own fingerprint, the senses' too.
            for part in ["environment", "senses"] {
                saved[part].as_object_mut().unwrap().remove("rules");
            }
            saved
        });
        assert_eq!(old, new);
        assert_eq!(old["environment"]["exposure"]["wetness"], 100);
    }
}

/// Weather data with an effect that nobody knows stops a new game at its
/// start. An older game never read the effects and must still open.
#[test]
fn unknown_effects_stop_only_games_that_read_them() {
    let acid = json!({"name":"effect","intensity":2,"effect_id_str":"acid_burn_pain"});
    let morale = json!({"name":"morale","intensity":3});
    let data = sky(json!({"effects":[acid, morale]}));
    assert!(world(&data, NEW).is_ok());
    for (effects, reason) in [
        (
            json!([{"name":"hail","intensity":2}]),
            "unknown effect hail",
        ),
        (json!([{"name":"wet"}]), "invalid intensity of wet"),
        (
            json!([{"name":"wet","intensity":1},{"name":"wet","intensity":2}]),
            "repeated effect wet",
        ),
    ] {
        let data = sky(json!({ "effects": effects }));
        let error = world(&data, NEW).expect_err("refused").to_string();
        assert_eq!(error, format!("weather storm: {reason}"));
        assert!(world(&data, Setup { wave: None, ..NEW }).is_ok());
    }
}
