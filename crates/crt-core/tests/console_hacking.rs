//! BN's hack of a terminal: the attempt at a secured login or command, what
//! failures do to the survivor and the place, and what a save keeps of them.
use crt_core::{
    character::CharacterProfile, overmap::SiteCatalog, Action, Calendar, Catalog, CommandDenial,
    HackBlock, HackReport, MapLibrary, Outcome, Point, SampleError, Survivor, TerminalReport,
    TimedEventKind, Wave, World,
};
use serde_json::{json, Value};
use std::collections::BTreeSet;

const fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

/// The terminal under test, the survivor south of it.
const AT: Point = p(12, 11);
const ME: Point = p(12, 12);
/// BN's lockout of 45 minutes, in moves.
const LOCKOUT: u64 = 270_000;

struct Fixture {
    data: Catalog,
    maps: MapLibrary,
    sites: SiteCatalog,
}

/// One building of 24x24 with the terminal `6` on AT, on the floors -1, 0 and 1.
struct Scene {
    record: Value,
    marks: Vec<(Point, char)>,
    fill: &'static str,
}

impl Scene {
    fn new(record: Value) -> Self {
        Self {
            record,
            marks: vec![(AT, '6')],
            fill: "floor",
        }
    }

    fn mark(mut self, symbol: char, at: Point) -> Self {
        self.marks.push((at, symbol));
        self
    }

    fn load(&self, name: &str) -> Fixture {
        let mut rows = vec![vec!['.'; 24]; 24];
        for &(at, symbol) in &self.marks {
            rows[usize::from(at.y)][usize::from(at.x)] = symbol;
        }
        let rows: Vec<String> = rows.into_iter().map(String::from_iter).collect();
        let terrain = |id: &str, cost: u16, flags: &[&str]| json!({"type":"terrain","id":id,"name":id,"symbol":"x","move_cost":cost,"flags":flags});
        let robot = |id: &str, volume: &str, flags: &[&str]| json!({"type":"MONSTER","id":id,"name":id,"speed":0,"hp":80,"volume":volume,"flags":flags});
        let thing =
            |id: &str| json!({"type":"GENERIC","id":id,"name":id,"volume":"10 ml","weight":"10 g"});
        let content = json!([
            terrain("floor", 2, &["TRANSPARENT"]),
            terrain("t_floor", 2, &["TRANSPARENT"]),
            terrain("t_floor_blue", 2, &["TRANSPARENT"]),
            terrain("t_console", 0, &["TRANSPARENT", "CONSOLE"]),
            terrain("t_console_broken", 0, &["TRANSPARENT"]),
            terrain("t_door_metal_locked", 0, &[]),
            terrain("t_door_metal_c", 0, &[]),
            terrain("t_wall", 0, &[]),
            terrain("t_lava", 4, &["TRANSPARENT"]),
            terrain("t_pit", 8, &["TRANSPARENT"]),
            terrain("t_pit_spiked", 8, &["TRANSPARENT"]),
            terrain("t_pit_glass", 8, &["TRANSPARENT"]),
            terrain("t_window_bars", 4, &["TRANSPARENT", "SMALL_PASSAGE"]),
            json!({"type":"furniture","id":"f_centrifuge","name":"centrifuge","symbol":"c",
                "move_cost_mod":-1,"required_str":-1}),
            robot("mon_manhack", "750 ml", &["FLIES"]),
            robot("mon_secubot", "150 L", &["PATH_AVOID_DANGER_1"]),
            json!({"type":"MONSTER","id":"dummy","speed":0,"hp":1,"flags":["IMMOBILE"]}),
            thing("usb_drive"),
            thing("data_card"),
            thing("rock"),
            {"type":"ARMOR","id":"suit","name":"suit","volume":"1 L","weight":"1 kg",
                "covers":["torso"],"coverage":100,"encumbrance":0,"material_thickness":9,
                "flags":["ELECTRIC_IMMUNE"]},
            {"type":"GENERIC","id":"vacutainer","name":"kit","volume":"10 ml","weight":"10 g",
                "container_data":{"contains":"10 ml","seals":true,"watertight":true}},
            {"type":"COMESTIBLE","id":"blood","name":"blood","volume":"10 ml","weight":"10 g",
                "phase":"liquid","container":"vacutainer","flags":["IS_BLOOD"]},
            {"type":"COMESTIBLE","id":"water","name":"water","volume":"10 ml","weight":"10 g",
                "phase":"liquid","container":"vacutainer"},
            {"type":"snippet","category":"lab_notes","text":["a note"]},
            {"type":"mapgen","method":"json","om_terrain":"a","object":{
                "fill_ter":self.fill,"rows":rows,"computers":{"6":self.record},
                "terrain":{".":self.fill,"f":"floor","L":"t_door_metal_locked","B":"t_floor_blue",
                    "w":"t_wall","v":"t_lava","1":"t_pit","2":"t_pit_spiked","3":"t_pit_glass",
                    "s":"t_window_bars","C":"t_console"},
                "furniture":{"c":"f_centrifuge"}}},
            {"type":"city_building","id":"both","overmaps":[
                {"point":[0,0,-1],"overmap":"a_north"},{"point":[0,0,0],"overmap":"a_north"},
                {"point":[0,0,1],"overmap":"a_north"}]}
        ]);
        // Two tests of one process can use the same name at the same time.
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let id = std::process::id();
        let root = std::env::temp_dir().join(format!("crt-hacking-{id}-{n}-{name}"));
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("source.json"), content.to_string()).unwrap();
        let (data, maps) = Catalog::load_with_start_maps(&root).unwrap();
        let sites = SiteCatalog::load(&root).unwrap();
        std::fs::remove_dir_all(root).unwrap();
        Fixture { data, maps, sites }
    }
}

/// Who plays: the computer skill, the intelligence, the floor and the seed.
#[derive(Clone, Copy)]
struct Who {
    skill: u8,
    intelligence: u8,
    level: i8,
    seed: u64,
    wave: Wave,
}

const NOVICE: Who = Who {
    skill: 0,
    intelligence: 8,
    level: 0,
    seed: 42,
    wave: Wave::CURRENT,
};
/// Six dice never lose against one.
const EXPERT: Who = Who { skill: 6, ..NOVICE };

impl Fixture {
    fn world(&self, who: Who) -> World<'_> {
        let floor = self
            .sites
            .build_floor(&self.data, &self.maps, "both", who.level, 42)
            .unwrap();
        let mut w = World::from_frontier(floor.generated, 42, ME).unwrap();
        w.enable_wave(who.wave).unwrap();
        w.seed_combat(who.seed);
        let mut profile = CharacterProfile::valley(Survivor::new(&self.data), 1);
        profile.skills.insert("computer".into(), who.skill);
        profile.stats.intelligence = who.intelligence;
        w.set_survivor(profile.survivor(&self.data)).unwrap();
        w.enable_training(&profile).unwrap();
        w.enable_injuries().unwrap();
        let noon = Calendar::new(0, 12, 14).unwrap();
        w.enable_settlement(noon).unwrap();
        w.enable_lifecycle(who.seed).unwrap();
        w.enable_senses(noon).unwrap();
        w
    }

    fn restore<'a>(&'a self, who: Who, saved: &Value) -> anyhow::Result<World<'a>> {
        let mut w = self.world(who);
        let snapshot = serde_json::from_value(saved.clone())?;
        w.restore_snapshot(&snapshot, |_| Ok(self.world(who)))?;
        Ok(w)
    }

    /// Save, load and check that the same state is saved again.
    fn reload<'a>(&'a self, who: Who, w: &World<'a>) -> World<'a> {
        let next = self.restore(who, &save(w)).unwrap();
        assert_eq!(save(&next), save(w));
        next
    }

    /// Reload, then play 45 minutes in both games and compare them again.
    fn resumes(&self, who: Who, mut w: World<'_>) {
        let mut copy = self.reload(who, &w);
        w.advance_time(LOCKOUT as u32).unwrap();
        copy.advance_time(LOCKOUT as u32).unwrap();
        assert_eq!(save(&w), save(&copy));
    }
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn record(security: i32, options: &[(&str, i32)], failures: &[&str]) -> Value {
    let options: Vec<_> = options
        .iter()
        .map(|&(action, security)| json!({"name":action,"action":action,"security":security}))
        .collect();
    let failures: Vec<_> = failures.iter().map(|&f| json!({"action": f})).collect();
    json!({"name":"Vault","security":security,"options":options,"failures":failures})
}

fn login(security: i32, failures: &[&str]) -> Scene {
    Scene::new(record(security, &[("unlock", 0)], failures))
}

fn terrain<'a>(w: &World<'a>, at: Point) -> &'a str {
    &w.map().at(at).unwrap().terrain.id
}

fn robots(w: &World<'_>) -> Vec<(String, Point)> {
    w.monsters()
        .iter()
        .map(|m| (m.kind.id().to_owned(), m.position))
        .collect()
}

fn blocked(w: &World<'_>) -> Option<u64> {
    w.terminal(AT).unwrap().blocked_until
}

/// The rank and the points towards the next one.
fn lesson(w: &World<'_>) -> (u8, Option<u32>) {
    let training = w.training().unwrap();
    let points = training.practice.get("computer").copied();
    (w.skill("computer"), points)
}

/// Acceptance 1: a good hacker breaks the login. The row says BN's price
/// (10 * 7 / 7 = 10 moves), the login stays open for ever, survives a save and
/// the commands then run without a password.
#[test]
fn a_passed_login_is_open_for_ever() {
    let data = login(1, &["shutdown"]).load("passed");
    for seed in 0..20 {
        let who = Who { seed, ..EXPERT };
        let mut w = data.world(who);
        let row = w.terminal(AT).unwrap().login.unwrap();
        assert_eq!((row.security, row.cost, row.hopeless), (1, 10, false));
        assert_eq!(w.hack_terminal(AT).unwrap(), HackReport::Passed(None));
        assert_eq!(w.elapsed_moves(), 10);
        let view = w.terminal(AT).unwrap();
        assert_eq!((view.security, view.login), (0, None));
        assert_eq!(view.commands[0].denial, None);
        assert!(w.hack_terminal(AT).is_err());
        let w = data.reload(who, &w);
        assert_eq!(w.terminal(AT).unwrap().security, 0);
    }
}

/// Acceptance 1: without skill at intelligence 8 nothing passes 3 dice. The
/// attempt costs 10 * 11 = 110 moves, and BN blocks the login for 45 minutes
/// from the turn of the attempt: one move before the end it is still blocked.
#[test]
fn a_failed_login_is_blocked_for_45_minutes() {
    let data = login(3, &["alarm"]).load("blocked");
    for seed in 0..20 {
        let who = Who { seed, ..NOVICE };
        let mut w = data.world(who);
        assert!(w.terminal(AT).unwrap().login.unwrap().hopeless);
        assert_eq!(w.hack_terminal(AT).unwrap(), HackReport::Alarm);
        assert_eq!(w.elapsed_moves(), 110);
        assert_eq!(blocked(&w), Some(LOCKOUT));
        assert!(w.terminal(AT).unwrap().login.is_none());
        w.advance_time((LOCKOUT - 111) as u32).unwrap();
        let before = save(&w);
        assert!(w.hack_terminal(AT).is_err());
        assert_eq!(save(&w), before);
        w.advance_time(1).unwrap();
        assert!(w.terminal(AT).unwrap().login.is_some());
    }
}

/// Acceptance 1: BN's dice. Skill 3 at intelligence 8 passes 3 dice in 4249 of
/// 7776 cases, so about 1093 of 2000 games (standard deviation 22).
#[test]
fn the_chance_is_that_of_bn() {
    let data = login(3, &["alarm"]).load("chance");
    let passed = (0..2000)
        .filter(|&seed| {
            let who = Who {
                skill: 3,
                seed,
                ..NOVICE
            };
            data.world(who).hack_terminal(AT).unwrap() == HackReport::Passed(None)
        })
        .count();
    assert!((1000..1190).contains(&passed), "{passed}");
}

/// The lesson is BN's: 15 + 3 * S points for a pass, 7 for a failure, given
/// before the result and priced with the skill before it.
#[test]
fn every_attempt_is_practice() {
    let data = login(1, &["null"]).load("practice");
    for (who, points) in [(EXPERT, 18), (NOVICE, 7)] {
        let mut w = data.world(who);
        let mut twin = data.world(who);
        w.hack_terminal(AT).unwrap();
        twin.practice("computer", points, 10);
        assert!(lesson(&twin).1 > Some(0), "{points}");
        assert_eq!(lesson(&w), lesson(&twin), "{points}");
    }
}

/// BN picks one of the listed failures evenly, so two share 400 games.
#[test]
fn a_failure_is_drawn_from_the_list() {
    let data = login(3, &["shutdown", "alarm"]).load("choice");
    let alarms = (0..400)
        .filter(|&seed| {
            let mut w = data.world(Who { seed, ..NOVICE });
            w.hack_terminal(AT).unwrap() == HackReport::Alarm
        })
        .count();
    assert!((150..=250).contains(&alarms), "{alarms}");
}

/// Acceptance 2: with no failure listed a failed login ends without a lockout
/// and can be tried again at once. A failed password hack of the same kind of
/// terminal takes BN's default, shutdown, and blocks the login.
#[test]
fn an_empty_list_splits_login_and_command() {
    let data = login(3, &[]).load("empty-login");
    let mut w = data.world(NOVICE);
    for attempt in 1..=2 {
        assert_eq!(w.hack_terminal(AT).unwrap(), HackReport::Refused);
        assert_eq!(w.elapsed_moves(), 110 * attempt);
        assert_eq!(blocked(&w), None);
    }
    assert_eq!(terrain(&w, AT), "t_console");

    let data = Scene::new(record(0, &[("unlock", 3)], &[])).load("empty-command");
    let mut w = data.world(NOVICE);
    assert_eq!(w.hack_command(AT, 0).unwrap(), HackReport::Shutdown);
    assert_eq!(terrain(&w, AT), "t_console_broken");
    assert!(w.terminal(AT).is_none());
    let w = data.reload(NOVICE, &w);
    assert_eq!(terrain(&w, AT), "t_console_broken");
}

/// Acceptance 2: the lockout of a failed command is read at the login only. The
/// login is open here, so the command can be tried again at once.
#[test]
fn a_failed_command_does_not_close_an_open_login() {
    let data = Scene::new(record(0, &[("unlock", 3)], &["alarm"])).load("command");
    let mut w = data.world(NOVICE);
    for _ in 0..2 {
        assert_eq!(w.hack_command(AT, 0).unwrap(), HackReport::Alarm);
    }
    assert_eq!(w.elapsed_moves(), 220);
}

/// A broken password runs its command and stays broken. The command costs its
/// own 30 moves (research 70 more with a note) on top of the attempt, and an
/// alert makes BN ask again with the alert counted twice.
#[test]
fn a_password_runs_the_command_and_alerts_ask_again() {
    let mut scene = Scene::new(record(0, &[("unlock", 1), ("research", 1)], &["alarm"]));
    scene = scene.mark('L', p(14, 12));
    let data = scene.load("password");
    let mut w = data.world(EXPERT);
    assert_eq!(
        w.hack_command(AT, 0).unwrap(),
        HackReport::Passed(Some(TerminalReport::Doors { changed: 1 }))
    );
    assert_eq!(w.elapsed_moves(), 40);
    assert_eq!(terrain(&w, p(14, 12)), "t_door_metal_c");
    assert_eq!(w.terminal(AT).unwrap().commands[0].denial, None);
    w.hack_command(AT, 1).unwrap();
    assert_eq!(w.elapsed_moves(), 40 + 110);
    let view = w.terminal(AT).unwrap();
    assert_eq!(view.alerts, 1);
    for command in &view.commands {
        assert_eq!(command.denial, Some(CommandDenial::Password));
    }
    // Both passwords are broken now: S is the alert alone, counted twice.
    let cost: Vec<_> = view.commands.iter().map(|c| c.hack.unwrap()).collect();
    assert_eq!((cost[0].security, cost[0].cost), (2, 12));
    assert_eq!((cost[1].security, cost[1].cost), (2, 12));
    let mut w = data.reload(EXPERT, &w);
    w.hack_command(AT, 0).unwrap();
    data.resumes(EXPERT, w);
}

/// BN breaks every console of the 3x3 round the survivor, not only the one in
/// use, and none farther away.
#[test]
fn shutdown_breaks_the_consoles_around_the_survivor() {
    let near = p(11, 13);
    let far = p(14, 12);
    let scene = login(3, &["shutdown"]).mark('C', near).mark('C', far);
    let data = scene.load("shutdown");
    let mut w = data.world(NOVICE);
    assert_eq!(w.hack_terminal(AT).unwrap(), HackReport::Shutdown);
    let w = data.reload(NOVICE, &w);
    assert_eq!(
        [AT, near, far].map(|at| terrain(&w, at)),
        ["t_console_broken", "t_console_broken", "t_console"]
    );
}

/// The alarm makes BN's police search of 30 minutes only above the ground, and
/// only one at a time. The save keeps the lockout and the queued search.
#[test]
fn an_alarm_is_searched_above_the_ground_only() {
    let data = login(3, &["alarm"]).load("alarm");
    for level in [-1, 0, 1] {
        let who = Who { level, ..NOVICE };
        let mut w = data.world(who);
        assert_eq!(w.hack_terminal(AT).unwrap(), HackReport::Alarm);
        assert_eq!(w.event_queued(TimedEventKind::Wanted), level > 0, "{level}");
        data.resumes(who, w);
    }
    let data = Scene::new(record(0, &[("unlock", 3)], &["alarm"])).load("alarm-twice");
    let who = Who { level: 1, ..NOVICE };
    let mut w = data.world(who);
    w.hack_command(AT, 0).unwrap();
    w.hack_command(AT, 0).unwrap();
    let searches: Vec<_> = (w.timed_events().iter())
        .filter(|event| event.kind == TimedEventKind::Wanted)
        .map(|event| event.until - event.since)
        .collect();
    assert_eq!(searches, [1800]);
}

/// BN drops 4 to 8 manhacks on random free squares of the 7x7 round the
/// survivor. A save keeps them, and a forged cause of birth is refused.
#[test]
fn manhacks_drop_around_the_survivor() {
    let data = login(3, &["manhacks"]).load("manhacks");
    let (mut counts, mut reach) = (BTreeSet::new(), BTreeSet::new());
    for seed in 0..100 {
        let mut w = data.world(Who { seed, ..NOVICE });
        let HackReport::Manhacks(count) = w.hack_terminal(AT).unwrap() else {
            panic!("no manhacks");
        };
        let found = robots(&w);
        assert_eq!(found.len(), usize::from(count));
        counts.insert(count);
        for (kind, at) in found {
            assert_eq!(kind, "mon_manhack");
            let gap = at.x.abs_diff(ME.x).max(at.y.abs_diff(ME.y));
            assert!(gap <= 3 && at != ME && at != AT, "{at:?}");
            reach.insert(gap);
        }
    }
    assert_eq!(counts, BTreeSet::from([4, 5, 6, 7, 8]));
    assert_eq!(reach, BTreeSet::from([1, 2, 3]));

    let mut w = data.world(NOVICE);
    w.hack_terminal(AT).unwrap();
    assert!(!w.event_queued(TimedEventKind::Wanted));
    let saved = save(&w);
    data.resumes(NOVICE, w);
    let mut forged = saved.to_string();
    assert!(forged.contains("console_failure"));
    forged = forged.replace("\"kind\":\"mon_manhack\"", "\"kind\":\"dummy\"");
    let forged = serde_json::from_str(&forged).unwrap();
    assert!(data.restore(NOVICE, &forged).is_err());
}

/// A wall of the 7x7 leaves two free squares, then none: only two manhacks
/// come, then none, and neither is an error.
#[test]
fn a_cramped_room_holds_fewer_robots() {
    for (name, free) in [("two", vec![p(11, 12), p(13, 12)]), ("none", vec![])] {
        let mut scene = login(3, &["manhacks"]);
        scene.fill = "t_wall";
        scene = scene.mark('f', ME);
        for &at in &free {
            scene = scene.mark('f', at);
        }
        let data = scene.load(name);
        let mut w = data.world(NOVICE);
        let came = HackReport::Manhacks(free.len() as u8);
        assert_eq!(w.hack_terminal(AT).unwrap(), came);
        assert_eq!(robots(&w).len(), free.len());
    }
}

/// One secubot comes. It does not step on lava, pits or a small passage, which
/// all can be walked; a flying manhack in the same room takes those squares.
#[test]
fn a_secubot_avoids_dangerous_squares() {
    let data = login(3, &["secubots"]).load("secubot");
    let mut w = data.world(NOVICE);
    assert_eq!(w.hack_terminal(AT).unwrap(), HackReport::Secubots(1));
    assert_eq!(robots(&w)[0].0, "mon_secubot");
    data.resumes(NOVICE, w);

    for (failure, expected) in [
        ("secubots", HackReport::Secubots(0)),
        ("manhacks", HackReport::Manhacks(4)),
    ] {
        let mut scene = login(3, &[failure]);
        scene.fill = "t_wall";
        scene = scene.mark('f', ME);
        for (at, symbol) in [(10, 'v'), (11, '1'), (13, '2'), (14, '3')] {
            scene = scene.mark(symbol, p(at, 12));
        }
        if failure == "secubots" {
            scene = scene.mark('s', p(12, 13));
        }
        let data = scene.load(failure);
        let mut w = data.world(NOVICE);
        let report = w.hack_terminal(AT).unwrap();
        match expected {
            HackReport::Manhacks(_) => {
                assert_eq!(report, HackReport::Manhacks(robots(&w).len() as u8));
                assert_eq!(robots(&w).len(), 4);
            }
            _ => assert_eq!(report, expected),
        }
    }
}

/// BN's shock takes 1 to 10 hit points from each main part at once. The time is
/// the one that the row showed, before the pain slowed the survivor.
#[test]
fn a_shock_hurts_every_part_alike() {
    let data = login(3, &["damage"]).load("shock");
    let mut losses = BTreeSet::new();
    for seed in 0..100 {
        let who = Who { seed, ..NOVICE };
        let mut w = data.world(who);
        let before: Vec<u16> = w
            .injuries()
            .unwrap()
            .parts()
            .map(|(_, part)| part.hp)
            .collect();
        let HackReport::Shock(loss) = w.hack_terminal(AT).unwrap() else {
            panic!("no shock");
        };
        losses.insert(loss);
        for (old, (_, part)) in before.iter().zip(w.injuries().unwrap().parts()) {
            assert_eq!(old - part.hp, u16::from(loss));
        }
        assert_eq!(w.injuries().unwrap().pain(), u16::from(loss));
        assert_eq!(w.elapsed_moves(), 110);
    }
    assert_eq!(losses, (1..=10).collect());
}

/// A shock can kill. The attempt then stands, but no time passes, and the dead
/// survivor can be saved.
#[test]
fn a_shock_can_kill() {
    let data = login(3, &["damage"]).load("deadly");
    let mut w = data.world(NOVICE);
    let mut before = 0;
    while w.hp() > 0 {
        w.advance_time(LOCKOUT as u32).unwrap();
        before = w.elapsed_moves();
        assert!(matches!(w.hack_terminal(AT).unwrap(), HackReport::Shock(_)));
    }
    assert_eq!(w.elapsed_moves(), before);
    data.reload(NOVICE, &w);
}

/// Electric protection that is worn stops the shock, also in a game without
/// hazard fields; the same suit in the pack does not.
#[test]
fn a_worn_suit_stops_the_shock() {
    let data = login(3, &["damage"]).load("immune");
    for wear in [false, true] {
        let mut w = data.world(NOVICE);
        // Armor of the data is worn only with the combat rules.
        w.enable_combat().unwrap();
        let suit = w.place_single_by_id(p(13, 12), "suit").unwrap();
        assert!(matches!(
            w.apply(Action::Pickup(suit)),
            Outcome::PickedUp(_)
        ));
        if wear {
            let outcome = w.apply(Action::ToggleInstance(suit));
            assert!(matches!(outcome, Outcome::Worn(_)), "{outcome:?}");
        }
        let hp = w.hp();
        let report = w.hack_terminal(AT).unwrap();
        assert_eq!(report == HackReport::Insulated, wear, "{report:?}");
        assert_eq!(w.hp() == hp, wear);
    }
}

/// BN's null failure has no effect but counts in the list, and the lockout
/// stays. With `[null, damage]` half of the failures hurt.
#[test]
fn a_null_failure_keeps_its_place() {
    let data = login(3, &["null", "damage"]).load("null");
    let mut locked = 0;
    for seed in 0..300 {
        let mut w = data.world(Who { seed, ..NOVICE });
        locked += u32::from(w.hack_terminal(AT).unwrap() == HackReport::Locked);
        assert_eq!(blocked(&w), Some(LOCKOUT));
    }
    assert!((120..=180).contains(&locked), "{locked}");
}

/// Put `items` on `at` and, for a kit, `liquid` into it.
fn lay(w: &mut World<'_>, at: Point, items: &[&str], liquid: Option<&str>) {
    for item in items {
        let id = w.place_single_by_id(at, item).unwrap();
        if let Some(liquid) = liquid {
            let kind = w.map().catalog().item_kind(liquid).unwrap();
            w.place_liquid(id, kind, 1).unwrap();
        }
    }
}

/// BN's data error looks at the blue squares up to two away and says why
/// nothing broke. A drive without a file is empty; every case keeps the lockout.
#[test]
fn a_data_error_names_what_is_on_the_scanner() {
    let pad = p(14, 14);
    let data = login(3, &["destroy_data"]).mark('B', pad).load("data");
    for (items, expected) in [
        (&[][..], SampleError::Nothing),
        (&["rock", "usb_drive"][..], SampleError::Several),
        (&["data_card"][..], SampleError::WrongItem),
        (&["usb_drive"][..], SampleError::Empty),
    ] {
        let mut w = data.world(NOVICE);
        lay(&mut w, pad, items, None);
        assert_eq!(w.hack_terminal(AT).unwrap(), HackReport::Data(expected));
        assert_eq!(w.items_at(pad).len(), items.len());
        assert_eq!(blocked(&w), Some(LOCKOUT));
        data.reload(NOVICE, &w);
    }
    let data = login(3, &["destroy_data"]).load("no-scanner");
    let report = data.world(NOVICE).hack_terminal(AT).unwrap();
    assert_eq!(report, HackReport::Data(SampleError::NoMachine));
}

/// BN's spin destroys a blood draw kit with blood in a centrifuge within two
/// squares, and says why otherwise. A machine three away is out of reach.
#[test]
fn a_spin_destroys_a_blood_sample() {
    let machine = p(14, 14);
    let scene = login(3, &["destroy_blood"]).mark('c', machine);
    let data = scene.mark('c', p(15, 12)).load("blood");
    for (items, liquid, expected) in [
        (&[][..], None, SampleError::Nothing),
        (
            &["vacutainer", "vacutainer"][..],
            None,
            SampleError::Several,
        ),
        (&["rock"][..], None, SampleError::WrongItem),
        (&["vacutainer"][..], None, SampleError::Empty),
        (
            &["vacutainer"][..],
            Some("water"),
            SampleError::WrongContent,
        ),
        (&["vacutainer"][..], Some("blood"), SampleError::Destroyed),
    ] {
        let mut w = data.world(NOVICE);
        lay(&mut w, machine, items, liquid);
        lay(&mut w, p(15, 12), &["vacutainer"], Some("blood"));
        assert_eq!(w.hack_terminal(AT).unwrap(), HackReport::Blood(expected));
        let w = data.reload(NOVICE, &w);
        assert_eq!(w.items_at(p(15, 12)).len(), 1);
        let gone = expected == SampleError::Destroyed;
        assert_eq!(w.items_at(machine).is_empty(), gone || items.is_empty());
    }
}

/// Acceptance 3: a terminal with a failure that CRT lacks, a login whose only
/// command is missing and a password of a missing command are refused with the
/// reason before anything is paid. One working command keeps the login open.
#[test]
fn what_crt_lacks_is_refused_before_it_costs() {
    for (name, security, options, failures, block) in [
        (
            "amigara",
            3,
            &[("unlock", 0)][..],
            &["pump_explode"][..],
            HackBlock::Failure,
        ),
        (
            "pump",
            3,
            &[("unlock", 0)][..],
            &["alarm", "pump_leak"][..],
            HackBlock::Failure,
        ),
        (
            "idle",
            3,
            &[("elevator_on", 0)][..],
            &["alarm"][..],
            HackBlock::Commands,
        ),
    ] {
        let data = Scene::new(record(security, options, failures)).load(name);
        let mut w = data.world(NOVICE);
        assert_eq!(
            w.terminal(AT).unwrap().login.unwrap().block,
            Some(block),
            "{name}"
        );
        let before = save(&w);
        assert!(w.hack_terminal(AT).is_err());
        assert_eq!(save(&w), before);
    }
    let data = Scene::new(record(
        0,
        &[("unlock", 3), ("elevator_on", 3)],
        &["pump_explode"],
    ))
    .load("closed");
    let mut w = data.world(NOVICE);
    let view = w.terminal(AT).unwrap();
    assert_eq!(
        view.commands[0].hack.unwrap().block,
        Some(HackBlock::Failure)
    );
    assert_eq!(view.commands[1].hack, None);
    let before = save(&w);
    for option in [0, 1] {
        assert!(w.hack_command(AT, option).is_err());
    }
    assert_eq!(save(&w), before);

    let data =
        Scene::new(record(3, &[("unlock", 0), ("elevator_on", 0)], &["alarm"])).load("mixed");
    let row = data.world(NOVICE).terminal(AT).unwrap().login.unwrap();
    assert_eq!((row.block, row.idle), (None, 1));
}

/// An earlier campaign keeps the frame's terminal: no attempt is offered, both
/// calls fail and nothing changes.
#[test]
fn an_earlier_campaign_cannot_hack() {
    let data = Scene::new(record(3, &[("unlock", 2)], &["alarm"])).load("earlier");
    let who = Who {
        wave: Wave::of_release("0.209.0").unwrap(),
        ..NOVICE
    };
    let mut w = data.world(who);
    let before = save(&w);
    assert!(w.terminal(AT).map_or(true, |view| view.login.is_none()));
    assert!(w.hack_terminal(AT).is_err());
    assert!(w.hack_command(AT, 0).is_err());
    assert_eq!(save(&w), before);
}
