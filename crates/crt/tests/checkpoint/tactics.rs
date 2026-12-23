//! Exercise the BN manual and monster attack menus in separate CLI processes.

use super::*;

/// Resume on the worn riot shield, switch arms and try to wield a hammer.
/// At strength one the 566 g hammer needs both hands, so the failed attempt
/// must preserve the shield, its spare and the cost of the earlier switch.
#[test]
fn riot_shield_selection_survives_a_process_restart() {
    let crt = Sandbox::new("");
    let start = [
        "--campaign",
        "--strength",
        "1",
        "--shelter-item",
        "shield_riot",
        "--replay",
    ];
    let left = crt.replay(&[&start[..], &["w;12e;12", "--save", SAVE]].concat());
    let block = json!({
        "instance": 12, "item": "shield_riot", "projectile_torso": 90, "projectile_leg": 75,
    });
    assert_eq!(left["equipment"]["block"], block);
    assert_eq!(left["equipment"]["shield_side"], "left");
    assert_eq!(
        instance(&left, 12)["armor"]["covers"],
        json!(["arm_l", "hand_l"])
    );
    let spare = instance(&left, 13);
    assert_eq!(spare["id"], "shield_riot");
    assert_eq!(spare["equipped"], false);
    assert_eq!(
        spare["armor"]["covers"],
        json!(["arm_either", "hand_either"])
    );

    let right = crt.replay(&["--load", SAVE, "--replay", "]", "--save", SAVE]);
    assert_eq!(right["equipment"]["block"], block);
    assert_eq!(right["equipment"]["shield_side"], "right");
    assert_eq!(instance(&right, 12)["equipped"], true);
    assert_eq!(
        instance(&right, 12)["armor"]["covers"],
        json!(["arm_r", "hand_r"])
    );
    assert_eq!(instance(&right, 13), spare);
    assert_eq!(right, crt.replay(&[&start[..], &["w;12e;12]"]].concat()));

    assert_eq!(instance(&right, 46)["id"], "hammer");
    assert_eq!(instance(&right, 46)["two_handed"], true);
    let blocked = crt.replay(&["--load", SAVE, "--replay", ";46e", "--save", SAVE]);
    assert_eq!(blocked, right);
    let slot: Value = serde_json::from_slice(&fs::read(crt.dir.join(SAVE)).unwrap()).unwrap();
    assert_eq!(slot["game"]["state"]["last"], json!(["hands_busy", 0]));
    assert_eq!(blocked, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// v0.87 saved a damaged wooden shield and bat with a riot shield
/// selected in the pack. Resave the imported spellcaster, then switch
/// arms and attack to check both the old equipment rules and the next hit.
#[test]
fn legacy_shields_keep_their_original_armor_and_weapon_wear() {
    let crt = Sandbox::new("");
    let original = include_bytes!("fixtures/shield-087.json");
    fs::write(crt.dir.join(SAVE), original).unwrap();
    let report = crt.replay(&["--load", SAVE, "--replay", "", "--save", "new.json"]);
    assert_eq!(report["equipment"]["shield"], "shield_wooden");
    assert_eq!(report["equipment"]["shield_side"], "left");
    assert!(report["equipment"].get("block").is_none());
    assert_eq!(instance(&report, 1)["armor"]["damage"], 2);
    assert_eq!(instance(&report, 3)["weapon_condition"]["damage"], 1);
    let spare = instance(&report, 4);
    assert_eq!(spare["id"], "shield_riot");
    assert_eq!(spare["equipped"], false);
    assert!(spare.get("armor").is_none());
    let magic = &report["powers"]["magic"];
    assert_eq!(magic["known"]["magic_missile"], 1);
    // Rule wave 1 added four spells, but not to this campaign.
    assert_eq!(magic["arcana"]["supported"], 180);

    let mut prior: Value = serde_json::from_slice(original).unwrap();
    let current: Value =
        serde_json::from_slice(&fs::read(crt.dir.join("new.json")).unwrap()).unwrap();
    prior["game"]["version"] = json!(env!("CARGO_PKG_VERSION"));
    assert_eq!(current["game"], prior["game"]);

    let next = crt.replay(&["--load", "new.json", "--replay", ";;1]d"]);
    assert_eq!(next["elapsed_moves"], 402);
    assert_eq!(next["equipment"]["shield_side"], "right");
    assert_eq!(instance(&next, 1)["armor"]["damage"], 2);
    assert_eq!(instance(&next, 3)["weapon_condition"]["damage"], 2);
    assert_eq!(instance(&next, 4), spare);
    assert_eq!(next["injuries"]["parts"]["leg_l"]["hp"], 77);
    assert_eq!(next, crt.replay(&["--load", SAVE, "--replay", ";;1]d"]));
    assert_eq!(fs::read(crt.dir.join(SAVE)).unwrap(), original);
}

/// A boxing lesson costs one chapter. Preserve the selected style and
/// unfinished row number, then resume the free technique selection.
#[test]
fn manual_and_technique_resume_without_charging_twice() {
    let crt = Sandbox::new("");
    let start = [
        "--campaign",
        "--melee",
        "5",
        "--shelter-item",
        "manual_boxing",
    ];
    let game = |keys: &str| crt.replay(&[&start[..], &["--replay", keys]].concat());
    let menu = crt.replay(&[&start[..], &["--replay", "w@m.@s2.@t2", "--save", SAVE]].concat());
    assert_eq!(menu["elapsed_moves"], 60_100);
    assert_eq!(menu["tactics"]["style"], "style_boxing");
    assert_eq!(
        menu["tactics"]["buffs"],
        json!([{"id":"buff_boxing_static","stacks":1,"remaining":null}])
    );
    assert_eq!(menu["tactics"]["techniques"], json!(["tec_boxing_cross"]));
    assert_eq!(
        menu["tactics_menu"],
        json!({"page":"techniques","index":1,"typing":true})
    );
    assert_eq!(menu, crt.replay(&["--load", SAVE, "--replay", ""]));
    let chosen = crt.replay(&["--load", SAVE, "--replay", ".", "--save", SAVE]);
    assert_eq!(chosen["elapsed_moves"], menu["elapsed_moves"]);
    assert_eq!(chosen["tactics"]["technique"], "tec_boxing_cross");
    assert_eq!(chosen["tactics"]["report"]["moves"], 0);
    assert_eq!(chosen, game("w@m.@s2.@t2."));
    assert_eq!(chosen, crt.replay(&["--load", SAVE, "--replay", ""]));
    let crouched = crt.replay(&["--load", SAVE, "--replay", "_c", "--save", SAVE]);
    assert!(crouched["tactics"]["report"].is_null());
    assert_eq!(crouched, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// A live grab interrupts the guided walk on seed 42. The original
/// monster's attack clock and escape roll must survive a mid-menu save.
#[test]
fn a_grab_keeps_the_same_deadline_and_escape_roll() {
    let crt = Sandbox::new("");
    let held = crt.replay(&[
        "--campaign",
        "--seed",
        "42",
        "--replay",
        "aeddvag>>@v1",
        "--save",
        SAVE,
    ]);
    assert_eq!(held["tactics"]["grabbed"], true);
    assert_eq!(held["tactics"]["conditions"], json!({}));
    assert_eq!(held["tactics"]["last_attack"], "grab");
    assert!(held["monsters"]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["special_cooldowns"]["grab"]
            .as_u64()
            .is_some_and(|n| n > 0)));
    assert_eq!(held, crt.replay(&["--load", SAVE, "--replay", ""]));
    let free = crt.replay(&["--load", SAVE, "--replay", "g", "--save", SAVE]);
    assert_eq!(free["tactics"]["grabbed"], false);
    assert_eq!(free["tactics"]["report"]["action"], "escape");
    assert_eq!(free["tactics"]["report"]["moves"], 103);
    assert_eq!(free, crt.replay(&["--campaign", "--replay", "aeddvag>>@g"]));
    assert_eq!(free, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// Resume in the corpse menu, cancel a zombie's resurrection, and reject
/// a second pulp without replacing the saved result.
#[test]
fn pulping_preserves_the_body_but_removes_its_revival_deadline() {
    let crt = Sandbox::new("");
    let menu = crt.replay(&[
        "--campaign",
        "--replay",
        "aeddvag>>>>>>>>>>@c",
        "--save",
        SAVE,
    ]);
    let body = &menu["tactics"]["corpses"][0];
    assert_eq!(body["monster"], "mon_zombie_rot");
    assert_eq!(body["age_seconds"], 0);
    assert_eq!(body["rot_remainder"], 122_980);
    assert_eq!(menu, crt.replay(&["--load", SAVE, "--replay", ""]));
    assert_eq!(
        body["revive_at"].as_u64().unwrap(),
        body["died_at"].as_u64().unwrap() + 2_160_000
    );
    let pulped = crt.replay(&["--load", SAVE, "--replay", "x", "--save", SAVE]);
    let after = &pulped["tactics"]["corpses"][0];
    assert_eq!(after["slot"], body["slot"]);
    assert_eq!(after["pulped"], true);
    assert!(after["revive_at"].is_null());
    assert_eq!(after["rot_remainder"], 245_960);
    crt.reject(&["--load", SAVE, "--replay", "@cx", "--save", SAVE]);
    assert_eq!(pulped, crt.replay(&["--load", SAVE, "--replay", ""]));
    let older = crt.replay(&["--load", SAVE, "--replay", "..@c"]);
    assert_eq!(older["tactics"]["corpses"][0]["age_seconds"], 1);
    assert_eq!(
        older,
        crt.replay(&["--campaign", "--replay", "aeddvag>>>>>>>>>>@cx..@c"])
    );
    crt.reject(&["--survival", "--replay", "@"]);
}

/// A pre-tactics campaign has a bicycle but no grabs. The original seven
/// travel commands still reach the same city after an upgrade and reload.
#[test]
fn an_older_eastbound_trip_keeps_its_combat_timing() {
    let crt = Sandbox::new("");
    fs::write(
        crt.dir.join(SAVE),
        include_bytes!("fixtures/valley-031.json"),
    )
    .unwrap();
    let start = crt.replay(&["--load", SAVE, "--replay", "", "--save", SAVE]);
    assert_eq!(start["vehicles"][0]["prototype"], "bicycle_electric");
    assert_eq!(start["guide_exit"], "east");
    assert!(start.get("tactics").is_none());
    crt.reject(&["--load", SAVE, "--replay", "@", "--save", SAVE]);
    let city = crt.replay(&["--load", SAVE, "--replay", ">>>>>>>d", "--save", SAVE]);
    assert_eq!(city["active_zone"], "frontier/1/0");
    assert_eq!(city["elapsed_moves"], 6827);
    assert_eq!(city["kills"], 1);
    assert_eq!(city, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// A hospital pursuer reaches the valley after a mid-route checkpoint.
/// Compare actual CLI saves, retaining its original hospital spawn identity.
#[test]
fn a_hospital_pursuer_crosses_the_gate_after_reloading() {
    let crt = Sandbox::new("");
    let start = ["--campaign", "--site", "hospital", "--seed", "42"];
    let first = crt.replay(&[&start[..], &["--replay", "aa...", "--save", SAVE]].concat());
    let count = first["tactics"]["pursuers"].as_u64().unwrap();
    assert!(count > 0);
    let arrived = crt.replay(&["--load", SAVE, "--replay", ".......", "--save", SAVE]);
    assert!(arrived["tactics"]["pursuers"].as_u64().unwrap() < count);
    assert!(arrived["monsters"]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["combat_status"]["origin"][0] == "frontier/1/0"));
    assert_eq!(
        arrived,
        crt.replay(&[&start[..], &["--replay", "aa.........."]].concat())
    );
    assert_eq!(arrived, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// Stop on the quarterstaff's reach row, resume the free selection and
/// compare against a single replay. Switching copies clears the choice.
#[test]
fn a_weapon_attack_can_be_selected_across_processes() {
    let crt = Sandbox::new("");
    let start = ["--campaign", "--shelter-item", "q_staff"];
    let game = |keys: &str| crt.replay(&[&start[..], &["--replay", keys]].concat());
    let menu = crt.replay(&[&start[..], &["--replay", "w;12e@w3", "--save", SAVE]].concat());
    assert_eq!(
        menu["tactics_menu"],
        json!({"page":"weapons","index":2,"typing":true})
    );
    assert_eq!(menu["equipment"]["weapon"], "q_staff");
    let attacks = &menu["equipment"]["weapon_attacks"];
    assert!(attacks["selected"].is_null());
    assert_eq!(attacks["options"][0]["id"], "BASH_NEAR");
    assert_eq!(attacks["options"][1]["max_range"], 2);
    let selected = crt.replay(&["--load", SAVE, "--replay", ".", "--save", SAVE]);
    assert_eq!(selected["elapsed_moves"], menu["elapsed_moves"]);
    assert_eq!(
        selected["equipment"]["attack_cost"],
        menu["equipment"]["attack_cost"]
    );
    assert_eq!(
        selected["equipment"]["weapon_attacks"]["selected"],
        "BASH_REACH"
    );
    assert_eq!(
        selected["equipment"]["attack_damage"],
        attacks["options"][1]["damage"][0]["raw"]
    );
    assert_eq!(selected["tactics"]["report"]["action"], "weapon_attack");
    assert_eq!(selected, game("w;12e@w3."));
    assert_eq!(selected, crt.replay(&["--load", SAVE, "--replay", ""]));
    let auto = crt.replay(&["--load", SAVE, "--replay", "@w1."]);
    assert_eq!(auto["equipment"], menu["equipment"]);
    let other = crt.replay(&["--load", SAVE, "--replay", ";13e"]);
    assert_eq!(other["equipment"]["weapon"], "q_staff");
    assert!(other["equipment"]["weapon_attacks"]["selected"].is_null());
}

/// Resume the numbered choice before confirming a real conditional move,
/// pass its expiration, and compare reactivation with uninterrupted play.
#[test]
fn capoeira_selection_survives_expiry_and_a_second_process() {
    let crt = Sandbox::new("");
    let start = [
        "--campaign",
        "--freeform",
        "--skill",
        "unarmed:5",
        "--shelter-item",
        "manual_capoeira",
        "--replay",
    ];
    let now = crt.replay(&[&start[..], &["w;21e@m.@s2.s@t3", "--save", SAVE]].concat());
    let technique = "tec_capoeira_sweepkick";
    assert_eq!(now["tactics"]["techniques"][1], technique);
    assert_eq!(
        now["tactics"]["technique_requirements"][0]["conditions"]["req_buffs"],
        json!(["buff_capoeira_onmove"])
    );
    assert_eq!(now["tactics_menu"]["index"], 2);
    let expired = crt.replay(&["--load", SAVE, "--replay", "....", "--save", SAVE]);
    assert_eq!(expired["tactics"]["selected_technique"], technique);
    assert!(expired["tactics"]["technique"].is_null());
    assert_eq!(
        expired["tactics"]["technique_requirements"][0]["ready"],
        false
    );
    let refreshed = crt.replay(&["--load", SAVE, "--replay", "w@t"]);
    assert_eq!(refreshed["tactics"]["technique"], technique);
    assert_eq!(
        refreshed["tactics"]["technique_requirements"][0]["ready"],
        true
    );
    assert_eq!(
        refreshed,
        crt.replay(&[&start[..], &["w;21e@m.@s2.s@t3....w@t"]].concat())
    );
}

/// Resume at the automatic row, fight the valley zombie, and compare its
/// rolls, damage, statuses and move cost with an uninterrupted campaign.
#[test]
fn automatic_techniques_resume_in_the_middle_of_the_valley_fight() {
    let crt = Sandbox::new("");
    let start = [
        "--campaign",
        "--freeform",
        "--skill",
        "unarmed:5",
        "--shelter-item",
        "manual_capoeira",
        "--replay",
    ];
    let menu = crt.replay(&[&start[..], &["w;21e@m.@s2.s@tk", "--save", SAVE]].concat());
    assert_eq!(menu["tactics"]["automatic_techniques"], false);
    assert_eq!(menu["tactics"]["miss_recovery"], "tec_capoeira_feint");
    let first = crt.replay(&["--load", SAVE, "--replay", ".g>>", "--save", SAVE]);
    assert_eq!(first["tactics"]["automatic_techniques"], true);
    assert!(first["tactics"]["selected_technique"].is_null());
    let attack = &first["combat_report"]["attacks"][0];
    assert!(
        attack["technique"]
            .as_str()
            .is_some_and(|s| s.starts_with("tec_capoeira_")),
        "{attack}"
    );
    let resumed = crt.replay(&["--load", SAVE, "--replay", ">"]);
    assert_eq!(
        resumed,
        crt.replay(&[&start[..], &["w;21e@m.@s2.s@tk.g>>>"]].concat())
    );
    let basic = crt.replay(&["--load", SAVE, "--replay", "@t1."]);
    assert_eq!(basic["tactics"]["automatic_techniques"], false);
    assert_eq!(first["elapsed_moves"], basic["elapsed_moves"]);
}

/// Resume the built-in stance with the selected weapon attack still saved.
/// Leaving the stance must immediately restore quarterstaff techniques and damage.
#[test]
fn martial_stance_preserves_the_selected_staff_attack_after_restart() {
    let crt = Sandbox::new("");
    let initial = [
        "--campaign",
        "--seed",
        "42",
        "--shelter-item",
        "q_staff",
        "--replay",
    ];
    let first = crt.replay(&[&initial[..], &["w;12e@w2."]].concat());
    let staff = &first["equipment"]["weapon_attacks"]["selected"];
    assert!(staff.is_string());
    let styles = first["tactics"]["styles"].as_array().unwrap();
    let row = styles.iter().position(|s| s == "style_kicks").unwrap() + 2;
    let commands = format!("w;12e@w2.@s{row}.@w");
    let saved = crt.replay(&[&initial[..], &[&commands, "--save", SAVE]].concat());
    assert_eq!(saved["equipment"]["weapon"], "q_staff");
    assert_eq!(saved["equipment"]["weapon_attacks"]["selected"], *staff);
    assert_eq!(
        saved["tactics"]["martial_conditions"]["force_unarmed"],
        true
    );
    assert_eq!(
        saved["tactics"]["martial_conditions"]["natural_attack_hands"],
        2
    );
    assert_eq!(saved["tactics"]["weapon_techniques"], json!([]));
    assert_ne!(
        saved["equipment"]["attack_damage"],
        first["equipment"]["attack_damage"]
    );
    assert_eq!(saved, crt.replay(&["--load", SAVE, "--replay", ""]));
    let end = crt.replay(&["--load", SAVE, "--replay", "s1.", "--save", SAVE]);
    assert_eq!(end["equipment"], first["equipment"]);
    assert_eq!(
        end["tactics"]["weapon_techniques"],
        first["tactics"]["weapon_techniques"]
    );
    assert_eq!(end["elapsed_moves"], first["elapsed_moves"]);
}

/// Confirm a saved Taekwondo choice after deleting the imported source.
/// The selected knife stays equipped and no debug technique is listed.
#[test]
fn technique_checks_preserve_a_snatch_with_a_knife_equipped() {
    let crt = Sandbox::new("");
    let file = "fighter.sav";
    let raw = json!({"turn":43200,"player":{
        "name":"Fighter","stamina":8000,"abs_pos":[2,2,0],"str_max":10,"dex_max":10,"int_max":8,"per_max":8,
        "skills":{"unarmed":5,"melee":6},"weapon":{"typeid":"knife_combat"},
        "martial_arts_data":{"ma_styles":["style_taekwondo"],"style_selected":"style_taekwondo"}
    }});
    fs::write(crt.dir.join(file), format!("# version 30\n{raw}")).unwrap();
    let args = ["--import-bn", file, "--seed", "42", "--replay"];
    let menu = crt.replay(&[&args[..], &["@t2", "--save", SAVE]].concat());
    fs::remove_file(crt.dir.join(file)).unwrap();
    let snatch = "tec_taekwondo_disarm";
    let tactics = &menu["tactics"];
    assert_eq!(tactics["techniques"][0], snatch);
    assert!(tactics["character_techniques"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t == snatch));
    assert_eq!(tactics["selection_rules"][0]["armed_target"], true);
    assert_eq!(tactics["selection_rules"][0]["unarmed_strike"], true);
    assert!(!tactics.to_string().contains("debug"));
    assert_eq!(menu, crt.replay(&["--load", SAVE, "--replay", ""]));
    let confirmed = crt.replay(&["--load", SAVE, "--replay", ".", "--save", SAVE]);
    assert_eq!(confirmed["tactics"]["technique"], snatch);
    assert_eq!(confirmed["equipment"]["weapon"], "knife_combat");
    assert_eq!(confirmed["elapsed_moves"], menu["elapsed_moves"]);
    assert_eq!(confirmed, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// Resume a burst already aimed before shutdown. The selected gun, cursor,
/// remaining rounds and every projectile roll must match continuous play.
#[test]
fn burst_fire_resumes_an_aimed_rifle_and_the_last_report() {
    let crt = Sandbox::new("");
    let start = [
        "--campaign",
        "--seed",
        "42",
        "--ranged-kit",
        "m4a1",
        "--replay",
    ];
    let before = crt.replay(&[&start[..], &[":*dm+", "--save", SAVE]].concat());
    let gun = &before["equipment"]["ranged"];
    assert_eq!(gun["mode"], "AUTO");
    assert_eq!(gun["modes"], json!({"DEFAULT":1,"AUTO":4}));
    assert_eq!(gun["shots_ready"], 4);
    let fired = crt.replay(&["--load", SAVE, "--replay", ".", "--save", SAVE]);
    let burst = &fired["ranged_report"]["burst"];
    assert_eq!(burst["mode"], "AUTO");
    assert_eq!(burst["requested"], 4);
    assert_eq!(burst["fired"], 4);
    assert_eq!(
        fired["equipment"]["ranged"]["rounds"],
        gun["rounds"].as_u64().unwrap() - 4
    );
    assert_eq!(fired, crt.replay(&[&start[..], &[":*dm+."]].concat()));
    assert_eq!(fired, crt.replay(&["--load", SAVE, "--replay", ""]));
}
