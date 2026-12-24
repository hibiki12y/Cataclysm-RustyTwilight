use super::*;
use crate::{
    client::tests::{assert_same, Table},
    controls::gear_testing::{check_frames, game, reload, send},
    mission::CampaignRules,
};
use crt_core::Wave;
use serde_json::json;

fn press(table: &mut Table, key: char, game: &mut Session<'static>) {
    send(table, json!({"cmd": "key", "key": key.to_string()}), game);
}

/// The id of the chosen row in an item list.
fn chosen(game: &Session) -> u64 {
    let rows = game.menu.rows(&game.mission.world, game.mode);
    rows[game.menu.index(&rows).unwrap()].id
}

/// Two items get letters in the bag list, a capital and a small one. The
/// letter shows in the row, `'` goes to its item, the second assignment of a
/// letter swaps the two, and Space takes it away. A save while the letter is
/// asked for keeps the question, and the history gives the same game.
#[test]
fn a_letter_is_given_shown_found_swapped_and_cleared() {
    let start = || game(CampaignRules::default(), &["rag", "rock"]);
    let (mut game, ids) = start();
    let mut table = Table::new(&game);
    press(&mut table, ';', &mut game);
    press(&mut table, '=', &mut game);
    assert!(game.editing(), "a letter is text");
    check_frames(&game, |language| {
        vec![language.text("글자를 누르세요", "Press a letter").into()]
    });
    let mut game = {
        let copy = reload(&game);
        assert_same(&game, &copy, "saved while asked");
        copy
    };
    press(&mut table, 'R', &mut game);
    let world = &game.mission.world;
    assert_eq!(world.item_letter(ids[0]), Some('R'));

    // Choose the second item and give it the same letter: they swap.
    press(&mut table, ';', &mut game);
    press(&mut table, 's', &mut game);
    assert_eq!(chosen(&game), ids[1]);
    press(&mut table, '=', &mut game);
    press(&mut table, 'q', &mut game);
    press(&mut table, ';', &mut game);
    press(&mut table, 's', &mut game);
    press(&mut table, '=', &mut game);
    press(&mut table, 'R', &mut game);
    assert_eq!(game.mission.world.item_letter(ids[1]), Some('R'));
    assert_eq!(game.mission.world.item_letter(ids[0]), Some('q'));

    press(&mut table, ';', &mut game);
    check_frames(&game, |_| {
        vec![format!("q#{:<3}", ids[0]), format!("R#{}", ids[1])]
    });
    press(&mut table, '\'', &mut game);
    press(&mut table, 'R', &mut game);
    assert_eq!(chosen(&game), ids[1]);
    press(&mut table, '\'', &mut game);
    press(&mut table, 'q', &mut game);
    assert_eq!(chosen(&game), ids[0]);
    press(&mut table, '=', &mut game);
    press(&mut table, ' ', &mut game);
    assert_eq!(game.mission.world.item_letter(ids[0]), None);

    let (mut copy, _) = start();
    copy.replay(game.commands()).unwrap();
    assert_same(&game, &copy, "replayed");
    assert_same(&game, &reload(&game), "saved");
}

/// A campaign of a released version has no letters: the two keys do nothing.
#[test]
fn an_old_campaign_has_no_item_letters() {
    let old = CampaignRules::Wave(Wave::of_release("0.209.0").unwrap());
    let (mut game, _) = game(old, &["rag"]);
    let mut table = Table::new(&game);
    press(&mut table, ';', &mut game);
    let before = game.menu.clone();
    let _ = game.key('=');
    let _ = game.key('\'');
    assert_eq!(game.menu, before);
}
