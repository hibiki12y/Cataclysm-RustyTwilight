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

/// What: a tent is put up from the use menu with its door on the chosen
/// square and stays after a save and load. Why: the rule existed, but no menu
/// called it. How: start on an open floor with a chair to the west, name the
/// squares toward the chair, which refuse, and then a free one.
#[test]
fn a_tent_is_put_up_from_the_use_menu() {
    let (data, maps) = populated_catalog();
    let mut game = special_builds::imported("t_floor", Some("f_chair"), &[]);
    let world = &mut game.mission.world;
    let kit = world
        .give_starting_item(data.item_kind("tent_kit").unwrap())
        .unwrap();
    let here = world.player();
    use crt_core::Direction::*;
    let sides = [
        North, NorthEast, East, SouthEast, South, SouthWest, West, NorthWest,
    ];
    let (free, blocked): (Vec<_>, Vec<_>) = sides
        .into_iter()
        .filter_map(|dir| Some((dir, here.neighbor(dir)?)))
        .partition(|&(dir, _)| world.clone().deploy_tent(kit, dir).is_ok());
    let door = free.first().expect("room for a tent").1;

    game.open_panel("use-item").unwrap();
    shows_list(&game, ("텐트 치기", "Put up"));
    let row = row(&game, kit);
    let on_self = format!("{{use-item:{row}:@{}.{}}}", here.x, here.y);
    assert!(game.replay(&on_self).is_err());
    assert!(!blocked.is_empty());
    for (_, at) in blocked {
        let record = format!("{{use-item:{row}:@{}.{}}}", at.x, at.y);
        assert!(game.replay(&record).is_err());
    }
    assert!(game.mission.world.instance(kit).is_some());

    game.replay(&format!("{{use-item:{row}:@{}.{}}}", door.x, door.y))
        .unwrap();
    assert!(game.mission.world.instance(kit).is_none());
    let bytes = checkpoint::encode(data, &game).unwrap();
    let next = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    let cell = next.mission.world.map().at(door).unwrap();
    assert_eq!(cell.furniture.unwrap().id, "f_canvas_door");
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
