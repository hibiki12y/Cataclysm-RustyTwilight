use super::*;

/// The east window of a real shelter gives way to the object, so a save of the
/// question has the coordinates of a scenario.
pub(super) fn beside(object: &str) -> (Session<'static>, Point) {
    let mut game = shelter();
    let world = &mut game.mission.world;
    let at = world.player().neighbor(Direction::East).unwrap();
    put(world, at, object);
    (game, at)
}

fn put(world: &mut World, at: Point, object: &str) {
    let zone = world.active_zone().to_owned();
    if world.map().catalog().furniture(object).is_some() {
        world.place_test_terrain(&zone, at, "t_floor").unwrap();
        world.place_test_furniture(at, object).unwrap();
    } else {
        world.place_test_terrain(&zone, at, object).unwrap();
    }
}

pub(super) fn give(game: &mut Session, item: &str) -> u64 {
    let world = &mut game.mission.world;
    let kind = world.map().catalog().item_kind(item).unwrap();
    world.give_starting_item(kind).unwrap()
}

pub(super) fn title(game: &Session, language: Language) -> String {
    current(game, language).expect("a question").title
}

pub(super) fn tile(game: &Session, at: Point) -> (String, Option<String>) {
    let cell = game.mission.world.map().at(at).unwrap();
    (
        cell.terrain.id.clone(),
        cell.furniture.map(|f| f.id.clone()),
    )
}

/// What: an object with one use asks BN's question, and No costs nothing.
/// Why: a menu with a single row said nothing about the object. How: examine
/// each object, compare both languages and answer no.
#[test]
fn a_single_use_asks_the_question_of_bn() {
    for (object, item, en, ko) in [
        (
            "t_pit",
            "2x4",
            "Place a plank over the pit?",
            "구덩이에 나무판을 올립니까?",
        ),
        (
            "t_pit_covered",
            "rock",
            "Remove cover?",
            "덮개를 제거합니까?",
        ),
        (
            "f_dahlia",
            "shovel",
            "Pick dahlia?",
            "달리아에서 채집합니까?",
        ),
        (
            "f_dahlia",
            "rock",
            "You don't have a digging tool to dig up roots.  Pick dahlia anyway?",
            "뿌리를 파낼 도구가 없습니다.",
        ),
        (
            "f_egg_sackws",
            "rock",
            "Harvest the spider egg sack?",
            "거미 알주머니을(를) 수확합니까?",
        ),
        (
            "t_pedestal_temple",
            "petrified_eye",
            "Place your petrified eye on the pedestal?",
            "가지고 있는 돌 눈 조각을 받침대 위에 올려두겠습니까?",
        ),
        ("t_switch_rg", "rock", "Flip the ", "을(를) 누릅니까?"),
    ] {
        let (mut game, at) = beside(object);
        give(&mut game, item);
        let before = tile(&game, at);
        examine(&mut game, '6');
        assert!(title(&game, Language::En).starts_with(en), "{object}");
        assert!(title(&game, Language::Ko).contains(ko), "{object}");
        let list = current(&game, Language::En).unwrap();
        let keys: Vec<_> = list.rows.iter().filter_map(|r| r.shortcut).collect();
        assert_eq!(keys, ['y', 'n'], "{object}");
        assert_same(&game, &reload(&game), object);
        game.key('n').unwrap();
        assert_eq!(game.mode, Mode::Move, "{object}");
        assert_eq!(game.mission.world.elapsed_moves(), 0, "{object}");
        assert_eq!(tile(&game, at), before, "{object}");
        assert!(game.commands().is_empty(), "{object}");
    }
}

/// What: Yes does the work of the question through the ordinary job. Why: the
/// question replaces the row, so the recorded command must stay the same. How:
/// cover a pit and take the cover off again, then replay the commands.
#[test]
fn yes_runs_the_only_use() {
    let (mut game, at) = beside("t_pit");
    give(&mut game, "2x4");
    game.initial = game.mission.clone();
    examine(&mut game, '6');
    game.key('y').unwrap();
    assert_eq!(tile(&game, at).0, "t_pit_covered");
    assert!(game.visible_messages().any(|(_, m)| m
        .message
        .text(Language::Ko)
        .contains("구덩이에 나무판을 올렸습니다.")));
    examine(&mut game, '6');
    game.key('y').unwrap();
    assert_eq!(tile(&game, at).0, "t_pit");
    assert_eq!(tile(&replayed(&game), at).0, "t_pit");
}

/// What: a body without a shape is asked before it slips between bars. Why: BN
/// asks the same, and nobody else gets a choice. How: examine the bars with and
/// without the mutation, answer yes and stand between them.
#[test]
fn only_a_shapeless_body_is_asked_to_slip_through_bars() {
    for amorphous in [false, true] {
        let mut game = room();
        let at = HOME.neighbor(Direction::East).unwrap();
        let world = &mut game.mission.world;
        if amorphous {
            world.enable_mutations(&["AMORPHOUS"]).unwrap();
        }
        put(world, at, "t_bars");
        examine(&mut game, '6');
        if !amorphous {
            assert_eq!(game.mode, Mode::Move);
            continue;
        }
        assert_eq!(title(&game, Language::En), "Slip through the metal bars?");
        assert_eq!(title(&game, Language::Ko), "쇠창살을(를) 빠져나갑니까?");
        game.key('y').unwrap();
        assert_eq!(game.mission.world.player(), at);
        let said = |language, words: &str| {
            let mut log = game.visible_messages();
            log.any(|(_, m)| m.message.text(language).contains(words))
        };
        assert!(said(Language::Ko, "미끄러지듯이"));
        assert!(said(Language::En, "slide right between"));
    }
}

/// What: an object that cannot be used says why, without a menu and for free.
/// Why: a disabled row read only "No". How: examine each object without the
/// tool that it needs. A pit without a plank only gets its name, as in BN.
#[test]
fn an_unusable_object_gives_its_reason() {
    for (object, en, ko) in [
        (
            "f_rubble",
            "If only you had a shovel…",
            "삽이 있었더라면...",
        ),
        (
            "t_tree_maple",
            "You need a tool to drill the crust to tap this maple tree.",
            "단풍나무에 삽관하려면 껍질을 뚫을 도구가 필요합니다.",
        ),
        (
            "t_pedestal_temple",
            "This pedestal is engraved in eye-shaped diagrams",
            "이 받침대는 눈 모양의 도형이 새겨져 있고",
        ),
        (
            "t_card_robofac",
            "You have never seen this card reader model before.",
            "이 카드 인식기 모델은 처음 보는 종류입니다.",
        ),
        (
            "t_dirtmound",
            "It is too cold to plant anything now.",
            "너무 추워서 어떤 것도 심을 수 없습니다.",
        ),
        ("t_pit", "That is a pit.", "입니다."),
    ] {
        let (mut game, _) = beside(object);
        examine(&mut game, '6');
        assert_eq!(game.mode, Mode::Move, "{object}");
        assert!(
            message(&game, Language::En).starts_with(en),
            "{object}: {}",
            message(&game, Language::En)
        );
        assert!(message(&game, Language::Ko).contains(ko), "{object}");
        assert_eq!(game.mission.world.elapsed_moves(), 0, "{object}");
        assert!(game.commands().is_empty(), "{object}");
    }
}

/// What: rubble is cleared at once, but asks when a creature stands on it.
/// Why: BN `iexamine::rubble`. How: the same shovel with and without a zombie
/// on the square. A creature is examined first, so ask for the question alone.
#[test]
fn a_shovel_clears_rubble_without_a_question() {
    let (mut game, at) = beside("f_rubble");
    give(&mut game, "shovel");
    examine(&mut game, '6');
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(tile(&game, at).1, None);
    assert!(game.mission.world.elapsed_moves() > 0);
    assert!(game.commands().starts_with("{work:"));
    let (mut game, at) = beside("f_rubble");
    give(&mut game, "shovel");
    let world = &mut game.mission.world;
    let jobs = world.examine_offers(at);
    assert!(super::super::question::immediate(world, at, &jobs));
    world.spawn_monster(at, "mon_zombie").unwrap();
    let jobs = world.examine_offers(at);
    assert!(!super::super::question::immediate(world, at, &jobs));
    let asked = super::super::question::of(&game, at, &jobs, Language::En);
    assert!(asked.is_some());
}

/// What: the reader of a laboratory takes the science card, and a refusal
/// leads to the hacking question. Why: examining it offered only hacking, so a
/// player with the card could not get in. How: refuse the card, check the
/// second page through a save, attempt a hack without a tool, then swipe.
#[test]
fn a_laboratory_reader_asks_for_the_card_and_then_for_a_hack() {
    let (mut game, at) = beside("t_card_science");
    let door = at.neighbor(Direction::South).unwrap();
    put(&mut game.mission.world, door, "t_door_metal_locked");
    let card = give(&mut game, "id_science");
    examine(&mut game, '6');
    assert_eq!(title(&game, Language::En), "Swipe your ID card?");
    game.key('n').unwrap();
    for game in [&game, &reload(&game)] {
        assert_eq!(
            title(game, Language::En),
            "Attempt to hack this card-reader?"
        );
        assert_eq!(title(game, Language::Ko), "이 카드 인식기를 해킹합니까?");
    }
    game.key('y').unwrap();
    assert!(message(&game, Language::En).contains("enough charges"));
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert!(game.commands().is_empty());
    examine(&mut game, '6');
    game.key('y').unwrap();
    assert_eq!(tile(&game, door).0, "t_door_metal_c");
    assert!(game.mission.world.instance(card).is_none());
    assert_eq!(game.mission.world.elapsed_moves(), 100);
}

/// What: a mound of earth with a seed in the pack opens the choice of the
/// seed. Why: BN `iexamine::dirtmound` has no menu before it. How: examine
/// without seeds and with them, then with an item on the mound, which BN refuses.
#[test]
fn a_mound_goes_straight_to_the_seeds() {
    let (data, _) = checkout();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows": ["...", "...", "..."], "fill_ter": "t_dirtmound"}))
            .unwrap();
    let here = Point { x: 1, y: 1 };
    let at = Point { x: 2, y: 1 };
    let mut world = World::new(spec.build(data).unwrap(), here).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    let mut game = shelter();
    let profile = game.mission.character().unwrap().clone();
    world.set_survivor(profile.survivor(data)).unwrap();
    world.enable_training(&profile).unwrap();
    world
        .enable_settlement(Calendar::new(28, 12, 14).unwrap())
        .unwrap();
    game.mission.world = world;
    examine(&mut game, '6');
    assert_eq!(message(&game, Language::En), "You have no seeds to plant.");
    give(&mut game, "seed_wheat");
    examine(&mut game, '6');
    assert_eq!(game.mode, Mode::Homestead);
    assert_eq!(game.homestead.input, crate::controls::HomesteadInput::Sow);
    game.cancel();
    game.mission.world.place_single_by_id(at, "rock").unwrap();
    examine(&mut game, '6');
    assert_eq!(game.mode, Mode::Nearby);
    assert!(game
        .visible_messages()
        .any(|(_, m)| m.message.text(Language::En) == "Something's lying there…"));
}

/// What: a working cloning vat asks before it kills the specimen. Why: one key
/// on a list with a single row ended twelve hours of work. How: fill the vat,
/// say no, which changes nothing, and then yes.
#[test]
fn a_cloning_vat_asks_before_it_kills_the_specimen() {
    let (mut game, at) = beside("f_cloning_vat");
    give(&mut game, "embryo_empty");
    let world = &mut game.mission.world;
    let west = world.player().neighbor(Direction::West).unwrap();
    let dna = world.place_single_by_id(west, "dna").unwrap();
    let species = ("specimen_sample".to_owned(), "mon_chicken".to_owned());
    let write = world.update_item_state(dna, |state| state.vars.extend([species]));
    write.unwrap();
    examine(&mut game, '6');
    let start = current(&game, Language::En).unwrap().rows[0].id;
    game.pick("examine", start, '.').unwrap();
    assert_eq!(tile(&game, at).1.as_deref(), Some("f_cloning_vat_active"));

    examine(&mut game, '6');
    let asked = title(&game, Language::Ko);
    assert!(
        asked.starts_with("배양 과정을 취소합니까? 내부 개체가 사망할 것입니다. (남은 시간 "),
        "{asked}"
    );
    game.key('n').unwrap();
    assert_eq!(tile(&game, at).1.as_deref(), Some("f_cloning_vat_active"));
    examine(&mut game, '6');
    game.key('y').unwrap();
    assert_eq!(tile(&game, at).1.as_deref(), Some("f_cloning_vat"));
}

/// What: examining a non-empty vending machine with no cash card must still
/// warn and open the read-only stock list, while an empty vending machine
/// refuses immediately. Why: reproduces #510 (matching BN
/// `src/iexamine.cpp:938-940` after #343 removed `$0.00` wrapper rows).
#[test]
fn vending_without_cash_card_warns_and_shows_stock() {
    let (mut game, at) = beside("f_vending_c");
    assert_eq!(game.mission.world.cash_card_balance(), 0);
    examine(&mut game, '6');
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(
        message(&game, Language::En),
        "The vending machine is empty."
    );

    game.mission.world.place_single_by_id(at, "chips").unwrap();
    examine(&mut game, '6');
    let list = current(&game, Language::En).expect("vending stock panel");
    assert!(!list.rows.is_empty());
    assert!(list.rows.iter().all(|r| !r.enabled));
    assert!(game
        .visible_messages()
        .any(|(_, m)| m.message.text(Language::En)
            == "You need some money on a cash card to buy things."));
    assert!(game
        .visible_messages()
        .any(|(_, m)| m.message.text(Language::Ko)
            == "물건을 구매하려면 현금이나 현금카드가 있어야 합니다."));
}
