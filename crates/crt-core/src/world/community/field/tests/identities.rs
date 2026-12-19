//! Resolve placement names by the generated monster slot, including when
//! several identical monsters occupy the same assignment.
use super::*;

const ASSASSINATION: &str = "MISSION_ASSASSINATION";
const GUARD: &str = "MISSION_OLD_GUARD_REP_3";

fn named_job(id: &str) -> (World<'static>, Building<'static>, World<'static>) {
    let d = data();
    let (rules, owner) = d
        .data
        .community_catalog()
        .unwrap()
        .clone()
        .with_mission_identities(Some(id))
        .unwrap()
        .with_assignment(id, None)
        .unwrap();
    let site = Building::assignment(&d.data, &d.maps, &d.sites, &rules.missions()[id], 42).unwrap();
    let mut initial = base(&rules, &owner);
    initial.enable_mission_events(None).unwrap();
    initial.enable_mission_rewards().unwrap();
    let mut world = initial.clone();
    world.interact_npc(1, NpcAction::Accept).unwrap();
    world
        .enter_zone_at(
            "east",
            Some(site.fresh(0).unwrap()),
            site.gate(Direction::West).unwrap(),
        )
        .unwrap();
    world.populate_residents(site.sections(0), 42).unwrap();
    (world, site, initial)
}

/// Rebuild each BN map, then check every named target and escort after
/// reload. An unnamed graboid or named guard cannot complete the hunt.
#[test]
fn mission_identities_survive_reload_and_distinguish_the_marked_actor() {
    for (id, target, species) in [
        (
            "MISSION_KILL_HORDE_MASTER",
            "Demonic Soul",
            "mon_zombie_master",
        ),
        (ASSASSINATION, "The Target", "mon_feral_scientist_scalpel"),
        (
            "MISSION_ONE_LAST_AUDIT",
            "The Tax Evader",
            "mon_feral_corpo",
        ),
        (GUARD, "Little Guy", "mon_graboid"),
    ] {
        let (w, site, initial) = named_job(id);
        let mut w = restore(&w, &site, &initial);
        let names = w
            .monsters()
            .iter()
            .filter_map(|m| Some((w.mission_monster_name(m)?, m.kind.id())))
            .collect::<Vec<_>>();
        let mut expected = vec![(target, species)];
        if id == ASSASSINATION {
            expected.extend([
                ("The Guard", "mon_feral_labsecurity_9mm"),
                ("The Collaborator", "mon_feral_soldier"),
                ("The Aristocrat", "mon_feral_fancy_rapier"),
                ("The Servant", "mon_feral_maid_broom"),
            ]);
        }
        assert_eq!(names, expected, "{id}");
        if matches!(id, GUARD | ASSASSINATION) {
            let other = w
                .monsters()
                .iter()
                .position(|m| {
                    if id == GUARD {
                        m.kind.id() == species && w.mission_monster_name(m).is_none()
                    } else {
                        w.mission_monster_name(m) == Some("The Guard")
                    }
                })
                .unwrap();
            assert!(w.kill_monster(other));
            assert!(!w.quest_ready(1));
            w = restore(&w, &site, &initial);
        }
        let index = w
            .monsters()
            .iter()
            .position(|m| w.mission_monster_name(m) == Some(target))
            .unwrap();
        assert!(w.kill_monster(index));
        assert!(w.quest_ready(1));
        let w = restore(&w, &site, &initial);
        assert!(w
            .monsters()
            .iter()
            .all(|m| w.mission_monster_name(m) != Some(target)));
    }
}

/// The source trait and names are versioned through the selected chain.
/// Invalid display text must fail before the new game creates the map.
#[test]
fn mission_identities_validate_named_rows_without_retrofitting_legacy_saves() {
    let (world, site, initial) = trip(GUARD);
    let old = restore(&world, &site, &initial);
    assert!(old
        .monsters()
        .iter()
        .all(|m| old.mission_monster_name(m).is_none()));
    let update = json!({"place_monster": [
        {"monster":"mon_graboid","x":12,"y":12,"name":"NONE"},
        {"monster":"mon_graboid","x":11,"y":12,"name":""},
        {"monster":"mon_graboid","x":10,"y":12,"name":"Little Guy"}
    ]});
    let rolls = old
        .map()
        .roll_mission_spawns(std::slice::from_ref(&update), 42)
        .unwrap();
    assert_eq!(
        rolls.iter().map(|roll| roll.name).collect::<Vec<_>>(),
        [None, None, Some("Little Guy")]
    );
    let catalog = data().data.community_catalog().unwrap();
    let chain = catalog
        .clone()
        .with_mission_identities(Some("MISSION_OLD_GUARD_REP_1"))
        .unwrap();
    assert!(chain.missions()[GUARD].mission_identities);
    assert!(!chain.missions()[ASSASSINATION].mission_identities);
    for invalid in [json!(" "), json!("bad\nname"), json!(1)] {
        let mut changed = catalog.clone();
        let def = std::sync::Arc::make_mut(&mut changed.0)
            .missions
            .get_mut(GUARD)
            .unwrap();
        let Goal::Assignment(task) = &mut def.goal else {
            panic!("missing assignment")
        };
        task.updates[0]["place_monster"][0]["name"] = invalid;
        assert!(changed.with_mission_identities(Some(GUARD)).is_err());
    }
}
