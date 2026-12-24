//! The strange traps of `trapfunc.cpp`, each one for the survivor and for a
//! monster, and the mines that a blast sets off.
use super::*;
use crate::{ExplosionStats, Wave};

const HERE: Point = Point { x: 10, y: 10 };
const TRAP: Point = Point { x: 11, y: 10 };

fn floor(size: u16) -> Map<'static> {
    let data = catalog();
    let cell = Cell {
        terrain: data.terrain("t_floor").unwrap(),
        furniture: None,
    };
    Map::from_cells(data, size, size, vec![cell; usize::from(size).pow(2)])
}

/// An open floor with one trap beside the survivor. `wave` plays the rules
/// of this package.
fn arena(traps: &[(Point, &'static str)], seed: u64, wave: bool) -> World<'static> {
    let mut map = floor(21);
    for &(position, id) in traps {
        map.initial_traps.push(TrapPlacement { position, id });
    }
    let mut w = World::new(map, HERE).unwrap();
    if wave {
        w.enable_wave(Wave::CURRENT).unwrap();
    }
    let mut w = armed(w);
    w.enable_environment(Calendar::default(), 8).unwrap();
    w.enable_radiation(0).unwrap();
    w.enable_needs().unwrap();
    w.enable_disease_progression().unwrap();
    w.enable_parasites().unwrap();
    w.enable_lifecycle(7).unwrap();
    w.enable_traps(seed).unwrap();
    w.enable_trap_deployment(catalog().recipe_catalog().unwrap())
        .unwrap();
    w.enable_trap_effects(seed).unwrap();
    w
}

fn one(id: &'static str, seed: u64) -> World<'static> {
    arena(&[(TRAP, id)], seed, true)
}

/// Set off the trap on `TRAP` by the survivor or by the monster in a slot.
fn fire(w: &mut World<'static>, actor: Option<usize>) {
    let trap = w.active_trap(TRAP).expect("a trap");
    let now = w.elapsed_moves;
    w.trigger_trap(TRAP, trap, actor, false, now);
}

fn reload(w: &World<'static>, mut base: World<'static>) {
    base.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(saved(w), saved(&base));
}

fn slimed(w: &World<'_>) -> bool {
    w.native_modifier_active_at("slimed", w.elapsed_moves / u64::from(MOVES_PER_TURN))
}

const IDS: [&str; 7] = [
    "tr_goo",
    "tr_portal",
    "tr_glow",
    "tr_hum",
    "tr_shadow",
    "tr_drain",
    "tr_snake",
];

/// Before its wave a strange trap is as inert as it was: stepping on it
/// neither spends it, nor hurts, nor makes a sound, nor starts an effect.
#[test]
fn the_strange_traps_wait_for_their_wave() {
    for id in IDS {
        let mut w = arena(&[(TRAP, id)], 8, false);
        let before = saved(&w);
        w.player = TRAP;
        w.on_player_trap();
        assert_eq!(w.damage_taken(), 0, "{id}");
        assert!(
            w.trap_event()
                .map_or(true, |e| e.outcome == TrapOutcome::Spotted),
            "{id}"
        );
        assert_eq!(w.sound_at(TRAP), 0, "{id}");
        assert!(w.monsters().is_empty() && !slimed(&w), "{id}");
        assert!(w.active_trap(TRAP).is_some(), "{id}");
        assert_eq!(saved(&w)["traps"], before["traps"], "{id}");
    }
}

/// Existing traps keep their dice: the same seed gives the same wounds with
/// and without the rules of this package.
#[test]
fn existing_traps_roll_the_same() {
    for id in ["tr_beartrap", "tr_caltrops", "tr_glass", "tr_dissector"] {
        let wounds = |wave| {
            let mut w = arena(&[(TRAP, id)], 21, wave);
            fire(&mut w, None);
            (w.damage_taken(), w.hp())
        };
        assert_eq!(wounds(true), wounds(false), "{id}");
    }
}

/// The goo sticks to both feet, and a third of the time the acid cuts them.
/// The pit is used up either way.
#[test]
fn goo_slimes_the_survivor_and_is_spent() {
    let mut cut = 0;
    for seed in 0..60 {
        let mut w = one("tr_goo", seed);
        fire(&mut w, None);
        assert!(slimed(&w), "seed {seed}");
        assert!(w.active_trap(TRAP).is_none());
        cut += usize::from(w.damage_taken() > 0);
        reload(&w, one("tr_goo", seed));
    }
    assert!((8..=35).contains(&cut), "{cut} of 60");
}

/// A monster that steps in goo turns into a blob with as many hit points as
/// it has speed, a blob grows by 15 speed, and a robot only slows down.
#[test]
fn goo_changes_a_monster_and_the_change_is_saved() {
    let data = catalog();
    let blob = data.monster_definition("mon_blob").unwrap();
    let place = |kind: &str| {
        let mut w = arena(
            &[(TRAP, "tr_goo"), (Point { x: 12, y: 10 }, "tr_goo")],
            8,
            true,
        );
        w.spawn_monster(TRAP, kind).unwrap();
        w
    };
    let mut w = place("mon_zombie");
    fire(&mut w, Some(0));
    let m = &w.monsters()[0];
    assert_eq!(m.kind.id(), "mon_blob");
    assert_eq!(m.stats.speed, blob.speed);
    assert_eq!(m.hp, blob.speed.min(blob.hp));
    reload(&w, place("mon_zombie"));
    // The second pit finds a blob.
    w.zombies[0].position = Point { x: 12, y: 10 };
    let hp = w.monsters()[0].hp;
    let trap = w.active_trap(Point { x: 12, y: 10 }).unwrap();
    let now = w.elapsed_moves;
    w.trigger_trap(Point { x: 12, y: 10 }, trap, Some(0), false, now);
    let m = &w.monsters()[0];
    assert_eq!(m.stats.speed, blob.speed + 15);
    assert_eq!(m.hp, (blob.speed + 15).min(blob.hp), "from {hp}");
    reload(&w, place("mon_zombie"));
    let robot = data.monster_definition("mon_copbot").unwrap();
    assert!(robot.species.contains("ROBOT"));
    let mut w = place("mon_copbot");
    let hp = w.monsters()[0].hp;
    fire(&mut w, Some(0));
    let m = &w.monsters()[0];
    assert_eq!((m.kind.id(), m.hp), ("mon_copbot", hp));
    assert_eq!(m.stats.speed, robot.speed - 15);
    reload(&w, place("mon_copbot"));
}

/// A portal throws whoever steps in it two to twelve squares away.
#[test]
fn portal_teleports_the_survivor_and_a_monster() {
    let mut w = one("tr_portal", 8);
    fire(&mut w, None);
    assert_ne!(w.player(), HERE);
    assert_eq!(w.trap_event().unwrap().effect, Some(TrapEffect::Teleported));
    let mut w = one("tr_portal", 8);
    w.spawn_monster(TRAP, "mon_zombie").unwrap();
    fire(&mut w, Some(0));
    assert_ne!(w.monsters()[0].position, TRAP);
    assert_eq!(w.player(), HERE);
}

/// A glow bathes the survivor in radiation a third of the time, flashes in
/// a quarter of the rest, and otherwise only twinkles: 1/3, 1/6 and 1/2.
#[test]
fn glow_splits_into_radiation_flash_and_nothing() {
    let base = one("tr_glow", 3);
    let (mut rads, mut flash, mut calm) = (0, 0, 0);
    for skip in 0..300 {
        let mut w = base.clone();
        for _ in 0..skip {
            w.roll_trap(1, 2);
        }
        fire(&mut w, None);
        let dose = w.exposure().unwrap().radiation;
        if dose > 0 {
            assert!((1..=30).contains(&dose));
            rads += 1;
        } else if w.sound_at(TRAP) > 0 {
            flash += 1;
        } else {
            calm += 1;
        }
    }
    assert!((75..=125).contains(&rads), "{rads}");
    assert!((30..=70).contains(&flash), "{flash}");
    assert!((125..=175).contains(&calm), "{calm}");
}

/// A monster is burned with acid and slowed to nine tenths a third of the
/// time. It takes no radiation, and the survivor does not feel it.
#[test]
fn glow_burns_and_slows_a_monster() {
    let mut hit = 0;
    for seed in 0..60 {
        let mut w = one("tr_glow", seed);
        w.spawn_monster(TRAP, "mon_zombie").unwrap();
        let (hp, speed) = (w.monsters()[0].hp, w.monsters()[0].stats.speed);
        fire(&mut w, Some(0));
        let m = &w.monsters()[0];
        assert_eq!(w.exposure().unwrap().radiation, 0);
        assert_eq!(w.damage_taken(), 0);
        if m.stats.speed != speed {
            hit += 1;
            assert_eq!(m.stats.speed, (f64::from(speed) * 0.9) as u16);
            assert!(m.hp < hp);
            reload(&w, {
                let mut b = one("tr_glow", seed);
                b.spawn_monster(TRAP, "mon_zombie").unwrap();
                b
            });
        } else {
            assert_eq!(m.hp, hp);
        }
    }
    assert!((8..=35).contains(&hit), "{hit} of 60");
}

/// A hum is loud, whoever makes it, and does not use up the trap.
#[test]
fn hum_is_heard_from_35_to_120() {
    for monster in [false, true] {
        let mut w = one("tr_hum", 5);
        if monster {
            w.spawn_monster(TRAP, "mon_zombie").unwrap();
        }
        fire(&mut w, monster.then_some(0));
        assert!((35..=120).contains(&w.sound_at(TRAP)), "{monster}");
        assert!(w.active_trap(TRAP).is_some());
    }
}

/// The drain takes one hit point from every part of the survivor, and one
/// from a monster's torso.
#[test]
fn drain_takes_one_hit_point() {
    let mut w = one("tr_drain", 5);
    let before = BodyPart::MAIN.map(|p| w.injuries().unwrap().part(p).hp);
    fire(&mut w, None);
    let after = BodyPart::MAIN.map(|p| w.injuries().unwrap().part(p).hp);
    assert!(before.iter().zip(after).all(|(b, a)| b - a == 1));
    let mut w = one("tr_drain", 5);
    w.spawn_monster(TRAP, "mon_zombie").unwrap();
    let hp = w.monsters()[0].hp;
    fire(&mut w, Some(0));
    assert_eq!(w.monsters()[0].hp, hp - 1);
    assert!(w.active_trap(TRAP).is_some());
}

/// The shadow takes shape five squares from the survivor and the trap goes.
/// A monster walks over it unharmed. The birth is saved and loaded again.
#[test]
fn shadow_forms_near_the_survivor_only() {
    let mut w = one("tr_shadow", 5);
    fire(&mut w, None);
    let [shadow] = w.monsters() else {
        panic!("one shadow")
    };
    assert_eq!(shadow.kind.id(), "mon_shadow");
    let (dx, dy) = (
        shadow.position.x.abs_diff(TRAP.x),
        shadow.position.y.abs_diff(TRAP.y),
    );
    assert_eq!(dx.max(dy), 5);
    assert!(w.active_trap(TRAP).is_none());
    assert!(saved(&w).to_string().contains("trap_shadow"));
    reload(&w, one("tr_shadow", 5));
    let mut w = one("tr_shadow", 5);
    w.spawn_monster(TRAP, "mon_zombie").unwrap();
    let before = saved(&w);
    fire(&mut w, Some(0));
    assert_eq!(saved(&w), before);
    assert!(w.active_trap(TRAP).is_some());
}

/// A snake hisses at 40, shadow snakes appear a third of the time for the
/// survivor and for a monster alike, and the trap wears out.
#[test]
fn snake_hisses_and_calls_up_shadow_snakes() {
    for monster in [false, true] {
        let (mut snakes, mut gone) = (0, 0);
        for seed in 0..150 {
            let mut w = one("tr_snake", seed);
            if monster {
                w.spawn_monster(TRAP, "mon_zombie").unwrap();
            }
            let attn = w.weather().map_or(0, |w| w.sound_attenuation);
            fire(&mut w, monster.then_some(0));
            assert!(
                w.sound_at(TRAP) >= 40u8.saturating_sub(attn),
                "{} (attn {attn}) at {seed}, monster {monster}",
                w.sound_at(TRAP)
            );
            let made = w.monsters().len() - usize::from(monster);
            snakes += made;
            gone += usize::from(w.active_trap(TRAP).is_none());
            if made == 1 {
                let m = w.monsters().last().unwrap();
                assert_eq!(m.kind.id(), "mon_shadow_snake");
                assert!(w.active_trap(TRAP).is_none());
            }
            if seed % 30 == 0 {
                let mut base = one("tr_snake", seed);
                if monster {
                    base.spawn_monster(TRAP, "mon_zombie").unwrap();
                }
                reload(&w, base);
            }
        }
        assert!((30..=70).contains(&snakes), "{snakes}");
        assert!(gone >= snakes, "{gone}");
    }
}

fn mine_row(wave: bool) -> World<'static> {
    let mut map = floor(21);
    for x in [12, 13] {
        map.initial_traps.push(TrapPlacement {
            position: Point { x, y: 10 },
            id: "tr_landmine",
        });
    }
    let mut w = World::new(map, HERE).unwrap();
    if wave {
        w.enable_wave(Wave::CURRENT).unwrap();
    }
    let mut w = armed(w);
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_traps(8).unwrap();
    // Eight squares from the blast and six from the second mine, so that only
    // the fragments of the last mine can reach it.
    w.spawn_monster(Point { x: 19, y: 10 }, "mon_zombie")
        .unwrap();
    w
}

/// A strong blast sets off the mines inside it, and each of them goes off
/// once: the creature that only the last mine can reach is hit, and every
/// mine is spent. Without the rules of this package the mines stay armed.
#[test]
fn a_blast_sets_off_the_mines_inside_it_once() {
    let strong = ExplosionStats {
        damage: 200,
        radius: 4,
        fuse: 0,
        fragment_damage: 0,
        fragment_range: 0,
        fragment_type: crate::DamageType::Bullet,
        fragment_armor_percent: 100,
    };
    let mut w = mine_row(true);
    let hp = w.monsters()[0].hp;
    w.blast_at(Point { x: 11, y: 10 }, strong, 0);
    for x in [12, 13] {
        assert!(w.active_trap(Point { x, y: 10 }).is_none(), "{x}");
    }
    assert!(w.monsters().first().map_or(true, |m| m.hp < hp));
    let mut old = mine_row(false);
    old.blast_at(Point { x: 11, y: 10 }, strong, 0);
    assert!(old.active_trap(Point { x: 13, y: 10 }).is_some());
    assert_eq!(old.monsters()[0].hp, hp);
}

/// One chain of blasts sets off the trap of a square only once.
#[test]
fn a_queue_smashes_each_square_once() {
    let mut queue = crate::world::ranged::BlastQueue::default();
    assert!(queue.smash(TRAP));
    assert!(!queue.smash(TRAP));
    assert!(queue.smash(HERE));
}
