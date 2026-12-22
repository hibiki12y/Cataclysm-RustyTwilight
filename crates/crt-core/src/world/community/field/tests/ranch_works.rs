//! Test an actual hand-in and the original Tacoma OMT layout. Only the
//! journey to the edge and the collection of supplies are shortened.
use super::*;
use crate::overmap::{LevelCoord, RegionCoord, Vertical};
use std::collections::BTreeSet;

mod north;

const FIRST: &str = "MISSION_RANCH_FOREMAN_1";
const LAST: &str = "MISSION_RANCH_FOREMAN_17";
const BAR: &str = "MISSION_RANCH_BARTENDER_2";
const NURSE: &str = "MISSION_RANCH_NURSE_6";

fn rules(id: &str) -> (CommunityCatalog, String) {
    let d = data();
    let jobs = d.data.community_catalog().unwrap().clone();
    chain(
        id,
        jobs.with_ranch_works(Some(id), &d.data, &d.maps, 42)
            .unwrap(),
    )
}
fn chain(id: &str, jobs: CommunityCatalog) -> (CommunityCatalog, String) {
    let d = data();
    let (c, owner) = jobs
        .with_mission_chains(id, None, &d.data, &d.maps, 42)
        .unwrap();
    (c, owner.unwrap())
}
fn start(id: &str) -> (World<'static>, Building<'static>) {
    start_with(id, rules(id))
}
fn start_with(
    id: &str,
    (c, owner): (CommunityCatalog, String),
) -> (World<'static>, Building<'static>) {
    let d = data();
    let mut route = Building::mission_route(&d.data, &d.maps, &c, id, 42).unwrap();
    assert_eq!(route.len(), 1);
    let area = route.pop().unwrap();
    let mut w = base(&c, &owner);
    w.enable_mission_events(None).unwrap();
    w.enable_mission_rewards().unwrap();
    w.enable_settlement(Default::default()).unwrap();
    (w, area)
}
fn visit(w: &mut World<'static>, area: &Building<'static>) {
    let zone = Building::REGION.zone_id();
    let new = w.zone_map(&zone).is_none().then(|| area.fresh(0).unwrap());
    w.enter_zone_at(&zone, new, area.gate(Direction::West).unwrap())
        .unwrap();
    w.populate_residents(area.sections(0), 42).unwrap();
}
fn local(area: &Building<'_>, z: i8, id: &str, x: u16, y: u16) -> Point {
    area.sections(z)
        .unwrap()
        .iter()
        .find(|part| part.map == id)
        .unwrap()
        .translate(Point { x, y })
        .unwrap()
}
fn resume(w: &World<'_>, area: &Building<'static>, initial: &World<'static>) -> World<'static> {
    let mut fresh = initial.clone();
    let bytes = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    fresh
        .restore_snapshot(&serde_json::from_slice(&bytes).unwrap(), |zone| {
            area.fresh(LevelCoord::from_zone_id(zone).unwrap().z)
        })
        .unwrap();
    assert_eq!(
        serde_json::to_vec(&fresh.snapshot().unwrap()).unwrap(),
        bytes
    );
    fresh
}
fn supply(w: &mut World<'_>, at: Point, name: &str, count: u32) {
    let kind = w.map().catalog().item_kind(name).unwrap();
    let def = w.item_definition(kind).unwrap();
    if def.liquid {
        let drum = w.place_single_by_id(at, "30gal_drum").unwrap();
        w.place_liquid(drum, kind, count.try_into().unwrap())
            .unwrap();
    } else {
        let units = if def.count_by_charges {
            count.div_ceil(u32::from(def.default_charges).max(1))
        } else {
            count
        };
        w.place_item_by_id(at, name, units).unwrap();
    }
}

fn hand_in(w: &mut World<'static>, item: &str, n: u32) {
    w.interact_npc(1, NpcAction::Accept).unwrap();
    let before = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    assert!(w.interact_npc(1, report()).is_err());
    assert_eq!(serde_json::to_vec(&w.snapshot().unwrap()).unwrap(), before);
    supply(w, Point { x: 1, y: 1 }, item, n);
    w.interact_npc(1, report()).unwrap();
    assert!(w.interact_npc(1, report()).is_err());
}

/// Count source updates and check their ordered, translated footprints.
/// A late start must not parse damaged stages the survivor never played.
#[test]
fn ranch_works_cover_the_three_tacoma_lines_and_reject_bad_offsets() {
    let (c, owner) = rules(FIRST);
    assert_eq!(owner, "ranch_foreman");
    let edits: Vec<_> = c
        .missions()
        .values()
        .filter(|m| !m.site.worksites.is_empty())
        .collect();
    assert_eq!(edits.len(), 28);
    let arrivals = edits
        .iter()
        .flat_map(|m| &m.site.ranch_arrivals)
        .map(|a| a.counts())
        .fold((0, 0), |(n, v), (people, vehicles)| {
            (n + people, v + vehicles)
        });
    assert_eq!(arrivals, (14, 15));
    let work: Vec<_> = edits.iter().flat_map(|m| &m.site.worksites).collect();
    assert_eq!(work.len(), 75);
    assert_eq!(work.iter().map(|s| s.tiles.len()).sum::<usize>(), 6607);
    for (z, count) in [(0, 20), (1, 8)] {
        let maps: BTreeSet<_> = work.iter().filter(|s| s.z == z).map(|s| &s.map).collect();
        assert_eq!(maps.len(), count);
    }
    let d = data();
    let mut modified = d.data.community_catalog().unwrap().clone();
    std::sync::Arc::make_mut(&mut modified.0)
        .missions
        .get_mut(FIRST)
        .unwrap()
        .site
        .ranch_update
        .as_mut()
        .unwrap()[0]["place_nested"][0]["x"] = json!(23);
    assert!(modified
        .clone()
        .with_ranch_works(Some(FIRST), &d.data, &d.maps, 42)
        .is_err());
    modified
        .with_ranch_works(Some(LAST), &d.data, &d.maps, 42)
        .unwrap();
}

/// The first delivery opens eight real barn doorways on four connected
/// sections, including one that the player opens before a round trip.
#[test]
fn ranch_works_install_barn_doors_on_a_parked_floor_and_keep_them_open() {
    let (initial, area) = start(FIRST);
    let mut w = initial.clone();
    visit(&mut w, &area);
    let door = local(&area, 0, "ranch_camp_65", 23, 0);
    assert_ne!(w.map().at(door).unwrap().terrain.id, "t_door_c");
    w.enter_zone("valley", None).unwrap();
    hand_in(&mut w, "2x4", 200);
    let mut w = resume(&w, &area, &initial);
    visit(&mut w, &area);
    for (section, xs) in [
        ("ranch_camp_65", &[23][..]),
        ("ranch_camp_66", &[0, 14, 15][..]),
        ("ranch_camp_74", &[23][..]),
        ("ranch_camp_75", &[0, 14, 15][..]),
    ] {
        for &x in xs {
            assert_eq!(
                w.map()
                    .at(local(&area, 0, section, x, 0))
                    .unwrap()
                    .terrain
                    .id,
                "t_door_c"
            );
        }
    }
    assert!(w.walking_route(door).is_some());
    assert!(w.map.change_door(door, true));
    let w = resume(&w, &area, &initial);
    assert_eq!(w.map().at(door).unwrap().terrain.id, "t_door_o");
}

/// Finish the greenhouse before visiting. Follow the real silo ladder
/// to see the glass roof, save upstairs, then return to the same ground.
#[test]
fn ranch_works_glass_roof_uses_the_actual_silo_stairs() {
    let (initial, area) = start(LAST);
    assert_eq!(area.elevations().collect::<Vec<_>>(), [0, 1, 2, 3]);
    let mut w = initial.clone();
    hand_in(&mut w, "glass_sheet", 30);
    assert!(w.zone_map(&Building::REGION.zone_id()).is_none());
    let mut w = resume(&w, &area, &initial);
    visit(&mut w, &area);
    let window = local(&area, 0, "ranch_camp_52", 1, 10);
    assert_eq!(w.map().at(window).unwrap().terrain.id, "t_window");
    let ladder = local(&area, 0, "ranch_camp_57", 4, 12);
    assert!(w.walking_route(ladder).is_some());
    w.player = ladder;
    area.travel(&mut w, Vertical::Up).unwrap();
    w.populate_residents(area.sections(1), 42).unwrap();
    let mut w = resume(&w, &area, &initial);
    assert_eq!(
        w.map()
            .at(local(&area, 1, "ranch_camp_52_z1", 1, 10))
            .unwrap()
            .terrain
            .id,
        "t_glass_roof"
    );
    assert_eq!(
        w.map()
            .at(local(&area, 1, "ranch_camp_50_z1", 1, 4))
            .unwrap()
            .terrain
            .id,
        "t_open_air"
    );
    area.travel(&mut w, Vertical::Down).unwrap();
    let w = resume(&w, &area, &initial);
    assert_eq!(w.player(), ladder);
    assert_eq!(w.map().at(window).unwrap().terrain.id, "t_window");
}

/// The nurse's shelves and the bartender's walls can be built directly.
/// The selected job must not award the foreman's earlier construction.
#[test]
fn ranch_works_direct_starts_keep_the_clinic_and_bar_independent() {
    for (id, item, count, section, x, y, expected) in [
        (
            NURSE,
            "mask_filter",
            10,
            "ranch_camp_50",
            16,
            13,
            "f_rack_wood",
        ),
        (BAR, "yeast", 20, "ranch_camp_51", 1, 1, "t_wall_wood"),
    ] {
        let (initial, area) = start(id);
        let mut w = initial.clone();
        hand_in(&mut w, item, count);
        visit(&mut w, &area);
        let w = resume(&w, &area, &initial);
        let cell = w.map().at(local(&area, 0, section, x, y)).unwrap();
        assert!(cell.terrain.id == expected || cell.furniture.is_some_and(|f| f.id == expected));
        assert_eq!(w.active_zone(), RegionCoord::new(1, 0).zone_id());
        assert_ne!(
            w.map()
                .at(local(&area, 0, "ranch_camp_65", 23, 0))
                .unwrap()
                .terrain
                .id,
            "t_door_c"
        );
    }
}

fn count(w: &World<'_>, at: Point, name: &str) -> u16 {
    w.items_at(at)
        .iter()
        .find(|(kind, _)| w.item_id(*kind) == name)
        .map_or(0, |(_, n)| *n)
}

fn reject_receipt(w: &World<'_>, initial: &World<'static>, area: &Building<'static>, job: &str) {
    let mut changed = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let receipts = &mut changed["community"]["ranch_receipts"];
    assert!(receipts.as_object_mut().unwrap().remove(job).is_some());
    let snap: WorldSnapshot = serde_json::from_value(changed).unwrap();
    let mut fresh = initial.clone();
    let err = fresh
        .restore_snapshot(&snap, |_| area.fresh(0))
        .unwrap_err();
    assert!(err.to_string().contains("Tacoma delivery"), "{err:?}");
}

/// These two updates have no terrain. Check the actual counter and shelves,
/// remove the delivered appliance, then reload and visit the clinic again.
#[test]
fn ranch_works_issue_medical_stock_once_on_a_parked_floor() {
    let job = "MISSION_RANCH_NURSE_2";
    let (initial, area) = start(job);
    let mut w = initial.clone();
    visit(&mut w, &area);
    let counter = local(&area, 0, "ranch_camp_50", 17, 21);
    let books = local(&area, 0, "ranch_camp_50", 18, 21);
    assert_eq!(count(&w, counter, "hotplate"), 0);
    w.enter_zone("valley", None).unwrap();
    hand_in(&mut w, "hotplate", 3);
    reject_receipt(&w, &initial, &area, job);
    let mut w = resume(&w, &area, &initial);
    visit(&mut w, &area);
    assert_eq!(count(&w, counter, "hotplate"), 1);
    assert_eq!(count(&w, books, "manual_first_aid"), 1);
    approach(&mut w, counter);
    let item = w
        .instances()
        .find(|i| i.position == Some(counter) && w.item_id(i.kind) == "hotplate")
        .unwrap()
        .id;
    assert!(matches!(
        w.apply(Action::Pickup(item)),
        Outcome::PickedUp(_)
    ));
    w.enter_zone("valley", None).unwrap();
    let mut w = resume(&w, &area, &initial);
    visit(&mut w, &area);
    assert_eq!(count(&w, counter, "hotplate"), 0);
    assert_eq!(count(&w, books, "manual_first_aid"), 1);

    let (initial, area) = start("MISSION_RANCH_NURSE_7");
    let mut w = initial.clone();
    hand_in(&mut w, "gloves_rubber", 4);
    visit(&mut w, &area);
    let w = resume(&w, &area, &initial);
    for y in 12..=14 {
        let shelf = local(&area, 0, "ranch_camp_50", 16, y);
        assert!(!w.items_at(shelf).is_empty());
    }
}

/// A report unlocks the resident's own offer. Complete the nurse's first
/// deliveries on site, then check the bar and its seated guest separately.
#[test]
fn ranch_works_bring_new_givers_and_their_own_followups() {
    let job = "MISSION_RANCH_FOREMAN_11";
    let (initial, area) = start(job);
    let mut w = initial.clone();
    hand_in(&mut w, "welder", 2);
    visit(&mut w, &area);
    let mut w = resume(&w, &area, &initial);
    let nurse = w
        .npcs()
        .find(|n| n.template == "ranch_nurse_1")
        .unwrap()
        .clone();
    assert_eq!(nurse.position, local(&area, 0, "ranch_camp_50", 5, 16));
    assert_eq!(w.npc_quest(nurse.id).unwrap().id, "MISSION_RANCH_NURSE_1");
    approach(&mut w, nurse.position);
    for (item, n) in [("aspirin", 100), ("hotplate", 3)] {
        w.interact_npc(nurse.id, NpcAction::Accept).unwrap();
        supply(&mut w, nurse.position, item, n);
        w.interact_npc(nurse.id, report()).unwrap();
    }
    let mut w = resume(&w, &area, &initial);
    assert_eq!(
        count(&w, local(&area, 0, "ranch_camp_50", 17, 21), "hotplate"),
        1
    );
    assert_eq!(w.npc_quest(nurse.id).unwrap().id, "MISSION_RANCH_NURSE_3");
    reject_receipt(&w, &initial, &area, job);
    w.enter_zone("valley", None).unwrap();
    let mut w = resume(&w, &area, &initial);
    visit(&mut w, &area);
    assert_eq!(
        w.npcs()
            .filter(|n| n.template == "ranch_nurse_1")
            .map(|n| n.id)
            .collect::<Vec<_>>(),
        [nurse.id]
    );
    assert_eq!(w.npc_quest(nurse.id).unwrap().id, "MISSION_RANCH_NURSE_3");
    assert_eq!(
        count(&w, local(&area, 0, "ranch_camp_50", 17, 21), "hotplate"),
        1
    );

    let (initial, area) = start("MISSION_RANCH_FOREMAN_16");
    let mut w = initial.clone();
    hand_in(&mut w, "sugar", 80);
    visit(&mut w, &area);
    let mut w = resume(&w, &area, &initial);
    let bartender = w
        .npcs()
        .find(|n| n.template == "ranch_bartender")
        .unwrap()
        .id;
    assert_eq!(
        w.npc_quest(bartender).unwrap().id,
        "MISSION_RANCH_BARTENDER_1"
    );
    assert!(w.npcs().any(|n| n.template == "scavenger_merc"));
    let glasses = local(&area, 0, "ranch_camp_51", 14, 15);
    let glasses_before = count(&w, glasses, "glass");
    assert!((10..=20).contains(&glasses_before));
    let bar = w.npc(bartender).unwrap().position;
    approach(&mut w, bar);
    w.interact_npc(bartender, NpcAction::Accept).unwrap();
    supply(&mut w, bar, "still", 2);
    w.interact_npc(bartender, report()).unwrap();
    w.enter_zone("valley", None).unwrap();
    let mut w = resume(&w, &area, &initial);
    visit(&mut w, &area);
    assert_eq!(count(&w, glasses, "glass"), glasses_before);
    assert_eq!(w.npc_quest(bartender).unwrap().id, BAR);
    assert!(w
        .populate_residents(area.sections(0), 42)
        .unwrap()
        .is_empty());
    assert_eq!(
        w.npcs().filter(|n| n.template == "ranch_bartender").count(),
        1
    );
}

/// Install the mill in stages. The final nested remove_all replaces old
/// frames with lumber. The next report parks two physical wheelbarrows.
#[test]
fn ranch_works_clear_the_machinery_and_keep_the_vehicles_after_reentry() {
    let (mut initial, area) = start("MISSION_RANCH_FOREMAN_6");
    initial.enable_environment(Default::default(), 42).unwrap();
    initial
        .enable_vehicles(data().data.vehicle_catalog().unwrap(), Default::default())
        .unwrap();
    initial.populate_vehicle_sections(None, 42).unwrap();
    let mut w = initial.clone();
    hand_in(&mut w, "rock", 75);
    visit(&mut w, &area);
    w.populate_vehicle_sections(area.sections(0), 42).unwrap();
    let machine = local(&area, 0, "ranch_camp_58", 4, 8);
    assert_eq!(count(&w, machine, "frame"), 1);
    w.place_item_by_id(machine, "bandages", 5).unwrap();
    w.add_field(machine, crate::FieldKind::Smoke, 3).unwrap();
    w.enter_zone("valley", None).unwrap();
    hand_in(&mut w, "pipe", 50);
    hand_in(&mut w, "motor", 2);
    hand_in(&mut w, "bleach", 150);
    visit(&mut w, &area);
    assert_eq!(count(&w, machine, "frame"), 0);
    assert_eq!(count(&w, machine, "bandages"), 0);
    assert_eq!(w.fields_at(machine).count(), 0);
    assert!((1..=10).contains(&count(&w, machine, "2x4")));
    let mut w = resume(&w, &area, &initial);
    let fleet = w.vehicles().count();
    for x in [15, 16] {
        let at = local(&area, 0, "ranch_camp_59", x, 18);
        assert_eq!(w.vehicle_at(at).unwrap().prototype, "wheelbarrow");
    }
    w.enter_zone("valley", None).unwrap();
    visit(&mut w, &area);
    assert_eq!(w.vehicles().count(), fleet);
}

/// Deliver every load directly to the foreman and both new residents.
/// The same finished town must survive departure and a fresh deserialization.
#[test]
fn ranch_works_all_thirty_two_hand_ins_share_one_town() {
    let (mut initial, area) = start(FIRST);
    initial
        .enable_vehicles(data().data.vehicle_catalog().unwrap(), Default::default())
        .unwrap();
    initial.populate_vehicle_sections(None, 42).unwrap();
    let mut w = initial.clone();
    for (index, (item, count)) in [
        ("2x4", 200),
        ("blanket", 25),
        ("nail", 2500),
        ("salt", 300),
        ("fertilizer_liquid", 30),
        ("rock", 75),
        ("pipe", 50),
        ("motor", 2),
        ("bleach", 150),
        ("1st_aid", 6),
        ("welder", 2),
        ("battery_car", 12),
        ("two_way_radio", 2),
        ("backpack", 5),
        ("brewing_cookbook", 1),
        ("sugar", 80),
        ("glass_sheet", 30),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            w.npc_quest(1).unwrap().id,
            format!("MISSION_RANCH_FOREMAN_{}", index + 1)
        );
        hand_in(&mut w, item, count);
    }
    let mut w = resume(&w, &area, &initial);
    visit(&mut w, &area);
    w.populate_vehicle_sections(area.sections(0), 42).unwrap();
    let clinic = [
        ("aspirin", 100),
        ("hotplate", 3),
        ("vitamins", 100),
        ("char_purifier", 4),
        ("chemistry_set", 1),
        ("mask_filter", 10),
        ("gloves_rubber", 4),
        ("scalpel", 2),
        ("emergency_book", 1),
        ("syringe", 3),
    ];
    let bar = [
        ("still", 2),
        ("yeast", 20),
        ("seed_sugar_beet", 10),
        ("metal_tank", 12),
        ("55gal_drum", 2),
    ];
    for (name, supplies) in [
        ("ranch_nurse_1", &clinic[..]),
        ("ranch_bartender", &bar[..]),
    ] {
        let id = w.npcs().find(|n| n.template == name).unwrap().id;
        for &(item, n) in supplies {
            let at = w.npc(id).unwrap().position;
            approach(&mut w, at);
            w.interact_npc(id, NpcAction::Accept).unwrap();
            supply(&mut w, at, item, n);
            w.interact_npc(id, report())
                .unwrap_or_else(|e| panic!("{name}: {item}: {e:#}"));
        }
        assert_eq!(w.npc(id).unwrap().completed.len(), supplies.len());
    }
    assert_eq!(w.npcs().map(|n| n.completed.len()).sum::<usize>(), 32);
    assert!(w.npcs().any(|n| n.template == "ranch_doctor"));
    let occupants = |w: &World<'_>| {
        w.npcs()
            .map(|n| (n.id, n.template.clone()))
            .collect::<Vec<_>>()
    };
    let residents = occupants(&w);
    assert_eq!(residents.len(), 15);
    let fleet = w.vehicles().count();
    assert!(fleet >= 2);
    let supplies = |w: &World<'_>| {
        w.instances()
            .filter(|i| i.position.is_some())
            .map(|i| (i.id, i.kind, i.position))
            .collect::<Vec<_>>()
    };
    let stock = supplies(&w);
    w.enter_zone("valley", None).unwrap();
    let mut w = resume(&w, &area, &initial);
    visit(&mut w, &area);
    let w = resume(&w, &area, &initial);
    assert_eq!(occupants(&w), residents);
    assert_eq!(supplies(&w), stock);
    assert_eq!(w.vehicles().count(), fleet);
}
