//! Survivors of BN with abilities beyond the ones a new character can have.
//! BN limits strength, dexterity, intelligence and perception to 20 only while
//! a character is created. A debug menu or an event can raise them later.
use super::private_training as training;
use super::style_training::bytes;
use super::*;
use crt_core::{AbilityOutOfRange, Action, BodyPart, Direction::East, Outcome, Survivor};

const NAMES: [&str; 4] = ["str_max", "dex_max", "int_max", "per_max"];

fn set(files: &Files, stats: [i64; 4]) {
    edit_native(files, "test.sav", |s| {
        for (name, value) in NAMES.into_iter().zip(stats) {
            s["player"][name] = json!(value);
        }
    });
}

fn stats(save: &BnSave) -> [u8; 4] {
    let s = &save.profile().stats;
    [s.strength, s.dexterity, s.intelligence, s.perception]
}

/// The BN directory does not exist any more when the campaign starts.
fn stored(save: &BnSave) -> BnSave {
    let copy: BnSave = serde_json::from_slice(&serde_json::to_vec(save).unwrap()).unwrap();
    copy.validate().unwrap();
    copy
}

fn older(save: &BnSave, release: &str) -> BnSave {
    let mut raw = serde_json::to_value(save).unwrap();
    rewind(&mut raw, release);
    serde_json::from_value(raw).unwrap()
}

/// A survivor beside a chain-link fence, with a loaded pistol in the pack.
fn yard(stats: [i64; 4]) -> BnSave {
    let files = Files::new();
    set(&files, stats);
    edit_native(&files, "test.sav", |s| {
        s["active_monsters"] = json!([]);
        s["player"]["worn"] = json!([{"typeid":"backpack"}]);
        s["player"]["weapon"] = json!({"typeid":"glock_19","contents":{"items":[
            {"typeid":"glockmag","contents":{"items":[{"typeid":"9mm","charges":15}]}}]}});
    });
    files.map(&json!([{"version":30,"coordinates":[-1,-1,0],
        "terrain":[["t_floor",66],"t_chainfence",["t_floor",77]]}]));
    stored(&files.load().unwrap())
}

fn outside(save: &BnSave) -> World<'static> {
    let mut w = start(save);
    w.enable_settlement(save.calendar()).unwrap();
    w.enable_senses(save.calendar()).unwrap();
    w.enable_mobility(0).unwrap();
    w
}

fn resume(mut fresh: World<'static>, w: &World<'_>) -> World<'static> {
    let saved = bytes(w);
    fresh
        .restore_snapshot(&serde_json::from_slice(&saved).unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&fresh), saved);
    fresh
}

/// Import four different abilities above 20 and count what they change: the
/// load, the health of the torso and the sight. Save after half of the turns
/// and compare the rest of the game with one that never stopped.
#[test]
fn abilities_above_twenty_keep_their_value_through_a_save() {
    let save = yard([30, 45, 28, 35]);
    assert_eq!(stats(&save), [30, 45, 28, 35]);
    let mut w = outside(&save);
    let s = w.survivor().unwrap();
    assert_eq!((s.strength, s.dexterity), (30, 45));
    assert_eq!(s.weight_capacity_mg(), 133_000_000);
    assert_eq!(w.injuries().unwrap().part(BodyPart::Torso).max_hp, 150);
    assert_eq!(w.perception(), 35);
    let training = serde_json::to_value(w.training().unwrap()).unwrap();
    assert_eq!(training["stats"]["intelligence"], 28);

    let at = w.player();
    assert_eq!(w.apply(Action::Shout), Outcome::Shouted);
    assert_eq!(w.sound_at(at), 65 + 2 * 30);
    w.advance_time(700).unwrap();
    let mut other = resume(outside(&save), &w);
    for game in [&mut w, &mut other] {
        let target = Point {
            x: at.x,
            y: at.y + 4,
        };
        assert_eq!(game.apply(Action::Shoot(target)), Outcome::Fired);
        game.climb(East).unwrap();
        assert_eq!(game.player().x, at.x + 2);
        game.advance_time(700).unwrap();
        assert_eq!(game.survivor().unwrap().strength, 30);
    }
    assert_eq!(bytes(&other), bytes(&w));
    resume(outside(&save), &w);
}

/// Every ability accepts the whole common range. A value outside it, also one
/// that no byte can hold, stops the import with a refusal that names the
/// ability, the value and the range instead of a changed survivor.
#[test]
fn the_common_limit_applies_to_every_ability() {
    let files = Files::new();
    for i in 0..4 {
        for value in [1_i64, 20, 21, 100] {
            let mut all = [8; 4];
            all[i] = value;
            set(&files, all);
            let save = stored(&files.load().unwrap());
            assert_eq!(i64::from(stats(&save)[i]), value);
            let w = start(&save);
            assert!(w.hp() > 0);
            resume(start(&save), &w);
        }
        for value in [-1_i64, 0, 101, 300] {
            let mut all = [8; 4];
            all[i] = value;
            set(&files, all);
            let error = files.load().unwrap_err();
            let refused = error.downcast_ref::<AbilityOutOfRange>().unwrap();
            assert_eq!(refused.value, value);
            assert_eq!((refused.min, refused.max), (1, 100));
            let name = ["strength", "dexterity", "intelligence", "perception"][i];
            assert_eq!(
                refused.to_string(),
                format!("{name} must be from 1 to 100, not {value}")
            );
        }
    }
}

/// A strong, quick and sharp survivor at the very limit can still shout,
/// shoot and climb. These costs subtract dexterity and strength.
#[test]
fn costs_never_drop_below_zero_at_the_limit() {
    let save = yard([100; 4]);
    let mut w = outside(&save);
    let at = w.player();
    assert_eq!(w.apply(Action::Shout), Outcome::Shouted);
    assert_eq!(w.sound_at(at), 255);
    let target = Point {
        x: at.x,
        y: at.y + 4,
    };
    assert!(w.shot_preview(target).unwrap().range > 0);
    assert_eq!(w.apply(Action::Shoot(target)), Outcome::Fired);
    let before = w.elapsed_moves();
    w.climb(East).unwrap();
    assert!((1..=400).contains(&(w.elapsed_moves() - before)));
    resume(outside(&save), &w);

    // Without the settlement rules the fence uses the general climbing cost.
    let mut w = start(&save);
    w.enable_mobility(0).unwrap();
    w.climb(East).unwrap();
    assert_eq!(w.player().x, at.x + 2);
}

/// BN makes a shot less exact while perception or dexterity is below 20.
/// Above that neither helps any more, so three such shooters compare equal.
#[test]
fn a_shot_gains_nothing_from_perception_above_twenty() {
    let spread = |dexterity, perception| {
        let w = outside(&yard([8, dexterity, 8, perception]));
        let at = w.player();
        let target = Point {
            x: at.x,
            y: at.y + 4,
        };
        w.shot_preview(target).unwrap().dispersion
    };
    let best = spread(20, 20);
    assert!(spread(20, 19) > best);
    assert!(spread(18, 20) > best);
    for (dexterity, perception) in [(20, 21), (20, 35), (20, 100), (35, 20), (100, 100)] {
        assert_eq!(spread(dexterity, perception), best);
    }
}

/// Climb a fence of 400 moves with ten moves less for each point of dexterity.
/// With the settlement rules the floor behind it costs another 100, and a
/// survivor beyond 40 gets the rest off that. No climb is entirely free.
#[test]
fn a_quick_climber_saves_moves_behind_the_fence_too() {
    let climb = |dexterity, settled| {
        let save = yard([8, dexterity, 8, 8]);
        let begin = || {
            if settled {
                return outside(&save);
            }
            let mut w = start(&save);
            w.enable_mobility(0).unwrap();
            w
        };
        let mut w = begin();
        let x = w.player().x;
        w.climb(East).unwrap();
        assert_eq!(w.player().x, x + 2);
        resume(begin(), &w);
        w.elapsed_moves()
    };
    for (dexterity, settled, alone) in [
        (20, 300, 200),
        (40, 100, 1),
        (45, 50, 1),
        (50, 1, 1),
        (100, 1, 1),
    ] {
        assert_eq!(climb(dexterity, true), settled, "{dexterity}");
        assert_eq!(climb(dexterity, false), alone, "{dexterity}");
    }
}

/// Pay for a class, stop before it begins and learn with an intelligence of
/// 35. The class records that number, so a save after it must load as well.
#[test]
fn a_lesson_in_progress_keeps_a_high_intelligence() {
    let lesson = |intelligence| {
        let save = training::teacher_with("TALK_REFUGEE_Uyen_1", 1800, 0, |player| {
            player["int_max"] = json!(intelligence);
        });
        let mut w = training::start_class(&save);
        w.interact_npc(1, training::study()).unwrap();
        let mut w = training::reload(&w, &save);
        let before = w.elapsed_moves();
        w.interact_npc(1, NpcAction::ResumeLesson).unwrap();
        assert_eq!(w.skill("speech"), 1);
        let w = training::reload(&w, &save);
        (w.elapsed_moves() - before, bytes(&w))
    };
    let (genius, saved) = lesson(35);
    let (average, _) = lesson(8);
    assert!(genius < average, "{genius} >= {average}");
    assert!(String::from_utf8(saved)
        .unwrap()
        .contains(r#""intelligence":35"#));
}

/// A mutation raises 18 to 22. Games before the common limit cut the total
/// off at 20 and must repeat that. A new campaign keeps the whole number.
#[test]
fn an_earlier_campaign_still_cuts_the_total_off() {
    let files = Files::new();
    set(&files, [18; 4]);
    edit_native(&files, "test.sav", |s| {
        s["player"]["traits"] = json!(["PER_UP_3", "INT_UP_3", "DEX_UP_3", "STR_UP_3"]);
    });
    let new = files.load().unwrap();
    for (save, total) in [
        (older(&new, "0.206.0"), 20),
        (older(&new, "0.208.0"), 20),
        (stored(&new), 22),
    ] {
        let mutated = || {
            let mut w = start(&save);
            w.enable_mutation_progression().unwrap();
            w
        };
        let mut w = mutated();
        assert_eq!(w.perception(), total);
        assert_eq!(w.survivor().unwrap().strength, 18);
        assert_eq!(w.injuries().unwrap().part(BodyPart::Torso).max_hp, 126);
        w.advance_time(500).unwrap();
        let mut other = resume(mutated(), &w);
        other.advance_time(500).unwrap();
        assert_eq!(other.perception(), total);
    }
}

/// An import of an earlier release never held an ability above 20. An edited
/// one is refused both as a file and as the survivor of a world.
#[test]
fn an_earlier_import_refuses_an_ability_above_twenty() {
    let new = yard([8, 21, 8, 8]);
    for release in ["0.206.0", "0.207.0", "0.208.0"] {
        let old = older(&new, release);
        assert!(old.validate().is_err(), "{release}");
        let mut w = older(&yard([8; 4]), release).build_nearby(data()).unwrap();
        assert!(w.import_survivor(&old).is_err(), "{release}");
        assert!(w.survivor().is_none());
        let last = older(&yard([20; 4]), release);
        last.validate().unwrap();
        start(&last);
    }
}

/// Only an import can bring more than 20. The survivor of a new game and the
/// choices of character creation keep the range of BN in the current wave.
#[test]
fn a_new_character_still_stops_at_twenty() {
    let save = Files::new().load().unwrap();
    let mut w = save.build_nearby(data()).unwrap();
    for (value, allowed) in [(0, false), (1, true), (20, true), (21, false)] {
        for strong in [false, true] {
            let mut s = Survivor::new(data());
            *(if strong {
                &mut s.strength
            } else {
                &mut s.dexterity
            }) = value;
            assert_eq!(s.validate(data()).is_ok(), allowed, "{value}");
            assert_eq!(w.set_survivor(s).is_ok(), allowed, "{value}");
        }
    }
}

/// Take the same class before and after the common limit and change the
/// recorded intelligence to 21. Only the new campaign can contain that.
#[test]
fn an_earlier_campaign_refuses_a_recorded_ability_above_twenty() {
    let new = training::teacher_with("TALK_REFUGEE_Uyen_1", 1800, 0, |_| {});
    for (save, allowed) in [(older(&new, "0.208.0"), false), (stored(&new), true)] {
        let mut w = training::start_class(&save);
        w.interact_npc(1, training::study()).unwrap();
        w.interact_npc(1, NpcAction::ResumeLesson).unwrap();
        let mut w = training::reload(&w, &save);
        w.advance_time(100).unwrap();
        let saved = String::from_utf8(bytes(&w)).unwrap();
        let study = r#","intelligence":8,"level""#;
        assert!(saved.contains(study));
        let forged = saved.replace(study, r#","intelligence":21,"level""#);
        let result = training::start_class(&save)
            .restore_snapshot(&serde_json::from_str(&forged).unwrap(), |_| unreachable!());
        let range = result
            .err()
            .is_some_and(|e| format!("{e:#}").contains("ability outside"));
        assert_eq!(range, !allowed);
    }
}

/// An operation stores a skill that counts intelligence four times. Install
/// and remove an implant at the highest intelligence of an earlier campaign
/// and of a new one, and reload after both. A record beyond the limit of its
/// campaign is refused, and one at the limit is not.
#[test]
fn an_operation_keeps_the_intelligence_of_its_campaign() {
    let brilliant = |intelligence| {
        let files = Files::new();
        set(&files, [8, 8, intelligence, 8]);
        edit_native(&files, "test.sav", |s| {
            s["active_monsters"] = json!([]);
            s["player"]["skills"] =
                json!({"firstaid":{"level":10},"computer":{"level":10},"electronics":{"level":10}});
        });
        files.load().unwrap()
    };
    for (save, skill, limit) in [
        (older(&brilliant(20), "0.208.0"), 160, 256),
        (stored(&brilliant(63)), 332, 576),
        (stored(&brilliant(100)), 480, 576),
    ] {
        let clinic = || {
            let mut w = start(&save);
            let at = w.player().neighbor(East).unwrap();
            for id in ["autodoc", "autodoc_couch", "anesthetic_kit"] {
                w.place_single_by_id(at, id).unwrap();
            }
            let kind = data().item_kind("bio_flashlight").unwrap();
            let module = w.give_starting_item(kind).unwrap();
            (w, module)
        };
        let (mut w, module) = clinic();
        assert!(w.install_bionic(module).unwrap());
        let mut w = resume(clinic().0, &w);
        assert!(w.has_bionic("bio_flashlight"));
        let saved: Value = serde_json::from_slice(&bytes(&w)).unwrap();
        assert_eq!(saved["bionics"]["surgery"]["history"][0]["skill"], skill);
        for (value, allowed) in [(limit, true), (limit + 1, false)] {
            let mut forged = saved.clone();
            let record = &mut forged["bionics"]["surgery"]["history"][0];
            record["skill"] = json!(value);
            record["chance"] = json!(99);
            let result = clinic()
                .0
                .restore_snapshot(&serde_json::from_value(forged).unwrap(), |_| unreachable!());
            assert_eq!(result.is_ok(), allowed, "{value}: {result:?}");
        }
        w.uninstall_bionic("bio_flashlight").unwrap().unwrap();
        resume(clinic().0, &w);
    }
}
