use super::*;
use crate::{
    client::{
        tests::{assert_same, Table},
        Button, Command,
    },
    view::{snapshot::Snapshot, Language},
    web::window::local_command,
};
use crt_core::{Combatant, EdgeSubject, Item, Outcome};

/// Put a recorded zombie on the old edge, one row off our crossing.
/// The first blow back across it is diagonal and cannot use a fallback exit.
fn encounter() -> (Session<'static>, usize, Point, Direction) {
    let mut game = shelter(42);
    let w = &mut game.mission.world;
    let bat = w.give_starting_item(Item::Bat).unwrap();
    w.replace_starting_weapon(bat).unwrap();
    let (border, _) = w.native_exit(Direction::East).unwrap();
    walk_to(&mut game, border);
    let (at, dir) = [
        (Direction::North, Direction::NorthWest),
        (Direction::South, Direction::SouthWest),
    ]
    .into_iter()
    .find_map(|(step, dir)| {
        let at = border.neighbor(step)?;
        game.mission.world.map().standing_cost(at)?;
        Some((at, dir))
    })
    .unwrap();
    let slot = game.mission.world.spawn_tutorial_zombie(at).unwrap();
    let mut table = Table::new(&game);
    table.done(
        Command::Action {
            id: "safemode".into(),
        },
        &mut game,
    );
    table.done(Command::Key { key: '6' }, &mut game);
    assert_ne!(game.mission.world.active_zone(), "bn/start");
    assert!(game.mission.world.scenario_melee_target(dir));
    (game, slot, at, dir)
}

fn enemy_hp(game: &Session<'_>, slot: usize) -> Option<u16> {
    game.mission
        .world
        .visible_edge_creatures(&checkout().1)
        .into_iter()
        .find_map(|c| match c.subject {
            EdgeSubject::Monster {
                zone: "bn/start",
                monster,
                ..
            } if monster.spawn_index() == slot => Some(monster.hp),
            _ => None,
        })
}

/// Walk back toward the same parked zombie with safe mode off. A map click
/// must stop on the local side, before the crossing, and W must ask there.
/// Smoke between the two maps hides the monster without blocking the diagonal.
#[test]
fn scenario_edge_walk_stops_before_the_last_local_square_only_with_sight() {
    use super::chart::request;
    use crate::{
        client::{walk::Walk, Input},
        controls::campaign::route::RouteStop,
    };

    let (mut game, slot, enemy, _) = encounter();
    assert!(!game.safe_mode.enabled);
    let landing = game.mission.world.player();
    let away = if enemy.y < landing.y {
        Direction::NorthEast
    } else {
        Direction::SouthEast
    };
    let back = if enemy.y < landing.y {
        Direction::SouthWest
    } else {
        Direction::NorthWest
    };
    game.key(step_key(away)).unwrap();
    assert_eq!(game.mission.world.player(), Point { x: 1, y: enemy.y });
    assert!(enemy_hp(&game, slot).is_some());
    let when = game.mission.world.elapsed_moves();
    let actions = game.commands().to_owned();
    let local = Walk::plan(&game, landing).unwrap();
    assert_eq!(Walk::steering_stop(&game, back), Some(RouteStop::Enemy));
    assert_eq!(local.next(&game), None);
    assert_eq!(Walk::steering_stop(&game, Direction::East), None);

    let mut table = Table::new(&game);
    table.type_keys("m4", &mut game);
    request(&mut table, &mut game, None);
    request(&mut table, &mut game, None);
    assert!(game.map_travel.confirm);
    request(&mut table, &mut game, Some(true));
    table.done(Command::Stride {}, &mut game);
    let asked = table.walk.as_ref().unwrap().stop_question().unwrap();
    let text = asked.text.text(crate::view::Language::En);
    assert_eq!(text, "The zombie is dangerously close! Cancel Auto-move?");
    table.press(Input::Char('Y'), &mut game);
    assert!(table.walk.is_none());
    assert_eq!(game.mission.world.elapsed_moves(), when);
    assert_eq!(game.commands(), actions);

    let screen = Point { x: 0, y: enemy.y };
    game.mission
        .world
        .add_field(screen, FieldKind::Smoke, 3)
        .unwrap();
    assert!(enemy_hp(&game, slot).is_none());
    assert_eq!(Walk::steering_stop(&game, back), None);
    assert_eq!(local.next(&game), Some(step_key(back)));
}

/// Tab must see the same diagonal zombie as a movement key. Check that
/// safe mode stops it first, then compare both attacks from the same save.
#[test]
fn scenario_edge_melee_autoattack_matches_a_directional_strike() {
    let (mut game, slot, _, dir) = encounter();
    let mut table = Table::new(&game);
    let action = |id: &str| Command::Action { id: id.into() };
    table.done(action("safemode"), &mut game);
    let here = position(&game);
    let before = game.mission.world.elapsed_moves();
    let hp = enemy_hp(&game, slot).expect("visible zombie across the boundary");
    table.done(action("autoattack"), &mut game);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert_eq!(enemy_hp(&game, slot), Some(hp));

    table.done(action("ignore_enemy"), &mut game);
    let mut typed = reload(&game);
    typed.key(step_key(dir)).unwrap();
    table.done(action("autoattack"), &mut game);
    assert_eq!(position(&game), here);
    assert!(matches!(
        game.mission.last,
        Some((Outcome::Hit | Outcome::Missed | Outcome::Killed, _))
    ));
    assert_same(
        &game,
        &typed,
        "Tab and directional strike across the boundary",
    );
}

/// Compare an adjacent click with a real movement key, then resume on
/// both sides of the fatal blow. Only a later step may enter the corpse square.
#[test]
fn scenario_edge_melee_crosses_only_after_the_kill() {
    let (mut game, slot, at, dir) = encounter();
    let mut table = Table::new(&game);
    let key = step_key(dir);
    table.done(
        Command::Action {
            id: "safemode".into(),
        },
        &mut game,
    );
    let before = game.mission.world.elapsed_moves();
    let here = position(&game);
    table.done(Command::Key { key }, &mut game);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    table.done(
        Command::Action {
            id: "ignore_enemy".into(),
        },
        &mut game,
    );
    let mut typed = reload(&game);
    let hp = enemy_hp(&game, slot).expect("the visible target");
    let frame = Snapshot::for_web(&game, Default::default(), Language::En);
    let target = frame.scene.player.at.neighbor(dir).unwrap();
    let command = local_command(
        Command::Click {
            x: target.x,
            y: target.y,
            button: Button::Primary,
        },
        &game,
        false,
    );
    assert_eq!(command, Command::Key { key });
    table.done(command, &mut game);
    typed.key(key).unwrap();
    assert_same(&game, &typed, "step and click across the seam");
    assert_eq!(position(&game), here);
    let (result, cost) = game.mission.last.unwrap();
    assert!(matches!(result, Outcome::Missed | Outcome::Hit));
    assert!(cost > 0);
    assert_eq!(game.mission.world.elapsed_moves(), before + cost);
    assert_eq!(
        enemy_hp(&game, slot),
        Some(hp - game.mission.world.damage_dealt())
    );
    let mut resumed = reload(&game);
    let kills = game.mission.world.kills();
    let start = game.commands().len();
    let mut incoming = false;
    for _ in 0..32 {
        game.key(key).unwrap();
        assert_eq!(position(&game), here);
        let w = &game.mission.world;
        incoming |= w.combat_report().unwrap().attacks.iter().any(|r| {
            matches!(&r.attacker, Combatant::Monster(id) if id == "mon_zombie")
                && r.defender == Combatant::Player
        });
        if matches!(game.mission.last, Some((Outcome::Killed, _))) {
            break;
        }
    }
    assert!(incoming, "the opponent must earn a turn");
    assert_eq!(game.mission.world.kills(), kills + 1);
    assert_eq!(enemy_hp(&game, slot), None);
    resumed.replay(&game.commands()[start..]).unwrap();
    assert_same(&game, &resumed, "replay after a nonlethal strike");
    assert!(game.mission.world.corpses().all(|c| c.slot != slot));
    let mut after = reload(&game);
    after.key(key).unwrap();
    let w = &after.mission.world;
    assert_eq!(w.active_zone(), "bn/start");
    assert_eq!(w.player(), at);
    assert!(w
        .corpses()
        .any(|c| c.slot == slot && c.position == at && c.monster == "mon_zombie"));
    reload(&after);
}
