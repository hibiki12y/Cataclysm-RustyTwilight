use std::path::Path;

use super::*;
use crt_core::OptionValue;

fn index() -> ModIndex {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods");
    ModIndex::discover(&root).unwrap()
}

fn pages(index: &ModIndex) -> Pages<'_> {
    Pages::new(index, WorldSetup::default(), Language::En, || 7)
}

/// Each character is a key, and so are the named ones in brackets.
fn keys(pages: &mut Pages, text: &str) -> Step {
    let mut last = Step::Stay;
    let mut rest = text;
    while let Some(ch) = rest.chars().next() {
        let (key, used) = [
            ("[enter]", KeyCode::Enter),
            ("[tab]", KeyCode::Tab),
            ("[back]", KeyCode::BackTab),
            ("[esc]", KeyCode::Esc),
            ("[up]", KeyCode::Up),
            ("[down]", KeyCode::Down),
            ("[left]", KeyCode::Left),
            ("[right]", KeyCode::Right),
            ("[bs]", KeyCode::Backspace),
        ]
        .into_iter()
        .find(|(name, _)| rest.starts_with(name))
        .map_or((KeyCode::Char(ch), ch.len_utf8()), |(name, key)| {
            (key, name.len())
        });
        last = pages.press(key);
        rest = &rest[used..];
    }
    last
}

fn screen(pages: &Pages) -> String {
    pages.draw(80, 24).text(false)
}

/// Move the mark of the option page to an option.
fn mark(pages: &mut Pages, name: &str) {
    for _ in 0..200 {
        let screen = screen(pages);
        if screen
            .lines()
            .any(|line| line.contains(">>") && line.contains(name))
        {
            return;
        }
        keys(pages, "[down]");
    }
    panic!("no option {name}");
}

/// A player who only accepts must get BN's default mods, no changed option
/// and a random name. Go through the pages with the two keys that BN names.
#[test]
fn the_pages_lead_to_the_default_world() {
    let index = index();
    let mut pages = pages(&index);
    assert_eq!(pages.setup.mods[0], "bn");
    assert!(screen(&pages).contains("World Mods"), "{}", screen(&pages));
    assert_eq!(keys(&mut pages, "[tab]"), Step::Stay);
    assert_eq!(pages.page, Page::Options);
    keys(&mut pages, "[tab][tab]");
    assert!(screen(&pages).contains("randomly generated"));
    assert_eq!(keys(&mut pages, "y"), Step::Done);
    let setup = pages.setup();
    assert!(setup.options.is_empty());
    assert!(setup.name.is_some_and(|name| !name.is_empty()));
    let all = index.preselected().iter();
    assert!(all.clone().all(|id| setup.mods.contains(id)));
    // The loader must keep the order that the page shows.
    let ids: Vec<_> = setup.mods.iter().map(String::as_str).collect();
    assert!(index.resolve_existing(&ids).unwrap().ids().eq(ids));
}

/// The list takes a mod out and in again, a filter finds one by its name, and
/// the core never leaves the first place. Use the keys of BN's table.
#[test]
fn mods_move_between_the_lists() {
    let index = index();
    let mut pages = pages(&index);
    let before = pages.setup.mods.len();
    keys(&mut pages, "/magical nights[enter]");
    let text = screen(&pages);
    assert!(text.contains("Filter: magical nights"), "{text}");
    keys(&mut pages, "[enter]");
    assert_eq!(pages.setup.mods.last().unwrap(), "MagicalNights");
    assert_eq!(pages.setup.mods.len(), before + 1);
    // The load order: the last mod goes up and comes back.
    keys(&mut pages, "[right][up]");
    keys(&mut pages, "+");
    assert_ne!(pages.setup.mods.last().unwrap(), "MagicalNights");
    keys(&mut pages, "-[enter]");
    assert_eq!(pages.setup.mods.len(), before);
    // Without the core nothing is left, and no world can start.
    while pages.ordered > 0 {
        keys(&mut pages, "[up]");
    }
    keys(&mut pages, "[enter]");
    assert!(pages.setup.mods.is_empty());
    keys(&mut pages, "[tab]");
    assert_eq!(pages.page, Page::Mods);
    assert!(screen(&pages).contains("core game data"));
}

/// Arrows change an option by BN's step and go round at the ends, Enter takes
/// a number, and a value at its default is no choice.
#[test]
fn options_change_with_the_keys_of_bn() {
    let index = index();
    let mut pages = pages(&index);
    keys(&mut pages, "[tab]");
    let size = |pages: &Pages| pages.setup.options.get("CITY_SIZE").cloned();
    let id = pages.options[0].id;
    assert_eq!(id, "CITY_SIZE");
    keys(&mut pages, "[right]");
    assert_eq!(size(&pages), Some(OptionValue::Int(9)));
    keys(&mut pages, "[left]");
    assert_eq!(size(&pages), None);
    keys(&mut pages, "[enter][bs]16[enter][right]");
    assert_eq!(size(&pages), Some(OptionValue::Int(0)));
    keys(&mut pages, "[enter][bs]99[enter]");
    assert!(screen(&pages).contains("from 0 to 16"));
    assert_eq!(keys(&mut pages, "[enter]"), Step::Stay);
    assert_eq!(size(&pages), Some(OptionValue::Int(0)));
}

/// An option that a mod sets, or one that needs another, says so and keeps
/// its value. The part of the item rates opens and closes.
#[test]
fn some_options_do_not_change() {
    let index = index();
    let mut pages = pages(&index);
    keys(&mut pages, "[tab]");
    let fixed = pages.options.iter().position(|o| o.fixed.is_some());
    if let Some(i) = fixed.filter(|&i| pages.options[i].group.is_none()) {
        let name = pages.options[i].name.en.clone();
        mark(&mut pages, &name);
        keys(&mut pages, "[right]");
        assert!(screen(&pages).contains("Set by a mod"));
        keys(&mut pages, "[enter]");
    }
    let closed = pages.rows().len();
    let group = pages.options.iter().find_map(|o| o.group.clone()).unwrap();
    mark(&mut pages, &format!("+ {}", group.name.en));
    keys(&mut pages, "[enter]");
    assert!(pages.rows().len() > closed);
    keys(&mut pages, "[enter]");
    assert_eq!(pages.rows().len(), closed);
}

/// The last page refuses a name that the core refuses, a no goes back to it,
/// and a random name comes from BN's list in the language of the player.
#[test]
fn the_last_page_asks_before_it_starts() {
    let index = index();
    let mut pages = pages(&index);
    keys(&mut pages, "[tab][tab]save[tab]");
    assert!(screen(&pages).contains("reserved"), "{}", screen(&pages));
    keys(&mut pages, "[enter]d");
    assert_eq!(keys(&mut pages, "[tab]n"), Step::Stay);
    keys(&mut pages, "[back][tab]");
    assert_eq!(keys(&mut pages, "[tab]y"), Step::Done);
    assert_eq!(pages.setup.name.as_deref(), Some("saved"));
    keys(&mut pages, "*");
    assert_eq!(pages.name.text(), pages.random_name());
    assert_eq!(keys(&mut pages, "[esc]n"), Step::Stay);
    assert_eq!(keys(&mut pages, "[esc]y"), Step::Quit);
}

/// Every page and window must fit into each size that the game accepts, in
/// both languages. A row that is too wide would break the border.
#[test]
fn every_page_fits_every_screen() {
    use crate::view::{MIN_COLS, MIN_ROWS};

    let index = index();
    for language in [Language::Ko, Language::En] {
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24), (81, 25), (200, 60)] {
            let mut pages = Pages::new(&index, WorldSetup::default(), language, || 0);
            for part in ["", "?", "[esc]v", "[esc]/a", "[enter][right]", "[tab]", "?"]
                .into_iter()
                .chain(["[esc][up]", "[enter]", "[enter]", "[tab]", "[tab]"])
            {
                keys(&mut pages, part);
                let text = pages.draw(cols.into(), rows.into()).text(false);
                assert_eq!(text.lines().count(), usize::from(rows), "{part}");
                for line in text.lines() {
                    assert!(line.width() <= usize::from(cols), "{part}: {line}");
                }
                let last = text.lines().last().unwrap().trim();
                assert!(last.starts_with('└') && last.ends_with('┘'), "{text}");
            }
        }
    }
}

/// World Mods keybinding hints must show every shortcut without mid-phrase
/// truncation at 56x21, intermediate widths, and 80x24 across Korean, English,
/// and non-Korean loaded locales (`ja_JP`).
#[test]
fn world_mods_hints_fit_without_truncation() {
    use crate::view::{MIN_COLS, MIN_ROWS};

    let index = index();
    let ja = crate::translate::Tongue::from_po(
        "ja_JP",
        "msgid \"\"\nmsgstr \"\"\n\
         \"Content-Type: text/plain; charset=UTF-8\\n\"\n\
         \"Content-Transfer-Encoding: 8bit\\n\"\n\
         \"Plural-Forms: nplurals=1; plural=0;\\n\"\n",
    );
    assert_eq!(ja.locale().id, "ja_JP");

    let inner = |row: &str, cols: usize| -> String {
        assert_eq!(row.width(), cols, "{row:?}");
        assert!(row.starts_with('│') && row.ends_with('│'), "{row:?}");
        row.trim_start_matches('│')
            .trim_end_matches('│')
            .trim()
            .to_owned()
    };

    for language in [Language::Ko, Language::En, ja] {
        let pages = Pages::new(&index, WorldSetup::default(), language, || 0);
        let ko = language.korean();
        let full = if ko {
            [
                "[Shift+Tab/Tab] = 메인탭 바꾸기",
                "[←/→] = 목록 바꾸기",
                "[</>] = 모드 목록 탭 바꾸기",
                "[Enter] = 활성화 / 비활성화",
                "[?] = 단축키",
            ]
        } else {
            [
                "[Shift+Tab/Tab] = switch Main-Tab",
                "[←/→] = switch lists",
                "[</>] = switch Mod List Tab",
                "[Enter] = activate / deactivate",
                "[?] = keybindings",
            ]
        };
        let compact = if ko {
            [
                "[Shift+Tab/Tab] = 메인탭",
                "[←/→] = 목록",
                "[</>] = 모드탭",
                "[Enter] = 활성/비활성",
                "[?] = 단축키",
            ]
        } else {
            [
                "[Shift+Tab/Tab] = main tab",
                "[←/→] = lists",
                "[</>] = mod tab",
                "[Enter] = toggle",
                "[?] = keybindings",
            ]
        };

        for cols in usize::from(MIN_COLS)..=80 {
            let rows = if cols == 80 {
                24
            } else {
                usize::from(MIN_ROWS)
            };
            let screen = pages.draw(cols, rows).text(false);
            let lines: Vec<_> = screen.lines().collect();
            let first = inner(lines[rows - 7], cols);
            let second = inner(lines[rows - 6], cols);
            let joined = format!("{first} {second}");
            let has_all = |expected: &[&str; 5]| expected.iter().all(|h| joined.contains(h));
            assert!(
                has_all(&full) || has_all(&compact),
                "{language:?} {cols}x{rows}: truncated hints in {first:?} / {second:?}"
            );
            if cols == usize::from(MIN_COLS) {
                let (want_first, want_second) = if ko {
                    (
                        "[Shift+Tab/Tab] = 메인탭  [←/→] = 목록",
                        "[</>] = 모드탭  [Enter] = 활성/비활성  [?] = 단축키",
                    )
                } else {
                    (
                        "[Shift+Tab/Tab] = main tab  [←/→] = lists",
                        "[</>] = mod tab  [Enter] = toggle  [?] = keybindings",
                    )
                };
                assert_eq!(first, want_first, "{language:?} 56x21 row 1");
                assert_eq!(second, want_second, "{language:?} 56x21 row 2");
            }
            if cols == 80 {
                assert!(
                    has_all(&full),
                    "{language:?} 80x24 should keep full hints: {first:?} / {second:?}"
                );
            }
        }
    }
}
