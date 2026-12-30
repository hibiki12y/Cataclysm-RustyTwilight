//! Holding a thing that is no weapon: food, medicine, books and clothes.
use super::*;
use crate::{
    catalog::checkout::data, Action, Calendar, Cell, Map, PickupGear, Wave, WorldSnapshot,
};

const HERE: Point = Point { x: 2, y: 1 };
const EAST: Point = Point { x: 3, y: 1 };

fn room() -> World<'static> {
    let floor = Cell {
        terrain: data().terrain("t_floor").unwrap(),
        furniture: None,
    };
    World::new(Map::from_cells(data(), 5, 3, vec![floor; 15]), HERE).unwrap()
}

fn start(wave: Wave) -> World<'static> {
    let mut w = room();
    w.enable_wave(wave).unwrap();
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
    w
}

fn old() -> Wave {
    Wave::of_release("0.210.0").unwrap()
}

fn kind(id: &str) -> Item {
    data().item_kind(id).unwrap()
}

fn carry(w: &mut World<'_>, id: &str) -> u64 {
    w.give_starting_item(kind(id)).unwrap()
}

/// The outcome of an action and the moves that it took.
fn timed(w: &mut World<'_>, action: Action) -> (Outcome, u64) {
    let before = w.elapsed_moves;
    let outcome = w.apply(action);
    (outcome, u64::from(w.elapsed_moves - before))
}

/// Save, load and save again: both saves must be the same.
fn reload(w: &World<'_>, wave: Wave) -> World<'static> {
    let saved = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    let mut copy = start(wave);
    let parsed: WorldSnapshot = serde_json::from_slice(&saved).unwrap();
    copy.restore_snapshot(&parsed, |_| Ok(room())).unwrap();
    assert_eq!(
        saved,
        serde_json::to_vec(&copy.snapshot().unwrap()).unwrap()
    );
    copy
}

/// What: the hands take food, medicine, a book, a bottle, a stone and a
/// garment, a save keeps them there, and they go back into the bag.
/// Why: BN `Character::can_wield` refuses only liquids. A game of 0.210.0
/// must refuse them still, or its record ends elsewhere.
/// How: take each thing in hand, load the save and put the thing away.
#[test]
fn the_hands_take_what_is_no_weapon() {
    let things = [
        "sandwich_t",
        "aspirin",
        "textbook_business",
        "bottle_plastic",
        "rock",
        "jacket_leather",
        "bandages",
    ];
    for id in things {
        let mut w = start(Wave::CURRENT);
        let it = carry(&mut w, id);
        let item = kind(id);
        assert!(w.weapon_stats(item).is_none(), "{id} is no weapon");
        assert_eq!(w.apply(Action::Wield(it)), Outcome::Wielded(item), "{id}");
        let mut w = reload(&w, Wave::CURRENT);
        assert_eq!(w.weapon_instance(), Some(it), "{id}");
        assert!(w.equipped_weapon_stats().is_some(), "{id}");
        assert_eq!(w.apply(Action::Wield(it)), Outcome::Stowed(item), "{id}");
        assert_eq!(w.weapon_instance(), None, "{id}");

        let mut w = start(old());
        let it = carry(&mut w, id);
        w.apply(Action::ToggleInstance(it));
        assert_eq!(w.weapon_instance(), None, "{id}");
    }
}

/// What: every solid thing of the data has the figures of a blow, and no
/// liquid has.
/// Why: 189 kinds weigh nothing or too much for `WeaponStats::melee`. One of
/// them in the hands must not end the game.
/// How: ask for the figures of each definition.
#[test]
fn every_solid_kind_can_be_held() {
    let (new, old) = (start(Wave::CURRENT), start(old()));
    for def in data().item_definitions() {
        let item = kind(&def.id);
        let held = !def.liquid && !new.needs_container(item);
        assert!(
            new.grip_stats(item).is_some() == held || new.weapon_stats(item).is_some(),
            "{}",
            def.id
        );
        assert_eq!(old.grip_stats(item), old.weapon_stats(item), "{}", def.id);
    }
}

/// What: taking a thing in hand and putting it away costs the moves of its
/// size, and a change of things costs both.
/// Why: BN `avatar::wield` pays `item_handling_cost` for what it puts away
/// and then for what it takes. CRT asked one second for all.
/// How: compare each action with the price of the things in it.
#[test]
fn hands_pay_for_what_they_move() {
    let mut w = start(Wave::CURRENT);
    let book = carry(&mut w, "textbook_business");
    let rock = carry(&mut w, "rock");
    let price = |w: &World<'_>, id| u64::from(w.handling_cost(id).unwrap());
    let (book_price, rock_price) = (price(&w, book), price(&w, rock));
    assert_ne!(book_price, rock_price);
    let took = timed(&mut w, Action::Wield(book));
    assert_eq!(
        took,
        (Outcome::Wielded(kind("textbook_business")), book_price)
    );
    let changed = timed(&mut w, Action::ToggleInstance(rock));
    assert_eq!(changed.1, book_price + rock_price);
    assert_eq!(timed(&mut w, Action::ToggleInstance(rock)).1, rock_price);

    let mut w = start(old());
    let bat = carry(&mut w, "bat");
    assert_eq!(timed(&mut w, Action::ToggleInstance(bat)).1, 100);
}

/// What: `e` puts a jacket on, `w` takes it off the body into the hands, and
/// `W` puts it on again.
/// Why: the hands can hold a garment now, but the old key must still wear it.
/// How: follow one jacket through the three actions.
#[test]
fn a_garment_goes_from_the_body_to_the_hands_and_back() {
    let mut w = start(Wave::CURRENT);
    let jacket = carry(&mut w, "jacket_leather");
    let item = kind("jacket_leather");
    let worn = |w: &World<'_>| w.worn_armor_ids().any(|id| id == jacket);
    assert_eq!(w.apply(Action::Wear(jacket)), Outcome::Blocked);
    assert_eq!(w.apply(Action::ToggleInstance(jacket)), Outcome::Worn(item));
    assert_eq!(w.apply(Action::Wield(jacket)), Outcome::Wielded(item));
    assert!(!worn(&w));
    assert_eq!(w.weapon_instance(), Some(jacket));
    assert_eq!(w.apply(Action::Wear(jacket)), Outcome::Worn(item));
    assert!(worn(&w));
    assert_eq!(w.weapon_instance(), None);
}

/// What: a thing for two hands stays in the bag while a shield is worn.
/// Why: BN `can_wield` checks `is_two_handed` for every item, not only for
/// weapons.
/// How: ask for a full drum with and without a shield on the arm.
#[test]
fn a_shield_leaves_no_hands_for_a_big_thing() {
    let mut w = start(Wave::CURRENT);
    let big = data()
        .item_definitions()
        .find(|def| {
            !def.liquid
                && def.flags.contains("ALWAYS_TWOHAND")
                && w.weapon_stats(kind(&def.id)).is_none()
                && def.weight_mg < 5_000_000
                && def.volume_ml < 2_000
        })
        .map(|def| def.id.clone());
    let big = big.unwrap();
    let it = carry(&mut w, &big);
    assert!(matches!(w.wield_change(it), Outcome::Wielded(_)), "{big}");
    let shield = carry(&mut w, "shield_wooden");
    assert!(matches!(
        w.apply(Action::ToggleInstance(shield)),
        Outcome::Worn(_)
    ));
    assert_eq!(w.wield_change(it), Outcome::HandsBusy, "{big}");
}

/// What: the hands are empty after the last bite and after the last bandage.
/// Why: the bag never held what it lost this way, so nothing emptied the
/// hands, and the world kept a weapon that is gone.
/// How: eat a held sandwich, and bind a wound with a held bandage.
#[test]
fn the_last_unit_leaves_the_hands_empty() {
    let mut w = start(Wave::CURRENT);
    let food = carry(&mut w, "sandwich_t");
    w.apply(Action::Wield(food));
    w.items.portions.insert(food, 1);
    let ate = w.apply(Action::ConsumeAnyway(food));
    assert_eq!(ate, Outcome::Consumed(kind("sandwich_t")));
    assert!(w.instance(food).is_none());
    assert_eq!(w.weapon_instance(), None);
    reload(&w, Wave::CURRENT);

    let mut w = start(Wave::CURRENT);
    let bandage = carry(&mut w, "bandages");
    w.apply(Action::Wield(bandage));
    assert_eq!(w.weapon_instance(), Some(bandage));
    assert!(w.in_bag_or_hand(&w.instance(bandage).unwrap()));
    w.items.consume_one(bandage);
    assert_eq!(w.weapon_instance(), None);
}

/// What: a full bag does not keep the hands from a thing on the ground.
/// Why: BN `avatar::wield` never asks the bag.
/// How: lay a drum beside a survivor without storage and take it in hand.
#[test]
fn empty_hands_take_what_the_bag_has_no_room_for() {
    let mut w = start(Wave::CURRENT);
    w.set_manual_pickup(true);
    let drum = w.place_single_by_id(EAST, "55gal_drum").unwrap();
    assert!(!matches!(w.pickup_preview(drum), Outcome::PickedUp(_)));
    assert!(matches!(w.wield_check(drum), Some(Ok(_))));
    let took = w.apply(Action::EquipPickup(drum, PickupGear::Wield));
    assert_eq!(took, Outcome::Wielded(kind("55gal_drum")));
    assert_eq!(w.weapon_instance(), Some(drum));
}

/// What: the bashing skill makes a blow with a book and with a bat harder.
/// Why: BN `roll_bash_damage` uses the skill for any armed blow. CRT used it
/// only for the few weapons that have a list of attacks.
/// How: compare the weapon of the blow for a trained and an untrained hand,
/// and with a game of 0.210.0.
#[test]
fn skill_counts_for_every_blow() {
    for (wave, counts) in [(Wave::CURRENT, true), (old(), false)] {
        for id in ["textbook_business", "bat"] {
            let mut w = start(wave);
            let item = kind(id);
            assert_eq!(w.blow_skill(item), 0);
            let survivor = crate::Survivor::new(data());
            let mut profile = crate::character::CharacterProfile::valley(survivor, 0);
            profile.skills.insert("bashing".into(), 5);
            w.enable_training(&profile).unwrap();
            assert_eq!(w.blow_skill(item) == 5, counts, "{id}");
        }
    }
}

/// What: a book that a blow has marked keeps the mark in the bag and in a
/// save, and it looks no different from others before that.
/// Why: a book wears like a weapon only in the hands. The save must still
/// accept its damage after it is put away.
/// How: mark a held book, put it away, load the save and read its state.
#[test]
fn a_marked_book_keeps_its_mark_in_the_bag() {
    let mut w = start(Wave::CURRENT);
    let book = carry(&mut w, "textbook_business");
    assert!(w.weapon_condition(book).is_none());
    w.apply(Action::Wield(book));
    assert_eq!(w.weapon_condition(book).unwrap().damage, 0);
    assert_eq!(w.damage_weapon(book), Some(false));
    w.apply(Action::Wield(book));
    assert_eq!(w.weapon_instance(), None);
    let w = reload(&w, Wave::CURRENT);
    assert_eq!(w.weapon_condition(book).unwrap().damage, 1);
}
