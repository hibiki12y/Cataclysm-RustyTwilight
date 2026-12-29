use super::*;
use crate::{
    client::tests::{assert_same, Table},
    controls::{
        gear_testing::{check_frames, game, reload, send},
        panels::SELECT,
        uses::PANEL,
    },
    mission::CampaignRules,
    view::{panels::current, Language},
};
use crt_core::{Action, Wave};
use serde_json::{json, Value};

pub(super) fn choose_row(row: u64, action: char) -> Value {
    json!({"cmd": "choose", "panel": "use-item", "row": row, "action": action.to_string()})
}

fn open(table: &mut Table, game: &mut Session<'static>, item: u64) {
    send(table, json!({"cmd": "panel", "id": "use-item"}), game);
    let row = entry_row(item).unwrap();
    send(table, choose_row(row, SELECT), game);
    send(table, choose_row(row, '.'), game);
}

/// The row of the open page whose second cell or first cell is `cell`.
pub(super) fn row_named(game: &Session, verb: &str, other: &str) -> u64 {
    let list = current(game, Language::En).unwrap();
    let found = list
        .rows
        .iter()
        .find(|row| row.cells[0] == verb && row.cells[1] == other);
    found
        .unwrap_or_else(|| panic!("{verb} {other}: {:?}", list.rows))
        .id
}

/// A worn holster takes the wielded pistol, keeps it over a save and gives it
/// back into the hand. Each step costs BN's time, and the history gives the
/// same game.
#[test]
fn a_worn_holster_takes_and_draws_a_pistol() {
    let start = || {
        let (mut game, ids) = game(CampaignRules::default(), &["bholster", "glock_19"]);
        for &id in &ids {
            game.mission.world.apply(Action::ToggleInstance(id));
        }
        (game, ids)
    };
    let (mut game, ids) = start();
    let (holster, pistol) = (ids[0], ids[1]);
    let world = &game.mission.world;
    assert_eq!(world.weapon_instance(), Some(pistol));
    assert!(world.instance(holster).unwrap().equipped);
    let draw_cost = world.holster_spec(holster).unwrap().draw_cost;
    let moves = world.elapsed_cost(draw_cost);
    let began = world.elapsed_moves();
    let mut table = Table::new(&game);
    open(&mut table, &mut game, holster);
    let store = row_named(&game, "Holster", "Glock 19");
    check_frames(&game, |language| {
        vec![
            language.text("넣기", "Holster").into(),
            language.text("글록 19", "Glock 19").into(),
        ]
    });
    send(&mut table, choose_row(store, '.'), &mut game);
    let world = &game.mission.world;
    assert_eq!(world.weapon_instance(), None);
    assert_eq!(world.nested(holster).count(), 1);
    assert_eq!(world.elapsed_moves(), began + u64::from(moves));
    check_frames(&game, |language| {
        vec![language.text("넣었습니다", "You holster your").into()]
    });

    let mut game = {
        let copy = reload(&game);
        assert_same(&game, &copy, "saved with the pistol away");
        copy
    };
    let draw = row_named(&game, "Draw", "Glock 19");
    send(&mut table, choose_row(draw, '.'), &mut game);
    let world = &game.mission.world;
    assert_eq!(world.weapon_instance(), Some(pistol));
    assert_eq!(world.nested(holster).count(), 0);
    assert_eq!(world.elapsed_moves(), began + 2 * u64::from(moves));

    let (mut copy, _) = start();
    copy.replay(game.commands()).unwrap();
    send(&mut table, json!({"cmd": "back"}), &mut game);
    send(&mut table, json!({"cmd": "back"}), &mut game);
    assert_same(&game, &copy, "replayed");
}

/// A quiver takes arrows from two stacks into one, up to its capacity, shows
/// the number, and empties into the bag without any time.
#[test]
fn a_quiver_is_filled_and_emptied() {
    let start = || {
        game(
            CampaignRules::default(),
            &["quiver", "arrow_wood", "arrow_wood"],
        )
    };
    let (mut game, ids) = start();
    let quiver = ids[0];
    let capacity = game.mission.world.bandolier_spec(quiver).unwrap().capacity;
    let stack = game.mission.world.item_units(ids[1]);
    let held = (2 * stack).min(capacity);
    let began = game.mission.world.elapsed_moves();
    let mut table = Table::new(&game);
    open(&mut table, &mut game, quiver);
    for _ in 0..2 {
        if game.mission.world.bandolier_load(quiver).map_or(0, |l| l.1) == capacity {
            break;
        }
        let list = current(&game, Language::En).unwrap();
        let load = list
            .rows
            .iter()
            .find(|row| row.cells[0] == "Store")
            .unwrap();
        let load = load.id;
        send(&mut table, choose_row(load, '.'), &mut game);
    }
    let world = &game.mission.world;
    assert_eq!(world.bandolier_load(quiver).map(|l| l.1), Some(held));
    assert_eq!(world.nested(quiver).count(), 1, "one stack");
    assert!(world.elapsed_moves() > began);
    check_frames(&game, |language| {
        vec![language.text("비우기", "Unload").into(), format!("×{held}")]
    });
    let mut game = {
        let copy = reload(&game);
        assert_same(&game, &copy, "saved with arrows in the quiver");
        copy
    };
    let before = game.mission.world.elapsed_moves();
    let list = current(&game, Language::En).unwrap();
    let unload = list
        .rows
        .iter()
        .find(|row| row.cells[0] == "Unload")
        .unwrap();
    send(&mut table, choose_row(unload.id, '.'), &mut game);
    let world = &game.mission.world;
    assert_eq!(world.bandolier_load(quiver), None);
    assert_eq!(world.elapsed_moves(), before);

    let (mut copy, _) = start();
    copy.replay(game.commands()).unwrap();
    send(&mut table, json!({"cmd": "back"}), &mut game);
    send(&mut table, json!({"cmd": "back"}), &mut game);
    assert_same(&game, &copy, "replayed");
}

/// A campaign of a released version has no holster row in the use menu.
#[test]
fn an_old_campaign_has_no_gear_rows() {
    let old = CampaignRules::Wave(Wave::of_release("0.209.0").unwrap());
    let (mut game, ids) = game(old, &["holster", "glock_19", "quiver"]);
    game.open_panel(PANEL.id).unwrap();
    let list = current(&game, Language::En).unwrap();
    let gear: Vec<_> = ids.iter().filter_map(|&id| entry_row(id)).collect();
    assert!(list.rows.iter().all(|row| !gear.contains(&row.id)));
}

/// What: a row number of another page of the use menu is not taken for a gear
/// row, though it ends like one or has the gear bit. Why: such a row holds a
/// square or an item in its low bits, so a choice there opened a gear page.
/// How: ask for numbers above the gear rows and for real gear rows.
#[test]
fn rows_of_other_pages_are_not_gear_rows() {
    let foreign = 1 << 60 | 5 << 32;
    for row in [
        foreign | GEAR_SLOT,
        foreign | 3 << 6 | GEAR_SLOT,
        foreign | TAG,
    ] {
        assert!(!owns(row), "{row:#x}");
        assert_eq!(entry_item(row), None);
        assert_eq!(Choice::read(row), None);
    }
    let choice = Choice {
        verb: Verb::Practice,
        host: ITEM - 1,
        other: ITEM - 1,
        extra: EXTRA - 1,
    };
    let row = choice.row().unwrap();
    assert!(owns(row));
    assert_eq!(Choice::read(row), Some(choice));
    assert_eq!(entry_item(entry_row(7).unwrap()), Some(7));
}

/// What: the lines about a holster name it in Korean. Why: the log keeps its
/// Korean text, and it had the English name for a player without language
/// files. How: put a pistol away, draw it and read the Korean of both lines.
#[test]
fn holster_messages_use_the_korean_name() {
    let (mut game, ids) = game(CampaignRules::default(), &["holster", "glock_19"]);
    for &id in &ids {
        game.mission.world.apply(Action::ToggleInstance(id));
    }
    let mut table = Table::new(&game);
    open(&mut table, &mut game, ids[0]);
    for (verb, done) in [
        ("Holster", "권총집에 넣었습니다"),
        ("Draw", "권총집에서 꺼냈습니다"),
    ] {
        let row = row_named(&game, verb, "Glock 19");
        send(&mut table, choose_row(row, '.'), &mut game);
        let (_, entry) = game.visible_messages().next().expect("a message");
        let line = entry.message.text(Language::Ko);
        assert!(line.contains(done), "{line}");
    }
}
