use super::*;
use crate::overmap::{LevelCoord, Vertical};

const JOB: &str = "MISSION_ISHERWOOD_CHRIS_1";

/// Shorten the trip to the tower and resolve combat through the death
/// path. Use the real ramps and walk to the cage on the third floor.
fn visit(current: bool) -> (World<'static>, Building<'static>, World<'static>, u32) {
    let d = data();
    let book = d.data.community_catalog().unwrap();
    let (rules, owner) = if current {
        book.with_mission_chains(JOB, None, &d.data, &d.maps, 42)
    } else {
        book.with_hub_elevator(JOB, None, &d.data, &d.maps, 42)
    }
    .unwrap();
    let mut initial = base(&rules, owner.as_deref().unwrap());
    initial.enable_mission_events(None).unwrap();
    initial.enable_mission_rewards().unwrap();
    let mut w = initial.clone();
    w.interact_npc(1, NpcAction::Accept).unwrap();
    assert!(w.interact_npc(1, report()).is_err());
    let b = Building::new(&d.sites, &d.data, &d.maps, "Mi-Go Scout Tower", 42).unwrap();
    w.enter_zone_at(
        &Building::REGION.zone_id(),
        Some(b.fresh(0).unwrap()),
        b.gate(Direction::West).unwrap(),
    )
    .unwrap();
    for z in 0..=2 {
        w.populate_residents(b.sections(z), 42).unwrap();
        while !w.monsters().is_empty() {
            assert!(w.kill_monster(0));
        }
        if z < 2 {
            let ramp = Point {
                x: 5,
                y: 8 + z as u16,
            };
            for step in w.walking_route(ramp).unwrap().steps {
                w.apply(Action::Step(step));
            }
            assert_eq!(w.player(), ramp);
            b.travel(&mut w, Vertical::Up).unwrap();
        }
    }
    let Some(QuestEvidence::Person { npc, .. }) =
        w.npc(1).unwrap().quest.as_ref().unwrap().evidence
    else {
        panic!("missing prisoner")
    };
    assert_eq!(w.npc(npc).unwrap().template, "isherwood_barry");
    assert_eq!(w.npc(npc).unwrap().position, Point { x: 18, y: 15 });
    assert!(w.can_see(w.npc(npc).unwrap().position));
    assert_eq!(w.in_talking_range(w.npc(npc).unwrap()), current);
    let outside = Point { x: 16, y: 13 };
    for step in w.walking_route(outside).unwrap().steps {
        w.apply(Action::Step(step));
    }
    assert_eq!(w.player(), outside);
    let bars = Point { x: 17, y: 14 };
    assert_eq!(w.map().at(bars).unwrap().terrain.id, "t_wall_resin_cage");
    assert!(w.map().standing_cost(bars).is_none());
    assert!(w.can_see(w.npc(npc).unwrap().position));
    (w, b, initial, npc)
}

/// Reading the greeting alone must leave Barry's objective pending. Use
/// the real conversation, reload and report to the escort exactly once.
#[test]
fn barry_talks_through_the_resin_cage_but_cannot_trade_or_follow() {
    let (mut w, b, initial, barry) = visit(true);
    let resume = |w: &World<'_>| {
        let bytes = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
        let mut copy = initial.clone();
        copy.restore_snapshot(&serde_json::from_slice(&bytes).unwrap(), |zone| {
            b.fresh(LevelCoord::from_zone_id(zone).unwrap().z)
        })
        .unwrap();
        assert_eq!(
            serde_json::to_vec(&copy.snapshot().unwrap()).unwrap(),
            bytes
        );
        copy
    };
    let conversation = w.talk_npc(barry).unwrap();
    assert!(conversation.stock.is_empty());
    assert!(conversation.offer.is_none() && conversation.advice.is_none());
    assert!(!w.quest_ready(1));
    w = resume(&w);
    let before = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    for action in [
        NpcAction::Follow,
        NpcAction::Buy("water".into()),
        NpcAction::Sell(1),
        NpcAction::Donate(1),
        NpcAction::Accept,
        report(),
    ] {
        assert!(w.interact_npc(barry, action).is_err());
    }
    assert_eq!(serde_json::to_vec(&w.snapshot().unwrap()).unwrap(), before);
    w.interact_npc(barry, NpcAction::Talk).unwrap();
    w = resume(&w);
    assert!(w.quest_ready(1));
    assert!(!w.in_talking_range(w.npc(barry).unwrap()));
    assert!(w.interact_npc(barry, NpcAction::Talk).is_err());
    assert_eq!(w.npc(1).unwrap().zone, w.active_zone());
    walk_to_resident(&mut w, 1);
    let paid = w.interact_npc(1, report()).unwrap();
    assert_eq!(paid.completed.as_deref(), Some(JOB));
    assert_eq!(paid.credit, 50_000);
    let mut w = resume(&w);
    assert!(w.interact_npc(1, report()).is_err());
    assert_eq!(w.npc(1).unwrap().credit, 50_000);
}

/// An opaque wall or the previous campaign rules still prevent contact,
/// even when Chris has already identified the right prisoner.
#[test]
fn barry_requires_sight_and_the_new_campaign_rules() {
    let (mut legacy, _, _, id) = visit(false);
    assert!(legacy.interact_npc(id, NpcAction::Talk).is_err());
    let (mut w, _, _, id) = visit(true);
    let target = w.npc(id).unwrap().position;
    // The entire open chamber faces the cage. Close its window with the
    // adjacent opaque resin wall while retaining the original target.
    let wall = w.map().at(Point { x: 19, y: 15 }).unwrap();
    assert!(!wall.transparent());
    w.map.rebuild_tile(Point { x: 17, y: 14 }, wall);
    assert!(w.quest_contact(id));
    assert!(!w.can_see(target));
    assert!(w.interact_npc(id, NpcAction::Talk).is_err());
    assert!(!w.quest_ready(1));
}
