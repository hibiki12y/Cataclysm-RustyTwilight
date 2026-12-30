//! The `w` list with things that are no weapon.
use super::*;
use crate::{
    client::{
        tests::{assert_same, shelter, Table},
        Command, Input,
    },
    controls::gear_testing::give,
};
use crt_core::Point;

fn choose(desk: &mut Table, run: &mut Session<'static>, action: &str, id: u64) {
    desk.done(Command::Action { id: action.into() }, run);
    run.menu.id = Some(id);
    assert!(run.line_of(id).is_ok(), "{action} #{id}");
    desk.press(Input::Enter, run);
}

/// The newest line of the log, in Korean and in English.
fn last_words(run: &Session) -> (String, String) {
    let (_, last) = run.visible_messages().next().unwrap();
    let line = |language| last.message.text(language).to_owned();
    (line(Tongue::bundled_korean()), line(Language::En))
}

/// What: `w` takes a sandwich, a book and a jacket in hand and names them,
/// and a second `w` puts them away.
/// Why: BN lists everything there. CRT listed weapons, and a jacket went on
/// the body with the same recorded key.
/// How: choose each in the list, read the message, and replay the record.
#[test]
fn the_wield_list_takes_anything() {
    for (name, key) in [
        ("sandwich_t", 'e'),
        ("textbook_business", 'e'),
        ("jacket_leather", 'x'),
    ] {
        let mut run = shelter();
        let id = give(&mut run, name);
        let mut desk = Table::new(&run);
        choose(&mut desk, &mut run, "wield", id);
        assert_eq!(run.mission.world.weapon_instance(), Some(id), "{name}");
        assert_eq!(run.commands(), format!(";{id}{key}"));
        let (ko, en) = last_words(&run);
        assert!(ko.contains("손에 들었습니다."), "{ko}");
        assert!(en.starts_with("Wielding - "), "{en}");
        choose(&mut desk, &mut run, "wield", id);
        assert_eq!(run.mission.world.weapon_instance(), None, "{name}");
        let (ko, en) = last_words(&run);
        assert!(ko.contains("넣었습니다."), "{ko}");
        assert!(en.starts_with("Stowed the "), "{en}");
        let mut copy = shelter();
        assert_eq!(give(&mut copy, name), id);
        copy.replay(run.commands()).unwrap();
        assert_same(&run, &copy, name);
    }
}

/// What: `W` puts on the jacket that the hands hold, and `w` takes it from
/// the body.
/// Why: a garment in the hands looked like a weapon to put away.
/// How: move one jacket through both lists and replay the record.
#[test]
fn a_held_garment_goes_on() {
    let mut run = shelter();
    let id = give(&mut run, "jacket_leather");
    let mut desk = Table::new(&run);
    choose(&mut desk, &mut run, "wield", id);
    choose(&mut desk, &mut run, "wear", id);
    let worn = |run: &Session| run.mission.world.worn_armor_ids().any(|worn| worn == id);
    assert!(worn(&run) && run.mission.world.weapon_instance().is_none());
    choose(&mut desk, &mut run, "wield", id);
    assert!(!worn(&run) && run.mission.world.weapon_instance() == Some(id));
    assert_eq!(run.commands(), format!(";{id}x;{id}&;{id}x"));
    let mut copy = shelter();
    assert_eq!(give(&mut copy, "jacket_leather"), id);
    copy.replay(run.commands()).unwrap();
    assert_same(&run, &copy, "held garment");
}

/// What: a pill in the hands is eaten from there, and the hands are empty.
/// Why: this was the reason to ask for food and medicine in the hands.
/// How: hold one pill, eat it from the list, and replay the record.
#[test]
fn medicine_is_taken_from_the_hand() {
    let mut run = shelter();
    let id = give(&mut run, "aspirin");
    let mut desk = Table::new(&run);
    choose(&mut desk, &mut run, "wield", id);
    let before = run.mission.world.item_units(id);
    choose(&mut desk, &mut run, "eat", id);
    let left = match run.mission.world.instance(id) {
        Some(_) => run.mission.world.item_units(id),
        None => 0,
    };
    assert_eq!(left, before - 1);
    let mut copy = shelter();
    assert_eq!(give(&mut copy, "aspirin"), id);
    copy.replay(run.commands()).unwrap();
    assert_same(&run, &copy, "medicine in the hand");
}

/// What: a throw at a square that is too far away says so, and the sight
/// stays open.
/// Why: the sight closed with no word and no time spent.
/// How: aim a stone far beyond any arm and press the trigger.
#[test]
fn a_throw_out_of_range_keeps_the_sight() {
    let mut run = shelter();
    let id = give(&mut run, "rock");
    let mut desk = Table::new(&run);
    choose(&mut desk, &mut run, "throw", id);
    let here = run.mission.world.player();
    let far = Point {
        x: if here.x >= 45 {
            here.x - 45
        } else {
            here.x + 45
        },
        y: here.y,
    };
    run.aim.as_mut().unwrap().target = far;
    let before = (run.mission.world.elapsed_moves(), run.commands().to_owned());
    desk.press(Input::Enter, &mut run);
    assert_eq!(run.aim.map(|aim| aim.target), Some(far));
    let (_, last) = run.visible_messages().next().unwrap();
    assert_eq!(
        last.message.text(Language::En),
        "Choose another square in range."
    );
    let after = (run.mission.world.elapsed_moves(), run.commands().to_owned());
    assert_eq!(before, after);
}

/// What: the panel of the terminal client names the key that takes a jacket
/// in hand, and the key that puts on the one in the hands, also at 56 × 21.
/// Why: only the web lists had words for the two places of a garment.
/// How: draw the panel before and after the jacket goes into the hands.
#[test]
fn the_panel_names_both_places_of_a_garment() {
    let mut run = shelter();
    let id = give(&mut run, "jacket_leather");
    for (keys, ko, en) in [
        (format!(";{id}"), "X 들기", "X hold"),
        (format!("x;{id}"), "& 입기", "& wear"),
    ] {
        run.replay(&keys).unwrap();
        for (cols, rows) in [(56, 21), (100, 40)] {
            for (language, words) in [(Language::Ko, ko), (Language::En, en)] {
                let view = crate::view::View {
                    language,
                    color: false,
                };
                let frame = view.frame(&run, cols, rows);
                assert!(frame.contains(words), "{words}: {frame}");
            }
        }
    }
}
