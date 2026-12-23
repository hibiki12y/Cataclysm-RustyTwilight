//! Vehicle turrets fired and loaded by the survivor, with the guns and rounds
//! of BN and small made-up vehicles.
use crt_core::{
    vehicles::{TurretFault, TurretPost, TurretRef, VehicleAction, VehicleCatalog, VehicleWork},
    Calendar, Catalog, DamageType,
    Direction::East,
    MapSpec, Point, Survivor, Wave, World,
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

fn part(id: &str, item: &str, location: &str, flags: &[&str]) -> Value {
    json!({"type":"vehicle_part","id":id,"item":item,"location":location,"symbol":"+",
        "durability":100,"flags":flags})
}

/// Every turret part here is named after its gun. `rig` has the driver's seat
/// at its origin and one turret one square ahead, behind which a windshield
/// and a tank stand.
fn cars(turret: &str, mount: &str) -> VehicleCatalog {
    let mut rows = vec![
        part(
            "frame",
            "frame",
            "structure",
            &["MOUNTABLE", "INITIAL_PART"],
        ),
        part(
            "bench",
            "frame",
            "center",
            &["SEAT", "BOARDABLE", "CONTROLS"],
        ),
        part("turret_mount", "turret_mount", "center", &["TURRET_MOUNT"]),
        part(
            "manual_mount",
            "frame",
            "center",
            &["TURRET_MOUNT", "MANUAL"],
        ),
        part("glass", "frame", "center", &["OBSTACLE", "OPAQUE"]),
        part(
            "designator",
            "frame",
            "center",
            &["TURRET_MOUNT", "LASER_DESIGNATOR"],
        ),
        part("battery", "storage_battery", "fuel_source", &[]),
        part("tank", "metal_tank", "fuel_source", &["FLUIDTANK"]),
    ];
    for (name, gun) in [
        ("m249", "m249"),
        ("browning", "m2browning"),
        ("laser_cannon", "laser_cannon"),
    ] {
        let mut row = part(name, gun, "on_turret", &["TURRET"]);
        row["requirements"] = json!({"install":{"time":100},"removal":{"time":100}});
        rows.push(row);
    }
    for (name, gun, round) in [
        ("flamethrower", "flamethrower", "napalm"),
        ("watercannon", "watercannon", "water"),
    ] {
        let mut row = part(name, gun, "on_turret", &["TURRET", "USE_TANKS"]);
        row["default_ammo"] = json!(round);
        rows.push(row);
    }
    let liquid = |fuel: &str| json!({"part":"tank","fuel":fuel});
    rows.push(json!({"type":"vehicle","id":"rig","name":"rig","parts":[
        {"x":0,"y":0,"parts":["frame","bench"]},
        {"x":1,"y":0,"parts":["frame",mount,turret]},
        {"x":2,"y":0,"parts":["frame","glass"]},
        {"x":0,"y":1,"parts":["frame","battery"]},
        {"x":1,"y":1,"parts":["frame",liquid("napalm")]},
        {"x":-1,"y":0,"parts":["frame",liquid("water")]},
        {"x":-1,"y":1,"parts":["frame",liquid("acid")]}
    ]}));
    VehicleCatalog::from_json(&Value::from(rows).to_string()).unwrap()
}

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

const SEAT: Point = Point { x: 10, y: 10 };
const TURRET: Point = Point { x: 11, y: 10 };
const AT: TurretRef = TurretRef {
    vehicle: 1,
    part: 4,
};

/// A new campaign on an open floor, before any vehicle stands there.
fn fresh(turret: &str, mount: &str) -> World<'static> {
    let map: MapSpec =
        serde_json::from_value(json!({"fill_ter":"t_floor","rows":vec![".".repeat(80); 21]}))
            .unwrap();
    let mut w = World::new(map.build(data()).unwrap(), p(10, 9)).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.prepare_gun_mods().unwrap();
    w.prepare_advanced_gun_mods().unwrap();
    w.prepare_burst_fire().unwrap();
    w.seed_combat(42);
    w.enable_vehicles(&cars(turret, mount), Calendar::default())
        .unwrap();
    w
}

/// The rig facing east with the survivor in its seat. `items` are carried
/// from the start; `fuel` is the fill of the batteries and tanks in percent.
fn yard(turret: &str, mount: &str, fuel: u8, items: &[&str]) -> World<'static> {
    let mut w = fresh(turret, mount);
    for id in items {
        w.give_starting_item(data().item_kind(id).unwrap()).unwrap();
    }
    w.spawn_vehicle("rig", SEAT, East, fuel).unwrap();
    w.vehicle_action(1, VehicleAction::Board).unwrap();
    w
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// Load a fresh world of the same kind from a save.
fn restore(turret: &str, mount: &str, saved: &Value) -> anyhow::Result<World<'static>> {
    let mut w = fresh(turret, mount);
    let saved = serde_json::from_value(saved.clone())?;
    w.restore_snapshot(&saved, |_| unreachable!())?;
    Ok(w)
}

/// The m249 takes its belt and one pack of .223 from the survivor. BN: range
/// 36 from the round, DEFAULT fires 4, and the gun holds 200 with that belt.
fn loaded_m249() -> World<'static> {
    let mut w = yard("m249", "turret_mount", 100, &["belt223", "223"]);
    w.reload_turret(AT).unwrap();
    w
}

/// A turret uses the ammunition, capacity, range and modes of its gun, and
/// gives the rounds back. Reload, check the view, fire, unload, and compare
/// with BN's m249 numbers.
#[test]
fn a_gun_turret_loads_fires_and_unloads_its_own_rounds() {
    let mut w = yard("m249", "turret_mount", 100, &["belt223", "223"]);
    let empty = w.turret(AT).unwrap();
    assert_eq!((empty.rounds, empty.capacity, empty.shots), (0, 200, 4));
    assert_eq!(empty.ready, Some(TurretFault::NoAmmo));
    let start = w.elapsed_moves();
    w.reload_turret(AT).unwrap();
    assert!(w.elapsed_moves() > start);
    let view = w.turret(AT).unwrap();
    let rounds = view.rounds;
    assert!(rounds >= 4, "{rounds}");
    assert_eq!(view.range, 36);
    assert_eq!(view.ammo, data().item_kind("223"));
    assert_eq!(view.post, Ok(TurretPost::Controls));
    let report = w.fire_turret(AT, p(31, 10)).unwrap();
    assert_eq!((report.shots[0].requested, report.shots[0].fired), (4, 4));
    assert_eq!(w.turret(AT).unwrap().rounds, rounds - 4);
    w.unload_turret(AT).unwrap();
    assert_eq!(w.turret(AT).unwrap().rounds, 0);
    assert_eq!(w.unload_turret(AT), Err(TurretFault::Empty));
}

/// BN range: the browning with .50 ammo reaches 60 squares, the engine's
/// limit, and no farther.
#[test]
fn range_is_that_of_the_gun_and_its_round_up_to_sixty() {
    let mut w = yard("browning", "turret_mount", 100, &["belt50", "50bmg"]);
    w.reload_turret(AT).unwrap();
    assert_eq!(w.turret(AT).unwrap().range, 60);
    assert!(w.turret_preview(AT, p(71, 10)).is_ok());
    assert_eq!(
        w.turret_preview(AT, p(72, 10)),
        Err(TurretFault::OutOfRange)
    );
}

/// The flamethrower draws 100 units of napalm a shot from the tank, takes no
/// rounds and cannot be unloaded. AUTO wants 4 shots but the tank of the rig
/// pays only for what it holds.
#[test]
fn a_tank_turret_draws_liquid_and_takes_no_rounds() {
    let mut w = yard("flamethrower", "turret_mount", 100, &["223"]);
    assert_eq!(w.reload_turret(AT), Err(TurretFault::TanksOnly));
    assert_eq!(w.unload_turret(AT), Err(TurretFault::TanksOnly));
    let view = w.turret(AT).unwrap();
    assert!(view.tanks);
    assert_eq!(view.ammo, data().item_kind("napalm"));
    assert_eq!(view.range, 12);
    let before = w.vehicle(1).unwrap().fuel("napalm");
    let report = w.fire_turret(AT, p(20, 10)).unwrap();
    assert_eq!(report.shots[0].fired, 1);
    assert_eq!(w.vehicle(1).unwrap().fuel("napalm"), before - 100);
    assert_eq!(w.vehicle(1).unwrap().fuel("water"), {
        let full = yard("flamethrower", "turret_mount", 100, &[]);
        full.vehicle(1).unwrap().fuel("water")
    });
}

/// The watercannon starts with water and can be set to another liquid that
/// the tanks hold. The choice is saved.
#[test]
fn a_tank_turret_switches_between_liquids_and_keeps_the_choice() {
    let mut w = yard("watercannon", "turret_mount", 100, &[]);
    assert_eq!(w.turret(AT).unwrap().ammo, data().item_kind("water"));
    w.cycle_turret_liquid(AT).unwrap();
    assert_eq!(w.turret(AT).unwrap().ammo, data().item_kind("acid"));
    let saved = save(&w);
    let again = restore("watercannon", "turret_mount", &saved).unwrap();
    assert_eq!(save(&again), saved);
    assert_eq!(again.turret(AT).unwrap().ammo, data().item_kind("acid"));
}

/// The laser cannon pays 60 battery charges (60 kJ) for each shot and needs
/// the whole burst before it fires.
#[test]
fn a_gun_with_ups_charges_uses_the_vehicle_battery() {
    let mut w = yard("laser_cannon", "turret_mount", 100, &[]);
    let battery = |w: &World<'_>| w.vehicle_network_charge_j(1).unwrap();
    let before = battery(&w);
    assert_eq!(w.turret(AT).unwrap().power_kj, 60);
    assert_eq!(w.turret(AT).unwrap().range, 30);
    w.fire_turret(AT, p(30, 10)).unwrap();
    assert_eq!(before - battery(&w), 60_000);
    w.cycle_turret_mode(AT).unwrap();
    assert_eq!(w.turret(AT).unwrap().mode, "AUTO");
    let before = battery(&w);
    w.fire_turret(AT, p(30, 10)).unwrap();
    assert_eq!(before - battery(&w), 180_000);

    let mut flat = yard("laser_cannon", "turret_mount", 0, &[]);
    let fault = TurretFault::NoPower {
        need_kj: 60,
        have_kj: 0,
    };
    assert_eq!(flat.fire_turret(AT, p(30, 10)), Err(fault));
}

/// Shots start at the turret square and cross the vehicle's own windshield
/// without damage to it.
#[test]
fn a_shot_crosses_its_own_vehicle() {
    let mut w = loaded_m249();
    let glass = w.vehicle(1).unwrap().parts.clone();
    assert_eq!(w.turret_path(AT, p(20, 10)).first(), Some(&p(12, 10)));
    assert_eq!(w.turret_path(AT, p(20, 10)).last(), Some(&p(20, 10)));
    w.fire_turret(AT, p(20, 10)).unwrap();
    let report = w.ranged_report().unwrap();
    assert_eq!(report.path.first(), Some(&p(12, 10)));
    assert_eq!(report.turrets.len(), 1);
    let now = &w.vehicle(1).unwrap().parts;
    assert!(glass.iter().zip(now).all(|(a, b)| a.hp == b.hp));
}

/// Every refusal of BN costs no time and changes nothing.
#[test]
fn a_refused_turret_costs_nothing() {
    let check = |mut w: World<'static>, target: Point, wanted: TurretFault| {
        let saved = save(&w);
        assert_eq!(w.fire_turret(AT, target), Err(wanted));
        assert_eq!(save(&w), saved, "{wanted:?}");
    };
    let empty = yard("m249", "turret_mount", 100, &[]);
    check(empty, p(20, 10), TurretFault::NoAmmo);
    check(loaded_m249(), p(48, 10), TurretFault::OutOfRange);
    // On foot beside the vehicle, away from both posts.
    let mut away = loaded_m249();
    away.vehicle_action(1, VehicleAction::Exit).unwrap();
    assert_ne!(away.player(), TURRET);
    check(away, p(20, 10), TurretFault::NotAtControls);
    // A manual mount takes no computer.
    let mut manual = yard("m249", "manual_mount", 100, &["belt223", "223"]);
    manual.reload_turret(AT).unwrap();
    assert!(manual.turret(AT).unwrap().hand_only);
    check(manual, p(20, 10), TurretFault::HandOnly);
}

/// BN aims several turrets from the controls for one aiming time of
/// 100 - 5 * INT moves, even when the square is beyond all of them.
#[test]
fn the_group_command_pays_the_aim_even_out_of_range() {
    let mut w = loaded_m249();
    let start = w.elapsed_moves();
    let report = w.fire_all_turrets(1, p(70, 10)).unwrap();
    assert!(report.shots.is_empty());
    assert_eq!(w.elapsed_moves() - start, 60);
    let report = w.fire_all_turrets(1, p(20, 10)).unwrap();
    assert_eq!(report.shots[0].fired, 4);
}

/// The controls aim one turret for the same 60 moves at intelligence 8.
#[test]
fn the_targeting_computer_takes_sixty_moves() {
    let mut w = loaded_m249();
    assert_eq!(w.turret_preview(AT, p(20, 10)).unwrap().move_cost, 60);
    let start = w.elapsed_moves();
    w.fire_turret(AT, p(20, 10)).unwrap();
    assert_eq!(w.elapsed_moves() - start, 60);
}

/// The computer's spread for an m249, from BN's targeting NPC. The weapon is
/// round((200 - 50 of its built-in bipod + 30 of .223) / 18) = 10, dexterity
/// 10 adds 5, its skills add 7.5 + 0.625 * 10, and only the burst adds recoil.
#[test]
fn the_computer_spread_counts_dexterity_skill_and_burst() {
    let plain = loaded_m249().turret_preview(AT, p(20, 10)).unwrap();
    assert_eq!(plain.shots, 4);
    let sum = 10.0 + 5.0 + 7.5 + 0.625 * 10.0 + f64::from(plain.burst_penalty);
    assert_eq!(plain.dispersion, sum as u32);
}

/// A designator on the turret's square quarters the spread and takes 1 kJ
/// for the trigger. Without power BN says so and fires all the same.
#[test]
fn the_laser_designator_quarters_the_spread_for_one_kilojoule() {
    let lit = |fuel: u8| {
        let mut w = yard("m249", "designator", fuel, &["belt223", "223"]);
        w.reload_turret(AT).unwrap();
        w
    };
    let mut w = lit(100);
    let shown = w.turret_preview(AT, p(20, 10)).unwrap().dispersion;
    let plain = loaded_m249()
        .turret_preview(AT, p(20, 10))
        .unwrap()
        .dispersion;
    assert!(shown.abs_diff(plain / 4) <= 1, "{shown} {plain}");
    let before = w.vehicle_network_charge_j(1).unwrap();
    let report = w.fire_turret(AT, p(20, 10)).unwrap();
    assert_eq!(report.shots[0].designator, Some(true));
    assert_eq!(before - w.vehicle_network_charge_j(1).unwrap(), 1000);
    let dark = lit(0).fire_turret(AT, p(20, 10)).unwrap();
    assert_eq!(
        (dark.shots[0].designator, dark.shots[0].fired),
        (Some(false), 4)
    );
}

/// Saved state of a used turret survives a reload byte for byte, and a turret
/// nobody used leaves no trace.
#[test]
fn turret_state_survives_a_save() {
    let mut w = yard("browning", "turret_mount", 100, &["belt50", "50bmg"]);
    assert!(save(&w)["vehicles"]["vehicles"][0]["parts"][AT.part]
        .get("systems")
        .is_none());
    w.reload_turret(AT).unwrap();
    w.cycle_turret_mode(AT).unwrap();
    let saved = save(&w);
    let again = restore("browning", "turret_mount", &saved).unwrap();
    assert_eq!(save(&again), saved);
    assert_eq!(again.turret(AT), w.turret(AT));
}

/// A save may not name a gun that is not there, or a liquid on a turret that
/// takes rounds.
#[test]
fn a_bad_turret_save_is_refused() {
    let w = loaded_m249();
    let saved = save(&w);
    let edit = |change: &dyn Fn(&mut Value)| {
        let mut bad = saved.clone();
        change(&mut bad["vehicles"]["vehicles"][0]["parts"][AT.part]["systems"]["turret"]);
        restore("m249", "turret_mount", &bad)
    };
    assert!(edit(&|_| {}).is_ok());
    assert!(edit(&|t| t["gun"] = json!(999)).is_err());
    assert!(edit(&|t| t["liquid"] = json!("water")).is_err());
}

/// Taking an intact used turret off returns the same gun with its rounds.
#[test]
fn removing_a_turret_returns_its_loaded_gun() {
    let mut w = loaded_m249();
    w.vehicle_action(1, VehicleAction::Exit).unwrap();
    let rounds = w.turret(AT).unwrap().rounds;
    let skills = std::collections::BTreeMap::new();
    let recipes = data().recipe_catalog().unwrap();
    let report = w
        .vehicle_work(1, VehicleWork::Remove(AT.part), recipes, &skills)
        .unwrap();
    let gun = report.produced[0];
    assert_eq!(w.instance(gun).map(|i| i.kind), data().item_kind("m249"));
    let load = w.ranged_weapon(gun).unwrap();
    assert_eq!(u64::from(load.rounds), rounds);
}

/// A broken turret drops nothing: BN leaves scraps, and the gun with its
/// load is gone from the save.
#[test]
fn broken_turrets_lose_their_gun_and_ammunition() {
    let mut w = loaded_m249();
    let parts = |w: &World<'_>| save(w)["vehicles"]["vehicles"][0]["parts"].to_string();
    assert!(parts(&w).contains("\"turret\""));
    w.damage_vehicle_part(1, AT.part, DamageType::True, 999)
        .unwrap();
    assert!(!parts(&w).contains("\"turret\""));
    assert_eq!(w.fire_turret(AT, p(20, 10)), Err(TurretFault::Broken));
}

/// A campaign from before this package has no turrets: nothing is listed,
/// nothing fires and nothing new is saved.
#[test]
fn an_older_campaign_has_no_turrets() {
    let map: MapSpec =
        serde_json::from_value(json!({"fill_ter":"t_floor","rows":vec![".".repeat(80); 21]}))
            .unwrap();
    let mut w = World::new(map.build(data()).unwrap(), p(10, 9)).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_vehicles(&cars("m249", "turret_mount"), Calendar::default())
        .unwrap();
    w.spawn_vehicle("rig", SEAT, East, 100).unwrap();
    assert!(!w.turrets_enabled());
    assert!(w.vehicle_turrets(1).is_empty());
    let saved = save(&w);
    assert!(w.fire_turret(AT, p(20, 10)).is_err());
    assert_eq!(save(&w), saved);
    assert!(!saved.to_string().contains("\"turret\""));
}
