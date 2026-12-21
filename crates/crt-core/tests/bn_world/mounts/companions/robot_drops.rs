//! BN mapbuffer::add_item_or_charges under the native robot item rules:
//! where a deactivated robot's item and ammo land, and where unloaded
//! rounds spill, on the squares that BN's own crowded and lava cases use.
use super::*;
use crt_core::Direction::{self, East, South, SouthEast};

/// A light turret with 90 rounds east of the survivor, on one submap
/// with the given terrain runs, furniture and floor items. The survivor
/// stands at local (5, 5) and the turret at (6, 5).
fn crowd(terrain: Value, furniture: Value, items: Value) -> BnSave {
    let raw = deployed("mon_turret_light", json!({"9mmfmj":90}));
    crowd_save(raw, terrain, furniture, items)
}

fn crowd_save(raw: Value, terrain: Value, furniture: Value, items: Value) -> BnSave {
    let files = Files::new();
    fs::remove_file(files.0.join("master.gsav")).unwrap();
    fs::remove_file(files.0.join("o.-1.-1")).unwrap();
    let mut row = json!({"version":30,"coordinates":[-1,-1,0],"terrain":terrain});
    if furniture != json!([]) {
        row["furniture"] = furniture;
    }
    if items != json!([]) {
        row["items"] = items;
    }
    files.map(&json!([row]));
    files.write("test.sav", raw);
    files.load().unwrap()
}

fn floor() -> Value {
    json!([["t_floor", 144]])
}

/// Deactivate the turret and return the square it stood on.
fn shut_down(w: &mut World<'static>) -> Point {
    let robot = w.monsters()[0].position;
    w.deactivate_robot(East).unwrap();
    robot
}

fn next(p: Point, dir: Direction) -> Point {
    p.neighbor(dir).unwrap()
}

/// BN's crowded case. The turret stands on an indoor plant (10 L) that
/// already holds 10 rounds; east is NOITEM and south-east is rubble. The
/// 30 L item cannot stay, east refuses it, and the route to the rubble
/// costs 1 + 8 > 8, so it lands south. The 90 rounds fit on the plant
/// and merge into the 10 there, which leaves one stack of 100. A v0.200.0
/// campaign keeps the old drop: both items on the plant, two stacks.
#[test]
fn a_crowded_turret_overflows_south_and_merges_its_rounds() {
    let s = crowd(
        floor(),
        json!([
            [6, 5, "f_indoor_plant"],
            [7, 5, "f_no_item"],
            [7, 6, "f_rubble"]
        ]),
        json!([6,5,[{"typeid":"9mmfmj","charges":10}]]),
    );
    let mut w = reloading(&s);
    let robot = shut_down(&mut w);
    assert!(on(&w, robot, "bot_turret_light").is_empty());
    assert_eq!(on(&w, next(robot, South), "bot_turret_light").len(), 1);
    for dir in [East, SouthEast] {
        assert!(on(&w, next(robot, dir), "bot_turret_light").is_empty());
    }
    assert_eq!(on(&w, robot, "9mmfmj").len(), 1);
    assert_eq!(units(&w, robot, "9mmfmj"), 100);
    assert_eq!(
        w.instances()
            .filter(|it| it.position == Some(robot))
            .count(),
        1
    );
    reloaded(&s, &w);

    let mut old = current(&s);
    let robot = shut_down(&mut old);
    assert_eq!(on(&old, robot, "bot_turret_light").len(), 1);
    assert_eq!(on(&old, robot, "9mmfmj").len(), 2);
    assert_eq!(units(&old, robot, "9mmfmj"), 100);
}

/// BN's lava case. Lava is DESTROY_ITEM, so add_item_or_charges skips the
/// origin and the item overflows east, while spawn_an_item destroys the
/// rounds before they are placed. A v0.200.0 campaign leaves both on the
/// lava, as before.
#[test]
fn a_turret_on_lava_drops_its_item_east_and_loses_its_rounds() {
    let s = crowd(
        json!([["t_floor", 66], "t_lava", ["t_floor", 77]]),
        json!([]),
        json!([]),
    );
    let mut w = reloading(&s);
    let robot = shut_down(&mut w);
    assert_eq!(
        w.instances()
            .filter(|it| it.position == Some(robot))
            .count(),
        0
    );
    assert_eq!(on(&w, next(robot, East), "bot_turret_light").len(), 1);
    assert!(ids(&w, "9mmfmj").is_empty());
    reloaded(&s, &w);

    let mut old = current(&s);
    let robot = shut_down(&mut old);
    assert_eq!(on(&old, robot, "bot_turret_light").len(), 1);
    assert_eq!(units(&old, robot, "9mmfmj"), 90);
}

/// The overflow route allows at most 8 cost. A piano costs 8 to enter, so
/// east of the plant it is reachable (0 + 8) and takes the item, while
/// south-east it is not (1 + 8), and the item lands south. Neither the
/// piano nor the floor is NOITEM or SEALED, so only the route decides.
#[test]
fn the_overflow_route_stops_past_eight() {
    for (furniture, lands) in [
        (json!([[6, 5, "f_indoor_plant"], [7, 5, "f_piano"]]), East),
        (
            json!([
                [6, 5, "f_indoor_plant"],
                [7, 5, "f_no_item"],
                [7, 6, "f_piano"]
            ]),
            South,
        ),
    ] {
        let s = crowd(floor(), furniture, json!([]));
        let mut w = reloading(&s);
        let robot = shut_down(&mut w);
        assert_eq!(
            on(&w, next(robot, lands), "bot_turret_light").len(),
            1,
            "{lands:?}"
        );
        assert_eq!(units(&w, robot, "9mmfmj"), 90);
    }
}

/// A floor without furniture uses BN's DEFAULT_MAX_VOLUME_IN_SQUARE of
/// 1000 L. Five 175 L hauler frames leave room for the 30 L turret, so it
/// stays. Six hold 1050 L, more than the square takes, so it moves east.
#[test]
fn a_bare_floor_holds_one_thousand_liters() {
    for (frames, lands) in [(5, None), (6, Some(East))] {
        let pile: Vec<_> = (0..frames)
            .map(|_| json!({"typeid":"bot_haulerbot"}))
            .collect();
        let s = crowd(floor(), json!([]), json!([6, 5, pile]));
        let mut w = reloading(&s);
        let robot = shut_down(&mut w);
        let at = lands.map_or(robot, |dir| next(robot, dir));
        assert_eq!(on(&w, at, "bot_turret_light").len(), 1, "{frames}");
        assert_eq!(on(&w, robot, "bot_haulerbot").len(), frames);
    }
}

/// BN's valid_limits refuses a square with MAX_ITEM_IN_SQUARE (4096)
/// items, and checks it before a merge. The item comes first, so with
/// 4094 single rounds both stay and the 90 rounds join the first round;
/// with 4095 the item makes the square full and the rounds move east;
/// with 4096 both move east.
#[test]
fn a_square_holds_fewer_than_4096_items() {
    for (pile, item, ammo) in [
        (4094, None, None),
        (4095, None, Some(East)),
        (4096, Some(East), Some(East)),
    ] {
        let rounds: Vec<_> = (0..pile)
            .map(|_| json!({"typeid":"9mmfmj","charges":1}))
            .collect();
        let s = crowd(floor(), json!([]), json!([6, 5, rounds]));
        let mut w = reloading(&s);
        let robot = shut_down(&mut w);
        let at = |dir: Option<Direction>| dir.map_or(robot, |d| next(robot, d));
        assert_eq!(on(&w, at(item), "bot_turret_light").len(), 1, "{pile}");
        assert_eq!(
            units(&w, robot, "9mmfmj"),
            pile + if ammo.is_none() { 90 } else { 0 }
        );
        if ammo.is_some() {
            assert_eq!(units(&w, at(ammo), "9mmfmj"), 90, "{pile}");
        }
    }
}

/// i_add_or_drop spills rounds the survivor cannot carry with
/// add_item_or_charges. On a NOITEM square they overflow to the first
/// square that takes them, east, where the turret stands. When the other
/// squares within two are SEALED rubble, or pianos diagonally adjacent
/// that the route cannot reach (1 + 8), nothing takes them, so BN refuses
/// the unload and nothing changes. The plain floor is the control, where
/// the rounds stay at the feet.
#[test]
fn unloaded_rounds_overflow_from_a_noitem_square() {
    let boxed: Vec<_> = (3..=7)
        .flat_map(|x| (3..=7).map(move |y| (x, y)))
        .map(|(x, y)| {
            let kind = match (x, y) {
                (5, 5) => "f_no_item",
                (4 | 6, 4 | 6) => "f_piano",
                _ => "f_rubble",
            };
            json!([x, y, kind])
        })
        .collect();
    for (furniture, lands) in [
        (json!([]), Some(None)),
        (json!([[5, 5, "f_no_item"]]), Some(Some(East))),
        (Value::Array(boxed), None),
    ] {
        let mut raw = deployed("mon_turret_light", json!({"9mmfmj":90}));
        raw["player"]["worn"] = json!([]);
        raw["player"]["weapon"] = json!({"typeid":"hammer"});
        let s = crowd_save(raw, floor(), furniture, json!([]));
        let mut w = reloading(&s);
        w.set_manual_pickup(true);
        let player = w.player();
        let original = state(&w);
        let result = w.unload_robot(East, "9mmfmj", "9mmfmj");
        match lands {
            Some(dir) => {
                assert_eq!(result.unwrap().moves, 100);
                let at = dir.map_or(player, |d| next(player, d));
                assert_eq!(units(&w, at, "9mmfmj"), 90, "{dir:?}");
                assert!(turret_ammo(&w).is_empty());
                let mut copy = reloading(&s);
                copy.set_manual_pickup(true);
                resume_from(copy, &w);
            }
            None => {
                let error = format!("{:#}", result.unwrap_err());
                assert!(error.contains("can't unload"), "{error}");
                assert_eq!(state(&w), original);
            }
        }
    }
}
