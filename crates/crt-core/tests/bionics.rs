//! Implant installation and energy accounting using real carried items.
use crt_core::{
    Action::{Pickup, Step, ToggleRun, Wait},
    Calendar, Catalog,
    Direction::East,
    MapSpec, Outcome, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};
fn p(x: u16) -> Point {
    Point { x, y: 0 }
}
fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load_for_mission(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
            .unwrap()
    })
}
fn setup(d: &Catalog) -> World<'_> {
    let map: MapSpec =
        serde_json::from_value(json!({"rows":["..............."],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(map.build(d).unwrap(), p(0)).unwrap();
    w.set_survivor(Survivor::new(d)).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_mobility(0).unwrap();
    w.enable_senses(Calendar::new(0, 0, 30).unwrap()).unwrap();
    w
}
fn game(installed: &[&str], power: u64) -> World<'static> {
    let mut w = setup(data());
    w.enable_bionics(installed, power).unwrap();
    w
}
fn saved(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn carry(w: &mut World<'_>, name: &str) -> u64 {
    let id = w.place_single_by_id(p(1), name).unwrap();
    assert!(matches!(w.apply(Pickup(id)), Outcome::PickedUp(_)));
    id
}

/// Read the body slot table and both storage module sizes. Installing more
/// than one copy is allowed for storage but not duplicate speed enhancers.
#[test]
fn bn_capacity_and_passive_modifiers() {
    let d = data();
    assert_eq!((d.bionic_slots("eyes"), d.bionic_slots("torso")), (4, 80));
    let mut w = setup(d);
    let base = w.load();
    let prior = saved(&w);
    assert!(w.enable_bionics(&["bio_speed", "bio_speed"], 0).is_err());
    assert!(w.enable_bionics(&["bio_power_storage"], 100_001).is_err());
    assert!(w.enable_bionics(&["unknown"], 0).is_err());
    assert_eq!(saved(&w), prior);
    w.enable_bionics(
        &[
            "bio_power_storage",
            "bio_power_storage",
            "bio_power_storage_mkII",
            "bio_speed",
            "bio_weight",
            "bio_storage",
        ],
        100,
    )
    .unwrap();
    assert_eq!((w.bionic_capacity_j(), w.bionic_power_j()), (450_000, 100));
    assert_eq!(w.bionic_slots_used("torso"), 24);
    assert_eq!(w.speed(), 110);
    assert_eq!(w.load().capacity_mg, base.capacity_mg + 20_000_000);
    assert_eq!(w.load().storage_ml, base.storage_ml + 2_000);
}

/// A physical CBM is consumed only on completion. Time spent installing
/// another implant cannot refund power drawn by an existing one.
#[test]
fn install_and_resume() {
    let start = || game(&["bio_power_storage", "bio_flashlight"], 10_000);
    let mut w = start();
    let id = carry(&mut w, "bio_power_storage_mkII");
    w.set_bionic("bio_flashlight", true).unwrap();
    let before = w.elapsed_moves();
    assert!(w.install_bionic(id).unwrap());
    assert!(w.instance(id).is_none());
    assert_eq!(w.elapsed_moves() - before, 60_000);
    assert_eq!(
        (w.bionic_capacity_j(), w.bionic_power_j()),
        (350_000, 10_000 - 8 * 601)
    );
    let mut other = start();
    other
        .restore_snapshot(
            &serde_json::from_value(saved(&w)).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    assert_eq!(saved(&w), saved(&other));
    for who in [&mut w, &mut other] {
        who.advance_time(901).unwrap();
    }
    assert_eq!(saved(&w), saved(&other));
}

/// Drain only whole kilojoules that fit in storage. A second cell in the
/// stack retains its own charge and a refused transfer costs no time.
#[test]
fn compatible_cell_recharges_only_free_space() {
    let mut w = game(&["bio_power_storage", "bio_batteries"], 97_250);
    let a = carry(&mut w, "light_battery_cell");
    let b = carry(&mut w, "light_battery_cell");
    let original = w.battery(a).unwrap().charges;
    if original == 0 {
        w.set_charger(p(0)).unwrap();
        for id in [a, b] {
            w.apply(crt_core::Action::Charge { id, amount: 10 });
        }
    }
    let original = w.battery(a).unwrap().charges;
    assert_eq!(w.fuel_bionics(a, 50).unwrap(), 2);
    assert_eq!(w.bionic_power_j(), 99_250);
    assert_eq!(
        (w.battery(a).unwrap().charges, w.battery(b).unwrap().charges),
        (original - 2, original)
    );
    let before = saved(&w);
    assert!(w.fuel_bionics(b, 1).is_err());
    assert_eq!(before, saved(&w));
}

/// Switch from night vision to a flashlight. Only the latter should light
/// the map. At a whole-second boundary the less costly device survives.
#[test]
fn light_sight_and_partial_seconds() {
    let start = || {
        game(
            &["bio_power_storage", "bio_flashlight", "bio_night_vision"],
            44,
        )
    };
    let mut w = start();
    let dark = w.light_at(p(4));
    assert!(!w.can_see(p(9)));
    w.set_bionic("bio_night_vision", true).unwrap();
    assert!(w.can_see(p(9)));
    assert_eq!(w.light_at(p(4)), dark);
    w.set_bionic("bio_flashlight", true).unwrap();
    assert!(w.light_at(p(4)) > dark);
    assert!(!w.light_on());
    let mut split = w.clone();
    split.advance_time(99).unwrap();
    assert_eq!(split.bionic_power_j(), 26);
    split.advance_time(1).unwrap();
    assert_eq!(split.bionic_power_j(), 8);
    split.advance_time(100).unwrap();
    w.advance_time(200).unwrap();
    assert_eq!(saved(&w), saved(&split));
    assert_eq!(w.bionic_power_j(), 0);
    assert!(w.bionic_active("bio_flashlight") && !w.bionic_active("bio_night_vision"));
    w.apply(Wait);
    assert!(!w.bionic_active("bio_flashlight"));
    assert_eq!(w.light_at(p(4)), dark);
    assert!(!w.can_see(p(9)));
    assert!(w.set_bionic("bio_night_vision", true).is_err());
}

/// Both action costs use the same installed servo as the movement preview.
/// A low reserve falls back to the unpowered servo before spending moves.
#[test]
fn servo_charges_only_successful_steps() {
    let mut w = game(&["bio_power_storage", "bio_jointservo"], 100);
    assert_eq!(w.movement_cost(100, false, false), 95);
    w.set_bionic("bio_jointservo", true).unwrap();
    assert_eq!(w.movement_cost(100, false, false), 90);
    assert_eq!(w.apply(Step(East)), Outcome::Moved);
    assert_eq!((w.bionic_power_j(), w.elapsed_moves()), (65, 90));
    w.apply(ToggleRun);
    assert_eq!(w.bionic_power_j(), 65);
    assert_eq!(w.movement_cost(100, false, true), 37);
    w.apply(Step(East));
    assert_eq!(w.bionic_power_j(), 10);
    assert_eq!(w.movement_cost(100, false, true), 47);
    w.apply(Step(East));
    assert!(!w.bionic_active("bio_jointservo"));
    assert_eq!(w.bionic_power_j(), 10);
}

fn local() -> Catalog {
    let mut rows = vec![
        json!({"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".","flags":"TRANSPARENT"}),
        json!({"type":"bionic","id":"shield","occupied_bodyparts":[["torso",7]],"bash_protec":[["torso",6]]}),
        json!({"type":"bionic","id":"bag","occupied_bodyparts":[["torso",4]],"weight_capacity_bonus":"1 kg"}),
        json!({"type":"BIONIC_ITEM","id":"bag","weight":"70 g","volume":"50 ml"}),
        json!({"type":"MONSTER","id":"raider","hp":100,"speed":100,"vision_night":5,"melee_skill":100,"melee_dice":8,"melee_dice_sides":1,"aggression":100,"flags":["SEES"]}),
    ];
    for part in crt_core::BodyPart::ALL {
        rows.push(json!({"type":"body_part","id":part.id(),"hit_size_relative":[0,u8::from(part==crt_core::BodyPart::Torso),0],"bionic_slots":10}));
    }
    Catalog::from_json(&serde_json::to_string(&rows).unwrap()).unwrap()
}

/// Installed armor contributes to the ordinary combat report and shares
/// the same torso slot budget as a second, otherwise compatible implant.
#[test]
fn armor_and_body_slots() {
    let d = local();
    let mut w = setup(&d);
    w.enable_bionics(&["shield"], 0).unwrap();
    let item = carry(&mut w, "bag");
    let before = saved(&w);
    assert!(w.install_bionic(item).is_err());
    assert_eq!(saved(&w), before);
    w.spawn_monster(p(1), "raider").unwrap();
    w.apply(Wait);
    assert_eq!((w.last_hit_blocked(), w.damage_taken()), (6, 2));
}

/// A hostile hit during installation interrupts the work. The physical
/// CBM remains in the survivor's inventory for a later attempt.
#[test]
fn interruption_keeps_the_cbm() {
    let d = local();
    let mut w = setup(&d);
    w.enable_bionics(&[], 0).unwrap();
    let item = carry(&mut w, "bag");
    w.spawn_monster(p(1), "raider").unwrap();
    let before = w.elapsed_moves();
    assert!(!w.install_bionic(item).unwrap());
    assert!(!w.has_bionic("bag") && w.instance(item).is_some());
    assert_eq!(w.elapsed_moves() - before, 100);
}

/// Restore requires the original hardware and refuses activation of a
/// missing or passive device, slot overflow and impossible power levels.
#[test]
fn reject_altered_bionics() {
    let start = || game(&["bio_power_storage", "bio_night_vision"], 10_000);
    let original = saved(&start());
    for (k, v) in [
        ("installed", json!({"bio_power_storage":1})),
        ("power", json!(100001)),
        (
            "installed",
            json!({"bio_power_storage":1,"bio_night_vision":1,"bio_speed":1}),
        ),
        ("active", json!(["bio_flashlight"])),
        ("active", json!(["bio_power_storage"])),
    ] {
        let mut altered = original.clone();
        altered["bionics"][k] = v;
        let mut w = start();
        assert!(w
            .restore_snapshot(
                &serde_json::from_value(altered).unwrap(),
                |_| unreachable!()
            )
            .is_err());
        assert_eq!(saved(&w), original);
    }
}

#[path = "bionics/combat.rs"]
mod combat;
#[path = "bionics/surgery.rs"]
mod surgery;
#[path = "bionics/survival.rs"]
mod survival;
#[path = "bionics/travel.rs"]
mod travel;
