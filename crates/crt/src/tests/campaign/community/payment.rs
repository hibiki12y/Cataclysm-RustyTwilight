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
