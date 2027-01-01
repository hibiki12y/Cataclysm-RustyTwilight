//! The chapters are played here through the commands of a real front end.
use crt_core::Point;
use serde_json::Value;

use crate::{
    client::{tests::Table, Button, Command, Input, Reply},
    controls::Session,
    mission::tutorial::{Chapter, Scene, Spot, CHAPTERS},
    view::{
        screen::plain,
        snapshot::Snapshot,
        tutorial::{GoalPanel, KEYS},
        Language, View,
    },
};

/// A player at a front end, with a folder for the saves.
struct Player {
    game: Box<Session<'static>>,
    table: Table,
}

impl Player {
    fn new(id: &str) -> Self {
        let (data, maps) = crate::client::tests::checkout();
        let chapter = Chapter::find(id).unwrap();
        let game = Box::new(chapter.session(data, maps, Default::default()).unwrap());
        Self {
            table: Table::new(&game),
            game,
        }
    }

    fn send(&mut self, cmd: Command) -> Reply {
        self.table.send(cmd, &mut self.game)
    }

    fn done(&mut self, cmd: Command) {
        let shown = format!("{cmd:?}");
        let reply = self.send(cmd);
        assert!(
            matches!(reply, Reply::Done),
            "{shown}: {reply:?}\n{}",
            self.screen(Language::En)
        );
    }

    fn scene(&self) -> Scene<'_, 'static> {
        Scene::new(&self.game)
    }

    fn screen(&self, language: Language) -> String {
        let view = View {
            language,
            color: false,
        };
        let screen = view.screen(&self.game, 80, 30);
        let lines = [&Some(screen.title), &screen.objective, &screen.notice];
        let mut text: Vec<_> = lines.into_iter().flatten().map(|l| plain(l)).collect();
        text.extend(screen.body.iter().map(|row| plain(&row.line)));
        text.join("\n")
    }

    /// Assert that the goals up to and with this one are done.
    fn met(&self, id: &str) {
        let course = self.game.course.as_ref().unwrap();
        let screen = self.screen(Language::En);
        assert!(
            course.met.contains(id),
            "{id} in {:?}\n{screen}",
            course.met
        );
        // The panel has words for both languages, and every key has a name.
        for language in [Language::Ko, Language::En] {
            let panel = GoalPanel::new(&self.game, language, false).unwrap();
            let advice = panel.advice();
            assert!(
                !advice.contains("press_") && !advice.contains("F1"),
                "{advice}"
            );
            let korean = |c: char| ('가'..='힣').contains(&c);
            assert_eq!(advice.contains(korean), language.korean(), "{advice}");
        }
    }

    // The keyboard of the terminal.

    /// Arrows are `^v<>`, `\u{1b}` is Esc, and a line break is Enter.
    fn keys(&mut self, keys: &str) {
        for key in keys.chars() {
            let key = match key {
                '^' => Input::Up,
                'v' => Input::Down,
                '<' => Input::Left,
                '>' => Input::Right,
                '\u{1b}' => Input::Esc,
                '\n' => Input::Enter,
                other => Input::Char(other),
            };
            self.done(Command::Press { key });
        }
    }

    /// Open a list with a key, go down to an item and press another key.
    fn pick_from_list(&mut self, open: char, id: &str, then: char) {
        self.keys(&open.to_string());
        let scene = self.scene();
        let item = if open == ',' {
            let p = scene.world().player();
            scene
                .world()
                .instances()
                .find(|it| {
                    it.position.is_some_and(|at| {
                        (i32::from(at.x) - i32::from(p.x)).abs() <= 1
                            && (i32::from(at.y) - i32::from(p.y)).abs() <= 1
                    }) && scene.is(it, id)
                })
                .map(|it| it.id)
        } else {
            scene.find(id, false)
        }
        .unwrap_or_else(|| {
            panic!("no {id}\n{}", self.screen(Language::En));
        });
        for _ in 0..40 {
            if self.screen(Language::En).contains(&format!("> #{item} ")) {
                return self.keys(&then.to_string());
            }
            self.keys("v");
        }
        panic!("no row of {id}\n{}", self.screen(Language::En));
    }

    /// Do something to a carried item with the two keys of the key table.
    fn with(&mut self, action: &str, id: &str) {
        let (_, keys) = KEYS.iter().find(|(id, _)| *id == action).unwrap();
        let (list, act) = keys.split_once(' ').unwrap();
        let first = |keys: &str| keys.chars().next().unwrap();
        self.pick_from_list(first(list), id, first(act));
    }

    fn take(&mut self, id: &str) {
        self.pick_from_list(',', id, '\n');
    }

    // The mouse and the action menu of the browser.

    /// Click a square twice and walk until the way ends.
    fn walk(&mut self, to: Spot) {
        for _ in 0..2 {
            self.click(to);
        }
        while self.table.walk.is_some() {
            let _ = self.send(Command::Stride {});
        }
    }

    fn click(&mut self, at: Spot) {
        let Point { x, y } = self.scene().point(at).unwrap();
        let button = Button::Primary;
        let _ = self.send(Command::Click { x, y, button });
    }

    fn menu(&mut self, id: &str) {
        self.done(Command::Action { id: id.into() });
    }

    fn snapshot(&self) -> Value {
        let snapshot = Snapshot::for_web(&self.game, Default::default(), Language::En);
        serde_json::to_value(snapshot).unwrap()
    }

    /// Click the row of an item in the list that is open.
    fn row(&mut self, id: &str) {
        let snapshot = self.snapshot();
        let rows = snapshot["inventory"]["rows"].as_array().unwrap();
        let world = &self.game.mission.world;
        let row = rows.iter().find(|row| {
            let item = row["id"].as_str().unwrap().parse().unwrap();
            self.scene().is(&world.instance(item).unwrap(), id)
        });
        let row = row.unwrap_or_else(|| panic!("no {id} in {rows:?}"));
        self.done(serde_json::from_value(row["pick"].clone()).unwrap());
    }

    /// Click the button of the list that is open, named by its key.
    fn button(&mut self, key: &str) {
        let snapshot = self.snapshot();
        let actions = snapshot["actions"].as_array().unwrap();
        let action = actions.iter().find(|action| action["key"] == key);
        let action = action.unwrap_or_else(|| panic!("no {key} in {actions:?}"));
        self.done(serde_json::from_value(action["pick"].clone()).unwrap());
    }

    /// Click a row of the panel that is open.
    fn option(&mut self, index: usize) {
        let row = &self.snapshot()["list"]["rows"][index];
        self.done(serde_json::from_value(row["command"].clone()).unwrap());
    }

    /// Choose an item from a command of the action menu.
    fn using(&mut self, command: &str, id: &str) {
        self.menu(command);
        self.row(id);
        self.button(".");
    }

    fn grab(&mut self, id: &str) {
        self.menu("pickup_all");
        self.row(id);
        self.button(".");
    }
}

/// Chapter 1 with the keys of the terminal: every goal at its time.
fn door_by_keys(player: &mut Player) {
    player.keys(">v>>>>");
    player.met("leave-room");
    player.keys("`^^");
    player.met("look");
    player.keys("\u{1b}v>vvvov");
    player.met("open");
    player.keys("vv");
    player.met("outside");
    player.keys("c^");
    player.met("shut");
    player.keys("vvvvv");
    player.met("mailbox");
}

fn door_by_mouse(player: &mut Player) {
    player.walk([9, 7, 0]);
    player.walk([12, 8, 0]);
    player.met("leave-room");
    player.done(Command::Panel { id: "look".into() });
    player.click([11, 5, 0]);
    player.met("look");
    player.done(Command::Back {});
    player.walk([12, 11, 0]);
    player.menu("open");
    player.click([12, 12, 0]);
    player.met("open");
    player.walk([12, 13, 0]);
    player.met("outside");
    player.menu("close");
    player.met("shut");
    player.walk([12, 18, 0]);
    player.met("mailbox");
}

fn pack_by_keys(player: &mut Player) {
    for _ in 0..4 {
        player.with("drop", "brick");
    }
    player.met("bricks");
    player.keys("^>");
    player.take("backpack");
    player.with("wear", "backpack");
    player.met("backpack");
    player.take("peacoat");
    player.with("wear", "peacoat");
    player.met("coat");
    player.keys("v>>>>^>");
    player.take("flashlight");
    player.take("can_beans");
    player.met("food");
    player.keys("v<<<<vvvvv");
    player.take("bat");
    player.with("wield", "bat");
    player.met("bat");
    player.keys("vvvv");
    player.met("ready");
}

fn pack_by_mouse(player: &mut Player) {
    player.menu("drop");
    player.row("brick");
    player.button(".");
    player.met("bricks");
    player.walk([9, 6, 0]);
    player.grab("backpack");
    player.using("wear", "backpack");
    player.met("backpack");
    player.grab("peacoat");
    player.using("wear", "peacoat");
    player.met("coat");
    player.walk([11, 7, 0]);
    player.walk([13, 6, 0]);
    player.grab("flashlight");
    player.grab("can_beans");
    player.met("food");
    player.walk([9, 9, 0]);
    player.walk([9, 11, 0]);
    player.using("wield", "bat");
    player.met("bat");
    player.walk([9, 13, 0]);
    player.walk([9, 15, 0]);
    player.met("ready");
}

fn body_by_keys(player: &mut Player) {
    player.keys("<v<");
    player.take("bandages");
    player.with("apply", "bandages");
    player.met("bandage");
    player.take("aspirin");
    player.with("eat", "aspirin");
    player.met("painkiller");
    player.keys(">>>>>");
    player.take("water_clean");
    player.with("eat", "water_clean");
    player.with("eat", "water_clean");
    player.met("drink");
    player.take("can_beans");
    let can = player.scene().find("can_beans", false).unwrap();
    assert_eq!(
        player
            .game
            .mission
            .world
            .item_id(player.game.mission.world.instance(can).unwrap().kind),
        "can_medium"
    );
    player.with("eat", "can_beans");
    assert_eq!(
        player
            .game
            .mission
            .world
            .item_id(player.game.mission.world.instance(can).unwrap().kind),
        "can_medium_unsealed"
    );
    player.met("eat");
    player.keys("<<<^^^>>>>>>^");
    // It is too large for the bag, so the game asks what to do with it.
    player.take("coat_winter");
    player.keys("W");
    player.met("warm");
    player.keys("<~Z8");
    player.met("sleep");
}

fn body_by_mouse(player: &mut Player) {
    player.walk([9, 11, 0]);
    player.grab("bandages");
    player.using("apply", "bandages");
    player.option(0);
    player.met("bandage");
    player.using("eat", "aspirin");
    player.met("painkiller");
    player.walk([14, 11, 0]);
    player.using("eat", "water_clean");
    player.using("eat", "water_clean");
    player.met("drink");
    // Eat the canned beans straight from the table through the eat menu.
    player.using("eat", "can_beans");
    player.met("eat");
    player.walk([12, 8, 0]);
    player.walk([16, 7, 0]);
    player.grab("coat_winter");
    player.button("W");
    player.met("warm");
    player.walk([15, 7, 0]);
    player.menu("sleep");
    for _ in 0..2 {
        player.option(0);
    }
    player.met("sleep");
}

type Play = fn(&mut Player);
const PLAYS: &[(&str, Play, Play)] = &[
    ("door", door_by_keys, door_by_mouse),
    ("pack", pack_by_keys, pack_by_mouse),
    ("body", body_by_keys, body_by_mouse),
    ("fight", fight_by_keys, fight_by_mouse),
    ("trigger", trigger_by_keys, trigger_by_mouse),
    ("dark", dark_by_keys, dark_by_mouse),
    ("craft", craft_by_keys, craft_by_mouse),
    ("drive", drive_by_keys, drive_by_mouse),
    ("alone", alone_by_keys, alone_by_mouse),
];

/// Attack the neighboring square, including a monster that sidestepped diagonally.
fn adjacent_attack(dx: i32, dy: i32) -> Input {
    match (dx, dy) {
        (1, 0) => Input::Right,
        (-1, 0) => Input::Left,
        (0, 1) => Input::Down,
        (0, -1) => Input::Up,
        (1, 1) => Input::Char('3'),
        (1, -1) => Input::Char('9'),
        (-1, 1) => Input::Char('1'),
        (-1, -1) => Input::Char('7'),
        _ => Input::Char('.'),
    }
}

/// Chapter 4: pick up bat, wield, fight zombie across shrubs, recover stamina,
/// retreat into safe room and shut the door.
fn fight_by_keys(player: &mut Player) {
    player.take("bat");
    player.with("wield", "bat");
    player.met("wield");
    // Answer each sighting before advancing to the west side of the shrubs.
    for _ in 0..8 {
        if player.scene().here() == [9, 12, 0] {
            break;
        }
        if player.game.safe_mode_warns() {
            player.menu("ignore_enemy");
        }
        player.keys(">");
    }
    assert_eq!(player.scene().here(), [9, 12, 0]);
    for _ in 0..80 {
        if player.scene().world().survivor_kills() >= 1 {
            break;
        }
        if player.game.safe_mode_warns() {
            player.menu("ignore_enemy");
        }
        let z = player
            .scene()
            .world()
            .monsters()
            .iter()
            .find(|m| m.kind.id() == "mon_zombie");
        if let Some(z) = z {
            let p = player.scene().world().player();
            if (z.position.x as i32 - p.x as i32).abs() <= 1
                && (z.position.y as i32 - p.y as i32).abs() <= 1
            {
                let dx = z.position.x as i32 - p.x as i32;
                let dy = z.position.y as i32 - p.y as i32;
                let key = adjacent_attack(dx, dy);
                player.done(Command::Press { key });
                continue;
            }
        }
        player.keys(".");
    }
    player.met("kill");
    for _ in 0..200 {
        if player.scene().stamina_full() {
            break;
        }
        if player.game.safe_mode_warns() {
            player.menu("ignore_enemy");
        }
        player.keys(".");
    }
    player.met("breathe");
    player.walk([6, 12, 0]);
    player.keys("c>");
    player.met("escape");
}

fn fight_by_mouse(player: &mut Player) {
    player.grab("bat");
    player.using("wield", "bat");
    player.met("wield");
    player.keys(">");
    player.menu("ignore_enemy");
    player.walk([9, 12, 0]);
    for _ in 0..80 {
        if player.scene().world().survivor_kills() >= 1 {
            break;
        }
        if player.game.safe_mode_warns() {
            player.menu("ignore_enemy");
        }
        let z = player
            .scene()
            .world()
            .monsters()
            .iter()
            .find(|m| m.kind.id() == "mon_zombie");
        if let Some(z) = z {
            let p = player.scene().world().player();
            if (z.position.x as i32 - p.x as i32).abs() <= 1
                && (z.position.y as i32 - p.y as i32).abs() <= 1
            {
                player.done(Command::Click {
                    x: z.position.x,
                    y: z.position.y,
                    button: Button::Primary,
                });
                continue;
            }
        }
        player.keys(".");
    }
    player.met("kill");
    for _ in 0..200 {
        if player.scene().stamina_full() {
            break;
        }
        if player.game.safe_mode_warns() {
            player.menu("ignore_enemy");
        }
        player.keys(".");
    }
    player.met("breathe");
    player.walk([6, 12, 0]);
    player.menu("close");
    player.click([7, 12, 0]);
    player.met("escape");
}

/// Helper to pick a pair in the `reload-item` panel (e.g., mag + ammo, or gun + mag).
fn reload_pair(player: &mut Player, target_id: u64, source_id: u64) {
    let panel = "reload-item";
    player.game.open_panel(panel).unwrap();
    player.game.pick(panel, target_id, '.').unwrap();
    let choice = crate::view::panels::current(&player.game, Language::En)
        .unwrap()
        .rows
        .iter()
        .find(|row| {
            row.id == source_id
                || row
                    .cells
                    .iter()
                    .any(|c| c.contains(&format!("#{source_id}")))
        })
        .map(|row| row.id)
        .unwrap_or_else(|| {
            let rows = crate::view::panels::current(&player.game, Language::En)
                .unwrap()
                .rows;
            panic!("source {source_id} not in reload choices for {target_id}: {rows:?}");
        });
    player.game.pick(panel, choice, '.').unwrap();
}

/// Chapter 5: wield pistol, load mag, shoot crawler, throw rock across lane.
fn trigger_by_keys(player: &mut Player) {
    player.with("wield", "glock_19");
    let mag = player.scene().find("glockmag", false).unwrap();
    let ammo = player.scene().find("9mm", false).unwrap();
    let gun = player.scene().find("glock_19", false).unwrap();
    reload_pair(player, mag, ammo);
    reload_pair(player, gun, mag);
    player.game.follow_course();
    player.met("reload");
    for _ in 0..8 {
        if player.scene().shot_hit() {
            break;
        }
        if player.game.mode != crate::controls::Mode::Aim {
            player.keys("*");
        }
        player.keys("c");
    }
    player.met("shoot");
    if player.game.mode == crate::controls::Mode::Aim {
        player.keys("\u{1b}");
    }
    if player.game.safe_mode_warns() {
        player.menu("ignore_enemy");
    }
    player.keys("<^^^^^^^>");
    player.take("rock");
    player.with("throw", "rock");
    player.click([12, 5, 0]);
    player.keys("\n");
    player.met("throw");
}

fn trigger_by_mouse(player: &mut Player) {
    player.using("wield", "glock_19");
    let mag = player.scene().find("glockmag", false).unwrap();
    let ammo = player.scene().find("9mm", false).unwrap();
    let gun = player.scene().find("glock_19", false).unwrap();
    reload_pair(player, mag, ammo);
    reload_pair(player, gun, mag);
    player.game.follow_course();
    player.met("reload");
    for _ in 0..8 {
        if player.scene().shot_hit() {
            break;
        }
        if player.game.mode != crate::controls::Mode::Aim {
            player.keys("*");
        }
        player.keys("c");
    }
    player.met("shoot");
    if player.game.mode == crate::controls::Mode::Aim {
        player.keys("\u{1b}");
    }
    if player.game.safe_mode_warns() {
        player.menu("ignore_enemy");
    }
    player.keys("<^^^^^^^>");
    player.grab("rock");
    player.using("throw", "rock");
    player.click([12, 5, 0]);
    player.keys("\n");
    player.met("throw");
}

/// Chapter 6: turn on flashlight, descend to basement, grab science ID card, climb back up.
fn dark_by_keys(player: &mut Player) {
    // Terminal uses `use-item` (F1 -> Use item) for tools; `; !` only handles consumables.
    player.using("apply", "flashlight");
    player.met("light");
    player.walk([15, 7, 0]);
    player.keys("[");
    player.met("down");
    player.walk([9, 11, -1]);
    player.take("id_science");
    player.met("key");
    player.walk([15, 7, -1]);
    player.keys("]");
    player.met("up");
}

fn dark_by_mouse(player: &mut Player) {
    player.using("apply", "flashlight");
    player.met("light");
    player.walk([15, 7, 0]);
    player.keys("[");
    player.met("down");
    player.walk([9, 11, -1]);
    player.grab("id_science");
    player.met("key");
    player.walk([15, 7, -1]);
    player.keys("]");
    player.met("up");
}

/// Chapter 7: read carpentry mag, disassemble sheet, craft cudgel, board south window.
fn craft_by_keys(player: &mut Player) {
    player.walk([10, 11, 0]);
    player.take("mag_carpentry");
    player.take("sheet");
    player.with("read", "mag_carpentry");
    for _ in 0..4 {
        if player.scene().world().skill("fabrication") >= 1 {
            break;
        }
        player.with("read", "mag_carpentry");
    }
    player.met("read");
    player.pick_from_list(';', "sheet", 'z');
    player.met("disassemble");
    player.walk([14, 11, 0]);
    player.take("pockknife");
    player.take("stick");
    player.keys("+/cudgel\n\n");
    player.met("craft");
    player.walk([13, 9, 0]);
    player.take("hammer");
    player.take("nail");
    player.walk([12, 13, 0]);
    player.keys("|v/constr_window_boarded_curtains\n\n");
    if player.scene().terrain([12, 14, 0]) != Some("t_window_boarded") {
        player.keys("|v");
        player.done(Command::Press {
            key: Input::Char('>'),
        });
    }
    player.met("board");
}

fn craft_by_mouse(player: &mut Player) {
    player.walk([10, 11, 0]);
    player.grab("mag_carpentry");
    player.grab("sheet");
    for _ in 0..4 {
        if player.scene().world().skill("fabrication") >= 1 {
            break;
        }
        player.using("read", "mag_carpentry");
    }
    player.met("read");
    player.using("disassemble", "sheet");
    player.met("disassemble");
    player.walk([14, 11, 0]);
    player.grab("pockknife");
    player.grab("stick");
    player.menu("craft");
    player.keys("/cudgel\n\n");
    player.met("craft");
    player.walk([13, 9, 0]);
    player.grab("hammer");
    player.grab("nail");
    player.walk([12, 13, 0]);
    player.menu("construct");
    player.keys("/constr_window_boarded_curtains\n\n2");
    if player.scene().terrain([12, 14, 0]) != Some("t_window_boarded") {
        player.keys("|v");
        player.done(Command::Press {
            key: Input::Char('>'),
        });
    }
    player.met("board");
}

/// Chapter 8: board car, start engine, drive past x >= 52, stop and step out.
fn drive_by_keys(player: &mut Player) {
    let close_vehicle = |p: &mut Player| {
        if p.game.mode == crate::controls::Mode::Vehicle {
            p.keys("\u{1b}");
        }
    };
    player.walk([10, 12, 0]);
    player.keys("$b");
    close_vehicle(player);
    player.met("board");
    player.keys("$e");
    close_vehicle(player);
    player.met("start");
    for _ in 0..3 {
        player.keys("$w");
        close_vehicle(player);
    }
    for _ in 0..80 {
        if player.scene().here()[0] >= 52 {
            break;
        }
        player.keys(".");
    }
    player.met("reach");
    for _ in 0..30 {
        if player.scene().all_vehicles_stopped() {
            break;
        }
        player.keys("$5");
        close_vehicle(player);
    }
    player.keys("$e");
    close_vehicle(player);
    player.keys("$b");
    close_vehicle(player);
    player.met("park");
}

fn drive_by_mouse(player: &mut Player) {
    player.walk([10, 12, 0]);
    player.menu("control_vehicle");
    assert_eq!(player.game.mode, crate::controls::Mode::Move);
    player.met("board");
    player.met("start");
    for _ in 0..3 {
        player.keys("w");
    }
    for _ in 0..80 {
        if player.scene().here()[0] >= 52 {
            break;
        }
        player.keys(".");
    }
    player.met("reach");
    for _ in 0..30 {
        if player.scene().all_vehicles_stopped() {
            break;
        }
        player.keys("5");
    }
    player.menu("control_vehicle");
    assert_eq!(player.game.panel().unwrap().id, "vehicle-controls");
    player.keys("s");
    if player.scene().world().boarded_vehicle().is_some() {
        player.keys("v");
    }
    player.met("park");
}

/// Chapter 9: no hints, gather 4 supplies and return before nightfall.
fn alone_by_keys(player: &mut Player) {
    let go = |p: &mut Player, to: Spot| {
        for _ in 0..4 {
            if p.scene().here() == to {
                return;
            }
            if p.game.safe_mode_warns() {
                p.menu("ignore_enemy");
            }
            p.walk(to);
        }
        assert_eq!(p.scene().here(), to, "could not reach {to:?}");
    };
    let open = |p: &mut Player, door: Spot| {
        p.menu("open");
        p.click(door);
    };
    go(player, [8, 12, 0]);
    open(player, [8, 11, 0]);
    go(player, [8, 11, 0]);
    player.take("bandages");
    player.met("bandage");
    go(player, [15, 11, 0]);
    open(player, [15, 10, 0]);
    go(player, [15, 10, 0]);
    go(player, [15, 9, 0]);
    player.take("bat");
    player.with("wield", "bat");
    player.met("weapon");
    for _ in 0..80 {
        let Some(z) = player.scene().world().monsters().first() else {
            break;
        };
        let p = player.scene().world().player();
        let dx = i32::from(z.position.x) - i32::from(p.x);
        let dy = i32::from(z.position.y) - i32::from(p.y);
        if dx.abs() <= 1 && dy.abs() <= 1 {
            player.done(Command::Click {
                x: z.position.x,
                y: z.position.y,
                button: Button::Primary,
            });
            continue;
        }
        if player.game.safe_mode_warns() {
            player.menu("ignore_enemy");
        }
        player.keys(".");
    }
    assert!(
        player.scene().world().monsters().is_empty(),
        "zombie should be defeated before looting"
    );
    go(player, [15, 4, 0]);
    player.take("can_beans");
    player.met("food");
    go(player, [12, 5, 0]);
    open(player, [11, 5, 0]);
    go(player, [11, 5, 0]);
    go(player, [6, 6, 0]);
    player.take("flashlight");
    player.met("light");
    go(player, [11, 5, 0]);
    go(player, [12, 5, 0]);
    go(player, [15, 10, 0]);
    player.walk([12, 20, 0]);
    player.met("return");
}

fn alone_by_mouse(player: &mut Player) {
    let go = |p: &mut Player, to: Spot| {
        for _ in 0..4 {
            if p.scene().here() == to {
                return;
            }
            if p.game.safe_mode_warns() {
                p.menu("ignore_enemy");
            }
            p.walk(to);
        }
        assert_eq!(p.scene().here(), to, "could not reach {to:?}");
    };
    let open = |p: &mut Player, door: Spot| {
        p.menu("open");
        p.click(door);
    };
    go(player, [8, 12, 0]);
    open(player, [8, 11, 0]);
    go(player, [8, 11, 0]);
    player.grab("bandages");
    player.met("bandage");
    go(player, [15, 11, 0]);
    open(player, [15, 10, 0]);
    go(player, [15, 10, 0]);
    go(player, [15, 9, 0]);
    player.grab("bat");
    player.using("wield", "bat");
    player.met("weapon");
    for _ in 0..80 {
        let Some(z) = player.scene().world().monsters().first() else {
            break;
        };
        let p = player.scene().world().player();
        let dx = i32::from(z.position.x) - i32::from(p.x);
        let dy = i32::from(z.position.y) - i32::from(p.y);
        if dx.abs() <= 1 && dy.abs() <= 1 {
            player.done(Command::Click {
                x: z.position.x,
                y: z.position.y,
                button: Button::Primary,
            });
            continue;
        }
        if player.game.safe_mode_warns() {
            player.menu("ignore_enemy");
        }
        player.keys(".");
    }
    assert!(player.scene().world().monsters().is_empty());
    go(player, [15, 4, 0]);
    player.grab("can_beans");
    player.met("food");
    go(player, [12, 5, 0]);
    open(player, [11, 5, 0]);
    go(player, [11, 5, 0]);
    go(player, [6, 6, 0]);
    player.grab("flashlight");
    player.met("light");
    go(player, [11, 5, 0]);
    go(player, [12, 5, 0]);
    go(player, [15, 10, 0]);
    player.walk([12, 20, 0]);
    player.met("return");
}

/// What: chapter 9 (`alone`) fails with a localized nightfall message once
/// three game hours (17:00 -> 20:00) elapse without returning. Why: players
/// must feel the dusk deadline and be offered an immediate lossless restart.
/// How: start `alone`, advance the world clock past 3 hours, and check `course_lost`.
#[test]
fn alone_fails_when_night_falls() {
    let mut player = Player::new("alone");
    assert!(player.game.course_lost().is_none());
    player
        .game
        .mission
        .world
        .advance_time(3 * 3600 * 100)
        .unwrap();
    let msg = player.game.course_lost().unwrap_or_else(|| {
        panic!(
            "nightfall must fail alone (elapsed={} hp={})",
            player.game.mission.world.elapsed_moves(),
            player.game.mission.world.hp()
        )
    });
    assert!(msg[0].contains("해가 졌습니다"));
    assert!(msg[1].contains("Night fell"));
}

/// What: every chapter can be played to its end with the keyboard, and Enter
/// leads on (next chapter for earlier chapters, character creation for the
/// last chapter). Why: a goal that nobody can reach locks a beginner in. How:
/// send the keys of a terminal and read the goals after each step, in Korean
/// and in English.
#[test]
fn every_chapter_ends_with_the_keyboard() {
    for (i, (id, play, _)) in PLAYS.iter().enumerate() {
        assert_eq!(CHAPTERS[i].id, *id, "a chapter without a test");
        let mut player = Player::new(id);
        play(&mut player);
        assert!(player.game.course.as_ref().unwrap().finished(), "{id}");
        assert_eq!(player.game.panel().unwrap().id, "tutorial");
        let reply = player.send(Command::Press { key: Input::Enter });
        let course = player.game.course.as_ref().unwrap();
        assert!(course.done.contains(*id));
        if i + 1 < CHAPTERS.len() {
            assert!(matches!(reply, Reply::Done), "{id}: {reply:?}");
            assert_eq!(course.chapter, CHAPTERS[i + 1].id);
        } else {
            assert!(matches!(reply, Reply::Quit), "{id}: {reply:?}");
            assert_eq!(course.wish, Some(crate::mission::tutorial::Wish::Create));
        }
    }
    assert_eq!(PLAYS.len(), CHAPTERS.len());
}

/// What: the same without a keyboard. Why: a phone has none. How: click
/// squares, rows and buttons, which send what the browser would send.
#[test]
fn every_goal_can_be_done_with_the_mouse_and_the_menu() {
    for (id, _, play) in PLAYS {
        let mut player = Player::new(id);
        play(&mut player);
        assert!(player.game.course.as_ref().unwrap().finished(), "{id}");
    }
}

/// What: every chapter in `CHAPTERS` builds cleanly with fixed seed, has valid
/// KO and EN goal texts/hints with no unresolved `<press_...>` or `F1` keys,
/// and prepares expected starting entities (monsters, charged flashlight,
/// empty gun/mag, fueled car). Why: catch bad mapgen IDs, missing items, or
/// broken key tokens immediately. How: open each chapter, inspect `GoalPanel`
/// in both languages at every hint level, and assert chapter-specific setups.
#[test]
fn every_chapter_loads_with_valid_ko_and_en_texts() {
    for chapter in CHAPTERS {
        let player = Player::new(chapter.id);
        let world = &player.game.mission.world;
        for language in [Language::Ko, Language::En] {
            let panel = GoalPanel::new(&player.game, language, false).unwrap();
            assert!(!panel.title.is_empty(), "{}", chapter.id);
            let advice = panel.advice();
            assert!(
                !advice.contains("press_") && !advice.contains("F1"),
                "{}: {advice}",
                chapter.id
            );
            for hint in &panel.hints {
                let rendered = crate::view::tutorial::keyed(hint);
                assert!(
                    !rendered.contains("press_") && !rendered.contains("F1"),
                    "{}: {rendered}",
                    chapter.id
                );
            }
            if chapter.id == "alone" {
                assert!(panel.hints.is_empty(), "alone chapter must omit hints");
            }
        }
        match chapter.id {
            "fight" => assert_eq!(world.monsters().len(), 2, "fight needs zombie + hulk"),
            "trigger" => {
                assert_eq!(world.monsters().len(), 1, "trigger needs target");
                assert!(player.scene().carried("glock_19") > 0);
                assert!(player.scene().carried("glockmag") > 0);
                assert!(player.scene().carried("9mm") > 0);
            }
            "dark" => {
                assert!(player.scene().carried("flashlight") > 0);
                assert!(
                    world.ambient_light() <= 2,
                    "dark chapter must start at night"
                );
            }
            "drive" => {
                let veh = world.vehicles().next().expect("drive needs a car");
                assert_eq!(veh.facing, crt_core::Direction::East);
                assert!(!veh.engine_on);
            }
            _ => {}
        }
    }
}

/// What: swallowing aspirin completes `body:painkiller` immediately even when
/// no 42-second `pkill1` tick falls on that action. Why: a player who takes an
/// extra step before swallowing aspirin previously waited up to 41 turns after
/// `"You take some aspirin."` before the goal ticked complete. How: take an
/// extra orthogonal step to `(9,12)` before picking up and eating aspirin, then
/// assert `pkill1` is active and `painkiller` is already marked done even if
/// `effect_symptoms.painkiller` is still `0`.
#[test]
fn taking_aspirin_completes_painkiller_goal_between_ticks() {
    let mut player = Player::new("body");
    player.keys("<<vv");
    player.take("bandages");
    player.with("apply", "bandages");
    player.met("bandage");
    player.take("aspirin");
    player.with("eat", "aspirin");
    assert!(player.scene().world().native_modifier_active("pkill1"));
    player.met("painkiller");
}

/// What: terminal tutorial screens show goal instructions and due hints in
/// 80x24 without overflowing the terminal height. Why: `screen.notice` is
/// always occupied by the vitals/weather header row, so the old `is_none()`
/// check never rendered `GoalPanel::advice()`. How: render `View::frame` for
/// `door` in both KO and EN initially and after 15 waits, asserting the
/// rendered text includes `advice()` (fitted to 78 cols) in at most 24 lines.
#[test]
fn terminal_tutorial_displays_goal_advice_and_due_hints_within_80x24() {
    let mut player = Player::new("door");
    for language in [Language::Ko, Language::En] {
        let view = View {
            language,
            color: false,
        };
        let panel = GoalPanel::new(&player.game, language, false).unwrap();
        let prefix: String = panel.advice().replace('\n', " ").chars().take(12).collect();
        let frame = view.frame(&player.game, 80, 24);
        assert!(frame.lines().count() <= 24, "{frame}");
        assert!(frame.contains(&prefix), "missing {prefix:?} in:\n{frame}");
    }
    player.keys("555555555555555");
    for language in [Language::Ko, Language::En] {
        let view = View {
            language,
            color: false,
        };
        let panel = GoalPanel::new(&player.game, language, false).unwrap();
        assert_eq!(panel.level, 1);
        let prefix: String = panel.advice().replace('\n', " ").chars().take(12).collect();
        let frame = view.frame(&player.game, 80, 24);
        assert!(frame.lines().count() <= 24, "{frame}");
        assert!(
            frame.contains(&prefix),
            "missing hint {prefix:?} in:\n{frame}"
        );
    }
}

/// What: tutorial Ch 8 (`drive`, `reach`) teaches direct live-map driving with
/// diagonals, coasting (`<press_pause>` / `5`), and handbrake (`Space`), and
/// the legacy `$` console action bar still labels `b` as Exit/하차 once seated.
/// Why: players no longer need to re-open `$` on every turn, while legacy `$`
/// stays intact for existing replays and cargo/tank/cable management.
/// How: board the car via `control_vehicle`, inspect `GoalPanel::text` in KO/EN
/// for coast/handbrake/diagonal guidance, then open legacy `$` to verify `b`.
#[test]
fn drive_chapter_explains_coasting_and_labels_exit_when_seated() {
    let mut player = Player::new("drive");
    player.walk([10, 12, 0]);
    player.menu("control_vehicle");
    player.met("board");
    player.met("start");
    for language in [Language::Ko, Language::En] {
        let panel = GoalPanel::new(&player.game, language, false).unwrap();
        assert!(panel.text.contains("<press_pause>"), "{}", panel.text);
        assert!(panel.text.contains("Space"), "{}", panel.text);
        assert!(panel.text.contains("7/9/1/3"), "{}", panel.text);
        assert!(
            panel
                .text
                .contains(language.text("목표 속도", "target speed")),
            "{}",
            panel.text
        );
    }
    player.keys("$");
    for (language, expected) in [(Language::Ko, "하차"), (Language::En, "Exit")] {
        let (_, actions) = language.actions(&player.game);
        let label = actions
            .iter()
            .find(|(key, _)| *key == 'b')
            .expect("b action")
            .1;
        assert_eq!(label, expected);
    }
}

/// What: walking on foot to the mailbox in Ch 8 (`drive`) leaves `reach` and
/// `park` open while the car sits at the start, and driving the car to
/// `x >= 52` before braking, turning off the engine, and exiting completes the
/// chapter. Why: checking `here()[0]` previously credited both goals on foot
/// (#305). How: board, start, shut off, exit at `[10, 12]`, walk to `[52, 10]`,
/// assert both goals stay open, then return and drive the car through the goal.
#[test]
fn drive_walking_to_mailbox_leaves_reach_and_park_open() {
    let mut player = Player::new("drive");
    let close_vehicle = |p: &mut Player| {
        if p.game.mode == crate::controls::Mode::Vehicle {
            p.keys("\u{1b}");
        }
    };
    player.keys("vvv$b");
    close_vehicle(&mut player);
    player.met("board");
    player.keys("$e");
    close_vehicle(&mut player);
    player.met("start");
    player.keys("$e");
    close_vehicle(&mut player);
    player.keys("$b");
    close_vehicle(&mut player);
    assert_eq!(player.scene().here()[0], 10);
    for _ in 0..42 {
        player.keys(">");
    }
    assert_eq!(player.scene().here()[0], 52);
    assert_eq!(player.scene().here()[1], 10);
    assert!(player.scene().world().boarded_vehicle().is_none());
    let car_spot = player
        .scene()
        .spot(player.scene().world().vehicles().next().unwrap().origin);
    assert_eq!(car_spot, Some([10, 12, 0]));
    let course = player.game.course.as_ref().unwrap();
    assert!(!course.met.contains("reach"));
    assert!(!course.met.contains("park"));
    assert!(!course.done.contains("drive"));

    player.walk([10, 12, 0]);
    player.keys("$b");
    close_vehicle(&mut player);
    player.keys("$e");
    close_vehicle(&mut player);
    for _ in 0..3 {
        player.keys("$w");
        close_vehicle(&mut player);
    }
    for _ in 0..80 {
        if player.scene().boarded_vehicle_beyond(52) {
            break;
        }
        player.keys(".");
    }
    player.met("reach");
    assert!(!player.game.course.as_ref().unwrap().met.contains("park"));
    for _ in 0..30 {
        if player.scene().all_vehicles_stopped() {
            break;
        }
        player.keys("$5");
        close_vehicle(&mut player);
    }
    player.keys("$e");
    close_vehicle(&mut player);
    player.keys("$b");
    close_vehicle(&mut player);
    player.met("park");
    assert!(player.game.course.as_ref().unwrap().done.contains("drive"));
}

/// What: Ch 5 (`trigger`) rejects a melee hit on the target zombie and a rock
/// dropped underfoot at `x = 9`, requiring an actual firearm hit for `shoot`
/// and a thrown rock landing at `x >= 9` for `throw`. Why: injury/kill and
/// ground-position checks previously let melee and dropping finish the lesson
/// (#316). How: reload the Glock, punch the crawler in melee (and verify even a
/// subsequent missed shot leaves `shoot` open), then shoot until a real hit,
/// drop a rock at `[9, 5]`, verify `throw` stays open, and throw past the pits.
#[test]
fn trigger_rejects_melee_hit_and_dropped_rock() {
    let mut player = Player::new("trigger");
    player.with("wield", "glock_19");
    let mag = player.scene().find("glockmag", false).unwrap();
    let ammo = player.scene().find("9mm", false).unwrap();
    let gun = player.scene().find("glock_19", false).unwrap();
    reload_pair(&mut player, mag, ammo);
    reload_pair(&mut player, gun, mag);
    player.game.follow_course();
    player.met("reload");
    if player.game.safe_mode_warns() {
        player.menu("ignore_enemy");
    }
    let crawler_before = player.scene().world().monsters()[0].hp;
    let mut melee_hit = false;
    for _ in 0..20 {
        if player.game.safe_mode_warns() {
            player.menu("ignore_enemy");
        }
        let p = player.scene().world().player();
        let z = player.scene().world().monsters()[0].position;
        let dx = i32::from(z.x) - i32::from(p.x);
        let dy = i32::from(z.y) - i32::from(p.y);
        let key = if dx.abs() <= 1 && dy.abs() <= 1 {
            adjacent_attack(dx, dy)
        } else if dx > 0 {
            Input::Right
        } else if dx < 0 {
            Input::Left
        } else if dy > 0 {
            Input::Down
        } else {
            Input::Up
        };
        player.done(Command::Press { key });
        if player.scene().world().monsters()[0].hp < crawler_before {
            melee_hit = true;
            break;
        }
    }
    assert!(
        melee_hit,
        "melee should hit crawler (p={:?}, z={:?}, hp={}/{}, warn={}, combat={:?})",
        player.scene().world().player(),
        player.scene().world().monsters()[0].position,
        player.scene().world().monsters()[0].hp,
        crawler_before,
        player.game.safe_mode_warns(),
        player.scene().world().combat_report()
    );
    assert!(player.scene().world().ranged_report().is_none());
    assert!(!player.game.course.as_ref().unwrap().met.contains("shoot"));
    assert_eq!(player.scene().loaded_rounds(), 15);

    for _ in 0..8 {
        if player.game.course.as_ref().unwrap().met.contains("shoot") {
            break;
        }
        if player.game.mode != crate::controls::Mode::Aim {
            player.keys("*");
        }
        player.keys("c");
        if !player.scene().shot_hit() {
            assert!(
                !player.game.course.as_ref().unwrap().met.contains("shoot"),
                "a missed shot after melee damage must not complete shoot"
            );
        }
    }
    player.met("shoot");
    if player.game.mode == crate::controls::Mode::Aim {
        player.keys("\u{1b}");
    }
    if player.game.safe_mode_warns() {
        player.menu("ignore_enemy");
    }

    let go = |p: &mut Player, to: Spot| {
        for _ in 0..6 {
            if p.scene().here() == to {
                return;
            }
            if p.game.safe_mode_warns() {
                p.menu("ignore_enemy");
            }
            p.walk(to);
        }
        assert_eq!(p.scene().here(), to, "could not reach {to:?}");
    };
    go(&mut player, [4, 12, 0]);
    go(&mut player, [4, 8, 0]);
    go(&mut player, [5, 5, 0]);
    player.take("rock");
    go(&mut player, [5, 4, 0]);
    go(&mut player, [9, 4, 0]);
    go(&mut player, [9, 5, 0]);
    player.with("drop", "rock");
    assert!(!player.game.course.as_ref().unwrap().met.contains("throw"));
    assert!(!player
        .game
        .course
        .as_ref()
        .unwrap()
        .done
        .contains("trigger"));

    player.take("rock");
    player.with("throw", "rock");
    player.click([12, 5, 0]);
    player.keys("\n");
    player.met("throw");
    assert!(player
        .game
        .course
        .as_ref()
        .unwrap()
        .done
        .contains("trigger"));
}

/// What: Ch 6 (`dark`) terminal advice and hint 2 tell the player to press `^`
/// (not `; !`) to turn on the flashlight, and following `^` switches on the
/// light and advances goal 1 -> 2 in both EN and KO; web keeps `<press_apply>`.
/// Why: `; !` is the eat command and fails on the flashlight (#317). How: wait
/// 30 turns to reach hint 2, inspect `GoalPanel::new` for terminal and web in
/// KO and EN, send `Input::Char('^')`, and verify `body` still maps `apply`
/// to `; !`.
#[test]
fn dark_terminal_hint_teaches_caret_and_turns_on_flashlight() {
    for language in [Language::En, Language::Ko] {
        let mut player = Player::new("dark");
        for wait in 0..=30 {
            let terminal = GoalPanel::new(&player.game, language, false).unwrap();
            let advice = terminal.advice();
            if terminal.level != 1 {
                assert!(advice.contains('^'), "wait {wait} {language:?}: {advice}");
            }
            assert!(
                !advice.contains("; !") && !advice.contains("press_") && !advice.contains("F1"),
                "wait {wait} {language:?}: {advice}"
            );
            let web = GoalPanel::new(&player.game, language, true).unwrap();
            assert_eq!(web.action, Some("apply"));
            let web_text = if wait == 30 { &web.hints[1] } else { &web.text };
            assert!(web_text.contains("<press_apply>"), "{web_text}");
            if wait == 30 {
                assert_eq!(terminal.level, 2);
                break;
            }
            player.keys(".");
        }
        assert!(!player.scene().world().carries_light());
        player.done(Command::Press {
            key: Input::Char('^'),
        });
        assert!(player.scene().world().carries_light());
        player.met("light");
        let after = GoalPanel::new(&player.game, language, false).unwrap();
        assert_eq!(after.goals[1].id, "down");
        assert!(after.goals[1].now);
        assert!(after.headline().contains("[2/4]"), "{}", after.headline());
    }
    let body = Player::new("body");
    for language in [Language::En, Language::Ko] {
        let advice = GoalPanel::new(&body.game, language, false)
            .unwrap()
            .advice();
        assert!(advice.contains("; !"), "{language:?}: {advice}");
    }
}
