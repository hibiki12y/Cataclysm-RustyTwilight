use super::*;
use crate::{world::Wave, Action, Calendar, Catalog, MapSpec, Outcome, Posture, Survivor};
use serde_json::json;
use std::{path::Path, sync::OnceLock};

const HERE: Point = Point { x: 5, y: 5 };
const THERE: Point = Point { x: 6, y: 5 };

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

/// Daylight on pavement, with the survivor on `ground` and one creature to
/// the east that fights for them.
fn walk(friend: &str, ground: &str) -> World<'static> {
    walk_in(Wave::CURRENT, friend, ground)
}

fn walk_in(wave: Wave, friend: &str, ground: &str) -> World<'static> {
    let mut rows = vec!["............".to_owned(); 12];
    rows[5].replace_range(5..6, "g");
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows, "fill_ter": "t_pavement", "terrain": {"g": ground}
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), HERE).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_wave(wave).unwrap();
    let noon = Calendar::new(0, 12, 30).unwrap();
    w.enable_senses(noon).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_mobility(0).unwrap();
    w.prepare_traps(42).unwrap();
    w.enable_needs().unwrap();
    w.enable_environment(noon, 42).unwrap();
    w.enable_settlement(noon).unwrap();
    w.enable_lifecycle(42).unwrap();
    w.spawn_monster(THERE, friend).unwrap();
    w.zombies[0].starting_pet = true;
    w
}

fn told(w: &mut World<'_>) -> Vec<FriendMove> {
    let news = w.take_news().into_iter();
    news.filter_map(|n| match n {
        WorldNews::Friend(friend) => Some(friend.how),
        _ => None,
    })
    .collect()
}

/// Nobody was hurt and every creature has a square of its own.
fn unharmed(w: &World<'_>) {
    for (i, m) in w.zombies.iter().enumerate() {
        assert_eq!(m.hp, m.stats.hp);
        assert_ne!(m.position, w.player);
        assert!(w.zombies[..i].iter().all(|o| o.position != m.position));
    }
}

/// A save has to open with the same creatures and moves.
fn reopened(w: &World<'_>, fresh: &World<'static>) -> World<'static> {
    let mut copy = fresh.clone();
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    let state = |w: &World<'_>| {
        let m = &w.zombies[0];
        (m.position, m.hp, m.credit, m.move_debt_hundredths())
    };
    assert_eq!(state(&copy), state(w));
    copy
}

/// A pet in the way must never be hit, however the survivor moves and however
/// old the rules of the game are. Walk, run and crouch into a dog that has no
/// moves left, compare the price with the same step onto an empty square, and
/// open a save made right after the exchange and another one a turn later.
#[test]
fn a_step_into_a_friend_changes_places() {
    let older = ["0.207.0", "0.209.0"].map(|v| Wave::of_release(v).unwrap());
    for wave in older.into_iter().chain([Wave::CURRENT]) {
        for (running, posture) in [
            (false, Posture::Standing),
            (true, Posture::Standing),
            (false, Posture::Crouching),
        ] {
            let mut w = walk_in(wave, "mon_dog", "t_pavement");
            let fresh = w.clone();
            w.set_posture(posture).unwrap();
            if running {
                w.apply(Action::ToggleRun);
            }
            assert_eq!((w.running, w.posture()), (running, posture));
            let mut alone = w.clone();
            alone.zombies.clear();
            assert!(w.step_warning(Direction::East).is_none());
            let start = w.elapsed_moves();
            w.zombies[0].credit = 0;
            assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
            alone.apply(Action::Step(Direction::East));
            assert_eq!(w.elapsed_moves(), alone.elapsed_moves());
            assert!(w.elapsed_moves() > start);
            assert_eq!(w.player(), THERE);
            assert_eq!(told(&mut w), [FriendMove::Displaced]);
            unharmed(&w);
            let mut copy = reopened(&w, &fresh);
            for w in [&mut w, &mut copy] {
                w.apply(Action::Wait);
            }
            assert_eq!(copy.zombies[0].position, w.zombies[0].position);
            unharmed(&w);
            reopened(&w, &fresh);
        }
    }
}

/// Only friends are spared. Take the same step at a dog that is no friend.
#[test]
fn an_enemy_still_takes_the_blow() {
    let mut w = walk("mon_dog", "t_pavement");
    w.zombies[0].starting_pet = false;
    let result = w.apply(Action::Step(Direction::East));
    assert_ne!(result, Outcome::Moved);
    assert_ne!(result, Outcome::Blocked);
    assert_eq!(w.player(), HERE);
    assert!(told(&mut w).is_empty());
}

/// An exchange must not drown a pet, and some allies cannot move at all. Of
/// all creatures only one that BN lets look out for traps keeps off a trap.
/// BN takes the moves of a failed step in every case but that of the turret.
/// The survivor stays, and nobody is hurt.
#[test]
fn a_friend_that_cannot_make_room_stops_the_step() {
    let mut cases = vec![
        ("deep water", walk("mon_dog", "t_water_dp"), true),
        ("turret", walk("mon_turret", "t_pavement"), false),
        ("planted", walk("mon_blood_sacrifice", "t_pavement"), true),
    ];
    let mut trapped = walk("mon_science_bot", "t_pavement");
    trapped.put_trap(HERE, "tr_beartrap");
    assert!(trapped.dangerous_trap(HERE));
    cases.push(("trap", trapped, true));
    let mut narrow = walk("mon_cow", "t_window_open");
    narrow.zombies[0].stats.hp = narrow.zombies[0].hp;
    if narrow
        .gait_cost(&narrow.zombies[0], THERE, HERE, 0)
        .is_none()
    {
        cases.push(("narrow", narrow, true));
    }
    for (name, mut w, paid) in cases {
        let start = w.elapsed_moves();
        let result = w.apply(Action::Step(Direction::East));
        assert_eq!(result, Outcome::Blocked, "{name}");
        assert_eq!(w.elapsed_moves() > start, paid, "{name}");
        assert_eq!(w.player(), HERE, "{name}");
        assert_eq!(w.zombies[0].position, THERE, "{name}");
        assert_eq!(w.fixed_friend(Direction::East).is_some(), !paid, "{name}");
        let stuck: &[_] = if paid { &[FriendMove::Stuck] } else { &[] };
        assert_eq!(told(&mut w), stuck, "{name}");
        unharmed(&w);
    }
}

/// BN `monster::will_move_to` lets a dog walk over a trap, known or not, so
/// the exchange works there too. The trap then has its chance at the dog.
#[test]
fn a_dog_makes_room_even_over_a_trap() {
    let mut w = walk("mon_dog", "t_pavement");
    w.put_trap(HERE, "tr_beartrap");
    assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
    assert_eq!(w.player(), THERE);
    assert_eq!(told(&mut w), [FriendMove::Displaced]);
    assert_eq!(w.zombies[0].position, HERE);
}

/// The square of a friend is as dangerous as an empty one, so BN's question
/// has to come before the exchange. Put a known trap under the dog.
#[test]
fn the_question_looks_at_the_ground_under_a_friend() {
    let mut w = walk("mon_dog", "t_pavement");
    assert!(w.step_warning(Direction::East).is_none());
    w.put_trap(THERE, "tr_beartrap");
    let warning = w.step_warning(Direction::East);
    assert!(matches!(warning, Some(crate::StepWarning::Danger(_))));
}
