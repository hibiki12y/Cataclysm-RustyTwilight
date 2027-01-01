//! Exercise the command descriptors emitted by the same list as the web snapshot.
mod edge_cargo;
mod edge_ground;

use super::*;
use crate::{
    client::{
        tests::{assert_same, shelter, Table},
        Command, Input, Refused,
    },
    controls::{
        gear_testing::{give, reload},
        panels::SELECT,
    },
    view::{
        panels::{current, ListPanel},
        Language,
    },
};

fn screen(game: &Session) -> ListPanel {
    current(game, Language::En).unwrap()
}

/// Cross a real scenario boundary with recorded movement, so replay starts
/// in exactly the same shelter as the original session.
fn cross_east(game: &mut Session<'_>, edge: Point) {
    for step in game.mission.world.walking_route(edge).unwrap().steps {
        game.key(crate::controls::step_key(step)).unwrap();
    }
    assert_eq!(game.mission.world.player(), edge);
    game.key('6').unwrap();
    assert_eq!(game.mission.world.player().x, 0);
}

fn press(game: &mut Session<'static>, table: &mut Table, key: char) {
    let action = screen(game)
        .actions
        .into_iter()
        .find(|action| action.key == Some(key))
        .unwrap_or_else(|| panic!("missing action {key:?}"));
    table.done(action.pick, game);
}

fn open(game: &mut Session<'static>) -> Table {
    let mut table = Table::new(game);
    table.done(
        Command::Panel {
            id: PANEL.id.into(),
        },
        game,
    );
    table
}

fn enter_text(game: &mut Session<'static>, table: &mut Table, text: &str) {
    table.done(Command::Text { text: text.into() }, game);
    table.press(Input::Enter, game);
}

fn bag() -> (Session<'static>, [u64; 4]) {
    let mut game = shelter();
    let ids = ["rock", "rock", "rock", "rag"].map(|name| give(&mut game, name));
    (game, ids)
}

fn filter(game: &mut Session<'static>, table: &mut Table, text: &str) {
    table.press(Input::Char('/'), game);
    enter_text(game, table, text);
}

fn submit(game: &Session, text: &str) -> Command {
    let field = screen(game).edit.unwrap();
    Command::SubmitEdit {
        editor: field.editor,
        previous: field.text,
        text: text.into(),
    }
}

/// Neither pane has an explicit row yet. Switching panes invalidates a
/// delayed filter, but changing the live draft must keep its identity.
#[test]
fn filters_stay_with_the_pane_that_opened_them() {
    let (mut game, _) = bag();
    let mut table = open(&mut game);
    table.press(Input::Char('/'), &mut game);
    let stale = submit(&game, "rock");
    table.press(Input::Esc, &mut game);
    press(&mut game, &mut table, 'l');
    table.press(Input::Char('/'), &mut game);
    table.refused(stale, &mut game, Refused::Text);
    let editor = screen(&game).edit.unwrap().editor;
    assert!(screen(&game).filter.is_empty());
    table.type_keys("ro", &mut game);
    assert_eq!(screen(&game).edit.unwrap().editor, editor);
    let mut game = reload(&game);
    table.done(
        Command::SubmitEdit {
            editor,
            previous: "ro".into(),
            text: "rock".into(),
        },
        &mut game,
    );
    assert_eq!(screen(&game).filter, "rock");
    assert_eq!(screen(&game).rows.len(), 1);
    assert!(game.commands().is_empty());
}

/// Keep the same physical stack selected while changing the destination
/// and then widening the set of visible items. Neither old answer can move it.
#[test]
fn transfers_reject_a_changed_destination_or_bulk_filter() {
    let (mut game, ids) = bag();
    let before = game.mission.world.elapsed_moves();
    let mut table = open(&mut game);
    press(&mut game, &mut table, 'l');
    filter(&mut game, &mut table, "rock");
    press(&mut game, &mut table, 'm');
    let amount = submit(&game, "1");
    let row = game.panel().unwrap().row;
    assert_eq!(row, Some(ids[0] * 2));
    table.press(Input::Esc, &mut game);
    press(&mut game, &mut table, 'h');
    let adjacent = screen(&game)
        .actions
        .into_iter()
        .filter_map(|action| action.key)
        .find(|&key| matches!(key, '1'..='4' | '6'..='9'))
        .unwrap();
    press(&mut game, &mut table, adjacent);
    press(&mut game, &mut table, 'l');
    press(&mut game, &mut table, 'm');
    assert_eq!(game.panel().unwrap().row, row);
    table.refused(amount, &mut game, Refused::Text);
    assert_eq!(screen(&game).edit.unwrap().text, "");
    table.press(Input::Esc, &mut game);
    press(&mut game, &mut table, 'z');
    let all = submit(&game, "Y");
    table.press(Input::Esc, &mut game);
    press(&mut game, &mut table, 'x');
    press(&mut game, &mut table, 'z');
    assert_eq!(game.panel().unwrap().row, row);
    table.refused(all, &mut game, Refused::Text);
    assert_eq!(screen(&game).edit.unwrap().text, "");
    for id in ids {
        assert!(game.mission.world.instance(id).unwrap().position.is_none());
    }
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), before);
}

/// Choosing locations, rows and independent filters must never drop the bag
/// or switch hauling, even if a held key sends a stale choice.
#[test]
fn browsing_is_free_and_keeps_both_filters() {
    let (mut game, ids) = bag();
    let before = game.mission.world.elapsed_moves();
    let mut table = open(&mut game);
    let list = screen(&game);
    assert_eq!(list.transfer.unwrap().locations, ["5", "i"]);
    assert!(list.rows.is_empty());
    for (row, key) in [(0, '.'), (1, '.'), (1, 'f'), (1, 'h'), (0, 'v')] {
        assert!(game.pick(PANEL.id, row, key).is_err());
    }
    press(&mut game, &mut table, 'l');
    let rows = screen(&game).rows;
    assert!(rows.iter().all(|r| r.id % 2 == 0));
    let rock = rows.iter().find(|r| r.id == 2 * ids[0]).unwrap();
    table.done(rock.command.clone(), &mut game);
    let selected = screen(&game).rows.into_iter().find(|r| r.selected).unwrap();
    assert!(matches!(
        selected.command,
        Command::Choose { action: SELECT, .. }
    ));
    table.done(selected.command, &mut game);
    filter(&mut game, &mut table, "rock");
    let en = screen(&game);
    let ko = current(&game, Language::Ko).unwrap();
    assert_eq!(en.rows.len(), 1);
    assert_eq!(en.rows[0].id, ko.rows[0].id);
    assert_eq!(en.rows[0].cells[1], "×3");
    assert!(game.pick(PANEL.id, ids[3] * 2, '.').is_err());
    press(&mut game, &mut table, 'h');
    assert_eq!(screen(&game).transfer.unwrap().other_filter, "rock");
    press(&mut game, &mut table, 'a');
    filter(&mut game, &mut table, "rag");
    press(&mut game, &mut table, 'l');
    assert_eq!(screen(&game).filter, "rock");
    table.press(Input::Char('/'), &mut game);
    table.type_keys("abc", &mut game);
    assert!(screen(&game).rows.is_empty());
    game = reload(&game);
    table.press(Input::Esc, &mut game);
    assert_eq!(screen(&game).filter, "rock");
    press(&mut game, &mut table, 'e');
    assert!(screen(&game).passage.is_some());
    assert_same(&game, &reload(&game), "examining an item");
    table.press(Input::Esc, &mut game);
    assert_eq!(screen(&game).filter, "rock");
    press(&mut game, &mut table, 'x');
    assert!(screen(&game).filter.is_empty());
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert!(!game.mission.world.hauling());
}

/// Select a stack, move one physical copy, cancel a quantity and replay the
/// remaining exact count. The old row must not act on an unrelated item.
#[test]
fn single_count_and_stack_replay_as_physical_moves() {
    let (mut game, ids) = bag();
    let mut table = open(&mut game);
    press(&mut game, &mut table, 'l');
    filter(&mut game, &mut table, "rock");
    press(&mut game, &mut table, '.');
    let count = |game: &Session| {
        ids[..3]
            .iter()
            .filter(|&&id| {
                game.mission
                    .world
                    .instance(id)
                    .is_some_and(|it| it.position.is_none())
            })
            .count()
    };
    assert_eq!(count(&game), 2);
    let previous = game.commands().to_owned();
    press(&mut game, &mut table, 'm');
    assert_eq!(screen(&game).transfer.unwrap().prompt, Some(AMOUNT));
    table.type_keys("9", &mut game);
    assert!(game.key('\n').is_err());
    assert!(game.text_field().is_some());
    table.press(Input::Esc, &mut game);
    assert_eq!(game.commands(), previous);
    press(&mut game, &mut table, 'm');
    table.type_keys("1", &mut game);
    game = reload(&game);
    table.press(Input::Enter, &mut game);
    assert_eq!(count(&game), 1);
    press(&mut game, &mut table, 'g');
    assert_eq!(count(&game), 0);
    assert!(game.pick(PANEL.id, 2 * ids[0], '.').is_err());
    assert!(screen(&game).rows.is_empty());
    table.press(Input::Esc, &mut game);
    let (mut copy, _) = bag();
    copy.replay(game.commands()).unwrap();
    assert_same(&game, &copy, "quantity and whole stack");
}

/// The all-areas pane prompts for a real destination. A bulk confirmation
/// must respect the active filter, leave unrelated items and survive reload.
#[test]
fn all_asks_for_confirmation_and_honors_the_filter() {
    let (mut game, ids) = bag();
    let mut table = open(&mut game);
    press(&mut game, &mut table, 'a');
    press(&mut game, &mut table, 'l');
    filter(&mut game, &mut table, "rock");
    press(&mut game, &mut table, '.');
    assert_eq!(screen(&game).transfer.unwrap().prompt, Some(DEST_ONE));
    table.press(Input::Esc, &mut game);
    press(&mut game, &mut table, 'z');
    assert_eq!(screen(&game).transfer.unwrap().prompt, Some(DEST_ALL));
    assert!(game.key('\n').is_err());
    assert!(game.commands().is_empty());
    assert_same(&game, &reload(&game), "bulk confirmation");
    enter_text(&mut game, &mut table, "Y 5");
    let world = &game.mission.world;
    // Rocks are ammunition. Dropping several combines their rounds under a
    // single floor id, while the individual ids disappear from the bag.
    let rocks = world
        .ground_instances_at(world.player())
        .filter(|it| world.item_id(it.kind) == "rock")
        .map(|it| u32::from(world.loose_rounds(it.id).unwrap()))
        .sum::<u32>();
    assert_eq!(rocks, 3);
    assert_eq!(world.instance(ids[3]).unwrap().position, None);
    table.press(Input::Esc, &mut game);
    let (mut copy, _) = bag();
    copy.replay(game.commands()).unwrap();
    assert_same(&game, &copy, "bulk move from a filtered pane");
}

/// A vehicle square offers two distinct places. Changing storage must not
/// put a bag item in the vehicle until an explicit move goes to that pane.
#[test]
fn cargo_selection_does_not_move_items() {
    let (mut game, ids) = bag();
    let world = &mut game.mission.world;
    let digit = [7, 9, 3, 1, 4, 6, 8, 2]
        .into_iter()
        .find(|&digit| {
            keypad(world, digit).is_some_and(|p| {
                world.can_access_items(p)
                    && world
                        .spawn_vehicle("shopping_cart", p, crt_core::Direction::East, 0)
                        .is_ok()
            })
        })
        .unwrap();
    let mut table = open(&mut game);
    press(&mut game, &mut table, char::from_digit(digit, 10).unwrap());
    let vehicle = format!("v{digit}");
    assert_eq!(screen(&game).transfer.unwrap().locations[0], vehicle);
    press(&mut game, &mut table, 'v');
    assert_eq!(
        screen(&game).transfer.unwrap().locations[0],
        digit.to_string()
    );
    press(&mut game, &mut table, 'v');
    assert!(game.commands().is_empty());
    press(&mut game, &mut table, 'l');
    filter(&mut game, &mut table, "rag");
    press(&mut game, &mut table, '.');
    assert!(game.mission.world.cargo_item(ids[3]).is_some());
    assert_same(&game, &reload(&game), "selected cargo hold");
}

/// What: the figures of BN `advanced_inventory::print_items`. Why: the player
/// compares the load of both places before a move. How: three equal rocks have
/// one weight and volume. Move them, and both totals follow the world.
#[test]
fn panes_show_the_weight_and_volume_of_rows_and_places() {
    let (mut game, ids) = bag();
    let mut table = open(&mut game);
    press(&mut game, &mut table, 'l');
    let list = screen(&game);
    let load = game.mission.world.load();
    let panes = list.transfer.unwrap();
    assert_eq!(panes.sorts, ["name", "name"]);
    assert_eq!(panes.loads[1].weight_mg, load.weight_mg);
    assert_eq!(panes.loads[1].capacity_ml, Some(load.storage_ml));
    assert_eq!(panes.loads[0].capacity_mg, None);
    assert!(panes.loads[0].capacity_ml.unwrap() > 0);
    let rock = list.rows.iter().find(|r| r.id == 2 * ids[0]).unwrap();
    let (mg, ml) = game.mission.world.transfer_dimensions(ids[0], 1);
    assert_eq!(rock.cells[1], "×3");
    assert_eq!(rock.cells[3], format!("{:.2}", 3.0 * mg as f64 / 1e6));
    let liters = (3 * ml).div_ceil(10) as f64 / 100.0;
    assert_eq!(rock.cells[4], format!("{liters:.2}"));

    let before = panes.loads[0];
    table.done(rock.command.clone(), &mut game);
    press(&mut game, &mut table, 'g');
    let floor = screen(&game).transfer.unwrap().loads[0];
    assert_eq!(floor.weight_mg, before.weight_mg + 3 * mg);
    assert_eq!(floor.volume_ml, before.volume_ml + 3 * ml);
}

/// Both panes name the drink of a bottle, as BN and the other lists do. They
/// said "plastic bottle" only. The filter still compares what it did before,
/// so that recorded filters find the same items. How: read the row of the
/// filled bottle that the shelter gives, then its title in the details.
#[test]
fn a_bottle_is_listed_with_its_drink() {
    let mut game = shelter();
    let mut table = open(&mut game);
    press(&mut game, &mut table, 'l');
    for (language, name) in [
        (Language::En, "clean water (plastic bottle)"),
        (
            crate::translate::Tongue::bundled_korean(),
            "깨끗한 물 (플라스틱 병)",
        ),
    ] {
        let list = current(&game, language).unwrap();
        let rows: Vec<_> = list.rows.iter().map(|row| row.cells[0].clone()).collect();
        assert!(rows.iter().any(|row| row == name), "{rows:?}");
        assert!(list.rows.iter().any(|row| row.detail.starts_with(name)));
    }
}

/// What: the terminal shows both panes, the active one, and what they hold.
/// Why: only the web did (#174). How: read the frames at two sizes, change
/// the pane and its place, and read them again.
#[test]
fn the_terminal_shows_both_panes_and_their_loads() {
    let (mut game, _) = bag();
    let mut table = open(&mut game);
    let heads = |game: &Session, language, (cols, rows)| -> [String; 2] {
        let view = crate::view::View {
            language,
            color: false,
        };
        let frame = view.frame(game, cols, rows);
        assert!(frame.lines().count() <= usize::from(rows), "{frame}");
        let lines = frame
            .lines()
            .filter(|l| l.contains(" kg  ") && l.contains(" L"));
        let lines: Vec<_> = lines.map(str::to_owned).collect();
        lines
            .try_into()
            .unwrap_or_else(|_| panic!("two panes\n{frame}"))
    };
    let mark = |line: &String| line.trim_start().starts_with('>');
    for size in [(56, 21), (80, 24)] {
        let [left, right] = heads(&game, Language::En, size);
        assert!(left.contains("Left") && right.contains("Right"));
        assert_ne!(mark(&left), mark(&right));
        let [left, right] = heads(&game, Language::Ko, size);
        assert!(left.contains("왼쪽") && right.contains("오른쪽"));
    }
    let size = (56, 21);
    press(&mut game, &mut table, 'l');
    let [left, right] = heads(&game, Language::En, size);
    assert!(!mark(&left) && mark(&right));
    press(&mut game, &mut table, 'h');
    let before = heads(&game, Language::En, size);
    assert!(mark(&before[0]));
    press(&mut game, &mut table, 'i');
    let after = heads(&game, Language::En, size);
    assert!(after[0].contains("Inventory"), "{after:?}");
    assert_ne!(before[0], after[0]);
}

/// A carried rock already has a global default. Toggle auto pickup twice
/// through advanced inventory and verify only its character rule changes.
#[test]
fn inventory_auto_pickup_leaves_global_defaults_alone() {
    let (mut game, _) = bag();
    game.mission
        .world
        .add_global_pickup_rule(PickupRule {
            pattern: "rock".into(),
            enabled: true,
            exclude: false,
        })
        .unwrap();
    let mut table = open(&mut game);
    press(&mut game, &mut table, 'l');
    filter(&mut game, &mut table, "rock");
    for count in [2, 1] {
        press(&mut game, &mut table, 'n');
        let world = &game.mission.world;
        assert_eq!(world.global_pickup_rule_count(), 1);
        assert_eq!(world.pickup_rules().len(), count);
        assert!(world
            .pickup_rules()
            .iter()
            .all(|rule| rule.pattern == "rock"));
    }
}
