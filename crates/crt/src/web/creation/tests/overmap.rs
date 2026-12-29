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
    for op in ["toggle_explored", "toggle_path", "toggle_waypoint"] {
        table.refused(mark(center, op), &mut game, Refused::NotNow);
    }
    assert_eq!(game.overmap_center(), center);
    table.press(Input::Esc, &mut game);
    assert!(checkpoint::encode(data, &game).unwrap() == before);
}

fn mark(at: [i32; 3], op: &str) -> Command {
    serde_json::from_value(json!({"cmd":"map_note","at":at,"action":{"op":op}})).unwrap()
}

fn search(at: [i32; 3], term: &str) -> Command {
    Command::MapNote {
        at,
        action: NoteAction::Search { term: term.into() },
    }
}

fn result(at: [i32; 3], term: &str, index: usize, op: &str) -> Command {
    serde_json::from_value(json!({
        "cmd": "map_note", "at": at, "action": {"op": op, "term": term, "index": index}
    }))
    .unwrap()
}

/// Search the full notes on this floor, including one outside the current
/// viewport. Rejected and private previews must not change the public view.
#[test]
fn scenario_overmap_search_preserves_the_cursor_and_private_marks() {
    use crate::web::delta::SceneEncoder;
    let mut game = play("evacuee", "unemployed");
    let mut table = Table::new(&game);
    let (data, maps) = checkout();
    let start @ [x, y, z] = game.overmap_player();
    let near = [x + 2, y - 1, z];
    let far = [x + 42, y + 1, z];
    let term = "창고89q,89Qcamp,-closed";
    for (at, text) in [
        (near, "!: 창고89Q"),
        (far, "89qCamp"),
        ([x + 1, y, z], "89Qcamp closed"),
        ([x, y, z - 1], "창고89Q"),
        ([x + 720, y, z], "89Qcamp"),
    ] {
        game.map_notes.write(at, text.into()).unwrap();
    }
    table.refused(search(start, term), &mut game, Refused::NotNow);
    table.type_keys("mEPc", &mut game);
    let before = checkpoint::encode(data, &game).unwrap();
    let visited = game.mission.world.visited_zones().count();
    let wire = |game: &Session, watch| {
        let frame = Snapshot::for_web(game, Status::default(), Language::Ko);
        serde_json::to_value(SceneEncoder::new().encode_for_role(&frame, watch)).unwrap()
    };
    let public = wire(&game, true);
    // Even with known terrain and authored notes, exclusions alone match nothing.
    table.done(search(start, "-closed"), &mut game);
    assert_eq!(wire(&game, false)["map_notes"]["search"]["count"], 0);
    assert_eq!(game.overmap_center(), start);
    table.done(search(start, term), &mut game);
    let status = &wire(&game, false)["map_notes"]["search"];
    assert_eq!(
        status,
        &json!({"index":0,"count":2,"origin":start,"term":term})
    );
    assert_eq!(game.overmap_center(), near);
    assert_eq!(wire(&game, true)["screen"], public["screen"]);
    assert_eq!(wire(&game, true)["overmap_mini"], public["overmap_mini"]);
    assert!(wire(&game, true).get("map_notes").is_none());
    assert!(!wire(&game, true).to_string().contains("89Q"));
    for stale in [
        result(start, term, 0, "search_next"),
        result(near, term, 1, "search_confirm"),
        result(near, "other", 0, "search_cancel"),
        mark(near, "toggle_path"),
        search(near, "other"),
    ] {
        table.refused(stale, &mut game, Refused::NotNow);
        assert_eq!(game.overmap_center(), near);
    }
    table.done(result(near, term, 0, "search_prev"), &mut game);
    assert_eq!(game.overmap_center(), far);
    table.done(result(far, term, 1, "search_next"), &mut game);
    assert_eq!(game.overmap_center(), near);
    table.done(result(near, term, 0, "search_cancel"), &mut game);
    assert_eq!(game.overmap_center(), start);
    assert!(game.overmap_search.is_none());
    table.done(search(start, term), &mut game);
    let during = checkpoint::encode(data, &game).unwrap();
    assert!(before == during);
    let restored = checkpoint::decode_with_maps(&during, data, maps).unwrap();
    assert!(restored.overmap_search.is_none());
    table.done(result(near, term, 0, "search_confirm"), &mut game);
    assert_eq!(game.overmap_center(), near);
    assert_eq!(wire(&game, true)["screen"], public["screen"]);
    assert!(game.overmap_search.is_none());
    assert_eq!(game.mission.world.visited_zones().count(), visited);
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
}

/// Leave a private result and reopen the map while choosing a door. Both
/// viewers should return to the survivor's column on the preferred floor,
/// even when only the owner has a waypoint in the sidebar.
#[test]
fn scenario_overmap_search_selection_stays_private_across_door_prompts() {
    use crate::{controls::Mode, web::delta::SceneEncoder};
    let mut game = play("lab_chal", "bionic_labtech");
    let mut table = Table::new(&game);
    let (data, _) = checkout();
    let player @ [x, y, z] = game.overmap_player();
    assert_ne!(z, 0);
    let origin = [x, y, 0];
    let private = [x + 13, y - 5, 0];
    let term = "private89Q";
    game.map_notes.write(private, format!("!: {term}")).unwrap();
    let before = checkpoint::encode(data, &game).unwrap();
    let mut watch = SceneEncoder::new();
    let mut spectator = |game: &Session| {
        let frame = Snapshot::for_web(game, Status::default(), Language::En);
        let wire = serde_json::to_value(watch.encode_for_role(&frame, true)).unwrap();
        assert!(wire.get("map_notes").is_none());
        assert!(!wire.to_string().contains(term));
        wire
    };
    table.type_keys("m.", &mut game);
    assert_eq!(game.overmap_center(), origin);
    let public = spectator(&game);
    for (key, mode) in [('o', Mode::Open), ('c', Mode::Close)] {
        if mode == Mode::Open {
            table.done(search(origin, term), &mut game);
            assert_eq!(spectator(&game)["screen"], public["screen"]);
            table.done(result(private, term, 0, "search_confirm"), &mut game);
        } else {
            table.done(mark(private, "locate"), &mut game);
        }
        assert_eq!(game.overmap_center(), private);
        table.done(mark(private, "toggle_waypoint"), &mut game);
        let waypoint = (mode == Mode::Open).then_some(private);
        assert_eq!(game.overmap_waypoint, waypoint);
        assert_eq!(spectator(&game)["screen"], public["screen"]);
        table.press(Input::Esc, &mut game);
        table.press(Input::Char(key), &mut game);
        assert_eq!(game.mode, mode);
        table.press(Input::Char('m'), &mut game);
        assert_eq!(game.mode, Mode::Overmap);
        let reopened = spectator(&game);
        assert_eq!(reopened["screen"]["body"][0], public["screen"]["body"][0]);
        // An unchanged minimap is left out of the frame.
        assert!(reopened.get("overmap_mini").is_none());
        assert!(reopened["same"].to_string().contains("overmap_mini"));
        assert_eq!(game.overmap_center(), origin);
        assert_eq!(game.overmap_waypoint, waypoint);
        assert!(game.overmap_search.is_none());
    }
    table.press(Input::Esc, &mut game);
    assert_eq!(game.overmap_player(), player);
    assert!(game.commands().is_empty());
    assert!(checkpoint::encode(data, &game).unwrap() == before);
}

/// Find the starting terrain in both languages, then search for the actual
/// generated terrain of an unseen floor. A name match must not reveal it.
#[test]
fn scenario_overmap_search_only_matches_revealed_terrain() {
    let mut game = play("evacuee", "unemployed");
    let mut table = Table::new(&game);
    let original = game.overmap_player();
    let (data, _) = checkout();
    let name = |game: &Session, at, lang: Language| {
        let terrain = game.mission.world.scenario_terrain(at).unwrap();
        let key = data.overmap_display(terrain).unwrap().0;
        assert!(data
            .display_name_entry(crt_core::Named::OvermapTerrain, key)
            .is_some());
        lang.named(data, crt_core::Named::OvermapTerrain, key)
            .to_owned()
    };
    let sheet = |game: &Session| {
        serde_json::to_value(Snapshot::for_web(game, Status::default(), Language::En).map_notes)
            .unwrap()
    };
    table.press(Input::Char('m'), &mut game);
    for bad in ["", "  ", ", -,", "a\nb", &"한".repeat(81)] {
        table.refused(search(original, bad), &mut game, Refused::NotNow);
        assert!(game.overmap_search.is_none());
    }
    for lang in [Language::En, crate::translate::Tongue::bundled_korean()] {
        let query = name(&game, original, lang);
        table.done(search(original, &query), &mut game);
        assert_eq!(game.overmap_center(), original);
        assert!(
            sheet(&game)["search"]["count"].as_u64().unwrap() >= 1,
            "{query}"
        );
        table.press(Input::Esc, &mut game);
        assert!(game.overmap_search.is_none());
    }
    table.type_keys("<<<<<<<<<<", &mut game);
    let sky = game.overmap_center();
    assert_eq!(sky[2], 10);
    let hidden = name(&game, sky, Language::En);
    table.done(search(sky, &hidden), &mut game);
    assert_eq!(sheet(&game)["search"]["count"], 0);
    table.refused(
        result(sky, &hidden, 0, "search_confirm"),
        &mut game,
        Refused::NotNow,
    );
    table.done(search(sky, "nonesuch89Q"), &mut game);
    assert_eq!(sheet(&game)["search"]["count"], 0);
    table.press(Input::Esc, &mut game);
    assert_eq!(game.overmap_center(), sky);
    assert_eq!(game.overmap_player(), original);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert!(game.commands().is_empty());
}

/// Use both the web command and the physical keys. Only E and P belong in
/// a save, and neither toggling nor inspecting a mark should take a turn.
#[test]
fn scenario_overmap_marks_survive_without_notes_but_waypoint_is_temporary() {
    let mut game = play("evacuee", "unemployed");
    let (data, maps) = checkout();
    let before = checkpoint::encode(data, &game).unwrap();
    let time = game.mission.world.elapsed_moves();
    let origin = game.overmap_player();
    let mut table = Table::new(&game);
    let ops = ["toggle_explored", "toggle_path", "toggle_waypoint"];
    for op in ops {
        table.refused(mark(origin, op), &mut game, Refused::NotNow);
    }
    table.type_keys("ml", &mut game);
    let east = game.overmap_center();
    for op in ops {
        table.refused(mark(origin, op), &mut game, Refused::NotNow);
        table.done(mark(east, op), &mut game);
    }
    let snapshot = |game: &Session| Snapshot::for_web(game, Status::default(), Language::En);
    let sheet = |game: &Session| serde_json::to_value(snapshot(game).map_notes.unwrap()).unwrap();
    let marks = sheet(&game);
    assert_eq!(marks["explored"], json!([east]));
    assert_eq!(marks["path"], json!([east]));
    assert_eq!(marks["waypoint"], json!(east));
    assert_eq!(marks["entries"], json!([]));
    table.type_keys(">c", &mut game);
    let below = game.overmap_center();
    let lower = sheet(&game);
    assert!(lower.get("waypoint").is_none());
    assert_eq!(lower["explored"], json!([]));
    assert_eq!(lower["path"], json!([]));
    table.type_keys("cEP", &mut game);
    assert_eq!(game.overmap_waypoint, Some(below));
    table.press(Input::Esc, &mut game);
    assert_eq!(game.overmap_waypoint, Some(below));
    let saved = checkpoint::encode(data, &game).unwrap();
    let mut loaded = checkpoint::decode_with_maps(&saved, data, maps).unwrap();
    assert_eq!(loaded.map_notes, game.map_notes);
    assert_eq!(loaded.overmap_waypoint, None);
    assert!(checkpoint::encode(data, &loaded).unwrap() == saved);
    table.type_keys("mlE", &mut loaded);
    let surface = sheet(&loaded);
    assert_eq!(surface["explored"], json!([]));
    assert_eq!(surface["path"], json!([east]));
    assert!(surface.get("waypoint").is_none());
    table.type_keys("P>", &mut loaded);
    assert_eq!(sheet(&loaded)["explored"], json!([below]));
    table.type_keys("EP", &mut loaded);
    table.press(Input::Esc, &mut loaded);
    assert!(loaded.map_notes.is_empty());
    assert_eq!(loaded.mission.world.elapsed_moves(), time);
    assert!(loaded.commands().is_empty());
    assert!(checkpoint::encode(data, &loaded).unwrap() == before);
}

/// Compare full and incremental spectator frames with an unmarked sidebar.
/// Zooming clips the private mark arrays, but the waypoint still points east.
#[test]
fn scenario_overmap_marks_are_private_and_clipped_to_the_current_grid() {
    use crate::web::delta::SceneEncoder;
    let mut game = play("evacuee", "unemployed");
    let mut table = Table::new(&game);
    let frame = |game: &Session| Snapshot::for_web(game, Status::default(), Language::En);
    table.type_keys("ml", &mut game);
    let start = frame(&game);
    let mut watch = SceneEncoder::new();
    let baseline = serde_json::to_value(watch.encode_for_role(&start, true)).unwrap();
    let east = game.overmap_center();
    table.type_keys("EP", &mut game);
    let private = frame(&game);
    let mini = private.overmap_mini.as_ref().unwrap();
    let cell = mini.tiles.iter().find(|t| t.x == 5 && t.y == 4).unwrap();
    assert_eq!(cell.fg, Some(8));
    assert!(cell.mapped);
    assert!(!cell.target);
    let delta = serde_json::to_value(watch.encode_for_role(&private, true)).unwrap();
    // The public overview is the previous one, whatever the owner drew on it.
    let repeats = |frame: &serde_json::Value| {
        frame.get("overmap_mini").is_none()
            && frame["same"]
                .as_array()
                .unwrap()
                .contains(&json!("overmap_mini"))
    };
    assert!(repeats(&delta));
    assert!(delta.get("map_notes").is_none());
    table.type_keys("fllEPc0zz", &mut game);
    let far = [east[0] + 10, east[1], east[2]];
    let narrow = frame(&game);
    let owner = serde_json::to_value(SceneEncoder::new().encode_for_role(&narrow, false)).unwrap();
    assert_eq!(owner["map_notes"]["explored"], json!([east]));
    assert_eq!(owner["map_notes"]["path"], json!([east]));
    assert_eq!(
        owner["map_notes"]["mark_cells"],
        json!([{"at":east,"known":true,"target":false}])
    );
    assert_eq!(owner["map_notes"]["waypoint"], json!(far));
    let public = serde_json::to_value(SceneEncoder::new().encode_for_role(&narrow, true)).unwrap();
    assert!(public.get("map_notes").is_none());
    assert_eq!(public["overmap_mini"], baseline["overmap_mini"]);
    table.press(Input::Esc, &mut game);
    let closed = frame(&game);
    let mini = closed.overmap_mini.as_ref().unwrap();
    let marker = mini.tiles.iter().find(|t| t.target).unwrap();
    assert_eq!((marker.x, marker.y, marker.glyph), (8, 4, '*'));
    let delta = serde_json::to_value(watch.encode_for_role(&closed, true)).unwrap();
    assert!(repeats(&delta));
    table.type_keys("mZ", &mut game);
    let reopened = serde_json::to_value(frame(&game).map_notes.unwrap()).unwrap();
    assert_eq!(reopened["explored"], json!([east, far]));
    assert_eq!(reopened["path"], json!([east, far]));
    assert_eq!(reopened["waypoint"], json!(far));
}

/// Place a waypoint past a dark corner of a lab. Its direction is personal
/// input, and must never reveal a name, populate an area or alter visibility.
#[test]
fn scenario_overmap_waypoint_does_not_reveal_unseen_terrain() {
    use crate::web::delta::SceneEncoder;
    let mut game = play("lab_chal", "bionic_labtech");
    let mut table = Table::new(&game);
    let visits = game.mission.world.visited_zones().count();
    let time = game.mission.world.elapsed_moves();
    table.press(Input::Char('m'), &mut game);
    let frame = |game: &Session| Snapshot::for_web(game, Status::default(), Language::Ko);
    let before = frame(&game).overmap_mini.unwrap();
    let dark = before
        .tiles
        .iter()
        .find(|t| !t.mapped && (t.x == 0 || t.x == 8 || t.y == 0 || t.y == 8))
        .expect("the lab start has unexplored edges");
    let center @ [x, y, z] = game.overmap_center();
    let at = [
        x + 3 * (i32::from(dark.x) - 4),
        y + 3 * (i32::from(dark.y) - 4),
        z,
    ];
    table.done(
        Command::MapNote {
            at,
            action: NoteAction::Inspect {
                center,
                size: game.web_overmap_grid(),
            },
        },
        &mut game,
    );
    table.type_keys("EP<c", &mut game);
    let marked = frame(&game);
    let mini = marked.overmap_mini.as_ref().unwrap();
    let target = mini.tiles.iter().find(|t| t.target).unwrap();
    assert_eq!((target.x, target.y, target.glyph), (dark.x, dark.y, '^'));
    assert!(!target.mapped);
    assert_eq!(target.label, None);
    let watch = serde_json::to_value(SceneEncoder::new().encode_for_role(&marked, true)).unwrap();
    assert_eq!(watch["overmap_mini"], json!(before));
    table.type_keys("c>EP", &mut game);
    assert_eq!(frame(&game).overmap_mini.as_ref(), Some(&before));
    assert_eq!(game.mission.world.visited_zones().count(), visits);
    assert_eq!(game.mission.world.elapsed_moves(), time);
    assert!(game.commands().is_empty());
}

/// A waypoint directly above or below is still useful for finding stairs.
/// Inspect player and spectator frames through map closure and both floors.
#[test]
fn scenario_overmap_vertical_waypoint_occupies_the_private_center_only() {
    use crate::web::delta::SceneEncoder;
    let mut game = play("evacuee", "unemployed");
    let mut table = Table::new(&game);
    let frame = |game: &Session| Snapshot::for_web(game, Status::default(), Language::En);
    let before = frame(&game).overmap_mini.unwrap();
    let original = before.tiles.iter().find(|t| t.here).unwrap();
    let mut watch = SceneEncoder::new();
    // Without a waypoint the center shows its own terrain, as in BN.
    let terrain = original.glyph;
    assert!(!['@', '^', 'v'].contains(&terrain));
    for (keys, glyph) in [("mc", terrain), ("c<c", '^'), ("c>>c", 'v'), ("m", 'v')] {
        table.type_keys(keys, &mut game);
        let snap = frame(&game);
        let mini = snap.overmap_mini.as_ref().unwrap();
        let center = mini.tiles.iter().find(|t| t.here).unwrap();
        assert_eq!((center.x, center.y, center.glyph), (4, 4, glyph));
        assert_eq!(center.target, glyph != terrain);
        assert_eq!(center.label, original.label);
        let public = serde_json::to_value(watch.encode_for_role(&snap, true)).unwrap();
        // The first frame carries the minimap. Later ones say it is the same.
        match public.get("overmap_mini") {
            Some(mini) => assert_eq!(mini, &json!(before)),
            None => assert!(public["same"].to_string().contains("overmap_mini")),
        }
        assert!(public.get("map_notes").is_none());
    }
    assert!(game.commands().is_empty());
}

/// Overlapping E, P and notes need just one visibility decision per square.
/// Exercise a real mission, off-screen notes, and a floor with no known tiles.
#[test]
fn scenario_overmap_mark_cells_are_sparse_private_and_match_the_atlas() {
    use crate::web::delta::SceneEncoder;
    let mut game = play("evacuee", "dog_lover");
    let mut table = Table::new(&game);
    let target @ [x, y, z] = game
        .mission
        .world
        .scenario_marker("MISSION_DOG_LOVER")
        .unwrap();
    let visits = game.mission.world.visited_zones().count();
    let mut watch = SceneEncoder::new();
    for at in [target, [x + 32, y, z], [x, y, z - 1]] {
        game.map_notes.write(at, "N:private".into()).unwrap();
    }
    table.press(Input::Char('m'), &mut game);
    table.done(mark(target, "locate"), &mut game);
    for (keys, known) in [("EP", true), ("<<<<<<<<<<EP", false)] {
        table.type_keys(keys, &mut game);
        let at = game.overmap_center();
        let snap = Snapshot::for_web(&game, Status::default(), Language::En);
        let owner =
            serde_json::to_value(SceneEncoder::new().encode_for_role(&snap, false)).unwrap();
        let sheet = &owner["map_notes"];
        assert_eq!(
            sheet["mark_cells"],
            json!([{"at":at,"known":known,"target":known}])
        );
        assert_eq!(sheet["explored"], json!([at]));
        assert_eq!(sheet["path"], json!([at]));
        let public = serde_json::to_value(watch.encode_for_role(&snap, true)).unwrap();
        assert!(public.get("map_notes").is_none());
        assert!(!public.to_string().contains("mark_cells"));
    }
    assert_eq!(game.mission.world.visited_zones().count(), visits);
    assert!(game.commands().is_empty());
}
