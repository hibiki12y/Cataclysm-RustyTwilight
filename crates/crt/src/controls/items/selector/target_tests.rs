//! The item windows of r, U, a and R, from the first key to the save.
use super::*;
use crate::{
    client::{
        tests::{assert_same, shelter, Table},
        Command, Input, Refused,
    },
    controls::gear_testing::{check_frames, game, give, packed, reload},
    mission::CampaignRules,
    view::panels::current,
};
use crt_core::Direction;

fn open(desk: &mut Table, run: &mut Session<'static>, id: &str) {
    desk.done(Command::Action { id: id.into() }, run);
    assert_eq!(run.item_action(), Some(id));
}

fn sheet_row(run: &Session, id: u64) -> serde_json::Value {
    let shown = crate::view::snapshot::Snapshot::for_web(run, Default::default(), Language::En);
    let sheet = serde_json::to_value(shown.inventory).unwrap();
    let rows = sheet["rows"].as_array().unwrap();
    // A copy from the start of the game may stand for the line.
    let id = run.line_of(id).map_or(id, |line| line.item().id);
    let id = id.to_string();
    let row = rows.iter().find(|row| row["id"] == id.as_str());
    row.unwrap_or(&serde_json::Value::Null).clone()
}

fn select(desk: &mut Table, run: &mut Session<'static>, id: u64) {
    let pick = sheet_row(run, id)["pick"].clone();
    desk.done(serde_json::from_value(pick).unwrap(), run);
    assert!(run.line_of(id).unwrap().has(run.menu.id.unwrap()));
}

/// An imported survivor with two servings of water in a bottle in the pack.
fn imported_with_water() -> (Session<'static>, u64) {
    let mut run = crate::tests::traps::with_tools("", 42, "t_floor", &["rock"]);
    let world = &mut run.mission.world;
    let at = world.player().neighbor(crt_core::Direction::East).unwrap();
    let bottle = world.place_single_by_id(at, "bottle_plastic").unwrap();
    let water = world.map().catalog().item_kind("water_clean").unwrap();
    world.place_liquid(bottle, water, 2).unwrap();
    world.apply(Action::Pickup(bottle));
    assert!(world.instance(bottle).unwrap().position.is_none());
    (run, bottle)
}

/// The question about a drink in the plain pack list starts on No, and only Yes
/// drinks. The keys of BN's LEFT and RIGHT once closed the question, after which
/// Enter dropped the bottle, and a period drank although No was chosen. Press each
/// key, look at the chosen answer, save, and answer with Enter.
#[test]
fn imported_pack_drinks_only_after_yes() {
    let chosen = |run: &Session| {
        let shown = crate::view::snapshot::Snapshot::for_web(run, Default::default(), Language::En);
        shown.question.and_then(|it| it.chosen)
    };
    let (mut run, bottle) = imported_with_water();
    let before = run.mission.world.elapsed_moves();
    let mut desk = Table::new(&run);
    desk.type_keys(&format!(";{bottle}"), &mut run);
    // Escape also closes the plain list behind the question.
    for key in [Input::Enter, Input::Char('.'), Input::Char('n'), Input::Esc] {
        let mut copy = reload(&run);
        desk.press(Input::Char('!'), &mut copy);
        assert_eq!(chosen(&copy), Some(1));
        desk.press(key, &mut copy);
        assert!(!copy.menu.confirm_meal, "{key:?}");
        assert_eq!(copy.menu.id.is_none(), key == Input::Esc, "{key:?}");
        assert_eq!(copy.mission.world.contents(bottle).unwrap().charges, 2);
        assert!(copy.commands().is_empty());
    }
    assert_eq!(run.mission.world.elapsed_moves(), before);
    assert!(run.commands().is_empty());
    desk.press(Input::Char('!'), &mut run);
    for key in [
        Input::Left,
        Input::Right,
        Input::Char('h'),
        Input::Char('l'),
        Input::Char('4'),
        Input::Char('6'),
    ] {
        let mut copy = reload(&run);
        desk.press(key, &mut copy);
        assert_eq!(chosen(&copy), Some(0), "{key:?}");
        desk.press(Input::Enter, &mut copy);
        let world = &copy.mission.world;
        assert_eq!(world.contents(bottle).unwrap().charges, 1);
        assert!(world.instance(bottle).unwrap().position.is_none());
        assert_eq!(copy.commands(), format!(";{bottle}!."));
    }
}

/// E must not drop worn clothing in a BN world. Take a full bottle, open
/// the web selector, cancel its warning and confirm it once after a reload.
#[test]
fn imported_world_eat_keeps_clothes_and_drinks_one_charge() {
    let (mut run, bottle) = imported_with_water();
    let world = &run.mission.world;
    let pack = world.instances().find(|it| it.equipped).unwrap();
    let before = world.elapsed_moves();
    let mut desk = Table::new(&run);
    open(&mut desk, &mut run, "eat");
    assert!(sheet_row(&run, pack.id).is_null());
    select(&mut desk, &mut run, bottle);
    desk.press(Input::Enter, &mut run);
    assert!(run.menu.confirm_meal);
    let shown = crate::view::snapshot::Snapshot::for_web(&run, Default::default(), Language::En);
    let question = shown.question.unwrap();
    assert_eq!(question.title, "Drink your clean water anyway?");
    let korean = crate::view::snapshot::Snapshot::for_web(&run, Default::default(), Language::Ko);
    assert_eq!(
        korean.question.unwrap().title,
        "그래도 깨끗한 물을(를) 마실까요?"
    );
    let stale = Command::Action {
        id: format!("inventory/eat/{bottle}"),
    };
    desk.refused(stale, &mut run, Refused::NotNow);
    desk.done(question.answers[1].pick.clone(), &mut run);
    assert_eq!(run.item_action(), Some("eat"));
    assert_eq!(run.mission.world.contents(bottle).unwrap().charges, 2);
    assert_eq!(run.mission.world.elapsed_moves(), before);
    assert!(run.commands().is_empty());
    desk.press(Input::Enter, &mut run);
    let mut copy = reload(&run);
    desk.done(question.answers[0].pick.clone(), &mut copy);
    let world = &copy.mission.world;
    assert_eq!(world.contents(bottle).unwrap().charges, 1);
    assert_eq!(world.instance(pack.id), Some(pack));
    assert!(world.instance(bottle).unwrap().position.is_none());
    assert_eq!(copy.commands(), format!(";{bottle}!."));
}

/// An imported survivor can choose an injured limb with a. Cancel once to
/// guard against automatic use, then wrap the less damaged leg from the pack.
#[test]
fn imported_character_apply_asks_before_using_one_bandage() {
    use crt_core::{BnSave, BodyPart};
    let (data, maps) = crate::client::tests::checkout();
    let raw = serde_json::json!({"turn": 43200, "player": {"name": "Ray", "str_max": 8,
        "dex_max": 8, "int_max": 8, "per_max": 8, "stamina": 8000,
        "worn": [{"typeid":"backpack"}],
        "inv": [{"typeid":"bandages","charges":3}]}});
    let save = BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
    let start = crate::mission::Start {
        campaign: true,
        seed: Some(42),
        bn_import: Some(&save),
        ..Default::default()
    };
    let mut run = Session::new(start.build(data, Some(maps)).unwrap());
    let world = &mut run.mission.world;
    world.injure(BodyPart::ArmL, 24).unwrap();
    world.injure(BodyPart::LegL, 18).unwrap();
    let id = world
        .instances()
        .find(|it| it.kind == Item::Bandage && it.position.is_none())
        .unwrap()
        .id;
    let mut desk = Table::new(&run);
    let choose = |desk: &mut Table, run: &mut Session<'static>| {
        open(desk, run, "apply");
        select(desk, run, id);
        desk.press(Input::Enter, run);
        let list = current(run, Language::En).unwrap();
        assert!(list.actions.iter().any(|a| a.key == Some('5')));
    };
    choose(&mut desk, &mut run);
    desk.press(Input::Esc, &mut run);
    assert_eq!(run.mode, Mode::Move);
    assert_eq!(run.mission.world.item_units(id), 3);
    assert_eq!(run.mission.world.elapsed_moves(), 0);
    assert!(run.commands().is_empty());
    choose(&mut desk, &mut run);
    desk.press(Input::Char('5'), &mut run);
    let world = &run.mission.world;
    assert_eq!(world.item_units(id), 2);
    assert!(world.instance(id).unwrap().position.is_none());
    let injuries = world.injuries().unwrap();
    assert!(injuries.part(BodyPart::LegL).bandaged);
    assert!(!injuries.part(BodyPart::ArmL).bandaged);
}

/// Keep old campaign drops replayable. Only accept the new selectors on
/// an idle map and make sure a filter cannot turn back into an item pick.
#[test]
fn campaign_item_commands_respect_prompts_and_keep_drop_replays() {
    let start = || game(CampaignRules::default(), &["apple"]);
    let (mut run, ids) = start();
    let id = ids[0];
    let mut desk = Table::new(&run);
    let action = |id: &str| Command::Action { id: id.into() };
    desk.refused(action("drop"), &mut run, Refused::NotNow);
    desk.slots.select(Some(0));
    desk.refused(action("eat"), &mut run, Refused::NotNow);
    desk.slots.select(None);
    open(&mut desk, &mut run, "eat");
    desk.refused(action("apply"), &mut run, Refused::NotNow);
    desk.press(Input::Char('/'), &mut run);
    assert!(run.item_filter_editor().is_some());
    assert!(sheet_row(&run, id)["pick"].is_null());
    desk.press(Input::Esc, &mut run);
    desk.press(Input::Esc, &mut run);
    assert_eq!(run.mode, Mode::Move);
    assert!(run.commands().is_empty());

    desk.type_keys(&format!(";{id}"), &mut run);
    assert!(!run.show_inventory_sheet());
    desk.press(Input::Enter, &mut run);
    assert_eq!(run.commands(), format!(";{id}*1."));
    let world = &run.mission.world;
    assert_eq!(world.instance(id).unwrap().position, Some(world.player()));
    let (mut replay, _) = start();
    replay.replay(run.commands()).unwrap();
    assert_same(&run, &replay, "explicit drop");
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

/// What: an item with a single use asks its own question at once, and one that
/// refuses only when it is used says why and closes the window. Why: BN
/// (`avatar::invoke_item`) has no menu for a single use, and draws only those
/// items gray that `can_use` or the charges refuse. How: set up a brazier,
/// open the page of an RC mod, then use contact lenses with good eyes and an
/// empty tazer.
#[test]
fn a_single_use_needs_no_menu() {
    let mut run = shelter();
    let ids = ["brazier", "radio_mod", "contacts", "tazer"].map(|id| give(&mut run, id));
    let [brazier, radio_mod, lenses, tazer] = ids;
    let mut desk = Table::new(&run);
    let apply = |desk: &mut Table, run: &mut Session<'static>, id| {
        open(desk, run, "apply");
        select(desk, run, id);
        let denial = sheet_row(run, id)["denial"].clone();
        desk.press(Input::Enter, run);
        denial
    };

    assert!(apply(&mut desk, &mut run, brazier).is_null());
    let panel = run.panel().unwrap();
    assert!(panel.cursor.is_some() && panel.pages.is_empty());
    assert_same(&run, &reload(&run), "the square of a brazier");
    desk.press(Input::Esc, &mut run);
    assert_eq!(run.mode, Mode::Move, "Esc leaves the question");
    apply(&mut desk, &mut run, brazier);
    let here = run.mission.world.player();
    let free = |way: &Direction| {
        let at = here.neighbor(*way);
        at.is_some_and(|at| {
            run.mission
                .world
                .clone()
                .deploy_furniture(brazier, at)
                .is_ok()
        })
    };
    let ways = [
        (Direction::East, Input::Right),
        (Direction::West, Input::Left),
        (Direction::North, Input::Up),
        (Direction::South, Input::Down),
    ];
    let way = ways.into_iter().find(|(way, _)| free(way)).unwrap().1;
    desk.press(way, &mut run);
    assert_eq!(run.mode, Mode::Move);
    assert!(run.mission.world.instance(brazier).is_none());

    apply(&mut desk, &mut run, radio_mod);
    assert_eq!(run.panel().unwrap().pages.len(), 1);
    desk.press(Input::Esc, &mut run);
    assert_eq!(run.mode, Mode::Move, "no list stands behind the page");

    assert!(apply(&mut desk, &mut run, lenses).is_null());
    assert_eq!(run.mode, Mode::Move);
    let newest = run.visible_messages().next().unwrap().1;
    let words = newest.message.text(Language::En);
    assert_eq!(words, "Your vision is fine already.");

    let denial = apply(&mut desk, &mut run, tazer);
    assert!(denial.as_str().unwrap().contains("charge"), "{denial}");
    assert_eq!(run.item_action(), Some("apply"), "gray items stay");
}

/// What: an autoclave on the floor is used where it stands. Why: nobody lifts
/// one, and the window takes the other things from the floor first. How:
/// use the one beside the survivor, who has no implant to clean.
#[test]
fn an_autoclave_is_used_from_the_floor() {
    let mut run = shelter();
    let world = &mut run.mission.world;
    let mut around = crt_core::Direction::ALL.into_iter();
    let at = around.find_map(|way| {
        let at = world.player().neighbor(way)?;
        world.map().at(at)?.move_cost().map(|_| at)
    });
    let at = at.expect("a free square");
    let autoclave = world.place_single_by_id(at, "autoclave").unwrap();
    let mut desk = Table::new(&run);
    open(&mut desk, &mut run, "apply");
    // The row says why it cannot work now, so take the step after it.
    select(&mut desk, &mut run, autoclave);
    run.use_from_ground(autoclave).unwrap();
    assert_eq!(run.mode, Mode::Move);
    let last = run.visible_messages().last().unwrap().1;
    let said = last.message.text(Language::En);
    assert_eq!(said, "You don't have any devices to sterilize.");
    let place = run.mission.world.instance(autoclave).unwrap().position;
    assert_eq!(place, Some(at));
}

/// What: the columns of R and (. Why: BN tells what a book trains, for how
/// long, whether it is fun and why it cannot be read, and the parts of a
/// dismantled item. How: a book above the skill of the reader, one that anyone
/// reads and a novel.
#[test]
fn books_and_parts_have_the_columns_of_bn() {
    let mut run = shelter();
    let hard = give(&mut run, "textbook_chemistry");
    let easy = give(&mut run, "manual_pistol");
    let novel = give(&mut run, "novel_scifi");
    let phone = give(&mut run, "smart_phone");
    // The phone starts charged. An empty one reaches the tool requirement.
    run.mission.world.set_initial_charge(phone, 0).unwrap();
    // The curtains of the shelter are closed, so a fire gives the light.
    let world = &mut run.mission.world;
    let mut around = crt_core::Direction::ALL.into_iter();
    let fire = around.find_map(|way| {
        let at = world.player().neighbor(way)?;
        world.add_field(at, crt_core::FieldKind::Fire, 3).ok()
    });
    assert!(fire.is_some() && !world.too_dark_to_read());
    let mut desk = Table::new(&run);
    open(&mut desk, &mut run, "read");
    let row = sheet_row(&run, easy);
    assert!(row["denial"].is_null(), "{row}");
    assert!(
        row["figures"][0].as_str().unwrap().contains(" to "),
        "{row}"
    );
    assert!(!row["figures"][3].as_str().unwrap().is_empty(), "{row}");
    assert_eq!(sheet_row(&run, novel)["figures"][2], "+2");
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

/// What: a and w list the ground within one square. Why: BN opens both
/// windows with radius 1, picks the item up and goes on with it. How: a
/// baton beside the player is wielded, another one there is extended, and
/// the history makes the same world again.
#[test]
fn the_ground_in_reach_can_be_used_and_wielded() {
    let start = || {
        let mut run = shelter();
        let world = &mut run.mission.world;
        let here = world.player();
        let at = crt_core::Direction::ALL
            .into_iter()
            .filter_map(|dir| here.neighbor(dir))
            .find(|&at| world.can_pick_up_at(at) && world.map().standing_cost(at).is_some())
            .unwrap();
        let ids = ["baton", "baton"].map(|id| world.place_single_by_id(at, id).unwrap());
        (run, ids)
    };
    let (mut run, [baton, other]) = start();
    let mut desk = Table::new(&run);
    open(&mut desk, &mut run, "wield");
    let row = sheet_row(&run, baton);
    assert_eq!(row["source"], "ground", "{row}");
    assert!(row["denial"].is_null(), "{row}");
    assert!(!row["figures"][1].as_str().unwrap().is_empty(), "{row}");
    select(&mut desk, &mut run, baton);
    assert_same(&run, &reload(&run), "a row on the ground");
    desk.press(Input::Enter, &mut run);
    assert_eq!(run.mission.world.weapon_instance(), Some(baton));
    assert_eq!(run.mode, Mode::Move);

    open(&mut desk, &mut run, "apply");
    let row = sheet_row(&run, other);
    assert_eq!(row["source"], "ground", "{row}");
    assert!(!row["figures"][0].as_str().unwrap().is_empty(), "{row}");
    select(&mut desk, &mut run, other);
    desk.press(Input::Enter, &mut run);
    let world = &run.mission.world;
    let it = world.instance(other).unwrap();
    assert_eq!(it.position, None);
    assert_eq!(world.item_id(it.kind), "baton-extended");

    let (mut again, _) = start();
    again.replay(run.commands()).unwrap();
    assert_same(&run, &again, "commands on the ground");

    // The wielded weapon stays in the list. BN puts it away.
    open(&mut desk, &mut run, "wield");
    select(&mut desk, &mut run, baton);
    desk.press(Input::Enter, &mut run);
    assert_eq!(run.mission.world.weapon_instance(), None);
}

/// What: w keeps a weapon that cannot be taken, with the reason. Why: BN
/// `Character::can_wield` gives it in the list. How: a shield that hinders
/// the hands and a weapon for two of them, in both languages.
#[test]
fn wield_tells_why_a_weapon_stays_down() {
    let mut run = shelter();
    let sword = give(&mut run, "zweihander");
    let shield = give(&mut run, "shield_riot");
    let world = &mut run.mission.world;
    assert!(matches!(
        world.apply(Action::ToggleInstance(shield)),
        Outcome::Worn(_)
    ));
    assert_eq!(
        world.wield_check(sword),
        Some(Err(crt_core::WieldDenial::HandsHindered))
    );
    let mut desk = Table::new(&run);
    open(&mut desk, &mut run, "wield");
    let row = sheet_row(&run, sword);
    let why = "Something you are wearing hinders the use of both hands.";
    assert_eq!(row["denial"], why);
    select(&mut desk, &mut run, sword);
    desk.press(Input::Enter, &mut run);
    assert_eq!(run.item_action(), Some("wield"));
    assert!(run.report.is_some());
    assert_eq!(run.mission.world.weapon_instance(), None);
}

/// What: t also offers a garment that is worn. Why: BN `plthrow` lists the
/// whole inventory and takes the garment off. How: wear a hat, choose it in
/// the list, throw it and look for it on the floor. A game with the rules of
/// an older release refuses it, so that its saved commands stay the same.
#[test]
fn throw_takes_a_worn_garment_off() {
    let mut run = shelter();
    let hat = give(&mut run, "hat_ball");
    let world = &mut run.mission.world;
    let wear = Action::ToggleInstance(hat);
    assert!(matches!(world.apply(wear), Outcome::Worn(_)));
    let mut desk = Table::new(&run);
    open(&mut desk, &mut run, "throw");
    assert_eq!(sheet_row(&run, hat)["source"], "worn");
    select(&mut desk, &mut run, hat);
    desk.press(Input::Enter, &mut run);
    assert_eq!(run.mode, Mode::Aim, "the target comes next");

    let world = &mut run.mission.world;
    let here = world.player();
    let target = crt_core::Direction::ALL
        .into_iter()
        .filter_map(|way| here.neighbor(way))
        .find(|&at| world.throw_preview(hat, at).is_ok())
        .unwrap();
    let throw = Action::Throw { id: hat, target };
    assert_eq!(world.apply(throw), Outcome::Thrown);
    assert!(world.worn_armor_ids().all(|id| id != hat));
    assert!(world.instance(hat).unwrap().position.is_some());

    let last = crt_core::Wave::of_release("0.209.0").unwrap();
    let (mut old, ids) = game(CampaignRules::Wave(last), &["hat_ball"]);
    let hat = ids[0];
    let world = &mut old.mission.world;
    assert!(matches!(
        world.apply(Action::ToggleInstance(hat)),
        Outcome::Worn(_)
    ));
    assert!(!world.can_throw(hat));
}

/// What: `w` on a holster with a pistol, worn or on the floor, asks whether
/// to draw it. Yes draws it and leaves the holster where it is. No and Esc take
/// the holster in hand with the pistol in it.
/// Why: BN `avatar_action::wield` asks this and invokes the holster in place.
/// How: choose the holster in the list, reload the open question, answer it
/// and make the same world again from the history.
#[test]
fn w_on_a_holster_offers_the_pistol_in_it() {
    for (lies, answer, draws) in [
        (true, Input::Char('y'), true),
        (true, Input::Char('n'), false),
        (true, Input::Esc, false),
        (false, Input::Char('y'), true),
        (false, Input::Esc, false),
    ] {
        let start = || {
            let mut run = shelter();
            let holster = give(&mut run, "bholster");
            let gun = give(&mut run, "glock_19");
            let world = &mut run.mission.world;
            world.holster_item(holster, gun).unwrap();
            let change = match lies {
                true => Action::Drop {
                    id: holster,
                    count: 1,
                    position: world.player(),
                },
                false => Action::ToggleInstance(holster),
            };
            world.apply(change);
            assert_eq!(world.instance(holster).unwrap().equipped, !lies);
            (run, holster, gun)
        };
        let (mut run, holster, gun) = start();
        let place = run.mission.world.instance(holster).unwrap().position;
        let mut desk = Table::new(&run);
        open(&mut desk, &mut run, "wield");
        select(&mut desk, &mut run, holster);
        desk.press(Input::Enter, &mut run);
        let list = current(&run, Language::En).unwrap();
        assert_eq!(list.title, "Draw Glock 19 from deep concealment holster?");
        assert_same(&run, &reload(&run), "the open question");
        desk.press(answer, &mut run);
        assert_eq!(run.mode, Mode::Move);
        let world = &run.mission.world;
        assert_eq!(
            world.weapon_instance(),
            Some(if draws { gun } else { holster })
        );
        assert_eq!(world.nested(holster).next().is_none(), draws);
        if draws {
            assert_eq!(world.instance(holster).unwrap().position, place);
        }
        let (mut again, ..) = start();
        again.replay(run.commands()).unwrap();
        assert_same(&run, &again, "the answer");
    }
}

/// What: `w` with a full bag asks where the held item goes, and then takes
/// the chosen thing of the bag or of the floor. The held item itself can be
/// put away in the same way.
/// Why: BN `Character::unwield` lists every place of `dispose_item`. The list
/// here only said that there is no room.
/// How: hold a hammer, a satchel or a pistol with its holster on, fill the
/// bag with rocks, choose the knife, reload the question, answer it and make
/// the same world again from the history.
#[test]
fn w_with_a_full_bag_asks_where_the_held_item_goes() {
    for (held, key, chosen, lies) in [
        ("hammer", '2', "pockknife", false),
        ("hammer", '2', "pockknife", true),
        ("hammer", '2', "hammer", false),
        ("fanny", '3', "pockknife", false),
        ("glock_19", '4', "pockknife", false),
    ] {
        let start = || {
            let (mut run, _, ids) = packed(&["fanny", "bholster"], &[held, "pockknife"]);
            let world = &mut run.mission.world;
            assert!(matches!(
                world.apply(Action::Wield(ids[0])),
                Outcome::Wielded(_)
            ));
            let here = world.player();
            let at = Direction::ALL
                .into_iter()
                .filter_map(|dir| here.neighbor(dir))
                .find(|&at| world.can_pick_up_at(at) && world.map().standing_cost(at).is_some())
                .unwrap();
            if lies {
                let (id, count, position) = (ids[1], 1, at);
                let drop = Action::Drop {
                    id,
                    count,
                    position,
                };
                assert!(matches!(world.apply(drop), Outcome::Dropped(_)));
            }
            loop {
                let rock = world.place_single_by_id(at, "rock").unwrap();
                if !matches!(world.apply(Action::Pickup(rock)), Outcome::PickedUp(_)) {
                    break;
                }
            }
            (run, ids[0], ids[1])
        };
        let (mut run, old, knife) = start();
        let holster = run.mission.world.worn_armor_ids().last().unwrap();
        let target = if chosen == held { old } else { knife };
        assert_eq!(run.mission.world.weapon_instance(), Some(old));
        let mut desk = Table::new(&run);
        open(&mut desk, &mut run, "wield");
        assert!(sheet_row(&run, target)["denial"].is_null());
        select(&mut desk, &mut run, target);
        let selected = run.menu.id.unwrap();
        desk.press(Input::Enter, &mut run);
        let list = current(&run, Language::En).unwrap();
        assert!(list.title.starts_with("Stop wielding"), "{}", list.title);
        assert!(!list.rows[0].enabled, "the bag is full");
        assert!(list.rows[key as usize - '1' as usize].enabled);
        check_frames(&run, |language| {
            vec![language.text("물건 버리기", "Drop item").to_owned()]
        });
        let mut run = {
            let copy = reload(&run);
            assert_same(&run, &copy, "the open question");
            copy
        };
        Table::new(&run).press(Input::Char(key), &mut run);
        assert_eq!(run.mode, Mode::Move);
        let world = &run.mission.world;
        let now = (target != old).then_some(selected);
        assert_eq!(world.weapon_instance(), now, "{held} {chosen}");
        match key {
            '2' => assert_eq!(world.instance(old).unwrap().position, Some(world.player())),
            '3' => assert!(world.worn_armor_ids().any(|id| id == old)),
            _ => assert!(world.nested(holster).any(|it| it.id == old)),
        }
        let (mut again, ..) = start();
        again.replay(run.commands()).unwrap();
        assert_same(&run, &again, "the answer");
    }
}
