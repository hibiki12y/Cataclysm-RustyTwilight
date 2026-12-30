mod treatment;

use super::*;
use crate::{
    client::{
        tests::{assert_same, shelter, Table},
        Command, Input, Reply,
    },
    controls::{
        panels::{
            tests::{frames, reload, replayed},
            SELECT,
        },
        step_key, Mode, Notice,
    },
    view::panels::current,
};
use crt_core::{community::NpcAction, Direction};

fn resident(game: &Session) -> u32 {
    game.mission
        .world
        .npcs()
        .find(|npc| npc.template == "scenario_starting_npc")
        .unwrap()
        .id
}

fn examine(game: &mut Session, id: u32) {
    let world = &game.mission.world;
    let at = world.npc(id).unwrap().position;
    let dir = Direction::ALL
        .into_iter()
        .find(|&d| world.player().neighbor(d) == Some(at))
        .unwrap();
    game.scenario_action("examine_manual").unwrap();
    assert!(game.adjacent_targets().contains(&at));
    game.key(step_key(dir)).unwrap();
    assert_eq!(game.panel().unwrap().examined_npc(), Some(id));
}

fn shortcuts(game: &Session) -> String {
    current(game, Language::En)
        .unwrap()
        .rows
        .iter()
        .filter_map(|r| r.shortcut)
        .collect()
}

fn companion() -> (Session<'static>, u32) {
    let mut game = shelter();
    let id = resident(&game);
    let world = &mut game.mission.world;
    world.interact_npc(id, NpcAction::Open).unwrap();
    let ask = world
        .conversation(id)
        .unwrap()
        .replies
        .iter()
        .position(|r| r.text.contains("travel with me"))
        .unwrap();
    world.interact_npc(id, NpcAction::Reply(ask)).unwrap();
    world.interact_npc(id, NpcAction::Reply(0)).unwrap();
    world.interact_npc(id, NpcAction::Leave).unwrap();
    assert!(world.is_player_ally(id));
    (Session::new(game.mission), id)
}

/// A new shelter's actual resident has a free BN menu and wound viewer.
/// Compare both languages and check that Esc and Enter close the body window
/// directly to the map, including after a checkpoint.
#[test]
fn shelter_menu_and_wounds_are_free_and_survive_resume() {
    let mut game = shelter();
    let id = resident(&game);
    let before = game.mission.world.elapsed_moves();
    examine(&mut game, id);
    assert_eq!(shortcuts(&game), "tspwiradS");
    let en = current(&game, Language::En).unwrap();
    assert!(en.title.starts_with("What to do with "));
    assert!(en.rows[0].selected);
    assert_eq!(en.rows[0].cells, ["Talk"]);
    assert!(en
        .rows
        .iter()
        .filter(|r| !r.enabled)
        .all(|r| !r.detail.is_empty()));
    for entry in &en.rows {
        assert_eq!(
            entry.command,
            Command::Choose {
                panel: EXAMINE.id.into(),
                row: entry.id,
                action: if entry.enabled { '.' } else { SELECT },
            }
        );
    }
    let ko = current(&game, Language::Ko).unwrap();
    assert_eq!(ko.rows[0].cells, ["대화하기"]);
    assert!(en
        .rows
        .iter()
        .zip(ko.rows)
        .all(|(a, b)| a.id == b.id && a.shortcut == b.shortcut));
    frames(&game);
    let mut tapped = reload(&game);
    assert_same(&game, &tapped, "resident menu");
    let mut desk = Table::new(&game);
    for ch in ['s', 'p', 'r', 'q', 'Q', ' '] {
        let press = Command::Press {
            key: Input::Char(ch),
        };
        assert!(
            matches!(desk.send(press, &mut tapped), Reply::Ignored),
            "{ch:?}"
        );
        assert!(current(&tapped, Language::En).unwrap().rows[0].selected);
    }
    let armor = en.rows.iter().find(|r| r.shortcut == Some('r')).unwrap();
    assert!(!armor.enabled);
    desk.done(armor.command.clone(), &mut tapped);
    assert_eq!(tapped.panel.row, Some(row(id, u64::from('r'))));
    assert!(tapped.commands().is_empty());
    let wound_row = en.rows.iter().find(|r| r.shortcut == Some('w')).unwrap();
    assert!(!wound_row.selected);
    desk.done(wound_row.command.clone(), &mut tapped);
    desk.press(Input::Char('w'), &mut game);
    assert_same(&game, &tapped, "one tap and w open the same wound viewer");
    let wounds = current(&game, Language::En).unwrap();
    assert!(wounds.title.starts_with("Limbs of: "));
    assert!(current(&game, Language::Ko)
        .unwrap()
        .title
        .ends_with("의 부상 상태"));
    assert_eq!(
        wounds
            .rows
            .iter()
            .take(6)
            .map(|r| r.cells[0].as_str())
            .collect::<Vec<_>>(),
        ["Head", "Torso", "L arm", "R arm", "L leg", "R leg"]
    );
    assert_eq!(health(24, 80, true), "24/80");
    assert_eq!(health(24, 80, false), "||...");
    frames(&game);
    let mut copy = reload(&game);
    assert_same(&game, &copy, "wound viewer");
    let mut invalid = copy.panel.clone();
    invalid.pages[1].row = row(id + 1, HEALTH);
    assert!(copy.restore_panel(invalid).is_err());
    desk.press(Input::Esc, &mut copy);
    assert_eq!(copy.mode, Mode::Move);
    assert!(copy.panel().is_none());
    desk.press(Input::Enter, &mut game);
    assert_same(&game, &copy, "one key closes the wound viewer to the map");
    assert_eq!(copy.mission.world.elapsed_moves(), before);
    assert!(copy.commands().is_empty());
}

/// BN skips orders a neutral resident cannot take. Walk both ends of the
/// menu, then use Down and Enter from Talk to open the wound report.
#[test]
fn shelter_examine_arrows_skip_disabled_choices_and_wrap() {
    let mut game = shelter();
    let id = resident(&game);
    let before = game.mission.world.elapsed_moves();
    examine(&mut game, id);
    let mut table = Table::new(&game);
    let list = current(&game, Language::En).unwrap();
    assert!(list.rows[0].selected);
    assert!(!list.rows[1].enabled && !list.rows[2].enabled);
    let last = list.rows.iter().rfind(|r| r.enabled).unwrap().id;
    assert_ne!(last, row(id, TALK));
    table.press(Input::Up, &mut game);
    assert_eq!(game.panel.row, Some(last));
    table.press(Input::Down, &mut game);
    assert_eq!(game.panel.row, Some(row(id, TALK)));
    table.press(Input::Down, &mut game);
    assert_eq!(game.panel.row, Some(row(id, HEALTH)));
    let armor = list.rows.iter().find(|r| r.id == row(id, ARMOR)).unwrap();
    table.done(armor.command.clone(), &mut game);
    table.press(Input::Down, &mut game);
    assert_eq!(game.panel.row, Some(row(id, ATTACK)));
    table.done(armor.command.clone(), &mut game);
    table.press(Input::Up, &mut game);
    assert_eq!(game.panel.row, Some(row(id, ITEM)));
    table.press(Input::Up, &mut game);
    assert_eq!(game.panel.row, Some(row(id, HEALTH)));
    table.press(Input::Up, &mut game);
    assert_eq!(game.panel.row, Some(row(id, TALK)));
    table.press(Input::Down, &mut game);
    table.press(Input::Enter, &mut game);
    let wounds = current(&game, Language::En).unwrap();
    assert!(wounds.title.starts_with("Limbs of: "));
    table.press(Input::Up, &mut game);
    assert_eq!(game.panel.row, Some(wounds.rows[0].id));
    table.press(Input::Esc, &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), before);
}

/// Quoted entry names are case-sensitive even with a Korean display.
/// A disabled Swap key must leave Talk selected and spend no time.
#[test]
fn shelter_examine_quoted_filter_matches_the_whole_entry() {
    for (query, keys) in [
        (r#""Talk""#, "t"),
        (r#""talk""#, ""),
        (r#""Tal""#, ""),
        ("tAlK", "t"),
        (r#""대화하기""#, "t"),
    ] {
        let mut game = shelter();
        let id = resident(&game);
        let before = game.mission.world.elapsed_moves();
        examine(&mut game, id);
        game.key('s').unwrap();
        assert!(current(&game, Language::En).unwrap().rows[0].selected);
        game.key('/').unwrap();
        game.type_text(query).unwrap();
        game.key('\n').unwrap();
        assert_eq!(shortcuts(&game), keys, "{query}");
        assert_eq!(shortcuts(&reload(&game)), keys, "{query}");
        assert!(game.commands().is_empty());
        assert_eq!(game.mission.world.elapsed_moves(), before);
    }
}

/// Filter past a disabled first row, then tap it to read the reason.
/// Enter and both arrows must reach the visible, enabled choice on resume.
#[test]
fn shelter_examine_arrows_stay_inside_the_saved_filter() {
    let mut game = shelter();
    let id = resident(&game);
    let before = game.mission.world.elapsed_moves();
    examine(&mut game, id);
    let mut table = Table::new(&game);
    table.press(Input::Char('/'), &mut game);
    table.type_keys("w", &mut game);
    table.press(Input::Enter, &mut game);
    let list = current(&game, Language::En).unwrap();
    let swap = list.rows.iter().find(|r| r.id == row(id, SWAP)).unwrap();
    assert!(!swap.enabled);
    assert!(list.rows.iter().all(|r| r.id != row(id, TALK)));
    assert_eq!(game.panel.row, Some(row(id, HEALTH)));
    assert!(list
        .rows
        .iter()
        .any(|r| r.id == row(id, HEALTH) && r.selected));
    let mut selected = reload(&game);
    table.press(Input::Enter, &mut selected);
    assert!(current(&selected, Language::En)
        .unwrap()
        .title
        .starts_with("Limbs of: "));
    assert!(selected.commands().is_empty());
    assert_eq!(selected.mission.world.elapsed_moves(), before);
    assert_eq!(
        list.rows
            .iter()
            .filter(|r| r.enabled)
            .map(|r| r.id)
            .collect::<Vec<_>>(),
        [row(id, HEALTH)]
    );
    table.done(swap.command.clone(), &mut game);
    assert_eq!(game.panel.row, Some(swap.id));
    for first in [Input::Up, Input::Down] {
        let mut copy = reload(&game);
        for key in [first, Input::Up, Input::Down] {
            table.press(key, &mut copy);
            assert_eq!(copy.panel.row, Some(row(id, HEALTH)));
        }
        table.press(Input::Enter, &mut copy);
        assert!(current(&copy, Language::En)
            .unwrap()
            .title
            .starts_with("Limbs of: "));
        assert!(copy.commands().is_empty());
        assert_eq!(copy.mission.world.elapsed_moves(), before);
    }
    // Narrow "w" to "wap". With only Swap visible there is no valid move.
    table.press(Input::Char('/'), &mut game);
    table.type_keys("ap", &mut game);
    table.press(Input::Enter, &mut game);
    assert_eq!(shortcuts(&game), "s");
    for key in [Input::Up, Input::Down] {
        table.press(key, &mut game);
        assert_eq!(game.panel.row, Some(swap.id));
    }
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), before);
}

/// The chosen resident may be the second person in speaking range. Opening
/// the menu must leave both alone until t starts the requested conversation.
#[test]
fn talk_uses_the_examined_resident_only() {
    let mut game = shelter();
    let world = &mut game.mission.world;
    let here = world.player();
    let id = Direction::ALL
        .into_iter()
        .filter_map(|d| here.neighbor(d))
        .filter(|&at| here != at)
        .find_map(|at| world.spawn_npc("survivor_camper", at).ok())
        .unwrap();
    let first = resident(&game);
    assert_ne!(id, first);
    examine(&mut game, id);
    assert!(game.mission.world.talking_to().is_none());
    assert!(game.pick(EXAMINE.id, row(first, TALK), '.').is_err());
    game.key('t').unwrap();
    assert!(game.commands().ends_with(&format!("{{talk:{id}:.}}")));
}

/// A dangerous choice starts on No. Vertical movement, a filter and a
/// lowercase answer must not expose or select Yes, even after a reload.
#[test]
fn npc_warning_uses_horizontal_selection_and_uppercase_answers() {
    let mut game = shelter();
    let id = resident(&game);
    let before = game.mission.world.elapsed_moves();
    examine(&mut game, id);
    game.key('a').unwrap();
    let mut table = Table::new(&game);
    assert!(current(&game, Language::Ko).unwrap().npc_confirmation);
    for key in [
        Input::Up,
        Input::Down,
        Input::Char('y'),
        Input::Char('n'),
        Input::Char('/'),
    ] {
        table.press(key, &mut game);
        assert_eq!(game.panel.row, Some(row(id, ATTACK | NO)));
        assert!(game.panel.edit.is_none());
    }
    for key in [Input::Left, Input::Right] {
        table.press(key, &mut game);
        assert_eq!(game.panel.row, Some(row(id, ATTACK | YES)));
        let mut restored = reload(&game);
        table.press(Input::Enter, &mut restored);
        assert!(restored.mission.world.npc(id).unwrap().hostile);
        assert_same(
            &restored,
            &replayed(&restored),
            "attack by horizontal selection",
        );
        // A legacy filtered menu can hide No. Restore both answers safely.
        let mut filtered = game.panel.clone();
        filtered.filter = "yes".into();
        game.restore_panel(filtered).unwrap();
        assert!(game.panel.filter.is_empty());
        assert_eq!(game.panel.row, Some(row(id, ATTACK | NO)));
    }
    table.press(Input::Enter, &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert!(!game.mission.world.npc(id).unwrap().hostile);
    assert!(game.commands().is_empty());
}

/// The first blow needs confirmation and can be declined for free. An
/// enemy still has a menu and rejects conversation instead of exposing the floor.
#[test]
fn aggression_checks_the_target_and_records_only_a_confirmed_attack() {
    let mut game = shelter();
    let id = resident(&game);
    let before = game.mission.world.elapsed_moves();
    examine(&mut game, id);
    assert!(game.pick(EXAMINE.id, row(id, ATTACK | YES), '.').is_err());
    game.key('a').unwrap();
    assert_eq!(shortcuts(&game), "YN");
    assert_eq!(game.panel.row, Some(row(id, ATTACK | NO)));
    Table::new(&game).press(Input::Down, &mut game);
    assert_eq!(game.panel.row, Some(row(id, ATTACK | NO)));
    assert_eq!(
        current(&game, Language::En).unwrap().title,
        "You may be attacked!  Proceed?"
    );
    assert_eq!(
        current(&game, Language::Ko).unwrap().title,
        "공격받을 수 있습니다! 계속 진행합니까?"
    );
    let mut copy = reload(&game);
    assert_same(&game, &copy, "attack question");
    let mut escaped = reload(&game);
    Table::new(&escaped).press(Input::Esc, &mut escaped);
    game.key('N').unwrap();
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(escaped.mode, Mode::Move);
    assert_same(
        &game,
        &escaped,
        "Esc and N both decline and return to the map",
    );
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert!(!game.mission.world.npc(id).unwrap().hostile);
    assert!(game
        .replay(&format!("{{examine:{}:n}}", row(id, ATTACK)))
        .is_err());
    copy.key('Y').unwrap();
    assert_eq!(copy.mode, Mode::Move);
    assert!(copy.mission.world.elapsed_moves() > before);
    assert!(copy.mission.world.npc(id).unwrap().hostile);
    assert_eq!(
        copy.commands(),
        format!("{{examine:{}:n}}", row(id, ATTACK | YES))
    );
    assert_same(&copy, &replayed(&copy), "confirmed attack");
    assert_same(&copy, &reload(&copy), "hostile resident");
    let before = copy.mission.world.elapsed_moves();
    examine(&mut copy, id);
    assert_eq!(shortcuts(&copy), "tspwiradS");
    let list = current(&copy, Language::En).unwrap();
    assert!(
        !list
            .rows
            .iter()
            .find(|r| r.shortcut == Some('S'))
            .unwrap()
            .enabled
    );
    let mut clicked = reload(&copy);
    let talk = list.rows.iter().find(|r| r.shortcut == Some('t')).unwrap();
    Table::new(&clicked).done(talk.command.clone(), &mut clicked);
    copy.key('t').unwrap();
    assert_eq!(copy.mode, Mode::Move);
    for game in [&copy, &clicked] {
        let Some(Notice::Kept(message)) = &game.notice else {
            panic!("no hostile reply")
        };
        assert!(message.text(Language::En).contains("is hostile!"));
    }
    assert_same(&copy, &clicked, "tapping Talk preserves the hostile reply");
    assert_eq!(copy.mission.world.elapsed_moves(), before);
    examine(&mut copy, id);
    copy.key('a').unwrap();
    assert_eq!(copy.mode, Mode::Move);
    assert!(copy.mission.world.elapsed_moves() > before);
}

/// A capital T belongs to the ally tutorial, and s and S there are different
/// topics. Esc returns to the same physical row without advancing the world.
#[test]
fn ally_tutorial_preserves_case_and_selection() {
    let (mut game, id) = companion();
    let before = game.mission.world.elapsed_moves();
    examine(&mut game, id);
    assert_eq!(shortcuts(&game), "tspwiracT");
    game.key('T').unwrap();
    assert_eq!(shortcuts(&game), "uirsctnmavhgbSMf");
    let mut desk = Table::new(&game);
    for (key, title) in [
        ('s', "Shouted Commands"),
        ('S', "Social Interaction"),
        ('r', "Radio Communication"),
    ] {
        desk.press(Input::Char(key), &mut game);
        let list = current(&game, Language::En).unwrap();
        assert_eq!(list.title, title);
        assert!(list.passage.is_some());
        frames(&game);
        game.key('\u{1b}').unwrap();
        assert_eq!(game.panel.row, Some(row(id, TIP | u64::from(key))));
    }
    game.key('\u{1b}').unwrap();
    assert_eq!(game.mode, Mode::Move);
    assert!(game.panel().is_none());
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert!(game.commands().is_empty());
}

/// A lower-case s trades places with a willing ally. The two positions,
/// charge and replay all come from the same resident action as a mouse pick.
#[test]
fn swap_with_an_ally_charges_the_actual_action_once() {
    let (mut game, id) = companion();
    let world = &game.mission.world;
    let before = world.elapsed_moves();
    let to = world.npc(id).unwrap().position;
    let dir = Direction::ALL
        .into_iter()
        .find(|&dir| world.player().neighbor(dir) == Some(to))
        .unwrap();
    let mut walking = world.clone();
    assert_eq!(
        walking.apply(crt_core::Action::Step(dir)),
        crt_core::Outcome::Moved
    );
    let cost = walking.elapsed_moves() - before + u64::from(world.elapsed_cost(200));
    assert!(world.can_swap_resident(id));
    assert!(!world.resident_swap_danger(id));
    examine(&mut game, id);
    game.key('s').unwrap();
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.mission.world.player(), to);
    assert_eq!(game.mission.world.elapsed_moves() - before, cost);
    assert_same(&game, &replayed(&game), "swapped positions");
}

/// Pushing uses lowercase p even though the client normally reserves it for
/// saving. Verify both command translation and the real 20-move charge.
#[test]
fn push_reaches_the_ally_instead_of_saving() {
    let (mut game, id) = companion();
    let before = game.mission.world.elapsed_moves();
    let cost = u64::from(game.mission.world.elapsed_cost(20));
    examine(&mut game, id);
    let mut desk = Table::new(&game);
    desk.press(Input::Char('p'), &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.mission.world.elapsed_moves() - before, cost);
    assert_eq!(game.commands(), format!("{{examine:{}:n}}", row(id, PUSH)));
    assert_same(&game, &replayed(&game), "push aside");
}

/// Uppercase S asks about the risk before revealing the selected NPC's
/// possessions. Browsing is free and a chosen item is charged only once.
#[test]
fn steal_keeps_the_resident_and_item_through_the_warning() {
    let mut game = shelter();
    let world = &mut game.mission.world;
    let here = world.player();
    let id = Direction::ALL
        .into_iter()
        .filter_map(|d| here.neighbor(d))
        .find_map(|at| world.spawn_npc("refugee_UyenTran", at).ok())
        .unwrap();
    let choices = world.steal_choices(id);
    assert!(!choices.is_empty());
    let before = world.elapsed_moves();
    let cost = u64::from(world.elapsed_cost(200));
    let mut game = Session::new(game.mission);
    examine(&mut game, id);
    game.key('S').unwrap();
    assert_eq!(shortcuts(&game), "YN");
    game.key('Y').unwrap();
    let list = current(&game, Language::En).unwrap();
    assert_eq!(list.title, "Steal which item?");
    assert_eq!(list.rows.len(), choices.len());
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert!(game.commands().is_empty());
    let selection = list.rows.last().unwrap().id;
    assert_eq!(selection, row(id, POCKET + choices.len() as u64 - 1));
    frames(&game);
    game.key('\u{1b}').unwrap();
    assert_eq!(game.mode, Mode::Move);
    assert!(game.pick(EXAMINE.id, selection, '.').is_err());
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert!(game.commands().is_empty());
    examine(&mut game, id);
    game.key('S').unwrap();
    game.key('Y').unwrap();
    game.pick(EXAMINE.id, selection, '.').unwrap();
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.mission.world.elapsed_moves() - before, cost);
    assert_same(&game, &replayed(&game), "steal the chosen item");
}

mod armor;
