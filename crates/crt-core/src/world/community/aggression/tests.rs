//! Tests for attacking neutral residents (confirmation, anger, faction
//! standing drop), disarming residents, and checkpoint restore validation.

use super::*;
use crate::{Catalog, MapSpec, Point, Survivor, Wave};
use serde_json::json;
use std::sync::OnceLock;

fn checkout() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&root).unwrap()
    })
}

fn world(wave: Option<Wave>) -> World<'static> {
    let data = checkout();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows": ["....", "...."], "fill_ter": "t_floor"})).unwrap();
    let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.enable_community(data.community_catalog().unwrap())
        .unwrap();
    w
}

fn spawn_neutral(w: &mut World<'_>) -> u32 {
    let template = w
        .map()
        .catalog()
        .community_catalog()
        .unwrap()
        .templates()
        .iter()
        .find(|(_, t)| !t.hostile && t.faction != "no_faction" && t.faction != "amf")
        .map(|(id, _)| id.clone())
        .expect("neutral faction template");
    w.spawn_npc(&template, Point { x: 1, y: 0 }).unwrap()
}

/// Earlier rule wave refuses `provoke_npc` and `disarm_resident`.
#[test]
fn earlier_wave_refuses_provoke_and_disarm() {
    let mut w = world(Wave::of_release("0.209.0"));
    let id = spawn_neutral(&mut w);
    assert!(w.provoke_npc(id, true).is_err());
    assert!(w.disarm_resident(id).is_err());
    assert!(!w.npc(id).unwrap().hostile);
}

/// Attacking a neutral resident requires confirmation; once confirmed they
/// turn hostile, record a grudge, lower faction reputation, and pass
/// checkpoint restore validation.
#[test]
fn provoke_neutral_requires_confirm_angers_and_restores() {
    let mut w = world(Some(Wave::CURRENT));
    let id = spawn_neutral(&mut w);
    let faction = w.npc(id).unwrap().faction.clone();
    let before = w.reputation(&faction).unwrap();

    assert_eq!(w.provoke_npc(id, false).unwrap(), Provoke::NeedsConfirm);
    assert!(!w.npc(id).unwrap().hostile);
    assert!(w.npc(id).unwrap().features.grudge.is_none());
    assert_eq!(w.reputation(&faction).unwrap(), before);

    assert_eq!(w.provoke_npc(id, true).unwrap(), Provoke::Angered);
    assert_eq!(w.provoke_npc(id, false).unwrap(), Provoke::AlreadyHostile);
    let npc = w.npc(id).unwrap();
    assert!(npc.hostile);
    assert_eq!(npc.duty, Duty::Guard);
    assert!(npc.features.grudge.is_some());
    let after = w.reputation(&faction).unwrap();
    assert!(after.likes < before.likes);
    assert!(after.respect < before.respect);

    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let saved = serde_json::from_value(saved).unwrap();
    let mut fresh = world(Some(Wave::CURRENT));
    let _ = spawn_neutral(&mut fresh);
    fresh.restore_snapshot(&saved, |_| unreachable!()).unwrap();
    let restored = fresh.npc(id).unwrap();
    assert!(restored.hostile);
    assert!(restored.features.grudge.is_some());
}

/// Disarming a resident with a wielded weapon drops it onto their square,
/// clears `gear.weapon`, and passes checkpoint restore validation.
#[test]
fn disarm_resident_drops_weapon_and_restores() {
    let mut w = world(Some(Wave::CURRENT));
    let id = spawn_neutral(&mut w);
    w.clear_npc_gear(id);
    let pos = w.npc(id).unwrap().position;
    let bat_kind = w.map.catalog().item_kind("bat").unwrap();
    w.place_ground_stack(w.player, bat_kind, 1).unwrap();
    let bat = w.items.last_id;
    w.store_cargo(bat).unwrap();
    let npc = w.npc_mut(id);
    npc.gear
        .get_or_insert_with(crate::world::community::NpcGear::default)
        .weapon = Some(bat);
    npc.features
        .kit
        .get_or_insert_with(crate::world::community::kit::Kit::default)
        .got
        .insert(bat);

    assert_eq!(w.disarm_resident(id).unwrap(), Some(bat));
    assert!(w
        .npc(id)
        .unwrap()
        .gear
        .as_ref()
        .and_then(|g| g.weapon)
        .is_none());
    assert_eq!(w.instance(bat).and_then(|i| i.position), Some(pos));
    assert_eq!(w.disarm_resident(id).unwrap(), None);

    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let saved = serde_json::from_value(saved).unwrap();
    let mut fresh = world(Some(Wave::CURRENT));
    let id = spawn_neutral(&mut fresh);
    fresh.clear_npc_gear(id);
    fresh.restore_snapshot(&saved, |_| unreachable!()).unwrap();
    assert!(fresh
        .npc(id)
        .unwrap()
        .gear
        .as_ref()
        .and_then(|g| g.weapon)
        .is_none());
    assert_eq!(fresh.instance(bat).and_then(|i| i.position), Some(pos));
}
