//! The data of a text screen must hold everything that the terminal shows:
//! the same letters in the same colours, for every mode and submenu.
use super::*;
use crate::client::Command;
use crate::mission::Start;
use crate::view::screen::{map_mode, plain, Row, Screen, Span};

/// Every mode once. The match below stops compiling when a mode is added.
fn modes() -> Vec<Mode> {
    use Mode::*;
    let known = |mode: Mode| match mode {
        Move | Rest | Character | Crafting | Homestead | Community | Mobility | Vehicle
        | Powers | Tactics | Weather | Open | Close | Reach | Treat | Combat | Aim | Overmap
        | Inventory | Nearby | Carried | Panel => mode,
    };
    [
        Move, Rest, Character, Crafting, Homestead, Community, Mobility, Vehicle, Powers, Tactics,
        Weather, Open, Close, Reach, Treat, Combat, Aim, Overmap, Inventory, Nearby, Carried,
        Panel,
    ]
    .map(known)
    .into()
}

pub(super) fn campaign() -> Session<'static> {
    let (data, maps) = populated_catalog();
    let start = Start {
        campaign: true,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ranged_kit: Some("glock_19"),
        ..Default::default()
    };
    Session::new(start.build(data, Some(maps)).unwrap())
}

/// Ordinary keys into menus, submenus, prompts and text entry.
const SUBMENUS: [&str; 30] = [
    "",
    "g",
    "!",
    ";",
    ";/ba",
    ";/grenade.@",
    ";/grenade.@ddddd.",
    ";/grenade.@ddddd.*",
    ",/b",
    "+",
    "+/ax",
    "+/axe.",
    "@c",
    "@s",
    "@t",
    "@w",
    "0b",
    "0d",
    "0i",
    "%]",
    "?]",
    "f",
    "~",
    "*",
    "\"",
    "\"i",
    "\"m",
    "|b",
    "|b/ca",
    "$n",
];

/// The start menu of a script replaces the whole screen before the first
/// turn. It has a title and rows, but no objective and no notice.
#[cfg(feature = "lua")]
fn start_menu() -> Session<'static> {
    use crt_core::mods::{LuaRuntime, ModIndex};
    static LUA: OnceLock<Catalog> = OnceLock::new();
    let data = LUA.get_or_init(|| {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods");
        let index = ModIndex::discover(&root).unwrap();
        let mods = index.resolve_existing(&["npc_lua_hook_test"]).unwrap();
        mods.load_with_maps().unwrap().0
    });
    // The scripts live as long as the world that calls them.
    let scripts: &'static LuaRuntime =
        Box::leak(Box::new(data.start_lua(&["npc_lua_hook_test"]).unwrap()));
    let spec: MapSpec = serde_json::from_value(serde_json::json!({
        "rows": ["........"], "fill_ter": "t_floor"
    }))
    .unwrap();
    let mut world = World::new(spec.build(data).unwrap(), Point { x: 1, y: 0 }).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    let calendar = crt_core::Calendar::new(0, 0, 30).unwrap();
    world.enable_environment(calendar, 1).unwrap();
    world
        .enable_community(data.community_catalog().unwrap())
        .unwrap();
    world
        .spawn_npc("NPC_evac_shelter_survivor", Point { x: 2, y: 0 })
        .unwrap();
    world.enable_lua(scripts).unwrap();
    let mut mission = campaign().mission;
    mission.world = world;
    let game = Session::new(mission);
    assert!(game.start_menu_visible());
    game
}

/// Every mode, the submenus and the start menu.
pub(super) fn sessions() -> Vec<(String, Session<'static>)> {
    let start = campaign();
    let mut all = Vec::new();
    for mode in modes().into_iter().filter(|&mode| mode != Mode::Aim) {
        let mut game = Session::new(start.mission.clone());
        game.mode = mode;
        all.push((format!("{mode:?}"), game));
    }
    for keys in SUBMENUS {
        let mut game = Session::new(start.mission.clone());
        for key in keys.chars() {
            game.key(key)
                .unwrap_or_else(|e| panic!("{key:?} in {keys:?}: {e}"));
        }
        all.push((format!("{keys:?}"), game));
    }
    #[cfg(feature = "lua")]
    all.push(("start menu".into(), start_menu()));
    for mode in modes() {
        assert!(all.iter().any(|(_, game)| game.mode == mode), "{mode:?}");
    }
    all
}

/// What a terminal shows: one letter and its colours per cell. This reader
/// is separate from the parser that it checks.
fn cells(text: &str) -> Vec<(char, String)> {
    let mut paint = String::new();
    let mut cells = Vec::new();
    let mut rest = text;
    while let Some(ch) = rest.chars().next() {
        if let Some(code) = rest.strip_prefix("\x1b[") {
            let (code, tail) = code.split_once('m').unwrap();
            paint = code.trim_start_matches('0').into();
            rest = tail;
        } else {
            cells.push((ch, if ch == '\n' { "".into() } else { paint.clone() }));
            rest = &rest[ch.len_utf8()..];
        }
    }
    cells
}

/// Compare a screen with the painted text that it was read from. The
/// letters must be equal without colour, and every cell must keep its
/// letter, colour and background with colour. Other tests call this for
/// the frames of their own campaigns, such as a blocked stairway.
pub(super) fn check(game: &Session, language: Language, size: (u16, u16)) {
    let (cols, rows) = size;
    for draw_map in [true, false] {
        let [bare, hued] = [false, true].map(|color| {
            let view = View { language, color };
            let raw = view.frame_content(game, cols, rows, draw_map);
            let screen = Screen::parse(&raw, game, size);
            assert_eq!((screen.cols, screen.rows), size);
            (raw, screen)
        });
        assert_eq!(bare.0, bare.1.render(true));
        assert_eq!(bare.0, bare.1.render(false));
        assert_eq!(cells(&hued.0), cells(&hued.1.render(true)));
        let json = serde_json::to_string(&hued.1).unwrap();
        assert!(!json.contains("\\u00"), "control character in {json}");
        // A colour code must never count as a letter when a line or a panel
        // measures its width. Only the map differs: without colours a sign
        // beside a burning creature stands for its red square.
        let text = hued.1.render(false);
        assert_eq!(bare.0.lines().count(), text.lines().count());
        for (a, b) in bare.0.lines().zip(text.lines()) {
            let mut painted = b.chars();
            let same = a.chars().all(|sign| {
                let shown = painted.next().unwrap_or(' ');
                sign == shown || draw_map && sign == '▲'
            });
            assert!(same && painted.all(|ch| ch == ' '), "{a:?} is not {b:?}");
        }
    }
}

/// Send every mode, submenu and the start menu through the comparison.
#[test]
fn every_screen_survives_the_way_through_data() {
    for (name, game) in sessions() {
        for language in [Language::Ko, Language::En] {
            for size in [(MIN_COLS, MIN_ROWS), (80, 24)] {
                println!("{name} {language:?} {size:?}");
                check(&game, language, size);
            }
        }
    }
}

/// The first three lines have names. Only the start menu has no objective
/// and no notice, and its rows send their own digit.
#[test]
fn a_screen_names_its_heading_lines() {
    for (name, game) in sessions() {
        let view = View {
            language: Language::En,
            color: true,
        };
        let screen = view.screen(&game, 80, 24);
        let bare = View {
            language: Language::En,
            color: false,
        }
        .frame(&game, 80, 24);
        let lines: Vec<_> = bare.split('\n').collect();
        let title = plain(&screen.title);
        assert!(title.contains("RUSTY TWILIGHT"), "{name}: {title}");
        assert_eq!(title, lines[0]);
        let menu = game.start_menu_visible();
        assert_eq!(screen.objective.is_none(), menu, "{name}");
        assert_eq!(screen.notice.is_none(), menu, "{name}");
        let first = if menu { 1 } else { 3 };
        if !menu {
            assert_eq!(plain(screen.objective.as_ref().unwrap()), lines[1]);
            assert_eq!(plain(screen.notice.as_ref().unwrap()), lines[2]);
        } else {
            let keys: Vec<_> = screen
                .body
                .iter()
                .filter_map(|row| row.pick.clone())
                .collect();
            assert_eq!(
                keys,
                ['1', '2', '3', '4', '0'].map(|key| Command::Key { key }),
                "{bare}"
            );
        }
        assert_eq!(screen.body.len(), lines.len() - first, "{name}");
        for (row, line) in screen.body.iter().zip(&lines[first..]) {
            assert_eq!(plain(&row.line).trim_end(), line.trim_end(), "{name}");
        }
    }
}

/// Clicking a row must do what its data says. Pick each clickable row of
/// the item list, a filtered list, the wait menu and the treatment menu,
/// then compare the selection or the mode with the row that was picked.
#[test]
fn clickable_rows_say_what_to_send() {
    let start = campaign();
    let screen = |game: &Session| {
        View {
            language: Language::En,
            color: true,
        }
        .screen(game, 80, 24)
    };
    let picked = |rows: &[Row]| rows.iter().filter(|row| row.pick.is_some()).count();
    let mut list = Session::new(start.mission.clone());
    list.key(';').unwrap();
    let before = screen(&list);
    assert!(picked(&before.body) > 2);
    for (index, row) in before.body.iter().enumerate() {
        let Some(pick) = row.pick.clone() else {
            continue;
        };
        let Command::Scroll { rows } = pick else {
            panic!("{pick:?}")
        };
        assert_eq!(row.selected, rows == 0);
        let mut game = Session::new(start.mission.clone());
        game.key(';').unwrap();
        for _ in 0..rows.unsigned_abs() {
            game.key(if rows < 0 { 'k' } else { 'j' }).unwrap();
        }
        let after = screen(&game);
        let id = |row: &Row| {
            let text = plain(&row.line);
            text.split_whitespace()
                .find(|word| word.starts_with('#'))
                .map(str::to_owned)
        };
        let chosen = after.body.iter().find(|row| row.selected).unwrap();
        assert_eq!(id(chosen), id(&before.body[index]));
    }
    // Typing a filter must not turn the list into buttons.
    list.replay("/ba").unwrap();
    assert!(list.editing());
    assert_eq!(picked(&screen(&list).body), 0);
    let mut wait = Session::new(start.mission.clone());
    wait.key('~').unwrap();
    let keys: Vec<_> = screen(&wait)
        .body
        .iter()
        .filter_map(|row| row.pick.clone())
        .collect();
    assert!(keys.contains(&Command::Key { key: '1' }), "{keys:?}");
    assert!(keys.iter().all(|pick| matches!(
        pick, Command::Key { key } if wait.wait_moves(*key).is_some()
    )));
    // The map has its own mouse control, so its text has no rows to click.
    let map = screen(&start);
    assert!(map_mode(&start));
    assert!(map
        .body
        .iter()
        .all(|row| row.pick.is_none() && !row.selected));
}

/// The JSON of a pick is that of the client command with the same name. A
/// span without a colour leaves the field out.
#[test]
fn rows_have_a_stable_json_form() {
    let json = |value| serde_json::to_value(value).unwrap();
    let row = |pick| Row {
        line: vec![Span {
            text: "a".into(),
            fg: Some(209),
            bg: None,
        }],
        selected: true,
        pick,
    };
    for (pick, cmd) in [
        (
            Command::Key { key: 'p' },
            serde_json::json!({"cmd":"key","key":"p"}),
        ),
        (
            Command::Open { key: ';' },
            serde_json::json!({"cmd":"open","key":";"}),
        ),
        (
            Command::Scroll { rows: -2 },
            serde_json::json!({"cmd":"scroll","rows":-2}),
        ),
    ] {
        assert_eq!(
            json(row(Some(pick))),
            serde_json::json!({
                "line": [{"text":"a","fg":209}], "selected": true, "pick": cmd
            })
        );
    }
    assert!(json(row(None)).get("pick").is_none());
}

/// A burning creature is the only thing with a background. The pinned rows
/// show the exact bytes of a coloured and a plain line.
#[test]
fn a_burning_creature_keeps_its_background() {
    let view = View {
        language: Language::En,
        color: true,
    };
    let raw = format!(
        "T\nO\nN\n {}{}",
        view.burning(DANGER, 'Z'),
        view.paint(DIM, '─')
    );
    let screen = Screen::parse(&raw, &campaign(), (80, 24));
    let zombie = &screen.body[0].line[1];
    assert_eq!((zombie.fg, zombie.bg), (Some(DANGER), Some(88)));
    assert_eq!(
        screen.render(true),
        "T\nO\nN\n \x1b[38;5;203;48;5;88mZ\x1b[0m\x1b[38;5;243m─\x1b[0m"
    );
    assert_eq!(screen.render(false), "T\nO\nN\n Z─");
}

/// A colour that the parser does not know would vanish without a sign. A
/// test that draws such a screen has to fail.
#[test]
#[should_panic(expected = "38;2;255;0;0")]
fn an_unknown_colour_code_fails_the_tests() {
    Screen::parse(
        "T\nO\nN\n\x1b[38;2;255;0;0mred\x1b[0m",
        &campaign(),
        (80, 24),
    );
}

/// A refused command on the Lua start menu shows its notice without overflowing
/// the terminal height at 56x21 or 80x24.
#[cfg(feature = "lua")]
#[test]
fn lua_start_menu_refusal_stays_within_height() {
    let mut game = start_menu();
    game.refused = Some(Some(crate::client::Refused::NotNow));
    for (cols, rows) in [(56, 21), (80, 24)] {
        for (language, expected) in [
            (Language::Ko, "지금은 할 수 없습니다."),
            (Language::En, "You cannot do that now."),
        ] {
            let view = View {
                language,
                color: false,
            };
            let screen = view.screen(&game, cols, rows);
            assert!(screen.objective.is_none());
            assert!(screen.notice.is_some());
            let frame = screen.render(false);
            let lines: Vec<_> = frame.lines().collect();
            assert!(
                lines.len() <= usize::from(rows),
                "{language:?} {cols}x{rows}: {} lines:\n{frame}",
                lines.len()
            );
            assert_eq!(lines[1].trim(), expected, "{frame}");
        }
    }
}
