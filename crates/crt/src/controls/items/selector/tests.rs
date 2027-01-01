use super::*;
use crate::{
    client::{
        tests::{assert_same, shelter, Table},
        Command, Input,
    },
    controls::gear_testing::{check_frames, game, give, give_unique, reload},
    mission::CampaignRules,
};
use crt_core::Direction;

fn select(table: &mut Table, run: &mut Session<'static>, action: &str, id: u64) {
    if run.mission.scenario_world() {
        table.done(Command::Action { id: action.into() }, run);
    } else {
        run.begin_item_action(action).unwrap();
    }
    assert!(run.line_of(id).is_ok(), "{action} #{id}");
    select_id(table, run, id);
    assert_eq!(run.menu.id, Some(id));
}

fn inspect(table: &mut Table, run: &mut Session<'static>, id: u64) {
    select(table, run, "inventory", id);
    table.press(Input::Enter, run);
    assert_eq!(run.item_action(), Some("inventory_item"));
}

/// Use the scenario command and real Enter/Back events. Opening the actions,
/// movement or restoring the menu must never drop the highlighted item.
#[test]
fn scenario_inventory_examines_before_acting() {
    let mut run = shelter();
    let mut desk = Table::new(&run);
    let before = run.mission.world.elapsed_moves();
    desk.done(
        Command::Action {
            id: "inventory".into(),
        },
        &mut run,
    );
    assert_eq!(run.item_action(), Some("inventory"));
    let first = run.menu.rows(&run.mission.world, run.mode)[0];
    check_frames(&run, |lang| vec![lang.text("조사", "Examine").into()]);
    desk.press(Input::Enter, &mut run);
    assert_eq!(run.item_action(), Some("inventory_item"));
    assert_eq!(run.menu.id, Some(first.id));
    check_frames(&run, |lang| {
        vec![lang.text("물품 행동", "Item actions").into()]
    });
    desk.press(Input::Left, &mut run);
    assert_eq!(run.item_action(), Some("inventory"));
    desk.press(Input::Right, &mut run);
    desk.press(Input::Down, &mut run);
    assert_eq!(run.menu.detail_cursor(), Some(1));
    let mut copy = reload(&run);
    assert_same(&run, &copy, "item action cursor");
    let mut invalid = copy.menu.clone();
    invalid.selector = Some(Selector::InventoryItem { cursor: usize::MAX });
    assert!(!invalid.valid_source(&copy.mission.world, copy.mode));
    invalid.id = None;
    assert!(!invalid.valid(copy.mode));
    desk.press(Input::Esc, &mut copy);
    assert_eq!(copy.item_action(), Some("inventory"));
    assert_eq!(copy.menu.id, Some(first.id));
    desk.press(Input::Esc, &mut copy);
    assert_eq!(copy.mode, Mode::Move);
    assert_eq!(copy.mission.world.instance(first.id), Some(first));
    assert_eq!(copy.mission.world.elapsed_moves(), before);
    assert_eq!(copy.commands(), "");
}

/// The wear, take-off, wield and throw lists are based on the actual gear
/// change. Verify each direction, then compare its transcript with a replay.
#[test]
fn item_filters_and_case_preserve_physical_equipment() {
    let start = || game(CampaignRules::default(), &["bholster", "glock_19"]);
    let (mut run, ids) = start();
    let (holster, gun) = (ids[0], ids[1]);
    let mut desk = Table::new(&run);
    select(&mut desk, &mut run, "wear", holster);
    assert!(!run
        .menu
        .rows(&run.mission.world, run.mode)
        .iter()
        .any(|it| it.id == gun));
    desk.press(Input::Enter, &mut run);
    assert!(run.mission.world.instance(holster).unwrap().equipped);
    select(&mut desk, &mut run, "take_off", holster);
    desk.press(Input::Enter, &mut run);
    assert!(!run.mission.world.instance(holster).unwrap().equipped);
    inspect(&mut desk, &mut run, holster);
    desk.press(Input::Char('W'), &mut run);
    assert!(run.mission.world.instance(holster).unwrap().equipped);
    inspect(&mut desk, &mut run, holster);
    desk.press(Input::Char('T'), &mut run);
    assert!(!run.mission.world.instance(holster).unwrap().equipped);
    select(&mut desk, &mut run, "wield", gun);
    desk.press(Input::Enter, &mut run);
    assert_eq!(run.mission.world.weapon_instance(), Some(gun));
    inspect(&mut desk, &mut run, gun);
    desk.press(Input::Char('w'), &mut run);
    assert_eq!(run.mission.world.weapon_instance(), None);
    select(&mut desk, &mut run, "throw", gun);
    desk.press(Input::Enter, &mut run);
    assert_eq!(run.aim.unwrap().thrown, Some(gun));
    desk.press(Input::Esc, &mut run);
    let (mut replayed, _) = start();
    replayed.replay(run.commands()).unwrap();
    assert_same(&run, &replayed, "equipment history");
}

/// Stripping the six shelter garments leaves a loaded messenger bag. The
/// take-off list must still offer it and let us review or cancel the drop.
#[test]
fn full_messenger_bag_stays_in_the_take_off_list() {
    let start = || {
        let mut mission = crate::client::tests::shelter_of(116).mission;
        mission.world.set_manual_pickup(true);
        Session::new(mission)
    };
    let mut run = start();
    let mut desk = Table::new(&run);
    let world = &run.mission.world;
    let mut garments: Vec<_> = world.worn_armor_ids().collect();
    garments.sort_unstable();
    let bag = garments
        .iter()
        .position(|&id| world.item_id(world.instance(id).unwrap().kind) == "mbag")
        .unwrap();
    let bag = garments.remove(bag);
    assert_eq!(garments.len(), 6);
    for id in garments {
        select(&mut desk, &mut run, "take_off", id);
        desk.press(Input::Enter, &mut run);
    }
    let world = &run.mission.world;
    assert_eq!(world.worn_armor_ids().collect::<Vec<_>>(), [bag]);
    let it = world.instance(bag).unwrap();
    assert_eq!(world.item_id(it.kind), "mbag");
    assert_eq!(world.dress_change(bag), Outcome::NoStorage);
    assert_eq!(world.drop_cost(bag, 1), Err(Outcome::NoStorage));
    let before = run.commands().to_owned();
    let elapsed = world.elapsed_moves();
    let load = world.load();
    select(&mut desk, &mut run, "take_off", bag);
    desk.press(Input::Enter, &mut run);
    assert!(run.menu.confirm_meal);
    check_frames(&run, |lang| {
        vec![
            lang.text("함께 내려놓을 물품", "Review other items to drop?")
                .into(),
            lang.text("[아니오]", "[No]").into(),
        ]
    });
    for lang in [Language::En, Tongue::bundled_korean()] {
        let view = View {
            language: lang,
            color: false,
        };
        let prompt = view.meal_question(&run).unwrap();
        assert_eq!(prompt.chosen, Some(1));
        assert!(prompt
            .title
            .contains(lang.item_name_of(&run.mission.world, it.kind)));
        assert!(prompt
            .detail
            .contains(lang.text("공간이 부족", "can't hold everything")));
    }
    assert_same(&run, &reload(&run), "take-off question");
    desk.press(Input::Enter, &mut run);
    assert!(!run.menu.confirm_meal);
    assert_eq!(run.item_action(), Some("take_off"));
    assert_eq!(run.menu.id, Some(bag));
    desk.press(Input::Enter, &mut run);
    desk.done(Command::Answer { yes: true }, &mut run);
    assert_eq!(run.item_action(), Some("drop"));
    let plan = run.menu.drop.as_ref().unwrap().plan(&run.mission.world);
    assert!(plan.bags.contains_key(&bag));
    assert!(plan.drops.iter().any(|entry| entry.automatic));
    check_frames(&run, |lang| {
        vec![lang
            .text("\\ 함께 내려놓을 물품", "\\ Also dropped with the bag")
            .into()]
    });
    let mut copy = reload(&run);
    desk.press(Input::Esc, &mut run);
    assert_eq!(run.mission.world.instance(bag), Some(it));
    assert_eq!(run.mission.world.load(), load);
    assert_eq!(run.mission.world.elapsed_moves(), elapsed);
    assert_eq!(run.commands(), before);
    inspect(&mut desk, &mut run, bag);
    desk.press(Input::Char('d'), &mut run);
    assert_same(&run, &copy, "drop from item details");
    desk.press(Input::Enter, &mut copy);
    let world = &copy.mission.world;
    for item in plan.drops {
        assert_eq!(
            world.instance(item.id).unwrap().position,
            Some(world.player())
        );
    }
    assert!(world.worn_armor_ids().next().is_none());
    let mut replayed = start();
    replayed.replay(copy.commands()).unwrap();
    assert_same(&copy, &replayed, "take off a loaded bag");
}

/// R in the examine menu reads the selected book. Lowercase r reloads
/// the wielded gun. Neither one should reach the global restart command.
#[test]
fn read_and_reload_are_different_item_shortcuts() {
    let (mut run, ids) = game(CampaignRules::default(), &["mossberg_500", "shot_00"]);
    let mut desk = Table::new(&run);
    select(&mut desk, &mut run, "wield", ids[0]);
    desk.press(Input::Enter, &mut run);
    inspect(&mut desk, &mut run, ids[0]);
    desk.press(Input::Char('r'), &mut run);
    assert!(run.mission.world.wielded_ranged().unwrap().rounds > 0);
    assert!(run.question.is_none());
    assert!(run.commands().ends_with(':'));

    let (mut run, ids) = game(CampaignRules::default(), &["manual_pistol", "rag"]);
    let mut desk = Table::new(&run);
    select(&mut desk, &mut run, "read", ids[0]);
    assert!(!run
        .menu
        .rows(&run.mission.world, run.mode)
        .iter()
        .any(|it| it.id == ids[1]));
    desk.press(Input::Esc, &mut run);
    inspect(&mut desk, &mut run, ids[0]);
    desk.press(Input::Char('R'), &mut run);
    assert!(run.question.is_none());
    assert_eq!(run.mission.work_report().unwrap().item, ids[0]);
    assert!(run.commands().ends_with(&format!(";{}b", ids[0])));
}

/// D is disassembly in an item's actions, whereas d drops it. Check the
/// resulting paper and the transcript against the dedicated selector.
#[test]
fn disassemble_shortcut_matches_the_filtered_command() {
    let start = || game(CampaignRules::default(), &["manual_pistol", "rock"]);
    let (mut run, ids) = start();
    let mut desk = Table::new(&run);
    inspect(&mut desk, &mut run, ids[0]);
    desk.press(Input::Char('D'), &mut run);
    assert!(run.mission.world.instance(ids[0]).is_none());
    let work = run.mission.work_report().unwrap();
    assert_eq!(work.item, ids[0]);
    assert!(!work.produced.is_empty());
    assert!(run.commands().ends_with(&format!(";{}z", ids[0])));
    let (mut other, ids) = start();
    select(&mut desk, &mut other, "disassemble", ids[0]);
    assert!(!other
        .menu
        .rows(&other.mission.world, other.mode)
        .iter()
        .any(|it| it.id == ids[1]));
    desk.press(Input::Enter, &mut other);
    assert_same(&run, &other, "examine and disassemble");
}

/// A warning can be dismissed without eating. Reopen and restore it, then
/// check that confirming a nearby apple uses the ground-list replay prefix.
#[test]
fn filtered_nearby_meal_keeps_its_warning_and_source() {
    let start = || game(CampaignRules::default(), &["apple", "rag"]);
    let (mut run, ids) = start();
    let mut desk = Table::new(&run);
    let apple = ids[0];
    inspect(&mut desk, &mut run, apple);
    desk.press(Input::Char('E'), &mut run);
    assert!(run.menu.confirm_meal);
    desk.press(Input::Esc, &mut run);
    assert_eq!(run.item_action(), Some("inventory_item"));
    desk.press(Input::Char('d'), &mut run);
    assert_eq!(
        run.mission.world.instance(apple).unwrap().position,
        Some(run.mission.world.player())
    );
    run.begin_item_action("eat").unwrap();
    desk.press(Input::Char('/'), &mut run);
    desk.done(
        Command::Text {
            text: "apple".into(),
        },
        &mut run,
    );
    desk.press(Input::Enter, &mut run);
    assert_eq!(run.item_action(), Some("eat"));
    select_id(&mut desk, &mut run, apple);
    desk.press(Input::Enter, &mut run);
    assert!(run.menu.confirm_meal);
    let mut copy = reload(&run);
    assert_same(&run, &copy, "nearby meal warning");
    let uneaten = copy.commands().to_owned();
    desk.press(Input::Enter, &mut copy);
    assert!(!copy.menu.confirm_meal, "Enter says No, as in BN");
    assert_eq!(copy.commands(), uneaten);
    let mut copy = reload(&run);
    desk.press(Input::Char('y'), &mut copy);
    assert!(copy.commands().ends_with(&format!(",{apple}!.")));
    let (mut replayed, _) = start();
    replayed.replay(copy.commands()).unwrap();
    assert_same(&copy, &replayed, "meal history");
}

/// What: sealed canned food (`can_beans` nested in `can_medium` by real mapgen)
/// appears in the `E` eat selector, matches English and Korean content filters,
/// unseals on the first serving, and survives checkpoint save/restore.
/// Why: BN lists containers holding comestibles in `Consume item` and unseals
/// them on the first bite without requiring a can opener.
/// How: start tutorial chapter 3 (`body`), step beside the table with
/// mapgen-spawned `can_beans` inside `can_medium`, filter the `eat` selector by
/// `"beans"` and `"콩"`, eat one serving, reload the checkpoint, and eat the
/// final serving leaving empty `can_medium_unsealed`.
#[test]
fn canned_solid_food_appears_in_eat_selector_filters_and_reloads() {
    let (data, maps) = crate::client::tests::checkout();
    let chapter = crate::mission::tutorial::Chapter::find("body").unwrap();
    let mut run = Box::new(chapter.session(data, maps, Default::default()).unwrap());
    let mut desk = Table::new(&run);
    // Walk from (11,10) to (14,11), adjacent to the table at (15,11).
    for key in [Input::Down, Input::Right, Input::Right, Input::Right] {
        desk.press(key, &mut run);
    }
    let can = crate::mission::tutorial::Scene::new(&run)
        .find("can_beans", true)
        .expect("mapgen must place can_beans on the table");
    assert_eq!(
        run.mission
            .world
            .item_id(run.mission.world.instance(can).unwrap().kind),
        "can_medium"
    );

    // Must appear in the `eat` selector and match content filters in EN and KO.
    desk.done(Command::Action { id: "eat".into() }, &mut run);
    assert!(
        run.menu
            .rows(&run.mission.world, run.mode)
            .iter()
            .any(|it| it.id == can),
        "sealed can of beans must appear in eat selector"
    );
    for query in ["beans", "콩"] {
        desk.press(Input::Char('/'), &mut run);
        desk.done(Command::Text { text: query.into() }, &mut run);
        desk.press(Input::Enter, &mut run);
        assert!(
            run.menu
                .rows(&run.mission.world, run.mode)
                .iter()
                .any(|it| it.id == can),
            "eat filter {query:?} must match canned beans"
        );
    }
    desk.press(Input::Esc, &mut run);

    // Eat 1st serving -> unseals can_medium into can_medium_unsealed with 1 serving left.
    select(&mut desk, &mut run, "eat", can);
    desk.press(Input::Enter, &mut run);
    assert_eq!(
        run.mission
            .world
            .item_id(run.mission.world.instance(can).unwrap().kind),
        "can_medium_unsealed"
    );
    assert_eq!(run.mission.world.food(can).unwrap().portions, 1);

    // Checkpoint round-trip preserves the half-eaten unsealed can.
    let bytes = crate::checkpoint::encode(data, &run).unwrap();
    let mut copy = Box::new(crate::checkpoint::decode_with_maps(&bytes, data, maps).unwrap());
    assert_same(&run, &copy, "half-eaten canned beans");

    // Eat 2nd serving -> leaves empty can_medium_unsealed, no longer in eat selector.
    select(&mut desk, &mut copy, "eat", can);
    desk.press(Input::Enter, &mut copy);
    assert!(copy.mission.world.food(can).is_none());
    assert_eq!(
        copy.mission
            .world
            .item_id(copy.mission.world.instance(can).unwrap().kind),
        "can_medium_unsealed"
    );
}

/// What: Enter at the question before a meal answers No, and Y eats. Why: BN's
/// `query_yn` starts on No. How: a new survivor is not thirsty, so an apple
/// asks; answer with each key.
#[test]
fn a_meal_with_warnings_is_not_eaten_by_enter() {
    let mut run = shelter();
    let apple = give(&mut run, "apple");
    let mut desk = Table::new(&run);
    select(&mut desk, &mut run, "eat", apple);
    for (key, left) in [(Input::Enter, true), (Input::Char('y'), false)] {
        desk.press(Input::Enter, &mut run);
        assert!(run.menu.confirm_meal);
        desk.press(key, &mut run);
        assert!(!run.menu.confirm_meal);
        assert_eq!(run.mission.world.instance(apple).is_some(), left);
    }
}

/// What: the arrows move between Yes and No at the question before a meal, and
/// Enter gives the chosen answer. Why: BN's `query_yn` works so. How: go round
/// both answers, close with No, and see that the next question starts on No.
#[test]
fn arrows_choose_the_answer_before_a_meal() {
    let chosen = |run: &Session| {
        let shown = crate::view::snapshot::Snapshot::for_web(run, Default::default(), Language::Ko);
        shown.question.and_then(|it| it.chosen)
    };
    let mut run = shelter();
    let apple = give(&mut run, "apple");
    let mut desk = Table::new(&run);
    select(&mut desk, &mut run, "eat", apple);
    desk.press(Input::Enter, &mut run);
    let before = run.commands().to_owned();
    for (key, answer) in [
        (Input::Left, 0),
        (Input::Left, 1),
        (Input::Right, 0),
        (Input::Right, 1),
        (Input::Left, 0),
    ] {
        desk.press(key, &mut run);
        assert_eq!(chosen(&run), Some(answer));
    }
    assert_eq!(run.commands(), before);
    assert_eq!(chosen(&reload(&run)), Some(1), "a loaded question");
    desk.press(Input::Char('n'), &mut run);
    assert!(!run.menu.confirm_meal);
    desk.press(Input::Enter, &mut run);
    assert_eq!(chosen(&run), Some(1));
    desk.press(Input::Right, &mut run);
    desk.press(Input::Enter, &mut run);
    assert!(run.mission.world.instance(apple).is_none());
    assert_eq!(run.mode, Mode::Move);
}

/// What: the question before a drink names the drink. Why: it had asked to eat
/// the bottle, but BN's `consume` asks about what is in it. How: choose the
/// bottle of water of a new survivor in the list of food.
#[test]
fn the_question_before_a_drink_names_the_water() {
    let mut run = shelter();
    let bottle = {
        let world = &run.mission.world;
        let mut carried = world.instances().filter(|it| it.position.is_none());
        let filled = carried.find(|it| world.contents(it.id).is_some());
        filled.expect("a filled bottle").id
    };
    let mut desk = Table::new(&run);
    select(&mut desk, &mut run, "eat", bottle);
    desk.press(Input::Enter, &mut run);
    for (language, title) in [
        (Language::Ko, "그래도 깨끗한 물을(를) 마실까요?"),
        (Language::En, "Drink your clean water anyway?"),
    ] {
        let shown = crate::view::snapshot::Snapshot::for_web(&run, Default::default(), language);
        assert_eq!(shown.question.expect("a question").title, title);
    }
}

fn select_id(desk: &mut Table, run: &mut Session<'static>, id: u64) {
    for digit in id.to_string().chars() {
        desk.press(Input::Char(digit), run);
    }
}

/// The letter prompt survives a reload and refuses broken saves.
#[test]
fn organize_takes_a_letter() {
    let mut run = shelter();
    let rock = give(&mut run, "rock");
    let mut desk = Table::new(&run);
    select(&mut desk, &mut run, "organize", rock);
    desk.press(Input::Enter, &mut run);
    assert_same(&run, &reload(&run), "organize letter prompt");
    let mut invalid = run.menu.clone();
    invalid.letter = Some(LetterPrompt::Assign { code: 128 });
    assert!(!invalid.valid(run.mode));
    invalid.letter = run.menu.letter;
    invalid.id = Some(u64::MAX);
    assert!(!invalid.valid_source(&run.mission.world, run.mode));
    invalid = run.menu.clone();
    invalid.selector = Some(Selector::Eat);
    assert!(!invalid.valid(run.mode));
    desk.press(Input::Char('R'), &mut run);
    assert_eq!(run.mission.world.item_letter(rock), Some('R'));
}

/// A save from before the list of marks holds one item and may wait for its
/// direction. After a reload it chooses the destination for the same item.
#[test]
fn an_adjacent_drop_of_an_older_save_still_takes_a_direction() {
    let mut run = shelter();
    let rock = give(&mut run, "rock");
    let mut desk = Table::new(&run);
    run.begin_item_action("drop_adj").unwrap();
    select_id(&mut desk, &mut run, rock);
    desk.press(Input::Enter, &mut run);
    assert!(run.menu.aiming);
    let mut invalid = run.menu.clone();
    invalid.count = Some(0);
    assert!(!invalid.valid_source(&run.mission.world, run.mode));
    #[cfg(feature = "lua")]
    {
        invalid = run.menu.clone();
        invalid.callback_key = Some('e');
        assert!(!invalid.valid(run.mode));
    }
    desk.press(Input::Esc, &mut run);
    assert_eq!(run.item_action(), Some("drop_adj"));
    assert_eq!(run.menu.id, Some(rock));
    desk.press(Input::Enter, &mut run);
    let mut copy = reload(&run);
    assert_same(&run, &copy, "drop direction");
    let world = &copy.mission.world;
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
    desk.press(key, &mut copy);
    assert_eq!(
        copy.mission.world.instance(rock).unwrap().position,
        Some(at)
    );
}

/// Activate a reversible baton immediately and pull the pin of a grenade as
/// BN's `invoke_item` does with a single action, but leave a phone's multiple
/// actions untouched until the player chooses the row.
#[test]
fn only_a_single_activation_skips_the_use_picker() {
    let (mut run, ids) = game(
        CampaignRules::default(),
        &["baton", "smart_phone", "grenade_inc"],
    );
    let mut desk = Table::new(&run);
    inspect(&mut desk, &mut run, ids[0]);
    desk.press(Input::Char('a'), &mut run);
    let world = &run.mission.world;
    assert_eq!(
        world.item_id(world.instance(ids[0]).unwrap().kind),
        "baton-extended"
    );
    assert_eq!(run.mode, Mode::Move);
    assert!(run.commands().contains("{use-item:"));
    let before = run.commands().to_owned();
    let phone = ids[1];
    let available = run.mission.world.item_uses();
    let rows: Vec<_> = available.iter().filter(|it| it.item == phone).collect();
    assert!(rows.len() > 1);
    let selected = uses::row(rows[0]).unwrap();
    run.activate_item(phone).unwrap();
    assert_eq!(run.panel().unwrap().row, Some(selected));
    assert_eq!(run.commands(), before);
    desk.press(Input::Esc, &mut run);
    let grenade = ids[2];
    assert!(!run.mission.world.fuse_burning(grenade));
    run.activate_item(grenade).unwrap();
    assert!(run.mission.world.fuse_burning(grenade));
    assert_eq!(run.mode, Mode::Move);
}

/// A uses the wielded physical copy even if an identical baton occurs first
/// in inventory. The use and the wield action must both survive a reload.
#[test]
fn scenario_apply_wielded_targets_one_copy() {
    let mut run = shelter();
    let first = give(&mut run, "baton");
    let second = give(&mut run, "baton");
    let mut desk = Table::new(&run);
    select(&mut desk, &mut run, "wield", second);
    desk.press(Input::Enter, &mut run);
    assert_eq!(run.mission.world.weapon_instance(), Some(second));
    desk.done(
        Command::Action {
            id: "apply_wielded".into(),
        },
        &mut run,
    );
    let world = &run.mission.world;
    assert_eq!(world.item_id(world.instance(first).unwrap().kind), "baton");
    assert_eq!(
        world.item_id(world.instance(second).unwrap().kind),
        "baton-extended"
    );
    assert_eq!(world.weapon_instance(), Some(second));
    assert_eq!(run.mode, Mode::Move);
    assert_same(&run, &reload(&run), "used a wielded baton");
}

/// Consent comes after any meal warning. The accepted ground item must
/// still replay on the nearby list even though E combines both locations.
#[test]
fn nearby_owned_food_records_the_accepted_ground_item() {
    let start = || {
        let (mut run, _) = game(CampaignRules::default(), &[]);
        let world = &mut run.mission.world;
        let here = world.player();
        let id = Direction::ALL
            .into_iter()
            .find_map(|dir| {
                let at = here.neighbor(dir)?;
                if !world.can_pick_up_at(at) || world.map().standing_cost(at).is_none() {
                    return None;
                }
                world.place_single_by_id(at, "gum").ok()
            })
            .expect("room for the owner's gum");
        world.set_item_owner(id, Some("free_merchants")).unwrap();
        (run, id)
    };
    let (mut run, id) = start();
    let mut desk = Table::new(&run);
    select(&mut desk, &mut run, "eat", id);
    desk.press(Input::Enter, &mut run);
    if run.menu.confirm_meal {
        desk.press(Input::Enter, &mut run);
    }
    assert!(run.theft.is_some());
    assert!(run.commands().is_empty());
    desk.press(Input::Char('y'), &mut run);
    assert!(run.commands().starts_with(&format!(",{id}!")));
    assert!(run.commands().ends_with('y'));
    assert_eq!(run.mission.world.pack_charges(id), Some(9));
    let (mut replayed, _) = start();
    replayed.replay(run.commands()).unwrap();
    assert_same(&run, &replayed, "ground meal with consent");
}

/// Read the same clickable item rows that the browser gets. Their number
/// depends on the items that have to show food or equipment details.
fn visible_items(run: &Session) -> Vec<(u64, Command)> {
    let shown = crate::view::snapshot::Snapshot::for_web(run, Default::default(), Language::En);
    shown
        .screen
        .body
        .into_iter()
        .filter_map(|row| {
            let command = row.pick?;
            if !matches!(command, Command::Scroll { .. }) {
                return None;
            }
            let line = crate::view::screen::plain(&row.line);
            let id = line
                .split_once('#')?
                .1
                .split_ascii_whitespace()
                .next()?
                .parse()
                .ok()?;
            Some((id, command))
        })
        .collect()
}

/// Page keys stop at the visible edge before crossing it, as in BN. Check
/// both selectors on a filtered list and ensure no book was dismantled.
#[test]
fn scenario_item_pages_follow_the_visible_filtered_rows() {
    let mut run = shelter();
    let books: Vec<_> = (0..27)
        .map(|_| give_unique(&mut run, "manual_pistol"))
        .collect();
    let mut desk = Table::new(&run);
    let before = run.mission.world.elapsed_moves();
    for action in ["inventory", "disassemble"] {
        desk.done(Command::Action { id: action.into() }, &mut run);
        desk.press(Input::Char('/'), &mut run);
        desk.done(
            Command::Text {
                text: "manual_pistol".into(),
            },
            &mut run,
        );
        desk.press(Input::Enter, &mut run);
        let visible = visible_items(&run);
        let page = visible.len();
        assert!((2..books.len()).contains(&page), "{action}: {visible:?}");
        assert!(visible
            .iter()
            .map(|(id, _)| *id)
            .eq(books[..page].iter().copied()));
        for (input, index) in [
            (Input::PageDown, page - 1),
            (Input::PageDown, page),
            (Input::PageUp, page - 1),
            (Input::PageUp, 0),
            (Input::PageUp, books.len() - 1),
            (Input::PageDown, 0),
            (Input::End, books.len() - 1),
            (Input::Home, 0),
        ] {
            desk.press(input, &mut run);
            assert_eq!(run.menu.id, Some(books[index]), "{action} {input:?}");
            assert_eq!(run.item_action(), Some(action));
        }
        desk.press(Input::Esc, &mut run);
    }
    assert_eq!(run.mission.world.elapsed_moves(), before);
    assert!(run.commands().is_empty());
    assert!(books
        .into_iter()
        .all(|id| run.mission.world.instance(id).is_some()));
}

/// A keyboard arrow skips a category, whereas a click moves by the exact
/// number of visible rows. Restoring the menu must preserve both behaviors.
#[test]
fn scenario_inventory_tab_keeps_category_steps_separate_from_clicks() {
    let mut run = shelter();
    let first = give(&mut run, "rock");
    let apple = give(&mut run, "apple");
    let second = give_unique(&mut run, "rock");
    let mut desk = Table::new(&run);
    select(&mut desk, &mut run, "inventory", first);
    assert_eq!(run.mission.world.inventory_category(first), Some("rocks"));
    assert_eq!(run.mission.world.inventory_category(apple), Some("food"));
    desk.press(Input::Char('\t'), &mut run);
    assert_eq!(run.menu.id, Some(first));
    assert!(run.category_navigation());
    check_frames(&run, |lang| {
        vec![lang.text("분류별 이동", "Category mode").into()]
    });
    let mut copy = reload(&run);
    assert_same(&run, &copy, "inventory category mode");
    let next_rock = visible_items(&copy)
        .into_iter()
        .find(|(id, _)| *id == second)
        .unwrap()
        .1;
    assert_eq!(next_rock, Command::Scroll { rows: 1 });
    desk.press(Input::Down, &mut copy);
    assert_ne!(copy.menu.id, Some(second));
    assert_ne!(copy.menu.id, Some(first));
    desk.press(Input::Up, &mut copy);
    assert_eq!(copy.menu.id, Some(second));
    desk.done(Command::Scroll { rows: -1 }, &mut copy);
    assert_eq!(copy.menu.id, Some(first));
    desk.done(next_rock, &mut copy);
    assert_eq!(copy.menu.id, Some(second));
    desk.press(Input::Char('\t'), &mut copy);
    assert!(!copy.category_navigation());
    assert_eq!(copy.menu.id, Some(second));
    // The two rocks share a category, so they stand next to each other.
    desk.press(Input::Up, &mut copy);
    assert_eq!(copy.menu.id, Some(first));
    assert!(copy.commands().is_empty());
    assert_eq!(copy.mission.world.elapsed_moves(), 0);
}

/// A book in the bag and one on a nearby tile share the same filter. Both
/// column keys and category steps must keep the two physical ids distinct.
#[test]
fn scenario_disassembly_switches_sources_without_starting_work() {
    let mut run = shelter();
    let book = give(&mut run, "manual_pistol");
    let world = &mut run.mission.world;
    let here = world.player();
    let loose = Direction::ALL
        .into_iter()
        .find_map(|direction| {
            let at = here.neighbor(direction)?;
            if !world.can_pick_up_at(at) || world.map().standing_cost(at).is_none() {
                return None;
            }
            world.place_single_by_id(at, "manual_pistol").ok()
        })
        .expect("a reachable square beside the shelter start");
    let mut desk = Table::new(&run);
    desk.done(
        Command::Action {
            id: "disassemble".into(),
        },
        &mut run,
    );
    desk.press(Input::Char('/'), &mut run);
    desk.done(
        Command::Text {
            text: "manual_pistol".into(),
        },
        &mut run,
    );
    desk.press(Input::Enter, &mut run);
    select_id(&mut desk, &mut run, book);
    for (key, id) in [
        (Input::Right, loose),
        (Input::Left, book),
        (Input::Char('h'), loose),
        (Input::Char('l'), book),
        (Input::Char('\t'), book),
        (Input::Down, loose),
        (Input::Up, book),
    ] {
        desk.press(key, &mut run);
        assert_eq!(run.menu.id, Some(id), "{key:?}");
        assert_eq!(run.item_action(), Some("disassemble"));
    }
    assert!(run.mission.work_report().is_none());
    assert!(run.commands().is_empty());
    assert_eq!(run.mission.world.elapsed_moves(), 0);
}

fn inventory_sheet(run: &Session) -> serde_json::Value {
    let shown = crate::view::snapshot::Snapshot::for_web(run, Default::default(), Language::En);
    serde_json::to_value(shown.inventory).unwrap()
}

/// Click the serialized browser rows for two copies of one book. The list
/// must only select, and a new copy must reset the detail action to Back.
#[test]
fn scenario_inventory_sheet_clicks_select_only_the_named_copy() {
    let mut run = shelter();
    let first = give(&mut run, "manual_pistol");
    let second = give_unique(&mut run, "manual_pistol");
    let mut desk = Table::new(&run);
    desk.done(
        Command::Action {
            id: "inventory".into(),
        },
        &mut run,
    );
    let shown = inventory_sheet(&run);
    let rows = shown["rows"].as_array().unwrap();
    assert_eq!(rows.len(), visible_items(&run).len());
    let sources: Vec<_> = rows
        .iter()
        .map(|row| row["source"].as_str().unwrap())
        .collect();
    let bag_count = sources
        .iter()
        .take_while(|&&source| source == "bag")
        .count();
    assert!(bag_count >= 2);
    assert!(!sources[bag_count..].contains(&"bag"));
    let pick = |sheet: &serde_json::Value, id: u64| -> Command {
        let id = id.to_string();
        let row = sheet["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"].as_str() == Some(id.as_str()))
            .unwrap();
        serde_json::from_value(row["pick"].clone()).unwrap()
    };
    let first_pick = pick(&shown, first);
    desk.done(pick(&shown, second), &mut run);
    assert_eq!(run.menu.id, Some(second));
    assert_eq!(run.item_action(), Some("inventory"));
    desk.press(Input::Enter, &mut run);
    desk.press(Input::Down, &mut run);
    let shown = inventory_sheet(&run);
    let details = &shown["details"];
    assert_eq!(details["cursor"], 1);
    assert!(!details["description"].as_str().unwrap().is_empty());
    desk.refused(first_pick.clone(), &mut run, crate::client::Refused::NotNow);
    assert_eq!(run.menu.id, Some(second));
    desk.done(pick(&shown, first), &mut run);
    assert_eq!(run.menu.id, Some(first));
    assert_eq!(run.menu.detail_cursor(), Some(0));
    desk.press(Input::Esc, &mut run);
    assert_eq!(run.item_action(), Some("inventory"));
    desk.press(Input::Char('/'), &mut run);
    assert!(inventory_sheet(&run)["rows"][0]["pick"].is_null());
    desk.done(
        Command::Text {
            text: "no_such_item".into(),
        },
        &mut run,
    );
    desk.done(Command::Key { key: '\n' }, &mut run);
    assert_eq!(inventory_sheet(&run)["total"], 0);
    desk.refused(first_pick, &mut run, crate::client::Refused::NotNow);
    assert_eq!(run.menu.id, None);
    desk.press(Input::Esc, &mut run);
    assert!(inventory_sheet(&run).is_null());
    assert!(run.commands().is_empty());
    assert_eq!(run.mission.world.elapsed_moves(), 0);
}

/// Submit real web text, including Korean and punctuation that used to
/// close the menu. Verify BN category, combination and exclusion filters
/// against the saved physical items, with no action added to the replay.
#[test]
fn scenario_inventory_filter_accepts_bn_terms_and_korean_text() {
    let mut run = shelter();
    let apple = give(&mut run, "apple");
    let rock = give(&mut run, "rock");
    let phone = give(&mut run, "smart_phone");
    let world = &run.mission.world;
    assert!(matches_filter(
        world,
        world.instance(phone).unwrap(),
        "스마트폰"
    ));
    let mut desk = Table::new(&run);
    desk.done(
        Command::Action {
            id: "inventory".into(),
        },
        &mut run,
    );
    for (query, expected) in [
        ("사과", apple),
        ("apple,rock,-사과", rock),
        ("b:c:food;사과", apple),
        ("no./match,ROCK", rock),
    ] {
        desk.press(Input::Char('/'), &mut run);
        desk.done(Command::Text { text: query.into() }, &mut run);
        assert!(run.menu.editing);
        assert_eq!(run.menu.filter, query);
        desk.press(Input::Enter, &mut run);
        assert!(!run.menu.editing);
        let sheet = inventory_sheet(&run);
        assert_eq!(sheet["total"], 1, "{query}: {sheet}");
        assert_eq!(sheet["rows"][0]["id"], expected.to_string());
    }
    desk.press(Input::Char('/'), &mut run);
    for text in ["가".repeat(22), "sa\u{202e}fe".into()] {
        desk.refused(
            Command::Text { text },
            &mut run,
            crate::client::Refused::Text,
        );
        assert_eq!(run.menu.filter, "");
    }
    desk.done(
        Command::Text {
            text: "사과".into(),
        },
        &mut run,
    );
    let mut copy = reload(&run);
    assert_same(&run, &copy, "Korean inventory filter");
    desk.done(Command::Key { key: '\n' }, &mut copy);
    assert_eq!(inventory_sheet(&copy)["rows"][0]["id"], apple.to_string());
    assert_eq!(copy.mission.world.elapsed_moves(), 0);
    assert!(copy.commands().is_empty());
}

/// A lighter has two materials, a bottle only one. Test any, all, nested
/// and negative filters against the same labels as the Korean detail pane.
#[test]
fn scenario_inventory_matches_each_translated_material_separately() {
    let mut run = shelter();
    let lighter = give(&mut run, "lighter");
    let bottle = give(&mut run, "bottle_plastic");
    let world = &run.mission.world;
    let matches = |id, query| matches_filter(world, world.instance(id).unwrap(), query);
    for query in [
        "m:플라스틱",
        "m:Plastic",
        "m:알루미늄",
        "b:m:알루미늄;m:플라스틱",
    ] {
        assert!(matches(lighter, query), "{query}");
    }
    assert!(!matches(lighter, "M:플라스틱"));
    assert!(!matches(lighter, "m:플라스틱,-m:알루미늄"));
    assert!(matches(bottle, "M:플라스틱"));
    assert!(matches(bottle, "m:플라스틱,-m:알루미늄"));
    assert!(!matches(bottle, "m:알루미늄"));
    assert!(!matches(bottle, "c:플라스틱"));
    assert!(!world.filter_matches("m:플라스틱", &world.loot_item(bottle).unwrap()));
}

/// Filter the same phone and ear plugs by their displayed BN categories.
/// Combinations, exclusions and a reload must keep the same physical ids
/// when the browser switches between Korean and English.
#[test]
fn scenario_inventory_categories_match_korean_and_english_filters() {
    let mut run = shelter();
    let phone = give(&mut run, "smart_phone");
    let plugs = give(&mut run, "ear_plugs");
    let world = &run.mission.world;
    let item = world.instance(phone).unwrap();
    for query in [
        "c:전자",
        "c:ELECTRONICS",
        "c:전자 기기,-c:의류",
        "b:c:전자제품;스마트폰",
    ] {
        assert!(matches_filter(world, item, query), "{query}");
        assert!(
            !matches_filter(world, world.instance(plugs).unwrap(), query),
            "{query}"
        );
    }
    assert!(!matches_filter(world, item, "-c:전자"));
    assert!(!matches_filter(world, item, "smart_phone,-c:전자 기기"));
    assert!(matches_filter(
        world,
        world.instance(plugs).unwrap(),
        "c:의류"
    ));
    let mut desk = Table::new(&run);
    select(&mut desk, &mut run, "inventory", phone);
    desk.press(Input::Char('/'), &mut run);
    desk.done(
        Command::Text {
            text: "c:전자제품".into(),
        },
        &mut run,
    );
    desk.press(Input::Enter, &mut run);
    select_id(&mut desk, &mut run, phone);
    let copy = reload(&run);
    assert_same(&run, &copy, "category search");
    let id = phone.to_string();
    for (language, category) in [(Language::Ko, "전자제품"), (Language::En, "ELECTRONICS")] {
        let shown = crate::view::snapshot::Snapshot::for_web(&copy, Default::default(), language);
        let sheet = serde_json::to_value(shown.inventory).unwrap();
        let rows = sheet["rows"].as_array().unwrap();
        let phone = rows.iter().find(|row| row["id"] == id).unwrap();
        assert_eq!(phone["category"], category);
    }
    assert_eq!(copy.mission.world.elapsed_moves(), 0);
    assert!(copy.commands().is_empty());
}

/// What: `/` filtering matches mod `ko.po` translated item names as well as
/// the English name (#524).
/// Why: `korean_item_alias` previously ignored loaded mod PO catalogs, so `은`
/// missed `은색 물약` while `silver` matched.
/// How: scope a synthetic `ko_KR` PO catalog via `Tongue::with_message_korean`
/// and assert `matches_filter` matches both `"은"` and `"silver"`.
#[test]
fn filter_matches_scoped_korean_mod_po_item_name() {
    let data = crt_core::Catalog::from_json(
        r#"[{"type":"terrain","id":"t_floor","name":"floor","symbol":".","color":"light_gray","move_cost":2},{"type":"GENERIC","id":"test_silver_potion","name":{"str":"silver potion"},"volume":"250 ml","weight":"250 g"}]"#,
    )
    .unwrap();
    let spec: crt_core::MapSpec =
        serde_json::from_value(serde_json::json!({"rows":["."],"fill_ter":"t_floor"})).unwrap();
    let mut world =
        crt_core::World::new(spec.build(&data).unwrap(), crt_core::Point { x: 0, y: 0 }).unwrap();
    let kind = data.item_kind("test_silver_potion").unwrap();
    world.give_starting_item(kind).unwrap();
    let inst = world.instances().next().unwrap();
    let po = "msgid \"\"\nmsgstr \"Content-Type: text/plain; charset=UTF-8\\nContent-Transfer-Encoding: 8bit\\n\"\n\nmsgid \"silver potion\"\nmsgstr \"은색 물약\"\n";
    let modded = Tongue::from_po("ko_KR", po);
    Tongue::with_message_korean(modded, || {
        assert!(matches_filter(&world, inst, "은"));
        assert!(matches_filter(&world, inst, "silver"));
    });
}

fn shortcut(run: &Session, key: char) -> Option<Command> {
    let sheet = inventory_sheet(run);
    let wanted = key.to_string();
    let action = sheet["shortcuts"]
        .as_array()?
        .iter()
        .find(|entry| entry["key"] == wanted)?;
    Some(serde_json::from_value(action["pick"].clone()).unwrap())
}

/// Select two items of one type by row. A delayed favorite must never affect
/// the other copy, and repeating the same button must not undo a saved mark.
#[test]
fn scenario_inventory_shortcuts_keep_favorite_focus_and_row_clicks() {
    let mut run = shelter();
    let first = give(&mut run, "rock");
    let second = give_unique(&mut run, "rock");
    let mut desk = Table::new(&run);
    select(&mut desk, &mut run, "inventory", first);
    desk.press(Input::Char('/'), &mut run);
    desk.done(
        Command::Text {
            text: "rock".into(),
        },
        &mut run,
    );
    desk.press(Input::Enter, &mut run);
    desk.press(Input::Char('t'), &mut run);
    desk.press(Input::Char('\t'), &mut run);
    assert_eq!(run.menu.id, Some(first));
    let stale = shortcut(&run, '*').unwrap();
    let rows = visible_items(&run);
    desk.done(rows[1].1.clone(), &mut run);
    assert_eq!(run.menu.id, Some(second));
    desk.refused(stale, &mut run, crate::client::Refused::NotNow);
    let favorite = shortcut(&run, '*').unwrap();
    let previous = run.menu.clone();
    desk.done(favorite.clone(), &mut run);
    assert_eq!(run.menu, previous);
    assert!(run.mission.world.item_favorite(second));
    assert!(!run.mission.world.item_favorite(first));
    assert_eq!(run.commands(), format!(";{second}o"));
    let mut copy = reload(&run);
    assert_same(&run, &copy, "favorite stays on the selected row");
    desk.refused(favorite, &mut copy, crate::client::Refused::NotNow);
    assert!(copy.mission.world.item_favorite(second));
    desk.done(shortcut(&copy, '*').unwrap(), &mut copy);
    assert!(!copy.mission.world.item_favorite(second));
    assert_eq!(copy.menu, previous);
    assert_eq!(copy.mission.world.elapsed_moves(), 0);
    desk.done(Command::Scroll { rows: -1 }, &mut copy);
    assert_eq!(copy.menu.id, Some(first));
    desk.press(Input::Char('\t'), &mut copy);
    desk.press(Input::Down, &mut copy);
    assert_eq!(copy.menu.id, Some(second));
    desk.press(Input::Up, &mut copy);
    assert_eq!(copy.menu.id, Some(first));
    desk.press(Input::Esc, &mut copy);
    // The drop list keeps the same key for the same mark, as in BN.
    desk.done(Command::Action { id: "drop".into() }, &mut copy);
    copy.menu.id = Some(first);
    assert!(shortcut(&copy, '*').is_none());
    desk.press(Input::Char('*'), &mut copy);
    assert!(copy.mission.world.item_favorite(first));
    assert_eq!(
        (copy.item_action(), copy.menu.id),
        (Some("drop"), Some(first))
    );
}

/// Use actual scenario equipment to distinguish W from w. Reopening the
/// inventory cannot turn the old command into take-off or unwield.
#[test]
fn scenario_inventory_shortcuts_only_equip_the_selected_copy() {
    for (name, key) in [("bholster", 'W'), ("baton", 'w')] {
        let mut run = shelter();
        let id = give(&mut run, name);
        let mut desk = Table::new(&run);
        select(&mut desk, &mut run, "inventory", id);
        let equip = shortcut(&run, key).unwrap();
        // The hands also take a garment, but nobody wears a baton.
        assert!(shortcut(&run, 'w').is_some());
        assert_eq!(shortcut(&run, 'W').is_some(), key == 'W');
        desk.done(equip.clone(), &mut run);
        assert_eq!(run.mode, Mode::Move);
        assert!(run.mission.world.instance(id).unwrap().equipped);
        assert_eq!(run.mission.world.weapon_instance() == Some(id), key == 'w');
        assert_eq!(run.commands(), format!(";{id}e"));
        let mut copy = shelter();
        assert_eq!(give(&mut copy, name), id);
        copy.replay(run.commands()).unwrap();
        assert_same(&run, &copy, "direct clothing or weapon");
        select(&mut desk, &mut run, "inventory", id);
        assert!(shortcut(&run, key).is_none());
        desk.refused(equip, &mut run, crate::client::Refused::NotNow);
        assert!(run.mission.world.instance(id).unwrap().equipped);
        desk.press(Input::Enter, &mut run);
        assert!(shortcut(&run, '*').is_none());
    }
}

/// What: the browser asks about harmful food in BN's yes/no box over the open
/// list. Why: the list closed and a page of terminal text took its place. How:
/// choose tainted meat, read the serialized question, say no with the button
/// and with Esc, then yes with Y, and check that only the yes eats.
#[test]
fn harmful_food_asks_in_a_box_over_the_list() {
    let mut run = shelter();
    let meat = give(&mut run, "meat_tainted");
    let mut desk = Table::new(&run);
    let question = |run: &Session, language| {
        let shown = crate::view::snapshot::Snapshot::for_web(run, Default::default(), language);
        serde_json::to_value(shown.question).unwrap()
    };
    select(&mut desk, &mut run, "eat", meat);
    assert!(question(&run, Language::En).is_null());
    for refuse in [
        Command::Answer { yes: false },
        Command::Press { key: Input::Esc },
    ] {
        desk.press(Input::Enter, &mut run);
        let asked = question(&run, Language::En);
        let title = asked["title"].as_str().unwrap();
        assert!(title.starts_with("Eat your ") && title.ends_with(" anyway?"));
        assert!(asked["detail"].as_str().unwrap().contains("poisonous"));
        let korean = question(&run, Language::Ko);
        assert!(korean["title"].as_str().unwrap().ends_with("먹을까요?"));
        let sheet = inventory_sheet(&run);
        assert!(sheet["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["pick"].is_null()));
        desk.done(refuse, &mut run);
        assert!(question(&run, Language::En).is_null());
        assert_eq!(run.item_action(), Some("eat"));
        assert_eq!(run.mission.world.elapsed_moves(), 0);
    }
    desk.press(Input::Enter, &mut run);
    desk.press(Input::Char('Y'), &mut run);
    assert!(run.mission.world.instance(meat).is_none());
    assert!(run.mission.world.elapsed_moves() > 0);
}

/// The window lists every action in the order of `examine_item_menu`, and the
/// colour tells what the item allows. An apple, a garment, a book and a gun
/// each differ in what they are good for. `+` is good, `?` may work, `-` not.
#[test]
fn item_actions_keep_the_order_and_the_ratings_of_bright_nights() {
    let (mut run, ids) = game(
        CampaignRules::default(),
        &["apple", "jeans", "cookbook", "remington_870", "rock"],
    );
    run.mission.world.wield_starting_item(ids[3]).unwrap();
    let mut desk = Table::new(&run);
    let mut told = Vec::new();
    for id in ids {
        inspect(&mut desk, &mut run, id);
        let ratings = run.item_ratings();
        let it = run.mission.world.instance(id).unwrap();
        let rows = details(&run.mission.world, it);
        assert_eq!(rows.len(), ratings.len());
        let marks = rows.iter().zip(&ratings).map(|((key, ..), rating)| {
            let mark = match rating {
                Rating::Good => '+',
                Rating::Iffy => '?',
                Rating::Cant => '-',
            };
            format!("{key}{mark}")
        });
        told.push(marks.collect::<Vec<_>>().join(" "));
        desk.press(Input::Esc, &mut run);
        desk.press(Input::Esc, &mut run);
    }
    assert_eq!(
        told,
        [
            "a? R- E? W- w+ t+ c? T- d+ u- r- D- f+ =+ ++",
            "a? R- E- W+ w+ t+ c? T? d+ u- r- D- f+ =+ ++",
            "a? R+ E- W- w+ t+ c? T- d+ u- r- D+ f+ =+ ++",
            "a- R- E- W- w+ t+ c? T- d+ u- r? D- f+ =+ ++",
            "a- R- E- W- w+ t+ c? T- d+ u- r- D- f+ =+ ++",
        ]
    );
}

/// An action that the item does not allow says why, as BN does. The window
/// stays open, no time passes and nothing is recorded for a replay.
#[test]
fn an_impossible_item_action_tells_why_and_keeps_the_window() {
    let (mut run, ids) = game(CampaignRules::default(), &["rock"]);
    let mut desk = Table::new(&run);
    inspect(&mut desk, &mut run, ids[0]);
    let before = (run.mission.world.elapsed_moves(), run.commands().to_owned());
    for (key, told) in [
        ('R', "is not good reading material."),
        ('E', "You can't eat your"),
        ('T', "You are not wearing that item."),
        ('c', "You are not wearing that item."),
        ('u', "You can't unload a"),
        ('r', "You can't reload a"),
    ] {
        desk.press(Input::Char(key), &mut run);
        assert_eq!(run.item_action(), Some("inventory_item"), "{key}");
        let (_, last) = run.visible_messages().next().unwrap();
        let text = last.message.text(Language::En);
        assert!(text.contains(told), "{key}: {text}");
    }
    let after = (run.mission.world.elapsed_moves(), run.commands().to_owned());
    assert_eq!(before, after);
}

/// `+` makes a pickup rule for the item type and `-` takes it away. Both show
/// the inventory again, and the list offers the other one afterwards.
#[test]
fn the_item_window_adds_and_removes_a_pickup_rule() {
    let (mut run, ids) = game(CampaignRules::default(), &["rock"]);
    let mut desk = Table::new(&run);
    for key in ['+', '-', '+'] {
        inspect(&mut desk, &mut run, ids[0]);
        let it = run.mission.world.instance(ids[0]).unwrap();
        let offered: Vec<_> = details(&run.mission.world, it)
            .into_iter()
            .filter(|(key, ..)| matches!(key, '+' | '-'))
            .collect();
        assert_eq!(offered.len(), 1);
        assert_eq!(offered[0].0, key);
        desk.press(Input::Char(key), &mut run);
        assert_eq!(run.item_action(), Some("inventory"));
        let (_, last) = run.visible_messages().next().unwrap();
        let text = last.message.text(Language::En);
        assert!(text.ends_with("character pickup rules."), "{text}");
        desk.press(Input::Esc, &mut run);
    }
    let world = &run.mission.world;
    let kind = world.instance(ids[0]).unwrap().kind;
    assert!(crate::controls::pickup_rules::rule_of(world, kind).is_some());
}

/// What: a drink in the list of food has its own name, the servings left and
/// the volume of one serving. Why: the row had the name and size of the bottle,
/// while BN writes "clean water (plastic bottle) (2/2)" and 0.25L. How: read
/// the row of a new survivor's bottle in both languages and drink one serving.
#[test]
fn a_drink_is_listed_by_its_name_and_servings() {
    let mut run = shelter();
    let bottle = {
        let world = &run.mission.world;
        let mut carried = world.instances().filter(|it| it.position.is_none());
        let filled = carried.find(|it| world.contents(it.id).is_some());
        filled.expect("a filled bottle").id
    };
    let row = |run: &Session, language| {
        let shown = crate::view::snapshot::Snapshot::for_web(run, Default::default(), language);
        let sheet = serde_json::to_value(shown.inventory).unwrap();
        let mut rows = sheet["rows"].as_array().unwrap().iter();
        let id = bottle.to_string();
        rows.find(|row| row["id"] == id)
            .expect("the bottle")
            .clone()
    };
    let mut desk = Table::new(&run);
    for left in ["2/2", "1/2"] {
        select(&mut desk, &mut run, "eat", bottle);
        for (language, name) in [
            (Language::En, "clean water (plastic bottle)"),
            (Language::Ko, "깨끗한 물 (플라스틱 병)"),
        ] {
            let row = row(&run, language);
            assert_eq!(row["name"], name);
            assert_eq!(row["quantity"], left);
            assert_eq!(row["figures"][4], "0.25L");
        }
        desk.press(Input::Enter, &mut run);
        desk.press(Input::Char('y'), &mut run);
    }
}

/// What: the line under a list names a drink as its row does. Why: the row said
/// "clean water (plastic bottle)" and the line "plastic bottle". How: select a
/// new survivor's bottle in the list of carried things, read the line about
/// dropping it, open its actions and read their heading.
#[test]
fn the_line_under_a_list_names_the_drink() {
    let mut run = shelter();
    let bottle = {
        let world = &run.mission.world;
        let mut carried = world.instances().filter(|it| it.position.is_none());
        let filled = carried.find(|it| world.contents(it.id).is_some());
        filled.expect("a filled bottle").id
    };
    let named = |run: &Session, mark: [&str; 2]| {
        let korean = crate::translate::Tongue::bundled_korean();
        for (language, mark, name) in [
            (Language::En, mark[0], "clean water (plastic bottle)"),
            (korean, mark[1], "깨끗한 물 (플라스틱 병)"),
        ] {
            let color = false;
            let frame = View { language, color }.frame(run, 80, 24);
            let mut lines = frame.lines().skip_while(|line| !line.contains(mark));
            let near = [lines.next(), lines.next()].map(Option::unwrap_or_default);
            assert!(near.concat().contains(name), "{frame}");
        }
    };
    run.replay(&format!(";{bottle}")).unwrap();
    named(&run, ["Drop ×1", "버리기 ×1"]);
    let mut desk = Table::new(&run);
    desk.press(Input::Esc, &mut run);
    inspect(&mut desk, &mut run, bottle);
    named(&run, ["Item actions", "물품 행동"]);
}

/// What: a strapped rifle can be worn, taken off, wielded, unwielded,
/// inspected for `shoulder_strap` in `GUN MODS` and item info, and targeted
/// in `Reload item` and `Unload item` with full command replay and save
/// restore.
/// Why: Issues #151 and #176 — strapped rifles are both weapons and armor, so
/// wear/take-off and wield/unwield must work independently in the UI and
/// never hide the rifle from `Reload item` / `Unload item`.
/// How: Start a `soldier` scenario session, verify `m4a1` starts worn with
/// `shoulder_strap` and `holo_sight` in `gun_mods`, wield via `wield`, verify
/// `GUN MODS` and `Reload item`/`Unload item`, sling back via `wear`, take off
/// via `take_off`, replay commands, and reload a checkpoint.
#[test]
fn strapped_rifle_wears_wields_shows_gun_mods_and_reloads_in_ui() {
    let (data, maps) = crate::client::tests::checkout();
    let character = crt_core::character::CharacterOptions {
        scenario: "evacuee".into(),
        profession: "soldier".into(),
        map_start: true,
        freeform: true,
        ..Default::default()
    };
    let start = crate::mission::Start {
        campaign: true,
        scenario_world: true,
        seed: Some(42),
        character: Some(&character),
        survivor: Some(crt_core::Survivor::new(data)),
        combat: true,
        ranged: true,
        injury_start: Some(crate::mission::InjuryStart::default()),
        ..Default::default()
    };
    let fresh = || Session::new(start.build(data, Some(maps)).unwrap());
    let mut run = fresh();
    let rifle = run
        .mission
        .world
        .instances()
        .find(|it| run.mission.world.item_id(it.kind) == "m4a1")
        .expect("soldier m4a1")
        .id;

    // Starts worn with both shoulder_strap and holo_sight in gun_mods.
    assert!(run.mission.world.worn_armor_ids().any(|id| id == rifle));
    assert_eq!(run.mission.world.weapon_instance(), None);
    let mods: Vec<&str> = run
        .mission
        .world
        .gun_mods(rifle)
        .map(|(_, k)| run.mission.world.item_id(k))
        .collect();
    assert!(mods.contains(&"shoulder_strap"), "{mods:?}");
    assert!(mods.contains(&"holo_sight"), "{mods:?}");

    // Appears in both Reload item and Unload item while worn.
    assert!(crate::controls::bn::ammo::service::hosts(&run.mission.world, true).contains(&rifle));
    assert!(crate::controls::bn::ammo::service::hosts(&run.mission.world, false).contains(&rifle));

    // Wield the worn rifle via `wield` selector.
    let mut desk = Table::new(&run);
    select(&mut desk, &mut run, "wield", rifle);
    desk.press(Input::Enter, &mut run);
    assert_eq!(run.mission.world.weapon_instance(), Some(rifle));
    assert!(!run.mission.world.worn_armor_ids().any(|id| id == rifle));

    // Opening GUN MODS in `;` shows shoulder_strap and holo_sight.
    run.replay(&format!(";{rifle}g")).unwrap();
    assert!(run.menu.gun_mods);
    let mod_rows: Vec<&str> = run
        .menu
        .rows(&run.mission.world, run.mode)
        .into_iter()
        .map(|it| run.mission.world.item_id(it.kind))
        .collect();
    assert!(mod_rows.contains(&"shoulder_strap"), "{mod_rows:?}");
    assert!(mod_rows.contains(&"holo_sight"), "{mod_rows:?}");
    desk.press(Input::Esc, &mut run);

    // Wear directly from wielded via `wear` selector.
    select(&mut desk, &mut run, "wear", rifle);
    desk.press(Input::Enter, &mut run);
    assert_eq!(run.mission.world.weapon_instance(), None);
    assert!(run.mission.world.worn_armor_ids().any(|id| id == rifle));

    // Take off via `take_off` selector, then wear again via item details `W`.
    select(&mut desk, &mut run, "take_off", rifle);
    desk.press(Input::Enter, &mut run);
    assert!(!run.mission.world.worn_armor_ids().any(|id| id == rifle));
    assert_eq!(run.mission.world.weapon_instance(), None);

    inspect(&mut desk, &mut run, rifle);
    desk.press(Input::Char('W'), &mut run);
    assert!(run.mission.world.worn_armor_ids().any(|id| id == rifle));

    // Replay from scratch and roundtrip through a checkpoint.
    let mut replayed = fresh();
    replayed.replay(run.commands()).unwrap();
    assert_same(&run, &replayed, "strapped rifle ui replay");
    let loaded = reload(&run);
    assert_same(&run, &loaded, "strapped rifle ui checkpoint");
}
