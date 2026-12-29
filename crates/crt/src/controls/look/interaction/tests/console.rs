//! Examine the computer in a generated evacuation shelter.
use super::*;
use crate::{
    controls::{console as terminal, step_key},
    mission::{InjuryStart, PowerOptions, Start},
};
use crt_core::{
    annotations::Note, character::CharacterOptions, Catalog, MapLibrary, TerminalDenial,
};
use std::path::Path;

/// Walk to the shelter computer before switching on the blindfold.
fn at_computer<'a>(
    data: &'a Catalog,
    maps: &'a MapLibrary,
    traits: Vec<String>,
) -> (Session<'a>, Point, Direction) {
    let options = CharacterOptions {
        name: Some("Lee".into()),
        location: Some("sloc_shelter".into()),
        map_start: true,
        freeform: true,
        traits,
        bionics: vec!["bio_sunglasses".into()],
        ..Default::default()
    };
    let start = Start {
        campaign: true,
        scenario_world: true,
        frontier_spawns: Some(false),
        seed: Some(42),
        powers: PowerOptions {
            implants: data.implant_rules(),
            ..Default::default()
        },
        survivor: Some(Survivor::new(data)),
        character: Some(&options),
        injury_start: Some(InjuryStart::default()),
        combat: true,
        ranged: true,
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    let world = &game.mission.world;
    let at = world
        .map()
        .annotations()
        .find(|entry| {
            matches!(&entry.note, Note::Console(c)
                if c.options.iter().any(|o| o.action == "emerg_mess"))
        })
        .expect("shelter computer")
        .position;
    let route = Direction::ALL
        .into_iter()
        .filter_map(|d| world.walking_route(at.neighbor(d)?))
        .min_by_key(|route| route.steps.len())
        .expect("route to the computer");
    for step in route.steps {
        game.key(step_key(step)).unwrap();
    }
    let direction = Direction::ALL
        .into_iter()
        .find(|&d| game.mission.world.player().neighbor(d) == Some(at))
        .expect("beside the computer");
    (game, at, direction)
}

/// Opening the computer is free. After reload, Enter must read the selected
/// emergency message once without a preliminary move off the header.
#[test]
fn examine_shelter_computer_selects_the_first_command() {
    let (data, maps) = checkout();
    let (mut game, at, direction) = at_computer(data, maps, vec![]);
    let before = game.mission.world.elapsed_moves();
    let commands = game.commands().to_owned();
    let view = game.mission.world.terminal(at).unwrap();
    let index = Direction::ALL.iter().position(|&d| d == direction).unwrap();
    let first = &view.commands[0];
    assert_eq!(first.action, "emerg_mess");
    let id = terminal::row(index, first.option.into());
    examine(&mut game, step_key(direction));
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert_eq!(game.commands(), commands);
    for language in [Language::Ko, Language::En] {
        let list = current(&game, language).unwrap();
        assert_eq!(list.id, terminal::PANEL.id);
        let row = list.rows.iter().find(|r| r.selected).unwrap();
        assert!(row.enabled && row.id == id);
        assert_eq!(
            row.cells[0],
            language.text("비상 메시지", "Emergency Message")
        );
    }
    let mut copy = reload(&game);
    Table::new(&copy).press(Input::Enter, &mut copy);
    assert_eq!(copy.commands(), format!("{commands}{{terminal:{id}:.}}"));
    assert_eq!(copy.mission.world.elapsed_moves(), before + 30);
    assert!(copy.mission.world.terminal(at).unwrap().page.is_some());
}

/// A refusal replaces the direction prompt with BN's reason in both languages.
/// Check a visible but unreadable screen and one hidden by a powered blindfold.
#[test]
fn examine_shelter_computer_explains_why_the_screen_cannot_be_read() {
    // The web character creator enables the switch included with bio_sunglasses.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let (mut data, maps) = Catalog::load_with_start_maps(&root).unwrap();
    data.enable_implant_rules();
    for (traits, reason, ko, en) in [
        (
            vec!["ILLITERATE".into()],
            TerminalDenial::Illiterate,
            "컴퓨터 화면을 읽을 수 없습니다!",
            "You can not read a computer screen!",
        ),
        (
            vec![],
            TerminalDenial::Blind,
            "컴퓨터 화면을 볼 수 없습니다!",
            "You can not see a computer screen!",
        ),
    ] {
        let (mut game, at, direction) = at_computer(&data, &maps, traits);
        let world = &mut game.mission.world;
        if reason == TerminalDenial::Blind {
            assert!(world.has_bionic("bio_blindfold"));
            world.set_bionic("bio_blindfold", true).unwrap();
            assert!(!world.can_see(at));
        }
        assert_eq!(world.terminal(at).unwrap().denial, Some(reason));
        let before = world.elapsed_moves();
        let commands = game.commands().to_owned();
        examine(&mut game, step_key(direction));
        assert_eq!(game.mode, Mode::Move);
        assert_eq!(message(&game, Language::Ko), ko);
        assert_eq!(message(&game, Language::En), en);
        assert_eq!(game.mission.world.elapsed_moves(), before);
        assert_eq!(game.commands(), commands);
    }
}

/// A shelter console with a second blank screen beside it must retain
/// only the examined screen across a saved filter, F3 and delayed commands.
#[test]
fn examine_shelter_computer_limits_commands_and_search_to_its_square() {
    use crate::client::Refused;
    use crate::controls::panels::SELECT;

    let (data, maps) = checkout();
    let (mut game, at, dir) = at_computer(data, maps, vec![]);
    let world = &mut game.mission.world;
    let here = world.player();
    let zone = world.active_zone().to_owned();
    let (other_index, other) = Direction::ALL
        .into_iter()
        .enumerate()
        .filter_map(|(index, d)| Some((index, here.neighbor(d)?)))
        .find(|&(_, p)| {
            p != at
                && world.map().standing_cost(p).is_some()
                && world.can_see(p)
                && world.terminal(p).is_none()
                && world.npc_at(p).is_none()
                && world.vehicle_at(p).is_none()
        })
        .expect("open square beside the shelter computer");
    world.place_test_terrain(&zone, other, "t_console").unwrap();
    assert_eq!(
        world.terminal(other).unwrap().denial,
        Some(TerminalDenial::Blank)
    );
    let other_header = terminal::row(other_index, terminal::HEADER);
    let panel = terminal::PANEL.id;
    game.open_panel(panel).unwrap();
    let all = current(&game, Language::En).unwrap();
    assert!(all.rows.iter().any(|row| row.id == other_header));
    game.key('\u{1b}').unwrap();

    let before = game.mission.world.elapsed_moves();
    let commands = game.commands().to_owned();
    examine(&mut game, step_key(dir));
    let list = current(&game, Language::En).unwrap();
    assert!(list.rows.iter().all(|row| row.id != other_header));
    assert_eq!(game.panel.examined_terminal(), Some(at));
    assert!(game.pick(panel, other_header, SELECT).is_err());
    let mut altered = game.panel.clone();
    altered.row = Some(other_header);
    assert!(game.restore_panel(altered).is_err());
    let mut altered = game.panel.clone();
    altered.pages[0].key = Key::Square(other).id();
    assert!(game.restore_panel(altered).is_err());

    let emergency = list.rows.iter().find(|r| r.selected).unwrap().id;
    let contact = list
        .rows
        .iter()
        .find(|r| r.cells[0] == "Contact Us")
        .unwrap()
        .id;
    let mut table = Table::new(&game);
    let run = Command::Choose {
        panel: panel.into(),
        row: emergency,
        action: '.',
    };
    table.done(Command::Slot { index: Some(0) }, &mut game);
    assert!(matches!(table.send(run.clone(), &mut game), Reply::Ignored));
    table.press(Input::Esc, &mut game);
    game.pick(panel, contact, SELECT).unwrap();
    assert!(game.pick(panel, emergency, '.').is_err());
    game.pick(panel, emergency, SELECT).unwrap();
    game.key('/').unwrap();
    game.type_text("Emergency").unwrap();
    let editor = current(&game, Language::En).unwrap().edit.unwrap();
    assert!(editor
        .editor
        .starts_with(&format!("terminal:{emergency}:/:")));
    let mut altered = game.panel.clone();
    altered.edit.as_mut().unwrap().field = "note".into();
    assert!(game.restore_panel(altered).is_err());
    let mut copy = reload(&game);
    assert_eq!(
        current(&copy, Language::En).unwrap().edit,
        Some(editor.clone())
    );
    let korean = current(&copy, Language::Ko).unwrap().edit.unwrap();
    assert_eq!(korean.label, "검색");
    assert_eq!(korean.editor, editor.editor);
    assert_eq!(korean.text, editor.text);
    let mut table = Table::new(&copy);
    table.press(Input::Enter, &mut copy);
    assert!(copy.pick(panel, contact, '.').is_err());
    table.press(Input::Esc, &mut copy);
    assert_eq!(copy.mode, Mode::Move);
    assert!(matches!(table.send(run, &mut copy), Reply::Ignored));

    // A direct menu can select exactly the same row with the same query.
    // A delayed HTML form from e must not overwrite that separate filter.
    copy.open_panel(panel).unwrap();
    copy.pick(panel, emergency, SELECT).unwrap();
    copy.key('/').unwrap();
    copy.type_text("Emergency").unwrap();
    table.refused(
        Command::SubmitEdit {
            editor: editor.editor,
            previous: editor.text,
            text: "Contact".into(),
        },
        &mut copy,
        Refused::Text,
    );
    assert_eq!(copy.panel.filter, "Emergency");
    assert_eq!(copy.mission.world.elapsed_moves(), before);
    assert_eq!(copy.commands(), commands);
}

/// A screen without an accessible terminal record still has BN's blank
/// screen refusal. In particular, examining the tile must not start pickup.
#[test]
fn examine_blank_console_underfoot_stays_out_of_pickup() {
    let mut game = shelter();
    let world = &mut game.mission.world;
    let here = world.player();
    let zone = world.active_zone().to_owned();
    world.place_test_terrain(&zone, here, "t_console").unwrap();
    assert!(world.terminal(here).is_none());
    let before = world.elapsed_moves();
    examine(&mut game, '5');
    assert_eq!(game.mode, Mode::Move);
    for lang in [Language::En, Language::Ko] {
        let (ko, en) = crate::view::console::refusal(TerminalDenial::Blank);
        assert_eq!(message(&game, lang), lang.text(ko, en));
    }
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), before);
}

/// BN shows someone who cannot read only the words for all notes, but the
/// colour of a toothbrush to everyone. How: put both beside two survivors.
#[test]
fn an_illiterate_survivor_sees_no_text_on_a_note() {
    let (data, maps) = crate::client::tests::checkout();
    for traits in [vec![], vec!["ILLITERATE".to_owned()]] {
        let reads = traits.is_empty();
        let (mut game, ..) = at_computer(data, maps, traits);
        let at = game.mission.world.player();
        for (id, shown) in [("survnote", reads), ("toothbrush_plain", true)] {
            let kind = data.item_kind(id).unwrap();
            let world = &mut game.mission.world;
            let mut spots = (0..9).map(|n| Point {
                x: at.x - 1 + n % 3,
                y: at.y - 1 + n / 3,
            });
            let spot = spots.find(|&spot| world.place_item(spot, kind, 1).is_ok());
            let world = &game.mission.world;
            let mut items = world.ground_instances_at(spot.unwrap());
            let it = items.find(|it| it.kind == kind).unwrap();
            assert_eq!(world.item_writing(it.id, 1).is_some(), shown, "{id}");
            let text = Language::En.item_description(&game.mission, world, it);
            let all = data.description(crt_core::Described::Item, id).unwrap();
            assert!(shown || text.as_deref() == Some(all), "{text:?}");
        }
    }
}
