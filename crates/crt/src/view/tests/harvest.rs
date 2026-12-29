//! LOOK must inspect a visible harvest without starting the picking job.

use std::path::Path;

use crt_core::{character::CharacterProfile, MapSpec, Point, Survivor, Wave, World};
use serde_json::json;

use crate::{
    client::{
        tests::{checkout, shelter, Table},
        Command, Input,
    },
    controls::Session,
    translate::Languages,
    view::{panels::current, Language},
};

fn korean_web() -> Language {
    let mut languages = Languages::new(Path::new(""), None);
    languages.enable_survivor_names();
    languages.open(Language::Ko.locale()).0
}

fn selected(game: &Session, language: Language, shortcut: char) -> String {
    let list = current(game, language).unwrap();
    let row = list.rows.into_iter().find(|row| row.selected).unwrap();
    assert_eq!(row.shortcut, Some(shortcut));
    row.detail
}

/// Move the real LOOK cursor past a flower to a tree and a second tree
/// behind a wall. Only the visible subject's own tab may show the harvest.
#[test]
fn extended_description_shows_only_visible_seasonal_harvest() {
    let mut game = shelter();
    let (data, _) = checkout();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [".......", ".......", "..dW#W.", ".......", "......."],
        "fill_ter": "t_dirt",
        "terrain": {"W": "t_tree_walnut", "#": "t_wall"},
        "furniture": {"d": "f_dandelion"}
    }))
    .unwrap();
    let start = Point { x: 1, y: 2 };
    let mut world = World::new(spec.build(data).unwrap(), start).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    let mut profile = CharacterProfile::valley(Survivor::new(data), 15);
    profile.skills.insert("survival".into(), 3);
    world.set_survivor(profile.survivor(data)).unwrap();
    world.enable_training(&profile).unwrap();
    world
        .enable_senses(game.mission.calendar().unwrap())
        .unwrap();
    assert!(world.gaze().sees(Point { x: 3, y: 2 }));
    assert!(!world.gaze().sees(Point { x: 5, y: 2 }));
    game.mission.world = world;
    let ko = korean_web();
    let mut table = Table::new(&game);
    table.done(Command::Panel { id: "look".into() }, &mut game);
    table.press(Input::Right, &mut game);
    table.press(Input::Char('e'), &mut game);
    let flowers = selected(&game, Language::En, 'f');
    assert!(flowers.contains("dandelions: 1-4"), "{flowers}");
    assert!(!flowers.contains("Winter"));
    assert!(selected(&game, ko, 'f').contains("민들레: 1-4"));
    table.press(Input::Char('t'), &mut game);
    assert!(!selected(&game, Language::En, 't').contains("harvest"));
    table.press(Input::Esc, &mut game);

    table.press(Input::Right, &mut game);
    table.press(Input::Char('e'), &mut game);
    let tree = selected(&game, Language::En, 't');
    assert!(tree.contains("  ·  You could harvest"), "{tree}");
    assert!(
        tree.contains("[Spring], Summer, Winter: long stick"),
        "{tree}"
    );
    assert!(tree.contains("1-2  |  Autumn: walnuts: 5-14"), "{tree}");
    assert_eq!(tree.matches("1-2").count(), 2);
    let translated = selected(&game, ko, 't');
    assert!(translated.contains("[봄], 여름, 겨울: 긴 막대기: 1-2"));
    assert!(translated.contains("가을: 호두: 5-14, 긴 막대기: 1-2"));
    table.press(Input::Char('f'), &mut game);
    assert_eq!(
        selected(&game, Language::En, 'f'),
        "You do not see any furniture here."
    );
    table.press(Input::Enter, &mut game);

    table.press(Input::Right, &mut game);
    table.press(Input::Right, &mut game);
    table.press(Input::Char('e'), &mut game);
    assert_eq!(
        selected(&game, Language::En, 't'),
        "You can't see the terrain here."
    );
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert_eq!(game.mission.world.player(), start);
    assert_eq!(
        game.mission
            .world
            .map()
            .at(Point { x: 3, y: 2 })
            .unwrap()
            .terrain
            .id,
        "t_tree_walnut"
    );
}

/// A new Korean web survivor has no external PO files. Look up every
/// shipped harvest at high skill to catch unlocalized or missing drops.
#[test]
fn seasonal_harvest_items_have_korean_web_names() {
    let ko = korean_web();
    let (data, _) = checkout();
    let mut ids = std::collections::BTreeSet::new();
    for tile in data.terrains().chain(data.furnishings()) {
        for harvest in tile.seasonal_harvest(10) {
            ids.extend(harvest.drops.into_iter().map(|(id, _)| id));
        }
    }
    assert!(ids.contains("walnut") && ids.contains("raw_dandelion"));
    for id in ids {
        let name = ko.item_name_by_id(data, id);
        assert!(
            name.chars().any(|ch| ('가'..='힣').contains(&ch)),
            "{id}: {name}"
        );
    }
}

/// What: LOOK's extended description lists what a tile gives when it is taken
/// apart. Why: BN adds this below the harvest, so that a player can judge a
/// bench before the work starts. How: look at a bench on a door, at a crafting
/// spot that yields nothing and at plain dirt. Each tab describes its own tile.
#[test]
fn extended_description_lists_what_taking_apart_yields() {
    let mut game = shelter();
    let (data, _) = checkout();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [".....", "..b..", "..s.."],
        "fill_ter": "t_dirt",
        "terrain": {"b": "t_door_c"},
        "furniture": {"b": "f_bench", "s": "f_ground_crafting_spot"}
    }))
    .unwrap();
    let mut world = World::new(spec.build(data).unwrap(), Point { x: 1, y: 1 }).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    game.mission.world = world;
    let mut table = Table::new(&game);
    table.done(Command::Panel { id: "look".into() }, &mut game);
    table.press(Input::Right, &mut game);
    table.press(Input::Char('e'), &mut game);
    let bench = selected(&game, Language::En, 'f');
    let header = "You could deconstruct it to get some of those items:";
    assert!(
        bench.ends_with(&format!("{header}  plank, nail")),
        "{bench}"
    );
    let bench = selected(&game, korean_web(), 'f');
    let header = "분해하여 이하의 물품들을 얻을 수 있습니다:";
    assert!(bench.ends_with(&format!("{header}  널빤지, 못")), "{bench}");
    table.press(Input::Char('t'), &mut game);
    let door = selected(&game, Language::En, 't');
    assert!(
        door.ends_with("plank, wooden panel, nail, door hinge"),
        "{door}"
    );
    table.press(Input::Esc, &mut game);

    table.press(Input::Down, &mut game);
    table.press(Input::Char('e'), &mut game);
    let spot = selected(&game, Language::En, 'f');
    let nothing = "It can be deconstructed, but won't yield any resources.";
    assert!(spot.ends_with(nothing), "{spot}");
    table.press(Input::Char('t'), &mut game);
    assert!(!selected(&game, Language::En, 't').contains("deconstruct"));
}
