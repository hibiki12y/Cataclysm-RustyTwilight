//! The menu of a ledge between two small floors.
use super::*;
use crate::controls::{gear_testing::give, step_key};

fn walk(game: &mut Session<'static>, to: Point) {
    let steps = game.mission.world.walking_route(to).unwrap().steps;
    for step in steps {
        game.key(step_key(step)).unwrap();
    }
    assert_eq!(game.mission.world.player(), to);
}

const GROUND: &str = "frontier/1/0";
const UPPER: &str = "level/1/0/1";
const HERE: Point = Point { x: 1, y: 1 };
const EDGE: Point = Point { x: 2, y: 1 };

/// Two floors of five by three squares. The survivor stands on the upper one,
/// west of a square of open air.
fn balcony(items: &[&str]) -> Session<'static> {
    let mut game = shelter();
    let (data, _) = checkout();
    let floor = |rows: [&str; 3]| {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": rows, "fill_ter": "t_floor", "terrain": {"a": "t_open_air"},
        }))
        .unwrap();
        World::new(spec.build(data).unwrap(), HERE).unwrap()
    };
    let flat = ["....."; 3];
    let mut world = floor(flat);
    world.enable_wave(Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    world.enable_injuries().unwrap();
    let noon = Calendar::new(0, 12, 14).unwrap();
    world.enable_settlement(noon).unwrap();
    for (id, rows) in [(GROUND, flat), (UPPER, [".....", "..a..", "....."])] {
        world.enter_zone(id, Some(floor(rows))).unwrap();
    }
    game.mission.world = world;
    for id in items {
        give(&mut game, id);
    }
    Session::new(game.mission.clone())
}

/// Press a key that changes the floors of the balcony. The autosave after it
/// fails, because no generated map stands behind these small floors.
fn press_across(table: &mut Table, key: char, game: &mut Session<'static>) {
    let key = Input::Char(key);
    let reply = table.send(Command::Press { key }, game);
    assert!(matches!(reply, Reply::Unsaved), "{key:?}: {reply:?}");
}

fn shown(game: &Session, language: Language) -> (String, Vec<(Option<char>, String)>) {
    let list = current(game, language).expect("a menu");
    let rows = list.rows.iter();
    let rows = rows.map(|r| (r.shortcut, r.cells[0].clone())).collect();
    (list.title, rows)
}

/// What: a step onto open air opens BN's menu, and a climb without a way back
/// asks first. Why: `game::prompt_dangerous_tile` calls `iexamine::ledge` in
/// place of the step. How: step east from a balcony, read both languages, leave,
/// refuse the drop, ask again and accept it.
#[test]
fn a_step_onto_open_air_opens_the_menu_of_the_ledge() {
    let mut game = balcony(&[]);
    let key = step_key(Direction::East);
    let before = (
        game.commands().to_owned(),
        game.mission.world.elapsed_moves(),
    );
    let mut table = Table::new(&game);
    table.done(Command::Key { key }, &mut game);
    let (title, rows) = shown(&game, Language::En);
    assert_eq!(title, "There is a ledge here.  What do you want to do?");
    let line = |key, text: &str| (Some(key), text.to_owned());
    assert_eq!(
        rows[..2],
        [line('j', "Jump over."), line('c', "Climb down.")]
    );
    let (title, rows) = shown(&game, Language::Ko);
    assert_eq!(title, "그 앞은 허공입니다. 어떻게 하시겠습니까?");
    assert_eq!(rows[..2], [line('j', "뛰어넘기"), line('c', "내려가기")]);
    table.press(Input::Esc, &mut game);
    assert_eq!(game.mode, Mode::Move);

    table.done(Command::Key { key }, &mut game);
    table.press(Input::Char('c'), &mut game);
    let (title, rows) = shown(&game, Language::En);
    assert!(
        title.starts_with("You probably won't be able to get"),
        "{title}"
    );
    assert_eq!(rows, [line('y', "Yes"), line('n', "No")]);
    table.press(Input::Char('n'), &mut game);
    let after = (
        game.commands().to_owned(),
        game.mission.world.elapsed_moves(),
    );
    assert_eq!((game.mode, after), (Mode::Move, before), "nothing happened");

    table.done(Command::Key { key }, &mut game);
    table.press(Input::Char('c'), &mut game);
    press_across(&mut table, 'y', &mut game);
    let world = &game.mission.world;
    assert_eq!((world.active_zone(), world.player()), (GROUND, EDGE));
    let back = replayed(&game).mission.world;
    let state = |w: &World| (w.active_zone().to_owned(), w.player(), w.elapsed_moves());
    assert_eq!(state(&back), state(world), "played back");
}

/// What: with a grappling hook the climb asks nothing, and the hung rope can
/// be pulled up. Why: BN takes the hook by itself and adds the third line only
/// over furniture that comes off from above. How: climb down, up and pull.
#[test]
fn a_hung_hook_adds_the_line_that_pulls_it_up() {
    let mut game = balcony(&["grapnel"]);
    let key = step_key(Direction::East);
    let mut table = Table::new(&game);
    table.done(Command::Key { key }, &mut game);
    press_across(&mut table, 'c', &mut game);
    let world = &game.mission.world;
    assert_eq!((world.active_zone(), world.player()), (GROUND, EDGE));
    let up = world.work_offers(Worker::Survivor, &Target::Square(HERE));
    let up = up.iter().find(|o| o.job.id == "climb_up").expect("a rope");
    game.begin(work::PANEL.id, up.row(), Deed::Act('.'))
        .unwrap();
    game.cancel();
    assert_eq!(game.mission.world.active_zone(), UPPER);

    walk(&mut game, HERE);
    table.done(Command::Key { key }, &mut game);
    let line = |text: &str| (Some('r'), text.to_owned());
    assert_eq!(
        shown(&game, Language::En).1[2],
        line("Pull up the rope leading up.")
    );
    let ko = &shown(&game, Language::Ko).1[2];
    assert!(ko.1.ends_with("(을)를 들어올리기."), "{ko:?}");
    press_across(&mut table, 'r', &mut game);
    let world = &game.mission.world;
    let hooks = world
        .instances()
        .filter(|it| world.item_id(it.kind) == "grapnel");
    assert_eq!(hooks.count(), 1);
}

/// What: the same menu at the edge of a real roof. Why: there the floors come
/// from the maps of BN and the survivor must see the open air. How: climb the
/// ladder of the evacuation shelter, walk west to the edge and step on.
#[test]
fn the_roof_of_the_shelter_has_a_ledge() {
    let mut game = shelter();
    let world = &game.mission.world;
    let ladder = |p: &Point| {
        let cell = world.map().at(*p);
        cell.is_some_and(|c| c.terrain.flags.contains("GOES_UP"))
    };
    let (width, height) = (world.map().width(), world.map().height());
    let ladder = (0..height)
        .flat_map(|y| (0..width).map(move |x| Point { x, y }))
        .find(ladder)
        .expect("a ladder");
    walk(&mut game, ladder);
    game.key('<').unwrap();
    let edge = std::iter::successors(Some(ladder), |p| p.neighbor(Direction::West))
        .find(|p| {
            let next = p.neighbor(Direction::West).unwrap();
            game.mission.world.map().at(next).unwrap().terrain.id == "t_open_air"
        })
        .expect("an edge");
    walk(&mut game, edge);
    let before = game.commands().to_owned();
    let key = step_key(Direction::West);
    Table::new(&game).done(Command::Key { key }, &mut game);
    let (title, _) = shown(&game, Language::En);
    assert_eq!(title, "There is a ledge here.  What do you want to do?");
    assert_eq!(game.commands(), before);
    let mut table = Table::new(&game);
    assert_same(&reload(&game), &game, "the open menu");
    table.press(Input::Char('c'), &mut game);
    if current(&game, Language::En).is_some() {
        table.press(Input::Char('y'), &mut game);
    }
    let world = &game.mission.world;
    assert_eq!(world.elevation(), 0);
    assert_eq!(Some(world.player()), edge.neighbor(Direction::West));
    assert_same(&reload(&game), &game, "on the ground");
    assert_same(&replayed(&game), &game, "played back");
}
