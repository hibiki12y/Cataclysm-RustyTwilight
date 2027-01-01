//! The windows that copy BN's own screens: what they say, that they cost no
//! time by themselves, and that a spectator does not get the private ones.
use super::*;
use crate::{
    checkpoint,
    client::{status::Status, tests::Table, Command, Input, Reply},
    view::{snapshot::Snapshot, Language},
    web::delta::SceneEncoder,
};
use serde_json::Value;

fn panel(id: &str) -> Command {
    Command::Panel { id: id.into() }
}

/// What the player's browser gets, and what a spectator's browser gets.
fn wires(game: &Session) -> (Value, Value) {
    let snap = Snapshot::for_web(game, Status::default(), Language::En);
    let mut encoder = SceneEncoder::new();
    let mut get = |watch| serde_json::to_value(encoder.encode_for_role(&snap, watch)).unwrap();
    (get(false), get(true))
}

fn texts(lines: &Value) -> Vec<&str> {
    let lines = lines.as_array().map_or(&[][..], Vec::as_slice);
    lines.iter().filter_map(|l| l["text"].as_str()).collect()
}

/// The biker's starting motorcycle is private to its owner. Check both
/// languages and floors through the map keys, then reload a pre-tracking start.
#[test]
fn tracked_starter_is_private_and_respects_older_saves() {
    let (data, maps) = checkout();
    let options = CharacterOptions {
        name: Some("Rider".into()),
        scenario: "wilderness".into(),
        profession: "biker".into(),
        location: Some("sloc_field".into()),
        map_start: true,
        freeform: true,
        ..Default::default()
    };
    let mut game = Session::new(start(data, 42, &options).build(data, Some(maps)).unwrap());
    round_trip(&mut game);
    let mut table = Table::new(&game);
    table.press(Input::Char('m'), &mut game);
    let (player, watch) = wires(&game);
    assert_eq!(
        player["map_notes"]["vehicles"]["names"],
        serde_json::json!(["Motorcycle"])
    );
    assert!(watch.get("map_notes").is_none());
    assert!(!watch["screen"].to_string().contains("Motorcycle"));
    let ko = Snapshot::for_web(&game, Status::default(), Language::Ko);
    assert_eq!(ko.map_notes.unwrap().vehicles.names, ["오토바이"]);
    for (key, expected) in [('O', false), ('O', true), ('>', false), ('<', true)] {
        table.press(Input::Char(key), &mut game);
        let shown = wires(&game).0["map_notes"].get("vehicles").is_some();
        assert_eq!(shown, expected, "{key}");
    }

    let mut old = start(data, 42, &options);
    old.campaign_rules =
        crate::mission::CampaignRules::Wave(crt_core::Wave::of_release("0.284.0").unwrap());
    let mut old = Session::new(old.build(data, Some(maps)).unwrap());
    assert!(old
        .mission
        .world
        .vehicles()
        .any(|v| v.prototype == "motorcycle"));
    assert_eq!(old.mission.world.tracked_vehicles().count(), 0);
    assert!(!String::from_utf8(checkpoint::encode(data, &old).unwrap())
        .unwrap()
        .contains("tracking_on"));
    round_trip(&mut old);
}

/// What: `$` asks before the survivor lies down, and an alarm sets the hours.
/// Why: it once slept at the first key. How: answer no, then set an alarm,
/// and replay the commands from the start.
#[test]
fn sleep_asks_first_and_replays_the_alarm() {
    let mut game = play("evacuee", "unemployed");
    let mut table = Table::new(&game);
    let start = game.mission.world.elapsed_moves();
    let open = |table: &mut Table, game: &mut Session<'static>| {
        table.done(Command::Action { id: "sleep".into() }, game);
        let (player, _) = wires(game);
        assert_eq!(player["list"]["id"], "sleep");
        player["list"]["rows"].as_array().unwrap().len()
    };
    assert!(open(&mut table, &mut game) >= 2);
    table.press(Input::Esc, &mut game);
    assert_eq!(game.mission.world.elapsed_moves(), start);
    assert!(game.commands().is_empty());
    open(&mut table, &mut game);
    table.press(Input::Enter, &mut game);
    if game.mission.world.elapsed_moves() == start {
        table.press(Input::Enter, &mut game);
    }
    assert!(game.mission.world.elapsed_moves() > start);
    let mut copy = play("evacuee", "unemployed");
    copy.replay(game.commands()).unwrap();
    assert_eq!(
        copy.mission.world.elapsed_moves(),
        game.mission.world.elapsed_moves()
    );
}

/// What: "Yes, and save game before sleeping." writes the game as it is before
/// the first second of sleep, from a key and from a click. Why: BN `sleep()`
/// calls `quicksave` before it lies down, and a game that could not be saved
/// must stay awake. How: sleep with S, load the file and compare the clocks,
/// then try again with a directory in the place of the file.
#[test]
fn sleep_can_save_the_game_first() {
    let (data, maps) = checkout();
    let row = |player: &Value| {
        let rows = player["list"]["rows"].as_array().unwrap();
        let row = rows.iter().find(|row| row["cells"][0] == "S").unwrap();
        row["id"].as_u64().unwrap()
    };
    let pick = |row| Command::Choose {
        panel: "sleep".into(),
        row,
        action: '.',
    };
    for enter in [false, true] {
        let mut game = play("evacuee", "unemployed");
        let mut table = Table::new(&game);
        let start = game.mission.world.elapsed_moves();
        table.done(Command::Action { id: "sleep".into() }, &mut game);
        let save = row(&wires(&game).0);
        if enter {
            table.press(Input::Down, &mut game);
            table.press(Input::Enter, &mut game);
        } else {
            table.done(pick(save), &mut game);
        }
        if game.panel().is_some() {
            // The survivor has an alarm clock: no alarm, please.
            assert!(!table.slots.active_path().exists());
            table.press(Input::Enter, &mut game);
        }
        assert!(game.mission.world.elapsed_moves() > start);
        let bytes = std::fs::read(table.slots.active_path()).unwrap();
        let saved = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
        assert_eq!(saved.mission.world.elapsed_moves(), start);
    }
    let mut game = play("evacuee", "unemployed");
    let mut table = Table::new(&game);
    let start = game.mission.world.elapsed_moves();
    std::fs::create_dir(table.slots.active_path()).unwrap();
    table.done(Command::Action { id: "sleep".into() }, &mut game);
    let save = row(&wires(&game).0);
    let mut reply = table.send(pick(save), &mut game);
    if matches!(reply, Reply::Done) {
        reply = table.send(pick(1), &mut game);
    }
    assert!(matches!(reply, Reply::Refused(_)), "{reply:?}");
    assert_eq!(game.mission.world.elapsed_moves(), start);
}

/// What: the look-around window describes the square of the cursor. Why: it
/// must not name terrain that the survivor has never seen, and it holds the
/// survivor's own gear, which a spectator must not get. How: look at the
/// survivor's square, then at one far outside the lit part of the shelter.
#[test]
fn the_look_window_hides_unseen_squares_and_stays_private() {
    let mut game = play("evacuee", "unemployed");
    let mut table = Table::new(&game);
    table.done(panel("look"), &mut game);
    let (player, watch) = wires(&game);
    assert!(player["look_sheet"].is_object());
    assert!(watch.get("look_sheet").is_none());
    let here = player["look_sheet"].to_string();
    assert!(
        here.contains("You (") && here.contains("Move cost"),
        "{here}"
    );
    let world = &game.mission.world;
    let from = world.player();
    let steps = (1..20)
        .find(|&n| {
            let at = Point {
                y: from.y - n,
                ..from
            };
            world.map().at(at).is_some() && !world.sees(from, at) && world.remembered(at).is_none()
        })
        .expect("a dark square to the north");
    for _ in 0..steps {
        table.press(Input::Up, &mut game);
    }
    let (player, _) = wires(&game);
    let there = player["look_sheet"].to_string();
    assert!(there.contains("Unseen."), "{there}");
    assert!(!there.contains("Move cost"), "{there}");
}

/// What: a loaded Bright Nights world has the look window too. Why: it once
/// kept the ordinary sidebar, so nothing on the screen gave the terrain or the
/// move cost of a square. How: look at the survivor's square, then at the next
/// one, use the keys that the window names, and load a save made meanwhile. A
/// spectator gets no window.
#[test]
fn an_imported_world_has_the_look_window() {
    let road = serde_json::json!([["road_ew", 32400]]);
    let mut game = crate::tests::campaign::drawn_ground::imported_with(road, "t_sidewalk");
    let mut table = Table::new(&game);
    table.done(panel("look"), &mut game);
    let (player, watch) = wires(&game);
    assert!(watch.get("look_sheet").is_none());
    let sheet = &player["look_sheet"];
    assert_eq!(sheet["at"], serde_json::json!([-7, -7, 0]));
    let here = texts(&sheet["lines"]);
    assert_eq!(here[0], "road");
    assert_eq!(sheet["lines"][0]["right"][0], "Move cost: 100");
    assert_eq!(here[1], "sidewalk");
    assert!(here.contains(&"You (Kai)"), "{here:?}");

    table.press(Input::Right, &mut game);
    table.press(Input::Char('f'), &mut game);
    let sheet = wires(&game).0["look_sheet"].clone();
    assert_eq!(sheet["at"], serde_json::json!([-6, -7, 0]));
    assert_eq!(sheet["fast"], true);
    let (data, maps) = crate::client::tests::checkout();
    let bytes = checkpoint::encode(data, &game).unwrap();
    let loaded = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(wires(&loaded).0["look_sheet"], sheet);
    table.press(Input::Char('0'), &mut game);
    let sheet = wires(&game).0["look_sheet"].clone();
    assert_eq!(sheet["at"], serde_json::json!([-7, -7, 0]));
    table.press(Input::Char('e'), &mut game);
    let (player, _) = wires(&game);
    let rows = player["list"]["rows"].as_array().unwrap();
    let keys: Vec<_> = rows.iter().map(|row| &row["shortcut"]).collect();
    assert_eq!(keys, ["c", "f", "t"]);
    table.press(Input::Esc, &mut game);
    assert_eq!(wires(&game).0["look_sheet"], sheet);
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
}

/// What: the missions window and the world map's own tiles. Why: both show
/// what the survivor knows. How: open each and compare both browsers.
#[test]
fn missions_and_map_tiles_are_for_the_player_only() {
    let mut game = play("evacuee", "unemployed");
    let mut table = Table::new(&game);
    table.press(Input::Char('m'), &mut game);
    let (player, watch) = wires(&game);
    let tiles = &player["chart_tiles"];
    assert!(tiles.is_object() || tiles.is_array(), "no tiles");
    assert!(watch.get("chart_tiles").is_none());
    table.press(Input::Esc, &mut game);
    table.press(Input::Char('M'), &mut game);
    let (player, watch) = wires(&game);
    assert_eq!(player["journal"]["tabs"].as_array().unwrap().len(), 3);
    assert!(watch.get("journal").is_none());
}

/// Change a generator at turn zero through the implant menu. Its settings
/// must survive repeated replay, retain the selected row and spend no power.
#[test]
fn bionic_settings_follow_the_selected_module_and_replay() {
    let (data, maps) = checkout();
    let options = CharacterOptions {
        name: Some("Jin".into()),
        scenario: "evacuee".into(),
        profession: "unemployed".into(),
        bionics: vec!["bio_batteries".into(), "bio_power_storage".into()],
        map_start: true,
        freeform: true,
        ..Default::default()
    };
    let initial = start(data, 42, &options).build(data, Some(maps)).unwrap();
    let state = |s: &Session| serde_json::to_value(s.mission.world.snapshot().unwrap()).unwrap();
    let replayed = |s: &Session| {
        let mut same = Session::new(initial.clone());
        same.replay(s.commands()).unwrap();
        assert_eq!(s.commands(), same.commands());
        assert_eq!(state(s), state(&same));
    };
    let resume = |s: &Session| {
        let saved = checkpoint::encode(data, s).unwrap();
        let loaded = checkpoint::decode_with_maps(&saved, data, maps).unwrap();
        assert_eq!(s.commands(), loaded.commands());
        assert_eq!(s.powers, loaded.powers);
        assert!(saved == checkpoint::encode(data, &loaded).unwrap());
        loaded
    };
    let mut s = Session::new(initial.clone());
    let mut player = Table::new(&s);
    player.done(
        Command::Action {
            id: "bionics".into(),
        },
        &mut s,
    );
    let snapshot = |s: &Session| Snapshot::for_web(s, Default::default(), Language::En);
    let index = s.powers.index;
    let before = state(&s);
    assert!(snapshot(&s)
        .scene
        .ids
        .iter()
        .any(|id| id == "mutation_bio_batteries"));
    player.type_keys("A0", &mut s);
    assert!(s.commands().is_empty());
    for key in ['S', 'H', 'A', 't'] {
        player.done(Command::Key { key }, &mut s);
        assert_eq!(s.powers.choosing_start, key == 'A');
        if key == 'A' {
            s = resume(&s);
        }
        assert_eq!(s.powers.index, index);
        assert_eq!(s.mode, crate::controls::Mode::Powers);
    }
    let snap = snapshot(&s);
    assert!(!snap
        .scene
        .ids
        .iter()
        .any(|id| id == "mutation_bio_batteries"));
    let shown = snap.powers.unwrap();
    assert_eq!(shown.rows[index].sort_power, Some(-1000));
    for language in [Language::Ko, Language::En] {
        let view = crate::view::View {
            language,
            color: false,
        };
        for (cols, rows) in [(56, 21), (80, 24)] {
            let screen = view.frame(&s, cols, rows);
            assert!(
                screen.contains(language.text("시동 25%", "start 25%")),
                "{screen}"
            );
        }
    }
    let (_, watch) = wires(&s);
    assert!(watch.get("powers").is_none());
    let notes = &shown.rows[index].notes;
    assert!(notes.iter().any(|n| n == "(hidden)"), "{notes:?}");
    assert!(
        notes.iter().any(|n| n == "(auto start < 25 %)"),
        "{notes:?}"
    );
    assert!(!notes.iter().any(|n| n == "(fuel saving ON)"));
    assert_eq!(s.mission.world.elapsed_moves(), 0);
    assert!(!s.mission.world.bionic_active("bio_batteries"));
    assert_ne!(before, state(&s));
    replayed(&s);
    s = resume(&s);
    player.type_keys("ASH", &mut s);
    assert_eq!(before, state(&s));
    player.done(Command::Back {}, &mut s);
    player.type_keys(".", &mut s);
    replayed(&s);
}

/// What: the bionics window. Why: BN splits switches from passive modules and
/// lists what each one costs; its state is private. How: a survivor with a
/// battery and a switch opens the page, and every row leads to its implant.
#[test]
fn the_bionics_window_lists_each_implant_once() {
    let (data, maps) = checkout();
    let options = CharacterOptions {
        name: Some("Robin".into()),
        map_start: true,
        freeform: true,
        bionics: vec!["bio_ears".into(), "bio_power_storage".into()],
        ..Default::default()
    };
    let mut game = Session::new(start(data, 42, &options).build(data, Some(maps)).unwrap());
    let mut table = Table::new(&game);
    table.done(
        Command::Action {
            id: "bionics".into(),
        },
        &mut game,
    );
    let (player, watch) = wires(&game);
    assert!(watch.get("powers").is_none());
    let sheet = &player["powers"];
    assert_eq!(sheet["kind"], "bionics", "{:?}", game.mode);
    assert_eq!(sheet["power"][1], "100kJ");
    let rows = sheet["rows"].as_array().unwrap();
    let names: Vec<_> = game
        .mission
        .world
        .installed_bionics()
        .map(|(b, _)| Language::En.bionic_name(data, &b.id).to_owned())
        .collect();
    assert_eq!(rows.len(), names.len());
    for (at, (row, name)) in rows.iter().zip(&names).enumerate() {
        assert_eq!(row["at"], at);
        assert!(row["name"].as_str().unwrap().starts_with(name.as_str()));
    }
    let active = |on| rows.iter().filter(|row| row["active"] == on).count();
    assert!(active(true) > 0 && active(false) > 0);
}

/// What: the Sort Armor columns. Why: BN shows the figures of the garment, the
/// burden of every part and what lies on it. How: all three at the start.
#[test]
fn the_armor_window_has_the_columns_of_bn() {
    let mut game = play("evacuee", "unemployed");
    let mut table = Table::new(&game);
    table.done(panel("armor-layers"), &mut game);
    let (player, _) = wires(&game);
    let list = &player["list"];
    let middle = texts(&list["rows"][0]["lines"]);
    for caption in [
        "  [Properties]",
        "    Warmth:",
        "  [Protection]",
        "    Fire:",
    ] {
        assert!(middle.contains(&caption), "{caption}: {middle:?}");
    }
    let side = texts(&list["side"]);
    assert_eq!(side[0], "Torso:");
    assert!(side.contains(&"Head:") && side.iter().any(|text| text.starts_with("  ")));
    assert_eq!(
        texts(&list["foot"])[..2],
        ["Encumbrance and Warmth", "Head"]
    );
}

/// What: achievements say what is left to do, the open ones first. Why: BN
/// prints the target and the count. How: the list of a new game.
#[test]
fn achievements_name_their_goals_and_open_ones_come_first() {
    let mut game = play("evacuee", "unemployed");
    let mut table = Table::new(&game);
    table.done(panel("scoreboard"), &mut game);
    let (player, _) = wires(&game);
    let rows = player["list"]["rows"].as_array().unwrap();
    let all: Vec<_> = rows.iter().map(|row| texts(&row["lines"])).collect();
    assert!(!all.is_empty() && all.iter().all(|lines| lines.len() > 1));
    let goals = all.concat().join("\n");
    assert!(goals.contains("Kill at least 1 zombie (0/1)"), "{goals}");
}

/// What: a new game opens with its scenario in the log, at an age that grows.
/// Why: BN does so, and the line needs no place in the save. How: count the
/// saved messages, wait a turn and compare.
#[test]
fn the_scenario_opens_the_log_without_entering_the_save() {
    let mut game = play("evacuee", "unemployed");
    let (player, watch) = wires(&game);
    let first = &player["messages"][0];
    assert_eq!((&first["id"], &first["at"]), (&0.into(), &0.into()));
    assert!(first["text"].as_str().unwrap().contains("shelter"));
    assert_eq!(player["log_now"], 0);
    assert!(watch.get("log_now").is_none());
    assert!(game.visible_messages().all(|(id, _)| id != 0));
    game.key('.').unwrap();
    assert_eq!(wires(&game).0["log_now"], 1);
    round_trip(&mut game);
}

/// What: a survivor whose pockets are too small is told what fell down.
/// Why: the gear lies on the ground without a word otherwise, and BN says so.
/// How: start one with and one without room, read the first message in both
/// languages, then load the game and compare the saves.
#[test]
fn gear_without_room_is_named_at_the_start() {
    let told = |game: &Session| {
        let words = |language| {
            let first = game.visible_messages().next();
            first.map(|(_, entry)| entry.message.text(language).to_owned())
        };
        (words(Language::Ko), words(Language::En))
    };
    assert_eq!(told(&play("evacuee", "unemployed")), (None, None));
    // The starting tile in shelter_2 is a bench on a wooden floor.
    let (ko, en) = told(&play("evacuee", "rancher"));
    assert_eq!(ko.unwrap(), "몇몇 물품이 벤치(으)로 굴러떨어졌습니다.");
    assert_eq!(en.unwrap(), "Some items tumble to the bench.");
    let mut game = play("evacuee", "gunslinger");
    let world = &game.mission.world;
    let here = world.map().at(world.player()).unwrap();
    assert_eq!(here.terrain.id, "t_floor");
    assert_eq!(here.furniture.unwrap().id, "f_bench");
    let ground = game.mission.tumbled();
    assert!(!ground.is_empty());
    for &id in ground {
        assert_eq!(world.instance(id).unwrap().position, Some(world.player()));
    }
    let (ko, en) = told(&game);
    assert_eq!(ko.unwrap(), "마구(이)가 벤치(으)로 굴러떨어졌습니다.");
    assert_eq!(en.unwrap(), "Your horse tack tumbles to the bench.");
    round_trip(&mut game);
}

/// Start the shelter survivor's first sleep attempt through the two bedtime prompts.
fn try_sleep(game: &mut Session<'static>, alarm_row: u64) -> Table {
    let mut table = Table::new(game);
    table.done(Command::Action { id: "sleep".into() }, game);
    table.press(Input::Enter, game);
    table.done(
        Command::Choose {
            panel: "sleep".into(),
            row: alarm_row,
            action: '.',
        },
        game,
    );
    table
}

/// An attempt can pause without any sleep. Check the log at the first
/// question, after reloading and after getting up, then replay the answers.
#[test]
fn sleep_attempt_log_survives_stopping_and_reloading() {
    let (data, maps) = checkout();
    let mut game = play("evacuee", "unemployed");
    let mut table = try_sleep(&mut game, 1);
    let check = |game: &Session| {
        let (_, entry) = game.visible_messages().next().unwrap();
        assert_eq!(entry.at, u64::from(1_800 * crt_core::MOVES_PER_TURN));
        for language in [Language::Ko, Language::En] {
            let attempt = language.text("잠이 오지 않아 뒤척입니다…", "You toss and turn…");
            let text = entry.message.text(language);
            assert!(
                text.starts_with(attempt) && text.ends_with("1800.00 s"),
                "{text}"
            );
        }
        let (player, _) = wires(game);
        assert_eq!(
            player["messages"][1]["text"],
            entry.message.text(Language::En)
        );
    };
    assert!(game.mission.world.sleep_question());
    assert!(game.mission.world.sleep_report().is_none());
    check(&game);
    let saved = checkpoint::encode(data, &game).unwrap();
    let mut resumed = checkpoint::decode_with_maps(&saved, data, maps).unwrap();
    check(&resumed);
    table.press(Input::Char('S'), &mut resumed);
    assert!(!resumed.mission.world.sleep_question());
    check(&resumed);
    let mut replay = play("evacuee", "unemployed");
    replay.replay(resumed.commands()).unwrap();
    crate::client::tests::assert_same(&replay, &resumed, "stopped sleep attempt");
}

/// A morning alarm can ring before the survivor falls asleep. Continue
/// without more questions and check that neither language reports a wake.
#[test]
fn sleep_attempt_log_agrees_with_an_alarm_before_sleep() {
    let mut game = play("evacuee", "unemployed");
    let mut table = try_sleep(&mut game, 3);
    table.press(Input::Char('C'), &mut game);
    let report = game.mission.world.sleep_report().unwrap();
    assert_eq!(report.ended, Some(crt_core::Wake::Alarm));
    assert!(!report.slept);
    for language in [Language::Ko, Language::En] {
        let alarm = language.text(
            "알람이 울립니다. 한숨도 자지 못했습니다.",
            "Your alarm goes off and you haven't slept a wink.",
        );
        let woke = language.text("잠에서 깼습니다.", "Woke up.");
        let lines = || {
            game.visible_messages()
                .map(|(_, entry)| entry.message.text(language))
        };
        assert!(lines().any(|text| text == alarm));
        assert!(!lines().any(|text| text.contains(woke)));
    }
}

/// Closing the alarm list must not close the question opened by the first
/// half hour. Each new question starts on Get up, even after the old 'a'
/// command chose Keep trying. Replay those answers without another turn.
#[test]
fn sleep_retry_opens_at_each_half_hour() {
    let half_hour = u64::from(1_800 * crt_core::MOVES_PER_TURN);
    for alarm in [1, 3] {
        let mut game = play("evacuee", "unemployed");
        let mut table = try_sleep(&mut game, alarm);
        for (check, answer) in [(1, 2), (2, 1)] {
            assert_eq!(game.mission.world.elapsed_moves(), check * half_hour);
            let (player, _) = wires(&game);
            assert_eq!(player["list"]["id"], "sleep-question");
            assert_eq!(player["list"]["rows"].as_array().unwrap().len(), 3);
            assert_eq!(player["list"]["rows"][0]["selected"], true);
            table.done(
                Command::Choose {
                    panel: "sleep-question".into(),
                    row: answer,
                    action: 'a',
                },
                &mut game,
            );
        }
        assert_eq!(game.mission.world.elapsed_moves(), 2 * half_hour);
        assert!(!game.mission.world.sleep_question());
        assert!(game.panel().is_none());
        let mut replay = play("evacuee", "unemployed");
        replay.replay(game.commands()).unwrap();
        crate::client::tests::assert_same(&replay, &game, "legacy sleep answers");
    }
}

/// Old saves could leave the attempt waiting on the map. Load that state,
/// save again with another answer highlighted, then verify that getting up
/// removes the question even after a reload.
#[test]
fn sleep_retry_restores_the_missing_question_but_keeps_an_open_selection() {
    let (data, maps) = checkout();
    let reload = |game: &Session| {
        let bytes = checkpoint::encode(data, game).unwrap();
        let loaded = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
        assert_eq!(loaded.commands(), game.commands());
        assert_eq!(
            loaded.mission.world.elapsed_moves(),
            game.mission.world.elapsed_moves()
        );
        loaded
    };
    let mut game = play("evacuee", "unemployed");
    let mut table = try_sleep(&mut game, 1);
    assert!(game.mission.world.sleep_question());
    game.cancel(); // Reproduce the map stored by earlier releases.
    let mut loaded = reload(&game);
    assert_eq!(wires(&loaded).0["list"]["id"], "sleep-question");
    table.done(panel("look"), &mut game);
    assert!(wires(&reload(&game)).0["look_sheet"].is_object());
    table.press(Input::Down, &mut loaded);
    let mut resumed = reload(&loaded);
    assert_eq!(wires(&resumed).0["list"]["rows"][1]["selected"], true);
    table.press(Input::Up, &mut resumed);
    table.press(Input::Char('a'), &mut resumed);
    let awake = reload(&resumed);
    assert!(!awake.mission.world.sleep_question());
    assert!(awake.panel().is_none());
}

fn near_zombie() -> Session<'static> {
    let mut game = play("evacuee", "unemployed");
    let here = game.mission.world.player();
    let at = Point {
        y: here.y + 2,
        ..here
    };
    assert!(game.mission.world.can_see(at));
    game.mission.world.spawn_tutorial_zombie(at).unwrap();
    game
}

/// A nearby zombie should pause the attempt before the first roll. Reload
/// the warning, stop without spending time and check the log on the map.
#[test]
fn sleep_danger_asks_before_ending_the_attempt() {
    let mut game = near_zombie();
    let mut table = try_sleep(&mut game, 1);
    let (data, maps) = checkout();
    let saved = checkpoint::encode(data, &game).unwrap();
    let mut resumed = checkpoint::decode_with_maps(&saved, data, maps).unwrap();
    for game in [&game, &resumed] {
        let (player, _) = wires(game);
        let list = &player["list"];
        assert_eq!(list["id"], "interrupted");
        assert_eq!(
            list["title"],
            "The zombie is dangerously close! Stop trying to fall asleep?"
        );
        let keys: Vec<_> = list["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["cells"][0].as_str().unwrap())
            .collect();
        assert_eq!(keys, ["Y", "N", "M", "I"]);
        let ko = crate::view::panels::current(game, Language::Ko).unwrap();
        assert!(
            ko.title.ends_with("잠 청하기(을)를 멈춥니까?"),
            "{}",
            ko.title
        );
        assert!(game.mission.world.sleep_report().is_none());
    }
    let at = resumed.mission.world.elapsed_moves();
    table.press(Input::Char('y'), &mut resumed);
    let game = resumed;
    assert_eq!(game.mission.world.elapsed_moves(), at);
    assert_eq!(game.commands(), "{sleep:1:.}{interrupted:1:.}");
    let saved = checkpoint::encode(data, &game).unwrap();
    let resumed = checkpoint::decode_with_maps(&saved, data, maps).unwrap();
    for game in [&game, &resumed] {
        let world = &game.mission.world;
        let report = world.sleep_report().unwrap();
        assert_eq!(report.ended, Some(crt_core::Wake::Danger));
        assert!(!report.slept);
        assert!(!world.sleep_question());
        assert_eq!(game.mode, crate::controls::Mode::Move);
        let (_, entry) = game.visible_messages().next().unwrap();
        assert_eq!(entry.at, world.elapsed_moves());
        for language in [Language::Ko, Language::En] {
            assert_eq!(
                entry.message.text(language),
                language.text(
                    "위험을 느껴 잠을 청하다 그만뒀습니다.",
                    "You sense danger and stop trying to sleep.",
                )
            );
        }
    }
}

/// No keeps the alarm and the original attempt. Ignore then permits the
/// zombie to get close, but a real injury can still end the attempt.
#[test]
fn sleep_danger_continues_and_ignores_only_this_threat() {
    let mut game = near_zombie();
    let mut table = try_sleep(&mut game, 3);
    let first = game.mission.world.elapsed_moves();
    let alarm = game.mission.world.alarm_at().unwrap();
    table.press(Input::Char('n'), &mut game);
    assert_eq!(
        game.mission.world.elapsed_moves(),
        first + u64::from(crt_core::MOVES_PER_TURN)
    );
    assert_eq!(game.mission.world.alarm_at(), Some(alarm));
    assert!(game.mission.world.sleep_danger());
    assert_eq!(game.panel().unwrap().id, "interrupted");
    assert_eq!(game.commands(), "{sleep:3:.}{interrupted:2:.}");
    table.press(Input::Char('I'), &mut game);
    assert!(!game.mission.world.sleep_question());
    assert!(game.scenario_controls.ignored_distractions.is_empty());
    assert_eq!(
        game.mission.world.sleep_report().unwrap().ended,
        Some(crt_core::Wake::Hurt)
    );
    // The survivor never slept, so the log must not say that pain woke them.
    let told = |language| {
        let entries = game.visible_messages();
        let said = entries.map(|(_, entry)| entry.message.text(language).to_owned());
        said.collect::<Vec<_>>()
    };
    assert!(told(Language::En).contains(&"You get hurt and stop trying to sleep.".to_owned()));
    assert!(told(Language::Ko).contains(&"다쳐서 잠을 청하다 그만뒀습니다.".to_owned()));
    assert_eq!(
        game.commands(),
        "{sleep:3:.}{interrupted:2:.}{interrupted:4:.}"
    );
    let mut replay = near_zombie();
    replay.replay(game.commands()).unwrap();
    crate::client::tests::assert_same(&replay, &game, "continue and ignore");
}

/// Opening the manager stops now. Turn off the nearby-enemy rule, start
/// again and replay both attempts, including the persistent preference.
#[test]
fn sleep_danger_manager_stops_and_remembers_its_setting() {
    let mut game = near_zombie();
    let mut table = try_sleep(&mut game, 1);
    let first = game.mission.world.elapsed_moves();
    table.press(Input::Char('M'), &mut game);
    assert_eq!(game.mission.world.elapsed_moves(), first);
    assert_eq!(game.panel().unwrap().id, "distractions");
    assert!(!game.mission.world.sleep_question());
    assert_eq!(
        game.mission.world.sleep_report().unwrap().ended,
        Some(crt_core::Wake::Danger)
    );
    table.done(
        Command::Choose {
            panel: "distractions".into(),
            row: 5,
            action: '.',
        },
        &mut game,
    );
    table.press(Input::Esc, &mut game);
    let _table = try_sleep(&mut game, 1);
    assert!(!game.mission.world.sleep_danger());
    assert!(game.mission.world.elapsed_moves() > first);
    assert_eq!(
        game.mission.world.sleep_report().unwrap().ended,
        Some(crt_core::Wake::Hurt)
    );
    let mut replay = near_zombie();
    replay.replay(game.commands()).unwrap();
    crate::client::tests::assert_same(&replay, &game, "managed sleep");
}

/// The terminal also offers a numbered sleep. Try it with and without an
/// alarm, replay an answer and compare with the former unanswered command.
#[test]
fn sleep_danger_applies_to_numbered_scenario_sleeps() {
    for keys in ["~z1", "~za3"] {
        let mut game = near_zombie();
        let mut table = Table::new(&game);
        table.type_keys(keys, &mut game);
        assert_eq!(game.panel().unwrap().id, "interrupted");
        assert_eq!(game.commands(), keys);
        table.press(Input::Char('Y'), &mut game);
        let mut replay = near_zombie();
        replay.replay(game.commands()).unwrap();
        crate::client::tests::assert_same(&replay, &game, keys);
        let mut old = near_zombie();
        old.replay(keys).unwrap();
        assert_eq!(
            old.mission.world.elapsed_moves(),
            game.mission.world.elapsed_moves()
        );
        assert_eq!(
            old.mission.world.sleep_report(),
            game.mission.world.sleep_report()
        );
        assert!(!old.mission.world.sleep_question());
    }
}

/// Prior histories have no answer after the bedtime choice. Play one and
/// check that it still reports the original stop on the same turn.
#[test]
fn sleep_danger_keeps_old_recordings_stopped() {
    let mut game = near_zombie();
    game.replay("{sleep:1:.}").unwrap();
    assert_eq!(game.commands(), "{sleep:1:.}");
    assert_eq!(
        game.mission.world.elapsed_moves(),
        u64::from(crt_core::MOVES_PER_TURN)
    );
    assert_eq!(
        game.mission.world.sleep_report().unwrap().ended,
        Some(crt_core::Wake::Danger)
    );
    assert!(game.scenario_controls.interrupted.is_none());
    assert!(!game.mission.world.sleep_question());
    assert_eq!(
        game.visible_messages()
            .next()
            .unwrap()
            .1
            .message
            .text(Language::En),
        "You sense danger and stop trying to sleep."
    );
    game.replay(".").unwrap();
    assert!(!game.mission.world.sleep_danger());
}

/// Enter and a typed period must submit the highlighted answer. Resume the
/// second row from a checkpoint, try again, then get up without moving the
/// cursor at the next question.
#[test]
fn sleep_answer_keys_use_the_resumed_selection() {
    let (data, maps) = checkout();
    let mut game = play("evacuee", "unemployed");
    let mut table = try_sleep(&mut game, 1);
    table.press(Input::Down, &mut game);
    let saved = checkpoint::encode(data, &game).unwrap();
    let mut resumed = checkpoint::decode_with_maps(&saved, data, maps).unwrap();
    table.press(Input::Enter, &mut resumed);
    assert_eq!(resumed.commands(), "{sleep:1:.}{sleep-question:2:.}");
    assert_eq!(
        resumed.mission.world.elapsed_moves(),
        u64::from(3_600 * crt_core::MOVES_PER_TURN)
    );
    assert_eq!(wires(&resumed).0["list"]["id"], "sleep-question");
    table.press(Input::Char('.'), &mut resumed);
    assert!(resumed.panel().is_none());
    assert!(!resumed.mission.world.sleep_question());
    assert!(resumed.commands().ends_with("{sleep-question:1:.}"));
}

/// BN asks a new question after c. Restore an unanswered third row, press c,
/// compare the new question with a replay, then get up with Enter.
#[test]
fn sleep_retry_defaults_to_get_up_after_a_shortcut() {
    let (data, maps) = checkout();
    let mut game = play("evacuee", "unemployed");
    let mut table = try_sleep(&mut game, 1);
    table.press(Input::End, &mut game);
    let saved = checkpoint::encode(data, &game).unwrap();
    let mut resumed = checkpoint::decode_with_maps(&saved, data, maps).unwrap();
    assert_eq!(wires(&resumed).0["list"]["rows"][2]["selected"], true);
    table.press(Input::Char('c'), &mut resumed);
    assert_eq!(wires(&resumed).0["list"]["rows"][0]["selected"], true);
    let mut replay = play("evacuee", "unemployed");
    replay.replay(resumed.commands()).unwrap();
    crate::client::tests::assert_same(&replay, &resumed, "next sleep question");
    table.press(Input::Enter, &mut resumed);
    assert_eq!(
        resumed.commands(),
        "{sleep:1:.}{sleep-question:2:.}{sleep-question:1:.}"
    );
    assert_eq!(
        resumed.mission.world.elapsed_moves(),
        u64::from(3_600 * crt_core::MOVES_PER_TURN)
    );
    assert!(!resumed.mission.world.sleep_question());
    assert!(resumed.panel().is_none());
}

/// A click or tap sends the command on the displayed row. Check all three
/// rows and use the unselected third one to continue straight to the alarm.
#[test]
fn sleep_answer_rows_commit_on_the_first_tap() {
    let mut game = play("evacuee", "unemployed");
    let mut table = try_sleep(&mut game, 3);
    let (player, _) = wires(&game);
    let rows = player["list"]["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    for row in rows {
        assert_eq!(row["command"]["action"], ".");
        assert_eq!(row["command"]["row"], row["id"]);
    }
    let tap = serde_json::from_value(rows[2]["command"].clone()).unwrap();
    table.done(tap, &mut game);
    assert_eq!(game.commands(), "{sleep:3:.}{sleep-question:3:.}");
    assert_eq!(
        game.mission.world.elapsed_moves(),
        u64::from(10_800 * crt_core::MOVES_PER_TURN)
    );
    assert!(game.panel().is_none());
}

/// A stale click cannot answer for a row hidden by a filter. Reject it
/// and an unsupported action without a turn, then replay the old 'a' choice.
#[test]
fn sleep_answer_refuses_hidden_rows_and_replays_the_old_key() {
    use crate::client::Refused;
    let mut game = play("evacuee", "unemployed");
    let mut table = try_sleep(&mut game, 1);
    let pick = |row, action| Command::Choose {
        panel: "sleep-question".into(),
        row,
        action,
    };
    table.type_keys("/get up", &mut game);
    table.press(Input::Enter, &mut game);
    assert_eq!(wires(&game).0["list"]["rows"].as_array().unwrap().len(), 1);
    table.refused(pick(2, '.'), &mut game, Refused::Gone);
    table.refused(pick(1, 'x'), &mut game, Refused::NotNow);
    assert_eq!(game.commands(), "{sleep:1:.}");
    table.press(Input::Char('a'), &mut game);
    assert_eq!(game.commands(), "{sleep:1:.}{sleep-question:1:a}");
    table.refused(pick(1, '.'), &mut game, Refused::Gone);
    let mut replay = play("evacuee", "unemployed");
    replay.replay(game.commands()).unwrap();
    crate::client::tests::assert_same(&replay, &game, "legacy sleep answer");
}

/// A resumed question may point at a different answer. Compare each BN
/// letter with tapping its own row, including the next prompt and the alarm.
#[test]
fn sleep_shortcuts_answer_the_named_row_after_reload() {
    let (data, maps) = checkout();
    let mut game = play("evacuee", "unemployed");
    let mut table = try_sleep(&mut game, 3);
    for (key, row, seconds) in [('S', 1, 1_800), ('c', 2, 3_600), ('C', 3, 10_800)] {
        table.press(
            if key == 'S' { Input::Down } else { Input::Home },
            &mut game,
        );
        let saved = checkpoint::encode(data, &game).unwrap();
        let load = || checkpoint::decode_with_maps(&saved, data, maps).unwrap();
        let mut expected = load();
        let mut resumed = load();
        table.done(
            Command::Choose {
                panel: "sleep-question".into(),
                row,
                action: '.',
            },
            &mut expected,
        );
        table.press(Input::Char(key), &mut resumed);
        assert_eq!(
            resumed.mission.world.elapsed_moves(),
            u64::from(seconds * crt_core::MOVES_PER_TURN)
        );
        assert_eq!(resumed.mission.world.sleep_question(), key == 'c');
        crate::client::tests::assert_same(&resumed, &expected, key);
    }
}

/// Editing and a restart confirmation must consume the letters first.
/// A hidden shortcut cannot accept the highlighted choice as a fallback.
#[test]
fn sleep_shortcuts_respect_the_editor_prompt_and_filter() {
    use crate::client::Refused;
    let mut game = play("evacuee", "unemployed");
    let mut table = try_sleep(&mut game, 1);
    table.type_keys("/ScC", &mut game);
    assert_eq!(game.text_field().unwrap().text, "ScC");
    table.press(Input::Esc, &mut game);
    table.done(Command::Restart {}, &mut game);
    table.press(Input::Char('S'), &mut game);
    assert!(game.question.is_none());
    table.press(Input::Char('s'), &mut game);
    assert_eq!(wires(&game).0["list"]["rows"][1]["selected"], true);
    table.type_keys("/get up", &mut game);
    table.press(Input::Enter, &mut game);
    for key in ['c', 'C'] {
        table.refused(Command::Key { key }, &mut game, Refused::Gone);
    }
    assert_eq!(game.commands(), "{sleep:1:.}");
    game.key('S').unwrap();
    assert_eq!(game.commands(), "{sleep:1:.}{sleep-question:1:.}");
}

/// Keep case visible next to each translated answer on a small terminal
/// and in the same web rows that carry the clickable commands.
#[test]
fn sleep_shortcuts_are_visible_beside_the_answers() {
    let mut game = play("evacuee", "unemployed");
    let _table = try_sleep(&mut game, 1);
    let (player, _) = wires(&game);
    for language in [Language::Ko, Language::En] {
        let view = crate::view::View {
            language,
            color: false,
        };
        let frame = view.frame(&game, 56, 21);
        let rows = [
            ("S", language.text("그만두고 일어납니다", "Get up")),
            ("c", language.text("계속 잠을 청합니다", "Keep trying")),
            (
                "C",
                language.text(
                    "다시 묻지 않고 계속합니다",
                    "Keep trying and do not ask again",
                ),
            ),
        ];
        for (i, (key, text)) in rows.into_iter().enumerate() {
            assert_eq!(player["list"]["rows"][i]["cells"][0], key);
            assert!(
                frame
                    .lines()
                    .any(|line| line.trim_end().ends_with(&format!("{key}  {text}"))),
                "{frame}"
            );
        }
    }
}

/// BN cancels the attempt on Escape even if the cursor points at Continue.
/// Compare with Get up, then reload and replay to catch a pending question.
#[test]
fn sleep_escape_gets_up_without_advancing_the_clock() {
    use crate::client::tests::assert_same;
    let (data, maps) = checkout();
    let mut game = play("evacuee", "unemployed");
    let mut table = try_sleep(&mut game, 1);
    table.press(Input::Down, &mut game);
    let pending = checkpoint::encode(data, &game).unwrap();
    let mut expected = checkpoint::decode_with_maps(&pending, data, maps).unwrap();
    table.press(Input::Home, &mut expected);
    table.press(Input::Enter, &mut expected);
    let now = game.mission.world.elapsed_moves();
    let actions = game.action_number();
    table.press(Input::Esc, &mut game);
    assert!(!game.mission.world.sleep_question());
    assert_eq!(game.mission.world.elapsed_moves(), now);
    assert_eq!(game.action_number(), actions + 1);
    assert_eq!(game.commands(), "{sleep:1:.}{sleep-question:1:.}");
    assert_same(&game, &expected, "Escape and Get up");

    let saved = checkpoint::encode(data, &game).unwrap();
    let resumed = checkpoint::decode_with_maps(&saved, data, maps).unwrap();
    assert!(resumed.panel().is_none());
    assert_same(&resumed, &game, "reload after Escape");
    let mut replay = play("evacuee", "unemployed");
    replay.replay(game.commands()).unwrap();
    assert_same(&replay, &game, "replay after Escape");
}

/// An editor or a confirmation owns its own Escape. Once back on the
/// question, even a filter hiding Get up must let the Back button stop it.
#[test]
fn sleep_escape_closes_the_top_prompt_only() {
    let mut game = play("evacuee", "unemployed");
    let mut table = try_sleep(&mut game, 3);
    let now = game.mission.world.elapsed_moves();
    table.type_keys("/keep", &mut game);
    table.press(Input::Esc, &mut game);
    assert!(game.text_field().is_none());
    assert_eq!(wires(&game).0["list"]["id"], "sleep-question");
    table.done(Command::Restart {}, &mut game);
    assert!(game.question.is_some());
    table.press(Input::Esc, &mut game);
    assert!(game.question.is_none());
    assert_eq!(wires(&game).0["list"]["id"], "sleep-question");
    assert_eq!(game.commands(), "{sleep:3:.}");

    table.type_keys("/keep", &mut game);
    table.press(Input::Enter, &mut game);
    assert_eq!(wires(&game).0["list"]["rows"][0]["id"], 2);
    table.done(Command::Back {}, &mut game);
    assert_eq!(game.commands(), "{sleep:3:.}{sleep-question:1:.}");
    assert!(!game.mission.world.sleep_question());
    assert_eq!(game.mission.world.elapsed_moves(), now);
}

/// A raw terminal key must also answer the question. Restore an older map
/// save and check that only an explicit Escape ends the waiting attempt.
#[test]
fn sleep_escape_handles_a_restored_legacy_question() {
    let (data, maps) = checkout();
    let mut game = play("evacuee", "unemployed");
    let _table = try_sleep(&mut game, 1);
    game.cancel();
    let old = checkpoint::encode(data, &game).unwrap();
    let mut resumed = checkpoint::decode_with_maps(&old, data, maps).unwrap();
    assert!(resumed.mission.world.sleep_question());
    assert_eq!(resumed.commands(), "{sleep:1:.}");
    resumed.key('\u{1b}').unwrap();
    assert_eq!(resumed.commands(), "{sleep:1:.}{sleep-question:1:.}");
    assert!(!resumed.mission.world.sleep_question());
    assert!(resumed.panel().is_none());
}

/// The terminal must warn what Escape does, including at its minimum
/// width. Opening the filter gives Escape back to the editor.
#[test]
fn sleep_escape_names_get_up_outside_the_filter() {
    let mut game = play("evacuee", "unemployed");
    let mut table = try_sleep(&mut game, 1);
    for editing in [false, true] {
        if editing {
            table.press(Input::Char('/'), &mut game);
        }
        for language in [Language::Ko, Language::En] {
            let view = crate::view::View {
                language,
                color: false,
            };
            let hint = if editing {
                language.text("Esc 취소", "Esc cancel")
            } else {
                language.text("Esc 일어나기", "Esc Get up")
            };
            for (cols, rows) in [(56, 21), (80, 24)] {
                let frame = view.frame(&game, cols, rows);
                assert!(frame.contains(hint), "{frame}");
            }
        }
    }
}

/// What: a turn that a late command spends under the sleep warning. Why: it
/// ends the attempt, and a save that kept the warning did not open. How: turn
/// safe mode off, step or pause under the warning, then save and load.
#[test]
fn sleep_danger_does_not_outlive_its_attempt() {
    let (data, maps) = checkout();
    for key in ['6', '.'] {
        let mut game = near_zombie();
        let mut table = Table::new(&game);
        let id = "safemode".into();
        table.done(Command::Action { id }, &mut game);
        let mut table = try_sleep(&mut game, 1);
        assert!(game.mission.world.sleep_danger());
        let at = game.mission.world.elapsed_moves();
        table.done(Command::Open { key }, &mut game);
        assert!(game.mission.world.elapsed_moves() > at, "{key}");
        assert!(!game.mission.world.sleep_danger());
        assert!(game.scenario_controls.interrupted.is_none());
        let saved = checkpoint::encode(data, &game).unwrap();
        checkpoint::decode_with_maps(&saved, data, maps).unwrap();
    }
}

/// What: the options window changes this game, and the change is in the save.
/// Why: a window that only shows its values would mislead, and a change of a
/// world option must not make an older body or a rusty skill unreadable. How:
/// type a rate of spoilage beyond the limit, turn skill rust off after it
/// lowered a skill, choose the decibels, and load the game after each step.
#[test]
fn the_options_window_changes_the_running_game() {
    let (data, maps) = checkout();
    let mut game = play("evacuee", "unemployed");
    let mut table = Table::new(&game);
    let cells = |game: &Session| -> Vec<(String, String)> {
        let list = &wires(game).0["list"];
        assert_eq!(list["id"], "options");
        let rows = list["rows"].as_array().unwrap().iter();
        let cell = |row: &Value, at: usize| row["cells"][at].as_str().unwrap().to_owned();
        rows.map(|row| (cell(row, 0), cell(row, 1))).collect()
    };
    let value = |game: &Session, name: &str| {
        let row = cells(game).into_iter().find(|(label, _)| label == name);
        row.unwrap_or_else(|| panic!("no {name}")).1
    };
    let load = |game: &Session| {
        let bytes = checkpoint::encode(data, game).unwrap();
        checkpoint::decode_with_maps(&bytes, data, maps).unwrap()
    };
    let choose = |row| Command::Choose {
        panel: "options".into(),
        row,
        action: '.',
    };
    table.done(panel("options"), &mut game);
    assert_eq!(value(&game, "Sound Display Type"), "Rough Tiles");
    let quiet = wires(&game).0["hud"]["sound"].as_i64().unwrap();
    table.done(choose(7), &mut game);
    assert_eq!(value(&game, "Sound Display Type"), "Decibels");
    assert!(wires(&game).0["hud"]["sound"].as_i64().unwrap() > quiet);
    table.done(choose(4), &mut game);
    assert_eq!(value(&game, "Auto notes (stairs)"), "True");

    table.press(Input::Char('t'), &mut game);
    assert_eq!(value(&game, "Food spoilage rate scaling factor"), "1.00");
    table.done(choose(8), &mut game);
    // The field opens with the value of now, which is erased first.
    let write = |table: &mut Table, game: &mut Session<'static>, text: &str| {
        while !game.text_field().unwrap().text.is_empty() {
            table.press(Input::Backspace, game);
        }
        table.done(Command::Text { text: text.into() }, game);
        table.press(Input::Enter, game);
    };
    write(&mut table, &mut game, "0.5");
    assert_eq!(value(&game, "Food spoilage rate scaling factor"), "0.50");
    table.done(choose(10), &mut game);
    write(&mut table, &mut game, "99999");
    assert_eq!(value(&game, "Crafting speed percentage"), "1000%");

    table.press(Input::Char('t'), &mut game);
    let first = value(&game, "Skill rust");
    for _ in 0..5 {
        let copy = load(&game);
        assert_eq!(copy.commands(), game.commands());
        table.done(choose(11), &mut game);
    }
    assert_eq!(value(&game, "Skill rust"), first);
    table.press(Input::Esc, &mut game);
    let mut copy = play("evacuee", "unemployed");
    copy.replay(game.commands()).unwrap();
    // The preferences of the player are saved beside the commands.
    copy.scenario_controls = game.scenario_controls.clone();
    assert!(checkpoint::encode(data, &copy).unwrap() == checkpoint::encode(data, &game).unwrap());
}

/// What: a wait to the end of its time closes with BN's sentence. Why: the log
/// said "57600.00 s" after a wait until midnight. How: wait in the shelter for
/// the first time on the list and read the log.
#[test]
fn a_wait_ends_with_a_sentence() {
    let mut game = play("evacuee", "unemployed");
    let mut table = Table::new(&game);
    table.done(panel("wait"), &mut game);
    let start = game.mission.world.elapsed_moves();
    // A survivor with a clock first chooses between a wait and an alarm.
    table.press(Input::Enter, &mut game);
    table.press(Input::Enter, &mut game);
    assert!(game.mission.world.elapsed_moves() > start);
    let log = wires(&game).0["messages"].to_string();
    assert!(log.contains("You finish waiting"), "{log}");
}
