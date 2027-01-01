//! Drive the same named actions and list choices as the browser.
use super::*;
use crate::{
    client::{
        status::Status,
        tests::{assert_same, campaign, checkout, shelter, window_shelter, Table},
        Command, Input, Refused,
    },
    controls::panels::tests::reload,
    safe_mode::RuleAttitude,
    view::{panels::current, snapshot::Snapshot, Language},
};
use crt_core::{MapSpec, Point, Survivor, Wave, World, MOVES_PER_TURN};

fn action(id: &str) -> Command {
    Command::Action { id: id.into() }
}

/// An obsolete hotkey must not escape an open panel, a slot prompt, or a
/// legacy session. Save an open menu and take each real movement choice. Each
/// one costs the moves and prints the words of `avatar::set_movement_mode`.
#[test]
fn movement_choices_cost_as_in_bn_and_only_apply_to_the_active_map() {
    let mut old = campaign(Default::default(), None);
    let mut table = Table::new(&old);
    table.refused(action("open_movement"), &mut old, Refused::NotNow);
    assert!(!old.safe_mode.enabled);
    let mut game = shelter();
    let mut table = Table::new(&game);
    let origin = game.mission.world.player();
    table.refused(action("unknown"), &mut game, Refused::NotNow);
    table.slots.select(Some(0));
    table.refused(action("sleep"), &mut game, Refused::NotNow);
    table.slots.select(None);
    let mut spent = 0;
    for (choice, expected, cost, words) in [
        (1, 1, 0, "You start running."),
        (2, 2, 0, "You start walking."),
        (3, 3, 100, "You start crouching."),
        (4, 4, 200, "You go prone from a crouching position."),
        (5, 2, 300, "You get up from the ground."),
        (5, 1, 0, "You start running."),
        (5, 3, 100, "You start crouching."),
        (5, 4, 200, "You go prone from a crouching position."),
    ] {
        table.done(action("open_movement"), &mut game);
        assert_eq!(game.panel().unwrap().id, MOVEMENT.id);
        table.refused(action("sleep"), &mut game, Refused::NotNow);
        let mut resumed = reload(&game);
        assert_same(&game, &resumed, "movement menu");
        table.done(
            Command::Choose {
                panel: MOVEMENT.id.into(),
                row: choice,
                action: '.',
            },
            &mut resumed,
        );
        game = resumed;
        assert_eq!(game.mode, Mode::Move);
        assert_eq!(movement_row(&game.mission.world), expected);
        assert_eq!(game.mission.world.player(), origin);
        spent += u64::from(cost);
        assert_eq!(game.mission.world.elapsed_moves(), spent);
        let shown = Snapshot::new(&game, Status::default(), Language::En);
        assert_eq!(shown.hud.move_cost, Some(cost));
        assert_eq!(shown.messages.last().expect("a message").text, words);
    }
    assert_same(&game, &reload(&game), "selected pace");
}

/// Open the exact page for each action. An escape must not count as waiting,
/// sleeping, installing an implant or selecting a fighting style.
#[test]
fn powers_style_sleep_and_morale_are_independent_prompts() {
    let mut game = shelter();
    let mut table = Table::new(&game);
    for (id, page) in [
        ("bionics", PowersPage::Implants),
        ("mutations", PowersPage::Mutations),
        ("cast_spell", PowersPage::Spells),
    ] {
        if page == PowersPage::Spells && !game.mission.world.magic_enabled() {
            table.refused(action(id), &mut game, Refused::NotNow);
            continue;
        }
        table.done(action(id), &mut game);
        assert_eq!(game.mode, Mode::Powers);
        assert_eq!(game.powers.page, page);
        assert_same(&game, &reload(&game), id);
        table.press(Input::Esc, &mut game);
    }
    table.done(action("pick_style"), &mut game);
    assert_eq!(game.tactics.page, TacticsPage::Styles);
    table.press(Input::Esc, &mut game);
    table.done(action("sleep"), &mut game);
    assert_eq!(game.panel().unwrap().id, "sleep");
    assert_same(&game, &reload(&game), "sleep");
    table.press(Input::Esc, &mut game);
    table.done(action("morale"), &mut game);
    assert_eq!(current(&game, Language::En).unwrap().id, MORALE.id);
    table.press(Input::Esc, &mut game);
    table.done(action("recraft"), &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert!(game.commands().is_empty());
}

/// New survivors start in safe mode. The two control toggles and a deliberate
/// opt-out survive saving, and neither the menus nor the toggles advance time.
#[test]
fn control_modes_round_trip_and_tab_waits_once_on_a_clear_map() {
    let mut game = shelter();
    let mut table = Table::new(&game);
    assert!(game.safe_mode.enabled);
    table.done(action("whitelist_enemy"), &mut game);
    assert_eq!(game.panel().unwrap().id, safe_mode::PANEL.id);
    table.press(Input::Esc, &mut game);
    for id in ["safemode", "auto_travel_mode", "toggle_manual_combat_mode"] {
        table.done(action(id), &mut game);
    }
    assert!(!game.safe_mode.enabled);
    assert!(game.scenario_controls.auto_travel && game.scenario_controls.manual_combat);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    let mut copy = reload(&game);
    assert_same(&game, &copy, "travel, manual combat, safety");
    table.done(action("autoattack"), &mut game);
    table.press(Input::Char('.'), &mut copy);
    assert!(game.mission.world.elapsed_moves() > 0);
    assert_eq!(
        game.mission.world.elapsed_moves(),
        copy.mission.world.elapsed_moves()
    );
    assert_eq!(game.mission.world.player(), copy.mission.world.player());
    assert_eq!(game.commands(), copy.commands());
    assert_same(&game, &reload(&game), "autoattack wait");
}

/// BN shows the moves that the last key was charged, 0 after a load, and the
/// letter of the movement mode. Its log takes in every switched setting and
/// ages by turns. Wait and switch as a player does, then read the snapshot.
#[test]
fn the_sidebar_counts_spent_moves_and_ages_the_messages() {
    use crate::view::{
        marks::Tone,
        snapshot::{Age, Gait},
    };
    let shown = |game: &Session| Snapshot::new(game, Status::default(), Language::En);
    let last = |game: &Session| {
        let line = shown(game).messages.pop().expect("a message");
        (line.text, line.tone, line.age)
    };
    let mut game = shelter();
    let mut table = Table::new(&game);
    assert_eq!(shown(&game).hud.move_cost, Some(0));
    table.press(Input::Char('.'), &mut game);
    assert_eq!(shown(&game).hud.move_cost, Some(MOVES_PER_TURN));
    assert_eq!(shown(&reload(&game)).hud.move_cost, Some(0));

    // A setting costs nothing, and the log names it at once.
    table.done(action("safemode"), &mut game);
    assert_eq!(shown(&game).hud.move_cost, Some(0));
    let off = || "Safe mode OFF!".to_owned();
    assert_eq!(last(&game), (off(), Tone::Info, Age::New));
    table.press(Input::Char('.'), &mut game);
    assert_eq!(last(&game), (off(), Tone::Info, Age::Recent));
    for _ in 0..5 {
        table.press(Input::Char('.'), &mut game);
    }
    assert_eq!(last(&game), (off(), Tone::Info, Age::Old));
    table.done(action("auto_travel_mode"), &mut game);
    assert_eq!(
        last(&game),
        ("Auto travel mode ON!".into(), Tone::Info, Age::New)
    );

    // The browser hides these words of the status line, so they have to follow
    // the chosen movement mode. Safe mode is off here and adds no word.
    for (row, gait, words) in [
        (1, Gait::Run, vec!["Running"]),
        (3, Gait::Crouch, vec!["Crouching", "Walking"]),
        (4, Gait::Prone, vec!["Prone", "Walking"]),
    ] {
        table.done(action("open_movement"), &mut game);
        table.done(
            Command::Choose {
                panel: MOVEMENT.id.into(),
                row,
                action: '.',
            },
            &mut game,
        );
        assert_eq!(shown(&game).hud.gait, gait);
        assert_eq!(shown(&game).hud.status_words, words);
    }
}

/// The log has to use the sentences of BN for what a player does most. Drop
/// an item in the shelter, take it back, open the window beside it and right
/// click a far square. BN names the item and the ground, says nothing about
/// the window and answers the click.
#[test]
fn common_actions_print_the_sentences_of_bn() {
    let last = |game: &Session, language| {
        let shown = Snapshot::new(game, Status::default(), language);
        shown.messages.last().map(|line| line.text.clone())
    };
    let last = |game: &Session| {
        [Language::En, Language::Ko].map(|language| last(game, language).expect("a message"))
    };
    let mut game = window_shelter();
    let mut table = Table::new(&game);
    table.done(action("safemode"), &mut game);
    table.done(action("drop"), &mut game);
    table.press(Input::Right, &mut game);
    table.press(Input::Enter, &mut game);
    let world = &game.mission.world;
    let here = world.player();
    let &[(kind, count)] = world.items_at(here) else {
        panic!("one item on the floor");
    };
    let [en, ko] =
        [Language::En, Language::Ko].map(|language| language.item_name_of(world, kind).to_owned());
    let [text, korean] = last(&game);
    assert_eq!(text, format!("You drop your {en} on the wooden floor."));
    assert!(korean.starts_with(&format!("{ko}(을)를 ")), "{korean}");
    table.done(action("pickup"), &mut game);
    table.press(Input::Right, &mut game);
    table.press(Input::Enter, &mut game);
    assert!(game.mission.world.items_at(here).is_empty());
    let taken = last(&game);
    assert_eq!(
        taken,
        [
            format!("You pick up: {count} {en}"),
            format!("획득: {count}개 {ko}")
        ]
    );
    table.press(Input::Char('6'), &mut game);
    assert_eq!(
        game.mission.last.map(|(outcome, _)| outcome),
        Some(Outcome::Opened)
    );
    assert_eq!(last(&game), taken, "BN says nothing about a window");
    let before = game.mission.world.elapsed_moves();
    let far = crt_core::Point {
        x: here.x - 2,
        y: here.y,
    };
    let click = table.click(far, crate::client::Button::Secondary, &mut game);
    assert!(matches!(click, crate::client::Reply::Done));
    assert_eq!(last(&game)[0], "Nothing relevant here.");
    assert_eq!(game.mission.world.elapsed_moves(), before);
}

/// A key without an action gets two lines from BN, the key with its code and
/// where to see the keys. The browser sends the key that nobody answers. It
/// must cost no time, and text or a control character is no key.
#[test]
fn an_unknown_key_is_named_with_its_code() {
    let mut game = shelter();
    let mut table = Table::new(&game);
    table.done(action("unknown/q"), &mut game);
    for (language, first, second) in [
        (
            Language::En,
            "Unknown command: \"q\" (113)",
            "Press ? at any time to see and edit",
        ),
        (
            Language::Ko,
            "한영키 전환 필요: \"q\" (113)",
            "입력 ? 현재 상황",
        ),
    ] {
        let shown = Snapshot::new(&game, Status::default(), language);
        let [.., name, hint] = shown.messages.as_slice() else {
            panic!("two messages");
        };
        assert_eq!(name.text, first);
        assert!(hint.text.starts_with(second), "{}", hint.text);
    }
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert!(game.commands().is_empty());
    for bad in ["unknown/", "unknown/qq", "unknown/\u{1b}"] {
        assert!(game.scenario_action(bad).is_err(), "{bad:?}");
    }
}

/// BN asks before a step into a fire, onto a creature that ignores the
/// survivor, and not again inside the same kind of field. Put each beside a
/// new survivor, press the direction and answer. A No must change nothing.
#[test]
fn a_dangerous_step_waits_for_an_answer() {
    use crate::client::Question;
    use crt_core::FieldKind;
    let title = |game: &Session| {
        Snapshot::new(game, Status::default(), Language::En)
            .question
            .map(|prompt| prompt.title)
    };
    let yes = |yes| Command::Answer { yes };
    let mut game = shelter();
    let mut table = Table::new(&game);
    table.done(action("safemode"), &mut game);
    let start = game.mission.world.player();
    let (key, to) = "4682"
        .chars()
        .filter_map(|key| {
            Some((
                key,
                start.neighbor(crate::controls::direction_for_key(key)?)?,
            ))
        })
        .find(|&(_, to)| game.mission.world.walk_cost(start, to).is_some())
        .expect("a free square");
    let arrow = match key {
        '4' => Input::Left,
        '6' => Input::Right,
        '8' => Input::Up,
        _ => Input::Down,
    };
    let world = &mut game.mission.world;
    world.add_field(to, FieldKind::Fire, 1).unwrap();
    let before = (
        game.commands().to_owned(),
        game.mission.world.elapsed_moves(),
    );
    for refusal in [Input::Char('n'), Input::Esc, arrow] {
        table.press(arrow, &mut game);
        assert!(matches!(game.question, Some(Question::Step(_))));
        assert_eq!(title(&game).unwrap(), "Really step into fire?");
        table.press(refusal, &mut game);
        assert_eq!(title(&game), None);
        let after = (
            game.commands().to_owned(),
            game.mission.world.elapsed_moves(),
        );
        assert_eq!(before, after, "{refusal:?}");
    }
    table.press(arrow, &mut game);
    table.done(yes(true), &mut game);
    assert_eq!(game.mission.world.player(), to);

    // The way back burns too, but the survivor already stands in a fire.
    let world = &mut game.mission.world;
    world.add_field(start, FieldKind::Fire, 1).unwrap();
    let back = match arrow {
        Input::Left => Input::Right,
        Input::Right => Input::Left,
        Input::Up => Input::Down,
        _ => Input::Up,
    };
    table.press(back, &mut game);
    assert_eq!(game.question, None);
    assert_eq!(game.mission.world.player(), start);

    let mut game = shelter();
    table.done(action("safemode"), &mut game);
    let world = &mut game.mission.world;
    world.spawn_monster(to, "mon_deer").unwrap();
    table.press(arrow, &mut game);
    assert_eq!(title(&game).unwrap(), "You may be attacked!  Proceed?");
    let hp = |game: &Session| {
        game.mission
            .world
            .monsters()
            .iter()
            .map(|m| m.hp)
            .sum::<u16>()
    };
    let unhurt = (hp(&game), game.mission.world.elapsed_moves());
    table.done(yes(false), &mut game);
    assert_eq!((hp(&game), game.mission.world.elapsed_moves()), unhurt);
    table.press(arrow, &mut game);
    table.done(yes(true), &mut game);
    assert!(game.mission.world.elapsed_moves() > unhurt.1);
}

/// Two separate visible zombies must stop repeated attempts until one
/// acknowledgement. A whitelist belongs to the species, an ignore to the
/// individual spawn. The test inserts actors only into this live encounter.
#[test]
fn safe_mode_requires_confirmation_and_ignores_only_the_visible_group() {
    let mut game = shelter();
    let mut table = Table::new(&game);
    let world = &mut game.mission.world;
    let here = world.player();
    let enemies = Direction::ALL
        .into_iter()
        .filter(|&dir| {
            let at = here.neighbor(dir).unwrap();
            world.can_see(at) && world.spawn_monster(at, "mon_zombie").is_ok()
        })
        .take(2)
        .collect::<Vec<_>>();
    assert_eq!(enemies.len(), 2);
    let mut whitelist = Session::new(game.mission.clone());
    for key in [step_key(enemies[0]), '.', step_key(enemies[1])] {
        table.press(Input::Char(key), &mut game);
        assert_eq!(game.mission.world.elapsed_moves(), 0);
        assert!(game.safe_mode.ignored.is_empty());
    }
    table.done(action("ignore_enemy"), &mut game);
    assert_eq!(game.safe_mode.ignored.len(), 2);
    assert!(game.safe_mode.threat(&game.mission).is_none());
    table.done(action("autoattack"), &mut game);
    assert!(game.mission.world.elapsed_moves() > 0);
    assert_eq!(game.mission.world.player(), here);
    whitelist
        .safe_mode
        .add_rule("*", RuleAttitude::Hostile, 0, false)
        .unwrap();
    table.done(action("whitelist_enemy"), &mut whitelist);
    assert!(whitelist.safe_mode.rules.last().unwrap().whitelist);
    assert!(whitelist.safe_mode.threat(&whitelist.mission).is_none());
    assert_eq!(whitelist.mission.world.elapsed_moves(), 0);
}

/// Give a martial artist an adjacent enemy. A prompted strike restores the
/// original attack policy, records only one blow and leaves the hit visible.
#[test]
fn manual_strike_is_local_to_one_action_and_tab_skips_the_prompt() {
    let (data, _) = checkout();
    let mut mission = shelter().mission;
    let spec: MapSpec = serde_json::from_value(serde_json::json!({
        "rows": vec![".".repeat(24); 24], "fill_ter": "t_floor"
    }))
    .unwrap();
    let mut world = World::new(spec.build(data).unwrap(), Point { x: 10, y: 10 }).unwrap();
    world
        .set_survivor(Survivor {
            strength: 20,
            dexterity: 20,
            melee: 10,
            ..Survivor::new(data)
        })
        .unwrap();
    world.enable_injuries().unwrap();
    world.seed_combat(42);
    world.enable_combat().unwrap();
    world.enable_monster_tactics().unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world.enable_lifecycle(42).unwrap();
    world.enable_martial_arts(7, &["style_karate"]).unwrap();
    world.enable_advanced_tactics().unwrap();
    world.enable_combat_effects().unwrap();
    world.enable_weapon_attacks().unwrap();
    world.enable_martial_techniques().unwrap();
    world.enable_martial_selection().unwrap();
    world.set_martial_style(Some("style_karate")).unwrap();
    world
        .spawn_monster(Point { x: 11, y: 10 }, "mon_zombie")
        .unwrap();
    mission.world = world;
    let mut game = Session::new(mission);
    let mut table = Table::new(&game);
    let mut automatic = Session::new(game.mission.clone());
    automatic
        .mission
        .world
        .select_automatic_techniques()
        .unwrap();
    let mut tab = Session::new(automatic.mission.clone());
    for run in [&mut game, &mut automatic, &mut tab] {
        table.done(action("safemode"), run);
        table.done(action("toggle_manual_combat_mode"), run);
    }
    for run in [&mut game, &mut automatic] {
        let previous = run.mission.world.automatic_techniques();
        table.press(Input::Right, run);
        assert_eq!(run.panel().unwrap().id, ATTACK.id);
        assert_eq!(run.mission.world.elapsed_moves(), 0);
        table.press(Input::Esc, run);
        table.press(Input::Right, run);
        table.press(Input::Down, run);
        table.press(Input::Enter, run);
        assert_eq!(run.mode, Mode::Move);
        assert!(run.mission.last.is_some_and(|(_, cost)| cost > 0));
        assert_eq!(run.mission.world.automatic_techniques(), previous);
        assert!(run.mission.world.selected_technique().is_none());
        assert!(run.commands().ends_with("{manual-attack:16:.}"));
    }
    table.done(action("autoattack"), &mut tab);
    assert_eq!(tab.mode, Mode::Move);
    assert!(tab.mission.world.elapsed_moves() > 0);
    assert!(!tab.commands().contains("manual-attack"));
}

/// Select a real zero-rank skill, pause practice, then reload and resume
/// training. The selected row, recorded action and exercise must agree.
#[test]
fn scenario_character_skill_toggle_survives_save_and_replay() {
    let mut game = shelter();
    let mut table = Table::new(&game);
    let initial = game.mission.clone();
    table.press(Input::Char('%'), &mut game);
    table.press(Input::Char(']'), &mut game);
    let skill = "cooking";
    let index = game
        .character_skills()
        .iter()
        .position(|id| *id == skill)
        .unwrap();
    table.done(Command::Scroll { rows: index as i32 }, &mut game);
    assert_eq!(game.character_offset, index);
    table.done(Command::Key { key: 't' }, &mut game);
    assert!(!game.mission.training().unwrap().is_training(skill));
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    let mut restored = reload(&game);
    assert_same(&game, &restored, "skill cursor");
    assert_eq!(restored.mission.world.practice(skill, 10, 10), 0);
    table.press(Input::Esc, &mut game);
    let mut replayed = Session::new(initial);
    replayed.replay(game.commands()).unwrap();
    assert_same(&game, &replayed, "training paused");
    table.done(Command::Key { key: 't' }, &mut restored);
    assert!(restored.mission.training().unwrap().is_training(skill));
    assert!(restored.mission.world.practice(skill, 10, 10) > 0);
    assert!(restored
        .mission
        .world
        .toggle_skill_training("unknown-skill")
        .is_err());
}

/// What: the keys that the warning of the safe mode names do what it says.
/// Why: they toggled running and opened the nearby work (#153). How: put a
/// zombie in sight, try a step, and press each key. Without a warning both
/// keep their old meaning.
#[test]
fn the_keys_of_the_safe_mode_warning_work() {
    let mut start = shelter();
    let world = &mut start.mission.world;
    let here = world.player();
    let free = Direction::ALL.into_iter().find(|&dir| {
        let at = here.neighbor(dir).unwrap();
        world.can_see(at) && world.spawn_monster(at, "mon_zombie").is_ok()
    });
    let step = step_key(free.unwrap());
    let hint = |game: &Session, key| {
        let choices = Language::En.choices(game);
        choices.into_iter().any(|item| item.key == Some(key))
    };
    for key in ['!', '\''] {
        let mut game = Session::new(start.mission.clone());
        let mut table = Table::new(&game);
        table.press(Input::Char(step), &mut game);
        assert!(game.safe_mode_warns());
        assert!(!hint(&game, key), "F1 must not name it for something else");
        let pace = movement_row(&game.mission.world);
        table.press(Input::Char(key), &mut game);
        assert!(!game.safe_mode_warns());
        assert_eq!(game.safe_mode.enabled, key != '!');
        assert_eq!(movement_row(&game.mission.world), pace);
        assert_eq!(game.mode, Mode::Move);
        assert!(hint(&game, '!'));
        table.press(Input::Char('!'), &mut game);
        assert_ne!(movement_row(&game.mission.world), pace);
    }
}
