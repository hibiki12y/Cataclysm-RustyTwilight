use super::*;
use crate::{
    catalog::checkout::checkout,
    character::StartLocation,
    community::CommunityCatalog,
    overmap::{OterMatch, ScenarioStart, TerrainTarget},
    Calendar, Cell, Distance, MapSpec, Point, Survivor, Wave,
};
use serde_json::json;

fn field() -> Result<World<'static>> {
    let (data, maps) = checkout();
    let location = StartLocation {
        flags: ["ALLOW_OUTSIDE".into()].into(),
        absolute_place_location: Default::default(),
        targets: vec![TerrainTarget {
            name: "field".into(),
            matching: OterMatch::Type,
        }],
    };
    let (mut world, _) = World::new_scenario(
        data,
        maps,
        ScenarioStart {
            seed: 42,
            location: &location,
            bordered: false,
            map_extra: None,
            survivor: Survivor::new(data),
            wave: Wave::CURRENT,
        },
    )?;
    // Keep the sight lines free of any random vegetation.
    let dirt = Cell {
        terrain: data.terrain("t_dirt").unwrap(),
        furniture: None,
    };
    for dx in 0..=25 {
        for dy in [0, dx] {
            let at = offset(&world, dx, dy);
            world.map.rebuild_tile(at, dirt);
        }
    }
    world.clear_starting_monsters(world.player())?;
    world.enable_senses(Calendar::new(0, 12, 30)?)?;
    Ok(world)
}

fn offset(world: &World, x: u16, y: u16) -> Point {
    Point {
        x: world.player().x + x,
        y: world.player().y + y,
    }
}

fn camper() -> Result<World<'static>> {
    let mut world = field()?;
    world.enable_community(world.map().catalog().community_catalog()?)?;
    world.spawn_npc("survivor_camper", offset(&world, 4, 0))?;
    Ok(world)
}

/// Follow the camper's ordinary greeting, story and return links through
/// a real checkpoint. Approaching mid-chat must not unlock the trade.
#[test]
fn visible_chat_keeps_the_same_visit_and_price_after_approach_and_reload() -> Result<()> {
    let initial = camper()?;
    let mut world = initial.clone();
    let cost = u64::from(world.elapsed_cost(MOVES_PER_TURN));
    assert!(world.can_chat_at_distance(1));
    assert!(world.interact_npc(1, NpcAction::Open).is_err());
    assert!(world.talk_npc(1).is_err());
    assert_eq!(world.chat_at_distance(1, NpcAction::Open)?.elapsed, cost);
    assert_eq!(world.talking_to(), Some(1));
    assert!(world
        .npc(1)
        .unwrap()
        .features
        .talk
        .as_ref()
        .unwrap()
        .vars
        .is_empty());
    assert_eq!(world.chat_at_distance(1, NpcAction::Reply(0))?.elapsed, 0);
    let intro = world.conversation(1).unwrap();
    assert_eq!(intro.topic, "TALK_NPC_CAMPER_SURVIVOR_INTRO");
    assert_eq!(intro.replies[1].locked, Some(TalkLock::OutOfReach));
    assert_eq!(intro.replies[2].locked, Some(TalkLock::OutOfReach));
    world.npc_mut(1).position = offset(&world, 1, 0);
    let mut loaded = initial;
    loaded.restore_snapshot(&world.snapshot()?, |_| unreachable!())?;
    assert_eq!(loaded.conversation(1), Some(intro));
    assert!(loaded.can_chat_at_distance(1));
    assert!(loaded.interact_npc(1, NpcAction::Reply(1)).is_err());
    assert!(loaded.chat_at_distance(1, NpcAction::Reply(1)).is_err());
    loaded.chat_at_distance(1, NpcAction::Reply(0))?;
    assert_eq!(
        loaded.conversation(1).unwrap().topic,
        "TALK_NPC_CAMPER_SURVIVOR_STORY"
    );
    loaded.chat_at_distance(1, NpcAction::Reply(0))?;
    assert_eq!(
        loaded.conversation(1).unwrap().topic,
        "TALK_NPC_CAMPER_SURVIVOR_INTRO"
    );
    assert!(
        loaded
            .chat_at_distance(1, NpcAction::Leave)?
            .talk
            .unwrap()
            .ended
    );
    assert_eq!(loaded.elapsed_moves(), cost);
    assert_eq!(loaded.talking_to(), None);
    assert!(!loaded.can_chat_at_distance(1));
    assert!(loaded.chat_at_distance(1, NpcAction::Open).is_err());
    loaded.interact_npc(1, NpcAction::Open)?;
    loaded.interact_npc(1, NpcAction::Reply(0))?;
    assert!(loaded.conversation(1).unwrap().replies[1].locked.is_none());
    Ok(())
}

/// The first line and a later topic both try to give a free item. Compare
/// the complete saved state before and after every refused action.
#[test]
fn distant_topics_cannot_apply_speaker_or_reply_effects() -> Result<()> {
    let rules = CommunityCatalog::from_json(&json!([
        {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
        {"type":"npc_class","id":"helper","name":"helper","job_description":"I help."},
        {"type":"npc","id":"guide","class":"helper","faction":"camp","chat":"TALK_GUIDE"},
        {"type":"talk_topic","id":"TALK_GUIDE","dynamic_line":"Hello.",
         "speaker_effect":{"effect":{"u_buy_item":"rock"}}, "responses":[
            {"text":"Trade","topic":"TALK_DONE","effect":"start_trade"},
            {"text":"Train","topic":"TALK_TRAIN"},
            {"text":"Free","topic":"TALK_DONE","effect":{"u_buy_item":"rock"}},
            {"text":"Offer","topic":"TALK_DONE","effect":{"u_sell_item":"rock"}},
            {"text":"Follow","topic":"TALK_DONE","effect":"follow"},
            {"text":"Work","topic":"TALK_DONE","effect":"assign_mission"},
            {"text":"Report","topic":"TALK_DONE","effect":"mission_reward"},
            {"text":"Equipment","topic":"TALK_DONE","effect":"give_equipment"},
            {"text":"Gift","topic":"TALK_GIFT"},
            {"text":"Roll","trial":{"type":"LIE","difficulty":100},
             "success":{"topic":"TALK_DONE"},"failure":{"topic":"TALK_DONE","effect":"hostile"}},
            {"text":"Bye","topic":"TALK_DONE"}
        ]},
        {"type":"talk_topic","id":"TALK_GIFT","dynamic_line":"Here.",
         "speaker_effect":{"effect":{"u_buy_item":"rock"}}}
    ]).to_string())?;
    let mut world = field()?;
    world.enable_community(&rules)?;
    world.spawn_npc("guide", offset(&world, 4, 0))?;
    let before = world.carried_count("rock");
    let report = world.chat_at_distance(1, NpcAction::Open)?;
    assert!(report.received.is_empty());
    assert_eq!(world.carried_count("rock"), before);
    let state = serde_json::to_value(world.snapshot()?)?;
    let view = world.conversation(1).unwrap();
    assert_eq!(view.replies.len(), 11);
    for (index, reply) in view.replies[..10].iter().enumerate() {
        assert_eq!(reply.locked, Some(TalkLock::OutOfReach), "{}", reply.text);
        assert!(world.chat_at_distance(1, NpcAction::Reply(index)).is_err());
    }
    for action in [
        NpcAction::Talk,
        NpcAction::Open,
        NpcAction::Buy("rock".into()),
        NpcAction::Follow,
        NpcAction::AskTraining,
        NpcAction::ClaimVictory,
    ] {
        assert!(world.chat_at_distance(1, action.clone()).is_err());
        assert!(world.interact_npc(1, action).is_err());
    }
    assert_eq!(serde_json::to_value(world.snapshot()?)?, state);
    assert!(
        world
            .chat_at_distance(1, NpcAction::Reply(10))?
            .talk
            .unwrap()
            .ended
    );
    assert_eq!(world.talking_to(), None);
    Ok(())
}

/// Circle distance, a wall and changing floors must all gate a live
/// conversation, including an old choice sent after the target was lost.
#[test]
fn distant_chat_rechecks_visibility_on_every_turn_and_on_restore() -> Result<()> {
    let mut world = camper()?;
    world.npc_mut(1).position = offset(&world, 18, 18);
    assert!(!world.can_chat_at_distance(1));
    world.distance = Distance::Square;
    assert!(world.can_chat_at_distance(1));
    world.distance = Distance::Circular;
    world.npc_mut(1).position = offset(&world, 24, 0);
    assert!(world.can_chat_at_distance(1));
    let initial = world.clone();
    world.chat_at_distance(1, NpcAction::Open)?;
    let mut far = world.clone();
    far.npc_mut(1).position = offset(&far, 25, 0);
    assert!(far.can_see(far.npc(1).unwrap().position));
    assert!(!far.can_chat_at_distance(1));
    let mut valid = initial.clone();
    valid.restore_snapshot(&world.snapshot()?, |_| unreachable!())?;
    assert_eq!(valid.conversation(1), world.conversation(1));
    let mut loaded = initial;
    let error = loaded
        .restore_snapshot(&far.snapshot()?, |_| unreachable!())
        .unwrap_err();
    assert!(
        matches!(
            error.downcast_ref::<SaveFault>(),
            Some(SaveFault::Conversation(_))
        ),
        "{error:#}"
    );
    let mut other = world.clone();
    other.npc_mut(1).zone = "another-floor".into();
    assert!(!other.can_chat_at_distance(1));
    let wall = Cell {
        terrain: world.map().catalog().terrain("t_wall").unwrap(),
        furniture: None,
    };
    let at = offset(&world, 1, 0);
    world.map.rebuild_tile(at, wall);
    world.refresh_senses();
    for blocked in [&mut world, &mut far] {
        assert_eq!(blocked.talking_to(), None);
        assert_eq!(blocked.conversation(1), None);
        assert!(blocked.chat_at_distance(1, NpcAction::Reply(0)).is_err());
        blocked.advance_time(MOVES_PER_TURN)?;
        assert!(!blocked.npc(1).unwrap().distant_chat());
    }
    Ok(())
}

/// Put the camper on the west map's last column. The player can see the
/// camper from 25 squares away, but can speak from only 24. Closing a
/// curtain or changing floors must also invalidate the previously open talk.
#[test]
fn parked_chat_uses_absolute_range_and_current_sight() -> Result<()> {
    use std::sync::Arc;

    let mut world = camper()?;
    let data = world.map.catalog();
    let dirt = Cell {
        terrain: data.terrain("t_dirt").unwrap(),
        furniture: None,
    };
    let speaker = Point { x: 119, y: 60 };
    world.map.rebuild_tile(speaker, dirt);
    Arc::make_mut(world.map.native.as_mut().unwrap())
        .sky
        .clear();
    world.npc_mut(1).position = speaker;
    let mut east = crate::Map::from_cells(data, 120, 120, vec![dirt; 120 * 120]);
    east.native = world.map.native.clone();
    Arc::make_mut(east.native.as_mut().unwrap()).origin[0] += 120;
    let landing = Point { x: 23, y: 60 };
    world.enter_zone_at("east", Some(World::new(east, landing)?), landing)?;
    let (_, maps) = checkout();
    let visible = |w: &World| {
        w.visible_edge_creatures(maps).into_iter().any(|s| {
            s.at == [-1, 60]
                && matches!(s.subject, crate::EdgeSubject::Resident(npc) if npc.id == 1)
        })
    };
    assert!(visible(&world));
    assert!(world.can_chat_at_distance(1));
    world.chat_at_distance(1, NpcAction::Open)?;
    assert_eq!(world.talking_to(), Some(1));
    world.validate_distant_chat()?;
    let mut far = world.clone();
    far.player.x += 1;
    assert!(visible(&far));
    let mut above = world.clone();
    Arc::make_mut(above.map.native.as_mut().unwrap()).origin[2] += 1;
    world.map.rebuild_tile(
        Point { x: 5, y: 60 },
        Cell {
            terrain: data.terrain("t_curtains").unwrap(),
            furniture: None,
        },
    );
    world.refresh_senses();
    assert!(!visible(&world));
    for blocked in [&mut world, &mut above, &mut far] {
        assert!(!blocked.can_chat_at_distance(1));
        assert_eq!(blocked.talking_to(), None);
        assert!(blocked.conversation(1).is_none());
        assert!(blocked.validate_distant_chat().is_err());
        let before = blocked.elapsed_moves();
        assert!(blocked.chat_at_distance(1, NpcAction::Reply(0)).is_err());
        assert_eq!(blocked.elapsed_moves(), before);
    }
    world.advance_time(MOVES_PER_TURN)?;
    assert!(!world.npc(1).unwrap().distant_chat());
    Ok(())
}

/// A visible NPC alone must not opt a legacy game, a special contact,
/// an enemy or a corpse into scenario chat. Test the command as well as
/// the picker so a replay cannot bypass the target check.
#[test]
fn only_living_ordinary_speakers_in_a_scenario_can_open_distant_chat() -> Result<()> {
    let (data, _) = checkout();
    let spec: MapSpec = serde_json::from_value(json!({"rows":["......"],"fill_ter":"t_dirt"}))?;
    let mut legacy = World::new(spec.build(data)?, Point { x: 0, y: 0 })?;
    legacy.enable_wave(Wave::CURRENT)?;
    legacy.enable_senses(Calendar::new(0, 12, 30)?)?;
    legacy.enable_community(data.community_catalog()?)?;
    legacy.spawn_npc("survivor_camper", Point { x: 4, y: 0 })?;
    let refuse = |world: &mut World, id| {
        assert!(!world.can_chat_at_distance(id));
        assert!(world.chat_at_distance(id, NpcAction::Open).is_err());
        assert_eq!(world.elapsed_moves(), 0);
        assert_eq!(world.talking_to(), None);
    };
    assert!(legacy.can_see(legacy.npc(1).unwrap().position));
    refuse(&mut legacy, 1);
    let mut world = camper()?;
    assert!(world.can_chat_at_distance(1));
    refuse(&mut world, 0);
    let special = world.spawn_npc("refugee_beggar2", offset(&world, 3, 0))?;
    refuse(&mut world, special);
    world.npc_mut(1).hostile = true;
    refuse(&mut world, 1);
    world.npc_mut(1).hostile = false;
    world.npc_mut(1).hp = 0;
    refuse(&mut world, 1);
    Ok(())
}
