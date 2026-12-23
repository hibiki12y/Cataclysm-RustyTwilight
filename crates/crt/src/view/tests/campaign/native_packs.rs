use super::*;
use crate::mission::CampaignRules;
use crt_core::{community::CatOutcome, Direction};
use serde_json::json;
use std::fs;

#[derive(Debug)]
enum Loadout {
    Empty,
    Backpack,
    AssignedCat,
    CagedCat,
}

/// The giver offers one job. The only saved forest is 16 tiles away
/// and the only Isherwood cabin is 11 tiles away. Each has four submaps.
fn pack_session(job: &str, complete: bool, loadout: Loadout) -> Session<'static> {
    pack_for_rules(job, complete, loadout, CampaignRules::default())
}

fn pack_for_rules(
    job: &str,
    complete: bool,
    loadout: Loadout,
    campaign_rules: CampaignRules,
) -> Session<'static> {
    let (data, _) = populated_catalog();
    let dir = std::env::temp_dir().join(format!(
        "crt-offer-{job}-{complete}-{loadout:?}-{campaign_rules:?}-{}",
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
    if matches!(loadout, Loadout::AssignedCat | Loadout::CagedCat) {
        source["player"]["active_missions"] = json!([7]);
        source["player"]["inv"] = json!([{"typeid":"chicken_cage"}]);
        if matches!(loadout, Loadout::CagedCat) {
            source["player"]["abs_pos"] = json!([2683, 2421, 0]);
            let cat = json!({"typeid":"mon_cat","mission_id":7,"pos_abs":[2684,2422,0],
                "hp":9,"speed":150,"friendly":0,"dead":false,"inv":[],
                "special_attacks":{"scratch":{"cooldown":0,"enabled":true}}});
            source["player"]["inv"].as_array_mut().unwrap().push(json!({
                "typeid":"chicken_cage","item_vars":{"contained_json":cat.to_string(),
                "contained_name":"shorthair cat","name":"chicken cage holding shorthair cat",
                "weight":"4250000"}}));
            source["player"]["inv"]
                .as_array_mut()
                .unwrap()
                .push(json!({"typeid":"hacksaw"}));
        }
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
        if matches!(loadout, Loadout::AssignedCat) && x == 111 {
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
    imported_campaign(
        save.unwrap(),
        Start {
            campaign_rules,
            ..Start::default()
        },
    )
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
    carry_cat_home(s, 3, 26);
}

/// The real BN mission already owns the cage and a pending submap spawn.
/// Reach the cabin and carry this cat home without accepting the job again.
#[test]
fn an_original_pending_cat_can_be_caught_and_returned() {
    let s = pack_session("MISSION_ISHERWOOD_CLAIRE_3", true, Loadout::AssignedCat);
    carry_cat_home(s, 2, 27);
}

/// Old saves keep automatic placement and the fixed one-turn cost. A
/// directed cursor introduced by a later build must fail validation.
#[test]
fn a_legacy_cage_keeps_its_original_controls_and_cost() {
    let mut s = pack_for_rules(
        "MISSION_ISHERWOOD_CLAIRE_3",
        true,
        Loadout::AssignedCat,
        CampaignRules::NativeCages,
    );
    s.replay(&"d".repeat(273)).unwrap();
    s.replay(&"s".repeat(10)).unwrap();
    s.replay("\"e").unwrap();
    assert!(!s.mission.choosing_cat_direction());
    let mut edited = s.community.clone();
    edited.cat_direction = Some(Direction::SouthEast);
    assert!(!edited.valid(&s.mission, s.mode));
    screens(&s, |lang, screen| {
        assert_eq!(
            lang.actions(&s).1,
            [('.', lang.text("고양이 포획", "Cage cat"))]
        );
        assert!(!screen.contains("1/10"), "{screen}");
    });
    s.replay(".").unwrap();
    assert_eq!(s.mission.world.elapsed_moves(), 28400);
    assert_eq!(s.mission.world.native_cat_cage(7), Some(2));
    assert!(s.mission.cat_report().is_none());
    assert!(s.mission.cat_action().is_none());
}

fn reload(s: &Session) -> Session<'static> {
    let (data, maps) = populated_catalog();
    let bytes = crate::checkpoint::encode(data, s).unwrap();
    let resumed = crate::checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(bytes, crate::checkpoint::encode(data, &resumed).unwrap());
    resumed
}

/// BN's cats hear the survivor and flee, so he has to corner the marked one
/// at the southern edge. `east` is how far from the cabin road that happens.
fn carry_cat_home(mut s: Session<'static>, escapes: u64, east: i32) {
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
    s.replay(&"s".repeat(11)).unwrap();
    s.replay(&"d".repeat(east as usize)).unwrap();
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
    shows(
        &s,
        &[
            (". 고양이 포획", ". Cage cat"),
            ("포획 확률 1/10", "Chance 1/10"),
            ("실패 100 이동력", "Escape 100 moves"),
        ],
    );
    screens(&s, |lang, _| {
        let actions = lang.actions(&s).1;
        assert!(actions.contains(&('.', lang.text("고양이 포획", "Cage cat"))));
        assert!(actions.contains(&('3', lang.text("남동쪽", "Southeast"))));
        assert!(!actions.iter().any(|(key, _)| *key == '6'));
    });
    s.replay("\"").unwrap();
    assert_eq!(s.mission.world.elapsed_moves(), before);
    assert_eq!(s.mission.world.native_cat_cage(7), None);
    for attempt in 1..=escapes {
        s.replay("\"e.").unwrap();
        shows(
            &s,
            &[
                ("고양이가 달아났습니다", "Cat escaped"),
                ("100 이동력", "100 moves"),
            ],
        );
        assert_eq!(s.mission.cat_report().unwrap().outcome, CatOutcome::Escaped);
        assert_eq!(s.mission.world.native_cat_cage(7), None);
        assert_eq!(s.mission.world.elapsed_moves(), before + 100 * attempt);
        s = reload(&s);
    }
    let paid = s.mission.world.elapsed_moves();
    let commands = s.commands().to_owned();
    s.replay("\"en").unwrap();
    assert_eq!(s.community_info()["cat_direction"], "south_east");
    let pending = s.community.clone();
    assert!(s.key('l').is_err());
    assert_eq!(s.community, pending);
    assert_eq!(s.commands(), commands);
    s = reload(&s);
    s.replay(".").unwrap();
    assert!(s.commands().ends_with("\"e3."));
    assert_eq!(s.mission.world.elapsed_moves(), paid);
    shows(
        &s,
        &[("고양이 포획 성공", "Cat captured"), ("닭장 #2", "Cage #2")],
    );
    let report = s.mission.cat_report().unwrap();
    assert_eq!(report.outcome, CatOutcome::Captured);
    assert_eq!(report.at, at);
    assert_eq!(report.one_in, Some(10));
    assert_eq!(crate::report(&s.mission)["cat_report"], json!(report));
    s = reload(&s);
    s.replay("m").unwrap();
    let cage = s.mission.world.native_cat_cage(7).unwrap();
    let label = format!("#{cage}");
    shows(
        &s,
        &[(&label, &label), ("의뢰인에게 복귀", "Return to the giver")],
    );
    screens(&s, |_, screen| assert!(!screen.contains("OMT"), "{screen}"));
    s.replay("m").unwrap();
    s.replay(&"w".repeat(11)).unwrap();
    s.replay(&"a".repeat((273 + east) as usize)).unwrap();
    s.replay("m").unwrap();
    shows(&s, &[("\" E . 방생", "\" E . Release cat")]);
    s.replay("m\"e").unwrap();
    shows(&s, &[(". 고양이 방생", ". Release cat")]);
    let mut invalid = s.community.clone();
    invalid.index = 1;
    assert!(invalid.restore(&s.mission, s.mode).is_err());
    let before_release = s.mission.world.elapsed_moves();
    let east = s.mission.world.player().neighbor(Direction::East).unwrap();
    let east_label = format!("({},{})", east.x, east.y);
    s.replay("l").unwrap();
    shows(
        &s,
        &[
            (&east_label, &east_label),
            ("E 기본 칸", "E default square"),
        ],
    );
    s.replay("e").unwrap();
    assert_eq!(s.community.cat_direction, None);
    s.replay("h.").unwrap();
    assert!(s.commands().ends_with("\"e4."));
    assert_eq!(s.mission.cat_report().unwrap().outcome, CatOutcome::Blocked);
    assert_eq!(s.mission.world.elapsed_moves(), before_release);
    assert_eq!(s.mission.world.native_cat_cage(7), Some(cage));
    shows(&s, &[("방생할 칸이 막혔습니다", "Release square blocked")]);
    s = reload(&s);
    s.replay("\"el.").unwrap();
    assert!(s.commands().ends_with("\"e6."));
    assert_eq!(s.mission.world.elapsed_moves(), before_release);
    assert_eq!(s.mission.world.native_cat_cage(7), None);
    shows(&s, &[("고양이 방생 완료", "Cat released")]);
    let report = s.mission.cat_report().unwrap();
    assert_eq!(report.outcome, CatOutcome::Released);
    assert_eq!(report.at, east);
    assert_eq!(s.mission.world.monsters()[0].position, east);
    s = reload(&s);
    s.replay("\"m").unwrap();
    shows(
        &s,
        &[(
            "고양이와 같은 구역 · 보고 가능",
            "Cat in this area · Report ready",
        )],
    );
    s.replay("c.").unwrap();
    assert!(s.mission.cat_report().is_none());
    assert_eq!(s.mission.community_report().unwrap().received, 1);
}

fn cannot_dismantle_full_cage(game: &mut Session) {
    screens(game, |lang, page| {
        assert!(!lang.actions(game).1.iter().any(|(key, _)| *key == 'z'));
        assert!(
            page.contains(lang.text("먼저 방생하세요.", "Release the cat before dismantling")),
            "{page}"
        );
    });
    let before = game.mission.world.elapsed_moves();
    assert!(game.key('z').is_err());
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert_eq!(game.mission.world.caged_cat(3), Some((7, 9)));
}

/// Bring an injured cat from a BN cage. Only the full carrier shows the
/// cat in either item list, even after a reload with the cage on the floor.
#[test]
fn an_imported_cat_stays_with_its_own_cage_until_release() {
    let (data, maps) = populated_catalog();
    let mut s = pack_session("MISSION_ISHERWOOD_CLAIRE_3", true, Loadout::CagedCat);
    let label = (
        "닭장에 고양이 있음 · HP 9 · 의뢰 #7",
        "Cat in cage · HP 9 · Mission #7",
    );
    s.replay("m").unwrap();
    shows(&s, &[("고양이 든 닭장 #3", "Cat in cage #3")]);
    s.replay("m;2").unwrap();
    screens(&s, |lang, page| {
        assert!(!page.contains(lang.text(label.0, label.1)), "{page}");
    });
    // A hacksaw makes the empty lookalike a valid disassembly target.
    let bytes = crate::checkpoint::encode(data, &s).unwrap();
    let mut spare = crate::checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    spare.replay("z").unwrap();
    assert!(spare.mission.world.instance(2).is_none());
    assert_eq!(spare.mission.world.caged_cat(3), Some((7, 9)));
    s.replay("s").unwrap();
    cannot_dismantle_full_cage(&mut s);
    shows(&s, &[label, ("고양이 1마리", "1 cat"), ("> #3", "> #3")]);
    assert_eq!(s.mission.world.elapsed_moves(), 0);
    s.replay(".m").unwrap();
    shows(
        &s,
        &[("고양이가 든 닭장 회수 #3", "Retrieve the cat in cage #3")],
    );
    s.replay("m,3").unwrap();
    shows(&s, &[label]);
    let bytes = crate::checkpoint::encode(data, &s).unwrap();
    let mut resumed = crate::checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    for game in [&mut s, &mut resumed] {
        shows(game, &[label]);
        cannot_dismantle_full_cage(game);
        let report = crate::report(&game.mission);
        let cages: Vec<_> = report["item_instances"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|it| it["id"] == "chicken_cage")
            .collect();
        assert_eq!(cages.len(), 2);
        assert!(cages
            .iter()
            .any(|it| it["instance"] == 2 && it.get("caged_cat").is_none()));
        assert!(cages.iter().any(|it| it["instance"] == 3
            && it["caged_cat"] == json!({"id":"mon_cat","native_uid":7,"hp":9})));
        game.replay(".").unwrap();
        game.replay(&"w".repeat(10)).unwrap();
        game.replay(&"a".repeat(273)).unwrap();
        game.replay("\"e.;3").unwrap();
        screens(game, |lang, page| {
            assert!(!page.contains(lang.text("고양이 1마리", "1 cat")), "{page}");
            assert!(!page.contains(lang.text(label.0, label.1)), "{page}");
        });
        let report = crate::report(&game.mission);
        assert!(report["item_instances"]
            .as_array()
            .unwrap()
            .iter()
            .all(|it| it.get("caged_cat").is_none()));
        assert_eq!(report["monsters"][0]["hp"], 9);
    }
    assert_eq!(
        crate::checkpoint::encode(data, &s).unwrap(),
        crate::checkpoint::encode(data, &resumed).unwrap()
    );
}
