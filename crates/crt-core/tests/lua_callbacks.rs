#![cfg(feature = "lua")]
//! Run the original obsolete callback module against physical equipment.
use crt_core::{mods::ModIndex, Action, Catalog, MapSpec, Outcome, Point, Survivor, World};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};
const ID: &str = "callback_lua_test";
const GEN: &str = "bio_perpetual_test";
const TASTE: &str = "bio_taste_blocker";
fn data() -> &'static Catalog {
    static C: OnceLock<Catalog> = OnceLock::new();
    C.get_or_init(|| {
        ModIndex::discover(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods"))
            .unwrap()
            .resolve_existing(&[ID])
            .unwrap()
            .load_with_maps()
            .unwrap()
            .0
    })
}
fn start(enabled: bool, manual: bool) -> World<'static> {
    let c = data();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["....."],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(c).unwrap(), Point { x: 2, y: 0 }).unwrap();
    w.set_survivor(Survivor::new(c)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_bionics(&["bio_power_storage"], 0).unwrap();
    w.set_manual_pickup(manual);
    if enabled {
        w.enable_lua(&c.start_lua(&[ID]).unwrap()).unwrap();
    }
    w
}
fn save(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn reports(w: &World, part: &str) -> bool {
    w.lua_messages().any(|s| s.contains(part))
}

/// Only explicit approval installs two switches and two physical items. Check
/// power before and after switching the active generator back to passive.
#[test]
fn approved_callback_kit_charges_and_resumes_once() {
    let mut disabled = start(false, false);
    assert!(!disabled.has_bionic(GEN));
    assert_eq!(disabled.instances().count(), 0);
    let mut w = start(true, false);
    assert!(w.bionic_active(GEN) && w.bionic_active(TASTE));
    assert_eq!(w.instances().count(), 2);
    assert_eq!(w.bionic_slots_used("mouth"), 1);
    assert!(reports(&w, "Perpetual Generator installed into"));
    assert!(reports(&w, "Taste Modifier activated by"));
    w.advance_time(200).unwrap();
    assert_eq!(w.bionic_power_j(), 4000);
    w.set_bionic(GEN, false).unwrap();
    assert!(reports(&w, "Perpetual Generator deactivated by"));
    w.advance_time(100).unwrap();
    assert_eq!(w.bionic_power_j(), 5000);
    let snapshot = w.snapshot().unwrap();
    assert!(disabled
        .restore_snapshot(&snapshot, |_| unreachable!())
        .is_err());
    let mut copy = start(true, false);
    copy.restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert_eq!(save(&w), save(&copy));
    assert_eq!(copy.instances().count(), 2);
    copy.set_bionic(GEN, true).unwrap();
    copy.advance_time(100).unwrap();
    assert_eq!(copy.bionic_power_j(), 7000);
    let mut invalid = save(&copy);
    invalid["lua_storage"][ID]["new_power"] = json!({"integer":777});
    assert!(start(true, false)
        .restore_snapshot(
            &serde_json::from_value(invalid).unwrap(),
            |_| unreachable!()
        )
        .is_err());
}

/// Preview both actual equipment prompts and confirm them. The stick retains
/// its physical identity after a real drop, pickup, damage and checkpoint.
#[test]
fn equipment_callbacks_follow_the_same_item() {
    let mut w = start(true, false);
    let stick = w.instance(1).unwrap().kind;
    let hat = w.instance(2).unwrap().kind;
    assert!(start(false, false).weapon_stats(stick).is_none());
    assert_eq!(w.weapon_stats(stick).unwrap().bashing, 18);
    assert_eq!(w.item_definition(stick).unwrap().to_hit, -1);
    let before = save(&w);
    assert_eq!(
        w.lua_item_question(Action::ToggleInstance(1)).unwrap(),
        Some(("TEST | Equip this item?".into(), true))
    );
    assert_eq!(save(&w), before);
    assert_eq!(w.apply(Action::ToggleInstance(1)), Outcome::Wielded(stick));
    assert!(reports(&w, "You wield"));
    assert!(reports(&w, "ticks at (2,0,0)"));
    assert_eq!(w.damage_weapon(1), Some(false));
    assert!(reports(&w, "TEST | Your"));
    assert_eq!(w.apply(Action::ToggleInstance(1)), Outcome::Stowed(stick));
    assert!(reports(&w, "You unwield"));
    assert_eq!(
        w.lua_item_question(Action::ToggleInstance(2)).unwrap(),
        Some(("TEST | Wear this item?".into(), true))
    );
    assert_eq!(w.apply(Action::ToggleInstance(2)), Outcome::Worn(hat));
    assert!(reports(&w, "You don"));
    assert_eq!(w.apply(Action::ToggleInstance(2)), Outcome::Removed(hat));
    assert!(reports(&w, "You take your"));
    let drop = Action::Drop {
        id: 1,
        count: 1,
        position: w.player(),
    };
    assert_eq!(
        w.lua_item_question(drop).unwrap(),
        Some(("TEST |Drop this item?".into(), false))
    );
    assert_eq!(w.apply(drop), Outcome::Dropped(stick));
    let mut copy = start(true, false);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(save(&copy), save(&w));
    assert_eq!(copy.apply(Action::Pickup(1)), Outcome::PickedUp(stick));
    assert!(reports(&copy, "You pick up"));
    assert_eq!(copy.weapon_condition(1).unwrap().damage, 1);
}

/// With no pockets both items must stay on reachable ground. Picking up a
/// weapon invokes the original wield query before the normal equipment swap.
#[test]
fn callback_kit_respects_carrying_capacity() {
    let mut w = start(true, true);
    assert!(w.instances().all(|it| it.position == Some(w.player())));
    let stick = w.instance(1).unwrap().kind;
    assert_eq!(
        w.lua_item_question(Action::Pickup(1)).unwrap(),
        Some(("TEST | Equip this item?".into(), true))
    );
    assert_eq!(w.apply(Action::Pickup(1)), Outcome::PickedUp(stick));
    assert_eq!(w.weapon_instance(), Some(1));
    assert!(reports(&w, "You wield"));
    assert_eq!(
        w.apply(Action::Drop {
            id: 1,
            count: 1,
            position: w.player()
        }),
        Outcome::Dropped(stick)
    );
    assert!(reports(&w, "You unwield"));
}

/// An approved callback generator must still use the BN callback rates
/// when the same world has a second, ordinary implant with an internal tank.
#[test]
fn callback_and_internal_tank_use_the_same_reserve() {
    let (mut data, _) =
        ModIndex::discover(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods"))
            .unwrap()
            .resolve_existing(&[ID])
            .unwrap()
            .load_with_maps()
            .unwrap();
    data.enable_implant_rules();
    let make = || {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["....."],"fill_ter":"t_floor"})).unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), Point { x: 2, y: 0 }).unwrap();
        w.set_survivor(Survivor::new(&data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_surgery(&["bio_power_storage", "bio_batteries"], 0, 8)
            .unwrap();
        w.enable_lua(&data.start_lua(&[ID]).unwrap()).unwrap();
        w
    };
    let mut w = make();
    w.advance_time(200).unwrap();
    assert_eq!(w.bionic_power_j(), 4000);
    w.set_bionic(GEN, false).unwrap();
    let mut copy = make();
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    copy.advance_time(100).unwrap();
    assert_eq!(copy.bionic_power_j(), 5000);
    assert!(copy.implant_fuel().unwrap().is_empty());
}
