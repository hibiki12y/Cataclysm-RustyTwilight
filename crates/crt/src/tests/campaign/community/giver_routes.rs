use super::*;
use crate::mission::CampaignRules;

fn opening(start: Start<'_>) -> Session<'static> {
    let (data, maps) = checkout();
    let start = Start {
        campaign: true,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..start
    };
    Session::new(start.build(data, Some(maps)).unwrap())
}

/// Both ways of starting the lab chain must survive a checkpoint between
/// handing in the centrifuge and accepting the second, map-bound assignment.
#[test]
fn science_followup_uses_the_same_lab_after_handover_and_reload() {
    let start = Start {
        shelter_item: Some("microcentrifuge"),
        ..Default::default()
    };
    let mut by_giver = opening(Start {
        quest_giver: Some("science_rep"),
        ..start
    });
    let mut by_id = opening(Start {
        quest_id: Some("MISSION_SCIENCE_REP_1"),
        ..start
    });
    by_giver.replay("\"a.\"c.").unwrap();
    let mut by_giver = resume(&by_giver);
    by_giver.replay("\"a.").unwrap();
    by_id.replay("\"a.\"c.\"a.").unwrap();
    let restored = resume(&by_giver);
    assert_eq!(
        crate::report(&restored.mission),
        crate::report(&by_id.mission)
    );
    let quest = restored
        .mission
        .world
        .npc(1)
        .unwrap()
        .quest
        .as_ref()
        .unwrap();
    assert_eq!(quest.id, "MISSION_SCIENCE_REP_2");
    assert_eq!(quest.status, QuestStatus::Active);
    let campaign = restored.mission.campaign.as_ref().unwrap();
    assert_eq!(campaign.field_route.len(), 5);
    assert_eq!(campaign.field_route[&RegionCoord::new(2, 0)].id, "lab");
}

/// Keep the actual target floor when the lab cleanup is chosen by resident.
/// An active offer alone cannot prove that its underground target exists.
#[test]
fn cleanup_offer_reserves_the_security_floor() {
    let mut run = opening(Start {
        quest_giver: Some("NPC_scientistquestgiver_docmission"),
        ..Default::default()
    });
    run.replay("\"a.\"m").unwrap();
    let restored = resume(&run);
    let campaign = restored.mission.campaign.as_ref().unwrap();
    assert_eq!(campaign.quest_id.as_deref(), Some("MISSION_TCL_CLEANUP_1"));
    let building = &campaign.field_route[&RegionCoord::new(1, 0)];
    assert_eq!(building.id, "lab_mutagen_6_level");
    assert!(building
        .sections(-5)
        .unwrap()
        .iter()
        .any(|s| s.map == "lab_security_z-5"));
}

/// Two residents teach the same recipe. A reload carries both the resolved
/// job and the requested resident, even when the default issuer is different.
#[test]
fn a_shared_opening_preserves_the_chosen_resident() {
    let id = "MISSION_LEARN_ABOUT_CATTAIL_JELLY";
    for giver in ["NPC_evac_shelter_survivor", "NPC_homeless_survivor"] {
        let mut run = opening(Start {
            quest_giver: Some(giver),
            ..Default::default()
        });
        run.replay("\"a.").unwrap();
        let restored = resume(&run);
        let campaign = restored.mission.campaign.as_ref().unwrap();
        assert_eq!(campaign.quest_id.as_deref(), Some(id));
        assert_eq!(campaign.quest_giver.as_deref(), Some(giver));
        let world = &restored.mission.world;
        assert_eq!(
            world
                .instances()
                .filter(|i| world.item_id(i.kind) == "cattail_stalk" && i.position.is_some())
                .count(),
            20,
            "{giver}"
        );
        let npc = world.npc(1).unwrap();
        assert_eq!(npc.template, giver);
        let quest = npc.quest.as_ref().unwrap();
        assert_eq!(quest.id, id);
        assert_eq!(quest.status, QuestStatus::Active);
    }
}

/// Earlier campaigns already fingerprinted the local mission table. Loading
/// that offer must keep its original definition and avoid adding new maps.
#[test]
fn previous_rules_do_not_rebuild_the_lab_route() {
    for campaign_rules in [CampaignRules::MissionChains, CampaignRules::NativeRecords] {
        let mut run = opening(Start {
            campaign_rules,
            quest_giver: Some("science_rep"),
            shelter_item: Some("microcentrifuge"),
            ..Default::default()
        });
        run.replay("\"a.\"c.").unwrap();
        let restored = resume(&run);
        let campaign = restored.mission.campaign.as_ref().unwrap();
        assert_eq!(campaign.rules, campaign_rules);
        assert_eq!(campaign.quest_id, None);
        assert!(campaign.field_route.is_empty());
        let world = &restored.mission.world;
        let quest = world.npc(1).unwrap().quest.as_ref().unwrap();
        assert_eq!(quest.id, "MISSION_SCIENCE_REP_2");
        assert_eq!(quest.status, QuestStatus::Offered);
        assert_eq!(
            world.mission_definition(&quest.id).unwrap().goal,
            crt_core::community::Goal::Unsupported
        );
    }
}

/// A separate building takes the eastern slot. A local giver must still
/// appear back at the shelter without overwriting the chosen starting map.
#[test]
fn explicit_building_keeps_its_own_site() {
    let run = opening(Start {
        site: Some("campsite"),
        quest_giver: Some("NPC_homeless_survivor"),
        ..Default::default()
    });
    let restored = resume(&run);
    let campaign = restored.mission.campaign.as_ref().unwrap();
    assert_eq!(campaign.building.as_ref().unwrap().id, "campsite");
    assert_eq!(campaign.quest_id, None);
    assert!(campaign.field_route.is_empty());
    assert_eq!(
        restored.mission.world.npc(1).unwrap().template,
        "NPC_homeless_survivor"
    );
}

/// Keep both hunting grounds after reloading the opening assignment.
/// Only campaigns with refurbishment plans add the camp beyond the ants.
#[test]
fn broker_reserves_both_packs_after_reload() {
    for campaign_rules in [CampaignRules::BackBay, CampaignRules::default()] {
        let mut run = opening(Start {
            campaign_rules,
            quest_giver: Some("NPC_homeless_broker"),
            ..Default::default()
        });
        run.replay("\"a.").unwrap();
        let restored = resume(&run);
        let campaign = restored.mission.campaign.as_ref().unwrap();
        assert_eq!(campaign.quest_id.as_deref(), Some("MISSION_KILL_SLIMES"));
        if campaign_rules >= CampaignRules::CampUpgrades {
            assert_eq!(campaign.field_route.len(), 3);
            assert_eq!(
                campaign.field_route[&RegionCoord::new(3, 0)].id,
                "homelesscamp"
            );
        } else {
            assert_eq!(campaign.field_route.len(), 2);
        }
        for (x, species, count) in [(1, "mon_blob", 6), (2, "mon_ant", 2)] {
            let field = campaign.field_route[&RegionCoord::new(x, 0)]
                .fresh(0)
                .unwrap();
            assert_eq!(
                field
                    .monsters()
                    .iter()
                    .filter(|m| m.kind.id() == species)
                    .count(),
                count,
                "{species}"
            );
        }
    }
}

/// Reload the field after regular travel. Only the marked graboid has
/// a name, and games created before the new placement rules stay unnamed.
#[test]
fn mission_identities_report_one_named_graboid_after_travel() {
    for campaign_rules in [
        CampaignRules::MissionStartSites,
        CampaignRules::MissionIdentities,
    ] {
        let mut game = opening(Start {
            campaign_rules,
            quest_id: Some("MISSION_OLD_GUARD_REP_3"),
            ..Default::default()
        });
        game.replay("\"a.aeddvag>>>>>>>>d").unwrap();
        let restored = resume(&game);
        let report = crate::report(&restored.mission);
        let graboids = report["monsters"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["id"] == "mon_graboid")
            .collect::<Vec<_>>();
        assert_eq!(graboids.len(), 2);
        let names = graboids
            .iter()
            .filter_map(|m| m["name"].as_str())
            .collect::<Vec<_>>();
        if campaign_rules == CampaignRules::MissionIdentities {
            assert_eq!(names, ["Little Guy"]);
        } else {
            assert!(names.is_empty());
        }
        for language in [Language::Ko, Language::En] {
            for (cols, rows) in [(56, 21), (80, 24)] {
                let frame = View {
                    language,
                    color: false,
                }
                .frame(&restored, cols, rows);
                assert_eq!(
                    frame.contains("Little Guy"),
                    campaign_rules == CampaignRules::MissionIdentities,
                    "{frame}"
                );
                assert!(
                    frame.lines().all(|line| line.width() <= usize::from(cols)),
                    "{frame}"
                );
            }
        }
        assert!(!restored.mission.world.quest_ready(1));
    }
}
