use super::*;
use crate::{
    client::{
        tests::{assert_same, shelter, Table},
        Command, Input,
    },
    controls::gear_testing::{give, reload},
    view::{snapshot::Snapshot, Language},
};

fn act(desk: &mut Table, run: &mut Session<'static>, id: &str) {
    desk.done(Command::Action { id: id.into() }, run);
}

fn sheet(run: &Session) -> serde_json::Value {
    let shown = Snapshot::for_web(run, Default::default(), Language::En).inventory;
    serde_json::to_value(shown).unwrap()
}

fn row<'a>(sheet: &'a serde_json::Value, name: &str) -> Vec<&'a serde_json::Value> {
    let rows = sheet["rows"].as_array().unwrap();
    let named = |row: &&serde_json::Value| row["name"].as_str().unwrap().contains(name);
    rows.iter().filter(named).collect()
}

/// What: three batons stand on one line with their number and whole weight,
/// and a favourite, a worn or a wielded copy keeps a line of its own.
/// Why: BN's inventory_entry holds a stack of equal items, but no item on the
/// body and none that differs.
/// How: read the sheet, mark one copy, wield another, and read it again.
#[test]
fn equal_items_share_a_line() {
    let mut run = shelter();
    let ids = [0; 3].map(|_| give(&mut run, "baton"));
    let world = &run.mission.world;
    let weight = world.dimensions(world.instance(ids[0]).unwrap()).0;
    let mut desk = Table::new(&run);
    act(&mut desk, &mut run, "inventory");
    let shown = sheet(&run);
    let [batons] = row(&shown, "baton").try_into().unwrap();
    assert_eq!(batons["quantity"], "×3");
    assert_eq!(batons["weight_mg"], weight * 3);
    assert_eq!(batons["id"], ids[0].to_string());

    let world = &mut run.mission.world;
    world.set_item_favorite(ids[1], true).unwrap();
    assert_eq!(row(&sheet(&run), "baton").len(), 2);
    let world = &mut run.mission.world;
    world.set_item_favorite(ids[1], false).unwrap();
    world.apply(crt_core::Action::ToggleInstance(ids[2]));
    assert_eq!(world.weapon_instance(), Some(ids[2]));
    let shown = sheet(&run);
    let lines = row(&shown, "baton");
    assert_eq!(lines.len(), 2);
    assert!(lines.iter().any(|row| row["quantity"] == "×2"));
}

/// What: a letter belongs to the whole line, also after a drop, and a copy
/// that a checkpoint or an older click names still finds its line.
/// Why: the letter is stored on one item, and saves name physical ids.
/// How: give the last copy a letter, mark by letter, drop two of three, and
/// put the cursor on a copy that does not stand for the line.
#[test]
fn a_letter_and_every_copy_name_the_line() {
    let mut run = shelter();
    let ids = [0; 3].map(|_| give(&mut run, "manual_pistol"));
    let world = &mut run.mission.world;
    world.set_item_letter(ids[0], Some('Z')).unwrap();
    let mut desk = Table::new(&run);
    act(&mut desk, &mut run, "drop");
    let shown = sheet(&run);
    let [pistols] = row(&shown, "Handgun").try_into().unwrap();
    assert_eq!(pistols["letter"], "Z");
    desk.press(Input::Char('2'), &mut run);
    desk.press(Input::Char('Z'), &mut run);
    let shown = sheet(&run);
    assert_eq!(row(&shown, "Handgun")[0]["selection"]["marked"], 2);
    assert_eq!(shown["chosen"]["rows"].as_array().unwrap().len(), 1);
    let name = shown["chosen"]["rows"][0]["name"].as_str().unwrap();
    assert!(name.starts_with("2 of 3 "), "{name}");
    desk.press(Input::Enter, &mut run);
    let world = &run.mission.world;
    let dropped = ids.map(|id| world.instance(id).unwrap().position.is_some());
    assert_eq!(dropped, [false, true, true], "the letter stays in the bag");

    let mut run = shelter();
    let ids = [0; 3].map(|_| give(&mut run, "manual_pistol"));
    let mut desk = Table::new(&run);
    act(&mut desk, &mut run, "inventory");
    act(
        &mut desk,
        &mut run,
        &format!("inventory/inventory/{}", ids[2]),
    );
    let copy = reload(&run);
    assert_same(&run, &copy, "cursor on another copy");
    let shown = sheet(&run);
    let at = usize::try_from(shown["selected"].as_u64().unwrap()).unwrap();
    assert_eq!(shown["rows"][at]["id"], ids[2].to_string());
    let favorite = format!("inventory/inventory/{}/favorite", ids[2]);
    act(&mut desk, &mut run, &favorite);
    let world = &run.mission.world;
    assert!(ids.iter().all(|&id| world.item_favorite(id)));
    let mut again = shelter();
    ids.iter().for_each(|_| {
        give(&mut again, "manual_pistol");
    });
    again.replay(run.commands()).unwrap();
    assert!(ids.iter().all(|&id| again.mission.world.item_favorite(id)));
}

/// What: a number before a mark counts equal items, `+` and `-` change it
/// and the history drops each item by its own id.
/// Why: BN's "To drop x items, type a number before selecting" works on the
/// line, and an older program must still read the history.
/// How: mark two of four, add one, take two away, drop, and replay.
#[test]
fn a_number_marks_some_of_the_equal_items() {
    let start = || {
        let mut run = shelter();
        let ids = [0; 4].map(|_| give(&mut run, "rock"));
        (run, ids)
    };
    let (mut run, ids) = start();
    let mut desk = Table::new(&run);
    act(&mut desk, &mut run, "drop");
    let marked = |run: &Session| {
        let shown = sheet(run);
        let [rocks] = row(&shown, "rock").try_into().unwrap();
        assert_eq!(rocks["selection"]["units"], 4);
        rocks["selection"]["marked"].as_u64().unwrap()
    };
    desk.press(Input::Char('2'), &mut run);
    act(
        &mut desk,
        &mut run,
        &format!("inventory/drop/{}/mark", ids[0]),
    );
    assert_eq!(marked(&run), 2);
    desk.press(Input::Char('+'), &mut run);
    assert_eq!(marked(&run), 3);
    desk.press(Input::Char('-'), &mut run);
    desk.press(Input::Char('-'), &mut run);
    assert_eq!(marked(&run), 1);
    desk.press(Input::Right, &mut run);
    assert_eq!(marked(&run), 0, "a mark goes away as a whole");
    desk.press(Input::Char('3'), &mut run);
    desk.press(Input::Right, &mut run);
    let mut copy = reload(&run);
    assert_same(&run, &copy, "marks on a line");
    desk.press(Input::Enter, &mut copy);
    let world = &copy.mission.world;
    let left = ids.map(|id| world.instance(id).unwrap().position.is_none());
    assert_eq!(left, [false, false, false, true]);
    let (mut replayed, _) = start();
    replayed.replay(copy.commands()).unwrap();
    assert_same(&copy, &replayed, "drops of equal items");
}
