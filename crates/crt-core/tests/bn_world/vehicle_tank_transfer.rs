//! Exercise tank transfers through the same selections used by the driver.
//! A native mount index identifies the tank, while the vessel keeps its id.
use super::*;
use crt_core::vehicles::{TankOption, VehiclePart};

const START: u64 = 7_905_600;

fn records(liquid: Value, inventory: Value) -> Files {
    let files = Files::new();
    files.write("test.sav",json!({"turn":START,"player":{
        "id":1,"name":"Mechanic","abs_pos":[-7,-7,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
        "stamina":8000,"worn":[{"typeid":"backpack"}],"inv":inventory
    }}));
    files.write("master.gsav", json!({"active_missions":[]}));
    edit_native(&files, "o.-1.-1", |o| o["npcs"] = json!([]));
    files.map(&json!([{"version":30,"coordinates":[-1,-1,0],"terrain":[["t_floor",144]],
        "vehicles":[{"type":"none","posx":6,"posy":5,"faceDir":0,"parts":[
            {"id":"frame_vertical","mount_dx":0,"mount_dy":0,"base":{"typeid":"frame"}},
            {"id":"fridgetank","mount_dx":0,"mount_dy":0,"enabled":true,
                "base":{"typeid":"fridgetank","contents":{"items":[liquid]}}},
            {"id":"storage_battery","mount_dx":0,"mount_dy":0,
                "base":{"typeid":"storage_battery","contents":{"items":[{"typeid":"battery","charges":100}]}}}
        ]}]
    }]));
    files
}

fn source(liquid: Value, inventory: Value) -> BnSave {
    records(liquid, inventory).load().unwrap()
}

fn game(save: &BnSave, water: bool) -> World<'static> {
    let mut w = save.build_nearby(data()).unwrap();
    w.import_bn_save(save).unwrap();
    w.set_manual_pickup(true);
    w.enable_settlement(save.calendar()).unwrap();
    w.enable_environment(save.calendar(), 81).unwrap();
    w.enable_food_temperature().unwrap();
    if water {
        w.enable_water_sources(81).unwrap();
    }
    w.enable_vehicles(data().vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    w.enable_vehicle_assembly().unwrap();
    w.enable_vehicle_refrigeration().unwrap();
    w.enable_compartment_cooling().unwrap();
    w.enable_vehicle_cables().unwrap();
    w.enable_tank_liquids().unwrap();
    save.populate_nearby(&mut w).unwrap();
    w
}

fn snapshot(w: &World) -> Vec<u8> {
    serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
}

fn resume(save: &BnSave, w: &World) -> World<'static> {
    let bytes = snapshot(w);
    let mut next = game(save, w.water_sources_enabled());
    next.restore_snapshot(&serde_json::from_slice(&bytes).unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(snapshot(&next), bytes);
    next
}

fn carried(w: &World, name: &str) -> u64 {
    w.instances()
        .find(|i| i.position.is_none() && w.item_id(i.kind) == name)
        .unwrap()
        .id
}

fn tank<'a>(w: &'a World) -> &'a VehiclePart {
    &w.vehicle(1).unwrap().parts[1]
}

fn select(w: &World, item: u64, drain: bool) -> TankOption {
    w.vehicle_tank_options(1)
        .into_iter()
        .find(|o| o.part == 1 && o.item == item && o.drain == drain)
        .unwrap()
}

/// BN weighs the entire eight-charge jug before clipping the refill to
/// one free space. Siphoning three portions then takes two 666 ml turns.
#[test]
fn native_milk_top_up_and_siphon_keep_the_full_lot_weight() {
    let save = source(
        json!({"typeid":"milk","charges":239,"rot":12000,"last_rot_check":START,"active":true}),
        json!([{"typeid":"hose"},{"typeid":"canteen"},
            {"typeid":"jug_plastic","contents":{"items":[{"typeid":"milk","charges":8,"rot":2400,"active":true}]}}]),
    );
    let mut w = game(&save, true);
    let jug = carried(&w, "jug_plastic");
    let canteen = carried(&w, "canteen");
    let old = w.contents(jug).unwrap();
    assert_eq!((old.charges, w.food(jug).unwrap().age_seconds), (8, 2400));
    let refill = select(&w, jug, false);
    assert_eq!(refill.available, 1);
    let report = w.vehicle_tank_action(1, refill.clone(), 8).unwrap();
    assert_eq!(report.transferred, 1);
    let source = w.contents(jug).unwrap();
    assert_eq!((source.id, source.charges), (old.id, 7));
    let milk = tank(&w).liquid.unwrap();
    assert_eq!(
        (tank(&w).charges, milk.rot_seconds, milk.last_rot_check),
        (240, 11689, START)
    );
    let before = snapshot(&w);
    assert!(w.vehicle_tank_action(1, refill, 1).is_err());
    assert_eq!(snapshot(&w), before);

    let mut w = resume(&save, &w);
    let draw = select(&w, canteen, true);
    assert_eq!(draw.available, 6);
    let at = w.vehicle(1).unwrap().battery_j;
    let report = w.vehicle_tank_action(1, draw, 3).unwrap();
    assert_eq!((report.transferred, report.elapsed), (3, 200));
    assert_eq!(w.vehicle(1).unwrap().battery_j, at - 60);
    assert_eq!((tank(&w).charges, tank(&w).liquid), (237, Some(milk)));
    let stack = w.contents(canteen).unwrap();
    assert_eq!((w.item_id(stack.kind), stack.charges), ("milk", 3));
    assert!(w.food(canteen).unwrap().age_seconds >= milk.rot_seconds);
    assert_eq!(resume(&save, &w).contents(canteen), Some(stack));
}

/// A poisoned draw must survive reload. Purification changes only the
/// bottle, and the clean portion cannot be poured into the remaining raw water.
#[test]
fn tank_water_stays_tainted_when_the_bottle_is_purified() {
    let save = source(
        json!({"typeid":"water","charges":5,"poison":4}),
        json!([{"typeid":"hose"},{"typeid":"bottle_plastic"},{"typeid":"pur_tablets","charges":3}]),
    );
    let legacy = game(&save, false);
    assert!(legacy.vehicle_tank_options(1).is_empty());
    let mut w = game(&save, true);
    let bottle = carried(&w, "bottle_plastic");
    let tablets = carried(&w, "pur_tablets");
    let draw = select(&w, bottle, true);
    assert_eq!(draw.available, 2);
    let report = w.vehicle_tank_action(1, draw, 5).unwrap();
    assert_eq!((report.transferred, report.elapsed), (2, 100));
    let raw = w.contents(bottle).unwrap();
    assert_eq!((raw.charges, raw.poison), (2, 4));
    assert_eq!(tank(&w).charges, 3);
    let mut w = resume(&save, &w);
    let pour = select(&w, bottle, false);
    assert_eq!(w.purify_water(bottle).unwrap().tool, tablets);
    assert_eq!(w.pack_charges(tablets), Some(2));
    let clean = w.contents(bottle).unwrap();
    assert_eq!((clean.id, clean.charges, clean.poison), (raw.id, 2, 0));
    assert_eq!(w.item_id(clean.kind), "water_clean");
    assert_eq!(tank(&w).liquid.unwrap().poison, 4);
    assert!(w.vehicle_tank_options(1).is_empty());
    let before = snapshot(&w);
    assert!(w.vehicle_tank_action(1, pour, 1).is_err());
    assert_eq!(snapshot(&w), before);
    resume(&save, &w);
}

/// An improvised hose can drain sewage. Refill from the same bottle
/// after the last charge clears the old tank type and contamination.
#[test]
fn empty_tank_forgets_the_old_stack_and_reaccepts_sewage() {
    let save = source(
        json!({"typeid":"water_sewage","charges":2,"poison":7}),
        json!([{"typeid":"makeshift_hose"},{"typeid":"canteen"}]),
    );
    let mut w = game(&save, true);
    let bottle = carried(&w, "canteen");
    let draw = select(&w, bottle, true);
    assert_eq!(draw.available, 2);
    assert_eq!(w.vehicle_tank_action(1, draw, 2).unwrap().transferred, 2);
    assert_eq!(
        (tank(&w).charges, &tank(&w).fuel, tank(&w).liquid),
        (0, &None, None)
    );
    assert_eq!(w.contents(bottle).unwrap().poison, 7);
    assert!(w.water_purification(bottle).is_none());
    let mut w = resume(&save, &w);
    let pour = select(&w, bottle, false);
    w.vehicle_tank_action(1, pour, 1).unwrap();
    assert_eq!(tank(&w).fuel.as_deref(), Some("water_sewage"));
    assert_eq!((tank(&w).charges, tank(&w).liquid.unwrap().poison), (1, 7));
    let left = w.contents(bottle).unwrap();
    assert_eq!((left.charges, left.poison), (1, 7));
    resume(&save, &w);
}

/// An empty vessel does not replace a hose. Reject fabricated options
/// without changing the clock, the sealed contents or the tank.
#[test]
fn no_hose_or_wrong_liquid_never_creates_a_transfer() {
    let save = source(
        json!({"typeid":"milk","charges":12,"last_rot_check":START}),
        json!([{"typeid":"canteen"},
            {"typeid":"bottle_plastic","contents":{"items":[{"typeid":"water_clean","charges":1}]}}]),
    );
    let mut w = game(&save, true);
    let canteen = carried(&w, "canteen");
    let water = carried(&w, "bottle_plastic");
    let before = snapshot(&w);
    assert!(w.vehicle_tank_options(1).is_empty());
    for (item, liquid, drain) in [(canteen, "milk", true), (water, "water_clean", false)] {
        let forged = TankOption {
            part: 1,
            item,
            liquid: liquid.into(),
            drain,
            available: 1,
        };
        assert!(w.vehicle_tank_action(1, forged, 1).is_err());
        assert_eq!(snapshot(&w), before);
    }
}

/// Power a tank with only a remote 1 kJ battery. Its first check should
/// be cold, and the switch must shut off as the cable network runs dry.
#[test]
fn native_fridgetank_keeps_its_remote_switch_across_a_draw() {
    let files = records(
        json!({"typeid":"milk","charges":12,"rot":90,"last_rot_check":START-600,"active":true}),
        json!([{"typeid":"hose"},{"typeid":"canteen"}]),
    );
    let cable = |x| {
        json!({"id":"jumper_cable","mount_dx":0,"mount_dy":0,
        "base":{"typeid":"jumper_cable","charges":3,"active":true},
        "target_first_x":x,"target_first_y":-7,"target_first_z":0,
        "target_second_x":x,"target_second_y":-7,"target_second_z":0})
    };
    let mut map: Value = serde_json::from_slice(&fs::read(files.0.join(MAP)).unwrap()).unwrap();
    let cars = map[0]["vehicles"].as_array_mut().unwrap();
    let frame = cars[0]["parts"][0].clone();
    let mut battery = cars[0]["parts"][2].take();
    battery["base"]["contents"]["items"][0]["charges"] = json!(1);
    cars[0]["parts"][2] = cable(-4);
    cars.push(
        json!({"type":"none","posx":8,"posy":5,"faceDir":0,"parts":[frame,battery,cable(-6)]}),
    );
    files.map(&map);
    let save = files.load().unwrap();
    let mut w = game(&save, true);
    assert_eq!(w.vehicle_network_charge_j(1), Some(1000));
    assert_eq!(w.vehicle(1).unwrap().battery_j, 0);
    let cold = w.tank_temperature(1, 1).unwrap();
    assert_eq!(cold.storage, crt_core::FoodStorage::Fridge);
    let draw = select(&w, carried(&w, "canteen"), true);
    w.vehicle_tank_action(1, draw, 3).unwrap();
    assert_eq!(w.vehicle(2).unwrap().battery_j, 940);
    assert_eq!(
        tank(&w).liquid.unwrap().rot_seconds,
        90 + 601 * u64::from(cold.rot_per_hour) / 3600
    );
    let mut w = resume(&save, &w);
    w.advance_time(3200).unwrap();
    assert_eq!(w.vehicle_network_charge_j(1), Some(0));
    assert_eq!(
        w.tank_temperature(1, 1).unwrap().storage,
        crt_core::FoodStorage::Ambient
    );
    resume(&save, &w);
}

/// Contact damage can interrupt a siphon after one turn. Even a fatal
/// hit must leave exactly the first two servings in the destination.
#[test]
fn interrupted_siphon_keeps_only_the_paid_first_turn() {
    use crt_core::{BodyPart, FieldKind};
    let save = source(
        json!({"typeid":"milk","charges":12,"rot":600,"last_rot_check":START}),
        json!([{"typeid":"hose"},{"typeid":"canteen"}]),
    );
    for fatal in [false, true] {
        let mut w = game(&save, true);
        if fatal {
            let torso = w.injuries().unwrap().part(BodyPart::Torso).hp;
            w.injure(BodyPart::Torso, torso - 1).unwrap();
        }
        w.add_field(w.player(), FieldKind::Fire, 2).unwrap();
        let canteen = carried(&w, "canteen");
        let draw = select(&w, canteen, true);
        assert_eq!(draw.available, 6);
        let report = w.vehicle_tank_action(1, draw, 6).unwrap();
        assert!(w.damage_taken() > 0);
        assert_eq!(w.hp() == 0, fatal);
        assert_eq!((report.transferred, report.elapsed), (2, 100));
        assert_eq!(
            (tank(&w).charges, w.contents(canteen).unwrap().charges),
            (10, 2)
        );
        assert_eq!(w.vehicle(1).unwrap().battery_j, 99970);
        if fatal {
            assert!(w.vehicle_tank_options(1).is_empty());
        } else {
            assert_eq!(tank(&resume(&save, &w)).charges, 10);
        }
    }
}

/// A removed tank index must not fall through to a neighboring frame
/// or index a non-existent part when refreshing the vehicle details.
#[test]
fn tank_temperature_requires_a_mounted_fluid_tank() {
    let save = source(
        json!({"typeid":"milk","charges":3,"last_rot_check":START}),
        json!([]),
    );
    let w = game(&save, true);
    assert!(w.tank_temperature(1, 1).is_some());
    for (id, part) in [(0, 1), (2, 1), (1, 0), (1, 2), (1, usize::MAX)] {
        assert!(w.tank_temperature(id, part).is_none());
    }
}

/// BN copies the source poison only into an empty destination. Prime a
/// bottle and a second tank with weaker or unpoisoned water, then top
/// each up from the same strength-four source and check both remainders.
#[test]
fn tank_and_bottle_keep_the_destination_water_poison() {
    for original in [None, Some(0), Some(1)] {
        let files = records(
            json!({"typeid":"water","charges":8,"poison":4}),
            json!([{"typeid":"hose"},{"typeid":"canteen"},{"typeid":"bottle_plastic"}]),
        );
        let mut map: Value = serde_json::from_slice(&fs::read(files.0.join(MAP)).unwrap()).unwrap();
        let cars = map[0]["vehicles"].as_array_mut().unwrap();
        let mut other = cars[0].clone();
        other["posx"] = json!(5);
        other["posy"] = json!(6);
        let base = &mut other["parts"][1]["base"];
        if let Some(poison) = original {
            base["contents"]["items"][0] = json!({"typeid":"water","charges":3,"poison":poison});
        } else {
            base.as_object_mut().unwrap().remove("contents");
        }
        cars.push(other);
        files.map(&map);
        let save = files.load().unwrap();
        let mut w = game(&save, true);
        let canteen = carried(&w, "canteen");
        let bottle = carried(&w, "bottle_plastic");
        let other_option = |w: &World, item, drain| {
            w.vehicle_tank_options(2)
                .into_iter()
                .find(|o| o.item == item && o.drain == drain)
                .unwrap()
        };
        if let Some(poison) = original {
            let prime = other_option(&w, canteen, true);
            w.vehicle_tank_action(2, prime, 1).unwrap();
            assert_eq!(w.contents(canteen).unwrap().poison, poison);
        }
        for item in [canteen, bottle] {
            let draw = select(&w, item, true);
            w.vehicle_tank_action(1, draw, 2).unwrap();
        }
        let expected = original.unwrap_or(4);
        let portion = w.contents(canteen).unwrap();
        assert_eq!(
            (portion.charges, portion.poison),
            (if original.is_some() { 3 } else { 2 }, expected)
        );
        assert_eq!(w.contents(bottle).unwrap().poison, 4);
        assert_eq!((tank(&w).charges, tank(&w).liquid.unwrap().poison), (4, 4));
        let pour = other_option(&w, bottle, false);
        w.vehicle_tank_action(2, pour, 1).unwrap();
        let w = resume(&save, &w);
        let other = &w.vehicle(2).unwrap().parts[1];
        assert_eq!(other.charges, if original.is_some() { 3 } else { 1 });
        assert_eq!(other.liquid.map_or(0, |l| l.poison), expected);
        let left = w.contents(bottle).unwrap();
        assert_eq!((left.charges, left.poison), (1, 4));
        assert_eq!(w.contents(canteen), Some(portion));
    }
}

/// Load the two sealed jugs recorded in BN. Filling and siphoning retain
/// the poison of each nonempty destination and preserve the child ids.
#[test]
fn native_bottled_poison_round_trips_through_a_tank_and_two_jugs() {
    let save = source(
        json!({"typeid":"water","charges":12,"poison":1}),
        json!([{"typeid":"hose"},
            {"typeid":"jug_plastic","contents":{"items":[{"typeid":"water","charges":8,"poison":4}]}},
            {"typeid":"jug_plastic","contents":{"items":[{"typeid":"water","charges":2,"poison":2}]}}]),
    );
    assert!(save.has_bottled_poison());
    let w = game(&save, true);
    let jug = |strength| {
        w.instances()
            .find(|i| {
                w.item_id(i.kind) == "jug_plastic"
                    && w.contents(i.id).is_some_and(|s| s.poison == strength)
            })
            .unwrap()
            .id
    };
    let (first, second) = (jug(4), jug(2));
    let original = w.contents(second).unwrap();
    assert_eq!(w.contents(first).unwrap().charges, 8);
    let mut w = resume(&save, &w);
    let fill = select(&w, first, false);
    assert_eq!(w.vehicle_tank_action(1, fill, 8).unwrap().transferred, 8);
    assert_eq!((tank(&w).charges, tank(&w).liquid.unwrap().poison), (20, 1));
    assert!(w.contents(first).is_none());
    let mut w = resume(&save, &w);
    let drain = select(&w, second, true);
    let report = w.vehicle_tank_action(1, drain, 3).unwrap();
    assert_eq!((report.elapsed, report.transferred), (200, 3));
    let mut w = resume(&save, &w);
    assert_eq!((tank(&w).charges, tank(&w).liquid.unwrap().poison), (17, 1));
    assert_eq!(
        w.contents(second),
        Some(crt_core::LiquidStack {
            charges: 5,
            ..original
        })
    );
    let drain = select(&w, first, true);
    w.vehicle_tank_action(1, drain, 2).unwrap();
    assert_eq!(resume(&save, &w).contents(first).unwrap().poison, 1);
}

/// A negative strength, which BN never writes, and water that is marked as
/// inedible stay refused. Tainted drinks are covered by native_taint.rs.
#[test]
fn native_bottled_poison_rejects_unrepresentable_or_disguised_hazards() {
    for (kind, strength, tag) in [
        ("water", -1, ""),
        ("water_sewage", 1, "INEDIBLE"),
        ("water", 1, "NO_INGEST"),
    ] {
        let tags = if tag.is_empty() { vec![] } else { vec![tag] };
        let files = records(
            json!({"typeid":"water","charges":4}),
            json!([{"typeid":"jug_plastic","contents":{"items":[
                {"typeid":kind,"charges":1,"poison":strength,"item_tags":tags}
            ]}}]),
        );
        assert!(files.load().is_err(), "{kind} {strength} {tag}");
    }
}

/// The original bottle cannot be cleaned or made more poisonous by
/// editing only its first checkpoint. Loading is transactional.
#[test]
fn native_bottled_poison_is_validated_before_play_and_requires_water_rules() {
    use crt_core::Outcome;
    let save = source(
        json!({"typeid":"water","charges":2}),
        json!([{"typeid":"jug_plastic","contents":{"items":[
            {"typeid":"water","charges":4,"poison":2}
        ]}}]),
    );
    let old = game(&save, false);
    assert_eq!(
        old.consume_preview(carried(&old, "jug_plastic")),
        Outcome::Blocked
    );
    assert!(old.snapshot().is_err());
    let mut w = game(&save, true);
    let before = snapshot(&w);
    for strength in [None, Some(1), Some(4), Some(5)] {
        let mut changed: Value = serde_json::from_slice(&before).unwrap();
        let record = changed["inventory"]["carried"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .map(|r| &mut r["object"])
            .find(|item| item.get("water_poison").is_some())
            .unwrap();
        if let Some(strength) = strength {
            record["water_poison"] = json!(strength);
        } else {
            record.as_object_mut().unwrap().remove("water_poison");
        }
        assert!(w
            .restore_snapshot(
                &serde_json::from_value(changed).unwrap(),
                |_| unreachable!()
            )
            .is_err());
        assert_eq!(snapshot(&w), before);
    }
}

/// Either end of a transfer can hold native poison. Without water rules,
/// reject both directions while keeping unrelated clean vessels accessible.
#[test]
fn native_tank_transfers_require_water_rules_for_either_contaminated_end() {
    for (tank_poison, jug_poison) in [(0, 2), (4, 0)] {
        let save = source(
            json!({"typeid":"water","charges":2,"poison":tank_poison}),
            json!([{"typeid":"hose"},{"typeid":"bottle_plastic"},
            {"typeid":"jug_plastic","contents":{"items":[
                {"typeid":"water","charges":4,"poison":jug_poison}
            ]}}]),
        );
        let enabled = game(&save, true);
        let mut disabled = game(&save, false);
        let jug = carried(&disabled, "jug_plastic");
        let bottle = carried(&disabled, "bottle_plastic");
        let original = disabled.contents(jug);
        let initial = tank(&disabled).clone();
        let options = disabled.vehicle_tank_options(1);
        assert_eq!(
            options.iter().any(|o| o.item == bottle && o.drain),
            tank_poison == 0
        );
        assert!(options.iter().all(|o| o.item != jug));
        for drain in [false, true] {
            let choice = select(&enabled, jug, drain);
            assert!(disabled.vehicle_tank_action(1, choice, 4).is_err());
            assert_eq!(disabled.contents(jug), original);
            assert_eq!(tank(&disabled), &initial);
            assert_eq!(disabled.elapsed_moves(), 0);
        }
    }
}

/// What: the hose fills a bucket on the ground, and the bucket in the bag is
/// not offered.
/// Why: BN `veh_interact::do_siphon` passes the vessels within one step, and
/// an open one takes liquid only in the hand or off the body.
/// How: carry one bucket, set another one down and list the vessels. Siphon
/// two portions and load the save.
#[test]
fn a_tank_is_siphoned_into_a_bucket_on_the_ground() {
    let save = source(
        json!({"typeid":"milk","charges":100,"rot":0,"last_rot_check":START,"active":true}),
        json!([{"typeid":"hose"},{"typeid":"bucket"}]),
    );
    let fresh = || {
        let mut w = game(&save, true);
        w.enable_wave(crt_core::Wave::CURRENT).unwrap();
        w
    };
    let mut w = fresh();
    let stowed = carried(&w, "bucket");
    let at = w.player().neighbor(crt_core::Direction::North).unwrap();
    let bucket = w.place_single_by_id(at, "bucket").unwrap();
    let options = w.vehicle_tank_options(1);
    assert!(options.iter().all(|o| o.item != stowed));
    let draw = select(&w, bucket, true);
    assert_eq!(w.vehicle_tank_action(1, draw, 2).unwrap().transferred, 2);
    let stack = w.contents(bucket).unwrap();
    assert_eq!((w.item_id(stack.kind), stack.charges), ("milk", 2));
    let mut next = fresh();
    let bytes = snapshot(&w);
    next.restore_snapshot(&serde_json::from_slice(&bytes).unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(snapshot(&next), bytes);
    assert_eq!(next.contents(bucket), Some(stack));
}
