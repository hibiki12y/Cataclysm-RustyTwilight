use super::*;
use serde_json::json;
use std::fs;

/// Enter the live mission list and switch slots with N. The selected
/// follow-up must show its own ID, status and readiness at both sizes.
#[test]
fn native_followups_show_the_selected_job_and_its_real_item() {
    let (data, maps) = populated_catalog();
    let dir = std::env::temp_dir().join(format!("crt-followups-{}", std::process::id()));
    fs::create_dir_all(dir.join("maps/-1.-1.0")).unwrap();
    let source = json!({"turn":43200,"player":{"id":1,"name":"Explorer","abs_pos":[-7,-7,0],
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,"active_missions":[7],
        "worn":[{"typeid":"jacket_leather"}],
        "inv":[{"typeid":"usb_drive","contents":{"items":[{"typeid":"software_medical","mission_id":7},
            {"typeid":"software_blood_data"}]}}]}});
    let region = json!({"layers":vec![json!([["field",32400]]);21],
        "npcs":[{"name":"Doctor","id":2,"abs_pos":[-8,-7,0],"my_fac":"no_faction","myclass":"NC_DOCTOR",
        "attitude":1,"str_max":9,"chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR","missions_assigned":[7]},
        "inv":[],"body":{"torso":{"hp_cur":43,"hp_max":87}}}]});
    let master = json!({"next_mission_id":51,"active_missions":[{"uid":7,
        "type_id":"MISSION_GET_SOFTWARE","item_id":"software_medical","npc_id":2,
        "player_id":1,"status":"in_progress","deadline":0,"target":[-1,-1,0],
        "follow_up":"MISSION_GET_ZOMBIE_BLOOD_ANAL"}]});
    for (file, value) in [
        ("doc.sav", source),
        ("o.-1.-1", region),
        ("master.gsav", master),
    ] {
        fs::write(dir.join(file), format!("# version 30\n{value}")).unwrap();
    }
    let map = json!([{"coordinates":[-1,-1,0],"version":30,"terrain":[["t_floor",144]]}]);
    fs::write(dir.join("maps/-1.-1.0/-1.-1.0.map"), map.to_string()).unwrap();
    let save = crt_core::BnSave::load_world(&dir.join("doc.sav"), data);
    fs::remove_dir_all(dir).unwrap();
    let save = save.unwrap();
    let mut mission = Start {
        campaign: true,
        seed: Some(42),
        bn_import: Some(&save),
        ..Default::default()
    }
    .prepare(data, Some(maps))
    .unwrap();
    let setup = crate::compat::Options::default()
        .setup(data, None, Some(save))
        .unwrap();
    crate::compat::activate(&mut mission, data, setup, &[]).unwrap();
    mission.activate_start().unwrap();
    let mut s = Session::new(mission);
    s.replay("\"c.\"n").unwrap();
    screens(&s, |lang, screen| {
        for label in [
            lang.text("후속 의뢰 #51", "Follow-up #51"),
            lang.text("제안", "Offered"),
            "software_blood_data",
        ] {
            assert!(screen.contains(label), "{label}\n{screen}");
        }
    });
    s.replay("a.\"n").unwrap();
    screens(&s, |lang, screen| {
        assert!(screen.contains(lang.text("진행 중", "Active")), "{screen}");
        assert!(
            screen.contains(lang.text("보고 가능", "Report ready")),
            "{screen}"
        );
    });
}
