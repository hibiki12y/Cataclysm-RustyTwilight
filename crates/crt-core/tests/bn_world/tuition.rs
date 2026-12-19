use super::*;
use crt_core::community::{TrainingBlock, TrainingRoute};

fn saved_tutor(fields: Value) -> BnSave {
    let files = Files::new();
    edit_native(&files, "test.sav", |s| s["active_monsters"] = json!([]));
    edit_native(&files, "o.-1.-1", |o| {
        let n = &mut o["npcs"][0];
        n["skills"] = json!({"firstaid":{"level":3},"speech":{"level":2,"exercise":40}});
        n["int_cur"] = json!(9);
        n["int_max"] = json!(18);
        n["per_max"] = json!(7);
        n["faction_api_ver"] = json!(2);
        n.as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
    });
    files.load().unwrap()
}

fn lessons(save: &BnSave) -> World<'static> {
    let mut w = event_start(save);
    w.enable_mission_rewards().unwrap();
    w.enable_mission_payments(42).unwrap();
    w.enable_mission_standing(42).unwrap();
    w.enable_scripted_rewards().unwrap();
    w.enable_companion_rewards(Some(save)).unwrap();
    w.enable_teacher_skills(42).unwrap();
    w
}

/// Import a teacher with different current and maximum stats. Check the
/// remaining effect time, opinion adjustments and speech exercise on reload.
#[test]
fn tuition_uses_current_stats_and_the_remaining_native_effect() {
    let save = saved_tutor(json!({
        "my_fac":"your_followers", "attitude":3,
        "op_of_u":{"trust":2,"value":3,"anger":1},
        "effects":{"asked_to_train":{"12":{"eff_type":"asked_to_train",
            "bp":"num_bp","duration":37,"intensity":1}}}
    }));
    let mut w = lessons(&save);
    let until = w.initial_training_cooldowns()[&1];
    assert_eq!(until, 3700);
    let blocked = w.training_offer(1, until).unwrap();
    assert_eq!(blocked.blocked, Some(TrainingBlock::Cooldown));
    assert!(!blocked.resolve(42, 1, 0));
    assert_eq!(blocked.practice(false), 0);
    w.advance_time(3699).unwrap();
    assert_eq!(w.training_offer(1, until), Some(blocked));
    w.advance_time(1).unwrap();
    let offer = w.training_offer(1, until).unwrap();
    assert_eq!(offer.route, TrainingRoute::Ally);
    assert_eq!(offer.blocked, None);
    // Player 16, teacher (9 + 7 + 3 * 2) / 2, plus 8*2 + 3*3 - 6*1.
    assert_eq!(offer.chance, Some(24));
    assert_eq!((offer.practice(true), offer.practice(false)), (7, 10));
    assert_eq!((offer.price(None), offer.price(Some(3))), (0, 0));
    let mut stored = serde_json::to_value(&save).unwrap();
    let record = &stored["nearby"]["actors"]["residents"][0]["state"]["instructor"];
    assert_eq!(record["exercise"]["speech"], 40);
    let restored: BnSave = serde_json::from_value(stored.clone()).unwrap();
    let mut loaded = lessons(&restored);
    loaded
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(loaded.training_offer(1, until), Some(offer));
    assert_eq!(
        loaded.training_rules_hash().unwrap(),
        w.training_rules_hash().unwrap()
    );
    stored["nearby"]["actors"]["residents"][0]["state"]["instructor"]["exercise"]["speech"] =
        json!(900);
    let bad: BnSave = serde_json::from_value(stored).unwrap();
    assert!(bad.build_nearby(data()).is_err());
}

/// Walk through the exact strict BN need thresholds. Food still in the
/// stomach cannot reduce the calorie deficit used by the conversation.
#[test]
fn tuition_checks_ally_needs_but_excludes_temporary_escorts() {
    for (thirst, calories, fatigue, block) in [
        (80, 15891, 191, None),
        (81, 15891, 191, Some(TrainingBlock::Thirst)),
        (80, 15890, 191, Some(TrainingBlock::Hunger)),
        (80, 15891, 192, Some(TrainingBlock::Fatigue)),
    ] {
        let save = saved_tutor(json!({
            "my_fac":"your_followers", "attitude":3,
            "thirst":thirst, "stored_calories":calories,
            "stomach":{"calories":1000}, "fatigue":fatigue
        }));
        let offer = lessons(&save).training_offer(1, 0).unwrap();
        assert_eq!(offer.blocked, block);
    }
    let w = lessons(&saved_tutor(json!({"attitude":3})));
    assert!(w.training_offer(1, 0).is_none());
    assert!(w.training_offer(2, 0).is_none());
}

/// Ask Uyen and Foodperson through their own chat topics. Only a first
/// Foodperson approach needs a roll, and a prior refusal takes precedence.
#[test]
fn tuition_named_tutors_charge_by_student_level_and_remember_dialogue() {
    let save = saved_tutor(json!({
        "chatbin":{"first_topic":"TALK_REFUGEE_Uyen_1"}, "fatigue":250,
        "op_of_u":{"owed":1875}
    }));
    let w = lessons(&save);
    let offer = w.training_offer(1, u64::MAX).unwrap();
    assert_eq!(offer.route, TrainingRoute::Uyen);
    assert!(offer.resolve(42, 1, 0));
    assert_eq!(offer.practice(true), 0);
    assert_eq!(offer.price(None), 800);
    assert_eq!(offer.price(Some(0)), 1000);
    assert_eq!(offer.price(Some(2)), 9000);
    assert_eq!(w.npc(1).unwrap().credit, 1875);
    assert_eq!(w.training_offer(1, 0), Some(offer));
    for (keys, chance, block) in [
        (vec![], Some(25), None),
        (vec!["npc_foodpersons_sharing"], Some(25), None),
        (vec!["npc_success_training"], None, None),
        (vec!["npc_foodperson_impressed"], None, None),
        (
            vec!["npc_success_training", "npc_failed_training"],
            None,
            Some(TrainingBlock::Refused),
        ),
    ] {
        let mut values = json!({});
        for key in &keys {
            values[format!("npctalk_var_dialogue_foodperson_{key}")] = json!("yes");
        }
        let topic = if keys.contains(&"npc_foodperson_impressed") {
            "TALK_FOODPERSON_MAIN"
        } else {
            "TALK_TRUE_FOODPERSON"
        };
        let save = saved_tutor(json!({
            "chatbin":{"first_topic":topic},"values":values
        }));
        let offer = lessons(&save)
            .training_offer(1, u64::MAX)
            .unwrap_or_else(|| panic!("missing {topic} lesson for {keys:?}"));
        assert_eq!(offer.route, TrainingRoute::Foodperson);
        assert_eq!((offer.chance, offer.blocked), (chance, block), "{keys:?}");
        assert!(!offer.free);
        if chance.is_none() {
            assert_eq!(offer.resolve(42, 1, 0), block.is_none());
        }
    }
}

/// Inspecting the lesson list must never consume a roll. Pin both endpoints
/// and verify reproducible outcomes for multiple attempts and residents.
#[test]
fn tuition_rolls_are_repeatable_and_obey_the_chance_limits() {
    let sequence = |id| {
        (0..32)
            .map(|i| TrainingRoute::roll(42, id, i, 50))
            .collect::<Vec<_>>()
    };
    assert_eq!(sequence(1), sequence(1));
    assert_ne!(sequence(1), sequence(2));
    for i in 0..100 {
        assert!(!TrainingRoute::roll(42, 1, i, 0));
        assert!(TrainingRoute::roll(42, 1, i, 100));
    }
}
