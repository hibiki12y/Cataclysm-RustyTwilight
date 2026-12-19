//! Use a real security-wing hunt so the inquiry wraps on a small terminal.
use super::*;
use crate::{controls::CommunityInput, mission::CampaignRules};

const HUNT: &str = "MISSION_TCL_CLEANUP_1";

fn start_job(rules: CampaignRules, seed: u64, mission: &str) -> Session<'static> {
    let (data, maps) = checkout();
    Session::new(
        Start {
            campaign: true,
            campaign_rules: rules,
            seed: Some(seed),
            survivor: Some(Survivor::new(data)),
            quest_id: Some(mission),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    )
}

fn check_frame(run: &Session, labels: &[(&str, &str)]) {
    for language in [Language::Ko, Language::En] {
        for (cols, rows) in [(56, 21), (80, 24)] {
            let frame = View {
                language,
                color: false,
            }
            .frame(run, cols, rows);
            assert!(frame.lines().count() <= usize::from(rows), "{frame}");
            assert!(
                frame.lines().all(|line| line.width() <= usize::from(cols)),
                "{frame}"
            );
            for &(ko, en) in labels.iter().chain(&[("Q 종료", "Q quit")]) {
                let text = language.text(ko, en);
                assert!(frame.contains(text), "{text} missing in {frame}");
            }
        }
    }
}

/// An ordinary hand-in cannot roll a lie. Open the separate confirmation,
/// scroll it, reload and cancel without consuming a move or replay command.
#[test]
fn incomplete_hunt_needs_explicit_confirmation() {
    let mut run = start_job(CampaignRules::MissionClaims, 42, HUNT);
    run.replay("\"a.\"m").unwrap();
    let before = crate::report(&run.mission);
    let commands = run.commands().to_owned();
    let chance = run.mission.world.mission_claim_chance(1, 0).unwrap();
    assert_eq!(run.community_info()["claim_chance"], chance);
    assert!(Language::En
        .actions(&run)
        .1
        .contains(&('!', "Review false report")));
    check_frame(&run, &[("! 허위 보고", "! lie")]);
    run.key('c').unwrap();
    assert!(run.key('.').is_err());
    assert_eq!(run.community_info()["dialogue"]["topic"], "inquire");
    run.key('!').unwrap();
    let info = run.community_info();
    assert_eq!(info["input"], "claim_victory");
    assert_eq!(info["dialogue"]["mission"], HUNT);
    assert_eq!(info["dialogue"]["topic"], "inquire");
    check_frame(
        &run,
        &[
            (
                "목표를 처치했다고 거짓으로 보고할까요?",
                "Lie about killing the target?",
            ),
            (
                &format!("성공 확률 {chance}%"),
                &format!("Chance of success {chance}%"),
            ),
            ("신뢰 -5  평가 -1  분노 +5", "Trust -5  Value -1  Anger +5"),
            (
                "발각되면 의뢰가 종료됩니다.",
                "If caught, you lose this assignment.",
            ),
            ("Enter / . 허위 보고", "Enter / . tell the lie"),
            ("M 취소", "M cancel"),
            ("Is it dead yet?", "Is it dead yet?"),
        ],
    );
    let (contextual, actions) = Language::En.actions(&run);
    assert!(contextual);
    assert_eq!(
        actions.iter().map(|(key, _)| key).collect::<String>(),
        "m.jk"
    );
    for key in ['!', 'a', 'c', 'n', 'x', '[', ']', 'l'] {
        assert!(run.key(key).is_err(), "{key}");
        assert_eq!(run.community_info(), info);
    }
    run.key('j').unwrap();
    let mut run = resume(&run);
    assert_eq!(run.community.index, 1);
    assert_eq!(run.community_info()["claim_chance"], chance);
    let mut invalid = run.community.clone();
    invalid.index = info["dialogue"]["rows"].as_u64().unwrap() as usize;
    assert!(invalid.restore(&run.mission, run.mode).is_err());
    run.replay("km").unwrap();
    assert_eq!(run.community.input, CommunityInput::Mission);
    run.replay("!\"").unwrap();
    assert_eq!(before, crate::report(&run.mission));
    assert_eq!(commands, run.commands());
}

/// Reject a forged prompt as well as the key for older rules, unsigned
/// offers and a hunt whose actual requirement is delivering slime scraps.
#[test]
fn unavailable_claim_cannot_be_selected_or_restored() {
    for (rules, id, keys) in [
        (CampaignRules::TankLiquids, HUNT, "\"a.\"m"),
        (CampaignRules::MissionClaims, HUNT, "\"m"),
        (
            CampaignRules::MissionClaims,
            "MISSION_KILL_SLIMES",
            "\"a.\"m",
        ),
    ] {
        let mut run = start_job(rules, 42, id);
        run.replay(keys).unwrap();
        let mut run = resume(&run);
        let before = crate::report(&run.mission);
        assert!(run.community_info().get("claim_chance").is_none());
        assert!(!Language::En
            .actions(&run)
            .1
            .iter()
            .any(|(key, _)| *key == '!'));
        assert!(run.key('!').is_err());
        assert_eq!(before, crate::report(&run.mission));
        let mut invalid = run.community.clone();
        invalid.input = CommunityInput::ClaimVictory;
        assert!(invalid.restore(&run.mission, run.mode).is_err());
    }
}

/// A scrolled confirmation and the shortest replay produce the same
/// result. Reopen the original reply after a follow-up or an exposed lie.
#[test]
fn confirmed_claim_replays_and_reopens_the_original_response() {
    const JOB: &str = "MISSION_KILL_JABBERWOCK";
    for (seed, success) in [(217, true), (42, false)] {
        let mut run = start_job(CampaignRules::MissionClaims, seed, JOB);
        run.replay("\"a.\"m!j").unwrap();
        let mut run = resume(&run);
        let preview = run.community_info()["claim_chance"].clone();
        run.key('.').unwrap();
        let mut run = resume(&run);
        assert_eq!(run.commands(), "\"a.\"!.");
        let before = crate::report(&run.mission);
        let mut direct = start_job(CampaignRules::MissionClaims, seed, JOB);
        direct.replay(run.commands()).unwrap();
        assert_eq!(before, crate::report(&direct.mission));
        let result = run.mission.community_report().unwrap();
        let claim = result.claim.as_ref().unwrap();
        assert_eq!(claim.mission, JOB);
        assert_eq!(claim.success, success);
        assert_eq!(preview, claim.chance);
        let outcome = if success {
            ("허위 보고 성공", "Lie believed")
        } else {
            ("허위 보고 발각", "Lie exposed")
        };
        check_frame(
            &run,
            &[
                outcome,
                (
                    &format!("화술 연습 +{}", claim.practice),
                    &format!("Speech practice +{}", claim.practice),
                ),
            ],
        );
        run.replay("\"l").unwrap();
        let mut run = resume(&run);
        let info = run.community_info();
        assert_eq!(info["dialogue"]["mission"], JOB);
        assert_eq!(
            info["dialogue"]["text"],
            run.mission.community_report().unwrap().message
        );
        assert_eq!(
            info["dialogue"]["topic"],
            if success { "success" } else { "success_lie" }
        );
        if !success {
            check_frame(
                &run,
                &[
                    outcome,
                    ("Something in the shadows", "Something in the shadows"),
                ],
            );
        }
        assert_eq!(info["dialogue"]["next"], "MISSION_KILL_100_Z");
        check_frame(&run, &[("M 후속 의뢰", "M next mission")]);
        run.key('m').unwrap();
        assert_eq!(
            run.community_info()["dialogue"]["mission"],
            "MISSION_KILL_100_Z"
        );
        assert_eq!(before, crate::report(&run.mission));
    }
}

/// Without a follow-up the exposed task remains readable but closed.
/// Test both the live actions and the restoration of forged menu choices.
#[test]
fn exposed_record_cannot_be_changed_again() {
    let mut run = start_job(CampaignRules::MissionClaims, 42, HUNT);
    run.replay("\"a.\"!.\"m").unwrap();
    let mut run = resume(&run);
    let before = crate::report(&run.mission);
    let info = run.community_info();
    assert_eq!(info["claim_exposed"], true);
    assert_eq!(info["dialogue"]["topic"], "success_lie");
    check_frame(&run, &[("의뢰 종료", "Assignment closed")]);
    let actions = Language::En.actions(&run).1;
    for input in [
        CommunityInput::Accept,
        CommunityInput::Complete,
        CommunityInput::Abandon,
        CommunityInput::Volunteer,
        CommunityInput::ClaimVictory,
        CommunityInput::Train,
    ] {
        assert!(!actions.iter().any(|(key, _)| *key == input.key()));
        assert!(run.key(input.key()).is_err());
        let mut invalid = run.community.clone();
        invalid.input = input;
        assert!(invalid.restore(&run.mission, run.mode).is_err());
    }
    assert_eq!(before, crate::report(&run.mission));
}
