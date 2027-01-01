//! Cross-process tests of changing weather, physical hazards and protection.
use super::*;

/// Sunset itself still counts as day. Reload a second later, then compare
/// the next weather update with a seed 301 replay that never stopped.
#[test]
fn a_dusk_checkpoint_keeps_the_last_weather_sample_and_current_light() {
    let crt = Sandbox::new("");
    let start = [
        "--campaign",
        "--seed",
        "301",
        "--start-hour",
        "20",
        "--replay",
    ];
    let minute = ".".repeat(60);
    let live = crt.replay(&[&start[..], &[".", "--save", SAVE]].concat());
    assert_eq!(live["elapsed_moves"], 100);
    assert_eq!(live["weather"]["id"], "sunny");
    assert_eq!(live["weather"]["light_modifier"], 2);
    assert_eq!(live["senses"]["ambient_light"], 114);

    let resumed = crt.replay(&["--load", SAVE, "--replay", ""]);
    assert_eq!(resumed["weather"], live["weather"]);
    assert_eq!(resumed["senses"], live["senses"]);
    let late = crt.replay(&["--load", SAVE, "--replay", &minute[1..59], "--save", SAVE]);
    assert_eq!(late["elapsed_moves"], 5_900);
    assert_eq!(late["weather"], live["weather"]);
    assert_eq!(late["senses"]["ambient_light"], 112);
    let next = crt.replay(&["--load", SAVE, "--replay", "."]);
    assert_eq!(next["elapsed_moves"], 6_000);
    assert_eq!(next["weather"]["id"], "clear");
    assert_eq!(next, crt.replay(&[&start[..], &[minute.as_str()]].concat()));
}

/// Save a failed escape with the tactics panel open. Reload in a fresh
/// process, then compare the successful attempt with one continuous replay.
#[test]
fn web_resume_keeps_the_field_consumed_and_the_next_escape_roll() {
    let crt = Sandbox::pinned("");
    let trapped = crt.replay(&[
        "--campaign",
        "--seed",
        "9",
        "--hazard",
        "fd_web:3",
        "--replay",
        ".@",
        "--save",
        SAVE,
    ]);
    assert_eq!(trapped["tactics"]["webbed"], 3);
    assert_eq!(trapped["tactics"]["web_speed_penalty"], 30);
    assert!(trapped["fields"].get("fd_web").is_none());
    let escaped = crt.replay(&["--load", SAVE, "--replay", "g", "--save", SAVE]);
    assert!(escaped["tactics"].get("webbed").is_none());
    assert_eq!(trapped["elapsed_moves"], 143);
    assert_eq!(escaped["elapsed_moves"], 286);
    assert_eq!(escaped["player"], trapped["player"]);
    assert_eq!(escaped["tactics"]["report"]["complete"], true);
    assert_eq!(
        escaped,
        crt.replay(&[
            "--campaign",
            "--seed",
            "9",
            "--hazard",
            "fd_web:3",
            "--replay",
            ".@g"
        ])
    );
    assert_eq!(escaped, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// The weather screen is free. Preserve its forecast and terrain memory
/// across an immediate reload and check the forecast again three hours later.
#[test]
fn a_saved_forecast_matches_the_later_sky() {
    let crt = Sandbox::pinned("");
    let now = crt.replay(&["--campaign", "--replay", "#", "--save", SAVE]);
    assert_eq!(now["elapsed_moves"], 0);
    assert_eq!(now["weather"]["id"], "drizzle");
    assert_eq!(now["sheltered"], true);
    assert!(now["senses"]["known_tiles"].as_u64().unwrap() > 0);
    assert_eq!(
        now,
        crt.replay(&["--load", SAVE, "--replay", "", "--save", SAVE])
    );
    let later = crt.replay(&["--load", SAVE, "--replay", "#~3~3~3#", "--save", SAVE]);
    assert_eq!(later["elapsed_moves"], 1_080_000);
    assert_eq!(now["forecast"][1]["hours"], 3);
    assert_eq!(now["forecast"][1]["weather"], later["weather"]);
    assert_eq!(now["forecast"][1]["at"], later["clock"]);
    assert_eq!(later["weather"]["id"], "lightning");
    assert_eq!(later, crt.replay(&["--campaign", "--replay", "~3~3~3#"]));
}

/// Leave a dangerous square, or wait there until the first hit. Reopen the
/// same slot and restart to prove that the starting plume is distinct from
/// its current intensity and from the accumulated physiological dose.
#[test]
fn hazards_interrupt_waiting_and_restart_from_the_original_field() {
    let crt = Sandbox::pinned("");
    for (id, level, moves, hp) in [
        ("fd_fire", 3, 100, 91),
        ("fd_smoke", 2, 1_000, 98),
        ("fd_toxic_gas", 1, 500, 98),
        ("fd_nuke_gas", 3, 100, 97),
    ] {
        let field = format!("{id}:{level}");
        let start = ["--campaign", "--hazard", &field, "--replay"];
        let damage = crt.replay(&[&start[..], &["~1#", "--save", SAVE]].concat());
        assert_eq!(damage["hp"], hp);
        if id == "fd_fire" {
            let parts = &damage["injuries"]["parts"];
            for (name, loss) in [
                ("torso", 8),
                ("arm_l", 13),
                ("arm_r", 17),
                ("leg_l", 17),
                ("leg_r", 19),
                ("head", 0),
            ] {
                let part = &parts[name];
                assert_eq!(
                    part["max_hp"].as_u64().unwrap() - part["hp"].as_u64().unwrap(),
                    loss,
                    "{name}"
                );
            }
        }
        assert_eq!(damage["elapsed_moves"], moves);
        assert_eq!(damage["fields"][id], level);
        assert_eq!(damage, crt.replay(&["--load", SAVE, "--replay", ""]));
        let escaped = crt.replay(&["--load", SAVE, "--replay", "ra~1#", "--save", SAVE]);
        assert_eq!(escaped["hp"], 100);
        assert_eq!(escaped["elapsed_moves"], 6100);
        assert_eq!(escaped["fields"], json!({}));
        assert_eq!(escaped, crt.replay(&[&start[..], &["a~1#"]].concat()));
    }
}

/// A fire of level three lights the floor beside it, as in BN. The wait of a
/// survivor who stepped aside stops when the flames reach the new square,
/// also after a save on the way.
#[test]
fn flames_follow_a_survivor_who_steps_aside() {
    let crt = Sandbox::new("");
    let start = ["--campaign", "--hazard", "fd_fire:3", "--replay"];
    crt.replay(&[&start[..], &["", "--save", SAVE]].concat());
    let reached = crt.replay(&["--load", SAVE, "--replay", "a~1#"]);
    assert_eq!(reached["elapsed_moves"], 300);
    assert_eq!(reached["fields"], json!({"fd_fire":1}));
    assert_eq!(reached, crt.replay(&[&start[..], &["a~1#"]].concat()));
}

/// A level-three fire used to burn only the torso. Reopen a genuine
/// v0.74 checkpoint and restart it, preserving the old rule both times.
#[test]
fn pre_contact_fire_keeps_torso_only_damage() {
    let crt = Sandbox::new("");
    fs::write(crt.dir.join(SAVE), include_bytes!("fixtures/burn-074.json")).unwrap();
    let old = crt.replay(&["--load", SAVE, "--replay", "", "--save", "old.json"]);
    assert_eq!(old["hp"], 86);
    assert_eq!(old["elapsed_moves"], 100);
    assert!(old.get("field_exposure").is_none());
    for name in ["torso", "arm_l", "arm_r", "leg_l", "leg_r", "head"] {
        let part = &old["injuries"]["parts"][name];
        let loss = if name == "torso" { 12 } else { 0 };
        assert_eq!(
            part["max_hp"].as_u64().unwrap() - part["hp"].as_u64().unwrap(),
            loss,
            "{name}"
        );
    }
    assert_eq!(old, crt.replay(&["--load", "old.json", "--replay", "r~1#"]));
}

/// Step back into the same gas with the mask in the pack, idle on the
/// face or prepared. Only a worn, prepared mask filters all 61 breaths.
#[test]
fn the_mask_has_to_be_worn_to_filter_the_air() {
    let crt = Sandbox::pinned("");
    let opts = ["--campaign", "--hazard", "fd_toxic_gas:3", "--replay"];
    for (keys, worn, active, poison) in [
        ("ws~1#", false, false, 24),
        ("w;78as~1#", false, true, 24),
        ("w;78es~1#", true, false, 18),
    ] {
        let exposed = crt.replay(&[&opts[..], &[keys]].concat());
        let mask = instance(&exposed, 78);
        assert_eq!(exposed["exposure"]["poison"], poison, "{keys}");
        assert_eq!(exposed["field_exposure"]["fd_toxic_gas"], 3);
        assert_eq!(mask["equipped"], worn);
        assert_eq!(mask["tool_charges"], 100);
        assert_eq!(mask["gas_mask"], json!({"active":active, "absorbed":0}));
    }
    let masked = crt.replay(&[&opts[..], &["w;78e;78as~1#", "--save", SAVE]].concat());
    assert_eq!(masked["hp"], 100);
    assert_eq!(masked["elapsed_moves"], 6300);
    assert_eq!(masked["exposure"]["poison"], 0);
    assert_eq!(masked["field_exposure"]["fd_toxic_gas"], 0);
    assert_eq!(
        masked["environmental_protection"],
        json!({"mouth":16,"eyes":16})
    );
    let mask = instance(&masked, 78);
    assert_eq!(mask["equipped"], true);
    assert_eq!(mask["tool_charges"], 92);
    assert_eq!(mask["gas_mask"], json!({"active":true, "absorbed":75}));
    assert_eq!(masked, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// Some kinds have fewer than three intensities. The refusal must name the
/// kind and its highest intensity, or the player has to guess. The highest
/// one itself starts a campaign.
#[test]
fn a_hazard_above_its_highest_intensity_is_explained() {
    let crt = Sandbox::pinned("");
    for (language, reason) in [
        (
            "en",
            "fd_gas_remover has no intensity 2. Its highest intensity is 1",
        ),
        ("ko", "필드 fd_gas_remover의 최고 강도는 1입니다"),
    ] {
        let text = refused_hazard(&crt, &["--campaign"], "fd_gas_remover:2", language);
        assert!(text.contains(reason), "{text}");
    }
    let start = ["--campaign", "--hazard", "fd_gas_remover:1", "--replay", ""];
    assert!(crt.run(&start).status.success());
}

/// --lang comes last here, as a player may type it.
fn refused_hazard(crt: &Sandbox, options: &[&str], field: &str, language: &str) -> String {
    let rest = ["--hazard", field, "--replay", "", "--lang", language];
    let out = crt.run(&[options, &rest].concat());
    assert!(!out.status.success() && out.stdout.is_empty(), "{out:?}");
    String::from_utf8(out.stderr).unwrap()
}

/// Every refusal of --hazard must use the language of --lang, also when that
/// option follows. An unknown field once printed the ids of all fields in one
/// line, so check the length too.
#[test]
fn hazard_refusals_come_in_both_languages() {
    let crt = Sandbox::pinned("");
    let campaign = &["--campaign"][..];
    for (options, field, word) in [
        (campaign, "fd_nowhere:1", "\"fd_nowhere\""),
        (campaign, "fd_smok:1", "fd_smoke"),
        (campaign, "fd_blood:4", "1-3"),
        (campaign, "fd_blood", "--hazard fd_smoke:2"),
        (
            &["--campaign", "--hazard", "fd_fire:1"],
            "fd_fire:1",
            "--hazard",
        ),
        (&["--survival"], "fd_fire:1", "--campaign"),
    ] {
        let [ko, en] = ["ko", "en"].map(|l| refused_hazard(&crt, options, field, l));
        let hangul = |text: &str| text.chars().any(|c| ('가'..='힣').contains(&c));
        assert!(hangul(&ko) && !hangul(&en), "{ko}\n{en}");
        for text in [&ko, &en] {
            assert!(text.contains(word) && text.len() < 300, "{text}");
            assert_eq!(text.lines().count(), 1, "{text}");
        }
    }
}

/// An old grid has its original unattenuated output. Reject fire commands
/// and malformed new hazards without replacing an existing checkpoint.
#[test]
fn old_grids_and_invalid_hazards_cannot_acquire_weather() {
    let crt = Sandbox::pinned("");
    fs::write(crt.dir.join(SAVE), include_bytes!("fixtures/grid-026.json")).unwrap();
    let grid = crt.replay(&["--load", SAVE, "--replay", "", "--save", SAVE]);
    assert!(grid.get("weather").is_none());
    assert_eq!(grid["grid"]["stored_kj"], 54);
    let original = fs::read(crt.dir.join(SAVE)).unwrap();
    for cmd in ["3l", "3e", "|#"] {
        crt.reject(&["--load", SAVE, "--replay", cmd, "--save", SAVE]);
    }
    for hazard in ["fd_fire", "fd_fire:4", "fd_smoke:0", "bad:1", "fd_fire:-1"] {
        crt.reject(&[
            "--campaign",
            "--hazard",
            hazard,
            "--replay",
            "",
            "--save",
            SAVE,
        ]);
    }
    crt.reject(&["--survival", "--hazard", "fd_fire:1", "--replay", ""]);
    assert_eq!(original, fs::read(crt.dir.join(SAVE)).unwrap());
    assert_eq!(grid, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// A new campaign can start in every field type of BN. These three once had
/// rules of their own that refused them. Start in each, save it, and compare
/// a turn after loading with the same turn without a save.
#[test]
fn a_campaign_can_start_in_water_bile_or_milk() {
    let crt = Sandbox::pinned("");
    for (field, kind) in [
        ("fd_water:1", "fd_water"),
        ("fd_bile:3", "fd_bile"),
        ("fd_milk:3", "fd_milk"),
    ] {
        let start = ["--campaign", "--seed", "9", "--hazard", field, "--replay"];
        let first = crt.replay(&[&start[..], &["", "--save", SAVE]].concat());
        assert!(first["fields"].get(kind).is_some(), "{}", first["fields"]);
        assert_eq!(
            crt.replay(&["--load", SAVE, "--replay", "."]),
            crt.replay(&[&start[..], &["."]].concat())
        );
    }
}

/// A cold day must reject planting even after the ground is tilled. Check
/// that the failed request leaves the seed, soil, clock and save untouched.
#[test]
fn cold_ground_refuses_a_seed_without_spending_it() {
    let crt = Sandbox::pinned("");
    let start = crt.replay(&[
        "--campaign",
        "--season-days",
        "14",
        "--replay",
        "aeddvawssssssssssssss|6t.|6s*2",
        "--save",
        SAVE,
    ]);
    assert!(start["weather"]["temperature_c"].as_f64().unwrap() < 10.);
    assert_eq!(start["homestead"]["terrain"], "t_dirtmound");
    crt.reject(&["--load", SAVE, "--replay", ".", "--save", SAVE]);
    assert_eq!(start, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// Start a real bench fire, check the physical items, cook over it instead
/// of using the electric hotplate, then save the smoke after dousing it.
#[test]
fn a_saved_fire_heats_a_pan_without_spending_battery_power() {
    let crt = Sandbox::pinned("");
    let preview = crt.replay(&["--campaign", "--replay", "|3l", "--save", SAVE]);
    assert_eq!(preview["homestead"]["input"], "light");
    assert_eq!(instance(&preview, 77)["tool_charges"], 20);
    assert_eq!(instance(&preview, 19)["id"], "stick");
    let flame = crt.replay(&["--load", SAVE, "--replay", ".|3", "--save", SAVE]);
    assert_eq!(flame["elapsed_moves"], 40);
    assert_eq!(flame["homestead"]["fields"], json!({"fd_fire":1}));
    assert_eq!(instance(&flame, 77)["tool_charges"], 19);
    assert!(flame["item_instances"]
        .as_array()
        .unwrap()
        .iter()
        .all(|it| it["instance"] != 19));
    assert_eq!(instance(&flame, 20)["id"], "stick");
    for key in ["l.", "4l.", "4e."] {
        crt.reject(&["--load", SAVE, "--replay", key, "--save", SAVE]);
    }
    assert_eq!(flame, crt.replay(&["--load", SAVE, "--replay", ""]));
    let raw = crt.replay(&["--load", SAVE, "--replay", "e.|3"]);
    assert_eq!(raw["homestead"]["fields"], json!({}));
    assert_eq!(instance(&raw, 58)["contents"]["charges"], 1);
    assert_eq!(instance(&raw, 58)["contents"]["instance"], 59);
    assert_eq!(instance(&raw, 14)["contents"]["charges"], 6);
    let boiled = crt.replay(&[
        "--load",
        SAVE,
        "--replay",
        "|+/water_clean.*2.|3",
        "--save",
        SAVE,
    ]);
    assert_eq!(boiled["craft_report"]["consumption"]["tools"], json!([]));
    assert_eq!(instance(&boiled, 57)["battery"]["charges"], 100);
    assert_eq!(instance(&boiled, 58)["contents"]["id"], "water_clean");
    assert_eq!(instance(&boiled, 58)["contents"]["charges"], 2);
    let out = crt.replay(&["--load", SAVE, "--replay", "e.|3", "--save", SAVE]);
    assert_eq!(out["homestead"]["fields"], json!({"fd_smoke":3}));
    assert_eq!(instance(&out, 14)["contents"]["charges"], 5);
    assert_eq!(out, crt.replay(&["--load", SAVE, "--replay", ""]));
    assert_eq!(
        out,
        crt.replay(&["--campaign", "--replay", "|3l.+/water_clean.*2.|3e.|3"])
    );
}

/// Since the lighting job of BN, a match takes 1000 moves and one charge on a
/// stick, which stays where it is. Light the bench as above in a campaign of
/// the current rules, save it and go on in a new process. Two squares that
/// cannot burn still refuse the match.
#[test]
fn a_match_lights_a_stick_and_leaves_it_there() {
    let crt = Sandbox::new("");
    let preview = crt.replay(&["--campaign", "--replay", "|3l", "--save", SAVE]);
    assert_eq!(preview["homestead"]["input"], "light");
    assert_eq!(instance(&preview, 77)["tool_charges"], 20);
    let flame = crt.replay(&["--load", SAVE, "--replay", ".|3", "--save", SAVE]);
    assert_eq!(flame["elapsed_moves"], 1000);
    assert_eq!(flame["homestead"]["fields"], json!({"fd_fire":1}));
    assert_eq!(instance(&flame, 77)["tool_charges"], 19);
    for stick in [19, 20] {
        assert_eq!(instance(&flame, stick)["id"], "stick");
    }
    // The square to the west has a wooden floor, which BN can light.
    for key in ["l.", "4e."] {
        crt.reject(&["--load", SAVE, "--replay", key, "--save", SAVE]);
    }
    assert_eq!(flame, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// As in BN, a fire that made no smoke leaves none when it is put out. An
/// earlier campaign keeps its smoke. How: light the
/// brazier, boil water on it and douse it.
#[test]
fn a_doused_fire_leaves_smoke_only_in_earlier_campaigns() {
    for (crt, left) in [
        (Sandbox::pinned(""), json!({"fd_smoke":3})),
        (Sandbox::new(""), json!({})),
    ] {
        let out = crt.replay(&["--campaign", "--replay", "|3l.+/water_clean.*2.|3e.|3"]);
        assert_eq!(out["homestead"]["fields"], left);
    }
}

/// In winter the survivor wears the first pair of boots. Check both feet
/// against the unprotected hands and resume in a new process partway through.
#[test]
fn winter_boots_insulate_feet_across_a_checkpoint() {
    let crt = Sandbox::pinned("");
    let start = [
        "--campaign",
        "--start-day",
        "95",
        "--start-hour",
        "2",
        "--shelter-item",
        "boots_winter",
        "--replay",
    ];
    let now = crt.replay(&[&start[..], &["w;12e~2#", "--save", SAVE]].concat());
    assert!(now["weather"]["temperature_c"].as_f64().unwrap() < 0.);
    assert_eq!(instance(&now, 12)["equipped"], true);
    assert_eq!(
        instance(&now, 12)["armor"]["covers"],
        json!(["foot_l", "foot_r"])
    );
    let parts = now["exposure"]["parts"].as_array().unwrap();
    let layers = now["thermal_clothing"].as_array().unwrap();
    assert_eq!(parts.len(), 11);
    assert_eq!(layers.len(), parts.len());
    let hand = parts.iter().find(|p| p["part"] == "hand_l").unwrap();
    for side in ["foot_l", "foot_r"] {
        let gear = layers.iter().find(|l| l["part"] == side).unwrap();
        assert_eq!(gear["warmth"], 80);
        assert_eq!(gear["waterproof"], true);
        let foot = parts.iter().find(|p| p["part"] == side).unwrap();
        assert!(foot["centi_c"].as_i64().unwrap() > hand["centi_c"].as_i64().unwrap());
    }
    let later = crt.replay(&["--load", SAVE, "--replay", "#~2#", "--save", SAVE]);
    assert_eq!(
        later["elapsed_moves"].as_u64().unwrap(),
        now["elapsed_moves"].as_u64().unwrap() + 30_000
    );
    assert_eq!(later, crt.replay(&[&start[..], &["w;12e~2~2#"]].concat()));
}

/// Use a real v0.75 save from a fire tile. The later sprinkler field
/// must not invalidate its rules or change the next turn of damage.
#[test]
fn fire_before_sprinklers_keeps_its_original_field_rules() {
    let crt = Sandbox::new("");
    let original = include_bytes!("fixtures/hazard-075.json");
    fs::write(crt.dir.join(SAVE), original).unwrap();
    let report = crt.replay(&["--load", SAVE, "--replay", "", "--save", "new.json"]);
    assert_eq!(report["hp"], 95);
    assert_eq!(report["elapsed_moves"], 100);
    assert_eq!(report["fields"], json!({"fd_fire":2}));
    assert_eq!(report, crt.replay(&["--load", "new.json", "--replay", ""]));
    let mut prior: Value = serde_json::from_slice(original).unwrap();
    let current: Value =
        serde_json::from_slice(&fs::read(crt.dir.join("new.json")).unwrap()).unwrap();
    prior["game"]["version"] = json!(env!("CARGO_PKG_VERSION"));
    assert_eq!(current["game"], prior["game"]);
    let next = crt.replay(&["--load", "new.json", "--replay", "#."]);
    assert_eq!(next["elapsed_moves"], 209);
    assert_eq!(next["hp"], 85);
    assert_eq!(next["injuries"]["parts"]["torso"]["hp"], 71);
    assert_eq!(next, crt.replay(&["--load", SAVE, "--replay", "#."]));
    assert_eq!(fs::read(crt.dir.join(SAVE)).unwrap(), original);
}

/// Start in a gas of rule wave 1, save while it spreads and continue in a
/// fresh process. The result must equal one uninterrupted game, and a new
/// kind works by its id alone.
#[test]
fn a_saved_plume_of_a_new_kind_continues_the_same() {
    let crt = Sandbox::pinned("");
    for field in ["fd_tear_gas:3", "fd_gas_vent:2", "fd_blood:3"] {
        let start = ["--campaign", "--seed", "9", "--hazard", field, "--replay"];
        let half = crt.replay(&[&start[..], &["...", "--save", SAVE]].concat());
        let (id, _) = field.split_once(':').unwrap();
        assert!(
            half["fields"].get(id).is_some(),
            "{field}: {}",
            half["fields"]
        );
        let resumed = crt.replay(&["--load", SAVE, "--replay", "...."]);
        assert_eq!(
            resumed,
            crt.replay(&[&start[..], &["......."]].concat()),
            "{field}"
        );
    }
}

/// Stop in the middle of a thunderstorm and of a snowfall. The next process
/// must show the same report, then hear the same thunder and get as wet as in
/// one continuous replay.
#[test]
fn a_storm_goes_on_after_a_reload() {
    let crt = Sandbox::pinned("");
    let start = ["--campaign", "--replay"];
    let first = crt.replay(&[&start[..], &["~3~3~3~1", "--save", SAVE]].concat());
    assert_eq!(first["weather"]["id"], "lightning");
    assert_eq!(
        first["storm"],
        json!({"thunder": 10833, "lightning": 10766})
    );
    assert_eq!(first, crt.replay(&["--load", SAVE, "--replay", ""]));
    let later = crt.replay(&["--load", SAVE, "--replay", "~3", "--save", SAVE]);
    assert!(later["storm"]["lightning"].as_u64() > first["storm"]["lightning"].as_u64());
    assert_eq!(later, crt.replay(&[&start[..], &["~3~3~3~1~3"]].concat()));

    let start = ["--campaign", "--start-day", "90", "--replay"];
    let dry = crt.replay(&[&start[..], &["g>>~1", "--save", SAVE]].concat());
    assert_eq!(dry["weather"]["id"], "snowstorm");
    assert_eq!(dry["sheltered"], false);
    assert_eq!(dry["exposure"]["wetness"], 0);
    let wet = crt.replay(&["--load", SAVE, "--replay", "~1", "--save", SAVE]);
    assert_eq!(wet["exposure"]["wetness"], 29);
    assert_eq!(wet["exposure"]["parts"][0]["wetness"], 80);
    assert_eq!(wet, crt.replay(&["--load", SAVE, "--replay", ""]));
    assert_eq!(wet, crt.replay(&[&start[..], &["g>>~1~1"]].concat()));
}
