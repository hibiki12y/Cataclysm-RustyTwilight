//! Leave Dusk Valley, cross a second boundary and visit both sites again.

use super::*;

const CITY: &str = "aeddva g>>>>>>>>>>>>d";

/// The first hostile interrupts walking. Further input may finish the
/// fight. Reaching a gate and actually leaving must be separate actions.
#[test]
fn combat_interrupts_navigation_and_boundaries_need_a_step() {
    let crt = Sandbox::new("");
    let interrupted = crt.replay(&["--campaign", "--replay", "g>"]);
    assert_eq!(interrupted["player"], json!([102, 82]));
    assert_eq!(interrupted["active_zone"], "valley");
    assert_eq!(interrupted["guide_exit"], "east");
    assert_eq!(interrupted["visited_zones"], json!(["valley"]));
    assert_eq!(interrupted["exits"][1]["position"], json!([119, 58]));
    assert!(interrupted.get("remaining_moves").is_none());
    assert!(interrupted.get("relay").is_none());
    assert_eq!(interrupted["phase"], "exploring");
    assert_eq!(interrupted["survival"], true);
    let at_exit = crt.replay(&[
        "--campaign",
        "--replay",
        "aeddva g>>>>>>>>>>>>",
        "--save",
        SAVE,
    ]);
    assert_eq!(at_exit["player"], at_exit["exits"][1]["position"]);
    assert_eq!(at_exit["kills"], 1);
    assert_eq!(at_exit["active_zone"], "valley");
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", ">"]), at_exit);
    let city = crt.replay(&["--load", SAVE, "--replay", "d"]);
    assert_eq!(city["world_size"], json!([24, 24]));
    assert_eq!(city["player"], json!([0, 10]));
    assert_eq!(
        city["region"],
        json!({"kind":"city","map":"cs_public_art_piece","x":1,"y":0,"z":0})
    );
    assert_eq!(city["exits"][3]["visited"], true);
    assert_eq!(city["exits"][1]["visited"], false);
    assert_eq!(city["exits"][1]["kind"], "road");
    assert_eq!(city["exits"][1]["road"], true);
    assert_eq!(
        city,
        crt.replay(&["--campaign", "--seed", "42", "--replay", CITY])
    );
}

/// Drop the original bat at the city entrance, then approach from the
/// opposite side. Reload in each area and verify the position and the id.
#[test]
fn opposite_entries_keep_city_loot_and_the_valley_clock() {
    let crt = Sandbox::new("");
    let city = crt.replay(&[
        "--campaign",
        "--replay",
        &format!("{CITY};2."),
        "--save",
        SAVE,
    ]);
    assert_eq!(instance(&city, 2)["position"], json!([0, 10]));
    // Returning across the boundary places the survivor directly on
    // the bat, without charging for a separate step or collecting it.
    let gate = crt.replay(&["--load", SAVE, "--replay", "ad"]);
    assert_eq!(instance(&gate, 2)["position"], gate["player"]);
    let carried = crt.replay(&["--load", SAVE, "--replay", "ad,2.;2e"]);
    assert_eq!(instance(&carried, 2)["equipped"], true);
    let road = crt.replay(&["--load", SAVE, "--replay", ">d", "--autosave", SAVE]);
    assert_eq!(road["region"]["kind"], "road");
    assert_eq!(road["region"]["map"], "4way_road");
    assert_eq!(road["region"]["x"], 2);
    assert_eq!(road["player"], json!([0, 11]));
    assert_eq!(
        road["visited_zones"],
        json!(["frontier/1/0", "frontier/2/0", "valley"])
    );
    assert_eq!(
        crt.replay(&["--load", &format!("{SAVE}.bak"), "--replay", ""]),
        city
    );
    let across = crt.replay(&["--load", SAVE, "--replay", "a", "--save", SAVE]);
    assert_eq!(across["player"], json!([23, 11]));
    assert_eq!(across["region"], city["region"]);
    assert_eq!(instance(&across, 2)["position"], json!([0, 10]));
    assert_eq!(across["exits"][1]["visited"], true);
    // A valley zombie followed us into town. It reaches the unarmed
    // survivor, who waits at the west gate. Resume inside the grab and break
    // free.
    let approach = format!("gg>{}", ".".repeat(13));
    let grabbed = crt.replay(&["--load", SAVE, "--replay", &approach, "--save", SAVE]);
    assert_eq!(grabbed["tactics"]["grabbed"], true);
    assert_eq!(
        grabbed["monsters"][0]["combat_status"]["origin"],
        json!(["valley", 7])
    );
    assert_eq!(grabbed["monsters"][0]["position"], json!([1, 10]));
    let home = crt.replay(&["--load", SAVE, "--replay", "@g1>;2ea", "--save", SAVE]);
    assert_eq!(home["region"]["kind"], "valley");
    assert_eq!(home["player"], json!([119, 58]));
    assert_eq!(home["guide_exit"], "west");
    assert_eq!(home["world_size"], json!([120, 120]));
    assert_eq!(home["kills"], 1);
    assert_eq!(home["monsters"].as_array().unwrap().len(), 6);
    // Hits reach the torso and both arms. A bite lands on the right leg, and
    // picking up the bat does not erase a wound.
    assert_eq!(home["hp"], 81);
    for (part, hp) in [
        ("head", 84),
        ("torso", 68),
        ("arm_l", 79),
        ("arm_r", 83),
        ("leg_l", 84),
        ("leg_r", 80),
    ] {
        assert_eq!(grabbed["injuries"]["parts"][part]["hp"], hp, "{part}");
        assert_eq!(home["injuries"]["parts"][part]["hp"], hp, "{part}");
    }
    assert_eq!(home["injuries"]["parts"]["leg_r"]["bitten"], true);
    assert!(grabbed["equipment"].get("block").is_none());
    assert_eq!(home["equipment"]["block"]["instance"], 2);
    assert_eq!(instance(&home, 2)["equipped"], true);
    assert_eq!(
        home,
        crt.replay(&[
            "--campaign",
            "--replay",
            &format!("{CITY};2.>da{approach}@g1>;2ea")
        ])
    );
    assert_eq!(
        crt.replay(&["--load", SAVE, "--replay", "r"]),
        crt.replay(&["--campaign", "--replay", ""])
    );
}

/// The old relay, encounter and fixed side trip remain distinct modes.
/// A display-only map cannot move the player or expose winning keys.
#[test]
fn campaign_flags_and_exit_selection_are_checked() {
    let crt = Sandbox::new("");
    for args in [
        vec!["--campaign", "--campaign"],
        vec!["--campaign", "--demo"],
        vec!["--campaign", "--route"],
        vec!["--campaign", "--check-data"],
        vec!["--campaign", "--encounter", "cave"],
        vec!["--campaign", "--sector", "cave"],
        vec!["--campaign", "--load", SAVE],
        vec!["--campaign", "--replay", ">"],
        vec!["--campaign", "--replay", "ggggg>"],
        vec!["--campaign", "--replay", "mg"],
        vec!["--survival", "--replay", "g>"],
    ] {
        crt.reject(&args);
    }
    let screen = crt.success(&["--campaign", "--overmap", "--lang", "en"]);
    assert!(screen.contains("CAMPAIGN MAP"));
    assert!(screen.contains("(0,-1)"));
}
