//! Observe calendar transitions through the same waits as the terminal.

use super::*;

fn wall_time(value: &Value) -> Value {
    let time = &value["clock"];
    json!([
        time["year"],
        time["season"],
        time["day"],
        time["hour"],
        time["minute"],
        time["second"],
        time["partial_moves"]
    ])
}

/// Use the last winter hour of a short year and begin a wait after a
/// diagonal. A reload must not round the fractional second or skip a tick.
#[test]
fn midnight_on_a_custom_calendar_survives_a_pending_wait() {
    let crt = Sandbox::pinned("");
    let start = [
        "--campaign",
        "--start-day",
        "55",
        "--start-hour",
        "23",
        "--season-days",
        "14",
    ];
    let before = crt.replay(&[&start[..], &["--replay", "y~", "--save", SAVE]].concat());
    assert_eq!(before["waiting"], true);
    assert_eq!(wall_time(&before), json!([1, "winter", 14, 23, 0, 1, 41]));
    let next = crt.replay(&["--load", SAVE, "--replay", "6", "--autosave", SAVE]);
    assert_eq!(wall_time(&next), json!([2, "spring", 1, 0, 0, 0, 0]));
    assert_eq!(next["elapsed_moves"], 360000);
    assert_eq!(next["ticks"], json!({"minutes":60,"hours":1,"midnights":1}));
    assert_eq!(
        next,
        crt.replay(&[&start[..], &["--replay", "y~6"]].concat())
    );
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", "ry~"]), before);
}

/// An old snapshot inside a BN map has no calendar fields. Its 68.09
/// seconds carry over, including across three full days and a return trip.
#[test]
fn upgrade_pre_calendar_city_and_wait_three_days() {
    let crt = Sandbox::new("");
    fs::write(crt.dir.join(SAVE), include_bytes!("fixtures/city-020.json")).unwrap();
    let city = crt.replay(&["--load", SAVE, "--replay", "", "--save", SAVE]);
    assert_eq!(wall_time(&city), json!([1, "spring", 16, 8, 1, 8, 9]));
    let later = crt.replay(&["--load", SAVE, "--replay", "~7~7~7", "--save", SAVE]);
    assert_eq!(wall_time(&later), json!([1, "spring", 19, 8, 1, 8, 9]));
    assert_eq!(
        later["ticks"],
        json!({"minutes":4321,"hours":72,"midnights":3})
    );
    assert_eq!(later["elapsed_moves"], 25_926_809);
    assert_eq!(later["active_zone"], city["active_zone"]);
    let back = crt.replay(&["--load", SAVE, "--replay", "a"]);
    assert_eq!(back["active_zone"], "valley");
    assert_eq!(back["clock"]["day"], 19);
    assert_eq!(back["kills"], 1);
    assert_eq!(back["monsters"].as_array().unwrap().len(), 7);
}

/// Wait at sunset itself. The next sunset is four minutes later on the
/// following date, while the first sunrise after 08:00 is 05:28.
#[test]
fn event_waits_use_the_destination_days_solar_times() {
    let crt = Sandbox::pinned("");
    let dawn = crt.replay(&["--campaign", "--replay", "~4"]);
    assert_eq!(wall_time(&dawn), json!([1, "spring", 17, 5, 28, 0, 0]));
    assert_eq!(dawn["clock"]["is_night"], true);
    assert_eq!(dawn["clock"]["is_dawn"], true);
    assert_eq!(dawn["clock"]["solar_light"], 0.0);
    let dusk = crt.replay(&["--campaign", "--replay", "~5", "--save", SAVE]);
    assert_eq!(wall_time(&dusk), json!([1, "spring", 16, 20, 0, 0, 0]));
    assert_eq!(dusk["clock"]["is_day"], true);
    assert_eq!(dusk["clock"]["is_dusk"], true);
    let next = crt.replay(&["--load", SAVE, "--replay", "~5"]);
    assert_eq!(wall_time(&next), json!([1, "spring", 17, 20, 4, 0, 0]));
    assert_eq!(next["ticks"]["midnights"], 1);
    assert_eq!(next["ticks"]["minutes"], 2164);
}

/// A request for an hour cannot skip a nearby enemy's next attack.
#[test]
fn combat_interrupts_a_long_wait() {
    let crt = Sandbox::pinned("");
    let before = crt.replay(&["--campaign", "--replay", "g>", "--save", SAVE]);
    let after = crt.replay(&["--load", SAVE, "--replay", "~3"]);
    let cost = after["elapsed_moves"].as_u64().unwrap() - before["elapsed_moves"].as_u64().unwrap();
    assert!(cost > 0 && cost < 6000);
    assert!(after["last_hit"]["part"].is_string());
    assert_eq!(after["ticks"]["minutes"], 0);
    assert_eq!(after, crt.replay(&["--campaign", "--replay", "g>~3"]));
}

/// Calendar arguments only belong to a new campaign. Reject a repeated
/// override and an unknown panel action without creating a save file.
#[test]
fn reject_invalid_dates_and_wait_keys() {
    let crt = Sandbox::pinned("");
    for args in [
        vec!["--campaign", "--start-day", "65536"],
        vec!["--campaign", "--start-hour", "24"],
        vec!["--campaign", "--season-days", "13"],
        vec!["--campaign", "--season-days", "128"],
        vec!["--campaign", "--start-hour", "0", "--start-hour", "0"],
        vec!["--survival", "--start-day", "1"],
        vec!["--encounter", "cave", "--season-days", "30"],
        vec!["--campaign", "--replay", "~0"],
        vec!["--campaign", "--replay", "~m"],
        vec!["--survival", "--replay", "~1"],
    ] {
        crt.reject(&[&args[..], &["--save", SAVE]].concat());
        assert!(!crt.dir.join(SAVE).exists());
    }
}

/// Let a soldier with a watch take the shelter tablet. Each phase belongs to
/// its own second even if the wait is split by a save or ends in danger.
#[test]
fn a_long_wait_logs_symptoms_on_their_own_turns() {
    let crt = Sandbox::new("");
    // The usual pinned release predates hallucinations and the shelter tablet.
    let start = [
        "--rules",
        "0.276.0",
        "--campaign",
        "--seed",
        "42",
        "--profession",
        "soldier",
        "--shelter-item",
        "lsd",
        "--save",
        SAVE,
        "--replay",
    ];
    let read = || {
        let file: Value = serde_json::from_slice(&fs::read(crt.dir.join(SAVE)).unwrap()).unwrap();
        file["game"]["state"].clone()
    };
    let phases = |state: &Value| {
        let rows = state["messages"]["entries"].as_array().unwrap();
        rows.iter()
            .filter(|row| {
                row["message"]["en"].as_str().is_some_and(|text| {
                    matches!(
                        text,
                        "You feel a little strange."
                            | "Something feels very, very wrong."
                            | "Fractal patterns dance across your vision."
                    )
                })
            })
            .cloned()
            .collect::<Vec<_>>()
    };
    let report = crt.replay(&[&start[..], &[",12!~3"]].concat());
    assert_eq!(report["elapsed_moves"], 138_300);
    let single = read();
    let symptoms = phases(&single);
    assert_eq!(
        symptoms
            .iter()
            .map(|row| row["at"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        [18_000, 36_000, 72_000]
    );
    let entries = single["messages"]["entries"].as_array().unwrap();
    assert_eq!(entries[0]["at"], 350);
    assert_eq!(entries.last().unwrap()["at"], 138_300);
    assert!(entries.last().unwrap()["message"]["en"]
        .as_str()
        .unwrap()
        .contains("Wait stopped"));
    assert_eq!(report, crt.replay(&["--load", SAVE, "--replay", ""]));

    crt.replay(&[&start[..], &[",12!~2"]].concat());
    let resumed = crt.replay(&["--load", SAVE, "--replay", "~2~2~3", "--save", SAVE]);
    let split = read();
    assert_eq!(resumed, report);
    assert_eq!(split["world"], single["world"]);
    assert_eq!(phases(&split), symptoms);

    crt.replay(&[&start[..], &[",12!~z8"]].concat());
    assert_eq!(phases(&read()), symptoms);
}

/// Eat an apple beside a zombie from a BN save. The first two blows share a
/// turn, the bite follows, and the meal finishes half a second after that.
#[test]
fn blows_during_a_meal_keep_their_order_across_reload() {
    let crt = Sandbox::new("");
    let dir = crt.dir.join("world");
    fs::create_dir_all(dir.join("maps/3.3.0")).unwrap();
    let source = json!({
        "turn": 43200,
        "player": {
            "id": 1, "name": "Explorer", "abs_pos": [2405,2405,0],
            "str_max": 8, "dex_max": 8, "int_max": 8, "per_max": 8, "stamina": 8000,
            "worn": [{"typeid":"wristwatch"}, {"typeid":"backpack"}],
            "inv": [{"typeid":"apple"}]
        },
        "active_monsters": [{"typeid":"mon_zombie", "pos_abs":[2406,2405,0], "hp":80}]
    });
    fs::write(dir.join("test.sav"), format!("# version 30\n{source}")).unwrap();
    let map = json!([{"version":30,"coordinates":[200,200,0],"terrain":[["t_grass",144]]}]);
    fs::write(dir.join("maps/3.3.0/100.100.0.map"), map.to_string()).unwrap();
    let report = crt.replay(&[
        "--import-bn-world",
        "world/test.sav",
        "--seed",
        "42",
        "--replay",
        ".;3!.",
        "--save",
        SAVE,
    ]);
    let read = || {
        let file: Value = serde_json::from_slice(&fs::read(crt.dir.join(SAVE)).unwrap()).unwrap();
        file["game"]["state"]["messages"]["entries"].clone()
    };
    let rows = read();
    let times: Vec<_> = rows
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["at"].as_u64().unwrap())
        .collect();
    assert_eq!(times, [200, 200, 300, 300, 350], "{rows}");
    assert!(rows[0]["message"]["en"].as_str().unwrap().contains("R leg"));
    assert!(rows[1]["message"]["en"].as_str().unwrap().contains("-3 HP"));
    assert!(rows[2]["message"]["en"]
        .as_str()
        .unwrap()
        .starts_with("Bite"));
    assert!(rows[3]["message"]["en"].as_str().unwrap().contains("-5 HP"));
    assert_eq!(rows[4]["message"]["en"], "You eat your apple.");
    let resumed = crt.replay(&["--load", SAVE, "--replay", "", "--save", SAVE]);
    assert_eq!(resumed, report);
    assert_eq!(read(), rows);
}
