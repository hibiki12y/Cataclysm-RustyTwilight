//! Keep the original issuer's faction distinct from any change made by
//! the completion script. These jobs have exact square dollar values.
use super::*;

fn opening(cents: u32, power: i32, effect: &str, modern: bool) -> World<'static> {
    let rules = CommunityCatalog::from_json(&json!([
        {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":-1,"power":power},
        {"type":"faction","id":"your_followers","name":"allies","likes_u":10,"respects_u":7,"power":20},
        {"type":"npc_class","id":"helper","name":"helper"},
        {"type":"npc","id":"guardian","class":"helper","faction":"camp","mission_offered":"job"},
        {"type":"mission_definition","id":"job","value":cents,"goal":"MGOAL_FIND_ITEM",
         "item":"rock", "end":{"effect":effect}}
    ]).to_string()).unwrap();
    let mut w = blank(&checkout().0);
    w.enable_community(&rules).unwrap();
    w.spawn_npc("guardian", p(1)).unwrap();
    w.enable_mission_events(None).unwrap();
    w.enable_mission_rewards().unwrap();
    if modern {
        w.enable_mission_standing(42).unwrap();
    }
    w
}

fn deliver(w: &mut World<'_>) {
    w.interact_npc(1, NpcAction::Accept).unwrap();
    let before = bytes(w);
    assert!(w.interact_npc(1, complete()).is_err());
    assert_eq!(before, bytes(w));
    w.place_single_by_id(p(1), "rock").unwrap();
    w.interact_npc(1, complete()).unwrap();
}

/// BN awards one point even for free jobs and caps only the faction's
/// increment. The previous campaign keeps its fixed five and one points.
#[test]
fn mission_standing_scales_personal_and_faction_awards_independently() {
    for (cents, value, gain) in [(0, 1, 1), (250_000, 11, 6), (1_000_000, 21, 10)] {
        let mut w = opening(cents, 4, "npc_thankful", true);
        let original = w.reputation("camp").unwrap();
        assert_eq!(original.power, Some(4));
        assert!(w.mission_opinions().is_none());
        deliver(&mut w);
        let rep = w.reputation("camp").unwrap();
        assert_eq!(
            (rep.likes, rep.respect, rep.power),
            (2 + gain, -1 + gain, Some(4 + i32::from(gain)))
        );
        let opinion = w.mission_opinions().unwrap()[&1];
        assert_eq!((opinion.value, opinion.anger), (value, -1));
        let before = bytes(&w);
        assert!(w.interact_npc(1, complete()).is_err());
        assert_eq!(before, bytes(&w));
        let mut fresh = opening(cents, 4, "npc_thankful", true);
        fresh
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(fresh.reputation("camp"), Some(rep));
        assert_eq!(fresh.mission_opinions(), w.mission_opinions());
    }
    let mut old = opening(250_000, 4, "npc_thankful", false);
    deliver(&mut old);
    let rep = old.reputation("camp").unwrap();
    assert_eq!((rep.likes, rep.respect, rep.power), (7, 0, None));
    assert!(old.mission_opinions().is_none());
    let mut upgraded = opening(250_000, 99, "npc_thankful", false);
    upgraded
        .restore_snapshot(&old.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(upgraded.reputation("camp"), Some(rep));
}

/// Hand the item to a resident who immediately joins our group. Check
/// that replay credits the original settlement and rejects a redirected award.
#[test]
fn mission_standing_precedes_a_change_of_faction_and_survives_replay() {
    let mut w = opening(250_000, 4, "follow", true);
    deliver(&mut w);
    assert_eq!(w.npc(1).unwrap().faction, "your_followers");
    assert_eq!(w.reputation("camp").unwrap().power, Some(10));
    assert_eq!(w.reputation("your_followers").unwrap().power, Some(20));
    let mut restored = opening(250_000, 4, "follow", true);
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&w), bytes(&restored));
    for (key, value) in [
        ("/opinions/1/value", json!(12)),
        ("/opinions/1/anger", json!(0)),
        ("/gains", json!({"your_followers":6})),
        ("/rng", json!(0)),
    ] {
        let mut row: Value = serde_json::from_slice(&bytes(&w)).unwrap();
        *row["community"]["events"]["standing"]
            .pointer_mut(key)
            .unwrap() = value;
        let mut fresh = opening(250_000, 4, "follow", true);
        let initial = bytes(&fresh);
        assert!(
            fresh
                .restore_snapshot(&serde_json::from_value(row).unwrap(), |_| unreachable!())
                .is_err(),
            "{key}"
        );
        assert_eq!(initial, bytes(&fresh));
    }
    for (power, enabled) in [(5, true), (4, false)] {
        let mut fresh = opening(250_000, power, "follow", enabled);
        assert!(fresh
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .is_err());
    }
}
