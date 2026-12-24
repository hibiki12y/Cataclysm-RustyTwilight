//! What a vehicle feature can add beside the chassis, seen from outside:
//! older vehicles keep their bytes, further BN fields change no rule, and one
//! function breaks parts for every cause.
use crt_core::{
    vehicles::{BrokenPart, VehicleAction::*, VehicleCatalog, VehicleReport},
    Calendar, Catalog, DamageType,
    Direction::East,
    MapSpec, Point, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

/// A small made-up truck, so that no edit of the BN data changes a result.
fn cars() -> Value {
    json!([
        {"type":"vehicle_part","id":"frame","item":"plate","location":"structure","symbol":"+",
            "durability":100,"flags":["MOUNTABLE","INITIAL_PART"]},
        {"type":"vehicle_part","id":"wheel","item":"tire","symbol":"0","durability":60,
            "damage_reduction":{"all":10,"cut":15},"flags":["WHEEL","STEERABLE"]},
        {"type":"vehicle_part","id":"bench","item":"plate","symbol":"#","durability":50,
            "flags":["SEAT","BOARDABLE","CONTROLS"]},
        {"type":"vehicle_part","id":"motor","item":"plate","symbol":"*","durability":80,
            "power":50,"energy_consumption":40,"fuel_type":"battery","flags":["ENGINE"]},
        {"type":"vehicle_part","id":"cell","item":"pack","symbol":"O","durability":40,"flags":[]},
        {"type":"vehicle_part","id":"lamp","item":"plate","symbol":"*","durability":5,
            "epower":-10,"flags":["CONE_LIGHT"]},
        {"type":"vehicle_part","id":"armor","item":"plate","location":"armor","symbol":")","durability":90,
            "damage_reduction":{"bash":20,"physical":25,"all":5},"flags":["ARMOR"]},
        {"type":"vehicle_part","id":"rack","item":"plate","location":"on_roof","symbol":"-",
            "durability":30,"flags":[]},
        {"type":"vehicle_part","id":"tank","item":"can","symbol":"O","durability":40,"flags":["FLUIDTANK"]},
        {"type":"vehicle","id":"truck","name":"truck","parts":[
            {"x":0,"y":0,"parts":["frame","bench","cell"]},
            {"x":0,"y":1,"parts":["frame","motor","wheel"]},
            {"x":1,"y":0,"parts":["frame","wheel","lamp"]},
            {"x":1,"y":1,"parts":["frame","wheel","armor","rack"]},
            {"x":-1,"y":0,"parts":["frame","wheel",{"part":"tank","fuel":"oil"}]}]}
    ])
}

fn catalog(cars: &Value) -> VehicleCatalog {
    VehicleCatalog::from_json(&cars.to_string()).unwrap()
}

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let things = json!([
            {"type":"terrain","id":"t_road","name":"road","symbol":".","move_cost":2,"flags":["TRANSPARENT","FLAT"]},
            {"type":"terrain","id":"t_wall","name":"wall","symbol":"#","move_cost":0,"flags":["WALL"]},
            {"type":"GENERIC","id":"plate","name":"plate","volume":"1 L","weight":"10 kg"},
            {"type":"GENERIC","id":"tire","name":"tire","volume":"1 L","weight":"5 kg"},
            {"type":"AMMO","id":"oil","name":"oil","phase":"liquid","volume":"250 ml","weight":"200 g",
                "count":250,"stack_size":250,"ammo_type":"oil"},
            {"type":"CONTAINER","id":"can","name":"can","volume":"10 L","weight":"1 kg","contains":"10 L",
                "seals":true,"watertight":true},
            {"type":"MAGAZINE","id":"accu","name":"accu","volume":"1 L","weight":"5 kg",
                "ammo_type":"battery","capacity":500,"flags":["RECHARGE"]},
            {"type":"BATTERY","id":"pack","name":"pack","volume":"1 L","weight":"5 kg","max_capacity":500}
        ]);
        Catalog::from_json(&things.to_string()).unwrap()
    })
}

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

/// The driver stands beside the bench; a wall is three squares ahead.
fn yard(cars: &VehicleCatalog) -> World<'static> {
    let mut rows = vec![".".repeat(20); 20];
    rows[10].replace_range(16..17, "#");
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":rows,"fill_ter":"t_road","terrain":{"#":"t_wall"}}))
            .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), p(10, 9)).unwrap();
    w.enable_vehicles(cars, Calendar::default()).unwrap();
    w
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// The fleet of [`parked`] as a build of 0.208.0 saved it, byte for byte.
const PARKED: &str = concat!(
    r#"{"boarded":null,"populated":[],"rules":6389001686361627763,"vehicles":[{"battery_j":0,"#,
    r#""cargo":[],"engine_on":false,"facing":"east","id":1,"lights_on":false,"#,
    r#""origin":{"x":10,"y":10},"parts":["#,
    r#"{"charges":0,"fuel":null,"hp":100,"offset":[0,0],"part":"frame"},"#,
    r#"{"charges":0,"fuel":null,"hp":50,"offset":[0,0],"part":"bench"},"#,
    r#"{"charges":0,"fuel":null,"hp":40,"offset":[0,0],"part":"cell"},"#,
    r#"{"charges":0,"fuel":null,"hp":100,"offset":[0,1],"part":"frame"},"#,
    r#"{"charges":0,"fuel":null,"hp":80,"offset":[0,1],"part":"motor"},"#,
    r#"{"charges":0,"fuel":null,"hp":60,"offset":[0,1],"part":"wheel"},"#,
    r#"{"charges":0,"fuel":null,"hp":100,"offset":[1,0],"part":"frame"},"#,
    r#"{"charges":0,"fuel":null,"hp":60,"offset":[1,0],"part":"wheel"},"#,
    r#"{"charges":0,"fuel":null,"hp":5,"offset":[1,0],"part":"lamp"},"#,
    r#"{"charges":0,"fuel":null,"hp":100,"offset":[1,1],"part":"frame"},"#,
    r#"{"charges":0,"fuel":null,"hp":60,"offset":[1,1],"part":"wheel"},"#,
    r#"{"charges":0,"fuel":null,"hp":90,"offset":[1,1],"part":"armor"},"#,
    r#"{"charges":0,"fuel":null,"hp":30,"offset":[1,1],"part":"rack"},"#,
    r#"{"charges":0,"fuel":null,"hp":100,"offset":[-1,0],"part":"frame"},"#,
    r#"{"charges":0,"fuel":null,"hp":60,"offset":[-1,0],"part":"wheel"},"#,
    r#"{"charges":4000,"fuel":"oil","hp":40,"offset":[-1,0],"part":"tank"}"#,
    r#"],"prototype":"truck","speed":0,"zone":"valley"}]}"#
);
const LAMP: usize = 8;
const WHEEL: usize = 10;
const ARMOR: usize = 11;
const RACK: usize = 12;
const TANK: usize = 15;

fn parked(cars: &Value) -> World<'static> {
    let mut w = yard(&catalog(cars));
    w.spawn_vehicle("truck", p(10, 10), East, 50).unwrap();
    w
}

/// The same truck with a working battery and engine, and somebody in it.
fn charged() -> Value {
    let mut cars = cars();
    let cell = &mut cars.as_array_mut().unwrap()[4];
    assert_eq!(cell["id"], "cell");
    cell["item"] = json!("accu");
    cars
}

fn reload(cars: &Value, saved: &Value) -> World<'static> {
    let mut w = yard(&catalog(cars));
    let saved = serde_json::from_value(saved.clone()).unwrap();
    w.restore_snapshot(&saved, |_| unreachable!()).unwrap();
    w
}

fn hp(w: &World<'_>, part: usize) -> u16 {
    w.vehicle(1).unwrap().parts[part].hp
}

/// The constant above comes from the build before the systems. A vehicle
/// without any must still be written like that, with the same rules number,
/// and must load from it. A new wave alone changes nothing either, except that
/// the cover rules read the armor of parts, so their rules number differs.
#[test]
fn a_vehicle_without_systems_keeps_its_bytes() {
    let mut w = parked(&cars());
    let saved = save(&w);
    assert_eq!(saved["vehicles"].to_string(), PARKED);
    let mut older = saved.clone();
    older["vehicles"] = serde_json::from_str(PARKED).unwrap();
    assert_eq!(save(&reload(&cars(), &older)), saved);

    for wave in [Wave::of_release("0.209.0").unwrap(), Wave::CURRENT] {
        let mut newer = World::new(w.map().clone(), p(10, 9)).unwrap();
        newer.enable_wave(wave).unwrap();
        newer
            .enable_vehicles(&catalog(&cars()), Calendar::default())
            .unwrap();
        newer.spawn_vehicle("truck", p(10, 10), East, 50).unwrap();
        let mut vehicles = save(&newer)["vehicles"].clone();
        if wave == Wave::CURRENT {
            assert_ne!(vehicles["rules"], saved["vehicles"]["rules"]);
            vehicles["rules"] = saved["vehicles"]["rules"].clone();
        }
        assert_eq!(vehicles.to_string(), PARKED);
    }
    // Nothing is broken yet, so nothing is reported.
    let report = serde_json::to_value(w.vehicle_action(1, Board).unwrap()).unwrap();
    assert!(report.get("broken").is_none());
}

/// Fields that no rule reads can now be asked for, after inheritance and
/// scaling. They change neither the rules number nor an older save.
#[test]
fn further_fields_of_bn_do_not_touch_the_rules() {
    let mut more = cars();
    let rows = more.as_array_mut().unwrap();
    rows[3]["noise_factor"] = json!(15);
    rows[3]["workbench"] = json!({"multiplier": 1.5, "mass": "500 kg"});
    let mut child = json!({"type":"vehicle_part","id":"loud","copy-from":"motor",
        "proportional":{"noise_factor":2.5,"power":3},"rotor_diameter":4});
    rows[9]["items"] = json!([{"x":0,"y":0,"chance":30,"items":"plate"}]);
    rows[9]["parts"][0]["parts"][1] = json!({"part":"bench","ammo":70});

    let w = parked(&more);
    assert_eq!(save(&w)["vehicles"].to_string(), PARKED);
    let mut older = save(&w);
    older["vehicles"] = serde_json::from_str(PARKED).unwrap();
    reload(&more, &older);

    more.as_array_mut().unwrap().insert(4, child.take());
    let cars = catalog(&more);
    let (motor, loud) = (&cars.parts()["motor"], &cars.parts()["loud"]);
    assert_eq!(motor.extra.get("noise_factor").unwrap(), Some(15));
    assert_eq!(motor.extra.get::<i32>("rotor_diameter").unwrap(), None);
    assert_eq!(loud.extra.get("noise_factor").unwrap(), Some(37));
    assert_eq!(loud.extra.get("rotor_diameter").unwrap(), Some(4));
    let bench: Value = loud.extra.get("workbench").unwrap().unwrap();
    assert_eq!(bench["mass"], "500 kg");
    // An older rule reads the power of this row without its multiplier.
    assert_eq!(loud.power, motor.power);
    // What an older rule reads is not offered a second time.
    assert_eq!(motor.extra.get::<Value>("power").unwrap(), None);
    assert!(motor.extra.get::<String>("noise_factor").is_err());
    let truck = &cars.prototypes()["truck"];
    let loot: Value = truck.extra.get("items").unwrap().unwrap();
    assert_eq!(loot[0]["chance"], 30);
    assert_eq!(truck.parts[1].extra.get("ammo").unwrap(), Some(70));
    assert_eq!(truck.parts[0].extra.get::<u8>("ammo").unwrap(), None);
}

/// The fields that the next packages need are in the real data and have the
/// type that BN gives them.
#[test]
fn real_parts_and_models_offer_their_further_fields() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let cars = VehicleCatalog::load(&root).unwrap();
    let parts = cars.parts().values();
    let count = |name: &str| {
        let with = parts.clone().filter(|d| {
            let value: Option<Value> = d.extra.get(name).unwrap();
            value.is_some()
        });
        with.count()
    };
    for name in [
        "breaks_into",
        "comfort",
        "fuel_type",
        "noise_factor",
        "propeller_diameter",
        "qualities",
        "transform_terrain",
        "wheel_type",
        "workbench",
    ] {
        assert_eq!(count(name) > 0, name != "fuel_type", "{name}");
    }
    let areas = parts.filter_map(|d| d.extra.get::<u32>("contact_area").unwrap());
    assert!(areas.count() > 20);
    let stocked = cars.prototypes().values().filter(|model| {
        let items: Option<Vec<Value>> = model.extra.get("items").unwrap();
        items.is_some()
    });
    assert!(stocked.count() > 100);
}

/// One function for every blow from outside: a weak one does nothing, armor
/// takes its share first, the roof stands above it, and each kind of damage
/// meets the resistance that BN gives it.
#[test]
fn a_blow_meets_the_armor_and_the_part() {
    let hit = |part, kind, amount| {
        let mut w = parked(&cars());
        let broken = w.damage_vehicle_part(1, part, kind, amount).unwrap();
        assert!(broken.is_empty());
        (hp(&w, part), hp(&w, ARMOR))
    };
    // Below a tenth of the durability, also after the armor, nothing happens.
    assert_eq!(hit(WHEEL, DamageType::Cut, 5), (60, 90));
    assert_eq!(hit(WHEEL, DamageType::Cut, 30), (60, 85));
    // Physical damage: 25 by the armor, 15 by the wheel.
    assert_eq!(hit(WHEEL, DamageType::Cut, 50), (50, 65));
    // "all" is left for heat: 5 by the armor, 10 by the wheel.
    assert_eq!(hit(WHEEL, DamageType::Heat, 50), (25, 45));
    assert_eq!(hit(WHEEL, DamageType::Bash, 50), (40, 60));
    assert_eq!(hit(WHEEL, DamageType::True, 3), (57, 87));
    // The rack lies on the roof.
    assert_eq!(hit(RACK, DamageType::Heat, 20), (10, 75));
    // BN hits an armored part twice when the blow aims at the armor itself.
    assert_eq!(hit(ARMOR, DamageType::Heat, 20), (65, 65));
}

/// A part breaks once, with what it held, however often it is hit later. The
/// lamp goes out, the engine stops, and the save of it opens again.
#[test]
fn a_broken_part_is_reported_once_and_stops_working() {
    let cars = charged();
    let mut w = parked(&cars);
    for action in [Board, Start, ToggleLights] {
        w.vehicle_action(1, action).unwrap();
    }
    let broken = w.damage_vehicle_part(1, TANK, DamageType::True, 900);
    let expected = BrokenPart {
        vehicle: 1,
        part: TANK,
        zone: "valley".into(),
        position: p(9, 10),
        damage: DamageType::True,
        fuel: Some("oil".into()),
        charges: 4000,
        liquid: None,
    };
    assert_eq!(broken.unwrap(), [expected]);
    let tank = &w.vehicle(1).unwrap().parts[TANK];
    assert_eq!((tank.hp, tank.charges), (0, 0));
    assert_eq!(tank.fuel.as_deref(), Some("oil"));
    for _ in 0..2 {
        let again = w.damage_vehicle_part(1, TANK, DamageType::Bash, 900);
        assert!(again.unwrap().is_empty());
    }

    let v = w.vehicle(1).unwrap();
    assert!(v.lights_on && v.engine_on);
    let broken = w.damage_vehicle_part(1, LAMP, DamageType::Bullet, 40);
    assert_eq!(broken.unwrap()[0].fuel, None);
    let v = w.vehicle(1).unwrap();
    assert!(!v.lights_on && v.engine_on);
    let broken = w.damage_vehicle_part(1, 4, DamageType::Bash, 200);
    assert_eq!(broken.unwrap().len(), 1);
    assert!(!w.vehicle(1).unwrap().engine_on);
    let battery = w.damage_vehicle_part(1, 2, DamageType::Electric, 200);
    assert_eq!(battery.unwrap().len(), 1);
    assert_eq!(w.vehicle(1).unwrap().battery_j, 0);
    let saved = save(&w);
    assert!(!saved.to_string().contains("systems"));
    assert_eq!(save(&reload(&cars, &saved)), saved);

    for (vehicle, part) in [(2, 0), (0, 0), (1, 16)] {
        let wrong = w.damage_vehicle_part(vehicle, part, DamageType::Bash, 9);
        assert!(wrong.is_err());
    }
    assert_eq!(save(&w), saved);
}

/// Run into the wall in the third square, once straight on and once with a
/// save before the crash. The blow is what an older campaign had: the same
/// for all parts of the front mount, without any resistance. The report names
/// the parts that broke, and driving on names none of them again.
#[test]
fn a_crash_breaks_parts_by_the_same_rules_as_before() {
    let cars = charged();
    let mut w = parked(&cars);
    for action in [Board, Start] {
        w.vehicle_action(1, action).unwrap();
    }
    let go = |w: &mut World<'_>| -> VehicleReport {
        let straight = Drive {
            steer: 0,
            throttle: 1,
        };
        w.vehicle_action(1, straight).unwrap()
    };
    let first = go(&mut w);
    assert_eq!((first.moved, first.broken.len()), (1, 0));
    let mut resumed = reload(&cars, &save(&w));
    let before = w.vehicle(1).unwrap().parts.clone();
    let mut crash = go(&mut w);
    assert_eq!(go(&mut resumed), crash);
    while !crash.collision {
        crash = go(&mut w);
        assert_eq!(go(&mut resumed), crash);
    }
    assert_eq!(save(&resumed), save(&w));
    let speed: u16 = 3;
    let after = &w.vehicle(1).unwrap().parts;
    let mut broken = vec![];
    for (i, (old, new)) in before.iter().zip(after).enumerate() {
        let loss = if i32::from(old.offset[0]) == 1 && old.offset[1] == 0 {
            speed * speed * 10
        } else {
            0
        };
        assert_eq!(new.hp, old.hp.saturating_sub(loss), "part {i}");
        if new.hp == 0 {
            broken.push(i);
        }
    }
    assert_eq!(broken, [7, LAMP]);
    let named: Vec<_> = crash.broken.iter().map(|b| b.part).collect();
    assert_eq!(named, broken);
    let kinds = crash.broken.iter().map(|b| b.damage);
    assert!(kinds.eq([DamageType::Bash, DamageType::Bash]));
}
