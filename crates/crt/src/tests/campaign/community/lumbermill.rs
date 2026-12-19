use super::*;
use crate::{controls::step_key, mission::CampaignRules};

const NAILS: &str = "MISSION_LUMBERMILL_GET_6800_NAILS";
const BLANKETS: &str = "MISSION_LUMBERMILL_GET_6_BLANKETS";
const TRADE: &str = "MISSION_LUMBERMILL_SET_TRADE_ROUTE";

fn orders(rules: CampaignRules, id: &str) -> Session<'static> {
    let (data, maps) = checkout();
    Session::new(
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
    )
}

fn deliver(s: &mut Session<'static>, item: &str, stacks: u32) {
    s.replay("\"a.").unwrap();
    let w = &mut s.mission.world;
    w.place_item_by_id(w.player().neighbor(Direction::North).unwrap(), item, stacks)
        .unwrap();
    s.replay("\"c.").unwrap();
}

fn walk_to(s: &mut Session<'_>, dest: Point) {
    for _ in 0..110 {
        let w = &s.mission.world;
        if w.player() == dest {
            return;
        }
        let route = w.walking_route(dest).expect("reachable mill destination");
        s.key(step_key(route.steps[0])).unwrap();
    }
    assert_eq!(s.mission.world.player(), dest);
}

/// Supply only the hand-in materials. Report through dialogue and use
/// real movement, door and climb keys through two checkpoint round trips.
#[test]
fn lumbermill_reports_open_a_walkable_mill_and_a_reversible_roof_climb() {
    let mut s = orders(CampaignRules::default(), NAILS);
    deliver(&mut s, "nail", 68);
    assert_eq!(s.mission.world.npc_quest(1).unwrap().id, BLANKETS);
    deliver(&mut s, "blanket", 6);
    assert_eq!(s.mission.world.npc(1).unwrap().credit, 2_004_000);
    assert_eq!(s.mission.world.npc_quest(1).unwrap().id, TRADE);
    let mut s = resume(&s);
    let region = RegionCoord::new(1, 0);
    let route = &s.mission.campaign.as_ref().unwrap().field_route;
    assert_eq!(route[&region].id, "Occupied Lumbermill");
    assert_eq!(route[&RegionCoord::new(2, 0)].id, "evac_center_18");
    s.replay("aeddvag").unwrap();
    let gate = s.mission.region_exit(Direction::East).unwrap();
    for _ in 0..96 {
        if s.mission.world.player() == gate {
            break;
        }
        s.key('>').unwrap();
    }
    assert_eq!(s.mission.world.player(), gate);
    s.key('d').unwrap();
    assert_eq!(s.mission.world.active_zone(), region.zone_id());
    walk_to(&mut s, Point { x: 35, y: 25 });
    assert_eq!(
        s.mission
            .world
            .map()
            .at(Point { x: 35, y: 24 })
            .unwrap()
            .terrain
            .id,
        "t_rdoor_o"
    );
    walk_to(&mut s, Point { x: 46, y: 65 });
    s.key(']').unwrap();
    let mut s = resume(&s);
    let w = &s.mission.world;
    assert_eq!(w.elevation(), 1);
    assert_eq!(w.map().at(w.player()).unwrap().terrain.id, "t_flat_roof");
    s.key('[').unwrap();
    let s = resume(&s);
    assert_eq!(s.mission.world.elevation(), 0);
    assert_eq!(s.mission.world.player().x, 46);
}

/// Older campaigns and direct trade requests keep the old one-stop
/// journey, so the writ merchant stays at the original eastern region.
#[test]
fn lumbermill_legacy_and_direct_writ_starts_leave_the_merchant_in_place() {
    for (rules, id) in [
        (CampaignRules::CampUpgrades, NAILS),
        (CampaignRules::CampUpgrades, BLANKETS),
        (CampaignRules::default(), TRADE),
    ] {
        let s = resume(&orders(rules, id));
        let route = &s.mission.campaign.as_ref().unwrap().field_route;
        assert_eq!(route.len(), 1);
        assert_eq!(route[&RegionCoord::new(1, 0)].id, "evac_center_18");
    }
}
