//! Keep the mission target slots separate from the rest of the scene.
use super::*;
use crate::overmap::RegionCoord;

const CAMP: &str = "MISSION_FREE_MERCHANTS_EVAC_2";
const MINES: &str = "MISSION_OLD_GUARD_REP_1";
const GUARD: &str = "MISSION_OLD_GUARD_REP_2";
const RADIO: &str = "MISSION_ROBOFAC_MERC_1_RADIO";

fn scene(id: &str, modern: bool) -> (World<'static>, Building<'static>, World<'static>) {
    let d = data();
    let mut catalog = d.data.community_catalog().unwrap().clone();
    if modern {
        catalog = catalog
            .with_mission_start_sites(Some(id), &d.data, &d.maps, 42)
            .unwrap();
    }
    let (rules, owner) = catalog
        .with_mission_chains(id, None, &d.data, &d.maps, 42)
        .unwrap();
    let site = Building::mission_route(&d.data, &d.maps, &rules, id, 42)
        .unwrap()
        .remove(0);
    let mut initial = base(&rules, owner.as_deref().unwrap());
    initial.enable_mission_events(None).unwrap();
    initial.enable_mission_rewards().unwrap();
    initial
        .enable_vehicles(d.data.vehicle_catalog().unwrap(), Default::default())
        .unwrap();
    initial.populate_vehicle_sections(None, 42).unwrap();
    assert_eq!(site.available(&initial), !modern);
    let mut w = initial.clone();
    w.interact_npc(1, NpcAction::Accept).unwrap();
    assert!(site.available(&w));
    w.enter_zone_at(
        &RegionCoord::new(1, 0).zone_id(),
        Some(site.fresh(0).unwrap()),
        site.gate(Direction::West).unwrap(),
    )
    .unwrap();
    w.populate_residents(site.sections(0), 42).unwrap();
    w.populate_vehicle_sections(site.sections(0), 42).unwrap();
    (w, site, initial)
}

/// The four vehicles have different facings, including a diagonal bike.
/// Preserve all three bedding traps and the six source blood marks.
#[test]
fn mission_start_sites_restore_a_complete_bandit_camp() {
    let (w, b, initial) = scene(CAMP, true);
    let mut w = restore(&w, &b, &initial);
    assert_eq!(w.map().blood_stains().filter(|(_, v)| *v == 1).count(), 6);
    let count = |name: &str| {
        w.map()
            .initial_traps()
            .iter()
            .filter(|t| t.id == name)
            .count()
    };
    assert_eq!(count("tr_fur_rollmat"), 1);
    assert_eq!(count("tr_rollmat"), 2);
    let vehicles = w
        .vehicles()
        .map(|v| (v.prototype.as_str(), v.origin.x, v.origin.y, v.facing))
        .collect::<Vec<_>>();
    assert_eq!(
        vehicles,
        [
            ("cube_van", 12, 12, Direction::East),
            ("quad_bike", 18, 7, Direction::North),
            ("motorcycle", 10, 3, Direction::NorthEast),
            ("motorcycle", 7, 7, Direction::South)
        ]
    );
    assert!(w
        .populate_vehicle_sections(b.sections(0), 42)
        .unwrap()
        .is_empty());
    assert_eq!(w.npcs().filter(|n| n.template == "bandit").count(), 2);
    assert_eq!(w.npcs().filter(|n| n.template == "thug").count(), 1);
    assert!(!w.quest_ready(1));
    let (old, _, _) = scene(CAMP, false);
    assert!(old.map().initial_traps().is_empty());
    assert_eq!(old.map().blood_stains().count(), 0);
    assert_eq!(old.vehicles().count(), 0);
}

/// Apply all four cabin mines in the same rotated coordinates as the
/// target, then visit the next mission's separated guard and witness.
#[test]
fn mission_start_sites_keep_buried_mines_and_the_second_guard_sector() {
    let (w, b, initial) = scene(MINES, true);
    let w = restore(&w, &b, &initial);
    let section = &b.sections(0).unwrap()[0];
    for (x, y) in [(7, 6), (5, 5), (8, 5), (0, 11)] {
        let at = section.translate(Point { x, y }).unwrap();
        assert!(w
            .map()
            .initial_traps()
            .iter()
            .any(|t| t.position == at && t.id == "tr_landmine_buried"));
    }
    let (w, b, initial) = scene(GUARD, true);
    let mut w = restore(&w, &b, &initial);
    assert_eq!(b.sections(0).unwrap().len(), 9);
    let issuers = w
        .npcs()
        .filter(|n| n.template == "old_guard_rep")
        .map(|n| n.id)
        .collect::<Vec<_>>();
    assert_eq!(issuers, [1]);
    let residents = |w: &World<'_>| {
        w.npcs()
            .filter(|n| n.template == "scavenger_hunter")
            .map(|n| n.position)
            .collect::<Vec<_>>()
    };
    let hunters = residents(&w);
    assert_eq!(hunters.len(), 1);
    assert!((9..=15).contains(&hunters[0].x) && (9..=15).contains(&hunters[0].y));
    assert_eq!(w.field_target().unwrap().1, Point { x: 60, y: 60 });
    assert!(w
        .npcs()
        .any(|n| n.template == "evac_guard3" && n.field_role.as_deref() == Some(GUARD)));
    assert!(!w.quest_ready(1));
    w.enter_zone("valley", None).unwrap();
    w.enter_zone(&Building::REGION.zone_id(), None).unwrap();
    w.populate_residents(b.sections(0), 42).unwrap();
    assert_eq!(residents(&w), hunters);
    let (_, old, _) = scene(GUARD, false);
    assert_eq!(old.sections(0).unwrap().len(), 1);
}

/// The nested tower creatures guard the radio leech without becoming
/// extra targets. Killing only the marked leech must suffice after load.
#[test]
fn mission_start_sites_keep_the_radio_nest_out_of_the_kill_requirement() {
    let (w, b, initial) = scene(RADIO, true);
    let mut w = restore(&w, &b, &initial);
    let section = &b.sections(0).unwrap()[0];
    for x in 4..=6 {
        let p = section.translate(Point { x, y: 0 }).unwrap();
        assert_eq!(w.map().at(p).unwrap().terrain.id, "t_pavement");
    }
    for (name, n) in [
        ("mon_leech_blossom", 1),
        ("mon_leech_pod_cluster", 3),
        ("mon_leech_stalk", 5),
    ] {
        assert_eq!(
            w.monsters().iter().filter(|m| m.kind.id() == name).count(),
            n,
            "{name}"
        );
    }
    assert_eq!(w.field_target().unwrap().2, 1);
    let actor = w
        .monsters()
        .iter()
        .position(|m| m.kind.id() == "mon_leech_radio")
        .unwrap();
    assert!(w.kill_monster(actor));
    assert!(w.quest_ready(1));
    assert!(w.monsters().len() >= 9);
}

/// Corrupt each source layer before mission preparation. Ignoring an
/// extra command could otherwise make the objective appear complete.
#[test]
fn mission_start_sites_reject_unhandled_layers_before_preparing_the_route() {
    let d = data();
    for id in [CAMP, MINES, GUARD, RADIO] {
        let mut catalog = d.data.community_catalog().unwrap().clone();
        let mission = std::sync::Arc::make_mut(&mut catalog.0)
            .missions
            .get_mut(id)
            .unwrap();
        let layers = match &mut mission.goal {
            Goal::Assignment(task) => &mut task.updates,
            Goal::Person { .. } => &mut mission.site.updates,
            _ => unreachable!(),
        };
        layers[0]["place_items"] = json!([{"item":"cannedfood","x":4,"y":2}]);
        assert!(
            catalog
                .with_mission_start_sites(Some(id), &d.data, &d.maps, 42)
                .is_err(),
            "{id}"
        );
    }
}
