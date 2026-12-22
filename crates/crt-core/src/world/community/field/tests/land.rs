//! Ground that changes hands when a job is reported. The save has no field
//! for it, so every check runs again on a world restored from bytes.
use super::*;
use crate::{overmap::RegionCoord, Map};

const JOB: &str = "MISSION_ROBOFAC_INTERCOM_2";

fn jobs() -> CommunityCatalog {
    let d = data();
    let jobs = d.data.community_catalog().unwrap().clone();
    jobs.with_farm_worksites(Some(super::farm::EDDIE), &d.data, &d.maps, 42)
        .unwrap()
        .with_mission_land(&d.maps)
        .unwrap()
}

/// All owned squares of one section, in its own coordinates.
fn owned(map: &Map<'_>, section: &str) -> Vec<(u16, u16, String)> {
    let part = map.floor_sections.iter().chain(map.section.iter());
    let part = part.into_iter().find(|s| s.map == section).unwrap();
    let mut found = Vec::new();
    for y in 0..24 {
        for x in 0..24 {
            let at = part.translate(Point { x, y }).unwrap();
            if let Some(owner) = map.faction_owner(at) {
                found.push((x, y, owner.to_owned()));
            }
        }
    }
    found
}

fn rectangle(
    x: std::ops::Range<u16>,
    y: std::ops::Range<u16>,
    id: &str,
) -> Vec<(u16, u16, String)> {
    y.flat_map(|y| x.clone().map(move |x| (x, y, id.to_owned())))
        .collect()
}

fn fingerprint(map: &Map<'_>) -> serde_json::Value {
    serde_json::to_value(map.delta()).unwrap()
}

/// Two BN reports carry an owner, both inside a nested chunk. Read them from
/// the checkout, then damage the data: a rectangle that leaves its section
/// or a random choice between owners must stop the campaign from starting.
#[test]
fn land_comes_from_the_reports_that_name_an_owner() {
    let found: Vec<_> = jobs()
        .missions()
        .values()
        .filter(|job| !job.site.land.is_empty())
        .map(|job| (job.id.clone(), json!(job.site.land)))
        .collect();
    assert_eq!(
        found,
        [
            (
                super::farm::EDDIE.to_owned(),
                json!([{"map":"rural_outbuilding","faction":"isherwood_family",
                    "from":{"x":0,"y":0},"to":{"x":19,"y":19}}])
            ),
            (
                JOB.to_owned(),
                json!([{"map":"robofachq_surface_b0","faction":"free_merchants",
                    "from":{"x":4,"y":0},"to":{"x":18,"y":14}},
                    {"map":"robofachq_surface_entrance","faction":"robofac_auxiliaries",
                    "from":{"x":3,"y":10},"to":{"x":7,"y":14}}])
            ),
        ]
    );
    let d = data();
    for (key, value, reason) in [
        ("x", json!(10), "outside its section"),
        (
            "chunks",
            json!(["robofac_hq_surface_freemerchant_camp", "null"]),
            "random land owner",
        ),
    ] {
        let mut broken = d.data.community_catalog().unwrap().clone();
        std::sync::Arc::make_mut(&mut broken.0)
            .missions
            .get_mut(JOB)
            .unwrap()
            .site
            .factory_end
            .as_mut()
            .unwrap()["update_mapgen"][0]["place_nested"][0][key] = value;
        let error = broken.with_mission_land(&d.maps).err().unwrap();
        assert!(format!("{error:#}").contains(reason), "{error:#}");
    }
}

/// Eddie's outbuilding belongs to the family once the kilns stand, whether
/// the survivor saw it before or not. Accepting the job is not enough. Save
/// after each step and compare the map fingerprint with the restored one.
#[test]
fn the_kiln_yard_changes_hands_with_the_report() {
    use super::farm::{deliver, enter, start_with, zone, EDDIE};
    let d = data();
    let (initial, field) = start_with(EDDIE, |rules| rules.with_mission_land(&d.maps).unwrap());
    let id = zone(&field);
    let yard = rectangle(0..20, 0..20, "isherwood_family");
    for visited in [true, false] {
        let mut w = initial.clone();
        if visited {
            enter(&mut w, &field);
            assert!(owned(w.map(), "rural_outbuilding").is_empty());
            w.enter_zone("valley", None).unwrap();
        }
        deliver(&mut w, "rock", EDDIE);
        assert!(w.map().claims.is_empty());
        if visited {
            assert_eq!(owned(w.zone_map(&id).unwrap(), "rural_outbuilding"), yard);
        }
        let mut w = restore(&w, &field, &initial);
        if visited {
            assert_eq!(owned(w.zone_map(&id).unwrap(), "rural_outbuilding"), yard);
        }
        enter(&mut w, &field);
        assert_eq!(owned(w.map(), "rural_outbuilding"), yard);
        let before = fingerprint(w.map());
        let mut w = restore(&w, &field, &initial);
        assert_eq!(owned(w.map(), "rural_outbuilding"), yard);
        assert_eq!(fingerprint(w.map()), before);
        assert!(!serde_json::to_string(&w.snapshot().unwrap())
            .unwrap()
            .contains("claims"));
        w.enter_zone("valley", None).unwrap();
        assert_eq!(owned(w.zone_map(&id).unwrap(), "rural_outbuilding"), yard);
    }
}

/// An earlier campaign never asks for the owners. The same delivery builds
/// the same kilns there, but the ground stays free and the survivor still
/// picks up what lies on it. On the family's ground the item is left alone.
#[test]
fn only_a_new_campaign_leaves_things_on_the_family_ground() {
    use super::farm::{deliver, enter, start_with, EDDIE};
    let d = data();
    for new in [false, true] {
        let (initial, field) = start_with(EDDIE, |rules| {
            if new {
                rules.with_mission_land(&d.maps).unwrap()
            } else {
                rules
            }
        });
        let mut w = initial.clone();
        deliver(&mut w, "rock", EDDIE);
        enter(&mut w, &field);
        let mut w = restore(&w, &field, &initial);
        assert_eq!(owned(w.map(), "rural_outbuilding").is_empty(), !new);
        let (from, step, at) = Direction::ALL
            .into_iter()
            .flat_map(|dir| (1..19).map(move |x| (Point { x, y: 17 }, dir)))
            .find_map(|(p, dir)| {
                let to = p.neighbor(dir)?;
                let free = |q| {
                    w.map().standing_cost(q).is_some()
                        && w.items_at(q).is_empty()
                        && w.npc_at(q).is_none()
                        && w.monsters().iter().all(|m| m.position != q)
                };
                (free(p) && free(to)).then_some((p, dir, to))
            })
            .unwrap();
        w.player = from;
        w.place_item_by_id(at, "bandages", 1).unwrap();
        w.apply(Action::Step(step));
        assert_eq!(w.player(), at);
        assert_eq!(w.items_at(at).is_empty(), !new);
    }
}

/// The merchants settle at the Hub after the convoy job. Their chunk starts
/// four squares into its section, and the mercenary's rectangle is larger
/// than his chunk. Report before and after the first look at the surface.
#[test]
fn the_hub_gives_ground_to_the_merchants_and_the_mercenary() {
    use super::convoy::{accept, approach_scene, enter, resume_trip, setup_with};
    let camp = rectangle(4..19, 0..15, "free_merchants");
    let post = rectangle(3..8, 10..15, "robofac_auxiliaries");
    let hub = RegionCoord::new(2, 0).zone_id();
    for early in [true, false] {
        let (initial, route) = setup_with(&jobs(), 42, 10);
        let check = |map: &Map<'_>| {
            assert_eq!(owned(map, "robofachq_surface_b0"), camp);
            assert_eq!(owned(map, "robofachq_surface_entrance"), post);
        };
        let mut w = initial.clone();
        accept(&mut w);
        approach_scene(&mut w, &route);
        for _ in 0..3 {
            w.interact_field().unwrap();
        }
        if early {
            enter(&mut w, &route, 1);
            w = resume_trip(&w, &route, &initial);
            assert!(w.map().claims.is_empty());
        }
        w.enter_zone("valley", None).unwrap();
        w.populate_residents(None, 42).unwrap();
        w.interact_npc(1, report()).unwrap();
        w = resume_trip(&w, &route, &initial);
        if early {
            check(w.zone_map(&hub).unwrap());
        }
        enter(&mut w, &route, 1);
        check(w.map());
        let before = fingerprint(w.map());
        w = resume_trip(&w, &route, &initial);
        check(w.map());
        assert_eq!(fingerprint(w.map()), before);
    }
}
