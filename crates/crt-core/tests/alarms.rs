//! Doors, glass and cases with an alarm (the package w-alarm). BN's
//! `map::bash_ter_furn` and `map::shoot` set off a sound of volume 90 and call
//! the police on every square with the `ALARMED` flag.

use std::{path::Path, sync::OnceLock};

use crt_core::{
    Action, Calendar, Catalog, MapSpec, Outcome, Point, Survivor, TimedEventKind, Wave, World,
};
use serde_json::{json, Value};

const HOME: Point = Point { x: 3, y: 3 };
const AT: Point = Point { x: 4, y: 3 };
const TERRAIN: [&str; 9] = [
    "t_atm",
    "t_door_locked_alarm",
    "t_ticket_machine",
    "t_ticket_vendor",
    "t_wall_glass_alarm",
    "t_wall_glass_alarm_taped",
    "t_window_alarm",
    "t_window_alarm_taped",
    "t_window_bars_alarm",
];

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

const FURNITURE: [&str; 3] = ["f_aut_gas_console", "f_vending_reinforced", "f_vending_c"];

fn alarmed_terrain() -> Vec<String> {
    let mut ids: Vec<String> = data()
        .terrains()
        .filter(|d| d.flags.contains("ALARMED"))
        .map(|d| d.id.clone())
        .collect();
    ids.sort();
    ids
}

/// A new game at noon with `terrain` or `furniture` east of the survivor.
fn world_at(terrain: &str, furniture: Option<&str>, wave: Wave, player: Point) -> World<'static> {
    let mut rows = vec!["............".to_owned(); 7];
    rows[3] = "....T.......".into();
    let mut marks = serde_json::Map::new();
    if let Some(id) = furniture {
        marks.insert("T".into(), json!(id));
    }
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows, "fill_ter": "t_dirt",
        "terrain": {"T": terrain}, "furniture": marks,
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), player).unwrap();
    w.enable_wave(wave).unwrap();
    w.seed_combat(1);
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    let noon = Calendar::new(0, 12, 14).unwrap();
    w.enable_settlement(noon).unwrap();
    w.enable_lifecycle(5).unwrap();
    w.enable_senses(noon).unwrap();
    w
}

fn door(wave: Wave) -> World<'static> {
    world_at("t_door_locked_alarm", None, wave, HOME)
}

fn police(w: &World<'_>) -> Vec<(u64, Point)> {
    w.timed_events()
        .iter()
        .filter(|e| e.kind == TimedEventKind::Wanted)
        .map(|e| (e.until - e.since, e.square))
        .collect()
}

fn saved(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// What: all 9 terrains and 3 furniture of BN with `ALARMED` sound when
/// bashed. Why: the flag is data, so a missed record would be silent. How:
/// bash each one once and look for the alarm, its noise and the police.
#[test]
fn every_alarmed_tile_sounds_when_bashed() {
    let mut terrain: Vec<_> = TERRAIN.iter().map(|&s| s.to_owned()).collect();
    terrain.sort();
    assert_eq!(alarmed_terrain(), terrain);
    let cases = terrain
        .iter()
        .map(|t| (t.as_str(), None))
        .chain(FURNITURE.iter().map(|&f| ("t_floor", Some(f))));
    for (ter, furn) in cases {
        let mut w = world_at(ter, furn, Wave::CURRENT, HOME);
        assert!(!w.alarm_sounded_since(0));
        w.bash_at(AT).unwrap();
        assert!(w.alarm_sounded_since(0), "{ter} {furn:?}");
        assert_eq!(police(&w), [(1800, AT)], "{ter} {furn:?}");
    }
}

/// What: while the police are on their way, another blow is silent and adds no
/// event. Why: BN tests `queued(TIMED_EVENT_WANTED)` before the sound. How:
/// bash twice and compare the events and the news of the second action.
#[test]
fn a_second_blow_is_silent_while_the_police_search() {
    let mut w = door(Wave::CURRENT);
    w.bash_at(AT).unwrap();
    let first = police(&w);
    assert_eq!(first.len(), 1);
    let start = w.elapsed_moves();
    w.bash_at(AT).unwrap();
    assert_eq!(police(&w), first);
    assert!(!w.alarm_sounded_since(start));
}

/// What: an eyebot comes within the half hour of the search. Why: this is what
/// the alarm does in play; BN's eyebot then calls the police robots. How: save
/// right after the blow, wait in both games and compare.
#[test]
fn the_search_brings_an_eyebot_and_survives_a_save() {
    let mut alarm = door(Wave::CURRENT);
    alarm.bash_at(AT).unwrap();
    let mut resumed = door(Wave::CURRENT);
    resumed
        .restore_snapshot(&alarm.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(saved(&resumed), saved(&alarm));
    for w in [&mut alarm, &mut resumed] {
        for _ in 0..1800 {
            if police(w).is_empty() {
                break;
            }
            w.apply(Action::Wait);
        }
        assert!(police(w).is_empty());
        assert!(w.monsters().iter().any(|m| m.kind.id() == "mon_eyebot"));
    }
    assert_eq!(saved(&resumed), saved(&alarm));
}

/// What: a shot on the alarmed square sets it off from any distance, and a
/// blow by the survivor blames them only nearby. Why: BN's `shoot` schedules
/// without the distance test of `bash_ter_furn`. How: load a pistol and shoot
/// the glass from three squares away.
#[test]
fn a_shot_sounds_the_alarm_and_calls_the_police() {
    let from = Point { x: 0, y: 3 };
    let mut w = world_at("t_window_alarm", None, Wave::CURRENT, from);
    let beside = Point { x: 0, y: 2 };
    for id in ["glock_19", "glockmag", "9mm"] {
        let item = w.place_single_by_id(beside, id).unwrap();
        w.apply(Action::Pickup(item));
        if id == "glock_19" && !w.instance(item).unwrap().equipped {
            w.apply(Action::ToggleInstance(item));
        }
    }
    for _ in 0..3 {
        w.apply(Action::Reload);
    }
    for _ in 0..5 {
        let start = w.elapsed_moves();
        assert_eq!(w.apply(Action::Shoot(AT)), Outcome::Fired);
        if w.alarm_sounded_since(start) {
            assert_eq!(police(&w), [(1800, AT)]);
            return;
        }
    }
    panic!("no shot touched the alarmed glass");
}

/// What: a campaign of an earlier release has no alarm on a blow. Why: its
/// replays and saves must not change. How: bash the alarmed door with the
/// rules of 0.209.0 and find no news and no police.
#[test]
fn an_earlier_campaign_keeps_its_silence() {
    let mut w = door(Wave::of_release("0.209.0").unwrap());
    let _ = w.bash_at(AT);
    assert!(!w.alarm_sounded_since(0));
    assert!(police(&w).is_empty());
}

/// What: smashing a nearby alarmed tile increments `triggers_alarm`, while
/// shooting does not. Why: BN records `triggers_alarm` in `bash_ter_furn`
/// (when `rl_dist <= 3`), whereas `map::shoot` does not send the event. How:
/// trigger each path and check the statistic catalog value across a save.
#[test]
fn triggers_alarm_stat_matches_bn_bash_and_shot() {
    let triggers = |w: &World<'_>| {
        w.statistics()
            .unwrap()
            .rows()
            .find(|(e, _)| **e == crt_core::Happening::TriggersAlarm)
            .map_or(0, |(_, n)| n)
    };
    let mut w = door(Wave::CURRENT);
    assert_eq!(triggers(&w), 0);
    w.bash_at(AT).unwrap();
    assert_eq!(triggers(&w), 1);
    let mut resumed = door(Wave::CURRENT);
    resumed
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(triggers(&resumed), 1);

    // Shooting calls the police without recording `triggers_alarm`.
    let from = Point { x: 0, y: 3 };
    let mut shooter = world_at("t_window_alarm", None, Wave::CURRENT, from);
    let beside = Point { x: 0, y: 2 };
    for id in ["glock_19", "glockmag", "9mm"] {
        let item = shooter.place_single_by_id(beside, id).unwrap();
        shooter.apply(Action::Pickup(item));
        if id == "glock_19" && !shooter.instance(item).unwrap().equipped {
            shooter.apply(Action::ToggleInstance(item));
        }
    }
    for _ in 0..3 {
        shooter.apply(Action::Reload);
    }
    for _ in 0..5 {
        let start = shooter.elapsed_moves();
        assert_eq!(shooter.apply(Action::Shoot(AT)), Outcome::Fired);
        if shooter.alarm_sounded_since(start) {
            assert_eq!(triggers(&shooter), 0);
            return;
        }
    }
    panic!("no shot touched the alarmed glass");
}
