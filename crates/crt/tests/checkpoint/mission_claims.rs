//! Exercise mission dialogue in separate processes with the original BN
//! files removed at the confirmation prompt.
use super::*;

const HUNT: &str = "MISSION_KILL_100_Z";
const SOURCE: &str = "hunt/player.sav";

fn hunt(crt: &Sandbox, kills: u32, anger: i32, aggression: i32) {
    let dir = crt.dir.join("hunt");
    fs::create_dir_all(dir.join("maps/3.3.0")).unwrap();
    let player = json!({"turn":43200,"kill_tracker":{"kills":{"mon_zombie":kills}},
        "player":{"id":1,"name":"Scout","abs_pos":[2404,2400,0],
            "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,
            "skills":{"speech":2},"active_mission":7,"active_missions":[7]}});
    let region = json!({"layers":vec![json!([["field",32400]]);21],
        "npcs":[{"id":2,"abs_pos":[2403,2400,0],"name":"Neighbor","my_fac":"no_faction",
            "myclass":"NC_SCAVENGER","attitude":1,"str_max":9,"int_max":8,"per_max":8,
            "skills":{"speech":2},"op_of_u":{"trust":5,"value":0,"anger":anger,"fear":2,"owed":97},
            "personality":{"aggression":aggression,"bravery":0,"altruism":0,"collector":0},
            "chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR","missions_assigned":[7],"mission_selected":7},
            "inv":[],"body":{"torso":{"hp_cur":83,"hp_max":87}}}]});
    let master = json!({"next_mission_id":8,"active_missions":[{
        "uid":7,"type_id":HUNT,"npc_id":2,"player_id":1,"status":"in_progress","value":250000,
        "monster_species":"ZOMBIE","monster_kill_goal":100,"kill_count_to_reach":116,
        "deadline":0,"target":[109,103,0],"step":0,"follow_up":"MISSION_RECRUIT_TRACKER"}]});
    for (file, doc) in [
        ("player.sav", player),
        ("o.0.0", region),
        ("master.gsav", master),
    ] {
        fs::write(dir.join(file), format!("# version 30\n{doc}")).unwrap();
    }
    let map = json!([{"coordinates":[200,200,0],"version":30,"terrain":[["t_floor",144]]}]);
    fs::write(dir.join("maps/3.3.0/100.100.0.map"), map.to_string()).unwrap();
}

/// BN counts 16 kills before this job. Save one short, cancel once and
/// confirm in another process. Neither branch may manufacture kill 100.
#[test]
fn imported_hunt_replays_the_same_trial_without_its_sources() {
    for (seed, success, practice) in [("1", true, 5), ("42", false, 7)] {
        let crt = Sandbox::new("");
        hunt(&crt, 115, 14, 2);
        let start = ["--import-bn-world", SOURCE, "--seed", seed, "--replay"];
        let preview = crt.replay(&[&start[..], &["\"m!", "--save", SAVE]].concat());
        let menu = &preview["community"];
        assert_eq!(menu["claim_chance"], 50);
        assert_eq!(menu["quest"]["kills"], 99);
        assert_eq!(menu["quest"]["native_uid"], 7);
        assert_eq!(preview["elapsed_moves"], 0);
        let direct = crt.replay(&[&start[..], &["\"!.\"l", "--save", "direct.json"]].concat());
        fs::remove_dir_all(crt.dir.join("hunt")).unwrap();
        assert_eq!(preview, crt.replay(&["--load", SAVE, "--replay", ""]));
        let cancelled = crt.replay(&["--load", SAVE, "--replay", "m", "--save", SAVE]);
        assert_eq!(cancelled["community"]["input"], "mission");
        assert_eq!(cancelled["elapsed_moves"], 0);
        assert_eq!(cancelled["training"], preview["training"]);
        crt.reject(&["--load", SAVE, "--replay", "c.", "--save", SAVE]);
        let result = crt.replay(&["--load", SAVE, "--replay", "!.\"l", "--save", SAVE]);
        assert_eq!(result, direct);
        assert_eq!(
            fs::read(crt.dir.join(SAVE)).unwrap(),
            fs::read(crt.dir.join("direct.json")).unwrap()
        );
        let report = &result["community_report"];
        assert_eq!(report["input"], "claim_victory");
        assert_eq!(
            report["claim"],
            json!({"mission":HUNT,"at":0,"chance":50,"success":success,"practice":practice})
        );
        assert_eq!(report["received"], 0);
        assert_eq!(
            report["completed"],
            if success { json!(HUNT) } else { Value::Null }
        );
        assert_eq!(result["elapsed_moves"], 100);
        assert_eq!(result["training"]["practice"]["speech"], practice);
        let reply = &result["community"]["dialogue"];
        assert_eq!(reply["mission"], HUNT);
        assert_eq!(
            reply["topic"],
            if success { "success" } else { "success_lie" }
        );
        let npc = &result["npcs"][0];
        assert_eq!(npc["hostile"], false);
        assert_eq!(npc["credit"], if success { 250097 } else { 97 });
        assert_eq!(npc["quest"]["kills"], 99);
        assert_eq!(
            result["bn_import"]["missions"]["source_kills"]["mon_zombie"],
            115
        );
        if !success {
            let opinion = &result["mission_opinions"]["1"];
            assert_eq!(opinion["trust"], -5);
            assert_eq!(opinion["value"], -1);
            assert_eq!(opinion["anger"], 5);
            assert_eq!(npc["quest"]["status"], "active");
        }
        let before = fs::read(crt.dir.join(SAVE)).unwrap();
        for retry in ["m!.", "mc.", "mx."] {
            crt.reject(&["--load", SAVE, "--replay", retry, "--save", SAVE]);
        }
        assert_eq!(before, fs::read(crt.dir.join(SAVE)).unwrap());
        assert_eq!(result, crt.replay(&["--load", SAVE, "--replay", ""]));
    }
}

/// Crossing the anger threshold ends dialogue. With one less aggression
/// point the same roll must leave the giver available for a conversation.
#[test]
fn an_exposed_claim_can_end_dialogue_on_the_hostility_boundary() {
    for aggression in [1, 2] {
        let crt = Sandbox::new("");
        hunt(&crt, 115, 15, aggression);
        let ready = crt.replay(&[
            "--import-bn-world",
            SOURCE,
            "--seed",
            "42",
            "--replay",
            "\"!",
            "--save",
            SAVE,
        ]);
        assert_eq!(ready["community"]["claim_chance"], 50);
        fs::remove_dir_all(crt.dir.join("hunt")).unwrap();
        let after = crt.replay(&["--load", SAVE, "--replay", ".", "--save", SAVE]);
        assert_eq!(after["npcs"][0]["hostile"], aggression == 2);
        assert_eq!(after["community_report"]["claim"]["success"], false);
        assert_eq!(after, crt.replay(&["--load", SAVE, "--replay", ""]));
    }
}

/// A completed job uses the normal hand-in and pays once even if the
/// player attempts a false report first.
#[test]
fn an_imported_full_counter_cannot_trigger_a_lie() {
    let crt = Sandbox::new("");
    hunt(&crt, 116, 0, 0);
    let ready = crt.replay(&[
        "--import-bn-world",
        SOURCE,
        "--seed",
        "42",
        "--replay",
        "\"m",
        "--save",
        SAVE,
    ]);
    assert_eq!(ready["community"]["quest"]["kills"], 100);
    assert!(ready["community"].get("claim_chance").is_none());
    crt.reject(&["--load", SAVE, "--replay", "!.", "--save", SAVE]);
    let paid = crt.replay(&["--load", SAVE, "--replay", "c.", "--save", SAVE]);
    assert_eq!(paid["npcs"][0]["credit"], 250097);
    assert_eq!(paid["community_report"]["input"], "complete");
    assert!(paid["community_report"].get("claim").is_none());
    assert_eq!(paid, crt.replay(&["--load", SAVE, "--replay", ""]));
}
