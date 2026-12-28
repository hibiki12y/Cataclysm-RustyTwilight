use super::*;
use crate::{
    checkpoint,
    client::tests::{checkout, encode},
    controls::panels::record,
};
use crt_core::{Action, Item, Outcome};
use serde_json::json;

/// Use a real shelter and the same limb state created by a fight. The two
/// different wounds make BN's default selection distinct from the first row.
fn injured() -> (Session<'static>, u32, [u64; 2]) {
    let game = shelter();
    let id = resident(&game);
    let max = game.mission.world.npc(id).unwrap().max_hp();
    // Use the normal checkpoint loader so it also regenerates any neighbors
    // that the camera already made visible at the start.
    let mut saved: serde_json::Value = serde_json::from_slice(&encode(&game)).unwrap();
    let npc = &mut saved["game"]["state"]["world"]["community"]["npcs"][id as usize - 1];
    let mut parts = vec![json!({"hp": max, "max": max}); 6];
    parts[BodyPart::ArmL.main_index()]["hp"] = json!(max - 5);
    parts[BodyPart::LegR.main_index()]["hp"] = json!(max - 20);
    npc["features"]["profile"]["parts"] = json!(parts);
    let (data, maps) = checkout();
    let mut game =
        checkpoint::decode_with_maps(&checkpoint::signed(saved).unwrap(), data, maps).unwrap();
    let world = &mut game.mission.world;
    let first = world.give_starting_item(Item::Bandage).unwrap();
    let second = world.give_starting_item(Item::Bandage).unwrap();
    world.set_item_letter(first, Some('k')).unwrap();
    world.set_item_letter(second, Some('z')).unwrap();
    (game, id, [first, second])
}

fn item_menu(game: &mut Session<'static>, id: u32, table: &mut Table) -> ListPanel {
    examine(game, id);
    table.press(Input::Char('i'), game);
    let list = current(game, Language::En).unwrap();
    assert_eq!(list.title, "Use which item?");
    assert_eq!(
        current(game, Language::Ko).unwrap().title,
        "무엇을 사용하시겠습니까?"
    );
    list
}

/// BN always lets the player choose i. An empty bag returns a free notice,
/// and a healthy patient shows the disabled parts and a working q to cancel.
#[test]
fn use_item_with_no_remedy_or_no_wound_is_free() {
    let mut game = shelter();
    let id = resident(&game);
    let before = game.mission.world.elapsed_moves();
    assert!(game.mission.world.resident_remedies(id).is_empty());
    examine(&mut game, id);
    let mut table = Table::new(&game);
    let option = current(&game, Language::En)
        .unwrap()
        .rows
        .into_iter()
        .find(|r| r.shortcut == Some('i'))
        .unwrap();
    assert!(option.enabled);
    table.done(option.command, &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert!(matches!(&game.notice, Some(Notice::Kept(m)) if m.text(Language::En) == "Never mind"));
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert!(game.commands().is_empty());

    let bandage = game
        .mission
        .world
        .give_starting_item(Item::Bandage)
        .unwrap();
    let list = item_menu(&mut game, id, &mut table);
    assert_eq!(list.rows.len(), 1);
    table.done(list.rows[0].command.clone(), &mut game);
    let body = current(&game, Language::En).unwrap();
    assert_eq!(body.title, "No limb would benefit from it.");
    assert_eq!(body.rows.len(), 7);
    assert!(body.rows[..6]
        .iter()
        .all(|r| !r.enabled && !r.detail.is_empty()));
    assert_eq!(shortcuts(&game), "q");
    assert!(body.rows.last().unwrap().selected);
    let blocked = body.rows.iter().find(|r| !r.enabled).unwrap();
    assert!(game.pick(EXAMINE.id, blocked.id, '.').is_err());
    frames(&game);
    let mut copy = reload(&game);
    table.press(Input::Char('q'), &mut copy);
    assert_eq!(copy.mode, Mode::Move);
    assert!(copy.commands().is_empty());
    assert!(copy.mission.world.instance(bandage).is_some());
    assert_eq!(copy.mission.world.elapsed_moves(), before);
}

/// Neither item selection nor limb previews may charge time or supplies.
/// Resume both pages, then close each with Esc and reject stale item rows.
#[test]
fn treatment_pages_resume_cancel_and_reject_stale_copies() {
    let (mut game, id, copies) = injured();
    let mut table = Table::new(&game);
    let before = game.mission.world.elapsed_moves();
    let items = item_menu(&mut game, id, &mut table);
    assert_eq!(items.rows.len(), 2);
    let first = &items.rows[0];
    let second = &items.rows[1];
    assert_ne!(first.id, second.id);
    assert_ne!(first.shortcut, Some('k'));
    assert_eq!(second.shortcut, Some('z'));
    table.press(Input::End, &mut game);
    assert_eq!(game.panel.row, Some(second.id));
    table.press(Input::Home, &mut game);
    assert_eq!(game.panel.row, Some(first.id));
    table.press(Input::Up, &mut game);
    assert_eq!(game.panel.row, Some(second.id));
    table.press(Input::Down, &mut game);
    assert_eq!(game.panel.row, Some(first.id));
    let json = serde_json::to_value(second).unwrap();
    assert_eq!(json["id"], second.id.to_string());
    assert_eq!(json["command"]["row"], json["id"]);
    frames(&game);
    let mut copy = reload(&game);
    assert_same(&game, &copy, "remedy picker");
    table.press(Input::Esc, &mut copy);
    assert_eq!(copy.mode, Mode::Move);
    assert_eq!(copy.mission.world.elapsed_moves(), before);
    assert!(copy.commands().is_empty());
    table.done(first.command.clone(), &mut game);
    let first_part = game.panel.row.unwrap();
    table.press(Input::Esc, &mut game);
    assert_eq!(game.mode, Mode::Move);
    item_menu(&mut game, id, &mut table);
    table.press(Input::Char('z'), &mut game);
    let body = current(&game, Language::En).unwrap();
    assert!(body.title.starts_with("Select a body part of "));
    assert!(current(&game, Language::Ko)
        .unwrap()
        .title
        .contains("사용할 부위"));
    assert_eq!(body.rows.len(), 6);
    assert_eq!(body.rows[0].cells[0], "Head");
    assert_eq!(body.rows[1].cells[0], "Torso");
    assert_eq!(shortcuts(&game), "12");
    assert!(body
        .rows
        .iter()
        .any(|r| r.selected && r.cells[0] == "R leg"));
    assert!(body.rows.iter().all(|r| !r.detail.is_empty()));
    assert!(game.pick(EXAMINE.id, first_part, '.').is_err());
    assert!(game.pick(EXAMINE.id, first.id, '.').is_err());
    let mut wrong_copy = game.panel.clone();
    wrong_copy.pages[2] = Page {
        key: first.id,
        row: first.id,
    };
    assert!(game.restore_panel(wrong_copy).is_err());
    frames(&game);
    let mut copy = reload(&game);
    assert_same(&game, &copy, "patient body window");
    table.press(Input::Esc, &mut copy);
    assert_eq!(copy.mode, Mode::Move);
    assert_eq!(copy.mission.world.elapsed_moves(), before);
    assert!(copy.commands().is_empty());
    assert!(copies
        .iter()
        .all(|&item| copy.mission.world.instance(item).is_some()));

    let selected = game.panel.row.unwrap();
    let saved = game.panel.clone();
    let world = &mut game.mission.world;
    assert_eq!(
        world.apply(Action::Drop {
            id: copies[1],
            count: 1,
            position: world.player()
        }),
        Outcome::Dropped(Item::Bandage)
    );
    let now = world.elapsed_moves();
    assert!(game.restore_panel(saved).is_err());
    assert!(game.pick(EXAMINE.id, selected, '.').is_err());
    assert_eq!(game.mission.world.elapsed_moves(), now);
    assert!(game.mission.world.instance(copies[0]).is_some());
    assert!(game.commands().is_empty());
}

/// A direct tap, assigned item key and letter on a non-default limb must all
/// consume the chosen copy once. Check the actual wound, cost and replay,
/// including a substituted patient, item, use slot or part in a forged deed.
#[test]
fn treatment_commits_the_patient_copy_and_limb_once() {
    let (mut game, id, [first, second]) = injured();
    let world = &game.mission.world;
    let (_, slot, _) = world
        .resident_remedies(id)
        .into_iter()
        .find(|r| r.0 == second)
        .unwrap();
    let before = world.elapsed_moves();
    let cost = world.resident_remedy_cost(id, second, slot).unwrap();
    assert_eq!(cost, world.elapsed_cost(600));
    let mut table = Table::new(&game);
    let items = item_menu(&mut game, id, &mut table);
    let mut clicked = reload(&game);
    table.done(items.rows[1].command.clone(), &mut clicked);
    table.press(Input::Char('z'), &mut game);
    assert_same(&game, &clicked, "assigned letter and tap");
    let arm = current(&game, Language::En)
        .unwrap()
        .rows
        .into_iter()
        .find(|r| r.cells[0] == "L arm")
        .unwrap();
    assert!(arm.enabled && !arm.selected);
    table.done(arm.command.clone(), &mut clicked);
    table.press(Input::Char(arm.shortcut.unwrap()), &mut game);
    assert_same(&game, &clicked, "direct part choice");
    assert_eq!(game.mode, Mode::Move);
    let world = &game.mission.world;
    assert_eq!(world.elapsed_moves() - before, u64::from(cost));
    assert!(world.instance(first).is_some());
    assert!(world.instance(second).is_none());
    assert!(world
        .resident_effects(id)
        .iter()
        .any(|e| e.id == "bandaged" && e.part == "arm_l"));
    assert!(game.pick(EXAMINE.id, arm.id, '.').is_err());
    let (record, rest) = record::read(game.commands()).unwrap();
    assert_eq!(record.row, arm.id);
    assert_eq!(record.panel, EXAMINE.id);
    assert_eq!(
        record.deed,
        Deed::Text {
            field: "treat".into(),
            text: format!("{id} {second} {slot} arm_l")
        }
    );
    assert!(rest.is_empty());
    assert_same(&game, &reload(&game), "applied dressing");
    let (mut copy, _, _) = injured();
    copy.replay(game.commands()).unwrap();
    assert_same(&game, &copy, "replayed dressing");

    let (mut copy, _, _) = injured();
    for text in [
        format!("{} {second} {slot} arm_l", id + 1),
        format!("{id} {first} {slot} arm_l"),
        format!("{id} {second} {} arm_l", slot + 1),
        format!("{id} {second} {slot} leg_r"),
        format!("{id} {second} {slot} eyes"),
        format!("0{id} {second} {slot} arm_l"),
    ] {
        let forged = record::Record {
            deed: Deed::Text {
                field: "treat".into(),
                text,
            },
            ..record.clone()
        };
        assert!(copy.replay(&forged.to_string()).is_err());
        assert!(copy.commands().is_empty());
        assert_eq!(copy.mission.world.elapsed_moves(), before);
        assert!(copy.mission.world.instance(second).is_some());
    }
}
