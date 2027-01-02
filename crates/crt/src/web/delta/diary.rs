//! Spectators must never see personal diary entries, drafts, or confirmations.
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

fn assert_redacted(frame: &Value, expected_player: &Value, secrets: &[&str]) {
    let raw = frame.to_string();
    for secret in secrets {
        assert!(!raw.contains(secret), "leaked {secret:?} in {raw}");
    }
    assert_eq!(frame["mode"], "move");
    assert_eq!(frame["editing"], false);
    assert_eq!(frame["map"], true);
    assert_eq!(frame["scrollable"], false);
    assert_eq!(frame["scene"]["player"], *expected_player);
    assert!(frame.get("list").is_none());
    assert!(frame["screen"]["body"].as_array().unwrap().is_empty());
    for name in ["actions", "navigation"] {
        assert!(frame[name].as_array().unwrap().is_empty());
    }
}

/// What: spectators (`?role=watch`) must never receive diary drafts, saved
/// entries, appended text, search filters, or delete confirmation passages in
/// either incremental deltas or fresh welcome snapshots, while the owner keeps
/// full access. Why: #578 exposed private diary entries and unsent drafts to
/// watchers. How: drive the diary panel in KO and EN via production `Command`
/// and `Input` paths, comparing owner frames with connected and fresh watchers.
#[test]
fn diary_entries_and_drafts_stay_out_of_full_and_incremental_spectator_frames() {
    for (language, draft, appended, filter) in [
        (
            Language::En,
            "PRIVATE_DIARY_DRAFT_578",
            "PRIVATE_DIARY_APPEND_578",
            "PRIVATE_DIARY_FILTER_578",
        ),
        (
            Language::Ko,
            "비밀-일지-초안-578",
            "비밀-덧붙임-초안-578",
            "비밀-일지-검색-578",
        ),
    ] {
        let mut game = shelter();
        let mut table = Table::new(&game);
        let mut viewer = SceneEncoder::new();
        let mut owner = SceneEncoder::new();
        let frame = |game: &Session| Snapshot::for_web(game, Default::default(), language);
        let secrets = [draft, appended, filter];

        let baseline = watch(&mut viewer, &frame(&game));
        let expected_player = baseline["scene"]["player"].clone();
        let _ = owner.encode(&frame(&game));

        let check_private = |viewer: &mut SceneEncoder, game: &Session| {
            let snap = frame(game);
            let delta = watch(viewer, &snap);
            let welcome = watch(&mut SceneEncoder::new(), &snap);
            assert_eq!(delta["scene"]["delta"], true);
            assert!(welcome["scene"].get("delta").is_none());
            assert_redacted(&delta, &expected_player, &secrets);
            assert_redacted(&welcome, &expected_player, &secrets);
        };

        // Opening an empty diary panel stays private for spectators.
        table.done(Command::Panel { id: "diary".into() }, &mut game);
        let opened_owner = serde_json::to_value(owner.encode(&frame(&game))).unwrap();
        assert_eq!(opened_owner["list"]["id"], "diary");
        check_private(&mut viewer, &game);

        // Creating a page and typing an unsent draft stays private.
        table.press(Input::Char('n'), &mut game);
        table.press(Input::Char('e'), &mut game);
        table.done(Command::Text { text: draft.into() }, &mut game);
        let drafting_owner = serde_json::to_value(owner.encode(&frame(&game))).unwrap();
        assert_eq!(drafting_owner["editing"], true);
        assert_eq!(drafting_owner["list"]["edit"]["text"], draft);
        check_private(&mut viewer, &game);

        // Pressing Enter saves the entry; rows, passage, and screen stay private.
        table.press(Input::Enter, &mut game);
        let saved_owner = serde_json::to_value(owner.encode(&frame(&game))).unwrap();
        assert_eq!(saved_owner["editing"], false);
        assert!(saved_owner["list"]["rows"].to_string().contains(draft));
        assert!(saved_owner["list"]["passage"].to_string().contains(draft));
        check_private(&mut viewer, &game);

        // Appending text keeps both the draft and saved result private.
        table.press(Input::Char('a'), &mut game);
        table.done(
            Command::Text {
                text: appended.into(),
            },
            &mut game,
        );
        let appending_owner = serde_json::to_value(owner.encode(&frame(&game))).unwrap();
        assert_eq!(appending_owner["editing"], true);
        assert_eq!(appending_owner["list"]["edit"]["text"], appended);
        check_private(&mut viewer, &game);

        table.press(Input::Enter, &mut game);
        let appended_owner = serde_json::to_value(owner.encode(&frame(&game))).unwrap();
        assert!(appended_owner["list"]["passage"]
            .to_string()
            .contains(appended));
        check_private(&mut viewer, &game);

        // Filtering inside the diary keeps the query private.
        table.press(Input::Char('/'), &mut game);
        table.done(
            Command::Text {
                text: filter.into(),
            },
            &mut game,
        );
        let filter_owner = serde_json::to_value(owner.encode(&frame(&game))).unwrap();
        assert_eq!(filter_owner["list"]["filter"], filter);
        check_private(&mut viewer, &game);
        table.press(Input::Esc, &mut game);

        // Delete confirmation includes the page passage and stays private.
        table.press(Input::Char('d'), &mut game);
        let confirm_owner = serde_json::to_value(owner.encode(&frame(&game))).unwrap();
        assert_eq!(confirm_owner["list"]["id"], "diary");
        assert!(confirm_owner["list"]["passage"].to_string().contains(draft));
        check_private(&mut viewer, &game);

        // Cancelling confirmation and closing the diary emit no diary text.
        table.press(Input::Esc, &mut game);
        check_private(&mut viewer, &game);
        table.press(Input::Esc, &mut game);
        let closed = watch(&mut viewer, &frame(&game));
        let closed_raw = closed.to_string();
        for secret in &secrets {
            assert!(
                !closed_raw.contains(secret),
                "leaked {secret:?} after close in {closed_raw}"
            );
        }
        assert_eq!(closed["mode"], "move");
        assert_eq!(closed["editing"], false);
        assert!(closed.get("list").is_none());
    }
}
