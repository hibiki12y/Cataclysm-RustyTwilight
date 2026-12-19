//! Only nearby animals in sight should trigger the stair warning.
use super::*;
use crate::{checkpoint, mission::CampaignRules};
use serde_json::json;
use std::fs;

fn dogs(name: &str, start: Start<'_>) -> Session<'static> {
    let (data, _) = populated_catalog();
    let dir = std::env::temp_dir().join(format!("crt-stair-dogs-{name}-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("test.sav");
    let pet = json!({"pet":{"12":{"bp":"num_bp","eff_type":"pet","duration":1,"intensity":1}}});
    let save = json!({"turn":43200,"player":{
        "name":"Explorer","abs_pos":[2,2,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
        "stamina":8000,"worn":[{"typeid":"backpack"}],"inv":[{"typeid":"dog_whistle"}]},
        "active_monsters":[
            {"typeid":"mon_dog","pos_abs":[3,2,0],"hp":20,"friendly":-1,"effects":pet},
            {"typeid":"mon_dog","pos_abs":[5,2,0],"hp":21,"friendly":-1,"effects":pet},
            {"typeid":"mon_dog","pos_abs":[2,3,0],"hp":22}]});
    fs::write(&path, format!("# version 30\n{save}")).unwrap();
    for (z, terrain) in [
        (
            0,
            json!([
                ["t_floor", 26],
                "t_stairs_up",
                "t_floor",
                "t_rock",
                ["t_floor", 115]
            ]),
        ),
        (
            1,
            json!([["t_floor", 26], "t_stairs_down", ["t_floor", 117]]),
        ),
    ] {
        let maps = dir.join(format!("maps/0.0.{z}"));
        fs::create_dir_all(&maps).unwrap();
        let map = json!([{"version":30,"coordinates":[0,0,z],"terrain":terrain}]);
        fs::write(maps.join(format!("0.0.{z}.map")), map.to_string()).unwrap();
    }
    let input = crt_core::BnSave::load_world(&path, data);
    fs::remove_dir_all(dir).unwrap();
    imported_campaign(input.unwrap(), start)
}

/// A wall hides one pet and the wild dog is not ours. Check both menus,
/// whistle from upstairs, reload there and find both pets still downstairs.
#[test]
fn stairs_warn_about_visible_pets_but_the_whistle_also_reaches_hidden_dogs() {
    let (data, maps) = populated_catalog();
    let mut s = dogs("current", Start::default());
    let report = crate::report(&s.mission);
    assert_eq!(report["stairs"]["animals_staying"], 1);
    let animals = &report["monsters"];
    assert_eq!(animals[0]["visible"], true);
    assert_eq!(animals[1]["visible"], false);
    assert_eq!(animals[2]["visible"], true);
    assert!(animals[2].get("following").is_none());
    screens(&s, |lang, _| {
        assert!(lang.actions(&s).1.contains(&(
            ']',
            lang.text("위층 · 동물은 남음", "Ascend · animals stay")
        )));
    });
    s.key('m').unwrap();
    shows(
        &s,
        &[
            ("이 층에 남는 동물 1", "Animals staying on this floor 1"),
            ("] 위층으로", "] upstairs"),
        ],
    );
    s.replay("m]").unwrap();
    assert_eq!(s.commands(), "]");
    assert_eq!(s.mission.world.elapsed_moves(), 100);
    assert!(s.mission.world.monsters().is_empty());
    screens(&s, |lang, _| {
        assert!(lang
            .actions(&s)
            .1
            .contains(&('[', lang.text("아래층", "Descend"))));
    });
    s.key('m').unwrap();
    screens(&s, |lang, screen| {
        assert!(
            !screen.contains(lang.text("이 층에 남는 동물", "Animals staying")),
            "{screen}"
        );
        assert!(
            screen.contains(lang.text("[ 아래층으로", "[ downstairs")),
            "{screen}"
        );
    });
    s.replay("m;2a").unwrap();
    shows(
        &s,
        &[("호루라기에 반응한 개 2", "Dogs responding to whistle 2")],
    );
    assert_eq!(s.mission.world.elapsed_moves(), 100);
    let bytes = checkpoint::encode(data, &s).unwrap();
    let mut resumed = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    for game in [&mut s, &mut resumed] {
        game.key('[').unwrap();
        assert_eq!(game.mission.world.elapsed_moves(), 200);
        let animals = &crate::report(&game.mission)["monsters"];
        assert_eq!(animals.as_array().unwrap().len(), 3);
        for i in [0, 1] {
            assert_eq!(animals[i]["docile"], true);
            assert_eq!(animals[i]["following"], true);
        }
        assert!(animals[2].get("docile").is_none());
    }
    assert_eq!(
        checkpoint::encode(data, &s).unwrap(),
        checkpoint::encode(data, &resumed).unwrap()
    );
}

/// A v181 save keeps its plain stairs and its whistle only calls the
/// current floor. Opening the map must not add a warning or a paid action.
#[test]
fn legacy_stairs_keep_the_original_controls_and_whistle_range() {
    let mut s = dogs(
        "legacy",
        Start {
            campaign_rules: CampaignRules::NativeCatCapture,
            ..Start::default()
        },
    );
    let report = crate::report(&s.mission);
    assert!(report["stairs"].get("animals_staying").is_none());
    assert!(report["monsters"][0].get("following").is_none());
    screens(&s, |lang, _| {
        assert!(lang
            .actions(&s)
            .1
            .contains(&(']', lang.text("위층", "Ascend"))));
    });
    s.key('m').unwrap();
    screens(&s, |lang, screen| {
        assert!(
            !screen.contains(lang.text("이 층에 남는 동물", "Animals staying")),
            "{screen}"
        );
    });
    s.replay("m];2a").unwrap();
    shows(
        &s,
        &[(
            "호루라기에 반응한 개가 없습니다.",
            "No dogs responded to the whistle.",
        )],
    );
    assert_eq!(s.commands(), "];2a");
    assert_eq!(s.mission.world.elapsed_moves(), 100);
}
