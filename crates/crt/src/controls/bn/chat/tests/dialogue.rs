use super::*;
use crate::controls::step_key;

fn talk(game: &Session) -> ListPanel {
    let list = panels::current(game, Language::En).unwrap();
    assert_eq!(list.id, TALK.id);
    assert!(list.passage.is_some());
    list
}

fn leave(game: &mut Session<'static>, table: &mut Table) {
    let command = talk(game)
        .actions
        .into_iter()
        .find(|a| a.key == Some('x'))
        .unwrap()
        .pick;
    table.done(command, game);
    assert!(game.mission.world.talking_to().is_none());
    assert_eq!(game.mode, Mode::Move);
}

/// Step away from the generated resident, then reuse the actual chat
/// button. A checkpoint and a replay must address the same NPC by id.
#[test]
fn a_shelter_conversation_can_start_beyond_arms_reach() {
    let start = shelter();
    let id = start
        .mission
        .world
        .npcs()
        .find(|n| n.template == "scenario_starting_npc")
        .unwrap()
        .id;
    let mut game = Direction::ALL
        .into_iter()
        .find_map(|dir| {
            let mut game = Session::new(start.initial.clone());
            game.key(step_key(dir)).ok()?;
            (game.mode == Mode::Move && game.mission.world.can_chat_at_distance(id)).then_some(game)
        })
        .expect("the evac shelter has a second visible square");
    let mut table = Table::new(&game);
    let before = game.mission.world.elapsed_moves();
    let cost = u64::from(game.mission.world.elapsed_cost(MOVES_PER_TURN));
    assert!(!CommunityMenu::neighbors(&game.mission.world).any(|n| n.id == id));
    open(&mut game, &mut table);
    select(&mut game, &mut table, 't');
    assert_eq!(game.mission.world.talking_to(), Some(id));
    assert!(game
        .commands()
        .ends_with(&format!("{{chat:{}:.}}", target('t', id))));
    assert_eq!(game.mission.world.elapsed_moves(), before + cost);
    let mut resumed = reload(&game);
    assert_same(&game, &resumed, "distant shelter greeting");
    assert_eq!(talk(&game), talk(&resumed));
    leave(&mut resumed, &mut table);
    assert_eq!(resumed.mission.world.elapsed_moves(), before + cost);
    assert_same(&resumed, &replayed(&resumed), "same distant speaker");
}

/// A distant camper can tell their story while trading and other physical
/// interactions stay locked. Scroll and filter without changing the cost.
#[test]
fn an_answer_uses_its_displayed_letter_and_cannot_bypass_reach() {
    let mut game = shelter();
    let world = &mut game.mission.world;
    let here = world.player();
    let id = Direction::ALL
        .into_iter()
        .filter_map(|dir| here.neighbor(dir)?.neighbor(dir))
        .filter(|at| world.can_see(*at))
        .collect::<Vec<_>>()
        .into_iter()
        .find_map(|at| world.spawn_npc("survivor_camper", at).ok())
        .unwrap();
    assert!(world.can_chat_at_distance(id));
    let mut game = Session::new(game.mission);
    let mut table = Table::new(&game);
    open(&mut game, &mut table);
    select(&mut game, &mut table, 't');
    let speaker = panels::current(&game, Language::En)
        .unwrap()
        .rows
        .into_iter()
        .find(|row| row.id == target('t', id))
        .unwrap();
    table.done(speaker.command, &mut game);
    let before = game.mission.world.elapsed_moves();
    let first = talk(&game);
    let answer = &first.rows[0];
    assert_eq!(answer.shortcut, Some('a'));
    assert!(answer.enabled);
    table.done(answer.command.clone(), &mut game);
    let list = talk(&game);
    let previous = &list.passage.as_ref().unwrap().history;
    assert_eq!(previous.len(), 1);
    assert_eq!(previous[0].reply, answer.cells[0]);
    assert!(!previous[0].speech.is_empty());
    assert_eq!(list.rows[1].shortcut, Some('b'));
    assert!(!list.rows[1].enabled);
    assert!(list.rows[1].detail.contains("move closer"));
    assert!(panels::current(&game, Language::Ko).unwrap().rows[1]
        .detail
        .contains("가까이"));
    table.press(Input::Up, &mut game);
    assert!(talk(&game).rows.last().unwrap().selected);
    table.press(Input::Down, &mut game);
    assert!(talk(&game).rows[0].selected);
    let blocked = list.rows[1].id;
    table.done(list.rows[1].command.clone(), &mut game);
    assert!(talk(&game).rows[1].selected);
    assert!(game.pick(TALK.id, blocked, '.').is_err());
    assert_eq!(talk(&game).passage.unwrap().history.len(), 1);
    table.press(Input::Char('/'), &mut game);
    table.done(
        Command::Text {
            text: "trade".into(),
        },
        &mut game,
    );
    table.press(Input::Enter, &mut game);
    assert_eq!(talk(&game).rows[0].shortcut, Some('b'));
    assert!(game.pick(TALK.id, list.rows[0].id, '.').is_err());
    table.press(Input::Char('/'), &mut game);
    table.press(Input::Esc, &mut game);
    table.done(list.rows[0].command.clone(), &mut game);
    assert_eq!(talk(&game).passage.unwrap().history.len(), 2);
    // The exchanges keep their source, so a change of the language shows them
    // in Korean too, also without translation files.
    let korean = panels::current(&game, crate::translate::Tongue::bundled_korean()).unwrap();
    for turn in korean.passage.unwrap().history {
        for text in [turn.speech, turn.reply] {
            assert!(text.chars().any(|c| ('가'..='힣').contains(&c)), "{text}");
        }
    }
    assert!(game.pick(TALK.id, blocked, '.').is_err());
    leave(&mut game, &mut table);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert_same(&game, &replayed(&game), "story without trade");
}
