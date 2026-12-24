//! Automatic firing for vehicle turrets (`VEH_TURRET_AUTO`): empty vehicles
//! engage one hostile creature per turn within range and line of sight, hold
//! fire when a friendly actor stands on the shot path, pick the same target
//! after save/reload, and keep default state omitted from snapshots.

use crt_core::{
    vehicles::{TurretRef, VehicleCatalog},
    Action, Calendar, Catalog, Direction, MapSpec, Outcome, Point, Survivor, Wave, World,
    WorldSnapshot,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn part(id: &str, item: &str, location: &str, flags: &[&str]) -> Value {
    json!({
        "type": "vehicle_part",
        "id": id,
        "item": item,
        "location": location,
        "symbol": "+",
        "durability": 100,
        "flags": flags
    })
}

fn rig_catalog() -> VehicleCatalog {
    let mut gun = part("m249", "m249", "on_turret", &["TURRET"]);
    gun["requirements"] = json!({"install": {"time": 100}, "removal": {"time": 100}});
    let rows = vec![
        part(
            "frame",
            "frame",
            "structure",
            &["MOUNTABLE", "INITIAL_PART"],
        ),
        part(
            "bench",
            "frame",
            "center",
            &["SEAT", "BOARDABLE", "CONTROLS"],
        ),
        part("turret_mount", "turret_mount", "center", &["TURRET_MOUNT"]),
        part(
            "manual_mount",
            "frame",
            "center",
            &["TURRET_MOUNT", "MANUAL"],
        ),
        part("battery", "storage_battery", "fuel_source", &[]),
        gun,
        json!({
            "type": "vehicle",
            "id": "rig",
            "name": "rig",
            "parts": [
                { "x": 0, "y": 0, "parts": ["frame", "bench"] },
                { "x": 1, "y": 0, "parts": ["frame", "turret_mount", "m249"] },
                { "x": 0, "y": 1, "parts": ["frame", "battery"] }
            ]
        }),
        json!({
            "type": "vehicle",
            "id": "manual_rig",
            "name": "manual_rig",
            "parts": [
                { "x": 0, "y": 0, "parts": ["frame", "bench"] },
                { "x": 1, "y": 0, "parts": ["frame", "manual_mount", "m249"] },
                { "x": 0, "y": 1, "parts": ["frame", "battery"] }
            ]
        }),
    ];
    VehicleCatalog::from_json(&Value::from(rows).to_string()).unwrap()
}

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

const SEAT: Point = Point { x: 10, y: 10 };
const TURRET: TurretRef = TurretRef {
    vehicle: 1,
    part: 4,
};

fn yard(wave: Wave, player: Point) -> World<'static> {
    let map: MapSpec =
        serde_json::from_value(json!({"fill_ter": "t_floor", "rows": vec![".".repeat(40); 21]}))
            .unwrap();
    let mut w = World::new(map.build(data()).unwrap(), player).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.prepare_gun_mods().unwrap();
    w.prepare_advanced_gun_mods().unwrap();
    w.prepare_burst_fire().unwrap();
    w.seed_combat(42);
    w.enable_vehicles(&rig_catalog(), Calendar::default())
        .unwrap();
    w.spawn_vehicle("rig", SEAT, Direction::East, 100).unwrap();
    w
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn reload(wave: Wave, player: Point, zombies: &[Point], saved: &Value) -> World<'static> {
    let mut fresh = yard(wave, player);
    for &at in zombies {
        fresh.spawn_monster(at, "mon_zombie").unwrap();
    }
    let snapshot: WorldSnapshot = serde_json::from_value(saved.clone()).unwrap();
    fresh
        .restore_snapshot(&snapshot, |_| unreachable!())
        .expect("restore snapshot");
    assert_eq!(save(&fresh), *saved);
    fresh
}

fn load_ammo(w: &mut World<'_>) {
    for id in ["belt223", "223"] {
        let kind = data().item_kind(id).unwrap();
        w.give_starting_item(kind).unwrap();
    }
    w.reload_turret(TURRET).unwrap();
}

/// Checks that an auto-firing turret on an empty vehicle acquires a hostile
/// zombie within range and line of sight and fires on wait.
#[test]
fn auto_turret_fires_at_hostile_from_empty_vehicle() {
    let mut w = yard(Wave::CURRENT, p(11, 9));
    load_ammo(&mut w);
    let target = p(16, 10);
    w.spawn_monster(target, "mon_zombie").unwrap();
    w.set_turret_auto_fire(TURRET, true).unwrap();
    assert!(w.turret_auto_fire(TURRET));
    assert_eq!(w.auto_turret_target(TURRET), Some(target));
    let before_rounds = w.turret(TURRET).unwrap().rounds;
    assert!(before_rounds > 0);
    assert_eq!(w.apply(Action::Wait), Outcome::Waited);
    let after_rounds = w.turret(TURRET).unwrap().rounds;
    assert!(
        after_rounds < before_rounds,
        "expected turret to spend ammo: {before_rounds} -> {after_rounds}"
    );
}

/// Checks that an auto-firing turret refuses to shoot when the survivor stands
/// directly on the shot path between the turret and the hostile creature.
#[test]
fn auto_turret_holds_fire_when_player_is_on_shot_path() {
    let mut w = yard(Wave::CURRENT, p(11, 9));
    load_ammo(&mut w);
    for dir in [
        Direction::East,
        Direction::East,
        Direction::East,
        Direction::South,
    ] {
        w.apply(Action::Step(dir));
    }
    assert_eq!(w.player(), p(14, 10));
    w.spawn_monster(p(17, 10), "mon_zombie").unwrap();
    w.set_turret_auto_fire(TURRET, true).unwrap();
    assert_eq!(w.auto_turret_target(TURRET), None);
    let before_rounds = w.turret(TURRET).unwrap().rounds;
    let before_hp = w.hp();
    assert_eq!(w.apply(Action::Wait), Outcome::Waited);
    assert_eq!(w.turret(TURRET).unwrap().rounds, before_rounds);
    assert_eq!(w.hp(), before_hp);
}

/// Checks that target selection is deterministic across snapshot save/reload
/// and that disabling an untouched turret leaves no saved state behind.
#[test]
fn auto_turret_target_survives_reload_and_respects_wave_gate() {
    let mut w = yard(Wave::CURRENT, p(11, 9));
    // Disabling an untouched turret creates no saved systems state.
    w.set_turret_auto_fire(TURRET, false).unwrap();
    let empty = save(&w);
    assert!(
        empty["vehicles"]["vehicles"][0]["parts"][TURRET.part]
            .get("systems")
            .is_none(),
        "untouched turret must omit systems state"
    );

    load_ammo(&mut w);
    w.spawn_monster(p(16, 11), "mon_zombie").unwrap();
    w.spawn_monster(p(16, 9), "mon_zombie").unwrap();
    w.set_turret_auto_fire(TURRET, true).unwrap();
    let picked = w.auto_turret_target(TURRET).expect("expected target");
    let saved = save(&w);
    let again = reload(Wave::CURRENT, p(11, 9), &[p(16, 11), p(16, 9)], &saved);
    assert!(again.turret_auto_fire(TURRET));
    assert_eq!(again.auto_turret_target(TURRET), Some(picked));

    // Earlier wave disables automatic turrets completely.
    let mut old = yard(Wave::of_release("0.209.0").unwrap(), p(10, 8));
    assert!(!old.auto_turrets_enabled());
    assert!(old.set_turret_auto_fire(TURRET, true).is_err());

    // A tampered 0.209.0 snapshot with `auto_fire: true` must fail restore.
    let mut tampered = saved;
    tampered["wave"] = serde_json::to_value(Wave::of_release("0.209.0").unwrap()).unwrap();
    let snapshot: WorldSnapshot = serde_json::from_value(tampered).unwrap();
    let mut fresh = yard(Wave::of_release("0.209.0").unwrap(), p(11, 9));
    for at in [p(16, 11), p(16, 9)] {
        fresh.spawn_monster(at, "mon_zombie").unwrap();
    }
    assert!(fresh
        .restore_snapshot(&snapshot, |_| unreachable!())
        .is_err());
}

/// Checks that a turret on a `MANUAL` mount rejects automatic targeting, that
/// a friendly resident on the shot path stops fire, and that a vehicle parked
/// in another zone does not target active-zone zombies.
#[test]
fn auto_turret_rejects_manual_other_zone_and_friendly_line() {
    // Manual turret refuses auto_fire.
    let map: MapSpec =
        serde_json::from_value(json!({"fill_ter": "t_floor", "rows": vec![".".repeat(40); 21]}))
            .unwrap();
    let mut manual = World::new(map.build(data()).unwrap(), p(11, 9)).unwrap();
    manual.enable_wave(Wave::CURRENT).unwrap();
    manual.set_survivor(Survivor::new(data())).unwrap();
    manual.enable_injuries().unwrap();
    manual.enable_combat().unwrap();
    manual.enable_ranged().unwrap();
    manual.prepare_gun_mods().unwrap();
    manual.prepare_advanced_gun_mods().unwrap();
    manual.prepare_burst_fire().unwrap();
    manual
        .enable_vehicles(&rig_catalog(), Calendar::default())
        .unwrap();
    manual
        .spawn_vehicle("manual_rig", SEAT, Direction::East, 100)
        .unwrap();
    assert_eq!(
        manual.set_turret_auto_fire(TURRET, true),
        Err(crt_core::vehicles::TurretFault::HandOnly)
    );

    // Friendly NPC on the shot path holds fire.
    let mut w = yard(Wave::CURRENT, p(11, 9));
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_community(data().community_catalog().unwrap())
        .unwrap();
    load_ammo(&mut w);
    w.spawn_npc("NPC_evac_shelter_survivor", p(14, 10)).unwrap();
    w.spawn_monster(p(17, 10), "mon_zombie").unwrap();
    w.set_turret_auto_fire(TURRET, true).unwrap();
    assert_eq!(w.auto_turret_target(TURRET), None);
    let before_rounds = w.turret(TURRET).unwrap().rounds;
    assert_eq!(w.apply(Action::Wait), Outcome::Waited);
    assert_eq!(w.turret(TURRET).unwrap().rounds, before_rounds);

    // Moving to another zone keeps the parked turret from targeting active-zone zombies.
    let other_map: MapSpec =
        serde_json::from_value(json!({"fill_ter": "t_floor", "rows": vec![".".repeat(40); 21]}))
            .unwrap();
    let mut other = World::new(other_map.build(data()).unwrap(), p(11, 9)).unwrap();
    other.enable_wave(Wave::CURRENT).unwrap();
    w.enter_zone("elsewhere", Some(other)).unwrap();
    w.spawn_monster(p(16, 10), "mon_zombie").unwrap();
    assert_eq!(w.auto_turret_target(TURRET), None);
    assert_eq!(w.apply(Action::Wait), Outcome::Waited);
}
