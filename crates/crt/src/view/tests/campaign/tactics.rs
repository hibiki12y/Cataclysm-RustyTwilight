//! Exercise the ordinary session input, timing and replay against the BN
//! catalog. Only spatial layout and starting equipment are fixed here.

mod corpses;

use super::*;
use crate::controls::{TacticsMenu, TacticsPage};

fn dojo(items: &[&str], enemy: bool) -> Mission<'static> {
    let hall = serde_json::json!({"rows":vec![".".repeat(24);24],"fill_ter":"t_floor"});
    dojo_on(hall, items, enemy)
}

fn dojo_on(map: serde_json::Value, items: &[&str], enemy: bool) -> Mission<'static> {
    dojo_in(None, map, items, enemy)
}

/// The dojo of a game that has `wave` from before its lifecycle.
fn dojo_in(
    wave: Option<crt_core::Wave>,
    map: serde_json::Value,
    items: &[&str],
    enemy: bool,
) -> Mission<'static> {
    let mut game = campaign(None).mission;
    let (data, _) = populated_catalog();
    let spec: MapSpec = serde_json::from_value(map).unwrap();
    let mut world = World::new(spec.build(data).unwrap(), Point { x: 10, y: 10 }).unwrap();
    world
        .set_survivor(Survivor {
            strength: 20,
            dexterity: if enemy { 2 } else { 20 },
            melee: 10,
            ..Survivor::new(data)
        })
        .unwrap();
    world.enable_injuries().unwrap();
    world.seed_combat(42);
    world.enable_combat().unwrap();
    world.enable_monster_tactics().unwrap();
    if let Some(wave) = wave {
        world.enable_wave(wave).unwrap();
    }
    world.enable_lifecycle(42).unwrap();
    world.enable_martial_arts(7, &["style_karate"]).unwrap();
    for &name in items {
        world
            .give_starting_item(data.item_kind(name).unwrap())
            .unwrap();
    }
    if enemy {
        world
            .spawn_monster(Point { x: 11, y: 10 }, "mon_zombie")
            .unwrap();
    }
    game.world = world;
    game
}

fn state(world: &World) -> serde_json::Value {
    serde_json::to_value(world.snapshot().unwrap()).unwrap()
}

/// Open BN's style picker through the client. A new shelter survivor should
/// see both current combat ratings and the highlighted style's description
/// before spending a move or making a choice.
#[test]
fn style_picker_shows_live_ratings_and_the_default_style() {
    use crate::client::{
        tests::{shelter, Table},
        Command,
    };

    let mut game = shelter();
    let mut table = Table::new(&game);
    table.done(
        Command::Action {
            id: "pick_style".into(),
        },
        &mut game,
    );
    screens(&game, |lang, screen| {
        let world = &game.mission.world;
        for label in [
            lang.text("무술 선택", "Select a style.").to_string(),
            format!(
                "{} {:3}",
                lang.text("기본 맨손 피해:", "Base empty-handed damage:"),
                world.empty_hand_base_damage()
            ),
            format!(
                "{} {:4.1}",
                lang.text("유효 회피 수치:", "Effective dodge rating:"),
                world.effective_dodge()
            ),
            lang.text("맨손 유지 (꺼짐)", "Keep hands free (off)")
                .to_string(),
            "F1".to_string(),
        ] {
            assert!(screen.contains(&label), "{label}\n{screen}");
        }
        if !lang.korean() {
            assert!(
                screen.contains("Not a martial art, this is just plain old"),
                "{screen}"
            );
        }
    });
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert!(game.commands().is_empty());
}

/// Opening style details must not choose the highlighted style. Close the
/// details with Esc, toggle hands-free and replay only the preference change.
#[test]
fn style_details_leave_the_choice_alone_and_hands_free_replays() {
    use crate::client::{
        tests::{assert_same, shelter, Table},
        Command, Input,
    };
    let mut game = shelter();
    let mut desk = Table::new(&game);
    let open = Command::Action {
        id: "pick_style".into(),
    };
    desk.done(open.clone(), &mut game);
    desk.press(Input::Down, &mut game);
    let row = game.tactics.index;
    assert_eq!(row, 1);
    desk.press(Input::Char('i'), &mut game);
    assert!(game.tactics.style_info);
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("무술 정보", "Style details")),
            "{screen}"
        );
    });
    desk.press(Input::Esc, &mut game);
    assert_eq!(game.mode, crate::controls::Mode::Tactics);
    assert!(!game.tactics.style_info);
    assert_eq!(game.tactics.index, row);
    assert!(game.commands().is_empty());
    desk.press(Input::Char('h'), &mut game);
    assert!(game.mission.world.keep_hands_free());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert_eq!(game.commands(), "@sh");
    let mut copy = shelter();
    copy.replay(game.commands()).unwrap();
    assert_same(&game, &copy, "hands free");
    desk.done(open, &mut game);
    assert_eq!(game.tactics.index, 0);
    desk.press(Input::Char('h'), &mut game);
    assert!(!game.mission.world.keep_hands_free());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
}

/// Browse two identical riot shields and switch the worn one to the other
/// arm. Only that copy shows interception odds. At strength one the shelter
/// hammer also checks the two-handed warning in both equipment orders.
#[test]
fn riot_shield_details_follow_the_worn_copy() {
    let (data, maps) = populated_catalog();
    let start = Start {
        campaign: true,
        seed: Some(42),
        survivor: Some(Survivor {
            strength: 1,
            ..Survivor::new(data)
        }),
        shelter_item: Some("shield_riot"),
        ..Default::default()
    };
    let mut s = Session::new(start.build(data, Some(maps)).unwrap());
    s.replay("w;12e;12").unwrap();
    let worn = |s: &Session, side| {
        screens(s, |lang, screen| {
            let (parts, hands) = match side {
                Side::Left => (
                    lang.text("왼팔·왼손", "L arm/hand"),
                    lang.text("왼쪽 10  오른쪽 0", "L 10  R 0"),
                ),
                Side::Right => (
                    lang.text("오른팔·오른손", "R arm/hand"),
                    lang.text("왼쪽 0  오른쪽 10", "L 0  R 10"),
                ),
            };
            for label in [
                lang.text("> #12  진압 방패", "> #12  riot shield"),
                lang.text("피복률 100%", "Cover 100%"),
                lang.text(
                    "투사체 방어 상체 90%  다리 75%",
                    "Intercept torso 90%  leg 75%",
                ),
                lang.text(
                    "방패 옮기기   [ 왼쪽   ] 오른쪽",
                    "Move shield   [ left   ] right",
                ),
                parts,
                hands,
            ] {
                assert!(screen.contains(label), "{label}\n{screen}");
            }
        });
    };
    worn(&s, Side::Left);
    let before = s.mission.world.elapsed_moves();
    s.key('s').unwrap();
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("> #13  진압 방패", "> #13  riot shield")),
            "{screen}"
        );
        assert!(
            screen.contains(lang.text("한쪽 팔·손", "One arm/hand")),
            "{screen}"
        );
        assert!(
            !screen.contains(lang.text("투사체 방어", "Intercept")),
            "{screen}"
        );
    });
    s.key('w').unwrap();
    worn(&s, Side::Left);
    assert_eq!(s.mission.world.elapsed_moves(), before);
    s.replay("];12").unwrap();
    worn(&s, Side::Right);
    assert_eq!(s.mission.world.blocking_instance(), Some(12));

    for (keys, ko, en) in [
        (";;46", "방패를 먼저 벗으세요.", "Remove your shield first."),
        (
            ";12e;46e;12",
            "양손 무기를 먼저 넣으세요.",
            "Stow your two-handed weapon first.",
        ),
    ] {
        s.replay(keys).unwrap();
        screens(&s, |lang, screen| {
            assert!(
                screen.contains(lang.text("E 양손 무기·방패 충돌", "E hands busy")),
                "{screen}"
            );
            assert!(screen.contains(lang.text(ko, en)), "{screen}");
        });
        let before = s.mission.world.elapsed_moves();
        s.key('e').unwrap();
        assert_eq!(s.mission.last, Some((Outcome::HandsBusy, 0)));
        assert_eq!(s.mission.world.elapsed_moves(), before);
    }
}

/// Scrolling, changing tabs and invalid selections must leave time and
/// replay history untouched and show a useful bilingual prompt.
#[test]
fn threats_and_empty_manuals_are_free() {
    let mut session = Session::new(dojo(&[], true));
    session.key('@').unwrap();
    screens(&session, |lang, screen| {
        assert!(
            screen.contains(lang.text("전술 / 위협", "TACTICS / Threats")),
            "{screen}"
        );
        assert!(screen.contains(lang.text("붙잡기", "Grab")), "{screen}");
        assert!(screen.contains(lang.text("할퀴기", "Scratch")), "{screen}");
    });
    for _ in 0..5 {
        assert!(session.tactics.valid(&session.mission, session.mode));
        screens(&session, |_, _| {});
        session.key(']').unwrap();
    }
    session.key('[').unwrap();
    assert_eq!(session.tactics.page, TacticsPage::Manuals);
    assert!(session.key('.').is_err());
    screens(&session, |lang, screen| {
        assert!(
            screen.contains(lang.text("조건을 확인", "Action unavailable")),
            "{screen}"
        )
    });
    session.key('@').unwrap();
    assert_eq!(session.mode, Mode::Move);
    assert_eq!(session.mission.world.elapsed_moves(), 0);
    assert_eq!(session.commands(), "");
    let bad = serde_json::from_str::<TacticsMenu>(r#"{"page":"corpses","index":9}"#).unwrap();
    assert!(!bad.valid(&session.mission, Mode::Tactics));
}

/// Read a real manual, resume its learned style from a physical snapshot,
/// and replay a selected attack with the original weapon restrictions.
#[test]
fn a_carried_manual_teaches_a_replayable_attack() {
    let initial = dojo(&["manual_boxing", "bat"], false);
    let mut s = Session::new(initial.clone());
    s.replay("@m").unwrap();
    screens(&s, |lang, screen| {
        assert!(screen.contains("Boxing"), "{screen}");
        assert!(
            screen.contains(lang.text("학습 시간 10", "Study time 10")),
            "{screen}"
        );
    });
    s.key('.').unwrap();
    assert_eq!(s.mission.world.elapsed_moves(), 60_000);
    assert_eq!(TacticsMenu::manuals(&s.mission.world).len(), 1);
    assert!(s
        .mission
        .world
        .known_styles()
        .any(|v| v.id == "style_boxing"));
    let mut restored = initial.world.clone();
    restored
        .restore_snapshot(&s.mission.world.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(state(&restored), state(&s.mission.world));
    let n = s
        .mission
        .world
        .known_styles()
        .position(|v| v.id == "style_boxing")
        .unwrap()
        + 2;
    s.replay(&format!("@s{n}.")).unwrap();
    let n = s
        .mission
        .world
        .available_techniques()
        .position(|v| v.id == "tec_boxing_rapid")
        .unwrap()
        + 2;
    s.replay(&format!("@t{n}.")).unwrap();
    assert_eq!(
        s.mission.world.active_technique().unwrap().id,
        "tec_boxing_rapid"
    );
    assert_eq!(s.mission.world.elapsed_moves(), 60_000);
    let mut copy = Session::new(initial);
    copy.replay(s.commands()).unwrap();
    assert_eq!(state(&copy.mission.world), state(&s.mission.world));
    s.key('e').unwrap();
    assert!(s.mission.world.active_technique().is_none());
}

/// A live zombie can grab the player. Attempts cost time, and only a real
/// carried butcher tool may convert a reachable corpse into physical loot.
#[test]
fn escape_pulp_and_butcher_use_the_selected_body() {
    for equipped in [false, true] {
        let mut initial = dojo(if equipped { &["knife_butcher"] } else { &[] }, true);
        if equipped {
            let w = &mut initial.world;
            let kind = w.map().catalog().item_kind("greatclub_wood").unwrap();
            let weapon = w.give_starting_item(kind).unwrap();
            w.wield_starting_item(weapon).unwrap();
        }
        let mut s = Session::new(initial.clone());
        if !equipped {
            for _ in 0..12 {
                s.key('.').unwrap();
                if s.mission.world.grabbed() {
                    break;
                }
            }
            assert!(s.mission.world.grabbed());
            screens(&s, |lang, screen| {
                assert!(
                    screen.contains(lang.text("붙잡힘!", "Grabbed!")),
                    "{screen}"
                )
            });
            let before = s.mission.world.elapsed_moves();
            s.replay("@g").unwrap();
            assert!(s.mission.world.elapsed_moves() > before);
        }
        for _ in 0..20 {
            s.key('d').unwrap();
            if s.mission.world.monsters().is_empty() {
                break;
            }
        }
        assert_eq!(s.mission.world.corpses().count(), 1);
        s.replay("@c").unwrap();
        screens(&s, |lang, screen| {
            assert!(
                screen.contains(lang.text("시체", "Corpses"))
                    && screen.contains(lang.text("좀비", "Zombie")),
                "{screen}"
            )
        });
        if equipped {
            s.key('b').unwrap();
            assert_eq!(
                s.mission.world.corpses().count(),
                0,
                "{:?} HP {} injuries {:?}",
                s.mission.campaign.as_ref().unwrap().tactics_report,
                s.mission.world.hp(),
                s.mission.world.injuries()
            );
            assert!(
                s.mission
                    .campaign
                    .as_ref()
                    .unwrap()
                    .tactics_report
                    .unwrap()
                    .products
                    > 0
            );
        } else {
            let before = state(&s.mission.world);
            assert!(s.key('b').is_err());
            assert_eq!(before, state(&s.mission.world));
            s.key('x').unwrap();
            let body = s.mission.world.corpses().next().unwrap();
            assert!(body.pulped && body.revive_at.is_none());
        }
        let mut replay = Session::new(initial);
        replay.replay(s.commands()).unwrap();
        assert_eq!(state(&s.mission.world), state(&replay.mission.world));
    }
}

/// Report a real defensive counter without charging a second command, and
/// retain exactly the same exchanges when replayed from the initial state.
#[test]
fn defensive_counter_is_automatic() {
    let initial = dojo(&[], true);
    let mut session = Session::new(initial.clone());
    let n = session
        .mission
        .world
        .known_styles()
        .position(|s| s.id == "style_karate")
        .unwrap()
        + 2;
    session.replay(&format!("@s{n}.")).unwrap();
    for _ in 0..12 {
        session.key('.').unwrap();
        if session.mission.world.last_counter().is_some() {
            break;
        }
    }
    assert_eq!(
        session.mission.world.last_counter().unwrap().id,
        "tec_karate_counter"
    );
    screens(&session, |lang, screen| {
        assert!(screen.contains(lang.text("반격", "Counter")), "{screen}")
    });
    let mut same = Session::new(initial);
    same.replay(session.commands()).unwrap();
    assert_eq!(state(&same.mission.world), state(&session.mission.world));
}

/// A bleeding survivor can begin work with the right tool, but an injury
/// tick must leave the corpse and inventory intact if it interrupts the job.
#[test]
fn interrupted_harvest_preserves_body_and_yield() {
    let mut s = Session::new(dojo(&["knife_butcher"], true));
    for _ in 0..12 {
        s.key('.').unwrap();
        if s.mission.world.grabbed() {
            break;
        }
    }
    s.replay("@g").unwrap();
    for _ in 0..20 {
        s.key('d').unwrap();
        if s.mission.world.monsters().is_empty() {
            break;
        }
    }
    let w = &s.mission.world;
    let body = w.corpses().next().unwrap().clone();
    let gear = w.items_at(body.position).to_vec();
    s.replay("@cb").unwrap();
    let report = s.mission.campaign.as_ref().unwrap().tactics_report.unwrap();
    assert!(report.moves > 0 && !report.complete && report.products == 0);
    assert_eq!(s.mission.world.corpses().next(), Some(&body));
    assert_eq!(s.mission.world.items_at(body.position), gear);
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("작업 중단", "Interrupted")),
            "{screen}"
        )
    });
}

/// A saved mobility campaign must keep its original combat policy after
/// writing it in the current format, including its pre-tactics east route.
#[test]
fn a_mobility_campaign_does_not_gain_tactics_on_upgrade() {
    use crate::{checkpoint, mission::CampaignRules};
    let (data, maps) = populated_catalog();
    let start = Start {
        campaign: true,
        campaign_rules: CampaignRules::Mobility,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut session = Session::new(start.build(data, Some(maps)).unwrap());
    session.replay("aeddvag>>>>>>>d").unwrap();
    assert_eq!(session.mission.world.active_zone(), "frontier/1/0");
    let bytes = checkpoint::encode(data, &session).unwrap();
    let mut restored = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert!(!restored.mission.world.monster_tactics_enabled());
    assert!(!restored.mission.world.lifecycle_enabled());
    assert!(restored.key('@').is_err());
    restored.key('a').unwrap();
    session.key('a').unwrap();
    assert_eq!(
        state(&restored.mission.world),
        state(&session.mission.world)
    );
}

/// Inspect a real quarterstaff through both renderers, switch the chosen
/// reach attack, and verify an old campaign keeps its five original tabs.
#[test]
fn weapon_choices_show_clamped_ranges_and_bilingual_costs() {
    let mut game = dojo(&[], false);
    let mut old = Session::new(game.clone());
    old.replay("@").unwrap();
    assert!(old.key('w').is_err());
    let bad = serde_json::from_str::<TacticsMenu>(r#"{"page":"weapons"}"#).unwrap();
    assert!(!bad.valid(&old.mission, Mode::Tactics));
    let w = &mut game.world;
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_weapon_attacks().unwrap();
    let id = w
        .give_starting_item(w.map().catalog().item_kind("q_staff").unwrap())
        .unwrap();
    w.wield_starting_item(id).unwrap();
    let mut session = Session::new(game);
    session.replay("@w3").unwrap();
    screens(&session, |lang, screen| {
        for label in [
            lang.text("무기 공격", "Weapon attacks"),
            "BASH_REACH",
            lang.text("거리 2", "Range 2"),
            lang.text("예상 피해", "Est. damage"),
            lang.text("지구력", "Stamina"),
        ] {
            assert!(screen.contains(label), "{label} in {screen}");
        }
    });
    session.key('.').unwrap();
    assert_eq!(session.mission.world.elapsed_moves(), 0);
    assert_eq!(
        session.mission.world.selected_weapon_attack().unwrap().id,
        "BASH_REACH"
    );
    assert_eq!(session.commands(), "@w3.");
    session.replay("@w1.").unwrap();
    assert!(session.mission.world.selected_weapon_attack().is_none());
}

/// Open the normal threat panel after loading a native room. An attack
/// disabled in BN must not be advertised as ready in either translation.
/// Inspect ownership, equipment and debt, then change the selected BN
/// hand-in with the normal keys without paying a turn.
#[test]
fn native_threats_show_saved_speed_bleeding_and_disabled_attacks() {
    use serde_json::json;
    use std::fs;
    let (data, maps) = populated_catalog();
    let dir = std::env::temp_dir().join(format!("crt-threats-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::create_dir_all(dir.join("maps/0.0.0")).unwrap();
    let player = json!({"turn":43200,"player":{"name":"Explorer","id":1,"active_missions":[23,24],"abs_pos":[2,2,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,
        "effects":{"blind":{"12":{"bp":"num_bp","eff_type":"blind","duration":3,"intensity":1}},
            "invisibility":{"12":{"bp":"num_bp","eff_type":"invisibility","duration":8,"intensity":1}}}},
        "active_monsters":[{"typeid":"mon_zombie","pos_abs":[3,2,0],"hp":41,"speed":73,
            "effects":{"bleed":{"12":{"bp":"num_bp","eff_type":"bleed","duration":303,"intensity":2}},
                "blind":{"12":{"bp":"num_bp","eff_type":"blind","duration":5,"intensity":1}},
                "webbed":{"12":{"bp":"num_bp","eff_type":"webbed","duration":1,"intensity":2}},
                "stunned":{"12":{"bp":"num_bp","eff_type":"stunned","duration":7,"intensity":1}}},
            "special_attacks":{"GRAB":{"enabled":false,"cooldown":0},"bite":{"enabled":true,"cooldown":4}}}]});
    let path = dir.join("test.sav");
    fs::write(&path, format!("# version 30\n{player}")).unwrap();
    fs::write(
        dir.join("maps/0.0.0/0.0.0.map"),
        json!([{"version":30,"coordinates":[0,0,0],"terrain":[["t_floor",144]],
            "vehicles":[{"name":"Road bike","owner":"your_followers","type":"bicycle","posx":2,"posy":3,"faceDir":0,
            "parts":[{"id":"xlframe_vertical_2","base":{"typeid":"xlframe"},"mount_dx":0,"mount_dy":0}]}]}]).to_string(),
    )
    .unwrap();
    let east = json!([{"version":30,"coordinates":[2,0,0],"terrain":[["t_floor",144]],
        "furniture":[[1,1,"f_battery"]],"active_furniture":[[1,1],["battery",{"stored":734,"max_stored":10000}]]}]);
    fs::write(dir.join("maps/0.0.0/1.0.0.map"), east.to_string()).unwrap();
    let region = json!({"layers":vec![json!([["field",32400]]);21],
            "npcs":[{"name":"Neighbor","id":2,"abs_pos":[1,2,0],"my_fac":"no_faction","myclass":"NC_SCAVENGER",
                "attitude":1,"str_max":9,"chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR"},"inv":[],
                "op_of_u":{"owed":-321,"trust":9,"fear":-2},"weapon":{"typeid":"bat","damaged":2000},"worn":[{"typeid":"jacket_leather"}],
                "body":{"torso":{"hp_cur":43,"hp_max":87}}}]});
    fs::write(dir.join("o.0.0"), format!("# version 30\n{region}")).unwrap();
    let master = json!({"active_missions":[
        {"uid":23,"type_id":"MISSION_GET_ANTIBIOTICS","npc_id":2,"player_id":1,"status":"in_progress","deadline":44000},
        {"uid":24,"type_id":"MISSION_GET_DEPUTY_BADGE","npc_id":2,"player_id":1,"status":"in_progress","deadline":0}
    ]});
    fs::write(dir.join("master.gsav"), format!("# version 30\n{master}")).unwrap();
    let save = crt_core::BnSave::load_world(&path, data);
    fs::remove_dir_all(dir).unwrap();
    let save = save.unwrap();
    let mission = Start {
        campaign: true,
        seed: Some(42),
        bn_import: Some(&save),
        ..Default::default()
    }
    .build(data, Some(maps))
    .unwrap();
    let mut session = Session::new(mission);
    session.key('@').unwrap();
    screens(&session, |lang, screen| {
        for (ko, en) in [
            ("눈멂 3.00s", "Blind 3.00s"),
            ("투명 8.00s", "Invisible 8.00s"),
            ("눈멂 5.00s", "Blind 5.00s"),
            ("거미줄에 덮임 ×2", "Webbed ×2"),
            ("속도 73", "Speed 73"),
            ("출혈 ×2 303s", "Bleed ×2 303s"),
            ("기절함 7.00s", "Stunned 7.00s"),
            ("붙잡기 비활성", "Grab Disabled"),
            ("물기 4.00s", "Bite 4.00s"),
        ] {
            assert!(screen.contains(lang.text(ko, en)), "{screen}");
        }
    });
    session.key('@').unwrap();
    session.key('"').unwrap();
    screens(&session, |lang, screen| {
        for (ko, en) in [
            ("잔액 -321¢", "Credit -321¢"),
            ("무기 야구 방망이", "Weapon Bat"),
            ("착용 1", "Worn 1"),
            ("신뢰 +9", "Trust +9"),
            ("두려움 -2", "Fear -2"),
        ] {
            assert!(screen.contains(lang.text(ko, en)), "{screen}");
        }
    });
    session.key('m').unwrap();
    screens(&session, |lang, screen| {
        assert!(lang
            .actions(&session)
            .1
            .contains(&('n', lang.text("다음 의뢰", "Next mission"))));
        assert!(
            screen.contains(lang.text("N 다음 1/2", "N next 1/2")),
            "{screen}"
        );
        assert!(screen.contains("800.00s"), "{screen}");
    });
    session.key('n').unwrap();
    screens(&session, |lang, screen| {
        assert!(
            screen.contains(lang.text("N 다음 2/2", "N next 2/2")),
            "{screen}"
        );
        assert!(screen.contains("deputy badge"), "{screen}");
        assert!(!screen.contains("800.00s"), "{screen}");
    });
    session.key('"').unwrap();
    session.replay("|w*2").unwrap();
    screens(&session, |lang, screen| {
        for (ko, en) in [
            ("전력망 배선", "Grid wiring"),
            ("배선 연결", "Connect"),
            ("케이블 ×4", "Cable ×4"),
            ("전압계를 소지하세요.", "Carry a voltmeter."),
        ] {
            assert!(screen.contains(lang.text(ko, en)), "{screen}");
        }
        assert!(screen.contains("0/0 kJ"), "{screen}");
    });
    assert!(session.key('.').is_err());
    session.key('|').unwrap();
    session.key('$').unwrap();
    screens(&session, |lang, screen| {
        assert!(
            screen.contains(lang.text("소유 내 동료", "Owner Your Followers")),
            "{screen}"
        );
        assert!(screen.contains("Road bike"), "{screen}");
    });
    assert_eq!(session.mission.world.elapsed_moves(), 0);
}

/// Read a physical Capoeira manual and inspect the locked sweep in both
/// languages. Choosing it is free after a step, and a later step revives it.
#[test]
fn momentum_controls_the_sweep_in_the_live_technique_menu() {
    let mut initial = dojo(&["manual_capoeira"], false);
    let world = &mut initial.world;
    world.enable_advanced_tactics().unwrap();
    world.enable_combat_effects().unwrap();
    world.enable_weapon_attacks().unwrap();
    world.enable_martial_techniques().unwrap();
    let mut s = Session::new(initial.clone());
    s.replay("@m.").unwrap();
    let style = s
        .mission
        .world
        .known_styles()
        .position(|a| a.id == "style_capoeira")
        .unwrap()
        + 2;
    s.replay(&format!("@s{style}.")).unwrap();
    let index = |s: &Session| {
        s.mission
            .world
            .technique_choices()
            .position(|t| t.id == "tec_capoeira_sweepkick")
            .unwrap()
            + 2
    };
    s.replay(&format!("@t{}", index(&s))).unwrap();
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("조건 미충족  Sweep Kick", "Locked  Sweep Kick")),
            "{screen}"
        );
        assert!(
            screen.contains(lang.text("필요 효과 Capoeira Momentum", "Requires Capoeira Momentum")),
            "{screen}"
        );
    });
    let now = s.mission.world.elapsed_moves();
    assert!(s.key('.').is_err());
    assert_eq!(s.mission.world.elapsed_moves(), now);
    s.replay("@d").unwrap();
    s.replay(&format!("@t{}", index(&s))).unwrap();
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("공격  Sweep Kick", "Attack  Sweep Kick")),
            "{screen}"
        );
        assert!(
            screen.contains(lang.text("시간 75%", "Cost 75%")),
            "{screen}"
        );
    });
    s.replay("....@t").unwrap();
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("대기 중 Sweep Kick", "Inactive Sweep Kick")),
            "{screen}"
        );
    });
    s.replay("@a").unwrap();
    assert_eq!(
        s.mission.world.active_technique().unwrap().id,
        "tec_capoeira_sweepkick"
    );
    let mut replay = Session::new(initial);
    replay.replay(s.commands()).unwrap();
    assert_eq!(state(&s.mission.world), state(&replay.mission.world));
}

/// Select a style and the last technique row through live input. Returning to
/// manual or basic attacks must keep the same clock, hints and replay history.
#[test]
fn automatic_and_manual_techniques_share_the_live_menu() {
    let mut initial = dojo(&["manual_capoeira"], false);
    let w = &mut initial.world;
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_weapon_attacks().unwrap();
    w.enable_martial_techniques().unwrap();
    let old = initial.clone();
    initial.world.enable_martial_selection().unwrap();
    let mut s = Session::new(initial.clone());
    s.replay("@m.").unwrap();
    let style = s
        .mission
        .world
        .known_styles()
        .position(|a| a.id == "style_capoeira")
        .unwrap()
        + 2;
    s.replay(&format!("@s{style}.d@tk")).unwrap();
    let start = s.mission.world.elapsed_moves();
    assert_eq!(s.tactics.index + 1, s.tactics.len(&s.mission.world));
    assert!(s.tactics.valid(&s.mission, s.mode));
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("W 무기", "W weapons")),
            "{screen}"
        );
        assert!(lang
            .actions(&s)
            .1
            .contains(&('w', lang.text("무기 공격", "Weapons"))));
        assert!(
            screen.contains(lang.text("기술 자동 선택", "Auto technique")),
            "{screen}"
        );
        assert!(
            screen.contains(lang.text(
                "적중 후 조건과 가중치로 선택",
                "Weighted choice after a hit"
            )),
            "{screen}"
        );
        assert!(
            screen.contains(lang.text("마지막 행 자동 선택", "last row auto")),
            "{screen}"
        );
    });
    s.replay(".@t3").unwrap();
    assert!(s.mission.world.automatic_techniques());
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("기술 자동 선택", "Auto technique")),
            "{screen}"
        );
        assert!(
            screen.contains(lang.text("가중치 2", "Weight 2")),
            "{screen}"
        );
        assert!(screen.contains("Sweep Kick"), "{screen}");
        assert!(
            screen.contains(lang.text("시간 75%", "Cost 75%")),
            "{screen}"
        );
        assert!(
            screen.contains(lang.text("필요 효과 Capoeira Momentum", "Requires Capoeira Momentum")),
            "{screen}"
        );
    });
    s.key('.').unwrap();
    assert!(!s.mission.world.automatic_techniques());
    assert_eq!(
        s.mission.world.selected_technique().unwrap().id,
        "tec_capoeira_sweepkick"
    );
    s.replay("@tk.@t1.").unwrap();
    assert!(!s.mission.world.automatic_techniques());
    assert!(s.mission.world.selected_technique().is_none());
    assert_eq!(s.mission.world.elapsed_moves(), start);
    let mut replay = Session::new(initial);
    replay.replay(s.commands()).unwrap();
    assert_eq!(state(&s.mission.world), state(&replay.mission.world));
    let mut previous = Session::new(old);
    previous.replay("@tk").unwrap();
    assert_eq!(previous.tactics.index, 0);
    screens(&previous, |lang, screen| {
        assert!(!screen.contains(lang.text("기술 자동 선택", "Auto technique")))
    });
}

/// Show the trapped survivor's next control on both terminal sizes. The
/// tactics preview should be free, and G should spend exactly one action.
#[test]
fn web_status_shows_how_to_escape_in_both_languages() {
    let (data, maps) = populated_catalog();
    let start = Start {
        campaign: true,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        hazard: Some((crt_core::FieldKind::Web, 3)),
        ..Default::default()
    };
    let mut s = Session::new(start.build(data, Some(maps)).unwrap());
    let here = s.mission.world.player();
    let time = s.mission.world.elapsed_cost(100);
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("거미줄에 덮임 ×3", "Webbed ×3")),
            "{screen}"
        );
        assert!(screen.contains("@G"), "{screen}");
    });
    s.key('@').unwrap();
    screens(&s, |lang, screen| {
        for label in [
            lang.text("거미줄에 덮임 ×3", "Webbed ×3"),
            lang.text("속도 -30", "Speed -30"),
            lang.text("G 탈출 시도", "G attempt escape"),
        ] {
            assert!(screen.contains(label), "{screen}");
        }
    });
    assert_eq!(s.mission.world.elapsed_moves(), 0);
    s.key('g').unwrap();
    assert_eq!(s.mission.world.elapsed_moves(), u64::from(time));
    assert_eq!(s.mission.world.player(), here);
    assert_eq!(s.mission.world.webbed(), 0);
}

/// Start in a web beside a zombie and let time pass until it grabs the
/// survivor. The tactics page must name the grab beside the web, because
/// tearing the web alone does not free the survivor.
#[test]
fn a_web_does_not_hide_a_grab() {
    let mut game = dojo(&[], true);
    let w = &mut game.world;
    w.enable_environment(crt_core::Calendar::default(), 42)
        .unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    w.enable_web_fields().unwrap();
    w.add_field(w.player(), crt_core::FieldKind::Web, 3)
        .unwrap();
    w.finish_start_observation().unwrap();
    while !w.grabbed() {
        assert!(w.hp() > 0);
        w.advance_time(100).unwrap();
    }
    let mut s = Session::new(game);
    s.key('@').unwrap();
    shows(
        &s,
        &[
            ("거미줄에 덮임 ×3   속도 -30", "Webbed ×3   Speed -30"),
            ("붙잡힘 1", "Grabbed 1"),
            ("G 탈출 시도", "G attempt escape"),
        ],
    );
}

/// Pick the built-in kicking stance with a real knife equipped. Both the
/// style and weapon pages explain the override without advancing the clock.
#[test]
fn martial_stance_preserves_the_equipped_weapon() {
    let (data, maps) = populated_catalog();
    let start = Start {
        campaign: true,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        shelter_item: Some("knife_combat"),
        ..Default::default()
    };
    let initial = start.build(data, Some(maps)).unwrap();
    let mut session = Session::new(initial.clone());
    session.replay("w;12e").unwrap();
    let before = session.mission.world.elapsed_moves();
    let choice = session
        .mission
        .world
        .known_styles()
        .position(|s| s.id == "style_kicks")
        .unwrap()
        + 2;
    session.replay(&format!("@s{choice}")).unwrap();
    screens(&session, |lang, frame| {
        assert!(
            frame.contains(lang.text("무기를 든 채 맨손 공격", "Fight unarmed while wielding")),
            "{frame}"
        );
    });
    session.replay(".@w").unwrap();
    screens(&session, |lang, frame| {
        assert!(
            frame.contains(lang.text("인접 공격은 맨손으로", "Unarmed at close range")),
            "{frame}"
        );
    });
    let w = &session.mission.world;
    assert_eq!(w.weapon_instance(), Some(12));
    assert_eq!(w.attack_damage(), w.attack_damage_for(None));
    assert_eq!(w.elapsed_moves(), before);
    let mut replay = Session::new(initial);
    replay.replay(session.commands()).unwrap();
    assert_eq!(state(&replay.mission.world), state(w));
}

/// Select an effect across a long native list, checking every standard
/// viewport. Browsing and jumping between pages must leave the timer alone.
#[test]
fn native_modifiers_can_be_paged_without_spending_time() {
    let (data, maps) = populated_catalog();
    let mut player = serde_json::json!({"name":"Explorer", "str_max":8, "dex_max":8,
        "int_max":8, "per_max":8, "stamina":8000});
    for id in [
        "antitoxin",
        "badpoison",
        "drunk",
        "teargas",
        "meth",
        "glare",
        "shakes",
        "cig",
        "paralyzepoison",
        "blisters",
        "spores",
        "formication",
        "asthma",
    ] {
        player["effects"][id]["12"] =
            serde_json::json!({"bp":12,"eff_type":id,"duration":5,"intensity":1});
    }
    let raw = serde_json::json!({"turn":43200,"player":player});
    let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
    let mut session = Session::new(
        Start {
            campaign: true,
            seed: Some(42),
            bn_import: Some(&save),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    session.key('@').unwrap();
    screens(&session, |lang, screen| {
        assert!(
            screen.contains(lang.text("E 상태 효과 13", "E Effects 13")),
            "{screen}"
        );
        assert!(lang
            .actions(&session)
            .1
            .contains(&('e', lang.text("상태 효과", "Effects"))));
    });
    session.replay("e3").unwrap();
    screens(&session, |lang, screen| {
        let poisoned = lang.text("심각한 중독 ×1  5.00s", "Badly Poisoned ×1  5.00s");
        assert!(screen.contains(poisoned), "{screen}");
        assert!(
            screen.contains(lang.text("내성 적용", "Resisted")),
            "{screen}"
        );
        assert!(screen.contains(lang.text("힘-1", "STR-1")), "{screen}");
        assert!(
            screen.contains(lang.text("속도-10", "Speed-10")),
            "{screen}"
        );
    });
    screens(&session, |lang, screen| {
        assert!(screen.contains(lang.text("고통", "Pain")), "{screen}");
        assert!(
            screen.contains(lang.text("신체 피해", "Injury")),
            "{screen}"
        );
    });
    session.replay("e13").unwrap();
    screens(&session, |lang, screen| {
        let gas = lang.text("최루 가스 ×1  5.00s", "Tear gas ×1  5.00s");
        assert!(screen.contains(gas), "{screen}");
        assert!(
            screen.contains(lang.text("발생 가능 기침", "Possible Cough")),
            "{screen}"
        );
    });
    session.key(']').unwrap();
    assert_eq!(session.tactics.page, TacticsPage::Threats);
    session.key('[').unwrap();
    assert_eq!(session.tactics.page, TacticsPage::Effects);
    assert_eq!(session.mission.world.elapsed_moves(), 0);
}

/// All contact effect names render in both languages at 56x21 and 80x24 with
/// no raw id, hit and dodge penalties show on the Effects page, and an
/// orphaned grabbed span without a holder does not show the G escape hint.
#[test]
fn contact_effects_show_names_hit_dodge_and_no_escape_hint_without_holder() {
    use crt_core::Dose;
    let mut session = campaign(None);
    let w = &mut session.mission.world;
    for (id, part) in [
        ("venom_dmg", Some("arm_l")),
        ("venom_weaken", None),
        ("grabbed", Some("torso")),
        ("poison", None),
        ("badpoison", None),
        ("paralyzepoison", None),
        ("slimed", None),
        ("corroding", Some("arm_l")),
    ] {
        w.take_dose(Dose {
            id,
            seconds: 120,
            part,
            intensity: 0,
        })
        .unwrap();
    }
    session.replay("@e").unwrap();
    assert_eq!(session.tactics.page, TacticsPage::Effects);
    // Walk through all entries and collect every rendered line.
    let count = session.mission.world.native_modifiers().count();
    let expected = [
        ("venom_dmg", "중독된 상처", "Poisoned Wound"),
        ("venom_weaken", "약화독", "Weakening Poison"),
        ("grabbed", "붙잡힘", "Grabbed"),
        ("poison", "중독", "Poisoned"),
        ("badpoison", "심각한 중독", "Badly Poisoned"),
        ("paralyzepoison", "감속됨", "Slowed"),
        ("slimed", "끈적거림", "Slimed"),
        ("corroding", "부식", "Corroding"),
    ];
    for lang in [Language::Ko, Language::En] {
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let mut seen = String::new();
            for _ in 0..count {
                let page = sized_frame(&session, lang, cols, rows);
                assert!(
                    !page.contains(lang.text("G 탈출 시도", "G attempt escape")),
                    "{page}"
                );
                seen.push_str(&page);
                session.key('j').unwrap();
            }
            for (raw, ko, en) in expected {
                let name = lang.text(ko, en);
                assert!(seen.contains(name), "missing {name} in {seen}");
                assert!(!seen.contains(raw), "leaked {raw} in {seen}");
            }
            assert!(
                seen.contains(lang.text("명중-2", "Hit-2"))
                    && seen.contains(lang.text("회피-2", "Dodge-2")),
                "{seen}"
            );
        }
    }
}

/// An effect taken in a new campaign shows up where imported ones do. Take
/// one that helps and one that hurts, wait with the real key and reload. Both
/// languages must show the time that is left, and the page must end with it.
#[test]
fn effects_from_play_are_listed_in_a_new_campaign() {
    let mut session = campaign(None);
    let start = session.mission.world.clone();
    session.key('@').unwrap();
    screens(&session, |lang, screen| {
        assert!(
            !screen.contains(lang.text("상태 효과", "Effects")),
            "{screen}"
        );
    });
    session.key('@').unwrap();
    for (id, seconds) in [("paralyzepoison", 90), ("pkill1", 60)] {
        let dose = crt_core::Dose {
            id,
            seconds,
            intensity: 4,
            ..Default::default()
        };
        assert_eq!(
            session.mission.world.take_dose(dose).unwrap(),
            crt_core::DoseOutcome::Started
        );
    }
    session.mission.world.advance_time(2_000).unwrap();
    let saved = state(&session.mission.world);
    let mut world = start;
    world
        .restore_snapshot(
            &serde_json::from_value(saved.clone()).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    assert_eq!(state(&world), saved);
    session.mission.world = world;
    session.key('@').unwrap();
    shows(&session, &[("E 상태 효과 2", "E Effects 2")]);
    session.key('e').unwrap();
    shows(
        &session,
        &[
            ("감속됨 ×4  70.00s", "Slowed ×4  70.00s"),
            ("민첩-1", "DEX-1"),
            ("속도-20", "Speed-20"),
            ("전신", "Whole body"),
        ],
    );
    session.replay("2").unwrap();
    shows(
        &session,
        &[
            ("진통제 ×1  40.00s", "Painkillers ×1  40.00s"),
            ("발생 가능 진통", "Possible Pain relief"),
        ],
    );
    session.mission.world.advance_time(7_100).unwrap();
    assert_eq!(session.mission.world.native_modifiers().count(), 0);
    screens(&session, |lang, screen| {
        let gone = lang.text("진통제", "Painkillers");
        assert!(!screen.contains(gone), "{screen}");
    });
}

/// Learn each style from its manual and inspect the live technique page.
/// Snatch mentions the target. Toad Slam cannot be chosen as an attack.
#[test]
fn technique_checks_explain_the_target_and_counter_trigger() {
    for (book, style, tech, labels) in [
        (
            "manual_taekwondo",
            "style_taekwondo",
            "tec_taekwondo_disarm",
            [
                ("무장한 적 필요", "Requires an armed target"),
                ("맨손 공격으로 무기 빼앗기", "Snatch with an unarmed strike"),
            ],
        ),
        (
            "manual_toad",
            "style_toad",
            "tec_toad_critcounter",
            [
                ("치명타 반격", "Critical counter"),
                ("일반 반격에서 제외", "Unavailable on ordinary counters"),
            ],
        ),
    ] {
        let mut game = dojo(&[book], false);
        let w = &mut game.world;
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        w.enable_weapon_attacks().unwrap();
        w.enable_martial_techniques().unwrap();
        w.enable_martial_selection().unwrap();
        w.enable_equipment_blocks().unwrap();
        w.enable_martial_conditions().unwrap();
        w.enable_technique_checks().unwrap();
        let mut s = Session::new(game);
        s.replay("@m.").unwrap();
        let row = s
            .mission
            .world
            .known_styles()
            .position(|a| a.id == style)
            .unwrap()
            + 2;
        s.replay(&format!("@s{row}.")).unwrap();
        let before = s.mission.world.elapsed_moves();
        let choice = s
            .mission
            .world
            .technique_choices()
            .position(|t| t.id == tech)
            .unwrap()
            + 2;
        s.replay(&format!("@t{choice}")).unwrap();
        screens(&s, |lang, frame| {
            for (ko, en) in labels {
                assert!(frame.contains(lang.text(ko, en)), "{frame}");
            }
            assert!(!frame.contains("tec_debug_"), "{frame}");
        });
        if style == "style_toad" {
            assert!(s.key('.').is_err());
            assert!(s.mission.world.selected_technique().is_none());
        } else {
            s.key('.').unwrap();
            assert_eq!(s.mission.world.active_technique().unwrap().id, tech);
        }
        assert_eq!(s.mission.world.elapsed_moves(), before);
    }
}

/// Kill a huge boomer with a real key press and open the condition page. It
/// must name the blindness and the goo with their remaining seconds in both
/// languages, and the goo alone after the eyes clear.
#[test]
fn a_bile_burst_names_its_effects() {
    let mut game = dojo(&["nodachi"], false);
    let w = &mut game.world;
    w.enable_wave(crt_core::Wave::CURRENT).unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_death_effects().unwrap();
    w.wield_starting_item(1).unwrap();
    w.spawn_monster(Point { x: 11, y: 10 }, "mon_boomer_huge")
        .unwrap();
    // Any hit kills a boomer on its last hit point.
    let mut weak = state(w);
    weak["zones"][0]["monsters"][0]["hp"] = serde_json::json!(1);
    w.restore_snapshot(&serde_json::from_value(weak).unwrap(), |_| unreachable!())
        .unwrap();
    let mut s = Session::new(game);
    s.replay("d@").unwrap();
    assert!(s.mission.world.monsters().is_empty());
    shows(
        &s,
        &[
            ("담즙에 눈멂 2", "Bile blindness 2"),
            ("빛나는 점액 23", "Glowing goo 23"),
        ],
    );
    s.key('@').unwrap();
    s.mission.world.advance_time(2_500).unwrap();
    s.key('@').unwrap();
    shows(&s, &[("빛나는 점액 21", "Glowing goo 21")]);
    screens(&s, |lang, screen| {
        assert!(!screen.contains(lang.text("담즙에 눈멂", "Bile blindness")));
    });
}

/// A new game by day in a yard with an open hall in the west. Daylight does
/// not reach the far end of the hall. A resident stands beside the survivor
/// and a car behind them.
fn standoff(resident: &str) -> Mission<'static> {
    standoff_in(None, resident)
}

/// The same yard in a game that has `wave` from before its lifecycle.
fn standoff_in(wave: Option<crt_core::Wave>, resident: &str) -> Mission<'static> {
    standoff_at(false, wave, resident)
}

/// The yard at midnight, because by day the sun shines far under the roof. A
/// glowing portal beside the survivor shows them to a turret there, and is too
/// weak to show the turret.
fn dark_standoff(resident: &str) -> Mission<'static> {
    standoff_at(true, None, resident)
}

fn standoff_at(dark: bool, wave: Option<crt_core::Wave>, resident: &str) -> Mission<'static> {
    use crt_core::{community::CommunityCatalog, Calendar};
    let mut rows = vec![format!("{}{}", "h".repeat(8), ".".repeat(16)); 24];
    let mut calendar = Calendar::default();
    if dark {
        rows[11].replace_range(11..12, "p");
        calendar = Calendar::new(15, 0, 30).unwrap();
    }
    let map = serde_json::json!({
        "rows":rows,"fill_ter":"t_pavement",
        "terrain":{"h":"t_floor","p":"t_dimensional_portal"}
    });
    let mut game = dojo_in(wave, map, &[], false);
    let (data, _) = populated_catalog();
    let w = &mut game.world;
    w.enable_wave(wave.unwrap_or(crt_core::Wave::CURRENT))
        .unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_weapon_attacks().unwrap();
    w.enable_monster_guns().unwrap();
    w.enable_senses(calendar).unwrap();
    // A shot at the survivor asks for the height of a rider.
    w.enable_mobility(0).unwrap();
    w.enable_environment(calendar, 9).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    w.enable_web_fields().unwrap();
    w.enable_animal_mounts(175).unwrap();
    w.enable_vehicles(data.vehicle_catalog().unwrap(), calendar)
        .unwrap();
    let people = CommunityCatalog::load(data.source().unwrap()).unwrap();
    w.enable_community(&people).unwrap();
    w.spawn_npc(resident, Point { x: 11, y: 10 }).unwrap();
    w.spawn_vehicle("car", Point { x: 10, y: 18 }, Direction::East, 0)
        .unwrap();
    game
}

/// The English lines that the last action gives the message log.
fn blow_lines(s: &Session) -> Vec<String> {
    let news = crate::view::messages::news(s, true, false);
    news.iter()
        .map(|message| message.text(Language::En).to_owned())
        .collect()
}

/// Strike a bandit with a real key press. The map line and both pages of the
/// log name the resident, and the log says that such a blow needs no roll.
/// Residents roll their blows since the release after the pinned one.
#[test]
fn a_fight_with_a_resident_names_both_sides() {
    let pinned = crate::mission::CampaignRules::pinned().wave();
    let mut s = Session::new(standoff_in(pinned, "bandit"));
    let name = s.mission.world.npc(1).unwrap().name.clone();
    // The survivor is quick, so the bandit cannot answer every blow.
    for _ in 0..5 {
        s.key('d').unwrap();
        if s.mission.world.combat_report().unwrap().attacks.len() == 2 {
            break;
        }
    }
    // The message log names the bandit for its own blow too.
    let blows = blow_lines(&s);
    assert!(
        blows
            .iter()
            .any(|line| line.ends_with(&format!("HP  {name}"))),
        "{blows:?}"
    );
    screens(&s, |lang, screen| {
        let line = format!("{}  {name}", lang.text("명중", "Hit"));
        assert!(screen.contains(&line), "{line} missing in {screen}");
    });
    for (ko, en, roll) in [
        (
            format!("생존자 → {name}"),
            format!("You → {name}"),
            ("판정 없이 명중", "Always hits"),
        ),
        (
            format!("{name} → 생존자"),
            format!("{name} → You"),
            ("판정 없이 명중", "Always hits"),
        ),
    ] {
        s.key(if s.mode == Mode::Combat { ']' } else { '?' })
            .unwrap();
        screens(&s, |lang, screen| {
            assert!(screen.contains(lang.text(&ko, &en)), "{screen}");
            assert!(screen.contains(lang.text(roll.0, roll.1)), "{screen}");
        });
    }
}

/// A resident of this release rolls to hit like a monster: the combat page of
/// their blow shows both rolls, also when the screen is small or in Korean.
#[test]
fn the_blow_of_a_resident_shows_its_rolls() {
    let mut s = Session::new(standoff("bandit"));
    let blow = |s: &Session| {
        let log = s.mission.world.combat_report()?;
        let theirs =
            |a: &crt_core::AttackReport| matches!(a.attacker, crt_core::Combatant::Resident(_));
        log.attacks.iter().position(theirs)
    };
    let found = (0..10).find_map(|_| {
        s.key('d').unwrap();
        blow(&s)
    });
    let page = found.expect("the bandit answers");
    s.key('?').unwrap();
    for _ in 0..page {
        s.key(']').unwrap();
    }
    shows(&s, &[("명중 판정", "Attack roll")]);
}

/// A bandit can dodge the survivor, and a hit names the struck part. Strike in
/// new games until the last attack of an action is the survivor's, once with a
/// dodge or miss and once with a hit, and read the line under the map in both
/// languages and sizes.
#[test]
fn a_blow_at_a_resident_shows_a_dodge_or_the_part() {
    use crt_core::{Combatant, HitResult};
    let mut seen = [false; 2];
    for seed in 0..60 {
        let mut mission = standoff("bandit");
        mission.world.seed_combat(seed);
        let mut s = Session::new(mission);
        s.key('d').unwrap();
        let log = s.mission.world.combat_report().unwrap();
        let attack = log.attacks.last().unwrap().clone();
        if attack.attacker != Combatant::Player {
            continue;
        }
        let landed = attack.part.is_some();
        screens(&s, |lang, screen| {
            let tr = |ko, en| lang.text(ko, en);
            let wanted = match (attack.part, &attack.result) {
                (Some(part), _) => {
                    format!(
                        "{} 1   {}",
                        tr("공격 횟수", "Attacks"),
                        lang.body_part(part)
                    )
                }
                (None, HitResult::Dodge) => {
                    format!("{} 1   {}", tr("공격 횟수", "Attacks"), tr("회피", "Dodge"))
                }
                (None, _) => format!(
                    "{} 1   {}",
                    tr("공격 횟수", "Attacks"),
                    tr("빗나감", "Miss")
                ),
            };
            assert!(screen.contains(&wanted), "{wanted}: {screen}");
        });
        s.key('?').unwrap();
        screens(&s, |lang, screen| {
            assert!(!screen.contains(lang.text("판정 없이 명중", "Always hits")));
            assert!(screen.contains(lang.text("명중 판정", "Attack roll")));
        });
        seen[usize::from(landed)] = true;
        if seen == [true; 2] {
            return;
        }
    }
    panic!("{seen:?}");
}

/// A turret fires out of the dark end of the hall. The combat page and the
/// message log call it an unseen attacker. Take the mark off the same shot, and
/// both give its name, and the page the gun and place too. Give it a car as its
/// target, and the log names the car.
#[test]
fn an_unseen_shooter_stays_unknown_and_a_struck_car_is_named() {
    let mut game = dark_standoff("survivor_camper");
    let start = game.world.clone();
    let place = |w: &mut World<'static>| {
        w.spawn_monster(Point { x: 2, y: 10 }, "mon_turret_light")
            .unwrap();
    };
    place(&mut game.world);
    let find = |w: &World| {
        let log = w.combat_report()?;
        let hit = |a: &&crt_core::AttackReport| a.result == crt_core::HitResult::Hit;
        log.attacks.iter().find(hit).cloned()
    };
    let shot = (0..40)
        .find_map(|_| {
            game.world.advance_time(100).unwrap();
            find(&game.world)
        })
        .expect("a hit in forty turns");
    let damage = shot.damage[0].dealt;
    let gun = shot
        .trajectory
        .as_ref()
        .unwrap()
        .gun
        .clone()
        .unwrap()
        .weapon;
    // Keep only this shot of the burst.
    let mut saved = state(&game.world);
    saved["combat"]["report"]["attacks"] = serde_json::json!([shot]);
    let mut s = Session::new(game);
    s.key('?').unwrap();
    let mut open = |edit: &dyn Fn(&mut serde_json::Value)| {
        let mut save = saved.clone();
        edit(&mut save["combat"]["report"]["attacks"][0]);
        let mut w = start.clone();
        place(&mut w);
        w.restore_snapshot(&serde_json::from_value(save).unwrap(), |_| unreachable!())
            .unwrap();
        s.mission.world = w;
        let pages = std::cell::RefCell::default();
        screens(&s, |lang, screen| {
            let pages: &std::cell::RefCell<Vec<_>> = &pages;
            pages.borrow_mut().push((lang, screen.to_owned()));
        });
        pages.into_inner()
    };
    let show = |shot: &mut serde_json::Value| {
        let mark = shot.as_object_mut().unwrap().remove("unseen_attacker");
        assert_eq!(mark, Some(true.into()));
    };
    for (lang, page) in open(&show) {
        let path = lang.text("투사체 경로  (2,10)", "Shot path  (2,10)");
        for text in [path, "light turret", &gun] {
            assert!(page.contains(text), "{text} missing in {page}");
        }
    }
    // The log follows the same rule, also while another turret of the kind
    // stands beside the survivor in plain sight.
    let told = |edit: &dyn Fn(&mut serde_json::Value)| {
        let mut save = saved.clone();
        edit(&mut save["combat"]["report"]["attacks"][0]);
        let mut game = dark_standoff("survivor_camper");
        place(&mut game.world);
        game.world
            .restore_snapshot(&serde_json::from_value(save).unwrap(), |_| unreachable!())
            .unwrap();
        game.world
            .spawn_monster(Point { x: 12, y: 8 }, "mon_turret_light")
            .unwrap();
        blow_lines(&Session::new(game))
    };
    let lines = told(&|_| {});
    assert!(
        lines.iter().any(|l| l.ends_with("Unseen attacker")),
        "{lines:?}"
    );
    assert!(
        !lines.iter().any(|l| l.contains("light turret")),
        "{lines:?}"
    );
    let lines = told(&show);
    assert!(
        lines.iter().any(|l| l.ends_with("HP  light turret")),
        "{lines:?}"
    );
    // The same holds for the line of a special attack. Say that a zombie in
    // the dark bit, while another zombie stands in sight.
    let special = |unseen: bool| {
        let mut game = dark_standoff("survivor_camper");
        place(&mut game.world);
        let mut save = saved.clone();
        save["tactics"]["last"] = "bite".into();
        save["tactics"]["last_attacker"] = "mon_zombie".into();
        let blow = &mut save["combat"]["report"]["attacks"][0];
        blow["attacker"] = serde_json::json!({"monster":"mon_zombie"});
        blow["unseen_attacker"] = unseen.into();
        blow.as_object_mut().unwrap().remove("trajectory");
        game.world
            .restore_snapshot(&serde_json::from_value(save).unwrap(), |_| unreachable!())
            .unwrap();
        game.world
            .spawn_monster(Point { x: 12, y: 8 }, "mon_zombie")
            .unwrap();
        blow_lines(&Session::new(game))
    };
    let named = |lines: &[String]| lines.iter().any(|l| l.starts_with("Bite  "));
    let lines = special(false);
    assert!(named(&lines), "{lines:?}");
    let lines = special(true);
    assert!(!named(&lines), "{lines:?}");
    for (lang, page) in open(&|_| {}) {
        let line = lang.text("보이지 않는 공격자 → 생존자", "Unseen attacker → You");
        for text in [line, &damage.to_string()] {
            assert!(page.contains(text), "{text} missing in {page}");
        }
        for text in ["(2,10)", "light turret", &gun] {
            assert!(!page.contains(text), "{text} given away in {page}");
        }
    }
    for (lang, page) in open(&|shot| {
        shot["defender"] = serde_json::json!({"vehicle":1});
        shot["part"] = serde_json::Value::Null;
    }) {
        assert!(page.contains(lang.text("→ 자동차", "→ Car")), "{page}");
    }
}

/// Put every timed state on a monster beside the survivor and read the threat
/// page. Each name with its time must be there in full in both languages and
/// on both screen sizes, and the list must keep the monster itself.
#[test]
fn monster_states_are_named_in_full_on_the_threat_page() {
    use crt_core::MonsterCondition::{Blind, Corroding, Deaf, Paralyzed, Slimed};
    let mut session = campaign(None);
    let world = &mut session.mission.world;
    let here = world.player();
    let spot = crt_core::Direction::ALL
        .into_iter()
        .filter_map(|d| here.neighbor(d))
        .find(|&p| world.spawn_monster(p, "mon_zombie").is_ok())
        .unwrap();
    let slot = world
        .monsters()
        .iter()
        // Nothing has died, so the list position is the spawn slot.
        .position(|m| m.position == spot)
        .unwrap();
    for (kind, seconds, level) in [
        (Blind, 1_800, 0),
        (Deaf, 86_400, 0),
        (Paralyzed, 1_800, 20),
        (Slimed, 40, 0),
        (Corroding, 30, 0),
    ] {
        world.afflict_monster(slot, kind, seconds, level).unwrap();
    }
    world.bind_monster(slot, crt_core::Binding::Net).unwrap();
    session.key('@').unwrap();
    shows(
        &session,
        &[
            ("눈멂 1800.00s", "Blind 1800.00s"),
            ("귀먹음 86400.00s", "Deaf 86400.00s"),
            (
                "완전히 마비됨 ×20 1800.00s",
                "Totally Paralyzed ×20 1800.00s",
            ),
            ("끈적거림 40.00s", "Slimed 40.00s"),
            ("부식 ×5 30.00s", "Corroding ×5 30.00s"),
            ("묶임 (그물)", "Tied up (net)"),
            ("HP", "HP"),
        ],
    );
}

/// The survivor's own states carry names too, on the summary and the Effects
/// page.
#[test]
fn survivor_states_are_named_on_the_effects_page() {
    let mut session = campaign(None);
    for (id, seconds, intensity) in [
        ("paralyzepoison", 1_800, 20),
        ("deaf", 300, 0),
        ("corroding", 30, 0),
        ("teargas", 60, 1),
        ("blind", 90, 0),
    ] {
        session
            .mission
            .world
            .take_dose(crt_core::Dose {
                id,
                seconds,
                intensity,
                ..Default::default()
            })
            .unwrap();
    }
    session.key('@').unwrap();
    shows(
        &session,
        &[
            ("눈멂 91.00s", "Blind 91.00s"),
            (
                "완전히 마비됨 ×20 1800.00s",
                "Totally Paralyzed ×20 1800.00s",
            ),
        ],
    );
    session.key('e').unwrap();
    for (row, ko, en) in [
        (
            "1",
            "완전히 마비됨 ×20  1800.00s",
            "Totally Paralyzed ×20  1800.00s",
        ),
        ("2", "귀먹음 ×3  300.00s", "Deaf ×3  300.00s"),
        ("3", "부식 ×5  30.00s", "Corroding ×5  30.00s"),
        ("4", "최루 가스 ×1  60.00s", "Tear gas ×1  60.00s"),
        ("5", "눈멂 ×1  90.00s", "Blind ×1  90.00s"),
    ] {
        // E starts the row number again.
        session.replay(&format!("e{row}")).unwrap();
        shows(&session, &[(ko, en)]);
    }
}

/// Blindness has its own summary entry, so the Effects line of a survivor who
/// is only blind gives the count without saying it again.
#[test]
fn blindness_alone_is_not_named_twice() {
    let mut session = campaign(None);
    session
        .mission
        .world
        .take_dose(crt_core::Dose {
            id: "blind",
            seconds: 90,
            ..Default::default()
        })
        .unwrap();
    session.key('@').unwrap();
    shows(&session, &[("눈멂 91.00s", "Blind 91.00s")]);
    shows(&session, &[("E 상태 효과 1", "E Effects 1")]);
}

/// One effect on several body parts gives several rows. Each row must name its
/// part, so that the player does not have to choose every row to find it.
/// Import a poison on both arms and read the rows in both languages.
#[test]
fn an_effect_row_names_its_body_part() {
    let (data, maps) = populated_catalog();
    let mut player = serde_json::json!({"name":"Explorer", "str_max":8, "dex_max":8,
        "int_max":8, "per_max":8, "stamina":8000});
    for part in ["4", "5"] {
        player["effects"]["poison"][part] = serde_json::json!(
            {"bp":part.parse::<u8>().unwrap(),"eff_type":"poison","duration":5,"intensity":1});
    }
    let raw = serde_json::json!({"turn":43200,"player":player});
    let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
    let mut session = Session::new(
        Start {
            campaign: true,
            seed: Some(42),
            bn_import: Some(&save),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    session.replay("@e").unwrap();
    screens(&session, |lang, screen| {
        for part in [("왼팔", "L arm"), ("오른팔", "R arm")] {
            let row = format!(
                "{} ×1  {}  5.00s",
                lang.text("중독", "Poisoned"),
                lang.text(part.0, part.1)
            );
            assert!(screen.contains(&row), "{row}\n{screen}");
        }
    });
}

/// Butchering a person in a new game first asks: B records nothing and names
/// the key, Y cuts. The screens of both languages show the question and the
/// state of the body, the keys replay the same game, and a report that the
/// rules cannot make is refused. An earlier game asks nothing.
#[test]
fn a_human_body_asks_before_the_knife() {
    let hall = serde_json::json!({"rows":vec![".".repeat(24);24],"fill_ter":"t_floor"});
    let old = crt_core::Wave::of_release("0.209.0").unwrap();
    for wave in [crt_core::Wave::CURRENT, old] {
        let mut initial = dojo_in(Some(wave), hall.clone(), &["knife_butcher"], false);
        initial
            .world
            .spawn_monster(Point { x: 11, y: 10 }, "mon_feral_human_pipe")
            .unwrap();
        let mut s = Session::new(initial.clone());
        for _ in 0..40 {
            if s.mission.world.monsters().is_empty() {
                break;
            }
            s.key('d').unwrap();
        }
        assert_eq!(s.mission.world.corpses().count(), 1);
        s.replay("@c").unwrap();
        if wave == old {
            assert!(s.key('y').is_err());
            s.key('b').unwrap();
        } else {
            screens(&s, |lang, screen| {
                assert!(
                    screen.contains(lang.text("사람의 시체", "human remains")),
                    "{screen}"
                )
            });
            // B opens the list of ways to butcher and changes nothing.
            let before = state(&s.mission.world);
            s.key('b').unwrap();
            assert!(s.panel().is_some());
            assert!(s.key('.').is_err());
            assert_eq!(before, state(&s.mission.world));
            for language in [Language::Ko, Language::En] {
                for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
                    let screen = sized_frame(&s, language, cols, rows);
                    let question = language.text("우리와 동족인", "Would you dare");
                    assert!(screen.contains(question), "{screen}");
                }
            }
            s.key('y').unwrap();
            let w = &s.mission.world;
            assert_eq!(w.corpses().count(), 0);
            let meat = |it: &crt_core::ItemInstance| w.item_id(it.kind) == "human_flesh";
            assert!(w.instances().any(|it| meat(&it)));
            // The work tells its own result and writes no report.
            assert!(s
                .mission
                .campaign
                .as_ref()
                .unwrap()
                .tactics_report
                .is_none());
            let mut replay = Session::new(initial);
            replay.replay(s.commands()).unwrap();
            assert_eq!(state(&s.mission.world), state(&replay.mission.world));
            continue;
        }
        assert_eq!(s.mission.world.corpses().count(), 0);
        let report = s.mission.campaign.as_ref().unwrap().tactics_report.unwrap();
        assert!(report.complete && report.products > 0);
        assert!(!s.commands().contains('y'));
        let w = &s.mission.world;
        assert!(report.valid(w));
        let mut forged = report;
        forged.ruined = true;
        assert!(!forged.valid(w));
        let mut empty = report;
        empty.products = 0;
        assert!(!empty.valid(w));
        let mut replay = Session::new(initial);
        replay.replay(s.commands()).unwrap();
        assert_eq!(state(&s.mission.world), state(&replay.mission.world));
    }
}

/// What: internal `hallu` timers are excluded from the Tactics Effects count,
/// Effects page, action hints, and web character-sheet snapshot, while
/// player-facing `visuals` remains shown. Why: #352 leaked raw `hallu` in UI
/// lists. How: load BN saves with `hallu` + `visuals` and with `hallu` alone.
#[test]
fn hidden_hallu_timer_is_omitted_from_effects_ui() {
    let (data, maps) = populated_catalog();
    let build = |ids: &[&str]| {
        let mut player = serde_json::json!({"name":"Explorer", "str_max":8, "dex_max":8,
            "int_max":8, "per_max":8, "stamina":8000});
        for id in ids {
            player["effects"][*id]["12"] =
                serde_json::json!({"bp":12,"eff_type":id,"duration":5,"intensity":1});
        }
        let raw = serde_json::json!({"turn":43200,"player":player});
        let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
        Session::new(
            Start {
                campaign: true,
                seed: Some(42),
                bn_import: Some(&save),
                ..Default::default()
            }
            .build(data, Some(maps))
            .unwrap(),
        )
    };

    let mut mixed = build(&["hallu", "visuals"]);
    mixed.key('@').unwrap();
    screens(&mixed, |lang, screen| {
        assert!(
            screen.contains(lang.text("E 상태 효과 1", "E Effects 1")),
            "{screen}"
        );
        assert!(!screen.contains("hallu"), "{screen}");
        assert!(lang
            .actions(&mixed)
            .1
            .contains(&('e', lang.text("상태 효과", "Effects"))));
    });
    mixed.replay("e").unwrap();
    screens(&mixed, |lang, screen| {
        assert!(
            screen.contains(lang.text("환각", "Hallucinating")),
            "{screen}"
        );
        assert!(!screen.contains("hallu"), "{screen}");
    });
    mixed.mode = crate::controls::Mode::Character;
    let sheet_en = crate::view::snapshot::Snapshot::for_web(
        &mixed,
        crate::client::status::Status::default(),
        Language::En,
    )
    .character_sheet
    .unwrap();
    assert_eq!(sheet_en.effects.len(), 1, "{:?}", sheet_en.effects);
    assert!(
        sheet_en.effects[0].name == "Hallucinating",
        "{:?}",
        sheet_en.effects
    );

    let mut only_hallu = build(&["hallu"]);
    only_hallu.key('@').unwrap();
    screens(&only_hallu, |lang, screen| {
        assert!(
            !screen.contains(lang.text("E 상태 효과", "E Effects")),
            "{screen}"
        );
        assert!(!lang.actions(&only_hallu).1.iter().any(|(k, _)| *k == 'e'));
    });
    only_hallu.mode = crate::controls::Mode::Character;
    let sheet_empty = crate::view::snapshot::Snapshot::for_web(
        &only_hallu,
        crate::client::status::Status::default(),
        Language::En,
    )
    .character_sheet
    .unwrap();
    assert!(sheet_empty.effects.is_empty(), "{:?}", sheet_empty.effects);
}
