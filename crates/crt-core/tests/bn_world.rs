//! Reduced version-30 records follow the same paths and row shapes as the
//! native game. Negative coordinates cross both submap and segment boundaries.
use crt_core::{
    community::{NpcAction, QuestStatus},
    BnSave, Catalog, Point, World,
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

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}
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
    assert_eq!(n.stock.get("hammer"), Some(&1));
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
        .any(|w| w.contains("Unsupported field")));
    let info = save.world_info().unwrap();
    assert_eq!(info["fields"], 6);
    assert_eq!(info["batteries"], 2);
    assert_eq!(info["stored_kj"], 2000);
    drop(f);
    let save: BnSave = serde_json::from_slice(&serde_json::to_vec(&save).unwrap()).unwrap();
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
        world.advance_time(6000).unwrap();
        let age = world
            .signed_field_age_at(Point { x: 66, y: 66 }, Fire)
            .unwrap();
        assert_eq!(age, -73);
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
        [10, 2, -133, 12, 1, 15],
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
    let mut w = in_atmosphere(&save);
    let baseline = w.snapshot().unwrap();
    let original = serde_json::to_value(&baseline).unwrap();
    for (path, value) in [
        ("/settlement/zones/valley/stored_kj", json!(2001)),
        ("/environment/here/7986/fd_fire/age", json!(-134)),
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
