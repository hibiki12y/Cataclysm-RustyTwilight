//! Drive the installed command interface, including its behavior without a TTY.

use std::process::{Command, Output};

use serde_json::{json, Value};

const ROUTE: &str = "dd wwwww wwwww dddddd dddddd dddddd";

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_crt"))
        .args(args)
        .output()
        .expect("start crt")
}

fn success(args: &[&str]) -> String {
    let output = run(args);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn replay(keys: &str) -> Value {
    // The scenario only needs this subset. Keep repeated runs cheap in debug builds.
    let output = success(&[
        "--data-dir",
        "../../data/json/furniture_and_terrain",
        "--replay",
        keys,
    ]);
    serde_json::from_str(&output).unwrap()
}

/// The default checkout should be discoverable even when Cargo starts us inside a crate.
#[test]
fn checks_game_data() {
    let stats = success(&["--check-data"]);
    assert!(
        stats.contains(
            "terrain=815 furniture=495 relay=24x14 palettes=207 row_maps=634 regional_templates=19"
        ),
        "{stats}"
    );
}

/// A script can read one supported id per line without duplicates or blank grid sections.
#[test]
fn map_list_is_sorted_and_unique() {
    let output = success(&["--list-maps"]);
    let ids: Vec<_> = output.lines().collect();
    assert_eq!(ids.len(), 1168);
    assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(ids
        .iter()
        .all(|id| !id.is_empty() && id.trim() == *id && *id != "null"));
    assert!(ids.contains(&"cabin_3") && ids.contains(&"dairy_farm_NE"));
}

/// Two known seeds change the yard while the cabin retains its walls and sofa.
#[test]
fn mapgen_prints_a_plain_seeded_preview() {
    let default = success(&["--mapgen", "cabin_3"]);
    let seeded = success(&["--seed", "42", "--mapgen", "cabin_3", "--lang", "en"]);
    let (ko, first) = default.split_once('\n').unwrap();
    let (en, second) = seeded.split_once('\n').unwrap();
    assert!(ko.starts_with("cabin_3") && ko.contains("24×24") && ko.ends_with("시드 0"));
    assert!(en.starts_with("cabin_3") && en.contains("24×24") && en.ends_with("Seed 42"));
    for map in [first, second] {
        let rows: Vec<_> = map.lines().collect();
        assert_eq!(rows.len(), 24);
        assert!(rows
            .iter()
            .all(|row| row.chars().count() == 24 && !row.chars().any(char::is_control)));
        assert!(rows[5].contains("┌─\"\"─+─\"\"─┐"));
        assert!(rows[6].contains("HHH"));
    }
    assert_ne!(first.lines().next(), second.lines().next());
}

/// The public demo and a replay of the same keys should transmit with five turns left.
#[test]
fn winning_replay_is_deterministic() {
    assert_eq!(
        replay(ROUTE),
        json!({
            "elapsed_moves":3300, "remaining_moves":500, "phase":"transmitted", "player":[20,2]
        })
    );
    let frame = success(&["--demo", "--lang", "en"]);
    assert!(frame.contains("Signal sent!") && frame.contains("5.00 s"));
    assert!(!frame.contains('\x1b'));
}

/// The last move is inclusive. Waiting one more turn prevents the same route from winning.
#[test]
fn deadline_and_terminal_states() {
    let exact = replay(&format!(".....{ROUTE}"));
    assert_eq!(exact["phase"], "transmitted");
    assert_eq!(exact["remaining_moves"], 0);
    let late = replay(&format!("......{ROUTE}"));
    assert_eq!(late["phase"], "timed_out");
    assert_eq!(late["remaining_moves"], 0);
    assert_eq!(late, replay(&format!("......{ROUTE} dd..")));
}

/// Restarting must reset door state as well as the clock and the player's position.
#[test]
fn restart_clears_all_changes() {
    assert_eq!(replay(&format!("{ROUTE} r {ROUTE}")), replay(ROUTE));
    let picked_up = replay("66 88888 88888");
    assert_eq!(picked_up["phase"], "reach_relay");
    assert_eq!(picked_up["player"], json!([4, 2]));
    assert_eq!(picked_up["elapsed_moves"], 1200);
}

/// Invalid commands and data roots must fail with an actionable message, even when redirected.
#[test]
fn invalid_arguments_return_failure() {
    for (args, expected) in [
        (&["--data-dir", "missing-dir"][..], "missing-dir"),
        (&["--lang", "unknown"], "ko or en"),
        (&["--demo", "--check-data"], "choose one"),
        (&["--replay"], "requires keys"),
        (&["--seed"], "requires"),
        (&["--seed", "-1"], "unsigned"),
        (&["--seed", "18446744073709551616"], "unsigned"),
        (&["--seed", "42", "--seed", "43"], "only be used once"),
        (&["--overmap", "--route"], "choose one"),
        (&["--mapgen"], "requires a map id"),
        (&["--mapgen", "--seed", "42"], "requires a map id"),
        (&["--list-maps", "--seed", "42"], "--list-maps"),
        (&["--mapgen", "cabin_3", "--demo"], "choose one"),
        (&["--list-maps", "--mapgen", "cabin_3"], "choose one"),
        (
            &[
                "--data-dir",
                "../../data/json/furniture_and_terrain",
                "--mapgen",
                "missing_map_id",
            ],
            "--list-maps",
        ),
        (&["--unknown"], "--help"),
        (
            &[
                "--data-dir",
                "../../data/json/furniture_and_terrain",
                "--replay",
                "do",
            ],
            "direction",
        ),
        (
            &[
                "--data-dir",
                "../../data/json/furniture_and_terrain",
                "--replay",
                "w!",
            ],
            "character 2",
        ),
    ] {
        let output = run(args);
        let err = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success() && output.stdout.is_empty() && err.contains(expected),
            "{args:?}: {err}"
        );
    }
    assert!(success(&["--data-dir", "missing-dir", "--help"]).contains("Cataclysm: Rusty Twilight"));
}

/// Redirecting the default command should yield one Korean frame without control sequences.
#[test]
fn non_interactive_start_is_a_snapshot() {
    let frame = success(&["--data-dir", "../../data/json/furniture_and_terrain"]);
    assert!(frame.contains("황혼 중계소") && frame.contains("38.00 s"));
    assert!(frame.contains("배터리를 찾아") && !frame.contains('\x1b'));
}

/// Guard the seed-42 replay format and route across releases, including a mid-run restart.
#[test]
fn seeded_route_round_trips_through_the_cli() {
    let keys = success(&["--seed", "42", "--route"]);
    assert!(keys
        .trim()
        .chars()
        .all(|key| matches!(key,'1'..='4'|'6'..='9')));
    let replay = success(&["--seed", "42", "--replay", &format!("mmg{keys}r{keys}")]);
    let result: Value = serde_json::from_str(&replay).unwrap();
    assert_eq!(
        result,
        json!({
            "seed":42, "world_size":[120,120], "phase":"transmitted",
            "player":[114,29], "battery":[42,77], "relay":[114,29],
            "elapsed_moves":19306, "remaining_moves":7794
        })
    );
}

/// A randomly selected seed is printed and can be reused verbatim to regenerate the same map.
#[test]
fn random_overmap_reports_a_reusable_seed() {
    let snapshot = success(&["--seed", "random", "--overmap", "--lang", "en"]);
    let seed = snapshot
        .lines()
        .next()
        .unwrap()
        .split_whitespace()
        .last()
        .unwrap();
    assert!(seed.parse::<u64>().is_ok());
    assert!(snapshot.contains("DUSK VALLEY") && snapshot.contains("OVERMAP"));
    assert_eq!(
        snapshot,
        success(&["--overmap", "--lang", "en", "--seed", seed])
    );
}
