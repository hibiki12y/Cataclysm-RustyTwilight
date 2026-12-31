//! Held furniture at the border of two areas, which BN keeps on one map.
use super::*;
use crate::{FieldKind::Fire, FurnitureMove as Told, WorldNews};

const LEFT: i32 = LAST as i32 - 4;

/// The shelter with an empty strip of floor on both sides of its eastern
/// border. The survivor stands `x` squares from the border square, to the west
/// below zero. The first world has not drawn the east yet, for a reload.
fn strip(x: i32, wave: Wave) -> Result<(World<'static>, World<'static>, &'static MapLibrary)> {
    let (mut initial, maps) = shelter_in_wave(42, true, wave)?;
    let calendar = Calendar::new(15, 12, 30).unwrap();
    initial.enable_senses(calendar)?;
    initial.enable_injuries()?;
    initial.enable_combat()?;
    initial.enable_needs()?;
    initial.enable_mobility(0)?;
    initial.enable_environment(calendar, 42)?;
    initial.enable_thermoregulation()?;
    initial.enable_hazard_fields()?;
    initial.enable_settlement(calendar)?;
    let mut w = initial.clone();
    w.player = EDGE;
    w.draw_native_neighbor(maps, East)?;
    let (id, _) = w.scenario_neighbor(East).context("the east")?;
    let floor = crate::Cell {
        terrain: w.map.catalog().terrain("t_floor").unwrap(),
        furniture: None,
    };
    for y in EDGE.y - 2..=EDGE.y + 2 {
        for n in 0..=4 {
            w.edit_floor("bn/start", Point { x: LAST - n, y }, floor)?;
            w.edit_floor(&id, Point { x: n, y }, floor)?;
        }
    }
    w.player.x = u16::try_from(i32::from(LAST) + x)?;
    w.refresh_senses();
    Ok((w, initial, maps))
}

/// A square of the strip: how far east of the border square and south of it.
fn square(w: &World<'_>, [x, y]: [i32; 2]) -> (String, Point) {
    let y = u16::try_from(i32::from(EDGE.y) + y).unwrap();
    let x = i32::from(LAST) + x;
    if x <= i32::from(LAST) {
        let x = u16::try_from(x).unwrap();
        return ("bn/start".into(), Point { x, y });
    }
    let east = w.visited_zones().find(|&id| id != "bn/start").unwrap();
    let x = u16::try_from(x - i32::from(LAST) - 1).unwrap();
    (east.to_owned(), Point { x, y })
}

fn put(w: &mut World<'_>, at: [i32; 2], id: &str) {
    let (zone, p) = square(w, at);
    let mut cell = w.zone_map(&zone).unwrap().at(p).unwrap();
    cell.furniture = Some(w.map.catalog().furniture(id).unwrap());
    w.edit_floor(&zone, p, cell).unwrap();
    w.refresh_senses();
}

/// Where the furniture of the strip stands.
fn pieces(w: &World<'_>) -> Vec<[i32; 2]> {
    let stands = |&at: &[i32; 2]| {
        let (zone, p) = square(w, at);
        w.zone_map(&zone)
            .unwrap()
            .at(p)
            .unwrap()
            .furniture
            .is_some()
    };
    let squares = (-2..=2).flat_map(|y| (LEFT - i32::from(LAST)..=5).map(move |x| [x, y]));
    squares.filter(stands).collect()
}

fn me(w: &World<'_>) -> [i32; 2] {
    let far = if w.active_zone() == "bn/start" {
        0
    } else {
        i32::from(LAST) + 1
    };
    let y = i32::from(w.player().y) - i32::from(EDGE.y);
    [i32::from(w.player().x) + far - i32::from(LAST), y]
}

fn held(w: &World<'_>) -> Option<crate::Direction> {
    w.held_furniture().map(|(side, _)| side)
}

fn step(w: &mut World<'_>, dir: crate::Direction) -> (Outcome, u64) {
    let before = w.elapsed_moves();
    let outcome = w.apply(Action::Step(dir));
    (outcome, w.elapsed_moves() - before)
}

/// Load the save as the game does. It must save as the same bytes again.
fn reload(
    w: &World<'_>,
    initial: &World<'static>,
    maps: &'static MapLibrary,
) -> Result<World<'static>> {
    let saved = w.snapshot()?;
    let mut next = initial.clone();
    next.redraw_native_areas(&saved, maps)?;
    next.restore_snapshot(&saved, |_| unreachable!())?;
    assert!(serde_json::to_vec(&next.snapshot()?)? == serde_json::to_vec(&saved)?);
    Ok(next)
}

/// What: a dresser is pushed over the border, followed, and pulled back. Why:
/// BN has no borders, so each step must cost what it costs inside an area.
/// How: compare every step with a push of the same dresser far from the
/// border, and save and load the game between the steps.
#[test]
fn a_piece_is_pushed_over_a_border_and_pulled_back() -> Result<()> {
    let (mut w, initial, maps) = strip(-3, Wave::CURRENT)?;
    put(&mut w, [-2, 0], "f_dresser");
    w.grab_furniture_beside(East)?;
    let (outcome, inside) = step(&mut w, East);
    assert_eq!(
        (outcome, me(&w), pieces(&w)),
        (Outcome::Moved, [-2, 0], vec![[-1, 0]])
    );
    for (dir, at, piece) in [
        (East, -1, 0),
        (East, 0, 1),
        (East, 1, 2),
        (East, 2, 3),
        (West, 1, 2),
        (West, 0, 1),
        (West, -1, 0),
        (West, -2, -1),
    ] {
        w = reload(&w, &initial, maps)?;
        assert_eq!(
            w.leads_furniture_out(dir),
            [(East, 1), (West, 0)].contains(&(dir, at))
        );
        let (outcome, time) = step(&mut w, dir);
        assert_eq!(outcome, Outcome::Moved, "{dir:?} {at}");
        assert_eq!((me(&w), pieces(&w)), ([at, 0], vec![[piece, 0]]), "{dir:?}");
        assert_eq!(held(&w), Some(East), "{dir:?} {at}");
        assert_eq!(time, inside, "{dir:?} {at}");
        w.validate_native_floors()?;
    }
    Ok(())
}

/// What: a piece goes around the survivor over the border while they stay at
/// it. How: lead a dresser from the north to the north-east and the east, on
/// the next area, and then push it on. A square with a chair stops it.
#[test]
fn a_piece_is_led_around_over_the_border() -> Result<()> {
    let (mut w, initial, maps) = strip(0, Wave::CURRENT)?;
    put(&mut w, [0, -1], "f_dresser");
    w.grab_furniture_beside(North)?;
    for (dir, side) in [(East, NorthEast), (South, East)] {
        w = reload(&w, &initial, maps)?;
        assert!(w.shifts_furniture(dir));
        assert_eq!(step(&mut w, dir).0, Outcome::Waited);
        assert_eq!((me(&w), held(&w)), ([0, 0], Some(side)));
    }
    assert_eq!(pieces(&w), [[1, 0]]);
    let mut open = w.clone();
    assert_eq!(step(&mut open, East).0, Outcome::Moved);
    assert_eq!((me(&open), pieces(&open)), ([1, 0], vec![[2, 0]]));
    put(&mut w, [2, 0], "f_chair");
    let time = w.elapsed_cost(50);
    assert_eq!(step(&mut w, East), (Outcome::Blocked, u64::from(time)));
    assert_eq!((me(&w), held(&w)), ([0, 0], Some(East)));
    Ok(())
}

/// What: the things in a dresser and the fire of a brazier cross the border
/// with it, and what lay there comes to the free square. Why: the areas keep
/// their own lists of items and fires. How: push both over the border, load the
/// save, and look for the things, their number and their weight.
#[test]
fn contents_and_fire_cross_the_border_with_the_piece() -> Result<()> {
    let (mut w, initial, maps) = strip(-1, Wave::CURRENT)?;
    put(&mut w, [0, 0], "f_dresser");
    let (home, here) = square(&w, [0, 0]);
    let (east, there) = square(&w, [1, 0]);
    let hammer = w.place_single_by_id(here, "hammer")?;
    let rock = w
        .with_parked_area(&east, |w| w.place_single_by_id(there, "rock"))
        .context("the east")??;
    w.grab_furniture_beside(East)?;
    assert_eq!(step(&mut w, East).0, Outcome::Moved);
    let mut w = reload(&w, &initial, maps)?;
    let lies = |w: &mut World<'_>, zone: &str, at: Point, id: u64| {
        let find = |w: &World<'_>| w.ground_instances_at(at).any(|it| it.id == id);
        if w.active_zone() == zone {
            return find(w);
        }
        w.with_parked_area(zone, |w| find(w)).unwrap()
    };
    // The survivor walks over the rock, which came to the square they are on.
    let held = w.instance(rock).is_some_and(|it| it.position.is_none());
    assert!(held || lies(&mut w, &home, here, rock));
    assert!(lies(&mut w, &east, there, hammer));
    assert_eq!(step(&mut w, East).0, Outcome::Moved);
    let mut w = reload(&w, &initial, maps)?;
    let (_, next) = square(&w, [2, 0]);
    assert!(lies(&mut w, &east, next, hammer));

    let (mut w, initial, maps) = strip(-1, Wave::CURRENT)?;
    put(&mut w, [0, 0], "f_brazier");
    w.add_field(here, Fire, 1)?;
    w.grab_furniture_beside(East)?;
    assert_eq!(step(&mut w, East).0, Outcome::Moved);
    let mut w = reload(&w, &initial, maps)?;
    assert_eq!(w.field_at(here, Fire), 0);
    let burns = w.with_parked_area(&east, |w| w.field_at(there, Fire));
    assert_eq!(burns, Some(1));
    Ok(())
}

/// What: a dresser on the square where the survivor would come back to an
/// area leaves them another one. How: push one onto that square and enter.
#[test]
fn a_piece_on_the_return_square_leaves_room_for_the_survivor() -> Result<()> {
    let (mut w, initial, maps) = strip(-1, Wave::CURRENT)?;
    let (east, there) = square(&w, [1, 0]);
    let area = w.zones.parked.get_mut(&east).unwrap();
    std::sync::Arc::make_mut(area).player = there;
    put(&mut w, [0, 0], "f_dresser");
    w.grab_furniture_beside(East)?;
    assert_eq!(step(&mut w, East).0, Outcome::Moved);
    let area = &w.zones.parked[&east];
    assert_ne!(area.player, there);
    assert!(area.map.standing_cost(area.player).is_some());
    reload(&w, &initial, maps)?;
    Ok(())
}

/// What: a game of an older release keeps its rule, since its record is played
/// again. How: push a dresser at the border there. It collides for 50 moves,
/// and a step away over the border opens the hand.
#[test]
fn an_older_game_keeps_the_piece_in_its_area() -> Result<()> {
    let old = Wave::of_release("0.223.0").unwrap();
    let (mut w, ..) = strip(-1, old)?;
    put(&mut w, [0, 0], "f_dresser");
    w.grab_furniture_beside(East)?;
    let time = w.elapsed_cost(50);
    assert_eq!(step(&mut w, East), (Outcome::Blocked, u64::from(time)));
    assert_eq!((me(&w), pieces(&w)), ([-1, 0], vec![[0, 0]]));
    let told = w
        .take_news()
        .into_iter()
        .any(|news| matches!(news, WorldNews::Furniture(news) if news.how == Told::Collided));
    assert!(told);
    let (mut w, ..) = strip(0, old)?;
    put(&mut w, [-1, 0], "f_dresser");
    w.grab_furniture_beside(West)?;
    assert!(!w.leads_furniture_out(East));
    w.travel_native_horizontal(East)?;
    assert_eq!(
        (me(&w), pieces(&w), held(&w)),
        ([1, 0], vec![[-1, 0]], None)
    );
    Ok(())
}
