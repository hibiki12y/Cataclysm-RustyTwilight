//! The item windows of r, U, a and R, from the first key to the save.
use super::*;
use crate::{
    client::{
        tests::{assert_same, shelter, Table},
        Command, Input,
    },
    controls::gear_testing::{check_frames, give, reload},
    view::panels::current,
};

fn open(desk: &mut Table, run: &mut Session<'static>, id: &str) {
    desk.done(Command::Action { id: id.into() }, run);
    assert_eq!(run.item_action(), Some(id));
}

fn sheet_row(run: &Session, id: u64) -> serde_json::Value {
    let shown = crate::view::snapshot::Snapshot::for_web(run, Default::default(), Language::En);
    let sheet = serde_json::to_value(shown.inventory).unwrap();
    let rows = sheet["rows"].as_array().unwrap();
    let id = id.to_string();
    let row = rows.iter().find(|row| row["id"] == id.as_str());
    row.unwrap_or(&serde_json::Value::Null).clone()
}

fn select(desk: &mut Table, run: &mut Session<'static>, id: u64) {
    let pick = sheet_row(run, id)["pick"].clone();
    desk.done(serde_json::from_value(pick).unwrap(), run);
    assert_eq!(run.menu.id, Some(id));
}

/// What: r on a pistol and its magazine. Why: BN first shows the items, takes
/// the only ammunition without a question and leaves on Esc. How: no pack,
/// one pack, then two packs with a saved list of them.
#[test]
fn reload_asks_only_for_a_choice_that_is_left() {
    let with_packs = |packs: usize| {
        let mut run = shelter();
        let gun = give(&mut run, "glock_19");
        let magazine = give(&mut run, "glockmag");
        for _ in 0..packs {
            give(&mut run, "9mm");
        }
        run.mission.world.replace_starting_weapon(gun).unwrap();
        let desk = Table::new(&run);
        (run, desk, gun, magazine)
    };
    let (mut run, mut desk, gun, magazine) = with_packs(0);

    open(&mut desk, &mut run, "reload_item");
    assert_eq!(sheet_row(&run, gun)["letter"], "r");
    let before = run.mission.world.elapsed_moves();
    select(&mut desk, &mut run, magazine);
    desk.press(Input::Enter, &mut run);
    assert_eq!(run.mode, Mode::Move);
    assert!(run.report.is_some(), "the missing ammunition is told");
    assert_eq!(run.mission.world.elapsed_moves(), before);

    let (mut run, mut desk, _, magazine) = with_packs(1);
    open(&mut desk, &mut run, "reload_item");
    select(&mut desk, &mut run, magazine);
    desk.press(Input::Enter, &mut run);
    assert_eq!(run.mode, Mode::Move);
    assert!(run.mission.world.magazine_load(magazine).unwrap().1 > 0);

    let (mut run, mut desk, gun, magazine) = with_packs(2);
    open(&mut desk, &mut run, "reload_item");
    select(&mut desk, &mut run, magazine);
    desk.press(Input::Enter, &mut run);
    assert!(current(&run, Language::En).unwrap().rows.len() > 1);
    let copy = reload(&run);
    assert_same(&run, &copy, "ammunition of the chosen magazine");
    desk.press(Input::Esc, &mut run);
    assert_eq!(run.mode, Mode::Move);
    assert_eq!(run.mission.world.magazine_load(magazine), None);

    // The key that opened the list takes the wielded gun.
    let world = &mut run.mission.world;
    let pack = world.reload_offers(magazine)[0].source.id;
    world.reload_selected(magazine, pack, Some(3)).unwrap();
    open(&mut desk, &mut run, "reload_item");
    desk.press(Input::Char('r'), &mut run);
    let world = &run.mission.world;
    let held = world.wielded_ranged().unwrap();
    assert_eq!(world.weapon_instance(), Some(gun));
    assert_eq!(held.magazine_id, Some(magazine));
}

/// What: U on a full magazine. Why: BN empties the chosen item at once. How:
/// the window names it, Enter empties it and a replay gives the same world.
#[test]
fn unload_empties_the_chosen_item_at_once() {
    let mut run = shelter();
    let magazine = give(&mut run, "glockmag");
    let pack = give(&mut run, "9mm");
    let world = &mut run.mission.world;
    world.reload_selected(magazine, pack, Some(3)).unwrap();
    let mut desk = Table::new(&run);
    open(&mut desk, &mut run, "unload");
    assert!(sheet_row(&run, pack).is_null());
    assert_same(&run, &reload(&run), "unload list");
    select(&mut desk, &mut run, magazine);
    desk.press(Input::Enter, &mut run);
    assert_eq!(run.mode, Mode::Move);
    assert_eq!(run.mission.world.magazine_load(magazine), None);
    assert!(run.commands().contains("{unload-item:"));
}

/// What: the "Use item" window. Why: BN names the action of an item, keeps a
/// refused one with its reason and asks only about the uses of the chosen
/// item. How: a phone with many uses, a baton and a tool that is refused.
#[test]
fn use_item_names_actions_and_refusals() {
    let mut run = shelter();
    let phone = give(&mut run, "smart_phone");
    let baton = give(&mut run, "baton");
    let mut desk = Table::new(&run);
    open(&mut desk, &mut run, "apply");
    assert_eq!(sheet_row(&run, phone)["figures"][0], "…");
    assert!(sheet_row(&run, phone)["denial"].is_null());
    let label = sheet_row(&run, baton)["figures"][0].clone();
    assert!(!label.as_str().unwrap().is_empty());

    select(&mut desk, &mut run, phone);
    desk.press(Input::Enter, &mut run);
    let page = current(&run, Language::En).unwrap();
    assert!(page.title.starts_with("What to do with your"));
    let uses = run.mission.world.item_uses();
    let own = uses.iter().filter(|it| it.item == phone).count();
    assert_eq!(page.rows.len(), own);
    assert_same(&run, &reload(&run), "uses of one item");
    desk.press(Input::Esc, &mut run);
    assert_eq!(run.mode, Mode::Move);

    // Refused uses stay in the list. Enter says why and changes nothing.
    let refused = {
        let world = &run.mission.world;
        let uses = world.item_uses();
        let single = |id| uses.iter().filter(|it| it.item == id).count() == 1;
        let found = uses
            .iter()
            .find(|it| it.item != 0 && it.denial.is_some() && single(it.item));
        found.map(|it| it.item)
    }
    .unwrap_or_else(|| give(&mut run, "chainsaw_off"));
    open(&mut desk, &mut run, "apply");
    let row = sheet_row(&run, refused);
    assert!(!row["denial"].as_str().unwrap().is_empty(), "{row}");
    select(&mut desk, &mut run, refused);
    let before = run.commands().to_owned();
    desk.press(Input::Enter, &mut run);
    assert_eq!(run.item_action(), Some("apply"));
    assert!(run.report.is_some());
    assert_eq!(run.commands(), before);
    check_frames(&run, |lang| vec![lang.text("물품 사용", "Use item").into()]);
}

/// What: the "Use item" window lists the tools that ask for a square, open a
/// menu or act at once, and the page of one item has the uses of no other.
/// Why: these uses have a list of their own, which the window left out. How:
/// a voltmeter with one use, a toolkit with four (its saw gives two) and a
/// radio that has a use in both lists, chosen with the real keys.
#[test]
fn use_item_lists_the_tools_of_the_work_engine() {
    let mut run = shelter();
    let [meter, toolkit, radio] =
        ["voltmeter", "plumber_toolkit", "radio"].map(|id| give(&mut run, id));
    let mut desk = Table::new(&run);
    open(&mut desk, &mut run, "apply");
    let label = |run: &Session, id| sheet_row(run, id)["figures"][0].clone();
    assert_eq!(label(&run, meter), "Measure grid power");
    assert_eq!(label(&run, toolkit), "…");
    assert_eq!(label(&run, radio), "…");
    select(&mut desk, &mut run, toolkit);
    desk.press(Input::Enter, &mut run);
    let page = current(&run, Language::En).unwrap();
    let names: Vec<_> = page.rows.iter().map(|row| row.cells[0].as_str()).collect();
    assert_eq!(
        names,
        [
            "Cut metal",
            "Saw down barrel",
            "Check fluid grid connections",
            "Modify fluid grid connections"
        ]
    );
    desk.press(Input::Esc, &mut run);
    open(&mut desk, &mut run, "apply");
    select(&mut desk, &mut run, meter);
    desk.press(Input::Enter, &mut run);
    let page = current(&run, Language::En).unwrap();
    assert_eq!(page.title, "Do you want to modify grid connections?");
    assert_same(&run, &reload(&run), "the page of a tool");

    // The only use of a folded vehicle needs no question.
    let mut run = shelter();
    let board = give(&mut run, "folding_skateboard");
    let mut desk = Table::new(&run);
    open(&mut desk, &mut run, "apply");
    select(&mut desk, &mut run, board);
    desk.press(Input::Enter, &mut run);
    assert_eq!(run.mode, Mode::Move);
    assert!(run.mission.world.instance(board).is_none());
}

/// What: a use that finds no target closes the menu and says why. Why: the
/// browser showed only "That cannot be done right now." and kept the menu. How:
/// choose "Cut metal" of a hacksaw, which also saws barrels, on a bare floor.
#[test]
fn a_refused_use_of_the_menu_says_why() {
    let mut run = shelter();
    let saw = give(&mut run, "hacksaw");
    let mut desk = Table::new(&run);
    open(&mut desk, &mut run, "apply");
    select(&mut desk, &mut run, saw);
    desk.press(Input::Enter, &mut run);
    let page = current(&run, Language::En).unwrap();
    assert_eq!(page.rows[0].cells[0], "Cut metal");
    desk.press(Input::Enter, &mut run);
    assert_eq!(run.mode, Mode::Move);
    let last = run.visible_messages().last().unwrap().1;
    assert_eq!(
        last.message.text(Language::En),
        "There is no metal to cut up nearby."
    );
}

/// What: the columns of R and (. Why: BN tells what a book trains, for how
/// long, and why it cannot be read, and the parts of a dismantled item. How:
/// a book above the skill of the reader and one that anyone reads.
#[test]
fn books_and_parts_have_the_columns_of_bn() {
    let mut run = shelter();
    let hard = give(&mut run, "textbook_chemistry");
    let easy = give(&mut run, "manual_pistol");
    let phone = give(&mut run, "smart_phone");
    let mut desk = Table::new(&run);
    open(&mut desk, &mut run, "read");
    let row = sheet_row(&run, easy);
    assert!(row["denial"].is_null(), "{row}");
    assert!(
        row["figures"][0].as_str().unwrap().contains(" to "),
        "{row}"
    );
    assert!(!row["figures"][2].as_str().unwrap().is_empty(), "{row}");
    let row = sheet_row(&run, hard);
    assert!(row["denial"]
        .as_str()
        .unwrap()
        .contains("needed to understand"));
    select(&mut desk, &mut run, hard);
    desk.press(Input::Enter, &mut run);
    assert_eq!(run.item_action(), Some("read"));
    assert!(run.report.is_some());
    assert_eq!(run.mission.world.elapsed_moves(), 0);
    desk.press(Input::Esc, &mut run);

    open(&mut desk, &mut run, "disassemble");
    let row = sheet_row(&run, easy);
    assert!(
        row["figures"][0].as_str().unwrap().contains("paper"),
        "{row}"
    );
    assert!(!row["figures"][1].as_str().unwrap().is_empty(), "{row}");
    let row = sheet_row(&run, phone);
    let why = row["denial"].as_str().unwrap();
    assert!(why.starts_with("You need 1 tool with"), "{why}");
}
