//! Fixed 5d1 attacks keep HP predictable. Gear bonuses differ from BN to catch hardcoded labels.

mod campaign;
mod collapse;
mod combat;
mod harvest;
mod monster_gait;
mod ranged;
mod scene;
mod screen;
mod sector;
mod timed_events;
mod translation;
mod underground_hordes;
mod wounds;

use std::sync::OnceLock;

use crt_core::overmap::Overmap;
use crt_core::{Catalog, MapSpec, Survivor, World, ZombieKind, ZombieStats};
use unicode_width::UnicodeWidthStr;

use super::*;
use crate::mission::Valley;

/// Pull the pin or light the fuse of a carried bomb in the use menu. As in BN
/// a throw alone arms nothing.
fn arm(game: &mut Session, id: &str) {
    let world = &game.mission.world;
    let armed =
        |it: &&crt_core::ItemUse| world.item_id(it.kind) == id && world.use_arms(it.item, it.slot);
    let uses = world.item_uses();
    let it = uses.iter().find(armed).unwrap();
    let row = crate::controls::uses::row(it).unwrap();
    // The answer to the question for a timer: "9" in hexadecimal.
    let deed = if world.use_asks_timer(it.item, it.slot) {
        "timer=39"
    } else {
        "."
    };
    game.replay(&format!("{{use-item:{row}:{deed}}}")).unwrap();
}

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
                {"type":"GENERIC","id":"cudgel","bashing":11,"weight":"600 g","volume":"500 ml"},
                {"type":"GENERIC","id":"2h_flail_wood","bashing":29,"flags":["REACH_ATTACK"]},
                {"type":"ARMOR","id":"jacket_leather","material_thickness":2,"encumbrance":7},
                {"type":"ARMOR","id":"kevlar","material_thickness":4},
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
    arena_with_data(data, enemy_x, door, supplies)
}

fn arena_with_data(
    data: &Catalog,
    enemy_x: u16,
    door: bool,
    supplies: Option<Point>,
) -> Session<'_> {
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
        compatibility: None,
        campaign: None,
        injury_start: None,
        sector: None,
        sector_battery: None,
        world,
        encounter: None,
        valley: Some(Valley {
            region: Overmap::new(u64::MAX),
            solution: vec![],
            avoid_pickup: None,
            cache: None,
            shelter_item: None,
            kit: crate::mission::ShelterKit::Standard,
        }),
        survival: true,
        battery,
        relay: Point { x: 15, y: 0 },
        limit: 10_000,
        phase: Phase::FindBattery,
        last: None,
        diary: Default::default(),
    })
}

fn frame(session: &Session, language: Language) -> String {
    sized_frame(session, language, MIN_COLS, MIN_ROWS)
}

fn sized_frame(session: &Session, language: Language, cols: u16, rows: u16) -> String {
    let view = View {
        language,
        color: false,
    };
    let result = view.frame(session, cols, rows);
    assert!(result.lines().count() <= rows.into(), "{result}");
    assert!(!result.contains('\x1b'));
    for line in result.lines() {
        assert!(line.width() <= cols.into(), "{line:?}");
    }
    // The data of the same screen must not lose a letter or a colour.
    screen::check(session, language, (cols, rows));
    result
}

fn runner(stamina: u32) -> Session<'static> {
    let mut game = encounter(34, false).mission;
    game.world
        .set_survivor(Survivor {
            strength: 8,
            dexterity: 8,
            melee: 0,
            stamina,
        })
        .unwrap();
    Session::new(game)
}

/// Only the movement screen accepts the toggle. Paused screens and prompts must
/// still show the selected pace without hiding shortcuts or the objective.
#[test]
fn pace_is_visible_across_views_and_changes_without_spending_time() {
    let mut session = runner(10_000);
    for (keys, ko, en) in [
        ("", "걷기  [!] 달리기", "Walking  [!] Run"),
        ("!", "달리기  [!] 걷기", "Running  [!] Walk"),
        ("i", "달리기", "Running"),
        ("im", "달리기", "Running"),
        ("mo", "달리기", "Running"),
        ("g!", "걷기  [!] 달리기", "Walking  [!] Run"),
    ] {
        for key in keys.chars() {
            session.key(key).unwrap();
        }
        for (language, pace) in [(Language::Ko, ko), (Language::En, en)] {
            for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
                let screen = sized_frame(&session, language, cols, rows);
                let objective = screen.lines().nth(1).unwrap();
                assert!(objective.contains(language.text("배터리를 찾아", "Take the * battery")));
                assert!(objective.ends_with(pace), "{screen}");
                assert_eq!(screen.contains("[!]"), session.mode == Mode::Move);
                assert!(screen.contains(language.text("Q 종료", "Q quit")));
            }
        }
    }
    assert_eq!(session.mission.world.elapsed_moves(), 0);
    assert!(frame(&session, Language::En).contains("Switched to walking.  0.00 s"));
}

/// A forced stop and both kinds of pickup must remain visible in the same frame.
/// The next toggle explains the strict threshold and points to the wait action.
#[test]
fn forced_stop_preserves_supplies_and_recovery_hint() {
    for mixed in [false, true] {
        let mut session = runner(1001);
        let pos = Point { x: 1, y: 0 };
        let world = &mut session.mission.world;
        world.place_item(pos, Item::Bandage, 3).unwrap();
        if mixed {
            world.place_item(pos, Item::Bat, 1).unwrap();
        }
        session.replay("!d").unwrap();
        for language in [Language::Ko, Language::En] {
            for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
                let screen = sized_frame(&session, language, cols, rows);
                for label in [
                    language.text("걷기  [!] 달리기", "Walking  [!] Run"),
                    language.text("지구력 부족으로 걷기로 전환", "Low stamina. Now walking."),
                    language.text("! 붕대 × 3", "! Bandages × 3"),
                    language.text("I 소지품", "I bag"),
                    "0.50 s",
                ] {
                    assert!(screen.contains(label), "{label}\n{screen}");
                }
                assert_eq!(
                    screen.contains(language.text("/ 방망이 × 1", "/ Bat × 1")),
                    mixed
                );
            }
        }
        session.key('!').unwrap();
        for language in [Language::Ko, Language::En] {
            let rejected = frame(&session, language);
            assert!(rejected.contains("10%") && rejected.contains("0.00 s"));
            assert!(rejected.contains(language.text(". 대기", ". wait")));
        }
        session.replay("555!").unwrap();
        assert!(frame(&session, Language::En).contains("Started running.  0.00 s"));
    }
}

/// The guide should use the same detour as the demo until the player deliberately
/// collects the heavy batteries. The tile remains ordinary floor throughout.
#[test]
fn guide_avoids_lethal_automatic_pickup_until_the_pile_is_gone() {
    let data = crate::tests::catalog();
    let game = Mission::valley(
        data,
        54,
        Some(Survivor::new(data)),
        Some("large_storage_battery"),
        Default::default(),
    )
    .unwrap();
    let mut run = Session::new(game);
    let north = run
        .mission
        .world
        .player()
        .neighbor(Direction::North)
        .unwrap();
    assert_eq!(
        run.mission.valley.as_ref().unwrap().avoid_pickup,
        Some(north)
    );
    assert!(!Guide::plan(&run.mission).unwrap().path.contains(&north));
    run.replay("ws").unwrap();
    assert!(run.mission.world.items_at(north).is_empty());
    assert!(Guide::plan(&run.mission).unwrap().path.contains(&north));
}

/// The second running step drops below 10% before recovery. Include the remaining
/// four walking steps, even when recalculating the estimate from half a turn in.
#[test]
fn guide_prices_a_partial_run_without_changing_the_live_survivor() {
    let mut session = runner(1115);
    session.replay("!g").unwrap();
    let before = crate::report(&session.mission);
    for language in [Language::Ko, Language::En] {
        let screen = frame(&session, language);
        assert!(screen.contains(language.text("달리기→걷기  5.00 s", "Run→Walk  5.00 s")));
    }
    assert_eq!(before, crate::report(&session.mission));
    session.key('d').unwrap();
    assert!(frame(&session, Language::En).contains("Run→Walk  4.50 s"));
    session.key('d').unwrap();
    assert!(frame(&session, Language::En).contains("Walk  4.00 s"));
    session.replay("dddd").unwrap();
    assert_eq!(session.mission.world.elapsed_moves(), 500);
    assert_eq!(session.mission.phase, Phase::ReachRelay);
    for language in [Language::Ko, Language::En] {
        let screen = frame(&session, language);
        assert!(screen.contains(language.text("배터리를 챙겼습니다", "Battery secured.")));
        assert!(screen.contains(language.text("걷기  [!] 달리기", "Walking  [!] Run")));
    }
}

/// Stopping as the battery is picked up changes the next leg. Every step of
/// this leg still used the running cost, so its estimate must say just Run.
#[test]
fn stopping_on_arrival_does_not_add_a_walking_segment() {
    let mut session = runner(1284);
    session.key('g').unwrap();
    assert!(frame(&session, Language::En).contains("Walk  6.00 s"));
    session.key('!').unwrap();
    for language in [Language::Ko, Language::En] {
        let screen = frame(&session, language);
        assert!(screen.contains(language.text("달리기  3.00 s", "Run  3.00 s")));
    }
    session.replay("dddddd").unwrap();
    assert_eq!(session.mission.world.elapsed_moves(), 300);
    let next = frame(&session, Language::En);
    assert!(next.contains("Low stamina. Now walking.") && next.contains("Walk  9.00 s"));
    assert!(next.contains("* Battery × 1"));
}

/// A punch crosses the quarter-stamina threshold before a full second elapses.
/// All three views must show the same warning and waiting must clear it again.
#[test]
fn stamina_warning_follows_the_current_survivor_in_every_view() {
    let mut session = encounter(1, false);
    session
        .mission
        .world
        .set_survivor(Survivor {
            strength: 8,
            dexterity: 8,
            melee: 0,
            stamina: 2500,
        })
        .unwrap();
    for language in [Language::Ko, Language::En] {
        let start = frame(&session, language);
        assert!(start.contains(language.text("지구력 2500/10000", "Stamina 2500/10000")));
        assert!(!start.contains(language.text("부족", "LOW")));
        assert!(start.contains(language.text("피해 40  /  0.56초", "40 damage  /  0.56 s")));
        assert!(start.contains(language.text("공격당 -50", "Per hit -50")));
    }
    session.key('d').unwrap();
    for keys in ["", "i", "im"] {
        session.replay(keys).unwrap();
        for language in [Language::Ko, Language::En] {
            for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
                let screen = sized_frame(&session, language, cols, rows);
                assert!(
                    screen.contains(
                        language.text("지구력 2450/10000 부족", "Stamina 2450/10000 LOW")
                    ),
                    "{screen}"
                );
                assert!(screen.contains(language.text("Q 종료", "Q quit")));
            }
        }
    }
    session.replay("m...").unwrap();
    let recovered = frame(&session, Language::En);
    assert!(recovered.contains("Stamina 2510/10000") && !recovered.contains("LOW"));
}

/// The jacket adds seven encumbrance on the torso and each arm. Compare the
/// cudgel preview before and after wearing it, then switch weapons from the bag.
#[test]
fn inventory_uses_actual_skills_and_armor_for_each_weapon() {
    let mut session = encounter(2, false);
    let world = &mut session.mission.world;
    world
        .set_survivor(Survivor {
            strength: 8,
            dexterity: 10,
            melee: 3,
            stamina: 10_000,
        })
        .unwrap();
    for item in [Item::Flail, Item::Cudgel, Item::Jacket] {
        world.place_item(Point { x: 1, y: 0 }, item, 1).unwrap();
    }
    session.replay("dzi").unwrap();
    assert!(frame(&session, Language::En).contains("ATK 51 / 0.63 s  STA -78"));
    session.key('v').unwrap();
    for language in [Language::Ko, Language::En] {
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let map = sized_frame(&session, language, cols, rows);
            for label in [
                language.text("공격당 -70 / 사거리 2", "Per hit -70 / Reach 2"),
                language.text("공격 69/0.87s  방어 2", "ATK 69/0.87s  Armor 2"),
                language.text("막음 2", "Block 2"),
                language.text("& 묶음", "& Pile"),
                language.text("Z  동 1  HP 80", "Z  E 1  HP 80"),
                language.text("I 소지품", "I bag"),
            ] {
                assert!(map.contains(label), "{label}\n{map}");
            }
        }
    }
    session.key('i').unwrap();
    session.notice = Some(Notice::Saved);
    for language in [Language::Ko, Language::En] {
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let bag = sized_frame(&session, language, cols, rows);
            for label in [
                language.text("힘 8  민첩 10  근접 3", "STR 8  DEX 10  Melee 3"),
                language.text("공격 51 / 0.70 s  지구력 -103", "ATK 51 / 0.70 s  STA -103"),
                language.text("공격 69 / 0.87 s  지구력 -70", "ATK 69 / 0.87 s  STA -70"),
                language.text("부담 7", "Enc 7"),
                language.text("저장했습니다.", "Game saved."),
                language.text("I / Esc 닫기", "I / Esc back"),
            ] {
                assert!(bag.contains(label), "{label}\n{bag}");
            }
        }
    }
    session.key('t').unwrap();
    let map = frame(&session, Language::En);
    assert!(map.contains("ATK 51/0.70s") && map.contains("Per hit -103"));
}

/// Maximal custom gear and ten-digit stamina must retain every digit at 56 columns.
#[test]
fn compact_stamina_and_encumbrance_fit_extreme_custom_data() {
    let data = Catalog::from_json(r#"[
        {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
        {"type":"terrain","id":"closed","copy-from":"floor"},
        {"type":"EXTERNAL_OPTION","name":"PLAYER_MAX_STAMINA","stype":"int","value":4294967295},
        {"type":"GENERIC","id":"2h_flail_wood","bashing":65535,"weight":"3928200 g","volume":"1 ml","flags":["REACH_ATTACK"]},
        {"type":"ARMOR","id":"kevlar","material_thickness":65535,"encumbrance":65535,
         "covers":["torso","head","eyes","arms","leg_r"],"coverage":100}
    ]"#).unwrap();
    let mut session = arena_with_data(&data, 34, false, None);
    let world = &mut session.mission.world;
    world.set_survivor(Survivor::new(&data)).unwrap();
    for item in [Item::Flail, Item::Kevlar] {
        world
            .place_item(Point { x: 1, y: 0 }, item, u16::MAX)
            .unwrap();
    }
    session.replay("dzx").unwrap();
    for keys in ["", "i", "im"] {
        session.replay(keys).unwrap();
        for language in [Language::Ko, Language::En] {
            let screen = frame(&session, language);
            assert!(screen.contains("4294967295/4294967295"), "{screen}");
            if session.mode != Mode::Overmap {
                assert!(
                    screen.contains("5242.44s") && screen.contains("-507702"),
                    "{screen}"
                );
                assert!(screen.contains(language.text("사거리 2", "Reach 2")));
            }
            if session.mode == Mode::Inventory {
                assert!(
                    screen.contains(language.text("부담65535", "Enc65535")),
                    "{screen}"
                );
                assert!(screen.contains(language.text("1개 장착 중", "1 equipped")));
            }
        }
    }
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

/// The message line ends with the key of the menu when there is room. A
/// report of a fight is painted in several colours, and their codes must not
/// count as letters, or the hint is missing exactly when the player is hurt.
#[test]
fn a_painted_report_leaves_room_for_the_menu_hint() {
    let mut session = encounter(1, false);
    session.key('d').unwrap();
    for (language, hint) in [(Language::Ko, "F1 행동"), (Language::En, "F1 Menu")] {
        let lines = [false, true].map(|color| {
            let screen = View { language, color }.screen(&session, MIN_COLS, MIN_ROWS);
            let text = screen.render(false);
            let report = text.lines().find(|line| line.contains("-5 HP"));
            report.unwrap().trim_end().to_owned()
        });
        assert!(lines[0].ends_with(hint), "{lines:?}");
        assert_eq!(lines[0], lines[1]);
    }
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
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let picked = sized_frame(&session, language, cols, rows);
            assert!(
                picked.contains(items) && picked.contains(message) && picked.contains(key),
                "{picked}"
            );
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

/// Even maximum counts on all seven stacks must leave room for damage and the key hints.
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
        assert!(screen.contains("*×65534 !×65535 /×65535 )×65535 }×65535 [×65535 ]×65535"));
        assert!(screen.contains("-5 HP") && screen.contains("1.00 s"));
        assert!(screen.contains(language.text("Q 종료", "Q quit")));
    }
    session.key('i').unwrap();
    for language in [Language::Ko, Language::En] {
        let bag = frame(&session, language);
        assert_eq!(bag.matches("× 65535").count(), 6);
        assert!(bag.contains("× 65534") && bag.contains(language.text("Q 종료", "Q quit")));
        assert!(bag.contains(language.text("; 개별 잔량", "; View levels")));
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
    for (x, item) in [
        (2, Item::Bat),
        (3, Item::Jacket),
        (4, Item::Cudgel),
        (5, Item::Kevlar),
    ] {
        session
            .mission
            .world
            .place_item(Point { x, y: 0 }, item, 1)
            .unwrap();
    }
    let start = frame(&session, Language::Ko);
    assert!(
        start.contains("@+....*") && start.contains("E / 방망이") && start.contains("V [ 재킷")
    );
    let hints = frame(&session, Language::En);
    assert!(hints.contains("T ) Cudgel") && hints.contains("X ] Kevlar"));
    session.replay("dg").unwrap();
    assert!(frame(&session, Language::Ko).contains("@•/[)]*"));
    session.replay("dd").unwrap();
    assert!(frame(&session, Language::Ko).contains("야구 방망이 획득"));
    session.key('d').unwrap();
    assert!(frame(&session, Language::En).contains("Picked up a jacket."));

    session.key('i').unwrap();
    let bag = frame(&session, Language::En);
    assert!(bag.contains("/  Baseball bat × 1") && bag.contains("ATK 59 / 1.00 s"));
    assert!(bag.contains("[  Leather jacket × 1") && bag.contains("Armor 2"));
    assert!(bag.contains("E  Wield  /  1.00 s") && bag.contains("V  Wear  /  1.00 s"));
    assert_eq!(bag.matches("In bag").count(), 2);
    session.key('e').unwrap();
    let armed = frame(&session, Language::En);
    assert!(armed.contains("Wielding the bat.") && armed.contains("ATK 59/1.00s  Armor 0"));
    session.replay("iv").unwrap();
    let armored = frame(&session, Language::Ko);
    assert!(armored.contains("재킷을 입었습니다.") && armored.contains("공격 59/1.00s  방어 2"));
    session.key('i').unwrap();
    let equipped = frame(&session, Language::Ko);
    assert!(equipped.contains("야구 방망이 × 1") && equipped.contains("가죽 재킷 × 1"));
    assert!(equipped.contains("E  넣기") && equipped.contains("V  벗기"));
    assert_eq!(equipped.matches("장착 중").count(), 2);
    session.replay("ev").unwrap();
    let unarmed = frame(&session, Language::En);
    assert!(unarmed.contains("Took off the jacket.") && unarmed.contains("ATK 40/1.00s  Armor 0"));
    session.key('d').unwrap();
    assert!(frame(&session, Language::Ko).contains("곤봉 획득"));
    session.key('d').unwrap();
    assert!(frame(&session, Language::En).contains("Picked up a Kevlar vest."));
}

/// Switching both slots in the bag must update the map's markers and use the new strike time.
#[test]
fn swapping_gear_updates_the_keys_and_attack_cost() {
    let mut session = encounter(2, false);
    for item in Item::WEAPONS.into_iter().chain(Item::ARMORS) {
        session
            .mission
            .world
            .place_item(Point { x: 1, y: 0 }, item, 1)
            .unwrap();
    }
    session.replay("devi").unwrap();
    for language in [Language::Ko, Language::En] {
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let bag = sized_frame(&session, language, cols, rows);
            for label in [
                language.text(")  곤봉 × 1", ")  Cudgel × 1"),
                language.text("공격 51 / 0.83 s", "ATK 51 / 0.83 s"),
                language.text("]  케블라 조끼 × 1", "]  Kevlar vest × 1"),
                language.text("방어 4", "Armor 4"),
                language.text("T  교체  /  1.00 s", "T  Swap  /  1.00 s"),
                language.text("X  교체  /  1.00 s", "X  Swap  /  1.00 s"),
                language.text("I / Esc 닫기", "I / Esc back"),
            ] {
                assert!(bag.contains(label), "{label}\n{bag}");
            }
        }
    }
    session.key('T').unwrap();
    let armed = frame(&session, Language::En);
    assert!(armed.contains("Wielding the cudgel.") && armed.contains("ATK 51/0.83s  Armor 2"));
    session.replay("iX").unwrap();
    for language in [Language::Ko, Language::En] {
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let map = sized_frame(&session, language, cols, rows);
            assert!(map.contains(language.text("공격 51/0.83s  방어 4", "ATK 51/0.83s  Armor 4")));
            assert!(map.contains("✓T )") && map.contains("✓X ]") && map.matches('✓').count() == 2);
            assert!(map.contains(language.text("조끼를 입었습니다.", "Put on the Kevlar vest.")));
            assert!(map.contains(language.text("막음 4", "Block 4")) && map.contains("1.00 s"));
        }
    }
    session.key('d').unwrap();
    assert!(frame(&session, Language::En).contains("Hit zombie  Z -51 HP  0.83 s"));
    session.key('i').unwrap();
    let bag = frame(&session, Language::En);
    assert!(bag.contains("E  Swap") && bag.contains("V  Swap"));
    assert!(bag.contains("T  Stow") && bag.contains("X  Take off"));
    session.key('t').unwrap();
    assert!(frame(&session, Language::En).contains("Stowed the cudgel."));
    session.key('x').unwrap();
    let map = frame(&session, Language::Ko);
    assert!(map.contains("조끼를 벗었습니다.") && !map.contains('✓'));
}

/// Try a reach attack unarmed, then equip a flail. A miss and a hit two squares away
/// must have different prompts, time costs and damage reports in both terminal sizes.
#[test]
fn flail_prompts_and_strikes_use_the_equipped_reach() {
    let mut session = encounter(5, false);
    session
        .mission
        .world
        .place_item(Point { x: 1, y: 0 }, Item::Flail, 1)
        .unwrap();
    assert!(frame(&session, Language::En).contains("@}...Z*"));
    session.key('/').unwrap();
    assert!(frame(&session, Language::En).contains("Wield a longer weapon."));
    session.key('d').unwrap();
    assert!(frame(&session, Language::Ko).contains("사거리가 긴 무기를 드세요."));
    session.replay("di").unwrap();
    for language in [Language::Ko, Language::En] {
        let bag = frame(&session, language);
        assert!(bag.contains(language.text("목제 도리깨 × 1", "Wooden flail × 1")));
        assert!(bag.contains(language.text("사거리 2", "Reach 2")));
        assert!(bag.contains(language.text("Z  들기", "Z  Wield")));
    }
    session.key('Z').unwrap();
    assert!(frame(&session, Language::Ko).contains("도리깨를 들었습니다."));
    session.key('/').unwrap();
    for language in [Language::Ko, Language::En] {
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let prompt = sized_frame(&session, language, cols, rows);
            assert!(prompt.contains(language.text("✓Z } 도리깨", "✓Z } Flail")));
            assert!(prompt.contains(language.text("/ 사거리 2", "/ Reach 2")));
            assert!(prompt.contains(language.text("공격 방향", "Choose a direction")));
            assert!(prompt.contains(language.text("Esc 취소", "Esc cancels")));
            assert!(prompt.contains(language.text("/ 공격", "/ reach")));
            assert!(prompt.contains("E/T/Z") && prompt.contains(language.text("Q 종료", "Q quit")));
        }
    }
    session.key('d').unwrap();
    let miss = frame(&session, Language::En);
    assert!(miss.contains("No enemy within reach.") && miss.contains("0.00 s"));
    session.replay("d/d").unwrap();
    for language in [Language::Ko, Language::En] {
        let hit = frame(&session, language);
        assert!(hit.contains("Z -69 HP") && hit.contains("HP 11") && hit.contains("1.00 s"));
    }
    session.key('z').unwrap();
    assert!(frame(&session, Language::En).contains("Stowed the flail."));
}

/// Force every attack onto the right leg to distinguish an exposed location from
/// a fully protected one, including an asymmetric armor entry and a five-digit count.
#[test]
fn armor_lists_body_parts_and_reports_fully_blocked_contacts() {
    use serde_json::json;
    let mut records = vec![
        json!({"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]}),
        json!({"type":"terrain","id":"closed","copy-from":"floor"}),
        json!({"type":"ARMOR","id":"jacket_leather","material_thickness":3,
               "covers":["torso","arms"],"coverage":90}),
        json!({"type":"ARMOR","id":"kevlar","material_thickness":65535,
               "covers":["torso","head","eyes","arm_r","leg_r"],"coverage":100}),
    ];
    for part in BodyPart::ALL {
        let weight = u8::from(part == BodyPart::LegR);
        records.push(json!({"type":"body_part","id":part.id(),"hit_size_relative":[0,weight,0]}));
    }
    let data = Catalog::from_json(&serde_json::to_string(&records).unwrap()).unwrap();
    let mut session = arena_with_data(&data, 2, false, None);
    for item in Item::ARMORS {
        session
            .mission
            .world
            .place_item(Point { x: 1, y: 0 }, item, u16::MAX)
            .unwrap();
    }
    session.replay("dv").unwrap();
    let exposed = frame(&session, Language::En);
    assert!(exposed.contains("Last  R leg  Block 0") && exposed.contains("You -5 HP"));
    session.key('x').unwrap();
    for language in [Language::Ko, Language::En] {
        let protected = frame(&session, language);
        assert!(protected.contains(language.text("피격 오른다리 막음 5", "Last  R leg  Block 5")));
        assert!(!protected.contains("-5 HP") && protected.contains("HP 90/100"));
    }
    session.key('i').unwrap();
    for language in [Language::Ko, Language::En] {
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let bag = sized_frame(&session, language, cols, rows);
            assert!(bag.contains(language.text("몸통·양팔", "Torso·Arms")) && bag.contains("90%"));
            assert!(bag.contains(language.text(
                "몸통·머리·눈·오른팔·오른다리",
                "Torso·Head·Eyes·R arm·R leg"
            )));
            assert!(bag.contains("100%") && bag.contains("× 65535"));
            assert!(bag.contains(language.text("X  벗기", "X  Take off")));
            assert!(bag.contains(language.text("1개 장착 중", "1 equipped")));
        }
    }
}

/// Extreme equipment and a long strike must leave all five digits visible in both layouts.
#[test]
fn large_combat_stats_fit_the_sidebar_and_inventory() {
    let data = Catalog::from_json(r#"[
        {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
        {"type":"terrain","id":"closed","copy-from":"floor"},
        {"type":"GENERIC","id":"bat","bashing":65535,"weight":"3928200 g","volume":"1 ml"},
        {"type":"ARMOR","id":"jacket_leather","material_thickness":200},
        {"type":"ARMOR","id":"kevlar","material_thickness":65535}
    ]"#).unwrap();
    let mut session = arena_with_data(&data, 34, false, None);
    session.mission.limit = 100_000;
    let world = &mut session.mission.world;
    for item in [Item::Bat, Item::Jacket, Item::Kevlar] {
        world.place_item(Point { x: 1, y: 0 }, item, 1).unwrap();
    }
    let zombie = ZombieStats {
        hp: u16::MAX,
        speed: 100,
        vision_night: 1,
        melee_dice: 201,
        melee_dice_sides: 1,
        attack_cost: 1000,
    };
    world.spawn_zombie(Point { x: 11, y: 10 }, zombie).unwrap();
    session.replay("dx").unwrap();
    for language in [Language::Ko, Language::En] {
        let map = frame(&session, language);
        assert!(map.contains(language.text("방65535", "DF65535")) && map.contains("HP 65535"));
    }
    session.key('e').unwrap();
    for key in [None, Some('i')] {
        if let Some(key) = key {
            session.key(key).unwrap();
        }
        for language in [Language::Ko, Language::En] {
            for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
                let screen = sized_frame(&session, language, cols, rows);
                assert!(screen.contains(
                    language.text("공65535/655.35s  방65535", "AT65535/655.35s  DF65535")
                ));
                if key.is_some() {
                    assert!(screen.contains("65535 / 655.35 s"));
                    assert!(screen.contains(language.text("방어 65535", "Armor 65535")));
                }
            }
        }
    }
    session.key('v').unwrap();
    let world = &mut session.mission.world;
    world.spawn_zombie(Point { x: 2, y: 0 }, zombie).unwrap();
    world.spawn_zombie(Point { x: 1, y: 1 }, zombie).unwrap();
    session.key('d').unwrap();
    for language in [Language::Ko, Language::En] {
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let screen = sized_frame(&session, language, cols, rows);
            let log = screen
                .lines()
                .find(|line| line.contains("Z -65535"))
                .unwrap();
            assert!(log.contains("-65") && log.contains("13000") && log.contains("655.35"));
        }
    }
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
        5
    );
    session.key('v').unwrap();
    let map = frame(&session, Language::En);
    assert!(map.contains("No jacket in inventory.") && map.contains("0.00 s"));
    session.key('t').unwrap();
    assert!(frame(&session, Language::Ko).contains("곤봉이 없습니다."));
    session.replay("ix").unwrap();
    assert!(frame(&session, Language::En).contains("No vest in inventory."));
    session.key('z').unwrap();
    assert!(frame(&session, Language::Ko).contains("도리깨가 없습니다."));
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

/// Filling the wielded container would require two hands. Keep it selectable
/// and explain how to free the other hand before committing a transfer.
#[test]
fn heavy_pour_target_shows_the_shield_conflict() {
    let data = Catalog::from_json(r#"[
        {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
        {"type":"terrain","id":"closed","copy-from":"floor"},
        {"type":"ARMOR","id":"shield_wooden","covers":["arm_either","hand_either"],"coverage":90,
         "material_thickness":3,"encumbrance":15,"weight":"3 kg","volume":"3 L","flags":["RESTRICT_HANDS"]},
        {"type":"GENERIC","id":"vessel","weight":"3500 g","volume":"1 L","bashing":1,
         "container_data":{"contains":"250 ml","watertight":true,"seals":true}},
        {"type":"COMESTIBLE","id":"water","phase":"liquid","weight":"250 g","volume":"250 ml"}
    ]"#).unwrap();
    let mut run = arena_with_data(&data, 34, false, None);
    let world = &mut run.mission.world;
    world.set_survivor(Survivor::new(&data)).unwrap();
    for id in ["vessel", "shield_wooden", "vessel"] {
        world.place_single_by_id(Point { x: 1, y: 0 }, id).unwrap();
    }
    let water = data.item_kind("water").unwrap();
    let stack = world.place_liquid(4, water, 1).unwrap();
    run.replay("d;2e;3e;4f2").unwrap();
    for language in [Language::Ko, Language::En] {
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let screen = sized_frame(&run, language, cols, rows);
            assert!(
                screen.contains("> #2") && screen.contains("0/250ml"),
                "{screen}"
            );
            assert!(
                screen
                    .contains(language.text("방패를 먼저 벗으세요.", "Remove your shield first.")),
                "{screen}"
            );
        }
    }
    run.key('.').unwrap();
    assert_eq!(run.mission.last, Some((Outcome::HandsBusy, 0)));
    assert_eq!(run.mission.world.contents(2), None);
    assert_eq!(run.mission.world.contents(4).unwrap().id, stack);
    run.replay(";3e;4f2.").unwrap();
    assert_eq!(run.mission.last, Some((Outcome::Poured(water), 100)));
    assert_eq!(run.mission.world.contents(2).unwrap().id, stack);
    assert_eq!(run.mission.world.contents(4), None);
    assert!(run.mission.world.is_two_handed(2));
}

fn populated_catalog() -> &'static (Catalog, crt_core::MapLibrary) {
    crate::client::tests::checkout()
}

fn prison() -> Session<'static> {
    let (data, maps) = populated_catalog();
    Session::new(
        Mission::build_encounter(
            data,
            maps,
            "prison_1_b_9_hidden",
            42,
            Survivor::new(data),
            Default::default(),
            Default::default(),
        )
        .unwrap(),
    )
}

/// A real prisoner leaves clothing when killed. Follow its name from the
/// live panel to the killing blow, then verify both physical copies in the bag.
#[test]
fn encounter_tracks_target_and_loot_without_relay_hints() {
    for lang in [Language::Ko, Language::En] {
        let tr = |ko, en| lang.text(ko, en);
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let mut session = prison();
            let screen = |session: &Session| {
                let frame = sized_frame(session, lang, cols, rows);
                for stale in [
                    "배터리",
                    "중계기",
                    "남은 시간",
                    "M 지도",
                    "G 경로",
                    "Battery",
                    "relay",
                    "s left",
                    "M map",
                    "G path",
                ] {
                    assert!(!frame.contains(stale), "{stale}: {frame}");
                }
                assert!(frame.contains(tr("Q 종료", "Q quit")), "{frame}");
                frame
            };
            let start = screen(&session);
            for label in [
                tr("시드 42", "Seed 42"),
                "prison_1_b_9_hidden",
                "(20, 11)",
                "(20,12)",
                tr("죄수 좀비", "prisoner zombie"),
                tr("공격   HP 90", "Attack   HP 90"),
                tr("경과  0.00 s", "Elapsed  0.00 s"),
                "[,]",
                "[;]",
            ] {
                assert!(start.contains(label), "{label}: {start}");
            }
            session.replay("i").unwrap();
            assert!(screen(&session).contains(tr("소지품이 없습니다.", "Nothing carried.")));
            session.replay("is").unwrap();
            assert!(screen(&session).contains(tr("공격  죄수 좀비", "Hit prisoner zombie")));
            session.replay("ss").unwrap();
            let killed = screen(&session);
            assert!(
                killed.contains(tr("처치!  죄수 좀비", "Killed prisoner zombie!")),
                "{killed}"
            );
            assert!(killed.contains(tr("처치 1", "Kills 1")));
            assert!(killed.contains(tr("보이는 몬스터 없음", "No monsters in view")));
            session.replay(",25").unwrap();
            let nearby = screen(&session);
            assert!(
                nearby.contains("> #25") && nearby.contains(tr("줄무늬 셔츠", "striped shirt")),
                "{nearby}"
            );
            session.replay(",s").unwrap();
            let moved = screen(&session);
            assert!(moved.contains("(20, 12)"));
            assert!(moved.contains(tr("보급품 획득", "Supplies collected.")));
            session.replay("i").unwrap();
            let bag = screen(&session);
            for label in [
                tr("줄무늬 셔츠", "striped shirt"),
                tr("줄무늬 바지", "striped pants"),
            ] {
                assert!(bag.contains(label), "{bag}");
            }
            assert!(bag.contains("#25") && bag.contains("#26") && bag.contains("[;]"));
            session.replay(";26").unwrap();
            let carried = screen(&session);
            assert!(
                carried.contains("> #26") && carried.contains(tr("줄무늬 바지", "striped pants"))
            );
            session.replay("r").unwrap();
            assert_eq!(screen(&session), start);
        }
    }
}

/// A fatal wait must not reintroduce a relay deadline or hide the restart key.
#[test]
fn encounter_defeat_keeps_the_elapsed_clock_and_inventory() {
    let mut session = prison();
    session.replay(&".".repeat(60)).unwrap();
    assert_eq!(session.mission.phase, Phase::Dead);
    for lang in [Language::Ko, Language::En] {
        let dead = frame(&session, lang);
        assert!(dead.contains(lang.text("사망했습니다", "You died")));
        assert!(dead.contains(lang.text("R 재시작", "R restart")));
        assert!(dead.contains(&seconds(session.mission.world.elapsed_moves())));
        session.key('i').unwrap();
        let bag = frame(&session, lang);
        assert!(bag.contains(lang.text("경과", "Elapsed")));
        assert!(!bag.contains(lang.text("배터리", "Battery")));
        session.key('i').unwrap();
    }
}

/// After clearing the visible cell, spawn different BN species there. Only
/// the survivor may use @, even when a cyborg uses that symbol in the catalog.
#[test]
fn encounter_reserves_the_survivor_glyph_and_reports_visible_reactions() {
    let mut session = prison();
    session.replay("sss").unwrap();
    for (id, ko, en, mood_ko, mood_en) in [
        (
            "mon_broken_cyborg",
            "M 고장 난 사이보그",
            "M broken cyborg",
            "공격",
            "Attack",
        ),
        (
            "mon_dog_pup",
            "강아지",
            "Labrador puppy",
            "무관심",
            "Ignore",
        ),
        ("mon_rabbit", "토끼", "rabbit", "도주", "Flee"),
        (
            "mon_dragonfly_mega",
            "mega dragonfly",
            "mega dragonfly",
            "공격",
            "Attack",
        ),
    ] {
        let mut live = Session::new(session.mission.clone());
        live.mission
            .world
            .spawn_monster(Point { x: 20, y: 12 }, id)
            .unwrap();
        for lang in [Language::Ko, Language::En] {
            let screen = frame(&live, lang);
            assert!(screen.contains(lang.text(ko, en)), "{screen}");
            let mood = lang.text(mood_ko, mood_en);
            assert!(screen.contains(&format!("{mood}   HP")), "{screen}");
            if id == "mon_broken_cyborg" {
                assert!(screen.contains("│.M.│"), "{screen}");
            }
        }
    }
}

/// Only 16 cells are within three squares of the corner. A large group must
/// show its shortfall beside a long monster name without hiding combat keys.
#[test]
fn crowded_encounter_fits_the_shortfall_and_unicode_labels() {
    let data = Catalog::from_json(r#"[
        {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
        {"type":"furniture","id":"f_mannequin","name":"mannequin","symbol":"@","move_cost_mod":2},
        {"type":"MONSTER","id":"crowd","name":"a quiet visitor with a very long nickname 방문객",
            "symbol":"v","hp":1,"speed":0}
    ]"#).unwrap();
    let spec: MapSpec = serde_json::from_value(serde_json::json!({
        "rows":vec![".....x..................";24], "fill_ter":"floor",
        "furniture":{"x":"f_mannequin"},
        "place_monster":[{"monster":"crowd","pack_size":19,"x":0,"y":0}]
    }))
    .unwrap();
    let mut world = World::from_encounter(spec.build_populated(&data, 42).unwrap(), 42).unwrap();
    world.set_survivor(Survivor::new(&data)).unwrap();
    let mut session = Session::new(Mission {
        compatibility: None,
        campaign: None,
        injury_start: None,
        sector: None,
        sector_battery: None,
        encounter: Some(crate::mission::Encounter {
            id: "붐비는 광장".repeat(10),
            seed: u64::MAX,
        }),
        valley: None,
        survival: true,
        battery: world.player(),
        relay: world.player(),
        world,
        limit: 0,
        phase: Phase::Exploring,
        last: None,
        diary: Default::default(),
    });
    for lang in [Language::Ko, Language::En] {
        let screen = frame(&session, lang);
        assert!(
            screen.contains(lang.text("미배치 3", "Unplaced 3")),
            "{screen}"
        );
        assert!(screen.contains("vvvv@†"), "{screen}");
        assert!(screen.contains("v a quiet visitor"));
        assert!(screen.contains(lang.text("[!] 달리기", "[!] Run")));
        assert!(screen.contains(lang.text("Q 종료", "Q quit")));
    }
    session.key('a').unwrap();
    let screen = frame(&session, Language::En);
    assert!(
        screen.contains("Killed a quiet") && screen.contains("v -1 HP"),
        "{screen}"
    );
}

/// Emoji with a variation selector are wider than the sum of their letters.
/// Shorten such names, and some with joined or zero-width signs, to every
/// width. The result must fit as a whole, because callers subtract its width
/// from the room they gave.
#[test]
fn a_shortened_name_fits_by_its_real_width() {
    let heart = "❤\u{fe0f}";
    assert!(heart.width() > heart.chars().map(|ch| ch.width().unwrap_or(0)).sum());
    for sign in [
        heart,
        "a☠\u{fe0f}",
        "1\u{fe0f}\u{20e3}",
        "👩\u{200d}🚀",
        "🇰🇷",
        "e\u{301}",
        "긴 ",
        "\u{7}x",
    ] {
        let name = sign.repeat(40);
        for width in 0..=name.width() + 1 {
            let short = fit_name(&name, width);
            assert!(short.width() <= width, "{short:?} in {width}");
            if name.width() <= width {
                assert_eq!(short, name);
            } else {
                assert_eq!(short.ends_with('…'), width > 0);
                assert!(
                    short.width() + 2 >= width,
                    "{short:?} wastes room in {width}"
                );
            }
        }
    }
}

/// What: counts of six digits are shown in full. Why: a new campaign holds
/// more than 65,535 of a kind. How: collect 131,070 batteries and 131,070
/// bandages and read every screen at both sizes in both languages.
#[test]
fn counts_past_16_bits_are_shown_in_full() {
    let mut session = arena(34, false, None);
    let world = &mut session.mission.world;
    world.enable_wave(crt_core::Wave::CURRENT).unwrap();
    let survivor = crt_core::Survivor::new(world.map().catalog());
    world.set_survivor(survivor).unwrap();
    world.enable_injuries().unwrap();
    for (x, item) in [
        (1, Item::Battery),
        (2, Item::Battery),
        (3, Item::Bandage),
        (4, Item::Bandage),
    ] {
        world.place_item(Point { x, y: 0 }, item, u16::MAX).unwrap();
    }
    session.replay("dddd").unwrap();
    assert_eq!(session.mission.world.count(Item::Bandage), 131_070);
    let check = |session: &Session, wanted: &[&str]| {
        for language in [Language::Ko, Language::En] {
            for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
                let shown = sized_frame(session, language, cols, rows);
                for text in wanted {
                    assert!(shown.contains(text), "{text}\n{shown}");
                }
            }
        }
    };
    check(&session, &["131070"]);
    session.key('i').unwrap();
    check(&session, &["131070"]);
    session.key('i').unwrap();
    session.key('f').unwrap();
    check(&session, &["131070"]);
}
