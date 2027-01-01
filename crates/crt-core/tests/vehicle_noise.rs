//! Engine noise, exhaust smoke, idle fuel, backfires, horns, the beeper and
//! the loudspeakers of a vehicle. The numbers come from BN
//! `vehicle::noise_and_smoke`, `idle`, `honk_horn`, `beeper_sound`,
//! `play_music` and `play_chimes`.
use crt_core::{
    vehicles::{Ready, Speaker, VehicleAction, VehicleAction::*, VehicleCatalog, VehicleWork},
    Calendar, Catalog,
    Direction::East,
    FieldKind, MapSpec, Point, Wave, World,
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, sync::OnceLock};

const SEED: u64 = 7;
/// Joules of one charge of gasoline in the made-up data.
const GAS: u128 = 34_200;

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn part(id: &str, more: Value) -> Value {
    let mut row = json!({"type":"vehicle_part","id":id,"item":"plate","symbol":"*",
        "durability":100,"flags":[]});
    for (key, value) in more.as_object().unwrap() {
        row[key] = value.clone();
    }
    row
}

fn engine(id: &str, watts: u64) -> Value {
    part(
        id,
        json!({"power":watts,"energy_consumption":497_500,"fuel_type":"gasoline",
            "noise_factor":15,"backfire_threshold":0.25,"damaged_power_factor":0.25,
            "flags":["ENGINE","E_COMBUSTION","E_ALTERNATOR"]}),
    )
}

/// A truck with the given engine and further parts on chosen mounts. The
/// engine sits at (0, 1), the driver at the origin, the tank behind.
fn cars(motor: &str, extra: &[(i16, i16, &str)]) -> VehicleCatalog {
    let mut rows = vec![
        json!({"type":"AMMO","id":"gasoline","fuel":{"energy":34.2}}),
        part(
            "frame",
            json!({"location":"structure","flags":["MOUNTABLE","INITIAL_PART"]}),
        ),
        part(
            "wheel",
            json!({"item":"tire","flags":["WHEEL","STEERABLE"]}),
        ),
        part("bench", json!({"flags":["SEAT","BOARDABLE","CONTROLS"]})),
        part("cell", json!({"item":"accu"})),
        part("tank", json!({"item":"can","flags":["FLUIDTANK"]})),
        engine("v6", 149_200),
        engine("giant", 1_000_000),
        part(
            "coil",
            json!({"power":149_200,"energy_consumption":1000,"fuel_type":"battery",
                "noise_factor":5,"flags":["ENGINE","E_ALTERNATOR"]}),
        ),
        part("muffler", json!({"bonus":40,"flags":["MUFFLER"]})),
        part(
            "dynamo",
            json!({"power":-2238,"epower":1320,"flags":["ALTERNATOR"]}),
        ),
        part(
            "turbine",
            json!({"power":-100_000,"flags":["EXTRA_DRAG","WIND_TURBINE"]}),
        ),
        part("panel", json!({"flags":["CTRL_ELECTRONIC"]})),
        part(
            "lead",
            json!({"item":"lead","flags":["POWER_TRANSFER"],
                "requirements":{"removal":{}}}),
        ),
        part("horn_car", json!({"bonus":110,"flags":["HORN"]})),
        part("horn_bicycle", json!({"bonus":55,"flags":["HORN"]})),
        part("beeper", json!({"bonus":40,"flags":["BEEPER","ODDTURN"]})),
        part(
            "stereo",
            json!({"epower":-50,"flags":["STEREO","ENABLED_DRAINS_EPOWER"],
                "requirements":{"install":{}}}),
        ),
        part(
            "chimes",
            json!({"epower":-50,"flags":["CHIMES","ENABLED_DRAINS_EPOWER"]}),
        ),
    ];
    let mut mounts: Vec<(i16, i16, Vec<Value>)> = vec![
        (0, 0, vec![json!("frame"), json!("bench"), json!("cell")]),
        (1, 0, vec![json!("frame"), json!("wheel")]),
        (0, 1, vec![json!("frame"), json!(motor)]),
        (1, 1, vec![json!("frame"), json!("wheel")]),
        (
            -1,
            0,
            vec![
                json!("frame"),
                json!("wheel"),
                json!({"part":"tank","fuel":"gasoline"}),
            ],
        ),
        (-1, 1, vec![json!("frame"), json!("wheel")]),
    ];
    for &(x, y, id) in extra {
        match mounts.iter_mut().find(|m| (m.0, m.1) == (x, y)) {
            Some(mount) => mount.2.push(json!(id)),
            None => mounts.push((x, y, vec![json!("frame"), json!(id)])),
        }
    }
    let parts: Vec<_> = mounts
        .into_iter()
        .map(|(x, y, parts)| json!({"x":x,"y":y,"parts":parts}))
        .collect();
    rows.push(json!({"type":"vehicle","id":"truck","name":"truck","parts":parts}));
    VehicleCatalog::from_json(&json!(rows).to_string()).unwrap()
}

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let things = json!([
            {"type":"terrain","id":"t_road","name":"road","symbol":".","move_cost":2,"flags":["TRANSPARENT","FLAT"]},
            {"type":"MONSTER","id":"hears","hp":100,"speed":100,"melee_dice":2,"melee_dice_sides":1,
                "aggression":10,"vision_day":0,"vision_night":0,"flags":["HEARS"]},
            {"type":"TOOL","id":"lead","name":"lead","volume":"1 L","weight":"1 kg","symbol":"&",
                "max_charges":3,"initial_charges":3,"use_action":"CABLE_ATTACH",
                "flags":["CABLE_SPOOL"]},
            {"type":"GENERIC","id":"plate","name":"plate","volume":"1 L","weight":"10 kg"},
            {"type":"GENERIC","id":"tire","name":"tire","volume":"1 L","weight":"5 kg"},
            {"type":"AMMO","id":"gasoline","name":"gasoline","phase":"liquid","volume":"250 ml",
                "weight":"200 g","count":250,"stack_size":250,"ammo_type":"gasoline",
                "fuel":{"energy":34.2}},
            {"type":"CONTAINER","id":"can","name":"can","volume":"10 L","weight":"1 kg","contains":"10 L",
                "seals":true,"watertight":true},
            {"type":"MAGAZINE","id":"accu","name":"accu","volume":"1 L","weight":"5 kg",
                "ammo_type":"battery","capacity":500,"flags":["RECHARGE"]}
        ]);
        Catalog::from_json(&things.to_string()).unwrap()
    })
}

fn yard(cars: &VehicleCatalog, wave: Wave) -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":vec![".".repeat(40); 40],"fill_ter":"t_road"}))
            .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), p(10, 9)).unwrap();
    w.enable_wave(wave).unwrap();
    w.enable_environment(Calendar::default(), SEED).unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_vehicles(cars, Calendar::default()).unwrap();
    w
}

/// The truck at (10, 10), half full, the survivor beside it.
fn parked(cars: &VehicleCatalog) -> World<'static> {
    let mut w = yard(cars, Wave::CURRENT);
    w.spawn_vehicle("truck", p(10, 10), East, 50).unwrap();
    w
}

fn older() -> Wave {
    Wave::of_release("0.209.0").unwrap()
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn load(cars: &VehicleCatalog, saved: &Value) -> anyhow::Result<World<'static>> {
    let mut w = yard(cars, Wave::CURRENT);
    let saved = serde_json::from_value(saved.clone())?;
    w.restore_snapshot(&saved, |_| unreachable!())?;
    Ok(w)
}

fn edit(cars: &VehicleCatalog, w: &World<'_>, change: impl FnOnce(&mut Value)) -> World<'static> {
    let mut saved = save(w);
    change(&mut saved["vehicles"]["vehicles"][0]);
    load(cars, &saved).unwrap()
}

fn tank(v: &mut Value) -> &mut Value {
    v["parts"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|p| p["part"] == "tank")
        .unwrap()
}

fn fuelled(cars: &VehicleCatalog, w: &World<'_>, charges: u32) -> World<'static> {
    edit(cars, w, |v| tank(v)["charges"] = json!(charges))
}

fn gas(w: &World<'_>) -> u64 {
    w.vehicle(1).unwrap().fuel("gasoline")
}

fn act(w: &mut World<'_>, action: VehicleAction) {
    w.vehicle_action(1, action).unwrap();
}

fn drive(w: &mut World<'_>, throttle: i8) {
    act(w, Drive { steer: 0, throttle });
}

fn started(cars: &VehicleCatalog) -> World<'static> {
    let mut w = parked(cars);
    act(&mut w, Board);
    act(&mut w, Start);
    w
}

/// The sounds that were made at exactly the given move, as (x, y, volume).
fn heard(w: &World<'_>, at: u64) -> Vec<(u64, u64, u64)> {
    let saved = save(w);
    let sounds = saved["senses"]["zones"]["valley"]["sounds"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let number = |v: &Value| v.as_u64().unwrap();
    sounds
        .iter()
        .filter(|s| number(&s["at"]) == at)
        .map(|s| {
            (
                number(&s["position"]["x"]),
                number(&s["position"]["y"]),
                number(&s["volume"]),
            )
        })
        .collect()
}

/// The volumes of the sounds of one second that now passes.
fn second(w: &mut World<'_>) -> Vec<u64> {
    w.advance_time(100).unwrap();
    heard(w, w.elapsed_moves() / 100 * 100)
        .into_iter()
        .map(|s| s.2)
        .collect()
}

/// The charges that `watts` at `load` burn in the seconds (from, to].
fn burnt(watts: u128, load: u128, from: u64, to: u64) -> u64 {
    let drawn = |s: u64| u128::from(s) * watts * load / (1000 * GAS);
    (drawn(to) - drawn(from)) as u64
}

/// BN noise_and_smoke for a 149 kW engine with noise factor 15. At idle the
/// stress is 1: 15 + 3.73 * 3 + 5 = 31 dB. At full throttle it is 3.73:
/// 72 dB. A whole muffler passes 40 % (12 dB is silent, 28 dB), two do not
/// add up, a broken one does nothing and the electric engine beside is
/// drowned. A giant engine stops at 139.
#[test]
fn an_engine_is_as_loud_as_in_bn() {
    let loud = |motor, extra: &[(i16, i16, &str)]| {
        let mut w = started(&cars(motor, extra));
        let idle = second(&mut w);
        assert!(idle
            .iter()
            .all(|&v| Some(v) == w.vehicle_loudness(1).map(u64::from)));
        let at = w.elapsed_moves();
        let before = heard(&w, at).len();
        drive(&mut w, 1);
        let new = heard(&w, at).into_iter().skip(before);
        let thrust = new.map(|s| s.2).collect::<Vec<_>>();
        (idle, thrust)
    };
    assert_eq!(loud("v6", &[]), (vec![31], vec![72]));
    assert_eq!(loud("v6", &[(0, 1, "muffler")]), (vec![], vec![28]));
    let two = [(0, 1, "muffler"), (1, 1, "muffler")];
    assert_eq!(loud("v6", &two), (vec![], vec![28]));
    assert_eq!(loud("v6", &[(0, 1, "coil")]), (vec![31], vec![72]));
    assert_eq!(loud("giant", &[]), (vec![95], vec![139]));
    assert_eq!(loud("giant", &[(0, 1, "muffler")]), (vec![38], vec![139]));
    let cars = cars("v6", &[(0, 1, "muffler")]);
    let w = started(&cars);
    let mut broken = edit(&cars, &w, |v| {
        let parts = v["parts"].as_array_mut().unwrap();
        for part in parts.iter_mut().filter(|p| p["part"] == "muffler") {
            part["hp"] = json!(0);
        }
    });
    assert_eq!(second(&mut broken), [31]);
}

/// A vehicle with only an electric engine makes no sound and no smoke, even
/// when it drives. An idling turbine that BN loads with 670 tenths of a
/// percent is louder than a free engine: 53 dB.
#[test]
fn electric_engines_are_silent_and_drag_is_heard() {
    let electric = cars("coil", &[]);
    let mut w = started(&electric);
    drive(&mut w, 1);
    assert_eq!(heard(&w, 200), []);
    assert_eq!(second(&mut w), [] as [u64; 0]);
    assert_eq!(w.vehicle_loudness(1), None);
    let smoke = w.map().width();
    let fields = (0..smoke)
        .flat_map(|x| (0..40).map(move |y| p(x, y)))
        .any(|at| w.field_at(at, FieldKind::Smoke) > 0);
    assert!(!fields);
    let dragged = cars("v6", &[(1, 1, "turbine")]);
    let mut w = started(&dragged);
    assert_eq!(second(&mut w), [53]);
}

/// BN calls a monster that hears: 72 dB reach ten squares over open ground,
/// not eleven, and the muffled 28 dB do not reach two. The monster walks to
/// the sound of the first thrust.
#[test]
fn a_driven_engine_calls_near_monsters() {
    let came = |motor, extra: &[(i16, i16, &str)], away: u16| {
        let mut w = started(&cars(motor, extra));
        w.spawn_monster(p(10, 10 + away), "hears").unwrap();
        drive(&mut w, 1);
        w.zombies()[0].position != p(10, 10 + away)
    };
    assert!(came("v6", &[], 10));
    assert!(!came("v6", &[], 11));
    assert!(!came("v6", &[(0, 1, "muffler")], 2));
    assert!(!came("coil", &[], 2));
}

/// A giant engine at full throttle always smokes (BN spew_field, 25000 J of
/// 10000, intensity 2). The smoke leaves behind the row of the engine, or
/// behind the row of the muffler at 10000 J, and in front when the truck
/// thrusts while it backs up.
#[test]
fn combustion_smoke_leaves_behind_and_from_the_muffler() {
    let smoke = |w: &World<'_>, x, y| w.field_at(p(x, y), FieldKind::Smoke);
    // The mounts of row 1 are -1 to 1: the first free square is x = 8.
    let mut w = started(&cars("giant", &[]));
    drive(&mut w, 1);
    assert!(smoke(&w, 8, 11) >= 2);
    let muffled = cars("giant", &[(1, 0, "muffler")]);
    let mut w = started(&muffled);
    drive(&mut w, 1);
    assert!(smoke(&w, 8, 10) >= 1);
    // From standstill into reverse the thrust smoke lies behind; faster in
    // reverse it lies in front.
    let mut w = started(&cars("giant", &[]));
    drive(&mut w, -1);
    assert!(smoke(&w, 8, 11) >= 1);
    let origin = w.vehicle(1).unwrap().origin.x;
    drive(&mut w, -1);
    assert!(smoke(&w, origin + 2, 11) >= 1);
}

/// BN idle burns load/1000 of the engine consumption each second, and keeps
/// no remainder here. The engine sound ends with the fuel: the second that
/// takes the last charge is silent, the next one switches the engine off.
#[test]
fn an_idling_engine_burns_fuel_and_stops() {
    let cars = cars("v6", &[]);
    let mut w = started(&cars);
    let before = gas(&w);
    let now = w.elapsed_moves() / 100;
    w.advance_time(6000).unwrap();
    assert_eq!(before - gas(&w), burnt(497_500, 10, now, now + 60));
    assert_eq!(burnt(497_500, 10, 0, 60), 8);
    let mut w = fuelled(&cars, &w, 3);
    let now = w.elapsed_moves() / 100;
    let last = (now + 1..)
        .find(|&s| burnt(497_500, 10, now, s) >= 3)
        .unwrap();
    for s in now + 1..last {
        assert_eq!(second(&mut w), [31], "second {s}");
    }
    assert_eq!(second(&mut w), [] as [u64; 0]);
    assert!(w.vehicle(1).unwrap().engine_on);
    assert_eq!(second(&mut w), [] as [u64; 0]);
    assert!(!w.vehicle(1).unwrap().engine_on);
    assert_eq!(second(&mut w), [] as [u64; 0]);
}

/// With the turbine the load is 670: 670 * 497500 J / 1000 a second. A giant
/// load from an alternator on its own square raises the battery by its
/// epower while the truck idles.
#[test]
fn idle_load_counts_drag_and_charges_the_battery() {
    let dragged = cars("v6", &[(1, 1, "turbine")]);
    let mut w = started(&dragged);
    let (before, now) = (gas(&w), w.elapsed_moves() / 100);
    w.advance_time(1000).unwrap();
    assert_eq!(before - gas(&w), burnt(497_500, 670, now, now + 10));
    let fed = cars("v6", &[(0, 1, "dynamo")]);
    let mut w = started(&fed);
    let battery = w.vehicle(1).unwrap().battery_j;
    let (before, now) = (gas(&w), w.elapsed_moves() / 100);
    w.advance_time(1000).unwrap();
    assert_eq!(w.vehicle(1).unwrap().battery_j - battery, 13_200);
    // 1000 * 2238 / 149200 = 15.
    assert_eq!(before - gas(&w), burnt(497_500, 15, now, now + 10));
}

/// BN scales what an alternator gives by its health, 660 of 1320 W at half,
/// but not the load on the engine: it still burns 15.
#[test]
fn a_damaged_alternator_gives_its_share() {
    let cars = cars("v6", &[(0, 1, "dynamo")]);
    let w = started(&cars);
    let mut w = edit(&cars, &w, |v| {
        let parts = v["parts"].as_array_mut().unwrap();
        let dynamo = parts.iter_mut().find(|p| p["part"] == "dynamo").unwrap();
        dynamo["hp"] = json!(50);
    });
    let battery = w.vehicle(1).unwrap().battery_j;
    let (before, now) = (gas(&w), w.elapsed_moves() / 100);
    w.advance_time(1000).unwrap();
    assert_eq!(w.vehicle(1).unwrap().battery_j - battery, 6600);
    assert_eq!(before - gas(&w), burnt(497_500, 15, now, now + 10));
}

/// A brake pays for no engine work, so the drive does not charge. The truck
/// still rolls with its engine on, and the alternator gives its turn.
#[test]
fn a_brake_that_leaves_the_truck_rolling_charges() {
    let cars = cars("v6", &[(0, 1, "dynamo")]);
    let mut w = started(&cars);
    for _ in 0..3 {
        drive(&mut w, 1);
    }
    let v = w.vehicle(1).unwrap();
    let (speed, battery) = (v.speed, v.battery_j);
    assert_eq!(speed, 3);
    act(&mut w, Brake);
    let v = w.vehicle(1).unwrap();
    assert_eq!((v.speed, v.battery_j - battery), (1, 1320));
}

/// BN `install_part` switches a new stereo on when another one plays, and
/// leaves it off when none does.
#[test]
fn a_new_stereo_joins_the_one_that_plays() {
    let cars = cars("v6", &[(0, 0, "panel"), (1, 0, "stereo")]);
    for playing in [false, true] {
        let mut w = parked(&cars);
        if playing {
            w.switch_speaker(1, Speaker::Stereo).unwrap();
        }
        w.place_single_by_id(p(10, 8), "plate").unwrap();
        let work = VehicleWork::Install {
            part: "stereo".into(),
            offset: [0, 0],
        };
        w.vehicle_work(1, work, &Default::default(), &BTreeMap::new())
            .unwrap();
        let drawn = if playing { 100 } else { 0 };
        let state = w.vehicle_speaker(1, Speaker::Stereo).unwrap();
        assert_eq!((state.on, state.watts), (playing, drawn));
    }
}

/// An electric truck with a flat battery, beside a second truck. Its engine
/// takes only its own battery and stops; the horn and the stereo take power
/// over the cable. The playing stereo is saved and loaded with the cable, and
/// a cable end that names no vehicle is refused.
#[test]
fn devices_take_power_over_a_cable_but_an_engine_does_not() {
    let cars = cars(
        "coil",
        &[(0, 0, "panel"), (1, 0, "stereo"), (1, 1, "horn_car")],
    );
    let empty = || {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":vec![".".repeat(40); 40],"fill_ter":"t_road"}))
                .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), p(10, 9)).unwrap();
        w.set_survivor(crt_core::Survivor::new(data())).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_environment(Calendar::default(), SEED).unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        w.enable_vehicles(&cars, Calendar::default()).unwrap();
        w.enable_vehicle_cables().unwrap();
        w
    };
    let restore = |saved: &Value| -> anyhow::Result<World<'static>> {
        let mut w = empty();
        w.restore_snapshot(&serde_json::from_value(saved.clone())?, |_| unreachable!())?;
        Ok(w)
    };
    let mut w = empty();
    w.spawn_vehicle("truck", p(10, 10), East, 50).unwrap();
    w.spawn_vehicle("truck", p(10, 7), East, 50).unwrap();
    let item = w
        .give_starting_item(data().item_kind("lead").unwrap())
        .unwrap();
    let mut options = w.vehicle_cable_options(1).into_iter();
    let link = options.find(|c| c.other == 2 && c.item == item).unwrap();
    w.vehicle_cable_action(1, link).unwrap();
    act(&mut w, Board);
    act(&mut w, Start);
    let mut saved = save(&w);
    saved["vehicles"]["vehicles"][0]["battery_j"] = json!(0);
    let mut w = restore(&saved).unwrap();
    assert_eq!(w.vehicle_horn(1).unwrap().ready, Ready::Yes);
    w.honk_horn(1).unwrap();
    w.switch_speaker(1, Speaker::Stereo).unwrap();
    assert_eq!(second(&mut w), [70]);
    assert!(!w.vehicle(1).unwrap().engine_on);
    assert_eq!(w.vehicle(1).unwrap().battery_j, 0);
    let saved = save(&w);
    assert_eq!(save(&restore(&saved).unwrap()), saved);
    let mut forged = saved.clone();
    let end = &mut forged["vehicles"]["cables"]["links"][0]["b"];
    assert_eq!(*end, json!(2));
    *end = json!(4000);
    assert!(restore(&forged).is_err());
}

/// Every sound in the memory of the monsters, as (move, x, y, volume).
fn sounds(w: &World<'_>) -> Vec<[u64; 4]> {
    let saved = save(w);
    let sounds = saved["senses"]["zones"]["valley"]["sounds"].as_array();
    let number = |v: &Value| v.as_u64().unwrap();
    sounds
        .into_iter()
        .flatten()
        .map(|s| {
            let at = &s["position"];
            [&s["at"], &at["x"], &at["y"], &s["volume"]].map(number)
        })
        .collect()
}

/// Backfires come only below a quarter of the health. Every new sound is
/// taken after each single action, so none is lost or counted twice. The
/// seeded sequence, with bangs of thrusts and of idle seconds, is the same
/// through a save after every action and when the waits are single
/// seconds or taken two at a time (older sounds than 3 s are forgotten).
#[test]
fn a_damaged_engine_backfires_the_same_after_a_save() {
    let cars = cars("v6", &[]);
    let hurt = |hp| {
        let w = started(&cars);
        edit(&cars, &w, |v| {
            let parts = v["parts"].as_array_mut().unwrap();
            let motor = parts.iter_mut().find(|p| p["part"] == "v6").unwrap();
            motor["hp"] = json!(hp);
            tank(v)["charges"] = json!(5000);
        })
    };
    let run = |mut w: World<'static>, reload: bool, piece: u32| {
        // The bangs, and whether a thrust or an idle second made each.
        let (mut bangs, mut thrusts, mut idles) = (vec![], 0, 0);
        let mut heard = sounds(&w);
        for cycle in 0..200 {
            let throttle = if cycle % 2 == 0 { 1 } else { -1 };
            let drives = [Some(Drive { steer: 0, throttle }), Some(Brake)];
            let waits = std::iter::repeat(None).take((400 / piece) as usize);
            for action in drives.into_iter().chain(waits) {
                let at = w.elapsed_moves();
                match action {
                    Some(action) => act(&mut w, action),
                    None => {
                        w.advance_time(piece).unwrap();
                    }
                }
                let mut before = std::mem::replace(&mut heard, sounds(&w));
                for &sound in &heard {
                    if let Some(i) = before.iter().position(|&old| old == sound) {
                        before.remove(i);
                    } else if sound[3] >= 100 {
                        assert!(sound[3] <= 140);
                        let thrust = action.is_some() && sound[0] == at;
                        (thrusts, idles) =
                            (thrusts + u32::from(thrust), idles + u32::from(!thrust));
                        bangs.push(sound);
                    }
                }
                if reload {
                    w = load(&cars, &save(&w)).unwrap();
                }
            }
        }
        (bangs, thrusts, idles, save(&w))
    };
    let end = run(hurt(1), false, 100);
    assert!(end.1 > 0 && end.2 > 0, "thrusts {} idles {}", end.1, end.2);
    for (reload, piece) in [(true, 100), (false, 200)] {
        let other = run(hurt(1), reload, piece);
        assert_eq!(other.0, end.0, "reload {reload}, piece {piece}");
        assert!(
            other.3 == end.3,
            "saves differ: reload {reload}, piece {piece}"
        );
    }
    assert!(run(hurt(25), false, 100).0.is_empty());
}

/// Every horn sounds from its own square at its bonus when the button is
/// pressed. Without power only the bicycle bell works. The press takes no
/// time and works while the truck moves.
#[test]
fn a_horn_sounds_once_and_the_bell_needs_no_power() {
    let cars = cars("v6", &[(1, 0, "horn_car"), (1, 1, "horn_bicycle")]);
    let mut w = started(&cars);
    drive(&mut w, 1);
    drive(&mut w, 1);
    let (at, v) = (w.elapsed_moves(), w.vehicle(1).unwrap().clone());
    assert_ne!(v.speed, 0);
    w.honk_horn(1).unwrap();
    assert_eq!(w.elapsed_moves(), at);
    let x = u64::from(v.origin.x);
    let mut horns: Vec<_> = heard(&w, at).into_iter().filter(|s| s.2 > 50).collect();
    horns.retain(|s| s.2 == 110 || s.2 == 55);
    assert_eq!(horns, [(x + 1, 10, 110), (x + 1, 11, 55)]);
    let mut dead = edit(&cars, &w, |v| v["battery_j"] = json!(0));
    assert_eq!(dead.vehicle_horn(1).unwrap().volume, 55);
    let at = dead.elapsed_moves();
    let before = heard(&dead, at).len();
    dead.honk_horn(1).unwrap();
    assert_eq!(heard(&dead, at).len(), before + 1);
}

/// A horn that cannot sound, a dead battery without a bell and no horn at
/// all are refused and change nothing.
#[test]
fn a_horn_without_power_is_refused() {
    let cars = cars("v6", &[(1, 0, "horn_car")]);
    let w = parked(&cars);
    let mut dead = edit(&cars, &w, |v| v["battery_j"] = json!(0));
    assert_eq!(dead.vehicle_horn(1).unwrap().ready, Ready::NoPower);
    let before = save(&dead);
    assert!(dead.honk_horn(1).is_err());
    assert_eq!(save(&dead), before);
    let mut none = parked(&cars_without());
    assert_eq!(none.vehicle_horn(1), None);
    assert!(none.honk_horn(1).is_err());
}

fn cars_without() -> VehicleCatalog {
    cars("v6", &[])
}

/// The reverse beeper of BN beeps only on even calendar seconds, only while
/// the truck backs up and only with power. It has no switch. A petrol truck
/// with a flat battery drives on, so the same drives stay silent.
#[test]
fn a_beeper_beeps_on_even_seconds_of_reversing() {
    let cars = cars("v6", &[(-1, 1, "beeper")]);
    let beeps = |w: &mut World<'_>| {
        let mut beeps = vec![];
        for _ in 0..4 {
            let at = w.elapsed_moves();
            let even = w.tank_turn() % 2 == 0;
            drive(w, 0);
            assert!(w.vehicle(1).unwrap().speed < 0);
            beeps.push((even, heard(w, at).iter().any(|s| s.2 == 40)));
        }
        beeps
    };
    let mut w = started(&cars);
    drive(&mut w, -1);
    let mut dead = edit(&cars, &w, |v| v["battery_j"] = json!(0));
    let powered = beeps(&mut w);
    assert!(
        powered.iter().all(|&(even, beeped)| even == beeped),
        "{powered:?}"
    );
    assert!(powered.iter().any(|b| b.1));
    assert!(beeps(&mut dead).iter().all(|b| !b.1));
}

/// A stereo plays at 70 dB every second and takes 50 J. It goes off by
/// hand, stays off when the battery runs dry and cannot start without one.
#[test]
fn a_stereo_plays_and_drains_the_battery() {
    let cars = cars("v6", &[(0, 0, "panel"), (1, 0, "stereo")]);
    let mut w = parked(&cars);
    w.switch_speaker(1, Speaker::Stereo).unwrap();
    let state = w.vehicle_speaker(1, Speaker::Stereo).unwrap();
    assert_eq!((state.on, state.watts, state.ready), (true, 50, Ready::Yes));
    let battery = w.vehicle(1).unwrap().battery_j;
    for _ in 0..3 {
        assert_eq!(second(&mut w), [70]);
    }
    assert_eq!(battery - w.vehicle(1).unwrap().battery_j, 150);
    w.switch_speaker(1, Speaker::Stereo).unwrap();
    assert_eq!(second(&mut w), [] as [u64; 0]);
    w.switch_speaker(1, Speaker::Stereo).unwrap();
    let mut w = edit(&cars, &w, |v| v["battery_j"] = json!(70));
    assert_eq!(second(&mut w), [70]);
    assert_eq!(second(&mut w), [] as [u64; 0]);
    let v = w.vehicle(1).unwrap();
    assert!(!save(&w)["vehicles"]["vehicles"][0]
        .to_string()
        .contains("noise"));
    assert_eq!(v.battery_j, 0);
    let before = save(&w);
    assert!(w.switch_speaker(1, Speaker::Stereo).is_err());
    assert_eq!(save(&w), before);
}

/// All chimes of a vehicle share one roll of one in three per second, so
/// two of them sound together, at 80 dB.
#[test]
fn chimes_sound_together_in_one_second_of_three() {
    let cars = cars("v6", &[(0, 0, "panel"), (1, 0, "chimes"), (1, 1, "chimes")]);
    let mut w = parked(&cars);
    w.switch_speaker(1, Speaker::Chimes).unwrap();
    let mut played = 0;
    for _ in 0..300 {
        match second(&mut w)[..] {
            [] => {}
            [80, 80] => played += 1,
            ref other => panic!("{other:?}"),
        }
    }
    assert!((65..=135).contains(&played), "{played}");
}

/// Speakers need the electronics control within one square; a horn also
/// works at the plain controls of the driver.
#[test]
fn a_device_needs_its_control_in_reach() {
    let far = cars(
        "v6",
        &[(-3, 1, "panel"), (1, 0, "stereo"), (1, 0, "horn_car")],
    );
    let mut w = parked(&far);
    let state = w.vehicle_speaker(1, Speaker::Stereo).unwrap();
    assert_eq!(state.ready, Ready::Unreachable);
    assert!(w.switch_speaker(1, Speaker::Stereo).is_err());
    assert_eq!(w.vehicle_horn(1).unwrap().ready, Ready::Yes);
    w.honk_horn(1).unwrap();
    let bare = cars("v6", &[(1, 0, "stereo")]);
    let mut w = parked(&bare);
    assert!(w.switch_speaker(1, Speaker::Stereo).is_err());
}

/// One wait and single seconds give the same vehicle, smoke and sounds, with
/// the engine, the alternator, the stereo and the chimes on, also when the
/// fuel ends in the middle.
#[test]
fn a_long_wait_equals_many_short_ones() {
    let cars = cars(
        "v6",
        &[
            (0, 1, "dynamo"),
            (0, 0, "panel"),
            (1, 0, "stereo"),
            (1, 1, "chimes"),
        ],
    );
    let mut w = started(&cars);
    w.switch_speaker(1, Speaker::Stereo).unwrap();
    w.switch_speaker(1, Speaker::Chimes).unwrap();
    for w in [w.clone_state(&cars), fuelled(&cars, &w, 3)] {
        let (mut long, mut short) = (w.clone_state(&cars), w);
        long.advance_time(6000).unwrap();
        for _ in 0..60 {
            short.advance_time(100).unwrap();
        }
        assert_eq!(save(&long), save(&short));
        long.advance_wait(1000).unwrap();
    }
}

trait Copied {
    fn clone_state(&self, cars: &VehicleCatalog) -> World<'static>;
}

impl Copied for World<'static> {
    fn clone_state(&self, cars: &VehicleCatalog) -> World<'static> {
        load(cars, &save(self)).unwrap()
    }
}

/// A playing speaker and a backfire second survive a save byte for byte.
/// States that cannot be are refused without a panic.
#[test]
fn saved_noise_state_is_kept_and_checked() {
    let cars = cars("v6", &[(0, 0, "panel"), (1, 0, "stereo")]);
    let mut w = started(&cars);
    w.switch_speaker(1, Speaker::Stereo).unwrap();
    w.advance_time(500).unwrap();
    let saved = save(&w);
    assert_eq!(save(&load(&cars, &saved).unwrap()), saved);
    let text = saved["vehicles"]["vehicles"][0].to_string();
    assert!(text.contains(r#""systems":{"noise":{}}"#), "{text}");
    let refused = |change: &dyn Fn(&mut Value)| {
        let mut bad = saved.clone();
        change(&mut bad["vehicles"]["vehicles"][0]);
        assert!(load(&cars, &bad).is_err());
    };
    let stereo = |v: &mut Value, key: &str, value: Value| {
        let parts = v["parts"].as_array_mut().unwrap();
        let part = parts.iter_mut().find(|p| p["part"] == "stereo").unwrap();
        part[key] = value;
    };
    refused(&|v| stereo(v, "hp", json!(0)));
    refused(&|v| v["systems"] = json!({"noise":null}));
    refused(&|v| stereo(v, "systems", json!({"noise":null})));
    refused(&|v| v["battery_j"] = json!(0));
    refused(&|v| v["parts"][0]["systems"] = json!({"noise":{}}));
    let now = w.elapsed_moves() / 100;
    for second in [0, now + 1, u64::MAX, 184_467_440_737_095_517] {
        refused(&|v| v["systems"] = json!({"noise":{"second":second}}));
    }
    let mut good = saved.clone();
    good["vehicles"]["vehicles"][0]["systems"] = json!({"noise":{"second":now}});
    assert_eq!(load(&cars, &good).unwrap().vehicle_backfire(1), Some(now));
    refused(&|v| {
        v["battery_j"] = json!(0);
        v["parts"][0]["systems"] = json!({});
    });
    let mut old = yard(&cars, older());
    old.spawn_vehicle("truck", p(10, 10), East, 50).unwrap();
    let mut bad = save(&old);
    bad["vehicles"]["vehicles"][0]["systems"] = json!({"noise":{"second":0}});
    let mut fresh = yard(&cars, older());
    let bad = serde_json::from_value(bad).unwrap();
    assert!(fresh.restore_snapshot(&bad, |_| unreachable!()).is_err());
}

/// A campaign of the release before keeps its engine at rest free and
/// silent, has no devices and saves no new state.
#[test]
fn an_earlier_campaign_does_not_change() {
    let cars = cars(
        "v6",
        &[(0, 0, "panel"), (1, 0, "horn_car"), (1, 0, "stereo")],
    );
    let mut w = yard(&cars, older());
    w.spawn_vehicle("truck", p(10, 10), East, 50).unwrap();
    act(&mut w, Board);
    act(&mut w, Start);
    let before = gas(&w);
    w.advance_time(6000).unwrap();
    assert_eq!(gas(&w), before);
    assert_eq!(heard(&w, w.elapsed_moves()), []);
    drive(&mut w, 1);
    assert_eq!(heard(&w, w.elapsed_moves() - 100), []);
    assert_eq!(w.vehicle_horn(1), None);
    assert_eq!(w.vehicle_speaker(1, Speaker::Stereo), None);
    assert!(w.honk_horn(1).is_err());
    assert!(w.switch_speaker(1, Speaker::Stereo).is_err());
    assert!(!save(&w)["vehicles"].to_string().contains("noise"));
}

/// The idle fuel of a turn can leave too little for the next one. The truck
/// then stops with its engine off, and its save loads.
#[test]
fn a_moving_truck_that_runs_dry_stops_and_loads() {
    let cars = cars("v6", &[(1, 1, "turbine")]);
    let mut w = started(&cars);
    drive(&mut w, 1);
    // A turn at speed one costs four charges at 25% load. The turbine
    // adds idle load 670. Only a truck with four charges left can roll on.
    let now = w.elapsed_moves() / 100;
    let idle = burnt(497_500, 670, now, now + 1) as u32;
    for (left, expected) in [(3, (0, false)), (4, (1, true))] {
        let mut single = fuelled(&cars, &w, 4 + idle + left);
        drive(&mut single, 0);
        let v = single.vehicle(1).unwrap();
        assert_eq!(gas(&single), u64::from(left));
        assert_eq!((v.speed, v.engine_on), expected);
        assert_eq!(save(&load(&cars, &save(&single)).unwrap()), save(&single));
    }
}

/// A 0.274 truck still stalls below peak fuel after a cruise step.
/// Reload it just before that turn so old replays keep the same speed.
#[test]
fn an_old_truck_still_needs_peak_reserve_after_idling() {
    let cars = cars("v6", &[(1, 1, "turbine")]);
    let wave = Wave::of_release("0.274.0").unwrap();
    let mut old = yard(&cars, wave);
    old.spawn_vehicle("truck", p(10, 10), East, 50).unwrap();
    act(&mut old, Board);
    act(&mut old, Start);
    drive(&mut old, 1);
    let now = old.elapsed_moves() / 100;
    let mut saved = save(&old);
    tank(&mut saved["vehicles"]["vehicles"][0])["charges"] =
        json!(8 + burnt(497_500, 670, now, now + 1));
    let mut restored = yard(&cars, wave);
    restored
        .restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| unreachable!())
        .unwrap();
    drive(&mut restored, 0);
    assert_eq!(gas(&restored), 4);
    let v = restored.vehicle(1).unwrap();
    assert_eq!((v.speed, v.engine_on), (0, false));
}

/// An hour of idling in one wait, cut into seconds with a sound each.
#[test]
#[ignore = "a measurement, not a rule"]
fn an_hour_of_idling_is_timed() {
    let cars = cars("v6", &[]);
    let mut w = started(&cars);
    let start = std::time::Instant::now();
    w.advance_time(360_000).unwrap();
    println!("one hour of idling: {:?}", start.elapsed());
}

/// What: a saved engine fault changes what a waiting truck does. A worn drive
/// belt stops the alternator, and a clogged air filter doubles the fuel. Why:
/// the faults must be felt in play, not only mended. How: idle the same truck
/// for ten seconds with each fault.
#[test]
fn engine_faults_are_felt_while_the_truck_idles() {
    let cars = cars("v6", &[(0, 1, "dynamo")]);
    let ran = |fault: &str| {
        let w = started(&cars);
        let mut w = edit(&cars, &w, |v| {
            let parts = v["parts"].as_array_mut().unwrap();
            let motor = parts.iter_mut().find(|p| p["part"] == "v6").unwrap();
            motor["systems"]["faults"] = json!([fault]);
        });
        let (battery, fuel) = (w.vehicle(1).unwrap().battery_j, gas(&w));
        w.advance_time(1000).unwrap();
        let charged = w.vehicle(1).unwrap().battery_j - battery;
        (charged, fuel - gas(&w))
    };
    let (charged, burnt) = ran("fault_engine_starter");
    assert_eq!(charged, 13_200);
    assert_eq!(ran("fault_engine_belt_drive").0, 0);
    let doubled = ran("fault_engine_filter_air").1;
    assert!(
        doubled > burnt * 3 / 2,
        "{burnt} J became {doubled} J of fuel"
    );
}
