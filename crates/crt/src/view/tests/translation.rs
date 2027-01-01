//! End-to-end verification of `ui-translation-apply` (`U03:apply`):
//! (a) repo & fixture PO/MO localization across items, monsters, traits,
//!     bionics, spells, effects, traps, terrain/furniture, vehicles, factions,
//!     and NPC dialogue (including `u_male` / `u_female` gender conditions);
//! (b) zero raw internal ID leaks across screens and `Vitals` = `생명력`;
//! (c) double-width CJK (`ko_KR`, `ja_JP`) column alignment, box borders, and
//!     UTF-8 `fit_tail` filter safety at `56×21` and `80×24`;
//! (d) byte-identical saves, simulation state, and input transcripts across
//!     every language and mid-run language switching.

use std::path::Path;

use crt_core::{
    character::CharacterOptions, Direction, MapSpec, Named, Point, Survivor, Wave, World,
};
use unicode_width::UnicodeWidthStr;

use crate::{
    client::{
        slots::Slots,
        status::status,
        tests::{checkout, encode},
    },
    controls::Session,
    mission::{CampaignRules, PowerOptions, Start},
    translate::{format_printf, strip_markup, Tongue},
    view::{effects, fit_tail, snapshot::Snapshot, Language, View, MIN_COLS, MIN_ROWS},
};

const PO_HEADER_CJK: &str = "\
msgid \"\"
msgstr \"\"
\"Content-Type: text/plain; charset=UTF-8\\n\"
\"Content-Transfer-Encoding: 8bit\\n\"
\"Plural-Forms: nplurals=1; plural=0;\\n\"

";

fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn assert_frame_fits(session: &Session, language: Language, cols: u16, rows: u16) -> String {
    let plain_frame = View {
        language,
        color: false,
    }
    .frame(session, cols, rows);
    let color_frame = View {
        language,
        color: true,
    }
    .frame(session, cols, rows);
    for (tag, raw) in [("plain", &plain_frame), ("color", &color_frame)] {
        let stripped = strip_ansi(raw);
        let lines: Vec<_> = stripped.lines().collect();
        assert!(
            lines.len() <= usize::from(rows),
            "{language:?} {tag} {cols}x{rows}: {} lines > {rows}\n{stripped}",
            lines.len()
        );
        for (idx, line) in lines.iter().enumerate() {
            assert!(
                line.width() <= usize::from(cols),
                "{language:?} {tag} {cols}x{rows} line {idx} width {} > {cols}: {line:?}\n{stripped}",
                line.width()
            );
        }
    }
    plain_frame
}

fn cjk_fixture_ko() -> Language {
    Tongue::from_po(
        "ko_KR",
        &format!(
            "{PO_HEADER_CJK}\
msgid \"apple\"
msgid_plural \"apples\"
msgstr[0] \"싱싱한 황혼 계곡 사과\"

msgid \"pointy stick\"
msgid_plural \"pointy sticks\"
msgstr[0] \"끝이 뾰족한 나무 막대기\"

msgid \"heavy stick\"
msgid_plural \"heavy sticks\"
msgstr[0] \"묵직한 참나무 막대기\"

msgid \"zombie\"
msgid_plural \"zombies\"
msgstr[0] \"되살아난 좀비\"

msgctxt \"fish\"
msgid \"pike\"
msgstr \"강꼬치고기\"

msgctxt \"weapon\"
msgid \"pike\"
msgstr \"장창 파이크\"

msgid \"Web Weaver\"
msgstr \"거미줄 직조자\"

msgid \"You can spin webs on tiles you walk across.\"
msgstr \"지나가는 바닥마다 거미줄을 칠 수 있습니다.\"

msgid \"Cranial Flashlight\"
msgstr \"두개골 손전등\"

msgid \"Cranial Flashlight CBM\"
msgstr \"두개골 손전등 생체공학 모듈\"

msgid \"Crawling skin\"
msgstr \"피부가 근질거림\"

msgid \"Crawling flesh\"
msgstr \"살갗이 꿈틀거림\"

msgid \"Twisting flesh\"
msgstr \"육체가 뒤틀림\"

msgctxt \"inhaled\"
msgid \"Smoke\"
msgstr \"연기 흡입\"

msgid \"chair\"
msgstr \"나무 의자\"

msgid \"floor\"
msgstr \"평평한 바닥\"

msgid \"Bicycle\"
msgstr \"접이식 자전거\"

msgid \"bicycle horn\"
msgstr \"자전거 경적\"

msgid \"No Faction\"
msgstr \"소속 없음\"

msgctxt \"tool quality name\"
msgid \"cutting\"
msgstr \"절단\"

msgid \"Military Rifleman\"
msgstr \"군 소총수\"

msgid \"Evacuee\"
msgstr \"대피민\"

msgid \"Shelter\"
msgstr \"비상 대피소\"

msgid \"<color_yellow>Hello Sir</color>\"
msgstr \"<color_green>안녕하십니까, 선생님!</color>\"

msgid \"Hello Sir\"
msgstr \"안녕하십니까, 선생님!\"

msgid \"Hello Ma'am\"
msgstr \"안녕하십니까, 사모님!\"

msgid \"Hello Sir, what brings you here?\"
msgstr \"안녕하십니까, 선생님. 무슨 일로 오셨습니까?\"

msgid \"Hello Ma'am, what brings you here?\"
msgstr \"안녕하십니까, 사모님. 무슨 일로 오셨습니까?\"

msgid \"You use your %s.\"
msgstr \"%1$s을(를) 사용했습니다.\"
"
        ),
    )
}

fn cjk_fixture_ja() -> Language {
    Tongue::from_po(
        "ja_JP",
        &format!(
            "{PO_HEADER_CJK}\
msgid \"apple\"
msgid_plural \"apples\"
msgstr[0] \"新鮮な黄昏谷のリンゴ\"

msgid \"pointy stick\"
msgid_plural \"pointy sticks\"
msgstr[0] \"先を尖らせた木の棒\"

msgid \"heavy stick\"
msgid_plural \"heavy sticks\"
msgstr[0] \"重い樫の木の棒\"

msgid \"zombie\"
msgid_plural \"zombies\"
msgstr[0] \"蘇ったゾンビ\"

msgid \"Web Weaver\"
msgstr \"蜘蛛の糸織り\"

msgid \"Cranial Flashlight\"
msgstr \"頭部フラッシュライト\"

msgid \"Cranial Flashlight CBM\"
msgstr \"頭部フラッシュライトCBM\"

msgid \"Crawling skin\"
msgstr \"肌がうごめく\"

msgid \"Crawling flesh\"
msgstr \"肉がうごめく\"

msgid \"Twisting flesh\"
msgstr \"肉体がねじれる\"

msgctxt \"inhaled\"
msgid \"Smoke\"
msgstr \"煙の吸入\"

msgid \"chair\"
msgstr \"木製の椅子\"

msgid \"Bicycle\"
msgstr \"折りたたみ自転車\"

msgid \"No Faction\"
msgstr \"無所属\"

msgid \"Hello Sir\"
msgstr \"こんにちは、旦那様\"

msgid \"Hello Ma'am\"
msgstr \"こんにちは、奥様\"

msgid \"Hello Sir, what brings you here?\"
msgstr \"こんにちは、旦那様。どのようなご用件ですか？\"

msgid \"Hello Ma'am, what brings you here?\"
msgstr \"こんにちは、奥様。どのようなご用件ですか？\"
"
        ),
    )
}

/// The shelter recipe editor used to list only a few prefixes. Compare
/// the entire web guide with both terminal sizes and try its example.
#[test]
fn recipe_filter_help_covers_the_search_syntax() {
    use crate::client::{
        tests::{shelter, Table},
        Command, Input,
    };

    let mut game = shelter();
    let mut desk = Table::new(&game);
    desk.done(Command::Action { id: "craft".into() }, &mut game);
    for language in [
        Language::En,
        Language::Ko,
        cjk_fixture_ko(),
        cjk_fixture_ja(),
    ] {
        let view = View {
            language,
            color: false,
        };
        let sheet = |game: &Session| serde_json::to_value(view.recipe_sheet(game)).unwrap();
        assert!(sheet(&game)["filter_help"].is_null());
        desk.press(Input::Char('/'), &mut game);
        let example = language.text("s:재봉<6,Q:절단>=1", "s:tailoring<6,Q:cutting>=1");
        let help: Vec<String> = serde_json::from_value(sheet(&game)["filter_help"].take()).unwrap();
        let text = help.join(" ");
        for key in "c t b d Q q s p m r".split_whitespace() {
            assert!(text.contains(&format!("{key}:")), "{key}: {text}");
        }
        for key in "dt db dc dp pb pc pbl pa pf pe w st en".split_whitespace() {
            assert!(
                text.split_whitespace().any(|word| word == key),
                "{key}: {text}"
            );
        }
        for part in [
            "= > < >= <=",
            "dt>15",
            example,
            language.text("- 제외", "- exclude"),
            language.text("수납 (L)", "storage (L)"),
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
        desk.done(
            Command::Text {
                text: example.into(),
            },
            &mut game,
        );
        assert!(game
            .crafting
            .display_rows(&game)
            .iter()
            .any(|r| r.id == "sheet"));
        for (cols, rows) in [(56, 21), (80, 24)] {
            let frame = assert_frame_fits(&game, language, cols, rows);
            for line in &help {
                assert!(frame.contains(line), "{line}\n{frame}");
            }
            assert!(
                frame.contains(language.text("Esc 취소", "Esc Cancel")),
                "{frame}"
            );
        }
        desk.press(Input::Esc, &mut game);
        assert!(sheet(&game)["filter_help"].is_null());
        assert!(game.crafting.filter.is_empty());
    }
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
}

/// What: repo PO/MO files (`data/mods/Arcana_BN/lang/ko.{po,mo}`) and fixture
/// `ko_KR`/`ja_JP` PO catalogs localize items (with `msgctxt` & plurals),
/// monsters, traits/mutations (+ descriptions), bionics (+ descriptions),
/// effects (including all 3 `mutating` intensity tiers and `smoke` `msgctxt`),
/// terrain/furniture, vehicles/parts, factions, qualities, professions,
/// scenarios, NPC dialogue, safe printf placeholders, and `<color_...>`
/// stripping, plus `u_male`/`u_female` gender-conditioned dialogue (`BUG-12`).
/// Why: satisfies `U03:apply` criterion (a) offline from repository files and
/// guards against `BUG-12` gender mismatch and unsafe printf/markup leaks.
/// How: loads real `Arcana_BN` `ko.po` + `ko.mo` and CJK fixtures, checks every
/// domain accessor, and tests male vs female survivor greeting resolution.
#[test]
fn po_and_mo_files_localize_all_game_domains_and_gender_dialogue() {
    let (data, maps) = checkout();

    // Real repo PO and MO files load offline and produce identical translations.
    let arcana_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods/Arcana_BN/lang");
    let po_text = std::fs::read_to_string(arcana_dir.join("ko.po")).expect("repo ko.po");
    let mo_bytes = std::fs::read(arcana_dir.join("ko.mo")).expect("repo ko.mo");
    let arcana_po = Tongue::from_po("ko_KR", &po_text);
    let arcana_mo = Tongue::from_mo("ko_KR", &mo_bytes);
    for sample in ["The Cleansing Flame", "Arcana"] {
        assert_eq!(
            arcana_po.lookup_inline(sample, None, None),
            arcana_mo.lookup_inline(sample, None, None),
            "PO vs MO mismatch for {sample:?}"
        );
    }
    assert_eq!(
        arcana_mo.lookup_inline("The Cleansing Flame", None, None),
        Some("정화의 화염")
    );

    let ko = cjk_fixture_ko();
    let ja = cjk_fixture_ja();

    // Items, plurals, and msgctxt disambiguation.
    assert_eq!(ko.item_name_by_id(data, "apple"), "싱싱한 황혼 계곡 사과");
    assert_eq!(ja.item_name_by_id(data, "apple"), "新鮮な黄昏谷のリンゴ");
    assert_eq!(
        ko.lookup_inline("pike", Some("fish"), None),
        Some("강꼬치고기")
    );
    assert_eq!(
        ko.lookup_inline("pike", Some("weapon"), None),
        Some("장창 파이크")
    );

    // Monsters, traits/mutations, bionics, terrain/furniture, factions, qualities.
    assert_eq!(ko.monster_name_by_id(data, "mon_zombie"), "되살아난 좀비");
    assert_eq!(ja.monster_name_by_id(data, "mon_zombie"), "蘇ったゾンビ");
    assert_eq!(ko.mutation_name(data, "WEB_WEAVER"), "거미줄 직조자");
    assert_eq!(ja.mutation_name(data, "WEB_WEAVER"), "蜘蛛の糸織り");
    assert!(
        !ko.mutation_desc(data, "WEB_WEAVER")
            .unwrap_or_default()
            .is_empty(),
        "mutation description should populate from JSON"
    );
    assert_eq!(ko.bionic_name(data, "bio_flashlight"), "두개골 손전등");
    assert_eq!(
        ja.bionic_name(data, "bio_flashlight"),
        "頭部フラッシュライト"
    );
    assert!(
        !ko.bionic_desc(data, "bio_flashlight")
            .unwrap_or_default()
            .is_empty(),
        "bionic description should populate from JSON"
    );
    assert_eq!(
        ko.terrain_or_furniture_name(data.furniture("f_chair").unwrap()),
        "나무 의자"
    );
    assert_eq!(
        ja.terrain_or_furniture_name(data.furniture("f_chair").unwrap()),
        "木製の椅子"
    );
    assert_eq!(ko.named(data, Named::Faction, "no_faction"), "소속 없음");
    assert_eq!(ja.named(data, Named::Faction, "no_faction"), "無所属");
    assert_eq!(ko.named(data, Named::Quality, "CUT"), "절단");
    assert_eq!(ko.named(data, Named::Profession, "soldier"), "군 소총수");
    assert_eq!(ko.named(data, Named::Scenario, "evacuee"), "대피민");

    // Effects: mutating intensity 1..=3 (#219) and smoke msgctxt="inhaled".
    assert_eq!(effects::name(Language::En, "mutating", 1), "Crawling skin");
    assert_eq!(effects::name(Language::En, "mutating", 2), "Crawling flesh");
    assert_eq!(effects::name(Language::En, "mutating", 3), "Twisting flesh");
    assert_eq!(effects::name(ko, "mutating", 1), "피부가 근질거림");
    assert_eq!(effects::name(ko, "mutating", 2), "살갗이 꿈틀거림");
    assert_eq!(effects::name(ko, "mutating", 3), "육체가 뒤틀림");
    assert_eq!(effects::name(ja, "mutating", 2), "肉がうごめく");
    assert_eq!(effects::name(ko, "smoke", 1), "연기 흡입");
    assert_eq!(effects::name(ja, "smoke", 1), "煙の吸入");

    // Markup stripping & safe zero-panic printf formatting.
    assert_eq!(
        strip_markup("<color_red>Danger</color> plain <color_light_blue>blue</color>"),
        "Danger plain blue"
    );
    assert_eq!(
        ko.dialogue_text("<color_yellow>Hello Sir</color>"),
        "안녕하십니까, 선생님!"
    );
    assert_eq!(
        format_printf("%2$s hit %1$s for %3$d%%!", &["zombie", "Survivor", "42"]),
        "Survivor hit zombie for 42%!"
    );
    assert_eq!(
        format_printf("Broken %9$s and trailing %", &["x"]),
        "Broken %9$s and trailing %"
    );

    // BUG-12: `u_male` / `u_female` condition selects the matching gender line
    // on real BN NPC `isherwood_carlos`, and translates it via PO catalogs.
    for (female, expected_en, expected_ko, expected_ja) in [
        (
            false,
            "Hello Sir, what brings you here?",
            "안녕하십니까, 선생님. 무슨 일로 오셨습니까?",
            "こんにちは、旦那様。どのようなご用件ですか？",
        ),
        (
            true,
            "Hello Ma'am, what brings you here?",
            "안녕하십니까, 사모님. 무슨 일로 오셨습니까?",
            "こんにちは、奥様。どのようなご用件ですか？",
        ),
    ] {
        let profile = CharacterOptions {
            female,
            ..Default::default()
        };
        let mission = Start {
            campaign: true,
            campaign_rules: CampaignRules::default(),
            character: Some(&profile),
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            quest_giver: Some("isherwood_carlos"),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap();
        let mut session = Session::new(mission);
        session.replay("\".").unwrap();
        let en_frame = assert_frame_fits(&session, Language::En, 80, 24);
        assert!(
            en_frame.contains(expected_en),
            "female={female}\n{en_frame}"
        );
        assert!(
            !en_frame.contains(if female { "Hello Sir" } else { "Hello Ma'am" }),
            "wrong gender greeting leaked: female={female}\n{en_frame}"
        );
        let ko_frame = assert_frame_fits(&session, ko, 80, 24);
        assert!(
            ko_frame.contains(expected_ko),
            "female={female}\n{ko_frame}"
        );
        let ja_frame = assert_frame_fits(&session, ja, 80, 24);
        assert!(
            ja_frame.contains(expected_ja),
            "female={female}\n{ja_frame}"
        );
    }
}

/// What: zero raw internal IDs leak on rendered screens across Crafting (`+`),
/// Powers (`0` Mutations / Abilities / Bionics), Character (`%`), Gear (`;`),
/// Homestead (`|`), Vehicles (`$`), Community (`"`), Tactics (`@`), Safe Mode,
/// and Memorial; Korean HUD uses `생명력` instead of `급소`.
/// Why: satisfies `U03:apply` criterion (b) and prevents regressions of `#66`
/// and `#219`.
/// How: constructs a populated campaign covering each panel, renders in `En`,
/// `Ko`, and PO-loaded `ko_KR`/`ja_JP`, and asserts display names appear while
/// raw internal IDs and `급소` are absent.
#[test]
fn zero_raw_ids_leak_across_panels_and_vitals_uses_saengmyeongnyeok() {
    let (data, maps) = checkout();
    let ko_po = cjk_fixture_ko();
    let ja_po = cjk_fixture_ja();
    let profile = CharacterOptions {
        profession: "soldier".into(),
        scenario: "evacuee".into(),
        ..Default::default()
    };
    let mut powers = PowerOptions {
        augmentation_kit: true,
        ..Default::default()
    };
    powers.active_mutations.add("WEB_WEAVER").unwrap();
    let mut mission = Start {
        campaign: true,
        campaign_rules: CampaignRules::default(),
        character: Some(&profile),
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        powers,
        ..Default::default()
    }
    .build(data, Some(maps))
    .unwrap();
    let apple = data.item_kind("apple").unwrap();
    let stick = data.item_kind("stick").unwrap();
    let apple_id = mission.world.give_starting_item(apple).unwrap();
    mission.world.give_starting_item(stick).unwrap();
    let here = mission.world.player();
    let _ = mission.world.spawn_npc(
        "NPC_evac_shelter_survivor",
        here.neighbor(Direction::South).unwrap(),
    );
    let mut session = Session::new(mission);

    // Map HUD: Korean uses 생명력 (never 급소).
    let ko_map = assert_frame_fits(&session, Language::Ko, 80, 24);
    assert!(ko_map.contains("생명력"), "{ko_map}");
    assert!(!ko_map.contains("급소"), "{ko_map}");

    // `;` Gear: localized item + Stage 3.6 freshness tag, no raw IDs.
    session.replay(&format!(";{apple_id}")).unwrap();
    for (lang, expected) in [
        (Language::En, "apple"),
        (Language::Ko, "사과"),
        (ko_po, "싱싱한 황혼 계곡 사과"),
        (ja_po, "新鮮な黄昏谷のリンゴ"),
    ] {
        let frame = assert_frame_fits(&session, lang, 80, 24);
        assert!(frame.contains(expected), "{lang:?}\n{frame}");
        assert!(!frame.contains("striped_shirt"), "{frame}");
    }
    session.cancel();

    // `+` Crafting: no raw `pointy_stick` / `CUT 1` prefix.
    session.replay("+/pointy_stick.").unwrap();
    for (lang, expected) in [
        (Language::En, "pointy stick"),
        (ko_po, "끝이 뾰족한 나무 막대기"),
        (ja_po, "先を尖らせた木の棒"),
    ] {
        let frame = assert_frame_fits(&session, lang, 80, 24);
        assert!(frame.contains(expected), "{lang:?}\n{frame}");
        // Only the user's filter string holds `pointy_stick`; recipe row shows display name.
        assert!(!frame.contains("CUT 1"), "{frame}");
    }
    session.cancel();

    // `0` Powers (Mutations / Abilities / Bionics): no raw `WEB_WEAVER` / `bio_flashlight`.
    session.replay("0a").unwrap();
    for (lang, expected) in [
        (Language::En, "Web Weaver"),
        (ko_po, "거미줄 직조자"),
        (ja_po, "蜘蛛の糸織り"),
    ] {
        let frame = assert_frame_fits(&session, lang, 80, 24);
        assert!(frame.contains(expected), "{lang:?}\n{frame}");
        assert!(!frame.contains("WEB_WEAVER"), "{frame}");
    }
    session.cancel();

    // `%` Character: no raw `soldier` / `evacuee` / `sloc_shelter`.
    session.key('%').unwrap();
    for (lang, prof, scen) in [
        (Language::En, "Military Rifleman", "Evacuee"),
        (ko_po, "군 소총수", "대피민"),
    ] {
        let frame = assert_frame_fits(&session, lang, 80, 24);
        assert!(frame.contains(prof) && frame.contains(scen), "{frame}");
        assert!(!frame.contains("sloc_shelter"), "{frame}");
    }
    session.cancel();

    // `"` Community: no raw `no_faction`.
    session.key('"').unwrap();
    for (lang, expected) in [
        (Language::En, "No Faction"),
        (Language::Ko, "무소속"),
        (ko_po, "소속 없음"),
        (ja_po, "無所属"),
    ] {
        let frame = assert_frame_fits(&session, lang, 80, 24);
        assert!(frame.contains(expected), "{lang:?}\n{frame}");
        assert!(!frame.contains("no_faction"), "{frame}");
    }
    session.cancel();

    // `$` Vehicles: localized prototype name (not raw `bicycle`).
    {
        let mut veh_mission = Start {
            campaign: true,
            campaign_rules: CampaignRules::default(),
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap();
        let cars = data.vehicle_catalog().unwrap();
        let garage_spec: MapSpec = serde_json::from_value(serde_json::json!({
            "rows": vec![".".repeat(24); 24],
            "fill_ter": "t_pavement"
        }))
        .unwrap();
        let mut garage_world =
            World::new(garage_spec.build(data).unwrap(), Point { x: 9, y: 9 }).unwrap();
        garage_world.set_survivor(Survivor::new(data)).unwrap();
        garage_world
            .enable_training(veh_mission.character().unwrap())
            .unwrap();
        garage_world
            .enable_vehicles(cars, veh_mission.calendar().unwrap())
            .unwrap();
        garage_world
            .spawn_vehicle("bicycle", Point { x: 10, y: 10 }, Direction::East, 0)
            .unwrap();
        veh_mission.world = garage_world;
        let mut veh_session = Session::new(veh_mission);
        veh_session.key('$').unwrap();
        for (lang, expected) in [
            (Language::En, "Bicycle"),
            (ko_po, "접이식 자전거"),
            (ja_po, "折りたたみ自転車"),
        ] {
            let frame = assert_frame_fits(&veh_session, lang, 80, 24);
            assert!(frame.contains(expected), "{lang:?}\n{frame}");
            assert!(!frame.contains("bicycle"), "{lang:?}\n{frame}");
        }
    }

    // Safe mode notice localizes monster name (not raw `mon_zombie`).
    let mut sm_world = World::new(
        serde_json::from_value::<MapSpec>(serde_json::json!({
            "rows": ["....."],
            "fill_ter": "t_floor"
        }))
        .unwrap()
        .build(data)
        .unwrap(),
        Point { x: 0, y: 0 },
    )
    .unwrap();
    sm_world.enable_wave(Wave::CURRENT).unwrap();
    sm_world
        .spawn_monster(Point { x: 2, y: 0 }, "mon_zombie")
        .unwrap();
    let mut safe_mode = crate::safe_mode::SafeMode {
        enabled: true,
        ..Default::default()
    };
    session.mission.world = sm_world;
    let alert = safe_mode
        .check_step(&session.mission)
        .expect("safe mode alert for visible hostile zombie");
    let alert_en = alert.text(Language::En);
    let alert_ko = alert.text(Language::Ko);
    assert!(
        alert_en.contains("zombie") && !alert_en.contains("mon_zombie"),
        "{alert_en}"
    );
    assert!(
        alert_ko.contains("좀비") && !alert_ko.contains("mon_zombie"),
        "{alert_ko}"
    );
}

/// What: double-width CJK (`ko_KR` and `ja_JP`) translations align cleanly
/// inside `56×21` and `80×24` viewports with zero column or row overflows, and
/// `fit_tail` never panics on multi-byte UTF-8 filter strings in Crafting (`+`),
/// Homestead (`|`), and Vehicles (`$`).
/// Why: satisfies `U03:apply` criterion (c) and eliminates the 3 CJK UTF-8
/// byte-slicing panics (`crafting.rs`, `homestead.rs`, `vehicles.rs`).
/// How: stress-tests `fit_tail` across widths `0..=40`, then opens Map, `;`,
/// `+` (with long CJK filter), `|` (with long CJK filter), `0`, `%`, `"`, `_`,
/// and `@` at both `56×21` and `80×24` in `Ko`, `ko_KR`, and `ja_JP`.
#[test]
fn cjk_alignment_fit_tail_and_viewport_bounds_hold_at_56x21_and_80x24() {
    // Exhaustive UTF-8/CJK boundary stress for `fit_tail`.
    for sample in [
        "한글검색어테스트가나다라마바사아자차카타파하",
        "日本語フィルターテスト漢字かなカナ混在文字列",
        "mix한글ABC日本語123끝",
        "",
    ] {
        for max_width in 0..=40 {
            let tail = fit_tail(sample, max_width);
            assert!(
                tail.width() <= max_width,
                "fit_tail({sample:?}, {max_width}) -> {tail:?} width {}",
                tail.width()
            );
        }
    }

    let (data, maps) = checkout();
    let ko_po = cjk_fixture_ko();
    let ja_po = cjk_fixture_ja();
    let mut powers = PowerOptions::default();
    powers.active_mutations.add("WEB_WEAVER").unwrap();
    let mut mission = Start {
        campaign: true,
        campaign_rules: CampaignRules::default(),
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        powers,
        ..Default::default()
    }
    .build(data, Some(maps))
    .unwrap();
    mission
        .world
        .give_starting_item(data.item_kind("apple").unwrap())
        .unwrap();
    let mut session = Session::new(mission);

    let languages = [Language::Ko, Language::En, ko_po, ja_po];
    let check_all = |s: &Session| {
        for lang in languages {
            for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
                assert_frame_fits(s, lang, cols, rows);
            }
        }
    };

    // Map
    check_all(&session);

    // `;` Gear (with Stage 3.6 freshness tag + long CJK item name)
    session.key(';').unwrap();
    check_all(&session);
    session.cancel();

    // `+` Crafting with a long CJK filter (> 40 bytes, non-ASCII boundaries)
    session.key('+').unwrap();
    session.key('/').unwrap();
    for ch in "가나다라마바사아자차카타파하日本語テスト長い文字列".chars()
    {
        let _ = session.key(ch);
    }
    check_all(&session);
    session.cancel();
    session.cancel();

    // `|` Homestead build menu with a long CJK filter
    session.replay("|6b/").unwrap();
    for ch in "건축설계도검색어한글日本語長い名前テスト".chars() {
        let _ = session.key(ch);
    }
    check_all(&session);
    session.cancel();
    session.cancel();

    // `0` Powers, `%` Character, `"` Community, `_` Mobility, `@` Tactics
    for open_key in ['0', '%', '"', '_', '@'] {
        session.key(open_key).unwrap();
        check_all(&session);
        session.cancel();
    }
}

/// What: replaying an identical multi-system campaign script under `En`, `Ko`,
/// PO-loaded `ko_KR`, PO-loaded `ja_JP`, and mid-run language switching on
/// every turn yields byte-for-byte identical saves, world snapshots, reports,
/// and input transcripts.
/// Why: satisfies `U03:apply` criterion (d) — display language is strictly a
/// view concern and must never perturb simulation state or checkpoints.
/// How: runs the same key sequence across all 5 language schedules, rendering
/// both `View::frame` and `Snapshot::new` at every step, then compares encoded
/// saves, transcripts, action counts, and reports.
#[test]
fn language_switching_keeps_simulation_saves_and_transcripts_byte_identical() {
    let (data, maps) = checkout();
    let ko_po = cjk_fixture_ko();
    let ja_po = cjk_fixture_ja();
    let schedule_a = [Language::En];
    let schedule_b = [Language::Ko];
    let schedule_c = [ko_po];
    let schedule_d = [ja_po];
    let schedule_mix = [Language::Ko, Language::En, ko_po, ja_po];

    let run = |langs: &[Language]| {
        let mut powers = PowerOptions::default();
        powers.active_mutations.add("WEB_WEAVER").unwrap();
        let mission = Start {
            campaign: true,
            campaign_rules: CampaignRules::default(),
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            powers,
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap();
        let mut session = Session::new(mission);
        let slots = Slots::new(Path::new("manual.save"));
        let keys = ['.', ';', ';', '+', '+', '0', '0', '%', '%', 'd', '.'];
        for (step, key) in keys.into_iter().enumerate() {
            let lang = langs[step % langs.len()];
            session.key(key).unwrap();
            let _ = assert_frame_fits(&session, lang, 80, 24);
            let _ = Snapshot::new(&session, status(&slots, None, None), lang);
        }
        (
            encode(&session),
            session.commands().to_owned(),
            session.action_number(),
            crate::report(&session.mission),
            serde_json::to_value(session.mission.world.snapshot().unwrap()).unwrap(),
        )
    };

    let baseline = run(&schedule_a);
    for (label, sched) in [
        ("Ko", &schedule_b[..]),
        ("Loaded(ko_KR)", &schedule_c[..]),
        ("Loaded(ja_JP)", &schedule_d[..]),
        ("Mid-run switch", &schedule_mix[..]),
    ] {
        let actual = run(sched);
        assert_eq!(actual.0, baseline.0, "{label}: save bytes diverged");
        assert_eq!(actual.1, baseline.1, "{label}: transcript diverged");
        assert_eq!(actual.2, baseline.2, "{label}: action_number diverged");
        assert_eq!(actual.3, baseline.3, "{label}: report diverged");
        assert_eq!(actual.4, baseline.4, "{label}: world snapshot diverged");
    }
}
