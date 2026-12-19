use super::*;
use crate::overmap::RegionCoord;

const JOB: &str = "MISSION_FREE_MERCHANTS_EVAC_1";

fn entrance(w: &World<'_>, open: bool) {
    let zone = RegionCoord::new(1, 0).zone_id();
    let map = w.zone_map(&zone).unwrap();
    let section = map.section.as_ref().unwrap();
    assert_eq!(section.map, "evac_center_9");
    for x in 0..=1 {
        let at = section.translate(Point { x, y: 23 }).unwrap();
        assert_eq!(
            map.at(at).unwrap().terrain.id,
            if open {
                "t_floor"
            } else {
                "t_door_metal_locked"
            }
        );
        assert_eq!(map.standing_cost(at).is_some(), open);
    }
    let beside = section.translate(Point { x: 2, y: 23 }).unwrap();
    assert_eq!(map.at(beside).unwrap().terrain.id, "t_brick_wall");
}

/// Clear the actual BN encounter, return to the merchant and reload with
/// the bay parked. Only a successful report in a new campaign opens it.
#[test]
fn back_bay_report_opens_both_doors_once_and_keeps_legacy_saves_locked() {
    let d = data();
    for (enabled, prior_work) in [(false, false), (true, false), (true, true)] {
        let mut catalog = d.data.community_catalog().unwrap().clone();
        if enabled {
            catalog = catalog.with_back_bay(Some(JOB), &d.data).unwrap();
        }
        let (rules, owner) = catalog
            .with_mission_chains(JOB, None, &d.data, &d.maps, 42)
            .unwrap();
        let route = Building::mission_route(&d.data, &d.maps, &rules, JOB, 42).unwrap();
        let bay = &route[0];
        let mut initial = base(&rules, owner.as_deref().unwrap());
        initial.enable_mission_events(None).unwrap();
        initial.enable_mission_rewards().unwrap();
        initial.enable_settlement(Default::default()).unwrap();
        let mut w = initial.clone();
        let zone = RegionCoord::new(1, 0).zone_id();
        w.interact_npc(1, NpcAction::Accept).unwrap();
        assert!(w.interact_npc(1, report()).is_err());
        let entry = bay.gate(Direction::West).unwrap();
        w.enter_zone_at(&zone, Some(bay.fresh(0).unwrap()), entry)
            .unwrap();
        w.populate_residents(bay.sections(0), 42).unwrap();
        entrance(&w, false);
        hunt(&mut w, true);
        assert!(w.quest_ready(1));
        let first = w
            .map()
            .section
            .as_ref()
            .unwrap()
            .translate(Point { x: 0, y: 23 })
            .unwrap();
        if prior_work {
            // A previously broken door and placed furniture are separate
            // settlement edits. Only the frame is replaced by this update.
            let mut cell = w.map().at(first).unwrap();
            cell.terrain = d.data.terrain("t_mdoor_frame").unwrap();
            cell.furniture = Some(d.data.furniture("f_chair").unwrap());
            w.edit_site(first, cell);
        }
        w.enter_zone("valley", None).unwrap();
        let mut w = restore(&w, bay, &initial);
        if !prior_work {
            entrance(&w, false);
        } else {
            assert_eq!(
                w.zone_map(&zone).unwrap().at(first).unwrap().terrain.id,
                "t_mdoor_frame"
            );
        }
        let reward = w.interact_npc(1, report()).unwrap();
        assert_eq!(reward.credit, 50_000);
        assert_eq!(reward.received.len(), 25);
        assert_eq!(w.npc_quest(1).unwrap().id, "MISSION_FREE_MERCHANTS_EVAC_2");
        entrance(&w, enabled);
        let mut w = restore(&w, bay, &initial);
        let before = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
        assert!(w.interact_npc(1, report()).is_err());
        assert_eq!(before, serde_json::to_vec(&w.snapshot().unwrap()).unwrap());
        w.enter_zone_at(&zone, None, entry).unwrap();
        w.populate_residents(bay.sections(0), 42).unwrap();
        let w = restore(&w, bay, &initial);
        entrance(&w, enabled);
        if prior_work {
            assert_eq!(w.map().at(first).unwrap().furniture.unwrap().id, "f_chair");
        }
    }
}

/// Reject the wrong target sector and a range that spills into the next
/// one. Older campaigns never interpret this new report field.
#[test]
fn back_bay_rejects_an_invalid_report_before_acceptance() {
    let d = data();
    for (key, value) in [
        ("om_terrain", json!("evac_center_8")),
        ("x2", json!(24)),
        ("y2", json!(22)),
        ("square", json!("furniture")),
        ("id", json!("missing_terrain")),
    ] {
        let mut rules = d.data.community_catalog().unwrap().clone();
        let job = std::sync::Arc::make_mut(&mut rules.0)
            .missions
            .get_mut(JOB)
            .unwrap();
        let update = job.site.bay_update.as_mut().unwrap();
        if key == "om_terrain" {
            update[key] = value;
        } else {
            update["set"][0][key] = value;
        }
        assert!(rules.clone().with_back_bay(Some(JOB), &d.data).is_err());
        assert!(rules
            .with_back_bay(Some("MISSION_FREE_MERCHANTS_EVAC_2"), &d.data)
            .is_ok());
    }
}
