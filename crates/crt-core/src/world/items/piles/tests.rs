use super::*;
use crate::{
    catalog::checkout::data, Action, Calendar, Cell, Direction, Map, PickupGear, Point, Wave,
    WorldSnapshot,
};

const HERE: Point = Point { x: 4, y: 3 };
const SOUTH: Point = Point { x: 4, y: 4 };
const EAST: Point = Point { x: 5, y: 3 };

fn room() -> World<'static> {
    let floor = Cell {
        terrain: data().terrain("t_floor").unwrap(),
        furniture: None,
    };
    World::new(Map::from_cells(data(), 12, 7, vec![floor; 84]), HERE).unwrap()
}

fn start(wave: Wave) -> World<'static> {
    let mut w = room();
    w.enable_wave(wave).unwrap();
    w.enable_lifecycle(1).unwrap();
    w.set_survivor(crate::Survivor::new(data())).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_needs().unwrap();
    let noon = Calendar::new(0, 12, 14).unwrap();
    w.enable_settlement(noon).unwrap();
    w.enable_environment(noon, 7).unwrap();
    w.enable_food_temperature().unwrap();
    w.enable_vehicles(data().vehicle_catalog().unwrap(), noon)
        .unwrap();
    w.enable_vehicle_refrigeration().unwrap();
    w
}

/// A survivor with a bag on the back.
fn packed(wave: Wave) -> World<'static> {
    let mut w = start(wave);
    let bag = carry(&mut w, "duffelbag");
    let worn = w.apply(Action::ToggleInstance(bag));
    assert!(matches!(worn, Outcome::Worn(_)), "{worn:?}");
    w
}

fn old() -> Wave {
    Wave::of_release("0.210.0").unwrap()
}

fn kind(id: &str) -> Item {
    data().item_kind(id).unwrap()
}

fn carry(w: &mut World<'_>, id: &str) -> u64 {
    let id = w.place_single_by_id(SOUTH, id).unwrap();
    let it = w.instance(id).unwrap();
    w.collect(it);
    id
}

/// The charges of every object of this kind that the survivor has.
fn packs(w: &World<'_>, id: &str) -> Vec<u32> {
    let own = w.instances();
    let own = own.filter(|it| it.kind == kind(id) && it.position.is_none());
    own.map(|it| w.item_units(it.id)).collect()
}

/// Save, load and save again: both saves must be the same.
fn reload(w: &World<'_>) -> World<'static> {
    let saved = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    let mut copy = start(w.wave().unwrap());
    let parsed: WorldSnapshot = serde_json::from_slice(&saved).unwrap();
    copy.restore_snapshot(&parsed, |_| Ok(room())).unwrap();
    let again = serde_json::to_vec(&copy.snapshot().unwrap()).unwrap();
    assert!(saved == again, "a save changes when it is opened");
    copy
}

/// What: `w` on one of several packs takes the whole pile, with an opened
/// pack among them. The weight stays, a save opens again, and the packs are
/// as before when they go back into the bag. An old game holds one pack.
/// Why: BN keeps equal charges in one item (`item::merge_charges`), so its
/// hands never hold a part of them.
/// How: carry two full packs of aspirin and one with seven, hold the first
/// and read what is left in the bag.
#[test]
fn the_hands_take_every_pack_of_a_pile() {
    for (wave, whole) in [(Wave::CURRENT, true), (old(), false)] {
        let mut w = packed(wave);
        let pills = carry(&mut w, "aspirin");
        let opened = carry(&mut w, "aspirin");
        carry(&mut w, "aspirin");
        w.set_pack_charges(opened, 7);
        let before = w.load();
        if !whole {
            // Nor did its hands take medicine at all.
            assert!(!matches!(w.wield_change(pills), Outcome::Wielded(_)));
            assert_eq!(packs(&w, "aspirin"), [20, 7, 20]);
            continue;
        }
        assert!(matches!(w.apply(Action::Wield(pills)), Outcome::Wielded(_)));
        assert_eq!(w.weapon_instance(), Some(pills));
        assert_eq!(packs(&w, "aspirin"), [47]);
        assert_eq!(w.load().weight_mg, before.weight_mg);
        let mut w = reload(&w);
        assert_eq!(packs(&w, "aspirin"), [47]);
        assert!(matches!(w.apply(Action::Wield(pills)), Outcome::Stowed(_)));
        let mut left = packs(&w, "aspirin");
        left.sort_unstable();
        assert_eq!(left, [7, 20, 20]);
        assert_eq!(w.load().weight_mg, before.weight_mg);
        reload(&w);
    }
}

/// What: one key takes equal things that BN does not count by charges one at
/// a time, and takes a pile only as far as its packs are equal.
/// Why: two knives are two items in BN, and a named pack does not merge.
/// How: hold a knife of two, then splinters of which one has a label.
#[test]
fn only_equal_charges_join() {
    let mut w = packed(Wave::CURRENT);
    let knife = carry(&mut w, "knife_hunting");
    carry(&mut w, "knife_hunting");
    assert!(matches!(w.apply(Action::Wield(knife)), Outcome::Wielded(_)));
    assert_eq!(packs(&w, "knife_hunting"), [1, 1]);

    let wood = carry(&mut w, "splinter");
    carry(&mut w, "splinter");
    let named = carry(&mut w, "splinter");
    w.update_item_state(named, |state| {
        state.vars.insert("item_label".into(), "Ada".into());
    })
    .unwrap();
    assert!(matches!(w.apply(Action::Wield(wood)), Outcome::Wielded(_)));
    assert_eq!(w.item_units(wood), 2);
    assert_eq!(w.item_units(named), 1);
    assert!(w.instance(knife).is_some_and(|it| !it.equipped));
    reload(&w);
}

/// What: the letter of the line stays with the pile in the hands, and no
/// second pack has it when the pile goes back.
/// Why: a list shows equal packs on one line with the letter of any of them.
/// How: give the second pack a letter and hold the first.
#[test]
fn a_pile_keeps_its_letter() {
    let mut w = packed(Wave::CURRENT);
    let first = carry(&mut w, "aspirin");
    let second = carry(&mut w, "aspirin");
    w.set_item_letter(second, Some('h')).unwrap();
    w.apply(Action::Wield(first));
    assert_eq!(packs(&w, "aspirin"), [40]);
    assert_eq!(w.item_letter(first), Some('h'));
    w.apply(Action::Wield(first));
    assert_eq!(packs(&w, "aspirin"), [20, 20]);
    assert_eq!(w.lettered_item('h'), Some(first));
}

/// What: a pile on a square and one in a cart come into the hands whole, and
/// what lies on another square stays there.
/// Why: BN `avatar::wield` moves the item with all of its charges.
/// How: lay three packs of dried meat to the south and one to the east, and
/// put bandages into a cart.
#[test]
fn a_pile_in_reach_comes_whole() {
    let mut w = packed(Wave::CURRENT);
    let cart = w
        .spawn_vehicle("shopping_cart", EAST, Direction::East, 0)
        .unwrap();
    let west = Point { x: 3, y: 3 };
    let away = w.place_single_by_id(west, "jerky").unwrap();
    let meat: Vec<u64> = (0..3)
        .map(|_| w.place_single_by_id(SOUTH, "jerky").unwrap())
        .collect();
    let hold = |id| Action::EquipPickup(id, PickupGear::Hold);
    assert!(matches!(w.apply(hold(meat[1])), Outcome::Wielded(_)));
    assert_eq!(packs(&w, "jerky"), [3]);
    assert_eq!(w.instance(away).unwrap().position, Some(west));
    assert_eq!(w.ground_instances_at(SOUTH).count(), 0);

    let part = w.cargo_holds(cart)[0].part;
    let mut stored = Vec::new();
    for _ in 0..2 {
        let it = w.place_single_by_id(SOUTH, "bandages").unwrap();
        w.store_cargo(it).unwrap();
        w.list_in_hold(it, cart, part);
        stored.push(it);
    }
    assert!(matches!(w.apply(hold(stored[0])), Outcome::Wielded(_)));
    assert_eq!(w.instance(stored[0]).unwrap().count, 2);
    assert!(w.vehicles().all(|v| v.cargo.is_empty()));
    assert_eq!(packs(&w, "jerky"), [1, 1, 1]);
    let mut w = reload(&w);
    assert_eq!(w.count(Item::Bandage), 2);
    w.apply(Action::Wield(stored[0]));
    assert_eq!(w.count(Item::Bandage), 2);
}

/// What: the price of a pile is that of its whole size, and a pile that does
/// not fit beside the old weapon leaves room as it goes into the hands.
/// Why: BN `item_handling_cost` measures the item with all charges.
/// How: hold one plank splinter, and then ten.
#[test]
fn a_pile_costs_what_its_size_costs() {
    let price = |copies: usize| {
        let mut w = packed(Wave::CURRENT);
        let ids: Vec<u64> = (0..copies).map(|_| carry(&mut w, "splinter")).collect();
        let before = w.elapsed_moves;
        assert!(matches!(
            w.apply(Action::Wield(ids[0])),
            Outcome::Wielded(_)
        ));
        assert_eq!(w.item_units(ids[0]), copies as u32);
        w.elapsed_moves - before
    };
    assert!(price(10) > price(1));
}

/// What: a throw takes one charge off the pile in the hands. A drop puts all
/// of it down, in packs.
/// Why: BN `avatar_action::plthrow` splits one charge off, and drops the
/// item whole.
/// How: throw one of three pieces of meat east, then drop the others.
#[test]
fn a_throw_takes_one_and_a_drop_takes_all() {
    let mut w = packed(Wave::CURRENT);
    let meat = carry(&mut w, "jerky");
    carry(&mut w, "jerky");
    carry(&mut w, "jerky");
    w.apply(Action::Wield(meat));
    let far = Point { x: 8, y: 3 };
    let thrown = w.apply(Action::Throw {
        id: meat,
        target: far,
    });
    assert!(matches!(thrown, Outcome::Thrown), "{thrown:?}");
    assert_eq!(w.item_units(meat), 2);
    assert_eq!(w.weapon_instance(), Some(meat));
    let lying: Vec<_> = w.instances().filter(|it| it.position.is_some()).collect();
    assert_eq!(lying.len(), 1);
    assert_eq!(w.item_units(lying[0].id), 1);
    let mut w = reload(&w);
    let dropped = w.apply(Action::Drop {
        id: meat,
        count: 1,
        position: HERE,
    });
    assert!(matches!(dropped, Outcome::Dropped(_)), "{dropped:?}");
    assert_eq!(w.weapon_instance(), None);
    assert_eq!(w.ground_instances_at(HERE).count(), 2);
    assert!(packs(&w, "jerky").is_empty());
    reload(&w);
}

/// What: the hands take a marked part of a pile of food from the ground, and
/// the rest stays.
/// Why: BN splits the marked charges off before the item goes into the hands.
/// How: ask for two of four pieces, and for more than there are.
#[test]
fn a_marked_part_of_a_pile_of_food_goes_into_the_hands() {
    let mut w = packed(Wave::CURRENT);
    let meat: Vec<u64> = (0..4)
        .map(|_| w.place_single_by_id(SOUTH, "jerky").unwrap())
        .collect();
    assert!(w.wield_materials(meat[0], 5, PickupGear::Wield).is_err());
    let outcome = w.wield_materials(meat[0], 2, PickupGear::Wield).unwrap();
    assert!(matches!(outcome, Outcome::Wielded(_)));
    assert_eq!(packs(&w, "jerky"), [2]);
    assert_eq!(w.ground_instances_at(SOUTH).count(), 2);
    reload(&w);
}

/// What: on Wave 20 (`ITEMS_WIELD_STACK_CHECK`), a non-stackable
/// `count_by_charges` item above `default_charges` is accepted only in the
/// survivor's hands and never on the ground, in cargo, nested, carried, or as
/// a liquid. Waves 11..16 preserve their looser behavior.
/// Why: `ITEMS_WIELD_STACK` previously bypassed all bounds unconditionally.
/// How: mutate serialized snapshots for each placement on Wave 20 and Wave 19
/// and assert restore outcomes match each wave's contract.
#[test]
fn loose_charges_above_pack_size_are_checked_on_wave_17() {
    let try_restore = |wave: Wave, snap: &WorldSnapshot| {
        let mut copy = start(wave);
        copy.restore_snapshot(snap, |_| Ok(room()))
    };
    let assert_bad_charges = |wave: Wave, snap: &WorldSnapshot, label: &str| {
        let err = try_restore(wave, snap).unwrap_err();
        assert!(
            format!("{err:#}").contains("invalid remaining charges"),
            "{label}: unexpected error: {err:#}"
        );
    };

    // Wave 20: held aspirin pile (47 > 20) restores cleanly.
    let mut w = packed(Wave::CURRENT);
    let pills = carry(&mut w, "aspirin");
    let opened = carry(&mut w, "aspirin");
    carry(&mut w, "aspirin");
    w.set_pack_charges(opened, 7);
    assert!(matches!(w.apply(Action::Wield(pills)), Outcome::Wielded(_)));
    let held_snap = w.snapshot().unwrap();
    try_restore(Wave::CURRENT, &held_snap).unwrap();

    // Wave 20 rejects the exact same record when it is not wielded.
    let mut carried_json = serde_json::to_value(&held_snap).unwrap();
    carried_json["inventory"]["weapon"] = serde_json::Value::Null;
    carried_json["inventory"]["attack"] = serde_json::Value::Null;
    let carried_snap: WorldSnapshot = serde_json::from_value(carried_json).unwrap();
    assert_bad_charges(Wave::CURRENT, &carried_snap, "carried");

    // Wave 19 keeps its original looser acceptance for older saves.
    let mut w16 = packed(Wave::of_release("0.226.0").unwrap());
    let p16 = carry(&mut w16, "aspirin");
    let o16 = carry(&mut w16, "aspirin");
    carry(&mut w16, "aspirin");
    w16.set_pack_charges(o16, 7);
    assert!(matches!(w16.apply(Action::Wield(p16)), Outcome::Wielded(_)));
    let mut w16_json = serde_json::to_value(w16.snapshot().unwrap()).unwrap();
    w16_json["inventory"]["weapon"] = serde_json::Value::Null;
    w16_json["inventory"]["attack"] = serde_json::Value::Null;
    w16.items.equip_weapon(None);
    w16_json["item_rules"] = serde_json::json!(w16.item_rules().unwrap());
    let w16_snap: WorldSnapshot = serde_json::from_value(w16_json).unwrap();
    try_restore(Wave::of_release("0.226.0").unwrap(), &w16_snap).unwrap();

    // Wave 20 rejects ground, cargo, and nested non-stackable piles above pack size.
    let mut ground_world = packed(Wave::CURRENT);
    let gp = ground_world.place_single_by_id(SOUTH, "aspirin").unwrap();
    let mut ground_json = serde_json::to_value(ground_world.snapshot().unwrap()).unwrap();
    for rec in ground_json["zones"][0]["ground"].as_array_mut().unwrap() {
        if rec["object"]["id"] == gp {
            rec["loose"] = serde_json::json!(47);
        }
    }
    let ground_snap: WorldSnapshot = serde_json::from_value(ground_json).unwrap();
    assert_bad_charges(Wave::CURRENT, &ground_snap, "ground");

    let mut cargo_json = serde_json::to_value(&held_snap).unwrap();
    let held_rec = cargo_json["inventory"]["carried"]
        .as_array()
        .unwrap()
        .iter()
        .find(|rec| rec["object"]["id"] == pills)
        .cloned()
        .unwrap();
    cargo_json["inventory"]["carried"]
        .as_array_mut()
        .unwrap()
        .retain(|rec| rec["object"]["id"] != pills);
    cargo_json["inventory"]["cargo"] = serde_json::json!([held_rec]);
    cargo_json["inventory"]["weapon"] = serde_json::Value::Null;
    cargo_json["inventory"]["attack"] = serde_json::Value::Null;
    let cargo_snap: WorldSnapshot = serde_json::from_value(cargo_json).unwrap();
    assert_bad_charges(Wave::CURRENT, &cargo_snap, "cargo");

    let mut nested_world = packed(Wave::CURRENT);
    let bag_id = nested_world
        .instances()
        .find(|it| it.kind == kind("duffelbag"))
        .unwrap()
        .id;
    let np = carry(&mut nested_world, "aspirin");
    nested_world.nest(np, bag_id);
    let mut nested_json = serde_json::to_value(nested_world.snapshot().unwrap()).unwrap();
    for rec in nested_json["inventory"]["carried"].as_array_mut().unwrap() {
        if rec["object"]["id"] == bag_id {
            rec["contents"][0]["loose"] = serde_json::json!(47);
        }
    }
    let nested_snap: WorldSnapshot = serde_json::from_value(nested_json).unwrap();
    assert_bad_charges(Wave::CURRENT, &nested_snap, "nested");

    // Wave 20 still allows charge-stackable materials (e.g. paper) off-hand.
    let mut mat_world = packed(Wave::CURRENT);
    let sheet = mat_world.place_single_by_id(SOUTH, "paper").unwrap();
    let mut mat_json = serde_json::to_value(mat_world.snapshot().unwrap()).unwrap();
    for rec in mat_json["zones"][0]["ground"].as_array_mut().unwrap() {
        if rec["object"]["id"] == sheet {
            rec["loose"] = serde_json::json!(50);
        }
    }
    let mat_snap: WorldSnapshot = serde_json::from_value(mat_json).unwrap();
    try_restore(Wave::CURRENT, &mat_snap).unwrap();

    // Wave 20 rejects a liquid item exceeding default_charges even if marked wielded.
    let mut liq_world = packed(Wave::CURRENT);
    let glue = carry(&mut liq_world, "bone_glue");
    let mut liq_json = serde_json::to_value(liq_world.snapshot().unwrap()).unwrap();
    for rec in liq_json["inventory"]["carried"].as_array_mut().unwrap() {
        if rec["object"]["id"] == glue {
            rec["loose"] = serde_json::json!(50);
        }
    }
    liq_json["inventory"]["weapon"] = serde_json::json!(glue);
    let liq_snap: WorldSnapshot = serde_json::from_value(liq_json).unwrap();
    assert_bad_charges(Wave::CURRENT, &liq_snap, "liquid");
}

/// What: drawing a weapon from a holster while holding a pile of aspirin
/// splits the pile back into individual packs on Wave 20.
/// Why: `ITEMS_WIELD_STACK_CHECK` requires unwielded non-stackable piles to
/// be split before saving so reload succeeds cleanly.
/// How: wear a sheath holding a hunting knife, wield three aspirin packs, draw
/// the knife, assert the aspirin splits back to `[7, 20, 20]`, and reload.
#[test]
fn drawing_from_holster_splits_a_held_pile_on_wave_17() {
    let mut w = packed(Wave::CURRENT);
    let sheath = carry(&mut w, "sheath");
    let knife = carry(&mut w, "knife_hunting");
    w.nest(knife, sheath);
    assert!(matches!(
        w.apply(Action::ToggleInstance(sheath)),
        Outcome::Worn(_)
    ));
    let pills = carry(&mut w, "aspirin");
    let opened = carry(&mut w, "aspirin");
    carry(&mut w, "aspirin");
    w.set_pack_charges(opened, 7);
    assert!(matches!(w.apply(Action::Wield(pills)), Outcome::Wielded(_)));
    assert_eq!(packs(&w, "aspirin"), [47]);

    w.draw_holstered(sheath, knife).unwrap();
    assert_eq!(w.weapon_instance(), Some(knife));
    let mut left = packs(&w, "aspirin");
    left.sort_unstable();
    assert_eq!(left, [7, 20, 20]);
    reload(&w);
}
