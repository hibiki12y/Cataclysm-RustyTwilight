use super::*;
use crate::{
    controls::{
        community::orders::{ORDERS, RULE_SLOTS},
        panels::tests::{frames, reload, replayed, stocked},
        Session,
    },
    mission::CampaignRules,
    view::Language,
};
use crt_core::{community::NpcAction, Wave};

/// A survivor with a companion who follows, both there from the start of the
/// recorded game.
fn party(wave: Wave) -> (Session<'static>, u32) {
    let mut mission = stocked(CampaignRules::Wave(wave)).initial.clone();
    let world = &mut mission.world;
    let player = world.player();
    let id = crt_core::Direction::ALL
        .into_iter()
        .filter_map(|d| player.neighbor(d))
        .find_map(|at| world.spawn_npc("survivor_camper", at).ok())
        .expect("room for a companion");
    world.interact_npc(id, NpcAction::Follow).unwrap();
    (Session::new(mission), id)
}

fn saved(game: &Session) -> serde_json::Value {
    serde_json::to_value(game.mission.world.snapshot().unwrap()).unwrap()
}

/// The player opens the orders list and takes the companion's body, waits,
/// and goes back from the row of their old body. Each screen fits, the
/// recorded commands give the same game, and a checkpoint in the middle
/// resumes.
#[test]
fn control_is_taken_and_returned_from_the_orders_list() {
    let (mut game, id) = party(Wave::CURRENT);
    let row = u64::from(id) * RULE_SLOTS;
    let me = game.mission.world.player();
    game.open_panel(ORDERS.id).unwrap();
    game.pick(ORDERS.id, row, KEY).unwrap();
    assert_eq!(game.mission.world.left_body(), Some(id));
    assert_ne!(game.mission.world.player(), me);
    frames(&game);
    game.cancel();
    game.key('.').unwrap();

    let mut resumed = reload(&game);
    assert_eq!(saved(&resumed), saved(&game));
    assert_eq!(saved(&replayed(&game)), saved(&game));

    resumed.open_panel(ORDERS.id).unwrap();
    resumed
        .pick(ORDERS.id, row, crate::controls::panels::SELECT)
        .unwrap();
    for frame in frames(&resumed) {
        assert!(
            frame.contains("원래 몸") || frame.contains("Your old body"),
            "{frame}"
        );
    }
    resumed.pick(ORDERS.id, row, KEY).unwrap();
    assert_eq!(resumed.mission.world.left_body(), None);
    frames(&resumed);
}

/// A game from before the rule shows the orders list without the deed.
#[test]
fn an_old_game_has_no_such_deed() {
    let (game, id) = party(Wave::of_release("0.209.0").unwrap());
    let menu = crate::controls::PanelMenu {
        id: ORDERS.id.into(),
        row: Some(u64::from(id) * RULE_SLOTS),
        ..Default::default()
    };
    for language in [Language::Ko, Language::En] {
        let list = crate::view::community::orders::orders_list(&game, &menu, language);
        assert!(list.actions.iter().all(|a| a.key != Some(KEY)));
    }
}
