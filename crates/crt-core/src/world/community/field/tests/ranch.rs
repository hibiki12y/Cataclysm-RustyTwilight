//! Run the selected BN ranch and garage sections against the merchant's real job.
use super::*;
use crate::overmap::RegionCoord;

const JOB: &str = "MISSION_FREE_MERCHANTS_EVAC_3";
const CONTROL: &str = "t_gates_mech_control_lab";
type Area = Building<'static>;

fn setup(id: &str) -> (World<'static>, Vec<Area>) {
    setup_with_catalog(id, data().data.community_catalog().unwrap())
}

fn setup_with_catalog(id: &str, catalog: &CommunityCatalog) -> (World<'static>, Vec<Area>) {
    let d = data();
    let (rules, owner) = catalog
        .with_ranch_prospectus(id, None, d.data, d.maps, 42)
        .unwrap();
    assert_eq!(owner.as_deref(), Some("evac_merchant"));
    let route = Building::mission_route(d.data, d.maps, &rules, id, 42).unwrap();
    let mut w = base(&rules, "evac_merchant");
    w.enable_mission_events(None).unwrap();
    w.enable_mission_rewards().unwrap();
    (w, route)
}

fn visit(w: &mut World<'static>, route: &[Area], i: usize) {
    let b = &route[i];
    let id = RegionCoord::new(i as i32 + 1, 0).zone_id();
    let new = w.zone_map(&id).is_none().then(|| b.fresh(0).unwrap());
    w.enter_zone_at(&id, new, b.gate(Direction::West).unwrap())
        .unwrap();
    w.populate_residents(b.sections(0), 42).unwrap();
}
fn resume(w: &World<'_>, route: &[Area], initial: &World<'static>) -> World<'static> {
    let mut next = initial.clone();
    let snap = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    next.restore_snapshot(&serde_json::from_slice(&snap).unwrap(), |zone| {
        route[usize::from(zone != Building::REGION.zone_id())].fresh(0)
    })
    .unwrap();
    assert_eq!(serde_json::to_vec(&next.snapshot().unwrap()).unwrap(), snap);
    next
}
fn controls(w: &World<'_>, installed: bool) {
    let map = w.zone_map(&RegionCoord::new(2, 0).zone_id()).unwrap();
    for y in [1, 3] {
        let at = map
            .section
            .as_ref()
            .unwrap()
            .translate(Point { x: 17, y })
            .unwrap();
        assert_eq!(map.at(at).unwrap().terrain.id == CONTROL, installed);
    }
}
fn receive(w: &mut World<'static>, route: &[Area]) -> u64 {
    assert!(!route[0].available(w));
    w.interact_npc(1, NpcAction::Accept).unwrap();
    assert!(route[0].available(w));
    assert_eq!(
        w.mission_variables().unwrap().player["npctalk_var_knowledge_flag_tacoma_started"],
        "yes"
    );
    assert!(w.interact_npc(1, report()).is_err());
    visit(w, route, 0);
    let r = w.ranch().unwrap().clone();
    let section = w.map().section.as_ref().unwrap();
    for (id, x, y) in [(r.foreman, 17, 14), (r.worker, 9, 17)] {
        assert_eq!(
            w.npc(id).unwrap().position,
            section.translate(Point { x, y }).unwrap()
        );
    }
    let worker = w.npc(r.worker).unwrap().position;
    approach(w, worker);
    assert!(w.interact_npc(r.worker, NpcAction::Talk).is_err());
    let at = w.npc(r.foreman).unwrap().position;
    approach(w, at);
    assert!(w.quest_contact(r.foreman));
    let report = w.interact_npc(r.foreman, NpcAction::Talk).unwrap();
    assert_eq!(report.received.len(), 1);
    let id = report.received[0];
    assert_eq!(w.ranch().unwrap().issued, Some(id));
    assert_eq!(
        w.item_id(w.instance(id).unwrap().kind),
        "commune_prospectus"
    );
    assert_eq!(w.instance(id).unwrap().position, Some(w.player()));
    // Accessible objects count locally, but the distant merchant cannot
    // accept a report until the player actually travels back with it.
    assert!(w.quest_ready(1));
    assert!(w.interact_npc(1, super::report()).is_err());
    id
}

/// Receive the foreman's single physical prospectus, reload while it lies
/// on the ground, and verify both parked controls and all fifty notes.
#[test]
fn ranch_prospectus_one_handoff_and_two_parked_controls() {
    let (initial, route) = setup(JOB);
    let mut w = initial.clone();
    let paper = receive(&mut w, &route);
    let mut w = resume(&w, &route, &initial);
    let foreman = w.ranch().unwrap().foreman;
    let before = w.elapsed_moves();
    assert!(w.interact_npc(foreman, NpcAction::Talk).is_err());
    assert_eq!(w.elapsed_moves(), before);
    assert!(matches!(
        w.apply(Action::Pickup(paper)),
        Outcome::PickedUp(_)
    ));
    visit(&mut w, &route, 1);
    controls(&w, false);
    let mut w = resume(&w, &route, &initial);
    visit(&mut w, &route, 0);
    assert_eq!(w.ranch().unwrap().foreman, foreman);
    w.enter_zone("valley", None).unwrap();
    assert!(w.quest_ready(1));
    let receipt = w.interact_npc(1, report()).unwrap();
    assert_eq!(receipt.credit, 50000);
    assert_eq!(receipt.received.len(), 50);
    assert!(receipt
        .received
        .iter()
        .all(|&id| w.item_id(w.instance(id).unwrap().kind) == "FMCNote"));
    assert!(w.instance(paper).is_none());
    assert_eq!(
        w.mission_variables().unwrap().player["npctalk_var_mission_flag_FMShopkeep_Mission3"],
        "yes"
    );
    controls(&w, true);
    let mut w = resume(&w, &route, &initial);
    assert!(w.interact_npc(1, report()).is_err());
    assert_eq!(w.npc_quest(1).unwrap().id, "MISSION_FREE_MERCHANTS_EVAC_4");
    visit(&mut w, &route, 1);
    controls(&w, true);
}

/// A first visit after reporting must generate the repaired garage. A
/// swapped contact or a forged grant time cannot unlock a second copy.
#[test]
fn ranch_prospectus_late_garage_and_invalid_contact_history() {
    let (initial, route) = setup(JOB);
    let mut w = initial.clone();
    let paper = receive(&mut w, &route);
    for (key, invalid) in [
        ("foreman", u64::from(w.ranch().unwrap().worker)),
        ("issued_at", w.elapsed_moves()),
    ] {
        let mut edit = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        edit["community"]["ranch"][key] = json!(invalid);
        assert!(initial
            .clone()
            .restore_snapshot(&serde_json::from_value(edit).unwrap(), |_| route[0]
                .fresh(0))
            .is_err());
    }
    assert!(matches!(
        w.apply(Action::Pickup(paper)),
        Outcome::PickedUp(_)
    ));
    w.enter_zone("valley", None).unwrap();
    w.interact_npc(1, report()).unwrap();
    let mut w = resume(&w, &route, &initial);
    visit(&mut w, &route, 1);
    controls(&resume(&w, &route, &initial), true);
}

/// Keep both earlier assignments in sequence, preserve the old rule set
/// and reject an unrelated issuer even if a valid map can be generated.
#[test]
fn ranch_prospectus_route_is_bound_to_the_original_merchant() {
    let d = data();
    let c = d.data.community_catalog().unwrap();
    assert!(c
        .with_mission_terminals(JOB, None, d.data, d.maps, 42)
        .is_err());
    assert!(c
        .with_ranch_prospectus(JOB, Some("evac_broker"), d.data, d.maps, 42)
        .is_err());
    let maps = ["evac_center_9", "field", "ranch_camp_67", "evac_center_8"];
    for (i, id) in [
        "MISSION_FREE_MERCHANTS_EVAC_1",
        "MISSION_FREE_MERCHANTS_EVAC_2",
        JOB,
    ]
    .into_iter()
    .enumerate()
    {
        let (w, route) = setup(id);
        assert_eq!(
            route.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(),
            maps[i..]
        );
        assert!(w.npc(1).unwrap().completed.is_empty());
        assert!(w.ranch().is_none());
    }
}

mod winch;

/// Only the placed foreman earns the mission trait. Removing it, or
/// giving it to his worker, must fail even when the prospectus is valid.
#[test]
fn mission_identities_restore_the_foreman_trait_from_placement() {
    let source = data()
        .data
        .community_catalog()
        .unwrap()
        .clone()
        .with_mission_identities(Some("MISSION_FREE_MERCHANTS_EVAC_1"))
        .unwrap();
    let (initial, route) = setup_with_catalog(JOB, &source);
    let mut w = initial.clone();
    receive(&mut w, &route);
    let mut w = resume(&w, &route, &initial);
    let staff = w.ranch().unwrap().clone();
    let residents = &w.mission_rewards().unwrap().residents;
    assert_eq!(
        residents[&staff.foreman].traits,
        BTreeSet::from(["NPC_MISSION_LEV_1".into()])
    );
    // The trait only opens further jobs. BN never displays it.
    assert!(w.shown_resident_traits(staff.foreman).is_empty());
    assert!(!residents.contains_key(&staff.worker));
    assert!(!residents.contains_key(&1));
    for swapped in [false, true] {
        let mut save = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let rows = save["community"]["events"]["rewards"]["residents"]
            .as_object_mut()
            .unwrap();
        let row = rows.remove(&staff.foreman.to_string()).unwrap();
        if swapped {
            rows.insert(staff.worker.to_string(), row);
        }
        let mut clean = initial.clone();
        assert!(clean
            .restore_snapshot(&serde_json::from_value(save).unwrap(), |_| route[0]
                .fresh(0))
            .is_err());
        assert!(clean.ranch().is_none());
    }
    w.enter_zone("valley", None).unwrap();
    visit(&mut w, &route, 0);
    let restored = resume(&w, &route, &initial);
    assert_eq!(restored.ranch().unwrap().foreman, staff.foreman);
    assert_eq!(
        restored.mission_rewards().unwrap().residents[&staff.foreman]
            .traits
            .len(),
        1
    );

    let (mut older, old_route) = setup(JOB);
    receive(&mut older, &old_route);
    assert!(!older
        .mission_rewards()
        .unwrap()
        .residents
        .contains_key(&older.ranch().unwrap().foreman));
}

/// The foreman has one prospectus for both ways of talking. The test takes it
/// in a conversation and asks again, and then does the same the other way round.
#[test]
fn ranch_prospectus_is_the_same_in_a_conversation() {
    const ASK: &str =
        "[MISSION] The merchant at the Refugee Center sent me to get a prospectus from you.";
    let (mut initial, route) = setup(JOB);
    initial.enable_wave(crate::Wave::CURRENT).unwrap();
    let mut w = initial.clone();
    w.interact_npc(1, NpcAction::Accept).unwrap();
    visit(&mut w, &route, 0);
    let foreman = w.ranch().unwrap().foreman;
    let at = w.npc(foreman).unwrap().position;
    approach(&mut w, at);
    let mut short = w.clone();
    w.interact_npc(foreman, NpcAction::Open).unwrap();
    answer(&mut w, foreman, ASK);
    let given = answer(&mut w, foreman, "Thanks.").received;
    assert_eq!(given.len(), 1);
    assert_eq!(w.ranch().unwrap().issued, Some(given[0]));
    let mut w = resume(&w, &route, &initial);
    assert!(!offers(&w, foreman, ASK));
    assert!(!w.prospectus_contact(foreman));
    assert!(w.interact_npc(foreman, NpcAction::Talk).is_err());

    short.interact_npc(foreman, NpcAction::Talk).unwrap();
    short.interact_npc(foreman, NpcAction::Open).unwrap();
    assert!(!offers(&short, foreman, ASK));
}
