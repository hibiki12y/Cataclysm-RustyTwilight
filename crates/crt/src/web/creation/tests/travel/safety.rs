use super::*;
use crate::{
    client::{tests::Table, walk::Walk, Command, Input, Refused, Reply},
    controls::look::Key,
    safe_mode::RuleAttitude,
    view::{panels::ListPanel, scene::MapWindow, snapshot::Snapshot, Language},
};
use crt_core::EdgeSubject;

fn border() -> Session<'static> {
    let mut game = shelter(42);
    let (border, _) = game.mission.world.native_exit(Direction::East).unwrap();
    walk_to(&mut game, border);
    game
}

fn action(id: &str) -> Command {
    Command::Action { id: id.into() }
}

pub(super) fn cross(game: &mut Session<'static>) {
    let mut table = Table::new(game);
    table.done(action("safemode"), game);
    assert!(!game.safe_mode.enabled);
    table.done(Command::Key { key: '6' }, game);
    assert_ne!(game.mission.world.active_zone(), "bn/start");
    table.done(action("safemode"), game);
    assert!(game.safe_mode.enabled);
}

fn web_list(game: &Session) -> ListPanel {
    Snapshot::for_web(game, Default::default(), Language::En)
        .list
        .unwrap()
}

fn creatures(table: &mut Table, game: &mut Session<'static>) -> ListPanel {
    table.done(action("listitems"), game);
    let mut list = web_list(game);
    if list.title == "Nearby items" {
        table.press(Input::Char('t'), game);
        list = web_list(game);
    }
    assert_eq!(list.title, "Nearby creatures");
    list
}

/// At the cemetery, try two blocked steps, a pause and Tab. Each refusal must show
/// the threat and both keys without recording a turn, even after a reload.
#[test]
fn safe_mode_warns_on_the_map_and_in_history_without_a_turn() {
    let mut game = cemetery();
    let mut table = Table::new(&game);
    let here = position(&game);
    let (_, warning) = game.safe_mode.threat(&game.mission).unwrap();
    let before = game.action_number();
    for (i, cmd) in [
        Command::Press { key: Input::Up },
        Command::Press { key: Input::Left },
        Command::Key { key: '.' },
        action("autoattack"),
    ]
    .into_iter()
    .enumerate()
    {
        table.done(cmd, &mut game);
        assert_eq!(position(&game), here);
        assert_eq!(game.action_number(), before);
        assert_eq!(game.mission.world.elapsed_moves(), 0);
        for language in [Language::En, Language::Ko] {
            let frame = Snapshot::for_web(&game, Default::default(), language);
            assert!(frame.hud.reported);
            let entry = frame.messages.last().unwrap();
            assert_eq!(entry.text, warning.text(language));
            assert_eq!(entry.count, i as u32 + 1);
            assert_eq!(entry.tone, crate::view::marks::Tone::Warn);
            assert!(entry
                .text
                .contains(language.text("화생방 좀비", "hazmat zombie")));
            assert!(entry.text.contains(language.text("입력 !", "Press !")));
            assert!(entry.text.contains(language.text("입력 '", "Press '")));
            let notice = crate::view::screen::plain(frame.screen.notice.as_ref().unwrap());
            assert_eq!(notice.trim(), entry.text);
        }
    }
    let mut restored = reload(&game);
    assert_eq!(restored.history, game.history);
    assert_eq!(restored.safe_mode, game.safe_mode);
    table.done(action("ignore_enemy"), &mut restored);
    table.press(Input::Up, &mut restored);
    assert_ne!(position(&restored), here);
    assert!(restored.mission.world.elapsed_moves() > 0);
}

/// A gracken in a new shelter should start warning as soon as the survivor
/// is watched. Save the creature and effect, then compare the map and history
/// with the nearby name in both languages after a blocked step.
#[test]
fn a_watched_survivor_is_warned_about_the_gracken_after_reload() {
    let mut game = shelter(42);
    let world = &mut game.mission.world;
    assert!(world.unlock_debug_menu());
    world.debug_spawn_monster("mon_gracke", false).unwrap();
    assert!(!game.safe_mode_warns());
    game.mission
        .world
        .take_dose(crt_core::Dose {
            id: "attention",
            seconds: 3600,
            intensity: 1,
            ..Default::default()
        })
        .unwrap();
    let mut game = reload(&game);
    let here = position(&game);
    let mut table = Table::new(&game);
    table.press(Input::Down, &mut game);
    assert_eq!(position(&game), here);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert!(game.safe_mode_warns());
    for language in [Language::En, crate::translate::Tongue::bundled_korean()] {
        let frame = Snapshot::for_web(&game, Default::default(), language);
        let actor = frame
            .nearby
            .iter()
            .find(|m| m.name == language.text("그라켄", "gracken"))
            .unwrap();
        assert_eq!(
            (actor.attitude, actor.watches),
            ("hostile", Some("hostile"))
        );
        let warning = &frame.messages.last().unwrap().text;
        assert!(warning.contains(&actor.name));
        assert!(warning.contains(language.text("입력 !", "Press !")));
        assert!(warning.contains(language.text("입력 '", "Press '")));
        assert_eq!(
            crate::view::screen::plain(frame.screen.notice.as_ref().unwrap()).trim(),
            warning
        );
    }
}

/// A rule on the other side of the map boundary must use the same name as
/// the threat check. Exercise the keyboard, a translated button, a reload
/// and replay without disturbing wildcard or short-range hostile rules.
#[test]
fn scenario_edge_safety_edits_the_selected_creature_rule_without_a_turn() {
    let mut game = border();
    let world = &mut game.mission.world;
    let here = world.player();
    world
        .spawn_tutorial_zombie(Point {
            x: here.x - 5,
            y: here.y,
        })
        .unwrap();
    cross(&mut game);
    let enemy = game.safe_mode.threat(&game.mission).unwrap().0;
    game.safe_mode
        .add_rule("*", RuleAttitude::Hostile, 5, false)
        .unwrap();
    game.safe_mode
        .add_rule(&enemy.name, RuleAttitude::Hostile, 5, false)
        .unwrap();
    let before = game.safe_mode.clone();
    assert!(before.threat(&game.mission).is_none());
    let mut replay = reload(&game);
    let offset = game.commands().len();
    let elapsed = game.mission.world.elapsed_moves();
    let mut table = Table::new(&game);
    creatures(&mut table, &mut game);
    let row = Key::EdgeMonster([-6, here.y as i16]).id();
    let choose = |action| Command::Choose {
        panel: "listitems".into(),
        row,
        action,
    };
    table.done(choose(' '), &mut game);
    let button = |game: &Session, language, key| {
        Snapshot::for_web(game, Default::default(), language)
            .list
            .unwrap()
            .actions
            .into_iter()
            .find(|a| a.key == Some(key))
            .unwrap()
            .pick
    };
    assert_eq!(button(&game, Language::Ko, 'a'), choose('a'));
    for key in ['A', 'r', 'R'] {
        assert!(matches!(
            table.send(
                Command::Press {
                    key: Input::Char(key)
                },
                &mut game
            ),
            Reply::Ignored
        ));
    }
    let number = game.action_number();
    table.press(Input::Char('a'), &mut game);
    assert_eq!(game.action_number(), number + 1);
    assert_eq!(game.safe_mode.threat(&game.mission).unwrap().0, enemy);
    let rule = game.safe_mode.rules.last().unwrap();
    assert_eq!(rule.name, enemy.name);
    assert_eq!(
        (rule.attitude, rule.distance, rule.whitelist),
        (RuleAttitude::Any, 0, false)
    );
    let remove = button(&game, Language::Ko, 'r');
    assert_eq!(remove, choose('r'));
    assert_eq!(remove, button(&game, Language::En, 'r'));
    assert!(matches!(
        table.send(
            Command::Press {
                key: Input::Char('R')
            },
            &mut game
        ),
        Reply::Ignored
    ));
    table.refused(choose('a'), &mut game, Refused::NotNow);
    assert!(game.question.is_none());
    replay.replay(&game.commands()[offset..]).unwrap();
    assert_eq!(replay.safe_mode, game.safe_mode);
    let offset = game.commands().len();
    game = reload(&game);
    assert_eq!(button(&game, Language::En, 'r'), remove);
    table.done(remove.clone(), &mut game);
    assert_eq!(game.safe_mode, before);
    assert!(game.safe_mode.threat(&game.mission).is_none());
    table.refused(remove, &mut game, Refused::NotNow);
    replay.replay(&game.commands()[offset..]).unwrap();
    assert_eq!(replay.safe_mode, before);
    assert_eq!(game.mission.world.elapsed_moves(), elapsed);
    assert_eq!(button(&game, Language::En, 'a'), choose('a'));
}

/// A zombie west of the active area is the same visible actor on the map,
/// HUD and V list. LOOK must use its signed position across a reload and
/// never treat it as a local square for a paid peek or an interaction.
#[test]
fn scenario_edge_safety_uses_the_same_creature_for_hud_and_list() {
    let mut game = border();
    let world = &mut game.mission.world;
    let here = world.player();
    world
        .spawn_tutorial_zombie(Point {
            x: here.x - 5,
            y: here.y,
        })
        .unwrap();
    cross(&mut game);
    let before = game.mission.world.elapsed_moves();
    let at = [-6, here.y as i16];
    let snapshot = Snapshot::for_web(&game, Default::default(), Language::En);
    let projected = snapshot.scene.window.unwrap().project(at).unwrap();
    let sprite = snapshot
        .scene
        .monsters
        .iter()
        .find(|m| m.at == projected)
        .unwrap();
    let entry = snapshot
        .nearby
        .iter()
        .find(|n| (n.dx, n.dy) == (-6, 0))
        .unwrap();
    assert_eq!(
        (entry.kind, entry.attitude, entry.dist),
        ("monster", "hostile", 6)
    );
    assert_eq!(entry.glyph, sprite.glyph);
    assert!(entry.name.contains("zombie"));
    let key = Key::EdgeMonster(at);
    assert_eq!(Key::read(key.id()), Some(key));
    assert!(crate::controls::look::place(&game.mission.world, key).is_none());
    let mut table = Table::new(&game);
    let list = creatures(&mut table, &mut game);
    assert_eq!(
        list,
        crate::view::panels::current(&game, Language::En).unwrap()
    );
    let row = list.rows.iter().find(|row| row.id == key.id()).unwrap();
    assert_eq!(row.cells[1], entry.name);
    assert_eq!(row.cells[3], "6  W");
    let choose = |action| Command::Choose {
        panel: "listitems".into(),
        row: key.id(),
        action,
    };
    table.done(choose(' '), &mut game);
    let selected = web_list(&game);
    assert!(selected.rows.iter().any(|r| r.selected && r.id == key.id()));
    assert_eq!(selected.nearby.as_ref().unwrap().at, Some(projected));
    for key in ['e', 'l', 'm', 'f'] {
        assert!(!selected.actions.iter().any(|a| a.key == Some(key)));
        table.refused(choose(key), &mut game, Refused::NotNow);
    }
    let look = selected
        .actions
        .iter()
        .find(|a| a.key == Some('x'))
        .unwrap();
    assert_eq!(look.pick, choose('x'));
    table.done(look.pick.clone(), &mut game);
    assert_eq!(game.look_cursor().unwrap().edge, Some(at));
    game = reload(&game);
    let focus = Snapshot::for_web(&game, Default::default(), Language::En);
    assert_eq!(focus.scene.focus, Some(projected));
    table.press(Input::Char('e'), &mut game);
    assert_eq!(web_list(&game).id, "look");
    table.press(Input::Esc, &mut game);
    assert_eq!(game.look_cursor().unwrap().edge, Some(at));
    table.press(Input::Esc, &mut game);
    assert_eq!(web_list(&game), selected);
    assert!(game.map_cursor().is_none());
    table.press(Input::Enter, &mut game);
    let detail = web_list(&game);
    assert_eq!(detail.title, entry.name);
    assert!(detail.rows.iter().any(|row| row.cells[0] == "6  W"));
    assert_eq!(web_list(&reload(&game)), detail);
    assert_eq!(game.mission.world.elapsed_moves(), before);
}

/// Park a real, recorded zombie six squares to the west. Check a distance
/// rule, both kinds of walking and the saved ignore before and after reentry.
#[test]
fn scenario_edge_safety_keeps_the_same_zombie_across_a_save_and_return() {
    let mut game = border();
    let world = &mut game.mission.world;
    let mut at = world.player();
    at.x -= 5;
    let slot = world.spawn_tutorial_zombie(at).unwrap();
    cross(&mut game);

    let (enemy, message) = game.safe_mode.threat(&game.mission).unwrap();
    assert_eq!(enemy.zone, "bn/start");
    assert_eq!(enemy.index, slot);
    assert!(message.text(Language::En).contains("zombie"));
    assert!(!message.text(Language::En).contains("mon_zombie"));
    let mut whitelist = reload(&game);
    whitelist
        .safe_mode
        .add_rule("*", RuleAttitude::Hostile, 5, false)
        .unwrap();
    assert!(whitelist.safe_mode.threat(&whitelist.mission).is_none());
    whitelist
        .safe_mode
        .add_rule("*", RuleAttitude::Hostile, 6, false)
        .unwrap();
    assert_eq!(
        whitelist.safe_mode.threat(&whitelist.mission).unwrap().0,
        enemy
    );
    let mut table = Table::new(&game);
    table.done(action("whitelist_enemy"), &mut whitelist);
    assert_eq!(whitelist.safe_mode.rules.last().unwrap().name, enemy.name);
    assert!(whitelist.safe_mode.threat(&whitelist.mission).is_none());

    let elapsed = game.mission.world.elapsed_moves();
    let here = game.mission.world.player();
    let target = Point {
        x: here.x + 3,
        y: here.y,
    };
    assert!(Walk::plan(&game, target).unwrap().next(&game).is_none());
    let window = MapWindow::for_mission(&game.mission).unwrap();
    let west = window.project([-3, here.y as i16]).unwrap();
    table.done(Command::WindowClick { at: west }, &mut game);
    table.done(Command::Walk {}, &mut game);
    table.refused(Command::Stride {}, &mut game, Refused::WalkStopped);
    assert!(table.walk.is_none());
    for key in ['6', '.', '4'] {
        table.done(Command::Key { key }, &mut game);
        assert_eq!(game.mission.world.player(), here);
        assert_eq!(game.mission.world.elapsed_moves(), elapsed);
    }
    let mut replay = reload(&game);
    let offset = game.commands().len();
    table.done(action("ignore_enemy"), &mut game);
    replay.replay(&game.commands()[offset..]).unwrap();
    assert_eq!(game.safe_mode, replay.safe_mode);
    assert!(game.safe_mode.ignored.contains(&enemy));
    assert!(Walk::plan(&game, target).unwrap().next(&game).is_some());
    let mut restored = reload(&game);
    assert!(restored.safe_mode.threat(&restored.mission).is_none());
    restored.key('4').unwrap();
    assert_eq!(restored.mission.world.active_zone(), "bn/start");
    assert!(restored.safe_mode.threat(&restored.mission).is_none());
    restored.safe_mode.ignored.clear();
    assert_eq!(
        restored.safe_mode.threat(&restored.mission).unwrap().0,
        enemy
    );
}

/// A hostile resident in a parked area uses its actual name, zone and id.
/// The same key must acknowledge the entire visible group, but never the
/// camouflaged monster whose terrain is in sight.
#[test]
fn scenario_edge_safety_honors_residents_and_camouflage() {
    let mut game = border();
    let world = &mut game.mission.world;
    let here = world.player();
    let thug = world
        .spawn_npc(
            "thug",
            Point {
                x: here.x - 5,
                y: here.y,
            },
        )
        .unwrap();
    assert!(world.npc(thug).unwrap().hostile);
    let at = Point {
        x: here.x - 15,
        y: here.y,
    };
    world
        .spawn_monster(at, "mon_zombie_soldier_camo_2")
        .unwrap();
    cross(&mut game);
    let world = &game.mission.world;
    let edges = world.visible_edge_creatures(game.mission.scenario_maps().unwrap());
    assert!(edges.iter().any(
        |e| matches!(e.subject, EdgeSubject::Resident(npc) if npc.id == thug && e.distance == 6)
    ));
    assert!(!edges.iter().any(|e| matches!(e.subject, EdgeSubject::Monster {monster, ..} if monster.kind.id() == "mon_zombie_soldier_camo_2")));
    let snapshot = Snapshot::for_web(&game, Default::default(), Language::En);
    let resident = snapshot
        .nearby
        .iter()
        .find(|n| (n.dx, n.dy) == (-6, 0))
        .unwrap();
    assert_eq!(
        (resident.kind, resident.attitude, resident.dist),
        ("npc", "hostile", 6)
    );
    assert!(!snapshot.nearby.iter().any(|n| (n.dx, n.dy) == (-16, 0)));
    let scene = snapshot.scene;
    let hidden = scene.window.unwrap().project([-16, here.y as i16]).unwrap();
    assert!(matches!(
        scene.cell(hidden),
        Some(crate::view::scene::Cell::Shown { .. })
    ));
    assert!(!scene.monsters.iter().any(|m| m.at == hidden));
    let (enemy, _) = game.safe_mode.threat(&game.mission).unwrap();
    assert_eq!(enemy.zone, "bn/start");
    assert_eq!(enemy.index, thug as usize);
    let mut table = Table::new(&game);
    let list = creatures(&mut table, &mut game);
    let key = Key::EdgeNpc([-6, here.y as i16]);
    let row = list.rows.iter().find(|r| r.id == key.id()).unwrap();
    assert_eq!(row.cells[1], resident.name);
    assert_eq!(row.cells[3], "6  W");
    assert!(!list
        .rows
        .iter()
        .any(|r| r.id == Key::EdgeMonster([-16, here.y as i16]).id()));
    game.safe_mode
        .add_rule("human", RuleAttitude::Hostile, 5, false)
        .unwrap();
    assert!(game.safe_mode.threat(&game.mission).is_none());
    let choose = |row, action| Command::Choose {
        panel: "listitems".into(),
        row,
        action,
    };
    let camouflaged = Key::EdgeMonster([-16, here.y as i16]).id();
    table.refused(choose(camouflaged, 'a'), &mut game, Refused::Gone);
    table.done(choose(key.id(), ' '), &mut game);
    table.done(choose(key.id(), 'a'), &mut game);
    assert_eq!(game.safe_mode.rules.last().unwrap().name, "human");
    assert_eq!(game.safe_mode.threat(&game.mission).unwrap().0, enemy);
    table.done(choose(key.id(), 'r'), &mut game);
    assert!(game.safe_mode.threat(&game.mission).is_none());
    game.safe_mode.rules.clear();
    table.press(Input::Esc, &mut game);
    table.done(action("ignore_enemy"), &mut game);
    assert_eq!(game.safe_mode.ignored, BTreeSet::from([enemy]));
    assert!(game.safe_mode.threat(&game.mission).is_none());
}

/// The last glimpse of an enemy does not identify them through an opaque
/// smoke bank. A missing safe-mode field still restores the old off setting.
#[test]
fn scenario_edge_safety_does_not_use_remembered_or_hidden_occupants() {
    let mut game = border();
    let world = &mut game.mission.world;
    let here = world.player();
    let at = Point {
        x: here.x - 5,
        y: here.y,
    };
    world.spawn_tutorial_zombie(at).unwrap();
    assert!(world.remembered(at).is_some());
    assert!(game.safe_mode.threat(&game.mission).is_some());
    game.mission
        .world
        .add_field(here, FieldKind::Smoke, 3)
        .unwrap();
    cross(&mut game);
    let snapshot = Snapshot::for_web(&game, Default::default(), Language::En);
    assert!(!snapshot.nearby.iter().any(|n| (n.dx, n.dy) == (-6, 0)));
    let scene = snapshot.scene;
    let hidden = scene.window.unwrap().project([-6, here.y as i16]).unwrap();
    assert!(matches!(
        scene.cell(hidden),
        Some(crate::view::scene::Cell::Memory { .. })
    ));
    assert!(!scene.monsters.iter().any(|m| m.at == hidden));
    assert!(game.safe_mode.threat(&game.mission).is_none());
    let mut table = Table::new(&game);
    table.done(action("ignore_enemy"), &mut game);
    assert!(game.safe_mode.ignored.is_empty());
    table.done(action("safemode"), &mut game);
    assert!(game.safe_mode.is_empty());
    assert!(!reload(&game).safe_mode.enabled);
}

/// Leave acid on the departure square and cross a clear border. Check both a
/// west arrow and an adjacent map click on return. Only a deliberate manual
/// step may enter the acid, after a yes to the question that Bright Nights asks
/// there, and rejected trials must keep the full world state.
#[test]
fn scenario_edge_safety_checks_auto_travel_for_arrows_and_clicks() {
    use crate::{
        client::{Button, Question},
        web::window::local_command,
    };
    let mut game = border();
    let mut table = Table::new(&game);
    let departure = position(&game);
    let world = &mut game.mission.world;
    world.add_field(world.player(), FieldKind::Acid, 3).unwrap();
    table.done(action("safemode"), &mut game);
    table.done(action("auto_travel_mode"), &mut game);
    table.press(Input::Right, &mut game);
    assert_eq!(
        position(&game),
        [departure[0] + 1, departure[1], departure[2]]
    );
    let world_bytes =
        |game: &Session| serde_json::to_vec(&game.mission.world.snapshot().unwrap()).unwrap();
    let before = world_bytes(&game);
    let commands = game.commands().to_owned();
    let here = Snapshot::for_web(&game, Default::default(), Language::En)
        .scene
        .player
        .at;
    let click = Command::Click {
        x: here.x - 1,
        y: here.y,
        button: Button::Primary,
    };
    for command in [
        Command::Press { key: Input::Left },
        local_command(click, &game, false),
    ] {
        table.done(command, &mut game);
        assert!(world_bytes(&game) == before);
        assert_eq!(game.commands(), commands);
        assert!(game.question.is_none(), "auto travel asks nothing");
    }
    table.done(action("auto_travel_mode"), &mut game);
    table.press(Input::Left, &mut game);
    assert!(matches!(game.question, Some(Question::Step(_))));
    assert!(world_bytes(&game) == before);
    table.press(Input::Char('y'), &mut game);
    assert_eq!(position(&game), departure);
    assert!(game
        .mission
        .world
        .harmful_field(game.mission.world.player()));
}
