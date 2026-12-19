//! The name in a native hunt is a description. Only the mission UID and
//! original actor identify the creature whose death advances the job.
use super::*;

fn masters(crt: &Sandbox) {
    let dir = crt.dir.join("forest");
    fs::create_dir_all(dir.join("maps/3.3.0")).unwrap();
    let master = |uid, at: [i32; 3]| {
        json!({
            "typeid":"mon_zombie_master","unique_name":"Demonic Soul",
            "hp":1,"speed":1,"pos_abs":at,"mission_id":uid
        })
    };
    let player = json!({"turn":43200,"player":{
        "id":1,"name":"Scout","abs_pos":[2405,2405,0],"active_mission":7,"active_missions":[7],
        "str_max":12,"dex_max":12,"int_max":8,"per_max":8,"stamina":8000,
        "skills":{"melee":6,"unarmed":6}
    },"active_monsters":[master(-1,[2406,2405,0]),master(7,[2405,2406,0])]});
    let mut region = json!({"layers":vec![json!([["field",32400]]);21],
        "npcs":[{"id":2,"name":"Hunter","abs_pos":[2404,2405,0],"attitude":3,
            "my_fac":"your_followers","myclass":"NC_SCAVENGER","str_max":9,"inv":[],
            "chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR","missions_assigned":[7],"mission_selected":7},
            "body":{"torso":{"hp_cur":82,"hp_max":82}}}]});
    region["layers"][10] = json!([["field", 18100], ["forest", 1], ["field", 14299]]);
    let jobs = json!({"next_mission_id":8,"active_missions":[{
        "uid":7,"type_id":"MISSION_KILL_HORDE_MASTER","npc_id":2,"player_id":1,
        "status":"in_progress","value":250000,"target":[100,100,0],
        "deadline":0,"step":0,"follow_up":"MISSION_NULL"
    }]});
    for (name, row) in [
        ("test.sav", player),
        ("o.0.0", region),
        ("master.gsav", jobs),
    ] {
        fs::write(dir.join(name), format!("# version 30\n{row}")).unwrap();
    }
    let tile = json!([{"coordinates":[200,200,0],"version":30,"terrain":[["t_floor",144]]}]);
    fs::write(dir.join("maps/3.3.0/100.100.0.map"), tile.to_string()).unwrap();
}

/// Kill the same-named decoy, fail an early report, then attack the real
/// target. The two processes must agree on both the report and checkpoint.
#[test]
fn only_the_tagged_master_unlocks_the_report_after_restarting() {
    let crt = Sandbox::new("");
    masters(&crt);
    let import = [
        "--import-bn-world",
        "forest/test.sav",
        "--seed",
        "317",
        "--replay",
    ];
    let state = crt.replay(&[&import[..], &["d\"m", "--save", SAVE]].concat());
    assert_eq!(state["kills"], 1);
    assert_eq!(state["community"]["horde_name"], "Demonic Soul");
    assert_eq!(state["community"]["horde_target"], json!([100, 100, 0]));
    assert_eq!(
        state["community"]["native_objective"],
        json!({"hunt":{"slain":0,"total":1}})
    );
    let (actor, rest) = state["monsters"].as_array().unwrap().split_first().unwrap();
    assert!(rest.is_empty());
    assert_eq!(actor["position"], json!([53, 54]));
    assert_eq!(actor["name"], "Demonic Soul");
    let direct = crt.replay(&[&import[..], &["d\"m\"s\"mc.", "--save", "direct"]].concat());
    fs::remove_dir_all(crt.dir.join("forest")).unwrap();
    let unchanged = fs::read(crt.dir.join(SAVE)).unwrap();
    crt.reject(&["--load", SAVE, "--replay", "c.", "--save", SAVE]);
    assert_eq!(fs::read(crt.dir.join(SAVE)).unwrap(), unchanged);
    let ready = crt.replay(&["--load", SAVE, "--replay", "\"s\"m", "--save", SAVE]);
    assert_eq!(ready["kills"], 2);
    assert_eq!(ready["monsters"], json!([]));
    assert_eq!(ready["community"]["native_objective"], "ready");
    assert!(ready["community"].get("horde_target").is_none());
    let end = crt.replay(&["--load", SAVE, "--replay", "c.", "--save", SAVE]);
    assert_eq!(end["npcs"][0]["quest"]["status"], "completed");
    assert_eq!(end["npcs"][0]["credit"], 0);
    assert_eq!(
        end["community_report"]["completed"],
        "MISSION_KILL_HORDE_MASTER"
    );
    assert_eq!(end, direct);
    assert_eq!(
        fs::read(crt.dir.join(SAVE)).unwrap(),
        fs::read(crt.dir.join("direct")).unwrap()
    );
    assert_eq!(end, crt.replay(&["--load", SAVE, "--replay", ""]));
}
