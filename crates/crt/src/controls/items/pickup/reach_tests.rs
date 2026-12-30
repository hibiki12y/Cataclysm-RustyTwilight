//! `a`, `w` and the pickup list with things that go straight from the floor
//! or from a cart into use, into the hands or onto the body.
use super::{
    tests::{action, cart_with, empty_tiles, key, sheet},
    *,
};
use crate::{
    client::{
        tests::{assert_same, shelter, Table},
        Input,
    },
    controls::gear_testing::{give, reload},
    view::Language,
};

/// This thing on the floor beside the survivor, or in a cart there.
fn beside(name: &str, in_cart: bool) -> (Session<'static>, u64) {
    if in_cart {
        let (game, _, id, _) = cart_with(name);
        return (game, id);
    }
    let mut game = shelter();
    let at = empty_tiles(&game)[0];
    let id = game.mission.world.place_single_by_id(at, name).unwrap();
    (game, id)
}

/// Take a new thing from the floor in hand, before the game goes on.
fn hold(game: &mut Session<'static>, name: &str) -> u64 {
    let at = empty_tiles(game)[0];
    let world = &mut game.mission.world;
    let id = world.place_single_by_id(at, name).unwrap();
    let held = world.apply(Action::EquipPickup(id, PickupGear::Hold));
    assert!(matches!(held, Outcome::Wielded(_)), "{held:?}");
    id
}

/// Choose the thing in a list of the main menu.
fn choose(desk: &mut Table, game: &mut Session<'static>, list: &str, id: u64) {
    desk.done(action(list), game);
    game.menu.id = Some(id);
    assert!(game.line_of(id).is_ok(), "{list} #{id}");
    desk.press(Input::Enter, game);
}

/// Open the pickup list for everything near and point at the thing.
fn point_at(desk: &mut Table, game: &mut Session<'static>, id: u64) {
    desk.done(action("pickup_all"), game);
    game.menu.id = Some(id);
}

/// Play the commands after `begun` in the loaded start of the game.
fn plays_back(mut copy: Session<'static>, game: &Session<'static>, begun: usize, what: &str) {
    copy.replay(&game.commands()[begun..]).unwrap();
    assert_same(game, &copy, what);
    assert_same(game, &reload(game), what);
}

/// What: `w` lists a thing in a cart as cargo and takes it in hand with one
/// command, and one from the floor in the same way.
/// Why: BN `inv_for_unequipped` looks at vehicles within one square. The list
/// of CRT ended at the floor.
/// How: read the row, choose it, and play the record back.
#[test]
fn the_wield_list_takes_from_floor_and_cart() {
    for in_cart in [false, true] {
        let (mut game, id) = beside("knife_hunting", in_cart);
        let (copy, begun) = (reload(&game), game.commands().len());
        let mut desk = Table::new(&game);
        desk.done(action("wield"), &mut game);
        for language in [Language::Ko, Language::En] {
            let sheet = sheet(&game, &desk, language);
            let rows = sheet["rows"].as_array().unwrap();
            let named = id.to_string();
            let row = rows.iter().find(|row| row["id"] == named.as_str());
            let row = row.expect("the knife is listed");
            assert_eq!(row["source"], if in_cart { "cargo" } else { "ground" });
            assert!(row["denial"].is_null(), "{row}");
        }
        game.menu.id = Some(id);
        assert_same(&game, &reload(&game), "the open list");
        desk.press(Input::Enter, &mut game);
        assert_eq!(game.mission.world.weapon_instance(), Some(id));
        assert_eq!(game.mode, Mode::Move);
        assert_eq!(&game.commands()[begun..], format!(",{id}|"));
        plays_back(copy, &game, begun, "wielded");
    }
}

/// What: the use of a thing takes the same time from the floor, from a cart
/// and from the bag.
/// Why: BN `avatar_action::use_item` gives the time of `item::obtain` back.
/// CRT asked a second more for a thing on the floor.
/// How: extend a baton from each place and compare the clocks.
#[test]
fn a_use_costs_the_same_from_every_place() {
    let mut prices = Vec::new();
    for place in ["bag", "floor", "cart"] {
        let (mut game, id) = match place {
            "bag" => {
                let mut game = shelter();
                let id = give(&mut game, "baton");
                (reload(&game), id)
            }
            _ => beside("baton", place == "cart"),
        };
        let (copy, begun) = (reload(&game), game.commands().len());
        let before = game.mission.world.elapsed_moves();
        let mut desk = Table::new(&game);
        choose(&mut desk, &mut game, "apply", id);
        let world = &game.mission.world;
        let it = world.instance(id).unwrap();
        assert_eq!(it.position, None, "{place}");
        assert_eq!(world.item_id(it.kind), "baton-extended", "{place}");
        prices.push(world.elapsed_moves() - before);
        plays_back(copy, &game, begun, place);
    }
    assert_eq!(prices, [prices[0]; 3]);
}

/// What: `W` and `w` of the pickup list are one command, from the floor and
/// from a cart, also when the hands are full.
/// Why: BN `pick_one_up` puts the thing on or takes it in hand at once. CRT
/// picked it up first, so that a zombie could come between the two steps.
/// How: put on a cap, then take a knife and an axe, and read the record.
#[test]
fn the_pickup_list_equips_in_one_command() {
    for in_cart in [false, true] {
        for (name, press, record) in [("hat_ball", 'W', 'e'), ("knife_hunting", 'w', 'x')] {
            let (mut game, id) = beside(name, in_cart);
            let (copy, begun) = (reload(&game), game.commands().len());
            let mut desk = Table::new(&game);
            point_at(&mut desk, &mut game, id);
            desk.done(key(press), &mut game);
            assert!(game.mission.world.instance(id).unwrap().equipped);
            assert_eq!(game.mode, Mode::Move);
            assert_eq!(&game.commands()[begun..], format!(",{id}{record}"));
            plays_back(copy, &game, begun, name);
        }
        let (mut game, axe) = beside("ax", in_cart);
        let knife = hold(&mut game, "pockknife");
        let begun = game.commands().len();
        let mut desk = Table::new(&game);
        point_at(&mut desk, &mut game, axe);
        desk.done(key('w'), &mut game);
        let world = &game.mission.world;
        assert_eq!(world.weapon_instance(), Some(axe));
        assert_eq!(world.instance(knife).unwrap().position, None);
        assert_eq!(&game.commands()[begun..], format!(",{axe}+"));
    }
}

/// What: with water in the hands, `w` for a knife on the floor or in a cart
/// asks about the glass first and then takes the knife.
/// Why: the knife goes straight into the hands now, and the water must not be
/// lost at the feet unasked.
/// How: choose the knife in the list and in the pickup list, load the question,
/// drop the glass with its water, and look at the hands and the floor.
#[test]
fn a_drink_in_the_hands_gets_its_place_first() {
    for in_cart in [false, true] {
        for list in ["wield", "pickup_all"] {
            let (mut game, knife) = beside("knife_hunting", in_cart);
            let at = empty_tiles(&game)[0];
            let world = &mut game.mission.world;
            let glass = world.place_single_by_id(at, "glass").unwrap();
            let water = world.map().catalog().item_kind("water_clean").unwrap();
            world.place_liquid(glass, water, 1).unwrap();
            world.apply(Action::EquipPickup(glass, PickupGear::Hold));
            assert_eq!(world.held_open_drink().map(|it| it.0), Some(glass));
            let mut desk = Table::new(&game);
            if list == "wield" {
                choose(&mut desk, &mut game, list, knife);
            } else {
                point_at(&mut desk, &mut game, knife);
                desk.done(key('w'), &mut game);
            }
            assert_eq!(game.mode, Mode::Panel, "{list}");
            assert_eq!(game.mission.world.weapon_instance(), Some(glass));
            let mut game = reload(&game);
            Table::new(&game).press(Input::Char('2'), &mut game);
            let world = &game.mission.world;
            assert_eq!(world.weapon_instance(), Some(knife), "{list}");
            let dropped = world.instance(glass).unwrap();
            assert_eq!(dropped.position, Some(world.player()), "{list}");
            assert_eq!(world.contents(glass).unwrap().charges, 1, "{list}");
        }
    }
}
