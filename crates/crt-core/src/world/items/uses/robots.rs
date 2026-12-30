//! BN `iuse::robotcontrol` and `robot_control_finish`: a control laptop talks
//! to the electronic creatures near the survivor.

use anyhow::{ensure, Context, Result};

use super::{UseReport, Used, World};
use crate::{
    random::Random,
    world::{mounts::Allegiance, Monster},
    Point, MOVES_PER_TURN,
};

const ACTION: &str = "ROBOTCONTROL";
const REACH: u16 = 10;
const SECOND: u64 = MOVES_PER_TURN as u64;

/// A hostile robot that the laptop can reach.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RobotTarget {
    /// The number of the creature in saves.
    pub slot: usize,
    pub kind: String,
    /// Where it is, if the survivor sees it.
    pub position: Option<Point>,
    /// No roll of this survivor can take it over.
    pub hopeless: bool,
}

/// What the laptop did, with the types of the creatures.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RobotLine {
    NoEnemies,
    NoFriends,
    Passive(String),
    Combat(String),
    Lost,
    /// The work on this robot begins.
    Starts(String),
    Attack(String),
    Overridden(String),
    ShortCircuit(String),
    TurnsFriendly,
    Refuses,
}

/// Why nobody can work with the laptop now.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RobotDenial {
    Dead,
    Illiterate,
    NeedsGlasses,
}

/// BN `success_chance::robot_override`. `rolls` is empty for the best case.
fn override_chance(
    [computer, intelligence]: [i32; 2],
    difficulty: i32,
    mech: bool,
    rolls: Option<&mut Random>,
) -> f32 {
    let (low, high) = (2.min(intelligence), 2.max(intelligence));
    let (wit, resistance) = match rolls {
        Some(rolls) => (
            low + rolls.below((high - low + 1) as u64) as i32,
            1 + rolls.below(11) as i32,
        ),
        None => (high, 1),
    };
    let skill = (wit + computer) as f32;
    if mech {
        skill - resistance as f32
    } else {
        computer as f32 - (3 * difficulty) as f32 / skill
    }
}

impl Monster<'_> {
    fn hostile_robot(&self) -> bool {
        self.hp > 0 && self.electronic() && self.summon.is_none() && !self.on_survivors_side()
    }

    fn mech(&self) -> bool {
        self.has_monster_flag("RIDEABLE_MECH")
    }
}

impl World<'_> {
    pub fn robot_denial(&self, item: u64) -> Option<RobotDenial> {
        if self.device_denial(item, ACTION).is_some() {
            return Some(RobotDenial::Dead);
        }
        let born = self.training().is_some_and(|t| t.has_trait("ILLITERATE"));
        if self.has_mutation("ILLITERATE") || born {
            return Some(RobotDenial::Illiterate);
        }
        self.cannot_read_small()
            .then_some(RobotDenial::NeedsGlasses)
    }

    fn hacker(&self) -> [i32; 2] {
        let own = self.training().map_or(8, |t| t.stats.intelligence);
        [
            i32::from(self.skill("computer")),
            i32::from(self.effective_intelligence(own)),
        ]
    }

    fn robot_in_reach(&self, m: &Monster<'_>) -> bool {
        m.hostile_robot() && self.distance_to(self.player, m.position) <= REACH
    }

    /// The robots of the list "Choose an endpoint to hack.".
    pub fn hackable_robots(&self) -> Vec<RobotTarget> {
        let hacker = self.hacker();
        let near = self.zombies.iter().filter(|m| self.robot_in_reach(m));
        near.map(|m| {
            let difficulty = m.definition.map_or(0, |def| def.difficulty);
            RobotTarget {
                slot: m.spawn_index,
                kind: m.kind.id().to_owned(),
                position: self.can_see(m.position).then_some(m.position),
                hopeless: override_chance(hacker, difficulty, m.mech(), None) < -2.0,
            }
        })
        .collect()
    }

    /// Spend the charge of one use and `moves`.
    fn work_laptop(&mut self, item: u64, paid: bool, moves: u32) -> Result<()> {
        ensure!(self.robot_denial(item).is_none(), "the laptop is no use");
        let used = self.tool_use(item, ACTION).context("no such laptop")?;
        let mut next = self.clone();
        next.dose_notes.clear();
        let cost = next.charges_of_use(item);
        if paid && cost > 0 {
            let (holder, _) = next.power(item).context("no power")?;
            ensure!(next.drain(holder, cost), "no power");
        }
        let report = UseReport {
            before: used.kind,
            after: used.kind,
            moves,
            care: None,
        };
        self.commit_use(Used {
            world: next,
            report,
        })?;
        Ok(())
    }

    /// The search finds no robot. BN takes the charge for it.
    pub fn search_robots(&mut self, item: u64) -> Result<Vec<RobotLine>> {
        ensure!(self.hackable_robots().is_empty(), "choose a robot");
        self.work_laptop(item, true, 0)?;
        Ok(vec![RobotLine::NoEnemies])
    }

    /// Set every friendly robot to passive or to combat mode.
    pub fn order_robots(&mut self, item: u64, passive: bool) -> Result<Vec<RobotLine>> {
        let mine = |m: &Monster<'_>| m.hp > 0 && m.electronic() && m.on_survivors_side();
        let mut trial = self.clone();
        let mut lines = Vec::new();
        for m in trial.zombies.iter_mut().filter(|m| mine(m)) {
            m.timers.docile = passive;
            m.last_seen = None;
            let kind = m.kind.id().to_owned();
            lines.push(if passive {
                RobotLine::Passive(kind)
            } else {
                RobotLine::Combat(kind)
            });
        }
        trial.work_laptop(item, !lines.is_empty(), MOVES_PER_TURN)?;
        *self = trial;
        if lines.is_empty() {
            lines.push(RobotLine::NoFriends);
        }
        Ok(lines)
    }

    /// Work on the robot in `slot`, then roll whether it changes its side.
    pub fn hack_robot(&mut self, item: u64, slot: usize) -> Result<Vec<RobotLine>> {
        let target = self.monster_index(slot).map(|i| &self.zombies[i]);
        let target = target.filter(|m| self.robot_in_reach(m));
        let kind = target.context("no such robot")?.kind.id().to_owned();
        let [computer, intelligence] = self.hacker();
        let moves = (1000 - 10 * intelligence - 10 * computer).max(100) as u32;
        let mut next = self.clone();
        next.work_laptop(item, true, moves)?;
        let mut lines = vec![RobotLine::Starts(kind)];
        lines.extend(next.finish_override(slot));
        *self = next;
        Ok(lines)
    }

    fn finish_override(&mut self, slot: usize) -> Vec<RobotLine> {
        let found = self.monster_index(slot);
        let Some(index) = found.filter(|&i| self.hp > 0 && self.robot_in_reach(&self.zombies[i]))
        else {
            return vec![RobotLine::Lost];
        };
        let mut rolls = self.lifecycle_rolls(slot, self.elapsed_moves, b"robot_override");
        let m = &self.zombies[index];
        let (kind, mech) = (m.kind.id().to_owned(), m.mech());
        let difficulty = m.definition.map_or(0, |def| def.difficulty);
        let chance = override_chance(self.hacker(), difficulty, mech, Some(&mut rolls));
        let mut lines = vec![RobotLine::Attack(kind.clone())];
        if chance >= 0.0 {
            self.take_robot(index);
            lines.push(RobotLine::Overridden(kind));
        } else if chance >= -2.0 {
            lines.push(RobotLine::ShortCircuit(kind));
            self.hurt_monster(index, 1 + rolls.below(10) as u16);
            if let Some(index) = self.monster_index(slot) {
                if rolls.below(3) == 0 {
                    lines.push(RobotLine::TurnsFriendly);
                    if rolls.below(3) == 0 {
                        self.take_robot(index);
                    } else {
                        let end = self.elapsed_moves + (5 + rolls.below(36)) * SECOND;
                        let m = &mut self.zombies[index];
                        m.change_target_side();
                        m.timers.friendly_until = Some(end);
                    }
                }
            }
        } else {
            lines.push(RobotLine::Refuses);
        }
        self.practice("computer", 10, 99);
        self.invalidate_visibility();
        self.observe();
        lines
    }

    fn take_robot(&mut self, index: usize) {
        let m = &mut self.zombies[index];
        let state = Allegiance {
            friendly: true,
            pet: m.mech().then_some(1),
            paid_until: None,
        };
        m.set_allegiance(state);
        m.change_target_side();
    }
}
