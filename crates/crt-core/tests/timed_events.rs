//! Events that wait for their moment: robots, withering roots and a strange sky.
use crt_core::{
    Calendar, Catalog, MapSpec, Point, Survivor, TimedEventKind, TimedEventNotice, Visibility,
    Wave, World,
};
use serde_json::{json, Value};
use std::{collections::BTreeSet, sync::OnceLock};
use TimedEventKind::*;

const SECOND: u32 = 100;
const MINUTE: u32 = 60 * SECOND;
/// The length that BN gives a search by the police.
const SEARCH: u32 = 30 * 60;

fn records() -> Vec<Value> {
    let robot = |id: &str| json!({"type":"MONSTER","id":id,"name":id,"hp":80,"speed":0,"flags":["IMMOBILE","ELECTRONIC"]});
    vec![
        json!({"type":"terrain","id":"t_dirt","name":"soil","move_cost":2,"symbol":".","flags":["TRANSPARENT"]}),
        json!({"type":"terrain","id":"t_floor","copy-from":"t_dirt","roof":"roof"}),
        json!({"type":"terrain","id":"t_water_dp","copy-from":"t_dirt","flags":["TRANSPARENT","SWIMMABLE","DEEP_WATER"]}),
        json!({"type":"terrain","id":"t_root_wall","name":"root wall","move_cost":0,"symbol":"#","roof":"roof"}),
        json!({"type":"terrain","id":"t_underbrush","copy-from":"t_dirt","move_cost":6}),
        robot("mon_eyebot"),
        robot("mon_copbot"),
        robot("mon_riotbot"),
    ]
}

fn catalog(more: &[Value]) -> Catalog {
    let rows = [&records()[..], more].concat();
    Catalog::from_json(&json!(rows).to_string()).unwrap()
}

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| catalog(&[]))
}

#[derive(Clone, Copy)]
struct Place<'r> {
    rows: &'r [&'r str],
    player: Point,
    seed: u64,
    wave: Option<Wave>,
}

const FIELD: &[&str] = &["........................"; 24];
const HOUSE: &[&str] = &["iiiiiiiiiiiiiiiiiiiiiiii"; 24];

impl<'r> Place<'r> {
    fn new(rows: &'r [&'r str]) -> Self {
        Self {
            rows,
            player: Point { x: 6, y: 6 },
            seed: 42,
            wave: Some(Wave::CURRENT),
        }
    }

    fn map<'a>(&self, data: &'a Catalog) -> World<'a> {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows":self.rows,"fill_ter":"t_dirt",
            "terrain":{"i":"t_floor","#":"t_root_wall","w":"t_water_dp"}
        }))
        .unwrap();
        World::new(spec.build(data).unwrap(), self.player).unwrap()
    }

    /// A new game at noon.
    fn world<'a>(&self, data: &'a Catalog) -> World<'a> {
        let mut w = self.map(data);
        if let Some(wave) = self.wave {
            w.enable_wave(wave).unwrap();
        }
        w.seed_combat(self.seed);
        w.set_survivor(Survivor::new(data)).unwrap();
        let noon = Calendar::new(0, 12, 14).unwrap();
        w.enable_settlement(noon).unwrap();
        w.enable_lifecycle(self.seed).unwrap();
        w.enable_senses(noon).unwrap();
        w
    }

    fn resume<'a>(&self, data: &'a Catalog, saved: &Value) -> anyhow::Result<World<'a>> {
        let mut w = self.world(data);
        w.restore_snapshot(&serde_json::from_value(saved.clone())?, |_| {
            Ok(self.map(data))
        })?;
        Ok(w)
    }

    /// Save, load and check that the same state is saved again.
    fn reload<'a>(&self, w: &World<'a>) -> World<'a> {
        let next = self.resume(w.map().catalog(), &save(w)).unwrap();
        assert_eq!(save(&next), save(w));
        next
    }
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// Every robot on the active map, as its species and square.
fn robots(w: &World<'_>) -> Vec<(String, Point)> {
    w.monsters()
        .iter()
        .map(|m| (m.kind.id().to_owned(), m.position))
        .collect()
}

fn count(w: &World<'_>, terrain: &str) -> usize {
    let map = w.map();
    (0..map.height())
        .flat_map(|y| (0..map.width()).map(move |x| Point { x, y }))
        .filter(|&p| map.at(p).unwrap().terrain.id == terrain)
        .count()
}

/// BN looks for the survivor once in 50 turns on average and stops after one
/// eyebot. Search with many seeds: each search ends with one eyebot, on time,
/// under the open sky and not in the lake, and the mean wait is near 50.
#[test]
fn a_search_sends_one_eyebot_under_the_open_sky() {
    let rows: Vec<String> = (0..24)
        .map(|y| {
            if y < 12 {
                "iiiiiiiiiiiiwwwwww......"
            } else {
                "iiiiiiiiiiiiiiiiiiiiiiii"
            }
            .into()
        })
        .collect();
    let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
    let (mut waits, mut squares) = (0, BTreeSet::new());
    for seed in 0..100 {
        let mut w = Place {
            seed,
            ..Place::new(&rows)
        }
        .world(data());
        assert!(!w.event_queued(Wanted));
        w.schedule_event(Wanted, SEARCH).unwrap();
        assert!(w.event_queued(Wanted));
        while w.event_queued(Wanted) {
            assert!(robots(&w).is_empty());
            w.advance_time(SECOND).unwrap();
        }
        let found = robots(&w);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, "mon_eyebot");
        let at = found[0].1;
        assert!(at.x >= 18 && at.y < 12, "{at:?}");
        squares.insert((at.x, at.y));
        let second = w.elapsed_moves() / 100;
        assert!((1..=u64::from(SEARCH)).contains(&second));
        let report = w.timed_event_report().unwrap();
        assert_eq!(
            (report.notice, report.second),
            (TimedEventNotice::Eyebot, second)
        );
        waits += second;
        w.advance_time(SEARCH * SECOND).unwrap();
        assert_eq!(robots(&w).len(), 1);
    }
    assert!((3500..6500).contains(&waits), "{waits}");
    assert!(squares.len() > 40);
}

/// Indoors nobody finds the survivor, and the search is over after its time.
/// Who goes outside before that is found after all.
#[test]
fn a_search_waits_for_a_survivor_indoors() {
    let house = Place::new(HOUSE);
    let mut w = house.world(data());
    w.schedule_event(Wanted, SEARCH).unwrap();
    w.advance_time(SEARCH * SECOND - 1).unwrap();
    assert!(w.event_queued(Wanted));
    let mut left = house.reload(&w);
    left.advance_time(1).unwrap();
    assert!(!left.event_queued(Wanted) && robots(&left).is_empty());

    let mut w = house.world(data());
    w.schedule_event(Wanted, SEARCH).unwrap();
    w.advance_time(10 * MINUTE).unwrap();
    w.enter_zone("frontier/1/0", Some(Place::new(FIELD).map(data())))
        .unwrap();
    w.advance_time(15 * MINUTE).unwrap();
    assert_eq!(robots(&w)[0].0, "mon_eyebot");
    assert!(!w.event_queued(Wanted));
}

/// A long wait must not skip past the arrival of an eyebot. Wait for the
/// whole search in one call: it has to end in the second of the news.
#[test]
fn a_wait_ends_when_an_eyebot_comes_into_view() {
    let mut w = Place::new(FIELD).world(data());
    w.schedule_event(Wanted, SEARCH).unwrap();
    w.advance_wait(SEARCH * SECOND).unwrap();
    let report = w.timed_event_report().unwrap();
    assert_eq!(w.elapsed_moves(), report.second * u64::from(SECOND));
    // Old news does not end the next wait.
    let then = w.elapsed_moves();
    w.advance_wait(MINUTE).unwrap();
    assert_eq!(w.elapsed_moves(), then + u64::from(MINUTE));
}

/// An eyebot that comes down out of sight is there, but nothing tells of it.
#[test]
fn an_unseen_eyebot_is_not_reported() {
    let mut rows = vec!["iiiiiiiiiiiiiiiiiiiiiiii"; 24];
    rows[10] = "########################";
    rows[20] = "........................";
    let mut w = Place::new(&rows).world(data());
    w.schedule_event(Wanted, SEARCH).unwrap();
    w.advance_time(SEARCH * SECOND).unwrap();
    assert_eq!(robots(&w).len(), 1);
    assert_eq!(w.timed_event_report(), None);
}

/// DISABLE_ROBOT_RESPONSE stops the eyebots and, as in BN, not the police
/// robots. The option counts as one that CRT obeys.
#[test]
fn a_world_without_robot_response_gets_no_eyebot() {
    let option = |value: bool| json!({"type":"EXTERNAL_OPTION","name":"DISABLE_ROBOT_RESPONSE","stype":"bool","value":value});
    for (off, eyebots) in [(false, 1), (true, 0)] {
        let data = catalog(&[option(off)]);
        let mut w = Place::new(FIELD).world(&data);
        w.schedule_event(Wanted, SEARCH).unwrap();
        w.advance_time(SEARCH * SECOND).unwrap();
        assert_eq!(robots(&w).len(), eyebots);
        w.schedule_event(RobotAttack, 20).unwrap();
        w.advance_time(20 * SECOND).unwrap();
        assert_eq!(robots(&w).len(), eyebots + 1);
        assert_eq!(data.options().without_effect(&[]).count(), 0);
    }
}

/// A police robot comes at the very second, at the corner away from the
/// survivor. Both kinds must turn up about equally often.
#[test]
fn a_police_robot_comes_on_time() {
    let mut riot = 0;
    for seed in 0..200 {
        let mut w = Place {
            seed,
            ..Place::new(FIELD)
        }
        .world(data());
        w.advance_time(50).unwrap();
        w.schedule_event(RobotAttack, 15).unwrap();
        w.advance_time(15 * SECOND - 51).unwrap();
        assert!(robots(&w).is_empty());
        w.advance_time(1).unwrap();
        let found = robots(&w);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].1, Point { x: 23, y: 23 });
        assert!(["mon_copbot", "mon_riotbot"].contains(&found[0].0.as_str()));
        riot += u32::from(found[0].0 == "mon_riotbot");
        assert!(w.timed_events().is_empty());
    }
    assert!((70..130).contains(&riot), "{riot}");
}

/// BN measures from the reported place in submaps of 12 squares and gives up
/// beyond four. Leave for other maps before the robot comes. One region is
/// two submaps, a floor counts as one, and a site without coordinates is
/// nowhere. The robot follows from the side where the alarm was.
#[test]
fn a_police_robot_follows_only_a_short_way() {
    let field = Place::new(FIELD);
    let west = Point { x: 0, y: 23 };
    let east = Point { x: 23, y: 23 };
    for (zone, arrival) in [
        ("frontier/1/0", Some(west)),
        ("frontier/2/0", Some(west)),
        ("frontier/3/0", None),
        ("frontier/-2/0", Some(east)),
        ("frontier/2/2", None),
        ("level/0/0/-1", Some(east)),
        ("level/0/0/-5", None),
        ("somewhere", None),
    ] {
        let mut w = field.world(data());
        w.schedule_event(RobotAttack, 20).unwrap();
        w.advance_time(10 * SECOND).unwrap();
        w.enter_zone(zone, Some(field.map(data()))).unwrap();
        let mut w = field.reload(&w);
        w.advance_time(10 * SECOND).unwrap();
        assert!(w.timed_events().is_empty());
        let at: Vec<_> = robots(&w).into_iter().map(|(_, at)| at).collect();
        assert_eq!(at, Vec::from_iter(arrival), "{zone}");
        // Nobody waits on the map that the survivor left.
        w.enter_zone("valley", None).unwrap();
        assert!(robots(&w).is_empty(), "{zone}");
    }
    // Back in time, the survivor meets it where the alarm was.
    let mut w = field.world(data());
    w.schedule_event(RobotAttack, 20).unwrap();
    w.enter_zone("somewhere", Some(field.map(data()))).unwrap();
    w.advance_time(10 * SECOND).unwrap();
    w.enter_zone("valley", None).unwrap();
    w.advance_time(10 * SECOND).unwrap();
    assert_eq!(robots(&w).len(), 1);
}

/// A third of the root walls turns into brush after the last second, and the
/// map keeps them. A survivor who is elsewhere by then changes nothing here.
#[test]
fn roots_wither_around_a_survivor_who_stays() {
    let mut rows = vec!["########################"; 24];
    rows[6] = "........................";
    let grove = Place::new(&rows);
    let walls = 23 * 24;
    let mut w = grove.world(data());
    w.schedule_event(RootsDie, 600).unwrap();
    w.advance_time(10 * MINUTE - 1).unwrap();
    assert_eq!(count(&w, "t_root_wall"), walls);
    let mut away = grove.reload(&w);
    let mut w = grove.reload(&w);
    w.advance_time(1).unwrap();
    let brush = count(&w, "t_underbrush");
    assert!((150..220).contains(&brush), "{brush}");
    assert_eq!(count(&w, "t_root_wall"), walls - brush);
    w.advance_time(20 * MINUTE).unwrap();
    assert_eq!(count(&grove.reload(&w), "t_underbrush"), brush);

    away.enter_zone("frontier/1/0", Some(grove.map(data())))
        .unwrap();
    away.advance_time(1).unwrap();
    assert!(count(&away, "t_underbrush") > 0);
    away.enter_zone("valley", None).unwrap();
    away.advance_time(20 * MINUTE).unwrap();
    assert_eq!(count(&away, "t_underbrush"), 0);
    assert!(away.timed_events().is_empty());
}

/// The sky fades to the dark, comes back and is as it was. Read the light at
/// quarters of the time, and once more after a save in the darkest second.
#[test]
fn the_sky_dims_and_lights_up_again() {
    let field = Place::new(FIELD);
    let mut w = field.world(data());
    let noon = w.ambient_light();
    assert_eq!(noon, 100);
    w.schedule_event(Dim, 300).unwrap();
    assert_eq!(w.ambient_light(), noon);
    let mut seen = Vec::new();
    for _ in 0..4 {
        w.advance_time(75 * SECOND).unwrap();
        w = field.reload(&w);
        seen.push(w.ambient_light());
    }
    assert_eq!(seen, [50, 1, 50, 100]);
    assert!(w.timed_events().is_empty());
}

/// Arrive on a new map in the darkest second, just before its roots wither.
/// The change must not show the far end of the field for a moment, as it
/// would if the sky were bright again while the event is at work.
#[test]
fn roots_that_wither_in_the_dark_reveal_nothing() {
    let mut rows = FIELD.to_vec();
    rows[12] = "########................";
    let field = Place::new(&rows);
    let far = Point { x: 23, y: 0 };
    let mut w = field.world(data());
    assert_eq!(w.visibility(far), Visibility::Visible);
    w.schedule_event(RootsDie, 150).unwrap();
    w.schedule_event(Dim, 300).unwrap();
    w.advance_time(149 * SECOND).unwrap();
    w.enter_zone("frontier/1/0", Some(field.map(data())))
        .unwrap();
    assert_eq!(w.visibility(far), Visibility::Unseen);
    w.advance_time(SECOND).unwrap();
    assert!(count(&w, "t_underbrush") > 0);
    assert_eq!(w.visibility(far), Visibility::Unseen);
}

/// An artifact turns midnight into day for its time. While it lasts, a sky
/// that something else dims stays bright, too.
#[test]
fn an_artifact_lights_up_the_night() {
    let field = Place::new(FIELD);
    let mut w = field.world(data());
    w.advance_time(12 * 60 * MINUTE).unwrap();
    let night = w.ambient_light();
    assert!(night < 20, "{night}");
    w.schedule_event(ArtifactLight, 180).unwrap();
    w.schedule_event(Dim, 300).unwrap();
    assert_eq!(w.ambient_light(), 100);
    w.advance_time(3 * MINUTE - 1).unwrap();
    let mut w = field.reload(&w);
    assert_eq!(w.ambient_light(), 100);
    w.advance_time(1).unwrap();
    assert!(!w.event_queued(ArtifactLight) && w.event_queued(Dim));
    assert!(w.ambient_light() < night);
    w.advance_time(2 * MINUTE).unwrap();
    assert_eq!(w.ambient_light(), night);
}

/// Start all kinds at once. One long wait, many short ones and a save after
/// each of these must all end in the same world with the same robots.
#[test]
fn saves_and_short_waits_change_nothing() {
    let mut rows = FIELD.to_vec();
    rows[2] = "########################";
    let field = Place::new(&rows);
    let start = || {
        let mut w = field.world(data());
        for (kind, seconds) in [
            (Wanted, SEARCH),
            (RobotAttack, 17),
            (RobotAttack, 30),
            (RootsDie, 600),
            (Dim, 300),
            (ArtifactLight, 180),
        ] {
            w.schedule_event(kind, seconds).unwrap();
        }
        assert_eq!(w.timed_events().len(), 6);
        w
    };
    let mut long = start();
    long.advance_time(SEARCH * SECOND).unwrap();
    let mut short = start();
    for _ in 0..SEARCH * SECOND / 750 {
        short.advance_time(750).unwrap();
        short = field.reload(&short);
    }
    assert_eq!(save(&short), save(&long));
    assert_eq!(robots(&long).len(), 3);
    assert!(long.timed_events().is_empty());
}

/// A game of an earlier release refuses new events, so nothing changes in it.
/// Without events the new key stays out of a save of any release.
#[test]
fn earlier_games_have_no_events() {
    for wave in [None, Wave::of_release("0.208.0"), Some(Wave::CURRENT)] {
        let field = Place {
            wave,
            ..Place::new(FIELD)
        };
        let mut w = field.world(data());
        w.advance_time(MINUTE).unwrap();
        let before = save(&w);
        assert!(before.get("timed_events").is_none());
        if wave == Some(Wave::CURRENT) {
            w.schedule_event(Dim, 1).unwrap();
            assert!(save(&w).get("timed_events").is_some());
            continue;
        }
        assert!(w.schedule_event(Dim, 1).is_err());
        assert_eq!(save(&w), before);
        // Such a save cannot bring an event along either.
        let mut forged = before;
        forged["timed_events"] = json!({"queue":[{"kind":"dim","since":0,"until":90,
            "zone":"valley","square":{"x":0,"y":0},"roll":1}]});
        assert!(field.resume(data(), &forged).is_err());
    }
}

/// A world refuses an event that it could not finish: without a population
/// for robots, without a site for the roots, or without any time.
#[test]
fn an_event_that_cannot_be_played_is_refused() {
    let mut bare = Place::new(FIELD).map(data());
    bare.enable_wave(Wave::CURRENT).unwrap();
    for kind in [Wanted, RobotAttack, RootsDie] {
        assert!(bare.schedule_event(kind, 5).is_err());
    }
    for seconds in [0, u32::MAX] {
        assert!(bare.schedule_event(Dim, seconds).is_err());
    }
    assert!(bare.timed_events().is_empty());
}

/// Change one value of a good save at a time. A time that has passed, an
/// unknown place and a notice from the future must all be refused.
#[test]
fn damaged_events_are_refused() {
    let field = Place::new(FIELD);
    let mut w = field.world(data());
    w.advance_time(MINUTE).unwrap();
    w.schedule_event(Wanted, SEARCH).unwrap();
    let good = save(&w);
    assert!(field.resume(data(), &good).is_ok());
    for (key, value) in [
        ("kind", json!("party")),
        ("since", json!(61)),
        ("until", json!(60)),
        ("until", json!(1_000_000)),
        ("zone", json!("nowhere")),
        ("square", json!({"x":24,"y":0})),
        ("strength", json!(1)),
    ] {
        let mut bad = good.clone();
        bad["timed_events"]["queue"][0][key] = value.clone();
        assert!(field.resume(data(), &bad).is_err(), "{key} {value}");
    }
    for report in [
        json!({"notice":"eyebot","second":61}),
        json!({"notice":"eyebot","second":0}),
        Value::Null,
    ] {
        let mut bad = good.clone();
        bad["timed_events"]["report"] = report.clone();
        assert!(field.resume(data(), &bad).is_err(), "{report}");
    }
}
