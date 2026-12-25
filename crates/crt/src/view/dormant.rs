//! The effects without behaviour as list data.
use super::{
    effects,
    panels::{ListPanel, PanelRow},
    Language,
};
use crate::controls::{PanelMenu, Session};
use crt_core::DormantEffect;

/// The name of the effect on a screen. An effect that CRT knows has words in
/// both languages. Another one localizes BN's English name through the active
/// translation catalog, or keeps its id when BN gives it none.
fn name(language: Language, effect: &DormantEffect<'_>) -> String {
    match effects::name(language, effect.id, effect.intensity) {
        known if known != effect.id => known.to_owned(),
        _ => match effect.name {
            Some(raw) => language.translate_inline_owned(raw, None, None, None),
            None => effect.id.to_owned(),
        },
    }
}

pub(crate) fn list(game: &Session, _: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let mut list = ListPanel::new("dormant-effects", tr("동작 없는 효과", "Dormant effects"));
    list.rows = game
        .mission
        .world
        .dormant_effects()
        .filter(|effect| !effect.hidden)
        .map(|effect| {
            let part = match effect.part {
                "num_bp" => tr("전신", "Whole body"),
                part => effects::part(language, part),
            };
            let time = effect.remaining_seconds.map_or_else(
                || tr("영구", "Permanent").into(),
                |seconds| format!("{seconds}s"),
            );
            let cells = [
                name(language, &effect),
                part.to_owned(),
                format!("×{}", effect.intensity),
                time,
            ];
            let mut row = PanelRow::new(effect.key, cells);
            row.detail = tr(
                "아직 동작이 없습니다. 시간만 흐릅니다.",
                "It does nothing yet. Only its time passes.",
            )
            .into();
            row.terms.push(effect.id.into());
            row
        })
        .collect();
    list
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

    fn game(effects: serde_json::Value) -> Session<'static> {
        let (data, maps) = checkout();
        let raw = json!({"turn": 43200, "player": {"name": "Dormant", "str_max": 8,
            "dex_max": 8, "int_max": 8, "per_max": 8, "stamina": 8000, "effects": effects}});
        let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
        let start = Start {
            campaign: true,
            seed: Some(42),
            bn_import: Some(&save),
            ..Default::default()
        };
        Session::new(start.build(data, Some(maps)).unwrap())
    }

    /// Import a timed effect on an arm, a permanent one and one that CRT has no
    /// words for. Open the list and read every frame in both languages at both
    /// sizes: the rows, their time and the note that they do nothing.
    #[test]
    fn the_list_shows_each_effect_and_says_it_does_nothing() {
        let row = |id: &str, part: &str, duration: u32, intensity: u16| json!({"eff_type": id, "bp": part, "duration": duration, "intensity": intensity});
        let mut game = game(json!({
            "grown_of_fuse": {"4": row("grown_of_fuse", "arm_l", 40, 2)},
            "beartrap": {"8": row("beartrap", "leg_l", 1, 1)},
            "hallu": {"12": row("hallu", "num_bp", 30, 1)},
        }));
        game.open_panel("dormant-effects").unwrap();
        for language in [Language::Ko, Language::En] {
            for (cols, rows) in [(56, 21), (80, 24)] {
                let view = View {
                    language,
                    color: false,
                };
                let frame = view.frame(&game, cols, rows);
                assert!(frame.lines().count() <= usize::from(rows), "{frame}");
                for line in frame.lines() {
                    assert!(line.width() <= usize::from(cols), "{line:?}\n{frame}");
                }
                let packed: String = frame.split_whitespace().collect();
                // BN gives hallucinations no name and shows nothing.
                assert!(!packed.contains("hallu"), "{frame}");
                for (ko, en) in [
                    ("동작 없는 효과", "Dormant effects"),
                    ("Fused", "Fused"),
                    ("왼팔", "L arm"),
                    ("×2", "×2"),
                    ("40s", "40s"),
                    ("Stuck in beartrap", "Stuck in beartrap"),
                    ("영구", "Permanent"),
                    (
                        "아직 동작이 없습니다. 시간만 흐릅니다.",
                        "It does nothing yet. Only its time passes.",
                    ),
                ] {
                    let text: String = language.text(ko, en).split_whitespace().collect();
                    assert!(packed.contains(&text), "{text}\n{frame}");
                }
            }
        }
    }

    /// BN shows no effect whose level has no name, so a survivor who only has
    /// such effects has no list.
    #[test]
    fn hidden_effects_open_no_list() {
        let game = game(json!({"hallu": {"12": {"eff_type": "hallu", "bp": "num_bp",
            "duration": 30, "intensity": 1}}}));
        assert!(game.lists().all(|list| list.id != "dormant-effects"));
    }

    /// A survivor without such effects has no list at all, so an earlier game
    /// shows nothing new.
    #[test]
    fn a_game_without_them_has_no_list() {
        let mut game = game(json!({}));
        assert!(game.lists().all(|list| list.id != "dormant-effects"));
        assert!(game.open_panel("dormant-effects").is_err());
    }
}
