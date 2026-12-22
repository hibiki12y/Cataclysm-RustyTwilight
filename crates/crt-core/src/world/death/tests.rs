//! A single hit of known strength isolates the death rules from attack rolls.
mod bile;
mod breach;
mod burning;
mod bursts;
mod fields;
mod offspring;
use super::*;
use crate::{Catalog, Cell, ItemInstance, Map, Point, WorldSnapshot};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

const SITE: Point = Point { x: 3, y: 2 };
const LIGHT: &str = "mon_turret_light";

fn checkout() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn yard<'a>(data: &'a Catalog, id: &str, effects: bool) -> World<'a> {
    let cell = Cell {
        terrain: data.terrain("t_dirt").unwrap(),
        furniture: None,
    };
    let mut w = World::new(
        Map::from_cells(data, 7, 5, vec![cell; 35]),
        Point { x: 2, y: 2 },
    )
    .unwrap();
    w.enable_lifecycle(5).unwrap();
    if effects {
        w.enable_death_effects().unwrap();
    }
    w.spawn_monster(SITE, id).unwrap();
    w
}

fn objects(w: &World, name: &str) -> Vec<ItemInstance> {
    w.instances()
        .filter(|item| w.item_id(item.kind) == name)
        .collect()
}

fn item(w: &World, name: &str) -> u64 {
    let items = objects(w, name);
    assert_eq!(items.len(), 1, "{name}");
    items[0].id
}

fn resume<'a>(mut fresh: World<'a>, played: &World<'a>) -> World<'a> {
    let data = serde_json::to_value(played.snapshot().unwrap()).unwrap();
    let snap: WorldSnapshot = serde_json::from_value(data.clone()).unwrap();
    fresh.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert_eq!(
        serde_json::to_value(fresh.snapshot().unwrap()).unwrap(),
        data
    );
    fresh
}

/// Drive a killing blow across the native damage boundaries, including
/// a previously injured turret. The combat total counts only live HP.
#[test]
fn damage_uses_excess_after_armor_and_the_original_health_bar() {
    for (kind, excess, expected) in [
        (LIGHT, 0, 0),
        (LIGHT, 7, 583),
        (LIGHT, 15, 1250),
        (LIGHT, 17, 1416),
        (LIGHT, 30, 2500),
        (LIGHT, 48, 4000),
        (LIGHT, 60, 4000),
        ("mon_manhack", 7, 1750),
        ("mon_haulerbot", 7, 145),
        ("mon_secubot", 7, 218),
    ] {
        let mut w = yard(checkout(), kind, true);
        assert_eq!(w.hurt_monster(0, 3), Outcome::Hit);
        let remaining = w.monsters()[0].hp;
        assert_eq!(
            w.finish_strike(0, u32::from(remaining) + excess),
            Outcome::Killed
        );
        assert_eq!(w.damage_dealt(), remaining);
        assert_eq!((w.kills(), w.corpses().count()), (1, 0));
        let wreck = format!("broken_{}", &kind[4..]);
        let id = item(&w, &wreck);
        assert_eq!(w.instance(id).unwrap().position, Some(SITE));
        assert_eq!(w.wreck_damage(id), Some(expected), "{kind} +{excess}");
        assert!(w.robot_item(id).is_none() && w.robot_deployment(id).is_none());
        let restored = resume(yard(checkout(), kind, true), &w);
        assert_eq!(restored.wreck_damage(id), Some(expected));
    }
    let mut w = yard(checkout(), LIGHT, true);
    assert_eq!(w.finish_strike(0, u32::MAX), Outcome::Killed);
    assert_eq!(w.wreck_damage(item(&w, "broken_turret_light")), Some(4000));
}

/// Empty weapons stay empty. Test the boundary on each side of a full
/// magazine and resume after splitting an over-capacity native load.
#[test]
fn detachable_weapons_preserve_individual_magazines_and_loose_rounds_stay_loose() {
    for n in [0, 1, 17, 29, 30, 31, 61, 90] {
        let mut w = yard(checkout(), "mon_secubot", true);
        w.zombies[0].set_ammunition((n > 0).then(|| ("556".to_owned(), n)).into_iter().collect());
        assert!(w.kill_monster(0));
        assert!(objects(&w, "556").is_empty());
        let restored = resume(yard(checkout(), "mon_secubot", true), &w);
        let total = objects(&restored, "stanag30");
        assert_eq!(total.len(), n.div_ceil(30) as usize);
        for (i, mag) in total.iter().enumerate() {
            let (ammo, qty) = restored.magazine_load(mag.id).unwrap();
            assert_eq!(restored.item_id(ammo), "556");
            assert_eq!(u32::from(qty), (n - i as u32 * 30).min(30));
        }
    }
    let mut w = yard(checkout(), LIGHT, true);
    w.zombies[0].set_ammunition([("9mmfmj".into(), 17)].into());
    assert!(w.kill_monster(0));
    assert_eq!(w.loose_rounds(item(&w, "9mmfmj")), Some(17));
}

/// A tool used as ammunition is a physical object. A sealed payload is
/// part of the chassis, so destroying it must never produce a live grenade.
#[test]
fn deployed_tools_and_sealed_charges_have_distinct_drop_rules() {
    for (kind, payload, count) in [
        ("mon_science_bot", "bot_manhack", 5),
        ("mon_grenade_hack", "grenade", 0),
        ("mon_nursebot_defective", "anesthetic", 0),
    ] {
        let mut w = yard(checkout(), kind, true);
        assert!(w.kill_monster(0));
        assert_eq!(objects(&w, payload).len(), count, "{kind}");
        assert_eq!(w.corpses().count(), 0);
        assert_eq!(
            w.wreck_damage(item(&w, &format!("broken_{}", &kind[4..]))),
            Some(0)
        );
        resume(yard(checkout(), kind, true), &w);
    }
}

/// The old campaign has no wreck rule and retains its original corpse
/// on reload. A new campaign cannot silently reinterpret that history.
#[test]
fn old_robot_corpses_and_new_salvage_cannot_cross_rule_sets() {
    let mut old = yard(checkout(), LIGHT, false);
    assert!(old.kill_monster(0));
    assert_eq!(old.corpses().count(), 1);
    assert!(objects(&old, "broken_turret_light").is_empty());
    resume(yard(checkout(), LIGHT, false), &old);
    let snap = old.snapshot().unwrap();
    assert!(yard(checkout(), LIGHT, true)
        .restore_snapshot(&snap, |_| unreachable!())
        .is_err());
    let mut fresh = yard(checkout(), LIGHT, true);
    assert!(fresh.enable_death_effects().is_err());
    assert!(fresh.kill_monster(0));
    let mut forged = serde_json::to_value(snap).unwrap();
    forged["lifecycle"]["death_rules"] =
        serde_json::to_value(fresh.snapshot().unwrap()).unwrap()["lifecycle"]["death_rules"].take();
    let forged = serde_json::from_value(forged).unwrap();
    let err = yard(checkout(), LIGHT, true)
        .restore_snapshot(&forged, |_| unreachable!())
        .unwrap_err();
    assert!(format!("{err:#}").contains("invalid corpse"), "{err:#}");
}

fn definitions(death: Value) -> Catalog {
    Catalog::from_json(&json!([
        {"type":"terrain","id":"t_dirt","name":"yard","symbol":".","move_cost":2},
        {"type":"MONSTER","abstract":"prototype","name":"base","hp":12,"speed":40,"death_function":death},
        {"type":"MONSTER","id":"mon_inherited","copy-from":"prototype"},
        {"type":"MONSTER","id":"mon_replaced","copy-from":"prototype","death_function":["NORMAL"]},
        {"type":"MONSTER","id":"mon_both","copy-from":"prototype","extend":{"death_function":["NORMAL"]}},
        {"type":"MONSTER","id":"mon_removed","copy-from":"mon_both","delete":{"death_function":["NORMAL"]}},
        {"type":"MONSTER","id":"mon_none","copy-from":"mon_replaced","flags":["NO_CORPSE"]},
        {"type":"MONSTER","id":"mon_missing","copy-from":"prototype","death_function":["BROKEN"]}
    ]).to_string()).unwrap()
}

/// Resolve a parent's death plan, explicit replacement, extension and
/// deletion independently. Incomplete mods may omit a matching wreck item.
#[test]
fn inherited_remains_and_rule_fingerprints_follow_the_resolved_definition() {
    let data = definitions(json!(["MELT"]));
    for (kind, bodies) in [
        ("mon_inherited", 0),
        ("mon_replaced", 1),
        ("mon_both", 1),
        ("mon_removed", 0),
        ("mon_none", 0),
        ("mon_missing", 0),
    ] {
        let mut w = yard(&data, kind, true);
        assert!(w.kill_monster(0));
        assert_eq!(w.corpses().count(), bodies, "{kind}");
        resume(yard(&data, kind, true), &w);
    }
    let changed = definitions(json!(["NORMAL"]));
    for effects in [false, true] {
        let before = yard(&data, "mon_inherited", effects);
        let mut now = yard(&changed, "mon_inherited", effects);
        let result = now.restore_snapshot(&before.snapshot().unwrap(), |_| unreachable!());
        assert_eq!(result.is_err(), effects, "{result:?}");
    }
}

/// Audit actual resolved monsters, including inherited drone death rules.
/// The first compatible magazine in BN data can be a belt or a clip.
#[test]
fn live_catalog_resolves_wrecks_and_uses_the_weapon_specific_holder() {
    let data = checkout();
    let mut wrecks = 0;
    for def in data.monster_definitions().filter(|d| d.leaves_wreck()) {
        let body = data
            .wreck(def)
            .unwrap_or_else(|| panic!("missing wreck for {}", def.id));
        assert_eq!(data.wreck_limit(&body.id), Some(4000), "{}", body.id);
        assert_ne!(def.revert_to_itype.as_deref(), Some(body.id.as_str()));
        wrecks += 1;
    }
    assert_eq!(wrecks, 45);
    for (name, ammo, magazine) in [
        ("mon_secubot", "556", Some("stanag30")),
        ("mon_talon_m249", "556", Some("belt223")),
        ("mon_crows_m240", "762_51", Some("belt308")),
        ("mon_turret_bmg", "50bmg", Some("belt50")),
        ("mon_talon_m202a1", "m235tpa", Some("m74_clip")),
        ("mon_turret", "9mm", Some("mp5mag")),
        ("mon_turret_light", "9mmfmj", None),
        ("mon_turret_mini", "22_lr", None),
        ("mon_turret_medium", "556", None),
        ("mon_turret_longrange", "762_51", None),
        ("mon_tankbot", "556", None),
    ] {
        let def = data.monster_definition(name).unwrap();
        assert_eq!(
            data.salvage_magazine(def, ammo).map(|(id, _)| id),
            magazine,
            "{name}"
        );
    }
}

/// Force an allocation failure after ordinary loot and the chassis have
/// been staged. No item, health change, kill or physical id can escape.
#[test]
fn failed_ammo_placement_undoes_every_part_of_the_lethal_hit() {
    let mut w = yard(checkout(), LIGHT, true);
    let stone = checkout().item_kind("rock").unwrap();
    w.zombies[0].loot = vec![(stone, 1)];
    w.items.last_id = u64::MAX - 2;
    let before = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert_eq!(w.finish_strike(0, 37), Outcome::Blocked);
    assert_eq!(serde_json::to_value(w.snapshot().unwrap()).unwrap(), before);
    assert!(w.instances().next().is_none());
    assert_eq!(w.zombies[0].hp, 30);
}
