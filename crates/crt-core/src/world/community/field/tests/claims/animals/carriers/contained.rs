//! An imported carrier has to survive a zero-turn save and a release
//! even when the BN map no longer has a spawn for its occupant.
use super::*;
use crate::Monster;
use std::sync::Arc;

fn physical_cages(w: &World<'_>) -> [u64; 2] {
    let mut ids: Vec<_> = w
        .instances()
        .filter(|i| w.item_id(i.kind) == "chicken_cage")
        .map(|i| i.id)
        .collect();
    ids.sort_unstable();
    ids.try_into().unwrap()
}

fn pending() -> (World<'static>, Monster<'static>) {
    let save = source(false, |player| {
        player["active_monsters"]
            .as_array_mut()
            .unwrap()
            .truncate(2);
        player["player"]["inv"]
            .as_array_mut()
            .unwrap()
            .push(json!({"typeid":"chicken_cage"}));
    });
    let mut w = before_carriers(&save);
    let cat = w.zombies.remove(named(&w));
    w.enable_native_cat_carriers().unwrap();
    (w, cat)
}

pub(super) fn imported_cage() -> World<'static> {
    let (mut w, cat) = pending();
    let [_, id] = physical_cages(&w);
    w.enable_imported_cat_carriers(vec![(id, cat)]).unwrap();
    w
}

/// Reload before any move, then release and report. The second physical
/// cage carries the injured cat and both its items through the round trip.
#[test]
fn contained_cat_releases_on_the_first_turn_and_pays_once() {
    let start = imported_cage();
    let [empty, id] = physical_cages(&start);
    let mut w = resume(&start, &start);
    assert_eq!(w.elapsed_moves(), 0);
    assert_eq!(w.caged_cat(empty), None);
    assert_eq!(w.caged_cat(id), Some((7, 9)));
    assert_eq!(w.native_cat_cage(7), Some(id));
    assert_eq!(w.monsters().len(), 1);
    assert!(!w.quest_ready(1));
    assert!(matches!(w.native_cat_action(), Some((7, _, true))));
    w.interact_field_at(0).unwrap();
    let mut w = resume(&start, &w);
    assert_eq!(w.caged_cat(id), None);
    assert_eq!(w.native_cat_cage(7), None);
    assert_eq!(physical_cages(&w), [empty, id]);
    assert_eq!(w.monsters().len(), 2);
    let cat = &w.monsters()[named(&w)];
    assert_eq!(cat.hp, 9);
    assert_eq!(cat.native.as_ref().unwrap().items.len(), 2);
    assert_eq!(cat.special_ready_at(SpecialAttack::Scratch), Some(800));
    assert_eq!(w.kills(), 0);
    let giver = w.npc(1).unwrap().position;
    approach(&mut w, giver);
    let paid = w.interact_npc(1, report()).unwrap();
    assert_eq!(paid.completed.as_deref(), Some(CATS));
    assert_eq!(paid.received.len(), 1);
    assert_eq!(
        w.item_id(w.instance(paid.received[0]).unwrap().kind),
        "isherwood_herbal_remedies"
    );
    let mut w = resume(&start, &w);
    assert!(w.interact_npc(1, report()).is_err());
}

/// Drop the occupied cage while keeping its empty twin. The release
/// remains unavailable until the survivor picks up the original item.
#[test]
fn contained_cat_follows_the_dropped_cage() {
    let start = imported_cage();
    let [other, id] = physical_cages(&start);
    let mut w = start.clone();
    assert_eq!(w.npc_sell_price(1, id), None);
    w.apply(Action::Drop {
        id,
        count: 1,
        position: w.player(),
    });
    let mut w = resume(&start, &w);
    assert!(w.instance(id).unwrap().position.is_some());
    assert!(w.instance(other).unwrap().position.is_none());
    assert_eq!(w.caged_cat(other), None);
    assert_eq!(w.caged_cat(id), Some((7, 9)));
    assert!(w.native_cat_action().is_none());
    let before = bytes(&w);
    assert!(w.interact_field_at(0).is_err());
    assert_eq!(bytes(&w), before);
    assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
    let mut w = resume(&start, &w);
    w.interact_field_at(0).unwrap();
    let w = resume(&start, &w);
    assert_eq!(w.monsters()[named(&w)].hp, 9);
    assert!(w.quest_ready(1));
}

/// The imported contents are evidence from BN. Editing a field, moving
/// the occupant to its empty neighbor, or erasing the trip must fail.
#[test]
fn contained_cat_rejects_changed_or_missing_initial_contents() {
    let start = imported_cage();
    let [empty, _] = physical_cages(&start);
    for (field, value) in [
        ("hp", json!(8)),
        ("cage", json!(empty)),
        ("slot", json!(1)),
        ("caught_at", json!(1)),
        ("origin", json!([2403, 2403, 0])),
        ("timers/ready/scratch", json!(900)),
    ] {
        refuses(&start, &start, &format!("/cat_trips/7/{field}"), value);
    }
    refuses(&start, &start, "/cat_trips", json!({}));
}

/// Kill the released animal after saving. Reopening cannot revive it or
/// grant a reward for the surviving untagged cat.
#[test]
fn contained_cat_death_after_release_counts_once() {
    let start = imported_cage();
    let mut w = start.clone();
    w.interact_field_at(0).unwrap();
    let mut w = resume(&start, &w);
    assert!(w.kill_monster(named(&w)));
    let mut w = resume(&start, &w);
    assert_eq!(w.kills(), 1);
    assert_eq!(w.monsters().len(), 1);
    assert!(w.native_cat_action().is_none());
    assert_eq!(
        w.npc(1).unwrap().quest.as_ref().unwrap().status,
        QuestStatus::Failed
    );
    assert!(w.interact_npc(1, report()).is_err());
}

/// Reject a duplicate, unassigned or missing occupant atomically. The
/// same fresh campaign can still accept its one genuine assignment.
#[test]
fn contained_cat_setup_rejects_duplicate_and_unassigned_animals_atomically() {
    let (mut w, cat) = pending();
    let [empty, id] = physical_cages(&w);
    let mut stray = cat.clone();
    Arc::make_mut(stray.native.as_mut().unwrap()).mission = None;
    let before = bytes(&w);
    for bad in [
        vec![(empty, cat.clone()), (id, cat.clone())],
        vec![(empty, cat.clone()), (id, stray)],
        vec![(0, cat.clone())],
    ] {
        assert!(w.enable_imported_cat_carriers(bad).is_err());
        assert_eq!(bytes(&w), before);
    }
    w.enable_imported_cat_carriers(vec![(id, cat)]).unwrap();
    assert!(w.enable_imported_cat_carriers(vec![]).is_err());
    assert_eq!(w.caged_cat(id), Some((7, 9)));
}

/// An empty BN manifest still enables the physical item lookup for a
/// later capture, without claiming a matching cat already on the map.
#[test]
fn contained_cat_empty_manifest_allows_later_capture() {
    let mut w = game(false);
    let cat = w.monsters()[named(&w)].clone();
    let id = w
        .instances()
        .find(|i| w.item_id(i.kind) == "chicken_cage")
        .unwrap()
        .id;
    let before = bytes(&w);
    assert!(w
        .enable_imported_cat_carriers(vec![(id, cat.clone())])
        .is_err());
    assert_eq!(bytes(&w), before);
    w.enable_imported_cat_carriers(vec![]).unwrap();
    let start = w.clone();
    approach(&mut w, cat.position);
    w.interact_field_at(0).unwrap();
    let w = resume(&start, &w);
    assert_eq!(w.caged_cat(id), Some((7, 9)));
}
