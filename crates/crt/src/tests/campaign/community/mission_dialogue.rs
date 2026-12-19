//! Follow the same key and checkpoint paths as the interactive terminal.
use super::*;
use crate::mission::CampaignRules;

fn job(rules: CampaignRules, giver: &str) -> Session<'static> {
    let (data, maps) = checkout();
    Session::new(
        Start {
            campaign: true,
            campaign_rules: rules,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            quest_giver: Some(giver),
            shelter_item: (giver == "isherwood_carlos").then_some("anvil"),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    )
}

fn panel(s: &Session, ko: &str, en: &str, source: &str) {
    for (cols, rows) in [(56, 21), (80, 24)] {
        for language in [Language::Ko, Language::En] {
            let frame = View {
                language,
                color: false,
            }
            .frame(s, cols, rows);
            assert!(frame.lines().count() <= usize::from(rows));
            assert!(
                frame.lines().all(|line| line.width() <= usize::from(cols)),
                "{frame}"
            );
            for needle in [
                language.text(ko, en),
                source,
                "J/K",
                language.text("Q 종료", "Q quit"),
            ] {
                assert!(frame.contains(needle), "{needle} missing in {frame}");
            }
        }
    }
}

fn stage(s: &Session, topic: &str, id: &str) {
    let info = s.community_info();
    let dialogue = &info["dialogue"];
    let original = s.mission.world.mission_definition(id).unwrap().dialogue();
    let lines = serde_json::json!(original);
    assert_eq!(dialogue["mission"], id);
    assert_eq!(dialogue["topic"], topic);
    assert!(lines[topic].is_string());
    assert_eq!(dialogue["text"], lines[topic]);
}

/// Refusing an offer costs nothing and remains reversible. Confirming the
/// real anvil hand-in then replaces the offer without losing the old reply.
#[test]
fn read_and_decline_then_reopen_the_success_after_a_followup() {
    const FIRST: &str = "MISSION_ISHERWOOD_CARLOS_1";
    const NEXT: &str = "MISSION_ISHERWOOD_CARLOS_2";
    let mut run = job(CampaignRules::MissionDialogue, "isherwood_carlos");
    run.replay("\"m").unwrap();
    stage(&run, "describe", FIRST);
    panel(&run, "O 제안 거절", "O decline offer", "I need an anvil");
    assert!(run.key('l').is_err());
    run.key('o').unwrap();
    let mut run = resume(&run);
    stage(&run, "rejected", FIRST);
    let (contextual, actions) = Language::En.actions(&run);
    assert!(contextual);
    assert_eq!(
        actions.iter().map(|(key, _)| key).collect::<String>(),
        "mjk."
    );
    panel(&run, "제안 거절", "Offer declined", "Thanks anyway");
    assert_eq!(run.mission.world.elapsed_moves(), 0);
    assert!(run.commands().is_empty());
    assert_eq!(
        run.mission
            .world
            .npc(1)
            .unwrap()
            .quest
            .as_ref()
            .unwrap()
            .status,
        QuestStatus::Offered
    );
    run.replay(".\"a").unwrap();
    stage(&run, "offer", FIRST);
    run.replay(".\"l").unwrap();
    stage(&run, "accepted", FIRST);
    panel(
        &run,
        "의뢰 수락",
        "Mission accepted",
        "You might be able to find one",
    );
    run.key('m').unwrap();
    stage(&run, "inquire", FIRST);
    panel(
        &run,
        "L 직전 응답",
        "L last reply",
        "Do you have the anvil?",
    );
    assert!(run.key('o').is_err());
    run.replay("c.\"lj").unwrap();
    let before = crate::report(&run.mission);
    let commands = run.commands().to_owned();
    let mut run = resume(&run);
    assert_eq!(run.community.index, 1);
    stage(&run, "success", FIRST);
    assert_eq!(run.community_info()["dialogue"]["next"], NEXT);
    panel(&run, "M 후속 의뢰", "M next mission", "I appreciate it");
    run.replay("kjm").unwrap();
    stage(&run, "describe", NEXT);
    assert_eq!(before, crate::report(&run.mission));
    assert_eq!(commands, run.commands());
    run.key('c').unwrap();
    assert!(run.key('.').is_err());
    assert_eq!(before, crate::report(&run.mission));
    run.replay("a.\"l").unwrap();
    let run = resume(&run);
    stage(&run, "accepted", NEXT);
    assert_eq!(
        run.mission
            .world
            .npc(1)
            .unwrap()
            .quest
            .as_ref()
            .unwrap()
            .status,
        QuestStatus::Active
    );
}

/// Only an actual abandonment shows failure. A rejected attempt to report
/// an unfinished task never claims a lie, changes time or spends the bag.
#[test]
fn premature_report_stays_an_inquiry_and_abandonment_closes_it() {
    let id = "MISSION_LEARN_ABOUT_CATTAIL_JELLY";
    let mut run = job(CampaignRules::MissionDialogue, "NPC_evac_shelter_survivor");
    run.replay("\"m").unwrap();
    let n = run.community.selected(&run.mission.world).unwrap();
    let lines = run.community.dialogue(&run.mission, n).join(" ");
    assert!(lines.contains("following the Cataclysm"), "{lines}");
    assert!(!lines.contains("<the_cataclysm>"));
    run.replay("a.\"c").unwrap();
    let before = crate::report(&run.mission);
    assert!(run.key('.').is_err());
    assert_eq!(before, crate::report(&run.mission));
    stage(&run, "inquire", id);
    run.replay("x.\"l").unwrap();
    let mut run = resume(&run);
    stage(&run, "failure", id);
    panel(&run, "의뢰 실패", "Mission failed", "Well, that's a shame.");
    run.key('m').unwrap();
    stage(&run, "failure", id);
    assert!(run.key('o').is_err());
}

/// The old first row and its line offsets form part of a saved cursor.
/// Loading an older campaign cannot expose the new response shortcuts.
#[test]
fn legacy_offer_keeps_the_unmodified_lines_and_cursor() {
    let mut run = job(CampaignRules::GiverRoutes, "isherwood_carlos");
    run.replay("\"mj").unwrap();
    let mut run = resume(&run);
    assert_eq!(run.community.index, 1);
    panel(&run, "제안", "Offered", "I could really use an anvil.");
    assert!(run.community_info().get("dialogue").is_none());
    for key in ['l', 'o'] {
        assert!(run.key(key).is_err());
    }
}

/// A save cannot change an offer into a paid reply or select a nonexistent
/// row. The checks use the same menu validator as an ordinary resume.
#[test]
fn restored_reading_needs_the_actual_reply_and_reachable_cursor() {
    let mut run = job(CampaignRules::MissionDialogue, "isherwood_carlos");
    run.replay("\"o").unwrap();
    let (data, maps) = checkout();
    let initial = serde_json::to_value(&run.community).unwrap();
    for (key, value) in [
        ("reading", serde_json::json!("reply")),
        ("index", serde_json::json!(100_000)),
        ("input", serde_json::json!("accept")),
    ] {
        let mut saved = initial.clone();
        saved[key] = value;
        run.community = serde_json::from_value(saved).unwrap();
        let bytes = checkpoint::encode(data, &run).unwrap();
        assert!(
            checkpoint::decode_with_maps(&bytes, data, maps).is_err(),
            "{key}"
        );
    }
}

/// A scenario-origin quest has an objective description but no NPC script.
/// Acceptance must switch to a silent inquiry, never repeat the introduction.
#[test]
fn missing_speech_uses_the_description_only_for_the_introduction() {
    let (data, maps) = checkout();
    let mut run = Session::new(
        Start {
            campaign: true,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            quest_id: Some("MISSION_KILL_NEMESIS"),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    run.replay("\"m").unwrap();
    let intro = run.community_info();
    assert_eq!(intro["dialogue"]["topic"], "describe");
    assert!(intro["dialogue"]["text"]
        .as_str()
        .unwrap()
        .contains("something has been hunting you"));
    run.replay("a.\"m").unwrap();
    let restored = resume(&run);
    let info = restored.community_info();
    assert_eq!(info["dialogue"]["topic"], "inquire");
    assert!(info["dialogue"]["text"].is_null());
    assert!(info["dialogue"].get("offer").is_none());
    panel(&restored, "진행 중", "Active", "Kill Your Pursuer");
}
