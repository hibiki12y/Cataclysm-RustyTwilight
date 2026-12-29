use super::{Session, ID};
use crate::{
    client::{
        tests::{assert_same, shelter, Table},
        Command, Input,
    },
    controls::{
        gear_testing::reload,
        panels::{tests::frames, SELECT},
        Mode,
    },
    view::{panels::current, snapshot::Snapshot, Language},
};
use crt_core::{BodySite, Outcome};

fn open(run: &mut Session<'static>) -> Table {
    let mut table = Table::new(run);
    table.done(Command::Panel { id: ID.into() }, run);
    table
}

fn pick(table: &mut Table, run: &mut Session<'static>, key: char) {
    let list = current(run, Language::En).unwrap();
    let action = list
        .actions
        .into_iter()
        .find(|a| a.key == Some(key))
        .unwrap();
    table.done(action.pick, run);
}

fn selected(run: &Session) -> u64 {
    crate::view::panels::selected(run).unwrap()
}

fn replay(run: &Session) {
    let mut copy = shelter();
    copy.replay(run.commands()).unwrap();
    assert_same(run, &copy, "armor history");
}

/// Enter and s only pick up or release a garment. Use an arrow to swap
/// the first and last pieces across the wrap, then restore and sort.
#[test]
fn scenario_armor_layers_select_move_wrap_and_sort() {
    let mut run = shelter();
    let before = run.mission.world.armor_order();
    assert!(before.len() >= 3);
    let mut desk = open(&mut run);
    assert_eq!(selected(&run), before[0]);
    desk.press(Input::Down, &mut run);
    assert_eq!(selected(&run), before[1]);
    desk.press(Input::Up, &mut run);
    desk.press(Input::Char('s'), &mut run);
    assert_eq!(run.mission.world.armor_order(), before);
    assert!(run.commands().is_empty());
    let mut copy = reload(&run);
    assert_same(&run, &copy, "moving armor");
    desk.press(Input::Up, &mut copy);
    let mut swapped = before.clone();
    swapped.swap(0, before.len() - 1);
    assert_eq!(copy.mission.world.armor_order(), swapped);
    assert_eq!(selected(&copy), before[0]);
    desk.press(Input::Enter, &mut copy);
    desk.press(Input::Down, &mut copy);
    assert_eq!(selected(&copy), swapped[0]);
    assert_eq!(copy.mission.world.armor_order(), swapped);
    pick(&mut desk, &mut copy, 'z');
    swapped.sort_by_key(|&id| {
        let world = &copy.mission.world;
        world
            .armor_profile(world.instance(id).unwrap().kind)
            .unwrap()
            .layer
    });
    assert_eq!(copy.mission.world.armor_order(), swapped);
    assert_eq!(copy.mission.world.elapsed_moves(), 0);
    desk.press(Input::Esc, &mut copy);
    replay(&copy);
}

/// Removing the selected physical copy requires a separate yes, even on
/// reload. Cancel once, then wear the same item again at a chosen position.
#[test]
fn scenario_armor_layers_remove_confirm_and_equip_here() {
    let mut run = shelter();
    let before = run.mission.world.armor_order();
    let id = before
        .iter()
        .copied()
        .rev()
        .find(|&id| matches!(run.mission.world.gear_change(id), Outcome::Removed(_)))
        .unwrap();
    let mut desk = open(&mut run);
    run.pick(ID, id, SELECT).unwrap();
    pick(&mut desk, &mut run, 'u');
    assert_eq!(
        current(&run, Language::En).unwrap().title,
        "Remove selected armor?"
    );
    assert!(run.pick(ID, id, '.').is_err());
    assert!(run.pick(ID, id, 'u').is_err());
    // BN's `query_yn` starts on No, so Enter keeps the garment like Esc.
    assert_eq!(current(&run, Language::En).unwrap().escape, Some("No"));
    for (frame, esc) in frames(&run).iter().zip(["아니오", "아니오", "No", "No"]) {
        assert!(frame.contains(&format!("Esc {esc}")), "{frame}");
        assert!(!frame.contains("Esc 닫기") && !frame.contains("Esc close"));
    }
    for no in [Input::Esc, Input::Enter] {
        desk.press(no, &mut run);
        assert_eq!(selected(&run), id);
        assert_eq!(run.mission.world.armor_order(), before);
        assert!(run.commands().is_empty());
        pick(&mut desk, &mut run, 'u');
    }
    let mut copy = reload(&run);
    assert_same(&run, &copy, "remove question");
    pick(&mut desk, &mut copy, 'y');
    assert!(!copy.mission.world.instance(id).unwrap().equipped);
    let anchor = selected(&copy);
    pick(&mut desk, &mut copy, 'f');
    copy.pick(ID, id, SELECT).unwrap();
    desk.press(Input::Enter, &mut copy);
    let order = copy.mission.world.armor_order();
    assert!(order.windows(2).any(|pair| pair == [id, anchor]));
    assert_eq!(selected(&copy), id);
    desk.press(Input::Esc, &mut copy);
    assert_eq!(copy.mode, Mode::Move);
    replay(&copy);
}

/// H changes only the displayed sprite. Compare the web scene, worn ids,
/// protection and each part's burden before and after a checkpoint.
#[test]
fn scenario_armor_layers_sprite_and_letters_persist_without_changing_protection() {
    let mut run = shelter();
    let mut desk = open(&mut run);
    let id = selected(&run);
    let layers = |run: &Session| {
        let w = &run.mission.world;
        let kind = w.instance(id).unwrap().kind;
        (
            w.armor_order(),
            w.armor_profile(kind),
            w.armor_damage(id),
            BodySite::ALL.map(|site| (w.site_cover(id, site), w.site_encumbrance(site))),
        )
    };
    let sprite = |run: &Session| {
        Snapshot::for_web(run, Default::default(), Language::En)
            .scene
            .player
            .figure
            .worn
            .len()
    };
    let visible = sprite(&run);
    let before = layers(&run);
    pick(&mut desk, &mut run, 'v');
    assert_eq!(sprite(&run), visible - 1);
    let mut copy = reload(&run);
    assert_same(&run, &copy, "hidden armor");
    assert_eq!(layers(&copy), before);
    assert_eq!(sprite(&copy), visible - 1);
    assert!(copy.mission.world.instance(id).unwrap().equipped);
    pick(&mut desk, &mut copy, 'v');
    assert_eq!(sprite(&copy), visible);
    pick(&mut desk, &mut copy, 'a');
    pick(&mut desk, &mut copy, 'n');
    assert!(copy.mission.world.item_letter(id).is_none());
    pick(&mut desk, &mut copy, 'a');
    pick(&mut desk, &mut copy, 'y');
    for item in copy.mission.world.worn_armor_ids() {
        let key = copy.mission.world.item_letter(item).unwrap();
        assert_eq!(copy.mission.world.lettered_item(key), Some(item));
    }
    assert_eq!(layers(&copy), before);
    assert_eq!(copy.mission.world.elapsed_moves(), 0);
    desk.press(Input::Esc, &mut copy);
    replay(&copy);
}

/// Paging uses the parts the worn copies actually cover. A tab switch
/// releases a moving garment, and Esc leaves the screen in a single step.
#[test]
fn scenario_armor_layers_body_part_tabs_clear_selection() {
    let mut run = shelter();
    let mut desk = open(&mut run);
    pick(&mut desk, &mut run, '.');
    for part in BodySite::ALL {
        pick(&mut desk, &mut run, 't');
        let list = current(&run, Language::Ko).unwrap();
        let world = &run.mission.world;
        assert!(list.rows.iter().map(|row| row.id).eq(world
            .armor_order()
            .into_iter()
            .filter(|&id| world.site_cover(id, part).is_some())));
        assert!(!list.actions.iter().any(|action| action.key == Some('o')));
    }
    assert_same(&run, &reload(&run), "body part");
    pick(&mut desk, &mut run, 'g');
    desk.press(Input::Esc, &mut run);
    assert_eq!(run.mode, Mode::Panel);
    desk.press(Input::Esc, &mut run);
    assert_eq!(run.mode, Mode::Move);
    assert!(run.commands().is_empty());
}

/// A touch can change the selection while a layer is being moved. An old
/// arrow command must never move that previous garment or its replacement.
#[test]
fn scenario_armor_layers_touch_releases_the_previous_garment() {
    let mut run = shelter();
    let before = run.mission.world.armor_order();
    let mut desk = open(&mut run);
    pick(&mut desk, &mut run, '.');
    run.pick(ID, before[1], SELECT).unwrap();
    assert!(run.pick(ID, before[0], 'o').is_err());
    assert!(run.pick(ID, before[1], 'o').is_err());
    desk.press(Input::Down, &mut run);
    assert_eq!(selected(&run), before[2]);
    assert_eq!(run.mission.world.armor_order(), before);
    assert!(run.commands().is_empty());
}

/// Wear a real shield through the inventory page. Changing arms asks for
/// confirmation, and a saved affirmative answer must keep the same shield.
#[test]
fn scenario_armor_layers_swap_only_the_confirmed_shield() {
    let start = || {
        let mut run = shelter();
        let shield = crate::controls::gear_testing::give(&mut run, "shield_wooden");
        (run, shield)
    };
    let (mut run, shield) = start();
    let mut desk = open(&mut run);
    let initial = selected(&run);
    assert!(run.pick(ID, initial, 'c').is_err());
    pick(&mut desk, &mut run, 'e');
    run.pick(ID, shield, SELECT).unwrap();
    desk.press(Input::Enter, &mut run);
    assert_eq!(selected(&run), shield);
    let before = run.mission.world.shield_side().unwrap();
    let time = run.mission.world.elapsed_moves();
    pick(&mut desk, &mut run, 'c');
    pick(&mut desk, &mut run, 'n');
    assert_eq!(run.mission.world.shield_side(), Some(before));
    assert_eq!(run.mission.world.elapsed_moves(), time);
    pick(&mut desk, &mut run, 'c');
    let mut copy = reload(&run);
    assert_same(&copy, &run, "change side");
    pick(&mut desk, &mut copy, 'y');
    assert_eq!(copy.mission.world.shield_instance(), Some(shield));
    assert_ne!(copy.mission.world.shield_side().unwrap(), before);
    desk.press(Input::Esc, &mut copy);
    let (mut replayed, _) = start();
    replayed.replay(copy.commands()).unwrap();
    assert_same(&copy, &replayed, "shield side replay");
}
