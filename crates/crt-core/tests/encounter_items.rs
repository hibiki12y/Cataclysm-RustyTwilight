//! Item markers on a populated map can name storage, ordinary floors, or solid walls.

use crt_core::{Action, Catalog, GeneratedMap, MapSpec, Outcome, Point, World};
use serde_json::json;

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}

fn catalog() -> Catalog {
    Catalog::from_json(&json!([
        {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":"TRANSPARENT"},
        {"type":"terrain","id":"wall","name":"wall","symbol":"#","move_cost":0,"flags":"NOITEM"},
        {"type":"terrain","id":"glass","copy-from":"wall","flags":"TRANSPARENT"},
        {"type":"terrain","id":"no_drop","copy-from":"floor","flags":["NOITEM","TRANSPARENT"]},
        {"type":"terrain","id":"pit","copy-from":"floor","flags":["DESTROY_ITEM","TRANSPARENT"]},
        {"type":"terrain","id":"shelf","copy-from":"wall","flags":["NOITEM","PLACE_ITEM"]},
        {"type":"furniture","id":"safe","name":"safe","symbol":"S","move_cost_mod":0,"flags":["SEALED","TRANSPARENT"]},
        {"type":"furniture","id":"rack","copy-from":"safe","flags":"PLACE_ITEM"},
        {"type":"GENERIC","id":"stone","name":"stone"},
        {"type":"MONSTER","id":"still","hp":1,"speed":0}
    ]).to_string()).unwrap()
}

fn generated<'a>(data: &'a Catalog, row: &str, items: &[u16]) -> GeneratedMap<'a> {
    let markers: Vec<_> = items
        .iter()
        .map(|x| json!({"item":"stone","x":x,"y":0}))
        .collect();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":[row], "fill_ter":"floor",
        "terrain":{"#":"wall","R":"wall","T":"shelf","g":"glass","n":"no_drop","d":"pit"},
        "furniture":{"S":"safe","R":"rack"},
        "place_item":markers,"monster":{"M":{"monster":"still"}}
    }))
    .unwrap();
    spec.build_populated(data, 42).unwrap()
}

/// The wall's nearest floor is also the preferred player start. Reserve the
/// relocated stone first, leaving a second valid marker and both ids intact.
#[test]
fn wall_overflow_precedes_player_placement() {
    let data = catalog();
    let generated = generated(&data, "#.M..", &[0, 4]);
    let mut world = World::from_encounter(generated, 42).unwrap();
    assert_eq!(world.player(), p(3));
    assert!(world.items_at(p(0)).is_empty());
    assert_eq!(world.instance(1).unwrap().position, Some(p(1)));
    assert_eq!(world.instance(2).unwrap().position, Some(p(4)));
    assert_eq!(
        world.apply(Action::Pickup(2)),
        Outcome::PickedUp(data.item_kind("stone").unwrap())
    );
    assert_eq!(world.instance(1).unwrap().position, Some(p(1)));
}

/// A transparent but unsuitable neighbor cannot receive overflow. Try each
/// exclusion separately so a floor exactly two tiles away remains eligible.
#[test]
fn overflow_skips_unsuitable_terrain_and_furniture() {
    let data = catalog();
    for row in ["#n..M", "#S..M", "#d..M", "#g..M"] {
        let world = World::from_encounter(generated(&data, row, &[0]), 42).unwrap();
        assert_eq!(world.instance(1).unwrap().position, Some(p(2)), "{row}");
    }
}

/// No valid destination lies both in sight and within two tiles. Report the
/// blocked marker instead of dropping through the wall or losing the stone.
#[test]
fn overflow_cannot_cross_an_opaque_wall_or_exceed_two_tiles() {
    let data = catalog();
    for row in ["##..M", "#nn..M"] {
        let error = World::from_encounter(generated(&data, row, &[0]), 42).unwrap_err();
        assert!(
            error.to_string().contains("no room for stone"),
            "{row}: {error:#}"
        );
    }
}

/// A rack or shelf permits placement on impassable terrain. Existing supplies
/// on a no-drop floor and in a sealed container stay put, with access checked
/// independently when the survivor tries to retrieve the sealed stone.
#[test]
fn valid_markers_on_storage_and_no_drop_floors_do_not_move() {
    let data = catalog();
    let mut world = World::from_encounter(generated(&data, "RTnS.M.", &[0, 1, 2, 3]), 42).unwrap();
    for x in 0..4 {
        assert_eq!(
            world.instance(u64::from(x) + 1).unwrap().position,
            Some(p(x))
        );
    }
    assert_eq!(world.player(), p(4));
    assert_eq!(world.apply(Action::Pickup(4)), Outcome::Blocked);
    assert_eq!(world.elapsed_moves(), 0);
    assert_eq!(world.instance(4).unwrap().position, Some(p(3)));
}
