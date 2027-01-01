use super::*;
use crate::{
    checkpoint,
    client::{
        tests::{assert_same, checkout, encode, shelter, window_shelter, Table},
        Command, Input,
    },
    controls::gear_testing::{check_frames, give, reload},
    view::{Language, View},
};
use crt_core::Action;

fn act(desk: &mut Table, run: &mut Session<'static>, id: &str) {
    desk.done(Command::Action { id: id.into() }, run);
}

fn marks(run: &Session) -> Vec<(u64, u16)> {
    let drop = run.menu.drop.as_ref().expect("multidrop");
    drop.marks.iter().map(|(&id, &n)| (id, n)).collect()
}

fn sheet(run: &Session) -> serde_json::Value {
    let view = View {
        language: Language::En,
        color: false,
    };
    serde_json::to_value(view.inventory_sheet(run).expect("item sheet")).unwrap()
}

/// What: several marked items land underfoot with one Enter.
/// Why: BN's drop key opens a list of marks, and CRT dropped only one item.
/// How: mark one by click and one with the arrow, look at the third column
/// and its load, reload in between, drop, then replay the history.
#[test]
fn marked_items_are_dropped_together() {
    let start = || {
        let mut run = shelter();
        let ids = ["rock", "rag", "2x4"].map(|id| give(&mut run, id));
        (run, ids)
    };
    let (mut run, [rock, rag, plank]) = start();
    let mut desk = Table::new(&run);
    let before = run.commands().to_owned();
    act(&mut desk, &mut run, "drop");
    desk.press(Input::Enter, &mut run);
    assert!(run.notice.is_some(), "Enter without marks explains itself");
    assert_eq!(run.item_action(), Some("drop"));

    act(&mut desk, &mut run, &format!("inventory/drop/{rock}/mark"));
    act(&mut desk, &mut run, &format!("inventory/drop/{rag}/mark"));
    act(&mut desk, &mut run, &format!("inventory/drop/{rag}/mark"));
    run.menu.id = Some(plank);
    desk.press(Input::Right, &mut run);
    assert_eq!(marks(&run), [(rock, 1), (plank, 1)]);
    assert_eq!(run.commands(), before, "marks are free");
    let shown = sheet(&run);
    assert_eq!(shown["title"], "Multidrop");
    assert_eq!(shown["chosen"]["rows"].as_array().unwrap().len(), 2);
    let load = shown["chosen"]["load"]["weight_mg"].as_u64().unwrap();
    assert!(load < run.mission.world.load().weight_mg);

    let mut copy = reload(&run);
    assert_same(&run, &copy, "pending marks");
    desk.press(Input::Enter, &mut copy);
    let here = copy.mission.world.player();
    for id in [rock, plank] {
        let it = copy.mission.world.instance(id).unwrap();
        assert_eq!(it.position, Some(here));
    }
    assert_eq!(copy.mission.world.instance(rag).unwrap().position, None);
    assert_eq!(copy.mission.world.load().weight_mg, load);
    let (mut replayed, _) = start();
    replayed.replay(copy.commands()).unwrap();
    assert_same(&copy, &replayed, "drops in the history");
}

/// What: a number typed first limits the next mark, and Escape forgets it.
/// Why: BN writes "To drop x items, type a number before selecting."
/// How: carry a pack of nine bandages, type 3 and mark, then add one with +,
/// and type a number that Escape takes back without leaving the list.
#[test]
fn a_typed_number_marks_a_part_of_a_stack() {
    let mut run = shelter();
    let count = 9;
    let world = &mut run.mission.world;
    let beside = Direction::ALL
        .into_iter()
        .filter_map(|dir| world.player().neighbor(dir))
        .find(|&at| world.can_drop_at(at))
        .unwrap();
    world.place_item_by_id(beside, "bandages", count).unwrap();
    let count = u16::try_from(count).unwrap();
    let kind = world.map().catalog().item_kind("bandages").unwrap();
    let bandages = world
        .ground_instances_at(beside)
        .find(|it| it.kind == kind)
        .unwrap()
        .id;
    world.apply(Action::Pickup(bandages));
    let bandages = world
        .instances()
        .find(|it| it.kind == kind && it.position.is_none())
        .expect("carried bandages");
    assert_eq!(bandages.count, count);
    let bandages = bandages.id;
    let mut desk = Table::new(&run);
    act(&mut desk, &mut run, "drop");
    desk.press(Input::Char('3'), &mut run);
    act(
        &mut desk,
        &mut run,
        &format!("inventory/drop/{bandages}/mark"),
    );
    assert_eq!(marks(&run), [(bandages, 3)]);
    let name = sheet(&run)["chosen"]["rows"][0]["name"].to_string();
    assert!(name.contains(&format!("3 of {count} ")), "{name}");
    // The browser's Korean is a loaded language, not `Language::Ko`.
    let view = View {
        language: crate::translate::Tongue::bundled_korean(),
        color: false,
    };
    let korean = serde_json::to_value(view.inventory_sheet(&run)).unwrap();
    let name = korean["chosen"]["rows"][0]["name"].to_string();
    assert!(name.contains(&format!("{count}개 중 3개 ")), "{name}");
    desk.press(Input::Char('+'), &mut run);
    assert_eq!(marks(&run), [(bandages, 4)]);
    desk.press(Input::Char('7'), &mut run);
    desk.press(Input::Esc, &mut run);
    assert_eq!(run.item_action(), Some("drop"));
    desk.press(Input::Enter, &mut run);
    let world = &run.mission.world;
    assert_eq!(world.instance(bandages).unwrap().count, count - 4);
    let loose: u16 = world
        .ground_instances_at(world.player())
        .filter(|it| it.kind == world.instance(bandages).unwrap().kind)
        .map(|it| it.count)
        .sum();
    assert_eq!(loose, 4);
}

/// What: the comma marks the bag but neither favourites nor clothing, and a
/// filter hides marks without losing them.
/// Why: BN's DROP_NON_FAVORITE empties the bag without touching the rest.
/// How: mark a favourite, press the comma twice, then filter and drop.
#[test]
fn the_comma_spares_favorites_and_clothing() {
    let mut run = shelter();
    let [rock, rag] = ["rock", "rag"].map(|id| give(&mut run, id));
    run.mission.world.set_item_favorite(rag, true).unwrap();
    let mut desk = Table::new(&run);
    act(&mut desk, &mut run, "drop");
    run.menu.id = Some(rock);
    desk.press(Input::Char(','), &mut run);
    let chosen = marks(&run);
    assert!(chosen.iter().any(|&(id, _)| id == rock));
    let world = &run.mission.world;
    assert!(chosen
        .iter()
        .all(|&(id, _)| id != rag && !world.instance(id).unwrap().equipped));
    desk.press(Input::Char(','), &mut run);
    assert!(marks(&run).is_empty());
    act(&mut desk, &mut run, &format!("inventory/drop/{rock}/mark"));
    desk.press(Input::Char('/'), &mut run);
    for ch in "rag".chars() {
        desk.press(Input::Char(ch), &mut run);
    }
    desk.press(Input::Enter, &mut run);
    assert_eq!(marks(&run), [(rock, 1)]);
    desk.press(Input::Enter, &mut run);
    assert!(run.mission.world.instance(rock).unwrap().position.is_some());
}

/// What: `D` asks for the square first and drops every mark there.
/// Why: BN's drop_in_direction chooses the square before the items.
/// How: open the prompt, answer with a free side, mark two items, reload,
/// drop them, and compare with a replay of the history.
#[test]
fn a_direction_comes_before_the_list_of_an_adjacent_drop() {
    let start = || {
        let mut run = shelter();
        let ids = ["rock", "rag"].map(|id| give(&mut run, id));
        (run, ids)
    };
    let (mut run, ids) = start();
    let mut desk = Table::new(&run);
    act(&mut desk, &mut run, "drop_adj");
    assert!(run.choosing_adjacent());
    let world = &run.mission.world;
    let (key, at) = [
        (Input::Right, Direction::East),
        (Input::Left, Direction::West),
        (Input::Down, Direction::South),
        (Input::Up, Direction::North),
    ]
    .into_iter()
    .find_map(|(key, direction)| {
        let at = world.player().neighbor(direction)?;
        world.can_drop_at(at).then_some((key, at))
    })
    .expect("free square next to shelter start");
    desk.press(key, &mut run);
    assert_eq!(run.item_action(), Some("drop_adj"));
    for id in ids {
        act(
            &mut desk,
            &mut run,
            &format!("inventory/drop_adj/{id}/mark"),
        );
    }
    let mut copy = reload(&run);
    assert_same(&run, &copy, "marks for a neighboring square");
    let mut elsewhere = copy.menu.clone();
    elsewhere.selector = Some(selector::Selector::Drop);
    assert!(!elsewhere.valid(copy.mode), "the direction belongs to D");
    desk.press(Input::Enter, &mut copy);
    for id in ids {
        assert_eq!(copy.mission.world.instance(id).unwrap().position, Some(at));
    }
    let (mut replayed, _) = start();
    replayed.replay(copy.commands()).unwrap();
    assert_same(&copy, &replayed, "adjacent drops in the history");
}

/// Dropping one of two curtain nails must leave one in the bag. A pack has
/// one physical id even with several nails. Pick up two, mark one with each
/// confirmation key and count both sides after the drop and a replay.
#[test]
fn dropping_one_curtain_nail_keeps_the_other() {
    for key in [Input::Right, Input::Enter] {
        let mut run = window_shelter();
        let mut desk = Table::new(&run);
        act(&mut desk, &mut run, "examine_manual");
        desk.press(Input::Right, &mut run);
        desk.press(Input::Char('t'), &mut run);
        let world = &run.mission.world;
        let here = world.player();
        let nail = world.map().catalog().item_kind("nail").unwrap();
        let floor = world
            .ground_instances_at(here)
            .find(|it| it.kind == nail)
            .unwrap()
            .id;
        assert_eq!(world.loose_rounds(floor), Some(4));
        act(&mut desk, &mut run, "pickup");
        act(&mut desk, &mut run, "pickup/key/2");
        act(&mut desk, &mut run, &format!("pickup/toggle/{floor}"));
        desk.press(Input::Enter, &mut run);
        let world = &run.mission.world;
        let held = world
            .instances()
            .find(|it| it.position.is_none() && it.kind == nail)
            .unwrap()
            .id;
        assert_eq!(world.loose_rounds(held), Some(2));
        assert_eq!(world.loose_rounds(floor), Some(2));
        let before = world.elapsed_moves();
        act(&mut desk, &mut run, "drop");
        desk.type_keys("/nail", &mut run);
        desk.press(Input::Enter, &mut run);
        desk.press(Input::Char('1'), &mut run);
        desk.press(key, &mut run);
        desk.press(Input::Char('t'), &mut run);
        check_frames(&run, |_| vec![format!("#{held}   1/2")]);
        let shown = sheet(&run);
        let mut copy = reload(&run);
        assert_same(&copy, &run, "pending nail");
        desk.press(Input::Enter, &mut copy);
        let world = &copy.mission.world;
        assert_eq!(world.instance(held).unwrap().position, None);
        assert_eq!(world.loose_rounds(held), Some(1));
        assert_eq!(world.loose_rounds(floor), Some(3), "one pickup row");
        let ground: u32 = world
            .ground_instances_at(here)
            .filter(|it| it.kind == nail)
            .map(|it| u32::from(world.loose_rounds(it.id).unwrap()))
            .sum();
        assert_eq!(ground, 3);
        assert_eq!(world.elapsed_moves() - before, 100);
        assert_eq!(shown["rows"][0]["selection"]["units"], 2);
        assert_eq!(shown["rows"][0]["selection"]["marked"], 1);
        assert_eq!(shown["chosen"]["rows"][0]["name"], "1 of 2 nail");
        assert_eq!(shown["chosen"]["load"]["weight_mg"], world.load().weight_mg);
        assert_eq!(shown["chosen"]["load"]["volume_ml"], world.load().volume_ml);
        assert_same(&copy, &reload(&copy), "one nail dropped");
        let mut replay = window_shelter();
        replay.replay(copy.commands()).unwrap();
        assert_same(&copy, &replay, "one nail replayed");
    }
}

/// Equal ammunition packs share a line. Drop across the boundary between
/// packs to a neighboring square, reload the marks and replay both drops to
/// check that the remainder stays in the right pack.
#[test]
fn a_neighbor_can_receive_one_pack_and_part_of_another() {
    let start = || {
        let mut run = shelter();
        let ids = [0; 2].map(|_| give(&mut run, "9mm"));
        (run, ids)
    };
    let (mut run, [first, second]) = start();
    let world = &run.mission.world;
    let here = world.player();
    let (dir, at) = Direction::ALL
        .into_iter()
        .find_map(|dir| {
            let at = here.neighbor(dir)?;
            world.can_drop_at(at).then_some((dir, at))
        })
        .unwrap();
    let kind = world.instance(first).unwrap().kind;
    let mut desk = Table::new(&run);
    act(&mut desk, &mut run, "drop_adj");
    desk.press(Input::Char(step_key(dir)), &mut run);
    desk.type_keys("62", &mut run);
    act(
        &mut desk,
        &mut run,
        &format!("inventory/drop_adj/{first}/mark"),
    );
    desk.press(Input::Char('+'), &mut run);
    assert_eq!(marks(&run), [(first, 50), (second, 13)]);
    let load = run
        .menu
        .drop
        .as_ref()
        .unwrap()
        .plan(&run.mission.world)
        .load;
    let mut copy = reload(&run);
    assert_same(&run, &copy, "a full pack and thirteen rounds");
    desk.press(Input::Esc, &mut run);
    assert_eq!(run.mission.world.loose_rounds(second), Some(50));
    assert_eq!(run.mission.world.elapsed_moves(), 0);
    desk.press(Input::Enter, &mut copy);
    let world = &copy.mission.world;
    assert_eq!(world.instance(second).unwrap().position, None);
    assert_eq!(world.loose_rounds(second), Some(37));
    let rounds: u32 = world
        .ground_instances_at(at)
        .filter(|it| it.kind == kind)
        .map(|it| world.item_units(it.id))
        .sum();
    assert_eq!(rounds, 63);
    assert_eq!(world.load(), load);
    assert_same(&copy, &reload(&copy), "two packs dropped");
    let (mut replay, _) = start();
    replay.replay(copy.commands()).unwrap();
    assert_same(&copy, &replay, "replaying the adjacent split");
}

/// The old drop history counts physical packs. Replay a single pack of
/// pebbles to make sure that old saves still put all ten on the floor.
#[test]
fn an_older_drop_of_one_pack_still_drops_all_its_charges() {
    let mut run = shelter();
    let id = give(&mut run, "pebble");
    run.replay(&format!(";{id}*1.")).unwrap();
    let world = &run.mission.world;
    assert_eq!(world.instance(id).unwrap().position, Some(world.player()));
    assert_eq!(world.loose_rounds(id), Some(10));
    assert_same(&run, &reload(&run), "old pebble pack drop");
}

/// A conjured pack cannot be divided because it must expire as one item.
/// Mark a full pack with and without a typed one. Both must move all rounds
/// under the same id without stripping the timer.
#[test]
fn an_indivisible_pack_counts_as_one_drop() {
    for typed in [true, false] {
        let mut run = shelter();
        let id = give(&mut run, "9mm");
        let world = &mut run.mission.world;
        world
            .update_item_state(id, |s| s.conjured = Some(100))
            .unwrap();
        assert_eq!(world.pack_charges(id), Some(50));
        let mut desk = Table::new(&run);
        act(&mut desk, &mut run, "drop");
        if typed {
            desk.press(Input::Char('1'), &mut run);
        }
        act(&mut desk, &mut run, &format!("inventory/drop/{id}/mark"));
        assert_eq!(marks(&run), [(id, 1)]);
        assert_eq!(run.line_of(id).unwrap().drop_units(&run.mission.world), 1);
        desk.press(Input::Enter, &mut run);
        let world = &run.mission.world;
        assert_eq!(world.instance(id).unwrap().position, Some(world.player()));
        assert_eq!(world.loose_rounds(id), Some(50));
        assert!(world.conjured_seconds(id).is_some());
    }
}

/// a1e60dc856 saved this open list after Right marked both curtain nails.
/// Its one physical pack and a new mark of one nail must stay distinct
/// through two saves, confirmation and replay from the same shelter. The
/// curtain line in the loaded log keeps the words of the release that wrote
/// it, so the last comparison leaves out the texts of the log. The marks,
/// ids, clock and everything else in the save must be equal.
#[test]
fn an_old_pending_pack_and_one_new_charge_resume_differently() {
    let original = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/checkpoint/fixtures/drop-210.json"
    ));
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let (mut data, maps) = crt_core::Catalog::load_with_start_maps(&root).unwrap();
    data.enable_implant_rules();
    let load = |bytes: &[u8]| checkpoint::decode_with_maps(bytes, &data, &maps).unwrap();
    for n in [2, 1] {
        let mut run = load(original);
        assert_eq!(marks(&run), [(256, 2)]);
        if n == 1 {
            run.key('1').unwrap();
            run.key('l').unwrap();
        }
        for _ in 0..2 {
            let copy = load(&encode(&run));
            assert_same(&run, &copy, "repeat a pending drop");
            assert_eq!(marks(&copy), [(256, n)]);
            run = copy;
        }
        run.key('.').unwrap();
        let world = &run.mission.world;
        assert_eq!(world.elapsed_moves(), 1200);
        assert_eq!(world.loose_rounds(256), Some(n));
        assert_eq!(world.loose_rounds(251), Some(4 - n));
        assert_eq!(
            world.instance(256).unwrap().position,
            (n == 2).then_some(world.player())
        );
        let tail = if n == 2 { ";256*1." } else { ";256*1p." };
        assert!(run.commands().ends_with(tail));
        let mut replay = Session::new(run.initial.clone());
        replay.replay(run.commands()).unwrap();
        assert_eq!(run.commands(), replay.commands(), "{tail}");
        let quiet = |game: &Session| {
            let mut save: serde_json::Value = serde_json::from_slice(&encode(game)).unwrap();
            let log = &mut save["game"]["state"]["messages"]["entries"];
            for line in log.as_array_mut().unwrap() {
                for language in ["ko", "en"] {
                    let text = line["message"].get_mut(language);
                    *text.expect("text of the log") = serde_json::Value::Null;
                }
            }
            save["checksum"] = serde_json::Value::Null;
            save
        };
        assert_eq!(quiet(&run), quiet(&replay), "{tail}");
    }
}

/// A legacy mark cannot name more physical copies than the survivor has.
/// Try two packs on a single id and too many rounds in a current save.
#[test]
fn invalid_pending_counts_are_rejected_in_both_formats() {
    let (data, maps) = checkout();
    let mut run = shelter();
    let id = give(&mut run, "9mm");
    run.begin_item_action("drop").unwrap();
    run.menu.drop.as_mut().unwrap().marks.insert(id, 51);
    let check = |run: &Session| {
        let err = checkpoint::decode_with_maps(&encode(run), data, maps)
            .err()
            .expect("invalid marks");
        assert_eq!(err.to_string(), "invalid saved item selection");
    };
    check(&run);
    run.menu.drop = Some(
        serde_json::from_value(serde_json::json!({"marks": { (id.to_string()): 2 }})).unwrap(),
    );
    check(&run);
}

/// What: nails and thread have a bare number, and cartridges keep "rd". Why:
/// all are ammunition in BN's data, but the first two are materials there. How:
/// give one pack of each and read the amounts in the browser and the terminal.
#[test]
fn only_cartridges_are_counted_in_rounds() {
    let mut run = shelter();
    let ids = ["nail", "thread", "9mm"].map(|name| give(&mut run, name));
    let mut desk = Table::new(&run);
    act(&mut desk, &mut run, "inventory");
    let shown = sheet(&run);
    let rows = shown["rows"].as_array().unwrap();
    let amounts = ids.map(|id| {
        let id = id.to_string();
        let row = rows.iter().find(|row| row["id"] == id);
        row.expect("a row")["quantity"].clone()
    });
    assert_eq!(amounts, ["100", "50", "50 rd"]);
    desk.type_keys("/nail", &mut run);
    desk.press(Input::Enter, &mut run);
    check_frames(&run, |_| vec!["×100".into()]);
}

/// The lines of the log in both languages with their counts, newest first.
fn log(run: &Session) -> Vec<(u32, [String; 2])> {
    let lines = run.visible_messages().map(|(_, entry)| {
        let text = |language| entry.message.text(language).to_owned();
        (entry.count, [Language::En, Language::Ko].map(text))
    });
    lines.collect()
}

/// What: items that leave the hands in one turn give one line in the log.
/// Why: BN `drop_on_map` says "several items", or the plural for one type,
/// about all items of a turn. A wielded item costs no moves there, so the next
/// one goes with it. CRT wrote a line for each of them.
/// How: drop a wielded hammer with another one, then the hammer with a rag,
/// and then two rocks, which take a turn each and stay single. A replay gives
/// the same log, and a history without the stars, as older versions wrote it,
/// still has all its lines.
#[test]
fn items_dropped_in_one_turn_share_a_line() {
    let start = || {
        let mut run = window_shelter();
        let ids = ["hammer", "hammer", "rag", "rock", "rock"].map(|id| give(&mut run, id));
        run.mission.world.apply(Action::ToggleInstance(ids[0]));
        assert_eq!(run.mission.world.weapon_instance(), Some(ids[0]));
        (run, ids)
    };
    let drop_marked = |run: &mut Session<'static>, ids: &[u64]| {
        let mut desk = Table::new(run);
        act(&mut desk, run, "drop");
        for &id in ids {
            run.menu.drop.as_mut().unwrap().marks.insert(id, 1);
            assert!(carried(run, id), "{id}");
        }
        desk.press(Input::Enter, run);
        for &id in ids {
            assert!(!carried(run, id), "{id}");
        }
    };
    let (mut run, [first, second, rag, rock, other]) = start();
    drop_marked(&mut run, &[first, second]);
    let hammers = log(&run);
    let [(1, [en, ko])] = hammers.as_slice() else {
        panic!("{hammers:?}");
    };
    assert_eq!(en, "You drop your hammers on the wooden floor.");
    assert!(ko.starts_with("망치(을)를 "), "{ko}");
    let (mut replayed, _) = start();
    replayed.replay(run.commands()).unwrap();
    assert_same(&run, &replayed, "hammers dropped together");

    let (mut run, _) = start();
    drop_marked(&mut run, &[first, rag]);
    let several = log(&run);
    let [(1, [en, ko])] = several.as_slice() else {
        panic!("{several:?}");
    };
    assert_eq!(en, "You drop several items on the wooden floor.");
    assert!(ko.ends_with("에 몇 가지 물품을 버렸습니다."), "{ko}");
    assert_same(&run, &reload(&run), "a line for several items");
    drop_marked(&mut run, &[rock, other]);
    let lines = log(&run);
    let rocks = "You drop your rock on the wooden floor.";
    assert_eq!((lines[0].0, lines[0].1[0].as_str()), (2, rocks));
    assert_eq!(lines[1..], several);
    let (mut replayed, _) = start();
    replayed.replay(run.commands()).unwrap();
    assert_same(&run, &replayed, "several items dropped together");

    let old = run.commands().replace("*;", ";");
    assert_ne!(old, run.commands());
    let (mut replayed, _) = start();
    replayed.replay(&old).unwrap();
    let lines: Vec<_> = log(&replayed).into_iter().map(|(_, [en, _])| en).collect();
    let line = |name| format!("You drop your {name} on the wooden floor.");
    assert_eq!(lines, ["rock", "rag", "hammer"].map(line));
}

fn carried(run: &Session, id: u64) -> bool {
    let it = run.mission.world.instance(id).unwrap();
    it.position.is_none()
}
