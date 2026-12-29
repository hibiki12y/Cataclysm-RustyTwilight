//! `mattack::chickenbot`: a taser beside the target, a rifle from 4 squares on
//! and a grenade launcher from 12. Rifle and launcher fire through the guns of
//! the monsters, so rounds, cover and blasts are the same as for a turret.

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use super::{
    named::{declared, remembers, AttackText, Handles, Memory, NamedAttack, Performed, Plan, Turn},
    spell_attacks::afflict,
    Monster, World, SECOND,
};
use crate::{
    catalog::CreatureSize,
    world::{combat::Target, death::KillCredit, gates, ranged::BlastQueue},
    Map, MonsterAttitude, SpecialAttack,
};

const ID: &str = "CHICKENBOT";
const RIFLE: (&str, &str) = ("m4a1", "556");
const LAUNCHER: (&str, &str) = ("mgl", "40x46mm_m433");
/// How far a robot of the survivor looks for an enemy.
const RANGE: u16 = 38;

pub(super) const CHICKENBOT: NamedAttack = NamedAttack {
    handles: Handles::Id(ID),
    wave: gates::COMBAT_CHICKENBOT,
    name: AttackText::new("치킨 워커 사격", "Chicken walker fire"),
    accepts: |data, _, _| {
        [RIFLE, LAUNCHER]
            .iter()
            .all(|(gun, round)| data.has_item(gun) && data.has_item(round))
    },
    cooldown: declared,
    prepare,
    perform,
    switches_off: false,
    memory: Some(remembers::<Lock>),
};

/// BN `effect_targeted`: the robot has warned the survivor and may fire. The
/// rifle and the launcher share it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Lock {
    until: u64,
}

impl Memory for Lock {
    fn validate(&self, _: &World<'_>, _: &Map<'_>, _: &Monster<'_>, now: u64) -> Result<()> {
        // Eight seconds of the rifle and three more for each shot in them.
        ensure!(
            self.until <= now.saturating_add(15 * SECOND),
            "invalid target lock"
        );
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Weapon {
    Taser,
    Rifle,
    Launcher,
}

/// The weapon for a target, in BN's order. `None` beyond its range too, where
/// BN only waits for the next try.
fn weapon(world: &World<'_>, slot: usize, foe: Target) -> Option<Weapon> {
    let actor = &world.zombies[world.monster_index(slot)?];
    let at = world.target_square(foe)?;
    let distance = world.distance_to(actor.position, at);
    let clear = !friendly(world, actor) || world.distance_to(at, world.player) >= 6;
    let close = world.boarded_vehicle().is_some() && distance >= 6;
    let wanted = if distance == 1 {
        Weapon::Taser
    } else if clear && (distance >= 12 || close) {
        Weapon::Launcher
    } else if distance >= 4 {
        Weapon::Rifle
    } else {
        return None;
    };
    // BN `power_rating`. A person always rates enough for the launcher.
    let cap = match foe {
        Target::Monster(prey) => {
            let prey = &world.zombies[world.monster_index(prey)?];
            let def = world.monster_definition(prey.kind)?;
            let size = CreatureSize::of_penalty(def.combat.size_penalty) as u8;
            size + 2 * u8::from(def.flags.contains("ELECTRONIC"))
        }
        _ => 3,
    };
    match (wanted, cap) {
        (Weapon::Taser, _) => Some(Weapon::Taser),
        (_, 0 | 1) => None,
        (Weapon::Launcher, 3..) => (distance <= RANGE).then_some(Weapon::Launcher),
        _ => (distance <= 20).then_some(Weapon::Rifle),
    }
}

fn friendly(world: &World<'_>, actor: &Monster<'_>) -> bool {
    actor.attitude(world.player) == MonsterAttitude::Friend
}

/// BN `auto_find_hostile_target`: the nearest enemy in sight with nobody of
/// the survivor's side on the way.
fn quarry(world: &World<'_>, actor: &Monster<'_>, now: u64) -> Option<Target> {
    let gap = |m: &Monster<'_>| world.distance_to(actor.position, m.position);
    let mut foes: Vec<_> = world
        .zombies
        .iter()
        .filter(|m| {
            m.attitude(world.player) == MonsterAttitude::Attack
                && gap(m) <= RANGE
                && world.sees_actor_at(actor, m.position, 100, now)
        })
        .collect();
    foes.sort_by_key(|m| gap(m));
    let mut safe = foes.into_iter().filter(|m| {
        let mut way = actor.position.line_to(m.position);
        way.all(|p| !world.protected_square(p) && world.npc_at(p).is_none())
    });
    safe.next().map(|m| Target::Monster(m.spawn_index))
}

fn locked(actor: &Monster<'_>, now: u64) -> bool {
    actor
        .recall::<Lock>(ID)
        .is_some_and(|lock| lock.until > now)
}

fn prepare(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    let actor = &world.zombies[world.monster_index(turn.slot)?];
    if actor.disarmed() || actor.is_docile() {
        return None;
    }
    let foe = if friendly(world, actor) {
        quarry(world, actor, turn.now)?
    } else {
        turn.foe?
    };
    if matches!(foe, Target::Vehicle { .. }) {
        return None;
    }
    let warns = foe == Target::Player && !locked(actor, turn.now);
    let cost = match weapon(world, turn.slot, foe)? {
        Weapon::Taser => 200,
        Weapon::Rifle if warns => 100,
        Weapon::Rifle | Weapon::Launcher => 150,
    };
    Some(Plan {
        cost,
        target: Some(foe),
        square: world.target_square(foe),
    })
}

fn perform(world: &mut World<'_>, turn: &Turn<'_>, plan: &Plan) -> Performed {
    let (Some(foe), Some(index)) = (plan.target, world.monster_index(turn.slot)) else {
        return Performed::No;
    };
    let Some(weapon) = weapon(world, turn.slot, foe) else {
        return Performed::No;
    };
    if weapon == Weapon::Taser {
        // Not in every turn, and nothing else at this range.
        if world.combat_state().rolls.below(2) != 0 {
            return Performed::No;
        }
        return shock(world, turn, index, foe);
    }
    let actor = &world.zombies[index];
    let (at, lock) = (actor.position, actor.recall::<Lock>(ID));
    if foe == Target::Player && !locked(actor, turn.now) {
        let seconds = if weapon == Weapon::Rifle { 8 } else { 5 };
        set_lock(world, turn, turn.now + seconds * SECOND);
        world.noise(at, 60, turn.now);
        if weapon == Weapon::Rifle {
            return Performed::Saying(AttackText::new("삑삑거리는 소리", "beep-beep."));
        }
        afflict(world, "laserlocked", 3, turn.now);
        return Performed::Saying(if world.has_mutation("PROF_CHURL") {
            AttackText::new(
                "그 앙마노미 날 지켜본다아!",
                "Thee eye o dat divil be upon me!",
            )
        } else {
            AttackText::new(
                "이 광점들은 당신에게 썩 이로울 것 같지는 않습니다...",
                "Those laser dots don't seem very friendly…",
            )
        });
    }
    let seen = world.can_see(at);
    let (gun, round) = if weapon == Weapon::Rifle {
        RIFLE
    } else {
        LAUNCHER
    };
    let Some(gun) = world.map.catalog().coded_gun(gun, round) else {
        return Performed::No;
    };
    if !world.fire_coded_gun(turn.slot, &gun, foe, turn.now) {
        return empty(world, weapon, at, turn.now);
    }
    if let (Target::Player, Some(lock)) = (foe, lock) {
        set_lock(world, turn, lock.until + 3 * SECOND);
    }
    if !seen {
        return Performed::Yes;
    }
    Performed::Saying(if weapon == Weapon::Rifle {
        AttackText::new(
            "%s(이)가 소총을 발사합니다!",
            "The %s opens up with its rifle!",
        )
    } else {
        AttackText::new(
            "%s(이)가 유탄을 발사합니다!",
            "The %s's grenade launcher fires!",
        )
    })
}

fn set_lock(world: &mut World<'_>, turn: &Turn<'_>, until: u64) {
    world.set_attack_memory(turn.slot, ID, Some(&Lock { until }));
}

/// The sound of a gun without rounds.
fn empty(world: &mut World<'_>, weapon: Weapon, at: crate::Point, now: u64) -> Performed {
    if world.combat_state().rolls.below(3) == 0 {
        let volume = if weapon == Weapon::Rifle { 50 } else { 60 };
        world.noise(at, volume, now);
        return Performed::Saying(AttackText::new("철컥 하는 소리", "a chk!"));
    }
    if world.combat_state().rolls.below(4) == 0 {
        world.noise(at, 60, now);
        return Performed::Saying(AttackText::new("뿝 하는 소리", "boop!"));
    }
    Performed::Yes
}

/// BN `mattack::taze`.
fn shock(world: &mut World<'_>, turn: &Turn<'_>, index: usize, foe: Target) -> Performed {
    let damage = 1 + world.combat_state().rolls.below(5);
    match foe {
        Target::Player => {
            if world.uncanny_evade(turn.now) {
                return Performed::Yes;
            }
            if world.monster_strike(index, turn.now, Some(SpecialAttack::Tazer)) {
                return Performed::Saying(AttackText::new(
                    "%s(이)가 당신을 감전시킵니다!",
                    "The %s shocks you!",
                ));
            }
        }
        Target::Monster(prey) => {
            if let Some(prey) = world.monster_index(prey) {
                let mut blasts = BlastQueue::default();
                world.strike_as(prey, damage as u32, KillCredit::Other, &mut blasts);
                blasts.resolve(world);
            }
        }
        Target::Resident(id) => world.hurt_npc(id, damage as u16),
        Target::Vehicle { .. } => return Performed::No,
    }
    Performed::Yes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        world::tactics::{named, spell_attacks::tests::field},
        Point,
    };

    /// The robot `gap` squares east of the survivor.
    fn walker(gap: u16) -> World<'static> {
        let mut w = field("mon_chickenbot", Point { x: 4 + gap, y: 24 }, &[]);
        w.enable_ranged().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        w.enable_weapon_attacks().unwrap();
        w.enable_monster_guns().unwrap();
        w
    }

    fn act(w: &mut World<'_>, foe: Option<Target>, now: u64) -> Option<(u32, Performed)> {
        let def = w.map.catalog().monster_definition("mon_chickenbot")?;
        let attack = &def.tactics.declared[ID];
        assert!(named::rule(w.map.catalog(), def, attack).is_some());
        let turn = Turn {
            slot: w.zombies[0].spawn_index,
            now,
            foe,
            attack,
        };
        let plan = prepare(w, &turn)?;
        let done = perform(w, &turn, &plan);
        Some((plan.cost, done))
    }

    fn says(done: &Performed, en: &str) -> bool {
        matches!(done, Performed::Saying(line) if line.en.contains(en))
    }

    /// What: the weapon at each distance. Why: BN has a gap at 2 and 3
    /// squares, the rifle ends at 20 and the launcher at 38. How: ask at the
    /// first and last square of every band.
    #[test]
    fn the_distance_picks_the_weapon() {
        let pick = |gap| weapon(&walker(gap), 0, Target::Player);
        assert_eq!(pick(1), Some(Weapon::Taser));
        assert_eq!([pick(2), pick(3)], [None, None]);
        assert_eq!([pick(4), pick(11)], [Some(Weapon::Rifle); 2]);
        assert_eq!([pick(12), pick(38)], [Some(Weapon::Launcher); 2]);
        assert_eq!(pick(39), None);
    }

    /// What: the rifle warns first and then fires bursts of four rounds. Why:
    /// BN gives the survivor eight seconds after the beep, and each burst
    /// adds three. How: act twice at 8 squares and count the rounds, then
    /// after the lock is over.
    #[test]
    fn the_rifle_warns_and_then_fires() {
        let mut w = walker(8);
        let (cost, done) = act(&mut w, Some(Target::Player), 0).unwrap();
        assert!(cost == 100 && says(&done, "beep"), "{done:?}");
        assert_eq!(w.zombies[0].ammunition()["556"], 1000);
        let (cost, done) = act(&mut w, Some(Target::Player), 400).unwrap();
        assert!(cost == 150 && says(&done, "rifle"), "{done:?}");
        assert_eq!(w.zombies[0].ammunition()["556"], 996);
        assert_eq!(w.zombies[0].recall::<Lock>(ID).unwrap().until, 1100);
        let (cost, _) = act(&mut w, Some(Target::Player), 1100).unwrap();
        assert_eq!(cost, 100);
    }

    /// What: the launcher marks the survivor with a laser, and its grenade
    /// hurts. Why: BN warns before the first shot, and a save between the two
    /// must keep the lock. How: act twice at 14 squares with a save between
    /// them, then look for the damage and the spent round.
    #[test]
    fn the_launcher_marks_and_then_fires() {
        let mut w = walker(14);
        let (cost, done) = act(&mut w, Some(Target::Player), 0).unwrap();
        assert!(cost == 150 && says(&done, "laser dots"), "{done:?}");
        assert!(w.native_modifiers().any(|e| e.id == "laserlocked"));
        assert!(w.blast_sights().is_empty());
        let save = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let mut copy = walker(14);
        let read = serde_json::from_value(save.clone()).unwrap();
        copy.restore_snapshot(&read, |_| anyhow::bail!("no other zones"))
            .unwrap();
        assert_eq!(
            serde_json::to_value(copy.snapshot().unwrap()).unwrap(),
            save
        );
        for w in [&mut w, &mut copy] {
            let (_, done) = act(w, Some(Target::Player), 400).unwrap();
            assert!(says(&done, "grenade launcher"), "{done:?}");
            assert_eq!(w.zombies[0].ammunition()["40x46mm_m433"], 99);
            assert!(w.damage_taken > 0);
        }
        assert_eq!(w.hp, copy.hp);
    }

    /// What: a robot of the survivor shoots enemies 20 squares away without a
    /// warning, a zombie with the rifle and a hulk with a grenade that
    /// explodes, and never one behind the survivor. Why: BN looks 38 squares
    /// far, keeps the launcher for the strong ones and holds fire when a
    /// friend is on the way. How: put one enemy on a side of the survivor.
    #[test]
    fn a_friendly_walker_spares_its_owner() {
        for (x, foe, line) in [
            (34, "mon_zombie", Some("rifle")),
            (34, "mon_zombie_hulk", Some("grenade launcher")),
            (2, "mon_zombie", None),
        ] {
            let mut w = walker(10);
            w.zombies[0].timers.friendly_until = Some(u64::MAX);
            w.spawn_monster(Point { x, y: 24 }, foe).unwrap();
            let done = act(&mut w, None, 0);
            assert_eq!(done.is_some(), line.is_some(), "{done:?}");
            if let (Some((_, done)), Some(line)) = (done, line) {
                assert!(says(&done, line), "{done:?}");
            }
            assert_eq!(w.blast_sights().is_empty(), foe == "mon_zombie");
            assert_eq!(w.damage_taken, 0);
        }
    }
}
