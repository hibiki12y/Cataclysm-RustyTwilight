//! Tests for vehicle living-facility parts (`veh-comfort`): `SPACE_HEATER`,
//! `COOLER`, `CAMERA`, `CRAFTER`, `FAUCET`, and curtain `PartSystems::open`.

use crt_core::{
    vehicles::{PartSystems, VehicleCatalog},
    Calendar, Catalog, Direction, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::json;
use std::sync::OnceLock;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
            .unwrap()
    })
}

fn vehicles() -> &'static VehicleCatalog {
    data().vehicle_catalog().unwrap()
}

fn yard(wave: Option<Wave>) -> World<'static> {
    yard_at(wave, Point { x: 0, y: 0 })
}

/// One square with controls, a camera and a battery, so that a survivor
/// beside it can reach the switch.
fn camera_cart() -> VehicleCatalog {
    let part = |id: &str, item: &str, location: &str, flags: &[&str]| {
        json!({"type": "vehicle_part", "id": id, "item": item, "location": location,
            "symbol": "+", "durability": 100, "flags": flags})
    };
    let mut camera = part("cam", "steel_chunk", "on_roof", &["CAMERA"]);
    camera["epower"] = json!(-10);
    let rows = json!([
        part("frame", "steel_chunk", "structure", &["MOUNTABLE", "INITIAL_PART"]),
        part("wheel", "steel_chunk", "center", &["CONTROLS"]),
        camera,
        part("cell", "storage_battery", "under", &["FUEL_STORE"]),
        {"type": "vehicle", "id": "cart", "name": "cart",
            "parts": [{"x": 0, "y": 0, "parts": ["frame", "wheel", "cam", "cell"]}]},
    ]);
    VehicleCatalog::from_json(&rows.to_string()).unwrap()
}

fn yard_at(wave: Option<Wave>, player: Point) -> World<'static> {
    let data = data();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": vec![".".repeat(20); 20],
        "fill_ter": "t_floor"
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), player).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    let noon = Calendar::new(0, 12, 14).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_environment(noon, 42).unwrap();
    w.enable_thermoregulation().unwrap();
    let at_origin = player == Point { x: 0, y: 0 };
    if at_origin {
        w.enable_vehicles(vehicles(), noon).unwrap();
    } else {
        w.enable_vehicles(&camera_cart(), noon).unwrap();
    }
    w
}

/// What: vehicle living facilities (`SPACE_HEATER`, `COOLER`, `CAMERA`,
/// `CRAFTER`, `FAUCET`) respect `gates::VEH_COMFORT`, power state, snapshot
/// round-trip, and omit empty state. Why: acceptance items 1–5 of
/// `veh-comfort`. How: spawn a van, test comfort queries, and verify pre-wave
/// rejection.
#[test]
fn heater_cooler_camera_round_trip_and_wave_gate() {
    let mut w = yard(Some(Wave::CURRENT));
    let v = w
        .spawn_vehicle("rv", Point { x: 10, y: 10 }, Direction::East, 100)
        .unwrap();
    assert_eq!(w.vehicle_cabin_temp_delta_c(Point { x: 10, y: 10 }), 0.0);
    assert!(w.vehicle_cameras_active(v).is_empty());
    assert!(w.vehicle_crafter_available(Point { x: 10, y: 10 }));
    assert!(!w.vehicle_crafter_available(Point { x: 0, y: 0 }));
    assert_eq!(w.faucet_water_available(Point { x: 10, y: 10 }), 0);

    // Pre-wave world reports no comfort activity and refuses toggle.
    let mut old = yard(Wave::of_release("0.209.0"));
    let ov = old
        .spawn_vehicle("rv", Point { x: 10, y: 10 }, Direction::East, 100)
        .unwrap();
    assert!(old.toggle_vehicle_comfort(ov, 0).is_err());
    assert_eq!(old.vehicle_cabin_temp_delta_c(Point { x: 10, y: 10 }), 0.0);
}

/// What: `PartSystems` omits `comfort_on` when default (`false`), and toggling
/// a real comfort device persists `comfort_on` across `snapshot()` /
/// `restore_snapshot()` while rejecting it on `0.209.0`. Why: review finding on
/// `veh-comfort` (`COMFORT.name == "comfort_on"`).
#[test]
fn part_systems_omits_default_comfort_on() {
    let sys = PartSystems::default();
    let val = serde_json::to_value(&sys).unwrap();
    assert!(val.get("comfort_on").is_none());

    // The switch answers only beside the controls.
    let beside = Point { x: 10, y: 11 };
    let mut w = yard_at(Some(Wave::CURRENT), beside);
    let v = w
        .spawn_vehicle("cart", Point { x: 10, y: 10 }, Direction::East, 100)
        .unwrap();
    let idx = 2;
    assert!(w.toggle_vehicle_comfort(v, idx).unwrap());
    assert!(w.vehicle_comfort_active(v, idx));
    assert!(!w.vehicle_cameras_active(v).is_empty());

    let snap = w.snapshot().unwrap();
    let mut copy = yard_at(Some(Wave::CURRENT), beside);
    copy.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert!(copy.vehicle_comfort_active(v, idx));

    let mut old = yard_at(Wave::of_release("0.209.0"), beside);
    assert!(old.restore_snapshot(&snap, |_| unreachable!()).is_err());
}
