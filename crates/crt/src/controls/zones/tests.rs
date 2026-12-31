//! The zone manager through the commands and the data of the clients.
use crt_core::{
    work::{Order, Target, Worker},
    MapSpec, Point, Wave, World,
};
use serde_json::Value;

use super::*;
use crate::{
    checkpoint,
    client::{
        tests::{assert_same, checkout, encode, Table},
        Command, Input, Refused,
    },
    controls::panels::tests::{frames, game, reload, replayed, stocked},
    mission::CampaignRules,
    view::{
        marks::{Mark, Shape},
        panels::{current, ListPanel},
        snapshot::Snapshot,
        zones::SORT,
    },
};

fn open() -> Command {
    Command::Panel { id: ID.into() }
}

fn act(row: u64, action: char) -> Command {
    Command::Choose {
        panel: ID.into(),
        row,
        action,
    }
}

fn list(game: &Session) -> ListPanel {
    current(game, Language::En).unwrap()
}

/// The first two cells and the kind of every zone of the player.
fn zones(game: &Session) -> Vec<String> {
    let rows = list(game).rows;
    let own = rows.iter().filter(|row| row.cells[0] != "+");
    own.map(|row| row.cells[..3].join("|")).collect()
}

fn template(game: &Session, kind: &str) -> u64 {
    game.mission.world.next_loot_zone(kind)
}

fn tints(game: &Session) -> Vec<Mark> {
    let marks = Snapshot::new(game, crate::client::status::Status::default(), Language::Ko)
        .scene
        .marks;
    marks
        .into_iter()
        .filter(|m| m.shape == Shape::Fill)
        .collect()
}

/// Make a zone of 2×3 squares west of the player with the keys.
fn add(table: &mut Table, game: &mut Session<'static>, kind: &str) -> u64 {
    let id = template(game, kind);
    table.done(act(id, '.'), game);
    table.press(Input::Left, game);
    table.press(Input::Enter, game);
    table.press(Input::Left, game);
    table.press(Input::Up, game);
    table.press(Input::Up, game);
    table.press(Input::Enter, game);
    id
}

fn enter(table: &mut Table, game: &mut Session<'static>, text: &str) {
    table.done(Command::Text { text: text.into() }, game);
    table.press(Input::Enter, game);
}

/// Open the list with ')', choose a kind and mark its squares. The campaign is
/// saved and loaded after every key, also between the two corners, and must
/// end as the one that was never saved. The new zone is chosen, and its
/// squares are shown in both languages at both sizes.
#[test]
fn a_zone_is_made_across_a_save() {
    let mut game = game();
    let mut table = Table::new(&game);
    let player = game.mission.world.player();
    table.press(Input::Char(')'), &mut game);
    assert!(zones(&game).is_empty() && tints(&game).is_empty());
    let id = template(&game, "LOOT_FOOD");
    table.done(act(id, '.'), &mut game);
    let mut saved = reload(&game);
    let steps = [
        Input::Left,
        Input::Enter,
        Input::Left,
        Input::Up,
        Input::Up,
        Input::Enter,
    ];
    for key in steps {
        table.press(key, &mut game);
        table.press(key, &mut saved);
        saved = reload(&saved);
        assert_same(&game, &saved, format!("{key:?}"));
        assert_eq!(frames(&game), frames(&saved));
    }
    assert_eq!(zones(&game), ["on|Loot: Food|Loot: Food"]);
    assert_eq!(game.panel().unwrap().row, Some(id));
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    let [a, b] = [(2, 2), (1, 0)].map(|(x, y)| Point {
        x: player.x - x,
        y: player.y - y,
    });
    let record = format!("{{zones:{id}:@{}.{}-{}.{}}}", a.x, a.y, b.x, b.y);
    assert_eq!(game.commands(), record);
    let tints = tints(&game);
    assert_eq!(tints.len(), 6);
    assert!(tints.iter().all(|mark| mark.tone == Tone::Good));
    for (frame, words) in frames(&game).iter().zip([
        ["영역 관리자", "새 영역: 물품: 음식"],
        ["영역 관리자", "새 영역: 물품: 음식"],
        ["Zone manager", "New zone: Loot: Food"],
        ["Zone manager", "New zone: Loot: Food"],
    ]) {
        for word in words {
            assert!(frame.contains(word), "{word}\n{frame}");
        }
    }
    game.cancel();
    assert_same(&game, &replayed(&game), "replayed");
    // The squares are shown only while the list is open.
    assert!(self::tints(&game).is_empty());
}

/// Rename a zone, change its kind, switch it off, move it, put it elsewhere
/// and delete it. Loading and replaying the campaign must give the same.
#[test]
fn a_zone_is_changed_and_deleted() {
    let mut game = game();
    let mut table = Table::new(&game);
    table.done(open(), &mut game);
    let first = add(&mut table, &mut game, "LOOT_FOOD");
    let second = add(&mut table, &mut game, "LOOT_GUNS");
    assert_ne!(first, second);

    table.done(act(first, 'e'), &mut game);
    enter(&mut table, &mut game, "부엌 qpr");
    assert_eq!(zones(&game)[0], "on|부엌 qpr|Loot: Food");
    // A part of a Korean name finds the kind. The first Enter completes it
    // and the second one confirms, so the history has the stored id.
    table.done(act(first, 't'), &mut game);
    table.done(Command::Text { text: "책".into() }, &mut game);
    let found = list(&game);
    assert_eq!(found.rows[0].detail, "Enter: Loot: Books");
    assert_eq!(found.rows[1].cells[2], "LOOT_BOOKS");
    assert!(!found.rows[1].enabled);
    let before = game.commands().to_owned();
    table.press(Input::Enter, &mut game);
    assert_eq!(game.text_field().unwrap().text, "LOOT_BOOKS");
    assert_eq!(game.commands(), before);
    let mut game = reload(&game);
    frames(&game);
    table.press(Input::Enter, &mut game);
    assert_eq!(zones(&game)[0], "on|부엌 qpr|Loot: Books");

    table.done(act(first, 'a'), &mut game);
    assert_eq!(zones(&game)[0], "off|부엌 qpr|Loot: Books");
    assert!(tints(&game).iter().all(|mark| mark.tone == Tone::Muted));
    table.done(act(first, 'd'), &mut game);
    let order = ["on|Loot: Guns|Loot: Guns", "off|부엌 qpr|Loot: Books"];
    assert_eq!(zones(&game), order);
    // It is the last one already. The history must not grow.
    let before = game.commands().to_owned();
    table.done(act(first, 'd'), &mut game);
    assert_eq!(
        (zones(&game), game.commands()),
        (order.map(String::from).to_vec(), &*before)
    );

    // The cursor starts in the corner of the zone.
    let corner = tints(&game)[0].at;
    table.done(act(first, '.'), &mut game);
    assert_eq!(game.map_cursor().unwrap().at, corner);
    table.press(Input::Enter, &mut game);
    table.press(Input::Enter, &mut game);
    assert_eq!(tints(&game).len(), 1);

    table.done(act(second, 'x'), &mut game);
    assert_eq!(zones(&game), [order[1]]);
    table.refused(act(second, 'x'), &mut game, Refused::Gone);
    let loaded = reload(&game);
    assert_same(&game, &loaded, "loaded");
    // Apart from the row that answers the refused command.
    game.refused = None;
    assert_eq!(frames(&game), frames(&loaded));
    table.done(act(first, 'x'), &mut game);
    assert!(zones(&game).is_empty());
    // A removed zone gives its number to no other.
    let third = add(&mut table, &mut game, "LOOT_FOOD");
    assert!(third > second);
    table.done(Command::Back {}, &mut game);
    assert_same(&game, &replayed(&game), "replayed");
}

/// Set the options of all four kinds that have some: a filter, a seed, a
/// construction with its layout, and several categories.
#[test]
fn options_are_typed_and_shown() {
    let mut game = game();
    let mut table = Table::new(&game);
    table.done(open(), &mut game);
    let detail = |game: &Session, id: u64| {
        let rows = list(game).rows;
        rows.into_iter().find(|row| row.id == id).unwrap().detail
    };

    let custom = add(&mut table, &mut game, "LOOT_CUSTOM");
    assert!(detail(&game, custom).contains("every item"));
    table.done(act(custom, 'o'), &mut game);
    enter(&mut table, &mut game, "c:food,-apple");
    assert!(detail(&game, custom).contains("filter: c:food,-apple"));
    assert!(zones(&game)[0].contains("|c:food,-apple|"));

    let bench = add(&mut table, &mut game, "CONSTRUCTION_BLUEPRINT");
    table.done(act(bench, 'o'), &mut game);
    enter(&mut table, &mut game, "build_chair");
    assert!(detail(&game, bench).contains("filled rectangle"));
    table.done(act(bench, 'l'), &mut game);
    assert!(detail(&game, bench).contains("rectangle border"));
    let ZoneOptions::Blueprint { index, mark, .. } = game
        .mission
        .world
        .loot_zone(bench)
        .unwrap()
        .options()
        .clone()
    else {
        panic!("a blueprint");
    };
    assert_eq!((&*index, &*mark), ("constr_chair", "f_chair"));

    let shed = add(&mut table, &mut game, "LOOT_CATEGORIES");
    for (text, count) in [("books", 2), ("LOOT_MAP", 1), ("books", 2), ("books", 0)] {
        table.done(act(shed, 'o'), &mut game);
        enter(&mut table, &mut game, text);
        let zone = game.mission.world.loot_zone(shed).unwrap();
        let ZoneOptions::Categories(kinds) = zone.options() else {
            panic!("categories");
        };
        assert_eq!(kinds.len(), count, "{text} {kinds:?}");
    }

    // There is no seed to choose, but an empty answer is allowed.
    let field = add(&mut table, &mut game, "FARM_PLOT");
    table.done(act(field, 'o'), &mut game);
    table.done(
        Command::Text {
            text: "wheat".into(),
        },
        &mut game,
    );
    table.refused(
        Command::Press { key: Input::Enter },
        &mut game,
        Refused::NotNow,
    );
    table.press(Input::Esc, &mut game);
    table.done(act(field, 'o'), &mut game);
    table.press(Input::Enter, &mut game);
    assert!(detail(&game, field).contains("seed: not set"));

    frames(&game);
    table.refused(act(field, 'l'), &mut game, Refused::NotNow);
    table.done(Command::Back {}, &mut game);
    assert_same(&game, &reload(&game), "loaded");
    assert_same(&game, &replayed(&game), "replayed");
}

/// A row for a new zone has only one action, and its number is used once. A
/// late command with the old number then reaches the zone it made.
#[test]
fn a_kind_cannot_be_edited_before_it_has_squares() {
    let mut game = game();
    let mut table = Table::new(&game);
    table.done(open(), &mut game);
    let kind = template(&game, "LOOT_FOOD");
    let before = encode(&game);
    for key in "etoalxud".chars() {
        table.refused(act(kind, key), &mut game, Refused::NotNow);
    }
    table.refused(act(kind + 1, '.'), &mut game, Refused::Gone);
    assert!(encode(&game) == before);
    let id = add(&mut table, &mut game, "LOOT_FOOD");
    assert_eq!(id, kind);
    table.done(act(id, 'a'), &mut game);
    assert_eq!(zones(&game), ["off|Loot: Food|Loot: Food"]);
}

/// The hint line and F1 offer only what works on the chosen row: a new zone
/// has its squares only, and options and layout need a kind that has them.
/// Move the cursor over both kinds of row and read the offered keys.
#[test]
fn only_working_keys_are_offered() {
    let mut game = game();
    let mut table = Table::new(&game);
    table.done(open(), &mut game);
    let keys = |game: &Session| -> String {
        let actions = list(game).actions.into_iter();
        actions.filter_map(|item| item.key).collect()
    };
    assert_eq!(keys(&game), ".");
    add(&mut table, &mut game, "LOOT_FOOD");
    assert_eq!(keys(&game), ".etaudx");
    add(&mut table, &mut game, "LOOT_CUSTOM");
    assert_eq!(keys(&game), ".etoaudx");
    let bench = add(&mut table, &mut game, "CONSTRUCTION_BLUEPRINT");
    assert_eq!(keys(&game), ".etolaudx");
    let kind = template(&game, "LOOT_GUNS");
    table.done(act(kind, ' '), &mut game);
    assert_eq!(keys(&game), ".");
    // A command for another row than the chosen one still works.
    table.done(act(bench, 'l'), &mut game);
    // A deleted zone leaves no chosen row, so no key is offered until the
    // cursor moves. The keys that move far work from there too.
    table.done(act(bench, 'x'), &mut game);
    assert_eq!(keys(&game), "");
    table.press(Input::Home, &mut game);
    assert_eq!(keys(&game), ".etaudx");
}

/// A filter without a match says so and offers no key of a zone. The ids
/// that the kind field takes are found too, on new and on existing zones.
#[test]
fn the_filter_takes_ids_and_says_when_nothing_matches() {
    let mut game = game();
    let mut table = Table::new(&game);
    table.done(open(), &mut game);
    add(&mut table, &mut game, "LOOT_FOOD");
    table.press(Input::Char('/'), &mut game);
    enter(&mut table, &mut game, "LOOT_FOOD");
    assert_eq!(list(&game).rows.len(), 2);
    assert_eq!(list(&game).empty, None);
    table.press(Input::Char('/'), &mut game);
    enter(&mut table, &mut game, "zzz");
    let found = list(&game);
    assert!(found.rows.is_empty() && found.actions.is_empty() && tints(&game).is_empty());
    for (frame, words) in frames(&game).iter().zip([
        "아무것도 찾지 못했습니다.",
        "아무것도 찾지 못했습니다.",
        "Nothing found.",
        "Nothing found.",
    ]) {
        assert!(
            frame.contains(words) && !frame.contains("Enter "),
            "{frame}"
        );
    }
}

/// The zones of another group come from a BN save. The player must not learn
/// about them: neither the rows nor the marks nor any text names one, and no
/// command reaches it.
#[test]
fn zones_of_other_groups_stay_hidden() {
    let mut game = game();
    let mut table = Table::new(&game);
    table.done(open(), &mut game);
    let id = add(&mut table, &mut game, "LOOT_FOOD");
    table.done(act(id, 'e'), &mut game);
    enter(&mut table, &mut game, "Secret");
    // A later report moves the name into the journal and the web sidebar.
    let own = add(&mut table, &mut game, "LOOT_GUNS");
    let mut file: Value = serde_json::from_slice(&encode(&game)).unwrap();
    let zone = file["game"]["state"]["world"]["loot_zones"]["zones"].get_mut(0);
    zone.unwrap()["faction"] = "free_merchants".into();
    let (data, maps) = checkout();
    let bytes = checkpoint::signed(file).unwrap();
    let mut game = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(game.mission.world.loot_zones().count(), 2);
    assert_eq!(zones(&game), ["on|Loot: Guns|Loot: Guns"]);
    for language in [Language::Ko, Language::En] {
        let shown = serde_json::to_string(&Snapshot::new(
            &game,
            crate::client::status::Status::default(),
            language,
        ))
        .unwrap();
        assert!(!shown.contains("Secret"));
        assert!(shown.contains(language.text("물품: 총기", "Loot: Guns")));
    }
    table.refused(act(id, 'x'), &mut game, Refused::Gone);
    table.done(act(own, 'x'), &mut game);
    assert!(zones(&game).is_empty() && tints(&game).is_empty());
}

/// A campaign that started before this wave has no zone manager: no button,
/// no key, no command. Its save and its frames stay as they were.
#[test]
fn an_earlier_campaign_has_no_zone_manager() {
    let wave = Wave::of_release("0.208.0").unwrap();
    let mut old = stocked(CampaignRules::Wave(wave));
    let mut table = Table::new(&old);
    let before = (encode(&old), frames(&old));
    table.refused(open(), &mut old, Refused::Gone);
    table.refused(Command::Key { key: ')' }, &mut old, Refused::Gone);
    let id = template(&old, "LOOT_FOOD");
    assert!(old.replay(&format!("{{zones:{id}:@5.5-6.6}}")).is_err());
    let offered = |game: &Session| {
        let choices = Language::En.choices(game);
        choices.iter().any(|item| item.pick == open())
    };
    assert!(offered(&game()) && !offered(&old));
    // Apart from the row that answers the refused command.
    old.refused = None;
    assert!((encode(&old), frames(&old)) == before);
    let file: Value = serde_json::from_slice(&before.0).unwrap();
    assert!(file["game"]["state"]["world"].get("loot_zones").is_none());
}

/// A text finds a kind by its id, by its whole name and then by a part of a
/// name in either language, in this order.
#[test]
fn a_text_finds_the_closest_name() {
    let mut game = game();
    let player = game.mission.world.player();
    let world = &mut game.mission.world;
    let id = world.add_loot_zone("LOOT_FOOD", player, player).unwrap();
    let zone = game.mission.world.loot_zone(id).unwrap();
    for (text, first) in [
        ("LOOT_DRINK", "LOOT_DRINK"),
        ("loot: drink", "LOOT_DRINK"),
        ("상하는 음료", "LOOT_PDRINK"),
        ("물품: 음식", "LOOT_FOOD"),
        ("deconstruct", "VEHICLE_DECONSTRUCT"),
    ] {
        let found = matching(choices(&game, zone, KIND), text);
        assert_eq!(found[0].id, first, "{text}");
    }
    assert!(matching(choices(&game, zone, KIND), "없는 이름").is_empty());
}

/// Why: sorting starts from the zone list and must replay. How: an unsorted
/// square with a stick beside a wood zone, then 'g' in both languages.
#[test]
fn the_list_sorts_loot() {
    let mut game = game();
    let mut table = Table::new(&game);
    let player = game.mission.world.player();
    let west = |n| Point {
        x: player.x - n,
        y: player.y,
    };
    table.done(open(), &mut game);
    let unsorted = template(&game, "LOOT_UNSORTED");
    let world = &mut game.mission.world;
    world
        .add_loot_zone("LOOT_UNSORTED", west(1), west(1))
        .unwrap();
    world.add_loot_zone("LOOT_WOOD", west(2), west(2)).unwrap();
    world.place_item_by_id(west(1), "stick", 1).unwrap();
    for language in [Language::Ko, Language::En] {
        let list = current(&game, language).unwrap();
        let found = list.actions.iter().find(|a| a.key == Some(SORT)).unwrap();
        let label = language.text("정리 시작", "Sort loot");
        assert_eq!(found.label, label);
    }
    // The label shows at both sizes in both languages.
    let shown = frames(&game);
    for label in ["정리 시작", "Sort loot"] {
        let label = label.replace(' ', "");
        let with = shown
            .iter()
            .filter(|f| f.replace(' ', "").contains(&label))
            .count();
        assert_eq!(with, shown.len() / 2, "{label}");
    }
    table.done(act(unsorted, SORT), &mut game);
    let world = &game.mission.world;
    let holds = |at| {
        let found = world.items_at(at);
        found
            .iter()
            .any(|&(kind, _)| world.item_id(kind) == "stick")
    };
    assert!(holds(west(2)) && !holds(west(1)));
    assert!(game.mission.world.elapsed_moves() > 0);
}

/// Why: a paused job goes on only on its own floor. How: pause sorting, then
/// cross to another map; the list must not offer to go on there.
#[test]
fn another_floor_offers_no_going_on() {
    let mut game = game();
    Table::new(&game).done(open(), &mut game);
    let world = &mut game.mission.world;
    let player = world.player();
    let west = |n| Point {
        x: player.x - n,
        y: player.y,
    };
    world
        .add_loot_zone("LOOT_UNSORTED", west(1), west(1))
        .unwrap();
    world.add_loot_zone("LOOT_WOOD", west(2), west(2)).unwrap();
    world.place_item_by_id(west(1), "stick", 1).unwrap();
    let order = Order {
        worker: Worker::Survivor,
        target: Target::Here,
        pick: String::new(),
        tool: None,
        answer: Default::default(),
    };
    world.start_work("sort_loot", order, 1).unwrap();
    let offered = |game: &Session| list(game).actions.iter().any(|a| a.key == Some(SORT));
    assert!(offered(&game));
    let spec: MapSpec =
        serde_json::from_value(serde_json::json!({"rows":["....."],"fill_ter":"t_floor"})).unwrap();
    let map = spec.build(game.mission.world.map().catalog()).unwrap();
    let other = World::new(map, Point { x: 0, y: 0 }).unwrap();
    game.mission
        .world
        .enter_zone_at("small", Some(other), Point { x: 1, y: 0 })
        .unwrap();
    assert!(!offered(&game));
}

/// BN only offers actions for enabled zones of the player within ten squares.
/// Try an empty menu, a distant plot, a disabled plot and a foreign one after
/// a checkpoint. None may start work or consume a turn.
#[test]
fn scenario_zone_activities_filter_nearby_zones() {
    let mut game = crate::client::tests::shelter();
    let before = game.mission.world.elapsed_moves();
    let here = game.mission.world.player();
    game.open_panel(ACTIVITIES.id).unwrap();
    assert!(list(&game).rows.is_empty());
    assert!(list(&game).empty.unwrap().contains("no compatible zone"));
    assert!(frames(&game).iter().all(|frame| frame.contains('Y')));
    let world = &mut game.mission.world;
    let distant = Point {
        x: if here.x >= 11 {
            here.x - 11
        } else {
            here.x + 11
        },
        ..here
    };
    let zone = world.add_loot_zone("FARM_PLOT", distant, distant).unwrap();
    assert!(list(&game).rows.is_empty());
    let world = &mut game.mission.world;
    world.place_loot_zone(zone, here, here).unwrap();
    world.enable_loot_zone(zone, false).unwrap();
    assert!(list(&game).rows.is_empty());
    assert!(game.pick(ACTIVITIES.id, u64::from('m'), '.').is_err());
    assert!(game.replay("{zone-activities:109:.}").is_err());
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert!(game.commands().is_empty());
    game.mission.world.enable_loot_zone(zone, true).unwrap();
    game.open_panel(ACTIVITIES.id).unwrap();
    assert_eq!(list(&game).rows.len(), 2);
    let mut saved: Value = serde_json::from_slice(&encode(&game)).unwrap();
    saved["game"]["state"]["world"]["loot_zones"]["zones"][0]["faction"] = "free_merchants".into();
    let (data, maps) = checkout();
    let bytes = checkpoint::signed(saved).unwrap();
    let restored = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert!(list(&restored).rows.is_empty());
    assert!(self::game().open_panel(ACTIVITIES.id).is_err());
}

/// Mark one of each zone at the shelter. The two actions on a corpse or
/// farm plot and the two case-sensitive pairs must match BN's loot menu.
/// Missing resources should explain the refusal without a recorded action.
#[test]
fn scenario_zone_activities_follow_bn_order_and_case() {
    let mut game = crate::client::tests::shelter();
    let world = &mut game.mission.world;
    let at = world.player();
    let before = world.elapsed_moves();
    for kind in [
        "LOOT_UNSORTED",
        "FARM_PLOT",
        "CONSTRUCTION_BLUEPRINT",
        "CHOP_TREES",
        "LOOT_WOOD",
        "VEHICLE_DECONSTRUCT",
        "VEHICLE_REPAIR",
        "LOOT_CORPSE",
        "MINING",
    ] {
        world.add_loot_zone(kind, at, at).unwrap();
    }
    game.open_panel(ACTIVITIES.id).unwrap();
    let rows = list(&game).rows;
    assert_eq!(
        rows.iter().map(|r| r.cells[0].as_str()).collect::<String>(),
        "ofcmCPvVBDM"
    );
    for row in &rows {
        assert_eq!(row.id, u64::from(row.cells[0].as_bytes()[0]));
        assert!(!row.detail.is_empty());
    }
    assert!(!rows[1].enabled && rows[1].detail.contains("fertilizer"));
    assert!(!rows[6].enabled && !rows[7].enabled);
    assert!(game.pick(ACTIVITIES.id, rows[1].id, '.').is_err());
    game.pick(ACTIVITIES.id, rows[1].id, crate::controls::panels::SELECT)
        .unwrap();
    frames(&game);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert!(game.commands().is_empty());
}

/// A real stick on one of the empty squares beside the survivor has a single
/// destination. Keep the original scenario as the checkpoint's rule source.
fn sorting_shelter() -> (Session<'static>, u64, Point) {
    let mut game = crate::client::tests::shelter();
    let world = &mut game.mission.world;
    let here = world.player();
    let empty: Vec<_> = crt_core::Direction::ALL
        .into_iter()
        .filter_map(|dir| here.neighbor(dir))
        .filter(|&p| {
            world.can_drop_at(p)
                && world.items_at(p).is_empty()
                && world.map().standing_cost(p).is_some()
                && world.vehicle_at(p).is_none()
        })
        .take(2)
        .collect();
    let (source, dest) = (empty[0], empty[1]);
    world
        .add_loot_zone("LOOT_UNSORTED", source, source)
        .unwrap();
    world.add_loot_zone("LOOT_WOOD", dest, dest).unwrap();
    let item = world.place_single_by_id(source, "stick").unwrap();
    (game, item, dest)
}

/// O starts sorting on the survivor's behalf, while Y only changes zones.
/// Compare the moved stack and time with the job engine, then replay the
/// recorded action and reject an attempt to sort an already empty source.
#[test]
fn scenario_zone_activities_pay_for_sorting_once() {
    let (mut game, item, dest) = sorting_shelter();
    let mut reference = game.mission.world.clone();
    let order = reference
        .work_offers(Worker::Survivor, &Target::Here)
        .into_iter()
        .find(|offer| offer.job.id == "sort_loot")
        .unwrap()
        .order;
    let report = reference.start_work("sort_loot", order, u32::MAX).unwrap();
    assert!(report.moves > 0);
    game.open_panel(PANEL.id).unwrap();
    assert!(!list(&game)
        .actions
        .iter()
        .any(|item| item.label == "Sort loot"));
    game.pick(PANEL.id, 0, 'g').unwrap();
    assert!(game.commands().is_empty());
    game.open_panel(ACTIVITIES.id).unwrap();
    let row = &list(&game).rows[0];
    assert!(row.enabled);
    assert_eq!(row.cells, ["o", "Sort out my loot"]);
    assert!(game.pick(ACTIVITIES.id, row.id, 'g').is_err());
    game.pick(ACTIVITIES.id, row.id, '.').unwrap();
    assert!(game.panel().is_none());
    assert_eq!(game.commands(), "{zone-activities:111:.}");
    assert_eq!(
        game.mission.world.instance(item).unwrap().position,
        Some(dest)
    );
    assert_eq!(
        game.mission.world.elapsed_moves(),
        reference.elapsed_moves()
    );
    let (mut repeated, _, _) = sorting_shelter();
    repeated.replay(game.commands()).unwrap();
    assert_same(&game, &repeated, "replayed sort");
    game.open_panel(ACTIVITIES.id).unwrap();
    let empty = &list(&game).rows[0];
    assert!(!empty.enabled && empty.detail.contains("nothing to sort"));
    assert!(game.pick(ACTIVITIES.id, row.id, '.').is_err());
    assert_eq!(game.commands(), "{zone-activities:111:.}");
    assert_eq!(
        game.mission.world.elapsed_moves(),
        reference.elapsed_moves()
    );
}

/// Pause after the first move of a carry. Restoring the open O menu must
/// continue that carry, without charging again for the original move.
#[test]
fn scenario_zone_activities_resume_an_interrupted_carry() {
    let (mut game, item, dest) = sorting_shelter();
    let world = &mut game.mission.world;
    let order = world
        .work_offers(Worker::Survivor, &Target::Here)
        .into_iter()
        .find(|offer| offer.job.id == "sort_loot")
        .unwrap()
        .order;
    world.start_work("sort_loot", order, 1).unwrap();
    let mut reference = world.clone();
    reference.continue_work(u32::MAX).unwrap();
    game.open_panel(ACTIVITIES.id).unwrap();
    let mut restored = reload(&game);
    let row = &list(&restored).rows[0];
    assert_eq!(row.cells.last().unwrap(), "Resume");
    restored.pick(ACTIVITIES.id, row.id, '.').unwrap();
    assert_eq!(
        restored.mission.world.elapsed_moves(),
        reference.elapsed_moves()
    );
    assert_eq!(
        restored.mission.world.instance(item).unwrap().position,
        Some(dest)
    );
    assert!(restored.mission.world.current_work().is_none());
}

/// In a BN world Y starts with saved zones, A opens the type picker and
/// Enter edits a saved row. Restore at each prompt so a cancelled name or
/// second corner never leaves a zone or spends a move.
#[test]
fn scenario_zone_manager_adds_and_edits_a_named_area() {
    let mut game = crate::client::tests::shelter();
    let before = game.mission.world.elapsed_moves();
    let mut table = Table::new(&game);
    table.done(open(), &mut game);
    assert!(list(&game).rows.is_empty());
    assert!(list(&game).actions.iter().any(|item| item.key == Some('a')));
    frames(&game);
    table.done(act(0, 'a'), &mut game);
    let id = template(&game, "LOOT_FOOD");
    assert!(list(&game).rows.iter().any(|row| row.id == id));
    table.done(act(id, '.'), &mut game);
    assert!(game.text_field().is_some());
    table.press(Input::Esc, &mut game);
    assert!(game.panel().unwrap().adding_zone());
    table.done(act(id, '.'), &mut game);
    enter(&mut table, &mut game, "cancelled");
    table.press(Input::Enter, &mut game);
    table.press(Input::Esc, &mut game);
    assert!(game.panel().unwrap().zone_view.is_default());
    assert!(game.commands().is_empty());
    table.done(act(id, '.'), &mut game);
    enter(&mut table, &mut game, "주방, food");
    table.press(Input::Enter, &mut game);
    let mut game = reload(&game);
    assert_eq!(game.mission.world.loot_zones().count(), 0);
    table.press(Input::Right, &mut game);
    table.press(Input::Enter, &mut game);
    assert_eq!(zones(&game), ["on|주방, food|Loot: Food"]);
    assert_eq!(tints(&game).len(), 2);
    assert!(game.commands().contains(":create="));
    table.done(act(id, '.'), &mut game);
    let editor = list(&game);
    assert_eq!(editor.rows.len(), 5);
    assert_eq!(editor.rows[0].cells, ["1", "Edit name"]);
    assert!(!editor.rows[2].enabled);
    assert_eq!(editor.rows[4].cells, ["5", "Move position"]);
    let mut game = reload(&game);
    let mut invalid = game.panel().unwrap().clone();
    invalid.pages[0].row = u64::MAX;
    assert!(game.restore_panel(invalid).is_err());
    table.done(act(5, '.'), &mut game);
    assert!(!game.map_cursor().unwrap().area);
    table.press(Input::Down, &mut game);
    table.press(Input::Enter, &mut game);
    let here = game.mission.world.player();
    let rect = game
        .mission
        .world
        .loot_zone_area(game.mission.world.loot_zone(id).unwrap())
        .unwrap();
    assert_eq!(
        rect[0],
        Point {
            x: here.x,
            y: here.y + 1
        }
    );
    assert_eq!(
        rect[1],
        Point {
            x: here.x + 1,
            y: here.y + 1
        }
    );
    table.done(act(id, 'd'), &mut game);
    assert!(!game.mission.world.loot_zone(id).unwrap().enabled());
    assert!(game.pick(ID, id, 'd').is_err());
    table.done(act(id, 'e'), &mut game);
    assert!(game.mission.world.loot_zone(id).unwrap().enabled());
    table.done(act(id, '.'), &mut game);
    table.done(act(2, '.'), &mut game);
    let mut game = reload(&game);
    let books = template(&game, "LOOT_BOOKS");
    assert!(list(&game)
        .rows
        .iter()
        .any(|row| row.id == books && row.cells == ["Loot: Books"]));
    table.done(act(books, '.'), &mut game);
    assert_eq!(
        game.mission.world.loot_zone(id).unwrap().kind(),
        "LOOT_BOOKS"
    );
    assert_eq!(game.mission.world.elapsed_moves(), before);
    game.cancel();
    assert_same(&game, &replayed(&game), "BN zone edits");
}

/// Change the display settings and inspect the selected area on the overmap.
/// Verify the marks, the hidden zone between two reordered rows, and the
/// untouched clock to separate free navigation from the priority change.
#[test]
fn scenario_zone_manager_preserves_hidden_priorities_and_overlays() {
    let mut game = crate::client::tests::shelter();
    let world = &mut game.mission.world;
    let here = world.player();
    let far = Point {
        x: if here.x >= 51 {
            here.x - 51
        } else {
            here.x + 51
        },
        ..here
    };
    let near = world.add_loot_zone("LOOT_FOOD", here, here).unwrap();
    let hidden = world.add_loot_zone("LOOT_BOOKS", far, far).unwrap();
    let other = world.add_loot_zone("LOOT_WOOD", here, here).unwrap();
    let before = world.elapsed_moves();
    let [x, y] = world.atlas_tile(far);
    let target = [x, y, i32::from(world.elevation())];
    game.open_panel(ID).unwrap();
    let ids = |game: &Session| list(game).rows.iter().map(|row| row.id).collect::<Vec<_>>();
    assert_eq!(ids(&game), [near, other]);
    assert_eq!(tints(&game).len(), 1);
    game.pick(ID, 0, 'o').unwrap();
    assert!(tints(&game).is_empty());
    game.pick(ID, 0, 'g').unwrap();
    assert!(list(&game)
        .marks
        .iter()
        .any(|mark| matches!(mark.shape, Shape::Dot { .. })));
    assert!(game.commands().is_empty());
    game.pick(ID, near, 'u').unwrap();
    assert_eq!(ids(&game), [other, near]);
    game.pick(ID, 0, 'f').unwrap();
    let mut game = reload(&game);
    assert_eq!(ids(&game), [other, hidden, near]);
    let commands = game.commands().to_owned();
    game.pick(ID, hidden, 'm').unwrap();
    assert_eq!(game.mode, crate::controls::Mode::Overmap);
    assert_eq!(game.overmap_center(), target);
    assert_eq!(game.commands(), commands);
    assert_eq!(game.mission.world.elapsed_moves(), before);
}
