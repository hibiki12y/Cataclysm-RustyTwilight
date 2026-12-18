//! Exercise real campaign input, including checkpoints midway through a task.

use super::*;
use crt_core::{
    character::CharacterOptions,
    community::{Duty, QuestStatus},
    Point,
};

fn campaign(
    seed: u64,
    character: Option<&CharacterOptions>,
    site: Option<&str>,
) -> Session<'static> {
    let (data, maps) = checkout();
    Session::new(
        Start {
            campaign: true,
            seed: Some(seed),
            survivor: Some(Survivor::new(data)),
            character,
            site,
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    )
}

/// Walk a trained evacuee from the shelter to the shore and back. Verify the
/// physical bag, reward, learned recipe and reputation each change only once.
#[test]
fn shore_errand_survives_load() {
    let options = CharacterOptions {
        skills: [("survival".to_owned(), 2)].into(),
        ..Default::default()
    };
    let mut game = campaign(42, Some(&options), None);
    let home = game.mission.world.player();
    game.replay("\"a.").unwrap();
    let mut game = resume(&game);
    let w = &game.mission.world;
    let bag = w
        .instances()
        .find(|i| w.item_id(i.kind) == "duffelbag")
        .unwrap();
    assert_eq!(bag.position, Some(home));
    let bag = bag.id;
    let bank = w
        .instances()
        .find(|i| w.item_id(i.kind) == "cattail_stalk")
        .unwrap()
        .position
        .unwrap();
    // Walk around the north wall, cross the road and collect the stalks.
    game.replay("222223666988888888777887788").unwrap();
    assert_eq!(game.mission.world.player(), bank);
    assert_eq!(
        game.mission
            .world
            .instances()
            .filter(
                |i| game.mission.world.item_id(i.kind) == "cattail_stalk" && i.position.is_none()
            )
            .count(),
        20
    );
    let mut game = resume(&game);
    // Repeated steps include ordinary bump attacks on the return trip.
    game.replay("2233333333333333333333333333333332233322222222144478888")
        .unwrap();
    assert_eq!(game.mission.world.player(), home);
    game.replay("\"c.").unwrap();
    let mut game = resume(&game);
    let w = &game.mission.world;
    assert_eq!(
        w.npc(1).unwrap().quest.as_ref().unwrap().status,
        QuestStatus::Completed
    );
    assert_eq!(w.reputation("no_faction").unwrap().likes, 5);
    assert!(w.instance(bag).is_none());
    assert!(!w.instances().any(|i| w.item_id(i.kind) == "cattail_stalk"));
    assert!(w.learned_from_npcs("cattail_jelly"));
    assert!(game.mission.knows_recipe("cattail_jelly"));
    assert!(w
        .instances()
        .any(|i| w.item_id(i.kind) == "bag_zipper_small"
            && w.contents(i.id)
                .is_some_and(|v| w.item_id(v.kind) == "cattail_jelly" && v.charges == 7)));
    let before = crate::report(&game.mission);
    assert!(game.replay("\"c.").is_err());
    assert_eq!(before, crate::report(&game.mission));
}

/// Restoring a selected trade row must target the same physical item. An
/// unaffordable choice cannot change credit, inventory, position or time.
#[test]
fn trade_from_saved_row() {
    let mut game = campaign(42, None, None);
    game.replay("ws\"b").unwrap();
    let before = crate::report(&game.mission);
    assert!(game.key('.').is_err());
    assert_eq!(before, crate::report(&game.mission));
    game.replay("s1").unwrap();
    let mut game = resume(&game);
    game.replay(".\"b4").unwrap();
    let mut game = resume(&game);
    let w = &game.mission.world;
    assert!(w.instance(12).is_none() && w.instance(13).is_some());
    assert_eq!(w.npc(1).unwrap().credit, 1500);
    game.key('.').unwrap();
    let game = resume(&game);
    let w = &game.mission.world;
    assert_eq!(w.npc(1).unwrap().credit, 1260);
    assert!(w.npc_buy_price(1, "light_disposable_cell").is_none());
    assert!(w.instances().any(|i| i.position == Some(w.player())
        && w.item_id(i.kind) == "light_disposable_cell"
        && w.battery(i.id).is_some_and(|v| v.charges > 0)));
    assert_eq!(w.elapsed_moves(), 400);
}

/// The same recruit follows a real stair trip, then guards on
/// command, settles, takes one drink from the canteen and tries foraging.
#[test]
fn companion_travels_and_settles() {
    let mut game = campaign(42, None, None);
    game.replay("ws\"f.y[").unwrap();
    let mut game = resume(&game);
    let npc = game.mission.world.npc(1).unwrap();
    assert_eq!(npc.duty, Duty::Follow);
    assert_eq!(npc.zone, "level/0/0/-1");
    game.replay("]\"g.").unwrap();
    let mut game = resume(&game);
    let npc = game.mission.world.npc(1).unwrap();
    assert_eq!(npc.duty, Duty::Guard);
    assert_eq!(npc.zone, "valley");
    game.replay("\"f.\"t.\"d1").unwrap();
    let mut game = resume(&game);
    game.replay(".\"v.").unwrap();
    let game = resume(&game);
    let w = &game.mission.world;
    assert_eq!(w.npcs().count(), 1);
    assert_eq!(w.camps().count(), 1);
    assert_eq!(w.contents(14).unwrap().charges, 5);
    assert_eq!(w.camp().unwrap().water, 50);
    assert_eq!(w.reputation("no_faction").unwrap().likes, 1);
}

/// Use the same entrance as --site and verify that the parked valley
/// resident and all sections of a multi-tile camp load exactly once.
#[test]
fn building_residents_survive_a_round_trip() {
    for (id, count) in [("campsite", 1), ("bandit_camp", 11)] {
        let mut game = campaign(42, None, Some(id));
        let w = &game.mission.world;
        assert_eq!(
            w.npcs().filter(|n| n.zone == w.active_zone()).count(),
            count
        );
        if count == 1 {
            assert_eq!(w.npc(2).unwrap().position, Point { x: 10, y: 10 });
        }
        game.key('a').unwrap();
        assert_eq!(game.mission.world.active_zone(), "valley");
        let mut game = resume(&game);
        game.key('d').unwrap();
        let game = resume(&game);
        let w = &game.mission.world;
        assert_eq!(w.npcs().count(), count + 1);
    }
}

/// The shelter can face any quarter. Every profession can reach the same
/// initial conversation and a remote start keeps its resident at the shelter.
#[test]
fn shelter_resident_does_not_depend_on_profession_or_rotation() {
    for (seed, profession) in [
        (0, "unemployed"),
        (1, "student"),
        (54, "soldier"),
        (u64::MAX, "firefighter"),
    ] {
        let options = CharacterOptions {
            profession: profession.into(),
            freeform: true,
            ..Default::default()
        };
        let mut game = campaign(seed, Some(&options), None);
        game.replay("\"m").unwrap();
        assert_eq!(
            game.community
                .selected(&game.mission.world)
                .unwrap()
                .template,
            "NPC_evac_shelter_survivor"
        );
        let mut restored = resume(&game);
        restored.replay("f.").unwrap();
        assert_eq!(restored.mission.world.npc(1).unwrap().duty, Duty::Follow);
    }
    let options = CharacterOptions {
        scenario: "missed".into(),
        profession: "neighborhood_watch".into(),
        ..Default::default()
    };
    let game = campaign(42, Some(&options), None);
    let mut game = resume(&game);
    game.key('"').unwrap();
    assert!(game.community.selected(&game.mission.world).is_none());
    let world = &game.mission.world;
    let home = game
        .mission
        .valley
        .as_ref()
        .unwrap()
        .region
        .landmark(crt_core::overmap::Site::Shelter)
        .unwrap();
    let at = world.npc(1).unwrap().position;
    assert_eq!(at.x.abs_diff(home.x).max(at.y.abs_diff(home.y)), 1);
}
