//! What wave 1 changes about the destinations of jobs: the whole Tacoma
//! ranch, and ground that belongs to somebody after a report.
use super::*;
use crate::mission::CampaignRules;
use crt_core::{overmap::RegionCoord, Wave};

const RANCH: RegionCoord = RegionCoord::new(1, 0);

fn before() -> CampaignRules {
    CampaignRules::Wave(Wave::of_release("0.207.0").unwrap())
}

fn to_the_foreman(rules: CampaignRules) -> Session<'static> {
    let (data, maps) = checkout();
    let start = Start {
        campaign: true,
        campaign_rules: rules,
        seed: Some(42),
        quest_id: Some("MISSION_FREE_MERCHANTS_EVAC_3"),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    Session::new(start.build(data, Some(maps)).unwrap())
}

/// Campaigns up to 0.207.0 must find the cropped ranch again after a load.
/// Only a new one gets all 81 ground sections. A save cannot move between
/// the two, because its map fingerprint names one of them.
#[test]
fn only_a_new_campaign_visits_the_whole_ranch() {
    for (rules, ground) in [
        (CampaignRules::RanchWorks, 28),
        (before(), 28),
        (CampaignRules::default(), 81),
    ] {
        let mut run = to_the_foreman(rules);
        run.replay("\"a.aedd").unwrap();
        let run = resume(&run);
        let area = &run.mission.campaign.as_ref().unwrap().field_route[&RANCH];
        assert_eq!(area.id, "ranch_camp");
        assert_eq!(area.sections(0).unwrap().len(), ground);
        assert_eq!(area.sections(1).unwrap().len(), 14);
    }
}

/// Walk in from the shelter with the normal keys. The gate is on the verge
/// south of the fence. Save halfway to the foreman: both copies must reach
/// him, and every screen size must show the ranch in both languages.
#[test]
fn the_road_into_the_whole_ranch_leads_to_the_foreman() {
    let mut run = to_the_foreman(CampaignRules::default());
    run.replay("\"a.aeddvag").unwrap();
    let gate = run.mission.region_exit(Direction::East).unwrap();
    for _ in 0..96 {
        if run.mission.world.player() == gate {
            break;
        }
        run.key('>').unwrap();
    }
    run.key('d').unwrap();
    let w = &run.mission.world;
    assert_eq!((w.map().width(), w.map().height()), (216, 216));
    assert_eq!(w.player(), Point { x: 0, y: 214 });
    let foreman = w.ranch().unwrap().foreman;
    for _ in 0..12 {
        let w = &run.mission.world;
        let at = w.npc(foreman).unwrap().position;
        let route = Direction::ALL
            .into_iter()
            .filter_map(|d| at.neighbor(d))
            .filter_map(|p| w.walking_route_avoiding(p, Some(at)))
            .min_by_key(|r| r.moves)
            .unwrap();
        run.key(crate::controls::step_key(route.steps[0])).unwrap();
    }
    let mut copy = resume(&run);
    for session in [&mut run, &mut copy] {
        walk(session, Some(foreman));
        session.replay("\"i").unwrap();
        for (language, prompt) in [
            (Language::Ko, "목장 안내서 받기"),
            (Language::En, "Ask for the ranch prospectus"),
        ] {
            for (cols, rows) in [(56, 21), (80, 24)] {
                let frame = View {
                    language,
                    color: false,
                }
                .frame(session, cols, rows);
                assert!(frame.lines().count() <= rows as usize, "{frame}");
                assert!(
                    frame.contains(prompt) && frame.contains("ranch_camp"),
                    "{frame}"
                );
            }
        }
        session.key('.').unwrap();
        assert!(session.mission.world.ranch().unwrap().issued.is_some());
    }
    let (data, _) = checkout();
    assert_eq!(
        checkpoint::encode(data, &copy).unwrap(),
        checkpoint::encode(data, &run).unwrap()
    );
}

/// Hand Eddie his stones and cross into the outbuilding. In a new campaign
/// the yard is the family's, also after a load in the middle of the visit.
/// A campaign of 0.207.0 builds the same kilns on ground without an owner.
#[test]
fn the_outbuilding_belongs_to_the_family_only_in_a_new_campaign() {
    for (rules, owner) in [
        (before(), None),
        (CampaignRules::default(), Some("isherwood_family")),
    ] {
        let mut run = farm::opening(rules, true);
        run.replay("aeddva").unwrap();
        farm::east(&mut run);
        assert_eq!(run.mission.region_name(), "rural_outbuilding");
        let copy = resume(&run);
        for session in [&run, &copy] {
            let map = session.mission.world.map();
            for at in [Point { x: 0, y: 0 }, Point { x: 19, y: 19 }] {
                assert_eq!(map.faction_owner(at), owner);
            }
            assert_eq!(map.faction_owner(Point { x: 20, y: 19 }), None);
        }
    }
}

/// Drop the bandages in the yard, step off and back on. Ground of the family
/// keeps them, so the row below the map and the list of nearby items must name
/// the owner, also after a load. In a campaign of 0.207.0 the yard has no owner:
/// the same step picks them up and nobody is named.
#[test]
fn items_that_stay_on_owned_ground_name_the_owner() {
    let shown = |run: &Session, owner: Option<&str>| {
        for (language, label) in [(Language::Ko, "소유"), (Language::En, "Owner")] {
            for (cols, rows) in [(56, 21), (80, 24)] {
                let color = false;
                let frame = View { language, color }.frame(run, cols, rows);
                assert!(frame.lines().count() <= rows.into(), "{frame}");
                assert_eq!(
                    frame.contains("Isherwood family"),
                    owner.is_some(),
                    "{frame}"
                );
                assert_eq!(frame.contains(label), owner.is_some(), "{frame}");
            }
        }
    };
    for (rules, owner) in [
        (before(), None),
        (CampaignRules::default(), Some("Isherwood family")),
    ] {
        let mut run = farm::opening(rules, true);
        run.replay("aeddva").unwrap();
        farm::east(&mut run);
        let w = &run.mission.world;
        let bandages = w
            .instances()
            .find(|i| i.kind == Item::Bandage && i.position.is_none())
            .unwrap()
            .id;
        run.replay("dd").unwrap();
        shown(&run, None);
        let at = run.mission.world.player();
        run.replay(&format!(";{bandages}.da")).unwrap();
        let w = &run.mission.world;
        assert_eq!(w.player(), at);
        let left = w.instance(bandages).unwrap().position;
        assert_eq!(left, owner.map(|_| at));
        shown(&run, owner);
        let mut copy = resume(&run);
        shown(&copy, owner);
        copy.key(',').unwrap();
        if owner.is_some() {
            copy.replay(&bandages.to_string()).unwrap();
        }
        shown(&copy, owner);
    }
}
