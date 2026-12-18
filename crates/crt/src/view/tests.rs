//! Render the normal controller state in a small arena. Fixed 5d1 attacks make HP predictable.

use std::sync::OnceLock;

use crt_core::overmap::Overmap;
use crt_core::{Catalog, MapSpec, World, ZombieStats};
use unicode_width::UnicodeWidthStr;

use super::*;
use crate::mission::Valley;

fn encounter(enemy_x: u16, door: bool) -> Session<'static> {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    let data = DATA.get_or_init(|| {
        Catalog::from_json(
            r#"[
                {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
                {"type":"terrain","id":"closed","name":"door","symbol":"+","move_cost":0,"open":"open"},
                {"type":"terrain","id":"open","copy-from":"floor","symbol":"'","close":"closed"}
            ]"#,
        )
        .unwrap()
    });
    let mut rows = vec![".".repeat(40); 14];
    if door {
        rows[0].replace_range(1..2, "+");
    }
    let spec: MapSpec = serde_json::from_value(serde_json::json!({
        "rows": rows, "fill_ter":"floor", "terrain":{"+":"closed"}
    }))
    .unwrap();
    let mut world = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    world
        .spawn_zombie(
            Point { x: enemy_x, y: 0 },
            ZombieStats {
                hp: 80,
                speed: 100,
                vision_night: 3,
                melee_dice: 5,
                melee_dice_sides: 1,
            },
        )
        .unwrap();
    Session::new(Mission {
        world,
        valley: Some(Valley {
            region: Overmap::new(u64::MAX),
            solution: vec![],
        }),
        survival: true,
        battery: Point { x: 6, y: 0 },
        relay: Point { x: 15, y: 0 },
        limit: 10_000,
        phase: Phase::FindBattery,
        last: None,
    })
}

fn frame(session: &Session, language: Language) -> String {
    let view = View {
        language,
        color: false,
    };
    let result = view.frame(session, MIN_COLS, MIN_ROWS);
    assert!(result.lines().count() <= MIN_ROWS.into());
    assert!(!result.contains('\x1b'));
    for line in result.lines() {
        assert!(line.width() <= MIN_COLS.into(), "{line:?}");
    }
    result
}

/// An enemy on a known objective replaces its marker only after the door opens.
#[test]
fn sight_controls_both_map_and_enemy_status() {
    let mut session = encounter(6, true);
    let hidden = frame(&session, Language::Ko);
    assert!(hidden.contains("@+....*") && hidden.contains("보이는 좀비 없음"));
    assert!(hidden.contains("피해 40") && hidden.contains("1초"));
    session.key('d').unwrap();
    let visible = frame(&session, Language::Ko);
    assert!(visible.contains("@'....Z") && visible.contains("Z  동 6  HP 80"));

    let offscreen = encounter(34, false);
    assert!(frame(&offscreen, Language::En).contains("No zombies in view"));
    let wide = View {
        language: Language::En,
        color: true,
    };
    let revealed = wide.frame(&offscreen, 108, 24);
    assert!(revealed.contains(&wide.paint(DANGER, 'Z')) && revealed.contains("Z  E 34  HP 80"));
}

/// A real enemy stands on the route. Walking guidance must still extend to the battery.
#[test]
fn guidance_and_overmap_do_not_simulate_combat() {
    let mut session = encounter(1, false);
    let before = session.mission.world.zombies().to_vec();
    session.key('g').unwrap();
    let guided = frame(&session, Language::En);
    assert!(guided.contains("@Z••••*") && guided.contains("Walk  6.00 s"));
    session.key('m').unwrap();
    let overview = frame(&session, Language::Ko);
    assert!(overview.contains("HP 100/100") && overview.contains("처치 0"));
    assert!(!overview.contains("HP 80"));
    assert_eq!(session.mission.world.zombies(), before);
    assert_eq!(session.mission.world.elapsed_moves(), 0);
}

/// The last strike and incoming attack are separate, and a kill removes the map marker.
#[test]
fn combat_reports_both_sides_and_a_kill() {
    let mut session = encounter(1, false);
    session.key('d').unwrap();
    for language in [Language::Ko, Language::En] {
        let first = frame(&session, language);
        assert!(first.contains("HP 95/100") && first.contains("HP 40"));
        assert!(first.contains("Z -40 HP") && first.contains("-5 HP"));
    }
    session.key('d').unwrap();
    let ko = frame(&session, Language::Ko);
    let en = frame(&session, Language::En);
    assert!(ko.contains("좀비 처치!") && ko.contains("처치 1"));
    assert!(en.contains("Zombie killed!") && en.contains("Kills 1"));
    assert!(en.contains("@.....*") && en.contains("No zombies in view"));
}

/// Waiting in reach causes a reproducible defeat. Restart restores the original frame.
#[test]
fn defeat_and_restart_are_visible_in_both_languages() {
    let mut session = encounter(1, false);
    let initial = frame(&session, Language::Ko);
    session.replay(&".".repeat(20)).unwrap();
    let ko = frame(&session, Language::Ko);
    let en = frame(&session, Language::En);
    assert!(ko.contains("사망") && ko.contains("HP 0/100") && ko.contains("피격 -5 HP"));
    assert!(en.contains("You died") && en.contains("20.00 s") && en.contains("R  Try again"));
    session.key('r').unwrap();
    assert_eq!(frame(&session, Language::Ko), initial);
}
