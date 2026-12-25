//! BN's map extras: the roll for one section, `update_mapgen` over a finished map and the
//! regions of the frontier.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::OnceLock;

use crt_core::{
    annotations::{Note, VehicleSource},
    overmap::{Frontier, FrontierRegion, LevelCoord, RegionCoord, SECTOR_SIZE},
    Calendar, Catalog,
    Direction::*,
    GeneratedMap, MapExtra, MapLibrary, Point, SpawnKind, Surroundings, Wave, World,
};
use serde_json::{json, Value};

const fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn data_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")
}

fn checkout() -> &'static (Catalog, MapLibrary) {
    static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    DATA.get_or_init(|| Catalog::load_with_start_maps(&data_dir()).unwrap())
}

fn earlier() -> Wave {
    Wave::of_release("0.209.0").unwrap()
}

fn base(id: &str, seed: u64) -> GeneratedMap<'static> {
    let (data, maps) = checkout();
    maps.build_populated(data, id, seed).unwrap()
}

fn apply(base: &GeneratedMap<'static>, id: &str, seed: u64) -> Option<GeneratedMap<'static>> {
    let (data, maps) = checkout();
    let extra = MapExtra {
        id: id.into(),
        seed,
    };
    maps.apply_extra(data, base, &extra, Surroundings::default(), Wave::CURRENT)
        .unwrap_or_else(|e| panic!("{id}: {e:#}"))
}

fn monsters(map: &GeneratedMap<'_>) -> usize {
    let groups = map.spawns.iter().filter(|s| s.kind == SpawnKind::Monster);
    groups.map(|s| s.count as usize).sum()
}

/// What: BN rolls `one_in(chance)` for the group of the map, then a weight. Why: 1 of 90 for
/// buildings, 1 of 75 for roads, 1 of 38 for hay fields. How: 9000 region seeds for one map of
/// each group, compared with the expected number and its 4 standard deviations.
#[test]
fn each_group_rolls_its_chance_and_weights() {
    let (_, maps) = checkout();
    for (id, low, high) in [
        ("house_01", 60, 140),
        ("railroad_level_crossing", 77, 163),
        ("hayfield_end", 176, 298),
        ("publicgarden", 0, 0),
    ] {
        let found: Vec<_> = (0..9000)
            .filter_map(|seed| maps.choose_extra(id, seed))
            .collect();
        assert!((low..=high).contains(&found.len()), "{id}: {}", found.len());
    }
    let ids = |map: &str| -> BTreeSet<String> {
        (0..200_000)
            .filter_map(|seed| maps.choose_extra(map, seed))
            .map(|extra| extra.id)
            .collect()
    };
    // The weighted lists of `regional_map_settings.json`.
    assert_eq!(ids("house_01").len(), 14);
    assert_eq!(ids("railroad_level_crossing").len(), 20);
    assert_eq!(ids("hayfield_end").len(), 19);
    let first = |map: &str| (0..).find_map(|seed| Some((seed, maps.choose_extra(map, seed)?.id)));
    assert_eq!(first("house_01"), Some((27, "mx_house_wasp".into())));
    assert_eq!(
        first("railroad_level_crossing"),
        Some((66, "mx_science".into()))
    );
}

/// What: the group comes from `overmap_terrain`, also from a `copy-from` parent. Why: most
/// buildings name no group themselves. How: the group of each candidate map, seen through
/// the ids that it can roll.
#[test]
fn groups_are_inherited() {
    let (_, maps) = checkout();
    let rolls = |map: &str| (0..4000).any(|seed| maps.choose_extra(map, seed).is_some());
    // `4way_road` has its group from `generic_city_building_no_sidewalk`.
    for id in [
        "4way_road",
        "house_02",
        "s_library",
        "cabin",
        "cemetery_small",
    ] {
        assert!(rolls(id), "{id}");
    }
    for id in [
        "publicgarden",
        "forest_aban1",
        "campsite",
        "pond_field",
        "cave",
    ] {
        assert!(!rolls(id), "{id}");
    }
}

/// What: every `update_mapgen` extra of the core data paints. Why: a reader that refuses one
/// record gives a region without the extra and no error. How: apply each id to a hay field.
#[test]
fn every_update_extra_builds() {
    let text = std::fs::read_to_string(data_dir().join("overmap/map_extras.json")).unwrap();
    let rows: Vec<Value> = serde_json::from_str(&text).unwrap();
    let ids: Vec<_> = rows
        .iter()
        .filter(|r| r["generator"]["generator_method"] == "update_mapgen")
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids.len(), 38);
    let hay = base("hayfield_end", 3);
    let missing: Vec<_> = ids
        .iter()
        .filter(|id| apply(&hay, id, 11).is_none())
        .collect();
    assert_eq!(missing, Vec::<&&str>::new());
}

/// What: `mx_mass_grave` puts its blood, gibs and corpses. Why: the filter of start maps would
/// drop the fields. How: paint it on a hay field and count them.
#[test]
fn a_mass_grave_has_its_numbers() {
    let hay = base("hayfield_end", 3);
    for seed in 0..20 {
        let grave = apply(&hay, "mx_mass_grave", seed).unwrap();
        let count = |id: &str| {
            let fields = grave.map.initial_fields().iter();
            fields.filter(|f| f.kind.id() == id).count()
        };
        // `repeat` [8, 12] and [4, 8] of blood, [1, 5] of gibs.
        assert!((12..=20).contains(&count("fd_blood")), "{seed}");
        assert!((1..=5).contains(&count("fd_gibs_flesh")), "{seed}");
        assert!(grave
            .map
            .initial_fields()
            .iter()
            .all(|f| (3..=4).contains(&f.position.x) && (7..=15).contains(&f.position.y)));
        assert!(monsters(&grave) >= monsters(&hay));
    }
}

/// What: only the first record of an `update_mapgen` id counts. Why: BN's
/// `run_mapgen_update_func` returns after it, so the bus of `mx_prison_bus` is always at
/// (17,6) and turned 270. How: 50 seeds, and the two forms of the SWAT guards.
#[test]
fn only_the_first_record_counts() {
    let hay = base("hayfield_end", 3);
    let vehicles = |map: &GeneratedMap<'_>| {
        map.map
            .annotations()
            .filter_map(|entry| match &entry.note {
                Note::Vehicle(v) => Some((entry.position, v.vehicle.clone(), v.rotation, v.source)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let mut guards = BTreeMap::new();
    for seed in 0..50 {
        let bus = apply(&hay, "mx_prison_bus", seed).unwrap();
        assert_eq!(
            vehicles(&bus),
            [(p(17, 6), "bus_prison".into(), 270, VehicleSource::Nested)]
        );
        let truck = apply(&hay, "mx_swat_truck", seed).unwrap();
        assert_eq!(vehicles(&truck)[0].1, "truck_swat_mapextra");
        let at_door: u32 = truck.spawns[hay.spawns.len()..]
            .iter()
            .filter(|s| s.position == p(18, 9))
            .map(|s| s.count)
            .sum();
        *guards.entry(at_door).or_insert(0) += 1;
    }
    assert_eq!(guards.keys().copied().collect::<Vec<_>>(), [4, 5, 6]);
}

/// A tiny data set with one update and one nested map, plus an extra for it.
fn fixture(name: &str, object: &Value) -> (Catalog, MapLibrary) {
    let terrain = |id: &str, cost: u32, flags: &[&str]| json!({"type":"terrain","id":id,"name":id,"symbol":".","move_cost":cost,"flags":flags});
    let mut rows = vec![".".repeat(24); 24];
    rows[2].replace_range(2..5, "abc");
    let content = json!([
        terrain("floor", 2, &[]),
        terrain("other", 2, &[]),
        terrain("wall", 0, &["WALL", "NOITEM"]),
        terrain("shelf_wall", 0, &["WALL", "PLACE_ITEM"]),
        terrain("t_dirt", 2, &[]),
        {"type":"furniture","id":"chair","name":"chair","symbol":"h","move_cost_mod":1,"required_str":1},
        {"type":"furniture","id":"stool","name":"stool","symbol":"s","move_cost_mod":1,"required_str":1},
        {"type":"GENERIC","id":"nail"},
        {"type":"field_type","id":"fd_blood"},
        {"type":"trap","id":"tr_here","name":"trap","symbol":"^","color":"red",
            "visibility":0,"avoidance":0,"difficulty":0,"action":"none"},
        {"type":"mapgen","method":"json","om_terrain":"yard","object":{"fill_ter":"floor","rows":rows,
            "furniture":{"a":"chair","b":"chair","c":"chair"},
            "place_item":[{"item":"nail","x":2,"y":2},{"item":"nail","x":3,"y":2},{"item":"nail","x":4,"y":2}]}},
        {"type":"mapgen","method":"json","nested_mapgen_id":"nook","object":{"mapgensize":[1,1],
            "place_terrain":[{"ter":"other","x":0,"y":0}]}},
        {"type":"mapgen","method":"json","update_mapgen_id":"change","object":object},
        {"type":"map_extra","id":"mx_change","name":"change","description":"change",
            "generator":{"generator_method":"update_mapgen","generator_id":"change"}},
        {"type":"region_settings","id":"default","default_oter":["field"],"default_groundcover":[["floor",1]],
            "region_terrain_and_furniture":{"terrain":{},"furniture":{}},
            "map_extras":{"all":{"chance":0,"extras":{"mx_change":1}}}},
        {"type":"overmap_terrain","id":"yard","extras":"all"}
    ]);
    let root = std::env::temp_dir().join(format!("crt-map-extras-{}-{name}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("source.json"), content.to_string()).unwrap();
    let loaded = Catalog::load_with_start_maps(&root).unwrap();
    std::fs::remove_dir_all(root).unwrap();
    loaded
}

fn paint<'a>(
    data: &'a Catalog,
    maps: &MapLibrary,
    seed: u64,
) -> (GeneratedMap<'a>, GeneratedMap<'a>) {
    let base = maps.build_populated(data, "yard", 1).unwrap();
    // A chance of 0 always passes.
    let mut extra = maps.choose_extra("yard", seed).unwrap();
    extra.seed = seed;
    let made = maps
        .apply_extra(data, &base, &extra, Surroundings::default(), Wave::CURRENT)
        .unwrap()
        .unwrap();
    (base, made)
}

/// What: an update places terrain, items, monsters, vehicles, fields, traps and nested maps,
/// and a blank square stays. Why: BN paints over the finished map. How: a fixture with one of
/// each, checked square by square.
#[test]
fn an_update_places_all_kinds() {
    let mut rows = vec![" ".repeat(24); 24];
    rows[10].replace_range(10..11, "o");
    let object = json!({
        "rows":rows,"terrain":{"o":"other"},
        "place_items":[{"item":"nail","x":11,"y":10,"chance":100}],
        "place_vehicles":[{"vehicle":"cart","x":12,"y":10,"rotation":90}],
        "place_fields":[{"field":"fd_blood","x":13,"y":10}],
        "set":[{"point":"trap","id":"tr_here","x":14,"y":10}],
        "place_nested":[{"chunks":["nook"],"x":15,"y":10}]
    });
    let (data, maps) = fixture("kinds", &object);
    let (base, made) = paint(&data, &maps, 5);
    let ter = |m: &GeneratedMap<'_>, x, y| m.map.at(p(x, y)).unwrap().terrain.id.clone();
    assert_eq!(ter(&made, 10, 10), "other");
    assert_eq!(ter(&made, 15, 10), "other");
    assert_eq!(ter(&made, 9, 9), "floor");
    assert!(made.map.at(p(2, 2)).unwrap().furniture.is_some());
    let added = &made.spawns[base.spawns.len()..];
    assert!(added
        .iter()
        .any(|s| s.id == "nail" && s.position == p(11, 10)));
    assert_eq!(made.map.initial_fields().len(), 1);
    assert_eq!(made.map.initial_fields()[0].position, p(13, 10));
    assert_eq!(made.map.initial_traps()[0].position, p(14, 10));
    let note = made
        .map
        .annotations()
        .find(|a| matches!(a.note, Note::Vehicle(_)))
        .unwrap();
    assert_eq!(note.position, p(12, 10));
}

/// What: new wall terrain takes furniture and, without `PLACE_ITEM`, items; the ERASE flag
/// takes both under any new ground. Why: `map::ter_set` in BN's mapgen. How: three squares of
/// chairs with a nail each, painted with three kinds of terrain.
#[test]
fn walls_and_the_erase_flag_clear_the_square() {
    let mut rows = vec![" ".repeat(24); 24];
    rows[2].replace_range(2..5, "owp");
    let terrain = json!({"o":"other","w":"wall","p":"shelf_wall"});
    let plain = json!({"rows":rows,"terrain":terrain});
    let mut erase = plain.clone();
    erase["flags"] = json!(["ERASE_ALL_BEFORE_PLACING_TERRAIN"]);
    erase["place_furniture"] = json!([{"furn":"stool","x":2,"y":2}]);
    for (name, object, chairs, nails) in [
        ("plain", plain, [true, false, false], [true, false, true]),
        ("erase", erase, [true, false, false], [false, false, false]),
    ] {
        let (data, maps) = fixture(name, &object);
        let (_, made) = paint(&data, &maps, 9);
        for x in 0..3 {
            let at = p(2 + x as u16, 2);
            let cell = made.map.at(at).unwrap();
            assert_eq!(cell.furniture.is_some(), chairs[x], "{name} {x}");
            let item = made
                .spawns
                .iter()
                .any(|s| s.id == "nail" && s.position == at);
            assert_eq!(item, nails[x], "{name} {x}");
        }
    }
}

/// What: `repeat` takes at least one. Why: BN's `max(repeat, 1)`, so [0, 3] gives 1 with
/// twice the share. How: 4000 seeds of one field entry.
#[test]
fn repeat_zero_gives_one() {
    let object = json!({"place_fields":[{"field":"fd_blood","x":1,"y":1,"repeat":[0,3]}]});
    let (data, maps) = fixture("repeat", &object);
    let mut shares = BTreeMap::new();
    for seed in 0..4000 {
        let (_, made) = paint(&data, &maps, seed);
        *shares
            .entry(made.map.initial_fields().len())
            .or_insert(0_u32) += 1;
    }
    assert_eq!(shares.keys().copied().collect::<Vec<_>>(), [1, 2, 3]);
    assert!((1800..2200).contains(&shares[&1]), "{shares:?}");
    assert!((850..1150).contains(&shares[&3]), "{shares:?}");
}

/// What: monsters under an extra's vehicle step aside. Why: BN spawns them after the vehicle,
/// on a free square within 3. CRT refuses a vehicle on a monster. How: the SWAT truck and the
/// prison bus on a hay field; the vehicle stands, no monster is under it, none is lost.
#[test]
fn the_truck_pushes_its_guards_aside() {
    let (data, _) = checkout();
    for (id, model, seed) in [
        ("mx_swat_truck", "truck_swat_mapextra", 1),
        ("mx_prison_bus", "bus_prison", 2),
    ] {
        let made = apply(&base("hayfield_end", 3), id, seed).unwrap();
        let player = p(1, 1);
        let mut w = World::from_frontier(made, 7, player).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        let before: Vec<_> = w.monsters().iter().map(|m| m.position).collect();
        w.enable_vehicles(data.vehicle_catalog().unwrap(), Calendar::default())
            .unwrap();
        w.populate_vehicle_sections(None, 7).unwrap();
        let cars: Vec<_> = w.vehicles().filter(|v| v.prototype == model).collect();
        assert_eq!(cars.len(), 1, "{id}");
        assert_eq!(w.monsters().len(), before.len(), "{id}");
        for (monster, old) in w.monsters().iter().zip(&before) {
            let at = monster.position;
            assert!(!cars[0].occupies(at), "{id}: {at:?}");
            assert!(at.x.abs_diff(old.x).max(at.y.abs_diff(old.y)) <= 3, "{id}");
        }
    }
}

fn region(plan: &Frontier, coord: RegionCoord) -> FrontierRegion<'static> {
    let (data, maps) = checkout();
    plan.generate(data, maps, coord)
        .unwrap_or_else(|e| panic!("{coord:?}: {e:#}"))
}

fn same(a: &FrontierRegion<'_>, b: &FrontierRegion<'_>) {
    assert_eq!((&a.map_id, a.seed, &a.extra), (&b.map_id, b.seed, &b.extra));
    for y in 0..SECTOR_SIZE {
        for x in 0..SECTOR_SIZE {
            let tile = |m: &FrontierRegion<'_>| {
                let cell = m.generated.map.at(p(x, y)).unwrap();
                (
                    cell.terrain.id.clone(),
                    cell.furniture.map(|f| f.id.clone()),
                )
            };
            assert_eq!(tile(a), tile(b), "{:?} ({x},{y})", a.coord);
        }
    }
    let spawns = |m: &FrontierRegion<'_>| format!("{:?}", m.generated.spawns);
    assert_eq!(spawns(a), spawns(b));
    assert_eq!(
        a.generated.map.initial_fields(),
        b.generated.map.initial_fields()
    );
}

/// The regions of world 42 that roll an update extra, and one with a mass grave.
const FOUND: [(i32, i32, &str, &str); 3] = [
    (-9, 3, "hayfield_end", "mx_mass_grave"),
    (13, -7, "house_02", "mx_collegekids"),
    (13, 6, "s_clothes_2", "mx_collegekids"),
];

/// What: a region gets its extra, stays open in all four directions and is the same each time.
/// Why: a save holds only changes against this map. How: three known regions of world 42,
/// generated twice, then entered from each side.
#[test]
fn a_region_with_an_extra_stays_open_and_reproducible() {
    let plan = Frontier::new(42).with_wave(Some(Wave::CURRENT));
    let off = Frontier::new(42);
    for (x, y, map, extra) in FOUND {
        let coord = RegionCoord::new(x, y);
        let made = region(&plan, coord);
        assert_eq!(made.map_id, map, "{coord:?}");
        assert_eq!(made.extra.as_deref(), Some(extra), "{coord:?}");
        same(&made, &region(&plan, coord));
        let plain = region(&off, coord);
        assert_eq!((plain.extra.as_deref(), plain.seed), (None, made.seed));
        for side in [North, East, South, West] {
            let gate = plan.entry(coord, &made.generated.map, side).unwrap();
            let copy = GeneratedMap {
                map: made.generated.map.clone(),
                spawns: made.generated.spawns.clone(),
            };
            let w = World::from_frontier(copy, made.seed, gate).unwrap();
            assert!(w.items_at(gate).is_empty());
        }
    }
}

/// What: a region without an extra, and every region of an earlier game, is as before. Why:
/// saves and campaigns must open unchanged. How: a block of regions with the rules off, of
/// 0.209.0 and current.
#[test]
fn regions_without_an_extra_are_the_same_map() {
    let off = Frontier::new(42);
    let old = off.with_wave(Some(earlier()));
    let new = off.with_wave(Some(Wave::CURRENT));
    let (data, maps) = checkout();
    let mut compared = 0;
    for x in -3..=3 {
        for y in -3..=3 {
            let coord = RegionCoord::new(x, y);
            if coord == RegionCoord::VALLEY {
                continue;
            }
            let plain = region(&off, coord);
            same(&plain, &region(&old, coord));
            let made = region(&new, coord);
            let below = LevelCoord {
                region: coord,
                z: -1,
            };
            let has_tunnel = new.tunnel(below).is_some();
            // `W_MAPGEN_RULES` draws some ids from records that the older rules skip,
            // `LUA_CORE_EVENTS_OTHERS` places slime pits, and `W_MAPGEN_LEVELS`
            // avoids cellars and adds sewer/cavern entrances above planned tunnels.
            if made.map_id == "slimepit_down"
                || (has_tunnel && maps.level_id(&plain.map_id, -1).is_some())
            {
                assert_eq!(made.seed, plain.seed);
            } else if made.extra.is_none() && !maps.redraws(data, &made.map_id) {
                if has_tunnel && made.modified.len() == plain.modified.len() + 1 {
                    let at = *made.modified.last().unwrap();
                    let id = made.generated.map.at(at).unwrap().terrain.id.as_str();
                    assert!(
                        matches!(id, "t_manhole_cover" | "t_slope_down"),
                        "{coord:?}: {id}"
                    );
                    assert_eq!((&made.map_id, made.seed), (&plain.map_id, plain.seed));
                } else {
                    compared += 1;
                    same(&plain, &made);
                }
            } else {
                assert_eq!((&made.map_id, made.seed), (&plain.map_id, plain.seed));
            }
        }
    }
    assert!(compared > 24, "{compared} of 48 regions compared");
    let (x, y, ..) = FOUND[0];
    let coord = RegionCoord::new(x, y);
    same(&region(&off, coord), &region(&old, coord));
}

/// What: `mx_null` changes nothing. Why: it has no method, only a weight in the region tables.
/// How: force it on a house.
#[test]
fn an_extra_without_a_method_changes_nothing() {
    assert!(apply(&base("house_01", 3), "mx_null", 4).is_none());
}

/// What: without the start maps a game with these rules is an error. Why: a region without the
/// tables would differ from the same region after a restore. How: `load_with_maps`.
#[test]
fn a_library_without_start_maps_is_an_error_not_a_silent_region() {
    let (data, maps) = Catalog::load_with_maps(&data_dir()).unwrap();
    let plan = Frontier::new(42).with_wave(Some(Wave::CURRENT));
    let error = plan
        .generate(&data, &maps, RegionCoord::new(1, 0))
        .unwrap_err();
    assert!(format!("{error:#}").contains("start maps"), "{error:#}");
}

/// What: a saved game in a region with an extra opens again, and its parked copy too. Why:
/// `MapDelta` compares the generated map by hash. How: snapshot in the region, restore with a
/// fresh generation, compare the snapshots.
#[test]
fn a_saved_region_with_an_extra_restores() {
    let (x, y, ..) = FOUND[0];
    let coord = RegionCoord::new(x, y);
    let plan = Frontier::new(42).with_wave(Some(Wave::CURRENT));
    let start = || -> anyhow::Result<World<'static>> {
        let made = region(&plan, coord);
        let gate = plan
            .entry(coord, &made.generated.map, East)
            .ok_or_else(|| anyhow::anyhow!("no entry"))?;
        let mut w = World::from_frontier(made.generated, made.seed, gate)?;
        w.enable_wave(Wave::CURRENT)?;
        Ok(w)
    };
    let mut w = start().unwrap();
    let saved = w.snapshot().unwrap();
    w = start().unwrap();
    w.restore_snapshot(&saved, |_| start()).unwrap();
    assert_eq!(
        serde_json::to_string(&w.snapshot().unwrap()).unwrap(),
        serde_json::to_string(&saved).unwrap()
    );
}
