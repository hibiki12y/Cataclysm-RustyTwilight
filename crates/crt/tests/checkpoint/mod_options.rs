//! Game options of real mods, from the first start to a later process.
use super::*;

fn notice(out: &Output) -> Vec<String> {
    let text = String::from_utf8(out.stderr.clone()).unwrap();
    text.lines().map(str::to_owned).collect()
}

/// Start a campaign with mods whose options CRT does not apply and resume it
/// halfway. Each process names every such option once, in the chosen
/// language, and the report on standard output stays valid JSON.
#[test]
fn unapplied_mod_options_are_named_once_in_each_process() {
    let crt = Sandbox::new("");
    let mods = "Old_Mutations,cbm_slots,crazy_cataclysm,StatsThroughSkills";
    let args = [
        "--campaign",
        "--mods",
        mods,
        "--replay",
        "..",
        "--save",
        SAVE,
    ];
    let start = crt.run(&args);
    assert!(start.status.success(), "{start:?}");
    // CRAZY has no effect in BN either, and spell scaling works in CRT.
    let names = "BALANCED_MUTATIONS, CBM_SLOTS_ENABLED";
    assert_eq!(notice(&start), ["아직 효과가 없는 모드 옵션:", names]);
    let resumed = crt.run(&["--lang", "en", "--load", SAVE, "--replay", "."]);
    assert!(resumed.status.success(), "{resumed:?}");
    assert_eq!(
        notice(&resumed),
        ["Mod options without an effect yet:", names]
    );
    let straight = crt.replay(&["--campaign", "--mods", mods, "--replay", "..."]);
    let resumed: Value = serde_json::from_slice(&resumed.stdout).unwrap();
    assert_eq!(resumed, straight);
}

/// A campaign of 0.206.0 has no mods. It must resume without a notice and
/// keep its rules when this release writes it back.
#[test]
fn an_earlier_campaign_resumes_without_a_notice() {
    let crt = Sandbox::new("");
    let old = include_str!("fixtures/blaze-206.json");
    fs::write(crt.dir.join(SAVE), old).unwrap();
    let first = crt.run(&["--load", SAVE, "--replay", "", "--save", "again.json"]);
    assert!(first.status.success(), "{first:?}");
    assert!(first.stderr.is_empty(), "{first:?}");
    let again = crt.run(&["--load", "again.json", "--replay", ""]);
    assert_eq!(first.stdout, again.stdout);
    let saved = fs::read_to_string(crt.dir.join("again.json")).unwrap();
    let saved: Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(saved["game"]["campaign_rules"], "death_blasts");
}

/// A small core and a mod whose rows BN would refuse or correct. The texts
/// must stay as they are, because the save below holds their fingerprint.
const LOOSE_CORE: &str = r#"[
  {"type":"MOD_INFO","id":"core","name":"test","core":true},
  {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2},
  {"type":"terrain","id":"t_window","name":"window","symbol":"o","move_cost":0},
  {"type":"terrain","id":"t_wall","name":"wall","symbol":"H","move_cost":0},
  {"type":"terrain","id":"t_door_c","name":"door","symbol":"+","move_cost":0,"open":"t_floor"},
  {"type":"terrain","id":"t_water_sh","name":"water","symbol":"~","move_cost":8},
  {"type":"furniture","id":"f_bench","name":"bench","symbol":"b","move_cost_mod":1},
  {"type":"furniture","id":"f_crate_c","name":"crate","symbol":"X","move_cost_mod":-1},
  {"type":"EXTERNAL_OPTION","name":"MAX_HARVEST_COUNT","stype":"int","value":12},
  {"type":"EXTERNAL_OPTION","name":"FUNGUS_SPORE_CREATURES_THRESHOLD","stype":"int","value":250},
  {"type":"EXTERNAL_OPTION","name":"PLAYER_HEALING_RATE","stype":"float","value":0.0002}
]"#;
const LOOSE_MOD: &str = r#"[
  {"type":"MOD_INFO","id":"loose","name":"loose","dependencies":["core"]},
  {"type":"EXTERNAL_OPTION","name":"MAX_HARVEST_COUNT","stype":"float","value":20.0},
  {"type":"EXTERNAL_OPTION","name":"FUNGUS_SPORE_CREATURES_THRESHOLD","stype":"int","value":200.5},
  {"type":"EXTERNAL_OPTION","name":"PLAYER_HEALING_RATE","stype":"int","value":1},
  {"type":"EXTERNAL_OPTION","name":"NO_FAULTS","value":true},
  {"type":"EXTERNAL_OPTION","name":"SEASON_NAME","stype":"text","value":"spring"},
  {"type":"EXTERNAL_OPTION","stype":"bool","value":true}
]"#;

/// Release 0.206.0 wrote this save with the mod above, when it ignored all
/// but the healing rate. The save must resume with the same report. The rows
/// that do not match their type are left out and named.
#[test]
fn an_earlier_save_with_loosely_typed_options_resumes() {
    let mut crt = Sandbox::new("");
    for (id, text) in [("core", LOOSE_CORE), ("loose", LOOSE_MOD)] {
        let root = crt.dir.join("packs").join(id);
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("modinfo.json"), text).unwrap();
    }
    crt.data = crt.dir.join("packs/core");
    let old = include_str!("fixtures/loose-options-206.json");
    fs::write(crt.dir.join(SAVE), old).unwrap();
    let resumed = crt.run(&[
        "--lang",
        "en",
        "--mods-dir",
        "packs",
        "--load",
        SAVE,
        "--replay",
        "d",
        "--save",
        "again.json",
    ]);
    assert!(resumed.status.success(), "{resumed:?}");
    let expected = [
        "Mod options without an effect yet:",
        "FUNGUS_SPORE_CREATURES_THRESHOLD",
        "Mod options ignored for a wrong type:",
        "MAX_HARVEST_COUNT, NO_FAULTS, SEASON_NAME",
    ];
    assert_eq!(notice(&resumed), expected);
    let report: Value = serde_json::from_slice(&resumed.stdout).unwrap();
    let start = ["--mods-dir", "packs", "--mods", "loose", "--replay", "dd"];
    assert_eq!(report, crt.replay(&start));
    let again = [
        "--mods-dir",
        "packs",
        "--load",
        "again.json",
        "--replay",
        "",
    ];
    assert_eq!(report, crt.replay(&again));
}
