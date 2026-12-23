//! Follow physical items from mapgen to the floor, then through inventory and combat.

use crt_core::{
    Action::{Reach, Step, ToggleGear},
    Catalog,
    Direction::East,
    Item, MapSpec, Outcome, Point, SpawnKind, World, ZombieStats,
};
use serde_json::json;

fn data() -> Catalog {
    let definitions = json!([
        {"type":"terrain","id":"floor","name":"floor","move_cost":2,"symbol":".","flags":"TRANSPARENT"},
        {"type":"GENERIC","abstract":"pole","name":"pole","weight":"1500 g","volume":"1250 ml",
         "bashing":12,"flags":["REACH_ATTACK"]},
        {"type":"GENERIC","id":"iron_pole","copy-from":"pole","name":"iron pole","relative":{"bashing":3}},
        {"type":"GENERIC","id":"rag","name":"rag"},
        {"type":"MONSTER","id":"iron_pole"},
        {"type":"ARMOR","id":"jacket_leather","material_thickness":3},
        {"type":"COMESTIBLE","id":"bandages","charges":3,
         "use_action":{"type":"heal","bandages_power":4,"move_cost":300}}
    ]);
    Catalog::from_json(&definitions.to_string()).unwrap()
}

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}

fn world(data: &Catalog) -> World<'_> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["...."],"fill_ter":"floor"})).unwrap();
    World::new(spec.build(data).unwrap(), p(0)).unwrap()
}

/// Overlapping placements share a floor stack. Their identities survive the
/// pickup, and the held copy alone contributes the inherited reach and damage.
#[test]
fn mapgen_items_retain_their_identity_when_wielded() {
    let catalog = data();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":["...."], "fill_ter":"floor",
        "place_item":[
            {"item":"iron_pole","x":1,"y":0},
            {"item":"rag","x":2,"y":0},
            {"item":"iron_pole","x":1,"y":0}
        ],
        "place_monster":[{"monster":"iron_pole","x":1,"y":0}]
    }))
    .unwrap();
    let generated = spec.build_populated(&catalog, 42).unwrap();
    let mut w = World::new(generated.map, p(0)).unwrap();
    let weapon = catalog.item_kind("iron_pole").unwrap();
    assert_eq!(weapon.builtin_id(), None);
    assert_eq!(w.item_id(weapon), "iron_pole");
    assert_eq!(generated.spawns.len(), 4);
    for spawn in &generated.spawns {
        let placed = w.place_spawn(spawn);
        assert_eq!(placed.is_ok(), spawn.kind == SpawnKind::Item);
    }
    let ground: Vec<_> = w
        .instances()
        .map(|i| (i.id, w.item_id(i.kind), i.position))
        .collect();
    assert_eq!(
        ground,
        [
            (1, "iron_pole", Some(p(1))),
            (2, "rag", Some(p(2))),
            (3, "iron_pole", Some(p(1)))
        ]
    );
    assert_eq!(w.items_at(p(1)), [(weapon, 2)]);
    assert_eq!(w.apply(ToggleGear(weapon)), Outcome::MissingGear(weapon));
    assert_eq!(w.apply(Step(East)), Outcome::Moved);
    assert!(w.items_at(p(1)).is_empty());
    assert_eq!(w.last_pickups(), [(weapon, 2)]);
    assert_eq!(w.apply(ToggleGear(weapon)), Outcome::Wielded(weapon));
    assert_eq!(w.inventory().collect::<Vec<_>>(), [(weapon, 2)]);
    assert_eq!(w.weapon_instance(), Some(1));
    let after: Vec<_> = w
        .instances()
        .map(|i| (i.id, i.position, i.equipped))
        .collect();
    assert_eq!(
        after,
        [(1, None, true), (2, Some(p(2)), false), (3, None, false)]
    );

    w.spawn_zombie(
        p(3),
        ZombieStats {
            hp: 80,
            speed: 1,
            vision_night: 1,
            attack_cost: 100,
            melee_dice: 1,
            melee_dice_sides: 1,
        },
    )
    .unwrap();
    assert_eq!((w.reach(), w.attack_cost()), (2, 110));
    assert_eq!(w.apply(Reach(East)), Outcome::Hit);
    assert_eq!(w.damage_dealt(), 55);
    assert_eq!(w.elapsed_moves(), 310);
    assert!(w.consume(weapon));
    assert!(!w.consume(weapon));
    assert_eq!(w.weapon_instance(), Some(1));
    assert_eq!(w.instances().map(|i| i.id).collect::<Vec<_>>(), [1, 2]);
}

/// Picking up an earlier placement does not switch the selected unit. Toggling
/// the type stows that exact unit, and the next equip selects the lowest live id.
#[test]
fn pickup_order_cannot_silently_replace_equipment() {
    let catalog = data();
    let mut w = world(&catalog);
    let weapon = catalog.item_kind("iron_pole").unwrap();
    w.place_item_by_id(p(2), "iron_pole", 1).unwrap();
    w.place_item(p(1), weapon, 2).unwrap();
    w.place_item(p(1), Item::Jacket, 1).unwrap();
    w.place_item_by_id(p(2), "rag", 1).unwrap();
    w.apply(Step(East));
    w.apply(ToggleGear(weapon));
    w.apply(ToggleGear(Item::Jacket));
    assert_eq!(
        (w.weapon_instance(), w.armor_instance()),
        (Some(2), Some(4))
    );
    let before = w.clone();
    w.apply(Step(East));
    let elapsed = w.elapsed_moves();
    assert_eq!(
        w.apply(ToggleGear(catalog.item_kind("rag").unwrap())),
        Outcome::Blocked
    );
    assert_eq!(w.elapsed_moves(), elapsed);
    assert_eq!(w.weapon_instance(), Some(2));
    assert_eq!(w.apply(ToggleGear(weapon)), Outcome::Stowed(weapon));
    assert_eq!(w.weapon_instance(), None);
    w.apply(ToggleGear(weapon));
    assert_eq!(
        (w.weapon_instance(), w.armor_instance()),
        (Some(1), Some(4))
    );
    assert_eq!(w.count(weapon), 3);
    assert_eq!(before.weapon_instance(), Some(2));
    assert_eq!(before.item_at(p(2)), Some(weapon));
    assert_eq!(before.count(weapon), 2);
}

/// Counts in a preview can exceed the inventory limit. Reject oversized stacks,
/// invalid definitions and forged indices without losing units or allocating ids.
#[test]
fn invalid_placements_leave_no_partial_instances() {
    let catalog = data();
    let mut w = world(&catalog);
    for count in [0, 65_536, u32::MAX] {
        assert!(w.place_item_by_id(p(1), "iron_pole", count).is_err());
    }
    for id in ["pole", "absent"] {
        assert!(w.place_item_by_id(p(1), id, 1).is_err());
    }
    let forged = Item::Dynamic(u32::MAX);
    assert!(w.place_item(p(1), forged, 1).is_err());
    assert_eq!(w.apply(ToggleGear(forged)), Outcome::Blocked);
    assert_eq!(w.instances().next(), None);
    w.place_item_by_id(p(1), "iron_pole", 65_535).unwrap();
    assert!(w.place_item_by_id(p(2), "iron_pole", 1).is_err());
    assert!(w.items_at(p(2)).is_empty());
    w.apply(Step(East));
    let weapon = catalog.item_kind("iron_pole").unwrap();
    assert_eq!(w.count(weapon), u32::from(u16::MAX));
    w.apply(ToggleGear(weapon));
    assert!(w.consume(weapon));
    w.place_item_by_id(p(2), "iron_pole", 1).unwrap();
    assert_eq!(w.weapon_instance(), Some(1));
    assert_eq!(w.instances().last().unwrap().id, 65_536);
    assert_eq!(w.instances().count(), 65_535);
}

/// Two packs merge in the inventory total. Consuming applications preserves
/// each pack's identity until its last application is used.
#[test]
fn separate_bandage_packs_keep_individual_counts() {
    let catalog = data();
    let mut w = world(&catalog);
    for count in [2, 3] {
        w.place_item(p(1), Item::Bandage, count).unwrap();
    }
    w.apply(Step(East));
    assert!(w.consume(Item::Bandage));
    assert_eq!(w.inventory().collect::<Vec<_>>(), [(Item::Bandage, 4)]);
    assert_eq!(
        w.instances().map(|i| (i.id, i.count)).collect::<Vec<_>>(),
        [(1, 1), (2, 3)]
    );
    assert!(w.consume(Item::Bandage));
    assert_eq!(
        w.instances().map(|i| (i.id, i.count)).collect::<Vec<_>>(),
        [(2, 3)]
    );
    assert_eq!(w.count(Item::Bandage), 3);
}

/// Exercise every concrete BN kind on the same two walkable squares. Check that
/// pickup preserves both ids and that wielding a supported item selects only one.
#[test]
fn every_catalog_item_can_be_collected_without_an_enum_entry() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let data = Catalog::load_for_mission(&root).unwrap();
    let map: MapSpec = serde_json::from_value(json!({"rows":[".."],"fill_ter":"t_floor"})).unwrap();
    let start = World::new(map.build(&data).unwrap(), p(0)).unwrap();
    let mut weapons = 0;
    for id in data.item_ids() {
        let kind = data.item_kind(id).unwrap();
        let mut w = start.clone();
        w.place_item_by_id(p(1), id, 2).unwrap();
        assert_eq!(w.item_id(kind), id);
        assert_eq!(w.apply(Step(East)), Outcome::Moved);
        assert_eq!(w.inventory().collect::<Vec<_>>(), [(kind, 2)], "{id}");
        assert!(w.items_at(p(1)).is_empty());
        // Bandages are measured in remaining applications per pack.
        let count = if kind == Item::Bandage { 1 } else { 2 };
        assert_eq!(w.instances().count(), count, "{id}");
        let outcome = w.apply(ToggleGear(kind));
        if w.weapon_stats(kind).is_some() {
            weapons += 1;
            assert_eq!(outcome, Outcome::Wielded(kind), "{id}");
        } else if w.armor_stats(kind).is_some() {
            assert_eq!(outcome, Outcome::Worn(kind), "{id}");
        } else {
            assert_eq!(outcome, Outcome::Blocked, "{id}");
            continue;
        }
        assert_eq!(w.count(kind), 2, "{id}");
        assert_eq!(w.instances().filter(|it| it.equipped).count(), 1, "{id}");
        w.apply(ToggleGear(kind));
        assert!(w.instances().all(|it| !it.equipped), "{id}");
    }
    assert_eq!(weapons, 717);
}
