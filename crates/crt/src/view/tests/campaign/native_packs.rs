use super::*;
use serde_json::json;
use std::fs;

#[derive(Debug)]
enum Loadout {
    Empty,
    Backpack,
    AssignedCat,
}

/// The giver offers one job. The only saved forest is 16 tiles away
/// and the only Isherwood cabin is 11 tiles away. Each has four submaps.
fn pack_session(job: &str, complete: bool, loadout: Loadout) -> Session<'static> {
    let (data, _) = populated_catalog();
    let dir = std::env::temp_dir().join(format!(
        "crt-offer-{job}-{complete}-{loadout:?}-{}",
        std::process::id()
    ));
    let maps = dir.join("maps/3.3.0");
    fs::create_dir_all(&maps).unwrap();
    let mut source = json!({"turn":43200,"player":{"id":1,"name":"Explorer","abs_pos":[2410,2411,0],
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000}});
    if !matches!(loadout, Loadout::Empty) {
        source["player"]["worn"] = json!([{"typeid":"backpack"}]);
    }
    let mut region = json!({"layers":vec![json!([["field",32400]]);21],
        "npcs":[{"name":"Guide","id":2,"abs_pos":[2409,2411,0],"my_fac":"no_faction",
        "myclass":"NC_SCAVENGER","attitude":1,"str_max":9,"inv":[],
        "chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR","missions":[7],"mission_selected":7},
        "body":{"torso":{"hp_cur":43,"hp_max":87}}}]});
    region["layers"][10] = json!([
        ["field", 18111],
        ["cabin_isherwood_north", 1],
        ["field", 4],
        ["forest_thick", 1],
        ["field", 14283]
    ]);
    let mut master = json!({"next_mission_id":8,"active_missions":[{"uid":7,
        "type_id":job,"npc_id":2,"player_id":-1,"status":"yet_to_start",
        "deadline":0,"target_npc_id":-1}]});
    let assigned = matches!(loadout, Loadout::AssignedCat);
    if assigned {
        source["player"]["active_missions"] = json!([7]);
        source["player"]["inv"] = json!([{"typeid":"chicken_cage"}]);
        region["npcs"][0]["chatbin"] = json!({"first_topic":"TALK_NPC_EVAC_SURVIVOR",
            "missions_assigned":[7],"mission_selected":7});
        let record = &mut master["active_missions"][0];
        record["player_id"] = json!(1);
        record["status"] = json!("in_progress");
        record["target"] = json!([111, 100, 0]);
    }
    for (file, value) in [
        ("guide.sav", source),
        ("o.0.0", region),
        ("master.gsav", master),
    ] {
        fs::write(dir.join(file), format!("# version 30\n{value}")).unwrap();
    }
    for x in 100..=116 {
        let mut chunks = Vec::new();
        for i in 0..4 {
            if i == 3 && !complete && (x == 111 || x == 116) {
                continue;
            }
            chunks.push(json!({"version":30,"coordinates":[2*x+i%2,200+i/2,0],
                "terrain":[["t_floor",144]]}));
        }
        if assigned && x == 111 {
            chunks[3]["spawns"] = json!([["mon_cat", 1, 8, 10, -1, 7, false, "NONE"]]);
        }
        fs::write(
            maps.join(format!("{x}.100.0.map")),
            serde_json::to_vec(&chunks).unwrap(),
        )
        .unwrap();
    }
    let save = crt_core::BnSave::load_world(&dir.join("guide.sav"), data);
    fs::remove_dir_all(dir).unwrap();
    imported_campaign(save.unwrap(), Start::default())
}

/// The offer describes the job without revealing a location. After a
/// normal confirmation, check the original tile in the journal and map.
#[test]
fn accepting_a_pack_offer_reveals_just_the_assigned_overmap_tile() {
    for (job, x, offer, goal) in [
        (
            "MISSION_ISHERWOOD_JESSE_1",
            116,
            ("지정 늑대 한 마리 처치", "Kill one marked wolf"),
            ("지정 늑대 처치 0/1", "Kill marked wolf 0/1"),
        ),
        (
            "MISSION_ISHERWOOD_JESSE_2",
            116,
            ("지정 괴물 한 마리 처치", "Kill one marked beast"),
            ("지정 괴물 처치 0/1", "Kill marked beast 0/1"),
        ),
        (
            "MISSION_ISHERWOOD_CLAIRE_3",
            111,
            ("수락 시 닭장 지급", "Receive a cage on acceptance"),
            ("지정 고양이 찾기", "Find a marked cat"),
        ),
    ] {
        let mut s = pack_session(job, true, Loadout::Empty);
        s.replay("\"m").unwrap();
        for keys in ["", "a"] {
            s.replay(keys).unwrap();
            shows(&s, &[offer]);
            screens(&s, |_, screen| assert!(!screen.contains("OMT"), "{screen}"));
            assert!(s.community_info().get("animal_target").is_none());
            assert_eq!(s.mission.world.elapsed_moves(), 0);
        }
        s.replay(".\"m").unwrap();
        let info = s.community_info();
        assert_eq!(info["quest"]["native_uid"], 7);
        assert_eq!(info["animal_target"], json!([x, 100, 0]));
        let address = format!("OMT ({x},100) Z+0");
        for keys in ["", "\"m"] {
            s.replay(keys).unwrap();
            shows(&s, &[goal, (&address, &address)]);
        }
        assert_eq!(s.mission.world.elapsed_moves(), 100);
    }
}

/// Keep the unavailable offer readable without advertising a cage,
/// accepting a hotkey or counting an inspection as a paid action.
#[test]
fn an_incomplete_cabin_does_not_promise_a_cat_or_a_cage() {
    let mut s = pack_session("MISSION_ISHERWOOD_CLAIRE_3", false, Loadout::Empty);
    s.replay("\"m").unwrap();
    shows(
        &s,
        &[
            ("목표 지점이 없어", "Target missing"),
            ("지정 고양이 찾기", "Find a marked cat"),
        ],
    );
    assert_eq!(s.community_info()["target_available"], false);
    screens(&s, |lang, screen| {
        assert!(
            !screen.contains(lang.text("닭장 지급", "Receive a cage")),
            "{screen}"
        );
        assert!(!lang.actions(&s).1.iter().any(|(key, _)| *key == 'a'));
    });
    assert!(s.key('a').is_err());
    assert_eq!(s.mission.world.elapsed_moves(), 0);
}

/// Walk to a real cat, cancel once, then carry it across two boundaries.
/// Check the exact cage on the return route and release it beside the giver.
#[test]
fn the_cage_and_field_keys_follow_the_cat_back_to_the_giver() {
    let mut s = pack_session("MISSION_ISHERWOOD_CLAIRE_3", true, Loadout::Backpack);
    s.replay("\"a.").unwrap();
    carry_cat_home(s);
}

/// The real BN mission already owns the cage and a pending submap spawn.
/// Reach the cabin and carry this cat home without accepting the job again.
#[test]
fn an_original_pending_cat_can_be_caught_and_returned() {
    let s = pack_session("MISSION_ISHERWOOD_CLAIRE_3", true, Loadout::AssignedCat);
    carry_cat_home(s);
}

fn carry_cat_home(mut s: Session<'static>) {
    s.replay(&"d".repeat(273)).unwrap();
    s.replay("m").unwrap();
    shows(
        &s,
        &[(
            "닭장을 들고 지정 고양이에게 접근",
            "Approach a marked cat with a cage",
        )],
    );
    screens(&s, |lang, screen| {
        assert!(
            !screen.contains("OMT") && !screen.contains(lang.text("보고 가능", "Report ready")),
            "{screen}"
        );
    });
    s.replay("m").unwrap();
    s.replay(&"s".repeat(10)).unwrap();
    let (_, at, release) = s.mission.cat_action().unwrap();
    assert!(!release);
    let address = format!("({},{})", at.x, at.y);
    let before = s.mission.world.elapsed_moves();
    s.replay("m").unwrap();
    shows(&s, &[("\" E . 포획", "\" E . Cage cat")]);
    s.replay("m\"").unwrap();
    shows(
        &s,
        &[("E . 고양이 포획", "E . Cage cat"), (&address, &address)],
    );
    s.replay("e").unwrap();
    shows(&s, &[(". 고양이 포획", ". Cage cat")]);
    screens(&s, |lang, _| {
        assert!(lang
            .actions(&s)
            .1
            .contains(&('.', lang.text("고양이 포획", "Cage cat"))));
    });
    s.replay("\"").unwrap();
    assert_eq!(s.mission.world.elapsed_moves(), before);
    assert_eq!(s.mission.world.native_cat_cage(7), None);
    s.replay("\"e.m").unwrap();
    let cage = s.mission.world.native_cat_cage(7).unwrap();
    let label = format!("#{cage}");
    shows(
        &s,
        &[(&label, &label), ("의뢰인에게 복귀", "Return to the giver")],
    );
    screens(&s, |_, screen| assert!(!screen.contains("OMT"), "{screen}"));
    s.replay("m").unwrap();
    s.replay(&"w".repeat(10)).unwrap();
    s.replay(&"a".repeat(273)).unwrap();
    s.replay("m").unwrap();
    shows(&s, &[("\" E . 방생", "\" E . Release cat")]);
    s.replay("m\"e").unwrap();
    shows(&s, &[(". 고양이 방생", ". Release cat")]);
    s.replay(".\"m").unwrap();
    assert_eq!(s.mission.world.native_cat_cage(7), None);
    shows(
        &s,
        &[(
            "고양이와 같은 구역 · 보고 가능",
            "Cat in this area · Report ready",
        )],
    );
    s.replay("c.").unwrap();
    assert_eq!(s.mission.community_report().unwrap().received, 1);
}
