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

/// What: a follower beside an unsorted zone is offered sorting in both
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
    mission
        .world
        .add_loot_zone("LOOT_UNSORTED", here, here)
        .unwrap();
    let mut game = Session::new(mission);
    let at = CommunityMenu::neighbors(&game.mission.world)
        .position(|n| n.id == id)
        .unwrap();
    game.key('"').unwrap();
    for _ in 0..at {
        game.key(']').unwrap();
    }
    for frame in frames(&game) {
        assert!(
            frame.contains("Sort items") || frame.contains("정리 맡기기"),
            "{frame}"
        );
    }
    game.key('5').unwrap();
    assert_eq!(game.mission.world.resident_labor(id), Some(LaborKind::Sort));
    for frame in frames(&game) {
        assert!(
            frame.contains("Stop work") || frame.contains("작업 중지"),
            "{frame}"
        );
    }
    game.key('9').unwrap();
    assert_eq!(game.mission.world.resident_labor(id), None);
}
