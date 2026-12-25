use super::*;
use crate::{controls::CommunityInput, mission::CampaignRules};

fn job(rules: CampaignRules, id: &str, item: &str) -> Session<'static> {
    let (data, maps) = checkout();
    Session::new(
        Start {
            campaign: true,
            campaign_rules: rules,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            quest_id: Some(id),
            shelter_item: Some(item),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    )
}

fn check_panel(s: &Session, language: Language, text: &str) {
    let view = View {
        language,
        color: false,
    };
    for (cols, rows) in [(56, 21), (80, 24)] {
        let frame = view.frame(s, cols, rows);
        assert!(
            frame.lines().all(|r| r.width() <= usize::from(cols)),
            "{frame}"
        );
        assert!(
            frame.contains(text) && frame.contains("J/K") && frame.contains(" Q "),
            "{frame}"
        );
    }
}

/// Branch from the same pending reply so that both paths cure the resident
/// and spend the same time, while only the unpaid path changes their opinion.
#[test]
fn mission_payment_is_a_saved_choice_and_keeps_the_cure() {
    let mut s = job(
        CampaignRules::MissionPayment,
        "MISSION_GET_INHALER",
        "inhaler",
    );
    s.replay("\"a.\"u").unwrap();
    let mut paid = resume(&s);
    let mut free = resume(&s);
    assert_eq!(free.community.input, CommunityInput::Volunteer);
    assert_eq!(free.community_info()["can_decline_payment"], true);
    for (lang, title, label) in [
        (Language::Ko, "포기할 신용 150000¢", "무보수 완료"),
        (Language::En, "Waive 150000¢", "Decline payment"),
    ] {
        assert!(lang.actions(&free).1.contains(&('u', label)));
        check_panel(&free, lang, title);
    }
    free.key('.').unwrap();
    paid.replay("c.").unwrap();
    let mut free = resume(&free);
    let paid = resume(&paid);
    let (w, p) = (&free.mission.world, &paid.mission.world);
    assert_eq!(w.elapsed_moves(), p.elapsed_moves());
    assert_eq!(w.mission_rewards(), p.mission_rewards());
    assert_eq!(w.npc(1).unwrap().credit, 0);
    assert_eq!(p.npc(1).unwrap().credit, 150_000);
    assert!(p.volunteer_opinions().is_none());
    let change = w.volunteer_opinions().unwrap()[&1];
    assert_eq!(change.waived_credit, 150_000);
    assert_eq!(change.trust, 9);
    assert!((12..=13).contains(&change.value));
    assert_eq!((change.fear, change.anger), (-1, -1));
    let mut talk = resume(&free);
    talk.key('"').unwrap();
    for (language, word) in [(Language::Ko, "신뢰 +9"), (Language::En, "Trust +9")] {
        check_panel(&talk, language, word);
        assert!(!language.actions(&talk).1.iter().any(|(k, _)| *k == 'u'));
    }
    let (data, maps) = checkout();
    free.mission
        .campaign
        .as_mut()
        .unwrap()
        .community_report
        .as_mut()
        .unwrap()
        .input = CommunityInput::Complete;
    let wrong = checkpoint::encode(data, &free).unwrap();
    assert!(checkpoint::decode_with_maps(&wrong, data, maps).is_err());
}

/// A disabled reply cannot be smuggled into an old checkpoint or a job
/// whose author explicitly turned off the standard reward menu.
#[test]
fn mission_payment_rejects_legacy_and_scripted_reports() {
    for (rules, id, item) in [
        (
            CampaignRules::NativeProvision,
            "MISSION_GET_INHALER",
            "inhaler",
        ),
        (
            CampaignRules::MissionPayment,
            "MISSION_ISHERWOOD_CARLOS_1",
            "anvil",
        ),
    ] {
        let mut s = job(rules, id, item);
        s.replay("\"a.\"").unwrap();
        let mut s = resume(&s);
        let before = crate::report(&s.mission);
        assert!(s.community_info().get("can_decline_payment").is_none());
        assert!(s.key('u').is_err());
        assert_eq!(before, crate::report(&s.mission));
        let mut menu = s.community.clone();
        menu.input = CommunityInput::Volunteer;
        assert!(menu.restore(&s.mission, s.mode).is_err());
        s.replay("c.").unwrap();
        let s = resume(&s);
        assert!(s.mission.world.volunteer_opinions().is_none());
        assert_eq!(
            s.mission.community_report().unwrap().completed.as_deref(),
            Some(id)
        );
    }
}

/// Resume on the unpaid choice and read the giver's original response.
/// Opening the reply again must not charge time or apply the favor twice.
#[test]
fn mission_payment_shows_the_original_reply_after_waiving_credit() {
    const ID: &str = "MISSION_GET_INHALER";
    let mut run = job(CampaignRules::MissionDialogue, ID, "inhaler");
    run.replay("\"a.\"u").unwrap();
    let info = run.community_info();
    assert_eq!(info["can_decline_payment"], true);
    assert_eq!(info["dialogue"]["topic"], "inquire");
    assert_eq!(info["dialogue"]["text"], "Find any inhaler yet?");
    let mut run = resume(&run);
    for language in [Language::Ko, Language::En] {
        check_panel(
            &run,
            language,
            language.text("포기할 신용 150000¢", "Waive 150000¢"),
        );
    }
    run.key('.').unwrap();
    let moves = run.mission.world.elapsed_moves();
    let opinion = run.mission.world.volunteer_opinions().unwrap()[&1];
    assert_eq!(opinion.waived_credit, 150_000);
    run.replay("\"l").unwrap();
    let run = resume(&run);
    let info = run.community_info();
    assert_eq!(info["dialogue"]["mission"], ID);
    assert_eq!(info["dialogue"]["topic"], "success");
    assert_eq!(
        info["dialogue"]["text"],
        "Oh thank god!  I'll be right as rain in no time."
    );
    for language in [Language::Ko, Language::En] {
        check_panel(&run, language, "Oh thank god!");
    }
    assert_eq!(
        run.mission.community_report().unwrap().input,
        CommunityInput::Volunteer
    );
    let w = &run.mission.world;
    assert_eq!(w.elapsed_moves(), moves);
    assert_eq!(w.npc(1).unwrap().credit, 0);
    assert_eq!(w.volunteer_opinions().unwrap()[&1], opinion);
}

/// Compare two answers to the same offer. The standard opinion and power
/// increment are independent of payment and remain readable after a restart.
#[test]
fn mission_standing_survives_both_payment_choices() {
    let mut run = job(
        CampaignRules::MissionStanding,
        "MISSION_GET_INHALER",
        "inhaler",
    );
    run.replay("\"a.\"u").unwrap();
    let mut paid = resume(&run);
    paid.replay("c.\"").unwrap();
    run.replay(".\"").unwrap();
    for (s, credit) in [(resume(&run), 0), (resume(&paid), 150_000)] {
        let w = &s.mission.world;
        let r = w.reputation("no_faction").unwrap();
        assert_eq!((r.likes, r.respect, r.power), (4, 4, Some(5)));
        let o = w.mission_opinions().unwrap()[&1];
        assert_eq!((o.value, o.anger), (8, -1));
        assert_eq!(w.npc(1).unwrap().credit, credit);
        assert_eq!(w.volunteer_opinions().is_some(), credit == 0);
        for (lang, needle) in [
            (Language::Ko, "임무 평가 +8"),
            (Language::En, "Jobs Value +8"),
        ] {
            check_panel(&s, lang, needle);
            if credit == 0 {
                check_panel(&s, lang, lang.text("무보수 신뢰 +9", "Unpaid Trust +9"));
            }
        }
    }
}

/// Switch between the free list and the reward menu before reporting.
/// Reload both the selected row and the unfinished lesson in both languages.
#[test]
fn mission_training_keeps_the_selected_row_and_awards_xp_once() {
    let mut run = job(
        CampaignRules::MissionTraining,
        "MISSION_GET_INHALER",
        "inhaler",
    );
    run.replay("\"a.\"").unwrap();
    let active = crate::report(&run.mission);
    run.replay("yk").unwrap();
    let rows = run.community_info();
    let last = rows["teachable_skills"].as_array().unwrap().last().unwrap();
    let skill = last["id"].as_str().unwrap();
    let student = last["student"].as_u64().unwrap();
    let index = run.community.index;
    assert_eq!(rows["can_train"], true);
    assert_eq!(rows["selected_skill"], skill);
    assert_eq!(crate::report(&run.mission), active);
    let mut restarted = resume(&run);
    restarted.key('r').unwrap();
    assert_eq!(restarted.mode, crate::controls::Mode::Move);
    assert_eq!(restarted.mission.world.elapsed_moves(), 0);
    assert_eq!(restarted.mission.world.npc(1).unwrap().credit, 0);
    assert!(restarted.mission.world.mission_lessons().is_none());
    run.replay("zyz").unwrap();
    let mut run = resume(&run);
    assert_eq!(run.community.input, CommunityInput::Train);
    assert_eq!(run.community.index, index);
    assert_eq!(run.community_info()["selected_skill"], skill);
    for lang in [Language::Ko, Language::En] {
        assert!(lang
            .actions(&run)
            .1
            .contains(&('.', lang.text("보고하고 배우기", "Report and train"))));
        check_panel(
            &run,
            lang,
            lang.text("대체할 신용 150000¢", "Instead of 150000¢"),
        );
        check_panel(&run, lang, lang.skill(skill));
    }
    let mut paid = resume(&run);
    let mut free = resume(&run);
    paid.replay("c.").unwrap();
    free.replay("u.").unwrap();
    run.key('.').unwrap();
    let expected = format!("\"a.\"z{}.", "j".repeat(index));
    assert_eq!(run.commands(), expected);
    let run = resume(&run);
    let w = &run.mission.world;
    let pending = w.pending_lesson(1).unwrap();
    assert_eq!(pending.subject_id(), skill);
    assert_eq!(pending.xp, 0);
    assert_eq!(w.elapsed_moves(), paid.mission.world.elapsed_moves() + 3000);
    assert_eq!(w.mission_rewards(), paid.mission.world.mission_rewards());
    assert_eq!(w.mission_opinions(), paid.mission.world.mission_opinions());
    assert_eq!(w.npc(1).unwrap().credit, 0);
    assert_eq!(paid.mission.world.npc(1).unwrap().credit, 150_000);
    assert!(w.volunteer_opinions().is_none());
    assert!(free.mission.world.volunteer_opinions().is_some());
    assert_eq!(
        run.mission.community_report().unwrap().completed.as_deref(),
        Some("MISSION_GET_INHALER")
    );
    let first_xp = w.training().unwrap().experience;
    let mut run = run;
    run.replay("\"z").unwrap();
    let mut run = resume(&run);
    let info = run.community_info();
    assert_eq!(info["selected_skill"], skill);
    assert_eq!(
        info["remaining_moves"],
        run.mission
            .world
            .lesson_duration(run.mission.world.pending_lesson(1).unwrap())
    );
    for language in [Language::Ko, Language::En] {
        assert!(language
            .actions(&run)
            .1
            .contains(&('.', language.text("수업 계속", "Resume lesson"))));
        for (cols, rows) in [(56, 21), (80, 24)] {
            let frame = View {
                language,
                color: false,
            }
            .frame(&run, cols, rows);
            for text in [
                language.text("수업 계속", "Resume lesson"),
                language.skill(skill),
                language.text("남은 시간", "Time left"),
                " Q ",
            ] {
                assert!(frame.contains(text), "{text} missing in {frame}");
            }
            assert!(frame.lines().count() <= usize::from(rows));
            assert!(frame.lines().all(|r| r.width() <= usize::from(cols)));
        }
    }
    run.key('.').unwrap();
    for _ in 0..8 {
        if run.mission.world.pending_lesson(1).is_none() {
            break;
        }
        run.replay("\"z.").unwrap();
    }
    let mut run = resume(&run);
    let w = &run.mission.world;
    let lesson = &w.mission_lessons().unwrap()[&1];
    assert_eq!(lesson.finished_at, Some(w.elapsed_moves()));
    assert_eq!(u64::from(lesson.xp), 100 * (student + 1));
    assert_eq!(
        w.training().unwrap().experience,
        first_xp + u64::from(lesson.xp)
    );
    assert_eq!(run.mission.community_report().unwrap().completed, None);
    let (data, maps) = checkout();
    let mut forged = resume(&run);
    forged
        .mission
        .campaign
        .as_mut()
        .unwrap()
        .community_report
        .as_mut()
        .unwrap()
        .moves += 1;
    let invalid = checkpoint::encode(data, &forged).unwrap();
    assert!(checkpoint::decode_with_maps(&invalid, data, maps).is_err());
    let mut altered = resume(&run);
    altered
        .mission
        .campaign
        .as_mut()
        .unwrap()
        .community_report
        .as_mut()
        .unwrap()
        .input = CommunityInput::Follow;
    let invalid = checkpoint::encode(data, &altered).unwrap();
    assert!(checkpoint::decode_with_maps(&invalid, data, maps).is_err());
    run.replay("\"l").unwrap();
    let mut run = resume(&run);
    let reply = run.community_info();
    assert_eq!(reply["dialogue"]["topic"], "success");
    assert_eq!(reply["dialogue"]["mission"], "MISSION_GET_INHALER");
    run.replay(".\"").unwrap();
    let finished = crate::report(&run.mission);
    assert!(run.key('z').is_err());
    assert_eq!(crate::report(&run.mission), finished);
}

/// A forged report selection must not upgrade an older campaign or turn
/// Carlos's scripted trade into an ordinary free lesson.
#[test]
fn mission_training_requires_an_active_job_and_supported_reward() {
    for (rules, mission, item) in [
        (
            CampaignRules::CampUpgrades,
            "MISSION_GET_INHALER",
            "inhaler",
        ),
        (
            CampaignRules::MissionTraining,
            "MISSION_ISHERWOOD_CARLOS_1",
            "anvil",
        ),
    ] {
        let mut run = job(rules, mission, item);
        run.key('"').unwrap();
        assert!(run.key('z').is_err());
        run.replay("a.\"y").unwrap();
        let mut run = resume(&run);
        assert!(run.key('z').is_err());
        assert!(run.community_info().get("can_train").is_none());
        let mut menu = run.community.clone();
        menu.input = CommunityInput::Train;
        assert!(menu.restore(&run.mission, run.mode).is_err());
        let before = crate::report(&run.mission);
        run.key('.').unwrap();
        assert_eq!(before, crate::report(&run.mission));
    }
}

/// Hand Carlos the same anvil under both revisions. His armor and next
/// offer survive either way, but only the older save earns extra trade credit.
#[test]
fn scripted_rewards_keep_the_armor_and_original_credit_rules_across_reloads() {
    for (rules, credit) in [
        (CampaignRules::SolarArray, 50_000),
        (CampaignRules::ScriptedRewards, 0),
    ] {
        let mut run = job(rules, "MISSION_ISHERWOOD_CARLOS_1", "anvil");
        run.replay("\"a.\"c").unwrap();
        let mut run = resume(&run);
        let info = run.community_info();
        assert_eq!(info["mission"]["value"], 50_000);
        assert!(info.get("can_decline_payment").is_none());
        assert!(info.get("can_train").is_none());
        if credit == 0 {
            assert_eq!(info["mission"]["trade_credit"], 0);
            check_panel(&run, Language::Ko, "거래 신용 없음");
            check_panel(&run, Language::En, "No trade credit");
        } else {
            assert!(info["mission"].get("trade_credit").is_none());
            check_panel(&run, Language::En, "50000¢");
        }
        run.key('.').unwrap();
        let mut run = resume(&run);
        let w = &run.mission.world;
        assert_eq!(w.npc(1).unwrap().credit, credit);
        assert_eq!(w.npc_quest(1).unwrap().id, "MISSION_ISHERWOOD_CARLOS_2");
        assert_eq!(run.mission.community_report().unwrap().received, 1);
        assert_eq!(
            w.instances()
                .filter(|i| w.item_id(i.kind) == "leather_armor_medium_quadruped")
                .count(),
            1
        );
        assert!(w.volunteer_opinions().is_none());
        let opinion = w.mission_opinions().unwrap()[&1];
        let expected = if credit == 0 {
            (5, -1, 12, -2)
        } else {
            (0, 0, 5, -1)
        };
        assert_eq!(
            (opinion.trust, opinion.fear, opinion.value, opinion.anger),
            expected
        );
        let before = crate::report(&run.mission);
        assert!(run.replay("\"c.").is_err());
        assert_eq!(before, crate::report(&run.mission));
    }
}

/// Recruit the patient and compare the previous rules with the friend
/// condition. Choosing a lesson still cures them without a second reply.
#[test]
fn companion_rewards_keep_training_and_remove_only_the_trade_option() {
    for rules in [
        CampaignRules::ScriptedRewards,
        CampaignRules::CompanionRewards,
    ] {
        let mut run = job(rules, "MISSION_GET_INHALER", "inhaler");
        run.replay("\"a.\"f.\"c").unwrap();
        let mut run = resume(&run);
        let info = run.community_info();
        assert_eq!(info["mission"]["value"], 150_000);
        assert_eq!(info["can_train"], true);
        if rules == CampaignRules::ScriptedRewards {
            assert_eq!(info["can_decline_payment"], true);
            run.key('.').unwrap();
            assert_eq!(resume(&run).mission.world.npc(1).unwrap().credit, 150_000);
            continue;
        }
        assert_eq!(info["mission"]["trade_credit"], 0);
        assert!(info.get("can_decline_payment").is_none());
        assert!(run.key('u').is_err());
        let mut train = resume(&run);
        train.key('z').unwrap();
        let mut train = resume(&train);
        for language in [Language::Ko, Language::En] {
            let text = language.text("거래 신용 없음", "No trade credit");
            check_panel(&run, language, text);
            check_panel(&train, language, text);
            assert!(!language.actions(&run).1.iter().any(|(k, _)| *k == 'u'));
        }
        train.key('.').unwrap();
        run.key('.').unwrap();
        let (train, run) = (resume(&train), resume(&run));
        let (lesson, clear) = (&train.mission.world, &run.mission.world);
        assert_eq!(lesson.mission_rewards(), clear.mission_rewards());
        assert!(lesson.pending_lesson(1).is_some());
        assert!(clear.pending_lesson(1).is_none());
        assert_eq!(lesson.mission_opinions().unwrap()[&1].trust, 0);
        assert_eq!(clear.mission_opinions().unwrap()[&1].trust, 9);
        for w in [lesson, clear] {
            assert_eq!(w.npc(1).unwrap().credit, 0);
            assert!(w.volunteer_opinions().is_none());
        }
    }
}
