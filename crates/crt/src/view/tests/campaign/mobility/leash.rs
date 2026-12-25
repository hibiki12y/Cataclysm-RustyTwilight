//! Pet interactions share the movement menu with posture, furniture and tack.
use super::*;
use crate::{checkpoint, mission::CampaignRules};
use serde_json::json;
use std::fs;

fn pen(name: &str, start: Start<'_>) -> Session<'static> {
    pen_with(name, start, |_| {})
}

pub(in crate::view::tests) fn pen_with(
    name: &str,
    start: Start<'_>,
    prepare: impl FnOnce(&mut serde_json::Value),
) -> Session<'static> {
    let (data, _) = populated_catalog();
    let dir = std::env::temp_dir().join(format!("crt-leash-{name}-{}", std::process::id()));
    let maps = dir.join("maps/0.0.0");
    fs::create_dir_all(&maps).unwrap();
    let path = dir.join("test.sav");
    let effect = |id: &str| json!({"12":{"bp":"num_bp","eff_type":id,"duration":1,"intensity":1,"permanent":true}});
    let mut save = json!({"turn":43200,"player":{
    "name":"Explorer","abs_pos":[2,2,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
    "stamina":8000,"worn":[{"typeid":"backpack"}],
    "inv":[{"typeid":"rope_6"},{"typeid":"rope_6_plastic"}]},
    "active_monsters":[
        {"typeid":"mon_dog","pos_abs":[3,2,0],"hp":20,"friendly":-1,"unique_name":"Juniper",
            "effects":{"pet":effect("pet")}},
        {"typeid":"mon_dog","pos_abs":[2,3,0],"hp":21,"friendly":-1},
        {"typeid":"mon_dog","pos_abs":[1,1,0],"hp":22,"friendly":-1,"unique_name":"Rye",
            "effects":{"pet":effect("pet"), "leashed":effect("leashed"), "tied":effect("tied")},
            "tied_item":{"typeid":"rope_6"}},
        {"typeid":"mon_horse","pos_abs":[1,2,0],"hp":40,"friendly":-1,"effects":{"pet":effect("pet")}}
    ]});
    if start.campaign_rules == CampaignRules::NativeAnimalFollowers {
        save["active_monsters"].as_array_mut().unwrap().truncate(1);
    }
    prepare(&mut save);
    fs::write(&path, format!("# version 30\n{save}")).unwrap();
    let map = json!([{"version":30,"coordinates":[0,0,0],"terrain":[["t_floor",144]]}]);
    fs::write(maps.join("0.0.0.map"), map.to_string()).unwrap();
    let input = crt_core::BnSave::load_world(&path, data);
    fs::remove_dir_all(dir).unwrap();
    imported_campaign(input.unwrap(), start)
}

fn actions(s: &Session, keys: &str) {
    screens(s, |lang, screen| {
        let (context, actions) = lang.actions(s);
        assert!(context);
        for key in ['j', 'k', 'e', '[', ']'] {
            assert_eq!(
                actions.iter().any(|&(k, _)| k == key),
                keys.contains(key),
                "{key} {actions:?}\n{screen}"
            );
        }
    });
}

pub(in crate::view::tests) fn reload(s: &Session) -> Session<'static> {
    let (data, maps) = populated_catalog();
    let bytes = checkpoint::encode(data, s).unwrap();
    let copy = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(bytes, checkpoint::encode(data, &copy).unwrap());
    copy
}

/// Cycle from the first real rope to the second, resume with it selected,
/// then tie, untie, lead and release the dog without spending a move.
#[test]
fn a_selected_leash_and_all_six_commands_survive_replay() {
    let mut s = pen("rope", Start::default());
    let initial = s.mission.clone();
    s.replay("_6").unwrap();
    actions(&s, "j[]");
    shows(
        &s,
        &[
            ("목줄 없음", "No leash"),
            ("Juniper", "Juniper"),
            ("J 목줄 달기", "J Attach leash"),
            ("#2 short rope", "#2 short rope"),
            ("[ ] 줄 선택", "[ ] rope"),
        ],
    );
    s.replay("][]").unwrap();
    shows(&s, &[("#3 short plastic rope", "#3 short plastic rope")]);
    assert_eq!(s.mobility.rope, Some(3));
    assert!(s.commands().is_empty());
    let mut invalid = s.mobility.clone();
    for id in [1, 2, 99] {
        invalid.rope = Some(id);
        assert!(!invalid.valid(&s.mission, s.mode));
    }
    let mut s = reload(&s);
    s.key('J').unwrap();
    shows(&s, &[("목줄을 달았습니다.", "Leash attached.")]);
    assert_eq!(s.commands(), "_6]j");
    s.replay("_6").unwrap();
    actions(&s, "jke");
    shows(
        &s,
        &[
            ("목줄 착용 #3", "Leashed #3"),
            ("K 묶기", "K Tie"),
            ("E 이끌기", "E Lead"),
        ],
    );
    s.key('k').unwrap();
    shows(&s, &[("동물을 묶었습니다.", "Pet tied.")]);
    s.replay("_6").unwrap();
    actions(&s, "ke");
    shows(&s, &[("묶임 #3", "Tied #3"), ("K 풀어주기", "K Untie")]);
    assert!(s.key('j').is_err());
    assert_eq!(s.commands(), "_6]j_6k");
    let mut s = reload(&s);
    s.key('k').unwrap();
    shows(&s, &[("동물을 풀어줬습니다.", "Pet untied.")]);
    s.replay("_6e").unwrap();
    shows(&s, &[("동물을 이끕니다.", "Leading your pet.")]);
    s.replay("_6").unwrap();
    shows(
        &s,
        &[
            ("이끄는 중 #3", "Leading #3"),
            ("E 이끌기 중단", "E Stop leading"),
        ],
    );
    s.key('e').unwrap();
    shows(
        &s,
        &[("동물 이끌기를 중단했습니다.", "Stopped leading your pet.")],
    );
    s.replay("_6j").unwrap();
    shows(&s, &[("목줄을 벗겼습니다.", "Leash removed.")]);
    assert_eq!(s.mission.world.elapsed_moves(), 0);
    assert_eq!(s.commands(), "_6]j_6k_6k_6e_6e_6j");
    let mut replay = Session::new(initial);
    replay.replay(s.commands()).unwrap();
    let (data, _) = populated_catalog();
    assert_eq!(
        checkpoint::encode(data, &s).unwrap(),
        checkpoint::encode(data, &replay).unwrap()
    );
    assert_eq!(
        s.mission
            .world
            .item_id(s.mission.world.instance(3).unwrap().kind),
        "rope_6_plastic"
    );
}

/// A friendly non-pet must never inherit the first dog's rope. A pet
/// horse still exposes food, tack and the footer after a rejected action.
#[test]
fn changing_direction_clears_the_rope_and_preserves_mount_controls() {
    let mut s = pen("direction", Start::default());
    s.replay("_6]2").unwrap();
    actions(&s, "");
    assert_eq!(s.mobility.rope, None);
    assert!(s.key('j').is_err());
    s.key('4').unwrap();
    actions(&s, "j[]");
    assert!(s.key('k').is_err());
    shows(
        &s,
        &[
            ("J 목줄 달기", "J Attach leash"),
            ("총중량", "Load"),
            ("H 생존 1 필요", "H Survival 1 needed"),
            ("현재 위치와 자세", "Cannot do that"),
        ],
    );
    s.replay("6]_").unwrap();
    assert_eq!(s.mode, Mode::Move);
    assert_eq!(s.mobility.rope, None);
    assert!(s.commands().is_empty());
    assert_eq!(s.mission.world.elapsed_moves(), 0);
}

/// A tied pet loaded from BN can be led directly. Its original rope enters
/// the inventory once when removed, even across a checkpoint.
#[test]
fn leading_a_tied_pet_releases_the_tether_without_losing_its_rope() {
    let mut s = pen("native", Start::default());
    s.replay("_7").unwrap();
    actions(&s, "ke");
    shows(
        &s,
        &[
            ("묶임 · 원래 목줄", "Tied · Original leash"),
            ("Rye", "Rye"),
        ],
    );
    s.key('e').unwrap();
    let mut s = reload(&s);
    s.replay("_7").unwrap();
    shows(
        &s,
        &[
            ("이끄는 중 · 원래 목줄", "Leading · Original leash"),
            ("E 이끌기 중단", "E Stop leading"),
        ],
    );
    s.key('j').unwrap();
    let s = reload(&s);
    let world = &s.mission.world;
    assert_eq!(
        world
            .instances()
            .filter(|m| m.position.is_none() && world.item_id(m.kind) == "rope_6")
            .count(),
        2
    );
    assert_eq!(world.elapsed_moves(), 0);
}

/// Keep the reserved keys inert on a v182 campaign. Browsing the old
/// movement menu cannot create a rope selection or change the world.
#[test]
fn older_movement_menus_never_offer_a_pet_leash() {
    let mut s = pen(
        "legacy",
        Start {
            campaign_rules: CampaignRules::NativeAnimalFollowers,
            ..Start::default()
        },
    );
    s.replay("_6").unwrap();
    actions(&s, "");
    for key in "jke[]".chars() {
        assert!(s.key(key).is_err());
    }
    assert!(s.commands().is_empty());
    assert_eq!(s.mission.world.elapsed_moves(), 0);
}
