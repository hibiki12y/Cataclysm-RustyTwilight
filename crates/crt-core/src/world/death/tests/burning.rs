//! Fire on a monster, its clock, and the deaths it sets off.
use super::bursts::{at, total, Arena, CENTER};
use super::*;
use crate::{FieldKind::Fire, MonsterDefinition};

const SECOND: u32 = 100;

fn single(id: &str) -> World<'static> {
    Arena::default().with(&[(id, CENTER)])
}

/// Light the first monster as a field would, including the first tick.
fn ignite(w: &mut World, seconds: u16) -> u16 {
    let scorch = w.ignite_monster(0, seconds);
    assert_eq!(
        w.apply_monster_hit(0, u32::from(scorch), KillCredit::Other),
        Outcome::Hit
    );
    scorch
}

/// Squares with fire of any level.
fn ablaze(w: &World) -> usize {
    (0..23)
        .flat_map(|y| (0..23).map(move |x| Point { x, y }))
        .filter(|&p| w.field_at(p, Fire) > 0)
        .count()
}

fn heard(w: &World) -> Vec<u8> {
    let state = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let sounds = state["senses"]["zones"]["valley"]["sounds"]
        .as_array()
        .cloned();
    sounds
        .unwrap_or_default()
        .iter()
        .map(|row| row["volume"].as_u64().unwrap() as u8)
        .collect()
}

/// The six outcomes of the native capture. Unlit gasoline leaves either
/// nothing or one spark, and lit gasoline always a large fire. The burner
/// needs to be alight, and then half of its deaths explode instead of
/// leaving a body. Several seeds must reach both sides of each coin.
#[test]
fn fire_deaths_have_the_six_outcomes_of_the_capture() {
    let mut seen = std::collections::BTreeMap::new();
    for seed in 0..16 {
        for (id, lit) in [
            ("mon_gas_zombie", false),
            ("mon_gas_zombie", true),
            ("mon_zombie_flamer", false),
            ("mon_zombie_flamer", true),
        ] {
            let setup = || {
                Arena {
                    seed,
                    ..Arena::default()
                }
                .with(&[(id, CENTER)])
            };
            let mut w = setup();
            w.advance_time(SECOND).unwrap();
            if lit {
                ignite(&mut w, 10);
            }
            assert!(w.kill_monster(0));
            let (heat, peak) = (total(&w, Fire), w.field_at(CENTER, Fire));
            let sound = heard(&w);
            let stage = match (id, lit, heat) {
                ("mon_gas_zombie", false, 0) => "fuel",
                ("mon_gas_zombie", false, _) => {
                    assert_eq!((heat, peak), (1, 1));
                    "spark"
                }
                ("mon_gas_zombie", true, _) => {
                    assert_eq!((heat, peak, ablaze(&w)), (83, 3, 33));
                    assert_eq!(sound, [110]);
                    "fuel_lit"
                }
                (_, false, _) => {
                    assert_eq!(heat, 0);
                    "burner"
                }
                (_, true, 0) => "fizzle",
                _ => {
                    assert_eq!((heat, peak, ablaze(&w)), (15, 3, 13));
                    assert_eq!(sound, [140]);
                    "flash"
                }
            };
            if !matches!(stage, "fuel_lit" | "flash") {
                assert!(sound.is_empty(), "{stage}");
            }
            let body = matches!(stage, "burner" | "fizzle");
            assert_eq!(w.corpses().count(), usize::from(body), "{stage}");
            resume(setup(), &w);
            *seen.entry(stage).or_insert(0) += 1;
        }
    }
    assert_eq!(seen.values().sum::<i32>(), 64);
    assert_eq!((seen["fuel_lit"], seen["burner"]), (16, 16));
    for coin in ["fuel", "spark", "fizzle", "flash"] {
        assert!(seen[coin] >= 3, "{seen:?}");
    }
}

/// The fire of a death is shared evenly by the squares of each ring. Around
/// the burner the capture holds 3, then 1 on all eight neighbors and on four
/// squares of the second ring. A corridor leaves two neighbors, which take 3
/// each, and closed walls keep the fire inside.
#[test]
fn fire_is_thin_in_the_open_and_dense_between_walls() {
    let blazing = |tiles: &[(Point, &str, Option<&str>)]| {
        let mut w = Arena {
            tiles,
            ..Arena::default()
        }
        .with(&[("mon_zombie_flamer", CENTER)]);
        let burner = w.zombies[0].clone();
        w.spread_fire(&burner, 15);
        w
    };
    let level = |w: &World, dx, dy| w.field_at(at(dx, dy), Fire);
    let open = blazing(&[]);
    for dy in -1..=1 {
        for dx in -1..=1 {
            let expected = if (dx, dy) == (0, 0) { 3 } else { 1 };
            assert_eq!(level(&open, dx, dy), expected);
        }
    }
    assert_eq!((total(&open, Fire), ablaze(&open)), (15, 13));

    let walls: Vec<_> = (-3..=3)
        .flat_map(|dx| [(at(dx, -1), "t_wall", None), (at(dx, 1), "t_wall", None)])
        .collect();
    let corridor = blazing(&walls);
    let row: Vec<_> = (-3..=3).map(|dx| level(&corridor, dx, 0)).collect();
    assert_eq!(row, [0, 3, 3, 3, 3, 3, 0]);

    let cell: Vec<_> = walls
        .iter()
        .copied()
        .chain([(at(-1, 0), "t_wall", None), (at(1, 0), "t_wall", None)])
        .collect();
    let closed = blazing(&cell);
    assert_eq!((total(&closed, Fire), ablaze(&closed)), (3, 1));
}

/// BN burns a new fire of D seconds at once and then D + 1 more times, for
/// 5 to 10 points on flesh and 10 to 20 on plants. Bone takes nothing and
/// heat armor above the roll stops everything, so both go out at the second
/// tick. The monsters are damaged by nothing else.
#[test]
fn burn_ticks_depend_on_duration_and_material() {
    for (id, seconds, ticks, damage) in [
        ("mon_zombie", 0, 2, 5..=10),
        ("mon_zombie", 4, 6, 5..=10),
        ("mon_wasp", 6, 8, 5..=10),
        ("mon_triffid", 1, 3, 10..=20),
        ("mon_skeleton_brute", 4, 0, 0..=0),
        ("mon_zombie_armored", 4, 0, 0..=0),
    ] {
        let mut w = single(id);
        let mut losses = vec![ignite(&mut w, seconds)];
        while w.monsters()[0].burning_until() != 0 {
            let before = w.monsters()[0].hp;
            w.advance_time(SECOND).unwrap();
            losses.push(before - w.monsters()[0].hp);
            assert!(losses.len() < 20, "{id}");
        }
        assert!(losses.iter().all(|n| damage.contains(n)), "{id} {losses:?}");
        assert_eq!(losses.len(), ticks.max(2), "{id} {losses:?}");
        let hp = w.monsters()[0].hp;
        w.advance_time(3 * SECOND).unwrap();
        assert_eq!(w.monsters()[0].hp, hp, "{id}");
    }
}

/// Heat armor of 5 stops the weakest roll on a smoker. In the native capture
/// a stopped first tick leaves the whole duration in the save, and only the
/// next tick can put the fire out. Look for seeds where that tick gets through:
/// the smoker must burn on instead of being saved by its first lucky roll.
#[test]
fn a_stopped_first_tick_does_not_put_the_fire_out() {
    let (mut resisted, mut burned_on) = (0, 0);
    for seed in 0..60 {
        let setup = || {
            Arena {
                seed,
                ..Arena::default()
            }
            .with(&[("mon_zombie_smoker", CENTER)])
        };
        let mut w = setup();
        w.advance_time(SECOND).unwrap();
        if ignite(&mut w, 4) > 0 {
            continue;
        }
        resisted += 1;
        let left = |w: &World| {
            w.monsters()[0]
                .burning_until()
                .saturating_sub(w.elapsed_moves())
        };
        assert_eq!(left(&w), 500);
        let hp = w.monsters()[0].hp;
        w = resume(setup(), &w);
        w.advance_time(SECOND).unwrap();
        let burns = w.monsters()[0].hp < hp;
        assert_eq!(left(&w), if burns { 400 } else { 0 }, "seed {seed}");
        burned_on += u32::from(burns);
    }
    assert!(resisted > 0 && burned_on > 0, "{resisted} {burned_on}");
}

/// More fuel adds to the seconds that are left, without a second first
/// tick, and no fire holds more than 50 seconds.
#[test]
fn feeding_a_fire_extends_it_up_to_the_cap() {
    let mut w = single("mon_zombie");
    let left = |w: &World| w.monsters()[0].burning_until() - w.elapsed_moves();
    assert!(ignite(&mut w, 2) > 0);
    assert_eq!(left(&w), 300);
    w.advance_time(SECOND).unwrap();
    assert_eq!(left(&w), 200);
    assert_eq!(ignite(&mut w, 3), 0);
    assert_eq!(left(&w), 500);
    assert_eq!(ignite(&mut w, 200), 0);
    assert_eq!(left(&w), 5100);
    resume(single("mon_zombie"), &w);
}

/// Only flames of intensity two and three set a body alight. Liquid
/// and fireproof bodies stay unlit in any flame, and so does the cleaner
/// bot, whose steel takes all the heat of the field.
#[test]
fn only_larger_flames_ignite_flammable_monsters() {
    for (id, level, lit) in [
        ("mon_wasp_pupa", 1, false),
        ("mon_wasp_pupa", 2, true),
        ("mon_wasp_pupa", 3, true),
        ("mon_blob_brain", 3, false),
        ("mon_tankbot", 3, false),
        ("mon_hazmatbot", 3, false),
    ] {
        let mut w = single(id);
        w.add_field(CENTER, Fire, level).unwrap();
        let hp = w.monsters()[0].hp;
        let position = w.monsters()[0].position;
        w.advance_time(SECOND).unwrap();
        let m = &w.monsters()[0];
        assert_eq!(position, CENTER);
        assert_eq!(m.burning_until() > w.elapsed_moves(), lit, "{id} {level}");
        let contact = match (id, level) {
            // 3 for flesh with 2-6, 6-12 or 10-20, plus the first tick.
            ("mon_wasp_pupa", 1) => 5..=9,
            ("mon_wasp_pupa", 2) => 9 + 5..=15 + 10,
            ("mon_wasp_pupa", _) => 13 + 5..=23 + 10,
            ("mon_blob_brain", _) => 10..=20,
            _ => 0..=0,
        };
        assert!(
            contact.contains(&(hp - m.hp)),
            "{id} {level}: {}",
            hp - m.hp
        );
    }
    let flammable = |id| {
        checkout()
            .monster_definition(id)
            .is_some_and(MonsterDefinition::flammable)
    };
    assert!(flammable("mon_zombie") && !flammable("mon_mech_combat"));
}

/// Nobody is credited with a death in a flame or by burning. Before v0.206
/// a death in the flame counted as the survivor's kill. Worlds without the
/// detailed hazard rules damage monsters in another place and must agree.
#[test]
fn fire_kills_belong_to_nobody_under_the_new_rules() {
    for (blasts, hazards, by_field, kills) in [
        (true, true, true, 0),
        (true, true, false, 0),
        (false, true, true, 1),
        (true, false, true, 0),
        (false, false, true, 1),
    ] {
        let setup = || {
            Arena {
                blasts,
                hazards,
                ..Arena::default()
            }
            .with(&[("mon_zombie", CENTER)])
        };
        let mut w = setup();
        w.zombies[0].hp = 1;
        if by_field {
            w.add_field(CENTER, Fire, 3).unwrap();
        } else {
            w.zombies[0].timers.burning_until = 500;
        }
        w.advance_time(SECOND).unwrap();
        assert!(w.monsters().is_empty());
        assert_eq!(
            (w.kills(), w.corpses().count()),
            (kills, 1),
            "{blasts} {hazards}"
        );
        resume(setup(), &w);
    }
}

/// The last tick arrives after the final second and still finds the zombie
/// alight, so its fuel must explode. One action and separate waits agree on
/// the moment, and the wait resumes from a save in the middle of the fire.
#[test]
fn a_burning_death_does_not_depend_on_saves_or_action_length() {
    let lit = |health: Option<u16>| {
        let mut w = single("mon_gas_zombie");
        w.advance_time(SECOND).unwrap();
        w.zombies[0].hp = health.unwrap_or(w.zombies[0].hp);
        ignite(&mut w, 3);
        w
    };
    // Give the victim exactly the health that all five ticks remove.
    let mut probe = lit(None);
    probe.advance_time(6 * SECOND).unwrap();
    let health = checkout().monster_definition("mon_gas_zombie").unwrap().hp;
    let mut one = lit(Some(health - probe.monsters()[0].hp));
    let mut split = one.clone();
    one.advance_clock(Outcome::Waited, 0, 6 * SECOND, one.load());
    for step in [50, 100, 137, 63, 49, 1] {
        assert_eq!(split.monsters().len(), 1);
        split.advance_time(step).unwrap();
        split = resume(single("mon_gas_zombie"), &split);
    }
    split.advance_time(2 * SECOND).unwrap();
    assert!(one.monsters().is_empty() && split.monsters().is_empty());
    assert_eq!((one.kills(), split.kills()), (0, 0));
    let fates = |w: &World| {
        serde_json::to_value(w.snapshot().unwrap()).unwrap()["lifecycle"]["zones"].clone()
    };
    assert_eq!(fates(&one), fates(&split));
    assert_eq!(heard(&one), [110]);
    assert!(total(&split, Fire) > 0);

    // A creature that outlives its fire keeps the same health either way.
    let mut one = single("mon_zombie");
    one.advance_time(SECOND).unwrap();
    ignite(&mut one, 4);
    one.advance_time(250).unwrap();
    let mut copy = resume(single("mon_zombie"), &one);
    assert!(copy.monsters()[0].burning_until() > copy.elapsed_moves());
    for w in [&mut one, &mut copy] {
        w.advance_time(500).unwrap();
    }
    assert_eq!(one.monsters(), copy.monsters());
    assert_eq!(one.monsters()[0].burning_until(), 0);
    resume(single("mon_zombie"), &one);
}

/// A saved clock is a whole number of seconds and at most 51 of them away,
/// on a creature that can burn, in a campaign that has these rules.
#[test]
fn forged_fire_clocks_are_rejected() {
    let refuse = |w: &World, fresh: World<'static>, until: u64| {
        let mut state = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        state["zones"][0]["monsters"][0]["timers"] =
            json!({"ready":{},"holding_until":0,"burning_until":until});
        let saved = serde_json::from_value(state).unwrap();
        let mut fresh = fresh;
        fresh.restore_snapshot(&saved, |_| unreachable!())
    };
    let message = |result: anyhow::Result<()>| result.unwrap_err().root_cause().to_string();
    let mut w = single("mon_zombie");
    let start = refuse(&w, single("mon_zombie"), 200);
    assert_eq!(message(start), "invalid monster fire clock");
    ignite(&mut w, 4);
    w.advance_time(SECOND).unwrap();
    for (until, valid) in [(200, true), (250, false), (5200, true), (5300, false)] {
        let result = refuse(&w, single("mon_zombie"), until);
        assert_eq!(result.is_ok(), valid, "{until}: {result:?}");
        if !valid {
            assert_eq!(message(result), "invalid monster fire clock");
        }
    }
    let old = || {
        Arena {
            blasts: false,
            ..Arena::default()
        }
        .with(&[("mon_zombie", CENTER)])
    };
    let robot = || single("mon_turret_searchlight");
    let liquid = || single("mon_blob");
    for (fresh, valid) in [
        (&old as &dyn Fn() -> World<'static>, false),
        (&robot, true),
        (&liquid, false),
    ] {
        let mut w = fresh();
        w.advance_time(SECOND).unwrap();
        assert_eq!(refuse(&w, fresh(), 300).is_ok(), valid);
    }
}

/// A full stack under the zombie blocks its death. The hit, the fire that
/// started with it and the explosion must all be undone together.
#[test]
fn a_blocked_death_in_a_flame_leaves_the_monster_unlit() {
    let mut w = single("mon_gas_zombie");
    w.zombies[0].hp = 1;
    w.zombies[0].loot = vec![(checkout().item_kind("rock").unwrap(), 1)];
    w.add_field(CENTER, Fire, 3).unwrap();
    w.items.last_id = u64::MAX;
    w.advance_time(SECOND).unwrap();
    let m = &w.monsters()[0];
    assert_eq!((m.hp, m.burning_until()), (1, 0));
    assert_eq!(w.field_at(at(1, 1), Fire), 0);
}

/// Evolution replaces the timers of a monster. A body that still burns must
/// keep its fire, and one that cannot burn must lose it, because a save
/// with a lit fireproof monster would be refused.
#[test]
fn evolution_keeps_the_fire_only_on_a_flammable_body() {
    for (next, until) in [("mon_zombie_tough", 500), ("mon_tankbot", 0)] {
        let mut w = single("mon_zombie");
        ignite(&mut w, 4);
        let next = checkout().monster_definition(next).unwrap();
        w.zombies[0].transform(next);
        assert_eq!(w.monsters()[0].burning_until(), until, "{}", next.id);
    }
}
