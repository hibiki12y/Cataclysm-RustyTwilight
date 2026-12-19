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
    static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load_with_start_maps(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"),
        )
        .unwrap()
    })
}

pub(crate) fn imported(id: &str, seed: u64) -> Session<'static> {
    imported_hazards(Some(id), 0, seed)
}

pub(crate) fn imported_hazards(trap: Option<&str>, ground: u32, seed: u64) -> Session<'static> {
    static N: AtomicUsize = AtomicUsize::new(0);
    let (data, maps) = checkout();
    let root = std::env::temp_dir().join(format!(
        "crt-trap-import-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&root).unwrap();
    fs::create_dir_all(root.join("maps/-1.-1.0")).unwrap();
    let character = json!({"turn":123,"player":{"id":1,"name":"Kai","abs_pos":[-7,-7,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000}});
    let traps: Vec<_> = trap.into_iter().map(|id| json!([6, 5, id])).collect();
    let map = json!([{"version":30,"coordinates":[-1,-1,0],"terrain":[["t_floor",144]],"traps":traps,"radiation":[0,66,ground,1,0,77]}]);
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
