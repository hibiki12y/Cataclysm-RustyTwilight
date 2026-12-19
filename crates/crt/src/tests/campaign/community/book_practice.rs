//! A carried manual starts a new session. The neighboring native activity
//! and a spell that has not yet been learned must keep their own timing.
use super::spell_training::{magic_data, powers, reload};
use super::style_training::{imported_at, panel};
use super::*;
use crate::mission::CampaignRules::{self, BookPractice, NativeSpellPractice};
use crt_core::SpellPracticeDuration;
use serde_json::{json, Value};

const SPELL: &str = "magic_missile";

fn student(rules: CampaignRules, edit: impl FnOnce(&mut Value)) -> Session<'static> {
    imported_at(
        rules,
        magic_data(),
        powers(),
        (43_200, "t_grass"),
        |player, _| {
            player["magic"] = json!({"mana":700,"spellbook":[{"id":SPELL,"xp":4880}]});
            player["worn"] = json!([{"typeid":"backpack"}]);
            player["inv"] = json!([{"typeid":"wizard_beginner"}]);
            edit(player);
        },
    )
}

fn selected(run: &Session) -> Value {
    run.powers.info(&run.mission.world)
}

/// Cycle through every choice on an actual book, loading each pending
/// selection. The level goal has no predicted duration in the report.
#[test]
fn book_practice_ui_previews_all_six_choices_without_spending_time() {
    let mut run = student(BookPractice, |_| {});
    run.replay("0m1").unwrap();
    let initial = selected(&run);
    assert_eq!(initial["spell"], SPELL);
    assert!(initial["book"].is_number());
    for (id, ko, en, moves) in [
        ("half_hour", "30분", "30 min", Some(180_000)),
        ("one_hour", "1시간", "1 hour", Some(360_000)),
        ("two_hours", "2시간", "2 hours", Some(720_000)),
        ("four_hours", "4시간", "4 hours", Some(1_440_000)),
        ("eight_hours", "8시간", "8 hours", Some(2_880_000)),
        (
            "until_level",
            "다음 주문 레벨까지",
            "Until the next spell level",
            None,
        ),
    ] {
        run = reload(&run);
        let current = selected(&run);
        assert_eq!(current["duration"], id);
        assert_eq!(current["book"], initial["book"]);
        assert_eq!(current["progress"], initial["progress"]);
        if let Some(moves) = moves {
            assert_eq!(current["moves"], moves);
        } else {
            assert!(current.get("moves").is_none());
        }
        assert_eq!(run.mission.world.elapsed_moves(), 0);
        panel(
            &run,
            &[
                (ko, en),
                ("XP 4880/4881", "XP 4880/4881"),
                (", ; 연습 시간", ", ; duration"),
                (". 연습", ". practice"),
            ],
        );
        run.key(';').unwrap();
    }
    assert_eq!(selected(&run)["duration"], "half_hour");
    run.key(',').unwrap();
    assert_eq!(selected(&run)["duration"], "until_level");
    for (lang, previous, next) in [
        (Language::Ko, "이전 연습 시간", "다음 연습 시간"),
        (Language::En, "Prev duration", "Next duration"),
    ] {
        let actions = lang.actions(&run).1;
        assert!(actions.contains(&(',', previous)));
        assert!(actions.contains(&(';', next)));
    }
    run.key('0').unwrap();
    assert_eq!(run.mission.world.elapsed_moves(), 0);
}

/// The older flat ten-minute cost must remain unchanged. The new
/// half-hour estimate resets with the row and adjusts to speed each turn.
#[test]
fn book_practice_ui_preserves_the_old_ten_minute_action() {
    for (rules, expected) in [(NativeSpellPractice, 60_000), (BookPractice, 180_000)] {
        let mut run = student(rules, |_| {});
        run.replay("0m").unwrap();
        if rules == NativeSpellPractice {
            assert!(selected(&run).get("duration").is_none());
            assert!(run.key(';').is_err());
            assert!(run.key(',').is_err());
            panel(&run, &[("소요 시간 600.00s", "Duration 600.00s")]);
        } else {
            run.replay(";jk").unwrap();
            assert_eq!(selected(&run)["duration"], "half_hour");
        }
        assert_eq!(selected(&run)["moves"], expected);
        run.key('.').unwrap();
        let run = reload(&run);
        let world = &run.mission.world;
        let gain = world.spell_progress(SPELL).unwrap().xp - 4880;
        assert!(gain > 0);
        if rules == NativeSpellPractice {
            assert_eq!(world.elapsed_moves(), expected);
        } else {
            // The exposed student slows down during this winter reading.
            assert!(world.speed() < 100);
            assert!(world.elapsed_moves() > expected);
        }
        assert_eq!(run.commands(), "0m1.");
        let report = &crate::report(&run.mission)["powers"]["report"];
        assert_eq!(report["moves"], world.elapsed_moves());
        assert_eq!(report["complete"], true);
        assert_eq!(report["experience"], gain);
    }
}

/// The long path to the level goal must replay as a single previous
/// choice. Disabled skill exercise does not prevent the spell promotion.
#[test]
fn book_practice_ui_stops_at_promotion_and_records_the_shorter_route() {
    let disabled = |player: &mut Value| {
        player["skills"] = json!({"spellcraft":{"level":0,"istraining":false}});
    };
    let mut run = student(BookPractice, disabled);
    run.replay("0m1;;;;;").unwrap();
    let mut run = reload(&run);
    panel(
        &run,
        &[
            ("기술 연습 꺼짐", "Skill practice off"),
            ("다음 주문 레벨까지", "Until the next spell level"),
        ],
    );
    run.key('.').unwrap();
    let run = reload(&run);
    let world = &run.mission.world;
    assert_eq!(world.spell_progress(SPELL).unwrap().xp, 4881);
    assert_eq!(world.training().unwrap().experience, 0);
    assert!(world.elapsed_moves() > 0);
    assert_eq!(run.commands(), "0m1,.");
    panel(&run, &[("주문 연습  +1 XP", "Practiced spell  +1 XP")]);
    let mut replay = student(BookPractice, disabled);
    replay.replay(run.commands()).unwrap();
    assert_eq!(crate::report(&run.mission), crate::report(&replay.mission));
}

/// A duration belongs to the selected manual only. Changing to an unknown
/// spell or the native resume row must clear it, including after reload.
#[test]
fn book_practice_ui_keeps_learning_and_native_progress_separate() {
    let mut run = student(BookPractice, |player| {
        player["activity"] = json!({
            "type":"ACT_STUDY_SPELL", "name":SPELL, "moves_total":180_000,
            "moves_left":100, "str_values":["","study"], "values":[282,0,0,1799,190]
        });
    });
    run.replay("0m;").unwrap();
    assert_eq!(selected(&run)["duration"], "one_hour");
    panel(&run, &[("E 이어 읽기 선택", "E select active study")]);
    run.key('2').unwrap();
    let mut run = reload(&run);
    let info = selected(&run);
    assert_eq!(info["spell"], "phase_door");
    assert!(info["progress"].is_null());
    assert!(info.get("duration").is_none());
    assert!(run.key(',').is_err());
    assert_eq!(selected(&run), info);
    run.replay("k;;e").unwrap();
    let mut run = reload(&run);
    let info = selected(&run);
    assert_eq!(info["resume"], true);
    assert_eq!(info["moves"], 100);
    assert!(info.get("duration").is_none());
    assert!(run.key(';').is_err());
    run.key('.').unwrap();
    let run = reload(&run);
    assert_eq!(run.commands(), "0me.");
    assert_eq!(run.mission.world.elapsed_moves(), 100);
}

/// A saved duration cannot select a legacy campaign, a non-book page
/// or an unlearned spell, even when the row itself is otherwise valid.
#[test]
fn book_practice_ui_rejects_misplaced_saved_durations() {
    let (data, maps) = magic_data();
    for (rules, keys) in [
        (NativeSpellPractice, "0m"),
        (BookPractice, "0s"),
        (BookPractice, "0mj"),
        (BookPractice, "0m1"),
    ] {
        let mut run = student(rules, |_| {});
        run.replay(keys).unwrap();
        run.powers.duration = Some(SpellPracticeDuration::EightHours);
        let bytes = checkpoint::encode(data, &run).unwrap();
        assert!(
            checkpoint::decode_with_maps(&bytes, data, maps).is_err(),
            "{keys}"
        );
    }
}

/// Keep the documented fire spell route playable in both languages.
/// Saving at each prompt must preserve the practice choice and cone aim.
#[test]
fn book_practice_ui_keeps_the_pyro_example_after_a_longer_session() {
    let (data, maps) = magic_data();
    let mut run = Session::new(
        Start {
            seed: Some(42),
            campaign: true,
            campaign_rules: BookPractice,
            survivor: Some(Survivor::new(data)),
            shelter_item: Some("pyro"),
            powers: powers(),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    run.replay("w0m3.0m3").unwrap();
    let mut run = reload(&run);
    assert_eq!(selected(&run)["duration"], "half_hour");
    panel(&run, &[("연습 시간 30분", "Practice time 30 min")]);
    let before = run.mission.world.elapsed_moves();
    run.replay(".0sl").unwrap();
    let run = reload(&run);
    assert_eq!(run.mission.world.elapsed_moves() - before, 180_000);
    let info = selected(&run);
    assert_eq!(info["spell"], "burning_hands");
    assert_eq!(info["shape"], "cone");
    assert_eq!(info["aim"], info["preview"]["target"]);
    panel(
        &run,
        &[("부채꼴", "Cone"), ("좌우상하", "left/right/up/down")],
    );
}
