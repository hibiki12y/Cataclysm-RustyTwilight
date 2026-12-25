//! Constructions with a handler of BN, through the keys of the build menu.

use super::*;
use crate::checkpoint;
use crt_core::{overmap::LevelCoord, overmap::RegionCoord, Calendar};

const SITE: Point = Point { x: 3, y: 2 };

/// A small plot with the player at (2,2) and `site` on the square east of it.
fn plot(site: (&str, &str), skill: u8, items: &[(&str, u32)]) -> World<'static> {
    let (data, _) = populated_catalog();
    let (kind, id) = site;
    let map: MapSpec = serde_json::from_value(serde_json::json!({
        "rows": [".....", ".....", "...X.", ".....", "....."],
        "fill_ter": "t_floor",
        "terrain": if kind == "t" { serde_json::json!({"X": id}) } else { serde_json::json!({}) },
        "furniture": if kind == "f" { serde_json::json!({"X": id}) } else { serde_json::json!({}) },
    }))
    .unwrap();
    let mut world = World::new(map.build(data).unwrap(), Point { x: 2, y: 2 }).unwrap();
    world.enable_wave(crt_core::Wave::CURRENT).unwrap();
    let mut profile = campaign(None).mission.character().unwrap().clone();
    profile.skills.insert("fabrication".into(), skill);
    world.set_survivor(profile.survivor(data)).unwrap();
    world.seed_combat(42);
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    world.enable_lifecycle(42).unwrap();
    world.enable_training(&profile).unwrap();
    world.enable_settlement(Calendar::default()).unwrap();
    world.enable_ranged().unwrap();
    world.enable_traps(7).unwrap();
    for &(name, count) in items {
        for _ in 0..count {
            world
                .give_starting_item(data.item_kind(name).unwrap())
                .unwrap();
        }
    }
    world
}

fn session(world: World<'static>) -> Session<'static> {
    let mut game = campaign(None).mission;
    game.world = world;
    Session::new(game)
}

fn resumed(game: &Session) -> Session<'static> {
    let (data, maps) = populated_catalog();
    let bytes = checkpoint::encode(data, game).unwrap();
    let next = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(checkpoint::encode(data, &next).unwrap(), bytes);
    next
}

fn resumed_plot_checked(
    game: &Session,
    base: impl Fn() -> World<'static>,
    check_links: bool,
) -> Session<'static> {
    let snap = game.mission.world.snapshot().unwrap();
    let bytes = serde_json::to_vec(&snap).unwrap();
    let snap: crt_core::WorldSnapshot = serde_json::from_slice(&bytes).unwrap();
    let ground = LevelCoord::surface(RegionCoord::new(0, 0)).zone_id();
    let mut restored = base();
    restored
        .restore_snapshot(&snap, |id| {
            if id == ground {
                Ok(base())
            } else {
                anyhow::bail!("unexpected generated floor {id}")
            }
        })
        .unwrap();
    if check_links {
        restored.validate_layered_zones().unwrap();
    }
    assert_eq!(
        serde_json::to_vec(&restored.snapshot().unwrap()).unwrap(),
        bytes
    );
    session(restored)
}

fn resumed_plot(game: &Session, base: impl Fn() -> World<'static>) -> Session<'static> {
    resumed_plot_checked(game, base, true)
}

/// Choose `id` for the square to the east and work until it is done.
fn build(mut game: Session<'static>, id: &str) -> Session<'static> {
    game.replay(&format!("|6b/{id}.")).unwrap();
    game.key('.').unwrap();
    assert!(game.mission.homestead_report().unwrap().completed);
    game
}

/// The square west of the survivor of [`imported`].
const WEST: Point = Point { x: 64, y: 65 };

/// A campaign from a BN save, which can be saved and loaded: the survivor on a
/// floor with `terrain` (and maybe `furniture` and items) on the square west.
pub(super) fn imported(
    terrain: &str,
    furniture: Option<&str>,
    ground: &[serde_json::Value],
) -> Session<'static> {
    use std::{
        fs,
        sync::atomic::{AtomicUsize, Ordering},
    };
    static N: AtomicUsize = AtomicUsize::new(0);
    let (data, _) = populated_catalog();
    let dir = std::env::temp_dir().join(format!(
        "crt-special-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(dir.join("maps/-1.-1.0")).unwrap();
    let survivor = serde_json::json!({"turn":43200,"player":{
        "id":1,"name":"Kai","abs_pos":[-7,-7,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
        "stamina":8000,"skills":{"fabrication":2},"worn":[{"typeid":"backpack"}],
        "inv":[{"typeid":"ax"},{"typeid":"saw"}]
    }});
    let map = serde_json::json!([{"version":30,"coordinates":[-1,-1,0],
        "terrain":[["t_dirt",64],terrain,["t_dirt",79]],
        "furniture": furniture.map(|f| serde_json::json!([[4,5,f]])).unwrap_or_else(|| serde_json::json!([])),
        "items": if ground.is_empty() { serde_json::json!([]) } else { serde_json::json!([4, 5, ground]) },
    }]);
    let path = dir.join("kai.sav");
    fs::write(&path, format!("# version 30\n{survivor}")).unwrap();
    fs::write(dir.join("maps/-1.-1.0/-1.-1.0.map"), map.to_string()).unwrap();
    let save = crt_core::BnSave::load_world(&path, data);
    fs::remove_dir_all(dir).unwrap();
    imported_campaign(save.unwrap(), Start::default())
}

fn terrain<'s>(game: &'s Session, p: Point) -> &'s str {
    &game.mission.world.map().at(p).unwrap().terrain.id
}

fn count(game: &Session, id: &str) -> u32 {
    let world = &game.mission.world;
    let (data, _) = populated_catalog();
    let at = |p| {
        world
            .items_at(p)
            .iter()
            .filter(|&&(kind, _)| data.item_kind(id) == Some(kind))
            .map(|&(_, n)| n)
            .sum::<u32>()
    };
    at(world.player()) + at(SITE)
}

/// What: a trunk becomes planks, a job with no components that only its
/// handler pays out. How: start it, save and load while the job is unfinished,
/// go on until it is done and count the planks at the square and the player.
#[test]
fn chopping_a_trunk_gives_planks_after_a_save_in_the_middle() {
    let mut game = imported("t_trunk", None, &[]);
    game.replay("|4b/constr_chop_trunk..").unwrap();
    assert!(!game.mission.homestead_report().unwrap().completed);
    let mut game = resumed(&game);
    for _ in 0..12 {
        if game.mission.homestead_report().unwrap().completed {
            break;
        }
        game.replay("|4>").unwrap();
    }
    assert!(game.mission.homestead_report().unwrap().completed);
    let world = &game.mission.world;
    assert_eq!(world.map().at(WEST).unwrap().terrain.id, "t_dirt");
    let (data, _) = populated_catalog();
    let planks = data.item_kind("2x4").unwrap();
    let found: u32 = [WEST, world.player()]
        .into_iter()
        .flat_map(|p| world.items_at(p))
        .filter(|&&(kind, _)| kind == planks)
        .map(|&(_, n)| n)
        .sum();
    assert!(found >= 4, "{found}");
    resumed(&game);
}

/// What: the curtains of a boarded window come back to the player, with the
/// news of it on the screen.
#[test]
fn boarding_a_curtained_window_returns_the_curtains() {
    let items = [("hammer", 1), ("2x4", 4), ("nail", 1)];
    let world = plot(("t", "t_window_domestic"), 2, &items);
    let game = build(session(world), "constr_window_boarded_curtains");
    assert_eq!(terrain(&game, SITE), "t_window_boarded");
    assert_eq!(count(&game, "sheet"), 2);
    assert_eq!(count(&game, "string_36"), 1);
    shows(
        &game,
        &[(
            "창을 막고 커튼과 봉을 거두었습니다.",
            "Window boarded. The curtains are yours.",
        )],
    );
}

/// What: the two zero-time marks put their mark on the square, the mark stays
/// after a save and load, and a marked square is refused. How: mark, reload,
/// then ask for the other mark there.
#[test]
fn firewood_and_practice_marks_stay_and_refuse_a_second_mark() {
    for (id, trap) in [
        ("constr_firewood_source", "tr_firewood_source"),
        ("constr_practice_target", "tr_practice_target"),
    ] {
        let mut game = imported("t_floor", None, &[]);
        game.replay(&format!("|4b/{id}..")).unwrap();
        let mut game = resumed(&game);
        assert_eq!(game.mission.world.known_trap(WEST).unwrap().id, trap);
        game.replay("|4b/constr_firewood_source.").unwrap();
        shows(
            &game,
            &[(
                "작업할 칸에 함정이 있습니다.",
                "There is a trap on the site.",
            )],
        );
        assert!(game.key('.').is_err());
    }
}

/// What: a grave over a shallow pit buries and leaves a new grave.
#[test]
fn a_shallow_grave_covers_the_pit() {
    let items = [("hammer", 1), ("shovel", 1), ("rock", 20)];
    let world = plot(("t", "t_pit_shallow"), 0, &items);
    let game = build(session(world), "constr_shallow_grave");
    assert_eq!(terrain(&game, SITE), "t_grave_new");
}

/// The plot as the ground floor of a region, with an empty floor above that
/// the player has seen when `above` is set.
fn floors(mut world: World<'static>, above: bool) -> (World<'static>, String) {
    let region = RegionCoord::new(0, 0);
    let ground = LevelCoord::surface(region).zone_id();
    let upper = LevelCoord { region, z: 1 }.zone_id();
    assert_eq!(world.active_zone(), ground);
    if above {
        let empty = plot(("t", "t_floor"), 0, &[]);
        world.enter_zone(&upper, Some(empty)).unwrap();
        world.enter_zone(&ground, None).unwrap();
    }
    (world, upper)
}

/// What: the second step of wooden stairs joins both floors, and builds the
/// floor above where the player has not been. How: build with no floor above,
/// save, climb up and down by the stair keys and save upstairs.
#[test]
fn finishing_wooden_stairs_joins_the_floor_above() {
    let items = [("hammer", 1), ("saw", 1), ("wood_panel", 4), ("nail", 1)];
    let make = || plot(("t", "t_wood_stairs_up_half"), 6, &items);

    let (world, upper) = floors(make(), false);
    let ground = world.active_zone().to_owned();
    let game = build(session(world), "constr_wood_stairs_up");
    assert_eq!(terrain(&game, SITE), "t_wood_stairs_up");
    assert!(game.mission.world.is_bare_floor(&upper));
    let mut game = resumed_plot(&game, make);
    game.replay("6]").unwrap();
    assert_eq!(game.mission.world.active_zone(), upper);
    assert_eq!(terrain(&game, SITE), "t_wood_stairs_down");
    assert_eq!(terrain(&game, Point { x: 1, y: 1 }), "t_flat_roof");
    let mut game = resumed_plot(&game, make);
    game.key('[').unwrap();
    assert_eq!(game.mission.world.active_zone(), ground);
    assert_eq!(game.mission.world.player(), SITE);

    let (world, upper) = floors(make(), true);
    let game = build(session(world), "constr_wood_stairs_up");
    assert_eq!(terrain(&game, SITE), "t_wood_stairs_up");
    let above = game
        .mission
        .world
        .zone_map(&upper)
        .unwrap()
        .at(SITE)
        .unwrap();
    assert_eq!(above.terrain.id, "t_wood_stairs_down");
}

/// What: a stair down from unvisited ground reaches solid rock that the save
/// keeps. How: dig it, go down by the stair key and save below.
#[test]
fn digging_stairs_makes_the_floor_below() {
    let items = [
        ("shovel", 1),
        ("saw", 1),
        ("hammer", 1),
        ("pickaxe", 1),
        ("stick_long", 4),
        ("rope_30", 1),
    ];
    let region = RegionCoord::new(0, 0);
    let cellar = LevelCoord { region, z: -1 }.zone_id();
    let make = || plot(("t", "t_dirt"), 8, &items);
    let (world, _) = floors(make(), false);
    let game = build(session(world), "constr_dig_downstair");
    assert_eq!(terrain(&game, SITE), "t_stairs_down");
    let mut game = resumed_plot(&game, make);
    game.replay("6[").unwrap();
    assert_eq!(game.mission.world.active_zone(), cellar);
    assert_eq!(terrain(&game, SITE), "t_stairs_up");
    assert_eq!(terrain(&game, Point { x: 1, y: 1 }), "t_rock");
    let mut game = resumed_plot(&game, make);
    game.key(']').unwrap();
    assert_eq!(game.mission.world.elevation(), 0);
}

/// What: mining down through rock makes a solid rock cellar, and mining up
/// from rock joins a visited floor above. How: build `constr_mine_downstair`
/// and `constr_mine_upstair` through the build menu, save, and climb `[`/`]`.
#[test]
fn mining_stairs_joins_rock_floors() {
    let items = [
        ("shovel", 1),
        ("saw", 1),
        ("hammer", 1),
        ("pickaxe", 1),
        ("hat_hard", 1),
        ("stick_long", 12),
        ("rope_30", 2),
    ];
    let east_of_site = Point {
        x: SITE.x + 1,
        y: SITE.y,
    };
    let region = RegionCoord::new(0, 0);
    let ground = LevelCoord::surface(region).zone_id();
    let cellar = LevelCoord { region, z: -1 }.zone_id();
    let make = || plot(("t", "t_rock_floor"), 8, &items);
    let (world, _) = floors(make(), false);
    let game = build(session(world), "constr_mine_downstair");
    assert_eq!(terrain(&game, SITE), "t_stairs_down");
    let mut game = resumed_plot(&game, make);
    game.replay("6[").unwrap();
    assert_eq!(game.mission.world.active_zone(), cellar);
    assert_eq!(terrain(&game, SITE), "t_stairs_up");
    assert_eq!(terrain(&game, Point { x: 1, y: 1 }), "t_rock");
    let game = build(game, "constr_mine_upstair");
    assert_eq!(terrain(&game, east_of_site), "t_stairs_up");
    let mut game = resumed_plot(&game, make);
    game.replay("6]").unwrap();
    assert_eq!(game.mission.world.active_zone(), ground);
    assert_eq!(game.mission.world.player(), east_of_site);
    assert_eq!(terrain(&game, east_of_site), "t_stairs_down");
}

/// What: a low end of a ramp makes its counterpart upstairs, and the high end
/// asks for it beside the square.
#[test]
fn a_wooden_ramp_reaches_the_floor_above() {
    let items = [
        ("hammer", 1),
        ("saw", 1),
        ("wood_sheet", 1),
        ("2x4", 10),
        ("nail", 1),
    ];
    let (world, upper) = floors(plot(("t", "t_floor"), 2, &items), true);
    let mut game = session(world);
    game.replay("|6b/constr_wooden_ramp_high.").unwrap();
    shows(
        &game,
        &[(
            "경사로 낮은 쪽 옆에 지어야 합니다.",
            "Build it next to a low end of a ramp.",
        )],
    );
    assert!(game.key('.').is_err());
    game.key('|').unwrap();
    let game = build(game, "constr_wooden_ramp_low");
    assert_eq!(terrain(&game, SITE), "t_ramp_up_low");
    let above = game
        .mission
        .world
        .zone_map(&upper)
        .unwrap()
        .at(SITE)
        .unwrap();
    assert_eq!(above.terrain.id, "t_ramp_down_low");

    let make = || plot(("t", "t_floor"), 2, &items);
    let (world, upper) = floors(make(), false);
    let game = build(session(world), "constr_wooden_ramp_low");
    assert_eq!(terrain(&game, SITE), "t_ramp_up_low");
    assert!(game.mission.world.is_bare_floor(&upper));
    let game = resumed_plot_checked(&game, make, false);
    let above = game
        .mission
        .world
        .zone_map(&upper)
        .unwrap()
        .at(SITE)
        .unwrap();
    assert_eq!(above.terrain.id, "t_ramp_down_low");
}

/// What: a game from before these rules has no such rows in its menu.
#[test]
fn an_older_game_offers_none_of_them() {
    let (data, _) = populated_catalog();
    let mut world = World::new(
        serde_json::from_value::<MapSpec>(serde_json::json!({
            "rows": ["..."], "fill_ter": "t_floor"
        }))
        .unwrap()
        .build(data)
        .unwrap(),
        Point { x: 0, y: 0 },
    )
    .unwrap();
    world
        .enable_wave(crt_core::Wave::of_release("0.209.0").unwrap())
        .unwrap();
    assert_eq!(world.special_builds().count(), 0);
    let new = plot(("t", "t_floor"), 0, &[]);
    assert!(new.special_builds().count() > 10);
}

/// What: the metal compactor is in the nearby work list and presses what lies
/// on it. How: pick the lump of steel row with the keys, then save and load.
#[test]
fn the_nearby_work_list_presses_metal_in_a_compactor() {
    let scraps = vec![serde_json::json!({"typeid":"scrap"}); 400];
    let mut game = imported("t_floor", Some("f_recycler"), &scraps);
    game.key('\'').unwrap();
    // The work list has its own key line, so `shows` does not fit it.
    for language in [Language::Ko, Language::En] {
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let screen = sized_frame(&game, language, cols, rows);
            let name = language.text("금속 압착", "Compact metal");
            assert!(screen.contains(name), "{screen}");
            assert!(screen.contains("lump"), "{screen}");
        }
    }
    game.replay("/lump of steel\n.").unwrap();
    let game = resumed(&game);
    let (data, _) = populated_catalog();
    let at = |id: &str| {
        let kind = data.item_kind(id).unwrap();
        game.mission
            .world
            .items_at(WEST)
            .iter()
            .filter(|&&(k, _)| k == kind)
            .map(|&(_, n)| n)
            .sum::<u32>()
    };
    assert!(at("steel_lump") > 0);
    assert!(at("scrap") < 400);
}

/// What: a job that is finished with the resume key still tells what its
/// handler did. How: board a curtained window, which takes two presses.
#[test]
fn a_resumed_job_tells_its_news() {
    let mut game = imported("t_window_domestic", None, &[]);
    let (data, _) = populated_catalog();
    for name in ["hammer", "nail"] {
        let kind = data.item_kind(name).unwrap();
        game.mission.world.give_starting_item(kind).unwrap();
    }
    for _ in 0..4 {
        let kind = data.item_kind("2x4").unwrap();
        game.mission.world.give_starting_item(kind).unwrap();
    }
    game.replay("|4b/constr_window_boarded_curtains..").unwrap();
    assert!(!game.mission.homestead_report().unwrap().completed);
    game.replay("|4>").unwrap();
    assert!(game.mission.homestead_report().unwrap().completed);
    shows(
        &game,
        &[(
            "창을 막고 커튼과 봉을 거두었습니다.",
            "Window boarded. The curtains are yours.",
        )],
    );
}
