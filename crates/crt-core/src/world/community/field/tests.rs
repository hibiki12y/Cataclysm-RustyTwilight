//! Integration across BN map generation, resident actions, combat, zone
//! parking and the canonical actor snapshot. Only travel is shortened.

mod hub_vehicles;

use super::*;
use crate::{
    community::{CommunityCatalog, NpcAction},
    overmap::{Building, SiteCatalog},
    Action, Catalog, Direction, MapLibrary, MapSpec, Outcome, WorldSnapshot,
};
use serde_json::json;
use std::{path::Path, sync::OnceLock};

struct Data {
    data: &'static Catalog,
    maps: &'static MapLibrary,
    sites: SiteCatalog,
}

fn data() -> &'static Data {
    static DATA: OnceLock<Data> = OnceLock::new();
    DATA.get_or_init(|| {
        let (data, maps) = crate::catalog::checkout::checkout();
        let sites = data.site_catalog().unwrap();
        Data { data, maps, sites }
    })
}

fn base(rules: &CommunityCatalog, owner: &str) -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":[".....",".....","....."],"fill_ter":"t_floor"}))
            .unwrap();
    let mut world = World::new(spec.build(data().data).unwrap(), Point { x: 2, y: 1 }).unwrap();
    world.enable_lifecycle(42).unwrap();
    world.enable_community(rules).unwrap();
    world.spawn_npc(owner, Point { x: 3, y: 1 }).unwrap();
    world.populate_residents(None, 42).unwrap();
    world
}

fn report() -> NpcAction {
    NpcAction::Complete {
        skills: Default::default(),
    }
}

/// Choose a reply of the open conversation by its text.
fn answer(w: &mut World<'_>, id: u32, text: &str) -> crate::community::NpcReport {
    let view = w.conversation(id).expect("an open conversation");
    let index = view.replies.iter().position(|r| r.text == text);
    let index = index.unwrap_or_else(|| panic!("no {text:?} in {view:#?}"));
    w.interact_npc(id, NpcAction::Reply(index)).unwrap()
}

fn offers(w: &World<'_>, id: u32, text: &str) -> bool {
    let view = w.conversation(id).expect("an open conversation");
    view.replies
        .iter()
        .any(|r| r.text == text && r.locked.is_none())
}

fn trip(id: &str) -> (World<'static>, Building<'static>, World<'static>) {
    trip_with_rules(id, false)
}

fn trip_with_rules(id: &str, events: bool) -> (World<'static>, Building<'static>, World<'static>) {
    prepared_trip(id, events, |_| {})
}

fn prepared_trip(
    id: &str,
    events: bool,
    setup: impl FnOnce(&mut World<'static>),
) -> (World<'static>, Building<'static>, World<'static>) {
    let d = data();
    let (rules, owner) = d
        .data
        .community_catalog()
        .unwrap()
        .with_assignment(id, None)
        .unwrap();
    let building =
        Building::assignment(d.data, d.maps, &d.sites, &rules.missions()[id], 42).unwrap();
    let mut start = base(&rules, &owner);
    if events {
        start.enable_mission_events(None).unwrap();
    }
    setup(&mut start);
    let mut world = start.clone();
    let supply = world.interact_npc(1, NpcAction::Accept).unwrap();
    assert!(world.interact_npc(1, report()).is_err());
    for item in supply.received {
        assert!(matches!(
            world.apply(Action::Pickup(item)),
            Outcome::PickedUp(_)
        ));
    }
    world
        .enter_zone_at(
            "east",
            Some(building.fresh(0).unwrap()),
            building.gate(Direction::West).unwrap(),
        )
        .unwrap();
    world.populate_residents(building.sections(0), 42).unwrap();
    (world, building, start)
}

fn restore(
    world: &World<'_>,
    building: &Building<'static>,
    initial: &World<'static>,
) -> World<'static> {
    let state = serde_json::to_vec(&world.snapshot().unwrap()).unwrap();
    let mut copy = initial.clone();
    copy.restore_snapshot(
        &serde_json::from_slice::<WorldSnapshot>(&state).unwrap(),
        |_| building.fresh(0),
    )
    .unwrap();
    assert_eq!(
        serde_json::to_vec(&copy.snapshot().unwrap()).unwrap(),
        state
    );
    copy
}

/// Follow the live route and use ordinary bump combat for hostile targets.
/// A recruit or issuer must come within reach before a physical exchange.
fn walk_to_resident(w: &mut World<'_>, id: u32) {
    for _ in 0..165 {
        let n = w.npc(id).unwrap();
        if !n.alive() || (!n.hostile && w.npc_in_reach(n)) {
            return;
        }
        let route = if n.hostile {
            w.walking_route(n.position)
        } else {
            Direction::ALL
                .into_iter()
                .filter_map(|d| n.position.neighbor(d))
                .filter_map(|p| w.walking_route_avoiding(p, Some(n.position)))
                .min_by_key(|r| r.moves)
        }
        .expect("reachable mission resident");
        w.apply(Action::Step(route.steps[0]));
        assert!(w.hp() > 0);
    }
    panic!("resident {id} remained out of reach");
}

fn approach(w: &mut World<'_>, at: Point) {
    w.player = Direction::ALL
        .into_iter()
        .filter_map(|d| at.neighbor(d))
        .find(|&p| w.npc_square_free(p) || p == w.player)
        .expect("reachable target");
}

fn hunt(w: &mut World<'_>, all: bool) {
    let site = w.map.assignment.clone().unwrap();
    if let Some(other) = w
        .zombies
        .iter()
        .position(|m| !site.targets.contains(&m.spawn_index))
    {
        assert!(w.kill_monster(other));
        assert!(!w.quest_ready(1));
    }
    for &slot in &site.targets {
        let index = w
            .zombies
            .iter()
            .position(|m| m.spawn_index == slot)
            .unwrap();
        assert!(w.kill_monster(index));
        if !all {
            break;
        }
        if Some(&slot) != site.targets.last() {
            assert!(!w.quest_ready(1));
        }
    }
}

fn solve(w: &mut World<'_>) {
    let site = w.map.assignment.clone().unwrap();
    let (_, task) = w.active_field().unwrap();
    match task.action.clone() {
        Objective::Hunt { all, .. } => hunt(w, all),
        Objective::Safety => {
            assert!(!w.quest_ready(1));
            approach(w, site.at);
            w.apply(Action::Wait);
        }
        Objective::Terminal { .. } => {
            assert!(w.interact_field_at(0).is_err());
            approach(w, site.at);
            w.interact_field_at(0).unwrap();
            assert!(w.interact_field_at(0).is_err());
        }
        Objective::Rescue { .. } => {
            let at = w
                .zombies
                .iter()
                .find(|m| site.targets.contains(&m.spawn_index))
                .unwrap()
                .position;
            approach(w, at);
            let kills = w.kills;
            w.interact_field_at(0).unwrap();
            assert_eq!(w.kills, kills);
            assert!(w.interact_field_at(0).is_err());
        }
        Objective::Eliminate { .. } => {
            let Some(&FieldProgress::Eliminate { npc, .. }) = w.field_progress(1) else {
                panic!()
            };
            let at = w.npc(npc).unwrap().position;
            approach(w, at);
            if !w.npc(npc).unwrap().hostile {
                w.interact_field_at(0).unwrap();
                assert!(w.npc(npc).unwrap().hostile);
            }
            for _ in 0..200 {
                if !w.npc(npc).unwrap().alive() {
                    break;
                }
                w.strike_npc(w.npc(npc).unwrap().position, &mut 0);
            }
        }
        Objective::Dialogue { required, .. } => {
            let Some(FieldProgress::Dialogue { residents, .. }) = w.field_progress(1).cloned()
            else {
                panic!()
            };
            for npc in residents.into_iter().take(usize::from(required)) {
                assert!(!w.quest_ready(1));
                approach(w, w.npc(npc).unwrap().position);
                w.interact_npc(npc, NpcAction::Talk).unwrap();
                assert!(w.interact_npc(npc, NpcAction::Talk).is_err());
            }
        }
    }
}

/// Solve all 26 real assignments, reopen the parked area and give the
/// original resident exactly one completion and the advertised credit.
#[test]
fn all_assignments_progress_resume_and_pay_once() {
    let catalog = data().data.community_catalog().unwrap();
    let mut count = 0;
    for quest in catalog
        .missions()
        .values()
        .filter(|q| matches!(q.goal, Goal::Assignment(_)))
    {
        let id = &quest.id;
        eprintln!("exercising {id}");
        let (mut w, b, initial) = trip(id);
        solve(&mut w);
        assert!(w.quest_ready(1), "{id}");
        let mut w = restore(&w, &b, &initial);
        w.enter_zone("valley", None).unwrap();
        w.populate_residents(None, 42).unwrap();
        let mut w = restore(&w, &b, &initial);
        let r = w.interact_npc(1, report()).unwrap();
        assert_eq!(r.completed.as_ref(), Some(id));
        assert_eq!(r.credit, quest.value);
        let mut w = restore(&w, &b, &initial);
        assert!(w.interact_npc(1, report()).is_err());
        assert_eq!(w.npc(1).unwrap().credit, quest.value);
        count += 1;
    }
    assert_eq!(count, 26);
}

/// Rescue a fed and saddled dog. The original tack must remain available
/// after the quest removes the animal and the player reloads the map.
#[test]
fn animal_care_rescue_keeps_the_original_tack_at_the_capture_site() {
    use crate::{character::CharacterProfile, Calendar, Survivor};
    let (mut w, building, initial) = prepared_trip("MISSION_RESCUE_DOG", false, |w| {
        let survivor = Survivor::new(data().data);
        w.set_survivor(survivor).unwrap();
        let mut profile = CharacterProfile::valley(survivor, 0);
        profile.skills.insert("survival".into(), 1);
        w.enable_training(&profile).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_needs().unwrap();
        w.enable_mobility(0).unwrap();
        w.enable_environment(Calendar::default(), 42).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_hazard_fields().unwrap();
        w.enable_web_fields().unwrap();
        w.enable_animal_mounts(175).unwrap();
        w.enable_animal_care().unwrap();
    });
    let slot = w.map.assignment.as_ref().unwrap().targets[0];
    let at = w
        .monsters()
        .iter()
        .find(|m| m.spawn_index == slot)
        .unwrap()
        .position;
    approach(&mut w, at);
    let dir = Direction::ALL
        .into_iter()
        .find(|&d| w.player().neighbor(d) == Some(at))
        .unwrap();
    let food = w.place_single_by_id(at, "dogfood").unwrap();
    let tack = w.place_single_by_id(at, "horse_tack").unwrap();
    for id in [food, tack] {
        assert!(matches!(w.pickup(id), Outcome::PickedUp(_)));
    }
    w.feed_animal(dir).unwrap();
    w.toggle_animal_tack(dir).unwrap();
    assert!(w.cargo_item(tack).is_some());
    w.interact_field_at(0).unwrap();
    let restored = restore(&w, &building, &initial);
    assert_eq!(restored.rescued_slot("east"), Some(slot));
    assert!(restored.cargo_item(tack).is_none());
    assert_eq!(restored.instance(tack).unwrap().position, Some(at));
}

/// Losing the assigned dog leaves a dead actor, not captured cargo, and
/// the failed rescue cannot be revived by reopening the checkpoint.
#[test]
fn animal_death_fails_without_creating_a_capture() {
    let (mut w, b, initial) = trip("MISSION_RESCUE_DOG");
    let slot = w.map.assignment.as_ref().unwrap().targets[0];
    let index = w
        .zombies
        .iter()
        .position(|m| m.spawn_index == slot)
        .unwrap();
    assert!(w.kill_monster(index));
    let w = restore(&w, &b, &initial);
    assert_eq!(
        w.npc(1).unwrap().quest.as_ref().unwrap().status,
        QuestStatus::Failed
    );
    assert!(w.rescued_slot("east").is_none());
}

/// What: fresh-campaign Claire cat rescue (`MISSION_ISHERWOOD_CLAIRE_3`) stows
/// the captured cat inside the physical `chicken_cage`, blocks releasing it
/// prematurely, requires carrying the cage to report, and preserves pre-gate
/// behavior on `0.262.0` (#332).
/// Why: `perform_field` previously deleted the cat and accepted the report
/// even after the cage was dropped at the cabin.
/// How: capture a cat under `Wave::CURRENT`, drop the cage, reload and check
/// `mission_ready`/report refusal, pick up the cage, reload, report once, and
/// compare against `Wave::of_release("0.262.0")`.
#[test]
fn rescue_cat_requires_carrying_occupied_cage_to_claire() {
    let setup = |wave: crate::Wave| {
        prepared_trip("MISSION_ISHERWOOD_CLAIRE_3", false, |w| {
            w.enable_wave(wave).unwrap();
            w.set_survivor(crate::Survivor::new(data().data)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_monster_tactics().unwrap();
            w.enable_advanced_tactics().unwrap();
        })
    };

    // Pre-gate 0.262.0 keeps legacy behavior (cat not stowed in carrier).
    let (mut old, old_b, old_init) = setup(crate::Wave::of_release("0.262.0").unwrap());
    let old_slot = old.map.assignment.as_ref().unwrap().targets[0];
    let old_at = old
        .monsters()
        .iter()
        .find(|m| m.spawn_index == old_slot)
        .unwrap()
        .position;
    approach(&mut old, old_at);
    let old_cage = old
        .instances()
        .find(|i| old.item_id(i.kind) == "chicken_cage" && i.position.is_none())
        .unwrap()
        .id;
    old.interact_field_at(0).unwrap();
    assert!(old.carried_creature(old_cage).is_none());
    let _ = restore(&old, &old_b, &old_init);

    // Current wave stows the cat in the cage and requires bringing it back.
    let (mut w, b, initial) = setup(crate::Wave::CURRENT);
    let slot = w.map.assignment.as_ref().unwrap().targets[0];
    let at = w
        .monsters()
        .iter()
        .find(|m| m.spawn_index == slot)
        .unwrap()
        .position;
    approach(&mut w, at);
    let cage = w
        .instances()
        .find(|i| w.item_id(i.kind) == "chicken_cage" && i.position.is_none())
        .unwrap()
        .id;
    let empty_mg = w.dimensions(w.instance(cage).unwrap()).0;
    w.interact_field_at(0).unwrap();
    assert!(w.carried_creature(cage).is_some());
    assert!(w.dimensions(w.instance(cage).unwrap()).0 > empty_mg);
    assert_eq!(
        w.carrier_targets(cage),
        Err(crate::CarrierDenial::QuestCage)
    );
    assert!(!w.release_before_breaking(cage));

    // Drop the cage and verify hand-in is refused after reload.
    let drop_at = w.player();
    assert!(matches!(w.drop_item(cage, 1, drop_at), Outcome::Dropped(_)));
    let mut dropped = restore(&w, &b, &initial);
    assert!(!dropped.release_before_breaking(cage));
    assert!(dropped.carried_creature(cage).is_some());
    dropped = restore(&dropped, &b, &initial);
    let (zone, progress, task) = {
        let q = dropped.npc(1).unwrap().quest.as_ref().unwrap();
        let QuestEvidence::Field { zone, progress } = q.evidence.as_ref().unwrap() else {
            panic!("missing field evidence");
        };
        let Goal::Assignment(task) = &dropped
            .community
            .as_ref()
            .unwrap()
            .data
            .missions()
            .get(&q.id)
            .unwrap()
            .goal
        else {
            panic!("missing assignment");
        };
        (zone.clone(), progress.clone(), task.clone())
    };
    assert!(!dropped.field_ready(&task, &zone, &progress));
    assert!(dropped.finish_field(1).is_err());

    // Retrieve the cage, verify hand-in succeeds once and leaves empty cage.
    assert!(matches!(dropped.pickup(cage), Outcome::PickedUp(_)));
    let mut retrieved = restore(&dropped, &b, &initial);
    assert!(retrieved.field_ready(&task, &zone, &progress));
    retrieved.finish_field(1).unwrap();
    assert!(retrieved.carried_creature(cage).is_none());
    assert_eq!(
        retrieved.dimensions(retrieved.instance(cage).unwrap()).0,
        empty_mg
    );
}

/// A field, a burn or the blast of another monster kills without credit for
/// the survivor. The mission target is dead all the same, so the job must be
/// ready, load again and pay once, while the kill count stays at zero.
#[test]
fn a_target_that_nobody_killed_still_finishes_the_hunt() {
    let (mut w, b, initial) = prepared_trip("MISSION_KILL_ZOMBIE_MOM", false, |w| {
        w.enable_death_effects().unwrap();
        w.enable_death_spawns().unwrap();
        w.enable_death_blasts().unwrap();
    });
    let slot = w.map.assignment.as_ref().unwrap().targets[0];
    let index = w.monster_index(slot).unwrap();
    let credit = crate::world::death::KillCredit::Other;
    assert_eq!(
        w.apply_monster_hit(index, u32::MAX, credit),
        Outcome::Killed
    );
    let w = restore(&w, &b, &initial);
    assert_eq!(w.kills(), 0);
    assert!(w.quest_ready(1));
}

/// Saving an unrelated dead creature, an unmarked bandit or a made-up
/// dialogue promise must fail before changing the recipient world.
#[test]
fn forged_target_or_contact_cannot_replace_the_actual_one() {
    for id in [
        "MISSION_KILL_ZOMBIE_MOM",
        "MISSION_FREE_MERCHANTS_EVAC_2",
        "MISSION_REFUGEE_Boris_CLEANUP",
        "MISSION_GET_SOFTWARE",
        "MISSION_RESCUE_DOG",
    ] {
        let (mut w, b, mut initial) = trip(id);
        if matches!(
            id,
            "MISSION_KILL_ZOMBIE_MOM" | "MISSION_GET_SOFTWARE" | "MISSION_RESCUE_DOG"
        ) {
            solve(&mut w);
        }
        let other = w
            .npcs()
            .find(|n| n.template == "bandit" && n.field_role.is_none())
            .map(|n| n.id);
        let mut bad = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let p = &mut bad["community"]["npcs"][0]["quest"]["evidence"]["field"]["progress"];
        match id {
            "MISSION_KILL_ZOMBIE_MOM" => p["hunt"]["slain"] = json!([99999]),
            "MISSION_FREE_MERCHANTS_EVAC_2" => p["eliminate"]["npc"] = json!(other.unwrap()),
            "MISSION_REFUGEE_Boris_CLEANUP" => p["dialogue"]["agreed"] = json!([1]),
            "MISSION_GET_SOFTWARE" => p["terminal"]["download"]["file"] = json!("software_math"),
            _ => p["rescue"]["slot"] = json!(99999),
        }
        let before = serde_json::to_vec(&initial.snapshot().unwrap()).unwrap();
        assert!(
            initial
                .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| b.fresh(0))
                .is_err(),
            "{id}"
        );
        assert_eq!(
            serde_json::to_vec(&initial.snapshot().unwrap()).unwrap(),
            before
        );
    }
}

/// Only the physical drive written by the terminal is a valid hand-in.
/// Dropping that unit removes readiness even if another empty USB is held.
#[test]
fn a_second_blank_drive_does_not_contain_the_download() {
    let (mut w, b, initial) = trip("MISSION_GET_SOFTWARE");
    solve(&mut w);
    let Some(FieldProgress::Terminal {
        download: Some(file),
    }) = w.field_progress(1).cloned()
    else {
        panic!()
    };
    let other = w.near_free(w.player, 1).unwrap();
    let blank = w.place_single_by_id(other, "usb_drive").unwrap();
    assert!(matches!(
        w.apply(Action::Pickup(blank)),
        Outcome::PickedUp(_)
    ));
    assert!(w.quest_ready(1));
    assert!(matches!(
        w.apply(Action::Drop {
            id: file.drive,
            count: 1,
            position: w.player
        }),
        Outcome::Dropped(_)
    ));
    let mut w = restore(&w, &b, &initial);
    assert!(!w.quest_ready(1));
    assert!(matches!(
        w.apply(Action::Pickup(file.drive)),
        Outcome::PickedUp(_)
    ));
    assert!(w.quest_ready(1));
}

/// Put the carried `drive` alone on a scanner beside the survivor and let BN's
/// data error of a failed hack strike. The floor is a scanner only meanwhile.
fn destroy_on_scanner(w: &mut World<'_>, drive: u64) -> crate::SampleError {
    let pad = Direction::ALL
        .into_iter()
        .filter_map(|d| w.player.neighbor(d))
        .find(|&p| w.npc_square_free(p) && w.items_at(p).is_empty())
        .expect("an empty square");
    let outcome = w.apply(Action::Drop {
        id: drive,
        count: 1,
        position: pad,
    });
    assert!(matches!(outcome, Outcome::Dropped(_)), "{outcome:?}");
    let floor = w.map().at(pad).unwrap();
    let mut scanner = floor;
    scanner.terrain = w.map().catalog().terrain("t_floor_blue").unwrap();
    w.map.rebuild_tile(pad, scanner);
    let found = w.destroy_data().unwrap();
    w.map.rebuild_tile(pad, floor);
    found
}

/// BN lets the survivor download again after a drive is destroyed. Let a data
/// error destroy the drive, save, and take the software on a second drive.
#[test]
fn a_destroyed_download_can_be_made_again() {
    let (mut w, b, initial) = trip("MISSION_GET_SOFTWARE");
    solve(&mut w);
    let Some(FieldProgress::Terminal {
        download: Some(file),
    }) = w.field_progress(1).cloned()
    else {
        panic!()
    };
    assert!(w.has_recording(file.drive));
    let found = destroy_on_scanner(&mut w, file.drive);
    assert_eq!(found, crate::SampleError::Destroyed);
    assert!(w.instance(file.drive).is_none());
    let mut w = restore(&w, &b, &initial);
    assert!(!w.quest_ready(1));
    let other = w.near_free(w.player, 1).unwrap();
    let blank = w.place_single_by_id(other, "usb_drive").unwrap();
    assert!(!w.has_recording(blank));
    assert!(matches!(
        w.apply(Action::Pickup(blank)),
        Outcome::PickedUp(_)
    ));
    w.interact_field_at(0).unwrap();
    assert!(w.has_recording(blank));
    assert!(restore(&w, &b, &initial).quest_ready(1));
}

/// A BN parcel job keeps its file in an imported tag or in the record of its
/// download. A report empties only the drive that was handed in: a second copy
/// still breaks. A destroyed download can be taken again.
#[test]
fn a_parcel_file_is_on_its_drive_until_that_drive_is_handed_in() {
    let (mut w, _, _) = trip("MISSION_GET_SOFTWARE");
    let drives = [(); 3].map(|_| {
        let at = w.near_free(w.player, 1).unwrap();
        let id = w.place_single_by_id(at, "usb_drive").unwrap();
        assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
        id
    });
    let [handed, copy, downloaded] = drives;
    let kind = w.instance(handed).unwrap().kind;
    for drive in [handed, copy] {
        w.items.native_tags.insert(drive, vec![(7, kind, kind)]);
    }
    w.record_parcel(7, None, &[handed]);
    w.record_parcel(8, Some(downloaded), &[]);
    assert!(!w.has_recording(handed));
    assert_eq!(
        destroy_on_scanner(&mut w, copy),
        crate::SampleError::Destroyed
    );
    assert!(w.has_recording(downloaded));
    assert_eq!(
        destroy_on_scanner(&mut w, downloaded),
        crate::SampleError::Destroyed
    );
    assert!(!w.has_recording(downloaded));
}

/// Check each real field contact. No one can agree from a parked zone.
/// The original giver applies the reward counters only after a report.
#[test]
fn mission_events_require_bound_contacts_and_keep_reported_flags() {
    const HAPPINESS: &str = "npctalk_var_counter_refugee_center_refugee_happiness";
    for (id, key, expected) in [
        (
            "MISSION_BEGGAR_2_PERMISSION",
            "npctalk_var_mission_Dave_Permission",
            "yes",
        ),
        (
            "MISSION_REFUGEE_Boris_CLEANUP",
            "npctalk_var_mission_cleanup_promises_Boris_mission_1",
            "5",
        ),
        (
            "MISSION_FREE_MERCHANTS_HUB_DELIVERY_1",
            "npctalk_var_dialogue_intercom_completed_free_merchants_hub_delivery_1",
            "yes",
        ),
    ] {
        let (mut w, b, initial) = trip_with_rules(id, true);
        let Some(FieldProgress::Dialogue { residents, .. }) = w.field_progress(1).cloned() else {
            panic!()
        };
        let contact = residents[0];
        assert!(w.quest_contact(contact));
        w.npc_mut(contact).zone = "valley".into();
        assert!(!w.quest_contact(contact));
        w.npc_mut(contact).zone = "east".into();
        solve(&mut w);
        assert!(w.quest_ready(1));
        let vars = w.mission_variables().unwrap();
        assert_eq!(vars.player[key], expected);
        assert!(!vars.player.contains_key(HAPPINESS));
        if expected == "5" {
            assert_eq!(vars.residents.len(), 5);
            for npc in &residents[..5] {
                assert_eq!(
                    vars.residents[npc]["npctalk_var_mission_Boris_mission_1_cleanup_asked"],
                    "yes"
                );
            }
        }
        let mut w = restore(&w, &b, &initial);
        w.enter_zone("valley", None).unwrap();
        w.populate_residents(None, 42).unwrap();
        w.interact_npc(1, report()).unwrap();
        let mut w = restore(&w, &b, &initial);
        let vars = &w.mission_variables().unwrap().player;
        match id {
            "MISSION_BEGGAR_2_PERMISSION" => {
                assert_eq!(vars[HAPPINESS], "1");
                assert_eq!(vars["npctalk_var_dave_castle_stage"], "1");
            }
            "MISSION_REFUGEE_Boris_CLEANUP" => {
                assert_eq!(vars[HAPPINESS], "3");
                assert_eq!(
                    w.npc_quest(1).unwrap().id,
                    "MISSION_REFUGEE_Boris_WORKSPACE"
                );
            }
            _ => assert!(!w.instances().any(|it| w.item_id(it.kind) == "fema_data")),
        }
        let before = w.mission_variables().unwrap().clone();
        assert!(w.interact_npc(1, report()).is_err());
        assert_eq!(w.mission_variables().unwrap(), &before);
    }
}

/// The radio quest assigns a return trip automatically. The escort must
/// wait for a real Hub section before releasing the player and granting favor.
#[test]
fn mission_events_radio_report_assigns_the_real_hub_and_releases_the_escort() {
    let (mut w, b, initial) = trip_with_rules("MISSION_ROBOFAC_MERC_1_RADIO", true);
    assert_eq!(w.npc(1).unwrap().duty, Duty::Follow);
    assert_eq!(
        w.mission_variables().unwrap().residents[&1]
            ["npctalk_var_general_robofac_merc_1_temporal_follower"],
        "yes"
    );
    solve(&mut w);
    let giver = w.npc(1).unwrap().position;
    approach(&mut w, giver);
    let now = w.elapsed_moves();
    w.interact_npc(1, report()).unwrap();
    let mut w = restore(&w, &b, &initial);
    let q = w.npc(1).unwrap().quest.as_ref().unwrap();
    assert_eq!(q.id, "MISSION_ROBOFAC_MERC_1_RETURN_TO_HUB");
    assert_eq!(q.status, QuestStatus::Active);
    assert_eq!(q.accepted_at, Some(now));
    assert!(w.interact_npc(1, NpcAction::Accept).is_err());
    assert!(w.interact_npc(1, report()).is_err());
    let d = data();
    let hub = Building::quest_section(d.data, d.maps, "robofachq_surface_entrance", 42).unwrap();
    w.enter_zone_at(
        "hub",
        Some(hub.fresh(0).unwrap()),
        hub.gate(Direction::West).unwrap(),
    )
    .unwrap();
    w.populate_residents(hub.sections(0), 42).unwrap();
    assert!(w.quest_ready(1));
    let at = w.npc(1).unwrap().position;
    approach(&mut w, at);
    w.interact_npc(1, report()).unwrap();
    assert_eq!(w.npc(1).unwrap().duty, Duty::Guard);
    let vars = w.mission_variables().unwrap();
    assert_eq!(
        vars.player["npctalk_var_favor_owed_to_u_robofac_merc_1_favor"],
        "1"
    );
    assert!(!vars.residents.contains_key(&1));
    let mut copy = initial;
    copy.restore_snapshot(&w.snapshot().unwrap(), |zone| match zone {
        "east" => b.fresh(0),
        "hub" => hub.fresh(0),
        _ => unreachable!(),
    })
    .unwrap();
    assert!(copy.interact_npc(1, report()).is_err());
    assert_eq!(copy.mission_variables(), Some(vars));
}

mod rewards;

mod sites;

mod encounters;

mod hub_elevator;
mod laboratory;
mod terminal;

mod ranch;

mod supply;

mod necropolis;

mod hospital;

mod convoy;

mod hub;

mod chains;
mod claims;

mod cage;
mod visits;

mod back_bay;

mod camp_upgrades;

mod farm;

mod land;

mod lumbermill;

mod ranch_works;

mod solar_array;

mod roof_permission;

mod identities;
mod start_sites;

/// A blast can destroy the drive with the downloaded file. The mission then
/// forgets the download, so that the console writes a new drive and the
/// mission can still be handed in, also after a save.
#[test]
fn a_destroyed_drive_can_be_downloaded_again() {
    let (mut w, b, initial) = trip("MISSION_GET_SOFTWARE");
    solve(&mut w);
    let Some(FieldProgress::Terminal {
        download: Some(file),
    }) = w.field_progress(1).cloned()
    else {
        panic!()
    };
    let drop = Action::Drop {
        id: file.drive,
        count: 1,
        position: w.player,
    };
    assert!(matches!(w.apply(drop), Outcome::Dropped(_)));
    let mut queue = Default::default();
    let mut rng = crate::random::Random(1);
    for _ in 0..50 {
        w.blast_items(w.player, 3000, w.elapsed_moves, &mut rng, &mut queue);
    }
    assert!(w.instance(file.drive).is_none());
    assert_eq!(w.field_progress(1), None);
    let mut w = restore(&w, &b, &initial);
    let other = w.near_free(w.player, 1).unwrap();
    let blank = w.place_single_by_id(other, "usb_drive").unwrap();
    assert!(matches!(
        w.apply(Action::Pickup(blank)),
        Outcome::PickedUp(_)
    ));
    // The survivor still stands at the console.
    w.interact_field_at(0).unwrap();
    assert!(w.quest_ready(1));
}

/// A blast can also destroy the drive of a mission that is already done. BN
/// changes nothing for a finished mission, so its record stays: the save check
/// refuses a delivery whose download is gone. An open mission forgets it.
#[test]
fn only_an_open_native_mission_forgets_a_destroyed_drive() {
    let (mut w, _, _) = trip("MISSION_GET_SOFTWARE");
    let log = json!([
        {"when": 0, "event": {"downloaded": {"at": [0, 0, 0], "drive": 5}}},
        {"when": 0, "event": {"delivered": [5]}}
    ]);
    for (status, kept) in [(QuestStatus::Completed, 2), (QuestStatus::Active, 1)] {
        let state = &mut w.community.as_mut().unwrap().state;
        let quest = state.npcs.iter_mut().flat_map(|n| n.quests_mut()).next();
        let quest = quest.unwrap();
        (quest.status, quest.native_uid) = (status, Some(7));
        let log = serde_json::from_value(log.clone()).unwrap();
        state.native_actions.insert(7, log);
        w.forget_destroyed_file(5);
        let state = &w.community.as_ref().unwrap().state;
        assert_eq!(state.native_actions[&7].len(), kept);
    }
}
