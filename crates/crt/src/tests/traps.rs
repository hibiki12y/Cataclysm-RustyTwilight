//! Native BN submaps, real campaign controls and direct checkpoints.
use super::*;
use crate::{
    compat,
    controls::HomesteadInput,
    mission::{CampaignRules, Start},
};
use crt_core::{BnSave, Direction, MapLibrary, Point, TrapOutcome};
use serde_json::json;
use std::{
    fs,
    sync::atomic::{AtomicUsize, Ordering},
};

fn checkout() -> &'static (Catalog, MapLibrary) {
    crate::client::tests::checkout()
}

pub(crate) fn imported(id: &str, seed: u64) -> Session<'static> {
    imported_hazards(Some(id), 0, seed)
}

pub(crate) fn imported_hazards(trap: Option<&str>, ground: u32, seed: u64) -> Session<'static> {
    fixture(trap, ground, seed, "t_floor", None, &[])
}

pub(crate) fn with_tools(id: &str, seed: u64, ground: &str, tools: &[&str]) -> Session<'static> {
    fixture((!id.is_empty()).then_some(id), 0, seed, ground, None, tools)
}

/// A street with this vehicle of a BN save. The survivor stands at (5, 5).
pub(crate) fn with_vehicle(vehicle: serde_json::Value) -> Session<'static> {
    world((None, 0), 42, ("t_pavement", None), &[], json!([vehicle]))
}

fn fixture(
    trap: Option<&str>,
    radiation: u32,
    seed: u64,
    ground: &str,
    // The terrain of the square east of the player, if it is not the ground.
    east: Option<&str>,
    tools: &[&str],
) -> Session<'static> {
    world((trap, radiation), seed, (ground, east), tools, json!([]))
}

fn world(
    (trap, radiation): (Option<&str>, u32),
    seed: u64,
    (ground, east): (&str, Option<&str>),
    tools: &[&str],
    vehicles: serde_json::Value,
) -> Session<'static> {
    static N: AtomicUsize = AtomicUsize::new(0);
    let (data, maps) = checkout();
    let root = std::env::temp_dir().join(format!(
        "crt-trap-import-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&root).unwrap();
    fs::create_dir_all(root.join("maps/-1.-1.0")).unwrap();
    let mut character = json!({"turn":123,"player":{"id":1,"name":"Kai","abs_pos":[-7,-7,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000}});
    if !tools.is_empty() {
        character["player"]["worn"] = json!([{"typeid":"backpack"}]);
        character["player"]["inv"] = json!(tools
            .iter()
            .map(|name| json!({"typeid":name}))
            .collect::<Vec<_>>());
    }
    let traps: Vec<_> = trap.into_iter().map(|id| json!([6, 5, id])).collect();
    let map = json!([{"version":30,"coordinates":[-1,-1,0],"terrain":[[ground,66],[east.unwrap_or(ground),1],[ground,77]],"traps":traps,"radiation":[0,66,radiation,1,0,77],"vehicles":vehicles}]);
    let path = root.join("test.sav");
    fs::write(&path, format!("# version 30\n{character}")).unwrap();
    fs::write(root.join("maps/-1.-1.0/-1.-1.0.map"), map.to_string()).unwrap();
    let save = BnSave::load_world(&path, data).unwrap();
    fs::remove_dir_all(root).unwrap();
    let mut game = Start {
        campaign: true,
        seed: Some(seed),
        bn_import: Some(&save),
        ..Default::default()
    }
    .build(data, Some(maps))
    .unwrap();
    let setup = compat::Options::default()
        .setup(data, None, Some(save))
        .unwrap();
    compat::activate(&mut game, data, setup, &[]).unwrap();
    Session::new(game)
}

fn resumed(game: &Session) -> Session<'static> {
    let (data, maps) = checkout();
    let bytes = checkpoint::encode(data, game).unwrap();
    let next = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(checkpoint::encode(data, &next).unwrap(), bytes);
    next
}

/// What: another seed gives an imported world other dice for combat and wounds.
/// Why: the import never seeded them, so every world rolled the same. How:
/// import one save with two seeds, compare the streams and reopen the game.
#[test]
fn an_imported_world_rolls_combat_from_its_seed() {
    let streams = |seed| {
        let game = imported_hazards(None, 0, seed);
        let state = serde_json::to_value(game.mission.world.snapshot().unwrap()).unwrap();
        assert!(resumed(&game).mission.imported_world());
        ["combat", "drops", "hits"].map(|name| state["streams"][name].clone())
    };
    let (first, second) = (streams(1), streams(2));
    for (a, b) in first.iter().zip(&second) {
        assert!(!a.is_null() && a != b, "{a}");
    }
}

/// A half-selected disarm must remain free in both languages and survive a restart.
/// Resume with the native source removed and verify that the trap yields salvage only once.
#[test]
fn trap_selection_confirmation_and_recovery_round_trip() {
    let mut run = imported("tr_nailboard", 8);
    let target = run
        .mission
        .world
        .player()
        .neighbor(Direction::East)
        .unwrap();
    let report = crate::report(&run.mission);
    assert_eq!(report["traps"]["visible"][0]["id"], "tr_nailboard");
    assert_eq!(report["traps"]["last"]["outcome"], "spotted");
    check_screen(
        &run,
        &[("함정 발견", "Spotted"), ("못 박힌 판자", "spiked board")],
    );
    run.replay("|6y").unwrap();
    assert_eq!(run.mode, Mode::Homestead);
    assert_eq!(run.homestead.input, HomesteadInput::Disarm);
    assert_eq!(run.homestead_info()["can_disarm"], true);
    assert!(Language::En.actions(&run).1.contains(&('y', "Disarm trap")));
    assert_eq!(run.mission.world.elapsed_moves(), 0);
    check_screen(
        &run,
        &[("함정 해체", "Disarm trap"), ("난이도", "Difficulty")],
    );
    let mut run = resumed(&run);
    run.key('.').unwrap();
    assert_eq!(run.mode, Mode::Move);
    assert_eq!(run.commands(), "|6y.");
    assert_eq!(run.mission.world.elapsed_moves(), 100);
    assert_eq!(
        run.mission.world.trap_event().unwrap().outcome,
        TrapOutcome::Disarmed
    );
    assert!(run.mission.homestead_report().unwrap().completed);
    assert!(!run.mission.world.trap_alert());
    check_screen(
        &run,
        &[("해체 성공", "Disarmed"), ("회수 1", "Recovered 1")],
    );
    let mut run = resumed(&run);
    let item = run
        .mission
        .world
        .instances()
        .find(|it| it.position == Some(target))
        .unwrap();
    assert_eq!(run.mission.world.item_id(item.kind), "board_trap");
    run.replay("|6y").unwrap();
    assert!(run.key('.').is_err());
    assert_eq!(run.mission.world.elapsed_moves(), 100);
    assert_eq!(run.mission.world.items_at(target), &[(item.kind, 1)]);
    run.key('r').unwrap();
    assert_eq!(crate::report(&run.mission), report);
}

/// A hidden mine remains absent from both the viewport and the command report.
/// A wait discovers it and an accidental detonation survives direct save and load.
#[test]
fn hidden_mine_search_avoids_preview_leaks_and_death_replays() {
    let mut run = imported("tr_landmine_buried", 40);
    let start = crate::report(&run.mission);
    assert_eq!(start["traps"]["known"], 0);
    assert_eq!(start["traps"]["visible"], json!([]));
    assert!(start["traps"]["last"].is_null());
    run.replay("|6y").unwrap();
    check_screen(&run, &[("발견한 함정이 없습니다", "No known trap")]);
    assert!(run.homestead_info()["trap"].is_null());
    run.replay("|5").unwrap();
    check_screen(&run, &[("묻힌 지뢰", "buried land mine")]);
    assert!(run
        .mission
        .world
        .walking_route(Point { x: 66, y: 65 })
        .is_none());
    run.replay("|6y").unwrap();
    check_screen(&run, &[("발동할 수 있습니다", "Failure may trigger")]);
    let mut run = resumed(&run);
    run.key('.').unwrap();
    assert_eq!(run.mission.phase, Phase::Dead);
    assert_eq!(
        run.mission.world.trap_event().unwrap().outcome,
        TrapOutcome::Misfire
    );
    assert!(!run.mission.homestead_report().unwrap().completed);
    assert_eq!(
        crate::report(&resumed(&run).mission),
        crate::report(&run.mission)
    );
}

/// A pre-trap ruleset keeps its original world and menus, even when rewritten
/// by this executable. A new campaign must explicitly bind trap state.
#[test]
fn older_campaign_rules_omit_new_trap_state_and_input() {
    let (data, maps) = checkout();
    let mut game = Session::new(
        Start {
            campaign: true,
            campaign_rules: CampaignRules::CombatEffects,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    assert!(!game.mission.world.traps_enabled());
    assert!(crate::report(&game.mission).get("traps").is_none());
    game.key('|').unwrap();
    assert!(!Language::En
        .actions(&game)
        .1
        .iter()
        .any(|(key, _)| *key == 'y'));
    assert!(game.key('y').is_err());
    assert_eq!(resumed(&game).mode, Mode::Homestead);
}

/// Browse two physical tools, cancel, then restore a numbered selection.
/// Confirmation must spend just the second board and grant practice once.
#[test]
fn trap_deployment_menu_cancel_resume_confirm_and_recover() {
    let mut game = with_tools("", 8, "t_floor", &["board_trap", "board_trap"]);
    let start = crate::report(&game.mission);
    game.replay("|6oj").unwrap();
    assert_eq!(game.homestead_info()["matches"], 2);
    assert_eq!(game.homestead_info()["deployment"]["moves"], 150);
    assert_eq!(game.homestead_info()["deployment"]["practice"], 2);
    assert!(Language::En.actions(&game).1.contains(&('o', "Set trap")));
    check_screen(
        &game,
        &[
            ("함정 설치", "Set trap"),
            ("못 박힌 판자", "spiked board"),
            ("함정 연습 +2", "Practice +2"),
        ],
    );
    game.key('|').unwrap();
    assert_eq!(crate::report(&game.mission), start);
    assert_eq!(game.commands(), "");
    game.replay("|6o*2").unwrap();
    let selected = game.homestead_info()["deployment"]["instance"]
        .as_u64()
        .unwrap();
    let mut game = resumed(&game);
    assert_eq!(game.homestead_info()["deployment"]["instance"], selected);
    game.key('.').unwrap();
    assert_eq!(game.commands(), "|6o*2.");
    assert!(game.mission.world.instance(selected).is_none());
    assert_eq!(game.mission.world.training().unwrap().practice["traps"], 2);
    let report = *game.mission.homestead_report().unwrap();
    assert!(report.completed);
    assert_eq!(report.moves, 150);
    let mut game = resumed(&game);
    game.replay("|6o").unwrap();
    assert_eq!(game.homestead_info()["matches"], 1);
    assert_eq!(game.homestead_info()["deployment"]["blocked"], "occupied");
    assert!(game.key('.').is_err());
    assert_eq!(game.mission.world.elapsed_moves(), 150);
    game.replay("y.").unwrap();
    let game = resumed(&game);
    assert_eq!(game.mission.world.trap_event().unwrap().recovered, 1);
    assert_eq!(
        game.mission
            .world
            .item_id(game.mission.world.item_at(report.target).unwrap()),
        "board_trap"
    );
}

/// A shovel makes burial a separate deterministic row. Changing direction
/// or selecting the survivor must invalidate an old row before confirmation.
#[test]
fn trap_deployment_burial_rows_use_the_selected_site() {
    let mut game = with_tools("", 42, "t_dirt", &["beartrap", "shovel"]);
    game.replay("|6oj").unwrap();
    let selected = game.homestead_info();
    assert_eq!(selected["matches"], 2);
    assert_eq!(selected["deployment"]["buried"], true);
    assert_eq!(selected["deployment"]["trap"], "tr_beartrap_buried");
    check_screen(
        &game,
        &[("매설", "Buried"), ("묻힌 곰덫", "buried bear trap")],
    );
    game.key('5').unwrap();
    assert_eq!(game.homestead.index, 0);
    assert_eq!(game.homestead_info()["deployment"]["blocked"], "underfoot");
    assert!(game.key('.').is_err());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    game.replay("6j.").unwrap();
    let game = resumed(&game);
    assert_eq!(game.commands(), "|6o*2.");
    assert_eq!(game.mission.world.elapsed_moves(), 275);
    let pos = game.mission.homestead_report().unwrap().target;
    assert_eq!(
        game.mission.world.known_trap(pos).unwrap().id,
        "tr_beartrap_buried"
    );
}

/// A benign object can be placed and recovered at the survivor's feet.
/// Preserve both pending self-targets and the canonical command on reload.
#[test]
fn trap_deployment_self_target_round_trips() {
    let mut game = with_tools("", 8, "t_floor", &["rollmat"]);
    game.replay("|6o5").unwrap();
    let mut game = resumed(&game);
    let pos = game.mission.world.player();
    assert_eq!(game.homestead.square(&game.mission), Some(pos));
    game.replay(".|6y5").unwrap();
    check_screen(&game, &[("함정 해체", "Disarm trap"), ("깔개", "roll mat")]);
    let mut game = resumed(&game);
    game.key('.').unwrap();
    assert_eq!(game.commands(), "|6o5*1.|6y5.");
    let game = resumed(&game);
    assert_eq!(game.mission.world.elapsed_moves(), 100);
    assert_eq!(
        game.mission
            .world
            .item_id(game.mission.world.item_at(pos).unwrap()),
        "rollmat"
    );
}

/// A native hidden mine detonates only on confirmation. Restore the resulting
/// casualty without charging placement time or deleting the survivor's tool.
#[test]
fn trap_deployment_hidden_contact_can_end_the_campaign() {
    let mut game = with_tools("tr_landmine_buried", 40, "t_floor", &["board_trap"]);
    game.replay("|6o").unwrap();
    let menu = game.homestead_info();
    assert!(menu["trap"].is_null() && menu["deployment"]["blocked"].is_null());
    let id = menu["deployment"]["instance"].as_u64().unwrap();
    game.key('.').unwrap();
    let game = resumed(&game);
    assert_eq!(game.mission.phase, Phase::Dead);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert!(game.mission.world.instance(id).is_some());
    assert!(!game.mission.homestead_report().unwrap().completed);
    assert_eq!(
        game.mission.world.trap_event().unwrap().outcome,
        TrapOutcome::Triggered
    );
}

/// A pre-deployment campaign retains disarming but cannot select setup,
/// even after the new executable saves and restores its pending work menu.
#[test]
fn trap_deployment_is_opt_in_for_checkpoint_revisions() {
    let (data, maps) = checkout();
    let mut game = Session::new(
        Start {
            campaign: true,
            campaign_rules: CampaignRules::VehicleHazards,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    game.replay("|6y").unwrap();
    assert!(game.key('o').is_err());
    let mut game = resumed(&game);
    assert!(!game.mission.world.trap_deployment_enabled());
    assert!(game.key('5').is_err());
    assert!(game.key('o').is_err());
    assert_eq!(game.homestead.input, HomesteadInput::Disarm);
}

/// The placement menu must explain the missing core approval before the user
/// spends an item. Keep the same locked row across a checkpoint and cancel.
#[test]
fn trap_effects_menu_explains_the_lua_gate() {
    let mut game = with_tools("", 8, "t_dirt", &["manhack_hatch"]);
    game.replay("|6o").unwrap();
    check_screen(
        &game,
        &[
            ("맨핵 출입구", "manhack hatch"),
            ("--lua-mods bn", "--lua-mods bn"),
        ],
    );
    let mut game = resumed(&game);
    assert_eq!(
        game.homestead_info()["deployment"]["blocked"],
        "lua_required"
    );
    assert!(game.key('.').is_err());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    game.key('|').unwrap();
    assert_eq!(
        game.mission
            .world
            .trap_choices(game.mission.world.player())
            .len(),
        1
    );
}

/// Confirm a real BN telepad from a pending direction, step on it and check
/// that both the new position and the outcome survive a direct checkpoint.
#[test]
fn trap_effects_pad_lands_once_and_replays_feedback() {
    let mut game = with_tools("", 8, "t_dirt", &["telepad"]);
    game.replay("|6o").unwrap();
    let mut game = resumed(&game);
    game.replay(".d").unwrap();
    let after = resumed(&game);
    let world = &after.mission.world;
    assert_eq!(world.elapsed_moves(), 450);
    let event = world.trap_event().unwrap();
    assert_eq!(event.effect, Some(crt_core::TrapEffect::Teleported));
    assert_ne!(event.position, world.player());
    check_screen(
        &after,
        &[("이동", "Teleported"), ("순간이동 발판", "teleport pad")],
    );
}

/// The sleep menu shows the same debt bonus as the installed mat on dirt.
/// Leave and restore the menu without spending any additional time.
#[test]
fn trap_effects_sleep_menu_checks_underfoot_bedding() {
    let mut game = with_tools("", 8, "t_dirt", &["rollmat"]);
    game.replay("|6o5.~z").unwrap();
    let game = resumed(&game);
    assert_eq!(game.mission.world.elapsed_moves(), 100);
    for (cols, rows) in [(56, 21), (80, 24)] {
        for language in [Language::Ko, Language::En] {
            let frame = View {
                language,
                color: false,
            }
            .frame(&game, cols, rows);
            assert!(
                frame.contains(language.text("수면 부채 회복 +10%", "Sleep debt relief +10%")),
                "{frame}"
            );
            assert!(frame.lines().count() <= usize::from(rows));
            assert!(frame.lines().all(|line| line.width() <= usize::from(cols)));
        }
    }
}

/// A window that opens only from inside says so instead of "blocked", in both
/// languages and both terminal sizes. The import puts one shut window east of
/// a player outdoors, who walks into it.
#[test]
fn a_latched_window_says_why_it_stays_shut() {
    let mut run = fixture(None, 0, 8, "t_dirt", Some("t_window_no_curtains"), &[]);
    run.key('l').unwrap();
    assert_eq!(run.mission.world.elapsed_moves(), 0);
    check_screen(
        &run,
        &[(
            "창문은 안에서만 열 수 있습니다.",
            "The window opens only from inside.",
        )],
    );
}

/// The temple traps tell one sentence that fits both sizes and languages,
/// without the trap's name or id, on the line and in the message list. The
/// flood and the toggle are stepped on, the toggle also set off by placing a
/// trap on it, and each state survives a checkpoint.
#[test]
fn temple_traps_tell_only_what_is_heard_and_felt() {
    let flood = (
        "헐거운 타일을 밟아 방에 물이 차오르기 시작합니다!",
        "A loose tile! Water starts to flood the room.",
    );
    let shift = (
        "돌이 움직이며 갈리는 소리가 들립니다",
        "You hear the grinding of shifting rock.",
    );
    for (id, ground, tools, keys, sentence) in [
        ("tr_temple_flood", "t_rock_floor", &[][..], "6", flood),
        ("tr_temple_toggle", "t_floor_red", &[][..], "6", shift),
        (
            "tr_temple_toggle",
            "t_floor_red",
            &["board_trap"][..],
            "|6o.",
            shift,
        ),
    ] {
        let mut game = with_tools(id, 8, ground, tools);
        game.replay(keys).unwrap();
        assert_eq!(
            game.mission.world.trap_event().unwrap().outcome,
            TrapOutcome::Triggered,
            "{id}"
        );
        let game = resumed(&game);
        check_screen(&game, &[sentence]);
        for (cols, rows) in [(56, 21), (80, 24)] {
            for language in [Language::Ko, Language::En] {
                let frame = View {
                    language,
                    color: false,
                }
                .frame(&game, cols, rows);
                let line = frame
                    .lines()
                    .find(|l| l.contains(language.text(sentence.0, sentence.1)))
                    .unwrap();
                assert!(
                    !line.contains("tr_temple") && !line.contains("ledge"),
                    "{line}"
                );
                assert!(!line.contains("낭떠러지"), "{line}");
            }
        }
        let mut told = with_tools(id, 8, ground, tools);
        for key in keys.chars() {
            told.key(key).unwrap();
        }
        for language in [Language::Ko, Language::En] {
            let wanted = language.text(sentence.0, sentence.1);
            assert!(
                told.history
                    .rows()
                    .any(|(_, e)| e.message.text(language) == wanted),
                "{id} {keys}: {:?}",
                told.history
                    .rows()
                    .map(|(_, e)| e.message.text(language))
                    .collect::<Vec<_>>()
            );
        }
    }
}
