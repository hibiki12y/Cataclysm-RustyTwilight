//! Reduced version-30 records follow the same paths and row shapes as the
//! native game. Negative coordinates cross both submap and segment boundaries.
use crt_core::{
    community::{NpcAction, QuestStatus},
    BnSave, Catalog, Point, Wave, World,
};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        OnceLock,
    },
};

thread_local! {
    /// A test that needs data BN does not ship swaps the catalog of its
    /// own thread. Every other test keeps the shipped data.
    static CATALOG: std::cell::Cell<Option<&'static Catalog>> = const { std::cell::Cell::new(None) };
}

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    CATALOG.with(std::cell::Cell::get).unwrap_or_else(|| {
        DATA.get_or_init(|| {
            Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
        })
    })
}
#[path = "common/older.rs"]
mod older;
use older::rewind;

/// The import as 0.209.0 wrote it, before shots passed cover.
fn before_cover(s: &BnSave) -> BnSave {
    let mut import = serde_json::to_value(s).unwrap();
    rewind(&mut import, "0.209.0");
    serde_json::from_value(import).unwrap()
}
#[path = "bn_world/boarding.rs"]
mod boarding;
#[path = "bn_world/carriers.rs"]
mod carriers;
#[path = "bn_world/evolution.rs"]
mod evolution;
#[path = "bn_world/fungus.rs"]
mod fungus;
#[path = "bn_world/large_world.rs"]
mod large_world;
#[path = "bn_world/native_absent.rs"]
mod native_absent;
#[path = "bn_world/native_active_tiles.rs"]
mod native_active_tiles;
#[path = "bn_world/native_activities.rs"]
mod native_activities;
#[path = "bn_world/native_animals.rs"]
mod native_animals;
#[path = "bn_world/native_cans.rs"]
mod native_cans;
#[path = "bn_world/native_city.rs"]
mod native_city;
#[path = "bn_world/native_climate.rs"]
mod native_climate;
#[path = "bn_world/native_construction.rs"]
mod native_construction;
#[path = "bn_world/native_corpses.rs"]
mod native_corpses;
#[path = "bn_world/native_crafting.rs"]
mod native_crafting;
#[path = "bn_world/native_crops.rs"]
mod native_crops;
#[path = "bn_world/native_dialogue.rs"]
mod native_dialogue;
#[path = "bn_world/native_dogs.rs"]
mod native_dogs;
#[path = "bn_world/native_effects.rs"]
mod native_effects;
#[path = "bn_world/native_explosives.rs"]
mod native_explosives;
#[path = "bn_world/native_factions.rs"]
mod native_factions;
#[path = "bn_world/native_forage.rs"]
mod native_forage;
#[path = "bn_world/native_generation.rs"]
mod native_generation;
#[path = "bn_world/native_hordes.rs"]
mod native_hordes;
#[path = "bn_world/native_items.rs"]
mod native_items;
#[path = "bn_world/native_labels.rs"]
mod native_labels;
#[path = "bn_world/native_lua.rs"]
mod native_lua;
#[path = "bn_world/native_map_records.rs"]
mod native_map_records;
#[path = "bn_world/native_memory.rs"]
mod native_memory;
#[path = "bn_world/native_mill_runs.rs"]
mod native_mill_runs;
#[path = "bn_world/native_options.rs"]
mod native_options;
#[path = "bn_world/native_packs.rs"]
mod native_packs;
#[path = "bn_world/native_pursuit.rs"]
mod native_pursuit;
#[path = "bn_world/native_records.rs"]
mod native_records;
#[path = "bn_world/native_residents.rs"]
mod native_residents;
#[path = "bn_world/native_spawns.rs"]
mod native_spawns;
#[path = "bn_world/native_taint.rs"]
mod native_taint;
#[path = "bn_world/native_temple.rs"]
mod native_temple;
#[path = "bn_world/native_tiles.rs"]
mod native_tiles;
#[path = "bn_world/native_tools.rs"]
mod native_tools;
#[path = "bn_world/native_tracker.rs"]
mod native_tracker;
#[path = "bn_world/native_training.rs"]
mod native_training;
#[path = "bn_world/native_wear.rs"]
mod native_wear;
#[path = "bn_world/native_windows.rs"]
mod native_windows;
#[path = "bn_world/native_work.rs"]
mod native_work;
#[path = "bn_world/native_zones.rs"]
mod native_zones;
#[path = "bn_world/old_versions.rs"]
mod old_versions;
#[path = "bn_world/ownership.rs"]
mod ownership;
#[path = "bn_world/private_training.rs"]
mod private_training;
#[path = "bn_world/robot_containers.rs"]
mod robot_containers;
#[path = "bn_world/spell_teachers.rs"]
mod spell_teachers;
#[path = "bn_world/stat_range.rs"]
mod stat_range;
#[path = "bn_world/style_training.rs"]
mod style_training;
#[path = "bn_world/teacher_skills.rs"]
mod teacher_skills;
#[path = "bn_world/travel.rs"]
mod travel;
#[path = "bn_world/tuition.rs"]
mod tuition;
#[path = "bn_world/vehicle_cables.rs"]
mod vehicle_cables;
#[path = "bn_world/vehicle_contents.rs"]
mod vehicle_contents;
#[path = "bn_world/vehicle_decks.rs"]
mod vehicle_decks;
#[path = "bn_world/vehicle_grab.rs"]
mod vehicle_grab;
#[path = "bn_world/vehicle_links.rs"]
mod vehicle_links;
#[path = "bn_world/vehicle_parking.rs"]
mod vehicle_parking;
#[path = "bn_world/vehicle_part_state.rs"]
mod vehicle_part_state;
#[path = "bn_world/vehicle_tank_state.rs"]
mod vehicle_tank_state;
#[path = "bn_world/vehicle_tank_transfer.rs"]
mod vehicle_tank_transfer;

const MAP: &str = "maps/-1.-1.0/-1.-1.0.map";
struct Files(PathBuf);
impl Drop for Files {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Files {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "crt BN #% {}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        fs::create_dir_all(dir.join("maps/-1.-1.0")).unwrap();
        let this = Self(dir);
        this.write("test.sav",json!({"turn":123,"player":{
            "id":1,"name":"Explorer","abs_pos":[-7,-7,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
            "stamina":8000,"active_missions":[7]
        },"active_monsters":[{"typeid":"mon_zombie","pos_abs":[-10,-10,0],"hp":41}]}));
        this.write("master.gsav",json!({"active_missions":[{
            "uid":7,"type_id":"MISSION_GET_ANTIBIOTICS","npc_id":2,"player_id":1,"status":"in_progress","deadline":923
        }]}));
        this.write("o.-1.-1",json!({"layers":vec![json!([["field",32399],["house_01",1]]);21],
            "npcs":[{"name":"Neighbor","id":2,"abs_pos":[-8,-7,0],"my_fac":"no_faction","myclass":"NC_SCAVENGER",
                "attitude":1,"str_max":9,"chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR"},"inv":[{"typeid":"hammer"}],
                "body":{"torso":{"hp_cur":43,"hp_max":87}}}]}));
        this.map(&map());
        this
    }
    fn write(&self, file: &str, row: Value) {
        fs::write(self.0.join(file), format!("# version 30\n{row}")).unwrap();
    }
    fn map(&self, row: &Value) {
        fs::write(self.0.join(MAP), row.to_string()).unwrap();
    }
    fn load(&self) -> anyhow::Result<BnSave> {
        BnSave::load_world(&self.0.join("test.sav"), data())
    }
}

fn map() -> Value {
    json!([{"version":30,"coordinates":[-1,-1,0],
        "terrain":[["t_floor",53],"t_door_c",["t_floor",90]],"furniture":[[7,5,"f_chair"]],
        "items":[6,5,[{"typeid":"antibiotics","charges":1},{"typeid":"light_battery_cell","contents":{"items":[{"typeid":"battery","charges":83}]}}]],
        "vehicles":[{"type":"bicycle","posx":5,"posy":8,"faceDir":90,"parts":[
            {"id":"xlframe_vertical_2","base":{"typeid":"xlframe","damaged":2000},"mount_dx":0,"mount_dy":0},
            {"id":"basketsm_bike_rear","base":{"typeid":"bike_basket"},"mount_dx":0,"mount_dy":0,"items":[{"typeid":"rock","charges":1}]}
        ]}]
    }])
}

fn start(save: &BnSave) -> World<'static> {
    let mut w = save.build_nearby(data()).unwrap();
    w.import_bn_save(save).unwrap();
    w.enable_vehicles(data().vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    save.populate_nearby(&mut w).unwrap();
    w
}

/// Use a real hand-in and restore the resulting snapshot after deleting BN.
/// This detects reseeding residents, replenishing cargo or resetting the deadline.
#[test]
fn nearby_uses_real_cells_mounts_and_mission_ownership() {
    let files = Files::new();
    let save = files.load().unwrap();
    let saved = serde_json::to_vec(&save).unwrap();
    drop(files);
    let save: BnSave = serde_json::from_slice(&saved).unwrap();
    let mut w = start(&save);
    assert_eq!(w.player(), Point { x: 65, y: 65 });
    assert_eq!(save.world_position(w.player()), Some([-7, -7, 0]));
    assert_eq!(save.world_terrain(w.player()), Some("house_01"));
    assert_eq!(
        w.map().at(Point { x: 65, y: 64 }).unwrap().terrain.id,
        "t_door_c"
    );
    assert_eq!(
        w.map()
            .at(Point { x: 67, y: 65 })
            .unwrap()
            .furniture
            .unwrap()
            .id,
        "f_chair"
    );
    assert_eq!(
        w.map().at(Point { x: 59, y: 65 }).unwrap().terrain.id,
        "t_rock"
    );
    assert_eq!(
        w.instances()
            .find_map(|it| w.battery(it.id))
            .unwrap()
            .charges,
        83
    );
    assert_eq!(w.monsters()[0].hp, 41);
    let v = w.vehicle(1).unwrap();
    assert_eq!(v.parts[0].hp, 75);
    assert_eq!(v.facing, crt_core::Direction::South);
    assert_eq!(w.item_id(w.cargo_item(v.cargo[0]).unwrap().kind), "rock");
    let n = w.npc(1).unwrap();
    assert_eq!(n.name, "Neighbor");
    // A resident without a shop keeps its tools as equipment.
    assert_eq!(n.stock.get("hammer"), None);
    let tool = n.gear.as_ref().unwrap().carried[0];
    assert_eq!(w.item_id(w.cargo_item(tool).unwrap().kind), "hammer");
    assert_eq!(n.hp, 43);
    assert_eq!(n.quest.as_ref().unwrap().deadline, Some(80000));
    let receipt = w
        .interact_npc(
            1,
            NpcAction::Complete {
                skills: Default::default(),
            },
        )
        .unwrap();
    assert_eq!(
        receipt.completed.as_deref(),
        Some("MISSION_GET_ANTIBIOTICS")
    );
    let mut restored = start(&save);
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    let n = restored.npc(1).unwrap();
    assert_eq!(n.credit, 150000);
    assert_eq!(n.quest.as_ref().unwrap().status, QuestStatus::Completed);
    assert_eq!(restored.vehicle(1), w.vehicle(1));
    assert!(!restored
        .instances()
        .any(|it| restored.item_id(it.kind) == "antibiotics"));
}

/// A forged source or a changed normalized baseline must not place objects on
/// missing squares, mix segments or accept a different resident's assignment.
#[test]
fn malformed_submaps_and_assignments_are_rejected() {
    let f = Files::new();
    let valid = f.load().unwrap();
    let mut state = serde_json::to_value(valid).unwrap();
    state["nearby"]["chunks"][0]["terrain"][0][1] = json!(54);
    assert!(serde_json::from_value::<BnSave>(state)
        .unwrap()
        .validate()
        .is_err());
    for (key, value) in [
        ("terrain", json!([["t_grass", 145]])),
        ("terrain", json!([["t_grass", 143]])),
        ("terrain", json!([["missing", 144]])),
        ("coordinates", json!([0, -1, 0])),
        ("items", json!([1, 1])),
        ("furniture", json!([[12, 0, "f_chair"]])),
        ("furniture", json!([[2, 2, "f_chair"], [2, 2, "f_chair"]])),
    ] {
        let mut input = map();
        input[0][key] = value;
        f.map(&input);
        assert!(f.load().is_err(), "{key}");
    }
    f.map(&map());
    f.write("master.gsav",json!({"active_missions":[{"uid":7,"type_id":"MISSION_GET_ANTIBIOTICS","npc_id":2,"player_id":77,"status":"in_progress","deadline":923}]}));
    assert!(f.load().is_err());
}

/// Relative map folders cannot redirect the importer into a separate tree.
#[cfg(unix)]
#[test]
fn map_directory_symlinks_are_not_followed() {
    let f = Files::new();
    fs::rename(f.0.join("maps"), f.0.join("outside")).unwrap();
    std::os::unix::fs::symlink(f.0.join("outside"), f.0.join("maps")).unwrap();
    assert!(f.load().is_err());
}

/// A SQLite file is authoritative. A build without SQLite must never read a
/// stale legacy file that happens to have the required map coordinates.
#[cfg(not(feature = "bn-sqlite"))]
#[test]
fn sqlite_requires_explicit_build_support() {
    let f = Files::new();
    fs::write(f.0.join("map.sqlite3"), b"").unwrap();
    assert!(format!("{:#}", f.load().unwrap_err()).contains("bn-sqlite"));
}

/// Check the SQLite library loaded by the importer. RUSTSEC-2026-0459 was
/// fixed in SQLite 3.54.0. Query the runtime so the check covers linked builds.
#[cfg(feature = "bn-sqlite")]
#[test]
fn sqlite_import_uses_a_patched_library() {
    assert!(
        rusqlite::version_number() >= 3_054_000,
        "{}",
        rusqlite::version()
    );
}

/// Use both compressed and raw records in a real SQLite database. The import
/// must not create journals or accept oversized, corrupt or uncommitted rows.
#[cfg(feature = "bn-sqlite")]
#[test]
fn sqlite_import_is_read_only_bounded_and_equivalent_to_files() {
    use miniz_oxide::deflate::compress_to_vec_zlib;
    use rusqlite::{params, Connection};
    let f = Files::new();
    let expected = serde_json::to_value(f.load().unwrap()).unwrap();
    let path = f.0.join("map.sqlite3");
    {
        let db = Connection::open(&path).unwrap();
        db.execute_batch("CREATE TABLE files(path TEXT PRIMARY KEY,compression TEXT,data BLOB);")
            .unwrap();
        let zipped = compress_to_vec_zlib(&fs::read(f.0.join(MAP)).unwrap(), 6);
        db.execute(
            "INSERT INTO files VALUES (?1,'zlib',?2)",
            params![MAP, zipped],
        )
        .unwrap();
        db.execute(
            "INSERT INTO files VALUES ('o.-1.-1',NULL,?1)",
            [fs::read(f.0.join("o.-1.-1")).unwrap()],
        )
        .unwrap();
    }
    fs::remove_dir_all(f.0.join("maps")).unwrap();
    fs::remove_file(f.0.join("o.-1.-1")).unwrap();
    let before = fs::read(&path).unwrap();
    assert_eq!(serde_json::to_value(f.load().unwrap()).unwrap(), expected);
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(fs::read_dir(&f.0).unwrap().count(), 3);
    fs::write(f.0.join("map.sqlite3-wal"), b"pending").unwrap();
    assert!(f.load().is_err());
    fs::remove_file(f.0.join("map.sqlite3-wal")).unwrap();
    for (codec, blob) in [
        ("gzip", vec![0]),
        ("zlib", vec![0]),
        (
            "zlib",
            compress_to_vec_zlib(&vec![0; 8 * 1024 * 1024 + 1], 1),
        ),
        ("zlib", vec![0; 8 * 1024 * 1024 + 1]),
    ] {
        Connection::open(&path)
            .unwrap()
            .execute(
                "UPDATE files SET compression=?1,data=?2 WHERE path=?3",
                params![codec, blob, MAP],
            )
            .unwrap();
        assert!(f.load().is_err());
    }
}
fn in_atmosphere(save: &BnSave) -> World<'static> {
    let mut world = start(save);
    world.enable_settlement(save.calendar()).unwrap();
    world.enable_environment(save.calendar(), 42).unwrap();
    world
}

/// The same import as release 0.209.0 wrote it, before fire burned fuel.
fn before_fire_fuel(save: &BnSave) -> BnSave {
    let mut raw = serde_json::to_value(save).unwrap();
    rewind(&mut raw, "0.209.0");
    serde_json::from_value(raw).unwrap()
}

fn powered_map() -> Value {
    let mut input = map();
    input[0]["furniture"] = json!([[7, 5, "f_chair"], [7, 6, "f_battery"], [8, 6, "f_battery"]]);
    input[0]["active_furniture"] = json!([
        [7,6], ["battery",{"last_updated":50, "stored":734, "max_stored":10000}],
        [8,6], ["battery",{"stored":1266, "max_stored":10000}], [7,5], [null]
    ]);
    input[0]["fields"] = json!([
        8,7,["fd_fungal_haze",1,0, "fd_web",2,7],
        6,6,["fd_blood",1,3, {"electricity_conducted":false},
            "fd_fire",2,-133, "fd_smoke",1,15,{}],
        4,7,["fd_nuke_gas",1,11, "fd_toxic_gas",3,7]
    ]);
    input
}

/// Native ages already describe the saved intensity. Check a fuelled fire,
/// a co-located cloud and two partly charged banks after removing the source.
#[test]
fn native_fields_and_storage_are_live_after_reload() {
    use crt_core::FieldKind::*;
    let f = Files::new();
    f.map(&powered_map());
    let save = f.load().unwrap();
    assert!(save.includes_conditions());
    assert!(save
        .warnings()
        .iter()
        .all(|w| !w.contains("Unsupported field")));
    let info = save.world_info().unwrap();
    assert_eq!(info["fields"], 7);
    assert_eq!(info["batteries"], 2);
    assert_eq!(info["stored_kj"], 2000);
    drop(f);
    let save: BnSave = serde_json::from_slice(&serde_json::to_vec(&save).unwrap()).unwrap();
    let mut older = in_atmosphere(&before_fire_fuel(&save));
    older.advance_time(6000).unwrap();
    let burning = Point { x: 66, y: 66 };
    assert_eq!(older.signed_field_age_at(burning, Fire), Some(-73));
    let mut w = in_atmosphere(&save);
    assert_eq!(w.grid().unwrap().capacity_kj, 20000);
    assert_eq!(w.grid().unwrap().stored_kj, 2000);
    for (x, y, kind, n, age) in [
        (66, 66, Fire, 2, -133),
        (66, 66, Smoke, 1, 15),
        (64, 67, NuclearGas, 1, 11),
        (64, 67, ToxicGas, 3, 7),
        (68, 67, Web, 2, 7),
        (68, 67, FungalHaze, 1, 0),
        (66, 66, Blood, 1, 3),
    ] {
        let at = Point { x, y };
        assert_eq!(w.field_at(at, kind), n);
        assert_eq!(w.signed_field_age_at(at, kind), Some(age));
        assert_eq!(w.field_age_at(at, kind), Some(age.max(0) as u32));
    }
    let snapshot = w.snapshot().unwrap();
    let mut resumed = in_atmosphere(&save);
    resumed
        .restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert_eq!(resumed.grid(), w.grid());
    for world in [&mut w, &mut resumed] {
        // The zombie of the save would kill the survivor within a minute,
        // and time ends with that blow.
        world.advance_time(3000).unwrap();
        assert!(world.hp() > 0);
        let age = world
            .signed_field_age_at(Point { x: 66, y: 66 }, Fire)
            .unwrap();
        // As in BN, the wooden floor under the fire gives 2 s of fuel one
        // second in three, and in the others the fire ages by 10 per level.
        assert_eq!(age, 441);
    }
    assert_eq!(
        serde_json::to_value(w.snapshot().unwrap()).unwrap(),
        serde_json::to_value(resumed.snapshot().unwrap()).unwrap()
    );
    let mut continued = in_atmosphere(&save);
    continued
        .restore_snapshot(&resumed.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(continued.grid(), resumed.grid());
}

/// BN writes the damage of a fire into an item as `burnt`. Import it from the
/// ground, save and reload. An import of release 0.209.0 cannot hold it.
#[test]
fn a_burnt_item_keeps_its_damage_through_a_save() {
    let f = Files::new();
    let mut input = map();
    input[0]["items"] = json!([6, 5, [{"typeid":"2x4","burnt":3}]]);
    f.map(&input);
    let save = f.load().unwrap();
    let mut w = in_atmosphere(&save);
    let id = w
        .instances()
        .find(|it| w.item_id(it.kind) == "2x4")
        .unwrap()
        .id;
    assert_eq!(w.burnt(id), 3);
    let snapshot = w.snapshot().unwrap();
    w.restore_snapshot(&snapshot, |_| unreachable!()).unwrap();
    assert_eq!(w.burnt(id), 3);
    let mut raw = serde_json::to_value(&save).unwrap();
    rewind(&mut raw, "0.209.0");
    let refused = serde_json::from_value::<BnSave>(raw)
        .map_err(anyhow::Error::from)
        .and_then(|old| old.validate().map(|()| old));
    assert!(refused.is_err());
}

/// Native sparks can predate the start of decay. Import the old numeric id
/// without the spell or hazard rules and resume while the age is negative.
#[test]
fn native_sparks_keep_their_delay_without_a_spell_pack() {
    use crt_core::FieldKind::Electricity;
    let f = Files::new();
    let mut input = map();
    input[0]["version"] = json!(29);
    input[0]["fields"] = json!([7, 5, [19, 1, -2]]);
    f.map(&input);
    let save = f.load().unwrap();
    drop(f);
    let mut w = in_atmosphere(&save);
    let at = Point { x: 67, y: 65 };
    assert_eq!(w.signed_field_age_at(at, Electricity), Some(-2));
    w.advance_time(100).unwrap();
    assert_eq!(w.signed_field_age_at(at, Electricity), Some(-1));
    let mut restored = in_atmosphere(&save);
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    for world in [&mut w, &mut restored] {
        world.advance_time(299).unwrap();
        assert_eq!(world.signed_field_age_at(at, Electricity), Some(1));
        world.advance_time(1).unwrap();
        assert_eq!(world.field_at(at, Electricity), 0);
    }
}

/// Version 29 submaps use numeric field ids. Resolve the local catalog
/// before saving and keep even a mature cloud until its first live update.
#[test]
fn legacy_field_ids_resolve_to_the_same_native_kinds() {
    let f = Files::new();
    let mut input = powered_map();
    f.map(&input);
    let expected = serde_json::to_value(f.load().unwrap()).unwrap();
    input[0]["version"] = json!(29);
    input[0]["fields"] = json!([
        4,
        7,
        [13, 3, 7, 15, 1, 11],
        6,
        6,
        [1, 1, 3, 10, 2, -133, 12, 1, 15],
        8,
        7,
        [5, 2, 7, 40, 1, 0]
    ]);
    f.map(&input);
    let saved = serde_json::to_value(f.load().unwrap()).unwrap();
    assert_eq!(
        expected["nearby"]["conditions"],
        saved["nearby"]["conditions"]
    );
    input[0]["fields"] = json!([6, 6, [12, 1, 2147483647]]);
    f.map(&input);
    let save = f.load().unwrap();
    let mut live = in_atmosphere(&save);
    let here = Point { x: 66, y: 66 };
    assert_eq!(live.field_at(here, crt_core::FieldKind::Smoke), 1);
    let mut restored = in_atmosphere(&save);
    restored
        .restore_snapshot(&live.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    live.advance_time(6000).unwrap();
    assert_eq!(live.field_at(here, crt_core::FieldKind::Smoke), 0);
}

/// A row must belong to a saved square, and a battery must match its
/// physical furniture. Exercise both the raw stream and the normalized save.
#[test]
fn malformed_field_streams_and_impossible_banks_are_rejected() {
    let f = Files::new();
    for (key, value) in [
        ("fields", json!([6, 6])),
        ("fields", json!([12, 6, ["fd_fire", 2, 1]])),
        ("fields", json!([6, 6, []])),
        ("fields", json!([6, 6, ["fd_smoke", 1]])),
        ("fields", json!([6, 6, ["fd_fire", 4, -3]])),
        ("fields", json!([6, 6, ["fd_fire", 0, 2]])),
        ("fields", json!([6, 6, [10, 2, 0, "fd_fire", 2, -1]])),
        ("fields", json!([6, 6, [12, 1, 0], 6, 6, [10, 2, 0]])),
        ("fields", json!([6,6,[12,1,0,{"electricity_conducted":42}]])),
        ("fields", json!([6, 6, [12, 1, -2147483649_i64]])),
        ("active_furniture", json!([[7, 6]])),
        (
            "active_furniture",
            json!([[7,6],["battery",{"stored":10001,"max_stored":10000}]]),
        ),
        (
            "active_furniture",
            json!([[7,6],["battery",{"stored":1,"max_stored":100}]]),
        ),
        (
            "active_furniture",
            json!([[7,5],["battery",{"stored":1,"max_stored":10000}]]),
        ),
        (
            "active_furniture",
            json!([[7,6],["battery",{"max_stored":10000}]]),
        ),
        ("active_furniture", json!([[7, 6], [null], [7, 6], [null]])),
    ] {
        let mut input = powered_map();
        input[0][key] = value;
        f.map(&input);
        assert!(f.load().is_err(), "{key} {}", input[0][key]);
    }
    f.map(&powered_map());
    let valid = f.load().unwrap();
    for key in ["fields", "batteries"] {
        let mut body = serde_json::to_value(&valid).unwrap();
        body["nearby"]["conditions"][key][0]["position"] = json!({"x":0,"y":0});
        let forged: BnSave = serde_json::from_value(body).unwrap();
        assert!(forged.validate().is_err());
    }
    let initial = in_atmosphere(&valid).snapshot().unwrap();
    let mut body = serde_json::to_value(&valid).unwrap();
    body["nearby"]["conditions"]["batteries"][0]["stored"] = json!(735);
    let changed: BnSave = serde_json::from_value(body).unwrap();
    let mut current = in_atmosphere(&changed);
    assert!(current
        .restore_snapshot(&initial, |_| unreachable!())
        .is_err());
}

/// Corrupt the live values without touching the baseline. Reject a free
/// charge and a longer delay, then restore the original into the same world.
#[test]
fn live_native_state_cannot_acquire_energy_or_extra_fire_delay() {
    let f = Files::new();
    f.map(&powered_map());
    let save = f.load().unwrap();
    // A fire that burns fuel may store any age of BN, an older one may not.
    refuses_forged_state(&save, -2_147_483_649);
    refuses_forged_state(&before_fire_fuel(&save), -134);
}

fn refuses_forged_state(save: &BnSave, fire_age: i64) {
    let mut w = in_atmosphere(save);
    let baseline = w.snapshot().unwrap();
    let original = serde_json::to_value(&baseline).unwrap();
    for (path, value) in [
        ("/settlement/zones/valley/stored_kj", json!(2001)),
        ("/environment/here/7986/fd_fire/age", json!(fire_age)),
        ("/environment/here/7986/fd_smoke/age", json!(-1)),
        ("/environment/here/7986/fd_fire/intensity", json!(4)),
    ] {
        let mut altered = original.clone();
        *altered.pointer_mut(path).unwrap() = value;
        let snapshot = serde_json::from_value(altered).unwrap();
        assert!(
            w.restore_snapshot(&snapshot, |_| unreachable!()).is_err(),
            "{path}"
        );
        assert_eq!(
            serde_json::to_value(w.snapshot().unwrap()).unwrap(),
            original
        );
    }
    w.restore_snapshot(&baseline, |_| unreachable!()).unwrap();
}

/// Move the last seven kJ through a real charger. Reloading must not
/// replenish the grid or turn a second rejected charge into a free action.
#[test]
fn charging_from_an_imported_bank_spends_its_saved_reserve_once() {
    use crt_core::{Action, Outcome};
    let f = Files::new();
    let mut input = map();
    input[0]["furniture"] = json!([[5, 6, "f_charger"], [6, 6, "f_battery"]]);
    input[0]["active_furniture"] = json!([
        [6,6],["battery",{"stored":7,"max_stored":10000}],
        [5,6],["charger",{"power":60,"last_updated":0}]
    ]);
    f.map(&input);
    let save = f.load().unwrap();
    let begin = || {
        let mut world = in_atmosphere(&save);
        let cell = world
            .give_starting_item(data().item_kind("light_battery_cell").unwrap())
            .unwrap();
        world.set_initial_charge(cell, 0).unwrap();
        (world, cell)
    };
    let (mut w, id) = begin();
    assert_eq!(w.grid().unwrap().chargers, 1);
    assert_eq!(
        w.apply(Action::Charge { id, amount: 10 }),
        Outcome::Charged(7)
    );
    let (mut resumed, copy) = begin();
    assert_eq!(copy, id);
    resumed
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(resumed.grid().unwrap().stored_kj, 0);
    assert_eq!(resumed.battery(copy).unwrap().charges, 7);
    assert_eq!(
        resumed.apply(Action::Charge { id, amount: 1 }),
        Outcome::NoCharger
    );
    assert_eq!(resumed.battery(copy).unwrap().charges, 7);
    assert_eq!(resumed.elapsed_moves(), w.elapsed_moves());
}

fn native_column() -> Files {
    let files = Files::new();
    let mut top = map();
    top[0]["terrain"] = json!([["t_floor", 65], "t_stairs_down", ["t_floor", 78]]);
    files.map(&top);
    let mut cellar = map();
    cellar[0]["coordinates"] = json!([-1, -1, -1]);
    cellar[0]["temperature"] = json!(-18);
    cellar[0]["terrain"] = json!([["t_floor", 66], "t_stairs_up", ["t_floor", 77]]);
    cellar[0]["fields"] = json!([7, 5, ["fd_smoke", 1, -90]]);
    cellar[0]["furniture"] = json!([[8, 5, "f_battery"]]);
    cellar[0]["active_furniture"] = json!([[8,5],["battery",{"stored":734,"max_stored":10000}]]);
    fs::create_dir_all(files.0.join("maps/-1.-1.-1")).unwrap();
    fs::write(
        files.0.join("maps/-1.-1.-1/-1.-1.-1.map"),
        cellar.to_string(),
    )
    .unwrap();
    let read = |name: &str| -> Value {
        serde_json::from_str(
            fs::read_to_string(files.0.join(name))
                .unwrap()
                .split_once('\n')
                .unwrap()
                .1,
        )
        .unwrap()
    };
    let mut overmap = read("o.-1.-1");
    overmap["layers"][9] = json!([["solid_rock", 32399], ["basement", 1]]);
    overmap["npcs"][0]["abs_pos"][2] = json!(-1);
    files.write("o.-1.-1", overmap);
    let mut player = read("test.sav");
    player["active_monsters"][0]["pos_abs"][2] = json!(-1);
    files.write("test.sav", player);
    files
}
fn layered(save: &BnSave) -> World<'static> {
    let mut w = save.build_nearby(data()).unwrap();
    w.import_bn_save(save).unwrap();
    w.enable_settlement(save.calendar()).unwrap();
    w.enable_environment(save.calendar(), 81).unwrap();
    w.enable_lifecycle(81).unwrap();
    w.enable_senses(save.calendar()).unwrap();
    w.enable_layered_floors(None).unwrap();
    w.enable_vehicles(data().vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    save.populate_nearby(&mut w).unwrap();
    w.populate_residents(None, 81).unwrap();
    w.finish_start_observation().unwrap();
    w
}

/// A BN import can prepare both maps before enabling traps. Saving on
/// either floor must bind its own trap layout and keep the other unknown.
#[test]
fn trap_survey_can_follow_native_floor_import() {
    use crt_core::overmap::Vertical;
    let files = native_column();
    let lower = files.0.join("maps/-1.-1.-1/-1.-1.-1.map");
    let mut row: Value = serde_json::from_slice(&fs::read(&lower).unwrap()).unwrap();
    row[0]["traps"] = json!([[0, 0, "tr_beartrap"]]);
    fs::write(lower, row.to_string()).unwrap();
    let save = files.load().unwrap();
    drop(files);
    let start = || {
        let mut w = layered(&save);
        w.enable_traps(81).unwrap();
        w
    };
    let mut w = start();
    assert_eq!(w.known_traps().count(), 0);
    let above = w.snapshot().unwrap();
    w.travel_native(Vertical::Down).unwrap();
    assert_eq!(w.map().initial_traps()[0].id, "tr_beartrap");
    let below = w.snapshot().unwrap();
    let mut other = start();
    other.restore_snapshot(&below, |_| unreachable!()).unwrap();
    assert_eq!(other.active_zone(), "bn/-1");
    assert_eq!(
        other.map().initial_traps()[0].position,
        Point { x: 60, y: 60 }
    );
    let mut other = start();
    other.restore_snapshot(&above, |_| unreachable!()).unwrap();
    assert_eq!(other.active_zone(), "valley");
    assert!(other.map().initial_traps().is_empty());
}

/// Load both saved maps before deleting the original. Landing one tile
/// east must retain signed coordinates, climate, owner, cargo and floor data.
#[test]
fn native_floor_round_trip_preserves_state_and_ownership() {
    use crt_core::{overmap::Vertical, FieldKind};
    let files = native_column();
    let save = files.load().unwrap();
    assert_eq!(save.floor_heights(), [-1, 0]);
    drop(files);
    let mut w = layered(&save);
    assert_eq!(w.map().absolute_position(w.player()), Some([-7, -7, 0]));
    assert_eq!(w.grid().unwrap().stored_kj, 0);
    assert_eq!(w.npc(1).unwrap().zone, "bn/-1");
    assert_eq!(
        w.npc(1).unwrap().quest.as_ref().unwrap().deadline,
        Some(80000)
    );
    assert_eq!(w.vehicle(1).unwrap().zone, "valley");
    assert_eq!(w.vehicle(2).unwrap().zone, "bn/-1");
    let cargo = w.vehicle(2).unwrap().cargo[0];
    assert_ne!(cargo, w.vehicle(1).unwrap().cargo[0]);
    assert_eq!(w.item_id(w.cargo_item(cargo).unwrap().kind), "rock");
    assert!(w.can_travel_native(Vertical::Down));
    w.travel_native(Vertical::Down).unwrap();
    assert_eq!(w.elapsed_moves(), 100);
    assert_eq!(w.map().absolute_position(w.player()), Some([-6, -7, -1]));
    assert_eq!(
        save.terrain_on_floor(w.player(), w.elevation()),
        Some("basement")
    );
    assert_eq!(w.level_coord().unwrap().z, -1);
    assert_eq!(w.ambient_light(), 0);
    assert!(w.sheltered(w.player()));
    assert_eq!(w.local_temperature_c(), Some(-4.));
    assert_eq!(w.grid().unwrap().stored_kj, 734);
    assert_eq!(
        w.signed_field_age_at(Point { x: 67, y: 65 }, FieldKind::Smoke),
        Some(-90)
    );
    assert_eq!(w.monsters()[0].hp, 41);
    let mut copy = layered(&save);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    copy.validate_resident_zones().unwrap();
    copy.validate_vehicle_zones().unwrap();
    copy.validate_layered_zones().unwrap();
    assert_eq!(
        serde_json::to_value(copy.snapshot().unwrap()).unwrap(),
        serde_json::to_value(w.snapshot().unwrap()).unwrap()
    );
    copy.travel_native(Vertical::Up).unwrap();
    assert_eq!(
        copy.map().absolute_position(copy.player()),
        Some([-7, -7, 0])
    );
    assert_eq!(copy.grid().unwrap().stored_kj, 0);
    assert!(copy.monsters().is_empty());
    copy.travel_native(Vertical::Down).unwrap();
    assert_eq!(copy.grid().unwrap().stored_kj, 734);
    assert_eq!(copy.vehicle(2).unwrap().cargo, [cargo]);
    assert_eq!(copy.npcs().count(), 1);
}

/// Damaged normalized columns must not allocate unconstrained maps, accept
/// gaps or silently lose a parked vehicle, a floor or its starting data.
#[test]
fn damaged_floor_sets_are_rejected_atomically() {
    let files = native_column();
    let save = files.load().unwrap();
    let initial = layered(&save);
    for (path, val) in [
        ("/floors/0/origin/2", json!(-2)),
        ("/floors/0/origin/0", json!(-96)),
        ("/floors/0/conditions", Value::Null),
        ("/floors/0/actors/residents/0/follows", json!(true)),
    ] {
        let mut v = serde_json::to_value(&save).unwrap();
        *v.pointer_mut(path).unwrap() = val;
        assert!(
            serde_json::from_value::<BnSave>(v)
                .unwrap()
                .validate()
                .is_err(),
            "{path}"
        );
    }
    let mut v = serde_json::to_value(&save).unwrap();
    v["floors"] = json!(vec![v["floors"][0].clone(); 21]);
    assert!(serde_json::from_value::<BnSave>(v)
        .unwrap()
        .validate()
        .is_err());
    let ss = serde_json::to_value(initial.snapshot().unwrap()).unwrap();
    let mut changed = ss.clone();
    changed["vehicles"]["vehicles"][1]["prototype"] = json!("car");
    assert!(layered(&save)
        .restore_snapshot(
            &serde_json::from_value(changed).unwrap(),
            |_| unreachable!()
        )
        .is_err());
    for path in ["/zones", "/vehicles/vehicles", "/community/npcs"] {
        let mut v = ss.clone();
        v.pointer_mut(path).unwrap().as_array_mut().unwrap().pop();
        let mut candidate = layered(&save);
        assert!(
            candidate
                .restore_snapshot(&serde_json::from_value(v).unwrap(), |_| unreachable!())
                .is_err(),
            "{path}"
        );
        assert_eq!(
            serde_json::to_value(candidate.snapshot().unwrap()).unwrap(),
            ss
        );
    }
}

/// A missing counterpart never synthesizes a map. An existing one under
/// a vehicle must also refuse the transition before the player is charged.
#[test]
fn missing_and_blocked_native_landings_are_free() {
    use crt_core::overmap::Vertical;
    let files = native_column();
    let path = files.0.join("maps/-1.-1.-1/-1.-1.-1.map");
    let mut lower: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    lower[0]["vehicles"][0]["posx"] = json!(6);
    lower[0]["vehicles"][0]["posy"] = json!(5);
    fs::write(&path, lower.to_string()).unwrap();
    for missing in [false, true] {
        if missing {
            fs::remove_file(&path).unwrap();
        }
        let save = files.load().unwrap();
        assert_eq!(save.floor_heights().len(), if missing { 1 } else { 2 });
        let mut w = layered(&save);
        let before = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        assert!(!w.can_travel_native(Vertical::Down));
        assert!(!w.can_travel_vertical(Vertical::Down));
        assert!(w.travel_native(Vertical::Down).is_err());
        assert_eq!(serde_json::to_value(w.snapshot().unwrap()).unwrap(), before);
    }
}

/// A two-way ladder must discover both sides. The upper landing is in a
/// different submap of the same overmap tile. No mapgen fallback is available.
#[test]
fn native_ladder_joins_both_sides_and_respects_tile_boundaries() {
    use crt_core::overmap::Vertical;
    let files = native_column();
    let mut center = map();
    center[0]["terrain"] = json!([["t_floor", 65], "t_ladder_up_down", ["t_floor", 78]]);
    files.map(&center);
    let dir = files.0.join("maps/-1.-1.1");
    fs::create_dir_all(&dir).unwrap();
    let top = json!([{"version":30,"coordinates":[-2,-1,1],
        "terrain":[["t_floor",71],"t_stairs_down",["t_floor",72]]}]);
    fs::write(dir.join("-1.-1.1.map"), top.to_string()).unwrap();
    let save = files.load().unwrap();
    assert_eq!(save.floor_heights(), [-1, 0, 1]);
    let mut world = layered(&save);
    assert!(world.can_travel_vertical(Vertical::Down));
    assert!(world.can_travel_vertical(Vertical::Up));
    let destination = crt_core::overmap::Frontier::new(71)
        .travel_vertical(&mut world, &crt_core::MapLibrary::default(), Vertical::Up)
        .unwrap();
    assert_eq!(destination.z, 1);
    assert_eq!(
        world.map().absolute_position(world.player()),
        Some([-13, -7, 1])
    );
    let mut restored = layered(&save);
    restored
        .restore_snapshot(&world.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    for z in [0, -1] {
        restored.travel_native(Vertical::Down).unwrap();
        assert_eq!(restored.elevation(), z);
    }
    fs::remove_file(dir.join("-1.-1.1.map")).unwrap();
    let mut far = top;
    far[0]["coordinates"][0] = json!(-3);
    fs::write(dir.join("-2.-1.1.map"), far.to_string()).unwrap();
    let save = files.load().unwrap();
    assert_eq!(save.floor_heights(), [-1, 0]);
    assert!(!layered(&save).can_travel_vertical(Vertical::Up));
}

/// A new import carries one wave number, and the world built from it plays by
/// that number. Restore the world after one turn, then edit the number in
/// the snapshot: neither an older nor a newer rule set may be loaded.
#[test]
fn an_import_and_its_world_share_one_wave() {
    let save = Files::new().load().unwrap();
    let wave = json!(Wave::CURRENT);
    assert_eq!(serde_json::to_value(&save).unwrap()["wave"], wave);
    assert!(save.in_wave(0));
    let mut w = start(&save);
    assert_eq!(w.wave(), Some(Wave::CURRENT));
    w.advance_time(100).unwrap();
    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert_eq!(saved["wave"], wave);
    let load = |world: &mut World<'static>, raw: Value| -> anyhow::Result<()> {
        let snapshot = serde_json::from_value(raw)?;
        world.restore_snapshot(&snapshot, |_| unreachable!())
    };
    let mut copy = start(&save);
    load(&mut copy, saved.clone()).unwrap();
    assert!(copy.in_wave(0));
    assert_eq!(
        serde_json::to_value(copy.snapshot().unwrap()).unwrap(),
        saved
    );
    let mut missing = saved.clone();
    missing.as_object_mut().unwrap().remove("wave").unwrap();
    let mut null = saved.clone();
    null["wave"] = Value::Null;
    let mut newer = saved.clone();
    newer["wave"] = json!(wave.as_u64().unwrap() + 1);
    for raw in [missing, null, newer] {
        let mut fresh = start(&save);
        let before = serde_json::to_value(fresh.snapshot().unwrap()).unwrap();
        assert!(load(&mut fresh, raw).is_err());
        assert_eq!(
            serde_json::to_value(fresh.snapshot().unwrap()).unwrap(),
            before
        );
    }
}

/// v0.206 wrote no wave. Its import loads as it was written, plays without a
/// wave and never mixes with a new one, neither as a snapshot nor as a
/// character that enters the world of the other release.
#[test]
fn an_import_of_the_last_release_before_the_waves_stays_as_it_was() {
    let new = Files::new().load().unwrap();
    let mut raw = serde_json::to_value(&new).unwrap();
    rewind(&mut raw, "0.206.0");
    let old: BnSave = serde_json::from_value(raw.clone()).unwrap();
    assert!(!old.in_wave(0));
    assert!(raw.get("wave").is_none());
    assert_eq!(serde_json::to_value(&old).unwrap(), raw);
    let (mut before, mut after) = (start(&old), start(&new));
    before.advance_time(100).unwrap();
    after.advance_time(100).unwrap();
    assert!(!before.in_wave(0));
    let (a, b) = (before.snapshot().unwrap(), after.snapshot().unwrap());
    assert!(serde_json::to_value(&a).unwrap().get("wave").is_none());
    start(&old)
        .restore_snapshot(&a, |_| unreachable!())
        .unwrap();
    assert!(start(&old)
        .restore_snapshot(&b, |_| unreachable!())
        .is_err());
    assert!(start(&new)
        .restore_snapshot(&a, |_| unreachable!())
        .is_err());

    let mut w = new.build_nearby(data()).unwrap();
    let error = w.import_bn_save(&old).unwrap_err();
    assert!(error.to_string().contains("older rules"), "{error:#}");
    assert!(w.survivor().is_none());

    // No release wrote a wave without every mark that came before it.
    let mut mixed = serde_json::to_value(&new).unwrap();
    mixed
        .as_object_mut()
        .unwrap()
        .remove("death_blasts")
        .unwrap();
    let mixed: BnSave = serde_json::from_value(mixed).unwrap();
    let error = mixed.validate().unwrap_err();
    assert!(
        error.to_string().contains("invalid BN wave revision"),
        "{error:#}"
    );
}

/// Earlier normalized saves encoded only the start map. They must retain
/// the old simulation elevation even if the BN survivor came from upstairs.
#[test]
fn older_neighborhoods_keep_their_original_single_floor_simulation() {
    let files = Files::new();
    let mut old = serde_json::to_value(files.load().unwrap()).unwrap();
    rewind(&mut old, "0.134.0");
    old.as_object_mut().unwrap().remove("floors").unwrap();
    old.as_object_mut().unwrap().remove("wiring").unwrap();
    old["nearby"]["origin"][2] = json!(3);
    old["position"][2] = json!(3);
    let save: BnSave = serde_json::from_value(old).unwrap();
    assert!(!save.includes_native_provision());
    assert!(!save.includes_native_records());
    let mut w = layered(&save);
    assert!(!w.garment_sizing_enabled());
    assert_eq!(w.elevation(), 0);
    assert_eq!(w.map().absolute_position(w.player()), None);
    assert_eq!(save.world_position(w.player()), Some([-7, -7, 3]));
    assert!(save.world_info().unwrap().get("floors").is_none());
    assert_eq!(w.visited_zones().count(), 1);
    w.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
}

/// Submap trap rows use local x and y before the string id. Check both
/// negative-world translation and restore after the native files are gone.
#[test]
fn imported_traps_keep_their_location_and_reject_bad_rows() {
    let files = Files::new();
    let mut row = map();
    for traps in [
        json!([[0, 0, "tr_null"]]),
        json!([[1, 1, "tr_no_such_trap"]]),
        json!([[1, 1, "tr_beartrap"], [1, 1, "tr_pit"]]),
        json!([[12, 3, "tr_can_alarm"]]),
        json!([[2, 12, "tr_glass"]]),
        json!([1, 2, "tr_glass"]),
    ] {
        row[0]["traps"] = traps;
        files.map(&row);
        assert!(files.load().is_err(), "{}", row[0]["traps"]);
    }
    row[0]["traps"] = json!([[11, 3, "tr_can_alarm"], [1, 0, "tr_landmine_buried"]]);
    files.map(&row);
    let save = files.load().unwrap();
    assert_eq!(save.world_info().unwrap()["traps"], 2);
    let bytes = serde_json::to_vec(&save).unwrap();
    drop(files);
    let reloaded: BnSave = serde_json::from_slice(&bytes).unwrap();
    let world = start(&reloaded);
    let traps = world.map().initial_traps();
    assert_eq!(traps.len(), 2);
    assert_eq!(traps[0].id, "tr_can_alarm");
    assert_eq!(
        reloaded.world_position(traps[0].position),
        Some([-1, -9, 0])
    );
    assert_eq!(traps[1].id, "tr_landmine_buried");
    assert_eq!(
        reloaded.world_position(traps[1].position),
        Some([-11, -12, 0])
    );
}

/// BN uses the x coordinate first inside each row, even across negative
/// submap boundaries. Check two asymmetric cells in the native and CRT saves.
#[test]
fn ground_radiation_runs_follow_rows_not_columns() {
    let files = Files::new();
    let mut row = map();
    let missing = files.load().unwrap();
    row[0]["radiation"] = json!([0, 144]);
    files.map(&row);
    assert_eq!(
        serde_json::to_value(files.load().unwrap()).unwrap(),
        serde_json::to_value(missing).unwrap()
    );
    row[0]["radiation"] = json!([0, 14, 612, 1, 0, 50, 88, 1, 0, 78]);
    files.map(&row);
    let save = files.load().unwrap();
    let bytes = serde_json::to_vec(&save).unwrap();
    drop(files);
    let save: BnSave = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        save.world_info().unwrap()["irradiated_squares"],
        json!({"0":2})
    );
    let mut w = in_atmosphere(&save);
    w.enable_radiation(37).unwrap();
    assert_eq!(w.radiation_at(w.player()), Some(88));
    assert_eq!(w.radiation_at(Point { x: 62, y: 61 }), Some(612));
    assert_eq!(w.radiation_at(Point { x: 61, y: 62 }), Some(0));
    assert_eq!(w.exposure().unwrap().radiation, 37);
    let live = w.snapshot().unwrap();
    let mut body = serde_json::to_value(&save).unwrap();
    body["nearby"]["chunks"][0]["radiation"][2] = json!(611);
    let changed: BnSave = serde_json::from_value(body).unwrap();
    let mut world = in_atmosphere(&changed);
    world.enable_radiation(37).unwrap();
    assert!(world.restore_snapshot(&live, |_| unreachable!()).is_err());
    assert_eq!(world.radiation_at(Point { x: 62, y: 61 }), Some(611));
}

/// Reject incomplete or excessive arrays before expanding a run, and
/// recheck the same limits when the values come from a saved CRT origin.
#[test]
fn bad_radiation_pairs_never_reach_a_live_map() {
    let files = Files::new();
    let mut row = map();
    let mut baseline = serde_json::to_value(files.load().unwrap()).unwrap();
    for bad in [
        json!([]),
        json!(null),
        json!([0]),
        json!([9, 144, 0]),
        json!([3, 0, 9, 144]),
        json!([2, 143]),
        json!([1, 145]),
        json!([8, -1]),
        json!([-1, 144]),
        json!([u32::MAX, 144]),
        json!([8, u32::MAX]),
        json!(vec![1; 290]),
    ] {
        row[0]["radiation"] = bad.clone();
        files.map(&row);
        assert!(files.load().is_err(), "{bad}");
        if bad == json!([]) {
            continue;
        }
        baseline["nearby"]["chunks"][0]["radiation"] = bad.clone();
        if let Ok(forged) = serde_json::from_value::<BnSave>(baseline.clone()) {
            assert!(forged.validate().is_err(), "{bad}");
        }
    }
    baseline["nearby"]["chunks"][0]["radiation"] = json!([0, 144]);
    assert!(serde_json::from_value::<BnSave>(baseline)
        .unwrap()
        .validate()
        .is_err());
}

fn actors(files: &Files, monsters: Value) {
    let text = fs::read_to_string(files.0.join("test.sav")).unwrap();
    let mut raw: Value = serde_json::from_str(text.split_once('\n').unwrap().1).unwrap();
    raw["active_monsters"] = monsters;
    files.write("test.sav", raw);
}

fn tactical(save: &BnSave) -> World<'static> {
    let mut world = save.build_nearby(data()).unwrap();
    world.import_bn_save(save).unwrap();
    world.enable_monster_tactics().unwrap();
    world.enable_advanced_tactics().unwrap();
    world.enable_combat_effects().unwrap();
    world.enable_lifecycle(81).unwrap();
    world
        .enable_vehicles(data().vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    save.populate_nearby(&mut world).unwrap();
    world
}

/// BN writes null for the birth clock and the time limit of a monster that has
/// neither. Every world with monsters has such records, so they must load.
#[test]
fn a_monster_without_birth_clock_or_time_limit_loads() {
    let files = Files::new();
    actors(
        &files,
        json!([{
            "typeid":"mon_zombie","pos_abs":[-6,-6,0],"hp":41,
            "reproduces":false,"baby_timer":null,"summon_time_limit":null
        }]),
    );
    assert_eq!(tactical(&files.load().unwrap()).monsters().len(), 1);
}

/// BN dates an animal long before the import, so its next young can be due at
/// once. A save made after that date is known must open again.
#[test]
fn an_imported_birth_date_survives_a_save() {
    let files = Files::new();
    actors(
        &files,
        json!([{
            "typeid":"mon_chicken","pos_abs":[-6,-6,0],"hp":8,
            "reproduces":true,"baby_timer":1
        }]),
    );
    let save = files.load().unwrap();
    let mut w = tactical(&save);
    w.advance_time(100).unwrap();
    let snapshot = w.snapshot().unwrap();
    let saved = serde_json::to_value(&snapshot).unwrap();
    let dates = &saved["features"]["breeding"]["next"];
    assert!(dates.as_object().is_some_and(|d| !d.is_empty()), "{dates}");
    let mut copy = tactical(&save);
    copy.restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert_eq!(
        serde_json::to_value(copy.snapshot().unwrap()).unwrap(),
        saved
    );
}

/// BN saves the mods that are sewn into a garment as tags of the item. They
/// must reach the new world and its save, or the garment loses protection.
#[test]
fn a_garment_keeps_the_mods_sewn_into_it() {
    let files = native_column();
    edit_native(&files, "test.sav", |s| {
        s["player"]["worn"] = json!([
            {"typeid":"backpack"},
            {"typeid":"jeans","item_tags":["leather_padded","furred","FIT"]}
        ]);
    });
    let mods = |w: &World<'_>| {
        let id = |id: &str| {
            w.instances()
                .find(|it| w.item_id(it.kind) == id)
                .unwrap()
                .id
        };
        assert_eq!(w.clothing_mods_of(id("backpack")).len(), 0);
        w.clothing_mods_of(id("jeans"))
            .iter()
            .map(|m| m.flag.clone())
            .collect::<Vec<_>>()
    };
    let save = files.load().unwrap();
    let w = layered(&save);
    assert_eq!(mods(&w), ["furred", "leather_padded"]);
    let mut again = layered(&save);
    again
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(mods(&again), ["furred", "leather_padded"]);
}

/// A stopped zombie cannot spend its movement credit. Its attack deadlines
/// and blood loss continue while stunned, including across a real restore.
#[test]
fn native_monster_clocks_survive_restore_and_attack_disabling() {
    use crt_core::SpecialAttack::{Bite, Grab, Scratch};
    let files = Files::new();
    actors(
        &files,
        json!([{
            "typeid":"mon_zombie","pos_abs":[-6,-6,0],"hp":41,"speed":73,"moves":70,
            "effects":{"stunned":{"12":{"bp":"num_bp","eff_type":"stunned","duration":7,"intensity":1}},
                "bleed":{"12":{"bp":"num_bp","eff_type":"bleed","duration":303,"intensity":2}}},
            "special_attacks":{"GRAB":{"cooldown":0,"enabled":false},"bite":{"cooldown":4,"enabled":true},
                "scratch":{"cooldown":18,"enabled":true}}
        }]),
    );
    let save = files.load().unwrap();
    drop(files);
    let mut w = tactical(&save);
    w.advance_time(200).unwrap();
    let m = &w.monsters()[0];
    assert_eq!(m.native_speed(), Some(73));
    assert_eq!(m.stunned_until(), 700);
    assert_eq!(m.special_ready_at(Bite), Some(400));
    assert_eq!(m.special_ready_at(Scratch), Some(1800));
    assert_eq!((m.bleeding, m.bleed_seconds), (2, 301));
    assert!(m.special_disabled(Grab));
    assert_eq!(w.last_special_attack(), None);
    let mut copy = tactical(&save);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(copy.monsters(), w.monsters());
    copy.advance_time(600).unwrap();
    assert_eq!(copy.last_special_attack(), None);
    copy.advance_time(100).unwrap();
    assert_eq!(copy.last_special_attack(), Some(Bite));
    assert!(!copy.grabbed());
}

/// Actual carried items drop even when extra generated loot is disabled.
/// The revived slot must not recreate cargo from the original BN record.
#[test]
fn native_monster_inventory_drops_once_even_after_revival() {
    let files = Files::new();
    actors(
        &files,
        json!([{
            "typeid":"mon_zombie","pos_abs":[-10,-10,0],"hp":1,"speed":73,
            "effects":{"stunned":{"12":{"bp":"num_bp","eff_type":"stunned","duration":100,"intensity":1}},
                "bleed":{"12":{"bp":"num_bp","eff_type":"bleed","duration":100,"intensity":3}}},
            "inv":[{"typeid":"bat","damaged":2000}],"no_extra_death_drops":true,
            "battery_item":{"typeid":"light_battery_cell","contents":{"items":[{"typeid":"battery","charges":42}]}}
        }]),
    );
    let save = files.load().unwrap();
    drop(files);
    let mut w = tactical(&save);
    let clubs = |w: &World| {
        w.instances()
            .filter(|it| w.item_id(it.kind) == "bat")
            .collect::<Vec<_>>()
    };
    assert!(clubs(&w).is_empty());
    assert!(w.monsters()[0].death_loot().is_empty());
    for _ in 0..100 {
        w.advance_time(100).unwrap();
        if w.monsters().is_empty() {
            break;
        }
    }
    assert_eq!(w.kills(), 1);
    let drops = clubs(&w);
    assert_eq!(drops.len(), 1);
    // Only the bat and the cell in the battery slot, with its charge and corpse.
    let body = drops[0].position;
    assert!(w.instances().filter(|it| it.position == body).count() <= 3);
    assert_eq!(drops[0].position, Some(Point { x: 62, y: 62 }));
    assert_eq!(w.weapon_condition(drops[0].id).unwrap().damage, 2);
    assert!(w
        .instances()
        .any(|it| it.position == drops[0].position
            && w.battery(it.id).is_some_and(|b| b.charges == 42)));
    let mut copy = tactical(&save);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    let deadline = copy.corpses().next().unwrap().revive_at.unwrap();
    copy.advance_time((deadline - copy.elapsed_moves()) as u32)
        .unwrap();
    assert_eq!(copy.monsters()[0].native_speed(), None);
    let mut restored = tactical(&save);
    restored
        .restore_snapshot(&copy.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(clubs(&restored), drops);
    assert_eq!(restored.monsters(), copy.monsters());
}

/// Two robots of the same type remember anger toward different factions.
/// Permanent friends and a scared animal use their own saved dispositions.
#[test]
fn native_faction_memory_and_permanent_friendship_are_individual() {
    use crt_core::MonsterAttitude::{Attack, Flee, Friend, Ignore};
    let files = Files::new();
    actors(
        &files,
        json!([
            {"typeid":"mon_tankbot","pos_abs":[-10,-10,0],"hp":240,"anger":0,"faction_anger":{"player":35}},
            {"typeid":"mon_tankbot","pos_abs":[-9,-10,0],"hp":240,"anger":0,"faction_anger":{"zombie":35}},
            {"typeid":"mon_zombie","pos_abs":[-8,-10,0],"hp":45,"friendly":-1},
            {"typeid":"mon_zombie","pos_abs":[-7,-10,0],"hp":45,"anger":-10,"morale":-20}
        ]),
    );
    let save = files.load().unwrap();
    let w = tactical(&save);
    assert_eq!(
        w.monsters()
            .iter()
            .map(|m| m.attitude(w.player()))
            .collect::<Vec<_>>(),
        [Attack, Ignore, Friend, Flee]
    );
    let mut altered = serde_json::to_value(&save).unwrap();
    altered["nearby"]["actors"]["states"][0]["mood"]["player_anger"] = json!(0);
    let mut other = tactical(&serde_json::from_value(altered).unwrap());
    assert!(other
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .is_err());
}

/// Older neighborhoods have no per-creature state. Reject mixed revisions,
/// expired slots, excess clocks and item injections before accepting a world.
#[test]
fn native_monster_ownership_and_legacy_slots_are_checked() {
    let files = Files::new();
    let normalized = serde_json::to_value(files.load().unwrap()).unwrap();
    let mut old = normalized.clone();
    rewind(&mut old, "0.179.0");
    old.as_object_mut().unwrap().remove("actors");
    old.as_object_mut().unwrap().remove("missions");
    old.as_object_mut().unwrap().remove("wiring");
    assert!(serde_json::from_value::<BnSave>(old.clone())
        .unwrap()
        .validate()
        .is_err());
    old["nearby"]["actors"]
        .as_object_mut()
        .unwrap()
        .remove("states");
    old["nearby"]["actors"]["residents"][0]
        .as_object_mut()
        .unwrap()
        .remove("state");
    let legacy: BnSave = serde_json::from_value(old.clone()).unwrap();
    assert_eq!(serde_json::to_value(&legacy).unwrap(), old);
    assert_eq!(tactical(&legacy).monsters()[0].native_speed(), None);
    for (key, value) in [
        ("position", json!({"x":65,"y":66})),
        ("kind", json!("mon_dog")),
        ("credit", json!(u32::MAX)),
        ("bleeding", json!(1)),
        ("disabled", json!(["howl"])),
        ("cooldowns", json!({"bite":600})),
        (
            "items",
            json!([{"id":"missing","count":1,"contents":[],"flags":[]}]),
        ),
    ] {
        let mut damaged = normalized.clone();
        damaged["nearby"]["actors"]["states"][0][key] = value;
        let save: BnSave = serde_json::from_value(damaged).unwrap();
        assert!(save.build_nearby(data()).is_err(), "{key}");
    }
}

fn outfit(files: &Files, change: impl FnOnce(&mut Value)) {
    let text = fs::read_to_string(files.0.join("o.-1.-1")).unwrap();
    let mut raw: Value = serde_json::from_str(text.split_once('\n').unwrap().1).unwrap();
    let n = &mut raw["npcs"][0];
    n["sleep_deprivation"] = json!(86);
    n["stored_calories"] = json!(16000);
    n["stomach"] = json!({"calories":240});
    n["thirst"] = json!(48);
    n["fatigue"] = json!(250);
    n["op_of_u"] = json!({"owed":4830});
    n["weapon"] = json!({"typeid":"bat","damaged":2000});
    n["worn"] = json!([{"typeid":"jacket_leather","damaged":1000}]);
    n["inv"] = json!([{"typeid":"hammer"},{"typeid":"light_battery_cell",
        "contents":{"items":[{"typeid":"battery","charges":42}]}}]);
    change(n);
    files.write("o.-1.-1", raw);
}

/// A resident's signed balance offsets the hand-in exactly once. Without a
/// shop its tool stays with the equipment and the part-used battery.
#[test]
fn native_resident_debt_and_equipment_survive_turns_and_hand_in() {
    for balance in [-2300, 4830] {
        let f = Files::new();
        outfit(&f, |n| n["op_of_u"]["owed"] = json!(balance));
        let save = f.load().unwrap();
        let mut w = start(&save);
        let n = w.npc(1).unwrap();
        assert_eq!(n.balance(), balance);
        assert_eq!(n.needs.hunger, 1260);
        assert_eq!(
            (n.needs.thirst, n.needs.fatigue, n.needs.sleep_deprivation),
            (48, 250, 86)
        );
        assert!(n.stock.is_empty());
        let gear = n.gear.clone().unwrap();
        assert_eq!(gear.ids().count(), 4);
        assert_eq!(
            w.item_id(w.cargo_item(gear.carried[0]).unwrap().kind),
            "hammer"
        );
        assert_eq!(
            w.item_id(w.cargo_item(gear.weapon.unwrap()).unwrap().kind),
            "bat"
        );
        assert!(gear
            .ids()
            .all(|id| w.instance(id).is_none() && !w.vehicle(1).unwrap().cargo.contains(&id)));
        w.interact_npc(
            1,
            NpcAction::Complete {
                skills: Default::default(),
            },
        )
        .unwrap();
        let mut copy = start(&save);
        copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        let n = copy.npc(1).unwrap();
        assert_eq!(n.balance(), balance + 150000);
        assert_eq!(n.debt, 0);
        assert_eq!(n.gear.as_ref(), Some(&gear));
        assert!(copy
            .interact_npc(
                1,
                NpcAction::Complete {
                    skills: Default::default()
                }
            )
            .is_err());
    }
}

/// Death on either the current or an unloaded floor must move the same ids
/// to the correct tile. A reload cannot return the gear to a dead resident.
#[test]
fn native_resident_equipment_drops_on_the_correct_floor() {
    use crt_core::{overmap::Vertical, Action, Direction, Outcome};
    for parked in [false, true] {
        let f = if parked {
            native_column()
        } else {
            Files::new()
        };
        outfit(&f, |n| {
            if parked {
                n["stored_calories"] = json!(1);
                n["stomach"]["calories"] = json!(0);
            } else {
                n["attitude"] = json!(10);
                n["body"]["torso"]["hp_cur"] = json!(1);
            }
        });
        if !parked {
            // Bare hands at strength 8 bounce off the jacket under npc-defense.
            edit_native(&f, "test.sav", |r| {
                r["player"]["str_max"] = json!(20);
                r["player"]["dex_max"] = json!(20);
            });
        }
        let save = f.load().unwrap();
        let make = || if parked { layered(&save) } else { start(&save) };
        let mut w = make();
        let n = w.npc(1).unwrap();
        let gear = n.gear.clone().unwrap();
        let at = n.position;
        if parked {
            w.advance_time(30000).unwrap();
            assert!(gear.ids().all(|id| w.instance(id).is_none()));
        } else {
            // Under npc-defense, a single strike can be dodged or hit a limb.
            let mut killed = false;
            for _ in 0..32 {
                match w.apply(Action::Step(Direction::West)) {
                    Outcome::Killed => {
                        killed = true;
                        break;
                    }
                    Outcome::Hit | Outcome::Missed => {}
                    other => panic!("unexpected combat outcome: {other:?}"),
                }
            }
            assert!(killed, "resident should fall");
        }
        assert!(w.npc(1).unwrap().gear.is_none());
        let mut copy = make();
        copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        if parked {
            copy.travel_native(Vertical::Down).unwrap();
        }
        assert!(!copy.npc(1).unwrap().alive());
        for id in gear.ids() {
            assert_eq!(copy.instance(id).unwrap().position, Some(at));
            assert!(copy.cargo_item(id).is_none());
        }
        assert_eq!(copy.battery(gear.carried[1]).unwrap().charges, 42);
        assert_eq!(
            copy.weapon_condition(gear.weapon.unwrap()).unwrap().damage,
            2
        );
        assert_eq!(
            copy.instances()
                .filter(|it| copy.item_id(it.kind) == "bat")
                .count(),
            1
        );
    }
}

/// The source vehicle id owns its faction history and cargo. Reject
/// replacement owners, cross-owner gear and duplicate or forged NPC ids.
#[test]
fn native_vehicle_owner_and_item_ownership_are_immutable() {
    let f = Files::new();
    outfit(&f, |_| {});
    let mut raw = map();
    let v = &mut raw[0]["vehicles"][0];
    v["name"] = json!("Road bike");
    v["owner"] = json!("your_followers");
    v["old_owner"] = json!("no_faction");
    v["theft_time"] = json!(83);
    f.map(&raw);
    let save = f.load().unwrap();
    let w = start(&save);
    let v = w.vehicle(1).unwrap();
    let identity = v.identity.as_ref().unwrap();
    assert_eq!(identity.owner.as_deref(), Some("your_followers"));
    assert_eq!(identity.old_owner.as_deref(), Some("no_faction"));
    assert_eq!(identity.theft_time, Some(83));
    let gear = w.npc(1).unwrap().gear.as_ref().unwrap();
    let snapshot = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    for (pointer, replacement) in [
        ("/vehicles/vehicles/0/identity/owner", json!("no_faction")),
        ("/vehicles/vehicles/0/cargo/0", json!(gear.weapon.unwrap())),
        ("/community/npcs/0/gear/worn/0", json!(v.cargo[0])),
        (
            "/community/npcs/0/gear/carried/0",
            json!(gear.weapon.unwrap()),
        ),
        ("/community/npcs/0/gear", Value::Null),
    ] {
        let mut damaged = snapshot.clone();
        *damaged.pointer_mut(pointer).unwrap() = replacement;
        let mut copy = start(&save);
        assert!(
            copy.restore_snapshot(
                &serde_json::from_value(damaged).unwrap(),
                |_| unreachable!()
            )
            .is_err(),
            "{pointer}"
        );
        assert_eq!(
            serde_json::to_value(copy.snapshot().unwrap()).unwrap(),
            snapshot
        );
    }
}

fn edit_native(files: &Files, path: &str, edit: impl FnOnce(&mut Value)) {
    let text = fs::read_to_string(files.0.join(path)).unwrap();
    let mut root: Value = serde_json::from_str(text.split_once('\n').unwrap().1).unwrap();
    edit(&mut root);
    files.write(path, root);
}

fn journal_files() -> Files {
    let files = Files::new();
    edit_native(&files, "test.sav", |root| {
        root["active_monsters"] = json!([]);
        root["kill_tracker"] = json!({"kills":{"mon_zombie":115,"mon_dog":3}});
        let player = &mut root["player"];
        player["active_mission"] = json!(7);
        player["active_missions"] = json!([8, 7, 9, 10, 14, 15, 16, 17]);
        player["completed_missions"] = json!([11]);
        player["failed_missions"] = json!([12]);
        player["followers"] = json!([3, 99]);
        player["inv"] = json!([{"typeid":"badge_deputy"}]);
    });
    edit_native(&files, "o.-1.-1", |o| {
        let n = &mut o["npcs"][0];
        n["chatbin"]["missions_assigned"] = json!([7, 8, 10, 15, 16, 17]);
        n["chatbin"]["mission_selected"] = json!(8);
        n["chatbin"]["missions"] = json!([13]);
        n["op_of_u"] = json!({"trust":9,"fear":-2,"value":7,"anger":3});
        let mut second = n.clone();
        second["id"] = json!(3);
        second["name"] = json!("Companion");
        second["abs_pos"] = json!([-6, -6, 0]);
        second["attitude"] = json!(3);
        second["chatbin"] =
            json!({"first_topic":"TALK_NPC_EVAC_SURVIVOR","missions_assigned":[14]});
        o["npcs"].as_array_mut().unwrap().push(second);
    });
    files.write("master.gsav",json!({
        "factions":[{"id":"no_faction","likes_u":18,"respects_u":-7,"known_by_u":true}],
        "active_missions":[
            {"uid":7,"type_id":"MISSION_GET_ANTIBIOTICS","npc_id":2,"player_id":1,"status":"in_progress","deadline":923},
            {"uid":8,"type_id":"MISSION_GET_DEPUTY_BADGE","npc_id":2,"player_id":1,"status":"in_progress","deadline":0,"item_id":"badge_deputy","item_count":1,"value":150000},
            {"uid":9,"type_id":"MISSION_GET_BLACK_BOX","npc_id":55,"player_id":1,"status":"in_progress","deadline":0},
            {"uid":10,"type_id":"MISSION_MISSING_MOD","npc_id":2,"player_id":1,"status":"in_progress","deadline":0},
            {"uid":11,"type_id":"MISSION_GET_BLACK_BOX","npc_id":2,"player_id":1,"status":"success","deadline":0},
            {"uid":12,"type_id":"MISSION_EVAC_SMOKER_GET_CIGARETTES","npc_id":2,"player_id":1,"status":"failure","deadline":0},
            {"uid":13,"type_id":"MISSION_LEARN_ABOUT_CATTAIL_JELLY","npc_id":2,"player_id":-1,"status":"yet_to_start","deadline":0},
            {"uid":14,"type_id":"MISSION_GET_ANTIBIOTICS","npc_id":3,"player_id":1,"status":"in_progress","deadline":124},
            {"uid":15,"type_id":"MISSION_KILL_100_Z","npc_id":2,"player_id":1,"status":"in_progress","deadline":0,"monster_species":"ZOMBIE","monster_kill_goal":100,"kill_count_to_reach":116},
            {"uid":16,"type_id":"MISSION_GET_DEPUTY_BADGE","npc_id":2,"player_id":1,"status":"in_progress","deadline":0,"target":[9,99,0]},
            {"uid":17,"type_id":"MISSION_GET_ANTIBIOTICS","npc_id":2,"player_id":1,"status":"in_progress","deadline":122}
        ]
    }));
    files
}

/// The avatar and conversation may have different selections. Resolve two
/// jobs for one giver without overwriting another survivor's deadline, and
/// ensure the offered bag is issued only when its particular job is accepted.
#[test]
fn native_mission_instances_preserve_history_and_pay_once() {
    let files = journal_files();
    let avatar = BnSave::load(&files.0.join("test.sav"), data()).unwrap();
    let save = files.load().unwrap();
    drop(files);
    let info = save.mission_info().unwrap();
    assert_eq!(info["avatar"], avatar.mission_info().unwrap()["avatar"]);
    assert_eq!(info["avatar"]["active_mission"], 7);
    assert_eq!(info["contacts"]["2"]["mission_selected"], 8);
    assert_eq!(info["contacts"]["2"]["opinion"]["fear"], -2);
    assert_eq!(info["records"]["11"]["status"], "completed");
    assert_eq!(info["records"]["12"]["status"], "failed");
    for (uid, reason) in [
        ("9", "giver outside imported area"),
        ("10", "unsupported objective"),
        ("16", "world target or scripted progress"),
        ("17", "expired deadline"),
    ] {
        assert_eq!(info["records"][uid]["read_only"], reason);
        assert!(save.warnings().iter().any(|s| s.contains(reason)));
    }
    assert_eq!(save.world_info().unwrap()["assignments"], 4);
    let mut w = start(&save);
    assert_eq!(w.reputation("no_faction").unwrap().likes, 18);
    assert_eq!(w.reputation("no_faction").unwrap().respect, -7);
    assert_eq!(w.npc(2).unwrap().duty, crt_core::community::Duty::Follow);
    let n = w.npc(1).unwrap();
    let relationship = n.native_contact.as_ref().unwrap();
    assert_eq!(
        (
            relationship.trust,
            relationship.fear,
            relationship.value,
            relationship.anger
        ),
        (9, -2, 7, 3)
    );
    assert_eq!(
        (
            relationship.completed,
            relationship.failed,
            relationship.unavailable
        ),
        (1, 1, 3)
    );
    assert!(w.npc(2).unwrap().native_contact.as_ref().unwrap().follower);
    assert_eq!(
        n.quests()
            .map(|q| q.native_uid.unwrap())
            .collect::<Vec<_>>(),
        [7, 8, 15, 13]
    );
    assert_eq!(n.other_quests[1].kills, 99);
    assert_eq!(n.credit, 0);
    let complete = || NpcAction::Complete {
        skills: Default::default(),
    };
    assert!(w.interact_npc_quest(1, 2, complete()).is_err());
    assert!(w.interact_npc_quest(1, 4, complete()).is_err());
    assert_eq!(w.elapsed_moves(), 0);
    let receipt = w.interact_npc_quest(1, 1, complete()).unwrap();
    assert_eq!(receipt.credit, 150000);
    assert!(!w.instances().any(|it| w.item_id(it.kind) == "badge_deputy"));
    assert!(w.interact_npc_quest(1, 1, complete()).is_err());
    assert_eq!(
        w.npc(2).unwrap().quest.as_ref().unwrap().status,
        QuestStatus::Active
    );
    let receipt = w.interact_npc_quest(1, 3, NpcAction::Accept).unwrap();
    assert_eq!(receipt.received.len(), 1);
    assert_eq!(
        w.item_id(w.instance(receipt.received[0]).unwrap().kind),
        "duffelbag"
    );
    assert!(w.interact_npc_quest(1, 3, NpcAction::Accept).is_err());
    assert_eq!(
        w.npc(2).unwrap().quest.as_ref().unwrap().status,
        QuestStatus::Failed
    );
    let receipt = w.interact_npc(1, complete()).unwrap();
    assert_eq!(receipt.credit, 300000);
    let mut resumed = start(&save);
    resumed
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(resumed.npc(1), w.npc(1));
    assert_eq!(resumed.npc(2), w.npc(2));
    assert!(resumed.interact_npc_quest(1, 1, complete()).is_err());
}

/// A saved journal is evidence, not an extra reward source. Reject crossed
/// owners, invented credits, swapped slots and bogus completion progress.
#[test]
fn native_mission_owners_and_progress_must_match_the_source() {
    let files = journal_files();
    let save = files.load().unwrap();
    let w = start(&save);
    let state = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    for (path, value) in [
        ("/community/npcs/0/native_contact/trust", json!(45)),
        ("/community/npcs/0/quest/native_uid", json!(8)),
        ("/community/npcs/0/quest/deadline", json!(80100)),
        (
            "/community/npcs/0/other_quests/0/id",
            json!("MISSION_GET_BLACK_BOX"),
        ),
        ("/community/npcs/0/other_quests/1/kills", json!(100)),
        ("/community/npcs/0/other_quests/2/status", json!("active")),
        ("/community/npcs/0/other_quests", json!([])),
        (
            "/community/npcs/0/completed",
            json!(["MISSION_GET_DEPUTY_BADGE"]),
        ),
    ] {
        let mut s = state.clone();
        *s.pointer_mut(path).unwrap() = value;
        let mut other = start(&save);
        assert!(
            other
                .restore_snapshot(&serde_json::from_value(s).unwrap(), |_| unreachable!())
                .is_err(),
            "{path}"
        );
        assert_eq!(other.npc(1), w.npc(1));
    }
    edit_native(&files, "master.gsav", |m| {
        m["active_missions"][1]["npc_id"] = json!(3)
    });
    assert!(files.load().is_err());
    let files = journal_files();
    edit_native(&files, "test.sav", |s| {
        s["player"]["completed_missions"] = json!([7])
    });
    assert!(files.load().is_err());
    let files = journal_files();
    edit_native(&files, "o.-1.-1", |o| {
        o["npcs"][0]["chatbin"]["missions"] = json!([8])
    });
    assert!(files.load().is_err());
}

fn powered_column(connected: bool) -> Files {
    let files = native_column();
    edit_native(&files, "test.sav", |s| {
        s["active_monsters"] = json!([]);
        s["player"]["worn"] = json!([{"typeid":"backpack"}]);
        s["player"]["inv"] = json!([
            {"typeid":"light_battery_cell","contents":{"items":[{"typeid":"battery","charges":7}]}},
            {"typeid":"voltmeter"},{"typeid":"cable","charges":10},
            {"typeid":"soldering_ethanol","charges":150}
        ]);
    });
    let mut top = map();
    top[0]["terrain"] = json!([["t_floor", 65], "t_stairs_down", ["t_floor", 78]]);
    top[0]["furniture"] = json!([[6, 5, "f_recharge_station"], [5, 6, "f_floor_lamp_on"]]);
    top[0]["items"] = json!([]);
    top[0]["active_furniture"] = json!([[6,5],["charger",{"power":600,"last_updated":0}],
        [5,6],["steady_consumer",{"power":3,"consume_every":300,"last_updated":0,"transform":{"id":"f_floor_lamp"}}]]);
    files.map(&top);
    let west = json!([{"version":30,"coordinates":[-3,-1,0],"terrain":[["t_floor",144]],
      "furniture":[[10,2,"f_battery"],[11,1,"f_battery"]],
      "active_furniture":[[10,2],["battery",{"stored":11,"max_stored":10000}],
      [11,1],["battery",{"stored":31,"max_stored":10000}]]}]);
    fs::write(files.0.join("maps/-1.-1.0/-2.-1.0.map"), west.to_string()).unwrap();
    let north = json!([{"version":30,"coordinates":[-1,-3,0],"terrain":[["t_floor",144]],
      "furniture":[[2,9,"f_battery"]],"active_furniture":[[2,9],["battery",{"stored":517,"max_stored":10000}]]}]);
    fs::write(files.0.join("maps/-1.-1.0/-1.-2.0.map"), north.to_string()).unwrap();
    edit_native(&files, "o.-1.-1", |o| {
        o["electric_grid_connections"] = if connected {
            json!([
                [[178, 179, 0], [1, 0, 0]],
                [[179, 179, 0], [-1, 0, 0], [0, 0, -1]],
                [[179, 179, -1], [0, 0, 1]]
            ])
        } else {
            json!([[[178, 179, 0]], [[179, 179, 0]], [[179, 179, -1]]])
        };
    });
    files
}

/// A charger and lamp cannot reach banks in the next OMT without a
/// reciprocal wire. Connecting them to the west and below must draw only
/// from those three batteries, even after a floor change or a reload.
#[test]
fn native_power_links_join_only_their_physical_banks() {
    use crt_core::{overmap::Vertical, Action, Outcome};
    let files = powered_column(true);
    let save = files.load().unwrap();
    drop(files);
    let mut w = layered(&save);
    let cell = w
        .instances()
        .find(|it| it.position.is_none() && w.battery(it.id).is_some())
        .unwrap()
        .id;
    let north = Point { x: 62, y: 45 };
    assert_eq!(w.grid_at(north).unwrap().stored_kj, 517);
    let grid = w.grid().unwrap();
    assert_eq!(
        (grid.stored_kj, grid.capacity_kj, grid.chargers),
        (776, 30000, 1)
    );
    let report = w.network_info(w.player()).unwrap();
    assert_eq!(
        report["members"],
        json!([[-2, -1, 0], [-1, -1, -1], [-1, -1, 0]])
    );
    assert_eq!(
        w.apply(Action::Charge {
            id: cell,
            amount: 27
        }),
        Outcome::Charged(27)
    );
    let info = w.network_info(w.player()).unwrap();
    assert_eq!(info["banks"][0]["stored_kj"], 0);
    assert_eq!(info["banks"][1]["stored_kj"], 15);
    assert_eq!(info["banks"][2]["stored_kj"], 734);
    assert_eq!(w.battery(cell).unwrap().charges, 34);
    w.travel_native(Vertical::Down).unwrap();
    w.advance_time(30000).unwrap();
    assert_eq!(w.grid().unwrap().stored_kj, 746);
    let mut resumed = layered(&save);
    resumed
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(
        resumed.network_info(resumed.player()),
        w.network_info(w.player())
    );
    resumed.travel_native(Vertical::Up).unwrap();
    assert_eq!(resumed.grid().unwrap().stored_kj, 746);
    assert_eq!(resumed.grid_at(north).unwrap().stored_kj, 517);
}

/// Disconnecting the cellar must leave its actual charge in place. Joining
/// two components consumes the data-defined cable and soldering charge once.
/// A failed attempt with exhausted tools must leave every bank unchanged.
#[test]
fn native_power_rewiring_costs_materials_without_moving_energy() {
    use crt_core::{Action, Outcome};
    let files = powered_column(false);
    let save = files.load().unwrap();
    let mut w = layered(&save);
    let find = |w: &World, name: &str| {
        w.instances()
            .find(|i| i.position.is_none() && w.item_id(i.kind) == name)
            .unwrap()
            .id
    };
    let cell = find(&w, "light_battery_cell");
    let cable = find(&w, "cable");
    let tool = find(&w, "soldering_ethanol");
    assert!(!w.near_charger());
    assert_eq!(w.grid().unwrap().stored_kj, 0);
    assert_eq!(
        w.apply(Action::Charge {
            id: cell,
            amount: 2
        }),
        Outcome::NoCharger
    );
    assert_eq!(w.elapsed_moves(), 0);
    let recipes = data().recipe_catalog().unwrap();
    assert!(w.toggle_wire(4, recipes).is_err());
    let plan = w.wire_plan(3).unwrap();
    assert!(plan.meter && !plan.connected);
    assert_eq!(plan.units, 2);
    w.toggle_wire(3, recipes).unwrap();
    assert_eq!(w.grid().unwrap().stored_kj, 42);
    assert_eq!(w.pack_charges(cable), Some(6));
    assert_eq!(w.tool_charges(tool), Some(90));
    assert_eq!(w.wire_plan(5).unwrap().units, 3);
    w.toggle_wire(5, recipes).unwrap();
    assert_eq!(w.grid().unwrap().stored_kj, 776);
    assert_eq!(w.tool_charges(tool), Some(0));
    assert!(w.instance(cable).is_none());
    w.toggle_wire(5, recipes).unwrap();
    assert_eq!(w.grid().unwrap().stored_kj, 42);
    let before = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert!(w.toggle_wire(5, recipes).is_err());
    assert_eq!(serde_json::to_value(w.snapshot().unwrap()).unwrap(), before);
    let mut resumed = layered(&save);
    resumed
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(resumed.grid(), w.grid());
    assert!(resumed.wire_plan(3).unwrap().connected);
    assert!(!resumed.wire_plan(5).unwrap().connected);
}

/// Reload before the first move, including the cellar and a disconnected
/// bank. Mutating a real bank by even one kJ must fail on the same input.
#[test]
fn native_power_accepts_only_the_actual_starting_charge() {
    let files = powered_column(true);
    let save = files.load().unwrap();
    let w = layered(&save);
    assert_eq!(w.elapsed_moves(), 0);
    let mut copy = layered(&save);
    let state = w.snapshot().unwrap();
    copy.restore_snapshot(&state, |_| unreachable!()).unwrap();
    assert_eq!(copy.grid().unwrap().stored_kj, 776);
    assert_eq!(copy.grid_at(Point { x: 62, y: 45 }).unwrap().stored_kj, 517);
    let mut altered = serde_json::to_value(&state).unwrap();
    let original = altered.clone();
    assert_eq!(
        serde_json::to_value(copy.snapshot().unwrap()).unwrap(),
        original
    );
    let bank = altered["settlement"]["zones"]["valley"]["banks"]
        .as_object_mut()
        .unwrap()
        .values_mut()
        .find(|v| v.as_u64() == Some(517))
        .unwrap();
    *bank = json!(516);
    assert!(copy
        .restore_snapshot(
            &serde_json::from_value(altered).unwrap(),
            |_| unreachable!()
        )
        .is_err());
    assert_eq!(
        serde_json::to_value(copy.snapshot().unwrap()).unwrap(),
        original
    );
}

/// Never make a one-sided link bidirectional, admit a diagonal or misplaced
/// battery, or silently change the per-floor rules of an older CRT campaign.
#[test]
fn native_power_validation_keeps_old_zones_and_rejects_forged_banks() {
    let files = powered_column(true);
    let save = files.load().unwrap();
    let w = layered(&save);
    let state = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    for (path, value) in [
        ("/settlement/networks/links", json!([])),
        (
            "/settlement/networks/links",
            json!([[[-2, -1, 0], [-1, -1, -1]]]),
        ),
        ("/settlement/zones/valley/stored_kj", json!(1)),
        ("/settlement/zones/valley/banks", json!({"0":12})),
        ("/settlement/zones/bn~1-1/banks", Value::Null),
    ] {
        let mut altered = state.clone();
        *altered.pointer_mut(path).unwrap() = value;
        let mut fresh = layered(&save);
        assert!(
            fresh
                .restore_snapshot(
                    &serde_json::from_value(altered).unwrap(),
                    |_| unreachable!()
                )
                .is_err(),
            "{path}"
        );
        assert_eq!(fresh.grid(), w.grid());
    }
    // An import from before the records of active tiles has one balance.
    let mut old = serde_json::to_value(&save).unwrap();
    rewind(&mut old, "0.206.0");
    old["nearby"]["conditions"]
        .as_object_mut()
        .unwrap()
        .remove("devices");
    old.as_object_mut().unwrap().remove("wiring");
    let legacy = layered(&serde_json::from_value(old).unwrap());
    assert!(!legacy.has_native_networks());
    assert_eq!(legacy.grid().unwrap().stored_kj, 559);
    edit_native(&files, "o.-1.-1", |o| {
        o["electric_grid_connections"] = json!([[[179, 179, 0], [-1, 0, 0]]])
    });
    let one_way = files.load().unwrap();
    assert!(one_way.warnings().iter().any(|w| w.contains("One-sided")));
    assert!(!layered(&one_way).near_charger());
    for offset in [json!([1, 1, 0]), json!([0, 0, 0]), json!([i32::MIN, 0, 0])] {
        edit_native(&files, "o.-1.-1", |o| {
            o["electric_grid_connections"][0][1] = offset
        });
        assert!(files.load().is_err());
    }
}

/// Put two batteries on the actual 600 W charging tile. A minute supplies
/// at most 36 kJ, even on a parked floor. Loading and walking back cannot
/// charge it twice or spend power on an already full battery.
#[test]
fn native_power_station_charges_only_ground_cells_on_its_own_square() {
    use crt_core::overmap::Vertical;
    let files = powered_column(true);
    let path = files.0.join(MAP);
    let mut top: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    let cell = |n| json!({"typeid":"light_battery_cell","contents":{"items":[{"typeid":"battery","charges":n}]}});
    top[0]["items"] = json!([6, 5, [cell(99), cell(40)], 7, 5, [cell(13)]]);
    // The charger is up to date. With an old clock the import pays at once.
    files.map(&top);
    {
        let mut late = top.clone();
        late[0]["active_furniture"][1][1]["last_updated"] = json!(0);
        files.map(&late);
        let save = files.load().unwrap();
        let w = layered(&save);
        // The 123 seconds of the saved clock cost 73 kJ. BN takes all of
        // it from the grid for the first cell. The others get nothing.
        assert_eq!(w.grid().unwrap().stored_kj, 776 - 73);
        let mut levels = w
            .instances()
            .filter_map(|it| Some(w.battery(it.id)?.charges))
            .collect::<Vec<_>>();
        levels.sort_unstable();
        assert!(levels.contains(&40) && !levels.contains(&99), "{levels:?}");
    }
    top[0]["active_furniture"][1][1]["last_updated"] = json!(123);
    files.map(&top);
    let save = files.load().unwrap();
    let mut w = layered(&save);
    let levels = |w: &World| {
        w.instances()
            .filter_map(|it| Some((it.id, w.battery(it.id)?.charges)))
            .collect::<Vec<_>>()
    };
    let original = levels(&w);
    let expected = |partial| {
        original
            .iter()
            .map(|&(id, n)| {
                (
                    id,
                    match n {
                        99 => 100,
                        40 => partial,
                        _ => n,
                    },
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(original.len(), 4);
    w.advance_time(6000).unwrap();
    assert_eq!(levels(&w), expected(75));
    assert_eq!(w.grid().unwrap().stored_kj, 740);
    w.travel_native(Vertical::Down).unwrap();
    w.advance_time(6000).unwrap();
    assert_eq!(w.grid().unwrap().stored_kj, 715);
    let mut resumed = layered(&save);
    resumed
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    resumed.travel_native(Vertical::Up).unwrap();
    assert_eq!(levels(&resumed), expected(100));
    assert_eq!(resumed.grid().unwrap().stored_kj, 715);
}

/// A running lamp must go dark when the only live battery is in another
/// OMT. The watcher can turn it on again after a real wire is installed.
#[test]
fn native_power_blackout_waits_for_a_live_wire() {
    let files = powered_column(false);
    let save = files.load().unwrap();
    let mut w = layered(&save);
    let lamp = Point { x: 65, y: 66 };
    w.advance_time(30000).unwrap();
    assert_eq!(
        w.map().at(lamp).unwrap().furniture.unwrap().id,
        "f_floor_lamp"
    );
    assert_eq!(w.grid_at(Point { x: 62, y: 45 }).unwrap().stored_kj, 517);
    w.toggle_wire(3, data().recipe_catalog().unwrap()).unwrap();
    w.advance_time(6000).unwrap();
    assert_eq!(
        w.map().at(lamp).unwrap().furniture.unwrap().id,
        "f_floor_lamp_on"
    );
    assert_eq!(w.grid().unwrap().stored_kj, 42);
}

/// At turn zero one cellar fruit is already spoiled and a second fruit on
/// the surface is still fresh. Changing floors cannot reset either clock.
#[test]
fn native_inventory_ages_parked_floors_without_the_source() {
    use crt_core::{overmap::Vertical, Freshness};
    let files = native_column();
    edit_native(&files, "test.sav", |s| s["active_monsters"] = json!([]));
    for (path, rot) in [(MAP, 10800), ("maps/-1.-1.-1/-1.-1.-1.map", 579600)] {
        let path = files.0.join(path);
        let mut m: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        m[0]["items"] = json!([6,5,[{"typeid":"apple","rot":rot,"charges":1}]]);
        fs::write(path, m.to_string()).unwrap();
    }
    let save = files.load().unwrap();
    drop(files);
    let mut w = layered(&save);
    let apple = |w: &World| {
        w.instances()
            .find(|it| it.position.is_some() && w.item_id(it.kind) == "apple")
            .unwrap()
            .id
    };
    let id = apple(&w);
    assert_eq!(w.food(id).unwrap().age_seconds, 10800);
    w.travel_native(Vertical::Down).unwrap();
    w.advance_time(32100).unwrap();
    let cellar = apple(&w);
    assert_ne!(cellar, id);
    assert_eq!(w.food(cellar).unwrap().freshness, Freshness::Rotten);
    let mut resumed = layered(&save);
    resumed
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(resumed.food(cellar), w.food(cellar));
    resumed.travel_native(Vertical::Up).unwrap();
    assert_eq!(apple(&resumed), id);
    assert_eq!(
        resumed.food(id).unwrap().age_seconds,
        10800 + resumed.elapsed_moves() / 100
    );
}

/// Read actual monster slots including the numeric legacy body id. Changing
/// or removing just one source effect must not silently rebind a checkpoint.
#[test]
fn imported_effects_validate_and_restore_monster_slots() {
    let start = |save: &BnSave| {
        let mut w = tactical(save);
        w.enable_environment(save.calendar(), 9).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_hazard_fields().unwrap();
        w.enable_web_fields().unwrap();
        w
    };
    let files = Files::new();
    let mut raw = json!([{
        "typeid":"mon_zombie","pos_abs":[-10,-10,0],"hp":41,
        "effects":{
            "stunned":{"12":{"bp":"num_bp","eff_type":"stunned","duration":7,"intensity":1}},
            "webbed":{"12":{"bp":12,"eff_type":"webbed","duration":1,"intensity":2}},
            "blind":{"12":{"bp":"num_bp","eff_type":"blind","duration":3,"intensity":1}}
        }
    }]);
    actors(&files, raw.clone());
    let save = files.load().unwrap();
    assert!(!save
        .warnings()
        .iter()
        .any(|s| s.contains("monster effects")));
    let mut w = start(&save);
    assert_eq!(w.monsters()[0].webbed(), 2);
    w.advance_time(127).unwrap();
    let mut copy = start(&save);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(
        copy.monsters()[0].native_blind_moves(copy.elapsed_moves()),
        173
    );
    copy.advance_time(173).unwrap();
    assert_eq!(
        copy.monsters()[0].native_blind_moves(copy.elapsed_moves()),
        0
    );
    assert_eq!(copy.monsters()[0].webbed(), 2);
    raw[0]["effects"]["blind"]["12"]["duration"] = json!(2);
    actors(&files, raw.clone());
    assert!(start(&files.load().unwrap())
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    raw[0]["effects"]["blind"]["12"]["duration"] = json!(1801);
    actors(&files, raw.clone());
    assert!(files.load().is_err());
    raw[0]["effects"]["blind"]["12"]["duration"] = json!(2);
    raw[0]["effects"]["blind"]["12"]["permanent"] = json!(true);
    actors(&files, raw);
    let partial = files.load().unwrap();
    assert!(partial
        .warnings()
        .contains("Some unsupported monster effects are kept without their behaviour."));
    assert!(!partial
        .warnings()
        .contains("Unsupported monster effects were omitted."));
    let blind_world = tactical(&partial);
    assert_eq!(blind_world.monsters()[0].native_blind_moves(0), 0);
    let kept: Vec<_> = blind_world
        .monster_dormant_effects(&blind_world.monsters()[0])
        .map(|e| (e.id, e.remaining_seconds))
        .collect();
    assert_eq!(kept, [("blind", None)]);
    let mut normalized = serde_json::to_value(save).unwrap();
    for value in [
        Value::Null,
        json!({"webbed":4,"blind":1}),
        json!({"webbed":1,"blind":1801}),
    ] {
        normalized["nearby"]["actors"]["states"][0]["effects"] = value;
        assert!(serde_json::from_value::<BnSave>(normalized.clone())
            .unwrap()
            .validate()
            .is_err());
    }
    normalized["nearby"]["actors"]["states"][0]
        .as_object_mut()
        .unwrap()
        .remove("effects");
    normalized["actors"]
        .as_object_mut()
        .unwrap()
        .remove("effects");
    let mixed: BnSave = serde_json::from_value(normalized.clone()).unwrap();
    assert!(mixed.validate().is_err());
    // This revision predates the modifier table and its rule fingerprint.
    normalized["actors"]
        .as_object_mut()
        .unwrap()
        .remove("modifiers");
    let legacy: BnSave = serde_json::from_value(normalized.clone()).unwrap();
    legacy.validate().unwrap();
    assert!(!legacy.includes_imported_effects());
    assert_eq!(serde_json::to_value(&legacy).unwrap(), normalized);
    assert_eq!(tactical(&legacy).monsters()[0].webbed(), 0);
}

/// No hearing or scent layer is active here. A zombie three squares away
/// must lose two of three actions if either side prevents visual contact.
#[test]
fn imported_effects_expire_on_the_monster_action_clock() {
    for effect in ["invisibility", "blind"] {
        let files = Files::new();
        files.map(&json!([{"version":30,"coordinates":[-1,-1,0],"terrain":[["t_floor",144]]}]));
        let mut raw = json!({"turn":43200, "player":{
            "id":1,"name":"Explorer","abs_pos":[-7,-7,0],"str_max":8,"dex_max":8,
            "int_max":8,"per_max":8,"stamina":8000
        },"active_monsters":[{"typeid":"mon_zombie","pos_abs":[-7,-10,0],"hp":41,"speed":100}]});
        let actor = if effect == "blind" {
            &mut raw["active_monsters"][0]
        } else {
            &mut raw["player"]
        };
        actor["effects"][effect]["12"] = json!({
            "eff_type":effect,"bp":"num_bp","duration":3,"intensity":1,"start_turn":43200
        });
        files.write("test.sav", raw);
        let save = files.load().unwrap();
        let mut combined = save.build_nearby(data()).unwrap();
        combined.import_bn_save(&save).unwrap();
        let mut split = combined.clone();
        let original = split.monsters()[0].position;
        split.advance_time(200).unwrap();
        assert_eq!(split.monsters()[0].position, original, "{effect}");
        split.advance_time(100).unwrap();
        assert_ne!(split.monsters()[0].position, original, "{effect}");
        combined.advance_time(300).unwrap();
        assert_eq!(split.monsters(), combined.monsters(), "{effect}");
    }
}

fn event_start(save: &BnSave) -> World<'static> {
    let mut world = start(save);
    world.enable_mission_events(Some(save)).unwrap();
    world
}

fn restored(save: &BnSave, world: &World) -> World<'static> {
    let mut other = event_start(save);
    other
        .restore_snapshot(&world.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    other
}

fn uyen_files() -> Files {
    let files = Files::new();
    edit_native(&files, "test.sav", |s| {
        s["active_monsters"] = json!([]);
        s["player"]["values"] =
            json!({"npctalk_var_counter_refugee_center_refugee_happiness":"8","unrelated":"skip"});
        s["player"]["inv"] =
            json!([{"typeid":"bandages","charges":30},{"typeid":"prozac","charges":60}]);
    });
    edit_native(&files, "o.-1.-1", |o| {
        o["npcs"][0]["values"] = json!({"npctalk_var_dialogue_trade_local":"yes"});
        o["npcs"][0]["chatbin"]["missions_assigned"] = json!([7]);
        o["npcs"][0]["chatbin"]["missions"] = json!([8]);
    });
    files.write("master.gsav",json!({"active_missions":[
        {"uid":7,"type_id":"MISSION_REFUGEE_Uyen_2","npc_id":2,"player_id":1,"status":"in_progress","deadline":0,"follow_up":"MISSION_REFUGEE_Uyen_3"},
        {"uid":8,"type_id":"MISSION_LEARN_ABOUT_CATTAIL_JELLY","npc_id":2,"player_id":-1,"status":"yet_to_start","deadline":0}
    ]}));
    files
}

/// Complete two actual refugee jobs after removing the original files.
/// Old native uids, flags and the original book must survive every report.
#[test]
fn mission_events_keep_native_slots_and_award_a_local_followup_once() {
    const COUNTER: &str = "npctalk_var_counter_refugee_center_refugee_happiness";
    let files = uyen_files();
    let save = files.load().unwrap();
    let original = save.mission_info();
    drop(files);
    let mut w = event_start(&save);
    let report = || NpcAction::Complete {
        skills: Default::default(),
    };
    assert_eq!(w.mission_variables().unwrap().player.len(), 1);
    // No mission writes this one, so the conversations keep it.
    assert!(w.mission_variables().unwrap().residents.is_empty());
    assert_eq!(
        w.dialogue_variables().unwrap().residents[&1]["npctalk_var_dialogue_trade_local"],
        "yes"
    );
    assert!(w.interact_npc(1, NpcAction::Accept).is_err());
    let done = w.interact_npc(1, report()).unwrap();
    assert_eq!(done.completed.as_deref(), Some("MISSION_REFUGEE_Uyen_2"));
    let variables = w.mission_variables().unwrap();
    assert_eq!(variables.player[COUNTER], "9");
    assert_eq!(
        variables.player["npctalk_var_mission_flag_Uyen_Mission2"],
        "yes"
    );
    let n = w.npc(1).unwrap();
    assert_eq!(
        n.quests().map(|q| q.native_uid).collect::<Vec<_>>(),
        [Some(7), Some(8), Some(9)]
    );
    assert_eq!(n.other_quests[1].id, "MISSION_REFUGEE_Uyen_3");
    assert_eq!(n.other_quests[1].status, QuestStatus::Offered);
    let state = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    for (path,value) in [
        ("/community/npcs/0/other_quests/1/id",json!("MISSION_KILL_100_Z")),
        ("/community/npcs/0/other_quests/1/accepted_at",json!(0)),
        ("/community/events/variables/player/npctalk_var_counter_refugee_center_refugee_happiness",json!("12")),
        ("/community/events/history",json!([])),
        ("/community/events/history/0/uid",json!(8)),
        ("/community/events/rules",json!(0)),
    ] {
        let mut changed=state.clone();
        *changed.pointer_mut(path).unwrap()=value;
        let mut copy=event_start(&save);
        assert!(copy.restore_snapshot(&serde_json::from_value(changed).unwrap(),|_|unreachable!()).is_err(),"{path}");
        assert_eq!(copy.elapsed_moves(),0);
    }
    let mut copy = event_start(&save);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert!(copy.interact_npc(1, report()).is_err());
    assert!(copy.interact_npc_quest(1, 2, report()).is_err());
    assert_eq!(copy.elapsed_moves(), 100);
    copy.interact_npc_quest(1, 2, NpcAction::Accept).unwrap();
    copy.interact_npc_quest(1, 2, report()).unwrap();
    assert!(copy.interact_npc_quest(1, 2, report()).is_err());
    assert_eq!(copy.mission_variables().unwrap().player[COUNTER], "12");
    assert_eq!(
        copy.npc(1).unwrap().other_quests[0].status,
        QuestStatus::Offered
    );
    let mut final_world = event_start(&save);
    final_world
        .restore_snapshot(&copy.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(final_world.mission_variables(), copy.mission_variables());
    assert_eq!(original, save.mission_info());
}

/// Suppressed and already offered links stay absent. A pre-existing active
/// job must not apply its start flag to a native save for the second time.
#[test]
fn mission_events_obey_native_links_and_existing_start_values() {
    for duplicate in [true, false] {
        let files = uyen_files();
        edit_native(&files, "master.gsav", |master| {
            if duplicate {
                master["active_missions"][1]["type_id"] = json!("MISSION_REFUGEE_Uyen_3");
            } else {
                master["active_missions"][0]["follow_up"] = json!("MISSION_NULL");
            }
        });
        let save = files.load().unwrap();
        let mut w = event_start(&save);
        w.interact_npc(
            1,
            NpcAction::Complete {
                skills: Default::default(),
            },
        )
        .unwrap();
        assert_eq!(w.npc(1).unwrap().quests().count(), 2);
    }
    let files = uyen_files();
    edit_native(&files, "test.sav", |s| {
        s["player"]["values"] = json!({"npctalk_var_mission_flag_Dana_Sourdough":"native"});
    });
    edit_native(&files, "master.gsav", |s| {
        s["active_missions"][0]["type_id"] = json!("MISSION_REFUGEE_Dana_Sourdough");
    });
    let save = files.load().unwrap();
    let w = event_start(&save);
    assert_eq!(
        w.mission_variables().unwrap().player["npctalk_var_mission_flag_Dana_Sourdough"],
        "native"
    );
    assert_eq!(
        w.npc(1).unwrap().quest.as_ref().unwrap().status,
        QuestStatus::Active
    );
}

/// At the deadline a report still cures the patient. Crossing it or
/// abandoning the job kills that NPC once and releases real gear once.
#[test]
fn mission_events_lethal_failure_obeys_the_native_clock() {
    let files = Files::new();
    edit_native(&files, "test.sav", |s| s["active_monsters"] = json!([]));
    edit_native(&files, "master.gsav", |s| {
        s["active_missions"][0]["deadline"] = json!(124)
    });
    edit_native(&files, "o.-1.-1", |o| {
        o["npcs"][0]["worn"] = json!([{"typeid":"jacket_leather"}])
    });
    let save = files.load().unwrap();
    let mut w = event_start(&save);
    let id = w.npc(1).unwrap().equipment_ids().next().unwrap();
    let at = w.npc(1).unwrap().position;
    w.advance_time(100).unwrap();
    assert!(w.npc(1).unwrap().alive());
    let mut saved = w.clone();
    saved
        .interact_npc(
            1,
            NpcAction::Complete {
                skills: Default::default(),
            },
        )
        .unwrap();
    assert!(saved.npc(1).unwrap().alive());
    for abandon in [false, true] {
        let mut failed = w.clone();
        if abandon {
            assert!(!failed
                .interact_npc(1, NpcAction::Abandon)
                .unwrap()
                .message
                .is_empty());
        } else {
            failed.advance_time(1).unwrap();
        }
        assert!(!failed.npc(1).unwrap().alive());
        assert_eq!(
            failed.npc(1).unwrap().quest.as_ref().unwrap().status,
            QuestStatus::Failed
        );
        assert_eq!(failed.instance(id).unwrap().position, Some(at));
        let reputation = failed.reputation("no_faction");
        let mut fresh = event_start(&save);
        fresh
            .restore_snapshot(&failed.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        fresh.advance_time(200).unwrap();
        assert_eq!(fresh.reputation("no_faction"), reputation);
        assert_eq!(fresh.instances().filter(|i| i.id == id).count(), 1);
    }
    let mut legacy = start(&save);
    legacy.advance_time(101).unwrap();
    assert!(legacy.npc(1).unwrap().alive());
    assert!(legacy.mission_variables().is_none());
}

#[path = "bn_world/mounts.rs"]
mod mounts;
#[path = "bn_world/native_monster_clocks.rs"]
mod native_monster_clocks;
#[path = "bn_world/native_progress.rs"]
mod native_progress;

/// A newly accepted medical offer consumes only the patient's own stock
/// and the physical medicine in its gear. Reload must not replace either.
#[test]
fn mission_rewards_remove_the_patients_medicine_once() {
    let files = uyen_files();
    edit_native(&files, "master.gsav", |m| {
        m["active_missions"][1]["type_id"] = json!("MISSION_GET_ANTIBIOTICS");
    });
    edit_native(&files, "o.-1.-1", |o| {
        o["npcs"][0]["inv"] = json!([{"typeid":"antibiotics","charges":1},{"typeid":"antibiotics"},{"typeid":"hammer"}]);
        o["npcs"][0]["worn"] = json!([{"typeid":"jacket_leather"}]);
    });
    let save = files.load().unwrap();
    drop(files);
    let build = || {
        let mut w = event_start(&save);
        w.enable_mission_rewards().unwrap();
        w
    };
    let mut w = build();
    let giver = w.npc(1).unwrap();
    let gear = giver.gear.as_ref().unwrap();
    let medicine = gear
        .ids()
        .find(|&id| w.item_id(w.cargo_item(id).unwrap().kind) == "antibiotics")
        .unwrap();
    let jacket = gear.worn[0];
    assert!(giver.stock.contains_key("antibiotics"));
    w.interact_npc_quest(1, 1, NpcAction::Accept).unwrap();
    assert!(w.cargo_item(medicine).is_none());
    assert!(!w.npc(1).unwrap().stock.contains_key("antibiotics"));
    assert!(!w.npc(1).unwrap().stock.contains_key("hammer"));
    assert!(w
        .npc(1)
        .unwrap()
        .gear
        .as_ref()
        .unwrap()
        .carried
        .iter()
        .any(|&id| w.item_id(w.cargo_item(id).unwrap().kind) == "hammer"));
    let mut resumed = build();
    resumed
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert!(resumed.interact_npc_quest(1, 1, NpcAction::Accept).is_err());
    assert!(resumed.cargo_item(jacket).is_some());
    assert!(resumed.cargo_item(medicine).is_none());
    resumed
        .interact_npc_quest(
            1,
            1,
            NpcAction::Complete {
                skills: Default::default(),
            },
        )
        .unwrap();
    let mut paid = build();
    paid.restore_snapshot(&resumed.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert!(paid.cargo_item(medicine).is_none());
    assert!(paid.cargo_item(jacket).is_some());
    assert!(!paid.mission_rewards().unwrap().residents[&1].infection);
}

#[path = "bn_world/native_fluids.rs"]
mod native_fluids;
#[path = "bn_world/native_followups.rs"]
mod native_followups;

/// Import the same signed-up antibiotic job with each BN friendship source.
/// A neutral resident keeps payment even with a modern companion assignment.
#[test]
fn companion_rewards_import_walking_faction_and_legacy_assignments() {
    for (fields, companion) in [
        (json!({"attitude":1}), false),
        (json!({"attitude":1,"faction_api_ver":2}), false),
        (json!({"attitude":5,"faction_api_ver":2}), true),
        (json!({"attitude":3}), true),
        (json!({"attitude":5}), true),
        (json!({"attitude":6}), true),
        (json!({"my_fac":"your_followers"}), true),
        (json!({"mission":6,"faction_api_ver":1}), true),
        (json!({"mission":9,"faction_api_ver":2}), false),
        (json!({"mission":10}), true),
        (json!({"comp_mission_id":"scout"}), true),
        (
            json!({"comp_mission_id":"scout","faction_api_ver":2}),
            false,
        ),
    ] {
        let files = Files::new();
        edit_native(&files, "test.sav", |root| {
            root["active_monsters"] = json!([]);
            // A stale avatar entry alone cannot make a neutral NPC a friend.
            if fields["faction_api_ver"] == 2 {
                root["player"]["followers"] = json!([2]);
            }
        });
        edit_native(&files, "o.-1.-1", |root| {
            let npc = &mut root["npcs"][0];
            npc.as_object_mut()
                .unwrap()
                .extend(fields.as_object().unwrap().clone());
        });
        let save = files.load().unwrap();
        let save: BnSave = serde_json::from_slice(&serde_json::to_vec(&save).unwrap()).unwrap();
        drop(files);
        let new = || {
            let mut w = start(&save);
            w.enable_mission_events(Some(&save)).unwrap();
            w.enable_mission_rewards().unwrap();
            w.enable_mission_payments(42).unwrap();
            w.enable_mission_standing(42).unwrap();
            w.enable_scripted_rewards().unwrap();
            w.enable_companion_rewards(Some(&save)).unwrap();
            w
        };
        let mut w = new();
        assert_eq!(w.can_decline_payment(1, 0), !companion, "{fields}");
        if fields["attitude"] == 5 {
            let mut stopped = new();
            stopped.interact_npc(1, NpcAction::Guard).unwrap();
            assert_eq!(
                stopped.can_decline_payment(1, 0),
                fields["faction_api_ver"] == 2
            );
        }
        let report = w
            .interact_npc(
                1,
                NpcAction::Complete {
                    skills: Default::default(),
                },
            )
            .unwrap();
        assert_eq!(
            report.credit,
            if companion { 0 } else { 150_000 },
            "{fields}"
        );
        let mut fresh = new();
        fresh
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(fresh.npc(1).unwrap().credit, report.credit);
        assert_eq!(fresh.mission_opinions(), w.mission_opinions());
    }
}

/// A save keeps the clock of a declared attack that CRT has no rule for, cut
/// to the period of the species, and reads a negative clock as none instead of
/// refusing the import. An import of the last release cannot hold the record.
#[test]
fn native_attack_clocks_without_a_rule_are_kept() {
    use crt_core::SpecialAttack::Bite;
    let load = |eat: i64, bite: i64| {
        let files = Files::new();
        actors(
            &files,
            json!([
                {"typeid":"mon_boomer_huge","pos_abs":[-6,-6,0],"hp":110,"special_attacks":{
                    "BOOMER_GLOW":{"cooldown":eat,"enabled":true}}},
                {"typeid":"mon_zombie","pos_abs":[-10,-10,0],"hp":41,"special_attacks":{
                    "bite":{"cooldown":bite,"enabled":true}}}
            ]),
        );
        files.load().unwrap()
    };
    let records = |save: &BnSave| {
        let raw = serde_json::to_value(save).unwrap();
        let text = raw.to_string();
        (raw, text)
    };
    let record = "Timers of monster attacks without a CRT rule are kept as a record only.";
    let save = load(92, -3);
    let (raw, text) = records(&save);
    assert!(
        text.contains(r#""named":{"BOOMER_GLOW":{"cooldown":20}}"#),
        "{text}"
    );
    assert!(save.warnings().iter().any(|w| w == record));
    let mut w = start(&save);
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    let zombie = w
        .monsters()
        .iter()
        .find(|m| m.kind.id() == "mon_zombie")
        .unwrap();
    assert_eq!(zombie.special_ready_at(Bite).unwrap_or(0), 0);

    let (_, text) = records(&load(250, 0));
    assert!(
        text.contains(r#""named":{"BOOMER_GLOW":{"cooldown":20}}"#),
        "{text}"
    );

    let mut old = raw;
    rewind(&mut old, "0.209.0");
    let old: BnSave = serde_json::from_value(old).unwrap();
    let error = old.validate().unwrap_err();
    assert!(
        error
            .to_string()
            .contains("invalid BN named attack revision"),
        "{error:#}"
    );
}

/// A BN save brings the timed states of its wild monsters. Build one zombie
/// with each state and a net, then check what arrives: the times start at the
/// turn of the save, a slime with no time left acts once more, and values
/// that BN cannot write are refused. An earlier import cannot hold the states.
#[test]
fn imported_monster_states_start_at_the_turn_of_the_save() {
    use crt_core::{Binding, MonsterCondition};
    let row = |id: &str, duration: u32, intensity: u16| json!({"12":{"bp":"num_bp","eff_type":id,"duration":duration,"intensity":intensity}});
    let files = Files::new();
    let mut raw = json!([{
        "typeid":"mon_zombie","pos_abs":[-10,-10,0],"hp":41,
        "tied_item":{"typeid":"net","charges":1},"effects":{
            "deaf": row("deaf", 60, 1),
            "paralyzepoison": row("paralyzepoison", 90, 7),
            "slimed": row("slimed", 0, 1),
            "corroding": row("corroding", 12, 3),
            "tied": row("tied", 1, 1),
        }
    }]);
    actors(&files, raw.clone());
    let save = files.load().unwrap();
    assert!(!save
        .warnings()
        .iter()
        .any(|s| s.contains("monster effects")));
    let w = tactical(&save);
    let zombie = &w.monsters()[0];
    assert_eq!(zombie.bound(), Some(Binding::Net));
    let states: Vec<_> = w
        .monster_conditions(zombie)
        .into_iter()
        .map(|c| (c.kind, c.level, c.remaining_moves))
        .collect();
    assert_eq!(
        states,
        [
            (MonsterCondition::Deaf, 1, 6_000),
            (MonsterCondition::Paralyzed, 7, 9_000),
            (MonsterCondition::Slimed, 1, 0),
            (MonsterCondition::Corroding, 3, 1_200),
        ]
    );
    let mut copy = tactical(&save);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(copy.monsters(), w.monsters());
    let normalized = serde_json::to_value(&save).unwrap();
    let mut old = normalized.clone();
    older::rewind(&mut old, "0.209.0");
    assert!(serde_json::from_value::<BnSave>(old)
        .unwrap()
        .validate()
        .is_err());
    for (id, seconds, level) in [("paralyzepoison", 1_801, 1), ("corroding", 31, 1)] {
        raw[0]["effects"][id] = row(id, seconds, level);
        actors(&files, raw.clone());
        assert!(files.load().is_err(), "{id}");
        raw[0]["effects"].as_object_mut().unwrap().remove(id);
    }
}

/// BN counts a guard of an old save as a companion, and companions get no
/// goods. The import keeps the saved goods, and with the company known to the
/// campaign the shop stays as it is after a whole delay.
#[test]
fn a_guarding_companion_of_an_old_save_keeps_its_goods() {
    let files = Files::new();
    outfit(&files, |n| {
        n["myclass"] = json!("NC_HUNTER");
        n["my_fac"] = json!("tacoma_commune");
        n["faction_api_ver"] = json!(1);
        n["mission"] = json!(6);
    });
    let save = files.load().unwrap();
    let mut w = start(&save);
    let goods = [("hammer".to_owned(), 1)].into();
    assert_eq!(w.npc(1).unwrap().stock, goods);
    w.enable_mission_events(Some(&save)).unwrap();
    w.enable_mission_rewards().unwrap();
    w.enable_mission_payments(42).unwrap();
    w.enable_mission_standing(42).unwrap();
    w.enable_scripted_rewards().unwrap();
    w.enable_companion_rewards(Some(&save)).unwrap();
    assert_eq!(w.restock_in(1), None);
    w.advance_time(25_920_000).unwrap();
    assert_eq!(w.npc(1).unwrap().stock, goods);
}

/// An imported shopkeeper keeps the shop of the class in games of this
/// release. A save without a restock time is due at once, as in BN, and the
/// clock survives a reload. An import of an earlier release still sells only
/// the goods of the save.
#[test]
fn an_imported_shopkeeper_has_a_shop_only_under_the_new_rules() {
    let files = Files::new();
    outfit(&files, |n| {
        n["myclass"] = json!("NC_HUNTER");
        n["my_fac"] = json!("tacoma_commune");
    });
    let save = files.load().unwrap();
    let mut w = start(&save);
    let stock = w.npc(1).unwrap().stock.clone();
    assert!(!stock.contains_key("hammer"), "{stock:?}");
    assert!(stock.contains_key("FMCNote"), "{stock:?}");
    assert_eq!(w.restock_in(1), Some(25_920_000));
    w.advance_time(100).unwrap();
    let saved = w.snapshot().unwrap();
    let mut copy = start(&save);
    copy.restore_snapshot(&saved, |_| unreachable!()).unwrap();
    assert_eq!(copy.npc(1), w.npc(1));
    assert_eq!(copy.restock_in(1), Some(25_919_900));

    let mut raw = serde_json::to_value(&save).unwrap();
    rewind(&mut raw, "0.209.0");
    let old: BnSave = serde_json::from_value(raw).unwrap();
    let w = start(&old);
    assert_eq!(w.npc(1).unwrap().stock, [("hammer".to_owned(), 1)].into());
    assert_eq!(w.restock_in(1), None);
    let saved = serde_json::to_string(&w.snapshot().unwrap()).unwrap();
    assert!(!saved.contains("restock"));
}
