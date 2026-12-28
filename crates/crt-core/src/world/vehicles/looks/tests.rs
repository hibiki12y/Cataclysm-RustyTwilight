//! The displayed part of a vehicle square against the rules of BN
//! `vehicle::part_displayed_at` and `cata_tiles::draw_vpart`.
use super::*;
use crate::{
    catalog::checkout::data as catalog, vehicles::VehicleCatalog, Calendar, Cell, Map, Survivor,
    Wave,
};
use serde_json::{json, Value};

const HERE: Point = Point { x: 10, y: 10 };

/// A one-square vehicle at `HERE` with these parts in this order.
fn rig(facing: Direction, parts: &[&str]) -> World<'static> {
    let part = |id: &str, location: &str, symbol: &str, flags: &[&str]| {
        json!({"type":"vehicle_part","id":id,"item":"steel_chunk","location":location,
            "symbol":symbol,"broken_symbol":"#","color":"light_red","durability":100,
            "flags":flags})
    };
    let mut rows: Vec<Value> = vec![
        part("frame", "structure", "h", &["MOUNTABLE", "INITIAL_PART"]),
        part("seat", "center", "^", &["SEAT", "BOARDABLE"]),
        part(
            "door",
            "center",
            "+",
            &["OBSTACLE", "OPENABLE", "BOARDABLE"],
        ),
        part("bin", "on_cargo", "=", &["CARGO"]),
        part("rack", "on_roof", "o", &[]),
        part("roof", "roof", "r", &["ROOF"]),
        part("plate", "armor", "a", &["ARMOR"]),
    ];
    rows[1]["looks_like"] = json!("frame");
    rows[0]["looks_like"] = json!("f_crate_o");
    rows.push(json!({"type":"vehicle","id":"rig","name":"rig",
        "parts":[{"x":0,"y":0,"parts":parts}]}));
    let fleet = VehicleCatalog::from_json(&json!(rows).to_string()).unwrap();
    let data = catalog();
    let floor = Cell {
        terrain: data.terrain("t_floor").unwrap(),
        furniture: None,
    };
    let map = Map::from_cells(data, 24, 24, vec![floor; 24 * 24]);
    let mut w = World::new(map, Point { x: 2, y: 2 }).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_vehicles(&fleet, Calendar::default()).unwrap();
    w.spawn_vehicle("rig", HERE, facing, 0).unwrap();
    w
}

fn shown<'w>(w: &'w World<'_>, above: bool) -> DisplayedPart<'w> {
    w.displayed_part(w.vehicle(1).unwrap(), HERE, above)
        .unwrap()
}

/// The highest part shows and the others do not. Eyes on a higher floor see
/// the roof, but a part on the roof still covers it. Why: a square that shows
/// all its parts at once looks like none of them. Each list differs from the
/// one before by the part that must win.
#[test]
fn the_highest_part_of_a_square_shows() {
    use Direction::East;
    let cases: [(&[&str], &str, &str); 5] = [
        (&["frame", "plate"], "frame", "frame"),
        (&["frame", "roof", "plate"], "frame", "roof"),
        (&["frame", "seat", "roof"], "seat", "roof"),
        (&["frame", "seat", "bin", "roof"], "bin", "roof"),
        (&["frame", "seat", "rack", "roof"], "rack", "rack"),
    ];
    for (parts, level, above) in cases {
        let w = rig(East, parts);
        assert_eq!(shown(&w, false).part, level, "{parts:?}");
        assert_eq!(shown(&w, true).part, above, "{parts:?} from above");
    }
}

/// The survivor aboard looks through what is on the roof of that vehicle.
/// Why: BN hides it, or the driver would not see the own seat. The same
/// square is read before and after boarding.
#[test]
fn a_passenger_looks_through_the_roof_rack() {
    let mut w = rig(Direction::East, &["frame", "seat", "rack"]);
    assert_eq!(shown(&w, false).part, "rack");
    w.player = HERE;
    w.fleet.as_mut().unwrap().state.boarded = Some(1);
    assert_eq!(w.boarded_vehicle().map(|v| v.id), Some(1));
    assert_eq!(shown(&w, false).part, "seat");
}

/// An open part and a broken one have their own letters, the color stays,
/// and the stand-ins follow `looks_like` from part to part to the furniture.
/// Why: a tileset without the tile draws exactly these.
#[test]
fn letters_and_stand_ins_follow_the_state_and_the_data() {
    let mut w = rig(Direction::East, &["frame", "door"]);
    assert_eq!(
        (shown(&w, false).glyph, shown(&w, false).open),
        ('+', false)
    );
    w.vehicle_mut(1).parts[1].systems.set_open(true);
    assert_eq!(
        (shown(&w, false).glyph, shown(&w, false).open),
        ('\'', true)
    );

    let mut w = rig(Direction::East, &["frame", "seat"]);
    let seat = shown(&w, false);
    assert_eq!((seat.glyph, seat.color), ('>', "light_red"));
    assert_eq!(seat.looks, ["vp_frame", "vp_f_crate_o", "f_crate_o"]);
    w.vehicle_mut(1).parts[1].hp = 0;
    let seat = shown(&w, false);
    assert_eq!((seat.glyph, seat.color), ('#', "light_red"));
    assert!(seat.broken);
}

/// Letters turn with the vehicle. Why: BN data draws every vehicle as it
/// faces east, and a diagonal one leans to the south or the north.
#[test]
fn letters_turn_with_the_vehicle() {
    use Direction::*;
    for (facing, arrow, line) in [
        (East, '>', '│'),
        (SouthEast, 'v', '─'),
        (South, 'v', '─'),
        (SouthWest, 'v', '─'),
        (West, '<', '│'),
        (NorthWest, '^', '─'),
        (North, '^', '─'),
        (NorthEast, '^', '─'),
    ] {
        let w = rig(facing, &["frame", "seat"]);
        assert_eq!(shown(&w, false).glyph, arrow, "{facing:?}");
        let w = rig(facing, &["frame"]);
        assert_eq!(shown(&w, false).glyph, line, "{facing:?}");
    }
}

/// Cargo marks its square only while an intact part holds it. Why: BN
/// highlights a trunk with something in it, never an empty or a broken one.
#[test]
fn only_an_intact_part_with_cargo_is_laden() {
    let mut w = rig(Direction::East, &["frame", "bin"]);
    assert!(!shown(&w, false).laden);
    w.vehicle_mut(1).cargo_parts.push(1);
    assert!(shown(&w, false).laden);
    w.vehicle_mut(1).parts[1].hp = 0;
    assert!(!shown(&w, false).laden);
}

/// The mixer gives the numbers of BN's lookup3 and depends on the mount only.
/// Why: the tile variant must not change while a vehicle rolls.
#[test]
fn the_variant_belongs_to_the_mount() {
    assert_eq!(mixed([0, 0]), 0);
    let w = rig(Direction::East, &["frame"]);
    let turned = rig(Direction::North, &["frame"]);
    assert_eq!(shown(&w, false).seed, shown(&turned, false).seed);
    assert_ne!(mixed([1, 0]), mixed([0, 1]));
    assert_ne!(mixed([1, 0]), mixed([-1, 0]));
}
