//! Zombie slaves and the slaughter of them (`gates::ZOMBIE_THRALLS`): BN's
//! `enzlave_actor`, `make_zlave_finish` and `monexamine::kill_zslave`.
use crt_core::{
    character::CharacterProfile,
    work::{Offer, Target, WorkEnd, Worker},
    Action, Catalog, Direction, MapSpec, MonsterAttitude, Outcome, PetBagAction, Point, Survivor,
    Wave, World, Zlave,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

const HOUR: u32 = 360_000;
const JOB: &str = "make_zombie_slave";

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn empty() -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": ["        ", "        ", "        "], "fill_ter": "t_dirt"
    }))
    .unwrap();
    World::new(spec.build(data()).unwrap(), p(1, 1)).unwrap()
}

#[derive(Clone, Copy)]
struct Hands {
    wave: Wave,
    survival: u8,
    firstaid: u8,
    seed: u64,
}

const SKILLED: Hands = Hands {
    wave: Wave::CURRENT,
    survival: 10,
    firstaid: 10,
    seed: 3,
};

fn world(hands: Hands, items: &[&str]) -> World<'static> {
    let mut w = empty();
    w.enable_wave(hands.wave).unwrap();
    let survivor = Survivor::new(data());
    w.set_survivor(survivor).unwrap();
    let mut profile = CharacterProfile::valley(survivor, 15);
    profile.skills.insert("survival".into(), hands.survival);
    profile.skills.insert("firstaid".into(), hands.firstaid);
    w.enable_training(&profile).unwrap();
    w.enable_lifecycle(hands.seed).unwrap();
    w.enable_mobility(0).unwrap();
    for item in items {
        w.give_starting_item(data().item_kind(item).unwrap())
            .unwrap();
    }
    w
}

/// Beat a creature to death east of the survivor, who then stands on it.
fn body(w: &mut World<'_>, species: &str) -> usize {
    w.spawn_monster(p(2, 1), species).unwrap();
    for _ in 0..600 {
        if w.monsters().is_empty() {
            assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
            return w.corpses().map(|c| c.slot).max().unwrap();
        }
        w.apply(Action::Step(Direction::East));
    }
    panic!("the {species} lives");
}

fn offer(w: &World<'_>, slot: usize) -> Option<Offer> {
    w.work_offers(Worker::Survivor, &Target::Corpse(slot))
        .into_iter()
        .find(|o| o.job.id == JOB)
}

/// Cut up the body and tell the mark that it got.
fn bind(w: &mut World<'_>, slot: usize) -> Option<Zlave> {
    let order = offer(w, slot).expect("offered").order;
    let report = w.start_work(JOB, order, u32::MAX).unwrap();
    assert_eq!(report.end, WorkEnd::Finished);
    w.corpses().find(|c| c.slot == slot).and_then(|c| c.zlave)
}

/// A survivor with a bound body under them, then risen as a thrall one tile
/// to the west of the survivor, who stepped away.
fn thrall(items: &[&str]) -> (World<'static>, Hands) {
    for seed in 1..40 {
        let hands = Hands { seed, ..SKILLED };
        let mut w = world(hands, items);
        let slot = body(&mut w, "mon_zombie");
        if bind(&mut w, slot) != Some(Zlave::Bound) {
            continue;
        }
        assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
        w.advance_time(7 * HOUR).unwrap();
        assert_eq!(w.monsters().len(), 1, "the slave rose");
        return (w, hands);
    }
    panic!("no seed binds the body");
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn reload(w: &World<'_>, hands: Hands, items: &[&str]) -> World<'static> {
    let mut next = world(hands, items);
    next.spawn_monster(p(2, 1), "mon_zombie").unwrap();
    next.restore_snapshot(&serde_json::from_value(save(w)).unwrap(), |_| Ok(empty()))
        .unwrap();
    assert_eq!(save(&next), save(w));
    next
}

/// The direction from the survivor to the only creature.
fn toward(w: &World<'_>) -> Direction {
    let at = w.monsters()[0].position;
    Direction::ALL
        .into_iter()
        .find(|&d| w.player().neighbor(d) == Some(at))
        .expect("beside the survivor")
}

/// What: who may be cut. Why: acceptance line 1, BN asks for a zombie of a
/// person under the survivor, a tool of fine cutting and both skills. How:
/// each missing condition in turn takes the offer or its plan away.
#[test]
fn only_a_whole_human_zombie_underfoot_can_be_bound() {
    let mut w = world(SKILLED, &["scalpel"]);
    let slot = body(&mut w, "mon_zombie");
    assert!(offer(&w, slot).unwrap().plan.is_ok());
    assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
    assert!(offer(&w, slot).is_none(), "not under the survivor");

    let mut dog = world(SKILLED, &["scalpel"]);
    let slot = body(&mut dog, "mon_zombie_dog");
    assert!(offer(&dog, slot).is_none(), "no person");

    let mut bare = world(SKILLED, &[]);
    let slot = body(&mut bare, "mon_zombie");
    assert!(offer(&bare, slot).map_or(true, |o| o.plan.is_err()));

    for (survival, firstaid) in [(0, 5), (5, 0)] {
        let hands = Hands {
            survival,
            firstaid,
            ..SKILLED
        };
        let mut w = world(hands, &["scalpel"]);
        let slot = body(&mut w, "mon_zombie");
        assert!(offer(&w, slot).unwrap().plan.is_err());
    }
}

/// What: BN's odds and time. Why: acceptance line 1, survival and first aid
/// and the body decide. How: the same bodies cut by a novice and a master
/// over many seeds, and BN's time of difficulty 22 times 12 s by first aid.
#[test]
fn skill_decides_the_odds_and_the_time() {
    let bound = |skill| {
        (1..=12)
            .filter(|&seed| {
                let hands = Hands {
                    survival: skill,
                    firstaid: skill,
                    seed,
                    ..SKILLED
                };
                let mut w = world(hands, &["scalpel"]);
                let slot = body(&mut w, "mon_zombie");
                let plan = offer(&w, slot).unwrap().plan.unwrap();
                assert_eq!(plan.moves, 22 * 1200 / u32::from(skill));
                bind(&mut w, slot) == Some(Zlave::Bound)
            })
            .count()
    };
    let (novice, master) = (bound(1), bound(10));
    assert!(master >= 7 && novice < master, "{novice} {master}");
}

/// What: a save in the middle of the cutting, and another body later. Why:
/// the job and the mark are new saved state. How: stop after a part of the
/// work, load, finish, load again and find the mark still there.
#[test]
fn the_cutting_and_the_mark_survive_a_save() {
    let items = &["scalpel"];
    let mut w = world(SKILLED, items);
    let slot = body(&mut w, "mon_zombie");
    let order = offer(&w, slot).unwrap().order;
    let report = w.start_work(JOB, order, 500).unwrap();
    assert_ne!(report.end, WorkEnd::Finished);
    let mut w = reload(&w, SKILLED, items);
    assert_eq!(w.continue_work(u32::MAX).unwrap().end, WorkEnd::Finished);
    let mark = w.corpses().next().unwrap().zlave;
    assert_eq!(
        reload(&w, SKILLED, items).corpses().next().unwrap().zlave,
        mark
    );
    if mark.is_some() {
        assert!(offer(&w, slot).is_none(), "cut once only");
    }
}

/// What: the thrall's manners. Why: acceptance line 2, it follows, is no
/// enemy and never fights. How: it rises, the survivor walks off and it comes
/// after them; a wild zombie beside it stays unhurt until a turn of its own.
#[test]
fn a_thrall_follows_and_never_fights() {
    let (mut w, hands) = thrall(&["scalpel"]);
    assert_eq!(
        w.monsters()[0].attitude(w.player()),
        MonsterAttitude::Friend
    );
    let mut w = reload(&w, hands, &["scalpel"]);
    for _ in 0..4 {
        w.apply(Action::Step(Direction::East));
    }
    for _ in 0..30 {
        w.apply(Action::Wait);
    }
    let gap = w.monsters()[0].position.x.abs_diff(w.player().x);
    assert!(gap <= 2, "it follows: {gap}");

    let at = w.monsters()[0].position;
    let enemy = p(at.x, if at.y == 0 { 1 } else { at.y - 1 });
    w.spawn_monster(enemy, "mon_zombie").unwrap();
    let hp = w.monsters()[1].hp;
    for _ in 0..30 {
        w.apply(Action::Wait);
    }
    assert!(w.monsters().iter().all(|m| m.hp >= hp.min(m.hp)));
    assert_eq!(w.monsters()[1].hp, hp, "the slave does not fight");
}

/// What: the bag. Why: acceptance line 2, a thrall carries things. How: a
/// game without the native pet rules offers the bag for the thrall alone, and
/// the loaded thrall is saved and restored.
#[test]
fn a_thrall_carries_a_bag() {
    let items = &["scalpel", "backpack", "rock"];
    let (mut w, hands) = thrall(items);
    let dir = toward(&w);
    let attach = w.pet_bag_actions(dir)[0];
    assert!(matches!(attach, PetBagAction::Attach(_)));
    w.interact_pet_bag(dir, attach).unwrap();
    let dir = toward(&w);
    let store = w
        .pet_bag_actions(dir)
        .into_iter()
        .find(|a| matches!(a, PetBagAction::Store(_)))
        .expect("room for a rock");
    w.interact_pet_bag(dir, store).unwrap();
    assert_eq!(w.pet_bag(&w.monsters()[0]).unwrap().contents.len(), 1);
    let w = reload(&w, hands, items);
    assert_eq!(w.pet_bag(&w.monsters()[0]).unwrap().contents.len(), 1);
}

/// What: putting the thrall down. Why: acceptance line 3, 150 moves and a
/// body without damage. How: the survivor slaughters it and the body and the
/// clock are read, also after a load.
#[test]
fn a_slaughtered_thrall_leaves_a_sound_body() {
    let items = &["scalpel", "knife_butcher"];
    let (mut w, hands) = thrall(items);
    let dir = toward(&w);
    let before = w.elapsed_moves();
    w.slaughter_pet(dir).unwrap();
    assert_eq!(w.elapsed_moves() - before, 150);
    assert!(w.monsters().is_empty());
    let body = w.corpses().next().unwrap();
    assert_eq!((body.damage, body.pulped), (0, false));
    assert!(body.zlave.is_some());
    reload(&w, hands, items);
}

/// What: a tamed animal. Why: acceptance line 4, BN lists the slaughter for a
/// pet of the wild, and the body is butchered as any other. How: a horse is
/// fed into a pet, put down with Y's command and its body cut up for meat.
#[test]
fn a_tamed_horse_is_slaughtered_and_butchered() {
    let mut w = world(SKILLED, &["knife_butcher", "cattlefodder"]);
    w.enable_web_fields().unwrap();
    w.enable_animal_mounts(175).unwrap();
    w.enable_animal_care().unwrap();
    w.spawn_monster(p(2, 1), "mon_horse").unwrap();
    assert!(!w.can_slaughter_pet(Direction::East), "a wild horse");
    w.feed_animal(Direction::East).unwrap();
    w.slaughter_pet(Direction::East).unwrap();
    let body = w.corpses().next().unwrap().clone();
    assert_eq!((body.damage, body.zlave), (0, None));
    let order = w
        .work_offers(Worker::Survivor, &Target::Corpse(body.slot))
        .into_iter()
        .find(|o| o.job.id == "butcher_quick")
        .expect("offered")
        .order;
    let report = w.start_work("butcher_quick", order, u32::MAX).unwrap();
    assert_eq!(report.end, WorkEnd::Finished);
    let meat = data().item_kind("meat").unwrap();
    let ground = (0..3).flat_map(|y| (0..8).map(move |x| p(x, y)));
    assert!(ground
        .into_iter()
        .any(|at| w.items_at(at).iter().any(|&(kind, _)| kind == meat)));
}

/// What: a campaign of an older release. Why: released saves must not change.
/// How: wave 2 offers no such job and writes neither new field.
#[test]
fn an_older_campaign_is_unchanged() {
    let hands = Hands {
        wave: Wave::of_release("0.209.0").unwrap(),
        ..SKILLED
    };
    let mut w = world(hands, &["scalpel"]);
    let slot = body(&mut w, "mon_zombie");
    assert!(offer(&w, slot).is_none());
    assert!(!w.can_slaughter_pet(Direction::West));
    let text = save(&w).to_string();
    assert!(!text.contains("zlave") && !text.contains("thrall"));
    reload(&w, hands, &["scalpel"]);
}
