//! `veh-workshop`: jacks for `NEEDS_JACKING` parts and BN's `unfold_vehicle`
//! items.
use crt_core::{
    vehicles::{VehicleAction, VehicleWork},
    Action, Calendar, Catalog, DamageType,
    Direction::{self, East, South, West},
    MapSpec, Point, Survivor, Wave, World,
};
use serde_json::json;
use std::{collections::BTreeMap, path::Path, sync::OnceLock};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn floor() -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows": vec![".".repeat(32); 32], "fill_ter": "t_pavement"}))
            .unwrap();
    World::new(spec.build(data()).unwrap(), p(9, 9)).unwrap()
}

fn yard(wave: Wave) -> World<'static> {
    let mut w = floor();
    w.enable_wave(wave).unwrap();
    w.enable_vehicles(data().vehicle_catalog().unwrap(), Calendar::default())
        .unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_vehicle_assembly().unwrap();
    w
}

fn old() -> World<'static> {
    yard(Wave::of_release("0.209.0").unwrap())
}

fn new() -> World<'static> {
    yard(Wave::CURRENT)
}

fn bytes(w: &World<'_>) -> Vec<u8> {
    serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
}

fn resume(mut fresh: World<'static>, w: &World<'_>) -> World<'static> {
    fresh
        .restore_snapshot(&serde_json::from_slice(&bytes(w)).unwrap(), |_| Ok(floor()))
        .unwrap();
    assert_eq!(bytes(w), bytes(&fresh));
    fresh
}

fn beside(w: &World<'_>, side: Direction) -> Point {
    w.player().neighbor(side).unwrap()
}

fn drop_item(w: &mut World<'_>, id: &str) -> u64 {
    let at = beside(w, West);
    w.place_single_by_id(at, id).unwrap()
}

/// Put an item into the survivor's hands or a worn bag.
fn carry(w: &mut World<'_>, id: &str) -> u64 {
    let bag = drop_item(w, "duffelbag");
    let _ = w.apply(Action::Pickup(bag));
    if !w.instance(bag).unwrap().equipped {
        let _ = w.apply(Action::ToggleInstance(bag));
    }
    let item = drop_item(w, id);
    let _ = w.apply(Action::Pickup(item));
    assert!(w.instance(item).unwrap().position.is_none(), "carry {id}");
    item
}

fn mechanic() -> BTreeMap<String, u8> {
    BTreeMap::from([("mechanics".to_owned(), 10)])
}

/// A car with one of its wheels beside the survivor, and that wheel.
fn parked_car(w: &mut World<'_>) -> (u32, usize) {
    let parts = data().vehicle_catalog().unwrap().parts();
    for (x, y) in (5..20).flat_map(|x| (5..20).map(move |y| (x, y))) {
        let mut next = w.clone();
        let Ok(car) = next.spawn_vehicle("car", p(x, y), East, 0) else {
            continue;
        };
        let v = next.vehicle(car).unwrap();
        let found = v.parts.iter().position(|part| {
            let at = v.position(part.offset).unwrap();
            let flags = &parts[&part.part].flags;
            flags.contains("NEEDS_JACKING") && flags.contains("WHEEL") && next.can_access_items(at)
        });
        if let Some(wheel) = found {
            *w = next;
            return (car, wheel);
        }
    }
    panic!("no place for a car");
}

/// What: a car wheel comes off and goes on only with a jack that can lift the
/// car, and the preview names the missing level. Why: acceptance 1 (BN
/// `NEEDS_JACKING`). How: try with a wrench only, then add a jack; an older
/// campaign removes the same wheel without one.
#[test]
fn a_wheel_of_a_car_needs_a_jack() {
    let recipes = data().recipe_catalog().unwrap();
    let mut w = new();
    let (car, index) = parked_car(&mut w);
    let part = w.vehicle(car).unwrap().parts[index].clone();
    drop_item(&mut w, "wrench");
    let remove = VehicleWork::Remove(index);
    let need = w.vehicle_jacking(car, &remove).unwrap();
    assert!(need.level > 1 && !need.jack && !need.met(), "{need:?}");
    let before = bytes(&w);
    let refused = w.vehicle_work(car, remove.clone(), recipes, &mechanic());
    assert!(refused.unwrap_err().to_string().contains("jack"));
    assert_eq!(bytes(&w), before);

    drop_item(&mut w, "jack");
    assert!(w.vehicle_jacking(car, &remove).unwrap().met());
    let mut w = resume(new(), &w);
    w.vehicle_work(car, remove.clone(), recipes, &mechanic())
        .unwrap();
    let back = VehicleWork::Install {
        part: part.part.clone(),
        offset: part.offset,
    };
    assert!(w.vehicle_jacking(car, &back).unwrap().met());
    w.vehicle_work(car, back, recipes, &mechanic()).unwrap();
    resume(new(), &w);

    let mut o = old();
    let (car, _) = parked_car(&mut o);
    drop_item(&mut o, "wrench");
    assert_eq!(o.vehicle_jacking(car, &remove), None);
    o.vehicle_work(car, remove, recipes, &mechanic()).unwrap();
}

/// What: each of BN's seven `unfold_vehicle` items builds its vehicle, takes
/// its time, fills the battery only where the data says so and asks for its
/// tools. Why: acceptance 2. How: unfold every item beside the survivor.
#[test]
fn every_unfold_item_builds_its_vehicle() {
    let cases = [
        ("folding_bicycle", "bicycle", 500, false),
        ("folding_skateboard", "skateboard", 0, false),
        ("folding_wagon", "folding_wagon", 100, false),
        ("sea_scooter", "sea_scooter", 0, false),
        ("inflatable_boat", "inflatable_boat", 15_000, false),
        ("delivery_drone_item", "delivery_drone", 0, true),
        ("combat_drone_item", "combat_drone", 0, true),
    ];
    for (item, vehicle, moves, full) in cases {
        let mut w = new();
        let id = drop_item(&mut w, item);
        assert!(w.unfolds_vehicle(id), "{item}");
        let at = p(10, 10);
        if item == "inflatable_boat" {
            let before = bytes(&w);
            let refused = w.unfold_item(id, at).unwrap_err().to_string();
            assert!(refused.contains("hand_pump"), "{refused}");
            assert_eq!(bytes(&w), before);
            carry(&mut w, "hand_pump");
        }
        let (car, report) = w
            .unfold_item(id, at)
            .unwrap_or_else(|e| panic!("{item} {e}"));
        assert_eq!(report.elapsed, moves, "{item}");
        assert!(w.instance(id).is_none(), "{item}");
        let v = w.vehicle(car).unwrap();
        assert_eq!(v.prototype, vehicle);
        assert_eq!(v.battery_j > 0, full, "{item}");
        resume(new(), &w);
    }
}

/// What: a vehicle folded back into its item keeps damage and charge, and its
/// cargo lands on the ground as in BN `fold_up`. Why: acceptance 3. How: damage
/// and load a folding bicycle, fold, save, unfold; fold a used drone too.
#[test]
fn refolding_keeps_damage_charge_and_cargo() {
    let mut w = new();
    let item = drop_item(&mut w, "folding_bicycle");
    let at = p(10, 10);
    let (bike, _) = w.unfold_item(item, at).unwrap();
    w.damage_vehicle_part(bike, 0, DamageType::Bash, 30)
        .unwrap();
    let bottle = drop_item(&mut w, "bottle_plastic");
    w.vehicle_action(bike, VehicleAction::Store(bottle))
        .unwrap();
    let parts = w.vehicle(bike).unwrap().parts.clone();
    let packed = w.fold_vehicle(bike).unwrap().produced[0];
    let pack = w.instance(packed).unwrap();
    assert_eq!(w.item_id(pack.kind), "folding_bicycle");
    assert_eq!(w.instance(bottle).unwrap().position, Some(w.player()));
    assert!(w.vehicle(bike).unwrap().cargo.is_empty());
    let mut w = resume(new(), &w);
    w.unfold_item(packed, at).unwrap();
    assert_eq!(w.vehicle(bike).unwrap().parts, parts);
    assert_eq!(w.vehicles().count(), 1);
    resume(new(), &w);

    let mut w = new();
    let item = drop_item(&mut w, "delivery_drone_item");
    let (drone, _) = w.unfold_item(item, at).unwrap();
    let full = w.vehicle(drone).unwrap().battery_j;
    let cell = carry(&mut w, "medium_battery_cell");
    w.vehicle_action(
        drone,
        VehicleAction::Charge {
            item: cell,
            amount: 10,
        },
    )
    .unwrap();
    let used = w.vehicle(drone).unwrap().battery_j;
    assert!(used < full);
    let packed = w.fold_vehicle(drone).unwrap().produced[0];
    let mut w = resume(new(), &w);
    w.unfold_vehicle(drone, at).unwrap();
    assert!(w.instance(packed).is_none());
    assert_eq!(w.vehicle(drone).unwrap().battery_j, used);
}

/// What: without room the item and the clock stay as they were. Why:
/// acceptance 4. How: unfold onto a square that another vehicle holds, with a
/// new item and with a folded one.
#[test]
fn no_room_keeps_the_item_and_the_time() {
    let mut w = new();
    let at = p(10, 10);
    w.spawn_vehicle("skateboard", at, East, 0).unwrap();
    let item = drop_item(&mut w, "folding_bicycle");
    let before = bytes(&w);
    assert!(w.unfold_item(item, at).is_err());
    assert_eq!(bytes(&w), before);

    let free = p(10, 8);
    let (bike, _) = w.unfold_item(item, free).unwrap();
    let packed = w.fold_vehicle(bike).unwrap().produced[0];
    let before = bytes(&w);
    assert!(w.unfold_item(packed, at).is_err());
    assert_eq!(bytes(&w), before);
}

/// What: an older campaign has no unfold action. Why: released saves must
/// replay unchanged. How: the same item, gate closed.
#[test]
fn older_campaigns_do_not_unfold() {
    let mut w = old();
    let item = drop_item(&mut w, "folding_bicycle");
    assert!(!w.unfolds_vehicle(item));
    let before = bytes(&w);
    assert!(w.unfold_item(item, p(10, 10)).is_err());
    assert_eq!(bytes(&w), before);
}
