use super::*;
use crate::{controls::step_key, mission::CampaignRules};

const PANELS: &str = "MISSION_FREE_MERCHANTS_EVAC_4";
const JARS: &str = "MISSION_FREE_MERCHANTS_EVAC_5";
const LOCK: Point = Point { x: 25, y: 38 };
const STAIRS: Point = Point { x: 24, y: 37 };

fn start(rules: CampaignRules) -> Session<'static> {
    let (data, maps) = checkout();
    Session::new(
        Start {
            campaign: true,
            campaign_rules: rules,
            seed: Some(42),
            shelter_item: Some("hammer_sledge_heavy"),
            quest_id: Some(PANELS),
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

fn supply(s: &mut Session<'_>) {
    s.replay("\"a.").unwrap();
    let w = &mut s.mission.world;
    w.place_item_by_id(
        w.player().neighbor(Direction::North).unwrap(),
        "solar_panel",
        10,
    )
    .unwrap();
    s.replay("\"c.").unwrap();
    assert_eq!(s.mission.world.npc(1).unwrap().credit, 400_000);
    assert_eq!(s.mission.world.npc_quest(1).unwrap().id, JARS);
}

pub(super) fn walk_to(s: &mut Session<'_>, dest: Point) {
    for _ in 0..120 {
        let w = &s.mission.world;
        if w.player() == dest {
            return;
        }
        let route = w
            .walking_route(dest)
            .expect("reachable refugee center floor");
        s.key(step_key(route.steps[0])).unwrap();
    }
    assert_eq!(s.mission.world.player(), dest);
}

fn smash(s: &mut Session<'_>, direction: char) {
    assert_eq!(
        s.mission.world.map().at(LOCK).unwrap().terrain.id,
        "t_door_metal_locked"
    );
    let w = &s.mission.world;
    assert_eq!(
        w.item_id(w.instance(w.weapon_instance().unwrap()).unwrap().kind),
        "hammer_sledge_heavy"
    );
    for _ in 0..64 {
        s.replay(&format!("|{direction}x.")).unwrap();
        if s.mission.world.map().at(LOCK).unwrap().terrain.id == "t_mdoor_frame" {
            return;
        }
    }
    panic!("the heavy sledge did not breach the lock");
}

/// Deliver the supplied materials and equip a shelter hammer, then
/// cross the original paired stairs, break both locks, and revisit the roof.
#[test]
fn solar_array_uses_real_stair_and_bash_controls_and_keeps_each_breach() {
    let mut s = start(CampaignRules::default());
    supply(&mut s);
    s.replay("aeddvag,12.=").unwrap();
    let exit = s.mission.region_exit(Direction::East).unwrap();
    for _ in 0..96 {
        if s.mission.world.player() == exit {
            break;
        }
        s.key('>').unwrap();
    }
    assert_eq!(s.mission.world.player(), exit);
    s.key('d').unwrap();
    assert_eq!(s.mission.region_name(), "evac_center_8");
    walk_to(&mut s, Point { x: 25, y: 39 });
    smash(&mut s, '8');
    walk_to(&mut s, STAIRS);
    s.key(']').unwrap();
    let mut s = resume(&s);
    assert_eq!(s.mission.world.player(), STAIRS);
    assert_eq!(s.mission.world.elevation(), 1);
    smash(&mut s, '3');
    walk_to(&mut s, Point { x: 21, y: 36 });
    let mut s = resume(&s);
    let w = &s.mission.world;
    assert_eq!(
        w.map().at(w.player()).unwrap().furniture.unwrap().id,
        "f_solar_unit"
    );
    assert!(w.grid().unwrap().solar_watts > 0);
    walk_to(&mut s, STAIRS);
    s.key('[').unwrap();
    let s = resume(&s);
    let w = &s.mission.world;
    assert_eq!(w.elevation(), 0);
    assert_eq!(w.player(), STAIRS);
    assert_eq!(w.map().at(LOCK).unwrap().terrain.id, "t_mdoor_frame");
}

/// A pre-array delivery can still pay the paper notes and offer jars,
/// without retroactively adding a region or changing the saved rules.
#[test]
fn solar_array_preserves_preexisting_local_deliveries() {
    let mut s = start(CampaignRules::LumbermillWorksites);
    supply(&mut s);
    let s = resume(&s);
    let c = s.mission.campaign.as_ref().unwrap();
    assert_eq!(c.rules, CampaignRules::LumbermillWorksites);
    assert!(c.field_route.is_empty());
}
