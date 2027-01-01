//! Neutral and static NPCs in Bright Nights worlds must be recruited before
//! the survivor menu can order them to follow.

use super::*;
use crate::{
    controls::{CommunityInput, Mode},
    view::{Language, View},
};
use crt_core::{
    community::{Duty, NpcAction, Order, OrderRefusal, QuestStatus},
    Direction, Wave,
};
use unicode_width::UnicodeWidthStr;

fn scenario_session(
    scenario: &str,
    profession: &str,
    location: &str,
    rules: CampaignRules,
    speech: Option<u8>,
) -> Session<'static> {
    let (data, maps) = checkout();
    let mut skills = std::collections::BTreeMap::new();
    if let Some(level) = speech {
        skills.insert("speech".to_owned(), level);
    }
    let character = CharacterOptions {
        scenario: scenario.into(),
        profession: profession.into(),
        location: Some(location.into()),
        map_start: true,
        freeform: true,
        skills,
        ..Default::default()
    };
    Session::new(
        Start {
            campaign: true,
            scenario_world: true,
            campaign_rules: rules,
            frontier_spawns: Some(false),
            seed: Some(42),
            character: Some(&character),
            survivor: Some(Survivor::new(data)),
            combat: true,
            ranged: true,
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    )
}

fn assert_follow_hidden(game: &Session) {
    for (language, label) in [(Language::En, "F follow"), (Language::Ko, "F 동행")] {
        let (_, actions) = language.actions(game);
        assert!(
            !actions.iter().any(|(key, _)| *key == 'f'),
            "{language:?} actions must hide Follow: {actions:?}"
        );
        for (cols, rows) in [(56, 21), (80, 24)] {
            let frame = View {
                language,
                color: false,
            }
            .frame(game, cols, rows);
            assert!(
                !frame.contains(label),
                "{language:?} {cols}x{rows} must hide {label}:\n{frame}"
            );
            assert!(
                frame.lines().all(|line| line.width() <= usize::from(cols)),
                "{language:?} {cols}x{rows} line overflow:\n{frame}"
            );
        }
    }
}

fn assert_follow_shown(game: &Session) {
    for (language, label) in [(Language::En, "F follow"), (Language::Ko, "F 동행")] {
        let (_, actions) = language.actions(game);
        assert!(
            actions.iter().any(|(key, _)| *key == 'f'),
            "{language:?} actions must show Follow: {actions:?}"
        );
        for (cols, rows) in [(56, 21), (80, 24)] {
            let frame = View {
                language,
                color: false,
            }
            .frame(game, cols, rows);
            assert!(
                frame.contains(label),
                "{language:?} {cols}x{rows} must show {label}:\n{frame}"
            );
            assert!(
                frame.lines().all(|line| line.width() <= usize::from(cols)),
                "{language:?} {cols}x{rows} line overflow:\n{frame}"
            );
        }
    }
}

/// What: Evac Shelter's unrecruited starting NPC (Terrell Huffman) cannot be
/// forced to follow via `"f.`, direct `NpcAction::Follow`, or `"g.` -> `Order::Follow`.
/// Why: BN only sets `NPCATT_FOLLOW` when recruitment succeeds through dialogue;
/// checking only faction likes let players bypass persuasion and quest progression.
/// How: Start `evacuee`/`unemployed` (`sloc_shelter`, seed 42), check menu visibility,
/// reject `"f.` and forged selections, verify `"g.` does not grant companion obedience,
/// and confirm Terrell stays on guard one tile northwest with his quest still offered.
#[test]
fn evac_shelter_unrecruited_npc_cannot_be_forced_to_follow() {
    let mut game = scenario_session(
        "evacuee",
        "unemployed",
        "sloc_shelter",
        CampaignRules::default(),
        None,
    );
    let terrell = game
        .mission
        .world
        .npcs()
        .find(|n| n.template == "scenario_starting_npc")
        .expect("evac shelter starting NPC")
        .clone();
    assert_eq!(
        Some(terrell.position),
        game.mission.world.player().neighbor(Direction::NorthWest)
    );
    assert_eq!(terrell.duty, Duty::Guard);
    assert_eq!(
        terrell.quest.as_ref().map(|q| (q.id.as_str(), q.status)),
        Some(("MISSION_PROVE_YOU_ARE_A_SURVIVOR", QuestStatus::Offered))
    );
    assert!(!game.mission.world.is_player_ally(terrell.id));
    assert!(!game.mission.world.obeys_player(terrell.id));

    assert!(game
        .mission
        .world
        .interact_npc(terrell.id, NpcAction::Follow)
        .is_err());

    game.key('"').unwrap();
    assert_eq!(game.mode, Mode::Community);
    assert_follow_hidden(&game);
    assert!(game.key('f').is_err());
    let mut forged = game.community.clone();
    forged.input = CommunityInput::Follow;
    assert!(!forged.valid(&game.mission, game.mode));
    game.cancel();

    assert!(game.replay("\"f.saaaaaa").is_err());
    game.cancel();

    // Pressing Guard on an unrecruited resident must not mark them as an
    // obeying posted guard that could then be ordered to follow via Chat/Orders.
    game.replay("\"g.").unwrap();
    assert!(!game.mission.world.is_player_ally(terrell.id));
    assert!(!game.mission.world.obeys_player(terrell.id));
    assert_eq!(
        game.mission
            .world
            .command(crt_core::community::Who::One(terrell.id), Order::Follow),
        Err(OrderRefusal::NotYours)
    );

    let after = game.mission.world.npc(terrell.id).unwrap();
    assert_eq!(after.duty, Duty::Guard);
    assert_eq!(after.position, terrell.position);
    assert_eq!(
        after.quest.as_ref().map(|q| q.status),
        Some(QuestStatus::Offered)
    );
}

/// What: Refugee Center's static non-recruitable NPC (Boris Borichenko) cannot
/// be forced to abandon his post via `"f.` or `NpcAction::Follow`.
/// Why: Static refugees have `attitude: 0` (`NPCATT_NULL`) and no recruitment
/// dialogue in Bright Nights.
/// How: Start `survivor_holdout`/`unemployed` (`sloc_refugee_center`, seed 42),
/// step beside Boris (`saa`), verify the survivor menu hides Follow, reject `"f.`,
/// verify `"g.` does not grant obedience, and confirm Boris stays guarding his post.
#[test]
fn refugee_center_static_npc_boris_cannot_be_forced_to_follow() {
    let mut game = scenario_session(
        "survivor_holdout",
        "unemployed",
        "sloc_refugee_center",
        CampaignRules::default(),
        None,
    );
    game.replay("saa").unwrap();
    let boris = game
        .mission
        .world
        .npcs()
        .find(|n| n.template == "refugee_BorisBorichenko")
        .expect("Refugee Center Boris Borichenko")
        .clone();
    let post = boris.position;
    assert!(game.mission.world.npc_in_reach(&boris));
    assert_eq!(boris.duty, Duty::Guard);
    assert!(!game.mission.world.is_player_ally(boris.id));
    assert!(!game.mission.world.obeys_player(boris.id));

    assert!(game
        .mission
        .world
        .interact_npc(boris.id, NpcAction::Follow)
        .is_err());

    game.key('"').unwrap();
    let selected = game
        .community
        .selected(&game.mission.world)
        .expect("Boris selected in survivor menu");
    assert_eq!(selected.id, boris.id);
    assert_follow_hidden(&game);
    assert!(game.key('f').is_err());
    game.cancel();

    assert!(game.replay("\"f.ddddddd").is_err());
    game.cancel();

    game.replay("\"g.").unwrap();
    assert!(!game.mission.world.obeys_player(boris.id));
    assert_eq!(
        game.mission
            .world
            .command(crt_core::community::Who::One(boris.id), Order::Follow),
        Err(OrderRefusal::NotYours)
    );

    let after = game.mission.world.npc(boris.id).unwrap();
    assert_eq!(after.duty, Duty::Guard);
    assert_eq!(after.position, post);
}

/// What: An NPC recruited legitimately through Bright Nights dialogue persuasion
/// becomes a real ally who can still be ordered to guard and follow again via `"`.
/// Why: Blocking unrecruited follow must not break normal follower orders or
/// dialogue `effect: "follow"` recruitment.
/// How: Start `evacuee`/`unemployed` (`sloc_shelter`, seed 42, speech 10), persuade
/// Terrell Huffman via `TALK_SHELTER` -> `TALK_SUGGEST_FOLLOW`, confirm he becomes
/// an ally following the survivor, order `"g.` to guard, verify `"` still exposes
/// Follow, order `"f.` to follow again, walk away so he follows, and reload.
#[test]
fn recruited_ally_can_still_guard_and_follow_again() {
    let mut game = scenario_session(
        "evacuee",
        "unemployed",
        "sloc_shelter",
        CampaignRules::default(),
        Some(10),
    );
    let id = game
        .mission
        .world
        .npcs()
        .find(|n| n.template == "scenario_starting_npc")
        .unwrap()
        .id;

    // Recruit through real BN dialogue: TALK_SHELTER -> TALK_SUGGEST_FOLLOW -> Persuade.
    game.mission
        .world
        .interact_npc(id, NpcAction::Open)
        .unwrap();
    let ask = game
        .mission
        .world
        .conversation(id)
        .unwrap()
        .replies
        .iter()
        .position(|r| r.text.contains("travel with me"))
        .expect("follow offer in TALK_SHELTER");
    game.mission
        .world
        .interact_npc(id, NpcAction::Reply(ask))
        .unwrap();
    let persuade = game
        .mission
        .world
        .conversation(id)
        .unwrap()
        .replies
        .iter()
        .position(|r| r.text.contains("friends"))
        .expect("persuade reply in TALK_SUGGEST_FOLLOW");
    game.mission
        .world
        .interact_npc(id, NpcAction::Reply(persuade))
        .unwrap();
    game.mission
        .world
        .interact_npc(id, NpcAction::Leave)
        .unwrap();

    assert!(game.mission.world.is_player_ally(id));
    assert!(game.mission.world.obeys_player(id));
    assert_eq!(game.mission.world.npc(id).unwrap().duty, Duty::Follow);

    // Order the recruited ally to guard, then confirm Follow is still offered and works.
    let mut game = Session::new(game.mission);
    game.replay("\"g.").unwrap();
    assert_eq!(game.mission.world.npc(id).unwrap().duty, Duty::Guard);
    assert!(game.mission.world.is_player_ally(id));
    assert!(game.mission.world.obeys_player(id));

    game.key('"').unwrap();
    assert_follow_shown(&game);
    game.cancel();

    let start_pos = game.mission.world.npc(id).unwrap().position;
    // Walk east along the clear aisle, away from the western wall.
    game.replay("\"f.wwdddddd").unwrap();
    assert_eq!(game.mission.world.npc(id).unwrap().duty, Duty::Follow);
    assert_ne!(game.mission.world.npc(id).unwrap().position, start_pos);
    let reloaded = resume(&game);
    assert_eq!(reloaded.mission.world.npc(id).unwrap().duty, Duty::Follow);
    assert_eq!(
        reloaded.mission.world.npc(id).unwrap().position,
        game.mission.world.npc(id).unwrap().position
    );
}

/// What: scenario games of released waves keep their original `"f.` command,
/// which makes a resident follow without recruitment.
/// Why: a new rule must not change the replay of a game that began before it.
/// How: start the same Evac Shelter scenario with the rules of the first and
/// the last release that had it, let the starting NPC follow, and reload.
#[test]
fn released_scenarios_keep_the_follow_command_without_recruitment() {
    for release in ["0.210.0", "0.213.0"] {
        let mut game = scenario_session(
            "evacuee",
            "unemployed",
            "sloc_shelter",
            CampaignRules::Wave(Wave::of_release(release).unwrap()),
            None,
        );
        let mut npcs = game.mission.world.npcs();
        let resident = npcs.find(|n| n.template == "scenario_starting_npc");
        let id = resident.unwrap().id;
        drop(npcs);
        game.replay("\"f.").unwrap();
        for game in [&game, &resume(&game)] {
            let npc = game.mission.world.npc(id).unwrap();
            assert_eq!(npc.duty, Duty::Follow, "{release}");
        }
    }
}

/// What: An imported Bright Nights save blocks `"f.` on static `attitude: 0`
/// residents while allowing an already-recruited `your_followers` ally to
/// switch between guard and follow through the survivor menu.
/// Why: Imported Bright Nights worlds use the same recruitment rules as new
/// scenario worlds (`follow_requires_ally`).
/// How: Build a minimal imported BN world containing both a static neutral
/// resident (`attitude: 0`) and an imported ally (`my_fac: "your_followers"`,
/// `attitude: 3`), verify `"f.` is hidden and rejected for the static NPC, and
/// confirm the ally can still guard (`"g.`) and resume following (`"f.`).
#[test]
fn imported_bn_world_blocks_static_follow_and_allows_ally_orders() {
    use serde_json::json;
    let (data, maps) = checkout();
    let dir = std::env::temp_dir().join(format!("crt-follow-import-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("maps/3.3.0")).unwrap();
    let player = json!({
        "turn": 43200,
        "player": {
            "id": 1, "name": "Explorer", "abs_pos": [2410, 2411, 0],
            "followers": [3],
            "str_max": 8, "dex_max": 8, "int_max": 8, "per_max": 8, "stamina": 8000
        }
    });
    let region = json!({
        "layers": vec![json!([["field", 32400]]); 21],
        "npcs": [
            {
                "id": 2, "name": "Boris", "abs_pos": [2409, 2411, 0],
                "my_fac": "free_merchants", "myclass": "NC_REFUGEE_Boris",
                "attitude": 0, "str_max": 9, "inv": [],
                "chatbin": {"first_topic": "TALK_REFUGEE_Boris_1"},
                "body": {"torso": {"hp_cur": 84, "hp_max": 84}}
            },
            {
                "id": 3, "name": "Ally", "abs_pos": [2411, 2411, 0],
                "my_fac": "your_followers", "myclass": "NC_SCAVENGER",
                "attitude": 3, "str_max": 9, "inv": [],
                "chatbin": {"first_topic": "TALK_FRIEND"},
                "body": {"torso": {"hp_cur": 84, "hp_max": 84}}
            }
        ]
    });
    let master = json!({"next_mission_id": 1, "active_missions": []});
    for (file, value) in [
        ("test.sav", player),
        ("o.0.0", region),
        ("master.gsav", master),
    ] {
        std::fs::write(dir.join(file), format!("# version 30\n{value}")).unwrap();
    }
    let map = json!([{"version": 30, "coordinates": [200, 200, 0], "terrain": [["t_floor", 144]]}]);
    std::fs::write(dir.join("maps/3.3.0/100.100.0.map"), map.to_string()).unwrap();
    let save = crt_core::BnSave::load_world(&dir.join("test.sav"), data);
    let _ = std::fs::remove_dir_all(&dir);
    let save = save.unwrap();

    let mut game = Session::new(
        Start {
            campaign: true,
            seed: Some(42),
            bn_import: Some(&save),
            ..Start::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    let static_id = game
        .mission
        .world
        .npcs()
        .find(|n| n.name == "Boris")
        .unwrap()
        .id;
    let ally_id = game
        .mission
        .world
        .npcs()
        .find(|n| n.name == "Ally")
        .unwrap()
        .id;
    assert!(!game.mission.world.is_player_ally(static_id));
    assert!(game.mission.world.is_player_ally(ally_id));
    assert!(game
        .mission
        .world
        .interact_npc(static_id, NpcAction::Follow)
        .is_err());

    // Static resident hides Follow and rejects `f` in the survivor menu.
    game.key('"').unwrap();
    if game.community.selected(&game.mission.world).unwrap().id != static_id {
        game.key(']').unwrap();
    }
    assert_eq!(
        game.community.selected(&game.mission.world).unwrap().id,
        static_id
    );
    assert_follow_hidden(&game);
    assert!(game.key('f').is_err());

    // Imported ally exposes Follow and switches between guard and follow cleanly.
    game.key(']').unwrap();
    assert_eq!(
        game.community.selected(&game.mission.world).unwrap().id,
        ally_id
    );
    assert_follow_shown(&game);
    game.replay("g.").unwrap();
    assert_eq!(game.mission.world.npc(ally_id).unwrap().duty, Duty::Guard);
    game.key('"').unwrap();
    if game.community.selected(&game.mission.world).unwrap().id != ally_id {
        game.key(']').unwrap();
    }
    assert_follow_shown(&game);
    game.replay("f.").unwrap();
    assert_eq!(game.mission.world.npc(ally_id).unwrap().duty, Duty::Follow);
}
