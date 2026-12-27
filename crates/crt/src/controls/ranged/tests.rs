use super::*;
use crate::{
    client::{
        tests::{assert_same, shelter, Table},
        Button, Command,
    },
    controls::gear_testing::{give, reload},
    view::Language,
};
use crt_core::Outcome;

fn equipped(kit: &[&str]) -> (Session<'static>, Vec<u64>) {
    let mut game = shelter();
    let ids: Vec<_> = kit.iter().map(|name| give(&mut game, name)).collect();
    game.mission.world.replace_starting_weapon(ids[0]).unwrap();
    (game, ids)
}

fn button(game: &Session, key: char) -> Option<Command> {
    Language::En
        .choices(game)
        .into_iter()
        .find(|row| row.key == Some(key))
        .map(|row| row.pick)
}

fn select_square(game: &mut Session<'static>, table: &mut Table) -> Point {
    let world = &game.mission.world;
    let target = Direction::ALL
        .into_iter()
        .filter_map(|d| world.player().neighbor(d))
        .find(|&at| {
            world.map().standing_cost(at).is_some()
                && world.npc_at(at).is_none()
                && !world.monsters().iter().any(|m| m.position == at)
                && world.can_see(at)
        })
        .unwrap();
    game.key('*').unwrap();
    table.done(
        Command::Click {
            x: target.x,
            y: target.y,
            button: Button::Primary,
        },
        game,
    );
    assert_eq!(game.aim.unwrap().target, target);
    target
}

/// Actual browser commands pick the advertised aim modes. The precise key
/// must fire instead of saving, and the replay must reproduce each shot.
#[test]
fn aimed_shots_resume_and_replay_as_the_chosen_sight_mode() {
    let kit = ["glock_19", "glockmag", "9mm"];
    for (label, key) in [('a', 'z'), ('c', 'c'), ('p', 'p')] {
        let (mut game, _) = equipped(&kit);
        game.key(':').unwrap();
        let mut table = Table::new(&game);
        let target = select_square(&mut game, &mut table);
        assert_eq!(button(&game, 'o'), None);
        assert!(game.key('o').is_err());
        let mut copy = reload(&game);
        assert_same(&game, &copy, "cursor before aimed shot");
        let choice = button(&copy, label).unwrap();
        assert_eq!(choice, Command::Key { key });
        let start = copy.mission.world.elapsed_moves();
        let trigger = copy.mission.world.shot_preview(target).unwrap().move_cost;
        let trigger = copy.mission.world.elapsed_cost(trigger);
        table.done(choice, &mut copy);
        assert_eq!(copy.mode, Mode::Move);
        assert_eq!(copy.mission.last.unwrap().0, Outcome::Fired);
        assert_eq!(copy.mission.world.wielded_ranged().unwrap().rounds, 14);
        assert_eq!(copy.mission.world.ranged_report().unwrap().target, target);
        assert!(copy.mission.world.elapsed_moves() - start > u64::from(trigger));
        assert!(copy.commands().ends_with(key));
        assert_same(&copy, &reload(&copy), "fired checkpoint");
        let mut replay = equipped(&kit).0;
        replay.replay(copy.commands()).unwrap();
        assert_same(&copy, &replay, "aimed shot replay");
    }
}

/// Switching ammo leaves bow aiming, opens the physical arrow picker and
/// consumes no arrow until the next shot. Reopen the menu through a checkpoint.
#[test]
fn bow_switch_ammo_picks_a_real_pack_without_firing() {
    let (mut game, ids) = equipped(&["shortbow", "arrow_wood", "arrow_wood"]);
    let mut table = Table::new(&game);
    let target = select_square(&mut game, &mut table);
    let before = game.commands().to_owned();
    let choice = button(&game, 'o').unwrap();
    assert_eq!(choice, Command::Key { key: 'o' });
    table.done(choice, &mut game);
    assert_eq!(game.panel().unwrap().id, "default-ammo");
    assert!(game.aim.is_none());
    assert_eq!(game.commands(), before);
    let mut game = reload(&game);
    let rounds = game.mission.world.loose_rounds(ids[2]).unwrap();
    game.pick("default-ammo", ids[2], '.').unwrap();
    assert_eq!(game.mission.world.preferred_ammo(ids[0]), Some(ids[2]));
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert_eq!(game.mission.world.loose_rounds(ids[2]), Some(rounds));
    let mut game = reload(&game);
    assert_eq!(select_square(&mut game, &mut table), target);
    let shot = button(&game, 'p').unwrap();
    table.done(shot, &mut game);
    assert_eq!(game.mission.last.unwrap().0, Outcome::Fired);
    assert_eq!(game.mission.world.loose_rounds(ids[2]), Some(rounds - 1));
    assert_eq!(game.mission.world.loose_rounds(ids[1]), Some(rounds));
}

/// The historic cursor 'a' is still west. A throw has neither shooting modes
/// nor a default-ammunition prompt, even if the survivor also holds a bow.
#[test]
fn old_cursor_routes_and_throwing_keep_their_own_controls() {
    let (mut game, ids) = equipped(&["shortbow", "arrow_wood", "rock"]);
    game.begin_aim(Some(ids[2])).unwrap();
    let before = game.aim.unwrap();
    game.key('a').unwrap();
    assert_eq!(
        game.aim.unwrap().target,
        before.target.neighbor(Direction::West).unwrap()
    );
    game.key('d').unwrap();
    assert_eq!(game.aim.unwrap(), before);
    for key in ['a', 'c', 'p', 'o'] {
        assert_eq!(button(&game, key), None);
    }
    for key in ['z', 'c', 'p', 'o'] {
        assert!(game.key(key).is_err());
    }
    assert_eq!(game.aim.unwrap(), before);
    let commands = game.commands().to_owned();
    game.key('d').unwrap();
    game.key('0').unwrap();
    assert_eq!(game.aim.unwrap().target, game.mission.world.player());
    assert_eq!(game.commands(), commands);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
}
