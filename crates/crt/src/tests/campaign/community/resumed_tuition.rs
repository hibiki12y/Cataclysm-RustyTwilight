//! Use normal W and Z confirmations at a teacher's side after a BN import.
use super::style_training::{imported_student, panel};
use super::*;
use crate::{controls::CommunityInput, mission::CampaignRules};
use crt_core::community::NpcAction;
use serde_json::json;

fn suspended(rules: CampaignRules, credit: i32, style: bool, paused: bool) -> Session<'static> {
    imported_student(rules, |player, npc| {
        npc["chatbin"]["first_topic"] = json!("TALK_REFUGEE_Uyen_1");
        npc["op_of_u"] = json!({"owed":credit});
        player["skills"] = json!({"speech":{"level":1,"exercise":73}});
        let (name, total, remaining) = if style {
            ("style_karate", 180000, 21)
        } else {
            ("speech", 8500, 6681)
        };
        let lesson = json!({"type":"ACT_TRAIN","index":2,"name":name,"actor":null,
            "moves_total":total,"moves_left":remaining,"values":[1]});
        if paused {
            player["activity"] = json!({"type":"ACT_NULL"});
            player["backlog"] = json!([lesson]);
        } else {
            player["activity"] = lesson;
        }
    })
}

/// Ask the original teacher to resume the paused speech lesson. A payment
/// buys the remaining work once, preserves the job and survives a reload.
#[test]
fn resumed_tuition_charges_once_without_resetting_work() {
    let new_game = || suspended(CampaignRules::ResumedTuition, 5000, false, true);
    let mut run = new_game();
    let before = crate::report(&run.mission);
    run.replay("\"yjw").unwrap();
    let mut run = resume(&run);
    let info = run.community_info();
    assert_eq!(info["private_training"]["resume"], true);
    assert_eq!(info["private_training"]["tuition"], 4000);
    assert_eq!(info["selected_skill"], "speech");
    assert_eq!(info["remaining_moves"], 6700);
    assert_eq!(info["teachable_skills"].as_array().unwrap().len(), 1);
    assert!(info.get("teachable_styles").is_none());
    panel(
        &run,
        &[
            ("중단한 수업", "Paused lesson"),
            ("1819/8500", "1819/8500"),
            ("수업료 4000¢", "Tuition 4000¢"),
            ("Z 무료 계속", "Z resume free"),
        ],
    );
    assert_eq!(run.mission.world.npc(1).unwrap().credit, 5000);
    let mut wrong = run.mission.world.clone();
    assert!(wrong
        .interact_npc(
            1,
            NpcAction::PrivateStyle {
                style: "style_karate".into()
            }
        )
        .is_err());
    assert_eq!(wrong.elapsed_moves(), 0);
    assert_eq!(wrong.npc(1).unwrap().credit, 5000);
    run.key('.').unwrap();
    let mut run = resume(&run);
    let world = &run.mission.world;
    assert_eq!(world.npc(1).unwrap().credit, 1000);
    assert_eq!(world.elapsed_moves(), 3100);
    assert_eq!(world.pending_lesson(1).unwrap().remaining(), 3681);
    assert!(world.private_training(1).is_none());
    assert_eq!(
        run.mission.community_report().unwrap().input,
        CommunityInput::PrivateLesson
    );
    run.replay("\"z.\"z.").unwrap();
    let run = resume(&run);
    let world = &run.mission.world;
    assert_eq!(world.elapsed_moves(), 6800);
    assert_eq!(world.training().unwrap().practice["speech"], 273);
    let account = &world.training_accounts().unwrap()[&1];
    assert_eq!((account.spent, account.lessons), (4000, 1));
    assert_eq!(
        crate::report(&run.mission)["npcs"][0]["quest"],
        before["npcs"][0]["quest"]
    );
    let mut again = new_game();
    again.replay(run.commands()).unwrap();
    assert_eq!(crate::report(&again.mission), crate::report(&run.mission));
}

/// The free continuation path works even when a teacher would charge more
/// credit than the player owns. Active imports and older saves never prompt.
#[test]
fn resumed_tuition_keeps_free_continuation_and_old_rules() {
    for (rules, paused) in [
        (CampaignRules::ResumedTuition, false),
        (CampaignRules::MissionIdentities, true),
        (CampaignRules::ResumedTuition, true),
    ] {
        let mut run = suspended(rules, 3999, false, paused);
        run.key('"').unwrap();
        if paused && rules == CampaignRules::ResumedTuition {
            run.key('w').unwrap();
            assert_eq!(
                run.community_info()["private_training"]["can_afford"],
                false
            );
            assert!(run.key('.').is_err());
            assert_eq!(run.mission.world.elapsed_moves(), 0);
        } else {
            assert!(run.mission.world.private_training(1).is_none());
            assert!(run.key('w').is_err());
        }
        run.replay("z.").unwrap();
        let run = resume(&run);
        assert_eq!(run.mission.world.elapsed_moves(), 3000);
        assert_eq!(run.mission.world.npc(1).unwrap().credit, 3999);
        assert!(run.mission.world.private_training(1).is_none());
        assert_eq!(
            run.mission.world.pending_lesson(1).unwrap().remaining(),
            3681
        );
    }
}

/// A style already being studied is absent from the fresh offers. W must
/// still pick its exact identifier and consume only the final 21 moves.
#[test]
fn resumed_tuition_restores_the_suspended_style_only() {
    let mut run = suspended(CampaignRules::ResumedTuition, 800, true, true);
    run.replay("\"w").unwrap();
    let mut run = resume(&run);
    let info = run.community_info();
    assert_eq!(info["selected_style"], "style_karate");
    assert_eq!(info["private_training"]["tuition"], 800);
    assert_eq!(info["remaining_moves"], 100);
    assert_eq!(info["teachable_styles"].as_array().unwrap().len(), 1);
    assert!(info["teachable_skills"].as_array().unwrap().is_empty());
    run.key('.').unwrap();
    let run = resume(&run);
    let world = &run.mission.world;
    assert_eq!(world.elapsed_moves(), 200);
    assert!(world.known_styles().any(|s| s.id == "style_karate"));
    assert_eq!(world.martial_style().unwrap().id, "style_judo");
    assert_eq!(world.npc(1).unwrap().credit, 0);
    assert_eq!(world.training().unwrap().practice["speech"], 73);
}

/// Validate a normal purchase first, then alter its recorded booking, balance,
/// or pause marker. A checkpoint may not turn payment into a second offer.
#[test]
fn resumed_tuition_rejects_forged_bookings_and_reopened_pauses() {
    let mut run = suspended(CampaignRules::ResumedTuition, 5000, false, true);
    let initial = run.mission.world.clone();
    run.replay("\"w.").unwrap();
    let saved = serde_json::to_value(run.mission.world.snapshot().unwrap()).unwrap();
    let restore = |value| {
        initial
            .clone()
            .restore_snapshot(&serde_json::from_value(value).unwrap(), |_| unreachable!())
    };
    restore(saved.clone()).unwrap();
    let events = &saved["community"]["events"];
    assert_eq!(
        events["history"][0]["phase"]["private"]["start"]["resume"],
        true
    );
    for (path, replacement) in [
        (
            "/community/events/history/0/phase/private/start/resume",
            json!(false),
        ),
        (
            "/community/events/history/0/phase/private/start/price",
            json!(3999),
        ),
        ("/community/events/private/accounts/1/spent", json!(0)),
        ("/community/events/lessons/1/worked", json!(3000)),
    ] {
        let mut value = saved.clone();
        *value.pointer_mut(path).unwrap() = replacement;
        assert!(restore(value).is_err(), "{path}");
    }
    let mut reopened = saved;
    reopened["community"]["events"]["lessons"]["1"]["paused"] = json!(true);
    assert!(restore(reopened).is_err());
}

/// A BN backlog does not grant a missing conversation route. The original
/// evacuation doctor can still finish an imported class through free Z.
#[test]
fn resumed_tuition_requires_an_existing_teacher_route() {
    let mut run = imported_student(CampaignRules::ResumedTuition, |player, npc| {
        npc["op_of_u"] = json!({"owed":5000});
        player["activity"] = json!({"type":"ACT_NULL"});
        player["backlog"] = json!([{"type":"ACT_TRAIN","index":2,"name":"speech","actor":null,
            "moves_total":5500,"moves_left":21,"values":[1]}]);
    });
    assert!(run.mission.world.private_training(1).is_none());
    run.key('"').unwrap();
    assert!(run.key('w').is_err());
    run.replay("z.").unwrap();
    let run = resume(&run);
    assert_eq!(run.mission.world.npc(1).unwrap().credit, 5000);
    assert_eq!(run.mission.world.elapsed_moves(), 100);
    assert_eq!(run.mission.world.skill("speech"), 1);
}
