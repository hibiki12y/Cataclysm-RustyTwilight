//! Use the displayed window coordinates and the same dispatch as a web room.
use super::*;
use crate::{
    client::tests::{assert_same, encode, shelter, Table},
    controls::gear_testing::give,
    view::{snapshot::Snapshot, Language},
};

fn click(game: &Session, at: Point, button: Button) -> Command {
    let frame = Snapshot::for_web(game, Default::default(), Language::En);
    let window = frame.scene.window.unwrap();
    let [x, y] = window.origin;
    let mut at = at;
    window.translate(&mut at);
    Command::MapClick {
        origin: [x, y, frame.scene.floor.into()],
        at: [at.x, at.y],
        action: frame.action,
        mode: frame.mode,
        button,
        travel: frame.mode == Mode::Move && button == Button::Primary,
    }
}

fn send(table: &mut Table, game: &mut Session<'static>, cmd: Command) -> Reply {
    table.with_storage(|slots, walk, storage| {
        apply(
            cmd,
            game,
            Desk {
                slots,
                walk,
                storage,
            },
        )
    })
}

/// A second right click sent before TARGET was visible cannot fire.
/// A fresh one from TARGET fires exactly once, even if retransmitted.
#[test]
fn map_and_aim_clicks_cannot_be_reused_after_the_screen_changes() {
    let mut game = shelter();
    let gun = give(&mut game, "glock_19");
    give(&mut game, "glockmag");
    give(&mut game, "9mm");
    game.mission.world.replace_starting_weapon(gun).unwrap();
    game.key(':').unwrap();
    let mut table = Table::new(&game);
    let here = game.mission.world.player();
    let at = Point {
        x: here.x,
        y: here.y + 2,
    };
    game.mission.world.spawn_monster(at, "mon_zombie").unwrap();
    let rounds = |game: &Session| game.mission.world.wielded_ranged().unwrap().rounds;
    let initial = rounds(&game);
    let before = game.mission.world.elapsed_moves();
    let aim = click(&game, at, Button::Secondary);
    assert!(matches!(
        send(&mut table, &mut game, aim.clone()),
        Reply::Done
    ));
    assert_eq!(game.mode, Mode::Aim);
    assert!(matches!(send(&mut table, &mut game, aim), Reply::Ignored));
    assert_eq!(rounds(&game), initial);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    let fire = click(&game, at, Button::Secondary);
    assert!(matches!(
        send(&mut table, &mut game, fire.clone()),
        Reply::Done
    ));
    assert_eq!(rounds(&game), initial - 1);
    assert!(game.mission.world.elapsed_moves() > before);
    assert!(matches!(send(&mut table, &mut game, fire), Reply::Ignored));
    assert_eq!(rounds(&game), initial - 1);
}

/// BN previews a single adjacent step, including over an item. Verify
/// cancellation, confirmation and a stale click against real shelter play.
#[test]
fn adjacent_mouse_route_waits_for_confirmation_and_preserves_manual_pickup() {
    let mut game = shelter();
    let mut table = Table::new(&game);
    let here = game.mission.world.player();
    let at = here.neighbor(Direction::South).unwrap();
    let id = give(&mut game, "rock");
    game.mission.world.apply(crt_core::Action::Drop {
        id,
        count: 1,
        position: at,
    });
    assert_eq!(game.mission.world.instance(id).unwrap().position, Some(at));
    let before = encode(&game);
    let route = click(&game, at, Button::Primary);
    let cancel = click(&game, here, Button::Primary);
    assert!(matches!(
        send(&mut table, &mut game, route.clone()),
        Reply::Done
    ));
    let plan = table.walk.as_ref().unwrap();
    assert_eq!(plan.target, at);
    assert_eq!(plan.steps.len(), 1);
    assert!(plan.due.is_none());
    assert!(matches!(send(&mut table, &mut game, cancel), Reply::Done));
    assert!(table.walk.is_none());
    assert!(encode(&game) == before);
    let mut typed = crate::controls::gear_testing::reload(&game);
    for _ in 0..2 {
        assert!(matches!(
            send(&mut table, &mut game, route.clone()),
            Reply::Done
        ));
    }
    assert!(table.walk.as_ref().unwrap().due.is_some());
    assert!(encode(&game) == before);
    table.done(Command::Stride {}, &mut game);
    typed.key('2').unwrap();
    assert_same(&game, &typed, "adjacent mouse route");
    assert_eq!(game.mission.world.player(), at);
    assert!(matches!(send(&mut table, &mut game, route), Reply::Ignored));
    assert!(table.walk.is_none());
    assert_same(&game, &typed, "stale mouse route");
}

/// A direction chosen for e never turns into a walk, even when the
/// second packet arrives after the examination of empty floor is done.
#[test]
fn an_examine_click_is_bound_to_its_floor_and_direction_prompt() {
    let mut game = shelter();
    let mut table = Table::new(&game);
    table.done(
        Command::Action {
            id: "examine_manual".into(),
        },
        &mut game,
    );
    let here = game.mission.world.player();
    let at = here.neighbor(Direction::South).unwrap();
    let choose = click(&game, at, Button::Primary);
    for axis in 0..3 {
        let mut stale = choose.clone();
        if let Command::MapClick { ref mut origin, .. } = stale {
            origin[axis] += 1;
        }
        assert!(matches!(send(&mut table, &mut game, stale), Reply::Ignored));
        assert!(game.choosing_adjacent());
    }
    assert!(matches!(
        send(&mut table, &mut game, choose.clone()),
        Reply::Done
    ));
    assert_eq!(game.mode, Mode::Move);
    let finished = encode(&game);
    assert!(matches!(
        send(&mut table, &mut game, choose),
        Reply::Ignored
    ));
    assert_eq!(game.mission.world.player(), here);
    assert!(encode(&game) == finished);
    assert!(table.walk.is_none());
}
