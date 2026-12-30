//! Looking from a roof into the street below it, through the open air.
use crt_core::{Action, Calendar, Catalog, MapSpec, Outcome, Point, Survivor, Wave, World};
use serde_json::{json, Value};
use std::sync::OnceLock;

const GROUND: &str = "valley";
const ROOF: &str = "level/0/0/1";
const W: usize = 16;
const H: usize = 7;

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let tile = |id: &str, cost: u16, flags: Value| {
            json!({"type":"terrain","id":id,"name":id,"symbol":".","move_cost":cost,"flags":flags})
        };
        Catalog::from_json(
            &json!([
                tile("t_dirt", 2, json!(["TRANSPARENT","FLAT"])),
                tile("t_rock_floor_no_roof", 2, json!(["TRANSPARENT","FLAT"])),
                tile("t_flat_roof", 2, json!(["TRANSPARENT","FLAT","ROOF"])),
                tile("t_open_air", 2, json!(["TRANSPARENT","NO_FLOOR"])),
                tile("t_wall", 0, json!(["WALL"])),
                {"type":"GENERIC","id":"anvil","name":"anvil","weight":"100 g","volume":"100 ml"},
                {"type":"MONSTER","id":"walker","hp":200,"speed":100,"vision_day":10,"vision_night":10,"aggression":100,"morale":100,"melee_skill":0,"melee_dice":0,"melee_dice_sides":0,"flags":["SEES"]}
            ])
            .to_string(),
        )
        .unwrap()
    })
}

fn map(rows: Vec<String>, at: Point) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_dirt",
        "terrain": {"=":"t_flat_roof","a":"t_open_air","W":"t_wall"},
    }))
    .unwrap();
    World::new(spec.build(data()).unwrap(), at).unwrap()
}

/// One wall stands in the street, east of the roof.
fn street() -> World<'static> {
    let mut rows = vec![".".repeat(W); H];
    rows[3].replace_range(8..9, "W");
    map(rows, p(0, 0))
}

/// The roof covers the columns 0 to 4. The rest is open air.
fn roof(at: Point) -> World<'static> {
    map(vec![format!("====={}", "a".repeat(W - 5)); H], at)
}

fn game(wave: Option<Wave>) -> World<'static> {
    let mut w = street();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    let noon = Calendar::new(0, 12, 30).unwrap();
    w.enable_senses(noon).unwrap();
    w.enable_settlement(noon).unwrap();
    w
}

/// Stock the street, then climb to the roof and stand at `at`.
fn on_the_roof(wave: Option<Wave>, at: Point, monsters: &[Point]) -> World<'static> {
    let mut w = game(wave);
    for &m in monsters {
        w.spawn_monster(m, "walker").unwrap();
    }
    w.place_item_by_id(p(6, 1), "anvil", 1).unwrap();
    w.enter_zone(ROOF, Some(roof(at))).unwrap();
    w
}

fn current() -> Option<Wave> {
    Some(Wave::CURRENT)
}

fn squares(w: &World<'_>) -> Vec<Point> {
    w.openings().iter().map(|o| o.at).collect()
}

/// The roof edge shows the square, the monster and the item of the street.
/// Why: this is what a railing or a hole is for. How: stock the street, climb
/// and ask for the view from the edge.
#[test]
fn a_roof_edge_shows_the_street_below() {
    let w = on_the_roof(current(), p(4, 3), &[p(6, 3)]);
    let view = w.openings();
    let at = |q| view.iter().find(|o| o.at == q).unwrap();
    assert_eq!(at(p(6, 3)).depth, 1);
    assert_eq!(at(p(6, 3)).cell.terrain.id, "t_dirt");
    assert_eq!(at(p(6, 3)).monster.as_ref().unwrap().kind.id(), "walker");
    assert_eq!(at(p(6, 1)).items.len(), 1);
    // The roof itself has no view through it.
    assert!(squares(&w).iter().all(|q| q.x >= 5));
}

/// A floor cuts the line of sight to the floor below.
/// Why: from the middle of a roof the ground beside the wall of the house is
/// out of view. How: stand back from the edge and look at near and far squares.
#[test]
fn a_floor_blocks_the_view_down() {
    let w = on_the_roof(current(), p(2, 3), &[p(6, 3), p(7, 3)]);
    let view = squares(&w);
    // The line to (6, 3) crosses the roof level above (4, 3), which is solid.
    assert!(!view.contains(&p(6, 3)));
    // The line to (7, 3) crosses it above (5, 3), which is open air.
    assert!(view.contains(&p(7, 3)));
}

/// A wall below also cuts the line.
/// Why: air above a wall does not make the wall transparent. How: a monster
/// stands behind the wall of the street and another beside the line.
#[test]
fn a_wall_below_blocks_the_view_behind_it() {
    let w = on_the_roof(current(), p(4, 3), &[p(11, 3), p(11, 0)]);
    let view = squares(&w);
    assert!(view.contains(&p(8, 3)), "the wall itself is seen");
    assert!(!view.contains(&p(11, 3)));
    assert!(view.contains(&p(11, 0)));
}

/// The monsters of a parked floor only stand there.
/// Why: the floor is shown in its last state and no time passes on it. How:
/// wait some turns, then compare the view, save, resume and compare again.
#[test]
fn a_parked_floor_stays_as_it_was_left() {
    let mut w = on_the_roof(current(), p(4, 3), &[p(9, 1)]);
    for _ in 0..20 {
        assert_eq!(w.apply(Action::Wait), Outcome::Waited);
    }
    let monster = |w: &World<'_>| {
        let view = w.openings();
        let found = view.iter().find(|o| o.monster.is_some());
        found.map(|o| o.at)
    };
    assert_eq!(monster(&w), Some(p(9, 1)));

    let state = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    // A save is read over floors that hold as many monsters as at the start.
    let stocked = || {
        let mut fresh = game(current());
        fresh.spawn_monster(p(9, 1), "walker").unwrap();
        fresh
    };
    let mut copy = stocked();
    copy.restore_snapshot(&serde_json::from_value(state.clone()).unwrap(), |id| {
        Ok(if id == ROOF { roof(p(4, 3)) } else { stocked() })
    })
    .unwrap();
    assert_eq!(
        serde_json::to_value(copy.snapshot().unwrap()).unwrap(),
        state
    );
    assert_eq!(monster(&copy), Some(p(9, 1)));
    assert_eq!(squares(&copy), squares(&w));
}

/// What was seen from above is remembered on the floor below.
/// Why: the memory of a map is per floor, also for squares seen from another
/// one. How: climb down again and ask about a square behind the wall of sight.
#[test]
fn the_view_down_is_remembered_below() {
    let mut w = on_the_roof(current(), p(4, 3), &[]);
    assert!(squares(&w).contains(&p(12, 1)));
    w.enter_zone(GROUND, None).unwrap();
    assert!(w.remembered(p(12, 1)).is_some());
}

/// The memory of the floor below names the ground, not only its letter.
/// Why: a letter that is learned alone keeps the kind of what stood there
/// before, and the page draws that. How: take the squares that only the view
/// from the roof shows, climb down and compare their kinds with the street.
#[test]
fn the_view_down_names_what_it_remembers() {
    let before = game(current());
    let mut w = on_the_roof(current(), p(4, 3), &[]);
    let mut new = squares(&w);
    new.retain(|&q| before.remembered(q).is_none());
    assert!(!new.is_empty());
    w.enter_zone(GROUND, None).unwrap();
    let kinds = w.remembered_kinds();
    for q in new {
        let kind = usize::from(w.remembered_kind(q));
        assert!(kind > 0, "{q:?}");
        assert_eq!(kinds[kind - 1].0.id, w.map().at(q).unwrap().terrain.id);
    }
}

/// An old game, a square under an unmade floor and a map with one floor show
/// nothing through the air.
/// Why: saves replay unchanged, a look never generates a floor and single
/// floors keep their sight. How: the gate closed, a lone roof, a lone street.
#[test]
fn no_view_without_the_rule_or_a_floor_below() {
    let old = Wave::of_release("0.209.0").unwrap();
    assert!(squares(&on_the_roof(Some(old), p(4, 3), &[])).is_empty());
    assert!(game(current()).openings().is_empty());
    let mut lone = roof(p(4, 3));
    lone.enable_wave(Wave::CURRENT).unwrap();
    assert!(lone.openings().is_empty());
}

/// An upper floor larger than the lower floor does not panic.
/// Why: `openings` iterates over the upper map, and `floor_beside` only pairs
/// floors with matching dimensions; defense-in-depth in `openings` also skips
/// out-of-bounds squares if `floor_beside` is ever relaxed. How: pair an 8x5
/// lower street with the 16x7 roof and confirm `openings` returns empty.
#[test]
fn a_smaller_lower_floor_does_not_panic() {
    let mut w = map(vec![".".repeat(8); 5], p(0, 0));
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    let noon = Calendar::new(0, 12, 30).unwrap();
    w.enable_senses(noon).unwrap();
    w.enable_settlement(noon).unwrap();
    w.spawn_monster(p(6, 3), "walker").unwrap();
    w.enter_zone(ROOF, Some(roof(p(4, 3)))).unwrap();
    assert!(squares(&w).is_empty());
}
