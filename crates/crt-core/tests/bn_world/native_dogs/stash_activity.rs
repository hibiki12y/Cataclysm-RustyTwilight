//! Preserve the already ordered ACT_STASH suffix. These records use the
//! same inventory references and costs as a v30 save after the first batch.
use super::*;
use crt_core::WorldSnapshot;
const ROCK: u64 = 7_721_179_260_546_711_553;
const AMMO: u64 = ROCK + 1;
const ROPE: u64 = ROCK + 2;

fn files() -> Files {
    let f = Files::new();
    let mut dog = armor::pet();
    feeding::effect(&mut dog, "ai_waiting", 4);
    dog["storage_item"] = json!({"typeid":"fanny"});
    dog["inv"] = json!([{"typeid":"bandages","charges":2},{"typeid":"chocolate","charges":2}]);
    actors(&f, json!([dog]));
    edit_native(&f, "test.sav", |j| {
        let p = &mut j["player"];
        p["moves"] = json!(-8);
        p["worn"] = json!([{"typeid":"jacket_leather"},{"typeid":"backpack"}]);
        p["inv"] = json!([{"typeid":"rock"},{"typeid":"9mm","charges":50,"id":AMMO},
            {"typeid":"chocolate","charges":1},{"typeid":"rope_6","id":ROPE},{"typeid":"rock","id":ROCK}]);
        p["activity"] = json!({"type":"ACT_STASH","actor":{"actor_type":"ACT_STASH","actor_data":{
            "relpos":[1,0,0],"progress":{"moves_total":21474836,"moves_left":21474836},
            "items":[[ROCK,1,112],[AMMO,7,101],[ROPE,1,118]]}}});
    });
    f
}

fn legacy(s: &BnSave) -> World<'static> {
    let mut w = trained(s);
    w.enable_native_animal_followers().unwrap();
    w.enable_native_pet_leashes().unwrap();
    w.enable_native_pet_orders().unwrap();
    w.enable_native_pet_bags().unwrap();
    w.enable_native_pet_storage().unwrap();
    w.enable_native_pet_stash().unwrap();
    w
}
fn game(s: &BnSave) -> World<'static> {
    let mut w = legacy(s);
    w.enable_native_pet_stash_activity().unwrap();
    w
}
fn state(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn copy(s: &BnSave, w: &World<'_>) -> World<'static> {
    let mut next = game(s);
    let snapshot: WorldSnapshot = serde_json::from_value(state(w)).unwrap();
    next.restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert_eq!(state(&next), state(w));
    next
}

/// Continue the measured suffix one calendar turn at a time. Imports with
/// ground loot and two identical rocks must move only the referenced rock.
#[test]
fn native_stash_preserves_order_credit_and_the_same_physical_stacks() {
    let s = files().load().unwrap();
    assert!(s.includes_native_pet_stash_activity());
    let mut w = copy(&s, &game(&s));
    let job = w.pet_stash_activity().unwrap();
    assert_eq!(
        (job.at, job.credit, job.remaining_moves, job.waiting_seconds),
        ([-6, -7, 0], -8, 331, 4)
    );
    assert_eq!(
        job.items
            .iter()
            .map(|i| (i.kind.as_str(), i.quantity, i.moves))
            .collect::<Vec<_>>(),
        [("rock", 1, 112), ("9mm", 7, 101), ("rope_6", 1, 118)]
    );
    let other = held(&w, "rock");
    let rock = job.items[0].id;
    let ammo = job.items[1].id;
    assert_ne!(other, rock);
    assert_eq!(w.pack_charges(ammo), Some(50));
    assert!(w.continue_pet_stash(0).is_err());
    let first = w.continue_pet_stash(1).unwrap();
    assert_eq!(
        (
            first.credit,
            first.elapsed_moves,
            first.stored,
            first.remaining_moves
        ),
        (-20, 100, 1, 219)
    );
    assert_eq!(w.pet_stash_activity().unwrap().waiting_seconds, 5);
    assert!(w.instance(other).is_some() && w.cargo_item(rock).is_some());
    let mut w = copy(&s, &w);
    let second = w.continue_pet_stash(1).unwrap();
    assert_eq!(
        (second.credit, second.moves, second.remaining_moves),
        (-21, 101, 118)
    );
    assert_eq!(w.pet_stash_activity().unwrap().waiting_seconds, 6);
    assert_eq!(w.pack_charges(ammo), Some(43));
    let mut w = copy(&s, &w);
    let last = w.continue_pet_stash(1).unwrap();
    assert!(last.finished && !last.cancelled);
    assert_eq!(
        (last.credit, last.moves, w.elapsed_moves()),
        (-39, 118, 300)
    );
    assert!(w.pet_stash_activity().is_none());
    assert!(w.continue_pet_stash(1).is_err());
    let w = copy(&s, &w);
    assert_eq!(w.native_animal_following(&w.monsters()[0]), Some(true));
    let bag = w.pet_bag(&w.monsters()[0]).unwrap();
    assert_eq!((bag.volume_ml, bag.weight_mg), (868, 1245000));
    assert_eq!(
        bag.contents.iter().map(|i| i.count).collect::<Vec<_>>(),
        [2, 2, 1, 7, 1]
    );
    let mut all = game(&s);
    let done = all.continue_pet_stash(u32::MAX).unwrap();
    assert_eq!((done.stored, done.moves, done.elapsed_moves), (3, 331, 300));
    assert_eq!(state(&w), state(&all));
}

/// A slow survivor's first credit is still insufficient. A free tail
/// follows the costly rock immediately, leaving only the rope for later.
#[test]
fn native_stash_delays_the_first_batch_but_includes_its_free_tail() {
    let f = files();
    edit_native(&f, "test.sav", |j| {
        let p = &mut j["player"];
        p["speed"] = json!(50);
        p["moves"] = json!(-50);
        p["activity"]["actor"]["actor_data"]["items"][1][2] = json!(0);
    });
    let s = f.load().unwrap();
    let mut w = game(&s);
    let r = w.continue_pet_stash(1).unwrap();
    assert_eq!(
        (r.moves, r.credit, r.stored, r.remaining_moves),
        (0, 0, 0, 230)
    );
    assert_eq!(w.pet_stash_activity().unwrap().waiting_seconds, 3);
    let mut w = copy(&s, &w);
    let r = w.continue_pet_stash(1).unwrap();
    assert_eq!(
        (r.moves, r.credit, r.stored, r.remaining_moves),
        (112, -62, 2, 118)
    );
    let mut w = copy(&s, &w);
    let r = w.continue_pet_stash(u32::MAX).unwrap();
    assert!(r.finished);
    assert_eq!((r.elapsed_moves, r.credit), (200, -80));
    copy(&s, &w);
}

/// A live actor can already have positive credit. Finish its current
/// turn before issuing any further speed, and retain partial charge ids.
#[test]
fn native_stash_uses_positive_credit_and_the_live_speed() {
    let f = files();
    edit_native(&f, "test.sav", |j| {
        j["player"]["moves"] = json!(113);
        j["player"]["speed"] = json!(150);
    });
    let s = f.load().unwrap();
    let mut w = game(&s);
    let first = w.continue_pet_stash(1).unwrap();
    assert_eq!(
        (first.elapsed_moves, first.credit, first.stored, first.moves),
        (0, -100, 2, 213)
    );
    let mut w = copy(&s, &w);
    let done = w.continue_pet_stash(1).unwrap();
    assert_eq!(
        (done.elapsed_moves, done.credit, done.stored),
        (100, -68, 1)
    );
    assert!(done.finished);
    copy(&s, &w);
}

/// Recheck capacity after each execution. The selected rounds keep
/// their own id and land on the animal if the bag is already full.
#[test]
fn native_stash_overflow_goes_to_the_partner_and_preserves_the_remainder() {
    let f = files();
    edit_native(&f, "test.sav", |j| {
        let mut previous = vec![json!({"typeid":"rope_6"}); 8];
        previous.push(json!({"typeid":"bandages","charges":4}));
        j["active_monsters"][0]["inv"] = Value::Array(previous);
        j["player"]["activity"]["actor"]["actor_data"]["items"] = json!([[AMMO, 7, 101]]);
    });
    let s = f.load().unwrap();
    let mut w = game(&s);
    let ammo = held(&w, "9mm");
    let at = w.monsters()[0].position;
    let before = w.pet_bag(&w.monsters()[0]).unwrap();
    assert!(before.volume_ml <= before.capacity_ml && before.capacity_ml - before.volume_ml < 35);
    let r = w.continue_pet_stash(1).unwrap();
    assert_eq!((r.dropped, r.stored, r.moves), (1, 0, 101));
    let w = copy(&s, &w);
    assert_eq!(w.pet_bag(&w.monsters()[0]).unwrap(), before);
    let part = w
        .instances()
        .find(|it| it.position == Some(at) && w.item_id(it.kind) == "9mm")
        .unwrap();
    assert_ne!(part.id, ammo);
    assert_eq!(
        (w.pack_charges(ammo), w.pack_charges(part.id)),
        (Some(43), Some(7))
    );
}

/// Cancellation must keep completed transfers and let AI waiting decay.
/// Another elapsed action cannot put this no-resume job on the backlog.
#[test]
fn native_stash_cancellation_never_requeues_completed_transfers() {
    let s = files().load().unwrap();
    let mut w = game(&s);
    w.continue_pet_stash(1).unwrap();
    w.cancel_pet_stash().unwrap();
    let mut w = copy(&s, &w);
    let before = state(&w);
    assert!(w.cancel_pet_stash().is_err() && w.continue_pet_stash(1).is_err());
    assert_eq!(state(&w), before);
    assert_eq!(w.native_animal_following(&w.monsters()[0]), Some(false));
    w.advance_time(500).unwrap();
    assert_eq!(w.native_animal_following(&w.monsters()[0]), Some(true));
    assert_eq!(w.pet_bag(&w.monsters()[0]).unwrap().contents.len(), 3);
    let mut w = game(&s);
    w.advance_time(100).unwrap();
    assert!(copy(&s, &w).pet_stash_activity().is_none());
}

/// Invalid references, wrong floors and unmatched actors omit only the
/// activity. A stale backlog entry gives no stash warning; it is only named
/// as a suspended activity.
#[test]
fn native_stash_import_rejects_ambiguous_ids_quantities_and_missing_partners() {
    for mode in 0..11 {
        let f = files();
        edit_native(&f, "test.sav", |j| {
            let p = &mut j["player"];
            let task = &mut p["activity"]["actor"]["actor_data"];
            match mode {
                0 => task["items"][0][0] = json!(ROCK - 1),
                1 => task["items"][0][0] = json!(ROPE),
                2 => task["items"][1][1] = json!(51),
                3 => task["items"][1][1] = json!(0),
                4 => task["items"][2][2] = json!(-1),
                5 => task["relpos"] = json!([1, 0, 1]),
                6 => p["inv"][0]["id"] = json!(AMMO),
                7 => p["activity"]["actor"]["actor_type"] = json!("ACT_DROP"),
                8 => j["active_monsters"][0]["pos_abs"] = json!([-6, -6, 0]),
                9 => {
                    j["active_monsters"][0]
                        .as_object_mut()
                        .unwrap()
                        .remove("storage_item");
                }
                _ => {
                    p["backlog"] = json!([p["activity"].take()]);
                }
            }
        });
        let s = f.load().unwrap();
        let w = game(&s);
        assert_eq!(
            s.warnings().iter().any(|m| m.contains("stash activity")),
            mode != 10,
            "{mode}"
        );
        assert!(w.pet_stash_activity().is_none());
        assert_eq!(w.pack_charges(held(&w, "9mm")), Some(50));
    }
}

/// Reject a forged cursor, timer or inventory slot before installing any
/// part of the snapshot, including when an older campaign lacks the gate.
#[test]
fn native_stash_restore_checks_the_queue_and_remains_atomic() {
    let s = files().load().unwrap();
    let mut fresh = game(&s);
    let initial = state(&fresh);
    assert!(fresh.enable_native_pet_stash_activity().is_err());
    let mut old = legacy(&s);
    assert!(!old.native_pet_stash_activity_enabled() && old.pet_stash_activity().is_none());
    assert!(old
        .restore_snapshot(&fresh.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    assert!(fresh
        .restore_snapshot(&old.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    let mut w = game(&s);
    w.continue_pet_stash(1).unwrap();
    for (key, value) in [
        ("next", json!(0)),
        ("next", json!(usize::MAX)),
        ("next", json!(3)),
        ("credit", json!(-19)),
        ("granted", json!(u64::MAX)),
        ("wait", json!(601)),
    ] {
        let mut raw = state(&w);
        raw["pet_stash_activity"]["pending"][key] = value;
        let bad: WorldSnapshot = serde_json::from_value(raw).unwrap();
        assert!(
            fresh.restore_snapshot(&bad, |_| unreachable!()).is_err(),
            "{key}"
        );
        assert_eq!(state(&fresh), initial);
    }
    let mut raw = state(&w);
    raw["zones"][0]["monsters"][0]["timers"]["stash_wait"] = json!(u64::MAX);
    let bad: WorldSnapshot = serde_json::from_value(raw).unwrap();
    assert!(fresh.restore_snapshot(&bad, |_| unreachable!()).is_err());
    for (field, value) in [
        ("slot", json!(usize::MAX)),
        ("quantity", json!(2)),
        ("moves", json!(401)),
    ] {
        let mut raw = serde_json::to_value(&s).unwrap();
        raw["pet_stash_activity"]["items"][0][field] = value;
        assert!(bag_loader::loaded(raw).is_err());
    }
    assert_eq!(state(&fresh), initial);
}

/// Continue the recorded sequence after taking off a waist pack. Both
/// split stacks follow it for free even with a negative movement balance.
#[test]
fn native_stash_finishes_the_worn_pack_and_both_free_stacks_together() {
    let f = files();
    edit_native(&f, "test.sav", |j| {
        let dog = &mut j["active_monsters"][0];
        dog["inv"] = json!([]);
        dog["effects"]["ai_waiting"]["12"]["duration"] = json!(2);
        let p = &mut j["player"];
        p["moves"] = json!(100);
        p["worn"] =
            json!([{"typeid":"fanny","id":ROCK},{"typeid":"jacket_leather"},{"typeid":"backpack"}]);
        p["inv"] = json!([{"typeid":"9mm","charges":50,"id":AMMO},{"typeid":"bandages","charges":3,"id":ROPE}]);
        p["activity"]["actor"]["actor_data"]["items"] =
            json!([[ROCK, 1, 250], [ROPE, 2, 0], [AMMO, 7, 0]]);
    });
    let s = f.load().unwrap();
    let mut w = game(&s);
    let waist = held(&w, "fanny");
    assert!(w.worn_armor_ids().any(|id| id == waist));
    let r = w.continue_pet_stash(1).unwrap();
    assert_eq!(
        (r.credit, r.stored, r.moves, r.elapsed_moves),
        (-150, 3, 250, 0)
    );
    assert!(r.finished);
    let w = copy(&s, &w);
    let bag = w.pet_bag(&w.monsters()[0]).unwrap();
    assert_eq!(bag.contents[0].slot, crt_core::PetBagSlot::Stored(waist));
    assert_eq!(bag.volume_ml, 341);
    assert_eq!(w.pack_charges(held(&w, "bandages")), Some(1));
    assert_eq!(w.pack_charges(held(&w, "9mm")), Some(43));
    assert_eq!(w.native_animal_following(&w.monsters()[0]), Some(true));
}

/// BN uses the queued order to recheck each item against the remaining
/// space. A large dropped stack cannot prevent a later small one fitting.
#[test]
fn native_stash_keeps_processing_after_a_late_capacity_change() {
    let f = files();
    edit_native(&f, "test.sav", |j| {
        let mut previous = vec![json!({"typeid":"bandages","charges":2})];
        previous.extend(vec![json!({"typeid":"rope_6"}); 8]);
        j["active_monsters"][0]["inv"] = Value::Array(previous);
        let p = &mut j["player"];
        p["moves"] = json!(-2);
        p["inv"][2] = json!({"typeid":"chocolate","charges":3,"id":ROCK+3});
        p["activity"]["actor"]["actor_data"]["items"] = json!([
            [ROCK + 3, 2, 108],
            [ROCK, 1, 112],
            [AMMO, 7, 101],
            [ROPE, 1, 118]
        ]);
    });
    let s = f.load().unwrap();
    let mut w = game(&s);
    let at = w.monsters()[0].position;
    assert_eq!(w.pet_bag(&w.monsters()[0]).unwrap().volume_ml, 2936);
    let first = w.continue_pet_stash(1).unwrap();
    assert_eq!(
        (first.credit, first.dropped, first.remaining_moves),
        (-10, 1, 331)
    );
    let mut w = copy(&s, &w);
    let last = w.continue_pet_stash(u32::MAX).unwrap();
    assert_eq!(
        (last.credit, last.stored, last.dropped, last.elapsed_moves),
        (-41, 1, 2, 300)
    );
    let w = copy(&s, &w);
    let b = w.pet_bag(&w.monsters()[0]).unwrap();
    assert_eq!(b.volume_ml, 2971);
    assert_eq!(b.contents.last().unwrap().count, 7);
    assert_eq!(w.pack_charges(held(&w, "chocolate")), Some(1));
    assert_eq!(w.pack_charges(held(&w, "9mm")), Some(43));
    for (name, count) in [("chocolate", 2), ("rock", 1), ("rope_6", 1)] {
        assert!(w.instances().any(|it| it.position == Some(at)
            && w.item_id(it.kind) == name
            && w.pack_charges(it.id).unwrap_or(it.count) == count));
    }
}

/// Fire can burn what the stash has already dropped on the tile of the dog
/// while the queue is still running. Such a save must load again: the test
/// lights that tile, waits two turns and reloads with the queue pending.
#[test]
fn native_stash_reloads_after_fire_burns_a_delivered_item() {
    let f = files();
    edit_native(&f, "test.sav", |j| {
        let mut previous = vec![json!({"typeid":"bandages","charges":2})];
        previous.extend(vec![json!({"typeid":"rope_6"}); 8]);
        j["active_monsters"][0]["inv"] = Value::Array(previous);
        let p = &mut j["player"];
        p["moves"] = json!(-2);
        p["inv"][2] = json!({"typeid":"chocolate","charges":3,"id":ROCK+3});
        p["activity"]["actor"]["actor_data"]["items"] = json!([
            [ROCK + 3, 2, 108],
            [ROCK, 1, 112],
            [AMMO, 7, 101],
            [ROPE, 1, 118]
        ]);
    });
    let s = f.load().unwrap();
    let burning = || {
        let mut w = game(&s);
        w.enable_environment(s.calendar(), 9).unwrap();
        w
    };
    let reload = |w: &World<'_>| {
        let mut next = burning();
        next.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(state(&next), state(w));
        next
    };
    let mut w = burning();
    let at = w.monsters()[0].position;
    assert_eq!(w.continue_pet_stash(1).unwrap().dropped, 1);
    let chocolate = |w: &World<'_>| {
        w.instances()
            .any(|it| it.position == Some(at) && w.item_id(it.kind) == "chocolate")
    };
    assert!(chocolate(&w));
    w.add_field(at, crt_core::FieldKind::Fire, 2).unwrap();
    w.continue_pet_stash(2).unwrap();
    assert!(!chocolate(&w));
    assert!(w.pet_stash_activity().is_some());
    let mut loaded = reload(&w);
    let rest = w.continue_pet_stash(u32::MAX).unwrap();
    assert_eq!(loaded.continue_pet_stash(u32::MAX).unwrap(), rest);
    assert_eq!(state(&loaded), state(&w));
    reload(&loaded);
}

/// Remove the floor record of item `id` from a saved world, or take one of
/// its charges.
fn edit_delivery(value: &mut Value, id: u64, gone: bool) {
    match value {
        Value::Array(rows) => {
            if gone {
                rows.retain(|row| row["object"]["id"] != json!(id));
            }
            rows.iter_mut().for_each(|row| edit_delivery(row, id, gone));
        }
        Value::Object(map) => {
            // A record keeps the charges of a pack beside its object.
            if !gone && map.get("object").is_some_and(|o| o["id"] == json!(id)) {
                assert_eq!(map.insert("loose".into(), json!(1)), Some(json!(2)));
            }
            map.values_mut().for_each(|v| edit_delivery(v, id, gone));
        }
        _ => {}
    }
}

/// Only fire excuses a delivery on the floor that no longer matches the
/// queue. The test edits the save after the first delivery: the chocolate is
/// gone or has one charge less. A game with the burning rule loads it, and a
/// game of 0.209.0, where fire burns no item, refuses it.
#[test]
fn only_a_game_with_burning_fuel_accepts_a_changed_delivery() {
    let f = files();
    edit_native(&f, "test.sav", |j| {
        let mut previous = vec![json!({"typeid":"bandages","charges":2})];
        previous.extend(vec![json!({"typeid":"rope_6"}); 8]);
        j["active_monsters"][0]["inv"] = Value::Array(previous);
        let p = &mut j["player"];
        p["moves"] = json!(-2);
        p["inv"][2] = json!({"typeid":"chocolate","charges":3,"id":ROCK+3});
        p["activity"]["actor"]["actor_data"]["items"] = json!([[ROCK + 3, 2, 108], [ROCK, 1, 112]]);
    });
    let new = f.load().unwrap();
    let mut old = serde_json::to_value(&new).unwrap();
    old["wave"] = json!(crt_core::Wave::of_release("0.209.0").unwrap());
    // That release read no sleep state or overmap from a BN save.
    for key in ["kcal_limit", "next_try", "cough_until", "atlas"] {
        old.as_object_mut().unwrap().remove(key);
    }
    let old: BnSave = serde_json::from_value(old).unwrap();
    for (s, accepted) in [(&new, true), (&old, false)] {
        let mut w = game(s);
        assert_eq!(w.continue_pet_stash(1).unwrap().dropped, 1);
        let delivered = w
            .instances()
            .find(|it| it.position.is_some() && w.item_id(it.kind) == "chocolate")
            .unwrap()
            .id;
        let saved = state(&w);
        for gone in [true, false] {
            let mut changed = saved.clone();
            edit_delivery(&mut changed, delivered, gone);
            let changed: WorldSnapshot = serde_json::from_value(changed).unwrap();
            let loaded = game(s).restore_snapshot(&changed, |_| unreachable!());
            match loaded {
                Ok(()) => assert!(accepted, "gone: {gone}"),
                Err(error) => {
                    assert!(!accepted, "gone: {gone}: {error:#}");
                    assert!(format!("{error:#}").contains("changed BN stash delivery"));
                }
            }
        }
    }
}

/// The original ammunition pack still contains 43 rounds after the split.
/// Check the delivered seven as well, both in the bag and on a full bag's tile.
#[test]
fn native_stash_restore_checks_both_halves_of_a_paid_split() {
    for full in [false, true] {
        let f = files();
        if full {
            edit_native(&f, "test.sav", |j| {
                j["active_monsters"][0]["inv"] = json!(vec![json!({"typeid":"rock"}); 12]);
            });
        }
        let s = f.load().unwrap();
        let mut w = game(&s);
        let result = w.continue_pet_stash(2).unwrap();
        assert_eq!(
            (result.stored, result.dropped),
            if full { (0, 2) } else { (2, 0) }
        );
        assert_eq!(w.pet_stash_activity().unwrap().items.len(), 1);
        let mut restored = copy(&s, &w);
        assert!(restored.continue_pet_stash(1).unwrap().finished);
        let mut raw = state(&w);
        let mut fresh = game(&s);
        let original = state(&fresh);
        let split = raw["pet_stash_activity"]["pending"]["split_ids"][0]
            .as_u64()
            .unwrap();
        for ids in [json!([]), json!([0]), json!([split, split])] {
            let mut changed = raw.clone();
            changed["pet_stash_activity"]["pending"]["split_ids"] = ids;
            let bad: WorldSnapshot = serde_json::from_value(changed).unwrap();
            assert!(fresh.restore_snapshot(&bad, |_| unreachable!()).is_err());
            assert_eq!(state(&fresh), original);
        }
        let delivered = if full {
            &mut raw["zones"][0]["ground"]
        } else {
            &mut raw["inventory"]["cargo"]
        };
        let rounds = delivered
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|r| r["object"]["kind"] == "9mm" && r["loose"] == 7)
            .unwrap();
        rounds["loose"] = json!(8);
        let bad: WorldSnapshot = serde_json::from_value(raw).unwrap();
        assert!(
            fresh.restore_snapshot(&bad, |_| unreachable!()).is_err(),
            "full: {full}"
        );
        assert_eq!(state(&fresh), original);
    }
}
