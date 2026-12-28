use crate::{
    client::{
        status::status,
        tests::{assert_same, shelter, Table},
        Command, Input, Refused,
    },
    controls::{
        panels::tests::{reload, replayed},
        Mode, Session,
    },
    view::{panels::current, snapshot::Snapshot, Language},
};

fn submit(editor: &str, previous: &str, text: &str) -> Command {
    Command::SubmitEdit {
        editor: editor.into(),
        previous: previous.into(),
        text: text.into(),
    }
}

fn inventory_editor(game: &Session, table: &Table) -> String {
    let view = Snapshot::for_web(game, status(&table.slots, None, None), Language::Ko);
    serde_json::to_value(view.inventory.unwrap()).unwrap()["editor"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// Replace a full draft after restoring it. The editor must reject stale
/// or invalid replacements without deleting a character or shouting.
#[test]
fn one_submission_replaces_a_restored_chat_draft_once() {
    let mut game = shelter();
    let mut table = Table::new(&game);
    table.done(Command::Panel { id: "chat".into() }, &mut game);
    let choice = current(&game, Language::En)
        .unwrap()
        .rows
        .into_iter()
        .find(|row| row.shortcut == Some('b'))
        .unwrap();
    table.done(choice.command, &mut game);
    let previous = "🌕".repeat(128);
    table.done(
        Command::Text {
            text: previous.clone(),
        },
        &mut game,
    );
    let mut game = reload(&game);
    let field = current(&game, Language::Ko).unwrap().edit.unwrap();
    let editor = field.editor.as_str();
    assert_eq!(field.text, previous);
    for bad in [
        submit("other", &previous, "stale id"),
        submit(editor, "", "stale value"),
        submit(editor, &previous, &"x".repeat(129)),
        submit(editor, &previous, "WRONG\n"),
        submit(editor, &previous, "\u{202e}"),
    ] {
        table.refused(bad, &mut game, Refused::Text);
        assert_eq!(game.text_field().unwrap().text, previous);
        assert!(game.commands().is_empty());
    }
    let command = submit(editor, &previous, "가".repeat(128).as_str());
    table.done(command.clone(), &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.action_number(), 1);
    table.refused(command, &mut game, Refused::NotNow);
    assert_eq!(game.action_number(), 1);
    assert_same(&game, &replayed(&game), "one replacement");
}

/// Compare replacing existing filters with entering the final text
/// directly. A delayed command cannot apply a recipe to a different menu.
#[test]
fn replacing_browser_filters_is_free_and_checks_the_previous_text() {
    for action in ["inventory", "craft", "construct"] {
        let mut game = shelter();
        let mut table = Table::new(&game);
        table.done(Command::Action { id: action.into() }, &mut game);
        table.press(Input::Char('/'), &mut game);
        let editor = match game.mode {
            Mode::Carried => inventory_editor(&game, &table),
            Mode::Crafting => "crafting".into(),
            Mode::Homestead => "homestead".into(),
            _ => panic!("unexpected menu"),
        };
        let old = "filter".repeat(7);
        table.done(Command::Text { text: old.clone() }, &mut game);
        for bad in [
            submit(&editor, "", "stale"),
            submit("wrong", &old, "wrong filter"),
            submit(&editor, &old, &"x".repeat(101)),
        ] {
            table.refused(bad, &mut game, Refused::Text);
            assert!(game.editing());
        }
        table.done(submit(&editor, &old, "옷/.q"), &mut game);
        assert!(!game.editing());
        let filter = match game.mode {
            Mode::Crafting => &game.crafting.filter,
            Mode::Homestead => &game.homestead.filter,
            Mode::Carried => &game.menu.filter,
            _ => panic!("unexpected menu"),
        };
        assert_eq!(filter, "옷/.q");
        assert!(game.commands().is_empty());
        assert_same(&game, &reload(&game), action);
    }
}

/// Both screens use the carried list and begin with an empty draft.
/// A delayed inventory search must not filter the drop selector instead.
#[test]
fn a_filter_belongs_to_the_named_item_selector() {
    let mut game = shelter();
    let mut table = Table::new(&game);
    let open = |id: &str| Command::Action { id: id.into() };
    table.done(open("inventory"), &mut game);
    table.press(Input::Char('/'), &mut game);
    let inventory = inventory_editor(&game, &table);
    table.press(Input::Esc, &mut game);
    table.press(Input::Esc, &mut game);
    table.done(open("drop"), &mut game);
    table.press(Input::Char('/'), &mut game);
    let drop = inventory_editor(&game, &table);
    assert_ne!(inventory, drop);
    table.refused(submit(&inventory, "", "rock"), &mut game, Refused::Text);
    assert!(game.menu.filter.is_empty() && game.editing());
    table.done(submit(&drop, "", "옷"), &mut game);
    assert_eq!(game.menu.filter, "옷");
    assert!(game.commands().is_empty());
}
