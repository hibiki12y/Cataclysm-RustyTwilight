//! Parallel determinism checks for Stage 3.5B Phase P1 (`crt_core::parallel`).

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        OnceLock,
    },
};

use crt_core::{
    parallel::{Options, PoolKind},
    BnSave, Calendar, Catalog, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::json;

fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&root).unwrap()
    })
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "crt-par-det-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn catalog_digest(data: &Catalog) -> (usize, usize, usize, Vec<u8>) {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows": [".....", ".....", "....."], "fill_ter": "t_dirt"}))
            .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), Point { x: 2, y: 1 }).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    w.enable_environment(Calendar::default(), 42).unwrap();
    w.enable_thermoregulation().unwrap();
    let items = data.item_ids().count();
    let monsters = data.monster_definitions().count();
    let furn = data.furnishings().count();
    let snap = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    (items, monsters, furn, snap)
}

/// What: loading the full `data/json` catalog with `T in [1, 2, 7, 32]` yields
/// identical definitions, counts, and world snapshot rule hashes, and faulted
/// multi-file directories report the lowest-index error deterministically. Why:
/// `[SAFE-PARALLEL-1]` must preserve exact sequential load semantics. How: call
/// `Catalog::load_with_options` across `[1, 2, 7, 32]` and on a 3-file fault dir.
#[test]
fn catalog_load_is_bit_identical_across_threads_and_preserves_lowest_error() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let base = catalog_digest(
        &Catalog::load_with_options(&root, Options::new(PoolKind::Batch).with_threads(1)).unwrap(),
    );
    for threads in [2, 7, 32] {
        let got = catalog_digest(
            &Catalog::load_with_options(&root, Options::new(PoolKind::Batch).with_threads(threads))
                .unwrap(),
        );
        assert_eq!(got, base, "threads={threads}");
    }

    let tmp = TempDir::new("cat-err");
    fs::write(
        tmp.0.join("00_ok.json"),
        r#"[{"type":"terrain","id":"t_ok","name":"ok","symbol":".","move_cost":2}]"#,
    )
    .unwrap();
    fs::write(tmp.0.join("01_bad_first.json"), "{broken_first").unwrap();
    fs::write(tmp.0.join("02_bad_second.json"), "{broken_second").unwrap();
    fs::write(tmp.0.join("03_bad_utf8.json"), [0xff, 0xfe]).unwrap();
    let base_err =
        Catalog::load_with_options(&tmp.0, Options::new(PoolKind::Batch).with_threads(1))
            .unwrap_err()
            .to_string();
    assert!(base_err.contains("01_bad_first.json"), "{base_err}");
    for threads in [2, 7, 32] {
        let err =
            Catalog::load_with_options(&tmp.0, Options::new(PoolKind::Batch).with_threads(threads))
                .unwrap_err()
                .to_string();
        assert_eq!(err, base_err, "threads={threads}");
    }
}

/// What: importing a multi-submap BN world directory with `T in [1, 2, 7, 32]`
/// yields byte-identical `WorldSnapshot` JSON and preserves lowest-`(y, x)`
/// parse error order. Why: `[SAFE-PARALLEL-2]` decodes submaps concurrently
/// before charging `Source.remaining` sequentially. How: write a synthetic
/// 5x5 BN world dir with valid submaps (and a faulted variant) and import
/// across `[1, 2, 7, 32]`.
#[test]
fn bn_save_load_world_is_bit_identical_across_threads() {
    let data = catalog();
    let write_world = |bad: Option<(i32, i32)>| {
        let tmp = TempDir::new("bn-world");
        let player_file = tmp.0.join("Test.sav");
        let mut root = json!({
            "turn": 0,
            "calendar_start": 0,
            "player": {
                "name": "Tester",
                "abs_pos": [60, 60, 0],
                "str_max": 8, "dex_max": 8, "int_max": 8, "per_max": 8,
                "base_age": 25, "thirst": 0, "fatigue": 0,
                "stamina": 10_000, "stored_calories": 17_500,
                "worn": [], "inv": []
            }
        });
        for part in crt_core::BodyPart::MAIN {
            root["player"]["body"][part.id()] = json!({"hp_cur": 84, "hp_max": 84});
        }
        fs::write(&player_file, format!("# version 30\n{root}")).unwrap();
        let sub_dir = tmp.0.join("maps/0.0.0");
        fs::create_dir_all(&sub_dir).unwrap();
        for y in 0..5_i32 {
            for x in 0..5_i32 {
                let path = sub_dir.join(format!("{x}.{y}.0.map"));
                if bad.is_some_and(|(bx, by)| (x, y) == (bx, by) || (x, y) == (bx + 1, by)) {
                    fs::write(&path, format!("[broken_{x}_{y}")).unwrap();
                    continue;
                }
                let mut rows = Vec::new();
                for dy in 0..2_i32 {
                    for dx in 0..2_i32 {
                        rows.push(json!({
                            "version": 30,
                            "coordinates": [x * 2 + dx, y * 2 + dy, 0],
                            "turn_last_touched": 0,
                            "temperature": 65,
                            "terrain": [["t_dirt", 144]],
                            "furniture": [],
                            "items": [],
                            "traps": [],
                            "fields": [],
                            "spawns": [],
                            "vehicles": [],
                            "computers": [],
                            "active_furniture": []
                        }));
                    }
                }
                fs::write(&path, serde_json::to_vec(&rows).unwrap()).unwrap();
            }
        }
        (tmp, player_file)
    };

    let (_tmp, sav) = write_world(None);
    let base =
        BnSave::load_world_with_options(&sav, data, Options::new(PoolKind::Batch).with_threads(1))
            .unwrap();
    let base_bytes =
        serde_json::to_vec(&base.build_nearby(data).unwrap().snapshot().unwrap()).unwrap();
    for threads in [2, 7, 32] {
        let got = BnSave::load_world_with_options(
            &sav,
            data,
            Options::new(PoolKind::Batch).with_threads(threads),
        )
        .unwrap();
        let got_bytes =
            serde_json::to_vec(&got.build_nearby(data).unwrap().snapshot().unwrap()).unwrap();
        assert_eq!(got_bytes, base_bytes, "threads={threads}");
    }

    let (_bad_tmp, bad_sav) = write_world(Some((1, 2)));
    let base_err = BnSave::load_world_with_options(
        &bad_sav,
        data,
        Options::new(PoolKind::Batch).with_threads(1),
    )
    .unwrap_err()
    .to_string();
    assert!(base_err.contains("1.2.0.map"), "{base_err}");
    for threads in [2, 7, 32] {
        let err = BnSave::load_world_with_options(
            &bad_sav,
            data,
            Options::new(PoolKind::Batch).with_threads(threads),
        )
        .unwrap_err()
        .to_string();
        assert_eq!(err, base_err, "threads={threads}");
    }
}

/// What: `World::restore_snapshot_parallel` yields byte-identical restored
/// snapshots and preserves lowest-index zone error precedence across
/// `T in [1, 2, 7, 32]`. Why: `[SAFE-PARALLEL-3]` regenerates visited zones
/// concurrently before committing in `s.zones` order. How: build a 4-zone
/// snapshot and restore with `prepare_zone` / `apply_zone` across `[1, 2, 7, 32]`.
#[test]
fn restore_snapshot_parallel_is_bit_identical_across_threads() {
    let data = catalog();
    let make_floor = || {
        let spec: MapSpec = serde_json::from_value(
            json!({"rows": [".....", ".....", "....."], "fill_ter": "t_dirt"}),
        )
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 2, y: 1 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w
    };
    let mut world = make_floor();
    for id in ["z1", "z2", "z3", "z4"] {
        world.enter_zone(id, Some(make_floor())).unwrap();
    }
    let snap = world.snapshot().unwrap();
    let run = |threads: usize| {
        let mut into = make_floor();
        into.restore_snapshot_parallel(
            &snap,
            Options::new(PoolKind::Batch).with_threads(threads),
            |id| Ok((id.to_owned(), make_floor())),
            |_, (_, floor)| Ok(floor),
        )
        .unwrap();
        serde_json::to_vec(&into.snapshot().unwrap()).unwrap()
    };
    let base = run(1);
    for threads in [2, 7, 32] {
        assert_eq!(run(threads), base, "threads={threads}");
    }

    let err_run = |threads: usize| {
        let mut into = make_floor();
        into.restore_snapshot_parallel(
            &snap,
            Options::new(PoolKind::Batch).with_threads(threads),
            |id| {
                if id == "z2" || id == "z4" {
                    anyhow::bail!("zone fault {id}");
                }
                Ok(make_floor())
            },
            |_, floor| Ok(floor),
        )
        .unwrap_err()
        .to_string()
    };
    let base_err = err_run(1);
    assert_eq!(base_err, "zone fault z2");
    for threads in [2, 7, 32] {
        assert_eq!(err_run(threads), base_err, "threads={threads}");
    }
}
