mod dialogue;
mod unicode;

use super::*;
use crate::{
    client::{
        tests::{assert_same, campaign, checkout, shelter, Table},
        Command, Input, Refused,
    },
    controls::{
        panels::tests::{frames, reload, replayed},
        Mode,
    },
    mission::Start,
};
use crt_core::{
    character::CharacterOptions,
    community::{Duty, NpcAction},
    Direction, Survivor,
};

fn open(game: &mut Session<'static>, table: &mut Table) {
    let choices = Language::En.choices(game);
    let button = choices.iter().find(|row| row.key == Some('C')).unwrap();
    assert_eq!(button.pick, Command::Panel { id: CHAT.id.into() });
    table.done(button.pick.clone(), game);
}

fn select(game: &mut Session<'static>, table: &mut Table, key: char) {
    let list = panels::current(game, Language::Ko).unwrap();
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
    table.done(row.command.clone(), game);
}

/// A lone crash survivor can shout without a conversation partner. Check
/// the public command and compare its full result with the original key.
#[test]
fn a_lone_survivor_can_yell_and_legacy_community_still_opens() {
    let (data, maps) = checkout();
    let character = CharacterOptions {
        name: Some("Kim".into()),
        scenario: "heli_crash".into(),
        profession: "assassin".into(),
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
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    let mut reference = Session::new(game.initial.clone());
    let mut table = Table::new(&game);
    open(&mut game, &mut table);
    let list = panels::current(&game, Language::En).unwrap();
    assert_eq!(
        list.rows
            .iter()
            .filter_map(|row| row.shortcut)
            .collect::<String>(),
        "abOE"
    );
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    table.press(Input::Esc, &mut game);
    assert_same(&game, &reference, "cancel chat");
    open(&mut game, &mut table);
    select(&mut game, &mut table, 'a');
    reference.key('&').unwrap();
    assert_eq!(game.commands(), "&");
    assert!(game.mission.world.elapsed_moves() > 0);
    assert_same(&game, &reference, "one real shout");

    let mut legacy = campaign(Default::default(), None);
    assert!(legacy.open_panel(CHAT.id).is_err());
    legacy.key('"').unwrap();
    assert_eq!(legacy.mode, Mode::Community);
}

/// The two editors accept command letters as text, reject overflow and
/// resume their drafts. Only a loud sentence should make a shout sound.
#[test]
fn speech_is_unicode_text_and_only_yelling_makes_noise() {
    let mut noise = Vec::new();
    for (key, prefix) in [('O', "good: "), ('b', "")] {
        let mut game = shelter();
        let mut table = Table::new(&game);
        open(&mut game, &mut table);
        select(&mut game, &mut table, key);
        let draft = format!("{prefix}대피소 PRq./{{}}");
        let text = |text: &str| Command::Text { text: text.into() };
        table.done(text(&draft), &mut game);
        assert_eq!(game.text_field().unwrap().char_limit(), Some(128));
        let mut copy = reload(&game);
        assert_same(&game, &copy, "speech draft");
        let suffix = "하".repeat(128 - draft.chars().count());
        table.done(text(&suffix), &mut copy);
        for extra in ["x", "\n", "\u{202e}"] {
            table.refused(text(extra), &mut copy, Refused::Text);
        }
        assert_eq!(copy.text_field().unwrap().text, format!("{draft}{suffix}"));
        assert!(copy.commands().is_empty());
        assert_eq!(copy.mission.world.elapsed_moves(), 0);
        let expected = copy.mission.world.elapsed_cost(MOVES_PER_TURN);
        table.press(Input::Enter, &mut copy);
        assert_eq!(copy.mode, Mode::Move);
        assert_eq!(copy.mission.world.elapsed_moves(), u64::from(expected));
        let world = &copy.mission.world;
        noise.push(world.sound_at(world.player()));
        assert!(copy.visible_messages().any(|(_, entry)| {
            entry.message.text(Language::En).contains("대피소 PRq./{}")
                && (key != 'O' || entry.message.tone() == Tone::Good)
        }));
        assert!(!copy.commands().contains("PRq"));
        assert_same(&copy, &reload(&copy), "submitted speech");
        assert_same(&copy, &replayed(&copy), "speech history");
    }
    assert!(noise[1] > noise[0], "{noise:?}");
}

/// A damaged save or replay must not turn a filter into speech, swap the
/// two text fields, or add another action through the encoded sentence.
#[test]
fn speech_revalidates_the_record_and_saved_prompt() {
    let mut game = shelter();
    game.open_panel(CHAT.id).unwrap();
    game.pick(CHAT.id, SENTENCE, '.').unwrap();
    let mut bad = game.panel().unwrap().clone();
    bad.row = Some(MONOLOGUE);
    assert!(game.restore_panel(bad).is_err());
    game.key('\u{1b}').unwrap();
    game.key('/').unwrap();
    assert_eq!(game.text_field().unwrap().char_limit(), None);
    game.cancel();
    for record in [
        format!("{{chat:{SENTENCE}:chat-monologue=61}}"),
        format!("{{chat:{SENTENCE}:chat-yell={}}}", "61".repeat(129)),
        format!("{{chat:{MONOLOGUE}:chat-monologue=e280ae}}"),
        format!("{{chat:{}:.}}", CLEAR + 99),
    ] {
        assert!(game.replay(&record).is_err(), "{record}");
        assert_eq!(game.mission.world.elapsed_moves(), 0);
        assert!(game.commands().is_empty());
    }
}

/// Repeating the same emote extends it. A different one replaces it,
/// and clearing it removes the real timed effect from the next checkpoint.
#[test]
fn emotes_use_the_existing_effect_clock_and_survive_replay() {
    let mut game = shelter();
    let mut table = Table::new(&game);
    for (key, expected) in [
        ('b', Some("dazed_emote")),
        ('b', Some("dazed_emote")),
        ('c', Some("high_emote")),
        ('a', None),
    ] {
        open(&mut game, &mut table);
        select(&mut game, &mut table, 'E');
        let list = panels::current(&game, Language::En).unwrap();
        assert_eq!(list.rows.len(), 22);
        assert_eq!(list.rows[1].cells, ["Dazed"]);
        assert!(list.rows.iter().all(|r| !r.cells[0].contains("_emote")));
        let mut copy = reload(&game);
        assert_same(&game, &copy, "emote choices");
        let before = game.mission.world.elapsed_moves();
        let extend = game.mission.world.native_modifier_active("dazed_emote") && key == 'b';
        select(&mut copy, &mut table, key);
        assert!(copy.mission.world.elapsed_moves() > before);
        assert_eq!(copy.mode, Mode::Move);
        {
            let mut active = copy
                .mission
                .world
                .native_modifiers()
                .filter(|m| m.id.ends_with("_emote"));
            let emote = active.next();
            assert_eq!(emote.map(|m| m.id), expected);
            assert!(active.next().is_none());
            if let Some(m) = emote {
                assert_eq!(m.remaining_moves > 30 * u64::from(MOVES_PER_TURN), extend);
                assert_eq!(
                    (
                        m.strength,
                        m.dexterity,
                        m.intelligence,
                        m.perception,
                        m.speed
                    ),
                    (0, 0, 0, 0, 0)
                );
            }
        }
        assert_same(&copy, &reload(&copy), "active emote");
        assert_same(&copy, &replayed(&copy), "emote history");
        game = copy;
    }
}

/// A conversation uses the chosen NPC even when another survivor is
/// present. Guarding and following are actual orders charged only once.
#[test]
fn choosing_a_speaker_and_orders_reuses_their_canonical_actions() {
    let mut game = shelter();
    let world = &mut game.mission.world;
    let here = world.player();
    let id = Direction::ALL
        .into_iter()
        .filter_map(|dir| here.neighbor(dir))
        .find_map(|at| world.spawn_npc("survivor_camper", at).ok())
        .unwrap();
    game.open_panel(CHAT.id).unwrap();
    frames(&game);
    game.pick(CHAT.id, 't' as u64, '.').unwrap();
    if game.panel().is_some_and(|menu| menu.id == CHAT.id) {
        game.pick(CHAT.id, target('t', id), '.').unwrap();
    }
    assert!(game.commands().ends_with(&format!("{{talk:{id}:.}}")));

    let mut game = shelter();
    let world = &mut game.mission.world;
    let id = Direction::ALL
        .into_iter()
        .filter_map(|dir| here.neighbor(dir))
        .find_map(|at| world.spawn_npc("mi-go_prisoner", at).ok())
        .unwrap();
    world.interact_npc(id, NpcAction::Open).unwrap();
    world.interact_npc(id, NpcAction::Reply(0)).unwrap();
    assert!(world.is_player_ally(id));
    for (key, duty) in [('g', Duty::Guard), ('f', Duty::Follow)] {
        game.open_panel(CHAT.id).unwrap();
        let before = game.mission.world.elapsed_moves();
        let cost = game.mission.world.elapsed_cost(MOVES_PER_TURN);
        game.pick(CHAT.id, key as u64, '.').unwrap();
        assert_eq!(game.mission.world.npc(id).unwrap().duty, duty);
        assert_eq!(game.mission.world.elapsed_moves() - before, u64::from(cost));
        let row = u64::from(id) * RULE_SLOTS;
        assert!(game
            .commands()
            .ends_with(&format!("{{orders:{row}:{key}}}")));
    }
}

/// What: C opens the chat, as the menus say, and c still closes a door. Why:
/// both letters asked for a door (#169). How: press them in a new shelter,
/// then type C as an older record did.
#[test]
fn an_uppercase_c_opens_the_chat() {
    let mut game = shelter();
    let mut table = Table::new(&game);
    table.press(Input::Char('C'), &mut game);
    assert_eq!(game.panel().unwrap().id, CHAT.id);
    table.press(Input::Esc, &mut game);
    table.press(Input::Char('c'), &mut game);
    assert_ne!(game.mode, Mode::Panel);
    assert!(game.commands().is_empty());
    let mut old = shelter();
    old.replay("C").ok();
    assert!(old.panel().is_none());
}

/// What: the list of followers offers a talk as far as the chat does. Why:
/// it asked for the next square (#175). How: free a prisoner, who joins, post
/// them as a guard, take steps away and start the talk from the list.
#[test]
fn a_visible_follower_can_be_called_from_the_list_of_factions() {
    let mut start = shelter();
    let world = &mut start.mission.world;
    let here = world.player();
    let id = Direction::ALL
        .into_iter()
        .filter_map(|dir| here.neighbor(dir))
        .find_map(|at| world.spawn_npc("mi-go_prisoner", at).ok())
        .unwrap();
    world.interact_npc(id, NpcAction::Open).unwrap();
    world.interact_npc(id, NpcAction::Reply(0)).unwrap();
    world.interact_npc(id, NpcAction::Guard).unwrap();
    let mut game = Direction::ALL
        .into_iter()
        .find_map(|dir| {
            let mut game = Session::new(start.mission.clone());
            game.key(crate::controls::step_key(dir)).ok()?;
            game.mission.world.can_chat_at_distance(id).then_some(game)
        })
        .expect("a second visible square");
    assert!(game.mission.world.obeys_player(id));
    let mut table = Table::new(&game);
    game.open_panel("factions").unwrap();
    let list = panels::current(&game, Language::En).unwrap();
    let row = list.rows.iter().find(|r| r.id == u64::from(id)).unwrap();
    assert!(row.detail.contains("Within interaction range"));
    let talk = Command::Choose {
        panel: "factions".into(),
        row: row.id,
        action: '.',
    };
    table.done(talk, &mut game);
    assert_eq!(game.mission.world.talking_to(), Some(id));
}
