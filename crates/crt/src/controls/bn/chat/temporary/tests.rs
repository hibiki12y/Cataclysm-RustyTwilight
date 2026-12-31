use super::*;
use crate::{
    client::{
        tests::{assert_same, checkout, shelter, Table},
        Command, Input,
    },
    controls::{
        panels::tests::{frames, reload, replayed},
        Mode,
    },
    mission::Start,
    view::panels,
};
use crt_core::{character::CharacterOptions, community::Duty, Survivor, MOVES_PER_TURN};

/// A profession supplies real teammates in the initial save and on replay.
fn party() -> Session<'static> {
    let (data, maps) = checkout();
    let character = CharacterOptions {
        name: Some("Kim".into()),
        scenario: "evacuee".into(),
        profession: "frat".into(),
        map_start: true,
        freeform: true,
        ..Default::default()
    };
    let start = Start {
        campaign: true,
        scenario_world: true,
        seed: Some(42),
        character: Some(&character),
        frontier_spawns: Some(false),
        survivor: Some(Survivor::new(data)),
        combat: true,
        ranged: true,
        ..Default::default()
    };
    let game = Session::new(start.build(data, Some(maps)).unwrap());
    assert_eq!(game.mission.world.followers_in_earshot().len(), 2);
    game
}

fn pick(game: &mut Session, key: char) {
    let list = panels::current(game, Language::En).unwrap();
    assert_eq!(list.id, CHAT.id);
    let row = list
        .rows
        .iter()
        .find(|row| row.shortcut == Some(key))
        .unwrap();
    assert_eq!(
        row.command,
        Command::Choose {
            panel: CHAT.id.into(),
            row: row.id,
            action: '.'
        }
    );
    game.pick(CHAT.id, row.id, '.').unwrap();
}

fn open(game: &mut Session) {
    game.open_panel(CHAT.id).unwrap();
    pick(game, 'o');
    assert!(game.panel().unwrap().issuing_temporary_orders());
}

/// In the temporary menu g must never post a guard and d must never raise
/// danger. Change multiple orders before paying one quiet turn on exit.
#[test]
fn done_and_no_guns_do_not_alias_guard_and_danger() {
    let mut game = party();
    let ids = game.mission.world.followers_in_earshot();
    open(&mut game);
    let list = panels::current(&game, Language::En).unwrap();
    assert_eq!(
        list.rows
            .iter()
            .filter_map(|r| r.shortcut)
            .collect::<String>(),
        "dfgpcmso"
    );
    frames(&game);
    assert!(game.commands().is_empty());
    assert!(game.pick(CHAT.id, 'g' as u64, '.').is_err());
    pick(&mut game, 'g');
    for &id in &ids {
        let npc = game.mission.world.npc(id).unwrap();
        assert_eq!(npc.duty, Duty::Follow);
        assert_eq!(npc.rules().forced.get(&AllyRule::UseGuns), Some(&false));
    }
    let mut resumed = reload(&game);
    assert_same(&game, &resumed, "active temporary menu");
    assert_eq!(resumed.mission.world.elapsed_moves(), 0);
    let rows = panels::current(&resumed, Language::En).unwrap().rows;
    assert!(rows
        .iter()
        .any(|r| r.shortcut == Some('g') && r.cells[0].starts_with("Use whatever")));
    assert!(rows.iter().all(|r| r.detail.contains("Use guns off")));
    assert!(panels::current(&resumed, Language::Ko)
        .unwrap()
        .rows
        .iter()
        .all(|r| r.detail.contains("총기 사용 끔")));
    for key in ['f', 'p', 'c', 'm', 's'] {
        pick(&mut resumed, key);
    }
    for &id in &ids {
        let rules = resumed.mission.world.npc(id).unwrap().rules();
        assert_eq!(rules.forced.len(), 5);
        for (rule, state) in [
            (AllyRule::UseGuns, false),
            (AllyRule::ForbidEngage, true),
            (AllyRule::AllowPulp, false),
            (AllyRule::FollowClose, false),
            (AllyRule::AllowSleep, true),
        ] {
            assert_eq!(rules.forced.get(&rule), Some(&state));
        }
    }
    assert_eq!(resumed.mission.world.elapsed_moves(), 0);
    let cost = resumed.mission.world.elapsed_cost(MOVES_PER_TURN);
    pick(&mut resumed, 'd');
    assert_eq!(resumed.mode, Mode::Move);
    assert_eq!(resumed.mission.world.elapsed_moves(), u64::from(cost));
    for &id in &ids {
        let npc = resumed.mission.world.npc(id).unwrap();
        assert_eq!(npc.duty, Duty::Follow);
        assert!(!npc.rules().forced.contains_key(&AllyRule::AvoidDoors));
    }
    assert_same(&resumed, &replayed(&resumed), "temporary orders");
    assert_same(&resumed, &reload(&resumed), "finished temporary orders");
}

/// Esc in the filter only cancels editing. Esc in the menu retains the
/// chosen rules and completes the same quiet action as d, even after a save.
#[test]
fn escaping_a_filter_then_the_menu_finishes_only_once() {
    let mut game = party();
    let mut table = Table::new(&game);
    open(&mut game);
    table.press(Input::Char('/'), &mut game);
    table.type_keys("xyz", &mut game);
    table.press(Input::Esc, &mut game);
    assert!(game.panel().unwrap().issuing_temporary_orders());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    pick(&mut game, 'g');
    let mut done = reload(&game);
    pick(&mut done, 'd');
    table.press(Input::Char('/'), &mut game);
    table.type_keys("xyz", &mut game);
    table.press(Input::Enter, &mut game);
    assert!(panels::current(&game, Language::En)
        .unwrap()
        .rows
        .is_empty());
    table.press(Input::Esc, &mut game);
    assert_same(&game, &done, "Esc and Done");
    assert_same(&game, &replayed(&game), "escaped orders");
    game.open_panel(CHAT.id).unwrap();
    table.press(Input::Esc, &mut game);
    assert_same(&game, &done, "cancel top-level chat");
}

/// Post one guard, then send the other teammate wake, danger and clear
/// orders. Both the temporary and shouted paths must leave the guard alone.
#[test]
fn chat_orders_exclude_guards_and_replay_the_same_targets() {
    let mut game = party();
    let ids = game.mission.world.followers_in_earshot();
    let (guard, follower) = (ids[0], ids[1]);
    open(&mut game);
    pick(&mut game, 'g');
    pick(&mut game, 'd');
    game.open_panel(CHAT.id).unwrap();
    pick(&mut game, 'g');
    game.pick(CHAT.id, super::super::target('g', guard), '.')
        .unwrap();
    assert_eq!(game.mission.world.followers_in_earshot(), [follower]);
    let guard_rules = game.mission.world.npc(guard).unwrap().rules().into_owned();
    open(&mut game);
    pick(&mut game, 'o');
    pick(&mut game, 'd');
    assert!(game
        .mission
        .world
        .npc(follower)
        .unwrap()
        .rules()
        .forced
        .is_empty());
    for key in ['w', 'D', 'r'] {
        let before = game.mission.world.elapsed_moves();
        let cost = game.mission.world.elapsed_cost(MOVES_PER_TURN);
        game.open_panel(CHAT.id).unwrap();
        pick(&mut game, key);
        assert_eq!(game.mode, Mode::Move);
        let world = &game.mission.world;
        assert_eq!(world.elapsed_moves() - before, u64::from(cost));
        assert_eq!(world.npc(guard).unwrap().rules().as_ref(), &guard_rules);
        let rules = world.npc(follower).unwrap().rules();
        match key {
            'w' => assert_eq!(rules.forced.get(&AllyRule::AllowSleep), Some(&false)),
            'D' => assert_eq!(rules.forced.get(&AllyRule::AvoidDoors), Some(&true)),
            _ => assert!(rules.forced.is_empty()),
        }
    }
    assert_same(&game, &replayed(&game), "chat command recipients");
    assert_same(&game, &reload(&game), "only followers changed");
}

/// A stale or forged choice cannot reach a guard or create orders on a map
/// without followers. Mixed monologues retain the text and warn color.
#[test]
fn unoffered_orders_are_rejected_and_mixed_monologues_keep_their_tone() {
    let mut game = shelter();
    for id in [WAKE, DANGER, RELAX, choice('g'), choice('d')] {
        assert!(game.replay(&format!("{{chat:{id}:.}}")).is_err());
        assert!(game.commands().is_empty());
    }
    for prefix in ["Mixed", "혼합"] {
        let msg = super::super::monologue(&format!("{prefix}: 서로 다른 결과"));
        assert_eq!(msg.tone(), Tone::Warn);
        assert_eq!(msg.text(Language::Ko), "서로 다른 결과");
    }
}
