//! Taking a thing from the ground or from cargo straight into the hands,
//! onto the body or into use.
use super::*;
use crate::{
    catalog::checkout::data, Action, Calendar, Cell, Direction, Map, PickupGear, Wave,
    WorldSnapshot,
};

const HERE: Point = Point { x: 4, y: 3 };
const SOUTH: Point = Point { x: 4, y: 4 };
const EAST: Point = Point { x: 5, y: 3 };
const FAR: Point = Point { x: 7, y: 3 };

fn room() -> World<'static> {
    let floor = Cell {
        terrain: data().terrain("t_floor").unwrap(),
        furniture: None,
    };
    World::new(Map::from_cells(data(), 10, 7, vec![floor; 70]), HERE).unwrap()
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

fn old() -> Wave {
    Wave::of_release("0.210.0").unwrap()
}

fn kind(id: &str) -> Item {
    data().item_kind(id).unwrap()
}

fn carry(w: &mut World<'_>, id: &str) -> u64 {
    w.give_starting_item(kind(id)).unwrap()
}

fn cart(w: &mut World<'_>, at: Point) -> u32 {
    w.spawn_vehicle("shopping_cart", at, Direction::East, 0)
        .unwrap()
}

/// Put a new thing into the hold of a cart.
fn load(w: &mut World<'_>, vehicle: u32, id: &str) -> u64 {
    let it = w.place_single_by_id(SOUTH, id).unwrap();
    let part = w.cargo_holds(vehicle)[0].part;
    w.store_cargo(it).unwrap();
    w.list_in_hold(it, vehicle, part);
    it
}

/// The outcome of an action and the moves that it took.
fn timed(w: &mut World<'_>, action: Action) -> (Outcome, u64) {
    let before = w.elapsed_moves;
    let outcome = w.apply(action);
    (outcome, w.elapsed_moves - before)
}

/// Save, load and save again: both saves must be the same.
fn reload(w: &World<'_>) -> World<'static> {
    let saved = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    let mut copy = start(Wave::CURRENT);
    copy.set_manual_pickup(w.manual_pickup);
    let parsed: WorldSnapshot = serde_json::from_slice(&saved).unwrap();
    copy.restore_snapshot(&parsed, |_| Ok(room())).unwrap();
    let again = serde_json::to_vec(&copy.snapshot().unwrap()).unwrap();
    assert!(saved == again, "a save changes when it is opened");
    copy
}

/// What: a thing on the ground and one in a cart come into the hands for the
/// price that the same thing in the bag has, with the old weapon put away.
/// Why: BN `avatar::wield` pays only `item_handling_cost`. CRT asked a second
/// for the pickup as well, and did not see the cart.
/// How: take a book from each place, first with empty hands and then with a
/// stone in them, and compare the moves. A save opens again.
#[test]
fn the_hands_take_from_ground_and_cargo_at_one_price() {
    for armed in [false, true] {
        let mut prices = Vec::new();
        for place in ["bag", "ground", "cargo"] {
            let mut w = start(Wave::CURRENT);
            let vehicle = cart(&mut w, EAST);
            let rock = carry(&mut w, "rock");
            let (book, action) = match place {
                "bag" => {
                    let id = carry(&mut w, "textbook_business");
                    (id, Action::Wield(id))
                }
                "ground" => {
                    let id = w.place_single_by_id(SOUTH, "textbook_business").unwrap();
                    (id, Action::EquipPickup(id, PickupGear::Hold))
                }
                _ => {
                    let id = load(&mut w, vehicle, "textbook_business");
                    (id, Action::EquipPickup(id, PickupGear::Hold))
                }
            };
            if armed {
                w.apply(Action::Wield(rock));
            }
            let (outcome, moves) = timed(&mut w, action);
            assert_eq!(outcome, Outcome::Wielded(kind("textbook_business")));
            assert_eq!(w.weapon_instance(), Some(book), "{place}");
            assert_eq!(w.instance(rock).unwrap().position, None, "{place}");
            assert!(w.cargo_in_reach().is_empty(), "{place}");
            assert_eq!(reload(&w).weapon_instance(), Some(book), "{place}");
            prices.push(moves);
        }
        assert!(prices[0] > 0);
        assert_eq!(prices, [prices[0]; 3], "armed: {armed}");
    }
}

/// What: a thing that is about to be used comes into the bag without moves.
/// Why: BN `avatar_action::use_item` gives the moves of `item::obtain` back.
/// How: take a flashlight from the ground and from a cart, compare the clock,
/// and look for the thing in the bag of the opened save.
#[test]
fn a_use_takes_no_time_to_pick_up() {
    let mut w = start(Wave::CURRENT);
    let vehicle = cart(&mut w, EAST);
    let ground = w.place_single_by_id(SOUTH, "flashlight").unwrap();
    let cargo = load(&mut w, vehicle, "flashlight");
    for id in [ground, cargo] {
        let taken = timed(&mut w, Action::EquipPickup(id, PickupGear::Use));
        assert_eq!(taken, (Outcome::PickedUp(kind("flashlight")), 0));
        let copy = reload(&w);
        assert_eq!(copy.instance(id).unwrap().position, None);
        assert_eq!(copy.weapon_instance(), None);
    }
    assert!(w.vehicles().next().unwrap().cargo.is_empty());
}

/// What: a garment goes on and a weapon comes into the hands from the pickup
/// list although the bag has room for them, from the ground and from a cart.
/// Why: BN `pick_one_up` does this in one step for `W` and `w`. CRT allowed it
/// only as an answer to a full bag.
/// How: ask for each and look at the body, the hands and the bag. BN asks 100
/// moves and then the price of the garment or of the old weapon.
#[test]
fn the_pickup_list_reaches_body_and_hands() {
    for from_cart in [false, true] {
        let mut w = start(Wave::CURRENT);
        let vehicle = cart(&mut w, EAST);
        let lay = |w: &mut World<'_>, id| {
            if from_cart {
                load(w, vehicle, id)
            } else {
                w.place_single_by_id(SOUTH, id).unwrap()
            }
        };
        let hat = lay(&mut w, "hat_ball");
        let knife = lay(&mut w, "knife_hunting");
        let axe = lay(&mut w, "ax");
        let (worn, moves) = timed(&mut w, Action::EquipPickup(hat, PickupGear::Wear));
        assert_eq!(worn, Outcome::Worn(kind("hat_ball")));
        assert!(moves > 100 && w.worn_armor_ids().any(|id| id == hat));
        let held = timed(&mut w, Action::EquipPickup(knife, PickupGear::Wield));
        assert_eq!(held, (Outcome::Wielded(kind("knife_hunting")), 100));
        let store = u64::from(w.handling_cost(knife).unwrap());
        let held = timed(&mut w, Action::EquipPickup(axe, PickupGear::StowAndWield));
        assert_eq!(held, (Outcome::Wielded(kind("ax")), 100 + store));
        assert_eq!(w.weapon_instance(), Some(axe));
        let knife = w.instance(knife).unwrap();
        assert!(!knife.equipped && knife.position.is_none());
        reload(&w);
    }
}

/// What: `a` and `w` see the cargo of a cart beside the survivor, but not that
/// of a cart farther off or of one that rolls.
/// Why: BN fills both lists from the squares within one step. A thing out of
/// reach must stay unknown.
/// How: ask for the uses and for the hands with the same cargo in three carts.
#[test]
fn only_cargo_in_reach_is_listed() {
    for (at, speed, seen) in [(EAST, 0, true), (FAR, 0, false), (EAST, 100, false)] {
        let mut w = start(Wave::CURRENT);
        let vehicle = cart(&mut w, at);
        let id = load(&mut w, vehicle, "flashlight");
        w.vehicle_mut(vehicle).speed = speed;
        let listed = w.ground_uses().iter().any(|it| it.item == id);
        assert_eq!(listed, seen, "use at {at:?} with speed {speed}");
        let hands = w.wield_check(id);
        assert_eq!(hands, seen.then_some(Ok(())), "hands at {at:?}");
        assert_eq!(w.reach_square(id).is_some(), seen);
        if !seen {
            for gear in [PickupGear::Hold, PickupGear::Use, PickupGear::Wield] {
                let refused = timed(&mut w, Action::EquipPickup(id, gear));
                assert_eq!(refused, (Outcome::Blocked, 0));
            }
        }
        assert!(w.cargo_item(id).is_some());
    }
}

/// What: a thing that the bag has no room for stays in the cart and costs no
/// moves while the hands are full. Empty hands take a weapon for its use, free.
/// Why: a refusal must not leave cargo on the ground, and BN `item::obtain`
/// always takes the thing.
/// How: load a cart with a spear, larger than the pockets, and ask with
/// a stone in the hands and without it.
#[test]
fn a_refused_pickup_leaves_the_cargo() {
    for busy in [true, false] {
        let mut w = start(Wave::CURRENT);
        w.set_manual_pickup(true);
        if busy {
            let rock = carry(&mut w, "rock");
            assert_eq!(w.apply(Action::Wield(rock)), Outcome::Wielded(kind("rock")));
        }
        let vehicle = cart(&mut w, EAST);
        let spear = load(&mut w, vehicle, "spear_wood");
        let took = timed(&mut w, Action::EquipPickup(spear, PickupGear::Use));
        if busy {
            assert_eq!(took, (Outcome::NoStorage, 0));
            assert_eq!(w.vehicles().next().unwrap().cargo, [spear]);
            assert!(w.ground_instances_at(HERE).next().is_none());
        } else {
            assert_eq!(took, (Outcome::Wielded(kind("spear_wood")), 0));
            assert!(w.cargo_item(spear).is_none());
        }
    }
}

/// What: cargo of a vehicle that belongs to others asks before it is taken.
/// Why: CRT asks before each theft from the ground. Cargo must not be a way
/// around the question.
/// How: claim a cart, ask for its cargo without and with consent.
#[test]
fn cargo_of_others_asks_first() {
    for gear in [PickupGear::Hold, PickupGear::Use, PickupGear::Wield] {
        let mut w = start(Wave::CURRENT);
        let vehicle = cart(&mut w, EAST);
        let id = load(&mut w, vehicle, "flashlight");
        w.set_vehicle_owner(vehicle, Some("free_merchants"))
            .unwrap();
        let action = Action::EquipPickup(id, gear);
        assert_eq!(w.theft_question(action), Some("free_merchants"));
        assert_eq!(timed(&mut w, action), (Outcome::Blocked, 0));
        assert!(w.cargo_item(id).is_some());
        w.allow_theft();
        w.apply(action);
        assert_eq!(w.instance(id).unwrap().position, None);
    }
}

/// What: a game of 0.210.0 refuses each of these commands and lists no cargo.
/// Why: its record has two commands, and must end at the same place.
/// How: ask for each with room in the bag.
#[test]
fn older_games_pick_up_first() {
    let mut w = start(old());
    let vehicle = cart(&mut w, EAST);
    let cargo = load(&mut w, vehicle, "flashlight");
    let ground = w.place_single_by_id(SOUTH, "flashlight").unwrap();
    let hat = w.place_single_by_id(SOUTH, "hat_ball").unwrap();
    assert!(w.cargo_in_reach().is_empty() && w.wield_check(cargo).is_none());
    for (id, gear) in [
        (cargo, PickupGear::Hold),
        (ground, PickupGear::Hold),
        (ground, PickupGear::Use),
        (ground, PickupGear::Wield),
        (hat, PickupGear::Wear),
    ] {
        let refused = timed(&mut w, Action::EquipPickup(id, gear));
        assert_eq!(refused, (Outcome::Blocked, 0), "{gear:?}");
    }
}

/// What: a worn bag goes into the hands although the other pockets cannot
/// hold its load. What does not fit falls, and nothing is lost. An old game
/// refuses.
/// Why: BN `avatar::wield` never asks for this room, and
/// `drop_invalid_inventory` lets the rest tumble.
/// How: wear a duffel bag, fill it with stones, take it in hand and count
/// the stones in the bag and on the floor.
#[test]
fn the_load_of_a_bag_falls_when_the_hands_take_it() {
    for (wave, falls) in [
        (Wave::CURRENT, true),
        (Wave::of_release("0.213.0").unwrap(), false),
    ] {
        let mut w = start(wave);
        w.set_manual_pickup(true);
        let bag = carry(&mut w, "duffelbag");
        assert!(matches!(
            w.apply(Action::ToggleInstance(bag)),
            Outcome::Worn(_)
        ));
        for _ in 0..12 {
            let stone = w.place_single_by_id(SOUTH, "rock").unwrap();
            let stone = w.instance(stone).unwrap();
            w.collect(stone);
        }
        let weight = w.load().weight_mg;
        let (outcome, _) = timed(&mut w, Action::Wield(bag));
        if !falls {
            assert_eq!(outcome, Outcome::NoStorage);
            assert_eq!(w.weapon_instance(), None);
            continue;
        }
        assert!(matches!(outcome, Outcome::Wielded(_)), "{outcome:?}");
        let load = w.load();
        assert!(load.volume_ml <= load.storage_ml, "{load:?}");
        assert!(load.weight_mg < weight, "{load:?}");
        let lying = w.ground_instances_at(HERE).count();
        assert!(lying > 0);
        let stones = w.instances().filter(|it| it.kind == kind("rock")).count();
        assert_eq!(stones, 12);
        assert!(w.has_news(&crate::WorldNews::Tumbled));
        w.take_news();
        reload(&w);
    }
}

/// What: the hands draw from a holster that lies in reach, and the holster
/// stays there. A holster out of reach and an old game give nothing.
/// Why: BN `avatar_action::wield` offers this before it takes the holster,
/// and `invoke_item` does not pick it up.
/// How: put a pistol into a holster, lay it to the south and draw.
#[test]
fn a_holster_on_the_ground_gives_its_weapon() {
    let released = Wave::of_release("0.213.0").unwrap();
    for (wave, at, gives) in [
        (Wave::CURRENT, SOUTH, true),
        (Wave::CURRENT, FAR, false),
        (released, SOUTH, false),
    ] {
        let mut w = start(wave);
        let holster = carry(&mut w, "holster");
        let gun = carry(&mut w, "glock_19");
        w.holster_item(holster, gun).unwrap();
        assert_eq!(w.offered_draw(holster).map(|it| it.id), Some(gun));
        w.items.move_batch_to(holster, Some(at));
        let kind = w.instance(holster).unwrap().kind;
        w.items.quantities.get_mut(&kind).unwrap().carried -= 1;
        assert_eq!(w.offered_draw(holster).is_some(), gives);
        assert_eq!(w.draw_holstered(holster, gun).is_ok(), gives);
        if gives {
            assert_eq!(w.weapon_instance(), Some(gun));
            assert_eq!(w.instance(holster).unwrap().position, Some(SOUTH));
            assert!(w.offered_draw(holster).is_none());
            reload(&w);
        }
    }
}

/// What: a recipe takes the loose rags first and then those that it still
/// needs from the pile in the hands. The rest stays held.
/// Why: BN `Character::crafting_inventory` adds `primary_weapon`, and
/// `use_charges` takes a part of a pile.
/// How: hold five rags, lay two beside, use four and then the last three.
#[test]
fn a_recipe_takes_a_part_of_the_pile_in_the_hands() {
    use crate::crafting::{Component, Requirements};
    let mut w = start(Wave::CURRENT);
    let needs = |count| Requirements {
        components: vec![vec![Component {
            id: "rag".into(),
            count,
            recoverable: true,
        }]],
        ..Default::default()
    };
    let recipes = data().recipe_catalog().unwrap();
    w.place_item_by_id(SOUTH, "rag", 5).unwrap();
    let held = w.ground_instances_at(SOUTH).next().unwrap().id;
    assert!(matches!(
        w.apply(Action::EquipPickup(held, PickupGear::Hold)),
        Outcome::Wielded(_)
    ));
    assert_eq!(w.item_units(held), 5);
    let weight = w.load().weight_mg;
    w.place_item_by_id(SOUTH, "rag", 2).unwrap();
    assert!(w.consume_requirements(recipes, &needs(8), 1).is_err());
    w.consume_requirements(recipes, &needs(4), 1).unwrap();
    assert_eq!(w.weapon_instance(), Some(held));
    assert_eq!(w.item_units(held), 3);
    assert_eq!(w.load().weight_mg, weight * 3 / 5);
    assert_eq!(w.ground_instances_at(SOUTH).count(), 0);
    reload(&w);
    w.consume_requirements(recipes, &needs(3), 1).unwrap();
    assert_eq!(w.weapon_instance(), None);
    assert_eq!(w.load().weight_mg, 0);
    reload(&w);
}
