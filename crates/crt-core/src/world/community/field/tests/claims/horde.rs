//! Keep the giver in the west sector and the forest two areas east.
//! Only travel is shortened. Load BN submaps and use normal quest events.
use super::*;
use crate::community::NativeObjective;

const HORDE: &str = "MISSION_KILL_HORDE_MASTER";
const FOREST: [i32; 3] = [110, 100, 0];
const LEADER: &str = "Demonic Soul";

fn source(full: bool, existing_step: Option<u8>) -> BnSave {
    let mut player = json!({"turn":43200,"player":{"id":1,"name":"Scout","abs_pos":[2410,2411,0],
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000},
        "active_monsters":[{"typeid":"mon_zombie_master","pos_abs":[2401,2401,0],"hp":1,
            "unique_name":"Wanderer","speed":1}]});
    let mut master = json!({"next_mission_id":4,"active_missions":[{"uid":3,"type_id":HORDE,
        "npc_id":2,"player_id":-1,"status":"yet_to_start","value":250000,"deadline":0,
        "target_npc_id":-1,"follow_up":"MISSION_NULL"}]});
    let mut region = json!({"layers":vec![json!([["field",32400]]);21],"npcs":[{"id":2,
        "name":"Giver","abs_pos":[2409,2411,0],"my_fac":"no_faction","myclass":"NC_SCAVENGER",
        "attitude":1,"str_max":9,"inv":[],"chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR",
        "missions":[3],"mission_selected":3},"body":{"torso":{"hp_cur":83,"hp_max":87}}}]});
    region["layers"][10] = json!([["field", 18110], ["forest", 1], ["field", 14289]]);
    if let Some(step) = existing_step {
        player["player"]["active_mission"] = json!(2);
        player["player"]["active_missions"] = json!([2]);
        region["npcs"][0]["chatbin"]["missions_assigned"] = json!([2]);
        let tile = if step == 0 {
            player["active_monsters"][0]["mission_id"] = json!(2);
            FOREST
        } else {
            [100, 100, 0]
        };
        master["active_missions"].as_array_mut().unwrap().push(
            json!({"uid":2,"type_id":HORDE,"npc_id":2,"player_id":1,"status":"in_progress",
                "value":250000,"deadline":0,"target":tile,"step":step,"follow_up":"MISSION_NULL"}),
        );
    }
    fixture_with_maps(player, master, region, |root| {
        for x in 100..=110 {
            let mut rows = Vec::new();
            for dy in 0..=1 {
                for dx in 0..=1 {
                    if x != 110 || full || dy + dx != 2 {
                        rows.push(json!({"version":30,"coordinates":[2*x+dx,200+dy,0],"terrain":[["t_floor",144]]}));
                    }
                }
            }
            std::fs::write(
                root.join(format!("maps/3.3.0/{x}.100.0.map")),
                serde_json::to_vec(&rows).unwrap(),
            )
            .unwrap();
        }
    })
}

fn new_game(full: bool, seed: u64) -> World<'static> {
    game(source(full, None), full, seed)
}

fn game(save: BnSave, full: bool, seed: u64) -> World<'static> {
    let d = &data().data;
    let forest = save.native_horde_forest(d, seed).unwrap();
    assert_eq!(forest, full.then_some(FOREST));
    let mut w = save.build_nearby(d).unwrap();
    w.enable_lifecycle(seed).unwrap();
    w.import_bn_save(&save).unwrap();
    w.enable_vehicles(d.vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    save.populate_nearby(&mut w).unwrap();
    rules(&mut w, Some(&save), seed);
    w.enable_mission_claims().unwrap();
    w.enable_native_tracker(None).unwrap();
    w.enable_native_horde(forest, seed).unwrap();
    w
}

fn hunting(w: &World<'_>) {
    assert_eq!(w.native_horde_target(3), Some(FOREST));
    assert_eq!(w.native_horde_name(3), Some(LEADER));
    assert!(matches!(
        w.native_objective(3),
        Some(NativeObjective::Hunt { slain: 0, total: 1 })
    ));
    assert!(!w.quest_ready(1));
}

/// Accept the saved offer, kill an unrelated zombie master and an escort,
/// then the named target. Restore both maps on each side of the real kill.
#[test]
fn native_horde_defeating_the_designated_leader_enables_one_report() {
    let start = new_game(true, 42);
    let mut w = start.clone();
    assert!(w.mission_target_available(1, 0));
    assert_eq!(w.native_horde_target(3), None);
    assert_eq!(w.native_horde_name(3), None);
    assert!(w.zones.parked.values().all(|z| z.monsters.is_empty()));
    w.interact_npc(1, NpcAction::Accept).unwrap();
    let mut w = resume(&start, &w);
    hunting(&w);
    assert_eq!(w.npc(1).unwrap().faction, "your_followers");
    assert!(w.mission_claim_chance(1, 0).is_some());
    assert!(w.interact_npc(1, report()).is_err());
    assert_eq!(w.mission_monster_name(&w.monsters()[0]), Some("Wanderer"));
    assert!(w.kill_monster(0));
    hunting(&w);
    let area = w
        .zones
        .parked
        .iter()
        .find(|(_, z)| !z.monsters.is_empty())
        .unwrap()
        .0
        .clone();
    w.enter_zone(&area, None).unwrap();
    assert!(w.monsters().len() > 3);
    assert_eq!(
        w.monsters()
            .iter()
            .filter(|m| w.mission_monster_name(m) == Some(LEADER))
            .count(),
        1
    );
    let other = w
        .monsters()
        .iter()
        .position(|m| w.mission_monster_name(m).is_none())
        .unwrap();
    assert!(w.kill_monster(other));
    let mut w = resume(&start, &w);
    hunting(&w);
    let leader = w
        .monsters()
        .iter()
        .position(|m| w.mission_monster_name(m) == Some(LEADER))
        .unwrap();
    let actor = &w.monsters()[leader];
    assert_eq!(actor.kind.id(), "mon_zombie_master");
    let [x, y, z] = w.map().absolute_position(actor.position).unwrap();
    assert_eq!([x / 24, y / 24, z], FOREST);
    assert!((11..=12).contains(&(x % 24)) && (11..=12).contains(&(y % 24)));
    assert!(w.kill_monster(leader));
    let mut w = resume(&start, &w);
    assert!(matches!(
        w.native_objective(3),
        Some(NativeObjective::Ready)
    ));
    assert_eq!(w.mission_claim_chance(1, 0), None);
    w.enter_zone("valley", None).unwrap();
    let reward = w.interact_npc(1, report()).unwrap();
    assert_eq!(reward.completed.as_deref(), Some(HORDE));
    assert_eq!(reward.credit, 0);
    let mut w = resume(&start, &w);
    assert!(w.native_horde_target(3).is_none());
    assert!(w.interact_npc(1, report()).is_err());
}

/// A forest label with three quadrants cannot host all the population
/// rolls. Declining acceptance must not spawn enemies or start following.
#[test]
fn native_horde_an_incomplete_forest_keeps_the_offer_unchanged() {
    let mut w = new_game(false, 42);
    assert!(!w.mission_target_available(1, 0));
    let before = bytes(&w);
    assert!(w.interact_npc(1, NpcAction::Accept).is_err());
    assert_eq!(before, bytes(&w));
}

/// An accepted wave is bound to its exact journal UID, timestamp and
/// population seed, even before the player sees the destination.
#[test]
fn native_horde_rejects_changed_wave_or_fabricated_leader_death() {
    let start = new_game(true, 42);
    let mut w = start.clone();
    w.interact_npc(1, NpcAction::Accept).unwrap();
    for (pointer, value) in [
        ("/events/hordes/rules", json!(0)),
        ("/events/hordes/waves/0/uid", json!(7)),
        ("/events/hordes/waves/0/at", json!(1)),
        ("/events/hordes/waves", json!([])),
        (
            "/native_actions",
            json!({"3":[{"when":0,"event":{"killed":[2651,2411,0]}}]}),
        ),
    ] {
        let mut edited = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        if pointer == "/native_actions" {
            edited["community"]["native_actions"] = value;
        } else {
            *edited["community"].pointer_mut(pointer).unwrap() = value;
        }
        let mut copy = start.clone();
        let before = bytes(&copy);
        assert!(
            copy.restore_snapshot(&serde_json::from_value(edited).unwrap(), |_| unreachable!())
                .is_err(),
            "{pointer}"
        );
        assert_eq!(before, bytes(&copy));
    }
}

/// The active BN job and the reserved offer use the same mission type.
/// Keep the imported name and step on their own UID in both save phases.
#[test]
fn native_horde_an_imported_leader_or_finished_step_does_not_resolve_a_new_offer() {
    for step in [0, 1] {
        let start = game(source(true, Some(step)), true, 42);
        let mut w = start.clone();
        assert_eq!(w.native_horde_name(2), (step == 0).then_some("Wanderer"));
        assert_eq!(w.native_horde_target(2), (step == 0).then_some(FOREST));
        assert_eq!(
            matches!(w.native_objective(2), Some(NativeObjective::Ready)),
            step == 1
        );
        w.interact_npc_quest(1, 1, NpcAction::Accept).unwrap();
        let mut w = resume(&start, &w);
        if step == 0 {
            assert!(w.kill_monster(0));
        }
        assert!(matches!(
            w.native_objective(2),
            Some(NativeObjective::Ready)
        ));
        assert_eq!(w.native_horde_name(3), Some(LEADER));
        assert!(matches!(
            w.native_objective(3),
            Some(NativeObjective::Hunt { slain: 0, total: 1 })
        ));
        assert!(w.interact_npc_quest(1, 1, report()).is_err());
        w.interact_npc(1, report()).unwrap();
        let w = resume(&start, &w);
        assert!(w.native_objective(2).is_none());
        assert_eq!(w.native_horde_name(3), Some(LEADER));
    }
}
