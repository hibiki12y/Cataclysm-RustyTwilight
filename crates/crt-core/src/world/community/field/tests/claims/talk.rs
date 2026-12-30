//! Conversations with residents of a BN save, who bring their own opinion of
//! the player, their weapons and several missions.
use super::*;
use crate::{
    community::{Quest, TalkTrial},
    vehicles::VehicleAction,
    Direction, Point, Wave,
};

/// One neighbour from a save of BN. `change` edits their record.
fn neighbour(change: impl FnOnce(&mut serde_json::Value)) -> World<'static> {
    let player = json!({"turn":43200,"player":{"id":1,"name":"Explorer","abs_pos":[2404,2400,0],
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000},"active_monsters":[]});
    let mut npc = json!({"id":2,"name":"Neighbor","abs_pos":[2403,2400,0],"my_fac":"no_faction",
        "myclass":"NC_SCAVENGER","attitude":1,"str_max":9,"int_max":8,"per_max":8,
        "op_of_u":{"trust":0,"value":0,"fear":0,"anger":0},"personality":{"aggression":0},"inv":[],
        "chatbin":{"first_topic":"TALK_DESCRIBE_SUPPLYDROP_CHECK"},
        "body":{"torso":{"hp_cur":83,"hp_max":87}}});
    change(&mut npc);
    let region = json!({"layers":vec![json!([["field",32400]]);21],"npcs":[npc]});
    let mut w = imported(
        &fixture(
            player,
            json!({"next_mission_id":8,"active_missions":[]}),
            region,
        ),
        1,
    );
    w.enable_wave(Wave::CURRENT).unwrap();
    w
}

/// A grudge from BN counts like one from a conversation: BN compares the whole
/// anger after every reply. Opening the talk is still peaceful, and a point
/// less, or some fear, keeps the peace.
#[test]
fn an_old_grudge_breaks_out_after_a_reply() {
    for (anger, fear, aggression, hostile) in [
        (20, 0, 0, true),
        (19, 0, 0, false),
        (20, 1, 0, false),
        (17, 0, 3, true),
    ] {
        let start = neighbour(|n| {
            n["op_of_u"]["anger"] = json!(anger);
            n["op_of_u"]["fear"] = json!(fear);
            n["personality"]["aggression"] = json!(aggression);
        });
        let mut w = start.clone();
        w.interact_npc(1, NpcAction::Open).unwrap();
        assert!(!w.npc(1).unwrap().hostile);
        let report = answer(&mut w, 1, "I'll get back to you about that.");
        assert!(report.talk.unwrap().ended && w.conversation(1).is_none());
        assert_eq!(
            w.npc(1).unwrap().hostile,
            hostile,
            "anger {anger}, fear {fear}, aggression {aggression}"
        );
        assert_eq!(resume(&start, &w).npc(1).unwrap().hostile, hostile);
    }
}

/// The anger also ends a talk that would go on with another topic. The reply
/// takes no time, so nothing else closes the talk, and the game must load a
/// save from this very moment.
#[test]
fn a_grudge_ends_the_talk_before_the_next_topic() {
    for (anger, hostile) in [(19, false), (20, true)] {
        let start = neighbour(|n| {
            n["op_of_u"]["anger"] = json!(anger);
            n["chatbin"]["first_topic"] = json!("TALK_DESCRIBE_SUPPLYDROP");
        });
        let mut w = start.clone();
        w.interact_npc(1, NpcAction::Open).unwrap();
        let report = answer(&mut w, 1, "Do you have a microcentrifuge?");
        assert_eq!((report.elapsed, report.talk.unwrap().ended), (0, hostile));
        let topic = (!hostile).then_some("TALK_DESCRIBE_SUPPLYDROP_CHECK");
        for w in [&resume(&start, &w), &w] {
            assert_eq!(w.npc(1).unwrap().hostile, hostile);
            let view = w.conversation(1);
            assert_eq!(view.as_ref().map(|v| v.topic.as_str()), topic);
        }
    }
}

/// A companion in the car who sees through a false report turns on the player
/// and gets out, so that the save loads. This way does not need an open talk.
#[test]
fn a_caught_lie_empties_the_passenger_seat() {
    let mut start = native(3, 0, 15, 99);
    start.enable_wave(Wave::CURRENT).unwrap();
    let Point { x, y } = start.player();
    let beside = Point { x: x + 1, y: y + 2 };
    let car = start.spawn_vehicle("car", beside, Direction::East, 50);
    let mut w = start.clone();
    w.recruit_follow(1).unwrap();
    w.advance_time(100).unwrap();
    w.vehicle_action(car.unwrap(), VehicleAction::Board)
        .unwrap();
    assert!(w.is_vehicle_passenger(1));
    let report = w.interact_npc(1, NpcAction::ClaimVictory).unwrap();
    assert!(!report.claim.unwrap().success);
    for w in [&resume(&start, &w), &w] {
        assert!(w.npc(1).unwrap().hostile && !w.is_vehicle_passenger(1));
        assert!(w.boarded_vehicle().is_some());
    }
}

/// A weapon protects a resident from threats as it helps the player to make
/// them: ten points for a gun and five for a heavy or sharp one.
#[test]
fn an_armed_resident_is_harder_to_intimidate() {
    let chance = |weapon: Option<(&str, u32)>| {
        let mut w = neighbour(|n| {
            if let Some((id, damage)) = weapon {
                n["weapon"] = json!({"typeid":id,"damaged":damage});
            }
        });
        w.interact_npc(1, NpcAction::Open).unwrap();
        let view = w.conversation(1).unwrap();
        let mut trials = view.replies.iter().filter_map(|r| r.trial);
        let found = trials.find(|(kind, _)| *kind == TalkTrial::Intimidate);
        i32::from(found.unwrap().1)
    };
    // The topic gives 65 points, and the neighbour is one point stronger.
    assert_eq!(chance(None), 63);
    assert_eq!(chance(Some(("rock", 0))), 63);
    assert_eq!(chance(Some(("knife_combat", 0))), 58);
    // A badly damaged blade is no threat.
    assert_eq!(chance(Some(("knife_combat", 4000))), 63);
    assert_eq!(chance(Some(("glock_19", 0))), 53);
    assert_eq!(chance(Some(("m1014", 0))), 48);
}

/// Of several urgent offers the hardest one comes up, not the first one.
#[test]
fn the_hardest_urgent_offer_comes_up_first() {
    let rules = data().data.community_catalog().unwrap();
    let mut w = speaker(rules, "evac_broker", 1, false);
    w.enable_wave(Wave::CURRENT).unwrap();
    let jobs = [
        "MISSION_GET_ANTIBIOTICS",
        "MISSION_KILL_JABBERWOCK",
        "MISSION_KILL_ZOMBIE_MOM",
    ];
    let mut quests = jobs.map(|id| Quest::offered(id.into())).into_iter();
    let n = w.npc_mut(1);
    n.quest = quests.next();
    n.other_quests = quests.collect();
    w.interact_npc(1, NpcAction::Open).unwrap();
    let view = w.conversation(1).unwrap();
    assert_eq!(view.topic, "TALK_MISSION_DESCRIBE_URGENT");
    let line = &rules.missions()[jobs[1]];
    let line = line.mission_line(crate::community::MissionTopic::Describe);
    assert_eq!(view.line, line.unwrap());
}

/// An insulted resident trusts the player less and bears a grudge. Both count
/// for a false report, and the talk must show the same chance that then
/// decides it, also in a game that is loaded between the two talks.
#[test]
fn an_insult_changes_the_chance_of_a_later_lie() {
    let lie = |w: &World<'_>| {
        let view = w.conversation(1).unwrap();
        assert_eq!(view.topic, "TALK_MISSION_INQUIRE");
        let mut trials = view.replies.iter().filter_map(|r| r.trial);
        trials.find(|(kind, _)| *kind == TalkTrial::Lie).unwrap().1
    };
    let start = hunter(1, 99, |_, n| {
        n["chatbin"]["first_topic"] = json!("TALK_REFUGEE_BEGGAR_1");
    });
    let mut w = start.clone();
    w.interact_npc(1, NpcAction::Open).unwrap();
    let before = lie(&w);
    answer(&mut w, 1, "Not yet.");
    answer(&mut w, 1, "Get away from me.");
    let mut w = resume(&start, &w);
    w.interact_npc(1, NpcAction::Open).unwrap();
    let shown = lie(&w);
    assert!(shown < before);
    for talk in [true, false] {
        let mut w = w.clone();
        let report = if talk {
            answer(&mut w, 1, "I killed it.")
        } else {
            w.interact_npc(1, NpcAction::ClaimVictory).unwrap()
        };
        assert_eq!(report.claim.unwrap().chance, shown);
        resume(&start, &w);
    }
}

/// With every square around the car blocked nobody can get out. The report
/// then fails as a whole and leaves a world that can still be saved.
#[test]
fn a_blocked_car_keeps_its_passenger_and_the_peace() {
    let mut start = native(3, 0, 15, 99);
    let Point { x, y } = start.player();
    let beside = Point { x: x + 1, y: y + 2 };
    let car = start.spawn_vehicle("car", beside, Direction::East, 50);
    let mut w = start.clone();
    w.recruit_follow(1).unwrap();
    w.advance_time(100).unwrap();
    w.vehicle_action(car.unwrap(), VehicleAction::Board)
        .unwrap();
    let wall = data().data.terrain("t_wall").unwrap();
    let (width, height) = (w.map().width(), w.map().height());
    let all = (0..height).flat_map(|y| (0..width).map(move |x| Point { x, y }));
    for at in all
        .filter(|&at| w.vehicle_at(at).is_none())
        .collect::<Vec<_>>()
    {
        let mut cell = w.map().at(at).unwrap();
        cell.terrain = wall;
        w.map.rebuild_tile(at, cell);
    }
    let before = bytes(&w);
    let refused = w.interact_npc(1, NpcAction::ClaimVictory).unwrap_err();
    assert_eq!(refused.to_string(), "all vehicle exits blocked");
    assert_eq!(bytes(&w), before);
    assert!(w.is_vehicle_passenger(1) && !w.npc(1).unwrap().hostile);
}

/// An ally greets the player by what they do, also when the order did not
/// come from a talk. BN sets the first topic for allies only, so a stranger
/// who is told to wait still says the same as before.
#[test]
fn an_ally_on_guard_greets_like_a_guard() {
    let topic = |w: &World<'static>| {
        let mut w = w.clone();
        w.interact_npc(1, NpcAction::Open).unwrap();
        w.conversation(1).unwrap().topic
    };
    for ally in [true, false] {
        let start = neighbour(|n| {
            n["chatbin"]["first_topic"] = json!("TALK_NPC_LUMBERMILL_LOGGER");
            if ally {
                n["my_fac"] = json!("your_followers");
                n["faction_api_ver"] = json!(2);
                n["attitude"] = json!(3);
                n["chatbin"]["first_topic"] = json!("TALK_FRIEND");
            }
        });
        let mut w = start.clone();
        for (order, friend) in [
            (NpcAction::Guard, "TALK_FRIEND_GUARD"),
            (NpcAction::Follow, "TALK_FRIEND"),
        ] {
            w.interact_npc(1, order).unwrap();
            w = resume(&start, &w);
            if !ally {
                assert_eq!(topic(&w), "TALK_NPC_LUMBERMILL_LOGGER");
                break;
            }
            assert_eq!(topic(&w), friend);
        }
    }
}
