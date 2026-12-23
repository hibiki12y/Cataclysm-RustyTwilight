//! Exercise the private training transaction through imported instructors
//! with two unrelated jobs. Every rejection must leave a byte-identical save.
use super::style_training::{bytes, opening, source};
use super::*;
use crt_core::community::{TrainingBlock, TrainingRoute};

fn teacher(topic: &str, credit: i32, trust: i32) -> BnSave {
    teacher_with(topic, credit, trust, |_| {})
}

/// The same teacher for a student with other abilities.
pub(super) fn teacher_with(
    topic: &str,
    credit: i32,
    trust: i32,
    student: impl FnOnce(&mut Value),
) -> BnSave {
    let files = teacher_files(topic, credit, trust);
    edit_native(&files, "test.sav", |s| student(&mut s["player"]));
    files.load().unwrap()
}

fn teacher_files(topic: &str, credit: i32, trust: i32) -> Files {
    let files = source();
    edit_native(&files, "o.-1.-1", |row| {
        let n = &mut row["npcs"][0];
        n["chatbin"]["first_topic"] = json!(topic);
        n["skills"] = json!({"speech":{"level":5},"barter":{"level":2}});
        n["op_of_u"] = json!({"owed":credit,"trust":trust});
        n["faction_api_ver"] = json!(2);
        if topic == "TALK_FRIEND" {
            n["my_fac"] = json!("your_followers");
            n["attitude"] = json!(3);
        }
    });
    files
}

pub(super) fn start_class(save: &BnSave) -> World<'static> {
    let mut w = opening(save, true);
    w.enable_scripted_rewards().unwrap();
    w.enable_companion_rewards(Some(save)).unwrap();
    w.enable_private_training().unwrap();
    w
}

pub(super) fn reload(w: &World<'_>, save: &BnSave) -> World<'static> {
    let before = bytes(w);
    let mut restored = start_class(save);
    restored
        .restore_snapshot(
            &serde_json::from_slice(&before).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    assert_eq!(bytes(&restored), before);
    restored
}

fn reject(w: &mut World<'_>, action: NpcAction) {
    let before = bytes(w);
    assert!(w.interact_npc(1, action).is_err());
    assert_eq!(bytes(w), before);
}

pub(super) fn study() -> NpcAction {
    NpcAction::PrivateLesson {
        skill: "speech".into(),
    }
}

fn style() -> NpcAction {
    NpcAction::PrivateStyle {
        style: "style_karate".into(),
    }
}

/// Pay twice at one named instructor. The second enrollment may replace
/// the displayed lesson, but never the first award, fees or active quests.
#[test]
fn private_training_skills_styles_and_replayed_balances() {
    let save = teacher("TALK_REFUGEE_Uyen_1", 1800, 0);
    let mut legacy = opening(&save, true);
    assert!(legacy.private_training(1).is_none());
    reject(&mut legacy, study());
    let mut w = start_class(&save);
    let jobs = serde_json::to_value(w.npc(1).unwrap().quests().collect::<Vec<_>>()).unwrap();
    reject(&mut w, NpcAction::AskTraining);
    reject(
        &mut w,
        NpcAction::PrivateStyle {
            style: "style_judo".into(),
        },
    );
    reject(
        &mut w,
        NpcAction::PrivateLesson {
            skill: "unknown".into(),
        },
    );
    assert!(w.interact_npc_quest(1, 1, study()).is_err());
    let report = w.interact_npc(1, study()).unwrap();
    assert_eq!(
        (report.credit, report.received.len(), report.completed),
        (800, 0, None)
    );
    assert!(w.confirms_private_training(1, 0, false));
    assert!(!w.confirms_private_training(1, 0, true));
    assert_eq!(
        w.mission_variables().unwrap().player["npctalk_var_knowledge_flag_Uyen_teach"],
        "yes"
    );
    assert!(w.private_training(1).is_none());
    let mut w = reload(&w, &save);
    reject(&mut w, style());
    let report = w.interact_npc(1, NpcAction::ResumeLesson).unwrap();
    assert_eq!(report.credit, 800);
    assert_eq!(w.mission_lessons().unwrap()[&1].xp, 100);
    assert_eq!(w.skill("speech"), 1);
    assert_eq!(w.training().unwrap().practice["speech"], 0);
    let mut w = reload(&w, &save);
    reject(&mut w, study());
    assert_eq!(w.private_training(1).unwrap().route, TrainingRoute::Uyen);
    let report = w.interact_npc(1, style()).unwrap();
    assert_eq!(report.credit, 0);
    let mut w = reload(&w, &save);
    w.interact_npc(1, NpcAction::ResumeLesson).unwrap();
    let w = reload(&w, &save);
    let account = &w.training_accounts().unwrap()[&1];
    assert_eq!(
        (account.spent, account.lessons, account.attempts),
        (1800, 2, 0)
    );
    assert_eq!(w.skill("speech"), 1);
    assert_eq!(w.training().unwrap().practice["speech"], 0);
    assert!(w.pending_lesson(1).unwrap().is_style());
    assert_eq!(
        serde_json::to_value(w.npc(1).unwrap().quests().collect::<Vec<_>>()).unwrap(),
        jobs
    );
}

/// Try edited amounts, route, accounting totals and a second copy of the
/// student's prepayment. Replaying the original ledger must reject each one.
#[test]
fn private_training_rejects_refunds_and_forged_receipts() {
    let save = teacher("TALK_REFUGEE_Uyen_1", 1875, 0);
    let mut w = start_class(&save);
    w.interact_npc(1, study()).unwrap();
    let original = bytes(&reload(&w, &save));
    for (path, value) in [
        (
            "/community/events/history/0/phase/private/start/price",
            json!(0),
        ),
        (
            "/community/events/history/0/phase/private/start/route",
            json!("ally"),
        ),
        ("/community/events/history/0/lesson/teacher", json!(6)),
        ("/community/events/private/accounts/1/spent", json!(2000)),
        (
            "/community/events/private/accounts/1/blocked_until",
            json!(0),
        ),
        ("/community/npcs/0/credit", json!(1875)),
        ("/community/events/lessons/1/worked", json!(5500)),
    ] {
        let mut edited: Value = serde_json::from_slice(&original).unwrap();
        *edited.pointer_mut(path).unwrap_or_else(|| panic!("{path}")) = value;
        let mut fresh = start_class(&save);
        let before = bytes(&fresh);
        let result =
            fresh.restore_snapshot(&serde_json::from_value(edited).unwrap(), |_| unreachable!());
        assert!(result.is_err(), "{path}");
        assert_eq!(bytes(&fresh), before);
    }
}

/// A successful trial opens the list and survives reloading at the same
/// instant. Waiting a turn closes that opportunity. Refusal costs an hour,
/// and a completed ally lesson starts a six-hour wait with no debit.
#[test]
fn private_training_ally_permission_expires_and_respects_cooldowns() {
    for (trust, success) in [(-30, false), (30, true)] {
        let save = teacher("TALK_FRIEND", -340, trust);
        let mut w = start_class(&save);
        let offer = w.private_training(1).unwrap();
        assert_eq!(offer.route, TrainingRoute::Ally);
        assert_eq!(offer.chance, Some(if success { 100 } else { 0 }));
        reject(&mut w, study());
        w.interact_npc(1, NpcAction::AskTraining).unwrap();
        assert!(w.confirms_private_training(1, 0, true));
        let mut w = reload(&w, &save);
        let account = &w.training_accounts().unwrap()[&1];
        assert_eq!(account.attempts, 1);
        assert_eq!(account.last_request.unwrap().success, success);
        reject(&mut w, NpcAction::AskTraining);
        if success {
            assert!(w.private_training(1).unwrap().chance.is_none());
            let mut delayed = w.clone();
            delayed.advance_time(100).unwrap();
            reject(&mut delayed, study());
            let when = w.elapsed_moves();
            w.interact_npc(1, study()).unwrap();
            w.interact_npc(1, NpcAction::ResumeLesson).unwrap();
            let w = reload(&w, &save);
            let account = &w.training_accounts().unwrap()[&1];
            assert_eq!(
                (account.blocked_until, account.spent, account.lessons),
                (when + 2160000, 0, 1)
            );
            assert_eq!(w.npc(1).unwrap().balance(), -340);
            assert_eq!(
                w.private_training(1).unwrap().blocked,
                Some(TrainingBlock::Cooldown)
            );
        } else {
            assert_eq!(w.training_accounts().unwrap()[&1].blocked_until, 360000);
            assert_eq!(
                w.private_training(1).unwrap().blocked,
                Some(TrainingBlock::Cooldown)
            );
            assert!(w.training().unwrap().practice["speech"] > 0);
            reject(&mut w, study());
        }
    }
}

/// Foodperson records one permanent reply on the resident. The +2
/// dialogue modifiers affect the roll, so neither result grants reputation.
#[test]
fn private_training_foodperson_remembers_the_first_answer() {
    for (trust, success) in [(-30, false), (30, true)] {
        let save = teacher("TALK_TRUE_FOODPERSON", 800, trust);
        let mut w = start_class(&save);
        let old = serde_json::to_value(w.mission_opinions()).unwrap();
        w.interact_npc(1, NpcAction::AskTraining).unwrap();
        let mut w = reload(&w, &save);
        let flag = if success {
            "npc_success_training"
        } else {
            "npc_failed_training"
        };
        let key = format!("npctalk_var_dialogue_foodperson_{flag}");
        assert_eq!(w.mission_variables().unwrap().residents[&1][&key], "yes");
        assert_eq!(serde_json::to_value(w.mission_opinions()).unwrap(), old);
        reject(&mut w, NpcAction::AskTraining);
        if success {
            let report = w.interact_npc(1, style()).unwrap();
            assert_eq!(report.credit, 0);
            assert!(reload(&w, &save).pending_lesson(1).unwrap().is_style());
        } else {
            assert_eq!(
                w.private_training(1).unwrap().blocked,
                Some(TrainingBlock::Refused)
            );
            reject(&mut w, style());
        }
    }
}

/// An ally who refuses a lesson refuses it for an hour, no matter whether the
/// player asked in a talk or with the order for it. The other way to ask must
/// not open while the refusal lasts, also after loading, and both open later.
#[test]
fn private_training_refusal_counts_for_every_way_to_ask() {
    const ASK: &str = "Can you teach me anything?";
    let say = |w: &mut World<'_>, text: &str| {
        let view = w.conversation(1).unwrap();
        let reply = view.replies.iter().position(|r| r.text == text);
        let reply = reply.unwrap_or_else(|| panic!("no {text:?} in {view:#?}"));
        let reply = NpcAction::Reply(reply);
        w.interact_npc(1, reply).unwrap();
        w.conversation(1).unwrap().topic
    };
    let refused =
        |w: &World<'_>| w.private_training(1).unwrap().blocked == Some(TrainingBlock::Cooldown);
    let files = teacher_files("TALK_FRIEND", -340, -30);
    // A job would be the first thing to talk about.
    edit_native(&files, "test.sav", |s| {
        s["player"]["active_missions"] = json!([]);
    });
    edit_native(&files, "o.-1.-1", |o| {
        o["npcs"][0]["chatbin"] = json!({"first_topic":"TALK_FRIEND"});
    });
    edit_native(&files, "master.gsav", |master| {
        master["active_missions"] = json!([]);
    });
    let save = files.load().unwrap();
    for talk in [false, true] {
        let mut w = start_class(&save);
        if talk {
            w.interact_npc(1, NpcAction::Open).unwrap();
            assert_eq!(say(&mut w, ASK), "TALK_TRAIN_PERSUADE");
            assert_eq!(say(&mut w, "Come on, we're friends."), "TALK_DENY_PERSONAL");
        } else {
            w.interact_npc(1, NpcAction::AskTraining).unwrap();
        }
        let mut w = reload(&w, &save);
        assert!(refused(&w));
        reject(&mut w, NpcAction::AskTraining);
        w.interact_npc(1, NpcAction::Leave).ok();
        w.interact_npc(1, NpcAction::Open).unwrap();
        assert_eq!(say(&mut w, ASK), "TALK_DENY_TRAIN");
        w.interact_npc(1, NpcAction::Leave).unwrap();
        w.advance_time(360_000).unwrap();
        let mut w = reload(&w, &save);
        assert!(!refused(&w));
        w.interact_npc(1, NpcAction::Open).unwrap();
        assert_eq!(say(&mut w, ASK), "TALK_TRAIN_PERSUADE");
    }
}
