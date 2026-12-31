//! Create real profiles, gain skill and restore in another client process.
use super::*;

/// Compare the selected occupation with the independent creation preview.
/// A loaded service rifle must not cause a second kit to appear on restart.
#[test]
fn a_rifleman_keeps_his_issued_magazine_and_scrolled_skill_sheet() {
    let crt = Sandbox::pinned("");
    let preview = crt.replay(&["--character-info", "--profession", "soldier"]);
    let open = crt.replay(&[
        "--campaign",
        "--profession",
        "soldier",
        "--replay",
        "%]j",
        "--save",
        SAVE,
    ]);
    assert_eq!(open["character"], preview);
    assert_eq!(open["character_page"], 2);
    assert_eq!(open["character_offset"], 1);
    assert_eq!(open["training"]["skills"]["rifle"], 4);
    let gun = &open["equipment"]["ranged"];
    assert_eq!(gun["weapon"], "m4a1");
    assert_eq!(gun["rounds"], 30);
    assert_eq!(open, crt.replay(&["--load", SAVE, "--replay", ""]));
    let fired = crt.replay(&["--load", SAVE, "--replay", "%*d+.", "--save", SAVE]);
    assert_eq!(
        fired["equipment"]["ranged"]["magazine_instance"],
        gun["magazine_instance"]
    );
    assert_eq!(fired["equipment"]["ranged"]["rounds"], 29);
    assert_eq!(fired["training"]["practice"]["rifle"], 10);
    assert_eq!(fired["training"]["focus"], 98);
    assert_eq!(
        fired,
        crt.replay(&["--campaign", "--profession", "soldier", "--replay", "*d+."])
    );
    assert_eq!(open, crt.replay(&["--load", SAVE, "--replay", "r%]j"]));
}

/// Split a run before the first level-up and compare ammunition, recoil,
/// focus and total experience after the rest of the magazine is fired.
#[test]
fn skill_gain_changes_the_next_shot_across_processes() {
    let crt = Sandbox::pinned("");
    let sequence = |n| format!(":{}", "*d.".repeat(n));
    let mid = crt.replay(&[
        "--campaign",
        "--ranged-kit",
        "glock_19",
        "--replay",
        &sequence(7),
        "--save",
        SAVE,
    ]);
    assert_eq!(mid["training"]["skills"]["pistol"], 0);
    assert!(mid["training"]["practice"]["pistol"].as_u64().unwrap() > 0);
    let after = crt.replay(&["--load", SAVE, "--replay", &"*d.".repeat(8), "--save", SAVE]);
    assert_eq!(after["training"]["skills"]["pistol"], 1);
    assert!(after["training"]["focus"].as_u64() < mid["training"]["focus"].as_u64());
    assert_eq!(
        after,
        crt.replay(&[
            "--campaign",
            "--ranged-kit",
            "glock_19",
            "--replay",
            &sequence(15)
        ])
    );
    assert_eq!(after, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// A field medic and a resident must begin in the selected landscape.
/// Saving there retains the map, nearby loot, occupation and calendar.
#[test]
fn scenarios_place_real_starts_and_preserve_their_layout() {
    let crt = Sandbox::pinned("");
    for (scenario, job, location) in [
        ("last_flight", "medic_pilot", "sloc_field"),
        ("missed", "neighborhood_watch", "sloc_house"),
    ] {
        let here = crt.replay(&[
            "--campaign",
            "--scenario",
            scenario,
            "--profession",
            job,
            "--replay",
            "%",
            "--save",
            SAVE,
        ]);
        assert_eq!(here["character"]["location"], location);
        assert_eq!(
            here["start_site"]["position"],
            json!({"x":here["player"][0],"y":here["player"][1]})
        );
        assert_eq!(here["start_site"]["fallback"], false);
        assert_ne!(here["player"], json!([101, 77]));
        assert_eq!(here, crt.replay(&["--load", SAVE, "--replay", ""]));
        let moved = crt.replay(&["--load", SAVE, "--replay", "%.", "--save", SAVE]);
        assert_eq!(moved, crt.replay(&["--load", SAVE, "--replay", ""]));
    }
}

/// The holder of a v0.23 lamp did not have skills or character pages.
/// A restored light panel must continue to use those earlier rules.
#[test]
fn old_lamp_and_wait_survive_a_character_upgrade() {
    let crt = Sandbox::new("");
    fs::write(
        crt.dir.join(SAVE),
        include_bytes!("fixtures/light-023.json"),
    )
    .unwrap();
    let before = crt.replay(&["--load", SAVE, "--replay", "", "--save", SAVE]);
    assert_eq!(before["waiting"], true);
    assert!(before.get("training").is_none());
    let after = crt.replay(&["--load", SAVE, "--replay", "1^", "--save", SAVE]);
    assert_eq!(after["senses"]["lamp_seconds"], 9938);
    assert!(after.get("character").is_none());
    crt.reject(&["--load", SAVE, "--replay", "%"]);
}

/// Check the real command line lists and reject unbuyable levels, repeated
/// filters, incompatible combinations and over-budget builds before saving.
#[test]
fn character_queries_apply_the_same_constraints_as_play() {
    let crt = Sandbox::pinned("");
    for (flag, n) in [
        ("--list-scenarios", 40),
        ("--list-professions", 274),
        ("--list-skills", 28),
        ("--list-traits", 200),
    ] {
        assert_eq!(crt.success(&[flag]).lines().count(), n);
    }
    let jobs = crt.success(&["--list-professions", "--scenario", "evacuee"]);
    assert_eq!(jobs.lines().count(), 199);
    assert!(jobs.lines().any(|id| id == "soldier"));
    let hero = crt.replay(&[
        "--character-info",
        "--profession",
        "firefighter",
        "--intelligence",
        "10",
        "--skill",
        "melee:3",
    ]);
    assert_eq!(hero["skills"]["melee"], 7);
    assert_eq!(hero["stats"]["intelligence"], 10);
    for flags in [
        vec!["--profession", "medic_pilot"],
        vec!["--age", "255"],
        vec!["--skill", "melee:1"],
        vec!["--skill", "dodge:2", "--skill", "dodge:2"],
        vec!["--trait", "FASTLEARNER", "--trait", "SLOWLEARNER"],
        vec!["--trait", "FASTLEARNER", "--trait", "FASTLEARNER"],
        vec!["--intelligence", "21", "--freeform"],
        vec!["--perception", "20"],
        vec!["--start-location", "sloc_house"],
        vec!["--profession", "doctor", "--profession", "soldier"],
    ] {
        crt.reject(&[&["--campaign", "--replay", "", "--save", SAVE][..], &flags].concat());
        assert!(!crt.dir.join(SAVE).exists());
    }
    crt.reject(&["--survival", "--profession", "soldier", "--replay", ""]);
}

/// Combining two loaded starting guns must stow the issued rifle with
/// its magazine. After a pistol shot, swap guns across two file rewrites.
#[test]
fn explicit_sidearm_preserves_both_magazines() {
    let crt = Sandbox::pinned("");
    let fired = crt.replay(&[
        "--campaign",
        "--profession",
        "soldier",
        "--ranged-kit",
        "glock_19",
        "--replay",
        ":*d+.",
        "--save",
        SAVE,
    ]);
    let swapped = crt.replay(&["--load", SAVE, "--replay", ";29e", "--save", SAVE]);
    for (state, rifle) in [(&fired, false), (&swapped, true)] {
        let primary = instance(state, 29);
        let pistol = instance(state, 45);
        assert_eq!(primary["equipped"], rifle);
        assert_eq!(pistol["equipped"], !rifle);
        assert_eq!(primary["id"], "m4a1");
        assert_eq!(primary["gun"]["magazine_instance"], 30);
        assert_eq!(primary["gun"]["rounds"], 30);
        assert_eq!(pistol["id"], "glock_19");
        assert_eq!(pistol["gun"]["magazine_instance"], 46);
        assert_eq!(pistol["gun"]["rounds"], 14);
    }
    assert_eq!(swapped, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// Import a survivor with abilities above 20 and delete the BN file. Two
/// processes with a save between them must end like one, with the numbers
/// unchanged. A new character may still not start with more than 20.
#[test]
fn abilities_above_twenty_survive_a_save_in_another_process() {
    let crt = Sandbox::new("");
    let file = "strong.sav";
    let raw = json!({"turn":43200,"player":{
        "name":"Strong","stamina":8000,"str_max":30,"dex_max":45,"int_max":28,"per_max":35
    }});
    fs::write(crt.dir.join(file), format!("# version 30\n{raw}")).unwrap();
    let start = ["--import-bn", file, "--seed", "42", "--replay"];
    let whole = crt.replay(&[&start[..], &["d..&d."]].concat());
    let half = crt.replay(&[&start[..], &["d..", "--save", SAVE]].concat());
    fs::remove_file(crt.dir.join(file)).unwrap();
    assert_eq!(half["survivor"]["strength"], 30);
    assert_eq!(half["survivor"]["dexterity"], 45);
    assert_eq!(half["character"]["stats"]["intelligence"], 28);
    assert_eq!(half["character"]["stats"]["perception"], 35);
    assert_eq!(half, crt.replay(&["--load", SAVE, "--replay", ""]));
    assert_eq!(whole, crt.replay(&["--load", SAVE, "--replay", "&d."]));

    for flag in [
        "--strength",
        "--dexterity",
        "--intelligence",
        "--perception",
    ] {
        let create = ["--character-info", "--freeform", flag];
        crt.success(&[&create[..], &["20"]].concat());
        crt.reject(&[&create[..], &["21"]].concat());
    }
}

/// What: a new Soldier starts wearing both glove liners and tactical gloves,
/// toggling tactical gloves leaves the liners worn, and `--rules` of a release keeps
/// the legacy single glove slot. Why: verify issue #150 end to end across save
/// and reload without breaking older campaigns. How: inspect `soldier`
/// in current, `0.210.0` and `0.213.0` rules, toggle `gloves_tactical` by instance
/// id, and compare state after `--save` and `--load`.
#[test]
fn a_new_soldier_layers_gloves_while_released_rules_keep_one_slot() {
    let crt = Sandbox::new("");
    let glove = |state: &Value, id: &str| {
        state["item_instances"]
            .as_array()
            .unwrap()
            .iter()
            .find(|it| it["id"] == id)
            .unwrap()
            .clone()
    };

    let start = crt.replay(&[
        "--campaign",
        "--seed",
        "42",
        "--profession",
        "soldier",
        "--replay",
        "",
        "--save",
        SAVE,
    ]);
    let liner = glove(&start, "gloves_liner");
    let outer = glove(&start, "gloves_tactical");
    let outer_id = outer["instance"].as_u64().unwrap();
    assert_eq!(liner["equipped"], true);
    assert_eq!(outer["equipped"], true);
    assert_eq!(start["equipment"]["gloves"], "gloves_tactical");
    assert_eq!(start, crt.replay(&["--load", SAVE, "--replay", ""]));

    let removed = crt.replay(&[
        "--load",
        SAVE,
        "--replay",
        &format!(";{outer_id}e"),
        "--save",
        SAVE,
    ]);
    assert_eq!(glove(&removed, "gloves_liner")["equipped"], true);
    assert_eq!(glove(&removed, "gloves_tactical")["equipped"], false);
    assert_eq!(removed["equipment"]["gloves"], "gloves_liner");

    let reworn = crt.replay(&[
        "--load",
        SAVE,
        "--replay",
        &format!(";{outer_id}e"),
        "--save",
        SAVE,
    ]);
    assert_eq!(glove(&reworn, "gloves_liner")["equipped"], true);
    assert_eq!(glove(&reworn, "gloves_tactical")["equipped"], true);
    assert_eq!(reworn["equipment"]["gloves"], "gloves_tactical");
    assert_eq!(reworn, crt.replay(&["--load", SAVE, "--replay", ""]));

    for release in ["0.210.0", "0.213.0"] {
        let old = crt.replay(&[
            "--campaign",
            "--rules",
            release,
            "--seed",
            "42",
            "--profession",
            "soldier",
            "--replay",
            "",
            "--save",
            SAVE,
        ]);
        let old_outer_id = glove(&old, "gloves_tactical")["instance"].as_u64().unwrap();
        assert_eq!(glove(&old, "gloves_liner")["equipped"], true);
        assert_eq!(glove(&old, "gloves_tactical")["equipped"], false);
        assert_eq!(old["equipment"]["gloves"], "gloves_liner");
        let swapped = crt.replay(&[
            "--load",
            SAVE,
            "--replay",
            &format!(";{old_outer_id}e"),
            "--save",
            SAVE,
        ]);
        assert_eq!(glove(&swapped, "gloves_liner")["equipped"], false);
        assert_eq!(glove(&swapped, "gloves_tactical")["equipped"], true);
        assert_eq!(swapped["equipment"]["gloves"], "gloves_tactical");
        assert_eq!(swapped, crt.replay(&["--load", SAVE, "--replay", ""]));
    }
}

/// Explicit CLI `--campaign --scenario` launches enable `map_start` in the
/// open wave so `heli_crash` applies crash injuries and `mx_helicopter`, while
/// earlier `--rules` keep `map_start: false`. Setup: seed 42 `mili_pilot` at
/// `sloc_field` via `Sandbox::new`.
#[test]
fn cli_campaign_scenario_enables_map_start_and_heli_crash_injuries() {
    let crt = Sandbox::new("");
    let args = [
        "--campaign",
        "--freeform",
        "--seed",
        "42",
        "--scenario",
        "heli_crash",
        "--profession",
        "mili_pilot",
        "--start-location",
        "sloc_field",
        "--replay",
        "",
        "--save",
        SAVE,
    ];
    let old = crt.replay(&[&["--rules", "0.264.0"], &args[..]].concat());
    let old_slot: Value = serde_json::from_slice(&fs::read(crt.dir.join(SAVE)).unwrap()).unwrap();
    assert_eq!(old_slot["game"]["character"]["map_start"], Value::Null);
    assert!(old_slot["game"]["state"]["world"]["injuries"]["parts"]
        .as_array()
        .unwrap()
        .iter()
        .all(|p| p["hp"] == p["max_hp"]));
    let _ = old;

    let current = crt.replay(&args);
    let slot: Value = serde_json::from_slice(&fs::read(crt.dir.join(SAVE)).unwrap()).unwrap();
    assert_eq!(slot["game"]["character"]["map_start"], true);
    let injured = slot["game"]["state"]["world"]["injuries"]["parts"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["hp"].as_u64() < p["max_hp"].as_u64());
    assert!(
        injured,
        "expected HELI_CRASH injuries: {}",
        slot["game"]["state"]["world"]["injuries"]
    );
    assert_eq!(current, crt.replay(&["--load", SAVE, "--replay", ""]));
}
