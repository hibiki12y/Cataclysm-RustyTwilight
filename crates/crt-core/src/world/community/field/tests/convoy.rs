//! Check the ordinary field prompt and the real equipment issued by the intercom.
use super::*;
use crate::{character::CharacterProfile, overmap::RegionCoord, Calendar, Survivor, UseDenial};

const JOB: &str = "MISSION_ROBOFAC_INTERCOM_2";
const PREVIOUS: &str = "MISSION_ROBOFAC_INTERCOM_1";
pub(super) type Area = Building<'static>;

fn setup(seed: u64, firstaid: u8) -> (World<'static>, Vec<Area>) {
    setup_with(data().data.community_catalog().unwrap(), seed, firstaid)
}

pub(super) fn setup_with(
    jobs: &CommunityCatalog,
    seed: u64,
    firstaid: u8,
) -> (World<'static>, Vec<Area>) {
    let d = data();
    let (rules, issuer) = jobs
        .with_robofac_convoy(JOB, None, d.data, d.maps, seed)
        .unwrap();
    assert_eq!(issuer.as_deref(), Some("robofac_intercom"));
    let route = Building::mission_route(d.data, d.maps, &rules, JOB, seed).unwrap();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":[".....",".....","....."],"fill_ter":"t_floor"}))
            .unwrap();
    let mut w = World::new(spec.build(d.data).unwrap(), Point { x: 2, y: 1 }).unwrap();
    let mut profile = CharacterProfile::valley(Survivor::new(d.data), 1);
    profile.skills.insert("firstaid".into(), firstaid);
    w.set_survivor(profile.survivor(d.data)).unwrap();
    w.enable_training(&profile).unwrap();
    w.enable_community(&rules).unwrap();
    w.spawn_npc("robofac_intercom", Point { x: 3, y: 1 })
        .unwrap();
    w.populate_residents(None, seed).unwrap();
    w.enable_mission_events(None).unwrap();
    w.enable_mission_rewards().unwrap();
    w.enable_vehicles(d.data.vehicle_catalog().unwrap(), Calendar::default())
        .unwrap();
    w.populate_vehicle_sections(None, seed).unwrap();
    (w, route)
}

pub(super) fn accept(w: &mut World<'_>) {
    let issued = w.interact_npc(1, NpcAction::Accept).unwrap();
    assert_eq!(issued.received.len(), 2);
    for id in issued.received {
        assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
    }
    assert!(!w.quest_ready(1));
    assert!(w.interact_npc(1, report()).is_err());
}

pub(super) fn enter(w: &mut World<'static>, route: &[Area], i: usize) {
    let b = &route[i];
    let zone = RegionCoord::new(i as i32 + 1, 0).zone_id();
    let initial = w.zone_map(&zone).is_none().then(|| b.fresh(0).unwrap());
    w.enter_zone_at(&zone, initial, b.gate(Direction::West).unwrap())
        .unwrap();
    w.populate_residents(b.sections(0), b.seed).unwrap();
    w.populate_vehicle_sections(b.sections(0), b.seed).unwrap();
}

pub(super) fn approach_scene(w: &mut World<'static>, route: &[Area]) {
    enter(w, route, 0);
    let at = w.convoy_status().unwrap().corpse.unwrap();
    assert_eq!(at, Point { x: 14, y: 17 });
    assert!(w.interact_field_at(0).is_err());
    // Use the normal death and drop path, then follow the walking route.
    while !w.monsters().is_empty() {
        assert!(w.kill_monster(0));
    }
    let steps = w.walking_route(at).unwrap().steps;
    for direction in steps {
        w.apply(Action::Step(direction));
    }
    assert_eq!(w.player(), at);
    assert_eq!(w.convoy_status().unwrap().corpse, Some(at));
}

/// A v0.108 save keeps its one-stop prototype map. New assignments require
/// the original intercom and preserve a connected surface for all five seeds.
#[test]
fn convoy_routes_keep_the_old_field_and_reserve_actual_wrecks() {
    let d = data();
    let jobs = d.data.community_catalog().unwrap();
    let old = jobs
        .with_mission_encounters(PREVIOUS, None, d.data, d.maps, 42)
        .unwrap()
        .0;
    assert_eq!(
        Building::mission_route(d.data, d.maps, &old, PREVIOUS, 42)
            .unwrap()
            .len(),
        1
    );
    assert!(jobs
        .with_mission_encounters(JOB, None, d.data, d.maps, 42)
        .is_err());
    assert!(jobs
        .with_robofac_convoy(JOB, Some("evac_broker"), d.data, d.maps, 42)
        .is_err());
    for seed in [0, 1, 42, 73, u64::MAX] {
        let (mut w, route) = setup(seed, 0);
        assert_eq!((&*route[0].id, &*route[1].id), ("road_ew", "hub_01"));
        assert_eq!(route[1].sections(0).unwrap().len(), 8);
        assert!(!route[0].available(&w));
        accept(&mut w);
        assert!(route[0].available(&w));
        enter(&mut w, &route, 0);
        let mut wrecks = Vec::new();
        for v in w.vehicles() {
            assert_eq!(v.battery_j, 0);
            assert!(v.parts.iter().all(|p| p.charges == 0));
            assert!(!w.monsters().iter().any(|m| v.occupies(m.position)));
            wrecks.push((v.prototype.as_str(), v.origin.x, v.origin.y));
        }
        assert_eq!(
            wrecks,
            [("humvee", 18, 15), ("humvee", 16, 4), ("aapc-mg", 10, 10)]
        );
        assert!(w
            .monsters()
            .iter()
            .any(|m| m.kind.id() == "mon_zombie_armored"));
        let shells = w
            .instances()
            .filter(|it| w.item_id(it.kind) == "223_casing")
            .count();
        assert!((20..=60).contains(&shells), "{seed}: {shells}");
        assert_eq!(
            w.map()
                .at(Point { x: 2, y: 2 })
                .unwrap()
                .furniture
                .unwrap()
                .id,
            "f_wreckage"
        );
    }
}

/// A dexterity of 35 brings the recording down to the 30 minutes that BN
/// always charges. Stop after ten of them and reload, because the recording
/// keeps the dexterity. A game before the common limit of 100 refuses 21.
#[test]
fn convoy_recording_keeps_a_dexterity_above_twenty() {
    for (dexterity, moves) in [(35, 30 * 6000), (8, 170 * 6000)] {
        let (mut initial, route) = setup(42, 0);
        if dexterity > 20 {
            initial.enable_wave(crate::Wave::CURRENT).unwrap();
        }
        initial.survivor.as_mut().unwrap().dexterity = dexterity;
        let mut w = initial.clone();
        accept(&mut w);
        approach_scene(&mut w, &route);
        assert_eq!(w.convoy_status().unwrap().moves, moves);
        w.interact_field_at(0).unwrap();
        restore(&w, &route[0], &initial);
        let mut saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let recorded = &mut saved["community"]["convoy"]["recording"]["dexterity"];
        assert_eq!(*recorded, dexterity);
        *recorded = json!(21);
        let result = initial
            .clone()
            .restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| {
                route[0].fresh(0)
            });
        assert_eq!(result.is_ok(), dexterity > 20);
    }
}

/// A second data card may be selected. Save after ten minutes, reject a
/// forged download and turn in only the selected card and original kit.
#[test]
fn convoy_resume_and_return_the_selected_card_once() {
    let (initial, route) = setup(42, 0);
    let mut w = initial.clone();
    accept(&mut w);
    let spare = w
        .place_single_by_id(Point { x: 1, y: 1 }, "data_card")
        .unwrap();
    assert!(matches!(
        w.apply(Action::Pickup(spare)),
        Outcome::PickedUp(_)
    ));
    approach_scene(&mut w, &route);
    let status = w.convoy_status().unwrap();
    let (kit, issued) = (status.kit, status.issued_card);
    assert_eq!(status.cards, [issued, spare]);
    assert_eq!(status.moves, 170 * 6000);
    let before = w.elapsed_moves();
    assert!(w.interact_field_at(2).is_err());
    assert_eq!(w.elapsed_moves(), before);
    w.interact_field_at(1).unwrap();
    assert_eq!(w.elapsed_moves() - before, 60_000);
    let view = w.convoy_status().unwrap();
    assert_eq!(view.card, Some(spare));
    assert_eq!(view.remaining, 160 * 6000);
    assert!(view.download.is_none());
    let mut modified = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    modified["community"]["convoy"]["recording"]["download"] =
        json!({"drive":spare,"file":"mind_scan_robofac"});
    let corrupt: WorldSnapshot = serde_json::from_value(modified).unwrap();
    assert!(initial
        .clone()
        .restore_snapshot(&corrupt, |_| route[0].fresh(0))
        .is_err());
    let mut wrong = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    wrong["community"]["convoy"]["issued_card"] = json!(spare);
    let forged: WorldSnapshot = serde_json::from_value(wrong).unwrap();
    assert!(initial
        .clone()
        .restore_snapshot(&forged, |_| route[0].fresh(0))
        .is_err());
    let mut resumed = restore(&w, &route[0], &initial);
    for game in [&mut w, &mut resumed] {
        for _ in 0..16 {
            game.interact_field_at(0).unwrap();
        }
        assert_eq!(game.elapsed_moves() - before, 1_020_000);
        assert!(game.quest_ready(1));
        assert!(game.interact_field_at(0).is_err());
        let state = game.convoy_status().unwrap();
        assert_eq!(state.download.unwrap().drive, spare);
        assert_eq!(state.download.unwrap().file, "mind_scan_robofac");
        let drop = game.player();
        assert!(matches!(
            game.apply(Action::Drop {
                id: spare,
                count: 1,
                position: drop
            }),
            Outcome::Dropped(_)
        ));
        let after_drop = game.elapsed_moves();
        assert!(!game.quest_ready(1));
        assert!(game.interact_field_at(0).is_err());
        let misplaced = game.convoy_status().unwrap();
        assert_eq!(misplaced.download.unwrap().drive, spare);
        assert_eq!(misplaced.cards, [issued]);
        assert_eq!(game.elapsed_moves(), after_drop);
        assert!(matches!(
            game.apply(Action::Pickup(spare)),
            Outcome::PickedUp(_)
        ));
        assert!(!game
            .instances()
            .any(|i| game.item_id(i.kind) == "mind_scan_robofac"));
        game.enter_zone("valley", None).unwrap();
        game.populate_residents(None, 42).unwrap();
        let p = Point { x: 1, y: 1 };
        assert!(matches!(
            game.apply(Action::Drop {
                id: spare,
                count: 1,
                position: p
            }),
            Outcome::Dropped(_)
        ));
        assert!(!game.quest_ready(1));
        assert!(game.interact_npc(1, report()).is_err());
        assert!(matches!(
            game.apply(Action::Pickup(spare)),
            Outcome::PickedUp(_)
        ));
        let done = game.interact_npc(1, report()).unwrap();
        assert_eq!(done.completed.as_deref(), Some(JOB));
        assert_eq!(done.credit, 1000);
        assert_eq!(game.npc_quest(1).unwrap().id, "MISSION_ROBOFAC_INTERCOM_3");
        assert!(game.instance(kit).is_none() && game.instance(spare).is_none());
        assert!(game.instance(issued).is_some());
        assert_eq!(
            game.instances()
                .filter(|i| game.item_id(i.kind) == "RobofacCoin")
                .count(),
            2
        );
        assert!(game.interact_npc(1, report()).is_err());
    }
    assert_eq!(
        serde_json::to_vec(&w.snapshot().unwrap()).unwrap(),
        serde_json::to_vec(&resumed.snapshot().unwrap()).unwrap()
    );
    assert!(
        restore(&w, &route[0], &initial)
            .convoy_status()
            .unwrap()
            .reported
    );
}

/// Experienced survivors still need thirty minutes. A missing kit prevents
/// both progress and payment even when a valid recorded card is present.
#[test]
fn convoy_minimum_duration_and_missing_kit() {
    let (mut w, route) = setup(1, 10);
    accept(&mut w);
    approach_scene(&mut w, &route);
    let status = w.convoy_status().unwrap();
    let kit = status.kit;
    assert_eq!(status.moves, 180_000);
    for _ in 0..3 {
        w.interact_field_at(0).unwrap();
    }
    assert!(w.quest_ready(1));
    w.enter_zone("valley", None).unwrap();
    w.populate_residents(None, 1).unwrap();
    assert!(matches!(
        w.apply(Action::Drop {
            id: kit,
            count: 1,
            position: Point { x: 1, y: 1 }
        }),
        Outcome::Dropped(_)
    ));
    assert!(!w.quest_ready(1));
    let before = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    assert!(w.interact_npc(1, report()).is_err());
    assert_eq!(serde_json::to_vec(&w.snapshot().unwrap()).unwrap(), before);
}

/// A recorded card that lies in a box is misplaced and not destroyed. The
/// finished recording stays with it over a reload, so no other card can be
/// recorded, and the card is ready again when it is taken out.
#[test]
fn a_recorded_card_in_a_box_keeps_its_recording() {
    let (mut initial, route) = setup(42, 0);
    initial.enable_wave(crate::Wave::CURRENT).unwrap();
    let mut w = initial.clone();
    accept(&mut w);
    approach_scene(&mut w, &route);
    // Each call records at most one segment.
    while w.convoy_status().unwrap().download.is_none() {
        w.interact_field_at(0).unwrap();
    }
    let status = w.convoy_status().unwrap();
    let card = status.card.unwrap();
    assert!(status.ready && status.download.is_some());
    let beside = w
        .player()
        .neighbor(crate::Direction::East)
        .expect("free square");
    let spare = w.place_single_by_id(beside, "data_card").unwrap();
    w.apply(Action::Pickup(spare));
    let small = w.place_single_by_id(beside, "box_small").unwrap();
    w.put_in(card, small).unwrap();
    let mut w = restore(&w, &route[0], &initial);
    let misplaced = w.convoy_status().unwrap();
    assert_eq!((misplaced.card, misplaced.remaining), (Some(card), 0));
    assert!(misplaced.download.is_some() && !misplaced.ready);
    assert!(misplaced.cards.contains(&spare) && !misplaced.cards.contains(&card));
    assert!(w.interact_field_at(0).is_err());
    w.take_out(card).unwrap();
    assert!(w.convoy_status().unwrap().ready);
}

pub(super) fn resume_trip(
    w: &World<'_>,
    route: &[Area],
    initial: &World<'static>,
) -> World<'static> {
    let mut next = initial.clone();
    let snap = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    next.restore_snapshot(&serde_json::from_slice(&snap).unwrap(), |zone| {
        let index = (0..route.len())
            .find(|i| RegionCoord::new(*i as i32 + 1, 0).zone_id() == zone)
            .unwrap();
        route[index].fresh(0)
    })
    .unwrap();
    assert_eq!(serde_json::to_vec(&next.snapshot().unwrap()).unwrap(), snap);
    next
}

fn camp_carpet(w: &World<'_>) -> bool {
    let map = w.zone_map(&RegionCoord::new(2, 0).zone_id()).unwrap();
    let s = map
        .floor_sections
        .iter()
        .find(|s| s.map == "robofachq_surface_b0")
        .unwrap();
    let at = s.translate(Point { x: 8, y: 2 }).unwrap();
    map.at(at).unwrap().terrain.id == "t_carpet_yellow"
}

/// A first visit before or after the hand-in must produce the same camp.
/// Reload while the surface is parked and check the original stock and
/// resident numbers after leaving the camp and coming back a second time.
#[test]
fn convoy_camp_survives_early_visits_and_does_not_restock() {
    for early in [true, false] {
        let (initial, route) = setup(42, 10);
        let mut w = initial.clone();
        accept(&mut w);
        approach_scene(&mut w, &route);
        for _ in 0..3 {
            w.interact_field_at(0).unwrap();
        }
        if early {
            enter(&mut w, &route, 1);
            assert!(!camp_carpet(&w));
            assert!(w.factory_camp().is_none());
            w = resume_trip(&w, &route, &initial);
        }
        w.enter_zone("valley", None).unwrap();
        w.populate_residents(None, 42).unwrap();
        w.interact_npc(1, report()).unwrap();
        if early {
            assert!(camp_carpet(&w));
        }
        assert!(w.factory_camp().is_none());
        w = resume_trip(&w, &route, &initial);
        enter(&mut w, &route, 1);
        assert!(camp_carpet(&w));
        let camp = w.factory_camp().unwrap().clone();
        assert!(camp.stock_piles >= 3);
        let mut names = camp
            .residents
            .iter()
            .map(|&id| w.npc(id).unwrap().template.as_str())
            .collect::<Vec<_>>();
        names.sort_unstable();
        assert_eq!(
            names,
            ["guard", "guard", "roabofac_free_merchant", "robofac_merc_1"]
        );
        let original = w.instances().map(|it| it.id).collect::<Vec<_>>();
        w = resume_trip(&w, &route, &initial);
        enter(&mut w, &route, 0);
        assert_eq!(w.vehicles().count(), 3);
        w = resume_trip(&w, &route, &initial);
        enter(&mut w, &route, 1);
        assert_eq!(camp.residents, w.factory_camp().unwrap().residents);
        assert_eq!(original, w.instances().map(|it| it.id).collect::<Vec<_>>());
        let mut raw = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        raw["community"]["factory"]["residents"][0] = json!(1);
        let bad: WorldSnapshot = serde_json::from_value(raw).unwrap();
        assert!(initial
            .clone()
            .restore_snapshot(&bad, |zone| route
                [usize::from(zone != Building::REGION.zone_id())]
            .fresh(0))
            .is_err());
    }
}

/// The convoy is placed by the zone itself and is also noted by its nested map. With the new
/// rule the notes must not place the three wrecks a second time, nor join them into one.
#[test]
fn convoy_vehicles_are_not_placed_again_from_their_notes() {
    let (mut w, route) = setup(42, 0);
    w.enable_wave(crate::Wave::CURRENT).unwrap();
    accept(&mut w);
    enter(&mut w, &route, 0);
    let noted = w
        .annotated_map()
        .unwrap()
        .annotations()
        .filter(|a| {
            matches!(&a.note, crate::annotations::Note::Vehicle(v)
                if v.source == crate::annotations::VehicleSource::Nested)
        })
        .count();
    assert_eq!(noted, 3);
    let zone = w.active_zone().to_owned();
    let here: Vec<_> = w.vehicles().filter(|v| v.zone == zone).collect();
    assert_eq!(here.len(), 3);
    assert!(here.iter().all(|v| !v.is_wreck()));
}

/// The kit itself does the recording, as BN's `MIND_SPLICER` does. Why: the
/// field prompt was the only way, and using the kit did nothing. How: use it
/// away from the casualty, which refuses and takes no time, then on it with
/// the second card. The work ends with one use and that card can be returned.
#[test]
fn the_kit_copies_the_memory_in_one_use() {
    let (mut initial, route) = setup(42, 0);
    initial.enable_wave(crate::Wave::CURRENT).unwrap();
    let mut w = initial.clone();
    accept(&mut w);
    let kit = w.convoy_status().unwrap().kit;
    let refusal = |w: &World<'_>| {
        let uses = w.item_uses();
        let row = uses.iter().find(|it| it.item == kit).unwrap();
        assert_eq!(row.label, "Extract data from memory banks");
        row.denial.clone()
    };
    assert_eq!(refusal(&w), Some(UseDenial::NothingHere));
    let beside = Point { x: 1, y: 1 };
    let spare = w.place_single_by_id(beside, "data_card").unwrap();
    w.apply(Action::Pickup(spare));
    let before = w.elapsed_moves();
    assert!(w.splice_mind(kit, spare).is_err());
    assert_eq!(w.elapsed_moves(), before);
    approach_scene(&mut w, &route);
    assert_eq!(refusal(&w), None);
    let start = w.elapsed_moves();
    assert!(w.splice_mind(kit, spare).unwrap());
    assert_eq!(w.elapsed_moves() - start, 170 * 6000);
    let status = w.convoy_status().unwrap();
    assert!(status.ready);
    assert_eq!(status.download.unwrap().drive, spare);
    assert_eq!(refusal(&w), Some(UseDenial::NothingHere));
    restore(&w, &route[0], &initial);
}
