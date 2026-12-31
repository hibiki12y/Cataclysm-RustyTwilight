//! Exercise quest starts from the loaded BN records. Movement between
//! regions is shortened, but crossing, resident placement and restore are real.
use super::*;
use crate::community::Duty;

const OPENER: &str = "NPC_evac_shelter_survivor";

fn start(id: &str) -> (World<'static>, Vec<Building<'static>>) {
    let d = data();
    let (rules, owner) = d
        .data
        .community_catalog()
        .unwrap()
        .with_mission_sites(id, None, d.data, d.maps, 42)
        .unwrap_or_else(|error| panic!("{id}: {error}"));
    let route = Building::mission_route(d.data, d.maps, &rules, id, 42)
        .unwrap_or_else(|error| panic!("{id}: {error:#}"));
    let mut w = base(&rules, owner.as_deref().unwrap_or(OPENER));
    if owner.is_none() {
        w.start_scenario_mission(id).unwrap();
    }
    w.enable_mission_events(None).unwrap();
    w.enable_mission_rewards().unwrap();
    (w, route)
}

fn arrive(w: &mut World<'static>, b: &Building<'static>, zone: &str) {
    w.enter_zone_at(
        zone,
        Some(b.fresh(0).unwrap()),
        b.gate(Direction::West).unwrap(),
    )
    .unwrap();
    w.populate_residents(b.sections(0), 42).unwrap();
}

/// Completing either job must leave the other active. Cross to the actual
/// pet store and pick up a dose back home, reloading after each objective.
#[test]
fn profession_visit_and_antibiotics_complete_in_either_order() {
    const INFECTION: &str = "MISSION_INFECTED_START_FIND_ANTIBIOTICS";
    const VISIT: &str = "MISSION_DOG_LOVER";
    let d = data();
    let (rules, _) = d
        .data
        .community_catalog()
        .unwrap()
        .with_mission_chains(INFECTION, None, d.data, d.maps, 42)
        .unwrap();
    let route = Building::mission_route(d.data, d.maps, &rules, VISIT, 42).unwrap();
    let store = &route[0];
    assert_eq!(store.id, "s_petstore");
    let mut initial = base(&rules, OPENER);
    assert!(initial.start_profession_mission(VISIT).is_err());
    initial.start_scenario_mission(INFECTION).unwrap();
    assert!(initial.start_profession_mission(INFECTION).is_err());
    assert!(initial
        .start_profession_mission("MISSION_REACH_REFUGEE_CENTER")
        .is_err());
    initial.start_profession_mission(VISIT).unwrap();
    assert!(initial
        .start_profession_mission("MISSION_HEIST_DRIVER")
        .is_err());
    assert!(initial
        .opening_missions()
        .map(|q| q.id.as_str())
        .eq([INFECTION, VISIT]));
    initial.enable_mission_events(None).unwrap();
    initial.enable_mission_rewards().unwrap();
    let bottle = initial
        .place_single_by_id(Point { x: 1, y: 1 }, "antibiotics")
        .unwrap();
    let doses = initial.pack_charges(bottle).unwrap_or(1);
    for visit_first in [false, true] {
        let mut w = initial.clone();
        w.apply(Action::Wait);
        for visit in [visit_first, !visit_first] {
            if visit {
                arrive(&mut w, store, "east");
            } else {
                if w.active_zone() != "valley" {
                    w.enter_zone("valley", None).unwrap();
                    w.populate_residents(None, 42).unwrap();
                }
                assert!(matches!(
                    w.apply(Action::Pickup(bottle)),
                    Outcome::PickedUp(_)
                ));
            }
            w = restore(&w, store, &initial);
            assert_eq!(
                w.profession_mission().unwrap().completed_at.is_some(),
                visit || visit_first
            );
            assert_eq!(
                w.scenario_mission().unwrap().completed_at.is_some(),
                !visit || !visit_first
            );
        }
        w.apply(Action::Wait);
        let w = restore(&w, store, &initial);
        assert_eq!(
            w.instance(bottle)
                .map_or(0, |_| w.pack_charges(bottle).unwrap_or(1)),
            doses - 1
        );
        assert_eq!(w.npc(1).unwrap().quest, initial.npc(1).unwrap().quest);
        let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        for change in ["missing", "identity", "location", "unrecorded"] {
            let mut forged = saved.clone();
            let job = &mut forged["community"]["profession"];
            match change {
                "missing" => *job = json!(null),
                "identity" => job["id"] = json!("MISSION_HEIST_DRIVER"),
                "location" => job["evidence"]["visit"]["zone"] = json!("valley"),
                _ => {
                    job["completed_at"] = json!(null);
                    job["evidence"] = json!(null);
                }
            }
            assert!(
                initial
                    .clone()
                    .restore_snapshot(&serde_json::from_value(forged).unwrap(), |_| store.fresh(0))
                    .is_err(),
                "{change}"
            );
        }
    }
}

/// The hunted driver has two different sites. Park and restore each one,
/// then check that only the marked kill removes the nemesis trait.
#[test]
fn profession_visit_and_hunt_keep_separate_evidence_on_reload() {
    const HUNT: &str = "MISSION_KILL_NEMESIS";
    const VISIT: &str = "MISSION_HEIST_DRIVER";
    let d = data();
    let rules = d
        .data
        .community_catalog()
        .unwrap()
        .with_scenario_hunt(HUNT)
        .unwrap();
    let hunt = Building::mission_route(d.data, d.maps, &rules, HUNT, 42).unwrap();
    let job = Building::mission_route(d.data, d.maps, &rules, VISIT, 42).unwrap();
    assert_eq!(job[0].id, "bank");
    let mut initial = base(&rules, OPENER);
    initial.set_survivor(crate::Survivor::new(d.data)).unwrap();
    initial.enable_mutations(&["HAS_NEMESIS"]).unwrap();
    initial.start_scenario_mission(HUNT).unwrap();
    initial.start_profession_mission(VISIT).unwrap();
    initial.enable_mission_events(None).unwrap();
    initial.enable_mission_rewards().unwrap();
    for visit_first in [false, true] {
        let mut w = initial.clone();
        w.apply(Action::Wait);
        for visit in [visit_first, !visit_first] {
            if visit {
                arrive(&mut w, &job[0], "bank");
            } else {
                arrive(&mut w, &hunt[0], "field");
                assert!(w.field_target().is_none());
                assert_eq!(w.opening_missions().count(), 2);
                let index = w
                    .monsters()
                    .iter()
                    .position(|m| m.kind.id() == "mon_zombie_nemesis")
                    .unwrap();
                assert!(w.kill_monster(index));
            }
            let saved = w.snapshot().unwrap();
            w = initial.clone();
            w.restore_snapshot(&saved, |zone| match zone {
                "bank" => job[0].fresh(0),
                "field" => hunt[0].fresh(0),
                _ => unreachable!(),
            })
            .unwrap();
            assert!(w.field_target().is_none());
            assert_eq!(
                w.profession_mission().unwrap().completed_at.is_some(),
                visit || visit_first
            );
            assert_eq!(
                w.scenario_mission().unwrap().completed_at.is_some(),
                !visit || !visit_first
            );
            assert_eq!(w.has_mutation("HAS_NEMESIS"), visit && visit_first);
        }
    }
    // sloc_bank can put a driver on the destination terrain before turn one.
    let mut w = initial.clone();
    arrive(&mut w, &job[0], "bank");
    let mut w = restore(&w, &job[0], &initial);
    assert!(w.profession_mission().unwrap().completed_at.is_none());
    w.apply(Action::Wait);
    assert!(w.profession_mission().unwrap().completed_at.is_some());
}

/// An NPC can issue the same hunt as a scenario. Its field marker must
/// remain available to the community menu when the player reloads there.
#[test]
fn npc_hunt_keeps_its_field_target_across_reload() {
    let id = "MISSION_KILL_NEMESIS";
    let (w, site, initial) = trip(id);
    let expected = (id, w.map.assignment.as_ref().unwrap().at, 1);
    assert!(w.scenario_mission().is_none());
    assert_eq!(w.field_target(), Some(expected));
    assert_eq!(restore(&w, &site, &initial).field_target(), Some(expected));
}

/// Take each BN starting hunt to the actual mission map. Killing a guard
/// must leave the objective open. Only the marked actor's death ends it,
/// including when another creature is responsible and the map is parked.
#[test]
fn scenario_hunts_track_only_the_marked_monster_without_an_npc_report() {
    use crate::world::death::KillCredit;
    let d = data();
    let catalog = d.data.community_catalog().unwrap();
    assert!(catalog
        .with_scenario_hunt("MISSION_KILL_JABBERWOCK")
        .is_err());
    for (id, map, species, name) in [
        ("MISSION_KILL_NEMESIS", "field", "mon_zombie_nemesis", None),
        (
            "MISSION_ASSASSINATION",
            "s_air_term",
            "mon_feral_scientist_scalpel",
            Some("The Target"),
        ),
        (
            "MISSION_ONE_LAST_AUDIT",
            "loffice_tower_13",
            "mon_feral_corpo",
            Some("The Tax Evader"),
        ),
    ] {
        let rules = catalog
            .clone()
            .with_mission_identities(Some(id))
            .unwrap()
            .with_scenario_hunt(id)
            .unwrap();
        assert_eq!(
            rules.templates()[OPENER].mission,
            catalog.templates()[OPENER].mission
        );
        let route = Building::mission_route(d.data, d.maps, &rules, id, 42).unwrap();
        assert_eq!(route.len(), 1);
        let b = &route[0];
        assert_eq!(b.id, map);
        let mut initial = base(&rules, OPENER);
        assert!(initial.mission_chains_enabled());
        initial.enable_death_effects().unwrap();
        initial.enable_death_spawns().unwrap();
        initial.enable_death_blasts().unwrap();
        let hunted = id == "MISSION_KILL_NEMESIS";
        initial.set_survivor(crate::Survivor::new(d.data)).unwrap();
        initial
            .enable_mutations(if hunted { &["HAS_NEMESIS"] } else { &[] })
            .unwrap();
        initial.start_scenario_mission(id).unwrap();
        initial.enable_mission_events(None).unwrap();
        initial.enable_mission_rewards().unwrap();
        let mut w = initial.clone();
        w.apply(Action::Wait);
        arrive(&mut w, b, "east");
        if id == "MISSION_ASSASSINATION" {
            let guard = w
                .monsters()
                .iter()
                .position(|m| w.mission_monster_name(m) == Some("The Guard"))
                .unwrap();
            assert!(w.kill_monster(guard));
        }
        let mut w = restore(&w, b, &initial);
        assert!(w.scenario_mission().unwrap().completed_at.is_none());
        assert!(w.field_target().is_none());
        assert_eq!(w.has_mutation("HAS_NEMESIS"), hunted);
        let index = w
            .monsters()
            .iter()
            .position(|m| m.kind.id() == species && w.mission_monster_name(m) == name)
            .unwrap();
        let slot = w.monsters()[index].spawn_index;
        let hp = u32::from(w.monsters()[index].hp);
        assert_eq!(
            w.apply_monster_hit(index, hp, KillCredit::Other),
            Outcome::Killed
        );
        let done = w.scenario_mission().unwrap().clone();
        assert_eq!(done.completed_at, Some(w.elapsed_moves()));
        assert!(
            matches!(&done.evidence, Some(QuestEvidence::Field { zone, progress: FieldProgress::Hunt { slain } }) if zone == "east" && slain.contains(&slot))
        );
        assert!(!w.has_mutation("HAS_NEMESIS"));
        assert_eq!(w.npc(1).unwrap().quest, initial.npc(1).unwrap().quest);
        let mut w = restore(&w, b, &initial);
        assert!(w.field_target().is_none());
        w.enter_zone("valley", None).unwrap();
        w.populate_residents(None, 42).unwrap();
        let w = restore(&w, b, &initial);
        assert_eq!(w.scenario_mission(), Some(&done));
        assert!(!w.has_mutation("HAS_NEMESIS"));
        let mut forged = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        forged["community"]["scenario"]["evidence"]["field"]["progress"]["hunt"]["slain"] =
            json!([slot + 1]);
        let error = initial
            .clone()
            .restore_snapshot(&serde_json::from_value(forged).unwrap(), |_| b.fresh(0))
            .unwrap_err();
        assert!(
            error.to_string().contains("invalid scenario hunt target"),
            "{error:#}"
        );
    }
}

/// Each no-giver destination completes on arrival. An unrelated survivor's
/// offer survives, and an edited visit to the wrong zone cannot be restored.
#[test]
fn mission_sites_auto_complete_all_scenario_destinations_on_entry() {
    for (name, map) in [
        ("MISSION_HEIST_DRIVER", "bank"),
        ("MISSION_HEIST_NEIGHBORHOOD_WATCH", "home_improvement"),
        ("MISSION_LAST_DELIVERY", "mansion_c3"),
        ("MISSION_DOG_LOVER", "s_petstore"),
        ("MISSION_ONE_BIG_NEST", "anthill"),
        ("MISSION_REACH_REFUGEE_CENTER", "refctr_S3e"),
        ("MISSION_TANK_SUPPLY_RUN", "helipad_se"),
        ("MISSION_HELICOPTER_REFUEL", "s_air_hangars"),
    ] {
        let (initial, route) = start(name);
        assert_eq!(route.len(), 1);
        let b = &route[0];
        assert_eq!(b.id, map);
        let mut w = initial.clone();
        w.apply(Action::Wait);
        assert!(w.scenario_mission().unwrap().completed_at.is_none());
        arrive(&mut w, b, "east");
        let q = w.scenario_mission().unwrap().clone();
        assert_eq!(q.completed_at, Some(w.elapsed_moves()), "{name}");
        assert!(
            matches!(&q.evidence, Some(crate::community::QuestEvidence::Visit {position,..}) if *position == w.player())
        );
        assert_eq!(w.npc(1).unwrap().quest, initial.npc(1).unwrap().quest);
        let mut w = restore(&w, b, &initial);
        w.enter_zone("valley", None).unwrap();
        w.populate_residents(None, 42).unwrap();
        w.apply(Action::Wait);
        let w = restore(&w, b, &initial);
        assert_eq!(w.scenario_mission().unwrap(), &q);
        let mut row = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        row["community"]["scenario"]["evidence"]["visit"]["zone"] = json!("valley");
        let mut fresh = initial.clone();
        assert!(fresh
            .restore_snapshot(&serde_json::from_value(row).unwrap(), |_| b.fresh(0))
            .is_err());
        assert!(fresh.scenario_mission().unwrap().completed_at.is_none());
    }
}

/// The antibiotic must be picked up, and only one dose is handed in.
/// An adjacent second bottle must stay untouched across waits and reloads.
#[test]
fn mission_sites_antibiotics_consume_only_the_carried_dose_once() {
    let (initial, route) = start("MISSION_INFECTED_START_FIND_ANTIBIOTICS");
    assert!(route.is_empty());
    let mut w = initial.clone();
    let at = Point { x: 1, y: 1 };
    let nearby = w.place_single_by_id(at, "antibiotics").unwrap();
    let carried = w.place_single_by_id(at, "antibiotics").unwrap();
    w.apply(Action::Wait);
    assert!(w.scenario_mission().unwrap().completed_at.is_none());
    let doses = w.pack_charges(carried).unwrap_or(1);
    assert!(matches!(
        w.apply(Action::Pickup(carried)),
        Outcome::PickedUp(_)
    ));
    let done = w.scenario_mission().unwrap().clone();
    assert_eq!(done.completed_at, Some(w.elapsed_moves()));
    assert!(
        matches!(&done.evidence, Some(crate::community::QuestEvidence::Delivery {instance,..}) if *instance == carried)
    );
    let mut forged = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    forged["community"]["scenario"]["evidence"] = json!(null);
    assert!(initial
        .clone()
        .restore_snapshot(&serde_json::from_value(forged).unwrap(), |_| unreachable!())
        .is_err());
    assert_eq!(w.instance(nearby).unwrap().position, Some(at));
    let left = |w: &World<'_>| {
        w.instance(carried)
            .map_or(0, |_| w.pack_charges(carried).unwrap_or(1))
    };
    assert_eq!(left(&w), doses - 1);
    let mut copy = initial.clone();
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    copy.apply(Action::Wait);
    assert_eq!(copy.scenario_mission(), Some(&done));
    assert_eq!(left(&copy), doses - 1);
    assert_eq!(copy.instance(nearby).unwrap().position, Some(at));
}

/// A follow-only escort walks to FEMA and the farm with the same resident.
/// Only reporting at the second destination releases the resident.
#[test]
fn mission_sites_fema_escort_reports_at_both_real_destinations() {
    let (mut w, route) = start("MISSION_REACH_FEMA_CAMP");
    assert_eq!(
        route.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(),
        ["FEMA_entrance", "farm_2"]
    );
    for (i, b) in route.iter().enumerate() {
        w.interact_npc(1, NpcAction::Accept).unwrap();
        assert_eq!(w.npc(1).unwrap().duty, Duty::Follow);
        assert!(!w.quest_ready(1));
        arrive(&mut w, b, &format!("east{i}"));
        assert!(w.quest_ready(1));
        w.interact_npc(1, report()).unwrap();
    }
    assert_eq!(w.npc(1).unwrap().duty, Duty::Guard);
    assert_eq!(w.npc(1).unwrap().completed.len(), 2);
}

/// BN asks for loot here, not a kill counter. Killing every spawned actor
/// cannot pay the job, and returning to the field must not spawn them again.
#[test]
fn mission_sites_field_packs_preserve_the_item_requirement() {
    for (id, kind, count, item, needed) in [
        ("MISSION_KILL_SLIMES", "mon_blob", 6, "slime_scrap", 6),
        ("MISSION_HUNT_ANTS", "mon_ant", 2, "mutant_meat", 10),
    ] {
        let (initial, route) = start(id);
        let mut w = initial.clone();
        let b = &route[0];
        w.interact_npc(1, NpcAction::Accept).unwrap();
        arrive(&mut w, b, "east");
        let pack = |w: &World<'_>| w.monsters().iter().filter(|z| z.kind.id() == kind).count();
        assert_eq!(pack(&w), count);
        while let Some(i) = w.monsters().iter().position(|z| z.kind.id() == kind) {
            assert!(w.kill_monster(i));
        }
        let mut w = restore(&w, b, &initial);
        w.enter_zone("valley", None).unwrap();
        w.populate_residents(None, 42).unwrap();
        assert!(w.interact_npc(1, report()).is_err());
        w.enter_zone("east", None).unwrap();
        w.populate_residents(b.sections(0), 42).unwrap();
        assert_eq!(pack(&w), 0);
        w.enter_zone("valley", None).unwrap();
        w.populate_residents(None, 42).unwrap();
        w.place_item_by_id(Point { x: 1, y: 1 }, item, needed)
            .unwrap();
        assert_eq!(
            w.interact_npc(1, report()).unwrap().completed.as_deref(),
            Some(id)
        );
    }
}

/// Direct starts preserve the real issuer and skip earlier chain rewards.
/// A scenario cannot be assigned to a resident, even the normal opener.
#[test]
fn mission_sites_validate_the_issuer_and_reveal_real_map_choices() {
    let c = data().data.community_catalog().unwrap();
    assert!(c
        .with_mission_sites(
            "MISSION_HEIST_DRIVER",
            Some(OPENER),
            data().data,
            data().maps,
            42
        )
        .is_err());
    assert!(c
        .with_mission_sites(
            "MISSION_RECRUIT_TRACKER",
            Some("evac_broker"),
            data().data,
            data().maps,
            42
        )
        .is_err());
    assert!(c.with_mission("MISSION_KILL_100_Z", None).is_err());
    for (id, expected) in [
        ("MISSION_GET_RECORD_PATIENT", "office_doctor"),
        ("MISSION_GET_RECORD_WEATHER", "station_radio"),
        ("MISSION_GET_RELIC", "museum"),
        ("MISSION_RECRUIT_TRACKER", "cabin"),
        ("MISSION_KILL_100_Z", "cabin"),
        ("MISSION_EXPLORE_SARCOPHAGUS", "haz_sar_b_1"),
        (
            "MISSION_ROBOFAC_MERC_1_RETURN_TO_HUB",
            "robofachq_surface_entrance",
        ),
        ("MISSION_LUMBERMILL_SET_TRADE_ROUTE", "evac_center_18"),
    ] {
        let (w, route) = start(id);
        assert_eq!(route[0].id, expected, "{id}");
        assert!(w.npc(1).unwrap().completed.is_empty());
        assert_eq!(w.npc(1).unwrap().credit, 0);
    }
}

/// BN creates the diary in a home and the deposit box in the bank. Both
/// are single physical objects. Only the bank ends with a weapon and escort.
#[test]
fn mission_sites_story_objects_and_deposit_weapon_are_issued_once() {
    for (job, item) in [
        ("MISSION_RECOVER_PRIEST_DIARY", "priest_diary"),
        ("MISSION_GET_SAFE_BOX", "safe_box"),
    ] {
        let (initial, route) = start(job);
        let b = &route[0];
        let bank = item == "safe_box";
        assert_eq!(b.id == "bank", bank);
        let mut w = initial.clone();
        w.interact_npc(1, NpcAction::Accept).unwrap();
        assert_eq!(w.npc(1).unwrap().duty == Duty::Follow, bank);
        arrive(&mut w, b, "east");
        let mut w = restore(&w, b, &initial);
        let Some(crate::community::QuestEvidence::Delivery {
            position, instance, ..
        }) = w.npc(1).unwrap().quest.as_ref().unwrap().evidence.clone()
        else {
            panic!("missing {item}")
        };
        assert_eq!(w.item_id(w.instance(instance).unwrap().kind), item);
        assert_eq!(w.instance(instance).unwrap().position, Some(position));
        approach(&mut w, position);
        assert!(matches!(
            w.apply(Action::Pickup(instance)),
            Outcome::PickedUp(_)
        ));
        w.enter_zone("valley", None).unwrap();
        w.populate_residents(None, 42).unwrap();
        let at = w.npc(1).unwrap().position;
        if w.npc(1).unwrap().zone != "valley" {
            w.enter_zone("east", None).unwrap();
            w.populate_residents(b.sections(0), 42).unwrap();
        }
        approach(&mut w, at);
        let paid = w.interact_npc(1, report()).unwrap();
        assert_eq!(paid.completed.as_deref(), Some(job));
        assert_eq!(paid.received.len(), usize::from(bank));
        if bank {
            assert!(["katana", "m4a1", "deagle_44"]
                .contains(&w.item_id(w.instance(paid.received[0]).unwrap().kind)));
            assert_eq!(w.npc(1).unwrap().duty, Duty::Guard);
        }
        let mut w = restore(&w, b, &initial);
        assert!(w.interact_npc(1, report()).is_err());
        assert!(w.instance(instance).is_none());
    }
}
