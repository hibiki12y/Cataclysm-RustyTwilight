//! Engine faults of the vehicles that a map places (BN `vehicle::init_state`).
use crt_core::{
    vehicles::VehicleCatalog, Calendar, Catalog, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::{collections::BTreeSet, path::Path, sync::OnceLock};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

/// A lot with one certain car that has a gasoline engine.
fn cars(status: i32) -> VehicleCatalog {
    VehicleCatalog::from_json(
        &json!([
            {"type":"vehicle_part","id":"motor","item":"v6_combustion","durability":100,
             "power":1000,"fuel_type":"gasoline","flags":["ENGINE"]},
            {"type":"vehicle","id":"car","parts":[{"x":0,"y":0,"part":"motor"}]},
            {"type":"mapgen","om_terrain":"lot","object":{"place_vehicles":[
                {"vehicle":"car","x":5,"y":5,"chance":100,"status":status,"fuel":0}]}}
        ])
        .to_string(),
    )
    .unwrap()
}

fn game(cars: &VehicleCatalog) -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":vec![".".repeat(20);20],"fill_ter":"t_pavement"}))
            .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), Point { x: 4, y: 5 }).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_vehicles(cars, Calendar::new(45, 12, 30).unwrap())
        .unwrap();
    w
}

/// The faults of the engine of the car that `seed` places.
fn faults(cars: &VehicleCatalog, seed: u64) -> (BTreeSet<String>, World<'static>) {
    let mut w = game(cars);
    assert_eq!(w.populate_vehicles("lot", seed).unwrap(), [1]);
    let faults = w.vehicle_part_faults(1, 0).cloned().unwrap_or_default();
    (faults, w)
}

/// What: a used car of a map can come with faults of its engine, a new one
/// never does, and the faults stay through a save. Why: the faults could be
/// mended but never appeared. How: place the same lot with many seeds, lightly
/// damaged and then pristine.
#[test]
fn a_used_car_can_be_placed_with_engine_faults() {
    let used = cars(-1);
    let found: Vec<_> = (0..60).map(|seed| faults(&used, seed)).collect();
    let faulty = found.iter().filter(|(f, _)| !f.is_empty()).count();
    // One in three, so both kinds of car turn up.
    assert!(faulty > 5 && faulty < 40, "{faulty} of 60");
    let pristine = cars(0);
    assert!((0..60).all(|seed| faults(&pristine, seed).0.is_empty()));

    let (before, w) = found.into_iter().find(|(f, _)| !f.is_empty()).unwrap();
    let saved: Value = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let mut loaded = game(&used);
    loaded
        .restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(loaded.vehicle_part_faults(1, 0), Some(&before));
}
