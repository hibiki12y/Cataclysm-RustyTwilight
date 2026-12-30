use super::*;
use serde_json::json;
use std::fs;

fn recruitment(close: bool) -> Session<'static> {
    let (data, _) = populated_catalog();
    let dir = std::env::temp_dir().join(format!("crt-tracker-{close}-{}", std::process::id()));
    let maps = dir.join("maps/-1.-1.0");
    fs::create_dir_all(&maps).unwrap();
    let x = if close { -14 } else { -38 };
    // The far tracker must be out of sight. At noon the survivor sees 60
    // squares, as in Bright Nights, and at midnight with a new moon only four.
    let turn = if close { 43200 } else { 0 };
    let source = json!({"turn":turn,"player":{"id":1,"name":"Explorer","abs_pos":[x,-13,0],
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000}});
    let region = json!({"layers":vec![json!([["field",32399],["cabin",1]]);21],
        "npcs":[{"name":"Guide","id":2,"abs_pos":[x-1,-13,0],"my_fac":"no_faction",
        "myclass":"NC_DOCTOR","attitude":1,"str_max":9,"inv":[],
        "chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR","missions":[7]},
        "body":{"torso":{"hp_cur":43,"hp_max":87}}}]});
    let master = json!({"next_mission_id":51,"active_missions":[{"uid":7,
        "type_id":"MISSION_RECRUIT_TRACKER","npc_id":2,"player_id":-1,"status":"yet_to_start",
        "deadline":0,"target_npc_id":-1,"follow_up":"MISSION_KILL_HORDE_MASTER"}]});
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

/// A saved cabin is a destination only after acceptance. The far side
/// of the missing submap must reveal neither the recruit nor the badge.
#[test]
fn cabin_marker_waits_for_acceptance_and_hides_unseen_tracker() {
    let mut s = recruitment(false);
    s.replay("m").unwrap();
    screens(&s, |_, screen| {
        assert!(
            !screen.contains("*cabin") && !screen.contains("OMT"),
            "{screen}"
        )
    });
    s.replay("m\"m").unwrap();
    let offer = s.community_info();
    assert!(offer.get("tracker_target").is_none());
    assert!(offer["mission"]["goal"]["Person"].get("at").is_none());
    assert!(!offer.to_string().contains("tracker_gunslinger"));
    screens(&s, |_, screen| {
        assert!(
            !screen.contains("tracker_gunslinger") && !screen.contains("OMT"),
            "{screen}"
        );
    });
    s.replay("a.\"m").unwrap();
    let actor = s.mission.world.native_tracker(7).unwrap();
    assert!(!s.mission.world.can_see(actor.position));
    let name = actor.name.clone();
    let info = s.community_info();
    assert_eq!(info["tracker_target"], json!([-1, -1, 0]));
    assert!(info["native_objective"]["person"]["name"].is_null());
    assert!(!info.to_string().contains(&name));
    let check = |lang: Language, screen: &str| {
        assert!(screen.contains("OMT (-1,-1) Z+0"), "{screen}");
        assert!(
            screen.contains(lang.text("추적자 영입", "Recruit tracker")),
            "{screen}"
        );
        assert!(
            !screen.contains(&name) && !screen.contains("(-13,-13)"),
            "{screen}"
        );
        assert!(
            !screen.contains(lang.text("배지 의뢰 수락", "Accept badge job")),
            "{screen}"
        );
    };
    screens(&s, check);
    s.replay("\"m").unwrap();
    screens(&s, |lang, screen| {
        check(lang, screen);
        assert!(
            screen.contains("*cabin") && !screen.contains("@*cabin"),
            "{screen}"
        );
    });
}

/// The survivor shares a cabin with the recruit. Keep both map symbols,
/// then replace the marker when the badge offer makes the tracker follow.
#[test]
fn badge_acceptance_replaces_the_cabin_with_a_report_prompt() {
    let mut s = recruitment(true);
    s.replay("\"a.m").unwrap();
    shows(
        &s,
        &[
            ("@*cabin", "@*cabin"),
            ("배지 의뢰 수락 · 추적자", "Accept badge job · Tracker"),
        ],
    );
    s.replay("m\"m").unwrap();
    let name = &s.mission.world.native_tracker(7).unwrap().name;
    assert_eq!(
        s.community_info()["native_objective"]["person"]["name"],
        *name
    );
    s.replay("\"\"]a.m").unwrap();
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("추적자 합류", "Tracker recruited")),
            "{screen}"
        );
        assert!(
            !screen.contains("*cabin") && !screen.contains("OMT"),
            "{screen}"
        );
    });
    s.replay("m\"m").unwrap();
    shows(&s, &[("보고 가능", "Report ready")]);
    assert_eq!(s.community_info()["native_objective"], "ready");
    assert!(s.community_info().get("tracker_target").is_none());
    s.replay("c.m").unwrap();
    screens(&s, |lang, screen| {
        assert!(
            !screen.contains(lang.text("추적자 합류", "Tracker recruited")),
            "{screen}"
        )
    });
}
