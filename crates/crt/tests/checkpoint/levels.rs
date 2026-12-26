//! Cross-process stairways, assembled buildings and locked scenario starts.
use super::*;

/// Start a real challenge on the plant's upper floor, then load from
/// both sides of its ladder. Restart must return to the same initial roll.
#[test]
fn nuclear_plant_reloads_both_sides_of_the_ladder() {
    let crt = Sandbox::new("");
    let initial = crt.replay(&[
        "--campaign",
        "--seed",
        "0",
        "--scenario",
        "nuclear_plant_start",
        "--start-location",
        "nuclear_plant",
        "--replay",
        "",
        "--save",
        SAVE,
    ]);
    assert_eq!(initial["start_site"]["fallback"], false);
    assert_eq!(initial["region"]["z"], 1);
    assert_eq!(initial["stairs"]["down"], true);
    let bytes = fs::read(crt.dir.join(SAVE)).unwrap();
    let slot: Value = serde_json::from_slice(&bytes).unwrap();
    let floor = &slot["game"]["starting_floor"];
    assert_eq!(floor["building"], "nuclear power plant");
    assert_ne!(floor["layout_seed"].as_u64().unwrap(), 0);
    assert_eq!(floor["stairs"].as_array().unwrap().len(), 1);
    let down = crt.replay(&["--load", SAVE, "--replay", "[", "--save", SAVE]);
    assert_eq!(down["region"]["z"], 0);
    assert_eq!(down["stairs"]["up"], true);
    let back = crt.replay(&["--load", SAVE, "--replay", "]", "--save", SAVE]);
    assert_eq!(back["region"]["z"], 1);
    assert_eq!(back["player"], initial["player"]);
    assert_eq!(back, crt.replay(&["--load", SAVE, "--replay", ""]));
    assert_eq!(initial, crt.replay(&["--load", SAVE, "--replay", "r"]));
}

/// Leave a sixth-floor roof via the west gate, save in the valley and
/// come back in a new process. The return must use the same building.
#[test]
fn rooftop_building_survives_a_visit_to_the_valley() {
    let crt = Sandbox::new("");
    let valley = crt.replay(&[
        "--campaign",
        "--seed",
        "12345",
        "--freeform",
        "--start-location",
        "sloc_apartments_rooftop",
        "--replay",
        "[[[[[[ggg>a",
        "--save",
        SAVE,
    ]);
    assert_eq!(valley["active_zone"], "valley");
    assert_eq!(valley["player"], json!([119, 60]));
    let back = crt.replay(&["--load", SAVE, "--replay", "d", "--save", SAVE]);
    assert_eq!(back["active_zone"], "frontier/1/0");
    assert_eq!(back["player"], json!([0, 24]));
    assert_eq!(back["start_site"], valley["start_site"]);
    assert_eq!(back, crt.replay(&["--load", SAVE, "--replay", ""]));
    let restart = crt.replay(&["--load", SAVE, "--replay", "r"]);
    assert_eq!(restart["region"]["z"], 6);
    assert_eq!(restart["start_site"], valley["start_site"]);
}

/// The lab at seed 66 rolls a factory conversion on the parked first
/// basement. Check the installed magazine and resume in a fresh process.
#[test]
fn lab_equipment_survives_a_fresh_process() {
    let crt = Sandbox::new("");
    let start = crt.replay(&[
        "--campaign",
        "--freeform",
        "--seed",
        "66",
        "--start-location",
        "sloc_lab_concourse_area",
        "--save",
        SAVE,
        "--replay",
        "",
    ]);
    assert_eq!(start["region"]["z"], -3);
    let original = fs::read(crt.dir.join(SAVE)).unwrap();
    let slot: Value = serde_json::from_slice(&original).unwrap();
    let floor = slot["game"]["state"]["world"]["zones"]
        .as_array()
        .unwrap()
        .iter()
        .find(|zone| zone["id"] == "level/1/0/-1")
        .unwrap();
    let item = floor["ground"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["object"]["kind"] == "hk_ump45_retool_40")
        .unwrap();
    assert_eq!(item["gun_mods"][0]["kind"], "retool_ump45_40");
    assert_eq!(item["magazine"]["kind"], "ump40mag");
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", ""]), start);
    assert_eq!(fs::read(crt.dir.join(SAVE)).unwrap(), original);
}

/// A direct crossing costs one turn and clears the selected surface exit.
/// Pick up the very same bat after leaving it in an unlit, sheltered basement.
#[test]
fn dark_basement_keeps_the_bat_and_the_open_door() {
    let crt = Sandbox::pinned("");
    let down = crt.replay(&["--campaign", "--replay", "aewg[;2.", "--save", SAVE]);
    assert_eq!(down["active_zone"], "level/0/0/-1");
    assert_eq!(down["region"]["map"], "shelter_under");
    assert_eq!(down["player"], json!([11, 15]));
    assert_eq!(down["elapsed_moves"], 400);
    assert_eq!(down["exits"], json!([]));
    assert!(down["guide_exit"].is_null());
    assert_eq!(down["stairs"], json!({"up":true,"down":false}));
    assert_eq!(down["sheltered"], true);
    assert_eq!(down["senses"]["ambient_light"], 0);
    assert_eq!(down["grid"]["solar_watts"], 0);
    assert_eq!(instance(&down, 2)["position"], down["player"]);
    assert_eq!(
        down,
        crt.replay(&["--load", SAVE, "--replay", "", "--save", SAVE])
    );
    let back = crt.replay(&["--load", SAVE, "--replay", "]", "--save", SAVE]);
    assert_eq!(back["player"], json!([100, 76]));
    assert!(back["item_instances"]
        .as_array()
        .unwrap()
        .iter()
        .all(|it| it["instance"] != 2));
    let got = crt.replay(&["--load", SAVE, "--replay", "[,2.", "--save", SAVE]);
    assert_eq!(got["inventory"]["bat"], 1);
    assert!(instance(&got, 2)["position"].is_null());
    assert_eq!(got, crt.replay(&["--campaign", "--replay", "aew[;2.][,2."]));
    let open = crt.replay(&["--campaign", "--replay", "y[^dddddaaaa]", "--save", SAVE]);
    assert_eq!(open["elapsed_moves"], 1341);
    let through = crt.replay(&["--load", SAVE, "--replay", "[dddd"]);
    assert_eq!(through["player"], json!([15, 15]));
    assert_eq!(through["elapsed_moves"], 1841);
}

/// Use the ladder at the actual radio tower and refuse a seventh ascent.
/// Resume at the top and follow the six saved landings back to the valley.
#[test]
fn tower_height_and_return_are_persistent() {
    let crt = Sandbox::pinned("");
    let path = "aeddva!yssssnnnddduwwwwwwwwwuwwwwwwdddddwwwwwwwwwwwwwwwwwwwwwwwwuuuuuuuuuuuuuuuuuwuuuuwwwwwu]]]]]]";
    let top = crt.replay(&["--campaign", "--replay", path, "--save", SAVE]);
    assert_eq!(top["kills"], 2);
    assert_eq!(top["region"]["z"], 6);
    assert_eq!(top["region"]["map"], "radio_tower_top");
    assert_eq!(top["stairs"], json!({"down":true,"up":false}));
    assert_eq!(top["visited_zones"].as_array().unwrap().len(), 7);
    crt.reject(&["--load", SAVE, "--replay", "]", "--save", SAVE]);
    let back = crt.replay(&["--load", SAVE, "--replay", "[[[[[[", "--save", SAVE]);
    assert_eq!(back["player"], json!([115, 28]));
    assert_eq!(back["stairs"], json!({"down":false,"up":true}));
    assert_eq!(back["region"]["z"], 0);
    assert_eq!(
        back,
        crt.replay(&["--campaign", "--replay", &format!("{path}[[[[[[")])
    );
}

/// A basement scenario starts on its own floor. Verify the actual gas
/// placements, the paired landing, a restart and the separate one-way house.
#[test]
fn starting_floor_fields_and_exit_rules_survive_reload() {
    let crt = Sandbox::pinned("");
    let args = [
        "--campaign",
        "--seed",
        "43",
        "--scenario",
        "basement_dweller",
        "--start-location",
        "sloc_basement_meth",
        "--replay",
    ];
    let initial = crt.replay(&[&args[..], &["", "--save", SAVE]].concat());
    assert_eq!(initial["start_site"]["fallback"], false);
    assert_eq!(initial["active_zone"], "scenario/lower");
    assert_eq!(initial["player"], json!([15, 14]));
    let slot: Value = serde_json::from_slice(&fs::read(crt.dir.join(SAVE)).unwrap()).unwrap();
    let world = &slot["game"]["state"]["world"];
    assert_eq!(world["environment"]["here"].as_object().unwrap().len(), 5);
    assert_eq!(
        world["environment"]["here"]["302"]["fd_toxic_gas"]["intensity"],
        3
    );
    assert_eq!(world["senses"]["zones"]["valley"]["memory"], json!({}));
    let house = crt.replay(&["--load", SAVE, "--replay", "]", "--save", SAVE]);
    assert_eq!(house["player"], json!([87, 86]));
    let back = crt.replay(&["--load", SAVE, "--replay", "[", "--save", SAVE]);
    assert_eq!(back["elapsed_moves"], 200);
    assert_eq!(back["player"], initial["player"]);
    assert_eq!(back, crt.replay(&[&args[..], &["]["]].concat()));
    assert_eq!(initial, crt.replay(&["--load", SAVE, "--replay", "r"]));
    let one = crt.replay(&[
        "--campaign",
        "--scenario",
        "basement_dweller",
        "--start-location",
        "sloc_basement_game",
        "--replay",
        "",
        "--save",
        SAVE,
    ]);
    assert_eq!(one["stairs"]["one_way"], true);
    let outside = crt.replay(&["--load", SAVE, "--replay", "]", "--save", SAVE]);
    assert_eq!(outside["stairs"]["down"], false);
    crt.reject(&["--load", SAVE, "--replay", "[", "--save", SAVE]);
    assert_eq!(outside, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// At the hospital only the north and west edges connect. Follow the guide,
/// then cross twice and confirm all nine wards, occupants and supplies remain.
#[test]
fn a_building_keeps_its_connected_exits_and_original_sections() {
    let crt = Sandbox::pinned("");
    let start = crt.replay(&[
        "--campaign",
        "--site",
        "hospital",
        "--replay",
        "g",
        "--save",
        SAVE,
    ]);
    assert_eq!(start["world_size"], json!([72, 72]));
    assert_eq!(start["site"]["sections"].as_array().unwrap().len(), 9);
    assert_eq!(start["exits"].as_array().unwrap().len(), 2);
    assert_eq!(start["guide_exit"], "west");
    let guide = crt.replay(&["--load", SAVE, "--replay", "g"]);
    assert_eq!(guide["guide_exit"], "north");
    let back = crt.replay(&["--load", SAVE, "--replay", "ad", "--save", SAVE]);
    assert_eq!(back["elapsed_moves"], 200);
    assert_eq!(back["player"], start["player"]);
    let initial = start["item_instances"].as_array().unwrap();
    let current = back["item_instances"].as_array().unwrap();
    assert_eq!(initial.len(), current.len());
    for (before, after) in initial.iter().zip(current) {
        for field in ["instance", "id", "position", "count"] {
            assert_eq!(before[field], after[field]);
        }
        if let Some(age) = before["food"]["age_seconds"].as_u64() {
            let rate = before["food"]["temperature"]["rot_per_hour"]
                .as_u64()
                .unwrap_or(3600);
            // The food in a sealed can does not age.
            let sealed = before["food"]["preserved"] == true;
            let aged = if sealed { 0 } else { 2 * rate / 3600 };
            assert_eq!(after["food"]["age_seconds"], age + aged);
        }
    }
    let sites = crt.success(&["--list-sites", "--seed", "42"]);
    for name in [
        "hospital",
        "town_hall",
        "campground",
        "school",
        "water_tower",
    ] {
        assert!(sites.lines().any(|id| id == name), "{name}");
    }
    assert_eq!(
        back["monsters"].as_array().unwrap().len(),
        start["monsters"].as_array().unwrap().len()
    );
    assert_eq!(back, crt.replay(&["--load", SAVE, "--replay", ""]));
    assert_eq!(
        start["site"],
        crt.replay(&["--load", SAVE, "--replay", "r"])["site"]
    );
}

/// Cross the upper section of the real town hall and reload before stepping
/// back. The footprint offsets must return the player to the same stair.
#[test]
fn town_hall_upper_story_is_a_distinct_map() {
    let crt = Sandbox::pinned("");
    let path = "!uwwwwwwwwwwwwwwwwwwwwuudddddddddddndddnnnssnnnsssbbbssssss]";
    let up = crt.replay(&[
        "--campaign",
        "--site",
        "town_hall",
        "--replay",
        path,
        "--save",
        SAVE,
    ]);
    assert_eq!(up["site"]["floors"], json!([0, 1, 2]));
    assert_eq!(up["active_zone"], "level/1/0/1");
    assert_eq!(up["player"], json!([20, 21]));
    assert_eq!(up["stairs"]["down"], true);
    let back = crt.replay(&["--load", SAVE, "--replay", "[", "--save", SAVE]);
    assert_eq!(back["player"], up["player"]);
    assert_eq!(back["active_zone"], "frontier/1/0");
    assert_eq!(
        back,
        crt.replay(&[
            "--campaign",
            "--site",
            "town_hall",
            "--replay",
            &format!("{path}[")
        ])
    );
}

/// Run past the aiming turret to reach the reader alive. Check that the
/// swipe requires a card, consumes just one and disarms without a kill.
#[test]
fn the_science_card_is_spent_only_by_a_successful_swipe() {
    let crt = Sandbox::pinned("");
    let args = [
        "--campaign",
        "--scenario",
        "lab_chal",
        "--start-location",
        "sloc_lab_finale",
        "--seed",
        "10",
        "--replay",
    ];
    let no_card = "]!wwwwwwwwwwwwwwwwwwww|7c.";
    let refused = crt.run(&[&args[..], &[no_card]].concat());
    assert!(!refused.status.success() && refused.stdout.is_empty());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("no ID card"));
    let run = "ddddu,/id_science..aaaab]!wwwwwwwwwwwwwww";
    let crossing = crt.replay(&[&args[..], &[run, "--save", SAVE]].concat());
    let guard = crossing["monsters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == "mon_turret_light" && m["visible"] == true)
        .unwrap();
    assert_eq!(guard["gun_attacks"][0]["shots"], 90);
    assert!(guard["gun_attacks"][0]["aimed"].as_u64().unwrap() > 0);
    let approach = "wwwww|7c";
    let at_reader = format!("{run}{approach}");
    let ready = crt.replay(&["--load", SAVE, "--replay", approach, "--save", SAVE]);
    assert_eq!(ready["hp"], 100);
    assert_eq!(ready["homestead"]["terrain"], "t_card_science");
    let card = ready["item_instances"]
        .as_array()
        .unwrap()
        .iter()
        .find(|it| it["id"] == "id_science" && it["position"].is_null())
        .unwrap();
    let physical = card["instance"].as_u64().unwrap();
    assert_eq!(ready["inventory"]["id_science"], 1);
    let open = crt.replay(&["--load", SAVE, "--replay", ".", "--save", SAVE]);
    assert_eq!(open["homestead_report"]["input"], "card");
    assert_eq!(open["homestead_report"]["moves"], 100);
    assert!(open["inventory"].get("id_science").is_none());
    assert!(open["item_instances"]
        .as_array()
        .unwrap()
        .iter()
        .all(|it| it["instance"] != physical));
    assert_eq!(
        open["monsters"].as_array().unwrap().len() + 1,
        ready["monsters"].as_array().unwrap().len()
    );
    assert_eq!(open["kills"], ready["kills"]);
    assert_eq!(open["tactics"]["corpses"], ready["tactics"]["corpses"]);
    assert_eq!(open, crt.replay(&["--load", SAVE, "--replay", ""]));
    let outside = crt.replay(&["--load", SAVE, "--replay", "www", "--save", SAVE]);
    assert_eq!(outside["player"], json!([35, 47]));
    assert_eq!(
        outside,
        crt.replay(&[&args[..], &[&format!("{at_reader}.www")]].concat())
    );
}

/// The water tower has no standard BN scenario. Use its freeform shaft,
/// climb from the shifted reservoir to the roof and resume a risky descent.
#[test]
fn shaft_drop_and_fence_escape_use_the_real_ground_floor() {
    let crt = Sandbox::pinned("");
    let args = [
        "--campaign",
        "--freeform",
        "--start-location",
        "water_tower",
        "--replay",
    ];
    let tank = crt.replay(&[&args[..], &["w[", "--save", SAVE]].concat());
    assert_eq!(tank["start_site"]["map"], "water_tower_-1zl");
    assert_eq!(tank["site"]["floors"], json!([-2, -1, 0, 1, 2, 3, 4, 5]));
    assert_eq!(tank["player"], json!([35, 35]));
    assert_eq!(tank["world_size"], json!([72, 72]));
    let top = crt.replay(&["--load", SAVE, "--replay", "]s]w]s]w]s]w]", "--save", SAVE]);
    assert_eq!(top["region"]["z"], 5);
    assert_eq!(top["visited_zones"].as_array().unwrap().len(), 9);
    let ledge = "]w]s]w]wwwwyyy|4g.wyaaa|4n";
    let warned = crt.replay(&[
        "--load",
        SAVE,
        "--replay",
        &format!("r{ledge}"),
        "--save",
        SAVE,
    ]);
    assert_eq!(warned["homestead"]["drop_levels"], 3);
    assert_eq!(warned["region"]["z"], 3);
    let fall = crt.replay(&["--load", SAVE, "--replay", ".", "--save", SAVE]);
    assert_eq!(fall["player"], json!([3, 2]));
    assert_eq!(fall["region"]["z"], 0);
    assert!((1..100).contains(&fall["hp"].as_u64().unwrap()));
    assert_eq!(fall, crt.replay(&["--load", SAVE, "--replay", ""]));
    let escape = "sssssssssb|4u.a";
    let outside = crt.replay(&["--load", SAVE, "--replay", escape, "--save", SAVE]);
    assert_eq!(outside["player"], json!([119, 58]));
    assert_eq!(outside["region"]["map"], "valley");
    assert_eq!(
        outside,
        crt.replay(&[&args[..], &[&format!("{ledge}.{escape}")]].concat())
    );
}

/// Previous campaigns retain their original floor. A bad building, blocked
/// direction or incompatible location must leave the old slot untouched.
#[test]
fn old_fires_and_invalid_starts_do_not_acquire_a_floor() {
    let crt = Sandbox::pinned("");
    fs::write(crt.dir.join(SAVE), include_bytes!("fixtures/fire-027.json")).unwrap();
    let fire = crt.replay(&["--load", SAVE, "--replay", "", "--save", SAVE]);
    assert!(fire.get("stairs").is_none());
    assert!(fire["region"].get("z").is_none());
    let original = fs::read(crt.dir.join(SAVE)).unwrap();
    for bad in [
        vec!["--load", SAVE, "--replay", "#y["],
        vec!["--campaign", "--replay", "]"],
        vec!["--campaign", "--site", "missing", "--replay", ""],
        vec![
            "--campaign",
            "--site",
            "hospital",
            "--site",
            "school",
            "--replay",
            "",
        ],
        vec![
            "--campaign",
            "--site",
            "school",
            "--scenario",
            "basement_dweller",
            "--replay",
            "",
        ],
        vec![
            "--campaign",
            "--start-location",
            "water_tower",
            "--replay",
            "",
        ],
        vec![
            "--campaign",
            "--freeform",
            "--start-location",
            "missing",
            "--replay",
            "",
        ],
        vec!["--survival", "--site", "hospital", "--replay", ""],
    ] {
        crt.reject(&[&bad[..], &["--save", SAVE]].concat());
    }
    assert_eq!(original, fs::read(crt.dir.join(SAVE)).unwrap());
    let out = crt.replay(&["--load", SAVE, "--replay", "#|3e.", "--save", SAVE]);
    assert_eq!(out["homestead_report"]["input"], "douse");
    let all = crt.success(&["--list-start-locations"]);
    assert_eq!(all.lines().count(), 92);
    assert!(all.lines().any(|id| id == "water_tower"));
    let basements = crt.success(&["--list-start-locations", "--scenario", "basement_dweller"]);
    assert_eq!(basements.lines().count(), 7);
    assert!(!basements.lines().any(|id| id == "water_tower"));
}

/// A seeded walk through the ice lab must preserve its cold, lower landing
/// and generated card when the middle and bottom floors are resumed.
#[test]
fn layered_ice_lab_keeps_all_three_floors() {
    let crt = Sandbox::pinned("");
    let start = [
        "--campaign",
        "--scenario",
        "lab_chal",
        "--seed",
        "0",
        "--start-location",
        "sloc_ice_lab_stairs",
        "--replay",
    ];
    let first = "wuwwwwwwwwwwwwwwwwww[";
    let second = "nnnsnnnssnnnndd[";
    let mid = crt.replay(&[&start[..], &[first, "--save", SAVE]].concat());
    assert_eq!(mid["active_zone"], "scenario/lab/2");
    assert_eq!(mid["local_temperature_c"], -27.);
    let lower = crt.replay(&["--load", SAVE, "--replay", second, "--save", SAVE]);
    assert_eq!(lower["region"]["z"], -3);
    assert_eq!(lower["local_temperature_c"], -32.);
    assert_eq!(lower["stairs"], json!({"up":true,"down":false}));
    assert!(lower["item_instances"]
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["id"] == "id_science"));
    assert_eq!(
        lower,
        crt.replay(&[&start[..], &[&format!("{first}{second}")]].concat())
    );
    let back = crt.replay(&["--load", SAVE, "--replay", "]"]);
    assert_eq!(back["active_zone"], mid["active_zone"]);
    assert_eq!(back["lab"], mid["lab"]);
    assert_eq!(back["stairs"]["down"], true);
}

/// Load the paused map in a separate process and auto-walk to the saved
/// landing. Only the explicit stair key may return to the surface.
#[test]
fn stair_guide_resumes_before_the_return_to_the_surface() {
    let crt = Sandbox::pinned("");
    let paused = crt.replay(&["--campaign", "--replay", "y[^dddddm g", "--save", SAVE]);
    assert_eq!(paused["guide_stair"], json!({"x":11,"y":15}));
    assert!(paused["guide_exit"].is_null());
    let back = crt.replay(&["--load", SAVE, "--replay", "m>", "--save", SAVE]);
    assert_eq!(back["active_zone"], "level/0/0/-1");
    assert_eq!(back["player"], json!([11, 15]));
    assert!(back["elapsed_moves"].as_u64() > paused["elapsed_moves"].as_u64());
    assert_eq!(back["stairs"], json!({"up":true,"down":false}));
    let home = crt.replay(&["--load", SAVE, "--replay", "]"]);
    assert!(home.get("guide_stair").is_none());
    assert_eq!(
        home,
        crt.replay(&["--campaign", "--replay", "y[^dddddaaaa]"])
    );
}
