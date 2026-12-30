use super::*;
use crate::{
    client::{
        status::status,
        tests::{assert_same, shelter, Table},
        Command, Input, Refused,
    },
    controls::gear_testing::{give, reload},
    view::{snapshot::Snapshot, Language},
};
use crt_core::Direction;
use serde_json::Value;

pub(super) fn action(id: &str) -> Command {
    Command::Action { id: id.into() }
}

pub(super) fn key(ch: char) -> Command {
    action(&format!("pickup/key/{ch}"))
}

pub(super) fn empty_tiles(game: &Session) -> Vec<Point> {
    let world = &game.mission.world;
    Direction::ALL
        .into_iter()
        .filter_map(|d| world.player().neighbor(d))
        .filter(|&p| {
            world.can_drop_at(p)
                && world.map().standing_cost(p).is_some()
                && world.items_at(p).is_empty()
        })
        .collect()
}

pub(super) fn sheet(game: &Session<'static>, desk: &Table, language: Language) -> Value {
    let snap = Snapshot::for_web(game, status(&desk.slots, None, None), language);
    serde_json::to_value(snap.inventory.expect("web pickup menu")).unwrap()
}

/// g can select the only target, but BN still asks which items to take.
/// Enter without a mark and Esc after a mark must both be free.
#[test]
fn single_stack_requires_selection() {
    let mut game = shelter();
    let mut desk = Table::new(&game);
    assert!(game.pickup_targets().is_empty());
    desk.done(action("pickup_all"), &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(
        reload(&game)
            .visible_messages()
            .next()
            .unwrap()
            .1
            .message
            .text(Language::En),
        "There is nothing to pick up nearby."
    );
    let at = empty_tiles(&game)[0];
    let id = game.mission.world.place_single_by_id(at, "rock").unwrap();
    let before = game.mission.world.elapsed_moves();
    for dismiss in [Input::Enter, Input::Esc] {
        desk.done(action("pickup"), &mut game);
        assert_eq!(game.menu.pickup_at, Some(at));
        let view = sheet(&game, &desk, Language::En);
        assert_eq!(view["total"], 1);
        assert_eq!(view["rows"][0]["selection"]["hotkey"], "a");
        assert_eq!(view["pickup"]["marked"], 0);
        if dismiss == Input::Esc {
            desk.done(key('a'), &mut game);
            assert_eq!(game.menu.pickup_load(&game.mission.world).0, 1);
        }
        desk.press(dismiss, &mut game);
        assert_eq!(game.mode, Mode::Move);
        assert_eq!(game.mission.world.elapsed_moves(), before);
        assert_eq!(game.mission.world.instance(id).unwrap().position, Some(at));
        assert!(game.commands().is_empty());
    }
    desk.done(action("pickup"), &mut game);
    desk.press(Input::Right, &mut game);
    desk.press(Input::Right, &mut game);
    assert_eq!(game.menu.pickup_load(&game.mission.world).0, 1);
    desk.press(Input::Left, &mut game);
    assert_eq!(game.menu.pickup_load(&game.mission.world).0, 0);
    let view = sheet(&game, &desk, Language::Ko);
    let toggle = serde_json::from_value(view["rows"][0]["pick"].clone()).unwrap();
    desk.done(toggle, &mut game);
    desk.done(key('.'), &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.commands(), format!(",{id}."));
    assert_eq!(game.mission.world.instance(id).unwrap().position, None);
    assert!(game.mission.world.elapsed_moves() > before);
    desk.refused(key('.'), &mut game, Refused::NotNow);
}

fn stacks() -> (Session<'static>, Point, Point, u64) {
    let mut game = shelter();
    let tiles = empty_tiles(&game);
    let (a, b) = (tiles[0], tiles[1]);
    let world = &mut game.mission.world;
    world.place_item_by_id(a, "rock", 2).unwrap();
    world.place_item_by_id(b, "rock", 1).unwrap();
    let rag = world.place_single_by_id(b, "rag").unwrap();
    (game, a, b, rag)
}

/// Combine identical items from two squares, keep hidden marks through a
/// filter, then replay the exact physical pickups after a checkpoint.
#[test]
fn nearby_groups_marks_and_replays() {
    let (mut game, a, b, rag) = stacks();
    let mut desk = Table::new(&game);
    desk.done(action("pickup"), &mut game);
    assert!(game.choosing_adjacent());
    desk.press(Input::Esc, &mut game);
    desk.done(action("pickup_all"), &mut game);
    let en = sheet(&game, &desk, Language::En);
    let ko = sheet(&game, &desk, Language::Ko);
    assert_eq!(en["total"], 2);
    let rows = en["rows"].as_array().unwrap();
    let stack = rows
        .iter()
        .position(|r| r["selection"]["units"] == 3)
        .unwrap();
    assert_eq!(ko["rows"][stack]["id"], rows[stack]["id"]);
    let pick: Command = serde_json::from_value(rows[stack]["pick"].clone()).unwrap();
    desk.done(key(','), &mut game);
    assert_eq!(game.menu.pickup_load(&game.mission.world).0, 4);
    desk.done(key(','), &mut game);
    assert_eq!(game.menu.pickup_load(&game.mission.world).0, 0);
    desk.done(key('2'), &mut game);
    desk.done(pick.clone(), &mut game);
    assert_eq!(game.menu.pickup_load(&game.mission.world).0, 2);
    desk.done(key('f'), &mut game);
    desk.done(Command::Text { text: "rag".into() }, &mut game);
    desk.press(Input::Enter, &mut game);
    assert_eq!(game.menu.pickup_rows(&game.mission.world).len(), 1);
    desk.refused(pick, &mut game, Refused::NotNow);
    desk.done(key('a'), &mut game);
    let current = sheet(&game, &desk, Language::Ko);
    assert_eq!(current["rows"][0]["id"], rag.to_string());
    assert_eq!(current["pickup"]["marked"], 3);
    assert!(game.commands().is_empty());
    let mut copy = reload(&game);
    assert_same(&game, &copy, "filtered selection");
    let mut invalid = game.menu.clone();
    invalid.pickup.as_mut().unwrap().marks.insert(rag, 2);
    assert!(!invalid.valid_source(&game.mission.world, game.mode));
    desk.done(key('.'), &mut copy);
    let world = &copy.mission.world;
    let remaining = [a, b]
        .into_iter()
        .flat_map(|at| world.ground_instances_at(at))
        .collect::<Vec<_>>();
    assert_eq!(remaining.len(), 1);
    assert_eq!(world.item_id(remaining[0].kind), "rock");
    assert_eq!(world.instance(rag).unwrap().position, None);
    let (mut replay, ..) = stacks();
    replay.replay(copy.commands()).unwrap();
    assert_same(&copy, &replay, "replayed physical ids");
}

/// What: the mark of the things of others in the pickup window.
/// Why: BN puts a red `!` before them, so the player sees a theft before it.
/// How: give one of two different things to a faction and read both rows.
#[test]
fn the_things_of_others_have_a_mark() {
    let (mut game, _, _, rag) = stacks();
    let world = &mut game.mission.world;
    world.set_item_owner(rag, Some("free_merchants")).unwrap();
    let mut desk = Table::new(&game);
    desk.done(action("pickup_all"), &mut game);
    let view = sheet(&game, &desk, Language::En);
    let rows = view["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    for row in rows {
        let theirs = row["id"].as_str() == Some(&rag.to_string());
        assert_eq!(row["foreign"] == true, theirs, "{row}");
    }
}

/// What: the charge of a tool in the pickup window. Why: BN writes it behind
/// the name on the ground too, so an empty tool can stay there. How: a phone
/// and a rock on one tile, of which only the phone has a charge to tell.
#[test]
fn the_pickup_list_tells_charges() {
    let mut game = shelter();
    let at = empty_tiles(&game)[0];
    let world = &mut game.mission.world;
    let phone = world.place_single_by_id(at, "smart_phone").unwrap();
    world.place_single_by_id(at, "rock").unwrap();
    let charges = world.tool_charges(phone).unwrap();
    let charge = format!("{charges}/{}", world.tool_capacity(phone));
    let mut desk = Table::new(&game);
    desk.done(action("pickup_all"), &mut game);
    let view = sheet(&game, &desk, Language::En);
    crate::controls::gear_testing::check_frames(&game, |_| vec![charge.clone()]);
    for row in view["rows"].as_array().unwrap() {
        let told = row["id"].as_str() == Some(&phone.to_string());
        let expected = if told { charge.as_str() } else { "×1" };
        assert_eq!(row["quantity"], expected, "{row}");
    }
}

fn bandages() -> (Session<'static>, u64) {
    let mut game = shelter();
    let at = empty_tiles(&game)[0];
    let world = &mut game.mission.world;
    world.place_item(at, crt_core::Item::Bandage, 5).unwrap();
    let id = world.ground_instances_at(at).next().unwrap().id;
    assert_eq!(world.item_units(id), 5);
    (game, id)
}

/// Set and then replace a count without collecting anything. After saving,
/// collecting the split pack must match the physical pickup made by keys.
#[test]
fn pickup_quantity_replaces_one_mark_without_spending_a_turn() {
    let (mut game, id) = bandages();
    let mut desk = Table::new(&game);
    let before = game.mission.world.elapsed_moves();
    desk.done(action("pickup"), &mut game);
    desk.done(key('3'), &mut game);
    for count in [5, 1, 2, 2] {
        desk.done(action(&format!("pickup/quantity/{id}/{count}")), &mut game);
        assert_eq!(game.menu.id, Some(id));
        assert_eq!(game.menu.pickup_load(&game.mission.world).0, count);
        assert_eq!(game.menu.pickup.as_ref().unwrap().quantity, 0);
        assert_eq!(game.mission.world.item_units(id), 5);
        assert_eq!(game.mission.world.elapsed_moves(), before);
        assert!(game.commands().is_empty());
    }
    let mut resumed = reload(&game);
    desk.done(key('.'), &mut resumed);
    assert_eq!(resumed.mission.world.item_units(id), 3);
    let (mut keys, _) = bandages();
    let mut keyboard = Table::new(&keys);
    keyboard.done(action("pickup"), &mut keys);
    for ch in ['2', 'a', '.'] {
        keyboard.done(key(ch), &mut keys);
    }
    assert_same(&keys, &resumed, "touch and keyboard split the same pack");
}

/// Keep both marks and a pending number intact when the input is invalid,
/// the stack disappears behind a filter or another prompt owns the keys.
#[test]
fn pickup_quantity_rejects_a_stale_or_invalid_request() {
    let (mut game, ..) = stacks();
    let mut desk = Table::new(&game);
    desk.done(action("pickup_all"), &mut game);
    desk.done(key(','), &mut game);
    let id = game
        .menu
        .pickup_rows(&game.mission.world)
        .into_iter()
        .find(|row| row.units == 3)
        .unwrap()
        .item
        .id;
    let toggle = action(&format!("pickup/toggle/{id}"));
    desk.done(toggle.clone(), &mut game);
    desk.done(toggle, &mut game);
    desk.done(key('2'), &mut game);
    let request = format!("pickup/quantity/{id}/1");
    let refuse = |desk: &mut Table, game: &mut Session<'static>, name: &str| {
        let before = game.menu.clone();
        desk.refused(action(name), game, Refused::NotNow);
        assert_eq!(game.menu, before);
        assert!(game.commands().is_empty());
    };
    for tail in ["0", "4", "-1", "+1", "1.5", "1/2", "", "4294967296"] {
        refuse(
            &mut desk,
            &mut game,
            &format!("pickup/quantity/{id}/{tail}"),
        );
    }
    refuse(&mut desk, &mut game, "pickup/quantity/0/1");
    refuse(&mut desk, &mut game, &format!("pickup/amount/{id}/1"));
    desk.done(key('`'), &mut game);
    refuse(&mut desk, &mut game, &request);
    desk.press(Input::Esc, &mut game);
    desk.done(action(&request), &mut game);
    assert_eq!(game.menu.pickup_load(&game.mission.world).0, 2);
    desk.done(key('j'), &mut game);
    refuse(&mut desk, &mut game, &request);
    desk.done(key('k'), &mut game);
    desk.done(key('/'), &mut game);
    refuse(&mut desk, &mut game, &request);
    desk.done(Command::Text { text: "rag".into() }, &mut game);
    desk.press(Input::Enter, &mut game);
    refuse(&mut desk, &mut game, &request);
    assert_eq!(game.menu.pickup_load(&game.mission.world).0, 2);
}

/// A partial counted pack keeps the original id on the floor. Its load
/// prediction, charge balance and physical split must survive a replay.
#[test]
fn partial_pack_predicts_actual_load() {
    let (mut game, id) = bandages();
    let mut desk = Table::new(&game);
    desk.done(action("pickup"), &mut game);
    for ch in ['2', '0', '\u{8}', 'a'] {
        desk.done(key(ch), &mut game);
    }
    let (count, predicted) = game.menu.pickup_load(&game.mission.world);
    assert_eq!(count, 2);
    let mut copy = reload(&game);
    desk.done(key('.'), &mut copy);
    let world = &copy.mission.world;
    assert_eq!(world.item_units(id), 3);
    assert!(world.instance(id).unwrap().position.is_some());
    assert_eq!(world.load(), predicted);
    let (mut replay, _) = bandages();
    replay.replay(copy.commands()).unwrap();
    assert_same(&copy, &replay, "split charged pickup");
    assert_same(&copy, &reload(&copy), "split after save");
}

fn cart() -> (Session<'static>, Point, u64, u64) {
    cart_with("rock")
}

/// A cart beside the survivor with this thing in it and a rag under it.
pub(super) fn cart_with(name: &str) -> (Session<'static>, Point, u64, u64) {
    let mut game = shelter();
    let cargo = give(&mut game, name);
    let at = empty_tiles(&game)
        .into_iter()
        .find(|&at| {
            game.mission
                .world
                .spawn_vehicle("shopping_cart", at, Direction::East, 0)
                .is_ok()
        })
        .expect("room for shopping cart");
    let ground = game.mission.world.place_single_by_id(at, "rag").unwrap();
    game.replay(&format!(
        "{{transfer:{}:v}}",
        transfer::item_row(cargo).unwrap()
    ))
    .unwrap();
    assert!(game.mission.world.cargo_item(cargo).is_some());
    (game, at, cargo, ground)
}

/// g asks which source to use when both ground and vehicle cargo contain
/// items. Comma lists both in one view and never asks for a direction.
#[test]
fn choose_between_cargo_and_ground_at_one_target() {
    let (mut game, at, cargo, ground) = cart();
    let mut desk = Table::new(&game);
    assert_eq!(game.pickup_targets(), [at]);
    desk.done(action("pickup"), &mut game);
    assert_eq!(sheet(&game, &desk, Language::En)["pickup"]["cargo"], true);
    crate::controls::gear_testing::check_frames(&game, |lang| {
        vec![
            lang.text("> [1] 짐칸", "> [1] Cargo").into(),
            lang.text("[2] 바닥", "[2] Ground").into(),
        ]
    });
    let mut copy = reload(&game);
    desk.press(Input::Down, &mut copy);
    assert_eq!(sheet(&copy, &desk, Language::En)["pickup"]["cargo"], false);
    desk.press(Input::Enter, &mut copy);
    assert_eq!(
        copy.menu.pickup_rows(&copy.mission.world)[0].item.id,
        ground
    );
    desk.press(Input::Esc, &mut copy);
    desk.done(action("pickup_all"), &mut copy);
    let nearby = sheet(&copy, &desk, Language::En);
    assert_eq!(nearby["total"], 2);
    assert!(nearby["pickup"]["cargo"].is_null());
    desk.press(Input::Enter, &mut game);
    let chosen = sheet(&game, &desk, Language::En);
    assert_eq!(chosen["rows"][0]["source"], "cargo");
    assert_eq!(chosen["rows"][0]["id"], cargo.to_string());
    desk.done(key('a'), &mut game);
    let mut recovered = reload(&game);
    desk.done(key('.'), &mut recovered);
    let world = &recovered.mission.world;
    assert!(world.cargo_item(cargo).is_none());
    assert_eq!(world.instance(cargo).unwrap().position, None);
    assert_eq!(world.instance(ground).unwrap().position, Some(at));
    let (mut replay, ..) = cart();
    let offset = replay.commands().len();
    replay.replay(&recovered.commands()[offset..]).unwrap();
    assert_same(&recovered, &replay, "cargo pickup replay");
}

/// Both targets have rocks and an empty initial query. Replaying one
/// square's search against the other must leave the second list intact.
#[test]
fn a_pickup_filter_stays_on_the_selected_square() {
    let (mut game, a, b, _) = stacks();
    let mut desk = Table::new(&game);
    let open = |game: &mut Session<'static>, desk: &mut Table, at| {
        let here = game.mission.world.player();
        let dir = Direction::ALL
            .into_iter()
            .find(|&d| here.neighbor(d) == Some(at))
            .unwrap();
        desk.done(action("pickup"), game);
        desk.done(
            Command::Key {
                key: crate::controls::step_key(dir),
            },
            game,
        );
        assert_eq!(game.menu.pickup_at, Some(at));
        desk.done(key('/'), game);
    };
    open(&mut game, &mut desk, a);
    let first = sheet(&game, &desk, Language::En);
    let stale = Command::SubmitEdit {
        editor: first["editor"].as_str().unwrap().into(),
        previous: String::new(),
        text: "rock".into(),
    };
    desk.press(Input::Esc, &mut game);
    desk.press(Input::Esc, &mut game);
    open(&mut game, &mut desk, b);
    desk.refused(stale, &mut game, Refused::Text);
    assert!(game.menu.filter.is_empty() && game.editing());
    assert_eq!(game.menu.pickup_rows(&game.mission.world).len(), 2);
    assert!(game.commands().is_empty());
}

/// Open the same square twice, once for the cart and once for the floor.
/// Only the current search can filter the stacks, including after reload.
#[test]
fn a_cargo_filter_cannot_replace_a_ground_search() {
    let (mut game, _, cargo, ground) = cart();
    let history = game.commands().to_owned();
    let mut desk = Table::new(&game);
    desk.done(action("pickup"), &mut game);
    desk.done(key('1'), &mut game);
    assert!(sheet(&game, &desk, Language::En).get("editor").is_none());
    desk.done(key('/'), &mut game);
    let submit = |game: &Session<'static>, desk: &Table| {
        let view = sheet(game, desk, Language::En);
        Command::SubmitEdit {
            editor: view["editor"].as_str().unwrap().into(),
            previous: view["filter"].as_str().unwrap().into(),
            text: "rag".into(),
        }
    };
    let stale = submit(&game, &desk);
    desk.press(Input::Esc, &mut game);
    desk.press(Input::Esc, &mut game);
    desk.done(action("pickup"), &mut game);
    desk.done(key('2'), &mut game);
    desk.done(key('/'), &mut game);
    let valid = submit(&game, &desk);
    let mut game = reload(&game);
    desk.refused(stale, &mut game, Refused::Text);
    assert!(game.menu.filter.is_empty() && game.editing());
    desk.done(valid, &mut game);
    assert!(!game.editing());
    assert_eq!(game.menu.filter, "rag");
    assert_eq!(
        game.menu.pickup_rows(&game.mission.world)[0].item.id,
        ground
    );
    assert!(game.mission.world.cargo_item(cargo).is_some());
    assert_eq!(game.commands(), history);
}

/// A no-match draft stays open and Esc restores the marked rows. Reopening
/// and canceling the list must never commit a search or consume time.
#[test]
fn unmatched_filter_preserves_quantity_and_selection() {
    let (mut game, ..) = stacks();
    let mut desk = Table::new(&game);
    desk.done(action("pickup_all"), &mut game);
    desk.done(key('a'), &mut game);
    let selected = game.menu.id;
    desk.done(key('3'), &mut game);
    desk.done(key('/'), &mut game);
    desk.done(
        Command::Text {
            text: "없는 물건./2".into(),
        },
        &mut game,
    );
    desk.press(Input::Enter, &mut game);
    assert!(game.menu.editing);
    let mut copy = reload(&game);
    desk.press(Input::Esc, &mut copy);
    assert!(!copy.menu.editing);
    assert!(copy.menu.filter.is_empty());
    assert_eq!(copy.menu.id, selected);
    assert_eq!(copy.menu.pickup.as_ref().unwrap().quantity, 3);
    assert!(copy.menu.pickup_load(&copy.mission.world).0 > 0);
    desk.press(Input::Esc, &mut copy);
    assert_eq!(copy.mode, Mode::Move);
    assert_eq!(
        copy.mission.world.elapsed_moves(),
        game.mission.world.elapsed_moves()
    );
    assert!(copy.commands().is_empty());
}

/// Direct equipment checks the chosen copy first. A gun that cannot be worn
/// stays on the ground, and the committed command replays. The hands take
/// anything, so a holster has no wrong key.
#[test]
fn direct_wear_and_wield_check_the_item_before_taking_it() {
    for (name, right, wrong) in [("bholster", 'W', None), ("glock_19", 'w', Some('W'))] {
        let mut game = shelter();
        let at = empty_tiles(&game)[0];
        let id = game.mission.world.place_single_by_id(at, name).unwrap();
        let mut desk = Table::new(&game);
        let before = game.mission.world.elapsed_moves();
        desk.done(action("pickup"), &mut game);
        if let Some(wrong) = wrong {
            desk.done(key(wrong), &mut game);
        }
        assert_eq!(game.mode, Mode::Nearby);
        assert_eq!(game.mission.world.instance(id).unwrap().position, Some(at));
        assert_eq!(game.mission.world.elapsed_moves(), before);
        assert!(game.commands().is_empty());
        desk.done(key(right), &mut game);
        assert_eq!(game.mode, Mode::Move);
        assert!(game.mission.world.instance(id).unwrap().equipped, "{name}");
        assert_eq!(
            game.mission.world.weapon_instance() == Some(id),
            right == 'w'
        );
        let mut replay = shelter();
        assert_eq!(
            replay.mission.world.place_single_by_id(at, name).unwrap(),
            id
        );
        replay.replay(game.commands()).unwrap();
        assert_same(&game, &replay, name);
    }
}

/// A page turn moves the cursor without selecting a row. A two-letter
/// shortcut can cross pages and survive a save between its letters.
#[test]
fn paging_and_two_letter_shortcuts_keep_the_physical_cursor() {
    let mut game = shelter();
    let at = empty_tiles(&game)[0];
    let items: Vec<_> = game
        .mission
        .world
        .map()
        .catalog()
        .item_definitions()
        .filter(|def| {
            def.kind == "GENERIC"
                && !def.liquid
                && !def.count_by_charges
                && !def.flags.contains("HIDDEN_ITEM")
                && !def.flags.contains("NO_DROP")
                && (1..=250).contains(&def.volume_ml)
        })
        .take(LETTERS.len() + 1)
        .map(|def| def.id.clone())
        .collect();
    for item in &items {
        game.mission.world.place_single_by_id(at, item).unwrap();
    }
    let mut desk = Table::new(&game);
    desk.done(action("pickup_all"), &mut game);
    let rows = game.menu.pickup_rows(&game.mission.world);
    assert_eq!(rows.len(), LETTERS.len() + 1);
    let last = rows.last().unwrap().item.id;
    desk.done(key(']'), &mut game);
    assert_eq!(game.menu.id, Some(rows[PAGE].item.id));
    assert_eq!(sheet(&game, &desk, Language::En)["offset"], PAGE);
    crate::controls::gear_testing::check_frames(&game, |lang| {
        vec![
            format!("{}/{}", PAGE + 1, rows.len()),
            lang.text("Enter 줍기 (0)", "Enter Pick up (0)").into(),
        ]
    });
    desk.done(key('['), &mut game);
    assert_eq!(game.menu.id, Some(rows[0].item.id));
    for ch in ['`', 'b', '\u{8}', 'a', ','] {
        desk.done(key(ch), &mut game);
    }
    assert_eq!(game.menu.pickup_load(&game.mission.world).0, 0);
    let mut copy = reload(&game);
    assert_eq!(sheet(&copy, &desk, Language::En)["pickup"]["prefix"], "a");
    desk.done(key('a'), &mut copy);
    assert_eq!(copy.menu.id, Some(last));
    let sheet = sheet(&copy, &desk, Language::Ko);
    let row = sheet["rows"].as_array().unwrap().last().unwrap();
    assert_eq!(row["selection"]["hotkey"], "`aa");
    assert_eq!(row["selection"]["marked"], 1);
    assert_eq!(row["id"], last.to_string());
    assert!(copy.commands().is_empty());
}
