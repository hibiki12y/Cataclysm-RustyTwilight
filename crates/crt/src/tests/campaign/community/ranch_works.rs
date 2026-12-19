use super::*;
use crate::mission::CampaignRules;
use crt_core::overmap::RegionCoord;

fn start(rules: CampaignRules) -> Session<'static> {
    let (data, maps) = checkout();
    Session::new(
        Start {
            campaign: true,
            campaign_rules: rules,
            seed: Some(42),
            quest_id: Some("MISSION_RANCH_NURSE_5"),
            shelter_item: Some("chemistry_set"),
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
    )
}

/// Report through the regular dialogue keys, reload at the shelter, then
/// cross the eastern gate and inspect the original clinic after a second load.
#[test]
fn ranch_works_reopen_the_clinic_after_the_actual_handover() {
    let mut run = start(CampaignRules::RanchWorks);
    run.replay("\"a.\"c.").unwrap();
    assert_eq!(
        run.mission.community_report().unwrap().completed.as_deref(),
        Some("MISSION_RANCH_NURSE_5")
    );
    let mut run = resume(&run);
    let region = RegionCoord::new(1, 0);
    let area = &run.mission.campaign.as_ref().unwrap().field_route[&region];
    assert_eq!(area.id, "ranch_camp");
    let clinic = area
        .sections(0)
        .unwrap()
        .iter()
        .find(|part| part.map == "ranch_camp_50")
        .unwrap();
    let at = clinic.translate(Point { x: 1, y: 4 }).unwrap();
    let counter = clinic.translate(Point { x: 17, y: 21 }).unwrap();
    run.replay("aeddvag").unwrap();
    let gate = run.mission.region_exit(Direction::East).unwrap();
    for _ in 0..96 {
        if run.mission.world.player() == gate {
            break;
        }
        run.key('>').unwrap();
    }
    assert_eq!(run.mission.world.player(), gate);
    run.key('d').unwrap();
    let run = resume(&run);
    let w = &run.mission.world;
    assert_eq!(w.active_zone(), region.zone_id());
    assert_eq!(w.map().at(at).unwrap().terrain.id, "t_wall_wood");
    assert!(w
        .items_at(counter)
        .iter()
        .any(|&(kind, n)| w.item_id(kind) == "chemistry_set" && n == 1));
    assert_eq!(w.npc_quest(1).unwrap().id, "MISSION_RANCH_NURSE_6");
}

/// The same nurse in an older campaign still offers her local delivery,
/// without reserving a new eastern region or changing the saved route.
#[test]
fn ranch_works_preserve_legacy_clinic_receipts() {
    let mut run = start(CampaignRules::CampUpgrades);
    run.replay("\"a.\"c.").unwrap();
    let run = resume(&run);
    assert!(run
        .mission
        .campaign
        .as_ref()
        .unwrap()
        .field_route
        .is_empty());
    assert_eq!(
        run.mission.world.npc_quest(1).unwrap().id,
        "MISSION_RANCH_NURSE_6"
    );
}
