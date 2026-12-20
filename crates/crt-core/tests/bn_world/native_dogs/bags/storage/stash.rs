//! The native menu checks capacity before it orders the actual transfers.
use super::*;
use crt_core::PetStashChoice as Choice;

fn start(s: &BnSave) -> World<'static> {
    let mut w = storage(s);
    w.enable_native_pet_stash().unwrap();
    w
}

fn reopen(s: &BnSave, w: &World<'_>) -> World<'static> {
    let mut other = start(s);
    other
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(state(w), state(&other));
    other
}

fn pick(w: &World<'_>, kind: &str, count: u16) -> Choice {
    Choice {
        id: held(w, kind),
        count,
    }
}

fn stored_id(slot: PetBagSlot) -> u64 {
    let Stored(id) = slot else {
        panic!("expected a transferred stack")
    };
    id
}

/// Compare measured BN costs and rounded volumes before and after a
/// split, then cross a floor and recover the new id with the original count.
#[test]
fn bandage_split_keeps_the_remainder_and_restores_both_slots() {
    let s = pack(
        &native_column(),
        pet(),
        json!([{"typeid":"bandages","charges":4}]),
        json!([{"typeid":"bandages","charges":3}]),
    );
    let mut w = start(&s);
    let two = pick(&w, "bandages", 2);
    let before = state(&w);
    let p = w.pet_stash_preview(East, &[two]).unwrap();
    assert_eq!((p.weight_mg, p.volume_ml, p.moves), (140_000, 56, 102));
    assert_eq!(state(&w), before);
    assert_eq!(w.stash_pet_items(East, &[two]).unwrap(), p);
    assert_eq!(w.pack_charges(two.id), Some(1));
    assert_eq!(w.count(crt_core::Item::Bandage), 1);
    let bag = w.pet_bag(&w.monsters()[0]).unwrap();
    assert_eq!(bag.contents[0].slot, Native(0));
    assert_eq!((bag.contents[0].count, bag.contents[1].count), (4, 2));
    let id = stored_id(bag.contents[1].slot);
    assert_ne!(id, two.id);
    assert_eq!(w.cargo_item(id).unwrap().count, 2);
    w.travel_native(Down).unwrap();
    let mut w = reopen(&s, &w);
    w.travel_native(Up).unwrap();
    let mut w = reopen(&s, &w);
    assert_eq!(w.interact_pet_bag(East, Take(Stored(id))).unwrap(), 0);
    let w = reopen(&s, &w);
    assert_eq!(w.pack_charges(id), Some(2));
    assert_eq!(w.pack_charges(two.id), Some(1));
    assert_eq!(w.count(crt_core::Item::Bandage), 3);
    assert_eq!(w.pet_bag(&w.monsters()[0]).unwrap().contents.len(), 1);
}

/// A small partial pack must retain its full stack's position in the
/// stable sort. The native mixed transfer costs 439 moves in four slots.
#[test]
fn mixed_items_use_full_stack_order_but_only_charge_for_moved_portions() {
    let s = pack(
        &Files::new(),
        pet(),
        json!([{"typeid":"bandages","charges":2}]),
        json!([
        {"typeid":"rope_6","charges":1},{"typeid":"chocolate","charges":3},
        {"typeid":"rock","charges":1},{"typeid":"9mm","charges":50}]),
    );
    let mut w = start(&s);
    let rope = pick(&w, "rope_6", 1);
    let food = pick(&w, "chocolate", 2);
    let rock = pick(&w, "rock", 1);
    let ammo = pick(&w, "9mm", 7);
    let selection = [rope, food, rock, ammo];
    let items = w.pet_stash_items(East);
    assert_eq!(items[0], rope);
    assert!(items[4..]
        .iter()
        .all(|x| w.instance(x.id).unwrap().equipped));
    let plan = w.pet_stash_preview(East, &selection).unwrap();
    assert_eq!(plan.accepted, [food, rock, ammo, rope]);
    assert!(plan.skipped.is_empty());
    assert_eq!(
        (plan.moves, plan.weight_mg, plan.volume_ml),
        (439, 833_000, 812)
    );
    let time = w.elapsed_cost(439);
    assert_eq!(w.stash_pet_items(East, &selection).unwrap(), plan);
    assert_eq!(w.elapsed_moves(), u64::from(time));
    let mut w = reopen(&s, &w);
    let bag = w.pet_bag(&w.monsters()[0]).unwrap();
    assert_eq!((bag.weight_mg, bag.volume_ml), (1_245_000, 868));
    assert_eq!(
        bag.contents
            .iter()
            .map(|it| (it.kind.as_str(), it.count))
            .collect::<Vec<_>>(),
        [
            ("bandages", 2),
            ("chocolate", 2),
            ("rock", 1),
            ("9mm", 7),
            ("rope_6", 1)
        ]
    );
    assert_eq!(bag.contents[2].slot, Stored(rock.id));
    assert_eq!(bag.contents[4].slot, Stored(rope.id));
    assert_eq!(w.pack_charges(food.id), Some(1));
    assert_eq!(w.pack_charges(ammo.id), Some(43));
    let rounds = stored_id(bag.contents[3].slot);
    assert_ne!(rounds, ammo.id);
    w.interact_pet_bag(East, Dump).unwrap();
    let w = reopen(&s, &w);
    assert_eq!(w.pack_charges(rounds), Some(7));
    assert_eq!(ground(&w, w.player(), "9mm"), [rounds]);
    assert_eq!(ground(&w, w.player(), "rope_6"), [rope.id]);
    assert_eq!(w.pack_charges(ammo.id), Some(43));
}

/// The same 250 ml of free space accepts either one rock or two bandages.
/// Process selections in order and never spend time on the rejected items.
#[test]
fn room_is_reserved_in_selection_order_before_sorting() {
    let s = pack(
        &Files::new(),
        pet(),
        json!(vec![json!({"typeid":"rock","charges":1}); 11]),
        json!([{"typeid":"bandages","charges":3},{"typeid":"rock","charges":1},{"typeid":"rope_6","charges":1}]),
    );
    let mut w = start(&s);
    let rope = pick(&w, "rope_6", 1);
    let rock = pick(&w, "rock", 1);
    let two = pick(&w, "bandages", 2);
    let first = w.pet_stash_preview(East, &[rock, two]).unwrap();
    assert_eq!(first.accepted, [rock]);
    assert_eq!(first.skipped, [two]);
    assert_eq!((first.volume_ml, first.moves), (250, 112));
    assert!(w.stash_pet_items(East, &[rope]).is_err());
    let p = w.stash_pet_items(East, &[rope, two, rock]).unwrap();
    assert_eq!(p.accepted, [two]);
    assert_eq!(p.skipped, [rope, rock]);
    assert_eq!(p.moves, 102);
    let w = reopen(&s, &w);
    assert_eq!(w.pet_bag(&w.monsters()[0]).unwrap().volume_ml, 2806);
    assert_eq!(held(&w, "rock"), rock.id);
    assert_eq!(held(&w, "rope_6"), rope.id);
}

/// Dropping an old food pack into two owners must not reset the food clock.
/// Retrieve the new portion after a save and compare both expiry times.
#[test]
fn split_food_keeps_its_imported_rot_across_a_save() {
    let s = pack(
        &Files::new(),
        pet(),
        json!([]),
        json!([{"typeid":"cheese","charges":8,"rot":10800}]),
    );
    let mut w = start(&s);
    let choice = pick(&w, "cheese", 3);
    assert_eq!(w.food(choice.id).unwrap().age_seconds, 10800);
    w.stash_pet_items(East, &[choice]).unwrap();
    let mut w = reopen(&s, &w);
    let id = stored_id(w.pet_bag(&w.monsters()[0]).unwrap().contents[0].slot);
    w.advance_time(1100).unwrap();
    w.interact_pet_bag(East, Take(Stored(id))).unwrap();
    let w = reopen(&s, &w);
    let left = w.food(choice.id).unwrap();
    let given = w.food(id).unwrap();
    assert_eq!((left.portions, given.portions), (5, 3));
    assert_eq!(left.age_seconds, given.age_seconds);
    assert!(given.age_seconds >= 10811);
}

/// A saved selection is bound to live physical items, its campaign rules
/// and its destination. An invalid last row must not commit the first row.
#[test]
fn stale_selections_and_incompatible_rules_are_atomic() {
    let s = pack(
        &Files::new(),
        pet(),
        json!([]),
        json!([{"typeid":"bandages","charges":3},{"typeid":"rock","charges":1}]),
    );
    let mut old = storage(&s);
    let mut w = start(&s);
    let rock = pick(&w, "rock", 1);
    let two = pick(&w, "bandages", 2);
    assert!(old.pet_stash_items(East).is_empty());
    assert!(old.stash_pet_items(East, &[rock]).is_err());
    assert!(old
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    assert!(w
        .restore_snapshot(&old.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    let before = state(&w);
    assert!(w.enable_native_pet_stash().is_err());
    assert!(w.stash_pet_items(South, &[rock]).is_err());
    assert!(w.pet_stash_preview(East, &[]).unwrap().accepted.is_empty());
    assert!(w.stash_pet_items(East, &[]).is_err());
    for bad in [
        rock,
        Choice { count: 0, ..two },
        Choice { count: 4, ..two },
        Choice {
            id: u64::MAX,
            count: 1,
        },
    ] {
        assert!(w.pet_stash_preview(East, &[rock, bad]).is_err());
        assert!(w.stash_pet_items(East, &[rock, bad]).is_err());
        assert_eq!(state(&w), before);
    }
    w.stash_pet_items(East, &[rock]).unwrap();
    let now = state(&w);
    assert!(w.stash_pet_items(East, &[two, rock]).is_err());
    assert_eq!(state(&w), now);
}

/// An overweight tool is still selectable, but cannot displace the
/// smaller portion following it or exhaust the animal's separate limit.
#[test]
fn mass_and_volume_are_checked_independently_for_every_selection() {
    let mut rabbit = pet();
    rabbit["typeid"] = json!("mon_rabbit");
    rabbit["hp"] = json!(1);
    let s = pack(
        &Files::new(),
        rabbit,
        json!([]),
        json!([{"typeid":"hammer"},{"typeid":"9mm","charges":50}]),
    );
    let w = start(&s);
    let tool = pick(&w, "hammer", 1);
    let ammo = pick(&w, "9mm", 1);
    assert!(w.pet_stash_items(East).contains(&tool));
    let bag = w.pet_bag(&w.monsters()[0]).unwrap();
    assert!(bag.capacity_mg >= bag.weight_mg + 7000);
    let plan = w.pet_stash_preview(East, &[tool, ammo]).unwrap();
    assert_eq!(plan.skipped, [tool]);
    assert_eq!(plan.accepted, [ammo]);
    assert_eq!((plan.weight_mg, plan.volume_ml), (7000, 5));
}

/// The wielded weapon goes first at zero cost. The rock fits inside the
/// selected waist pack, so only the cost of removing the pack remains.
#[test]
fn removing_worn_storage_takes_its_selected_contents_for_free() {
    let f = Files::new();
    let mut dog = pet();
    dog["storage_item"] = json!({"typeid":"fanny"});
    actors(&f, json!([dog]));
    edit_native(&f, "test.sav", |j| {
        j["player"]["worn"] = json!([{"typeid":"backpack"},{"typeid":"fanny"}]);
        j["player"]["weapon"] = json!({"typeid":"knife_combat"});
        j["player"]["inv"] = json!([{"typeid":"rock","charges":1}]);
    });
    let s = f.load().unwrap();
    let mut w = start(&s);
    let rock = pick(&w, "rock", 1);
    let pack = pick(&w, "fanny", 1);
    let knife = pick(&w, "knife_combat", 1);
    assert_eq!(w.weapon_instance(), Some(knife.id));
    assert!(w.worn_armor_ids().any(|id| id == pack.id));
    let accepted = w.stash_pet_items(East, &[rock, pack, knife]).unwrap();
    assert_eq!(accepted.accepted, [knife, pack, rock]);
    assert_eq!(accepted.moves, 250);
    let w = reopen(&s, &w);
    assert_eq!(w.weapon_instance(), None);
    assert!(!w.worn_armor_ids().any(|id| id == pack.id));
    assert_eq!(w.worn_armor_ids().count(), 1);
    assert_eq!(
        w.pet_bag(&w.monsters()[0])
            .unwrap()
            .contents
            .iter()
            .map(|it| it.slot)
            .collect::<Vec<_>>(),
        [Stored(knife.id), Stored(pack.id), Stored(rock.id)]
    );
}
