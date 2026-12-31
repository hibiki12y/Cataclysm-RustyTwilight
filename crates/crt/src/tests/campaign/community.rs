//! Exercise real campaign input, including checkpoints midway through a task.

mod back_bay;
mod book_practice;
mod camp_upgrades;
mod farm;
mod follow_recruitment;
mod giver_routes;
mod land;
mod lumbermill;
mod mission_claims;
mod mission_dialogue;
mod native_spell_practice;
mod native_spell_study;
mod payment;
mod private_training;
mod ranch_works;
mod resumed_tuition;
mod roof_permission;
mod solar_array;
mod spell_training;
mod spellbooks;
mod start_sites;
mod style_training;
mod teacher_skills;

use super::*;
use crate::client::{tests::Table, Input};
use crate::mission::CampaignRules;
use crt_core::{
    character::CharacterOptions,
    community::{Duty, QuestStatus},
    Point, Wave,
};

fn campaign(
    seed: u64,
    character: Option<&CharacterOptions>,
    site: Option<&str>,
) -> Session<'static> {
    campaign_with(CampaignRules::pinned(), seed, character, site)
}

fn campaign_with(
    rules: CampaignRules,
    seed: u64,
    character: Option<&CharacterOptions>,
    site: Option<&str>,
) -> Session<'static> {
    let (data, maps) = checkout();
    Session::new(
        Start {
            campaign: true,
            campaign_rules: rules,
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
    // A zero-value job still earns one point of faction standing.
    assert_eq!(w.reputation("no_faction").unwrap().likes, 1);
    assert_eq!(w.reputation("no_faction").unwrap().respect, 1);
    assert_eq!(w.mission_opinions().unwrap()[&1].value, 1);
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
/// The rules of the release before one deal could hold several goods.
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

/// Choose goods on both sides of one deal with the real keys, save in the
/// middle and confirm. A stranger keeps no credit, so the first '.' only asks.
/// The record of the session must replay the whole deal.
#[test]
fn a_deal_of_both_sides_survives_load() {
    let mut game = campaign_with(CampaignRules::default(), 42, None, None);
    game.replay("ws\"s1jj1bl").unwrap();
    let mut game = resume(&game);
    let draft = game.community.draft();
    assert_eq!(draft.give.iter().copied().collect::<Vec<_>>(), [12, 14]);
    assert_eq!(draft.take.len(), 1);
    // A digit sets an amount, never more than the resident has.
    game.replay("j9").unwrap();
    assert_eq!(game.community.draft().take.get("jerky"), Some(&2));
    let moves = game.mission.world.elapsed_moves();
    game.key('.').unwrap();
    let mut game = resume(&game);
    assert!(game.community.draft().warned);
    assert_eq!(game.mission.world.elapsed_moves(), moves);
    game.key('.').unwrap();
    let game = resume(&game);
    let w = &game.mission.world;
    assert_eq!(game.community.draft(), Default::default());
    assert_eq!(w.elapsed_moves(), moves + 100);
    assert_eq!(w.npc(1).unwrap().balance(), 0);
    assert!(w.instance(12).is_none() && w.instance(14).is_none());
    assert!(!w.npc(1).unwrap().stock.contains_key("jerky"));
    let mut replayed = campaign_with(CampaignRules::default(), 42, None, None);
    replayed.replay(game.commands()).unwrap();
    assert_eq!(
        crate::report(&replayed.mission),
        crate::report(&game.mission)
    );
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

fn field_job(giver: &str) -> Session<'static> {
    let (data, maps) = checkout();
    let start = Start {
        campaign: true,
        campaign_rules: crate::mission::CampaignRules::pinned(),
        seed: Some(42),
        // The bandit in the cabin fights back. For the combat mission,
        // send a trained survivor. Keep the two civilian trips unmodified.
        survivor: Some(if giver == "old_guard_rep" {
            Survivor {
                strength: 12,
                dexterity: 12,
                melee: 5,
                ..Survivor::new(data)
            }
        } else {
            Survivor::new(data)
        }),
        quest_giver: Some(giver),
        shelter_item: (giver == "isherwood_carlos").then_some("anvil"),
        ..Default::default()
    };
    let mut s = Session::new(start.build(data, Some(maps)).unwrap());
    s.replay("\"a.").unwrap();
    if giver == "isherwood_carlos" {
        s.replay("\"c.\"a.").unwrap();
    }
    s.replay("aeddvag").unwrap();
    let gate = s.mission.region_exit(Direction::East).unwrap();
    for _ in 0..96 {
        if s.mission.world.player() == gate {
            break;
        }
        s.key('>').unwrap();
    }
    assert_eq!(s.mission.world.player(), gate);
    s.key('d').unwrap();
    assert_eq!(
        s.mission.region_exit(Direction::West),
        Some(s.mission.world.player())
    );
    resume(&s)
}

/// Choose each step from the live route, so combat, blocked doors and a
/// moving NPC are resolved by the same controls as a manual trip.
fn walk(s: &mut Session, actor: Option<u32>) {
    for _ in 0..140 {
        let w = &s.mission.world;
        assert!(!s.mission.phase.finished(), "survivor died on a mission");
        if w.grabbed() {
            s.replay("@g").unwrap();
            continue;
        }
        let (destination, adjacent) = if let Some(id) = actor {
            let n = w.npc(id).unwrap();
            if !n.alive() {
                return;
            }
            (n.position, !n.hostile)
        } else {
            (s.mission.region_exit(Direction::West).unwrap(), false)
        };
        let route = if adjacent {
            Direction::ALL
                .into_iter()
                .filter_map(|d| destination.neighbor(d))
                .filter_map(|p| w.walking_route_avoiding(p, Some(destination)))
                .min_by_key(|r| r.moves)
        } else {
            w.walking_route(destination)
        }
        .expect("a reachable mission target");
        let Some(&step) = route.steps.first() else {
            return;
        };
        s.key(crate::controls::step_key(step)).unwrap();
    }
    panic!("mission route did not finish");
}

fn turn_in(s: &mut Session, mission: &str, credit: u32) {
    walk(s, None);
    s.key('a').unwrap();
    walk(s, Some(1));
    s.replay("\"c.").unwrap();
    assert_eq!(
        s.mission.community_report().unwrap().completed.as_deref(),
        Some(mission)
    );
    assert_eq!(s.mission.world.npc(1).unwrap().credit, credit);
    let mut restored = resume(s);
    assert!(restored.replay("\"c.").is_err());
    assert_eq!(restored.mission.world.npc(1).unwrap().credit, credit);
}

/// Visit the exact BN dairy section, cross back without losing the visit
/// and collect the suit and credit from Barry just once.
#[test]
fn visit_a_named_section_and_report_back() {
    let mut s = field_job("isherwood_barry");
    assert!(s.mission.world.quest_ready(1));
    assert_eq!(s.mission.region_name(), "dairy_farm_isherwood_W");
    turn_in(&mut s, "MISSION_ISHERWOOD_BARRY_1", 20_000);
    assert_eq!(s.mission.community_report().unwrap().received, 1);
    let restored = resume(&s);
    let solo = "solo_Barry Isherwood";
    assert_eq!(restored.mission.world.npc(1).unwrap().faction, solo);
    let report = crate::report(&restored.mission);
    assert_eq!(
        report["reputation"][solo],
        serde_json::json!({"likes":0, "respect":0, "power":1})
    );
    assert_eq!(
        report["reputation"]["isherwood_family"],
        serde_json::json!({"likes":32, "respect":22, "power":12})
    );
}

/// The second Carlos errand needs an explicit conversation. Browsing the
/// requested contact, saving, and reopening the menu cannot complete it.
#[test]
fn deliver_the_message_to_the_assigned_survivor() {
    let mut s = field_job("isherwood_carlos");
    let id = s
        .mission
        .world
        .npcs()
        .find(|n| n.template == "isherwood_chris")
        .unwrap()
        .id;
    walk(&mut s, Some(id));
    s.replay("\"i").unwrap();
    let mut s = resume(&s);
    assert!(!s.mission.world.quest_ready(1));
    assert!(s.mission.world.quest_contact(id));
    s.key('.').unwrap();
    let mut s = resume(&s);
    assert!(s.mission.world.quest_ready(1));
    assert!(!s.mission.world.quest_contact(id));
    turn_in(&mut s, "MISSION_ISHERWOOD_CARLOS_2", 0);
}

/// The cabin already has bandits. Bind the mission to the extra marked
/// one, reject altered identity or map, and take the next job after returning.
#[test]
fn hostile_target_uses_one_permanent_resident_id() {
    use crt_core::community::QuestEvidence;
    let mut s = field_job("old_guard_rep");
    let w = &s.mission.world;
    let QuestEvidence::Person { npc, .. } = w
        .npc(1)
        .unwrap()
        .quest
        .as_ref()
        .unwrap()
        .evidence
        .as_ref()
        .unwrap()
    else {
        panic!("missing target")
    };
    let id = *npc;
    assert!(w.npcs().filter(|n| n.template == "bandit").count() > 1);
    assert!(!w.quest_ready(1));
    let (data, _) = checkout();
    for (key, value) in [
        ("npc", serde_json::json!(1)),
        ("zone", serde_json::json!("valley")),
        ("spoken", serde_json::json!(true)),
    ] {
        let mut bad = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        bad["community"]["npcs"][0]["quest"]["evidence"]["person"][key] = value;
        let mut pristine = s.initial.clone();
        let before = serde_json::to_value(pristine.world.snapshot().unwrap()).unwrap();
        let campaign = pristine.campaign.as_mut().unwrap();
        assert!(pristine
            .world
            .restore_snapshot(&serde_json::from_value(bad).unwrap(), |zone| campaign
                .restore_region(data, zone))
            .is_err());
        assert_eq!(
            before,
            serde_json::to_value(pristine.world.snapshot().unwrap()).unwrap()
        );
    }
    // Draw the nearby zombie away from the exit before entering the
    // west window diagonally. Hold the window to face one bandit at a time.
    s.key('2').unwrap();
    s.replay(&"5".repeat(20)).unwrap();
    walk(&mut s, None);
    assert!(s.mission.world.dangerous_trap(Point { x: 0, y: 11 }));
    s.replay("999").unwrap();
    assert_eq!(s.mission.world.player(), Point { x: 1, y: 11 });
    let mut killed_escort = false;
    for _ in 0..48 {
        let w = &s.mission.world;
        if !w.npc(id).unwrap().alive() {
            break;
        }
        assert!(!w.quest_ready(1));
        let foe = w
            .npcs()
            .find(|n| n.alive() && n.hostile && n.zone == w.active_zone() && w.npc_in_reach(n));
        if let Some(n) = foe {
            let other = n.id;
            let step = Direction::ALL
                .into_iter()
                .find(|&dir| w.player().neighbor(dir) == Some(n.position))
                .unwrap();
            s.key(crate::controls::step_key(step)).unwrap();
            if other != id && !s.mission.world.npc(other).unwrap().alive() {
                killed_escort = true;
                assert!(!s.mission.world.quest_ready(1));
            }
        } else {
            s.key('5').unwrap();
        }
    }
    assert!(killed_escort);
    assert!(s.mission.world.dangerous_trap(Point { x: 0, y: 11 }));
    assert!(!s.mission.world.npc(id).unwrap().alive());
    assert!(s.mission.world.quest_ready(1));
    turn_in(&mut s, "MISSION_OLD_GUARD_REP_1", 50_000);
    s.replay("\"a.").unwrap();
    let restored = resume(&s);
    let giver = restored.mission.world.npc(1).unwrap();
    let quest = giver.quest.as_ref().unwrap();
    assert_eq!(giver.credit, 50_000);
    assert_eq!(quest.id, "MISSION_OLD_GUARD_REP_2");
    assert_eq!(quest.status, QuestStatus::Active);
    let campaign = restored.mission.campaign.as_ref().unwrap();
    assert_eq!(campaign.field_route.len(), 8);
    assert_eq!(
        campaign.field_route[&RegionCoord::new(2, 0)].id,
        "evac_center_19"
    );
}

fn field_assignment(id: &str) -> Session<'static> {
    field_assignment_in(crate::mission::CampaignRules::pinned(), id)
}

fn field_assignment_in(
    campaign_rules: crate::mission::CampaignRules,
    id: &str,
) -> Session<'static> {
    let (data, maps) = checkout();
    let mut s = Session::new(
        Start {
            campaign: true,
            campaign_rules,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            quest_id: Some(id),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    s.replay("\"a.aeddvag").unwrap();
    let gate = s.mission.region_exit(Direction::East).unwrap();
    for _ in 0..96 {
        let here = s.mission.world.player();
        if here == gate {
            break;
        }
        // The burden of the clothes slows a dodge, so a zombie can grab here.
        if s.mission.world.grabbed() {
            s.replay("@g").unwrap();
            continue;
        }
        s.key('>').unwrap();
        // A monster pulled beside the route stops the guide; fight it and go on.
        if s.mission.world.player() == here {
            if let Some(dir) = Direction::ALL.into_iter().find(|&d| {
                here.neighbor(d).is_some_and(|p| {
                    s.mission
                        .world
                        .monsters()
                        .iter()
                        .any(|m| m.hp > 0 && m.position == p)
                })
            }) {
                s.key(crate::controls::step_key(dir)).unwrap();
            }
        }
    }
    assert_eq!(s.mission.world.player(), gate, "the gate was not reached");
    s.key('d').unwrap();
    resume(&s)
}

/// The first guard has a two-line greeting. Scroll on the field prompt
/// next to him, then load both a present save and a former hidden cursor.
#[test]
fn field_scrolling_keeps_a_reopenable_checkpoint() {
    let mut s = field_assignment("MISSION_BEGGAR_2_PERMISSION");
    let (data, maps) = checkout();
    let guard = s
        .mission
        .world
        .npcs()
        .find(|n| n.zone == s.mission.world.active_zone() && n.template == "guard")
        .unwrap()
        .id;
    walk(&mut s, Some(guard));
    s.replay("\"e").unwrap();
    assert!(s.community.field);
    let resident = s.community.selected(&s.mission.world).unwrap();
    assert_eq!(resident.id, guard);
    let count = s.community.dialogue(&s.mission, resident).len();
    assert!(count > 1);
    let canonical = checkpoint::encode(data, &s).unwrap();
    for key in ['j', 'k'] {
        s.key(key).unwrap();
        assert_eq!(checkpoint::encode(data, &s).unwrap(), canonical);
    }
    // Reproduce the old on-disk state, including its real checksum.
    s.community.index = 1;
    let repaired = resume(&s);
    assert_eq!(checkpoint::encode(data, &repaired).unwrap(), canonical);
    assert_eq!(
        checkpoint::encode(data, &resume(&repaired)).unwrap(),
        canonical
    );
    // Ordinary dialogue must keep its real reading position. No other
    // changes to the field prompt can be explained by the old scroll keys.
    let mut talk = s.community.clone();
    talk.field = false;
    assert_eq!(talk.clone().restore(&s.mission, s.mode).unwrap(), talk);
    for name in ["npc", "quest_index", "typing"] {
        let mut value = serde_json::to_value(&s.community).unwrap();
        value[name] = if name == "typing" {
            true.into()
        } else {
            1.into()
        };
        let altered: crate::controls::CommunityMenu = serde_json::from_value(value).unwrap();
        assert!(altered.restore(&s.mission, s.mode).is_err(), "{name}");
    }
    for (index, input) in [
        (count, crate::controls::CommunityInput::Talk),
        (1, crate::controls::CommunityInput::Mission),
    ] {
        s.community.index = index;
        s.community.input = input;
        let invalid = checkpoint::encode(data, &s).unwrap();
        assert!(checkpoint::decode_with_maps(&invalid, data, maps).is_err());
    }
}

/// Use normal shelter, route and field controls for a complete mission.
/// Saving beside the console must preserve the selected action and the
/// follow-up at a different station must survive the return trip.
#[test]
fn field_terminal_commits_once_and_queues_the_next_station() {
    let id = "MISSION_OLD_GUARD_NEC_COMMO_2";
    let mut s = field_assignment(id);
    assert_eq!(s.mission.region_name(), "shelter_2");
    let (quest, console, _) = s.mission.world.field_target().unwrap();
    assert_eq!(quest, id);
    let before = s.mission.world.elapsed_moves();
    s.replay("\"e").unwrap();
    assert!(s.key('.').is_err());
    assert_eq!(s.mission.world.elapsed_moves(), before);
    s.key('"').unwrap();
    for _ in 0..64 {
        let w = &s.mission.world;
        let route = Direction::ALL
            .into_iter()
            .filter_map(|d| console.neighbor(d))
            .filter_map(|p| w.walking_route_avoiding(p, Some(console)))
            .min_by_key(|r| r.moves)
            .unwrap();
        let Some(&step) = route.steps.first() else {
            break;
        };
        s.key(crate::controls::step_key(step)).unwrap();
    }
    s.replay("\"e").unwrap();
    let mut s = resume(&s);
    assert!(s.community.field);
    s.key('.').unwrap();
    let mut s = resume(&s);
    assert!(s.mission.world.quest_ready(1));
    turn_in(&mut s, id, 150_000);
    let w = &s.mission.world;
    assert_eq!(w.npc_quest(1).unwrap().id, "MISSION_OLD_GUARD_NEC_COMMO_3");
    let c = s.mission.campaign.as_ref().unwrap();
    assert_eq!(c.field_route[&RegionCoord::new(2, 0)].id, "station_radio");
    assert_eq!(c.field_route[&RegionCoord::new(3, 0)].id, "station_radio_1");
}

/// Resolve the original NPC template instead of silently substituting a
/// random quest giver. A null objective cannot start a field campaign.
#[test]
fn field_assignment_requires_a_matching_giver_and_real_objective() {
    let (data, maps) = checkout();
    for (quest_id, quest_giver) in [
        ("MISSION_NULL", None),
        ("MISSION_UNKNOWN", None),
        ("MISSION_FREE_MERCHANTS_EVAC_1", Some("isherwood_barry")),
    ] {
        assert!(Start {
            campaign: true,
            campaign_rules: crate::mission::CampaignRules::pinned(),
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            quest_id: Some(quest_id),
            quest_giver,
            ..Default::default()
        }
        .build(data, Some(maps))
        .is_err());
    }
}

/// Follow normal guide keys into the lab. The paused field screen must show
/// both rotated coordinates and preserve its selection across a checkpoint.
#[test]
fn mission_terminals_lab_panel_names_the_real_console_and_scanner() {
    let (data, maps) = checkout();
    let mut run = Session::new(
        Start {
            campaign: true,
            campaign_rules: crate::mission::CampaignRules::pinned(),
            seed: Some(42),
            survivor: Some(Survivor {
                strength: 20,
                dexterity: 20,
                melee: 10,
                ..Survivor::new(data)
            }),
            quest_id: Some("MISSION_GET_BLACK_BOX_TRANSCRIPT"),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    assert!(run.mission.region_exit(Direction::East).is_none());
    run.replay("\"a.aeddvag").unwrap();
    let gate = run.mission.region_exit(Direction::East).unwrap();
    for _ in 0..96 {
        if run.mission.world.player() == gate {
            break;
        }
        if run.mission.world.grabbed() {
            run.replay("@g").unwrap();
        } else {
            run.key('>').unwrap();
        }
    }
    assert_eq!(run.mission.world.player(), gate);
    run.key('d').unwrap();
    let w = &run.mission.world;
    let analyzer = w.analyzer().unwrap();
    let before = w.elapsed_moves();
    run.replay("\"e").unwrap();
    let mut run = resume(&run);
    for (language, text) in [(Language::Ko, "파란 칸"), (Language::En, "Blue pad")] {
        let frame = View {
            language,
            color: false,
        }
        .frame(&run, 56, 21);
        assert!(
            frame.contains("Mk IV Algorithmic Data Analyzer") && frame.contains(text),
            "{frame}"
        );
        for p in [analyzer.scanner, analyzer.console] {
            assert!(frame.contains(&format!("({},{})", p.x, p.y)), "{frame}");
        }
    }
    assert!(run.key('.').is_err());
    assert_eq!(run.mission.world.elapsed_moves(), before);
}

/// Reach the actual office counter from the shelter, take its item by id,
/// then return and hand it in once. Reload while the book is on the floor,
/// in the pack, and after the bank follow-up is offered.
#[test]
fn office_tower_retrieve_accounts_and_report_back() {
    const JOB: &str = "MISSION_GET_RECORD_ACCOUNTING";
    let (data, maps) = checkout();
    let mut game = Session::new(
        Start {
            campaign: true,
            campaign_rules: crate::mission::CampaignRules::pinned(),
            seed: Some(42),
            survivor: Some(Survivor {
                strength: 20,
                dexterity: 20,
                melee: 10,
                ..Survivor::new(data)
            }),
            quest_id: Some(JOB),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    assert!(game.mission.region_exit(Direction::East).is_none());
    game.replay("\"a.aeddvag").unwrap();
    let gate = game.mission.region_exit(Direction::East).unwrap();
    for _ in 0..96 {
        if game.mission.world.player() == gate {
            break;
        }
        if game.mission.world.grabbed() {
            game.replay("@g").unwrap();
        } else {
            game.key('>').unwrap();
        }
    }
    assert_eq!(game.mission.world.player(), gate);
    game.key('d').unwrap();
    assert_eq!(game.mission.region_name(), "office_tower");
    let mut game = resume(&game);
    let at = Point { x: 5, y: 32 };
    let w = &game.mission.world;
    let book = w
        .instances()
        .find(|i| i.position == Some(at) && w.item_id(i.kind) == "record_accounting")
        .unwrap()
        .id;
    assert!(!w.quest_ready(1));
    for _ in 0..180 {
        let w = &game.mission.world;
        if w.grabbed() {
            game.replay("@g").unwrap();
            continue;
        }
        if w.can_access_items(at) {
            break;
        }
        let route = Direction::ALL
            .into_iter()
            .filter_map(|d| at.neighbor(d))
            .filter_map(|p| w.walking_route_avoiding(p, Some(at)))
            .min_by_key(|r| r.moves)
            .unwrap();
        game.key(crate::controls::step_key(route.steps[0])).unwrap();
    }
    assert!(game.mission.world.can_access_items(at));
    game.replay(&format!(",{book}.")).unwrap();
    let mut game = resume(&game);
    assert_eq!(game.mission.world.instance(book).unwrap().position, None);
    turn_in(&mut game, JOB, 140_000);
    let game = resume(&game);
    assert!(game.mission.world.instance(book).is_none());
    assert_eq!(
        game.mission.world.npc_quest(1).unwrap().id,
        "MISSION_GET_SAFE_BOX"
    );
}

/// Travel with the normal campaign keys and confirm a conversation at the
/// real foreman. Reloading the prompt must neither grant nor duplicate paper.
#[test]
fn ranch_prospectus_input_preserves_the_foreman_and_pending_reward() {
    let old = crate::mission::CampaignRules::pinned();
    for rules in [old, crate::mission::CampaignRules::default()] {
        prospectus_in(rules, rules == old);
    }
}

fn prospectus_in(rules: crate::mission::CampaignRules, old: bool) {
    let mut run = field_assignment_in(rules, "MISSION_FREE_MERCHANTS_EVAC_3");
    let target = run.mission.world.ranch().unwrap().foreman;
    walk(&mut run, Some(target));
    run.replay("\"i").unwrap();
    let mut run = resume(&run);
    assert_eq!(
        run.community.selected(&run.mission.world).unwrap().id,
        target
    );
    for (language, text) in [
        (Language::Ko, "목장 안내서 받기"),
        (Language::En, "Ask for the ranch prospectus"),
    ] {
        let frame = View {
            language,
            color: false,
        }
        .frame(&run, 72, 27);
        assert!(frame.contains(text), "{frame}");
    }
    assert!(run.mission.world.ranch().unwrap().issued.is_none());
    run.key('.').unwrap();
    let mut run = resume(&run);
    let w = &run.mission.world;
    let id = w.ranch().unwrap().issued.unwrap();
    assert_eq!(w.instance(id).unwrap().position, Some(w.player()));
    assert_eq!(
        w.item_id(w.instance(id).unwrap().kind),
        "commune_prospectus"
    );
    assert!(!w.quest_contact(target));
    if old {
        let before = w.elapsed_moves();
        assert!(run.replay("\"i.").is_err());
        assert_eq!(run.mission.world.elapsed_moves(), before);
        return;
    }
    // With the paper issued the foreman is nobody's contact any more, so the
    // dot starts an ordinary conversation. It hands out no second paper.
    let papers = |w: &crt_core::World<'_>| {
        let kinds = w.instances().map(|it| w.item_id(it.kind));
        kinds.filter(|&id| id == "commune_prospectus").count()
    };
    run.replay("\"i.").unwrap();
    let w = &run.mission.world;
    assert_eq!(w.ranch().unwrap().issued, Some(id));
    assert_eq!(papers(w), 1);
    assert_eq!(w.talking_to(), Some(target));
}

/// Follow campaign movement and the real conversation menu, then reload
/// before and after confirming the same scavenger's guaranteed offer.
#[test]
fn supply_drop_bilingual_choices_and_confirmation_resume() {
    let mut s = field_assignment("MISSION_SCIENCE_REP_1");
    let id = s.mission.world.supply_drop().unwrap().scavenger;
    walk(&mut s, Some(id));
    // P saves in the live clients, so + selects the persuasion there.
    s.replay("\"+").unwrap();
    assert_eq!(s.community.input, crate::controls::CommunityInput::Persuade);
    s.key('h').unwrap();
    let mut s = resume(&s);
    assert_eq!(s.community.selected(&s.mission.world).unwrap().id, id);
    for (language, p, h) in [
        (Language::Ko, "설득", "위협"),
        (Language::En, "Persuade", "Intimidate"),
    ] {
        let frame = View {
            language,
            color: false,
        }
        .frame(&s, 72, 27);
        assert!(
            frame.contains("microcentrifuge")
                && frame.contains(&format!("+ {p}"))
                && frame.contains(&format!("H {h}")),
            "{frame}"
        );
    }
    assert!(s.mission.world.supply_drop().unwrap().issued.is_none());
    s.key('.').unwrap();
    let mut s = resume(&s);
    let w = &s.mission.world;
    let item = w.supply_drop().unwrap().issued.unwrap();
    assert_eq!(w.item_id(w.instance(item).unwrap().kind), "microcentrifuge");
    assert_eq!(s.mission.community_report().unwrap().received, 1);
    assert!(s.replay("\"p").is_err());
}

/// Walk from the shelter to B2 of the microlab and choose the console task
/// with the letters that a player types. The task once had the key R, which
/// restarted the campaign. The core tests cover the unlocking itself.
#[test]
fn security_console_task_is_chosen_from_the_work_menu() {
    use crate::client::tests::Table;
    use crt_core::overmap::Vertical;
    let (data, maps) = checkout();
    let mut s = Session::new(
        Start {
            campaign: true,
            campaign_rules: crate::mission::CampaignRules::pinned(),
            seed: Some(42),
            survivor: Some(Survivor {
                strength: 20,
                dexterity: 20,
                melee: 10,
                ..Survivor::new(data)
            }),
            quest_id: Some("MISSION_ROBOFAC_INTERCOM_4"),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    s.replay("\"a.aeddvag").unwrap();
    let approach = |s: &mut Session, goal: &dyn Fn(&crt_core::World, Point) -> bool| {
        for _ in 0..400 {
            let w = &s.mission.world;
            assert!(!s.mission.phase.finished(), "survivor died");
            if w.grabbed() {
                s.replay("@g").unwrap();
                continue;
            }
            if goal(w, w.player()) {
                return;
            }
            let (width, height) = (w.map().width(), w.map().height());
            let route = (0..width * height)
                .map(|i| Point {
                    x: i % width,
                    y: i / width,
                })
                .filter(|&p| goal(w, p))
                .filter_map(|p| w.walking_route(p))
                .min_by_key(|r| r.moves)
                .unwrap_or_else(|| panic!("no route on floor {}", w.elevation()));
            let key = crate::controls::step_key(route.steps[0]);
            s.key(key).unwrap();
        }
        panic!("the walk does not end");
    };
    let gate = s.mission.region_exit(Direction::East).unwrap();
    approach(&mut s, &|_, p| p == gate);
    s.key('d').unwrap();
    for _ in 0..2 {
        approach(&mut s, &|w, p| {
            w.map().at(p).is_some_and(|t| Vertical::Down.available(t))
        });
        s.key('[').unwrap();
    }
    assert_eq!(s.mission.region_name(), "physics_microlab");
    let commands = s.commands().to_owned();
    let mut table = Table::new(&s);
    table.type_keys("|z", &mut s);
    assert_eq!(s.homestead.input, crate::controls::HomesteadInput::Security);
    assert_eq!(s.commands(), commands);
    assert_eq!(s.mission.world.elevation(), -2);
}

/// The shelter menu must identify a real underground destination at the
/// smallest terminal width, including the direct security assignment.
#[test]
fn lab_routes_bilingual_destination_survives_reload() {
    let (data, maps) = checkout();
    for (id, ko, en, z) in [
        ("MISSION_SCIENCE_REP_4", "마이크로랩", "Microlab", "B2"),
        ("MISSION_SCIENCE_REP_5", "물류센터", "Logistics", "B4"),
        ("MISSION_TCL_CLEANUP_1", "보안동", "Security", "B5"),
    ] {
        let mut run = Session::new(
            Start {
                campaign: true,
                campaign_rules: crate::mission::CampaignRules::pinned(),
                seed: Some(42),
                survivor: Some(Survivor::new(data)),
                quest_id: Some(id),
                ..Default::default()
            }
            .build(data, Some(maps))
            .unwrap(),
        );
        run.replay("\"m").unwrap();
        let run = resume(&run);
        for (language, name) in [(Language::Ko, ko), (Language::En, en)] {
            for (width, height) in [(56, 21), (80, 24)] {
                let frame = View {
                    language,
                    color: false,
                }
                .frame(&run, width, height);
                assert!(frame.contains(&format!("{name} {z}")), "{frame}");
            }
        }
    }
}

/// Reopen the hospital menu after a campaign trip and a save. Both
/// languages must show the real device pair before the task is ready.
#[test]
fn hospital_blood_prompt_resumes_at_the_real_device_pair() {
    let mut s = field_assignment("MISSION_GET_ZOMBIE_BLOOD_ANAL");
    let before = s.mission.world.elapsed_moves();
    s.replay("\"e").unwrap();
    let mut s = resume(&s);
    for (language, text) in [
        (Language::Ko, "병원 의뢰"),
        (Language::En, "Hospital assignment"),
    ] {
        let frame = View {
            language,
            color: false,
        }
        .frame(&s, 72, 27);
        for expected in [text, "(29,40)", "(29,41)"] {
            assert!(frame.contains(expected), "{frame}");
        }
    }
    assert!(s.key('.').is_err());
    assert_eq!(s.mission.world.elapsed_moves(), before);
}

/// Walk to the site, open the live card menu and resume the same row.
/// A remote attempt must leave time and the on-card data unchanged.
#[test]
fn convoy_field_menu_resumes_with_the_correct_target_and_cost() {
    let mut game = field_assignment("MISSION_ROBOFAC_INTERCOM_2");
    assert_eq!(game.mission.region_name(), "road_ew");
    let start = game.mission.world.elapsed_moves();
    game.replay("\"ejk").unwrap();
    let mut game = resume(&game);
    assert!(game.community.field);
    let status = game.mission.world.convoy_status().unwrap();
    assert!(status.on_site);
    let body = status.corpse.unwrap();
    for (language, title, action) in [
        (Language::Ko, "호송대 기억 복사", "E 현장   . 확인"),
        (Language::En, "Convoy memory scan", "E scene   . confirm"),
    ] {
        for (width, height) in [(56, 21), (80, 24)] {
            let frame = View {
                language,
                color: false,
            }
            .frame(&game, width, height);
            for expected in [
                title,
                action,
                "J/K",
                &format!("({},{})", body.x, body.y),
                &format!("#{}", status.kit),
            ] {
                assert!(frame.contains(expected), "{expected} absent from {frame}");
            }
        }
    }
    assert!(game.key('.').is_err());
    assert_eq!(game.mission.world.elapsed_moves(), start);
    assert!(game
        .mission
        .world
        .convoy_status()
        .unwrap()
        .download
        .is_none());
}

/// What: the use menu asks a mind splicer for the data card, a zombie stops
/// the work, and the chosen one of two cards holds the copy in the end. Why:
/// BN's `MIND_SPLICER` asks for a card and goes on where it stopped. How:
/// stand on the casualty with two cards, choose the second one with the
/// commands of a client beside a zombie, then go on without it.
#[test]
fn a_mind_splicer_copies_onto_the_chosen_card() {
    use crate::{
        client::{tests::Table, Command},
        controls::{panels::SELECT, uses},
        view::panels::current,
    };
    let mut game = field_assignment_in(
        crate::mission::CampaignRules::default(),
        "MISSION_ROBOFAC_INTERCOM_2",
    );
    let world = &mut game.mission.world;
    let body = world.stand_on_test_casualty().unwrap();
    let spare = Direction::ALL
        .into_iter()
        .find_map(|d| {
            world
                .place_single_by_id(body.neighbor(d)?, "data_card")
                .ok()
        })
        .unwrap();
    world.apply(crt_core::Action::Pickup(spare));
    let status = world.convoy_status().unwrap();
    let (kit, cards) = (status.kit, status.cards);
    assert_eq!((cards.len(), cards[1]), (2, spare));

    let choose = |game: &mut Session<'static>, row: u64, action: char| {
        let command: Command = serde_json::from_value(serde_json::json!({
            "cmd": "choose", "panel": "use-item", "row": row, "action": action.to_string()
        }))
        .unwrap();
        Table::new(game).done(command, game);
    };
    // Open the use menu, ask for the cards and work on the one at `place`.
    let work = |game: &mut Session<'static>, place: usize| {
        game.open_panel(uses::PANEL.id).unwrap();
        let list = game.mission.world.item_uses();
        let kit = list.iter().find(|it| it.item == kit).unwrap();
        let row = uses::row(kit).unwrap();
        choose(game, row, SELECT);
        let start = game.mission.world.elapsed_moves();
        choose(game, row, '.');
        let list = current(game, Language::En).unwrap();
        assert_eq!(list.title, "Select storage media");
        assert_eq!(list.rows.len(), 2);
        assert_eq!(game.mission.world.elapsed_moves(), start);
        choose(game, list.rows[place].id, '.');
        assert!(game.mission.world.elapsed_moves() > start);
        View {
            language: Language::En,
            color: false,
        }
        .frame(game, 80, 24)
    };
    let mut calm = resume(&game);
    let world = &mut game.mission.world;
    let near = Direction::ALL.into_iter().any(|d| {
        let at = body.neighbor(d);
        at.is_some_and(|at| world.spawn_monster(at, "mon_zombie").is_ok())
    });
    assert!(near);
    let frame = work(&mut game, 1);
    assert!(frame.contains("You stop using the mind splicer"), "{frame}");
    let status = game.mission.world.convoy_status().unwrap();
    assert_eq!(
        (status.card, status.download.is_none()),
        (Some(spare), true)
    );
    assert!(status.remaining > 0 && status.remaining < status.moves);

    // A zombie can come during the work, so clear the place before each try.
    // The chosen card stays the first one once the work has begun.
    let finish = |game: &mut Session<'static>, first: usize| {
        let mut place = first;
        for _ in 0..40 {
            game.mission.world.stand_on_test_casualty().unwrap();
            let frame = work(game, place);
            if game.mission.world.convoy_status().unwrap().ready {
                assert!(frame.contains("memory banks"), "{frame}");
                return;
            }
            place = 0;
        }
        panic!("the work never ends");
    };
    finish(&mut game, 0);
    finish(&mut calm, 1);
    let loaded = resume(&calm);
    let copy = loaded.mission.world.convoy_status().unwrap().download;
    assert_eq!(copy.unwrap().drive, spare);
}

/// The offer names a basement section, so a ground-floor-only search
/// would lose both the building and the direction from the shelter.
#[test]
fn photonics_offer_displays_the_basement_in_both_languages() {
    let (data, maps) = checkout();
    let mut s = Session::new(
        Start {
            campaign: true,
            campaign_rules: crate::mission::CampaignRules::pinned(),
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            quest_id: Some("MISSION_ROBOFAC_INTERCOM_3"),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    s.replay("\"m").unwrap();
    for (language, direction) in [(Language::Ko, "동쪽"), (Language::En, "East")] {
        for (width, height) in [(56, 21), (80, 24)] {
            let frame = View {
                language,
                color: false,
            }
            .frame(&s, width, height);
            for expected in [
                direction,
                "nanofabricator template",
                "B1",
                language.text("무너진 빌딩", "Collapsed tower"),
            ] {
                assert!(frame.contains(expected), "{frame}");
            }
        }
    }
    assert_eq!(s.mission.world.elapsed_moves(), 0);
}

/// The quest is issued by the intercom, and the last shaft is at B10.
/// Only accepting the job makes the eastern route available.
#[test]
fn anomaly_destination_is_on_the_intercom_panel() {
    let (data, maps) = checkout();
    let mut run = Session::new(
        Start {
            campaign: true,
            campaign_rules: crate::mission::CampaignRules::pinned(),
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            quest_id: Some("MISSION_ROBOFAC_INTERCOM_4"),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    assert!(run.mission.region_exit(Direction::East).is_none());
    run.replay("\"m").unwrap();
    let mut run = resume(&run);
    for (language, label) in [
        (Language::Ko, "물리 연구소 B10"),
        (Language::En, "Physics lab B10"),
    ] {
        for (cols, rows) in [(56, 21), (80, 24)] {
            let frame = View {
                language,
                color: false,
            }
            .frame(&run, cols, rows);
            assert!(
                frame.contains(label) && frame.contains("PROCEDURE 025-EPSILON"),
                "{frame}"
            );
        }
    }
    run.replay("a.").unwrap();
    let run = resume(&run);
    assert!(run.mission.region_exit(Direction::East).is_some());
    assert!(!run.mission.world.quest_ready(1));
}

/// Walk with the keys of a player.
fn reach(run: &mut Session<'_>, target: Point) {
    // The whole ranch is 216 squares wide.
    for _ in 0..240 {
        let w = &run.mission.world;
        if w.player() == target {
            return;
        }
        if w.grabbed() {
            run.replay("@g").unwrap();
            continue;
        }
        let route = w.walking_route(target).unwrap_or_else(|| {
            panic!(
                "cannot reach {target:?} from {:?} in {}",
                w.player(),
                run.mission.region_name()
            )
        });
        run.key(crate::controls::step_key(route.steps[0])).unwrap();
    }
    panic!(
        "stopped at {:?} on way to {target:?}",
        run.mission.world.player()
    )
}

/// Report the prospectus with real campaign controls and walk to the garage of
/// the ranch.
fn at_the_garage(rules: CampaignRules) -> Session<'static> {
    let job = "MISSION_FREE_MERCHANTS_EVAC_3";
    let (catalog, maps) = checkout();
    let mut run = Session::new(
        Start {
            campaign: true,
            campaign_rules: rules,
            seed: Some(42),
            quest_id: Some(job),
            survivor: Some(Survivor {
                strength: 20,
                dexterity: 20,
                melee: 10,
                ..Survivor::new(catalog)
            }),
            ..Default::default()
        }
        .build(catalog, Some(maps))
        .unwrap(),
    );
    run.replay("\"a.aeddvag").unwrap();
    let gate = run.mission.region_exit(Direction::East).unwrap();
    for _ in 0..96 {
        if run.mission.world.player() == gate {
            break;
        }
        run.key('>').unwrap();
    }
    run.key('d').unwrap();
    let foreman = run.mission.world.ranch().unwrap().foreman;
    walk(&mut run, Some(foreman));
    run.replay("\"i.").unwrap();
    let paper = run.mission.world.ranch().unwrap().issued.unwrap();
    run.replay(&format!(",{paper}.")).unwrap();
    turn_in(&mut run, job, 50_000);
    for _ in 0..2 {
        let at = run.mission.region_exit(Direction::East).unwrap();
        reach(&mut run, at);
        run.key('d').unwrap();
    }
    assert_eq!(run.mission.region_name(), "evac_center_8");
    run
}

/// The square from which the survivor works the winch at row `y` of the garage.
fn beside_the_winch(run: &Session, y: u16) -> Point {
    let route = &run.mission.campaign.as_ref().unwrap().field_route;
    let sections = route[&run.mission.region_coord()].sections(0).unwrap();
    let garage = sections.iter().find(|s| s.map == "evac_center_8").unwrap();
    garage.translate(Point { x: 16, y }).unwrap()
}

/// An enemy in sight that neither moves nor strikes, for work that asks.
fn watch(run: &mut Session) {
    let world = &mut run.mission.world;
    let here = world.player();
    let near = |v: u16| v.saturating_sub(4)..=v + 4;
    let squares = near(here.y).flat_map(|y| near(here.x).map(move |x| Point { x, y }));
    let mut free = squares
        .filter(|at| here.x.abs_diff(at.x).max(here.y.abs_diff(at.y)) >= 3)
        .filter(|&at| world.map().standing_cost(at).is_some() && world.can_see(at));
    let at = free.next().expect("a square in sight");
    world.spawn_monster(at, "debug_mon").unwrap();
}

/// Press the keys at the screen, where a question can open.
fn type_keys(desk: &mut Table, run: &mut Session<'static>, keys: &str) {
    for key in keys.chars() {
        desk.press(Input::Char(key), run);
    }
}

/// The question that is open ends like this.
fn asks(run: &Session, ko: &str, en: &str) {
    for (language, end) in [(Language::Ko, ko), (Language::En, en)] {
        let list = crate::view::panels::current(run, language).expect("a question");
        assert!(list.title.ends_with(end), "{}", list.title);
    }
}

/// What: a disturbed winch asks with its own verb. Yes leaves the door as it
/// was, and No turns on until the door is open.
/// Why: BN turns the winch as an activity, and half a minute of it was lost.
/// How: an enemy watches the survivor at the garage of the ranch. Only games
/// with a scenario have such questions, so the test makes it one.
#[test]
fn a_disturbed_winch_asks() {
    let mut run = at_the_garage(CampaignRules::Wave(Wave::CURRENT));
    let at = beside_the_winch(&run, 3);
    reach(&mut run, at);
    watch(&mut run);
    run.mission.campaign.as_mut().unwrap().scenario_world = true;
    let mut desk = Table::new(&run);
    type_keys(&mut desk, &mut run, "|6g.");
    asks(
        &run,
        "윈치 작동시키기(을)를 멈춥니까?",
        "Stop working the winch?",
    );
    assert_eq!(run.mission.world.ranch_gate_open(), Some(false));
    let start = run.mission.world.elapsed_moves();
    desk.press(Input::Char('y'), &mut run);
    assert_eq!(run.mode, Mode::Move);
    assert_eq!(run.mission.world.elapsed_moves(), start);
    assert_eq!(run.mission.world.ranch_gate_open(), Some(false));
    type_keys(&mut desk, &mut run, "|6g.");
    for _ in 0..40 {
        if run.mission.world.ranch_gate_open() == Some(true) {
            break;
        }
        asks(
            &run,
            "윈치 작동시키기(을)를 멈춥니까?",
            "Stop working the winch?",
        );
        desk.press(Input::Char('n'), &mut run);
    }
    assert_eq!(run.mode, Mode::Move);
    assert_eq!(run.mission.world.ranch_gate_open(), Some(true));
}

/// Reload before confirming the winch and after each operation, on both sides
/// of the garage.
#[test]
fn ranch_winch_keys_and_bilingual_gate_feedback_survive_reload() {
    use crt_core::community::WinchResult;
    let mut run = at_the_garage(CampaignRules::pinned());
    for (y, result, ko, en) in [
        (
            3,
            WinchResult::Opened,
            "차고 윈치로 문 열기",
            "winch the garage door open",
        ),
        (
            1,
            WinchResult::Closed,
            "차고 윈치로 문 닫기",
            "winch the garage door shut",
        ),
    ] {
        let control_side = beside_the_winch(&run, y);
        reach(&mut run, control_side);
        let start = run.mission.world.elapsed_moves();
        run.replay("|6g").unwrap();
        run = resume(&run);
        for (language, label) in [(Language::Ko, ko), (Language::En, en)] {
            for (cols, rows) in [(56, 21), (80, 24)] {
                let frame = View {
                    language,
                    color: false,
                }
                .frame(&run, cols, rows);
                assert!(frame.contains(label), "{frame}");
            }
        }
        assert_eq!(run.mission.world.elapsed_moves(), start);
        run.key('.').unwrap();
        let mut before = start;
        for _ in 0..4 {
            let report = run.mission.homestead_report().unwrap();
            assert!(report.moves > 0);
            assert_eq!(run.mission.world.elapsed_moves(), before + report.moves);
            if report.winch != Some(WinchResult::Interrupted) {
                break;
            }
            // A wound from the return trip can interrupt a long action.
            // Resuming the report cannot move a shutter behind the player.
            assert!(!report.completed);
            run = resume(&run);
            assert_eq!(run.mission.world.ranch_gate_open(), Some(y == 1));
            before = run.mission.world.elapsed_moves();
            run.replay("|6g.").unwrap();
        }
        let report = run.mission.homestead_report().unwrap();
        assert_eq!(report.winch, Some(result), "{report:?}");
        assert!(report.completed);
        assert_eq!(run.mission.world.elapsed_moves(), before + report.moves);
        run = resume(&run);
        assert_eq!(run.mission.homestead_report().unwrap().winch, Some(result));
        assert_eq!(run.mission.world.ranch_gate_open(), Some(y == 3));
    }
}

/// Accept by giver and by the first job ID. Reopening must keep the
/// same sites in order, including the mill before its later trade visit.
#[test]
fn mission_chains_select_the_same_route_by_issuer_and_by_first_job() {
    use crt_core::overmap::RegionCoord;
    let (data, maps) = checkout();
    let catalog = data.community_catalog().unwrap();
    let merchant = ("evac_center_18", "evac_center_18");
    let mill = ("Occupied Lumbermill", "lumbermill_1_1_ocu");
    for (giver, route) in [
        (
            "isherwood_claire",
            &[("cabin_isherwood", "cabin_isherwood")][..],
        ),
        ("NPC_cabin_chemist", &[merchant][..]),
        ("NPC_lumbermill_merchant", &[mill, merchant][..]),
        ("NPC_scrap_trader", &[merchant][..]),
    ] {
        let id = catalog.templates()[giver].mission.as_deref().unwrap();
        for (quest_giver, quest_id) in [(Some(giver), None), (None, Some(id))] {
            let mut s = Session::new(
                Start {
                    campaign: true,
                    campaign_rules: crate::mission::CampaignRules::pinned(),
                    seed: Some(42),
                    survivor: Some(Survivor::new(data)),
                    quest_giver,
                    quest_id,
                    ..Default::default()
                }
                .build(data, Some(maps))
                .unwrap(),
            );
            s.replay("\"a.").unwrap();
            let restored = resume(&s);
            let campaign = restored.mission.campaign.as_ref().unwrap();
            assert_eq!(campaign.quest_id.as_deref(), Some(id));
            assert_eq!(campaign.quest_giver.as_deref(), Some(giver));
            assert_eq!(campaign.field_route.len(), route.len(), "{giver} / {id}");
            assert_eq!(campaign.quest_site.as_ref().unwrap().id, route[0].0);
            for (index, &(building, section)) in route.iter().enumerate() {
                let at = RegionCoord::new(index as i32 + 1, 0);
                let actual = &campaign.field_route[&at];
                assert_eq!(actual.id, building, "{giver} / {id} at {at:?}");
                assert!(
                    actual.sections(0).unwrap().iter().any(|s| s.map == section),
                    "{id} -> {building} missing {section}"
                );
            }
        }
    }
}

/// Walk the campaign route, read the agreement prompt in both languages,
/// save mid-conversation, carry the signed document home and report once.
#[test]
fn mission_chains_negotiate_a_trade_agreement_with_normal_keys() {
    let id = "MISSION_SCRAPPER_SET_TRADE_ROUTE";
    let mut run = field_assignment(id);
    let merchant = run
        .mission
        .world
        .npcs()
        .find(|n| n.template == "evac_merchant")
        .unwrap()
        .id;
    walk(&mut run, Some(merchant));
    run.replay("\"i").unwrap();
    let mut run = resume(&run);
    for (language, label) in [
        (Language::Ko, "교역 계약서 받기"),
        (Language::En, "Collect the trade agreement"),
    ] {
        for (cols, rows) in [(56, 21), (80, 24)] {
            let frame = View {
                language,
                color: false,
            }
            .frame(&run, cols, rows);
            assert!(frame.contains(label), "{frame}");
        }
    }
    run.key('.').unwrap();
    let mut run = resume(&run);
    assert!(!run.mission.world.quest_contact(merchant));
    let paper = run
        .mission
        .world
        .instances()
        .find(|i| run.mission.world.item_id(i.kind) == "trade_writ_scrap")
        .unwrap()
        .id;
    run.replay(&format!(",{paper}.")).unwrap();
    turn_in(&mut run, id, 10_000);
    assert!(run.mission.world.instance(paper).is_none());
}

/// Stop at the first clear view of Carlos's contact. Only dialogue is
/// available until the player walks closer, even across a menu reload.
#[test]
fn mission_chains_restrict_distant_contacts_to_the_requested_message() {
    use unicode_width::UnicodeWidthStr;
    let mut s = field_job("isherwood_carlos");
    let contact = s
        .mission
        .world
        .npcs()
        .find(|n| n.template == "isherwood_chris")
        .unwrap()
        .id;
    for _ in 0..96 {
        let w = &s.mission.world;
        let npc = w.npc(contact).unwrap();
        if w.in_talking_range(npc) {
            break;
        }
        let route = Direction::ALL
            .into_iter()
            .filter_map(|d| npc.position.neighbor(d))
            .filter_map(|at| w.walking_route_avoiding(at, Some(npc.position)))
            .min_by_key(|r| r.moves)
            .unwrap();
        s.key(crate::controls::step_key(route.steps[0])).unwrap();
    }
    let w = &s.mission.world;
    assert!(!w.npc_in_reach(w.npc(contact).unwrap()));
    assert!(w.can_see(w.npc(contact).unwrap().position));
    s.replay("\"i").unwrap();
    let mut s = resume(&s);
    let info = s.community_info();
    assert_eq!(info["selected"], contact);
    assert_eq!(info["contact_requested"], true);
    assert!(info.get("mission").is_none() && info.get("goods").is_none());
    assert_eq!(info["conversation"]["stock"], serde_json::json!({}));
    for (language, message, hidden) in [
        (
            Language::Ko,
            "의뢰 메시지 전달",
            ["A 수락", "C 완료", "F 동행", "B 구매", "D 식량 기부"],
        ),
        (
            Language::En,
            "Deliver the mission message",
            ["A accept", "C finish", "F follow", "B buy", "D donate"],
        ),
    ] {
        assert_eq!(language.actions(&s), (true, vec![('.', message)]));
        for (cols, rows) in [(56, 21), (80, 24)] {
            let frame = View {
                language,
                color: false,
            }
            .frame(&s, cols, rows);
            assert!(frame.contains(message) && frame.contains("J/K"), "{frame}");
            assert!(
                frame.lines().all(|line| line.width() <= usize::from(cols)),
                "{frame}"
            );
            assert!(hidden.iter().all(|text| !frame.contains(text)), "{frame}");
        }
    }
    let before = s.mission.world.elapsed_moves();
    for key in "mnafucxgvtbsdph".chars() {
        assert!(s.key(key).is_err(), "{key}");
    }
    let mut altered = s.community.clone();
    altered.input = crate::controls::CommunityInput::Buy;
    assert!(altered.restore(&s.mission, s.mode).is_err());
    assert_eq!(s.mission.world.elapsed_moves(), before);
    assert!(!s.mission.world.quest_ready(1));
    s.key('.').unwrap();
    let mut s = resume(&s);
    assert!(s.mission.world.quest_ready(1));
    assert!(!s
        .mission
        .world
        .in_talking_range(s.mission.world.npc(contact).unwrap()));
    turn_in(&mut s, "MISSION_ISHERWOOD_CARLOS_2", 0);
}

/// A resident without a request only has something to say. The first screen
/// must not offer to confirm, and pressing '.' anyway must explain that,
/// instead of naming requirements. Talk to the first guard in both languages.
#[test]
fn a_greeting_alone_offers_nothing_to_confirm() {
    let mut game = campaign(42, None, None);
    game.key('"').unwrap();
    for (language, hint, answer) in [
        (
            Language::Ko,
            ". 실행",
            "이 말이 전부입니다. 의뢰·명령·거래를 고르세요.",
        ),
        (
            Language::En,
            ". confirm",
            "That is all. Pick a job, order or trade.",
        ),
    ] {
        let view = View {
            language,
            color: false,
        };
        let before = view.frame(&game, 56, 21);
        assert!(!before.contains(hint), "{before}");
        assert!(game.key('.').is_err());
        let after = view.frame(&game, 56, 21);
        assert!(after.contains(answer), "{after}");
    }
}

/// What: a field hunt assignment shows its localized title, remaining target
/// count, and no unusable field-action shortcut in both English and Korean.
/// Why: #362 printed raw `MISSION_ISHERWOOD_JESSE_1`, `×5`, and `E field action`
/// even though `perform_field` rejects hunts. How: start Jesse's hunt via
/// `field_assignment`, travel to the field site, and inspect the `"` panel.
#[test]
fn jesse_hunt_panel_shows_title_and_omits_field_action() {
    let mut s = field_assignment("MISSION_ISHERWOOD_JESSE_1");
    let info = s.mission.world.field_site_info().unwrap();
    assert!(!info.actionable);
    let (remaining, total, ready) = info.hunt.unwrap();
    assert_eq!(remaining, total);
    assert!(!ready);
    s.replay("\"e").unwrap();
    for (language, forbidden) in [
        (Language::En, "E field action"),
        (Language::Ko, "E 현장 행동"),
    ] {
        let screen = View {
            language,
            color: false,
        }
        .frame(&s, 80, 24);
        assert!(!screen.contains("MISSION_ISHERWOOD_JESSE_1"), "{screen}");
        assert!(!screen.contains(forbidden), "{screen}");
        assert!(screen.contains(&format!("{remaining}/{total}")), "{screen}");
    }
}
