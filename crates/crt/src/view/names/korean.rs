//! Korean display text when no installed catalog has an entry.

use std::{collections::HashMap, sync::OnceLock};

type Translations = HashMap<(&'static str, &'static str), (&'static str, Option<&'static str>)>;

pub(super) fn rows() -> impl Iterator<Item = &'static str> {
    include_str!("creation_ko.tsv")
        .lines()
        .chain(include_str!("catalog_ko.tsv").lines())
        .chain(include_str!("dialogue_ko.tsv").lines())
        .filter(|line| !line.starts_with('#'))
}

/// BN distinguishes a pike used as a weapon from a pike in the water.
/// Never borrow a context-free translation for a mod's new meaning.
pub(super) fn name_group<'a>(kind: &'a str, context: Option<&str>) -> Option<&'a str> {
    match (kind, context) {
        (_, None) => Some(kind),
        ("item", Some("weapon")) => Some("item:weapon"),
        ("monster", Some("fish")) => Some("monster:fish"),
        ("material", Some("material")) => Some("material:material"),
        ("quality", Some("tool quality name")) => Some("quality:tool"),
        _ => None,
    }
}

/// A row stands on one line, so a text of several lines has `\n` in it.
fn lines(text: &'static str) -> &'static str {
    if text.contains("\\n") {
        Box::leak(text.replace("\\n", "\n").into_boxed_str())
    } else {
        text
    }
}

/// Keep the data's English source in the key. A mod can change a description
/// without inheriting the old translation merely because it reuses an id.
pub(super) fn creation(group: &str, source: &str, female: bool) -> Option<&'static str> {
    static ENTRIES: OnceLock<Translations> = OnceLock::new();
    let entries = ENTRIES.get_or_init(|| {
        rows()
            .filter_map(|line| {
                let mut fields = line.split('\t').map(lines);
                Some((
                    (fields.next()?, fields.next()?),
                    (fields.next()?, fields.next()),
                ))
            })
            .collect()
    });
    let &(common, variant) = entries.get(&(group, source))?;
    Some(if female {
        variant.unwrap_or(common)
    } else {
        common
    })
}

/// BN's own translation of a sentence that its data has, for example what a
/// tool says when it is switched on.
pub(crate) fn message(source: &str) -> Option<&'static str> {
    creation("message", source, false)
}

/// The id of a type and its name.
pub(super) const ITEMS: &[(&str, &str)] = &[
    ("striped_shirt", "줄무늬 셔츠"),
    ("striped_pants", "줄무늬 바지"),
    ("halter_top", "홀터넥 상의"),
    ("bikini_bottom", "비키니 하의"),
    ("boots_hiking", "등산화"),
    ("bat_metal_bolted", "볼트 방망이"),
    ("gloves_leather", "가죽 장갑"),
    ("gauntlet_fencing", "펜싱 장갑"),
    ("gauntlet_fencing_l", "왼손 펜싱 장갑"),
    ("shield_wooden", "목제 방패"),
    ("shield_wooden_large", "대형 목제 방패"),
    ("shield_riot", "진압 방패"),
    ("shield_ballistic", "방탄 방패"),
    ("shield_ballistic_large", "대형 방탄 방패"),
    ("shield_leather", "가죽 보강 방패"),
    ("shield_kevlar", "케블라 안감 방패"),
    ("shield_banded", "철테 방패"),
    ("shield_leather_large", "대형 가죽 보강 방패"),
    ("shield_kevlar_large", "대형 케블라 안감 방패"),
    ("shield_banded_large", "대형 철테 방패"),
    ("shield_welded", "용접 방패"),
    ("shield_welded_hard", "경강 용접 방패"),
    ("shield_welded_composite", "복합재 용접 방패"),
    ("shield_welded_superalloy", "초합금 용접 방패"),
    ("shield_buckler", "버클러"),
    ("shield_buckler_superalloy", "초합금 버클러"),
    ("shield_spiked", "가시 방패"),
    ("shield_spiked_large", "대형 가시 방패"),
    ("shield_bronze", "청동 방패"),
    ("shield_scute", "비늘 방패"),
    ("carbon_buckler", "탄소 섬유 버클러"),
    ("carbon_shield", "탄소 섬유 방탄 방패"),
    ("2byarm_guard", "각목 팔 보호대"),
    ("armguard_chitin", "키틴 팔 보호대"),
    ("armguard_acidchitin", "내산 키틴 팔 보호대"),
    ("armguard_bronze", "청동 팔 보호대"),
    ("armguard_hard", "경질 팔 보호대"),
    ("armguard_larmor", "가죽 팔 보호대"),
    ("armguard_lightplate", "경판금 팔 보호대"),
    ("armguard_lightplate_superalloy", "초합금 팔 보호대"),
    ("armguard_metal", "금속 팔 보호대"),
    ("armguard_paper", "종이 팔 보호대"),
    ("armguard_scrap", "고철 팔 보호대"),
    ("armguard_scute", "비늘 팔 보호대"),
    ("carbon_armguard", "탄소 섬유 팔 보호대"),
    ("shield_targe_wooden", "목제 소형 방패"),
    ("greatclub_wood", "목제 대형 곤봉"),
    ("steel_plate", "강철 장갑판"),
    ("bottle_plastic", "플라스틱 병"),
    ("bag_iv", "수액 주머니"),
    ("canteen", "수통"),
    ("lighter", "라이터"),
    ("apple", "사과"),
    ("crackers", "크래커"),
    ("water_clean", "깨끗한 물"),
    ("light_battery_cell", "소형 배터리"),
    ("light_disposable_cell", "소형 일회용 배터리"),
    ("glock_19", "글록 19"),
    ("glockmag", "글록 탄창"),
    ("9mm", "9mm 탄약"),
    ("shortbow", "단궁"),
    ("longbow", "장궁"),
    ("arrow_wood", "나무 화살"),
    ("grenade", "수류탄"),
    ("broken_turret_light", "경량 터렛 잔해"),
    ("broken_secubot", "보안 로봇 잔해"),
    ("broken_manhack", "마나핵 잔해"),
    ("broken_haulerbot", "운반 로봇 잔해"),
    ("broken_science_bot", "과학 로봇 잔해"),
    ("broken_grenade_hack", "수류탄 드론 잔해"),
    ("grenade_emp", "EMP 수류탄"),
    ("EMPbomb", "EMP 폭탄"),
    ("scrambler", "스크램블러 수류탄"),
    ("grenade_act", "수류탄 (작동 중)"),
    ("grenade_emp_act", "EMP 수류탄 (작동 중)"),
    ("EMPbomb_act", "EMP 폭탄 (작동 중)"),
    ("scrambler_act", "스크램블러 수류탄 (작동 중)"),
    ("grenade_inc", "소이 수류탄"),
    ("grenade_inc_act", "소이 수류탄 (작동 중)"),
    ("flashbang", "섬광탄"),
    ("flashbang_act", "섬광탄 (작동 중)"),
    ("c4", "C-4 폭약"),
    ("c4armed", "C-4 폭약 (작동 중)"),
    ("c4_breaching", "C-4 돌파용 폭약"),
    ("c4_breaching_armed", "C-4 돌파용 폭약 (작동 중)"),
    ("dynamite", "다이너마이트"),
    ("dynamite_act", "다이너마이트 (점화됨)"),
    ("dynamite_bomb", "다이너마이트 폭탄"),
    ("dynamite_bomb_act", "다이너마이트 폭탄 (점화됨)"),
    ("mininuke", "소형 핵폭탄"),
    ("mininuke_act", "소형 핵폭탄 (작동 중)"),
    ("molotov", "화염병"),
    ("molotov_lit", "화염병 (점화됨)"),
    ("improvised_grenade", "급조 수류탄"),
    ("improvised_grenade_act", "급조 수류탄 (점화됨)"),
    ("improvised_pipebomb", "급조 파이프 폭탄"),
    ("improvised_pipebomb_act", "급조 파이프 폭탄 (점화됨)"),
    ("pockknife", "주머니칼"),
    ("pants_cargo", "카고 바지"),
    ("machete", "마체테"),
    ("helmet_bike", "자전거 헬멧"),
    ("iv_mutagen", "돌연변이 혈청"),
    ("iv_mutagen_beast", "야수 혈청"),
    ("iv_purifier", "정화 혈청"),
];

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crt_core::{Catalog, Described, Item, Named, Point, Survivor};
    use unicode_width::UnicodeWidthStr;

    use super::ITEMS;
    use crate::{
        client::tests::{campaign, checkout, encode, shelter},
        compat,
        controls::Session,
        mission::{CampaignRules, Mission},
        translate::{Languages, Locale, Tongue},
        view::{snapshot::Snapshot, Language, View},
    };

    const HEADER: &str =
        "msgid \"\"\nmsgstr \"\"\n\"Content-Type: text/plain; charset=UTF-8\\n\"\n\
                          \"Content-Transfer-Encoding: 8bit\\n\"\n\
                          \"Plural-Forms: nplurals=1; plural=0;\\n\"\n\n";

    fn loaded(id: &str, entries: &str) -> Language {
        Tongue::from_po(id, &format!("{HEADER}{entries}"))
    }

    fn bat(id: &str, translation: &str) -> Language {
        loaded(
            id,
            &format!("msgid \"bolted bat\"\nmsgstr \"{translation}\"\n"),
        )
    }

    fn survival() -> Session<'static> {
        let data = crate::tests::catalog();
        let survivor = Some(Survivor::new(data));
        let mission = Mission::valley(data, 42, survivor, None, Default::default());
        Session::new(mission.unwrap())
    }

    fn frame(game: &Session, language: Language, cols: u16, rows: u16) -> String {
        let color = false;
        let frame = View { language, color }.frame(game, cols, rows);
        assert!(frame.lines().count() <= usize::from(rows), "{frame}");
        for line in frame.lines() {
            assert!(line.width() <= usize::from(cols), "{line:?}");
        }
        frame
    }

    /// The name of one type from JSON records, as View::item asks for it.
    fn name(language: Language, record: serde_json::Value) -> String {
        let records = serde_json::json!([record]).to_string();
        let data = Catalog::from_json(&records).unwrap();
        let id = data.item_ids().next().unwrap();
        language.item_name(data.item_definition(id).unwrap()).into()
    }

    /// Check every fallback key, including gender variants. A translated
    /// mod name must take priority and an edited source must stay distinct.
    #[test]
    fn creation_labels_use_unique_source_text_and_respect_installed_translations() {
        let mut seen = std::collections::BTreeSet::new();
        for line in super::rows() {
            let fields = line.split('\t').collect::<Vec<_>>();
            assert!((3..=4).contains(&fields.len()), "{line}");
            assert!(fields.iter().all(|text| !text.trim().is_empty()), "{line}");
            assert!(seen.insert((fields[0], fields[1])), "{line}");
            let fields: Vec<_> = fields.into_iter().map(super::lines).collect();
            assert_eq!(
                super::creation(fields[0], fields[1], false),
                Some(fields[2])
            );
            assert_eq!(
                super::creation(fields[0], fields[1], true),
                fields.last().copied()
            );
        }
        let mut languages = crate::translate::Languages::new(Path::new(""), None);
        let (original, _) = languages.open(Language::Ko.locale());
        assert_eq!(original.scenario_title("Evacuee", false), "Evacuee");
        languages.enable_survivor_names();
        let (web, _) = languages.open(Language::Ko.locale());
        assert_eq!(web.scenario_title("Evacuee", false), "피난민");
        assert_eq!(web.scenario_title("Evacuee [mod]", false), "Evacuee [mod]");
        assert_eq!(Language::En.profession_title("Butler", false), "Butler");
        assert_eq!(web.profession_title("Butler", false), "집사");
        let data = &checkout().0;
        let roof = data.terrain("t_flat_roof").unwrap();
        assert_eq!(original.terrain_or_furniture_name(roof), "flat roof");
        assert_eq!(web.terrain_or_furniture_name(roof), "평평한 지붕");
        assert_eq!(Language::En.terrain_or_furniture_name(roof), "flat roof");
        let installed = loaded("ko_KR", "msgid \"flat roof\"\nmsgstr \"평지붕\"\n");
        assert_eq!(installed.terrain_or_furniture_name(roof), "평지붕");
        let turkey = data.monster_definition("mon_turkey").unwrap();
        assert_eq!(original.monster_name(turkey), "turkey");
        assert_eq!(web.monster_name(turkey), "칠면조");
        assert_eq!(Language::En.monster_name(turkey), "turkey");
        assert_eq!(original.occupation("scavenger"), "scavenger");
        assert_eq!(web.occupation("scavenger"), "수색꾼");
        assert_eq!(web.occupation("logger"), "벌목꾼");
        assert_eq!(web.occupation("manager"), "관리자");
        assert_eq!(web.occupation("broker"), "거래상");
        assert_eq!(web.occupation("Sam"), "Sam");
        assert_eq!(original.dialogue_text("Hello there."), "Hello there.");
        assert_eq!(web.dialogue_text("Hello there."), "안녕.");
        assert_eq!(original.buff_name(data, "buff_judo_static"), "Judo Stance");
        assert_eq!(web.buff_name(data, "buff_judo_static"), "유도 자세");
        assert_eq!(web.technique_name(data, "tec_judo_backthrow"), "업어치기");
        let ko = loaded(
            "ko_KR",
            "msgctxt \"profession_male\"\nmsgid \"Butler\"\nmsgstr \"관리인\"\n",
        );
        assert_eq!(ko.profession_title("Butler", false), "관리인");
        assert_eq!(ko.profession_title("Butler", true), "Butler");
    }

    /// Follow the ordinary survivor's gear and the four drops from the
    /// shelter window through the same lookup as inventory and LOOK.
    #[test]
    fn shelter_gear_and_materials_have_korean_details_without_catalogs() {
        let mut languages = Languages::new(Path::new(""), None);
        languages.enable_survivor_names();
        let (ko, _) = languages.open(Language::Ko.locale());
        let data = &checkout().0;
        let hangul = |s: &str| s.chars().any(|c| ('가'..='힣').contains(&c));
        for id in [
            "jeans",
            "longshirt",
            "socks",
            "sneakers",
            "mbag",
            "pockknife",
            "water_clean",
            "smart_phone",
            "wristwatch",
            "lighter",
            "boxer_shorts",
            "bra",
            "panties",
            "bottle_plastic",
            "light_battery_cell",
            "nail",
            "sheet",
            "stick",
            "string_36",
        ] {
            assert!(hangul(ko.item_name_by_id(data, id)), "{id}");
            let original = data.description(Described::Item, id).unwrap();
            let detail = ko.catalog_description(data, Described::Item, id).unwrap();
            assert!(hangul(&detail), "{id}: {detail}");
            for language in [Language::En, Language::Ko] {
                assert_eq!(
                    language
                        .catalog_description(data, Described::Item, id)
                        .as_deref(),
                    Some(original),
                    "{id}"
                );
            }
        }
        for material in data.item_definitions().flat_map(|item| &item.materials) {
            let Some((raw, _)) = data.display_name_entry(Named::Material, material) else {
                continue;
            };
            assert!(
                hangul(ko.named(data, Named::Material, material)),
                "{material}: {raw}"
            );
            assert_eq!(Language::En.named(data, Named::Material, material), raw);
        }
        assert_eq!(ko.named(data, Named::Material, "iron"), "철");
        assert_eq!(ko.named(data, Named::Material, "aluminum"), "알루미늄");
        assert_eq!(ko.named(data, Named::Material, "plastic"), "플라스틱");
        assert_eq!(ko.item_name_by_id(data, "pike"), "파이크");
        assert_eq!(ko.monster_name_by_id(data, "mon_fish_pike"), "강꼬치고기");
        assert!(hangul(
            &ko.catalog_description(data, Described::Monster, "mon_zombie")
                .unwrap()
        ));
    }

    /// A mod can reuse a stock source string in a new context or replace
    /// the description on an existing id. Neither should match stock text.
    #[test]
    fn catalog_fallback_requires_the_original_text_and_context() {
        let mut languages = Languages::new(Path::new(""), None);
        languages.enable_survivor_names();
        let (ko, _) = languages.open(Language::Ko.locale());
        let original = checkout()
            .0
            .description(Described::Item, "lighter")
            .unwrap();
        let records = serde_json::json!([
            {"type":"material", "id":"alloy", "name":{"str":"Aluminum","ctxt":"mod"},
             "chip_resist":1,"bash_resist":1,"cut_resist":1},
            {"type":"GENERIC","id":"mod_sheet", "name":{"str":"sheet", "ctxt":"mod"},
             "description":{"str":original,"ctxt":"mod"}},
            {"type":"GENERIC","id":"lighter","name":"lighter","description":"New mod description."}
        ]);
        // Material names and inherited descriptions are read lazily from disk.
        let dir = std::env::temp_dir().join(format!("crt-gear-context-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("gear.json"), records.to_string()).unwrap();
        let data = Catalog::load(&dir).unwrap();
        assert_eq!(ko.item_name_by_id(&data, "mod_sheet"), "sheet");
        assert_eq!(ko.named(&data, Named::Material, "alloy"), "Aluminum");
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(
            ko.catalog_description(&data, Described::Item, "mod_sheet")
                .as_deref(),
            Some(original)
        );
        assert_eq!(
            ko.catalog_description(&data, Described::Item, "lighter")
                .as_deref(),
            Some("New mod description.")
        );
        assert!(ko
            .catalog_description(&data, Described::Monster, "missing")
            .is_none());
    }

    /// Exercise the same lookup as the dialogue panel for both shelter
    /// greetings, every plan and response, and every randomly selected hint.
    #[test]
    fn shelter_dialogue_uses_korean_without_an_installed_catalog() {
        let mut languages = Languages::new(Path::new(""), None);
        languages.enable_survivor_names();
        let (ko, _) = languages.open(Language::Ko.locale());
        let check = |source: &str| {
            let text = ko.dialogue_text(source);
            assert!(text.chars().any(|c| ('가'..='힣').contains(&c)), "{source}");
            assert_eq!(Language::En.dialogue_text(source), source);
        };
        let topics: Vec<serde_json::Value> = serde_json::from_str(include_str!(
            "../../../../../data/json/npcs/TALK_COMMON_OTHER.json"
        ))
        .unwrap();
        for id in ["TALK_SHELTER", "TALK_SHELTER_PLANS", "TALK_SHELTER_ADVICE"] {
            let topic = topics.iter().find(|row| row["id"] == id).unwrap();
            if let Some(lines) = topic["dynamic_line"].as_array() {
                for line in lines {
                    check(line.as_str().unwrap());
                }
            }
            for reply in topic["responses"].as_array().unwrap() {
                check(reply["text"].as_str().unwrap());
            }
        }
        let hints: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../../../../../data/json/npcs/hints.json")).unwrap();
        for group in hints {
            for line in group["text"].as_array().unwrap() {
                check(line.as_str().unwrap());
            }
        }
        for source in [
            "About that job…",
            "I have a job for you.  Want to hear about it?",
            "Tell me about it.",
            "This infection is bad, extremely bad…",
            "Why should I travel with you?",
            "I can keep you safe.",
            "Why should I share my equipment with you?",
        ] {
            check(source);
        }
        let installed = loaded(
            "ko_KR",
            "msgid \"Any tips?\"\nmsgstr \"도움말이 있나요?\"\n",
        );
        assert_eq!(installed.dialogue_text("Any tips?"), "도움말이 있나요?");
        assert_eq!(ko.dialogue_text("Any tips? [mod]"), "Any tips? [mod]");
    }

    /// A guest has no translation files. Check every inherited BN tile and
    /// its detail text, including dead grass and furniture at a shelter.
    #[test]
    fn scenario_tiles_have_korean_names_and_descriptions_without_catalogs() {
        let mut languages = Languages::new(Path::new(""), None);
        languages.enable_survivor_names();
        let (ko, _) = languages.open(Locale::named("ko").unwrap());
        assert!(!ko.has_files());
        let data = &checkout().0;
        let hangul = |s: &str| s.chars().any(|c| ('가'..='힣').contains(&c));
        let tiles = data.terrains().map(|t| (Described::Terrain, t));
        let furniture = data.furnishings().map(|f| (Described::Furniture, f));
        for (kind, tile) in tiles.chain(furniture) {
            let name = ko.terrain_or_furniture_name(tile);
            assert!(hangul(name), "{}: {name}", tile.id);
            assert_eq!(name, Language::scenario_korean_tile_name(tile));
            let detail = ko.catalog_description(data, kind, &tile.id);
            if data.description(kind, &tile.id).is_some() {
                let detail = detail.unwrap();
                assert!(hangul(&detail), "{}: {detail}", tile.id);
            } else {
                assert!(detail.is_none(), "{}", tile.id);
            }
        }
        let dead = data.terrain("t_grass_dead").unwrap();
        assert_eq!(ko.terrain_or_furniture_name(dead), "마른 풀");
        assert!(ko
            .catalog_description(data, Described::Terrain, &dead.id)
            .unwrap()
            .contains("잔디"));
        assert_eq!(
            ko.terrain_or_furniture_name(data.furniture("f_locker").unwrap()),
            "사물함"
        );
        let original = data.description(Described::Terrain, &dead.id).unwrap();
        let (ja, _) = languages.open(Locale::named("ja_JP").unwrap());
        for language in [Language::Ko, Language::En, ja] {
            assert_eq!(language.terrain_or_furniture_name(dead), "dead grass");
            assert_eq!(
                language
                    .catalog_description(data, Described::Terrain, &dead.id)
                    .unwrap(),
                original
            );
        }
        let renamed = Catalog::from_json(
            r#"[{"type":"terrain","id":"t_grass","name":"custom turf","symbol":".","move_cost":2}]"#,
        ).unwrap();
        assert_eq!(
            ko.terrain_or_furniture_name(renamed.terrain("t_grass").unwrap()),
            "custom turf"
        );
    }

    /// Hover and open a visible piece of furniture in a real scenario.
    /// The look page must keep both translated layers and identical row ids.
    #[test]
    fn scenario_tiles_match_the_shelter_tooltip_and_look_page() {
        let mut game = shelter();
        let mut languages = Languages::new(Path::new(""), None);
        languages.enable_survivor_names();
        let (ko, _) = languages.open(Locale::named("ko_KR").unwrap());
        let view = View {
            language: ko,
            color: false,
        };
        let world = &game.mission.world;
        let map = world.map();
        let gaze = world.gaze();
        let at = (0..map.height())
            .flat_map(|y| (0..map.width()).map(move |x| Point { x, y }))
            .find(|&at| {
                gaze.sees(at)
                    && map.at(at).unwrap().furniture.is_some()
                    && world.npc_at(at).is_none()
                    && world.vehicle_at(at).is_none()
            })
            .expect("visible shelter furniture");
        let tooltip = view.inspect(&game.mission, at);
        game.key('`').unwrap();
        game.move_cursor(at).unwrap();
        game.key('.').unwrap();
        let page = |language| crate::view::panels::current(&game, language).unwrap();
        let korean = page(ko);
        let english = page(Language::En);
        assert_eq!(korean.rows[0].cells[0], "지형");
        assert_eq!(korean.rows[1].cells[0], "가구");
        assert!(tooltip.contains(&korean.rows[1].cells[1]), "{tooltip}");
        for (row, original) in korean.rows.iter().zip(&english.rows).take(2) {
            assert_eq!(row.id, original.id);
            assert_ne!(row.cells[1], original.cells[1]);
            assert!(!row.detail.is_empty());
            assert_ne!(row.detail, original.detail);
        }
        for language in [ko, Language::En] {
            frame(&game, language, 56, 21);
            frame(&game, language, 80, 24);
        }
    }

    /// Empty dead grass takes the free examine path. Its bilingual message
    /// and tooltip should agree without changing the survivor's commands.
    #[test]
    fn scenario_tiles_show_dead_grass_when_examined() {
        use crate::controls::Notice;
        use crt_core::{MapSpec, World};

        let data = &checkout().0;
        let mut game = shelter();
        let spec: MapSpec = serde_json::from_str(
            r#"{"rows":["...", "..g", "..."],"fill_ter":"t_floor","terrain":{"g":"t_grass_dead"}}"#,
        )
        .unwrap();
        let here = Point { x: 1, y: 1 };
        game.mission.world = World::new(spec.build(data).unwrap(), here).unwrap();
        let mut languages = Languages::new(Path::new(""), None);
        languages.enable_survivor_names();
        let (ko, _) = languages.open(Locale::named("ko").unwrap());
        let view = View {
            language: ko,
            color: false,
        };
        let at = Point { x: 2, y: 1 };
        assert_eq!(view.inspect(&game.mission, at), "마른 풀");
        game.scenario_action("examine_manual").unwrap();
        game.key('6').unwrap();
        let Some(Notice::Kept(message)) = &game.notice else {
            panic!("missing examination result");
        };
        assert_eq!(message.text(ko), "마른 풀입니다.");
        assert!(message.text(Language::En).contains("dead grass"));
        assert!(game.commands().is_empty());
        assert_eq!(game.mission.world.elapsed_moves(), 0);
    }

    /// Look up every stock category from BN. The installed catalog wins,
    /// and a mod can supply a new id or replace the source of an old one.
    #[test]
    fn scenario_inventory_category_labels_respect_translations_and_mods() {
        let categories: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../../../../../data/json/item_category.json"))
                .unwrap();
        for row in categories {
            let id = row["id"].as_str().unwrap();
            let source = row["name"]["str"].as_str().unwrap();
            let name = Language::Ko.inventory_category_label(id, source);
            assert!(
                name.chars().any(|c| ('가'..='힣').contains(&c)),
                "{id}: {name}"
            );
            assert_eq!(Language::En.inventory_category_label(id, source), source);
        }
        let installed = loaded("ko_KR", "msgid \"ELECTRONICS\"\nmsgstr \"전자 장치\"\n");
        assert_eq!(
            installed.inventory_category_label("electronics", "ELECTRONICS"),
            "전자 장치"
        );
        assert_eq!(
            installed.inventory_category_label("clothing", "CLOTHING"),
            "의류"
        );
        assert_eq!(
            Language::Ko.inventory_category_label("mod_electronics", "ELECTRONICS"),
            "ELECTRONICS"
        );
        assert_eq!(
            Language::Ko.inventory_category_label("electronics", "Mod_Devices"),
            "Mod_Devices"
        );
    }

    /// A blow is told by the sound of the tile, so a Korean player must never
    /// read an English one. Collect `sound` and `sound_fail` of every terrain
    /// and furniture in the stock data, add the two that the rules make
    /// themselves, and ask for the Korean of each without a language file. A
    /// sound that no table has must stay as its mod wrote it.
    #[test]
    fn every_stock_sound_of_a_blow_is_korean() {
        fn sounds(value: &serde_json::Value, found: &mut std::collections::BTreeSet<String>) {
            if let Some(fields) = value.as_object() {
                for key in ["sound", "sound_fail"] {
                    let text = fields.get(key).map(|v| v.get("str").unwrap_or(v));
                    found.extend(text.and_then(|v| v.as_str()).map(str::to_owned));
                }
                fields.values().for_each(|v| sounds(v, found));
            }
            value
                .as_array()
                .into_iter()
                .flatten()
                .for_each(|v| sounds(v, found));
        }
        let mut found = ["thump!", "a noise"].map(str::to_owned).into();
        let mut dirs = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|ext| ext == "json") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    let data: serde_json::Value = serde_json::from_str(&text).unwrap();
                    let rows = data.as_array().into_iter().flatten();
                    rows.filter(|r| r["type"] == "terrain" || r["type"] == "furniture")
                        .for_each(|row| sounds(row, &mut found));
                }
            }
        }
        assert!(found.len() > 80, "{}", found.len());
        let hangul = |text: &str| text.chars().any(|c| ('가'..='힣').contains(&c));
        let latin = |text: &str| text.chars().any(|c| c.is_ascii_alphabetic());
        let english: Vec<_> = found
            .iter()
            .map(|sound| (sound, Language::Ko.sound(sound)))
            .filter(|(_, ko)| !hangul(ko) || latin(ko))
            .collect();
        assert!(english.is_empty(), "{english:?}");
        assert_eq!(Language::Ko.sound("glass breaking!"), "쨍그랑!");
        assert_eq!(Language::En.sound("glass breaking!"), "glass breaking!");
        assert_eq!(Language::Ko.sound("mod boing!"), "mod boing!");
        let file = loaded("ko_KR", "msgid \"thump!\"\nmsgstr \"쿠웅!\"\n");
        assert_eq!(file.sound("thump!"), "쿠웅!");
        assert_eq!(file.sound("glass breaking!"), "쨍그랑!");
    }

    /// The moved table has the types that View::item named before, each of
    /// which exists in the data.
    #[test]
    fn the_korean_table_names_existing_types_of_the_data() {
        let mut ids: Vec<_> = ITEMS.iter().map(|(id, _)| *id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 104);
        for id in ids {
            assert!(checkout().0.has_item(id), "{id}");
        }
    }

    /// A file comes before the built-in Korean name, the table before the
    /// English name. A translation that no row can show counts as missing.
    #[test]
    fn a_file_then_the_table_then_english() {
        let record = serde_json::json!(
            {"type":"GENERIC","id":"bat_metal_bolted","name":{"str":"bolted bat"}}
        );
        let named = |language| name(language, record.clone());
        assert_eq!(named(Language::Ko), "볼트 방망이");
        assert_eq!(named(Language::En), "bolted bat");
        assert_eq!(named(bat("ko_KR", "볼트 배트")), "볼트 배트");
        assert_eq!(named(bat("fr_FR", "batte boulonnée")), "batte boulonnée");
        for bad in ["", " ", "a\\033[2Jb", "a\u{202e}b"] {
            assert_eq!(named(bat("ko_KR", bad)), "볼트 방망이", "{bad:?}");
            assert_eq!(named(bat("fr_FR", bad)), "bolted bat", "{bad:?}");
        }
        assert_eq!(named(bat("fr_FR", &"漢".repeat(200))).chars().count(), 128);
        // BN asks the plural getter with 1, and this rule selects form 1.
        let forms = "msgid \"bolted bat\"\nmsgid_plural \"bats\"\n\
                     msgstr[0] \"zero\"\nmsgstr[1] \"one\"\n";
        let rule = HEADER.replace("nplurals=1; plural=0;", "nplurals=2; plural=1;");
        let language = Tongue::from_po("fr_FR", &format!("{rule}{forms}"));
        assert_eq!(named(language), "one");
        // An entry without forms has no form 1. BN then shows the English name.
        let single = format!("{rule}msgid \"bolted bat\"\nmsgstr \"batte\"\n");
        assert_eq!(named(Tongue::from_po("fr_FR", &single)), "bolted bat");
    }

    /// BN looks a name up with its context alone. The Arcana file has "The
    /// Cleansing Flame" without one, which the book must not use. "pike" the
    /// weapon must not become the fish.
    #[test]
    fn a_name_with_a_context_takes_no_other_translation() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods/Arcana_BN/lang");
        let po = std::fs::read_to_string(dir.join("ko.po")).unwrap();
        let arcana = Tongue::from_po("ko_KR", &po);
        let book = serde_json::json!({"type":"BOOK","id":"book_hexenhammer",
            "name":{"str":"The Cleansing Flame","ctxt":"book title"}});
        let plain = serde_json::json!({"type":"BOOK","id":"book_hexenhammer",
            "name":{"str":"The Cleansing Flame"}});
        assert_eq!(name(arcana, book.clone()), "The Cleansing Flame");
        assert_eq!(name(arcana, plain.clone()), "정화의 화염");
        let titled = loaded(
            "ko_KR",
            "msgctxt \"book title\"\nmsgid \"The Cleansing Flame\"\nmsgstr \"책\"\n",
        );
        assert_eq!(name(titled, book), "책");
        assert_eq!(name(titled, plain), "The Cleansing Flame");
        let fish = loaded(
            "fr_FR",
            "msgctxt \"fish\"\nmsgid \"pike\"\nmsgstr \"brochet\"\n\n\
             msgid \"pike\"\nmsgstr \"brochet\"\n",
        );
        let pike = serde_json::json!(
            {"type":"GENERIC","id":"pike","name":{"str":"pike","ctxt":"weapon"}}
        );
        assert_eq!(name(fish, pike), "pike");
    }

    /// The inventory shows the name of the file in French beside the English
    /// screen text, also a very long one, at both sizes.
    #[test]
    fn a_translated_name_shows_in_the_inventory_and_fits() {
        let mut game = survival();
        game.key('i').unwrap();
        for (cols, rows) in [(56, 21), (80, 24)] {
            let french = frame(&game, bat("fr_FR", "batte boulonnée"), cols, rows);
            assert!(french.contains("batte boulonnée"), "{french}");
            assert!(french.contains("Q quit"), "{french}");
            let korean = frame(&game, bat("ko_KR", "볼트 배트"), cols, rows);
            assert!(korean.contains("볼트 배트"), "{korean}");
            let long = frame(&game, bat("fr_FR", &"漢".repeat(60)), cols, rows);
            assert!(long.contains('漢'), "{long}");
        }
    }

    /// A language without files shows the screens of English.
    #[test]
    fn a_language_without_files_shows_english() {
        let mut game = survival();
        let french = loaded("fr_FR", "");
        for key in ['.', 'i'] {
            game.key(key).unwrap();
            for (cols, rows) in [(56, 21), (80, 24)] {
                assert_eq!(
                    frame(&game, french, cols, rows),
                    frame(&game, Language::En, cols, rows)
                );
            }
        }
    }

    /// The texts that chose Korean with `==` give the other 11 languages
    /// English, and a loaded Korean stays Korean.
    #[test]
    fn only_korean_gets_korean_screen_text() {
        let data = &checkout().0;
        for id in ["ko_KR", "fr_FR"] {
            let language = loaded(id, "");
            let korean = id == "ko_KR";
            let warning = "Stamina limited to CRT maximum.";
            assert_eq!(compat::import_warning(warning, language) != warning, korean);
            let notice = anyhow::Error::new(compat::Notice::new("가", "a"));
            let shown = compat::translate(notice, language).to_string();
            assert_eq!(shown, if korean { "가" } else { "a" });
            let mood = language.morale("morale_food_good", data);
            assert_eq!(mood.contains("즐김"), korean, "{mood}");
        }
    }

    /// The language changes neither the game nor its records. The snapshot
    /// says which one it shows.
    #[test]
    fn the_language_changes_nothing_in_the_game() {
        let play = |language: Language| {
            let mut game = survival();
            for key in ['d', 'i', 'i', '.', 's'] {
                game.key(key).unwrap();
                frame(&game, language, 80, 24);
                Snapshot::new(
                    &game,
                    crate::client::status::status(
                        &crate::client::slots::Slots::new(Path::new("manual")),
                        None,
                        None,
                    ),
                    language,
                );
            }
            (game.commands().to_owned(), game.action_number())
        };
        let french = bat("fr_FR", "batte boulonnée");
        assert_eq!(play(Language::Ko), play(Language::En));
        assert_eq!(play(Language::Ko), play(french));
        let mut a = campaign(CampaignRules::default(), None);
        let b = campaign(CampaignRules::default(), None);
        let before = encode(&a);
        frame(&a, french, 80, 24);
        assert_eq!(encode(&a), before);
        assert_eq!(encode(&b), before);
        a.key('.').unwrap();
        assert_eq!(Locale::named("fr_FR"), Some(french.locale()));
    }

    /// The side panel of the window gets the whole name of View::item, so it
    /// is cut there.
    #[test]
    fn the_inspection_holds_at_most_128_letters_of_a_name() {
        let mut game = campaign(CampaignRules::default(), None);
        let player = game.mission.world.player();
        let data = &checkout().0;
        let kind = data.item_kind("bat_metal_bolted").unwrap();
        let world = &mut game.mission.world;
        let at = (-4..=4i16)
            .flat_map(|x| (-4..=4i16).map(move |y| (x, y)))
            .filter(|&offset| offset != (0, 0))
            .map(|(x, y)| Point {
                x: player.x.wrapping_add_signed(x),
                y: player.y.wrapping_add_signed(y),
            })
            .find(|&at| {
                let free = world.can_see(at)
                    && world.items_at(at).is_empty()
                    && world.vehicle_at(at).is_none()
                    && world.npc_at(at).is_none()
                    && world.known_trap(at).is_none();
                free && world.place_item(at, kind, 1).is_ok()
            })
            .expect("a free square");
        assert!(matches!(kind, Item::Dynamic(_)));
        let language = bat("fr_FR", &"漢".repeat(100_000));
        let color = false;
        let text = View { language, color }.inspect(&game.mission, at);
        let letters = text.chars().filter(|&c| c == '漢').count();
        assert!(letters > 0 && letters <= 128, "{letters} {text}");
    }

    /// What: bundled Korean translation tables spell 콘크리트 and 레이저
    /// accurately instead of 콘트리트 / 레이져. Why: prevent regressions of
    /// reported Korean typos across map tile descriptions and laser items.
    /// How: scan every bundled TSV row returned by `rows()`.
    #[test]
    fn bundled_korean_tables_spell_concrete_and_laser_correctly() {
        for row in super::rows() {
            assert!(!row.contains("콘트리트"), "typo in row: {row}");
            assert!(!row.contains("레이져"), "typo in row: {row}");
        }
    }
}
