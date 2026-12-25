use super::*;
use crate::mission::CampaignRules;

fn opening(rules: CampaignRules) -> Session<'static> {
    let (data, maps) = checkout();
    Session::new(
        Start {
            campaign: true,
            campaign_rules: rules,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            quest_giver: Some("isherwood_carlos"),
            shelter_item: Some("anvil"),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    )
}

fn view(s: &Session, expected: &str) {
    for (cols, rows) in [(56, 21), (80, 24)] {
        for language in [Language::Ko, Language::En] {
            let frame = View {
                language,
                color: false,
            }
            .frame(s, cols, rows);
            for needle in [
                language.text("배울 수 있는 기술", "Teachable skills"),
                "Carlos Isherwood",
                language.skill(expected),
                "J/K",
                language.text(". 닫기", ". close"),
                language.text("Q 종료", "Q quit"),
            ] {
                assert!(frame.contains(needle), "{needle} missing from {frame}");
            }
            assert!(frame.lines().count() <= usize::from(rows));
            assert!(
                frame.lines().all(|line| line.width() <= usize::from(cols)),
                "{frame}"
            );
        }
    }
}

/// Follow the real menu through the last row, restore, and return to the
/// first row. Browsing cannot change the RNG stream, XP, clock or credit.
#[test]
fn teacher_skills_scroll_resume_and_close_without_an_action() {
    let mut run = opening(CampaignRules::TeacherSkills);
    let before = crate::report(&run.mission);
    run.replay("\"").unwrap();
    assert!(Language::En
        .actions(&run)
        .1
        .iter()
        .any(|(key, _)| *key == 'y'));
    run.key('Y').unwrap();
    let offered = run.community_info();
    let rows = offered["teachable_skills"].as_array().unwrap();
    assert!(rows.len() >= 5);
    assert!(rows
        .iter()
        .all(|r| r["teacher"].as_u64().unwrap() > r["student"].as_u64().unwrap()));
    for (id, low, high) in [
        ("archery", 8, 13),
        ("survival", 7, 13),
        ("rifle", 7, 13),
        ("gun", 4, 11),
        ("barter", 4, 11),
    ] {
        let row = rows.iter().find(|r| r["id"] == id).unwrap();
        assert!((low..=high).contains(&row["teacher"].as_u64().unwrap()));
    }
    assert!(!rows.iter().any(|r| r["id"] == "weapon"));
    let first = rows.first().unwrap()["id"].as_str().unwrap();
    let last = rows.last().unwrap()["id"].as_str().unwrap();
    assert_eq!(offered["selected_skill"], first);
    view(&run, first);
    run.key('k').unwrap();
    let mut run = resume(&run);
    assert_eq!(run.community.index, rows.len() - 1);
    assert_eq!(run.community_info()["selected_skill"], last);
    view(&run, last);
    run.key('j').unwrap();
    assert_eq!(run.community_info(), offered);
    run.key('.').unwrap();
    assert_eq!(run.mode, Mode::Move);
    assert_eq!(before, crate::report(&run.mission));
    assert!(run.commands().is_empty());
    run.replay("\"a.\"c.").unwrap();
    let mut direct = opening(CampaignRules::TeacherSkills);
    direct.replay("\"a.\"c.").unwrap();
    assert_eq!(crate::report(&run.mission), crate::report(&direct.mission));
    assert_eq!(run.commands(), direct.commands());
}

/// Reject a fabricated choice on an older campaign as well as a forged
/// teacher row or paid teaching report on the current campaign.
#[test]
fn teacher_skills_require_a_new_campaign_and_a_real_row() {
    let (data, maps) = checkout();
    let mut legacy = opening(CampaignRules::MissionDialogue);
    legacy.key('"').unwrap();
    assert!(legacy.key('y').is_err());
    assert!(!Language::En
        .actions(&legacy)
        .1
        .iter()
        .any(|(key, _)| *key == 'y'));
    let mut run = opening(CampaignRules::TeacherSkills);
    run.replay("\"y").unwrap();
    assert!(run
        .community
        .clone()
        .restore(&legacy.mission, legacy.mode)
        .is_err());
    run.community.index = run.mission.world.teachable_skills(1).unwrap().len();
    let bytes = checkpoint::encode(data, &run).unwrap();
    assert!(checkpoint::decode_with_maps(&bytes, data, maps).is_err());
    run.key('.').unwrap();
    run.replay("\"f.").unwrap();
    run.mission
        .campaign
        .as_mut()
        .unwrap()
        .community_report
        .as_mut()
        .unwrap()
        .input = crate::controls::CommunityInput::Teach;
    let bytes = checkpoint::encode(data, &run).unwrap();
    assert!(checkpoint::decode_with_maps(&bytes, data, maps).is_err());
}
