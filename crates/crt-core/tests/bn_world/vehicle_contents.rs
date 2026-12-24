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
                    "contents": [{"typeid": "plut_cell", "charges": 1234}]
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
                    "contents": [{"typeid": "223", "charges": 137}]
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
