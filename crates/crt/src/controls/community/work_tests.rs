//! The orders that set a companion to work, as a player gives them.
use crt_core::{
    community::{LaborKind, NpcAction},
    Direction, Survivor,
};

use crate::{
    client::tests::{checkout, shelter},
    controls::{
        panels::tests::{frames, reload},
        CommunityInput, CommunityMenu, CommunityReport, Session,
    },
    mission::{CampaignRules, Start},
};

/// What: a follower beside unsorted planks is offered sorting in both
/// languages, takes it up, shows it and stops it. Why: the orders must be
/// seen at 56x21 and 80x24 and reach the rules. How: press the keys of the
/// community screen and read the frames.
#[test]
fn a_companion_takes_and_stops_work_from_the_screen() {
    let (data, maps) = checkout();
    let start = Start {
        campaign: true,
        campaign_rules: CampaignRules::default(),
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut mission = start.build(data, Some(maps)).unwrap();
    let here = mission.world.player();
    let id = Direction::ALL
        .into_iter()
        .filter_map(|d| here.neighbor(d))
        .find_map(|at| mission.world.spawn_npc("refugee_UyenTran", at).ok())
        .expect("a free square");
    mission.world.interact_npc(id, NpcAction::Follow).unwrap();
    // The start may stand where nothing can lie, so look for two squares.
    let free: Vec<_> = Direction::ALL
        .into_iter()
        .filter_map(|d| here.neighbor(d))
        .filter(|&at| mission.world.npc(id).unwrap().position != at)
        .filter(|&at| mission.world.clone().place_item_by_id(at, "2x4", 1).is_ok())
        .collect();
    let world = &mut mission.world;
    world
        .add_loot_zone("LOOT_UNSORTED", free[0], free[0])
        .unwrap();
    world.add_loot_zone("LOOT_WOOD", free[1], free[1]).unwrap();
    // More than one trip, so that the work goes on after the first turn.
    world.place_item_by_id(free[0], "2x4", 40).unwrap();
    let mut game = Session::new(mission);
    let at = CommunityMenu::neighbors(&game.mission.world)
        .position(|n| n.id == id)
        .unwrap();
    // The order closes the screen, so each look opens it again.
    let open = |game: &mut Session| {
        game.key('"').unwrap();
        for _ in 0..at {
            game.key(']').unwrap();
        }
    };
    open(&mut game);
    for frame in frames(&game) {
        assert!(
            frame.contains("5 Sort items") || frame.contains("5 물품 정리"),
            "{frame}"
        );
    }
    // The number picks the order and the period gives it.
    game.replay("5.").unwrap();
    assert_eq!(game.mission.world.resident_labor(id), Some(LaborKind::Sort));
    open(&mut game);
    for frame in frames(&game) {
        assert!(
            frame.contains("9 Stop work") || frame.contains("9 작업 중지"),
            "{frame}"
        );
    }
    game.replay("9.").unwrap();
    assert_eq!(game.mission.world.resident_labor(id), None);
}

/// What: all five new resident labor orders (`#`, `$`, `%`, `&`, `^`) render
/// together cleanly in Korean and English at 56x21 and 80x24 and assigning
/// `^` starts `LaborKind::Build`. Why: `ui-multi-work-gather`,
/// `ui-multi-work-build`, and `#175` item 4. How: build a small deterministic
/// field with rock, log, corpse, blueprint, and tools, open the community
/// screen, assert every label fits, and assign `^`.
#[test]
fn new_labor_orders_render_and_assign_from_the_screen() {
    use crt_core::{community::Handover, Calendar, MapSpec, Point, Wave, World};
    use serde_json::json;

    let (data, maps) = checkout();
    let start = Start {
        campaign: true,
        campaign_rules: CampaignRules::default(),
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mission = start.build(data, Some(maps)).unwrap();
    let mut game = Session::new(mission);
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [
            "............",
            "............",
            "............",
            ".......R....",
            "............",
            "............",
            "............"
        ],
        "fill_ter": "t_dirt",
        "terrain": { "R": "t_rock" }
    }))
    .unwrap();
    let noon = Calendar::new(20, 12, 14).unwrap();
    let at = |x, y| Point { x, y };
    let mut world = World::new(spec.build(data).unwrap(), at(1, 3)).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    world.enable_senses(noon).unwrap();
    world.enable_settlement(noon).unwrap();
    world.enable_environment(noon, 42).unwrap();
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    world.enable_lifecycle(3).unwrap();
    world.enable_corpse_decay().unwrap();
    world.enable_death_effects().unwrap();
    world.enable_death_spawns().unwrap();
    world.enable_death_blasts().unwrap();
    world
        .enable_community(data.community_catalog().unwrap())
        .unwrap();
    world
        .enable_vehicles(data.vehicle_catalog().unwrap(), noon)
        .unwrap();
    world.set_manual_pickup(true);
    let id = world.spawn_npc("refugee_UyenTran", at(2, 3)).unwrap();
    world.interact_npc(id, NpcAction::Follow).unwrap();
    // Give the companion a knife and scalpel while standing beside them.
    let drop_pos = Direction::ALL
        .into_iter()
        .filter_map(|d| world.player().neighbor(d))
        .find(|&p| world.npc(id).unwrap().position != p && world.map().standing_cost(p).is_some())
        .unwrap();
    let pack = world.place_single_by_id(drop_pos, "backpack").unwrap();
    world.set_manual_pickup(false);
    let got_pack = world.apply(crt_core::Action::Pickup(pack));
    assert!(
        matches!(
            got_pack,
            crt_core::Outcome::PickedUp(_)
                | crt_core::Outcome::Worn(_)
                | crt_core::Outcome::Wielded(_)
        ),
        "{got_pack:?}"
    );
    if world.load().storage_ml < 15_000 {
        world.apply(crt_core::Action::ToggleInstance(pack));
    }
    world.set_manual_pickup(true);
    for tool in ["knife_butcher", "scalpel"] {
        let item = world.place_single_by_id(drop_pos, tool).unwrap();
        let got = world.apply(crt_core::Action::Pickup(item));
        assert!(
            matches!(
                got,
                crt_core::Outcome::PickedUp(_) | crt_core::Outcome::Wielded(_)
            ),
            "{tool}: {got:?}"
        );
        world.give_companion(id, item, Handover::Carry).unwrap();
    }
    // Kill a dog into a corpse beside the player for Butcher and Dissect.
    world.spawn_monster(at(1, 2), "mon_dog").unwrap();
    for _ in 0..200 {
        if world.monsters().is_empty() {
            break;
        }
        let target = world.monsters()[0].position;
        let here = world.player();
        let dir = Direction::ALL
            .into_iter()
            .min_by_key(|&d| {
                here.neighbor(d).map_or(u32::MAX, |p| {
                    u32::from(p.x.abs_diff(target.x)) + u32::from(p.y.abs_diff(target.y))
                })
            })
            .unwrap();
        world.apply(crt_core::Action::Step(dir));
    }
    let corpse_pos = world.corpses().next().expect("a corpse").position;
    // Zones and stock for ChopPlanks, Mine, Butcher, Dissect, and Build.
    world
        .add_loot_zone("LOOT_CORPSE", corpse_pos, corpse_pos)
        .unwrap();
    world.add_loot_zone("MINING", at(7, 3), at(7, 3)).unwrap();
    world
        .add_loot_zone("LOOT_WOOD", at(7, 4), at(7, 4))
        .unwrap();
    world.place_item_by_id(at(7, 4), "log", 1).unwrap();
    let bp = world
        .add_loot_zone("CONSTRUCTION_BLUEPRINT", at(6, 1), at(6, 1))
        .unwrap();
    let options = data
        .loot_catalog()
        .unwrap()
        .blueprint("build_bulletin_board")
        .unwrap()
        .options(Default::default());
    world.set_loot_zone_options(bp, options).unwrap();
    world
        .add_loot_zone("LOOT_UNSORTED", at(4, 1), at(4, 1))
        .unwrap();
    world.place_item_by_id(at(4, 1), "2x4", 4).unwrap();
    world.place_item_by_id(at(4, 1), "nail", 8).unwrap();
    world.place_item_by_id(at(4, 1), "hammer", 1).unwrap();
    world.place_item_by_id(at(4, 1), "saw", 1).unwrap();
    world.place_item_by_id(at(4, 1), "ax", 1).unwrap();
    world.place_item_by_id(at(4, 1), "pickaxe", 1).unwrap();
    for _ in 0..20 {
        if CommunityMenu::neighbors(&world).any(|n| n.id == id) {
            break;
        }
        let target = world.npc(id).unwrap().position;
        let here = world.player();
        let dir = Direction::ALL
            .into_iter()
            .min_by_key(|&d| {
                here.neighbor(d).map_or(u32::MAX, |p| {
                    u32::from(p.x.abs_diff(target.x)) + u32::from(p.y.abs_diff(target.y))
                })
            })
            .unwrap();
        world.apply(crt_core::Action::Step(dir));
    }
    game.mission.world = world;
    let idx = CommunityMenu::neighbors(&game.mission.world)
        .position(|n| n.id == id)
        .unwrap();
    game.key('"').unwrap();
    for _ in 0..idx {
        game.key(']').unwrap();
    }
    for frame in frames(&game) {
        for (en, ko) in [
            ("# Chop planks", "# 널빤지 제작"),
            ("$ Mine", "$ 채광"),
            ("% Butcher", "% 시체 해체"),
            ("& Dissect", "& 해부"),
            ("^ Build", "^ 건설"),
        ] {
            assert!(
                frame.contains(en) || frame.contains(ko),
                "missing {en}/{ko}:\n{frame}"
            );
        }
    }
    game.replay("^.").unwrap();
    assert_eq!(
        game.mission.world.resident_labor(id),
        Some(LaborKind::Build)
    );
}

/// What: a game opens again after a talk with a hallucination. Why: the talk
/// left a report without any time in it, and the save check refused the game
/// for good. How: ask an imagined person about work and load the game, then do
/// the same with the report that releases before 0.218.0 have written.
#[test]
fn a_talk_with_a_hallucination_leaves_no_report() {
    let mut game = shelter();
    let world = &mut game.mission.world;
    let here = world.player();
    let id = Direction::ALL
        .into_iter()
        .filter_map(|d| here.neighbor(d))
        .find_map(|at| world.spawn_hallucination_npc(at).ok())
        .expect("a free square");
    let at = CommunityMenu::neighbors(world)
        .position(|n| n.id == id)
        .unwrap();
    game.key('"').unwrap();
    (0..at).for_each(|_| game.key(']').unwrap());
    game.key(CommunityInput::Guard.key()).unwrap();
    game.key('.').unwrap();
    assert!(!game.mission.world.npc(id).unwrap().alive());
    assert_eq!(game.mission.community_report(), None);
    reload(&game);

    let campaign = game.mission.campaign.as_mut().unwrap();
    campaign.community_report = Some(CommunityReport {
        id,
        input: CommunityInput::Guard,
        moves: 0,
        received: 0,
        learned: Vec::new(),
        completed: None,
        claim: None,
        message: String::new(),
    });
    assert_eq!(reload(&game).mission.community_report(), None);
}
