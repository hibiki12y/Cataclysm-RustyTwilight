//! The street below a roof in every client.
use crt_core::{Calendar, MapSpec, Point, Survivor, Wave, World};
use serde_json::json;
use unicode_width::UnicodeWidthStr;

use super::valley;
use crate::{
    client::{
        status::Status,
        tests::{checkout, Table},
        Command,
    },
    controls::Session,
    view::{panels::current, snapshot::Snapshot, Language, View},
};

const MONSTER: Point = Point { x: 11, y: 5 };
const ROCK: Point = Point { x: 11, y: 4 };
const WALL: Point = Point { x: 12, y: 5 };
const HIDDEN_MONSTER: Point = Point { x: 14, y: 5 };
const HIDDEN_ROCK: Point = Point { x: 15, y: 5 };

fn floor(rows: Vec<String>, at: Point) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_dirt",
        "terrain": {"=": "t_flat_roof", "a": "t_open_air", "g": "t_glass_roof", "W": "t_wall"},
    }))
    .unwrap();
    World::new(spec.build(&checkout().0).unwrap(), at).unwrap()
}

/// The survivor stands on a roof over the columns 0 to 8, above a street with
/// a visible zombie and rock, and a second zombie and rock behind a wall.
fn rooftop() -> Session<'static> {
    let noon = Calendar::new(0, 12, 30).unwrap();
    let mut street_rows = vec![".".repeat(24); 11];
    street_rows[usize::from(WALL.y)]
        .replace_range(usize::from(WALL.x)..usize::from(WALL.x) + 1, "W");
    let mut world = floor(street_rows, Point { x: 0, y: 0 });
    world.enable_wave(Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(&checkout().0)).unwrap();
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    world.enable_senses(noon).unwrap();
    world.enable_settlement(noon).unwrap();
    world.spawn_monster(MONSTER, "mon_zombie").unwrap();
    world.place_item_by_id(ROCK, "rock", 1).unwrap();
    world.spawn_monster(HIDDEN_MONSTER, "mon_zombie").unwrap();
    world.place_item_by_id(HIDDEN_ROCK, "rock", 1).unwrap();
    let rows = vec![format!("========={}", "a".repeat(15)); 11];
    let roof = floor(rows, Point { x: 4, y: 5 });
    world.enter_zone("level/0/0/1", Some(roof)).unwrap();
    let mut mission = valley(1).mission;
    mission.world = world;
    Session::new(mission)
}

fn data(game: &Session) -> serde_json::Value {
    let scene = Snapshot::new(game, Status::default(), Language::En).scene;
    serde_json::to_value(scene).unwrap()
}

fn below(game: &Session, at: Point) -> Option<serde_json::Value> {
    let scene = data(game);
    let squares = scene.get("below")?.as_array()?;
    let at = serde_json::to_value(at).unwrap();
    squares.iter().find(|s| s["at"] == at).cloned()
}

/// The letter of the map at a square, at a size that shows the whole map.
fn letter(game: &Session, at: Point) -> char {
    let view = View {
        language: Language::En,
        color: false,
    };
    let frame = view.frame(game, 80, 24);
    let line = frame.lines().find(|l| l.contains('@')).unwrap();
    let player = game.mission.world.player();
    // Every square takes two columns after one column of margin.
    let row = frame.lines().position(|l| l == line).unwrap();
    let row = row + usize::from(at.y) - usize::from(player.y);
    let line = frame.lines().nth(row).unwrap();
    line.chars().nth(1 + 2 * usize::from(at.x)).unwrap()
}

/// Walking to the edge of the roof shows the zombie and the rock in the
/// street, in the terminal and in the data of the graphical and JSON clients,
/// and waiting there moves nothing.
/// Why: this is how a player meets the rule. How: walk with the move key and
/// read the map, the scene and the frames.
#[test]
fn walking_to_the_edge_shows_the_street() {
    let single = Session::new(valley(1).mission);
    assert!(data(&single).get("below").is_none());

    let mut game = rooftop();
    assert_eq!(below(&game, MONSTER), None);
    assert_eq!(below(&game, ROCK), None);
    assert_ne!(letter(&game, MONSTER), 'Z');
    for _ in 0..4 {
        game.key('d').unwrap();
    }
    assert_eq!(game.mission.world.player(), Point { x: 8, y: 5 });
    let square = below(&game, MONSTER).expect("in view from the edge");
    let scene = data(&game);
    let name = |id: &serde_json::Value| scene["ids"][id.as_u64().unwrap() as usize].clone();
    assert_eq!(name(&square["monster"]["id"]), "mon_zombie");
    assert_eq!(name(&square["terrain"]["id"]), "t_dirt");
    assert_eq!(name(&below(&game, ROCK).unwrap()["item"]), "rock");
    assert_eq!(below(&game, HIDDEN_MONSTER), None);
    assert_eq!(below(&game, HIDDEN_ROCK), None);
    assert_eq!(scene["monsters"], json!([]), "not a monster of this floor");
    assert_eq!(letter(&game, MONSTER), 'Z');
    for _ in 0..5 {
        game.key('.').unwrap();
    }
    assert_eq!(below(&game, MONSTER), Some(square));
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
        }
    }
}

/// The look list names what lies below a square of air.
/// Why: a dim letter alone does not say what it is. How: open the list, move
/// the cursor out over the street and choose the square.
#[test]
fn the_look_list_names_what_is_below() {
    let mut game = rooftop();
    for _ in 0..4 {
        game.key('d').unwrap();
    }
    let mut table = Table::new(&game);
    let mut send = |command: serde_json::Value, game: &mut Session<'static>| {
        let command: Command = serde_json::from_value(command).unwrap();
        table.done(command, game);
    };
    send(json!({"cmd": "panel", "id": "look"}), &mut game);
    for _ in 0..3 {
        send(json!({"cmd": "press", "key": {"char": "d"}}), &mut game);
    }
    send(json!({"cmd": "press", "key": "enter"}), &mut game);
    for (language, word) in [(Language::Ko, "아래층"), (Language::En, "Below")] {
        let list = current(&game, language).expect("an open list");
        let row = list.rows.iter().find(|r| r.cells[0] == word).unwrap();
        assert!(row.detail.to_lowercase().contains("zombie") || row.detail.contains("좀비"));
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
        }
    }
}

/// An item resting on a `Z_TRANSPARENT` skylight stays visible on top of the
/// lower floor in the terminal, matching `graphics/terrain.rs` layer order.
/// Why: `Layer::Below` draws beneath upper-floor objects, so the terminal must
/// not replace upper-floor items, traps, or furniture with the lower floor.
/// How: place two skylight tiles over zombies below and drop a bandage on one;
/// the occupied skylight shows `'!'`, the bare one shows `'Z'`, and both keep
/// the lower-floor zombies in `Scene` JSON.
#[test]
fn an_item_on_a_skylight_stays_visible_above_the_street() {
    let noon = Calendar::new(0, 12, 30).unwrap();
    let covered = Point { x: 11, y: 5 };
    let bare = Point { x: 11, y: 4 };
    let mut world = floor(vec![".".repeat(24); 11], Point { x: 0, y: 0 });
    world.enable_wave(Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(&checkout().0)).unwrap();
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    world.enable_senses(noon).unwrap();
    world.enable_settlement(noon).unwrap();
    world.spawn_monster(covered, "mon_zombie").unwrap();
    world.spawn_monster(bare, "mon_zombie").unwrap();
    let mut rows = vec![format!("========={}", "a".repeat(15)); 11];
    rows[usize::from(covered.y)].replace_range(11..12, "g");
    rows[usize::from(bare.y)].replace_range(11..12, "g");
    let mut roof = floor(rows, Point { x: 8, y: 5 });
    roof.place_item_by_id(covered, "bandages", 1).unwrap();
    world.enter_zone("level/0/0/1", Some(roof)).unwrap();
    let mut mission = valley(1).mission;
    mission.world = world;
    let game = Session::new(mission);

    assert!(below(&game, covered).is_some());
    assert!(below(&game, bare).is_some());
    assert_eq!(letter(&game, covered), '!');
    assert_eq!(letter(&game, bare), 'Z');
}
