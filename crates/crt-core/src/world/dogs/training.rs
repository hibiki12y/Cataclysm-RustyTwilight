//! ACT_TRAIN_PET uses a fixed hour of work. Assignment only makes the
//! animal wait. A completed attempt consumes the meal and tries to bond.
use super::{Monster, PlayTask, World, MOVES_PER_TURN};
use crate::{fingerprint::Fingerprint, random::Random, Direction};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

pub(super) const WORK: u32 = 3600 * MOVES_PER_TURN;
const SECOND: u64 = MOVES_PER_TURN as u64;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct TrainingRules {
    pub(in crate::world) rules: u64,
    rolls: Random,
}

/// A failed attempt also spends the meal. Keep the friendship marker
/// and imported effects intact so a later feeding can start a fresh day.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct TrainingChange {
    level: u16,
    pub(in crate::world) consumed_meal: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PetTrainingPreview {
    pub level: u16,
    pub max_level: u16,
    pub skill: String,
    pub min_skill: u16,
    pub skill_level: u16,
    pub max_hp: u16,
    pub well_fed: bool,
    pub bonded: bool,
    pub can_train: bool,
    pub paused: bool,
    pub moves: u32,
    pub elapsed_moves: u32,
    pub remaining_moves: Option<u32>,
    pub waiting_seconds: u64,
    pub combat_mount: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct PetTrainingReport {
    pub moves: u32,
    pub elapsed_moves: u32,
    pub remaining_moves: u32,
    pub finished: bool,
    pub success: bool,
    pub level: u16,
    pub max_level: u16,
    pub max_hp: u16,
}

impl Monster<'_> {
    fn original_training_level(&self) -> u16 {
        self.native.as_ref().map_or(0, |m| m.training_level)
    }

    pub fn training_level(&self) -> u16 {
        self.timers
            .pet_training
            .map_or_else(|| self.original_training_level(), |t| t.level)
    }

    pub(in crate::world) fn max_hp_after_training(&self, change: Option<TrainingChange>) -> u16 {
        let level = change.map_or_else(|| self.original_training_level(), |t| t.level);
        self.definition
            .and_then(|d| d.pet_training.as_ref())
            .map_or(self.stats.hp, |p| p.max_hp(self.stats.hp, level))
    }

    pub fn max_hp(&self) -> u16 {
        self.max_hp_after_training(self.timers.pet_training)
    }

    pub(in crate::world) fn trained_melee(&self, base: u16) -> f32 {
        let base = f32::from(base);
        self.definition
            .and_then(|d| d.pet_training.as_ref())
            .map_or(base, |p| p.melee(base, self.training_level()))
    }

    pub(in crate::world) fn trained_dodge(&self, base: u16) -> f32 {
        let base = f32::from(base);
        self.definition
            .and_then(|d| d.pet_training.as_ref())
            .map_or(base, |p| p.dodge(base, self.training_level()))
    }

    /// A saved individual flag and the flags attained by training both
    /// supplement the type's flags, including on older native saves.
    pub fn has_monster_flag(&self, flag: &str) -> bool {
        self.native
            .as_ref()
            .is_some_and(|m| m.monster_flags.contains(flag))
            || self.definition.is_some_and(|d| {
                d.flags.contains(flag)
                    || d.pet_training
                        .as_ref()
                        .is_some_and(|p| p.has_flag(self.training_level(), flag))
            })
    }

    pub(super) fn has_training_profile(&self) -> bool {
        self.leash_pet() && self.definition.is_some_and(|d| d.pet_training.is_some())
    }

    fn training_task(&self) -> Option<PlayTask> {
        self.timers
            .pet_play
            .filter(|t| t.training && t.remaining > 0)
    }
}

impl World<'_> {
    pub fn enable_native_pet_training(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.native_pet_play_enabled()
                && self.pet_training.is_none(),
            "pet training requires a new native campaign with pet play"
        );
        let mut hash = Fingerprint::new();
        for def in self
            .map
            .catalog()
            .monster_definitions()
            .filter(|d| d.pet_training.is_some())
        {
            hash.record(&(&def.id, &def.pet_training))?;
        }
        if let Some(a) = self.native_pet_activity.filter(|a| a.training) {
            let m = self
                .zombies
                .iter_mut()
                .find(|m| m.position == a.at && m.has_training_profile())
                .context("missing training partner")?;
            m.timers.pet_play = Some(PlayTask {
                training: true,
                total: a.total,
                remaining: a.remaining,
                paused: a.paused,
                waiting_until: m.original_wait(),
            });
        }
        self.pet_training = Some(TrainingRules {
            rules: hash.finish(),
            rolls: Random(self.combat.0 ^ 0x7472_6169_6e70_6574),
        });
        Ok(())
    }

    pub fn native_pet_training_enabled(&self) -> bool {
        self.pet_training.is_some()
    }

    fn trainer_is_owner(&self, m: &Monster<'_>) -> bool {
        self.native_avatar_id.is_some()
            && self.bond_state(m).bonded_character_id == self.native_avatar_id
    }

    pub fn pet_training_preview(&self, dir: Direction) -> Option<PetTrainingPreview> {
        self.pet_training?;
        let m = &self.zombies[self.adjacent_companion(dir)?];
        if !m.has_training_profile() {
            return None;
        }
        let p = m.definition?.pet_training.as_ref()?;
        let level = m.training_level();
        let task = m.training_task();
        let remaining_moves = task.map(|t| t.remaining);
        let moves = remaining_moves.unwrap_or(WORK);
        let skill_level = u16::from(self.skill(&p.skill));
        let well_fed = m.well_fed_until() > self.elapsed_moves;
        // A running native job was authorized on assignment. BN checks
        // skill again in the finish handler even when the meal has expired.
        let can_train = task.is_some_and(|t| !t.paused)
            || (!m.has_monster_flag("CANT_TRAIN")
                && level < p.max_level
                && skill_level >= p.min_skill
                && well_fed);
        Some(PetTrainingPreview {
            level,
            max_level: p.max_level,
            skill: p.skill.clone(),
            min_skill: p.min_skill,
            skill_level,
            max_hp: m.max_hp(),
            well_fed,
            bonded: self.trainer_is_owner(m),
            can_train,
            paused: task.is_some_and(|t| t.paused),
            moves,
            elapsed_moves: moves.div_ceil(self.pet_activity_rate()) * MOVES_PER_TURN,
            remaining_moves,
            waiting_seconds: m
                .wait_until()
                .saturating_sub(self.elapsed_moves)
                .div_ceil(SECOND),
            combat_mount: m.has_monster_flag("COMBAT_MOUNT"),
        })
    }

    pub fn can_train_pet(&self, dir: Direction) -> bool {
        self.pet_training_preview(dir).is_some_and(|p| p.can_train)
    }

    pub fn train_pet(&mut self, dir: Direction) -> Result<PetTrainingReport> {
        self.train_pet_for(dir, u32::MAX)
    }

    pub fn train_pet_for(&mut self, dir: Direction, turns: u32) -> Result<PetTrainingReport> {
        ensure!(turns > 0, "empty pet training interval");
        let info = self
            .pet_training_preview(dir)
            .filter(|p| p.can_train)
            .context("pet cannot train")?;
        let index = self
            .adjacent_companion(dir)
            .context("no training partner")?;
        let actor = &self.zombies[index];
        let slot = actor.spawn_index;
        let mut task = actor.training_task().unwrap_or(PlayTask {
            training: true,
            total: WORK,
            remaining: WORK,
            paused: true,
            waiting_until: actor.wait_until(),
        });
        if task.paused {
            task.waiting_until = task
                .waiting_until
                .max(self.elapsed_moves)
                .saturating_add(u64::from(WORK));
            task.paused = false;
        }
        let start = self.elapsed_moves;
        let finished = self.advance_pet_task(index, &mut task, turns)?;
        let mut report = PetTrainingReport {
            moves: info.moves,
            elapsed_moves: (self.elapsed_moves - start) as u32,
            remaining_moves: task.remaining,
            finished,
            success: false,
            level: info.level,
            max_level: info.max_level,
            max_hp: info.max_hp,
        };
        if !finished {
            return Ok(report);
        }
        let index = self
            .zombies
            .iter()
            .position(|m| m.spawn_index == slot)
            .context("missing trained pet")?;
        let m = &self.zombies[index];
        let p = m
            .definition
            .and_then(|d| d.pet_training.as_ref())
            .context("missing training profile")?;
        let skill = u16::from(self.skill(&p.skill));
        if skill < p.min_skill {
            return Ok(report);
        }
        let rating = skill * if self.trainer_is_owner(m) { 20 } else { 10 };
        report.success = rating >= 100
            || u64::from(rating)
                >= self
                    .pet_training
                    .as_mut()
                    .expect("enabled")
                    .rolls
                    .below(101);
        report.max_level = p.max_level;
        report.level = m
            .training_level()
            .saturating_add(u16::from(report.success))
            .min(p.max_level);
        let m = &mut self.zombies[index];
        m.timers.pet_training = Some(TrainingChange {
            level: report.level,
            consumed_meal: true,
        });
        report.max_hp = m.max_hp();
        // BN runs the finish handler before the animal processes the
        // last elapsed turn, including when an old bonding effect expires.
        self.on_pet_bonding_at(index, self.elapsed_moves.saturating_sub(SECOND));
        Ok(report)
    }

    pub(super) fn validate_train_task(&self, m: &Monster<'_>, task: PlayTask) -> Result<()> {
        let assignments = self.elapsed_moves.div_ceil(SECOND).saturating_add(1);
        let limit = m
            .original_wait()
            .max(self.elapsed_moves)
            .saturating_add(assignments.saturating_mul(u64::from(WORK)));
        ensure!(
            self.native_pet_training_enabled()
                && m.has_training_profile()
                && task.waiting_until <= limit
                && (task.total == WORK && (1..=WORK).contains(&task.remaining)
                    || task.total == 0
                        && task.remaining == 0
                        && self.elapsed_moves > 0
                        && !task.paused),
            "invalid saved pet training task"
        );
        Ok(())
    }

    pub(in crate::world) fn validate_pet_training(&self, m: &Monster<'_>) -> Result<()> {
        let Some(change) = m.timers.pet_training else {
            return Ok(());
        };
        let old = m.original_training_level();
        let gained = change.level.saturating_sub(old);
        let legal = m
            .definition
            .and_then(|d| d.pet_training.as_ref())
            .is_some_and(|p| change.level <= p.max_level);
        let converted = self.fungal_monsters_enabled()
            && m.definition.is_some_and(|d| d.species.contains("FUNGUS"));
        ensure!(
            self.native_pet_training_enabled()
                && self.elapsed_moves > 0
                && m.summon.is_none()
                && (m.has_training_profile() && legal || converted)
                && change.level >= old
                && u64::from(gained) <= self.elapsed_moves.div_ceil(SECOND)
                && (change.consumed_meal || m.tamed_by_feeding() || converted),
            "invalid saved pet training level"
        );
        Ok(())
    }
}
