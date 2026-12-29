//! The question before a meal with warnings, in both languages.

use super::*;

fn reload(s: &Session) -> Session<'static> {
    let (data, maps) = populated_catalog();
    let bytes = crate::checkpoint::encode(data, s).unwrap();
    let resumed = crate::checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(bytes, crate::checkpoint::encode(data, &resumed).unwrap());
    resumed
}

/// A new survivor is not thirsty, so an apple would waste its water and `!`
/// asks first. The key of Yes eats: a second `!` leaves the question, and a save
/// with the open question loads. The recorded keys replay to the same state.
#[test]
fn a_meal_with_warnings_waits_for_enter() {
    let mut game = campaign(None);
    game.replay(",/apple.").unwrap();
    let id = game.menu.rows(&game.mission.world, game.mode)[0].id;
    let before = game.mission.world.elapsed_moves();
    game.key('!').unwrap();
    assert!(game.menu.confirm_meal);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    let question = [
        (
            "이미 배가 불러서 남는 양은 버려집니다.",
            "You are full. The excess will be wasted.",
        ),
        (
            "그래도 먹을까요?  Y 예  N [아니오]",
            "Eat it anyway?  Y Yes  N [No]",
        ),
    ];
    shows(&game, &question);
    let mut game = reload(&game);
    shows(&game, &question);
    game.key('!').unwrap();
    assert!(!game.menu.confirm_meal);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    game.key('!').unwrap();
    game.key('.').unwrap();
    assert!(game.mission.world.elapsed_moves() > before);
    assert!(
        game.commands().ends_with(&format!(",{id}!.")),
        "{}",
        game.commands()
    );
    shows(&game, &[("사과(을)를 먹었습니다.", "You eat your apple.")]);
    let mut replayed = campaign(None);
    replayed.replay(game.commands()).unwrap();
    assert_eq!(
        replayed.mission.world.elapsed_moves(),
        game.mission.world.elapsed_moves()
    );
    assert_eq!(
        serde_json::to_value(replayed.mission.world.snapshot().unwrap()).unwrap(),
        serde_json::to_value(game.mission.world.snapshot().unwrap()).unwrap()
    );
    reload(&game);
}

/// The detail rows name the mood, the recent meals and the warnings of the
/// selected food.
#[test]
fn food_rows_show_the_mood_and_recent_meals() {
    let mut game = campaign(None);
    game.replay("aeddva,/canteen..;/canteen.!.~2;/canteen.")
        .unwrap();
    shows(
        &game,
        &[("2일간 1번 먹음", "eaten 1x in 2 days"), ("의욕", "Morale")],
    );
}
