use super::*;
use crate::{
    client::{keys::translate, Refused},
    controls::{look::Priority, panels::SELECT},
    view::panels::ListPanel,
};

fn shown(game: &Session) -> ListPanel {
    current(game, Language::En).unwrap()
}

fn choose(row: u64, action: char) -> Command {
    Command::Choose {
        panel: "listitems".into(),
        row,
        action,
    }
}

/// Put several items on one visible square in a known order. These physical
/// instances let a test distinguish stable partitioning from name sorting.
fn nearby<const N: usize>(kinds: [&str; N]) -> (Session<'static>, [u64; N]) {
    let mut game = shelter();
    let world = &mut game.mission.world;
    let ground = Direction::ALL
        .into_iter()
        .filter_map(|dir| world.player().neighbor(dir))
        .find(|&at| world.gaze().sees_items(at) && world.can_drop_at(at))
        .unwrap();
    let rows = kinds.map(|id| Key::Item(world.place_single_by_id(ground, id).unwrap()).id());
    game.scenario_action("listitems").unwrap();
    (game, rows)
}

/// Interleave both priorities with ordinary entries. An apple matches both
/// terms. The two surviving bands must keep the original distance order,
/// in Korean and English, including after changing tabs and reopening V.
#[test]
fn nearby_priorities_sort_the_filtered_items_without_changing_the_choice() {
    let (mut game, [rock, apple, hammer, phone, rifle, lighter]) =
        nearby(["rock", "apple", "hammer", "smart_phone", "win70", "lighter"]);
    let mut table = Table::new(&game);
    let before = game.mission.world.elapsed_moves();
    let query = "rock,apple,hammer,smart_phone,win70,lighter";
    table.press(Input::Char('f'), &mut game);
    table.type_keys(query, &mut game);
    table.press(Input::Enter, &mut game);
    table.done(choose(phone, SELECT), &mut game);
    let visible = |list: &ListPanel| {
        list.rows
            .iter()
            .filter(|row| [rock, apple, hammer, phone, rifle, lighter].contains(&row.id))
            .map(|r| (r.id, r.priority))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        visible(&shown(&game))
            .iter()
            .map(|p| p.0)
            .collect::<Vec<_>>(),
        [rock, apple, hammer, phone, rifle, lighter]
    );
    for (key, term) in [('-', "rock,apple,HAMMER"), ('+', "윈체스터,사과")] {
        assert_eq!(translate(Input::Char(key), &game), Some(choose(0, key)));
        table.press(Input::Char(key), &mut game);
        table.type_keys(term, &mut game);
        assert_eq!(shown(&game).filter, query);
        table.press(Input::Enter, &mut game);
    }
    let expected = [
        (apple, Some(Priority::High)),
        (rifle, Some(Priority::High)),
        (phone, None),
        (lighter, None),
        (rock, Some(Priority::Low)),
        (hammer, Some(Priority::Low)),
    ];
    for language in [
        Language::Ko,
        Language::En,
        crate::translate::Tongue::bundled_korean(),
    ] {
        let list = current(&game, language).unwrap();
        assert_eq!(visible(&list), expected);
        assert!(list.rows.iter().any(|row| row.selected && row.id == phone));
        let preview = list.nearby.unwrap();
        assert!(preview.high_priority && preview.low_priority);
    }
    table.press(Input::Char('o'), &mut game);
    let sorted = shown(&game);
    for row in &sorted.rows {
        match row.priority {
            Some(Priority::High) => assert_eq!(row.cells[0], "HIGH PRIORITY"),
            Some(Priority::Low) => assert_eq!(row.cells[0], "LOW PRIORITY"),
            None => assert_ne!(row.cells[0], "Item"),
        }
    }
    game = reload(&game);
    assert_eq!(shown(&game), sorted);
    table.press(Input::Char('t'), &mut game);
    assert_eq!(shown(&game).title, "Nearby creatures");
    for key in ['+', '-'] {
        assert_eq!(translate(Input::Char(key), &game), None);
        assert!(game.pick("listitems", 0, key).is_err());
    }
    table.press(Input::Char('b'), &mut game);
    assert!(shown(&game).nearby.unwrap().high_priority);
    table.press(Input::Esc, &mut game);
    game = reload(&game);
    table.done(action("listitems"), &mut game);
    assert_eq!(visible(&shown(&game)), expected);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert!(game.commands().is_empty());
}

/// Open the editor on an empty search, discard a restored draft and submit
/// a different value. The old field, wrong text and overlong drafts must fail.
#[test]
fn nearby_priority_drafts_cancel_and_reject_stale_browser_submissions() {
    let (mut game, [row]) = nearby(["hammer"]);
    let mut table = Table::new(&game);
    table.type_keys("/no_such_item", &mut game);
    table.press(Input::Enter, &mut game);
    let empty = shown(&game);
    assert!(empty.rows.is_empty());
    table.refused(choose(row, '+'), &mut game, Refused::Gone);
    table.done(choose(0, '+'), &mut game);
    table.type_keys("Rr/+-", &mut game);
    assert!(shown(&game).rows.is_empty());
    let field = shown(&game).edit.unwrap();
    assert!(field.editor.ends_with(":nearby-high"));
    assert_eq!(field.char_limit, Some(256));
    assert_eq!(field.limit, 1024);
    game = reload(&game);
    assert_eq!(shown(&game).edit.unwrap(), field);
    table.press(Input::Esc, &mut game);
    assert_eq!(shown(&game), empty);
    table.done(choose(0, '-'), &mut game);
    let low = shown(&game).edit.unwrap();
    assert!(low.editor.ends_with(":nearby-low"));
    let submit = |editor: &str, previous: &str, text: &str| Command::SubmitEdit {
        editor: editor.into(),
        previous: previous.into(),
        text: text.into(),
    };
    for stale in [
        submit(&field.editor, "", "wrong priority"),
        submit(&low.editor, "stale", "hammer"),
        submit(&low.editor, "", &"가".repeat(257)),
        submit(&low.editor, "", "bad\u{202e}text"),
    ] {
        table.refused(stale, &mut game, Refused::Text);
        assert_eq!(shown(&game).edit.unwrap(), low);
    }
    let commit = submit(&low.editor, "", "hammer");
    table.done(commit.clone(), &mut game);
    table.refused(commit, &mut game, Refused::NotNow);
    assert!(shown(&game).rows.is_empty());
    table.press(Input::Char('r'), &mut game);
    assert!(shown(&game)
        .rows
        .iter()
        .any(|r| r.id == row && r.priority == Some(Priority::Low)));
    table.press(Input::Char('-'), &mut game);
    assert_eq!(shown(&game).edit.unwrap().text, "hammer");
    table.done(Command::Key { key: '\u{15}' }, &mut game);
    assert_eq!(shown(&game).edit.unwrap().text, "");
    table.press(Input::Enter, &mut game);
    assert!(!shown(&game).nearby.unwrap().low_priority);
    assert!(game.commands().is_empty());
}

/// Contents and notes are not part of a V observation. Search a filled
/// canteen, its material and another item's category without naming the water.
#[test]
fn nearby_priority_and_filter_use_only_the_visible_item_type() {
    let (mut game, [canteen, lighter, bottle, phone]) =
        nearby(["canteen", "lighter", "bottle_plastic", "smart_phone"]);
    let Key::Item(id) = Key::read(canteen).unwrap() else {
        unreachable!()
    };
    let world = &mut game.mission.world;
    let clean = world.map().catalog().item_kind("water_clean").unwrap();
    world.place_liquid(id, clean, 6).unwrap();
    assert!(crate::controls::items::matches_filter(
        world,
        world.instance(id).unwrap(),
        "water_clean"
    ));
    let mut table = Table::new(&game);
    table.type_keys("+water_clean", &mut game);
    table.press(Input::Enter, &mut game);
    let list = shown(&game);
    assert_eq!(
        list.rows.iter().find(|r| r.id == canteen).unwrap().priority,
        None
    );
    for (query, expected) in [
        ("water_clean,smart_phone", phone),
        ("m:플라스틱,-m:알루미늄,-canteen,-smart_phone", bottle),
        ("b:m:알루미늄;m:플라스틱,-smart_phone,-canteen", lighter),
        ("b:c:전자제품;스마트폰", phone),
    ] {
        table.press(Input::Char('f'), &mut game);
        table.type_keys(query, &mut game);
        table.press(Input::Enter, &mut game);
        let actual = shown(&game)
            .rows
            .into_iter()
            .map(|r| r.id)
            .filter(|id| [canteen, lighter, bottle, phone].contains(id))
            .collect::<Vec<_>>();
        assert_eq!(actual, [expected], "{query}");
        table.press(Input::Char('r'), &mut game);
    }
}
