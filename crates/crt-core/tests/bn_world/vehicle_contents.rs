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
        part_id: Default::default(),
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

/// Checks: all four BN ballistic turret mounts (`m249`, `mounted_m240`,
/// `mounted_browning`, `mounted_mk19`) report their loaded ammunition from
/// `parts[].contents` (rounds, capacity, ammo kind, range, ready state),
/// survive `snapshot()`/`restore_snapshot()`, and migrate rounds out of
/// `part.contents` cleanly on unload with zero duplication.
/// Why: `play-crt-2` `BUG-04` (imported Gun Cart turrets showed `0/200`).
/// How: build a BN save mirroring the `CRT Gun Cart` capture fixture with all
/// four turrets and their belt contents, enable ranged/turret rules, check
/// `turret(at)` before and after restore, and unload each turret once.
#[test]
fn imported_bn_ballistic_turrets_report_and_unload_loaded_rounds() {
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
    let cart = json!({
        "type": "bicycle",
        "name": "CRT Gun Cart",
        "posx": 7,
        "posy": 5,
        "faceDir": 0,
        "parts": [
            {"id": "frame_vertical", "base": {"typeid": "frame"}, "mount_dx": 0, "mount_dy": 0},
            {"id": "frame_vertical", "base": {"typeid": "frame"}, "mount_dx": 1, "mount_dy": 0},
            {"id": "m249", "base": {"typeid": "m249", "contents": [
                {"typeid": "bipod", "item_tags": ["IRREMOVABLE"]},
                {"typeid": "belt223", "contents": [{"typeid": "556", "charges": 137}]}
            ]}, "mount_dx": 1, "mount_dy": 0},
            {"id": "frame_vertical", "base": {"typeid": "frame"}, "mount_dx": 2, "mount_dy": 0},
            {"id": "mounted_m240", "base": {"typeid": "m240", "contents": [
                {"typeid": "bipod", "item_tags": ["IRREMOVABLE"]},
                {"typeid": "belt308", "contents": [{"typeid": "762_51", "charges": 61}]}
            ]}, "mount_dx": 2, "mount_dy": 0},
            {"id": "frame_vertical", "base": {"typeid": "frame"}, "mount_dx": 3, "mount_dy": 0},
            {"id": "mounted_browning", "base": {"typeid": "m2browning", "contents": [
                {"typeid": "belt50", "contents": [{"typeid": "50bmg", "charges": 23}]}
            ]}, "mount_dx": 3, "mount_dy": 0},
            {"id": "frame_vertical", "base": {"typeid": "frame"}, "mount_dx": 4, "mount_dy": 0},
            {"id": "mounted_mk19", "base": {"typeid": "mark19", "contents": [
                {"typeid": "belt40mm", "contents": [{"typeid": "40x53mm_m430a1", "charges": 7}]}
            ]}, "mount_dx": 4, "mount_dy": 0}
        ]
    });
    f.map(&json!([{
        "version": 30,
        "coordinates": [-1, -1, 0],
        "terrain": [["t_floor", 144]],
        "vehicles": [cart]
    }]));
    let save = f.load().unwrap();
    let boot = |save: &BnSave| {
        let mut w = save.build_nearby(data()).unwrap();
        w.import_bn_save(save).unwrap();
        w.enable_vehicles(data().vehicle_catalog().unwrap(), save.calendar())
            .unwrap();
        save.populate_nearby(&mut w).unwrap();
        w
    };
    let mut w = boot(&save);
    let expected = [
        ("m249", "belt223", "556", 137_u64, 200_u16),
        ("mounted_m240", "belt308", "762_51", 61, 200),
        ("mounted_browning", "belt50", "50bmg", 23, 100),
        ("mounted_mk19", "belt40mm", "40x53mm_m430a1", 7, 50),
    ];
    let turrets = w.vehicle_turrets(1);
    assert_eq!(turrets.len(), expected.len());
    let snap = w.snapshot().unwrap();
    let mut restored = boot(&save);
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    for (&at, &(part_id, belt_id, ammo_id, rounds, cap)) in turrets.iter().zip(&expected) {
        let view = restored.turret(at).unwrap();
        assert_eq!(restored.vehicle(1).unwrap().parts[at.part].part, part_id);
        assert_eq!(view.ammo, data().item_kind(ammo_id), "{part_id}");
        assert_eq!((view.rounds, view.capacity), (rounds, cap), "{part_id}");
        assert!(view.range > 0, "{part_id}");
        assert_eq!(view.ready, None, "{part_id}");

        // Walk beside the turret on clear floor north of the cart and unload
        // once so rounds and belts migrate out of `part.contents` with zero duplication.
        let stand = Point {
            x: view.square.x,
            y: view.square.y - 1,
        };
        while w.player().y > stand.y {
            w.apply(crt_core::Action::Step(crt_core::Direction::North));
        }
        while w.player().y < stand.y {
            w.apply(crt_core::Action::Step(crt_core::Direction::South));
        }
        while w.player().x < stand.x {
            w.apply(crt_core::Action::Step(crt_core::Direction::East));
        }
        while w.player().x > stand.x {
            w.apply(crt_core::Action::Step(crt_core::Direction::West));
        }
        w.unload_turret(at).unwrap();
        assert_eq!(w.turret(at).unwrap().rounds, 0, "{part_id}");
        assert!(
            w.vehicle(1).unwrap().parts[at.part]
                .contents
                .iter()
                .all(|c| c.id != ammo_id && c.id != belt_id),
            "{part_id}: {:?}",
            w.vehicle(1).unwrap().parts[at.part].contents
        );
    }
    let after = w.snapshot().unwrap();
    let mut reloaded = boot(&save);
    reloaded
        .restore_snapshot(&after, |_| unreachable!())
        .unwrap();
    for &at in &turrets {
        assert_eq!(reloaded.turret(at).unwrap().rounds, 0);
    }
}

/// Checks: a BN save containing a `fuel_bunker` holding `coal_lump` imports the
/// coal directly into `part.fuel`/`part.charges` with zero unsupported-content
/// warning under `Wave::CURRENT` and round-trips through snapshot save/load,
/// while pre-flight `0.219.0` preserves the legacy `part.contents` fallback.
/// Why: steam engines and airships in BN saves store solid fuel inside a
/// `MAGAZINE` `fuel_bunker` base item. How: build a minimal steam vehicle save
/// with 1,500 `coal_lump` in `fuel_bunker`, import at `Wave::CURRENT` and at
/// `0.219.0`, and compare fuel charges, warnings, and snapshot reload.
#[test]
fn solid_fuel_bunker_imports_as_fuel_under_flight_wave() {
    let steam_cart = json!({
        "type": "bicycle",
        "name": "Steam Cart",
        "posx": 7,
        "posy": 5,
        "faceDir": 0,
        "parts": [
            {
                "id": "frame_wood_cross",
                "base": {"typeid": "frame_wood"},
                "mount_dx": 0,
                "mount_dy": 0
            },
            {
                "id": "engine_steam_small",
                "base": {"typeid": "steam_triple_small"},
                "mount_dx": 0,
                "mount_dy": 0
            },
            {
                "id": "fuel_bunker",
                "base": {
                    "typeid": "fuel_bunker",
                    "contents": [{"typeid": "coal_lump", "charges": 1500}]
                },
                "mount_dx": 0,
                "mount_dy": 0
            }
        ]
    });
    let f = Files::new();
    f.write(
        "test.sav",
        json!({
            "turn": 43200,
            "player": {
                "id": 1, "name": "Stoker", "abs_pos": [-7, -7, 0],
                "str_max": 8, "dex_max": 8, "int_max": 8, "per_max": 8,
                "stamina": 8000, "active_missions": []
            }
        }),
    );
    f.map(&json!([{
        "version": 30,
        "coordinates": [-1, -1, 0],
        "terrain": [["t_floor", 144]],
        "vehicles": [steam_cart]
    }]));

    let save = f.load().unwrap();
    assert!(
        !save
            .warnings()
            .iter()
            .any(|w| w.contains("Unsupported internal")),
        "unexpected warning: {:?}",
        save.warnings()
    );
    let w = start(&save);
    let v = w.vehicles().next().expect("steam cart");
    let bunker = v.parts.iter().find(|p| p.part == "fuel_bunker").unwrap();
    assert_eq!(bunker.fuel.as_deref(), Some("coal_lump"));
    assert_eq!(bunker.charges, 1500);
    assert!(bunker.contents.is_empty());
    assert_eq!(
        w.vehicle_gauge(v.id),
        Some(("coal_lump".to_owned(), 1500, 2000))
    );
    let snap = w.snapshot().unwrap();
    let mut restored = start(&save);
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    let rv = restored.vehicles().next().expect("restored steam cart");
    assert_eq!(rv.fuel("coal_lump"), 1500);

    // On 0.219.0 (before V_FLIGHT), a snapshot with coal in fuel_bunker is
    // rejected while a legacy `contents` save still loads cleanly.
    let mut raw = serde_json::to_value(&save).unwrap();
    rewind(&mut raw, "0.219.0");
    fn bunker_to_legacy(v: &mut Value) {
        match v {
            Value::Object(map) => {
                if map.get("part").and_then(Value::as_str) == Some("fuel_bunker") {
                    map.insert("fuel".into(), Value::Null);
                    map.insert("charges".into(), json!(0));
                    map.insert(
                        "contents".into(),
                        json!([{"id": "coal_lump", "charges": 1500}]),
                    );
                }
                for child in map.values_mut() {
                    bunker_to_legacy(child);
                }
            }
            Value::Array(items) => {
                for item in items {
                    bunker_to_legacy(item);
                }
            }
            _ => {}
        }
    }
    bunker_to_legacy(&mut raw);
    let old_save: BnSave = serde_json::from_value(raw).unwrap();
    let old_w = start(&old_save);
    let old_v = old_w.vehicles().next().expect("old steam cart");
    let old_bunker = old_v
        .parts
        .iter()
        .find(|p| p.part == "fuel_bunker")
        .unwrap();
    assert_eq!(old_bunker.fuel, None);
    assert_eq!(old_bunker.charges, 0);
    assert_eq!(
        old_bunker.contents,
        [PartContent {
            id: "coal_lump".into(),
            charges: 1500
        }]
    );
    let mut bad_snap = serde_json::to_value(&old_w.snapshot().unwrap()).unwrap();
    fn inject_bunker_fuel(v: &mut Value) {
        match v {
            Value::Object(map) => {
                if map.get("part").and_then(Value::as_str) == Some("fuel_bunker") {
                    map.insert("fuel".into(), json!("coal_lump"));
                    map.insert("charges".into(), json!(100));
                }
                for child in map.values_mut() {
                    inject_bunker_fuel(child);
                }
            }
            Value::Array(items) => {
                for item in items {
                    inject_bunker_fuel(item);
                }
            }
            _ => {}
        }
    }
    inject_bunker_fuel(&mut bad_snap);
    let bad_snap: crt_core::WorldSnapshot = serde_json::from_value(bad_snap).unwrap();
    let mut check_old = start(&old_save);
    assert!(check_old
        .restore_snapshot(&bad_snap, |_| unreachable!())
        .is_err());
}
