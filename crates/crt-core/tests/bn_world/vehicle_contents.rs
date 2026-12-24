//! Checks for `b-vehicle-contents`: reactor fuel, turret ammo, unsupported
//! internal contents, wave gating, and single-shot draining on part removal.
use super::*;
use crt_core::vehicles::{PartContent, VehiclePart};

fn gun_cart() -> Value {
    json!({
        "type": "bicycle",
        "name": "CRT Gun Cart",
        "posx": 7,
        "posy": 5,
        "faceDir": 0,
        "parts": [
            {
                "id": "frame_vertical",
                "base": {
                    "typeid": "frame",
                    "contents": [{"typeid": "rock", "charges": 3}]
                },
                "mount_dx": 0,
                "mount_dy": 0
            },
            {
                "id": "frame_vertical",
                "base": {"typeid": "frame"},
                "mount_dx": 0,
                "mount_dy": -1
            },
            {
                "id": "minireactor",
                "base": {
                    "typeid": "minireactor",
                    "charges": 1234,
                    "curammo": "plut_cell"
                },
                "mount_dx": 0,
                "mount_dy": -1
            },
            {
                "id": "frame_vertical",
                "base": {"typeid": "frame"},
                "mount_dx": 1,
                "mount_dy": 0
            },
            {
                "id": "m249",
                "base": {
                    "typeid": "m249",
                    "contents": [
                        {"typeid": "bipod", "item_tags": ["IRREMOVABLE"]},
                        {"typeid": "belt223", "contents": [{"typeid": "223", "charges": 137}]}
                    ]
                },
                "mount_dx": 1,
                "mount_dy": 0
            }
        ]
    })
}

fn save_with_cart() -> Files {
    let f = Files::new();
    f.write(
        "test.sav",
        json!({
            "turn": 43200,
            "player": {
                "id": 1, "name": "Gunner", "abs_pos": [-7, -7, 0],
                "str_max": 8, "dex_max": 8, "int_max": 8, "per_max": 8,
                "stamina": 8000, "active_missions": []
            }
        }),
    );
    f.map(&json!([{
        "version": 30,
        "coordinates": [-1, -1, 0],
        "terrain": [["t_floor", 144]],
        "vehicles": [gun_cart()]
    }]));
    f
}

/// Checks: a `VehiclePart` omits `contents` when empty and drains items once.
/// Why: released saves must stay unchanged when empty, and removing a part must
/// yield its preserved contents exactly once.
/// How: construct a `VehiclePart` with one `PartContent`, call
/// `drain_contents()` twice, and assert the second drain is empty and the
/// serialized JSON omits `contents`.
#[test]
fn draining_part_contents_returns_items_once_and_omits_when_empty() {
    let mut part = VehiclePart {
        part: "m249".into(),
        offset: [0, 0],
        hp: 100,
        fuel: None,
        charges: 0,
        liquid: None,
        contents: vec![PartContent {
            id: "223".into(),
            charges: 137,
        }],
        systems: Default::default(),
    };
    let first = part.drain_contents();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].id, "223");
    assert_eq!(first[0].charges, 137);
    assert!(part.drain_contents().is_empty());
    let saved = serde_json::to_value(&part).unwrap();
    assert!(saved.get("contents").is_none(), "saved={saved}");
}

/// Checks: a real BN save containing a reactor (`minireactor`), a turret
/// (`m249`), and an unsupported part (`frame_vertical`) preserves all three
/// under `Wave::CURRENT` and warns only on the unsupported non-turret part.
/// Why: `gates::B_VEHICLE_CONTENTS` must keep reactor fuel in `fuel`/`charges`,
/// turret ammo in `contents`, and unsupported contents with a warning.
/// How: import the minimal `CRT Gun Cart` save and inspect the materialized
/// vehicle parts and import warnings.
#[test]
fn reactor_fuel_turret_ammo_and_unsupported_contents_import_under_gate() {
    let files = save_with_cart();
    let save = files.load().unwrap();
    assert!(
        save.warnings()
            .iter()
            .any(|w| w.contains("Unsupported internal")),
        "warnings={:?}",
        save.warnings()
    );
    let w = start(&save);
    let cart = w.vehicles().next().expect("imported CRT Gun Cart");
    let frame = cart
        .parts
        .iter()
        .find(|p| p.part == "frame_vertical")
        .unwrap();
    assert_eq!(
        frame.contents,
        [PartContent {
            id: "rock".into(),
            charges: 3
        }]
    );
    let reactor = cart.parts.iter().find(|p| p.part == "minireactor").unwrap();
    assert_eq!(reactor.fuel.as_deref(), Some("plut_cell"));
    assert_eq!(reactor.charges, 1234);
    assert!(reactor.contents.is_empty());
    let turret = cart.parts.iter().find(|p| p.part == "m249").unwrap();
    assert_eq!(
        turret.contents,
        [PartContent {
            id: "223".into(),
            charges: 137
        }]
    );
}

/// Checks: a `0.209.0` rewound save without `contents` loads cleanly and
/// leaves every `VehiclePart::contents` empty.
/// Why: released saves must continue to deserialize and materialize unchanged
/// when `gates::B_VEHICLE_CONTENTS` is off.
/// How: rewind a freshly imported `CRT Gun Cart` save to `0.209.0`, strip
/// `contents`, deserialize, and assert all `part.contents` are empty.
#[test]
fn pre_wave_save_omits_non_fuel_part_contents() {
    let files = save_with_cart();
    let save = files.load().unwrap();
    let mut raw = serde_json::to_value(&save).unwrap();
    rewind(&mut raw, "0.209.0");
    fn strip_part_contents(v: &mut Value) {
        match v {
            Value::Object(map) => {
                if map.contains_key("part") {
                    map.remove("contents");
                    if map.get("part").and_then(Value::as_str) == Some("minireactor") {
                        map.insert("fuel".into(), Value::Null);
                        map.insert("charges".into(), json!(0));
                    }
                }
                for child in map.values_mut() {
                    strip_part_contents(child);
                }
            }
            Value::Array(items) => {
                for item in items {
                    strip_part_contents(item);
                }
            }
            _ => {}
        }
    }
    strip_part_contents(&mut raw);
    let rewound: BnSave = serde_json::from_value(raw).unwrap();
    let w = start(&rewound);
    let cart = w.vehicles().next().expect("imported CRT Gun Cart");
    assert!(cart.parts.iter().all(|p| p.contents.is_empty()));
}

/// Checks: `part.contents` and reactor `fuel`/`charges` round-trip through
/// `snapshot()` / `restore_snapshot()`, while tampered `0.209.0` snapshots with
/// non-empty `contents` and `Wave::CURRENT` snapshots with `charges == 0` are
/// both rejected.
/// Why: save validation must preserve valid contents and reject invalid or
/// pre-wave `part.contents`.
/// How: snapshot the imported `CRT Gun Cart`, restore it cleanly, then mutate
/// the snapshot JSON to test both rejection cases.
#[test]
fn snapshot_round_trips_and_rejects_tampered_or_pre_wave_contents() {
    let files = save_with_cart();
    let save = files.load().unwrap();
    let w = start(&save);
    let snap = w.snapshot().unwrap();

    // Valid round-trip preserves reactor fuel and turret ammo.
    let mut restored = start(&save);
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    let cart = restored.vehicles().next().expect("restored CRT Gun Cart");
    let reactor = cart.parts.iter().find(|p| p.part == "minireactor").unwrap();
    assert_eq!(reactor.fuel.as_deref(), Some("plut_cell"));
    assert_eq!(reactor.charges, 1234);
    let turret = cart.parts.iter().find(|p| p.part == "m249").unwrap();
    assert_eq!(
        turret.contents,
        [PartContent {
            id: "223".into(),
            charges: 137
        }]
    );

    // Tampered charges == 0 must be rejected on Wave::CURRENT.
    let mut bad_charges = serde_json::to_value(&snap).unwrap();
    fn tamper_m249_zero(v: &mut Value) -> bool {
        match v {
            Value::Object(map) => {
                if map.get("part").and_then(Value::as_str) == Some("m249") {
                    map.insert("contents".into(), json!([{"id":"223","charges":0}]));
                    return true;
                }
                let mut hit = false;
                for child in map.values_mut() {
                    hit |= tamper_m249_zero(child);
                }
                hit
            }
            Value::Array(items) => items.iter_mut().any(tamper_m249_zero),
            _ => false,
        }
    }
    assert!(tamper_m249_zero(&mut bad_charges));
    let bad_snap: crt_core::WorldSnapshot = serde_json::from_value(bad_charges).unwrap();
    let mut target = start(&save);
    assert!(target
        .restore_snapshot(&bad_snap, |_| unreachable!())
        .is_err());

    // Pre-wave (0.209.0) snapshot containing non-empty contents must be rejected.
    let mut pre_wave_json = serde_json::to_value(&snap).unwrap();
    rewind(&mut pre_wave_json, "0.209.0");
    let pre_snap: crt_core::WorldSnapshot = serde_json::from_value(pre_wave_json).unwrap();
    let mut target2 = start(&save);
    assert!(target2
        .restore_snapshot(&pre_snap, |_| unreachable!())
        .is_err());
}
