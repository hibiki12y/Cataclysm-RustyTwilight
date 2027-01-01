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
    let crt = Sandbox::pinned("");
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
    // CRAZY has no effect in BN either, spell scaling works in CRT, and
    // `lua-option-effects` applies `BALANCED_MUTATIONS` and `CBM_SLOTS_ENABLED`.
    assert!(notice(&start).is_empty(), "{:?}", notice(&start));
    let resumed = crt.run(&["--lang", "en", "--load", SAVE, "--replay", "."]);
    assert!(resumed.status.success(), "{resumed:?}");
    assert!(notice(&resumed).is_empty(), "{:?}", notice(&resumed));
    let straight = crt.replay(&["--campaign", "--mods", mods, "--replay", "..."]);
    let resumed: Value = serde_json::from_slice(&resumed.stdout).unwrap();
    assert_eq!(resumed, straight);
}

/// Loading the mod once must silence the startup warning in both processes.
/// Resume a seed 42 campaign with its saved mods and compare the full report.
#[test]
fn magical_nights_mana_option_is_applied_on_start_and_reload() {
    let crt = Sandbox::new("");
    let start = crt.run(&[
        "--campaign",
        "--seed",
        "42",
        "--mods",
        "MagicalNights",
        "--lang",
        "en",
        "--replay",
        "",
        "--save",
        SAVE,
    ]);
    assert!(
        start.status.success() && start.stderr.is_empty(),
        "{start:?}"
    );
    let save = fs::read(crt.dir.join(SAVE)).unwrap();
    let load = crt.run(&["--load", SAVE, "--lang", "ko", "--replay", ""]);
    assert!(load.status.success() && load.stderr.is_empty(), "{load:?}");
    assert_eq!(load.stdout, start.stdout);
    assert_eq!(fs::read(crt.dir.join(SAVE)).unwrap(), save);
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
    // FUNGUS_SPORE_CREATURES_THRESHOLD is implemented (a0d473db7e, #376), so
    // only the wrong-type rows are reported on resume.
    let expected = [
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

/// A mod author mistypes an option, or a file of the mod is damaged. The mod
/// cannot be used then, and a Korean player must read why without English:
/// which mod, which option and which entry. The English text has the same
/// facts. A damaged file keeps the message of the parser below the reason.
#[test]
fn an_unusable_option_is_explained_in_both_languages() {
    let mut crt = Sandbox::new("");
    let option = |name: &str, stype: &str, value: Value| json!({"type":"EXTERNAL_OPTION","name":name,"stype":stype,"value":value});
    let stamina = option("PLAYER_MAX_STAMINA", "int", json!(5000));
    let write = |id: &str, text: &str| {
        let root = crt.dir.join("packs").join(id);
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("modinfo.json"), text).unwrap();
    };
    write("core", LOOSE_CORE);
    let cases = [
        (
            "stype",
            vec![option("PLAYER_MAX_STAMINA", "string", json!("big"))],
            [
                "PLAYER_MAX_STAMINA",
                "필요한 stype: int",
                "expected stype int",
            ],
        ),
        (
            "value",
            vec![option("PLAYER_HUNGER_RATE", "float", json!(-1))],
            ["PLAYER_HUNGER_RATE", "0 이상의 수", "at least zero"],
        ),
        (
            "flag",
            vec![option("MANA_REGEN_IS_FLAT", "bool", json!("yes"))],
            ["MANA_REGEN_IS_FLAT", "true 또는 false", "true or false"],
        ),
        (
            "speed",
            vec![option("MIN_MOVE_COST", "int", json!(70000))],
            ["MIN_MOVE_COST", "65535 이하의 정수", "up to 65535"],
        ),
        (
            "twice",
            vec![stamina.clone(), stamina],
            ["PLAYER_MAX_STAMINA", "두 번 있습니다", "duplicate"],
        ),
    ];
    for (id, rows, _) in &cases {
        let mut all = vec![json!({"type":"MOD_INFO","id":id,"name":id,"dependencies":["core"]})];
        all.extend(rows.iter().cloned());
        write(id, &json!(all).to_string());
    }
    let info = r#"{"type":"MOD_INFO","id":"torn","name":"torn","dependencies":["core"]}"#;
    write("torn", info);
    fs::write(crt.dir.join("packs/torn/more.json"), "[{").unwrap();
    crt.data = crt.dir.join("packs/core");
    let refused = |id: &str, language: &str| {
        let out = crt.run(&[
            "--mods-dir",
            "packs",
            "--mods",
            id,
            "--replay",
            "",
            "--lang",
            language,
        ]);
        assert!(!out.status.success() && out.stdout.is_empty(), "{out:?}");
        String::from_utf8(out.stderr).unwrap()
    };
    for (id, rows, [name, korean, english]) in &cases {
        let entry = rows.len() + 1;
        for (language, words) in [
            (
                "ko",
                [
                    &format!("모드 {id}의"),
                    *korean,
                    &format!("{entry}번째 항목"),
                ],
            ),
            (
                "en",
                [&format!("mod {id}:"), *english, &format!("entry {entry}:")],
            ),
        ] {
            let text = refused(id, language);
            assert!(
                text.contains(name) && text.contains("modinfo.json"),
                "{text}"
            );
            assert!(words.iter().all(|word| text.contains(word)), "{text}");
            assert_eq!(text.lines().count(), 1, "{text}");
        }
    }
    let text = refused("torn", "ko");
    assert!(text.starts_with("Error: 모드 torn의 "), "{text}");
    assert!(text.contains("more.json") && text.contains("EOF"), "{text}");
    assert!(refused("torn", "en").starts_with("Error: mod torn: "));
}
