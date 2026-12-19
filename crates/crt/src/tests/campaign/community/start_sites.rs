//! Travel through the normal campaign entrance, then restore the full game.
//! A prior checkpoint must retain the original single-sector destination.
use super::*;
use crate::mission::CampaignRules;

const CAMP: &str = "MISSION_FREE_MERCHANTS_EVAC_2";
const GUARD: &str = "MISSION_OLD_GUARD_REP_2";
const RADIO: &str = "MISSION_ROBOFAC_MERC_1_RADIO";

fn arrive(id: &str, rules: CampaignRules) -> Session<'static> {
    let (data, maps) = checkout();
    let mut game = Session::new(
        Start {
            campaign: true,
            campaign_rules: rules,
            seed: Some(42),
            quest_id: Some(id),
            survivor: Some(Survivor {
                strength: 20,
                dexterity: 20,
                melee: 10,
                ..Survivor::new(data)
            }),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    assert_eq!(
        game.mission.region_exit(Direction::East).is_some(),
        rules < CampaignRules::MissionStartSites
    );
    game.replay("\"a.aeddvag>>>>>>>>d").unwrap();
    assert_eq!(game.mission.world.field_target().unwrap().0, id);
    resume(&game)
}

/// The same keys and seed must reproduce four parked vehicles and
/// the campsite stains, with no extra target or automatic completion.
#[test]
fn mission_start_sites_restore_camp_without_retrofitting_an_older_save() {
    let game = arrive(CAMP, CampaignRules::MissionStartSites);
    let world = &game.mission.world;
    assert_eq!(
        world
            .vehicles()
            .filter(|v| v.zone == world.active_zone())
            .count(),
        4
    );
    assert_eq!(world.map().initial_traps().len(), 3);
    assert_eq!(world.map().blood_stains().count(), 6);
    assert!(!world.quest_ready(1));
    let old = arrive(CAMP, CampaignRules::CompanionRewards);
    let world = &old.mission.world;
    assert_eq!(
        world
            .vehicles()
            .filter(|v| v.zone == world.active_zone())
            .count(),
        0
    );
    assert!(world.map().initial_traps().is_empty());
    assert_eq!(world.map().blood_stains().count(), 0);
}

/// Enter the tower and guard post by ordinary inputs. The hunter in
/// sector seven and the unmarked tower creatures are separate actors.
#[test]
fn mission_start_sites_distinguish_the_guard_and_tower_targets_after_load() {
    let game = arrive(GUARD, CampaignRules::MissionStartSites);
    let world = &game.mission.world;
    assert_eq!(world.map().width(), 72);
    assert_eq!(
        world
            .npcs()
            .filter(|n| n.template == "old_guard_rep")
            .count(),
        1
    );
    assert_eq!(world.field_target().unwrap().1, Point { x: 60, y: 60 });
    assert_eq!(
        world
            .npcs()
            .filter(|n| n.template == "scavenger_hunter")
            .count(),
        1
    );
    assert!(!world.quest_ready(1));
    let game = arrive(RADIO, CampaignRules::MissionStartSites);
    let world = &game.mission.world;
    assert_eq!(world.field_target().unwrap().2, 1);
    assert_eq!(
        world
            .monsters()
            .iter()
            .filter(|m| m.kind.id().starts_with("mon_leech_"))
            .count(),
        10
    );
    assert!(!world.quest_ready(1));
}
