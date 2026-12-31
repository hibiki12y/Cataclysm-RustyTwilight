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
        let item = scene.find(id, open == ',').unwrap_or_else(|| {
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
];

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
