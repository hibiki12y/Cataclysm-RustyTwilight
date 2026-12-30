//! BN `Character::dispose_item` and `handle_all_liquid` for a glass or a mug
//! that a survivor from a BN world holds.
use std::{
    fs,
    sync::atomic::{AtomicUsize, Ordering},
};

use serde_json::json;

use super::*;
use crate::client::{Command, Input};

/// A survivor with this drink in the hand, a bat and an empty bottle.
fn holding(vessel: &str, liquid: &str, charges: u32) -> Session<'static> {
    holding_beside(vessel, liquid, charges, json!([]))
}

/// The same with a pistol in a worn holster and with these vehicles.
pub(super) fn holding_beside(
    vessel: &str,
    liquid: &str,
    charges: u32,
    vehicles: serde_json::Value,
) -> Session<'static> {
    survivor_beside(
        json!({"worn":[{"typeid":"backpack"},
            {"typeid":"bholster","contents":{"items":[{"typeid":"glock_19"}]}}],
        "inv":[{"typeid":"bat"},{"typeid":"bottle_plastic"}],
        "weapon":{"typeid":vessel,"contents":{"items":[
            {"typeid":liquid,"charges":charges}]}}}),
        json!([]),
        vehicles,
    )
}

/// A survivor from a BN world with this gear, on these things.
pub(super) fn survivor(gear: serde_json::Value, ground: serde_json::Value) -> Session<'static> {
    survivor_beside(gear, ground, json!([]))
}

fn survivor_beside(
    gear: serde_json::Value,
    ground: serde_json::Value,
    vehicles: serde_json::Value,
) -> Session<'static> {
    let (data, _) = populated_catalog();
    let mut raw = json!({"turn":43200,"player":{"name":"Lin","abs_pos":[2405,2405,0],"str_max":8,
        "dex_max":8,"int_max":8,"per_max":8,"stamina":8000}});
    let player = raw["player"].as_object_mut().unwrap();
    player.extend(gear.as_object().unwrap().clone());
    static WORLDS: AtomicUsize = AtomicUsize::new(0);
    let n = WORLDS.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("crt-vessel-{}-{n}", std::process::id()));
    let maps = dir.join("maps/3.3.0");
    fs::create_dir_all(&maps).unwrap();
    fs::write(dir.join("test.sav"), format!("# version 30\n{raw}")).unwrap();
    let ground = match ground.as_array().map_or(0, Vec::len) {
        0 => json!([]),
        _ => json!([5, 5, ground]),
    };
    let floor = |i| {
        json!({"version":30,"coordinates":[200 + i % 2, 200 + i / 2, 0],
            "terrain":[["t_floor",144]],
            "items":if i == 0 { ground.clone() } else { json!([]) }})
    };
    let mut chunks: Vec<_> = (0..4).map(floor).collect();
    chunks[0]["vehicles"] = vehicles;
    fs::write(
        maps.join("100.100.0.map"),
        serde_json::to_vec(&chunks).unwrap(),
    )
    .unwrap();
    let save = crt_core::BnSave::load_world(&dir.join("test.sav"), data);
    fs::remove_dir_all(dir).unwrap();
    // The game itself starts an import with this mode.
    let start = Start {
        pickup: crate::mission::PickupMode::Manual,
        ..Default::default()
    };
    imported_campaign(save.unwrap(), start)
}

pub(super) fn one(game: &Session, name: &str) -> u64 {
    let w = &game.mission.world;
    let mut found = w.instances().filter(|it| w.item_id(it.kind) == name);
    found.next().unwrap().id
}

pub(super) fn charges(game: &Session, id: u64) -> u16 {
    let drink = game.mission.world.contents(id);
    drink.map_or(0, |stack| stack.charges)
}

/// Loose units of a liquid beside the survivor in this direction.
pub(super) fn spilled(game: &Session, name: &str, dir: Option<crt_core::Direction>) -> u32 {
    let w = &game.mission.world;
    let here = w.player();
    let at = dir.map_or(here, |dir| here.neighbor(dir).unwrap());
    w.instances()
        .filter(|it| it.position == Some(at) && w.item_id(it.kind) == name)
        .map(|it| u32::from(w.pack_charges(it.id).unwrap()))
        .sum()
}

/// Press these keys as a client does. Its Esc is no key of the game.
pub(super) fn press(game: &mut Session<'static>, keys: &str) {
    let mut table = crate::client::tests::Table::new(game);
    for key in keys.chars() {
        let input = match key {
            '\u{1b}' => Input::Esc,
            '\n' => Input::Enter,
            '\u{8}' => Input::Backspace,
            key => Input::Char(key),
        };
        table.press(input, game);
    }
}

/// These words are on the screen of a terminal in both sizes.
pub(super) fn shows(game: &Session, labels: &[(&str, &str)]) {
    for lang in [Language::Ko, Language::En] {
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let screen = sized_frame(game, lang, cols, rows);
            for (ko, en) in labels {
                assert!(screen.contains(lang.text(ko, en)), "{screen}");
            }
        }
    }
}

/// Load the save of the open question and compare what the player sees.
pub(super) fn reloaded(game: &Session) -> Session<'static> {
    let (data, maps) = populated_catalog();
    let bytes = crate::checkpoint::encode(data, game).unwrap();
    let next = crate::checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(bytes, crate::checkpoint::encode(data, &next).unwrap());
    for lang in [Language::Ko, Language::En] {
        assert_eq!(frame(game, lang), frame(&next, lang));
    }
    next
}

/// The recorded commands alone must lead to the same world.
pub(super) fn replays(game: &Session, fresh: Session<'static>) {
    let mut again = fresh;
    again.replay(game.commands()).unwrap();
    let state = |s: &Session| serde_json::to_value(s.mission.world.snapshot().unwrap()).unwrap();
    assert_eq!(state(game), state(&again), "{}", game.commands());
}

/// `=` puts the held item away. With wine in the glass BN asks first, so walk
/// through both questions, pour the wine into the bottle, and check the texts,
/// a load in the middle, the message, and that the empty glass is put away.
#[test]
fn a_full_glass_asks_where_its_wine_goes_before_it_is_put_away() {
    let start = || holding("glass", "wine_noir", 10);
    let mut game = start();
    let (glass, bottle) = (one(&game, "glass"), one(&game, "bottle_plastic"));
    press(&mut game, "=");
    shows(
        &game,
        &[
            ("내려놓습니까?", "Stop wielding"),
            (
                "내용물을 비우고 소지품에 넣기",
                "Spill contents and store in inventory",
            ),
            ("물건 버리기", "Drop item"),
        ],
    );
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    press(&mut game, "1");
    let mut game = reloaded(&game);
    shows(
        &game,
        &[
            ("무엇을 합니까?", "What to do with the"),
            ("먹는다", "Consume it"),
            ("보관용기에 따르기", "Pour into a container"),
            ("바닥에 붓기", "Pour on the ground"),
            ("바닥에 약간 붓기", "Pour some on the ground"),
        ],
    );
    press(&mut game, "c");
    let mut game = reloaded(&game);
    shows(&game, &[("넣을 물품 선택", "Container for")]);
    press(&mut game, "a");
    let w = &game.mission.world;
    assert_eq!((charges(&game, glass), charges(&game, bottle)), (0, 10));
    assert_eq!((w.weapon_instance(), game.panel().is_none()), (None, true));
    assert_eq!(spilled(&game, "wine_noir", None), 0);
    replays(&game, start());
}

/// The commands of a saved game stay as they were: the recorded `e` on the
/// glass or for the bat spills the wine at the feet and asks nothing.
#[test]
fn an_old_record_still_spills_the_wine_at_the_feet() {
    for other in ["glass", "bat"] {
        let mut game = holding("glass", "wine_noir", 10);
        let id = one(&game, other);
        let keys = format!(";{id}e");
        game.replay(if other == "bat" { "e" } else { &keys })
            .unwrap();
        assert!(game.panel().is_none());
        assert_eq!(charges(&game, one(&game, "glass")), 0);
        assert_eq!(spilled(&game, "wine_noir", None), 10, "{other}");
    }
}

/// Take the bat with a full glass in the hand, from the bag and with its key
/// on the map. BN can drop the glass, which keeps its wine, or empty it
/// first. Do both and check hands and floor.
#[test]
fn a_new_weapon_waits_for_the_answer_about_the_glass() {
    for (keys, drop) in [(";/bat.e", true), ("e", true), ("e", false)] {
        let start = || holding("glass", "wine_noir", 10);
        let mut game = start();
        let (glass, bat) = (one(&game, "glass"), one(&game, "bat"));
        press(&mut game, keys);
        assert_eq!(game.mission.world.weapon_instance(), Some(glass));
        press(&mut game, if drop { "2" } else { "1g6" });
        let w = &game.mission.world;
        assert_eq!(w.weapon_instance(), Some(bat));
        assert_eq!(w.instance(glass).unwrap().position.is_some(), drop);
        assert_eq!(charges(&game, glass), if drop { 10 } else { 0 });
        let east = spilled(&game, "wine_noir", Some(crt_core::Direction::East));
        assert_eq!(east, if drop { 0 } else { 10 });
        replays(&game, start());
    }
}

/// BN asks for the number of charges and then for a square, and it asks again
/// while something is left. Pour 4 of 10, leave each page with Esc, and drink
/// one: the glass stays in the hand until it is empty.
#[test]
fn a_part_of_the_wine_leaves_the_question_open() {
    let start = || holding("glass", "wine_noir", 10);
    let mut game = start();
    let glass = one(&game, "glass");
    press(&mut game, "=\u{1b}");
    assert!(game.panel().is_none());
    assert!(game.commands().is_empty());
    press(&mut game, "=1G\u{8}\u{8}");
    let mut game = reloaded(&game);
    // The end of the long question must not be cut off.
    shows(&game, &[("얼마나 바닥에", "Pour how many charges")]);
    shows(&game, &[("취소)", "to cancel)")]);
    press(&mut game, "4\n");
    shows(&game, &[("(4)", "(4)"), ("북쪽", "north")]);
    press(&mut game, "5");
    assert_eq!(spilled(&game, "wine_noir", None), 4);
    assert_eq!(charges(&game, glass), 6);
    for back in ["g\u{1b}", "\u{1b}", "G\u{8}0\n"] {
        press(&mut game, back);
        let Some(crate::controls::Notice::Kept(said)) = &game.notice else {
            panic!("no message after {back:?}");
        };
        assert_eq!(said.text(Language::En), "Never mind.");
        shows(&game, &[("무엇을 합니까?", "What to do with the")]);
    }
    // A survivor who wants none is asked once more, as for any drink.
    press(&mut game, "e");
    if charges(&game, glass) == 6 {
        press(&mut game, "y");
    }
    assert_eq!(charges(&game, glass), 5);
    shows(&game, &[("무엇을 합니까?", "What to do with the")]);
    press(&mut game, "g5");
    assert_eq!(game.mission.world.weapon_instance(), None);
    assert_eq!(spilled(&game, "wine_noir", None), 9);
    replays(&game, start());
}

/// Pour the wine into a vehicle beside the survivor. BN fills a single tank
/// at once and asks which one when two take the drink. Choose the second of
/// two, load the save while each question is open, and check tanks and time.
#[test]
fn the_wine_goes_into_the_chosen_tank_of_a_vehicle() {
    for tanks in [1, 2] {
        let mut parts = Vec::new();
        for x in 0..tanks {
            for id in ["frame_vertical", "fridgetank"] {
                let base = if id == "fridgetank" { id } else { "frame" };
                parts.push(json!({"id":id,"mount_dx":x,"mount_dy":0,"base":{"typeid":base}}));
            }
        }
        let car = json!([{"type":"none","name":"Van","posx":6,"posy":5,"faceDir":0,"parts":parts}]);
        let start = || holding_beside("glass", "wine_noir", 10, car.clone());
        let mut game = start();
        let glass = one(&game, "glass");
        press(&mut game, "=1");
        let mut game = reloaded(&game);
        shows(&game, &[("주변 차량 ", "Fill nearby vehicle ")]);
        let before = game.mission.world.elapsed_moves();
        press(&mut game, "1");
        if tanks == 2 {
            game = reloaded(&game);
            shows(&game, &[("0.5L", "Select target tank for 0.5L")]);
            press(&mut game, "\u{1b}");
            shows(&game, &[("무엇을 합니까?", "What to do with the")]);
            assert_eq!(charges(&game, glass), 10);
            press(&mut game, "12");
        }
        let w = &game.mission.world;
        let cars: Vec<_> = w.vehicles().collect();
        let filled: Vec<u32> = cars[0].parts.iter().map(|p| p.charges).collect();
        let want: &[u32] = if tanks == 2 { &[0, 0, 0, 10] } else { &[0, 10] };
        assert_eq!(filled, want);
        assert_eq!((charges(&game, glass), w.weapon_instance()), (0, None));
        // One second to pour, 1,000 moves for the wine and 112 for the glass.
        assert_eq!(w.elapsed_moves() - before, 1112);
        replays(&game, start());
    }
}

/// Draw a pistol from the worn holster with a full glass in the hand. BN puts
/// the glass away first, so the same question comes. Load the save while it
/// is open, empty or drop the glass, and check that the pistol is drawn.
#[test]
fn a_pistol_leaves_its_holster_after_the_answer_about_the_glass() {
    use crate::controls::gear::{entry_row, Choice, Verb};
    for drop in [true, false] {
        let start = || holding("glass", "wine_noir", 10);
        let mut game = start();
        let glass = one(&game, "glass");
        let draw = game.mission.world.quick_draws()[0];
        let row = Choice {
            verb: Verb::Draw,
            host: draw.holster,
            other: draw.gun,
            extra: 0,
        };
        let mut table = crate::client::tests::Table::new(&game);
        let panel = crate::controls::uses::PANEL.id.to_string();
        table.done(Command::Panel { id: panel.clone() }, &mut game);
        for row in [entry_row(draw.holster), row.row()] {
            let (panel, row) = (panel.clone(), row.unwrap());
            let action = '.';
            table.done(Command::Choose { panel, row, action }, &mut game);
        }
        assert_eq!(game.mission.world.weapon_instance(), Some(glass));
        let mut game = reloaded(&game);
        shows(&game, &[("내려놓습니까?", "Stop wielding")]);
        press(&mut game, if drop { "2" } else { "1" });
        if !drop {
            game = reloaded(&game);
            press(&mut game, "g6");
        }
        let w = &game.mission.world;
        assert_eq!(w.weapon_instance(), Some(draw.gun));
        assert_eq!(w.instance(glass).unwrap().position.is_some(), drop);
        assert_eq!(charges(&game, glass), if drop { 10 } else { 0 });
        replays(&game, start());
    }
}

/// The line of BN `npc::stow_weapon` names the resident and the mug, in both
/// languages. A resident out of sight tells nothing, see the core tests.
#[test]
fn a_resident_who_puts_a_mug_away_is_named() {
    let (data, _) = populated_catalog();
    let news = crt_core::WorldNews::PutAway {
        who: "Lin".into(),
        item: data.item_kind("ceramic_mug").unwrap(),
    };
    let line = crate::view::news::line(data, &news, &str::to_owned).unwrap();
    assert!(line.text(Language::En).starts_with("Lin puts away the "));
    let ko = crate::translate::Tongue::bundled_korean();
    let mug = ko.item_name_by_id(data, "ceramic_mug");
    assert_eq!(
        line.text(Language::Ko),
        format!("Lin(이)가 {mug}(을)를 다시 넣었습니다.")
    );
    assert!(!mug.is_ascii(), "{mug}");
}

/// The lines of BN `drop_or_embed_projectile` for a vessel that breaks name
/// it, in both languages.
#[test]
fn a_thrown_vessel_that_breaks_is_named() {
    let (data, _) = populated_catalog();
    for (id, burst, en, ko) in [
        ("glass", false, "shatters!", "산산조각 났습니다!"),
        ("balloon", true, "bursts!", "터졌습니다!"),
    ] {
        let item = data.item_kind(id).unwrap();
        let news = crt_core::WorldNews::Broke { item, burst };
        let line = crate::view::news::line(data, &news, &str::to_owned).unwrap();
        assert!(line.text(Language::En).ends_with(en));
        let korean = crate::translate::Tongue::bundled_korean();
        let name = korean.item_name_by_id(data, id);
        assert!(!name.is_ascii(), "{name}");
        assert_eq!(line.text(Language::Ko), format!("{name}(이)가 {ko}"));
    }
}
