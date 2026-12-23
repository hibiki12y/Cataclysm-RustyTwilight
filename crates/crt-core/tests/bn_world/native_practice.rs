//! The opening spell already includes XP earned in BN. Skill exercise is
//! still pending and comes from the entire session on its last turn.
use super::native_reading::{configured, reopen};
use super::*;

const SKILL: &str = "spellcraft";

fn practice(xp: u32, left: u32, counters: Value, edit: impl FnOnce(&mut Value)) -> BnSave {
    let files = books(json!([]), json!([{"id":SUBJECT, "xp":xp}]));
    let level = left == 1_000_000;
    edit_native(&files, "test.sav", |s| {
        let player = &mut s["player"];
        player["activity"] = json!({
            "type":"ACT_STUDY_SPELL", "name":SUBJECT, "actor":null,
            "moves_total":if level {10_100} else {180_000}, "moves_left":left,
            "values":counters, "str_values":[if level {"gain_level"} else {""},"study"]
        });
        edit(player);
    });
    let save = read(&files).unwrap();
    assert!(save.spell_study().unwrap().practice.is_some());
    drop(files);
    serde_json::from_slice(&serde_json::to_vec(&save).unwrap()).unwrap()
}

/// Replay the last partial turn at several speeds. One exercise award
/// includes the 282 XP already present, but only new rolls raise spell XP.
#[test]
fn native_practice_pays_for_the_final_partial_turn_once() {
    for (speed, left, turns) in [(83, 29, 1), (100, 100, 1), (83, 84, 2), (137, 275, 3)] {
        let save = practice(282, left, json!([282, 0, 0, 1799, 190]), |p| {
            p["speed"] = json!(speed)
        });
        let mut direct = configured(&save);
        assert_eq!(direct.speed(), speed);
        let status = direct.pending_spell_study().unwrap();
        assert_eq!(status.moves, 100 * turns);
        assert_eq!(status.practice.unwrap().earned, 282);
        let mut restored = reopen(&save, &direct);
        assert!(direct.resume_spell_study().unwrap());
        assert!(restored.resume_spell_study().unwrap());
        assert_eq!(bytes(&direct), bytes(&restored));
        let mut world = reopen(&save, &restored);
        let xp = world.spell_progress(SUBJECT).unwrap().xp;
        assert!((282..=282 + turns).contains(&xp));
        assert_eq!(world.elapsed_moves(), u64::from(turns) * 100);
        assert_eq!(world.skill(SKILL), 1);
        let training = world.training().unwrap();
        assert_eq!(training.practice[SKILL], 0);
        assert_eq!(training.experience, u64::from(xp));
        assert_eq!(training.focus, 99);
        assert_eq!(world.known_spells().count(), 1);
        assert!(!world.has_mutation("MAGUS"));
        assert!(world.resume_spell_study().is_err());
        assert_eq!(bytes(&direct), bytes(&world));
    }
}

/// The one-million sentinel means to wait for promotion. A native peak of
/// two doubles the final skill exercise only, leaving the spell at 4881 XP.
#[test]
fn native_practice_stops_at_promotion_and_preserves_skill_recovery() {
    for peak in [0, 2] {
        let save = practice(4880, 1_000_000, json!([19, 0, 0, 214]), |p| {
            p["skills"] = json!({"spellcraft":{"level":0,"highestlevel":peak}});
        });
        let mut world = configured(&save);
        let preview = world.pending_spell_study().unwrap();
        assert_eq!(preview.moves, 0);
        assert!(preview.practice.unwrap().until_level);
        assert_eq!(world.spell_progress(SUBJECT).unwrap().next, Some(4881));
        assert!(world.resume_spell_study().unwrap());
        let world = reopen(&save, &world);
        assert_eq!(world.spell_progress(SUBJECT).unwrap().xp, 4881);
        assert!(world.elapsed_moves() > 0 && world.elapsed_moves() < 1_000_000);
        let expected = if peak == 0 { 20 } else { 40 };
        assert_eq!(world.training().unwrap().practice[SKILL], expected);
        assert_eq!(world.training().unwrap().experience, u64::from(expected));
    }
}

/// BN's final speed-83 sample is already 380 XP over the spell cap.
/// Preserve that excess, avoid another class grant and respect the skill cap.
#[test]
fn native_practice_timed_overflow_survives_the_last_tick_and_reload() {
    let save = practice(173_968, 56, json!([381, 1, 0, 2168, 319]), |p| {
        p["speed"] = json!(83);
        p["skills"] = json!({"spellcraft":{"level":2,"exercise":15}});
    });
    let mut world = reopen(&save, &configured(&save));
    assert_eq!(world.spell_progress(SUBJECT).unwrap().xp, 173_968);
    assert_eq!(world.spell_progress(SUBJECT).unwrap().next, None);
    assert!(!world.can_study_spell(SUBJECT));
    assert!(world.resume_spell_study().unwrap());
    let world = reopen(&save, &world);
    let xp = world.spell_progress(SUBJECT).unwrap().xp;
    assert!((173_968..=173_969).contains(&xp));
    assert_eq!(world.elapsed_moves(), 100);
    assert_eq!(world.training().unwrap().practice[SKILL], 15);
    assert_eq!(world.training().unwrap().experience, 15);
    assert_eq!(world.training().unwrap().focus, 100);
}

/// A dark finish calls the skill handler, but another action simply
/// abandons the book. Both paths must preserve the previous spell XP.
#[test]
fn native_practice_dark_finish_and_wait_have_different_skill_outcomes() {
    for left in [160_000, 1_000_000] {
        let save = practice(4531, left, json!([31, 0, 0, 200]), |_| {});
        let opening = || {
            let mut world = configured(&save);
            world.enable_senses(save.calendar()).unwrap();
            assert!(!world.can_read_spellbook());
            world
        };
        for read in [true, false] {
            let mut world = opening();
            if read {
                assert!(!world.resume_spell_study().unwrap());
            } else {
                world.advance_time(100).unwrap();
            }
            let mut restored = opening();
            restored
                .restore_snapshot(&world.snapshot().unwrap(), |_| unreachable!())
                .unwrap();
            assert_eq!(bytes(&restored), bytes(&world));
            assert!(restored.pending_spell_study().is_none());
            assert_eq!(restored.elapsed_moves(), 100);
            assert_eq!(restored.spell_progress(SUBJECT).unwrap().xp, 4531);
            assert_eq!(
                restored.training().unwrap().experience,
                if read { 31 } else { 0 }
            );
            assert_eq!(
                restored.training().unwrap().focus,
                if read { 99 } else { 100 }
            );
        }
    }
}

/// The journal of a practice keeps the intelligence of each turn. A campaign
/// before the common limit of 100 cannot contain 21, a new one can.
#[test]
fn native_practice_of_an_earlier_campaign_refuses_a_higher_intelligence() {
    let new = practice(4880, 101, json!([19, 0, 0, 214]), |_| {});
    let mut raw = serde_json::to_value(&new).unwrap();
    rewind(&mut raw, "0.208.0");
    for (save, allowed) in [(serde_json::from_value(raw).unwrap(), false), (new, true)] {
        let mut world = configured(&save);
        assert!(world.resume_spell_study().unwrap());
        let mut edited: Value = serde_json::from_slice(&bytes(&world)).unwrap();
        *edited
            .pointer_mut(
                "/community/events/spell_training/books/native/practice/periods/0/intelligence",
            )
            .unwrap() = json!(21);
        let result = configured(&save)
            .restore_snapshot(&serde_json::from_value(edited).unwrap(), |_| unreachable!());
        let range = result
            .err()
            .is_some_and(|e| format!("{e:#}").contains("ability outside"));
        assert_eq!(range, !allowed);
    }
}

/// Alter work, mode, spending and the final XP independently. Failed
/// restores must leave the opening scene available for the original save.
#[test]
fn native_practice_rejects_impossible_results_before_publishing_the_world() {
    let save = practice(4880, 101, json!([19, 0, 0, 214]), |_| {});
    let mut world = configured(&save);
    assert!(world.resume_spell_study().unwrap());
    let snapshot: Value = serde_json::from_slice(&bytes(&world)).unwrap();
    let original = configured(&save);
    let mut copy = original.clone();
    for (field, replacement) in [
        ("source/practice/earned", json!(20)),
        ("source/practice/until_level", json!(true)),
        ("completed", json!([{"units":101,"turns":1}])),
        ("practice/elapsed", json!(100)),
        ("practice/end", json!("Dark")),
        ("practice/exercise", json!(u32::MAX)),
        ("practice/periods/0/units", json!(0)),
        ("practice/periods/0/intelligence", json!(101)),
        ("practice/periods/0/turns", json!(2)),
        ("practice/skill", json!(1)),
        ("xp", json!(4885)),
    ] {
        let mut edited = snapshot.clone();
        let key = if field == "xp" {
            format!("/magic/progression/xp/{SUBJECT}")
        } else {
            format!("/community/events/spell_training/books/native/{field}")
        };
        *edited
            .pointer_mut(&key)
            .unwrap_or_else(|| panic!("{field}")) = replacement;
        assert!(
            copy.restore_snapshot(&serde_json::from_value(edited).unwrap(), |_| unreachable!())
                .is_err(),
            "{field}"
        );
        assert_eq!(bytes(&copy), bytes(&original));
    }
    copy.restore_snapshot(&world.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&copy), bytes(&world));
}
