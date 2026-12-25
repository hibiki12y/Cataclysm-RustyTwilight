//! Bodies that a BN save left on the ground. The tests go from the BN files
//! to a restored checkpoint. BN's own numbers come from the capture of
//! `tests/rusty_twilight/corpse_test.cpp`, which has the same nine bodies.
use super::*;
use crt_core::{
    character::CorpseState,
    crafting::RecipeCatalog,
    work::{Target, WorkEnd, Worker},
    Corpse, Outcome, Wave,
};

const NOW: i64 = 302_400;
const HOUR: i64 = 3600;
const SECOND: u32 = 100;
/// BN looks at each body once in so many turns.
const CHECK: u32 = 601;

fn state(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// A body as BN writes it, dead for so many seconds.
fn body(kind: &str, age: i64, more: Value) -> Value {
    let mut row = json!({"typeid":"corpse","corpse":kind,"bday":NOW - age,"active":true,
        "last_rot_check":NOW,"item_vars":{"upgrade_time":"-1"}});
    for (key, value) in more.as_object().unwrap() {
        row[key] = value.clone();
    }
    row
}

/// BN files with these items on the ground, each at a distance from the
/// survivor, on an open floor without anyone else.
fn yard(rows: &[(i32, i32, Value)]) -> Files {
    let files = Files::new();
    edit_native(&files, "test.sav", |s| {
        s["turn"] = json!(NOW);
        s["active_monsters"] = json!([]);
        s["player"]["active_missions"] = json!([]);
    });
    files.write("master.gsav", json!({"active_missions":[]}));
    let people = |root: &mut Value| root["npcs"] = json!([]);
    edit_native(&files, "o.-1.-1", people);
    let mut ground = map();
    ground[0]["terrain"] = json!([["t_floor", 144]]);
    ground[0]["furniture"] = json!([]);
    ground[0]["vehicles"] = json!([]);
    let mut piles = Vec::new();
    for (dx, dy, item) in rows {
        piles.extend([json!(5 + dx), json!(5 + dy), json!([item])]);
    }
    ground[0]["items"] = json!(piles);
    files.map(&ground);
    files
}

fn at(dx: i32, dy: i32) -> Point {
    Point {
        x: (65 + dx) as u16,
        y: (65 + dy) as u16,
    }
}

fn play(save: &BnSave) -> World<'static> {
    let mut w = tactical(save);
    if !w.corpse_decay_enabled() {
        w.enable_corpse_decay().unwrap();
    }
    w
}

fn load(save: &BnSave, saved: Value) -> anyhow::Result<World<'static>> {
    let mut next = play(save);
    next.restore_snapshot(&serde_json::from_value(saved)?, |_| unreachable!())?;
    Ok(next)
}

/// Close the game and open it again. It must save the same.
fn resume(save: &BnSave, w: &World) -> World<'static> {
    let next = load(save, state(w)).unwrap();
    assert_eq!(state(&next), state(w));
    next
}

fn corpse(w: &World, dx: i32, dy: i32) -> Option<Corpse> {
    let mut here = w.corpses().filter(|c| c.position == at(dx, dy));
    let found = here.next().cloned();
    assert!(here.next().is_none(), "two bodies in one place");
    found
}

/// The number of the only creature, as the checkpoint has it.
fn number(w: &World) -> usize {
    let saved = state(w);
    let actors = saved.pointer("/zones/0/monsters").unwrap();
    let slot = actors[0]["slot"].as_u64().unwrap();
    slot as usize
}

fn due(w: &World, dx: i32, dy: i32) -> u32 {
    let c = corpse(w, dx, dy).expect("a body");
    (c.revive_at.expect("it rises") - w.elapsed_moves()) as u32
}

/// The scene of the capture. The last body lies nearer because this map is
/// smaller, but still more than three steps away.
fn nine() -> [(i32, i32, Value); 9] {
    let zombie = |age: i64, more: Value| body("mon_zombie", age, more);
    [
        (-3, -3, body("mon_dog", 13 * HOUR, json!({"rot":372}))),
        (-1, -3, zombie(HOUR, json!({}))),
        (1, -3, zombie(12 * HOUR - 300, json!({}))),
        (
            3,
            -3,
            zombie(24 * HOUR - 300, json!({"damaged":1000,"rot":9981})),
        ),
        (-3, 3, zombie(11 * HOUR, json!({"damaged":1000}))),
        (
            -1,
            3,
            zombie(
                13 * HOUR,
                json!({"damaged":4000,"rot":259_200,"item_tags":["PULPED"]}),
            ),
        ),
        (
            1,
            3,
            zombie(
                13 * HOUR,
                json!({"damaged":4000,"rot":372,"item_tags":["PULPED"]}),
            ),
        ),
        (
            3,
            3,
            zombie(13 * HOUR, json!({"rot":279,"item_tags":["FIELD_DRESS"]})),
        ),
        (
            6,
            0,
            zombie(13 * HOUR, json!({"rot":372,"item_tags":["REVIVE_SPECIAL"]})),
        ),
    ]
}

/// Import the nine bodies of the capture. Each must be a body of its species
/// with BN's rot, no longer an item. The import itself keeps age, damage and
/// tags. Bodies that BN keeps down have no time to rise.
#[test]
fn native_corpses_keep_their_species_age_rot_and_damage() {
    let rows = nine();
    let save = yard(&rows).load().unwrap();
    let raw = serde_json::to_value(&save).unwrap();
    let kept: Vec<CorpseState> = raw["nearby"]["ground"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pile| serde_json::from_value(pile[1][0]["native"]["corpse"].clone()).unwrap())
        .collect();
    for (state, (.., row)) in kept.iter().zip(&rows) {
        assert_eq!(state.monster, row["corpse"].as_str().unwrap());
        assert_eq!(i64::from(state.age), NOW - row["bday"].as_i64().unwrap());
        assert_eq!(
            json!(state.damage),
            *row.get("damaged").unwrap_or(&json!(0))
        );
        assert_eq!(json!(state.rot), *row.get("rot").unwrap_or(&json!(0)));
        assert_eq!(
            json!(state.marks),
            *row.get("item_tags").unwrap_or(&json!([]))
        );
    }
    assert!(!save.warnings().iter().any(|s| s.contains("Active tools")));

    let w = play(&save);
    assert!(w.instances().all(|it| w.item_id(it.kind) != "corpse"));
    let rising = [false, true, true, true, true, false, false, false, true];
    for ((dx, dy, row), rises) in rows.iter().zip(rising) {
        let body = corpse(&w, *dx, *dy).unwrap();
        assert_eq!(body.monster, row["corpse"].as_str().unwrap());
        assert_eq!(
            body.age_seconds,
            Some(row.get("rot").map_or(0, |n| n.as_u64().unwrap()))
        );
        assert_eq!(body.revive_at.is_some(), rises, "{dx},{dy}");
        assert_eq!(body.pulped, row["damaged"] == 4000, "{dx},{dy}");
    }
    let slots: std::collections::BTreeSet<_> = w.corpses().map(|c| c.slot).collect();
    assert_eq!(slots.len(), 9);
    resume(&save, &w);
}

/// Wait three of BN's looks, as the capture does. The same two bodies rise
/// with the health and the speed that BN gave them, and the others stay.
/// Save before, while and after they rise. No load may bring a body back
/// beside its zombie or let a second one rise.
#[test]
fn native_corpses_rise_once_across_saves() {
    let files = yard(&nine());
    // BN's zombies now bite and scratch with their species values while the
    // survivor waits for the second body to rise.
    edit_native(&files, "test.sav", |s| {
        s["player"]["str_max"] = json!(20);
    });
    let save = files.load().unwrap();
    let mut w = resume(&save, &play(&save));
    let mut order = [(1, -3, 56), (3, -3, 28)];
    order.sort_by_key(|&(dx, dy, _)| due(&w, dx, dy));
    for (n, (dx, dy, health)) in order.into_iter().enumerate() {
        let wait = due(&w, dx, dy);
        assert!(wait <= 2 * CHECK * SECOND && wait > (1 - n as u32) * SECOND);
        w.advance_time(wait - 1).unwrap_or_else(|e| {
            panic!(
                "n={n} dx={dx} dy={dy} wait={wait} hp={} m={:?}: {e}",
                w.hp(),
                w.monsters()
                    .iter()
                    .map(|m| (m.kind.id(), m.position, m.hp))
                    .collect::<Vec<_>>()
            )
        });
        assert!(corpse(&w, dx, dy).is_some());
        assert_eq!(w.monsters().len(), n);
        let mut again = resume(&save, &w);
        w.advance_time(1).unwrap();
        again.advance_time(1).unwrap();
        assert_eq!(state(&w), state(&again));
        w = resume(&save, &w);
        assert!(corpse(&w, dx, dy).is_none(), "the body got up");
        assert_eq!((w.monsters().len(), w.corpses().count()), (n + 1, 8 - n));
        let zombie = w
            .monsters()
            .iter()
            .find(|m| m.position == at(dx, dy))
            .unwrap();
        assert_eq!((zombie.kind.id(), zombie.hp), ("mon_zombie", health));
        assert_eq!(zombie.offspring_speed(), Some(health));
        assert_eq!(zombie.down_until(), w.elapsed_moves() + 500);
        assert!(zombie.death_loot().is_empty());
    }
    assert_eq!(w.kills(), 0);
    assert_eq!(corpse(&w, -3, -3).unwrap().monster, "mon_dog");
}

/// A body with REVIVE_SPECIAL is long due, but it lies still until the
/// survivor is three steps away. Walk there, with a save on the way.
#[test]
fn native_corpses_wait_for_the_survivor() {
    let special = json!({"item_tags":["REVIVE_SPECIAL"]});
    let save = yard(&[(6, 0, body("mon_zombie", 13 * HOUR, special))])
        .load()
        .unwrap();
    let mut w = play(&save);
    w.advance_time(3 * CHECK * SECOND).unwrap();
    assert!(w.monsters().is_empty());
    let step = |w: &mut World<'static>| {
        let done = w.apply(crt_core::Action::Step(crt_core::Direction::East));
        assert_eq!(done, Outcome::Moved);
    };
    step(&mut w);
    step(&mut w);
    let mut w = resume(&save, &w);
    assert!(w.monsters().is_empty() && corpse(&w, 6, 0).is_some());
    step(&mut w);
    assert!(corpse(&w, 6, 0).is_none());
    assert_eq!(resume(&save, &w).monsters().len(), 1);
}

/// Stand on a body until its time has long passed. It cannot rise under the
/// survivor, so it waits, also after a load. It gets up when they step off.
#[test]
fn native_corpses_wait_for_a_free_square() {
    let save = yard(&[(1, 0, body("mon_zombie", 12 * HOUR, json!({})))])
        .load()
        .unwrap();
    let mut w = play(&save);
    let step = |w: &mut World<'static>, way| {
        let done = w.apply(crt_core::Action::Step(way));
        assert_eq!(done, Outcome::Moved);
    };
    step(&mut w, crt_core::Direction::East);
    w.advance_time(2 * CHECK * SECOND).unwrap();
    assert!(corpse(&w, 1, 0).is_some() && w.monsters().is_empty());
    let mut w = resume(&save, &w);
    step(&mut w, crt_core::Direction::West);
    assert!(corpse(&w, 1, 0).is_none());
    assert_eq!(w.monsters().len(), 1);
    resume(&save, &w);
}

/// A body in the cellar keeps its record while the survivor is upstairs. Its
/// time passes there too, so it is up when they come down, and only once.
#[test]
fn native_corpses_on_another_floor_rise_when_it_is_entered() {
    let files = native_column();
    edit_native(&files, "test.sav", |s| {
        s["turn"] = json!(NOW);
        s["active_monsters"] = json!([]);
        s["player"]["active_missions"] = json!([]);
    });
    files.write("master.gsav", json!({"active_missions":[]}));
    edit_native(&files, "o.-1.-1", |root| root["npcs"] = json!([]));
    let path = files.0.join("maps/-1.-1.-1/-1.-1.-1.map");
    let mut cellar: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    let dog = body("mon_dog", HOUR, json!({"rot":50}));
    let zombie = body("mon_zombie", 12 * HOUR, json!({}));
    cellar[0]["items"] = json!([2, 2, [zombie], 2, 9, [dog]]);
    fs::write(&path, cellar.to_string()).unwrap();
    let save = files.load().unwrap();

    let mut w = resume(&save, &play(&save));
    assert_eq!(w.corpses().count(), 0, "the cellar is out of reach");
    w.advance_time(2 * CHECK * SECOND).unwrap();
    assert!(w.monsters().is_empty());
    let mut w = resume(&save, &w);
    w.travel_native(crt_core::overmap::Vertical::Down).unwrap();
    let there = |w: &World| -> Vec<String> {
        let bodies = w.corpses().map(|c| c.monster.clone());
        bodies
            .chain(w.monsters().iter().map(|m| m.kind.id().into()))
            .collect()
    };
    assert_eq!(there(&w), ["mon_dog", "mon_zombie"]);
    assert_eq!((w.corpses().count(), w.monsters().len()), (1, 1));
    let w = resume(&save, &w);
    assert_eq!(there(&w), ["mon_dog", "mon_zombie"]);
}

/// Smash one body that is about to rise and cut up another. Neither may come
/// back, not even after a load, and the meat has the rot of the body. A dog
/// that was field dressed in BN gives less than a whole one.
#[test]
fn native_corpses_can_be_pulped_and_butchered() {
    let files = yard(&[
        (1, 0, body("mon_zombie", 12 * HOUR, json!({}))),
        (0, 1, body("mon_dog", HOUR, json!({"rot":4000}))),
        (
            0,
            -1,
            body(
                "mon_dog",
                HOUR,
                json!({"rot":4000,"item_tags":["FIELD_DRESS"]}),
            ),
        ),
    ]);
    edit_native(&files, "test.sav", |s| {
        s["player"]["worn"] = json!([{"typeid":"backpack"}]);
        s["player"]["inv"] = json!([{"typeid":"knife_butcher"}]);
    });
    // A clean dressing takes no flesh in BN. The share of the weight that
    // this test sees belongs to the rules of 0.209.0.
    let mut old = serde_json::to_value(files.load().unwrap()).unwrap();
    old["wave"] = serde_json::to_value(Wave::of_release("0.209.0").unwrap()).unwrap();
    old.as_object_mut().unwrap().remove("atlas");
    let save: BnSave = serde_json::from_value(old).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let recipes = RecipeCatalog::load(&root).unwrap();
    let mut w = resume(&save, &play(&save));
    let zombie = corpse(&w, 1, 0).unwrap().slot;
    w.pulp_corpse(zombie).unwrap();
    let smashed = corpse(&w, 1, 0).unwrap();
    assert!(smashed.pulped && smashed.revive_at.is_none());
    let mut w = resume(&save, &w);
    assert!(w.pulp_corpse(zombie).is_err());
    let mut meals = Vec::new();
    for dy in [1, -1] {
        let slot = corpse(&w, 0, dy).unwrap().slot;
        let report = w.butcher(slot, 5, &recipes).unwrap();
        assert!(report.completed);
        assert!(corpse(&w, 0, dy).is_none());
        w = resume(&save, &w);
        assert!(corpse(&w, 0, dy).is_none());
        let meat = |id: &&u64| {
            let kind = w.instance(**id).unwrap().kind;
            w.item_id(kind) == "meat"
        };
        meals.push(report.produced.iter().filter(meat).count());
        let first = *report.produced.iter().find(meat).unwrap();
        assert!(w.food(first).unwrap().age_seconds >= 4000);
    }
    assert!(meals[1] > 0 && meals[1] < meals[0], "{meals:?}");
    w.advance_time(CHECK * SECOND).unwrap();
    assert!(w.monsters().is_empty(), "the smashed body rose");
}

/// A zombie that rose from an imported body dies and rises again by the
/// rules of this game, with one body or one creature at any time.
#[test]
fn native_corpses_become_ordinary_creatures() {
    let save = yard(&[(1, 0, body("mon_zombie", 12 * HOUR, json!({"burnt":54})))])
        .load()
        .unwrap();
    let mut w = play(&save);
    let mut wait = due(&w, 1, 0);
    // Fire leaves two of its 56 points, and BN's zombie burns no more.
    w.advance_time(wait).unwrap();
    assert_eq!(w.monsters()[0].hp, 2);
    let slot = number(&w);
    while w.kills() == 0 {
        w.apply(crt_core::Action::Step(crt_core::Direction::East));
        assert!(w.elapsed_moves() < u64::from(wait) + 10_000);
    }
    let body = corpse(&w, 1, 0).unwrap();
    assert_eq!((body.slot, body.died_at > 0), (slot, true));
    let mut w = resume(&save, &w);
    wait = due(&w, 1, 0);
    w.advance_time(wait).unwrap();
    assert_eq!((w.monsters().len(), w.corpses().count()), (1, 0));
    assert_eq!(number(&w), slot);
    resume(&save, &w);
}

/// Many bodies of one age show the dice of BN: nobody rises before six hours,
/// one in six at each look after that and everyone at twelve. Damage doubles
/// the hours, and fire delays a body or keeps it down.
#[test]
fn native_corpses_rise_at_the_hours_of_bn() {
    let squares = || (-5..=6).flat_map(|y| (-5..=6).map(move |x| (x, y)));
    let waits = |age: i64, more: Value| -> Vec<Option<i64>> {
        let rows: Vec<_> = squares()
            .filter(|&p| p != (0, 0))
            .map(|(x, y)| (x, y, body("mon_zombie", age, more.clone())))
            .collect();
        let w = play(&yard(&rows).load().unwrap());
        assert_eq!(w.corpses().count(), 143);
        let time = |c: &Corpse| c.revive_at.map(|at| age + at as i64 / 100);
        w.corpses().map(time).collect()
    };
    let look = i64::from(CHECK);
    // One look in 251 fails for everybody.
    let last = |hours: i64| hours * HOUR + 4 * look;
    let fresh = waits(0, json!({}));
    assert!(fresh
        .iter()
        .all(|t| t.is_some_and(|t| (6 * HOUR..last(12)).contains(&t))));
    let old = waits(7 * HOUR, json!({}));
    let first = old.iter().filter(|t| t.unwrap() <= 7 * HOUR + look).count();
    assert!(
        (12..=36).contains(&first),
        "{first} of 143 at the first look"
    );
    let hurt = waits(0, json!({"damaged":1000}));
    assert!(hurt
        .iter()
        .all(|t| t.is_some_and(|t| (12 * HOUR..last(24)).contains(&t))));
    let torn = waits(0, json!({"damaged":3999}));
    assert!(torn
        .iter()
        .all(|t| t.is_some_and(|t| (24 * HOUR..last(48)).contains(&t))));
    assert!(waits(0, json!({"burnt":56})).iter().all(Option::is_none));
    for tag in ["FIELD_DRESS_FAILED", "QUARTERED", "SKINNED", "PULPED"] {
        let kept = waits(20 * HOUR, json!({ "item_tags": [tag] }));
        assert!(kept.iter().all(Option::is_none), "{tag}");
    }
}

/// Rot goes on from BN's value. A body that nothing raises falls apart after
/// ten days and leaves its remains, and one that had done so in BN goes with
/// the first moment here. A load in between changes nothing.
#[test]
fn native_corpses_rot_away_and_leave_remains() {
    let day = 24 * HOUR;
    let dog = |rot: i64| body("mon_dog", 9 * day, json!({ "rot": rot }));
    let save = yard(&[(-3, 0, dog(10 * day - 50)), (3, 0, dog(12 * day))])
        .load()
        .unwrap();
    let mut w = resume(&save, &play(&save));
    assert_eq!(w.corpses().count(), 2);
    w.advance_time(SECOND).unwrap();
    assert!(corpse(&w, 3, 0).is_none());
    let mut w = resume(&save, &w);
    let left = |w: &World, p: Point| w.instances().filter(|it| it.position == Some(p)).count();
    assert!(left(&w, at(3, 0)) > 0);
    w.advance_time(200 * SECOND).unwrap();
    assert!(corpse(&w, -3, 0).is_none());
    assert!(left(&w, at(-3, 0)) > 0);
    resume(&save, &w);
}

/// BN takes the weight of the species for what a rotten body leaves, also
/// when it was cut before. The dice give between 50% and 90% of that weight,
/// so a quartered dog must leave more than half the bones of a whole one.
#[test]
fn native_corpses_that_were_cut_leave_all_their_bones() {
    let dog = |more: Value| body("mon_dog", 9 * 24 * HOUR, more);
    let rot = 12 * 24 * HOUR;
    let cut = json!({"rot":rot,"item_tags":["FIELD_DRESS","QUARTERED","SKINNED"]});
    let save = yard(&[(-3, 0, dog(json!({ "rot": rot }))), (3, 0, dog(cut))])
        .load()
        .unwrap();
    let mut w = play(&save);
    w.advance_time(SECOND).unwrap();
    assert_eq!(w.corpses().count(), 0);
    let bones = |p: Point| {
        w.instances()
            .filter(|it| it.position == Some(p) && w.item_id(it.kind) == "bone")
            .count()
    };
    let (whole, cut) = (bones(at(-3, 0)), bones(at(3, 0)));
    assert!(whole > 10 && 2 * cut > whole, "{cut} of {whole}");
    resume(&save, &w);
}

/// BN dates the body of a caught fish up to three hours after the catch.
/// Such a save must load, with the fish on the ground as a fresh body and
/// the one in the pack as an object. The first rots from now on.
#[test]
fn native_corpses_of_caught_fish_are_fresh() {
    let fish = || {
        body(
            "mon_fish_medium",
            -5000,
            json!({"last_rot_check":NOW + 5000}),
        )
    };
    let files = yard(&[(1, 0, fish())]);
    edit_native(&files, "test.sav", |s| {
        s["player"]["worn"] = json!([{"typeid":"backpack"}]);
        s["player"]["inv"] = json!([fish()]);
    });
    let save = files.load().unwrap();
    let mut w = resume(&save, &play(&save));
    let carried = w
        .instances()
        .find(|it| w.item_id(it.kind) == "corpse")
        .unwrap();
    assert_eq!(carried.position, None);
    let kept = w.item_state(carried.id).unwrap().corpse.as_ref().unwrap();
    assert_eq!((kept.monster.as_str(), kept.age), ("mon_fish_medium", 0));
    let caught = corpse(&w, 1, 0).unwrap();
    assert_eq!(caught.monster, "mon_fish_medium");
    assert_eq!((caught.age_seconds, caught.revive_at), (Some(0), None));
    w.advance_time(CHECK * SECOND).unwrap();
    assert!(corpse(&w, 1, 0).unwrap().age_seconds > Some(0));
    resume(&save, &w);
}

/// The remains of a person have no species in BN, and a body can hold things.
/// The first stays an item, and the things lie beside the second. A body in
/// the pack stays an object that keeps what BN knew about it.
#[test]
fn native_corpses_without_species_or_ground_stay_objects() {
    let mut full = body("mon_zombie", HOUR, json!({}));
    full["contents"] = json!({"items":[{"typeid":"hammer"}]});
    let person = json!({"typeid":"corpse","corpse":"mon_null","bday":NOW,"name":"Ann"});
    let unknown = json!({"typeid":"corpse","corpse":"mon_of_a_mod","bday":NOW});
    let files = yard(&[(1, 0, full), (2, 0, person), (3, 0, unknown)]);
    edit_native(&files, "test.sav", |s| {
        s["player"]["worn"] = json!([{"typeid":"backpack"}]);
        s["player"]["inv"] = json!([body("mon_dog", 13 * HOUR, json!({"damaged":7}))]);
    });
    let save = files.load().unwrap();
    for text in ["unknown species", "carried corpse stays an object"] {
        assert!(save.warnings().iter().any(|s| s.contains(text)), "{text}");
    }
    let w = resume(&save, &play(&save));
    assert_eq!(w.corpses().count(), 1);
    let find = |kind: &str, place: Option<Point>| {
        let mut all = w.instances();
        all.find(|it| w.item_id(it.kind) == kind && it.position == place)
    };
    assert!(find("hammer", Some(at(1, 0))).is_some());
    for x in [2, 3] {
        assert!(find("corpse", Some(at(x, 0))).is_some());
    }
    let carried = find("corpse", None).unwrap();
    let kept = w.item_state(carried.id).unwrap().corpse.as_ref().unwrap();
    assert_eq!((kept.monster.as_str(), kept.damage), ("mon_dog", 7));
}

/// BN omits the birthday of a body that is as old as the cataclysm. Other
/// values it never writes stop the import instead of giving a wrong body.
#[test]
fn native_corpses_need_possible_records() {
    let mut old = body("mon_zombie", 0, json!({}));
    old.as_object_mut().unwrap().remove("bday").unwrap();
    let files = yard(&[(1, 0, old)]);
    edit_native(&files, "test.sav", |s| s["calendar_start"] = json!(86_400));
    let save = serde_json::to_value(files.load().unwrap()).unwrap();
    let kept = &save["nearby"]["ground"][0][1][0]["native"]["corpse"];
    assert_eq!(*kept, json!({"monster":"mon_zombie","age":NOW - 86_400}));

    for (key, value) in [
        ("bday", json!("yesterday")),
        ("damaged", json!(4001)),
        ("rot", json!("much")),
        ("burnt", json!(1.5)),
        ("corpse", json!(7)),
    ] {
        let bad = body("mon_zombie", HOUR, json!({ key: value }));
        assert!(yard(&[(1, 0, bad)]).load().is_err(), "{key}: {value}");
    }
}

/// A save cannot invent a body or a creature. Change one fact at a time and
/// expect a refusal that leaves the new game as it was.
#[test]
fn native_corpses_refuse_impossible_saves() {
    let pulped = json!({"damaged":4000});
    let save = yard(&[
        (2, 0, body("mon_zombie", 12 * HOUR, json!({}))),
        (4, 0, body("mon_zombie", HOUR, json!({}))),
        (-3, 0, body("mon_zombie", HOUR, pulped)),
    ])
    .load()
    .unwrap();
    let mut w = play(&save);
    let before = state(&w);
    w.advance_time(due(&w, 2, 0)).unwrap();
    let after = state(&w);
    let list = "/lifecycle/zones/valley/bodies";
    let births = "/lifecycle/zones/valley/births";
    assert!(after.pointer(list).unwrap()[0].get("remains").is_none());
    let refuse = |raw: &Value, why: &str, edit: &dyn Fn(&mut Value)| {
        let mut forged = raw.clone();
        edit(&mut forged);
        assert_ne!(forged, *raw, "{why}");
        let mut fresh = play(&save);
        let start = state(&fresh);
        let Ok(snapshot) = serde_json::from_value(forged) else {
            return;
        };
        assert!(
            fresh
                .restore_snapshot(&snapshot, |_| unreachable!())
                .is_err(),
            "{why}"
        );
        assert_eq!(state(&fresh), start, "{why}");
    };
    let set = |path: &'static str, value: Value| {
        move |raw: &mut Value| *raw.pointer_mut(path).expect(path) = value.clone()
    };
    macro_rules! at {
        ($rest:literal) => {
            concat!("/lifecycle/zones/valley/bodies", $rest)
        };
    }
    for (why, edit) in [
        (
            "another species",
            set(at!("/1/found/monster"), json!("mon_dog")),
        ),
        (
            "a species only in the remains",
            set(at!("/1/remains/monster"), json!("mon_dog")),
        ),
        ("an older body", set(at!("/1/found/age"), json!(80_000))),
        (
            "another place",
            set(at!("/1/remains/position"), json!({"x":60,"y":60})),
        ),
        (
            "an earlier time",
            set(at!("/1/remains/revive_at"), json!(1)),
        ),
        ("less rot", set(at!("/1/remains/age_seconds"), json!(0))),
        (
            "a whole pulped body",
            set(at!("/2/remains/pulped"), json!(false)),
        ),
        (
            "a pulped body that rises",
            set(at!("/1/remains/pulped"), json!(true)),
        ),
        ("no body at all", set(list, json!([]))),
        ("a creature of another body", set(at!("/0/risen"), json!(0))),
        (
            "a creature without a body",
            set(at!("/0"), before.pointer(list).unwrap()[0].clone()),
        ),
        (
            "another cause",
            set(
                "/lifecycle/zones/valley/births/0/cause",
                json!("imported_corpse_torn"),
            ),
        ),
        ("no creature", set(births, json!([]))),
    ] {
        refuse(&after, why, &edit);
    }
    refuse(&before, "a body that is gone at once", &|raw| {
        let body = &mut raw.pointer_mut(list).unwrap()[1];
        body.as_object_mut().unwrap().remove("remains").unwrap();
    });
    resume(&save, &w);
}

/// A game of the last release has its imported corpse as an item. It must
/// load and save the same, without a body, and its zombie never rises. That
/// release cannot have written the new record either.
#[test]
fn native_corpses_of_an_earlier_release_stay_items() {
    let new = yard(&[(2, 0, body("mon_zombie", 12 * HOUR, json!({})))])
        .load()
        .unwrap();
    let mut raw = serde_json::to_value(&new).unwrap();
    rewind(&mut raw, "0.208.0");
    let mixed: BnSave = serde_json::from_value(raw.clone()).unwrap();
    assert!(mixed.validate().is_err(), "a record from the future");
    let item = &mut raw["nearby"]["ground"][0][1][0];
    let native = item["native"].as_object_mut().unwrap();
    native.remove("corpse").unwrap();
    let old: BnSave = serde_json::from_value(raw.clone()).unwrap();
    old.validate().unwrap();
    assert_eq!(serde_json::to_value(&old).unwrap(), raw);
    let mut w = play(&old);
    for _ in 0..3 {
        assert_eq!((w.corpses().count(), w.monsters().len()), (0, 0));
        assert_eq!(w.items_at(at(2, 0)).len(), 1);
        assert!(state(&w)["lifecycle"]["zones"]["valley"]
            .get("bodies")
            .is_none());
        w.advance_time(CHECK * SECOND).unwrap();
        w = resume(&old, &w);
    }
}

/// Construction moves an imported body with the other things on its site. The
/// save records where it went, so it loads, and a load refuses a place that
/// no construction explains.
#[test]
fn construction_moves_an_imported_body_and_the_save_loads() {
    let pulped = json!({"damaged":4000});
    let save = yard(&[(1, 0, body("mon_zombie", HOUR, pulped))])
        .load()
        .unwrap();
    let fresh = || {
        let mut w = play(&save);
        w.enable_wave(crt_core::Wave::CURRENT).unwrap();
        w.enable_settlement(save.calendar()).unwrap();
        w
    };
    let open = |saved: Value| -> anyhow::Result<World<'static>> {
        let mut next = fresh();
        next.restore_snapshot(&serde_json::from_value(saved)?, |_| unreachable!())?;
        Ok(next)
    };
    let mut w = fresh();
    for name in ["hammer", "chisel", "crowbar", "shovel"] {
        w.place_item_by_id(at(0, 1), name, 1).unwrap();
    }
    let skills = [("fabrication".to_owned(), 3)].into();
    let recipes = data().recipe_catalog().unwrap();
    w.construct(at(1, 0), "constr_remove_floor", &skills, recipes)
        .unwrap();
    let moved = w.corpses().next().unwrap().position;
    assert_ne!(moved, at(1, 0));
    let next = open(state(&w)).unwrap();
    assert_eq!(state(&next), state(&w));
    assert_eq!(next.corpses().next().unwrap().position, moved);
    let mut forged = state(&w);
    let place = "/lifecycle/zones/valley/bodies/0/remains/position";
    *forged.pointer_mut(place).unwrap() = json!({"x":60,"y":60});
    assert!(open(forged.clone()).is_err());
    // Forging the record of the move too does not help outside the map.
    let shifted = "/lifecycle/zones/valley/bodies/0/shifted";
    let far = json!({"x":60000,"y":60000});
    *forged.pointer_mut(place).unwrap() = far.clone();
    *forged.pointer_mut(shifted).unwrap() = far;
    assert!(open(forged).is_err());
    // Without settlement work nothing can move a body.
    let still = || {
        let mut w = play(&save);
        w.enable_wave(crt_core::Wave::CURRENT).unwrap();
        w
    };
    let mut forged = state(&still());
    let there = json!({"x":moved.x,"y":moved.y});
    *forged.pointer_mut(place).unwrap() = there.clone();
    forged["lifecycle"]["zones"]["valley"]["bodies"][0]["shifted"] = there;
    let mut next = still();
    assert!(next
        .restore_snapshot(&serde_json::from_value(forged).unwrap(), |_| unreachable!())
        .is_err());
}

/// One deer that BN left two hours dead, cut up in a game of this release
/// after a save and a load. The result is the charges of each product.
fn cut_deer(more: Value) -> std::collections::BTreeMap<String, u32> {
    let mut row = json!({"rot":4000});
    for (key, value) in more.as_object().unwrap() {
        row[key] = value.clone();
    }
    let files = yard(&[(1, 0, body("mon_deer", 2 * HOUR, row))]);
    edit_native(&files, "test.sav", |s| {
        s["player"]["worn"] = json!([{"typeid":"backpack"}]);
        s["player"]["inv"] = json!([
            {"typeid":"knife_butcher"},
            {"typeid":"metal_butcher_rack"},
            {"typeid":"leather_tarp"}
        ]);
    });
    let save = files.load().unwrap();
    let mut w = resume(&save, &play(&save));
    assert!(w.yields_enabled());
    let slot = corpse(&w, 1, 0).unwrap().slot;
    // Full butchery takes all of a body, as the one command of older games.
    let before: Vec<u64> = w.instances().map(|it| it.id).collect();
    let offers = w.work_offers(Worker::Survivor, &Target::Corpse(slot));
    let offer = offers.into_iter().find(|o| o.job.id == "butcher_full");
    let report = w
        .start_work("butcher_full", offer.unwrap().order, u32::MAX)
        .unwrap();
    assert_eq!(report.end, WorkEnd::Finished);
    let produced: Vec<u64> = w
        .instances()
        .map(|it| it.id)
        .filter(|id| !before.contains(id))
        .collect();
    let w = resume(&save, &w);
    assert!(corpse(&w, 1, 0).is_none());
    let mut got = std::collections::BTreeMap::new();
    for id in produced {
        let name = w.item_id(w.instance(id).unwrap().kind).to_owned();
        if name == "meat" {
            assert!(w.food(id).unwrap().age_seconds >= 4000);
        }
        *got.entry(name).or_insert(0) += u32::from(w.pack_charges(id).unwrap_or(1));
    }
    got
}

/// The tags and the damage of an imported body change what this release takes
/// from it. Each body is the same deer in the same place, so the dice agree and
/// only the tag makes the difference.
#[test]
fn native_corpses_give_less_after_earlier_work() {
    let plain = cut_deer(json!({}));
    let tagged = |tag: &str| cut_deer(json!({"item_tags":[tag]}));
    let of =
        |got: &std::collections::BTreeMap<String, u32>, id: &str| got.get(id).copied().unwrap_or(0);
    for part in ["meat", "bone", "liver", "raw_leather"] {
        assert!(of(&plain, part) > 0, "{part} {plain:?}");
    }
    let dressed = tagged("FIELD_DRESS");
    assert_eq!(of(&dressed, "liver"), 0);
    assert_eq!(of(&dressed, "meat"), of(&plain, "meat"));
    // BN keeps half of each bone and draws up to the whole again on top.
    assert!(of(&dressed, "bone") > of(&plain, "bone"), "{dressed:?}");
    let botched = tagged("FIELD_DRESS_FAILED");
    assert_eq!(of(&botched, "liver"), 0);
    assert!(of(&botched, "meat") < of(&plain, "meat"), "{botched:?}");
    let skinned = tagged("SKINNED");
    assert_eq!(of(&skinned, "raw_leather"), 0);
    assert!(of(&skinned, "meat") < of(&plain, "meat"), "{skinned:?}");
    let quartered = tagged("QUARTERED");
    assert_eq!(of(&quartered, "raw_leather"), 0);
    assert_eq!(of(&quartered, "liver"), 0);
    assert!(of(&quartered, "meat") < of(&plain, "meat") / 2);
    let bled = tagged("BLED");
    assert!(of(&bled, "meat") < of(&plain, "meat"), "{bled:?}");
    let torn = cut_deer(json!({"damaged":2667,"item_tags":["GIBBED"]}));
    assert!(of(&torn, "meat") < of(&plain, "meat") / 2, "{torn:?}");
}

/// An imported body is checked against the BN file on each load. Why: the
/// cuts of this game must pass that check. How: dress, skin and quarter one
/// BN deer, with a load after each step and after some hours of rot.
#[test]
fn native_corpses_keep_the_cuts_of_this_game() {
    let files = yard(&[(1, 0, body("mon_deer", 2 * HOUR, json!({"rot":4000})))]);
    edit_native(&files, "test.sav", |s| {
        s["player"]["worn"] = json!([{"typeid":"backpack"}]);
        s["player"]["inv"] = json!([{"typeid":"knife_butcher"}]);
    });
    let save = files.load().unwrap();
    let mut w = resume(&save, &play(&save));
    let slot = corpse(&w, 1, 0).unwrap().slot;
    for job in ["field_dress", "skin_body", "quarter_body"] {
        let offers = w.work_offers(Worker::Survivor, &Target::Corpse(slot));
        let offer = offers.into_iter().find(|o| o.job.id == job).unwrap();
        let report = w.start_work(job, offer.order, u32::MAX).unwrap();
        assert_eq!(report.end, WorkEnd::Finished, "{job}");
        w = resume(&save, &w);
        w.advance_time(CHECK * SECOND).unwrap();
        w = resume(&save, &w);
    }
    let cut = corpse(&w, 1, 0).unwrap();
    assert_eq!(cut.carved().quarters_left(), Some(4));
    assert!(cut.carved().is_dressed());
}

/// Data without BN's butchery activities has no methods, so an imported body
/// keeps its marks as before them. How: a dressed deer with the shipped data
/// less ACT_BUTCHER_FULL.
#[test]
fn native_corpses_stay_uncut_without_the_activity() {
    fn link_tree(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                link_tree(&entry.path(), &target);
            } else if fs::hard_link(entry.path(), &target).is_err() {
                fs::copy(entry.path(), &target).unwrap();
            }
        }
    }
    static DATA: OnceLock<Catalog> = OnceLock::new();
    let lacking = DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("bn-no-full-butchery");
        let _ = fs::remove_dir_all(&root);
        let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        link_tree(&shipped, &root);
        let file = root.join("player_activities.json");
        let rows: Vec<Value> = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        let rest: Vec<Value> = rows
            .into_iter()
            .filter(|row| row["id"] != "ACT_BUTCHER_FULL")
            .collect();
        // A new file, so that the shipped one is not written through.
        fs::remove_file(&file).unwrap();
        fs::write(&file, Value::from(rest).to_string()).unwrap();
        Catalog::load(&root).unwrap()
    });
    let marks = json!({"rot":4000,"item_tags":["FIELD_DRESS"]});
    let files = yard(&[(1, 0, body("mon_deer", 2 * HOUR, marks))]);
    CATALOG.with(|c| c.set(Some(lacking)));
    let save = files.load().unwrap();
    let w = play(&save);
    CATALOG.with(|c| c.set(None));
    assert!(w.yields_enabled() && !w.butchery_methods_enabled());
    assert!(corpse(&w, 1, 0).unwrap().carved().is_empty());
}

/// Pulping an imported body brings it to the most damage, and the save of
/// that game loads again.
#[test]
fn native_corpses_keep_the_damage_of_pulping() {
    let save = yard(&[(1, 0, body("mon_zombie", HOUR, json!({})))])
        .load()
        .unwrap();
    let mut w = play(&save);
    let slot = corpse(&w, 1, 0).unwrap().slot;
    w.pulp_corpse(slot).unwrap();
    assert_eq!(corpse(&w, 1, 0).unwrap().damage, 4000);
    resume(&save, &w);
}

/// An import of an older game does not see the mark BLED: its bodies keep the
/// dice and the record that 0.209.0 gave them.
#[test]
fn native_corpses_of_an_earlier_game_ignore_bled() {
    let import = |tags: Value| {
        let files = yard(&[(1, 0, body("mon_zombie", HOUR, json!({"item_tags":tags})))]);
        let mut old = serde_json::to_value(files.load().unwrap()).unwrap();
        old["wave"] = serde_json::to_value(Wave::of_release("0.209.0").unwrap()).unwrap();
        old.as_object_mut().unwrap().remove("atlas");
        let save: BnSave = serde_json::from_value(old).unwrap();
        let w = play(&save);
        let found = state(&resume(&save, &w));
        (
            corpse(&w, 1, 0).unwrap().revive_at,
            found["lifecycle"].clone(),
        )
    };
    let bare = import(json!([]));
    assert!(!bare.1.is_null());
    assert_eq!(import(json!(["BLED"])), bare);
}

/// What: a body of a BN save that is cut into a slave rises as one, also after
/// a save and resume in between. Why: the bodies of a save rise by their own
/// path, which did not look at the cut. How: a skilled survivor with a scalpel
/// stands on a zombie body, cuts it, steps away and waits for it to get up.
#[test]
fn a_cut_body_of_a_save_rises_as_a_slave() {
    let bound = (0..20).find_map(|n| {
        let files = yard(&[(0, 0, body("mon_zombie", 24 * HOUR - 300 - n, json!({})))]);
        edit_native(&files, "test.sav", |s| {
            s["player"]["skills"] = json!({"survival":{"level":10},"firstaid":{"level":10}});
            s["player"]["worn"] = json!([{"typeid":"backpack"}]);
            s["player"]["inv"] = json!([{"typeid":"scalpel"}]);
        });
        let save = files.load().unwrap();
        let mut w = play(&save);
        let slot = corpse(&w, 0, 0).unwrap().slot;
        let offer = w
            .work_offers(Worker::Survivor, &Target::Corpse(slot))
            .into_iter()
            .find(|o| o.job.id == "make_zombie_slave")
            .expect("offered");
        let report = w
            .start_work("make_zombie_slave", offer.order, u32::MAX)
            .unwrap();
        assert_eq!(report.end, WorkEnd::Finished);
        let cut = corpse(&w, 0, 0).and_then(|c| c.zlave) == Some(crt_core::Zlave::Bound);
        cut.then_some((save, w))
    });
    let (save, mut w) = bound.expect("a bound body");
    w = resume(&save, &w);
    assert_eq!(
        w.apply(crt_core::Action::Step(crt_core::Direction::East)),
        Outcome::Moved
    );
    w.advance_time(3 * CHECK * SECOND).unwrap();
    let w = resume(&save, &w);
    assert!(corpse(&w, 0, 0).is_none(), "it got up");
    assert_eq!(w.monsters().len(), 1);
    let saved = state(&w);
    let actor = saved.pointer("/zones/0/monsters/0").unwrap();
    assert!(actor.to_string().contains("\"thrall\":true"), "{actor}");
}
