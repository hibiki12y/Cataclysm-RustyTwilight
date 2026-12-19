//! Use real BN recipes and supplies in reach of the survivor. The menu,
//! controller and canonical action history must select the same physical work.

use super::*;

fn shelter() -> Session<'static> {
    campaign(None)
}

/// Filter to a basic carving recipe. The quantities, duration and product
/// ids from a two-stick batch must agree before, after and on replay.
#[test]
fn batch_selection_and_canonical_replay_use_the_same_recipe() {
    let mut game = shelter();
    let initial = game.mission.clone();
    game.replay("+/pointy_stick.]").unwrap();
    screens(&game, |lang, screen| {
        for label in [
            "pointy_stick",
            "×2   96.00s",
            "×2   stick",
            lang.text("제작 가능", "Ready to craft"),
            lang.text("일시 정지", "PAUSED"),
        ] {
            assert!(screen.contains(label), "{screen}");
        }
    });
    game.key('a').unwrap();
    screens(&game, |_, screen| {
        assert!(screen.contains("CUT 1"), "{screen}")
    });
    assert!(game.commands().is_empty());
    game.key('.').unwrap();
    let report = game.mission.craft_report().unwrap();
    assert_eq!(report.recipe, "pointy_stick");
    assert_eq!(report.produced.len(), 2);
    assert_eq!(game.mission.world.elapsed_moves(), 9_600);
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("제작 완료", "Crafted")),
            "{screen}"
        );
    });
    let mut replay = Session::new(initial);
    replay.replay(game.commands()).unwrap();
    assert_eq!(replay.mission.craft_report(), Some(report));
    assert_eq!(replay.commands(), game.commands());
}

/// Thirteen sticks take longer than one work interval. Verify that the
/// progress stays at the original site, then finish only the remaining time.
#[test]
fn pending_craft_can_only_finish_at_the_original_site() {
    let mut game = shelter();
    let initial = game.mission.clone();
    game.replay("+/pointy_stick.*13.").unwrap();
    let current = game.mission.world.current_craft().unwrap();
    assert_eq!((current.worked, current.remaining()), (60_000, 2_400));
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("+> 계속", "+> resume")),
            "{screen}"
        );
    });
    game.replay("d+").unwrap();
    assert!(game.key('>').is_err());
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("시작한 칸", "Return to the crafting site")),
            "{screen}"
        );
    });
    game.replay("+a+").unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("남은 작업 24.00s", "Remaining 24.00s")),
            "{screen}"
        );
        assert!(
            screen.contains(lang.text("X 작업 포기", "X abandon")),
            "{screen}"
        );
    });
    let before = game.mission.world.elapsed_moves();
    game.key('>').unwrap();
    assert_eq!(game.mission.world.elapsed_moves() - before, 2_400);
    assert!(game.mission.world.current_craft().is_none());
    let report = game.mission.craft_report().unwrap();
    assert_eq!(report.produced.len(), 13);
    let mut replay = Session::new(initial);
    replay.replay(game.commands()).unwrap();
    assert_eq!(replay.mission.craft_report(), Some(report));
}

/// Abandon a partly completed batch and select the same quantity again.
/// Full original time and available inputs distinguish cancellation from pause.
#[test]
fn abandoning_work_releases_the_ingredients_and_is_replayable() {
    let mut game = shelter();
    let initial = game.mission.clone();
    game.replay("+/pointy_stick.*13.+x").unwrap();
    assert!(game.mission.world.current_craft().is_none());
    assert_eq!(game.mission.world.elapsed_moves(), 60_000);
    let mut replay = Session::new(initial);
    replay.replay(game.commands()).unwrap();
    assert!(replay.mission.world.current_craft().is_none());
    game.replay("+/pointy_stick.*13").unwrap();
    screens(&game, |lang, screen| {
        assert!(screen.contains("624.00s"), "{screen}");
        assert!(
            screen.contains(lang.text("제작 가능", "Ready to craft")),
            "{screen}"
        );
    });
}

/// A blocked request spends no time. Long lists of alternative heat
/// sources must also leave the final boiling requirement accessible.
#[test]
fn missing_supplies_and_search_navigation_are_free() {
    let mut game = campaign(None);
    game.replay("+/water_clean.*100").unwrap();
    let before = frame(&game, Language::En);
    assert!(game.key('.').is_err());
    assert_eq!(frame(&game, Language::En), before);
    game.key('a').unwrap();
    screens(&game, |_, screen| {
        assert!(screen.contains("BOIL 1"), "{screen}");
    });
    game.replay("d/no_such_recipe.").unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("일치하는 제작법이 없습니다.", "No matching recipes.")),
            "{screen}"
        );
    });
    game.replay("/pointy_stick.jk+").unwrap();
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert!(game.commands().is_empty());
    assert!(game.crafting.valid(&game.mission, game.mode));
}

/// An unfinished quantity must never silently start a one-item batch.
/// Correct a mistyped amount and confirm that only the corrected work runs.
#[test]
fn direct_batch_input_waits_for_a_quantity_and_accepts_corrections() {
    let mut game = shelter();
    game.replay("+/pointy_stick.*").unwrap();
    assert!(game.key('.').is_err());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    game.replay("21\u{8}").unwrap();
    assert_eq!(game.crafting.batch, 2);
    assert!(game.crafting.valid(&game.mission, game.mode));
    game.key('.').unwrap();
    assert_eq!(game.mission.craft_report().unwrap().produced.len(), 2);
    assert!(game.commands().ends_with("*2."));
}

/// Select different real objects and check the context keys in both
/// languages, then ensure that the paid action replaces the old feedback.
#[test]
fn reading_and_dismantling_hints_describe_the_current_copy() {
    let mut game = shelter();
    game.replay(",56").unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("B 한 장 읽기", "B read a chapter")),
            "{screen}"
        )
    });
    game.replay("b").unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("독서", "Read")) && screen.contains("40 XP"),
            "{screen}"
        )
    });
    game.replay(",67").unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("Z 분해", "Z dismantle")),
            "{screen}"
        )
    });
    game.replay("z").unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("분해", "Dismantled")) && !screen.contains("40 XP"),
            "{screen}"
        )
    });
}

/// Select a worn bat and a newly sewn garment through both ordinary
/// item menus. Check the chance before payment and the resulting feedback.
#[test]
fn repair_preview_and_original_components_fit_the_item_menu() {
    let mut game = shelter();
    game.replay("aed").unwrap();
    for _ in 0..2 {
        assert_eq!(game.mission.world.damage_weapon(2), Some(false));
    }
    game.replay(";2").unwrap();
    screens(&game, |lang, screen| {
        for hint in [lang.text("M 수리", "M repair"), "0.0%", "5.4%", "splinter"] {
            assert!(screen.contains(hint), "{screen}");
        }
    });
    game.key('m').unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("수리 변화 없음", "No repair progress")),
            "{screen}"
        );
    });
    assert_eq!(game.mission.world.tool_charges(66), Some(45));

    let mut game = shelter();
    game.replay("+/loincloth..").unwrap();
    let id = game.mission.craft_report().unwrap().produced[0];
    game.replay(&format!(",{id}")).unwrap();
    screens(&game, |lang, screen| {
        for hint in [
            lang.text("제작할 때 쓴 재료", "original inputs"),
            lang.text("M 보강", "M reinforce"),
            "sewing_kit −1",
            "10.00s",
        ] {
            assert!(screen.contains(hint), "{hint}\n{screen}");
        }
    });
    game.key('z').unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("4 개 회수", "4 recovered")),
            "{screen}"
        );
    });
}

/// Preview a real hoodie in both minimum-size menus, then charge one
/// attempt. A neutral result must keep both copies at the original size.
#[test]
fn fitting_shows_risk_supplies_and_cost_before_spending_thread() {
    let (data, maps) = populated_catalog();
    let start = Start {
        campaign: true,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        shelter_item: Some("hoodie"),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    game.replay(",12").unwrap();
    screens(&game, |lang, screen| {
        for hint in [
            lang.text("M 맞춤", "M fit"),
            "0.0%",
            "7.4%",
            "rag×2",
            "12→6",
            "sewing_kit −1",
            "10.00s",
        ] {
            assert!(screen.contains(hint), "{hint}\n{screen}");
        }
    });
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert_eq!(game.mission.world.tool_charges(44), Some(50));
    game.key('m').unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("의복 변화 없음", "Garment unchanged")),
            "{screen}"
        );
    });
    assert_eq!(game.mission.world.elapsed_moves(), 1000);
    assert_eq!(game.mission.world.tool_charges(44), Some(49));
    for id in [12, 13] {
        assert_eq!(
            game.mission
                .world
                .armor_instance_stats(id)
                .unwrap()
                .encumbrance,
            12
        );
    }
}

/// The two size adjustments share the normal repair key. Inspect a worn
/// BN hoodie on both terminal sizes before spending thread and after success.
#[test]
fn a_mismatched_hoodie_shows_the_wearers_resize_action() {
    let (data, maps) = populated_catalog();
    for tiny in [true, false] {
        let mut raw = serde_json::json!({"turn":90062,"player":{"name":"Tailor","str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":7654,
            "skills":{"tailor":{"level":6}},"worn":[{"typeid":"hoodie","item_tags":["FIT"]}]}});
        if tiny {
            raw["player"]["mutations"] = serde_json::json!({"SMALL2":{}});
        } else {
            raw["player"]["worn"][0]["item_tags"] = serde_json::json!(["FIT", "UNDERSIZE"]);
        }
        let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
        let start = Start {
            campaign: true,
            seed: Some(388),
            bn_import: Some(&save),
            ..Default::default()
        };
        let mut game = Session::new(start.build(data, Some(maps)).unwrap());
        let id = game.mission.world.armor_instance().unwrap();
        game.replay(&format!(";{id}")).unwrap();
        screens(&game, |lang, screen| {
            let hints = if tiny {
                [
                    lang.text("M 줄이기", "M downsize"),
                    lang.text("너무 큼", "Too big"),
                    "12→6",
                ]
            } else {
                [
                    lang.text("M 늘리기", "M upsize"),
                    lang.text("너무 작음", "Too small"),
                    "18→6",
                ]
            };
            for hint in hints {
                assert!(screen.contains(hint), "{hint}\n{screen}");
            }
        });
        game.key('m').unwrap();
        screens(&game, |lang, screen| {
            let hint = if tiny {
                lang.text("작은 체형에 맞게 줄임", "Downsized")
            } else {
                lang.text("일반 치수로 늘림", "Upsized")
            };
            assert!(screen.contains(hint), "{hint}\n{screen}");
        });
        assert_eq!(
            game.mission
                .world
                .armor_instance_stats(id)
                .unwrap()
                .encumbrance,
            6
        );
    }
}

/// Inspect all three choices on the imported rifle. A blocked cleaning
/// must be free, while ejecting the casing records one replayable second.
#[test]
fn gun_maintenance_menu_shows_tools_and_preserves_live_rounds() {
    let (data, maps) = populated_catalog();
    let raw = serde_json::json!({"turn":90062,"player":{"name":"Ranger","str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":7654,
        "weapon":{"typeid":"m4a1","item_vars":{"dirt":"185"},"faults":["fault_gun_blackpowder","fault_gun_chamber_spent"],
        "contents":[{"typeid":"stanag30","contents":[{"typeid":"bp_223","charges":11}]}]}}});
    let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
    let start = Start {
        campaign: true,
        seed: Some(42),
        bn_import: Some(&save),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    let initial = game.mission.clone();
    let id = game.mission.world.weapon_instance().unwrap();
    game.replay(";/m4a1.").unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("L 총기 정비", "L Gun maintenance")),
            "{screen}"
        )
    });
    game.key('l').unwrap();
    screens(&game, |lang, screen| {
        for hint in [
            lang.text("탄피 배출", "Eject spent casing"),
            lang.text("흑색화약 세척과 윤활", "Clean blackpowder and lubricate"),
            lang.text("정비 가능", "Ready for maintenance"),
            "1.00s",
            "3300.00s",
        ] {
            assert!(screen.contains(hint), "{hint}\n{screen}");
        }
    });
    game.key('s').unwrap();
    screens(&game, |lang, screen| {
        for hint in [
            lang.text("정비 기술이 부족", "Insufficient maintenance skill"),
            lang.text("기계공학 1", "Mechanics 1"),
            lang.text("세척 후 윤활", "Requires lubrication"),
        ] {
            assert!(screen.contains(hint), "{hint}\n{screen}");
        }
    });
    game.key('a').unwrap();
    screens(&game, |_, screen| {
        assert!(screen.contains("SCREW 1"), "{screen}")
    });
    assert!(game.key('.').is_err());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert!(game.commands().is_empty());
    game.replay("w.").unwrap();
    assert_eq!(game.commands(), format!(";{id}l1."));
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("탄피 배출 완료", "Casing ejected")),
            "{screen}"
        )
    });
    let mut replay = Session::new(initial);
    replay.replay(game.commands()).unwrap();
    for world in [&game.mission.world, &replay.mission.world] {
        let condition = world.gun_condition(id).unwrap();
        assert!(condition.blackpowder && !condition.spent);
        assert_eq!(world.elapsed_moves(), 100);
        assert_eq!(world.wielded_ranged().unwrap().rounds, 11);
    }
}
