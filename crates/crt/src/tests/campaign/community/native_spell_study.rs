//! Resume the active BN lesson from the book menu. The saved activity
//! identifies a spell even when the original manual is no longer carried.
use super::spell_training::{magic_data, powers, reload};
use super::style_training::{imported_at, panel};
use super::*;
use crate::mission::CampaignRules::NativeSpellStudy;
use serde_json::{json, Value};

fn student(turn: u32, prepare: impl FnOnce(&mut Value)) -> Session<'static> {
    imported_at(
        NativeSpellStudy,
        magic_data(),
        powers(),
        (turn, "t_grass"),
        |player, _| {
            player["magic"] = json!({"mana":700,"spellbook":[{"id":"burning_hands","xp":0}]});
            player["activity"] = json!({
                "type":"ACT_STUDY_SPELL", "name":"magic_missile", "actor":null,
                "moves_total":360_000, "moves_left":100,
                "str_values":["","learn"], "values":[0,0,0,3599]
            });
            prepare(player);
        },
    )
}

fn carry_book(player: &mut Value) {
    player["worn"] = json!([{"typeid":"backpack"}]);
    player["inv"] = json!([{"typeid":"wizard_beginner"}]);
}

fn carry_lamp(player: &mut Value) {
    carry_book(player);
    player["my_bionics"] = json!([{"id":"bio_flashlight"},{"id":"bio_power_storage"}]);
    player["power_level"] = json!("12 kJ");
    player["max_power_level"] = json!("100 kJ");
}

fn menu(run: &Session) -> Value {
    run.powers.info(&run.mission.world)
}

/// Free targeting and a conversation must preserve the original study.
/// Reload the confirmation and finish only the last turn without a book.
#[test]
fn native_spell_study_ui_resumes_after_inspection_and_reload() {
    let mut run = student(43_200, |_| {});
    panel(
        &run,
        &[(
            "0 M E  시간이 흐르기 전 이어 읽기",
            "0 M E  Resume before time passes",
        )],
    );
    run.replay("0sl").unwrap();
    assert!(!Language::En
        .actions(&run)
        .1
        .iter()
        .any(|(key, _)| *key == 'e'));
    assert_eq!(menu(&run)["spell"], "burning_hands");
    assert!(menu(&run)["aim"].is_object());
    let mut run = reload(&run);
    run.replay("0\"\"0me").unwrap();
    let mut run = reload(&run);
    assert_eq!(run.mission.world.elapsed_moves(), 0);
    let info = menu(&run);
    assert_eq!(info["spell"], "magic_missile");
    assert_eq!(info["resume"], true);
    assert_eq!(info["resume_row"], 1);
    assert_eq!(info["remaining_work"], 100);
    assert_eq!(info["required"], 360_000);
    assert_eq!(info["moves"], 100);
    assert_eq!(info["can_read"], true);
    assert!(info.get("book").is_none());
    panel(
        &run,
        &[
            ("이어 읽기  magic_missile", "Resume  magic_missile"),
            ("남은 작업 100/360000", "Work left 100/360000"),
            ("예상 1.00s", "Est. 1.00s"),
            ("시간이 흐르면 취소", "takes time cancels"),
            (". 계속", ". continue"),
            ("Q 종료", "Q quit"),
        ],
    );
    run.key('.').unwrap();
    let run = reload(&run);
    let world = &run.mission.world;
    assert_eq!(world.elapsed_moves(), 100);
    assert!(world.pending_spell_study().is_none());
    assert_eq!(world.spell_progress("magic_missile").unwrap().xp, 0);
    assert!(world.is_class_bonus_spell("create_rune_magus"));
    assert!(world.is_class_bonus_spell("crystallize_mana"));
    assert_eq!(run.commands(), "0me.");
    let mut replay = student(43_200, |_| {});
    replay.replay(run.commands()).unwrap();
    assert_eq!(crate::report(&run.mission), crate::report(&replay.mission));
}

/// The imported row follows every manual. Verify both keyboard paths,
/// then wait one turn and check that the original manual is still first.
#[test]
fn native_spell_study_ui_keeps_manual_numbers_and_expires_after_a_wait() {
    let mut run = student(43_200, carry_book);
    run.replay("0m").unwrap();
    let first = menu(&run);
    assert_eq!(first["spell"], "magic_missile");
    assert!(first["book"].is_number());
    assert!(first["moves"].as_u64().unwrap() > 100);
    assert!(first.get("resume").is_none());
    let row = first["resume_row"].as_u64().unwrap();
    assert!(row > 1);
    assert_eq!(first["matches"], row);
    panel(&run, &[("E 이어 읽기 선택", "E select active study")]);
    for (language, label) in [
        (Language::Ko, "이어 읽기 선택"),
        (Language::En, "Select active study"),
    ] {
        assert!(language.actions(&run).1.contains(&('e', label)));
    }
    run.replay(&row.to_string()).unwrap();
    let mut run = reload(&run);
    assert_eq!(menu(&run)["resume"], true);
    run.key('j').unwrap();
    assert_eq!(menu(&run), first);
    run.key('e').unwrap();
    assert_eq!(menu(&run)["index"], row - 1);
    run.replay("0.0m").unwrap();
    let mut run = reload(&run);
    let now = menu(&run);
    assert_eq!(now["matches"], row - 1);
    assert_eq!(now["book"], first["book"]);
    assert_eq!(now["moves"], first["moves"]);
    assert!(now.get("resume_row").is_none());
    assert!(!Language::En
        .actions(&run)
        .1
        .iter()
        .any(|(key, _)| *key == 'e'));
    assert!(run.key('e').is_err());
    assert_eq!(menu(&run), now);
    assert!(run.mission.world.spell_progress("magic_missile").is_none());
    assert_eq!(run.mission.world.elapsed_moves(), 100);
}

/// Darkness permits inspection. Confirming the BN task spends one
/// turn, clears the unfinished activity and grants neither spell nor class.
#[test]
fn native_spell_study_ui_warns_before_losing_the_lesson_in_the_dark() {
    let mut run = student(123, |_| {});
    run.replay("0me").unwrap();
    let mut run = reload(&run);
    assert_eq!(menu(&run)["can_read"], false);
    panel(
        &run,
        &[
            ("한 턴 후 학습이 취소", "Study stops after one turn"),
            (". 계속", ". continue"),
        ],
    );
    assert_eq!(run.mission.world.elapsed_moves(), 0);
    run.key('.').unwrap();
    let mut run = reload(&run);
    assert_eq!(run.mission.world.elapsed_moves(), 100);
    assert!(run.mission.world.pending_spell_study().is_none());
    assert!(run.mission.world.spell_progress("magic_missile").is_none());
    assert!(!run.mission.world.has_mutation("MAGUS"));
    assert_eq!(
        crate::report(&run.mission)["powers"]["report"]["complete"],
        false
    );
    run.replay("0m").unwrap();
    assert_eq!(menu(&run)["matches"], 0);
    assert!(run.key('e').is_err());
}

/// The cranial flashlight consumes 8 J without spending a turn. Reload
/// before and after the switch, then learn by its light in the dark.
#[test]
fn native_spell_study_ui_resumes_under_a_newly_activated_implant() {
    let mut run = student(123, carry_lamp);
    run.replay("0me").unwrap();
    let mut run = reload(&run);
    let before = menu(&run);
    assert_eq!(before["can_read"], false);
    assert_eq!(run.mission.world.bionic_power_j(), 12_000);
    run.replay("00b.0me").unwrap();
    let mut run = reload(&run);
    let now = menu(&run);
    assert_eq!(now["can_read"], true);
    assert_eq!(now["resume"], true);
    assert_eq!(now["remaining_work"], before["remaining_work"]);
    assert_eq!(run.mission.world.elapsed_moves(), 0);
    assert!(run.mission.world.bionic_active("bio_flashlight"));
    assert_eq!(run.mission.world.bionic_power_j(), 11_992);
    run.key('.').unwrap();
    let run = reload(&run);
    assert_eq!(run.mission.world.elapsed_moves(), 100);
    assert!(run.mission.world.pending_spell_study().is_none());
    assert_eq!(
        run.mission
            .world
            .spell_progress("magic_missile")
            .unwrap()
            .xp,
        0
    );
    assert!(run.mission.world.is_class_bonus_spell("create_rune_magus"));
    let mut replay = student(123, carry_lamp);
    replay.replay("0b.0me.").unwrap();
    assert_eq!(crate::report(&run.mission), crate::report(&replay.mission));
}
