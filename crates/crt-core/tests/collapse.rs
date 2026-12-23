//! Walls that carry a roof, what comes down when they break, and the floors
//! above and below them in a save.

use crt_core::{
    crafting::RecipeCatalog, Action, Calendar, Catalog, Direction, MapSpec, Outcome, Point,
    Survivor,
};
use crt_core::{Wave, World};
use serde_json::{json, Value};
use std::{collections::BTreeMap, sync::OnceLock};

const GROUND: &str = "frontier/1/0";
const UPPER: &str = "level/1/0/1";
const TOP: &str = "level/1/0/2";
/// The wall that every test breaks.
const WALL: Point = p(1, 1);
const EMPTY: [&str; 3] = [".....", ".....", "....."];

const fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

/// Every breakable tile gives way to a single blow, so the only dice left are
/// those of the collapse. `held` is the force that a blocked door and a floor
/// on firm ground need.
fn rules(held: u16) -> Catalog {
    let bash = |to: &str| json!({"str_min":1,"str_max":1,"ter_set":to,"items":[{"item":"splinter","count":2}]});
    let with = |mut a: Value, key: &str, n: u16| {
        a[key] = json!(n);
        a
    };
    let blocked = |a, n| with(with(a, "str_min_blocked", n), "str_max_blocked", n);
    let firm = |a, n| with(with(a, "str_min_supported", n), "str_max_supported", n);
    let tile = |id: &str, cost: u16, flags: Value, roof: Value, bash: Value| {
        let mut t =
            json!({"type":"terrain","id":id,"name":id,"symbol":".","move_cost":cost,"flags":flags});
        for (key, v) in [("roof", roof), ("bash", bash)] {
            if !v.is_null() {
                t[key] = v;
            }
        }
        t
    };
    let no = || Value::Null;
    Catalog::from_json(
        &json!([
            tile("t_dirt", 2, json!(["TRANSPARENT","FLAT"]), no(), no()),
            tile("t_rock_floor_no_roof", 2, json!(["TRANSPARENT","FLAT"]), no(), no()),
            tile("t_flat_roof", 2, json!(["TRANSPARENT","FLAT","ROOF"]), no(), no()),
            tile("t_open_air", 2, json!(["TRANSPARENT","NO_FLOOR"]), no(), no()),
            tile("t_wall", 0, json!(["WALL","SUPPORTS_ROOF"]), json!("t_flat_roof"), bash("t_null")),
            tile("t_floor", 2, json!(["TRANSPARENT","FLAT","SUPPORTS_ROOF","COLLAPSES"]), json!("t_flat_roof"), bash("t_null")),
            tile("t_loft", 2, json!(["TRANSPARENT","FLAT","SUPPORTS_ROOF","COLLAPSES"]), json!("t_floor"), bash("t_null")),
            tile("t_pillar", 0, json!(["SUPPORTS_ROOF"]), json!("t_slab"), no()),
            tile("t_slab", 2, json!(["TRANSPARENT","FLAT","SUPPORTS_ROOF"]), no(), no()),
            tile("t_door", 0, json!(["DOOR"]), no(), blocked(bash("t_dirt"), held)),
            tile("t_deck", 2, json!(["TRANSPARENT","FLAT"]), no(), firm(bash("t_dirt"), held)),
            {"type":"furniture","id":"f_rubble","name":"rubble","symbol":"^","move_cost_mod":6,"required_str":-1,"flags":["TRANSPARENT","PLACE_ITEM"]},
            {"type":"furniture","id":"f_barrier","name":"barrier","symbol":"b","move_cost_mod":0,"required_str":-1,"flags":["TRANSPARENT","BLOCKSDOOR"]},
            {"type":"GENERIC","id":"splinter","weight":"1 g","volume":"5 ml"},
            {"type":"GENERIC","id":"anvil","weight":"100 g","volume":"100 ml"},
            tile("t_cave", 2, json!(["TRANSPARENT","FLAT","SUPPORTS_ROOF","COLLAPSES"]), json!("t_flat_roof"), {
                let mut b = bash("t_null");
                b["bash_below"] = json!(true);
                b
            }),
            {"type":"construction","id":"glaze","pre_terrain":"t_wall","post_terrain":"t_door","time":"1 m"},
            {"type":"construction","id":"thin_wall","pre_special":"check_empty","post_terrain":"t_deck","time":"1 m"},
            {"type":"construction","id":"wall","pre_special":"check_empty","post_terrain":"t_wall","time":"1 m"},
            {"type":"construction","id":"cover","pre_terrain":"t_open_air","post_terrain":"t_flat_roof","time":"1 m"},
            {"type":"MONSTER","id":"walker","hp":200,"speed":100,"vision_day":10,"vision_night":10,"aggression":100,"morale":100,"melee_skill":0,"melee_dice":0,"melee_dice_sides":0,"flags":["SEES"]},
            {"type":"MONSTER","id":"riser","copy-from":"walker","hp":1,"speed":1,"material":"flesh","weight":"80 kg","flags":["SEES","REVIVES"]},
            {"type":"MONSTER","id":"chick","copy-from":"riser","flags":["SEES","FLIES"]},
            {"type":"MONSTER","id":"bird","copy-from":"walker","flags":["SEES","FLIES"]}
        ])
        .to_string(),
    )
    .unwrap()
}

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| rules(500))
}

fn place<'a>(data: &'a Catalog, rows: [&str; 3], at: Point) -> World<'a> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_dirt",
        "terrain": {
            "W":"t_wall","f":"t_floor","l":"t_loft","o":"t_pillar","=":"t_flat_roof","+":"t_door","d":"t_deck","c":"t_cave","a":"t_open_air"
        },
        "furniture": {"b":"f_barrier"},
    }))
    .unwrap();
    World::new(spec.build(data).unwrap(), at).unwrap()
}

fn campaign<'a>(data: &'a Catalog, rows: [&str; 3], wave: Option<Wave>) -> World<'a> {
    let mut w = place(data, rows, p(0, 1));
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_lifecycle(5).unwrap();
    w
}

fn saved(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// Load `state` into a freshly built game.
fn load(
    state: &Value,
    mut fresh: World<'static>,
    floors: fn(&str) -> World<'static>,
) -> World<'static> {
    let bytes = serde_json::to_vec(state).unwrap();
    fresh
        .restore_snapshot(&serde_json::from_slice(&bytes).unwrap(), |id| {
            Ok(floors(id))
        })
        .unwrap();
    fresh
}

fn resume(
    w: &World<'_>,
    fresh: World<'static>,
    floors: fn(&str) -> World<'static>,
) -> World<'static> {
    let state = saved(w);
    let copy = load(&state, fresh, floors);
    assert_eq!(saved(&copy), state);
    copy
}

fn terrain<'a>(w: &'a World<'_>, zone: &str, at: Point) -> &'a str {
    &w.zone_map(zone).unwrap().at(at).unwrap().terrain.id
}

fn rubble(w: &World<'_>, at: Point) -> bool {
    let cell = w.map().at(at).unwrap();
    cell.furniture.is_some_and(|f| f.id == "f_rubble")
}

fn amount(w: &World<'_>, at: Point, id: &str) -> u16 {
    let items = w.items_at(at).iter();
    items
        .filter(|(kind, _)| w.item_id(*kind) == id)
        .map(|(_, n)| n)
        .sum()
}

fn in_ground_floor(rows: [&'static str; 3]) -> World<'static> {
    campaign(data(), rows, Some(Wave::CURRENT))
}

/// The same game with other dice for whatever the survivor breaks.
fn reseeded(state: &Value, seed: u64, fresh: World<'static>) -> World<'static> {
    let mut state = state.clone();
    state["settlement"]["rolls"] = json!(seed_dice(seed));
    load(&state, fresh, |_| unreachable!())
}

fn seed_dice(seed: u64) -> u64 {
    seed.wrapping_mul(0x9e37_79b9_7f4a_7c15)
}

/// A floor beside a broken wall falls with one chance in
/// `collapse_check`. A lone floor under a plain roof counts 11 - 5, times 1.7,
/// so one in 10. Below an upper floor that seven neighbors hold it counts
/// 14 more, so one in 34. Count both over many dice.
#[test]
fn a_floor_falls_with_the_odds_of_its_neighborhood() {
    for (rows, expected) in [
        ([".....", ".Wf..", "....."], 80..=120),
        ([".ooo.", ".Wlo.", ".ooo."], 18..=42),
    ] {
        let state = saved(&in_ground_floor(rows));
        let mut fallen = 0;
        for seed in 1..=1000 {
            let mut w = reseeded(&state, seed, in_ground_floor(rows));
            assert!(w.bash_at(WALL).unwrap());
            let floor = p(2, 1);
            let gone = w.map().at(floor).unwrap().terrain.id == "t_rock_floor_no_roof";
            assert_eq!(gone, rubble(&w, floor), "seed {seed}");
            fallen += u32::from(gone);
        }
        assert!(expected.contains(&fallen), "{rows:?}: {fallen}");
    }
}

/// Floors that carry each other can all go. Look for dice that bring down a
/// row of three, one after the other, and check that the farthest one is out
/// of reach of the broken wall. Its debris and the rubble survive a save.
#[test]
fn a_collapse_spreads_from_floor_to_floor() {
    const ROWS: [&str; 3] = [".....", ".Wfff", "....."];
    let state = saved(&in_ground_floor(ROWS));
    let far = p(4, 1);
    let mut w = (1..=5000)
        .map(|seed| {
            let mut w = reseeded(&state, seed, in_ground_floor(ROWS));
            assert!(w.bash_at(WALL).unwrap());
            w
        })
        .find(|w| rubble(w, far))
        .expect("a chain");
    for x in 2..=4 {
        assert_eq!(terrain(&w, "valley", p(x, 1)), "t_rock_floor_no_roof");
        assert_eq!(amount(&w, p(x, 1), "splinter"), 2);
    }
    let mut copy = resume(&w, in_ground_floor(ROWS), |_| unreachable!());
    for w in [&mut w, &mut copy] {
        assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
    }
    assert_eq!(saved(&copy), saved(&w));
}

/// A falling roof hurts what stands below it, up to 25 points for a creature
/// and up to 40 for the survivor, spread over the body. Both are drawn, so
/// go through many dice and check every collapse against a reload.
#[test]
fn a_falling_roof_hurts_whoever_is_below() {
    const ROWS: [&str; 3] = [".....", "fWf..", "....."];
    let start = || {
        let mut w = in_ground_floor(ROWS);
        w.spawn_monster(p(2, 1), "walker").unwrap();
        w
    };
    let state = saved(&start());
    let health = |w: &World<'_>| -> u16 {
        let body = w.injuries().unwrap();
        body.parts().map(|(_, part)| part.hp).sum()
    };
    let whole = health(&start());
    let (mut creature, mut survivor) = (0, 0);
    for seed in 1..=300 {
        let run = || {
            let mut w = reseeded(&state, seed, start());
            assert!(w.bash_at(WALL).unwrap());
            w
        };
        let w = run();
        let hp = w.monsters()[0].hp;
        if !rubble(&w, p(2, 1)) {
            assert_eq!(hp, 200);
        } else {
            assert!((175..=200).contains(&hp), "{hp}");
            creature += u32::from(hp < 200);
        }
        let lost = whole - health(&w);
        if !rubble(&w, p(0, 1)) {
            assert_eq!(lost, 0);
        } else {
            assert!(lost <= 40, "{lost}");
            survivor += u32::from(lost > 0);
            resume(&w, start(), |_| unreachable!());
        }
        if lost > 0 || hp < 200 {
            assert_eq!(saved(&run()), saved(&w));
        }
    }
    assert!(creature > 0 && survivor > 0);
}

fn tower(id: &str) -> World<'static> {
    let (rows, at) = match id {
        GROUND => ([".....", ".W...", "....."], p(0, 1)),
        UPPER => (["=====", "=W===", "====="], p(3, 1)),
        TOP => (["=====", "=f===", "====="], p(3, 1)),
        _ => (EMPTY, p(0, 1)),
    };
    place(data(), rows, at)
}

/// Visit every floor of the tower, leave an anvil at the top, and come back
/// to the wall that carries it all.
fn below_the_tower(wave: Wave) -> World<'static> {
    let mut w = campaign(data(), EMPTY, Some(wave));
    for id in [GROUND, UPPER, TOP] {
        w.enter_zone(id, Some(tower(id))).unwrap();
    }
    w.place_item_by_id(WALL, "anvil", 1).unwrap();
    w.enter_zone(UPPER, None).unwrap();
    w.enter_zone(GROUND, None).unwrap();
    w
}

/// Break the only wall under two upper storeys. The wall above it follows,
/// the roof on top of that opens, and the anvil lies on the ground with the
/// debris of both walls. Saving before or after the blow changes nothing.
#[test]
fn an_upper_storey_follows_its_support() {
    let new = || in_ground_floor(EMPTY);
    let mut w = below_the_tower(Wave::CURRENT);
    let mut early = resume(&w, new(), tower);
    assert!(w.bash_at(WALL).unwrap());
    assert_eq!(terrain(&w, GROUND, WALL), "t_rock_floor_no_roof");
    assert_eq!(terrain(&w, UPPER, WALL), "t_open_air");
    assert_eq!(terrain(&w, TOP, WALL), "t_open_air");
    assert_eq!(amount(&w, WALL, "anvil"), 1);
    assert_eq!(amount(&w, WALL, "splinter"), 4);
    // The roofs beside the wall do not carry anything and stay.
    assert_eq!(terrain(&w, UPPER, p(2, 1)), "t_flat_roof");

    assert!(early.bash_at(WALL).unwrap());
    assert_eq!(saved(&early), saved(&w));
    let mut late = resume(&w, new(), tower);
    for w in [&mut w, &mut late] {
        w.enter_zone(UPPER, None).unwrap();
        assert!(w.items_at(WALL).is_empty());
        assert_eq!(w.apply(Action::Wait), Outcome::Waited);
    }
    assert_eq!(saved(&late), saved(&w));
}

/// Finish a construction beside the survivor.
fn build(w: &mut World<'_>, at: Point, id: &str) {
    let report = w.construct(at, id, &BTreeMap::new(), &RecipeCatalog::default());
    assert!(report.unwrap().completed, "{id}");
}

/// Go to a floor and let one turn pass there.
fn look(w: &mut World<'static>, id: &str, floors: fn(&str) -> World<'static>) {
    let known = w.zone_map(id).is_some();
    w.enter_zone(id, (!known).then(|| floors(id))).unwrap();
    assert_eq!(w.apply(Action::Wait), Outcome::Waited);
}

/// A building site has to be free of debris.
fn clear(w: &mut World<'_>, at: Point) {
    let debris: Vec<_> = w
        .instances()
        .filter(|i| i.position == Some(at))
        .map(|i| i.id)
        .collect();
    for id in debris {
        assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
    }
}

/// Glazing a frame or framing a thin wall on a floor leaves a tile that
/// carries less than before. The survivor builds around the roof, so the
/// storey above and what lies there stay. Look at it before and after the
/// work, only after it, and after a reload.
#[test]
fn building_work_never_opens_the_floor_above() {
    fn floors(id: &str) -> World<'static> {
        match id {
            GROUND => place(data(), [".f...", ".W...", "....."], p(0, 1)),
            _ => place(data(), ["=====", "=====", "====="], p(3, 1)),
        }
    }
    const FLOOR: Point = p(1, 0);
    for visited in [true, false] {
        let mut w = in_ground_floor(EMPTY);
        look(&mut w, GROUND, floors);
        if visited {
            look(&mut w, UPPER, floors);
            for at in [WALL, FLOOR] {
                w.place_item_by_id(at, "anvil", 1).unwrap();
            }
            look(&mut w, GROUND, floors);
        }
        build(&mut w, WALL, "glaze");
        build(&mut w, FLOOR, "thin_wall");
        assert_eq!(terrain(&w, GROUND, WALL), "t_door");
        assert_eq!(terrain(&w, GROUND, FLOOR), "t_deck");
        let mut copy = resume(&w, in_ground_floor(EMPTY), floors);
        for w in [&mut w, &mut copy] {
            look(w, UPPER, floors);
            for at in [WALL, FLOOR] {
                assert_eq!(terrain(w, UPPER, at), "t_flat_roof", "{visited}");
                assert_eq!(amount(w, at, "anvil"), u16::from(visited));
            }
        }
        assert_eq!(saved(&copy), saved(&w));
    }
}

/// A new wall brings its roof along and closes the hole that the old one
/// left, on a storey that was there as well as on one seen later. The roof
/// also covers a square that never had one. When that wall breaks again, the
/// hole is back.
#[test]
fn a_new_wall_closes_the_hole_above_it() {
    fn floors(id: &str) -> World<'static> {
        match id {
            UPPER => place(data(), ["=a===", "=====", "====="], p(3, 1)),
            _ => tower(id),
        }
    }
    const YARD: Point = p(1, 0);
    // Mobility turns the work into a job that can be interrupted.
    for (visited, jobs) in [(true, false), (false, false), (true, true)] {
        let new = || {
            let mut w = in_ground_floor(EMPTY);
            if jobs {
                w.enable_mobility(0).unwrap();
            }
            w
        };
        let mut w = new();
        look(&mut w, GROUND, floors);
        if visited {
            look(&mut w, UPPER, floors);
            look(&mut w, GROUND, floors);
        }
        assert!(w.bash_at(WALL).unwrap());
        if visited {
            assert_eq!(terrain(&w, UPPER, WALL), "t_open_air");
        }
        clear(&mut w, WALL);
        for at in [WALL, YARD] {
            build(&mut w, at, "wall");
        }
        let mut w = resume(&w, new(), floors);
        look(&mut w, UPPER, floors);
        for at in [WALL, YARD] {
            assert_eq!(terrain(&w, UPPER, at), "t_flat_roof", "{visited} {jobs}");
        }
        look(&mut w, GROUND, floors);
        for at in [WALL, YARD] {
            assert!(w.bash_at(at).unwrap());
        }
        look(&mut w, UPPER, floors);
        for at in [WALL, YARD] {
            assert_eq!(terrain(&w, UPPER, at), "t_open_air", "{visited} {jobs}");
        }
        resume(&w, new(), floors);
    }
}

/// Somebody can also lay a floor over the hole from above. It is the tile
/// that was there before the collapse, and it has to stay.
#[test]
fn a_floor_laid_over_a_hole_stays() {
    fn floors(id: &str) -> World<'static> {
        match id {
            UPPER => place(data(), ["=====", "=====", "====="], p(0, 1)),
            _ => tower(id),
        }
    }
    let mut w = in_ground_floor(EMPTY);
    look(&mut w, GROUND, floors);
    assert!(w.bash_at(WALL).unwrap());
    look(&mut w, UPPER, floors);
    assert_eq!(terrain(&w, UPPER, WALL), "t_open_air");
    build(&mut w, WALL, "cover");
    let mut copy = resume(&w, in_ground_floor(EMPTY), floors);
    for w in [&mut w, &mut copy] {
        assert_eq!(w.apply(Action::Wait), Outcome::Waited);
        assert_eq!(terrain(w, UPPER, WALL), "t_flat_roof");
    }
}

/// A floor of rock or earth does not stop at the ceiling below when it
/// falls. That tile breaks too, and what lay on the floor ends up one storey
/// down. Over a tile without a roof it only turns to rubble. Try many dice,
/// because the floor falls with one chance in ten or less.
#[test]
fn a_floor_of_earth_breaks_through_the_ceiling_below() {
    fn over(row: &'static str) -> World<'static> {
        place(data(), [".....", row, "....."], p(0, 1))
    }
    fn cave(id: &str) -> World<'static> {
        match id {
            GROUND => over("..o.."),
            UPPER => over(".Wc.."),
            _ => over("....."),
        }
    }
    fn cellar(id: &str) -> World<'static> {
        match id {
            GROUND => over("..W.."),
            _ => cave(id),
        }
    }
    fn plain(id: &str) -> World<'static> {
        match id {
            GROUND => over("....."),
            _ => cave(id),
        }
    }
    const FLOOR: Point = p(2, 1);
    for (floors, above, below) in [
        (
            cellar as fn(&str) -> World<'static>,
            "t_open_air",
            "t_rock_floor_no_roof",
        ),
        (plain, "t_dirt", "t_dirt"),
        // A pillar that nothing can break keeps the floor up.
        (cave, "t_slab", "t_pillar"),
    ] {
        let mut start = in_ground_floor(EMPTY);
        look(&mut start, GROUND, floors);
        look(&mut start, UPPER, floors);
        start.place_item_by_id(FLOOR, "anvil", 1).unwrap();
        let state = saved(&start);
        let mut fallen = 0;
        for seed in 1..=300 {
            let mut state = state.clone();
            state["settlement"]["rolls"] = json!(seed_dice(seed));
            let mut w = load(&state, in_ground_floor(EMPTY), floors);
            assert!(w.bash_at(WALL).unwrap());
            if terrain(&w, UPPER, FLOOR) == "t_cave" {
                assert_eq!(terrain(&w, GROUND, FLOOR), terrain(&start, GROUND, FLOOR));
                continue;
            }
            fallen += 1;
            assert_eq!(terrain(&w, UPPER, FLOOR), above);
            assert_eq!(terrain(&w, GROUND, FLOOR), below);
            let open = above == "t_open_air";
            assert_eq!(rubble(&w, FLOOR), !open);
            assert_eq!(amount(&w, FLOOR, "anvil"), u16::from(!open));
            let mut w = resume(&w, in_ground_floor(EMPTY), floors);
            look(&mut w, GROUND, floors);
            assert_eq!(amount(&w, FLOOR, "anvil"), u16::from(open));
        }
        assert!(fallen > 0, "{above}");
    }
}

/// The survivor's own place on an upper floor stays while the survivor is
/// expected back there, because a save has to put them somewhere. Save at
/// that point, go up, step aside, and the floor opens behind them with what
/// lay on it.
#[test]
fn a_floor_waits_for_the_survivor_to_leave() {
    fn floors(id: &str) -> World<'static> {
        match id {
            UPPER => place(data(), ["=====", "=====", "====="], WALL),
            _ => tower(id),
        }
    }
    let mut w = in_ground_floor(EMPTY);
    w.enter_zone(GROUND, Some(floors(GROUND))).unwrap();
    w.enter_zone(UPPER, Some(floors(UPPER))).unwrap();
    w.enter_zone(GROUND, None).unwrap();
    assert!(w.bash_at(WALL).unwrap());
    assert_eq!(terrain(&w, UPPER, WALL), "t_flat_roof");

    let mut copy = resume(&w, in_ground_floor(EMPTY), floors);
    for w in [&mut w, &mut copy] {
        w.enter_zone(UPPER, None).unwrap();
        assert_eq!(terrain(w, UPPER, WALL), "t_flat_roof");
        assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
        assert_eq!(terrain(w, UPPER, WALL), "t_open_air");
    }
    assert_eq!(saved(&copy), saved(&w));
    resume(&w, in_ground_floor(EMPTY), floors);
}

/// A storey that is generated after the collapse has the same hole as one
/// that was there. An untouched square beside it stays closed.
#[test]
fn a_floor_visited_later_has_the_hole() {
    let mut w = in_ground_floor(EMPTY);
    w.enter_zone(GROUND, Some(tower(GROUND))).unwrap();
    assert!(w.bash_at(WALL).unwrap());
    w.enter_zone(UPPER, Some(tower(UPPER))).unwrap();
    assert_eq!(w.apply(Action::Wait), Outcome::Waited);
    assert_eq!(terrain(&w, UPPER, WALL), "t_open_air");
    assert_eq!(terrain(&w, UPPER, p(2, 1)), "t_flat_roof");
    resume(&w, in_ground_floor(EMPTY), tower);
}

/// A creature over a broken wall lands on the floor below and takes the 60
/// points of a medium body. A bird keeps its place, and so does its tile.
#[test]
fn a_creature_falls_with_its_floor() {
    for (kind, falls) in [("walker", true), ("bird", false)] {
        let mut above = place(data(), ["=====", "=====", "====="], p(3, 1));
        above.spawn_monster(WALL, kind).unwrap();
        let mut w = in_ground_floor(EMPTY);
        w.enter_zone(GROUND, Some(tower(GROUND))).unwrap();
        w.enter_zone(UPPER, Some(above)).unwrap();
        w.enter_zone(GROUND, None).unwrap();
        assert!(w.bash_at(WALL).unwrap());
        let here: Vec<_> = w.monsters().iter().map(|m| m.hp).collect();
        assert_eq!(here, if falls { vec![140] } else { vec![] }, "{kind}");
        let tile = if falls { "t_open_air" } else { "t_flat_roof" };
        assert_eq!(terrain(&w, UPPER, WALL), tile);
    }
}

/// An upper floor with a zombie on the tile above the wall, and the survivor
/// next to it.
fn haunted(id: &str) -> World<'static> {
    let mut w = match id {
        UPPER => place(data(), ["=====", "=====", "====="], p(0, 1)),
        _ => return tower(id),
    };
    w.spawn_monster(WALL, "riser").unwrap();
    w
}

/// Strike the zombie down where it stands.
fn slay(w: &mut World<'_>) {
    while !w.monsters().is_empty() {
        w.apply(Action::Step(Direction::East));
    }
    assert_eq!(w.corpses().next().unwrap().position, WALL);
}

/// Wait on the floor where the body lies until it rises. The zombie has to
/// stand on a real floor, and saves before and after must load.
fn rises(mut w: World<'static>) {
    let new = || in_ground_floor(EMPTY);
    resume(&w, new(), haunted);
    for _ in 0..7 {
        w.advance_time(360_000).unwrap();
    }
    assert_eq!(w.corpses().count(), 0);
    let zombie = &w.monsters()[0];
    assert!(w.map().standing_cost(zombie.position).is_some());
    resume(&w, new(), haunted);
}

/// A body is a thing that lies on its floor, so it falls with it. It comes
/// back to life on the ground and not in the air above the hole.
#[test]
fn a_body_falls_with_its_floor() {
    let mut w = in_ground_floor(EMPTY);
    w.enter_zone(GROUND, Some(haunted(GROUND))).unwrap();
    w.enter_zone(UPPER, Some(haunted(UPPER))).unwrap();
    slay(&mut w);
    let died = w.corpses().next().unwrap().clone();
    w.enter_zone(GROUND, None).unwrap();
    assert_eq!(w.corpses().count(), 0);
    let mut early = resume(&w, in_ground_floor(EMPTY), haunted);
    for w in [&mut w, &mut early] {
        assert!(w.bash_at(WALL).unwrap());
        let body = w.corpses().next().unwrap();
        assert_eq!(body.position, WALL);
        assert_eq!(
            (&body.monster, body.died_at, body.revive_at),
            (&died.monster, died.died_at, died.revive_at)
        );
        assert_eq!(terrain(w, UPPER, WALL), "t_open_air");
    }
    assert_eq!(saved(&early), saved(&w));
    let mut above = w.clone();
    above.enter_zone(UPPER, None).unwrap();
    assert_eq!(above.corpses().count(), 0);
    rises(w);
}

/// The floor of a zombie stays while the survivor is up there with it. Once
/// the zombie is dead the tile opens, and the body lands on a floor whose
/// clock stopped before the death.
#[test]
fn a_body_falls_to_a_floor_left_before_the_death() {
    let mut w = in_ground_floor(EMPTY);
    w.enter_zone(GROUND, Some(haunted(GROUND))).unwrap();
    assert!(w.bash_at(WALL).unwrap());
    w.enter_zone(UPPER, Some(haunted(UPPER))).unwrap();
    assert_eq!(terrain(&w, UPPER, WALL), "t_flat_roof");
    while !w.monsters().is_empty() {
        w.apply(Action::Step(Direction::East));
    }
    assert_eq!(w.apply(Action::Wait), Outcome::Waited);
    assert_eq!(terrain(&w, UPPER, WALL), "t_open_air");
    assert_eq!(w.corpses().count(), 0);
    let mut w = resume(&w, in_ground_floor(EMPTY), haunted);
    w.enter_zone(GROUND, None).unwrap();
    assert_eq!(w.corpses().next().unwrap().position, WALL);
    rises(w);
}

/// A flying creature keeps the top tile closed while the one below it opens.
/// Once it is dead, nothing is left between the top and the ground, and that
/// is where its body and the anvil beside it have to land.
#[test]
fn things_fall_through_an_open_floor() {
    fn floors(id: &str) -> World<'static> {
        let mut w = match id {
            TOP => place(data(), ["=====", "=====", "====="], p(0, 1)),
            _ => return tower(id),
        };
        w.spawn_monster(WALL, "chick").unwrap();
        w
    }
    let mut w = in_ground_floor(EMPTY);
    for id in [GROUND, UPPER, TOP] {
        w.enter_zone(id, Some(floors(id))).unwrap();
    }
    w.place_item_by_id(WALL, "anvil", 1).unwrap();
    w.enter_zone(UPPER, None).unwrap();
    w.enter_zone(GROUND, None).unwrap();
    assert!(w.bash_at(WALL).unwrap());
    assert_eq!(terrain(&w, UPPER, WALL), "t_open_air");
    assert_eq!(terrain(&w, TOP, WALL), "t_flat_roof");
    w.enter_zone(TOP, None).unwrap();
    while !w.monsters().is_empty() {
        w.apply(Action::Step(Direction::East));
    }
    assert_eq!(w.apply(Action::Wait), Outcome::Waited);
    assert_eq!(terrain(&w, TOP, WALL), "t_open_air");
    let mut w = resume(&w, in_ground_floor(EMPTY), floors);
    w.enter_zone(UPPER, None).unwrap();
    assert_eq!((amount(&w, WALL, "anvil"), w.corpses().count()), (0, 0));
    w.enter_zone(GROUND, None).unwrap();
    assert_eq!(amount(&w, WALL, "anvil"), 1);
    assert_eq!(w.corpses().next().unwrap().position, WALL);
}

/// A floor that falls on a floor nobody is on can leave a creature there.
/// Its time on the ground counts from when that floor stood still, however
/// long the survivor has been away.
#[test]
fn a_creature_falls_to_a_floor_left_long_ago() {
    fn floors(id: &str) -> World<'static> {
        match id {
            GROUND => place(data(), [".....", ".WW..", "....."], p(0, 1)),
            UPPER => place(data(), ["=====", "=Wff=", "====="], p(4, 0)),
            TOP => {
                let mut w = place(data(), ["=====", "=====", "====="], p(4, 0));
                for x in 2..=3 {
                    w.spawn_monster(p(x, 1), "walker").unwrap();
                }
                w
            }
            _ => tower(id),
        }
    }
    let mut start = in_ground_floor(EMPTY);
    for id in [GROUND, UPPER, TOP] {
        start.enter_zone(id, Some(floors(id))).unwrap();
    }
    start.enter_zone(UPPER, None).unwrap();
    start.enter_zone(GROUND, None).unwrap();
    start.advance_time(100_000).unwrap();
    let state = saved(&start);
    let mut landed = 0;
    for seed in 1..=1000 {
        let mut state = state.clone();
        state["settlement"]["rolls"] = json!(seed_dice(seed));
        let mut w = load(&state, in_ground_floor(EMPTY), floors);
        assert!(w.bash_at(WALL).unwrap());
        let mut up = w.clone();
        up.enter_zone(UPPER, None).unwrap();
        if up.monsters().is_empty() {
            continue;
        }
        landed += 1;
        resume(&w, in_ground_floor(EMPTY), floors);
    }
    assert!(landed > 0);
}

/// Furniture beside a door can keep it shut, and a floor on firm ground is
/// harder to break. Both read their own force from the data, here one the
/// survivor never reaches.
#[test]
fn blocked_doors_and_firm_floors_hold() {
    for (row, breaks) in [(".+...", true), (".+b..", false), (".d...", false)] {
        let mut w = in_ground_floor([".....", row, "....."]);
        assert_eq!(w.bash_at(WALL).unwrap(), breaks, "{row}");
        let mut old = campaign(data(), [".....", row, "....."], Wave::of_release("0.208.0"));
        assert!(old.bash_at(WALL).unwrap(), "{row}");
    }
}

/// The new rules of a tile are part of a new campaign, so other data must not
/// load it. A campaign from before the wave never recorded them.
#[test]
fn only_a_new_campaign_binds_the_collapse_rules() {
    let other: &'static Catalog = Box::leak(Box::new(rules(501)));
    for (wave, loads) in [
        (Wave::CURRENT, false),
        (Wave::of_release("0.208.0").unwrap(), true),
    ] {
        let w = campaign(data(), EMPTY, Some(wave));
        let snapshot = serde_json::from_value(saved(&w)).unwrap();
        let mut fresh = campaign(other, EMPTY, Some(wave));
        let result = fresh.restore_snapshot(&snapshot, |_| unreachable!());
        assert_eq!(result.is_ok(), loads, "{wave:?}: {result:?}");
    }
}

/// Campaigns of every earlier release keep what they had: a wall without a
/// result of its own cannot break and costs neither time nor dice, a door
/// breaks with one roll for the force and one for its debris, and the floors
/// above never move.
#[test]
fn an_earlier_campaign_keeps_its_walls() {
    for wave in [None, Some("0.207.0"), Some("0.208.0")] {
        let wave = wave.map(|v| Wave::of_release(v).unwrap());
        let mut w = campaign(data(), [".....", ".Wf..", "+...."], wave);
        let before = saved(&w);
        assert!(w.bash_at(WALL).is_err());
        assert_eq!(saved(&w), before);
        let rolls = |w: &World<'_>| saved(w)["settlement"]["rolls"].as_u64().unwrap();
        let start = rolls(&w);
        assert!(w.bash_at(p(0, 2)).unwrap());
        assert_eq!(amount(&w, p(0, 2), "splinter"), 2);
        assert_eq!((start, rolls(&w)), OLD_ROLLS, "{wave:?}");
    }
    let mut w = below_the_tower(Wave::of_release("0.208.0").unwrap());
    let before = saved(&w);
    assert!(w.bash_at(WALL).is_err());
    assert_eq!(saved(&w), before);
}

/// The survivor's dice before and after one broken door, taken from the
/// release before this wave.
const OLD_ROLLS: (u64, u64) = (7_165_917_910_188_257_901, 4_474_574_220_738_750_124);
