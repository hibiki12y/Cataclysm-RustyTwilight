use super::*;
use crate::mission::CampaignRules;

const JOBS: [(&str, &str, u32); 2] = [
    ("MISSION_BUILD_CAMP_5", "shovel", 2500),
    ("MISSION_BUILD_CAMP_6", "char_smoker", 5000),
];

fn deliver(rules: CampaignRules, id: &str, item: &str, credit: u32) -> Session<'static> {
    let (data, maps) = checkout();
    let mut session = Session::new(
        Start {
            campaign: true,
            campaign_rules: rules,
            seed: Some(42),
            quest_id: Some(id),
            shelter_item: Some(item),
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
        session.mission.world.npc(1).unwrap().template,
        "NPC_homeless_broker"
    );
    session.replay("\"a.\"c.").unwrap();
    assert_eq!(
        session
            .mission
            .community_report()
            .unwrap()
            .completed
            .as_deref(),
        Some(id)
    );
    assert_eq!(session.mission.world.npc(1).unwrap().credit, credit);
    resume(&session)
}

/// Report with the shelter's actual supply, reload and travel through the
/// east exit. The chosen delivery alone controls what the survivor finds.
#[test]
fn camp_upgrades_show_only_the_reported_work_after_travel() {
    for (id, item, credit) in JOBS {
        let mut session = deliver(CampaignRules::default(), id, item, credit);
        let routes = &session.mission.campaign.as_ref().unwrap().field_route;
        assert_eq!(routes.len(), 1);
        let region = RegionCoord::new(1, 0);
        let section = routes[&region].sections(0).unwrap()[0].clone();
        assert_eq!(section.map, "homelesscamp");
        session.replay("aeddvag").unwrap();
        let gate = session.mission.region_exit(Direction::East).unwrap();
        for _ in 0..96 {
            if session.mission.world.player() == gate {
                break;
            }
            session.key('>').unwrap();
        }
        assert_eq!(session.mission.world.player(), gate);
        session.key('d').unwrap();
        let session = resume(&session);
        let world = &session.mission.world;
        assert_eq!(world.active_zone(), region.zone_id());
        assert_eq!(
            world
                .npcs()
                .filter(|n| n.template == "NPC_homeless_broker")
                .count(),
            1
        );
        let tile = |x, y| {
            world
                .map()
                .at(section.translate(Point { x, y }).unwrap())
                .unwrap()
        };
        if item == "shovel" {
            assert_eq!(tile(3, 7).terrain.id, "t_door_c");
            assert!(tile(14, 19).furniture.is_none());
            assert_eq!(world.npc_quest(1).unwrap().id, JOBS[1].0);
        } else {
            assert_eq!(tile(3, 7).terrain.id, "t_grass");
            assert_eq!(tile(14, 19).furniture.unwrap().id, "f_kiln_empty");
            assert_eq!(tile(15, 19).furniture.unwrap().id, "f_smoking_rack");
        }
    }
}

/// Older checkpoints had the ordinary delivery and no field destination.
/// Preserve both receipts and route shape across revision migration.
#[test]
fn camp_upgrades_keep_legacy_deliveries_local() {
    for (id, item, credit) in JOBS {
        let restored = deliver(CampaignRules::BackBay, id, item, credit);
        let campaign = restored.mission.campaign.as_ref().unwrap();
        assert_eq!(campaign.rules, CampaignRules::BackBay);
        assert!(campaign.field_route.is_empty());
        assert_eq!(restored.mission.world.npc(1).unwrap().credit, credit);
    }
}
