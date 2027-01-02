//! Spectators must never see private preference panels or active ListPanel
//! filter and text-edit drafts.
use super::{Language, SceneEncoder, Snapshot};
use crate::{
    client::{
        tests::{shelter_of, Table},
        Command, Input,
    },
    controls::{Mode, Session},
};
use serde_json::Value;

fn watch(encoder: &mut SceneEncoder, snapshot: &Snapshot) -> Value {
    serde_json::to_value(encoder.encode_for_role(snapshot, true)).unwrap()
}

fn assert_redacted(frame: &Value, expected_player: &Value, secret: &str) {
    let raw = frame.to_string();
    assert!(!raw.contains(secret), "leaked {secret:?} in {raw}");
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

/// What: spectators (`?role=watch`) must never receive live `/` filter drafts
/// or committed filters (`list.edit.text`, `list.filter`, `screen.body`) on
/// general server-side `ListPanel`s (`help`, `use-item`), while unfiltered
/// panels remain public and the owner keeps full view. Why: #661 leaked live
/// filter drafts on general `ListPanel`s in both incremental deltas and fresh
/// `welcome` snapshots. How: drive `help` and `use-item` via production
/// `Command` and `Input` paths on fixed seeds `424242` (EN) and `181` (KO),
/// checking connected and fresh spectators before filtering, during typing,
/// after Enter, and after closing.
#[test]
fn general_list_panel_filters_stay_out_of_full_and_incremental_spectator_frames() {
    let cases = [
        (
            Language::En,
            424_242,
            [
                ("help", "SECRET_HELP_FILTER"),
                ("use-item", "SECRET_USE_FILTER"),
            ],
        ),
        (
            Language::Ko,
            181,
            [
                ("help", "비밀-도움말-필터-661"),
                ("use-item", "비밀-물품사용-필터-661"),
            ],
        ),
    ];

    for (language, seed, panels) in cases {
        let mut game = shelter_of(seed);
        let mut table = Table::new(&game);
        let mut viewer = SceneEncoder::new();
        let mut owner = SceneEncoder::new();
        let frame = |game: &Session| Snapshot::for_web(game, Default::default(), language);

        let baseline = watch(&mut viewer, &frame(&game));
        let expected_player = baseline["scene"]["player"].clone();
        let _ = owner.encode(&frame(&game));

        let check_redacted = |viewer: &mut SceneEncoder, game: &Session, secret: &str| {
            let snap = frame(game);
            let delta = watch(viewer, &snap);
            let welcome = watch(&mut SceneEncoder::new(), &snap);
            assert_eq!(delta["scene"]["delta"], true);
            assert!(welcome["scene"].get("delta").is_none());
            assert_redacted(&delta, &expected_player, secret);
            assert_redacted(&welcome, &expected_player, secret);
        };

        for (panel_id, secret) in panels {
            table.done(
                Command::Panel {
                    id: panel_id.into(),
                },
                &mut game,
            );
            let opened_snap = frame(&game);
            let opened_owner = serde_json::to_value(owner.encode(&opened_snap)).unwrap();
            assert_eq!(opened_owner["list"]["id"], panel_id);
            assert_eq!(opened_owner["editing"], false);

            // Without a filter or active edit, general panels remain visible.
            let opened_delta = watch(&mut viewer, &opened_snap);
            let opened_welcome = watch(&mut SceneEncoder::new(), &opened_snap);
            assert_eq!(opened_delta["list"]["id"], panel_id);
            assert_eq!(opened_welcome["list"]["id"], panel_id);
            assert_eq!(opened_delta["editing"], false);

            // Opening `/` immediately hides the panel before any text is typed,
            // and typing a secret filter stays redacted while the owner sees
            // list.edit.text, list.filter, and screen.body.
            table.done(Command::Key { key: '/' }, &mut game);
            check_redacted(&mut viewer, &game, secret);

            table.done(
                Command::Text {
                    text: secret.into(),
                },
                &mut game,
            );
            let drafting_snap = frame(&game);
            let drafting_owner = serde_json::to_value(owner.encode(&drafting_snap)).unwrap();
            assert_eq!(drafting_owner["editing"], true);
            assert_eq!(drafting_owner["list"]["id"], panel_id);
            assert_eq!(drafting_owner["list"]["edit"]["text"], secret);
            assert_eq!(drafting_owner["list"]["filter"], secret);
            assert!(drafting_owner["screen"]["body"]
                .to_string()
                .contains(secret));
            check_redacted(&mut viewer, &game, secret);

            // Pressing Enter keeps the committed filter active for the player;
            // spectators must still receive neither list.filter nor screen.body.
            table.press(Input::Enter, &mut game);
            let applied_snap = frame(&game);
            let applied_owner = serde_json::to_value(owner.encode(&applied_snap)).unwrap();
            assert_eq!(applied_owner["editing"], false);
            assert!(applied_owner["list"].get("edit").is_none());
            assert_eq!(applied_owner["list"]["filter"], secret);
            check_redacted(&mut viewer, &game, secret);

            while game.mode != Mode::Move {
                table.press(Input::Esc, &mut game);
            }
            let closed = watch(&mut viewer, &frame(&game));
            assert!(!closed.to_string().contains(secret));
            assert_eq!(closed["mode"], "move");
            assert_eq!(closed["editing"], false);
            assert!(closed.get("list").is_none());
        }
    }
}

/// What: personal preference `ListPanel`s (`options`, `auto_notes`,
/// `distractions`) and their `/` filter drafts stay completely private from
/// connected and freshly connected `?role=watch` spectators while the owner
/// keeps full access. Why: #661 exposed personal configuration panels and
/// their live filter drafts to watchers. How: drive all three preference
/// panels via production `Command` and `Input` paths on fixed seeds `424242`
/// (EN) and `181` (KO).
#[test]
fn personal_preference_panels_and_filters_stay_private_for_spectators() {
    let cases = [
        (
            Language::En,
            424_242,
            [
                ("options", "SECRET_OPT_FILTER"),
                ("auto_notes", "SECRET_AUTONOTE_FILTER"),
                ("distractions", "SECRET_DISTRACT_FILTER"),
            ],
        ),
        (
            Language::Ko,
            181,
            [
                ("options", "비밀-설정-필터-661"),
                ("auto_notes", "비밀-자동메모-필터-661"),
                ("distractions", "비밀-중단-필터-661"),
            ],
        ),
    ];

    for (language, seed, panels) in cases {
        let mut game = shelter_of(seed);
        let mut table = Table::new(&game);
        let mut viewer = SceneEncoder::new();
        let mut owner = SceneEncoder::new();
        let frame = |game: &Session| Snapshot::for_web(game, Default::default(), language);

        let baseline = watch(&mut viewer, &frame(&game));
        let expected_player = baseline["scene"]["player"].clone();
        let _ = owner.encode(&frame(&game));

        let check_redacted = |viewer: &mut SceneEncoder, game: &Session, secret: &str| {
            let snap = frame(game);
            let delta = watch(viewer, &snap);
            let welcome = watch(&mut SceneEncoder::new(), &snap);
            assert_eq!(delta["scene"]["delta"], true);
            assert!(welcome["scene"].get("delta").is_none());
            assert_redacted(&delta, &expected_player, secret);
            assert_redacted(&welcome, &expected_player, secret);
        };

        for (panel_id, secret) in panels {
            table.done(
                Command::Panel {
                    id: panel_id.into(),
                },
                &mut game,
            );
            let opened_owner = serde_json::to_value(owner.encode(&frame(&game))).unwrap();
            assert_eq!(opened_owner["list"]["id"], panel_id);
            check_redacted(&mut viewer, &game, secret);

            table.done(Command::Key { key: '/' }, &mut game);
            table.done(
                Command::Text {
                    text: secret.into(),
                },
                &mut game,
            );
            let drafting_owner = serde_json::to_value(owner.encode(&frame(&game))).unwrap();
            assert_eq!(drafting_owner["editing"], true);
            assert_eq!(drafting_owner["list"]["id"], panel_id);
            assert_eq!(drafting_owner["list"]["edit"]["text"], secret);
            assert_eq!(drafting_owner["list"]["filter"], secret);
            assert!(drafting_owner["screen"]["body"]
                .to_string()
                .contains(secret));
            check_redacted(&mut viewer, &game, secret);

            table.press(Input::Enter, &mut game);
            let applied_owner = serde_json::to_value(owner.encode(&frame(&game))).unwrap();
            assert_eq!(applied_owner["editing"], false);
            assert!(applied_owner["list"].get("edit").is_none());
            assert_eq!(applied_owner["list"]["filter"], secret);
            check_redacted(&mut viewer, &game, secret);

            while game.mode != Mode::Move {
                table.press(Input::Esc, &mut game);
            }
            let closed = watch(&mut viewer, &frame(&game));
            assert!(!closed.to_string().contains(secret));
            assert_eq!(closed["mode"], "move");
            assert_eq!(closed["editing"], false);
            assert!(closed.get("list").is_none());
        }
    }
}

/// What: non-filter `Step::Text` drafts inside `options` stay hidden from
/// connected and fresh `?role=watch` spectators while the player edits them.
/// Why: #661 covers active text-edit drafts on server-side `ListPanel`s in
/// addition to `/` filters. How: open `options`, switch to the world settings
/// tab, replace a numeric field draft, and verify both incremental and welcome
/// watch frames stay redacted.
#[test]
fn options_text_edit_drafts_stay_private_for_spectators() {
    let mut game = shelter_of(424_242);
    let mut table = Table::new(&game);
    let mut viewer = SceneEncoder::new();
    let mut owner = SceneEncoder::new();
    let frame = |game: &Session| Snapshot::for_web(game, Default::default(), Language::En);

    let baseline = watch(&mut viewer, &frame(&game));
    let expected_player = baseline["scene"]["player"].clone();
    let _ = owner.encode(&frame(&game));

    table.done(
        Command::Panel {
            id: "options".into(),
        },
        &mut game,
    );
    table.press(Input::Char('t'), &mut game);
    table.done(
        Command::Choose {
            panel: "options".into(),
            row: 8,
            action: '.',
        },
        &mut game,
    );
    while !game.text_field().unwrap().text.is_empty() {
        table.press(Input::Backspace, &mut game);
    }
    let secret = "76543";
    table.done(
        Command::Text {
            text: secret.into(),
        },
        &mut game,
    );

    let snap = frame(&game);
    let player = serde_json::to_value(owner.encode(&snap)).unwrap();
    assert_eq!(player["editing"], true);
    assert_eq!(player["list"]["edit"]["text"], secret);

    let delta = watch(&mut viewer, &snap);
    let welcome = watch(&mut SceneEncoder::new(), &snap);
    assert_eq!(delta["scene"]["delta"], true);
    assert!(welcome["scene"].get("delta").is_none());
    assert_redacted(&delta, &expected_player, secret);
    assert_redacted(&welcome, &expected_player, secret);
}
