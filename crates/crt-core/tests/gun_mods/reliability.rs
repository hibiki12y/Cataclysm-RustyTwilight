//! Compare clean, dirty and submerged shots with real BN weapon definitions.
use super::*;
use crt_core::{GunCondition, GunFailure::*};

const TARGET: Point = Point { x: 4, y: 0 };

fn condition(w: &World<'_>) -> GunCondition {
    w.gun_condition(w.weapon_instance().unwrap()).unwrap()
}

fn source(round: &str, dirt: u16, parts: &[&str], faults: &[&str]) -> String {
    let mut contents =
        vec![json!({"typeid":"stanag30","contents":[{"typeid":round,"charges":12}]})];
    contents.extend(parts.iter().map(|part| json!({"typeid":part})));
    let raw = native("m4a1", Value::Array(contents));
    let mut row: Value = serde_json::from_str(raw.split_once('\n').unwrap().1).unwrap();
    let gun = &mut row["player"]["weapon"];
    gun["item_vars"] = json!({"item::mode":"AUTO","dirt":dirt.to_string()});
    gun["faults"] = json!(faults);
    format!("# version 30\n{row}")
}

fn rifle(raw: &str, submerged: bool) -> World<'static> {
    let save = BnSave::parse(raw, data()).unwrap();
    let tile = if submerged { "t_water_cube" } else { "t_floor" };
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":[".........."],"fill_ter":tile})).unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap();
    w.prepare_gun_mods().unwrap();
    w.prepare_advanced_gun_mods().unwrap();
    w.prepare_burst_fire().unwrap();
    w.prepare_gun_reliability().unwrap();
    w.import_bn_save(&save).unwrap();
    w.enable_mobility(0).unwrap();
    assert_eq!(w.oxygen().is_some(), submerged);
    w.seed_combat(42);
    w
}

/// Compare the real registry with the BN compatibility probe. A fitted
/// waterproofing part must be physical and absent from earlier rules.
#[test]
fn gun_reliability_matches_native_flags_and_fitted_seals() {
    let d = data();
    let seals = kind("waterproof_gunmod");
    let mut counts = [0; 6];
    for gun in d.item_ids().map(kind).filter(|&g| d.gun_stats(g).is_some()) {
        let rules = d.reliable_configured_gun(gun, &[]).unwrap().reliability;
        let sealed = d.reliable_configured_gun(gun, &[seals]);
        for (i, present) in [
            rules.chamber_spent,
            rules.never_jams,
            rules.primitive,
            rules.non_fouling,
            rules.waterproof,
            sealed.is_ok(),
        ]
        .into_iter()
        .enumerate()
        {
            counts[i] += usize::from(present);
        }
        if let Ok(g) = sealed {
            assert!(g.reliability.waterproof);
        }
    }
    assert_eq!(counts, [157, 118, 36, 16, 40, 218]);
    for (item, durability) in [("flamethrower_crude", 1), ("flamethrower_simple", 3)] {
        assert_eq!(
            d.gun_stats(kind(item)).unwrap().reliability.durability,
            durability
        );
    }
    assert!(
        d.reliable_configured_gun(kind("mk23"), &[seals])
            .unwrap()
            .reliability
            .waterproof
    );
    let mut w = equipped("m4a1", &["waterproof_gunmod"]);
    w.prepare_advanced_gun_mods().unwrap();
    w.prepare_burst_fire().unwrap();
    assert_eq!(w.gun_condition(1), None);
    assert_eq!(
        w.gun_mod_cost(2, false),
        Err(Outcome::GunModBlocked(GunModError::Unsupported))
    );
    w.prepare_gun_reliability().unwrap();
    assert_eq!(w.gun_mod_cost(2, false), Ok(60000));
    assert_eq!(w.apply(InstallGunMod(2)), Outcome::GunModInstalled(seals));
    assert!(w.fitted_gun_stats(1).unwrap().reliability.waterproof);
    assert_eq!(w.apply(RemoveGunMod(2)), Outcome::GunModRemoved(seals));
    assert!(!w.fitted_gun_stats(1).unwrap().reliability.waterproof);
}

/// The native M4A1 fires just one bp_223 per trigger. Reproduce its two
/// 185-point increments and pay only the second shot's manual cycle cost.
#[test]
fn gun_reliability_spent_case_interrupts_burst_and_resumes_in_place() {
    let raw = source("bp_223", 0, &[], &[]);
    let mut w = rifle(&raw, false);
    w.seed_combat(1);
    for (time, remaining, dirt, cycled) in [(75, 11, 185, false), (125, 10, 370, true)] {
        let before = w.elapsed_moves();
        let elapsed = w.elapsed_cost(time);
        let mut resumed = rifle(&raw, false);
        let snapshot = w.snapshot().unwrap();
        if before == 0 {
            // Initial symptom rolls belong to the same campaign seed.
            assert!(resumed
                .clone()
                .restore_snapshot(&snapshot, |_| unreachable!())
                .is_err());
        }
        resumed.seed_combat(1);
        resumed
            .restore_snapshot(&snapshot, |_| unreachable!())
            .unwrap();
        for game in [&mut w, &mut resumed] {
            let preview = game.shot_preview(TARGET).unwrap();
            assert_eq!((preview.move_cost, preview.shots), (time, 4));
            assert_eq!(
                game.apply(Shoot(TARGET)),
                Outcome::Fired,
                "{time} {:?}",
                game.gun_event()
            );
            assert_eq!(game.elapsed_moves() - before, u64::from(elapsed));
            let event = game.gun_event().unwrap();
            assert_eq!(
                (event.fired, event.failure, event.cycled),
                (1, Some(SpentChamber), cycled)
            );
            assert_eq!(game.wielded_ranged().unwrap().rounds, remaining);
            assert_eq!(
                condition(game),
                GunCondition {
                    dirt,
                    spent: true,
                    blackpowder: true,
                    unlubricated: false
                }
            );
            let burst = game.ranged_report().unwrap().burst.as_ref().unwrap();
            assert_eq!((burst.requested, burst.fired), (4, 1));
        }
        assert_eq!(
            serde_json::to_value(w.snapshot().unwrap()).unwrap(),
            serde_json::to_value(resumed.snapshot().unwrap()).unwrap()
        );
    }
}

/// Choose the native failure branches with separate fixed streams. Neither
/// a preview nor a blocked first round can consume a bullet or trace a path.
#[test]
fn gun_reliability_misfires_cost_time_and_recoil_but_no_round() {
    for (round, dirt, submerged, seed, reason) in [
        ("223", 10_000, false, 42, Fouled),
        ("223", 0, true, 7, Underwater),
        ("223", 0, false, 899, Mechanical),
        ("bp_223", 0, false, 308, Recycled),
    ] {
        let raw = source(round, dirt, &[], &[]);
        let mut w = rifle(&raw, submerged);
        w.seed_combat(seed);
        assert_eq!(w.apply(Aim(TARGET)), Outcome::Aimed);
        assert_eq!(w.apply(Aim(TARGET)), Outcome::Aimed);
        let before = w.recoil();
        let recoil = w.loaded_shot(w.weapon_instance().unwrap()).unwrap().recoil;
        let initial = w.elapsed_moves();
        let cost = w.elapsed_cost(75);
        let mut resumed = rifle(&raw, submerged);
        let start = w.snapshot().unwrap();
        for _ in 0..3 {
            w.shot_preview(TARGET).unwrap();
        }
        resumed
            .restore_snapshot(&start, |_| unreachable!())
            .unwrap();
        for game in [&mut w, &mut resumed] {
            assert_eq!(game.apply(Shoot(TARGET)), Outcome::Misfire, "{reason:?}");
            assert_eq!(game.gun_event().unwrap().failure, Some(reason));
            assert_eq!(game.elapsed_moves() - initial, u64::from(cost));
            assert_eq!(game.recoil(), (before + recoil).min(3000));
            assert_eq!(game.wielded_ranged().unwrap().rounds, 12);
            assert_eq!(condition(game).dirt, dirt);
            assert!(game.ranged_report().is_none());
        }
        let mut restored = rifle(&raw, submerged);
        restored
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(restored.gun_event(), w.gun_event());
    }
    for wet in [false, true] {
        let mut w = rifle(&source("223", 0, &["waterproof_gunmod"], &[]), wet);
        w.seed_combat(7);
        let dry = rifle(&source("223", 0, &["waterproof_gunmod"], &[]), false);
        let normal = dry.shot_preview(TARGET).unwrap().dispersion;
        assert_eq!(
            w.shot_preview(TARGET).unwrap().dispersion,
            if wet { (normal + 300) * 4 } else { normal }
        );
        assert_eq!(w.apply(Shoot(TARGET)), Outcome::Fired);
        assert_eq!(w.wielded_ranged().unwrap().rounds, 8);
        assert_eq!(condition(&w).dirt, 4);
    }
}

/// Heavy fouling only loosens on a successful paid reload. A failed
/// reload leaves both the gun and the next random draw unchanged.
#[test]
fn gun_reliability_heavy_dirt_can_be_loosened_by_reloading() {
    let mut dirty = rifle(&source("223", 10000, &[], &[]), false);
    let mut clean = rifle(&source("223", 7800, &[], &[]), false);
    assert_ne!(dirty.apply(Reload), Outcome::Reloaded);
    assert_eq!(condition(&dirty).dirt, 10000);
    for game in [&mut dirty, &mut clean] {
        assert_eq!(game.apply(Unload), Outcome::Unloaded);
    }
    assert_eq!(
        dirty.reload_cost().unwrap(),
        clean.reload_cost().unwrap() + 2500
    );
    let mut resumed = rifle(&source("223", 10000, &[], &[]), false);
    resumed
        .restore_snapshot(&dirty.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    for game in [&mut dirty, &mut resumed, &mut clean] {
        assert_eq!(game.apply(Reload), Outcome::Reloaded);
    }
    assert!((7250..=9210).contains(&condition(&dirty).dirt));
    assert_eq!(condition(&resumed), condition(&dirty));
    assert_eq!(condition(&clean).dirt, 7800);
    assert_eq!(dirty.wielded_ranged().unwrap().rounds, 12);
}

/// A dry action can wear before the projectile is made, and pressure can
/// damage even a lubricated gun. Smokeless ammunition stops at 7,150 dirt.
#[test]
fn gun_reliability_pressure_and_dry_action_change_real_wear() {
    for (seed, faults, expected) in [
        (1, vec![], 0),
        (3, vec![], 1),
        (1, vec!["fault_gun_unlubricated"], 1),
    ] {
        let mut w = rifle(&source("223", 7150, &[], &faults), false);
        w.seed_combat(seed);
        w.cycle_fire_mode().unwrap();
        assert_eq!(w.apply(Shoot(TARGET)), Outcome::Fired);
        let id = w.weapon_instance().unwrap();
        assert_eq!(w.weapon_condition(id).unwrap().level, expected);
        assert_eq!(condition(&w).dirt, 7150);
        assert_eq!(w.gun_event().map_or(0, |event| event.damage), expected);
    }
    let mut w = rifle(&source("223", 10000, &["tuned_mechanism"], &[]), false);
    assert_eq!(w.apply(Shoot(TARGET)), Outcome::Fired);
    assert_eq!(w.wielded_ranged().unwrap().rounds, 8);
}

/// An incompatible cartridge state must not reach inventory. Restoring
/// a forged event must fail before the next valid shot can be changed.
#[test]
fn gun_reliability_rejects_inconsistent_gun_and_report_states() {
    assert!(BnSave::parse(&source("223", 10001, &[], &[]), data()).is_err());
    let mut w = rifle(&source("bp_223", 0, &[], &[]), false);
    assert_eq!(w.apply(Shoot(TARGET)), Outcome::Fired);
    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    for (field, invalid) in [
        ("weapon", json!(u64::MAX)),
        ("fired", json!(4)),
        ("damage", json!(5)),
        ("dirt", json!(10001)),
        ("spent", json!(false)),
    ] {
        let mut changed = saved.clone();
        if matches!(field, "spent" | "dirt") {
            let id = w.weapon_instance().unwrap();
            let item = changed["inventory"]["carried"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|it| it["object"]["id"] == id)
                .unwrap();
            item["gun_condition"][field] = invalid;
        } else {
            changed["ranged"]["gun_event"][field] = invalid;
        }
        assert!(
            w.restore_snapshot(
                &serde_json::from_value(changed).unwrap(),
                |_| unreachable!()
            )
            .is_err(),
            "{field}"
        );
        assert_eq!(serde_json::to_value(w.snapshot().unwrap()).unwrap(), saved);
    }
}

/// The first shot leaves a case. A later mechanical fault still clears
/// that case and charges the cycle only once, despite firing no bullet.
#[test]
fn gun_reliability_manual_cycle_precedes_the_next_fault() {
    let mut w = rifle(&source("bp_223", 0, &[], &[]), false);
    assert_eq!(w.apply(Shoot(TARGET)), Outcome::Fired);
    assert!(condition(&w).spent);
    w.seed_combat(899);
    let before = w.elapsed_moves();
    let cost = w.elapsed_cost(125);
    assert_eq!(w.apply(Shoot(TARGET)), Outcome::Misfire);
    let event = w.gun_event().unwrap();
    assert!(event.cycled);
    assert_eq!(event.failure, Some(Mechanical));
    assert_eq!(w.elapsed_moves() - before, u64::from(cost));
    assert_eq!(w.wielded_ranged().unwrap().rounds, 11);
    assert!(!condition(&w).spent);
    assert_eq!(w.shot_preview(TARGET).unwrap().move_cost, 75);
}

/// Ammunition, dirt, fitted parts, faults, under water and the random seed.
type Case = (
    &'static str,
    u16,
    &'static [&'static str],
    &'static [&'static str],
    bool,
    u64,
);

/// BN's "Dusty" has no effect. Fire twin rifles that differ only in it, with
/// the same seeds, through normal shots, every failure and wear. After each
/// trigger the whole saved games, random streams included, must be equal once
/// the fault is taken out of the dusty one.
#[test]
fn a_dusty_gun_shoots_and_draws_like_a_clean_one() {
    let cases: [Case; 8] = [
        ("bp_223", 0, &[], &[], false, 1),
        ("223", 10_000, &[], &[], false, 42),
        ("223", 0, &[], &[], true, 7),
        ("223", 0, &[], &[], false, 899),
        ("bp_223", 0, &[], &[], false, 308),
        ("223", 7150, &[], &["fault_gun_unlubricated"], false, 1),
        ("223", 0, &[], &["fault_gun_chamber_spent"], false, 3),
        ("223", 0, &["red_dot_sight"], &[], false, 3),
    ];
    for (round, dirt, parts, faults, wet, seed) in cases {
        // A case with a sight has the fault on the sight alone.
        let mut dusty_faults = faults.to_vec();
        if parts.is_empty() {
            dusty_faults.push("fault_gun_clogged");
        }
        let mut plain = rifle(&source(round, dirt, parts, faults), wet);
        let mut dusty = rifle(
            &dusty_parts(&source(round, dirt, parts, &dusty_faults)),
            wet,
        );
        assert!(dusty.dusty(dusty.weapon_instance().unwrap()));
        for trigger in 0..2 {
            for w in [&mut plain, &mut dusty] {
                if trigger == 0 {
                    w.seed_combat(seed);
                    // The heavy fouling case wears the gun in a single shot.
                    if dirt == 7150 {
                        w.cycle_fire_mode().unwrap();
                    }
                }
            }
            let outcomes = [plain.apply(Shoot(TARGET)), dusty.apply(Shoot(TARGET))];
            assert_eq!(outcomes[0], outcomes[1], "{round} {dirt} {seed}");
            let mut left = serde_json::to_value(dusty.snapshot().unwrap()).unwrap();
            // Only the planted record differs: nothing else became dusty.
            assert_eq!(strip_dust(&mut left), 1, "{round} {dirt} {seed}");
            let right = serde_json::to_value(plain.snapshot().unwrap()).unwrap();
            assert_eq!(left, right, "{round} {dirt} {seed}");
        }
        assert!(dusty.dusty(dusty.weapon_instance().unwrap()));
        if dirt == 7150 {
            let id = dusty.weapon_instance().unwrap();
            assert_eq!(dusty.weapon_condition(id).unwrap().level, 1);
        }
    }
}

/// Give every fitted sight of this import the obsolete fault.
fn dusty_parts(raw: &str) -> String {
    raw.replace(
        r#""typeid":"red_dot_sight""#,
        r#""faults":["fault_gun_clogged"],"typeid":"red_dot_sight""#,
    )
}

/// Remove the records that hold only the obsolete fault and count them.
fn strip_dust(value: &mut Value) -> usize {
    match value {
        Value::Object(fields) => {
            let mut found = 0;
            if fields.get("native") == Some(&json!({"faults":["fault_gun_clogged"]})) {
                fields.remove("native");
                found += 1;
            }
            found + fields.values_mut().map(strip_dust).sum::<usize>()
        }
        Value::Array(rows) => rows.iter_mut().map(strip_dust).sum(),
        _ => 0,
    }
}
