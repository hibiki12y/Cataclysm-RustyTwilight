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
