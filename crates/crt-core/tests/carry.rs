//! Inventory dimensions, manual pickup limits and the effect of weight on time.

use crt_core::{
    Action::{Drop, Pickup, Step, ToggleGear, ToggleRun},
    Catalog,
    Direction::{East, West},
    Item::{Bandage, Battery, Jacket},
    Load, MapSpec, Outcome, PickupGear, PickupProblem, Point, Survivor, Wave, World, WorldNews,
};
use serde_json::json;

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}

fn world(data: &Catalog, map: serde_json::Value) -> World<'_> {
    let spec: MapSpec = serde_json::from_value(map).unwrap();
    World::new(spec.build(data).unwrap(), p(0)).unwrap()
}

fn fixture() -> Catalog {
    Catalog::from_json(&json!([
        {"type":"terrain","id":"floor","name":"floor","move_cost":2,"symbol":"."},
        {"type":"terrain","id":"closed","copy-from":"floor","move_cost":0,"open":"floor"},
        {"type":"GENERIC","id":"bar","weight":"67500 g","volume":"100 ml","bashing":2},
        {"type":"GENERIC","id":"block","weight":"180 kg 1 mg","volume":"2 L","bashing":2},
        {"type":"ARMOR","abstract":"coat","material_thickness":3,"storage":"750 ml"},
        {"type":"ARMOR","id":"jacket_leather","copy-from":"coat","relative":{"storage":"250 ml"}},
        {"type":"COMESTIBLE","abstract":"ration","charges":4,"weight":"25 g","volume":"500 ml"},
        {"type":"COMESTIBLE","id":"snack","copy-from":"ration","relative":{"charges":-1}},
        {"type":"AMMO","id":"pellets","count":20,"stack_size":50,"weight":"900 mg","volume":"54 ml"}
    ]).to_string()).unwrap()
}

/// Check the real BN definitions and use two separate packs to make sure the
/// volume rounds per physical pack, even as individual uses are consumed.
#[test]
fn bandage_volume_rounds_up_per_pack() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let data = Catalog::load_for_mission(&root).unwrap();
    let mut w = world(&data, json!({"rows":[".."],"fill_ter":"t_floor"}));
    let def = w.item_definition(Bandage).unwrap();
    assert_eq!((def.default_charges, def.stack_size), (3, 9));
    assert_eq!((def.weight_for(6), def.volume_for(6)), (420_000, 167));
    for _ in 0..2 {
        w.place_item(p(1), Bandage, 3).unwrap();
    }
    w.apply(Step(East));
    assert_eq!((w.load().weight_mg, w.load().volume_ml), (420_000, 168));
    for (count, mass, volume) in [(3, 210_000, 84), (2, 140_000, 56), (1, 70_000, 28)] {
        let pack = w.instance(1).unwrap();
        assert_eq!(pack.count, count);
        assert_eq!(w.dimensions(pack), (mass, volume));
        assert_eq!(w.load().volume_ml, volume + 84);
        assert!(w.consume(Bandage));
    }
    assert_eq!((w.load().weight_mg, w.load().volume_ml), (210_000, 84));
}

/// Equip the first two pieces from the ground with empty pockets. The jacket
/// provides enough space for two empty batteries but never for a second bat.
#[test]
fn only_stowed_items_take_up_storage() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let data = Catalog::load_for_mission(&root).unwrap();
    let mut w = world(&data, json!({"rows":[".."],"fill_ter":"t_floor"}));
    w.set_survivor(Survivor::new(&data)).unwrap();
    w.set_manual_pickup(true);
    let bat = data.item_kind("bat_metal_bolted").unwrap();
    w.place_item(p(1), bat, 2).unwrap();
    w.place_item(p(1), Jacket, 1).unwrap();
    w.place_item(p(1), Battery, 3).unwrap();
    assert_eq!(w.apply(Pickup(4)), Outcome::NoStorage);
    assert_eq!(w.apply(Pickup(2)), Outcome::PickedUp(bat));
    assert_eq!(w.apply(Pickup(3)), Outcome::PickedUp(Jacket));
    assert_eq!(w.apply(Pickup(4)), Outcome::PickedUp(Battery));
    assert_eq!(
        (w.weapon_instance(), w.armor_instance()),
        (Some(2), Some(3))
    );
    assert_eq!(
        w.load(),
        Load {
            weight_mg: 3_050_000,
            volume_ml: 500,
            storage_ml: 1000,
            capacity_mg: 45_000_000,
        }
    );
    assert_eq!(w.apply(Pickup(1)), Outcome::NoStorage);
    assert_eq!(w.apply(ToggleGear(bat)), Outcome::NoStorage);
    assert_eq!(w.apply(Pickup(5)), Outcome::PickedUp(Battery));
    assert_eq!(w.apply(Pickup(6)), Outcome::NoStorage);
    assert_eq!(
        w.apply(Drop {
            id: 3,
            count: 1,
            position: p(0)
        }),
        Outcome::NoStorage
    );
    assert_eq!(w.elapsed_moves(), 400);
    assert_eq!((w.load().weight_mg, w.load().volume_ml), (3_800_000, 1000));
    assert_eq!(w.instance(1).unwrap().position, Some(p(1)));
}

/// A child's new default count also sets its implicit stack size, while an
/// explicit ammo stack size can differ from the number actually in a pack.
#[test]
fn inherited_storage_and_initial_charge_counts_apply_after_loading() {
    let data = fixture();
    let mut w = world(&data, json!({"rows":[".."],"fill_ter":"floor"}));
    let snack = data.item_definition("snack").unwrap();
    assert_eq!((snack.default_charges, snack.stack_size), (3, 3));
    assert_eq!(w.item_definition(Jacket).unwrap().storage_ml, 1000);
    w.place_item_by_id(p(1), "snack", 1).unwrap();
    w.place_item_by_id(p(1), "pellets", 2).unwrap();
    w.apply(Step(East));
    assert_eq!(w.dimensions(w.instance(1).unwrap()), (75_000, 500));
    assert_eq!(w.dimensions(w.instance(2).unwrap()), (18_000, 22));
    assert_eq!((w.load().weight_mg, w.load().volume_ml), (111_000, 544));
}

/// Bad storage and stack metadata must fail at the responsible definition.
/// A malformed denominator must never reach inventory arithmetic.
#[test]
fn invalid_carry_fields_identify_the_item_and_property() {
    for (property, value) in [
        ("storage", json!("-1 ml")),
        ("stack_size", json!(0)),
        ("stack_size", json!(1.5)),
        ("charges", json!(65_536)),
        ("stackable", json!("yes")),
    ] {
        let mut item = json!({"type":"COMESTIBLE","id":"broken_pack"});
        item[property] = value;
        let result = Catalog::from_json(&json!([item]).to_string()).unwrap_err();
        let message = format!("{result:#}");
        assert!(
            message.contains("broken_pack") && message.contains(property),
            "{message}"
        );
    }
}

/// Check both pickup limits to the milligram and the separate integer
/// thresholds where BN first adds stamina burn and first reduces speed.
#[test]
fn excess_weight_uses_independent_burn_and_speed_thresholds() {
    let data = fixture();
    let mut survivor = Survivor::new(&data);
    let capacity = survivor.weight_capacity_mg();
    assert_eq!(capacity, 45_000_000);
    let empty = Load {
        capacity_mg: capacity,
        ..Load::default()
    };
    for (dangerous, limit) in [(false, capacity), (true, 4 * capacity)] {
        assert!(empty.can_lift(limit, dangerous));
        assert!(!empty.can_lift(limit + 1, dangerous));
    }
    for (weight_mg, walk, run, speed) in [
        (45_000_000, 15, 105, 100),
        (45_449_999, 15, 105, 100),
        (45_450_000, 16, 112, 100),
        (46_799_999, 18, 126, 100),
        (46_800_000, 19, 133, 99),
        (67_500_000, 65, 455, 88),
        (180_000_000, 315, 2205, 25),
    ] {
        let load = Load { weight_mg, ..empty };
        let rules = data.stamina_rules();
        assert_eq!(survivor.loaded_move_burn(100, rules, false, load), walk);
        assert_eq!(survivor.loaded_move_burn(50, rules, true, load), run);
        assert_eq!(load.speed(), speed);
    }
    survivor.strength = 10;
    assert_eq!(survivor.weight_capacity_mg(), 53_000_000);
    let saturated = Load {
        weight_mg: u64::MAX,
        ..empty
    };
    assert!(!saturated.can_lift(1, true));
    assert_eq!(saturated.speed(), 25);
    assert_eq!(saturated.elapsed(u32::MAX), u32::MAX);
}

/// A heavy wielded weapon slows movement and opening doors alike. Only the
/// original travel cost burns stamina, and releasing the weapon is free.
#[test]
fn dangerous_pickup_slows_route_until_the_load_is_dropped() {
    let data = fixture();
    let mut w = world(
        &data,
        json!({"rows":["..+"],"fill_ter":"floor","terrain":{"+":"closed"}}),
    );
    w.set_survivor(Survivor::new(&data)).unwrap();
    w.set_manual_pickup(true);
    let bar = data.item_kind("bar").unwrap();
    w.place_item(p(1), bar, 1).unwrap();
    w.place_item_by_id(p(1), "block", 1).unwrap();
    assert_eq!(w.apply(Pickup(1)), Outcome::TooHeavy);
    w.set_dangerous_pickups(true);
    assert_eq!(w.apply(Pickup(2)), Outcome::TooHeavy);
    assert_eq!(w.apply(Pickup(1)), Outcome::PickedUp(bar));
    assert_eq!((w.elapsed_moves(), w.load().speed()), (100, 88));
    let route = w.walking_route(p(2)).unwrap();
    assert_eq!((route.moves, route.steps.len()), (342, 3));
    let mut run = w.clone();
    run.apply(ToggleRun);
    run.apply(Step(East));
    assert_eq!(
        (run.elapsed_moves(), run.survivor().unwrap().stamina),
        (157, 9545)
    );
    for dir in route.steps {
        w.apply(Step(dir));
    }
    assert_eq!((w.player(), w.elapsed_moves()), (p(2), 442));
    assert_eq!(w.survivor().unwrap().stamina, 9931);
    assert_eq!(
        w.apply(Drop {
            id: 1,
            count: 1,
            position: p(2)
        }),
        Outcome::Dropped(bar)
    );
    assert_eq!((w.elapsed_moves(), w.load().speed()), (442, 100));
    assert_eq!(w.walking_route(p(0)).unwrap().moves, 200);
}

/// Stepping onto heavy loot pays the cost of the incoming step with the
/// previous load. Non-survival worlds keep their original timing both ways.
#[test]
fn automatic_pickup_only_slows_subsequent_survival_actions() {
    let data = fixture();
    for survival in [true, false] {
        let mut w = world(&data, json!({"rows":[".."],"fill_ter":"floor"}));
        if survival {
            w.set_survivor(Survivor::new(&data)).unwrap();
        }
        w.place_item_by_id(p(1), "bar", 1).unwrap();
        w.apply(Step(East));
        assert_eq!(w.elapsed_moves(), 100);
        assert_eq!(w.survivor().map(|s| s.stamina), survival.then_some(10_000));
        w.apply(Step(West));
        assert_eq!(w.elapsed_moves(), if survival { 214 } else { 200 });
    }
}

/// A walking forecast for a running player must collect the heavy bar on
/// the trial map only. The following door bump and step are both slower.
#[test]
fn walking_route_accounts_for_automatic_pickups_mid_route() {
    let data = fixture();
    let mut w = world(
        &data,
        json!({"rows":["..+"],"fill_ter":"floor","terrain":{"+":"closed"}}),
    );
    w.set_survivor(Survivor::new(&data)).unwrap();
    w.place_item_by_id(p(1), "bar", 1).unwrap();
    w.apply(ToggleRun);
    w.set_manual_pickup(true);
    assert_eq!(w.walking_route(p(2)).unwrap().moves, 300);
    w.set_manual_pickup(false);
    let route = w.walking_route(p(2)).unwrap();
    assert_eq!(route.moves, 100 + 114 + 114);
    assert!(w.is_running());
    assert_eq!(w.load().weight_mg, 0);
    assert_eq!(w.instance(1).unwrap().position, Some(p(1)));
    w.apply(ToggleRun);
    for dir in route.steps {
        w.apply(Step(dir));
    }
    assert_eq!((w.player(), w.elapsed_moves()), (p(2), route.moves));
}

/// Use a passable open variant to isolate the bump rule from the real safe's
/// permanent movement penalty. Only an explicit open action clears this path.
#[test]
fn a_closed_safe_is_not_a_bump_open_door() {
    let data = Catalog::from_json(
        &json!([
            {"type":"terrain","id":"floor","name":"floor","move_cost":2,"symbol":"."},
            {"type":"furniture","id":"f_safe_c","name":"safe","symbol":"X","move_cost_mod":-1,
             "flags":["SEALED","CONTAINER"],"open":"f_safe_o"},
            {"type":"furniture","id":"f_safe_o","name":"open safe","symbol":"O","move_cost_mod":0}
        ])
        .to_string(),
    )
    .unwrap();
    let mut w = world(
        &data,
        json!({"rows":[".X."],"fill_ter":"floor","furniture":{"X":"f_safe_c"}}),
    );
    assert!(w.walking_route(p(2)).is_none());
    assert_eq!(w.apply(Step(East)), Outcome::Blocked);
    assert_eq!(w.apply(crt_core::Action::Open(East)), Outcome::Opened);
    assert_eq!(w.walking_route(p(2)).unwrap().moves, 200);
}

/// Preview both the type shortcut and the selected physical id before and
/// after picking up a jacket. Only the successful action may spend time.
#[test]
fn gear_previews_share_the_storage_check_with_equipment_changes() {
    let data = fixture();
    let mut w = world(&data, json!({"rows":[".."],"fill_ter":"floor"}));
    w.set_survivor(Survivor::new(&data)).unwrap();
    w.set_manual_pickup(true);
    w.set_dangerous_pickups(true);
    let bar = data.item_kind("bar").unwrap();
    w.place_item(p(1), bar, 1).unwrap();
    w.place_item(p(1), Jacket, 1).unwrap();
    assert_eq!(w.gear_shortcut(bar), Outcome::MissingGear(bar));
    assert_eq!(w.gear_change(1), Outcome::Blocked);
    w.apply(Pickup(1));
    assert_eq!(w.gear_change(1), Outcome::NoStorage);
    assert_eq!(w.gear_shortcut(bar), Outcome::NoStorage);
    assert_eq!(w.apply(ToggleGear(bar)), Outcome::NoStorage);
    assert_eq!((w.weapon_instance(), w.elapsed_moves()), (Some(1), 100));
    w.apply(Pickup(2));
    assert_eq!(w.gear_change(1), Outcome::Stowed(bar));
    assert_eq!(w.gear_shortcut(bar), Outcome::Stowed(bar));
    assert_eq!((w.weapon_instance(), w.elapsed_moves()), (Some(1), 214));
    assert_eq!(w.apply(ToggleGear(bar)), Outcome::Stowed(bar));
    assert_eq!((w.weapon_instance(), w.elapsed_moves()), (None, 328));
    assert_eq!(w.gear_change(1), Outcome::Wielded(bar));
}

/// A floor with three squares, with anvils of 54 kg and a bag for them. The
/// survivor can carry 45 kg well.
fn anvils<'a>(data: &'a Catalog, release: Option<&str>, traits: &[&str], count: u32) -> World<'a> {
    let mut w = world(data, json!({"rows":["..."],"fill_ter":"t_floor"}));
    let wave = release.map_or(Some(Wave::CURRENT), Wave::of_release);
    w.enable_wave(wave.unwrap()).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_mutations(traits).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_needs().unwrap();
    w.enable_environment(crt_core::Calendar::default(), 42)
        .unwrap();
    let bag = w.place_single_by_id(p(1), "backpack").unwrap();
    w.set_manual_pickup(true);
    let worn = w.apply(crt_core::Action::EquipPickup(bag, PickupGear::Wear));
    assert!(matches!(worn, Outcome::Worn(_)), "{worn:?}");
    if count > 0 {
        w.place_item_by_id(p(1), "anvil", count).unwrap();
    }
    w.take_news();
    w
}

fn real_data() -> Catalog {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    Catalog::load(&root).unwrap()
}

fn floor_ids(w: &World) -> Vec<u64> {
    w.ground_instances_at(p(1)).map(|it| it.id).collect()
}

/// BN refuses an item only above four times the capacity, and says once that
/// the load is too much. What: the limit, the message and the automatic
/// pickup. Why: CRT refused everything above the capacity itself. How: take
/// four anvils one by one, walk onto four, and do the same in a game of
/// release 0.210.0.
#[test]
fn a_pickup_goes_up_to_four_times_the_capacity() {
    let data = real_data();
    let mut w = anvils(&data, None, &[], 4);
    let ids = floor_ids(&w);
    let mut said = 0;
    for &id in &ids[..3] {
        assert_eq!(w.pickup_problem(id), None);
        assert!(matches!(w.apply(Pickup(id)), Outcome::PickedUp(_)));
        let news = w.take_news();
        said += news
            .iter()
            .filter(|n| **n == WorldNews::Overburdened)
            .count();
    }
    assert_eq!(said, 1, "only the first anvil crosses the capacity");
    assert_eq!(w.pickup_problem(ids[3]), Some(PickupProblem::TooHeavy));
    assert_eq!(w.apply(Pickup(ids[3])), Outcome::TooHeavy);

    // A step takes no more than that, and with the option of the player no
    // more than the capacity.
    for (limited, left) in [(false, 1), (true, 4)] {
        let mut w = anvils(&data, None, &[], 0);
        w.set_manual_pickup(false);
        w.set_pickup_limit_capacity(limited).unwrap();
        for _ in 0..4 {
            w.place_single_by_id(p(1), "anvil").unwrap();
        }
        assert_eq!(w.apply(Step(East)), Outcome::Moved);
        assert_eq!(floor_ids(&w).len(), left, "limited: {limited}");
        assert!(w.last_pickup_blocked());
        assert_eq!(w.take_news().contains(&WorldNews::Overburdened), !limited);
    }

    let mut old = anvils(&data, Some("0.210.0"), &[], 1);
    let id = floor_ids(&old)[0];
    assert_eq!(old.apply(Pickup(id)), Outcome::TooHeavy);
    old.set_dangerous_pickups(true);
    assert!(matches!(old.apply(Pickup(id)), Outcome::PickedUp(_)));
    assert!(old.take_news().is_empty());
}

/// BN `burn_move_stamina` hurts a survivor who walks with too much weight and
/// has no breath left or a bad back. What: who feels it, and the bound of one
/// pain for 800 grams. Why: the higher limit must not come without its costs.
/// How: walk to and fro with anvils, and count the messages and the pain.
#[test]
fn too_much_weight_strains_the_body_up_to_a_bound() {
    let data = real_data();
    let walk = |release, traits: &[&str], count: u32, steps: u32| {
        let mut w = anvils(&data, release, traits, count);
        w.set_dangerous_pickups(true);
        for id in floor_ids(&w) {
            let taken = w.apply(Pickup(id));
            assert!(
                matches!(taken, Outcome::PickedUp(_)),
                "{taken:?} {traits:?}"
            );
        }
        w.take_news();
        let load = w.load();
        let bound = (load.weight_mg - load.capacity_mg) / 800_000;
        let (mut strains, mut pain) = (0, 0);
        for step in 0..steps {
            let way = if step % 2 == 0 { East } else { West };
            assert_eq!(w.apply(Step(way)), Outcome::Moved);
            let news = w.take_news();
            strains += u64::from(news.contains(&WorldNews::Strained));
            pain = pain.max(u64::from(w.injuries().unwrap().pain()));
        }
        (strains, pain, bound)
    };
    // A bad back also lowers the capacity. The pain stops at the excess weight.
    let (strains, pain, bound) = walk(None, &["BADBACK"], 1, 900);
    assert_eq!(pain, bound);
    assert!(strains > bound && (20..70).contains(&strains), "{strains}");
    // A healthy back feels nothing until the breath is gone.
    assert_eq!(walk(None, &[], 1, 100).0, 0);
    let (strains, pain, _) = walk(None, &[], 3, 100);
    assert!(strains > 5 && pain > 5, "{strains} {pain}");
    let numb = walk(None, &["BADBACK", "NOPAIN"], 1, 300);
    assert!(numb.0 > 0 && numb.1 == 0, "{numb:?}");
    let old = walk(Some("0.210.0"), &["BADBACK"], 2, 100);
    assert_eq!((old.0, old.1), (0, 0));
}

/// What: a survivor with an anvil, over the plain capacity, fills a carried bag,
/// a magazine, a gun and a bottle from the floor. What comes out of a gun falls
/// down. Why: BN puts things in and reloads without a look at the weight, and
/// `i_add_or_drop` keeps no more than the capacity. How: do each once now and in
/// a game of release 0.211.0, which refused the first and kept the second.
#[test]
fn only_what_comes_out_of_a_thing_is_weighed() {
    let data = real_data();
    for (release, unweighed) in [(None, true), (Some("0.211.0"), false)] {
        let mut w = anvils(&data, release, &[], 1);
        let anvil = floor_ids(&w)[0];
        let gives = ["bag_canvas", "glock_19", "glockmag", "bottle_plastic"];
        let [bag, gun, empty, bottle] = gives.map(|id| {
            let id = w.place_single_by_id(p(1), id).unwrap();
            let taken = w.apply(Pickup(id));
            assert!(matches!(taken, Outcome::PickedUp(_)), "{taken:?}");
            id
        });
        assert!(matches!(w.apply(Pickup(anvil)), Outcome::PickedUp(_)));
        assert!(w.load().weight_mg > w.load().capacity_mg);

        let [rock, magazine, rounds, full] = ["rock", "glockmag", "9mm", "bottle_plastic"]
            .map(|id| w.place_single_by_id(p(1), id).unwrap());
        let water = data.item_kind("water_clean").unwrap();
        w.place_liquid(full, water, 2).unwrap();
        let put = w.put_in(rock, bag);
        assert_eq!(put.is_ok(), unweighed, "{put:?}");
        let filled = w.reload_selected(empty, rounds, None);
        assert_eq!(filled.is_ok(), unweighed, "{filled:?}");
        let loaded = w.reload_selected(gun, magazine, None);
        assert_eq!(loaded.is_ok(), unweighed, "{loaded:?}");
        let pour = w.apply(crt_core::Action::Pour {
            from: full,
            to: bottle,
        });
        let poured = matches!(pour, Outcome::Poured(_));
        assert_eq!(poured, unweighed, "{pour:?}");
        if !unweighed {
            w.reload_selected(gun, empty, None).unwrap();
        }
        w.unload_selected(gun).unwrap();
        let out = if unweighed { magazine } else { empty };
        let place = w.instance(out).unwrap().position;
        assert_eq!(place, unweighed.then_some(p(0)), "{release:?}");
    }
}
