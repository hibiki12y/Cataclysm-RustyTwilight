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

/// A pile that is too heavy gets the same question as one that does not fit.
/// What: the text, the only answer and its replay. Why: the pile was refused
/// with a message, although BN lets the hands take it. How: hold an engine
/// that already weighs more than the survivor can lift, mark three rags, and drop
/// the engine for them.
#[test]
fn a_material_pile_that_is_too_heavy_can_be_held() {
    let (mut game, here, _, _) = sheets(false, 0);
    let world = &mut game.mission.world;
    let engine = world.place_single_by_id(here, "v12_combustion").unwrap();
    world.apply(crt_core::Action::EquipPickup(
        engine,
        crt_core::PickupGear::Wield,
    ));
    assert_eq!(world.weapon_instance(), Some(engine));
    for _ in 0..3 {
        world.place_single_by_id(here, "rag").unwrap();
    }
    let first = reload(&game);
    let mut desk = Table::new(&game);
    mark_sheets(&mut game, &mut desk);
    let snap = Snapshot::for_web(&game, Default::default(), Language::En);
    let inv = serde_json::to_value(snap.inventory.unwrap()).unwrap();
    assert_eq!(inv["pickup"]["overflow"], "The rag (3) is too heavy!");
    let keys: Vec<_> = snap.actions.iter().map(|row| row.key).collect();
    assert_eq!(keys, [Some('w')]);
    let mut game = reload(&game);
    desk.type_keys("w2", &mut game);
    let world = &game.mission.world;
    let held = world.instance(world.weapon_instance().unwrap()).unwrap();
    assert_eq!(world.item_id(held.kind), "rag");
    assert_eq!(world.item_units(held.id), 3);
    let engine = world.instance(engine).unwrap();
    assert_eq!(engine.position, Some(world.player()));
    let mut replay = reload(&first);
    replay.replay(game.commands()).unwrap();
    assert_same(&game, &replay, "heavy rags");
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

fn loaded_bag() -> Session<'static> {
    let mut game = cut_sheet();
    let w = &game.mission.world;
    let extra = w
        .instances()
        .find(|it| it.equipped && w.item_id(it.kind) == "sheet")
        .unwrap()
        .id;
    game.replay(&format!(";{extra}e")).unwrap();
    assert_eq!(game.mission.world.load().volume_ml, 4125);
    game
}

fn materials_at(w: &crt_core::World<'_>, at: Option<Point>) -> [u32; 2] {
    ["rag", "thread"].map(|name| {
        w.instances()
            .filter(|it| it.position == at && w.item_id(it.kind) == name)
            .map(|it| w.item_units(it.id))
            .sum()
    })
}

/// The shelter bench has 20 rags and 50 thread. The unselected tenth
/// rag stays put, but a request for ten must ask about the whole amount.
#[test]
fn a_full_bag_checks_the_requested_charges_before_taking_any() {
    let start = loaded_bag();
    let before = start.mission.world.elapsed_moves();
    for (keys, requested, taken, thread, cost) in [
        ("bc", 20, 0, 50, 100),
        ("cb", 20, 0, 50, 100),
        ("b", 20, 0, 0, 0),
        ("10b25c", 10, 0, 25, 100),
        ("9bc", 0, 9, 50, 200),
        ("9b", 0, 9, 0, 100),
    ] {
        let mut game = reload(&start);
        let mut desk = Table::new(&game);
        ask_about_materials(&mut game, &mut desk, keys);
        if requested > 0 {
            assert_eq!(game.mode, Mode::Nearby, "{keys}");
            let snap = Snapshot::for_web(&game, Default::default(), Language::En);
            let inv = serde_json::to_value(snap.inventory.unwrap()).unwrap();
            assert_eq!(
                inv["pickup"]["overflow"],
                format!("Not enough capacity to stash rag ({requested}).")
            );
            assert_eq!(snap.actions[0].key, Some('w'));
            assert!(!snap.actions.iter().any(|a| a.key == Some('W')));
            game = reload(&game);
            desk.press(Input::Esc, &mut game);
        }
        let w = &game.mission.world;
        assert_eq!(game.mode, Mode::Move, "{keys}");
        assert_eq!(w.elapsed_moves() - before, cost, "{keys}");
        assert_eq!(w.weapon_instance(), start.mission.world.weapon_instance());
        assert_eq!(materials_at(w, None), [taken, thread], "{keys}");
        assert_eq!(
            materials_at(w, Some(w.player())),
            [20 - taken, 50 - thread],
            "{keys}"
        );
        let mut replay = reload(&start);
        replay
            .replay(&game.commands()[start.commands().len()..])
            .unwrap();
        assert_same(&game, &replay, keys);
        reload(&game);
    }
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

fn ask_about_materials(game: &mut Session<'static>, desk: &mut Table, keys: &str) {
    desk.done(action("pickup"), game);
    for key in keys.chars() {
        desk.done(action(&format!("pickup/key/{key}")), game);
    }
    desk.press(Input::Enter, game);
}

/// Asking and canceling cannot combine or move the rags. Only a confirmed
/// decision about the knife may put the selected quantity in the hands.
#[test]
fn a_material_swap_commits_only_the_requested_quantity_and_replays() {
    let start = loaded_bag();
    let knife = start.mission.world.weapon_instance().unwrap();
    let mut desk = Table::new(&start);
    for (keys, amount, thread) in [("bc", 20, 50), ("10b25c", 10, 25)] {
        let mut game = reload(&start);
        ask_about_materials(&mut game, &mut desk, keys);
        let id = game.menu.id.unwrap();
        let before = game.mission.world.elapsed_moves();
        let bag = game.mission.world.load();
        let other = if amount == 10 { 20 } else { 10 };
        desk.refused(
            action(&format!("pickup/overflow/{id}/{knife}/{other}/w")),
            &mut game,
            crate::client::Refused::NotNow,
        );
        let mut choose = reload(&game);
        desk.press(Input::Char('w'), &mut choose);
        assert_eq!(choose.mission.world.elapsed_moves(), before);
        assert_eq!(choose.commands(), game.commands());
        let mut cancel = reload(&choose);
        desk.press(Input::Esc, &mut cancel);
        let w = &cancel.mission.world;
        assert_eq!(w.weapon_instance(), Some(knife));
        assert_eq!(w.elapsed_moves(), before);
        assert_eq!(w.load(), bag);
        assert_eq!(materials_at(w, None), [0, thread]);
        assert!((id..id + 20)
            .all(|i| w.item_units(i) == 1 && w.instance(i).unwrap().position == Some(w.player())));
        for key in ['1', '2'] {
            let mut typed = reload(&choose);
            let mut tapped = reload(&choose);
            let button = Snapshot::for_web(&tapped, Default::default(), Language::Ko)
                .actions
                .into_iter()
                .find(|a| a.key == Some(key))
                .unwrap()
                .pick;
            desk.done(button, &mut tapped);
            desk.press(Input::Char(key), &mut typed);
            assert_same(&typed, &tapped, keys);
            let w = &typed.mission.world;
            assert_eq!(typed.mode, Mode::Move);
            let stow = key == '1';
            let (knife_weight, knife_volume) = w.transfer_dimensions(knife, 1);
            let (weight, volume) = w.transfer_dimensions(id, amount);
            assert_eq!(
                (weight, volume),
                (80_000 * u64::from(amount), 250 * u64::from(amount))
            );
            assert_eq!(w.weapon_instance(), Some(id));
            assert_eq!(w.item_units(id), amount);
            assert_eq!(
                w.instance(knife).unwrap().position,
                (!stow).then(|| w.player())
            );
            assert_eq!(
                w.load().volume_ml,
                bag.volume_ml + if stow { knife_volume } else { 0 }
            );
            assert_eq!(
                w.load().weight_mg,
                bag.weight_mg + weight - if stow { 0 } else { knife_weight }
            );
            assert_eq!(materials_at(w, None), [amount, thread]);
            assert_eq!(
                materials_at(w, Some(w.player())),
                [20 - amount, 50 - thread]
            );
            assert_eq!(w.elapsed_moves() - before, if stow { 200 } else { 100 });
            let mut replay = reload(&start);
            replay
                .replay(&typed.commands()[start.commands().len()..])
                .unwrap();
            assert_same(&typed, &replay, keys);
            reload(&typed);
        }
    }
}

/// A pile put down after a swap is still a normal source of counted
/// charges for the pickup list, saved games and the crafting planner.
#[test]
fn putting_down_a_wielded_material_allows_splitting_and_consumption() {
    use crt_core::crafting::{Component, Requirements};
    let start = loaded_bag();
    let mut game = reload(&start);
    let mut desk = Table::new(&game);
    ask_about_materials(&mut game, &mut desk, "bc");
    let id = game.menu.id.unwrap();
    desk.press(Input::Char('w'), &mut game);
    desk.press(Input::Char('1'), &mut game);
    game = reload(&game);
    game.replay(&format!(";{id}.")).unwrap();
    let mut game = reload(&game);
    let w = &game.mission.world;
    assert_eq!(w.weapon_instance(), None);
    assert_eq!(w.item_units(id), 20);
    assert_eq!(w.instance(id).unwrap().position, Some(w.player()));
    let empty = w.load();
    let mut hands = reload(&game);
    ask_about_materials(&mut hands, &mut desk, "10b");
    let mut hands = reload(&hands);
    desk.press(Input::Char('w'), &mut hands);
    let w = &hands.mission.world;
    let half = w.weapon_instance().unwrap();
    assert_ne!(half, id);
    assert_eq!((w.item_units(id), w.item_units(half)), (10, 10));
    assert_eq!(w.load().weight_mg, empty.weight_mg + 800_000);
    assert_eq!(w.load().volume_ml, empty.volume_ml);
    // The two ten-charge packs now form one row. A second partial
    // swap must also leave the unused charges on their original square.
    let mut hands = reload(&hands);
    hands.replay(&format!(";{half}.")).unwrap();
    ask_about_materials(&mut hands, &mut desk, "15b");
    let mut hands = reload(&hands);
    desk.press(Input::Char('w'), &mut hands);
    let w = &hands.mission.world;
    assert_eq!(w.item_units(w.weapon_instance().unwrap()), 15);
    assert_eq!(materials_at(w, Some(w.player())), [5, 0]);
    assert_eq!(w.load().weight_mg, empty.weight_mg + 1_200_000);
    assert_eq!(w.load().volume_ml, empty.volume_ml);
    reload(&hands);
    ask_about_materials(&mut game, &mut desk, "9b");
    assert_eq!(game.mode, Mode::Move);
    let mut game = reload(&game);
    let w = &game.mission.world;
    assert_eq!(materials_at(w, None), [9, 50]);
    assert_eq!(materials_at(w, Some(w.player())), [11, 0]);
    assert_eq!(w.load().weight_mg, empty.weight_mg + 720_000);
    assert_eq!(w.load().volume_ml, empty.volume_ml + 2250);
    let mut replay = reload(&start);
    replay
        .replay(&game.commands()[start.commands().len()..])
        .unwrap();
    assert_same(&game, &replay, "split after wield");
    let recipes = game.mission.recipes().unwrap();
    let w = &mut game.mission.world;
    let needs = |count| Requirements {
        components: vec![vec![Component {
            id: "rag".into(),
            count,
            recoverable: true,
        }]],
        ..Default::default()
    };
    assert!(w.consume_requirements(recipes, &needs(21), 1).is_err());
    w.consume_requirements(recipes, &needs(12), 1).unwrap();
    let remaining = materials_at(w, None)[0] + materials_at(w, Some(w.player()))[0];
    assert_eq!(remaining, 8);
    let mut game = reload(&game);
    let w = &mut game.mission.world;
    w.consume_requirements(recipes, &needs(8), 1).unwrap();
    assert_eq!(materials_at(w, None), [0, 50]);
    assert_eq!(materials_at(w, Some(w.player())), [0, 0]);
    assert_eq!(w.load(), empty);
    reload(&game);
}

/// A pre-fix replay named the nine affordable ids then tried the tenth.
/// Its physical commands and elapsed time stay valid on the new reader.
#[test]
fn an_old_prefix_command_still_takes_nine_and_leaves_the_thread() {
    let mut game = loaded_bag();
    let w = &game.mission.world;
    let first = w
        .ground_instances_at(w.player())
        .filter(|it| w.item_id(it.kind) == "rag")
        .map(|it| it.id)
        .min()
        .unwrap();
    let before = w.elapsed_moves();
    game.replay(&format!(
        "{{transfer:{}:material_pickup=39}},{}.",
        first * 2,
        first + 9
    ))
    .unwrap();
    let w = &game.mission.world;
    assert_eq!(w.elapsed_moves() - before, 100);
    assert_eq!(materials_at(w, None), [9, 0]);
    assert_eq!(materials_at(w, Some(w.player())), [11, 50]);
    reload(&game);
}

/// The first ten rags can be wielded together. Neither a neighboring
/// owner's pile nor a labeled rag in the same square can fill that request.
#[test]
fn a_material_swap_rechecks_the_owner_and_state_of_every_charge() {
    let mut game = loaded_bag();
    let w = &mut game.mission.world;
    let here = w.player();
    let mut ids = w
        .ground_instances_at(here)
        .filter(|it| w.item_id(it.kind) == "rag")
        .map(|it| it.id)
        .collect::<Vec<_>>();
    ids.sort_unstable();
    for &id in &ids[10..14] {
        w.set_item_owner(id, Some("free_merchants")).unwrap();
    }
    for &id in &ids[14..18] {
        w.set_item_owner(id, Some("old_guard")).unwrap();
    }
    for &id in &ids[18..] {
        w.update_item_state(id, |state| {
            state.vars.insert("item_label".into(), "Ada".into());
        })
        .unwrap();
    }
    let before = w.elapsed_moves();
    for (id, count) in [(ids[0], 11), (ids[1], 10), (ids[10], 4), (ids[14], 4)] {
        assert!(w
            .wield_materials(id, count, crt_core::PickupGear::DropAndWield)
            .is_err());
    }
    // Nine fit into the bag as well. The hands may still take them.
    w.clone()
        .wield_materials(ids[0], 9, crt_core::PickupGear::DropAndWield)
        .unwrap();
    assert_eq!(w.elapsed_moves(), before);
    assert_eq!(materials_at(w, Some(here)), [20, 50]);
    let mut desk = Table::new(&game);
    desk.done(action("pickup"), &mut game);
    desk.done(action(&format!("pickup/toggle/{}", ids[0])), &mut game);
    desk.press(Input::Enter, &mut game);
    let mut game = reload(&game);
    desk.press(Input::Char('w'), &mut game);
    desk.press(Input::Char('1'), &mut game);
    let game = reload(&game);
    let w = &game.mission.world;
    assert_eq!(w.weapon_instance(), Some(ids[0]));
    assert_eq!(w.item_units(ids[0]), 10);
    for &id in &ids[10..] {
        assert_eq!(w.item_units(id), 1);
        assert_eq!(w.instance(id).unwrap().position, Some(here));
    }
    for &id in &ids[10..14] {
        assert_eq!(w.item_owner(id), Some("free_merchants"));
    }
    for &id in &ids[14..18] {
        assert_eq!(w.item_owner(id), Some("old_guard"));
    }
    for &id in &ids[18..] {
        assert_eq!(w.item_state(id).unwrap().vars["item_label"], "Ada");
    }
}

/// An attack during the thread pickup must interrupt the batch before
/// asking about the rags or sending a second command for the rags.
#[test]
fn an_interrupted_pickup_does_not_continue_to_the_material_prompt() {
    let mut game = loaded_bag();
    add_visible_attacker(&mut game);
    let mut replay = reload(&game);
    let before = game.mission.world.elapsed_moves();
    let mut desk = Table::new(&game);
    ask_about_materials(&mut game, &mut desk, "bc");
    stop_picking_up(&mut desk, &mut game);
    let w = &game.mission.world;
    assert_eq!(game.mode, Mode::Move);
    assert!(w.pickup_interrupted(before));
    assert_eq!(materials_at(w, None), [0, 50]);
    assert_eq!(materials_at(w, Some(w.player())), [20, 0]);
    let from = replay.commands().len();
    replay.replay(&game.commands()[from..]).unwrap();
    assert_same(&game, &replay, "interrupted before swap");
}
