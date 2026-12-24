//! Integration tests for `w-interior` (`W02:interior`): curtains, door
//! peephole, light switches, player-written signs, and slot machines.

use std::{path::Path, sync::OnceLock};

use crt_core::{Calendar, Catalog, MapSpec, Point, Survivor, Wave, World};
use serde_json::json;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_with_maps(&root).unwrap().0
    })
}

fn world(wave: Wave, rows: &[&str], at: Point) -> World<'static> {
    let d = data();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_floor",
        "terrain": {
            "c": "t_curtains",
            "d": "t_door_c",
            "w": "t_wall",
        }
    }))
    .unwrap();
    let mut w = World::new(spec.build(d).unwrap(), at).unwrap();
    w.enable_wave(wave).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.set_survivor(Survivor::new(d)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_senses(Calendar::new(0, 0, 30).unwrap()).unwrap();
    w
}

/// Why: Tearing down curtains must replace `t_curtains` with
/// `t_window_domestic`, drop BN yields (4 nails, 2 sheets, 1 stick, 1 string),
/// and refresh senses so visibility changes immediately.
#[test]
fn curtains_tear_down_changes_terrain_and_drops_bn_yields() {
    let mut w = world(Wave::CURRENT, &["www", "w.c", "www"], Point { x: 1, y: 1 });
    let window = Point { x: 2, y: 1 };
    assert_eq!(w.map().at(window).unwrap().terrain.id, "t_curtains");

    w.tear_down_curtains(window).unwrap();
    assert_eq!(w.map().at(window).unwrap().terrain.id, "t_window_domestic");
    let count_of = |id: &str| {
        w.instances()
            .filter(|it| w.item_id(it.kind) == id)
            .map(|it| u32::from(it.count))
            .sum::<u32>()
    };
    assert_eq!(count_of("nail"), 4);
    assert_eq!(count_of("sheet"), 2);
    assert_eq!(count_of("stick"), 1);
    assert_eq!(count_of("string_36"), 1);
}

/// Why: Writing sign text must persist across snapshot save/reload, clearing
/// text must omit `features.signs` from snapshots, and earlier waves
/// (`0.209.0`) must keep all `w-interior` rules gated off.
#[test]
fn sign_text_persists_omits_when_empty_and_gates_on_wave() {
    let mut w = world(Wave::CURRENT, &["...", "...", "..."], Point { x: 1, y: 1 });
    let sign_pos = Point { x: 2, y: 1 };
    assert!(w.read_sign(sign_pos).is_none());

    w.write_sign(sign_pos, "Keep out!").unwrap();
    assert_eq!(w.read_sign(sign_pos).as_deref(), Some("Keep out!"));

    let snap = w.snapshot().unwrap();
    let mut reloaded = world(Wave::CURRENT, &["...", "...", "..."], Point { x: 1, y: 1 });
    reloaded
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    assert_eq!(reloaded.read_sign(sign_pos).as_deref(), Some("Keep out!"));

    // Clearing omits `signs` from the snapshot completely.
    reloaded.write_sign(sign_pos, "").unwrap();
    assert!(reloaded.read_sign(sign_pos).is_none());
    let empty_json = serde_json::to_value(reloaded.snapshot().unwrap()).unwrap();
    assert!(empty_json
        .get("features")
        .and_then(|f| f.get("signs"))
        .is_none());

    // Earlier wave (`0.209.0`) rejects interior operations.
    let mut old = world(
        Wave::of_release("0.209.0").unwrap(),
        &["w.c", "www", "www"],
        Point { x: 1, y: 0 },
    );
    assert!(old.tear_down_curtains(Point { x: 2, y: 0 }).is_err());
    assert!(old.write_sign(Point { x: 2, y: 1 }, "hi").is_err());
    assert!(old.play_slot_machine(Point { x: 2, y: 1 }).is_err());

    // Tampered snapshots: pre-wave signs, empty signs, control chars, out-of-bounds.
    let mut pre_snap = serde_json::to_value(old.snapshot().unwrap()).unwrap();
    pre_snap["features"]["signs"] = json!({"entries": {"valley": {"2,1": "hi"}}});
    assert!(old
        .restore_snapshot(
            &serde_json::from_value(pre_snap).unwrap(),
            |_| unreachable!()
        )
        .is_err());

    for bad in [
        json!({"entries": {}}),
        json!({"entries": {"valley": {"2,1": "bad\ntext"}}}),
        json!({"entries": {"valley": {"99,99": "far"}}}),
    ] {
        let mut tampered = serde_json::to_value(reloaded.snapshot().unwrap()).unwrap();
        tampered["features"]["signs"] = bad;
        assert!(reloaded
            .restore_snapshot(&serde_json::from_value(tampered).unwrap(), |_| {
                unreachable!()
            })
            .is_err());
    }
}

/// Why: `toggle_curtains` must only toggle curtain windows (never doors),
/// `PEEPHOLE` must peek through a closed door from indoors without opening
/// it, and `toggle_lights` must flip each `L_OFF`/`L_ON` furniture tile to its
/// own paired id without overwriting switches with lamps.
#[test]
fn toggle_curtains_peephole_and_light_switches() {
    let d = data();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [
            "wwl",
            "s.c",
            "wdw",
        ],
        "fill_ter": "t_floor",
        "terrain": {
            "w": "t_wall",
            "c": "t_curtains",
            "d": "t_door_c",
        },
        "furniture": {
            "s": "f_light_switch",
            "l": "f_olight_off",
        },
    }))
    .unwrap();
    let mut w = World::new(spec.build(d).unwrap(), Point { x: 1, y: 1 }).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.set_survivor(Survivor::new(d)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_senses(Calendar::new(0, 0, 30).unwrap()).unwrap();

    // `toggle_curtains` refuses a closed door and opens/closes curtains.
    assert!(w.toggle_curtains(Point { x: 1, y: 2 }).is_err());
    w.toggle_curtains(Point { x: 2, y: 1 }).unwrap();
    assert_ne!(
        w.map().at(Point { x: 2, y: 1 }).unwrap().terrain.id,
        "t_curtains"
    );
    w.toggle_curtains(Point { x: 2, y: 1 }).unwrap();
    assert_eq!(
        w.map().at(Point { x: 2, y: 1 }).unwrap().terrain.id,
        "t_curtains"
    );

    // `PEEPHOLE` peeks through a closed door without opening it.
    let offers = w.work_offers(
        crt_core::work::Worker::Survivor,
        &crt_core::work::Target::Square(Point { x: 1, y: 2 }),
    );
    assert!(offers.iter().any(|o| o.job.id == "door_peephole"));
    let report = w
        .start_work(
            "door_peephole",
            crt_core::work::Order {
                worker: crt_core::work::Worker::Survivor,
                target: crt_core::work::Target::Square(Point { x: 1, y: 2 }),
                pick: String::new(),
                tool: None,
                answer: crt_core::work::Answer::None,
            },
            u32::MAX,
        )
        .unwrap();
    assert_eq!(report.end, crt_core::work::WorkEnd::Finished);
    assert_eq!(
        w.map().at(Point { x: 1, y: 2 }).unwrap().terrain.id,
        "t_door_c"
    );

    // `toggle_lights` flips `f_light_switch` <-> `f_light_switch_on` and
    // `f_olight_off` <-> `f_olight_on` without mixing furniture types.
    let sw = Point { x: 0, y: 1 };
    let lamp = Point { x: 2, y: 0 };
    assert_eq!(w.toggle_lights(sw).unwrap(), 2);
    assert_eq!(
        w.map().at(sw).unwrap().furniture.unwrap().id,
        "f_light_switch_on"
    );
    assert_eq!(
        w.map().at(lamp).unwrap().furniture.unwrap().id,
        "f_olight_on"
    );
    assert_eq!(w.toggle_lights(sw).unwrap(), 2);
    assert_eq!(
        w.map().at(sw).unwrap().furniture.unwrap().id,
        "f_light_switch"
    );
    assert_eq!(
        w.map().at(lamp).unwrap().furniture.unwrap().id,
        "f_olight_off"
    );
}
