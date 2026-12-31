use super::*;
use crate::{
    catalog::checkout::{data as catalog, data_root},
    Calendar, Cell, Direction, Map, MapSpec, Point, Wave,
};
use anyhow::Result;
use serde_json::json;
use std::sync::OnceLock;

/// All vehicles of the game. Loading them takes seconds.
fn fleet() -> &'static VehicleCatalog {
    static DATA: OnceLock<VehicleCatalog> = OnceLock::new();
    DATA.get_or_init(|| VehicleCatalog::load(&data_root().join("json")).unwrap())
}

/// A wide field at ground level.
fn field() -> Result<World<'static>> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": vec![".".repeat(60); 60],
        "fill_ter": "t_pavement",
        "terrain": { ".": "t_pavement" }
    }))?;
    let mut world = World::new(spec.build(catalog())?, Point { x: 1, y: 1 })?;
    world.enable_wave(Wave::CURRENT)?;
    world.enable_vehicles(fleet(), Calendar::default())?;
    Ok(world)
}

/// Ground that can break, all of one kind.
fn field_on(ground: &str) -> Result<World<'static>> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": vec![".".repeat(60); 60],
        "fill_ter": ground,
        "terrain": { ".": ground }
    }))?;
    let mut world = World::new(spec.build(catalog())?, Point { x: 1, y: 1 })?;
    world.set_survivor(crate::Survivor::new(catalog()))?;
    world.enable_wave(Wave::CURRENT)?;
    world.enable_settlement(Calendar::default())?;
    world.enable_vehicles(fleet(), Calendar::default())?;
    Ok(world)
}

/// What BN measured for its own aircraft with full tanks and running engines:
/// mass in kg, power and safe power in W, lift of the rotors and balloons in
/// N, take-off speed, safe and top speed in the air in cm/s. Then the area of
/// the rotors and of the propellers, the lift of the wings and the drag.
type Row = (&'static str, [u32; 8], [f64; 4]);
#[rustfmt::skip]
const BN: &[Row] = &[
    ("2seater2", [1684, 2010406, 1205050, 64573, 0, 0, 15435, 18412], [50.3, 0.0, 0.00, 1.905]),
    ("SmallFlier1", [974, 1005203, 602525, 40045, 0, 0, 15646, 18665], [50.3, 0.0, 0.00, 1.149]),
    ("2seater2_Wreck", [1527, 2013390, 1208034, 64639, 0, 0, 14679, 17504], [50.3, 0.0, 0.00, 2.110]),
    ("SmallFlier2", [1059, 1005203, 602525, 40045, 0, 0, 14564, 17373], [50.3, 0.0, 0.00, 1.327]),
    ("Medevac1", [2047, 2830676, 1697212, 81750, 0, 0, 17903, 21354], [50.3, 0.0, 0.00, 1.793]),
    ("SmallFlier3", [1098, 1005203, 602525, 40045, 0, 0, 13168, 15709], [50.3, 0.0, 0.00, 1.623]),
    ("Medevac2", [2217, 2830676, 1697212, 81750, 0, 0, 17506, 20881], [50.3, 0.0, 0.00, 1.875]),
    ("helicopter_apache_1a", [4849, 2830676, 1697212, 120817, 0, 0, 20845, 24864], [176.7, 0.0, 0.00, 1.954]),
    ("helicopter_apache_1b", [4010, 2830676, 1697212, 120817, 0, 0, 21879, 26097], [176.7, 0.0, 0.00, 1.774]),
    ("helicopter_atomic", [2888, 475000, 427500, 35301, 0, 0, 12273, 12727], [176.7, 0.0, 0.00, 2.179]),
    ("helicopter_atomic_wreck", [1936, 475000, 427500, 35301, 0, 0, 11311, 11729], [176.7, 0.0, 0.00, 2.566]),
    ("helicopter_osprey_2a", [10861, 8946906, 5367546, 273186, 0, 0, 32999, 39353], [190.1, 0.0, 0.00, 1.764]),
    ("helicopter_osprey_2b", [8000, 4472707, 2683027, 136577, 0, 0, 25296, 30168], [95.0, 0.0, 0.00, 1.501]),
    ("helicopter_blackhawk_3a", [3957, 2832168, 1698704, 125807, 0, 0, 18299, 21825], [201.1, 0.0, 0.00, 2.641]),
    ("helicopter_blackhawk_3b", [3811, 2830676, 1697212, 125761, 0, 0, 17232, 20555], [201.1, 0.0, 0.00, 2.977]),
    ("helicopter_gyro", [308, 91758, 54458, 6432, 0, 0, 3935, 4710], [28.3, 0.0, 0.00, 2.900]),
    ("plane_small", [803, 91758, 54458, 0, 0, 2092, 7511, 8990], [0.0, 7.1, 18.00, 0.517]),
    ("floatplane_small", [812, 91758, 54458, 0, 0, 2102, 7511, 8990], [0.0, 7.1, 18.00, 0.517]),
    ("plane_small_wood", [234, 40254, 23854, 0, 0, 1383, 4705, 5635], [0.0, 3.1, 12.00, 0.580]),
    ("biplane_wood", [329, 40254, 23854, 0, 0, 1240, 4982, 5967], [0.0, 3.1, 21.00, 0.517]),
    ("blimp", [1663, 236332, 140844, 0, 33550, 0, 3301, 3946], [0.0, 14.1, 0.00, 6.393]),
    ("airship", [3075, 93250, 60612, 0, 62097, 0, 1769, 2052], [0.0, 3.1, 0.00, 7.805]),
    ("airboat", [1154, 93250, 60612, 0, 20601, 0, 2125, 2465], [0.0, 3.1, 0.00, 5.409]),
    ("passenger_plane", [3859, 235139, 139651, 0, 0, 2765, 8214, 9829], [0.0, 14.1, 49.50, 1.027]),
    ("cargo_plane", [5351, 235139, 139651, 0, 0, 3256, 8133, 9733], [0.0, 14.1, 49.50, 1.047]),
    ("motorcycle_plane", [130, 40254, 23854, 0, 0, 1098, 5206, 6235], [0.0, 7.1, 10.50, 0.610]),
    ("plane_f35_lightning", [1848, 4472707, 2683027, 0, 0, 2292, 29428, 35096], [0.0, 78.5, 34.50, 1.045]),
    ("plane_av8_harrier", [1396, 1415338, 848606, 37857, 0, 0, 18721, 22331], [19.6, 19.6, 33.00, 1.518]),
    ("plane_f15e_eagle", [2751, 8945414, 5366054, 0, 0, 2235, 42392, 50557], [0.0, 157.1, 54.00, 1.007]),
    ("plane_f35_lightning_wreckage", [1627, 4472707, 2683027, 0, 0, 2366, 28077, 33485], [0.0, 78.5, 28.50, 1.148]),
    ("plane_av8_harrier_wreckage", [1346, 1415338, 848606, 37857, 0, 0, 18556, 22134], [19.6, 19.6, 22.50, 1.545]),
    ("plane_f15e_eagle_wreckage", [1777, 4472707, 2683027, 0, 0, 2114, 30230, 36052], [0.0, 78.5, 39.00, 0.990]),
    ("minijet", [3945, 2013390, 1208034, 0, 0, 1920, 17728, 21140], [0.0, 14.1, 105.00, 0.975]),
    ("commercial_airliner", [13557, 5658368, 3391440, 0, 0, 1802, 22736, 27123], [0.0, 28.3, 409.50, 1.498]),
    ("commercial_airliner_cargo", [17519, 5658368, 3391440, 0, 0, 2049, 22736, 27123], [0.0, 28.3, 409.50, 1.498]),
    ("plane_adfx02", [2852, 8945414, 5366054, 0, 0, 2308, 42810, 51055], [0.0, 157.1, 52.50, 0.988]),
    ("delivery_drone", [12, 7040, 6336, 360, 0, 0, 1344, 1394], [0.8, 0.0, 0.00, 1.852]),
    ("combat_drone", [15, 7040, 6336, 360, 0, 0, 1344, 1394], [0.8, 0.0, 0.00, 1.852]),
];

/// What: rotors, balloons, wings, drag, power and the speeds that follow from
/// them are those of BN for every aircraft of the game. Why: whether an
/// aircraft takes off at all hangs on these numbers. How: the table comes from
/// the C++ game (`vehicle::total_lift` and its neighbours), so compare it
/// with the same vehicles here, in the mass that BN gave them.
#[test]
fn every_bn_aircraft_has_the_lift_and_drag_of_bn() -> Result<()> {
    let world = field()?;
    let data = fleet();
    let near = |a: f64, b: f64| (a - b).abs() <= (b.abs() * 0.002).max(0.06);
    let mut wrong = Vec::new();
    for &(name, [mass, power, safe, rotor, balloon, takeoff, slow, fast], shape) in BN {
        let at = Point { x: 30, y: 30 };
        let mut v = world.instantiate_vehicle(name, at, Direction::North, 100)?;
        v.engine_on = true;
        let mut flight = world.aircraft(&v, data).expect("an aircraft");
        let own = flight.weight / GRAVITY;
        // The probe asked before anything had looked under the roofs.
        flight.frame.drag = v.air_drag(data, false);
        flight.weight = f64::from(mass) * GRAVITY;
        let frame = flight.frame;
        let kmh = |cmps: u32| f64::from(cmps) * 0.036;
        let pairs = [
            ("power", flight.watts as f64, power.into()),
            ("safe power", flight.safe_watts as f64, safe.into()),
            ("rotor lift", flight.rotor_lift(), rotor.into()),
            ("balloon", frame.balloon, balloon.into()),
            ("rotor area", frame.rotors, shape[0]),
            ("propeller area", frame.propellers, shape[1]),
            ("wing", frame.wing, shape[2]),
            ("drag", frame.drag, shape[3]),
            (
                "safe speed",
                flight.top_speed(flight.safe_watts),
                slow.into(),
            ),
            ("top speed", flight.top_speed(flight.watts), fast.into()),
            (
                "takeoff",
                flight.takeoff().into(),
                (kmh(takeoff) / 1.609 / 4.0).ceil(),
            ),
        ];
        for (what, ours, theirs) in pairs {
            if !near(ours, theirs) {
                wrong.push(format!("{name} {what}: {ours:.3}, BN {theirs:.3}"));
            }
        }
        // BN fills the tanks less and adds bombs and the pilot.
        if (own - f64::from(mass)).abs() > f64::from(mass) * 0.2 {
            wrong.push(format!("{name} mass: {own:.0}, BN {mass}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}

/// What: how much a fall breaks, against the C++ of BN. Why: BN keeps only
/// the last of its repeated hits, so a heavy vehicle and any vehicle on dirt
/// take nothing, and the port must not correct that by accident. How: drop
/// each vehicle with the measured mass. Where BN takes nothing, nothing may
/// break. Elsewhere the mean of five falls is within 18 points of the mean of
/// BN, whose own three to six falls are up to 26 points apart.
#[test]
fn a_fall_breaks_as_much_as_in_bn() -> Result<()> {
    let falls: [(&str, f64, &str, [u32; 3]); 17] = [
        ("car", 1157.0, "t_pavement", [43, 63, 69]),
        ("2seater2", 1760.0, "t_pavement", [45, 74, 0]),
        ("plane_small", 880.0, "t_pavement", [65, 77, 87]),
        // BN counts 56 after five floors, because its bike breaks in two at
        // the handle and the front (22 % of the health) is gone. No vehicle
        // breaks in two here.
        ("motorcycle", 248.0, "t_pavement", [5, 6, 56 - 22]),
        ("helicopter_gyro", 385.0, "t_pavement", [21, 16, 53]),
        ("bus", 2632.0, "t_pavement", [0, 0, 0]),
        ("helicopter_osprey_2a", 10900.0, "t_pavement", [0, 0, 0]),
        ("motorcycle", 248.0, "t_grass", [0, 8, 10]),
        ("helicopter_gyro", 385.0, "t_grass", [9, 9, 10]),
        ("car", 1157.0, "t_grass", [0, 0, 0]),
        ("plane_small", 881.0, "t_grass", [0, 0, 0]),
        ("bus", 2632.0, "t_grass", [0, 0, 0]),
        ("car", 1157.0, "t_dirt", [0, 0, 0]),
        ("bus", 2632.0, "t_dirt", [0, 0, 0]),
        ("2seater2", 1760.0, "t_dirt", [0, 0, 0]),
        ("helicopter_gyro", 385.0, "t_dirt", [0, 0, 0]),
        ("motorcycle", 248.0, "t_dirt", [0, 0, 0]),
    ];
    for (craft, mass, ground, losses) in falls {
        for (floors, bn) in [1, 2, 5].into_iter().zip(losses) {
            let mut ready = field_on(ground)?;
            let id = ready.spawn_vehicle(craft, Point { x: 30, y: 30 }, Direction::North, 100)?;
            let falls = (0..5).map(|seed| ready.clone().drop_for_test(id, mass, floors, seed));
            let mean = falls.sum::<u32>() / 5;
            assert_eq!(
                mean == 0,
                bn == 0,
                "{craft} {ground} {floors}: {mean}, BN {bn}"
            );
            assert!(
                mean.abs_diff(bn) <= 18,
                "{craft} {ground} {floors}: {mean}, BN {bn}"
            );
        }
    }
    Ok(())
}

/// What: impassable ground furniture (`f_boulder_large` on `t_grass` or
/// `t_floor`) on `z-1` does not hold up an aircraft on `t_open_air` above it,
/// while solid terrain (`t_wall`) still does and pre-`VEH_FLIGHT_TERRAIN_SUPPORT`
/// (`0.237.0`) preserves the old `move_cost().is_none()` behavior.
/// Why: `#340` — a `64 km/h` `blimp` turning over a single `f_boulder_large` at
/// `Z=0` dropped to `0 km/h` and froze at `Z=1`.
/// How: build a `z=0` map with `f_boulder_large` on grass/floor, `t_wall`, and
/// empty grass, build an `elevation=1` `t_open_air` map, and assert `holds_up`
/// for each square under `Wave::CURRENT` and `0.237.0`.
#[test]
fn boulder_below_does_not_support_aircraft_while_wall_does() -> Result<()> {
    let data = catalog();
    let grass = data.terrain("t_grass").unwrap();
    let floor = data.terrain("t_floor").unwrap();
    let wall = data.terrain("t_wall").unwrap();
    let boulder = data.furniture("f_boulder_large").unwrap();
    let air = data.terrain("t_open_air").unwrap();

    let mut cells = vec![
        Cell {
            terrain: grass,
            furniture: None,
        };
        20 * 20
    ];
    let p_boulder_grass = Point { x: 10, y: 10 };
    let p_wall = Point { x: 12, y: 10 };
    let p_grass = Point { x: 14, y: 10 };
    let p_boulder_floor = Point { x: 16, y: 10 };
    cells[10 * 20 + 10].furniture = Some(boulder);
    cells[10 * 20 + 12].terrain = wall;
    cells[10 * 20 + 16] = Cell {
        terrain: floor,
        furniture: Some(boulder),
    };

    let mut sky = Map::from_cells(
        data,
        20,
        20,
        vec![
            Cell {
                terrain: air,
                furniture: None,
            };
            20 * 20
        ],
    );
    sky.set_elevation(1);
    let make = |wave| -> Result<World<'static>> {
        let mut w = World::new(
            Map::from_cells(data, 20, 20, cells.clone()),
            Point { x: 1, y: 1 },
        )?;
        w.enable_wave(wave)?;
        Ok(w)
    };

    let cur = make(Wave::CURRENT)?;
    let below = Some(cur.active_zone());
    assert!(!cur.holds_up(&sky, below, p_boulder_grass));
    assert!(!cur.holds_up(&sky, below, p_boulder_floor));
    assert!(!cur.holds_up(&sky, below, p_grass));
    assert!(cur.holds_up(&sky, below, p_wall));

    let old = make(Wave::of_release("0.237.0").unwrap())?;
    let old_below = Some(old.active_zone());
    assert!(old.holds_up(&sky, old_below, p_boulder_grass));
    assert!(old.holds_up(&sky, old_below, p_wall));
    Ok(())
}
