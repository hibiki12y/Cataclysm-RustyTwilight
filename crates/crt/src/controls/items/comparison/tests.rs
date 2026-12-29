use super::*;
use crate::{
    client::{
        tests::{assert_same, shelter, Table},
        Command, Input,
    },
    controls::gear_testing::{check_frames, give, reload},
    view::{Language, View},
};
use crt_core::Direction;

fn act(desk: &mut Table, run: &mut Session<'static>, id: &str) {
    desk.done(Command::Action { id: id.into() }, run);
}

fn sheet(run: &Session) -> serde_json::Value {
    let view = View {
        language: Language::En,
        color: false,
    };
    serde_json::to_value(view.inventory_sheet(run).expect("item sheet")).unwrap()
}

/// What: two marks open both items side by side with their figures judged
/// against each other, and leaving takes only the second mark away.
/// Why: BN's compare key works on one list of marks. CRT went through two
/// menus to one table without the descriptions.
/// How: mark a carried bat by click and a rock on the ground by the arrow,
/// check the windows, save with them open, then leave step by step.
#[test]
fn two_marks_open_both_items() {
    let mut run = shelter();
    let bat = give(&mut run, "bat");
    let world = &mut run.mission.world;
    let beside = Direction::ALL
        .into_iter()
        .filter_map(|dir| world.player().neighbor(dir))
        .find(|&at| world.gaze().sees_items(at) && world.can_drop_at(at))
        .unwrap();
    let rock = world.place_single_by_id(beside, "rock").unwrap();
    let before = (world.elapsed_moves(), run.commands().to_owned());
    let mut desk = Table::new(&run);
    act(&mut desk, &mut run, "compare");
    let shown = sheet(&run);
    assert_eq!(shown["chosen"]["title"], "ITEMS TO COMPARE");
    assert_eq!(shown["chosen"]["hint"], "Select two items to compare them.");
    let rock_id = rock.to_string();
    let ids = shown["rows"].as_array().unwrap();
    assert!(ids
        .iter()
        .any(|row| row["id"] == rock_id.as_str() && row["source"] == "ground"));

    act(
        &mut desk,
        &mut run,
        &format!("inventory/compare/{bat}/mark"),
    );
    desk.press(Input::Enter, &mut run);
    assert!(run.notice.is_some(), "one item is not enough");
    assert!(sheet(&run).get("compared").is_none());
    run.menu.id = Some(rock);
    desk.press(Input::Right, &mut run);

    let shown = sheet(&run);
    let [left, right] = [0, 1].map(|i| shown["compared"][i].clone());
    assert_eq!(left["name"], "Bat");
    assert_eq!(right["name"], "rock");
    assert!(!right["description"].as_str().unwrap().is_empty());
    let verdict = |item: &serde_json::Value, name: &str| {
        let figures = item["figures"].as_array().unwrap();
        let found = figures.iter().find(|figure| figure["name"] == name);
        found.expect(name)["verdict"].as_str().unwrap().to_owned()
    };
    assert_eq!(verdict(&left, "Bash"), "better");
    assert_eq!(verdict(&right, "Bash"), "worse");
    check_frames(&run, |lang| vec![lang.text("뒤로", "Esc back").to_owned()]);
    let mut copy = reload(&run);
    assert_same(&run, &copy, "an open comparison");

    desk.press(Input::Esc, &mut copy);
    assert!(sheet(&copy).get("compared").is_none());
    assert_eq!(copy.menu.compare.as_ref().unwrap().marks(), [bat]);
    desk.press(Input::Esc, &mut copy);
    assert!(copy.item_action().is_none());
    assert_eq!(copy.mission.world.elapsed_moves(), before.0);
    assert_eq!(copy.commands(), before.1);
}

/// What: a marked item that somebody else takes away closes the windows, and
/// a save with that mark still loads.
/// Why: in a shared world the list can stay open while the ground changes.
/// How: mark two items, let the second mark point at an item that does not
/// exist, reload, and mark a third item in its place.
#[test]
fn a_marked_item_can_disappear() {
    let mut run = shelter();
    let ids = ["rock", "rag", "bat"].map(|id| give(&mut run, id));
    let mut desk = Table::new(&run);
    act(&mut desk, &mut run, "compare");
    for id in &ids[..2] {
        act(&mut desk, &mut run, &format!("inventory/compare/{id}/mark"));
    }
    assert!(run.compared_pair().is_some());
    run.menu.compare.as_mut().unwrap().marks[1] = u64::MAX;
    assert!(run.compared_pair().is_none());
    let mut copy = reload(&run);
    act(
        &mut desk,
        &mut copy,
        &format!("inventory/compare/{}/mark", ids[2]),
    );
    let pair = copy.compared_pair().expect("two items again");
    assert_eq!(pair.map(|it| it.id), [ids[0], ids[2]]);
}

/// The comparison names the drink of a bottle, as the other lists do. It said
/// "plastic bottle" for a full and an empty one. How: compare both.
#[test]
fn a_compared_bottle_names_its_drink() {
    let mut run = shelter();
    let filled = {
        let world = &run.mission.world;
        let mut carried = world.instances().filter(|it| it.position.is_none());
        let bottle = carried.find(|it| world.contents(it.id).is_some());
        bottle.expect("a filled bottle").id
    };
    let ids = [filled, give(&mut run, "bottle_plastic")];
    let mut desk = Table::new(&run);
    act(&mut desk, &mut run, "compare");
    for id in ids {
        act(&mut desk, &mut run, &format!("inventory/compare/{id}/mark"));
    }
    let shown = sheet(&run);
    let names = [0, 1].map(|i| shown["compared"][i]["name"].clone());
    assert_eq!(names, ["clean water (plastic bottle)", "plastic bottle"]);
}
