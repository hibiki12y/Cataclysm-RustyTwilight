//! Transfers beside the zombies of a cemetery by day, where saves and replays
//! work as in a real game.
use crt_core::{Direction, Point, Wave};

use super::*;
use crate::{
    client::tests::{assert_same, Table},
    controls::{
        gear_testing::{check_frames, give, reload, surrounded},
        transfer::place_row,
    },
    mission::CampaignRules,
    view::panels::current,
};
use crt_core::TransferPlace as Place;

mod books;
mod salvage;
mod vehicles;

const RAGS: usize = 30;

/// A survivor with rags in the bag, which take many turns to move.
fn ragged(rules: CampaignRules) -> (Session<'static>, Vec<u64>) {
    let mut game = surrounded(rules);
    let ids = (0..RAGS).map(|_| give(&mut game, "rag")).collect();
    (reload(&game), ids)
}

/// A survivor beside a free square with that many of one thing.
fn littered(kind: &str) -> (Session<'static>, Vec<u64>, Direction, Point) {
    let mut game = surrounded(Default::default());
    let world = &mut game.mission.world;
    let here = world.player();
    let free = |dir: &Direction| {
        let at = here.neighbor(*dir).unwrap();
        world.map().standing_cost(at).is_some()
            && world.monsters().iter().all(|m| m.position != at)
            && world
                .check_transfer(Place::Ground(at), Place::Ground(here))
                .is_ok()
    };
    let dir = Direction::ALL.into_iter().find(free).unwrap();
    let at = here.neighbor(dir).unwrap();
    let ids = (0..RAGS).map(|_| world.place_single_by_id(at, kind).unwrap());
    let ids = ids.collect();
    (reload(&game), ids, dir, at)
}

fn title(game: &Session, language: Language) -> Option<String> {
    let list = current(game, language).filter(|_| game.panel.id == PANEL.id);
    list.map(|list| list.title)
}

/// Press a key of the open list.
fn press(table: &mut Table, game: &mut Session<'static>, key: char) {
    let list = current(game, Language::En).unwrap();
    let action = list.actions.into_iter().find(|it| it.key == Some(key));
    table.done(action.expect("an action").pick, game);
}

/// Move all rags out of one pane of the transfer list, with the keys that
/// choose this pane first.
fn move_rags(game: &mut Session<'static>, pane: &str) -> Table {
    let mut table = Table::new(game);
    let id = "transfer".into();
    table.done(Command::Panel { id }, game);
    for key in pane.chars() {
        press(&mut table, game, key);
    }
    table.press(Input::Char('/'), game);
    let text = "rag".into();
    table.done(Command::Text { text }, game);
    table.press(Input::Enter, game);
    press(&mut table, game, 'g');
    table
}

/// Send all rags of the bag to the floor.
fn drop_all(game: &mut Session<'static>) -> Table {
    move_rags(game, "l")
}

fn lying(game: &Session, ids: &[u64], at: Point) -> usize {
    let world = &game.mission.world;
    let there = |&&id: &&u64| world.instance(id).is_some_and(|it| it.position == Some(at));
    ids.iter().filter(there).count()
}

fn carried(game: &Session, ids: &[u64]) -> usize {
    let world = &game.mission.world;
    let held = |&&id: &&u64| world.instance(id).is_some_and(|it| it.position.is_none());
    ids.iter().filter(held).count()
}

fn told(game: &Session) -> Vec<String> {
    let rows = game.history.rows();
    rows.map(|(_, entry)| entry.message.text(Language::En).to_owned())
        .collect()
}

/// Answer No until the work is done.
fn go_on(table: &mut Table, game: &mut Session<'static>, stop: &str) {
    for _ in 0..200 {
        let Some(title) = title(game, Language::En) else {
            return;
        };
        assert!(title.ends_with(&format!(" Stop {stop}?")), "{title}");
        table.press(Input::Char('n'), game);
    }
    panic!("it never ends");
}

/// What: a long drop asks whether to stop, and No finishes it without a new
/// start. Why: it ended after a few items with only "Interrupted.", where BN
/// asks. How: drop thirty rags among zombies, reload the open question, answer
/// No each time, and compare the end with a replay of the same commands.
#[test]
fn no_finishes_a_disturbed_drop() {
    let (mut game, rags) = ragged(Default::default());
    let mut copy = reload(&game);
    let begun = game.commands().len();
    let here = game.mission.world.player();
    drop_all(&mut game);
    let asked = [Language::En, Language::Ko].map(|language| title(&game, language).unwrap());
    // More than one kind of zombie comes into sight, far away.
    let words = [
        "Monsters spotted! Stop dropping?",
        "괴물 발견! 내려놓기(을)를 멈춥니까?",
    ];
    assert_eq!(asked, words);
    check_frames(&game, |language| {
        title(&game, language).into_iter().collect()
    });
    let moved = lying(&game, &rags, here);
    assert!(moved > 0 && moved < RAGS, "{moved}");
    assert_eq!(moved + carried(&game, &rags), RAGS);

    let mut game = reload(&game);
    assert_eq!(title(&game, Language::Ko).as_ref(), Some(&asked[1]));
    go_on(&mut Table::new(&game), &mut game, "dropping");
    assert_eq!(lying(&game, &rags, here), RAGS);
    let sums = told(&game);
    let sum = format!("Moved {RAGS} to ");
    assert_eq!(sums.iter().filter(|line| line.starts_with(&sum)).count(), 1);
    assert!(
        sums.iter().all(|line| !line.contains("Interrupted")),
        "{sums:?}"
    );

    copy.replay(&game.commands()[begun..]).unwrap();
    assert_same(&copy, &game, "played back");
}

/// What: Yes and the manager keep what has moved, leave the rest in the bag and
/// name the zombie. Why: "Interrupted." told nobody what came. How: give both
/// answers to copies of one question and read the last message.
#[test]
fn yes_keeps_what_has_moved_and_names_the_cause() {
    let (mut game, rags) = ragged(Default::default());
    let here = game.mission.world.player();
    drop_all(&mut game);
    let moved = lying(&game, &rags, here);
    let now = game.mission.world.elapsed_moves();
    let reason = game.scenario_controls.interrupted.clone().unwrap().reason;
    for (key, panel) in [('y', None), ('m', Some(MANAGER_PANEL.id))] {
        let mut game = reload(&game);
        Table::new(&game).press(Input::Char(key), &mut game);
        assert_eq!(game.panel().map(|menu| menu.id.as_str()), panel, "{key}");
        assert_eq!(game.scenario_controls.interrupted, None);
        assert_eq!(game.mission.world.elapsed_moves(), now);
        assert_eq!(lying(&game, &rags, here), moved);
        assert_eq!(carried(&game, &rags), RAGS - moved);
        let last = told(&game).remove(0);
        let told = format!("Moved {moved}, left {}. ", RAGS - moved);
        assert_eq!(last, told + reason.text(Language::En));
    }
}

/// What: Ignore asks no more about the same kind of danger, and neither does a
/// kind that the manager has turned off. Why: a zombie next door would ask
/// after each rag. How: compare how many questions of the same kind come.
#[test]
fn ignored_dangers_do_not_ask_again() {
    let (mut game, rags) = ragged(Default::default());
    let mut quiet = reload(&game);
    drop_all(&mut game);
    let mut table = Table::new(&game);
    let mut kinds = BTreeSet::new();
    while let Some(stopped) = game.scenario_controls.interrupted.clone() {
        assert!(kinds.insert(stopped.kind), "{:?} again", stopped.kind);
        table.press(Input::Char('i'), &mut game);
    }
    let left = carried(&game, &rags);
    assert!(left == 0 || game.mission.world.hp() == 0, "{left}");

    quiet.scenario_controls.ignored_distractions = Distraction::ALL.into();
    drop_all(&mut quiet);
    assert_eq!(title(&quiet, Language::En), None);
    assert_eq!(carried(&quiet, &rags), left);
}

/// What: a game of wave 3 still stops with its old words and no question. Why:
/// a started game keeps its rules. How: drop the same rags under wave 3.
#[test]
fn an_older_game_stops_its_transfer_as_before() {
    let (mut game, rags) = ragged(CampaignRules::Wave(Wave::of_release("0.210.0").unwrap()));
    drop_all(&mut game);
    assert_eq!(game.scenario_controls.interrupted, None);
    assert!(carried(&game, &rags) > 0);
    let last = told(&game).remove(0);
    assert!(last.ends_with("Interrupted."), "{last}");
}

/// What: moves into the bag and between squares ask with their own verbs. Why:
/// BN has an activity for each. How: take rags from the floor and push them to
/// the next square, and go on to the end of both.
#[test]
fn each_direction_has_the_verb_of_its_activity() {
    let (mut game, rags, dir, _) = littered("rag");
    let mut push = reload(&game);
    let digit = crate::controls::step_key(dir);
    // The panes start with the floor and the bag.
    let mut table = move_rags(&mut game, &digit.to_string());
    assert!(title(&game, Language::En).is_some());
    go_on(&mut table, &mut game, "picking up");
    assert_eq!(carried(&game, &rags), RAGS);

    let here = push.mission.world.player();
    let mut table = move_rags(&mut push, &format!("l{digit}"));
    assert!(title(&push, Language::En).is_some());
    go_on(&mut table, &mut push, "moving items");
    assert_eq!(lying(&push, &rags, here), RAGS);
}

/// What: cargo of a vehicle takes part too. Why: it is a place of its own next
/// to the ground of its square. How: put the rags into a cart and take them out
/// again, with a save at each question.
#[test]
fn cargo_moves_ask_as_well() {
    let (mut game, _, dir, at) = littered("rock");
    let rags: Vec<_> = (0..RAGS).map(|_| give(&mut game, "rag")).collect();
    let world = &mut game.mission.world;
    let cart = world.spawn_vehicle("shopping_cart", at, crt_core::Direction::East, 0);
    cart.unwrap();
    let mut game = reload(&game);
    let aboard = |game: &Session| {
        let world = &game.mission.world;
        rags.iter()
            .filter(|&&id| world.cargo_item(id).is_some())
            .count()
    };
    let digit = crate::controls::step_key(dir);
    // The pane shows the rocks on the ground until the cart holds something.
    let mut table = move_rags(&mut game, &format!("{digit}vl"));
    let mut game = reload(&game);
    assert!((1..RAGS).contains(&aboard(&game)));
    go_on(&mut table, &mut game, "dropping");
    assert_eq!(aboard(&game), RAGS);

    let mut table = move_rags(&mut game, &digit.to_string());
    assert!(title(&game, Language::En).is_some());
    let mut game = reload(&game);
    go_on(&mut table, &mut game, "picking up");
    assert_eq!(carried(&game, &rags), RAGS);
}

/// Mark all rags of a list that has them in one line, and confirm.
fn confirm_list(game: &mut Session<'static>, keys: &[Command]) -> Table {
    let mut table = Table::new(game);
    for command in keys {
        table.done(command.clone(), game);
    }
    table.press(Input::Enter, game);
    table
}

fn action(id: &str) -> Command {
    Command::Action { id: id.into() }
}

/// Confirm a list, answer No to the end in a loaded copy and play the recorded
/// items back. Yes says how many stay. `done` counts what has moved.
fn check_list(
    game: &mut Session<'static>,
    keys: &[Command],
    stop: &str,
    done: impl Fn(&Session) -> usize,
) {
    let mut copy = Box::new(reload(game));
    let begun = game.commands().len();
    confirm_list(game, keys);
    let asked = title(game, Language::En).expect("a question");
    let part = done(game);
    assert!(part > 0 && part < RAGS, "{part}");

    let mut again = Box::new(reload(game));
    assert_eq!(title(&again, Language::En).as_ref(), Some(&asked));
    go_on(&mut Table::new(&again), &mut again, stop);
    assert_eq!(done(&again), RAGS);
    copy.replay(&again.commands()[begun..]).unwrap();
    assert_same(&copy, &again, stop);

    Table::new(game).press(Input::Char('y'), game);
    assert_eq!((game.mode, done(game)), (Mode::Move, part));
    let last = told(game).remove(0);
    let left = format!("Left {}. ", RAGS - part);
    assert!(last.starts_with(&left), "{last}");
    let reason = asked.split_once(" Stop ").unwrap().0;
    assert!(last.ends_with(reason), "{last}");
}

/// What: the drop list asks as well, before the next item, and the question
/// survives a save. Why: it records each item as a command of its own and used
/// to end without a word. How: [`check_list`] with rags of the bag.
#[test]
fn the_drop_list_asks_between_its_items() {
    let (mut game, rags) = ragged(Default::default());
    let here = game.mission.world.player();
    let keys = [
        action("drop"),
        action(&format!("inventory/drop/{}/mark", rags[0])),
    ];
    let done = |game: &Session| lying(game, &rags, here);
    check_list(&mut game, &keys, "dropping", done);
}

/// What: the same for the pickup list. Why: it has its own loop over the items.
/// How: [`check_list`] with spoons, because a pile of rags moves at once.
#[test]
fn the_pickup_list_asks_between_its_items() {
    let (mut game, spoons, dir, _) = littered("spoon");
    let key = crate::controls::step_key(dir);
    let keys = [
        action("pickup_manual"),
        Command::Key { key },
        action(&format!("pickup/toggle/{}", spoons[0])),
    ];
    let done = |game: &Session| carried(game, &spoons);
    check_list(&mut game, &keys, "picking up", done);
}

/// What: a game opens after time has passed over a question that nobody
/// answered. Why: its list named items that were no longer in reach, and the
/// save check refused the game for good. How: stop a pickup, leave the question
/// as played back keys do, step onto the items and load the game.
#[test]
fn an_old_question_does_not_lose_the_game() {
    let (mut game, spoons, dir, at) = littered("spoon");
    let key = crate::controls::step_key(dir);
    let keys = [
        action("pickup_manual"),
        Command::Key { key },
        action(&format!("pickup/toggle/{}", spoons[0])),
    ];
    confirm_list(&mut game, &keys);
    assert!(title(&game, Language::En).is_some());
    game.cancel();
    game.mission.world.apply(crt_core::Action::Step(dir));
    assert_eq!(game.mission.world.player(), at);
    assert!(game.scenario_controls.interrupted.is_some());
    assert_eq!(title(&reload(&game), Language::En), None);
}

/// What: a step with a haul asks about the items that have not come yet. Why:
/// the rest stayed behind with a bare count. How: drag planks one square, answer
/// No until all are here, and Yes on a copy, which leaves them there.
#[test]
fn a_disturbed_haul_asks_about_the_rest() {
    let (mut game, planks, dir, from) = littered("2x4");
    // The survivor would pick them up on the way.
    let world = &mut game.mission.world;
    world.set_auto_pickup_enabled(false).unwrap();
    let back = game.mission.world.player();
    let mut table = Table::new(&game);
    // Safe mode would hold back the steps.
    let id = "safemode".into();
    table.done(Command::Action { id }, &mut game);
    let step = Input::Char(crate::controls::step_key(dir));
    table.press(step, &mut game);
    assert_eq!(game.mission.world.player(), from);
    let id = "transfer".into();
    table.done(Command::Panel { id }, &mut game);
    let row = place_row(&game.mission.world, Place::Ground(from));
    let toggled = game.perform(&crate::controls::transfer::PANEL, row, Deed::Act('h'));
    assert_eq!(toggled.unwrap(), Step::Changed);
    game.cancel();
    let mut copy = reload(&game);
    let begun = game.commands().len();
    let mut table = Table::new(&game);
    let route = game.mission.world.walking_route(back).unwrap();
    let step = Input::Char(crate::controls::step_key(route.steps[0]));
    table.press(step, &mut game);
    let here = game.mission.world.player();
    assert_ne!(here, from);
    assert!(title(&game, Language::En).is_some(), "{:?}", told(&game));
    let part = lying(&game, &planks, here);
    assert!(part > 0 && part < RAGS, "{part}");

    let mut game = reload(&game);
    let mut stopped = reload(&game);
    Table::new(&stopped).press(Input::Char('y'), &mut stopped);
    assert_eq!(lying(&stopped, &planks, from), RAGS - part);
    let last = told(&stopped).remove(0);
    assert!(
        last.starts_with(&format!("Left {}. ", RAGS - part)),
        "{last}"
    );

    go_on(&mut Table::new(&game), &mut game, "moving items");
    assert_eq!(lying(&game, &planks, here), RAGS);
    copy.replay(&game.commands()[begun..]).unwrap();
    assert_same(&copy, &game, "played back");
}

/// What: an enemy that the survivor cannot see neither stops a transfer nor
/// shows up in a question. Why: a question must not give away what is hidden.
/// How: drop rags in a closed shelter with a zombie behind its wall.
#[test]
fn a_hidden_enemy_asks_nothing() {
    let mut game = crate::client::tests::shelter();
    let rags: Vec<_> = (0..RAGS).map(|_| give(&mut game, "rag")).collect();
    let world = &mut game.mission.world;
    let here = world.player();
    let far = |at: &Point| at.x.abs_diff(here.x).max(at.y.abs_diff(here.y));
    let around = (0..=40).flat_map(|y| (0..=40).map(move |x| [x, y]));
    let around = around.map(|[x, y]| Point {
        x: here.x + x - 20,
        y: here.y + y - 20,
    });
    // Keep the spawned zombie at least 8 squares away behind a 2-tile unseen
    // buffer so it cannot step into sight around a shelter corner during the
    // 30-rag drop (Wave 32 shifts the shelter orientation for seed 42).
    let mut hidden: Vec<_> = around
        .filter(|&at| {
            far(&at) >= 8
                && (-2i16..=2).all(|dy| {
                    (-2i16..=2).all(|dx| {
                        matches!(
                            (at.x.checked_add_signed(dx), at.y.checked_add_signed(dy)),
                            (Some(x), Some(y)) if !world.can_see(Point { x, y })
                        )
                    })
                })
        })
        .collect();
    hidden.sort_by_key(far);
    let mut hidden = hidden.into_iter();
    let there = hidden.find(|&at| world.spawn_monster(at, "mon_zombie").is_ok());
    assert!(far(&there.unwrap()) < 15, "{there:?}");
    drop_all(&mut game);
    let world = &game.mission.world;
    let mut monsters = world.monsters().iter();
    assert!(monsters.all(|m| !world.can_see_monster(m)));
    assert_eq!(title(&game, Language::En), None);
    assert_eq!(lying(&game, &rags, here), RAGS);
}

/// What: the Distractions manager lists all 8 BN toggles in exact order in
/// English and Korean and persists toggles of Conversation, Asthma, and
/// Weather change across save/reload. Why: #302 omitted the last three rows.
/// How: open `distractions`, verify names, toggle rows 6..=8, and reload.
#[test]
fn manager_lists_all_eight_bn_distractions_and_persists_toggles() {
    let mut game = crate::client::tests::shelter();
    game.open_panel(MANAGER_PANEL.id).unwrap();
    let names = |game: &Session, lang| {
        current(game, lang)
            .unwrap()
            .rows
            .into_iter()
            .map(|r| r.cells[0].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names(&game, Language::En),
        vec![
            "Noise",
            "Pain",
            "Attacked",
            "Hostile Spotted",
            "Hostile Dangerously Close",
            "Conversation",
            "Asthma",
            "Weather change",
        ]
    );
    assert_eq!(
        names(&game, Language::Ko),
        vec![
            "소음",
            "고통",
            "공격받음",
            "적대적 개체 확인됨",
            "적대적 개체 접근",
            "대화",
            "천식",
            "날씨 변화",
        ]
    );
    for row in [6, 7, 8] {
        assert_eq!(
            game.perform(&MANAGER_PANEL, row, Deed::Act('.')).unwrap(),
            Step::Changed
        );
    }
    let expected: BTreeSet<_> = [TalkedTo, Asthma, WeatherChange].into();
    assert_eq!(game.scenario_controls.ignored_distractions, expected);
    let restored = reload(&game);
    assert_eq!(restored.scenario_controls.ignored_distractions, expected);
}
