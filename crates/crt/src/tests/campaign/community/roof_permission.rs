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

fn deliveries(rules: CampaignRules, by_giver: bool) -> Session<'static> {
    let (data, maps) = checkout();
    let mut s = Session::new(
        Start {
            campaign: true,
            seed: Some(42),
            campaign_rules: rules,
            quest_giver: by_giver.then_some("refugee_beggar2"),
            quest_id: (!by_giver).then_some("MISSION_BEGGAR_2_BOX_LARGE"),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    for (id, count) in [
        ("box_small", 40),
        ("duct_tape", 1),
        ("box_medium", 10),
        ("plastic_sheet", 10),
        ("box_large", 5),
    ] {
        if by_giver || id == "box_large" {
            s.replay("\"a.").unwrap();
            let w = &mut s.mission.world;
            w.place_item_by_id(w.player().neighbor(Direction::North).unwrap(), id, count)
                .unwrap();
            s.replay("\"c.").unwrap();
        }
    }
    s
}

fn check_dave_frame(s: &Session<'_>, ko: &str, en: &str) {
    for (language, expected) in [(Language::Ko, ko), (Language::En, en)] {
        for (cols, rows) in [(56, 21), (80, 24)] {
            let frame = View {
                language,
                color: false,
            }
            .frame(s, cols, rows);
            assert!(frame.contains(expected), "{frame}");
            assert!(
                frame.lines().all(|l| l.width() <= usize::from(cols)),
                "{frame}"
            );
            assert!(
                frame.contains(". 확정") || frame.contains(". confirm"),
                "{frame}"
            );
        }
    }
}

/// Exercise the real menu from the first delivery. A saved invitation
/// and a saved promise preview must not have already assigned the job.
#[test]
fn dave_permission_offer_persists_the_topic_and_confirmed_selection() {
    use crate::controls::CommunityInput;
    use crt_core::community::DaveReply;
    let mut s = deliveries(CampaignRules::default(), true);
    s.key('"').unwrap();
    check_dave_frame(&s, "상자로 뭘 할지", "Ask about the boxes");
    assert!(s.key('3').is_err());
    s.replay("1.").unwrap();
    assert_eq!(
        s.community_info()["dave"]["topic"],
        "TALK_REFUGEE_BEGGAR_2_JOBSDONE"
    );
    check_dave_frame(&s, "동행 제안", "Invite Dave along");
    let mut s = resume(&s);
    s.replay("2.").unwrap();
    assert_eq!(
        s.community_info()["dave"]["topic"],
        "TALK_REFUGEE_BEGGAR_2_JOIN"
    );
    check_dave_frame(&s, "나중에 결정", "Decide later");
    s.replay("4.\"1.3").unwrap();
    let mut s = resume(&s);
    assert_eq!(s.community.input, CommunityInput::Dave(DaveReply::Promise));
    assert_eq!(
        s.mission
            .world
            .npc(1)
            .unwrap()
            .quest
            .as_ref()
            .unwrap()
            .status,
        QuestStatus::Completed
    );
    check_dave_frame(&s, "상인에게 부탁", "Promise to ask the merchant");
    s.key('.').unwrap();
    let s = resume(&s);
    let q = s.mission.world.npc(1).unwrap().quest.as_ref().unwrap();
    assert_eq!(q.id, JOB);
    assert_eq!(q.status, QuestStatus::Active);
    assert_eq!(s.mission.campaign.as_ref().unwrap().field_route.len(), 2);
}

/// An old campaign ends at the large boxes. The direct start under the
/// new revision should expose the question without credit for skipped jobs.
#[test]
fn dave_permission_offer_keeps_legacy_deliveries_terminal() {
    for rules in [
        CampaignRules::MissionIdentities,
        CampaignRules::DavePermissionOffer,
    ] {
        let s = resume(&deliveries(rules, false));
        let w = &s.mission.world;
        let enabled = rules == CampaignRules::DavePermissionOffer;
        assert_eq!(w.npc(1).unwrap().completed.len(), 1);
        assert_eq!(w.dave_dialogue(1).is_some(), enabled);
        assert_eq!(
            s.mission.campaign.as_ref().unwrap().field_route.len(),
            if enabled { 2 } else { 0 }
        );
    }
}
