//! Exercise real BN water sources, illness, purification and container identity.
use crt_core::{
    Action::{Consume, Pour},
    Calendar, Catalog, CombatCondition, MapSpec, Outcome, Point, Survivor, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load_for_mission(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
            .unwrap()
    })
}

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}

fn game(terrain: &str, seed: u64, modern: bool) -> World<'static> {
    weather_game(terrain, seed, modern, 42)
}

fn weather_game(terrain: &str, seed: u64, modern: bool, weather: u64) -> World<'static> {
    let data = data();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":[".w."], "fill_ter":"t_dirt", "terrain":{"w":terrain}
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), p(0)).unwrap();
    w.seed_combat(42);
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_needs().unwrap();
    w.enable_environment(Calendar::default(), weather).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_food_temperature().unwrap();
    if modern {
        w.enable_water_sources(seed).unwrap();
    }
    w
}
fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn restore(w: &mut World<'_>, value: &Value) -> anyhow::Result<()> {
    w.restore_snapshot(&serde_json::from_value(value.clone())?, |_| unreachable!())
}
fn give(w: &mut World<'_>, name: &str) -> u64 {
    w.give_starting_item(data().item_kind(name).unwrap())
        .unwrap()
}
fn pump() -> World<'static> {
    game("t_water_pump", 2, true)
}

/// Check the source precedence and four terrain denominators against BN.
/// Sewage always carries poison, while salt water remains an inedible material.
#[test]
fn bn_terrain_controls_the_draw_not_the_menu() {
    for (tile, kind, chance) in [
        ("t_water_pump", "water", Some(3)),
        ("t_water_sh", "water", Some(3)),
        ("t_water_dp", "water", Some(4)),
        ("t_water_moving_sh", "water", Some(10)),
        ("t_water_moving_dp", "water", Some(20)),
        ("t_sewage", "water_sewage", Some(1)),
        ("t_swater_dp", "salt_water", None),
    ] {
        let mut w = game(tile, 2, true);
        let id = give(&mut w, "canteen");
        let remote = w.place_single_by_id(p(2), "bottle_plastic").unwrap();
        let before = save(&w);
        for _ in 0..3 {
            assert_eq!(w.water_poison_chance(p(1)), chance, "{tile}");
        }
        assert!(w.fill_from_source(p(1), remote).is_err());
        assert_eq!(save(&w), before);
        assert_eq!(w.fill_from_source(p(1), id).unwrap(), 6);
        assert_eq!(w.elapsed_moves(), 600);
        let liquid = w.contents(id).unwrap();
        assert_eq!(w.item_id(liquid.kind), kind);
        match kind {
            "water_sewage" => assert!((1..=7).contains(&liquid.poison)),
            "salt_water" => assert_eq!(liquid.poison, 0),
            _ => assert!(liquid.poison <= 4),
        }
        if kind != "water" {
            assert_eq!(w.consume_preview(id), Outcome::NotFood);
            assert!(w.water_purification(id).is_none());
        }
        let mut copy = game(tile, 2, true);
        restore(&mut copy, &save(&w)).unwrap();
        assert_eq!(copy.contents(id), Some(liquid));
    }
}

/// The same saved draw must survive splitting, topping up and drinking.
/// Compare the actual food poisoning and acute combat condition after a restart.
#[test]
fn drawn_poison_follows_the_serving_through_a_split_and_reload() {
    let mut w = pump();
    let from = give(&mut w, "bottle_plastic");
    let to = give(&mut w, "canteen");
    let raw = data().item_kind("water").unwrap();
    w.fill_from_source(p(1), from).unwrap();
    assert_eq!(w.contents(from).unwrap().poison, 3);
    assert_eq!(w.apply(Pour { from, to }), Outcome::Poured(raw));
    assert_eq!(w.contents(to).unwrap().poison, 3);
    assert_eq!(w.contents(from).unwrap().poison, 3);
    let saved = save(&w);
    let mut copy = pump();
    restore(&mut copy, &saved).unwrap();
    for world in [&mut w, &mut copy] {
        assert_eq!(world.apply(Consume(from)), Outcome::Consumed(raw));
        assert_eq!(world.contents(from), None);
        assert_eq!(world.needs().unwrap().sickness_seconds, 5398);
        assert_eq!(world.combat_conditions()[&CombatCondition::Poisoned], 17750);
        assert_eq!(world.fill_from_source(p(1), to).unwrap(), 5);
        assert_eq!(world.contents(to).unwrap().poison, 3);
    }
    assert_eq!(save(&w), save(&copy));
    restore(&mut pump(), &save(&copy)).unwrap();
}

/// A poison-resistant survivor still drinks and spends time. Skipping
/// the poison effects must leave both illness counters at zero.
#[test]
fn immune_survivors_can_drink_the_same_tainted_water() {
    let mut w = pump();
    w.enable_mutations(&["POISRESIST"]).unwrap();
    let bottle = give(&mut w, "bottle_plastic");
    w.fill_from_source(p(1), bottle).unwrap();
    assert_eq!(w.contents(bottle).unwrap().poison, 3);
    assert!(matches!(w.apply(Consume(bottle)), Outcome::Consumed(_)));
    assert_eq!(w.needs().unwrap().sickness_seconds, 0);
    assert!(!w
        .combat_conditions()
        .contains_key(&CombatCondition::Poisoned));
    assert_eq!(w.contents(bottle).unwrap().charges, 1);
}

/// Each treatment draws from the actual pack, tool or compatible cell.
/// Repeating it on clean water cannot spend a second charge or action.
#[test]
fn purifying_raw_water_preserves_its_id_age_and_volume() {
    for name in ["pur_tablets", "char_purifier", "water_purifier"] {
        let mut w = pump();
        let bottle = give(&mut w, "canteen");
        let tool = give(&mut w, name);
        let battery = if name == "water_purifier" {
            let id = give(&mut w, "light_battery_cell");
            w.set_initial_charge(id, 7).unwrap();
            Some(id)
        } else {
            None
        };
        w.fill_from_source(p(1), bottle).unwrap();
        let old = w.contents(bottle).unwrap();
        let age = w.food(bottle).unwrap().age_seconds;
        let plan = w.water_purification(bottle).unwrap();
        assert_eq!(
            (plan.tool, plan.battery, plan.charges, plan.moves),
            (tool, battery, 1, 200)
        );
        assert_eq!(w.purify_water(bottle).unwrap(), plan);
        let new = w.contents(bottle).unwrap();
        assert_eq!(w.item_id(new.kind), "water_clean");
        assert_eq!((new.id, new.charges, new.poison), (old.id, old.charges, 0));
        assert_eq!(w.food(bottle).unwrap().age_seconds, age + 2);
        assert_eq!(w.elapsed_moves(), 800);
        match name {
            "pur_tablets" => assert_eq!(w.pack_charges(tool), Some(14)),
            "char_purifier" => assert_eq!(w.tool_charges(tool), Some(149)),
            _ => assert_eq!(w.battery(battery.unwrap()).unwrap().charges, 6),
        }
        let after = save(&w);
        assert!(w.purify_water(bottle).is_err());
        assert_eq!(save(&w), after);
        let mut copy = pump();
        restore(&mut copy, &after).unwrap();
        assert_eq!(copy.contents(bottle), Some(new));
        copy.apply(Consume(bottle));
        assert_eq!(copy.needs().unwrap().sickness_seconds, 0);
    }
}

/// A discharged device cannot process a container. Six portions can still
/// be boiled using the existing pan and eighteen hotplate charges.
#[test]
fn boiling_removes_poison_after_a_failed_purifier_attempt() {
    let mut w = pump();
    let canteen = give(&mut w, "canteen");
    let tool = give(&mut w, "char_purifier");
    w.set_initial_charge(tool, 0).unwrap();
    let battery = give(&mut w, "medium_battery_cell");
    w.set_initial_charge(battery, 18).unwrap();
    for id in ["pan", "hotplate"] {
        give(&mut w, id);
    }
    w.fill_from_source(p(1), canteen).unwrap();
    let before = save(&w);
    assert!(w.purify_water(canteen).is_err());
    assert_eq!(save(&w), before);
    assert!(
        w.craft(data().recipe_catalog().unwrap(), "water_clean", 6)
            .unwrap()
            .completed
    );
    assert_eq!(w.battery(battery).unwrap().charges, 0);
    let clean = w.contents(canteen).unwrap();
    assert_eq!(
        (w.item_id(clean.kind), clean.charges, clean.poison),
        ("water_clean", 6, 0)
    );
}

/// Original settlements have no water RNG. Reject a changed revision,
/// a different seed or a poisonous clean drink even if its size is valid.
#[test]
fn version_and_stack_validation_keep_water_rules_separate() {
    let old = || game("t_water_pump", 2, false);
    let mut legacy = old();
    let id = give(&mut legacy, "bottle_plastic");
    legacy.fill_from_source(p(1), id).unwrap();
    let before = save(&legacy);
    assert_eq!(legacy.contents(id).unwrap().poison, 0);
    assert!(legacy.water_poison_chance(p(1)).is_none());
    assert!(before["settlement"].get("water_rolls").is_none());
    restore(&mut old(), &before).unwrap();
    assert!(restore(&mut pump(), &before).is_err());
    let mut w = pump();
    let id = give(&mut w, "bottle_plastic");
    w.fill_from_source(p(1), id).unwrap();
    let value = save(&w);
    assert!(restore(&mut old(), &value).is_err());
    assert!(restore(&mut game("t_water_pump", 3, true), &value).is_err());
    assert_eq!(
        value["inventory"]["carried"][0]["object"]["water_poison"],
        3
    );
    for poison in [0, 5] {
        let mut bad = value.clone();
        bad["inventory"]["carried"][0]["object"]["water_poison"] = json!(poison);
        assert!(restore(&mut pump(), &bad).is_err());
    }
    let mut bad = value.clone();
    bad["inventory"]["carried"][0]["object"]["liquid"][1] = json!("water_clean");
    assert!(restore(&mut pump(), &bad).is_err());
    let mut bad = value.clone();
    bad["settlement"]
        .as_object_mut()
        .unwrap()
        .remove("water_rolls");
    assert!(restore(&mut pump(), &bad).is_err());
}

/// BN uses integer division by eight, with a minimum of one. Test a
/// partial batch on either side of the second tablet and a full can.
#[test]
fn large_vessels_charge_the_whole_batch_once() {
    for (n, used) in [(8, 1), (15, 1), (16, 2), (40, 5)] {
        let mut w = pump();
        let vessel = w.place_single_by_id(p(1), "jerrycan").unwrap();
        let tool = give(&mut w, "pur_tablets");
        let raw = data().item_kind("water").unwrap();
        w.place_liquid(vessel, raw, n).unwrap();
        let plan = w.purify_water(vessel).unwrap();
        assert_eq!(plan.charges, used);
        assert_eq!(w.pack_charges(tool), Some(15 - used));
        let clean = w.contents(vessel).unwrap();
        assert_eq!((w.item_id(clean.kind), clean.charges), ("water_clean", n));
    }
}

/// A physical funnel can contaminate the first serving of ordinary rain.
/// Topping up must keep the same id and strength, including across a reload.
#[test]
fn a_funnel_samples_quality_only_when_the_vessel_is_empty() {
    let data = data();
    let seed = 8; // An hour of ordinary rain in the checkout.
    let mut rain = weather_game("t_dirt", 0, false, seed);
    rain.enable_ranged().unwrap();
    rain.enable_senses(Calendar::default()).unwrap();
    rain.enable_traps(seed).unwrap();
    rain.enable_trap_deployment(data.recipe_catalog().unwrap())
        .unwrap();
    rain.enable_trap_effects(seed).unwrap();
    let mut reference = None;
    for (quality, poison) in [(None, 0), (Some(1), 0), (Some(0), 1)] {
        let mut w = rain.clone();
        if let Some(seed) = quality {
            w.enable_water_sources(seed).unwrap();
        }
        let mut copy = w.clone();
        let jug = w.place_single_by_id(p(1), "jerrycan").unwrap();
        let tool = give(&mut w, "metal_funnel");
        w.deploy_trap(p(1), tool, false).unwrap();
        for _ in 0..60 {
            w.advance_time(6000).unwrap();
            if w.contents(jug).is_some() {
                break;
            }
        }
        let first = w.contents(jug).unwrap();
        assert_eq!(first.poison, poison);
        let snapshot = save(&w);
        restore(&mut copy, &snapshot).unwrap();
        for world in [&mut w, &mut copy] {
            world.advance_time(30 * 6000).unwrap();
            let next = world.contents(jug).unwrap();
            assert!(next.charges > first.charges);
            assert_eq!((next.id, next.poison), (first.id, poison));
            assert_eq!(
                save(world)["settlement"]["water_rolls"],
                snapshot["settlement"]["water_rolls"]
            );
            let result = (next.charges, world.food(jug).unwrap().age_seconds);
            assert_eq!(*reference.get_or_insert(result), result);
        }
        assert_eq!(save(&w), save(&copy));
    }
}
