//! Tests for `robot-social` (`gates::ROBOT_SOCIAL`), driven by waited turns:
//! - `PARROT` and `PARROT_AT_DANGER` say lines from `speech` data with sound.
//! - `PARROT_AT_DANGER` speaks only when the monster sees its enemy.
//! - `PHOTOGRAPH` checks police identity badges, calls a police robot and is
//!   done for good.
//! - Pre-wave (`0.209.0`) worlds keep these attacks silent.

use crt_core::{
    Action, Calendar, Catalog, Direction, MapSpec, Point, Survivor, TimedEventKind, Wave, World,
};
use serde_json::json;
use std::sync::OnceLock;

fn catalog() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let monster = |id: &str, flags: &[&str], attack: &str| {
            json!({"type":"MONSTER","id":id,"hp":40,"speed":100,"aggression":100,"morale":100,
                "melee_dice":1,"melee_dice_sides":1,"flags":flags,
                "vision_day":20,"special_attacks":[[attack,0]]})
        };
        Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_dirt","name":"dirt","move_cost":2,"symbol":".",
                    "flags":["TRANSPARENT"]},
                {"type":"terrain","id":"t_mud","name":"mud","move_cost":3,"symbol":"m",
                    "flags":["TRANSPARENT"]},
                {"type":"terrain","id":"t_wall","name":"wall","move_cost":0,"symbol":"#",
                    "flags":["NOITEM"]},
                monster("parrot_bot", &["IMMOBILE"], "PARROT"),
                monster("guard_bot", &["IMMOBILE", "SEES"], "PARROT_AT_DANGER"),
                monster("eyebot", &["IMMOBILE", "POLICE_EYEBOT", "SEES"], "PHOTOGRAPH"),
                {"type":"speech","speaker":"parrot_bot","sound":"\"Papaya!\"","volume":80},
                {"type":"speech","speaker":"guard_bot","sound":"\"Halt!\"","volume":80}
            ])
            .to_string(),
        )
        .unwrap()
    })
}

fn yard(rows: &[&str], player: Point, wave: Wave) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_dirt",
        "terrain": { ".": "t_dirt", "#": "t_wall", "m": "t_mud" }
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

const OPEN_ROWS: [&str; 3] = ["...........", "...........", "..........."];

/// Wait turns until a notice carries `text`.
fn waits_for(w: &mut World<'static>, text: &str) -> bool {
    (0..400).any(|_| {
        w.apply(Action::Wait);
        w.attack_notices()
            .any(|n| n.line.is_some_and(|l| l.en.contains(text)))
    })
}

/// `PARROT` says its line, which is as loud as its data says, without sight of
/// the survivor; `PARROT_AT_DANGER` stays silent behind a wall.
#[test]
fn a_parrot_talks_on_its_own_and_the_guard_only_in_sight() {
    let rows = ["...........", "....#......", "..........."];
    let mut w = yard(&rows, Point { x: 2, y: 1 }, Wave::CURRENT);
    w.spawn_monster(Point { x: 6, y: 1 }, "guard_bot").unwrap();
    assert!(!waits_for(&mut w, "Halt!"));

    w.spawn_monster(Point { x: 6, y: 0 }, "parrot_bot").unwrap();
    assert!(waits_for(&mut w, "Papaya!"));
    assert!(w.sound_at(Point { x: 6, y: 0 }) >= 80);

    let mut open = yard(&OPEN_ROWS, Point { x: 2, y: 1 }, Wave::CURRENT);
    open.spawn_monster(Point { x: 6, y: 1 }, "guard_bot")
        .unwrap();
    assert!(waits_for(&mut open, "Halt!"));
}

/// Talk is tried once in each turn, also when the survivor's steps do not end
/// on whole turns: steps of 125 moves into and out of mud bring about one line
/// in twenty turns, not one in fifty.
#[test]
fn a_parrot_talks_while_actions_are_longer_than_a_turn() {
    let rows = ["...........", "...m.......", "..........."];
    let mut w = yard(&rows, Point { x: 2, y: 1 }, Wave::CURRENT);
    w.spawn_monster(Point { x: 6, y: 1 }, "parrot_bot").unwrap();
    let start = w.elapsed_moves();
    let talks = (0..2000)
        .filter(|step| {
            let way = [Direction::East, Direction::West][step % 2];
            w.apply(Action::Step(way));
            w.attack_notices().count() > 0
        })
        .count() as u64;
    let turns = (w.elapsed_moves() - start) / 100;
    assert_eq!(turns, 2500);
    assert!(talks > turns / 30, "{talks}");
}

/// A police eyebot within six squares photographs the survivor once: a police
/// robot is called and the eyebot does not try again.
#[test]
fn an_eyebot_photographs_once_and_calls_the_police() {
    let start = |x: u16| {
        let mut w = yard(&OPEN_ROWS, Point { x: 2, y: 1 }, Wave::CURRENT);
        w.spawn_monster(Point { x, y: 1 }, "eyebot").unwrap();
        w
    };
    let mut far = start(10);
    assert!(!waits_for(&mut far, "takes your picture"));
    assert!(!far.event_queued(TimedEventKind::RobotAttack));

    let mut w = start(6);
    let mut resumed = start(6);
    assert!(waits_for(&mut w, "takes your picture"));
    assert!(w.event_queued(TimedEventKind::RobotAttack));
    // The eyebot stays done in a resumed game.
    resumed
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert!(resumed.event_queued(TimedEventKind::RobotAttack));
    assert!(!waits_for(&mut resumed, "takes your picture"));
}

/// Pre-wave (`0.209.0`) worlds keep `PARROT` and `PHOTOGRAPH` silent.
#[test]
fn older_wave_keeps_robot_social_disabled() {
    let older = Wave::of_release("0.209.0").unwrap();
    let mut w = yard(&OPEN_ROWS, Point { x: 2, y: 1 }, older);
    w.spawn_monster(Point { x: 6, y: 1 }, "parrot_bot").unwrap();
    w.spawn_monster(Point { x: 5, y: 1 }, "eyebot").unwrap();
    for _ in 0..200 {
        w.apply(Action::Wait);
        assert_eq!(w.attack_notices().count(), 0);
    }
    assert!(!w.event_queued(TimedEventKind::RobotAttack));
}
