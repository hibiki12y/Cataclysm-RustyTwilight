//! Physical selection, pack splitting and reach at the public action boundary.

use crt_core::{
    Action::{self, Drop, Pickup, Step, ToggleGear, ToggleInstance},
    Catalog,
    Direction::{East, North, NorthEast, NorthWest, South},
    Item::{Bandage, Bat, Battery, Jacket},
    MapSpec, Outcome, Point, Survivor, World, ZombieStats,
};
use serde_json::json;

fn catalog() -> Catalog {
    let data = json!([
        {"type":"terrain", "id":"floor", "name":"floor", "symbol":".", "move_cost":2, "flags":"TRANSPARENT"},
        {"type":"terrain", "id":"no_drop", "copy-from":"floor", "flags":"NOITEM"},
        {"type":"terrain", "id":"sealed", "copy-from":"floor", "flags":"SEALED"},
        {"type":"furniture", "id":"rack", "name":"rack", "symbol":"R", "move_cost_mod":-1, "flags":"PLACE_ITEM"},
        {"type":"furniture", "id":"locker", "copy-from":"rack", "flags":["PLACE_ITEM","CONTAINER"]},
        {"type":"furniture", "id":"safe", "copy-from":"locker", "flags":["SEALED","PLACE_ITEM"]},
        {"type":"furniture", "id":"no_drop", "copy-from":"rack", "flags":"NOITEM"},
        {"type":"GENERIC", "id":"bat", "weight":"1500 g", "volume":"1250 ml", "bashing":20},
        {"type":"ARMOR", "id":"jacket_leather", "weight":"1000 g", "volume":"2 L", "storage":"1 L", "material_thickness":3},
        {"type":"MAGAZINE", "id":"medium_battery_cell", "weight":"500 g", "volume":"500 ml", "capacity":500},
        {"type":"GENERIC", "id":"cargo", "weight":"45000 g", "volume":"200 ml"},
        {"type":"GENERIC", "abstract":"file", "flags":["DIGITAL","NO_DROP"], "volume":"1 ml"},
        {"type":"GENERIC", "id":"guide", "copy-from":"file"},
        {"type":"COMESTIBLE", "id":"bandages", "charges":3, "stack_size":9, "weight":"70 g", "volume":"250 ml",
            "use_action":{"type":"heal","bandages_power":4,"move_cost":300}}
    ]);
    Catalog::from_json(&data.to_string()).unwrap()
}

const fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

const HERE: Point = p(1, 1);
const EAST: Point = p(2, 1);

fn world(data: &Catalog) -> World<'_> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":["RLS.", "N...", "FX.."], "fill_ter":"floor",
        "furniture":{"R":"rack", "L":"locker", "S":"safe", "F":"no_drop"},
        "terrain":{"N":"no_drop", "X":"sealed"}
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), HERE).unwrap();
    w.set_manual_pickup(true);
    w
}

fn drop_at(id: u64, position: Point) -> Action {
    Drop {
        id,
        count: 1,
        position,
    }
}

/// Select the middle id of a range, then move each neighbor independently.
/// Neither the equipped copy nor aggregate counts may follow an unrelated unit.
#[test]
fn moving_an_earlier_copy_keeps_the_middle_weapon_equipped() {
    let data = catalog();
    let mut w = world(&data);
    w.place_item(EAST, Bat, 3).unwrap();
    assert_eq!(w.apply(Pickup(2)), Outcome::PickedUp(Bat));
    assert_eq!(w.last_pickups(), [(Bat, 1)]);
    assert_eq!(w.items_at(EAST), [(Bat, 2)]);
    assert_eq!(w.apply(ToggleInstance(2)), Outcome::Wielded(Bat));
    assert_eq!(w.apply(Pickup(1)), Outcome::PickedUp(Bat));
    assert_eq!(w.apply(drop_at(1, HERE)), Outcome::Dropped(Bat));
    assert_eq!(w.last_pickup(), None);
    assert_eq!(w.weapon_instance(), Some(2));
    assert_eq!(w.inventory().collect::<Vec<_>>(), [(Bat, 1)]);
    assert_eq!(
        w.instances()
            .map(|it| (it.id, it.position, it.equipped))
            .collect::<Vec<_>>(),
        [
            (1, Some(HERE), false),
            (2, None, true),
            (3, Some(EAST), false)
        ]
    );
    assert_eq!(w.apply(Step(East)), Outcome::Moved);
    assert_eq!(w.items_at(EAST), [(Bat, 1)]);
    assert_eq!(w.apply(Pickup(3)), Outcome::PickedUp(Bat));
    assert_eq!(w.apply(ToggleInstance(3)), Outcome::Wielded(Bat));
    assert_eq!(w.weapon_instance(), Some(3));
    assert!(w.consume(Bat));
    assert_eq!(w.instance(2), None);
    assert_eq!(w.apply(ToggleGear(Bat)), Outcome::Stowed(Bat));
    assert!(w.consume(Bat));
    assert_eq!(w.instance(3), None);
    assert_eq!(w.instances().count(), 1);
}

/// An automatic pickup can leave an unsplit range in inventory. Selecting its
/// fourth member must protect that id even as other copies are consumed.
#[test]
fn equipping_an_interior_unit_of_a_carried_batch_reserves_only_that_id() {
    let data = catalog();
    let mut w = world(&data);
    w.set_manual_pickup(false);
    w.place_item(EAST, Bat, 5).unwrap();
    w.apply(Step(East));
    assert_eq!(w.apply(ToggleInstance(4)), Outcome::Wielded(Bat));
    assert_eq!(w.apply(drop_at(2, HERE)), Outcome::Dropped(Bat));
    while w.consume(Bat) {}
    assert_eq!(w.weapon_instance(), Some(4));
    assert_eq!(w.count(Bat), 1);
    assert_eq!(w.instances().map(|i| i.id).collect::<Vec<_>>(), [2, 4]);
    let start = w.elapsed_moves();
    assert_eq!(w.apply(drop_at(4, HERE)), Outcome::Dropped(Bat));
    assert_eq!(w.elapsed_moves(), start);
    assert_eq!(w.weapon_instance(), None);
    assert_eq!(w.items_at(HERE), [(Bat, 2)]);
}

/// Split exactly one charge, recover it, and treat a deterministic injury.
/// Rejected requests spend no time or ids and a whole pack never changes id.
#[test]
fn dropped_bandage_charge_receives_its_own_id() {
    let data = catalog();
    let mut w = world(&data);
    w.place_item(EAST, Bandage, 3).unwrap();
    w.spawn_zombie(
        EAST,
        ZombieStats {
            hp: 1,
            speed: 100,
            attack_cost: 100,
            vision_night: 3,
            melee_dice: 1,
            melee_dice_sides: 1,
        },
    )
    .unwrap();
    assert_eq!(w.apply(Pickup(1)), Outcome::PickedUp(Bandage));
    assert_eq!((w.elapsed_moves(), w.hp()), (100, 99));
    assert_eq!(w.apply(Step(East)), Outcome::Killed);
    let before = w.elapsed_moves();
    for count in [0, 4, u16::MAX] {
        assert_eq!(w.drop_cost(1, count), Err(Outcome::Blocked));
        assert_eq!(
            w.apply(Drop {
                id: 1,
                count,
                position: HERE
            }),
            Outcome::Blocked
        );
    }
    assert_eq!(w.elapsed_moves(), before);
    assert_eq!(w.drop_cost(1, 1), Ok(101));
    assert_eq!(w.drop_cost(1, 2), Ok(102));
    assert_eq!(w.apply(drop_at(1, HERE)), Outcome::Dropped(Bandage));
    assert_eq!(w.elapsed_moves() - before, 101);
    assert_eq!(w.count(Bandage), 2);
    assert_eq!(w.items_at(HERE), [(Bandage, 1)]);
    assert_eq!(
        w.instances()
            .map(|i| (i.id, i.count, i.position))
            .collect::<Vec<_>>(),
        [(1, 2, None), (2, 1, Some(HERE))]
    );
    assert_eq!(w.apply(Pickup(2)), Outcome::PickedUp(Bandage));
    assert_eq!(w.last_pickups(), [(Bandage, 1)]);
    assert_eq!(w.apply(Action::Bandage), Outcome::Bandaged);
    assert_eq!((w.count(Bandage), w.hp()), (2, 100));
    assert_eq!(w.apply(drop_at(2, HERE)), Outcome::Dropped(Bandage));
    assert_eq!(w.instance(2).unwrap().position, Some(HERE));
    assert_eq!(w.instance(3), None);
}

/// Reach includes diagonal furniture even when movement is impossible. Sealed
/// storage blocks pickup, while NOITEM permits retrieval only.
#[test]
fn access_drop_and_walkability_have_separate_rules() {
    let data = catalog();
    let mut w = world(&data);
    let [rack, locker, safe, terrain, furniture, distant] =
        [p(0, 0), p(1, 0), p(2, 0), p(0, 1), p(0, 2), p(3, 1)];
    for pos in [rack, locker, safe, terrain, furniture, distant] {
        w.place_item(pos, Battery, 1).unwrap();
    }
    for pos in [rack, locker, safe] {
        assert_eq!(w.map().at(pos).unwrap().move_cost(), None);
    }
    for action in [
        Action::Open(NorthEast),
        Step(NorthEast),
        Pickup(3),
        Pickup(6),
        Pickup(0),
        Pickup(u64::MAX),
        ToggleInstance(1),
        drop_at(1, HERE),
    ] {
        assert_eq!(w.apply(action), Outcome::Blocked);
    }
    assert_eq!(w.elapsed_moves(), 0);
    assert_eq!(w.apply(Pickup(1)), Outcome::PickedUp(Battery));
    for pos in [safe, distant, terrain, furniture, p(u16::MAX, u16::MAX)] {
        assert_eq!(w.apply(drop_at(1, pos)), Outcome::Blocked);
    }
    assert_eq!(w.elapsed_moves(), 100);
    assert_eq!(w.apply(drop_at(1, locker)), Outcome::Dropped(Battery));
    assert_eq!(w.elapsed_moves(), 225);
    assert_eq!(w.items_at(locker), [(Battery, 2)]);
    for id in [2, 4, 5] {
        assert_eq!(w.apply(Pickup(id)), Outcome::PickedUp(Battery));
    }
    assert_eq!(w.items_at(locker), [(Battery, 1)]);
    assert_eq!(w.apply(drop_at(2, rack)), Outcome::Dropped(Battery));
    w.set_manual_pickup(false);
    let sealed = p(1, 2);
    w.place_item(sealed, Battery, 1).unwrap();
    assert_eq!(w.apply(Step(South)), Outcome::Moved);
    assert_eq!(w.items_at(sealed), [(Battery, 1)]);
    assert_eq!(w.last_pickup(), None);
    assert!(!w.can_access_items(p(1, 3)));
}

/// BN blocks bumping an unlocked safe but allows an explicit open. Verify
/// the locked and gun safe variants using their actual furniture transitions.
#[test]
fn a_closed_safe_is_sealed_until_the_player_opens_it() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let data = Catalog::load_for_mission(&root).unwrap();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":["LCG", "..."], "fill_ter":"t_floor",
        "furniture":{"L":"f_safe_l", "C":"f_safe_c", "G":"f_gunsafe_c"}
    }))
    .unwrap();
    let mut w = World::new(spec.build(&data).unwrap(), HERE).unwrap();
    for x in 0..3 {
        let pos = p(x, 0);
        w.place_item(pos, Battery, 1).unwrap();
        assert!(!w.can_access_items(pos) && !w.can_drop_at(pos));
    }
    for action in [
        Step(NorthWest),
        Action::Open(NorthWest),
        Step(North),
        Pickup(1),
        Pickup(2),
        Pickup(3),
    ] {
        assert_eq!(w.apply(action), Outcome::Blocked);
    }
    assert_eq!(w.elapsed_moves(), 0);
    assert_eq!(w.apply(Action::Open(North)), Outcome::Opened);
    assert_eq!(w.apply(Pickup(2)), Outcome::PickedUp(Battery));
    assert_eq!(w.apply(Step(NorthEast)), Outcome::Opened);
    assert_eq!(w.apply(Pickup(3)), Outcome::PickedUp(Battery));
    assert_eq!(w.items_at(p(0, 0)), [(Battery, 1)]);
    assert_eq!(w.count(Battery), 2);
    assert_eq!(w.elapsed_moves(), 400);
}

/// With no initial storage the first weapon and jacket go straight into their
/// slots. Taking off a full jacket must never leave its contents in thin air.
#[test]
fn manual_survival_checks_storage_before_moving_gear() {
    let data = catalog();
    let mut w = world(&data);
    w.set_survivor(Survivor::new(&data)).unwrap();
    for item in [Bat, Jacket, Battery, Bat] {
        w.place_item(EAST, item, 1).unwrap();
    }
    assert_eq!(w.apply(Pickup(3)), Outcome::NoStorage);
    assert_eq!(w.apply(Pickup(1)), Outcome::PickedUp(Bat));
    assert_eq!(w.apply(Pickup(2)), Outcome::PickedUp(Jacket));
    assert_eq!(
        (w.weapon_instance(), w.armor_instance()),
        (Some(1), Some(2))
    );
    assert_eq!(w.apply(Pickup(3)), Outcome::PickedUp(Battery));
    assert_eq!((w.load().volume_ml, w.load().storage_ml), (500, 1000));
    assert_eq!(w.drop_cost(1, 1), Ok(0));
    assert_eq!(w.drop_cost(2, 1), Err(Outcome::NoStorage));
    assert_eq!(w.drop_cost(3, 1), Ok(125));
    for action in [
        Pickup(4),
        ToggleGear(Bat),
        ToggleInstance(2),
        drop_at(2, HERE),
    ] {
        assert_eq!(w.apply(action), Outcome::NoStorage);
    }
    assert_eq!(w.elapsed_moves(), 300);
    assert_eq!(
        (w.weapon_instance(), w.armor_instance()),
        (Some(1), Some(2))
    );
    assert_eq!(w.items_at(EAST), [(Bat, 1)]);
    assert_eq!(w.apply(drop_at(3, HERE)), Outcome::Dropped(Battery));
    assert_eq!(w.drop_cost(2, 1), Ok(250));
    assert_eq!(w.apply(drop_at(2, HERE)), Outcome::Dropped(Jacket));
    assert_eq!(w.elapsed_moves(), 675);
    assert_eq!(w.load().storage_ml, 0);
    assert_eq!(w.armor(), None);
}

/// A loose file must not get stuck in a survivor's pockets, even if its
/// inherited NO_DROP flag is the only reason it cannot be collected.
#[test]
fn limited_inventory_refuses_loose_files_without_spending_time() {
    let data = catalog();
    let mut w = world(&data);
    w.set_survivor(Survivor::new(&data)).unwrap();
    let file = data.item_kind("guide").unwrap();
    w.place_item(EAST, Jacket, 1).unwrap();
    w.place_item(EAST, file, 1).unwrap();
    assert_eq!(w.apply(Pickup(1)), Outcome::PickedUp(Jacket));
    let load = w.load();
    for dangerous in [false, true] {
        w.set_dangerous_pickups(dangerous);
        assert!(w.can_store(file, 1, dangerous));
        assert_eq!(w.pickup_preview(2), Outcome::NeedsContainer);
        assert_eq!(w.apply(Pickup(2)), Outcome::NeedsContainer);
        assert!(w.last_pickups().is_empty());
        assert_eq!(w.items_at(EAST), [(file, 1)]);
        assert_eq!(w.load(), load);
        assert_eq!(w.elapsed_moves(), 100);
    }
}

/// Files inherit NO_DROP from their template. Even on a valid destination
/// the preview and actual drop must refuse without moving the file or clock.
#[test]
fn a_no_drop_item_cannot_be_placed_loose() {
    let data = catalog();
    let mut w = world(&data);
    let file = data.item_kind("guide").unwrap();
    w.place_item(EAST, file, 1).unwrap();
    assert_eq!(w.drop_cost(0, 1), Err(Outcome::Blocked));
    assert_eq!(w.drop_cost(1, 1), Err(Outcome::Blocked));
    assert_eq!(w.apply(Pickup(1)), Outcome::PickedUp(file));
    assert!(w.can_drop_at(HERE));
    assert_eq!(w.drop_cost(1, 1), Err(Outcome::CannotDrop));
    assert_eq!(w.apply(drop_at(1, HERE)), Outcome::CannotDrop);
    assert_eq!(w.elapsed_moves(), 100);
    assert_eq!(w.instance(1).unwrap().position, None);
    assert_eq!(w.inventory().collect::<Vec<_>>(), [(file, 1)]);
    assert!(w.items_at(HERE).is_empty());
}

/// Explicitly accepting dangerous pickups raises the limit to four times
/// capacity. Rejected attempts cannot consume time or remove ground units.
#[test]
fn manual_weight_limit_applies_to_the_projected_total() {
    let data = catalog();
    let mut w = world(&data);
    w.set_survivor(Survivor::new(&data)).unwrap();
    w.place_item(EAST, Jacket, 1).unwrap();
    w.place_item_by_id(EAST, "cargo", 4).unwrap();
    let cargo = data.item_kind("cargo").unwrap();
    assert_eq!(w.apply(Pickup(1)), Outcome::PickedUp(Jacket));
    assert_eq!(w.apply(Pickup(2)), Outcome::TooHeavy);
    assert_eq!(w.elapsed_moves(), 100);
    w.set_dangerous_pickups(true);
    for id in 2..=4 {
        assert_eq!(w.apply(Pickup(id)), Outcome::PickedUp(cargo));
    }
    let before = w.elapsed_moves();
    assert_eq!(w.apply(Pickup(5)), Outcome::TooHeavy);
    assert_eq!(w.elapsed_moves(), before);
    assert_eq!(w.items_at(EAST), [(cargo, 1)]);
    assert_eq!(w.load().weight_mg, 136_000_000);
}
