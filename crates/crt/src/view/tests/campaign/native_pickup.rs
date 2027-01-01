//! BN `handle_problematic_pickup` for a survivor from a BN world, who takes
//! things from the short list of the things nearby.
use serde_json::{json, Value};

use super::{
    open_vessel::{charges, one, press, reloaded, replays, shows, spilled, survivor},
    *,
};

/// A knife in the hand, a sheath, and this bag.
fn start(bag: &str, ground: Value) -> Session<'static> {
    let gear = json!({"weapon":{"typeid":"pockknife"},
        "worn":[{"typeid":bag},{"typeid":"bootsheath"}]});
    survivor(gear, ground)
}

fn held(game: &Session) -> Option<u64> {
    game.mission.world.weapon_instance()
}

/// What: an engine that is too heavy, a bucket with a rag and a sheet without
/// room ask the same question as in a new world. Why: the list refused the
/// engine without a word, wore the sheet and spilled the bucket unasked. How:
/// open each question, read it, load it, answer it and replay the records.
#[test]
fn an_imported_survivor_is_asked_about_a_difficult_pickup() {
    let engine = || start("backpack", json!([{"typeid":"v12_combustion"}]));
    let mut game = engine();
    let (id, knife) = (one(&game, "v12_combustion"), held(&game).unwrap());
    press(&mut game, ",\n");
    shows(&game, &[("너무 무겁다!", "is too heavy!")]);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    let mut game = reloaded(&game);
    press(&mut game, "w");
    shows(
        &game,
        &[
            ("내려놓습니까?", "Stop wielding"),
            ("소지품에 넣기", "Store in inventory"),
            ("물건 버리기", "Drop item"),
            ("착용하기", "Wear item"),
            ("ankle sheath (왼쪽)에 넣기", "Store in ankle sheath (left)"),
        ],
    );
    press(&mut game, "4");
    assert_eq!(held(&game), Some(id));
    let sheath = one(&game, "bootsheath");
    let world = &game.mission.world;
    assert!(world.nested(sheath).any(|it| it.id == knife));
    replays(&game, engine());

    let rag = json!([{"typeid":"bucket","contents":{"items":[{"typeid":"rag","charges":1}]}}]);
    let mut game = start("backpack", rag.clone());
    let bucket = one(&game, "bucket");
    press(&mut game, ",\n");
    shows(&game, &[("비어 있지 않으면", "while it's not empty")]);
    press(&mut game, "s");
    let it = game.mission.world.instance(bucket).unwrap();
    assert_eq!(it.position, None);
    assert_eq!(held(&game).map(|id| id == bucket), Some(false));
    replays(&game, start("backpack", rag));

    let mut game = start("jacket_leather", json!([{"typeid":"sheet"}]));
    let sheet = one(&game, "sheet");
    press(&mut game, ",\n");
    shows(
        &game,
        &[("보관 공간이 부족합니다.", "Not enough capacity to stash")],
    );
    press(&mut game, "\u{1b}");
    let it = game.mission.world.instance(sheet).unwrap();
    assert!(it.position.is_some());
    press(&mut game, ",\nW");
    assert!(game.mission.world.instance(sheet).unwrap().equipped);
}

/// What: with wine in the hands the same question goes on to BN's question
/// about the vessel and its drink. Why: the wine would be lost at the feet
/// unasked. How: pour it out to the east and put the glass away, or drop it full, and
/// each time hold the engine at the end.
#[test]
fn a_drink_in_the_hands_gets_its_place_before_a_pickup() {
    let start = || {
        let glass = json!({"typeid":"glass","contents":{"items":[
            {"typeid":"wine_noir","charges":10}]}});
        let gear = json!({"weapon":glass,"worn":[{"typeid":"backpack"}]});
        survivor(gear, json!([{"typeid":"v12_combustion"}]))
    };
    for (keys, left) in [("1g6", 0), ("2", 10)] {
        let mut game = start();
        let (id, glass) = (one(&game, "v12_combustion"), held(&game).unwrap());
        press(&mut game, ",\nw");
        shows(
            &game,
            &[(
                "내용물을 비우고 소지품에 넣기",
                "Spill contents and store in inventory",
            )],
        );
        let mut game = reloaded(&game);
        press(&mut game, &keys[..1]);
        if left == 0 {
            shows(&game, &[("무엇을 합니까?", "What to do with the")]);
        }
        let mut game = reloaded(&game);
        press(&mut game, &keys[1..]);
        assert_eq!(held(&game), Some(id), "{keys}");
        assert_eq!(charges(&game, glass), left);
        let east = spilled(&game, "wine_noir", Some(crt_core::Direction::East));
        assert_eq!(east, 10 - u32::from(left));
        let stored = game.mission.world.instance(glass).unwrap();
        assert_eq!(stored.position.is_none(), left == 0);
        replays(&game, start());
    }
}

/// What: with wine in the hands, `w` in the pickup window asks about the glass
/// first and then takes the knife from the floor.
/// Why: the knife goes straight into the hands now, and the wine must not be
/// lost at the feet unasked.
/// How: load the question, pour the wine out to the east, and replay the
/// records.
#[test]
fn a_drink_in_the_hands_gets_its_place_before_the_floor() {
    let start = || {
        let glass = json!({"typeid":"glass","contents":{"items":[
            {"typeid":"wine_noir","charges":10}]}});
        let gear = json!({"weapon":glass,"worn":[{"typeid":"backpack"}]});
        survivor(gear, json!([{"typeid":"pockknife"}]))
    };
    let mut game = start();
    let (knife, glass) = (one(&game, "pockknife"), held(&game).unwrap());
    press(&mut game, "gw");
    shows(&game, &[("내려놓습니까?", "Stop wielding")]);
    assert_eq!(held(&game), Some(glass));
    let mut game = reloaded(&game);
    press(&mut game, "1g6");
    assert_eq!(held(&game), Some(knife));
    assert_eq!(charges(&game, glass), 0);
    let glass = game.mission.world.instance(glass).unwrap();
    assert_eq!(glass.position, None);
    replays(&game, start());
}

/// What: a survivor of BN who holds a jacket, a sandwich or a book still
/// holds it after the import and after a save.
/// Why: the import put on the jacket or left the others in the bag, since
/// none of them is a weapon.
/// How: import a survivor with each thing in the hands.
#[test]
fn an_imported_survivor_keeps_what_the_hands_hold() {
    for name in ["jacket_leather", "sandwich_t", "textbook_business"] {
        let gear = json!({"weapon":{"typeid":name},"worn":[{"typeid":"backpack"}]});
        let game = survivor(gear, json!([]));
        let id = one(&game, name);
        assert_eq!(held(&game), Some(id), "{name}");
        assert_eq!(held(&reloaded(&game)), Some(id), "{name}");
    }
}

/// What: g opens the pickup window of a new game in a world from Bright
/// Nights. Why: the player could only take one thing at a time from the short
/// list. How: mark two of three things, load the open window, take both and
/// replay the records, whose keys still mean what they did.
#[test]
fn an_imported_survivor_marks_things_in_the_pickup_window() {
    let ground = || json!([{"typeid":"rag"},{"typeid":"pockknife"},{"typeid":"rock"}]);
    let mut game = start("backpack", ground());
    let ids = ["rag", "rock"].map(|kind| one(&game, kind));
    press(&mut game, "g");
    assert!(game.menu.pickup.is_some());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    for id in ids {
        game.scenario_action(&format!("pickup/toggle/{id}"))
            .unwrap();
    }
    let mut game = reloaded(&game);
    press(&mut game, "\n");
    let world = &game.mission.world;
    assert!(ids
        .iter()
        .all(|&id| world.instance(id).unwrap().position.is_none()));
    let floor = world
        .instances()
        .filter(|it| it.position == Some(world.player()));
    assert_eq!(floor.count(), 1);
    replays(&game, start("backpack", ground()));
}

/// What: `w` on a line of the pickup window takes the whole pile of dried
/// meat in hand, also when the bag has no room for the old weapon. A marked
/// part of a pile that no bag holds asks the same question about that part.
/// Why: BN keeps the pieces in one item, so its hands never take only one.
/// How: lay two packs down, hold them with free hands, with a knife that
/// goes into a backpack and with one that has no pocket, and with a glass of
/// wine, answer, load and replay.
#[test]
fn w_in_the_pickup_window_takes_the_whole_pile() {
    let ground = || json!([{"typeid":"jerky","charges":3},{"typeid":"jerky","charges":2}]);
    for (gear, keys, units) in [
        (json!({"worn":[{"typeid":"backpack"}]}), "gw", 5),
        (
            json!({"weapon":{"typeid":"pockknife"},"worn":[{"typeid":"backpack"}]}),
            "gw",
            5,
        ),
        (json!({"weapon":{"typeid":"pockknife"}}), "gw2", 5),
        (
            json!({"weapon":{"typeid":"glass","contents":{"items":[
                {"typeid":"wine_noir","charges":10}]}}}),
            "gw2",
            5,
        ),
        (json!({}), "g4l\nw", 4),
    ] {
        let start = || survivor(gear.clone(), ground());
        let mut game = start();
        let mut keys = keys.chars().peekable();
        while let Some(key) = keys.next() {
            if keys.peek().is_none() {
                game = reloaded(&game);
            }
            press(&mut game, &key.to_string());
        }
        let world = &game.mission.world;
        let meat = held(&game).unwrap_or_else(|| panic!("{}", frame(&game, Language::En)));
        assert_eq!(world.item_id(world.instance(meat).unwrap().kind), "jerky");
        assert_eq!(world.item_units(meat), units, "{gear}");
        let all = world
            .instances()
            .filter(|it| it.kind == world.instance(meat).unwrap().kind);
        let all: u32 = all.map(|it| world.item_units(it.id)).sum();
        assert_eq!(all, 5);
        reloaded(&game);
        replays(&game, start());
    }
}

/// Open pickup over four bottles from a BN save. Both clients must distinguish
/// clean water, plain water, a labelled bottle and an empty one before pickup.
#[test]
fn pickup_window_shows_liquid_identity_in_vessels() {
    use crate::view::snapshot::Snapshot;

    let ground = json!([
        {"typeid":"bottle_plastic","contents":{"items":[{"typeid":"water_clean","charges":2}]}},
        {"typeid":"bottle_plastic","contents":{"items":[{"typeid":"water","charges":1}]}},
        {"typeid":"bottle_plastic","item_vars":{"item_label":"Ada"},
         "contents":{"items":[{"typeid":"water_clean","charges":1}]}},
        {"typeid":"bottle_plastic"}
    ]);
    let mut game = start("backpack", ground);
    press(&mut game, "g");
    assert!(game.menu.pickup.is_some());

    for lang in [Language::En, Tongue::bundled_korean()] {
        let web = Snapshot::for_web(&game, Default::default(), lang);
        let sheet = serde_json::to_value(web.inventory.unwrap()).unwrap();
        let rows = sheet["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 4);
        let screen = sized_frame(&game, lang, 80, 24);
        let narrow = sized_frame(&game, lang, MIN_COLS, MIN_ROWS);
        for (name, amount) in [
            (
                lang.text("깨끗한 물 (플라스틱 병)", "clean water (plastic bottle)"),
                "2/2",
            ),
            (
                lang.text("물 (플라스틱 병)", "water (plastic bottle)"),
                "1/2",
            ),
            (lang.text("깨끗한 물 (Ada)", "clean water (Ada)"), "1/2"),
            (lang.text("플라스틱 병", "plastic bottle"), "×1"),
        ] {
            let row = rows
                .iter()
                .find(|r| r["name"] == name)
                .unwrap_or_else(|| panic!("{name} missing from {rows:?}"));
            assert_eq!(row["selection"]["units"], 1);
            assert_eq!(row["quantity"], amount);
            assert!(
                screen
                    .lines()
                    .any(|line| line.contains(&format!("- {name} ")) && line.contains(amount)),
                "{screen}"
            );
            let first = name.split_once(" (").map_or(name, |(drink, _)| drink);
            assert!(narrow.contains(&format!("- {first} ")), "{narrow}");
        }
    }
}
