use std::path::Path;
use std::sync::OnceLock;

use crt_core::{Action, Catalog, Direction, Distance, Map, MapSpec, Outcome, Point, World};

fn catalog() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&data).unwrap()
    })
}

fn map(rows: &[&str]) -> Map<'static> {
    let spec: MapSpec = serde_json::from_value(serde_json::json!({
        "rows": rows,
        "fill_ter": "t_floor",
        "terrain": { "#": "t_wall", "+": "t_door_c", "~": "t_water_sh", "w": "t_window" },
        "furniture": { "B": "f_bench", "X": "f_crate_c", "D": "f_cardboard_door" }
    }))
    .unwrap();
    spec.build(catalog()).unwrap()
}

const fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

/// Check the migration baseline, including definitions outside furniture_and_terrain.
#[test]
fn loads_checkout() {
    let catalog = catalog();
    assert_eq!(catalog.terrains().len(), 815);
    assert_eq!(catalog.furnishings().len(), 495);
    assert_eq!(catalog.terrain("t_floor").unwrap().cost, 2);
    assert_eq!(catalog.terrain("t_wall").unwrap().symbol, '─');
    assert!(catalog.terrain("t_cvdmachine").is_some());
    assert_eq!(catalog.terrain("t_secretdoor_metal_o").unwrap().open, None);
    assert_eq!(catalog.furniture("f_bench").unwrap().cost, 1);
    assert!(catalog.furniture("f_minifridge_base").is_none());
    assert_eq!(catalog.furniture("f_minifridge_off").unwrap().cost, -1);
}

/// A real static BN mapgen object uses fill_ter for unmapped squares and preserves spaces.
#[test]
fn reads_a_static_mapgen_object_from_bn() {
    let file = include_str!("../../../data/json/mapgen/barracks.json");
    let objects: Vec<serde_json::Value> = serde_json::from_str(file).unwrap();
    let record = objects
        .into_iter()
        .find(|m| m["om_terrain"] == "mil_barracks_roof")
        .unwrap();
    let spec: MapSpec = serde_json::from_value(record["object"].clone()).unwrap();
    let roof = spec.build(catalog()).unwrap();
    assert_eq!((roof.width(), roof.height()), (24, 24));
    assert_eq!(roof.at(p(0, 0)).unwrap().terrain.id, "t_open_air");
    assert_eq!(roof.at(p(3, 2)).unwrap().terrain.id, "t_metal_flat_roof");
}

/// Check map::combined_movecost for flat ground, a bench, water and both CIRCLEDIST settings.
#[test]
fn step_cost_includes_both_endpoints_and_rounds_after_scaling() {
    let map = map(&["...~", ".B.."]);
    let step = |a, b| map.step_cost(a, b, Distance::Circular);
    assert_eq!(step(p(0, 0), p(1, 0)), Some(100));
    assert_eq!(step(p(1, 0), p(2, 1)), Some(142));
    assert_eq!(step(p(2, 0), p(3, 0)), Some(175));
    assert_eq!(step(p(1, 1), p(1, 0)), Some(125));
    assert_eq!(step(p(0, 0), p(1, 1)), Some(177));
    assert_eq!(map.step_cost(p(0, 0), p(1, 1), Distance::Square), Some(125));
    assert_eq!(step(p(0, 0), p(0, 0)), None);
    assert_eq!(step(p(0, 0), p(2, 0)), None);
}

/// Zero-cost terrain, negative-cost furniture and bounds never allow travel or spend moves.
#[test]
fn collisions_are_free_and_do_not_wrap() {
    use Direction::*;
    let mut world = World::new(map(&[".#", "X."]), p(0, 0)).unwrap();
    for direction in [North, West, East, South] {
        assert_eq!(world.apply(Action::Step(direction)), Outcome::Blocked);
    }
    assert_eq!((world.player(), world.elapsed_moves()), (p(0, 0), 0));
    assert_eq!(world.apply(Action::Step(SouthEast)), Outcome::Moved);
    assert_eq!(world.apply(Action::Step(East)), Outcome::Blocked);
    assert_eq!(world.apply(Action::Step(South)), Outcome::Blocked);
    assert_eq!(world.apply(Action::Wait), Outcome::Waited);
    assert_eq!(world.elapsed_moves(), 242);
    assert!(World::new(map(&["#"]), p(0, 0)).is_err());
    assert!(World::new(map(&["."]), p(1, 0)).is_err());
}

/// Wood and cardboard doors both open. Only the open wood door has TRANSPARENT.
#[test]
fn door_transitions_affect_los_and_movement() {
    use Direction::*;
    for (row, visible, step_cost) in [(".+.", true, 100), (".D.", false, 125)] {
        let mut world = World::new(map(&[row]), p(0, 0)).unwrap();
        assert!(world.map().sees(p(0, 0), p(1, 0)));
        assert!(!world.map().sees(p(0, 0), p(2, 0)));
        assert_eq!(world.apply(Action::Step(East)), Outcome::Opened);
        assert_eq!(world.map().sees(p(0, 0), p(2, 0)), visible);
        assert_eq!(world.player(), p(0, 0));
        assert_eq!(world.apply(Action::Close(East)), Outcome::Closed);
        assert!(!world.map().sees(p(0, 0), p(2, 0)));
        assert_eq!(world.apply(Action::Close(East)), Outcome::Blocked);
        assert_eq!(world.apply(Action::Open(East)), Outcome::Opened);
        assert_eq!(world.elapsed_moves(), 300);
        assert_eq!(world.apply(Action::Step(East)), Outcome::Moved);
        assert_eq!(world.player(), p(1, 0));
        assert_eq!(world.elapsed_moves(), 300 + step_cost);
    }
}

/// Sight is separate from walkability. A window permits sight while blocking the player.
#[test]
fn transparent_barriers_and_map_edges() {
    let map = map(&[".w.#."]);
    assert!(map.sees(p(0, 0), p(3, 0)));
    assert!(!map.sees(p(0, 0), p(4, 0)));
    assert!(!map.sees(p(0, 0), p(5, 0)));
    assert!(!map.sees(p(5, 0), p(5, 0)));
    assert!(map.at(p(1, 0)).unwrap().move_cost().is_none());
}

/// Match BN's four-direction wall symbols. Doors and glass connect but keep their own glyph.
#[test]
fn auto_walls_join_corners_and_junctions() {
    let map = map(&["##+##", "#.#.#", "#w###", "#.#.#", "#####"]);
    let rows: Vec<String> = (0..map.height())
        .map(|y| {
            (0..map.width())
                .map(|x| map.terrain_symbol(p(x, y)).unwrap())
                .collect()
        })
        .collect();
    assert_eq!(rows, ["┌─+─┐", "│.│.│", r#"├"┼─┤"#, "│.│.│", "└─┴─┘"]);
    assert_eq!(map.terrain_symbol(p(5, 0)), None);
}

/// Old mapgen ids must resolve to the same tile without changing the number of definitions.
#[test]
fn legacy_mapgen_ids_resolve_to_canonical_tiles() {
    let catalog = catalog();
    for (alias, current) in [
        ("t_wall_h", "t_wall"),
        ("t_wall_v", "t_wall"),
        ("t_hole", "t_open_air"),
    ] {
        assert!(std::ptr::eq(
            catalog.terrain(alias).unwrap(),
            catalog.terrain(current).unwrap()
        ));
    }
    assert_eq!(
        catalog.furniture("f_floor_canvas").unwrap().id,
        "f_punching_bag"
    );
}
