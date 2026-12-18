//! Render the normal controller state in a small arena. Fixed 5d1 attacks make HP predictable.

use std::sync::OnceLock;

use crt_core::overmap::Overmap;
use crt_core::{Catalog, MapSpec, World, ZombieStats};
use unicode_width::UnicodeWidthStr;

use super::*;
use crate::mission::Valley;

fn encounter(enemy_x: u16, door: bool) -> Session<'static> {
    arena(enemy_x, door, None)
}

fn arena(enemy_x: u16, door: bool, supplies: Option<Point>) -> Session<'static> {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    let data = DATA.get_or_init(|| {
        Catalog::from_json(
            r#"[
                {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
                {"type":"terrain","id":"closed","name":"door","symbol":"+","move_cost":0,"open":"open"},
                {"type":"terrain","id":"open","copy-from":"floor","symbol":"'","close":"closed"},
                {"type":"MAGAZINE","id":"medium_battery_cell","capacity":425},
                {"type":"COMESTIBLE","id":"bandages","charges":3,
                 "use_action":{"type":"heal","bandages_power":3,"move_cost":300}}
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
    let battery = Point { x: 6, y: 0 };
    world.place_item(battery, Item::Battery, 1).unwrap();
    if let Some(pos) = supplies {
        world.place_item(pos, Item::Bandage, 3).unwrap();
    }
    world
        .spawn_zombie(
            Point { x: enemy_x, y: 0 },
            ZombieStats {
                hp: 80,
                speed: 100,
                vision_night: 3,
                melee_dice: 5,
                melee_dice_sides: 1,
                attack_cost: 100,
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
        battery,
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

/// A closed door hides a pack until it opens. Route guidance must not cover visible supplies.
#[test]
fn supplies_appear_on_the_route_when_the_door_opens() {
    let mut session = arena(34, true, Some(Point { x: 2, y: 0 }));
    assert!(frame(&session, Language::Ko).contains("@+....*"));
    session.replay("dg").unwrap();
    assert!(frame(&session, Language::Ko).contains("@•!•••*"));
    session.replay("dd").unwrap();
    let picked = frame(&session, Language::Ko);
    assert!(picked.contains("붕대 획득") && picked.contains("붕대 × 3"));
    session.key('a').unwrap();
    assert!(frame(&session, Language::En).contains("@••••*"));
}

/// Show the catalog values and actual HP changes even if the survivor takes damage while healing.
#[test]
fn inventory_displays_supplies_and_healing_under_attack() {
    let mut session = arena(1, false, Some(Point { x: 0, y: 1 }));
    session.replay("si").unwrap();
    let ko = frame(&session, Language::Ko);
    let en = frame(&session, Language::En);
    assert!(ko.contains("소지품") && ko.contains("일시 정지") && ko.contains("붕대 × 3"));
    assert!(en.contains("INVENTORY") && en.contains("PAUSED") && en.contains("Bandages × 3"));
    assert!(en.contains("HP 95/100") && en.contains("Up to 15 HP") && en.contains("3.00 s"));
    assert!(en.contains("Apply a bandage   +5 HP"));
    assert!(en.contains("Medium battery × 0") && en.contains("Capacity 425"));
    session.key('f').unwrap();
    for lang in [Language::Ko, Language::En] {
        let treated = frame(&session, lang);
        assert!(treated.contains("HP 85/100") && treated.contains("× 2"));
        assert!(treated.contains("+5 HP") && treated.contains("-15 HP"));
    }
}

/// Invalid healing attempts explain why the action did not spend time or consume supplies.
#[test]
fn healing_failures_show_the_reason() {
    let mut session = arena(34, false, Some(Point { x: 1, y: 0 }));
    session.key('f').unwrap();
    assert!(frame(&session, Language::Ko).contains("붕대가 없습니다"));
    session.replay("dif").unwrap();
    let full = frame(&session, Language::En);
    assert!(full.contains("Already at full health.") && full.contains("Bandages × 3"));
    assert_eq!(session.mission.world.elapsed_moves(), 100);
}

/// The installed battery disappears from the inventory as soon as transmission succeeds.
#[test]
fn battery_progress_is_visible_in_the_inventory() {
    let mut session = encounter(34, false);
    session.replay("ddddddi").unwrap();
    let carried = frame(&session, Language::Ko);
    assert!(carried.contains("중형 배터리 × 1") && carried.contains("자동으로 사용"));
    session.replay("i ddddddddd i").unwrap();
    let complete = frame(&session, Language::En);
    assert!(complete.contains("Medium battery × 0") && complete.contains("Battery installed"));
}

/// A zombie takes visual precedence over loose items until it moves off the stack.
#[test]
fn visible_zombie_covers_supplies() {
    let mut session = arena(2, false, Some(Point { x: 2, y: 0 }));
    assert!(frame(&session, Language::En).contains("@.Z...*"));
    session.key('.').unwrap();
    assert!(frame(&session, Language::En).contains("@Z!...*"));
}

/// The terminal reports save results without replacing the active map, inventory or objective.
#[test]
fn save_status_is_visible_in_every_view() {
    let mut session = encounter(34, false);
    for keys in ["", "i", "im"] {
        session.replay(keys).unwrap();
        session.notice = Some(Notice::Saved);
        let saved = frame(&session, Language::Ko);
        assert!(saved.contains("저장했습니다.") && saved.contains("배터리를 찾아"));
        session.notice = Some(Notice::SaveFailed);
        let failed = frame(&session, Language::En);
        assert!(failed.contains("Save failed.") && failed.contains("Take the * battery"));
    }
}
