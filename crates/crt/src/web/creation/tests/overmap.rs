use super::{checkout, play, start, CharacterOptions, Session};
use crate::{
    checkpoint,
    client::{status::Status, tests::Table, Command, Input, Refused},
    map_notes::NoteAction,
    view::{snapshot::Snapshot, Language},
};
use serde_json::json;

/// Click every scale through the real command decoder. The selected offset
/// is independent of fast scrolling, and cannot survive a stale frame.
#[test]
fn scenario_overmap_pointer_tracks_the_displayed_floor_and_scale() {
    let mut game = play("evacuee", "unemployed");
    let mut table = Table::new(&game);
    let (data, _) = checkout();
    let before = checkpoint::encode(data, &game).unwrap();
    let time = game.mission.world.elapsed_moves();
    let origin = game.overmap_player();
    let click = |center: [i32; 3], size: [u16; 2], at: [i32; 3]| {
        serde_json::from_value::<Command>(json!({
            "cmd":"map_note", "at":at, "action":{"op":"inspect", "center":center, "size":size}
        }))
        .unwrap()
    };
    table.refused(click(origin, [63, 29], origin), &mut game, Refused::NotNow);
    table.press(Input::Char('m'), &mut game);
    table.press(Input::Char('f'), &mut game);
    table.press(Input::Char('>'), &mut game);
    let below = game.overmap_center();
    table.refused(click(origin, [63, 29], below), &mut game, Refused::NotNow);
    for size in [[63, 29], [127, 59], [255, 119], [15, 7], [31, 15]] {
        let center @ [x, y, z] = game.overmap_center();
        let east = x + i32::from(size[0] / 2);
        let north = y - i32::from(size[1] / 2);
        for at in [
            [east + 1, y, z],
            [x, north - 1, z],
            [x, y, z + 1],
            [i32::MIN, y, z],
        ] {
            table.refused(click(center, size, at), &mut game, Refused::NotNow);
            assert_eq!(game.overmap_center(), center);
        }
        let target = [east, north, z];
        table.done(click(center, size, target), &mut game);
        assert_eq!(game.overmap_center(), target);
        table.refused(click(center, size, center), &mut game, Refused::NotNow);
        table.press(Input::Char('Z'), &mut game);
        table.refused(click(target, size, target), &mut game, Refused::NotNow);
        assert_eq!(game.overmap_center(), target);
    }
    table.press(Input::Esc, &mut game);
    assert_eq!(game.overmap_player(), origin);
    assert_eq!(game.mission.world.elapsed_moves(), time);
    assert!(game.commands().is_empty());
    assert!(game.map_notes.is_empty());
    assert!(checkpoint::encode(data, &game).unwrap() == before);
}

/// Earlier web saves also used map_start. Restore one before opening the
/// legacy chart and make sure a new scenario click cannot pan or change it.
#[test]
fn scenario_overmap_pointer_is_refused_on_a_restored_legacy_chart() {
    let (data, maps) = checkout();
    let options = CharacterOptions {
        location: Some("sloc_shelter".into()),
        map_start: true,
        freeform: true,
        ..Default::default()
    };
    let mut old = start(data, 42, &options);
    old.scenario_world = false;
    old.frontier_spawns = Some(true);
    let mut game = Session::new(old.build(data, Some(maps)).unwrap());
    game.key('.').unwrap();
    let before = checkpoint::encode(data, &game).unwrap();
    let mut game = checkpoint::decode_with_maps(&before, data, maps).unwrap();
    let mut table = Table::new(&game);
    table.press(Input::Char('m'), &mut game);
    let frame = Snapshot::for_web(&game, Status::default(), Language::Ko);
    assert!(frame.map_notes.is_none());
    let center @ [x, y, z] = game.overmap_center();
    table.refused(
        Command::MapNote {
            at: [x + 1, y, z],
            action: NoteAction::Inspect {
                center,
                size: [63, 29],
            },
        },
        &mut game,
        Refused::NotNow,
    );
    assert_eq!(game.overmap_center(), center);
    table.press(Input::Esc, &mut game);
    assert!(checkpoint::encode(data, &game).unwrap() == before);
}
