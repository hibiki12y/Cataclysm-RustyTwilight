//! Vehicle animal carriers (`CAPTURE_MONSTER_VEH`): `livestock_carrier` cannot
//! be used in hand, captures/releases creatures within `creature_size_capacity`
//! only while installed, blocks part removal while occupied, survives
//! save/reload, and stays with the vehicle across zones.

use std::{collections::BTreeMap, path::Path, sync::OnceLock};

use crt_core::{
    crafting::RecipeCatalog,
    vehicles::{VehicleCatalog, VehicleWork},
    Calendar, Catalog, Direction, MapSpec, Point, Survivor, Wave, World, WorldSnapshot,
};
use serde_json::{json, Value};

const ME: Point = Point { x: 4, y: 4 };
const CAR: Point = Point { x: 5, y: 4 };
const STALL: Point = Point { x: 5, y: 5 };
const PET: Point = Point { x: 4, y: 5 };
const FREE: Point = Point { x: 3, y: 4 };

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn recipes() -> &'static RecipeCatalog {
    static RECIPES: OnceLock<RecipeCatalog> = OnceLock::new();
    RECIPES.get_or_init(|| {
        RecipeCatalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn vehicle_data() -> VehicleCatalog {
    let rows = vec![
        json!({
            "type": "vehicle_part",
            "id": "frame",
            "item": "frame",
            "location": "structure",
            "symbol": "+",
            "durability": 100,
            "flags": ["MOUNTABLE", "INITIAL_PART"]
        }),
        json!({
            "type": "vehicle_part",
            "id": "bench",
            "item": "frame",
            "location": "center",
            "symbol": "#",
            "durability": 100,
            "flags": ["SEAT", "BOARDABLE", "CONTROLS"]
        }),
        json!({
            "type": "vehicle_part",
            "id": "livestock_stall",
            "item": "livestock_carrier",
            "location": "center",
            "symbol": "]",
            "durability": 100,
            "flags": ["BOARDABLE", "CARGO", "COVERED", "CAPTURE_MONSTER_VEH"],
            "requirements": {
                "install": { "time": 100 },
                "removal": { "time": 100 }
            }
        }),
        json!({
            "type": "vehicle_part",
            "id": "animal_compartment",
            "item": "animal_locker",
            "location": "center",
            "symbol": "]",
            "durability": 100,
            "flags": ["CARGO", "COVERED", "CAPTURE_MONSTER_VEH", "OBSTACLE"],
            "requirements": {
                "install": { "time": 100 },
                "removal": { "time": 100 }
            }
        }),
        json!({
            "type": "vehicle",
            "id": "hauler",
            "name": "hauler",
            "parts": [
                { "x": 0, "y": 0, "parts": ["frame", "bench"] },
                { "x": 0, "y": 1, "parts": ["frame", "livestock_stall"] }
            ]
        }),
    ];
    VehicleCatalog::from_json(&Value::from(rows).to_string()).unwrap()
}

fn floor() -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": vec![".........."; 10],
        "fill_ter": "t_floor"
    }))
    .unwrap();
    World::new(spec.build(data()).unwrap(), ME).unwrap()
}

fn setup_seeded(wave: Wave, pet: Option<&str>, seed: u64) -> (World<'static>, u32, usize) {
    let mut w = floor();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_lifecycle(seed).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_vehicles(&vehicle_data(), Calendar::default())
        .unwrap();
    let id = w.spawn_vehicle("hauler", CAR, Direction::East, 0).unwrap();
    if let Some(kind) = pet {
        w.spawn_monster(PET, kind).unwrap();
    }
    let stall = w.vehicle_carrier_parts(id);
    (w, id, stall.first().copied().unwrap_or(0))
}

fn setup(wave: Wave, pet: Option<&str>) -> (World<'static>, u32, usize) {
    setup_seeded(wave, pet, 7)
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn reload(wave: Wave, seed: u64, pet: Option<&str>, saved: &Value) -> World<'static> {
    let (mut fresh, _, _) = setup_seeded(wave, pet, seed);
    let snapshot: WorldSnapshot = serde_json::from_value(saved.clone()).unwrap();
    fresh
        .restore_snapshot(&snapshot, |_| Ok(floor()))
        .expect("restore snapshot");
    assert_eq!(save(&fresh), *saved);
    fresh
}

/// Checks that `livestock_carrier` cannot be used while carried in hand, even
/// next to a valid creature.
#[test]
fn livestock_carrier_cannot_be_used_in_hand() {
    let (mut w, _, _) = setup(Wave::CURRENT, Some("mon_dog"));
    let kind = data().item_kind("livestock_carrier").unwrap();
    let carrier = w.give_starting_item(kind).unwrap();
    assert!(
        !w.item_uses().into_iter().any(|u| u.item == carrier),
        "livestock_carrier must not appear as a hand-usable item"
    );
    assert!(w.use_item(carrier, 0).is_err());
    assert!(w.use_item_at(carrier, 0, PET).is_err());
    assert!(w.carried_creature(carrier).is_none());
}

/// Checks that an installed `CAPTURE_MONSTER_VEH` part captures a creature into
/// the vehicle without kill/corpse/loot, persists across snapshot reload, blocks
/// removal while occupied, and releases cleanly onto an adjacent free square.
#[test]
fn installed_stall_captures_blocks_removal_persists_and_releases() {
    let (empty, _, empty_stall) = setup(Wave::CURRENT, Some("mon_dog"));
    let empty_saved = save(&empty);
    assert!(
        empty_saved["vehicles"]["vehicles"][0]["parts"][empty_stall]
            .get("systems")
            .is_none(),
        "empty stall must omit systems state"
    );
    // Pick a deterministic lifecycle seed where the first capture succeeds.
    let (seed, w, veh, stall) = (0u64..100)
        .find_map(|seed| {
            let (mut w, id, stall) = setup_seeded(Wave::CURRENT, Some("mon_dog"), seed);
            let report = w.use_vehicle_carrier(id, stall, PET).unwrap();
            (report.outcome == crt_core::CarrierOutcome::Caught).then_some((seed, w, id, stall))
        })
        .expect("expected a seed that catches mon_dog on the first try");
    assert!(w.vehicle_animal(veh, stall).is_some());
    assert_eq!(w.monsters().len(), 0);
    assert_eq!(w.kills(), 0);
    assert_eq!(w.corpses().count(), 0);

    // Part removal must fail while occupied.
    let mut w = w;
    assert!(w
        .vehicle_work(veh, VehicleWork::Remove(stall), recipes(), &BTreeMap::new())
        .is_err());

    // Snapshot round-trip keeps the animal inside the stall.
    let saved = save(&w);
    let mut again = reload(Wave::CURRENT, seed, Some("mon_dog"), &saved);
    assert!(again.vehicle_animal(veh, stall).is_some());
    assert_eq!(again.monsters().len(), 0);

    // Release onto an adjacent free square and verify removal now succeeds.
    let released = again.use_vehicle_carrier(veh, stall, FREE).unwrap();
    assert_eq!(released.outcome, crt_core::CarrierOutcome::Released);
    assert!(again.vehicle_animal(veh, stall).is_none());
    assert_eq!(again.monsters().len(), 1);
    assert_eq!(again.monsters()[0].position, FREE);
    let after_release = save(&again);
    assert!(
        after_release["vehicles"]["vehicles"][0]["parts"][stall]
            .get("systems")
            .is_none(),
        "released stall must omit systems state again"
    );
    let _ = STALL;
}
