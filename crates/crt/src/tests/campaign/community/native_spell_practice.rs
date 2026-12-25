//! A practised spell is already known. The BN spellbook includes XP earned
//! before the save, while the skill award is still due at the end of study.
use super::spell_training::{magic_data, powers, reload};
use super::style_training::{imported_at, panel};
use super::*;
use crate::mission::CampaignRules::NativeSpellPractice;
use serde_json::{json, Value};

const SPELL: &str = "magic_missile";
const SKILL: &str = "spellcraft";

fn student(turn: u32, xp: u32, activity: Value, train_skill: bool) -> Session<'static> {
    imported_at(
        NativeSpellPractice,
        magic_data(),
        powers(),
        (turn, "t_grass"),
        |player, _| {
            player["magic"] = json!({"mana":700,"spellbook":[{"id":SPELL,"xp":xp}]});
            if !train_skill {
                player["skills"] = json!({"spellcraft":{"level":0,"istraining":false}});
            }
            player["activity"] = activity;
            player["activity"]["type"] = json!("ACT_STUDY_SPELL");
            player["activity"]["name"] = json!(SPELL);
        },
    )
}

fn timed(turn: u32) -> Session<'static> {
    student(
        turn,
        4881,
        json!({
            "moves_total":180_000, "moves_left":100, "str_values":["","study"],
            "values":[282,1,0,1799,190]
        }),
        true,
    )
}

fn by_level(train_skill: bool) -> Session<'static> {
    student(
        43_200,
        4880,
        json!({
            "moves_total":10_100, "moves_left":1_000_000, "str_values":["gain_level","study"],
            "values":[99,0,0,600,99]
        }),
        train_skill,
    )
}

/// Resume a timed reading that has already crossed one level. Only the
/// final turn's gain belongs in the result, but both parts train the skill.
#[test]
fn native_spell_practice_ui_charges_only_the_final_turn() {
    let mut run = timed(43_200);
    panel(
        &run,
        &[(
            "시간이 흐르기 전 연습 계속",
            "Resume practice before time passes",
        )],
    );
    run.replay("0me").unwrap();
    let mut run = reload(&run);
    let world = &run.mission.world;
    let before = world.spell_progress(SPELL).unwrap();
    let info = run.powers.info(world);
    assert_eq!(world.elapsed_moves(), 0);
    assert_eq!(world.skill(SKILL), 0);
    assert_eq!(before.xp, 4881);
    assert_eq!(info["resume"], true);
    assert_eq!(info["progress"], json!(before));
    assert_eq!(info["skill"], SKILL);
    assert_eq!(
        info["practice"],
        json!({
            "until_level":false,"earned":282,"levels":1,"last_report":190
        })
    );
    assert_eq!(info["remaining_work"], 100);
    assert_eq!(info["required"], 180_000);
    assert_eq!(info["moves"], 100);
    panel(
        &run,
        &[
            ("연습 계속  Magic Missile", "Resume practice  Magic Missile"),
            ("이전 +282 XP", "Prior +282 XP"),
            ("기술 0", "Skill 0"),
            ("남은 작업 100/180000", "Work left 100/180000"),
            ("예상 1.00s", "Est. 1.00s"),
        ],
    );
    run.key('.').unwrap();
    let run = reload(&run);
    let world = &run.mission.world;
    let after = world.spell_progress(SPELL).unwrap();
    let gain = after.xp - before.xp;
    assert!(gain <= 1);
    assert_eq!(world.elapsed_moves(), 100);
    assert!(world.pending_spell_study().is_none());
    assert_eq!(world.skill(SKILL), 1);
    assert_eq!(world.training().unwrap().experience, 282 + u64::from(gain));
    let report = &crate::report(&run.mission)["powers"]["report"];
    assert_eq!(report["complete"], true);
    assert_eq!(report["experience"], gain);
    panel(&run, &[("주문 연습", "Practiced spell")]);
}

/// Ignore BN's placeholder work counter. Restore the selected row, cross
/// the next XP threshold and replay it to check the exact stopping point.
#[test]
fn native_spell_practice_ui_stops_at_the_next_level_without_a_time_estimate() {
    let mut run = by_level(true);
    run.replay("0me").unwrap();
    let mut run = reload(&run);
    let world = &run.mission.world;
    let info = run.powers.info(world);
    assert_eq!(info["practice"]["until_level"], true);
    for key in ["moves", "remaining_work", "required"] {
        assert!(info.get(key).is_none(), "{info}");
    }
    assert_eq!(world.skill(SKILL), 0);
    let before = world.spell_progress(SPELL).unwrap();
    assert_eq!(before.next, Some(4881));
    panel(
        &run,
        &[
            (
                "다음 주문 레벨까지 연습",
                "Practice until the next spell level",
            ),
            ("XP 4880/4881", "XP 4880/4881"),
            ("이전 +99 XP", "Prior +99 XP"),
        ],
    );
    run.key('.').unwrap();
    let run = reload(&run);
    let world = &run.mission.world;
    let after = world.spell_progress(SPELL).unwrap();
    assert_eq!(Some(after.xp), before.next);
    assert_eq!(after.xp - before.xp, 1);
    assert_eq!(world.skill(SKILL), 1);
    assert_eq!(world.training().unwrap().experience, 100);
    assert!(world.elapsed_moves() > 0);
    assert!(world.pending_spell_study().is_none());
    let report = &crate::report(&run.mission)["powers"]["report"];
    assert_eq!(report["complete"], true);
    assert_eq!(report["experience"], 1);
    panel(&run, &[("주문 연습  +1 XP", "Practiced spell  +1 XP")]);
    assert_eq!(run.commands(), "0me.");
    let mut replay = by_level(true);
    replay.replay(run.commands()).unwrap();
    assert_eq!(crate::report(&run.mission), crate::report(&replay.mission));
}

/// BN runs the finish handler in darkness. Confirming the warning must
/// spend one turn and pay the saved skill exercise without adding spell XP.
#[test]
fn native_spell_practice_ui_preserves_prior_xp_in_darkness() {
    let mut run = timed(123);
    run.replay("0me").unwrap();
    let mut run = reload(&run);
    let world = &run.mission.world;
    let before = world.spell_progress(SPELL).unwrap();
    assert_eq!(world.skill(SKILL), 0);
    assert_eq!(run.powers.info(world)["can_read"], false);
    panel(
        &run,
        &[
            ("한 턴 후 학습이 취소", "Study stops after one turn"),
            ("이전 +282 XP", "Prior +282 XP"),
            ("남은 작업 100/180000", "Work left 100/180000"),
        ],
    );
    run.key('.').unwrap();
    let run = reload(&run);
    let world = &run.mission.world;
    assert_eq!(world.elapsed_moves(), 100);
    assert!(world.pending_spell_study().is_none());
    assert_eq!(world.spell_progress(SPELL).unwrap().xp, before.xp);
    assert_eq!(world.skill(SKILL), 1);
    assert_eq!(world.training().unwrap().experience, 282);
    let report = &crate::report(&run.mission)["powers"]["report"];
    assert_eq!(report["complete"], false);
    assert_eq!(report["experience"], 0);
    panel(&run, &[("작업 중단  +0 XP", "Interrupted  +0 XP")]);
}

/// Waiting instead of resuming cancels the task before it can award
/// the deferred skill practice. The spellbook keeps the saved XP.
#[test]
fn native_spell_practice_ui_waiting_cancels_without_training() {
    let mut run = timed(43_200);
    run.replay("0me0.0m").unwrap();
    let mut run = reload(&run);
    let world = &run.mission.world;
    assert_eq!(world.elapsed_moves(), 100);
    assert_eq!(world.spell_progress(SPELL).unwrap().xp, 4881);
    assert_eq!(world.skill(SKILL), 0);
    assert_eq!(world.training().unwrap().experience, 0);
    assert!(world.pending_spell_study().is_none());
    assert_eq!(run.powers.info(world)["matches"], 0);
    assert!(run.key('e').is_err());
}

/// A timed reading can pass the cap before BN saves it. Restore the
/// actual XP in the menu and use that value as the baseline on completion.
#[test]
fn native_spell_practice_ui_keeps_the_full_xp_beyond_the_last_level() {
    let mut run = student(
        43_200,
        173_592,
        json!({
            "moves_total":180_000, "moves_left":100, "str_values":["","study"],
            "values":[282,1,0,1799,190]
        }),
        true,
    );
    run.replay("0me").unwrap();
    let mut run = reload(&run);
    let info = run.powers.info(&run.mission.world);
    assert_eq!(info["practice"]["uncapped_xp"], 173_592);
    assert_eq!(info["progress"]["xp"], 173_592);
    assert!(info["progress"]["next"].is_null());
    panel(&run, &[("XP 173592/MAX", "XP 173592/MAX")]);
    run.key('.').unwrap();
    let run = reload(&run);
    let after = run.mission.world.spell_progress(SPELL).unwrap();
    assert!(after.next.is_none());
    assert!((173_592..=173_593).contains(&after.xp));
    let report = &crate::report(&run.mission)["powers"]["report"];
    assert_eq!(report["complete"], true);
    assert_eq!(report["experience"], after.xp - 173_592);
}

/// A disabled skill still permits spell XP. Read the saved switch in
/// both languages and verify it survives the promotion and another load.
#[test]
fn native_spell_practice_ui_skips_disabled_skill_exercise() {
    let mut run = by_level(false);
    run.replay("0me").unwrap();
    let mut run = reload(&run);
    panel(
        &run,
        &[
            ("기술 연습 꺼짐", "Skill practice off"),
            ("이전 +99 XP", "Prior +99 XP"),
        ],
    );
    run.key('.').unwrap();
    let run = reload(&run);
    let world = &run.mission.world;
    assert_eq!(world.spell_progress(SPELL).unwrap().xp, 4881);
    assert_eq!(world.skill(SKILL), 0);
    let training = world.training().unwrap();
    assert!(!training.is_training(SKILL));
    assert_eq!(training.experience, 0);
    assert!(!training.practice.contains_key(SKILL));
}
