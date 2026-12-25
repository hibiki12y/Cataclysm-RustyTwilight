//! The control of the surface and of the second floor below it.
use serde_json::{json, Value};

use crate::{Calendar, Catalog, MapLibrary, PageText, Point, Wave, World};

const fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

const AT: Point = p(12, 6);
const ME: Point = p(12, 7);
const CONTROL: Point = p(3, 3);
const BELOW: &str = "level/0/0/-2";

fn library(name: &str) -> (Catalog, MapLibrary) {
    let mut below = vec![vec!['.'; 24]; 24];
    below[usize::from(CONTROL.y)][usize::from(CONTROL.x)] = 'E';
    let mut surface = below.clone();
    surface[usize::from(AT.y)][usize::from(AT.x)] = '6';
    let text =
        |rows: Vec<Vec<char>>| -> Vec<String> { rows.into_iter().map(String::from_iter).collect() };
    let terrain = |id: &str, cost: u16| {
        json!({"type":"terrain","id":id,"name":id,"symbol":"x","move_cost":cost,
            "flags": if id == "t_console" { json!(["TRANSPARENT","CONSOLE"]) } else { json!(["TRANSPARENT"]) }})
    };
    let map = |om: &str, rows: Vec<String>, computers: Value| {
        json!({"type":"mapgen","method":"json","om_terrain":om,"object":{
            "fill_ter":"t_floor","rows":rows,"computers":computers,
            "terrain":{"E":"t_elevator_control_off"}}})
    };
    let options = json!([{"name":"COMMAND: REACTIVATE ELEVATOR","action":"srcf_elevator"}]);
    let mut content = vec![
        map(
            "top",
            text(surface),
            json!({"6":{"name":"Sarcophagus","options":options}}),
        ),
        map("bottom", text(below), json!({})),
        json!({"type":"GENERIC","id":"sarcophagus_access_code","name":"code","volume":"10 ml",
            "weight":"10 g"}),
    ];
    for (id, cost) in [
        ("t_floor", 2),
        ("t_console", 0),
        ("t_console_broken", 0),
        ("t_elevator_control_off", 0),
        ("t_elevator_control", 0),
    ] {
        content.push(terrain(id, cost));
    }
    let root = std::env::temp_dir().join(format!("crt-elevator-{}-{name}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("source.json"), Value::from(content).to_string()).unwrap();
    let loaded = Catalog::load_with_start_maps(&root).unwrap();
    std::fs::remove_dir_all(root).unwrap();
    loaded
}

fn fresh<'a>(data: &'a Catalog, maps: &MapLibrary) -> World<'a> {
    let map = maps.build_start(data, "top", 42).unwrap();
    let mut world = World::from_frontier(map, 42, ME).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world.seed_combat(42);
    world.set_survivor(crate::Survivor::new(data)).unwrap();
    world.enable_settlement(Calendar::default()).unwrap();
    world.enable_lifecycle(42).unwrap();
    world
}

fn lower<'a>(data: &'a Catalog, maps: &MapLibrary) -> World<'a> {
    let mut generated = maps.build_start(data, "bottom", 42).unwrap();
    generated.map.set_elevation(-2);
    World::from_frontier(generated, 42, ME).unwrap()
}

fn run(world: &mut World<'_>) -> Vec<String> {
    let screen = world.terminal(AT).expect("a terminal");
    world.run_terminal(AT, screen.commands[0].option).unwrap();
    match &world
        .terminal(AT)
        .and_then(|s| s.page)
        .expect("a page")
        .text
    {
        PageText::Lines(lines) => lines.iter().map(|(_, en)| en.clone()).collect(),
        other => panic!("{other:?}"),
    }
}

fn control<'a>(world: &World<'a>, zone: &str) -> &'a str {
    let map = world.zone_map(zone).expect("visited");
    &map.at(CONTROL).unwrap().terrain.id
}

/// What: the command needs both floors and one access code, then powers both
/// controls, also the one on the floor the survivor has left. Why: BN
/// `action_srcf_elevator`. How: run it before the floor below is seen, without
/// the code and with it, then save and load.
#[test]
fn one_access_code_powers_the_controls_of_both_floors() {
    let (data, maps) = library("both");
    let code = data.item_kind("sarcophagus_access_code").unwrap();
    fn visit<'a>(world: &mut World<'a>, data: &'a Catalog, maps: &MapLibrary) -> String {
        let home = world.active_zone().to_owned();
        world
            .enter_zone_at(BELOW, Some(lower(data, maps)), ME)
            .unwrap();
        world.enter_zone_at(&home, None, ME).unwrap();
        home
    }
    let mut empty = fresh(&data, &maps);
    assert_eq!(run(&mut empty), ["Elevator control network unreachable!"]);
    visit(&mut empty, &data, &maps);
    assert_eq!(run(&mut empty), ["Access code required!"]);
    assert_eq!(control(&empty, BELOW), "t_elevator_control_off");

    let mut world = fresh(&data, &maps);
    world.give_starting_item(code).unwrap();
    let home = visit(&mut world, &data, &maps);
    let lines = run(&mut world);
    assert!(
        lines.contains(&"Operational:   Overridden".into()),
        "{lines:?}"
    );
    assert_eq!(world.count(code), 0);
    for zone in [home.as_str(), BELOW] {
        assert_eq!(control(&world, zone), "t_elevator_control", "{zone}");
    }

    let saved = serde_json::to_value(world.snapshot().unwrap()).unwrap();
    let mut next = fresh(&data, &maps);
    next.restore_snapshot(&serde_json::from_value(saved.clone()).unwrap(), |_| {
        Ok(lower(&data, &maps))
    })
    .unwrap();
    assert_eq!(
        serde_json::to_value(next.snapshot().unwrap()).unwrap(),
        saved
    );
    assert_eq!(control(&next, BELOW), "t_elevator_control");
}
