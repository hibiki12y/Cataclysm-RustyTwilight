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
