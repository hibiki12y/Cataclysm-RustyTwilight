use super::*;
use crate::{
    client::{
        tests::{assert_same, shelter, Table},
        Command, Input,
    },
    controls::gear_testing::{give, reload},
    view::{Language, View},
};

fn act(desk: &mut Table, run: &mut Session<'static>, id: &str) {
    desk.done(Command::Action { id: id.into() }, run);
}

fn marks(run: &Session) -> Vec<(u64, u16)> {
    let drop = run.menu.drop.as_ref().expect("multidrop");
    drop.marks.iter().map(|(&id, &n)| (id, n)).collect()
}

fn sheet(run: &Session) -> serde_json::Value {
    let view = View {
        language: Language::En,
        color: false,
    };
    serde_json::to_value(view.inventory_sheet(run).expect("item sheet")).unwrap()
}

/// What: several marked items land underfoot with one Enter.
/// Why: BN's drop key opens a list of marks, and CRT dropped only one item.
/// How: mark one by click and one with the arrow, look at the third column
/// and its load, reload in between, drop, then replay the history.
#[test]
fn marked_items_are_dropped_together() {
    let start = || {
        let mut run = shelter();
        let ids = ["rock", "rag", "2x4"].map(|id| give(&mut run, id));
        (run, ids)
    };
    let (mut run, [rock, rag, plank]) = start();
    let mut desk = Table::new(&run);
    let before = run.commands().to_owned();
    act(&mut desk, &mut run, "drop");
    desk.press(Input::Enter, &mut run);
    assert!(run.notice.is_some(), "Enter without marks explains itself");
    assert_eq!(run.item_action(), Some("drop"));

    act(&mut desk, &mut run, &format!("inventory/drop/{rock}/mark"));
    act(&mut desk, &mut run, &format!("inventory/drop/{rag}/mark"));
    act(&mut desk, &mut run, &format!("inventory/drop/{rag}/mark"));
    run.menu.id = Some(plank);
    desk.press(Input::Right, &mut run);
    assert_eq!(marks(&run), [(rock, 1), (plank, 1)]);
    assert_eq!(run.commands(), before, "marks are free");
    let shown = sheet(&run);
    assert_eq!(shown["title"], "Multidrop");
    assert_eq!(shown["chosen"]["rows"].as_array().unwrap().len(), 2);
    let load = shown["chosen"]["load"]["weight_mg"].as_u64().unwrap();
    assert!(load < run.mission.world.load().weight_mg);

    let mut copy = reload(&run);
    assert_same(&run, &copy, "pending marks");
    desk.press(Input::Enter, &mut copy);
    let here = copy.mission.world.player();
    for id in [rock, plank] {
        let it = copy.mission.world.instance(id).unwrap();
        assert_eq!(it.position, Some(here));
    }
    assert_eq!(copy.mission.world.instance(rag).unwrap().position, None);
    assert_eq!(copy.mission.world.load().weight_mg, load);
    let (mut replayed, _) = start();
    replayed.replay(copy.commands()).unwrap();
    assert_same(&copy, &replayed, "drops in the history");
}

/// What: a number typed first limits the next mark, and Escape forgets it.
/// Why: BN writes "To drop x items, type a number before selecting."
/// How: carry a pack of nine bandages, type 3 and mark, then add one with +,
/// and type a number that Escape takes back without leaving the list.
#[test]
fn a_typed_number_marks_a_part_of_a_stack() {
    let mut run = shelter();
    let count = 9;
    let world = &mut run.mission.world;
    let beside = Direction::ALL
        .into_iter()
        .filter_map(|dir| world.player().neighbor(dir))
        .find(|&at| world.can_drop_at(at))
        .unwrap();
    world.place_item_by_id(beside, "bandages", count).unwrap();
    let count = u16::try_from(count).unwrap();
    let kind = world.map().catalog().item_kind("bandages").unwrap();
    let bandages = world
        .ground_instances_at(beside)
        .find(|it| it.kind == kind)
        .unwrap()
        .id;
    world.apply(Action::Pickup(bandages));
    let bandages = world
        .instances()
        .find(|it| it.kind == kind && it.position.is_none())
        .expect("carried bandages");
    assert_eq!(bandages.count, count);
    let bandages = bandages.id;
    let mut desk = Table::new(&run);
    act(&mut desk, &mut run, "drop");
    desk.press(Input::Char('3'), &mut run);
    act(
        &mut desk,
        &mut run,
        &format!("inventory/drop/{bandages}/mark"),
    );
    assert_eq!(marks(&run), [(bandages, 3)]);
    let name = sheet(&run)["chosen"]["rows"][0]["name"].to_string();
    assert!(name.contains(&format!("3 of {count} ")), "{name}");
    // The browser's Korean is a loaded language, not `Language::Ko`.
    let view = View {
        language: crate::translate::Tongue::bundled_korean(),
        color: false,
    };
    let korean = serde_json::to_value(view.inventory_sheet(&run)).unwrap();
    let name = korean["chosen"]["rows"][0]["name"].to_string();
    assert!(name.contains(&format!("{count}개 중 3개 ")), "{name}");
    desk.press(Input::Char('+'), &mut run);
    assert_eq!(marks(&run), [(bandages, 4)]);
    desk.press(Input::Char('7'), &mut run);
    desk.press(Input::Esc, &mut run);
    assert_eq!(run.item_action(), Some("drop"));
    desk.press(Input::Enter, &mut run);
    let world = &run.mission.world;
    assert_eq!(world.instance(bandages).unwrap().count, count - 4);
    let loose: u16 = world
        .ground_instances_at(world.player())
        .filter(|it| it.kind == world.instance(bandages).unwrap().kind)
        .map(|it| it.count)
        .sum();
    assert_eq!(loose, 4);
}

/// What: the comma marks the bag but neither favourites nor clothing, and a
/// filter hides marks without losing them.
/// Why: BN's DROP_NON_FAVORITE empties the bag without touching the rest.
/// How: mark a favourite, press the comma twice, then filter and drop.
#[test]
fn the_comma_spares_favorites_and_clothing() {
    let mut run = shelter();
    let [rock, rag] = ["rock", "rag"].map(|id| give(&mut run, id));
    run.mission.world.set_item_favorite(rag, true).unwrap();
    let mut desk = Table::new(&run);
    act(&mut desk, &mut run, "drop");
    run.menu.id = Some(rock);
    desk.press(Input::Char(','), &mut run);
    let chosen = marks(&run);
    assert!(chosen.iter().any(|&(id, _)| id == rock));
    let world = &run.mission.world;
    assert!(chosen
        .iter()
        .all(|&(id, _)| id != rag && !world.instance(id).unwrap().equipped));
    desk.press(Input::Char(','), &mut run);
    assert!(marks(&run).is_empty());
    act(&mut desk, &mut run, &format!("inventory/drop/{rock}/mark"));
    desk.press(Input::Char('/'), &mut run);
    for ch in "rag".chars() {
        desk.press(Input::Char(ch), &mut run);
    }
    desk.press(Input::Enter, &mut run);
    assert_eq!(marks(&run), [(rock, 1)]);
    desk.press(Input::Enter, &mut run);
    assert!(run.mission.world.instance(rock).unwrap().position.is_some());
}

/// What: `D` asks for the square first and drops every mark there.
/// Why: BN's drop_in_direction chooses the square before the items.
/// How: open the prompt, answer with a free side, mark two items, reload,
/// drop them, and compare with a replay of the history.
#[test]
fn a_direction_comes_before_the_list_of_an_adjacent_drop() {
    let start = || {
        let mut run = shelter();
        let ids = ["rock", "rag"].map(|id| give(&mut run, id));
        (run, ids)
    };
    let (mut run, ids) = start();
    let mut desk = Table::new(&run);
    act(&mut desk, &mut run, "drop_adj");
    assert!(run.choosing_adjacent());
    let world = &run.mission.world;
    let (key, at) = [
        (Input::Right, Direction::East),
        (Input::Left, Direction::West),
        (Input::Down, Direction::South),
        (Input::Up, Direction::North),
    ]
    .into_iter()
    .find_map(|(key, direction)| {
        let at = world.player().neighbor(direction)?;
        world.can_drop_at(at).then_some((key, at))
    })
    .expect("free square next to shelter start");
    desk.press(key, &mut run);
    assert_eq!(run.item_action(), Some("drop_adj"));
    for id in ids {
        act(
            &mut desk,
            &mut run,
            &format!("inventory/drop_adj/{id}/mark"),
        );
    }
    let mut copy = reload(&run);
    assert_same(&run, &copy, "marks for a neighboring square");
    let mut elsewhere = copy.menu.clone();
    elsewhere.selector = Some(selector::Selector::Drop);
    assert!(!elsewhere.valid(copy.mode), "the direction belongs to D");
    desk.press(Input::Enter, &mut copy);
    for id in ids {
        assert_eq!(copy.mission.world.instance(id).unwrap().position, Some(at));
    }
    let (mut replayed, _) = start();
    replayed.replay(copy.commands()).unwrap();
    assert_same(&copy, &replayed, "adjacent drops in the history");
}
