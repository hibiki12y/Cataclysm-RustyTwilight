use super::*;
use crate::{
    client::{tests::Table, Command, Input, Refused, Reply},
    controls::{
        look::{Key, LIST_ITEMS},
        panels::SELECT,
        Mode,
    },
    view::{panels::ListPanel, scene::MapWindow, snapshot::Snapshot, Language},
};
use crt_core::Outcome;

fn frame(game: &Session) -> Snapshot {
    Snapshot::for_web(game, Default::default(), Language::En)
}

fn creatures(table: &mut Table, game: &mut Session<'static>) -> ListPanel {
    if game.look_cursor().is_some() {
        table.press(Input::Char('v'), game);
    } else {
        table.done(
            Command::Action {
                id: LIST_ITEMS.id.into(),
            },
            game,
        );
    }
    let mut list = frame(game).list.unwrap();
    if list.title == "Nearby items" {
        table.press(Input::Char('t'), game);
        list = frame(game).list.unwrap();
    }
    assert_eq!(list.title, "Nearby creatures");
    list
}

fn choose(row: u64, action: char) -> Command {
    Command::Choose {
        panel: LIST_ITEMS.id.into(),
        row,
        action,
    }
}

fn button(list: &ListPanel, key: char) -> Command {
    list.actions
        .iter()
        .find(|a| a.key == Some(key))
        .unwrap()
        .pick
        .clone()
}

/// A neutral survivor is covered by BN's shared human rule. Create the
/// first custom rule in the editor, then edit from LOOK → V, reload, and
/// replay the same committed changes without moving the original cursor.
#[test]
fn nearby_creature_rule_for_humans_keeps_the_look_cursor() {
    let mut game = shelter(42);
    let mut table = Table::new(&game);
    let original = creatures(&mut table, &mut game);
    assert!(!original
        .actions
        .iter()
        .any(|a| matches!(a.key, Some('a' | 'r'))));
    let npc = original
        .rows
        .iter()
        .find(|r| matches!(Key::read(r.id), Some(Key::Npc(_))))
        .unwrap();
    table.refused(choose(npc.id, 'a'), &mut game, Refused::NotNow);
    table.press(Input::Esc, &mut game);
    game.open_panel("safe_mode").unwrap();
    game.pick("safe_mode", 0, crate::safe_mode::ADD).unwrap();
    game.type_text("unused*|hostile|2").unwrap();
    table.press(Input::Enter, &mut game);
    table.press(Input::Esc, &mut game);
    let before = game.safe_mode.clone();
    assert!(before.threat(&game.mission).is_none());
    table.done(Command::Panel { id: "look".into() }, &mut game);
    table.press(Input::Right, &mut game);
    let cursor = game.look_cursor().unwrap();
    creatures(&mut table, &mut game);
    let name = &npc.cells[1];
    assert!(!name.is_empty());
    table.type_keys(&format!("/{name}"), &mut game);
    table.press(Input::Enter, &mut game);
    table.done(choose(npc.id, SELECT), &mut game);
    let selected = frame(&game).list.unwrap();
    assert_eq!(button(&selected, 'a'), choose(npc.id, 'a'));
    table.done(button(&selected, 'a'), &mut game);
    assert_eq!(game.safe_mode.rules.last().unwrap().name, "human");
    assert!(game.safe_mode.threat(&game.mission).is_some());
    let mut replay = shelter(42);
    replay.replay(game.commands()).unwrap();
    assert_eq!(replay.safe_mode, game.safe_mode);
    let offset = game.commands().len();
    game = reload(&game);
    let shown = frame(&game).list.unwrap();
    assert_eq!(&shown.filter, name);
    assert_eq!(button(&shown, 'r'), choose(npc.id, 'r'));
    table.press(Input::Char('r'), &mut game);
    assert_eq!(game.safe_mode, before);
    assert_eq!(frame(&game).list.unwrap(), selected);
    table.press(Input::Esc, &mut game);
    assert_eq!(game.look_cursor(), Some(cursor));
    replay.replay(&game.commands()[offset..]).unwrap();
    assert_eq!(replay.safe_mode, before);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
}

/// Delayed clicks may target a different visible row, a vanished row, or
/// the right creature behind a draft or a filter. None can change a rule.
#[test]
fn nearby_creature_rule_rejects_stale_hidden_and_invalid_rows() {
    let mut game = cemetery();
    let row = add_zombie(&mut game, true);
    game.safe_mode
        .add_rule("*", crate::safe_mode::RuleAttitude::Hostile, 2, false)
        .unwrap();
    let before = game.safe_mode.clone();
    let history = game.commands().to_owned();
    let mut table = Table::new(&game);
    let list = creatures(&mut table, &mut game);
    let other = list.rows.iter().find(|r| r.id != row).unwrap().id;
    table.done(choose(row, SELECT), &mut game);
    let add = button(&frame(&game).list.unwrap(), 'a');
    assert_eq!(add, choose(row, 'a'));
    table.refused(choose(0, 'a'), &mut game, Refused::NotNow);
    table.refused(choose(u64::MAX, 'a'), &mut game, Refused::Gone);
    table.refused(Command::Key { key: 'A' }, &mut game, Refused::NotNow);
    table.done(choose(other, SELECT), &mut game);
    table.refused(add.clone(), &mut game, Refused::Gone);
    table.done(choose(row, SELECT), &mut game);
    table.done(Command::Slot { index: Some(0) }, &mut game);
    assert!(matches!(table.send(add.clone(), &mut game), Reply::Ignored));
    table.press(Input::Esc, &mut game);
    table.type_keys("/aRr-no-such-creature", &mut game);
    let editing = frame(&game).list.unwrap();
    assert_eq!(editing.edit.unwrap().text, "aRr-no-such-creature");
    assert!(!editing
        .actions
        .iter()
        .any(|a| matches!(a.key, Some('a' | 'r'))));
    table.refused(add.clone(), &mut game, Refused::NotNow);
    table.press(Input::Enter, &mut game);
    assert!(frame(&game).list.unwrap().rows.is_empty());
    table.refused(add.clone(), &mut game, Refused::Gone);
    table.press(Input::Esc, &mut game);
    assert!(matches!(table.send(add, &mut game), Reply::Ignored));
    assert_eq!(game.safe_mode, before);
    assert_eq!(game.commands(), history);
}

/// An item reset and a creature rule share the letter r. Switching tabs
/// must invalidate either saved button without changing the other setting.
#[test]
fn nearby_creature_rule_and_item_reset_have_different_targets() {
    let mut game = shelter(42);
    let world = &mut game.mission.world;
    let at = Direction::ALL
        .into_iter()
        .filter_map(|dir| world.player().neighbor(dir))
        .find(|&p| world.gaze().sees_items(p) && world.can_drop_at(p))
        .unwrap();
    world.place_single_by_id(at, "hammer").unwrap();
    game.safe_mode
        .add_rule("HuMaN", crate::safe_mode::RuleAttitude::Any, 1, true)
        .unwrap();
    let before = game.safe_mode.clone();
    let mut table = Table::new(&game);
    let list = creatures(&mut table, &mut game);
    let npc = list
        .rows
        .iter()
        .find(|r| matches!(Key::read(r.id), Some(Key::Npc(_))))
        .unwrap()
        .id;
    table.done(choose(npc, SELECT), &mut game);
    let remove = button(&frame(&game).list.unwrap(), 'r');
    table.press(Input::Char('b'), &mut game);
    table.type_keys("fhammer", &mut game);
    table.press(Input::Enter, &mut game);
    let items = frame(&game).list.unwrap();
    let reset = button(&items, 'r');
    assert_eq!(reset, choose(0, 'r'));
    table.refused(remove.clone(), &mut game, Refused::Gone);
    table.refused(choose(items.rows[0].id, 'r'), &mut game, Refused::Gone);
    assert_eq!(frame(&game).list.unwrap(), items);
    table.press(Input::Char('R'), &mut game);
    assert!(frame(&game).list.unwrap().filter.is_empty());
    table.press(Input::Char('t'), &mut game);
    table.done(choose(npc, SELECT), &mut game);
    table.refused(reset, &mut game, Refused::NotNow);
    assert_eq!(game.safe_mode, before);
    table.done(remove, &mut game);
    assert!(game.safe_mode.rules.is_empty());
    assert!(!frame(&game)
        .list
        .unwrap()
        .actions
        .iter()
        .any(|a| matches!(a.key, Some('a' | 'r'))));
}

/// A nearby zombie gives the pistol two distinct targets, even if only one
/// of the cemetery's original monsters is in range. A recorded birth also
/// keeps the same physical row on checkpoint restore.
fn add_zombie(game: &mut Session, in_range: bool) -> u64 {
    let world = &mut game.mission.world;
    let here = world.player();
    let gaze = world.gaze();
    let range = world.wielded_ranged().unwrap().range;
    let distance = |p: Point| here.x.abs_diff(p.x).max(here.y.abs_diff(p.y));
    let at = (0..world.map().height())
        .flat_map(|y| (0..world.map().width()).map(move |x| Point { x, y }))
        .filter(|&p| {
            if in_range {
                (1..=2).contains(&distance(p))
            } else {
                distance(p) > range
            }
        })
        .filter(|&p| gaze.sees(p) && world.map().standing_cost(p).is_some())
        .filter(|&p| {
            world.npc_at(p).is_none()
                && world.vehicle_at(p).is_none()
                && !world.monsters().iter().any(|m| m.position == p)
        })
        .min_by_key(|&p| distance(p))
        .expect("a visible, empty patch of cemetery");
    if !in_range {
        assert!(matches!(world.shot_preview(at), Err(Outcome::OutOfRange)));
    }
    Key::Monster(world.spawn_tutorial_zombie(at).unwrap() as u64).id()
}

/// Choose a creature other than the initial TARGET. LOOK must return the
/// filtered list, and f must keep that creature under the reticle on reload
/// without spending a move, recording a shot or taking a round from the M9.
#[test]
fn nearby_creature_look_and_aim_keep_the_selected_monster() {
    let mut game = cemetery();
    add_zombie(&mut game, true);
    let before = position(&game);
    let elapsed = game.mission.world.elapsed_moves();
    let history = game.commands().to_owned();
    game.key('*').unwrap();
    let default = game.aim.unwrap().target;
    let mut table = Table::new(&game);
    table.press(Input::Esc, &mut game);
    let list = creatures(&mut table, &mut game);
    let world = &game.mission.world;
    let (row, at) = list
        .rows
        .iter()
        .find_map(|row| {
            let Key::Monster(id) = Key::read(row.id)? else {
                return None;
            };
            let at = world.monster_position(id)?;
            (at != default && world.shot_preview(at).is_ok()).then_some((row, at))
        })
        .expect("another visible target within pistol range");
    table.type_keys(&format!("/{}", row.terms[0]), &mut game);
    table.press(Input::Enter, &mut game);
    table.done(choose(row.id, SELECT), &mut game);
    let selected = frame(&game).list.unwrap();
    assert_eq!(selected.filter, row.terms[0]);
    assert!(selected.rows.iter().any(|r| r.id == row.id && r.selected));
    assert!(!selected.actions.iter().any(|a| a.key == Some('m')));
    let mut projected = at;
    MapWindow::for_mission(&game.mission)
        .unwrap()
        .translate(&mut projected);
    assert_eq!(selected.nearby.as_ref().unwrap().at, Some(projected));
    let look = button(&selected, 'x');
    let aim = button(&selected, 'f');
    assert_eq!(look, choose(row.id, 'x'));
    assert_eq!(aim, choose(row.id, 'f'));
    table.done(look, &mut game);
    assert_eq!(game.look_cursor().unwrap().at, at);
    game = reload(&game);
    assert_eq!(frame(&game).scene.focus, Some(projected));
    table.press(Input::Esc, &mut game);
    assert_eq!(frame(&game).list.unwrap(), selected);
    table.done(aim, &mut game);
    assert_eq!(game.mode, Mode::Aim);
    assert_eq!(game.aim.unwrap().target, at);
    assert_eq!(game.mission.world.wielded_ranged().unwrap().rounds, 15);
    game = reload(&game);
    assert_eq!(game.aim.unwrap().target, at);
    assert_eq!(frame(&game).scene.focus, Some(projected));
    table.press(Input::Esc, &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(position(&game), before);
    assert_eq!(game.mission.world.elapsed_moves(), elapsed);
    assert_eq!(game.commands(), history);
    assert_eq!(game.mission.world.wielded_ranged().unwrap().rounds, 15);
}

/// Try the same two buttons behind the slot overlay, after selecting a
/// second row, and from LOOK → V. A creature beyond the M9's range can
/// still be inspected but must never offer a shot.
#[test]
fn nearby_creature_buttons_recheck_the_open_list_and_weapon_range() {
    let mut game = cemetery();
    let far = add_zombie(&mut game, false);
    let mut table = Table::new(&game);
    let elapsed = game.mission.world.elapsed_moves();
    let list = creatures(&mut table, &mut game);
    let near = list.rows.iter().find(|r| {
        matches!(Key::read(r.id), Some(Key::Monster(id)) if game.mission.world.monster_position(id)
            .is_some_and(|at| game.mission.world.shot_preview(at).is_ok()))
    }).unwrap().id;
    table.done(choose(near, SELECT), &mut game);
    let selected = frame(&game).list.unwrap();
    let buttons = [button(&selected, 'x'), button(&selected, 'f')];
    table.done(Command::Slot { index: Some(0) }, &mut game);
    for cmd in &buttons {
        assert!(matches!(table.send(cmd.clone(), &mut game), Reply::Ignored));
    }
    table.press(Input::Esc, &mut game);
    assert_eq!(frame(&game).list.unwrap(), selected);
    table.done(choose(far, SELECT), &mut game);
    let distant = frame(&game).list.unwrap();
    assert_eq!(button(&distant, 'x'), choose(far, 'x'));
    assert!(!distant.actions.iter().any(|a| a.key == Some('f')));
    table.refused(choose(far, 'f'), &mut game, Refused::NotNow);
    for cmd in &buttons {
        table.refused(cmd.clone(), &mut game, Refused::NotNow);
    }
    assert_eq!(frame(&game).list.unwrap(), distant);
    table.press(Input::Esc, &mut game);
    table.done(Command::Panel { id: "look".into() }, &mut game);
    table.press(Input::Right, &mut game);
    let cursor = game.look_cursor().unwrap();
    creatures(&mut table, &mut game);
    table.done(choose(near, SELECT), &mut game);
    let from_look = frame(&game).list.unwrap();
    for key in ['x', 'f', 'm'] {
        assert!(!from_look.actions.iter().any(|a| a.key == Some(key)));
        table.refused(choose(near, key), &mut game, Refused::NotNow);
    }
    assert_eq!(frame(&game).list.unwrap(), from_look);
    table.press(Input::Esc, &mut game);
    assert_eq!(game.look_cursor(), Some(cursor));
    assert!(game.aim.is_none());
    assert_eq!(game.mission.world.elapsed_moves(), elapsed);
    assert_eq!(game.mission.world.wielded_ranged().unwrap().rounds, 15);
    assert!(game.commands().is_empty());
}
