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
}
