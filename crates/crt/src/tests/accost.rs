//! Attacking and disarming a resident from the resident pages, as a player
//! presses the keys.
use crt_core::{Direction, Survivor};

use crate::{
    client::tests::{assert_same, checkout, encode},
    controls::{
        panels::tests::{frames, reload},
        CommunityMenu, Mode, Session,
    },
    mission::{CampaignRules, Start},
};

/// A campaign with an armed neutral resident beside the player, and the page
/// of that resident open.
fn beside_an_armed_resident() -> (Session<'static>, u32) {
    let (mut game, id) = armed_neighbor();
    game.key('"').unwrap();
    assert_eq!(game.mode, Mode::Community);
    let index = CommunityMenu::neighbors(&game.mission.world)
        .position(|n| n.id == id)
        .unwrap();
    for _ in 0..index {
        game.key(']').unwrap();
    }
    (game, id)
}

/// The keys of the game played again. The history does not hold the arrival of
/// the resident, so the same setup is called first.
fn again(game: &Session) -> Session<'static> {
    let (mut copy, _) = armed_neighbor();
    copy.replay(game.commands()).unwrap();
    copy
}

fn armed_neighbor() -> (Session<'static>, u32) {
    let (data, maps) = checkout();
    let start = Start {
        campaign: true,
        campaign_rules: CampaignRules::default(),
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut mission = start.build(data, Some(maps)).unwrap();
    let at = mission.world.player();
    let catalog = data.community_catalog().unwrap();
    let neutral = catalog
        .templates()
        .iter()
        .filter(|(_, t)| !t.hostile && t.faction != "no_faction" && t.faction != "amf");
    let id = neutral
        .into_iter()
        .find_map(|(name, _)| {
            let mut world = mission.world.clone();
            let mut free = Direction::ALL.into_iter().filter_map(|d| at.neighbor(d));
            let id = free.find_map(|p| world.spawn_npc(name, p).ok())?;
            world.can_disarm(id).then(|| {
                mission.world = world;
                id
            })
        })
        .expect("an armed neutral resident");
    (Session::new(mission), id)
}

fn hostile(game: &Session, id: u32) -> bool {
    game.mission.world.npc(id).unwrap().hostile
}

/// The first page offers both entries. Each asks first; N leaves all as it
/// was. Y after a save and a load attacks through the melee path, the resident
/// turns hostile, and the replay of the history gives the same game. Why: BN
/// `npc_menu` with `on_attacked`.
#[test]
fn attacking_asks_then_angers_and_replays() {
    let (mut game, id) = beside_an_armed_resident();
    for frame in frames(&game) {
        assert!(frame.contains('*') && frame.contains('/'), "{frame}");
    }
    let before = encode(&game);
    game.key('*').unwrap();
    let screens = frames(&game);
    assert!(screens.iter().any(|f| f.contains("You may be attacked!")));
    assert!(screens.iter().any(|f| f.contains("공격받을 수 있습니다!")));
    assert!(game.key('j').is_err(), "only Y or N");
    game.key('n').unwrap();
    assert!(!hostile(&game, id));
    assert!(encode(&game) == before);

    game.key('*').unwrap();
    let mut game = reload(&game);
    let time = game.mission.world.elapsed_moves();
    game.key('y').unwrap();
    assert!(hostile(&game, id));
    assert!(game.mission.world.elapsed_moves() > time);
    assert_eq!(game.mode, Mode::Move);
    frames(&game);
    assert_same(&game, &again(&game), ());
    assert_same(&game, &reload(&game), ());
}

/// Disarming asks first and then moves the weapon or not by the dice of BN;
/// either way the resident turns hostile and the message is in both languages.
#[test]
fn disarming_asks_then_angers_and_replays() {
    let (mut game, id) = beside_an_armed_resident();
    game.key('/').unwrap();
    assert!(frames(&game).iter().any(|f| f.contains("Disarm: ")));
    game.key('y').unwrap();
    assert!(hostile(&game, id));
    assert_eq!(game.mode, Mode::Move);
    let screens = frames(&game);
    assert!(screens.iter().any(|f| f.contains("weapon")), "{screens:#?}");
    assert!(screens.iter().any(|f| f.contains("무기")), "{screens:#?}");
    assert_same(&game, &again(&game), ());
    assert_same(&game, &reload(&game), ());
}
