//! Exercise assignment, hand-in, teaching and resumption through public actions.
use super::*;
use crt_core::{character::CharacterProfile, Survivor};

fn reply() -> Value {
    json!({"topic":"TALK_TRAIN","condition":{"and":[
        "mission_has_generic_rewards",{"or":["npc_train_skills","npc_train_styles"]}
    ]}})
}

fn opening(response: Value, teacher: u8, student: u8) -> World<'static> {
    let defs = CommunityCatalog::from_json(&json!([
        {"type":"skill","id":"speech","name":"Speech"},
        {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1,"power":5},
        {"type":"npc_class","id":"helper","name":"helper",
         "skills":[{"skill":"speech","level":{"constant":teacher}}]},
        {"type":"npc","id":"guardian","class":"helper","faction":"camp","mission_offered":"job"},
        {"type":"talk_topic","id":"TALK_MISSION_SUCCESS","responses":[response]},
        {"type":"mission_definition","id":"job","value":14400,"goal":"MGOAL_FIND_ITEM",
         "item":"rock","followup":"next"},
        {"type":"mission_definition","id":"next","value":1200,"goal":"MGOAL_FIND_ITEM","item":"rock"}
    ]).to_string()).unwrap();
    let data = &checkout().0;
    let mut w = blank(data);
    let mut profile = CharacterProfile::valley(Survivor::new(data), 0);
    profile.skills.insert("melee".into(), 0);
    profile.skills.insert("speech".into(), student);
    w.set_survivor(profile.survivor(data)).unwrap();
    w.enable_training(&profile).unwrap();
    w.enable_community(&defs).unwrap();
    w.spawn_npc("guardian", p(1)).unwrap();
    w.enable_mission_events(None).unwrap();
    w.enable_mission_rewards().unwrap();
    w.enable_mission_payments(5).unwrap();
    w.enable_mission_standing(5).unwrap();
    w.enable_teacher_skills(5).unwrap();
    w.enable_mission_training().unwrap();
    w
}

fn train(skill: &str) -> NpcAction {
    NpcAction::Train {
        skills: BTreeMap::new(),
        skill: skill.into(),
    }
}

fn hand_in(w: &mut World<'_>) {
    w.interact_npc(1, NpcAction::Accept).unwrap();
    w.place_single_by_id(p(1), "rock").unwrap();
    w.interact_npc(1, train("speech")).unwrap();
}

/// Save after the first 30 seconds. Completing the lesson must not report
/// the new job, draw payment or apply the original faction gain again.
#[test]
fn mission_training_resumes_the_same_teacher_without_completing_the_next_job() {
    let mut w = opening(reply(), 5, 0);
    let original = w.clone();
    hand_in(&mut w);
    let pending = w.pending_lesson(1).unwrap();
    assert_eq!(pending.mission.as_deref(), Some("job"));
    assert_eq!(
        (pending.worked, pending.required, pending.xp),
        (3000, 5500, 0)
    );
    assert_eq!(w.lesson_duration(pending), 2500);
    assert_eq!(w.skill("speech"), 0);
    assert_eq!(w.npc_quest(1).unwrap().id, "next");
    assert_eq!(w.npc(1).unwrap().credit, 0);
    assert!(w.volunteer_opinions().is_none());
    let opinion = w.mission_opinions().unwrap()[&1];
    let rep = w.reputation("camp").unwrap();
    let mut loaded = original.clone();
    loaded
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&loaded), bytes(&w));
    for world in [&mut w, &mut loaded] {
        let report = world.interact_npc(1, NpcAction::ResumeLesson).unwrap();
        assert_eq!(report.elapsed, 2500);
        assert_eq!(report.completed, None);
        assert_eq!(world.npc_quest(1).unwrap().id, "next");
        assert_eq!(
            world.npc(1).unwrap().quest.as_ref().unwrap().status,
            QuestStatus::Offered
        );
        let lesson = &world.mission_lessons().unwrap()[&1];
        assert_eq!(lesson.finished_at, Some(world.elapsed_moves()));
        assert_eq!(lesson.xp, 100);
        assert_eq!(world.skill("speech"), 1);
        assert_eq!(world.training().unwrap().experience, 100);
        assert_eq!(world.npc(1).unwrap().credit, 0);
        assert_eq!(world.mission_opinions().unwrap()[&1], opinion);
        assert_eq!(world.reputation("camp"), Some(rep));
        for action in [NpcAction::ResumeLesson, train("speech"), complete()] {
            let before = bytes(world);
            assert!(world.interact_npc(1, action).is_err());
            assert_eq!(bytes(world), before);
        }
    }
    assert_eq!(bytes(&loaded), bytes(&w));
    let mut restored = original;
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&restored), bytes(&w));
}

/// Two reports can buy the same skill before it levels up. Restoring
/// must account for both awards even after the second replaces the first.
#[test]
fn mission_training_checks_combined_exercise_for_two_jobs() {
    let mut w = opening(reply(), 5, 2);
    let start = w.clone();
    for total in [300, 600] {
        hand_in(&mut w);
        for _ in 0..4 {
            if w.pending_lesson(1).is_none() {
                break;
            }
            w.interact_npc(1, NpcAction::ResumeLesson).unwrap();
        }
        assert_eq!(w.skill("speech"), 2);
        assert_eq!(w.training().unwrap().practice["speech"], total);
        let mut restored = start.clone();
        restored
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(bytes(&w), bytes(&restored));
    }
    let mut tampered: Value = serde_json::from_slice(&bytes(&w)).unwrap();
    assert_eq!(tampered["training"]["practice"]["speech"], 600);
    tampered["training"]["practice"]["speech"] = json!(300);
    let mut restored = start;
    assert!(restored
        .restore_snapshot(
            &serde_json::from_value(tampered).unwrap(),
            |_| unreachable!()
        )
        .is_err());
}

/// A missing response, an extra script, a capped student or a tutor at
/// the same level never authorizes a lesson. Failed payment consumes nothing.
#[test]
fn mission_training_checks_teacher_offer_goal_and_level_before_spending() {
    let mut scripted = reply();
    scripted["effect"] = json!("clear_mission");
    for (response, teacher, student) in [
        (Value::Null, 5, 0),
        (scripted, 5, 0),
        (reply(), 1, 1),
        (reply(), 12, 10),
        (reply(), 60, 0),
    ] {
        let mut w = opening(response, teacher, student);
        w.interact_npc(1, NpcAction::Accept).unwrap();
        w.place_single_by_id(p(1), "rock").unwrap();
        assert!(!w.offers_lesson(1, 0));
        let before = bytes(&w);
        assert!(w.interact_npc(1, train("speech")).is_err());
        assert_eq!(bytes(&w), before);
    }
    let mut w = opening(reply(), 5, 0);
    assert!(!w.offers_lesson(1, 0));
    w.interact_npc(1, NpcAction::Accept).unwrap();
    assert!(w.offers_lesson(1, 0));
    let before = bytes(&w);
    assert!(w.interact_npc(1, train("speech")).is_err());
    assert_eq!(bytes(&w), before);
    w.place_single_by_id(p(1), "rock").unwrap();
    let before = bytes(&w);
    assert!(w.interact_npc(1, train("melee")).is_err());
    assert_eq!(bytes(&w), before);
}

/// Replay the hand-in and every teaching interval. No checksum is involved
/// here, so a forged tutor, clock or award must fail the world validator.
#[test]
fn mission_training_rejects_edited_timing_progress_teacher_and_reward() {
    let mut w = opening(reply(), 5, 0);
    let start = w.clone();
    hand_in(&mut w);
    let partial = bytes(&w);
    for (path, change) in [
        ("/history/1/lesson/teacher", json!(6)),
        ("/history/1/lesson/student", json!(1)),
        ("/history/1/lesson/skill", json!("dodge")),
        ("/history/2/giver", json!(2)),
        ("/history/2/at", json!(1)),
        ("/history/2/phase/study/elapsed", json!(2999)),
        ("/history/2/phase/study/intelligence", json!(0)),
        ("/history/2/phase/study/speed", json!(50)),
        ("/history/2/phase/study/melee", json!(5)),
        ("/lessons/1/worked", json!(5500)),
        ("/lessons/1/required", json!(5499)),
        ("/lessons/1/xp", json!(100)),
        ("/lessons/1/last_rate", json!(109)),
        ("/lessons/1/last_session", json!(3300)),
        ("/lessons/1/finished_at", json!(3200)),
        ("/lessons", json!({})),
    ] {
        let mut row: Value = serde_json::from_slice(&partial).unwrap();
        *row["community"]["events"].pointer_mut(path).unwrap() = change;
        let mut fresh = start.clone();
        assert!(
            fresh
                .restore_snapshot(&serde_json::from_value(row).unwrap(), |_| unreachable!())
                .is_err(),
            "{path}"
        );
        assert_eq!(bytes(&fresh), bytes(&start));
    }
    for mut different in [opening(reply(), 6, 0), opening(Value::Null, 5, 0)] {
        assert!(different
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .is_err());
    }
    w.interact_npc(1, NpcAction::ResumeLesson).unwrap();
    let mut completed: Value = serde_json::from_slice(&bytes(&w)).unwrap();
    completed["training"] = serde_json::from_slice::<Value>(&partial).unwrap()["training"].clone();
    let mut restored = start;
    assert!(restored
        .restore_snapshot(
            &serde_json::from_value(completed).unwrap(),
            |_| unreachable!()
        )
        .is_err());
}

/// Let the guard trade blows with an adjacent BN zombie. The activity
/// must stop on detection, without the remaining XP or a second reward.
#[test]
fn mission_training_stops_when_a_zombie_attacks_the_teacher() {
    let mut w = opening(reply(), 5, 0);
    hand_in(&mut w);
    let hp = w.npc(1).unwrap().hp;
    let before = w.pending_lesson(1).unwrap().worked;
    let reputation = w.reputation("camp");
    w.spawn_monster(p(2), "mon_zombie").unwrap();
    let mut elapsed = 0;
    for _ in 0..4 {
        let report = w.interact_npc(1, NpcAction::ResumeLesson).unwrap();
        elapsed += report.elapsed;
        if w.npc(1).unwrap().hp < hp {
            break;
        }
    }
    assert!(w.npc(1).unwrap().hp < hp);
    assert!(elapsed <= 400);
    let pending = w.pending_lesson(1).unwrap();
    assert_eq!((pending.worked, pending.xp), (before, 0));
    assert_eq!(w.skill("speech"), 0);
    assert_eq!(w.npc(1).unwrap().credit, 0);
    assert_eq!(w.reputation("camp"), reputation);
}

/// Use the real Foodperson class and quest. Ten loyalty cards should
/// unlock the direct request, and reloading must keep the same instructor.
#[test]
fn tuition_foodperson_respects_the_loyalty_card_hand_in_after_reload() {
    use crt_core::community::TrainingRoute;
    let opening = |seed| {
        let (data, _, defs) = checkout();
        let mut w = blank(data);
        let profile = CharacterProfile::valley(Survivor::new(data), 0);
        w.set_survivor(profile.survivor(data)).unwrap();
        w.enable_training(&profile).unwrap();
        w.enable_community(defs).unwrap();
        w.spawn_npc("true_foodperson", p(1)).unwrap();
        w.enable_mission_events(None).unwrap();
        w.enable_mission_rewards().unwrap();
        w.enable_mission_payments(seed).unwrap();
        w.enable_mission_standing(seed).unwrap();
        w.enable_scripted_rewards().unwrap();
        w.enable_companion_rewards(None).unwrap();
        w.enable_teacher_skills(seed).unwrap();
        w
    };
    for (seed, success) in [(98, true), (108, false)] {
        let mut w = opening(seed);
        let before = bytes(&w);
        let offer = w.training_offer(1, 0).unwrap();
        assert_eq!(offer.route, TrainingRoute::Foodperson);
        assert!(offer.chance.is_some());
        assert_eq!(offer.resolve(seed, 1, 0), success);
        assert_eq!(w.training_offer(1, 0), Some(offer));
        assert_eq!(before, bytes(&w));
        w.interact_npc(1, NpcAction::Accept).unwrap();
        w.place_item_by_id(p(1), "fp_loyalty_card", 10).unwrap();
        w.interact_npc(1, complete()).unwrap();
        let direct = w.training_offer(1, 0).unwrap();
        assert_eq!((direct.chance, direct.blocked), (None, None));
        assert!(direct.resolve(seed, 1, 0));
        assert_eq!(direct.price(Some(0)), 1000);
        let mut restored = opening(seed);
        restored
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(restored.training_offer(1, 0), Some(direct));
        assert_eq!(restored.teachable_skills(1), w.teachable_skills(1));
    }
}

/// What: a disturbed lesson can go on at once, and one that only reached the
/// end of its half minute leaves no question.
/// Why: the client asks as BN does, but only when something came.
/// How: study beside an enemy that never moves, and in peace.
#[test]
fn a_disturbed_lesson_asks_and_goes_on() {
    use crt_core::{Disturbed, Wave};
    let mut calm = opening(reply(), 5, 0);
    calm.enable_wave(Wave::CURRENT).unwrap();
    let mut w = calm.clone();
    hand_in(&mut calm);
    assert!(!calm.disturbed());

    w.spawn_monster(p(4), "debug_mon").unwrap();
    hand_in(&mut w);
    let worked = |w: &World<'_>| w.pending_lesson(1).map(|lesson| lesson.worked);
    let first = worked(&w).unwrap();
    assert!(first < 3000);
    let rest = w.take_disturbed().unwrap();
    assert_eq!(rest, Disturbed::Lesson { teacher: 1 });
    assert!(w.can_go_on(&rest));
    w.interact_npc(1, NpcAction::ResumeLesson).unwrap();
    assert!(worked(&w).unwrap() > first);
}
