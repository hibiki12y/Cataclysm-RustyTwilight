//! The character limit applies to the survivor's words before localization.
use super::*;
use crate::view::snapshot::Snapshot;
use serde_json::json;

/// Fill both editors with four-byte characters and a distinct final glyph.
/// Verify the draft, full bilingual message, web log, save and replay.
#[test]
fn a_full_unicode_sentence_keeps_its_last_character_in_both_languages() {
    let text = format!("{}🚩", "🧭".repeat(127));
    assert_eq!(text.len(), 512);
    for key in ['b', 'O'] {
        let mut game = shelter();
        let mut table = Table::new(&game);
        open(&mut game, &mut table);
        select(&mut game, &mut table, key);
        table.done(Command::Text { text: text.clone() }, &mut game);
        let mut game = reload(&game);
        assert_eq!(game.text_field().unwrap().text, text);
        table.press(Input::Enter, &mut game);
        let loaded = reload(&game);
        assert_same(&game, &loaded, "maximum-length speech");
        assert_same(&game, &replayed(&game), "replayed maximum-length speech");
        for language in [Language::Ko, Language::En] {
            let expected = if key == 'b' {
                language
                    .text(
                        &format!("“{text}” 하고 외칩니다."),
                        &format!("You yell \"{text}\""),
                    )
                    .to_owned()
            } else {
                text.clone()
            };
            assert!(loaded
                .visible_messages()
                .any(|(_, entry)| entry.message.text(language) == expected));
            let frame = Snapshot::for_web(&loaded, Default::default(), language);
            assert!(frame.messages.iter().any(|entry| entry.text == expected));
        }
    }
}

/// Check the same validation used by saved reports and history. Long
/// messages must not bypass the old limit by imitating only one translation.
#[test]
fn only_an_exact_bilingual_yell_gets_room_for_the_extra_words() {
    let words = "🧭".repeat(128);
    let other = "🚩".repeat(128);
    let saved = |ko: &str, en: &str| {
        json!({
            "tone": "plain",
            "ko": format!("“{ko}” 하고 외칩니다."),
            "en": format!("You yell \"{en}\""),
        })
    };
    let valid = |value| serde_json::from_value::<Message>(value).unwrap().valid();
    assert!(valid(saved(&words, &words)));
    assert!(!valid(saved(&words, &other)));
    let mut tagged = saved(&words, &words);
    tagged["zone"] = json!(1);
    assert!(!valid(tagged));
    let mut tinted = saved(&words, &words);
    tinted["tone"] = json!("warn");
    assert!(!valid(tinted));
    for bad in [format!("{words}x"), format!("{}\u{202e}", "🧭".repeat(127))] {
        assert!(!valid(saved(&bad, &bad)));
    }
    let long = "a".repeat(513);
    let regular = Message::new(Tone::Plain, &long, &long);
    assert_eq!(regular.text(Language::En).len(), 512);
    assert!(!valid(json!({"tone": "plain", "ko": long, "en": long})));
}
