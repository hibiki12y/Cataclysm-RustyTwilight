//! Key files that the guide in `crates/README.md` tells a player to replay.
//! They name rows and physical item numbers, so a change of the world can
//! break them without any other test noticing.
use super::*;

fn guide(crt: &Sandbox, keys: &str, args: &[&str]) -> Value {
    fs::write(crt.dir.join("guide.keys"), keys).unwrap();
    let start = ["--campaign", "--seed", "42"];
    let file = ["--replay-file", "guide.keys", "--save", SAVE];
    crt.replay(&[&start[..], args, &file[..]].concat())
}

/// Replay the trade route errand as the guide shows it. The keys pick up the
/// contract by its item number, so check that the errand is paid at the end.
#[test]
fn the_trade_route_keys_still_complete_the_errand() {
    let crt = Sandbox::pinned("");
    let state = guide(
        &crt,
        include_str!("../../../docs/scrap-trade.keys"),
        &["--quest-id", "MISSION_SCRAPPER_SET_TRADE_ROUTE"],
    );
    assert_eq!(state["npcs"][0]["completed"].as_array().unwrap().len(), 1);
    assert_eq!(state["npcs"][0]["credit"], 10_000);
}

/// Replay the walk to the ranch foreman and back to the garage, then turn
/// the outer winch in a second process as the guide shows it.
#[test]
fn the_garage_keys_still_reach_the_winch() {
    let crt = Sandbox::pinned("");
    let args = ["--strength", "20", "--dexterity", "20", "--melee", "10"];
    let state = guide(
        &crt,
        include_str!("../../../docs/refugee-gate.keys"),
        &[&args[..], &["--quest-id", "MISSION_FREE_MERCHANTS_EVAC_3"]].concat(),
    );
    assert_eq!(state["player"], json!([40, 3]));
    crt.success(&["--load", SAVE, "--replay", "88|6g."]);
}
