use super::*;

fn cut_sheet() -> Session<'static> {
    let mut game = shelter(42);
    let w = &mut game.mission.world;
    let knife = w
        .instances()
        .find(|it| it.position.is_none() && w.item_id(it.kind) == "pockknife")
        .unwrap()
        .id;
    w.wield_starting_item(knife).unwrap();
    w.tear_down_curtains(w.player().neighbor(Direction::East).unwrap())
        .unwrap();
    let sheets = w
        .ground_instances_at(w.player())
        .filter(|it| w.item_id(it.kind) == "sheet")
        .map(|it| it.id)
        .collect::<Vec<_>>();
    let [first, second] = sheets[..] else {
        panic!("expected two sheets");
    };
    // A save from before the storage prompt wore the second sheet.
    game.replay(&format!(",{first}.,{second}.;{first}z"))
        .unwrap();
    game
}

/// One sheet yields two charge stacks. Mark all or part of each in the
/// picker and compare the clock, both destinations and the replay.
#[test]
fn picking_up_sheet_materials_costs_two_turns() {
    let start = cut_sheet();
    for (keys, rags, thread) in [("bc", 20, 50), ("10b25c", 10, 25)] {
        let mut game = reload(&start);
        let mut desk = Table::new(&game);
        let before = game.mission.world.elapsed_moves();
        desk.done(action("pickup"), &mut game);
        for key in keys.chars() {
            desk.done(action(&format!("pickup/key/{key}")), &mut game);
        }
        let (marked, preview) = game.menu.pickup_load(&game.mission.world);
        assert_eq!(marked, rags + thread);
        let mut game = reload(&game);
        desk.press(Input::Enter, &mut game);
        let w = &game.mission.world;
        assert_eq!(w.elapsed_moves() - before, 200);
        assert_eq!(w.load(), preview);
        for (material, taken, total) in [("rag", rags, 20), ("thread", thread, 50)] {
            let quantity = |at| {
                w.instances()
                    .filter(|it| it.position == at && w.item_id(it.kind) == material)
                    .map(|it| w.item_units(it.id))
                    .sum::<u32>()
            };
            assert_eq!(quantity(None), taken, "{material}");
            assert_eq!(quantity(Some(w.player())), total - taken, "{material}");
        }
        let mut replay = reload(&start);
        replay
            .replay(&game.commands()[start.commands().len()..])
            .unwrap();
        assert_same(&game, &replay, keys);
        reload(&game);
    }
}

/// The original per-id command stream must retain its old cost, including
/// a pair of identical rags taken with separate confirmations.
#[test]
fn individual_rag_pickups_still_take_individual_turns() {
    let mut game = cut_sheet();
    let w = &game.mission.world;
    let at = w.player();
    let ids = w
        .ground_instances_at(at)
        .filter(|it| w.item_id(it.kind) == "rag")
        .map(|it| it.id)
        .collect::<Vec<_>>();
    let before = w.elapsed_moves();
    let thread = w
        .ground_instances_at(at)
        .find(|it| w.item_id(it.kind) == "thread")
        .unwrap()
        .id;
    assert_eq!(ids.len(), 20);
    for id in ids.into_iter().chain([thread]) {
        game.replay(&format!(",{id}.")).unwrap();
    }
    assert_eq!(game.mission.world.elapsed_moves() - before, 2100);
    reload(&game);
}

/// One row can span two squares. A label separates a third stack on the
/// same square and identical knives still need one turn per physical item.
#[test]
fn material_pickups_respect_squares_labels_and_discrete_equipment() {
    let mut game = shelter(42);
    let w = &mut game.mission.world;
    let tiles = Direction::ALL
        .into_iter()
        .filter_map(|dir| w.player().neighbor(dir))
        .filter(|&p| {
            w.can_pick_up_at(p) && w.map().standing_cost(p).is_some() && w.items_at(p).is_empty()
        })
        .take(2)
        .collect::<Vec<_>>();
    let (a, b) = (tiles[0], tiles[1]);
    let mut ids = Vec::new();
    for at in [a, b, a] {
        for _ in 0..2 {
            let id = w.place_single_by_id(at, "rag").unwrap();
            if ids.len() >= 4 {
                w.update_item_state(id, |state| {
                    state.vars.insert("item_label".into(), "Ada".into());
                })
                .unwrap();
            }
            ids.push(id);
        }
    }
    for _ in 0..2 {
        ids.push(w.place_single_by_id(a, "pockknife").unwrap());
    }
    let before = w.elapsed_moves();
    // Neither a duplicate nor a second source, a label or a discrete
    // weapon can turn a list of ids into a single paid pickup.
    for (i, j) in [(0, 0), (0, 2), (0, 4), (6, 7)] {
        assert!(w.pickup_materials(&[ids[i], ids[j]]).is_err());
    }
    let mut replay = reload(&game);
    let mut desk = Table::new(&game);
    desk.done(action("pickup_all"), &mut game);
    desk.done(action("pickup/key/,"), &mut game);
    assert_eq!(game.menu.pickup_load(&game.mission.world).0, 8);
    desk.press(Input::Enter, &mut game);
    let w = &game.mission.world;
    assert_eq!(w.elapsed_moves() - before, 500);
    assert!(ids
        .iter()
        .all(|&id| w.instance(id).unwrap().position.is_none()));
    for &id in &ids[4..6] {
        assert_eq!(w.item_state(id).unwrap().vars["item_label"], "Ada");
    }
    replay.replay(game.commands()).unwrap();
    assert_same(&game, &replay, "distinct stacks");
    reload(&game);
}

/// With a spare sheet in the backpack there is room for nine rags. Keep
/// the rest and the next marked material in place when the bag fills up.
#[test]
fn a_full_bag_stops_a_material_pickup_before_the_next_row() {
    let mut game = cut_sheet();
    let w = &game.mission.world;
    let extra = w
        .instances()
        .find(|it| it.equipped && w.item_id(it.kind) == "sheet")
        .unwrap()
        .id;
    game.replay(&format!(";{extra}e")).unwrap();
    assert_eq!(game.mission.world.load().volume_ml, 4125);
    let before = game.mission.world.elapsed_moves();
    let mut desk = Table::new(&game);
    desk.done(action("pickup"), &mut game);
    for key in ["b", "c"] {
        desk.done(action(&format!("pickup/key/{key}")), &mut game);
    }
    desk.press(Input::Enter, &mut game);
    let w = &game.mission.world;
    assert_eq!(w.elapsed_moves() - before, 100);
    assert!(!w.instance(extra).unwrap().equipped);
    assert_eq!(w.load().volume_ml, 6375);
    let remaining = |name| {
        w.ground_instances_at(w.player())
            .filter(|it| w.item_id(it.kind) == name)
            .map(|it| w.item_units(it.id))
            .sum::<u32>()
    };
    assert_eq!(remaining("rag"), 11);
    assert_eq!(remaining("thread"), 50);
    reload(&game);
}

/// A group of claimed rags goes through the same theft question as a
/// single one. Neither a refused pickup nor a forged group may take them.
#[test]
fn a_material_pickup_cannot_bypass_ownership() {
    let mut game = cut_sheet();
    let w = &mut game.mission.world;
    let ids = w
        .ground_instances_at(w.player())
        .filter(|it| w.item_id(it.kind) == "rag")
        .map(|it| it.id)
        .collect::<Vec<_>>();
    for &id in &ids {
        w.set_item_owner(id, Some("free_merchants")).unwrap();
    }
    let before = w.elapsed_moves();
    assert!(w.pickup_materials(&ids).is_err());
    let mut desk = Table::new(&game);
    desk.done(action("pickup"), &mut game);
    desk.done(action("pickup/key/b"), &mut game);
    desk.press(Input::Enter, &mut game);
    assert!(game.theft.is_some());
    desk.press(Input::Char('n'), &mut game);
    let w = &game.mission.world;
    assert_eq!(w.elapsed_moves(), before);
    for id in ids {
        assert_eq!(w.item_owner(id), Some("free_merchants"));
        assert_eq!(w.instance(id).unwrap().position, Some(w.player()));
    }
}
