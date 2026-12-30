use super::*;
use serde_json::json;
use std::fs;

fn hunt(marker: Option<[i32; 3]>, slain: bool) -> Session<'static> {
    let (data, _) = populated_catalog();
    let dir = std::env::temp_dir().join(format!(
        "crt-horde-{}-{slain}-{}",
        marker.is_some(),
        std::process::id()
    ));
    let maps = dir.join("maps/-1.-1.0");
    fs::create_dir_all(&maps).unwrap();
    let mut source = json!({"turn":43200,"player":{"id":1,"name":"Explorer","abs_pos":[-14,-13,0],
        "str_max":12,"dex_max":12,"int_max":8,"per_max":8,"stamina":8000,
        "skills":{"melee":6,"unarmed":6},"active_missions":[7]}});
    if !slain {
        let name = if marker.is_some() {
            "Demonic Soul"
        } else {
            "Marked one with an exceptionally long imported name and wide characters 追跡者"
        };
        source["active_monsters"] = json!([{"typeid":"mon_zombie_master","pos_abs":[-13,-13,0],
            "hp":1,"speed":1,"mission_id":7,"unique_name":name}]);
    }
    let region = json!({"layers":vec![json!([["field",32398],["forest",1],["field",1]]);21],
        "npcs":[{"name":"Guide","id":2,"abs_pos":[-15,-13,0],"my_fac":"no_faction",
        "myclass":"NC_DOCTOR","attitude":1,"str_max":9,"inv":[],
        "chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR","missions_assigned":[7]},
        "body":{"torso":{"hp_cur":43,"hp_max":87}}}]});
    let master = json!({"next_mission_id":51,"active_missions":[{"uid":7,
        "type_id":"MISSION_KILL_HORDE_MASTER","npc_id":2,"player_id":1,"status":"in_progress",
        "deadline":0,"target":marker,"step":u8::from(slain)}]});
    for (file, value) in [
        ("guide.sav", source),
        ("o.-1.-1", region),
        ("master.gsav", master),
    ] {
        fs::write(dir.join(file), format!("# version 30\n{value}")).unwrap();
    }
    for tile in [-2, -1] {
        let map = json!([{"coordinates":[tile*2,-2,0],"version":30,"terrain":[["t_floor",144]]}]);
        fs::write(maps.join(format!("{tile}.-1.0.map")), map.to_string()).unwrap();
    }
    let save = crt_core::BnSave::load_world(&dir.join("guide.sav"), data);
    fs::remove_dir_all(dir).unwrap();
    imported_campaign(save.unwrap(), Start::default())
}

/// The named leader has left the forest. Keep the original signed marker
/// until a normal attack kills it, then show the hand-in on both screens.
#[test]
fn forest_marker_tracks_the_assignment_and_clears_on_a_real_kill() {
    let mut s = hunt(Some([-2, -1, 0]), false);
    s.replay("m").unwrap();
    shows(
        &s,
        &[
            ("*forest", "*forest"),
            ("@field", "@field"),
            ("@ OMT (-1,-1)", "@ OMT (-1,-1)"),
            ("숲 OMT (-2,-1) Z+0", "Forest OMT (-2,-1) Z+0"),
            ("Demonic Soul 처치 0/1", "Kill Demonic Soul 0/1"),
        ],
    );
    s.replay("m\"m").unwrap();
    shows(
        &s,
        &[
            ("숲 OMT (-2,-1) Z+0", "Forest OMT (-2,-1) Z+0"),
            ("Demonic Soul 처치 0/1", "Kill Demonic Soul 0/1"),
        ],
    );
    let info = s.community_info();
    assert_eq!(info["horde_target"], json!([-2, -1, 0]));
    assert_eq!(info["horde_name"], "Demonic Soul");
    assert_eq!(
        info["native_objective"]["hunt"],
        json!({"slain":0,"total":1})
    );
    s.replay("\"").unwrap();
    super::native_animals::strike(&mut s, "horde_target");
    s.replay("\"m").unwrap();
    assert_eq!(s.community_info()["native_objective"], "ready");
    assert!(s.community_info().get("horde_target").is_none());
    shows(&s, &[("보고 가능", "Report ready")]);
    s.replay("\"m").unwrap();
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("보고 가능", "Report ready")),
            "{screen}"
        );
        assert!(
            !screen.contains("*forest") && !screen.contains("OMT"),
            "{screen}"
        );
    });
}

/// Without the original marker a target beside the player must not
/// become a location hint. The visible name and kill count remain usable.
#[test]
fn a_missing_forest_is_not_inferred_from_the_moving_leader() {
    let mut s = hunt(None, false);
    s.replay("\"m").unwrap();
    assert!(s.community_info().get("horde_target").is_none());
    for keys in ["", "\"m"] {
        s.replay(keys).unwrap();
        screens(&s, |lang, screen| {
            assert!(
                screen.contains(lang.text("Marked one", "Kill Marked one"))
                    && screen.contains(lang.text(" 처치 0/1", " 0/1")),
                "{screen}"
            );
            assert!(
                !screen.contains("OMT") && !screen.contains("*forest") && !screen.contains("@*"),
                "{screen}"
            );
        });
    }
}

/// BN points a finished assignment back at the giver. Show its report
/// prompt without putting the old horde at that unrelated position.
#[test]
fn original_step_one_returns_to_the_giver_without_a_forest_marker() {
    let mut s = hunt(Some([-1, -1, 0]), true);
    s.replay("\"m").unwrap();
    assert_eq!(s.community_info()["native_objective"], "ready");
    assert!(s.community_info().get("horde_target").is_none());
    s.replay("\"m").unwrap();
    shows(&s, &[("보고 가능", "Report ready")]);
    s.replay("m\"c.m").unwrap();
    screens(&s, |lang, screen| {
        assert!(
            !screen.contains(lang.text("보고 가능", "Report ready")),
            "{screen}"
        )
    });
}
