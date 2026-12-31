use super::*;
use crate::{
    client::{
        tests::{assert_same, checkout, Table},
        Command, Input,
    },
    controls::gear_testing::{check_frames, give, reload},
    mission::{PickupMode, Start},
    view::Language,
};
use crt_core::{
    character::CharacterOptions, Action, Direction, Outcome, PickupGear, Survivor,
    TransferPlace as Place,
};

fn act(desk: &mut Table, game: &mut Session<'static>, id: &str) {
    desk.done(Command::Action { id: id.into() }, game);
}

/// A survivor in a shelter who wears these bags and carries these things.
/// Returns the first bag. A second one has room for all of it.
fn packed(bags: &[&str], items: &[&str]) -> (Session<'static>, u64, Vec<u64>) {
    let (data, maps) = checkout();
    let options = CharacterOptions {
        name: Some("Kim".into()),
        scenario: "evacuee".into(),
        profession: "unemployed".into(),
        map_start: true,
        freeform: true,
        ..Default::default()
    };
    let start = Start {
        campaign: true,
        scenario_world: true,
        frontier_spawns: Some(false),
        seed: Some(42),
        character: Some(&options),
        survivor: Some(Survivor::new(data)),
        combat: true,
        ranged: true,
        pickup: PickupMode::Manual,
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    let worn: Vec<_> = bags.iter().map(|id| give(&mut game, id)).collect();
    let ids = items.iter().map(|id| give(&mut game, id)).collect();
    for &bag in &worn {
        let worn = game.mission.world.apply(Action::ToggleInstance(bag));
        assert!(matches!(worn, Outcome::Worn(_)), "{worn:?}");
    }
    (game, worn[0], ids)
}

const BOTH: [&str; 2] = ["backpack", "duffelbag"];

/// Mark these lines of the drop list and confirm.
fn put_down(game: &mut Session<'static>, ids: &[u64]) {
    let mut desk = Table::new(game);
    act(&mut desk, game, "drop");
    for id in ids {
        act(&mut desk, game, &format!("inventory/drop/{id}/mark"));
    }
    desk.press(Input::Enter, game);
}

fn told(game: &Session) -> Vec<String> {
    let rows = game.history.rows();
    rows.map(|(_, entry)| entry.message.text(Language::En).to_owned())
        .collect()
}

fn here(game: &Session) -> Place {
    Place::Ground(game.mission.world.player())
}

/// Open the pickup list of the square underfoot.
fn open_list(game: &mut Session<'static>) -> Table {
    let desk = Table::new(game);
    let at = game.mission.world.player();
    game.begin_pickup_list(Some(at)).unwrap();
    desk
}

/// What: ids in a row become a range and come back the same.
/// Why: a full bag has to fit into one record of the history.
/// How: write a range, a part of a stack and single ids, then read them.
#[test]
fn a_record_names_ranges_and_parts() {
    let (game, _, ids) = packed(&BOTH, &["rock", "rag", "2x4", "9mm"]);
    let world = &game.mission.world;
    let all = |id| world.item_units(id);
    let parts: Vec<_> = ids[..3]
        .iter()
        .map(|&id| (id, all(id)))
        .chain([(ids[3], 7)])
        .collect();
    let text = write(&parts, all);
    assert_eq!(text, format!("{}-{},{}*7", ids[0], ids[2], ids[3]));
    assert_eq!(read(world, &text, all).unwrap(), parts);
    assert_eq!(write(&[], all), NOTHING);
    assert!(read(world, "1-18446744073709551615", all).is_err());
}

/// What: a backpack and two marked things leave in one record, with one line
/// in the log, and the pickup list takes them back with one mark in 100 moves.
/// Why: BN asks 250 moves for the bag and 100 for the group.
/// How: drop them, save and load in the middle of the list, look at both
/// screens, press Enter, and replay the whole history.
#[test]
fn a_bag_and_its_things_are_one_line_and_one_move() {
    let start = || packed(&BOTH, &["rock", "rag"]);
    let (mut game, bag, ids) = start();
    let begun = game.mission.world.elapsed_moves();
    let lines = told(&game).len();
    put_down(&mut game, &[bag, ids[0], ids[1]]);
    assert_eq!(game.mission.world.elapsed_moves() - begun, 250);
    assert_eq!(game.commands().matches(DROP).count(), 1);
    assert_eq!(told(&game).len(), lines + 1, "{:?}", told(&game));
    let place = here(&game);
    assert_eq!(game.mission.world.bag_groups(place).len(), 3);

    let mut desk = open_list(&mut game);
    let rows = game.menu.pickup_rows(&game.mission.world);
    assert_eq!(rows[0].item.id, bag, "the bag comes first");
    assert!(rows[1..3]
        .iter()
        .all(|row| row.tie == Some(crate::controls::Tie::Loose)));
    act(&mut desk, &mut game, &format!("pickup/toggle/{bag}"));
    let rows = game.menu.pickup_rows(&game.mission.world);
    assert!(rows[1..3]
        .iter()
        .all(|row| row.tie == Some(crate::controls::Tie::Whole)));
    assert!(rows[..3].iter().all(|row| row.marked == row.units));
    check_frames(&game, |_| vec!["\\+".into()]);

    let mut game = {
        let copy = reload(&game);
        assert_same(&game, &copy, "marks of a group");
        copy
    };
    let begun = game.mission.world.elapsed_moves();
    Table::new(&game).press(Input::Enter, &mut game);
    let world = &game.mission.world;
    assert_eq!(world.elapsed_moves() - begun, 100);
    for id in ids.iter().chain([&bag]) {
        assert_eq!(world.instance(*id).unwrap().position, None);
    }
    assert_eq!(game.commands().matches(PICKUP).count(), 1);
    let (mut copy, ..) = start();
    copy.replay(game.commands()).unwrap();
    assert_same(&copy, &game, "replayed");
}

/// What: a mark on a thing alone leaves the bag, and a bag without one of its
/// things leaves that one. Why: BN lets both be unmarked on their own.
/// How: take one thing, then the bag without the other.
#[test]
fn things_and_bag_can_go_apart() {
    let (mut game, bag, ids) = packed(&BOTH, &["rock", "rag", "2x4"]);
    put_down(&mut game, &[bag, ids[0], ids[1], ids[2]]);
    let lies = |game: &Session, id| game.mission.world.instance(id).unwrap().position.is_some();
    let mut desk = open_list(&mut game);
    act(&mut desk, &mut game, &format!("pickup/toggle/{}", ids[0]));
    desk.press(Input::Enter, &mut game);
    assert!(!lies(&game, ids[0]) && lies(&game, bag) && lies(&game, ids[1]));

    let mut desk = open_list(&mut game);
    act(&mut desk, &mut game, &format!("pickup/toggle/{bag}"));
    act(&mut desk, &mut game, &format!("pickup/toggle/{}", ids[1]));
    let rows = game.menu.pickup_rows(&game.mission.world);
    let tie = |id| rows.iter().find(|row| row.item.id == id).unwrap().tie;
    assert_eq!(tie(ids[2]), Some(crate::controls::Tie::Part));
    let begun = game.mission.world.elapsed_moves();
    desk.press(Input::Enter, &mut game);
    assert_eq!(game.mission.world.elapsed_moves() - begun, 100);
    assert!(!lies(&game, bag) && !lies(&game, ids[2]) && lies(&game, ids[1]));
}

/// What: a full bag asks, `e` takes it without its things, and `W` puts it on
/// and takes them all. Why: these are the answers of BN. How: put down three
/// planks with the backpack, ask, reload the question, and give both answers.
#[test]
fn a_full_bag_can_be_taken_empty_or_worn_full() {
    let (mut game, bag, ids) = packed(&BOTH[..1], &["2x4"; 3]);
    let mut marks = vec![bag];
    marks.extend(&ids);
    // Equal planks share one line of the list.
    put_down(&mut game, &marks[..2]);
    let world = &game.mission.world;
    assert_eq!(world.bag_groups(here(&game)).len(), 4);
    let mut desk = open_list(&mut game);
    act(&mut desk, &mut game, &format!("pickup/toggle/{bag}"));
    desk.press(Input::Enter, &mut game);
    assert!(game.menu.pickup.as_ref().unwrap().overflow.is_some());
    check_frames(&game, |language| {
        let text = language.text("내용물은 빼고.", "without contents");
        vec![text.to_owned()]
    });
    for (key, left) in [('e', ids.len()), ('W', 0)] {
        let mut game = {
            let copy = reload(&game);
            assert_same(&game, &copy, "the question");
            copy
        };
        Table::new(&game).press(Input::Char(key), &mut game);
        let world = &game.mission.world;
        assert_eq!(world.instance(bag).unwrap().position, None, "{key}");
        let lying = |id: &&u64| world.instance(**id).unwrap().position.is_some();
        assert_eq!(ids.iter().filter(lying).count(), left, "{key}");
        assert_same(&game, &reload(&game), "after the answer");
    }
}

/// What: `W` in the list puts on the bag under the cursor and takes along all
/// its things without a mark. Why: BN collects the children for both keys.
/// How: put down a bag, open the list and press the key once.
#[test]
fn the_wear_key_takes_the_things_along() {
    let (mut game, bag, ids) = packed(&BOTH, &["rock", "rag"]);
    put_down(&mut game, &[bag, ids[0], ids[1]]);
    let mut desk = open_list(&mut game);
    desk.press(Input::Char('W'), &mut game);
    let world = &game.mission.world;
    assert!(world.instance(bag).unwrap().equipped);
    for id in ids {
        assert_eq!(world.instance(id).unwrap().position, None);
    }
}

/// What: `w` in the list with a weapon in the hands asks where the weapon goes
/// if the pack is full, and then takes the bag with its things. Why: this
/// question is about the weapon, but the answer moves the whole group. How:
/// hold a plank while another one fills the pockets, put down the backpack,
/// press the key, reload the question and drop the plank.
#[test]
fn a_held_bag_brings_its_things_after_the_question_about_the_weapon() {
    let (mut game, bag, ids) = packed(&BOTH[..1], &["rock", "rag", "2x4", "2x4"]);
    let plank = ids[3];
    let held = game.mission.world.apply(Action::Wield(plank));
    assert!(matches!(held, Outcome::Wielded(_)), "{held:?}");
    put_down(&mut game, &[bag, ids[0], ids[1]]);
    let mut desk = open_list(&mut game);
    desk.press(Input::Char('w'), &mut game);
    let question = game.menu.pickup.as_ref().unwrap().overflow.unwrap();
    assert!(question.disposing);
    let mut copy = reload(&game);
    assert_same(&game, &copy, "the question about the weapon");
    Table::new(&copy).press(Input::Char('2'), &mut copy);
    let world = &copy.mission.world;
    assert_eq!(world.weapon_instance(), Some(bag));
    let taken = |id: &u64| world.instance(*id).unwrap().position.is_none();
    assert!(!taken(&plank) && taken(&ids[0]) && taken(&ids[1]));
    assert_same(&copy, &reload(&copy), "after the answer");
}

/// What: `w` for the bag with a glass of water in the hands asks about the
/// glass first, and the things still come along with the bag.
/// Why: this question closes the list, so it has to remember the group.
/// How: put down the backpack, fill a glass, press the key, reload the
/// question and drop the glass.
#[test]
fn a_held_bag_brings_its_things_after_the_question_about_a_drink() {
    let (mut game, bag, ids) = packed(&BOTH, &["rock", "rag"]);
    put_down(&mut game, &[bag, ids[0], ids[1]]);
    let world = &mut game.mission.world;
    let here = world.player();
    let beside = Direction::ALL
        .into_iter()
        .filter_map(|dir| here.neighbor(dir));
    let mut free = beside.filter(|&at| world.can_drop_at(at) && world.can_pick_up_at(at));
    let at = free.next().unwrap();
    let glass = world.place_single_by_id(at, "glass").unwrap();
    let water = world.map().catalog().item_kind("water_clean").unwrap();
    world.place_liquid(glass, water, 1).unwrap();
    world.apply(Action::EquipPickup(glass, PickupGear::Hold));
    assert_eq!(world.held_open_drink().map(|it| it.0), Some(glass));
    let mut desk = open_list(&mut game);
    desk.press(Input::Char('w'), &mut game);
    assert_eq!(game.mission.world.weapon_instance(), Some(glass));
    let mut game = reload(&game);
    Table::new(&game).press(Input::Char('2'), &mut game);
    let world = &game.mission.world;
    assert_eq!(world.weapon_instance(), Some(bag));
    for id in ids {
        assert_eq!(world.instance(id).unwrap().position, None);
    }
    assert!(world.instance(glass).unwrap().position.is_some());
}
