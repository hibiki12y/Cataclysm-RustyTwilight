//! Playing with a pet grants a bonding attempt on assignment. Finishing
//! awards the separate timed morale entry. A pause retains actual work.
use super::{Monster, World, MOVES_PER_TURN};
use crate::{fingerprint::Fingerprint, random::Random, Direction, Point};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

const MIN: u32 = 50 * MOVES_PER_TURN;
const MAX: u32 = 125 * MOVES_PER_TURN;
const SECOND: u64 = MOVES_PER_TURN as u64;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct PlayRules {
    pub(in crate::world) rules: u64,
    rolls: Random,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct NativePlay {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(in crate::world) training: bool,
    pub(in crate::world) at: Point,
    pub(in crate::world) total: u32,
    pub(in crate::world) remaining: u32,
    pub(in crate::world) paused: bool,
}

fn valid_work(total: u32, remaining: u32) -> bool {
    (MIN..=MAX).contains(&total) && total % MOVES_PER_TURN == 0 && (1..=total).contains(&remaining)
}

impl NativePlay {
    pub(in crate::world) fn valid(self) -> bool {
        if self.training {
            self.total == super::training::WORK && (1..=self.total).contains(&self.remaining)
        } else {
            valid_work(self.total, self.remaining)
        }
    }
}

/// A zeroed task records the removal of a long native ai_waiting effect.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct PlayTask {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(in crate::world) training: bool,
    pub(in crate::world) total: u32,
    pub(super) remaining: u32,
    pub(in crate::world) paused: bool,
    pub(in crate::world) waiting_until: u64,
}

impl PlayTask {
    /// Work is left, which a later action can take up again.
    pub(in crate::world) fn unfinished(&self) -> bool {
        self.remaining != 0
    }

    /// The API returns only paused or finished work. A live unpaused
    /// activity must be the exact one loaded from the BN save.
    pub(in crate::world) fn can_replace(
        original: Option<Self>,
        current: Option<Self>,
        now: u64,
    ) -> bool {
        current == original
            || now > 0
                && current.map_or(true, |p| {
                    p.paused || p == Self::default() || p.training && p.total == 0
                })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct PetPlayPreview {
    pub min_moves: u32,
    pub max_moves: u32,
    pub min_elapsed_moves: u32,
    pub max_elapsed_moves: u32,
    pub morale_bonus: u16,
    pub remaining_moves: Option<u32>,
    pub paused: bool,
    pub waiting_seconds: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct PetPlayReport {
    /// Work requested at the start of this call, before speed scaling.
    pub moves: u32,
    pub elapsed_moves: u32,
    pub finished: bool,
    pub morale_bonus: u16,
    pub remaining_moves: u32,
}

impl Monster<'_> {
    fn plays(&self) -> bool {
        self.leash_pet() && self.has_monster_flag("CANPLAY")
    }
    pub(in crate::world) fn original_wait(&self) -> u64 {
        // The imported wait stood still inside a carrier.
        let wait = self.native.as_ref().and_then(|m| m.ai_waiting);
        wait.filter(|&s| s > 0)
            .map_or(0, |s| u64::from(s) * SECOND + self.timers.held)
    }
    pub(in crate::world) fn wait_until(&self) -> u64 {
        if let Some(until) = self.timers.stash_wait {
            return until;
        }
        self.timers
            .pet_play
            .map(|p| p.waiting_until)
            .or(self.timers.mount_wait)
            .unwrap_or_else(|| self.original_wait())
    }
    pub(in crate::world) fn pet_waiting_at(&self, now: u64) -> bool {
        now < self.wait_until()
    }
    fn play_task(&self) -> Option<PlayTask> {
        self.timers
            .pet_play
            .filter(|p| !p.training && p.remaining != 0)
    }
}

impl World<'_> {
    pub fn enable_native_pet_play(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.native_pet_feeding_enabled()
                && self.pet_play.is_none()
                && self.training.is_some(),
            "pet play requires a new native campaign with feeding and morale"
        );
        let mut hash = Fingerprint::new();
        hash.record(&(self.native_pet_activity, self.native_pet_morale))?;
        for def in self
            .map
            .catalog()
            .monster_definitions()
            .filter(|d| d.flags.contains("CANPLAY"))
        {
            hash.record(&def.id)?;
        }
        if let Some(a) = self.native_pet_activity.filter(|a| !a.training) {
            let m = self
                .zombies
                .iter_mut()
                .find(|m| m.position == a.at && m.plays())
                .context("missing pet play partner")?;
            m.timers.pet_play = Some(PlayTask {
                training: false,
                total: a.total,
                remaining: a.remaining,
                paused: a.paused,
                waiting_until: m.original_wait(),
            });
        }
        let training = self.training.as_mut().expect("enabled");
        training.pet_play_morale = self.native_pet_morale;
        training.temper_morale = true;
        self.pet_play = Some(PlayRules {
            rules: hash.finish(),
            rolls: Random(self.combat.0 ^ 0x7065_745f_706c_6179),
        });
        Ok(())
    }

    pub fn native_pet_play_enabled(&self) -> bool {
        self.pet_play.is_some()
    }

    fn play_target(&self, dir: Direction) -> Option<usize> {
        self.pet_play?;
        let i = self.adjacent_companion(dir)?;
        self.zombies[i].plays().then_some(i)
    }

    pub fn can_play_with_pet(&self, dir: Direction) -> bool {
        self.play_target(dir).is_some()
    }

    /// ACT_PLAY_WITH_PET and ACT_TRAIN_PET both use speed and the DEX
    /// factor at threshold eight. BN rounds progress, then counts turns.
    pub(super) fn pet_activity_rate(&self) -> u32 {
        let dex = f32::from(self.spell_survivor().map_or(8, |s| s.dexterity));
        let multiplier = 1.0 + (dex - 8.0) / 100.0;
        ((self.speed() as f32 / 100.0 * multiplier * 100.0).round() as u32).max(1)
    }

    pub fn pet_play_preview(&self, dir: Direction) -> Option<PetPlayPreview> {
        let m = &self.zombies[self.play_target(dir)?];
        let task = m.play_task();
        let remaining_moves = task.map(|p| p.remaining);
        let min_moves = remaining_moves.unwrap_or(MIN);
        let max_moves = remaining_moves.unwrap_or(MAX);
        let rate = self.pet_activity_rate();
        Some(PetPlayPreview {
            min_moves,
            max_moves,
            min_elapsed_moves: min_moves.div_ceil(rate) * MOVES_PER_TURN,
            max_elapsed_moves: max_moves.div_ceil(rate) * MOVES_PER_TURN,
            morale_bonus: self.training()?.pet_play_morale(),
            remaining_moves,
            paused: task.is_some_and(|p| p.paused),
            waiting_seconds: m
                .wait_until()
                .saturating_sub(self.elapsed_moves)
                .div_ceil(SECOND),
        })
    }

    pub fn play_with_pet(&mut self, dir: Direction) -> Result<PetPlayReport> {
        self.play_with_pet_for(dir, u32::MAX)
    }

    /// A budget is measured in calendar turns. Work resumes with the
    /// same actor and remaining progress, even after a snapshot restore.
    pub fn play_with_pet_for(&mut self, dir: Direction, turns: u32) -> Result<PetPlayReport> {
        ensure!(turns > 0, "empty pet play interval");
        let index = self.play_target(dir).context("no playable pet")?;
        let actor = &self.zombies[index];
        let rate = self.pet_activity_rate();
        let mut task = actor.play_task().unwrap_or_default();
        if task.paused || task.remaining == 0 {
            // BN draws the prospective duration even when assignment
            // resumes an interrupted job with its own remaining work.
            let rolls = &mut self.pet_play.as_mut().expect("enabled").rolls;
            let sampled = MIN + rolls.below(76) as u32 * MOVES_PER_TURN;
            if task.remaining == 0 {
                task.total = sampled;
                task.remaining = sampled;
            }
            task.paused = false;
            let wait = u64::from(task.remaining.div_ceil(rate)) * SECOND;
            task.waiting_until = actor
                .wait_until()
                .max(self.elapsed_moves)
                .saturating_add(wait);
            self.on_pet_bonding(index);
        }
        let moves = task.remaining;
        let start = self.elapsed_moves;
        let finished = self.advance_pet_task(index, &mut task, turns)?;
        let training = self.training.as_mut().expect("enabled");
        if finished {
            let bonus = 3 + self.pet_play.as_mut().expect("enabled").rolls.below(8) as u16;
            training.finish_pet_play(bonus);
        }
        Ok(PetPlayReport {
            moves,
            elapsed_moves: (self.elapsed_moves - start) as u32,
            finished,
            morale_bonus: training.pet_play_morale(),
            remaining_moves: task.remaining,
        })
    }

    /// Both BN pet activities share an actor reference, a speed clock and
    /// an ai_waiting effect. Only a completed activity clears that effect.
    pub(super) fn advance_pet_task(
        &mut self,
        index: usize,
        task: &mut PlayTask,
        turns: u32,
    ) -> Result<bool> {
        let actor = &self.zombies[index];
        let slot = actor.spawn_index;
        let at = actor.position;
        let mut rate = self.pet_activity_rate();
        let training = task.training;
        let accepts = |m: &Monster<'_>| {
            if training {
                m.has_training_profile()
            } else {
                m.plays()
            }
        };
        self.zombies[index].timers.stash_wait = None;
        self.zombies[index].timers.mount_wait = None;
        self.zombies[index].timers.pet_play = Some(*task);
        self.reset_aim();
        let mut budget = turns;
        let partner = |w: &World<'_>| {
            w.zombies
                .iter()
                .position(|m| m.spawn_index == slot && m.position == at && accepts(m))
        };
        while task.remaining != 0 && budget > 0 {
            // Activity speed is recalculated at each calendar minute.
            let phase =
                (self.imported_effects.map_or(0, |e| e.phase()) + self.elapsed_moves / SECOND) % 60;
            let slice = task
                .remaining
                .div_ceil(rate)
                .min(budget)
                .min(60 - phase as u32);
            let before = self.elapsed_moves;
            let ok =
                self.advance_guided_activity(slice * MOVES_PER_TURN, |w| partner(w).is_some())?;
            let spent = ((self.elapsed_moves - before) / SECOND) as u32;
            task.remaining = task.remaining.saturating_sub(spent.saturating_mul(rate));
            if !ok {
                task.remaining = task.remaining.max(1);
                break;
            }
            budget -= slice;
            rate = self.pet_activity_rate();
        }
        let finished = task.remaining == 0;
        let enough_skill = !task.training
            || self
                .zombies
                .iter()
                .find(|m| m.spawn_index == slot)
                .and_then(|m| m.definition?.pet_training.as_ref())
                .is_some_and(|p| u16::from(self.skill(&p.skill)) >= p.min_skill);
        // The animal may have left the original square during the
        // interrupted turn. Preserve progress on its stable spawn slot.
        if let Some(actor) = self
            .zombies
            .iter_mut()
            .find(|m| m.spawn_index == slot && accepts(m))
        {
            actor.timers.pet_play = if finished {
                if task.training && !enough_skill {
                    Some(PlayTask {
                        training: true,
                        waiting_until: task.waiting_until,
                        ..Default::default()
                    })
                } else {
                    (actor.original_wait() > self.elapsed_moves).then_some(PlayTask::default())
                }
            } else {
                task.paused = true;
                Some(*task)
            };
        }
        Ok(finished)
    }

    pub(in crate::world) fn validate_pet_play(&self, m: &Monster<'_>) -> Result<()> {
        let Some(p) = m.timers.pet_play else {
            return Ok(());
        };
        if p.training {
            return self.validate_train_task(m, p);
        }
        // Each assignment can add at most MAX turns of waiting, even
        // at the minimum rate of one move per turn. A second assignment
        // requires a previous turn or an interruption on a partial turn.
        let assignments = self.elapsed_moves.div_ceil(SECOND).saturating_add(1);
        let limit = m
            .original_wait()
            .max(self.elapsed_moves)
            .saturating_add(assignments.saturating_mul(u64::from(MAX) * SECOND));
        ensure!(
            self.native_pet_play_enabled()
                && (m.plays() || p == PlayTask::default() && m.has_training_profile())
                && (p == PlayTask::default() && m.original_wait() > 0 && self.elapsed_moves > 0
                    || valid_work(p.total, p.remaining) && p.waiting_until <= limit),
            "invalid saved pet play session"
        );
        Ok(())
    }
}
