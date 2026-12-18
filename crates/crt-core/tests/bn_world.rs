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
