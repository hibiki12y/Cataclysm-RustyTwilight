use std::path::Path;

use super::*;

/// BN's own catalogue files.
fn bn(name: &str) -> Vec<u8> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/cata_libintl");
    std::fs::read(dir.join(name)).unwrap()
}

/// The fixtures of this package. msgfmt -f made the MO files from the PO.
fn lines(name: &str) -> Vec<u8> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/translate");
    std::fs::read(dir.join(name)).unwrap()
}

fn mo(name: &str) -> Catalog {
    Catalog::from_mo(&bn(name)).unwrap()
}

fn po(name: &str) -> Catalog {
    Catalog::from_po(&String::from_utf8(bn(name)).unwrap()).unwrap()
}

fn one(catalog: Catalog) -> Library {
    Library::new(vec![catalog])
}

fn get<'a>(
    library: &'a Library,
    context: Option<&str>,
    text: &str,
    n: Option<u64>,
) -> Option<&'a str> {
    library.find(&Text { context, one: text }, n)
}

/// The strings of BN's single_ru in every form that the three readers give.
fn check_single(library: &Library) {
    let at = |c, t, n| get(library, c, t, n);
    assert_eq!(at(None, "Cataclysm", None), Some("Катаклизм"));
    assert_eq!(at(Some("noun"), "Test", None), Some("Тест"));
    assert_eq!(at(Some("verb"), "Test", None), Some("Тестировать"));
    assert_eq!(at(None, "%d item", None), Some("%d предмет"));
    for (n, item, spring, coil) in [
        (1, "%d предмет", "%d родник", "%d пружина"),
        (2, "%d предмета", "%d родника", "%d пружины"),
        (5, "%d предметов", "%d родников", "%d пружин"),
    ] {
        assert_eq!(at(None, "%d item", Some(n)), Some(item));
        assert_eq!(
            at(Some("source of water"), "%d spring", Some(n)),
            Some(spring)
        );
        assert_eq!(at(Some("metal coil"), "%d spring", Some(n)), Some(coil));
    }
    for n in [None, Some(1)] {
        assert_eq!(at(Some("missing"), "Test", n), None);
        assert_eq!(at(None, "Test", n), None);
        assert_eq!(at(Some("noun"), "Cataclysm", n), None);
        assert_eq!(at(None, "", n), None);
    }
    for n in [None, Some(1), Some(2), Some(5)] {
        assert_eq!(at(None, "%d tool", n), None);
    }
}

/// MO in both byte orders and PO give the same table with the context and the
/// three Russian plural forms of BN's test files.
#[test]
fn mo_and_po_give_the_same_contexts_and_plurals() {
    let libraries = [
        one(mo("single_ru_little_endian.mo")),
        one(mo("single_ru_big_endian.mo")),
        one(po("single_ru.po")),
    ];
    for library in &libraries {
        check_single(library);
        assert_eq!(library.len(), 6);
        assert_eq!(library.table(), libraries[0].table());
    }
}

/// Several files merge as in BN: the first file with a key wins, but a later
/// entry with plural forms replaces one without.
#[test]
fn several_files_merge_like_bn() {
    let merged = [
        Library::new(vec![
            mo("multi_1_ru.mo"),
            mo("multi_2_ru.mo"),
            mo("multi_3_ru.mo"),
        ]),
        Library::new(vec![
            po("multi_1_ru.po"),
            po("multi_2_ru.po"),
            po("multi_3_ru.po"),
        ]),
    ];
    for library in &merged {
        check_single(library);
        assert_eq!(get(library, None, "Cataclysm", None), Some("Катаклизм"));
        assert_eq!(
            get(library, Some("Bright Nights"), "Cataclysm", None),
            Some("Брайт Найтс")
        );
    }
    assert_eq!(merged[0].table(), merged[1].table());
}

/// Each entry keeps the plural rule of its own file. The counts 0, 1 and 2
/// give the strings of BN's test with a Russian and a French file.
#[test]
fn each_file_keeps_its_own_plural_rule() {
    let library = Library::new(vec![mo("multilang_ru.mo"), mo("multilang_fr.mo")]);
    let forms = |text| [0, 1, 2].map(|n| get(&library, None, text, Some(n)));
    assert_eq!(
        forms("%d item"),
        [
            Some("%d предметов"),
            Some("%d предмет"),
            Some("%d предмета")
        ]
    );
    assert_eq!(
        forms("%d monster"),
        [Some("%d monstre"), Some("%d monstre"), Some("%d monstres")]
    );
    assert_eq!(forms("%d actor"), [None; 3]);
}

/// Texts with line breaks, read by each reader on its own. The plural rule
/// `1` shows that only ngettext evaluates it.
#[test]
fn line_breaks_and_the_two_getters_in_each_reader() {
    let original = "two \"lines\"\nend\n";
    let translation = "deux\t\"lignes\"\nfin\\\n";
    let text = String::from_utf8(lines("lines.po")).unwrap();
    for (name, catalog) in [
        ("po", Catalog::from_po(&text)),
        ("little endian", Catalog::from_mo(&lines("lines_le.mo"))),
        ("big endian", Catalog::from_mo(&lines("lines_be.mo"))),
    ] {
        let library = one(catalog.unwrap());
        assert_eq!(
            get(&library, None, original, None),
            Some(translation),
            "{name}"
        );
        assert_eq!(
            get(&library, Some("a"), "cat", None),
            Some("zero"),
            "{name}"
        );
        for n in [1, 5] {
            assert_eq!(
                get(&library, Some("a"), "cat", Some(n)),
                Some("one"),
                "{name}"
            );
        }
        assert_eq!(get(&library, None, "cat", Some(1)), None, "{name}");
    }
}

/// Damaged and foreign files are refused with an error and never a panic:
/// BN's broken files, every cut of a good file and an offset past the end.
#[test]
fn damaged_files_are_refused() {
    for name in [
        "single.pot",
        "not_actually_mo.mo",
        "wrong_charset_ru.mo",
        "single_ru_string_ignores_eof.mo",
        "single_ru_missing_nullterm.mo",
    ] {
        assert!(Catalog::from_mo(&bn(name)).is_err(), "{name}");
    }
    assert!(std::str::from_utf8(&bn("wrong_charset_ru.po")).is_err());
    let good = bn("single_ru_little_endian.mo");
    for length in 0..good.len() {
        assert!(Catalog::from_mo(&good[..length]).is_err(), "{length}");
    }
    for at in [8, 12, 16] {
        let mut bad = good.clone();
        bad[at..at + 4].copy_from_slice(&[0xff; 4]);
        assert!(Catalog::from_mo(&bad).is_err(), "{at}");
    }
}

/// The values of five plural rules of real languages.
#[test]
fn plural_rules_give_bn_values() {
    let numbers = [0, 1, 2, 5, 11, 12, 14, 21, 22, 25, 101, 111, 112, 121];
    let russian =
        "(n%10==1 && n%100!=11 ? 0 : n%10>=2 && n%10<=4 && (n%100<12 || n%100>14) ? 1 : 2)";
    let polish = "n==1 ? 0 : n%10>=2 && n%10<=4 && (n%100<10 || n%100>=20) ? 1 : 2";
    for (rule, values) in [
        ("0", [0; 14]),
        ("n!=1", [1, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1]),
        ("n > 1", [0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1]),
        (russian, [2, 0, 1, 2, 2, 2, 2, 0, 1, 2, 0, 2, 2, 0]),
        (polish, [2, 0, 1, 2, 2, 2, 2, 2, 1, 2, 2, 2, 2, 2]),
    ] {
        let parsed = Rule::parse(rule).unwrap();
        let got = numbers.map(|n| parsed.eval(n).unwrap());
        assert_eq!(got, values, "{rule}");
    }
}

/// The grammar of BN: what it refuses, which side it evaluates and that a
/// division by zero or a hostile nesting is an error, not a crash.
#[test]
fn plural_grammar_and_lazy_evaluation() {
    for bad in [
        "n%",
        "%2",
        "n2",
        " ( n % 2 ",
        "  n % 2     )  ",
        "  ",
        " ( n % 2 ) 2 % n",
        " ( n % 2 ) % % 4",
        "%% 3",
        "n % -3",
        "n * 3",
        "(((((n % 3))))))",
        "n % 2 3",
        "n == 4294967296 ? 1 : 0",
        "n ? 2 3",
        "n%10%3",
    ] {
        assert!(Rule::parse(bad).is_err(), "{bad}");
    }
    for good in ["n == 4294967295 ? 1 : 0", " (( ( ( n % 2 )   )) )"] {
        assert!(Rule::parse(good).is_ok(), "{good}");
    }
    let value = |rule| Rule::parse(rule).unwrap().eval(1);
    assert_eq!(value("1 || n%0"), Some(1));
    assert_eq!(value("0 && n%0"), Some(0));
    assert_eq!(value("1 ? 1 : n%0"), Some(1));
    assert_eq!(value("0 ? n%0 : 1"), Some(1));
    for rule in ["0 || n%0", "1 && n%0", "n%0"] {
        assert_eq!(value(rule), None, "{rule}");
    }
    assert!(Rule::parse(&"(".repeat(10_000)).is_err());
    assert!(Rule::parse(&format!("{}n{}", "(".repeat(33), ")".repeat(33))).is_err());
    assert!(Rule::parse(&format!("{}n{}", "(".repeat(32), ")".repeat(32))).is_ok());
}

/// A PO header with the given Plural-Forms line, or without one.
fn header(plural: &str) -> String {
    format!(
        "msgid \"\"\nmsgstr \"\"\n\"Content-Type: text/plain; charset=UTF-8\\n\"\n\
         \"Content-Transfer-Encoding: 8bit\\n\"\n{plural}\n"
    )
}

/// Entries are kept and dropped as `msgfmt -f` does it, with `\r\n` and a
/// byte order mark too. A second entry with the same key is an error.
#[test]
fn po_entries_follow_msgfmt() {
    let text = header("\"Plural-Forms: nplurals=2; plural=(n > 1);\\n\"")
        + "#, fuzzy\nmsgid \"fuzzy one\"\nmsgstr \"flou\"\n\n\
           msgid \"none\"\nmsgstr \"\"\n\n\
           #~ msgid \"old\"\n#~ msgstr \"vieux\"\n\n\
           msgid \"\"\n\"two \"\n\"lines\\n\"\nmsgstr \"\"\n\"deux \\\"lignes\\\"\\t\"\n\"\\\\fin\\n\"\n\n\
           msgid \"cat\"\nmsgid_plural \"cats\"\nmsgstr[0] \"chat\"\nmsgstr[1] \"\"\n\n\
           msgid \"dog\"\nmsgid_plural \"dogs\"\nmsgstr[0] \"\"\nmsgstr[1] \"chiens\"\n";
    let windows = format!("\u{feff}{}", text.replace('\n', "\r\n"));
    for text in [&text, &windows] {
        let library = one(Catalog::from_po(text).unwrap());
        let at = |t, n| get(&library, None, t, n);
        assert_eq!(at("fuzzy one", None), Some("flou"));
        assert_eq!(at("none", None), None);
        assert_eq!(at("old", None), None);
        assert_eq!(at("two lines\n", None), Some("deux \"lignes\"\t\\fin\n"));
        assert_eq!(at("cat", None), Some("chat"));
        assert_eq!(at("cat", Some(1)), Some("chat"));
        assert_eq!(at("cat", Some(2)), None);
        for n in [None, Some(1), Some(2)] {
            assert_eq!(at("dog", n), None);
        }
    }
    let twice = text.clone() + "\nmsgid \"cat\"\nmsgstr \"x\"\n";
    let error = Catalog::from_po(&twice).map(|_| ()).unwrap_err();
    assert!(format!("{error:#}").contains("line "), "{error:#}");
}

/// The metadata that BN accepts and refuses, among them a number with text
/// after it, which std::stoul reads.
#[test]
fn headers_follow_bn() {
    let rule = |plural: &str| {
        let line = format!("\"Plural-Forms: {plural}\\n\"");
        Catalog::from_po(&header(&line))
    };
    let default = Catalog::from_po(&header("")).unwrap();
    assert_eq!(default.forms, 2);
    assert_eq!(default.rule.eval(1), Some(0));
    assert_eq!(default.rule.eval(2), Some(1));
    assert_eq!(rule("nplurals=2junk; plural=n!=1;").unwrap().forms, 2);
    for bad in [
        "nplurals=-1; plural=0;",
        "nplurals=99999999999999999999; plural=0;",
        "nplurals=2; plural=n!=1 junk;",
        "nplurals=0; plural=0;",
        "nplurals=9; plural=0;",
        "nplurals=INTEGER; plural=EXPRESSION;",
        "nplurals=2; plural=0",
    ] {
        assert!(rule(bad).is_err(), "{bad}");
    }
    let three = header("\"Plural-Forms: nplurals=3; plural=0;\\n\"")
        + "msgid \"a\"\nmsgid_plural \"as\"\nmsgstr[0] \"b\"\nmsgstr[1] \"c\"\n";
    assert!(Catalog::from_po(&three).is_err());
    let latin = header("").replace("UTF-8", "ISO-8859-1");
    assert!(Catalog::from_po(&latin).is_err());
}

/// The one real catalogue in the tree has equal contents as PO and as MO.
#[test]
fn arcana_po_and_mo_are_equal() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods/Arcana_BN/lang");
    let po = std::fs::read_to_string(dir.join("ko.po")).unwrap();
    let po = one(Catalog::from_po(&po).unwrap());
    let mo = std::fs::read(dir.join("ko.mo")).unwrap();
    let mo = one(Catalog::from_mo(&mo).unwrap());
    assert_eq!(po.len(), 4988);
    assert!(po.table() == mo.table());
    assert_eq!(
        get(&mo, None, "Pattern Scroll (Consecrate)", Some(1)),
        Some("양식 두루마리 (축성)")
    );
}
