//! A martial arts manual beside an enemy that never moves and never strikes.
//! Something stops the reading each second, and BN's answer `No` goes on.

use crt_core::{Action, Calendar, Catalog, MapSpec, Point, Survivor, Wave, World};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

const HERE: Point = Point { x: 0, y: 0 };
const NEAR: Point = Point { x: 4, y: 0 };
const BOOK: &str = "manual_karate";

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&root).unwrap()
    })
}

/// A survivor at noon with a manual in the bag. `watched`: the enemy is there.
fn reader(wave: Wave, watched: bool) -> (World<'static>, u64) {
    let spec = json!({"rows": ["......"], "fill_ter": "t_dirt"});
    let spec: MapSpec = serde_json::from_value(spec).unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), HERE).unwrap();
    w.seed_combat(7);
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
        .unwrap();
    w.enable_martial_arts(0, &[]).unwrap();
    let book = w.give_starting_item(data().item_kind(BOOK).unwrap());
    if watched {
        w.spawn_monster(NEAR, "debug_mon").unwrap();
    }
    (w, book.unwrap())
}

fn saved(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// What: a chapter that something stops each second ends after the same time
/// as one in peace, and only its end teaches the style.
/// Why: the first disturbance threw the whole chapter away, although BN lets
/// the reader go on.
/// How: answer `No` until the end, save a game on the way and compare the
/// clocks.
#[test]
fn a_disturbed_chapter_goes_on_where_it_stopped() {
    let (mut calm, book) = reader(Wave::CURRENT, false);
    let start = calm.elapsed_moves();
    assert!(calm.study_martial_manual(book).unwrap());
    let whole = calm.elapsed_moves() - start;

    let (fresh, book) = reader(Wave::CURRENT, true);
    let mut w = fresh.clone();
    assert!(!w.study_martial_manual(book).unwrap());
    let mut stops = 0;
    loop {
        let rest = w.take_disturbed().expect("a rest of the chapter");
        assert!(w.take_disturbed().is_none(), "only one question");
        stops += 1;
        if stops == 3 {
            // The question keeps the rest as text, and the world saves alone.
            let text = serde_json::to_string(&rest).unwrap();
            let state = serde_json::from_value(saved(&w)).unwrap();
            let mut again = fresh.clone();
            again
                .restore_snapshot(&state, |_| unreachable!("one zone"))
                .unwrap();
            assert_eq!(saved(&again), saved(&w));
            assert!(again.can_go_on(&serde_json::from_str(&text).unwrap()));
            w = again;
        }
        let known = w.known_styles().count();
        let report = w.read_on(&rest).unwrap();
        assert_eq!(report.moves, w.elapsed_moves() - start);
        assert_eq!(report.experience, None);
        assert_eq!(
            w.known_styles().count() - known,
            usize::from(report.complete)
        );
        if report.complete {
            break;
        }
    }
    assert!(stops > 100, "{stops} stops");
    assert_eq!(w.elapsed_moves() - start, whole);
    // The save checks the time of every manual that taught a style.
    let state = serde_json::from_value(saved(&w)).unwrap();
    let mut again = fresh;
    again
        .restore_snapshot(&state, |_| unreachable!("one zone"))
        .unwrap();
    assert_eq!(saved(&again), saved(&w));
}

/// What: the rest is void once other time has passed or the book is gone.
/// Why: otherwise a wait could count as reading.
/// How: wait a turn, and drop the book, before the answer.
#[test]
fn other_time_or_a_lost_book_ends_the_chapter() {
    let (mut w, book) = reader(Wave::CURRENT, true);
    assert!(!w.study_martial_manual(book).unwrap());
    let rest = w.take_disturbed().unwrap();
    let mut dropped = w.clone();
    dropped.apply(Action::Drop {
        id: book,
        count: 1,
        position: HERE,
    });
    assert!(!dropped.can_go_on(&rest));
    assert!(dropped.read_on(&rest).is_err());

    w.apply(Action::Wait);
    assert!(!w.can_go_on(&rest));
    let before = saved(&w);
    assert!(w.read_on(&rest).is_err());
    assert_eq!(saved(&w), before);
}

/// What: a chapter that the reader gave up goes on when the book is opened
/// again, also from a save.
/// Why: BN keeps the reading in its backlog.
/// How: stop, wait, save, open the book again and add up the time.
#[test]
fn a_chapter_given_up_is_taken_up_again() {
    let (mut calm, book) = reader(Wave::CURRENT, false);
    let start = calm.elapsed_moves();
    assert!(calm.study_martial_manual(book).unwrap());
    let whole = calm.elapsed_moves() - start;

    let (fresh, book) = reader(Wave::CURRENT, true);
    let mut w = fresh.clone();
    let start = w.elapsed_moves();
    assert!(!w.study_martial_manual(book).unwrap());
    let first = w.elapsed_moves() - start;
    w.apply(Action::Wait);
    let state = serde_json::from_value(saved(&w)).unwrap();
    let mut w = fresh;
    w.restore_snapshot(&state, |_| unreachable!("one zone"))
        .unwrap();
    let again = w.elapsed_moves();
    let mut learned = w.study_martial_manual(book).unwrap();
    while let Some(rest) = w.take_disturbed() {
        learned = w.read_on(&rest).unwrap().complete;
    }
    assert!(learned);
    assert_eq!(first + w.elapsed_moves() - again, whole);
}

/// What: a game of an earlier release loses the chapter as before.
/// Why: its rules stay.
/// How: read beside the same enemy with the rules of 0.215.0.
#[test]
fn an_older_game_keeps_no_rest_of_a_chapter() {
    let (mut w, book) = reader(Wave::of_release("0.215.0").unwrap(), true);
    assert!(!w.study_martial_manual(book).unwrap());
    assert!(w.take_disturbed().is_none());
}
