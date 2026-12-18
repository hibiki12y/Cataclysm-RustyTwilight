//! Drive the real command-line queries against a tiny private BN catalog.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{json, Value};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "crt-item-preview-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        let data = Self(path);
        let catalog = json!([
            {"type":"terrain","id":"floor","name":"floor","move_cost":2,"symbol":"."},
            {"type":"GENERIC","id":"steel_pole","name":"steel pole","copy-from":"base_pole",
             "relative":{"bashing":4},"extend":{"flags":["REACH_ATTACK"]}},
            {"type":"GENERIC","abstract":"base_pole","name":"pole","weight":"1 kg","volume":"750 ml",
             "symbol":"/","bashing":12,"flags":["DURABLE_MELEE"]},
            {"type":"MONSTER","id":"steel_pole"},
            {"type":"mapgen","method":"json","om_terrain":[["nw","ne"],["sw","se"]],
             "object":{
                "rows":vec![".".repeat(48); 48], "fill_ter":"floor",
                "place_item":[
                    {"item":"steel_pole","x":3,"y":7,"amount":2},
                    {"item":"steel_pole","x":27,"y":31,"amount":4},
                    {"item":"steel_pole","x":27,"y":31,"amount":1}
                ],
                "place_items":[{"item":[{"item":"steel_pole","count":65536}],
                                "chance":100,"x":27,"y":31}],
                "place_monster":[{"monster":"steel_pole","pack_size":3,"x":27,"y":31}]
             }}
        ]);
        fs::write(data.0.join("data.json"), catalog.to_string()).unwrap();
        data
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_crt"))
            .arg("--data-dir")
            .arg(&self.0)
            .args(args)
            .output()
            .unwrap()
    }

    fn json(&self, args: &[&str]) -> Value {
        let result = self.run(args);
        assert!(
            result.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        serde_json::from_slice(&result.stdout).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The southeast section has three overlapping item placements and a monster
/// with the same spelling. Check local coordinates, order and the full quantity.
#[test]
fn inherited_item_placements_are_distinct_in_spawn_json() {
    let data = Fixture::new();
    let preview = |id: &str| data.json(&["--mapgen", id, "--seed", "42", "--spawns", "json"]);
    assert_eq!(
        preview("se"),
        json!({
            "id":"se","seed":42,"size":[24,24],
            "spawns":[
                {"kind":"item","id":"steel_pole","position":[3,7],"count":4},
                {"kind":"item","id":"steel_pole","position":[3,7],"count":1},
                {"kind":"item","id":"steel_pole","position":[3,7],"count":65536},
                {"kind":"monster","id":"steel_pole","position":[3,7],"count":3}
            ]
        })
    );
    assert_eq!(
        preview("nw")["spawns"],
        json!([
            {"kind":"item","id":"steel_pole","position":[3,7],"count":2}
        ])
    );
}

/// The child appears before its template. Query its final inherited values and
/// ensure that neither an abstract template nor a missing id is a usable item.
#[test]
fn item_info_only_reports_concrete_definitions() {
    let data = Fixture::new();
    let item = data.json(&["--item-info", "steel_pole"]);
    assert_eq!(item["id"], "steel_pole");
    assert_eq!(item["kind"], "GENERIC");
    assert_eq!(item["name"], "steel pole");
    assert_eq!(item["symbol"], "/");
    assert_eq!(item["weight_mg"], 1_000_000);
    assert_eq!(item["volume_ml"], 750);
    assert_eq!(item["bashing"], 16);
    assert_eq!(item["flags"], json!(["DURABLE_MELEE", "REACH_ATTACK"]));
    for id in ["base_pole", "absent"] {
        let result = data.run(&["--item-info", id]);
        assert!(!result.status.success());
        assert!(result.stdout.is_empty());
        assert!(String::from_utf8_lossy(&result.stderr).contains(id));
    }
}
