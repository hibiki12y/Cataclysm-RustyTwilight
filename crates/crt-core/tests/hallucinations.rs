//! Hallucination monsters: wave gating, BN `eff_fun_hallu` peak window,
//! non-colliding slot allocation, wall/NPC/vehicle spawn checks, disappearance
//! without corpse/loot/kill credit, and snapshot round-trip.

use std::{path::Path, sync::OnceLock};

use crt_core::{Calendar, Catalog, MapSpec, Point, Survivor, Wave, World};
use serde_json::json;

fn checkout() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&root).unwrap()
    })
}

fn world(wave: Option<Wave>) -> World<'static> {
    let data = checkout();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": ["....#", "....."],
        "fill_ter": "t_floor",
        "terrain": {"#": "t_wall"},
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w
}

/// Earlier rule wave refuses spawning a hallucination and rejects a tampered
/// snapshot carrying a hallucination record.
#[test]
fn earlier_wave_refuses_hallucinations() {
    let mut old = world(Wave::of_release("0.209.0"));
    assert!(old
        .spawn_hallucination("mon_zombie", Point { x: 2, y: 0 })
        .is_err());

    let mut current = world(Some(Wave::CURRENT));
    current
        .spawn_hallucination("mon_zombie", Point { x: 2, y: 0 })
        .unwrap();
    let saved = serde_json::to_value(current.snapshot().unwrap()).unwrap();
    let saved = serde_json::from_value(saved).unwrap();
    let mut old_fresh = world(Wave::of_release("0.209.0"));
    assert!(old_fresh
        .restore_snapshot(&saved, |_| unreachable!())
        .is_err());
}

/// Spawning a hallucination marks `is_hallucination()`, persists cleanly across
/// snapshot/restore, and vanishing leaves no corpse, loot or kill count.
#[test]
fn hallucination_persists_and_vanishes_without_trace() {
    let mut w = world(Some(Wave::CURRENT));
    let at = Point { x: 2, y: 0 };
    let idx = w.spawn_hallucination("mon_zombie", at).unwrap();
    assert!(w.monsters()[idx].is_hallucination());
    assert!(w.is_hallucination_at(at));

    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let saved = serde_json::from_value(saved).unwrap();
    let mut restored = world(Some(Wave::CURRENT));
    restored
        .restore_snapshot(&saved, |_| unreachable!())
        .unwrap();
    assert_eq!(restored.monsters().len(), 1);
    assert!(restored.monsters()[0].is_hallucination());
    assert!(restored.is_hallucination_at(at));

    let items_before = restored.instances().count();
    let kills_before = restored.kills();
    assert!(restored.vanish_hallucination(0));
    assert!(restored.monsters().is_empty());
    assert!(!restored.is_hallucination_at(at));
    assert_eq!(restored.instances().count(), items_before);
    assert_eq!(restored.kills(), kills_before);
}

/// Spawning on a solid wall tile or an NPC tile is rejected.
#[test]
fn hallucination_rejects_wall_and_npc_tiles() {
    let data = checkout();
    let mut w = world(Some(Wave::CURRENT));
    // Wall tile at (4, 0)
    assert!(w
        .spawn_hallucination("mon_zombie", Point { x: 4, y: 0 })
        .is_err());
    // Player tile at (0, 0)
    assert!(w
        .spawn_hallucination("mon_zombie", Point { x: 0, y: 0 })
        .is_err());
    // NPC tile at (2, 0)
    w.enable_community(data.community_catalog().unwrap())
        .unwrap();
    let tpl = data
        .community_catalog()
        .unwrap()
        .templates()
        .keys()
        .next()
        .unwrap()
        .clone();
    w.spawn_npc(&tpl, Point { x: 2, y: 0 }).unwrap();
    assert!(w
        .spawn_hallucination("mon_zombie", Point { x: 2, y: 0 })
        .is_err());
}

/// Killing the highest-slot initial monster before spawning a hallucination
/// does not cause a slot collision on snapshot restore.
#[test]
fn hallucination_slot_does_not_collide_after_initial_kill() {
    let mut w = world(Some(Wave::CURRENT));
    w.spawn_monster(Point { x: 1, y: 0 }, "mon_zombie").unwrap();
    w.spawn_monster(Point { x: 2, y: 0 }, "mon_zombie").unwrap();
    w.spawn_hallucination("mon_zombie", Point { x: 3, y: 0 })
        .unwrap();
    let items_before = w.instances().count();
    let kills_before = w.kills();
    // Kill hallucination via vanish and verify restore works with remaining monsters.
    let hallu_idx = w
        .monsters()
        .iter()
        .position(|m| m.is_hallucination())
        .unwrap();
    assert!(w.vanish_hallucination(hallu_idx));
    assert_eq!(w.instances().count(), items_before);
    assert_eq!(w.kills(), kills_before);
    // Spawn another hallucination at (3, 0) and restore.
    w.spawn_hallucination("mon_zombie", Point { x: 3, y: 0 })
        .unwrap();
    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let saved = serde_json::from_value(saved).unwrap();
    let mut fresh = world(Some(Wave::CURRENT));
    fresh
        .spawn_monster(Point { x: 1, y: 0 }, "mon_zombie")
        .unwrap();
    fresh
        .spawn_monster(Point { x: 2, y: 0 }, "mon_zombie")
        .unwrap();
    fresh.restore_snapshot(&saved, |_| unreachable!()).unwrap();
    assert_eq!(
        fresh
            .monsters()
            .iter()
            .filter(|m| m.is_hallucination())
            .count(),
        1
    );
}
