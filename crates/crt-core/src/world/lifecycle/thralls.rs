//! Zombie slaves and the slaughter of pets (`gates::ZOMBIE_THRALLS`): BN's
//! `enzlave_actor`, `make_zlave_finish` and `monexamine::kill_zslave`.
//!
//! A cut body keeps a mark, like BN's item variable `zlave`. A body that
//! rises with a [`Zlave::Bound`] mark is a thrall: a lasting pet that follows
//! and carries but never fights. Its own body gets a new mark.

use super::{Corpse, World};
use crate::character::{MoraleGain, MoraleSubject};
use crate::world::{
    gates,
    movement::elapsed_at_speed,
    work::{Choice, Finish, Job, Order, Plan, Target, Tool, Words, Work, Worker},
};
use crate::{Direction, Monster, Outcome};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

/// BN `monexamine::kill_zslave`.
const SLAUGHTER: u32 = 150;
/// BN moves of 12 seconds, per point of difficulty at first aid 1.
const WORK: u32 = 1200;

/// What was done to a body so that it rises without a will to fight.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Zlave {
    /// It rises as a thrall.
    Bound,
    /// Cut to no purpose: it rises as it was and cannot be cut again.
    Mutilated,
}

/// BN `make_mon_corpse`: the body of a thrall is bound one time in two.
pub(super) fn remains_of_thrall(seed: u64, slot: usize, now: u64) -> Zlave {
    let mut key = crate::fingerprint::Fingerprint::new();
    key.record(&(seed, slot, now, "thrall remains"))
        .expect("event identity");
    if crate::random::Random(key.finish()).below(2) == 0 {
        Zlave::Bound
    } else {
        Zlave::Mutilated
    }
}

/// What the job rolled when the knife first went in, as BN does.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Notes {
    species: String,
    success: i32,
}

pub(in crate::world) const BIND: Job = Job {
    id: "make_zombie_slave",
    wave: gates::ZOMBIE_THRALLS,
    name: ("노예 좀비 만들기", "Create a zombie slave"),
    tools: &[Tool::Quality("CUT_FINE", 1)],
    choices: |w, worker, target| w.thrall_choices(worker, target),
    plan: |w, order| w.plan_thrall(order),
    start: |w, work| w.start_thrall(work),
    ready: |w, work| w.thrall_body(&work.order).map(drop).ok_or_else(gone),
    finish: |w, work| w.finish_thrall(work),
    check: |w, work| w.check_thrall(work),
    ..Job::PLAIN
};

fn words(ko: &str, en: &str) -> Words {
    Words::new(ko, en)
}

fn gone() -> Words {
    words(
        "노예 좀비로 만들 시체가 없습니다!",
        "There's no corpse to make into a zombie slave!",
    )
}

impl World<'_> {
    /// The body that an order names: BN takes one under the survivor.
    fn thrall_body(&self, order: &Order) -> Option<&Corpse> {
        let Target::Corpse(slot) = order.target else {
            return None;
        };
        self.corpses().find(|c| {
            c.slot == slot
                && c.died_at.to_string() == order.pick
                && c.position == self.player
                && self.can_become_thrall(c)
        })
    }

    /// A zombie of a person, of flesh, whole and not cut for this before.
    fn can_become_thrall(&self, body: &Corpse) -> bool {
        let data = self.map.catalog();
        body.zlave.is_none()
            && body.can_rise()
            && data.monster_definition(&body.monster).is_some_and(|def| {
                def.species.contains("ZOMBIE")
                    && def.species.contains("HUMAN")
                    && def.life.materials.contains("flesh")
                    && data.corpse_shelf_seconds(def) > 0
            })
    }

    fn thrall_choices(&self, worker: Worker, target: &Target) -> Vec<Choice> {
        let (Worker::Survivor, &Target::Corpse(slot)) = (worker, target) else {
            return Vec::new();
        };
        self.corpses()
            .filter(|c| c.slot == slot && c.position == self.player)
            .filter(|c| self.can_become_thrall(c))
            .map(|c| Choice {
                pick: c.died_at.to_string(),
                ..Choice::default()
            })
            .collect()
    }

    pub(in crate::world) fn knows_trait(&self, id: &str) -> bool {
        self.has_mutation(id) || self.training().is_some_and(|t| t.has_trait(id))
    }

    fn trait_flag(&self, flag: &str) -> bool {
        self.mutations().any(|m| m.traits.flags.contains(flag))
    }

    /// The morale at or below which the survivor will not do it is
    /// `15 * (level - survival) - 150`.
    fn squeamishness(&self) -> i32 {
        if self.knows_trait("PSYCHOPATH") || self.knows_trait("SAPIOVORE") {
            0
        } else if self.trait_flag("PRED4") {
            5
        } else if self.trait_flag("PRED3") {
            7
        } else {
            9
        }
    }

    /// BN's difficulty, about 22 for a sound ordinary zombie.
    fn thrall_difficulty(&self, body: &Corpse) -> Option<i32> {
        let def = self.map.catalog().monster_definition(&body.monster)?;
        Some(i32::from(body.damage_level()) * 5 + i32::from(def.hp / 10 + def.speed / 5))
    }

    /// The upper end of BN's skill roll.
    fn thrall_skill(&self) -> i32 {
        let dexterity = self.spell_survivor().map_or(8, |s| s.dexterity);
        2 * (i32::from(self.skill("survival"))
            + i32::from(self.skill("firstaid"))
            + i32::from(dexterity / 2))
    }

    fn plan_thrall(&self, order: &Order) -> Result<Plan, Words> {
        let body = self.thrall_body(order).ok_or_else(gone)?;
        if self.skill("survival") < 1 {
            return Err(words(
                "생존 기술이 1 이상이어야 합니다.",
                "You need at least survival 1.",
            ));
        }
        if self.skill("firstaid") < 1 {
            return Err(words(
                "응급처치 기술이 1 이상이어야 합니다.",
                "You need at least first aid 1.",
            ));
        }
        if self.is_riding() {
            return Err(words(
                "탑승 중에는 할 수 없습니다.",
                "You cannot do that while mounted.",
            ));
        }
        if self.boarded_vehicle().is_none()
            && self
                .map
                .at(self.player)
                .is_some_and(|c| c.terrain.flags.contains("DEEP_WATER"))
        {
            return Err(words(
                "수중에서는 할 수 없습니다.",
                "You can't do that while underwater.",
            ));
        }
        let limit = 15 * (self.squeamishness() - i32::from(self.skill("survival"))) - 150;
        if self
            .training()
            .is_some_and(|t| i32::from(t.effective_morale()) <= limit)
        {
            return Err(words(
                "시체를 잘라 노예로 되살릴 마음이 도저히 나지 않습니다.",
                "The prospect of enslaving the corpse is too much for you right now.",
            ));
        }
        let difficulty = self.thrall_difficulty(body).ok_or_else(gone)?.max(1) as u32;
        Ok(Plan {
            moves: difficulty * WORK / u32::from(self.skill("firstaid")),
            note: Some(words(
                "시체가 되살아나면 따라다니며 짐을 싣는 노예가 됩니다.",
                "If it works, it rises as a slave that follows and carries.",
            )),
        })
    }

    /// The roll and the weight on the mind, both at the start as in BN.
    fn start_thrall(&mut self, work: &mut Work) -> Result<()> {
        let body = self.thrall_body(&work.order).context("no body")?.clone();
        let difficulty = self.thrall_difficulty(&body).context("unknown species")?;
        let skill = self.thrall_skill();
        let roll = |rolls: &mut crate::random::Random, top: i32| rolls.below(top as u64 + 1) as i32;
        let success = roll(&mut work.rolls, skill) - roll(&mut work.rolls, difficulty);
        work.notes = serde_json::to_value(Notes {
            species: body.monster,
            success,
        })?;
        self.mourn_thrall()
    }

    fn mourn_thrall(&mut self) -> Result<()> {
        if self.squeamishness() <= 5 {
            return Ok(());
        }
        let share = 5.0 / f64::from(self.skill("survival").max(1));
        let mut bonus = (-50.0 * share) as i32;
        let mut max = (-250.0 * share) as i32;
        if self.knows_trait("PACIFIST") {
            bonus *= 5;
            max *= 3;
        } else if self.trait_flag("PRED1") {
            bonus /= 4;
        } else if self.trait_flag("PRED2") {
            bonus /= 5;
        }
        // The mood ledger holds at most 1000 points either way.
        let (bonus, max) = (bonus.max(-1000), max.max(-1000));
        let gain = MoraleGain {
            kind: "morale_mutilate_corpse",
            subject: MoraleSubject::None,
            bonus,
            max,
            lasts: (1800.0 * share) as i32,
            fades: (180.0 * share) as i32,
            capped: false,
        };
        gain.check(self.map.catalog())?;
        // The job moves the clock, so a game at its first move may take it.
        if let Some(training) = self.training.as_mut().filter(|t| t.has_ledger()) {
            training.add_morale(&gain);
        }
        Ok(())
    }

    /// BN `make_zlave_finish`.
    fn finish_thrall(&mut self, work: &mut Work) -> Result<Finish> {
        let body = self.thrall_body(&work.order).context("no body")?.clone();
        let notes: Notes = serde_json::from_value(work.notes.clone())?;
        let mut rolls = work.rolls;
        let mut success = notes.success;
        let practise = |world: &mut Self, rolls: &mut crate::random::Random, low, high| {
            for skill in ["firstaid", "survival"] {
                let amount = low + rolls.below(u64::from(high - low) + 1) as u32;
                world.practice(skill, amount, 10);
            }
        };
        let (zlave, said) = if success > 0 {
            practise(self, &mut rolls, 2u32, 5u32);
            let zlave = if rolls.below(10) == 0 {
                Zlave::Mutilated
            } else {
                Zlave::Bound
            };
            let said = words(
                "되살아나도 공격하지 못하도록 근육과 힘줄을 잘라 냈습니다.",
                "You remove enough that the zombie won't be able to attack you.",
            );
            (Some(zlave), said)
        } else if success > -20 {
            practise(self, &mut rolls, 3, 6);
            success += 1 + rolls.below(20) as i32;
            let zlave = if success > 0 && rolls.below(5) != 0 {
                Zlave::Bound
            } else {
                Zlave::Mutilated
            };
            let said = words(
                "시체를 난도질했습니다. 되살아나도 공격하지 못할 것 같습니다.",
                "You hack into the corpse. You think it won't be able to attack.",
            );
            (Some(zlave), said)
        } else {
            practise(self, &mut rolls, 1, 8);
            (None, words("", ""))
        };
        let yields = self.yields_enabled();
        let target = self.body_mut(body.slot)?.as_mut().context("no body")?;
        let said = if zlave.is_some() {
            target.zlave = zlave;
            said
        } else {
            if yields {
                let room = 4000u16.saturating_sub(target.damage);
                target.damage += rolls.below(u64::from(room) + 1) as u16;
            }
            if target.damage == 4000 {
                target.smash(yields);
                words(
                    "시체에 칼질을 지나치게 해서 떡이 되었습니다.",
                    "You cut up the corpse too much, it is thoroughly pulped.",
                )
            } else {
                words(
                    "공격하지 못하게 잘라 보았지만 제대로 된 것 같지 않습니다.",
                    "You cut into the corpse, but you don't think you have it right.",
                )
            }
        };
        work.rolls = rolls;
        Ok(Finish {
            said: vec![said],
            next: None,
        })
    }

    fn check_thrall(&self, work: &Work) -> Result<()> {
        let notes: Notes = serde_json::from_value(work.notes.clone())?;
        let Target::Corpse(_) = work.order.target else {
            anyhow::bail!("a thrall without a body");
        };
        ensure!(
            self.in_wave(gates::ZOMBIE_THRALLS)
                && work.order.worker == Worker::Survivor
                && work.order.answer == Default::default()
                && work.order.pick.parse::<u64>().is_ok()
                && self
                    .map
                    .catalog()
                    .monster_definition(&notes.species)
                    .is_some()
                && (-1000..=1000).contains(&notes.success),
            "invalid work on a zombie slave"
        );
        Ok(())
    }

    /// A mark on a body needs the rules that make it.
    pub(super) fn check_zlave(&self, body: &Corpse) -> Result<()> {
        ensure!(
            body.zlave.is_none() || self.in_wave(gates::ZOMBIE_THRALLS),
            "a zombie slave without its rules"
        );
        Ok(())
    }

    pub(in crate::world) fn validate_thrall(&self, m: &Monster<'_>) -> Result<()> {
        ensure!(
            !m.timers.thrall || self.in_wave(gates::ZOMBIE_THRALLS) && m.summon.is_none(),
            "invalid zombie slave"
        );
        Ok(())
    }

    /// The creature beside the survivor that can be reached and seen, also in
    /// a game without leashes.
    fn beside(&self, dir: Direction) -> Option<usize> {
        if !self.in_wave(gates::ZOMBIE_THRALLS) || self.hp == 0 || self.is_riding() {
            return None;
        }
        let at = self.player.neighbor(dir)?;
        self.map.step_cost(self.player, at, self.distance)?;
        self.can_see(at).then_some(())?;
        self.zombies.iter().position(|m| m.position == at)
    }

    pub(in crate::world) fn adjacent_thrall(&self, dir: Direction) -> Option<usize> {
        self.beside(dir).filter(|&i| self.zombies[i].timers.thrall)
    }

    /// BN lists the slaughter of a zombie slave and of a pet of the wild.
    fn slaughter_target(&self, dir: Direction) -> Option<usize> {
        let index = self.beside(dir)?;
        let m = &self.zombies[index];
        let wild = m
            .definition
            .is_some_and(|d| d.categories.contains("WILDLIFE"));
        (m.leash_pet() && (m.timers.thrall || wild) && self.has_butcher_level()).then_some(index)
    }

    pub fn can_slaughter_pet(&self, dir: Direction) -> bool {
        self.slaughter_target(dir).is_some()
    }

    /// Put a pet down without a mark on its body. The client asks first. BN
    /// gives no guilt here: the animal dies with its health left.
    pub fn slaughter_pet(&mut self, dir: Direction) -> Result<()> {
        let index = self
            .slaughter_target(dir)
            .context("no pet to slaughter here")?;
        let load = self.load();
        let elapsed = elapsed_at_speed(SLAUGHTER, self.speed_with_load(load));
        self.clear_action_feedback();
        self.reset_aim();
        ensure!(self.kill_monster(index), "the pet cannot die here");
        self.advance_clock(Outcome::Waited, SLAUGHTER, elapsed, load);
        Ok(())
    }

    /// A thrall walks after the survivor as other friends do. It never
    /// attacks, so it takes no other turn.
    pub(in crate::world) fn advance_thrall(&mut self, index: usize, now: u64) -> bool {
        let pet = &self.zombies[index];
        if pet.leash_state().tied || pet.pet_waiting_at(now) || pet.stats.speed == 0 {
            self.zombies[index].credit = 0;
            return false;
        }
        let slot = pet.spawn_index;
        let moved = self.advance_ally(index, now);
        if self
            .zombies
            .get(index)
            .is_some_and(|m| m.spawn_index == slot)
        {
            self.check_leash_range(index);
        }
        moved
    }
}
