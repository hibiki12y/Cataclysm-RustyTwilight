//! The rules of `W_MAPGEN_RULES`: neighbor conditions on nested maps, `predecessor_mapgen`,
//! the further palette layers and the river crossings of the frontier.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

use crt_core::overmap::{BridgePart, Frontier, RegionCoord, RegionKind};
use crt_core::{
    Action, Catalog, Direction::*, GeneratedMap, Map, MapLibrary, Neighbors, Point, Surroundings,
    Wave, World, WorldSnapshot,
};
use serde_json::{json, Value};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")
}

fn checkout() -> &'static (Catalog, MapLibrary) {
    static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    DATA.get_or_init(|| Catalog::load_with_start_maps(&root()).unwrap())
}

fn load(content: Value) -> (Catalog, MapLibrary) {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "crt-mapgen-neighbors-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("source.json"), content.to_string()).unwrap();
    let loaded = Catalog::load_with_start_maps(&dir).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    loaded
}

fn terrain_at<'a>(map: &Map<'a>, x: u16, y: u16) -> &'a str {
    &map.at(Point { x, y }).unwrap().terrain.id
}

fn layout(map: &GeneratedMap) -> Vec<(String, Option<String>)> {
    (0..24)
        .flat_map(|y| (0..24).map(move |x| Point { x, y }))
        .map(|p| {
            let cell = map.map.at(p).unwrap();
            (
                cell.terrain.id.clone(),
                cell.furniture.map(|f| f.id.clone()),
            )
        })
        .collect()
}

fn wave_of(release: &str) -> Option<Wave> {
    Some(Wave::of_release(release).unwrap())
}

/// Every `om_terrain` record of the checkout that BN would load, with its target ids.
fn records() -> &'static [(Vec<String>, Value)] {
    static RECORDS: OnceLock<Vec<(Vec<String>, Value)>> = OnceLock::new();
    fn ids(value: &Value, out: &mut Vec<String>) {
        match value {
            Value::String(id) => out.push(id.clone()),
            Value::Array(list) => list.iter().for_each(|v| ids(v, out)),
            _ => {}
        }
    }
    RECORDS.get_or_init(|| {
        let mut dirs = vec![root()];
        let mut files = Vec::new();
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|x| x == "json") {
                    files.push(path);
                }
            }
        }
        files.sort();
        let mut out = Vec::new();
        for path in files {
            let text = std::fs::read_to_string(path).unwrap();
            let value: Value = serde_json::from_str(&text).unwrap();
            for row in value.as_array().into_iter().flatten() {
                if row["type"] != "mapgen"
                    || row["method"] != "json"
                    || row["disabled"] == true
                    || row["weight"].as_i64().is_some_and(|w| w <= 0)
                {
                    continue;
                }
                let mut targets = Vec::new();
                ids(&row["om_terrain"], &mut targets);
                if !targets.is_empty() {
                    out.push((targets, row.clone()));
                }
            }
        }
        out
    })
}

fn synthetic() -> (Catalog, MapLibrary) {
    let terrain = |id: &str| {
        json!({"type":"terrain","id":id,"name":id,"symbol":".","move_cost":2,
            "max_volume":"1000 L"})
    };
    let chunk = |id: &str, mark: &str| {
        json!({"type":"mapgen","method":"json","nested_mapgen_id":id,"object":{
            "mapgensize":[1,1],"rows":["x"],"terrain":{"x":mark}}})
    };
    let gate = |x: u16, direction: &str, tag: &str, here: &str, there: &str| json!({"chunks":[here],"else_chunks":[there],"neighbors":{direction:tag},"x":x,"y":0});
    load(json!([
        terrain("floor"),
        terrain("met"),
        terrain("unmet"),
        chunk("yes", "met"),
        chunk("no", "unmet"),
        {"type":"mapgen","method":"json","om_terrain":"cell","object":{"fill_ter":"floor",
            "place_nested":[
                gate(0, "north", "lab", "yes", "no"),
                {"chunks":["yes"],"neighbors":{"east":["road","river"]},"x":1,"y":0},
                {"else_chunks":["no"],"neighbors":{"west":"lab"},"x":2,"y":0}
            ]}},
        {"type":"mapgen","method":"json","om_terrain":[["left","right"]],"object":{
            "fill_ter":"floor",
            "rows":vec![".".repeat(48); 24],
            "place_nested":[
                gate(0, "east", "right", "yes", "no"),
                gate(24, "west", "left", "yes", "no"),
                gate(1, "north", "road", "yes", "no")
            ]}},
    ]))
}

/// What: a nested map follows the terrain around its section, and games without the rules
/// keep the `else_chunks`. Why: BN's `jmapgen_nested` asks every named direction for a part
/// of the neighbor's id. How: one record drawn with no neighbors and with each of them, and a
/// 2×1 record whose sections are each other's neighbors.
#[test]
fn neighbors_decide_which_chunk_is_drawn() {
    let (data, maps) = synthetic();
    let draw = |id: &str, around: &Neighbors| maps.build_on(&data, id, 1, around, 0).unwrap();
    let row = |map: &GeneratedMap| [0, 1, 2].map(|x| terrain_at(&map.map, x, 0).to_owned());
    let alone = Neighbors::default();
    assert_eq!(row(&draw("cell", &alone)), ["unmet", "floor", "unmet"]);
    let around = Neighbors::default()
        .with("north", "lab_stairs_north")
        .with("east", "river_center")
        .with("west", "central_lab");
    assert_eq!(row(&draw("cell", &around)), ["met", "met", "floor"]);
    let north = Neighbors::default().with("north", "road_ns");
    let left = draw("left", &north);
    assert_eq!(row(&left)[..2], ["met".to_owned(), "met".to_owned()]);
    assert_eq!(terrain_at(&draw("right", &alone).map, 0, 0), "met");
    let old = maps.build_start(&data, "cell", 1).unwrap();
    assert_eq!(row(&old), ["unmet", "floor", "unmet"]);
    assert_eq!(
        terrain_at(&maps.build_start(&data, "left", 1).unwrap().map, 0, 0),
        "unmet"
    );
}

/// What: two BN records change with their neighbors. Why: the microlab walls its rock
/// borders and an ant chamber opens toward a lab (`microlab_generic_edge.json`, `ants.json`).
/// How: draw each with and without that neighbor and compare.
#[test]
fn bn_records_follow_their_neighbors() {
    let (data, maps) = checkout();
    let draw = |id: &str, around: &Neighbors| maps.build_on(data, id, 3, around, 0).unwrap();
    let rock = Neighbors::default().with("north", "microlab_rock_border");
    let open = draw("microlab_generic_edge", &Neighbors::default());
    let walled = draw("microlab_generic_edge", &rock);
    assert!((0..24).all(|x| terrain_at(&walled.map, x, 0) == "t_concrete_wall"));
    assert!(!(0..24).all(|x| terrain_at(&open.map, x, 0) == "t_concrete_wall"));
    let lab = Neighbors::default().with("west", "lab_4side");
    assert_ne!(
        layout(&draw("ants_food", &lab)),
        layout(&draw("ants_food", &Neighbors::default()))
    );
}

/// What: all 47 records with `predecessor_mapgen` are drawn, on their ground. Why: BN runs
/// the named generator first and paints the record on it. How: count the records of the data,
/// draw each id and then look at the ground of the chicken yard, a dam and the lake dock.
#[test]
fn predecessor_records_are_drawn_on_their_ground() {
    let (data, maps) = checkout();
    let with: Vec<_> = records()
        .iter()
        .filter(|(_, row)| row["object"]["predecessor_mapgen"].is_string())
        .collect();
    assert_eq!(with.len(), 47);
    let around = Neighbors::default();
    for (targets, _) in &with {
        for id in targets {
            assert!(maps.has_ruled(data, id), "{id}");
            maps.build_on(data, id, 5, &around, 0)
                .unwrap_or_else(|e| panic!("{id}: {e:#}"));
        }
    }
    // One `yard` record names no terrain for its last row, which stays the field below.
    let field = |id: &str| {
        id.starts_with("t_grass")
            || id == "t_dirt"
            || id.starts_with("t_shrub")
            || id.starts_with("t_tree")
    };
    assert!((0..32).any(|seed| {
        let yard = maps.build_on(data, "yard", seed, &around, 0).unwrap();
        (0..24).all(|x| field(terrain_at(&yard.map, x, 23)))
    }));
    // A lake dock stands in deep water.
    let dock = maps
        .build_on(data, "lake_dock_small", 5, &around, 0)
        .unwrap();
    assert!(layout(&dock).iter().any(|(t, _)| t == "t_water_dp"));
    // The older start maps have none of them.
    assert!(!maps.has_start(data, "yard"));
}

/// What: the ground turns toward the true neighbors, not with the record. Why: BN draws the
/// predecessor in the frame of the overmap and only the record turns. How: a bridgehead with
/// land to the west, turned three quarters as its place on the overmap asks.
#[test]
fn a_turned_record_keeps_its_ground_toward_the_neighbors() {
    let (data, maps) = checkout();
    let mut around = Neighbors::default()
        .with("west", "road")
        .with("east", "bridge_under");
    for side in ["north", "south", "north_east", "south_east"] {
        around.set(side, "river_center");
    }
    // Road to the west: the head record turns three quarters.
    let head = maps
        .build_on(data, "bridgehead_ground", 9, &around, 3)
        .unwrap();
    assert!(terrain_at(&head.map, 0, 11).contains("pavement"));
    // The west edge of the north bank is land, the east edge is water.
    assert!(!terrain_at(&head.map, 0, 0).contains("water"));
    assert!(terrain_at(&head.map, 23, 0).contains("water"));
}

/// What: the survivor camp's blood and the yard's cleared squares arrive. Why: earlier maps
/// dropped every field but fire and gas and knew no `remove_all`. How: draw both records.
#[test]
fn further_palette_layers_are_placed() {
    let (data, maps) = checkout();
    let around = Neighbors::default();
    let camps = (0..8).map(|seed| {
        maps.build_on(data, "survivor_forest_camp", seed, &around, 0)
            .unwrap()
    });
    assert!(camps.into_iter().any(|camp| camp
        .map
        .initial_fields()
        .iter()
        .any(|f| f.kind == crt_core::FieldKind::Blood)));
    let yard = maps.build_on(data, "yard", 5, &around, 0).unwrap();
    // The fence line of the record stands on cleared ground.
    let fence = yard.map.at(Point { x: 1, y: 0 }).unwrap();
    assert!(fence
        .furniture
        .map_or(true, |f| !f.id.starts_with("f_boulder")));
}

/// The records that the new rules still leave out, by the first id of each, with why.
const LEFT_OUT: [(&str, &str); 8] = [
    (
        "`res_backyard_kayaks` places loot at y=3 of its 3x3 chunk, which BN allows",
        "2Story03_1 2StoryModern04_1_1 3Story01_1 bungalow02_1 bungalow04 bungalow05 bungalow07 \
         bungalow09 bungalow15 bungalow16 bungalow19 bungalow20 bungalow21 bungalow24 bungalow25 \
         bungalow27 bungalow30 house_coop01_1 house_fence01 house_fence03 house_fence04 \
         house_fence06_1 house_fence07_1 house_fence08_1",
    ),
    (
        "a nested map of the record cannot be read",
        "central_lab_core_center central_lab_core_corner central_lab_core_edge \
         central_lab_finale_access_edge convention_0_0_0 lab_2x2_MUT_tier_1_NW \
         lab_2x2_MUT_tier_2_NW_final_flr lab_2x2_MUT_tier_2_SE lab_2x2_MUT_tier_2_SW \
         lab_escape_entrance lab_maintenance_z-2&3_A lab_maintenance_z-2&3_B lab_security_z-1 \
         lab_security_z-2 lab_security_z-4 radio_tower_top",
    ),
    (
        "a placement lies past the map, which BN drops",
        "lab_finale_1level_ice mall_a_19 necropolis_a_1 necropolis_d_79 p_resort_1nw \
         p_resort_pm retirement_community_27",
    ),
    (
        "an item or monster rule of a symbol has a member CRT does not read",
        "collective_center_11 collective_center_6 farm_dairy_twd_1 lab_security_z0N \
         lab_security_z0S mapgen-test mil_airfield_0_0 null",
    ),
    (
        "the `add` layer",
        "cs_car_showroom cs_gardening_allotment cs_internet_cafe cs_sex_shop \
         cs_tire_shop",
    ),
    ("the `place_rubble` layer", "cabin_1"),
    ("graffiti on a symbol", "vending_park_1"),
    (
        "a `set` operation CRT does not read",
        "cabin_aban1 car_corner_aban1 dirtplaza_aban1 lab_security_z-5 office_tower_collapse_a0 \
         office_tower_collapse_b_a0",
    ),
];

/// What: the records that stay out are counted and named with their reason. Why: a change of
/// the reader must not silently drop or admit a map. How: compare every BN target id with the
/// ids of the new rules.
#[test]
fn the_records_left_out_are_counted_and_named() {
    let (data, maps) = checkout();
    let ruled: BTreeSet<&str> = maps.ruled_ids(data).collect();
    let mut missing = BTreeMap::<&str, BTreeSet<&str>>::new();
    for (targets, _) in records() {
        for id in targets.iter().filter(|id| *id != "null") {
            if !ruled.contains(id.as_str()) {
                missing.entry(&targets[0]).or_default().insert(id);
            }
        }
    }
    let named: BTreeSet<&str> = LEFT_OUT
        .iter()
        .flat_map(|(_, ids)| ids.split_whitespace())
        .collect();
    assert_eq!(missing.keys().copied().collect::<BTreeSet<_>>(), named);
    let ids: BTreeSet<&str> = missing.values().flatten().copied().collect();
    assert_eq!(ids.len(), 167);
    // Every id of the older start maps is still there.
    assert!(maps.start_ids(data).all(|id| ruled.contains(id)));
}

/// The convention center shares its gun-show palette between floors.
/// Only the ground floor uses those rooms. Check the stairs upstairs
/// in each rotation against the seed 42 layout of 0.234.0.
#[test]
fn the_convention_balcony_turns_without_the_gun_show() {
    let (data, maps) = checkout();
    assert!(!maps.has_ruled(data, "convention_2_1_0"));
    for (turns, stairs) in [
        (0, [(16, 0), (18, 0)]),
        (1, [(23, 16), (23, 18)]),
        (2, [(5, 23), (7, 23)]),
        (3, [(0, 5), (0, 7)]),
    ] {
        let tile = maps
            .build_on(data, "convention_2_1_1", 42, &Neighbors::default(), turns)
            .unwrap();
        for (x, y) in stairs {
            assert_eq!(terrain_at(&tile.map, x, y), "t_stairs_down", "{turns}");
        }
    }
}

/// The first bridgehead of a game, its water and the second bridgehead.
fn crossing(plan: &Frontier) -> [RegionCoord; 3] {
    let found = (4i32..60)
        .flat_map(|far| (-60i32..60).map(move |along| (far, along)))
        .flat_map(|(a, b)| [RegionCoord::new(a, b), RegionCoord::new(b, a)])
        .find_map(|at| match plan.bridge(at)? {
            BridgePart::Under { north_south } => Some((at, north_south)),
            BridgePart::Head { .. } => None,
        });
    let (under, north_south) = found.expect("a crossing");
    let (back, ahead) = if north_south {
        (North, South)
    } else {
        (West, East)
    };
    [
        under.neighbor(back).unwrap(),
        under,
        under.neighbor(ahead).unwrap(),
    ]
}

/// What: games of an earlier release keep their frontier: no crossing, the same gates and the
/// same maps. Why: released campaigns are regenerated from their seed. How: compare a plan of
/// 0.209.0 with a plan without rules, at the crossing of the current rules and at others.
#[test]
fn earlier_rules_keep_their_maps_and_gates() {
    let (data, maps) = checkout();
    let none = Frontier::new(42);
    let earlier = Frontier::new(42).with_wave(wave_of("0.209.0"));
    let current = Frontier::new(42).with_wave(Some(Wave::CURRENT));
    let [head, under, _] = crossing(&current);
    for coord in [head, under, RegionCoord::new(1, 0), RegionCoord::new(3, -2)] {
        assert_eq!(earlier.bridge(coord), None);
        let before = none.generate(data, maps, coord).unwrap();
        let after = earlier.generate(data, maps, coord).unwrap();
        assert_eq!(before.map_id, after.map_id);
        assert_eq!(layout(&before.generated), layout(&after.generated));
        for side in [North, East, South, West] {
            assert_eq!(
                none.entry(coord, &before.generated.map, side),
                earlier.entry(coord, &after.generated.map, side)
            );
        }
    }
    // The valley's own roads are never cut.
    assert!((-60..60).all(|n| {
        current.bridge(RegionCoord::new(0, n)).is_none()
            && current.bridge(RegionCoord::new(n, 0)).is_none()
    }));
}

/// What: the bridgeheads and the water are drawn from BN's records and no one walks into the
/// water. Why: BN places `bridgehead_ground` and `bridge_under` where a road crosses a river
/// (`overmap::elevate_bridges`). How: find a crossing, draw its three regions and ask the
/// plan for their gates.
#[test]
fn a_road_crosses_water_between_two_bridgeheads() {
    let (data, maps) = checkout();
    let plan = Frontier::new(42).with_wave(Some(Wave::CURRENT));
    let [first, under, second] = crossing(&plan);
    for coord in [first, under, second] {
        assert_eq!(plan.kind(coord), RegionKind::Road);
        let region = plan.generate(data, maps, coord).unwrap();
        let part = plan.bridge(coord).unwrap();
        assert_eq!(region.map_id, part.id());
        let cells = layout(&region.generated);
        assert!(cells.iter().any(|(t, _)| t.starts_with("t_water")));
        assert!(!cells.iter().any(|(t, _)| t.starts_with("t_region")));
        for side in [North, East, South, West] {
            let open = matches!(part, BridgePart::Head { road } if road == side);
            let arrival = plan.entry(coord, &region.generated.map, opposite(side));
            assert_eq!(arrival.is_some(), open, "{coord:?} {side:?} {arrival:?}");
        }
    }
    assert!(matches!(plan.bridge(under), Some(BridgePart::Under { .. })));
}

fn opposite(side: crt_core::Direction) -> crt_core::Direction {
    match side {
        North => South,
        East => West,
        South => North,
        _ => East,
    }
}

/// What: a saved game on a bridgehead loads to the same bytes. Why: a region is drawn again
/// from the seed and the rules, then the snapshot is applied. How: stand at the gate, pass a
/// turn, save, and restore over a world that was drawn anew.
#[test]
fn a_game_saved_on_a_bridgehead_resumes() {
    let (data, maps) = checkout();
    let plan = Frontier::new(42).with_wave(Some(Wave::CURRENT));
    let [head, ..] = crossing(&plan);
    let Some(BridgePart::Head { road }) = plan.bridge(head) else {
        panic!("a head");
    };
    let fresh = || {
        let site = plan.generate(data, maps, head).unwrap();
        let gate = plan
            .entry(head, &site.generated.map, opposite(road))
            .unwrap();
        World::from_frontier(site.generated, site.seed, gate).unwrap()
    };
    let bytes = |world: &World| serde_json::to_vec(&world.snapshot().unwrap()).unwrap();
    let mut live = fresh();
    live.apply(Action::Wait);
    let save: WorldSnapshot = serde_json::from_slice(&bytes(&live)).unwrap();
    let mut loaded = fresh();
    loaded.restore_snapshot(&save, |_| unreachable!()).unwrap();
    live.apply(Action::Wait);
    loaded.apply(Action::Wait);
    assert_eq!(bytes(&live), bytes(&loaded));
}

/// What: BN's minefield can be drawn for a bridgehead. Why: `mx_minefield` belongs to the
/// overmap terrain `bridgehead_ground` alone, 5 in 100 (`regional_map_settings.json`). How:
/// ask the extra tables for many region seeds of that id.
#[test]
fn a_bridgehead_can_roll_the_minefield() {
    let (_, maps) = checkout();
    let rolled: BTreeSet<String> = (0..600)
        .filter_map(|seed| maps.choose_extra("bridgehead_ground", seed))
        .map(|extra| extra.id)
        .collect();
    assert_eq!(rolled, BTreeSet::from(["mx_minefield".to_owned()]));
}

/// What: the blood of BN's drug deal arrives with the extra, but not in earlier games. Why:
/// `mx_drugdeal` puts `fd_blood` into its nested chunks, which earlier maps drop. How: apply
/// the extra to a field with the rules of 0.209.0 and with the current ones.
#[test]
fn an_extra_keeps_the_blood_of_its_chunks() {
    let (data, maps) = checkout();
    let base = maps.build_populated(data, "hayfield_end", 3).unwrap();
    let bloody = |wave: Wave| {
        (0..24).any(|seed| {
            let extra = crt_core::MapExtra {
                id: "mx_drugdeal".into(),
                seed,
            };
            let made = maps
                .apply_extra(data, &base, &extra, Surroundings::default(), wave)
                .unwrap();
            made.is_some_and(|made| {
                let fields = made.map.initial_fields();
                fields.iter().any(|f| f.kind == crt_core::FieldKind::Blood)
            })
        })
    };
    assert!(bloody(Wave::CURRENT));
    assert!(!bloody(wave_of("0.209.0").unwrap()));
}
