//! Spectators follow public chat choices and submitted speech, never drafts.
use super::{Language, SceneEncoder, Snapshot};
use crate::{
    client::{
        tests::{shelter, Table},
        Command, Input,
    },
    controls::Session,
};
use serde_json::Value;

fn watch(encoder: &mut SceneEncoder, snapshot: &Snapshot) -> Value {
    serde_json::to_value(encoder.encode_for_role(snapshot, true)).unwrap()
}

fn select(game: &mut Session<'static>, table: &mut Table, menu: &Snapshot, key: char) {
    let row = menu
        .list
        .as_ref()
        .unwrap()
        .rows
        .iter()
        .find(|row| row.shortcut == Some(key))
        .unwrap();
    table.done(row.command.clone(), game);
}

/// Compare both roles on the same snapshot, including a new viewer who
/// connects mid-sentence. Enter must publish the finished message as usual.
#[test]
fn chat_drafts_stay_out_of_full_and_incremental_spectator_frames() {
    for (key, language) in [('b', Language::Ko), ('O', Language::En)] {
        let mut game = shelter();
        let mut table = Table::new(&game);
        let mut viewer = SceneEncoder::new();
        let mut owner = SceneEncoder::new();
        let frame = |game: &Session| Snapshot::for_web(game, Default::default(), language);
        table.done(Command::Panel { id: "chat".into() }, &mut game);
        let menu = frame(&game);
        let public = watch(&mut viewer, &menu);
        let player = serde_json::to_value(owner.encode(&menu)).unwrap();
        assert_eq!(public["list"]["id"], "chat");
        assert_eq!(public["list"], player["list"]);

        select(&mut game, &mut table, &menu, key);
        let draft = "초안-delta-219";
        table.done(Command::Text { text: draft.into() }, &mut game);
        let editing = frame(&game);
        let player = serde_json::to_value(owner.encode(&editing)).unwrap();
        assert_eq!(player["editing"], true);
        assert_eq!(player["list"]["edit"]["text"], draft);
        let delta = watch(&mut viewer, &editing);
        let welcome = watch(&mut SceneEncoder::new(), &editing);
        assert_eq!(delta["scene"]["delta"], true);
        assert!(welcome["scene"].get("delta").is_none());
        for private in [delta, welcome] {
            assert!(!private.to_string().contains(draft));
            assert_eq!(private["mode"], "move");
            assert_eq!(private["editing"], false);
            assert_eq!(private["map"], true);
            assert_eq!(private["scrollable"], false);
            assert_eq!(private["scene"]["player"], public["scene"]["player"]);
            assert!(private.get("list").is_none());
            assert!(private["screen"]["body"].as_array().unwrap().is_empty());
            for name in ["actions", "navigation"] {
                assert!(private[name].as_array().unwrap().is_empty());
            }
        }

        table.press(Input::Enter, &mut game);
        let sent = watch(&mut viewer, &frame(&game));
        assert!(sent["messages"].as_array().unwrap().iter().any(|entry| {
            entry["text"]
                .as_str()
                .is_some_and(|text| text.contains(draft))
        }));
    }
}

/// Escape must return to the public menu without publishing discarded text.
/// The ordinary chat menu search is still a public list filter.
#[test]
fn cancelling_a_sentence_restores_the_public_chat_list_and_filter() {
    let mut game = shelter();
    let mut table = Table::new(&game);
    let mut viewer = SceneEncoder::new();
    let frame = |game: &Session| Snapshot::for_web(game, Default::default(), Language::En);
    table.done(Command::Panel { id: "chat".into() }, &mut game);
    let menu = frame(&game);
    select(&mut game, &mut table, &menu, 'b');
    let draft = "cancelled-voice-314";
    table.done(Command::Text { text: draft.into() }, &mut game);
    assert!(!watch(&mut viewer, &frame(&game))
        .to_string()
        .contains(draft));
    table.press(Input::Esc, &mut game);
    let restored = watch(&mut viewer, &frame(&game));
    assert_eq!(restored["list"]["id"], "chat");
    assert_eq!(restored["editing"], false);
    assert!(!restored.to_string().contains(draft));
    table.press(Input::Char('/'), &mut game);
    table.done(
        Command::Text {
            text: "Yell".into(),
        },
        &mut game,
    );
    let search = watch(&mut viewer, &frame(&game));
    assert_eq!(search["editing"], true);
    assert_eq!(search["list"]["filter"], "Yell");
    assert_eq!(search["list"]["edit"]["text"], "Yell");
}
