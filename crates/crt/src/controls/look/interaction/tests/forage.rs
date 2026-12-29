use super::*;
use crate::tests::traps::with_tools;

const EAST: Point = Point { x: 3, y: 2 };

/// A single examine target beside the survivor. Fourteen days make a season.
fn field(tile: char, day: u16) -> Session<'static> {
    let mut game = shelter();
    let (data, _) = checkout();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [".....", ".....", format!("...{tile}."), ".....", "....."],
        "fill_ter": "t_dirt",
        "terrain": {"U": "t_underbrush", "B": "t_shrub_blueberry", "A": "t_tree_apple"},
        "furniture": {"n": "f_dandelion"}
    }))
    .unwrap();
    let mut world = World::new(spec.build(data).unwrap(), HOME).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    world.enable_injuries().unwrap();
    let calendar = Calendar::new(day, 12, 14).unwrap();
    world.enable_senses(calendar).unwrap();
    world.enable_settlement(calendar).unwrap();
    game.mission.world = world;
    game
}

fn terrain(game: &Session<'static>) -> &'static str {
    &game.mission.world.map().at(EAST).unwrap().terrain.id
}

/// Plain brush is searched without a second prompt. Automatic and explicit
/// direction selection must pay for the same job and leave the same tile.
#[test]
fn empty_underbrush_runs_the_normal_work_once() {
    let mut auto = field('U', 28);
    auto.scenario_action("examine").unwrap();
    assert_eq!(auto.mode, Mode::Move);
    assert_eq!(terrain(&auto), "t_underbrush_harvested_autumn");
    assert!(auto.mission.world.elapsed_moves() > 0);
    assert!(auto.commands().starts_with("{work:"));
    let mut manual = field('U', 28);
    examine(&mut manual, '6');
    assert_eq!(manual.commands(), auto.commands());
    assert_eq!(
        manual.mission.world.elapsed_moves(),
        auto.mission.world.elapsed_moves()
    );
    assert_eq!(terrain(&manual), terrain(&auto));
}

/// An item makes BN ask first. All three shortcuts lead back to the same
/// square's pickup list, but only Yes may use moves or change the brush.
#[test]
fn occupied_brush_keeps_the_pickup_choice() {
    for answer in ['n', 'g', 'y'] {
        let mut game = field('U', 28);
        let rock = game.mission.world.place_single_by_id(EAST, "rock").unwrap();
        examine(&mut game, '6');
        for language in [Language::En, Language::Ko] {
            let list = current(&game, language).unwrap();
            assert!(list
                .title
                .contains(language.text("덤불", "Forage through underbrush?")));
            assert!(list.rows[1].selected);
            assert_eq!(
                list.rows
                    .iter()
                    .filter_map(|r| r.shortcut)
                    .collect::<Vec<_>>(),
                ['y', 'n', 'g']
            );
        }
        assert!(game.commands().is_empty());
        assert_eq!(game.mission.world.elapsed_moves(), 0);
        game.key(answer).unwrap();
        assert_eq!(game.mode, Mode::Nearby);
        assert_eq!(game.menu.pickup_at, Some(EAST));
        assert_eq!(
            game.mission.world.instance(rock).unwrap().position,
            Some(EAST)
        );
        if answer == 'y' {
            assert_eq!(terrain(&game), "t_underbrush_harvested_autumn");
            assert!(game.mission.world.elapsed_moves() > 0);
            assert!(game.commands().starts_with("{work:"));
        } else {
            assert_eq!(terrain(&game), "t_underbrush");
            assert_eq!(game.mission.world.elapsed_moves(), 0);
            assert!(game.commands().is_empty());
        }
    }
}

/// The survivor and an undiscovered trap both count as occupants. Inspect
/// the same native map underfoot and to the east without revealing the mine.
#[test]
fn hidden_mine_and_underfoot_brush_both_ask_about_the_plant_only() {
    let mut game = shelter();
    game.mission.world = with_tools("tr_landmine_buried", 40, "t_underbrush", &[])
        .mission
        .world;
    let east = game
        .mission
        .world
        .player()
        .neighbor(Direction::East)
        .unwrap();
    assert!(game.mission.world.known_trap(east).is_none());
    for key in ['5', '6'] {
        examine(&mut game, key);
        let list = current(&game, Language::En).unwrap();
        assert_eq!(list.title, "Forage through underbrush?");
        assert_eq!(list.rows.len(), 2);
        assert_eq!(list.rows[0].cells, ["Yes"]);
        assert_eq!(list.rows[1].cells, ["No"]);
        game.key('n').unwrap();
        assert_eq!(game.mode, Mode::Move);
        assert!(game.mission.world.known_trap(east).is_none());
        assert_eq!(game.mission.world.elapsed_moves(), 0);
        assert!(game.commands().is_empty());
    }
}

/// Trees, shrubs and flower furniture all ask before picking. No is
/// chosen first as in BN, so N, Enter and Esc decline. Then say Yes and count the season's real harvest.
#[test]
fn picking_uses_the_plant_and_the_season() {
    for (tile, day, name, ko, item, amounts, yes) in [
        (
            'A',
            28,
            "apple tree",
            "사과나무",
            "apple",
            2..=5,
            &[Input::Char('y')][..],
        ),
        (
            'B',
            0,
            "blueberry bush",
            "블루베리 덤불",
            "blueberries",
            2..=5,
            &[Input::Up, Input::Enter],
        ),
        (
            'n',
            0,
            "dandelion",
            "민들레",
            "raw_dandelion",
            1..=4,
            &[Input::Char('Y')],
        ),
    ] {
        let mut game = field(tile, day);
        examine(&mut game, '6');
        let en = current(&game, Language::En).unwrap();
        let kr = current(&game, Language::Ko).unwrap();
        assert_eq!(en.title, format!("Pick {name}?"));
        assert!(kr.title.contains(ko));
        assert_eq!(en.rows.len(), 2);
        assert!(en.rows[1].selected && kr.rows[1].selected);
        assert_eq!((en.escape, kr.escape), (Some("No"), Some("아니오")));
        assert_eq!(en.rows[0].id, kr.rows[0].id);
        for no in [Input::Char('n'), Input::Enter, Input::Esc] {
            Table::new(&game).press(no, &mut game);
            assert_eq!(game.mode, Mode::Move);
            assert!(game.commands().is_empty());
            assert_eq!(game.mission.world.elapsed_moves(), 0);
            examine(&mut game, '6');
        }
        for key in yes {
            Table::new(&game).press(*key, &mut game);
        }
        assert_eq!(game.mode, Mode::Move);
        assert!(game.commands().starts_with("{work:"));
        let world = &game.mission.world;
        assert!(world.elapsed_moves() > 0);
        let count: u32 = world
            .instances()
            .filter(|i| world.item_id(i.kind) == item)
            .map(|i| u32::from(i.count))
            .sum();
        assert!(amounts.contains(&count), "{item} × {count}");
        match tile {
            'A' => assert_eq!(terrain(&game), "t_tree_apple_harvested"),
            'B' => assert_eq!(terrain(&game), "t_shrub_blueberry_harvested"),
            _ => assert!(world.map().at(EAST).unwrap().furniture.is_none()),
        }
    }
}

/// An out-of-season bush reports the reason in the log without requiring
/// dismissal of a disabled row or consuming a turn.
#[test]
fn empty_season_is_a_free_observation() {
    let mut game = field('B', 28);
    game.scenario_action("examine").unwrap();
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(terrain(&game), "t_shrub_blueberry");
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert!(game.commands().is_empty());
    let mut log = game.visible_messages();
    let (_, plant) = log.next().unwrap();
    let (_, refusal) = log.next().unwrap();
    assert_eq!(
        plant.message.text(Language::En),
        "That is a blueberry bush."
    );
    assert_eq!(
        plant.message.text(Language::Ko),
        message(&game, Language::Ko)
    );
    assert_eq!(
        refusal.message.text(Language::En),
        "Nothing can be harvested from this currently."
    );
    assert_eq!(
        refusal.message.text(Language::Ko),
        "현재 수확할 수 있는 것이 없습니다."
    );
}
