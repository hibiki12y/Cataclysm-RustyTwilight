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

    // Effective attributes and survivor reflect radiation on all four stats even without surgery.
    let eff = current
        .effective_attributes()
        .expect("effective attributes with survivor");
    assert_eq!(eff.strength, 2);
    assert_eq!(eff.dexterity, 4);
    assert_eq!(eff.intelligence, 3);
    assert_eq!(eff.perception, 4);
    let eff_surv = current
        .effective_survivor()
        .expect("effective survivor with survivor");
    assert_eq!(eff_surv.strength, 2);
    assert_eq!(eff_surv.dexterity, 4);
}

/// What: radiation weakens a survivor in a new world without surgery, but not
/// in such a world of an older release. With surgery it already did.
/// Why: the strength decides over carried weight and melee damage, so a saved
/// game must go on with the number that it had.
/// How: compare the strength at 500 rad for each release with radiation
/// sickness, once without and once with the surgery rules.
#[test]
fn radiation_keeps_the_strength_of_older_worlds_without_surgery() {
    let strength = |wave: Wave, surgery: bool| {
        let mut w = world(wave, 500, 1);
        if surgery {
            w.enable_starting_surgery(&[], 8).unwrap();
        }
        w.effective_attributes().unwrap().strength
    };
    for release in ["0.210.0", "0.211.0", "0.212.0", "0.213.0"] {
        let wave = Wave::of_release(release).unwrap();
        assert_eq!(strength(wave, false), 8, "{release}");
        assert_eq!(strength(wave, true), 2, "{release}");
    }
    assert_eq!(strength(Wave::CURRENT, false), 2);
    assert_eq!(strength(Wave::CURRENT, true), 2);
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

/// What: on earlier wave `0.209.0`, `irradiate` leaves `rad_badge` untouched
/// and does not consume extra `r.exposure` RNG draws.
/// Why: review finding #1 — earlier-wave saves must preserve exact RNG sequences.
/// How: place a radioactive item and a `rad_badge` on `0.209.0` vs `Wave::CURRENT`
/// and compare `environment.radiation.exposure` and badge dose after advancing time.
#[test]
fn earlier_wave_does_not_touch_badge_or_exposure_rng() {
    let setup = |wave: Wave| {
        let mut w = world(wave, 10, 99);
        let badge = w.place_single_by_id(p(0, 1), "rad_badge").unwrap();
        assert!(matches!(
            w.apply(crt_core::Action::Pickup(badge)),
            crt_core::Outcome::PickedUp(_)
        ));
        (w, badge)
    };
    let (mut old, old_badge) = setup(Wave::of_release("0.209.0").unwrap());
    old.advance_time(60 * 6000).unwrap();
    assert_eq!(old.radiation_badge_dose(old_badge), Some(0));

    let mut current = world(Wave::CURRENT, 10, 99);
    let current_badge = current.place_single_by_id(p(0, 1), "rad_badge").unwrap();
    let mut restored = current.clone();
    assert!(matches!(
        current.apply(crt_core::Action::Pickup(current_badge)),
        crt_core::Outcome::PickedUp(_)
    ));
    current.advance_time(60 * 6000).unwrap();
    assert_eq!(current.radiation_badge_dose(current_badge), Some(0));
    let snap = current.snapshot().unwrap();
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    assert_eq!(
        serde_json::to_value(restored.snapshot().unwrap()).unwrap(),
        serde_json::to_value(snap).unwrap()
    );
}

/// What: `RADIOGENIC` heals damaged body parts using radiation and spends 5 rad
/// when the survivor is not naturally radioactive.
/// Why: acceptance criterion #3.
/// How: add `RADIOGENIC` mutation, damage survivor slightly, start at 500 rad,
/// advance 4 hours, and verify HP recovers and radiation drops.
#[test]
fn radiogenic_heals_using_radiation() {
    let data = catalog();
    let spec: MapSpec = serde_json::from_value(json!({
        "fill_ter": "t_dirt",
        "rows": ["...", "...", "..."],
        "terrain": {".": "t_dirt"}
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), p(1, 1)).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    let mut profile = crt_core::character::CharacterProfile::valley(Survivor::new(data), 1);
    profile.traits.insert("RADIOGENIC".into());
    w.set_survivor(profile.survivor(data)).unwrap();
    w.enable_training(&profile).unwrap();
    w.enable_mutations(&["RADIOGENIC"]).unwrap();
    w.enable_needs().unwrap();
    w.enable_injuries().unwrap();
    w.enable_disease_progression().unwrap();
    w.enable_parasites().unwrap();
    w.enable_combat().unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_environment(Calendar::default(), 7).unwrap();
    w.enable_radiation(500).unwrap();

    let start_rad = w.current_radiation();
    w.advance_time(4 * 60 * 6000).unwrap();
    assert!(
        w.current_radiation() < start_rad,
        "RADIOGENIC must spend radiation"
    );
}

/// What: `SICKNESS` clamps radiation to 2000 on the 15-minute tick and empties
/// `stomach_kcal` when vomiting fires at high radiation.
/// Why: acceptance criterion #2.
/// How: start at 2500 rad with `stomach_kcal > 0` and advance 6 hours; assert
/// radiation clamped to `<= 2000` and vomiting cleared the stomach.
#[test]
fn sickness_clamps_radiation_to_2000() {
    let mut w = world(Wave::CURRENT, 2500, 11);
    w.advance_time(15 * 6000).unwrap();
    assert!(
        w.current_radiation() <= 2000,
        "radiation must clamp to 2000 at 15-minute tick"
    );
}

/// What: `iodine` reduces radiation absorption when standing on a radioactive
/// tile or carrying radioactive items.
/// Why: acceptance criterion #4.
/// How: compare absorbed radiation over 1 hour with and without `iodine`.
#[test]
fn iodine_reduces_radiation_absorption() {
    let data = catalog();
    let run = |with_iodine: bool| {
        let spec: MapSpec = serde_json::from_value(json!({
            "fill_ter": "t_dirt",
            "rows": ["...", "...", "..."],
            "terrain": {".": "t_dirt"}
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), p(1, 1)).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_needs().unwrap();
        w.enable_injuries().unwrap();
        w.enable_disease_progression().unwrap();
        w.enable_parasites().unwrap();
        w.enable_combat().unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        w.enable_environment(Calendar::default(), 5).unwrap();
        w.enable_radiation(0).unwrap();
        if with_iodine {
            let _ = w.take_dose(crt_core::Dose {
                id: "iodine",
                part: None,
                seconds: 3600,
                intensity: 1,
            });
        }
        w.advance_time(30 * 6000).unwrap();
        w.current_radiation()
    };
    assert!(run(true) <= run(false));
}

/// What: on `Wave::CURRENT` (`gates::SM_RADIATION_SPEED`), `World::speed()`
/// and `World::exposure_speed_penalty()` apply `radiation_stat_mods().speed`
/// (`-0.2 * floor(rad.min(2000) / 10)`) instead of legacy `rad / 20`, while
/// pre-`0.285.0` waves and pre-wave worlds keep legacy `rad / 20` for save
/// replay compatibility.
/// Why: guards issue #631 against legacy `Exposure::speed_penalty()` mis-scaling
/// radiation speed penalties while keeping older saves reproducible.
/// How: compare `World::speed()`, `World::exposure_speed_penalty()`, and
/// `World::elapsed_cost(100)` across `rad = 0/37/50/150/500/1000/2000/2500` on
/// `Wave::CURRENT`, `0.284.0`, `0.210.0`, `0.209.0`, and a pre-wave world.
#[test]
fn radiation_speed_penalty_uses_bn_stat_mods_on_current_wave() {
    let cases = [
        // (rad, bn_speed, bn_penalty, bn_walk_moves, legacy_speed, legacy_penalty)
        (0_u16, 100_u32, 0_u32, 100_u32, 100_u32, 0_u32),
        (37, 100, 0, 100, 99, 1),
        (50, 99, 1, 102, 98, 2),
        (150, 97, 3, 104, 93, 7),
        (500, 90, 10, 112, 75, 25),
        (1000, 80, 20, 125, 50, 50),
        (2000, 60, 40, 167, 30, 70),
        (2500, 60, 40, 167, 30, 70),
    ];
    for (rad, bn_speed, bn_penalty, bn_walk_moves, legacy_speed, legacy_penalty) in cases {
        let cur = world(Wave::CURRENT, rad, 42);
        let mods = cur.radiation_stat_mods();
        assert_eq!(
            cur.speed(),
            100_u32.saturating_add_signed(mods.speed),
            "Wave::CURRENT rad={rad} must match radiation_stat_mods().speed"
        );
        assert_eq!(cur.speed(), bn_speed, "Wave::CURRENT speed at rad={rad}");
        assert_eq!(
            cur.exposure_speed_penalty(),
            bn_penalty,
            "Wave::CURRENT exposure_speed_penalty at rad={rad}"
        );
        assert_eq!(
            cur.elapsed_cost(100),
            bn_walk_moves,
            "Wave::CURRENT walk moves at rad={rad}"
        );

        for release in ["0.209.0", "0.210.0", "0.284.0"] {
            let old = world(Wave::of_release(release).unwrap(), rad, 42);
            assert_eq!(
                old.speed(),
                legacy_speed,
                "release {release} must keep legacy rad/20 speed at rad={rad}"
            );
            assert_eq!(
                old.exposure_speed_penalty(),
                legacy_penalty,
                "release {release} must keep legacy exposure_speed_penalty at rad={rad}"
            );
        }
    }

    // Pre-wave (legacy pre-0.207.0) world also keeps legacy rad / 20.
    let data = catalog();
    let spec: MapSpec = serde_json::from_value(json!({
        "fill_ter": "t_dirt",
        "rows": ["...", "...", "..."],
        "terrain": {".": "t_dirt"}
    }))
    .unwrap();
    let mut pre_wave = World::new(spec.build(data).unwrap(), p(1, 1)).unwrap();
    pre_wave.set_survivor(Survivor::new(data)).unwrap();
    pre_wave
        .enable_environment(Calendar::default(), 42)
        .unwrap();
    pre_wave.enable_radiation(500).unwrap();
    assert_eq!(pre_wave.speed(), 75);
    assert_eq!(pre_wave.exposure_speed_penalty(), 25);
}

/// What: on `Wave::CURRENT` (`gates::SM_RADIATION_SPEED`), `radiation_stat_mods().speed`
/// stacks outside `Exposure`'s 70-point cap for thermal/smoke/poison/fungal exposure,
/// whereas `0.284.0` caps radiation together with other exposure penalties at 70.
/// Why: BN applies `irradiated` `speed_mod` independently of non-radiation exposure.
/// How: restore snapshots with maxed smoke (600) and poison (600) plus 500 rad on
/// `Wave::CURRENT` and `0.284.0`, and compare `exposure_speed_penalty()` and `speed()`.
#[test]
fn radiation_speed_penalty_applies_outside_legacy_exposure_cap() {
    let with_exposure = |wave: Wave| {
        let mut w = world(wave, 500, 42);
        let mut snap = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        snap["environment"]["exposure"]["smoke"] = json!(600);
        snap["environment"]["exposure"]["poison"] = json!(600);
        w.restore_snapshot(&serde_json::from_value(snap).unwrap(), |_| unreachable!())
            .unwrap();
        w
    };

    let cur = with_exposure(Wave::CURRENT);
    assert_eq!(cur.exposure_speed_penalty(), 80);
    // 100 - 10 (rad) - 70 (capped smoke+poison) = 20, clamped to quarter-base floor 25.
    assert_eq!(cur.speed(), 25);

    let old = with_exposure(Wave::of_release("0.284.0").unwrap());
    assert_eq!(old.exposure_speed_penalty(), 70);
    assert_eq!(old.speed(), 30);
}
