//! Original mission start effects on seeded maps. The only shortcuts are
//! the long walk between regions and resolving combat with the death path.
use super::*;
use crate::overmap::{LevelCoord, RegionCoord, Vertical};

const ROBOT: &str = "MISSION_ROBOFAC_INTERCOM_1";
const CULT: &str = "MISSION_INVESTIGATE_CULT";
const PRISON: &str = "MISSION_INVESTIGATE_PRISON_VISIONARY";

fn setup(job: &str) -> (World<'static>, Vec<Building<'static>>) {
    let d = data();
    let (rules, owner) = d
        .data
        .community_catalog()
        .unwrap()
        .with_mission_encounters(job, None, &d.data, &d.maps, 42)
        .unwrap();
    let route = Building::mission_route(&d.data, &d.maps, &rules, job, 42)
        .unwrap_or_else(|error| panic!("{job}: {error:#}"));
    let mut world = base(&rules, owner.as_deref().unwrap());
    world.enable_settlement(crate::Calendar::default()).unwrap();
    world.enable_mission_events(None).unwrap();
    world.enable_mission_rewards().unwrap();
    (world, route)
}

fn enter(w: &mut World<'static>, b: &Building<'static>) {
    assert!(!b.available(w));
    w.interact_npc(1, NpcAction::Accept).unwrap();
    assert!(b.available(w));
    assert!(w.interact_npc(1, report()).is_err());
    w.enter_zone_at(
        &Building::REGION.zone_id(),
        Some(b.fresh(0).unwrap()),
        b.gate(Direction::West).unwrap(),
    )
    .unwrap();
    w.populate_residents(b.sections(0), 42).unwrap();
}

fn ground(w: &World<'_>, kind: &str) -> Vec<(u64, Point)> {
    w.instances()
        .filter(|i| w.item_id(i.kind) == kind)
        .filter_map(|i| Some((i.id, i.position?)))
        .collect()
}

fn hand_in(w: &mut World<'static>, job: &str, id: u64) {
    assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
    w.enter_zone("valley", None).unwrap();
    w.populate_residents(None, 42).unwrap();
    assert!(w.quest_ready(1));
    assert_eq!(
        w.interact_npc(1, report()).unwrap().completed.as_deref(),
        Some(job)
    );
    assert!(w.instance(id).is_none());
    assert!(w.interact_npc(1, report()).is_err());
}

/// Earlier campaigns must keep their original layout. Only the matching
/// issuer can open a new branch, including both sites after the diary.
#[test]
fn mission_encounters_version_and_issuer_gate_the_new_sites() {
    let d = data();
    let book = d.data.community_catalog().unwrap();
    for id in [ROBOT, CULT, PRISON] {
        assert!(book
            .with_mission_sites(id, None, &d.data, &d.maps, 42)
            .is_err());
        assert!(book
            .with_mission_encounters(id, Some("evac_broker"), &d.data, &d.maps, 42)
            .is_err());
    }
    let (w, route) = setup("MISSION_GET_RELIC");
    assert_eq!(route.len(), 4);
    assert_eq!(route[0].id, "museum");
    assert_eq!(route[2].id, "Strange Cabin");
    assert_eq!(route[3].id, "prison_1_4");
    assert!(route[0].available(&w));
    assert!(!route[2].available(&w));
    assert!(!route[3].available(&w));
    assert!(w.npc(1).unwrap().completed.is_empty());
}

/// The recorder comes from the actual prototype's death drops. Reloading
/// either side of the kill cannot create another recorder or pay twice.
#[test]
fn mission_encounters_prototype_drops_one_recorder_and_unlocks_trade() {
    let (initial, route) = setup(ROBOT);
    let b = &route[0];
    assert_eq!(b.id, "field");
    let mut w = initial.clone();
    enter(&mut w, b);
    let mut w = restore(&w, b, &initial);
    assert_eq!(ground(&w, "grenade_emp").len(), 2);
    assert_eq!(ground(&w, "corpse").len(), 1);
    assert!(w.map().blood_stains().any(|(_, level)| level == 1));
    assert!(ground(&w, "robofac_test_data").is_empty());
    let i = w
        .monsters()
        .iter()
        .position(|z| z.kind.id() == "mon_robofac_prototype")
        .unwrap();
    let at = w.monsters()[i].position;
    assert!(w.kill_monster(i));
    let mut w = restore(&w, b, &initial);
    let found = ground(&w, "robofac_test_data");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].1, at);
    approach(&mut w, at);
    hand_in(&mut w, ROBOT, found[0].0);
    assert_eq!(w.npc_quest(1).unwrap().id, "MISSION_ROBOFAC_INTERCOM_2");
    let w = restore(&w, b, &initial);
    let vars = w.mission_variables().unwrap();
    assert_eq!(
        vars.player["npctalk_var_dialogue_intercom_completed_robofac_intercom_1"],
        "yes"
    );
    assert_eq!(
        vars.residents[&1]["npctalk_var_dialogue_intercom_npc_intercom_trade"],
        "yes"
    );
    assert!(b.available(&w));
}

fn walk(w: &mut World<'_>, x: u16, y: u16) {
    let to = Point { x, y };
    let route = w
        .map()
        .route(w.player(), to, w.distance)
        .unwrap_or_else(|| panic!("no route from {:?} to {to:?}", w.player()));
    for d in route.steps {
        w.apply(Action::Step(d));
    }
    assert_eq!(w.player(), to);
}

fn force_entry(w: &mut World<'_>, x: u16, y: u16, expected: &str) {
    let at = Point { x, y };
    assert_eq!(w.map().at(at).unwrap().terrain.id, expected);
    for _ in 0..1024 {
        if w.map().standing_cost(at).is_some() {
            return;
        }
        w.bash_at(at).unwrap();
    }
    panic!("could not break {expected}")
}

/// Walk from the outer gate through the boarded window and two locks.
/// The genuine downstairs table and its skull must survive a cellar reload.
#[test]
fn mission_encounters_cabin_keeps_the_locked_path_and_real_skull() {
    let (initial, route) = setup(CULT);
    let b = &route[0];
    let mut w = initial.clone();
    enter(&mut w, b);
    assert!(!route[1].available(&w));
    assert!(ground(&w, "etched_skull").is_empty());
    while !w.monsters().is_empty() {
        assert!(w.kill_monster(0));
    }
    walk(&mut w, 23, 7);
    force_entry(&mut w, 22, 7, "t_window_boarded");
    walk(&mut w, 19, 7);
    b.travel(&mut w, Vertical::Down).unwrap();
    w.populate_residents(b.sections(-1), 42).unwrap();
    assert_eq!(w.elevation(), -1);
    assert!(w.monsters().iter().any(|z| z.kind.id() == "mon_dementia"));
    while !w.monsters().is_empty() {
        assert!(w.kill_monster(0));
    }
    walk(&mut w, 20, 7);
    force_entry(&mut w, 20, 8, "t_door_locked_interior");
    walk(&mut w, 9, 10);
    force_entry(&mut w, 8, 10, "t_door_locked_interior");
    walk(&mut w, 4, 16);
    let mut copy = initial.clone();
    copy.restore_snapshot(&w.snapshot().unwrap(), |zone| {
        b.fresh(LevelCoord::from_zone_id(zone).unwrap().z)
    })
    .unwrap();
    let mut w = copy;
    let objects = ground(&w, "etched_skull");
    assert_eq!(objects.len(), 1);
    let (id, at) = objects[0];
    assert_eq!(at, Point { x: 4, y: 17 });
    assert_eq!(w.map().at(at).unwrap().furniture.unwrap().id, "f_table");
    assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
    walk(&mut w, 19, 7);
    b.travel(&mut w, Vertical::Up).unwrap();
    w.populate_residents(b.sections(0), 42).unwrap();
    walk(&mut w, 23, 7);
    w.enter_zone("valley", None).unwrap();
    w.populate_residents(None, 42).unwrap();
    assert_eq!(
        w.interact_npc(1, report()).unwrap().completed.as_deref(),
        Some(CULT)
    );
    assert!(!route[1].available(&w));
    w.interact_npc(1, NpcAction::Accept).unwrap();
    assert!(route[1].available(&w));
}

/// The prison update opens the cell and places the original book and bones.
/// Killing its guard alone cannot pay the quest. A revisit keeps the scene.
#[test]
fn mission_encounters_prison_requires_the_book_after_the_guard_dies() {
    let (initial, route) = setup(PRISON);
    let b = &route[0];
    let mut w = initial.clone();
    enter(&mut w, b);
    let section = &b.sections(0).unwrap()[0];
    let at = |x, y| section.translate(Point { x, y }).unwrap();
    assert_eq!(w.map().at(at(12, 19)).unwrap().terrain.id, "t_door_bar_o");
    assert!((5..=15).contains(&ground(&w, "bone_human").len()));
    let marks = w.map().blood_stains().collect::<Vec<_>>();
    for level in [2, 3] {
        assert!(marks.iter().any(|&(_, value)| level == value));
    }
    let objects = ground(&w, "visions_solitude");
    assert_eq!(objects.len(), 1);
    let (book, pos) = objects[0];
    assert_eq!(pos, at(14, 20));
    let i = w
        .monsters()
        .iter()
        .position(|z| z.kind.id() == "mon_homunculus")
        .unwrap();
    assert_eq!(w.monsters()[i].position, pos);
    assert!(w.kill_monster(i));
    w.enter_zone("valley", None).unwrap();
    w.populate_residents(None, 42).unwrap();
    assert!(w.interact_npc(1, report()).is_err());
    let mut w = restore(&w, b, &initial);
    w.enter_zone(&RegionCoord::new(1, 0).zone_id(), None)
        .unwrap();
    w.populate_residents(b.sections(0), 42).unwrap();
    assert_eq!(w.map().blood_stains().collect::<Vec<_>>(), marks);
    assert_eq!(ground(&w, "visions_solitude"), objects);
    assert!(w.monsters().iter().all(|z| z.kind.id() != "mon_homunculus"));
    approach(&mut w, pos);
    hand_in(&mut w, PRISON, book);
    assert!(b.available(&w));
}

const OFFICE: &str = "MISSION_GET_RECORD_ACCOUNTING";

/// Match the counter and stair coordinates in the four rotated BN sections,
/// even when a random office loot roll adds another copy of the document.
#[test]
fn office_tower_accounts_and_garage_follow_the_actual_entrance() {
    let d = data();
    let book = d.data.community_catalog().unwrap();
    assert!(book
        .with_mission_encounters(OFFICE, None, &d.data, &d.maps, 42)
        .is_err());
    assert!(book
        .with_office_tower(OFFICE, Some("evac_broker"), &d.data, &d.maps, 42)
        .is_err());
    for seed in [0, 42, u64::MAX] {
        let (rules, owner) = book
            .with_office_tower(OFFICE, None, &d.data, &d.maps, seed)
            .unwrap();
        assert_eq!(owner.as_deref(), Some("NPC_evac_shelter_survivor"));
        assert_eq!(
            rules.missions()[OFFICE].encounter_map(),
            Some("office_tower_1")
        );
        let route = Building::mission_route(&d.data, &d.maps, &rules, OFFICE, seed).unwrap();
        let [tower, bank] = &route[..] else {
            panic!("expected an office and a bank")
        };
        assert_eq!(tower.id, "office_tower");
        assert_eq!(bank.id, "bank");
        assert!(tower.gate(Direction::East).is_some());
        let sections = tower.sections(0).unwrap();
        assert_eq!(sections.len(), 4);
        assert!(sections.iter().all(|s| s.turns == 2));
        let office = sections
            .iter()
            .find(|s| s.origin == Point { x: 0, y: 24 })
            .unwrap();
        let at = office.translate(Point { x: 18, y: 15 }).unwrap();
        assert_eq!(at, Point { x: 5, y: 32 });
        let w = tower.fresh(0).unwrap();
        let lower = tower.fresh(-1).unwrap();
        assert_eq!((w.map().width(), w.map().height()), (48, 48));
        assert_eq!(w.map().at(at).unwrap().furniture.unwrap().id, "f_counter");
        assert!(ground(&w, "record_accounting")
            .iter()
            .any(|(_, p)| *p == at));
        assert!(ground(&lower, "record_accounting").is_empty());
        assert!(!w.monsters().is_empty());
        for x in [13, 32] {
            let stair = Point { x, y: 25 };
            assert!(Vertical::Down.available(w.map().at(stair).unwrap()));
            assert!(Vertical::Up.available(lower.map().at(stair).unwrap()));
        }
    }
}

/// Use real stairs, garage rolls and vehicle population on the parked levels.
/// Loading below ground cannot respawn a chair upstairs or replace a car.
#[test]
fn office_tower_parking_survives_stairs_and_restore() {
    let d = data();
    let (rules, owner) = d
        .data
        .community_catalog()
        .unwrap()
        .with_office_tower(OFFICE, None, &d.data, &d.maps, 42)
        .unwrap();
    let mut initial = base(&rules, owner.as_deref().unwrap());
    initial.enable_mission_events(None).unwrap();
    initial.enable_mission_rewards().unwrap();
    initial
        .enable_vehicles(d.data.vehicle_catalog().unwrap(), Default::default())
        .unwrap();
    initial.populate_vehicle_sections(None, 42).unwrap();
    let route = Building::mission_route(&d.data, &d.maps, &rules, OFFICE, 42).unwrap();
    let b = &route[0];
    let mut w = initial.clone();
    enter(&mut w, b);
    let chairs = w.populate_vehicle_sections(b.sections(0), 42).unwrap();
    assert!(!chairs.is_empty());
    assert!(chairs
        .iter()
        .all(|&id| w.vehicle(id).unwrap().prototype == "swivel_chair"));
    while !w.monsters().is_empty() {
        assert!(w.kill_monster(0));
    }
    let stair = Point { x: 13, y: 25 };
    for step in w.walking_route(stair).unwrap().steps {
        w.apply(Action::Step(step));
    }
    assert_eq!(w.player(), stair);
    b.travel(&mut w, Vertical::Down).unwrap();
    w.populate_residents(b.sections(-1), 42).unwrap();
    let cars = w.populate_vehicle_sections(b.sections(-1), 42).unwrap();
    assert_eq!(
        cars.iter()
            .map(|&id| w.vehicle(id).unwrap().prototype.as_str())
            .collect::<Vec<_>>(),
        ["beetle", "motorcycle"]
    );
    assert_eq!(w.player(), stair);
    assert_eq!(w.elevation(), -1);
    let vehicles = w.vehicles().cloned().collect::<Vec<_>>();
    let mut copy = initial;
    copy.restore_snapshot(&w.snapshot().unwrap(), |zone| {
        b.fresh(LevelCoord::from_zone_id(zone).unwrap().z)
    })
    .unwrap();
    assert_eq!(copy.vehicles().cloned().collect::<Vec<_>>(), vehicles);
    assert!(copy
        .populate_vehicle_sections(b.sections(-1), 42)
        .unwrap()
        .is_empty());
    b.travel(&mut copy, Vertical::Up).unwrap();
    copy.populate_residents(b.sections(0), 42).unwrap();
    assert!(copy
        .populate_vehicle_sections(b.sections(0), 42)
        .unwrap()
        .is_empty());
    assert_eq!(copy.vehicles().count(), chairs.len() + cars.len());
    assert_eq!(copy.player(), stair);
}

const LIGHT: &str = "MISSION_ROBOFAC_INTERCOM_3";

fn photonics(seed: u64) -> (World<'static>, Building<'static>) {
    let d = data();
    let (rules, owner) = d
        .data
        .community_catalog()
        .unwrap()
        .with_photonics(LIGHT, None, &d.data, &d.maps, seed)
        .unwrap();
    assert_eq!(owner.as_deref(), Some("robofac_intercom"));
    let mut route = Building::mission_route(&d.data, &d.maps, &rules, LIGHT, seed)
        .unwrap_or_else(|e| panic!("seed {seed}: {e:#}"));
    let b = route.remove(0);
    assert_eq!(b.id, "office_tower_collapsed");
    let mut w = base(&rules, "robofac_intercom");
    w.set_manual_pickup(true);
    w.enable_mission_events(None).unwrap();
    w.enable_mission_rewards().unwrap();
    (w, b)
}

fn tower_resume(w: &World<'_>, b: &Building<'static>, initial: &World<'static>) -> World<'static> {
    let mut copy = initial.clone();
    let bytes = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    copy.restore_snapshot(&serde_json::from_slice(&bytes).unwrap(), |zone| {
        b.fresh(LevelCoord::from_zone_id(zone).unwrap().z)
    })
    .unwrap();
    assert_eq!(
        bytes,
        serde_json::to_vec(&copy.snapshot().unwrap()).unwrap()
    );
    copy
}

/// Prior intercom jobs must not implicitly gain the tower. The new
/// assignment rejects unrelated residents and leaves both road exits open.
#[test]
fn photonics_is_versioned_and_has_real_stairs_and_one_template() {
    let d = data();
    let book = d.data.community_catalog().unwrap();
    assert!(book
        .with_hospital_blood(LIGHT, None, &d.data, &d.maps, 42)
        .is_err());
    assert!(book
        .with_photonics(LIGHT, Some("science_rep"), &d.data, &d.maps, 42)
        .is_err());
    let (old, _) = book
        .with_mission_encounters(ROBOT, None, &d.data, &d.maps, 42)
        .unwrap();
    assert!(!old.missions()[LIGHT].uses_mission_route());
    for seed in [42, 0, 1, 3, 17] {
        let (w, b) = photonics(seed);
        assert!(!b.available(&w));
        assert!(b.gate(Direction::East).is_some());
        assert_eq!(b.elevations().collect::<Vec<_>>(), [-1, 0]);
        let surface = b.fresh(0).unwrap();
        let lower = b.fresh(-1).unwrap();
        for z in [-1, 0] {
            assert_eq!(b.sections(z).unwrap().len(), 6);
        }
        let target = Point { x: 10, y: 22 };
        let stair = Point { x: 59, y: 27 };
        assert_eq!(lower.map().at(target).unwrap().terrain.id, "t_metal_floor");
        assert!(lower.monsters().iter().all(|m| m.position != stair));
        assert!(ground(&surface, "template_photonics").is_empty());
        let items = ground(&lower, "template_photonics");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].1, target);
        assert!(surface
            .map()
            .route(b.gate(Direction::West).unwrap(), stair, w.distance)
            .is_some());
        assert!(lower.map().route(stair, target, w.distance).is_some());
        assert!(lower
            .monsters()
            .iter()
            .any(|m| m.kind.id() == "mon_talon_m202a1"));
    }
}

/// Follow both floors after clearing the generated enemies, reload at the
/// item, and verify that reporting consumes it and pays exactly once.
#[test]
fn photonics_retrieval_round_trip_consumes_the_template_and_pays_once() {
    let (initial, b) = photonics(42);
    let mut w = initial.clone();
    enter(&mut w, &b);
    assert!(!w.quest_ready(1));
    while !w.monsters().is_empty() {
        assert!(w.kill_monster(0));
    }
    walk(&mut w, 59, 27);
    b.travel(&mut w, Vertical::Down).unwrap();
    w.populate_residents(b.sections(-1), 42).unwrap();
    assert_eq!(w.elevation(), -1);
    let mut w = tower_resume(&w, &b, &initial);
    while !w.monsters().is_empty() {
        assert!(w.kill_monster(0));
    }
    walk(&mut w, 10, 22);
    let mut w = tower_resume(&w, &b, &initial);
    let id = ground(&w, "template_photonics")[0].0;
    assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
    walk(&mut w, 59, 27);
    b.travel(&mut w, Vertical::Up).unwrap();
    w.populate_residents(b.sections(0), 42).unwrap();
    let gate = b.gate(Direction::West).unwrap();
    walk(&mut w, gate.x, gate.y);
    w.enter_zone("valley", None).unwrap();
    w.populate_residents(None, 42).unwrap();
    assert!(w.quest_ready(1));
    let receipt = w.interact_npc(1, report()).unwrap();
    assert_eq!(receipt.credit, 1000);
    assert_eq!(receipt.received.len(), 4);
    assert!(receipt
        .received
        .iter()
        .all(|&i| w.item_id(w.instance(i).unwrap().kind) == "RobofacCoin"));
    assert!(w.instance(id).is_none());
    let mut w = tower_resume(&w, &b, &initial);
    assert_eq!(
        w.mission_variables().unwrap().player
            ["npctalk_var_dialogue_intercom_completed_robofac_intercom_3"],
        "yes"
    );
    assert_eq!(w.npc_quest(1).unwrap().id, "MISSION_ROBOFAC_INTERCOM_4");
    assert!(w.interact_npc(1, report()).is_err());
}
