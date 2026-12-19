//! The item list and action picker must use the same physical whistle.
use super::*;
use crate::{checkpoint, mission::CampaignRules};
use serde_json::json;
use std::fs;

fn pen() -> Session<'static> {
    let (data, _) = populated_catalog();
    let dir = std::env::temp_dir().join(format!("crt-whistle-{}", std::process::id()));
    let maps = dir.join("maps/0.0.0");
    fs::create_dir_all(&maps).unwrap();
    let save = json!({"turn":43200,"player":{
        "name":"Explorer","abs_pos":[2,2,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
        "stamina":8000,"worn":[{"typeid":"backpack"}],
        "inv":[{"typeid":"mask_gas","charges":5},{"typeid":"dog_whistle"}]},
        "active_monsters":[
            {"typeid":"mon_dog","pos_abs":[3,2,0],"hp":20,"friendly":-1},
            {"typeid":"mon_dog","pos_abs":[4,2,0],"hp":20,"friendly":-1},
            {"typeid":"mon_cat","pos_abs":[5,2,0],"hp":10,"friendly":-1},
            {"typeid":"mon_dog","pos_abs":[6,2,0],"hp":20,"friendly":0}]});
    let path = dir.join("test.sav");
    fs::write(&path, format!("# version 30\n{save}")).unwrap();
    let map = json!([{"version":30,"coordinates":[0,0,0],"terrain":[["t_floor",144]]}]);
    fs::write(maps.join("0.0.0.map"), map.to_string()).unwrap();
    let input = crt_core::BnSave::load_world(&path, data);
    fs::remove_dir_all(dir).unwrap();
    imported_campaign(input.unwrap(), Start::default())
}

fn prompt(s: &Session, expected: bool) {
    screens(s, |lang, screen| {
        let label = lang.text("개 호루라기 불기", "Blow dog whistle");
        assert_eq!(lang.actions(s).1.contains(&('a', label)), expected);
        assert_eq!(
            screen.contains(lang.text("A 개 호루라기 불기", "A blow dog whistle")),
            expected,
            "{screen}"
        );
    });
}

/// Use the same activation key for a filtered whistle and a mask. Only
/// friendly dogs change, and the second whistle after reloading restores them.
#[test]
fn a_physical_whistle_toggles_only_responsive_animals_across_a_reload() {
    let (data, maps) = populated_catalog();
    let mut s = pen();
    let world = &s.mission.world;
    let id = world
        .instances()
        .find(|it| world.item_id(it.kind) == "dog_whistle")
        .unwrap()
        .id;
    s.replay(";/mask_gas.").unwrap();
    prompt(&s, false);
    shows(&s, &[("A 필터 준비", "A prepare filter")]);
    s.replay(";;/dog_whistle.").unwrap();
    prompt(&s, true);
    s.key('A').unwrap();
    assert_eq!(s.commands(), format!(";{id}a"));
    assert_eq!(s.mission.world.elapsed_moves(), 0);
    shows(
        &s,
        &[("호루라기에 반응한 개 2", "Dogs responding to whistle 2")],
    );
    let bytes = checkpoint::encode(data, &s).unwrap();
    let mut resumed = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    for run in [&mut s, &mut resumed] {
        let report = crate::report(&run.mission);
        let animals = report["monsters"].as_array().unwrap();
        assert_eq!(animals.len(), 4);
        assert_eq!(animals.iter().filter(|m| m["docile"] == true).count(), 2);
        for m in animals {
            assert_eq!(
                m.get("docile").is_some(),
                m["id"] == "mon_dog" && m["attitude"] == "friend"
            );
        }
        run.replay(&format!(";{id}a")).unwrap();
        assert_eq!(run.mission.world.elapsed_moves(), 0);
        let report = crate::report(&run.mission);
        assert!(report["monsters"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m.get("docile").is_none()));
        assert_eq!(report["inventory"]["dog_whistle"], 1);
    }
    assert_eq!(
        checkpoint::encode(data, &s).unwrap(),
        checkpoint::encode(data, &resumed).unwrap()
    );
}

/// The whistle is still usable with no dogs nearby. Older campaign
/// rules must reject the command without recording it or charging time.
#[test]
fn an_empty_whistle_call_is_available_only_under_new_rules() {
    let (data, _) = populated_catalog();
    let input = json!({"turn":43200,"player":{"name":"Explorer","str_max":8,"dex_max":8,
        "int_max":8,"per_max":8,"stamina":8000,"worn":[{"typeid":"backpack"}],
        "inv":[{"typeid":"dog_whistle_wood"}]}});
    for rules in [CampaignRules::NativeCity, CampaignRules::NativeDogs] {
        let save = crt_core::BnSave::parse(&format!("# version 30\n{input}"), data).unwrap();
        let mut s = imported_campaign(
            save,
            Start {
                campaign_rules: rules,
                ..Default::default()
            },
        );
        let supported = rules == CampaignRules::NativeDogs;
        s.replay(";/dog_whistle.").unwrap();
        prompt(&s, supported);
        if supported {
            s.key('a').unwrap();
            shows(
                &s,
                &[(
                    "호루라기에 반응한 개가 없습니다.",
                    "No dogs responded to the whistle.",
                )],
            );
        } else {
            assert!(s.key('a').is_err());
            assert!(s.commands().is_empty());
        }
        assert_eq!(s.mission.world.elapsed_moves(), 0);
    }
}
