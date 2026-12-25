//! Import both spellbooks and a real mission. The menu must keep identical
//! subject indices when switching between reward and private instruction.
use super::style_training::{imported_with_catalog, panel};
use super::*;
use crate::mission::{CampaignRules, PowerOptions};
use serde_json::json;

pub(super) fn powers() -> PowerOptions {
    PowerOptions {
        magical_nights: true,
        spell_progression: true,
        arcana: true,
        spell_effects: true,
        ..Default::default()
    }
}

pub(super) fn magic_data() -> &'static (Catalog, MapLibrary) {
    static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let (mut data, maps) = Catalog::load_with_start_maps(&root.join("json")).unwrap();
        powers().load(&mut data, &root.join("json"), None).unwrap();
        powers()
            .load_teachers(&mut data, &root.join("json"), None)
            .unwrap();
        (data, maps)
    })
}

fn tutor(rules: CampaignRules, credit: i32) -> Session<'static> {
    with_activity(rules, credit, |_| {})
}

pub(super) fn with_activity(
    rules: CampaignRules,
    credit: i32,
    activity: impl FnOnce(&mut serde_json::Value),
) -> Session<'static> {
    imported_with_catalog(rules, magic_data(), powers(), |player, npc| {
        npc["chatbin"]["first_topic"] = json!("TALK_REFUGEE_Uyen_1");
        npc["op_of_u"] = json!({"owed":credit});
        npc["magic"] = json!({"mana":700,"spellbook":[
            {"id":"phase_door","xp":0},{"id":"magic_missile","xp":13723}
        ]});
        player["magic"] = json!({"mana":700,"spellbook":[{"id":"magic_missile","xp":6632}]});
        activity(player);
    })
}

pub(super) fn reload(run: &Session<'_>) -> Session<'static> {
    let (data, maps) = magic_data();
    let bytes = checkpoint::encode(data, run).unwrap();
    let copy = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(crate::report(&copy.mission), crate::report(&run.mission));
    assert_eq!(copy.mode, run.mode);
    if run.mode == crate::controls::Mode::Community {
        assert_eq!(copy.community_info(), run.community_info());
    } else if run.mode == crate::controls::Mode::Powers {
        assert_eq!(
            copy.powers.info(&copy.mission.world),
            run.powers.info(&run.mission.world)
        );
    }
    copy
}

/// Reverse the source order and cross both subject boundaries. Restore a
/// new spell preview, then enroll for credit and continue with Z for free.
#[test]
fn spell_lessons_ui_lists_spells_before_styles_and_skills() {
    let mut run = tutor(CampaignRules::SpellTraining, 500);
    run.replay("\"y").unwrap();
    let info = run.community_info();
    assert_eq!(info["selected_spell"], "magic_missile");
    assert_eq!(info["teachable_spells"][0]["student"], 2);
    assert_eq!(info["teachable_spells"][0]["teacher"], 5);
    assert_eq!(info["teachable_spells"][1]["id"], "phase_door");
    assert!(info["teachable_spells"][1]["student"].is_null());
    panel(
        &run,
        &[
            ("주문 2 / 5", "Spell 2 / 5"),
            ("Magic Missile", "Magic Missile"),
            ("J/K 1/6", "J/K 1/6"),
        ],
    );
    run.replay("jj").unwrap();
    assert_eq!(run.community_info()["selected_style"], "style_wingchun");
    run.replay("jjj").unwrap();
    assert_eq!(run.community_info()["selected_skill"], "speech");
    run.replay("jjw").unwrap();
    let mut run = reload(&run);
    let info = run.community_info();
    assert_eq!(info["selected_spell"], "phase_door");
    assert_eq!(info["learn_class"], "MAGUS");
    assert_eq!(info["private_training"]["tuition"], 400);
    assert_eq!(run.mission.world.elapsed_moves(), 0);
    panel(
        &run,
        &[
            ("클래스 획득 MAGUS", "Gain class MAGUS"),
            ("수업료 400¢", "Tuition 400¢"),
            ("수강 신청", "Enroll"),
        ],
    );
    run.key('.').unwrap();
    let mut run = reload(&run);
    let w = &run.mission.world;
    assert_eq!(w.npc(1).unwrap().credit, 100);
    let lesson = w.pending_lesson(1).unwrap();
    assert!(lesson.is_spell());
    assert_eq!(lesson.subject_id(), "phase_door");
    assert!(lesson.mission.is_none());
    assert!(lesson.worked > 0);
    let before = lesson.worked;
    run.replay("\"z").unwrap();
    let mut run = reload(&run);
    assert_eq!(run.community_info()["selected_spell"], "phase_door");
    panel(
        &run,
        &[("수업 계속", "Resume lesson"), ("최대 300초", "up to 300s")],
    );
    run.key('.').unwrap();
    let run = reload(&run);
    assert_eq!(run.mission.world.npc(1).unwrap().credit, 100);
    assert!(run.mission.world.pending_lesson(1).unwrap().worked > before);
}

/// Refuse an unaffordable lesson without spending a turn, then report the
/// mission for that spell. An older campaign must retain its style cursor.
#[test]
fn spell_lessons_ui_keeps_the_reward_choice_and_legacy_rows() {
    let mut old = tutor(CampaignRules::DavePermissionOffer, 499);
    old.replay("\"y").unwrap();
    let info = old.community_info();
    assert_eq!(info["selected_style"], "style_wingchun");
    assert!(info.get("teachable_spells").is_none());

    let mut run = tutor(CampaignRules::SpellTraining, 499);
    run.replay("\"w").unwrap();
    let mut run = reload(&run);
    let info = run.community_info();
    assert_eq!(info["private_training"]["tuition"], 500);
    assert_eq!(info["private_training"]["can_afford"], false);
    panel(
        &run,
        &[
            ("수업료 500¢", "Tuition 500¢"),
            ("신용이 부족합니다", "Not enough credit"),
        ],
    );
    assert!(run.key('.').is_err());
    assert_eq!(run.mission.world.elapsed_moves(), 0);
    run.replay("yz").unwrap();
    let mut run = reload(&run);
    assert_eq!(run.community_info()["selected_spell"], "magic_missile");
    panel(
        &run,
        &[
            ("보고하고 배우기", "Report and train"),
            ("최대 300초", "up to 300s"),
        ],
    );
    run.key('.').unwrap();
    let run = reload(&run);
    let w = &run.mission.world;
    assert_eq!(w.npc(1).unwrap().credit, 499);
    assert_eq!(
        w.pending_lesson(1).unwrap().mission.as_deref(),
        Some("MISSION_GET_ANTIBIOTICS")
    );
    assert_eq!(w.pending_lesson(1).unwrap().subject_id(), "magic_missile");
    let mut replay = tutor(CampaignRules::SpellTraining, 499);
    replay.replay(run.commands()).unwrap();
    assert_eq!(crate::report(&run.mission), crate::report(&replay.mission));
}

/// Import the last 21 moves of a paused new spell and an active practice
/// session. Reopening the menu may neither change subjects nor award XP twice.
#[test]
fn spell_lessons_ui_finishes_imported_spells_and_reports_the_result() {
    for (spell, total, expert, paused) in [
        ("phase_door", 1_080_000, 1, true),
        ("magic_missile", 360_000, 3, false),
    ] {
        let mut run = with_activity(CampaignRules::SpellTraining, 500, |player| {
            let activity = json!({
                "type":"ACT_TRAIN", "index":2, "name":spell, "actor":null,
                "moves_total":total, "moves_left":21, "values":[expert]
            });
            if paused {
                player["backlog"] = json!([activity]);
            } else {
                player["activity"] = activity;
            }
        });
        run.replay(if paused { "\"w" } else { "\"z" }).unwrap();
        let mut run = reload(&run);
        let info = run.community_info();
        assert_eq!(info["selected_spell"], spell);
        assert_eq!(info["remaining_moves"], 100);
        if paused {
            assert_eq!(info["private_training"]["tuition"], 400);
            assert_eq!(info["teachable_spells"].as_array().unwrap().len(), 1);
            assert_eq!(info["learn_class"], "MAGUS");
            panel(
                &run,
                &[
                    ("클래스 획득 MAGUS", "Gain class MAGUS"),
                    ("중단한 수업", "Paused lesson"),
                    ("Z 무료 계속", "Z resume free"),
                ],
            );
        } else {
            panel(&run, &[("BN 수업 계속", "Resume BN lesson")]);
        }
        run.key('.').unwrap();
        let run = reload(&run);
        let w = &run.mission.world;
        assert!(w.pending_lesson(1).is_none());
        assert_eq!(w.npc(1).unwrap().credit, if paused { 100 } else { 500 });
        let result = &w.mission_lessons().unwrap()[&1];
        if paused {
            assert!(result.learned_new_spell());
            assert!(w.has_mutation("MAGUS"));
            assert_eq!(w.spell_progress(spell).unwrap().xp, 0);
            panel(
                &run,
                &[("주문 습득 Phase Door", "Learned spell Phase Door")],
            );
        } else {
            assert!(!result.learned_new_spell());
            assert!(result.xp > 0);
            assert_eq!(w.spell_progress(spell).unwrap().xp, 6632 + result.xp);
            let detail = format!("Magic Missile +{} XP", result.xp);
            panel(&run, &[(&detail, &detail)]);
        }
    }
}

/// Book study changed both students' levels after enrollment. W must quote
/// today's price and Z must stay free, while both keep the original work and
/// XP multiplier even if the student has caught up with the teacher.
#[test]
fn spell_lessons_ui_keeps_the_original_work_after_independent_study() {
    for (xp, level, total, expert) in [(6632, 2, 720_000, 1), (13723, 5, 360_000, 5)] {
        let mut run = with_activity(CampaignRules::SpellTraining, 500, |player| {
            player["magic"]["spellbook"][0]["xp"] = json!(xp);
            player["backlog"] = json!([{
                "type":"ACT_TRAIN", "index":2, "name":"magic_missile", "actor":null,
                "moves_total":total, "moves_left":21, "values":[expert]
            }]);
        });
        run.replay("\"w").unwrap();
        let mut paid = reload(&run);
        let info = paid.community_info();
        assert_eq!(info["selected_spell"], "magic_missile");
        assert!(info.get("learn_class").is_none());
        assert_eq!(info["private_training"]["tuition"], 500);
        assert_eq!(info["private_training"]["credit"], 500);
        assert_eq!(info["teachable_spells"][0]["student"], level);
        assert_eq!(info["teachable_spells"][0]["required"], total);
        assert_eq!(info["spell_expert"], expert);
        assert_eq!(info["remaining_work"], 21);
        assert_eq!(info["remaining_moves"], 100);
        let progress = format!("{}/{}", total - 21, total);
        let factor = format!("×{expert}");
        panel(
            &paid,
            &[
                ("수업료 500¢", "Tuition 500¢"),
                ("거래 신용 500¢", "Credit 500¢"),
                ("남은 작업 21", "Work left 21"),
                (&progress, &progress),
                (&factor, &factor),
                (". 재신청", ". Re-enroll"),
                ("Z 무료 계속", "Z resume free"),
                ("Q 종료", "Q quit"),
            ],
        );
        run.key('z').unwrap();
        let mut free = reload(&run);
        let info = free.community_info();
        assert_eq!(info["selected_spell"], "magic_missile");
        assert_eq!(info["spell_expert"], expert);
        assert_eq!(info["remaining_work"], 21);
        assert_eq!(info["resume_training"], json!({"tuition":0,"credit":500}));
        panel(
            &free,
            &[
                ("수업료 무료", "Tuition free"),
                ("거래 신용 500¢", "Credit 500¢"),
                ("남은 작업 21", "Work left 21"),
                (&progress, &progress),
                (&factor, &factor),
                (". 최대 300초", ". Study spell up to 300s"),
                ("Q 종료", "Q quit"),
            ],
        );
        for (session, credit) in [(&mut paid, 0), (&mut free, 500)] {
            session.key('.').unwrap();
            let finished = reload(session);
            let w = &finished.mission.world;
            let lesson = &w.mission_lessons().unwrap()[&1];
            assert_eq!(w.npc(1).unwrap().credit, credit);
            assert_eq!(lesson.spell_expert(), Some(expert));
            assert_eq!(lesson.worked, total);
            assert!(!lesson.learned_new_spell());
            assert!((u32::from(expert)..=u32::from(expert) + 1).contains(&lesson.xp));
            assert_eq!(
                w.spell_progress("magic_missile").unwrap().xp,
                xp + lesson.xp
            );
        }
    }
}

/// The magic data with a MAGUS class that locks out another. No shipped
/// class does that, so a small pack stands in for the teachers' classes.
fn locking_data() -> &'static (Catalog, MapLibrary) {
    static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let (mut data, maps) = Catalog::load_with_start_maps(&root.join("json")).unwrap();
        powers().load(&mut data, &root.join("json"), None).unwrap();
        let pack = std::env::temp_dir().join(format!("crt-class-lock-{}", std::process::id()));
        std::fs::create_dir_all(pack.join("traits")).unwrap();
        std::fs::write(
            pack.join("traits/classes.json"),
            json!([{"type":"mutation","id":"MAGUS","name":"Magus","cancels":["ANIMIST"]},
                   {"type":"mutation","id":"ANIMIST","name":"Animist"}])
            .to_string(),
        )
        .unwrap();
        data.enable_spell_teachers(&pack).unwrap();
        std::fs::remove_dir_all(pack).unwrap();
        (data, maps)
    })
}

fn locking_tutor(activity: bool) -> Session<'static> {
    imported_with_catalog(
        CampaignRules::default(),
        locking_data(),
        powers(),
        |player, npc| {
            npc["chatbin"]["first_topic"] = json!("TALK_REFUGEE_Uyen_1");
            npc["op_of_u"] = json!({"owed":500});
            npc["magic"] = json!({"mana":700,"spellbook":[{"id":"phase_door","xp":0}]});
            player["magic"] = json!({"mana":700,"spellbook":[]});
            if activity {
                player["activity"] = json!({
                    "type":"ACT_TRAIN", "index":2, "name":"phase_door", "actor":null,
                    "moves_total":1_080_000, "moves_left":21, "values":[1]
                });
            }
        },
    )
}

fn locking_reload(run: &Session<'_>) -> Session<'static> {
    let (data, maps) = locking_data();
    let bytes = checkpoint::encode(data, run).unwrap();
    let copy = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(copy.community_info(), run.community_info());
    copy
}

/// A lesson that makes a class asks first. N costs nothing, the open
/// question survives a save, and the keys with Y replay to the same game.
/// Cover a paid lesson (W) and an imported one in progress (Z).
#[test]
fn spell_lessons_ui_asks_before_a_class_locks_out_another() {
    for (activity, open) in [(false, "\"w"), (true, "\"z")] {
        let mut run = locking_tutor(activity);
        run.replay(open).unwrap();
        let before = crate::report(&run.mission);
        run.key('.').unwrap();
        assert_eq!(crate::report(&run.mission), before);
        let info = run.community_info();
        assert_eq!(
            info["confirm_class"],
            json!({"class":"Magus","locks_out":["Animist"]})
        );
        let mut run = locking_reload(&run);
        panel(
            &run,
            &[
                (
                    "이 주문을 배우면 다음 클래스가 됩니다:",
                    "Learning this spell makes you this class:",
                ),
                ("Magus", "Magus"),
                ("Animist", "Animist"),
                (
                    "Y 배우기   N 취소 (비용 없음)",
                    "Y learn   N cancel (no cost)",
                ),
            ],
        );
        assert!(run.key('j').is_err());
        run.key('n').unwrap();
        assert_eq!(crate::report(&run.mission), before);
        assert!(run.community_info().get("confirm_class").is_none());
        run.key('.').unwrap();
        run.key('y').unwrap();
        let w = &run.mission.world;
        if activity {
            assert!(w.has_mutation("MAGUS"));
        } else {
            assert_eq!(w.npc(1).unwrap().credit, 100);
            assert!(w.pending_lesson(1).is_some());
        }
        let mut again = locking_tutor(activity);
        again.replay(run.commands()).unwrap();
        assert_eq!(crate::report(&again.mission), crate::report(&run.mission));
    }
}

fn locking_barter_tutor() -> Session<'static> {
    let mut run = imported_with_catalog(
        CampaignRules::default(),
        locking_data(),
        powers(),
        |player, npc| {
            npc["chatbin"]["first_topic"] = json!("TALK_REFUGEE_Uyen_1");
            npc["op_of_u"] = json!({"owed":0});
            npc["worn"] = json!([{"typeid":"backpack"}]);
            npc["magic"] = json!({"mana":700,"spellbook":[{"id":"phase_door","xp":0}]});
            player["magic"] = json!({"mana":700,"spellbook":[]});
        },
    );
    let world = &mut run.mission.world;
    let home = world.player();
    assert_eq!(
        world.apply(crt_core::Action::Step(Direction::South)),
        crt_core::Outcome::Moved
    );
    world.place_single_by_id(home, "knife_combat").unwrap();
    assert_eq!(
        world.apply(crt_core::Action::Step(Direction::North)),
        crt_core::Outcome::Moved
    );
    run
}

/// What: paying for a class-locking spell lesson with barter goods shows the
/// class lockout confirmation after any surplus warning, keeps the draft and
/// prompt across a save, renders in Korean and English at 56x21 and 80x24,
/// cancels for free on `n`, and replays identically on `y`. Why:
/// `npc-class-lesson` confirmation screen coverage for item-paid lessons.
/// How: start `locking_barter_tutor` with zero credit and a `knife_combat`.
#[test]
fn spell_lessons_barter_ui_asks_before_a_class_locks_out_another() {
    let mut run = locking_barter_tutor();
    run.replay("\"wsl").unwrap();
    let before = crate::report(&run.mission);
    run.key('.').unwrap();
    // If the knife exceeds tuition, the surplus warning comes before lockout.
    if run.community.draft().warned && run.community_info().get("confirm_class").is_none() {
        run.key('.').unwrap();
    }
    assert_eq!(crate::report(&run.mission), before);
    assert_eq!(
        run.community_info()["confirm_class"],
        json!({"class":"Magus","locks_out":["Animist"]})
    );
    let mut run = locking_reload(&run);
    panel(
        &run,
        &[
            (
                "이 주문을 배우면 다음 클래스가 됩니다:",
                "Learning this spell makes you this class:",
            ),
            ("Magus", "Magus"),
            ("Animist", "Animist"),
            (
                "Y 배우기   N 취소 (비용 없음)",
                "Y learn   N cancel (no cost)",
            ),
        ],
    );
    run.key('n').unwrap();
    assert_eq!(crate::report(&run.mission), before);
    assert!(run.community_info().get("confirm_class").is_none());
    run.key('.').unwrap();
    run.key('y').unwrap();
    assert!(run.mission.world.pending_lesson(1).is_some());
    let mut again = locking_barter_tutor();
    again.replay(run.commands()).unwrap();
    assert_eq!(crate::report(&again.mission), crate::report(&run.mission));
}
