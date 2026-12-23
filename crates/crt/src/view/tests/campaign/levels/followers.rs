//! Only nearby animals in sight should trigger the stair warning.
use super::*;
use crate::{checkpoint, mission::CampaignRules};
use serde_json::json;
use std::fs;

fn dogs(name: &str, start: Start<'_>) -> Session<'static> {
    floor_with(name, start, |_| {})
}

fn floor_with(
    name: &str,
    start: Start<'_>,
    setup: impl FnOnce(&mut serde_json::Value),
) -> Session<'static> {
    native_floors(name, start, false, false, setup)
}

pub(super) fn native_floors(
    name: &str,
    start: Start<'_>,
    ladder: bool,
    offset: bool,
    setup: impl FnOnce(&mut serde_json::Value),
) -> Session<'static> {
    let (data, _) = populated_catalog();
    let dir = std::env::temp_dir().join(format!("crt-stair-dogs-{name}-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("test.sav");
    let pet = json!({"pet":{"12":{"bp":"num_bp","eff_type":"pet","duration":1,"intensity":1}}});
    let mut save = json!({"turn":43200,"player":{
        "name":"Explorer","abs_pos":[2,2,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
        "stamina":8000,"worn":[{"typeid":"backpack"}],"inv":[{"typeid":"dog_whistle"}]},
        "active_monsters":[
            {"typeid":"mon_dog","pos_abs":[3,2,0],"hp":20,"friendly":-1,"effects":pet},
            {"typeid":"mon_dog","pos_abs":[5,2,0],"hp":21,"friendly":-1,"effects":pet},
            {"typeid":"mon_dog","pos_abs":[2,3,0],"hp":22}]});
    setup(&mut save);
    fs::write(&path, format!("# version 30\n{save}")).unwrap();
    let (up, down) = if ladder {
        ("t_ladder_up", "t_ladder_down")
    } else {
        ("t_stairs_up", "t_stairs_down")
    };
    let upper = if offset { 27 } else { 26 };
    for (z, terrain) in [
        (
            0,
            json!([["t_floor", 26], up, "t_floor", "t_rock", ["t_floor", 115]]),
        ),
        (
            1,
            json!([["t_floor", upper], down, ["t_floor", 143 - upper]]),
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

fn led(name: &str, z: i32, start: Start<'_>) -> Session<'static> {
    floor_with(name, start, |save| {
        save["player"]["abs_pos"][2] = json!(z);
        let creatures = save["active_monsters"].as_array_mut().unwrap();
        creatures.truncate(1);
        let dog = &mut creatures[0];
        dog["pos_abs"][2] = json!(z);
        dog["unique_name"] = json!("Cedar");
        dog["tied_item"] = json!({"typeid":"rope_6"});
        for id in ["leashed", "led_by_leash"] {
            dog["effects"][id] = json!({"12":{"eff_type":id,"bp":"num_bp","duration":1,"permanent":true,"intensity":1}});
        }
    })
}

/// The F1 and map hints must agree. Wait beside each end of a real BN
/// staircase, save with the dog on the other floor and step away again.
#[test]
fn a_led_pet_appears_only_after_its_owner_moves_away_from_the_landing() {
    let (data, maps) = populated_catalog();
    for (name, z, key, ko, en) in [
        (
            "led-up",
            0,
            ']',
            "위층 · 목줄로 동행 가능",
            "Ascend · led pets may follow",
        ),
        (
            "led-down",
            1,
            '[',
            "아래층 · 목줄로 동행 가능",
            "Descend · led pets may follow",
        ),
    ] {
        let mut s = led(name, z, Start::default());
        let landing = s.mission.world.player();
        screens(&s, |lang, _| {
            assert!(lang.actions(&s).1.contains(&(key, lang.text(ko, en))))
        });
        s.key('m').unwrap();
        shows(
            &s,
            &[
                ("이 층 동물 1", "Pets here 1"),
                (
                    "계단을 벗어나면 따라올 수 있음",
                    "Move away so led pets can follow",
                ),
            ],
        );
        s.key('m').unwrap();
        assert!(s.commands().is_empty());
        s.key(key).unwrap();
        s.replay("....h....").unwrap();
        assert!(s.mission.world.monsters().is_empty());
        let bytes = checkpoint::encode(data, &s).unwrap();
        let mut resumed = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
        for game in [&mut s, &mut resumed] {
            game.key('h').unwrap();
            let w = &game.mission.world;
            assert_eq!(w.elapsed_moves(), 1100);
            assert_eq!(w.monsters().len(), 1);
            let dog = &w.monsters()[0];
            assert_eq!(dog.position, landing);
            assert_eq!(w.pet_display_name(dog), Some("Cedar"));
            assert!(w.pet_leash(dog).unwrap().leading);
            assert_eq!(w.map().absolute_position(w.player()).unwrap()[2], 1 - z);
        }
        assert_eq!(
            checkpoint::encode(data, &s).unwrap(),
            checkpoint::encode(data, &resumed).unwrap()
        );
    }
}

/// Releasing the lead or tying the dog must restore the original warning.
/// An upgraded v186 save must show the same warning even with a held lead.
#[test]
fn a_rope_only_a_tether_and_a_legacy_campaign_do_not_promise_stair_travel() {
    for (name, keys, rules) in [
        ("loose", "_6e", CampaignRules::default()),
        ("tied", "_6k", CampaignRules::default()),
        ("legacy-lead", "", CampaignRules::NativePetStorage),
    ] {
        let mut s = led(
            name,
            0,
            Start {
                campaign_rules: rules,
                ..Start::default()
            },
        );
        s.replay(keys).unwrap();
        screens(&s, |lang, _| {
            assert!(lang.actions(&s).1.contains(&(
                ']',
                lang.text("위층 · 동물은 남음", "Ascend · animals stay")
            )))
        });
        s.key('m').unwrap();
        shows(
            &s,
            &[("이 층에 남는 동물 1", "Animals staying on this floor 1")],
        );
        s.replay("m]hh....").unwrap();
        assert!(s.mission.world.monsters().is_empty());
    }
}

/// A burning fuse keeps the survivor on this floor. The stair key has to say
/// so: import a lit stick beside the stairs, press the key and read the row.
#[test]
fn a_stair_key_says_that_a_fuse_holds_the_survivor() {
    let lit = json!([{"typeid":"dynamite_act","active":true,"charges":30}]);
    let mut s = followers_native_lit(lit);
    assert!(s.key(']').is_err());
    assert_eq!(s.commands(), "");
    assert_eq!(s.mission.world.elevation(), 0);
    shows(&s, &[("폭발 전에는", "until the blast")]);
}

fn followers_native_lit(items: serde_json::Value) -> Session<'static> {
    native_floors("fuse", Start::default(), false, false, |save| {
        save["player"]["inv"] = items;
        save["active_monsters"] = json!([]);
    })
}
