//! BN's adjacent NPC armor menu edits the order of real worn copies.

use super::*;
use crate::{
    community::NpcAction, world::combat::Impact, BodyPart, BodySite, DamageType, DamageUnit,
};

fn dressed<const N: usize>(items: [&str; N]) -> (World<'static>, u32, [u64; N]) {
    let mut w = world_with(&["........"; 3], at(1, 1), Wave::CURRENT);
    w.enable_mission_events(None).unwrap();
    let id = w.spawn_npc("guard", at(2, 1)).unwrap();
    let npc = w.npc_mut(id);
    npc.strength = 8;
    npc.hp = npc.max_hp();
    let worn = items.map(|name| give_stored(&mut w, id, name, "worn"));
    (w, id, worn)
}

fn recruit(start: &World<'static>, id: u32) -> World<'static> {
    let mut w = start.clone();
    w.interact_npc(id, NpcAction::Follow).unwrap();
    assert!(w.is_player_ally(id));
    w
}

fn resume(w: &World<'_>, start: &World<'static>) -> World<'static> {
    let snapshot: WorldSnapshot = serde_json::from_str(&snap_json(w)).unwrap();
    let mut restored = start.clone();
    restored
        .restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert_eq!(snap_json(w), snap_json(&restored));
    restored
}

/// Try the same menu on an escort and on a recruited guard. An awake
/// adjacent ally can open it even without clothing and pays once on exit.
#[test]
fn companion_armor_requires_an_awake_adjacent_ally_and_costs_one_turn_on_exit() {
    let (start, id, []) = dressed([]);
    assert!(!start.can_sort_companion_armor(id));
    let mut escort = start.clone();
    escort.npc_mut(id).duty = Duty::Follow;
    assert!(!escort.can_sort_companion_armor(id));
    let mut w = recruit(&start, id);
    assert!(w.can_sort_companion_armor(id));
    let before = w.elapsed_moves;
    w.set_companion_armor_order(id, &[]).unwrap();
    assert_eq!(w.elapsed_moves, before);
    let cost = u64::from(w.elapsed_cost(MOVES_PER_TURN));
    w.finish_companion_armor(id).unwrap();
    assert_eq!(w.elapsed_moves, before + cost);
    let before = w.elapsed_moves;
    w.npc_mut(id).needs.sleeping = true;
    assert!(!w.can_sort_companion_armor(id));
    assert!(w.finish_companion_armor(id).is_err());
    assert!(w.set_companion_armor_order(id, &[]).is_err());
    assert_eq!(before, w.elapsed_moves);
    w.npc_mut(id).needs.sleeping = false;
    w.npc_mut(id).position = at(4, 1);
    assert!(!w.can_sort_companion_armor(id));
    w.npc_mut(id).position = at(2, 1);
    w.npc_mut(id).hostile = true;
    assert!(!w.can_sort_companion_armor(id));
    w.npc_mut(id).hostile = false;
    w.npc_mut(id).zone = "other".into();
    assert!(!w.can_sort_companion_armor(id));
    w.npc_mut(id).zone = w.active_zone().to_owned();
    assert!(w.can_sort_companion_armor(id));
    w.wave = Wave::of_release("0.209.0");
    assert!(!w.can_sort_companion_armor(id));
}

/// Reverse the natural layers without touching ownership. Reject incomplete,
/// duplicate and foreign ids both at the menu boundary and in a saved world.
#[test]
fn companion_armor_checks_each_worn_copy_and_round_trips_the_chosen_order() {
    let (mut start, id, [outer, inner]) = dressed(["coat_outer", "coat_inner"]);
    let carried = give_stored(&mut start, id, "coat_a", "carried");
    let other = start.spawn_npc("guard", at(1, 2)).unwrap();
    let foreign = give_stored(&mut start, other, "coat_b", "worn");
    let w = recruit(&start, id);
    assert_eq!(w.companion_armor_order(id), [inner, outer]);
    assert_eq!(w.companion_armor_cover(id, inner, BodySite::Torso), Some(4));
    assert_eq!(w.companion_armor_cover(id, outer, BodySite::HandR), None);
    assert_eq!(w.companion_armor_damage(id, outer), Some(0));
    assert_eq!(w.companion_armor_damage(id, carried), None);
    assert_eq!(w.companion_armor_cover(id, foreign, BodySite::Torso), None);
    let original = snap_json(&w);
    let mut w = resume(&w, &start);
    w.set_companion_armor_order(id, &[outer, inner]).unwrap();
    assert_eq!(w.companion_armor_order(id), [outer, inner]);
    assert_eq!(w.resident(id).worn_ids(), [outer, inner]);
    assert!(w.resident(id).features.kit.is_none());
    let mut w = resume(&w, &start);
    let before = snap_json(&w);
    for invalid in [
        vec![],
        vec![inner],
        vec![inner, inner],
        vec![inner, outer, carried],
        vec![outer, carried],
        vec![outer, foreign],
        vec![inner, u64::MAX],
    ] {
        assert!(!w.valid_companion_armor_order(id, &invalid));
        assert!(w.set_companion_armor_order(id, &invalid).is_err());
        assert_eq!(snap_json(&w), before);
        let mut bad: Value = serde_json::from_str(&before).unwrap();
        bad["community"]["npcs"][0]["features"]["armor_order"] = json!(invalid);
        let saved: WorldSnapshot = serde_json::from_value(bad).unwrap();
        assert!(start
            .clone()
            .restore_snapshot(&saved, |_| unreachable!())
            .is_err());
    }
    w.set_companion_armor_order(id, &[inner, outer]).unwrap();
    assert!(w.resident(id).chosen_armor_order().is_none());
    assert_eq!(snap_json(&w), original);
}

/// The equip preview must use the removed coat's damage after reload,
/// even with an identical pristine copy and other residents' cargo nearby.
#[test]
fn companion_armor_equip_preview_tracks_the_damaged_copy() {
    let (mut start, id, [coat, pack]) = dressed(["coat_a", "pack"]);
    let spare = give_stored(&mut start, id, "coat_a", "carried");
    let box_id = give_stored(&mut start, id, "box_small", "carried");
    let other = start.spawn_npc("guard", at(1, 2)).unwrap();
    let foreign = give_stored(&mut start, other, "coat_a", "carried");
    let mut w = recruit(&start, id);
    w.set_cargo_damage(coat, 1);
    w.remove_companion_armor(id, coat).unwrap();
    let mut w = resume(&w, &start);
    assert!(w.can_wear_companion_armor(id, coat));
    assert_eq!(w.companion_armor_damage(id, coat), None);
    assert_eq!(w.companion_carried_armor_damage(id, coat), Some(1));
    assert_eq!(w.companion_carried_armor_damage(id, spare), Some(0));
    for item in [pack, box_id, foreign, u64::MAX] {
        assert_eq!(w.companion_carried_armor_damage(id, item), None);
    }
    assert_eq!(w.companion_carried_armor_damage(other, coat), None);
    w.wear_companion_armor(id, coat).unwrap();
    let w = resume(&w, &start);
    assert_eq!(w.companion_carried_armor_damage(id, coat), None);
    assert_eq!(w.companion_armor_damage(id, coat), Some(1));
}

/// A two-point impact can only chip the first cotton layer. Reverse the
/// order with the same combat seed and verify the other physical copy wears.
#[test]
fn companion_armor_outermost_copy_takes_the_blow() {
    let (start, id, [inner, outer]) = dressed(["coat_inner", "coat_outer"]);
    let units = [DamageUnit {
        kind: DamageType::Bash,
        amount: 2,
        penetration: 0,
    }];
    for order in [[inner, outer], [outer, inner]] {
        let mut w = recruit(&start, id);
        w.set_companion_armor_order(id, &order).unwrap();
        let layers = w.garments_over(id, BodyPart::Torso);
        assert_eq!(layers.iter().map(|row| row.0).collect::<Vec<_>>(), order);
        for _ in 0..100 {
            w.resident_armor(id, BodyPart::Torso, &Impact::ordinary(&units));
            if w.companion_armor_damage(id, order[1]) != Some(0) {
                break;
            }
        }
        assert_eq!(w.companion_armor_damage(id, order[1]), Some(1));
        assert_eq!(w.companion_armor_damage(id, order[0]), Some(0));
    }
}

fn ruin(w: &mut World<'_>, id: u32, item: u64) {
    let profile = w.armor_profile(w.cargo_item(item).unwrap().kind).unwrap();
    w.set_cargo_damage(item, profile.max_damage);
    for _ in 0..100 {
        w.wear_resident(
            id,
            item,
            profile,
            DamageUnit {
                kind: DamageType::Bash,
                amount: 1000,
                penetration: 0,
            },
        );
        if w.cargo_item(item).is_none() {
            return;
        }
    }
    panic!("garment failed to break");
}

/// Replace a coat in an edited outfit and break the replacement. A reload
/// must keep the remaining layers, even after a take-back, breakage or death.
#[test]
fn companion_armor_follows_handover_breakage_and_death() {
    let (start, id, [inner, a, outer]) = dressed(["coat_inner", "coat_a", "coat_outer"]);
    let mut w = recruit(&start, id);
    w.set_companion_armor_order(id, &[outer, inner, a]).unwrap();
    let b = carry_item(&mut w, "coat_b");
    w.give_companion(id, b, Handover::Wear).unwrap();
    assert_eq!(w.companion_armor_order(id), [b, outer, inner]);
    assert!(w.resident(id).gear.as_ref().unwrap().carried.contains(&a));
    let mut w = resume(&w, &start);
    ruin(&mut w, id, b);
    assert_eq!(w.companion_armor_order(id), [outer, inner]);
    let mut w = resume(&w, &start);
    let mut taken = w.clone();
    taken.take_from_companion(id, outer).unwrap();
    assert!(taken.resident(id).chosen_armor_order().is_none());
    assert_eq!(resume(&taken, &start).companion_armor_order(id), [inner]);
    let mut broken = w.clone();
    ruin(&mut broken, id, inner);
    assert_eq!(resume(&broken, &start).companion_armor_order(id), [outer]);
    w.hurt_part(id, BodyPart::Torso, u16::MAX);
    assert!(w.resident(id).chosen_armor_order().is_none());
    assert!(resume(&w, &start).companion_armor_order(id).is_empty());
}

/// Swap bodies and reload during control. The order follows the garments
/// across both swaps and an explicit reset survives another exchange.
#[test]
fn companion_armor_order_moves_with_the_controlled_body() {
    let (start, id, [inner, outer]) = dressed(["coat_inner", "coat_outer"]);
    let mut w = recruit(&start, id);
    let player_order = w.armor_order();
    w.set_companion_armor_order(id, &[outer, inner]).unwrap();
    w.control_npc(id).unwrap();
    assert_eq!(w.armor_order(), [outer, inner]);
    assert!(!w.can_sort_companion_armor(id));
    let mut w = resume(&w, &start);
    w.control_npc(id).unwrap();
    assert_eq!(w.armor_order(), player_order);
    assert_eq!(w.companion_armor_order(id), [outer, inner]);
    let mut w = resume(&w, &start);
    w.set_companion_armor_order(id, &[inner, outer]).unwrap();
    w.control_npc(id).unwrap();
    assert_eq!(w.armor_order(), [inner, outer]);
    assert!(w.move_armor(inner, true));
    w.control_npc(id).unwrap();
    assert_eq!(resume(&w, &start).companion_armor_order(id), [outer, inner]);
}

/// Give an ally a third layer, rearrange it during control, then recover
/// that item. The new body's outfit is the start of its trade history.
#[test]
fn companion_armor_handover_after_control_uses_the_returned_outfit() {
    let (start, id, [inner, outer]) = dressed(["coat_inner", "coat_outer"]);
    let mut w = recruit(&start, id);
    let gift = carry_item(&mut w, "coat_b");
    w.give_companion(id, gift, Handover::Wear).unwrap();
    w.set_companion_armor_order(id, &[outer, inner, gift])
        .unwrap();
    w.control_npc(id).unwrap();
    assert!(w.move_armor(gift, false));
    w.control_npc(id).unwrap();
    assert_eq!(w.companion_armor_order(id), [outer, gift, inner]);
    let mut w = resume(&w, &start);
    w.take_from_companion(id, gift).unwrap();
    let mut w = resume(&w, &start);
    assert_eq!(w.companion_armor_order(id), [outer, inner]);
    w.set_companion_armor_order(id, &[inner, outer]).unwrap();
    w.control_npc(id).unwrap();
    assert_eq!(w.armor_order(), [inner, outer]);
}

/// Leave exactly one liter of storage. Each garment fits after losing its
/// own pockets, and the NPC pays BN's layer and encumbrance costs on wear.
#[test]
fn companion_armor_dresses_from_own_pockets_and_pays_the_wearer() {
    let (start, id, [outer, inner]) = dressed(["coat_outer", "coat_inner"]);
    for (item, other, cost) in [(inner, outer, 225), (outer, inner, 170)] {
        let mut w = recruit(&start, id);
        w.npc_mut(id).moves = 0;
        w.forget_move_debt(id);
        let before = w.elapsed_moves;
        let player = w.armor_order();
        assert!(w.can_remove_companion_armor(id, item));
        w.remove_companion_armor(id, item).unwrap();
        assert_eq!(w.companion_armor_order(id), [other]);
        assert_eq!(w.resident(id).gear.as_ref().unwrap().carried, [item]);
        assert_eq!(w.companion_room(id).0, 0);
        assert!(w.cargo_item(item).is_some());
        assert!(w.instance(item).is_none());
        let mut w = resume(&w, &start);
        assert_eq!(w.clone().pay_move_debt(id, 1000), 750);
        assert!(w.can_wear_companion_armor(id, item));
        w.wear_companion_armor(id, item).unwrap();
        let mut w = resume(&w, &start);
        assert_eq!(w.companion_armor_order(id), [inner, outer]);
        assert!(w.resident(id).gear.as_ref().unwrap().carried.is_empty());
        assert_eq!(w.armor_order(), player);
        assert_eq!(w.elapsed_moves, before);
        assert_eq!(w.pay_move_debt(id, 1000), 750 - cost);
    }
}

/// A partly full pocket cannot take another coat after its own storage
/// disappears. Find the same damaged copy at the NPC's feet after reload.
#[test]
fn companion_armor_overflow_drops_at_the_wearer_once() {
    let (mut start, id, [inner, outer]) = dressed(["coat_inner", "coat_outer"]);
    let held = give_stored(&mut start, id, "box_small", "carried");
    let mut w = recruit(&start, id);
    w.set_companion_armor_order(id, &[outer, inner]).unwrap();
    w.set_cargo_damage(outer, 1);
    w.npc_mut(id).moves = 0;
    w.forget_move_debt(id);
    let before = w.elapsed_moves;
    w.remove_companion_armor(id, outer).unwrap();
    let mut w = resume(&w, &start);
    assert_eq!(w.companion_armor_order(id), [inner]);
    assert!(w.resident(id).chosen_armor_order().is_none());
    assert_eq!(w.resident(id).gear.as_ref().unwrap().carried, [held]);
    assert!(w.cargo_item(outer).is_none());
    let position = w.instance(outer).unwrap().position;
    assert_eq!(position, Some(w.resident(id).position));
    assert_ne!(position, Some(w.player));
    assert_eq!(w.item_damage(outer), 1);
    assert!(!w.can_wear_companion_armor(id, outer));
    assert!(!w.can_remove_companion_armor(id, outer));
    assert_eq!(w.elapsed_moves, before);
    assert_eq!(w.pay_move_debt(id, 1000), 750);
}

/// Both queries and commands check the current owner, slot, reach and
/// restrictions. A refusal must leave the complete save unchanged.
#[test]
fn companion_armor_rechecks_the_live_garment_and_owner() {
    let (mut start, id, [locked]) = dressed(["locked_coat"]);
    let held = give_stored(&mut start, id, "bat", "weapon");
    let box_id = give_stored(&mut start, id, "box_small", "carried");
    let coat = give_stored(&mut start, id, "coat_inner", "carried");
    let other = start.spawn_npc("guard", at(1, 2)).unwrap();
    let foreign = give_stored(&mut start, other, "coat_outer", "worn");
    let mut w = recruit(&start, id);
    let player = carry_item(&mut w, "coat_outer");
    let before = snap_json(&w);
    for item in [held, box_id, locked, foreign, player, u64::MAX] {
        assert!(!w.can_remove_companion_armor(id, item));
        assert!(w.remove_companion_armor(id, item).is_err());
        assert!(!w.can_wear_companion_armor(id, item));
        assert!(w.wear_companion_armor(id, item).is_err());
    }
    assert!(w.can_wear_companion_armor(id, coat));
    assert!(w.remove_companion_armor(id, coat).is_err());
    assert!(w.wear_companion_armor(u32::MAX, coat).is_err());
    assert_eq!(snap_json(&w), before);
    w.npc_mut(id).needs.sleeping = true;
    let before = snap_json(&w);
    assert!(w.wear_companion_armor(id, coat).is_err());
    assert_eq!(snap_json(&w), before);
}

/// A bandana and scarf can share a layer. Model that overlap with two
/// coats, re-equip the original in either order and reject a third copy.
#[test]
fn companion_armor_can_rewear_overlapping_layers_without_displacement() {
    let (mut start, id, [a, b, pack]) = dressed(["coat_a", "coat_b", "pack"]);
    let second = give_stored(&mut start, id, "coat_a", "carried");
    let third = give_stored(&mut start, id, "coat_a", "carried");
    let mut w = recruit(&start, id);
    w.remove_companion_armor(id, a).unwrap();
    let mut w = resume(&w, &start);
    assert!(w.can_wear_companion_armor(id, a));
    w.wear_companion_armor(id, a).unwrap();
    let mut w = resume(&w, &start);
    assert_eq!(w.resident(id).worn_ids(), [b, pack, a]);
    w.wear_companion_armor(id, second).unwrap();
    let mut w = resume(&w, &start);
    assert_eq!(w.resident(id).worn_ids(), [b, pack, a, second]);
    let before = snap_json(&w);
    assert!(!w.can_wear_companion_armor(id, third));
    assert!(w.wear_companion_armor(id, third).is_err());
    assert_eq!(snap_json(&w), before);
}

/// A power armor part needs its frame, which must stay until the part
/// comes off. Both copies begin in pockets and survive a save while worn.
#[test]
fn companion_armor_mounts_components_in_order_and_protects_the_frame() {
    let (mut start, id, []) = dressed([]);
    let part = give_stored(&mut start, id, "suit_part", "carried");
    let frame = give_stored(&mut start, id, "suit_frame", "carried");
    let mut w = recruit(&start, id);
    let before = snap_json(&w);
    assert!(w.wear_companion_armor(id, part).is_err());
    assert_eq!(snap_json(&w), before);
    w.wear_companion_armor(id, frame).unwrap();
    w.wear_companion_armor(id, part).unwrap();
    let mut w = resume(&w, &start);
    let before = snap_json(&w);
    assert!(!w.can_remove_companion_armor(id, frame));
    assert!(w.remove_companion_armor(id, frame).is_err());
    assert_eq!(snap_json(&w), before);
    w.remove_companion_armor(id, part).unwrap();
    w.remove_companion_armor(id, frame).unwrap();
    let w = resume(&w, &start);
    assert!(w.resident(id).gear.is_none());
    for item in [part, frame] {
        assert_eq!(
            w.instance(item).unwrap().position,
            Some(w.resident(id).position)
        );
    }
}

/// Reconcile a draft after equipping a third layer and after it breaks.
/// Neither a stale draft nor a replay may resurrect the carried copy.
#[test]
fn companion_armor_reconciles_edits_and_a_ruined_carried_garment() {
    let (mut start, id, [inner, outer]) = dressed(["coat_inner", "coat_outer"]);
    let carried = give_stored(&mut start, id, "coat_a", "carried");
    let mut w = recruit(&start, id);
    let draft = [outer, inner, outer, u64::MAX];
    w.wear_companion_armor(id, carried).unwrap();
    let updated = w.refreshed_companion_armor_order(id, &draft);
    assert_eq!(updated, [carried, outer, inner]);
    assert_eq!(w.companion_armor_order(id), [inner, carried, outer]);
    w.set_companion_armor_order(id, &updated).unwrap();
    let mut w = resume(&w, &start);
    ruin(&mut w, id, carried);
    let w = resume(&w, &start);
    assert_eq!(
        w.refreshed_companion_armor_order(id, &updated),
        [outer, inner]
    );
    assert_eq!(w.companion_armor_order(id), [outer, inner]);
    assert!(w.cargo_item(carried).is_none());
    assert!(w.resident(id).gear.as_ref().unwrap().carried.is_empty());
}

/// A carried coat breaks after being worn. The old loss record must stay
/// with that outfit across an unchanged return and disappear when a changed
/// body supplies a new baseline. Reload while controlling and after each exit.
#[test]
fn companion_armor_ruined_carried_copy_stays_with_its_original_body() {
    let (mut start, id, [inner, outer]) = dressed(["coat_inner", "coat_outer"]);
    let coat = give_stored(&mut start, id, "coat_a", "carried");
    let mut w = recruit(&start, id);
    w.wear_companion_armor(id, coat).unwrap();
    ruin(&mut w, id, coat);
    let mut w = resume(&w, &start);
    w.control_npc(id).unwrap();
    let controlled = resume(&w, &start);
    assert_eq!(controlled.armor_order(), [inner, outer]);
    assert!(controlled.resident(id).features.defense.is_none());
    for change in [false, true] {
        let mut w = controlled.clone();
        if change {
            assert!(w.move_armor(inner, true));
        }
        let order = w.armor_order();
        w.control_npc(id).unwrap();
        let w = resume(&w, &start);
        assert_eq!(w.companion_armor_order(id), order);
        assert_eq!(w.resident(id).features.defense.is_none(), change);
        assert!(w.cargo_item(coat).is_none());
        assert!(w.instance(coat).is_none());
    }
}

/// A gift is never an initial item. Wear it, stow it, and drop it after
/// losing the last available pockets, then replay the same ownership.
#[test]
fn companion_armor_tracks_a_gift_through_stowing_and_dropping() {
    let (start, id, [inner]) = dressed(["coat_inner"]);
    let mut w = recruit(&start, id);
    let gift = carry_item(&mut w, "coat_outer");
    w.give_companion(id, gift, Handover::Carry).unwrap();
    w.wear_companion_armor(id, gift).unwrap();
    w.remove_companion_armor(id, gift).unwrap();
    let mut w = resume(&w, &start);
    w.wear_companion_armor(id, gift).unwrap();
    w.remove_companion_armor(id, inner).unwrap();
    w.remove_companion_armor(id, gift).unwrap();
    let w = resume(&w, &start);
    assert_eq!(w.resident(id).gear.as_ref().unwrap().carried, [inner]);
    assert_eq!(
        w.instance(gift).unwrap().position,
        Some(w.resident(id).position)
    );
}

/// A fetched garment moves from the task log to the kit. Replay each
/// stage to catch duplicate ownership or a second copy after it breaks.
#[test]
fn companion_armor_preserves_one_copy_of_a_fetched_garment() {
    let (start, id, [inner]) = dressed(["coat_inner"]);
    let mut w = recruit(&start, id);
    let coat = w.place_single_by_id(at(1, 0), "coat_outer").unwrap();
    w.store_cargo(coat).unwrap();
    w.keep_fetched(id, coat);
    let mut w = resume(&w, &start);
    w.wear_companion_armor(id, coat).unwrap();
    assert!(w.fetched_by(id).is_empty());
    let mut w = resume(&w, &start);
    assert_eq!(w.companion_armor_order(id), [inner, coat]);
    ruin(&mut w, id, coat);
    let w = resume(&w, &start);
    assert_eq!(w.companion_armor_order(id), [inner]);
    assert!(w.cargo_item(coat).is_none());
}

/// A pickup made before the coat was created still belongs at the end of
/// the carried list. Let the ally fetch it, then stow and rewear the coat.
#[test]
fn companion_armor_keeps_survival_pickups_in_replay_order() {
    let (mut start, id, []) = dressed([]);
    let loose = start.place_single_by_id(at(2, 0), "box_small").unwrap();
    give_stored(&mut start, id, "pack", "worn");
    let coat = give_stored(&mut start, id, "coat_outer", "worn");
    let mut rules = Rules::default();
    rules.on.insert(AllyRule::AllowPickUp);
    rules.pickup.push(PickupRule {
        rule: "box_small".into(),
        active: true,
        exclude: false,
    });
    start
        .npc_mut(id)
        .features
        .profile
        .get_or_insert_with(Default::default)
        .rules = Some(rules);
    let mut w = recruit(&start, id);
    wait(&mut w, 5);
    assert_eq!(w.resident(id).gear.as_ref().unwrap().carried, [loose]);
    let mut w = resume(&w, &start);
    w.remove_companion_armor(id, coat).unwrap();
    assert_eq!(w.resident(id).gear.as_ref().unwrap().carried, [coat, loose]);
    let mut w = resume(&w, &start);
    w.wear_companion_armor(id, coat).unwrap();
    let w = resume(&w, &start);
    assert_eq!(w.resident(id).gear.as_ref().unwrap().carried, [loose]);
}

/// Changing a controlled body's gear makes all held copies part of its
/// new baseline. A fetched coat must not be counted as a second arrival.
#[test]
fn companion_armor_after_control_adopts_a_fetched_garment_once() {
    let (start, id, [inner, outer]) = dressed(["coat_inner", "coat_outer"]);
    let mut w = recruit(&start, id);
    let coat = w.place_single_by_id(at(1, 0), "coat_a").unwrap();
    w.store_cargo(coat).unwrap();
    w.keep_fetched(id, coat);
    w.control_npc(id).unwrap();
    assert!(w.move_armor(inner, true));
    w.control_npc(id).unwrap();
    let mut w = resume(&w, &start);
    assert!(w.fetched_by(id).is_empty());
    assert_eq!(w.companion_armor_order(id), [outer, inner]);
    w.wear_companion_armor(id, coat).unwrap();
    let w = resume(&w, &start);
    assert_eq!(w.companion_armor_order(id), [coat, outer, inner]);
    assert!(w.resident(id).gear.as_ref().unwrap().carried.is_empty());
}

/// The baseline can prove that an accessory was worn even if it lacks
/// armor stats. The same exception must never apply to an item in a pocket.
#[test]
fn companion_armor_keeps_only_the_original_unmodeled_accessory() {
    let (mut start, id, [legacy, pack, outer]) = dressed(["box_small", "pack", "coat_outer"]);
    let extra = give_stored(&mut start, id, "box_med", "carried");
    let mut w = recruit(&start, id);
    w.remove_companion_armor(id, outer).unwrap();
    let w = resume(&w, &start);
    assert_eq!(w.resident(id).worn_ids(), [legacy, pack]);
    assert_eq!(
        w.resident(id).gear.as_ref().unwrap().carried,
        [outer, extra]
    );
    assert!(!w.can_wear_companion_armor(id, extra));
    let mut bad: Value = serde_json::from_str(&snap_json(&w)).unwrap();
    let npc = &mut bad["community"]["npcs"][0];
    npc["gear"]["worn"] = json!([legacy, pack, extra]);
    npc["gear"]["carried"] = json!([outer]);
    npc["features"]["kit"]["worn"] = json!([legacy, pack, extra]);
    let saved: WorldSnapshot = serde_json::from_value(bad).unwrap();
    assert!(start
        .clone()
        .restore_snapshot(&saved, |_| unreachable!())
        .is_err());
}

/// A guard who joined after the initial save has no original clothing
/// list. Tamper with both the gear and the dressing history, keeping every
/// physical copy unique, so only the item type can expose the forgery.
#[test]
fn companion_armor_checks_late_arrivals_against_actual_clothing() {
    let mut start = world_with(&["........"; 3], at(1, 1), Wave::CURRENT);
    start.enable_mission_events(None).unwrap();
    let mut w = start.clone();
    let id = w.spawn_npc("guard", at(2, 1)).unwrap();
    let inner = give_stored(&mut w, id, "coat_inner", "worn");
    let outer = give_stored(&mut w, id, "coat_outer", "carried");
    let loose = give_stored(&mut w, id, "box_small", "carried");
    let mut w = recruit(&w, id);
    w.wear_companion_armor(id, outer).unwrap();
    let w = resume(&w, &start);
    assert_eq!(w.companion_armor_order(id), [inner, outer]);
    for keep_kit in [true, false] {
        let mut bad: Value = serde_json::from_str(&snap_json(&w)).unwrap();
        let npc = &mut bad["community"]["npcs"][0];
        npc["gear"]["worn"] = json!([inner, loose]);
        npc["gear"]["carried"] = json!([outer]);
        if keep_kit {
            npc["features"]["kit"]["worn"] = json!([inner, loose]);
        } else {
            npc["features"].as_object_mut().unwrap().remove("kit");
        }
        let saved: WorldSnapshot = serde_json::from_value(bad).unwrap();
        assert!(start
            .clone()
            .restore_snapshot(&saved, |_| unreachable!())
            .is_err());
    }
}
