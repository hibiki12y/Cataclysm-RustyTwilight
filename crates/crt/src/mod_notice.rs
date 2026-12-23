//! Name the game options of the active mods that have no effect in CRT.

use crt_core::Catalog;
use unicode_width::UnicodeWidthStr;

use crate::view::Language;

/// The narrowest terminal the client supports.
const COLUMNS: usize = 56;

/// Korean and English headings.
const UNAPPLIED: (&str, &str) = (
    "아직 효과가 없는 모드 옵션:",
    "Mod options without an effect yet:",
);
const IGNORED: (&str, &str) = (
    "형식이 맞지 않아 무시한 모드 옵션:",
    "Mod options ignored for a wrong type:",
);

#[cfg(any(feature = "lua", test))]
const HOOKS: (&str, &str) = (
    "아직 부르지 않는 Lua 훅:",
    "Lua hooks not called yet:",
);

/// Name the hooks that mods registered and CRT does not call yet, by mod.
#[cfg(feature = "lua")]
pub(crate) fn print_hooks(waiting: &[(&str, Vec<&str>)], language: Language) {
    for line in hook_lines(waiting, language) {
        eprintln!("{line}");
    }
}

#[cfg(any(feature = "lua", test))]
fn hook_lines(waiting: &[(&str, Vec<&str>)], language: Language) -> Vec<String> {
    if waiting.is_empty() {
        return vec![];
    }
    let mut text = vec![language.text(HOOKS.0, HOOKS.1).to_owned()];
    for (id, names) in waiting {
        text.extend(lines(&format!("{id}:"), names));
    }
    text
}

/// Print the notice once, before the client takes over the terminal.
/// Standard output stays free for the replay report.
pub(crate) fn print(data: &Catalog, scripts: &[String], language: Language) {
    let options = data.options();
    let unapplied = options.without_effect(scripts).map(|(name, _)| name);
    for (heading, names) in [
        (UNAPPLIED, unapplied.collect::<Vec<_>>()),
        (IGNORED, options.ignored().collect()),
    ] {
        for line in lines(language.text(heading.0, heading.1), &names) {
            eprintln!("{line}");
        }
    }
}

/// A heading and the names, broken between names.
fn lines(heading: &str, names: &[&str]) -> Vec<String> {
    if names.is_empty() {
        return vec![];
    }
    let mut lines = vec![heading.to_owned()];
    let mut row = String::new();
    for (i, name) in names.iter().enumerate() {
        let comma = if i + 1 < names.len() { "," } else { "" };
        if !row.is_empty() && row.width() + 1 + name.width() + comma.len() > COLUMNS {
            lines.push(std::mem::take(&mut row));
        }
        if !row.is_empty() {
            row.push(' ');
        }
        row.push_str(name);
        row.push_str(comma);
    }
    lines.push(row);
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mods can register many hooks that CRT does not call, with names of up
    /// to 35 characters. Check both languages at the smallest width, that
    /// each mod and name is complete and that no mod prints nothing.
    #[test]
    fn waiting_hooks_wrap_whole_at_the_smallest_width() {
        let names = vec![
            "on_character_get_consume_values",
            "on_monster_get_examine_menu_entries",
            "on_shoot",
            "on_throw",
        ];
        let waiting = [("first", names.clone()), ("second", vec!["on_shoot"])];
        for (language, heading) in [(Language::Korean, HOOKS.0), (Language::English, HOOKS.1)] {
            assert!(hook_lines(&[], language).is_empty());
            let text = hook_lines(&waiting, language);
            assert_eq!(text[0], heading);
            assert!(text.iter().all(|l| l.width() <= COLUMNS), "{text:?}");
            assert_eq!(text[1], "first:");
            assert_eq!(text[text.len() - 2..], ["second:", "on_shoot"]);
            let first = text[2..text.len() - 2].join(" ");
            assert_eq!(first.split(", ").collect::<Vec<_>>(), names);
        }
    }

    /// The notice appears in a plain terminal. Check that no line is wider
    /// than the smallest window in either language, that every name is
    /// complete and that nothing is printed when there is nothing to say.
    #[test]
    fn names_wrap_whole_at_the_smallest_width() {
        let names = [
            "BALANCED_MUTATIONS",
            "CBM_SLOTS_ENABLED",
            "FUNGUS_SPREAD_ON_FLAT_TILES_ALLOWED",
            "MON_FUNGALOID_YOUNG_SPAWN_BUBBLE_CREATURES_DIVIDER",
            "NO_NPC_FOOD",
        ];
        for heading in [UNAPPLIED.0, UNAPPLIED.1, IGNORED.0, IGNORED.1] {
            assert!(lines(heading, &[]).is_empty());
            let text = lines(heading, &names);
            assert_eq!(text[0], heading);
            assert!(text.iter().all(|l| l.width() <= COLUMNS), "{text:?}");
            assert_eq!(text[1..].join(" ").split(", ").collect::<Vec<_>>(), names);
        }
    }
}
