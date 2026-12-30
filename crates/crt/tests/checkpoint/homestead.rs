//! Drive permanent map edits and local power through the same save slot.
use super::*;

/// The shelter is an unlit basement and a chair needs light: take the
/// flashlight from the square to the north, step back and switch it on.
const CARPENTER: &[&str] = &[
    "--campaign",
    "--skill",
    "fabrication:2",
    "--shelter-item",
    "flashlight",
];
const GARDEN: &str = "aeddvawssssssssssssss|6t.|6s*2.";

/// A search includes reserved keys. Resume while entering its last letters,
/// then move the newly built chair and bash it to verify both changed cells.
#[test]
fn restore_a_search_then_build_move_and_break_a_chair() {
    let crt = Sandbox::new("");
    let mut args = CARPENTER.to_vec();
    args.extend(["--replay", "ws^aeddva|1b/constr_ch", "--save", SAVE]);
    let search = crt.replay(&args);
    assert_eq!(search["homestead"]["editing"], true);
    // 287 of them put the pocket knife away and take the bat in hand.
    assert_eq!(search["elapsed_moves"], 1123);
    assert_eq!(search, crt.replay(&["--load", SAVE, "--replay", ""]));
    let first = crt.replay(&["--load", SAVE, "--replay", "air..", "--save", SAVE]);
    assert_eq!(first["current_build"]["blueprint"], "constr_chair");
    assert_eq!(first["current_build"]["worked"], 60_000);
    assert_eq!(first["current_build"]["total"], 180_000);
    assert_eq!(first["homestead_report"]["completed"], false);
    let boards = |v: &Value| {
        v["item_instances"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|it| it["id"] == "2x4")
            .map(|it| it["instance"].as_u64().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(boards(&first).len(), 4);
    assert_eq!(boards(&first), boards(&search));
    let pending = fs::read(crt.dir.join(SAVE)).unwrap();
    crt.reject(&["--load", SAVE, "--replay", "d|>", "--save", SAVE]);
    assert_eq!(fs::read(crt.dir.join(SAVE)).unwrap(), pending);
    let second = crt.replay(&["--load", SAVE, "--replay", "|>", "--save", SAVE]);
    assert_eq!(second["current_build"]["worked"], 120_000);
    assert_eq!(boards(&second), boards(&first));
    let built = crt.replay(&["--load", SAVE, "--replay", "|>|1", "--save", SAVE]);
    assert!(built["current_build"].is_null());
    assert_eq!(built["homestead_report"]["completed"], true);
    assert_eq!(built["elapsed_moves"], 181_123);
    assert_eq!(built["homestead"]["furniture"], "f_chair");
    assert_eq!(built["homestead_report"]["moves"], 60_000);
    assert_eq!(built["grid"]["stored_kj"], 127);
    assert!(built["item_instances"]
        .as_array()
        .unwrap()
        .iter()
        .all(|item| item["id"] != "2x4"));
    let moved = crt.replay(&["--load", SAVE, "--replay", "m4.|4", "--save", SAVE]);
    assert_eq!(moved["homestead"]["furniture"], "f_chair");
    assert_eq!(
        moved["homestead_report"]["destination"],
        moved["homestead"]["position"]
    );
    assert_eq!(moved["homestead_report"]["moves"], 200);
    assert_eq!(moved, crt.replay(&["--load", SAVE, "--replay", ""]));
    let debris = crt.replay(&["--load", SAVE, "--replay", "x.|4", "--save", SAVE]);
    assert!(debris["homestead"]["furniture"].is_null());
    assert_eq!(debris["homestead_report"]["completed"], true);
    assert_eq!(debris, crt.replay(&["--load", SAVE, "--replay", ""]));
    let mut args = CARPENTER.to_vec();
    args.extend(["--replay", "ws^aeddva|1b/constr_chair..|>|>|1m4.|4x.|4"]);
    assert_eq!(debris, crt.replay(&args));
}

/// In drizzle a panel supplies 44 kJ in ten minutes. The ceiling lamp
/// waits for power and turning it off must stop the scheduled drain.
#[test]
fn real_shelter_panel_lamp_and_charger_have_one_shared_balance() {
    let crt = Sandbox::pinned("");
    let on = crt.replay(&["--campaign", "--replay", "|7v.~2~2|7", "--save", SAVE]);
    assert_eq!(on["homestead"]["furniture"], "f_olight_on");
    assert_eq!(on["grid"]["capacity_kj"], 10_000);
    assert_eq!(on["grid"]["stored_kj"], 44);
    let off = crt.replay(&["--load", SAVE, "--replay", "v.~2|7", "--save", SAVE]);
    assert_eq!(off["homestead"]["furniture"], "f_olight_off");
    assert_eq!(off["grid"]["stored_kj"], 44);
    let charged = crt.replay(&["--load", SAVE, "--replay", "|w;57c40.", "--save", SAVE]);
    assert_eq!(instance(&charged, 57)["battery"]["charges"], 140);
    assert_eq!(charged["grid"]["stored_kj"], 4);
    let last = crt.replay(&["--load", SAVE, "--replay", ";57c50.", "--save", SAVE]);
    assert_eq!(instance(&last, 57)["battery"]["charges"], 144);
    assert_eq!(last["grid"]["stored_kj"], 0);
    assert_eq!(last, crt.replay(&["--load", SAVE, "--replay", ""]));
    let dark = crt.replay(&["--campaign", "--start-hour", "0", "--replay", "|7v.~3|7"]);
    assert_eq!(dark["homestead"]["furniture"], "f_olight");
    assert_eq!(dark["grid"]["stored_kj"], 0);
}

/// After the fight outside the shelter, plant a carried seed. A premature
/// harvest or a fill attempt with no free capacity must not rewrite the slot.
#[test]
fn the_east_plot_and_west_pump_survive_a_round_trip() {
    let crt = Sandbox::pinned("");
    let planted = crt.replay(&[
        "--campaign",
        "--start-day",
        "18",
        "--season-days",
        "14",
        "--replay",
        &format!("{GARDEN}|6"),
        "--save",
        SAVE,
    ]);
    assert_eq!(planted["player"], json!([101, 82]));
    assert_eq!(planted["kills"], 1);
    assert_eq!(planted["homestead"]["crop"]["stage"], "seed");
    assert_eq!(planted["homestead"]["crop"]["seed"], "seed_zucchini");
    let bytes = fs::read(crt.dir.join(SAVE)).unwrap();
    for keys in ["h.", "4f."] {
        crt.reject(&["--load", SAVE, "--replay", keys, "--save", SAVE]);
        assert_eq!(bytes, fs::read(crt.dir.join(SAVE)).unwrap());
    }
    let pump = crt.replay(&["--load", SAVE, "--replay", "4f", "--save", SAVE]);
    assert_eq!(pump["homestead"]["terrain"], "t_water_pump");
    assert_eq!(pump["homestead"]["matches"], 0);
    assert_eq!(pump, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// Grow a real zucchini across a week. Draw and purify 24 servings,
/// reusing the same canteen, then collect and reload the actual harvest.
#[test]
#[ignore = "seven days of field work and four restarts"]
fn seven_days_from_planting_to_a_saved_harvest() {
    let crt = Sandbox::pinned("");
    let mut keys = format!("{GARDEN}~7");
    crt.replay(&[
        "--campaign",
        "--start-day",
        "18",
        "--season-days",
        "14",
        "--replay",
        &keys,
        "--save",
        SAVE,
    ]);
    for i in 0..4 {
        let work = format!("~7;{}!{}|4f.+/water_clean.*6.+>", 71 + i, ";14!".repeat(6));
        keys.push_str(&work);
        let night = crt.replay(&["--load", SAVE, "--replay", &work, "--save", SAVE]);
        assert_eq!(instance(&night, 14)["contents"]["id"], "water_clean");
        assert_eq!(instance(&night, 14)["contents"]["charges"], 6);
        assert_eq!(instance(&night, 58)["contents"]["instance"], 59);
        assert_eq!(
            instance(&night, 57)["battery"]["charges"],
            100 - 18 * (i + 1)
        );
        assert!(night["current_craft"].is_null());
    }
    let end = "~7;75!~7|6h.";
    keys.push_str(end);
    let harvest = crt.replay(&["--load", SAVE, "--replay", end, "--save", SAVE]);
    assert_eq!(harvest["phase"], "exploring");
    assert_eq!(harvest["homestead_report"]["harvested"], 3);
    for name in ["zucchini", "seed_zucchini", "withered"] {
        assert!(harvest["item_instances"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["id"] == name && i["position"] == json!([102, 82])));
    }
    assert_eq!(harvest, crt.replay(&["--load", SAVE, "--replay", ""]));
    assert_eq!(
        harvest,
        crt.replay(&[
            "--campaign",
            "--start-day",
            "18",
            "--season-days",
            "14",
            "--replay",
            &keys
        ])
    );
}

/// Check the CLI against the real carpentry plan. A previous checkpoint
/// can finish its batch but cannot retroactively acquire a power grid.
#[test]
fn previous_workbench_and_construction_queries_use_distinct_rules() {
    let crt = Sandbox::pinned("");
    assert_eq!(crt.success(&["--list-constructions"]).lines().count(), 591);
    let plan = crt.replay(&["--construction-info", "constr_chair"]);
    assert_eq!(plan["duration_moves"], 180_000);
    assert_eq!(plan["skills"]["fabrication"], 2);
    assert_eq!(plan["post_furniture"], "f_chair");
    for args in [
        vec!["--construction-info", "missing"],
        vec!["--campaign", "--list-constructions"],
        vec!["--survival", "--replay", "|"],
    ] {
        crt.reject(&args);
    }
    fs::write(
        crt.dir.join(SAVE),
        include_bytes!("fixtures/craft-025.json"),
    )
    .unwrap();
    let old = crt.replay(&["--load", SAVE, "--replay", "+>", "--save", SAVE]);
    assert!(old.get("grid").is_none());
    assert_eq!(old["craft_report"]["moves"], 2400);
    assert_eq!(
        old["craft_report"]["produced"].as_array().unwrap().len(),
        13
    );
    crt.reject(&["--load", SAVE, "--replay", "|"]);
    assert_eq!(old, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// Save with a pump selected, then again with the bottle open. A fresh
/// process must apply exactly the displayed time and use just one tablet.
#[test]
fn water_source_roll_and_purification_resume_on_the_same_liquid() {
    let crt = Sandbox::pinned("");
    let pump = crt.replay(&[
        "--campaign",
        "--seed",
        "24",
        "--shelter-item",
        "pur_tablets",
        "--replay",
        "aeddvawssssssssssssss;58!|4f",
        "--save",
        SAVE,
    ]);
    assert_eq!(pump["homestead"]["poison_one_in"], 3);
    assert_eq!(pump["homestead"]["fill_charges"], 1);
    assert_eq!(pump["homestead"]["vessel"], 58);
    let raw = crt.replay(&["--load", SAVE, "--replay", ".;58", "--save", SAVE]);
    assert_eq!(
        raw["homestead_report"]["moves"],
        pump["homestead"]["fill_moves"]
    );
    let bottle = instance(&raw, 58);
    assert_eq!(bottle["contents"]["poison"], 4);
    assert_eq!(bottle["contents"]["instance"], 59);
    let plan = &bottle["food"]["purification"];
    assert_eq!(plan["tool"], 12);
    assert_eq!(plan["charges"], 1);
    let clean = crt.replay(&["--load", SAVE, "--replay", "y", "--save", SAVE]);
    assert_eq!(
        clean["elapsed_moves"].as_u64().unwrap() - raw["elapsed_moves"].as_u64().unwrap(),
        plan["moves"]
    );
    let contents = &instance(&clean, 58)["contents"];
    assert_eq!(contents["instance"], 59);
    assert_eq!(contents["id"], "water_clean");
    assert_eq!(contents["charges"], 2);
    assert!(contents.get("poison").is_none());
    assert_eq!(instance(&clean, 12)["pack_charges"], 14);
    assert_eq!(instance(&clean, 13)["pack_charges"], 15);
    let bytes = fs::read(crt.dir.join(SAVE)).unwrap();
    crt.reject(&["--load", SAVE, "--replay", ";58y", "--save", SAVE]);
    assert_eq!(fs::read(crt.dir.join(SAVE)).unwrap(), bytes);
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", ""]), clean);
}

/// Carry an empty bottle to the same well. A poisoned drink must leave
/// both the illness and the remaining serving intact on reload.
#[test]
fn water_source_poison_survives_drinking_and_reloading() {
    let crt = Sandbox::pinned("");
    let poisoned = crt.replay(&[
        "--campaign",
        "--seed",
        "24",
        "--shelter-item",
        "bottle_plastic",
        "--replay",
        "aeddvawssssssssssssss|4f.;12!",
        "--save",
        SAVE,
    ]);
    assert_eq!(instance(&poisoned, 12)["contents"]["charges"], 1);
    assert_eq!(instance(&poisoned, 12)["contents"]["poison"], 4);
    assert_eq!(poisoned["needs"]["sickness_seconds"], 7197);
    assert_eq!(poisoned["tactics"]["conditions"]["poisoned"], 23742);
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", ""]), poisoned);
}
