//! V priorities, item searches and creature rules are player preferences.
use super::{Language, SceneEncoder, Snapshot};
use crate::client::{
    tests::{shelter, Table},
    Input,
};
use crt_core::Direction;

/// Personal rules can be read both in the editor and from V's add/remove
/// hint. A fresh and a connected spectator must receive neither text nor
/// buttons while the owner can still change the selected creature's rule.
#[test]
fn nearby_creature_rules_are_private_in_full_and_incremental_frames() {
    let mut game = shelter();
    let mut table = Table::new(&game);
    let frame =
        |game: &crate::controls::Session| Snapshot::for_web(game, Default::default(), Language::En);
    let mut viewer = SceneEncoder::new();
    let _ = viewer.encode_for_role(&frame(&game), true);
    let mut private = |game: &crate::controls::Session| {
        let snapshot = frame(game);
        let owner =
            serde_json::to_value(SceneEncoder::new().encode_for_role(&snapshot, false)).unwrap();
        let full =
            serde_json::to_value(SceneEncoder::new().encode_for_role(&snapshot, true)).unwrap();
        let delta = serde_json::to_value(viewer.encode_for_role(&snapshot, true)).unwrap();
        assert_eq!(delta["scene"]["delta"], true);
        assert!(full["scene"].get("delta").is_none());
        for state in [full, delta] {
            assert!(!state.to_string().contains("private-규칙"));
            assert!(state.get("list").is_none());
            assert_eq!(state["mode"], "move");
            assert_eq!(state["editing"], false);
            assert!(state["screen"]["body"].as_array().unwrap().is_empty());
            assert!(state["actions"].as_array().unwrap().is_empty());
        }
        owner
    };
    game.open_panel("safe_mode").unwrap();
    game.pick("safe_mode", 0, crate::safe_mode::ADD).unwrap();
    game.type_text("private-규칙").unwrap();
    assert_eq!(private(&game)["list"]["edit"]["text"], "private-규칙");
    table.press(Input::Enter, &mut game);
    assert!(private(&game)["list"]["rows"]
        .to_string()
        .contains("private-규칙"));
    table.press(Input::Esc, &mut game);
    game.scenario_action("listitems").unwrap();
    if frame(&game).list.unwrap().title == "Nearby items" {
        table.press(Input::Char('t'), &mut game);
    }
    for key in ['a', 'r'] {
        let owner = private(&game);
        assert_eq!(owner["list"]["title"], "Nearby creatures");
        assert!(owner["list"]["actions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|action| action["key"] == key.to_string()));
        table.press(Input::Char(key), &mut game);
    }
}

/// Both a new spectator and an existing connection must stay on the map
/// during editing and after the private term has changed the order of V.
#[test]
fn nearby_priorities_hide_the_editor_and_sorted_rows_from_watchers() {
    let mut game = shelter();
    let world = &mut game.mission.world;
    let at = Direction::ALL
        .into_iter()
        .filter_map(|dir| world.player().neighbor(dir))
        .find(|&p| world.gaze().sees_items(p) && world.can_drop_at(p))
        .unwrap();
    world.place_single_by_id(at, "hammer").unwrap();
    game.scenario_action("listitems").unwrap();
    let mut table = Table::new(&game);
    let mut viewer = SceneEncoder::new();
    let frame =
        |game: &crate::controls::Session| Snapshot::for_web(game, Default::default(), Language::Ko);
    let watch = |encoder: &mut SceneEncoder, snapshot: &Snapshot| {
        serde_json::to_value(encoder.encode_for_role(snapshot, true)).unwrap()
    };
    let public = watch(&mut viewer, &frame(&game));
    assert_eq!(public["list"]["id"], "listitems");
    for (key, query) in [
        ('+', "hammer,private-높음"),
        ('-', "rock,private-낮음"),
        ('/', "private-검색"),
    ] {
        table.press(Input::Char(key), &mut game);
        table.type_keys(query, &mut game);
        for editing in [true, false] {
            if !editing {
                table.press(Input::Enter, &mut game);
            }
            let snapshot = frame(&game);
            if editing {
                assert_eq!(
                    snapshot.list.as_ref().unwrap().edit.as_ref().unwrap().text,
                    query
                );
            }
            let delta = watch(&mut viewer, &snapshot);
            let full = watch(&mut SceneEncoder::new(), &snapshot);
            assert_eq!(delta["scene"]["delta"], true);
            assert!(full["scene"].get("delta").is_none());
            for state in [delta, full] {
                assert!(!state.to_string().contains("private-"));
                assert_eq!(state["mode"], "move");
                assert_eq!(state["map"], true);
                assert_eq!(state["editing"], false);
                assert!(state.get("list").is_none());
                assert!(state["screen"]["body"].as_array().unwrap().is_empty());
                assert_eq!(state["scene"]["player"], public["scene"]["player"]);
            }
        }
    }
}
