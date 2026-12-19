//! Singular pack hunts in BN share a mission id across several creatures.
use super::*;

fn wolves(crt: &Sandbox) {
    let dir = crt.dir.join("forest");
    fs::create_dir_all(dir.join("maps/3.3.0")).unwrap();
    let wolf =
        |x| json!({"typeid":"mon_wolf","hp":1,"speed":1,"pos_abs":[x,2405,0],"mission_id":7});
    let player = json!({"turn":43200,"player":{
        "id":1,"name":"Hunter","abs_pos":[2405,2405,0],"active_mission":7,"active_missions":[7],
        "str_max":12,"dex_max":12,"int_max":8,"per_max":8,"stamina":8000,
        "skills":{"melee":6,"unarmed":6},"worn":[{"typeid":"backpack"}]
    },"active_monsters":[wolf(2406),wolf(2408)]});
    let mut region = json!({"layers":vec![json!([["field",32400]]);21],
        "npcs":[{"id":2,"name":"Keeper","abs_pos":[2404,2405,0],"attitude":1,
            "my_fac":"no_faction","myclass":"NC_SCAVENGER","str_max":9,"inv":[],
            "chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR","missions_assigned":[7],"mission_selected":7},
            "body":{"torso":{"hp_cur":82,"hp_max":82}}}]});
    region["layers"][10] = json!([["field", 18100], ["forest_thick", 1], ["field", 14299]]);
    let jobs = json!({"next_mission_id":8,"active_missions":[{
        "uid":7,"type_id":"MISSION_ISHERWOOD_JESSE_1","npc_id":2,"player_id":1,
        "status":"in_progress","value":50000,"target":[100,100,0],
        "deadline":0,"step":0,"follow_up":"MISSION_ISHERWOOD_JESSE_2"
    }]});
    for (name, value) in [
        ("test.sav", player),
        ("o.0.0", region),
        ("master.gsav", jobs),
    ] {
        fs::write(dir.join(name), format!("# version 30\n{value}")).unwrap();
    }
    let floor = json!([{"coordinates":[200,200,0],"version":30,"terrain":[["t_floor",144]]}]);
    fs::write(dir.join("maps/3.3.0/100.100.0.map"), floor.to_string()).unwrap();
}

/// Stop before reporting the first tagged kill, remove the BN world and
/// verify the second wolf survives with exactly one saddle and a fresh offer.
#[test]
fn one_pack_member_completes_the_hunt_after_a_restart() {
    let crt = Sandbox::new("");
    wolves(&crt);
    let import = [
        "--import-bn-world",
        "forest/test.sav",
        "--seed",
        "317",
        "--replay",
    ];
    let ready = crt.replay(&[&import[..], &["d\"m", "--save", SAVE]].concat());
    assert_eq!(ready["kills"], 1);
    assert_eq!(ready["community"]["native_objective"], "ready");
    assert_eq!(ready["monsters"].as_array().unwrap().len(), 1);
    assert_eq!(ready["monsters"][0]["id"], "mon_wolf");
    let direct = crt.replay(&[&import[..], &["d\"mc.\"n", "--save", "direct"]].concat());
    fs::remove_dir_all(crt.dir.join("forest")).unwrap();
    let end = crt.replay(&["--load", SAVE, "--replay", "c.\"n", "--save", SAVE]);
    let follow = &end["community"]["quest"];
    assert_eq!(follow["id"], "MISSION_ISHERWOOD_JESSE_2");
    assert_eq!(follow["status"], "offered");
    assert_eq!(follow["native_uid"], 8);
    assert_eq!(follow["followup_of"], 7);
    assert_eq!(end["monsters"].as_array().unwrap().len(), 1);
    assert_eq!(
        end["item_instances"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["id"] == "horse_tack")
            .count(),
        1
    );
    assert_eq!(end, direct);
    assert_eq!(
        fs::read(crt.dir.join(SAVE)).unwrap(),
        fs::read(crt.dir.join("direct")).unwrap()
    );
    assert_eq!(end, crt.replay(&["--load", SAVE, "--replay", ""]));
}
