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
    assert_eq!(game.mode, crate::controls::Mode::Move);
    for frame in frames(&game) {
        assert!(
            frame.contains("조종:") || frame.contains("Body:"),
            "{frame}"
        );
    }
    // Character sheet reflects the controlled companion rather than the original player.
    let companion = game
        .mission
        .world
        .controlled_companion()
        .expect("controlling companion");
    let companion_name = companion.name;
    let companion_stats = companion.stats;
    game.key('%').unwrap();
    let snap = crate::view::snapshot::Snapshot::new(
        &game,
        crate::client::status::Status::default(),
        Language::En,
    );
    let expected_companion_block = crate::view::snapshot::StatBlock {
        strength: companion_stats.strength,
        dexterity: companion_stats.dexterity,
        intelligence: companion_stats.intelligence,
        perception: companion_stats.perception,
        strength_base: None,
        dexterity_base: None,
        intelligence_base: None,
        perception_base: None,
    };
    assert_eq!(snap.hud.stats, Some(expected_companion_block));
    assert_eq!(
        snap.character_sheet.as_ref().unwrap().stats,
        expected_companion_block
    );
    let ko_name = Language::Ko
        .resident_name(&game.mission.world, &companion_name)
        .to_owned();
    let ko_snap = crate::view::snapshot::Snapshot::new(
        &game,
        crate::client::status::Status::default(),
        Language::Ko,
    );
    assert_eq!(
        ko_snap.hud.survivor.as_deref(),
        Some(format!("{ko_name} · 동료").as_str())
    );
    assert_eq!(ko_snap.character_sheet.as_ref().unwrap().name, ko_name);
    assert!(
        ko_snap
            .character_sheet
            .as_ref()
            .unwrap()
            .profession
            .is_empty(),
        "controlling companion header must not repeat Companion"
    );
    for frame in frames(&game) {
        let is_ko = frame.contains("동료 몸 조종 중");
        let shown = if is_ko { &ko_name } else { &companion_name };
        assert!(frame.contains(shown), "{frame}");
        assert!(is_ko || frame.contains("Controlling companion"), "{frame}");
        assert!(
            !frame.contains(&format!("({})", companion_stats.strength)),
            "companion stats must not show player base diff:\n{frame}"
        );
    }
    game.cancel();
    // Community menu hides trade/attack/template metadata on the player's old body.
    game.key('"').unwrap();
    if game.community.selected(&game.mission.world).map(|n| n.id) != game.mission.world.left_body()
    {
        game.key(']').unwrap();
    }
    assert_eq!(
        game.community.selected(&game.mission.world).map(|n| n.id),
        game.mission.world.left_body()
    );
    for frame in frames(&game) {
        assert!(
            frame.contains("원래 몸") || frame.contains("Your old body"),
            "{frame}"
        );
        assert!(!frame.contains("survivor_camper"), "{frame}");
        assert!(
            !frame.contains("* 공격") && !frame.contains("* Attack"),
            "{frame}"
        );
        assert!(
            !frame.contains("B 구매") && !frame.contains("B buy"),
            "{frame}"
        );
    }
    for key in ['b', 's', 'd', '*'] {
        assert!(game.key(key).is_err(), "old body allowed {key:?}");
    }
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
    assert_eq!(resumed.mode, crate::controls::Mode::Move);
    frames(&resumed);
}

/// A companion recruited via Follow and then told to Guard stays in Companion
/// orders even after the player walks out of earshot.
/// Why: `obeys()` previously required `events.allies`, dropping shelter followers
/// from F1 as soon as they were ordered to guard. How: recruit with
/// `NpcAction::Follow`, issue `g` Guard in Companion orders, walk away, and
/// confirm `ORDERS.available` stays true.
#[test]
fn a_guarding_companion_stays_in_orders_out_of_earshot() {
    let (mut game, id) = party(Wave::CURRENT);
    let row = u64::from(id) * RULE_SLOTS;
    game.open_panel(ORDERS.id).unwrap();
    game.pick(ORDERS.id, row, 'g').unwrap();
    game.cancel();
    assert!(game.mission.world.obeys_player(id));
    assert!(game.mission.world.companion_orders_active());
    assert!((ORDERS.available)(&game));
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
