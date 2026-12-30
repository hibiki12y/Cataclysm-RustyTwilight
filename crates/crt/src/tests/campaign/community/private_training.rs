//! Enter private lessons through the same conversation as a trade or a job.
use super::style_training::{imported_teacher, panel};
use super::*;
use crate::{controls::CommunityInput, mission::CampaignRules};
use crt_core::{Action, Direction, Outcome};
use serde_json::json;

fn named(seed: u64, id: &str, rules: CampaignRules) -> Session<'static> {
    let (data, maps) = checkout();
    Session::new(
        Start {
            campaign: true,
            campaign_rules: rules,
            seed: Some(seed),
            survivor: Some(Survivor::new(data)),
            quest_giver: Some(id),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    )
}

fn ally(trust: i32, thirst: i32) -> Session<'static> {
    imported_teacher(None, CampaignRules::PaidTraining, |n| {
        n["faction_api_ver"] = json!(2);
        n["my_fac"] = json!("your_followers");
        n["attitude"] = json!(3);
        n["op_of_u"] = json!({"trust":trust});
        n["thirst"] = json!(thirst);
    })
}

/// Try an unaffordable skill, sell a real item and restore the selection.
/// Only confirmation should deduct tuition, even when resuming with Z.
#[test]
fn private_training_spends_uyens_trade_credit_once() {
    let mut run = named(42, "refugee_UyenTran", CampaignRules::PaidTraining);
    let before = crate::report(&run.mission);
    run.key('"').unwrap();
    panel(&run, &[("W 개인 수업", "W lesson")]);
    assert!(Language::En
        .actions(&run)
        .1
        .contains(&('w', "Private lesson")));
    run.key('W').unwrap();
    let info = run.community_info();
    assert_eq!(run.community.input, CommunityInput::PrivateLesson);
    assert_eq!(info["selected_skill"], "barter");
    assert_eq!(info["private_training"]["route"], "uyen");
    assert_eq!(info["private_training"]["tuition"], 1000);
    assert_eq!(info["private_training"]["credit"], 0);
    assert_eq!(info["private_training"]["can_afford"], false);
    panel(
        &run,
        &[
            ("수업료 1000¢", "Tuition 1000¢"),
            ("신용이 부족합니다", "Not enough credit"),
            ("S로 물품을 판매", "Press S to sell"),
        ],
    );
    assert!(run.key('.').is_err());
    assert_eq!(before, crate::report(&run.mission));
    assert!(run.commands().is_empty());
    run.replay("\"ws\"s1.\"w").unwrap();
    let mut run = resume(&run);
    let fee = &run.community_info()["private_training"];
    assert_eq!(fee["credit"], 1875);
    assert_eq!(fee["can_afford"], true);
    panel(
        &run,
        &[
            ("거래 신용 1875¢", "Credit 1875¢"),
            (". 수강 신청", ". Enroll"),
        ],
    );
    run.key('.').unwrap();
    let mut run = resume(&run);
    assert_eq!(run.mission.world.npc(1).unwrap().credit, 875);
    let lesson = run.mission.world.pending_lesson(1).unwrap();
    assert_eq!(lesson.subject_id(), "barter");
    assert!(lesson.mission.is_none());
    let worked = lesson.worked;
    run.key('"').unwrap();
    assert!(run.key('w').is_err());
    run.key('z').unwrap();
    let mut run = resume(&run);
    panel(&run, &[("수업 계속", "Resume lesson")]);
    run.key('.').unwrap();
    let mut run = resume(&run);
    assert_eq!(run.mission.world.npc(1).unwrap().credit, 875);
    assert!(run.mission.world.mission_lessons().unwrap()[&1].worked > worked);
    let account = &run.mission.world.training_accounts().unwrap()[&1];
    assert_eq!(
        (account.attempts, account.lessons, account.spent),
        (0, 1, 1000)
    );
    assert_eq!(
        crate::report(&run.mission)["npcs"][0]["quest"],
        before["npcs"][0]["quest"]
    );
    run.key('r').unwrap();
    assert_eq!(crate::report(&run.mission), before);
}

/// Restore an unrolled request, then confirm known success and failure seeds.
/// Only success opens the list. Inspecting a refusal must be a free action.
#[test]
fn private_training_foodperson_asks_once_before_opening_the_list() {
    for (seed, accepted) in [(98, true), (108, false)] {
        let mut run = named(seed, "true_foodperson", CampaignRules::PaidTraining);
        let before = crate::report(&run.mission);
        run.replay("\"wyw").unwrap();
        assert_eq!(run.community.input, CommunityInput::AskTraining);
        let info = run.community_info();
        assert!(info["private_training"]["chance"].is_u64());
        assert!(info["private_training"].get("tuition").is_none());
        assert_eq!(before, crate::report(&run.mission));
        panel(
            &run,
            &[
                ("설득 성공률", "Persuasion chance"),
                ("다시 요청할 수 없습니다", "cannot ask again"),
                (". 설득 시도", ". Persuade"),
            ],
        );
        let mut forged = run.community.clone();
        forged.input = CommunityInput::PrivateLesson;
        assert!(forged.restore(&run.mission, run.mode).is_err());
        let mut run = resume(&run);
        run.key('.').unwrap();
        let mut run = resume(&run);
        assert_eq!(
            run.mission.community_report().unwrap().input,
            CommunityInput::AskTraining
        );
        let account = &run.mission.world.training_accounts().unwrap()[&1];
        assert_eq!(
            (account.attempts, account.lessons, account.spent),
            (1, 0, 0)
        );
        let request = account.last_request.unwrap();
        assert_eq!(request.success, accepted);
        assert_eq!(info["private_training"]["chance"], request.chance);
        if accepted {
            assert_eq!(run.mode, Mode::Community);
            assert_eq!(run.community.input, CommunityInput::PrivateLesson);
            assert!(run.community_info()["private_training"]["chance"].is_null());
            panel(&run, &[("수업료", "Tuition")]);
            run.key('"').unwrap();
            run.replay("\"w").unwrap();
            assert_eq!(run.community.input, CommunityInput::PrivateLesson);
            run.key('"').unwrap();
        } else {
            assert_eq!(run.mode, Mode::Move);
            run.replay("\"w").unwrap();
            let mut blocked = resume(&run);
            assert_eq!(
                blocked.community_info()["private_training"]["blocked"],
                "refused"
            );
            panel(
                &blocked,
                &[
                    ("이미 수업을 거절했습니다", "has refused to teach you"),
                    (". 닫기", ". close"),
                ],
            );
            let report = crate::report(&blocked.mission);
            let commands = blocked.commands().to_owned();
            blocked.key('.').unwrap();
            assert_eq!(blocked.mode, Mode::Move);
            assert_eq!(crate::report(&blocked.mission), report);
            assert_eq!(blocked.commands(), commands);
            run = blocked;
        }
        run.key('.').unwrap();
        let mut replay = named(seed, "true_foodperson", CampaignRules::PaidTraining);
        replay.replay(run.commands()).unwrap();
        assert_eq!(replay.mode, Mode::Move);
        assert_eq!(crate::report(&replay.mission), crate::report(&run.mission));
    }
}

/// Switch from a teacher's list to an 800-cent style with a live BN job.
/// Neither enrollment nor continuation may claim the antibiotics reward.
#[test]
fn private_training_native_style_preserves_a_reportable_job() {
    let mut run = imported_teacher(None, CampaignRules::PaidTraining, |n| {
        n["chatbin"]["first_topic"] = json!("TALK_REFUGEE_Uyen_1");
        n["op_of_u"] = json!({"owed":800});
    });
    let before = crate::report(&run.mission);
    run.replay("\"yjw").unwrap();
    let mut run = resume(&run);
    let info = run.community_info();
    assert_eq!(info["selected_style"], "style_karate");
    assert_eq!(info["private_training"]["tuition"], 800);
    assert_eq!(info["private_training"]["credit"], 800);
    assert_eq!(info["private_training"]["can_afford"], true);
    panel(
        &run,
        &[("수업료 800¢", "Tuition 800¢"), ("최대 60초", "up to 60s")],
    );
    for (input, index, quest) in [
        (CommunityInput::AskTraining, 0, 0),
        (CommunityInput::PrivateLesson, 4, 0),
        (CommunityInput::PrivateLesson, 0, 1),
    ] {
        let mut forged = run.community.clone();
        forged.input = input;
        forged.index = index;
        forged.quest_index = quest;
        assert!(forged.restore(&run.mission, run.mode).is_err());
    }
    run.replay("yw.").unwrap();
    let mut run = resume(&run);
    let report = run.mission.community_report().unwrap();
    assert_eq!(report.input, CommunityInput::PrivateLesson);
    assert!(report.completed.is_none());
    assert_eq!(run.mission.world.npc(1).unwrap().credit, 0);
    assert_eq!(
        run.mission.world.pending_lesson(1).unwrap().subject_id(),
        "style_karate"
    );
    run.replay("\"z.").unwrap();
    let run = resume(&run);
    assert_eq!(run.mission.world.npc(1).unwrap().credit, 0);
    let account = &run.mission.world.training_accounts().unwrap()[&1];
    assert_eq!((account.lessons, account.spent), (1, 800));
    assert_eq!(
        crate::report(&run.mission)["npcs"][0]["quest"],
        before["npcs"][0]["quest"]
    );
    assert!(run
        .mission
        .world
        .instances()
        .any(|i| run.mission.world.item_id(i.kind) == "antibiotics"));
}

/// Use imported allies at the two persuasion limits and above the thirst
/// threshold. A refusal and a physical restriction have distinct feedback.
#[test]
fn private_training_allies_teach_for_free_or_show_the_reason() {
    let mut run = ally(20, 0);
    run.replay("\"w").unwrap();
    panel(
        &run,
        &[("동료에게 무료", "Allies teach for free"), ("100%", "100%")],
    );
    run.key('.').unwrap();
    let mut run = resume(&run);
    assert_eq!(run.community.input, CommunityInput::PrivateLesson);
    assert_eq!(run.community_info()["private_training"]["tuition"], 0);
    panel(&run, &[("수업료 무료", "Tuition free")]);
    run.key('.').unwrap();
    let run = resume(&run);
    assert_eq!(run.mission.world.npc(1).unwrap().credit, 0);
    let account = &run.mission.world.training_accounts().unwrap()[&1];
    assert_eq!(
        (account.attempts, account.lessons, account.spent),
        (1, 1, 0)
    );
    assert_eq!(
        run.mission.world.pending_lesson(1).unwrap().subject_id(),
        "style_wingchun"
    );

    let mut refused = ally(-20, 0);
    refused.replay("\"w.\"w").unwrap();
    let refused = resume(&refused);
    assert_eq!(
        refused.community_info()["private_training"]["blocked"],
        "cooldown"
    );
    panel(
        &refused,
        &[
            ("나중에 다시 요청", "Ask again later"),
            ("다시 요청하기까지", "Next request in"),
        ],
    );
    let mut thirsty = ally(20, 81);
    let before = crate::report(&thirsty.mission);
    thirsty.replay("\"w").unwrap();
    panel(&thirsty, &[("교사가 목이 마릅니다", "teacher is thirsty")]);
    let mut thirsty = resume(&thirsty);
    thirsty.key('.').unwrap();
    assert!(thirsty.commands().is_empty());
    assert_eq!(crate::report(&thirsty.mission), before);
}

/// Load the previous rules with a named tutor and with a BN activity.
/// The old action set and old continuation label must both be retained.
#[test]
fn private_training_does_not_change_legacy_conversations() {
    let mut legacy = named(42, "refugee_UyenTran", CampaignRules::SkillRecovery);
    legacy.key('"').unwrap();
    assert!(!Language::En
        .actions(&legacy)
        .1
        .iter()
        .any(|(k, _)| *k == 'w'));
    assert!(legacy.community_info().get("private_training").is_none());
    assert!(legacy.key('w').is_err());
    let mut current = named(42, "refugee_UyenTran", CampaignRules::PaidTraining);
    current.replay("\"w").unwrap();
    assert!(current
        .community
        .restore(&legacy.mission, legacy.mode)
        .is_err());
    let mut legacy = imported_teacher(
        Some(json!({
            "type":"ACT_TRAIN","index":2,"name":"style_karate","actor":null,
            "moves_total":180000,"moves_left":21,"values":[1]
        })),
        CampaignRules::SkillRecovery,
        |_| {},
    );
    legacy.replay("\"z").unwrap();
    panel(&resume(&legacy), &[("BN 수업 계속", "Resume BN lesson")]);
}

/// Relabel three valid checkpoints. Shortening the first session to hide
/// the enrollment turn must not make it look like a later continuation.
#[test]
fn private_training_checks_the_last_report_on_reload() {
    fn reject(run: &Session, input: CommunityInput, moves: Option<u64>) {
        let (data, maps) = checkout();
        let mut altered = resume(run);
        let report = altered
            .mission
            .campaign
            .as_mut()
            .unwrap()
            .community_report
            .as_mut()
            .unwrap();
        report.input = input;
        if let Some(duration) = moves {
            report.moves = duration;
        }
        let bytes = checkpoint::encode(data, &altered).unwrap();
        assert!(
            checkpoint::decode_with_maps(&bytes, data, maps).is_err(),
            "accepted {input:?} with {moves:?} for {:?}",
            run.mission.community_report().unwrap().input
        );
    }

    let mut run = ally(20, 0);
    run.replay("\"w.").unwrap();
    reject(&run, CommunityInput::Sell, None);
    run.key('.').unwrap();
    reject(&run, CommunityInput::Train, None);
    let world = &run.mission.world;
    let start = world.pending_lesson(1).unwrap().last_session.unwrap();
    let study = world.elapsed_moves() - start;
    assert!(study < run.mission.community_report().unwrap().moves);
    reject(&run, CommunityInput::Train, Some(study));
    run.replay("\"z.").unwrap();
    reject(&run, CommunityInput::PrivateLesson, None);
}

/// Uyen with a combat knife in the pack. It is picked up outside the record,
/// so a replay needs the same start.
fn with_knife() -> Session<'static> {
    let mut run = named(42, "refugee_UyenTran", CampaignRules::default());
    let world = &mut run.mission.world;
    let home = world.player();
    assert_eq!(world.apply(Action::Step(Direction::South)), Outcome::Moved);
    world.place_single_by_id(home, "knife_combat").unwrap();
    assert_eq!(world.apply(Action::Step(Direction::North)), Outcome::Moved);
    run
}

/// What: a disturbed private lesson asks with BN's verb. Yes stops at once and
/// No goes on, and neither loses the lesson that is paid for.
/// Why: the first enemy in sight ended the lesson without a word.
/// How: pay Uyen with a knife while an enemy watches. She walks up to it in the
/// next second, so that No takes one second more. Only games with a
/// scenario have such questions, so the test makes it one.
#[test]
fn a_disturbed_lesson_asks() {
    for (answer, moves) in [('y', 0), ('n', 100)] {
        let mut run = with_knife();
        watch(&mut run);
        run.mission.campaign.as_mut().unwrap().scenario_world = true;
        let mut desk = Table::new(&run);
        type_keys(&mut desk, &mut run, "\"wsl.");
        // The knife is worth more than the fee, and a stranger keeps no credit.
        if run.mode == Mode::Community {
            type_keys(&mut desk, &mut run, ".");
        }
        asks(&run, "수련(을)를 멈춥니까?", "Stop training?");
        let begun = run.mission.world.elapsed_moves();
        desk.press(Input::Char(answer), &mut run);
        assert_eq!(run.mode, Mode::Move);
        let world = &run.mission.world;
        assert_eq!(world.elapsed_moves() - begun, moves, "{answer}");
        assert!(world.pending_lesson(1).is_some(), "{answer}");
    }
}

/// A fee above the credit is paid with goods. The test chooses the knife on
/// the sell side, saves the draft with its lesson, confirms, and replays the
/// record, which must buy the same lesson with the same goods.
#[test]
fn a_lesson_is_paid_with_goods_from_the_tuition_screen() {
    let mut run = with_knife();
    run.replay("\"wsl").unwrap();
    let mut run = resume(&run);
    let draft = run.community.draft();
    assert_eq!((draft.lesson, draft.give.len()), (Some(0), 1));
    run.key('.').unwrap();
    // The knife is worth more than the fee, and a stranger keeps no credit.
    if run.community.draft().warned {
        run.key('.').unwrap();
    }
    let run = resume(&run);
    assert!(run.mission.world.pending_lesson(1).is_some());
    assert_eq!(
        run.mission.world.training_accounts().unwrap()[&1].spent,
        1000
    );
    let mut replayed = with_knife();
    replayed.replay(run.commands()).unwrap();
    assert_eq!(
        crate::report(&replayed.mission),
        crate::report(&run.mission)
    );
}

/// BN opens the trade for a fee and takes a confirmation without goods, so
/// the answer to an empty draft is the one of the credit limit, not a demand
/// to choose something.
#[test]
fn an_empty_draft_with_a_lesson_is_judged_by_the_credit_limit() {
    let mut run = named(42, "refugee_UyenTran", CampaignRules::default());
    run.replay("\"ws").unwrap();
    let error = run.key('.').unwrap_err().to_string();
    assert!(error.contains("offer more"), "{error}");
}
