//! The autodoc, the autoclave and the lift from the examine key.
use super::super::stations::LETTERS;
use super::question::{beside, give, title};
use super::*;
use crate::{mission::Start, translate::Tongue, view::View};
use crt_core::{
    character::CharacterOptions,
    community::{NpcAction, TalkLock},
};

fn labels(game: &Session) -> Vec<String> {
    let list = current(game, Language::En).expect("a menu");
    list.rows.iter().map(|r| r.cells[0].clone()).collect()
}

/// The browser shows a `Language::Loaded`: its Korean reads as `Language::Ko`,
/// and a language without a translation reads as English.
fn assert_loaded(game: &Session) {
    let japanese = Tongue::from_po(
        "ja_JP",
        "msgid \"\"\nmsgstr \"Content-Type: text/plain; charset=UTF-8\\n\"\n\"Content-Transfer-Encoding: 8bit\\n\"\n",
    );
    for (loaded, plain) in [
        (Tongue::bundled_korean(), Language::Ko),
        (japanese, Language::En),
    ] {
        let [a, b] = [loaded, plain].map(|l| current(game, l).expect("a menu"));
        assert_eq!((a.title, a.passage), (b.title, b.passage));
        assert_eq!(a.rows, b.rows);
    }
}

fn set(game: &mut Session, at: Point, terrain: &str) {
    let world = &mut game.mission.world;
    let zone = world.active_zone().to_owned();
    world.place_test_terrain(&zone, at, terrain).unwrap();
}

/// What: the autodoc looks for a couch and a patient before it shows the menu
/// of BN. Why: CRT only said "That is an Autodoc Mk. XI". How: examine it
/// without a couch, from beside the couch and while lying on it, then try
/// treatments that a healthy survivor does not need.
#[test]
fn the_autodoc_needs_a_patient_on_its_couch() {
    let (mut game, at) = beside("f_autodoc");
    examine(&mut game, '6');
    assert!(message(&game, Language::En).starts_with("No connected couches found."));
    let here = game.mission.world.player();
    let world = &mut game.mission.world;
    let far = at.neighbor(Direction::East).unwrap();
    let zone = world.active_zone().to_owned();
    world.place_test_terrain(&zone, far, "t_floor").unwrap();
    world.place_test_furniture(far, "f_autodoc_couch").unwrap();
    examine(&mut game, '6');
    assert!(message(&game, Language::En).starts_with("No patient found located"));

    let world = &mut game.mission.world;
    world.place_test_furniture(here, "f_autodoc_couch").unwrap();
    game.initial = game.mission.clone();
    examine(&mut game, '6');
    assert_eq!(
        title(&game, Language::En),
        "Autodoc Mk. XI.  Status: Online.  Please choose operation"
    );
    let list = current(&game, Language::En).unwrap();
    let keys: String = list.rows.iter().filter_map(|r| r.shortcut).collect();
    assert_eq!(keys, "iuswrb");
    // Every line stands alone, because the screens drop line breaks, and the
    // blank lines of BN stay.
    let passage = list.passage.unwrap();
    // The browser gets the colours of BN, the other screens the plain text.
    assert!(passage.marked[0].contains("<color_red> WARNING"));
    assert_eq!(passage.marked.len(), passage.paragraphs.len());
    let lines = passage.paragraphs;
    assert_eq!(lines[0], " /!\\ WARNING: Operator missing /!\\");
    assert_eq!(lines.iter().filter(|line| line.is_empty()).count(), 2);
    assert!(lines.contains(&" Arm splints: 0".to_owned()));
    assert_loaded(&game);

    game.key('w').unwrap();
    assert_eq!(
        message(&game, Language::En),
        "You don't have any wounds that need treatment."
    );
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    examine(&mut game, '6');
    game.key('i').unwrap();
    assert_eq!(game.mode, Mode::Powers);
    assert_eq!(game.powers.page, crate::controls::PowersPage::Install);
    game.cancel();

    examine(&mut game, '6');
    game.key('b').unwrap();
    assert_eq!(game.panel().unwrap().id, "blood-analysis");
    let spent = game.mission.world.elapsed_moves();
    assert!(spent >= 400, "{spent}");
    game.cancel();
    assert_eq!(replayed(&game).mission.world.elapsed_moves(), spent);
}

/// What: an autoclave opens the list of implants to sterilize. Why: BN
/// `autoclave_empty`; CRT only named the furniture. How: examine it with
/// nothing to sterilize, which BN answers with one line.
#[test]
fn an_autoclave_without_implants_says_so() {
    let (mut game, _) = beside("f_autoclave");
    give(&mut game, "rock");
    examine(&mut game, '6');
    assert_eq!(
        message(&game, Language::En),
        "You don't have any devices to sterilize."
    );
}

/// An office tower with the survivor on a square of its lift, and the key
/// toward the controls.
fn tower() -> (Session<'static>, char) {
    let (data, maps) = checkout();
    let options = CharacterOptions {
        name: Some("Kim".into()),
        scenario: "irs_auditing".into(),
        profession: "irs".into(),
        location: Some("sloc_office_tower".into()),
        map_start: true,
        freeform: true,
        ..Default::default()
    };
    let start = Start {
        campaign: true,
        scenario_world: true,
        frontier_spawns: Some(false),
        seed: Some(42),
        character: Some(&options),
        survivor: Some(Survivor::new(data)),
        combat: true,
        ranged: true,
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    let world = &mut game.mission.world;
    let is = |p: Point, id: &str| world.map().at(p).is_some_and(|c| c.terrain.id == id);
    let (lift, dir) = (0..world.map().height())
        .flat_map(|y| (0..world.map().width()).map(move |x| Point { x, y }))
        .filter(|&p| is(p, "t_elevator"))
        .find_map(|p| {
            Direction::ALL.into_iter().find_map(|d| {
                let at = p.neighbor(d)?;
                is(at, "t_elevator_control").then_some((p, d))
            })
        })
        .expect("a lift with controls");
    // Leave the map and come back onto the lift.
    let home = world.active_zone().to_owned();
    world.draw_native_neighbor(maps, Direction::North).unwrap();
    let next = world.visited_zones().find(|id| *id != home).unwrap();
    let next = next.to_owned();
    let map = world.zone_map(&next).unwrap();
    let field = (0..map.height())
        .flat_map(|y| (0..map.width()).map(move |x| Point { x, y }))
        .filter(|&p| map.standing_cost(p).is_some())
        .find(|&p| world.clone().place_in_zone(&next, None, p).is_ok())
        .unwrap();
    world.place_in_zone(&next, None, field).unwrap();
    world.place_in_zone(&home, None, lift).unwrap();
    (game, crate::controls::step_key(dir))
}

/// What: the controls of a lift list its floors and take the survivor there
/// with what lies on the lift. Why: BN `iexamine::elevator`; in a scenario CRT
/// only named the controls, so no building lift moved. How: start in an office
/// tower, drop a stone, ride to another floor and back, and compare the
/// recorded commands and a saved game.
#[test]
fn a_lift_takes_the_survivor_and_the_items_to_the_chosen_floor() {
    let (mut game, toward) = tower();
    // A save names the start of the game, so it keeps the built one.
    let built = game.initial.clone();
    let here = game.mission.world.player();
    let world = &mut game.mission.world;
    let rock = world.map().catalog().item_kind("rock").unwrap();
    let is_lift = |w: &World, p| w.elevator_tiles(w.player()).contains(&p);
    let side = Direction::ALL
        .into_iter()
        .find(|&d| here.neighbor(d).is_some_and(|p| is_lift(world, (p.x, p.y))))
        .expect("a lift of more than one square");
    world
        .place_item(here.neighbor(side).unwrap(), rock, 3)
        .unwrap();
    game.initial = game.mission.clone();
    let from = game.mission.world.elevation();
    let before = game.mission.world.elapsed_moves();
    examine(&mut game, toward);
    assert_eq!(
        title(&game, Language::En),
        "Please select destination floor"
    );
    let floors = labels(&game);
    assert!(floors.len() > 1, "{floors:?}");
    assert!(floors.iter().all(|f| !f.contains('_')), "{floors:?}");
    let list = current(&game, Language::En).unwrap();
    let stay = list.rows.iter().find(|r| !r.enabled).expect("this floor");
    assert!(stay.cells[0].ends_with("(this floor)"));
    let go = list.rows.iter().find(|r| r.enabled).unwrap();
    let (key, to) = (go.shortcut.unwrap(), go.cells[0].clone());
    let to: i8 = to.split('F').next().unwrap().trim().parse().unwrap();
    assert!(game.key(stay.shortcut.unwrap()).is_err() || game.mode == Mode::Panel);
    game.key(key).unwrap();

    let world = &game.mission.world;
    assert_eq!(world.elevation(), to);
    assert!(world.on_lift());
    assert_eq!(world.elapsed_moves(), before, "BN takes no time");
    let stones = |w: &World| {
        w.items_at(w.player().neighbor(side).unwrap())
            .iter()
            .filter(|&&(kind, _)| kind == rock)
            .map(|&(_, n)| n)
            .sum::<u32>()
    };
    assert_eq!(stones(world), 3);
    let again = replayed(&game);
    assert_eq!(again.mission.world.player(), world.player());
    assert_eq!(again.mission.world.elevation(), to);

    game.initial = built;
    let mut game = reload(&game);
    assert_eq!(game.mission.world.elevation(), to);
    let near = game.mission.world.player();
    let toward = Direction::ALL
        .into_iter()
        .find(|&d| {
            near.neighbor(d)
                .is_some_and(|p| game.mission.world.examine_action(p) == Some("elevator"))
        })
        .expect("controls on the other floor");
    examine(&mut game, crate::controls::step_key(toward));
    let list = current(&game, Language::En).unwrap();
    let back = list
        .rows
        .iter()
        .find(|r| r.cells[0].starts_with(&format!("{from:3}F")))
        .expect("the first floor");
    game.key(back.shortcut.unwrap()).unwrap();
    assert_eq!(game.mission.world.elevation(), from);
    assert_eq!(stones(&game.mission.world), 3);
}

/// What: controls without a lift answer that nothing happens. Why: the panel
/// of BN would be empty. How: put controls beside the survivor in the shelter.
#[test]
fn controls_without_a_shaft_do_not_respond() {
    let mut game = shelter();
    let at = game.mission.world.player().neighbor(Direction::East);
    set(&mut game, at.unwrap(), "t_elevator_control");
    examine(&mut game, '6');
    assert_eq!(
        message(&game, Language::En),
        "The elevator does not respond."
    );
}

/// What: choosing an elevator floor while standing beside (not on) the cab
/// instructs the survivor to step onto the elevator instead of saying the
/// elevator does not respond.
/// Why: reproduces #432 (`stations.rs` previously called `dead_lift()`).
/// How: reuse `tower()`, move onto a walkable non-elevator tile next to the
/// control panel, examine the panel, and pick an enabled floor.
#[test]
fn elevator_off_cab_asks_to_stand_on_lift() {
    let (mut game, toward) = tower();
    let lift = game.mission.world.player();
    let dir = Direction::ALL
        .into_iter()
        .find(|&d| crate::controls::step_key(d) == toward)
        .unwrap();
    let ctrl = lift.neighbor(dir).unwrap();
    let is_elev = |game: &Session, p| {
        game.mission
            .world
            .map()
            .at(p)
            .is_some_and(|c| c.terrain.flags.contains("ELEVATOR"))
    };
    let (back, off) = Direction::ALL
        .into_iter()
        .filter_map(|d| ctrl.neighbor(d))
        .find_map(|p| {
            let back = Direction::ALL
                .into_iter()
                .find(|&d| p.neighbor(d) == Some(ctrl))?;
            (!is_elev(&game, p) && game.mission.world.map().standing_cost(p).is_some())
                .then_some((back, p))
        })
        .unwrap_or_else(|| {
            let p = Direction::ALL
                .into_iter()
                .filter_map(|d| ctrl.neighbor(d))
                .find(|&p| !is_elev(&game, p))
                .expect("non-elevator square beside elevator control");
            set(&mut game, p, "t_floor");
            let back = Direction::ALL
                .into_iter()
                .find(|&d| p.neighbor(d) == Some(ctrl))
                .unwrap();
            (back, p)
        });
    let zone = game.mission.world.active_zone().to_owned();
    let other = game
        .mission
        .world
        .visited_zones()
        .find(|id| *id != zone)
        .unwrap()
        .to_owned();
    let field = {
        let map = game.mission.world.zone_map(&other).unwrap();
        (0..map.height())
            .flat_map(|y| (0..map.width()).map(move |x| Point { x, y }))
            .filter(|&p| map.standing_cost(p).is_some())
            .find(|&p| {
                game.mission
                    .world
                    .clone()
                    .place_in_zone(&other, None, p)
                    .is_ok()
            })
            .unwrap()
    };
    game.mission
        .world
        .place_in_zone(&other, None, field)
        .unwrap();
    game.mission.world.place_in_zone(&zone, None, off).unwrap();
    assert!(!game.mission.world.on_lift());
    examine(&mut game, crate::controls::step_key(back));
    let list = current(&game, Language::En).unwrap();
    let go = list.rows.iter().find(|r| r.enabled).unwrap();
    game.key(go.shortcut.unwrap()).unwrap();
    assert_eq!(message(&game, Language::En), "Stand on the elevator first.");
    assert_eq!(message(&game, Language::Ko), "먼저 승강기 위에 올라서세요.");
}

/// What: a shower or a bathtub is used from its own square, with the choices
/// of BN, and blood has to go first. Why: CRT only said "That is a shower".
/// How: examine it from beside it, then on it with blood on the floor, clean,
/// and ask for a wash without water; open the liquid of the bathtub.
#[test]
fn a_shower_is_used_from_its_own_square() {
    let (mut game, _) = beside("f_shower");
    examine(&mut game, '6');
    assert_eq!(
        message(&game, Language::En),
        "You need to stand on the shower tile to use it."
    );

    let here = game.mission.world.player();
    let world = &mut game.mission.world;
    world.place_test_furniture(here, "f_shower").unwrap();
    world
        .add_field(here, crt_core::FieldKind::Blood, 1)
        .unwrap();
    game.initial = game.mission.clone();
    examine(&mut game, '5');
    assert_eq!(title(&game, Language::En), "Shower Booth");
    assert_eq!(labels(&game), ["Clean the blood away"]);
    assert!(message(&game, Language::En).starts_with("This shower is too bloody to use."));
    game.key('1').unwrap();
    assert_eq!(game.mission.world.wash_place(here).unwrap().bloody, 0);
    examine(&mut game, '5');
    let rows = labels(&game);
    assert!(rows[0].starts_with("Take a ") && rows[0].ends_with("shower"));
    assert!(rows[1].ends_with("shower and cleanse yourself"));
    assert_loaded(&game);
    game.key('1').unwrap();
    assert!(message(&game, Language::En).starts_with("Need 6.0 L of water for a shower"));
    assert!(game.panel().is_none());

    let world = &mut game.mission.world;
    world.place_test_furniture(here, "f_bathtub").unwrap();
    examine(&mut game, '5');
    assert_eq!(title(&game, Language::En), "Bathtub");
    assert_eq!(labels(&game).last().unwrap(), "Manage stored contents");
    game.key('9').unwrap();
    assert!(message(&game, Language::En).starts_with("This keg is empty."));
}

/// What: BN asks before a nerve cluster is torn, and does not ask at a fungal
/// flower. Why: CRT only named them. How: examine both and confirm the first.
#[test]
fn living_furniture_answers_the_examine_key() {
    let (mut game, at) = beside("f_alien_nerve");
    examine(&mut game, '6');
    assert_eq!(
        title(&game, Language::En),
        "This looks important.  Tear open nerve cluster?"
    );
    game.key('y').unwrap();
    let furniture = |game: &Session, at| {
        let cell = game.mission.world.map().at(at).unwrap();
        cell.furniture.map(|f| f.id.clone())
    };
    assert_eq!(furniture(&game, at).as_deref(), Some("f_alien_scar"));

    let (mut game, at) = beside("f_flower_fungal");
    examine(&mut game, '6');
    assert_eq!(furniture(&game, at), None);
}

/// What: an intercom without anyone behind it says so. Why: BN `intercom`.
/// How: examine one far from any resident.
#[test]
fn a_silent_intercom_says_that_no_one_responds() {
    let (mut game, _) = beside("t_intercom");
    examine(&mut game, '6');
    assert_eq!(message(&game, Language::En), "No one responds.");
}

/// What: an intercom with someone behind it opens the conversation. Why: BN
/// `intercom` calls `talk_to` for a speaker within 10 squares, also out of
/// sight. How: put the Hub's speaker behind it, near and then hidden by walls.
#[test]
fn an_intercom_lets_its_speaker_talk() {
    for walled in [false, true] {
        let (mut game, at) = beside("t_intercom");
        let east = |p: Point| p.neighbor(Direction::East).unwrap();
        let there = east(east(at));
        for y in 0..3 {
            let wall = if walled { "t_wall_metal" } else { "t_floor" };
            let x = east(at).x;
            set(&mut game, Point { x, y: at.y + y - 1 }, wall);
        }
        set(&mut game, there, "t_floor");
        let world = &mut game.mission.world;
        let id = world.spawn_npc("robofac_intercom", there).unwrap();
        examine(&mut game, '6');
        assert_eq!(
            game.mission.world.talking_to(),
            Some(id),
            "walled: {walled}"
        );
        assert_eq!(game.panel().unwrap().id, "talk");
        let talk = game.mission.world.conversation(id).expect("a talk");
        assert!(!talk.replies.is_empty(), "walled: {walled}");
        let title = |lang| current(&game, lang).unwrap().title;
        assert_eq!(title(Tongue::bundled_korean()), "인터콤");
        assert_eq!(title(Language::En), "the intercom");
    }
}

/// What: the speaker behind the intercom can be talked into trading, up to the
/// trade screen. Why: this reply was locked with the name of a variable,
/// because a mission sets the same variable. How: a good speaker opens the
/// talk again, which moves the dice, until the question works, and then takes
/// the reply that starts the trade.
#[test]
fn an_intercom_can_be_talked_into_a_trade() {
    let (mut game, at) = beside("t_intercom");
    let there = at.neighbor(Direction::East).unwrap();
    set(&mut game, there, "t_floor");
    let world = &mut game.mission.world;
    for _ in 0..200 {
        world.practice("speech", 10_000, 10);
    }
    let id = world.spawn_npc("robofac_intercom", there).unwrap();
    let asks = "I was just looking for valuables, maybe I can trade with you instead?";
    let row = |game: &Session, text: &str| {
        let list = current(game, Language::En).unwrap();
        let row = list.rows.into_iter().find(|r| r.cells[0].contains(text));
        row.unwrap_or_else(|| panic!("no {text:?}"))
    };
    examine(&mut game, '6');
    for _ in 0..50 {
        let mut world = game.mission.world.clone();
        let replies = world.conversation(id).unwrap().replies;
        let ask = replies.iter().position(|r| r.text == asks).unwrap();
        world.interact_npc(id, NpcAction::Reply(ask)).unwrap();
        if world.conversation(id).unwrap().topic == "TALK_ROBOFAC_INTERCOM_TRADE" {
            break;
        }
        game.key('x').unwrap();
        examine(&mut game, '6');
    }
    let ask = row(&game, asks);
    assert!(ask.enabled, "{ask:?}");
    game.pick("talk", ask.id, '.').unwrap();
    let topic = game.mission.world.conversation(id).unwrap().topic;
    assert_eq!(topic, "TALK_ROBOFAC_INTERCOM_TRADE", "{ask:?}");
    game.pick("talk", row(&game, "…").id, '.').unwrap();
    assert_eq!(game.mode, Mode::Community);
    let view = View {
        language: Tongue::bundled_korean(),
        color: false,
    };
    let frame = view.frame(&game, 80, 24);
    assert!(frame.contains("인터콤   잔액"), "{frame}");
}

/// What: no reason for a locked reply shows an internal name. Why: players saw
/// `npctalk_var_…` in the intercom's replies. How: ask for the reason of locks
/// with a variable, an effect and a mission, and of one with an item.
#[test]
fn a_locked_reply_shows_no_internal_names() {
    let (game, _) = beside("t_intercom");
    let world = &game.mission.world;
    let why =
        |lock: &TalkLock, lang| crate::view::community::topics::lock_reason(world, lang, lock);
    for id in ["npctalk_var_dialogue_a_b", "drunk", "MISSION_JOB"] {
        for lock in [
            TalkLock::Mission(id.into()),
            TalkLock::Unsupported(id.into()),
        ] {
            for lang in [Language::Ko, Language::En] {
                let text = why(&lock, lang);
                assert!(!text.contains(id) && text.ends_with('.'), "{text}");
            }
        }
    }
    let paper = TalkLock::Mission("2x4".into());
    assert_eq!(why(&paper, Language::En), "Decided by a mission: plank");
}

/// What: the rock with the holes is described in both languages. Why: BN
/// `iexamine::fault` shows this text and nothing else happens. How: examine it
/// and compare the text and the clock.
#[test]
fn a_fault_describes_its_holes() {
    let (mut game, _) = beside("t_fault");
    examine(&mut game, '6');
    let text = message(&game, Language::En);
    assert!(text.starts_with("This wall is perfectly vertical."));
    assert!(text.ends_with("long, twisted, distended limbs."), "{text}");
    let text = message(&game, Language::Ko);
    assert!(text.starts_with("이 벽은 완벽한 수직이며"));
    assert!(text.ends_with("뒤틀려 있습니다."), "{text}");
    assert_eq!(game.mission.world.elapsed_moves(), 0);
}

fn keys(game: &Session) -> String {
    let list = current(game, Language::En).expect("a menu");
    list.rows
        .iter()
        .map(|r| {
            let key = r.shortcut.unwrap_or('?');
            if r.enabled {
                key.to_string()
            } else {
                format!("({key})")
            }
        })
        .collect()
}

/// What: the smoking rack has the title, letters and amounts of BN, and asks
/// for the food on a page of its own. Why: CRT showed "Select an action" and
/// one row for each food. How: examine it empty, load meat and too little fuel
/// and then enough, light it, and look at the menu of the lit rack.
#[test]
fn a_smoking_rack_has_the_menu_of_bn() {
    let (mut game, _) = beside("f_smoking_rack");
    examine(&mut game, '6');
    assert_eq!(
        title(&game, Language::En),
        "What to do with the smoking rack:"
    );
    assert_eq!(keys(&game), "i(l)(f)(r)");
    assert!(labels(&game)[1].ends_with("insert some items for smoking first"));
    assert_eq!(labels(&game)[3], "Reload with charcoal… you don't have any");
    game.cancel();

    for item in ["meat", "charcoal", "charcoal", "lighter"] {
        give(&mut game, item);
    }
    game.initial = game.mission.clone();
    examine(&mut game, '6');
    assert_eq!(keys(&game), "i(l)fr");
    let insert = labels(&game)[2].clone();
    assert_eq!(
        insert,
        "Insert items for smoking… remaining capacity is 20.00 L"
    );
    game.key('f').unwrap();
    assert_eq!(title(&game, Language::Ko), "훈제 선반에 무엇을 넣습니까?");
    let ko = current(&game, Language::Ko).unwrap().rows[0].cells[0].clone();
    assert!(!ko.contains(|c: char| c.is_ascii_alphabetic()), "{ko}");
    game.key('1').unwrap();
    game.key('\n').unwrap();
    game.cancel();
    examine(&mut game, '6');
    assert!(labels(&game)[1].contains("need extra 100 charges of charcoal"));
    assert_eq!(keys(&game), "i(l)(f)er", "no more meat");
}

/// What: the compactor asks for the metal, with the names in the language of
/// the player. Why: its rows held English names in the Korean text. How: put
/// scrap on it and read the list in both languages.
#[test]
fn a_compactor_asks_for_the_metal() {
    let (mut game, at) = beside("f_recycler");
    let world = &mut game.mission.world;
    let scrap = world.map().catalog().item_kind("scrap").unwrap();
    world.place_item(at, scrap, 40).unwrap();
    examine(&mut game, '6');
    assert_eq!(title(&game, Language::En), "Recycle what metal?");
    assert_eq!(title(&game, Language::Ko), "어떤 금속을 재활용합니까?");
    for row in current(&game, Language::Ko).unwrap().rows {
        let text = &row.cells[0];
        assert!(!text.contains(|c: char| c.is_ascii_alphabetic()), "{text}");
    }
}

/// What: the names of BN inside a Korean sentence of a rule are translated and
/// anything else stays. Why: a rule knows only the English names. How: a list,
/// a longer name that holds a shorter one, and words that are no names.
#[test]
fn a_korean_sentence_holds_korean_names() {
    for (text, shown) in [
        (
            "내용물: charcoal (200), towel (1)",
            "내용물: 목탄 (200), 수건 (1)",
        ),
        ("chunk of steel (Steel)", "강철 조각 (강철)"),
        ("CBM 2.5 L", "CBM 2.5 L"),
        ("목탄", "목탄"),
    ] {
        assert_eq!(Language::korean_names(text), shown);
    }
}

/// What: the nanofabricator asks for a template, then for one of its recipes,
/// then for the units of a liquid, and names what is missing. Why: CRT showed
/// all recipes of all templates in one list and asked for 10000 units first.
/// How: examine it without a template, with a template of the power group, and
/// with canisters; dispense 2 units and replay the game.
#[test]
fn a_nanofabricator_asks_as_bn_does() {
    let (mut game, at) = beside("f_nanofab_portable");
    examine(&mut game, '6');
    assert_eq!(
        message(&game, Language::En),
        "You don't have any usable templates."
    );
    let id = give(&mut game, "standard_template_construct");
    let world = &mut game.mission.world;
    world
        .update_item_state(id, |state| {
            let group = "nanofab_template_power".to_owned();
            state.vars.insert("NANOFAB_GROUP_ID".into(), group);
        })
        .unwrap();
    game.initial = game.mission.clone();
    examine(&mut game, '6');
    assert_eq!(
        title(&game, Language::En),
        "Introduce nanofabricator template:"
    );
    assert_eq!(labels(&game), ["nanofabricator template"]);
    game.key('1').unwrap();
    assert_eq!(title(&game, Language::En), "Choose a recipe:");
    let rows = labels(&game);
    let diesel = rows.iter().position(|r| r.starts_with("diesel [")).unwrap();
    let ko = current(&game, Tongue::bundled_korean()).unwrap().rows[diesel].cells[0].clone();
    assert!(ko.starts_with("경유"), "{ko}");
    let key = LETTERS.chars().nth(diesel).unwrap();
    game.key(key).unwrap();
    assert_eq!(
        message(&game, Language::En),
        "These components are missing: nanomaterial canister (5)"
    );

    give(&mut game, "nanomaterial");
    game.initial = game.mission.clone();
    if game.panel().is_none() {
        examine(&mut game, '6');
        game.key('1').unwrap();
    }
    game.key(key).unwrap();
    let edit = game.panel().unwrap().edit.clone().expect("an amount");
    assert_eq!(edit.label[1], "Dispense how many units?");
    assert_eq!(edit.text, "1");
    // Escape leaves no other list open, and neither does the answer.
    game.key('\u{1b}').unwrap();
    assert_eq!(game.mode, Mode::Move);
    examine(&mut game, '6');
    game.key('1').unwrap();
    game.key(key).unwrap();
    Table::new(&game).press(Input::Backspace, &mut game);
    game.type_text("2").unwrap();
    game.key('\n').unwrap();
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(poured(&game, at), 2);
    let state = |game: &Session| serde_json::to_value(game.mission.world.snapshot().unwrap());
    assert_eq!(state(&game).unwrap(), state(&replayed(&game)).unwrap());
}

/// What: a nanofabricator dispensing liquid with a carried container prompts
/// for the container (or the ground), pours into the chosen bottle, and spills
/// any overflow onto the fabricator square while restoring open prompts from a
/// save. Why: BN `iexamine::nanofab` calls `liquid_handler::handle_all_liquid`
/// (`src/iexamine.cpp:444`) instead of pouring straight onto the floor. How:
/// give a reachable plastic bottle holding 2 units less than its diesel
/// capacity, dispense 3 units into it, check it fills completely and 1 unit
/// spills at the body, verify save/restore on the container menu, and verify
/// ground choice with a carried bottle pours everything onto `at`.
#[test]
fn a_nanofabricator_pours_liquid_into_a_chosen_container() {
    let (mut game, at) = beside("f_nanofab_portable");
    let tpl = give(&mut game, "standard_template_construct");
    game.mission
        .world
        .update_item_state(tpl, |state| {
            let group = "nanofab_template_power".to_owned();
            state.vars.insert("NANOFAB_GROUP_ID".into(), group);
        })
        .unwrap();
    give(&mut game, "nanomaterial");
    let floor = game.mission.world.player();
    let bottle = crt_core::Direction::ALL
        .into_iter()
        .filter_map(|d| floor.neighbor(d))
        .find_map(|p| {
            game.mission
                .world
                .place_single_by_id(p, "bottle_plastic")
                .ok()
        })
        .expect("a free square beside the survivor");
    let diesel_kind = game
        .mission
        .world
        .map()
        .catalog()
        .item_kind("diesel")
        .unwrap();
    let cap = game.mission.world.remaining_charges(bottle, diesel_kind);
    assert!(cap > 2, "expected bottle capacity > 2, got {cap}");
    let prefill = cap - 2;
    game.mission
        .world
        .place_liquid(bottle, diesel_kind, prefill)
        .unwrap();

    examine(&mut game, '6');
    game.key('1').unwrap();
    let rows = labels(&game);
    let diesel = rows.iter().position(|r| r.starts_with("diesel [")).unwrap();
    game.key(LETTERS.chars().nth(diesel).unwrap()).unwrap();
    assert_eq!(title(&game, Language::En), "Container for diesel");
    let opts = labels(&game);
    assert!(
        opts.iter()
            .any(|l| l == &format!("plastic bottle ({prefill}/{cap})")),
        "{opts:?}"
    );
    assert!(opts.iter().any(|l| l == "Pour on the ground"), "{opts:?}");

    // Save and reload while the container selection page is open.
    let reloaded = reload(&game);
    assert_eq!(reloaded.panel(), game.panel());
    assert_eq!(
        current(&reloaded, Language::En).map(|l| (l.title, l.rows)),
        current(&game, Language::En).map(|l| (l.title, l.rows))
    );
    game = reloaded;

    // Pick the bottle and dispense 3 units (1 more than the remaining room).
    game.key('1').unwrap();
    let edit = game.panel().unwrap().edit.clone().expect("an amount");
    assert_eq!(edit.label[1], "Dispense how many units?");
    Table::new(&game).press(Input::Backspace, &mut game);
    game.type_text("3").unwrap();
    game.key('\n').unwrap();
    assert_eq!(game.mode, Mode::Move);
    let inside = game.mission.world.contents(bottle).expect("filled bottle");
    assert_eq!(game.mission.world.item_id(inside.kind), "diesel");
    assert_eq!(inside.charges, cap);
    assert_eq!(poured(&game, at), 1);

    // Choosing "Pour on the ground" with another container in reach still pours to floor.
    let bottle2 = give(&mut game, "bottle_plastic");
    examine(&mut game, '6');
    game.key('1').unwrap();
    game.key(LETTERS.chars().nth(diesel).unwrap()).unwrap();
    let ground_idx = labels(&game)
        .iter()
        .position(|l| l == "Pour on the ground")
        .unwrap();
    game.key(LETTERS.chars().nth(ground_idx).unwrap()).unwrap();
    Table::new(&game).press(Input::Backspace, &mut game);
    game.type_text("2").unwrap();
    game.key('\n').unwrap();
    assert!(game.mission.world.contents(bottle2).is_none());
    assert_eq!(poured(&game, at), 3);
}

/// The units of diesel on a square.
fn poured(game: &Session, at: Point) -> u32 {
    let world = &game.mission.world;
    let kind = world.map().catalog().item_kind("diesel").unwrap();
    world
        .ground_instances_at(at)
        .filter(|it| it.kind == kind)
        .map(|it| u32::from(world.pack_charges(it.id).unwrap_or(1)))
        .sum()
}

/// What: a game saved with a window of the nanofabricator open goes on from
/// that window. Why: a browser that loses its connection saves the open window,
/// and a window that a save cannot restore locks the player out of the game.
/// How: save and open the game at the template, at the recipe and at the
/// amount, compare the window and go on until 2 units of diesel are made.
#[test]
fn an_open_window_of_the_nanofabricator_survives_a_save() {
    for window in ["template", "recipe", "amount"] {
        let (mut game, at) = beside("f_nanofab_portable");
        let id = give(&mut game, "standard_template_construct");
        let world = &mut game.mission.world;
        world
            .update_item_state(id, |state| {
                let group = "nanofab_template_power".to_owned();
                state.vars.insert("NANOFAB_GROUP_ID".into(), group);
            })
            .unwrap();
        give(&mut game, "nanomaterial");
        examine(&mut game, '6');

        for step in ["template", "recipe", "amount"] {
            if step == window {
                let opened = reload(&game);
                assert_eq!(opened.panel(), game.panel(), "{window}");
                let shown = |game: &Session| current(game, Language::En).map(|l| (l.title, l.rows));
                assert_eq!(shown(&opened), shown(&game), "{window}");
                game = opened;
            }
            match step {
                "template" => game.key('1').unwrap(),
                "recipe" => {
                    let rows = labels(&game);
                    let diesel = rows.iter().position(|r| r.starts_with("diesel [")).unwrap();
                    game.key(LETTERS.chars().nth(diesel).unwrap()).unwrap();
                }
                _ => {
                    assert_eq!(game.text_field().expect("an amount").text, "1");
                    Table::new(&game).press(Input::Backspace, &mut game);
                    game.type_text("2").unwrap();
                    game.key('\n').unwrap();
                }
            }
        }
        assert_eq!(game.mode, Mode::Move, "{window}");
        assert_eq!(poured(&game, at), 2, "{window}");
        reload(&game);
    }
}

/// What: the superalloy forge asks BN's question. Why: CRT showed a list with
/// one row. How: a panel beside its body, one sheet metal and canisters.
#[test]
fn a_superalloy_forge_asks_for_its_materials() {
    let (mut game, at) = beside("t_nanoforge");
    let far = at.neighbor(Direction::East).unwrap();
    set(&mut game, far, "t_nanoforge_body");
    give(&mut game, "sheet_metal");
    give(&mut game, "nanomaterial");
    examine(&mut game, '6');
    assert_eq!(
        title(&game, Language::En),
        "Use the superalloy forge? Requires 1 sheet metal and 5 nanomaterial canisters."
    );
}
