//! What an item without a container slot holds: a sheath, a bag or a tool.
use crt_core::World;

use super::Language;

/// The number of items directly inside something.
pub(super) fn count_text(language: Language, count: usize) -> String {
    let plural = if count == 1 { "item" } else { "items" };
    language
        .text(&format!("내용물 {count}개"), &format!("{count} {plural}"))
        .to_owned()
}

/// The line of the item list for such an item. A tool names the charge of the
/// cell inside it.
pub(super) fn label(language: Language, world: &World, id: u64) -> Option<String> {
    let kind = world.instance(id)?.kind;
    let tool = world
        .item_definition(kind)
        .is_some_and(|def| matches!(def.kind.as_str(), "TOOL" | "TOOL_ARMOR"));
    let inside: Vec<_> = world.nested(id).filter(|n| n.depth == 1).collect();
    let cell = inside.iter().find_map(|n| world.battery(n.id));
    match cell.filter(|_| tool) {
        Some(cell) => Some(format!(
            "{} {}/{}",
            language.text("배터리", "Cell"),
            cell.charges,
            cell.capacity
        )),
        None => (!inside.is_empty()).then(|| count_text(language, inside.len())),
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        client::tests::checkout,
        controls::Session,
        mission::Start,
        view::{Language, View},
    };
    use serde_json::json;
    use unicode_width::UnicodeWidthStr;

    fn game() -> Session<'static> {
        game_with(json!([]))
    }

    /// The same with more carried items.
    fn game_with(more: serde_json::Value) -> Session<'static> {
        let (data, maps) = checkout();
        let holding = |kind: &str, items: serde_json::Value| json!({"typeid":kind,"contents":{"items":items}});
        let cell = holding(
            "light_battery_cell",
            json!([{"typeid":"battery","charges":40}]),
        );
        let mut inv = vec![
            holding("sheath", json!([{"typeid":"knife_combat"}])),
            holding("flashlight", json!([cell])),
        ];
        inv.extend(more.as_array().unwrap().iter().cloned());
        let raw = json!({"turn": 43200, "player": {"name": "Held", "str_max": 8,
            "dex_max": 8, "int_max": 8, "per_max": 8, "stamina": 8000,
            "worn": [{"typeid":"backpack"}],
            "inv": inv}});
        let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
        let start = Start {
            campaign: true,
            seed: Some(42),
            bn_import: Some(&save),
            ..Default::default()
        };
        Session::new(start.build(data, Some(maps)).unwrap())
    }

    /// Every frame of a list, one for each selected row, in both languages at
    /// both sizes. Nothing may be cut off at the edge.
    fn frames(game: &mut Session, language: Language, cols: u16, rows: u16) -> String {
        let view = View {
            language,
            color: false,
        };
        let mut all = String::new();
        for _ in 0..3 {
            let frame = view.frame(game, cols, rows);
            assert!(frame.lines().count() <= usize::from(rows), "{frame}");
            for line in frame.lines() {
                assert!(line.width() <= usize::from(cols), "{line:?}\n{frame}");
            }
            all.push_str(&frame);
            game.key('j').unwrap();
        }
        all
    }

    /// An imported sheath and flashlight keep what BN had in them. Select each
    /// row of the carried items: the sheath counts its item and the flashlight
    /// names the charge of its cell. The container list counts both.
    #[test]
    fn imported_holders_show_what_is_inside() {
        for language in [Language::Ko, Language::En] {
            for (cols, rows) in [(56, 21), (80, 24)] {
                let mut carried = game();
                carried.key(';').unwrap();
                let text = frames(&mut carried, language, cols, rows);
                for (ko, en) in [("내용물 1개", "1 item"), ("배터리 40/", "Cell 40/")] {
                    assert!(text.contains(language.text(ko, en)), "{text}");
                }
                let mut list = game();
                list.open_panel("containers").unwrap();
                let view = View {
                    language,
                    color: false,
                };
                let frame = view.frame(&list, cols, rows);
                assert!(
                    frame.lines().all(|l| l.width() <= usize::from(cols)),
                    "{frame}"
                );
                let count = language.text("내용물 1개", "1 item");
                assert!(frame.matches(count).count() >= 2, "{frame}");
            }
        }
    }

    /// What: a list names what a holster holds, counts what a pouch holds and
    /// shows the charge of a flashlight. Why: BN tells a full pouch from an
    /// empty one and names the charge before the item is opened. How: import
    /// an empty pouch and one with two magazines beside the sheath and the
    /// flashlight, and read their names and amounts in both languages.
    #[test]
    fn names_and_amounts_tell_what_is_inside() {
        let magazine = json!({"typeid":"m1911mag"});
        let game = game_with(json!([
            {"typeid":"legpouch_large"},
            {"typeid":"legpouch_large","contents":{"items":[magazine, magazine]}},
        ]));
        let world = &game.mission.world;
        let shown = |language, kind: &str| {
            let view = View {
                language,
                color: false,
            };
            let found = world
                .instances()
                .filter(|it| world.item_id(it.kind) == kind);
            found
                .map(|it| {
                    let name = view.listed_name(&game.mission, it).to_string();
                    (name, view.item_quantity(&game.mission, it))
                })
                .collect::<Vec<_>>()
        };
        let row = |name: &str, amount: &str| (name.to_owned(), amount.to_owned());
        assert_eq!(
            shown(Language::En, "sheath"),
            [row("combat knife (sheath)", "×1")]
        );
        let (ko, en) = (Language::Ko, Language::En);
        assert_eq!(shown(en, "flashlight")[0].1, "40/100");
        assert_eq!(shown(ko, "flashlight")[0].1, "40/100");
        let empty = row("leg magazine pouch", "×1");
        assert_eq!(
            shown(en, "legpouch_large"),
            [empty, row("leg magazine pouch with 2 items", "×1")]
        );
        let names = shown(ko, "legpouch_large");
        assert_eq!(names[1].0, format!("{} 2 개", names[0].0));
    }
}
