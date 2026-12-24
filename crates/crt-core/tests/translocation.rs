//! Registered translocator gates: examining, naming, unregistering,
//! saving/restoring across zones, wave gating and refusing invalid travel
//! without altering world state.

use std::{path::Path, sync::OnceLock};

use crt_core::{
    mods::ModIndex,
    vehicles::{VehicleAction, VehicleCatalog},
    Action, Calendar, Catalog, Direction, MapSpec, Outcome, Point, Survivor, Translocator,
    TranslocatorLocation, Wave, World, ZombieStats,
};
use serde_json::{json, Value};

fn older() -> Wave {
    Wave::of_release("0.209.0").unwrap()
}

const START: Point = Point { x: 1, y: 1 };
const GATE_A: Point = Point { x: 2, y: 1 };
const GATE_B: Point = Point { x: 0, y: 0 };
const OTHER_FLOOR: Point = Point { x: 3, y: 2 };

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        ModIndex::discover(&root.join("mods"))
            .unwrap()
            .resolve(&["MagicalNights"])
            .unwrap()
            .load_for_mission()
            .unwrap()
    })
}

fn gate_map(rows: &[&str]) -> MapSpec {
    serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_floor",
        "furniture": {
            "G": "f_magiclysm_translocator_gate"
        }
    }))
    .unwrap()
}

fn new_world(wave: Wave, rows: &[&str], player: Point) -> World<'static> {
    let mut world = World::new(gate_map(rows).build(data()).unwrap(), player).unwrap();
    world.enable_wave(wave).unwrap();
    world
}

fn dummy(world: &mut World<'_>, pos: Point) {
    world
        .spawn_zombie(
            pos,
            ZombieStats {
                hp: 10,
                speed: 100,
                vision_night: 10,
                melee_dice: 1,
                melee_dice_sides: 1,
                attack_cost: 100,
            },
        )
        .unwrap();
}

fn snap(world: &World<'_>) -> Value {
    serde_json::to_value(world.snapshot().unwrap()).unwrap()
}

fn restore(template: &World<'static>, saved: &Value, id: &str) -> anyhow::Result<World<'static>> {
    let mut copy = template.clone();
    copy.restore_snapshot(&serde_json::from_value(saved.clone())?, |zone| {
        if zone == id {
            World::new(
                gate_map(&["G...", "....", "...."]).build(data()).unwrap(),
                Point { x: 1, y: 0 },
            )
        } else {
            anyhow::bail!("unexpected zone {zone}")
        }
    })?;
    Ok(copy)
}

/// Checks that gates are unavailable before the package wave and that empty
/// state is omitted from snapshots even on the current wave.
#[test]
fn translocator_respects_wave_gate_and_omits_empty_state() {
    let mut old = new_world(older(), &["....", "..G.", "...."], START);
    assert!(old.has_translocator_at(GATE_A));
    assert!(old.register_translocator(GATE_A, "Home").is_err());
    assert!(old.translocators().is_empty());
    let old_saved = snap(&old);
    assert!(old_saved.get("features").is_none());

    let mut current = new_world(Wave::CURRENT, &["....", "..G.", "...."], START);
    assert!(current.translocators().is_empty());
    assert!(snap(&current).get("features").is_none());

    current
        .register_translocator(GATE_A, "  Home Gate  ")
        .unwrap();
    assert_eq!(current.translocators().len(), 1);
    assert!(snap(&current)
        .get("features")
        .and_then(|f| f.get("translocators"))
        .is_some());

    current.unregister_translocator("valley", GATE_A).unwrap();
    assert!(current.translocators().is_empty());
    assert!(snap(&current).get("features").is_none());
}

/// Checks examining within reach, rejecting out-of-reach/non-gate/duplicate/bad
/// names, and preserving the registered list across snapshot save and restore.
#[test]
fn translocator_register_unregister_and_snapshot_roundtrip() {
    let mut world = new_world(Wave::CURRENT, &["G...", "....", "...."], OTHER_FLOOR);

    assert!(world.register_translocator(GATE_B, "Too Far").is_err());
    assert!(world.register_translocator(OTHER_FLOOR, "Floor").is_err());
    assert!(world.register_translocator(GATE_B, "Bad\nName").is_err());
    assert!(world.translocators().is_empty());

    // Start next to the gate at (0, 0) and register it.
    world = new_world(Wave::CURRENT, &["G...", "....", "...."], START);
    let saved_template = world.clone();
    world.register_translocator(GATE_B, "Sanctuary").unwrap();
    assert!(world.knows_translocator("valley", GATE_B));
    assert!(world.register_translocator(GATE_B, "Duplicate").is_err());
    assert_eq!(
        world.translocators(),
        &[Translocator {
            zone: "valley".to_owned(),
            position: GATE_B,
            name: "Sanctuary".to_owned(),
        }]
    );
    assert_eq!(
        world.translocators()[0].location(),
        TranslocatorLocation {
            zone: "valley".to_owned(),
            position: GATE_B,
        }
    );

    let saved = snap(&world);
    let mut restored = restore(&saved_template, &saved, "").unwrap();
    assert_eq!(restored.translocators(), world.translocators());

    // Unknown zone in a tampered snapshot must be rejected.
    let mut bad = saved.clone();
    bad["features"]["translocators"]["gates"][0]["zone"] = json!("never_visited");
    assert!(restore(&saved_template, &bad, "").is_err());

    // Unknown field must be rejected (deny_unknown_fields).
    let mut extra = saved.clone();
    extra["features"]["translocators"]["extra"] = json!(true);
    assert!(restore(&saved_template, &extra, "").is_err());

    // Empty gates list cannot arise in play and must be rejected.
    let mut empty = saved.clone();
    empty["features"]["translocators"]["gates"] = json!([]);
    assert!(restore(&saved_template, &empty, "").is_err());

    restored.unregister_translocator("valley", GATE_B).unwrap();
    assert!(!restored.knows_translocator("valley", GATE_B));
    assert!(restored.unregister_translocator("valley", GATE_B).is_err());
}

/// Checks cross-zone travel via `enter_zone_at`, plus same-zone travel, while
/// ensuring missing gates or blocked tiles return an error with zero state change.
#[test]
fn translocator_travels_across_visited_zones_and_refuses_blocked_or_missing() {
    let valley_spec = gate_map(&["....", "..G.", "...."]);
    let cellar_spec = gate_map(&["G...", "....", "...."]);

    let mut world = World::new(valley_spec.build(data()).unwrap(), START).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world.register_translocator(GATE_A, "Valley Gate").unwrap();

    // Visit cellar and register a gate there.
    let cellar = World::new(cellar_spec.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap();
    world
        .enter_zone_at("cellar", Some(cellar), Point { x: 1, y: 0 })
        .unwrap();
    world.register_translocator(GATE_B, "Cellar Gate").unwrap();
    assert_eq!(world.active_zone(), "cellar");

    // Cannot travel to an unregistered tile or unvisited zone.
    let before = (world.active_zone().to_owned(), world.player());
    assert!(world.translocate_to("cellar", OTHER_FLOOR).is_err());
    assert!(world.translocate_to("unknown", GATE_B).is_err());
    assert_eq!((world.active_zone().to_owned(), world.player()), before);
    assert_eq!(world.translocators().len(), 2);

    // Cross-zone travel back to the valley gate succeeds via enter_zone_at.
    world.translocate_to("valley", GATE_A).unwrap();
    assert_eq!(world.active_zone(), "valley");
    assert_eq!(world.player(), GATE_A);

    // Missing gate in a parked zone refuses travel and keeps the gate registered.
    // Simulate a gate that is no longer present at its saved tile by moving the
    // saved coordinate to an empty floor square in the parked cellar zone.
    let mut missing_saved = snap(&world);
    let cellar_entry = missing_saved["features"]["translocators"]["gates"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|gate| gate["zone"] == "cellar")
        .unwrap();
    cellar_entry["position"] = json!({ "x": OTHER_FLOOR.x, "y": OTHER_FLOOR.y });
    let valley_template = World::new(valley_spec.build(data()).unwrap(), START).unwrap();
    let mut missing_cellar = valley_template.clone();
    missing_cellar.enable_wave(Wave::CURRENT).unwrap();
    missing_cellar
        .restore_snapshot(&serde_json::from_value(missing_saved).unwrap(), |zone| {
            if zone == "cellar" {
                World::new(cellar_spec.build(data()).unwrap(), Point { x: 1, y: 0 })
            } else {
                anyhow::bail!("unexpected zone {zone}")
            }
        })
        .unwrap();
    let gates_before = missing_cellar.translocators().to_vec();
    let pos_before = missing_cellar.player();
    assert!(missing_cellar
        .translocate_to("cellar", OTHER_FLOOR)
        .is_err());
    assert_eq!(missing_cellar.active_zone(), "valley");
    assert_eq!(missing_cellar.player(), pos_before);
    assert_eq!(missing_cellar.translocators(), gates_before.as_slice());

    // Blocked destination in a parked zone refuses travel with zero state change.
    let mut blocked_parked = world.clone();
    blocked_parked.translocate_to("cellar", GATE_B).unwrap();
    // Step off cellar gate, spawn a zombie on it, return to valley, then try back.
    blocked_parked.enter_zone_at("valley", None, START).unwrap();
    blocked_parked
        .enter_zone_at("cellar", None, Point { x: 1, y: 0 })
        .unwrap();
    dummy(&mut blocked_parked, GATE_B);
    blocked_parked.enter_zone_at("valley", None, START).unwrap();
    let blocked_gates = blocked_parked.translocators().to_vec();
    assert!(blocked_parked.translocate_to("cellar", GATE_B).is_err());
    assert_eq!(blocked_parked.active_zone(), "valley");
    assert_eq!(blocked_parked.player(), START);
    assert_eq!(blocked_parked.translocators(), blocked_gates.as_slice());

    // Same-zone travel to a monster-blocked gate refuses without state change.
    let mut same_zone_blocked = new_world(Wave::CURRENT, &["....", "..G.", "...."], START);
    same_zone_blocked
        .register_translocator(GATE_A, "Valley Gate")
        .unwrap();
    dummy(&mut same_zone_blocked, GATE_A);
    let mob_gates = same_zone_blocked.translocators().to_vec();
    assert!(same_zone_blocked.translocate_to("valley", GATE_A).is_err());
    assert_eq!(same_zone_blocked.active_zone(), "valley");
    assert_eq!(same_zone_blocked.player(), START);
    assert_eq!(same_zone_blocked.translocators(), mob_gates.as_slice());
}

/// Checks that same-zone translocation refuses while boarded in a vehicle and
/// stops running / refreshes senses on a valid same-zone jump.
#[test]
fn translocator_same_zone_rejects_boarded_vehicle_and_refreshes_arrival() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let vehicles = VehicleCatalog::load(&root).unwrap();
    let spec = gate_map(&["........", "....G...", "........", "........", "........"]);
    let mut world = World::new(spec.build(data()).unwrap(), Point { x: 3, y: 1 }).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(data())).unwrap();
    world.enable_needs().unwrap();
    let time = Calendar::new(15, 8, 30).unwrap();
    world.enable_senses(time).unwrap();
    world.enable_vehicles(&vehicles, time).unwrap();

    let gate = Point { x: 4, y: 1 };
    world.register_translocator(gate, "Bike Gate").unwrap();

    // Board an adjacent bicycle; same-zone translocation must fail with zero state change.
    let bike = world
        .spawn_vehicle("bicycle", Point { x: 2, y: 2 }, Direction::North, 0)
        .unwrap();
    world.vehicle_action(bike, VehicleAction::Board).unwrap();
    assert!(world.boarded_vehicle().is_some());
    let before_pos = world.player();
    let before_gates = world.translocators().to_vec();
    assert!(world.translocate_to("valley", gate).is_err());
    assert_eq!(world.player(), before_pos);
    assert_eq!(world.boarded_vehicle().map(|v| v.id), Some(bike));
    assert_eq!(world.translocators(), before_gates.as_slice());

    // Leave the bicycle, enable running, then jump onto the gate.
    world.vehicle_action(bike, VehicleAction::Exit).unwrap();
    assert_eq!(world.apply(Action::ToggleRun), Outcome::Running);
    assert!(world.is_running());
    world.translocate_to("valley", gate).unwrap();
    assert_eq!(world.player(), gate);
    assert!(!world.is_running());
    assert!(world.known_tiles() > 0);
}
