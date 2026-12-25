//! The commands of BN's laboratories, bunkers and mines: what each one does to
//! the map, what it takes from the menu and what a save keeps of it.
use crt_core::{
    Calendar, Catalog, CommandDenial, HackReport, MapLibrary, MissingCommand, PageText, Point,
    Survivor, TerminalReport, TimedEventKind, Wave, World,
};
use serde_json::{json, Value};

const fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

struct Fixture {
    data: Catalog,
    maps: MapLibrary,
}

const AT: Point = p(12, 6);
const ME: Point = p(12, 7);

/// A 24x24 room with the terminal at [`AT`]. `marks` are the other squares.
fn fixture(name: &str, commands: &[&str], marks: &[(Point, char)]) -> Fixture {
    secured(name, 0, &[], commands, marks)
}

/// The same with this login security and these failures.
fn secured(
    name: &str,
    security: i32,
    failures: &[&str],
    commands: &[&str],
    marks: &[(Point, char)],
) -> Fixture {
    let failures: Vec<_> = failures.iter().map(|id| json!({"action":id})).collect();
    let mut rows = vec![vec!['.'; 24]; 24];
    rows[usize::from(AT.y)][usize::from(AT.x)] = '6';
    for &(at, symbol) in marks {
        rows[usize::from(at.y)][usize::from(at.x)] = symbol;
    }
    let rows: Vec<String> = rows.into_iter().map(String::from_iter).collect();
    let terrain = |id: &str, cost: u16| {
        json!({"type":"terrain","id":id,"name":id,"symbol":"x","move_cost":cost,
            "flags": if id == "t_console" { json!(["TRANSPARENT","CONSOLE"]) } else { json!(["TRANSPARENT"]) }})
    };
    let furniture = |id: &str| json!({"type":"furniture","id":id,"name":id,"symbol":"F","move_cost_mod":0,"required_str":-1});
    let thing =
        |id: &str| json!({"type":"GENERIC","id":id,"name":id,"volume":"10 ml","weight":"10 g"});
    let options: Vec<_> = commands
        .iter()
        .map(|action| json!({"name":action,"action":action}))
        .collect();
    let mut content = vec![
        furniture("f_centrifuge"),
        furniture("f_rubble_rock"),
        thing("rock"),
        thing("black_box"),
        thing("black_box_transcript"),
        thing("cobalt_60"),
        thing("apple"),
        thing("irradiated_apple"),
        thing("mininuke"),
        furniture("f_counter"),
        json!({"type":"COMESTIBLE","id":"sewage","name":"sewage","comestible_type":"DRINK",
            "volume":"250 ml","weight":"250 g","phase":"liquid","charges":1}),
        json!({"type":"trap","id":"tr_portal","name":"portal","color":"magenta","symbol":"^",
            "visibility":2,"avoidance":30,"difficulty":99,"action":"portal"}),
        json!({"type":"trap","id":"tr_goo","name":"goo","color":"dark_gray","symbol":"^",
            "visibility":2,"avoidance":15,"difficulty":99,"action":"goo"}),
        json!({"type":"MONSTER","id":"mon_blank","name":"blank","speed":100,"hp":10}),
        json!({"type":"monstergroup","name":"GROUP_NETHER","default":"mon_blank",
            "monsters":[{"monster":"mon_blank","freq":1000}]}),
        json!({"type":"MONSTER","id":"mon_amigara_horror","name":"horror","speed":0,"hp":10,
            "flags":["IMMOBILE"]}),
        json!({"type":"snippet","category":"sr1_mess","text":["first report"]}),
        json!({"type":"snippet","category":"scrf_2_1_mess","text":["part one"]}),
        json!({"type":"snippet","category":"scrf_2_2_mess","text":["part two"]}),
        json!({"type":"mapgen","method":"json","om_terrain":"c","object":{
            "fill_ter":"t_floor","rows":rows,
            "computers":{"6":{"name":"Lab","security":security,"options":options,
                "failures":failures}},
            "terrain":{"G":"t_reinforced_glass","H":"t_reinforced_glass_shutter",
                "O":"t_reinforced_glass_shutter_open","P":"t_rad_platform","R":"t_floor_red",
                "N":"t_floor_green","B":"t_floor_blue","f":"t_fault","r":"t_rock_floor",
                "S":"t_sewage_pump","T":"t_radio_tower"},
            "furniture":{"C":"f_centrifuge","k":"f_counter"}}}),
    ];
    for (id, cost) in [
        ("t_floor", 2),
        ("t_console", 0),
        ("t_console_broken", 0),
        ("t_reinforced_glass", 0),
        ("t_thconc_floor", 2),
        ("t_reinforced_glass_shutter", 0),
        ("t_reinforced_glass_shutter_open", 2),
        ("t_rad_platform", 2),
        ("t_floor_red", 2),
        ("t_floor_green", 2),
        ("t_floor_blue", 2),
        ("t_concrete", 2),
        ("t_dirt", 2),
        ("t_fault", 0),
        ("t_rock_floor", 2),
        ("t_sewage_pump", 0),
        ("t_radio_tower", 0),
        ("t_elevator_control_off", 0),
        ("t_elevator_control", 0),
    ] {
        content.push(terrain(id, cost));
    }
    let root = std::env::temp_dir().join(format!("crt-actions-{}-{name}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("source.json"), Value::from(content).to_string()).unwrap();
    let (data, maps) = Catalog::load_with_start_maps(&root).unwrap();
    std::fs::remove_dir_all(root).unwrap();
    Fixture { data, maps }
}

impl Fixture {
    fn in_wave(&self, wave: Wave) -> World<'_> {
        let map = self.maps.build_start(&self.data, "c", 42).unwrap();
        let mut world = World::from_frontier(map, 42, ME).unwrap();
        world.enable_wave(wave).unwrap();
        world.seed_combat(42);
        world.enable_settlement(Calendar::default()).unwrap();
        world
    }

    /// Fields and traps too, which a cascade or meltdown leaves.
    fn open_world(&self) -> World<'_> {
        let mut world = self.world();
        world.set_survivor(Survivor::new(&self.data)).unwrap();
        world.enable_injuries().unwrap();
        world.enable_combat().unwrap();
        world.enable_ranged().unwrap();
        world.enable_environment(Calendar::default(), 42).unwrap();
        world.enable_traps(42).unwrap();
        world
    }

    fn world(&self) -> World<'_> {
        let mut world = self.in_wave(Wave::CURRENT);
        world.enable_lifecycle(42).unwrap();
        world
    }

    /// Save and resume; the save must come back unchanged.
    fn reload<'a>(&'a self, world: &World<'a>) -> World<'a> {
        let saved = save(world);
        let mut next = self.world();
        next.restore_snapshot(&serde_json::from_value(saved.clone()).unwrap(), |_| {
            unreachable!("one zone")
        })
        .unwrap();
        assert_eq!(save(&next), saved);
        next
    }
}

fn save(world: &World<'_>) -> Value {
    serde_json::to_value(world.snapshot().unwrap()).unwrap()
}

fn actions(world: &World<'_>) -> Vec<String> {
    let screen = world.terminal(AT).expect("a terminal");
    screen
        .commands
        .iter()
        .map(|c| c.action.to_owned())
        .collect()
}

fn terrain<'a>(world: &World<'a>, at: Point) -> &'a str {
    &world.map().at(at).unwrap().terrain.id
}

/// Run the command of this name and return the English lines of the screen.
fn run(world: &mut World<'_>, action: &str) -> Vec<String> {
    let screen = world.terminal(AT).expect("a terminal");
    let command = screen.commands.iter().find(|c| c.action == action);
    let option = command.expect("listed").option;
    assert_eq!(world.run_terminal(AT, option).unwrap(), TerminalReport::Ran);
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

fn item(world: &mut World<'_>, at: Point, id: &str) {
    world.place_item_by_id(at, id, 1).unwrap();
}

fn holds(world: &World<'_>, at: Point, id: &str) -> bool {
    world
        .items_at(at)
        .iter()
        .any(|&(kind, _)| world.item_id(kind) == id)
}

/// What: containment release, shutters and conveyor change the map. Why: these
/// are the point of the commands. How: a pane at 3 and one at 4 squares, two
/// shutters of both states and one item on each bay, then a reload.
#[test]
fn release_shutters_and_conveyor_work_on_the_map() {
    let platform = p(5, 5);
    let data = fixture(
        "work",
        &["release_bionics", "shutters", "conveyor"],
        &[
            (p(12, 10), 'G'),
            (p(12, 11), 'G'),
            (p(10, 7), 'H'),
            (p(14, 7), 'O'),
            (platform, 'P'),
            (p(6, 5), 'R'),
            (p(7, 5), 'N'),
        ],
    );
    let mut world = data.world();
    item(&mut world, platform, "rock");
    item(&mut world, p(6, 5), "black_box");
    run(&mut world, "release_bionics");
    assert_eq!(terrain(&world, p(12, 10)), "t_thconc_floor");
    assert_eq!(terrain(&world, p(12, 11)), "t_reinforced_glass");
    run(&mut world, "shutters");
    assert_eq!(terrain(&world, p(10, 7)), "t_reinforced_glass_shutter_open");
    assert_eq!(terrain(&world, p(14, 7)), "t_reinforced_glass_shutter");
    run(&mut world, "conveyor");
    let world = data.reload(&world);
    assert!(holds(&world, p(7, 5), "rock"));
    assert!(holds(&world, platform, "black_box"));
    assert!(world.items_at(p(6, 5)).is_empty());
}

/// What: the scanner prints the transcript of a black box, and the centrifuge
/// refuses a thing that is no blood. Why: the two analysis commands of BN.
#[test]
fn the_analysis_commands_read_their_machines() {
    let data = fixture(
        "analysis",
        &["data_anal", "blood_anal"],
        &[(p(11, 7), 'B'), (p(13, 7), 'C')],
    );
    let mut world = data.world();
    item(&mut world, p(11, 7), "black_box");
    item(&mut world, p(13, 7), "rock");
    run(&mut world, "data_anal");
    assert!(holds(&world, ME, "black_box_transcript"));
    let lines = run(&mut world, "blood_anal");
    assert_eq!(
        lines,
        ["ERROR: Please only use container with blood sample."]
    );
}

/// What: extraction leaves cobalt and concrete and takes both irradiator
/// commands from the menu, also after a load. Why: BN removes the two options.
#[test]
fn extraction_removes_the_irradiator_commands() {
    let platform = p(9, 7);
    let data = fixture(
        "extract",
        &["irradiator", "extract_rad_source", "shutters"],
        &[(platform, 'P')],
    );
    let mut world = data.world();
    run(&mut world, "extract_rad_source");
    let world = data.reload(&world);
    assert_eq!(terrain(&world, platform), "t_concrete");
    assert!(holds(&world, platform, "cobalt_60"));
    assert_eq!(actions(&world), ["shutters"]);
}

/// What: the sarcophagus seal empties the whole menu. Why: BN clears the
/// options and breaks the console. How: the saved menu after a load.
#[test]
fn sealing_clears_the_menu_and_breaks_the_console() {
    let data = fixture("seal", &["srcf_seal", "shutters"], &[]);
    let mut world = data.world();
    let lines = run_and_lose(&mut world, "srcf_seal");
    assert_eq!(lines, TerminalReport::Ran);
    assert_eq!(terrain(&world, AT), "t_console_broken");
    let world = data.reload(&world);
    assert!(world.terminal(AT).is_none());
}

fn run_and_lose(world: &mut World<'_>, action: &str) -> TerminalReport {
    let screen = world.terminal(AT).expect("a terminal");
    let command = screen.commands.iter().find(|c| c.action == action);
    let option = command.expect("listed").option;
    world.run_terminal(AT, option).unwrap()
}

/// What: the report commands show the texts of their categories. Why: BN reads
/// snippets, two for the second sarcophagus report.
#[test]
fn the_reports_show_their_texts() {
    let data = fixture("reports", &["sr1_mess", "srcf_2_mess"], &[]);
    let mut world = data.world();
    assert_eq!(run(&mut world, "sr1_mess"), ["first report"]);
    assert_eq!(run(&mut world, "srcf_2_mess"), ["part one", "part two"]);
}

/// What: the start command calls the horrors to the fault after ten seconds and
/// leaves the menu. Why: BN's TIMED_EVENT_AMIGARA. How: save in between.
#[test]
fn amigara_calls_horrors_to_the_fault_later() {
    let mut marks: Vec<_> = (4..20).map(|x| (p(x, 14), 'f')).collect();
    marks.extend((4..22).map(|x| (p(x, 13), 'r')));
    let data = fixture("amigara", &["amigara_start", "shutters"], &marks);
    let mut world = data.world();
    run(&mut world, "amigara_start");
    assert_eq!(actions(&world), ["shutters"]);
    assert_eq!(world.timed_events()[0].kind, TimedEventKind::Amigara);
    let mut world = data.reload(&world);
    assert!(world.monsters().is_empty());
    world.advance_time(1100).unwrap();
    assert!(world.timed_events().is_empty());
    assert!(
        (3..=5).contains(&world.monsters().len()),
        "{}",
        world.monsters().len()
    );
    data.reload(&world);
}

/// What: the three map commands cost 60 moves, note one chart each and leave
/// the menu; `maps` also raises the alert. Why: BN's reveal commands.
#[test]
fn the_map_commands_reveal_once() {
    let data = fixture("maps", &["map_sewer", "map_subway", "maps"], &[]);
    let mut world = data.world();
    for (action, radius) in [("map_sewer", 60), ("map_subway", 60), ("maps", 40)] {
        let before = world.elapsed_moves();
        run(&mut world, action);
        assert_eq!(world.elapsed_moves(), before + 60, "{action}");
        assert!(
            world.charts().any(|chart| chart.radius == radius),
            "{action}"
        );
        assert!(!actions(&world).contains(&action.to_owned()));
        world = data.reload(&world);
    }
    assert_eq!(world.terminal(AT).unwrap().alerts, 1);
    let surface = world.charts().find(|chart| chart.radius == 40).unwrap();
    for id in ["road_nesw", "forest", "house_north", "field"] {
        assert!(surface.shows(surface.center, id), "{id}");
    }
}

/// What: a campaign of an earlier release has no terminal, so it saves as it
/// did. Why: released saves must replay unchanged.
#[test]
fn an_earlier_campaign_runs_no_new_command() {
    let data = fixture("older", &["maps", "amigara_start"], &[]);
    let mut world = data.in_wave(Wave::of_release("0.209.0").unwrap());
    let before = save(&world);
    assert!(world.run_terminal(AT, 0).is_err());
    assert!(world.schedule_event(TimedEventKind::Amigara, 10).is_err());
    assert_eq!(save(&world), before);
}

/// What: commands that CRT does not have stay listed with a reason. Why: a
/// command without a rule must never do something else.
#[test]
fn the_other_commands_stay_unavailable() {
    use MissingCommand::{Laboratory, RefugeeCenter};
    let rest = [
        ("deactivate_shock_vent", Laboratory),
        ("elevator_on", Laboratory),
        ("emerg_ref_center", RefugeeCenter),
        ("geiger", Laboratory),
        ("list_bionics", Laboratory),
        ("portal", Laboratory),
        ("terminate", Laboratory),
    ];
    let names: Vec<_> = rest.iter().map(|&(name, _)| name).collect();
    let data = fixture("rest", &names, &[]);
    let world = data.world();
    let screen = world.terminal(AT).unwrap();
    let found: Vec<_> = screen.commands.iter().map(|c| c.denial).collect();
    let expected: Vec<_> = rest
        .iter()
        .map(|&(_, why)| Some(CommandDenial::Missing(why)))
        .collect();
    assert_eq!(found, expected);
}

/// What: a failed hack on a mine console calls the horrors in half a minute and
/// takes the start command away. Why: BN's failure_amigara. How: a login that
/// cannot be passed, then a load.
#[test]
fn a_failed_hack_can_wake_the_fault() {
    let data = secured(
        "failure",
        20,
        &["amigara"],
        &["amigara_start", "shutters"],
        &[],
    );
    let prepare = || {
        let mut world = data.world();
        world.set_survivor(Survivor::new(&data.data)).unwrap();
        world.enable_injuries().unwrap();
        world.enable_combat().unwrap();
        world
    };
    let mut world = prepare();
    assert_eq!(world.hack_terminal(AT).unwrap(), HackReport::Amigara);
    assert_eq!(world.timed_events()[0].kind, TimedEventKind::Amigara);
    let saved = save(&world);
    let mut next = prepare();
    next.restore_snapshot(&serde_json::from_value(saved.clone()).unwrap(), |_| {
        unreachable!("one zone")
    })
    .unwrap();
    assert_eq!(save(&next), saved);
    next.advance_time(50 * 100).unwrap();
    assert!(next.terminal(AT).unwrap().commands.len() == 1);
}

/// What: the sample command puts sewage on each counter beside the pump. Why:
/// BN `action_sample`. How: two counters, one far from the pump.
#[test]
fn sewage_samples_land_on_the_counters_by_the_pump() {
    let (near, far) = (p(6, 5), p(9, 9));
    let data = fixture(
        "sample",
        &["sample"],
        &[(p(5, 5), 'S'), (near, 'k'), (far, 'k')],
    );
    let mut world = data.world();
    run(&mut world, "sample");
    let world = data.reload(&world);
    assert!(holds(&world, near, "sewage"));
    assert!(!holds(&world, far, "sewage"));
}

/// What: the irradiator turns food on its platform into irradiated food. Why:
/// BN `action_irradiator`. How: one apple, then the save.
#[test]
fn the_irradiator_changes_what_lies_on_the_platform() {
    let platform = p(9, 7);
    let data = fixture("irradiate", &["irradiator", "shutters"], &[(platform, 'P')]);
    let mut world = data.world();
    let lines = run(&mut world, "irradiator");
    assert!(
        lines.contains(&"ERROR: Processing platform empty.".into()),
        "{lines:?}"
    );
    item(&mut world, platform, "apple");
    let lines = run(&mut world, "irradiator");
    assert!(
        lines.contains(&"PROCESSING\u{2026}  CYCLE COMPLETE.".into()),
        "{lines:?}"
    );
    let world = data.reload(&world);
    assert!(holds(&world, platform, "irradiated_apple"));
    assert_eq!(actions(&world), ["irradiator", "shutters"]);
}

/// What: a warhead on the platform breaks the whole menu. Why: BN's accident
/// clears the options. How: the saved menu after a load.
#[test]
fn a_warhead_on_the_platform_ends_the_console() {
    let platform = p(9, 7);
    let data = fixture("meltdown", &["irradiator", "shutters"], &[(platform, 'P')]);
    let mut world = data.open_world();
    item(&mut world, platform, "mininuke");
    run_and_lose(&mut world, "irradiator");
    let saved = save(&world);
    let mut next = data.open_world();
    next.restore_snapshot(&serde_json::from_value(saved.clone()).unwrap(), |_| {
        unreachable!("one zone")
    })
    .unwrap();
    assert_eq!(save(&next), saved);
    assert!(next.terminal(AT).is_none());
}

/// What: disarming the missile empties the menu and breaks the consoles. Why:
/// BN `action_miss_disarm`. How: the saved menu after a load.
#[test]
fn disarming_the_missile_ends_the_console() {
    let data = fixture("disarm", &["miss_disarm", "shutters"], &[]);
    let mut world = data.world();
    run_and_lose(&mut world, "miss_disarm");
    assert_eq!(terrain(&world, AT), "t_console_broken");
    let world = data.reload(&world);
    assert!(world.terminal(AT).is_none());
}

/// What: the cascade tears the ground around a radio tower. Why: BN
/// `resonance_cascade` leaves fields, portals, goo and creatures. How: count
/// them after a load of the changed world.
#[test]
fn the_cascade_leaves_anomalies_that_a_save_keeps() {
    let data = fixture("cascade", &["cascade"], &[(p(12, 12), 'T')]);
    let mut world = data.open_world();
    run(&mut world, "cascade");
    let marks = |world: &World<'_>| {
        let mut found = (0, world.monsters().len());
        for y in 4..20 {
            for x in 4..20 {
                found.0 += world.fields_at(p(x, y)).count();
            }
        }
        found
    };
    let (fields, monsters) = marks(&world);
    assert!(fields > 0 && monsters > 0, "{fields} {monsters}");
    let saved = save(&world);
    let text = saved.to_string();
    assert!(
        text.contains("tr_portal") && text.contains("tr_goo"),
        "{text}"
    );
    let mut next = data.open_world();
    next.restore_snapshot(&serde_json::from_value(saved.clone()).unwrap(), |_| {
        unreachable!("one zone")
    })
    .unwrap();
    assert_eq!(save(&next), saved);
    assert_eq!(marks(&next), (fields, monsters));
}
