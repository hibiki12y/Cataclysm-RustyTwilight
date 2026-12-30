//! BN `STATS_THROUGH_KILLS` (`S12`): disabled default, quadratic XP cutoffs,
//! NPC kills, stat upgrades, snapshot persistence, and wave gating.

use crt_core::{
    character::{CharacterProfile, GrowableStat},
    MapSpec, Point, Survivor, Wave, World,
};
use serde_json::json;
use std::{path::Path, sync::OnceLock};

fn data() -> &'static crt_core::Catalog {
    static DATA: OnceLock<crt_core::Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        crt_core::Catalog::load(&root).unwrap()
    })
}

fn world(wave: Wave) -> World<'static> {
    let cat = data();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows": ["............"], "fill_ter": "t_floor"})).unwrap();
    let mut w = World::new(spec.build(cat).unwrap(), Point { x: 1, y: 0 }).unwrap();
    w.enable_wave(wave).unwrap();
    let survivor = Survivor::new(cat);
    w.set_survivor(survivor).unwrap();
    let profile = CharacterProfile::valley(survivor, 1);
    w.enable_training(&profile).unwrap();
    w
}

/// Checks: when `STATS_THROUGH_KILLS` is disabled (default), no XP is tracked,
/// `upgrade_stat` returns `Err`, and snapshots omit `stat_growth`. Why: S12
/// must leave default games completely unchanged. How: leave growth disabled,
/// record kills, attempt an upgrade, and inspect snapshot JSON.
#[test]
fn disabled_option_changes_nothing() {
    let mut w = world(Wave::CURRENT);
    assert!(w.stat_growth().is_none());
    assert_eq!(w.free_stat_points(), 0);
    assert_eq!(w.xp_for_next_stat_point(), None);
    w.add_stat_growth_xp(400);
    assert!(w.upgrade_stat(GrowableStat::Strength).is_err());
    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert!(saved["training"].get("stat_growth").is_none());
}

/// Checks: with `STATS_THROUGH_KILLS` enabled, BN quadratic cutoffs (`400`,
/// `1600`, `3600`) grant 1 point per threshold, upgrading raises the base stat
/// and decrements free points, and overspending fails. Why: S12 requires exact
/// BN `xp_cutoffs`, `free_upgrade_points`, and `upgrade_stat` behavior. How:
/// step XP across each boundary, spend 3 points, then attempt a 4th.
#[test]
fn xp_cutoffs_and_upgrades_match_bn() {
    let mut w = world(Wave::CURRENT);
    w.enable_stat_growth(None).unwrap();

    w.add_stat_growth_xp(399);
    assert_eq!(w.free_stat_points(), 0);
    assert_eq!(w.xp_for_next_stat_point(), Some(1));

    w.add_stat_growth_xp(1);
    assert_eq!(w.free_stat_points(), 1);
    assert_eq!(w.xp_for_next_stat_point(), Some(1200));

    w.add_stat_growth_xp(1199);
    assert_eq!(w.free_stat_points(), 1);
    w.add_stat_growth_xp(1);
    assert_eq!(w.free_stat_points(), 2);

    w.add_stat_growth_xp(1999);
    assert_eq!(w.free_stat_points(), 2);
    w.add_stat_growth_xp(1);
    assert_eq!(w.free_stat_points(), 3);

    w.upgrade_stat(GrowableStat::Strength).unwrap();
    w.upgrade_stat(GrowableStat::Dexterity).unwrap();
    w.upgrade_stat(GrowableStat::Strength).unwrap();
    assert_eq!(w.free_stat_points(), 0);
    assert_eq!(w.stat_growth_bonus(GrowableStat::Strength), 2);
    assert_eq!(w.stat_growth_bonus(GrowableStat::Dexterity), 1);
    assert_eq!(w.stat_growth_bonus(GrowableStat::Perception), 0);
    assert_eq!(w.stat_growth_bonus(GrowableStat::Intelligence), 0);
    // The spent points raise the base, so the sheet shows no second number.
    let base = w.base_attributes(Default::default());
    assert_eq!((base.strength, base.dexterity, base.perception), (10, 9, 8));
    assert_eq!(w.effective_attributes(), Some(base));
    assert!(w.upgrade_stat(GrowableStat::Perception).is_err());
    assert!(w.upgrade_stat(GrowableStat::Intelligence).is_err());
}

/// Checks: `stat_growth` XP and spent upgrade counters round-trip through
/// snapshot/restore, and released wave `0.209.0` rejects enabling or loading
/// `stat_growth`. Why: S12 must persist progress while leaving released saves
/// untouched. How: save/reload an upgraded world and test `0.209.0`.
#[test]
fn snapshot_round_trips_and_older_wave_rejects_stat_growth() {
    let mut w = world(Wave::CURRENT);
    w.enable_stat_growth(None).unwrap();
    w.add_stat_growth_xp(3600);
    w.upgrade_stat(GrowableStat::Strength).unwrap();
    w.upgrade_stat(GrowableStat::Dexterity).unwrap();
    let expected = w.stat_growth().unwrap().clone();

    let saved = w.snapshot().unwrap();
    let mut reloaded = world(Wave::CURRENT);
    reloaded
        .restore_snapshot(&saved, |_| unreachable!("one zone"))
        .unwrap();
    assert_eq!(reloaded.stat_growth().unwrap(), &expected);
    assert_eq!(reloaded.free_stat_points(), 1);

    let mut old = world(Wave::of_release("0.209.0").unwrap());
    assert!(old.enable_stat_growth(None).is_err());
    assert!(old
        .restore_snapshot(&saved, |_| unreachable!("one zone"))
        .is_err());
}

/// Checks: upgrading `Perception` via `STATS_THROUGH_KILLS` actually raises
/// `World::perception()` by `+1`. Why: S12 stat upgrades must affect live
/// survivor stat queries, not only stored counters. How: enable growth, add
/// 400 XP, upgrade `Perception`, and compare `w.perception()` before/after.
#[test]
fn perception_increases_after_upgrade() {
    let mut w = world(Wave::CURRENT);
    w.enable_stat_growth(None).unwrap();
    let before = w.perception();
    w.add_stat_growth_xp(400);
    w.upgrade_stat(GrowableStat::Perception).unwrap();
    assert_eq!(w.perception(), before + 1);
}

/// Checks: tampered `stat_growth` snapshots with `enabled: false` or
/// `xp_coeff > MAX_XP_COEFF` are rejected, while an imported-style `overspent`
/// state (`spent > total_levels`) remains valid. Why: `StatGrowth::validate`
/// must refuse unreachable disabled/corrupt rows without breaking BN's
/// `overspent` capture. How: edit the snapshot JSON and assert restore result.
#[test]
fn tampered_stat_growth_snapshot_is_rejected_and_overspent_allowed() {
    let mut w = world(Wave::CURRENT);
    w.enable_stat_growth(None).unwrap();
    w.add_stat_growth_xp(400);
    w.upgrade_stat(GrowableStat::Strength).unwrap();
    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();

    // enabled: false rejected.
    let mut disabled = saved.clone();
    disabled["training"]["stat_growth"]["enabled"] = json!(false);
    let snap: crt_core::WorldSnapshot = serde_json::from_value(disabled).unwrap();
    assert!(world(Wave::CURRENT)
        .restore_snapshot(&snap, |_| unreachable!("one zone"))
        .is_err());

    // xp_coeff > 1_000_000 rejected.
    let mut bad_coeff = saved.clone();
    bad_coeff["training"]["stat_growth"]["xp_coeff"] = json!(1_000_001);
    let snap: crt_core::WorldSnapshot = serde_json::from_value(bad_coeff).unwrap();
    assert!(world(Wave::CURRENT)
        .restore_snapshot(&snap, |_| unreachable!("one zone"))
        .is_err());

    // overspent (spent 2 > total_levels 1) allowed for BN import parity.
    let mut overspent = saved;
    overspent["training"]["stat_growth"]["dex_upgrade"] = json!(1);
    let snap: crt_core::WorldSnapshot = serde_json::from_value(overspent).unwrap();
    let mut reloaded = world(Wave::CURRENT);
    reloaded
        .restore_snapshot(&snap, |_| unreachable!("one zone"))
        .unwrap();
    assert_eq!(reloaded.free_stat_points(), -1);
}
