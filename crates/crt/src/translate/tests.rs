use std::path::{Path, PathBuf};

use super::*;

const HEADER: &str = "msgid \"\"\nmsgstr \"\"\n\"Content-Type: text/plain; charset=UTF-8\\n\"\n\
                      \"Content-Transfer-Encoding: 8bit\\n\"\n\n";

fn po(id: &str, translation: &str) -> String {
    format!("{HEADER}msgid \"{id}\"\nmsgstr \"{translation}\"\n")
}

/// A folder of its own below the temporary directory, with these files.
fn folder(name: &str, files: &[(&str, &[u8])]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("crt-translate-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    for (file, bytes) in files {
        let path = dir.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    dir
}

fn languages(root: &Path, mods: &[&Path]) -> Languages {
    let mods = mods.iter().map(|m| m.to_path_buf()).collect();
    Languages::at(Some(root.to_path_buf()), mods)
}

fn named(id: &str) -> &'static Locale {
    Locale::named(id).unwrap()
}

fn text(language: Language, one: &str) -> Option<&'static str> {
    language.find(&Text { context: None, one }, Some(1))
}

/// The table is a copy of languages.json, so that a missing file cannot break
/// the client. Compare both.
#[test]
fn the_list_is_that_of_bn() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/raw/languages.json");
    let records: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    let records = records.as_array().unwrap();
    assert_eq!(records.len(), 13);
    for (record, locale) in records.iter().zip(&LOCALES) {
        assert_eq!(record["id"], locale.id);
        assert_eq!(record["name"], locale.name);
    }
}

/// --lang takes the full id or a language part that only one id has.
#[test]
fn a_language_has_a_full_and_often_a_short_name() {
    for (i, locale) in LOCALES.iter().enumerate() {
        assert_eq!(Locale::named(locale.id), Some(locale));
        assert_eq!(locale.index(), i);
        let screen = locale.screen();
        assert_eq!(screen == Language::Ko, locale.id == "ko_KR");
    }
    for short in ["ko", "en", "de", "fr", "hu", "ja", "pl", "pt", "ru"] {
        assert!(Locale::named(short).unwrap().id.starts_with(short));
    }
    for none in ["es", "zh", "fr_CA", "KO", ""] {
        assert_eq!(Locale::named(none), None, "{none}");
    }
}

/// Without files Korean and English stay the plain languages and others have
/// an empty library. Nothing is reported.
#[test]
fn missing_files_are_silent() {
    let root = folder("empty", &[]);
    let mut languages = languages(&root, &[]);
    for (id, plain) in [("ko_KR", Language::Ko), ("en_US", Language::En)] {
        let (language, notices) = languages.open(named(id));
        assert_eq!((language, notices.len()), (plain, 0));
    }
    let (french, notices) = languages.open(named("fr_FR"));
    assert!(matches!(french, Language::Loaded(t) if t.is_empty()) && notices.is_empty());
    assert!(!french.korean() && !french.has_files());
    fs::remove_dir_all(root).unwrap();
}

/// A scenario uses an installed mod's tile labels and sanitized details,
/// then the bundled Korean text for other squares in the same game.
#[test]
fn scenario_tiles_prefer_installed_names_and_descriptions() {
    use crt_core::Described;
    let data = &crate::client::tests::checkout().0;
    let dead = data.terrain("t_grass_dead").unwrap();
    let detail = data.description(Described::Terrain, &dead.id).unwrap();
    let catalog = po("dead grass", "시든 잔디")
        + &format!("\nmsgid \"{detail}\"\nmsgstr \"<color_green>번역된 설명</color>\"\n");
    let root = folder("scenario-tiles", &[("mod/lang/ko.po", catalog.as_bytes())]);
    let mut all = languages(&root, &[&root.join("mod")]);
    all.enable_survivor_names();
    let (ko, notices) = all.open(named("ko_KR"));
    assert!(notices.is_empty());
    assert_eq!(ko.terrain_or_furniture_name(dead), "시든 잔디");
    assert_eq!(
        ko.catalog_description(data, Described::Terrain, &dead.id)
            .unwrap(),
        "번역된 설명"
    );
    assert_eq!(
        ko.terrain_or_furniture_name(data.furniture("f_locker").unwrap()),
        "사물함"
    );
    fs::remove_dir_all(root).unwrap();
}

/// Install a mod beside the offline scenario dictionary. Its translated
/// description wins and its markup is stripped before the result is shown.
#[test]
fn scenario_inventory_honors_installed_names_and_descriptions() {
    use crate::{
        client::{status::Status, tests::shelter},
        view::snapshot::Snapshot,
    };
    use crt_core::Described;
    let data = &crate::client::tests::checkout().0;
    let detail = data.description(Described::Item, "lighter").unwrap();
    let catalog = po("Aluminum", "알루미늄 합금")
        + &format!("\nmsgid \"{detail}\"\nmsgstr \"<color_green>번역한 라이터</color>\"\n");
    let root = folder("scenario-gear", &[("mod/lang/ko.po", catalog.as_bytes())]);
    let mut all = languages(&root, &[&root.join("mod")]);
    all.enable_survivor_names();
    let (ko, notices) = all.open(named("ko_KR"));
    assert!(notices.is_empty());
    let mut game = shelter();
    game.scenario_action("inventory").unwrap();
    let lighter = data.item_kind("lighter").unwrap();
    let mut rows = game.menu.rows(&game.mission.world, game.mode).into_iter();
    game.menu.id = rows.find(|it| it.kind == lighter).map(|it| it.id);
    let snapshot = Snapshot::for_web(&game, Status::default(), ko);
    let inventory = serde_json::to_value(snapshot.inventory.unwrap()).unwrap();
    let details = &inventory["details"];
    assert_eq!(details["description"], "번역한 라이터");
    assert!(
        details["sections"][0]
            .as_array()
            .unwrap()
            .iter()
            .any(|line| {
                line.as_str().is_some_and(|s| {
                    s.contains("알루미늄 합금</color>, <color_light_blue>플라스틱<")
                })
            }),
        "{details}"
    );
    fs::remove_dir_all(root).unwrap();
}

/// A broken MO gives one notice, hides the PO of the same name (BN takes the
/// first file that exists) and leaves the files of the mods alone.
#[test]
fn a_broken_file_is_reported_and_the_others_load() {
    let root = folder(
        "broken",
        &[
            ("lang/mo/fr/LC_MESSAGES/cataclysm-bn.mo", b"no"),
            ("lang/po/fr.po", po("base", "socle").as_bytes()),
            ("mod/lang/fr.po", po("mod", "module").as_bytes()),
        ],
    );
    let mut all = languages(&root, &[&root.join("mod")]);
    let (french, notices) = all.open(named("fr_FR"));
    assert_eq!(text(french, "mod"), Some("module"));
    assert_eq!(text(french, "base"), None);
    assert_eq!(notices.len(), 1);
    assert_eq!(
        notices[0].en,
        "Cannot read the translation file: mo/fr/LC_MESSAGES/cataclysm-bn.mo"
    );
    assert!(notices[0]
        .ko
        .starts_with("번역 파일을 읽을 수 없습니다: mo/"));
    fs::remove_dir_all(root).unwrap();
}

/// The first regular file of `ll_CC` and `ll` is read, a directory is passed
/// over, MO comes before PO, and the base and the first mod win.
#[test]
fn the_first_existing_candidate_is_read() {
    let root = folder(
        "order",
        &[
            ("lang/po/fr_FR.po", po("a", "full").as_bytes()),
            ("lang/po/fr.po", po("b", "short").as_bytes()),
            (
                "one/lang/fr.po",
                (po("c", "first") + "msgid \"a\"\nmsgstr \"mod\"\n").as_bytes(),
            ),
            ("two/lang/fr.po", po("c", "second").as_bytes()),
        ],
    );
    fs::create_dir_all(root.join("one/lang/fr_FR.mo")).unwrap();
    let (one, two) = (root.join("one"), root.join("two"));
    let (french, notices) = languages(&root, &[&one, &two]).open(named("fr_FR"));
    assert!(notices.is_empty());
    assert_eq!(text(french, "a"), Some("full"));
    assert_eq!(text(french, "b"), None);
    assert_eq!(text(french, "c"), Some("first"));
    fs::remove_dir_all(root).unwrap();
}

/// A language is read once per mod list. Other folders forget the old texts.
#[test]
fn files_are_read_once_per_mod_list() {
    let root = folder(
        "once",
        &[
            ("m/lang/fr.po", po("bat", "batte").as_bytes()),
            ("n/lang/fr.po", po("cup", "tasse").as_bytes()),
        ],
    );
    let mut all = languages(&root, &[&root.join("m")]);
    let first = all.open(named("fr_FR")).0;
    assert_eq!(all.open(named("fr_FR")).0, first);
    assert_eq!(all.reads, 1);
    all.set_folders(vec![root.join("m")]);
    assert_eq!(all.open(named("fr_FR")).0, first);
    assert_eq!(all.reads, 1);
    all.set_folders(vec![root.join("n")]);
    let second = all.open(named("fr_FR")).0;
    assert_eq!(all.reads, 2);
    assert_eq!(text(second, "cup"), Some("tasse"));
    assert_eq!(text(second, "bat"), None);
    fs::remove_dir_all(root).unwrap();
}

/// A snapshot keeps "ko" and "en" and names the other languages by their id.
/// Screen text is Korean for ko_KR alone, loaded or not.
#[test]
fn screen_text_and_snapshot_names() {
    for locale in &LOCALES {
        let loaded = Tongue::from_po(locale.id, &po("x", "y"));
        for language in [loaded, locale.screen()] {
            let korean = language.locale().id == "ko_KR";
            assert_eq!(language.text("가", "a"), if korean { "가" } else { "a" });
        }
        let name = serde_json::to_value(loaded).unwrap();
        let expected = match locale.id {
            "ko_KR" => "ko",
            "en_US" => "en",
            id => id,
        };
        assert_eq!(name, expected);
    }
}

/// What: the terminal asks for the Korean names of a world of Bright Nights
/// without any file. Why: only the web did, so the terminal showed English
/// names (#167). How: open Korean for such a world and for an older campaign.
#[test]
fn worlds_of_bright_nights_have_korean_names_without_files() {
    use crate::client::tests::{campaign, shelter};
    let data = &crate::client::tests::checkout().0;
    let locker = data.furniture("f_locker").unwrap();
    let old = campaign(Default::default(), None);
    for (game, bundled) in [(shelter(), true), (old, false)] {
        let mut all = Languages::new(Path::new(""), None);
        all.enable_names_of(&game.mission);
        let (en, _) = all.open(named("en_US"));
        assert_eq!(en, Language::En);
        let (ko, _) = all.open(named("ko_KR"));
        assert_eq!(matches!(ko, Language::Loaded(_)), bundled);
        if bundled {
            assert_eq!(ko.terrain_or_furniture_name(locker), "사물함");
        }
    }
}

/// What: `Tongue::with_message_korean` makes loaded Korean mod PO catalogs
/// visible to `view::messages::both` and restores `bundled_korean` on exit.
/// Why: #440 showed raw English mod item names in the log while the sidebar
/// showed localized Korean names. How: load a synthetic `ko_KR` PO entry and
/// call `view::messages::both` inside and outside the scope.
#[test]
fn message_both_uses_scoped_korean_mod_catalog() {
    let po = "msgid \"\"\nmsgstr \"Content-Type: text/plain; charset=UTF-8\\nContent-Transfer-Encoding: 8bit\\n\"\n\nmsgid \"moonstone fang\"\nmsgstr \"월석 송곳니\"\n";
    let modded = Tongue::from_po("ko_KR", po);
    let outside = crate::view::messages::both(crate::view::marks::Tone::Plain, |view| {
        Some(
            view.language
                .lookup_inline("moonstone fang", None, None)?
                .to_owned(),
        )
    });
    assert!(outside.is_none());
    let inside = Tongue::with_message_korean(modded, || {
        crate::view::messages::both(crate::view::marks::Tone::Plain, |view| {
            let ko_or_en = view
                .language
                .lookup_inline("moonstone fang", None, None)
                .unwrap_or("moonstone fang");
            Some(ko_or_en.to_owned())
        })
    })
    .unwrap();
    assert_eq!(inside.text(Language::Ko), "월석 송곳니");
    assert_eq!(inside.text(Language::En), "moonstone fang");
    assert_eq!(Tongue::message_korean(), Tongue::bundled_korean());
}

/// What: `view::names::korean_item_alias` resolves mod `ko.po` item names
/// loaded via `Tongue::with_message_korean`, so `/` filtering matches the
/// displayed Korean name (#524).
/// Why: `selector.rs` only checked `catalog_ko.tsv`, missing mod PO names like
/// `silver potion` -> `은색 물약`.
/// How: load a synthetic `ko_KR` PO entry for a catalog item and assert
/// `korean_item_alias` returns the translated string inside the scope.
#[test]
fn korean_item_alias_matches_scoped_mod_po() {
    let data = crt_core::Catalog::from_json(
        r#"[{"type":"terrain","id":"t_floor","name":"floor","symbol":".","color":"light_gray","move_cost":2},{"type":"GENERIC","id":"test_silver_potion","name":{"str":"silver potion"},"volume":"250 ml","weight":"250 g"}]"#,
    )
    .unwrap();
    let spec: crt_core::MapSpec =
        serde_json::from_value(serde_json::json!({"rows":["."],"fill_ter":"t_floor"})).unwrap();
    let world =
        crt_core::World::new(spec.build(&data).unwrap(), crt_core::Point { x: 0, y: 0 }).unwrap();
    let kind = data.item_kind("test_silver_potion").unwrap();

    let po = "msgid \"\"\nmsgstr \"Content-Type: text/plain; charset=UTF-8\\nContent-Transfer-Encoding: 8bit\\n\"\n\nmsgid \"silver potion\"\nmsgstr \"은색 물약\"\n";
    let modded = Tongue::from_po("ko_KR", po);
    Tongue::with_message_korean(modded, || {
        assert_eq!(
            crate::view::names::korean_item_alias(&world, kind),
            "은색 물약"
        );
    });
    assert_eq!(
        crate::view::names::korean_item_alias(&world, kind),
        "silver potion"
    );
}
