use super::*;
use crate::{
    client::{
        tests::{assert_same, shelter, Table},
        Command, Input,
    },
    controls::{
        gear_testing::{game, give, reload},
        panels::SELECT,
        Mode,
    },
    mission::CampaignRules,
    view::panels::current,
};
use crt_core::{Direction, FieldKind};

fn open(table: &mut Table, run: &mut Session<'static>, id: &str) {
    table.done(Command::Panel { id: id.into() }, run);
}

fn pick(row: u64, action: char) -> Command {
    Command::Choose {
        panel: PANEL.id.into(),
        row,
        action,
    }
}

/// Wield the second of two batons. Apply lists both physical items, whereas
/// the action menu must offer only the wielded copy for Expand. Restore and
/// replay that exact pick and reject an old command for the first copy.
#[test]
fn scenario_item_actions_prefer_the_wielded_copy_and_replay_it() {
    let start = || {
        let mut run = shelter();
        let first = give(&mut run, "baton");
        let second = give(&mut run, "baton");
        (run, first, second)
    };
    let (mut run, first, second) = start();
    let mut desk = Table::new(&run);
    desk.done(Command::Action { id: "wield".into() }, &mut run);
    desk.type_keys(&second.to_string(), &mut run);
    desk.press(Input::Enter, &mut run);
    assert_eq!(run.mission.world.weapon_instance(), Some(second));
    let before = run.mission.world.elapsed_moves();
    let first_row = super::super::row_for(first, 0).unwrap();
    let second_row = super::super::row_for(second, 0).unwrap();
    open(&mut desk, &mut run, super::super::PANEL.id);
    let all = current(&run, Language::En).unwrap();
    for row in [first_row, second_row] {
        assert!(all
            .rows
            .iter()
            .any(|r| r.id == row && r.cells[1] == "Expand"));
    }
    desk.press(Input::Esc, &mut run);
    open(&mut desk, &mut run, PANEL.id);
    let actions = current(&run, Language::En).unwrap();
    assert!(actions
        .rows
        .iter()
        .any(|r| r.id == second_row && r.cells[0] == "Expand"));
    assert!(!actions.rows.iter().any(|r| r.id == first_row));
    assert!(run.pick(PANEL.id, first_row, '.').is_err());
    desk.done(pick(second_row, SELECT), &mut run);
    let mut copy = reload(&run);
    assert_same(&run, &copy, "saved action menu");
    desk.press(Input::Enter, &mut copy);
    assert_eq!(copy.mode, Mode::Move);
    let world = &copy.mission.world;
    assert_eq!(world.item_id(world.instance(first).unwrap().kind), "baton");
    assert_eq!(
        world.item_id(world.instance(second).unwrap().kind),
        "baton-extended"
    );
    assert_eq!(world.elapsed_moves(), before);
    let (mut replayed, _, _) = start();
    replayed.replay(copy.commands()).unwrap();
    assert_same(&copy, &replayed, "wielded action replay");
}

/// Prefer the less full phone and exclude the empty one. Both its music
/// player and flashlight use transform, but only the latter can run here.
#[test]
fn scenario_item_actions_compare_charges_and_keep_registered_method_names() {
    let mut run = shelter();
    let full = give(&mut run, "smart_phone");
    let low = give(&mut run, "smart_phone");
    let empty = give(&mut run, "smart_phone");
    let world = &mut run.mission.world;
    for (item, charges) in [(full, 170), (low, 7), (empty, 0)] {
        world.set_initial_charge(item, charges).unwrap();
    }
    let uses = world.item_uses();
    let selected = candidates(&run, &uses, &[]);
    let light = selected
        .values()
        .find(|entry| entry.action == "transform" && entry.item == low)
        .unwrap();
    assert_eq!((light.required, light.remaining), (1, 7));
    assert!(selected.values().all(|entry| entry.item != empty));
    let music = uses
        .iter()
        .find(|it| it.item == low && it.label == "Listen to music")
        .unwrap();
    assert!(music.denial.is_some());
    assert!(!selected.contains_key(&super::super::row(music).unwrap()));
    let light_row = light.row;
    run.set_export_language(Language::En);
    run.open_panel(PANEL.id).unwrap();
    let en = current(&run, Language::En).unwrap();
    let ko = current(&run, Language::Ko).unwrap();
    assert!(en
        .rows
        .iter()
        .map(|r| r.id)
        .eq(ko.rows.iter().map(|r| r.id)));
    let light = en.rows.iter().find(|row| row.id == light_row).unwrap();
    assert_eq!(light.cells[0], "Activate Flashlight");
    assert_eq!(light.cells[2], "(1/7)");
    assert!(en
        .rows
        .iter()
        .filter(|row| row.enabled)
        .all(|row| !row.cells[0].contains("Wipe storage")));
}

/// The bound holster action enters its existing gear page and returns to
/// the same list with no time or history. Missing shortcuts stay disabled.
#[test]
fn scenario_item_actions_keep_subpages_and_disabled_shortcuts_separate() {
    let mut run = shelter();
    let holster = give(&mut run, "bholster");
    let mut desk = Table::new(&run);
    open(&mut desk, &mut run, PANEL.id);
    let list = current(&run, Language::En).unwrap();
    for key in ['s', 'w', 'f', 'h'] {
        let row = list.rows.iter().find(|r| r.shortcut == Some(key)).unwrap();
        assert_eq!(row.enabled, matches!(key, 'h' | 'f'));
        if !row.enabled {
            assert!(run.pick(PANEL.id, row.id, '.').is_err());
        }
    }
    let row = gear::entry_row(holster).unwrap();
    desk.done(pick(row, '.'), &mut run);
    let page = current(&run, Language::En).unwrap();
    assert_eq!(page.id, PANEL.id);
    assert_eq!(run.panel().unwrap().pages.last().unwrap().key, row);
    let mut copy = reload(&run);
    assert_same(&run, &copy, "holster page");
    desk.press(Input::Esc, &mut copy);
    assert_eq!(copy.panel().unwrap().row, Some(row));
    desk.press(Input::Esc, &mut copy);
    assert_eq!(copy.mode, Mode::Move);
    assert!(copy.commands().is_empty());
    assert_eq!(copy.mission.world.elapsed_moves(), 0);
    let (mut legacy, _) = game(CampaignRules::default(), &["baton"]);
    assert!(legacy.open_panel(PANEL.id).is_err());
    legacy.open_panel(super::super::PANEL.id).unwrap();
}

/// Give the shelter survivor another lighter with less fuel. Cancel once,
/// reject the survivor's own square, then light some straw and verify both
/// the exact payment and the choice of square after a save and a replay.
#[test]
fn scenario_item_actions_light_with_the_selected_lighter_only_after_confirmation() {
    let start = || {
        let mut run = shelter();
        let low = give(&mut run, "lighter");
        let world = &mut run.mission.world;
        world.set_initial_charge(low, 3).unwrap();
        let full = world
            .instances()
            .find(|it| it.id != low && it.position.is_none() && world.item_id(it.kind) == "lighter")
            .unwrap()
            .id;
        let at = Direction::ALL
            .into_iter()
            .filter_map(|dir| world.player().neighbor(dir))
            .find(|&at| world.can_drop_at(at))
            .unwrap();
        world.place_item_by_id(at, "straw_pile", 1).unwrap();
        (run, low, full, at)
    };
    let (mut run, low, full, at) = start();
    let mut desk = Table::new(&run);
    open(&mut desk, &mut run, PANEL.id);
    let list = current(&run, Language::En).unwrap();
    let fire = list.rows.iter().find(|r| r.shortcut == Some('f')).unwrap();
    assert!(fire.enabled);
    assert_eq!(fire.cells[2], "(1/3)");
    assert_eq!(super::super::unpacked(fire.id).unwrap().0, low);
    desk.done(pick(fire.id, '.'), &mut run);
    let here = run.mission.world.player();
    assert_eq!(run.panel().unwrap().cursor.unwrap().at, here);
    assert!(run.choose(PANEL.id, fire.id, Deed::Square(here)).is_err());
    assert_eq!(current(&run, Language::En).unwrap().title, "Light where?");
    // As in BN, Esc leaves the menu and a direction lights at once.
    let mut left = reload(&run);
    desk.press(Input::Esc, &mut left);
    assert_eq!(left.mode, Mode::Move);
    assert_eq!(left.mission.world.running_charges(low), Some(3));
    assert!(left.commands().is_empty());
    let mut copy = reload(&run);
    assert_same(&run, &copy, "firestarter square");
    let way = Direction::ALL
        .into_iter()
        .find(|&dir| here.neighbor(dir) == Some(at))
        .unwrap();
    desk.press(Input::Char(crate::controls::step_key(way)), &mut copy);
    assert_eq!(copy.mode, Mode::Move);
    let world = &copy.mission.world;
    assert_eq!(world.field_at(at, FieldKind::Fire), 1);
    assert_eq!(world.running_charges(full), Some(25));
    assert_eq!(world.running_charges(low), Some(2));
    let (mut replayed, ..) = start();
    replayed.replay(copy.commands()).unwrap();
    assert_same(&copy, &replayed, "firestarter replay");
}

/// A sewing kit may modify clothing as well as repair it. Give it cloth
/// for a pair of jeans and give a loaded repair kit a damaged bat. Each
/// shortcut must open its own targets and charge only its own tool.
#[test]
fn scenario_item_actions_repair_the_chosen_target_with_the_advertised_kit() {
    let start = || {
        let mut run = shelter();
        give(&mut run, "atomic_lamp");
        let sewing = give(&mut run, "sewing_kit");
        let jeans = give(&mut run, "jeans");
        let kit = give(&mut run, "misc_repairkit");
        let bat = give(&mut run, "bat");
        give(&mut run, "splinter");
        for _ in 0..4 {
            give(&mut run, "rag");
        }
        let world = &mut run.mission.world;
        world.set_initial_charge(kit, 50).unwrap();
        assert_eq!(world.damage_weapon(bat), Some(false));
        // The lamp is part of the starting kit. Finish the initial
        // observation with its light, as a real profession start does.
        world.finish_start_observation().unwrap();
        (run, [('s', sewing, jeans, 1), ('w', kit, bat, 5)])
    };
    for index in [0, 1] {
        let (mut run, choices) = start();
        let (key, kit, target, cost) = choices[index];
        let other = choices[1 - index].1;
        let charges = |run: &Session, id| run.mission.world.running_charges(id).unwrap();
        let before = (charges(&run, kit), charges(&run, other));
        let mut desk = Table::new(&run);
        open(&mut desk, &mut run, PANEL.id);
        let list = current(&run, Language::En).unwrap();
        let entry = list.rows.iter().find(|r| r.shortcut == Some(key)).unwrap();
        assert!(entry.enabled, "{key}: {:?}", entry.cells);
        assert_eq!(super::super::unpacked(entry.id).unwrap().0, kit);
        desk.done(pick(entry.id, '.'), &mut run);
        let page = current(&run, Language::En).unwrap();
        assert_eq!(page.id, PANEL.id);
        let row = page
            .rows
            .iter()
            .find(|r| r.cells[2] == format!("#{target}"))
            .unwrap();
        assert!(row.detail.contains("Success") && row.detail.contains("Damage"));
        assert!(!page
            .rows
            .iter()
            .any(|r| r.cells[2] == format!("#{}", choices[1 - index].2)));
        assert_eq!(run.mission.world.elapsed_moves(), 0);
        assert!(run.commands().is_empty());
        desk.done(pick(row.id, SELECT), &mut run);
        let mut copy = reload(&run);
        assert_same(&run, &copy, "repair target");
        desk.press(Input::Enter, &mut copy);
        assert_eq!(copy.mode, Mode::Move);
        assert!(copy.mission.world.elapsed_moves() > 0);
        assert_eq!(charges(&copy, kit), before.0 - cost);
        assert_eq!(charges(&copy, other), before.1);
        let (mut replayed, _) = start();
        replayed.replay(copy.commands()).unwrap();
        assert_same(&copy, &replayed, "repair from item actions");
    }
}
