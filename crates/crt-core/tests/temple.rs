use crt_core::{Calendar, Catalog, MapSpec, Point, Survivor, TimedEventKind, Wave, World};
use serde_json::json;

fn temple_data() -> Catalog {
    let ter = |id: &str, cost: i32, flags: &[&str]| {
        json!({
            "type": "terrain",
            "id": id,
            "name": id,
            "move_cost": cost,
            "symbol": ".",
            "flags": flags
        })
    };
    let mon = |id: &str| {
        json!({
            "type": "MONSTER",
            "id": id,
            "hp": 20,
            "speed": 0,
            "flags": ["IMMOBILE"]
        })
    };
    Catalog::from_json(
        &json!([
            ter("t_floor", 2, &["TRANSPARENT"]),
            ter("t_dirt", 2, &["TRANSPARENT"]),
            ter("t_rock_floor", 2, &["TRANSPARENT"]),
            ter("t_water_sh", 4, &["TRANSPARENT"]),
            ter("t_water_dp", 0, &["TRANSPARENT", "SWIMMABLE", "DEEP_WATER"]),
            ter("t_grate", 2, &["TRANSPARENT"]),
            ter("t_stairs_down", 2, &["TRANSPARENT"]),
            ter("t_orifice", 2, &["TRANSPARENT"]),
            ter("t_switch_rg", 2, &["TRANSPARENT"]),
            ter("t_switch_gb", 2, &["TRANSPARENT"]),
            ter("t_switch_rb", 2, &["TRANSPARENT"]),
            ter("t_switch_even", 2, &["TRANSPARENT"]),
            ter("t_pedestal_temple", 2, &["TRANSPARENT"]),
            ter("t_pedestal_wyrm", 2, &["TRANSPARENT"]),
            ter("t_rock_red", 0, &[]),
            ter("t_floor_red", 2, &["TRANSPARENT"]),
            ter("t_rock_green", 0, &[]),
            ter("t_floor_green", 2, &["TRANSPARENT"]),
            ter("t_rock_blue", 0, &[]),
            ter("t_floor_blue", 2, &["TRANSPARENT"]),
            mon("mon_sewer_snake"),
            mon("mon_dermatik"),
            mon("mon_spider_widow_giant"),
            mon("mon_spider_cellar_giant"),
            mon("mon_dark_wyrm"),
            {
                "type": "GENERIC",
                "id": "petrified_eye",
                "name": "petrified eye",
                "symbol": "*",
                "weight": "100 g",
                "volume": "250 ml"
            }
        ])
        .to_string(),
    )
    .unwrap()
}

fn build_world<'a>(
    data: &'a Catalog,
    rows: &[&str],
    player: Point,
    wave: Option<Wave>,
) -> World<'a> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "terrain": {
            ".": "t_floor",
            "f": "t_rock_floor",
            "s": "t_water_sh",
            "d": "t_water_dp",
            "g": "t_grate",
            "o": "t_orifice",
            "R": "t_rock_red",
            "r": "t_floor_red",
            "G": "t_rock_green",
            "k": "t_floor_green",
            "B": "t_rock_blue",
            "b": "t_floor_blue",
            "1": "t_switch_rg",
            "2": "t_switch_gb",
            "3": "t_switch_rb",
            "4": "t_switch_even",
            "P": "t_pedestal_temple",
            "W": "t_pedestal_wyrm"
        },
        "fill_ter": "t_floor"
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), player).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_lifecycle(11).unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w
}

/// The rock that a switch raises pushes a monster to a free square and leaves
/// the floor under the survivor. A creature inside rock would make a save
/// that does not load, so the world has to survive a save here.
#[test]
fn a_switch_closes_no_creature_in_rock() {
    let data = temple_data();
    let rows = ["1rr.......", ".........."];
    let start = || {
        let mut w = build_world(&data, &rows, Point { x: 1, y: 0 }, Some(Wave::CURRENT));
        w.spawn_monster(Point { x: 2, y: 0 }, "mon_dermatik")
            .unwrap();
        w
    };
    let mut w = start();
    assert_eq!(w.flip_temple_switch(Point { x: 0, y: 0 }).unwrap(), 1);
    let id = |x| w.map().at(Point { x, y: 0 }).unwrap().terrain.id.clone();
    assert_eq!(
        (id(1).as_str(), id(2).as_str()),
        ("t_floor_red", "t_rock_red")
    );
    assert_ne!(w.monsters()[0].position, Point { x: 2, y: 0 });
    let mut copy = start();
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
}

/// `fswitch` toggles matching colored rock/floor tiles within `y..=y+5`
/// (`t_switch_even` only toggles odd row offsets) and schedules
/// `TempleSpawn` in 3 seconds.
#[test]
fn fswitch_toggles_colored_rocks_and_floors_and_spawns_monster() {
    let data = temple_data();
    let rows = [
        "1RGrG.....",
        "4RBG......",
        ".RGB......",
        "..........",
        "..........",
        "..........",
        "R.........",
    ];
    let mut w = build_world(&data, &rows, Point { x: 0, y: 0 }, Some(Wave::CURRENT));
    let changed = w.flip_temple_switch(Point { x: 0, y: 0 }).unwrap();
    assert_eq!(changed, 8);
    assert_eq!(
        w.map().at(Point { x: 1, y: 0 }).unwrap().terrain.id,
        "t_floor_red"
    );
    assert_eq!(
        w.map().at(Point { x: 2, y: 0 }).unwrap().terrain.id,
        "t_floor_green"
    );
    assert_eq!(
        w.map().at(Point { x: 3, y: 0 }).unwrap().terrain.id,
        "t_rock_red"
    );
    assert_eq!(
        w.map().at(Point { x: 4, y: 0 }).unwrap().terrain.id,
        "t_floor_green"
    );
    // Row 6 is beyond y + 5 and must stay unchanged.
    assert_eq!(
        w.map().at(Point { x: 0, y: 6 }).unwrap().terrain.id,
        "t_rock_red"
    );
    assert!(w.event_queued(TimedEventKind::TempleSpawn));

    // After 3 seconds a temple monster spawns near the survivor.
    assert!(w.monsters().is_empty());
    w.advance_time(300).unwrap();
    assert_eq!(w.monsters().len(), 1);
    assert!(!w.event_queued(TimedEventKind::TempleSpawn));

    // `t_switch_even` toggles only odd row offsets from its y coordinate.
    let mut w2 = build_world(&data, &rows, Point { x: 0, y: 0 }, Some(Wave::CURRENT));
    let c2 = w2.flip_temple_switch(Point { x: 0, y: 1 }).unwrap();
    assert_eq!(c2, 4);
    assert_eq!(
        w2.map().at(Point { x: 1, y: 1 }).unwrap().terrain.id,
        "t_rock_red"
    );
    assert_eq!(
        w2.map().at(Point { x: 1, y: 2 }).unwrap().terrain.id,
        "t_floor_red"
    );
}

/// Placing a carried `petrified_eye` on `t_pedestal_temple` consumes the eye,
/// turns the pedestal into `t_dirt`, and opens `t_grate` into `t_stairs_down`
/// after 10 seconds.
#[test]
fn pedestal_temple_consumes_eye_and_opens_grates() {
    let data = temple_data();
    let mut w = build_world(&data, &[".P.g."], Point { x: 0, y: 0 }, Some(Wave::CURRENT));
    let eye_kind = data.item_kind("petrified_eye").unwrap();
    let eye = w.give_starting_item(eye_kind).unwrap();
    assert!(w.use_temple_pedestal(Point { x: 1, y: 0 }).unwrap());
    assert!(w.instance(eye).is_none());
    assert_eq!(
        w.map().at(Point { x: 1, y: 0 }).unwrap().terrain.id,
        "t_dirt"
    );
    assert!(w.event_queued(TimedEventKind::TempleOpen));

    w.advance_time(1000).unwrap();
    assert_eq!(
        w.map().at(Point { x: 3, y: 0 }).unwrap().terrain.id,
        "t_stairs_down"
    );
}

/// `start_temple_flood` expands `t_water_sh` across `t_rock_floor` and deepens
/// `t_water_sh` adjacent to `t_water_dp`, surviving snapshot save/restore.
#[test]
fn temple_flood_expands_water_in_stages_and_persists() {
    let data = temple_data();
    let mut w = build_world(&data, &["dsff."], Point { x: 4, y: 0 }, Some(Wave::CURRENT));
    let start = w.clone();
    w.start_temple_flood(2).unwrap();
    assert!(w.event_queued(TimedEventKind::TempleFlood));

    // Snapshot & restore while flood is queued.
    let saved = w.snapshot().unwrap();
    let mut restored = start;
    restored
        .restore_snapshot(&saved, |_| unreachable!())
        .unwrap();
    assert!(restored.event_queued(TimedEventKind::TempleFlood));

    restored.advance_time(200).unwrap();
    assert_eq!(
        restored.map().at(Point { x: 1, y: 0 }).unwrap().terrain.id,
        "t_water_dp"
    );
    assert_eq!(
        restored.map().at(Point { x: 2, y: 0 }).unwrap().terrain.id,
        "t_water_sh"
    );
    assert_eq!(
        restored.map().at(Point { x: 3, y: 0 }).unwrap().terrain.id,
        "t_rock_floor"
    );
    // Still reschedules because more tiles can flood.
    assert!(restored.event_queued(TimedEventKind::TempleFlood));

    restored.advance_time(300).unwrap();
    assert_eq!(
        restored.map().at(Point { x: 3, y: 0 }).unwrap().terrain.id,
        "t_water_sh"
    );
}

/// Earlier waves (`0.209.0`) reject temple actions and flood triggers, and
/// current-wave games refuse out-of-reach switches and pedestals.
#[test]
fn temple_actions_respect_wave_gate() {
    let data = temple_data();
    let mut old = build_world(
        &data,
        &["1PW."],
        Point { x: 3, y: 0 },
        Wave::of_release("0.209.0"),
    );
    assert!(old.flip_temple_switch(Point { x: 0, y: 0 }).is_err());
    assert!(old.use_temple_pedestal(Point { x: 1, y: 0 }).is_err());
    assert!(old.use_wyrm_pedestal(Point { x: 2, y: 0 }).is_err());
    assert!(old.start_temple_flood(2).is_err());

    let mut far = build_world(&data, &["1PW.."], Point { x: 4, y: 0 }, Some(Wave::CURRENT));
    assert!(far.flip_temple_switch(Point { x: 0, y: 0 }).is_err());
    assert!(far.use_temple_pedestal(Point { x: 1, y: 0 }).is_err());
    assert!(far.use_wyrm_pedestal(Point { x: 2, y: 0 }).is_err());
}
