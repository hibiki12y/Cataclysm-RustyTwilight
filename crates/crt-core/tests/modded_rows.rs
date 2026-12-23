//! Rows of a mod that only newer rules read. An earlier release ignored them,
//! so they must not stop the campaign of that release from loading.
use crt_core::{mods::ModIndex, Catalog};
use serde_json::json;
use std::{fs, path::Path};

/// Load a mod with one row for every rule that wave 2 added to the catalog,
/// each of them broken. What: the load succeeds and names every row. Why: a
/// campaign of 0.207 or 0.208 loads its mods before it reads its save, so one
/// refused row would lose the campaign. How: a small core pack and a mod on
/// top of it go through the same loading as the mods of a player. A copy of a
/// morale type without a text is not broken, BN takes the text of the parent.
#[test]
fn a_mod_row_for_a_newer_rule_does_not_stop_the_load() {
    let dir = std::env::temp_dir().join(format!("crt-modded-rows-{}", std::process::id()));
    let core = json!([
        {"type":"MOD_INFO","id":"core","name":"core","core":true,"path":"data"},
    ]);
    let added = json!([
        {"type":"MOD_INFO","id":"odd","name":"odd","dependencies":["core"],"path":"data"},
    ]);
    let base = json!([
        {"type":"terrain","id":"t_dirt","name":"dirt","symbol":".","color":"brown","move_cost":2},
        {"type":"morale_type","id":"morale_food_good","text":"Enjoyed %s","permanent":true},
    ]);
    let tool = |id: &str, turns: serde_json::Value| {
        json!({"type":"TOOL","id":id,"name":id,"symbol":"/","weight":"1 kg","volume":"1 L",
            "turns_per_charge":turns})
    };
    let draw = json!({"type":"TOOL","id":"draw","name":"draw","symbol":"/","weight":"1 kg",
        "volume":"1 L","power_draw":"5 W"});
    let beast = |id: &str, more: serde_json::Value| {
        let mut row = json!({"type":"MONSTER","id":id,"name":id,"hp":2,"speed":0});
        for (key, value) in more.as_object().unwrap() {
            row[key] = value.clone();
        }
        row
    };
    let rows = json!([
        {"type":"morale_type","id":"copy","copy-from":"morale_food_good"},
        {"type":"morale_type","id":"mute"},
        {"type":"furniture","id":"f_zero","name":"z","symbol":"z","color":"red",
            "move_cost_mod":1,"required_str":-1,"workbench":{"multiplier":0}},
        {"type":"furniture","id":"f_heavy","name":"h","symbol":"h","color":"red",
            "move_cost_mod":1,"required_str":-1,"workbench":{"mass":"heavy"}},
        {"type":"vehicle_part","id":"loop_a","copy-from":"loop_b"},
        {"type":"vehicle_part","id":"loop_b","copy-from":"loop_a"},
        {"type":"effect_type","id":"dazed","dur_add_perc":"much"},
        {"type":"effect_type","id":"zapped","int_add_val":1.5},
        {"type":"effect_type","id":"pkill1","max_intensity":0},
        {"type":"effect_type","id":"glum","morale":"copy","base_mods":{"morale":["low"]}},
        tool("less", json!(-1)),
        tool("half", json!(1.5)),
        draw,
        beast("bred_count", json!({"reproduction":{"baby_count":"many"}})),
        beast("bred_timer", json!({"reproduction":{"baby_timer":"soon"}})),
        beast("bred_young", json!({"reproduction":{"baby_monster":3}})),
        beast("bred_egg", json!({"reproduction":{"baby_egg":["a"]}})),
        beast("bred_season", json!({"baby_flags":"SPRING"})),
        // BN reads each of these numbers and drops the fraction.
        beast("bred_fraction", json!({"reproduction":
            {"baby_monster":"bred_count","baby_count":2.5,"baby_timer":1.5}})),
    ]);
    for (name, info, data) in [("core", core, base), ("odd", added, rows)] {
        let folder = dir.join(name).join("data");
        fs::create_dir_all(&folder).unwrap();
        fs::write(dir.join(name).join("modinfo.json"), info.to_string()).unwrap();
        fs::write(folder.join("rows.json"), data.to_string()).unwrap();
    }
    let loaded = ModIndex::discover(&dir)
        .unwrap()
        .resolve(&["odd"])
        .unwrap()
        .load_for_mission();
    fs::remove_dir_all(dir).unwrap();
    let data = loaded.unwrap();
    let copy = data.morale_type("copy").unwrap();
    assert_eq!((copy.text.as_str(), copy.permanent), ("Enjoyed %s", true));
    assert!(data.morale_type("mute").is_none());
    let report = data.tolerated_rows().join("\n");
    assert_eq!(data.tolerated_rows().len(), 17, "{report}");
    for named in [
        "missing morale type text",
        "f_zero",
        "f_heavy",
        "loop_a",
        "loop_b",
        "effect dazed",
        "effect zapped",
        "effect pkill1",
        "non-numeric effect mood",
        "less: turns_per_charge",
        "half: turns_per_charge",
        "draw: power_draw",
        "bred_count: reproduction.baby_count",
        "bred_timer: reproduction.baby_timer",
        "bred_young: reproduction.baby_monster",
        "bred_egg: reproduction.baby_egg",
        "bred_season: baby_flags",
    ] {
        assert!(report.contains(named), "{named}: {report}");
    }
}

/// What: the game and every mod that ships with it load without a single
/// left-out row. Why: the load now tolerates rows that it cannot read, which
/// must not hide a mistake in the shipped data. How: load each mod with its
/// dependencies and ask the catalog what it left out.
#[test]
fn the_shipped_data_has_no_left_out_rows() {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let game = Catalog::load(&data.join("json")).unwrap();
    assert_eq!(game.tolerated_rows(), [""; 0]);
    let index = ModIndex::discover(&data.join("mods")).unwrap();
    let mut failed = Vec::new();
    for id in index.entries().keys() {
        match index.resolve_existing(&[id]).unwrap().load_for_mission() {
            Ok(data) => assert_eq!(data.tolerated_rows(), [""; 0], "{id}"),
            Err(e) => failed.push(format!("{id}: {e:#}")),
        }
    }
    assert_eq!(failed, [""; 0]);
}
