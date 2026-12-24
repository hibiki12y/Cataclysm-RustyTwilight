//! Tests for `robot-social` (`gates::ROBOT_SOCIAL`):
//! - `PARROT` and `PARROT_AT_DANGER` emit lines from `speech` data with sound.
//! - `PARROT_AT_DANGER` speaks only when an enemy is visible.
//! - `PHOTOGRAPH` checks police identity badges and dispatches W21 robot
//!   backup at most once.
//! - Pre-wave (`0.209.0`) worlds keep social robot rules disabled.

use crt_core::{
    Calendar, Catalog, MapSpec, PhotoOutcome, Point, Survivor, TimedEventKind, Wave, World,
};
use serde_json::json;
use std::sync::OnceLock;

fn catalog() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_dirt","name":"dirt","move_cost":2,"symbol":".",
                    "flags":["TRANSPARENT"]},
                {"type":"terrain","id":"t_wall","name":"wall","move_cost":0,"symbol":"#",
                    "flags":["NOITEM"]},
                {"type":"MONSTER","id":"parrot_bot","hp":40,"speed":100,"aggression":0,"morale":100,
                    "melee_dice":1,"melee_dice_sides":1,"flags":[]},
                {"type":"MONSTER","id":"eyebot","hp":40,"speed":100,"aggression":0,"morale":100,
                    "melee_dice":1,"melee_dice_sides":1,"flags":["POLICE_EYEBOT"]},
                {"type":"speech","speaker":"parrot_bot","sound":"\"Papaya!\"","volume":80},
                {"type":"mutation","id":"PROF_POLICE","name":"Police Officer","points":0},
                {"type":"ARMOR","id":"badge_deputy","name":"badge","volume":"50 ml",
                    "weight":"20 g","symbol":",","covers":["TORSO"],"coverage":1}
            ])
            .to_string(),
        )
        .unwrap()
    })
}

fn older() -> Wave {
    Wave::of_release("0.209.0").unwrap()
}

fn yard(rows: &[&str], player: Point, wave: Wave) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_dirt",
        "terrain": { ".": "t_dirt", "#": "t_wall" }
    }))
    .unwrap();
    let mut w = World::new(spec.build(catalog()).unwrap(), player).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(catalog())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_lifecycle(3).unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.seed_combat(42);
    w
}

/// `PARROT` emits a `speech` line with sound volume 80; `PARROT_AT_DANGER`
/// speaks only when the survivor is visible (blocked by a wall stays silent).
#[test]
fn parrot_emits_speech_sound_and_danger_respects_sight() {
    let rows = vec!["...........", "....#......", "..........."];
    let mut w = yard(&rows, Point { x: 2, y: 1 }, Wave::CURRENT);
    w.spawn_monster(Point { x: 6, y: 1 }, "parrot_bot").unwrap();

    // Behind a wall: PARROT_AT_DANGER stays silent.
    assert!(w.monster_parrot(0, true).unwrap().is_none());
    assert_eq!(w.sound_at(Point { x: 6, y: 1 }), 0);

    // Regular PARROT speaks regardless of sight and produces audible noise.
    let line = w.monster_parrot(0, false).unwrap().expect("speech line");
    assert_eq!(line.text, "\"Papaya!\"");
    assert_eq!(line.volume, 80);
    assert!(w.sound_at(Point { x: 6, y: 1 }) >= 80);

    // With clear line of sight, PARROT_AT_DANGER speaks.
    let mut open = yard(
        &["...........", "...........", "..........."],
        Point { x: 2, y: 1 },
        Wave::CURRENT,
    );
    open.spawn_monster(Point { x: 6, y: 1 }, "parrot_bot")
        .unwrap();
    let line = open.monster_parrot(0, true).unwrap().expect("speech line");
    assert_eq!(line.text, "\"Papaya!\"");
    assert_eq!(line.volume, 80);
}

/// `PHOTOGRAPH` schedules `TimedEventKind::RobotAttack` once, ignores
/// repeated photographs while backup is queued, and ignores out-of-range targets.
#[test]
fn photograph_dispatches_robot_attack_once_and_respects_range() {
    let rows = vec!["...........", "...........", "..........."];
    let mut w = yard(&rows, Point { x: 2, y: 1 }, Wave::CURRENT);
    w.spawn_monster(Point { x: 10, y: 1 }, "eyebot").unwrap();
    // Distance 8 > 6: ignored.
    assert_eq!(w.monster_photograph(0).unwrap(), PhotoOutcome::Ignored);
    assert!(!w.event_queued(TimedEventKind::RobotAttack));

    // Distance 4 <= 6: dispatches once.
    w.spawn_monster(Point { x: 6, y: 1 }, "eyebot").unwrap();
    assert_eq!(w.monster_photograph(1).unwrap(), PhotoOutcome::Dispatched);
    assert!(w.event_queued(TimedEventKind::RobotAttack));

    // Second photograph while queued does not double-dispatch.
    assert_eq!(w.monster_photograph(1).unwrap(), PhotoOutcome::Ignored);
}

/// Pre-wave (`0.209.0`) worlds keep `PARROT` and `PHOTOGRAPH` disabled.
#[test]
fn older_wave_keeps_robot_social_disabled() {
    let rows = vec!["...........", "...........", "..........."];
    let mut w = yard(&rows, Point { x: 2, y: 1 }, older());
    w.spawn_monster(Point { x: 6, y: 1 }, "parrot_bot").unwrap();
    w.spawn_monster(Point { x: 5, y: 1 }, "eyebot").unwrap();
    assert!(w.monster_parrot(0, false).is_err());
    assert!(w.monster_photograph(1).is_err());
}
