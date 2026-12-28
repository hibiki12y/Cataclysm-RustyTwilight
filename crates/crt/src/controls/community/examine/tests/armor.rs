use super::*;
use crate::controls::layers::PANEL;
use crt_core::BodySite;

/// Recover one ordinary garment through the ally's gear list. Both the
/// row and its replay must refer to the worn copy, even after a reload.
#[test]
fn gear_panel_can_retrieve_a_worn_copy_from_the_shelter_ally() {
    use crate::controls::community::orders::{GEAR, GEAR_SHIFT};
    let mut game = shelter();
    let id = resident(&game);
    // Keep the recruitment in the replay, including after the checkpoint
    // reconstructs the original neutral resident from the shelter seed.
    let mut table = Table::new(&game);
    game.open_panel("chat").unwrap();
    for key in ['t', 'd', 'a'] {
        let list = current(&game, Language::En).unwrap();
        let reply = list.rows.iter().find(|r| r.shortcut == Some(key)).unwrap();
        table.done(reply.command.clone(), &mut game);
    }
    let list = current(&game, Language::En).unwrap();
    let leave = list.actions.iter().find(|a| a.key == Some('x')).unwrap();
    table.done(leave.pick.clone(), &mut game);
    let world = &game.mission.world;
    assert!(world.is_player_ally(id));
    let before = world.elapsed_moves();
    let cost = u64::from(world.elapsed_cost(100));
    let item = world
        .companion_armor_order(id)
        .into_iter()
        .find(|&i| world.companion_can_take(id, i).is_ok())
        .unwrap();
    let row = u64::from(id) * GEAR_SHIFT + item;
    game.open_panel(GEAR.id).unwrap();
    for lang in [Language::En, Language::Ko] {
        let list = current(&game, lang).unwrap();
        let worn = list.rows.iter().find(|r| r.id == row).unwrap();
        assert!(worn.enabled);
        assert_eq!(worn.cells[1], lang.text("착용 중", "worn"));
    }
    game.pick(GEAR.id, row, SELECT).unwrap();
    let mut copy = reload(&game);
    copy.pick(GEAR.id, row, '.').unwrap();
    let world = &copy.mission.world;
    assert!(!world.companion_armor_order(id).contains(&item));
    assert!(world.cargo_item(item).is_none());
    assert!(world.instance(item).is_some());
    assert_eq!(world.elapsed_moves() - before, cost);
    copy.cancel();
    assert_same(&copy, &reload(&copy), "recovered clothing");
    assert_same(&copy, &replayed(&copy), "replayed recovery");
}

fn open() -> (Session<'static>, u32, Table) {
    let (mut game, id) = companion();
    examine(&mut game, id);
    let mut table = Table::new(&game);
    table.press(Input::Char('r'), &mut game);
    assert_eq!(game.panel().unwrap().id, PANEL.id);
    (game, id, table)
}

fn ids(game: &Session) -> Vec<u64> {
    current(game, Language::En)
        .unwrap()
        .rows
        .into_iter()
        .map(|row| row.id)
        .collect()
}

fn action(game: &mut Session<'static>, table: &mut Table, key: char) {
    let list = current(game, Language::En).unwrap();
    let choice = list
        .actions
        .into_iter()
        .find(|a| a.key == Some(key))
        .unwrap();
    table.done(choice.pick, game);
}

/// Open the same ally by keyboard and touch. Move the innermost garment
/// across the wrap, reload the draft and pay just once when leaving it.
#[test]
fn resume_and_commit_the_selected_companions_layers() {
    let (mut game, id) = companion();
    let original = game.mission.world.companion_armor_order(id);
    assert!(original.len() >= 2);
    let player = game.mission.world.armor_order();
    let before = game.mission.world.elapsed_moves();
    let cost = u64::from(game.mission.world.elapsed_cost(100));
    examine(&mut game, id);
    let mut tapped = reload(&game);
    let mut table = Table::new(&game);
    let choice = current(&game, Language::En)
        .unwrap()
        .rows
        .into_iter()
        .find(|r| r.shortcut == Some('r'))
        .unwrap();
    assert!(choice.enabled);
    table.done(choice.command, &mut tapped);
    table.press(Input::Char('r'), &mut game);
    assert_same(&game, &tapped, "r and tap");
    assert_eq!(ids(&game), original);
    let list = current(&game, Language::En).unwrap();
    assert!(list
        .title
        .contains(&game.mission.world.npc(id).unwrap().name));
    assert!(list.title.contains("Sort Armor"));
    assert!(current(&game, Language::Ko)
        .unwrap()
        .title
        .contains("방어구 정리"));
    assert_eq!(
        list.actions
            .iter()
            .filter_map(|a| a.key)
            .collect::<String>(),
        ".ubtzefg"
    );
    frames(&game);

    table.press(Input::Char('s'), &mut game);
    table.press(Input::Up, &mut game);
    let mut swapped = original.clone();
    swapped.swap(0, original.len() - 1);
    assert_eq!(ids(&game), swapped);
    assert_eq!(game.panel.row, Some(original[0]));
    assert_eq!(game.mission.world.companion_armor_order(id), original);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert!(game.commands().is_empty());

    let mut copy = reload(&game);
    assert_same(&game, &copy, "pending companion layers");
    table.press(Input::Enter, &mut copy);
    table.press(Input::Esc, &mut copy);
    assert_eq!(copy.mode, Mode::Move);
    assert_eq!(copy.mission.world.companion_armor_order(id), swapped);
    assert_eq!(copy.mission.world.armor_order(), player);
    assert_eq!(copy.mission.world.elapsed_moves() - before, cost);
    assert_eq!(copy.commands().matches("{armor-layers:").count(), 1);
    assert_same(&copy, &reload(&copy), "committed companion layers");
    let mut replay = Session::new(game.initial.clone());
    replay.replay(copy.commands()).unwrap();
    assert_same(&copy, &replay, "replay companion layers");
}

/// A body tab must use the ally's coverage, even on empty sites. Browse
/// each tab, restore the help page and leave without moving any garment.
#[test]
fn body_tabs_and_help_are_free_until_exit() {
    let (mut game, id, mut table) = open();
    let order = game.mission.world.companion_armor_order(id);
    let before = game.mission.world.elapsed_moves();
    let cost = u64::from(game.mission.world.elapsed_cost(100));
    action(&mut game, &mut table, '.');
    for part in BodySite::ALL {
        action(&mut game, &mut table, 't');
        let world = &game.mission.world;
        assert!(ids(&game).into_iter().eq(order
            .iter()
            .copied()
            .filter(|&item| world.companion_armor_cover(id, item, part).is_some())));
        assert!(!current(&game, Language::En)
            .unwrap()
            .actions
            .iter()
            .any(|a| a.key == Some('o')));
    }
    action(&mut game, &mut table, 'g');
    table.press(Input::Down, &mut game);
    let help = current(&game, Language::En).unwrap();
    assert!(help.rows.iter().all(|r| r.detail.contains("100 moves")));
    assert_eq!(help.rows.len(), 6);
    for lang in [Language::Ko, Language::En] {
        let help = current(&game, lang).unwrap();
        assert_eq!(help.rows[4].cells[0], "u");
        assert_eq!(help.rows[5].cells[0], "e / E");
    }
    let mut copy = reload(&game);
    assert_same(&game, &copy, "ally help");
    table.press(Input::Esc, &mut copy);
    assert_eq!(copy.mode, Mode::Panel);
    assert!(copy.commands().is_empty());
    assert_eq!(copy.mission.world.elapsed_moves(), before);
    table.press(Input::Esc, &mut copy);
    assert_eq!(copy.mode, Mode::Move);
    assert_eq!(copy.mission.world.companion_armor_order(id), order);
    assert_eq!(copy.mission.world.elapsed_moves() - before, cost);
    let mut replay = Session::new(game.initial.clone());
    replay.replay(copy.commands()).unwrap();
    assert_same(&copy, &replay, "unchanged armor visit");
}

/// The stable layer sort applies to the entire draft. Reject player-only
/// actions, hidden choices, foreign owners and invalid saved permutations.
#[test]
fn sort_and_validate_the_exact_worn_copies() {
    let (mut game, id, mut table) = open();
    let original = ids(&game);
    let player = game.mission.world.armor_order();
    for key in "cvayn".chars() {
        assert!(game.pick(PANEL.id, original[0], key).is_err());
    }
    assert!(game.pick(PANEL.id, player[0], '.').is_err());
    table.press(Input::Char('/'), &mut game);
    table.type_keys("not_a_garment", &mut game);
    table.press(Input::Enter, &mut game);
    assert!(ids(&game).is_empty());
    assert!(game.pick(PANEL.id, original[0], '.').is_err());
    table.press(Input::Char('/'), &mut game);
    table.press(Input::Esc, &mut game);
    action(&mut game, &mut table, '.');
    action(&mut game, &mut table, 'i');
    let mut sorted = ids(&game);
    sorted.sort_by_key(|&item| {
        let world = &game.mission.world;
        world
            .cargo_item(item)
            .and_then(|it| world.armor_profile(it.kind))
            .map(|p| p.layer)
    });
    action(&mut game, &mut table, 'z');
    assert_eq!(ids(&game), sorted);
    let saved = game.panel.clone();
    let mut wrong_owner = saved.clone();
    wrong_owner.companion_armor.as_mut().unwrap().npc = u32::MAX;
    assert!(game.restore_panel(wrong_owner).is_err());
    let mut wrong_panel = saved.clone();
    wrong_panel.id = EXAMINE.id.into();
    assert!(game.restore_panel(wrong_panel).is_err());
    for invalid in [player[0], sorted[1], u64::MAX] {
        let mut bad = saved.clone();
        let draft = bad.companion_armor.as_mut().unwrap();
        draft.order[0] = invalid;
        let deed = Deed::Text {
            field: "companion".into(),
            text: serde_json::to_string(&draft.order).unwrap(),
        };
        assert!(game.restore_panel(bad).is_err());
        assert!(game.perform(&PANEL, u64::from(id), deed).is_err());
    }
    assert_eq!(game.panel, saved);
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.companion_armor_order(id), original);
    assert_eq!(game.mission.world.armor_order(), player);
    table.press(Input::Esc, &mut game);
    assert_eq!(game.mission.world.companion_armor_order(id), sorted);
    assert_same(&game, &replayed(&game), "sorted armor");
}

/// The shelter ally can remove and re-equip the same physical copy without
/// losing a manual swap. Save at both prompts and pay once, on the final Esc.
#[test]
fn companion_dressing_preserves_the_draft_and_charges_only_on_exit() {
    let (mut game, id, mut table) = open();
    let initial = game.initial.clone();
    let world = &game.mission.world;
    let before = world.elapsed_moves();
    let cost = u64::from(world.elapsed_cost(100));
    let player = world.armor_order();
    let original = ids(&game);
    let item = original[0];
    assert!(world.can_remove_companion_armor(id, item));
    let mut pending = original.clone();
    game.pick(PANEL.id, original[1], SELECT).unwrap();
    action(&mut game, &mut table, '.');
    action(&mut game, &mut table, 'o');
    action(&mut game, &mut table, '.');
    pending.swap(1, 2);
    assert_eq!(ids(&game), pending);
    for stale in [
        Command::Panel { id: "look".into() },
        Command::Open { key: 'm' },
    ] {
        assert!(matches!(table.send(stale, &mut game), Reply::Ignored));
        assert_eq!(game.panel().unwrap().id, PANEL.id);
        assert_eq!(ids(&game), pending);
        assert!(game.commands().is_empty());
    }
    game.pick(PANEL.id, item, SELECT).unwrap();
    for cancel in [true, false] {
        table.press(Input::Char('u'), &mut game);
        assert_eq!(ids(&game), [item]);
        assert!(game.pick(PANEL.id, item, '.').is_err());
        if cancel {
            table.press(Input::Esc, &mut game);
        } else {
            action(&mut game, &mut table, 'n');
        }
        assert_eq!(ids(&game), pending);
        assert_eq!(game.panel.row, Some(item));
        assert!(game.commands().is_empty());
    }
    action(&mut game, &mut table, 'u');
    frames(&game);
    let mut copy = reload(&game);
    assert_same(&game, &copy, "ally takeoff prompt");
    action(&mut copy, &mut table, 'y');
    pending.remove(0);
    assert_eq!(ids(&copy), pending);
    assert_eq!(copy.mission.world.companion_armor_order(id), original[1..]);
    assert_eq!(copy.mission.world.elapsed_moves(), before);
    assert!(copy
        .mission
        .world
        .npc(id)
        .unwrap()
        .gear
        .as_ref()
        .unwrap()
        .carried
        .contains(&item));
    assert!(copy.mission.world.can_wear_companion_armor(id, item));
    assert!(copy.commands().contains(":companion-remove="));

    table.press(Input::Char('e'), &mut copy);
    let rows = ids(&copy);
    let world = &copy.mission.world;
    let carried = &world.npc(id).unwrap().gear.as_ref().unwrap().carried;
    assert!(rows.contains(&item));
    assert!(rows
        .iter()
        .all(|id| carried.contains(id) && !player.contains(id)));
    copy.pick(PANEL.id, item, SELECT).unwrap();
    frames(&copy);
    let mut loaded = reload(&copy);
    assert_same(&copy, &loaded, "ally equip choice");
    table.press(Input::Enter, &mut loaded);
    assert_eq!(loaded.panel.row, Some(item));
    assert!(loaded
        .mission
        .world
        .companion_armor_order(id)
        .contains(&item));
    let mut equipped = ids(&loaded);
    equipped.retain(|&id| id != item);
    assert_eq!(equipped, pending);
    assert_eq!(loaded.mission.world.elapsed_moves(), before);

    action(&mut loaded, &mut table, 'u');
    action(&mut loaded, &mut table, 'y');
    let anchor = pending[0];
    loaded.pick(PANEL.id, anchor, SELECT).unwrap();
    action(&mut loaded, &mut table, 'f');
    loaded.pick(PANEL.id, item, SELECT).unwrap();
    let mut here = reload(&loaded);
    table.press(Input::Enter, &mut here);
    pending.insert(0, item);
    assert_eq!(ids(&here), pending);
    assert_eq!(here.panel.row, Some(item));
    assert_eq!(here.mission.world.elapsed_moves(), before);
    assert_eq!(here.commands().matches(":companion-wear=").count(), 2);
    assert_same(&here, &reload(&here), "pending equip here");
    table.press(Input::Esc, &mut here);
    assert_eq!(here.mode, Mode::Move);
    assert_eq!(here.mission.world.companion_armor_order(id), pending);
    assert_eq!(here.mission.world.armor_order(), player);
    assert_eq!(here.mission.world.elapsed_moves() - before, cost);
    assert_eq!(here.commands().matches("{armor-layers:").count(), 5);
    let mut replay = Session::new(initial);
    replay.replay(here.commands()).unwrap();
    assert_same(&here, &replay, "ally dressing history");
}

/// A delayed choice, forged checkpoint or replay must not move a garment
/// owned by the player, a different NPC, or a different equipment slot.
#[test]
fn companion_armor_rejects_foreign_and_stale_copies() {
    let (mut game, id, mut table) = open();
    let original = ids(&game);
    let item = original[0];
    let player = game.mission.world.armor_order()[0];
    assert!(game.pick(PANEL.id, original[1], 'u').is_err());
    assert!(game.pick(PANEL.id, 0, 'u').is_err());
    action(&mut game, &mut table, 'u');
    let prompt = game.panel.clone();
    let mut bad = prompt.clone();
    bad.pages.last_mut().unwrap().row = player;
    assert!(game.restore_panel(bad).is_err());
    assert!(game.pick(PANEL.id, player, 'y').is_err());
    assert_eq!(game.panel, prompt);
    assert!(game.commands().is_empty());
    action(&mut game, &mut table, 'y');
    action(&mut game, &mut table, 'f');
    let saved = game.panel.clone();
    let before = reload(&game);
    for foreign in [player, original[1], u64::MAX] {
        let mut bad = saved.clone();
        bad.row = Some(foreign);
        assert!(game.restore_panel(bad).is_err());
        assert!(game.pick(PANEL.id, foreign, '.').is_err());
    }
    let mut bad = saved.clone();
    bad.pages.last_mut().unwrap().row = item;
    assert!(game.restore_panel(bad).is_err());
    for (field, row, owner) in [
        ("companion-remove", item, id),
        ("companion-remove", player, id),
        ("companion-remove", original[1], u32::MAX),
        ("companion-wear", original[1], id),
        ("companion-wear", player, id),
        ("companion-wear", item, u32::MAX),
        ("companion-wear", u64::MAX, id),
    ] {
        let deed = Deed::Text {
            field: field.into(),
            text: owner.to_string(),
        };
        assert!(game.perform(&PANEL, row, deed).is_err());
    }
    assert_same(
        &game,
        &before,
        "refused changes leave all gear and the pending dialog intact",
    );
}
