//! The intercom opens its own headquarters after the tower report.
use super::*;
use crate::overmap::RegionCoord;

const JOB: &str = "MISSION_ROBOFAC_INTERCOM_3";
type Area = Building<'static>;

fn visit(world: &mut World<'static>, hub: &Area) {
    let zone = RegionCoord::new(2, 0).zone_id();
    let next = world
        .zone_map(&zone)
        .is_none()
        .then(|| hub.fresh(0).unwrap());
    world
        .enter_zone_at(&zone, next, hub.gate(Direction::West).unwrap())
        .unwrap();
    world.populate_residents(hub.sections(0), hub.seed).unwrap();
}

fn controls(world: &World<'_>, active: bool) {
    let map = world.zone_map(&RegionCoord::new(2, 0).zone_id()).unwrap();
    let sector = map
        .floor_sections
        .iter()
        .find(|s| s.map == "robofachq_surface_entrance")
        .unwrap();
    let door = if active {
        "t_door_metal_c"
    } else {
        "t_door_metal_locked"
    };
    let control = if active {
        "t_elevator_control"
    } else {
        "t_elevator_control_off"
    };
    for (x, y, terrain) in [
        (16, 15, door),
        (17, 15, door),
        (14, 19, control),
        (14, 22, control),
    ] {
        let p = sector.translate(Point { x, y }).unwrap();
        assert_eq!(map.at(p).unwrap().terrain.id, terrain, "{x} {y}");
    }
}

fn reopen(world: &World<'_>, hub: &Area, initial: &World<'static>) -> World<'static> {
    let mut copy = initial.clone();
    let bytes = serde_json::to_vec(&world.snapshot().unwrap()).unwrap();
    copy.restore_snapshot(&serde_json::from_slice(&bytes).unwrap(), |zone| {
        assert_eq!(zone, RegionCoord::new(2, 0).zone_id());
        hub.fresh(0)
    })
    .unwrap();
    assert_eq!(
        bytes,
        serde_json::to_vec(&copy.snapshot().unwrap()).unwrap()
    );
    copy
}

/// The tower hand-in changes all four entrance cells, with or without a
/// prior visit. Starting at the third job must not grant the convoy camp.
#[test]
fn photonics_report_unlocks_the_parked_entrance_without_convoy_rewards() {
    let d = data();
    let (rules, owner) = d
        .data
        .community_catalog()
        .unwrap()
        .with_photonics(JOB, None, &d.data, &d.maps, 42)
        .unwrap();
    let route = Building::mission_route(&d.data, &d.maps, &rules, JOB, 42).unwrap();
    let hub = &route[1];
    assert_eq!(hub.id, "hub_01");
    let mut initial = base(&rules, owner.as_deref().unwrap());
    initial.enable_mission_events(None).unwrap();
    initial.enable_mission_rewards().unwrap();
    for visited in [true, false] {
        let mut w = initial.clone();
        w.interact_npc(1, NpcAction::Accept).unwrap();
        if visited {
            visit(&mut w, hub);
            controls(&w, false);
            w = reopen(&w, hub, &initial);
            w.enter_zone("valley", None).unwrap();
            w.populate_residents(None, 42).unwrap();
        }
        // The full tower walk and pickup are covered in encounters.rs.
        let target = w
            .place_single_by_id(Point { x: 1, y: 1 }, "template_photonics")
            .unwrap();
        assert!(matches!(
            w.apply(Action::Pickup(target)),
            Outcome::PickedUp(_)
        ));
        let report = w.interact_npc(1, report()).unwrap();
        assert_eq!(report.received.len(), 4);
        if visited {
            controls(&w, true);
        }
        w = reopen(&w, hub, &initial);
        visit(&mut w, hub);
        controls(&w, true);
        let w = reopen(&w, hub, &initial);
        controls(&w, true);
        assert!(w.factory_camp().is_none());
        assert!(w.convoy_status().is_none());
    }
}

/// Verify that each earlier assignment reserves the tower exactly once.
/// All sites following the current job stay inaccessible until accepted.
#[test]
fn photonics_routes_keep_a_single_hub_and_gate_the_next_assignment() {
    let d = data();
    for (id, expected) in [
        (
            "MISSION_ROBOFAC_INTERCOM_1",
            &["field", "road_ew", "hub_01", "office_tower_collapsed"][..],
        ),
        (
            "MISSION_ROBOFAC_INTERCOM_2",
            &["road_ew", "hub_01", "office_tower_collapsed"][..],
        ),
        (JOB, &["office_tower_collapsed", "hub_01"][..]),
    ] {
        let (rules, owner) = d
            .data
            .community_catalog()
            .unwrap()
            .with_photonics(id, None, &d.data, &d.maps, 42)
            .unwrap();
        let route = Building::mission_route(&d.data, &d.maps, &rules, id, 42).unwrap();
        assert_eq!(
            route.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(),
            expected
        );
        let mut w = base(&rules, owner.as_deref().unwrap());
        w.enable_mission_events(None).unwrap();
        w.enable_mission_rewards().unwrap();
        assert!(!route[0].available(&w));
        w.interact_npc(1, NpcAction::Accept).unwrap();
        assert!(route[0].available(&w));
        for future in route.iter().skip(1).filter(|s| s.id != "hub_01") {
            assert!(!future.available(&w));
        }
    }
}

/// Start each intercom stage independently. Later destinations are reserved
/// once, while prior jobs cannot issue supplies, currency or a merchant camp.
#[test]
fn anomaly_chain_starts_at_each_requested_stage() {
    let d = data();
    let book = d.data.community_catalog().unwrap();
    let last = "MISSION_ROBOFAC_INTERCOM_4";
    assert!(book
        .with_photonics(last, None, &d.data, &d.maps, 42)
        .is_err());
    for (id, count, gifts) in [
        ("MISSION_ROBOFAC_INTERCOM_1", 5, 0),
        ("MISSION_ROBOFAC_INTERCOM_2", 4, 2),
        (JOB, 3, 0),
        (last, 1, 0),
    ] {
        let (rules, owner) = book.with_anomaly(id, None, &d.data, &d.maps, 42).unwrap();
        let route = Building::mission_route(&d.data, &d.maps, &rules, id, 42).unwrap();
        assert_eq!(route.len(), count);
        let physics = route.last().unwrap();
        assert_eq!(physics.id, "physics_microlab");
        assert!(physics.sections(-10).is_some());
        let mut w = base(&rules, owner.as_deref().unwrap());
        w.enable_mission_events(None).unwrap();
        w.enable_mission_rewards().unwrap();
        assert!(!physics.available(&w));
        let report = w.interact_npc(1, NpcAction::Accept).unwrap();
        assert_eq!(report.received.len(), gifts);
        assert_eq!(physics.available(&w), id == last);
        assert!(w.factory_camp().is_none());
        assert!(!w.instances().any(|it| w.item_id(it.kind) == "RobofacCoin"));
    }
}
