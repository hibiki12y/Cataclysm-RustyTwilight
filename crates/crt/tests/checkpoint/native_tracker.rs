//! Recruiting the assigned gunslinger and paying for the badge are two
//! independent missions. Exercise both through the command-line client.
use super::*;

fn cabin(crt: &Sandbox) {
    let dir = crt.dir.join("cabin");
    fs::create_dir_all(dir.join("maps/3.3.0")).unwrap();
    let player = json!({"turn":43200,"player":{
        "id":1,"name":"Explorer","abs_pos":[2410,2411,0],"followers":[2],
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,
        "worn":[{"typeid":"jacket_leather"}],"inv":[{"typeid":"badge_deputy"}]
    }});
    let mut region = json!({"layers":vec![json!([["field",32400]]);21],
        "npcs":[{"id":2,"name":"Hunter","abs_pos":[2409,2411,0],"attitude":3,
            "my_fac":"your_followers","myclass":"NC_SCAVENGER","str_max":9,"inv":[],
            "chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR","missions":[3],"mission_selected":3},
            "body":{"torso":{"hp_cur":82,"hp_max":82}}}]});
    region["layers"][10] = json!([["field", 18100], ["cabin_north", 1], ["field", 14299]]);
    let master = json!({"next_mission_id":4,"active_missions":[{
        "uid":3,"type_id":"MISSION_RECRUIT_TRACKER","npc_id":2,"player_id":-1,
        "status":"yet_to_start","value":70000,"target":([i32::MIN;3]),
        "target_npc_id":-1,"deadline":0,"follow_up":"MISSION_KILL_HORDE_MASTER"
    }]});
    for (file, value) in [
        ("test.sav", player),
        ("o.0.0", region),
        ("master.gsav", master),
    ] {
        fs::write(dir.join(file), format!("# version 30\n{value}")).unwrap();
    }
    let map = json!([{"version":30,"coordinates":[200,200,0],"terrain":[["t_floor",144]]}]);
    fs::write(dir.join("maps/3.3.0/100.100.0.map"), map.to_string()).unwrap();
}

/// Save with the cabin marked, then remove the input world. Joining must
/// enable the first report without consuming the badge or duplicating the NPC.
#[test]
fn cabin_recruit_and_badge_have_separate_reports_after_restart() {
    let crt = Sandbox::new("");
    cabin(&crt);
    let start = [
        "--import-bn-world",
        "cabin/test.sav",
        "--seed",
        "317",
        "--replay",
    ];
    let search = crt.replay(&[&start[..], &["\"a.\"m", "--save", SAVE]].concat());
    let tracker = &search["npcs"][1];
    assert_eq!(search["community"]["tracker_target"], json!([100, 100, 0]));
    assert_eq!(search["community"]["quest"]["native_uid"], 3);
    assert_eq!(tracker["template"], "tracker_gunslinger");
    assert_eq!(tracker["position"], json!({"x":59,"y":59}));
    assert_eq!(tracker["duty"], "guard");
    assert_eq!(tracker["quest"]["native_uid"], 4);
    assert_eq!(tracker["quest"]["status"], "offered");
    let join = "\"\"]a.\"m";
    let report = "c.\"]c.\"n";
    let direct = crt.replay(
        &[
            &start[..],
            &[&format!("\"a.\"m{join}{report}"), "--save", "direct"],
        ]
        .concat(),
    );
    fs::remove_dir_all(crt.dir.join("cabin")).unwrap();
    assert_eq!(search, crt.replay(&["--load", SAVE, "--replay", ""]));
    let before = fs::read(crt.dir.join(SAVE)).unwrap();
    crt.reject(&["--load", SAVE, "--replay", "c.", "--save", SAVE]);
    assert_eq!(before, fs::read(crt.dir.join(SAVE)).unwrap());
    let recruited = crt.replay(&["--load", SAVE, "--replay", join, "--save", SAVE]);
    assert_eq!(recruited["community"]["native_objective"], "ready");
    assert!(recruited["community"].get("tracker_target").is_none());
    assert_eq!(recruited["inventory"]["badge_deputy"], 1);
    assert_eq!(recruited["npcs"][1]["duty"], "follow");
    assert_eq!(recruited["npcs"][1]["quest"]["status"], "active");
    let end = crt.replay(&["--load", SAVE, "--replay", report, "--save", SAVE]);
    assert_eq!(end["elapsed_moves"], 400);
    let npcs = end["npcs"].as_array().unwrap();
    assert_eq!(npcs.len(), 2);
    for npc in npcs {
        assert_eq!(npc["credit"], 0);
        assert_eq!(npc["duty"], "follow");
        assert_eq!(npc["quest"]["status"], "completed");
    }
    assert!(end["inventory"].get("badge_deputy").is_none());
    let offer = &end["community"]["quest"];
    assert_eq!(offer["id"], "MISSION_KILL_HORDE_MASTER");
    assert_eq!(offer["status"], "offered");
    assert_eq!(offer["followup_of"], 3);
    assert_eq!(offer["native_uid"], 5);
    assert_eq!(end, direct);
    assert_eq!(
        fs::read(crt.dir.join(SAVE)).unwrap(),
        fs::read(crt.dir.join("direct")).unwrap()
    );
    assert_eq!(end, crt.replay(&["--load", SAVE, "--replay", ""]));
}
