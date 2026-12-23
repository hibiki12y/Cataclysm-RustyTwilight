use super::*;

const JOB: &str = "MISSION_FREE_MERCHANTS_EVAC_1";

fn bay(session: &Session<'_>, open: bool) {
    let world = &session.mission.world;
    let region = RegionCoord::new(1, 0);
    let area = &session.mission.campaign.as_ref().unwrap().field_route[&region];
    let section = &area.sections(0).unwrap()[0];
    assert_eq!(section.map, "evac_center_9");
    let map = world.zone_map(&region.zone_id()).unwrap();
    for x in [0, 1] {
        let at = section.translate(Point { x, y: 23 }).unwrap();
        assert_eq!(
            map.at(at).unwrap().terrain.id,
            if open {
                "t_floor"
            } else {
                "t_door_metal_locked"
            }
        );
    }
}

/// Use the merchant's opening dialogue, walk through the shelter gate
/// and fight the BN pack with ordinary movement. A checkpoint on each
/// side of the report must preserve the two different versions of the bay.
#[test]
fn back_bay_campaign_reopens_only_after_the_merchant_report() {
    let (data, maps) = checkout();
    let mut run = Session::new(
        Start {
            campaign: true,
            campaign_rules: crate::mission::CampaignRules::pinned(),
            seed: Some(42),
            quest_giver: Some("evac_merchant"),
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
    assert_eq!(run.mission.world.npc_quest(1).unwrap().id, JOB);
    run.replay("\"a.aeddvag").unwrap();
    let gate = run.mission.region_exit(Direction::East).unwrap();
    for _ in 0..96 {
        if run.mission.world.player() == gate {
            break;
        }
        if run.mission.world.grabbed() {
            run.replay("@g").unwrap();
        } else {
            run.key('>').unwrap();
        }
    }
    assert_eq!(run.mission.world.player(), gate);
    run.key('d').unwrap();
    bay(&run, false);
    for _ in 0..280 {
        let w = &run.mission.world;
        if w.quest_ready(1) {
            break;
        }
        assert!(
            !run.mission.phase.finished(),
            "died with {} targets left",
            w.monsters().len()
        );
        // A grab prevents moving, but striking the holder still works.
        // Clear the entry before chasing the rest of the pack.
        if let Some(direction) = Direction::ALL.into_iter().find(|&dir| {
            w.player()
                .neighbor(dir)
                .is_some_and(|at| w.monsters().iter().any(|m| m.position == at))
        }) {
            run.key(crate::controls::step_key(direction)).unwrap();
            continue;
        }
        if w.grabbed() {
            run.replay("@g").unwrap();
            continue;
        }
        let route = w
            .monsters()
            .iter()
            .filter_map(|m| w.walking_route(m.position))
            .min_by_key(|r| r.moves)
            .expect("reachable back bay target");
        run.key(crate::controls::step_key(route.steps[0])).unwrap();
    }
    assert!(run.mission.world.quest_ready(1));
    let mut run = resume(&run);
    bay(&run, false);
    turn_in(&mut run, JOB, 50_000);
    assert_eq!(run.mission.community_report().unwrap().received, 25);
    bay(&run, true);
    let restored = resume(&run);
    bay(&restored, true);
    assert_eq!(
        restored.mission.world.npc_quest(1).unwrap().id,
        "MISSION_FREE_MERCHANTS_EVAC_2"
    );
}
