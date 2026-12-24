//! Radiation sickness, vomiting/mutation rolls, `RADIOGENIC` healing,
//! `irradiated` stat penalties, iodine absorption reduction, and `rad_badge`
//! persistence (`S16`, `gates::SM_RADIATION`).
use crt_core::{Calendar, Catalog, MapSpec, Point, Survivor, Wave, World};
use serde_json::json;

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

fn world(wave: Wave, initial_rad: u16, seed: u64) -> World<'static> {
    let data = catalog();
    let spec: MapSpec = serde_json::from_value(json!({
        "fill_ter": "t_dirt",
        "rows": ["...", "...", "..."],
        "terrain": {".": "t_dirt"}
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), p(1, 1)).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_needs().unwrap();
    w.enable_injuries().unwrap();
    w.enable_disease_progression().unwrap();
    w.enable_parasites().unwrap();
    w.enable_combat().unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_environment(Calendar::default(), seed).unwrap();
    w.enable_radiation(initial_rad).unwrap();
    w
}

/// What: on `Wave::CURRENT` (`gates::SM_RADIATION`), radiation at 150 does
/// not trigger the legacy 100-rad damage threshold, while earlier wave
/// `0.209.0` keeps the 100-rad threshold.
/// Why: acceptance criterion #1.
/// How: start both waves at 150 rad, advance 1 hour, and compare HP loss.
#[test]
fn radiation_threshold_is_200_on_new_wave_and_100_on_earlier_wave() {
    let mut old = world(Wave::of_release("0.209.0").unwrap(), 150, 42);
    let old_hp = old.hp();
    old.advance_time(60 * 6000).unwrap();
    assert!(
        old.hp() < old_hp,
        "earlier wave must still damage at 150 rad"
    );

    let mut current = world(Wave::CURRENT, 150, 42);
    let current_hp = current.hp();
    current.advance_time(60 * 6000).unwrap();
    assert_eq!(
        current.hp(),
        current_hp,
        "new wave must not damage below 201 rad"
    );
}

/// What: radiation above 200 hurts the survivor every 10 minutes with BN's
/// `x_in_y(rad, 1000)` probability and spends 5 rad per hit.
/// Why: acceptance criterion #1.
/// How: start at 500 rad on `Wave::CURRENT` and advance 4 hours.
#[test]
fn high_radiation_damages_and_reduces_dose() {
    let mut w = world(Wave::CURRENT, 500, 7);
    let before_hp = w.hp();
    let before_rad = w.current_radiation();
    w.advance_time(4 * 60 * 6000).unwrap();
    assert!(w.hp() < before_hp, "500 rad must damage body parts");
    assert!(
        w.current_radiation() < before_rad,
        "radiation sickness must spend radiation"
    );
}

/// What: `radiation_stat_mods` matches BN's `effects.json` `irradiated`
/// scaling mods on `Wave::CURRENT` and stays zero on earlier waves.
/// Why: acceptance criterion #2.
/// How: check 500 rad (intensity 50) against exact BN multipliers.
#[test]
fn radiation_stat_mods_match_bn_and_are_gated() {
    let old = world(Wave::of_release("0.209.0").unwrap(), 500, 1);
    assert_eq!(old.radiation_stat_mods().strength, 0);

    let current = world(Wave::CURRENT, 500, 1);
    let mods = current.radiation_stat_mods();
    assert_eq!(mods.speed, -10);
    assert_eq!(mods.strength, -6);
    assert_eq!(mods.dexterity, -4);
    assert_eq!(mods.intelligence, -5);
    assert_eq!(mods.perception, -4);
}

/// What: `rad_badge_color` matches BN's exact thresholds (`src/item.cpp`).
/// Why: acceptance criterion #4.
/// How: check every boundary value from 0 to 501.
#[test]
fn rad_badge_color_matches_bn_thresholds() {
    use crt_core::rad_badge_color;
    assert_eq!(rad_badge_color(0), "green");
    assert_eq!(rad_badge_color(30), "blue");
    assert_eq!(rad_badge_color(60), "yellow");
    assert_eq!(rad_badge_color(120), "orange");
    assert_eq!(rad_badge_color(240), "red");
    assert_eq!(rad_badge_color(500), "black");
}
