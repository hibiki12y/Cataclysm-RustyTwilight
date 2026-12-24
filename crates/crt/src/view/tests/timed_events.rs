//! The police look for the survivor in a complete campaign.
use super::*;
use crate::{
    checkpoint,
    client::{status::Status, tests::checkout},
    mission::{CampaignRules, Start},
    view::snapshot::Snapshot,
};
use crt_core::{TimedEventKind, Wave};

const NEWS: (&str, &str) = (
    "근처에 아이봇이 급강하했습니다!",
    "An eyebot swoops down nearby!",
);

fn start(rules: CampaignRules) -> Session<'static> {
    let (data, maps) = checkout();
    let start = Start {
        campaign: true,
        campaign_rules: rules,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    Session::new(start.build(data, Some(maps)).unwrap())
}

fn encode(game: &Session) -> Vec<u8> {
    checkpoint::encode(&checkout().0, game).unwrap()
}

fn resume(bytes: &[u8]) -> Session<'static> {
    let (data, maps) = checkout();
    checkpoint::decode_with_maps(bytes, data, maps).unwrap()
}

fn eyebots(game: &Session) -> usize {
    let monsters = game.mission.world.monsters();
    monsters
        .iter()
        .filter(|m| m.kind.id() == "mon_eyebot")
        .count()
}

/// The line under the map and the same line for a client without a terminal.
fn tells(game: &Session) -> bool {
    let mut told = Vec::new();
    for lang in [Language::Ko, Language::En] {
        let text = lang.text(NEWS.0, NEWS.1);
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            told.push(sized_frame(game, lang, cols, rows).contains(text));
        }
        let shown = serde_json::to_value(Snapshot::new(game, Status::default(), lang)).unwrap();
        told.push(
            shown["hud"]["event"]
                .as_str()
                .is_some_and(|line| line.trim() == text),
        );
    }
    assert!(told.windows(2).all(|pair| pair[0] == pair[1]), "{told:?}");
    told[0]
}

/// The panel beside the map names no monster.
fn panel_is_empty(game: &Session) -> bool {
    let empty = |lang: Language| {
        let none = lang.text("보이는 몬스터 없음", "No monsters in view");
        [(MIN_COLS, MIN_ROWS), (80, 24)]
            .map(|(cols, rows)| sized_frame(game, lang, cols, rows).contains(none))
    };
    [empty(Language::Ko), empty(Language::En)].contains(&[true, true])
}

/// The eyebot of seed 42 can come down far away but in sight, beyond the
/// squares that the map draws. The panel must still name it then: the news
/// and the panel use the same view. Search until one lands that far.
#[test]
fn the_panel_names_an_eyebot_beyond_the_drawn_map() {
    let mut game = start(CampaignRules::default());
    for _ in 0..40 {
        let world = &mut game.mission.world;
        world.schedule_event(TimedEventKind::Wanted, 1800).unwrap();
        while game.mission.world.event_queued(TimedEventKind::Wanted) {
            game.key('.').unwrap();
        }
        let world = &game.mission.world;
        let here = world.player();
        let mut seen = world
            .monsters()
            .iter()
            .filter(|m| world.can_see(m.position));
        // The map of the widest of these screens reaches 12 squares to a side.
        let far = seen.clone().all(|m| m.position.x.abs_diff(here.x) > 12);
        if seen.next().is_some() && far {
            assert!(!panel_is_empty(&game));
            return;
        }
    }
    panic!("no eyebot came down beyond the drawn map");
}

/// Wait through one search after another until an eyebot comes down in view.
/// Save in the middle of each search and right after it: the resumed game
/// must get the same robot, not a second one, and tell the same news. The
/// next action takes the line away.
#[test]
fn an_eyebot_in_view_is_told_in_both_languages() {
    let mut game = start(CampaignRules::default());
    let mut told = false;
    for search in 1..=40 {
        let world = &mut game.mission.world;
        world.schedule_event(TimedEventKind::Wanted, 1800).unwrap();
        let bytes = encode(&game);
        let mut resumed = resume(&bytes);
        assert_eq!(encode(&resumed), bytes);
        assert!(!tells(&resumed));
        while game.mission.world.event_queued(TimedEventKind::Wanted) {
            for run in [&mut game, &mut resumed] {
                run.key('.').unwrap();
            }
        }
        assert_eq!(encode(&resumed), encode(&game));
        assert_eq!(eyebots(&game), search);
        game = resumed;
        let seen = game.mission.world.timed_event_report().is_some();
        assert_eq!(tells(&game), seen);
        if seen {
            told = true;
            break;
        }
    }
    assert!(told);
    game.key('.').unwrap();
    assert!(!tells(&game));
}

/// A wait of five minutes must end when an eyebot comes down in view, so
/// that the player can react. Wait through one search after another until
/// one does, then compare the clock with the second of its news.
#[test]
fn a_long_wait_ends_when_an_eyebot_comes_into_view() {
    let mut game = start(CampaignRules::default());
    for _ in 0..100 {
        let before = game.mission.world.timed_event_report();
        let world = &mut game.mission.world;
        if !world.event_queued(TimedEventKind::Wanted) {
            world.schedule_event(TimedEventKind::Wanted, 1800).unwrap();
        }
        game.replay("~2").unwrap();
        let world = &game.mission.world;
        if let Some(report) = world.timed_event_report().filter(|&r| Some(r) != before) {
            let second = report.second * u64::from(crt_core::MOVES_PER_TURN);
            assert_eq!(world.elapsed_moves(), second);
            assert!(tells(&game));
            return;
        }
    }
    panic!("no eyebot came down in view");
}

/// Lists report in their own words and leave no plain outcome. Work through
/// a list until an eyebot comes down in view. The row under the map and the
/// message log must still tell of it, and the next action takes it away.
#[test]
fn an_action_with_its_own_report_still_tells_of_the_eyebot() {
    let mut game = start(CampaignRules::default());
    let logged = |game: &Session| {
        let rows = game.history.rows();
        rows.filter(|(_, entry)| entry.message.text(Language::En).trim() == NEWS.1)
            .count()
    };
    let mut told = false;
    for _ in 0..40 {
        let world = &mut game.mission.world;
        world.schedule_event(TimedEventKind::Wanted, 1800).unwrap();
        // A search ends with an eyebot or after its half hour.
        for _ in 0..1800 {
            if !game.mission.world.event_queued(TimedEventKind::Wanted) {
                break;
            }
            game.replay("{test-list:0:e}").unwrap();
            assert_eq!(game.mission.last, None);
        }
        assert!(!game.mission.world.event_queued(TimedEventKind::Wanted));
        if game.mission.world.timed_event_report().is_some() {
            told = true;
            break;
        }
    }
    assert!(told);
    assert!(tells(&game));
    assert_eq!(logged(&game), 1);
    game.key('.').unwrap();
    assert!(!tells(&game));
}

/// A campaign of v0.208 has none of this. It refuses the search, and an hour
/// of waiting leaves no trace of the new rules in its checkpoint.
#[test]
fn an_earlier_campaign_knows_no_search() {
    let mut old = start(CampaignRules::Wave(Wave::of_release("0.208.0").unwrap()));
    let world = &mut old.mission.world;
    assert!(world.schedule_event(TimedEventKind::Wanted, 1800).is_err());
    old.replay("~3").unwrap();
    let saved = serde_json::to_value(old.mission.world.snapshot().unwrap()).unwrap();
    assert!(saved.get("timed_events").is_none());
    let bytes = encode(&old);
    assert_eq!(encode(&resume(&bytes)), bytes);
    assert_eq!(eyebots(&old), 0);
}

/// What: the line under the map tells of an alarm that the last action set
/// off. Why: without it the police robots come out of nowhere. How: bash an
/// alarmed door next to the survivor and read both screen sizes and the line
/// for a client without a terminal.
#[test]
fn an_alarm_is_told_in_both_languages() {
    use crt_core::{Calendar, MapSpec, Point};
    let (data, _) = checkout();
    let spec: MapSpec = serde_json::from_value(serde_json::json!({
        "rows": [".#..."], "fill_ter": "t_floor",
        "terrain": {"#": "t_door_locked_alarm"}
    }))
    .unwrap();
    let mut world = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    let noon = Calendar::new(0, 12, 14).unwrap();
    world.enable_settlement(noon).unwrap();
    world.enable_senses(noon).unwrap();
    let mut game = start(CampaignRules::default());
    game.mission.world = world;
    game.mission.world.bash_at(Point { x: 1, y: 0 }).unwrap();
    for lang in [Language::Ko, Language::En] {
        let text = lang.text("경보가 울립니다!", "An alarm goes off!");
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            assert!(sized_frame(&game, lang, cols, rows).contains(text));
        }
        let shown = serde_json::to_value(Snapshot::new(&game, Status::default(), lang)).unwrap();
        assert_eq!(shown["hud"]["event"].as_str().unwrap().trim(), text);
    }
}
