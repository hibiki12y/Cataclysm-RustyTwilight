//! BN treats the direction as a choice of physical target. Only an
//! escaped capture costs moves. Old campaigns retain their original cost.
use super::*;
use crate::community::{CatOutcome, CatReport};

fn modern(far: bool, seed: u64) -> World<'static> {
    let mut w = game(far);
    w.enable_imported_cat_carriers(vec![]).unwrap();
    w.enable_native_cat_capture(seed).unwrap();
    w
}

fn toward(w: &World<'_>, at: Point) -> Direction {
    Direction::ALL
        .into_iter()
        .find(|&d| w.player().neighbor(d) == Some(at))
        .unwrap()
}

fn adjacent(w: &mut World<'_>) -> Direction {
    let at = w.monsters()[named(w)].position;
    approach(w, at);
    toward(w, at)
}

/// The west square belongs to Claire. Releasing there costs nothing,
/// changes no bytes and leaves the exact same occupant for the next try.
#[test]
fn directed_cat_blocked_and_first_turn_release() {
    let mut start = contained::imported_cage();
    start.enable_native_cat_capture(29).unwrap();
    let mut w = resume(&start, &start);
    let id = w.native_cat_cage(7).unwrap();
    let occupied = w.npc(1).unwrap().position;
    let blocked = toward(&w, occupied);
    assert_eq!(w.native_cat_action_in(blocked), Some((7, occupied, true)));
    assert_eq!(w.native_cat_chance(Some(blocked)), None);
    let before = bytes(&w);
    let blocked_report = w.interact_native_cat(Some(blocked)).unwrap();
    assert_eq!(
        blocked_report,
        CatReport {
            uid: 7,
            cage: id,
            at: occupied,
            outcome: CatOutcome::Blocked,
            one_in: None,
            moves: 0
        }
    );
    assert_eq!(bytes(&w), before);
    assert!(w.valid_cat_report(blocked_report));
    assert!(!w.valid_cat_report(CatReport {
        moves: 100,
        ..blocked_report
    }));
    assert_eq!(
        serde_json::to_value(blocked_report).unwrap()["outcome"],
        "blocked"
    );
    let dir = Direction::North;
    let at = w.player().neighbor(dir).unwrap();
    let result = w.interact_native_cat(Some(dir)).unwrap();
    assert_eq!(result.outcome, CatOutcome::Released);
    assert_eq!(result.at, at);
    assert!(w.valid_cat_report(result));
    assert!(!w.valid_cat_report(blocked_report));
    assert!(!w.valid_cat_report(CatReport {
        one_in: Some(7),
        ..result
    }));
    assert_eq!(result.moves, 0);
    let mut w = resume(&start, &w);
    assert_eq!(w.monsters()[named(&w)].position, at);
    assert!(w.quest_ready(1));
    assert_eq!(w.native_cat_chance(Some(dir)), Some(7));
    let recapture = w.interact_native_cat(Some(dir)).unwrap();
    assert_eq!(recapture.outcome, CatOutcome::Captured);
    assert_eq!(recapture.moves, 0);
    assert!(w.valid_cat_report(recapture));
    assert!(!w.valid_cat_report(CatReport {
        one_in: Some(1),
        ..recapture
    }));
    let mut w = resume(&start, &w);
    assert_eq!(w.elapsed_moves(), 0);
    assert_eq!(w.caged_cat(recapture.cage), Some((7, 9)));
    assert!(!w.quest_ready(1));
    refuses(&start, &w, "/cat_trips/7/past/0/cage", json!(0));
    refuses(&start, &w, "/cat_trips/7/past/0/released_at", json!(1));
    refuses(&start, &w, "/cat_trips/7/past/0/hp", json!(8));
    w.interact_field_at(0).unwrap();
    let mut w = resume(&start, &w);
    assert_eq!(w.elapsed_moves(), 0);
    assert!(w.quest_ready(1));
    assert_eq!(
        w.interact_npc(1, report()).unwrap().completed.as_deref(),
        Some(CATS)
    );
    let w = resume(&start, &w);
    assert_eq!(w.native_cat_action(), None);
}

/// An escaped attempt must spend exactly one adjusted second. Previewing
/// the same target, saving and restoring do not advance the capture roll.
#[test]
fn directed_cat_escape_matches_one_turn_and_replays() {
    let start = modern(false, 0);
    let mut w = start.clone();
    let dir = adjacent(&mut w);
    let mut expected = w.clone();
    let before = bytes(&w);
    for _ in 0..3 {
        assert_eq!(w.native_cat_chance(Some(dir)), Some(7));
        assert_eq!(w.native_cat_chance(None), Some(7));
    }
    assert_eq!(bytes(&w), before);
    let mut copy = resume(&start, &w);
    let report = w.interact_native_cat(Some(dir)).unwrap();
    assert_eq!(report.outcome, CatOutcome::Escaped);
    assert_eq!(report.one_in, Some(7));
    assert_eq!(report.moves, 100);
    assert!(w.valid_cat_report(report));
    assert!(!w.valid_cat_report(CatReport {
        one_in: Some(1),
        ..report
    }));
    assert_eq!(copy.interact_native_cat(None).unwrap(), report);
    expected.advance_time(expected.elapsed_cost(100)).unwrap();
    assert_eq!(bytes(&w), bytes(&expected));
    let w = resume(&start, &w);
    assert_eq!(bytes(&copy), bytes(&w));
    assert_eq!(w.native_cat_cage(7), None);
    refuses(&start, &w, "/events/cat_seed", json!(42));
}

/// Pick a weak sibling instead of the default injured cat. Empty squares
/// and the untagged local lookalike must leave the whole campaign intact.
#[test]
fn directed_cat_selects_one_specific_adjacent_target() {
    let start = modern(false, 0);
    let mut w = start.clone();
    let dir = adjacent(&mut w);
    let other = w.monsters()[2].position;
    let sibling = toward(&w, other);
    assert_ne!(sibling, dir);
    assert_eq!(w.native_cat_chance(Some(sibling)), Some(1));
    let before = bytes(&w);
    assert_eq!(w.native_cat_action_in(Direction::North), None);
    assert!(w.interact_native_cat(Some(Direction::North)).is_err());
    let decoy = toward(&w, w.monsters()[0].position);
    assert_eq!(w.native_cat_action_in(decoy), None);
    assert!(w.interact_native_cat(Some(decoy)).is_err());
    assert_eq!(bytes(&w), before);
    let report = w.interact_native_cat(Some(sibling)).unwrap();
    assert_eq!(
        (report.at, report.outcome, report.moves, report.one_in),
        (other, CatOutcome::Captured, 0, Some(1))
    );
    let w = resume(&start, &w);
    assert_eq!(w.caged_cat(report.cage), Some((7, 1)));
    assert!(w.valid_cat_report(report));
    assert_eq!(w.monsters()[named(&w)].hp, 9);
    assert_eq!(w.elapsed_moves(), 0);
}

/// A tame full-health cat needs no roll. A non-friendly one has a one in
/// ten chance at full health and the original one in seven when injured.
#[test]
fn directed_cat_uses_original_friendliness_and_integer_health() {
    for (friendly, hp, denominator) in [
        (-1, 12, 1),
        (0, 12, 10),
        (0, 9, 7),
        (0, 3, 2),
        (0, 2, 1),
        (0, 1, 1),
    ] {
        let save = source(false, |row| {
            row["active_monsters"][1]["friendly"] = json!(friendly);
            row["active_monsters"][1]["hp"] = json!(hp);
        });
        let mut start = before_carriers(&save);
        start.enable_native_cat_carriers().unwrap();
        start.enable_imported_cat_carriers(vec![]).unwrap();
        start.enable_native_cat_capture(42).unwrap();
        let mut w = start.clone();
        let dir = adjacent(&mut w);
        assert_eq!(w.native_cat_chance(Some(dir)), Some(denominator));
        if denominator == 1 {
            let report = w.interact_native_cat(Some(dir)).unwrap();
            assert_eq!(report.outcome, CatOutcome::Captured);
            let w = resume(&start, &w);
            assert_eq!(w.caged_cat(report.cage), Some((7, hp)));
        }
    }
}

/// Repeated uses on the departure and arrival maps must retire every old
/// visitor slot while preserving the original HP, gear and mission tag.
#[test]
fn directed_cat_recapture_and_crossing_keep_one_original() {
    let start = modern(true, 42);
    let mut w = start.clone();
    let zone = visit(&mut w);
    let i = named(&w);
    let slot = w.zombies[i].spawn_index;
    w.zombies[i].hp = 2;
    let stamp = w.elapsed_moves();
    let first = w.interact_native_cat(None).unwrap();
    assert_eq!(first.outcome, CatOutcome::Captured);
    for dest in [zone.as_str(), "valley", zone.as_str(), "valley"] {
        if dest != w.active_zone() {
            w.enter_zone(dest, None).unwrap();
        }
        w = resume(&start, &w);
        assert_eq!(w.native_cat_cage(7), Some(first.cage));
        let released = w.interact_native_cat(None).unwrap();
        assert_eq!(released.outcome, CatOutcome::Released);
        w = resume(&start, &w);
        let cat = &w.monsters()[named(&w)];
        assert_eq!(w.monster_origin(cat), (zone.as_str(), slot));
        assert_eq!(cat.hp, 2);
        assert_eq!(cat.native.as_ref().unwrap().items.len(), 2);
        assert_eq!(cat.special_ready_at(SpecialAttack::Scratch), Some(800));
        let dir = toward(&w, released.at);
        let again = w.interact_native_cat(Some(dir)).unwrap();
        assert_eq!((again.outcome, again.moves), (CatOutcome::Captured, 0));
        w = resume(&start, &w);
        assert_eq!(w.elapsed_moves(), stamp);
        assert_eq!(w.kills(), 0);
    }
    w.interact_field_at(0).unwrap();
    let mut w = resume(&start, &w);
    assert!(w.quest_ready(1));
    let giver = w.npc(1).unwrap().position;
    approach(&mut w, giver);
    assert_eq!(
        w.interact_npc(1, report()).unwrap().completed.as_deref(),
        Some(CATS)
    );
    let mut w = resume(&start, &w);
    assert!(w.native_cat_action().is_none());
    assert!(w.interact_npc(1, report()).is_err());
}

/// An unversioned command still follows the old guaranteed, one-turn
/// rule. A modern successful roll can be saved and repeated at turn zero.
#[test]
fn directed_cat_preserves_legacy_cost_and_verifies_modern_rolls() {
    let mut legacy = game(false);
    legacy.enable_imported_cat_carriers(vec![]).unwrap();
    let dir = adjacent(&mut legacy);
    assert_eq!(legacy.native_cat_action_in(dir), None);
    assert_eq!(legacy.native_cat_chance(None), None);
    assert!(legacy.interact_native_cat(Some(dir)).is_err());
    let cost = legacy.elapsed_cost(100);
    legacy.interact_field_at(0).unwrap();
    assert_eq!(legacy.elapsed_moves(), u64::from(cost));
    assert!(legacy.native_cat_cage(7).is_some());
    let start = modern(false, 7);
    let mut w = start.clone();
    let dir = adjacent(&mut w);
    w.interact_field_at(0).unwrap();
    let mut w = resume(&start, &w);
    assert!(w.native_cat_cage(7).is_some());
    assert_eq!(w.elapsed_moves(), 0);
    w.interact_native_cat(Some(dir)).unwrap();
    let latest = w.interact_native_cat(Some(dir)).unwrap();
    assert_eq!(latest.outcome, CatOutcome::Captured);
    let w = resume(&start, &w);
    assert_eq!(w.elapsed_moves(), 0);
    refuses(&start, &w, "/cat_trips/7/past/0/released_at", json!(1));
    refuses(&start, &w, "/cat_trips/7/past/0/hp", json!(8));
    refuses(&start, &w, "/cat_trips/7/hp", json!(8));
}

/// Catch the cat while it burns. The cage keeps the end of the fire, and the
/// saved time must be the one BN wrote, because this world cannot light a new
/// fire. After the release the cat burns on and dies without a kill for anyone.
#[test]
fn directed_cat_keeps_its_fire_in_the_cage() {
    let save = source(false, |row| {
        let target = &mut row["active_monsters"][1];
        target["friendly"] = json!(-1);
        target["effects"] = json!({"onfire":{"12":{
            "eff_type":"onfire","bp":"num_bp","intensity":1,"duration":3}}});
    });
    let mut start = before_carriers(&save);
    start.enable_death_effects().unwrap();
    start.enable_death_spawns().unwrap();
    start.enable_death_blasts().unwrap();
    start.enable_native_cat_carriers().unwrap();
    start.enable_imported_cat_carriers(vec![]).unwrap();
    start.enable_native_cat_capture(42).unwrap();
    let mut w = start.clone();
    let dir = adjacent(&mut w);
    assert_eq!(w.monsters()[named(&w)].burning_until(), 400);
    let report = w.interact_native_cat(Some(dir)).unwrap();
    assert_eq!(report.outcome, CatOutcome::Captured);
    let mut w = resume(&start, &w);
    for until in [300, 350, 500] {
        refuses(
            &start,
            &w,
            "/cat_trips/7/timers/burning_until",
            json!(until),
        );
    }
    w.interact_native_cat(Some(dir)).unwrap();
    let mut w = resume(&start, &w);
    assert_eq!(w.monsters()[named(&w)].burning_until(), 400);
    w.advance_time(400).unwrap();
    assert!(w
        .monsters()
        .iter()
        .all(|m| w.mission_monster_name(m) != Some("Hazel")));
    assert_eq!(w.kills(), 0);
    resume(&start, &w);
}

/// A chicken cage that holds a creature of the carrier rules is no cage for
/// the quest cat. With a second, empty cage the cat goes into that one.
#[test]
fn directed_cat_does_not_share_a_full_cage() {
    for spare in [false, true] {
        let save = source(false, |row| {
            if spare {
                row["player"]["inv"] = json!([{"typeid":"chicken_cage"},{"typeid":"chicken_cage"}]);
            }
        });
        let mut start = before_carriers(&save);
        start.enable_wave(crate::Wave::CURRENT).unwrap();
        start.enable_native_cat_carriers().unwrap();
        start.enable_imported_cat_carriers(vec![]).unwrap();
        start.enable_native_cat_capture(42).unwrap();
        let mut w = start.clone();
        let dir = adjacent(&mut w);
        let cage = w
            .instances()
            .find(|i| w.item_id(i.kind) == "chicken_cage")
            .unwrap()
            .id;
        let free = Direction::ALL
            .into_iter()
            .filter_map(|d| w.player().neighbor(d))
            .find(|&p| w.free_square(p))
            .unwrap();
        w.spawn_monster(free, "mon_squirrel").unwrap();
        let index = w.zombies.iter().position(|m| m.position == free).unwrap();
        w.contain(index, cage).unwrap();
        match w.interact_native_cat(Some(dir)) {
            Ok(report) if spare => {
                assert_eq!(report.outcome, CatOutcome::Captured);
                assert_ne!(report.cage, cage);
            }
            report => assert!(!spare && report.is_err(), "{report:?}"),
        }
        assert!(w.carried_creature(cage).is_some());
        w.validate_carriers().unwrap();
    }
}
