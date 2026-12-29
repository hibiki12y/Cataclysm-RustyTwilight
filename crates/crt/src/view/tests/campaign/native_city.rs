use super::*;
use serde_json::json;
use std::fs;

const DOG: &str = "MISSION_RESCUE_DOG";
const MOTHER: &str = "MISSION_KILL_ZOMBIE_MOM";

#[derive(Debug)]
enum Block {
    House,
    Partial,
    Center,
}

/// The only potential house is at (116,100). An already assigned
/// zombie has roamed all the way back to the giver and evolved.
fn city(job: &str, assigned: bool, block: Block) -> Session<'static> {
    let (data, _) = populated_catalog();
    let dir = std::env::temp_dir().join(format!(
        "crt-city-{job}-{assigned}-{block:?}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let maps = dir.join("maps/3.3.0");
    fs::create_dir_all(&maps).unwrap();
    let mut source = json!({"turn":43200,"player":{"id":1,"name":"Explorer","abs_pos":[2410,2411,0],
        "str_max":12,"dex_max":12,"int_max":8,"per_max":8,"stamina":8000,
        "skills":{"melee":6,"unarmed":6},"worn":[{"typeid":"backpack"}]}});
    let mut region = json!({"layers":vec![json!([["field",32400]]);21],
        "cities":[{"x":113,"y":100,"size":3,"name":"Garden"}],
        "npcs":[{"name":"Guide","id":2,"abs_pos":[2409,2411,0],"my_fac":"no_faction",
        "myclass":"NC_SCAVENGER","attitude":1,"str_max":9,"inv":[],
        "chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR","missions":[7],"mission_selected":7},
        "body":{"torso":{"hp_cur":43,"hp_max":87}}}]});
    if !matches!(block, Block::Center) {
        region["layers"][10] = json!([["field", 18116], ["house_01_north", 1], ["field", 14283]]);
    }
    let mut master = json!({"next_mission_id":8,"active_missions":[{"uid":7,
        "type_id":job,"npc_id":2,"player_id":-1,"status":"yet_to_start",
        "deadline":0,"target_npc_id":-1}]});
    if assigned {
        source["player"]["active_missions"] = json!([7]);
        source["active_monsters"] = json!([{"typeid":"mon_zombie_hunter",
            "pos_abs":[2411,2411,0],"hp":1,"speed":1,"mission_id":7,"unique_name":"Tom"}]);
        region["npcs"][0]["chatbin"] = json!({"first_topic":"TALK_NPC_EVAC_SURVIVOR",
            "missions_assigned":[7],"mission_selected":7});
        let job = &mut master["active_missions"][0];
        job["player_id"] = json!(1);
        job["status"] = json!("in_progress");
        let x = if matches!(block, Block::Center) {
            113
        } else {
            116
        };
        job["target"] = json!([x, 100, 0]);
    }
    for (file, value) in [
        ("guide.sav", source),
        ("o.0.0", region),
        ("master.gsav", master),
    ] {
        fs::write(dir.join(file), format!("# version 30\n{value}")).unwrap();
    }
    for x in 100..=116 {
        let count = if matches!(block, Block::Partial) && x == 116 {
            3
        } else {
            4
        };
        let chunks = (0..count)
            .map(|i| {
                json!({"version":30,"coordinates":[2*x+i%2,200+i/2,0],
            "terrain":[["t_floor",144]]})
            })
            .collect::<Vec<_>>();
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

/// Inspect and confirm both jobs with the normal keys. The house and
/// target name become public only after accepting the appropriate job.
#[test]
fn city_offers_hide_the_house_until_the_survivor_commits() {
    for job in [DOG, MOTHER] {
        let mut s = city(job, false, Block::House);
        s.replay("\"m").unwrap();
        for keys in ["", "a"] {
            s.replay(keys).unwrap();
            let offer = if job == DOG {
                ("개 호루라기 지급", "Receive a dog whistle")
            } else {
                ("좀비가 된 어머니 처치", "Kill the zombie mother")
            };
            shows(&s, &[offer]);
            screens(&s, |_, screen| assert!(!screen.contains("OMT"), "{screen}"));
            let info = s.community_info();
            for key in ["city_target", "animal_target", "mother_name"] {
                assert!(info.get(key).is_none(), "{key}");
            }
            assert_eq!(s.mission.world.elapsed_moves(), 0);
        }
        s.replay(".\"m").unwrap();
        let info = s.community_info();
        assert_eq!(info["city_target"], json!([116, 100, 0]));
        let w = &s.mission.world;
        assert_eq!(
            w.inventory()
                .any(|(kind, n)| w.item_id(kind) == "dog_whistle" && n == 1),
            job == DOG
        );
        if job == DOG {
            assert_eq!(info["animal_target"], info["city_target"]);
            assert!(info.get("mother_name").is_none());
        } else {
            let name = w.native_mother_name(7).unwrap();
            assert!(!name.is_empty());
            assert_eq!(info["mother_name"], name);
        }
        for keys in ["", "\"m"] {
            s.replay(keys).unwrap();
            shows(&s, &[("주택 OMT (116,100) Z+0", "House OMT (116,100) Z+0")]);
            if job == DOG {
                shows(&s, &[("잃어버린 개 찾기", "Find the lost dog")]);
            } else {
                shows(&s, &[(" 처치 0/1", " 0/1")]);
            }
        }
    }
}

/// A partial house cannot host the dog. Do not promise a whistle for
/// inspecting such an offer, even when the house label exists.
#[test]
fn a_missing_house_quadrant_prevents_the_whistle_offer() {
    let mut s = city(DOG, false, Block::Partial);
    s.replay("\"m").unwrap();
    assert_eq!(s.community_info()["target_available"], false);
    screens(&s, |lang, screen| {
        assert!(
            !screen.contains(lang.text("호루라기 지급", "Receive a dog whistle")),
            "{screen}"
        );
    });
    assert!(s.key('a').is_err());
    assert_eq!(s.mission.world.elapsed_moves(), 0);
}

/// The name and house come from the tagged target and mission record.
/// A normal hit replaces the stale destination with a hand-in prompt.
#[test]
fn killing_the_named_hunter_clears_the_original_house() {
    let mut s = city(MOTHER, true, Block::House);
    s.replay("\"m").unwrap();
    assert_eq!(s.community_info()["mother_name"], "Tom");
    for keys in ["", "\"m"] {
        s.replay(keys).unwrap();
        shows(
            &s,
            &[
                ("주택 OMT (116,100)", "House OMT (116,100)"),
                ("Tom 처치 0/1", "Kill Tom 0/1"),
            ],
        );
    }
    s.replay("md\"m").unwrap();
    let info = s.community_info();
    assert_eq!(info["native_objective"], "ready");
    assert!(info.get("mother_name").is_none());
    assert!(info.get("city_target").is_none());
    for keys in ["", "\"m"] {
        s.replay(keys).unwrap();
        shows(&s, &[("보고 가능", "Report ready")]);
        screens(&s, |_, screen| assert!(!screen.contains("OMT"), "{screen}"));
    }
    s.replay("m\"c.m").unwrap();
    screens(&s, |lang, screen| {
        assert!(
            !screen.contains(lang.text("보고 가능", "Report ready")),
            "{screen}"
        );
    });
}

/// A city without a house falls back to the center. Check an original
/// assignment and both new jobs without relabeling the field as a house.
#[test]
fn a_city_center_is_distinct_from_a_house_on_both_screens() {
    for (job, assigned) in [(DOG, false), (MOTHER, false), (MOTHER, true)] {
        let mut s = city(job, assigned, Block::Center);
        if !assigned {
            s.replay("\"a.").unwrap();
        }
        s.replay("\"m").unwrap();
        assert_eq!(s.community_info()["city_target"], json!([113, 100, 0]));
        for keys in ["", "\"m"] {
            s.replay(keys).unwrap();
            shows(
                &s,
                &[("도심 OMT (113,100) Z+0", "City center OMT (113,100) Z+0")],
            );
        }
    }
}

/// The longest signed address can consume the name column on a narrow
/// journal. Keep the name, coordinates, and progress legible together.
#[test]
fn the_city_center_label_yields_to_the_target_name_at_the_map_limit() {
    let hint = crate::controls::NativeMissionHint::Mother {
        site: Some([-89478485, -89478485, 0]),
        city_center: true,
        name: Some("Tom"),
        slain: 0,
        total: 1,
    };
    let width = usize::from(MIN_COLS - 4);
    for lang in [Language::Ko, Language::En] {
        let row = lang.native_mission_goal(&hint, width);
        assert!(row.width() <= width, "{row}");
        assert!(row.contains("OMT (-89478485,-89478485) Z+0"), "{row}");
        assert!(
            row.ends_with(lang.text("Tom 처치 0/1", "Kill Tom 0/1")),
            "{row}"
        );
    }
}

/// The dog is nearby but the keeper is still at home. Walk through the dog,
/// which has to change places unhurt instead of taking a blow, and follow the
/// saved road back across three crossings. Check when the hand-in appears.
#[test]
fn a_dog_found_away_from_its_giver_needs_an_escort_home() {
    let mut s = city(DOG, false, Block::House);
    s.replay("\"a.").unwrap();
    s.replay(&"d".repeat(387)).unwrap();
    s.replay("..........m").unwrap();
    shows(
        &s,
        &[("개를 의뢰인에게 데려가기", "Lead the dog back to the giver")],
    );
    screens(&s, |lang, screen| {
        assert!(
            !screen.contains("OMT") && !screen.contains(lang.text("보고 가능", "Report ready")),
            "{screen}"
        );
    });
    s.replay("m").unwrap();
    let dog = |s: &Session| {
        let mut all = s.mission.world.monsters().iter();
        let dog = all.find(|m| m.kind.id() == "mon_dog").unwrap();
        (dog.position, dog.hp)
    };
    let here = s.mission.world.player();
    let (west, hp) = dog(&s);
    assert_eq!(here.neighbor(crt_core::Direction::West), Some(west));
    s.key('a').unwrap();
    assert_eq!(s.mission.world.player(), west);
    assert_eq!(dog(&s).1, hp);
    assert_ne!(dog(&s).0, west);
    s.replay(&"a".repeat(386)).unwrap();
    s.replay("m").unwrap();
    shows(
        &s,
        &[(
            "개와 같은 구역 · 보고 가능",
            "Dog in this area · Report ready",
        )],
    );
    s.replay("m\"m").unwrap();
    assert_eq!(s.community_info()["native_objective"], "ready");
    s.replay("c.").unwrap();
    assert_eq!(
        s.mission.community_report().unwrap().completed.as_deref(),
        Some(DOG)
    );
}
