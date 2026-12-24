//! Portable furniture set up through the item use menu.

use super::*;
use crate::checkpoint;

/// The use menu row of the first action of `item`. A row is the item id times
/// 64 plus the place of the action in the item type.
fn row(game: &Session, item: u64) -> u64 {
    let uses = game.mission.world.item_uses();
    let found = uses.iter().find(|it| it.item == item).expect("a use");
    item * 64 + found.slot as u64
}

/// What: a folding chair is set up from the use menu on a chosen square, the
/// furniture stays after a save and load, and a refused square says why.
/// How: pick the row, name a wall and then a free square by records.
#[test]
fn a_folding_chair_is_set_up_from_the_use_menu() {
    let (data, maps) = populated_catalog();
    let mut game = campaign(None);
    let kind = data.item_kind("chair_folding").unwrap();
    let chair = game.mission.world.give_starting_item(kind).unwrap();
    let here = game.mission.world.player();
    let beside: Vec<_> = (-1i32..=1)
        .flat_map(|x| (-1i32..=1).map(move |y| (x, y)))
        .map(|(x, y)| Point {
            x: (i32::from(here.x) + x) as u16,
            y: (i32::from(here.y) + y) as u16,
        })
        .filter(|&p| p != here)
        .collect();
    let at = *beside
        .iter()
        .find(|&&p| {
            game.mission
                .world
                .clone()
                .deploy_furniture(chair, p)
                .is_ok()
        })
        .expect("a free square");

    game.open_panel("use-item").unwrap();
    shows_list(&game, ("설치하기", "Deploy"));
    let row = row(&game, chair);
    let refused = game.replay(&format!("{{use-item:{row}:@{}.{}}}", here.x, here.y));
    assert!(refused.is_err());
    assert!(game.mission.world.instance(chair).is_some());

    game.replay(&format!("{{use-item:{row}:@{}.{}}}", at.x, at.y))
        .unwrap();
    assert!(game.mission.world.instance(chair).is_none());
    let bytes = checkpoint::encode(data, &game).unwrap();
    let next = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    let cell = next.mission.world.map().at(at).unwrap();
    assert_eq!(cell.furniture.unwrap().id, "f_chair_folding");
    assert_eq!(checkpoint::encode(data, &next).unwrap(), bytes);
}

fn shows_list(game: &Session, (ko, en): (&str, &str)) {
    for language in [Language::Ko, Language::En] {
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let screen = sized_frame(game, language, cols, rows);
            assert!(screen.contains(language.text(ko, en)), "{screen}");
        }
    }
}
