//! Use live, tagged creatures from the BN save. A second, untagged
//! creature of the same type starts beside every quest giver.
use super::*;
use crate::community::NativeObjective;

const WOLVES: &str = "MISSION_ISHERWOOD_JESSE_1";
const POLYPS: &str = "MISSION_ISHERWOOD_JESSE_2";
const CATS: &str = "MISSION_ISHERWOOD_CLAIRE_3";
const DOG: &str = "MISSION_RESCUE_DOG";
const NONE: &str = "MISSION_NULL";

mod carriers;

fn rescue_save(
    job: &str,
    far: bool,
    next: &str,
    edit: impl FnOnce(&mut serde_json::Value),
) -> BnSave {
    let (monster, number, tile) = match job {
        WOLVES => ("mon_wolf", 4, "forest_thick"),
        POLYPS => ("mon_flying_polyp", 3, "forest_thick"),
        CATS => ("mon_cat", 3, "cabin_isherwood"),
        DOG => ("mon_dog", 1, "house_01"),
        _ => unreachable!(),
    };
    let x = if far { 103 } else { 100 };
    let mut pack = vec![json!({"typeid":monster,"pos_abs":[2401,2401,0],"hp":1,"speed":1})];
    for i in 0..number {
        pack.push(
            json!({"typeid":monster,"pos_abs":[x*24+2+i,2403,0],"hp":1,"mission_id":7,"speed":1}),
        );
    }
    let mut player = json!({"turn":43200,"player":{"id":1,"name":"Scout","abs_pos":[2410,2411,0],
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,
        "active_missions":[7],"active_mission":7},"active_monsters":pack});
    edit(&mut player);
    let master = json!({"next_mission_id":51,"active_missions":[{"uid":7,"type_id":job,"npc_id":2,"player_id":1,
        "status":"in_progress","target":[x,100,0],"deadline":0,"step":0,"follow_up":next}]});
    let mut region = json!({"layers":vec![json!([["field",32400]]);21],"npcs":[{"id":2,
        "name":"Neighbor","abs_pos":[2409,2411,0],"my_fac":"no_faction","myclass":"NC_SCAVENGER",
        "attitude":1,"str_max":9,"op_of_u":{"trust":40},"inv":[],
        "chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR","missions_assigned":[7],"mission_selected":7},
        "body":{"torso":{"hp_cur":83,"hp_max":87}}}]});
    region["layers"][10] = json!([["field", 18000 + x], [tile, 1], ["field", 14399 - x]]);
    let save = fixture_with_maps(player, master, region, |root| {
        if far {
            for tile_x in 100..=103 {
                let chunks=(0..2).map(|dx|json!({"version":30,"coordinates":[2*tile_x+dx,200,0],"terrain":[["t_floor",144]]})).collect::<Vec<_>>();
                std::fs::write(
                    root.join(format!("maps/3.3.0/{tile_x}.100.0.map")),
                    serde_json::to_vec(&chunks).unwrap(),
                )
                .unwrap();
            }
        }
    });
    assert!(save.includes_native_animals());
    save
}

fn rescue(job: &str, far: bool, next: &str) -> World<'static> {
    let save = rescue_save(job, far, next, |_| {});
    let x = if far { 103 } else { 100 };
    let mut w = imported(&save, 42);
    w.enable_native_tracker(None).unwrap();
    w.enable_native_horde(None, 42).unwrap();
    assert_eq!(w.native_animal_target(7), Some([x, 100, 0]));
    w
}

fn refuses(start: &World<'static>, w: &World<'static>, field: &str, value: serde_json::Value) {
    let mut edited = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    *edited["community"].pointer_mut(field).unwrap() = value;
    let mut copy = start.clone();
    let before = bytes(&copy);
    assert!(
        copy.restore_snapshot(&serde_json::from_value(edited).unwrap(), |_| unreachable!())
            .is_err(),
        "{field}"
    );
    assert_eq!(before, bytes(&copy));
}

/// Two real pack kills still yield one receipt. A lookalike cannot unlock
/// Jesse's saddle, and reloading must leave his follow-up reserved once.
#[test]
fn native_animals_first_tagged_wolf_earns_one_saddle_and_one_offer() {
    let start = rescue(WOLVES, false, POLYPS);
    let mut w = start.clone();
    w.apply(Action::Wait);
    assert!(w.kill_monster(0));
    assert!(matches!(
        w.native_objective(7),
        Some(NativeObjective::Hunt { slain: 0, total: 1 })
    ));
    assert!(!w.quest_ready(1));
    assert!(w.interact_npc(1, report()).is_err());
    assert!(w.kill_monster(1));
    let mut w = resume(&start, &w);
    assert!(w.quest_ready(1));
    assert_eq!(w.mission_claim_chance(1, 0), None);
    assert!(w.kill_monster(0));
    let mut w = resume(&start, &w);
    assert_eq!(w.monsters().len(), 2);
    let reward = w.interact_npc(1, report()).unwrap();
    assert_eq!(reward.credit, 0);
    assert_eq!(reward.received.len(), 1);
    assert_eq!(
        w.item_id(w.instance(reward.received[0]).unwrap().kind),
        "horse_tack"
    );
    let mut w = resume(&start, &w);
    let offer = &w.npc(1).unwrap().other_quests[0];
    assert_eq!(
        (&*offer.id, offer.native_uid, offer.followup_of),
        (POLYPS, Some(51), Some(7))
    );
    assert!(w.native_animal_target(7).is_none());
    assert!(!w.mission_target_available(1, 1));
    let before = bytes(&w);
    assert!(w.interact_npc_quest(1, 1, NpcAction::Accept).is_err());
    assert!(w.interact_npc(1, report()).is_err());
    assert_eq!(before, bytes(&w));
    refuses(
        &start,
        &w,
        "/native_actions/7/0/event/killed",
        json!([2404, 2403, 0]),
    );
    refuses(&start, &w, "/npcs/0/other_quests/0/native_uid", json!(52));
}

/// Even with survivors in the pack, one polyp kill triggers the original
/// horse and recruitment variable. Reopening the save cannot duplicate Steve.
#[test]
fn native_animals_polyp_pack_rewards_the_named_horse_once() {
    let start = rescue(POLYPS, false, NONE);
    let mut w = start.clone();
    w.apply(Action::Wait);
    assert!(w.kill_monster(2));
    let mut w = resume(&start, &w);
    assert!(w.quest_ready(1));
    assert_eq!(w.interact_npc(1, report()).unwrap().credit, 0);
    let mut w = resume(&start, &w);
    let animals = w
        .monsters()
        .iter()
        .filter(|m| m.pet_name() == Some("Steve"))
        .collect::<Vec<_>>();
    assert_eq!(animals.len(), 1);
    assert_eq!(animals[0].kind.id(), "mon_horse");
    assert_eq!(
        w.mission_variables().unwrap().player["npctalk_var_general_recruit_u_did_jesse_missions"],
        "yes"
    );
    assert!(w.interact_npc(1, report()).is_err());
}

/// The genuine animal must be present when reporting. A tagged death
/// fails even a cat litter, while an untagged death leaves the job active.
#[test]
fn native_animals_cat_and_dog_reports_require_living_originals() {
    for job in [CATS, DOG] {
        let start = rescue(job, false, NONE);
        let mut w = start.clone();
        w.apply(Action::Wait);
        assert!(w.kill_monster(0));
        assert!(matches!(
            w.native_objective(7),
            Some(NativeObjective::Ready)
        ));
        let mut lost = resume(&start, &w);
        assert!(lost.kill_monster(0));
        let mut lost = resume(&start, &lost);
        assert_eq!(
            lost.npc(1).unwrap().quest.as_ref().unwrap().status,
            QuestStatus::Failed
        );
        assert!(lost.interact_npc(1, report()).is_err());
        assert_eq!(lost.native_animal_target(7), None);
        let reward = w.interact_npc(1, report()).unwrap();
        assert_eq!(reward.completed.as_deref(), Some(job));
        if job == CATS {
            assert_eq!(reward.credit, 0);
            assert_eq!(
                w.item_id(w.instance(reward.received[0]).unwrap().kind),
                "isherwood_herbal_remedies"
            );
            assert_eq!(
                w.mission_variables().unwrap().player
                    ["npctalk_var_general_recruit_u_did_claire_missions"],
                "yes"
            );
        } else {
            assert_eq!(reward.credit, 100000);
        }
        let mut w = resume(&start, &w);
        assert!(w.kill_monster(0));
        let w = resume(&start, &w);
        assert_eq!(
            w.npc(1).unwrap().quest.as_ref().unwrap().status,
            QuestStatus::Completed
        );
        refuses(
            &start,
            &w,
            "/native_actions/7/0/event/found",
            json!([2401, 2401, 0]),
        );
    }
}

/// Visiting a far dog without bringing it back does not permanently mark
/// it found. The untagged local dog never enables a report to the giver.
#[test]
fn native_animals_readiness_follows_the_loaded_area() {
    let start = rescue(DOG, true, NONE);
    let mut w = start.clone();
    assert!(matches!(
        w.native_objective(7),
        Some(NativeObjective::Animal)
    ));
    assert!(w.interact_npc(1, report()).is_err());
    let other = w.zones.parked.keys().next().unwrap().clone();
    w.enter_zone(&other, None).unwrap();
    assert!(matches!(
        w.native_objective(7),
        Some(NativeObjective::Ready)
    ));
    w.enter_zone("valley", None).unwrap();
    let mut w = resume(&start, &w);
    assert!(matches!(
        w.native_objective(7),
        Some(NativeObjective::Animal)
    ));
    assert!(w.interact_npc(1, report()).is_err());
}

/// A successful lie pays the usual script without a physical kill. An
/// explicit MISSION_NULL suppresses the catalog follow-up after restore.
#[test]
fn native_animals_successful_claim_preserves_the_pack_and_saved_override() {
    let start = rescue(WOLVES, false, NONE);
    let mut w = start.clone();
    assert_eq!(w.mission_claim_chance(1, 0), Some(100));
    let paid = w.interact_npc(1, NpcAction::ClaimVictory).unwrap();
    assert!(paid.claim.unwrap().success);
    let w = resume(&start, &w);
    assert_eq!(w.kills(), 0);
    assert_eq!(w.monsters().len(), 5);
    assert!(w.npc(1).unwrap().other_quests.is_empty());
    assert_eq!(
        w.item_id(w.instance(paid.received[0]).unwrap().kind),
        "horse_tack"
    );
}
