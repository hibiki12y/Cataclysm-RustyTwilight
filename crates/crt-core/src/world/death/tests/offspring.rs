//! Attack live, data-defined parents. Regenerate the initial zone and
//! replay deaths so the snapshot cannot substitute a different family.
use super::*;
use crate::{DamageType, Direction, ExplosionStats, Survivor};
use std::collections::HashSet;

fn family(id: &str) -> World<'static> {
    let mut w = yard(checkout(), id, true);
    w.enable_death_spawns().unwrap();
    w
}

fn scrap(w: &World) -> u32 {
    objects(w, "slime_scrap")
        .iter()
        .map(|it| u32::from(it.count))
        .sum()
}

/// A replacement belongs to a fresh slot. The original worm and rat
/// king vanish, while the pregnant roach also leaves its NORMAL body.
#[test]
fn replacements_survive_parent_and_sibling_deaths() {
    for (parent, child, count, bodies) in [
        ("mon_worm", "mon_halfworm", 2..=2, 0),
        ("mon_graboid", "mon_halfworm", 2..=2, 0),
        ("mon_rat_king", "mon_sewer_rat", 7..=7, 0),
        (
            "mon_pregnant_giant_cockroach",
            "mon_giant_cockroach_nymph",
            1..=3,
            1,
        ),
    ] {
        let mut w = family(parent);
        let seed = w.drop_rolls;
        assert!(w.kill_monster(0));
        assert_eq!(w.drop_rolls, seed);
        assert_eq!((w.kills(), w.corpses().count()), (1, bodies), "{parent}");
        assert!(count.contains(&w.monsters().len()), "{parent}");
        assert_eq!(w.monsters()[0].position, SITE);
        let mut sites = HashSet::new();
        for m in w.monsters() {
            assert_eq!(m.kind.id(), child);
            assert_eq!(m.hp, m.max_hp());
            assert_ne!(m.spawn_index, 0);
            assert_ne!(m.position, w.player());
            assert!(sites.insert(m.position));
        }
        let mut copy = resume(family(parent), &w);
        while !w.monsters().is_empty() {
            assert!(w.kill_monster(0));
            assert!(copy.kill_monster(0));
        }
        assert_eq!(w.kills() as usize, 1 + sites.len());
        assert_eq!(copy.kills(), w.kills());
        resume(family(parent), &w);
    }
}

/// Only the vacated center is legal when the survivor and walls occupy
/// all eight neighbors. A child cannot replace its parent in the ledger.
#[test]
fn sealed_worm_leaves_one_child_on_the_vacated_tile() {
    let room = || {
        let data = checkout();
        let cells = (0..35)
            .map(|i| Cell {
                terrain: data
                    .terrain(if matches!(i, 16 | 17) {
                        "t_dirt"
                    } else {
                        "t_wall"
                    })
                    .unwrap(),
                furniture: None,
            })
            .collect();
        let mut w = World::new(Map::from_cells(data, 7, 5, cells), Point { x: 2, y: 2 }).unwrap();
        w.enable_lifecycle(5).unwrap();
        w.enable_death_effects().unwrap();
        w.enable_death_spawns().unwrap();
        w.spawn_monster(SITE, "mon_graboid").unwrap();
        w
    };
    let mut w = room();
    assert!(w.kill_monster(0));
    assert_eq!(w.monsters().len(), 1);
    assert_eq!(
        (w.monsters()[0].kind.id(), w.monsters()[0].position),
        ("mon_halfworm", SITE)
    );
    resume(room(), &w);
}

/// Both fragments share a mass draw. With each further split that mass
/// decreases until nothing remains but globs. Check each generation.
#[test]
fn slime_mass_controls_both_speed_and_health_across_generations() {
    for id in [
        "mon_blob",
        "mon_blob_large",
        "mon_blob_small",
        "mon_blob_carpet",
        "mon_blob_brain",
        "mon_zombie_hollow",
    ] {
        let mut w = family(id);
        let mut total = 0;
        let mut deaths = 0;
        while !w.monsters().is_empty() {
            let parent = &w.monsters()[0];
            let speed = parent.stats.speed;
            let count = w.monsters().len() - 1;
            assert!(w.kill_monster(0));
            deaths += 1;
            assert!(deaths <= 7);
            let children = &w.monsters()[count..];
            if children.is_empty() {
                assert!(speed <= 50);
                total += 3;
            } else {
                assert_eq!(children.len(), 2);
                let mass = children[0].hp;
                assert!((30..=50).contains(&(speed - mass)));
                for m in children {
                    assert_eq!((m.stats.speed, m.hp, m.max_hp()), (mass, mass, mass));
                    assert_eq!(
                        m.kind.id(),
                        if mass < 50 {
                            "mon_blob_small"
                        } else {
                            "mon_blob"
                        }
                    );
                }
                total += 1;
            }
            assert_eq!(w.kills(), deaths);
            assert_eq!(w.corpses().count(), 0);
            assert_eq!(scrap(&w), total);
            resume(family(id), &w);
        }
        if id == "mon_blob_carpet" {
            assert_eq!((deaths, total), (1, 3));
        }
    }
}

/// An area hit applies once to each original occupant. Two worms die,
/// and their four offspring must survive the same wave uninjured.
#[test]
fn a_blast_cannot_hit_the_actors_it_just_created() {
    let setup = || {
        let mut w = family("mon_worm");
        w.set_survivor(Survivor::new(checkout())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.spawn_monster(SITE.neighbor(Direction::East).unwrap(), "mon_worm")
            .unwrap();
        w
    };
    let mut w = setup();
    w.blast_with_rider(
        SITE,
        ExplosionStats {
            damage: 500,
            radius: 3,
            fuse: 0,
            fragment_damage: 0,
            fragment_range: 0,
            fragment_type: DamageType::Bullet,
            fragment_armor_percent: 100,
        },
        0,
        None,
    );
    assert_eq!(w.kills(), 2);
    assert_eq!(w.monsters().len(), 4);
    assert!(w
        .monsters()
        .iter()
        .all(|m| m.kind.id() == "mon_halfworm" && m.hp == 20));
    assert_eq!(w.combat_report().unwrap().attacks.len(), 2);
    resume(setup(), &w);
}

/// A failed slime drop must not publish the family or advance any RNG.
/// Once a slot is available, retry the hit and compare a clean first try.
#[test]
fn failed_slime_drop_rolls_back_the_entire_split() {
    let mut w = family("mon_blob_large");
    let mut first = w.clone();
    let available = w.items.last_id;
    w.items.last_id = u64::MAX;
    let snapshot = |w: &World| serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let before = snapshot(&w);
    assert!(!w.kill_monster(0));
    assert_eq!(snapshot(&w), before);
    w.items.last_id = available;
    assert!(w.kill_monster(0) && first.kill_monster(0));
    assert_eq!(snapshot(&w), snapshot(&first));
    assert_eq!((w.kills(), w.monsters().len(), scrap(&w)), (1, 2, 1));
    resume(family("mon_blob_large"), &w);
}

/// Late ordinary spawns sort before descendants. Restore them from the
/// original population and check every slot still addresses its own actor.
#[test]
fn adding_an_ordinary_monster_after_a_split_keeps_turn_order() {
    let add = |w: &mut World| w.spawn_monster(Point { x: 0, y: 0 }, "mon_zombie").unwrap();
    let mut w = family("mon_worm");
    assert!(w.kill_monster(0));
    add(&mut w);
    assert_eq!(w.monsters()[0].kind.id(), "mon_zombie");
    for (i, m) in w.monsters().iter().enumerate() {
        assert_eq!(w.monster_index(m.spawn_index), Some(i));
    }
    let mut initial = family("mon_worm");
    add(&mut initial);
    resume(initial, &w);
}

/// Bleeding kills the parent after one second of a longer action. Starting
/// young actors early would credit them for time the parent was still alive.
#[test]
fn a_mid_action_death_uses_the_same_birthday_as_split_waits() {
    let setup = || {
        let mut w = family("mon_pregnant_giant_cockroach");
        w.set_survivor(Survivor::new(checkout())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_corpse_decay().unwrap();
        w.zombies[0].hp = 1;
        w.zombies[0].bleeding = 9;
        w.zombies[0].bleed_seconds = 30;
        w
    };
    for offset in [0, 37, 99] {
        let mut one = setup();
        one.advance_time(offset).unwrap();
        let mut split = one.clone();
        one.advance_clock(Outcome::Waited, 0, 250 - offset, one.load());
        split.advance_time(100 - offset).unwrap();
        assert_eq!(split.kills(), 1);
        assert!(!split.monsters().is_empty());
        assert!(split.monsters().iter().all(|m| m.credit == 0));
        let mut split = resume(setup(), &split);
        split.advance_time(150).unwrap();
        assert_eq!(one.corpses().next().unwrap().died_at, 100);
        assert_eq!(one.corpses().next(), split.corpses().next());
        assert_eq!(one.monsters(), split.monsters(), "offset {offset}");
        resume(setup(), &one);
    }
}

/// Even two healthy siblings of the same species have different origins.
/// A rule change must also be detected before the first family is born.
#[test]
fn child_identity_and_spawn_rules_are_bound_to_the_save() {
    let mut w = family("mon_worm");
    let reject = |value: Value, reason: &str| {
        let snap = serde_json::from_value(value).unwrap();
        let err = family("mon_worm")
            .restore_snapshot(&snap, |_| unreachable!())
            .unwrap_err();
        assert_eq!(err.root_cause().to_string(), reason);
    };
    resume(family("mon_worm"), &w);
    let mut state = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    state["lifecycle"]["offspring_rules"] = json!(0);
    reject(state, "monster lifecycle rules changed");
    assert!(w.kill_monster(0));
    resume(family("mon_worm"), &w);
    let state = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let mut sibling = state.clone();
    let actors = &mut sibling["zones"][0]["monsters"];
    assert_ne!(actors[0]["rules"], actors[1]["rules"]);
    actors[0]["rules"] = actors[1]["rules"].clone();
    reject(sibling, "monster rules changed");
    let mut swapped = state;
    swapped["zones"][0]["monsters"][0]["kind"]["id"] = json!("mon_sewer_rat");
    reject(swapped, "monster rules changed");
}

/// Corrupt the time, parent, shape and count separately. An older
/// campaign cannot acquire new spawn rules by editing its population.
#[test]
fn only_a_dead_parent_can_supply_a_matching_group() {
    let mut w = family("mon_worm");
    assert!(w.kill_monster(0));
    let data = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    resume(family("mon_worm"), &w);
    for (field, value, reason) in [
        ("parent", json!(777), "missing offspring parent"),
        ("at", json!(1), "invalid offspring date"),
        ("brood", json!("Rats"), "invalid offspring parent"),
        ("sites", json!(0), "invalid offspring sites"),
        ("sites", json!(7), "invalid offspring sites"),
        ("sites", json!(513), "invalid offspring sites"),
        ("center", json!({"x":700,"y":18}), "invalid offspring sites"),
    ] {
        let mut edited = data.clone();
        edited["lifecycle"]["zones"]["valley"]["broods"][0][field] = value;
        let saved = serde_json::from_value(edited).unwrap();
        let err = family("mon_worm")
            .restore_snapshot(&saved, |_| unreachable!())
            .unwrap_err();
        assert_eq!(err.root_cause().to_string(), reason, "{field}");
    }
    let mut legacy = yard(checkout(), "mon_worm", true);
    assert!(legacy
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    assert!(legacy.kill_monster(0));
    assert!(legacy.monsters().is_empty());
    assert_eq!(legacy.corpses().count(), 1);
    resume(yard(checkout(), "mon_worm", true), &legacy);
}
