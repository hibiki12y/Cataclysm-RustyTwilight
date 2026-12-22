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
