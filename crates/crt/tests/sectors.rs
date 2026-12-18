//! Exercise linked survival zones through complete client processes.

use serde_json::{json, Value};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};

struct Run(PathBuf);

impl Run {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("crt-linked-{}-{label}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn invoke(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_crt"))
            .current_dir(&self.0)
            .arg("--data-dir")
            .arg(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
            .args(args)
            .output()
            .unwrap()
    }

    fn read(&self, args: &[&str]) -> String {
        let out = self.invoke(args);
        assert!(
            out.status.success(),
            "{args:?} {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    fn replay(&self, args: &[&str]) -> Value {
        serde_json::from_str(&self.read(args)).unwrap()
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// On an overnight break, leave the gun with one spent round on the cave
/// floor. New processes must preserve the gun, its embedded magazine and
/// the empty shelter hands without confusing the two coordinate systems.
#[test]
fn sector_retains_a_fired_weapon_and_its_physical_magazine() {
    let run = Run::new("cave");
    let home = run.replay(&[
        "--survival",
        "--sector",
        "cave",
        "--ranged-kit",
        "glock_19",
        "--replay",
        ":>*+.;14.<",
        "--save",
        "home.json",
    ]);
    assert_eq!(home["active_zone"], "valley");
    assert_eq!(home["world_size"], json!([120, 120]));
    assert_eq!(home["visited_zones"], json!(["cave", "valley"]));
    assert_eq!(home["equipment"]["weapon"], Value::Null);
    assert!(!home["item_instances"]
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["instance"] == 14));
    let cave = run.replay(&[
        "--load",
        "home.json",
        "--replay",
        ">",
        "--save",
        "away.json",
    ]);
    assert_eq!(cave["active_zone"], "cave");
    assert_eq!(cave["world_size"], json!([24, 24]));
    assert_eq!(cave["player"], json!([5, 9]));
    assert_eq!(cave["gate"], cave["player"]);
    let gun = cave["item_instances"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["instance"] == 14)
        .unwrap();
    assert_eq!(gun["position"], cave["gate"]);
    assert_eq!(gun["gun"]["rounds"], 14);
    assert_eq!(gun["gun"]["magazine_instance"], 15);
    let returned = run.replay(&["--load", "away.json", "--replay", ",14.;14e<"]);
    assert_eq!(returned["player"], home["player"]);
    assert_eq!(returned["equipment"]["ranged"], gun["gun"]);
    let live = run.replay(&[
        "--survival",
        "--sector",
        "cave",
        "--ranged-kit",
        "glock_19",
        "--replay",
        ":>*+.;14.<>,14.;14e<",
    ]);
    assert_eq!(returned, live);
}

/// Pick up a prisoner's shirt in the side map, return to the shelter and
/// finish the relay. Revisiting the prison must not respawn its occupants.
#[test]
fn side_trip_loot_and_kills_survive_a_return_and_transmission() {
    let run = Run::new("prison");
    let base = ["--survival", "--sector", "prison_1_b_9_hidden"];
    let away = run.replay(&[&base[..], &["--replay", ">sss", "--save", "away.json"]].concat());
    assert_eq!(away["kills"], 1);
    assert_eq!(away["monsters"].as_array().unwrap().len(), 1);
    let shirt = away["item_instances"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == "striped_shirt" && i["instance"].as_u64().unwrap() > 37)
        .unwrap();
    let id = shirt["instance"].as_u64().unwrap();
    let keys = format!(",{id}.<>");
    let again = run.replay(&[
        "--load",
        "away.json",
        "--replay",
        &keys,
        "--save",
        "resume.json",
    ]);
    assert_eq!(again["kills"], 1);
    assert_eq!(again["inventory"]["striped_shirt"], 1);
    assert_eq!(again["monsters"].as_array().unwrap().len(), 1);
    let route = run.read(&[&base[..], &["--route"]].concat());
    let after = run.replay(&[
        "--load",
        "resume.json",
        "--replay",
        &format!("<{}", route.trim()),
    ]);
    assert_eq!(after["phase"], "transmitted");
    assert_eq!(after["inventory"]["striped_shirt"], 1);
}

/// A quiet, nested rooftop is a valid supply stop. The original map listing
/// and the monster-only encounter mode must remain backward compatible.
#[test]
fn expanded_listing_and_quiet_sector_are_explicit() {
    let run = Run::new("expanded");
    let old = run.read(&["--list-maps"]);
    let all = run.read(&["--list-maps", "--expanded"]);
    assert_eq!((old.lines().count(), all.lines().count()), (2261, 2501));
    assert!(!old.lines().any(|id| id == "s_jewelry_roof"));
    assert!(all.lines().any(|id| id == "s_jewelry_roof"));
    assert!(all.lines().zip(all.lines().skip(1)).all(|(a, b)| a < b));
    let quiet = run.replay(&["--survival", "--sector", "s_jewelry_roof", "--replay", ">"]);
    assert_eq!(quiet["monsters"], json!([]));
    assert_eq!(quiet["elapsed_moves"], 100);
    assert_eq!(quiet["target"], quiet["gate"]);
    let bad = &[
        &["--encounter", "s_jewelry_roof", "--replay", ""][..],
        &["--sector", "cave", "--replay", ""],
        &[
            "--survival",
            "--sector",
            "cave",
            "--encounter",
            "cave",
            "--replay",
            "",
        ],
        &["--survival", "--sector", "cave", "--replay", "d>"],
        &["--survival", "--sector", "cave", "--replay", ">s<"],
        &["--survival", "--sector", "cave", "--replay", ";1."],
        &["--survival", "--sector", "__missing__", "--replay", ""],
        &["--survival", "--expanded", "--replay", ""],
    ];
    for args in bad {
        assert!(!run.invoke(args).status.success(), "{args:?}");
    }
}
