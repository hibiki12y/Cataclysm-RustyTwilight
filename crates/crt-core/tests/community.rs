//! NPC placement, real inventory hand-ins, barter, combat and camp upkeep.
#[path = "community/lesson.rs"]
mod lesson;
#[path = "community/payment.rs"]
mod payment;
#[path = "community/standing.rs"]
mod standing;

use crt_core::{
    community::{CommunityCatalog, Duty, Goal, NpcAction, QuestStatus},
    overmap::{
        Frontier, LevelCoord, Overmap,
        Vertical::{Down, Up},
    },
    Action, Catalog,
    Direction::{East, West},
    Item, MapLibrary, MapSpec, NeedDeath, Outcome, Point, World,
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path, sync::OnceLock};

const HOUR: u32 = 360_000;
fn p(x: u16) -> Point {
    Point { x, y: 0 }
}
type Checkout = (
    &'static Catalog,
    &'static MapLibrary,
    &'static CommunityCatalog,
);

fn checkout() -> Checkout {
    static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    let (data, maps) = DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_with_maps(&root).unwrap()
    });
    (data, maps, data.community_catalog().unwrap())
}
fn blank(data: &Catalog) -> World<'_> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":[".........."],"fill_ter":"t_floor"})).unwrap();
    let mut world = World::new(spec.build(data).unwrap(), p(0)).unwrap();
    world.set_manual_pickup(true);
    world
}
fn game() -> World<'static> {
    let (data, _, catalog) = checkout();
    let mut w = blank(data);
    w.enable_community(catalog).unwrap();
    w
}
fn bytes(w: &World<'_>) -> Vec<u8> {
    serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
}
fn resume(w: &World<'_>) -> World<'static> {
    let mut fresh = game();
    fresh
        .restore_snapshot(&serde_json::from_slice(&bytes(w)).unwrap(), |_| {
            Ok(blank(checkout().0))
        })
        .unwrap();
    assert_eq!(bytes(w), bytes(&fresh));
    fresh
}
fn complete() -> NpcAction {
    NpcAction::Complete {
        skills: BTreeMap::new(),
    }
}
fn custom(mission: Value) -> CommunityCatalog {
    CommunityCatalog::from_json(&json!([
        {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
        {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
        {"type":"npc","id":"guardian","name_suffix":"guardian","class":"helper","faction":"camp","mission_offered":"job"},
        mission
    ]).to_string()).unwrap()
}

/// Confirm that separate BN template, class, dialogue and faction records
/// resolve against the checkout and the original prices use cents.
#[test]
fn checkout_definitions_and_legacy_prices() {
    let (data, _, c) = checkout();
    assert_eq!(
        (
            c.templates().len(),
            c.classes().len(),
            c.factions().len(),
            c.missions().len()
        ),
        (111, 99, 17, 177)
    );
    assert_eq!(
        c.missions()
            .values()
            .filter(|d| d.goal != Goal::Unsupported)
            .count(),
        176
    );
    assert_eq!(
        c.standard()
            .missions()
            .values()
            .filter(|d| d.goal != Goal::Unsupported)
            .count(),
        150
    );
    assert_eq!(c.missions()["MISSION_NULL"].goal, Goal::Unsupported);
    assert_eq!(
        c.legacy()
            .missions()
            .values()
            .filter(|d| d.goal != Goal::Unsupported)
            .count(),
        124
    );
    assert_eq!(
        c.standard().missions()["MISSION_OLD_GUARD_REP_2"].goal,
        Goal::Unsupported
    );
    assert_eq!(
        c.standard().missions()["MISSION_FREE_MERCHANTS_EVAC_2"].goal,
        Goal::Unsupported
    );
    assert_eq!(
        c.missions()["MISSION_GET_INHALER"].deadline_days,
        Some([30, 48])
    );
    assert_eq!(c.factions()["free_merchants"].likes, 30);
    assert!(c.factions()["hells_raiders"].hostile);
    let hover = data.item_definition("hover_repulsor").unwrap();
    assert_eq!(
        (hover.price, hover.price_postapoc),
        (5_000_000_000, Some(100_000))
    );
    for rule in c.templates().values() {
        let mut w = game();
        let id = w.spawn_npc(&rule.id, p(1)).unwrap();
        assert_eq!(
            w.talk_npc(id).is_ok(),
            !w.npc(id).unwrap().hostile,
            "{}",
            rule.id
        );
        let mut fresh = game();
        fresh
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(fresh.npc(id), w.npc(id));
    }
}

/// Original shelter mission hands over a bag. Returning it with 20
/// stalks but without survival skill must return every reserved object.
#[test]
fn cattail_mission_requires_items_and_training_and_pays_once() {
    let mut w = game();
    let id = w.spawn_npc("NPC_evac_shelter_survivor", p(1)).unwrap();
    let dialogue = w.talk_npc(id).unwrap();
    assert!(dialogue.offer.unwrap().contains("cattail"));
    let bag = w.interact_npc(id, NpcAction::Accept).unwrap().received[0];
    assert_eq!(w.item_id(w.instance(bag).unwrap().kind), "duffelbag");
    w.place_item_by_id(p(1), "cattail_stalk", 20).unwrap();
    let before = bytes(&w);
    assert!(w.interact_npc(id, complete()).is_err());
    assert_eq!(bytes(&w), before);
    let mut w = resume(&w);
    let result = w
        .interact_npc(
            id,
            NpcAction::Complete {
                skills: BTreeMap::from([("survival".to_string(), 1)]),
            },
        )
        .unwrap();
    assert_eq!(result.learned, ["cattail_jelly"]);
    assert!(w.learned_from_npcs("cattail_jelly"));
    assert_eq!(
        w.npc(id).unwrap().quest.as_ref().unwrap().status,
        QuestStatus::Completed
    );
    let packaged = w.instances().find_map(|it| w.contents(it.id)).unwrap();
    assert_eq!(w.item_id(packaged.kind), "cattail_jelly");
    assert_eq!(packaged.id, result.received[0]);
    assert_eq!(packaged.charges, 7);
    assert!(w.instance(bag).is_none() && w.items_at(p(1)).is_empty());
    assert_eq!(w.reputation("no_faction").unwrap().likes, 5);
    let mut restored = resume(&w);
    assert!(restored.interact_npc(id, complete()).is_err());
    assert!(restored.interact_npc(id, NpcAction::Accept).is_err());
    assert_eq!(bytes(&w), bytes(&restored));
}

/// Hand in six distinct monster drops. Check the follow-up, local
/// reputation discount, physical battery and finite supply after loading.
#[test]
fn broker_credit_buys_one_physical_battery() {
    let mut w = game();
    let id = w.spawn_npc("NPC_homeless_broker", p(1)).unwrap();
    let battery = "light_disposable_cell";
    let before = w.npc_buy_price(id, battery).unwrap();
    assert!(w.interact_npc(id, NpcAction::Buy(battery.into())).is_err());
    assert_eq!(w.elapsed_moves(), 0);
    w.interact_npc(id, NpcAction::Accept).unwrap();
    w.place_item_by_id(p(1), "slime_scrap", 7).unwrap();
    let report = w.interact_npc(id, complete()).unwrap();
    assert_eq!(report.credit, 4000);
    assert_eq!(w.items_at(p(1))[0].1, 1);
    assert_eq!(w.npc_quest(id).unwrap().id, "MISSION_HUNT_ANTS");
    let price = w.npc_buy_price(id, battery).unwrap();
    assert!(price < before);
    let mut w = resume(&w);
    let report = w.interact_npc(id, NpcAction::Buy(battery.into())).unwrap();
    assert_eq!(report.credit, 4000 - price);
    let cell = report.received[0];
    assert!(w.battery(cell).unwrap().charges > 0);
    assert_eq!(w.instance(cell).unwrap().position, Some(p(0)));
    assert!(w.npc_buy_price(id, battery).is_none());
    assert!(w.interact_npc(id, NpcAction::Sell(cell)).is_err());
    assert!(matches!(
        w.apply(Action::Pickup(cell)),
        Outcome::PickedUp(_)
    ));
    let value = w.npc_sell_price(id, cell).unwrap();
    let sold = w.interact_npc(id, NpcAction::Sell(cell)).unwrap();
    assert_eq!(sold.credit, 4000 - price + value);
    assert!(w.instance(cell).is_none());
    assert_eq!(w.npc(id).unwrap().stock[battery], 1);
    resume(&w);
}

/// Move three steps beside a live follower, guard a doorway and resume
/// a different zone. Re-entering an occupied landing must be free.
#[test]
fn physical_follower_crosses_zones_and_guard_stays() {
    let mut w = game();
    let id = w.spawn_npc("survivor_camper", p(1)).unwrap();
    w.interact_npc(id, NpcAction::Follow).unwrap();
    for x in 1..=3 {
        assert_eq!(w.apply(Action::Step(East)), Outcome::Moved);
        assert_eq!(w.player(), p(x));
        assert_eq!(w.npc(id).unwrap().position, p(x - 1));
    }
    let data = checkout().0;
    w.enter_zone_at("outpost", Some(blank(data)), p(4)).unwrap();
    assert_eq!(w.npc(id).unwrap().zone, "outpost");
    assert_eq!(w.npc(id).unwrap().position, p(3));
    w.interact_npc(id, NpcAction::Guard).unwrap();
    w.enter_zone("valley", None).unwrap();
    let mut w = resume(&w);
    let before = bytes(&w);
    assert!(w.enter_zone_at("outpost", None, p(3)).is_err());
    assert_eq!(bytes(&w), before);
    w.enter_zone("outpost", None).unwrap();
    assert_eq!(w.apply(Action::Step(West)), Outcome::Moved);
    assert_eq!(w.npc(id).unwrap().position, p(4));
}

/// Use the real ladder and underground map, keeping the same companion
/// id above and below ground and after a two-map checkpoint.
#[test]
fn stairs_take_a_nearby_companion() {
    let (data, maps, c) = checkout();
    let plan = Frontier::new(42);
    let surface = Overmap::new(42);
    let make = || {
        let mut w = World::new(
            surface.generate_layered(data).unwrap(),
            surface.vertical_access(Down).unwrap(),
        )
        .unwrap();
        w.enable_community(c).unwrap();
        w
    };
    let mut w = make();
    let id = w
        .spawn_npc("survivor_camper", w.player().neighbor(East).unwrap())
        .unwrap();
    w.interact_npc(id, NpcAction::Follow).unwrap();
    plan.travel_vertical(&mut w, maps, Down).unwrap();
    assert_eq!(w.npc(id).unwrap().zone, "level/0/0/-1");
    let mut fresh = make();
    fresh
        .restore_snapshot(&w.snapshot().unwrap(), |zone| {
            Ok(plan
                .generate_level(data, maps, LevelCoord::from_zone_id(zone).unwrap())?
                .world)
        })
        .unwrap();
    assert_eq!(bytes(&w), bytes(&fresh));
    plan.travel_vertical(&mut fresh, maps, Up).unwrap();
    assert_eq!(fresh.npc(id).unwrap().zone, "valley");
    assert_eq!(fresh.npcs().count(), 1);
}

/// Verify that a forager walks to the cache, removes the real meal and
/// carries its energy back. Parked residents keep drinking and eating.
#[test]
fn foragers_and_parked_camp_use_real_provisions() {
    let mut w = game();
    let data = checkout().0;
    let bottle = w.place_single_by_id(p(1), "bottle_plastic").unwrap();
    w.place_liquid(bottle, data.item_kind("water_clean").unwrap(), 2)
        .unwrap();
    assert!(matches!(
        w.apply(Action::Pickup(bottle)),
        Outcome::PickedUp(_)
    ));
    let id = w.spawn_npc("NPC_homeless_broker", p(1)).unwrap();
    w.interact_npc(id, NpcAction::Follow).unwrap();
    w.interact_npc(id, NpcAction::Settle).unwrap();
    w.interact_npc(id, NpcAction::Donate(bottle)).unwrap();
    assert_eq!(w.contents(bottle).unwrap().charges, 1);
    assert_eq!(w.camp().unwrap().water, 50);
    let meal = w.place_single_by_id(p(7), "jerky").unwrap();
    w.interact_npc(id, NpcAction::Forage).unwrap();
    assert_eq!(w.npc(id).unwrap().position, p(2));
    let mut fresh = resume(&w);
    for w in [&mut w, &mut fresh] {
        w.advance_time(1500).unwrap();
        assert!(w.instance(meal).is_none());
        assert_eq!(w.camp().unwrap().food_kcal, 348);
        assert_eq!(w.npc(id).unwrap().duty, Duty::Settled);
        w.enter_zone("away", Some(blank(data))).unwrap();
        w.advance_time(4 * HOUR).unwrap();
        let camp = w.camps().next().unwrap();
        assert_eq!(camp.water, 10);
        assert!(camp.food_kcal < 348);
        assert_eq!(w.npc(id).unwrap().needs.thirst, 8);
    }
    assert_eq!(bytes(&w), bytes(&fresh));
    let mut w = resume(&w);
    w.advance_time(101 * HOUR).unwrap();
    assert_eq!(w.npc(id).unwrap().needs.death, Some(NeedDeath::Dehydration));
    assert_eq!(w.npc(id).unwrap().hp, 0);
    resume(&w);
}

/// The nearest meal is across a wall. Walk away from it to reach a
/// second stack, then return and finish the job without taking the first.
#[test]
fn foragers_skip_food_beyond_a_wall() {
    let (data, _, rules) = checkout();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":["..#......","..#......"], "fill_ter":"t_floor","terrain":{"#":"t_wall"}
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), Point { x: 3, y: 1 }).unwrap();
    w.enable_community(rules).unwrap();
    let id = w.spawn_npc("survivor_camper", p(3)).unwrap();
    w.interact_npc(id, NpcAction::Follow).unwrap();
    w.interact_npc(id, NpcAction::Settle).unwrap();
    let blocked = w.place_single_by_id(p(1), "jerky").unwrap();
    let meal = w.place_single_by_id(p(8), "jerky").unwrap();
    w.interact_npc(id, NpcAction::Forage).unwrap();
    w.advance_time(2_000).unwrap();
    assert_eq!(w.npc(id).unwrap().duty, Duty::Settled);
    assert_eq!(w.camp().unwrap().food_kcal, 348);
    assert!(w.instance(meal).is_none());
    assert_eq!(w.instance(blocked).unwrap().position, Some(p(1)));
}

/// A guardian attacks a real adjacent foe, takes its counterattack, drops
/// its mapgen loot and completes a typed kill objective across a reload.
#[test]
fn a_guard_fights_and_completes_a_kill_job() {
    let data=Catalog::from_json(&json!([
        {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
        {"type":"GENERIC","id":"token","volume":"1 ml","weight":"1 g"},
        {"type":"MONSTER","id":"raider","hp":18,"speed":100,"attack_cost":100,"aggression":100,"vision_night":6,
            "melee_dice":2,"melee_dice_sides":1,"flags":["SEES"],"death_drops":[{"item":"token"}]}
    ]).to_string()).unwrap();
    let definitions = custom(
        json!({"type":"mission_definition","id":"job","name":"watch","value":220,
        "goal":"MGOAL_KILL_MONSTER_TYPE","monster_type":"raider","monster_kill_goal":1}),
    );
    let make = || {
        let mut w = blank(&data);
        w.enable_community(&definitions).unwrap();
        w.spawn_monster(p(2), "raider").unwrap();
        w
    };
    let mut w = make();
    let id = w.spawn_npc("guardian", p(1)).unwrap();
    let old = w.npc(id).unwrap().hp;
    w.interact_npc(id, NpcAction::Accept).unwrap();
    assert_eq!(w.npc(id).unwrap().hp, old - 2);
    assert_eq!(w.monsters()[0].hp, 8);
    let mut fresh = make();
    fresh
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    for w in [&mut w, &mut fresh] {
        w.apply(Action::Wait);
        assert!(w.monsters().is_empty());
        assert_eq!(w.items_at(p(2)), [(data.item_kind("token").unwrap(), 1)]);
        assert_eq!(w.npc(id).unwrap().kills, 1);
        assert_eq!(w.npc(id).unwrap().quest.as_ref().unwrap().kills, 1);
        assert_eq!(w.interact_npc(id, complete()).unwrap().credit, 220);
    }
    assert_eq!(bytes(&w), bytes(&fresh));
    let mut fresh = make();
    fresh
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
}

/// A BN numeric deadline is measured in days. The job is active exactly
/// at the deadline, then fails once and cannot award its credit.
#[test]
fn overdue_job_loses_trust_once() {
    let data = checkout().0;
    let defs = custom(
        json!({"type":"mission_definition","id":"job","name":"supply","value":10,
        "goal":"MGOAL_FIND_ITEM","item":"rock","deadline_low":1,"deadline_high":1}),
    );
    let mut w = blank(data);
    w.enable_community(&defs).unwrap();
    let id = w.spawn_npc("guardian", p(1)).unwrap();
    w.interact_npc(id, NpcAction::Accept).unwrap();
    w.advance_time(24 * HOUR - 100).unwrap();
    assert_eq!(
        w.npc(id).unwrap().quest.as_ref().unwrap().status,
        QuestStatus::Active
    );
    w.advance_time(1).unwrap();
    assert_eq!(
        w.npc(id).unwrap().quest.as_ref().unwrap().status,
        QuestStatus::Failed
    );
    w.advance_time(HOUR).unwrap();
    assert_eq!(w.reputation("camp").unwrap().likes, -1);
    assert!(w.interact_npc(id, NpcAction::Follow).is_err());
    assert!(w.interact_npc(id, complete()).is_err());
}

/// A hostile faction refuses dialogue and strikes on its own turn. Bump
/// attacks defeat it without adding synthetic kills to the monster ledger.
#[test]
fn bandit_attacks_and_can_be_defeated() {
    let mut w = game();
    let id = w.spawn_npc("bandit", p(1)).unwrap();
    assert!(w.talk_npc(id).is_err());
    let health = w.hp();
    assert_eq!(w.apply(Action::Step(East)), Outcome::Hit);
    assert!(w.hp() < health);
    for _ in 0..4 {
        if w.apply(Action::Step(East)) == Outcome::Killed {
            break;
        }
    }
    assert!(!w.npc(id).unwrap().alive());
    assert!(w.npc_at(p(1)).is_none());
    assert_eq!(w.apply(Action::Step(East)), Outcome::Moved);
    resume(&w);
}

/// Live placement must be idempotent and a corrupt save cannot place a
/// survivor on the player, assign a nonexistent faction or invent credit rules.
#[test]
fn mapgen_templates_and_snapshot_validation() {
    let (data, _, c) = checkout();
    let spec: MapSpec = serde_json::from_value(
        json!({"rows":vec!["........................";24],"fill_ter":"t_floor"}),
    )
    .unwrap();
    let make = || {
        let mut w = World::new(spec.build(data).unwrap(), p(0)).unwrap();
        w.enable_community(c).unwrap();
        w
    };
    let mut w = make();
    let ids = w.populate_npcs("campsite", 42).unwrap();
    assert_eq!(ids, [1]);
    assert_eq!(w.npc(1).unwrap().position, Point { x: 10, y: 10 });
    assert_eq!(w.npc(1).unwrap().template, "survivor_camper");
    assert!(w.populate_npcs("campsite", 42).unwrap().is_empty());
    for (path, value) in [
        ("/community/npcs/0/position", json!(p(0))),
        ("/community/npcs/0/faction", json!("unknown")),
        ("/community/npcs/0/hp", json!(900)),
        ("/community/npcs/0/duty", json!("settled")),
        ("/community/rules", json!(42)),
    ] {
        let mut bad = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        *bad.pointer_mut(path).unwrap() = value;
        let mut recipient = make();
        let before = bytes(&recipient);
        assert!(
            recipient
                .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
                .is_err(),
            "{path}"
        );
        assert_eq!(bytes(&recipient), before);
    }
}

/// A rejected partial pack sale must neither create a full replacement
/// in the shop nor consume any of the remaining applications.
#[test]
fn trade_rejects_partial_bandage_packs() {
    let mut w = game();
    let bandage = w.give_starting_item(Item::Bandage).unwrap();
    let npc = w.spawn_npc("survivor_camper", p(1)).unwrap();
    assert_eq!(w.instance(bandage).unwrap().count, 1);
    let before = bytes(&w);
    assert!(w.interact_npc(npc, NpcAction::Sell(bandage)).is_err());
    assert_eq!(bytes(&w), before);
}

/// A hostile survivor ends a long wait on the same attack turn as
/// repeated manual waits. Time beyond the killing blow must stay unspent.
#[test]
fn hostile_attack_interrupts_a_long_wait() {
    let mut long = game();
    long.spawn_npc("bandit", p(1)).unwrap();
    let mut manual = long.clone();
    long.advance_time(HOUR).unwrap();
    for _ in 0..100 {
        if manual.hp() == 0 {
            break;
        }
        manual.apply(Action::Wait);
    }
    assert_eq!(long.hp(), 0);
    assert!(long.elapsed_moves() < HOUR as u64);
    // One long command reports cumulative damage while individual waits
    // report only the last hit. All persistent simulation state must match.
    assert_eq!(long.damage_taken(), 100);
    assert_eq!(long.elapsed_moves(), manual.elapsed_moves());
    assert!(manual.damage_taken() <= manual.npc(1).unwrap().strength);
    long.clear_action_feedback();
    manual.clear_action_feedback();
    assert_eq!(bytes(&long), bytes(&manual));
}

/// Assemble two differently oriented sectors. A resident must rotate
/// inside the sector before the placement is translated to floor space.
#[test]
fn sibling_sections_place_each_resident_once() {
    use crt_core::overmap::SiteSection;
    let (data, _, rules) = checkout();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":vec![".".repeat(48); 24],"fill_ter":"t_floor"}))
            .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), p(1)).unwrap();
    w.enable_community(rules).unwrap();
    let sections = [
        SiteSection {
            map: "campsite".into(),
            origin: p(0),
            turns: 0,
        },
        SiteSection {
            map: "campsite".into(),
            origin: p(24),
            turns: 1,
        },
    ];
    assert_eq!(w.populate_residents(Some(&sections), 42).unwrap(), [1, 2]);
    assert_eq!(w.npc(1).unwrap().position, Point { x: 10, y: 10 });
    assert_eq!(w.npc(2).unwrap().position, Point { x: 37, y: 10 });
    assert!(w
        .populate_residents(Some(&sections), 42)
        .unwrap()
        .is_empty());
    assert_eq!(w.npcs().count(), 2);
}

/// Frontier road work reconstructs the map. Check that it preserves
/// the original generated section used by the resident placement code.
#[test]
fn frontier_roads_keep_mapgen_residents() {
    use crt_core::overmap::RegionCoord;
    let (data, maps, rules) = checkout();
    let plan = Frontier::new(42);
    let coord = RegionCoord::new(1, 3);
    let region = plan.generate(data, maps, coord).unwrap();
    assert_eq!(region.map_id, "campsite");
    let arrival = plan.entry(coord, &region.generated.map, East).unwrap();
    let mut w = World::from_frontier(region.generated, region.seed, arrival).unwrap();
    w.enable_community(rules).unwrap();
    assert_eq!(w.populate_residents(None, 42).unwrap(), [1]);
    assert_eq!(w.npc(1).unwrap().template, "survivor_camper");
}

/// The lumbermill needs three belts of one kind. A failed mixed hand-in
/// must leave every object intact, including across a reload.
#[test]
fn group_hand_in_selects_one_complete_alternative() {
    let mut w = game();
    let id = w.spawn_npc("NPC_lumbermill_merchant", p(1)).unwrap();
    w.interact_npc(id, NpcAction::Accept).unwrap();
    let other = w.place_single_by_id(p(1), "drivebelt").unwrap();
    w.place_item_by_id(p(1), "drivebelt_makeshift", 2).unwrap();
    let before = bytes(&w);
    assert!(w.interact_npc(id, complete()).is_err());
    assert_eq!(bytes(&w), before);
    let mut w = resume(&w);
    w.place_single_by_id(p(1), "drivebelt_makeshift").unwrap();
    let payment = w.interact_npc(id, complete()).unwrap();
    assert_eq!(payment.credit, 4000);
    assert!(w.instance(other).is_some());
    assert_eq!(w.items_at(p(1)).len(), 1);
    let mut w = resume(&w);
    assert_eq!(
        w.npc_quest(id).unwrap().id,
        "MISSION_LUMBERMILL_GET_1000_NAILS"
    );
    assert!(w.interact_npc(id, complete()).is_err());
}

/// A 100 litre order exceeds a single stack. Try an unreachable drum
/// first, then pay from two nearby drums without deleting either vessel.
#[test]
fn large_liquid_orders_split_at_the_exact_charge() {
    let (data, _, c) = checkout();
    let real = &c.missions()["MISSION_CABIN_CHEMIST_GET_500_GAS"];
    let Goal::Item { item, count } = &real.goal else {
        panic!("missing gasoline goal")
    };
    assert_eq!(*count, 100_000);
    let definitions = custom(
        json!({"type":"mission_definition","id":"job","value":real.value,"goal":"MGOAL_FIND_ITEM","item":item,"count":count}),
    );
    let make = || {
        let mut w = blank(data);
        w.enable_community(&definitions).unwrap();
        w
    };
    let mut w = make();
    let id = w.spawn_npc("guardian", p(1)).unwrap();
    w.interact_npc(id, NpcAction::Accept).unwrap();
    let fuel = data.item_kind(item).unwrap();
    let mut drums = vec![];
    for (x, n) in [(3, 50_000), (1, 60_000), (1, 40_001)] {
        if drums.len() == 2 {
            let before = bytes(&w);
            assert!(w.interact_npc(id, complete()).is_err());
            assert_eq!(bytes(&w), before);
        }
        let drum = w.place_single_by_id(p(x), "30gal_drum").unwrap();
        w.place_liquid(drum, fuel, n).unwrap();
        drums.push(drum);
    }
    let mut fresh = make();
    fresh
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(
        fresh.interact_npc(id, complete()).unwrap().credit,
        real.value
    );
    assert_eq!(fresh.contents(drums[0]).unwrap().charges, 50_000);
    assert!(fresh.instance(drums[1]).is_some() && fresh.contents(drums[1]).is_none());
    assert_eq!(fresh.contents(drums[2]).unwrap().charges, 1);
    let mut done = make();
    done.restore_snapshot(&fresh.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&fresh), bytes(&done));
}

/// Use the actual calendar offset so the quest is still locked one turn
/// before midnight, then finish after day seven begins.
#[test]
fn cataclysm_day_condition_uses_the_campaign_clock() {
    let (data, _, c) = checkout();
    let real = &c.missions()["MISSION_PROVE_YOU_ARE_A_SURVIVOR"];
    assert_eq!(real.goal, Goal::Days(7));
    let rules = custom(
        json!({"type":"mission_definition","id":"job","value":real.value,"goal":"MGOAL_CONDITION","goal_condition":{"days_since_cataclysm":7}}),
    );
    let mut w = blank(data);
    w.enable_senses(crt_core::Calendar::new(6, 23, 30).unwrap())
        .unwrap();
    w.enable_community(&rules).unwrap();
    let id = w.spawn_npc("guardian", p(1)).unwrap();
    w.interact_npc(id, NpcAction::Accept).unwrap();
    w.advance_time(HOUR - 200).unwrap();
    assert!(w.interact_npc(id, complete()).is_err());
    w.advance_time(100).unwrap();
    assert_eq!(w.interact_npc(id, complete()).unwrap().credit, real.value);
}

/// Day 16 can be the first morning or two weeks after the cataclysm.
/// Reload the accepted job in both cases and keep the result of an older campaign.
#[test]
fn survivor_week_counts_from_the_cataclysm() {
    use crt_core::{Calendar, Wave};
    let (data, _, c) = checkout();
    let real = &c.missions()["MISSION_PROVE_YOU_ARE_A_SURVIVOR"];
    let rules = custom(
        json!({"type":"mission_definition","id":"job","value":real.value,
        "goal":"MGOAL_CONDITION","goal_condition":{"days_since_cataclysm":7}}),
    );
    for (wave, start, ready) in [
        (Wave::CURRENT, None, false),
        (Wave::CURRENT, Some(8 * 3600), true),
        (Wave::of_release("0.209.0").unwrap(), None, true),
    ] {
        let mut w = blank(data);
        w.enable_wave(wave).unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        if let Some(start) = start {
            w.set_cataclysm_start(start).unwrap();
        }
        w.enable_community(&rules).unwrap();
        let id = w.spawn_npc("guardian", p(1)).unwrap();
        let mut loaded = w.clone();
        w.interact_npc(id, NpcAction::Accept).unwrap();
        loaded
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(loaded.interact_npc(id, complete()).is_ok(), ready);
        if !ready {
            assert_eq!(bytes(&loaded), bytes(&w));
        }
    }
}

/// Bind a recruitment order to a real cabin section. A second survivor
/// with the same template cannot substitute for the assigned tracker.
#[test]
fn recruitment_requires_the_marked_ally() {
    let (data, maps, originals) = checkout();
    let real = &originals.missions()["MISSION_RECRUIT_TRACKER"];
    let Goal::Person {
        template,
        map,
        action: crt_core::community::PersonGoal::Recruit,
        ..
    } = &real.goal
    else {
        panic!("missing tracker job")
    };
    let floor = maps.build(data, map, 42).unwrap();
    let here = (0..floor.height())
        .flat_map(|y| (1..floor.width() - 1).map(move |x| Point { x, y }))
        .find(|at| {
            [at.neighbor(West).unwrap(), *at, at.neighbor(East).unwrap()]
                .into_iter()
                .all(|p| floor.standing_cost(p).is_some())
        })
        .unwrap();
    let target = here.neighbor(East).unwrap();
    let rules=CommunityCatalog::from_json(&json!([
        {"type":"faction","id":"camp","name":"camp","likes_u":1,"respects_u":1},
        {"type":"npc_class","id":"helper","name":"helper"},
        {"type":"npc","id":template,"class":"helper","faction":"camp"},
        {"type":"npc","id":"guardian","class":"helper","faction":"camp","mission_offered":real.id},
        {"type":"mapgen","om_terrain":map,"object":{}},
        {"type":"mission_definition","id":real.id,"goal":"MGOAL_RECRUIT_NPC","value":real.value,
            "start":{"assign_mission_target":{"om_terrain":map},"update_mapgen":{"place_npcs":[{"class":template,"x":target.x,"y":target.y,"target":true}]}}}
    ]).to_string()).unwrap();
    let make = || {
        let mut w = World::new(floor.clone(), here).unwrap();
        w.enable_community(&rules).unwrap();
        w.spawn_npc("guardian", here.neighbor(West).unwrap())
            .unwrap();
        w
    };
    let mut w = make();
    let other = crt_core::Direction::ALL
        .into_iter()
        .filter_map(|d| here.neighbor(d))
        .filter(|&p| p != target)
        .find_map(|p| w.spawn_npc(template, p).ok())
        .unwrap();
    w.interact_npc(1, NpcAction::Accept).unwrap();
    let id = w.npc_at(target).unwrap().id;
    assert_ne!(id, other);
    w.interact_npc(other, NpcAction::Follow).unwrap();
    assert!(w.interact_npc(1, complete()).is_err());
    let mut restored = make();
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    restored.interact_npc(id, NpcAction::Follow).unwrap();
    assert!(restored.quest_ready(1));
    assert_eq!(
        restored.interact_npc(1, complete()).unwrap().credit,
        real.value
    );
    assert!(restored.interact_npc(1, complete()).is_err());
}

/// Count decoded dialogue and event branches in the actual definitions.
/// A mod changing only the hooks must invalidate new event-enabled saves.
#[test]
fn mission_events_are_separate_from_the_legacy_fingerprint() {
    let defs = checkout().2.missions();
    assert_eq!(
        defs.values()
            .filter(|m| m.events.has_variable_effects())
            .count(),
        39
    );
    assert_eq!(
        defs.values()
            .filter(|m| !m.events.accepted.is_empty()
                && !m.events.inquire.is_empty()
                && !m.events.failure.is_empty())
            .count(),
        163
    );
    let rule = |value: &str| {
        custom(
            json!({"type":"mission_definition","id":"job","value":2,"goal":"MGOAL_FIND_ITEM","item":"rock",
        "start":{"effect":[{"npc_add_var":"promise","type":"mission","value":value}, {"u_adjust_var":"visits","adjustment":1}]},
        "end":{"effect":[{"npc_lose_var":"promise","type":"mission"},{"u_adjust_var":"visits","adjustment":-1}]}}),
        )
    };
    let make = |value: &str, enabled: bool| {
        let mut w = blank(checkout().0);
        w.enable_community(&rule(value)).unwrap();
        if enabled {
            w.enable_mission_events(None).unwrap();
        }
        w.spawn_npc("guardian", p(1)).unwrap();
        w
    };
    let old = make("yes", false);
    assert_eq!(bytes(&old), bytes(&make("no", false)));
    let mut w = make("yes", true);
    w.interact_npc(1, NpcAction::Accept).unwrap();
    let before = bytes(&w);
    assert!(w.interact_npc(1, NpcAction::Accept).is_err());
    assert!(w.interact_npc(1, complete()).is_err());
    assert_eq!(bytes(&w), before);
    assert_eq!(
        w.mission_variables().unwrap().residents[&1]["npctalk_var_mission_promise"],
        "yes"
    );
    assert_eq!(
        w.mission_variables().unwrap().player["npctalk_var_visits"],
        "1"
    );
    assert!(make("no", true)
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    assert!(make("yes", false)
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    w.place_single_by_id(p(1), "rock").unwrap();
    w.interact_npc(1, complete()).unwrap();
    let mut copy = make("yes", true);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(
        copy.mission_variables().unwrap().player["npctalk_var_visits"],
        "0"
    );
    assert!(copy.mission_variables().unwrap().residents.is_empty());
}

/// Run the real temporary escort script through hand-in, including a
/// permanent volunteer who must remain a follower after the trip.
#[test]
fn mission_events_end_only_temporary_following() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json/npcs/missiondef.json");
    let rows: Vec<Value> = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let real = rows
        .into_iter()
        .find(|r| r["id"] == "MISSION_REACH_FARM_HOUSE")
        .unwrap();
    let (data, maps, _) = checkout();
    let defs=CommunityCatalog::from_json(&json!([
        {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
        {"type":"npc_class","id":"helper","name":"helper"},
        {"type":"npc","id":"guardian","class":"helper","faction":"camp","mission_offered":real["id"]},
        {"type":"mapgen","om_terrain":real["destination"],"object":{}},real
    ]).to_string()).unwrap();
    let floor = maps.build(data, "farm_2", 42).unwrap();
    let here = (0..floor.height())
        .flat_map(|y| (0..floor.width() - 1).map(move |x| Point { x, y }))
        .find(|p| {
            floor.standing_cost(*p).is_some()
                && floor.standing_cost(p.neighbor(East).unwrap()).is_some()
        })
        .unwrap();
    let make = || {
        let mut w = World::new(floor.clone(), here).unwrap();
        w.enable_community(&defs).unwrap();
        w.spawn_npc("guardian", here.neighbor(East).unwrap())
            .unwrap();
        w.enable_mission_events(None).unwrap();
        w
    };
    for permanent in [true, false] {
        let mut w = make();
        if permanent {
            w.interact_npc(1, NpcAction::Follow).unwrap();
        }
        let acceptance = w.interact_npc(1, NpcAction::Accept).unwrap();
        assert!(acceptance.message.starts_with("Thank you"));
        assert_eq!(w.npc(1).unwrap().duty, Duty::Follow);
        let mut copy = make();
        copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert!(copy
            .interact_npc(1, complete())
            .unwrap()
            .message
            .contains("adventuring"));
        assert_eq!(
            copy.npc(1).unwrap().duty,
            if permanent { Duty::Follow } else { Duty::Guard }
        );
    }
}

/// A posted `Duty::Guard` shelter ally beside clean water on the floor drinks
/// from that nearby water during multi-day off-zone catch-up instead of dying
/// of dehydration, and the updated vessel state round-trips through snapshots.
#[test]
fn posted_guard_drinks_nearby_clean_water_off_zone_without_dehydrating() {
    use crt_core::{Calendar, Survivor, Wave};
    let (data, _, catalog) = checkout();
    let make = || {
        let mut w = blank(data);
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        let cal = Calendar::new(0, 12, 14).unwrap();
        w.enable_environment(cal, 42).unwrap();
        w.enable_food_temperature().unwrap();
        w.enable_community(catalog).unwrap();
        w.enable_mission_events(None).unwrap();
        w
    };
    let mut w = make();
    let id = w.spawn_npc("survivor_camper", p(1)).unwrap();
    w.interact_npc(id, NpcAction::Follow).unwrap();
    w.interact_npc(id, NpcAction::Guard).unwrap();
    // Place a closer foreign-faction jug at p(2) on unowned ground and a
    // player-owned jug at p(4): the guard must skip the foreign bottle and
    // drink only from the unowned/player jug.
    let water = data.item_kind("water_clean").unwrap();
    let foreign_jug = w.place_single_by_id(p(2), "jug_plastic").unwrap();
    w.place_liquid(foreign_jug, water, 15).unwrap();
    w.set_item_owner(foreign_jug, Some("free_merchants"))
        .unwrap();
    let jug = w.place_single_by_id(p(4), "jug_plastic").unwrap();
    w.place_liquid(jug, water, 15).unwrap();
    let start_charges = w.contents(jug).unwrap().charges;

    // Descend off-zone with clean water & non-perishable rations for the player,
    // and pass 7 days with a mid-span save/restore.
    w.enter_zone("level/0/0/-1", Some(blank(data))).unwrap();
    let jugs: Vec<u64> = (0..4)
        .map(|_| {
            let id = w.place_single_by_id(p(1), "jug_plastic").unwrap();
            w.place_liquid(id, water, 15).unwrap();
            id
        })
        .collect();
    let rations: Vec<u64> = (0..4)
        .map(|_| w.place_single_by_id(p(1), "pemmican").unwrap())
        .collect();
    let pass_day = |world: &mut World<'_>| {
        world.advance_time(24 * HOUR).unwrap();
        for _ in 0..7 {
            if let Some(&drink) = jugs.iter().find(|&&id| world.contents(id).is_some()) {
                world.apply(Action::Consume(drink));
            }
        }
        for _ in 0..3 {
            if let Some(&food) = rations.iter().find(|&&id| world.instance(id).is_some()) {
                world.apply(Action::Consume(food));
            }
        }
    };
    for _ in 0..3 {
        pass_day(&mut w);
    }
    let mut restored = make();
    restored
        .restore_snapshot(&serde_json::from_slice(&bytes(&w)).unwrap(), |_| {
            Ok(blank(data))
        })
        .unwrap();
    assert_eq!(bytes(&restored), bytes(&w));
    for _ in 0..4 {
        pass_day(&mut restored);
    }
    restored.enter_zone("valley", None).unwrap();

    let ally = restored.npc(id).unwrap();
    assert!(ally.alive(), "posted guard beside clean water must survive");
    assert!(
        ally.needs.thirst < 600,
        "ally should stay hydrated (thirst={})",
        ally.needs.thirst
    );
    assert_eq!(
        restored.contents(foreign_jug).unwrap().charges,
        15,
        "guard must never drink from a foreign faction's water bottle"
    );
    let end_charges = restored.contents(jug).map_or(0, |l| l.charges);
    assert!(
        end_charges < start_charges,
        "guard should drink from the nearby jug ({end_charges} vs {start_charges})"
    );
    let mut verify = make();
    verify
        .restore_snapshot(&serde_json::from_slice(&bytes(&restored)).unwrap(), |_| {
            Ok(blank(data))
        })
        .unwrap();
    assert_eq!(bytes(&verify), bytes(&restored));
}

/// Following companions cross Z-level stairs reliably even when trailing up to
/// four tiles behind in a tight stairwell.
#[test]
fn follower_climbs_z_stairs_from_four_tiles_away_in_tight_stairwell() {
    use crt_core::{Survivor, Wave};
    let (data, _, catalog) = checkout();
    let surface_spec: MapSpec = serde_json::from_value(json!({
        "rows": ["..........", ".>...s....", ".........."],
        "fill_ter": "t_floor",
        "terrain": {">": "t_stairs_down", "s": "t_shrub"}
    }))
    .unwrap();
    let basement_spec: MapSpec = serde_json::from_value(json!({
        "rows": ["####", "#<.#", "#..#", "####"],
        "fill_ter": "t_floor",
        "terrain": {"#": "t_wall", "<": "t_stairs_up"}
    }))
    .unwrap();
    let make = || {
        let mut w = World::new(surface_spec.build(data).unwrap(), Point { x: 4, y: 1 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_community(catalog).unwrap();
        w
    };
    let basement = || World::new(basement_spec.build(data).unwrap(), Point { x: 1, y: 1 }).unwrap();

    let mut w = make();
    // Recruit adjacent at (5, 1), then walk three tiles west to the stairs so
    // the follower lags 3-4 tiles behind across the shrub.
    let id = w
        .spawn_npc("survivor_camper", Point { x: 5, y: 1 })
        .unwrap();
    w.interact_npc(id, NpcAction::Follow).unwrap();
    for _ in 0..3 {
        assert_eq!(w.apply(Action::Step(West)), Outcome::Moved);
    }
    assert_eq!(w.player(), Point { x: 1, y: 1 });
    let gap = w.npc(id).unwrap().position.x.abs_diff(w.player().x);
    assert!(
        (3..=4).contains(&gap),
        "expected follower 3..=4 tiles behind, got {gap}"
    );
    w.enter_zone_at("level/0/0/-1", Some(basement()), Point { x: 1, y: 1 })
        .unwrap();
    let ally = w.npc(id).unwrap();
    assert_eq!(ally.zone, "level/0/0/-1");
    assert_ne!(ally.position, w.player());
    assert!(w.map().standing_cost(ally.position).is_some());

    let mut copy = make();
    copy.restore_snapshot(&serde_json::from_slice(&bytes(&w)).unwrap(), |_| {
        Ok(basement())
    })
    .unwrap();
    assert_eq!(bytes(&copy), bytes(&w));
}
