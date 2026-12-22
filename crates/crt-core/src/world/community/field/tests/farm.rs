use super::*;
use crate::overmap::RegionCoord;

const CARLOS: &str = "MISSION_ISHERWOOD_CARLOS_1";
pub(super) const EDDIE: &str = "MISSION_ISHERWOOD_EDDIE_1";
const FARM: &str = "horse_farm_isherwood_4";
const KILNS: &str = "rural_outbuilding";
const ANVIL: Point = Point { x: 6, y: 12 };
const KILN: Point = Point { x: 8, y: 13 };

fn start(id: &str) -> (World<'static>, Building<'static>) {
    start_with(id, |rules| rules)
}

pub(super) fn start_with(
    id: &str,
    later: impl FnOnce(CommunityCatalog) -> CommunityCatalog,
) -> (World<'static>, Building<'static>) {
    let d = data();
    let rules = d
        .data
        .community_catalog()
        .unwrap()
        .clone()
        .with_farm_worksites(Some(id), &d.data, &d.maps, 42)
        .unwrap();
    let (rules, owner) = later(rules)
        .with_mission_chains(id, None, &d.data, &d.maps, 42)
        .unwrap();
    let mut route = Building::mission_route(&d.data, &d.maps, &rules, id, 42).unwrap();
    let field = route.pop().unwrap();
    if id == CARLOS {
        assert_eq!(field.id, FARM);
        assert_eq!(route.len(), 1);
        assert_eq!(route[0].id, "cabin_isherwood");
    } else {
        assert_eq!(field.id, KILNS);
        assert!(route.is_empty());
    }
    let mut initial = base(&rules, owner.as_deref().unwrap());
    initial.enable_mission_events(None).unwrap();
    initial.enable_mission_rewards().unwrap();
    initial.enable_settlement(Default::default()).unwrap();
    (initial, field)
}

pub(super) fn zone(field: &Building<'_>) -> String {
    RegionCoord::new(if field.id == FARM { 2 } else { 1 }, 0).zone_id()
}

pub(super) fn enter(w: &mut World<'static>, field: &Building<'static>) {
    let zone = zone(field);
    let fresh = w.zone_map(&zone).is_none().then(|| field.fresh(0).unwrap());
    w.enter_zone_at(&zone, fresh, field.gate(Direction::West).unwrap())
        .unwrap();
    w.populate_residents(field.sections(0), 42).unwrap();
}

fn tile<'a>(w: &World<'a>, field: &Building<'_>, at: Point) -> (&'a str, Option<&'a str>) {
    let at = field.sections(0).unwrap()[0].translate(at).unwrap();
    let cell = w.zone_map(&zone(field)).unwrap().at(at).unwrap();
    (
        cell.terrain.id.as_str(),
        cell.furniture.map(|f| f.id.as_str()),
    )
}

fn refused(w: &mut World<'_>) {
    let before = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    assert!(w.interact_npc(1, report()).is_err());
    assert_eq!(before, serde_json::to_vec(&w.snapshot().unwrap()).unwrap());
}

pub(super) fn deliver(w: &mut World<'_>, item: &str, job: &str) {
    let at = Point { x: 1, y: 1 };
    w.interact_npc(1, NpcAction::Accept).unwrap();
    if job == EDDIE {
        w.place_item_by_id(at, "rock", 119).unwrap();
    }
    refused(w);
    let last = w.place_single_by_id(at, item).unwrap();
    let result = w.interact_npc(1, report()).unwrap();
    assert_eq!(result.completed.as_deref(), Some(job));
    assert_eq!(result.credit, 50_000);
    assert!(w.instance(last).is_none());
    refused(w);
}

/// Visit the smithy before the delivery, then replace its floor and chair.
/// Carlos must install one anvil without resetting the survivor's floor.
#[test]
fn farm_anvil_replaces_only_the_parked_furniture_and_preserves_later_edits() {
    let (initial, farm) = start(CARLOS);
    let mut w = initial.clone();
    enter(&mut w, &farm);
    assert_eq!(tile(&w, &farm, ANVIL), ("t_dirtfloor", None));
    assert_eq!(
        w.npcs()
            .filter(|n| n.template == "isherwood_carlos")
            .count(),
        1
    );
    let at = farm.sections(0).unwrap()[0].translate(ANVIL).unwrap();
    let mut cell = w.map().at(at).unwrap();
    cell.terrain = data().data.terrain("t_floor").unwrap();
    cell.furniture = Some(data().data.furniture("f_chair").unwrap());
    w.edit_site(at, cell);
    w.enter_zone("valley", None).unwrap();
    let mut w = restore(&w, &farm, &initial);
    deliver(&mut w, "anvil_bronze", CARLOS);
    assert_eq!(tile(&w, &farm, ANVIL), ("t_floor", Some("f_anvil")));
    let mut w = restore(&w, &farm, &initial);
    enter(&mut w, &farm);
    assert_eq!(tile(&w, &farm, ANVIL), ("t_floor", Some("f_anvil")));
    cell.furniture = None;
    w.edit_site(at, cell);
    w.enter_zone("valley", None).unwrap();
    let mut w = restore(&w, &farm, &initial);
    enter(&mut w, &farm);
    assert_eq!(tile(&w, &farm, ANVIL), ("t_floor", None));
}

/// A delivery before entry must leave the farm unexplored. A later visit
/// or a parked-map report must produce the same fixtures and one Luke.
#[test]
fn farm_kilns_apply_direct_and_nested_layers_before_or_after_the_first_visit() {
    let (initial, field) = start(EDDIE);
    for visited in [true, false] {
        let mut w = initial.clone();
        if visited {
            enter(&mut w, &field);
            assert_eq!(tile(&w, &field, KILN), ("t_grass", None));
            w.enter_zone("valley", None).unwrap();
        }
        deliver(&mut w, "rock", EDDIE);
        assert_eq!(w.zone_map(&zone(&field)).is_some(), visited);
        let mut w = restore(&w, &field, &initial);
        enter(&mut w, &field);
        let w = restore(&w, &field, &initial);
        assert_eq!(w.npc_quest(1).unwrap().id, "MISSION_ISHERWOOD_EDDIE_2");
        assert_eq!(
            w.npcs().filter(|n| n.template == "isherwood_luke").count(),
            1
        );
        for (x, y, terrain, furniture) in [
            (8, 13, "t_grass", "f_kiln_empty"),
            (9, 6, "t_dirtfloor", "f_forge_rock"),
            (7, 6, "t_dirtfloor", "f_clay_kiln"),
            (8, 8, "t_dirtfloor", "f_workbench"),
            (7, 7, "t_dirtfloor", "f_stool"),
            (13, 6, "t_dirtfloor", "f_rack"),
            (13, 10, "t_dirt", "f_bench"),
            (16, 11, "t_dirt", "f_55gal_firebarrel"),
        ] {
            assert_eq!(tile(&w, &field, Point { x, y }), (terrain, Some(furniture)));
        }
    }
}

/// The reported kilns are built on the first visit, after the survivor has
/// already looked at the yard. A kiln blocks the view, so compare every
/// square in sight with the same yard after a reload, which works out its
/// light and lines of sight afresh.
#[test]
fn farm_kilns_block_the_view_before_and_after_a_reload() {
    let (mut initial, field) = start(EDDIE);
    initial.enable_wave(crate::Wave::CURRENT).unwrap();
    initial.enable_senses(Default::default()).unwrap();
    let mut w = initial.clone();
    deliver(&mut w, "rock", EDDIE);
    enter(&mut w, &field);
    // This also compares the remembered map in both saves.
    let copy = restore(&w, &field, &initial);
    let map = w.map();
    let squares = (0..map.height()).flat_map(|y| (0..map.width()).map(move |x| Point { x, y }));
    for at in squares {
        assert_eq!(w.can_see(at), copy.can_see(at), "{at:?}");
    }
    let kiln = field.sections(0).unwrap()[0].translate(KILN).unwrap();
    assert!(
        w.can_see(kiln)
            && !w.can_see(Point {
                x: kiln.x + 3,
                ..kiln
            })
    );
}

/// Validate only the selected assignment. An invalid farm coordinate must
/// not contaminate a direct start at the follow-up or another family's job.
#[test]
fn farm_updates_reject_bad_positions_and_skip_unearned_work() {
    let d = data();
    let mut source = d.data.community_catalog().unwrap().clone();
    let job = std::sync::Arc::make_mut(&mut source.0)
        .missions
        .get_mut(CARLOS)
        .unwrap();
    job.site.farm_update.as_mut().unwrap()[0]["set"][0]["x"] = json!(24);
    assert!(source
        .clone()
        .with_farm_worksites(Some(CARLOS), &d.data, &d.maps, 42)
        .is_err());
    for id in ["MISSION_ISHERWOOD_CARLOS_2", "MISSION_ISHERWOOD_EDDIE_2"] {
        let rules = source
            .clone()
            .with_farm_worksites(Some(id), &d.data, &d.maps, 42)
            .unwrap();
        assert!(rules
            .missions()
            .values()
            .all(|job| job.site.worksites.is_empty()));
    }
}

/// A person standing on the anvil spot must not be entombed by a report.
/// Confirm that the rejected hand-in returns both payment and material.
#[test]
fn farm_occupied_smithy_rolls_back_the_entire_report() {
    let (initial, field) = start(CARLOS);
    let mut w = initial.clone();
    enter(&mut w, &field);
    let at = field.sections(0).unwrap()[0].translate(ANVIL).unwrap();
    w.spawn_npc("isherwood_luke", at).unwrap();
    w.enter_zone("valley", None).unwrap();
    w.interact_npc(1, NpcAction::Accept).unwrap();
    let anvil = w.place_single_by_id(Point { x: 1, y: 1 }, "anvil").unwrap();
    let before = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    let error = w.interact_npc(1, report()).unwrap_err();
    assert_eq!(error.to_string(), "occupied mission work site");
    assert_eq!(before, serde_json::to_vec(&w.snapshot().unwrap()).unwrap());
    assert!(w.instance(anvil).is_some());
    assert_eq!(w.npc(1).unwrap().credit, 0);
    assert_eq!(tile(&w, &field, ANVIL), ("t_dirtfloor", None));
}
