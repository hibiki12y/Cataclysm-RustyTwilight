//! Integration tests for `veh-fuel-leak` (`V17`): broken liquid fuel tanks
//! leak onto passable neighboring tiles conserving total charges, explode
//! through the common `BlastQueue` path with BN's heat/cold probability and
//! power formula, and bound chained explosions by vehicle part count.

use crt_core::{
    vehicles::VehicleCatalog, Calendar, Catalog, DamageType, Direction::East, MapSpec, Point,
    Survivor, Wave, World,
};
use serde_json::json;
use std::sync::OnceLock;

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn items() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let things = json!([
            {"type":"terrain","id":"t_road","name":"road","symbol":".","move_cost":2,"flags":["TRANSPARENT","FLAT"]},
            {"type":"terrain","id":"t_wall","name":"wall","symbol":"#","move_cost":0,"flags":["WALL"]},
            {"type":"GENERIC","id":"plate","name":"plate","volume":"1 L","weight":"1 kg"},
            {"type":"CONTAINER","id":"can","name":"can","volume":"10 L","weight":"1 kg","contains":"10 L","seals":true,"watertight":true},
            {
                "type":"AMMO","id":"gasoline","name":"gasoline","phase":"liquid",
                "volume":"250 ml","weight":"200 g","count":250,"stack_size":250,"ammo_type":"gasoline",
                "fuel":{"energy":45,"explosion_data":{"chance_hot":1,"chance_cold":1000,"factor":1.0,"fiery":true,"size_factor":0.1}}
            },
            {
                "type":"AMMO","id":"diesel","name":"diesel","phase":"liquid",
                "volume":"250 ml","weight":"200 g","count":250,"stack_size":250,"ammo_type":"diesel",
                "fuel":{"energy":45,"explosion_data":{"chance_hot":20,"chance_cold":1000,"factor":0.2,"fiery":false,"size_factor":0.1}}
            },
            {
                "type":"AMMO","id":"volatile","name":"volatile","phase":"liquid",
                "volume":"250 ml","weight":"200 g","count":250,"stack_size":250,"ammo_type":"gasoline",
                "fuel":{"energy":45,"explosion_data":{"chance_hot":1,"chance_cold":1,"factor":1.0,"fiery":true,"size_factor":0.1}}
            }
        ]);
        let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("vehicle_leaks_items");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("items")).unwrap();
        std::fs::write(dir.join("items").join("fuel.json"), things.to_string()).unwrap();
        Catalog::load_for_mission(&dir).unwrap()
    })
}

fn fleet_data() -> VehicleCatalog {
    VehicleCatalog::from_json(
        &json!([
            {"type":"vehicle_part","id":"frame","item":"plate","symbol":"#","durability":100,"location":"structure","flags":["INITIAL_PART"]},
            {"type":"vehicle_part","id":"tank","item":"can","symbol":"O","durability":50,"flags":["FLUIDTANK"]},
            {
                "type":"vehicle","id":"single",
                "parts":[
                    {"x":0,"y":0,"parts":["frame",{"part":"tank","fuel":"gasoline"}]}
                ]
            },
            {
                "type":"vehicle","id":"triple",
                "parts":[
                    {"x":0,"y":0,"parts":["frame",{"part":"tank","fuel":"volatile"},{"part":"tank","fuel":"volatile"},{"part":"tank","fuel":"volatile"}]}
                ]
            }
        ])
        .to_string(),
    )
    .unwrap()
}

fn world(wave: Wave) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [
            "#########",
            "#.......#",
            "#.......#",
            "#..#....#",
            "#.......#",
            "#.......#",
            "#########"
        ],
        "fill_ter": "t_road",
        "terrain": { "#": "t_wall" },
    }))
    .unwrap();
    let mut w = World::new(spec.build(items()).unwrap(), p(1, 1)).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(items())).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_vehicles(&fleet_data(), Calendar::default())
        .unwrap();
    w
}

fn count_ground_fuel(w: &World<'_>, fuel_id: &str) -> u32 {
    let mut total = 0_u32;
    for y in 0..w.map().height() {
        for x in 0..w.map().width() {
            let at = p(x, y);
            for it in w.instances().filter(|i| i.position == Some(at)) {
                if w.item_id(it.kind) == fuel_id {
                    total += u32::from(it.count.max(1));
                }
            }
        }
    }
    total
}

/// Breaking a liquid fuel tank leaks every remaining charge onto passable
/// neighbors (never onto walls), and worlds before `VEH_FUEL_LEAK` do not leak.
#[test]
fn broken_liquid_tank_leaks_and_conserves_total_charges() {
    let mut w = world(Wave::CURRENT);
    let id = w.spawn_vehicle("single", p(4, 3), East, 50).unwrap();
    let expected = w.vehicle(id).unwrap().parts[1].charges;
    assert!(expected > 0);
    // Wall sits at (3, 3), right next to the tank at (4, 3).
    assert_eq!(w.map().at(p(3, 3)).unwrap().move_cost(), None);

    let broken = w.damage_vehicle_part(id, 1, DamageType::Bash, 500).unwrap();
    assert_eq!(broken.len(), 1);
    assert_eq!(w.vehicle(id).unwrap().parts[1].hp, 0);
    assert_eq!(w.vehicle(id).unwrap().parts[1].charges, 0);
    assert_eq!(count_ground_fuel(&w, "gasoline"), expected);
    // Wall tile must receive no leaked fuel.
    assert!(w.items_at(p(3, 3)).is_empty());

    // Earlier wave (0.209.0) leaves the tank non-leaking.
    let mut old = world(Wave::of_release("0.209.0").unwrap());
    let old_id = old.spawn_vehicle("single", p(4, 3), East, 50).unwrap();
    old.damage_vehicle_part(old_id, 1, DamageType::Bash, 500)
        .unwrap();
    assert_eq!(count_ground_fuel(&old, "gasoline"), 0);
}

/// Heat damage uses `chance_hot` (1 -> guaranteed explosion for `gasoline`),
/// whereas cold damage uses `chance_cold` (1000), and chained explosions across
/// multiple tanks stay strictly bounded by total vehicle part count.
#[test]
fn heat_explosion_and_chained_tanks_stay_bounded() {
    let mut w = world(Wave::CURRENT);
    let id = w.spawn_vehicle("single", p(4, 3), East, 50).unwrap();
    let before_sound = w.sound_at(p(4, 3));
    let broken = w.damage_vehicle_part(id, 1, DamageType::Heat, 500).unwrap();
    assert_eq!(broken.len(), 1);
    // Blast was queued through BlastQueue and emitted explosion noise.
    assert!(w.sound_at(p(4, 3)) > before_sound);

    let mut chained = world(Wave::CURRENT);
    let tid = chained.spawn_vehicle("triple", p(4, 3), East, 50).unwrap();
    let part_count = chained.vehicle(tid).unwrap().parts.len();
    let settled = chained
        .damage_vehicle_part(tid, 1, DamageType::Heat, 500)
        .unwrap();
    assert!(settled.len() <= part_count);
}
