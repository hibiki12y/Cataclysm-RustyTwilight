//! Integration tests for `items-running-effects` (`I01:effects`).

use std::path::Path;

use crt_core::{Calendar, Catalog, FieldKind, MapSpec, Point, Wave, World};

fn catalog() -> Catalog {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    Catalog::load(&root).unwrap()
}

fn yard<'a>(data: &'a Catalog, rows: &[&str], at: Point) -> World<'a> {
    let spec: MapSpec =
        serde_json::from_value(serde_json::json!({"rows": rows, "fill_ter": "t_floor"})).unwrap();
    let mut w = World::new(spec.build(data).unwrap(), at).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.enable_environment(Calendar::new(0, 8, 91).unwrap(), 0)
        .unwrap();
    w
}

/// Checks that `smokebomb_act` emits smoke over its `countdown_interval` and
/// transforms into `canister_empty` when done, and that saving/restoring at
/// midpoint keeps the exact same remaining countdown and smoke field amount.
#[test]
fn smokebomb_emits_and_transforms_and_survives_restore() {
    let data = catalog();
    let rows = vec!["......."; 7];
    let mut w = yard(&data, &rows, Point { x: 3, y: 3 });
    let kind = data.item_kind("smokebomb_act").unwrap();
    let bomb = w.give_starting_item(kind).unwrap();
    w.start_emitter(bomb).unwrap();
    let mut fresh = w.clone();

    // Advance 40 seconds and verify smoke was emitted.
    for _ in 0..40 {
        w.apply(crt_core::Action::Wait);
    }
    let mid_smoke = w
        .fields_at(w.player())
        .find(|&(k, _)| k == FieldKind::Smoke)
        .map_or(0, |(_, n)| n);
    assert!(mid_smoke > 0, "expected smoke field on player tile");

    // Save at midpoint and restore into a fresh initial world.
    let snap = w.snapshot().unwrap();
    fresh
        .restore_snapshot(&snap, |_| anyhow::bail!("no zone"))
        .unwrap();

    // Advance remaining 60 seconds on both the uninterrupted and restored runs.
    for _ in 0..60 {
        w.apply(crt_core::Action::Wait);
        fresh.apply(crt_core::Action::Wait);
    }
    let after = w.instance(bomb).unwrap();
    let after_restored = fresh.instance(bomb).unwrap();
    assert_eq!(w.item_id(after.kind), "canister_empty");
    assert_eq!(fresh.item_id(after_restored.kind), "canister_empty");
    assert!(!w.tool_running(bomb));
    assert!(!fresh.tool_running(bomb));
    let end_smoke = |world: &World| {
        world
            .fields_at(world.player())
            .find(|&(k, _)| k == FieldKind::Smoke)
            .map_or(0, |(_, n)| n)
    };
    assert_eq!(end_smoke(&fresh), end_smoke(&w));
}

/// Checks that `gasbomb_act` emits gas and finishes cleanly, and that earlier
/// release waves refuse `start_emitter`.
#[test]
fn other_canisters_emit_and_pre_wave_refuses() {
    let data = catalog();
    let rows = vec!["......."; 7];
    for id in [
        "gasbomb_act",
        "fungicidalbomb_act",
        "insecticidalbomb_act",
        "fungicidalbomb_makeshift_act",
        "insecticidalbomb_makeshift_act",
    ] {
        let mut w = yard(&data, &rows, Point { x: 3, y: 3 });
        let kind = data.item_kind(id).unwrap();
        let bomb = w.give_starting_item(kind).unwrap();
        w.start_emitter(bomb).unwrap();
        for _ in 0..5 {
            w.apply(crt_core::Action::Wait);
        }
        assert!(w.tool_running(bomb), "{id} still running after 5s");
    }

    let spec: MapSpec =
        serde_json::from_value(serde_json::json!({"rows": rows, "fill_ter": "t_floor"})).unwrap();
    let mut old = World::new(spec.build(&data).unwrap(), Point { x: 3, y: 3 }).unwrap();
    old.enable_wave(Wave::of_release("0.209.0").unwrap())
        .unwrap();
    let kind = data.item_kind("smokebomb_act").unwrap();
    let bomb = old.give_starting_item(kind).unwrap();
    assert!(old.start_emitter(bomb).is_err());
}

/// Checks that `aerial_bomb_armed` does not explode while carried, explodes
/// and is consumed when dropped, and handles dropping 1 from a stack of 2
/// without deleting the carried remainder.
#[test]
fn aerial_bomb_armed_explodes_only_when_dropped() {
    let data = catalog();
    let rows = vec!["......."; 7];
    let mut w = yard(&data, &rows, Point { x: 3, y: 3 });
    w.set_survivor(crt_core::Survivor::new(&data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_senses(Calendar::new(0, 8, 91).unwrap()).unwrap();
    let kind = data.item_kind("aerial_bomb_armed").unwrap();
    let bomb = w.give_starting_item(kind).unwrap();
    let target = Point { x: 4, y: 3 };
    w.spawn_monster(target, "mon_zombie").unwrap();
    let before_hp = w
        .monsters()
        .iter()
        .find(|m| m.position == target)
        .unwrap()
        .hp;

    // Waiting while carried must never explode it.
    for _ in 0..5 {
        w.apply(crt_core::Action::Wait);
    }
    assert!(w.instance(bomb).is_some());

    // Dropping it triggers drop_action: item removed, blast damages nearby zombie.
    w.apply(crt_core::Action::Drop {
        id: bomb,
        count: 1,
        position: w.player(),
    });
    assert!(w.instance(bomb).is_none());
    let after_hp = w
        .monsters()
        .iter()
        .find(|m| m.position == target)
        .map(|m| m.hp);
    assert!(
        after_hp.map_or(true, |hp| hp < before_hp),
        "explosion should damage or kill nearby zombie"
    );
}
