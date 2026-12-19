use super::*;
use crate::mission::CampaignRules;
use crt_core::overmap::RegionCoord;

const JOB: &str = "MISSION_BEGGAR_2_PERMISSION";
const STAIRS: Point = Point { x: 24, y: 37 };
const LOCK: Point = Point { x: 25, y: 38 };
const DOOR: Point = Point { x: 26, y: 41 };

fn merchant(rules: CampaignRules) -> Session<'static> {
    let (data, maps) = checkout();
    let mut s = Session::new(
        Start {
            campaign: true,
            campaign_rules: rules,
            seed: Some(42),
            quest_id: Some(JOB),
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
    s.replay("\"a.aeddvag>>>>>>>>d").unwrap();
    assert_eq!(s.mission.region_name(), "evac_center_19");
    let id = s
        .mission
        .world
        .npcs()
        .find(|n| n.template == "evac_merchant")
        .unwrap()
        .id;
    walk(&mut s, Some(id));
    assert!(s.mission.world.quest_contact(id));
    s.replay("\"i.").unwrap();
    assert!(s.mission.world.quest_ready(1));
    if rules >= CampaignRules::RoofPermission {
        let approval = s.mission.community_report().unwrap();
        assert_eq!(
            Some(approval.message.as_str()),
            s.mission.world.roof_approval_message(id)
        );
        assert!(!approval.message.is_empty());
        let saved = resume(&s);
        assert_eq!(saved.mission.community_report(), Some(approval));
    }
    turn_in(&mut s, JOB, 0);
    s
}

/// Travel through both original sectors using real dialogue and movement.
/// The unlocked metal doors and open cardboard door survive a reload.
#[test]
fn roof_permission_uses_the_shops_original_contact_and_walks_into_daves_home() {
    let mut s = merchant(CampaignRules::default());
    for _ in 0..2 {
        let exit = s.mission.region_exit(Direction::East).unwrap();
        super::solar_array::walk_to(&mut s, exit);
        s.key('d').unwrap();
    }
    assert_eq!(s.mission.region_name(), "evac_center_8");
    assert_eq!(s.mission.region_coord(), RegionCoord::new(2, 0));
    assert_eq!(
        s.mission.world.map().at(LOCK).unwrap().terrain.id,
        "t_door_metal_c"
    );
    super::solar_array::walk_to(&mut s, STAIRS);
    s.key(']').unwrap();
    assert_eq!(s.mission.world.elevation(), 1);
    assert_eq!(
        s.mission.world.map().at(LOCK).unwrap().terrain.id,
        "t_door_metal_c"
    );
    let inside = Point { x: 26, y: 42 };
    super::solar_array::walk_to(&mut s, inside);
    let mut s = resume(&s);
    let w = &s.mission.world;
    assert_eq!(
        w.map().at(DOOR).unwrap().furniture.unwrap().id,
        "f_cardboard_door_o"
    );
    assert_eq!(w.player(), inside);
    assert!(w.sheltered(inside));
    super::solar_array::walk_to(&mut s, STAIRS);
    s.key('[').unwrap();
    let s = resume(&s);
    assert_eq!(s.mission.world.elevation(), 0);
    assert_eq!(
        s.mission.world.map().at(LOCK).unwrap().terrain.id,
        "t_door_metal_o"
    );
}

/// A pre-permission campaign keeps the single merchant sector, even
/// after the player reports back and reloads that finished mission.
#[test]
fn roof_permission_leaves_prior_campaigns_on_the_original_route() {
    let s = resume(&merchant(CampaignRules::SolarArray));
    let campaign = s.mission.campaign.as_ref().unwrap();
    assert_eq!(campaign.rules, CampaignRules::SolarArray);
    assert_eq!(campaign.field_route.len(), 1);
    assert_eq!(
        campaign.field_route[&RegionCoord::new(1, 0)].id,
        "evac_center_19"
    );
}
