//! Use the shelter supplies from the loaded BN catalog. The same keys must
//! report the same servings, effects and remaining time in either language.

use super::*;
use crate::mission::CampaignRules;

/// Inspect the apple on the floor, eat it, then check the inventory and
/// a second food. The preview must match the meal and subsequent fullness.
#[test]
fn nearby_food_shows_effects_and_why_the_next_meal_is_blocked() {
    let mut game = campaign(None);
    game.replay(",/apple.").unwrap();
    shows(
        &game,
        &[
            ("! 먹기 2.50s", "! Eat 2.50s"),
            ("신선  515h 12m 남음", "Fresh  515h 12m left"),
            ("주변 3°C", "Ambient 3°C"),
            ("+95 kcal", "+95 kcal"),
            ("갈증 -3", "Thirst -3"),
            ("건강도 +1", "Health +1"),
            ("배부름 300s", "Full 300s"),
        ],
    );
    // A survivor who is not thirsty is asked before the water is wasted.
    let thirst = game.mission.world.needs().unwrap().thirst;
    game.replay("!.").unwrap();
    shows(&game, &[("사과(을)를 먹었습니다.", "You eat your apple.")]);
    assert_eq!(game.mission.world.needs().unwrap().thirst, thirst - 3);
    game.key('i').unwrap();
    shows(
        &game,
        &[
            ("소화 중 95 kcal", "Digesting 95 kcal"),
            ("배부름 298s", "Full 298s"),
            ("질병 없음", "No illness"),
            ("속도 감소 0", "Speed penalty 0"),
        ],
    );
    game.replay("i,/crackers.").unwrap();
    shows(&game, &[("포만 298s", "Too full 298s"), ("×8", "×8")]);
    screens(&game, |lang, screen| {
        assert!(!screen.contains(lang.text("! 먹기", "! Eat")), "{screen}");
    });
    game.replay(",~2,/crackers.").unwrap();
    shows(&game, &[("! 먹기", "! Eat"), ("+280 kcal", "+280 kcal")]);
}

/// A carried vessel supports both drinking and pouring. After one drink
/// both rows must reflect the five portions left in that very same vessel.
#[test]
fn drinking_from_a_carried_canteen_refreshes_both_quantities() {
    let mut game = campaign(None);
    game.replay("aeddva,/canteen..;/canteen.").unwrap();
    shows(
        &game,
        &[
            ("소지품", "CARRIED"),
            ("! 마시기 2.50s   ×6", "! Drink 2.50s   ×6"),
            ("갈증 -50", "Thirst -50"),
            ("장기 보관", "Shelf stable"),
            ("F 따르기 250ml", "F pour 250ml"),
        ],
    );
    let canteen = game
        .mission
        .world
        .instances()
        .find(|it| it.position.is_none() && game.mission.world.contents(it.id).is_some())
        .unwrap()
        .id;
    game.replay("!.").unwrap();
    shows(
        &game,
        &[("깨끗한 물(을)를 마십니다.", "You drink your clean water.")],
    );
    game.replay(&format!(";{canteen}")).unwrap();
    shows(
        &game,
        &[
            ("포만 297s   ×5", "Too full 297s   ×5"),
            ("깨끗한 물 ×5   1250/1500ml", "clean water ×5   1250/1500ml"),
        ],
    );
}

/// Add a perishable BN fish to the shelter. Waiting past its shelf life
/// adds the rot to the warnings about raw food. The meal stays possible.
#[test]
fn raw_fish_warns_about_parasites_and_about_rot_after_spoiling() {
    let (data, maps) = populated_catalog();
    let mut mission = Start {
        campaign: true,
        seed: Some(1),
        clock: crate::mission::ClockStart {
            day: Some(45),
            ..Default::default()
        },
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    }
    .build(data, Some(maps))
    .unwrap();
    let tile = mission.world.player().neighbor(Direction::North).unwrap();
    let id = mission.world.place_single_by_id(tile, "fish").unwrap();
    let mut game = Session::new(mission);
    game.replay(&format!(",{id}")).unwrap();
    shows(
        &game,
        &[
            ("신선  45h 57m 남음", "Fresh  45h 57m left"),
            ("주변 10°C", "Ambient 10°C"),
            ("+195 kcal", "+195 kcal"),
            ("날것", "Raw"),
            ("기생충 1/32", "Parasites 1/32"),
        ],
    );
    // Wait in the southeast corner. With this seed no zombie comes to a window
    // by day, where the sun shows it and WAIT_DANGER_INTERRUPT ends the wait.
    game.replay(&format!(",ssddd~7~75aaaww,{id}")).unwrap();
    shows(
        &game,
        &[
            ("부패", "Rotten"),
            ("! 먹기", "! Eat"),
            ("썩음", "Rotten"),
            ("건강 추세 -", "Health trend -"),
        ],
    );
}

/// Use a seed that rolls parasites on the first serving of raw fish. The
/// HUD and rest panel show illness, and the inventory identifies the cause.
#[test]
fn parasites_are_visible_after_a_risky_meal() {
    let mut mission = campaign(None).mission;
    mission.world.seed_combat(15);
    let tile = mission.world.player().neighbor(Direction::North).unwrap();
    let id = mission.world.place_single_by_id(tile, "fish").unwrap();
    let mut game = Session::new(mission);
    game.replay(&format!(",{id}!.")).unwrap();
    shows(&game, &[("질병", "Sick")]);
    game.key('~').unwrap();
    shows(&game, &[("질병", "Sick")]);
    game.replay("~i").unwrap();
    shows(&game, &[("기생충", "Parasites")]);
}

/// A one-hour wait builds fatigue. Switch to sleep, then request eight
/// hours and check that the clock and HUD show the actual early wake time.
#[test]
fn sleeping_shows_the_latest_wake_time_and_reports_early_recovery() {
    // The rules of the release before `sm-sleep`: sleep starts at once.
    let (data, maps) = populated_catalog();
    let start = Start {
        campaign: true,
        campaign_rules: CampaignRules::Wave(crt_core::Wave::of_release("0.208.0").unwrap()),
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    shows(
        &game,
        &[("17400 kcal", "17400 kcal"), ("갈증 0", "Thirst 0")],
    );
    game.replay("~3~").unwrap();
    shows(
        &game,
        &[
            ("갈증 12", "Thirst 12"),
            ("피로 12", "Fatigue 12"),
            ("Z 수면으로 전환", "Z switch to sleep"),
        ],
    );
    game.key('z').unwrap();
    shows(
        &game,
        &[
            ("Z 대기로 전환", "Z switch to wait"),
            ("수면 선택", "Sleep for"),
            ("기상 시각", "Wake by"),
            ("17:00:00", "17:00:00"),
        ],
    );
    game.key('8').unwrap();
    shows(
        &game,
        &[
            ("잠에서 깼습니다.", "Woke up."),
            ("09:30:00", "09:30:00"),
            ("피로 0", "Fatigue 0"),
        ],
    );
}

/// Five uninterrupted day waits exhaust the shelter survivor's water.
/// The final frame explains why the clock stopped before the last day ended.
#[test]
fn fatal_thirst_names_the_cause_and_keeps_restart_visible() {
    // With this seed no zombie comes to a window by day, where the sun shows it
    // and ends the wait.
    let (data, maps) = populated_catalog();
    let start = Start {
        campaign: true,
        // Pin pre-Wave-14 legacy evolution: under 0.221.0's BN 2.0x default a
        // zombie reaches the window before fatal dehydration interrupts ~7.
        campaign_rules: CampaignRules::Wave(crt_core::Wave::of_release("0.220.0").unwrap()),
        seed: Some(1),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    // Sleep debt drops the survivor into naps, and each nap ends its wait.
    game.replay(&format!("ssddd{}", "~7".repeat(12))).unwrap();
    let exact = game.mission.world.shows_exact_time();
    shows(
        &game,
        &[
            (
                "탈수로 사망했습니다. R 재시작",
                "Died of dehydration. R to restart.",
            ),
            if exact {
                ("12:00:00", "12:00:00")
            } else {
                ("한낮", "Midday")
            },
        ],
    );
}

/// A campaign restored with the original rules keeps its elapsed timer
/// and ordinary waits. It must never offer actions the save cannot replay.
#[test]
fn legacy_campaign_keeps_the_clock_without_metabolism_or_sleep() {
    let (data, maps) = populated_catalog();
    let start = Start {
        campaign: true,
        campaign_rules: CampaignRules::Original,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    for key in ["", "i", "i~"] {
        game.replay(key).unwrap();
        screens(&game, |lang, screen| {
            assert!(screen.contains("08:00:00"), "{screen}");
            for label in [
                "kcal",
                lang.text("갈증", "Thirst"),
                lang.text("수면", "sleep"),
            ] {
                assert!(!screen.contains(label), "{screen}");
            }
        });
    }
    assert!(game.key('z').is_err());
    game.key('1').unwrap();
    shows(&game, &[("60.00 s", "60.00 s"), ("08:01:00", "08:01:00")]);
}

/// Inspect imported milk and a rotten apple through normal inventory keys.
/// Both languages must identify the seal and warn about the spoiled serving.
#[test]
fn native_inventory_marks_a_preserving_seal_in_both_languages() {
    let (data, maps) = populated_catalog();
    let source = serde_json::json!({"turn":43200,"player":{"name":"Lin","str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,"worn":[{"typeid":"backpack"}],
        "inv":[{"typeid":"apple","rot":579600},{"typeid":"jar_glass_sealed",
        "contents":{"items":[{"typeid":"milk","charges":2,"rot":25200}]}}]}});
    let save = crt_core::BnSave::parse(&format!("# version 30\n{source}"), data).unwrap();
    let mut game = Session::new(
        Start {
            campaign: true,
            seed: Some(42),
            bn_import: Some(&save),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    game.replay(";/jar_glass_sealed.").unwrap();
    shows(
        &game,
        &[
            ("밀봉", "Sealed"),
            ("×2", "×2"),
            ("마시기", "Drink"),
            ("부패 중지", "Paused"),
        ],
    );
    game.replay(";;/apple.").unwrap();
    shows(&game, &[("부패", "Rotten"), ("썩음", "Rotten")]);
    game.key('!').unwrap();
    shows(
        &game,
        &[(
            "이건 푹 썩은데다 냄새도 지독합니다!",
            "This is rotten and smells awful!",
        )],
    );
    assert_eq!(game.mission.world.elapsed_moves(), 0);
}

/// A winter apple can still be eaten. Show the stopped countdown and the
/// below-freezing temperature in the real detail panel in both languages.
#[test]
fn frozen_apple_keeps_its_meal_action_and_displays_paused_rot() {
    let (data, maps) = populated_catalog();
    let mut game = Session::new(
        Start {
            campaign: true,
            seed: Some(42),
            clock: crate::mission::ClockStart {
                day: Some(105),
                ..Default::default()
            },
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    game.replay(",/apple.").unwrap();
    shows(
        &game,
        &[
            ("부패 중지", "Paused"),
            ("주변 -20°C", "Ambient -20°C"),
            ("! 먹기", "! Eat"),
        ],
    );
}

/// Follow a real pump draw in both languages. The source preview shows
/// the risk, the bottle shows the tablet cost, and treatment clears both.
#[test]
fn water_source_and_treatment_use_the_selected_bottle() {
    let (data, maps) = populated_catalog();
    let mut game = Session::new(
        Start {
            campaign: true,
            campaign_rules: crate::mission::CampaignRules::pinned(),
            seed: Some(24),
            shelter_item: Some("pur_tablets"),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    game.replay("aeddvawssssssssssssss;58!|4f").unwrap();
    shows(
        &game,
        &[("오염 확률 1/3", "Poison risk 1/3"), ("#58", "#58")],
    );
    game.replay(".;58").unwrap();
    shows(
        &game,
        &[("위험", "Unsafe"), ("Y 정수 #12 ×1", "Y purify #12 ×1")],
    );
    game.replay("y;58").unwrap();
    shows(&game, &[("깨끗한 물 ×2", "clean water ×2")]);
    screens(&game, |lang, screen| {
        assert!(
            !screen.contains(lang.text("Y 정수", "Y purify")),
            "{screen}"
        );
    });
}

/// Select the exact physical dose and then consume it. The inventory must
/// show its clock after charging the action in both terminal sizes.
#[test]
fn disease_preview_and_remaining_dose_fit_the_inventory() {
    let mut game = campaign(None);
    let tile = game
        .mission
        .world
        .player()
        .neighbor(Direction::North)
        .unwrap();
    let id = game
        .mission
        .world
        .place_single_by_id(tile, "strong_antibiotic")
        .unwrap();
    game.replay(&format!(",{id}")).unwrap();
    shows(
        &game,
        &[
            ("! 복용 2.50s", "! Take dose 2.50s"),
            ("항생제 +12시간 · 역행", "Antibiotic +12h · reverse"),
            ("건강도 -5", "Health -5"),
            ("×5", "×5"),
        ],
    );
    game.replay("!i").unwrap();
    shows(
        &game,
        &[
            ("강한 항생제 43198s", "Strong antibiotic 43198s"),
            ("건강도 -5", "Health -5"),
        ],
    );
}

/// A parasite warning should become a cure preview with the actual pain
/// range. Treatment restores the normal illness row after one serving.
#[test]
fn disease_cure_preview_follows_the_selected_parasite_treatment() {
    let mut game = campaign(None);
    game.mission.world.seed_combat(15);
    let tile = game
        .mission
        .world
        .player()
        .neighbor(Direction::North)
        .unwrap();
    let fish = game.mission.world.place_single_by_id(tile, "fish").unwrap();
    let drug = game
        .mission
        .world
        .place_single_by_id(tile, "antiparasitic")
        .unwrap();
    game.replay(&format!(",{fish}!.,{drug}")).unwrap();
    shows(
        &game,
        &[("기생충 제거 · 고통 +8~24", "Cure parasites · pain +8–24")],
    );
    game.replay("!i").unwrap();
    shows(&game, &[("질병 없음", "No illness")]);
}

/// Inspect the mixed infection, select the real tablet and check the meal
/// preview on both sides of treatment through normal inventory navigation.
#[test]
fn parasites_inventory_names_and_double_pain_fit_both_languages() {
    let (data, maps) = populated_catalog();
    let mut source = serde_json::json!({"turn":43199,"player":{"name":"Lin",
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,
        "worn":[{"typeid":"backpack"}],
        "inv":[{"typeid":"antiparasitic","charges":2},{"typeid":"apple"}]}});
    for id in ["tapeworm", "bloodworms", "brainworms", "paincysts"] {
        source["player"]["effects"][id]["12"] =
            serde_json::json!({"eff_type":id,"bp":12,"duration":1,"intensity":1});
    }
    let save = crt_core::BnSave::parse(&format!("# version 30\n{source}"), data).unwrap();
    let mut game = Session::new(
        Start {
            campaign: true,
            seed: Some(42),
            bn_import: Some(&save),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    game.key('i').unwrap();
    shows(
        &game,
        &[
            ("촌충", "Tapeworm"),
            ("혈액 기생충", "Bloodworms"),
            ("뇌 기생충", "Brainworms"),
            ("근육 낭종", "Pain cysts"),
        ],
    );
    game.replay("i;/apple.").unwrap();
    shows(&game, &[("+47 kcal", "+47 kcal")]);
    game.replay(";;/antiparasitic.").unwrap();
    shows(
        &game,
        &[("기생충 제거 · 고통 +16~48", "Cure parasites · pain +16–48")],
    );
    game.replay("!;/apple.").unwrap();
    shows(&game, &[("+95 kcal", "+95 kcal")]);
}

/// Import two medicines and a taste modifier. Compare the selected
/// powder's forecast with a real dose at and just above the power limit,
/// then check the next serving against the remaining power and morale.
#[test]
fn fungicide_taste_preview_follows_the_selected_pack_and_implant() {
    let (data, maps) = populated_catalog();
    for (powered, energy, paid) in [
        (false, 15001, false),
        (true, 15000, false),
        (true, 15001, true),
    ] {
        let raw = serde_json::json!({"turn":43200,"player":{
            "name":"Lin","str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,
            "worn":[{"typeid":"backpack"}],
            "inv":[{"typeid":"antifungal","charges":5},{"typeid":"fungicide","charges":400}],
            "my_bionics":[{"id":"bio_power_storage"},{"id":"bio_taste_blocker","powered":powered}],
            "power_level":format!("{energy} J"),"max_power_level":"100 kJ"
        }});
        let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
        let mut game = Session::new(
            Start {
                campaign: true,
                seed: Some(42),
                bn_import: Some(&save),
                ..Default::default()
            }
            .build(data, Some(maps))
            .unwrap(),
        );
        game.replay(";/antifungal.").unwrap();
        screens(&game, |lang, screen| {
            assert!(
                screen.contains("antifungal") && screen.contains("×5"),
                "{screen}"
            );
            assert!(
                !screen.contains(lang.text("의욕 →", "Morale →")),
                "{screen}"
            );
        });
        game.replay(";;/fungicide.").unwrap();
        let w = &game.mission.world;
        let powder = w
            .instances()
            .find(|it| it.position.is_none() && w.item_id(it.kind) == "fungicide")
            .unwrap()
            .id;
        let preview = game.mission.world.fungicide_taste_preview(powder).unwrap();
        let morale = if paid { 0 } else { -15 };
        assert_eq!(preview.morale, morale);
        assert_eq!(preview.power_spent_j, if paid { 15000 } else { 0 });
        screens(&game, |lang, screen| {
            assert_eq!(
                screen.contains(lang.text("미각 장치 -15000 J", "Taste CBM -15000 J")),
                paid,
                "{screen}"
            );
            assert!(
                screen.contains(&format!("{} → {morale:+}", lang.text("의욕", "Morale"))),
                "{screen}"
            );
            assert!(screen.contains(lang.text("각성 -7", "Stim -7")), "{screen}");
            assert!(
                screen.contains("×400") && screen.contains("+0 kcal"),
                "{screen}"
            );
        });
        let w = &game.mission.world;
        assert_eq!(w.elapsed_moves(), 0);
        assert_eq!(w.bionic_power_j(), energy);
        assert_eq!(w.training().unwrap().effective_morale(), 0);
        game.key('!').unwrap();
        let w = &game.mission.world;
        assert_eq!(w.bionic_power_j(), energy - preview.power_spent_j);
        assert_eq!(w.training().unwrap().effective_morale(), preview.morale);
        assert_eq!(w.food(powder).unwrap().portions, 399);
        game.replay(";/fungicide.").unwrap();
        let next = game.mission.world.fungicide_taste_preview(powder).unwrap();
        assert_eq!(next.power_spent_j, 0);
        assert_eq!(next.morale, if paid { -15 } else { -21 });
        game.key('!').unwrap();
        assert_eq!(
            game.mission.world.training().unwrap().effective_morale(),
            next.morale
        );
    }
}

/// What: the screens of tainted food of a BN save, in both languages.
/// Why: dirt shows and stops the meal; hidden poison must stay hidden.
/// How: import dirty meat and a poisoned mushroom and select each of them.
#[test]
fn dirty_food_says_so_and_hidden_poison_does_not() {
    let (data, _) = populated_catalog();
    let raw = serde_json::json!({"turn":43200, "player":{
        "name":"Lin", "str_max":8, "dex_max":8, "int_max":8, "per_max":8, "stamina":8000,
        "worn":[{"typeid":"backpack"}],
        "inv":[{"typeid":"meat_cooked","item_tags":["DIRTY"]},
            {"typeid":"mushroom","charges":1,"poison":4,"item_tags":["HIDDEN_POISON"]}]
    }});
    let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
    let mut game = imported_campaign(save, Start::default());
    let id = |game: &Session, name: &str| {
        let world = &game.mission.world;
        let found = world.instances().find(|it| world.item_id(it.kind) == name);
        found.unwrap().id
    };
    let (meat, mushroom) = (id(&game, "meat_cooked"), id(&game, "mushroom"));
    game.replay(&format!(";{meat}")).unwrap();
    shows(&game, &[("(흙투성이)", "(dirty)"), ("흙투성이", "Dirty")]);
    game.key('!').unwrap();
    shows(&game, &[("흙투성이라 먹을 수 없습니다.", "Full of dirt.")]);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    game.replay(&format!(";;{mushroom}")).unwrap();
    screens(&game, |lang, screen| {
        let poison = lang.text("(유독)", "(poisonous)");
        assert!(!screen.contains(poison), "{screen}");
    });
}

/// A rested survivor who tries to sleep sees the bed and the chance, is
/// asked at the half hour and can get up. The same keys replay the same game.
#[test]
fn a_rested_survivor_is_asked_whether_to_keep_trying() {
    let mut game = campaign(None);
    game.replay("~z").unwrap();
    shows(
        &game,
        &[
            ("잠자리", "Bed:"),
            ("지금은 잠들 수 없습니다", "you cannot sleep now"),
            (
                "소리, 빛, 추위와 고통에도 깹니다.",
                "Noise, light, cold and pain wake you.",
            ),
        ],
    );
    game.key('1').unwrap();
    shows(
        &game,
        &[("끝내 잠들지 못했습니다.", "You could not fall asleep.")],
    );
    game.replay("~z3").unwrap();
    for language in [Language::Ko, Language::En] {
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let screen = sized_frame(&game, language, cols, rows);
            for (ko, en) in [
                (
                    "잠이 오지 않습니다. 계속 청할까요?",
                    "You have trouble sleeping. Keep trying?",
                ),
                ("그만두고 일어납니다", "Get up"),
                (
                    "다시 묻지 않고 계속합니다",
                    "Keep trying and do not ask again",
                ),
            ] {
                assert!(screen.contains(language.text(ko, en)), "{screen}");
            }
        }
    }
    game.choose("sleep-question", 1, crate::controls::panels::Deed::Act('.'))
        .unwrap();
    assert!(!game.mission.world.sleep_question());
    let mut again = campaign(None);
    again.replay(game.commands()).unwrap();
    assert_eq!(
        serde_json::to_value(again.mission.world.snapshot().unwrap()).unwrap(),
        serde_json::to_value(game.mission.world.snapshot().unwrap()).unwrap()
    );
}

/// Lidless Eyes can spot danger while asleep. Import a dim room where a
/// zombie walks into view after sleep begins and check both translations.
#[test]
fn sleep_danger_wakes_a_survivor_after_falling_asleep() {
    use serde_json::json;
    use std::fs;
    let (data, _) = populated_catalog();
    let dir = std::env::temp_dir().join(format!("crt-sleep-danger-{}", std::process::id()));
    let maps = dir.join("maps/0.0.0");
    fs::create_dir_all(&maps).unwrap();
    let source = json!({"turn":43200,"player":{"name":"Lin","id":1,"abs_pos":[2,2,0],
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,
        "fatigue":600,"traits":["SEESLEEP"]},
        "active_monsters":[{"typeid":"mon_zombie","pos_abs":[7,2,0],"hp":80,"speed":85}]});
    let map = json!([{"version":30,"coordinates":[0,0,0],"terrain":[["t_floor",144]]}]);
    let path = dir.join("player.sav");
    fs::write(&path, format!("# version 30\n{source}")).unwrap();
    fs::write(maps.join("0.0.0.map"), map.to_string()).unwrap();
    let save = crt_core::BnSave::load_world(&path, data);
    fs::remove_dir_all(dir).unwrap();
    let mut game = imported_campaign(save.unwrap(), Start::default());
    game.replay("~z1").unwrap();
    let report = game.mission.world.sleep_report().unwrap();
    assert!(report.slept);
    assert_eq!(report.ended, Some(crt_core::Wake::Danger));
    shows(
        &game,
        &[(
            "다가오는 적을 보고 깼습니다.",
            "You see an enemy approach and wake.",
        )],
    );
}

/// An attempt that waits for an answer is asked again after a load, and a lit
/// lamp is named below the sleep choices. Both are checked by building a new
/// session from the saved state and by pressing the lamp key in the list.
#[test]
fn a_loaded_attempt_asks_again_and_the_lamp_is_named() {
    let mut game = campaign(None);
    game.replay("~z3").unwrap();
    let loaded = Session::new(game.mission.clone());
    for language in [Language::Ko, Language::En] {
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let screen = sized_frame(&loaded, language, cols, rows);
            let row = language.text("계속 잠을 청합니다", "Keep trying");
            assert!(screen.contains(row), "{screen}");
        }
    }
    let mut lit = campaign(None);
    lit.replay("^~z").unwrap();
    assert!(lit.mission.world.light_on());
    shows(
        &lit,
        &[(
            "등불을 켜 두면 잠에서 깰 수 있습니다.",
            "The lamp can wake you.",
        )],
    );
}

/// The line of the sleep debt shows what the debt costs, also on the narrow
/// screen. The test writes the greatest debt into the needs and opens the
/// inventory.
#[test]
fn the_greatest_sleep_debt_shows_its_speed_on_a_narrow_screen() {
    let mut game = campaign(None);
    let world = &mut game.mission.world;
    let mut saved = serde_json::to_value(world.snapshot().unwrap()).unwrap();
    saved["needs"]["sleep_deprivation"] = 8640.into();
    saved["needs"]["stomach_kcal"] = 2500.into();
    saved["needs"]["hunger"] = 0.into();
    let saved = serde_json::from_value(saved).unwrap();
    world.restore_snapshot(&saved, |_| unreachable!()).unwrap();
    game.key('i').unwrap();
    for language in [Language::Ko, Language::En] {
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let screen = sized_frame(&game, language, cols, rows);
            let speed = language.text("속도 -36", "speed -36");
            assert!(screen.contains(speed), "{screen}");
        }
    }
}

/// A trait that raises the calorie limit makes the inventory show the reserve
/// against that limit. The test imports a survivor with the trait and opens
/// the inventory.
#[test]
fn a_raised_calorie_limit_is_shown() {
    let (data, _) = populated_catalog();
    let raw = serde_json::json!({"turn":43200,"player":{
        "name":"Lin","str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,
        "traits":["EATHEALTH"],"stored_calories":22750,"worn":[{"typeid":"backpack"}]
    }});
    let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
    let mut game = imported_campaign(save, Start::default());
    game.key('i').unwrap();
    for language in [Language::Ko, Language::En] {
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let screen = sized_frame(&game, language, cols, rows);
            assert!(screen.contains("22750/22750 kcal"), "{screen}");
        }
    }
}

/// Checks that the sidebar HUD flags dehydration (200+ / >240) and low calorie
/// reserves (hungry <70%, starving <50%) in both languages within 24 columns.
#[test]
fn sidebar_warns_on_dehydration_and_low_calories_within_width() {
    use unicode_width::UnicodeWidthStr;

    let game = campaign(None);
    let view = |language| View {
        language,
        color: false,
    };
    let base_needs = game.mission.world.needs().unwrap().clone();
    let cases = [
        (201, 17_500, "탈수증", "Dehydrated"),
        (440, 17_500, "탈수증", "Dehydrated"),
        (1200, 17_500, "탈수증", "Dehydrated"),
        (0, 10_412, "배고픔", "Hungry"),
        (0, 7_000, "기아상태", "Starving"),
    ];
    for (thirst, kcal, ko, en) in cases {
        let mut n = base_needs.clone();
        n.thirst = thirst;
        n.fatigue = 999;
        n.stored_kcal = kcal;
        for (lang, label) in [(Language::Ko, ko), (Language::En, en)] {
            let line = view(lang).needs_hud(&n);
            assert!(line.contains(label), "{thirst} {kcal}: {line}");
            assert!(
                line.width() <= usize::from(valley::SIDEBAR_COLS),
                "{thirst} {kcal}: {line} ({})",
                line.width()
            );
        }
    }
}
