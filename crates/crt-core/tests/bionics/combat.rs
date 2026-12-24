//! Integration tests for `sm-bionic-combat` (`M05:combat`).

use crt_core::{Calendar, Catalog, MapSpec, Point, Survivor, Wave, World};
use serde_json::json;
use std::{path::Path, sync::OnceLock};

fn full_data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load_with_maps(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
            .unwrap()
            .0
    })
}

fn arena(wave: Wave, rows: &[&str], installed: &[&str], power: u64) -> World<'static> {
    let d = full_data();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_floor",
    }))
    .unwrap();
    let mut w = World::new(spec.build(d).unwrap(), Point { x: 2, y: 2 }).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(d)).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_senses(Calendar::new(0, 0, 30).unwrap()).unwrap();
    w.enable_bionics(installed, power).unwrap();
    w
}

/// Why: `bio_laser`, `bio_railgun`, and `bio_chain_lightning` spend bionic
/// power as ammunition, refuse when power is insufficient, and chain lightning
/// jumps to nearby monsters within 4 squares.
#[test]
fn bionic_weapons_spend_power_and_chain_lightning() {
    let mut w = arena(
        Wave::CURRENT,
        &[
            "..........",
            "..........",
            "..........",
            "..........",
            "..........",
        ],
        &[
            "bio_power_storage_mkII",
            "bio_laser",
            "bio_railgun",
            "bio_chain_lightning",
        ],
        100_000,
    );
    w.spawn_monster(Point { x: 4, y: 2 }, "mon_zombie").unwrap();
    w.spawn_monster(Point { x: 6, y: 2 }, "mon_zombie").unwrap();

    // Chain lightning fires first while both zombies are alive.
    let chain = w
        .fire_bionic_weapon("bio_chain_lightning", Point { x: 4, y: 2 })
        .unwrap();
    assert_eq!(chain.power_spent_j, 50_000);
    assert_eq!(chain.hits, 2);
    assert_eq!(w.bionic_power_j(), 50_000);

    // Laser & railgun track the surviving zombie's current square after each turn.
    let target = w.monsters()[0].position;
    let laser = w.fire_bionic_weapon("bio_laser", target).unwrap();
    assert_eq!(laser.power_spent_j, 10_000);
    assert_eq!(laser.hits, 1);
    assert_eq!(w.bionic_power_j(), 40_000);

    let target = w.monsters()[0].position;
    let rail = w.fire_bionic_weapon("bio_railgun", target).unwrap();
    assert_eq!(rail.power_spent_j, 1_000);
    assert_eq!(rail.hits, 1);
    assert_eq!(w.bionic_power_j(), 39_000);

    // Insufficient power refuses without spending energy.
    assert!(w
        .fire_bionic_weapon("bio_chain_lightning", Point { x: 4, y: 2 })
        .is_err());
    assert_eq!(w.bionic_power_j(), 39_000);
}

/// Why: `bio_shockwave` knocks back and stuns nearby monsters, and
/// `bio_flashbang` spends 10 kJ + 100 moves and invokes C02 flashbang sparing
/// the survivor.
#[test]
fn shockwave_pushes_stuns_and_flashbang_spends_100_moves() {
    let mut w = arena(
        Wave::CURRENT,
        &[
            "..........",
            "..........",
            "..........",
            "..........",
            "..........",
        ],
        &[
            "bio_power_storage_mkII",
            "bio_power_storage_mkII",
            "bio_shockwave",
            "bio_flashbang",
        ],
        300_000,
    );
    w.spawn_monster(Point { x: 3, y: 2 }, "mon_zombie").unwrap();

    let pushed = w.bionic_shockwave().unwrap();
    assert_eq!(pushed, 1);
    assert_eq!(w.bionic_power_j(), 50_000);
    assert_eq!(w.elapsed_moves(), 100);
    let m = w.monsters().first().unwrap();
    assert!(
        m.position.x > 3,
        "expected knockback east, got {:?}",
        m.position
    );
    assert!(m.stunned_until() >= 300);

    w.bionic_flashbang().unwrap();
    assert_eq!(w.bionic_power_j(), 40_000);
    assert_eq!(w.elapsed_moves(), 200);
}

/// Why: `bio_ads` recharges from bionic power and absorbs incoming damage,
/// `bio_time_freeze` grants finite non-negative moves and persists in
/// snapshots (omitted when empty), `bio_uncanny_dodge` requires an open
/// adjacent tile, and `bio_cqb` boosts melee skills to 5 only while active.
#[test]
fn ads_time_freeze_uncanny_dodge_and_cqb() {
    let mut w = arena(
        Wave::CURRENT,
        &["#####", "#...#", "#...#", "#...#", "#####"],
        &[
            "bio_power_storage_mkII",
            "bio_ads",
            "bio_time_freeze",
            "bio_uncanny_dodge",
            "bio_cqb",
        ],
        200_000,
    );
    // Empty defense state is omitted from snapshot JSON.
    let s0 = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert!(s0["bionics"].get("defense").is_none());

    // `bio_cqb` raises melee skills to 5 while active and reverts when off.
    assert_eq!(w.bio_cqb_skill("melee", 1), 1);
    w.set_bionic("bio_cqb", true).unwrap();
    assert_eq!(w.bio_cqb_skill("melee", 1), 5);
    assert_eq!(w.bio_cqb_skill("dodge", 2), 5);
    assert_eq!(w.bio_cqb_skill("cooking", 1), 1);
    w.set_bionic("bio_cqb", false).unwrap();
    assert_eq!(w.bio_cqb_skill("melee", 1), 1);

    // `bio_ads` charges 10 kJ/turn and absorbs damage.
    w.set_bionic("bio_ads", true).unwrap();
    let power = w.bionic_power_j();
    w.advance_time(200).unwrap();
    assert_eq!(w.ads_stored_j(), 20_000);
    // The shield takes the only power, so it costs nothing once it is full.
    assert_eq!(w.bionic_power_j(), power - 20_000);
    assert_eq!(w.ads_absorb(5), 3);
    assert_eq!(w.ads_stored_j(), 0);

    // `bio_uncanny_dodge` steps onto an open adjacent tile and spends power.
    w.set_bionic("bio_uncanny_dodge", true).unwrap();
    let before = w.player();
    assert!(w.try_uncanny_dodge().unwrap());
    assert_ne!(w.player(), before);

    // `bio_time_freeze` drains remaining power into finite moves and persists.
    let remaining_kj = (w.bionic_power_j() / 1000) as u32;
    let granted = w.activate_time_freeze().unwrap();
    assert_eq!(granted, remaining_kj);
    assert_eq!(w.bionic_power_j(), 0);
    assert_eq!(w.time_freeze_moves(), granted);

    let snap = w.snapshot().unwrap();
    let mut restored = arena(
        Wave::CURRENT,
        &["#####", "#...#", "#...#", "#...#", "#####"],
        &[
            "bio_power_storage_mkII",
            "bio_ads",
            "bio_time_freeze",
            "bio_uncanny_dodge",
            "bio_cqb",
        ],
        0,
    );
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    assert_eq!(restored.time_freeze_moves(), granted);
}

/// Why: Earlier waves (`0.209.0`) must refuse installing combat bionics of
/// `sm-bionic-combat`, and tampered defense state snapshots must be rejected.
#[test]
fn combat_bionics_wait_for_their_wave() {
    let d = full_data();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows": ["...", "...", "..."], "fill_ter": "t_floor"}))
            .unwrap();
    let mut w = World::new(spec.build(d).unwrap(), Point { x: 1, y: 1 }).unwrap();
    w.enable_wave(Wave::of_release("0.209.0").unwrap()).unwrap();
    w.set_survivor(Survivor::new(d)).unwrap();
    assert!(w.enable_bionics(&["bio_laser"], 0).is_err());
    assert!(w.enable_bionics(&["bio_ads"], 0).is_err());
    assert!(w.enable_bionics(&["bio_time_freeze"], 0).is_err());

    // Tampered pre-wave defense state is rejected.
    w.enable_bionics(&["bio_power_storage"], 0).unwrap();
    let mut pre = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    pre["bionics"]["defense"] = json!({"ads_stored_j": 10000});
    assert!(w
        .restore_snapshot(&serde_json::from_value(pre).unwrap(), |_| unreachable!())
        .is_err());

    // Tampered current-wave empty / over-capacity defense state is rejected.
    let mut cur = arena(
        Wave::CURRENT,
        &["...", "...", "..."],
        &["bio_power_storage_mkII", "bio_ads"],
        0,
    );
    let mut empty = serde_json::to_value(cur.snapshot().unwrap()).unwrap();
    empty["bionics"]["defense"] = json!({});
    assert!(cur
        .restore_snapshot(&serde_json::from_value(empty).unwrap(), |_| unreachable!())
        .is_err());
    let mut over = serde_json::to_value(cur.snapshot().unwrap()).unwrap();
    over["bionics"]["defense"] = json!({"ads_stored_j": 200000});
    assert!(cur
        .restore_snapshot(&serde_json::from_value(over).unwrap(), |_| unreachable!())
        .is_err());
}

/// Why: Lethal bionic weapon hits and shockwave wall slams must route through
/// the death pipeline so no 0-HP monster remains to break snapshot restore.
#[test]
fn lethal_bionic_hits_remove_monsters_and_roundtrip_snapshot() {
    let mut w = arena(
        Wave::CURRENT,
        &["#####", "#...#", "#...#", "#...#", "#####"],
        &[
            "bio_power_storage_mkII",
            "bio_power_storage_mkII",
            "bio_chain_lightning",
            "bio_shockwave",
        ],
        400_000,
    );
    w.spawn_monster(Point { x: 3, y: 2 }, "mon_squirrel")
        .unwrap();
    let shot = w
        .fire_bionic_weapon("bio_chain_lightning", Point { x: 3, y: 2 })
        .unwrap();
    assert_eq!(shot.hits, 1);
    assert!(w.monsters().iter().all(|m| m.hp > 0));

    w.spawn_monster(Point { x: 3, y: 2 }, "mon_squirrel")
        .unwrap();
    let _ = w.bionic_shockwave().unwrap();
    assert!(w.monsters().iter().all(|m| m.hp > 0));

    let snap = w.snapshot().unwrap();
    let mut restored = arena(
        Wave::CURRENT,
        &["#####", "#...#", "#...#", "#...#", "#####"],
        &[
            "bio_power_storage_mkII",
            "bio_power_storage_mkII",
            "bio_chain_lightning",
            "bio_shockwave",
        ],
        0,
    );
    restored
        .spawn_monster(Point { x: 3, y: 2 }, "mon_squirrel")
        .unwrap();
    restored
        .spawn_monster(Point { x: 2, y: 1 }, "mon_squirrel")
        .unwrap();
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
}
