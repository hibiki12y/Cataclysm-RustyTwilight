//! Resume movement choices, physical work and old campaigns in new processes.
use super::*;

/// An older campaign can still finish a purchase. New movement bindings
/// stay disabled even after that file is rewritten by a newer client.
#[test]
fn a_prior_barter_menu_keeps_its_original_movement_rules() {
    let crt = Sandbox::new("");
    fs::write(
        crt.dir.join(SAVE),
        include_bytes!("fixtures/trade-029.json"),
    )
    .unwrap();
    let menu = crt.replay(&["--load", SAVE, "--replay", "", "--save", SAVE]);
    assert_eq!(
        menu["community"]["goods"][3]["name"],
        "light_disposable_cell"
    );
    let bought = crt.replay(&["--load", SAVE, "--replay", ".", "--save", SAVE]);
    assert_eq!(bought["npcs"][0]["credit"], 1260);
    assert_eq!(bought["elapsed_moves"], 400);
    crt.reject(&["--load", SAVE, "--replay", "_c", "--save", SAVE]);
    assert_eq!(bought, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// A free posture change is persistent. A saved direction must still identify
/// the same adjacent square when the menu is opened in a second process.
#[test]
fn resume_direction_and_change_posture_without_spending_a_turn() {
    let crt = Sandbox::pinned("");
    let menu = crt.replay(&["--campaign", "--replay", "_c_6", "--save", SAVE]);
    assert_eq!(menu["elapsed_moves"], 0);
    assert_eq!(menu["movement"]["posture"], "crouching");
    assert_eq!(menu["movement"]["floor_walk_cost"], 200);
    assert_eq!(menu["mobility"]["direction"], "east");
    assert_eq!(menu, crt.replay(&["--load", SAVE, "--replay", ""]));
    let prone = crt.replay(&["--load", SAVE, "--replay", "ld", "--save", SAVE]);
    assert_eq!(prone["elapsed_moves"], 500);
    assert_eq!(prone["movement"]["posture"], "prone");
    assert!(prone.get("mobility").is_none());
    let run = crt.replay(&["--load", SAVE, "--replay", "!", "--save", SAVE]);
    assert_eq!(run["movement"]["posture"], "standing");
    assert_eq!(run["movement"]["mode"], "run");
    assert_eq!(run["elapsed_moves"], 500);
    assert_eq!(run, crt.replay(&["--load", SAVE, "--replay", ""]));
    crt.reject(&["--survival", "--replay", "_"]);
}

/// Start a batch on a burning square. Each resumption must stop at the next
/// damaging turn. The work takes the sticks once, keeps them across a reload
/// and returns all of them when the survivor abandons it.
#[test]
fn interrupted_batches_keep_their_physical_ingredients() {
    let crt = Sandbox::pinned("");
    let first = crt.replay(&[
        "--campaign",
        "--hazard",
        "fd_fire:1",
        "--replay",
        "+/pointy_stick.*13.",
        "--save",
        SAVE,
    ]);
    assert_eq!(first["current_craft"]["worked"], 100);
    assert_eq!(first["craft_report"]["moves"], 100);
    assert_eq!(first["craft_report"]["produced"], json!([]));
    let second = crt.replay(&["--load", SAVE, "--replay", "+>", "--save", SAVE]);
    assert_eq!(second["current_craft"]["worked"], 200);
    assert_eq!(second["craft_report"]["moves"], 100);
    assert_eq!(
        second["craft_report"]["consumption"]["components"],
        json!([])
    );
    let sticks = |state: &Value| {
        let all = state["item_instances"].as_array().unwrap();
        all.iter().filter(|it| it["id"] == "stick").count()
    };
    let used = &first["craft_report"]["consumption"]["components"];
    let used = used.as_array().unwrap().iter();
    let used: Vec<_> = used.map(|part| part["id"].as_u64()).collect();
    assert_eq!(used, (19..=31).map(Some).collect::<Vec<_>>());
    assert_eq!(sticks(&second), sticks(&first));
    let canceled = crt.replay(&["--load", SAVE, "--replay", "+x_c", "--save", SAVE]);
    assert!(canceled["current_craft"].is_null());
    assert!(canceled["craft_report"].is_null());
    assert_eq!(canceled["elapsed_moves"], 200);
    assert_eq!(sticks(&canceled), sticks(&second) + 13);
    assert_eq!(canceled, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// Descend the real water tower. Both fence controls must spend the same
/// time, land on the same tile and lead back to the valley on the next step.
#[test]
fn both_climb_commands_share_the_tower_fence() {
    let crt = Sandbox::pinned("");
    let inside = crt.replay(&[
        "--campaign",
        "--freeform",
        "--start-location",
        "water_tower",
        "--replay",
        "]w]s]w]wwwwyyy|4g.wyaaa|4n.sssssssssb",
        "--save",
        SAVE,
    ]);
    assert_eq!(inside["player"], json!([2, 12]));
    assert_eq!(inside["region"]["z"], 0);
    assert!((1..100).contains(&inside["hp"].as_u64().unwrap()));
    for keys in ["_l_4g", "_l|4u.", "_4v"] {
        crt.reject(&["--load", SAVE, "--replay", keys, "--save", SAVE]);
    }
    let site = crt.replay(&["--load", SAVE, "--replay", "|4u.a"]);
    let movement = crt.replay(&["--load", SAVE, "--replay", "_4ga", "--save", SAVE]);
    assert_eq!(site, movement);
    assert_eq!(movement["player"], json!([119, 58]));
    assert_eq!(movement["active_zone"], "valley");
    assert_eq!(movement, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// Treat line breaks as replay whitespace, preserve spaces in searches
/// and support files saved with a UTF-8 BOM and Windows line endings.
#[test]
fn replay_files_and_inline_keys_use_the_same_parser() {
    let crt = Sandbox::pinned("");
    let keys = "week one.keys";
    let path = crt.dir.join(keys);
    fs::write(&path, "\u{feff}_c\r\n_u\r\n+/pointy stick\r\n").unwrap();
    let file = crt.replay(&["--campaign", "--replay-file", keys, "--save", SAVE]);
    assert_eq!(
        file,
        crt.replay(&["--campaign", "--replay", "_c_u+/pointy stick"])
    );
    let saved = fs::read(crt.dir.join(SAVE)).unwrap();
    for args in [
        vec!["--replay-file"],
        vec!["--replay-file", "missing"],
        vec!["--replay-file", "."],
        vec!["--replay-file", keys, "--replay", "a"],
        vec!["--replay-file", keys, "--replay-file", keys],
    ] {
        crt.reject(&args);
    }
    for bad in [vec![0xff], b"_c_5".to_vec()] {
        fs::write(&path, bad).unwrap();
        crt.reject(&["--campaign", "--replay-file", keys, "--save", SAVE]);
    }
    fs::File::create(&path)
        .unwrap()
        .set_len(32 * 1024 * 1024 + 1)
        .unwrap();
    crt.reject(&["--campaign", "--replay-file", keys, "--save", SAVE]);
    assert_eq!(saved, fs::read(crt.dir.join(SAVE)).unwrap());
}

/// Play seven days from the shipped key file in one go and with a restart
/// on every line. Verify the real door, companion, camp supplies, combat,
/// batteries and crop rather than accepting two equally broken replays.
/// The survivor never eats, so the last two water batches go on too slowly
/// for one resume and their lines in the key file resume twice.
#[test]
#[ignore = "full campaign week with 18 process boundaries"]
fn a_week_with_a_companion_matches_the_uninterrupted_game() {
    let crt = Sandbox::pinned("");
    let keys = "week.keys";
    let script = include_str!("../../data/settlement-week.keys");
    fs::write(crt.dir.join(keys), script).unwrap();
    let start = [
        "--campaign",
        "--seed",
        "42",
        "--season-days",
        "14",
        "--start-day",
        "18",
        "--skill",
        "fabrication:2",
    ];
    let reference = crt.replay(&[&start[..], &["--replay-file", keys]].concat());
    let mut state = Value::Null;
    for (i, line) in script.lines().enumerate() {
        let args = if i == 0 {
            &start[..]
        } else {
            &["--load", SAVE][..]
        };
        state = crt.replay(&[args, &["--replay", line, "--save", SAVE]].concat());
        let npc = &state["npcs"][0];
        assert_eq!(npc["hp"], 84);
        assert_eq!(state["hp"], 100);
        assert!(npc["needs"]["thirst"].as_i64().unwrap() < 100);
        match i {
            0 => {
                assert_eq!(state["region"]["z"], -1);
                assert_eq!(npc["zone"], "level/0/0/-1");
                assert_eq!(npc["duty"], "follow");
            }
            1 => {
                assert_eq!(state["kills"], 1);
                assert_eq!(npc["duty"], "settled");
                assert_eq!(npc["zone"], "valley");
                assert_eq!(state["player"], json!([101, 82]));
                assert_eq!(instance(&state, 69)["battery"]["charges"], 320);
                assert!(state["current_build"].is_null());
                assert!(!state["item_instances"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|it| it["id"] == "2x4"));
            }
            2 => assert_eq!(state["camps"][0]["food_kcal"], 2335),
            9 => assert_eq!(state["camps"][0]["water"], 2053),
            _ => {}
        }
    }
    assert_eq!(state["phase"], "exploring");
    assert_eq!(state["clock"]["days"], 25);
    assert_eq!(state["homestead_report"]["harvested"], 3);
    assert_eq!(state["camps"][0]["water"], 13);
    assert_eq!(instance(&state, 69)["battery"]["charges"], 86);
    assert_eq!(instance(&state, 26)["contents"]["charges"], 6);
    assert_eq!(state, reference);
    assert_eq!(state, crt.replay(&["--load", SAVE, "--replay", ""]));
}
