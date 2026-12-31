use super::*;
use crate::{
    client::{status::status, tests::Table, Command, Input, Refused, Reply},
    controls::Mode,
    map_notes::TravelError,
    messages::Message,
    view::{marks::Tone, snapshot::Snapshot, Language},
    web::delta::SceneEncoder,
};
use serde_json::{json, Value};

fn wire(table: &Table, game: &Session, watch: bool) -> Value {
    let live = status(&table.slots, table.walk.as_ref(), None);
    let frame = Snapshot::for_web(game, live, Language::En);
    serde_json::to_value(SceneEncoder::new().encode_for_role(&frame, watch)).unwrap()
}

fn travel(at: [i32; 3], serial: u32, answer: Option<bool>) -> Command {
    let action = match answer {
        Some(yes) => json!({"op":"travel_answer","serial":serial,"yes":yes}),
        None => json!({"op":"travel","serial":serial}),
    };
    serde_json::from_value(json!({"cmd":"map_note","at":at,"action":action})).unwrap()
}

pub(super) fn request(table: &mut Table, game: &mut Session<'static>, answer: Option<bool>) {
    let cmd = travel(game.overmap_center(), game.map_travel.serial, answer);
    table.done(cmd, game);
}

fn border() -> Session<'static> {
    let mut game = shelter(42);
    let (edge, _) = game.mission.world.native_exit(Direction::East).unwrap();
    walk_to(&mut game, edge);
    game
}

/// Preview the real shelter's eastern neighbor. A duplicate frame, a
/// delayed answer or a held direction may neither move nor spend a turn.
#[test]
fn chart_confirmation_is_private_transient_and_tied_to_the_preview() {
    let mut game = shelter(42);
    let mut table = Table::new(&game);
    let (data, _) = checkout();
    let before = checkpoint::encode(data, &game).unwrap();
    let origin = game.overmap_player();
    table.refused(travel(origin, 0, None), &mut game, Refused::NotNow);
    table.type_keys("m6", &mut game);
    let at = game.overmap_center();
    let public = wire(&table, &game, true);
    let first = travel(at, game.map_travel.serial, None);
    table.done(first.clone(), &mut game);
    assert_eq!(game.map_travel.path, [at]);
    assert!(!game.map_travel.confirm);
    table.refused(first, &mut game, Refused::NotNow);
    let serial = game.map_travel.serial;
    table.refused(travel(at, serial, Some(true)), &mut game, Refused::NotNow);
    table.refused(travel(origin, serial, None), &mut game, Refused::NotNow);
    request(&mut table, &mut game, None);
    let serial = game.map_travel.serial;
    let owner = wire(&table, &game, false);
    assert_eq!(
        owner["map_notes"]["travel"],
        json!({"path":[at],"confirm":true,"serial":serial})
    );
    assert_eq!(owner["map_notes"]["path"], json!([]));
    let watch = wire(&table, &game, true);
    assert!(watch.get("map_notes").is_none());
    assert_eq!(watch["screen"], public["screen"]);
    assert_eq!(watch["overmap_mini"], public["overmap_mini"]);
    assert!(game.map_notes.is_empty());
    assert!(reload(&game).map_travel.path.is_empty());
    let yes = travel(at, serial, Some(true));
    for command in [
        Command::Press { key: Input::Left },
        Command::Key { key: 'm' },
        travel(at, serial, None),
        Command::Stride {},
    ] {
        assert!(matches!(table.send(command, &mut game), Reply::Ignored));
        assert!(game.map_travel.confirm);
    }
    table.refused(
        travel(origin, serial, Some(true)),
        &mut game,
        Refused::NotNow,
    );
    request(&mut table, &mut game, Some(false));
    assert_eq!(game.map_travel.path, [at]);
    assert!(!game.map_travel.confirm);
    request(&mut table, &mut game, None);
    table.refused(yes, &mut game, Refused::NotNow);
    assert!(game.map_travel.confirm);
    table.press(Input::Esc, &mut game);
    assert!(!game.map_travel.confirm);
    assert_eq!(game.overmap_center(), at);
    table.press(Input::Esc, &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert!(checkpoint::encode(data, &game).unwrap() == before);
    assert!(table.walk.is_none());
}

/// What: a route preview outlives the map screen. Why: BN keeps `omt_path`
/// when the overmap closes, so the first W on the same tile asks to travel at
/// once. How: decline a trip, close the map with each of its keys, open it
/// again and press W once. An answer from before the close stays refused, a
/// different tile starts with a new preview, and departure uses up the route.
#[test]
fn chart_remembers_the_preview_after_the_map_closes() {
    let mut game = border();
    let mut table = Table::new(&game);
    table.type_keys("m4", &mut game);
    let at = game.overmap_center();
    request(&mut table, &mut game, None);
    for close in [Input::Esc, Input::Char('m')] {
        request(&mut table, &mut game, None);
        assert!(game.map_travel.confirm);
        let old = travel(at, game.map_travel.serial, Some(true));
        request(&mut table, &mut game, Some(false));
        table.press(close, &mut game);
        assert_eq!(game.mode, Mode::Move);
        table.type_keys("m4", &mut game);
        assert_eq!(game.map_travel.path, [at]);
        assert!(!game.map_travel.confirm);
        table.refused(old, &mut game, Refused::NotNow);
    }
    table.type_keys("4", &mut game);
    request(&mut table, &mut game, None);
    assert!(!game.map_travel.confirm);
    table.type_keys("6", &mut game);
    request(&mut table, &mut game, None);
    assert!(!game.map_travel.confirm);
    request(&mut table, &mut game, None);
    request(&mut table, &mut game, Some(true));
    assert!(table.walk.is_some());
    assert!(game.map_travel.path.is_empty());
    // A route to the survivor's own tile has nothing left to offer.
    table.walk = None;
    game.map_travel.path = vec![game.overmap_player()];
    table.type_keys("m", &mut game);
    assert!(game.map_travel.path.is_empty());
}

/// Refuse a different floor and invalidate an already displayed route
/// when an intermediate tile is marked as dangerous before confirmation.
#[test]
fn chart_never_accepts_a_hidden_or_changed_destination() {
    let mut game = shelter(42);
    let mut table = Table::new(&game);
    table.type_keys("m6>", &mut game);
    request(&mut table, &mut game, None);
    assert_eq!(game.map_travel.error, Some(TravelError::Unreachable));
    table.press(Input::Char('<'), &mut game);
    let at = game.overmap_center();
    request(&mut table, &mut game, None);
    request(&mut table, &mut game, None);
    assert!(game.map_travel.confirm);
    game.map_notes.write(at, "Danger".into()).unwrap();
    game.map_notes.mark_danger(at, Some(0)).unwrap();
    request(&mut table, &mut game, Some(true));
    assert!(table.walk.is_none());
    assert!(!game.map_travel.confirm);
    assert!(game.map_travel.path.is_empty());
    assert_eq!(game.map_travel.error, Some(TravelError::Dangerous));
    table.type_keys("f6666", &mut game);
    request(&mut table, &mut game, None);
    assert_eq!(game.map_travel.error, Some(TravelError::Unreachable));
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert!(game.commands().is_empty());
}

/// What: a trip into the player's own danger radius names that reason. Why:
/// with the notes hidden, "no route" alone gave no hint that a mark was in the
/// way. How: put the mark one tile beyond the destination, so that only its
/// radius covers it, ask for the trip, then clear the mark and ask again. The
/// reply stays private and never holds the text of the note.
#[test]
fn chart_names_the_players_danger_mark_as_the_reason() {
    let mut game = shelter(42);
    let mut table = Table::new(&game);
    table.type_keys("m6", &mut game);
    let at @ [x, y, z] = game.overmap_center();
    let note = [x + 1, y, z];
    game.map_notes.write(note, "Secret".into()).unwrap();
    request(&mut table, &mut game, None);
    assert_eq!(game.map_travel.error, None);
    game.map_notes.mark_danger(note, Some(1)).unwrap();
    request(&mut table, &mut game, None);
    let owner = wire(&table, &game, false);
    let sent = &owner["map_notes"]["travel"];
    assert_eq!(sent["error"], "dangerous");
    assert!(!sent.to_string().contains("Secret"));
    assert!(wire(&table, &game, true).get("map_notes").is_none());
    game.map_notes.mark_danger(note, None).unwrap();
    request(&mut table, &mut game, None);
    assert_eq!(game.map_travel.error, None);
    assert_eq!(game.map_travel.path, [at]);
}

/// Start from a surveyed outdoor square. The owner's next moves are
/// private. Pause without advancing while the player decides to stop.
/// Only the single stride before Escape may survive a reload.
#[test]
fn chart_walking_commits_only_real_strides_and_cancels_late_ticks() {
    let mut game = border();
    let mut table = Table::new(&game);
    let (data, _) = checkout();
    let before = checkpoint::encode(data, &game).unwrap();
    let mut manual = reload(&game);
    table.type_keys("m4", &mut game);
    request(&mut table, &mut game, None);
    request(&mut table, &mut game, None);
    request(&mut table, &mut game, Some(true));
    assert_eq!(game.mode, Mode::Move);
    assert!(checkpoint::encode(data, &game).unwrap() == before);
    assert_eq!(
        wire(&table, &game, false)["status"]["route"]["moving"],
        true
    );
    assert!(wire(&table, &game, true)["status"].get("route").is_none());
    let step = table.walk.as_ref().unwrap().next(&game).unwrap();
    table.done(Command::Stride {}, &mut game);
    manual.key(step).unwrap();
    let moving = wire(&table, &game, false)["status"]["route"].clone();
    table.press(Input::Esc, &mut game);
    assert!(
        table.walk.is_some(),
        "Escape must ask before canceling travel"
    );
    let pending = wire(&table, &game, false)["status"]["route"].clone();
    assert_eq!(pending["moving"], false);
    assert!(pending["confirm_stop"].is_u64());
    assert_eq!(pending["target"], moving["target"]);
    assert_eq!(pending["steps"], moving["steps"]);
    assert!(wire(&table, &game, true)["status"].get("route").is_none());
    for command in [
        Command::Stride {},
        Command::StrideAhead {},
        Command::Stop {},
        Command::Walk {},
    ] {
        assert!(matches!(table.send(command, &mut game), Reply::Ignored));
    }
    assert_eq!(wire(&table, &game, false)["status"]["route"], pending);
    assert!(checkpoint::encode(data, &game).unwrap() == checkpoint::encode(data, &manual).unwrap());
    table.press(Input::Char('Y'), &mut game);
    assert!(table.walk.is_none());
    // The log is the only thing that a canceled trip leaves behind.
    manual.observe_message(Message::new(
        Tone::Warn,
        "자동 이동 취소됨.",
        "Auto-move canceled.",
    ));
    table.refused(Command::Stride {}, &mut game, Refused::NotNow);
    assert!(checkpoint::encode(data, &game).unwrap() == checkpoint::encode(data, &manual).unwrap());
    assert_eq!(position(&reload(&game)), position(&manual));
}

/// Declining a stop resumes exactly the same route. Repeated departure
/// answers and answers from an older stop must not interrupt that walk.
#[test]
fn chart_stop_answers_belong_to_one_pause() {
    let mut game = border();
    let mut table = Table::new(&game);
    table.type_keys("m4", &mut game);
    request(&mut table, &mut game, None);
    request(&mut table, &mut game, None);
    let depart = travel(game.overmap_center(), game.map_travel.serial, Some(true));
    table.done(depart.clone(), &mut game);
    let route = |table: &Table| {
        status(&table.slots, table.walk.as_ref(), None)
            .route
            .unwrap()
    };
    let moving = route(&table);
    assert!(matches!(table.send(depart, &mut game), Reply::Ignored));
    table.done(Command::Stop {}, &mut game);
    let serial = route(&table).confirm_stop.unwrap();
    let stale = Command::AnswerStop { serial, yes: true };
    table.done(Command::AnswerStop { serial, yes: false }, &mut game);
    assert!(matches!(
        table.send(stale.clone(), &mut game),
        Reply::Ignored
    ));
    assert_eq!(route(&table), moving);
    // BN asks at its main menu and pause keys.
    let press = |key| Command::Press { key };
    for (key, stop) in [
        (Input::Char('N'), Command::Back {}),
        (Input::Enter, press(Input::Char('.'))),
        (Input::Esc, press(Input::Char('5'))),
        (Input::Esc, press(Input::Esc)),
    ] {
        table.done(stop, &mut game);
        let paused = route(&table);
        assert_ne!(paused.confirm_stop, Some(serial));
        assert!(matches!(
            table.send(stale.clone(), &mut game),
            Reply::Ignored
        ));
        assert_eq!(route(&table), paused);
        table.press(key, &mut game);
        assert_eq!(route(&table), moving);
    }
    table.done(Command::Stop {}, &mut game);
    let serial = route(&table).confirm_stop.unwrap();
    let stop = Command::AnswerStop { serial, yes: true };
    table.done(stop.clone(), &mut game);
    assert!(table.walk.is_none());
    table.done(Command::Restart {}, &mut game);
    assert!(matches!(table.send(stop, &mut game), Reply::Ignored));
    assert!(game.question.is_some());
}

/// What: the message log says that a trip was canceled or that it arrived.
/// Why: BN logs both ("Auto-move canceled.", "You have reached your
/// destination."), and without them a player cannot tell why the walk ended.
/// How: pause a trip, go on, pause again and cancel it, then walk to the end of
/// the same trip. Only the two endings may add their line, and a save keeps it.
#[test]
fn a_chart_walk_logs_its_cancellation_and_its_arrival() {
    let mut game = border();
    let mut table = Table::new(&game);
    let logged = |game: &Session| {
        let mut told: Vec<_> = game
            .visible_messages()
            .map(|(_, entry)| entry.message.text(Language::En).to_owned())
            .filter(|text| text.contains("Auto-move") || text.contains("destination"))
            .collect();
        told.reverse(); // The newest message comes first.
        told
    };
    let depart = |table: &mut Table, game: &mut Session<'static>| {
        table.type_keys("m4", game);
        request(table, game, None);
        while !game.map_travel.confirm {
            request(table, game, None);
        }
        request(table, game, Some(true));
        assert!(table.walk.is_some());
    };
    depart(&mut table, &mut game);
    table.press(Input::Esc, &mut game);
    table.press(Input::Char('N'), &mut game);
    table.press(Input::Esc, &mut game);
    assert!(logged(&game).is_empty());
    table.press(Input::Char('Y'), &mut game);
    let canceled = "Auto-move canceled.";
    assert_eq!(logged(&game), [canceled]);

    depart(&mut table, &mut game);
    let mut count = 0;
    while table.walk.is_some() {
        assert_eq!(logged(&game), [canceled]);
        count += 1;
        assert!(count < 60);
        table.done(Command::Stride {}, &mut game);
    }
    let all = [canceled, "You have reached your destination."];
    assert_eq!(logged(&game), all);
    assert_eq!(logged(&reload(&game)), all);
}

/// Reach the center of an adjacent tile beyond the active rectangle.
/// Entering the tile is not arrival. Reproject every step at the seam.
#[test]
fn chart_walk_continues_beyond_the_zone_edge_to_the_tile_center() {
    let mut game = border();
    let mut table = Table::new(&game);
    table.type_keys("m6", &mut game);
    let target = game.overmap_center();
    request(&mut table, &mut game, None);
    assert_eq!(game.map_travel.path, [target]);
    request(&mut table, &mut game, None);
    request(&mut table, &mut game, Some(true));
    let mut count = 0;
    while table.walk.is_some() {
        count += 1;
        assert!(count < 60);
        table.done(Command::Stride {}, &mut game);
    }
    assert!(count > 1, "failed to depart: {:?}", game.map_travel);
    assert_ne!(game.mission.world.active_zone(), "bn/start");
    assert_eq!(game.overmap_player(), target);
    assert!(crate::client::walk::Walk::overmap_arrived(&game, target));
    assert_eq!(position(&reload(&game)), position(&game));
}

/// Follow the approved sequence across the shelter boundary. In particular,
/// reaching the first tile must advance the route instead of ending the walk.
#[test]
fn chart_walk_follows_each_approved_tile_to_the_final_center() {
    let mut game = border();
    let mut table = Table::new(&game);
    table.type_keys("m62", &mut game);
    let target = game.overmap_center();
    request(&mut table, &mut game, None);
    let path = game.map_travel.path.clone();
    assert!(path.len() >= 2, "{:?}", game.map_travel);
    assert_eq!(path.last(), Some(&target));
    request(&mut table, &mut game, None);
    request(&mut table, &mut game, Some(true));
    let mut visited = Vec::new();
    let mut count = 0;
    while table.walk.is_some() {
        count += 1;
        assert!(count <= 110, "route did not terminate: {path:?}");
        let from = game.overmap_player();
        table.done(Command::Stride {}, &mut game);
        if game.overmap_player() != from {
            visited.push(game.overmap_player());
            if visited.len() == 1 {
                table.press(Input::Esc, &mut game);
                table.press(Input::Char('N'), &mut game);
            }
        }
    }
    assert_eq!(visited, path);
    assert!(crate::client::walk::Walk::overmap_arrived(&game, target));
    assert_eq!(position(&reload(&game)), position(&game));
}

/// An unexpected change of load requires a fresh answer. Show the warning
/// only to the owner and leave no travel state or turn cost after Escape.
#[test]
fn chart_rechecks_the_load_before_departure() {
    let mut game = shelter(42);
    let mut table = Table::new(&game);
    table.type_keys("m6", &mut game);
    request(&mut table, &mut game, None);
    request(&mut table, &mut game, None);
    assert!(!game.map_travel.overburdened);
    let old = travel(game.overmap_center(), game.map_travel.serial, Some(true));
    for _ in 0..3 {
        crate::controls::gear_testing::give(&mut game, "log");
    }
    let load = game.mission.world.load();
    assert!(load.weight_mg > load.capacity_mg);
    table.done(old.clone(), &mut game);
    assert!(table.walk.is_none());
    assert!(game.map_travel.confirm);
    assert_eq!(
        wire(&table, &game, false)["map_notes"]["travel"]["overburdened"],
        true
    );
    assert!(wire(&table, &game, true).get("map_notes").is_none());
    table.refused(old, &mut game, Refused::NotNow);
    request(&mut table, &mut game, Some(false));
    assert!(!game.map_travel.overburdened);
    assert!(!game.map_travel.confirm);
    table.press(Input::Esc, &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert!(game.commands().is_empty());
}

/// BN switches to walking only on departure. Compare the free change to
/// the movement menu, then save before the first timer tick can arrive.
#[test]
fn chart_walk_returns_to_walking_only_when_the_survivor_departs() {
    use crt_core::Posture;
    let origin = border();
    // Getting down and up again takes the time of BN. Running is free.
    for (row, spent) in [(1, 0), (3, 200), (4, 600)] {
        let mut game = reload(&origin);
        game.scenario_action("open_movement").unwrap();
        game.pick("movement-mode", row, '.').unwrap();
        let before = game.commands().to_owned();
        let mut manual = reload(&game);
        let mut table = Table::new(&game);
        table.type_keys("m4", &mut game);
        request(&mut table, &mut game, None);
        request(&mut table, &mut game, None);
        request(&mut table, &mut game, Some(false));
        assert_eq!(game.commands(), before);
        assert_eq!(game.mission.world.posture(), manual.mission.world.posture());
        assert_eq!(game.mission.world.is_running(), row == 1);
        request(&mut table, &mut game, None);
        request(&mut table, &mut game, Some(true));
        assert!(table.walk.is_some(), "mode {row}: {:?}", game.map_travel);
        assert_eq!(game.mission.world.posture(), Posture::Standing);
        assert!(!game.mission.world.is_running());
        assert_eq!(
            game.mission.world.elapsed_moves(),
            origin.mission.world.elapsed_moves() + spent
        );
        assert_eq!(position(&game), position(&origin));
        manual.scenario_action("open_movement").unwrap();
        manual.pick("movement-mode", 2, '.').unwrap();
        assert_eq!(game.commands(), manual.commands());
        let saved = reload(&game);
        assert_eq!(saved.mission.world.posture(), Posture::Standing);
        assert!(!saved.mission.world.is_running());
    }
}

/// A monster seen before answering cancels departure. If it appears within
/// five squares after departure, the next timer tick must ask before walking
/// or firing, including when it appeared during a stop question. As in BN the
/// first question says that it came into sight and the second that it is near.
/// Safe mode then refuses the step of a No.
#[test]
fn chart_checks_threats_both_at_confirmation_and_before_a_stride() {
    for (before, paused) in [(true, false), (false, false), (false, true)] {
        let mut game = border();
        let mut table = Table::new(&game);
        let when = game.mission.world.elapsed_moves();
        let actions = game.commands().to_owned();
        table.type_keys("m4", &mut game);
        request(&mut table, &mut game, None);
        request(&mut table, &mut game, None);
        if !before {
            request(&mut table, &mut game, Some(true));
            assert!(table.walk.is_some());
            if paused {
                table.press(Input::Esc, &mut game);
            }
        }
        let world = &mut game.mission.world;
        let mut enemy = world.player();
        enemy.x -= 5;
        world.spawn_tutorial_zombie(enemy).unwrap();
        if before {
            request(&mut table, &mut game, Some(true));
            assert_eq!(game.mode, Mode::Overmap);
            assert_eq!(game.map_travel.error, Some(TravelError::Blocked));
            assert!(!game.map_travel.confirm);
        } else {
            if paused {
                table.press(Input::Char('N'), &mut game);
            }
            for news in ["zombie spotted!", "The zombie is dangerously close!"] {
                table.done(Command::Stride {}, &mut game);
                let asked = wire(&table, &game, false)["status"]["route"].clone();
                assert_eq!(asked["stop_question"], format!("{news} Cancel Auto-move?"));
                assert_eq!(asked["moving"], false);
                assert!(wire(&table, &game, true)["status"].get("route").is_none());
                table.press(Input::Char('N'), &mut game);
            }
            table.refused(Command::Stride {}, &mut game, Refused::WalkStopped);
        }
        assert!(table.walk.is_none());
        assert_eq!(game.commands(), actions);
        assert_eq!(game.mission.world.elapsed_moves(), when);
    }
}

/// Without safe mode only the question warns of a zombie next to the way.
/// Walk along its old area's border, so that it is seen across the edge. Each
/// step asks once, No walks on, the distractions manager can switch it off,
/// and the walk is recorded as the same steps by hand.
#[test]
fn chart_walk_passes_a_close_enemy_after_each_no() {
    let mut game = border();
    let world = &mut game.mission.world;
    let mut at = world.player();
    at.x -= 2;
    world.spawn_tutorial_zombie(at).unwrap();
    super::safety::cross(&mut game);
    game.safe_mode.enabled = false;
    let mut table = Table::new(&game);
    table.type_keys("m6", &mut game);
    request(&mut table, &mut game, None);
    request(&mut table, &mut game, None);
    request(&mut table, &mut game, Some(true));
    let route = |table: &Table| {
        status(&table.slots, table.walk.as_ref(), None)
            .route
            .unwrap()
    };
    let mut manual = reload(&game);
    for _ in 0..2 {
        let moves = game.mission.world.elapsed_moves();
        table.done(Command::Stride {}, &mut game);
        let asked = route(&table).stop_text.unwrap();
        assert_eq!(
            asked.text(Language::En),
            "The zombie is dangerously close! Cancel Auto-move?"
        );
        assert!(matches!(
            table.send(Command::StrideAhead {}, &mut game),
            Reply::Ignored
        ));
        assert_eq!(game.mission.world.elapsed_moves(), moves);
        table.press(Input::Enter, &mut game);
        let key = table.walk.as_ref().unwrap().next(&game).unwrap();
        table.done(Command::Stride {}, &mut game);
        assert!(game.mission.world.elapsed_moves() > moves);
        manual.key(key).unwrap();
        crate::client::tests::assert_same(&game, &manual, "a step after No");
    }
    use crate::controls::interrupt::Distraction;
    let off = &mut game.scenario_controls.ignored_distractions;
    off.insert(Distraction::HostileNear);
    table.done(Command::Stride {}, &mut game);
    assert!(route(&table).confirm_stop.is_none());
}

/// Go east from the shelter without safe mode.
fn on_the_way() -> (Session<'static>, Table) {
    let mut game = border();
    game.safe_mode.enabled = false;
    let mut table = Table::new(&game);
    table.type_keys("m6", &mut game);
    request(&mut table, &mut game, None);
    request(&mut table, &mut game, None);
    request(&mut table, &mut game, Some(true));
    assert!(table.walk.is_some());
    (game, table)
}

fn asked(table: &Table) -> Option<Message> {
    let route = status(&table.slots, table.walk.as_ref(), None).route;
    route.unwrap().stop_text
}

/// Put `count` zombies in sight, too far away for the question about a close one.
fn appear(game: &mut Session<'static>, count: usize) {
    let world = &mut game.mission.world;
    let here = world.player();
    let far = |p: Point| p.x.abs_diff(here.x).max(p.y.abs_diff(here.y));
    let (width, height) = (world.map().width(), world.map().height());
    let squares = (0..height).flat_map(|y| (0..width).map(move |x| Point { x, y }));
    let seen: Vec<_> = squares
        .filter(|&p| (8..20).contains(&far(p)) && world.can_see(p))
        .collect();
    let mut left = count;
    for at in seen {
        if left > 0 && world.spawn_tutorial_zombie(at).is_ok() {
            left -= 1;
        }
    }
    assert_eq!(left, 0);
}

/// What: an enemy who comes into sight during a trip asks whether to stop.
/// Why: BN asks at `mon_info_update`, once for each time that there are more
/// enemies, and a No goes on. The walk used to say nothing without safe mode
/// and to end without a question with it.
/// How: let one zombie and then two appear between two steps. The first
/// question names it. With the distractions manager off nothing asks.
#[test]
fn a_new_enemy_in_sight_asks_during_a_trip() {
    use crate::controls::interrupt::Distraction;
    let (mut game, mut table) = on_the_way();
    for (count, en, ko) in [
        (1, "zombie spotted!", "좀비 발견!"),
        (2, "Monsters spotted!", "괴물 발견!"),
    ] {
        appear(&mut game, count);
        let moves = game.mission.world.elapsed_moves();
        table.done(Command::Stride {}, &mut game);
        let text = asked(&table).unwrap();
        assert_eq!(text.text(Language::En), format!("{en} Cancel Auto-move?"));
        assert_eq!(
            text.text(Language::Ko),
            format!("{ko} 자동 이동을 취소합니까?")
        );
        assert_eq!(game.mission.world.elapsed_moves(), moves);
        table.press(Input::Char('N'), &mut game);
        table.done(Command::Stride {}, &mut game);
        assert_eq!(asked(&table), None);
        assert!(game.mission.world.elapsed_moves() > moves);
    }
    appear(&mut game, 1);
    let off = &mut game.scenario_controls.ignored_distractions;
    off.insert(Distraction::HostileFar);
    let moves = game.mission.world.elapsed_moves();
    table.done(Command::Stride {}, &mut game);
    assert_eq!(asked(&table), None);
    assert!(game.mission.world.elapsed_moves() > moves);
}

/// What: a wound during a trip asks whether to stop, and No goes on.
/// Why: BN asks at `Character::on_hurt`. The walk used to end instead.
/// How: put zombies on both sides of the next step until one hurts the survivor,
/// with the questions about enemies in sight switched off. No leaves the trip
/// ready for the next step.
#[test]
fn a_wound_asks_during_a_trip() {
    use crate::controls::interrupt::Distraction;
    let (mut game, mut table) = on_the_way();
    let off = &mut game.scenario_controls.ignored_distractions;
    off.extend([Distraction::HostileFar, Distraction::HostileNear]);
    table.done(Command::Stride {}, &mut game);
    let text = (0..8).find_map(|_| {
        let world = &mut game.mission.world;
        let here = world.player();
        for y in [here.y - 1, here.y + 1] {
            // A square can hold a zombie of the step before.
            let _ = world.spawn_tutorial_zombie(Point { x: here.x + 1, y });
        }
        table.done(Command::Stride {}, &mut game);
        asked(&table)
    });
    assert_eq!(
        text.unwrap().text(Language::En),
        "You were attacked by zombie! Cancel Auto-move?"
    );
    table.press(Input::Char('N'), &mut game);
    assert!(table.walk.as_ref().unwrap().due.is_some());
    assert_eq!(asked(&table), None);
}

/// What: a key that has no use on the way changes nothing.
/// Why: `game::handle_key_blocking_activity` ignores it, and a key pressed by
/// mistake used to end the whole trip.
/// How: send keys, a click and buttons between two steps. The route and the
/// clock stay, and the next step follows. The survivor's sheet still opens.
#[test]
fn a_key_without_a_use_does_not_end_a_trip() {
    let (mut game, mut table) = on_the_way();
    table.done(Command::Stride {}, &mut game);
    let route = |table: &Table| status(&table.slots, table.walk.as_ref(), None).route;
    let (before, moves) = (route(&table), game.mission.world.elapsed_moves());
    let press = |key| Command::Press { key };
    let commands = game.commands().to_owned();
    for cmd in [
        press(Input::Left),
        press(Input::Enter),
        press(Input::Char('i')),
        press(Input::Char('r')),
        Command::Key { key: 'm' },
        Command::Open { key: 'c' },
        Command::Action {
            id: "inventory".into(),
        },
        Command::Click {
            x: 3,
            y: 3,
            button: crate::client::Button::Primary,
        },
        Command::Walk {},
    ] {
        let reply = table.send(cmd.clone(), &mut game);
        assert!(matches!(reply, Reply::Ignored), "{cmd:?} {reply:?}");
        assert_eq!(route(&table), before, "{cmd:?}");
        assert_eq!(game.mode, Mode::Move);
    }
    assert_eq!(game.commands(), commands);
    table.done(Command::Stride {}, &mut game);
    assert!(game.mission.world.elapsed_moves() > moves);
}

/// What: a trip goes on after the survivor's sheet, the messages or the help
/// were read. Why: `game::handle_key_blocking_activity` shows these three over
/// the way, but a window used to end the trip. How: open each one between two
/// steps. Meanwhile the route is out of sight, a late step does nothing, and
/// the keys belong to the window. Closing it brings the same route back.
/// A save from the window ends the trip as before.
#[test]
fn a_trip_goes_on_after_a_window_was_read() {
    let (mut game, mut table) = on_the_way();
    table.done(Command::Stride {}, &mut game);
    let route = |table: &Table| status(&table.slots, table.walk.as_ref(), None).route;
    let panel = |id: &str| Command::Panel { id: id.into() };
    let press = |key| Command::Press { key };
    for (open, inside) in [
        (press(Input::Char('%')), Input::Char(']')),
        (panel("messages"), Input::Down),
        (panel("help"), Input::Down),
    ] {
        let (before, moves) = (route(&table), game.mission.world.elapsed_moves());
        assert!(before.as_ref().unwrap().moving);
        let commands = game.commands().to_owned();
        table.done(open.clone(), &mut game);
        assert_ne!(game.mode, Mode::Move, "{open:?}");
        assert_eq!(route(&table), None, "{open:?}");
        for late in [
            Command::Stride {},
            Command::StrideAhead {},
            Command::Stop {},
        ] {
            assert!(matches!(table.send(late, &mut game), Reply::Ignored));
        }
        let _ = table.send(press(inside), &mut game);
        assert_ne!(game.mode, Mode::Move, "{open:?}");
        table.press(Input::Esc, &mut game);
        assert_eq!(game.mode, Mode::Move, "{open:?}");
        assert_eq!(route(&table), before, "{open:?}");
        assert_eq!(game.mission.world.elapsed_moves(), moves);
        assert_eq!(game.commands(), commands);
        table.done(Command::Stride {}, &mut game);
        assert!(game.mission.world.elapsed_moves() > moves);
    }
    table.press(Input::Char('%'), &mut game);
    let _ = table.send(Command::Save {}, &mut game);
    table.press(Input::Esc, &mut game);
    assert!(table.walk.is_none());
}

/// Leave through a real open door and shut it from the next area so that
/// the old area's saved return square moves off the door. The only way
/// out is now a westward bump at the signed coordinate (-1, y).
fn doorway() -> (Session<'static>, Point, Point) {
    use crt_core::overmap::SECTOR_SIZE;
    let mut game = border();
    let world = &mut game.mission.world;
    let old = world.active_zone().to_owned();
    let door = world.player();
    let midpoint = |v: u16| v / SECTOR_SIZE * SECTOR_SIZE + SECTOR_SIZE / 2;
    let center = Point {
        x: midpoint(door.x),
        y: midpoint(door.y),
    };
    world.place_test_terrain(&old, door, "t_door_o").unwrap();
    world.place_test_terrain(&old, center, "t_door_c").unwrap();
    game.key('6').unwrap();
    assert_eq!(game.mission.world.player().x, 0);
    game.scenario_action("close_manual").unwrap();
    game.key('4').unwrap();
    let world = &mut game.mission.world;
    assert_eq!(
        world.zone_map(&old).unwrap().at(door).unwrap().terrain.id,
        "t_door_c"
    );
    let current = world.active_zone().to_owned();
    let here = world.player();
    for y in here.y - 1..=here.y + 1 {
        if y != here.y {
            world
                .place_test_terrain(&old, Point { x: door.x, y }, "t_wall")
                .unwrap();
            world
                .place_test_terrain(&current, Point { x: 0, y }, "t_wall")
                .unwrap();
        }
        world
            .place_test_terrain(&current, Point { x: 1, y }, "t_wall")
            .unwrap();
    }
    world.place_test_terrain(&current, here, "t_grass").unwrap();
    let (_, maps) = checkout();
    world.update_scenario_neighborhood(maps);
    (reload(&game), door, center)
}

fn approve_west(table: &mut Table, game: &mut Session<'static>) -> [i32; 3] {
    table.type_keys("m4", game);
    let target = game.overmap_center();
    request(table, game, None);
    assert_eq!(game.map_travel.path, [target]);
    request(table, game, None);
    request(table, game, Some(true));
    target
}

/// Opening must not consume the step into the next area. The second door
/// at the final OMT center must also open and be entered, even though it
/// would otherwise qualify for stopping two squares short.
#[test]
fn chart_walk_opens_then_enters_a_boundary_door_and_a_local_center_door() {
    use crate::client::walk::Walk;
    use crt_core::Outcome;
    let (mut game, door, center) = doorway();
    let mut table = Table::new(&game);
    let start = position(&game);
    let before = game.mission.world.elapsed_moves();
    let cost = u64::from(game.mission.world.elapsed_cost(100));
    let target = approve_west(&mut table, &mut game);
    assert_eq!(table.walk.as_ref().unwrap().next(&game), Some('4'));
    table.done(Command::Stride {}, &mut game);
    assert_eq!(game.mission.last, Some((Outcome::Opened, cost)));
    assert_eq!(game.mission.world.elapsed_moves() - before, cost);
    assert_eq!(position(&game), start);
    assert_eq!(table.walk.as_ref().unwrap().next(&game), Some('4'));
    let mut manual = reload(&game);
    manual.key('4').unwrap();
    table.done(Command::Stride {}, &mut game);
    assert_eq!(game.mission.world.player(), door);
    assert_eq!(game.overmap_player(), target);
    assert!(!Walk::overmap_arrived(&game, target));
    crate::client::tests::assert_same(&game, &manual, "entry after reloading the open door");

    let mut count = 0;
    while game.mission.world.map().at(center).unwrap().terrain.id == "t_door_c" {
        count += 1;
        assert!(count < 40);
        assert!(!Walk::overmap_arrived(&game, target));
        table.done(Command::Stride {}, &mut game);
    }
    assert!(matches!(game.mission.last, Some((Outcome::Opened, _))));
    assert_ne!(game.mission.world.player(), center);
    assert!(!Walk::overmap_arrived(&game, target));
    table.done(Command::Stride {}, &mut game);
    assert!(table.walk.is_none());
    assert_eq!(game.mission.world.player(), center);
    assert!(Walk::overmap_arrived(&game, target));
    assert_eq!(reload(&game).mission.world.player(), center);
}

/// A locked door is not a legal first step. Check both the confirmation
/// and a late lock after approval, before the timer sends the first bump.
#[test]
fn chart_walk_refuses_a_locked_boundary_door_without_spending_a_turn() {
    let (initial, door, _) = doorway();
    for late in [false, true] {
        let mut game = reload(&initial);
        let mut table = Table::new(&game);
        if late {
            approve_west(&mut table, &mut game);
            assert!(table.walk.is_some());
        }
        let world = &mut game.mission.world;
        world
            .place_test_terrain("bn/start", door, "t_door_locked")
            .unwrap();
        assert!(!world.can_operate_neighbor_door(Direction::West, true));
        if late {
            table.refused(Command::Stride {}, &mut game, Refused::WalkStopped);
        } else {
            approve_west(&mut table, &mut game);
            assert_eq!(game.mode, Mode::Overmap);
            assert_eq!(game.map_travel.error, Some(TravelError::Blocked));
        }
        assert!(table.walk.is_none());
        assert_eq!(position(&game), position(&initial));
        assert_eq!(game.commands(), initial.commands());
        assert_eq!(
            game.mission.world.elapsed_moves(),
            initial.mission.world.elapsed_moves()
        );
    }
}
