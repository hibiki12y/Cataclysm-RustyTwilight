use super::*;
use crate::Survivor;

/// Existing tests stop at the sarcophagus offer, a simulated tracker or
/// the marshal's equipment. Shorten inter-region travel only, walk and
/// fight on each actual map, then restore on both sides of the report.
#[test]
fn visit_or_recruit_or_defeat_the_designated_target_before_reporting_once() {
    let d = data();
    let book = d.data.community_catalog().unwrap();
    for (job, credit, next) in [
        ("MISSION_EXPLORE_SARCOPHAGUS", 50_000, None),
        (
            "MISSION_RECRUIT_TRACKER",
            70_000,
            Some("MISSION_KILL_HORDE_MASTER"),
        ),
        (
            "MISSION_OLD_GUARD_REP_4",
            300_000,
            Some("MISSION_OLD_GUARD_REP_5"),
        ),
    ] {
        let (rules, owner) = book
            .with_mission_chains(job, None, &d.data, &d.maps, 42)
            .unwrap();
        let b = Building::mission_route(&d.data, &d.maps, &rules, job, 42)
            .unwrap()
            .remove(0);
        let mut initial = base(&rules, owner.as_deref().unwrap());
        initial.set_manual_pickup(true);
        initial
            .set_survivor(Survivor {
                strength: 20,
                dexterity: 20,
                melee: 10,
                ..Survivor::new(&d.data)
            })
            .unwrap();
        initial.enable_mutations(&[]).unwrap();
        initial.enable_mission_events(None).unwrap();
        initial.enable_mission_rewards().unwrap();
        let mut w = initial.clone();
        w.interact_npc(1, NpcAction::Accept).unwrap();
        assert!(w.interact_npc(1, report()).is_err());
        w.enter_zone_at(
            "east",
            Some(b.fresh(0).unwrap()),
            b.gate(Direction::West).unwrap(),
        )
        .unwrap();
        w.populate_residents(b.sections(0), 42).unwrap();
        let mut w = restore(&w, &b, &initial);
        if let Some(QuestEvidence::Person { npc, .. }) =
            w.npc(1).unwrap().quest.as_ref().unwrap().evidence
        {
            assert!(!w.quest_ready(1));
            assert!(!w.in_talking_range(w.npc(npc).unwrap()));
            assert!(w.interact_npc(npc, NpcAction::Follow).is_err());
            walk_to_resident(&mut w, npc);
            if job == "MISSION_RECRUIT_TRACKER" {
                assert!(!w.quest_ready(1));
                w.interact_npc(npc, NpcAction::Follow).unwrap();
            } else {
                assert!(!w.npc(npc).unwrap().alive());
            }
        } else {
            assert_eq!(job, "MISSION_EXPLORE_SARCOPHAGUS");
        }
        let mut w = restore(&w, &b, &initial);
        assert!(w.quest_ready(1), "{job}");
        w.enter_zone("valley", None).unwrap();
        w.populate_residents(None, 42).unwrap();
        walk_to_resident(&mut w, 1);
        let mut w = restore(&w, &b, &initial);
        let paid = w.interact_npc(1, report()).unwrap();
        assert_eq!(paid.completed.as_deref(), Some(job));
        assert_eq!(paid.credit, credit);
        let mut w = restore(&w, &b, &initial);
        assert!(w.interact_npc(1, report()).is_err());
        assert_eq!(w.npc(1).unwrap().credit, credit);
        let q = w.npc(1).unwrap().quest.as_ref().unwrap();
        if let Some(id) = next {
            assert_eq!(q.id, id);
            assert_eq!(q.status, QuestStatus::Offered);
            w.interact_npc(1, NpcAction::Accept).unwrap();
            assert_eq!(
                restore(&w, &b, &initial)
                    .npc(1)
                    .unwrap()
                    .quest
                    .as_ref()
                    .unwrap()
                    .status,
                QuestStatus::Active
            );
        } else {
            assert_eq!(q.status, QuestStatus::Completed);
        }
    }
}
