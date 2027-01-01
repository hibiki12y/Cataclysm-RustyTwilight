use super::*;
use crate::{
    client::tests::checkout,
    mission::{InjuryStart, PickupMode, Start},
};
use crt_core::{character::CharacterOptions, work::Target, Action, Survivor};

/// The burglar starts with both the locksmith kit and a tool to cut it.
fn burglar() -> (Session<'static>, u64, u64) {
    let (data, maps) = checkout();
    let options = CharacterOptions {
        name: Some("Rin".into()),
        scenario: "surrounded".into(),
        profession: "burglar".into(),
        location: Some("sloc_cemetery".into()),
        map_start: true,
        freeform: false,
        ..Default::default()
    };
    let start = Start {
        campaign: true,
        scenario_world: true,
        seed: Some(10),
        character: Some(&options),
        survivor: Some(Survivor::new(data)),
        pickup: PickupMode::Manual,
        combat: true,
        ranged: true,
        injury_start: Some(InjuryStart::default()),
        ..Default::default()
    };
    let game = Session::new(start.build(data, Some(maps)).unwrap());
    let world = &game.mission.world;
    let kit = world
        .instances()
        .find(|it| it.position.is_none() && world.item_id(it.kind) == "picklocks")
        .unwrap()
        .id;
    let offer = world
        .nearby_offers()
        .into_iter()
        .find(|o| o.job.id == "cut_up" && o.order.target == Target::Item(kit))
        .unwrap();
    (game, kit, offer.row())
}

fn work(table: &mut Table, game: &mut Session<'static>, row: u64) {
    table.press(Input::Char('\''), game);
    table.done(
        Command::Choose {
            panel: "work".into(),
            row,
            action: 'm',
        },
        game,
    );
}

/// A completion message must count the whole cut, including the turns
/// spent working before an interruption and after the player chose Ignore.
fn check_time(game: &Session, started: u64) {
    let elapsed = game.mission.world.elapsed_moves() - started;
    let time = format!("  {}s", crate::view::seconds(elapsed));
    let report = game.report.as_ref().unwrap();
    for language in [Language::En, Language::Ko] {
        let text = report.text(language);
        assert!(text.ends_with(&time), "{text} should end in {time}");
    }
}

/// With both hostile warnings off, the seed 10 burglar must get past the
/// first two seconds of salvage and still see any attack that follows (#383).
#[test]
fn hostile_settings_apply_to_salvage() {
    let (mut game, kit, row) = burglar();
    let mut table = Table::new(&game);
    table.done(
        Command::Panel {
            id: MANAGER_PANEL.id.into(),
        },
        &mut game,
    );
    for row in [4, 5] {
        table.done(
            Command::Choose {
                panel: MANAGER_PANEL.id.into(),
                row,
                action: '.',
            },
            &mut game,
        );
    }
    table.press(Input::Esc, &mut game);
    table.press(Input::Char('!'), &mut game);
    work(&mut table, &mut game, row);
    let world = &game.mission.world;
    let stopped = game.scenario_controls.interrupted.as_ref().unwrap();
    assert_eq!(stopped.kind, Attacked);
    assert_eq!(stopped.at, 1100);
    let paused = world.current_work().unwrap();
    assert_eq!((paused.worked, paused.total), (1100, 1632));
    assert!(world.instance(kit).is_some());
}

/// Stop and resume the burglar's real job after a save. A hostile warning
/// must offer a choice and neither answer may discard the work already done.
#[test]
fn salvage_resumes_after_a_hostile_warning() {
    let (mut game, kit, row) = burglar();
    let mut copy = reload(&game);
    let mut table = Table::new(&game);
    table.press(Input::Char('!'), &mut game);
    work(&mut table, &mut game, row);
    let asked = title(&game, Language::En).expect("a question");
    assert!(asked.ends_with(" Stop salvaging?"), "{asked}");
    let asked = title(&game, Language::Ko).unwrap();
    assert!(asked.ends_with(" 해체(을)를 멈춥니까?"), "{asked}");
    check_frames(&game, |language| {
        title(&game, language).into_iter().collect()
    });
    let mut game = reload(&game);
    let paused = game.mission.world.current_work().unwrap().clone();
    assert_eq!(paused.worked, 100);
    table.press(Input::Char('y'), &mut game);
    assert_eq!(game.mission.world.current_work(), Some(&paused));
    assert!(game.mission.world.instance(kit).is_some());
    work(&mut table, &mut game, row);
    assert_eq!(game.mission.world.current_work().unwrap().worked, 200);
    table.press(Input::Char('n'), &mut game);
    assert!(game.mission.world.current_work().unwrap().worked > 200);
    table.press(Input::Char('i'), &mut game);
    let stopped = game.scenario_controls.interrupted.as_ref().unwrap();
    assert_eq!(stopped.kind, Attacked);
    assert_eq!(stopped.ignored, [HostileNear].into());
    table.press(Input::Char('i'), &mut game);
    assert!(game.scenario_controls.ignored_distractions.is_empty());
    assert_eq!(game.mission.world.current_work(), None);
    assert!(game.mission.world.instance(kit).is_none());
    check_time(&game, paused.started);
    copy.replay(game.commands()).unwrap();
    assert_same(&game, &copy, "resumed salvage");
}

/// Salvage everything uses a second job ID. Ignore the stationary enemy
/// beside two targets and verify both cuts finish without another prompt.
#[test]
fn ignore_covers_the_whole_salvage_queue() {
    let mut game = books::cemetery(Default::default());
    give(&mut game, "hacksaw");
    let ids = ["sheet", "honey_scraper"].map(|id| give(&mut game, id));
    let world = &mut game.mission.world;
    for id in ids {
        world.apply(Action::Drop {
            id,
            count: 1,
            position: world.player(),
        });
    }
    books::watch(world);
    let started = world.elapsed_moves();
    let row = world
        .nearby_offers()
        .into_iter()
        .find(|o| o.job.id == "cut_up_all")
        .unwrap()
        .row();
    let mut table = Table::new(&game);
    table.press(Input::Char('!'), &mut game);
    work(&mut table, &mut game, row);
    assert!(title(&game, Language::En)
        .unwrap()
        .ends_with(" Stop salvaging?"));
    table.press(Input::Char('i'), &mut game);
    assert_eq!(game.scenario_controls.interrupted, None);
    check_time(&game, started);
    assert!(ids
        .iter()
        .all(|&id| game.mission.world.instance(id).is_none()));
}
