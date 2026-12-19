//! Change just the BN reply or the payment record. Both are separate from
//! the older quest definitions and must be validated independently.
use super::*;

fn reply() -> Value {
    json!({
        "topic":"TALK_NONE", "condition":"mission_has_generic_rewards",
        "effect":"clear_mission", "mission_opinion":{"trust":4,"value":3},
        "opinion":{"fear":-1,"anger":-1}
    })
}

fn opening(response: Value, generic: bool, enabled: bool) -> World<'static> {
    let rules = CommunityCatalog::from_json(&json!([
        {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
        {"type":"npc_class","id":"helper","name":"helper"},
        {"type":"npc","id":"guardian","class":"helper","faction":"camp","mission_offered":"job"},
        {"type":"talk_topic","id":"TALK_MISSION_SUCCESS","responses":[response]},
        {"type":"mission_definition","id":"job","value":14400,"goal":"MGOAL_FIND_ITEM",
         "item":"rock","has_generic_rewards":generic}
    ]).to_string()).unwrap();
    let mut w = blank(&checkout().0);
    w.enable_community(&rules).unwrap();
    w.spawn_npc("guardian", p(1)).unwrap();
    w.enable_mission_events(None).unwrap();
    if enabled {
        w.enable_mission_payments(5).unwrap();
    }
    w
}

fn volunteer() -> NpcAction {
    NpcAction::Volunteer {
        skills: BTreeMap::new(),
    }
}

/// Use a square dollar value to avoid rounding ambiguity. Neither a failed
/// hand-in nor a retry may alter the NPC, grant credit or advance the clock.
#[test]
fn mission_payment_rebuilds_the_unpaid_report_and_rejects_changed_history() {
    let mut w = opening(reply(), true, true);
    assert!(!w.can_decline_payment(1, 0));
    w.interact_npc(1, NpcAction::Accept).unwrap();
    assert!(w.can_decline_payment(1, 0));
    assert!(!w.can_decline_payment(1, 1));
    let pending = bytes(&w);
    assert!(w.interact_npc(1, volunteer()).is_err());
    assert_eq!(pending, bytes(&w));
    w.place_single_by_id(p(1), "rock").unwrap();
    let done = w.interact_npc(1, volunteer()).unwrap();
    assert_eq!(done.credit, 0);
    let opinion = w.volunteer_opinions().unwrap()[&1];
    assert_eq!(
        (opinion.trust, opinion.value, opinion.fear, opinion.anger),
        (3, 4, -1, -1)
    );
    assert_eq!(opinion.waived_credit, 14_400);
    assert!(!w.can_decline_payment(1, 0));
    let saved = bytes(&w);
    for retry in [volunteer(), complete()] {
        assert!(w.interact_npc(1, retry).is_err());
        assert_eq!(saved, bytes(&w));
    }
    let mut fresh = opening(reply(), true, true);
    fresh
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(saved, bytes(&fresh));
    for (key, value) in [
        ("/history/1/unpaid", json!(false)),
        ("/payments/opinions/1/trust", json!(4)),
        ("/payments/opinions/1/waived_credit", json!(14401)),
        ("/payments/opinions", json!({})),
        ("/payments", Value::Null),
    ] {
        let mut row: Value = serde_json::from_slice(&saved).unwrap();
        *row["community"]["events"].pointer_mut(key).unwrap() = value;
        let mut fresh = opening(reply(), true, true);
        let before = bytes(&fresh);
        assert!(
            fresh
                .restore_snapshot(&serde_json::from_value(row).unwrap(), |_| unreachable!())
                .is_err(),
            "{key}"
        );
        assert_eq!(before, bytes(&fresh));
    }
    let mut row: Value = serde_json::from_slice(&saved).unwrap();
    row["community"]["events"]["history"][0]["unpaid"] = json!(true);
    assert!(opening(reply(), true, true)
        .restore_snapshot(&serde_json::from_value(row).unwrap(), |_| unreachable!())
        .is_err());
}

/// An incomplete dialogue or an author-only reward cannot offer the generic
/// reply. Older worlds keep their fingerprint when those fields change.
#[test]
fn mission_payment_uses_the_actual_reply_and_preserves_legacy_rules() {
    let baseline = opening(reply(), true, true);
    let mut changed = reply();
    changed["mission_opinion"]["trust"] = json!(5);
    let mut other = opening(changed.clone(), true, true);
    assert!(other
        .restore_snapshot(&baseline.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    assert!(opening(reply(), false, true)
        .restore_snapshot(&baseline.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    assert_eq!(
        bytes(&opening(changed, false, false)),
        bytes(&opening(reply(), true, false))
    );
    let mut missing = reply();
    missing.as_object_mut().unwrap().remove("condition");
    let mut scripted = reply();
    scripted["effect"] = json!(["clear_mission", "other"]);
    let mut invalid = reply();
    invalid["mission_opinion"]["trust"] = json!(0);
    for (data, generic) in [
        (missing, true),
        (scripted, true),
        (invalid, true),
        (reply(), false),
    ] {
        let mut w = opening(data, generic, true);
        w.interact_npc(1, NpcAction::Accept).unwrap();
        w.place_single_by_id(p(1), "rock").unwrap();
        assert!(!w.can_decline_payment(1, 0));
        let before = bytes(&w);
        assert!(w.interact_npc(1, volunteer()).is_err());
        assert_eq!(before, bytes(&w));
        assert_eq!(w.interact_npc(1, complete()).unwrap().credit, 14_400);
        assert!(w.volunteer_opinions().is_none());
    }
}

fn authored(response: Value, generic: bool) -> World<'static> {
    let mut w = opening(response, generic, true);
    w.enable_mission_standing(42).unwrap();
    w.enable_scripted_rewards().unwrap();
    w
}

/// With a square dollar value, a modified mandatory reply has exact results.
/// Its mood adjustment is personal and cannot alter the faction or the trade balance.
#[test]
fn scripted_rewards_apply_only_the_mandatory_reply_and_rebuild_it_on_load() {
    let mut response = reply();
    response["condition"] = json!({"not":"mission_has_generic_rewards"});
    response["mission_opinion"] = json!({"trust":6,"value":4});
    response["opinion"] = json!({"fear":-2,"anger":-3});
    let mut w = authored(response.clone(), false);
    w.interact_npc(1, NpcAction::Accept).unwrap();
    let before = bytes(&w);
    assert!(w.interact_npc(1, complete()).is_err());
    assert_eq!(before, bytes(&w));
    w.place_single_by_id(p(1), "rock").unwrap();
    assert!(w.interact_npc(1, volunteer()).is_err());
    assert_eq!(w.interact_npc(1, complete()).unwrap().credit, 0);
    let o = w.mission_opinions().unwrap()[&1];
    assert_eq!((o.trust, o.fear, o.value, o.anger), (2, -2, 6, -4));
    assert!(w.volunteer_opinions().is_none());
    let rep = w.reputation("camp").unwrap();
    assert_eq!((rep.likes, rep.respect), (4, 3));
    let after = bytes(&w);
    assert!(w.interact_npc(1, complete()).is_err());
    assert_eq!(after, bytes(&w));
    let mut fresh = authored(response.clone(), false);
    fresh
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(after, bytes(&fresh));
    for (key, value) in [
        ("/standing/opinions/1/trust", json!(3)),
        ("/standing/opinions/1/fear", json!(0)),
        ("/payments/scripted", Value::Null),
    ] {
        let mut row: Value = serde_json::from_slice(&after).unwrap();
        *row["community"]["events"].pointer_mut(key).unwrap() = value;
        let mut fresh = authored(response.clone(), false);
        let before = bytes(&fresh);
        assert!(
            fresh
                .restore_snapshot(&serde_json::from_value(row).unwrap(), |_| unreachable!())
                .is_err(),
            "{key}"
        );
        assert_eq!(before, bytes(&fresh));
    }
    response["mission_opinion"]["trust"] = json!(12);
    assert!(authored(response, false)
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .is_err());
}

/// Summarize every stock job whose author disabled generic payment. Even
/// when a mod supplies no recognizable reply it cannot re-enable that credit.
#[test]
fn scripted_rewards_cover_the_catalog_and_preserve_generic_payment() {
    let mut w = game();
    w.enable_mission_events(None).unwrap();
    w.enable_mission_payments(42).unwrap();
    w.enable_mission_standing(42).unwrap();
    w.enable_scripted_rewards().unwrap();
    let jobs: Vec<_> = checkout()
        .2
        .missions()
        .values()
        .filter(|job| w.mission_trade_credit(job).is_none())
        .collect();
    assert_eq!(jobs.len(), 21);
    assert_eq!(jobs.iter().filter(|j| j.value > 0).count(), 18);
    assert_eq!(jobs.iter().map(|j| j.value).sum::<u32>(), 574_000);
    for (generic, credit) in [(false, 0), (true, 14_400)] {
        let mut w = authored(reply(), generic);
        w.interact_npc(1, NpcAction::Accept).unwrap();
        w.place_single_by_id(p(1), "rock").unwrap();
        assert_eq!(w.interact_npc(1, complete()).unwrap().credit, credit);
        let o = w.mission_opinions().unwrap()[&1];
        assert_eq!((o.trust, o.fear, o.value, o.anger), (0, 0, 3, -1));
        assert!(w.volunteer_opinions().is_none());
    }
}

fn companion_job(start: &str, end: &str, enabled: bool) -> World<'static> {
    let rules = CommunityCatalog::from_json(&json!([
        {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
        {"type":"faction","id":"your_followers","name":"friends","likes_u":0,"respects_u":0},
        {"type":"faction","id":"no_faction","name":"independent","likes_u":0,"respects_u":0},
        {"type":"npc_class","id":"helper","name":"helper"},
        {"type":"npc","id":"guardian","name_suffix":"guardian","class":"helper","faction":"camp","mission_offered":"job"},
        {"type":"talk_topic","id":"TALK_MISSION_SUCCESS","responses":[reply(),{
            "topic":"TALK_MISSION_REWARD","effect":"mission_reward",
            "condition":{"and":["mission_has_generic_rewards",{"not":"npc_friend"}]}
        }]},
        {"type":"mission_definition","id":"job","value":14400,"goal":"MGOAL_FIND_ITEM",
         "item":"rock","start":{"effect":start},"end":{"effect":end}}
    ]).to_string()).unwrap();
    let mut w = blank(&checkout().0);
    w.enable_community(&rules).unwrap();
    w.spawn_npc("guardian", p(1)).unwrap();
    w.enable_mission_events(None).unwrap();
    w.enable_mission_rewards().unwrap();
    w.enable_mission_payments(42).unwrap();
    w.enable_mission_standing(42).unwrap();
    w.enable_scripted_rewards().unwrap();
    if enabled {
        w.enable_companion_rewards(None).unwrap();
    }
    w
}

/// Preview and actually turn in jobs whose issuer joins or leaves during
/// the scripts. Only the person, never the original faction, gets the extra favor.
#[test]
fn companion_rewards_follow_the_relationship_after_the_end_effect() {
    for (start, end, companion) in [
        ("", "npc_thankful", false),
        ("", "follow", true),
        ("follow_only", "npc_thankful", true),
        ("follow_only", "stop_following", false),
        ("follow_only", "assign_guard", false),
        ("follow", "stop_following", true),
        ("follow", "leave", false),
    ] {
        let mut w = companion_job(start, end, true);
        let amount = (!companion).then_some(14_400);
        assert_eq!(w.mission_trade_credit_at(1, 0), amount, "{start} {end}");
        w.interact_npc(1, NpcAction::Accept).unwrap();
        assert_eq!(w.mission_trade_credit_at(1, 0), amount);
        assert_eq!(w.can_decline_payment(1, 0), !companion);
        w.place_single_by_id(p(1), "rock").unwrap();
        if companion {
            let before = bytes(&w);
            assert!(w.interact_npc(1, volunteer()).is_err());
            assert_eq!(before, bytes(&w));
        }
        let report = w.interact_npc(1, complete()).unwrap();
        assert_eq!(report.credit, amount.unwrap_or(0));
        let opinion = w.mission_opinions().unwrap()[&1];
        let expected = if companion {
            (3, -1, 7, -2)
        } else {
            (0, 0, 3, -1)
        };
        assert_eq!(
            (opinion.trust, opinion.fear, opinion.value, opinion.anger),
            expected
        );
        assert!(w.volunteer_opinions().is_none());
        assert_eq!(
            w.reputation("camp").unwrap().likes,
            if start == "follow" { 2 } else { 4 }
        );
        let mut fresh = companion_job(start, end, true);
        fresh
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(bytes(&fresh), bytes(&w));
    }
}

/// Asking a temporary escort to stop restores the trade offer. Asking a
/// recruit to guard keeps their alliance, including after a save and reload.
#[test]
fn companion_rewards_replay_recruitment_and_reject_forged_escorts() {
    for (enabled, recruit, credit) in [
        (false, true, 14_400),
        (true, false, 14_400),
        (true, true, 0),
    ] {
        let new = || companion_job("follow_only", "", enabled);
        let mut w = new();
        w.interact_npc(1, NpcAction::Accept).unwrap();
        if recruit {
            w.interact_npc(1, NpcAction::Follow).unwrap();
        }
        w.interact_npc(1, NpcAction::Guard).unwrap();
        let mut active = new();
        active
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(bytes(&active), bytes(&w));
        assert_eq!(active.can_decline_payment(1, 0), credit > 0);
        active.place_single_by_id(p(1), "rock").unwrap();
        assert_eq!(active.interact_npc(1, complete()).unwrap().credit, credit);
        let saved = bytes(&active);
        let mut fresh = new();
        fresh
            .restore_snapshot(&active.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(saved, bytes(&fresh));
        if enabled {
            let mut forged: Value = serde_json::from_slice(&saved).unwrap();
            forged["community"]["events"]["escorts"] = json!([1]);
            assert!(new()
                .restore_snapshot(&serde_json::from_value(forged).unwrap(), |_| unreachable!())
                .is_err());
            let mut forged: Value = serde_json::from_slice(&saved).unwrap();
            forged["community"]["events"]["history"][1]["phase"] =
                json!(if recruit { "stop_escort" } else { "recruit" });
            assert!(new()
                .restore_snapshot(&serde_json::from_value(forged).unwrap(), |_| unreachable!())
                .is_err());
        }
    }
}
