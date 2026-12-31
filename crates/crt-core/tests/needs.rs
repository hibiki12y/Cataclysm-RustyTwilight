//! Exercise food, digestion, rest and illness through real inventory actions.

use std::path::Path;

use crt_core::{
    Action::{Consume, Drop, Pickup, Pour, Sleep, Step, Wait},
    BodyPart, Catalog,
    Direction::East,
    Freshness, MapSpec, NeedDeath, Outcome, Point, Survivor, World, ZombieStats,
};
use serde_json::{json, Value};

const MINUTE: u32 = 6_000;
const HOUR: u32 = 60 * MINUTE;

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}

fn fixture(mut extra: Vec<Value>) -> Catalog {
    let mut records = vec![
        json!({"type":"terrain","id":"t_floor","name":"t_floor","move_cost":2,"symbol":".","flags":"TRANSPARENT"}),
        json!({"type":"COMESTIBLE","abstract":"meal","comestible_type":"FOOD","weight":"100 g","volume":"250 ml","calories":400,"healthy":2,"spoils_in":"2 days 12 hours"}),
        json!({"type":"COMESTIBLE","id":"snack","copy-from":"meal","charges":3,"relative":{"calories":100},"proportional":{"spoils_in":0.5}}),
        json!({"type":"COMESTIBLE","id":"milk","copy-from":"meal","phase":"liquid","comestible_type":"DRINK","quench":50,"calories":40,"spoils_in":"1 hour"}),
        json!({"type":"COMESTIBLE","id":"bread","copy-from":"meal","calories":50,"spoils_in":0}),
        json!({"type":"COMESTIBLE","id":"spoiled","copy-from":"meal","contamination":[{"disease":"bad_food","probability":100}]}),
        json!({"type":"GENERIC","id":"cup","bashing":2,"weight":"30 g","volume":"100 ml","container_data":{"contains":"500 ml","seals":true,"watertight":true}}),
    ];
    records.append(&mut extra);
    Catalog::from_json(&serde_json::to_string(&records).unwrap()).unwrap()
}

fn bare(data: &Catalog) -> World<'_> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["....."],"fill_ter":"t_floor"})).unwrap();
    World::new(spec.build(data).unwrap(), p(0)).unwrap()
}

fn game(data: &Catalog) -> World<'_> {
    let mut w = bare(data);
    w.seed_combat(42);
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w
}

fn saved(w: &World<'_>) -> Vec<u8> {
    serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
}
fn resume<'a>(w: &World<'_>, data: &'a Catalog) -> World<'a> {
    let mut copy = game(data);
    let save = serde_json::from_slice(&saved(w)).unwrap();
    copy.restore_snapshot(&save, |_| unreachable!()).unwrap();
    assert_eq!(saved(w), saved(&copy));
    copy
}

/// Real food inherits charges, drink type and hazards. The raw fish
/// penalty changes absorbed energy without changing the template data.
#[test]
fn bn_food_and_drink_inherit_their_resolved_slots() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let data = Catalog::load_for_mission(&path).unwrap();
    let info = |id: &str| data.food_stats(data.item_kind(id).unwrap()).unwrap();
    let apple = info("apple");
    assert_eq!(
        (
            apple.kcal,
            apple.quench,
            apple.healthy,
            apple.spoils_seconds
        ),
        (95, 3, 1, 160 * 3600)
    );
    assert_eq!(info("fish").effective_kcal(), 195);
    assert_eq!(info("fish_cooked").effective_kcal(), 260);
    assert_eq!(info("fish").parasites, 32);
    assert!(info("water").unsafe_to_eat);
    assert!(!info("water_clean").unsafe_to_eat);
    assert!(info("water_clean").drink);
    assert_eq!(
        (info("water_clean").quench, info("water_mineral").quench),
        (50, 60)
    );
    assert!(data.food_stats(crt_core::Item::Bandage).is_none());
    assert_eq!(data.needs_rates().thirst, 1.0);
    let n = data
        .item_ids()
        .filter(|id| data.food_stats(data.item_kind(id).unwrap()).is_some())
        .count();
    assert_eq!(n, 992);
    assert_eq!(info("fungal_seeds").portions, 4);
    assert!(info("fungal_seeds").unsafe_to_eat);

    let mut w = game(&data);
    let bottle = w.place_single_by_id(p(1), "bottle_plastic").unwrap();
    let water = data.item_kind("water_clean").unwrap();
    w.place_liquid(bottle, water, 2).unwrap();
    w.advance_time(5 * HOUR).unwrap();
    assert_eq!(w.needs().unwrap().thirst, 60);
    assert_eq!(w.apply(Consume(bottle)), Outcome::Consumed(water));
    assert_eq!(w.needs().unwrap().thirst, 10);
    assert_eq!(w.contents(bottle).unwrap().charges, 1);
    let mut loaded = resume(&w, &data);
    assert_eq!(loaded.apply(Consume(bottle)), Outcome::Consumed(water));
    assert_eq!(loaded.needs().unwrap().thirst, -40);
    assert!(loaded.contents(bottle).is_none());
}

/// Existing games have no needs field or extra clock work. New games
/// require the initial survivor and reject duplicate or late activation.
#[test]
fn prior_sessions_remain_opted_out() {
    let data = fixture(vec![]);
    let mut w = bare(&data);
    assert!(w.enable_needs().is_err());
    w.set_survivor(Survivor::new(&data)).unwrap();
    let id = w.place_single_by_id(p(1), "snack").unwrap();
    let before = saved(&w);
    assert!(serde_json::from_slice::<Value>(&before)
        .unwrap()
        .get("needs")
        .is_none());
    assert_eq!(w.apply(Consume(id)), Outcome::Blocked);
    assert_eq!(w.apply(Sleep(HOUR)), Outcome::Blocked);
    assert_eq!(saved(&w), before);
    w.apply(Wait);
    assert!(w.enable_needs().is_err());
    assert!(game(&data).enable_needs().is_err());
}

/// Open a pack from the middle of a batch. Dropping it, loading it and
/// eating the last serving must preserve both neighbors and exact weight.
#[test]
fn opened_packs_keep_their_own_charges_and_mass() {
    let data = fixture(vec![]);
    let mut w = game(&data);
    let snack = data.item_kind("snack").unwrap();
    w.place_item(p(1), snack, 3).unwrap();
    w.apply(Step(East));
    w.advance_time(16 * HOUR - 100).unwrap();
    assert_eq!(w.load().weight_mg, 900_000);
    let stats = w.food(2).unwrap().stats;
    assert_eq!(
        (stats.kcal, stats.portions, stats.spoils_seconds),
        (500, 3, 30 * 3600)
    );
    let price = w.consume_cost(2).unwrap();
    let start = w.elapsed_moves();
    assert_eq!(w.apply(Consume(2)), Outcome::Consumed(snack));
    assert_eq!(w.elapsed_moves() - start, u64::from(price));
    assert_eq!(w.load().weight_mg, 800_000);
    assert_eq!(w.needs().unwrap().stomach_kcal, 500);
    assert_eq!([1, 2, 3].map(|id| w.food(id).unwrap().portions), [3, 2, 3]);
    assert_eq!(
        w.apply(Drop {
            id: 2,
            count: 1,
            position: p(1)
        }),
        Outcome::Dropped(snack)
    );
    let mut loaded = resume(&w, &data);
    for game in [&mut w, &mut loaded] {
        assert_eq!(game.apply(Consume(2)), Outcome::Consumed(snack));
        assert_eq!(game.apply(Consume(2)), Outcome::Consumed(snack));
        assert!(game.instance(2).is_none());
        assert!(game.items_at(p(1)).is_empty());
        assert_eq!(game.count(snack), 2);
        game.advance_time(5 * MINUTE).unwrap();
        assert_eq!(game.needs().unwrap().stomach_kcal, 750);
    }
    assert_eq!(saved(&w), saved(&loaded));
}

/// Pour a drink just before spoilage, then drink one charge and save.
/// Splitting a stack cannot reset its age or consume the empty vessel.
#[test]
fn drinks_keep_their_age_through_a_pour_and_a_save() {
    let data = fixture(vec![]);
    let mut w = game(&data);
    let milk = data.item_kind("milk").unwrap();
    let a = w.place_single_by_id(p(1), "cup").unwrap();
    let b = w.place_single_by_id(p(1), "cup").unwrap();
    let child = w.place_liquid(a, milk, 2).unwrap();
    w.apply(Pickup(a));
    w.apply(Pickup(b));
    assert_eq!(w.food(a).unwrap().freshness, Freshness::Fresh);
    w.advance_time(55 * MINUTE - 200).unwrap();
    assert_eq!(w.food(a).unwrap().freshness, Freshness::GoingBad);
    assert_eq!(w.apply(Pour { from: a, to: b }), Outcome::Poured(milk));
    assert_eq!(w.food(a).unwrap().id, child);
    assert_ne!(w.food(b).unwrap().id, child);
    assert_eq!(
        w.food(a).unwrap().age_seconds,
        w.food(b).unwrap().age_seconds
    );
    assert_eq!(w.apply(Consume(a)), Outcome::Consumed(milk));
    assert!(w.instance(a).is_some() && w.contents(a).is_none());
    assert_eq!(w.needs().unwrap().thirst, -39);
    assert_eq!(w.apply(Consume(b)), Outcome::TooFull);
    let mut loaded = resume(&w, &data);
    loaded
        .advance_time(HOUR - loaded.elapsed_moves() as u32)
        .unwrap();
    assert_eq!(loaded.food(b).unwrap().freshness, Freshness::GoingBad);
    loaded.advance_time(100).unwrap();
    assert_eq!(loaded.food(b).unwrap().freshness, Freshness::Rotten);
    let now = loaded.elapsed_moves();
    assert_eq!(loaded.apply(Consume(b)), Outcome::Spoiled);
    assert_eq!(loaded.elapsed_moves(), now);
    assert_eq!(loaded.contents(b).unwrap().charges, 1);
}

/// Align optional needs to global five-minute boundaries across arbitrary
/// splits. A rest ends early at zero fatigue and advances the same clock.
#[test]
fn five_minute_ticks_and_early_waking_are_reproducible() {
    let data = fixture(vec![]);
    let mut w = game(&data);
    w.advance_time(5 * MINUTE - 1).unwrap();
    assert_eq!(w.needs().unwrap().stored_kcal, 17_400);
    let mut copy = resume(&w, &data);
    w.advance_time(16 * HOUR - 5 * MINUTE + 1).unwrap();
    copy.advance_time(1).unwrap();
    assert!((17_391..=17_392).contains(&copy.needs().unwrap().stored_kcal));
    for _ in 1..192 {
        copy.advance_time(5 * MINUTE).unwrap();
    }
    assert_eq!(saved(&copy), saved(&w));
    let n = w.needs().unwrap();
    assert_eq!((n.fatigue, n.sleep_deprivation, n.thirst), (192, 960, 192));
    assert_eq!(w.apply(Sleep(12 * HOUR)), Outcome::Slept);
    assert_eq!(w.elapsed_moves(), u64::from(24 * HOUR));
    let n = w.needs().unwrap();
    assert_eq!((n.fatigue, n.sleep_deprivation, n.thirst), (0, 0, 288));
    assert_eq!(w.speed(), 95);
    assert!((14_850..=14_950).contains(&n.stored_kcal));
}

/// Time spent sleeping is exposed to ordinary enemy turns. A hit should
/// wake the survivor on that second without finishing an eight-hour rest.
#[test]
fn incoming_damage_interrupts_sleep() {
    let data = fixture(vec![]);
    let mut w = game(&data);
    w.advance_time(15 * HOUR).unwrap();
    w.spawn_zombie(
        p(1),
        ZombieStats {
            hp: 50,
            speed: 100,
            attack_cost: 100,
            vision_night: 1,
            melee_dice: 3,
            melee_dice_sides: 1,
        },
    )
    .unwrap();
    w.sleep(8 * HOUR).unwrap();
    assert_eq!(w.damage_taken(), 3);
    assert_eq!(w.elapsed_moves(), u64::from(15 * HOUR + 100));
    assert_eq!(w.needs().unwrap().fatigue, 180);
}

/// Use a guaranteed contamination roll and a fixed disease duration.
/// A sick survivor moves slower, including after a reload, until it expires.
#[test]
fn food_poisoning_obeys_disease_data_and_expires() {
    let data = fixture(vec![
        json!({"type":"disease_type","id":"bad_food","min_duration":"6 m","max_duration":"6 m","health_threshold":100}),
    ]);
    let mut w = game(&data);
    let id = w.place_single_by_id(p(1), "spoiled").unwrap();
    assert_eq!(
        w.apply(Consume(id)),
        Outcome::Consumed(data.item_kind("spoiled").unwrap())
    );
    assert_eq!(w.needs().unwrap().sickness_seconds, 358);
    assert_eq!(w.speed(), 80);
    let mut copy = resume(&w, &data);
    copy.advance_time(6 * MINUTE - 251).unwrap();
    assert_eq!(copy.needs().unwrap().sickness_seconds, 1);
    copy.advance_time(1).unwrap();
    assert_eq!(copy.needs().unwrap().sickness_seconds, 0);
    assert_eq!(copy.speed(), 100);
}

/// Dehydration interrupts a long wait at exactly 100 hours. With thirst
/// disabled, the same survivor instead dies when the energy reserve runs out.
#[test]
fn extreme_needs_can_end_the_game_without_any_hostiles() {
    for (rate, cause) in [(1, NeedDeath::Dehydration), (0, NeedDeath::Starvation)] {
        let data = fixture(vec![
            json!({"type":"EXTERNAL_OPTION","name":"PLAYER_THIRST_RATE","stype":"float","value":rate}),
        ]);
        let mut w = game(&data);
        w.advance_time(200 * HOUR).unwrap();
        assert_eq!(w.hp(), 0);
        assert_eq!(w.needs().unwrap().death, Some(cause));
        assert_eq!(w.injuries().unwrap().part(BodyPart::Torso).hp, 0);
        if rate == 1 {
            assert_eq!(w.elapsed_moves(), u64::from(100 * HOUR));
        } else {
            assert!((160 * HOUR..170 * HOUR).contains(&(w.elapsed_moves() as u32)));
        }
        let mut loaded = resume(&w, &data);
        assert_eq!(loaded.apply(Wait), Outcome::Blocked);
    }
}

/// Unvisited ground stays in its zone while age advances on the global
/// clock. Loading an opened pack must preserve its serving count and age.
#[test]
fn parked_food_ages_while_the_survivor_is_away() {
    let data = fixture(vec![]);
    let mut w = game(&data);
    w.advance_time(HOUR).unwrap();
    let id = w.place_single_by_id(p(1), "snack").unwrap();
    assert_eq!(
        w.apply(Consume(id)),
        Outcome::Consumed(data.item_kind("snack").unwrap())
    );
    w.enter_zone("store", Some(bare(&data))).unwrap();
    w.advance_time(30 * HOUR).unwrap();
    let mut loaded = game(&data);
    loaded
        .restore_snapshot(&w.snapshot().unwrap(), |_| Ok(bare(&data)))
        .unwrap();
    loaded.enter_zone("valley", None).unwrap();
    let food = loaded.food(id).unwrap();
    assert_eq!(food.age_seconds, 30 * 3600 + 2);
    assert_eq!(food.portions, 2);
    assert_eq!(loaded.apply(Consume(id)), Outcome::Spoiled);
}

/// Draining a wielded vessel removes the child alone. Restoring a save
/// should leave the lighter, empty vessel equipped in the same hand.
#[test]
fn drinking_keeps_the_wielded_vessel() {
    let data = fixture(vec![]);
    let mut w = game(&data);
    let cup = w.place_single_by_id(p(1), "cup").unwrap();
    let milk = data.item_kind("milk").unwrap();
    w.place_liquid(cup, milk, 1).unwrap();
    w.apply(Pickup(cup));
    assert!(matches!(
        w.apply(crt_core::Action::ToggleInstance(cup)),
        Outcome::Wielded(_)
    ));
    assert_eq!(w.apply(Consume(cup)), Outcome::Consumed(milk));
    let loaded = resume(&w, &data);
    assert_eq!(loaded.weapon_instance(), Some(cup));
    assert!(loaded.contents(cup).is_none());
    assert_eq!(loaded.load().weight_mg, 30000);
}

/// Restore validates independent nutrition counters and the age of each
/// perishable batch before replacing the fresh game.
#[test]
fn impossible_needs_and_future_food_are_rejected_atomically() {
    let data = fixture(vec![]);
    let mut w = game(&data);
    w.place_single_by_id(p(1), "snack").unwrap();
    let mut fresh = game(&data);
    let before = saved(&fresh);
    for (key, value) in [
        ("/needs/hunger", json!(0)),
        ("/needs/healthy_kcal", json!(1)),
        ("/needs/sickness_seconds", json!(86401)),
        ("/needs/death", json!("starvation")),
        (
            "/zones/0/ground/0/object",
            json!({"id":1,"kind":"snack","count":1,"position":{"x":1,"y":0},"damage":0,"born_at":100}),
        ),
    ] {
        let mut bad: Value = serde_json::from_slice(&saved(&w)).unwrap();
        *bad.pointer_mut(key).unwrap() = value;
        let snapshot = serde_json::from_value(bad).unwrap();
        assert!(fresh
            .restore_snapshot(&snapshot, |_| unreachable!())
            .is_err());
        assert_eq!(saved(&fresh), before);
    }
}

/// A deterministic preview must include an existing parasite's calorie
/// penalty, cap repeated stimulants and leave the sickness roll for play.
#[test]
fn meal_preview_includes_caps_without_rolling_for_contamination() {
    let data = fixture(vec![
        json!({"type":"COMESTIBLE","id":"test_meal","copy-from":"meal","charges":4,"parasites":1,"stim":5,"flags":"NO_BLOAT","contamination":[{"disease":"bad_food","probability":100}]}),
    ]);
    let mut w = game(&data);
    let id = w.place_single_by_id(p(1), "test_meal").unwrap();
    let before = saved(&w);
    let first = w.after_consuming(id).unwrap();
    assert_eq!(
        (first.stomach_kcal, first.health, first.stimulant),
        (400, 2, 5)
    );
    assert!(!first.parasites);
    assert_eq!(first.sickness_seconds, 0);
    assert_eq!(before, saved(&w));
    for _ in 0..3 {
        assert!(matches!(w.apply(Consume(id)), Outcome::Consumed(_)));
    }
    let last = w.after_consuming(id).unwrap();
    assert_eq!(
        (last.stomach_kcal, last.health, last.stimulant),
        (1000, 8, 15)
    );
    assert!(last.parasites && last.sickness_seconds > 0);
    w.apply(Consume(id));
    assert_eq!(w.needs().unwrap().stomach_kcal, last.stomach_kcal);
    assert!(w.after_consuming(id).is_none());
}

/// What: a new wave-24 survivor starts at thirst 1 (Hydrated) instead of 0
/// (Turgid), while older waves keep thirst 0. Why: Bright Nights runs
/// `u.process_turn()` inside `start_game()`, ticking `update_needs` once at
/// spawn. How: compare `enable_needs()` with and without `Wave::CURRENT`.
#[test]
fn new_wave_survivor_starts_hydrated() {
    let data = fixture(vec![]);
    let legacy = game(&data);
    assert_eq!(legacy.needs().unwrap().thirst, 0);

    let mut current = bare(&data);
    current.enable_wave(crt_core::Wave::CURRENT).unwrap();
    current.seed_combat(42);
    current.set_survivor(Survivor::new(&data)).unwrap();
    current.enable_injuries().unwrap();
    current.enable_needs().unwrap();
    assert_eq!(current.needs().unwrap().thirst, 1);
}
