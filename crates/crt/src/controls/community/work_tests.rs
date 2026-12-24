//! The orders that set a companion to work, as a player gives them.
use crt_core::{
    community::{LaborKind, NpcAction},
    Direction, Survivor,
};

use crate::{
    client::tests::checkout,
    controls::{panels::tests::frames, CommunityMenu, Session},
    mission::{CampaignRules, Start},
};

/// What: a follower beside unsorted planks is offered sorting in both
/// languages, takes it up, shows it and stops it. Why: the orders must be
/// seen at 56x21 and 80x24 and reach the rules. How: press the keys of the
/// community screen and read the frames.
#[test]
fn a_companion_takes_and_stops_work_from_the_screen() {
    let (data, maps) = checkout();
    let start = Start {
        campaign: true,
        campaign_rules: CampaignRules::default(),
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut mission = start.build(data, Some(maps)).unwrap();
    let here = mission.world.player();
    let id = Direction::ALL
        .into_iter()
        .filter_map(|d| here.neighbor(d))
        .find_map(|at| mission.world.spawn_npc("refugee_UyenTran", at).ok())
        .expect("a free square");
    mission.world.interact_npc(id, NpcAction::Follow).unwrap();
    // The start may stand where nothing can lie, so look for two squares.
    let free: Vec<_> = Direction::ALL
        .into_iter()
        .filter_map(|d| here.neighbor(d))
        .filter(|&at| mission.world.npc(id).unwrap().position != at)
        .filter(|&at| mission.world.clone().place_item_by_id(at, "2x4", 1).is_ok())
        .collect();
    let world = &mut mission.world;
    world
        .add_loot_zone("LOOT_UNSORTED", free[0], free[0])
        .unwrap();
    world.add_loot_zone("LOOT_WOOD", free[1], free[1]).unwrap();
    // More than one trip, so that the work goes on after the first turn.
    world.place_item_by_id(free[0], "2x4", 40).unwrap();
    let mut game = Session::new(mission);
    let at = CommunityMenu::neighbors(&game.mission.world)
        .position(|n| n.id == id)
        .unwrap();
    // The order closes the screen, so each look opens it again.
    let open = |game: &mut Session| {
        game.key('"').unwrap();
        for _ in 0..at {
            game.key(']').unwrap();
        }
    };
    open(&mut game);
    for frame in frames(&game) {
        assert!(
            frame.contains("5 Sort items") || frame.contains("5 물품 정리"),
            "{frame}"
        );
    }
    // The number picks the order and the period gives it.
    game.replay("5.").unwrap();
    assert_eq!(game.mission.world.resident_labor(id), Some(LaborKind::Sort));
    open(&mut game);
    for frame in frames(&game) {
        assert!(
            frame.contains("9 Stop work") || frame.contains("9 작업 중지"),
            "{frame}"
        );
    }
    game.replay("9.").unwrap();
    assert_eq!(game.mission.world.resident_labor(id), None);
}
