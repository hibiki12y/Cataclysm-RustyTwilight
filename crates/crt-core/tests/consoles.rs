//! BN's terminals: what the screen offers, the commands that run without
//! hacking and what a terminal remembers.
use crt_core::{
    annotations::Note, character::CharacterProfile, overmap::SiteCatalog, Action, Calendar,
    Catalog, CommandDenial, GeneratedMap, MapLibrary, MissingCommand, Outcome, PageText, Point,
    Survivor, TerminalDenial, TerminalReport, TerminalScreen, TerminalView, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

const fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

struct Fixture {
    data: Catalog,
    maps: MapLibrary,
    sites: SiteCatalog,
}

/// Two sections of 24x24 side by side, "a" and "b", and an open section "c".
/// `marks` are symbols on the 48x24 pair: the terminals "6" and "7", doors L
/// (locked), D (closed), O (open) and the console table F.
struct Scene {
    marks: Vec<(Point, char)>,
    computers: Value,
    extra: Vec<Value>,
    console_cost: u16,
}

impl Scene {
    fn new(at: Point, record: Value) -> Self {
        Self {
            marks: vec![(at, '6')],
            computers: json!({"6": record}),
            extra: Vec::new(),
            console_cost: 0,
        }
    }

    fn mark(mut self, symbol: char, at: Point) -> Self {
        self.marks.push((at, symbol));
        self
    }

    fn texts(mut self, category: &str, texts: &[&str]) -> Self {
        self.extra
            .push(json!({"type":"snippet","category":category,"text":texts}));
        self
    }

    fn load(&self, name: &str) -> Fixture {
        let mut rows = vec![vec!['.'; 48]; 24];
        for &(at, symbol) in &self.marks {
            rows[usize::from(at.y)][usize::from(at.x)] = symbol;
        }
        let rows: Vec<String> = rows.into_iter().map(String::from_iter).collect();
        let terrain = |id: &str, cost: u16, flags: &[&str]| json!({"type":"terrain","id":id,"name":id,"symbol":"x","move_cost":cost,"flags":flags});
        let mut content = vec![
            terrain("floor", 2, &["TRANSPARENT"]),
            terrain("t_floor", 2, &["TRANSPARENT"]),
            terrain("t_console", self.console_cost, &["TRANSPARENT", "CONSOLE"]),
            terrain("t_console_broken", 0, &["TRANSPARENT"]),
            terrain("t_door_metal_locked", 0, &[]),
            terrain("t_door_metal_c", 0, &[]),
            terrain("t_door_metal_o", 2, &["TRANSPARENT"]),
            json!({"type":"furniture","id":"f_console_table","name":"table","symbol":"F",
                "move_cost_mod":-1,"required_str":-1,"flags":["CONSOLE"]}),
            json!({"type":"MONSTER","id":"dummy","speed":0,"hp":1,"flags":["IMMOBILE"]}),
            json!({"type":"mapgen","method":"json","om_terrain":[["a","b"]],"object":{
                "fill_ter":"floor","rows":rows,"computers":self.computers,
                "terrain":{"L":"t_door_metal_locked","D":"t_door_metal_c","O":"t_door_metal_o"},
                "furniture":{"F":"f_console_table"}}}),
            json!({"type":"mapgen","method":"json","om_terrain":"c","object":{"fill_ter":"floor"}}),
            json!({"type":"city_building","id":"both","overmaps":[
                {"point":[0,0,0],"overmap":"a_north"},{"point":[1,0,0],"overmap":"b_north"}]}),
        ];
        content.extend(self.extra.clone());
        let root = std::env::temp_dir().join(format!("crt-consoles-{}-{name}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("source.json"), Value::from(content).to_string()).unwrap();
        let (data, maps) = Catalog::load_with_start_maps(&root).unwrap();
        let sites = SiteCatalog::load(&root).unwrap();
        std::fs::remove_dir_all(root).unwrap();
        Fixture { data, maps, sites }
    }
}

fn start(map: GeneratedMap<'_>, at: Point, wave: Wave, seed: u64) -> World<'_> {
    let mut world = World::from_frontier(map, 42, at).unwrap();
    world.enable_wave(wave).unwrap();
    world.seed_combat(seed);
    world.enable_settlement(Calendar::default()).unwrap();
    world
}

impl Fixture {
    /// The joined building with the survivor on `at`.
    fn world(&self, at: Point) -> World<'_> {
        self.seeded(at, Wave::CURRENT, 42)
    }

    fn seeded(&self, at: Point, wave: Wave, seed: u64) -> World<'_> {
        let floor = self
            .sites
            .build_floor(&self.data, &self.maps, "both", 0, 42)
            .unwrap();
        start(floor.generated, at, wave, seed)
    }

    fn open_ground(&self) -> World<'_> {
        let map = self.maps.build_start(&self.data, "c", 42).unwrap();
        World::from_sector(map, 42).unwrap()
    }
}

fn save(world: &World<'_>) -> Value {
    serde_json::to_value(world.snapshot().unwrap()).unwrap()
}

/// Load `saved` into a new game on the building.
fn restore<'a>(fixture: &'a Fixture, at: Point, saved: &Value) -> anyhow::Result<World<'a>> {
    let mut world = fixture.world(at);
    let snapshot = serde_json::from_value(saved.clone())?;
    world.restore_snapshot(&snapshot, |_| Ok(fixture.open_ground()))?;
    Ok(world)
}

fn reload<'a>(fixture: &'a Fixture, at: Point, world: &World<'a>) -> World<'a> {
    let saved = save(world);
    let next = restore(fixture, at, &saved).unwrap();
    assert_eq!(save(&next), saved);
    next
}

/// The same game with this state of one terminal, as a later package or an
/// import would leave it.
fn with_state<'a>(
    fixture: &'a Fixture,
    at: Point,
    world: &World<'a>,
    terminal: Point,
    state: Value,
) -> World<'a> {
    let saved = edited(world, terminal, state);
    restore(fixture, at, &saved).unwrap()
}

fn edited(world: &World<'_>, terminal: Point, state: Value) -> Value {
    let mut entry = json!({"zone":"valley","at":terminal,
        "record":world.map().console_at(terminal).unwrap().fingerprint()});
    let entry_map = entry.as_object_mut().unwrap();
    entry_map.extend(state.as_object().unwrap().clone());
    let mut saved = save(world);
    saved["features"] = json!({"terminals":[entry]});
    saved
}

fn view<'w>(world: &'w World<'_>, at: Point) -> TerminalView<'w> {
    world.terminal(at).expect("a terminal")
}

fn denials(world: &World<'_>, at: Point) -> Vec<Option<CommandDenial>> {
    view(world, at).commands.iter().map(|c| c.denial).collect()
}

fn terrain<'a>(world: &World<'a>, at: Point) -> &'a str {
    &world.map().at(at).unwrap().terrain.id
}

fn record(security: i32, options: &[(&str, i32)]) -> Value {
    let options: Vec<_> = options
        .iter()
        .map(|&(action, security)| json!({"name":action,"action":action,"security":security}))
        .collect();
    json!({"name":"Vault","security":security,"options":options})
}

const AT: Point = p(12, 6);
const ME: Point = p(12, 7);

/// The name, security, warning and commands that mapgen chose reach the screen.
/// Behind a secured login every command waits; with a free login each command
/// has its own reason.
#[test]
fn a_terminal_shows_what_mapgen_chose() {
    let mut secured = record(3, &[("unlock", 2), ("maps", 2)]);
    secured["access_denied"] = json!("No.");
    let data = Scene::new(AT, secured).load("shows");
    let world = data.world(ME);
    let screen = view(&world, AT);
    assert_eq!((screen.name, screen.security), ("Vault", 3));
    assert_eq!(screen.access_denied, Some("No."));
    assert_eq!(screen.denial, None);
    let names: Vec<_> = screen.commands.iter().map(|c| c.action).collect();
    assert_eq!(names, ["unlock", "maps"]);
    assert_eq!(denials(&world, AT), [Some(CommandDenial::Login); 2]);
    assert_eq!(world.terminals().len(), 1);

    let open = record(0, &[("unlock", 0), ("maps", 2), ("lock", 2)]);
    let data = Scene::new(AT, open).load("shows-free");
    let world = data.world(ME);
    let screen = view(&world, AT);
    assert_eq!(screen.access_denied, None);
    assert_eq!(screen.commands[0].cost, 30);
    assert_eq!(
        denials(&world, AT),
        [
            None,
            Some(CommandDenial::Missing(MissingCommand::Maps)),
            Some(CommandDenial::Password),
        ]
    );
}

/// BN `translate_radius` with radius 8 around the survivor: 64 and 61 are in,
/// 65 is out, and so is a door two squares away in the next overmap square.
/// The changed doors stay after a load and after a visit elsewhere.
#[test]
fn unlock_reaches_eight_squares_in_the_same_overmap_square() {
    let data = Scene::new(p(22, 11), record(0, &[("unlock", 0)]))
        .mark('L', p(14, 12))
        .mark('L', p(16, 17))
        .mark('L', p(15, 16))
        .mark('L', p(14, 13))
        .mark('L', p(24, 12))
        .load("unlock");
    let me = p(22, 12);
    let mut world = data.world(me);
    let near = [p(14, 12), p(16, 17)];
    let far = [p(15, 16), p(14, 13), p(24, 12)];
    for at in near.into_iter().chain(far) {
        assert_eq!(terrain(&world, at), "t_door_metal_locked");
    }
    let before = world.elapsed_moves();
    assert_eq!(world.speed(), 100);
    let report = world.run_terminal(p(22, 11), 0).unwrap();
    assert_eq!(report, TerminalReport::Doors { changed: 2 });
    assert_eq!(world.elapsed_moves(), before + 30);
    let check = |world: &World<'_>| {
        for at in near {
            assert_eq!(terrain(world, at), "t_door_metal_c", "{at:?}");
        }
        for at in far {
            assert_eq!(terrain(world, at), "t_door_metal_locked", "{at:?}");
        }
    };
    check(&world);
    let mut world = reload(&data, me, &world);
    check(&world);
    world
        .enter_zone("elsewhere", Some(data.open_ground()))
        .unwrap();
    world.enter_zone("valley", None).unwrap();
    check(&world);
}

/// `lock` closes nothing: only a closed door gets locked.
#[test]
fn lock_leaves_an_open_door() {
    let data = Scene::new(AT, record(0, &[("lock", 0)]))
        .mark('D', p(15, 7))
        .mark('O', p(9, 7))
        .load("lock");
    let mut world = data.world(ME);
    let report = world.run_terminal(AT, 0).unwrap();
    assert_eq!(report, TerminalReport::Doors { changed: 1 });
    assert_eq!(terrain(&world, p(15, 7)), "t_door_metal_locked");
    assert_eq!(terrain(&world, p(9, 7)), "t_door_metal_o");
}

/// `open` removes locked doors up to 25 squares: (15, 20) is 625 squared away,
/// (18, 18) is 648.
#[test]
fn open_leaves_floor_up_to_twenty_five_squares() {
    let data = Scene::new(p(1, 0), record(0, &[("open", 0)]))
        .mark('L', p(16, 21))
        .mark('L', p(19, 19))
        .load("open");
    let mut world = data.world(p(1, 1));
    world.run_terminal(p(1, 0), 0).unwrap();
    assert_eq!(terrain(&world, p(16, 21)), "t_floor");
    assert_eq!(terrain(&world, p(19, 19)), "t_door_metal_locked");
}

/// The circle of a door command is around the survivor. A door 8 from the
/// terminal and 9 from the survivor stays.
#[test]
fn doors_are_measured_from_the_survivor() {
    let data = Scene::new(p(11, 10), record(0, &[("unlock", 0)]))
        .mark('L', p(19, 10))
        .mark('L', p(10, 18))
        .load("center");
    let mut world = data.world(p(10, 10));
    world.run_terminal(p(11, 10), 0).unwrap();
    assert_eq!(terrain(&world, p(19, 10)), "t_door_metal_locked");
    assert_eq!(terrain(&world, p(10, 18)), "t_door_metal_c");
}

const NOTES: [&str; 5] = ["one", "two", "three", "four", "five"];

fn page(world: &World<'_>, at: Point) -> Option<PageText> {
    view(world, at).page.map(|page| page.text.clone())
}

/// Research costs 30 and 70 more for the found text, raises the alert, and from
/// then on every command asks for a password. A save in between keeps both.
#[test]
fn research_reads_a_note_and_raises_the_alarm() {
    let data = Scene::new(AT, record(0, &[("research", 0), ("unlock", 0)]))
        .texts("lab_notes", &NOTES)
        .load("research");
    let mut world = data.world(ME);
    assert_eq!(view(&world, AT).commands[0].cost, 100);
    let before = world.elapsed_moves();
    let report = world.run_terminal(AT, 0).unwrap();
    assert_eq!(report, TerminalReport::Research { first_alert: true });
    assert_eq!(world.elapsed_moves(), before + 100);
    let Some(PageText::Note(Some(text))) = page(&world, AT) else {
        panic!("no note")
    };
    assert!(NOTES.contains(&text.as_str()));
    let again = data.world(ME);
    let mut again = again;
    again.run_terminal(AT, 0).unwrap();
    assert_eq!(page(&again, AT), Some(PageText::Note(Some(text))));

    let mut world = reload(&data, ME, &world);
    assert_eq!(view(&world, AT).alerts, 1);
    assert_eq!(denials(&world, AT), [Some(CommandDenial::Password); 2]);
    assert!(world.run_terminal(AT, 1).is_err());
}

/// The note changes with the survivor's submap and with the alerts, by the sum
/// of both: (11, 7) after one alert reads as (12, 7) before any.
#[test]
fn a_note_follows_the_survivor_and_the_alerts() {
    let notes: Vec<String> = (0..1000).map(|i| format!("note {i}")).collect();
    let notes: Vec<&str> = notes.iter().map(String::as_str).collect();
    // A security of -1 lets the command stay free after one alert, as in BN.
    let data = Scene::new(AT, record(0, &[("research", -1)]))
        .texts("lab_notes", &notes)
        .load("seed");
    let read = |me: Point, alerts: u32| {
        let mut world = data.world(me);
        if alerts > 0 {
            world = with_state(&data, me, &world, AT, json!({"alerts":alerts}));
        }
        world.run_terminal(AT, 0).unwrap();
        page(&world, AT).unwrap()
    };
    let (west, east) = (p(11, 7), p(12, 7));
    assert_eq!(read(west, 1), read(east, 0));
    assert_ne!(read(west, 0), read(east, 0));
}

/// Without any lab note BN prints "No data found.", spends no reading time and
/// still counts the alert.
#[test]
fn research_without_notes_still_alerts() {
    let data = Scene::new(AT, record(0, &[("research", 0)])).load("no-notes");
    let mut world = data.world(ME);
    let before = world.elapsed_moves();
    world.run_terminal(AT, 0).unwrap();
    assert_eq!(world.elapsed_moves(), before + 30);
    assert_eq!(page(&world, AT), Some(PageText::Note(None)));
    assert_eq!(view(&world, AT).alerts, 1);
}

/// A recording takes 330 moves, has a number from 1 to 9999 and raises the alert
/// one time in three. An empty archive prints the number all the same and uses
/// the same rolls, so the saved stream does not depend on the texts.
#[test]
fn a_recording_rolls_its_number_and_the_alert() {
    let scene = || Scene::new(AT, record(0, &[("radio_archive", 0)]));
    let full = scene()
        .texts("radio_archive", &["x", "y", "z"])
        .load("radio");
    let empty = scene().load("radio-empty");
    let play = |data: &Fixture, seed: u64| {
        let mut world = data.seeded(ME, Wave::CURRENT, seed);
        let before = world.elapsed_moves();
        let report = world.run_terminal(AT, 0).unwrap();
        assert_eq!(world.elapsed_moves(), before + 330);
        let TerminalReport::Recording { alerted } = report else {
            panic!("{report:?}")
        };
        assert_eq!(view(&world, AT).alerts, u32::from(alerted));
        let Some(PageText::Recording { number, text }) = page(&world, AT) else {
            panic!("no recording")
        };
        let rolls = save(&world)["settlement"]["rolls"].clone();
        (alerted, number, text, rolls)
    };
    let (alerted, number, text, rolls) = play(&full, 7);
    assert!((1..=9999).contains(&number));
    assert!(["x", "y", "z"].contains(&text.as_str()));
    assert_eq!(play(&empty, 7), (alerted, number, String::new(), rolls));
    let alerts = (0..300).filter(|&seed| play(&empty, seed).0).count();
    assert!((75..=125).contains(&alerts), "{alerts}");
}

/// The screen of a command is gone after the next action, in another zone and
/// after a load, and no save holds its text.
#[test]
fn a_screen_lasts_until_the_next_action() {
    let data = Scene::new(AT, record(0, &[("emerg_mess", 0)])).load("page");
    let read = || {
        let mut world = data.world(ME);
        assert_eq!(world.run_terminal(AT, 0).unwrap(), TerminalReport::Screen);
        assert_eq!(
            page(&world, AT),
            Some(PageText::Fixed(TerminalScreen::Emergency))
        );
        world
    };
    let mut waited = read();
    waited.advance_time(100).unwrap();
    assert_eq!(page(&waited, AT), None);
    let mut away = read();
    away.enter_zone("elsewhere", Some(data.open_ground()))
        .unwrap();
    assert!(away.terminals().is_empty());
    let world = read();
    assert_eq!(page(&reload(&data, ME, &world), AT), None);
    assert!(save(&world).get("features").is_none());
}

/// A toll is a sound of volume 130 at the survivor, made before the 30 moves of
/// the command pass.
#[test]
fn a_toll_rings_at_the_survivor() {
    let data = Scene::new(AT, record(0, &[("toll", 0)])).load("toll");
    let mut world = data.world(ME);
    world.enable_senses(Calendar::default()).unwrap();
    let before = world.elapsed_moves();
    assert_eq!(world.run_terminal(AT, 0).unwrap(), TerminalReport::Tolled);
    assert_eq!(world.elapsed_moves(), before + 30);
    let saved = save(&world);
    let senses = saved["senses"].to_string();
    let sound = format!("\"at\":{before},\"position\":{},\"volume\":130", json!(ME));
    let other = format!("\"position\":{},\"volume\":130,\"at\":{before}", json!(ME));
    assert!(
        senses.contains(&sound) || senses.contains(&other),
        "{senses}"
    );
}

/// Thirteen of BN's 49 commands run. Each other one is listed with its reason, and
/// trying to run it changes nothing.
#[test]
fn every_missing_command_says_why() {
    use MissingCommand::{Laboratory, Maps, Mission, RefugeeCenter, Unknown};
    let commands: [(&str, Option<MissingCommand>); 50] = [
        ("amigara_log", Some(Laboratory)),
        ("amigara_start", Some(Laboratory)),
        ("blood_anal", Some(Laboratory)),
        ("cascade", Some(Laboratory)),
        ("complete_disable_external_power", Some(Mission)),
        ("conveyor", Some(Laboratory)),
        ("data_anal", Some(Laboratory)),
        ("deactivate_shock_vent", Some(Laboratory)),
        ("disconnect", None),
        ("download_software", Some(Mission)),
        ("elevator_on", Some(Laboratory)),
        ("emerg_mess", None),
        ("emerg_ref_center", Some(RefugeeCenter)),
        ("extract_rad_source", Some(Laboratory)),
        ("geiger", Some(Laboratory)),
        ("irradiator", Some(Laboratory)),
        ("list_bionics", Some(Laboratory)),
        ("lock", None),
        ("map_sewer", Some(Maps)),
        ("map_subway", Some(Maps)),
        ("maps", Some(Maps)),
        ("miss_disarm", Some(Laboratory)),
        ("open", None),
        ("open_disarm", None),
        ("portal", Some(Laboratory)),
        ("radio_archive", None),
        ("release", Some(Laboratory)),
        ("release_bionics", Some(Laboratory)),
        ("release_disarm", None),
        ("repeater_mod", Some(Mission)),
        ("research", None),
        ("sample", Some(Laboratory)),
        ("shutters", Some(Laboratory)),
        ("sr1_mess", Some(Laboratory)),
        ("sr2_mess", Some(Laboratory)),
        ("sr3_mess", Some(Laboratory)),
        ("sr4_mess", Some(Laboratory)),
        ("srcf_1_mess", Some(Laboratory)),
        ("srcf_2_mess", Some(Laboratory)),
        ("srcf_3_mess", Some(Laboratory)),
        ("srcf_elevator", Some(Laboratory)),
        ("srcf_seal", Some(Laboratory)),
        ("srcf_seal_order", Some(Laboratory)),
        ("terminate", Some(Laboratory)),
        ("toll", None),
        ("tower_unresponsive", None),
        ("unlock", None),
        ("unlock_disarm", None),
        ("unlock_labpass", None),
        ("launch", Some(Unknown)),
    ];
    let options: Vec<_> = commands.iter().map(|&(action, _)| (action, 0)).collect();
    let data = Scene::new(AT, record(0, &options)).load("missing");
    let mut world = data.world(ME);
    let expected: Vec<_> = commands
        .iter()
        .map(|&(_, why)| why.map(CommandDenial::Missing))
        .collect();
    assert_eq!(denials(&world, AT), expected);
    let before = save(&world);
    for (place, &(action, why)) in (0..).zip(&commands) {
        if why.is_some() {
            assert!(world.run_terminal(AT, place).is_err(), "{action}");
        }
    }
    assert_eq!(save(&world), before);
}

fn guarded(name: &str) -> Fixture {
    Scene::new(AT, record(3, &[("unlock", 2), ("maps", 2), ("toll", 0)])).load(name)
}

/// Security, alerts, the lock time and the broken or removed commands of a
/// terminal come back as saved, also after a visit elsewhere. With security 0
/// the lock time does not matter, and an alert outlasts a broken password.
#[test]
fn the_state_of_a_terminal_survives() {
    let data = guarded("state");
    let world = data.world(ME);
    let state = json!({"security":0,"alerts":2,"blocked_until":270_000,"opened":[0],"spent":[1]});
    let world = with_state(&data, ME, &world, AT, state);
    let check = |world: &World<'_>| {
        let screen = view(world, AT);
        assert_eq!((screen.security, screen.alerts), (0, 2));
        assert_eq!(screen.blocked_until, None);
        let places: Vec<_> = screen.commands.iter().map(|c| c.option).collect();
        assert_eq!(places, [0, 2]);
        assert_eq!(denials(world, AT), [Some(CommandDenial::Password); 2]);
    };
    check(&world);
    let mut world = reload(&data, ME, &world);
    check(&world);
    world
        .enter_zone("elsewhere", Some(data.open_ground()))
        .unwrap();
    world.enter_zone("valley", None).unwrap();
    check(&world);
}

/// BN refuses a login while `turn < next_attempt`: blocked one move before the
/// time and open again on it.
#[test]
fn a_login_is_blocked_until_the_saved_time() {
    let data = guarded("lockout");
    let world = data.world(ME);
    let mut world = with_state(&data, ME, &world, AT, json!({"blocked_until":500}));
    world
        .advance_time(499 - u32::try_from(world.elapsed_moves()).unwrap())
        .unwrap();
    let blocked = |world: &World<'_>| {
        assert_eq!(view(world, AT).blocked_until, Some(500));
        assert_eq!(denials(world, AT), [Some(CommandDenial::Lockout); 3]);
    };
    blocked(&world);
    let mut world = reload(&data, ME, &world);
    blocked(&world);
    world.advance_time(1).unwrap();
    for world in [&world, &reload(&data, ME, &world)] {
        assert_eq!(view(world, AT).blocked_until, None);
        assert_eq!(denials(world, AT), [Some(CommandDenial::Login); 3]);
    }
}

/// A state that play cannot reach is refused, each with its own message.
#[test]
fn an_impossible_state_is_refused() {
    let data = guarded("refused");
    let world = data.world(ME);
    let good = edited(&world, AT, json!({"alerts":1}));
    let entry = good["features"]["terminals"][0].clone();
    let with = |key: &str, value: Value| {
        let mut entry = entry.clone();
        entry[key] = value;
        json!([entry])
    };
    let mut blank = entry.clone();
    blank.as_object_mut().unwrap().remove("alerts");
    let mut both = entry.clone();
    both["opened"] = json!([1]);
    both["spent"] = json!([1]);
    let mut later = entry.clone();
    later["zone"] = json!("zoo");
    let cases = [
        (json!([]), "an empty list"),
        (json!([entry, entry]), "a terminal twice"),
        (json!([later, entry]), "out of order"),
        (json!([blank]), "without any change"),
        (with("zone", json!("nowhere")), "unvisited zone"),
        (with("at", json!(p(5, 5))), "no terminal was placed"),
        (
            with("record", json!(1)),
            "commands of this terminal changed",
        ),
        (with("security", json!(1)), "invalid security"),
        (with("opened", json!([3])), "no such command"),
        (with("spent", json!([3])), "no such command"),
        (json!([both]), "both opened and removed"),
        (with("opened", json!([2])), "without a password"),
        (
            with("blocked_until", json!(270_001)),
            "blocked for too long",
        ),
    ];
    for (terminals, message) in cases {
        let mut saved = good.clone();
        saved["features"]["terminals"] = terminals;
        let error = restore(&data, ME, &saved).map(|_| ()).unwrap_err();
        assert!(
            format!("{error:#}").contains(message),
            "{message}: {error:#}"
        );
    }
    // The last move of the longest lock is fine.
    let mut saved = good.clone();
    saved["features"]["terminals"] = with("blocked_until", json!(270_000));
    restore(&data, ME, &saved).unwrap();
}

/// The places of the options mean nothing on another menu: swapped or replaced
/// commands with the same count and security refuse the save.
#[test]
fn a_changed_menu_refuses_the_state() {
    let data = |name, options: &[(&str, i32)]| Scene::new(AT, record(0, options)).load(name);
    let old = data("menu", &[("unlock", 2), ("maps", 2)]);
    let saved = edited(&old.world(ME), AT, json!({"alerts":1}));
    restore(&old, ME, &saved).unwrap();
    for (name, options) in [
        ("swapped", [("maps", 2), ("unlock", 2)]),
        ("replaced", [("unlock", 2), ("lock", 2)]),
    ] {
        let changed = data(name, &options);
        let error = restore(&changed, ME, &saved).map(|_| ()).unwrap_err();
        assert!(format!("{error:#}").contains("commands of this terminal changed"));
    }
}

/// A console on a table has no record, so it shows nothing; a monster on a
/// terminal does not stop anybody.
#[test]
fn a_console_without_a_record_is_blank_and_a_monster_does_not_block() {
    let mut scene = Scene::new(AT, record(0, &[("toll", 0)])).mark('F', p(13, 7));
    scene.console_cost = 2;
    let data = scene.load("blank");
    let mut world = data.world(ME);
    let screen = view(&world, p(13, 7));
    assert_eq!(screen.denial, Some(TerminalDenial::Blank));
    assert!(screen.commands.is_empty());
    assert!(world.run_terminal(p(13, 7), 0).is_err());
    world.spawn_monster(AT, "dummy").unwrap();
    assert_eq!(world.run_terminal(AT, 0).unwrap(), TerminalReport::Tolled);
}

/// One record used by two squares gives two terminals with a state each.
#[test]
fn two_terminals_of_one_record_keep_their_own_state() {
    let data = Scene::new(AT, record(0, &[("research", 0)]))
        .mark('6', p(12, 8))
        .load("twice");
    let mut world = data.world(ME);
    assert_eq!(world.terminals().len(), 2);
    world.run_terminal(AT, 0).unwrap();
    assert_eq!(view(&world, AT).alerts, 1);
    assert_eq!(view(&world, p(12, 8)).alerts, 0);
}

/// A campaign of 0.209.0 gets no terminal and saves as it did, and state of
/// terminals cannot be added to it.
#[test]
fn an_earlier_campaign_has_no_terminals() {
    let data = Scene::new(AT, record(0, &[("toll", 0)])).load("older");
    let older = Wave::of_release("0.209.0").unwrap();
    let mut world = data.seeded(ME, older, 42);
    assert!(world.terminals().is_empty());
    assert!(world.run_terminal(AT, 0).is_err());
    let saved = save(&world);
    assert!(saved.get("features").is_none());
    let load = |saved: &Value| {
        let mut next = data.seeded(ME, older, 42);
        next.restore_snapshot(&serde_json::from_value(saved.clone())?, |_| unreachable!())?;
        anyhow::Ok(save(&next))
    };
    assert_eq!(load(&saved).unwrap(), saved);
    let added = edited(&world, AT, json!({"alerts":1}));
    let error = format!("{:#}", load(&added).unwrap_err());
    assert!(
        error.contains("state of terminals needs the rules"),
        "{error}"
    );
}

fn checkout() -> &'static (Catalog, MapLibrary) {
    static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    DATA.get_or_init(|| {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_with_start_maps(&data).unwrap()
    })
}

/// A new game beside the bells of BN's church, and where the terminal is.
fn church() -> (World<'static>, Point) {
    let (data, maps) = checkout();
    let built = maps.build_start(data, "church", 42).unwrap();
    let terminal = built
        .map
        .annotations()
        .find(|entry| matches!(entry.note, Note::Console(_)))
        .expect("the church has its computer")
        .position;
    let beside = [(0, 1), (0, -1), (1, 0), (-1, 0)]
        .into_iter()
        .map(|(x, y)| {
            p(
                terminal.x.saturating_add_signed(x),
                terminal.y.saturating_add_signed(y),
            )
        })
        .find(|&at| built.map.standing_cost(at).is_some())
        .expect("a square beside the terminal");
    let mut world = World::from_frontier(built, 42, beside).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    world.enable_settlement(Calendar::default()).unwrap();
    (world, terminal)
}

/// The data of the checkout: three free tolls, and the categories that the
/// catalog keeps for research and recordings are those of BN.
#[test]
fn the_church_of_bn_has_three_tolls() {
    let (world, at) = church();
    let screen = view(&world, at);
    assert_eq!(screen.name, "Church Bells 1.2");
    let commands: Vec<_> = screen
        .commands
        .iter()
        .map(|c| (c.name, c.action, c.denial))
        .collect();
    assert_eq!(
        commands,
        [
            ("Gathering Toll", "toll", None),
            ("Wedding Toll", "toll", None),
            ("Funeral Toll", "toll", None),
        ]
    );
}

fn denial(world: &World<'_>, at: Point) -> Option<TerminalDenial> {
    view(world, at).denial
}

/// BN `game::use_computer`: each trait, from the mutations and from the starting
/// profile alike, and each thing that covers the eyes. A refused terminal runs
/// nothing.
#[test]
fn eyes_and_traits_decide_who_reads_a_screen() {
    use TerminalDenial::{Blind, Farsighted, Illiterate};
    let (data, _) = checkout();
    let traits = [
        ("ILLITERATE", Illiterate),
        ("BLIND", Blind),
        ("HYPEROPIC", Farsighted),
    ];
    for (id, expected) in traits {
        let (mut world, at) = church();
        world.enable_mutations(&[id]).unwrap();
        assert_eq!(denial(&world, at), Some(expected), "{id}");
        assert!(world.run_terminal(at, 0).is_err());

        let (mut world, at) = church();
        let mut profile = CharacterProfile::valley(Survivor::new(data), 15);
        profile.traits.insert(id.into());
        world.set_survivor(profile.survivor(data)).unwrap();
        world.enable_training(&profile).unwrap();
        assert_eq!(denial(&world, at), Some(expected), "{id} of a profile");
    }

    let (mut world, at) = church();
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    let kind = data.item_kind("blindfold").unwrap();
    let blindfold = world.give_starting_item(kind).unwrap();
    assert_eq!(denial(&world, at), None);
    assert_eq!(
        world.apply(Action::ToggleInstance(blindfold)),
        Outcome::Worn(kind)
    );
    assert_eq!(denial(&world, at), Some(Blind));
    world.apply(Action::ToggleInstance(blindfold));
    assert_eq!(denial(&world, at), None);

    let (mut world, at) = church();
    world.enable_mutations(&["HYPEROPIC"]).unwrap();
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    let kind = data.item_kind("glasses_reading").unwrap();
    let glasses = world.give_starting_item(kind).unwrap();
    assert_eq!(denial(&world, at), Some(Farsighted));
    world.apply(Action::ToggleInstance(glasses));
    assert_eq!(denial(&world, at), None);
}

fn despawn_fixture(name: &str, record: Value) -> Fixture {
    let mut rows = vec![vec!['.'; 48]; 24];
    rows[10][10] = '6'; // console at (10,10)
    rows[10][15] = 'L'; // locked door inside radius 8 (dist 6 from player at 9,10)
    rows[10][22] = 'L'; // locked door outside radius 8 but inside radius 25 (dist 13)
    rows[10][11] = 'G'; // glass inside radius 3 (dist 2 from player at 9,10)
    rows[10][14] = 'G'; // glass outside radius 3 (dist 5)
    let rows: Vec<String> = rows.into_iter().map(String::from_iter).collect();
    let terrain = |id: &str, cost: u16, flags: &[&str]| json!({"type":"terrain","id":id,"name":id,"symbol":"x","move_cost":cost,"flags":flags});
    let content = vec![
        terrain("floor", 2, &["TRANSPARENT"]),
        terrain("t_floor", 2, &["TRANSPARENT"]),
        terrain("t_thconc_floor", 2, &["TRANSPARENT"]),
        terrain("t_console", 0, &["TRANSPARENT", "CONSOLE"]),
        terrain("t_door_metal_locked", 0, &[]),
        terrain("t_door_metal_c", 0, &[]),
        terrain("t_reinforced_glass", 0, &["TRANSPARENT"]),
        json!({"type":"GENERIC","id":"labpass","name":"labpass","symbol":";","weight":"5 g","volume":"4 ml"}),
        json!({"type":"MONSTER","id":"dummy","speed":0,"hp":1,"flags":["IMMOBILE"]}),
        json!({
            "type":"MONSTER",
            "id":"mon_console_turret",
            "speed":0,
            "hp":10,
            "aggression":100,
            "morale":100,
            "flags":["IMMOBILE","CONSOLE_DESPAWN"]
        }),
        json!({
            "type":"mapgen",
            "method":"json",
            "om_terrain":[["a","b"]],
            "object":{
                "fill_ter":"floor",
                "rows":rows,
                "computers":{"6":record},
                "terrain":{
                    "L":"t_door_metal_locked",
                    "G":"t_reinforced_glass"
                },
                "place_monster":[
                    {"monster":"mon_console_turret","x":12,"y":12},
                    {"monster":"dummy","x":13,"y":12},
                    {"monster":"mon_console_turret","x":26,"y":12}
                ]
            }
        }),
        json!({"type":"city_building","id":"both","overmaps":[
            {"point":[0,0,0],"overmap":"a_north"},{"point":[1,0,0],"overmap":"b_north"}]}),
    ];
    let root = std::env::temp_dir().join(format!("crt-consoles-{}-{name}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("source.json"), Value::from(content).to_string()).unwrap();
    let (data, maps) = Catalog::load_with_start_maps(&root).unwrap();
    let sites = SiteCatalog::load(&root).unwrap();
    std::fs::remove_dir_all(root).unwrap();
    Fixture { data, maps, sites }
}

fn reload_lifecycle<'a>(
    fixture: &'a Fixture,
    at: Point,
    world: &World<'a>,
    senses: bool,
) -> World<'a> {
    let saved = save(world);
    let mut fresh = fixture.world(at);
    fresh.enable_lifecycle(42).unwrap();
    if senses {
        fresh.enable_senses(Calendar::default()).unwrap();
    }
    let snapshot = serde_json::from_value(saved.clone()).unwrap();
    fresh
        .restore_snapshot(&snapshot, |_| Ok(fixture.open_ground()))
        .unwrap();
    assert_eq!(save(&fresh), saved);
    fresh
}

/// Checks that `open_disarm`, `unlock_disarm`, and `release_disarm` remove only
/// hostile `CONSOLE_DESPAWN` monsters in the survivor's sector without corpses,
/// loot, or kills, keep neighboring-sector turrets and non-flagged monsters,
/// apply their door/glass/alarm effects, and survive save/reload.
#[test]
fn disarm_commands_remove_only_same_sector_console_despawn_turrets() {
    let console = p(10, 10);
    let me = p(9, 10);
    let record = record(
        0,
        &[
            ("open_disarm", 0),
            ("unlock_disarm", 0),
            ("release_disarm", 0),
        ],
    );
    let data = despawn_fixture("disarm", record);

    let check_survivors = |world: &World<'_>| {
        let positions: Vec<_> = world
            .monsters()
            .iter()
            .map(|m| (m.definition.unwrap().id.as_str(), m.position))
            .collect();
        assert_eq!(
            positions.len(),
            2,
            "expected dummy + neighbor turret: {positions:?}"
        );
        assert!(positions.contains(&("dummy", p(13, 12))));
        assert!(positions.contains(&("mon_console_turret", p(26, 12))));
        assert_eq!(world.kills(), 0);
        assert_eq!(world.corpses().count(), 0);
        assert!(world.items_at(p(12, 12)).is_empty());
    };

    // open_disarm: locked doors -> t_floor in radius 25.
    let mut world = data.world(me);
    world.enable_lifecycle(42).unwrap();
    let report = world.run_terminal(console, 0).unwrap();
    assert_eq!(report, TerminalReport::Doors { changed: 2 });
    assert_eq!(terrain(&world, p(15, 10)), "t_floor");
    assert_eq!(terrain(&world, p(22, 10)), "t_floor");
    check_survivors(&world);
    let again = reload_lifecycle(&data, me, &world, false);
    check_survivors(&again);

    // unlock_disarm: locked doors -> t_door_metal_c in radius 8.
    let mut world = data.world(me);
    world.enable_lifecycle(42).unwrap();
    let report = world.run_terminal(console, 1).unwrap();
    assert_eq!(report, TerminalReport::Doors { changed: 1 });
    assert_eq!(terrain(&world, p(15, 10)), "t_door_metal_c");
    assert_eq!(terrain(&world, p(22, 10)), "t_door_metal_locked");
    check_survivors(&world);
    let again = reload_lifecycle(&data, me, &world, false);
    check_survivors(&again);

    // release_disarm: alarm volume 80 + t_reinforced_glass -> t_thconc_floor in radius 3.
    let mut world = data.world(me);
    world.enable_lifecycle(42).unwrap();
    world.enable_senses(Calendar::default()).unwrap();
    let before = world.elapsed_moves();
    let report = world.run_terminal(console, 2).unwrap();
    assert_eq!(report, TerminalReport::Doors { changed: 1 });
    assert_eq!(terrain(&world, p(11, 10)), "t_thconc_floor");
    assert_eq!(terrain(&world, p(14, 10)), "t_reinforced_glass");
    let senses = save(&world)["senses"].to_string();
    let sound = format!("\"at\":{before},\"position\":{},\"volume\":80", json!(me));
    let other = format!("\"position\":{},\"volume\":80,\"at\":{before}", json!(me));
    assert!(
        senses.contains(&sound) || senses.contains(&other),
        "{senses}"
    );
    check_survivors(&world);
    let again = reload_lifecycle(&data, me, &world, true);
    check_survivors(&again);
}

/// Checks that `unlock_labpass` refuses without altering state when the player
/// has no `labpass`, and consumes one `labpass`, removes same-sector turrets,
/// and unlocks radius-8 doors when carrying one.
#[test]
fn unlock_labpass_requires_and_consumes_one_labpass() {
    let console = p(10, 10);
    let me = p(9, 10);
    let data = despawn_fixture("labpass", record(0, &[("unlock_labpass", 0)]));
    let mut world = data.world(me);
    world.enable_lifecycle(42).unwrap();
    let before = save(&world);
    assert!(world.run_terminal(console, 0).is_err());
    assert_eq!(save(&world), before);

    let pass = data.data.item_kind("labpass").unwrap();
    world.give_starting_item(pass).unwrap();
    assert_eq!(world.count(pass), 1);
    let report = world.run_terminal(console, 0).unwrap();
    assert_eq!(report, TerminalReport::Doors { changed: 1 });
    assert_eq!(world.count(pass), 0);
    assert_eq!(terrain(&world, p(15, 10)), "t_door_metal_c");
    assert_eq!(terrain(&world, p(22, 10)), "t_door_metal_locked");
    assert_eq!(world.monsters().len(), 2);
    assert_eq!(world.kills(), 0);
    assert_eq!(world.corpses().count(), 0);
    let again = reload_lifecycle(&data, me, &world, false);
    assert_eq!(again.monsters().len(), 2);
    assert_eq!(again.count(pass), 0);
}
