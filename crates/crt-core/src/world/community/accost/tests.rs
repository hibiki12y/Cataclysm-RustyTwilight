//! Attacking and disarming a neutral resident: anger, faction standing, the
//! weapon on the ground and the restore of a save.

use super::*;
use crate::community::Duty;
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
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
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

/// Earlier rule waves refuse both, and nothing changes. How: a 0.209.0 world.
#[test]
fn earlier_wave_refuses_attack_and_disarm() {
    let mut w = world(Wave::of_release("0.209.0"));
    let id = spawn_neutral(&mut w);
    assert!(!w.can_accost(id));
    assert!(w.attack_resident(id).is_err());
    assert!(w.disarm_resident(id).is_err());
    assert!(!w.npc(id).unwrap().hostile);
}

/// An attack lands through the melee path, turns the resident hostile with a
/// grudge and costs standing with its faction. The save restores it. Why: BN
/// `npc::on_attacked`.
#[test]
fn an_attack_angers_the_resident_and_the_save_keeps_it() {
    let mut w = world(Some(Wave::CURRENT));
    let id = spawn_neutral(&mut w);
    let faction = w.npc(id).unwrap().faction.clone();
    let before = w.reputation(&faction).unwrap();
    let time = w.elapsed_moves();

    let outcome = w.attack_resident(id).unwrap();
    assert!(matches!(
        outcome,
        Outcome::Hit | Outcome::Missed | Outcome::Killed
    ));
    assert!(w.elapsed_moves() > time);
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
    assert!(fresh.npc(id).unwrap().hostile);
    assert!(fresh.npc(id).unwrap().features.grudge.is_some());
}

/// A neutral resident whom the game itself gave a weapon.
fn spawn_armed(w: &mut World<'_>) -> (u32, u64) {
    let catalog = w.map().catalog().community_catalog().unwrap();
    let templates = catalog.templates().iter();
    let neutral =
        templates.filter(|(_, t)| !t.hostile && t.faction != "no_faction" && t.faction != "amf");
    for (name, _) in neutral {
        let mut trial = w.clone();
        let Ok(id) = trial.spawn_npc(name, Point { x: 1, y: 0 }) else {
            continue;
        };
        let held = trial.npc(id).unwrap().gear.as_ref().and_then(|g| g.weapon);
        if let Some(weapon) = held {
            *w = trial;
            return (id, weapon);
        }
    }
    panic!("no neutral resident starts armed");
}

/// Empty hands can take, drop or miss the weapon, and every end angers the
/// resident and takes time. Why: BN `try_disarm_npc`. How: a fresh world for
/// each number of turns waited, so that the rolls differ.
#[test]
fn a_disarm_moves_the_weapon_and_always_angers() {
    let mut seen = std::collections::BTreeSet::new();
    for wait in 0..60 {
        let mut w = world(Some(Wave::CURRENT));
        let (id, bat) = spawn_armed(&mut w);
        for _ in 0..wait {
            w.combat_state().rolls.uniform();
        }
        assert!(w.can_disarm(id));
        let time = w.elapsed_moves();
        let result = w.disarm_resident(id).unwrap();
        assert!(w.elapsed_moves() > time);
        assert!(w.npc(id).unwrap().hostile);
        let held = w.npc(id).unwrap().gear.as_ref().and_then(|g| g.weapon);
        match result {
            Disarm::Missed | Disarm::Held => assert_eq!(held, Some(bat)),
            Disarm::Taken => {
                assert_eq!(held, None);
                assert_eq!(w.weapon_instance(), Some(bat));
            }
            Disarm::Dropped => {
                assert_eq!(held, None);
                assert!(w.instance(bat).unwrap().position.is_some());
                assert!(w.disarm_resident(id).is_err(), "nothing left to take");
            }
        }
        seen.insert(format!("{result:?}"));

        let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let saved = serde_json::from_value(saved).unwrap();
        let mut fresh = world(Some(Wave::CURRENT));
        let (id, _) = spawn_armed(&mut fresh);
        fresh
            .restore_snapshot(&saved, |_| unreachable!())
            .unwrap_or_else(|e| panic!("{e:#} wait {wait} {result:?}"));
        assert!(fresh.npc(id).unwrap().hostile);
    }
    assert!(seen.len() >= 3, "{seen:?}");
}
