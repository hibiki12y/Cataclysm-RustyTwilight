//! Claiming a kill never awards combat progress or consumes a real target.
use super::*;
use crate::{character::CharacterProfile, community::QuestStatus, BnSave, Survivor};

const ZOMBIES: &str = "MISSION_KILL_100_Z";
const TRACKER: &str = "MISSION_RECRUIT_TRACKER";

fn rules(w: &mut World<'_>, save: Option<&BnSave>, seed: u64) {
    w.enable_mission_dialogue(save).unwrap();
    w.enable_mission_rewards().unwrap();
    w.enable_mission_payments(seed).unwrap();
    w.enable_mission_standing(seed).unwrap();
    w.enable_scripted_rewards().unwrap();
    w.enable_companion_rewards(save).unwrap();
    w.enable_teacher_skills(seed).unwrap();
}

fn native(seed: u64, aggression: i8, anger: i32, kills: u32) -> World<'static> {
    speaking(seed, aggression, anger, kills, [8, 8])
}

/// The same hunt for a survivor with another intelligence and perception.
fn speaking(seed: u64, aggression: i8, anger: i32, kills: u32, wit: [u8; 2]) -> World<'static> {
    hunter(seed, kills, |player, n| {
        player["int_max"] = json!(wit[0]);
        player["per_max"] = json!(wit[1]);
        n["op_of_u"]["anger"] = json!(anger);
        n["personality"]["aggression"] = json!(aggression);
    })
}

/// A hunt from a save of BN. `change` edits the records of the survivor and of
/// the giver.
fn hunter(
    seed: u64,
    kills: u32,
    change: impl FnOnce(&mut serde_json::Value, &mut serde_json::Value),
) -> World<'static> {
    let mut player = json!({"turn":43200,"player":{"id":1,"name":"Explorer","abs_pos":[2404,2400,0],
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,"active_mission":7,
        "active_missions":[7],"skills":{"speech":2}},"active_monsters":[],
        "kill_tracker":{"kills":{"mon_zombie":kills+16}}});
    let master = json!({"next_mission_id":8,"active_missions":[{"uid":7,"type_id":ZOMBIES,
        "npc_id":2,"player_id":1,"status":"in_progress","value":250000,"deadline":0,"monster_species":"ZOMBIE",
        "monster_kill_goal":100,"kill_count_to_reach":116,"target":[109,103,0],"follow_up":TRACKER}]});
    let mut npc = json!({"id":2,
        "name":"Neighbor","abs_pos":[2403,2400,0],"my_fac":"no_faction","myclass":"NC_SCAVENGER",
        "attitude":1,"str_max":9,"int_max":8,"per_max":8,"skills":{"speech":2},
        "op_of_u":{"trust":5,"value":0,"fear":0,"anger":0,"owed":97},
        "personality":{"aggression":0},"inv":[],"chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR",
        "missions_assigned":[7],"mission_selected":7},"body":{"torso":{"hp_cur":83,"hp_max":87}}});
    change(&mut player["player"], &mut npc);
    let region = json!({"layers":vec![json!([["field",32400]]);21],"npcs":[npc]});
    imported(&fixture(player, master, region), seed)
}

mod animals;
mod city;
mod horde;
mod packs;
mod robots;
mod talk;
mod tracker;
mod variables;

fn fixture(
    player: serde_json::Value,
    master: serde_json::Value,
    region: serde_json::Value,
) -> BnSave {
    fixture_with_maps(player, master, region, |_| {})
}

fn fixture_with_maps(
    player: serde_json::Value,
    master: serde_json::Value,
    region: serde_json::Value,
    extra: impl FnOnce(&Path),
) -> BnSave {
    use std::{
        fs,
        sync::atomic::{AtomicUsize, Ordering},
    };
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let root = std::env::temp_dir().join(format!(
        "crt-claim-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&root).unwrap();
    let write = |name: &str, value: serde_json::Value| {
        fs::write(root.join(name), format!("# version 30\n{value}")).unwrap();
    };
    write("test.sav", player);
    write("master.gsav", master);
    write("o.0.0", region);
    fs::create_dir_all(root.join("maps/3.3.0")).unwrap();
    fs::write(
        root.join("maps/3.3.0/100.100.0.map"),
        r#"[{"version":30,"coordinates":[200,200,0],"terrain":[["t_floor",144]]}]"#,
    )
    .unwrap();
    extra(&root);
    let d = &data().data;
    let parsed = BnSave::load_world(&root.join("test.sav"), d);
    fs::remove_dir_all(root).unwrap();
    parsed.unwrap()
}

fn imported(save: &BnSave, seed: u64) -> World<'static> {
    let d = &data().data;
    let mut w = save.build_nearby(d).unwrap();
    w.import_bn_save(save).unwrap();
    w.enable_vehicles(d.vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    save.populate_nearby(&mut w).unwrap();
    rules(&mut w, Some(save), seed);
    w.enable_mission_claims().unwrap();
    w
}

fn generated(job: &str, seed: u64) -> World<'static> {
    let d = data();
    let (catalog, owner) = d
        .data
        .community_catalog()
        .unwrap()
        .with_mission_chains(job, None, d.data, d.maps, 42)
        .unwrap();
    speaker(&catalog, owner.as_deref().unwrap(), seed, false)
}

fn speaker(catalog: &CommunityCatalog, owner: &str, seed: u64, guaranteed: bool) -> World<'static> {
    let d = data();
    let mut w = base(catalog, owner);
    let mut profile = CharacterProfile::valley(Survivor::new(d.data), 0);
    if guaranteed {
        profile.traits.insert("DEBUG_MIND_CONTROL".into());
    }
    w.set_survivor(profile.survivor(d.data)).unwrap();
    w.enable_training(&profile).unwrap();
    w.enable_mutations(&[]).unwrap();
    rules(&mut w, None, seed);
    w
}

fn bytes(w: &World<'_>) -> Vec<u8> {
    serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
}

fn resume(start: &World<'static>, w: &World<'static>) -> World<'static> {
    let mut copy = start.clone();
    let saved = bytes(w);
    copy.restore_snapshot(&serde_json::from_slice(&saved).unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&copy), saved);
    copy
}

/// At 99 of 100 kills the imported NPC and avatar have equal talk skill.
/// The same 50% trial must preserve the count and survive both outcomes.
#[test]
fn mission_claim_native_last_kill_is_not_recorded_as_a_death() {
    for (seed, success) in [(1, true), (3, false)] {
        let start = native(seed, 0, 0, 99);
        let mut w = start.clone();
        let offer = w.npc(1).unwrap().quest.as_ref().unwrap();
        assert_eq!(offer.kills, 99);
        assert_eq!(w.mission_claim_chance(1, 0), Some(50));
        let report = w.interact_npc(1, NpcAction::ClaimVictory).unwrap();
        let result = report.claim.unwrap();
        assert_eq!(
            (result.success, result.chance, result.practice),
            (success, 50, if success { 5 } else { 7 })
        );
        assert_eq!(w.last_mission_claim(1), Some(&result));
        let n = w.npc(1).unwrap();
        let original = n.quest.as_ref().unwrap();
        assert_eq!((original.kills, original.native_uid), (99, Some(7)));
        assert_eq!(
            original.status,
            if success {
                QuestStatus::Completed
            } else {
                QuestStatus::Active
            }
        );
        assert_eq!(n.other_quests.len(), 1);
        assert_eq!(n.other_quests[0].id, TRACKER);
        assert_eq!(w.mission_claim_exposed(1, 0), !success);
        assert_eq!(w.mission_claim_chance(1, 0), None);
        assert_eq!(report.completed.as_deref(), success.then_some(ZOMBIES));
        if !success {
            let o = &w.mission_opinions().unwrap()[&1];
            assert_eq!((o.trust, o.value, o.anger), (-5, -1, 5));
            assert_eq!(report.credit, 97);
            assert!(w.mission_trade_credit_at(1, 0).is_none());
            assert!(!w.can_decline_payment(1, 0));
        }
        let mut w = resume(&start, &w);
        let before = bytes(&w);
        assert!(w.interact_npc(1, NpcAction::ClaimVictory).is_err());
        assert!(w.interact_npc(1, NpcAction::Abandon).is_err());
        assert!(!w.mission_target_available(1, 1));
        assert!(w.interact_npc_quest(1, 1, NpcAction::Accept).is_err());
        assert_eq!(before, bytes(&w));
    }
}

/// Intelligence 35 and perception 30 add 49 points to the even chance. The
/// report records both abilities, so the save after it must load as well.
#[test]
fn mission_claim_counts_abilities_above_twenty() {
    let start = speaking(1, 0, 0, 99, [35, 30]);
    let mut w = start.clone();
    assert_eq!(w.mission_claim_chance(1, 0), Some(99));
    w.interact_npc(1, NpcAction::ClaimVictory).unwrap();
    let saved = String::from_utf8(bytes(&w)).unwrap();
    assert!(saved.contains(r#""intelligence":35,"perception":30"#));
    resume(&start, &w);
}

/// Open a generated hunt with the new rules and check the old campaign,
/// inactive offer and post-claim follow-up never expose the action.
#[test]
fn mission_claim_generated_hunt_unlocks_the_tracker_once() {
    let mut start = generated(ZOMBIES, 3);
    let mut old = start.clone();
    old.interact_npc(1, NpcAction::Accept).unwrap();
    assert_eq!(old.mission_claim_chance(1, 0), None);
    assert!(old.interact_npc(1, NpcAction::ClaimVictory).is_err());
    assert!(!String::from_utf8(bytes(&old))
        .unwrap()
        .contains("\"claims\""));
    start.enable_mission_claims().unwrap();
    assert_eq!(start.mission_claim_chance(1, 0), None);
    let mut w = start.clone();
    w.interact_npc(1, NpcAction::Accept).unwrap();
    let mut w = resume(&start, &w);
    assert!(w.mission_claim_chance(1, 0).is_some());
    w.interact_npc(1, NpcAction::ClaimVictory).unwrap();
    assert_eq!(w.npc_quest(1).unwrap().id, TRACKER);
    assert_eq!(w.mission_claim_chance(1, 0), None);
    let copy = resume(&start, &w);
    assert_eq!(copy.last_mission_claim(1), w.last_mission_claim(1));
}

/// A caught lie reaches TALK_DONE at the aggression threshold. The NPC
/// attacks instead of clearing the assignment or making a follow-up offer.
#[test]
fn mission_claim_hostility_stops_the_speaker_before_the_apology() {
    for (aggression, hostile) in [(-1, false), (0, true), (1, true)] {
        let start = native(3, aggression, 15, 99);
        let mut w = start.clone();
        let report = w.interact_npc(1, NpcAction::ClaimVictory).unwrap();
        assert!(!report.claim.unwrap().success);
        assert_eq!(report.message.is_empty(), hostile);
        let copy = resume(&start, &w);
        let n = copy.npc(1).unwrap();
        assert_eq!(n.hostile, hostile);
        assert_eq!(n.other_quests.is_empty(), hostile);
        assert_eq!(n.quest.as_ref().unwrap().status, QuestStatus::Active);
        assert_eq!(copy.mission_claim_exposed(1, 0), !hostile);
    }
}

/// A real hundredth kill removes the lie option. An invalid attempt must
/// neither consume the actual reward nor change the player's speech exercise.
#[test]
fn mission_claim_refuses_an_already_complete_native_hunt() {
    let mut w = native(1, 0, 0, 100);
    assert_eq!(w.mission_claim_chance(1, 0), None);
    let before = bytes(&w);
    assert!(w.interact_npc(1, NpcAction::ClaimVictory).is_err());
    assert_eq!(before, bytes(&w));
    let r = w.interact_npc(1, report()).unwrap();
    assert!(r.claim.is_none());
    assert_eq!(r.completed.as_deref(), Some(ZOMBIES));
}

/// Removing the trial or changing the roll, opinion, or practice in a saved
/// report must be rejected atomically, even if the journal entry still exists.
#[test]
fn mission_claim_replays_the_trial_and_rejects_changed_receipts() {
    let start = native(3, 0, 0, 99);
    let mut w = start.clone();
    w.interact_npc(1, NpcAction::ClaimVictory).unwrap();
    let full = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    for pointer in [
        "/claims/records/0/result/chance",
        "/claims/records/0/result/practice",
        "/claims/records/0/kills",
        "/history/0/claim/speech",
        "/standing/opinions/1/trust",
    ] {
        let mut edited = full.clone();
        let n = edited["community"]["events"].pointer_mut(pointer).unwrap();
        *n = json!(n.as_i64().unwrap() + 1);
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

/// A lie about an unvisited bay still runs the end script. The merchant
/// opens the doors on the first visit, with all the live zombies inside.
#[test]
fn mission_claim_defers_an_unvisited_bay_without_fabricating_kills() {
    let job = "MISSION_FREE_MERCHANTS_EVAC_1";
    let d = data();
    let (catalog, owner) = d
        .data
        .community_catalog()
        .unwrap()
        .clone()
        .with_back_bay(Some(job), d.data)
        .unwrap()
        .with_mission_chains(job, None, d.data, d.maps, 42)
        .unwrap();
    let bay = Building::mission_route(d.data, d.maps, &catalog, job, 42)
        .unwrap()
        .remove(0);
    let mut start = speaker(&catalog, owner.as_deref().unwrap(), 1, true);
    start.enable_mission_claims().unwrap();
    let mut w = start.clone();
    w.interact_npc(1, NpcAction::Accept).unwrap();
    assert_eq!(w.mission_claim_chance(1, 0), Some(100));
    let reward = w.interact_npc(1, NpcAction::ClaimVictory).unwrap();
    assert_eq!(reward.received.len(), 25);
    assert_eq!(reward.claim.unwrap().practice, 0);
    assert_eq!(w.npc_quest(1).unwrap().id, "MISSION_FREE_MERCHANTS_EVAC_2");
    let mut w = resume(&start, &w);
    let floor = bay.fresh(0).unwrap();
    let alive = floor.monsters().len();
    assert!(alive > 0);
    w.enter_zone_at("east", Some(floor), bay.gate(Direction::West).unwrap())
        .unwrap();
    w.populate_residents(bay.sections(0), 42).unwrap();
    let w = restore(&w, &bay, &start);
    assert_eq!(w.monsters().len(), alive);
    let section = w.map().section.as_ref().unwrap();
    for x in 0..=1 {
        let at = section.translate(Point { x, y: 23 }).unwrap();
        assert_eq!(w.map().at(at).unwrap().terrain.id, "t_floor");
    }
}

/// Once the bandit camp exists, either result may replace the assignment.
/// Keep the living target and its role on the parked floor after reload.
#[test]
fn mission_claim_preserves_the_parked_assassination_target() {
    let job = "MISSION_FREE_MERCHANTS_EVAC_2";
    let d = data();
    let (catalog, owner) = d
        .data
        .community_catalog()
        .unwrap()
        .with_mission_chains(job, None, d.data, d.maps, 42)
        .unwrap();
    let camp = Building::mission_route(d.data, d.maps, &catalog, job, 42)
        .unwrap()
        .remove(0);
    for guaranteed in [true, false] {
        let mut start = speaker(&catalog, owner.as_deref().unwrap(), 42, guaranteed);
        start.enable_mission_claims().unwrap();
        let mut w = start.clone();
        w.interact_npc(1, NpcAction::Accept).unwrap();
        w.enter_zone_at(
            "east",
            Some(camp.fresh(0).unwrap()),
            camp.gate(Direction::West).unwrap(),
        )
        .unwrap();
        w.populate_residents(camp.sections(0), 42).unwrap();
        let n = w
            .npcs()
            .find(|n| n.field_role.as_deref() == Some(job))
            .unwrap()
            .clone();
        assert!(n.alive());
        w.enter_zone("valley", None).unwrap();
        let r = w.interact_npc(1, NpcAction::ClaimVictory).unwrap();
        assert_eq!(r.claim.unwrap().success, guaranteed);
        let copy = restore(&w, &camp, &start);
        let after = copy.npc(n.id).unwrap();
        assert_eq!(
            (after.hp, after.position, after.hostile, &after.field_role),
            (n.hp, n.position, n.hostile, &n.field_role)
        );
    }
}
