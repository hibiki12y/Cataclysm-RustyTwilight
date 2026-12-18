//! Fixed 5d1 attacks keep HP predictable. Gear bonuses differ from BN to catch hardcoded labels.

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
                {"type":"GENERIC","id":"bat","bashing":19},
                {"type":"ARMOR","id":"jacket_leather","material_thickness":2},
                {"type":"MONSTER","id":"mon_zombie_rot","hp":55,"speed":70,
                 "vision_night":3,"melee_dice":3,"melee_dice_sides":2},
                {"type":"MONSTER","id":"mon_zombie_tough","hp":100,"speed":85,
                 "vision_night":3,"melee_dice":4,"melee_dice_sides":3,"attack_cost":115},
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
            cache: None,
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

/// A closed door hides mixed supplies. The objective still has priority over any extra supplies.
/// Check the split pickup report and inventory at the minimum and normal terminal sizes.
#[test]
fn mixed_supplies_respect_sight_and_report_each_stack() {
    let supplies = Point { x: 2, y: 0 };
    let mut session = arena(34, true, Some(supplies));
    let game = &mut session.mission;
    game.world.place_item(supplies, Item::Bat, 1).unwrap();
    game.world.place_item(supplies, Item::Bat, 1).unwrap();
    game.world
        .place_item(game.battery, Item::Jacket, 1)
        .unwrap();
    assert!(frame(&session, Language::Ko).contains("@+....*"));
    session.replay("dg").unwrap();
    assert!(frame(&session, Language::En).contains("@•&•••*"));
    session.replay("dd").unwrap();
    for (language, items, message, key) in [
        (
            Language::Ko,
            "! 붕대 × 3  / 방망이 × 2",
            "보급품 획득",
            "I 소지품",
        ),
        (
            Language::En,
            "! Bandages × 3  / Bat × 2",
            "Supplies collected.",
            "I bag",
        ),
    ] {
        let view = View {
            language,
            color: false,
        };
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let picked = view.frame(&session, cols, rows);
            assert!(
                picked.contains(items) && picked.contains(message) && picked.contains(key),
                "{picked}"
            );
            assert!(picked.lines().all(|line| line.width() <= usize::from(cols)));
            assert!(picked.lines().count() <= usize::from(rows));
        }
    }
    session.replay("ei").unwrap();
    for (language, equipped) in [(Language::Ko, "1개 장착 중"), (Language::En, "1 equipped")] {
        let bag = frame(&session, language);
        assert!(bag.contains(equipped) && bag.contains("× 2"));
    }
    session.replay("idddd").unwrap();
    assert_eq!(session.mission.phase, Phase::ReachRelay);
    let frame = frame(&session, Language::En);
    assert!(frame.contains("* Battery × 1  [ Jacket × 1") && frame.contains("Battery secured."));
}

/// Even maximum counts on all four stacks must leave room for damage and the key hints.
#[test]
fn compact_mixed_pickup_preserves_the_combat_log() {
    let mut session = encounter(1, false);
    for item in Item::ALL {
        let count = u16::MAX - u16::from(item == Item::Battery);
        session
            .mission
            .world
            .place_item(Point { x: 0, y: 1 }, item, count)
            .unwrap();
    }
    session.key('s').unwrap();
    for language in [Language::Ko, Language::En] {
        let screen = frame(&session, language);
        assert!(screen.contains("*×65534  !×65535  /×65535  [×65535"));
        assert!(screen.contains("-5 HP") && screen.contains("1.00 s"));
        assert!(screen.contains(language.text("Q 종료", "Q quit")));
    }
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

/// Open a door and follow the route to ensure gear respects sight and stays visible over guidance.
#[test]
fn equipment_pickups_and_toggles_update_both_views() {
    let mut session = encounter(34, true);
    for (x, item) in [(2, Item::Bat), (3, Item::Jacket)] {
        session
            .mission
            .world
            .place_item(Point { x, y: 0 }, item, 1)
            .unwrap();
    }
    let start = frame(&session, Language::Ko);
    assert!(start.contains("@+....*") && start.contains("/ 방망이  [ 재킷"));
    assert!(frame(&session, Language::En).contains("/ Bat  [ Jacket"));
    session.replay("dg").unwrap();
    assert!(frame(&session, Language::Ko).contains("@•/[••*"));
    session.replay("dd").unwrap();
    assert!(frame(&session, Language::Ko).contains("야구 방망이 획득"));
    session.key('d').unwrap();
    assert!(frame(&session, Language::En).contains("Picked up a jacket."));

    session.key('i').unwrap();
    let bag = frame(&session, Language::En);
    assert!(bag.contains("/  Baseball bat × 1") && bag.contains("ATK +19"));
    assert!(bag.contains("[  Leather jacket × 1") && bag.contains("Armor +2"));
    assert!(bag.contains("E  Wield  /  1.00 s") && bag.contains("V  Wear  /  1.00 s"));
    assert_eq!(bag.matches("In bag").count(), 2);
    session.key('e').unwrap();
    let armed = frame(&session, Language::En);
    assert!(armed.contains("Wielding the bat.") && armed.contains("ATK 59  Armor 0"));
    session.replay("iv").unwrap();
    let armored = frame(&session, Language::Ko);
    assert!(armored.contains("재킷을 입었습니다.") && armored.contains("공격 59  방어 2"));
    session.key('i').unwrap();
    let equipped = frame(&session, Language::Ko);
    assert!(equipped.contains("야구 방망이 × 1") && equipped.contains("가죽 재킷 × 1"));
    assert!(equipped.contains("E  넣기") && equipped.contains("V  벗기"));
    assert_eq!(equipped.matches("장착 중").count(), 2);
    session.replay("ev").unwrap();
    let unarmed = frame(&session, Language::En);
    assert!(unarmed.contains("Took off the jacket.") && unarmed.contains("ATK 40  Armor 0"));
}

/// Empty slots explain why toggling gear from the map or inventory spends no time.
#[test]
fn missing_equipment_is_visible_and_costs_nothing() {
    let mut session = encounter(1, false);
    session.key('e').unwrap();
    assert!(frame(&session, Language::Ko).contains("방망이가 없습니다."));
    session.key('i').unwrap();
    assert_eq!(
        frame(&session, Language::En).matches("Not carried").count(),
        2
    );
    session.key('v').unwrap();
    let map = frame(&session, Language::En);
    assert!(map.contains("No jacket in inventory.") && map.contains("0.00 s"));
    assert_eq!(session.mission.world.elapsed_moves(), 0);
}

/// Heal through three fixed attacks to separate the jacket's total absorption from actual HP loss.
#[test]
fn a_worn_jacket_reports_damage_prevented_during_treatment() {
    let mut session = arena(1, false, Some(Point { x: 1, y: 1 }));
    session
        .mission
        .world
        .place_item(Point { x: 0, y: 1 }, Item::Jacket, 1)
        .unwrap();
    session.replay("svdif").unwrap();
    let ko = frame(&session, Language::Ko);
    assert!(ko.contains("+11 HP") && ko.contains("피격 -9 HP") && ko.contains("막음 6"));
    let en = frame(&session, Language::En);
    assert!(en.contains("HP 91/100") && en.contains("You -9 HP") && en.contains("Block 6"));
    session.key('w').unwrap();
    let hit = frame(&session, Language::En);
    assert!(hit.contains("Z -40 HP") && hit.contains("You -3 HP") && hit.contains("Block 2"));
}

/// Strike each variant until it dies. Its last hit must retain the same symbol as the map and HP panel.
#[test]
fn enemy_kinds_agree_across_the_map_panel_and_killing_blow() {
    for (kind, symbol, ko, en, hp, keys, last_hit) in [
        (
            ZombieKind::Decayed,
            'z',
            "부패한 좀비",
            "Decayed zombie",
            55,
            "dd",
            15,
        ),
        (
            ZombieKind::Tough,
            'B',
            "강인한 좀비",
            "Tough zombie",
            100,
            "ddd",
            20,
        ),
    ] {
        let mut session = encounter(34, false);
        session
            .mission
            .world
            .spawn_enemy(Point { x: 1, y: 0 }, kind)
            .unwrap();
        let panel = frame(&session, Language::Ko);
        assert!(panel.contains(&format!("@{symbol}....*")) && panel.contains(ko));
        assert!(panel.contains(&format!("{symbol}  동 1  HP {hp}")));
        assert!(frame(&session, Language::En).contains(en));
        session.replay(keys).unwrap();
        let kill = frame(&session, Language::En);
        assert!(kill.contains(&format!("Zombie killed!  {symbol} -{last_hit} HP")));
        assert!(kill.contains("No zombies in view"));
    }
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
