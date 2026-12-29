use super::*;
use crate::view::snapshot::Snapshot;
use serde_json::json;
use std::fs;

/// The talk screen of a resident from a real BN record shows the broken arm
/// and the effects with their levels, in both languages and sizes, and the
/// same after a checkpoint round trip. It is the only way a player sees what
/// the import kept.
#[test]
fn native_residents_show_their_wounds_and_effects() {
    let (data, maps) = populated_catalog();
    let dir = std::env::temp_dir().join(format!("crt-residents-{}", std::process::id()));
    fs::create_dir_all(dir.join("maps/-1.-1.0")).unwrap();
    let source = json!({"turn":43200,"player":{"id":1,"name":"Explorer","abs_pos":[-7,-7,0],
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,"active_missions":[]}});
    let part = |hp: u16| json!({"hp_cur":hp,"hp_max":84});
    let effect = |key: &str, duration: u32, intensity: u16| {
        let row = json!({"eff_type":"","bp":"torso","duration":duration,"intensity":intensity});
        json!({ key: row })
    };
    let region = json!({"layers":vec![json!([["field",32400]]);21],
        "npcs":[{"name":"Patient","id":2,"abs_pos":[-8,-7,0],"my_fac":"no_faction",
        "myclass":"NC_SCAVENGER","attitude":1,"str_max":8,"last_updated":43200,
        "chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR"},"inv":[],
        "body":{"torso":part(43),"head":part(84),"arm_l":part(0),"arm_r":part(84),
            "leg_l":part(12),"leg_r":part(84)},
        "effects":{"disabled":effect("4",1,1),"infected":effect("4",30000,2),
            "bandaged":effect("8",86400,5),"shakes":effect("12",60,1)}}]});
    for (file, value) in [("patient.sav", source), ("o.-1.-1", region)] {
        fs::write(dir.join(file), format!("# version 30\n{value}")).unwrap();
    }
    fs::write(
        dir.join("master.gsav"),
        format!(
            "# version 30\n{}",
            json!({"next_mission_id":1,"active_missions":[]})
        ),
    )
    .unwrap();
    let map = json!([{"coordinates":[-1,-1,0],"version":30,"terrain":[["t_floor",144]]}]);
    fs::write(dir.join("maps/-1.-1.0/-1.-1.0.map"), map.to_string()).unwrap();
    let save = crt_core::BnSave::load_world(&dir.join("patient.sav"), data);
    fs::remove_dir_all(dir).unwrap();
    let mut s = imported_campaign(save.unwrap(), Start::default());
    s.replay("\"").unwrap();
    let check = |s: &Session| {
        screens(s, |lang, screen| {
            for label in [
                lang.text("부상 왼팔 0/84 부러짐 +2", "Hurt L arm 0/84 broken +2"),
                lang.text("효과 Bandaged [5] (왼다리)", "Effects Bandaged [5] (L leg)"),
            ] {
                assert!(screen.contains(label), "{label}\n{screen}");
            }
            // The wide screen has room for a second effect, at its second name.
            let second = lang.text("Badly Infected (왼팔)", "Badly Infected (L arm)");
            let wide = screen.lines().any(|line| line.chars().count() > 56);
            assert_eq!(screen.contains(second), wide, "{screen}");
        });
    };
    check(&s);
    let bytes = crate::checkpoint::encode(data, &s).unwrap();
    let resumed = crate::checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(bytes, crate::checkpoint::encode(data, &resumed).unwrap());
    check(&resumed);
}

/// What: a bandaged resident with no imported profile (only a torso bandage
/// stored in survival state) still shows `Bandaged [4]` on the talk screen in
/// both languages at 56x21 and 80x24. Why: `resident_effects` merges survival
/// dressings even when `npc.profile()` is `None`. How: import a resident with
/// no body parts and an 86399 s torso bandage, open talk, and inspect screens.
#[test]
fn a_bandaged_resident_without_a_profile_shows_its_effect() {
    let (data, _) = populated_catalog();
    let dir = std::env::temp_dir().join(format!("crt-residents-unprof-{}", std::process::id()));
    fs::create_dir_all(dir.join("maps/-1.-1.0")).unwrap();
    let source = json!({"turn":43200,"player":{"id":1,"name":"Explorer","abs_pos":[-7,-7,0],
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,"active_missions":[]}});
    let region = json!({"layers":vec![json!([["field",32400]]);21],
        "npcs":[{"name":"Bandaged","id":2,"abs_pos":[-8,-7,0],"my_fac":"no_faction",
        "myclass":"NC_SCAVENGER","attitude":1,"str_max":8,"last_updated":43200,
        "chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR"},"inv":[],
        "body":{"torso":{"hp_cur":50,"hp_max":84}},
        "effects":{"bandaged":{"0":{"eff_type":"","bp":"torso","duration":86399,"intensity":4}}}}]});
    for (file, value) in [("patient.sav", source), ("o.-1.-1", region)] {
        fs::write(dir.join(file), format!("# version 30\n{value}")).unwrap();
    }
    fs::write(
        dir.join("master.gsav"),
        format!(
            "# version 30\n{}",
            json!({"next_mission_id":1,"active_missions":[]})
        ),
    )
    .unwrap();
    let map = json!([{"coordinates":[-1,-1,0],"version":30,"terrain":[["t_floor",144]]}]);
    fs::write(dir.join("maps/-1.-1.0/-1.-1.0.map"), map.to_string()).unwrap();
    let save = crt_core::BnSave::load_world(&dir.join("patient.sav"), data);
    fs::remove_dir_all(dir).unwrap();
    let mut s = imported_campaign(save.unwrap(), Start::default());
    assert!(s.mission.world.npcs().next().unwrap().profile().is_none());
    s.replay("\"").unwrap();
    screens(&s, |lang, screen| {
        let label = lang.text("효과 Bandaged [4]", "Effects Bandaged [4]");
        assert!(screen.contains(label), "{label}\n{screen}");
    });
}

/// What: the map tells the browser what a resident in sight looks like: sex,
/// visible traits in the order of BN, active ones by their own name,
/// drawn effects, clothes and the weapon in hand. Why: BN draws all of them
/// over the body, and a trait that nobody can see must not reach a browser.
/// How: import one BN record beside the survivor and read the names back.
#[test]
fn the_map_shows_the_clothes_and_traits_of_a_resident() {
    let (data, _) = populated_catalog();
    let dir = std::env::temp_dir().join(format!("crt-residents-look-{}", std::process::id()));
    fs::create_dir_all(dir.join("maps/-1.-1.0")).unwrap();
    let source = json!({"turn":43200,"player":{"id":1,"name":"Explorer","abs_pos":[-7,-7,0],
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,"active_missions":[]}});
    let part = |hp: u16| json!({"hp_cur":hp,"hp_max":84});
    let row = json!({"4":{"eff_type":"","bp":"torso","duration":600,"intensity":1}});
    let region = json!({"layers":vec![json!([["field",32400]]);21],
        "npcs":[{"name":"Dressed","id":2,"abs_pos":[-8,-7,0],"my_fac":"no_faction",
        "myclass":"NC_SCAVENGER","attitude":1,"str_max":8,"last_updated":43200,
        "chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR"},"inv":[],
        "worn":[{"typeid":"jeans"},{"typeid":"tshirt"}],"weapon":{"typeid":"crowbar"},
        "traits":[],"mutations":{"TAIL_LONG":{},"PSYCHOPATH":{},"SCALES":{"powered":true}},
        "body":{"torso":part(84),"head":part(84),"arm_l":part(84),"arm_r":part(84),
            "leg_l":part(84),"leg_r":part(84)},
        "effects":{"drunk":row,"infected":row}}]});
    for (file, value) in [("look.sav", source), ("o.-1.-1", region)] {
        fs::write(dir.join(file), format!("# version 30\n{value}")).unwrap();
    }
    fs::write(
        dir.join("master.gsav"),
        format!(
            "# version 30\n{}",
            json!({"next_mission_id":1,"active_missions":[]})
        ),
    )
    .unwrap();
    let map = json!([{"coordinates":[-1,-1,0],"version":30,"terrain":[["t_floor",144]]}]);
    fs::write(dir.join("maps/-1.-1.0/-1.-1.0.map"), map.to_string()).unwrap();
    let save = crt_core::BnSave::load_world(&dir.join("look.sav"), data);
    fs::remove_dir_all(dir).unwrap();
    let s = imported_campaign(save.unwrap(), Start::default());
    let scene = Snapshot::for_web(&s, Default::default(), Language::En).scene;
    let figure = &scene.npcs[0].figure;
    let names = |ids: &[_]| -> Vec<_> { ids.iter().map(|&id| scene.id(id).to_owned()).collect() };
    // The order of BN knows no active trait, so that one lies on top.
    assert_eq!(
        names(&figure.overlays),
        [
            "effect_drunk",
            "mutation_TAIL_LONG",
            "mutation_active_SCALES"
        ]
    );
    assert_eq!(names(&figure.worn), ["jeans", "tshirt"]);
    assert_eq!(figure.wielded.map(|id| scene.id(id)), Some("crowbar"));
    assert_eq!(figure.pace, None);
}
