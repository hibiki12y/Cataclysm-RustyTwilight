use super::*;
use crate::{
    overmap::{LevelCoord, Vertical},
    Calendar, Survivor,
};

const PANELS: &str = "MISSION_FREE_MERCHANTS_EVAC_4";
const JARS: &str = "MISSION_FREE_MERCHANTS_EVAC_5";
const LOCK: Point = Point { x: 25, y: 38 };
const STAIRS: Point = Point { x: 24, y: 37 };
const FIRST: Point = Point { x: 21, y: 36 };
const ARRAY: [(u16, u16); 10] = [
    (35, 12),
    (36, 12),
    (21, 36),
    (21, 37),
    (21, 38),
    (49, 36),
    (49, 37),
    (49, 38),
    (35, 51),
    (36, 51),
];

fn noon() -> Calendar {
    Calendar::new(15, 12, 30).unwrap()
}

fn setup() -> (World<'static>, Building<'static>) {
    let d = data();
    let (rules, owner) = d
        .data
        .community_catalog()
        .unwrap()
        .clone()
        .with_solar_array(Some(PANELS), &d.data)
        .unwrap()
        .with_mission_chains(PANELS, None, &d.data, &d.maps, 42)
        .unwrap();
    assert_eq!(owner.as_deref(), Some("evac_merchant"));
    let [center]: [_; 1] = Building::mission_route(&d.data, &d.maps, &rules, PANELS, 42)
        .unwrap()
        .try_into()
        .ok()
        .unwrap();
    assert_eq!(center.id, "evac_center_8");
    assert_eq!(center.sections(0).unwrap().len(), 6);
    assert_eq!(center.sections(1).unwrap().len(), 9);
    let mut w = base(&rules, "evac_merchant");
    w.enable_mission_events(None).unwrap();
    w.enable_mission_rewards().unwrap();
    w.set_survivor(Survivor {
        strength: 20,
        ..Survivor::new(&d.data)
    })
    .unwrap();
    w.enable_settlement(noon()).unwrap();
    let hammer = w
        .give_starting_item(d.data.item_kind("hammer_sledge_heavy").unwrap())
        .unwrap();
    w.wield_starting_item(hammer).unwrap();
    (w, center)
}

fn bytes(w: &World<'_>) -> Vec<u8> {
    serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
}

fn resume(w: &World<'_>, initial: &World<'static>, b: &Building<'static>) -> World<'static> {
    let state = bytes(w);
    let mut copy = initial.clone();
    copy.restore_snapshot(
        &serde_json::from_slice::<WorldSnapshot>(&state).unwrap(),
        |zone| b.fresh(LevelCoord::from_zone_id(zone).unwrap().z),
    )
    .unwrap();
    assert_eq!(bytes(&copy), state);
    copy.validate_layered_zones().unwrap();
    copy
}

fn enter(w: &mut World<'static>, b: &Building<'static>) {
    let zone = Building::REGION.zone_id();
    let new = w.zone_map(&zone).is_none().then(|| b.fresh(0).unwrap());
    w.enter_zone_at(&zone, new, b.gate(Direction::West).unwrap())
        .unwrap();
    w.populate_residents(b.sections(0), 42).unwrap();
    assert_eq!(
        w.npcs().filter(|n| n.template == "evac_merchant").count(),
        1
    );
}

fn break_lock(w: &mut World<'_>) {
    assert_eq!(w.map().at(LOCK).unwrap().terrain.id, "t_door_metal_locked");
    for _ in 0..256 {
        if w.bash_at(LOCK).unwrap() {
            break;
        }
    }
    assert_eq!(w.map().at(LOCK).unwrap().terrain.id, "t_mdoor_frame");
}

fn reach_roof(w: &mut World<'static>, b: &Building<'static>) {
    enter(w, b);
    assert!(w.walking_route(STAIRS).is_none());
    let approach = Point { x: 25, y: 39 };
    assert!(w.walking_route(approach).is_some());
    w.player = approach;
    break_lock(w);
    assert!(w.walking_route(STAIRS).is_some());
    w.player = STAIRS;
    b.travel(w, Vertical::Up).unwrap();
    w.populate_residents(b.sections(1), 42).unwrap();
    assert_eq!(w.player(), STAIRS);
    assert!(w.walking_route(FIRST).is_none());
    break_lock(w);
    assert!(w.walking_route(FIRST).is_some());
}

fn check(w: &World<'_>, installed: bool) {
    let map = w.zone_map("level/1/0/1").unwrap();
    for (x, y) in ARRAY {
        let c = map.at(Point { x, y }).unwrap();
        assert_eq!(c.terrain.id, "t_flat_roof");
        assert_eq!(
            c.furniture.map(|f| f.id.as_str()),
            installed.then_some("f_solar_unit")
        );
    }
    assert!(map.at(Point { x: 21, y: 39 }).unwrap().furniture.is_none());
    assert_eq!(map.at(LOCK).unwrap().terrain.id, "t_mdoor_frame");
    if w.elevation() == 1 {
        let watts = (80.0 * noon().at(w.elapsed_moves()).solar_light / 100.0) as u64;
        assert!(watts > 0);
        assert_eq!(
            w.grid().unwrap().solar_watts,
            if installed { 10 * watts } else { 0 }
        );
    }
}

fn hand_in(w: &mut World<'_>) {
    w.interact_npc(1, NpcAction::Accept).unwrap();
    let at = Point { x: 1, y: 1 };
    w.place_item_by_id(at, "solar_panel", 9).unwrap();
    let before = bytes(w);
    assert!(w.interact_npc(1, report()).is_err());
    assert_eq!(bytes(w), before);
    let last = w.place_single_by_id(at, "solar_panel").unwrap();
    let paid = w.interact_npc(1, report()).unwrap();
    assert!(w.instance(last).is_none());
    assert_eq!(paid.credit, 400_000);
    assert_eq!(paid.received.len(), 100);
    assert_eq!(w.npc_quest(1).unwrap().id, JARS);
    let after = bytes(w);
    assert!(w.interact_npc(1, report()).is_err());
    assert_eq!(bytes(w), after);
}

/// Visit or deliver first, smash both real locks and verify the restored
/// rooftop has all ten panels and the corresponding live power output.
#[test]
fn solar_array_reaches_the_same_powered_roof_before_and_after_exploration() {
    for visited in [true, false] {
        let (initial, center) = setup();
        let mut w = initial.clone();
        if visited {
            reach_roof(&mut w, &center);
            check(&w, false);
            w = resume(&w, &initial, &center);
            center.travel(&mut w, Vertical::Down).unwrap();
            w.enter_zone("valley", None).unwrap();
        }
        hand_in(&mut w);
        if visited {
            check(&w, true);
        } else {
            assert_eq!(w.visited_zones().count(), 1);
        }
        let mut w = resume(&w, &initial, &center);
        if visited {
            enter(&mut w, &center);
            assert_eq!(w.map().at(LOCK).unwrap().terrain.id, "t_mdoor_frame");
            w.player = STAIRS;
            center.travel(&mut w, Vertical::Up).unwrap();
        } else {
            reach_roof(&mut w, &center);
        }
        check(&w, true);
        check(&resume(&w, &initial, &center), true);
    }
}

/// Keep the garage in its existing region for every earlier merchant
/// mission and retain a single copy of the back bay in the hunt.
#[test]
fn solar_array_shares_the_prospectus_garage_on_every_merchant_route() {
    let d = data();
    for first in 1..=4 {
        let id = format!("MISSION_FREE_MERCHANTS_EVAC_{first}");
        let (rules, _) = d
            .data
            .community_catalog()
            .unwrap()
            .clone()
            .with_back_bay(Some(&id), &d.data)
            .unwrap()
            .with_solar_array(Some(&id), &d.data)
            .unwrap()
            .with_mission_chains(&id, None, &d.data, &d.maps, 42)
            .unwrap();
        let route = Building::mission_route(&d.data, &d.maps, &rules, &id, 42).unwrap();
        assert_eq!(route.len(), 5 - first);
        let area = route.last().unwrap();
        assert_eq!(area.id, "evac_center_8");
        assert!(area
            .sections(0)
            .unwrap()
            .iter()
            .all(|s| s.map != "evac_center_9"));
        assert_eq!(area.sections(1).unwrap().len(), 9);
    }
}

/// A moved endpoint must fail during route setup and cannot install a
/// partial array. The unrelated fifth delivery does not need the update.
#[test]
fn solar_array_rejects_wrong_roof_lines_before_acceptance() {
    let d = data();
    let mut rules = d.data.community_catalog().unwrap().clone();
    let job = std::sync::Arc::make_mut(&mut rules.0)
        .missions
        .get_mut(PANELS)
        .unwrap();
    job.site.solar_update.as_mut().unwrap()[1]["set"][0]["y2"] = json!(15);
    assert!(rules
        .clone()
        .with_solar_array(Some(PANELS), &d.data)
        .is_err());
    assert!(rules.with_solar_array(Some(JARS), &d.data).is_ok());
}
