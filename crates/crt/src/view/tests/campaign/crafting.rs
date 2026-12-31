//! Use real BN recipes and supplies in reach of the survivor. The menu,
//! controller and canonical action history must select the same physical work.

use super::*;

fn shelter() -> Session<'static> {
    campaign(None)
}

/// The same shelter without a ray of the sun.
fn midnight() -> Session<'static> {
    let (data, maps) = populated_catalog();
    let start = Start {
        campaign: true,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        clock: crate::mission::ClockStart {
            hour: Some(0),
            ..Default::default()
        },
        ..Default::default()
    };
    Session::new(start.build(data, Some(maps)).unwrap())
}

/// A campaign of 0.208.0, where work keeps its ingredients on the floor and
/// always runs at full speed.
fn earlier() -> Session<'static> {
    let (data, maps) = populated_catalog();
    let start = Start {
        campaign: true,
        campaign_rules: CampaignRules::Wave(crt_core::Wave::of_release("0.208.0").unwrap()),
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    Session::new(start.build(data, Some(maps)).unwrap())
}

fn encode(game: &Session) -> Vec<u8> {
    crate::checkpoint::encode(&populated_catalog().0, game).unwrap()
}

fn reload(game: &Session) -> Session<'static> {
    let (data, maps) = populated_catalog();
    crate::checkpoint::decode_with_maps(&encode(game), data, maps).unwrap()
}

fn sticks(game: &Session) -> usize {
    let world = &game.mission.world;
    let own = world.instances();
    own.filter(|it| world.item_id(it.kind) == "stick").count()
}

/// Filter to a basic carving recipe. The quantities, duration and product
/// ids from a two-stick batch must agree before, after and on replay. The rules
/// before wave 2 give this and the next two tests their exact times.
#[test]
fn batch_selection_and_canonical_replay_use_the_same_recipe() {
    let mut game = earlier();
    let initial = game.mission.clone();
    game.replay("+/pointy_stick.]").unwrap();
    screens(&game, |lang, screen| {
        for label in [
            "pointy stick",
            "×2   96.00s",
            "×2   heavy stick",
            lang.text("제작 가능", "Ready to craft"),
            lang.text("일시 정지", "PAUSED"),
        ] {
            assert!(screen.contains(label), "{screen}");
        }
    });
    game.key('a').unwrap();
    screens(&game, |_, screen| {
        assert!(screen.contains("cutting 1"), "{screen}")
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
    let mut game = earlier();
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
    let mut game = earlier();
    let initial = game.mission.clone();
    game.replay("+/pointy_stick.*13.+x").unwrap();
    assert!(game.mission.world.current_craft().is_none());
    assert_eq!(game.mission.world.elapsed_moves(), 60_000);
    // A game of an earlier release replays without the new words.
    screens(&game, |lang, screen| {
        let words = lang.text("작업을 포기했습니다", "Work abandoned");
        assert!(!screen.contains(words), "{screen}");
    });
    let mut replay = Session::new(initial);
    replay.replay(game.commands()).unwrap();
    assert!(replay.mission.world.current_craft().is_none());
    game.replay("+/pointy_stick.*13").unwrap();
    screens(&game, |lang, screen| {
        assert!(screen.contains("624.00s"), "{screen}");
        assert!(!screen.contains(lang.text("속도", "Speed")), "{screen}");
        assert!(
            screen.contains(lang.text("제작 가능", "Ready to craft")),
            "{screen}"
        );
    });
}

/// The shelter is dark at midnight, while by day the sun comes in through its
/// windows. So the menu names light as the cause of the slow work. The lamp brings back full speed. The time on the screen is the time
/// that the work takes, and light and lamp survive a save.
#[test]
fn the_menu_names_the_speed_and_what_changes_it() {
    let mut dark = midnight();
    dark.replay("+/pointy_stick.]").unwrap();
    shows(
        &dark,
        &[
            ("속도 80%   조명 80%", "Speed 80%   Light 80%"),
            ("×2   120.00s", "×2   120.00s"),
            ("제작 가능", "Ready to craft"),
            ("(1/4)  ×2   heavy stick", "(1/4)  ×2   heavy stick"),
        ],
    );
    let mut lit = midnight();
    lit.replay("^+/pointy_stick.]").unwrap();
    screens(&lit, |lang, screen| {
        let line = lang.text("속도 100%", "Speed 100%");
        assert!(screen.contains(line), "{screen}");
        assert!(!screen.contains(lang.text("조명", "Light ")), "{screen}");
        assert!(screen.contains("×2   96.00s"), "{screen}");
    });
    for (mut game, moves) in [(dark, 12_000), (lit, 9_600)] {
        let mut copy = reload(&game);
        for session in [&mut game, &mut copy] {
            let start = session.mission.world.elapsed_moves();
            session.key('.').unwrap();
            assert_eq!(session.mission.world.elapsed_moves() - start, moves);
            assert_eq!(session.mission.craft_report().unwrap().produced.len(), 2);
        }
        assert_eq!(encode(&game), encode(&copy));
    }
}

/// A novice cannot mix a heat pack in a dark room, and very bad morale
/// refuses any work. The menu says why, shows no time, and nothing is spent.
/// The lamp lets the novice go on to the next reason.
#[test]
fn the_menu_refuses_work_without_light_or_courage() {
    let (data, _) = populated_catalog();
    let raw = serde_json::json!({"turn":90062,"player":{
        "name":"Novice","str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":7654,
        "learned_recipes":["heatpack"]
    }});
    let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
    let mut game = imported_campaign(save, Start::default());
    game.replay("+/heatpack.").unwrap();
    let before = encode(&game);
    assert!(game.key('.').is_err());
    assert_eq!(encode(&game), before);
    screens(&game, |lang, screen| {
        for label in [
            "×1   ?s",
            lang.text("속도 0%   조명 0%", "Speed 0%   Light 0%"),
            lang.text(
                "너무 어두워서 제작할 수 없습니다.",
                "Too dark to craft this.",
            ),
        ] {
            assert!(screen.contains(label), "{screen}");
        }
    });
    game.replay("+^+/heatpack.").unwrap();
    screens(&game, |lang, screen| {
        for label in [
            lang.text("속도 100%", "Speed 100%"),
            lang.text("재료·도구·전력이 부족", "Missing materials"),
        ] {
            assert!(screen.contains(label), "{screen}");
        }
    });

    let mut game = shelter();
    game.mission.world.adjust_morale(-250);
    game.replay("+/pointy_stick.").unwrap();
    let before = encode(&game);
    assert!(game.key('.').is_err());
    assert_eq!(encode(&game), before);
    shows(
        &game,
        &[
            ("속도 0%", "Speed 0%"),
            ("의욕", "Morale"),
            (
                "의욕이 너무 낮아 제작할 수 없습니다.",
                "Your morale is too low to craft this.",
            ),
        ],
    );
}

/// Thirteen sticks leave the floor when the work starts. The pause shows the
/// progress, a save in the middle changes nothing, and the abandoned copy
/// gets its sticks back.
#[test]
fn unfinished_work_keeps_its_ingredients_across_a_save() {
    let mut game = shelter();
    let initial = game.mission.clone();
    let all = sticks(&game);
    game.replay("^+/pointy_stick.*13.").unwrap();
    assert_eq!(sticks(&game), all - 13);
    let job = game.mission.world.current_craft().unwrap();
    let share = 100 - job.remaining() * 100 / job.total;
    assert!((90..100).contains(&share), "{job:?}");
    shows(&game, &[("+> 계속", "+> resume")]);
    game.key('+').unwrap();
    screens(&game, |lang, screen| {
        let done = format!("{} {share}%", lang.text("진행", "Done"));
        assert!(screen.contains(&done), "{screen}");
        for (ko, en) in [("남은 작업", "Remaining"), ("X 작업 포기", "X abandon")] {
            assert!(screen.contains(lang.text(ko, en)), "{screen}");
        }
    });
    let mut copy = reload(&game);
    assert_eq!(frame(&copy, Language::Ko), frame(&game, Language::Ko));
    for session in [&mut game, &mut copy] {
        session.key('>').unwrap();
        assert_eq!(session.mission.craft_report().unwrap().produced.len(), 13);
        assert_eq!(sticks(session), all - 13);
    }
    assert_eq!(encode(&game), encode(&copy));
    let mut replay = Session::new(initial.clone());
    replay.replay(game.commands()).unwrap();
    assert_eq!(replay.mission.craft_report(), game.mission.craft_report());

    let mut game = Session::new(initial);
    game.replay("+/pointy_stick.*13.+x").unwrap();
    assert!(game.mission.world.current_craft().is_none());
    assert_eq!(sticks(&game), all);
    // X closes the menu, so the map has to say what happened.
    shows(&game, &[("작업을 포기했습니다.", "Work abandoned.")]);
    let copy = reload(&game);
    assert_eq!(encode(&game), encode(&copy));
}

/// Work that destroys ingredients writes a long status line. At 56 columns the
/// line must still name the product. A real loss needs dice, so the test
/// pauses a long batch and writes the loss into its report.
#[test]
fn a_short_status_line_keeps_the_name_of_the_product() {
    let mut game = shelter();
    game.replay("^+/pointy_stick.*13.").unwrap();
    let campaign = game.mission.campaign.as_mut().unwrap();
    campaign.craft_report.as_mut().unwrap().outcome = Some(crt_core::crafting::CraftOutcome {
        stop: Some(crt_core::crafting::CraftStop::Materials),
        lost: [("2x4".into(), 9), ("stick".into(), 13)].into(),
        ..Default::default()
    });
    screens(&game, |lang, screen| {
        let resume = lang.text("+> 계속", "+> resume");
        let line = screen.lines().find(|line| line.contains(resume));
        let line = line.expect("a status line");
        let name = lang.text("뾰족한 막대기", "pointy stick");
        assert!(line.contains(name), "{screen}");
        let lost = lang.text("재료 손실", "Destroyed");
        assert!(line.contains(lost), "{screen}");
    });
}

/// Start work at the valley gate and walk on into the city. The menu there
/// must say that the parts stay behind, and after X they lie at the gate,
/// also in a save and in a replay.
#[test]
fn work_abandoned_from_the_city_leaves_its_parts_at_the_gate() {
    use crt_core::Direction::{East, West};
    let mut game = pinned_campaign(None);
    game.replay("aeddvag>>>>>>>>").unwrap();
    let gate = game.mission.region_exit(East).unwrap();
    assert_eq!(game.mission.world.player(), gate);
    let world = &mut game.mission.world;
    let beside = gate.neighbor(West).unwrap();
    for (id, count) in [("stick", 13), ("knife_combat", 1)] {
        world.place_item_by_id(beside, id, count).unwrap();
    }
    let (start, walked) = (game.mission.clone(), game.commands().len());
    let all = sticks(&game);
    game.replay("+/pointy_stick.*13.").unwrap();
    assert!(game.mission.world.current_craft().is_some());
    game.replay("d").unwrap();
    assert_eq!(game.mission.world.active_zone(), "frontier/1/0");
    game.replay("+").unwrap();
    shows(
        &game,
        &[(
            "X 포기 (재료는 작업한 곳에 남음)",
            "X abandon (parts stay at the work site)",
        )],
    );
    game.key('x').unwrap();
    assert!(game.mission.world.current_craft().is_none());
    assert_eq!(sticks(&game), 0);
    let copy = reload(&game);
    assert_eq!(encode(&game), encode(&copy));
    let mut replay = Session::new(start);
    replay.replay(&game.commands()[walked..]).unwrap();
    for mut session in [game, copy, replay] {
        session.replay("a").unwrap();
        assert_eq!(session.mission.world.active_zone(), "valley");
        assert_eq!(sticks(&session), all);
    }
}

/// Liver and onions is a hard dish from a book. Without cooking skill the
/// first turn destroys an ingredient. The report and the menu name it, the
/// request refuses without a replacement, and a save keeps all of this. An
/// edited report is refused.
#[test]
fn a_mistake_shows_the_lost_ingredient_and_takes_a_new_one() {
    let mut game = shelter();
    game.replay("^,56b").unwrap();
    // The chapter teaches the dish only with the skill. The mistake needs none.
    game.mission.learn_for_test("liver_onion");
    let world = &mut game.mission.world;
    let shelf = world.instance(19).unwrap().position.unwrap();
    // One piece of liver has four charges.
    for (id, count) in [("liver", 2), ("onion", 1)] {
        world.place_item_by_id(shelf, id, count).unwrap();
    }
    let charges = |world: &crt_core::World<'_>, id: &str| -> u32 {
        let all = world.instances().filter(|it| world.item_id(it.kind) == id);
        all.map(|it| u32::from(world.pack_charges(it.id).unwrap()))
            .sum()
    };
    assert_eq!(charges(world, "liver"), 8);
    game.replay("+/liver_onion..").unwrap();
    let report = game.mission.craft_report().unwrap().clone();
    let outcome = report.outcome.clone().unwrap();
    assert!(!report.completed && outcome.setback > 0, "{report:?}");
    let (id, count) = outcome.lost.first_key_value().unwrap();
    let part_name = game
        .mission
        .world
        .map()
        .catalog()
        .item_definition(id)
        .map_or(id.as_str(), |d| d.name.as_str());
    let part = format!("{part_name} ×{count}");
    screens(&game, |lang, screen| {
        let line = format!("{} {part}", lang.text("재료 손실", "Destroyed"));
        assert!(screen.contains(&line), "{screen}");
        assert!(
            screen.contains(lang.text("+> 계속", "+> resume")),
            "{screen}"
        );
    });
    game.replay("+").unwrap();
    screens(&game, |lang, screen| {
        let line = format!(
            "{} {part}",
            lang.text("재료나 도구 부족", "Missing parts or tools")
        );
        assert!(screen.contains(&line), "{screen}");
    });
    let before = encode(&game);
    assert!(game.key('>').is_err());
    assert_eq!(encode(&game), before);

    let mut copy = reload(&game);
    assert_eq!(copy.mission.craft_report(), Some(&report));
    for session in [&mut game, &mut copy] {
        let world = &mut session.mission.world;
        assert_eq!(charges(world, id), 0);
        world.place_item_by_id(shelf, id, 2).unwrap();
        screens(session, |lang, screen| {
            let line = format!("{} {part}", lang.text("보충할 재료", "Will add"));
            assert!(screen.contains(&line), "{screen}");
        });
        session.key('>').unwrap();
    }
    assert_eq!(encode(&game), encode(&copy));

    let (data, maps) = populated_catalog();
    for (path, value) in [
        ("/lost", serde_json::json!({"rock": 1})),
        ("/lost", serde_json::json!({})),
        ("/setback", serde_json::json!(6_000_001)),
        ("/stop", serde_json::json!(null)),
    ] {
        let mut file: serde_json::Value = serde_json::from_slice(&before).unwrap();
        let report = &mut file["game"]["state"]["craft_report"]["outcome"];
        *report.pointer_mut(path).unwrap() = value;
        let bytes = crate::checkpoint::signed(file).unwrap();
        assert!(crate::checkpoint::decode_with_maps(&bytes, data, maps).is_err());
    }
}

/// Water that boils cannot go back into its bottle. The menu says so before
/// the survivor abandons the work.
#[test]
fn the_menu_warns_before_the_water_is_lost() {
    let mut game = shelter();
    game.mission.world.adjust_morale(-20);
    game.replay("+/water_clean.*2.+").unwrap();
    assert!(game.mission.world.craft_spills());
    shows(
        &game,
        &[("X 포기 (액체는 버림)", "X abandon (spills liquid)")],
    );
    game.key('x').unwrap();
    assert!(!game.mission.world.craft_spills());
    assert!(game.mission.world.contents(58).is_none());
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
        assert!(screen.contains("boiling 1"), "{screen}");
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

/// What: `craft_feedback` prints the localized item name instead of the raw
/// internal slot ID (`#N`) for finished, paused, and maintained item work.
/// Why: BN never exposes item slot indices in player log lines (`#393`).
/// How: read and dismantle real items in `shelter()`, then check both `Place`
/// variants on a paused `WorkReport` and a finished `Maintain` report.
#[test]
fn work_feedback_shows_item_name_instead_of_slot_id() {
    use crt_core::crafting::{GunMaintenance, ItemWork, WorkReport};
    let mut game = shelter();
    game.replay(",56b").unwrap();
    let report = game.mission.work_report().unwrap().clone();
    let raw_id = format!("#{}", report.item);
    screens(&game, |lang, screen| {
        let name = lang.item_name_by_id(game.mission.world.map().catalog(), &report.kind);
        assert!(
            screen.contains(lang.text("읽기", "Read"))
                && screen.contains(name)
                && !screen.contains(&raw_id),
            "{screen}"
        );
    });
    let paused = WorkReport {
        completed: false,
        remaining: Some(1200),
        ..report.clone()
    };
    game.mission.campaign.as_mut().unwrap().work_report = Some(paused);
    for lang in [Language::Ko, Language::En] {
        let view = View {
            language: lang,
            color: false,
        };
        let name = lang.item_name_by_id(game.mission.world.map().catalog(), &report.kind);
        let line = view
            .craft_feedback(&game.mission, crate::view::Place::Log)
            .unwrap();
        assert!(
            line.contains(name) && !line.contains(&raw_id),
            "paused ({lang:?}): {line}"
        );
    }
    let maintained = WorkReport {
        action: ItemWork::Maintain(GunMaintenance::Clean),
        completed: true,
        remaining: None,
        ..report
    };
    game.mission.campaign.as_mut().unwrap().work_report = Some(maintained.clone());
    for lang in [Language::Ko, Language::En] {
        let view = View {
            language: lang,
            color: false,
        };
        let name = lang.item_name_by_id(game.mission.world.map().catalog(), &maintained.kind);
        let line = view
            .craft_feedback(&game.mission, crate::view::Place::Log)
            .unwrap();
        assert!(
            line.contains(name) && !line.contains(&raw_id),
            "maintained ({lang:?}): {line}"
        );
    }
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
            screen.contains(lang.text("읽기", "Read")) && screen.contains("40 XP"),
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

/// What: the client says that it is too dark to read. Why: a refusal without
/// a reason does not tell a player to switch on a lamp. How: open a book at
/// midnight with its own key, which spends nothing, and look at its row in the
/// list of books. The lamp ends both refusals, and stopping halfway and
/// putting it out brings them back. A martial arts manual is a book too, on
/// the page of the item and on the page of manuals.
#[test]
fn a_dark_room_refuses_a_book_with_its_reason() {
    use crate::client::{tests::Table, Command, Input, Refused};
    use crt_core::crafting::ItemWork;
    let words = [
        (Language::Ko, "너무 어두워서 읽을 수 없습니다!"),
        (Language::En, "It's too dark to read!"),
    ];
    let mut game = midnight();
    let (data, _) = populated_catalog();
    let manual = data.item_kind("manual_karate").unwrap();
    let manual = game.mission.world.give_starting_item(manual).unwrap();
    let refused = |game: &mut Session<'static>| {
        let before = game.mission.world.elapsed_moves();
        let error = game.replay(",56b").unwrap_err();
        assert!(format!("{error:?}").contains(words[1].1), "{error:?}");
        game.cancel();
        // A player at the keys reads the reason, also after a second try.
        let mut live = Session::new(game.mission.clone());
        let mut desk = Table::new(&live);
        desk.type_keys(",56", &mut live);
        for _ in 0..2 {
            let key = Input::Char('b');
            desk.refused(Command::Press { key }, &mut live, Refused::NotNow);
            for (language, text) in words {
                let screen = sized_frame(&live, language, MIN_COLS, MIN_ROWS);
                assert!(screen.contains(text), "{screen}");
            }
        }
        for world in [&live.mission.world, &game.mission.world] {
            assert_eq!(world.elapsed_moves(), before);
        }
        let book = game.mission.world.instance(56).unwrap();
        for (language, text) in words {
            let view = View {
                language,
                color: false,
            };
            assert_eq!(view.item_denial(game, "read", book).as_deref(), Some(text));
        }
    };
    refused(&mut game);
    game.replay("^").unwrap();
    let recipes = data.recipe_catalog().unwrap();
    let world = &mut game.mission.world;
    let work = world.item_work_for(recipes, 56, ItemWork::Study, 600, &Default::default());
    assert!(work.unwrap().remaining.is_some());
    let book = game.mission.world.instance(56).unwrap();
    let view = View {
        language: Language::En,
        color: false,
    };
    assert_eq!(view.item_denial(&game, "read", book), None);
    game.replay("^").unwrap();
    refused(&mut game);
    for keys in [format!(";{manual}b"), "@m.".to_owned()] {
        let mut game = Session::new(game.mission.clone());
        let error = game.replay(&keys).unwrap_err();
        assert!(format!("{error:?}").contains(words[1].1), "{error:?}");
        game.cancel();
        game.replay(&format!("^;{manual}b")).unwrap();
        assert!(game.mission.world.knows_style("style_karate"));
    }
    game.replay("^,56b").unwrap();
    assert!(game.mission.work_report().unwrap().completed);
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
        for hint in [
            lang.text("M 수리", "M repair"),
            "0.0%",
            "5.4%",
            "splintered wood",
        ] {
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
            "sewing kit −1",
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
            "sewing kit −1",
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
            lang.text("탄피 제거", "Eject spent casing"),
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
        assert!(screen.contains("screw driving 1"), "{screen}")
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

/// A split garment shows each group of parts with its own values, in both
/// languages at both widths, and a long item id drops words, never a group.
/// Open the item list on the vest and a wetsuit, then ask the line itself.
#[test]
fn split_armor_lists_every_group_of_parts() {
    let mut game = shelter();
    let (data, _) = populated_catalog();
    let world = &mut game.mission.world;
    let [vest, suit] = ["ballistic_vest_heavy", "wetsuit_spring"].map(|name| {
        let kind = data.item_kind(name).unwrap();
        world.give_starting_item(kind).unwrap()
    });
    for (id, ko, en) in [
        (
            vest,
            "상체 100%/13  양팔·양다리 40%/6",
            "Torso 100%/13  Arms·Legs 40%/6",
        ),
        (
            suit,
            "상체·양팔 90%/5  양다리 30%/0",
            "Torso·Arms 90%/5  Legs 30%/0",
        ),
    ] {
        let mut list = reload(&game);
        list.key(';').unwrap();
        for _ in 0..40 {
            if frame(&list, Language::En).contains(en) {
                break;
            }
            list.key('s').unwrap();
        }
        screens(&list, |lang, screen| {
            assert!(screen.contains(lang.text(ko, en)), "{screen}")
        });
        for language in [Language::Ko, Language::En] {
            let view = View {
                language,
                color: false,
            };
            let armor = game.mission.world.armor_instance_stats(id).unwrap();
            for number in [id, 1_234_567] {
                for cols in [MIN_COLS, 80] {
                    let cols = usize::from(cols);
                    let line = view.split_status(number, armor, "", "", cols);
                    assert!(line.contains(language.text(ko, en)), "{line}");
                    assert!(line.width() <= cols, "{line}");
                }
            }
        }
    }
}

/// The square of the workbench shelf with the cookbook, which is item 56.
fn shelf(game: &Session) -> crt_core::Point {
    let book = game.mission.world.instance(56).unwrap();
    assert_eq!(game.mission.world.item_id(book.kind), "cookbook");
    book.position.unwrap()
}

/// One call raises a skill by at most one level.
fn raise(game: &mut Session, skill: &str, level: u8) {
    while game.mission.world.skill(skill) < level {
        game.mission.world.practice(skill, 10_000, level);
    }
}

fn learned(game: &Session) -> Vec<String> {
    let all = game.mission.learned_recipes().unwrap();
    all.iter().cloned().collect()
}

/// Change one value of a save, sign it again and expect that it is refused.
/// Signing it unchanged must still load.
fn refused(game: &Session, edits: &[(&str, serde_json::Value)]) {
    let (data, maps) = populated_catalog();
    let load = |file| {
        let bytes = crate::checkpoint::signed(file).unwrap();
        crate::checkpoint::decode_with_maps(&bytes, data, maps)
    };
    let file: serde_json::Value = serde_json::from_slice(&encode(game)).unwrap();
    assert!(load(file.clone()).is_ok());
    for (path, value) in edits {
        let mut bad = file.clone();
        let state = &mut bad["game"]["state"];
        let (parent, key) = path.rsplit_once('/').unwrap();
        state.pointer_mut(parent).unwrap()[key] = value.clone();
        assert!(load(bad).is_err(), "{path} {value}");
    }
}

const BOOK_DISHES: [&str; 7] = [
    "fried_tripe",
    "grilled_sweetbread",
    "humble_pie",
    "jam_fruit",
    "macaroni_helper",
    "mayonnaise",
    "stewed_tripe",
];

/// A new campaign lists the recipes of a book in reach next to the known
/// ones, with a mark, the level of the book and its name. Without the skill
/// there is none. The menu shows both languages at both screen sizes.
#[test]
fn the_menu_marks_recipes_that_only_a_book_offers() {
    let mut game = shelter();
    game.replay("+/mayonnaise.").unwrap();
    assert!(game.crafting.rows(&game.mission).is_empty());
    game.replay("+").unwrap();
    raise(&mut game, "cooking", 1);
    let rows: Vec<_> = crate::controls::CraftMenu::default()
        .rows(&game.mission)
        .iter()
        .filter(|r| !game.mission.knows_recipe(&r.id))
        .map(|r| r.id.clone())
        .collect();
    assert_eq!(rows, BOOK_DISHES);
    game.replay("+/mayonnaise.").unwrap();
    screens(&game, |lang, screen| {
        let mark = format!("{} mayonnaise", lang.text("[책]", "[B]"));
        assert!(screen.contains(&mark), "{screen}");
        let level = format!("{} 1", lang.text("책", "Book"));
        assert!(screen.contains(&level), "{screen}");
    });
    game.replay("++/pointy_stick.").unwrap();
    screens(&game, |lang, screen| {
        assert!(!screen.contains(lang.text("[책]", "[B]")), "{screen}");
    });
}

/// Mayonnaise at cooking 1 is certain to be memorized from the cookbook: nine
/// minutes are far longer than the time BN expects. A mistake draws nothing.
/// The number of the row replays to the same recipe, and the recipe stays
/// known after a reload, without the mark and after the book is gone. An
/// edited report is refused.
#[test]
fn crafting_from_a_book_teaches_the_recipe_and_keeps_it() {
    let mut game = shelter();
    raise(&mut game, "cooking", 1);
    let at = shelf(&game);
    let supplies = [
        ("butter", 2),
        ("powder_eggs", 1),
        ("pickle", 1),
        ("salt", 1),
        ("ceramic_bowl", 1),
        ("bottle_plastic", 1),
    ];
    let stock = |game: &mut Session| {
        for (id, n) in supplies {
            game.mission.world.place_item_by_id(at, id, n).unwrap();
        }
    };
    stock(&mut game);
    let start = game.mission.clone();
    game.replay("+/mayonnaise..").unwrap();
    for _ in 0..50 {
        let report = game.mission.craft_report().unwrap();
        if report.completed {
            break;
        }
        assert_eq!(report.recall, None);
        stock(&mut game);
        game.replay("+>").unwrap();
    }
    let report = game.mission.craft_report().unwrap().clone();
    let recall = report.recall.clone().unwrap();
    let guide = recall.guide.clone().unwrap();
    assert!(report.completed && recall.learned, "{report:?}");
    assert_eq!((guide.book.as_str(), guide.level), ("cookbook", 1));
    assert_eq!(learned(&game), ["mayonnaise"]);
    screens(&game, |lang, screen| {
        let line = lang.text("+1 제작법", "+1 recipe");
        assert!(screen.contains(line), "{screen}");
    });
    if !game.commands().contains("+>") {
        let mut replay = Session::new(start);
        replay.replay(game.commands()).unwrap();
        assert_eq!(replay.mission.craft_report(), Some(&report));
    }
    let copy = reload(&game);
    assert_eq!(copy.mission.craft_report(), Some(&report));
    assert_eq!(learned(&copy), ["mayonnaise"]);
    assert_eq!(encode(&copy), encode(&game));
    refused(
        &game,
        &[
            ("/craft_report/recall/guide/level", 2.into()),
            ("/craft_report/recall/guide/book", "mag_fiction".into()),
            ("/learned", serde_json::json!([])),
            ("/learned", serde_json::json!(["pointy_stick"])),
        ],
    );
    game.replay("+/mayonnaise.").unwrap();
    screens(&game, |lang, screen| {
        assert!(!screen.contains(lang.text("[책]", "[B]")), "{screen}");
    });
}

/// The book only has to start the work. A casing of an unknown recipe is
/// saved half done after the manual is taken to pieces, loads, is finished,
/// and BN then computes the chance as for a book of level 1.
#[test]
fn a_started_craft_goes_on_without_its_book() {
    let mut game = shelter();
    raise(&mut game, "fabrication", 3);
    game.mission.world.seed_combat(13);
    let at = shelf(&game);
    let world = &mut game.mission.world;
    let manual = world.place_single_by_id(at, "manual_pistol").unwrap();
    for (id, n) in [("22_casing", 10), ("oxy_powder", 100)] {
        world.place_item_by_id(at, id, n).unwrap();
    }
    let recipes = game.mission.recipes().unwrap();
    assert!(!game.mission.knows_recipe("22_casing_new"));
    let world = &mut game.mission.world;
    let part = world.craft_for(recipes, "22_casing_new", 1, 100).unwrap();
    assert!(!part.completed && part.recall.is_none(), "{part:?}");
    game.mission
        .item_work(manual, crt_core::crafting::ItemWork::Dismantle)
        .unwrap();
    assert!(game.mission.world.instance(manual).is_none());
    assert!(game
        .mission
        .world
        .recipe_guide(recipes, "22_casing_new")
        .is_none());
    let mut copy = reload(&game);
    assert!(copy.mission.world.current_craft().is_some());
    copy.replay("+>").unwrap();
    let report = copy.mission.craft_report().unwrap().clone();
    let recall = report.recall.clone().unwrap();
    assert!(
        report.completed && recall.guide.is_none() && recall.learned,
        "{report:?}"
    );
    assert_eq!(learned(&copy), ["22_casing_new"]);
    assert_eq!(encode(&reload(&copy)), encode(&copy));
}

/// BN teaches a chapter's recipes by the level of each one alone, before the
/// practice of the chapter. The last points of cooking 2 show the order: the
/// chapter teaches jam and then raises cooking to the level that learns it
/// without a book.
#[test]
fn a_chapter_teaches_by_level_before_its_practice() {
    let mut game = shelter();
    game.replay(",56b").unwrap();
    assert!(learned(&game).is_empty());
    let mut skilled = shelter();
    raise(&mut skilled, "cooking", 1);
    skilled.replay(",56b").unwrap();
    assert_eq!(learned(&skilled), BOOK_DISHES);
    let mut close = shelter();
    raise(&mut close, "cooking", 2);
    let mut probe = close.mission.world.clone();
    let mut points = 0;
    while probe.skill("cooking") == 2 {
        probe.practice("cooking", 1, 10);
        points += 1;
    }
    for _ in 30..points {
        close.mission.world.practice("cooking", 1, 10);
    }
    assert!(!close.mission.knows_recipe("jam_fruit"));
    close.replay(",56b").unwrap();
    assert_eq!(close.mission.world.skill("cooking"), 3);
    let report = close.mission.work_report().unwrap();
    assert!(report.learned.contains("jam_fruit"), "{report:?}");
    let copy = reload(&close);
    assert_eq!(learned(&copy), learned(&close));
    assert_eq!(encode(&copy), encode(&close));
    // A report that claims a recipe of no such book is refused.
    refused(
        &close,
        &[
            ("/work_report/learned", serde_json::json!(["two_way_radio"])),
            ("/work_report/lesson", "another".into()),
        ],
    );
}

/// A radio has no book, so only its parts can teach it. The lesson is saved,
/// loads with the recipe known, and the line for it fits the smallest screen.
#[test]
fn dismantling_teaches_a_recipe_of_no_book() {
    let mut game = shelter();
    raise(&mut game, "electronics", 7);
    let at = shelf(&game);
    let world = &mut game.mission.world;
    let radio = world.place_single_by_id(at, "two_way_radio").unwrap();
    world.place_item_by_id(at, "screwdriver", 1).unwrap();
    let iron = world.place_single_by_id(at, "soldering_ethanol").unwrap();
    world.set_initial_charge(iron, 500).unwrap();
    assert!(!game.mission.knows_recipe("two_way_radio"));
    // Half an hour of work takes three requests of ten minutes each.
    for _ in 0..3 {
        game.mission
            .item_work(radio, crt_core::crafting::ItemWork::Dismantle)
            .unwrap();
    }
    let report = game.mission.work_report().unwrap().clone();
    assert_eq!(report.lesson, Some(crt_core::crafting::Lesson::Learned));
    assert_eq!(learned(&game), ["two_way_radio"]);
    screens(&game, |lang, screen| {
        let line = lang.text("+1 제작법", "+1 recipe");
        assert!(screen.contains(line), "{screen}");
    });
    let copy = reload(&game);
    assert!(copy.mission.knows_recipe("two_way_radio"));
    assert_eq!(encode(&copy), encode(&game));
    refused(
        &game,
        &[
            ("/work_report/lesson", "another".into()),
            ("/work_report/lesson", "unskilled".into()),
            (
                "/learned",
                serde_json::json!(["two_way_radio", "pointy_stick"]),
            ),
        ],
    );
}

/// A campaign of the release before keeps its rules: no recipe comes from a
/// book in reach, and a chapter still teaches a dish without the skill.
#[test]
fn an_earlier_campaign_keeps_its_book_rules() {
    let (data, maps) = populated_catalog();
    let start = Start {
        campaign: true,
        campaign_rules: CampaignRules::Wave(crt_core::Wave::of_release("0.209.0").unwrap()),
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    raise(&mut game, "cooking", 1);
    game.replay("+/mayonnaise.").unwrap();
    assert!(game.crafting.rows(&game.mission).is_empty());
    let mut unskilled = earlier();
    unskilled.replay(",56b").unwrap();
    assert_eq!(learned(&unskilled), ["liver_onion"]);
    let copy = reload(&unskilled);
    assert_eq!(encode(&copy), encode(&unskilled));
}

/// A file of a reader can name a recipe that no paper book teaches. Such a
/// craft can teach it too, and the save must still load after that, also when
/// the reader is gone. An arm splint is certain to be memorized at first aid 1.
#[test]
fn crafting_from_a_reader_teaches_a_recipe_of_no_book() {
    let mut game = shelter();
    raise(&mut game, "firstaid", 1);
    assert!(!game.mission.knows_recipe("arm_splint"));
    let at = shelf(&game);
    let world = &mut game.mission.world;
    let tablet = world.place_single_by_id(at, "eink_tablet_pc").unwrap();
    world.set_initial_charge(tablet, 100).unwrap();
    world
        .update_item_state(tablet, |s| {
            s.recipes.insert("arm_splint".into(), Some(1));
        })
        .unwrap();
    for (id, n) in [("medical_gauze", 2), ("medical_tape", 25), ("stick", 1)] {
        world.place_item_by_id(at, id, n).unwrap();
    }
    game.replay("+/arm_splint..").unwrap();
    let report = game.mission.craft_report().unwrap().clone();
    assert!(report.completed, "{report:?}");
    assert!(report.recall.as_ref().is_some_and(|r| r.learned));
    assert_eq!(learned(&game), ["arm_splint"]);
    let copy = reload(&game);
    assert_eq!(learned(&copy), ["arm_splint"]);
    assert_eq!(encode(&copy), encode(&game));
    refused(
        &game,
        &[(
            "/learned",
            serde_json::json!(["arm_splint", "pointy_stick"]),
        )],
    );
}

/// The kit repair and the cleaning tool as a player sees them. An imported
/// survivor with a worn rifle reads what M does, repairs it with one key,
/// opens the list of the gun from the pipe cleaner and replays the same keys.
/// Every screen is checked in Korean and English at both sizes.
#[test]
fn gun_kit_repair_and_cleaning_tools_show_on_screen() {
    let (data, maps) = populated_catalog();
    let raw = serde_json::json!({"turn":90062,"player":{"name":"Ranger","str_max":8,"dex_max":8,
        "int_max":8,"per_max":8,"stamina":7654,"skills":{"mechanics":8},
        "worn":[{"typeid":"duffelbag"}],
        "weapon":{"typeid":"m4a1","damaged":1000,
            "contents":[{"typeid":"stanag30","contents":[{"typeid":"223","charges":11}]}]},
        "inv":[{"typeid":"large_repairkit"},{"typeid":"pipe_cleaner"},
            {"typeid":"medium_battery_cell","contents":[{"typeid":"battery","charges":500}]}]}});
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
    let kind = data.item_kind("pipe_cleaner").unwrap();
    let cleaner = game.mission.world.instances().find(|it| it.kind == kind);
    let cleaner = cleaner.unwrap().id;
    game.replay(";/m4a1.").unwrap();
    shows(
        &game,
        &[("M 총 수리", "M fix gun"), ("손상 1→0", "wear 1→0")],
    );
    game.key('m').unwrap();
    assert_eq!(game.mission.world.gun_damage(id), Some(0));
    shows(&game, &[("총 수리 완료", "Gun fully repaired")]);
    game.replay(&format!(";{id}")).unwrap();
    shows(&game, &[("분산 10→8", "dispersion 10→8")]);
    game.key('m').unwrap();
    assert!(game.mission.world.gun_accurized(id));
    shows(&game, &[("정밀 조정 완료", "Gun accurized")]);
    game.replay(&format!(";{id}")).unwrap();
    shows(&game, &[("정밀 조정됨", "accurized")]);
    // Nothing has a fault, so the cleaning tool only says so. The first
    // semicolon closes the item screen, the second opens it again.
    game.replay(&format!(";;{cleaner}")).unwrap();
    game.key('l').unwrap();
    shows(
        &game,
        &[("손볼 총이 없습니다", "There is no gun to clean or mend")],
    );
    let mut replay = Session::new(initial);
    replay.replay(game.commands()).unwrap();
    assert_eq!(
        serde_json::to_value(replay.mission.world.snapshot().unwrap()).unwrap(),
        serde_json::to_value(game.mission.world.snapshot().unwrap()).unwrap()
    );
}

/// A cleaning tool opens the fault list of the wielded gun, with the words of
/// the fault methods on the same screen as for the gun itself.
#[test]
fn a_cleaning_tool_opens_the_gun_fault_list() {
    let (data, maps) = populated_catalog();
    let raw = serde_json::json!({"turn":90062,"player":{"name":"Ranger","str_max":8,"dex_max":8,
        "int_max":8,"per_max":8,"stamina":7654,
        "worn":[{"typeid":"duffelbag"}],
        "weapon":{"typeid":"m4a1","item_vars":{"dirt":"185"},"faults":["fault_gun_chamber_spent"]},
        "inv":[{"typeid":"pipe_cleaner"}]}});
    let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
    let start = Start {
        campaign: true,
        seed: Some(42),
        bn_import: Some(&save),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    let kind = data.item_kind("pipe_cleaner").unwrap();
    let cleaner = game.mission.world.instances().find(|it| it.kind == kind);
    let cleaner = cleaner.unwrap().id;
    game.replay(&format!(";{cleaner}")).unwrap();
    shows(&game, &[("L 총기 정비", "L Gun maintenance")]);
    game.key('l').unwrap();
    shows(
        &game,
        &[("탄피 제거", "Eject spent casing"), ("1.00s", "1.00s")],
    );
}

/// A forged report must be refused when the game is loaded. `restore_work`
/// is the check that the checkpoint loader runs on the saved report.
fn accepts(game: &Session, report: crt_core::crafting::WorkReport) -> bool {
    let learned = game.mission.learned_recipes().cloned().unwrap_or_default();
    game.mission
        .clone()
        .restore_work(Some(report), &learned)
        .is_ok()
}

/// A finished cleaning is forged: onto the cleaning tool, and as the method
/// that also lubricates.
#[test]
fn a_forged_cleaning_report_is_refused() {
    let (data, maps) = populated_catalog();
    let raw = serde_json::json!({"turn":90062,"player":{"name":"Ranger","str_max":8,"dex_max":8,
        "int_max":8,"per_max":8,"stamina":7654,"skills":{"mechanics":1},
        "worn":[{"typeid":"duffelbag"}],
        "weapon":{"typeid":"m4a1","faults":["fault_gun_blackpowder"]},
        "inv":[{"typeid":"pipe_cleaner"},{"typeid":"screwdriver"},{"typeid":"rag"},
            {"typeid":"bottle_plastic","contents":[{"typeid":"vinegar","charges":5}]}]}});
    let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
    let start = Start {
        campaign: true,
        seed: Some(42),
        bn_import: Some(&save),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    game.replay(";/pipe_cleaner.l").unwrap();
    shows(&game, &[("흑색화약 세척", "Clean blackpowder")]);
    game.key('.').unwrap();
    // The long job stops now and then, and the same keys go on with it.
    for _ in 0..40 {
        if game.mission.work_report().unwrap().completed {
            break;
        }
        game.replay(";/pipe_cleaner.l.").unwrap();
    }
    let report = game.mission.work_report().unwrap().clone();
    assert!(report.completed, "{report:?}");
    assert!(accepts(&game, report.clone()));
    let mut forged = report.clone();
    let kind = data.item_kind("pipe_cleaner").unwrap();
    let cleaner = game.mission.world.instances().find(|it| it.kind == kind);
    forged.item = cleaner.unwrap().id;
    forged.kind = "pipe_cleaner".into();
    assert!(!accepts(&game, forged));
    let mut forged = report;
    forged.action = crt_core::crafting::ItemWork::Maintain(
        crt_core::crafting::GunMaintenance::CleanBlackpowderAndLube,
    );
    assert!(!accepts(&game, forged));
}

/// A kit with charges of its own, as the furniture kits of the data and the
/// kits of some mods, pays from itself. The finished repair must pass the
/// check that the checkpoint loader runs, and no other holder may.
#[test]
fn gun_repair_paid_from_the_kits_own_charges_loads() {
    let (data, maps) = populated_catalog();
    let raw = serde_json::json!({"turn":90062,"player":{"name":"Ranger","str_max":8,"dex_max":8,
        "int_max":8,"per_max":8,"stamina":7654,"skills":{"mechanics":2},
        "worn":[{"typeid":"duffelbag"}],
        "weapon":{"typeid":"m4a1","damaged":1000},
        "inv":[{"typeid":"fake_gridsmallgunkit","charges":1000}]}});
    let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
    let start = Start {
        campaign: true,
        seed: Some(42),
        bn_import: Some(&save),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    game.replay(";/m4a1.m").unwrap();
    let report = game.mission.work_report().unwrap().clone();
    let kit = report.consumption.tools[0].id;
    assert_eq!(report.consumption.reusable, [kit].into());
    assert!(accepts(&game, report.clone()));
    let mut forged = report;
    forged.consumption.tools[0].id = kit + 1000;
    assert!(!accepts(&game, forged));
}

/// Opening the fault list of the selected gun keeps the search, so that the
/// list behind it is the one that the player left.
#[test]
fn a_gun_opened_from_a_search_keeps_the_search() {
    let (data, maps) = populated_catalog();
    let raw = serde_json::json!({"turn":90062,"player":{"name":"Ranger","str_max":8,"dex_max":8,
        "int_max":8,"per_max":8,"stamina":7654,
        "worn":[{"typeid":"duffelbag"}],
        "weapon":{"typeid":"m4a1","item_vars":{"dirt":"185"}},
        "inv":[{"typeid":"pipe_cleaner"}]}});
    let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
    let start = Start {
        campaign: true,
        seed: Some(42),
        bn_import: Some(&save),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    game.replay(";/m4a1.l").unwrap();
    assert!(game.menu.maintenance.is_some());
    assert_eq!(game.menu.filter, "m4a1");
}

/// The paid record of a kit repair names a cell that fits and one kit.
#[test]
fn a_forged_gun_repair_payment_is_refused() {
    let (data, maps) = populated_catalog();
    let raw = serde_json::json!({"turn":90062,"player":{"name":"Ranger","str_max":8,"dex_max":8,
        "int_max":8,"per_max":8,"stamina":7654,"skills":{"mechanics":2},
        "worn":[{"typeid":"duffelbag"}],
        "weapon":{"typeid":"m4a1","damaged":1000},
        "inv":[{"typeid":"large_repairkit"},
            {"typeid":"medium_battery_cell","contents":[{"typeid":"battery","charges":500}]}]}});
    let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
    let start = Start {
        campaign: true,
        seed: Some(42),
        bn_import: Some(&save),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    game.replay(";/m4a1.m").unwrap();
    let report = game.mission.work_report().unwrap().clone();
    assert!(accepts(&game, report.clone()));
    let forgeries: [fn(&mut crt_core::crafting::WorkReport); 6] = [
        |r| r.consumption.tools[0].id = 0,
        |r| r.consumption.tools[0].kind = "rag".into(),
        |r| r.consumption.tools[0].holder = Some(1),
        |r| r.consumption.reusable.clear(),
        |r| r.consumption.implant_j = 1,
        |r| {
            let holder = r.consumption.tools[0].id;
            r.consumption.reusable = [holder].into();
        },
    ];
    // A kit without charges of its own never pays from itself.
    let own: fn(&mut crt_core::crafting::WorkReport) = |r| {
        let kit = *r.consumption.reusable.first().unwrap();
        r.consumption.tools[0].id = kit;
        r.consumption.tools[0].kind = "large_repairkit".into();
    };
    for (n, forge) in forgeries.iter().chain([&own]).enumerate() {
        let mut forged = report.clone();
        forge(&mut forged);
        assert!(!accepts(&game, forged), "forgery {n}");
    }
}

/// The item menu offers to reinforce an intact bat, then tells the result of
/// the attempt in the words for a weapon, in both languages and sizes.
#[test]
fn an_intact_bat_offers_reinforcement_in_the_item_menu() {
    let mut game = shelter();
    // Reinforcing needs better light than mending, as in BN.
    let lamp = populated_catalog().0.item_kind("atomic_lamp").unwrap();
    game.mission.world.give_starting_item(lamp).unwrap();
    game.replay("aed;2").unwrap();
    let preview = game.mission.world.repair_preview(
        populated_catalog().0.recipe_catalog().unwrap(),
        2,
        &Default::default(),
    );
    assert!(preview.is_ok(), "{preview:?}");
    screens(&game, |lang, screen| {
        for hint in [lang.text("M 보강", "M reinforce"), "splinter"] {
            assert!(screen.contains(hint), "{hint}\n{screen}");
        }
    });
    game.key('m').unwrap();
    let done = game.mission.world.reinforced(2);
    screens(&game, |lang, screen| {
        let result = if done {
            lang.text("보강 완료", "Reinforced")
        } else {
            lang.text("보강 실패, 변화 없음", "Not reinforced")
        };
        assert!(screen.contains(result), "{screen}");
        if done {
            let status = lang.text("보강 손상 0/4", "Reinforced Wear 0/4");
            assert!(screen.contains(status), "{screen}");
        }
    });
}

/// A crafted halberd that breaks in a fight reports the held stick and how
/// many parts lie on the floor or are lost, at both minimum sizes.
#[test]
fn a_broken_halberd_names_its_parts() {
    let (data, maps) = populated_catalog();
    let start = Start {
        campaign: true,
        combat: true,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    let world = &mut game.mission.world;
    let at = world.player();
    for name in ["duct_tape", "blade", "stick_long"] {
        let kind = data.item_kind(name).unwrap();
        world.give_starting_item(kind).unwrap();
    }
    let recipes = data.recipe_catalog().unwrap();
    let id = world
        .craft(recipes, "makeshift_halberd", 1)
        .unwrap()
        .produced[0];
    if world.instance(id).unwrap().position.is_some() {
        world.apply(crt_core::Action::Pickup(id));
    }
    if let Some(other) = world.weapon_instance().filter(|&other| other != id) {
        world.apply(crt_core::Action::ToggleInstance(other));
    }
    if world.weapon_instance() != Some(id) {
        world.apply(crt_core::Action::ToggleInstance(id));
    }
    assert_eq!(world.weapon_instance(), Some(id));
    let zombie = crt_core::ZombieStats {
        hp: 500,
        speed: 1,
        vision_night: 2,
        melee_dice: 1,
        melee_dice_sides: 1,
        attack_cost: 100,
    };
    let toward = crt_core::Direction::ALL
        .into_iter()
        .find(|&d| {
            at.neighbor(d)
                .is_some_and(|p| world.spawn_zombie(p, zombie).is_ok())
        })
        .expect("free square");
    world.set_weapon_wear(crt_core::WeaponWear::Always);
    world.seed_combat(1);
    for _ in 0..100 {
        if world.instance(id).is_none() {
            break;
        }
        world.apply(crt_core::Action::Step(toward));
    }
    let parts = world.last_weapon_parts().to_vec();
    assert!(!parts.is_empty());
    let count = |fate| parts.iter().filter(|p| p.fate == fate).count();
    let floor = count(crt_core::PartFate::Dropped);
    let lost = count(crt_core::PartFate::Destroyed);
    let held = count(crt_core::PartFate::Held) == 1;
    assert!(held, "the seed leaves the stick in hand: {parts:?}");
    screens(&game, |lang, screen| {
        let line = format!(
            "{}  {} {floor}  {} {lost}  {}",
            lang.text("무기가 부서져 흩어짐", "Weapon broke apart"),
            lang.text("바닥", "floor"),
            lang.text("소실", "lost"),
            lang.text("쥠", "holding"),
        );
        assert!(screen.contains(&line), "{line}\n{screen}");
    });
}

/// A report can name what a tool of furniture paid. The save keeps it and the
/// reason of the stop, and a load refuses a payment that no craft writes, and
/// any such payment in a campaign of an earlier release.
#[test]
fn a_report_keeps_what_furniture_paid() {
    let (data, maps) = populated_catalog();
    for (mut game, new) in [(shelter(), true), (earlier(), false)] {
        game.replay("+/pointy_stick.*13.").unwrap();
        assert!(game.mission.world.current_craft().is_some());
        let at = serde_json::to_value(game.mission.world.player()).unwrap();
        let before = encode(&game);
        let load = |tool: &str, kj: u32| {
            let mut file: serde_json::Value = serde_json::from_slice(&before).unwrap();
            let report = &mut file["game"]["state"]["craft_report"];
            report["consumption"]["fixtures"] =
                serde_json::json!([{"at": at, "tool": tool, "kj": kj}]);
            report["outcome"] = serde_json::json!({"stop": "charges"});
            let bytes = crate::checkpoint::signed(file).unwrap();
            crate::checkpoint::decode_with_maps(&bytes, data, maps)
        };
        let loaded = load("fake_gridwelder", 5);
        assert_eq!(loaded.is_ok(), new, "{:?}", loaded.err());
        assert!(load("fake_gridwelder", 0).is_err());
        assert!(load("rock", 5).is_err());
        if let Ok(copy) = load("fake_gridwelder", 5) {
            let report = copy.mission.craft_report().unwrap();
            assert_eq!(report.consumption.fixtures[0].kj, 5);
            assert_eq!(
                report.outcome.as_ref().and_then(|o| o.stop),
                Some(crt_core::crafting::CraftStop::Charges)
            );
            assert_eq!(encode(&copy), encode(&reload(&copy)));
        }
    }
}

/// Fifteen pieces of meat need more heat than the shelter has, but not more
/// than a twentieth of it at the start. The preview says that the charges are
/// paid in parts, on both screen sizes and in both languages.
#[test]
fn the_preview_says_that_charges_are_paid_in_parts() {
    let mut game = shelter();
    game.replay("^,56b").unwrap();
    let world = &mut game.mission.world;
    let shelf = world.instance(19).unwrap().position.unwrap();
    world.place_item_by_id(shelf, "meat", 15).unwrap();
    game.replay("+/meat_cooked.*15").unwrap();
    screens(&game, |lang, screen| {
        let line = lang.text("충전량을 5%마다 나눠 씀", "Charges paid per 5%");
        assert!(screen.contains(line), "{screen}");
    });
}

/// An import with this weapon in the hands and these things in the bag, set up
/// so that a checkpoint of it can be loaded.
fn dusty_session(weapon: serde_json::Value, inv: serde_json::Value) -> Session<'static> {
    let (data, maps) = populated_catalog();
    let raw = serde_json::json!({"turn":90062,"player":{"name":"Ranger","str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":7654,
        "worn":[{"typeid":"duffelbag"}],"inv":inv,"weapon":weapon}});
    let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
    let start = Start {
        campaign: true,
        seed: Some(42),
        bn_import: Some(&save),
        ..Default::default()
    };
    let mut mission = start.prepare(data, Some(maps)).unwrap();
    let setup = crate::compat::Options::default()
        .setup(data, None, Some(save.clone()))
        .unwrap();
    crate::compat::activate(&mut mission, data, setup, &[]).unwrap();
    mission.activate_start().unwrap();
    Session::new(mission)
}

fn load_again(session: &Session<'_>) -> anyhow::Result<Session<'static>> {
    let (data, maps) = populated_catalog();
    let bytes = crate::checkpoint::encode(data, session)?;
    crate::checkpoint::decode_with_maps(&bytes, data, maps)
}

fn carried_id(session: &Session<'_>, name: &str) -> u64 {
    let data = &populated_catalog().0;
    let kind = data.item_kind(name).unwrap();
    let mut items = session.mission.world.instances();
    items.find(|it| it.kind == kind).unwrap().id
}

fn dust_word(lang: Language) -> &'static str {
    lang.text("  먼지", "  Dusty")
}

/// BN's "Dusty" from a save shows in the gun list, the fitted part's row and
/// the detail of a spare, in both languages and sizes. The method to wipe it
/// has Korean words, costs one second, replays and takes the word away.
#[test]
fn dusty_guns_are_named_and_wiped_clean() {
    let dust = ["fault_gun_clogged"];
    let mut game = dusty_session(
        serde_json::json!({"typeid":"glock_19","contents":[{"typeid":"red_dot_sight","faults":dust}]}),
        serde_json::json!([{"typeid":"m134","faults":dust}]),
    );
    let initial = game.mission.clone();
    let id = game.mission.world.weapon_instance().unwrap();
    let spare = carried_id(&game, "m134");
    for keys in [format!(";{id}"), format!(";{spare}"), format!(";{id}g")] {
        let mut list = Session::new(initial.clone());
        list.replay(&keys).unwrap();
        screens(&list, |lang, screen| {
            assert!(screen.contains(dust_word(lang)), "{keys}\n{screen}")
        });
    }
    // The JSON report says it of the wielded gun.
    let report = crate::report(&game.mission);
    assert_eq!(report["equipment"]["ranged"]["dusty"], true);
    game.replay(&format!(";{id}l")).unwrap();
    shows(
        &game,
        &[
            ("먼지 닦기", "Wipe clean"),
            ("먼지는 사격에 영향을", "Has no effect"),
            ("1.00s", "1.00s"),
        ],
    );
    game.key('.').unwrap();
    shows(&game, &[("먼지 닦기 완료", "You clean you")]);
    let report = crate::report(&game.mission);
    assert!(report["equipment"]["ranged"]["dusty"].is_null());
    let mut clean = Session::new(game.mission.clone());
    clean.replay(&format!(";{id}")).unwrap();
    screens(&clean, |lang, screen| {
        assert!(!screen.contains(dust_word(lang)), "{screen}")
    });
    let mut replay = Session::new(initial);
    replay.replay(game.commands()).unwrap();
    for world in [&game.mission.world, &replay.mission.world] {
        assert!(!world.dusty(id) && world.dusty(spare));
        assert_eq!(world.elapsed_moves(), 100);
    }
}

/// The status of a dusty pistol and the row of a loose dusty sight say so
/// before and after a reload. The sight is wiped on its own, and the game with
/// that report must load: the loader takes a mended gun mod only when it is
/// dusty's. The same report beside the still dusty sight is refused.
#[test]
fn a_loose_dusty_sight_is_wiped_and_the_game_loads() {
    let dust = ["fault_gun_clogged"];
    let game = dusty_session(
        serde_json::json!({"typeid":"glock_19","faults":dust}),
        serde_json::json!([{"typeid":"red_dot_sight","faults":dust}]),
    );
    let id = game.mission.world.weapon_instance().unwrap();
    let sight = carried_id(&game, "red_dot_sight");
    // The row of the selected item is the one with its number.
    let row = |session: &Session<'_>, item: u64, dusty: bool| {
        let mut list = Session::new(session.mission.clone());
        list.replay(&format!(";{item}")).unwrap();
        screens(&list, |lang, screen| {
            assert_eq!(screen.contains(dust_word(lang)), dusty, "{screen}");
        });
    };
    let loaded = load_again(&game).unwrap();
    for item in [id, sight] {
        row(&game, item, true);
        row(&loaded, item, true);
    }

    let mut wiped = Session::new(game.mission.clone());
    wiped.replay(&format!(";{sight}l.")).unwrap();
    assert!(!wiped.mission.world.dusty(sight) && wiped.mission.world.dusty(id));
    row(&wiped, sight, false);
    let report = wiped.mission.work_report().unwrap().clone();
    assert!(report.completed);
    load_again(&wiped).unwrap();
    assert!(accepts(&wiped, report.clone()));
    // A turn of waiting pays for the moves that the report claims.
    let mut early = Session::new(game.mission.clone());
    early.replay(".").unwrap();
    assert!(!accepts(&early, report));
}

/// What: a paused book job shows the `B` hint in the item list, the paused
/// `Study` report with `B` after an interruption, and the `B` resume line on
/// the first screen at time 0 in KO and EN at both 56x21 and 80x24. Why:
/// players must see what work waits and which key continues it. How: start a
/// `dusty_session` carrying `manual_pistol`, check the `B` hint after pausing
/// via a nearby hostile, and verify checkpoint reload accepts the paused report.
#[test]
fn paused_book_work_shows_hint_report_and_start_line() {
    let mut game = dusty_session(
        serde_json::json!(null),
        serde_json::json!([{"typeid": "manual_pistol"}]),
    );
    let book = carried_id(&game, "manual_pistol");
    // Spawn a hostile in sight so reading stops immediately with a paused report.
    let at = crt_core::Point {
        x: game.mission.world.player().x + 2,
        y: game.mission.world.player().y,
    };
    let _ = game.mission.world.spawn_monster(at, "mon_zombie");
    // The import begins at one in the morning.
    assert_eq!(
        game.mission.world.apply(crt_core::Action::ToggleLight),
        crt_core::Outcome::LightOn
    );
    game.mission
        .item_work(book, crt_core::crafting::ItemWork::Study)
        .unwrap();
    let report = game.mission.work_report().unwrap().clone();
    assert!(report.remaining.is_some());
    assert!(accepts(&game, report));
    screens(&game, |lang, screen| {
        assert!(screen.contains(lang.text("B 계속", "B resume")), "{screen}");
    });
    let mut list = Session::new(game.mission.clone());
    list.replay(&format!(";{book}")).unwrap();
    for lang in [Language::Ko, Language::En] {
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let screen = sized_frame(&list, lang, cols, rows);
            assert!(
                screen.contains(lang.text("B 작업 계속", "B resume")),
                "{screen}"
            );
        }
    }
}

/// What: `Mission::restore_work` accepts split-armor `Refit` reports whose
/// fitted average rises (`50 -> 90`) for both `Destroyed` items and `Refitted`
/// items after a body-size change, and rejects a forged average (`50 -> 91`).
/// Why: `mission/crafting.rs` previously checked `t.after <= t.encumbrance` and
/// then depended on the live item instance and current size multiplier. How:
/// build a PID-scoped catalog containing a `[1, 100]` split garment and run
/// `restore_work` for `Destroyed`, `Refitted` (with `FIT` and `TINY`), and bad.
#[test]
fn split_armor_refit_report_restores_when_refitted_or_destroyed() {
    use crt_core::crafting::{
        Adjustment, Consumption, ItemWork, RepairChance, RepairOutcome, RepairResult,
        TailoringPreview, WorkReport,
    };
    let mut game = shelter();
    static SPLIT: OnceLock<Catalog> = OnceLock::new();
    let dir = std::env::temp_dir().join(format!("crt_b1_split_mission_{}", std::process::id()));
    let data = SPLIT.get_or_init(|| {
        let raw = serde_json::json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2},
            {"type":"material","id":"cotton","name":"cotton","density":1,"specific_heat_liquid":1,"specific_heat_solid":1,"latent_heat":1,"bash_resist":1,"cut_resist":1,"bullet_resist":1,"elec_resist":1,"fire_resist":1,"chip_resist":1},
            {"type":"TOOL","id":"sewing_kit","name":"sewing kit","symbol":";","volume":"250 ml","weight":"100 g"},
            {"type":"GENERIC","id":"rag","name":"rag","symbol":",","volume":"100 ml","weight":"50 g"},
            {
                "type":"ARMOR",
                "id":"split_odd",
                "name":"split odd",
                "material":["cotton"],
                "volume":"1 L",
                "weight":"100 g",
                "material_thickness":1,
                "flags":["VARSIZE","FIT"],
                "armor_portion_data":[
                    {"covers":["arm_l"],"coverage":100,"encumbrance":1},
                    {"covers":["torso"],"coverage":100,"encumbrance":100}
                ]
            },
            {"type":"mutation","id":"TEST_TINY","name":"tiny","points":0,"body_size":"TINY"}
        ]);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("items.json"), raw.to_string()).unwrap();
        Catalog::load_for_mission(&dir).unwrap()
    });
    let spec: MapSpec =
        serde_json::from_value(serde_json::json!({"rows":["."],"terrain":{".":"t_floor"}}))
            .unwrap();
    let mut world = World::new(spec.build(data).unwrap(), crt_core::Point { x: 0, y: 0 }).unwrap();
    world.enable_wave(crt_core::Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    world.enable_mutations(&["TEST_TINY"]).unwrap();
    world.enable_repair_outcomes(1).unwrap();
    world.enable_tailoring_adjustments().unwrap();
    world.enable_garment_sizing().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let kind = data.item_kind("split_odd").unwrap();
    let id = world.give_starting_item(kind).unwrap();
    world.advance_time(100).unwrap();
    game.mission.world = world;

    let report = |item: u64, outcome: RepairOutcome, after_dmg: Option<u32>, after_enc: u16| {
        let components = if outcome == RepairOutcome::Destroyed {
            Vec::new()
        } else {
            vec![crt_core::crafting::Usage {
                id: 90,
                kind: "rag".into(),
                count: 1,
                holder: None,
                recoverable: false,
            }]
        };
        WorkReport {
            action: ItemWork::Repair,
            item,
            kind: "split_odd".into(),
            moves: 100,
            produced: Vec::new(),
            consumption: Consumption {
                components,
                ..Consumption::default()
            },
            completed: true,
            skill: None,
            practice: 0,
            learned: Default::default(),
            repair: Some(RepairResult {
                chance: RepairChance {
                    tool: "sewing_kit".into(),
                    material: "rag".into(),
                    needed: 1,
                    success: 5000,
                    damage: 1000,
                    tailoring: Some(TailoringPreview {
                        action: Adjustment::Refit,
                        moves: 100,
                        charges: 0,
                        encumbrance: 50,
                        after: after_enc,
                    }),
                },
                outcome,
                before: 0,
                after: after_dmg,
            }),
            recovery: None,
            remaining: None,
            lesson: None,
            gun_repair: None,
        }
    };
    assert!(accepts(
        &game,
        report(id, RepairOutcome::Refitted, Some(0), 90)
    ));
    assert!(accepts(
        &game,
        report(999, RepairOutcome::Destroyed, None, 90)
    ));
    assert!(!accepts(
        &game,
        report(id, RepairOutcome::Refitted, Some(0), 91)
    ));
}

/// Checks: choosing Ignore on an interrupted craft accumulates crafting moves
/// across all resumed stretches instead of keeping only the last interval.
/// Why: #368 reported `Crafted  1.00s` for a 10s `hairpin_picklock` after
/// ignoring the distraction at 1s. How: start the exact Surrounded/Cemetery
/// seed 10 `jdelinquent` game, craft `hairpin_picklock`, verify pause at 1s,
/// press `'i'` on the interrupt panel, check `report.moves == 1000`, KO/EN
/// craft feedback, and checkpoint reload.
#[test]
fn craft_ignore_accumulates_total_elapsed_moves() {
    let (data, maps) = populated_catalog();
    let options = crt_core::character::CharacterOptions {
        scenario: "surrounded".into(),
        location: Some("sloc_cemetery".into()),
        profession: "jdelinquent".into(),
        age: Some(18),
        name: Some("Case".into()),
        freeform: true,
        map_start: true,
        ..Default::default()
    };
    let mut game = Session::new(
        Start {
            campaign: true,
            seed: Some(10),
            survivor: Some(Survivor::new(data)),
            character: Some(&options),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    game.mission.craft("hairpin_picklock", 1).unwrap();
    let paused = game.mission.craft_report().unwrap().clone();
    assert!(!paused.completed);
    game.scenario_controls.interrupted = Some(crate::controls::interrupt::Interruption {
        at: game.mission.world.elapsed_moves(),
        task: crate::controls::interrupt::Task::Craft,
        kind: crate::controls::interrupt::Distraction::HostileNear,
        ignored: std::collections::BTreeSet::new(),
        reason: crate::messages::Message::new(crate::view::marks::Tone::Warn, "좀비", "zombie"),
        rest: None,
    });
    game.open_panel("interrupted").unwrap();
    game.pick("interrupted", 4, '.').unwrap();
    let done = game.mission.craft_report().unwrap();
    assert!(done.completed);
    assert_eq!(done.moves, 1000);
    assert_eq!(game.mission.world.elapsed_moves(), 1000);
    let en = View {
        language: Language::En,
        color: false,
    }
    .craft_feedback(&game.mission, 80)
    .unwrap();
    assert!(en.contains("10.00s"), "{en}");
    let ko = View {
        language: Language::Ko,
        color: false,
    }
    .craft_feedback(&game.mission, 80)
    .unwrap();
    assert!(ko.contains("10.00s"), "{ko}");
    let reloaded = reload(&game);
    assert_eq!(reloaded.mission.craft_report(), Some(done));
}

/// What: on `surrounded`/`sloc_cemetery`/`jdelinquent` (seeds 3, 5, and 8),
/// starting or resuming `hairpin_picklock` never returns silently paused
/// without an interrupt question when an enemy flickers out of sight and back
/// in; answering `Ignore` completes the craft or asks about a different threat
/// (#369). Why: `ask_about` restricted `Look::seen_again` to `Task::Job` and
/// `stretch` hardcoded `Ok(false)` for `Task::Craft`. How: run the production
/// `craft` / `ask_about` / `interrupted` panel path across seeds 3, 5, and 8.
#[test]
fn craft_never_pauses_silently_and_ignore_finishes_or_asks() {
    let (data, maps) = populated_catalog();
    for seed in [3, 5, 8] {
        let options = crt_core::character::CharacterOptions {
            scenario: "surrounded".into(),
            location: Some("sloc_cemetery".into()),
            profession: "jdelinquent".into(),
            age: Some(18),
            name: Some("Case".into()),
            freeform: true,
            map_start: true,
            ..Default::default()
        };
        let mut game = Session::new(
            Start {
                campaign: true,
                scenario_world: true,
                seed: Some(seed),
                survivor: Some(Survivor::new(data)),
                character: Some(&options),
                ..Default::default()
            }
            .build(data, Some(maps))
            .unwrap(),
        );
        let look = crate::controls::rest::Look::new(&game.mission.world);
        game.mission.craft("hairpin_picklock", 1).unwrap();
        game.ask_about(&look, crate::controls::interrupt::Task::Craft);
        if game.mission.world.current_craft().is_some() {
            assert!(
                game.scenario_controls.interrupted.is_some(),
                "seed {seed} paused silently on initial craft at {} moves",
                game.mission.world.elapsed_moves()
            );
            game.open_panel("interrupted").unwrap();
            game.pick("interrupted", 4, '.').unwrap();
            assert!(
                game.mission.craft_report().unwrap().completed
                    || game.scenario_controls.interrupted.is_some(),
                "seed {seed} paused silently after Ignore at {} moves",
                game.mission.world.elapsed_moves()
            );
        } else {
            assert!(game.mission.craft_report().unwrap().completed);
        }
    }
}
