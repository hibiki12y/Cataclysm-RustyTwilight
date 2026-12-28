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
            language.text("비상 안내", "Emergency Message")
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
            "컴퓨터 화면을 읽을 수 없습니다.",
            "You can not read a computer screen!",
        ),
        (
            vec![],
            TerminalDenial::Blind,
            "컴퓨터 화면이 보이지 않습니다.",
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
