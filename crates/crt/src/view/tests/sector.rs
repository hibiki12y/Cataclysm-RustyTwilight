//! Drive both ends of an optional valley connection through the normal keys.

use super::*;
use crate::mission::Start;

fn sector(id: &str, weapon: Option<&str>) -> Session<'static> {
    let (data, maps) = populated_catalog();
    let settings = Start {
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        sector: Some(id),
        ranged_kit: weapon,
        ..Default::default()
    };
    Session::new(settings.build(data, Some(maps)).unwrap())
}

fn check(game: &Session, labels: &[(&str, &str)]) {
    for language in [Language::Ko, Language::En] {
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let screen = sized_frame(game, language, cols, rows);
            for &(ko, en) in labels {
                let expected = language.text(ko, en);
                assert!(screen.contains(expected), "{expected}\n{screen}");
            }
            assert!(
                screen.contains(language.text("Q 종료", "Q quit")),
                "{screen}"
            );
        }
    }
}

/// A sector keeps the relay deadline. Check both maps at the shelter and
/// make sure the overmap anchors the cave at the shelter's valley address.
#[test]
fn crossing_and_return_keep_the_valley_clock_and_overmap_location() {
    let mut game = sector("cave", None);
    let initial = frame(&game, Language::En);
    let shelter = game.mission.world.player();
    check(&game, &[("> 진입  cave", "> Enter  cave")]);
    game.key('m').unwrap();
    check(
        &game,
        &[
            ("> 대피소에서 진입", "> Enter at shelter"),
            ("cave", "cave"),
        ],
    );
    assert!(game.key('>').is_err());
    game.replay("m>").unwrap();
    assert!(game.mission.in_sector());
    assert_eq!(
        game.mission.sector_gate(),
        Some(game.mission.world.player())
    );
    let time = game.mission.world.elapsed_moves();
    assert!(time > 0);
    let left = seconds(game.mission.remaining());
    check(
        &game,
        &[
            ("구역  cave", "Sector  cave"),
            ("< 대피소로 귀환", "< Return to shelter"),
            ("* 배터리 ×0", "* Battery ×0"),
            (&format!("{left}초 남음"), &format!("{left}s left")),
            ("M 지도", "M map"),
            ("G 경로", "G path"),
        ],
    );
    game.key('m').unwrap();
    check(
        &game,
        &[
            ("E4  대피소", "E4  Shelter"),
            ("@ 구역 내부", "@ In sector"),
            ("< 대피소로 귀환", "< Return to shelter"),
        ],
    );
    game.replay("mi").unwrap();
    check(
        &game,
        &[("남은 시간", "Time left"), ("일시 정지", "PAUSED")],
    );
    assert_eq!(game.mission.world.elapsed_moves(), time);
    game.replay("i<").unwrap();
    assert!(!game.mission.in_sector());
    assert_eq!(game.mission.world.player(), shelter);
    assert!(game.mission.world.elapsed_moves() > time);
    assert_eq!(game.commands(), "><");
    let mut other = Session::new(game.initial.clone());
    other.replay(game.commands()).unwrap();
    assert_eq!(frame(&other, Language::En), frame(&game, Language::En));
    game.replay(">r").unwrap();
    assert!(game.commands().is_empty());
    assert_eq!(frame(&game, Language::En), initial);
}

/// A rejected crossing has no price or history. Walk one square past the
/// cave gate, request a route, then retrace the marked step and return.
#[test]
fn off_gate_attempts_leave_the_route_and_physical_state_alone() {
    let mut game = sector("cave", None);
    game.replay("ae").unwrap();
    let bat = game.mission.world.weapon_instance().unwrap();
    assert!(game.mission.world.bat_equipped());
    let before = game.mission.world.elapsed_moves();
    assert!(game.key('>').is_err());
    assert_eq!(game.mission.world.elapsed_moves(), before);
    check(&game, &[("> 대피소에서 진입", "> Enter at shelter")]);
    game.replay("d>").unwrap();
    let entry = game.mission.world.player();
    game.key('s').unwrap();
    assert_ne!(entry, game.mission.world.player());
    assert_eq!(game.mission.target(), Some(entry));
    let commands = game.commands().to_owned();
    let time = game.mission.world.elapsed_moves();
    assert!(game.key('<').is_err());
    check(
        &game,
        &[
            ("< 대피소로 귀환", "< Return to shelter"),
            ("G  귀환 경로", "G  Route to exit"),
        ],
    );
    game.key('g').unwrap();
    check(&game, &[("↑  도보", "↑  Walk")]);
    assert_eq!(game.commands(), commands);
    assert_eq!(game.mission.world.elapsed_moves(), time);
    game.replay("w<").unwrap();
    assert!(!game.mission.in_sector());
    assert!(game.guide);
    assert_eq!(game.mission.world.weapon_instance(), Some(bat));
}

/// A bat on the cave floor must not be selectable from the shelter. Return
/// to the cave and recover the same physical copy through the nearby list.
#[test]
fn nearby_menu_tracks_a_dropped_weapon_across_a_round_trip() {
    let mut game = sector("cave", None);
    game.replay("aed>").unwrap();
    let bat = game.mission.world.weapon_instance().unwrap();
    let gate = game.mission.world.player();
    game.replay(&format!(";{bat}.<,{bat}")).unwrap();
    assert_eq!(game.mission.world.instance(bat), None);
    check(&game, &[("목록에 없는 번호", "ID outside this list")]);
    game.replay(&format!(",>,{bat}")).unwrap();
    assert_eq!(
        game.mission.world.instance(bat).unwrap().position,
        Some(gate)
    );
    check(
        &game,
        &[("방망이", "Bat"), ("Enter / . 줍기", "Enter / . take")],
    );
    game.replay(".<").unwrap();
    let taken = game.mission.world.instance(bat).unwrap();
    assert_eq!(taken.position, None);
    assert_eq!(taken.kind, Item::Bat);
    let mut replay = Session::new(game.initial.clone());
    replay.replay(game.commands()).unwrap();
    assert_eq!(frame(&game, Language::Ko), frame(&replay, Language::Ko));
}

/// Keep enemy identity, remaining ammunition and the shot controls visible
/// together. The sector inventory must distinguish local loot from the kit.
#[test]
fn sector_uses_live_monsters_and_the_loaded_valley_weapon() {
    let mut game = sector("prison_1_b_9_hidden", Some("glock_19"));
    game.replay(":>").unwrap();
    check(
        &game,
        &[
            ("죄수 좀비", "prisoner zombie"),
            ("글록 19 15/15", "Glock 19 15/15"),
            ("< 귀환점", "< Exit"),
            ("* 조준", "* aim"),
            ("? 전투", "? log"),
        ],
    );
    game.key('i').unwrap();
    check(
        &game,
        &[("남은 시간", "Time left"), ("장전 15/15", "Ammo 15/15")],
    );
    game.replay("i*").unwrap();
    check(
        &game,
        &[
            ("남은 시간", "Time left"),
            ("조준 · 일시 정지", "AIM · PAUSED"),
        ],
    );
    assert!(game.key('<').is_err());
    game.replay("*<").unwrap();
    assert_eq!(game.commands(), ":><");
    check(&game, &[("글록 19 15/15", "Glock 19 15/15")]);
}

/// A pending blast prevents leaving even at a gate. Switching maps must
/// neither cancel the fuse nor let the player spend time on a failed attempt.
#[test]
fn active_fuse_explains_why_the_shelter_gate_is_blocked() {
    let mut game = sector("cave", Some("glock_19"));
    game.replay(";/grenade.@ddddd.").unwrap();
    let time = game.mission.world.elapsed_moves();
    let actions = game.commands().to_owned();
    let fuse = game.mission.world.active_explosives()[0].clone();
    assert!(game.key('>').is_err());
    assert_eq!(game.commands(), actions);
    assert_eq!(game.mission.world.elapsed_moves(), time);
    assert_eq!(game.mission.world.active_explosives(), [fuse]);
    assert!(!game.mission.in_sector());
    check(&game, &[("폭발 전에는", "until the blast")]);
    game.key('5').unwrap();
    check(&game, &[("^ 폭발까지", "^ Blast in")]);
}

/// Timing out inside the cave ends the relay mission. The map and inventory
/// remain inspectable, but neither a return command nor an exit hint is valid.
#[test]
fn timeout_in_a_sector_keeps_the_final_map_without_allowing_travel() {
    let mut game = sector("cave", None);
    game.key('>').unwrap();
    game.mission.limit = game.mission.world.elapsed_moves() + 1;
    game.key('5').unwrap();
    assert_eq!(game.mission.phase, Phase::TimedOut);
    let actions = game.commands().to_owned();
    game.key('<').unwrap();
    assert!(game.mission.in_sector());
    assert_eq!(game.commands(), actions);
    check(
        &game,
        &[("시간 초과", "Time expired"), ("M 지역 지도", "M overmap")],
    );
    for key in ['m', 'm'] {
        game.key(key).unwrap();
        for language in [Language::Ko, Language::En] {
            let screen = frame(&game, language);
            assert!(!screen.contains(language.text("< 대피소로 귀환", "< Return to shelter")));
        }
    }
}

/// Locate a battery left at the cave entrance on both maps. The gate is
/// the valley destination until the loose battery is picked up inside.
#[test]
fn battery_left_in_the_cave_has_separate_local_and_valley_markers() {
    let mut mission = sector("cave", None).mission;
    let id = mission.world.give_starting_item(Item::Battery).unwrap();
    let mut game = Session::new(mission);
    game.replay(&format!(">;{id}.")).unwrap();
    check(&game, &[("[,] 배터리 줍기", "[,] Pick up battery")]);
    game.key('<').unwrap();
    check(&game, &[("> 배터리 회수", "> Retrieve battery")]);
    assert!(!frame(&game, Language::En).contains("[,] Pick up battery"));
    game.key('m').unwrap();
    check(
        &game,
        &[
            ("*  E4  구역 배터리", "*  E4  Sector battery"),
            ("D 창고", "D Depot"),
        ],
    );
    game.replay(&format!("m>,{id}.")).unwrap();
    check(
        &game,
        &[
            ("* 배터리 ×1", "* Battery ×1"),
            ("< 대피소로 귀환", "< Return to shelter"),
        ],
    );
    game.key('<').unwrap();
    assert_eq!(game.mission.target(), Some(game.mission.relay));
}
