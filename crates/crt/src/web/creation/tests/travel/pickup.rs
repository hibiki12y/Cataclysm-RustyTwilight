//! The edge of a persisted area can run between two adjacent squares.
mod materials;

use super::*;
use crate::{
    client::{
        tests::{assert_same, Table},
        Button, Command, Input,
    },
    controls::{gear_testing::give, transfer, Mode},
    view::{snapshot::Snapshot, Language},
    web::window::local_command,
};

fn supplies() -> (Session<'static>, u64, Point) {
    let mut game = shelter(42);
    let w = &mut game.mission.world;
    assert!(w.manual_pickup());
    assert!(!w.auto_pickup_enabled());
    let (edge, _) = w.native_exit(Direction::East).unwrap();
    let id = w.place_single_by_id(edge, "nail").unwrap();
    (game, id, edge)
}

fn action(id: &str) -> Command {
    Command::Action { id: id.into() }
}

fn add_visible_attacker(game: &mut Session<'_>) {
    let w = &mut game.mission.world;
    let at = Direction::ALL
        .into_iter()
        .filter_map(|dir| w.player().neighbor(dir))
        .find(|&p| w.map().standing_cost(p).is_some() && w.can_see(p))
        .unwrap();
    w.spawn_tutorial_zombie(at).unwrap();
}

/// BN asks whether to stop. Yes leaves the rest where it is.
fn stop_picking_up(table: &mut Table, game: &mut Session<'static>) {
    let list = crate::view::panels::current(game, Language::En).expect("a question");
    assert!(list.title.ends_with(" Stop picking up?"), "{}", list.title);
    // The answer is not recorded, so a replay lacks its message.
    let history = game.history.clone();
    table.press(Input::Char('y'), game);
    let last = game.history.rows().next().unwrap().1.message.clone();
    assert!(last.text(Language::En).starts_with("Left "), "{last:?}");
    game.history = history;
}

/// Hover the nails on the previous map. Only the visible stack name
/// crosses the seam, and a remembered cell loses its contents completely.
#[test]
fn a_hover_across_the_boundary_uses_only_the_visible_stack() {
    use crate::view::{scene::Cell, View};
    let (mut game, _, edge) = supplies();
    walk_to(&mut game, edge);
    game.key('6').unwrap();
    let before = checkpoint::encode(&checkout().0, &game).unwrap();
    for language in [Language::En, Language::Ko] {
        let view = View {
            language,
            color: false,
        };
        let mut scene = Snapshot::for_web(&game, Default::default(), language).scene;
        let point = scene.player.at.neighbor(Direction::West).unwrap();
        assert!(scene.window.unwrap().local(point, &game.mission).is_none());
        let name = language.item_name_by_id(game.mission.world.map().catalog(), "nail");
        let hover = view.inspect_web(&game.mission, &scene, point);
        assert!(hover.contains(name), "{hover} lacks {name}");
        let index = scene
            .cells
            .iter()
            .position(|cell| cell.at() == point)
            .unwrap();
        scene.cells[index] = Cell::Memory {
            at: point,
            glyph: '.',
            terrain: None,
            furniture: None,
            vehicle: None,
        };
        assert_eq!(
            view.inspect_web(&game.mission, &scene, point),
            format!("{}  .", language.text("기억 속 지형", "Remembered terrain"))
        );
        scene.cells.remove(index);
        assert_eq!(
            view.inspect_web(&game.mission, &scene, point),
            language.text("보이지 않습니다.", "Out of sight")
        );
    }
    assert!(before == checkpoint::encode(&checkout().0, &game).unwrap());
}

/// Put a pack on the last square of the shelter map. From the first
/// square east of it, compare examine, directional and nearby pickup,
/// then resume a partial selection and account for all charges after replay.
#[test]
fn scenario_pickup_keeps_the_original_floor_and_charges_across_a_boundary() {
    let (mut game, id, edge) = supplies();
    let units = game.mission.world.item_units(id);
    assert!(units > 2);
    walk_to(&mut game, edge);
    assert_eq!(
        game.mission.world.instance(id).unwrap().position,
        Some(edge)
    );
    game.key('6').unwrap();
    assert_eq!(game.mission.world.player().x, 0);
    let (west, at) = game
        .mission
        .world
        .neighbor_pickup_view(Direction::West)
        .expect("previous map still contains the nails");
    assert_eq!(at, edge);
    assert_eq!(west.instance(id).unwrap().position, Some(edge));
    assert_eq!(west.item_units(id), units);
    let here = position(&game);
    let before = game.mission.world.elapsed_moves();
    let mut desk = Table::new(&game);
    let row_id = id.to_string();
    let sheet = |g: &Session| {
        let snap = Snapshot::for_web(g, Default::default(), Language::En);
        let inv = serde_json::to_value(snap.inventory.expect("pickup selection")).unwrap();
        inv["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == row_id)
            .unwrap()
            .clone()
    };
    let walked = game.commands().len();
    let mut selected = None;
    for input in ["pickup_all", "pickup_manual", "secondary", "examine_manual"] {
        if input != "secondary" {
            desk.done(action(input), &mut game);
        }
        if input != "pickup_all" {
            let snap = Snapshot::for_web(&game, Default::default(), Language::En);
            let at = snap.scene.player.at.neighbor(Direction::West).unwrap();
            let click = local_command(
                Command::Click {
                    x: at.x,
                    y: at.y,
                    button: if input == "secondary" {
                        Button::Secondary
                    } else {
                        Button::Primary
                    },
                },
                &game,
                false,
            );
            if input == "secondary" {
                assert_eq!(
                    click,
                    Command::WindowAdjacent {
                        direction: Direction::West
                    }
                );
            } else {
                assert_eq!(click, Command::Key { key: '4' });
            }
            desk.done(click, &mut game);
        }
        assert_eq!(game.mode, Mode::Nearby, "{input}");
        let row = sheet(&game);
        assert_eq!(row["selection"]["units"], units);
        assert!(row["weight_mg"].as_u64().unwrap() > 0);
        assert_eq!(position(&game), here);
        assert_eq!(game.mission.world.elapsed_moves(), before);
        if input == "examine_manual" {
            selected = Some(row);
        } else {
            desk.press(Input::Esc, &mut game);
        }
    }
    // Right-click and e describe the ground before offering the nails.
    // These two free observations share a log entry and record no action.
    assert_eq!(game.commands().len(), walked);
    let (_, ground) = game.visible_messages().next().unwrap();
    assert!(ground.message.text(Language::En).starts_with("That is a "));
    assert_eq!(ground.count, 2);
    desk.done(action("pickup/key/2"), &mut game);
    let click = serde_json::from_value(selected.unwrap()["pick"].clone()).unwrap();
    desk.done(click, &mut game);
    let mut copy = reload(&game);
    assert_eq!(sheet(&copy)["selection"]["marked"], 2);
    desk.press(Input::Enter, &mut copy);
    assert_eq!(copy.mode, Mode::Move);
    assert_eq!(position(&copy), here);
    assert!(copy.mission.world.elapsed_moves() > before);
    assert!(copy.commands().contains("edge_pickup"));
    let (mut replay, ..) = supplies();
    let (walk, pickup) = copy.commands().split_at(walked);
    replay.replay(walk).unwrap();
    // Recreate both unrecorded observations by key. The quantity and
    // physical item must still come entirely from the recorded transfer.
    for _ in 0..2 {
        replay.scenario_action("examine_manual").unwrap();
        replay.key('4').unwrap();
        assert_eq!(replay.mode, Mode::Nearby);
        replay.cancel();
    }
    replay.replay(pickup).unwrap();
    assert_same(&copy, &replay, "replay pickup on a neighboring map");
    let mut back = reload(&copy);
    back.key('4').unwrap();
    let w = &back.mission.world;
    assert_eq!(w.player(), edge);
    assert_eq!(w.item_units(id), units - 2);
    assert_eq!(w.instance(id).unwrap().position, Some(edge));
    assert_eq!(
        w.instances()
            .filter(|item| item.position.is_none() && w.item_id(item.kind) == "nail")
            .map(|item| w.item_units(item.id))
            .sum::<u32>(),
        2
    );
}

/// A visible attacker interrupts the first pickup on the survivor's map.
/// Stacking two items over the border must not hide the interruption, take
/// the second item, or charge for another action after a save and replay.
#[test]
fn a_neighbor_stack_stops_after_the_first_interrupted_pickup() {
    let mut game = shelter(42);
    let w = &mut game.mission.world;
    let (edge, _) = w.native_exit(Direction::East).unwrap();
    let ids = [
        w.place_single_by_id(edge, "rag").unwrap(),
        w.place_single_by_id(edge, "rag").unwrap(),
    ];
    walk_to(&mut game, edge);
    game.key('6').unwrap();
    add_visible_attacker(&mut game);
    let mut replay = reload(&game);
    let before = game.mission.world.elapsed_moves();
    let start = game.commands().len();
    let mut table = Table::new(&game);
    table.done(action("pickup_manual"), &mut game);
    table.done(Command::Key { key: '4' }, &mut game);
    assert_eq!(game.mode, Mode::Nearby);
    table.done(action(&format!("pickup/toggle/{}", ids[0])), &mut game);
    table.press(Input::Enter, &mut game);
    stop_picking_up(&mut table, &mut game);
    let w = &game.mission.world;
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(w.instance(ids[0]).unwrap().position, None);
    assert!(w.elapsed_moves() > before);
    let (west, _) = w.neighbor_pickup_view(Direction::West).unwrap();
    assert_eq!(west.instance(ids[1]).unwrap().position, Some(edge));
    replay.replay(&game.commands()[start..]).unwrap();
    assert_same(&game, &replay, "interrupted stack after reload");
    reload(&game);
}

/// What: `w` for a knife across a map border first brings it into the bag. If
/// a zombie disturbs that, BN's question comes, No takes the knife in hand and
/// Yes leaves it in the bag.
/// Why: the knife stayed in the bag with only a reason in the log.
/// How: load the open question, give each answer, and play the record back.
#[test]
fn a_disturbed_wield_across_the_border_asks() {
    let mut game = shelter(42);
    let w = &mut game.mission.world;
    let (edge, _) = w.native_exit(Direction::East).unwrap();
    let knife = w.place_single_by_id(edge, "knife_hunting").unwrap();
    walk_to(&mut game, edge);
    game.key('6').unwrap();
    add_visible_attacker(&mut game);
    let mut replay = reload(&game);
    let start = game.commands().len();
    let mut table = Table::new(&game);
    table.done(action("pickup_manual"), &mut game);
    table.done(Command::Key { key: '4' }, &mut game);
    table.done(action("pickup/key/w"), &mut game);
    let title = |game: &Session, language| {
        let list = crate::view::panels::current(game, language);
        list.expect("a question").title
    };
    assert!(title(&game, Language::En).ends_with(" Stop picking up?"));
    assert!(title(&game, Language::Ko).ends_with(" 줍기(을)를 멈춥니까?"));
    let w = &game.mission.world;
    assert_eq!(w.instance(knife).unwrap().position, None);
    assert_eq!(w.weapon_instance(), None);

    let mut yes = reload(&game);
    let told = yes.history.rows().count();
    Table::new(&yes).press(Input::Char('y'), &mut yes);
    assert_eq!(
        (yes.mode, yes.mission.world.weapon_instance()),
        (Mode::Move, None)
    );
    assert_eq!(yes.history.rows().count(), told, "nothing is left behind");

    let mut no = reload(&game);
    Table::new(&no).press(Input::Char('n'), &mut no);
    assert_eq!(no.mission.world.weapon_instance(), Some(knife));
    replay.replay(&no.commands()[start..]).unwrap();
    assert_same(&no, &replay, "the knife after the question");
}

/// Picking up a local stack must stop after the first item in danger, just
/// like picking it up from across a border. Replay only the paid pickup.
#[test]
fn a_local_stack_stops_after_the_first_interrupted_pickup() {
    let mut game = shelter(42);
    let w = &mut game.mission.world;
    let (edge, _) = w.native_exit(Direction::East).unwrap();
    let first = w.place_single_by_id(edge, "rag").unwrap();
    let second = w.place_single_by_id(edge, "rag").unwrap();
    walk_to(&mut game, edge);
    add_visible_attacker(&mut game);
    let mut replay = reload(&game);
    let start = game.commands().len();
    let mut table = Table::new(&game);
    table.done(action("pickup_manual"), &mut game);
    table.done(Command::Key { key: '5' }, &mut game);
    table.done(action(&format!("pickup/toggle/{first}")), &mut game);
    table.press(Input::Enter, &mut game);
    stop_picking_up(&mut table, &mut game);
    let w = &game.mission.world;
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(w.instance(first).unwrap().position, None);
    assert_eq!(w.instance(second).unwrap().position, Some(edge));
    replay.replay(&game.commands()[start..]).unwrap();
    assert_same(&game, &replay, "interrupted local stack");
    reload(&game);
}

/// Interrupt a partial pickup underfoot before the second selected stack
/// on the previous map. Both original packs must survive a save and replay.
#[test]
fn an_interrupted_split_leaves_the_next_pickup_across_the_edge() {
    let mut game = shelter(42);
    // The lower id puts this pack first in either language.
    let local = give(&mut game, "nail");
    let w = &mut game.mission.world;
    let (edge, _) = w.native_exit(Direction::East).unwrap();
    let far = w.place_single_by_id(edge, "nail").unwrap();
    let units = w.item_units(local);
    assert!(units > 2);
    walk_to(&mut game, edge);
    game.key('6').unwrap();
    game.replay(&format!(
        "{{transfer:{}:f}}",
        transfer::item_row(local).unwrap()
    ))
    .unwrap();
    add_visible_attacker(&mut game);
    let mut replay = reload(&game);
    let start = game.commands().len();
    let mut table = Table::new(&game);
    table.done(action("pickup_all"), &mut game);
    table.done(action("pickup/key/2"), &mut game);
    table.done(action(&format!("pickup/toggle/{local}")), &mut game);
    table.done(action(&format!("pickup/toggle/{far}")), &mut game);
    table.press(Input::Enter, &mut game);
    stop_picking_up(&mut table, &mut game);
    let w = &game.mission.world;
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(w.instance(local).unwrap().position, Some(w.player()));
    assert_eq!(w.item_units(local), units - 2);
    let (west, _) = w.neighbor_pickup_view(Direction::West).unwrap();
    assert_eq!(west.instance(far).unwrap().position, Some(edge));
    assert_eq!(west.item_units(far), units);
    replay.replay(&game.commands()[start..]).unwrap();
    assert_same(
        &game,
        &replay,
        "interrupted split before a neighboring stack",
    );
    reload(&game);
}

/// Compare an ordinary square at the edge from both sides. Examining it
/// should give the same free message without entering the look browser.
#[test]
fn an_ordinary_square_has_the_same_examine_message_across_the_edge() {
    let mut game = shelter(42);
    let (edge, _) = game.mission.world.native_exit(Direction::East).unwrap();
    walk_to(&mut game, edge);
    let mut desk = Table::new(&game);
    let mut check = |game: &mut Session<'static>, key| {
        let before = game.mission.world.elapsed_moves();
        let commands = game.commands().to_owned();
        desk.done(action("examine_manual"), game);
        desk.done(Command::Key { key }, game);
        assert_eq!(game.mode, Mode::Move);
        assert_eq!(game.mission.world.elapsed_moves(), before);
        assert_eq!(game.commands(), commands);
        let Some(crate::controls::Notice::Kept(message)) = &game.notice else {
            panic!("missing examine message");
        };
        [Language::En, Language::Ko].map(|lang| message.text(lang).to_owned())
    };
    let local = check(&mut game, '5');
    assert!(local[0].starts_with("That is a "));
    game.key('6').unwrap();
    assert_eq!(check(&mut game, '4'), local);
    reload(&game);
}

fn sheets(armed: bool, count: usize) -> (Session<'static>, Point, u64, Vec<u64>) {
    let mut game = shelter(42);
    let here = Direction::ALL
        .into_iter()
        .filter_map(|d| game.mission.world.player().neighbor(d))
        .find(|&p| {
            game.mission.world.can_drop_at(p)
                && game.mission.world.map().standing_cost(p).is_some()
                && game.mission.world.items_at(p).is_empty()
        })
        .unwrap();
    let world = &mut game.mission.world;
    let knife = world
        .instances()
        .find(|it| world.item_id(it.kind) == "pockknife" && it.position.is_none())
        .unwrap()
        .id;
    if armed {
        world.wield_starting_item(knife).unwrap();
    }
    let sheets = (0..count)
        .map(|_| world.place_single_by_id(here, "sheet").unwrap())
        .collect();
    assert!(world.manual_pickup());
    (game, here, knife, sheets)
}

/// Tear down the actual east curtain with a knife ready for the sheets.
fn curtain_materials() -> Session<'static> {
    let mut game = shelter_with_rules(42, crate::client::tests::shelter_rules());
    let w = &mut game.mission.world;
    assert!(w.manual_pickup());
    let knife = w
        .instances()
        .find(|it| it.position.is_none() && w.item_id(it.kind) == "pockknife")
        .unwrap()
        .id;
    w.wield_starting_item(knife).unwrap();
    w.tear_down_curtains(w.player().neighbor(Direction::East).unwrap())
        .unwrap();
    game
}

fn mark_sheets(game: &mut Session<'static>, desk: &mut Table) {
    desk.done(action("pickup"), game);
    desk.press(Input::Right, game);
    desk.press(Input::Enter, game);
}

/// A second sheet cannot fit in the shelter survivor's pockets. Keep the
/// first and ask before using any equipment slot for the second.
#[test]
fn pickup_overflow_stops_at_the_first_item_that_does_not_fit() {
    let (mut game, here, knife, ids) = sheets(true, 2);
    let [first, second] = ids[..] else {
        unreachable!()
    };
    let before = game.mission.world.elapsed_moves();
    let mut desk = Table::new(&game);
    mark_sheets(&mut game, &mut desk);
    let world = &game.mission.world;
    assert_eq!(world.instance(first).unwrap().position, None);
    assert_eq!(world.instance(second).unwrap().position, Some(here));
    assert_eq!(world.weapon_instance(), Some(knife));
    assert_eq!(world.elapsed_moves() - before, 100);
    assert_eq!(game.commands(), format!(",{first}."));
    let en = Snapshot::for_web(&game, Default::default(), Language::En);
    let inv = serde_json::to_value(en.inventory.unwrap()).unwrap();
    assert_eq!(
        inv["pickup"]["overflow"],
        "Not enough capacity to stash sheet."
    );
    assert_eq!(en.actions[0].key, Some('W'));
    assert_eq!(en.actions[1].key, Some('w'));
    crate::controls::gear_testing::check_frames(&game, |lang| {
        vec![
            lang.text(
                "보관 공간이 부족합니다.",
                "Not enough capacity to stash sheet.",
            )
            .into(),
            "[W]".into(),
            "[w]".into(),
            "[Esc]".into(),
        ]
    });
    let mut restored = reload(&game);
    desk.press(Input::Enter, &mut restored);
    desk.refused(
        action(&format!("pickup/toggle/{second}")),
        &mut restored,
        crate::client::Refused::NotNow,
    );
    desk.refused(
        action(&format!("pickup/overflow/{first}/{knife}/W")),
        &mut restored,
        crate::client::Refused::NotNow,
    );
    desk.refused(
        action(&format!("pickup/overflow/{second}/0/W")),
        &mut restored,
        crate::client::Refused::NotNow,
    );
    assert_same(&game, &restored, "repeated Enter and stale taps");
    let mut invalid = game.menu.clone();
    invalid.id = Some(first);
    assert!(!invalid.valid_source(&game.mission.world, Mode::Nearby));
    let mut changed = game.menu.clone();
    changed
        .pickup
        .as_mut()
        .unwrap()
        .overflow
        .as_mut()
        .unwrap()
        .held = None;
    assert!(!changed.valid_source(&game.mission.world, Mode::Nearby));
    desk.press(Input::Esc, &mut restored);
    assert_eq!(restored.mode, Mode::Move);
    let world = &restored.mission.world;
    assert_eq!(world.instance(second).unwrap().position, Some(here));
    assert_eq!(world.weapon_instance(), Some(knife));
    assert_eq!(world.elapsed_moves() - before, 100);
}

/// A physical key and the button of the same name must produce identical
/// saves. Replay from the floor to test the command stream as well as restore.
#[test]
fn pickup_overflow_wear_stow_and_drop_are_explicit_and_replayable() {
    let (start, _, knife, ids) = sheets(true, 2);
    let [first, second] = ids[..] else {
        unreachable!()
    };
    let mut desk = Table::new(&start);
    let mut question = reload(&start);
    mark_sheets(&mut question, &mut desk);
    let before = question.mission.world.elapsed_moves();
    let store = question.mission.world.handling_cost(knife).unwrap();
    let wear = question.mission.world.handling_cost(second).unwrap();
    for (keys, extra) in [("W", wear), ("w1", store), ("w2", 0)] {
        let mut typed = reload(&question);
        let mut tapped = reload(&question);
        for key in keys.chars() {
            let snap = Snapshot::for_web(&tapped, Default::default(), Language::Ko);
            let pick = snap
                .actions
                .iter()
                .find(|a| a.key == Some(key))
                .unwrap()
                .pick
                .clone();
            desk.done(pick, &mut tapped);
            desk.press(Input::Char(key), &mut typed);
            assert_same(&typed, &tapped, keys);
            if key == 'w' {
                assert_eq!(typed.mission.world.elapsed_moves(), before);
                assert_eq!(typed.mission.world.weapon_instance(), Some(knife));
                assert_eq!(typed.commands(), question.commands());
                tapped = reload(&tapped);
                let mut cancel = reload(&typed);
                desk.press(Input::Esc, &mut cancel);
                assert_eq!(cancel.mode, Mode::Move);
                assert_eq!(cancel.mission.world.weapon_instance(), Some(knife));
                assert_eq!(cancel.mission.world.elapsed_moves(), before);
                assert!(cancel
                    .mission
                    .world
                    .instance(second)
                    .unwrap()
                    .position
                    .is_some());
            }
        }
        let w = &typed.mission.world;
        assert_eq!(typed.mode, Mode::Move);
        assert_eq!(w.elapsed_moves() - before, u64::from(100 + extra), "{keys}");
        assert!(!w.instance(first).unwrap().equipped);
        assert_eq!(w.instance(first).unwrap().position, None);
        assert_eq!(w.instance(second).unwrap().position, None);
        assert_eq!(
            w.weapon_instance(),
            Some(if keys == "W" { knife } else { second })
        );
        assert_eq!(w.worn_armor_ids().any(|id| id == second), keys == "W");
        assert_eq!(
            w.instance(knife).unwrap().position,
            (keys == "w2").then(|| w.player())
        );
        let kind = w.instance(second).unwrap().kind;
        assert!(w.weapon_stats(kind).is_none());
        assert!(w.wield_check(first).is_some());
        if keys != "W" {
            assert_eq!(w.reach(), 1);
            assert_eq!(w.drop_cost(second, 1), Ok(0));
        }
        reload(&typed);
        let mut replay = reload(&start);
        replay.replay(typed.commands()).unwrap();
        assert_same(&typed, &replay, keys);
    }
    let mut old = reload(&start);
    old.replay(&format!(",{first}.,{second}.")).unwrap();
    assert!(old.mission.world.worn_armor_ids().any(|id| id == second));
    reload(&old);
}

/// What: when the bag has no room for the old weapon, `w` of the pickup list
/// asks where it goes, and the answer brings the new thing into the hands.
/// Why: BN `Character::dispose_item` asks. The plain command would be refused.
/// How: hold a log, take a knife from the floor and from a cart, load the open
/// question, read it in both languages, drop the log and replay the record.
#[test]
fn a_full_bag_asks_about_the_old_weapon() {
    for in_cart in [false, true] {
        let (mut game, here, own, _) = sheets(false, 0);
        let world = &mut game.mission.world;
        let log = world.place_single_by_id(here, "log").unwrap();
        let knife = if in_cart {
            world
                .spawn_vehicle("shopping_cart", here, Direction::East, 0)
                .unwrap();
            game.replay(&format!(
                "{{transfer:{}:v}}",
                transfer::item_row(own).unwrap()
            ))
            .unwrap();
            own
        } else {
            world.place_single_by_id(here, "knife_hunting").unwrap()
        };
        let world = &mut game.mission.world;
        let held = world.apply(crt_core::Action::EquipPickup(
            log,
            crt_core::PickupGear::Hold,
        ));
        assert!(matches!(held, crt_core::Outcome::Wielded(_)), "{held:?}");
        assert_eq!(world.cargo_item(knife).is_some(), in_cart);
        let mut replay = reload(&game);
        let begun = game.commands().len();
        let mut desk = Table::new(&game);
        desk.done(action("pickup_all"), &mut game);
        game.menu.id = Some(knife);
        desk.done(action("pickup/key/w"), &mut game);
        assert_eq!(game.mission.world.weapon_instance(), Some(log));
        assert_eq!(game.commands().len(), begun);
        let mut game = reload(&game);
        for (language, title) in [
            (Language::Ko, "내려놓습니까?"),
            (Language::En, "Stop wielding"),
        ] {
            let snap = Snapshot::for_web(&game, Default::default(), language);
            let inv = serde_json::to_value(snap.inventory.unwrap()).unwrap();
            let asked = inv["pickup"]["overflow"].as_str().unwrap();
            assert!(asked.contains(title), "{asked}");
        }
        Table::new(&game).press(Input::Char('2'), &mut game);
        let world = &game.mission.world;
        assert_eq!(world.weapon_instance(), Some(knife));
        assert_eq!(world.instance(log).unwrap().position, Some(world.player()));
        assert_eq!(&game.commands()[begun..], format!(",{knife}-"));
        replay.replay(&game.commands()[begun..]).unwrap();
        assert_same(&game, &replay, "the knife instead of the log");
    }
}

/// BN asks about an engine that is too heavy and about a bucket with a rag in
/// it, before it looks at the room. What: the texts, the order and the keys of
/// both questions. Why: the engine was only refused, and the bucket lost its
/// contents without a word. How: answer each question in the browser's list,
/// reload at the question, and replay the recorded commands from the start.
#[test]
fn pickup_asks_about_heavy_items_and_filled_buckets() {
    let start = |id: &str| {
        let (mut game, here, knife, _) = sheets(true, 0);
        let world = &mut game.mission.world;
        let item = world.place_single_by_id(here, id).unwrap();
        if id == "bucket" {
            let rag = world.place_single_by_id(here, "rag").unwrap();
            world.nest_test_item(rag, item);
        }
        (reload(&game), knife, item)
    };
    let labels = |game: &Session, language| {
        let snap = Snapshot::for_web(game, Default::default(), language);
        let inv = serde_json::to_value(snap.inventory.unwrap()).unwrap();
        let rows = snap.actions.into_iter();
        let rows = rows.map(|row| (row.key.unwrap(), row.label)).collect();
        (inv["pickup"]["overflow"].as_str().unwrap().to_owned(), rows)
    };
    type Shown = (String, Vec<(char, String)>);
    let texts = |question: &str, rows: &[(char, &str)]| -> Shown {
        let rows = rows.iter().map(|&(key, text)| (key, text.to_owned()));
        (question.to_owned(), rows.collect())
    };

    let (first, _, engine) = start("v12_combustion");
    let mut game = reload(&first);
    let mut desk = Table::new(&game);
    mark_sheets(&mut game, &mut desk);
    assert_eq!(
        labels(&game, Language::En),
        texts(
            "The V12 engine is too heavy!",
            &[('w', "Dispose of pocket knife and wield V12 engine")]
        )
    );
    assert!(labels(&game, Language::Ko)
        .0
        .ends_with("(은)는 너무 무겁다!"));
    let mut game = reload(&game);
    desk.type_keys("w2", &mut game);
    assert_eq!(game.mission.world.weapon_instance(), Some(engine));
    let mut replay = reload(&first);
    replay.replay(game.commands()).unwrap();
    assert_same(&game, &replay, "heavy");

    let (first, _, bucket) = start("bucket");
    let mut game = reload(&first);
    let mut desk = Table::new(&game);
    mark_sheets(&mut game, &mut desk);
    let (question, rows): Shown = labels(&game, Language::En);
    assert_eq!(question, "Can't stash rag (bucket) while it's not empty");
    let keys: Vec<_> = rows.iter().map(|row| row.0).collect();
    let room = game.mission.world.load();
    let fits = room.storage_ml - room.volume_ml >= 5000;
    assert_eq!(keys, if fits { vec!['w', 's'] } else { vec!['w'] });
    assert!(game.commands().is_empty());
    desk.type_keys("w2", &mut game);
    let world = &game.mission.world;
    assert_eq!(world.weapon_instance(), Some(bucket));
    assert_eq!(world.nested(bucket).count(), 1);
    let mut replay = reload(&first);
    replay.replay(game.commands()).unwrap();
    assert_same(&game, &replay, "held bucket");
}

/// The spill answer needs room for the bucket. Give the survivor a backpack,
/// and check the text, the recorded key and the rag that goes into the bag.
#[test]
fn pickup_spills_a_bucket_first() {
    let (mut game, here, _, _) = sheets(false, 0);
    let pack = give(&mut game, "backpack");
    let world = &mut game.mission.world;
    if !world.instance(pack).unwrap().equipped {
        world.apply(crt_core::Action::ToggleInstance(pack));
    }
    let bucket = world.place_single_by_id(here, "bucket").unwrap();
    let rag = world.place_single_by_id(here, "rag").unwrap();
    world.nest_test_item(rag, bucket);
    let first = reload(&game);
    let mut desk = Table::new(&game);
    mark_sheets(&mut game, &mut desk);
    crate::controls::gear_testing::check_frames(&game, |lang| {
        vec![
            lang.text(
                "비어 있지 않으면 보관할 수 없습니다.",
                "Can't stash rag (bucket) while it's not empty",
            )
            .into(),
            "[w]".into(),
            lang.text("(을)를 줍는다.", "[s] Spill rag, then pick up rag (bucket)")
                .into(),
        ]
    });
    let mut game = reload(&game);
    let before = game.mission.world.elapsed_moves();
    desk.press(Input::Char('s'), &mut game);
    let world = &game.mission.world;
    assert_eq!(world.elapsed_moves() - before, 100);
    assert_eq!(world.nested(bucket).count(), 0);
    for id in [bucket, rag] {
        assert_eq!(world.instance(id).unwrap().position, None);
    }
    assert_eq!(game.commands(), format!(",{bucket}_"));
    let mut replay = reload(&first);
    replay.replay(game.commands()).unwrap();
    assert_same(&game, &replay, "spill");
}

/// BN `uilist` shows an impossible answer in grey, and `dispose_item` also
/// offers to wear the weapon or to put it in a worn holster. What: the rows of
/// both questions. Why: CRT hid what it could not do, so nobody saw that a
/// sheath is an answer. How: hold a knife, wear a sheath, press the grey key
/// and then the sheath, and replay the recorded command.
#[test]
fn pickup_offers_a_holster_and_shows_impossible_answers() {
    let (mut game, _, knife, ids) = sheets(true, 2);
    let sheath = give(&mut game, "bootsheath");
    let world = &mut game.mission.world;
    if !world.instance(sheath).unwrap().equipped {
        world.apply(crt_core::Action::ToggleInstance(sheath));
    }
    assert!(world.worn_holsters_for(knife).eq([sheath]));
    let start = reload(&game);
    let mut game = reload(&start);
    let mut desk = Table::new(&game);
    mark_sheets(&mut game, &mut desk);
    let answers = |game: &Session| {
        let snap = Snapshot::for_web(game, Default::default(), Language::En);
        let keys: String = snap.actions.iter().filter_map(|row| row.key).collect();
        let sheet = serde_json::to_value(snap.inventory.unwrap()).unwrap();
        let rows = sheet["pickup"]["answers"].as_array().unwrap().clone();
        let possible = rows.iter().filter(|row| row["enabled"] == true);
        let possible: String = possible.map(|row| row["key"].as_str().unwrap()).collect();
        assert_eq!(keys, possible, "only possible answers can be chosen");
        rows.iter()
            .map(|row| {
                let text = |name: &str| row[name].as_str().unwrap_or("-").to_owned();
                format!("{} {} {}", text("key"), text("label"), text("moves"))
            })
            .collect::<Vec<_>>()
    };
    desk.press(Input::Char('w'), &mut game);
    let mut game = reload(&game);
    let world = &game.mission.world;
    let swap = crt_core::PickupGear::HolsterAndWield(sheath);
    let moves = world.disposal_moves(swap).unwrap();
    let [store, drop, wear, holster] = &answers(&game)[..] else {
        panic!("four answers");
    };
    assert!(store.starts_with("1 Store in inventory 1."), "{store}");
    assert_eq!(drop, "2 Drop item 0.00s (0)");
    assert_eq!(wear, "3 Wear item -");
    assert!(holster.starts_with("4 Store in "), "{holster}");
    assert!(holster.ends_with(&format!("({moves})")), "{holster}");
    crate::controls::gear_testing::check_frames(&game, |lang| {
        vec![
            lang.text("(을)를 내려놓습니까?", "Stop wielding pocket knife?")
                .into(),
            lang.text("[3] 착용하기", "[3] Wear item").into(),
            lang.text("에 넣기", "[4] Store in ").into(),
        ]
    });

    let before = game.mission.world.elapsed_moves();
    desk.press(Input::Char('3'), &mut game);
    assert_eq!(answers(&game).len(), 4, "a grey answer does nothing");
    assert_eq!(game.mission.world.elapsed_moves(), before);
    desk.press(Input::Char('4'), &mut game);
    let world = &game.mission.world;
    assert_eq!(world.weapon_instance(), Some(ids[1]));
    assert!(world.nested(sheath).any(|it| it.id == knife));
    assert_eq!(world.elapsed_moves() - before, u64::from(100 + moves));
    assert!(game.commands().ends_with(&format!(",{}#", ids[1])));
    let mut replay = reload(&start);
    replay.replay(game.commands()).unwrap();
    assert_same(&game, &replay, "holster");
}

/// A sheet in the hands can be worn to make place for the next one. What: the
/// answer 3 and its recorded key. Why: BN has it, CRT had only the bag and the
/// floor. How: hold the second of three sheets, take the third, and replay.
/// Then a fourth sheet shows a grey answer for wearing it.
#[test]
fn pickup_wears_the_held_garment_first() {
    let (start, here, _, ids) = sheets(false, 3);
    let mut game = reload(&start);
    let mut desk = Table::new(&game);
    mark_sheets(&mut game, &mut desk);
    desk.press(Input::Char('w'), &mut game);
    assert_eq!(game.mission.world.weapon_instance(), Some(ids[1]));
    mark_sheets(&mut game, &mut desk);
    let before = game.mission.world.elapsed_moves();
    let swap = crt_core::PickupGear::WearAndWield;
    let moves = game.mission.world.disposal_moves(swap).unwrap();
    desk.type_keys("w3", &mut game);
    let world = &game.mission.world;
    assert_eq!(world.weapon_instance(), Some(ids[2]));
    assert!(world.worn_armor_ids().any(|id| id == ids[1]));
    assert_eq!(world.elapsed_moves() - before, u64::from(100 + moves));
    let mut replay = reload(&start);
    replay.replay(game.commands()).unwrap();
    assert_same(&game, &replay, "worn sheet");

    let mut game = reload(&game);
    let world = &mut game.mission.world;
    let sheet = world.place_single_by_id(here, "sheet").unwrap();
    let wear = world.pickup_equip_preview(sheet, crt_core::PickupGear::Wear);
    mark_sheets(&mut game, &mut desk);
    let rows = Language::En.pickup_answers(&game);
    assert_eq!((rows[0].key, rows[1].key), ('W', 'w'));
    assert_eq!(rows[0].enabled, matches!(wear, crt_core::Outcome::Worn(_)));
}

/// A partial quantity fitting in the bag needs no question. An empty hand
/// can take exactly one extra sheet without silently taking the third.
#[test]
fn pickup_overflow_empty_hands_and_partial_selection_preserve_other_copies() {
    let (mut game, at, _, ids) = sheets(false, 3);
    let [first, second, third] = ids[..] else {
        unreachable!()
    };
    let mut desk = Table::new(&game);
    desk.done(action("pickup"), &mut game);
    desk.done(action("pickup/key/1"), &mut game);
    desk.press(Input::Right, &mut game);
    desk.press(Input::Enter, &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.mission.world.instance(first).unwrap().position, None);
    assert_eq!(game.mission.world.weapon_instance(), None);
    let before = game.mission.world.elapsed_moves();
    mark_sheets(&mut game, &mut desk);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    let mut loaded = reload(&game);
    desk.press(Input::Char('w'), &mut loaded);
    assert_eq!(loaded.mode, Mode::Move);
    let w = &loaded.mission.world;
    assert_eq!(w.weapon_instance(), Some(second));
    assert_eq!(w.instance(third).unwrap().position, Some(at));
    assert_eq!(w.elapsed_moves() - before, 100);
    assert!(w.worn_armor_ids().all(|id| !ids.contains(&id)));
    reload(&loaded);
}

/// The comma command takes one typed id at a time. Selecting a non-leading
/// copy must ask before equipping while a replay runs straight through.
#[test]
fn pickup_overflow_preserves_the_terminal_id_and_old_replay() {
    let (mut game, at, knife, ids) = sheets(true, 3);
    let [first, other, selected] = ids[..] else {
        unreachable!()
    };
    let mut desk = Table::new(&game);
    let mut replay = reload(&game);
    let before = game.mission.world.elapsed_moves();
    desk.type_keys(&format!(",{first}"), &mut game);
    desk.press(Input::Esc, &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    let mut legacy = reload(&game);
    desk.type_keys(&format!(",{first}"), &mut game);
    desk.press(Input::Enter, &mut game);
    legacy.replay(&format!("g{first}.")).unwrap();
    assert_same(&game, &legacy, "legacy single-item g replay");
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.commands(), format!(",{first}."));
    desk.type_keys(&format!(",{selected}"), &mut game);
    desk.press(Input::Enter, &mut game);
    assert_eq!(game.menu.id, Some(selected));
    assert_eq!(
        game.mission.world.instance(selected).unwrap().position,
        Some(at)
    );
    assert_eq!(game.mission.world.weapon_instance(), Some(knife));
    assert_eq!(game.mission.world.elapsed_moves() - before, 100);
    let mut restored = reload(&game);
    desk.press(Input::Char('W'), &mut restored);
    assert!(restored
        .mission
        .world
        .worn_armor_ids()
        .any(|id| id == selected));
    assert_eq!(
        restored.mission.world.instance(other).unwrap().position,
        Some(at)
    );
    replay.replay(restored.commands()).unwrap();
    assert_same(&replay, &restored, "chosen terminal copy");
}

/// The physical g and the browser's pickup action must group the same
/// sheets, mark them with Right and pause before equipping the second.
#[test]
fn terminal_pickup_groups_and_marks_the_same_rows_as_the_browser() {
    let (mut game, _, _, _) = sheets(true, 2);
    let mut web = reload(&game);
    let mut desk = Table::new(&game);
    desk.press(Input::Char('g'), &mut game);
    desk.done(action("pickup"), &mut web);
    assert!(game.menu.pickup.is_some(), "g opened the single-item list");
    assert_same(&game, &web, "open");
    desk.press(Input::Right, &mut game);
    desk.done(action("pickup/key/l"), &mut web);
    assert_same(&game, &web, "mark both sheets");
    crate::controls::gear_testing::check_frames(&game, |lang| {
        vec![
            lang.text("줍기 1/1", "PICK 1/1").into(),
            "> a +".into(),
            "2/2".into(),
            lang.text("Enter 줍기 (2)", "Enter Pick up (2)").into(),
        ]
    });
    let mut cancel = reload(&game);
    desk.press(Input::Left, &mut cancel);
    assert_eq!(cancel.menu.pickup_load(&cancel.mission.world).0, 0);
    desk.press(Input::Esc, &mut cancel);
    assert_eq!(cancel.mode, Mode::Move);
    assert!(cancel.commands().is_empty());
    desk.press(Input::Enter, &mut game);
    desk.done(action("pickup/key/."), &mut web);
    assert_same(&game, &web, "collect the first sheet");
    assert!(game.menu.pickup.as_ref().unwrap().overflow.is_some());
}

/// Tearing down a shelter curtain leaves a four-charge nail pack. Select
/// one sheet, filter it out and take two nails after a save in the number.
#[test]
fn terminal_pickup_keeps_partial_charges_and_hidden_marks_on_resume() {
    let mut game = curtain_materials();
    let before = game.mission.world.elapsed_moves();
    let mut replay = reload(&game);
    let mut desk = Table::new(&game);
    desk.press(Input::Char('g'), &mut game);
    let rows = game.menu.pickup_rows(&game.mission.world);
    assert_eq!(rows.len(), 4);
    let first = rows[0].item.id;
    let nails = rows[2].item.id;
    assert_eq!(rows[0].units, 2);
    assert_eq!(rows[2].units, 4);
    assert_eq!(game.mission.world.item_id(rows[2].item.kind), "nail");
    crate::controls::gear_testing::check_frames(&game, |lang| {
        vec![
            lang.text("줍기 1/4", "PICK 1/4").into(),
            "×2".into(),
            "×4".into(),
            "0.63/6.50 L".into(),
        ]
    });
    desk.type_keys("1l/nail", &mut game);
    assert!(game.editing());
    desk.press(Input::Enter, &mut game);
    desk.type_keys("20", &mut game);
    desk.press(Input::Backspace, &mut game);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert!(game.commands().is_empty());
    let mut loaded = reload(&game);
    crate::controls::gear_testing::check_frames(&loaded, |lang| {
        vec![
            lang.text("수량 2_", "Qty 2_").into(),
            "nail".into(),
            lang.text("Enter 줍기 (1)", "Enter Pick up (1)").into(),
        ]
    });
    desk.press(Input::Right, &mut loaded);
    let (marked, preview) = loaded.menu.pickup_load(&loaded.mission.world);
    assert_eq!(marked, 3);
    crate::controls::gear_testing::check_frames(&loaded, |lang| {
        vec![
            "> a #".into(),
            "2/4".into(),
            lang.text("Enter 줍기 (3)", "Enter Pick up (3)").into(),
        ]
    });
    let mut ready = reload(&loaded);
    desk.press(Input::Enter, &mut ready);
    let w = &ready.mission.world;
    assert_eq!(w.item_units(nails), 2);
    assert_eq!(w.instance(nails).unwrap().position, Some(w.player()));
    assert_eq!(w.instance(first).unwrap().position, None);
    assert_eq!(w.instance(first + 1).unwrap().position, Some(w.player()));
    assert_eq!(w.load(), preview);
    replay.replay(ready.commands()).unwrap();
    assert_same(&ready, &replay, "sheet plus two nails");
}
