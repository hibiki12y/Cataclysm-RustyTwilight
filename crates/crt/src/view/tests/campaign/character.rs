//! Inspect a survivor through the normal character controls. Changing the
//! page or scrolling the lists must leave the simulation and replay untouched.

use super::*;
use crate::mission::CampaignRules;
use crt_core::character::{Attributes, CharacterOptions};

/// Check all four attributes on a new survivor, cycle in both directions
/// and close the sheet. The map and its clock should be exactly as before.
#[test]
fn character_sheet_opens_and_closes_without_taking_a_turn() {
    let mut game = campaign(None);
    let before = frame(&game, Language::En);
    screens(&game, |lang, screen| {
        assert!(screen.contains(lang.text("% 인물", "% bio")), "{screen}");
    });
    game.key('%').unwrap();
    let first = frame(&game, Language::En);
    screens(&game, |lang, screen| {
        for (ko, en) in [
            ("캐릭터   1/3", "CHARACTER   1/3"),
            ("일시 정지", "PAUSED"),
            (
                "힘 8   민첩 8   지능 8   지각 8",
                "STR 8   DEX 8   INT 8   PER 8",
            ),
            ("사기", "Morale"),
            ("집중력", "Focus"),
            ("누적 경험치 0", "Total XP 0"),
            ("% / Esc 닫기", "% / Esc back"),
        ] {
            assert!(screen.contains(lang.text(ko, en)), "{screen}");
        }
    });
    for (key, ko, en) in [
        (']', "2/3   기술", "2/3   SKILLS"),
        (']', "3/3   특성", "3/3   TRAITS"),
        (']', "1/3   개요", "1/3   OVERVIEW"),
        ('[', "3/3   특성", "3/3   TRAITS"),
    ] {
        game.key(key).unwrap();
        screens(&game, |lang, screen| {
            assert!(screen.contains(lang.text(ko, en)), "{screen}");
        });
    }
    game.key(']').unwrap();
    assert_eq!(frame(&game, Language::En), first);
    game.key('%').unwrap();
    assert_eq!(frame(&game, Language::En), before);
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
}

/// Resolve a real BN profession with purchased traits. Both lists must
/// scroll independently, and a capped skill must not promise another level.
#[test]
fn profession_skills_and_traits_scroll_and_reset_on_page_change() {
    let (data, maps) = populated_catalog();
    let profile = CharacterOptions {
        profession: "soldier".into(),
        female: true,
        stats: Attributes {
            intelligence: 10,
            perception: 9,
            ..Default::default()
        },
        traits: vec!["ASTHMA".into(), "MYOPIC".into()],
        skills: [("rifle".into(), 6)].into(),
        freeform: true,
        ..Default::default()
    };
    let start = Start {
        campaign: true,
        character: Some(&profile),
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    game.key('%').unwrap();
    screens(&game, |lang, screen| {
        for (ko, en) in [
            ("직업 ID   soldier", "Profession ID   soldier"),
            ("시나리오   evacuee", "Scenario   evacuee"),
            ("여성", "Female"),
            ("지능 10   지각 9", "INT 10   PER 9"),
            ("학습 시 110", "Effective 110"),
        ] {
            assert!(screen.contains(lang.text(ko, en)), "{screen}");
        }
    });
    game.key(']').unwrap();
    let first = frame(&game, Language::En);
    screens(&game, |lang, screen| {
        let rifle = screen
            .lines()
            .find(|row| row.contains(lang.text("소총", "Rifles")))
            .unwrap();
        assert!(
            rifle.contains(lang.text("10    최고 레벨", "10    Max level")),
            "{screen}"
        );
    });
    game.key('j').unwrap();
    screens(&game, |lang, screen| {
        assert!(!screen.contains(lang.text("회피", "Dodging")), "{screen}");
        assert!(screen.contains("2–"), "{screen}");
    });
    game.key(']').unwrap();
    screens(&game, |_, screen| {
        for id in ["ASTHMA", "MYOPIC", "PROF_MILITARY"] {
            assert!(screen.contains(id), "{screen}");
        }
    });
    game.key('s').unwrap();
    screens(&game, |_, screen| {
        assert!(
            !screen.contains("ASTHMA") && screen.contains("MYOPIC"),
            "{screen}"
        );
    });
    game.key('[').unwrap();
    assert_eq!(frame(&game, Language::En), first);
    assert!(game.commands().is_empty());
}

/// A profession can provide a tool with explicit fuel. The selected
/// lighter should display its actual remaining uses and capacity.
#[test]
fn profession_tools_show_their_real_charges() {
    let (data, maps) = populated_catalog();
    let options = CharacterOptions::default();
    let start = Start {
        campaign: true,
        character: Some(&options),
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    let world = &game.mission.world;
    let lighter = world
        .instances()
        .find(|it| world.item_id(it.kind) == "lighter")
        .unwrap();
    let list = if lighter.position.is_some() { ',' } else { ';' };
    game.replay(&format!("{list}/lighter.")).unwrap();
    screens(&game, |lang, screen| {
        let row = screen.lines().find(|line| line.contains("25/25")).unwrap();
        assert!(row.contains(lang.text("라이터", "lighter")), "{screen}");
    });
}

/// Throwing a grenade earns eight practice points. Report the new total
/// and skill progress even while the character is watching its fuse.
#[test]
fn paid_actions_update_the_experience_and_skill_rows() {
    let mut game = campaign(Some("glock_19"));
    game.replay(";/grenade.@ddddd.%").unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("누적 경험치 8", "Total XP 8")),
            "{screen}"
        );
    });
    game.key(']').unwrap();
    screens(&game, |lang, screen| {
        let skill = screen
            .lines()
            .find(|row| row.contains(lang.text("투척", "Throwing")))
            .unwrap();
        assert!(skill.contains("8/100"), "{screen}");
    });
}

/// Opening the sheet with a live grenade retains the warning. Paging
/// must not silently run down its fuse or discard the last action.
#[test]
fn character_sheet_keeps_the_active_fuse_visible() {
    let mut game = campaign(Some("glock_19"));
    game.replay(";/grenade.@ddddd.").unwrap();
    let moves = game.mission.world.elapsed_moves();
    let actions = game.commands().to_owned();
    for key in ['%', ']', ']'] {
        game.key(key).unwrap();
        screens(&game, |lang, screen| {
            assert!(
                screen.contains(lang.text("^ 폭발까지", "^ Blast in")),
                "{screen}"
            );
        });
    }
    assert_eq!(game.mission.world.elapsed_moves(), moves);
    assert_eq!(game.commands(), actions);
}

/// A pre-character campaign retains its lamp but has no character sheet
/// in its rules. Do not advertise a key that the controller would reject.
#[test]
fn older_campaigns_keep_the_previous_bindings() {
    let (data, maps) = populated_catalog();
    let start = Start {
        campaign: true,
        campaign_rules: CampaignRules::Senses,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    screens(&game, |lang, screen| {
        assert!(screen.contains("[^]"), "{screen}");
        assert!(!screen.contains(lang.text("% 인물", "% bio")), "{screen}");
    });
    assert!(game.key('%').is_err());
}

/// A BN survivor can be stronger than any new character. Every screen with the
/// four abilities shows the imported numbers in both languages, also when all
/// of them need three digits, and a checkpoint in the middle keeps them.
#[test]
fn an_imported_survivor_shows_abilities_above_twenty() {
    for [strength, dexterity, intelligence, perception] in [[30, 45, 28, 35], [100; 4]] {
        let (data, maps) = populated_catalog();
        let raw = serde_json::json!({"turn":43200, "player":{
            "name":"Lin", "str_max":strength, "dex_max":dexterity, "int_max":intelligence,
            "per_max":perception, "stamina":8000,
        }});
        let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
        let mut game = imported_campaign(save, Start::default());
        game.key('.').unwrap();
        let bytes = crate::checkpoint::encode(data, &game).unwrap();
        let mut resumed = crate::checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
        for game in [&mut game, &mut resumed] {
            game.key('.').unwrap();
            game.key('i').unwrap();
            screens(game, |lang, screen| {
                let row = lang.text("힘 {}   민첩 {}", "STR {}   DEX {}");
                let row = row.replacen("{}", &strength.to_string(), 1).replacen(
                    "{}",
                    &dexterity.to_string(),
                    1,
                );
                assert!(screen.contains(&row), "{screen}");
            });
            game.key('i').unwrap();
            game.key('%').unwrap();
            screens(game, |lang, screen| {
                let row = match lang {
                    Language::Ko => format!(
                        "힘 {strength}   민첩 {dexterity}   지능 {intelligence}   지각 {perception}"
                    ),
                    Language::En => format!(
                        "STR {strength}   DEX {dexterity}   INT {intelligence}   PER {perception}"
                    ),
                };
                assert!(screen.contains(&row), "{screen}");
            });
        }
        assert_eq!(
            crate::checkpoint::encode(data, &resumed).unwrap(),
            crate::checkpoint::encode(data, &game).unwrap()
        );
    }
}
