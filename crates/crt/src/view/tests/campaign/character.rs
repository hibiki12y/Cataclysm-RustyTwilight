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
            ("의욕", "Morale"),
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
            ("직업   Military Rifleman", "Profession   Military Rifleman"),
            ("시나리오   Evacuee", "Scenario   Evacuee"),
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
        for name in ["Asthmatic", "Near-Sighted", "Military Remnant"] {
            assert!(screen.contains(name), "{screen}");
        }
    });
    game.key('s').unwrap();
    screens(&game, |_, screen| {
        assert!(
            !screen.contains("Asthmatic") && screen.contains("Near-Sighted"),
            "{screen}"
        );
    });
    game.key('[').unwrap();
    assert_eq!(frame(&game, Language::En), first);
    assert!(game.commands().is_empty());
}

/// Open the sheet for a dressed evacuee with purchased skills and opposite
/// traits. Both clients must show the combat values alongside training in
/// either language without spending a move.
#[test]
fn character_sheet_shows_combat_ratings_and_trait_colors() {
    use crate::{client::status::Status, view::snapshot::Snapshot};

    let (data, maps) = populated_catalog();
    let options = CharacterOptions {
        map_start: true,
        freeform: true,
        stats: Attributes {
            dexterity: 11,
            ..Default::default()
        },
        traits: vec!["ASTHMA".into(), "DEFT".into()],
        skills: [("dodge".into(), 3), ("unarmed".into(), 2)].into(),
        ..Default::default()
    };
    let start = Start {
        campaign: true,
        scenario_world: true,
        frontier_spawns: Some(false),
        character: Some(&options),
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    game.replay("%]").unwrap();
    screens(&game, |lang, screen| {
        for (id, value) in [("dodge", "3.8/3"), ("unarmed", "2/2")] {
            let row = screen
                .lines()
                .find(|row| row.contains(lang.skill(id)))
                .unwrap();
            assert!(row.contains(value), "{screen}");
            assert!(row.contains(&format!(
                "0/{}",
                game.mission.training().unwrap().required(id)
            )));
        }
    });
    game.key(']').unwrap();
    for language in [Language::Ko, Language::En] {
        let view = View {
            language,
            color: true,
        };
        let screen = view.frame(&game, MIN_COLS, MIN_ROWS);
        let sheet = Snapshot::new(&game, Status::default(), language)
            .character_sheet
            .unwrap();
        let json = serde_json::to_value(&sheet).unwrap();
        for (id, level, rating) in [("dodge", 3, "3.8"), ("unarmed", 2, "2")] {
            let skill = json["skills"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["name"] == language.skill(id))
                .unwrap();
            assert_eq!(skill["level"], level);
            assert_eq!(skill["rating"], rating);
        }
        for (id, fg) in [("ASTHMA", 9), ("DEFT", 10)] {
            let name = language.mutation_name(data, id);
            assert!(
                screen.contains(&view.paint(fg, format!("  • {name}"))),
                "{screen:?}"
            );
            let index = sheet.traits.iter().position(|t| t == name).unwrap();
            assert_eq!(json["trait_colors"][index], fg);
            assert!(!sheet.notes.traits[index].is_empty());
        }
    }
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert!(game.commands().is_empty());
}

/// Use shipped mutations whose point costs alone would give the wrong BN
/// color, including a positive threshold and opposite mixed traits.
#[test]
fn character_sheet_special_traits_override_point_colors() {
    let (data, _) = populated_catalog();
    for (id, color) in [
        ("PROF_FOODP", 15),
        ("THRESH_LIZARD", 15),
        ("DEBUG_NIGHTVISION", 14),
        ("THICK_SCALES", 13),
        ("HOOVES", 13),
        ("SKIN_LIGHT", 11),
    ] {
        assert!(data.mutation(id).is_some(), "{id}");
        assert_eq!(crate::view::character::trait_color(data, id), color, "{id}");
    }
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
    arm(&mut game, "grenade");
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
    arm(&mut game, "grenade");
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
                let row = if lang.korean() {
                    format!(
                        "힘 {strength}   민첩 {dexterity}   지능 {intelligence}   지각 {perception}"
                    )
                } else {
                    format!(
                        "STR {strength}   DEX {dexterity}   INT {intelligence}   PER {perception}"
                    )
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

/// Import a mood with every sort of entry: about a meal, from an effect and
/// without a subject. The first page lists the causes with the strongest
/// ones first, also on the smallest screen. An older game keeps its page.
#[test]
fn overview_lists_the_causes_of_the_mood() {
    let (data, maps) = populated_catalog();
    let row = |kind: &str, item: Option<&str>, bonus: i32, age: u32| {
        let subtype = match item {
            Some(id) => serde_json::json!({"subtype_type":"by_item","item_type":id}),
            None => serde_json::json!({"subtype_type":"single"}),
        };
        serde_json::json!({"type":kind,"subtype":subtype,"bonus":bonus,
            "duration":43200,"decay_start":21600,"age":age})
    };
    let build = |morale: serde_json::Value| {
        let raw = serde_json::json!({"turn":43200,"player":{
            "name":"Lin","str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,
            "traits":["OPTIMISTIC"],"worn":[{"typeid":"backpack"}],"morale":morale,
            "effects":{"drunk":{"12":{"eff_type":"drunk","bp":"num_bp","duration":15000,"intensity":3}}}
        }});
        let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
        imported_campaign(save, Start::default())
    };
    let mut rows = vec![
        row("morale_food_bad", Some("fungicide"), -15, 0),
        row("morale_food_good", Some("cookies"), 12, 0),
        row("morale_killed_innocent", None, -100, 0),
        row("morale_haircut", None, 1, 43140),
    ];
    let mut game = build(serde_json::json!(rows));
    game.key('%').unwrap();
    screens(&game, |lang, screen| {
        let causes: Vec<_> = [
            ("-80 무고한 사람을 죽임", "-80 Killed Innocent"),
            ("+30 술에 취함", "+30 Drunk"),
            ("+14 cookie 즐김", "+14 Enjoyed cookie"),
            ("-12 fungicide 맛없음", "-12 Disliked fungicide"),
            ("+10 낙천적", "+10 Optimist"),
        ]
        .into_iter()
        .map(|(ko, en)| {
            let at = screen.find(lang.text(ko, en));
            at.unwrap_or_else(|| panic!("{ko}\n{screen}"))
        })
        .collect();
        assert!(causes.windows(2).all(|pair| pair[0] < pair[1]), "{screen}");
        // An entry that has faded to nothing explains nothing.
        assert!(
            !screen.contains(lang.text("머리를 자름", "Haircut")),
            "{screen}"
        );
        for (ko, en) in [
            ("의욕 -", "Morale -"),
            ("누적 경험치 0", "Total XP 0"),
            ("시나리오 지점", "Scenario site"),
            ("알고 있는 책", "Known books"),
            ("% / Esc 닫기", "% / Esc back"),
        ] {
            assert!(screen.contains(lang.text(ko, en)), "{screen}");
        }
    });
    // More causes than places leave the weakest ones out and say so.
    let many = [
        "chat", "music", "honey", "game", "shower", "bath", "support", "photos", "wet", "cold",
        "hot", "comfy", "scream", "shave", "butcher", "funeral", "failure",
    ];
    for kind in many {
        rows.push(row(&format!("morale_{kind}"), None, 3, 0));
    }
    let mut game = build(serde_json::json!(rows));
    game.key('%').unwrap();
    // A long English name takes a whole row, so fewer causes have a place.
    for (language, cols, rows, more) in [
        (Language::Ko, MIN_COLS, MIN_ROWS, 13),
        (Language::En, MIN_COLS, MIN_ROWS, 15),
        (Language::Ko, 80, 24, 7),
        (Language::En, 80, 24, 8),
    ] {
        let end = language.text("개", " more");
        let screen = sized_frame(&game, language, cols, rows);
        let text = format!("{} {more}{end}", language.text("외", "and"));
        assert!(
            screen.contains(&text),
            "{language:?} {cols} {text}\n{screen}"
        );
        assert!(screen.contains(language.text("% / Esc 닫기", "% / Esc back")));
    }
    // The smallest screen scrolls to the causes that had no place, and the
    // simulation and the replay stay as they were.
    let turns = game.mission.world.elapsed_moves();
    let sizes = [(MIN_COLS, MIN_ROWS), (80, 24)];
    for _ in 0..30 {
        game.key('s').unwrap();
    }
    for (language, weakest) in [(Language::Ko, "면도함"), (Language::En, "Freshly Shaven")] {
        for (cols, rows) in sizes {
            let screen = sized_frame(&game, language, cols, rows);
            assert!(screen.contains("19–22/22  W/S"), "{screen}");
            assert!(screen.contains(weakest), "{screen}");
        }
    }
    // Every step back up changes the page, on each screen and in each
    // language, and no name loses its end on the way.
    for _ in 0..18 {
        let shown = |game: &Session| {
            [Language::Ko, Language::En]
                .map(|language| sizes.map(|(cols, rows)| sized_frame(game, language, cols, rows)))
        };
        let before = shown(&game);
        game.key('w').unwrap();
        for (old, new) in before.iter().flatten().zip(shown(&game).iter().flatten()) {
            assert_ne!(old, new);
            assert!(!new.contains('…'), "{new}");
        }
    }
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), turns);
    // A saved game shows the same page, and one of wave 1 has no causes.
    let bytes = crate::checkpoint::encode(data, &game).unwrap();
    let copy = crate::checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(frame(&copy, Language::En), frame(&game, Language::En));
    let mut old = Session::new(
        Start {
            campaign: true,
            campaign_rules: CampaignRules::Wave(crt_core::Wave::of_release("0.208.0").unwrap()),
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    old.mission.world.adjust_morale(5);
    old.key('%').unwrap();
    screens(&old, |lang, screen| {
        assert!(
            screen.contains(lang.text("의욕 +5", "Morale +5")),
            "{screen}"
        );
        assert!(
            !screen.contains(lang.text("최근에 겪은 일", "Recent events")),
            "{screen}"
        );
    });
}

/// A few causes get a whole row each when they need it, so that the words
/// about a long item name stay. With more causes than that, the name of the
/// item is cut and not the words. A meal or a book without its item, which
/// only an unusual save has, is named "something" instead of a raw `%s`.
#[test]
fn causes_of_the_mood_keep_their_words() {
    let (data, _) = populated_catalog();
    let build = |rows: Vec<serde_json::Value>| {
        let raw = serde_json::json!({"turn":43200,"player":{
            "name":"Lin","str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,
            "morale":rows
        }});
        let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
        let mut game = imported_campaign(save, Start::default());
        game.key('%').unwrap();
        game
    };
    let row = |kind: &str, item: Option<&str>, bonus: i32| {
        let subtype = match item {
            Some(id) => serde_json::json!({"subtype_type":"by_item","item_type":id}),
            None => serde_json::json!({"subtype_type":"single"}),
        };
        serde_json::json!({"type":kind,"subtype":subtype,"bonus":bonus,
            "duration":43200,"decay_start":21600,"age":0})
    };
    let book = row("morale_book", Some("textbook_firstaid"), -20);
    let lost = row("morale_book", None, 9);
    let name = |lang: Language| {
        let kind = data
            .item_kind("textbook_firstaid")
            .expect("a book of the data");
        let view = View {
            language: lang,
            color: false,
        };
        let game = build(Vec::new());
        view.item(&game.mission, kind).1.to_owned()
    };

    let few = build(vec![book.clone(), lost]);
    screens(&few, |lang, screen| {
        let read = lang
            .text(
                format!("{} 읽음", name(lang)).as_str(),
                format!("Read {}", name(lang)).as_str(),
            )
            .to_owned();
        assert!(screen.contains(&read), "{read}\n{screen}");
        assert!(
            screen.contains(lang.text("무언가 읽음", "Read something")),
            "{screen}"
        );
        assert!(!screen.contains("%s"), "{screen}");
    });

    let mut rows = vec![book];
    let others = [
        "chat", "music", "honey", "game", "shower", "bath", "support", "photos", "wet",
    ];
    rows.extend(others.map(|kind| row(&format!("morale_{kind}"), None, 3)));
    let many = build(rows);
    for (language, words) in [(Language::Ko, "… 읽음"), (Language::En, "-20 Read ")] {
        let screen = sized_frame(&many, language, MIN_COLS, MIN_ROWS);
        assert!(screen.contains(words), "{screen}");
    }
}

/// Every type of the game data has a Korean text. It keeps the place of the
/// item exactly where the English one has it.
#[test]
fn all_morale_types_have_a_korean_text() {
    let (data, _) = populated_catalog();
    for (id, kind) in data.morale_types() {
        let korean = Language::Ko.morale(id, data);
        assert_ne!(korean, kind.text, "{id}");
        assert_eq!(korean.contains("%s"), kind.text.contains("%s"), "{id}");
        assert_eq!(Language::En.morale(id, data), kind.text);
    }
}

/// What: a new game counts days_since_cataclysm as BN's start_calendar does.
/// A scenario with a season flag starts the cataclysm in spring and the
/// survivor seasons later, all others start both on day 15. Why: residents say
/// other things after a month or a season. How: start both kinds of scenario
/// and let the default one run past midnight.
#[test]
fn a_new_game_counts_days_from_the_start_of_its_cataclysm() {
    let (data, maps) = crate::client::tests::checkout();
    let start = |scenario: &str| {
        let character = CharacterOptions {
            scenario: scenario.into(),
            location: Some("sloc_shelter".into()),
            ..Default::default()
        };
        let start = Start {
            campaign: true,
            seed: Some(42),
            character: Some(&character),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        };
        start.build(data, Some(maps)).unwrap()
    };
    // Winter is the fourth season of 30 days.
    let winter = start("ambushed");
    assert_eq!(winter.world.days_since_cataclysm(), Some(90));
    let mut default = start("evacuee");
    assert_eq!(default.world.days_since_cataclysm(), Some(0));
    // The game starts at eight o'clock.
    default.world.advance_time(16 * 3600 * 100).unwrap();
    assert_eq!(default.world.days_since_cataclysm(), Some(1));
}

/// What: effective modified STR/DEX/INT/PER (with base stats in `*_base` when
/// different) appear across Web HUD snapshot, Web character sheet, derived
/// sheet notes, terminal `%`, and terminal `I` under Tweaker withdrawal and
/// timed drug/adrenaline modifiers.
/// Why: issue #180 — reading raw `profile.stats` / `world.survivor()` left HUD,
/// sheet, derived notes, and inventory header showing base 8 even when
/// withdrawal or effects changed effective stats.
/// How: advance an `evacuee`/`tweaker` scenario 2 hours (`~3~3`) into
/// amphetamine withdrawal (`-1 STR, -1 INT`), then apply `adrenaline`
/// (`+2 STR, +2 DEX, -8 INT, +1 PER`), asserting `Snapshot`, `sheet_notes`, and
/// terminal frames in KO/EN at `56×21` and `80×24`.
#[test]
fn tweaker_withdrawal_and_adrenaline_show_effective_stats_and_notes() {
    use crate::{
        client::status::Status,
        view::snapshot::{Snapshot, StatBlock},
    };
    let (data, maps) = crate::client::tests::checkout();

    // 1) Tweaker 2 hours into amphetamine withdrawal (-1 STR, -1 INT).
    let tweaker_opts = CharacterOptions {
        scenario: "evacuee".into(),
        profession: "tweaker".into(),
        map_start: true,
        freeform: true,
        ..Default::default()
    };
    let mut tweaker = Session::new(
        Start {
            campaign: true,
            scenario_world: true,
            frontier_spawns: Some(false),
            seed: Some(42),
            character: Some(&tweaker_opts),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    tweaker.replay("~3~3").unwrap();
    let expected_withdrawal = StatBlock {
        strength: 7,
        dexterity: 8,
        intelligence: 7,
        perception: 8,
        strength_base: Some(8),
        dexterity_base: None,
        intelligence_base: Some(8),
        perception_base: None,
    };
    let hud_snap = Snapshot::new(&tweaker, Status::default(), Language::En);
    assert_eq!(hud_snap.hud.stats, Some(expected_withdrawal));

    tweaker.key('%').unwrap();
    let sheet_snap = Snapshot::new(&tweaker, Status::default(), Language::En);
    let sheet = sheet_snap
        .character_sheet
        .as_ref()
        .expect("character sheet in Mode::Character");
    assert_eq!(sheet.stats, expected_withdrawal);
    // Derived notes reflect effective STR 7 (5.2 melee dmg, 41.0 kg) and INT 7 (+7% craft).
    assert!(
        sheet.notes.stats[0]
            .rows
            .iter()
            .any(|(k, v)| *k == "Carry weight (kg)" && v == "41.0"),
        "{:?}",
        sheet.notes.stats[0]
    );
    assert!(
        sheet.notes.stats[0]
            .rows
            .iter()
            .any(|(k, v)| *k == "Melee damage" && v == "5.2"),
        "{:?}",
        sheet.notes.stats[0]
    );
    assert!(
        sheet.notes.stats[2]
            .rows
            .iter()
            .any(|(k, v)| *k == "Crafting bonus" && v == "+7%"),
        "{:?}",
        sheet.notes.stats[2]
    );
    for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
        for language in [Language::Ko, Language::En] {
            let screen = sized_frame(&tweaker, language, cols, rows);
            assert!(
                screen.contains(language.text(
                    "힘 7(8)   민첩 8   지능 7(8)   지각 8",
                    "STR 7(8)   DEX 8   INT 7(8)   PER 8",
                )),
                "{language:?} {cols}x{rows}\n{screen}"
            );
        }
    }
    tweaker.key('%').unwrap();
    tweaker.key('i').unwrap();
    for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
        for language in [Language::Ko, Language::En] {
            let screen = sized_frame(&tweaker, language, cols, rows);
            assert!(
                screen.contains(language.text("힘 7(8)", "STR 7(8)")),
                "{language:?} {cols}x{rows}\n{screen}"
            );
            assert!(screen.contains("41000 g"), "{screen}");
        }
    }
    tweaker.key('i').unwrap();

    // 2) Apply `adrenaline` (+2 STR, +2 DEX, -8 INT, +1 PER) on top of
    // withdrawal (effective STR 9, DEX 10, INT 1, PER 9 vs base 8) and verify
    // all four derived sheet notes (melee damage, ranged penalty, crafting
    // bonus, night vision range / trap detection).
    tweaker
        .mission
        .world
        .take_dose(crt_core::Dose {
            id: "adrenaline",
            part: None,
            seconds: 300,
            intensity: 1,
        })
        .unwrap();
    tweaker.key('%').unwrap();
    let expected_adrenaline = StatBlock {
        strength: 9,
        dexterity: 10,
        intelligence: 1,
        perception: 9,
        strength_base: Some(8),
        dexterity_base: Some(8),
        intelligence_base: Some(8),
        perception_base: Some(8),
    };
    let snap = Snapshot::new(&tweaker, Status::default(), Language::En);
    assert_eq!(snap.hud.stats, Some(expected_adrenaline));
    let sheet = snap.character_sheet.as_ref().unwrap();
    assert_eq!(sheet.stats, expected_adrenaline);
    assert!(
        sheet.notes.stats[0]
            .rows
            .iter()
            .any(|(k, v)| *k == "Melee damage" && v == "6.8"),
        "{:?}",
        sheet.notes.stats[0]
    );
    assert!(
        sheet.notes.stats[1]
            .rows
            .iter()
            .any(|(k, v)| *k == "Ranged penalty" && v == "-5"),
        "{:?}",
        sheet.notes.stats[1]
    );
    assert!(
        sheet.notes.stats[2]
            .rows
            .iter()
            .any(|(k, v)| *k == "Crafting bonus" && v == "+1%"),
        "{:?}",
        sheet.notes.stats[2]
    );
    assert!(
        sheet.notes.stats[3]
            .rows
            .iter()
            .any(|(k, v)| *k == "Base night vision range" && v == "2.0"),
        "{:?}",
        sheet.notes.stats[3]
    );
    assert!(
        sheet.notes.stats[3]
            .rows
            .iter()
            .any(|(k, v)| *k == "Trap detection level" && v == "9"),
        "{:?}",
        sheet.notes.stats[3]
    );
    for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
        for language in [Language::Ko, Language::En] {
            let screen = sized_frame(&tweaker, language, cols, rows);
            assert!(
                screen.contains(language.text(
                    "힘 9(8)   민첩 10(8)   지능 1(8)   지각 9(8)",
                    "STR 9(8)   DEX 10(8)   INT 1(8)   PER 9(8)",
                )),
                "{language:?} {cols}x{rows}\n{screen}"
            );
        }
    }
    tweaker.key('%').unwrap();
    tweaker.key('i').unwrap();
    for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
        for language in [Language::Ko, Language::En] {
            let screen = sized_frame(&tweaker, language, cols, rows);
            assert!(
                screen.contains(language.text("힘 9(8)", "STR 9(8)")),
                "{language:?} {cols}x{rows}\n{screen}"
            );
            assert!(
                screen.contains(language.text("민첩 10(8)", "DEX 10(8)")),
                "{language:?} {cols}x{rows}\n{screen}"
            );
        }
    }
}

/// What: passive stat-boosting bionics, active toggled `bio_hydraulics`, and
/// stat mutations raise effective STR/DEX/INT/PER above base 8 in HUD snapshot,
/// character sheet, terminal `%`, and terminal `I`.
/// Why: issue #180 — confirms increased effective stats populate `*_base` and
/// reflect active bionic toggles dynamically.
/// How: import a BN save with `bio_str_enhancer`, `bio_dex_enhancer`,
/// `bio_int_enhancer`, `bio_eye_enhancer`, `bio_hydraulics`, `bio_power_storage`,
/// and `STR_UP`/`DEX_UP`/`INT_UP`/`PER_UP`, then toggle `bio_hydraulics` on/off.
/// The mutations belong to the base (`avatar::get_str_base`), the bionics do not,
/// so the same survivor without bionics must show no second number.
#[test]
fn bionic_and_mutation_boosts_show_effective_stats_vs_base() {
    use crate::{
        client::status::Status,
        view::snapshot::{Snapshot, StatBlock},
    };

    let (data, _) = populated_catalog();
    let raw = serde_json::json!({
        "turn": 43200,
        "player": {
            "name": "Cyborg",
            "str_max": 8,
            "dex_max": 8,
            "int_max": 8,
            "per_max": 8,
            "stamina": 10000,
            "power_level": "100 kJ",
            "traits": ["STR_UP", "DEX_UP", "INT_UP", "PER_UP"],
            "my_bionics": [
                {"id": "bio_power_storage"},
                {"id": "bio_str_enhancer"},
                {"id": "bio_dex_enhancer"},
                {"id": "bio_int_enhancer"},
                {"id": "bio_eye_enhancer"},
                {"id": "bio_hydraulics"}
            ]
        }
    });
    let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
    let mut game = imported_campaign(save, Start::default());
    let expected_passive = StatBlock {
        strength: 11,
        dexterity: 11,
        intelligence: 11,
        perception: 11,
        strength_base: Some(9),
        dexterity_base: Some(9),
        intelligence_base: Some(9),
        perception_base: Some(9),
    };
    let snap = Snapshot::new(&game, Status::default(), Language::En);
    assert_eq!(snap.hud.stats, Some(expected_passive));

    // Toggle Hydraulic Muscles (+20 STR) on: effective STR becomes 31 vs base 9.
    game.mission
        .world
        .set_bionic("bio_hydraulics", true)
        .unwrap();
    let expected_active = StatBlock {
        strength: 31,
        ..expected_passive
    };
    game.key('%').unwrap();
    let active_snap = Snapshot::new(&game, Status::default(), Language::En);
    assert_eq!(active_snap.hud.stats, Some(expected_active));
    assert_eq!(
        active_snap.character_sheet.as_ref().unwrap().stats,
        expected_active
    );
    for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
        for language in [Language::Ko, Language::En] {
            let screen = sized_frame(&game, language, cols, rows);
            assert!(
                screen.contains(language.text(
                    "힘 31(9)   민첩 11(9)   지능 11(9)   지각 11(9)",
                    "STR 31(9)   DEX 11(9)   INT 11(9)   PER 11(9)",
                )),
                "{language:?} {cols}x{rows}\n{screen}"
            );
        }
    }
    game.key('%').unwrap();
    game.key('i').unwrap();
    for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
        for language in [Language::Ko, Language::En] {
            let screen = sized_frame(&game, language, cols, rows);
            assert!(
                screen.contains(language.text("힘 31(9)", "STR 31(9)")),
                "{language:?} {cols}x{rows}\n{screen}"
            );
            assert!(
                screen.contains(language.text("민첩 11(9)", "DEX 11(9)")),
                "{language:?} {cols}x{rows}\n{screen}"
            );
        }
    }
    game.key('i').unwrap();

    // Toggle Hydraulic Muscles off: effective STR returns to 11 vs base 9.
    game.mission
        .world
        .set_bionic("bio_hydraulics", false)
        .unwrap();
    assert_eq!(
        Snapshot::new(&game, Status::default(), Language::En)
            .hud
            .stats,
        Some(expected_passive)
    );

    // The mutations alone last, so BN shows a neutral 9 and no "9 (8)".
    let mut raw = raw;
    raw["player"]["my_bionics"] = serde_json::json!([]);
    raw["player"]["power_level"] = "0 kJ".into();
    let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
    let mut game = imported_campaign(save, Start::default());
    let stats = Snapshot::new(&game, Status::default(), Language::En)
        .hud
        .stats;
    let lasting = StatBlock {
        strength: 9,
        dexterity: 9,
        intelligence: 9,
        perception: 9,
        strength_base: None,
        dexterity_base: None,
        intelligence_base: None,
        perception_base: None,
    };
    assert_eq!(stats, Some(lasting));
    game.key('%').unwrap();
    let screen = sized_frame(&game, Language::En, 80, 24);
    assert!(screen.contains("STR 9   DEX 9   INT 9   PER 9"), "{screen}");
    game.key('%').unwrap();
    game.key('i').unwrap();
    let screen = sized_frame(&game, Language::En, 80, 24);
    assert!(screen.contains("STR 9 "), "{screen}");
}

/// What: earned `STATS_THROUGH_KILLS` points appear on the character sheet and
/// can be spent with keys `1..=4` (STR/DEX/INT/PER) without spending time, and
/// the choice replays deterministically. Why: `World::upgrade_stat` previously
/// had zero UI callers (#257). How: enable stat growth on a shelter session,
/// grant 400 kill XP, open `%`, assert snapshot/action/screen cues, press `1`,
/// and replay into a fresh session.
#[test]
fn stats_through_kills_points_can_be_spent_and_replayed() {
    let mut game = crate::client::tests::shelter();
    game.mission.world.enable_stat_growth(None).unwrap();
    game.mission.world.add_stat_growth_xp(400);
    let initial = game.mission.clone();
    let before = game.mission.world.elapsed_moves();
    game.key('%').unwrap();
    assert!(game.can_upgrade_stat_slot());
    let snap = crate::view::snapshot::Snapshot::new(
        &game,
        crate::client::status::Status::default(),
        Language::En,
    );
    assert_eq!(snap.character_sheet.as_ref().unwrap().stat_points, Some(1));
    let keys: Vec<_> = Language::En
        .choices(&game)
        .into_iter()
        .filter_map(|item| item.key)
        .collect();
    for k in ['1', '2', '3', '4'] {
        assert!(keys.contains(&k), "missing {k} in {keys:?}");
    }
    let en = sized_frame(&game, Language::En, 80, 24);
    assert!(
        en.contains("Upgrade points 1: 1 STR  2 DEX  3 INT  4 PER"),
        "{en}"
    );
    let ko = sized_frame(&game, Language::Ko, 80, 24);
    assert!(
        ko.contains("능력치 강화 1점: 1 근력  2 민첩성  3 지능  4 지각"),
        "{ko}"
    );
    game.key('1').unwrap();
    game.key('%').unwrap();
    assert_eq!(game.mission.world.free_stat_points(), 0);
    assert_eq!(
        game.mission
            .world
            .stat_growth_bonus(crt_core::character::GrowableStat::Strength),
        1
    );
    assert_eq!(game.mission.world.elapsed_moves(), before);
    let mut replay = Session::new(initial);
    replay.replay(game.commands()).unwrap();
    assert_eq!(
        replay
            .mission
            .world
            .stat_growth_bonus(crt_core::character::GrowableStat::Strength),
        1
    );
    assert_eq!(replay.mission.world.free_stat_points(), 0);
}

/// What: `sheet_notes::sites` reports BN's convergence/target warmth instead
/// of the current equilibrium temperature (`entry.centi_c == 3700` -> `0`) (#211).
/// Why: newly spawned survivors in an evac shelter showed `( 0)` on every limb
/// in `+` Sort Armor and `@` Character sheet until body temperature drifted.
/// How: start an evac shelter campaign and compare `sheet_notes::sites` warmth
/// against `World::target_temperatures` while current `centi_c` is still `3700`.
#[test]
fn sheet_notes_warmth_uses_target_convergence_temperature() {
    let (data, maps) = crate::client::tests::checkout();
    let opts = CharacterOptions {
        scenario: "evacuee".into(),
        profession: "unemployed".into(),
        map_start: true,
        freeform: true,
        ..Default::default()
    };
    let game = Session::new(
        Start {
            campaign: true,
            scenario_world: true,
            frontier_spawns: Some(false),
            seed: Some(42),
            character: Some(&opts),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    let world = &game.mission.world;
    let parts = world.exposure().and_then(|e| e.parts.as_ref()).unwrap();
    let targets = world.target_temperatures().expect("target temperatures");
    let head_idx = parts
        .iter()
        .position(|p| p.part == crt_core::ThermalPart::Head)
        .unwrap();
    assert_eq!(parts[head_idx].centi_c, 3700);
    let expected_head = (targets[head_idx] - 3700) / 10;
    assert_ne!(expected_head, 0);
    let rows = crate::view::sheet_notes::sites(world);
    let head = rows
        .iter()
        .find(|r| r.site == crt_core::BodySite::Head)
        .unwrap();
    assert_eq!(head.warmth, Some(expected_head));
}
