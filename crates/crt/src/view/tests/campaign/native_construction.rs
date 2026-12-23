//! Constructions that BN had begun, worked on with the normal panel keys. A
//! half wall is west of the survivor, spikes in a pit are to the south-west.
use super::*;
use crate::checkpoint;
use crt_core::TrapOutcome;
use serde_json::json;
use std::{
    fs,
    sync::atomic::{AtomicUsize, Ordering},
};

const WALL: Point = Point { x: 64, y: 65 };

fn yard() -> Session<'static> {
    yard_with("tr_unfinished_construction", "constr_wall_half")
}

/// `trap` lies under the half wall and `plan` is its construction.
fn yard_with(trap: &str, plan: &str) -> Session<'static> {
    static N: AtomicUsize = AtomicUsize::new(0);
    let (data, _) = populated_catalog();
    let dir = std::env::temp_dir().join(format!(
        "crt-unfinished-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(dir.join("maps/-1.-1.0")).unwrap();
    let mut pack: Vec<_> = vec![json!({"typeid":"2x4"}); 6];
    pack.push(json!({"typeid":"hammer"}));
    pack.push(json!({"typeid":"nail","charges":50}));
    let survivor = json!({"turn":43200,"player":{
        "id":1,"name":"Kai","abs_pos":[-7,-7,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
        "stamina":8000,"skills":{"fabrication":2},"worn":[{"typeid":"backpack"}],"inv":pack
    }});
    let mut boards = vec![json!({"typeid":"2x4"}); 10];
    boards.push(json!({"typeid":"nail","charges":20}));
    let sticks = vec![json!({"typeid":"pointy_stick"}); 4];
    let map = json!([{"version":30,"coordinates":[-1,-1,0],
    "terrain":[["t_floor",76],"t_pit",["t_floor",67]],
    "traps":[[4,5,trap]],
    "partial_constructions":[
        4,5,0,5_000_000,plan,boards,
        4,6,0,2_500_000,"constr_pit_spiked",sticks
    ]}]);
    let path = dir.join("kai.sav");
    fs::write(&path, format!("# version 30\n{survivor}")).unwrap();
    fs::write(dir.join("maps/-1.-1.0/-1.-1.0.map"), map.to_string()).unwrap();
    let save = crt_core::BnSave::load_world(&path, data);
    fs::remove_dir_all(dir).unwrap();
    imported_campaign(save.unwrap(), Start::default())
}

/// Encode the run, read it back and check that nothing changed.
fn resumed(game: &Session) -> Session<'static> {
    let (data, maps) = populated_catalog();
    let bytes = checkpoint::encode(data, game).unwrap();
    let next = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(checkpoint::encode(data, &next).unwrap(), bytes);
    next
}

/// Play the recorded commands from the start and compare the result.
fn replays(game: &Session) {
    let mut again = yard();
    again.replay(game.commands()).unwrap();
    assert_eq!(
        again.mission.homestead_report(),
        game.mission.homestead_report()
    );
    assert_eq!(
        serde_json::to_value(again.mission.world.snapshot().unwrap()).unwrap(),
        serde_json::to_value(game.mission.world.snapshot().unwrap()).unwrap()
    );
}

/// Selecting a site is free and tells the plan, the progress and the materials.
/// `>` goes on until the wall stands, without using the pack, in both
/// languages at both sizes. A save between two presses keeps the progress.
#[test]
fn the_panel_finishes_an_unfinished_construction() {
    let mut game = yard();
    game.replay("|4").unwrap();
    assert_eq!(game.homestead_info()["site"]["percent"], 50);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    shows(
        &game,
        &[
            (
                "> 계속   - 철거   50%   1350.00s",
                "> resume   - take down   50%   1350.00s",
            ),
            (
                "짓다 만 시설: constr_wall_half",
                "Unfinished: constr_wall_half",
            ),
            ("2x4 ×10, nail ×20", "2x4 ×10, nail ×20"),
            ("재료를 더 쓰지 않습니다.", "Needs no more materials."),
        ],
    );
    let carried = game.mission.world.instances().count();
    game.key('>').unwrap();
    assert_eq!(game.commands(), "|4>");
    assert_eq!(game.mission.world.elapsed_moves(), 60_000);
    shows(&game, &[("|4> 건설 계속", "|4> resume build")]);
    let mut game = resumed(&game);
    game.replay("|4>|4>").unwrap();
    let world = &game.mission.world;
    assert_eq!(world.map().at(WALL).unwrap().terrain.id, "t_wall_half");
    assert_eq!(world.elapsed_moves(), 135_000);
    assert_eq!(world.instances().count(), carried);
    shows(&game, &[("건설  완료", "Build  Done")]);
    replays(&game);
    resumed(&game);
}

/// Taking down needs a second `-`; any other key keeps the site, and a save
/// between the two keeps the question. The parts come to the survivor's feet.
#[test]
fn taking_down_asks_once_and_returns_the_materials() {
    let mut game = yard();
    game.replay("|4-").unwrap();
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    shows(
        &game,
        &[(
            "- 한 번 더: 철거   다른 키: 유지",
            "- again: take down   other key: keep",
        )],
    );
    game.key('4').unwrap();
    assert!(!game.homestead.confirm);
    assert!(game.mission.world.build_site(WALL).is_some());
    game.key('-').unwrap();
    let mut game = resumed(&game);
    assert!(game.homestead.confirm);
    game.key('-').unwrap();
    assert!(game.mission.world.build_site(WALL).is_none());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    let report = game.mission.homestead_report().unwrap();
    assert_eq!(report.reclaimed.unwrap().placed, 11);
    shows(
        &game,
        &[(
            "철거했습니다. 재료 11개를 발밑에 놓았습니다.",
            "Taken down. 11 items are at your feet.",
        )],
    );
    replays(&game);
    resumed(&game);
}

/// A site on a pit warns about the fall, and the fall is what BN does.
#[test]
fn taking_down_over_a_pit_warns_of_the_fall() {
    let mut game = yard();
    game.replay("|1-").unwrap();
    shows(
        &game,
        &[(
            "- 한 번 더: 철거 (구덩이에 떨어집니다)",
            "- again: take down (you will fall in)",
        )],
    );
    game.key('-').unwrap();
    assert_eq!(
        game.mission.world.trap_event().unwrap().outcome,
        TrapOutcome::Misfire
    );
    replays(&game);
    resumed(&game);
}

/// A paused job of CRT and a site share `>`. With the site selected `>` works
/// on the site; elsewhere it goes on with the job, and the recorded command
/// names the direction so that a replay does the same.
#[test]
fn a_paused_job_and_a_site_keep_their_own_commands() {
    let mut game = yard();
    // The first `.` ends the search, the second starts the work.
    game.replay("|8b/constr_chair..").unwrap();
    assert!(game.mission.world.current_build().is_some());
    let paused = game.mission.world.elapsed_moves();
    game.replay("|4>").unwrap();
    assert!(game.commands().ends_with("|4>"));
    assert!(game.mission.world.current_build().is_some());
    assert_eq!(game.mission.world.elapsed_moves(), paused + 60_000);
    game.replay("|8>").unwrap();
    assert!(game.commands().ends_with("|8>"), "{}", game.commands());
    replays(&game);
    resumed(&game);
}

/// A plan that CRT cannot build shows the reason and offers only taking down.
#[test]
fn a_site_without_a_plan_tells_the_reason() {
    let mut game = yard_with("tr_unfinished_construction", "constr_grave");
    game.replay("|4").unwrap();
    shows(
        &game,
        &[
            ("- 철거   50%", "- take down   50%"),
            (
                "이어서 지을 수 없는 시설입니다. 철거만 됩니다.",
                "Cannot be finished yet. Only taking down works.",
            ),
        ],
    );
}

/// BN tries the trap under a site. A telepad that misfires throws the
/// survivor away from the square, and that report must still save and load.
#[test]
fn a_telepad_under_a_site_can_throw_the_survivor_away() {
    let mut game = yard_with("tr_telepad", "constr_wall_half");
    let start = game.mission.world.player();
    game.replay("|4--").unwrap();
    let world = &game.mission.world;
    assert_eq!(
        world.trap_event().unwrap().effect,
        Some(crt_core::TrapEffect::Teleported)
    );
    let player = world.player();
    assert!(player.x.abs_diff(start.x).max(player.y.abs_diff(start.y)) > 1);
    let mut game = resumed(&game);
    game.key('.').unwrap();
    resumed(&game);
}
