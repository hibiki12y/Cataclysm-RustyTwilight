//! BN monster movement on the screen: fences, flight, burrows and footsteps.

use super::*;
use crt_core::{Calendar, Wave};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let monster = |id: &str, speed: u32, flags: &str| {
            format!(
                r#"{{"type":"MONSTER","id":"{id}","hp":100,"speed":{speed},"aggression":100,
                "morale":100,"vision_day":20,"vision_night":20,"melee_dice":1,
                "melee_dice_sides":1,"flags":["SEES","HEARS",{flags}]}}"#
            )
        };
        let rows = [
            r#"{"type":"terrain","id":"t_dirt","name":"dirt","symbol":".","move_cost":2,
                "flags":["TRANSPARENT"],"digging_results":{"result_ter":"t_pit"}}"#
                .to_owned(),
            r#"{"type":"terrain","id":"t_fence","name":"fence","symbol":"F","move_cost":0,
                "flags":["TRANSPARENT","CLIMBABLE"]}"#
                .to_owned(),
            r#"{"type":"terrain","id":"t_screen","name":"screen","symbol":"|","move_cost":2}"#
                .to_owned(),
            monster("climber", 150, r#""CLIMBS""#),
            monster("mole", 100, r#""CAN_DIG","NO_BREATHE""#),
            monster("biter", 100, r#""HIT_AND_RUN""#),
            monster("loud", 100, r#""LOUDMOVES""#),
        ];
        Catalog::from_json(&format!("[{}]", rows.join(","))).unwrap()
    })
}

/// One row with the survivor at the west end and one monster.
fn yard(row: &str, at: u16, id: &str) -> Session<'static> {
    let spec: MapSpec = serde_json::from_value(serde_json::json!({
        "rows":[row],"fill_ter":"t_dirt","terrain":{"F":"t_fence","|":"t_screen"}
    }))
    .unwrap();
    let mut world = World::new(spec.build(data()).unwrap(), Point { x: 0, y: 0 }).unwrap();
    world.set_survivor(Survivor::new(data())).unwrap();
    world.enable_injuries().unwrap();
    world.seed_combat(7);
    world.enable_combat().unwrap();
    world.enable_monster_tactics().unwrap();
    world.enable_lifecycle(3).unwrap();
    world.enable_senses(Calendar::default()).unwrap();
    world.enable_advanced_tactics().unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world.spawn_monster(Point { x: at, y: 0 }, id).unwrap();
    let mut mission = encounter(30, false).mission;
    mission.world = world;
    mission.valley = None;
    Session::new(mission)
}

fn details(session: &mut Session, ko: &str, en: &str) {
    session.mode = Mode::Tactics;
    for (language, label) in [(Language::Ko, ko), (Language::En, en)] {
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let screen = sized_frame(session, language, cols, rows);
            assert!(screen.contains(label), "{label}\n{screen}");
        }
    }
}

/// The threat page tells what a visible monster does: climbing, falling back
/// after its blow, or digging. Each game makes one second of BN moves first.
#[test]
fn the_threat_page_names_the_movement_of_a_monster() {
    let mut climbing = yard(".....F...", 6, "climber");
    climbing.mission.world.advance_time(100).unwrap();
    details(&mut climbing, "울타리 넘는 중", "Climbing over");

    let mut retreat = yard(".....", 1, "biter");
    retreat.mission.world.advance_time(100).unwrap();
    details(&mut retreat, "물러남 5.00s", "Falling back 5.00s");

    let mut burrowed = yard(".......", 6, "mole");
    burrowed.mission.world.advance_time(100).unwrap();
    details(&mut burrowed, "땅속", "Burrowed");
}

/// A step behind a screen marks a square with `?`. The unseen walker itself
/// is not among the marks, and a walker in plain sight leaves none.
#[test]
fn an_unseen_step_is_marked_on_the_map() {
    for (row, heard) in [("...|....", true), ("........", false)] {
        let mut session = yard(row, 6, "loud");
        session
            .mission
            .world
            .emit_sound(Point { x: 0, y: 0 }, 200)
            .unwrap();
        session.mission.world.advance_time(100).unwrap();
        let world = &session.mission.world;
        let marks: Vec<_> = world.footfalls().collect();
        assert_eq!(!marks.is_empty(), heard, "{row}");
        let drawn = crate::view::sight::Seen::new(&session).marks();
        assert_eq!(drawn.iter().any(|m| m.glyph == Some('?')), heard);
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            sized_frame(&session, Language::Ko, cols, rows);
            sized_frame(&session, Language::En, cols, rows);
        }
    }
}
