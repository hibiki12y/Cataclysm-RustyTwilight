//! UPS guns (`world/ranged/powered.rs`), here for the item records.

use std::{path::Path, sync::OnceLock};

use serde_json::json;

use super::World;
use crate::{Action, Catalog, MapSpec, Outcome, Point, Survivor, Wave};

fn catalog() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_with_maps(&root).unwrap().0
    })
}

fn blank(wave: Wave) -> World<'static> {
    let d = catalog();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows": vec!["............"; 5], "fill_ter": "t_grass"}))
            .unwrap();
    let mut w = World::new(spec.build(d).unwrap(), Point { x: 1, y: 1 }).unwrap();
    w.enable_wave(wave).unwrap();
    let mut survivor = Survivor::new(d);
    survivor.strength = 14;
    w.set_survivor(survivor).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.prepare_gun_mods().unwrap();
    w.prepare_advanced_gun_mods().unwrap();
    w.prepare_burst_fire().unwrap();
    w
}

fn give(w: &mut World<'static>, id: &str) -> u64 {
    w.give_starting_item(catalog().item_kind(id).unwrap())
        .unwrap()
}

fn ups(w: &mut World<'static>, charges: u32) -> u64 {
    let device = give(w, "UPS_off");
    let cell = give(w, "heavy_battery_cell");
    w.items.isolate(cell).stored_charges = Some(charges);
    let batch = w.items.batches.remove(&cell).unwrap();
    w.items.nested.insert(device, cell, batch);
    device
}

fn advanced(w: &mut World<'static>, charges: u32) -> u64 {
    let device = give(w, "adv_UPS_off");
    w.items.isolate(device).stored_charges = Some(charges);
    device
}

fn charges(w: &World<'static>, id: u64) -> u32 {
    let kind = w.items.batch(id).unwrap().1.kind;
    w.ups_item_charges(id, kind)
}

fn wield(w: &mut World<'static>, gun: &str) -> u64 {
    let id = give(w, gun);
    w.replace_starting_weapon(id).unwrap();
    assert_eq!(w.weapon_instance(), Some(id), "{gun} wielded");
    id
}

const TARGET: Point = Point { x: 6, y: 1 };

fn shoot(w: &mut World<'static>) -> Outcome {
    w.apply(Action::Shoot(TARGET))
}

/// What: a laser takes `ups_charges` for each shot, an AUTO burst ends
/// where the power ends, and without power it does not fire. Why: BN
/// `ranged::fire_gun`. How: 100 charges pay two of four 40-charge shots.
#[test]
fn a_laser_burst_ends_where_the_power_ends() {
    let mut w = blank(Wave::CURRENT);
    let device = ups(&mut w, 100);
    let gun = wield(&mut w, "laser_rifle");
    assert_eq!(w.ups_drain(gun), 40);
    assert_eq!(w.wielded_ranged().unwrap().rounds, 2);
    w.cycle_fire_mode().unwrap();
    assert_eq!(w.fire_mode(gun), Some("AUTO"));
    assert_eq!(shoot(&mut w), Outcome::Fired);
    assert_eq!(charges(&w, device), 20);
    assert_eq!(w.ranged_report().unwrap().burst.as_ref().unwrap().fired, 2);
    assert!(w.gun_power_short());
    assert_eq!(shoot(&mut w), Outcome::NoAmmo);
    assert_eq!(charges(&w, device), 20);
}

/// What: fitted capacitors change the cost and an advanced UPS gives two
/// charges of power for one. Why: BN `get_gun_ups_drain` and
/// `use_ups_charges`. How: 60 and 20 charge lasers drain one advanced UPS.
#[test]
fn capacitors_and_an_advanced_ups_change_the_cost() {
    for (part, drain, left) in [
        ("high_density_capacitor", 60, 20),
        ("mod_makeshift_capacitor", 20, 40),
    ] {
        let mut w = blank(Wave::CURRENT);
        let device = advanced(&mut w, 50);
        assert_eq!(w.gun_power(), 100);
        let gun = wield(&mut w, "laser_rifle");
        let fitted = give(&mut w, part);
        w.install_mod(gun, fitted);
        assert_eq!(w.ups_drain(gun), drain, "{part}");
        assert_eq!(shoot(&mut w), Outcome::Fired, "{part}");
        assert_eq!(charges(&w, device), left, "{part}");
    }
}

/// What: the Unified Power System bionic pays before a carried UPS. Why:
/// BN `Character::use_charges`. How: 50 kJ and 100 charges pay two shots.
#[test]
fn the_bionic_pays_before_the_carried_ups() {
    let mut w = blank(Wave::CURRENT);
    w.enable_bionics(&["bio_power_storage", "bio_ups"], 50_000)
        .unwrap();
    w.set_bionic("bio_ups", true).unwrap();
    let device = ups(&mut w, 100);
    wield(&mut w, "laser_rifle");
    assert_eq!(w.gun_power(), 150);
    assert_eq!(shoot(&mut w), Outcome::Fired);
    assert_eq!((w.bionic_power_j(), charges(&w, device)), (10_000, 100));
    assert_eq!(shoot(&mut w), Outcome::Fired);
    assert_eq!((w.bionic_power_j(), charges(&w, device)), (0, 70));
}

/// What: a UPS gun with rounds needs both, and loses neither when the
/// power is short. Why: BN limits shots by both. How: an 80-charge rail
/// rifle with 100 charges fires once and keeps its other rails.
#[test]
fn a_rail_rifle_needs_rounds_and_power() {
    let mut w = blank(Wave::CURRENT);
    let device = ups(&mut w, 100);
    let gun = wield(&mut w, "heavy_rail_rifle");
    let kind = catalog().gun_stats(catalog().item_kind("heavy_rail_rifle").unwrap());
    assert!(kind.is_none(), "not a gun of older releases");
    let rails = give(&mut w, "rebar_rail");
    w.items.portions.insert(rails, 5);
    assert_eq!(w.apply(Action::Reload), Outcome::Reloaded);
    let loaded = w.wielded_ranged().unwrap().rounds;
    assert!(loaded >= 2);
    assert_eq!(shoot(&mut w), Outcome::Fired);
    assert_eq!(charges(&w, device), 20);
    assert_eq!(w.wielded_ranged().unwrap().rounds, loaded - 1);
    assert_eq!(shoot(&mut w), Outcome::NoAmmo);
    assert_eq!(w.wielded_ranged().unwrap().rounds, loaded - 1);
    assert_eq!(w.ups_drain(gun), 80);
}

/// What: power, fire mode and fitted parts survive a save between shots.
/// Why: the rule adds no saved state of its own. How: restore a snapshot
/// into a new game and fire the same shot in both.
#[test]
fn a_save_between_shots_resumes() {
    let mut w = blank(Wave::CURRENT);
    let device = ups(&mut w, 200);
    let gun = wield(&mut w, "laser_rifle");
    let fitted = give(&mut w, "high_density_capacitor");
    w.install_mod(gun, fitted);
    w.cycle_fire_mode().unwrap();
    let extra = advanced(&mut w, 60);
    assert_eq!(shoot(&mut w), Outcome::Fired);
    assert_eq!((charges(&w, device), charges(&w, extra)), (0, 40));
    let saved = w.snapshot().unwrap();
    let mut restored = blank(Wave::CURRENT);
    restored
        .restore_snapshot(&saved, |_| unreachable!())
        .unwrap();
    assert_eq!(restored.fire_mode(gun), Some("AUTO"));
    assert_eq!(restored.ups_drain(gun), 60);
    assert_eq!(restored.gun_power(), 80);
    assert_eq!(shoot(&mut restored), shoot(&mut w));
    assert_eq!(charges(&restored, extra), charges(&w, extra));
    assert_eq!(restored.gun_power(), 20);
}

/// What: an older campaign keeps a laser as a plain thing. Why: released
/// saves must replay unchanged. How: the same items in wave 0.209.0.
#[test]
fn an_older_campaign_has_no_ups_guns() {
    let mut w = blank(Wave::of_release("0.209.0").unwrap());
    let device = ups(&mut w, 100);
    let gun = give(&mut w, "laser_rifle");
    assert!(
        w.replace_starting_weapon(gun).is_err(),
        "not wielded before"
    );
    assert!(w.wielded_ranged().is_none());
    assert_eq!((w.ups_drain(gun), w.gun_power()), (0, 0));
    let before = charges(&w, device);
    assert_ne!(shoot(&mut w), Outcome::Fired);
    assert_eq!(charges(&w, device), before);
}
