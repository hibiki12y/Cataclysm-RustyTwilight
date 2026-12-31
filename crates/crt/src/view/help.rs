//! `help::display_help`: the topics of BN's `data/help/texts.json`.
//!
//! `help_texts.json` keeps the English texts beside the Korean ones of
//! `lang/po/ko.po`. The topic on game directories is left out: a player in
//! a browser has no such directories.

use std::sync::OnceLock;

use anyhow::ensure;
use serde::Deserialize;

use super::{
    panels::{ListPanel, PanelRow, Passage},
    Language,
};
use crate::controls::{
    panels::{Deed, PanelDef, Step, SELECT},
    PanelMenu, Session,
};

pub(crate) const PANEL: PanelDef = PanelDef {
    id: "help",
    key: None,
    label: ("도움말", "Help"),
    available: |game| game.mission.scenario_world(),
    open: |_| Step::Free,
    content,
    choose,
};

/// The row id of the visible help topic bound to `key`, matching BN's
/// `help::display_help` (case-insensitive for letters).
pub(crate) fn shortcut(game: &Session, key: char) -> Option<u64> {
    let menu = game.panel()?;
    if menu.id != PANEL.id
        || menu.edit.is_some()
        || menu.cursor.is_some()
        || !menu.pages.is_empty()
        || !key.is_ascii_alphanumeric()
    {
        return None;
    }
    let wanted = key.to_ascii_lowercase();
    let row = topics()
        .iter()
        .position(|topic| topic.key == wanted)
        .map(|index| (index + 1) as u64)?;
    if !menu.filter.trim().is_empty() && !super::panels::visible(game).contains(&row) {
        return None;
    }
    Some(row)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Topic {
    key: char,
    en: String,
    ko: String,
    /// English and Korean. The Korean text is empty for a drawn part.
    text: Vec<[String; 2]>,
}

fn topics() -> &'static [Topic] {
    static TOPICS: OnceLock<Vec<Topic>> = OnceLock::new();
    TOPICS.get_or_init(|| {
        serde_json::from_str(include_str!("help_texts.json")).expect("the help texts are valid")
    })
}

/// `help::get_dir_grid` with the default movement keys.
const DIRECTIONS: &str = "\
<k>y</k>  <k>k</k>  <k>u</k>   <k>7</k>  <k>8</k>  <k>9</k>
 \\ | /     \\ | /
  \\|/       \\|/
<k>h</k>--<k>.</k>--<k>l</k>   <k>4</k>--<k>5</k>--<k>6</k>
  /|\\       /|\\
 / | \\     / | \\
<k>b</k>  <k>j</k>  <k>n</k>   <k>1</k>  <k>2</k>  <k>3</k>";

/// `get_note_color_names`: the prefix of a map note and its colour.
const NOTE_COLORS: [(&str, &str, &str, &str); 15] = [
    ("br", "brown", "갈색", "brown"),
    ("lg", "light_gray", "밝은 회색", "light gray"),
    ("dg", "dark_gray", "어두운 회색", "dark gray"),
    ("r", "light_red", "밝은 빨강", "light red"),
    ("R", "red", "빨강", "red"),
    ("g", "light_green", "밝은 초록", "light green"),
    ("G", "green", "초록", "green"),
    ("b", "light_blue", "밝은 파랑", "light blue"),
    ("B", "blue", "파랑", "blue"),
    ("W", "white", "흰색", "white"),
    ("C", "cyan", "청록", "cyan"),
    ("c", "light_cyan", "밝은 청록", "light cyan"),
    ("P", "pink", "분홍", "pink"),
    ("m", "magenta", "자홍", "magenta"),
    ("Y", "yellow", "노랑", "yellow"),
];

/// BN's default keys behind the `<press_...>` marks. The browser puts the
/// player's own keys there; this is for a screen that shows plain text.
const KEYS: [(&str, &str); 34] = [
    ("DOWN", "j"),
    ("LEFT", "h"),
    ("RIGHT", "l"),
    ("UP", "k"),
    ("apply", "a"),
    ("butcher", "B"),
    ("close", "c"),
    ("compare", "I"),
    ("construction", "*"),
    ("control_vehicle", "^"),
    ("craft", "&"),
    ("eat", "E"),
    ("examine", "e"),
    ("fire", "f"),
    ("inventory", "i"),
    ("listitems", "V"),
    ("look", ";"),
    ("open", "o"),
    ("pause", "."),
    ("pick_style", "_"),
    ("pickup", "g"),
    ("player_data", "@"),
    ("read", "R"),
    ("reload", "r"),
    ("safemode", "!"),
    ("select_fire_mode", "F"),
    ("sleep", "$"),
    ("smash", "s"),
    ("sort_armor", "+"),
    ("take_off", "T"),
    ("throw", "t"),
    ("unload", "U"),
    ("wear", "W"),
    ("wield", "w"),
];

/// The text of one paragraph with BN's marks for colours and keys.
fn marked(source: &[String; 2], language: Language) -> String {
    match source[0].as_str() {
        "<HELP_DRAW_DIRECTIONS>" => DIRECTIONS
            .replace("<k>", "<color_light_blue>")
            .replace("</k>", "</color>"),
        "<DRAW_NOTE_COLORS>" => {
            let names = NOTE_COLORS.iter().map(|(prefix, color, ko, en)| {
                let name = language.text(ko, en);
                format!("<color_{color}>{prefix}</color>:{name}")
            });
            let names = names.collect::<Vec<_>>().join(", ");
            format!("{}{names}", language.text("메모 색상: ", "Note colors: "))
        }
        _ => language.text(&source[1], &source[0]).to_owned(),
    }
}

/// The same text without marks.
fn plain(marked: &str) -> String {
    let mut out = String::with_capacity(marked.len());
    let mut rest = marked;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let mark = rest.find('>').map(|end| &rest[..=end]);
        let key = mark
            .and_then(|mark| mark.strip_prefix("<press_")?.strip_suffix('>'))
            .map(|id| KEYS.iter().find(|(known, _)| *known == id));
        match (mark, key) {
            (Some(mark), Some(Some((_, key)))) => {
                out.push_str(key);
                rest = &rest[mark.len()..];
            }
            (Some(mark), _) if mark == "</color>" || mark.starts_with("<color_") => {
                rest = &rest[mark.len()..];
            }
            // A plain "less than", as in the map symbols.
            _ => {
                out.push('<');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn content(_: &Session, menu: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let mut list = ListPanel::new(PANEL.id, tr("도움말", "HELP"));
    let page = menu.pages.last().and_then(|page| page.key.checked_sub(1));
    let page = page.and_then(|page| usize::try_from(page).ok());
    if let Some(topic) = page.and_then(|page| topics().get(page)) {
        list.title = tr(&topic.ko, &topic.en).to_owned();
        let marked: Vec<_> = topic.text.iter().map(|t| marked(t, language)).collect();
        list.passage = Some(Passage {
            paragraphs: marked
                .iter()
                .flat_map(|text| text.lines())
                .map(plain)
                .collect(),
            words: [tr("줄", "Line").into(), tr("쪽", "Page").into()],
            marked,
            ..Passage::default()
        });
        return list;
    }
    list.rows = (1..)
        .zip(topics())
        .map(|(id, topic)| {
            PanelRow::new(id, [topic.key.into(), tr(&topic.ko, &topic.en).to_owned()])
        })
        .collect();
    list.action('.', tr("읽기", "Read"));
    list
}

fn choose(_: &mut Session, row: u64, deed: &Deed) -> anyhow::Result<Step> {
    ensure!(
        matches!(deed, Deed::Act('.' | SELECT)),
        "the help only shows its topics"
    );
    ensure!(
        (1..=topics().len() as u64).contains(&row),
        "no such help topic"
    );
    Ok(match deed {
        Deed::Act('.') => Step::Page(row),
        _ => Step::Free,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use serde_json::Value;

    use super::*;

    /// What: the copied help against BN's file. Why: the file lies outside
    /// the build of the server, so a later change of BN would go unnoticed.
    /// How: compare each English text, and the marks of each translation.
    #[test]
    fn the_topics_are_those_of_bright_nights() {
        let source: Vec<Value> =
            serde_json::from_str(include_str!("../../../../data/help/texts.json")).unwrap();
        let known: Vec<_> = source
            .iter()
            .filter(|topic| topic["messages"][0] != "<GAME_DIRECTORIES>")
            .collect();
        assert_eq!(known.len(), topics().len());
        let marks = |text: &str| -> BTreeSet<String> {
            let marks = text.split('<').skip(1).filter_map(|t| t.split_once('>'));
            marks.map(|(mark, _)| mark.to_owned()).collect()
        };
        for (topic, source) in topics().iter().zip(known) {
            let name = source["name"].as_str().unwrap();
            assert!(name.starts_with(&format!("<{}", topic.key)), "{name}");
            assert!(name.ends_with(&format!(">: {}", topic.en)), "{name}");
            // The menu writes the key itself.
            assert!(!topic.ko.contains(['<', '>']), "{}", topic.ko);
            let texts: Vec<_> = topic.text.iter().map(|[en, _]| en.as_str()).collect();
            let messages = source["messages"].as_array().unwrap();
            assert_eq!(
                texts,
                messages
                    .iter()
                    .map(|m| m.as_str().unwrap())
                    .collect::<Vec<_>>()
            );
            for text in &topic.text {
                if !text[1].is_empty() {
                    assert_eq!(marks(&text[0]), marks(&text[1]), "{}", text[0]);
                }
                for language in [Language::Ko, Language::En] {
                    let plain = plain(&marked(text, language));
                    for mark in ["<press_", "<color_", "</color>", "_DRAW_"] {
                        assert!(!plain.contains(mark), "{plain}");
                    }
                }
            }
        }
    }

    /// What: the F1 menu of a new survivor names each action once. Why: two
    /// different ones were called Wait (#185). How: compare the labels.
    #[test]
    fn the_menu_has_no_two_waits() {
        let game = crate::client::tests::shelter();
        for (language, name) in [(Language::En, "Wait"), (Language::Ko, "기다리기")] {
            let choices = language.choices(&game);
            let waits = choices.iter().filter(|item| item.label == name);
            assert_eq!(waits.count(), 1);
        }
    }
}
