//! Exercise conversation, orders and trade through normal terminal keys.

use super::*;
use crt_core::community::{CommunityCatalog, Duty, QuestStatus};

fn neighbors(templates: &[&str]) -> Session<'static> {
    let mut game = campaign(None).mission;
    let (data, _) = populated_catalog();
    static COMMUNITY: OnceLock<CommunityCatalog> = OnceLock::new();
    let catalog = COMMUNITY.get_or_init(|| CommunityCatalog::load(data.source().unwrap()).unwrap());
    let map: MapSpec = serde_json::from_value(serde_json::json!({
        "rows":[".....",".....",".....",".....","....."], "fill_ter":"t_floor"
    }))
    .unwrap();
    let mut world = World::new(map.build(data).unwrap(), Point { x: 2, y: 2 }).unwrap();
    let mut profile = game.character().unwrap().clone();
    profile.skills.insert("survival".into(), 1);
    world.set_survivor(profile.survivor(data)).unwrap();
    world.enable_training(&profile).unwrap();
    world.enable_needs().unwrap();
    world.enable_community(catalog).unwrap();
    for (&template, dir) in
        templates
            .iter()
            .zip([Direction::East, Direction::South, Direction::West])
    {
        world
            .spawn_npc(template, world.player().neighbor(dir).unwrap())
            .unwrap();
    }
    game.world = world;
    Session::new(game)
}

/// Select the second neighbor, accept a real BN job and confirm that the
/// quest reward and learned recipe match when replaying only paid inputs.
#[test]
fn mission_handover_uses_the_selected_npc_and_survivor_skills() {
    let mut game = neighbors(&["survivor_camper", "NPC_evac_shelter_survivor"]);
    game.mission
        .world
        .place_item_by_id(Point { x: 2, y: 3 }, "cattail_stalk", 20)
        .unwrap();
    let initial = game.mission.clone();
    game.replay("\" ]m").unwrap();
    screens(&game, |lang, screen| {
        for label in [
            "2/2",
            "cattail_stalk",
            lang.text("의뢰", "Mission"),
            lang.text("일시 정지", "PAUSED"),
        ] {
            assert!(screen.contains(label), "{screen}");
        }
    });
    game.replay("jka.\"]c.").unwrap();
    let report = game.mission.community_report().unwrap();
    assert_eq!(report.id, 2);
    assert_eq!(report.learned, ["cattail_jelly"]);
    assert_eq!(
        game.mission
            .world
            .npc(2)
            .unwrap()
            .quest
            .as_ref()
            .unwrap()
            .status,
        QuestStatus::Completed
    );
    assert_eq!(game.mission.world.elapsed_moves(), 200);
    let mut replay = Session::new(initial);
    replay.replay(game.commands()).unwrap();
    assert_eq!(replay.mission.community_report(), Some(report));
    assert!(replay.mission.world.learned_from_npcs("cattail_jelly"));
}

/// A rejected purchase must cost nothing. Sell a physical battery,
/// earn mission credit and buy from the same NPC's finite inventory.
#[test]
fn trade_changes_the_selected_stock_and_credit_once() {
    let mut game = neighbors(&["NPC_homeless_broker"]);
    let (data, _) = populated_catalog();
    let item = "light_disposable_cell";
    let battery = game
        .mission
        .world
        .give_starting_item(data.item_kind(item).unwrap())
        .unwrap();
    game.mission
        .world
        .place_item_by_id(Point { x: 3, y: 2 }, "slime_scrap", 6)
        .unwrap();
    let initial = game.mission.clone();
    game.replay("\"b").unwrap();
    assert!(game.key('.').is_err());
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    game.key('s').unwrap();
    screens(&game, |lang, screen| {
        assert!(screen.contains(lang.text("판매", "Sell")), "{screen}");
        assert!(screen.contains(item), "{screen}");
    });
    game.replay(".\"a.\"c.\"b").unwrap();
    assert!(game.mission.world.instance(battery).is_none());
    let npc = game.mission.world.npc(1).unwrap();
    let before = npc.credit;
    let price = game.mission.world.npc_buy_price(1, item).unwrap();
    let index = game
        .community
        .goods(&game.mission.world, npc)
        .iter()
        .position(|row| row.name == item)
        .unwrap();
    game.replay(&format!("{}.", index + 1)).unwrap();
    let npc = game.mission.world.npc(1).unwrap();
    assert_eq!(npc.credit, before - price);
    assert_eq!(npc.stock[item], 1);
    let mut replay = Session::new(initial);
    replay.replay(game.commands()).unwrap();
    assert_eq!(replay.mission.world.npc(1).unwrap(), npc);
}

/// A guard cannot settle without following first. A successful donation
/// consumes just one serving and increases stores at the new camp.
#[test]
fn settlement_orders_and_donation_affect_the_local_camp() {
    let mut game = neighbors(&["NPC_homeless_broker"]);
    let (data, _) = populated_catalog();
    let meal = game
        .mission
        .world
        .give_starting_item(data.item_kind("apple").unwrap())
        .unwrap();
    game.replay("\"t").unwrap();
    assert!(game.key('.').is_err());
    game.replay("f.\"t.\"d").unwrap();
    let before = game.mission.world.camp().unwrap().food_kcal;
    screens(&game, |_, screen| {
        assert!(screen.contains("apple"), "{screen}")
    });
    game.key('.').unwrap();
    assert_eq!(game.mission.world.camp().unwrap().food_kcal, before + 95);
    assert!(game.mission.world.instance(meal).is_none());
    assert_eq!(game.mission.world.npc(1).unwrap().duty, Duty::Settled);
    game.replay("\"g.").unwrap();
    assert_eq!(game.mission.world.npc(1).unwrap().duty, Duty::Guard);
}

/// Hostile or absent survivors cannot open a trade. The empty panel
/// remains closable and forged selections never survive validation.
#[test]
fn empty_and_hostile_dialogue_positions_are_checked() {
    let mut game = neighbors(&["bandit"]);
    game.key('"').unwrap();
    assert!(game.community.valid(&game.mission, game.mode));
    assert!(game.key('b').is_err());
    let mut invalid = game.community.clone();
    invalid.npc = usize::MAX;
    assert!(!invalid.valid(&game.mission, game.mode));
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("우호적인 생존자", "friendly survivor")),
            "{screen}"
        )
    });
    game.key('"').unwrap();
    assert!(game.community.valid(&game.mission, game.mode));
    assert!(game.commands().is_empty());
}

/// Read three real job types through the standard mission panel. The
/// translated verb and the target id must fit both supported terminal sizes.
#[test]
fn group_visit_and_named_contacts_use_concrete_goals() {
    for (giver, ko, en, target) in [
        ("isherwood_carlos", "한 종류", "One type", "anvils_any"),
        ("isherwood_barry", "방문", "Visit", "dairy_farm_isherwood_W"),
        ("isherwood_chris", "대화", "Talk to", "isherwood_barry"),
        ("old_guard_rep", "처치", "Eliminate", "bandit_cabin"),
    ] {
        let mut s = neighbors(&[giver]);
        s.replay("\"m").unwrap();
        screens(&s, |lang, screen| {
            assert!(
                screen.contains(lang.text(ko, en)) && screen.contains(target),
                "{screen}"
            );
            assert!(screen.contains(lang.text("A 수락", "A accept")), "{screen}");
        });
        assert_eq!(s.mission.world.elapsed_moves(), 0);
    }
}

/// Display the route, fan-out and required action in both locales through
/// the real conversation menu, without accepting or paying for a mission.
#[test]
fn field_assignment_displays_the_original_hunt_and_eastern_site() {
    let (data, maps) = populated_catalog();
    let mut s = Session::new(
        Start {
            campaign: true,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            quest_giver: Some("isherwood_jesse"),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    s.replay("\"m").unwrap();
    screens(&s, |lang, screen| {
        for text in [lang.text("동쪽", "East"), "mon_wolf", "forest_thick"] {
            assert!(screen.contains(text), "{text} missing in {screen}");
        }
    });
    assert_eq!(s.mission.world.elapsed_moves(), 0);
}

/// Inspect two neighbors in the regular talk menu. Only the trapped one
/// shows a web and its speed penalty, including on the smaller terminal.
#[test]
fn resident_webs_are_visible_only_on_the_selected_neighbor() {
    use crt_core::{Calendar, FieldKind};
    let mut game = neighbors(&["survivor_camper", "NPC_evac_shelter_survivor"]);
    let w = &mut game.mission.world;
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_environment(Calendar::default(), 42).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    w.enable_web_fields().unwrap();
    w.enable_resident_webs().unwrap();
    w.add_field(w.npc(1).unwrap().position, FieldKind::Web, 3)
        .unwrap();
    game.key('"').unwrap();
    screens(&game, |lang, screen| {
        assert!(screen.contains("survivor_camper"), "{screen}");
        assert!(
            screen.contains(lang.text("거미줄 얽힘 ×3   속도 -30", "Webbed ×3   Speed -30")),
            "{screen}"
        );
    });
    game.key(']').unwrap();
    screens(&game, |lang, screen| {
        assert!(screen.contains("2/2"), "{screen}");
        assert!(!screen.contains(lang.text("거미줄", "Webbed")), "{screen}");
    });
}

/// A huge boomer dies beside one of two neighbors. The talk menu names the
/// bile on that one with the seconds left, and nothing on the other.
#[test]
fn resident_bile_is_visible_only_on_the_soiled_neighbor() {
    let mut game = neighbors(&["survivor_camper", "NPC_evac_shelter_survivor"]);
    let w = &mut game.mission.world;
    w.enable_wave(crt_core::Wave::CURRENT).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_lifecycle(42).unwrap();
    w.enable_death_effects().unwrap();
    w.spawn_monster(Point { x: 3, y: 1 }, "mon_boomer_huge")
        .unwrap();
    // Any hit kills a boomer on its last hit point.
    let mut weak = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    weak["zones"][0]["monsters"][0]["hp"] = serde_json::json!(1);
    w.restore_snapshot(&serde_json::from_value(weak).unwrap(), |_| unreachable!())
        .unwrap();
    while w.kills() == 0 {
        w.apply(crt_core::Action::Step(Direction::NorthEast));
    }
    game.key('"').unwrap();
    screens(&game, |lang, screen| {
        for text in [
            lang.text("담즙 실명 2", "Bile blindness 2"),
            lang.text("빛나는 점액 2", "Glowing goo 2"),
        ] {
            assert!(screen.contains(text), "{text} missing in {screen}");
        }
    });
    game.key(']').unwrap();
    screens(&game, |lang, screen| {
        assert!(screen.contains("2/2"), "{screen}");
        assert!(!screen.contains(lang.text("담즙", "Bile")), "{screen}");
    });
}

/// The conversation screen first shows how a resident greets the player. After
/// a reply it follows the open topic, in both languages and both sizes.
#[test]
fn a_resident_says_the_line_of_the_open_topic() {
    use crt_core::community::NpcAction;
    let plea = "Please, help me.";
    let mut game = neighbors(&["refugee_beggar1"]);
    let wave = crt_core::Wave::CURRENT;
    game.mission.world.enable_wave(wave).unwrap();
    game.replay("\"i").unwrap();
    screens(&game, |_, screen| {
        assert!(screen.contains(plea), "{screen}")
    });
    let w = &mut game.mission.world;
    w.interact_npc(1, NpcAction::Open).unwrap();
    let replies = w.conversation(1).unwrap().replies;
    let question = replies
        .iter()
        .position(|r| r.text == "What are you doing here?");
    w.interact_npc(1, NpcAction::Reply(question.unwrap()))
        .unwrap();
    let line = w.conversation(1).unwrap().line;
    let start: String = line.split(' ').take(3).collect::<Vec<_>>().join(" ");
    screens(&game, |_, screen| {
        assert!(
            screen.contains(&start) && !screen.contains(plea),
            "{start} in {screen}"
        );
    });
}

/// Read the real BN inquiry and failure via paid actions and the ordinary
/// menu. Opening and scrolling the conversation must never reapply a phase.
#[test]
fn mission_events_select_the_current_dialogue_stage() {
    let mut session = neighbors(&["NPC_evac_shelter_survivor"]);
    session.mission.world.enable_mission_events(None).unwrap();
    let script = session.mission.world.npc_quest(1).unwrap().events.clone();
    session.replay("\"a.\"m").unwrap();
    assert_eq!(
        session.mission.community_report().unwrap().message,
        script.accepted
    );
    screens(&session, |_, screen| {
        assert!(screen.contains("Got those cattail stalks yet?"), "{screen}")
    });
    assert_eq!(session.mission.world.elapsed_moves(), 100);
    session.replay("x.\"m").unwrap();
    assert_eq!(
        session.mission.community_report().unwrap().message,
        script.failure
    );
    screens(&session, |_, screen| {
        assert!(screen.contains(&script.failure), "{screen}")
    });
    assert_eq!(session.mission.world.elapsed_moves(), 200);
}

/// The mission panel names the actual BN bakery at both supported widths.
#[test]
fn mission_rewards_show_danas_map_target_in_both_languages() {
    let mut game = neighbors(&["refugee_DanaNunez"]);
    let world = &mut game.mission.world;
    world.enable_mission_events(None).unwrap();
    world.enable_mission_rewards().unwrap();
    game.replay("\"a.\"m").unwrap();
    screens(&game, |_, screen| {
        assert!(
            screen.contains("landough_calrisean ×1 @ bakery"),
            "{screen}"
        )
    });
}

/// The starting job is visible next to a resident and without one. Both
/// languages retain the real destination and the direction to walk.
#[test]
fn mission_sites_show_scenario_separately_from_the_nearest_resident() {
    for templates in [&["NPC_evac_shelter_survivor"][..], &[]] {
        let mut game = neighbors(templates);
        game.mission
            .world
            .start_scenario_mission("MISSION_DOG_LOVER")
            .unwrap();
        game.replay("\"").unwrap();
        screens(&game, |lang, screen| {
            assert!(
                screen.contains(lang.text("시작 임무", "Starting mission")),
                "{screen}"
            );
            assert!(screen.contains(lang.text("동쪽", "East")), "{screen}");
            assert!(screen.contains("s_petstore"), "{screen}");
        });
    }
}

/// The cabin uses a special name instead of its section ID. Inspect it in
/// both languages and check that accepting the offer opens the eastern exit.
#[test]
fn mission_encounters_panel_names_the_cabin_before_opening_the_route() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let (data, maps) = &Catalog::load_with_start_maps(&root).unwrap();
    let mut s = Session::new(
        Start {
            campaign: true,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            quest_id: Some("MISSION_INVESTIGATE_CULT"),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    assert!(s.mission.region_exit(Direction::East).is_none());
    s.replay("\"m").unwrap();
    screens(&s, |lang, screen| {
        for text in [lang.text("동쪽", "East"), "etched_skull", "Strange Cabin"] {
            assert!(screen.contains(text), "{text} missing in {screen}");
        }
    });
    assert_eq!(s.mission.world.elapsed_moves(), 0);
    s.replay("a.").unwrap();
    assert!(s.mission.region_exit(Direction::East).is_some());
}

/// Show the multi-section office name and requested item before acceptance,
/// including the minimum-width Korean and English quest panels.
#[test]
fn office_tower_panel_names_the_accounts_and_the_real_building() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let (data, maps) = &Catalog::load_with_start_maps(&root).unwrap();
    let mut s = Session::new(
        Start {
            campaign: true,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            quest_id: Some("MISSION_GET_RECORD_ACCOUNTING"),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    s.replay("\"m").unwrap();
    screens(&s, |lang, screen| {
        for text in [
            lang.text("동쪽", "East"),
            "record_accounting",
            "office_tower",
        ] {
            assert!(screen.contains(text), "{text} missing in {screen}");
        }
    });
    assert_eq!(s.mission.world.elapsed_moves(), 0);
}
