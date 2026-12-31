//! Two lists that exist only in the tests. They are written like any other
//! list: one definition here and one entry in `PANELS`. Everything below
//! reaches them through the commands and the data that both clients use.
use anyhow::{bail, ensure};
use crt_core::{Action, Direction, FieldKind, ItemInstance, Outcome, Survivor, Wave};
use serde_json::{json, Value};
use unicode_width::UnicodeWidthStr;

use super::*;
use crate::{
    checkpoint,
    client::{
        status::Status,
        tests::{assert_same, checkout, encode, Table},
        Button, Command, Input, Refused, Reply,
    },
    messages::Message,
    mission::{CampaignRules, Phase, Start},
    view::{
        marks::{Mark, Shape, Tone},
        panels::{rows, EditView, PanelRow},
        screen::plain,
        snapshot::Snapshot,
        View,
    },
};

const ID: &str = "test-list";
/// Text with every letter that is a command elsewhere.
const WORDS: &str = "온별 qpr ./ {QPR}";

/// The carried items by their physical id. Worn ones cannot be chosen.
pub(crate) const SAMPLE: PanelDef = PanelDef {
    id: ID,
    key: None,
    label: ("시험 목록", "Test list"),
    available: |game| !game.mission.phase.finished(),
    open: |_| Step::Free,
    content: sample,
    choose,
};

/// The same list for campaigns that started with the rules of 0.208.0.
pub(crate) const WAVE: PanelDef = PanelDef {
    id: "test-wave",
    key: Some('§'),
    label: ("새 규칙 목록", "New rules list"),
    available: |game| game.mission.world.in_wave(1),
    open: |game| Step::Square {
        from: game.mission.world.player(),
    },
    ..SAMPLE
};

fn carried<'a>(game: &'a Session) -> impl Iterator<Item = ItemInstance> + 'a {
    let items = game.mission.world.instances();
    items.filter(|item| item.position.is_none())
}

fn sample(game: &Session, _: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let mut list = ListPanel::new(ID, tr("시험 목록", "Test list"));
    if game.panel().is_some_and(|menu| menu.id == WAVE.id) {
        list.id = WAVE.id;
    }
    list.rows = carried(game)
        .map(|item| {
            let name = game.mission.world.item_id(item.kind).to_owned();
            let mut row = PanelRow::new(item.id, [name, format!("×{}", item.count)]);
            row.enabled = !item.equipped;
            row.detail = if item.equipped {
                tr("입고 있습니다.", "Worn.").into()
            } else {
                tr("가방에 있습니다.", "In the bag.").into()
            };
            row
        })
        .collect();
    for (key, label) in [
        ('.', tr("살피기", "Look")),
        ('d', tr("버리기", "Drop")),
        ('e', tr("기다리기", "Wait")),
        ('t', tr("알림", "Tell")),
        ('g', tr("연기", "Smoke")),
        ('n', tr("메모", "Note")),
        ('m', tr("칸 표시", "Mark a square")),
        ('a', tr("구역 표시", "Mark an area")),
        ('f', tr("실패", "Fail")),
        ('x', tr("닫기", "Close")),
    ] {
        list.action(key, label);
    }
    // On the start map a resident of the shelter stands in the east.
    let at = game.mission.world.player();
    list.marks = [Direction::East, Direction::South]
        .into_iter()
        .filter_map(|dir| at.neighbor(dir))
        .map(|at| Mark {
            at,
            shape: Shape::Dot { size: 6 },
            tone: Tone::Good,
            glyph: None,
        })
        .collect();
    list
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    let at = game.mission.world.player();
    let item = carried(game).find(|item| item.id == row);
    let mut wait = |ko: &str, en: &str| {
        game.mission.apply(Action::Wait);
        game.tell(Message::new(Tone::Good, ko, en));
        Ok(Step::Changed)
    };
    match deed {
        Deed::Act('.') => Ok(Step::Free),
        Deed::Act('x') => Ok(Step::Close),
        Deed::Act('d') => {
            let item = item.context("no such item")?;
            ensure!(!item.equipped, "take it off first");
            game.mission.apply(Action::Drop {
                id: row,
                count: 1,
                position: at,
            });
            let dropped = matches!(game.mission.last, Some((Outcome::Dropped(_), _)));
            ensure!(dropped, "cannot drop it here");
            Ok(Step::Changed)
        }
        Deed::Act('e') => wait("기다렸습니다.", "You wait."),
        // Two changes that take no time, with and without a report.
        Deed::Act('t') => {
            game.tell(Message::new(Tone::Good, "알렸습니다.", "Told."));
            Ok(Step::Changed)
        }
        Deed::Act('g') => {
            game.mission.world.add_field(at, FieldKind::Smoke, 1)?;
            Ok(Step::Changed)
        }
        Deed::Act('n') => Ok(Step::Text {
            field: "note",
            label: ("메모", "Note"),
            text: String::new(),
            limit: 60,
        }),
        Deed::Act('m') => Ok(Step::Square { from: at }),
        Deed::Act('a') => Ok(Step::Area { from: at }),
        Deed::Text { field, text } if field == "note" => {
            ensure!(!text.is_empty() && text.len() <= 60, "write something");
            wait(&format!("메모: {text}"), &format!("Note: {text}"))
        }
        Deed::Square(p) => {
            let text = format!("[{},{}]", p.x, p.y);
            wait(&text, &text)
        }
        Deed::Area(a, b) => {
            let text = format!("[{},{}]-[{},{}]", a.x, a.y, b.x, b.y);
            wait(&text, &text)
        }
        // The worst refusal: time has passed and the old reports are gone.
        Deed::Act('f') => {
            wait("실패", "Failed")?;
            bail!("this action always fails")
        }
        _ => bail!("no such action"),
    }
}

/// A survivor with a pistol, its ammunition and more in the bag.
pub(crate) fn stocked(rules: CampaignRules) -> Session<'static> {
    let (data, maps) = checkout();
    let start = Start {
        campaign: true,
        campaign_rules: rules,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ranged_kit: Some("glock_19"),
        ..Default::default()
    };
    Session::new(start.build(data, Some(maps)).unwrap())
}

pub(crate) fn game() -> Session<'static> {
    stocked(CampaignRules::default())
}

fn open(id: &str) -> Command {
    Command::Panel { id: id.into() }
}

fn act(row: u64, action: char) -> Command {
    Command::Choose {
        panel: ID.into(),
        row,
        action,
    }
}

fn snapshot(game: &Session) -> Value {
    serde_json::to_value(Snapshot::new(game, Status::default(), Language::Ko)).unwrap()
}

/// Rows of the open list that can act, from top to bottom.
fn free_rows(game: &Session) -> Vec<u64> {
    let list = data::current(game, Language::Ko).unwrap();
    let rows = list.rows.iter().filter(|row| row.enabled);
    rows.map(|row| row.id).collect()
}

pub(crate) fn reload(game: &Session) -> Session<'static> {
    let (data, maps) = checkout();
    checkpoint::decode_with_maps(&encode(game), data, maps).unwrap()
}

pub(crate) fn replayed(game: &Session<'static>) -> Session<'static> {
    let mut copy = Session::new(game.initial.clone());
    copy.replay(game.commands()).unwrap();
    copy
}

/// All frames in both languages at both supported sizes, which must fit.
pub(crate) fn frames(game: &Session) -> Vec<String> {
    let mut all = Vec::new();
    for language in [Language::Ko, Language::En] {
        for (cols, rows) in [(56, 21), (80, 24)] {
            let view = View {
                language,
                color: false,
            };
            let frame = view.frame(game, cols, rows);
            assert!(frame.lines().count() <= usize::from(rows), "{frame}");
            for line in frame.lines() {
                assert!(line.width() <= usize::from(cols), "{line:?}\n{frame}");
            }
            all.push(frame);
        }
    }
    all
}

/// Two lists of the game with one id or one key would hide each other. Only
/// the five reserved keys are free on the map: on a fresh map each of them
/// must still be refused, so none of them can take over an older command.
#[test]
fn lists_have_unique_ids_and_free_keys() {
    let reserved = ['\'', '`', '\\', '(', ')'];
    for (i, def) in PANELS.iter().enumerate() {
        assert!(plain_name(def.id), "{}", def.id);
        assert!(def.key.map_or(true, |key| {
            reserved.contains(&key) || (def.id == WAVE.id && key == '§')
        }));
        for other in &PANELS[i + 1..] {
            assert_ne!(def.id, other.id);
            assert!(def.key.is_none() || def.key != other.key, "{}", def.id);
        }
    }
    for key in reserved.into_iter().filter(|&key| bound_to(key).is_none()) {
        let mut game = game();
        let before = encode(&game);
        assert!(game.key(key).is_err(), "{key:?} already has a meaning");
        assert!(encode(&game) == before);
    }
}

/// The list without a key is offered by F1, by a sidebar button and by its
/// id. All three send the same command. The other list opens by its key.
/// Opening and closing costs no time and leaves no trace in the save.
#[test]
fn one_entry_opens_a_list_in_every_client() {
    let mut game = game();
    let mut table = Table::new(&game);
    let before = encode(&game);
    for language in [Language::Ko, Language::En] {
        let choices = language.choices(&game);
        let label = language.text("시험 목록", "Test list");
        let item = choices.iter().find(|item| item.label == label).unwrap();
        assert_eq!((item.key, &item.pick), (None, &open(ID)));
        assert_eq!(
            Snapshot::new(&game, Status::default(), language).actions,
            choices
        );
    }
    table.done(open(ID), &mut game);
    assert_eq!(game.panel().unwrap().id, ID);
    for (frame, title) in frames(&game).iter().zip(["시험", "시험", "Test", "Test"]) {
        assert!(frame.contains(title), "{frame}");
    }
    table.press(Input::Esc, &mut game);
    assert_eq!(game.mode, Mode::Move);
    table.press(Input::Char('§'), &mut game);
    assert_eq!(game.panel().unwrap().id, WAVE.id);
    assert!(game.map_cursor().is_some());
    table.press(Input::Esc, &mut game);
    assert!(game.map_cursor().is_none() && game.mode == Mode::Panel);
    table.press(Input::Esc, &mut game);
    assert!(encode(&game) == before);
    assert_eq!((game.commands(), game.action_number()), ("", 0));
}

/// Choose the second free row by arrow keys in one game and by a click on
/// its text row in the other. Both must drop the same physical item, and a
/// click on the chosen row does what Enter does.
#[test]
fn a_click_and_a_key_choose_the_same_item() {
    let mut typed = game();
    let mut clicked = game();
    let mut table = Table::new(&typed);
    for game in [&mut typed, &mut clicked] {
        table.done(open(ID), game);
    }
    let row = free_rows(&typed)[1];
    while data::selected(&typed) != Some(row) {
        table.press(Input::Down, &mut typed);
    }
    table.press(Input::Char('D'), &mut typed);

    let view = View {
        language: Language::En,
        color: false,
    };
    let pick = |game: &Session, row: u64| {
        let screen = view.screen(game, 80, 24);
        let picks = screen.body.iter().filter_map(|row| row.pick.clone());
        let wanted = |cmd: &Command| matches!(cmd, Command::Choose { row: r, .. } if *r == row);
        picks.into_iter().find(wanted).unwrap()
    };
    assert_eq!(pick(&clicked, row), act(row, SELECT));
    table.done(pick(&clicked, row), &mut clicked);
    assert_eq!(pick(&clicked, row), act(row, '.'));
    table.done(pick(&clicked, row), &mut clicked);
    assert_eq!(clicked.commands(), "");
    table.done(act(row, 'd'), &mut clicked);
    assert_eq!(typed.commands(), format!("{{{ID}:{row}:d}}"));
    assert_same(&typed, &clicked, "row");
    let world = &typed.mission.world;
    assert_eq!(world.instance(row).unwrap().position, Some(world.player()));
    assert!(typed.panel().is_some(), "the list stays open");
}

/// Type a Korean text with command letters, braces and spaces. Save and load
/// in the middle and at the end, replay the history from the start, and paste
/// the text at once. All games must have the same bytes. A text that the list
/// refuses keeps the editor open, and Esc throws the text away.
#[test]
fn any_letter_is_text_while_a_text_is_open() {
    let mut typed = game();
    let mut pasted = game();
    let mut table = Table::new(&typed);
    for game in [&mut typed, &mut pasted] {
        table.done(open(ID), game);
        let row = free_rows(game)[0];
        table.done(act(row, 'n'), game);
    }
    let fresh = encode(&typed);
    let empty = Command::Press { key: Input::Enter };
    table.refused(empty, &mut typed, Refused::NotNow);
    assert!(encode(&typed) == fresh, "a refused text stays open");
    for ch in WORDS.chars() {
        table.press(Input::Char(ch), &mut typed);
        let copy = reload(&typed);
        assert_same(&typed, &copy, ch);
        assert_eq!(frames(&typed), frames(&copy));
        typed = copy;
    }
    table.press(Input::Char('x'), &mut typed);
    table.press(Input::Backspace, &mut typed);
    assert_eq!(typed.text_field().unwrap().text, WORDS);
    assert_eq!(typed.commands(), "");
    assert!(frames(&typed).iter().all(|frame| frame.contains(WORDS)));
    table.done(Command::Text { text: WORDS.into() }, &mut pasted);
    for game in [&mut typed, &mut pasted] {
        table.press(Input::Enter, game);
        assert!(game.text_field().is_none());
        assert!(frames(game).iter().all(|frame| frame.contains(WORDS)));
    }
    assert_same(&typed, &pasted, "pasted");
    let (record, rest) = record::read(typed.commands()).unwrap();
    assert!(rest.is_empty() && !typed.commands().contains(' '));
    let text = Deed::Text {
        field: "note".into(),
        text: WORDS.into(),
    };
    assert_eq!(record.deed, text);

    let loaded = reload(&typed);
    assert_same(&typed, &loaded, "loaded");
    assert_eq!(frames(&typed), frames(&loaded));
    table.done(Command::Back {}, &mut typed);
    assert_same(&typed, &replayed(&typed), "replayed");

    table.done(open(ID), &mut typed);
    let row = free_rows(&typed)[0];
    let number = typed.action_number();
    table.done(act(row, 'n'), &mut typed);
    table.type_keys("qp", &mut typed);
    table.press(Input::Esc, &mut typed);
    assert!(typed.text_field().is_none() && typed.panel().is_some());
    assert_eq!(typed.action_number(), number);

    // Row 0 is the whole list. Its text must not go to the chosen row.
    assert_eq!(typed.panel().unwrap().row, Some(row));
    table.done(act(0, 'n'), &mut typed);
    table.type_keys("new", &mut typed);
    table.press(Input::Enter, &mut typed);
    assert!(typed
        .commands()
        .ends_with(&format!("{{{ID}:0:note=6e6577}}")));
}

/// A replay file may also hold the plain keys of a list. Its text field must
/// then take spaces and braces, and Enter must reach it as a line end.
#[test]
fn a_replay_types_into_an_open_text() {
    let mut recorded = game();
    recorded.open_panel(ID).unwrap();
    let row = free_rows(&recorded)[0];
    recorded.pick(ID, row, 'n').unwrap();
    recorded.replay(&format!("{WORDS}\n")).unwrap();
    let (record, _) = record::read(recorded.commands()).unwrap();
    assert!(matches!(record.deed, Deed::Text { text, .. } if text == WORDS));
}

/// Choose one square with the arrows and one with the mouse, then an area
/// from its lower right to its upper left corner. The map stays on the
/// screen, both clients get the same marks, and a game saved between the two
/// corners goes on in the same place.
#[test]
fn squares_and_areas_are_chosen_on_the_map() {
    let mut typed = game();
    let mut clicked = game();
    let mut table = Table::new(&typed);
    let from = typed.mission.world.player();
    let to = Point {
        x: from.x - 1,
        y: from.y - 1,
    };
    for game in [&mut typed, &mut clicked] {
        table.done(open(ID), game);
        let row = free_rows(game)[0];
        table.done(act(row, 'm'), game);
        let shown = Snapshot::new(game, Status::default(), Language::Ko);
        assert!(shown.map);
        assert_eq!(shown.scene.focus, Some(from));
    }
    table.press(Input::Up, &mut typed);
    table.press(Input::Left, &mut typed);
    let reply = table.click(to, Button::Primary, &mut clicked);
    assert!(matches!(reply, Reply::Done), "{reply:?}");
    assert_eq!(typed.map_cursor().unwrap().at, to);
    assert_same(&typed, &clicked, "cursor");
    let hint = format!("({},{})", to.x, to.y);
    for frame in frames(&typed) {
        assert!(frame.contains('@') && frame.contains('X'), "{frame}");
        assert!(frame.contains('•') && frame.contains(&hint), "{frame}");
        // The terminal has no mouse, so its hint must not offer a click.
        assert!(
            !frame.contains("click") && !frame.contains("클릭"),
            "{frame}"
        );
    }
    let marks = Snapshot::new(&typed, Status::default(), Language::Ko)
        .scene
        .marks;
    let last = marks.last().unwrap();
    assert_eq!((last.at, last.shape), (to, Shape::Frame));
    assert!(marks.iter().any(|m| matches!(m.shape, Shape::Dot { .. })));
    table.press(Input::Enter, &mut typed);
    let reply = table.click(to, Button::Primary, &mut clicked);
    assert!(matches!(reply, Reply::Done), "{reply:?}");
    assert_same(&typed, &clicked, "square");
    assert!(typed
        .commands()
        .ends_with(&format!(":@{}.{}}}", to.x, to.y)));

    let row = free_rows(&typed)[0];
    table.done(act(row, 'a'), &mut typed);
    table.press(Input::Enter, &mut typed);
    table.press(Input::Up, &mut typed);
    table.press(Input::Left, &mut typed);
    typed = reload(&typed);
    assert_eq!(typed.map_cursor().unwrap().anchor, Some(from));
    let fills = |game: &Session| {
        let marks = Snapshot::new(game, Status::default(), Language::Ko)
            .scene
            .marks;
        marks.iter().filter(|m| m.shape == Shape::Fill).count()
    };
    assert_eq!(fills(&typed), 3);
    assert!(frames(&typed).iter().all(|frame| frame.contains('▒')));
    table.press(Input::Enter, &mut typed);
    let record = format!(":@{}.{}-{}.{}}}", to.x, to.y, from.x, from.y);
    assert!(typed.commands().ends_with(&record), "{}", typed.commands());
    assert_same(&typed, &reload(&typed), "area");

    // The edge of the map stops the cursor, and Esc leaves it first.
    table.done(act(row, 'm'), &mut typed);
    for _ in 0..200 {
        table.press(Input::Left, &mut typed);
    }
    assert_eq!(typed.map_cursor().unwrap().at.x, 0);
    table.done(Command::Back {}, &mut typed);
    assert!(typed.map_cursor().is_none() && typed.panel().is_some());
    table.done(Command::Back {}, &mut typed);
    assert_same(&typed, &replayed(&typed), "replayed");
}

/// A dot or a tint of a list must not hide a survivor on the text map, just as
/// it does not hide a monster. The resident of the shelter stands beside the
/// player, under a dot of the list and then inside an area.
#[test]
fn a_resident_stays_visible_under_a_mark() {
    let mut game = game();
    let mut table = Table::new(&game);
    let at = game.mission.world.player();
    let resident = at.neighbor(Direction::East).unwrap();
    let npc = game.mission.world.npc_at(resident).unwrap();
    assert!(!npc.hostile && game.mission.world.can_see(resident));
    let shown = |game: &Session, shape: Shape| {
        let marks = Snapshot::new(game, Status::default(), Language::Ko)
            .scene
            .marks;
        let top = marks.iter().rev().find(|mark| mark.at == resident);
        assert_eq!(top.unwrap().shape, shape);
        for frame in frames(game) {
            let mut after = frame.lines().filter_map(|line| line.split_once('@'));
            let beside = after.any(|(_, rest)| rest.trim_start().starts_with('N'));
            assert!(beside, "{frame}");
        }
    };
    table.done(open(ID), &mut game);
    table.done(act(0, 'm'), &mut game);
    // The cursor starts on the player and would cover it.
    table.press(Input::Up, &mut game);
    shown(&game, Shape::Dot { size: 6 });
    table.press(Input::Esc, &mut game);
    table.done(act(0, 'a'), &mut game);
    table.press(Input::Enter, &mut game);
    table.press(Input::Right, &mut game);
    table.press(Input::Right, &mut game);
    shown(&game, Shape::Fill);
}

/// Smoke hides the square under the cursor. Fire and an item lie there in
/// one game and nothing in the other. Neither the text of a client nor the
/// data may differ, because the player cannot see the square.
#[test]
fn the_cursor_reveals_nothing_out_of_sight() {
    let mut empty = game();
    let at = empty.mission.world.player();
    let hidden = Point {
        x: at.x,
        y: at.y - 3,
    };
    let world = &mut empty.mission.world;
    for (x, y) in (at.y - 1..=at.y + 1).flat_map(|y| (at.x - 1..=at.x + 1).map(move |x| (x, y))) {
        if (Point { x, y }) != at {
            world
                .add_field(Point { x, y }, FieldKind::Smoke, 3)
                .unwrap();
        }
    }
    let mut full = game();
    full.mission = empty.mission.clone();
    let world = &mut full.mission.world;
    world.add_field(hidden, FieldKind::Fire, 3).unwrap();
    assert!(!world.can_see(hidden));
    for game in [&mut empty, &mut full] {
        game.open_panel(ID).unwrap();
        let row = free_rows(game)[0];
        game.pick(ID, row, 'm').unwrap();
        game.move_cursor(hidden).unwrap();
    }
    assert_eq!(frames(&empty), frames(&full));
    assert_eq!(snapshot(&empty), snapshot(&full));
}

/// The open list is data: ids, cells, detail, state and the command of each
/// row. The text rows of the terminal must be the ones that the shared
/// function makes from exactly this data, at both sizes.
#[test]
fn a_list_is_data_and_text_comes_from_it() {
    let mut game = game();
    let mut table = Table::new(&game);
    table.done(open(ID), &mut game);
    let row = free_rows(&game)[0];
    table.done(act(row, SELECT), &mut game);
    let json = snapshot(&game);
    let list = &json["list"];
    assert_eq!(list["id"], ID);
    let shown = list["rows"].as_array().unwrap();
    assert_eq!(shown.len(), carried(&game).count());
    let chosen = shown.iter().find(|r| r["selected"] == true).unwrap();
    assert_eq!(chosen["id"], row);
    assert_eq!(chosen["enabled"], true);
    assert_eq!(chosen["detail"], "가방에 있습니다.");
    assert_eq!(chosen["cells"].as_array().unwrap().len(), 2);
    let confirm = json!({"cmd": "choose", "panel": ID, "row": row, "action": "."});
    assert_eq!(chosen["command"], confirm);
    assert!(shown.iter().any(|r| r["enabled"] == false));
    for item in list["actions"].as_array().unwrap() {
        let pick: Command = serde_json::from_value(item["pick"].clone()).unwrap();
        let key = item["key"].as_str().unwrap().chars().next().unwrap();
        assert_eq!(pick, act(row, key));
    }
    assert_eq!(json["actions"], list["actions"]);

    table.done(act(row, 'n'), &mut game);
    table.type_keys("qr", &mut game);
    let edit = &snapshot(&game)["list"]["edit"];
    assert_eq!(
        edit,
        &json!({
            "editor": format!("{ID}:{row}:note"),
            "label": "메모", "text": "qr", "limit": 60
        })
    );
    for editing in [true, false] {
        for language in [Language::Ko, Language::En] {
            let view = View {
                language,
                color: false,
            };
            for (cols, height) in [(56, 21), (80, 24)] {
                let list = data::current(&game, language).unwrap();
                assert_eq!(list.edit.is_some(), editing);
                let screen = view.screen(&game, cols, height);
                let made = rows(&list, cols, height - 4);
                for (a, b) in screen.body.iter().zip(&made) {
                    assert_eq!(plain(&a.line).trim_end(), plain(&b.line).trim_end());
                    assert_eq!((a.selected, &a.pick), (b.selected, &b.pick));
                }
                // One more line names the keys.
                assert_eq!(screen.body.len(), made.len() + 1);
            }
        }
        if editing {
            table.press(Input::Esc, &mut game);
        }
    }
}

/// A list with more rows than the screen shows the chosen one at any place,
/// marks it with a letter as well, and shortens long names of a mod.
#[test]
fn a_long_list_keeps_the_chosen_row_in_sight() {
    let mut list = ListPanel::new("test-long", "긴 이름 ".repeat(20));
    list.rows = (1..=60)
        .map(|id| {
            let mut row = PanelRow::new(id, [format!("{id}번"), "아주 긴 이름 ".repeat(9)]);
            row.detail = "설명 ".repeat(60);
            row
        })
        .collect();
    for i in 0..20 {
        list.action(char::from(b'0' + i % 10), "동작");
    }
    for chosen in [0, 29, 59] {
        for (i, row) in list.rows.iter_mut().enumerate() {
            row.selected = i == chosen;
        }
        for (cols, height) in [(56, 17), (80, 20)] {
            let shown = rows(&list, cols, height);
            assert_eq!(shown.len(), usize::from(height));
            let texts: Vec<_> = shown.iter().map(|row| plain(&row.line)).collect();
            assert!(texts.iter().all(|t| t.width() <= usize::from(cols)));
            let marked = format!("  > {}번", chosen + 1);
            let found = texts.iter().filter(|t| t.starts_with(&marked)).count();
            assert_eq!(found, 1, "{texts:#?}");
            assert_eq!(shown.iter().filter(|row| row.selected).count(), 1);
        }
    }
}

/// A cut chosen row is written out below the list, and then comes its detail.
/// An empty column must not leave a separator at the end of the written row,
/// and a detail that breaks between parts that are three spaces apart must not
/// indent the next line. Try the break at each of the three spaces.
#[test]
fn the_lines_below_a_list_have_no_loose_ends() {
    let width = 54;
    for before in width - 3..=width {
        let mut list = ListPanel::new("test-ends", "title");
        let cells = ["12:09".to_owned(), "가".repeat(40), String::new()];
        let mut row = PanelRow::new(1, cells);
        row.detail = format!("{}   next   last", "a".repeat(before));
        row.selected = true;
        list.rows.push(row);
        let shown: Vec<_> = rows(&list, 56, 17)
            .iter()
            .map(|row| plain(&row.line))
            .collect();
        let text = shown.join("\n");
        // The written row is the line above the detail.
        let detail = shown.iter().position(|l| l.starts_with(" aaa")).unwrap();
        assert!(!shown[detail - 1].trim_end().ends_with('·'), "{text}");
        let next = shown.iter().find(|l| l.contains("next")).unwrap();
        assert!(next.starts_with(" next"), "{before}: {text}");
    }
}

/// A variation selector (U+FE0F) makes the sign before it wider without a
/// width of its own. Fill every text of a list with such signs, also the open
/// text field. The painter must not panic, and each row must fit the screen.
#[test]
fn wide_signs_fit_in_every_row_of_a_list() {
    let signs = [
        "❤\u{fe0f}",
        "☠\u{fe0f} ",
        "1\u{fe0f}\u{20e3}",
        "가❤\u{fe0f}",
    ];
    for (sign, odd) in signs.iter().flat_map(|sign| [(sign, ""), (sign, "x")]) {
        let long = format!("{odd}{}", sign.repeat(90));
        let mut list = ListPanel::new("test-wide", long.clone());
        list.filter.clone_from(&long);
        for cells in [vec!["1", &long], vec![&long, &long, "끝"]] {
            let mut row = PanelRow::new(list.rows.len() as u64 + 1, cells);
            row.detail.clone_from(&long);
            row.selected = list.rows.is_empty();
            list.rows.push(row);
        }
        list.action('a', long.clone());
        list.action('b', "동작");
        for edit in [false, true] {
            list.edit = edit.then(|| EditView {
                editor: "wide".into(),
                label: long.clone(),
                text: long.clone(),
                limit: 2048,
                char_limit: None,
            });
            for (cols, height) in [(56, 17), (80, 20)] {
                for row in rows(&list, cols, height) {
                    let text = plain(&row.line);
                    assert!(text.width() <= usize::from(cols), "{text:?} at {cols}");
                }
            }
        }
    }
}

/// The filter finds a row in either language, because the game does not know
/// the language of the screen. It is never recorded, and a hidden row can
/// neither be chosen nor acted on by a letter.
#[test]
fn the_filter_is_free_and_works_in_both_languages() {
    let mut game = game();
    let mut table = Table::new(&game);
    table.done(open(ID), &mut game);
    let all = data::visible(&game);
    let worn = *all
        .iter()
        .find(|&&id| !free_rows(&game).contains(&id))
        .unwrap();
    let mut found = Vec::new();
    for words in ["가방에", "BAG"] {
        table.type_keys("/", &mut game);
        table.done(Command::Text { text: words.into() }, &mut game);
        let copy = reload(&game);
        assert_eq!(copy.panel(), game.panel());
        table.press(Input::Enter, &mut game);
        assert!(frames(&game).iter().all(|frame| frame.contains(words)));
        found.push(data::visible(&game));
        table.refused(act(worn, SELECT), &mut game, Refused::Gone);
        table.type_keys("/", &mut game);
        table.press(Input::Esc, &mut game);
        assert_eq!(data::visible(&game), all);
    }
    assert_eq!(found[0], found[1]);
    assert_eq!(found[0], free_rows(&game));
    table.type_keys("/zzz", &mut game);
    table.press(Input::Enter, &mut game);
    assert!(data::visible(&game).is_empty());
    // An empty list still offers the filter. Its actions have no row, and
    // Enter, which confirms a row, is not offered.
    let shown = Snapshot::new(&game, Status::default(), Language::En);
    assert!(shown.navigation.iter().any(|item| item.key == Some('/')));
    assert_eq!(shown.actions[0].pick, act(0, 'd'));
    assert!(shown.actions.iter().all(|item| item.key != Some('.')));
    assert_eq!((game.commands(), game.action_number()), ("", 0));
}

/// A client can send a choice after the list has changed. A row that is gone,
/// a closed list and a list that this campaign does not have are answered
/// with `gone`. An action that fails or is not offered is refused as well.
/// Every time the save and the menu keep their bytes.
#[test]
fn a_late_or_wrong_choice_changes_nothing() {
    let mut game = game();
    let mut table = Table::new(&game);
    table.done(open(ID), &mut game);
    let row = free_rows(&game)[0];
    table.done(act(row, 'e'), &mut game);
    let worn = carried(&game).find(|item| item.equipped).unwrap().id;
    let kept = |table: &mut Table, game: &mut Session<'static>, cmd, kind| {
        let before = (encode(game), game.action_number(), game.panel().cloned());
        table.refused(cmd, game, kind);
        let after = (encode(game), game.action_number(), game.panel().cloned());
        assert!(before == after, "{kind:?}");
    };
    let late = |panel: &str| Command::Choose {
        panel: panel.into(),
        row,
        action: 'd',
    };
    for (cmd, kind) in [
        (act(u64::MAX, 'd'), Refused::Gone),
        (act(u64::MAX, SELECT), Refused::Gone),
        (late(WAVE.id), Refused::Gone),
        (late("no-such-list"), Refused::Gone),
        (open("no-such-list"), Refused::Gone),
        (act(worn, 'd'), Refused::NotNow),
        (act(row, 'f'), Refused::NotNow),
        (act(row, 'z'), Refused::NotNow),
        (act(row, 'q'), Refused::NotNow),
        (act(row, '\n'), Refused::NotNow),
    ] {
        kept(&mut table, &mut game, cmd, kind);
    }
    table.done(act(row, 'n'), &mut game);
    kept(&mut table, &mut game, act(row, 'd'), Refused::NotNow);
    table.press(Input::Esc, &mut game);
    table.done(act(row, 'd'), &mut game);
    kept(&mut table, &mut game, act(row, 'd'), Refused::Gone);
    table.done(Command::Back {}, &mut game);
    kept(&mut table, &mut game, act(row, 'd'), Refused::Gone);
    // The list ends with the campaign.
    game.mission.phase = Phase::Dead;
    let refused = game.open_panel(ID).unwrap_err();
    assert!(refused.is::<Gone>());
}

/// A campaign that started with 0.207.0 has none of the newer rules. The new
/// list is not offered, neither its id nor its key opens it, a record of it
/// is not replayed and its frames do not name it. The list for every
/// campaign works there and survives a save.
#[test]
fn an_earlier_campaign_does_not_get_the_new_list() {
    let wave = Wave::of_release("0.207.0").unwrap();
    let mut old = stocked(CampaignRules::Wave(wave));
    let mut table = Table::new(&old);
    let before = (encode(&old), frames(&old));
    table.refused(open(WAVE.id), &mut old, Refused::Gone);
    let key = Command::Key { key: '§' };
    table.refused(key, &mut old, Refused::Gone);
    let offered = |game: &Session| {
        let choices = Language::En.choices(game);
        choices.iter().any(|item| item.pick == open(WAVE.id))
    };
    assert!(offered(&game()) && !offered(&old));
    assert!(old.replay(&format!("{{{}:1:e}}", WAVE.id)).is_err());
    // Apart from the row that answers the refused command.
    old.refused = None;
    assert!((encode(&old), frames(&old)) == before);

    table.done(open(ID), &mut old);
    let row = free_rows(&old)[0];
    table.done(act(row, 'e'), &mut old);
    let copy = reload(&old);
    assert_same(&old, &copy, "old rules");
    assert_eq!(frames(&old), frames(&copy));

    // A save cannot put the new list into the old campaign.
    let mut file: Value = serde_json::from_slice(&encode(&old)).unwrap();
    file["game"]["panel"]["id"] = json!(WAVE.id);
    let (data, maps) = checkout();
    let bytes = checkpoint::signed(file).unwrap();
    assert!(checkpoint::decode_with_maps(&bytes, data, maps).is_err());
}

/// Save after a choice that left a report, then edit the file and sign it
/// again. A cut or changed record, a history that ends inside a record, an
/// unknown list, texts over the limit, control characters, a cursor outside
/// the map and an older version must be refused. The slot screen then keeps
/// the running game as it was.
#[test]
fn an_edited_save_is_refused() {
    let mut game = game();
    let mut table = Table::new(&game);
    table.done(open(ID), &mut game);
    let row = free_rows(&game)[0];
    table.done(act(row, 'n'), &mut game);
    table.type_keys("qr", &mut game);
    table.press(Input::Enter, &mut game);
    table.done(act(row, 'n'), &mut game);
    let saved: Value = serde_json::from_slice(&encode(&game)).unwrap();
    let (data, maps) = checkout();
    let refused = |change: &dyn Fn(&mut Value)| {
        let mut file = saved.clone();
        change(&mut file["game"]);
        let bytes = checkpoint::signed(file);
        bytes.map_or(true, |bytes| {
            checkpoint::decode_with_maps(&bytes, data, maps).is_err()
        })
    };
    assert!(!refused(&|_| {}));
    let actions = saved["game"]["actions"].as_str().unwrap().to_owned();
    assert_eq!(actions, format!("{{{ID}:{row}:note=7172}}"));
    let long = "71".repeat(TEXT_LIMIT + 1);
    for edited in [
        actions[1..].to_owned(),
        actions[..actions.len() - 1].to_owned(),
        actions.replace("7172", "717"),
        actions.replace("7172", "7F"),
        actions.replace("7172", "ff"),
        actions.replace("7172", "0a"),
        actions.replace("7172", &long),
        actions.replace(ID, "no-such-list"),
        actions.replace(&format!(":{row}:"), &format!(":0{row}:")),
        actions.replace("note=7172", "q"),
        actions.replace("note=7172", "@1"),
        actions.replace("note=7172", "@5.5-4.4"),
        format!("{{{actions}"),
    ] {
        assert!(refused(&|game| game["actions"] = json!(edited)), "{edited}");
    }
    let menu = |path: &'static str, value: Value| {
        move |game: &mut Value| *game.pointer_mut(path).unwrap() = value.clone()
    };
    let map = json!({"at": {"x": 65_000, "y": 1}, "area": false});
    let lone = json!({"at": {"x": 1, "y": 1}, "area": false, "anchor": {"x": 1, "y": 1}});
    // The next action cuts the history at this place.
    for inside in 1..actions.len() {
        assert!(refused(&menu("/state/committed", json!(inside))));
    }
    for edit in [
        menu("/panel/id", json!("no-such-list")),
        menu("/panel/edit/text", json!("x".repeat(61))),
        menu("/panel/edit/text", json!("a\nb")),
        menu("/panel/edit/limit", json!(TEXT_LIMIT + 1)),
        menu("/panel/edit/field", json!("Q r")),
        menu("/panel", json!({"id": ID, "cursor": map})),
        menu("/panel", json!({"id": ID, "cursor": lone})),
        menu("/panel", json!({"id": ID, "filter": "가".repeat(40)})),
        menu("/panel", json!({"id": ID, "other": 1})),
        menu("/panel", Value::Null),
        menu("/mode", json!("move")),
        menu("/state/message/ko", json!("")),
        menu("/state/message/en", json!("x".repeat(4000))),
        menu("/state/message/en", json!("a\u{1b}[31m")),
        menu("/state/message/tone", json!("loud")),
    ] {
        assert!(refused(&edit));
    }
    // Before 0.208.0 a game had neither records nor lists.
    let older = |change: &dyn Fn(&mut Value)| {
        refused(&|game| {
            game["version"] = json!("0.207.0");
            change(game);
        })
    };
    assert!(older(&|_| {}));

    let mut file = saved.clone();
    file["game"]["actions"] = json!(actions[1..]);
    let bytes = checkpoint::signed(file).unwrap();
    std::fs::write(&table.slots.paths[1], bytes).unwrap();
    let before = encode(&game);
    table.done(Command::Slot { index: Some(1) }, &mut game);
    let load = table.send(Command::Load {}, &mut game);
    assert!(matches!(load, Reply::Confirm));
    table.refused(Command::Load {}, &mut game, Refused::Slot);
    assert!(encode(&game) == before);
}

/// The number rises once for each recorded action of any screen. Saving,
/// browsing, a refusal and another language leave it alone. A load and a
/// restart go on counting, a question does not count, and the number is not part of the save.
#[test]
fn the_action_number_only_counts_recorded_actions() {
    let mut game = game();
    let mut table = Table::new(&game);
    let number = |game: &Session| {
        let shown =
            [Language::Ko, Language::En].map(|l| Snapshot::new(game, Status::default(), l).action);
        assert_eq!(shown, [game.action_number(); 2]);
        shown[0]
    };
    assert_eq!(number(&game), 0);
    table.type_keys("5", &mut game);
    assert_eq!(number(&game), 1);
    table.done(Command::Save {}, &mut game);
    table.type_keys(";", &mut game);
    table.done(Command::Scroll { rows: 2 }, &mut game);
    table.done(Command::Back {}, &mut game);
    table.done(open(ID), &mut game);
    let row = free_rows(&game)[0];
    table.done(act(row, '.'), &mut game);
    table.refused(act(row, 'f'), &mut game, Refused::NotNow);
    assert_eq!(number(&game), 1);
    table.done(act(row, 'e'), &mut game);
    table.done(act(row, 'e'), &mut game);
    assert_eq!(number(&game), 3);

    let bytes = encode(&game);
    let copy = reload(&game);
    assert_eq!(copy.action_number(), 0);
    assert!(encode(&copy) == bytes);
    table.done(Command::Slot { index: Some(0) }, &mut game);
    let load = table.send(Command::Load {}, &mut game);
    assert!(matches!(load, Reply::Confirm));
    table.done(Command::Load {}, &mut game);
    assert_eq!((game.commands(), number(&game)), ("5", 3));
    table.done(Command::Restart {}, &mut game);
    assert_eq!((game.commands(), number(&game)), ("5", 3));
    table.done(Command::Answer { yes: true }, &mut game);
    assert_eq!((game.commands(), number(&game)), ("", 3));
    table.type_keys("5", &mut game);
    assert_eq!(number(&game), 4);
}

/// A report is written with one call and saved with the game. It shows on
/// the list and on the map, also after a load, until the next recorded
/// action. A refused choice does not take it away.
#[test]
fn a_report_stays_until_the_next_action() {
    let mut game = game();
    let mut table = Table::new(&game);
    table.done(open(ID), &mut game);
    let row = free_rows(&game)[0];
    table.done(act(row, 'e'), &mut game);
    table.refused(act(row, 'f'), &mut game, Refused::NotNow);
    let told = |game: &Session| {
        let words = ["기다렸습니다.", "기다렸습니다.", "You wait.", "You wait."];
        let mut shown = frames(game).into_iter().zip(words);
        shown.all(|(frame, words)| frame.contains(words))
    };
    // The screen says that the choice was refused, so the report waits.
    assert!(!told(&game) && told(&reload(&game)));
    table.done(Command::Back {}, &mut game);
    assert!(told(&game) && told(&reload(&game)));
    table.type_keys("5", &mut game);
    assert!(!told(&game));
    assert_same(&game, &reload(&game), "later");
    // A list may also leave the message to the ordinary action.
    table.done(open(ID), &mut game);
    table.done(act(row, 'd'), &mut game);
    assert!(game.report.is_none() && game.mission.last.is_some());
    assert_same(&game, &reload(&game), "dropped");
    // A long name from a mod is cut to the line, and nothing but control
    // characters leaves no report that a later load would refuse.
    for text in ["아주 긴 이름 ".repeat(90), "\u{1b}\n".into()] {
        table.done(open(ID), &mut game);
        game.tell(Message::new(Tone::Warn, &text, &text));
        assert_eq!(game.report.is_some(), text.len() > 2);
        frames(&game);
        assert_same(&game, &reload(&game), "long");
        table.done(Command::Back {}, &mut game);
        frames(&game);
    }
}

/// Wait through the list between zombies. Their blows must be added to the
/// report, and on the map a grab must come before it, as after an ordinary
/// wait. A refused or free action keeps the wounds on the screen. A recorded
/// choice that takes no time removes them, because they are old news.
#[test]
fn a_report_does_not_hide_a_wound_or_a_grab() {
    let mut game = game();
    let mut table = Table::new(&game);
    let at = game.mission.world.player();
    let world = &mut game.mission.world;
    for beside in Direction::ALL
        .into_iter()
        .filter_map(|dir| at.neighbor(dir))
    {
        if world.map().standing_cost(beside).is_some() {
            // Somebody of the shelter already stands on one of them.
            let _ = world.spawn_monster(beside, "mon_zombie");
        }
    }
    let all = |game: &Session, ko: &str, en: &str| {
        let mut shown = frames(game).into_iter().zip([ko, ko, en, en]);
        shown.all(|(frame, words)| frame.contains(words))
    };
    let (mut wounded, mut grabbed) = (false, false);
    while !(wounded && grabbed) {
        table.done(open(ID), &mut game);
        table.done(act(0, 'e'), &mut game);
        assert!(all(&game, "기다렸습니다.", "You wait."));
        let taken = game.mission.world.damage_taken();
        let hurt = (format!("피격 -{taken} HP"), format!("You -{taken} HP"));
        if taken > 0 {
            assert!(all(&game, &hurt.0, &hurt.1));
            table.refused(act(0, 'f'), &mut game, Refused::NotNow);
            table.done(act(0, '.'), &mut game);
            assert!(all(&game, &hurt.0, &hurt.1));
        }
        table.done(Command::Back {}, &mut game);
        if game.mission.world.grabbed() {
            assert!(all(&game, "붙잡힘!", "Grabbed!"));
            grabbed = true;
        } else {
            assert!(all(&game, "기다렸습니다.", "You wait."));
            assert!(taken == 0 || all(&game, &hurt.0, &hurt.1));
        }
        if taken > 0 {
            wounded = true;
            table.done(open(ID), &mut game);
            table.done(act(0, 't'), &mut game);
            assert!(all(&game, "알렸습니다.", "Told."));
            assert!(!all(&game, "피격", "You -"));
            table.done(Command::Back {}, &mut game);
        }
    }
}

/// Paste a text that is one byte too long into a note and into the filter.
/// Nothing of it may stay in the field, or the next shorter text of a client
/// would follow the old letters. The next text that fits is taken whole.
#[test]
fn a_text_that_does_not_fit_leaves_the_field_alone() {
    let mut game = game();
    let mut table = Table::new(&game);
    let text = |text: String| Command::Text { text };
    table.done(open(ID), &mut game);
    for (command, limit) in [(act(0, 'n'), 60), (Command::Key { key: '/' }, FILTER_LIMIT)] {
        table.done(command, &mut game);
        table.type_keys("qr", &mut game);
        let before = encode(&game);
        table.refused(text("x".repeat(limit - 1)), &mut game, Refused::Text);
        assert!(encode(&game) == before);
        table.done(text("x".repeat(limit - 2)), &mut game);
        assert_eq!(game.text_field().unwrap().text.len(), limit);
        table.press(Input::Esc, &mut game);
    }
}

/// A client without a screen plays with commands and snapshots alone, both
/// as JSON. It finds the list and its rows in the data, writes a note, saves
/// in the middle of the text and goes on after loading the slot.
#[test]
fn a_client_can_play_a_list_with_json_alone() {
    let mut game = game();
    let mut table = Table::new(&game);
    let mut send = |game: &mut Session<'static>, json: Value| {
        let cmd = serde_json::from_value(json).unwrap();
        let reply = table.send(cmd, game);
        assert!(matches!(reply, Reply::Done | Reply::Confirm), "{reply:?}");
        snapshot(game)
    };
    let start = snapshot(&game);
    let button = |shown: &Value, label: &str| {
        let actions = shown["actions"].as_array().unwrap();
        let item = actions.iter().find(|item| item["label"] == label);
        item.unwrap()["pick"].clone()
    };
    let shown = send(&mut game, button(&start, "시험 목록"));
    let rows = shown["list"]["rows"].as_array().unwrap();
    let row = rows.iter().rfind(|row| row["enabled"] == true).unwrap();
    let shown = send(&mut game, row["command"].clone());
    let shown = send(&mut game, button(&shown, "메모"));
    assert_eq!(shown["list"]["edit"]["text"], "");
    send(&mut game, json!({"cmd": "text", "text": "온별 q."}));
    let saved = send(&mut game, json!({"cmd": "save"}));
    send(&mut game, json!({"cmd": "back"}));
    send(&mut game, json!({"cmd": "slot", "index": 0}));
    send(&mut game, json!({"cmd": "load"}));
    let shown = send(&mut game, json!({"cmd": "load"}));
    assert_eq!(shown["list"], saved["list"]);
    let last = send(&mut game, button(&shown, "입력 완료"));
    assert_eq!(last["action"], 1);
    assert!(last["list"].get("edit").is_none());
    assert!(last["screen"].to_string().contains("메모: 온별 q."));
    let (record, _) = record::read(game.commands()).unwrap();
    assert_eq!(json!(record.row), row["id"]);
}

/// Everything that a record can say is read back as it was written. Another
/// spelling of the same choice is not a record, and neither is a part of one.
#[test]
fn a_record_has_one_spelling() {
    let point = |x, y| Point { x, y };
    for deed in [
        Deed::Act('e'),
        Deed::Act('.'),
        Deed::Text {
            field: "body".into(),
            text: WORDS.into(),
        },
        Deed::Text {
            field: "body".into(),
            text: String::new(),
        },
        Deed::Square(point(12, 7)),
        Deed::Area(point(12, 7), point(15, 9)),
    ] {
        let record = Record {
            panel: ID.into(),
            row: 3,
            deed,
        };
        let text = record.to_string();
        assert!(text.is_ascii() && !text.contains(' '));
        let more = format!("{text}5{text}");
        let (read, rest) = record::read(&more).unwrap();
        assert_eq!((read, rest.len()), (record, text.len() + 1));
        assert!((1..text.len()).all(|end| record::read(&text[..end]).is_none()));
        assert_eq!(record::without_records(&more).unwrap(), "5");
        // The history is cut only between records.
        for offset in 0..=more.len() {
            let cut = record::boundary(&more, offset);
            assert!(cut >= offset);
            assert!([0, text.len(), text.len() + 1, more.len()].contains(&cut));
        }
    }
    for text in [
        "{look:0:@12.07}",
        "{look:+3:e}",
        "{look:0:@+1.7}",
        "{look:0:@12.7-15}",
        "{look:0:@12.7-9.9}",
        "{look:0:@99999.7}",
        "{Look:0:e}",
        "{look:0:p}",
        "{look:0:ee}",
        "{look:0:}",
        "{look:0}",
        "{:0:e}",
        "{look:0:body=ED}",
        "{look:0:=ed}",
        " {look:0:e}",
    ] {
        assert!(record::read(text).is_none(), "{text}");
    }
    assert!(record::without_records("5}").is_none());
}

/// Play so many long notes that the history is trimmed. It must still begin
/// at a whole record, or the next load would refuse the save.
#[test]
fn a_trimmed_history_starts_at_a_whole_record() {
    let mut game = game();
    game.open_panel(ID).unwrap();
    let row = free_rows(&game)[0];
    let record = Record {
        panel: ID.into(),
        row,
        deed: Deed::Text {
            field: "note".into(),
            text: "q".repeat(60),
        },
    };
    let record = record.to_string();
    while game.commands.len() <= 1024 * 1024 {
        game.commands.push_str(&record);
        game.committed = game.commands.len();
    }
    game.pick(ID, row, 'e').unwrap();
    assert!(game.commands().starts_with('{') && game.commands().len() <= 128 * 1024);
    assert!(record::without_records(game.commands()).unwrap().is_empty());
    assert_same(&game, &reload(&game), "trimmed");
}
