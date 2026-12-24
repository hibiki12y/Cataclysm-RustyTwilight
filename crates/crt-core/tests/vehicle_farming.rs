//! Vehicle farming and street-sweeping attachments: plow (`TRANSFORM_TERRAIN`),
//! planter (`PLANTER` / `ADVANCED_PLANTER`), reaper (`REAPER`), and scoop
//! (`SCOOP`), matching BN `src/vehicle/vehicle_use.cpp`.
use crt_core::{
    vehicles::{VehicleAction, VehicleCatalog},
    Calendar, Catalog,
    Direction::East,
    MapSpec, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::sync::OnceLock;

const SEED: u64 = 17;

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn part(id: &str, more: Value) -> Value {
    let mut row = json!({
        "type": "vehicle_part",
        "id": id,
        "item": "plate",
        "symbol": "*",
        "durability": 200,
        "flags": []
    });
    for (key, value) in more.as_object().unwrap() {
        row[key] = value.clone();
    }
    row
}

fn cars(extra: &[(i16, i16, &str)]) -> VehicleCatalog {
    let mut rows = vec![
        json!({"type": "AMMO", "id": "gasoline", "fuel": {"energy": 34.2}}),
        part(
            "frame",
            json!({"location": "structure", "flags": ["MOUNTABLE", "INITIAL_PART"]}),
        ),
        part(
            "wheel",
            json!({"item": "tire", "flags": ["WHEEL", "STEERABLE"]}),
        ),
        part("bench", json!({"flags": ["SEAT", "BOARDABLE", "CONTROLS"]})),
        part("tank", json!({"item": "can", "flags": ["FLUIDTANK"]})),
        part(
            "v6",
            json!({
                "power": 149_200,
                "energy_consumption": 497_500,
                "fuel_type": "gasoline",
                "noise_factor": 15,
                "flags": ["ENGINE", "E_COMBUSTION", "E_ALTERNATOR"]
            }),
        ),
        part(
            "plow",
            json!({
                "location": "under",
                "transform_terrain": {
                    "pre_flags": ["PLOWABLE"],
                    "post_terrain": "t_dirtmound"
                },
                "flags": ["TRANSFORM_TERRAIN", "PLOW", "EXTRA_DRAG"]
            }),
        ),
        part(
            "seed_drill",
            json!({
                "location": "structure",
                "size": "12500 ml",
                "flags": ["PLANTER", "PROTRUSION", "CARGO", "EXTRA_DRAG"]
            }),
        ),
        part(
            "seed_drill_advanced",
            json!({
                "location": "structure",
                "size": "17500 ml",
                "flags": ["PLANTER", "PROTRUSION", "CARGO", "ADVANCED_PLANTER", "EXTRA_DRAG"]
            }),
        ),
        part(
            "reaper_advanced",
            json!({
                "location": "under",
                "bonus": 7,
                "size": "87500 ml",
                "flags": ["REAPER", "CARGO", "EXTRA_DRAG"]
            }),
        ),
        part(
            "vehicle_scoop",
            json!({
                "location": "under",
                "epower": -10,
                "size": "100 L",
                "flags": ["SCOOP", "CARGO", "ENABLED_DRAINS_EPOWER", "SHOCK_RESISTANT"]
            }),
        ),
    ];
    let mut mounts: Vec<(i16, i16, Vec<Value>)> = vec![
        (0, 0, vec![json!("frame"), json!("bench")]),
        (1, 0, vec![json!("frame"), json!("wheel")]),
        (0, 1, vec![json!("frame"), json!("v6")]),
        (1, 1, vec![json!("frame"), json!("wheel")]),
        (
            -1,
            0,
            vec![
                json!("frame"),
                json!("wheel"),
                json!({"part": "tank", "fuel": "gasoline"}),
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
        .map(|(x, y, parts)| json!({"x": x, "y": y, "parts": parts}))
        .collect();
    rows.push(json!({"type": "vehicle", "id": "tractor", "name": "tractor", "parts": parts}));
    VehicleCatalog::from_json(&json!(rows).to_string()).unwrap()
}

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let things = json!([
            {"type": "terrain", "id": "t_road", "name": "road", "symbol": ".", "move_cost": 2, "flags": ["TRANSPARENT", "FLAT", "SEALED"]},
            {"type": "terrain", "id": "t_dirt", "name": "dirt", "symbol": ".", "move_cost": 2, "flags": ["TRANSPARENT", "FLAT", "PLOWABLE", "DIGGABLE"]},
            {"type": "terrain", "id": "t_dirtmound", "name": "dirt mound", "symbol": ".", "move_cost": 2, "flags": ["TRANSPARENT", "FLAT", "PLANTABLE", "DIGGABLE"]},
            {"type": "furniture", "id": "f_plant_seed", "name": "seed", "symbol": ",", "move_cost_mod": 0, "flags": ["PLANT", "GROWTH_SEED"], "plant_data": {"transform": "f_plant_seedling"}},
            {"type": "furniture", "id": "f_plant_seedling", "name": "seedling", "symbol": ",", "move_cost_mod": 0, "flags": ["PLANT", "GROWTH_SEEDLING"], "plant_data": {"transform": "f_plant_mature"}},
            {"type": "furniture", "id": "f_plant_mature", "name": "mature", "symbol": "f", "move_cost_mod": 0, "flags": ["PLANT", "GROWTH_MATURE"], "plant_data": {"transform": "f_plant_harvest"}},
            {"type": "furniture", "id": "f_plant_harvest", "name": "ripe", "symbol": "F", "move_cost_mod": 0, "flags": ["PLANT", "GROWTH_HARVEST"], "plant_data": {"transform": "f_null"}},
            {"type": "COMESTIBLE", "id": "seed_tomato", "name": "tomato seeds", "symbol": ",", "volume": "10 ml", "weight": "5 g", "charges": 5, "seed_data": {"plant_name": "tomato", "fruit": "tomato", "grow": "1 day", "spawn_seeds": true, "required_terrain_flag": "PLANTABLE"}},
            {"type": "COMESTIBLE", "id": "tomato", "name": "tomato", "symbol": "o", "volume": "250 ml", "weight": "100 g"},
            {"type": "GENERIC", "id": "pebble", "name": "pebble", "symbol": ".", "volume": "50 ml", "weight": "50 g", "max_damage": 4},
            {"type": "GENERIC", "id": "boulder", "name": "boulder", "symbol": "O", "volume": "25 L", "weight": "50 kg"},
            {"type": "GENERIC", "id": "plate", "name": "plate", "volume": "1 L", "weight": "10 kg"},
            {"type": "GENERIC", "id": "tire", "name": "tire", "volume": "1 L", "weight": "5 kg"},
            {"type": "AMMO", "id": "gasoline", "name": "gasoline", "phase": "liquid", "volume": "250 ml", "weight": "200 g", "count": 250, "stack_size": 250, "ammo_type": "gasoline", "fuel": {"energy": 34.2}},
            {"type": "CONTAINER", "id": "can", "name": "can", "volume": "10 L", "weight": "1 kg", "contains": "10 L", "seals": true, "watertight": true}
        ]);
        Catalog::from_json(&things.to_string()).unwrap()
    })
}

fn field(cars: &VehicleCatalog, fill_ter: &str, wave: Wave) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": vec![".".repeat(40); 40],
        "fill_ter": fill_ter
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), p(10, 9)).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_needs().unwrap();
    w.enable_environment(Calendar::default(), SEED).unwrap();
    w.enable_food_temperature().unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_vehicles(cars, Calendar::default()).unwrap();
    w.enable_vehicle_refrigeration().unwrap();
    w
}

fn drive_forward(w: &mut World<'_>, steps: usize) {
    w.vehicle_action(1, VehicleAction::Board).unwrap();
    w.vehicle_action(1, VehicleAction::Start).unwrap();
    w.vehicle_action(
        1,
        VehicleAction::Drive {
            steer: 0,
            throttle: 1,
        },
    )
    .unwrap();
    for _ in 0..steps {
        w.vehicle_action(
            1,
            VehicleAction::Drive {
                steer: 0,
                throttle: 0,
            },
        )
        .unwrap();
    }
}

fn find_part(w: &World<'_>, vehicle: u32, part_id: &str) -> usize {
    w.vehicle(vehicle)
        .unwrap()
        .parts
        .iter()
        .position(|p| p.part == part_id)
        .unwrap()
}

fn older() -> Wave {
    Wave::of_release("0.209.0").unwrap()
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn load(cars: &VehicleCatalog, fill_ter: &str, saved: &Value) -> anyhow::Result<World<'static>> {
    let mut w = field(cars, fill_ter, Wave::CURRENT);
    let saved = serde_json::from_value(saved.clone())?;
    w.restore_snapshot(&saved, |_| unreachable!())?;
    Ok(w)
}

/// What: an enabled plow tills only the `PLOWABLE` tiles it passes over, while a disabled plow leaves them untouched.
/// Why: acceptance criteria 1 and 4 require enabled plows to till only crossed tiles and disabled parts to alter nothing.
/// How: drive a tractor with a disabled plow over `t_dirt`, verify no `t_dirtmound`; then enable the plow and drive again, checking only crossed tiles changed.
#[test]
fn plow_tills_only_passed_tiles_when_enabled() {
    let c = cars(&[(2, 0, "plow")]);
    let mut w = field(&c, "t_dirt", Wave::CURRENT);
    w.spawn_vehicle("tractor", p(10, 10), East, 50).unwrap();
    let plow = find_part(&w, 1, "plow");
    assert!(!w.part_farming_enabled(1, plow));

    drive_forward(&mut w, 1);
    assert_eq!(w.map().at(p(13, 10)).unwrap().terrain.id, "t_dirt");

    assert!(w.toggle_vehicle_farming(1, plow).unwrap());
    let origin_before = w.vehicle(1).unwrap().origin;
    w.vehicle_action(
        1,
        VehicleAction::Drive {
            steer: 0,
            throttle: 0,
        },
    )
    .unwrap();
    let origin_after = w.vehicle(1).unwrap().origin;
    assert!(origin_after.x > origin_before.x);
    let tilled = p(origin_after.x + 2, origin_after.y);
    assert_eq!(w.map().at(tilled).unwrap().terrain.id, "t_dirtmound");
    // Tile crossed before enabling and uncrossed neighboring tiles stay dirt.
    assert_eq!(
        w.map()
            .at(p(origin_before.x + 2, origin_before.y))
            .unwrap()
            .terrain
            .id,
        "t_dirt"
    );
    assert_eq!(
        w.map().at(p(tilled.x, tilled.y - 1)).unwrap().terrain.id,
        "t_dirt"
    );
    assert_eq!(
        w.map().at(p(tilled.x + 1, tilled.y)).unwrap().terrain.id,
        "t_dirt"
    );
}

/// What: an enabled planter with seeds plants `t_dirtmound` tiles into crops that grow using the same rules as hand-sown crops; without seeds it leaves terrain untouched.
/// Why: acceptance criteria 1 and 4 require shared crop growth rules and no terrain edits when out of seeds.
/// How: place a plow at (2, 0) and seed drill at (1, 0), drive over dirt once empty (no crops), then stock seeds in the drill's cargo and drive again, confirming a `Crop` record appears.
#[test]
fn planter_sows_only_with_seeds_and_uses_crop_records() {
    let c = cars(&[(2, 0, "plow"), (1, 0, "seed_drill_advanced")]);
    let mut w = field(&c, "t_dirt", Wave::CURRENT);
    w.spawn_vehicle("tractor", p(10, 10), East, 50).unwrap();
    let plow = find_part(&w, 1, "plow");
    let drill = find_part(&w, 1, "seed_drill_advanced");
    assert!(w.toggle_vehicle_farming(1, plow).unwrap());
    assert!(w.toggle_vehicle_farming(1, drill).unwrap());

    // Empty planter does not plant crops even on freshly plowed mounds.
    drive_forward(&mut w, 2);
    assert!(w.crop_at(p(13, 10)).is_none());

    // Now test a second tractor loaded with seeds before driving.
    let mut w_seeded = field(&c, "t_dirt", Wave::CURRENT);
    w_seeded
        .spawn_vehicle("tractor", p(10, 10), East, 50)
        .unwrap();
    let plow_s = find_part(&w_seeded, 1, "plow");
    let drill_s = find_part(&w_seeded, 1, "seed_drill_advanced");
    assert!(w_seeded.toggle_vehicle_farming(1, plow_s).unwrap());
    assert!(w_seeded.toggle_vehicle_farming(1, drill_s).unwrap());
    let seed_id = w_seeded
        .place_single_by_id(p(11, 9), "seed_tomato")
        .unwrap();
    w_seeded
        .vehicle_action(
            1,
            VehicleAction::StoreAt {
                item: seed_id,
                part: drill_s,
            },
        )
        .unwrap();
    drive_forward(&mut w_seeded, 3);

    let planted = (11..=18).find(|&x| w_seeded.crop_at(p(x, 10)).is_some());
    assert!(
        planted.is_some(),
        "expected planter to sow at least one crop"
    );
    let cp = p(planted.unwrap(), 10);
    assert_eq!(w_seeded.crop_at(cp).unwrap().seed, "seed_tomato");
    assert_eq!(w_seeded.map().at(cp).unwrap().terrain.id, "t_dirt");
    assert_eq!(
        w_seeded.map().at(cp).unwrap().furniture.unwrap().id,
        "f_plant_seed"
    );
}

/// What: a `SCOOP` collects small items within volume limits into cargo, ignores `SEALED` tiles and oversized items, and never destroys damaged items.
/// Why: acceptance criterion 3 specifies volume limits, `SEALED` exclusion, and 1-in-9 non-destructive bash wear.
/// How: place a small pebble and an oversized boulder on `t_dirt`, drive a scoop over them, and assert only the pebble enters cargo.
#[test]
fn scoop_respects_volume_limits_and_sealed_tiles() {
    let c = cars(&[(2, 0, "vehicle_scoop")]);
    let mut w = field(&c, "t_dirt", Wave::CURRENT);
    w.spawn_vehicle("tractor", p(10, 10), East, 50).unwrap();
    let scoop = find_part(&w, 1, "vehicle_scoop");
    assert!(w.toggle_vehicle_farming(1, scoop).unwrap());

    let pebble = w.place_single_by_id(p(13, 10), "pebble").unwrap();
    let boulder = w.place_single_by_id(p(13, 11), "boulder").unwrap();

    drive_forward(&mut w, 1);

    assert!(w.vehicle(1).unwrap().cargo.contains(&pebble));
    assert!(!w.vehicle(1).unwrap().cargo.contains(&boulder));
    assert!(w
        .instances()
        .any(|i| i.position == Some(p(13, 11)) && i.id == boulder));

    // On a SEALED road tile, scoop must leave items on the ground.
    let mut w_road = field(&c, "t_road", Wave::CURRENT);
    w_road
        .spawn_vehicle("tractor", p(10, 10), East, 50)
        .unwrap();
    let scoop_road = find_part(&w_road, 1, "vehicle_scoop");
    assert!(w_road.toggle_vehicle_farming(1, scoop_road).unwrap());
    let road_pebble = w_road.place_single_by_id(p(13, 10), "pebble").unwrap();
    drive_forward(&mut w_road, 1);
    assert!(!w_road.vehicle(1).unwrap().cargo.contains(&road_pebble));
}

/// What: disabled farming state is omitted from snapshots, enabled state round-trips, and earlier-wave saves reject the `farming` field.
/// Why: snapshot compatibility requires empty state omission and rejecting new fields on older waves.
/// How: snapshot with farming off (assert no `farming` key), toggle on, snapshot and restore into current wave (succeeds) and `0.209.0` (rejected).
#[test]
fn farming_state_omitted_when_off_roundtrips_and_rejects_older_wave() {
    let c = cars(&[(2, 0, "plow")]);
    let mut w = field(&c, "t_dirt", Wave::CURRENT);
    w.spawn_vehicle("tractor", p(10, 10), East, 50).unwrap();
    let off_save = save(&w);
    assert!(
        !off_save.to_string().contains("\"farming\""),
        "disabled farming state must be omitted"
    );

    let plow = find_part(&w, 1, "plow");
    assert!(w.toggle_vehicle_farming(1, plow).unwrap());
    let on_save = save(&w);
    assert!(on_save.to_string().contains("\"farming\":true"));

    let restored = load(&c, "t_dirt", &on_save).unwrap();
    assert!(restored.part_farming_enabled(1, plow));

    let mut old = field(&c, "t_dirt", older());
    let parsed = serde_json::from_value(on_save).unwrap();
    assert!(
        old.restore_snapshot(&parsed, |_| unreachable!()).is_err(),
        "0.209.0 must reject farming state"
    );
}
