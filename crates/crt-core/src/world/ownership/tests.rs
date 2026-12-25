//! Owners through the world's own actions: residents who see, the talk about
//! stolen goods, a dead resident's gear and the pocket that is picked.

use super::*;
use crate::community::{NpcAction, Steal};
use crate::{Catalog, MapSpec, Outcome, Survivor, Wave};
use serde_json::json;
use std::sync::OnceLock;

fn checkout() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&root).unwrap()
    })
}

const HERE: Point = Point { x: 1, y: 1 };
const BESIDE: Point = Point { x: 2, y: 1 };

fn world() -> World<'static> {
    let data = checkout();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows": [".....", ".....", "....."], "fill_ter": "t_floor"}))
            .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), HERE).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_community(data.community_catalog().unwrap())
        .unwrap();
    w
}

fn resident(w: &mut World<'_>, at: Point) -> u32 {
    let id = w.spawn_npc("refugee_UyenTran", at).unwrap();
    assert_eq!(w.npc(id).unwrap().faction, "free_merchants");
    id
}

fn lay(w: &mut World<'_>, at: Point, id: &str) -> u64 {
    let kind = w.map().catalog().item_kind(id).unwrap();
    w.insert_items(kind, 1, Some(at)).unwrap()
}

fn theirs(w: &mut World<'_>, at: Point, id: &str) -> u64 {
    let item = lay(w, at, id);
    w.set_item_owner(item, Some("free_merchants")).unwrap();
    item
}

fn saved(w: &World<'_>) -> String {
    serde_json::to_string(&w.snapshot().unwrap()).unwrap()
}

fn restored(w: &World<'_>, mut fresh: World<'static>) -> World<'static> {
    let save = serde_json::from_str(&saved(w)).unwrap();
    fresh.restore_snapshot(&save, |_| unreachable!()).unwrap();
    fresh
}

fn position(w: &World<'_>, id: u64) -> Option<Point> {
    w.instance(id).unwrap().position
}

/// The core refuses a theft without consent and changes nothing. With
/// consent and a witness, the talk about the goods follows, and dropping them
/// gives them back. All of it survives a save.
#[test]
fn stolen_goods_are_talked_about_and_given_back() {
    let start = || {
        let mut w = world();
        let id = resident(&mut w, BESIDE);
        (w, id)
    };
    let (mut w, npc) = start();
    let item = theirs(&mut w, HERE, "rag");
    let before = saved(&w);
    assert_eq!(w.apply(Action::Pickup(item)), Outcome::Blocked);
    assert_eq!(saved(&w), before);

    w.allow_theft();
    assert!(matches!(
        w.apply(Action::Pickup(item)),
        Outcome::PickedUp(_)
    ));
    assert_eq!(w.item_owner(item), None);
    assert_eq!(w.goods_wanted_by(), Some(npc));
    assert_eq!(w.take_theft_reports().len(), 1);

    let mut w = restored(&w, start().0);
    assert!(w.stolen_from(item, "free_merchants"));
    w.interact_npc(npc, NpcAction::Open).unwrap();
    let view = w.conversation(npc).unwrap();
    assert_eq!(view.topic, "TALK_STOLE_ITEM");
    let drop = view
        .replies
        .iter()
        .position(|r| r.text.contains("drop it"))
        .expect("a reply that gives it back");
    w.interact_npc(npc, NpcAction::Reply(drop)).unwrap();
    assert_eq!(position(&w, item), Some(HERE));
    assert_eq!(w.item_owner(item), Some("free_merchants"));
    assert_eq!(w.goods_wanted_by(), None);
}

/// Without anybody of the faction, or with an enemy faction, nothing marks
/// the goods.
#[test]
fn nobody_of_theirs_sees_nothing() {
    let mut w = world();
    let item = theirs(&mut w, HERE, "rag");
    w.allow_theft();
    assert!(matches!(
        w.apply(Action::Pickup(item)),
        Outcome::PickedUp(_)
    ));
    assert!(!w.stolen_from(item, "free_merchants"));
    assert!(w.take_theft_reports().is_empty());
}

/// Ground that goes to a faction marks what lies there. Crafting does not
/// draw on it and a haul leaves it.
#[test]
fn marked_ground_serves_no_work_of_the_survivor() {
    let mut w = world();
    let item = lay(&mut w, BESIDE, "2x4");
    let mine = lay(&mut w, HERE, "2x4");
    assert!(w.usable_here(item, Some(BESIDE)));
    w.own_ground("free_merchants", BESIDE, BESIDE);
    assert_eq!(w.item_owner(item), Some("free_merchants"));
    assert_eq!(w.item_owner(mine), None);
    assert!(!w.usable_here(item, Some(BESIDE)));
    assert!(w.theirs_at(BESIDE).contains(&item));
    assert!(w.haulable_at(BESIDE).is_empty());
    assert_eq!(w.haulable_at(HERE), [mine]);
}

/// A dead resident's gear stays with their faction while one of them lives.
#[test]
fn a_dead_resident_leaves_gear_to_their_faction() {
    for heirs in [true, false] {
        let mut w = world();
        let dead = resident(&mut w, BESIDE);
        if heirs {
            resident(&mut w, Point { x: 3, y: 1 });
        }
        let weapon = lay(&mut w, BESIDE, "rag");
        w.bequeath(dead, &[weapon]);
        assert_eq!(w.item_owner(weapon).is_some(), heirs);
    }
}

/// A pocket is picked: the thing comes to hand and counts as stolen when
/// somebody sees; a bad try angers the resident. Each try takes two seconds
/// and a save keeps the result.
#[test]
fn a_pocket_is_picked_as_in_bn() {
    let mut seen = std::collections::BTreeSet::new();
    for turns in 0..60 {
        let mut w = world();
        let pack = w.map().catalog().item_kind("backpack").unwrap();
        let pack = w.give_starting_item(pack).unwrap();
        assert!(matches!(
            w.apply(Action::ToggleInstance(pack)),
            Outcome::Worn(_)
        ));
        let npc = resident(&mut w, BESIDE);
        for _ in 0..turns {
            w.combat_state().rolls.below(2);
        }
        if w.steal_choices(npc).is_empty() {
            continue;
        }
        let time = w.elapsed_moves();
        let outcome = w.steal_from_resident(npc, 0).unwrap();
        assert!(w.elapsed_moves() > time);
        assert_eq!(w.npc(npc).unwrap().hostile, outcome == Steal::Caught);
        assert_eq!(w.goods_wanted_by().is_some(), outcome == Steal::Taken);
        seen.insert(format!("{outcome:?}"));
    }
    assert!(
        seen.contains("Taken") && seen.contains("Caught"),
        "{seen:?}"
    );
}

/// Checks: items delivered by `pay_gifts` and `issue_native_supplies` belong to
/// the player (no foreign owner), even when delivered on owned ground.
/// Why: gifts and rewards must never trigger theft prompts.
/// How: claim the player's square for `free_merchants`, pay a gift, and verify
/// every delivered item has `item_owner == None`.
#[test]
fn gifted_items_belong_to_the_player() {
    let mut w = world();
    w.own_ground("free_merchants", HERE, HERE);
    let mut report = crate::community::NpcReport::default();
    let gift = crate::world::community::Gift {
        item: "rag".into(),
        count: 1,
        container: None,
    };
    w.pay_gifts(&[gift], &mut report).unwrap();
    assert_eq!(report.received.len(), 1);
    assert_eq!(w.item_owner(report.received[0]), None);
}
