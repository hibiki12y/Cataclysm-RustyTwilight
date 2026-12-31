use super::*;
use crate::{controls::step_key, mission::CampaignRules};

pub(super) fn opening(rules: CampaignRules, eddie: bool) -> Session<'static> {
    let (data, maps) = checkout();
    let mut game = Session::new(
        Start {
            campaign: true,
            campaign_rules: rules,
            seed: Some(42),
            quest_id: eddie.then_some("MISSION_ISHERWOOD_EDDIE_1"),
            quest_giver: (!eddie).then_some("isherwood_carlos"),
            shelter_item: (!eddie).then_some("anvil"),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    if eddie {
        // The CLI shelter option supplies only two copies. Place all 120
        // rocks on the real shelf before using the ordinary report menu.
        let w = &mut game.mission.world;
        let shelf = w.player().neighbor(Direction::North).unwrap();
        w.place_item_by_id(shelf, "rock", 120).unwrap();
    }
    let supply = if eddie { "rock" } else { "anvil" };
    let remaining = |s: &Session<'_>| {
        let w = &s.mission.world;
        w.instances()
            .filter(|i| w.item_id(i.kind) == supply)
            .count()
    };
    let before = remaining(&game);
    game.replay("\"a.\"c.").unwrap();
    assert_eq!(before - remaining(&game), if eddie { 120 } else { 1 });
    let w = &game.mission.world;
    assert_eq!(
        w.npc(1).unwrap().credit,
        if rules >= CampaignRules::ScriptedRewards {
            0
        } else {
            50_000
        }
    );
    assert_eq!(w.visited_zones().count(), 1);
    resume(&game)
}

pub(super) fn east(game: &mut Session<'_>) {
    let gate = game.mission.region_exit(Direction::East).unwrap();
    for _ in 0..96 {
        let w = &game.mission.world;
        if w.player() == gate {
            game.key('d').unwrap();
            return;
        }
        if w.grabbed() {
            game.replay("@g").unwrap();
        } else {
            let route = w.walking_route(gate).unwrap();
            game.key(step_key(route.steps[0])).unwrap();
        }
    }
    panic!("could not reach the next farm section");
}

fn inspect(game: &mut Session<'_>, target: Point, expected: &str) {
    for _ in 0..72 {
        let w = &game.mission.world;
        if let Some(dir) = Direction::ALL
            .into_iter()
            .find(|d| w.player().neighbor(*d) == Some(target))
        {
            game.key('|').unwrap();
            game.key(step_key(dir)).unwrap();
            let info = game.homestead_info();
            assert_eq!(info["furniture"], expected);
            assert_eq!(resume(game).homestead_info(), info);
            game.key('|').unwrap();
            return;
        }
        let route = Direction::ALL
            .into_iter()
            .filter_map(|d| target.neighbor(d))
            .filter_map(|p| w.walking_route_avoiding(p, Some(target)))
            .min_by_key(|r| r.moves)
            .unwrap();
        game.key(step_key(route.steps[0])).unwrap();
    }
    panic!("could not reach {expected}");
}

/// Cross the existing cabin from the west and inspect the anvil in play.
/// The mapgen copy of the shelter contact must not be another Carlos.
#[test]
fn farm_delivery_keeps_the_cabin_and_opens_the_smithy_beyond_it() {
    let mut game = opening(CampaignRules::pinned(), false);
    game.replay("aeddva").unwrap();
    east(&mut game);
    assert_eq!(game.mission.region_name(), "cabin_isherwood");
    let mut game = resume(&game);
    east(&mut game);
    assert_eq!(game.mission.region_name(), "horse_farm_isherwood_4");
    inspect(&mut game, Point { x: 6, y: 12 }, "f_anvil");
    let w = &game.mission.world;
    assert_eq!(
        w.npcs()
            .filter(|n| n.template == "isherwood_carlos")
            .count(),
        1
    );
    assert_eq!(w.npc_quest(1).unwrap().id, "MISSION_ISHERWOOD_CARLOS_2");
}

/// Carry the receipt through a checkpoint, walk into the outbuilding and
/// inspect the three direct placements and a nested workbench from next door.
#[test]
fn farm_stone_delivery_allows_real_inspection_inside_and_outside() {
    let mut game = opening(CampaignRules::pinned(), true);
    game.replay("aeddva").unwrap();
    east(&mut game);
    assert_eq!(game.mission.region_name(), "rural_outbuilding");
    for name in ["isherwood_eddie", "isherwood_luke"] {
        assert_eq!(
            game.mission
                .world
                .npcs()
                .filter(|n| n.template == name)
                .count(),
            1
        );
    }
    for (x, y, id) in [
        (8, 13, "f_kiln_empty"),
        (9, 6, "f_forge_rock"),
        (7, 6, "f_clay_kiln"),
        (8, 8, "f_workbench"),
    ] {
        inspect(&mut game, Point { x, y }, id);
    }
}

/// Loading an old delivery keeps its original checkpoint and route shape.
/// Carlos still sends the survivor to Chris and Eddie has no eastern stop.
#[test]
fn farm_older_receipts_retain_the_original_destinations() {
    for eddie in [false, true] {
        let game = opening(CampaignRules::CampUpgrades, eddie);
        let campaign = game.mission.campaign.as_ref().unwrap();
        assert_eq!(campaign.rules, CampaignRules::CampUpgrades);
        assert!(campaign.field_route.is_empty());
        assert_eq!(
            campaign.quest_site.as_ref().map(|site| site.id.as_str()),
            (!eddie).then_some("cabin_isherwood")
        );
    }
}

/// Accept Chris's offer in the shelter and use the ordinary eastern road.
/// Reopening the tower must keep its upper prison and the untouched cabin.
#[test]
fn farm_chris_keeps_the_multilevel_tower_before_the_empty_cabin() {
    use crt_core::overmap::RegionCoord;
    let game = field_job("isherwood_chris");
    let w = &game.mission.world;
    assert_eq!(game.mission.region_name(), "Mi-Go Scout Tower");
    let chris = w.npc(1).unwrap();
    assert_eq!(chris.template, "isherwood_chris");
    assert_eq!(chris.zone, w.active_zone());
    assert_eq!(chris.duty, Duty::Follow);
    assert_eq!(chris.credit, 0);
    assert!(!w.quest_ready(1));
    assert!(!w.npcs().any(|n| n.template == "isherwood_barry"));
    let route = &game.mission.campaign.as_ref().unwrap().field_route;
    assert_eq!(route.len(), 2);
    let tower = &route[&RegionCoord::new(1, 0)];
    assert!(tower
        .sections(2)
        .unwrap()
        .iter()
        .any(|s| s.map == "mi-go_scout_tower_3"));
    assert!(game.mission.region_exit(Direction::East).is_some());
    let next = RegionCoord::new(2, 0);
    assert!(w.zone_map(&next.zone_id()).is_none());
    let hut = &route[&next];
    assert_eq!(hut.id, "cabin_isherwood");
    assert!(hut
        .fresh(0)
        .unwrap()
        .map()
        .at(Point { x: 6, y: 15 })
        .unwrap()
        .furniture
        .is_none());
}

/// What: a deaf survivor cannot bypass `TALK_DEAF` using the `"a.` accept
/// shortcut (#348), while a hearing survivor still accepts normally. Why:
/// `controls/community.rs` sent `NpcAction::Accept` without checking `DEAF`.
/// How: start next to Chris with `DEAF` trait, press `"a.`, verify refusal and
/// unchanged guard/offered state, then repeat without `DEAF`.
#[test]
fn deaf_survivor_cannot_accept_mission_via_shortcut() {
    use crt_core::character::CharacterOptions;

    let (data, maps) = checkout();
    let deaf = CharacterOptions {
        traits: vec!["DEAF".into()],
        freeform: true,
        ..Default::default()
    };
    let mut game = Session::new(
        Start {
            campaign: true,
            campaign_rules: CampaignRules::default(),
            seed: Some(1234),
            quest_giver: Some("isherwood_chris"),
            character: Some(&deaf),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    let err = format!("{:#}", game.replay("\"a.").unwrap_err());
    assert!(err.contains("deaf"), "{err}");
    let chris = game.mission.world.npc(1).unwrap();
    assert_eq!(chris.duty, Duty::Guard);
    assert!(chris
        .quests()
        .all(|q| q.status != crt_core::community::QuestStatus::Active));

    let mut hearing = Session::new(
        Start {
            campaign: true,
            campaign_rules: CampaignRules::default(),
            seed: Some(1234),
            quest_giver: Some("isherwood_chris"),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    hearing.replay("\"a.").unwrap();
    assert_eq!(hearing.mission.world.npc(1).unwrap().duty, Duty::Follow);
}

/// What: Chris's mission banner updates direction from the player's current
/// region and elevation instead of hardcoding East (#349). Why:
/// `view/community.rs` printed `East` even after passing the tower into the
/// cabin. How: check `"m` at the starting valley (`East`), after entering the
/// tower (`Above` on Z0), and after entering the cabin (`West`).
#[test]
fn chris_mission_bearing_updates_across_valley_tower_and_cabin() {
    use crate::view::{Language, View};

    let (data, maps) = checkout();
    let mut valley = Session::new(
        Start {
            campaign: true,
            campaign_rules: CampaignRules::pinned(),
            seed: Some(42),
            quest_giver: Some("isherwood_chris"),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    valley.replay("\"a.\"m").unwrap();
    for (lang, expected) in [(Language::En, "East  "), (Language::Ko, "동쪽  ")] {
        let frame = View {
            language: lang,
            color: false,
        }
        .frame(&valley, 100, 30);
        assert!(frame.contains(expected), "{frame}");
    }

    let mut game = field_job("isherwood_chris");
    assert_eq!(game.mission.region_name(), "Mi-Go Scout Tower");
    game.replay("\"m").unwrap();
    for (lang, expected) in [(Language::En, "Above  "), (Language::Ko, "위층  ")] {
        let frame = View {
            language: lang,
            color: false,
        }
        .frame(&game, 100, 30);
        assert!(frame.contains(expected), "{frame}");
    }

    game.key('"').unwrap();
    east(&mut game);
    assert_eq!(game.mission.region_coord().x, 2);
    game.replay("\"m").unwrap();
    for (lang, expected) in [(Language::En, "West  "), (Language::Ko, "서쪽  ")] {
        let frame = View {
            language: lang,
            color: false,
        }
        .frame(&game, 100, 30);
        assert!(frame.contains(expected), "{frame}");
    }
}
