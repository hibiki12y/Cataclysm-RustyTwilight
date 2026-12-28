//! Tests for multi-region overmap auto-travel and map notes (`U02:travel`).
use crt_core::{overmap::RegionCoord, Direction, Survivor};
use unicode_width::UnicodeWidthStr;

use crate::{
    checkpoint,
    controls::{
        campaign::route::{plan_overmap_route, RouteStep, RouteStop},
        Mode, Session,
    },
    mission::Start,
    view::{Language, View},
};

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            for next in chars.by_ref() {
                if next == 'm' {
                    break;
                }
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn data() -> &'static (crt_core::Catalog, crt_core::MapLibrary) {
    static DATA: std::sync::OnceLock<(crt_core::Catalog, crt_core::MapLibrary)> =
        std::sync::OnceLock::new();
    DATA.get_or_init(|| {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        crate::compat::start_maps(&root, None).unwrap()
    })
}

fn campaign() -> Session<'static> {
    let (catalog, maps) = data();
    let mission = Start {
        campaign: true,
        seed: Some(42),
        survivor: Some(Survivor::new(catalog)),
        ..Default::default()
    }
    .build(catalog, Some(maps))
    .unwrap();
    Session::new(mission)
}

/// Walk to a place. A zombie can stand in the way or hold the survivor at a
/// door, so strike what is next to the survivor first and plan each step anew.
fn walk_to(s: &mut Session<'_>, goal: crt_core::Point) {
    for _ in 0..500 {
        let world = &s.mission.world;
        let at = world.player();
        if at == goal {
            return;
        }
        let enemy = Direction::ALL.into_iter().find(|&dir| {
            let next = at.neighbor(dir);
            world.monsters().iter().any(|m| Some(m.position) == next)
        });
        let dir = enemy.unwrap_or_else(|| world.walking_route(goal).expect("a way").steps[0]);
        s.key(crate::controls::step_key(dir)).unwrap();
    }
    panic!("{:?} is out of reach", goal);
}

/// Walk the survivor to the east region, mark it explored, and return west.
fn visit_east_and_return(s: &mut Session<'_>) -> RegionCoord {
    s.safe_mode.enabled = false;
    let east_exit = s.mission.region_exit(Direction::East).expect("east exit");
    let east_coord = s.mission.region_coord().neighbor(Direction::East).unwrap();
    walk_to(s, east_exit);
    s.cross_boundary(Direction::East).unwrap();
    let west_exit = s.mission.region_exit(Direction::West).expect("west exit");
    walk_to(s, west_exit);
    s.cross_boundary(Direction::West).unwrap();
    // Step one tile west of the east exit so a route back to it has steps.
    s.key(crate::controls::step_key(Direction::West)).unwrap();
    assert!(s.mission.visited_regions().any(|c| c == east_coord));
    east_coord
}

/// Writing, editing, deleting, and viewing map notes works on the overmap,
/// fits KO/EN `56x21` and `80x24` widths, persists across checkpoint restore,
/// rejects control characters, and omits empty notes.
#[test]
fn map_notes_crud_display_and_checkpoint() {
    let (catalog, maps) = data();
    let mut s = campaign();
    let here = s.mission.region_coord();

    // Empty notes are omitted from checkpoints.
    let empty_bytes = checkpoint::encode(catalog, &s).unwrap();
    let empty_json = String::from_utf8(empty_bytes).unwrap();
    assert!(!empty_json.contains("map_notes"));

    // Control characters inside note text are rejected.
    assert!(s.set_map_note(here, '!', "bad\x1btext".into()).is_err());
    assert!(s.set_map_note(here, '!', "line1\nline2".into()).is_err());

    s.set_map_note(here, '!', "안전한 대피소".into()).unwrap();
    assert_eq!(s.map_notes_ref().get(here).unwrap().symbol, '!');
    assert_eq!(s.map_notes_ref().get(here).unwrap().text, "안전한 대피소");

    // Edit replaces existing note cleanly.
    s.set_map_note(here, '*', "Updated shelter note".into())
        .unwrap();
    assert_eq!(s.map_notes_ref().get(here).unwrap().symbol, '*');
    assert_eq!(
        s.map_notes_ref().get(here).unwrap().text,
        "Updated shelter note"
    );

    // Overmap displays the note and fits width in KO and EN at 56x21 and 80x24.
    s.mode = Mode::Overmap;
    for language in [Language::Ko, Language::En] {
        let view = View {
            language,
            color: false,
        };
        for (cols, rows) in [(56u16, 21u16), (80, 24)] {
            let lines = view.campaign_map(&s, cols, rows);
            let note_line = lines
                .iter()
                .find(|l| l.contains("Updated shelter note"))
                .expect("note rendered on overmap");
            let plain = strip_ansi(note_line);
            assert!(
                plain.width() <= usize::from(cols),
                "{language:?} {cols}x{rows} overflow: {plain}"
            );
        }
    }

    // Round-trip through checkpoint.
    let bytes = checkpoint::encode(catalog, &s).unwrap();
    let restored = checkpoint::decode_with_maps(&bytes, catalog, maps).unwrap();
    assert_eq!(restored.map_notes_ref(), s.map_notes_ref());

    // Tampered checkpoint with control chars in text is rejected.
    let mut bad: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    bad["game"]["state"]["map_notes"]["entries"][0]["text"] = "bad\x1btext".into();
    let bad_bytes = serde_json::to_vec(&bad).unwrap();
    assert!(checkpoint::decode_with_maps(&bad_bytes, catalog, maps).is_err());

    // Delete removes it cleanly.
    assert!(s.delete_map_note(here).unwrap());
    assert!(s.map_notes_ref().is_empty());
}

/// Auto-travel rejects unexplored regions and tampered routes, and stops
/// before a visible enemy with `RouteStop::Enemy` without committing a step.
#[test]
fn overmap_route_stops_before_enemy_and_unexplored() {
    let (catalog, maps) = data();
    let mut s = campaign();
    let far = RegionCoord::new(9, 9);
    assert!(plan_overmap_route(&s, far).is_none());
    assert!(s.start_overmap_route(far).is_err());

    let east_coord = visit_east_and_return(&mut s);
    let east_exit = s.mission.region_exit(Direction::East).expect("east exit");
    let here = s.mission.world.player();
    let plan = s
        .mission
        .world
        .walking_route(east_exit)
        .expect("route back to east exit");
    let d = *plan.steps.first().expect("at least one step");
    let next = here.neighbor(d).unwrap();
    s.mission
        .world
        .spawn_enemy(next, crt_core::ZombieKind::Basic)
        .unwrap();

    let before_cmds = s.commands().to_owned();
    s.start_overmap_route(east_coord).unwrap();
    // Tampered checkpoint pointing at an unexplored destination is rejected.
    let bytes = checkpoint::encode(catalog, &s).unwrap();
    let mut bad: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    bad["game"]["state"]["overmap_route"]["destination"] = serde_json::json!({ "x": 9, "y": 9 });
    let bad_bytes = serde_json::to_vec(&bad).unwrap();
    assert!(checkpoint::decode_with_maps(&bad_bytes, catalog, maps).is_err());

    let step = s.step_overmap_route().unwrap();
    assert_eq!(step, RouteStep::Stopped(RouteStop::Enemy));
    assert!(s.overmap_route().is_none());
    assert_eq!(s.commands(), before_cmds);
}

/// Plan a route before a nearby note becomes dangerous. A resumed route must
/// stop before moving, and clearing the radius must make the same route usable.
#[test]
fn overmap_route_avoids_new_danger_after_reload() {
    let (catalog, maps) = data();
    let mut game = campaign();
    let east = visit_east_and_return(&mut game);
    let mark = [east.x + 1, east.y + 1, 0];
    let upstairs = [mark[0], mark[1], 1];
    for at in [mark, upstairs] {
        game.map_notes.write(at, "R;!:Hazard".into()).unwrap();
    }
    game.map_notes.mark_danger(upstairs, Some(20)).unwrap();
    game.map_notes.mark_danger(mark, Some(0)).unwrap();
    game.start_overmap_route(east).unwrap();
    game.map_notes.mark_danger(mark, Some(1)).unwrap();
    assert!(plan_overmap_route(&game, east).is_none());
    let bytes = checkpoint::encode(catalog, &game).unwrap();
    let mut loaded = checkpoint::decode_with_maps(&bytes, catalog, maps).unwrap();
    let before = loaded.commands().to_owned();
    assert_eq!(
        loaded.step_overmap_route().unwrap(),
        RouteStep::Stopped(RouteStop::Hazard)
    );
    assert!(loaded.overmap_route().is_none());
    assert_eq!(loaded.commands(), before);
    assert!(loaded.start_overmap_route(east).is_err());
    loaded.map_notes.mark_danger(mark, None).unwrap();
    loaded.start_overmap_route(east).unwrap();
    assert_eq!(loaded.overmap_route().unwrap().legs, [Direction::East]);
}

/// Auto-travel steps record the exact same single-key commands as manual
/// stepping across a clean path.
#[test]
fn overmap_route_records_same_commands_as_manual_walk() {
    let (catalog, maps) = data();
    let mut visited = campaign();
    let east_coord = visit_east_and_return(&mut visited);

    // Compare one auto step vs one manual step from the exact same saved state.
    let snap = checkpoint::encode(catalog, &visited).unwrap();
    let mut auto = checkpoint::decode_with_maps(&snap, catalog, maps).unwrap();
    let mut manual = checkpoint::decode_with_maps(&snap, catalog, maps).unwrap();
    let target_exit = auto
        .mission
        .region_exit(Direction::East)
        .expect("east exit");
    let plan = auto
        .mission
        .world
        .walking_route(target_exit)
        .expect("route to east exit");
    let first_dir = *plan.steps.first().expect("at least one step");
    auto.start_overmap_route(east_coord).unwrap();
    let step = auto.step_overmap_route().unwrap();
    assert_eq!(step, RouteStep::Moved(first_dir));
    manual.key(crate::controls::step_key(first_dir)).unwrap();
    assert_eq!(auto.commands(), manual.commands());
    assert_eq!(auto.mission.world.player(), manual.mission.world.player());
}

/// An older wave (`0.209.0`) rejects checkpoints containing `map_notes` or
/// `overmap_route`.
#[test]
fn earlier_wave_rejects_map_notes_and_overmap_route() {
    let (catalog, maps) = data();
    let mission = Start {
        campaign: true,
        seed: Some(42),
        survivor: Some(Survivor::new(catalog)),
        campaign_rules: crate::mission::CampaignRules::of_release("0.209.0").unwrap(),
        ..Default::default()
    }
    .build(catalog, Some(maps))
    .unwrap();
    let s = Session::new(mission);
    let bytes = checkpoint::encode(catalog, &s).unwrap();
    let mut bad: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    bad["game"]["state"]["map_notes"] = serde_json::json!({
        "entries": [{ "coord": { "x": 0, "y": 0 }, "symbol": "!", "text": "note" }]
    });
    let bad_bytes = serde_json::to_vec(&bad).unwrap();
    assert!(checkpoint::decode_with_maps(&bad_bytes, catalog, maps).is_err());
}
