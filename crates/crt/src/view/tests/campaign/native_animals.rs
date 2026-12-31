use super::*;
use crate::controls::{AnimalJob, NativeMissionHint};
use serde_json::json;
use std::fs;

fn animals(job: &str, kind: &str, site: &str) -> Session<'static> {
    let (data, _) = populated_catalog();
    let dir = std::env::temp_dir().join(format!("crt-{job}-{}", std::process::id()));
    let maps = dir.join("maps/-1.-1.0");
    fs::create_dir_all(&maps).unwrap();
    let source = json!({"turn":43200,"player":{"id":1,"name":"Explorer","abs_pos":[-14,-13,0],
        "str_max":12,"dex_max":12,"int_max":8,"per_max":8,"stamina":8000,
        "skills":{"melee":6,"unarmed":6},"active_missions":[7]},
        "active_monsters":[{"typeid":kind,"pos_abs":[-13,-13,0],"hp":1,"speed":1,"mission_id":7},
            {"typeid":kind,"pos_abs":[-16,-15,0],"hp":1,"speed":1,"mission_id":7}]});
    let region = json!({"layers":vec![json!([["field",32399],[site,1]]);21],
        "npcs":[{"name":"Guide","id":2,"abs_pos":[-15,-13,0],"my_fac":"no_faction",
        "myclass":"NC_DOCTOR","attitude":1,"str_max":9,"inv":[],
        "chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR","missions_assigned":[7]},
        "body":{"torso":{"hp_cur":43,"hp_max":87}}}]});
    let master = json!({"next_mission_id":51,"active_missions":[{"uid":7,
        "type_id":job,"npc_id":2,"player_id":1,"status":"in_progress",
        "deadline":0,"target":[-1,-1,0]}]});
    for (file, value) in [
        ("guide.sav", source),
        ("o.-1.-1", region),
        ("master.gsav", master),
    ] {
        fs::write(dir.join(file), format!("# version 30\n{value}")).unwrap();
    }
    let map = json!([{"coordinates":[-2,-2,0],"version":30,"terrain":[["t_floor",144]]}]);
    fs::write(maps.join("-1.-1.0.map"), map.to_string()).unwrap();
    let save = crt_core::BnSave::load_world(&dir.join("guide.sav"), data);
    fs::remove_dir_all(dir).unwrap();
    imported_campaign(save.unwrap(), Start::default())
}

/// Attack to the east until the target of the assignment is dead. The first
/// blow can miss.
pub(super) fn strike(s: &mut Session, target: &str) {
    for _ in 0..20 {
        s.replay("d").unwrap();
        if s.community_info().get(target).is_none() {
            return;
        }
    }
    panic!("the target still lives");
}

/// Jesse's singular hunt marks a whole pack. Check the one-kill counter
/// and clear the chart after a real hit while a second wolf survives.
#[test]
fn a_marked_wolf_completes_the_hunt_without_clearing_the_pack() {
    let mut s = animals("MISSION_ISHERWOOD_JESSE_1", "mon_wolf", "forest_thick");
    s.replay("m").unwrap();
    shows(
        &s,
        &[
            ("@*forest", "@*forest"),
            ("지정 늑대 처치 0/1", "Kill marked wolf 0/1"),
        ],
    );
    s.replay("m\"m").unwrap();
    assert_eq!(s.community_info()["animal_target"], json!([-1, -1, 0]));
    shows(&s, &[("울창한 숲 OMT (-1,-1)", "Dense forest OMT (-1,-1)")]);
    s.replay("\"").unwrap();
    strike(&mut s, "animal_target");
    s.replay("\"m").unwrap();
    assert_eq!(s.mission.world.monsters().len(), 1);
    assert!(s.community_info().get("animal_target").is_none());
    shows(
        &s,
        &[("늑대 처치 · 보고 가능", "Wolf killed · Report ready")],
    );
    s.replay("\"m").unwrap();
    screens(&s, |_, screen| {
        assert!(
            !screen.contains("*forest") && !screen.contains("OMT"),
            "{screen}"
        )
    });
}

/// An assigned cat or dog in the current area satisfies BN's search.
/// Do not direct the player to an old marker or ask for another kill.
#[test]
fn animals_in_this_area_show_a_live_report_instead_of_the_search_site() {
    for (job, kind, site, ko, en) in [
        (
            "MISSION_ISHERWOOD_CLAIRE_3",
            "mon_cat",
            "cabin_isherwood",
            "고양이와 같은 구역",
            "Cat in this area",
        ),
        (
            "MISSION_RESCUE_DOG",
            "mon_dog",
            "house_01_north",
            "개와 같은 구역",
            "Dog in this area",
        ),
    ] {
        let mut s = animals(job, kind, site);
        s.replay("\"m").unwrap();
        assert_eq!(s.community_info()["native_objective"], "ready");
        assert!(s.community_info().get("animal_target").is_none());
        for keys in ["", "\"m"] {
            s.replay(keys).unwrap();
            shows(&s, &[(ko, en), ("보고 가능", "Report ready")]);
            screens(&s, |_, screen| {
                assert!(
                    !screen.contains("OMT") && !screen.contains("0/1"),
                    "{screen}"
                )
            });
        }
    }
}

/// The second hunt is one cell longer than the journal on the real
/// forest route. Keep the full counter even at signed overmap addresses.
#[test]
fn a_long_animal_marker_keeps_the_coordinates_and_the_kill_counter() {
    for (x, y) in [(116, 100), (-116, -100), (-89478485, -89478485)] {
        let hint = NativeMissionHint::Animal {
            job: AnimalJob::Unknown,
            site: Some([x, y, 0]),
            progress: Some((0, 1)),
            city_center: false,
        };
        for lang in [Language::Ko, Language::En] {
            let width = usize::from(MIN_COLS - 4);
            let row = lang.native_mission_goal(&hint, width);
            assert!(row.width() <= width, "{row}");
            assert!(row.contains(&format!("OMT ({x},{y}) Z+0")), "{row}");
            assert!(
                row.ends_with(lang.text("지정 괴물 처치 0/1", "Kill marked beast 0/1")),
                "{row}"
            );
            if x == 116 {
                assert!(
                    row.starts_with(lang.text("울창한 숲", "Dense forest")),
                    "{row}"
                );
            }
        }
    }
}
