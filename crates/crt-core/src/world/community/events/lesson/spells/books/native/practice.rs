//! BN writes spell XP each turn. The skill uses the entire session's
//! earnings once, when study_spell_finish runs, including a dark finish.
use super::super::practice::{Practice, Record};
use super::{EventState, NativeReading, SpellTraining, World};
use crate::{character::Training, Catalog, NativeSpellStudy, Spell};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeMap;

fn imported(
    source: &NativeSpellStudy,
    spell: &Spell,
    xp: u32,
    skill: u8,
    seed: u64,
) -> Result<Practice> {
    let counters = source.practice.context("missing practice counters")?;
    Practice::begin(
        (!counters.until_level).then_some(source.remaining),
        spell,
        xp,
        skill,
        seed ^ u64::from(source.turns).rotate_left(23),
        counters.earned,
    )
}

impl SpellTraining {
    fn active_practice(&self) -> Option<&NativeReading> {
        self.books
            .as_ref()?
            .native
            .as_ref()
            .filter(|r| r.source.practice.is_some())
    }

    /// Reserve the occupied interval before replaying any later paid lesson.
    /// Recompute XP from the original spell book and the recorded working
    /// conditions. The BN counters are already included in the opening XP.
    pub(super) fn replay_practice(
        &mut self,
        data: &Catalog,
        record: &Record,
        now: u64,
    ) -> Result<()> {
        let reading = self.active_practice().context("missing practice source")?;
        let source = &reading.source;
        let id = &source.spell;
        let spell = data.spell(id).context("unknown practice spell")?;
        let xp = self
            .minimum
            .get(id)
            .copied()
            .context("practice of an unknown spell")?;
        let mut practice = imported(source, spell, xp, record.skill, self.seed)?;
        practice.replay(record, now)?;
        let id = id.clone();
        self.minimum.insert(id, practice.xp);
        self.books
            .as_mut()
            .and_then(|b| b.native.as_mut())
            .context("missing practice source")?
            .practice = Some(record.clone());
        Ok(())
    }
}

impl EventState {
    pub(in crate::world::community::events) fn check_practice_exercise(
        &self,
        data: &Catalog,
        initial: Option<&Training>,
        current: Option<&Training>,
        awards: &mut BTreeMap<(String, u8), u64>,
    ) -> Result<()> {
        let Some(reading) = self
            .spell_training
            .as_ref()
            .and_then(SpellTraining::active_practice)
        else {
            return Ok(());
        };
        let Some(record) = &reading.practice else {
            return Ok(());
        };
        let rules = data
            .spell(&reading.source.spell)
            .and_then(|s| s.rules.as_ref())
            .context("unknown practice skill")?;
        let skill = &rules.skill;
        let start = initial.context("missing initial practice skills")?;
        let student = current.context("missing practice skills")?;
        ensure!(record.skill == start.level(skill), "changed starting skill");
        record.check_exercise(skill, start, student, awards)?;
        ensure!(
            student.experience >= start.experience.saturating_add(u64::from(record.exercise)),
            "missing practice experience"
        );
        Ok(())
    }
}

impl World<'_> {
    pub(super) fn resume_spell_practice(&mut self) -> Result<bool> {
        let lessons = self.spell_lessons().context("missing spell training")?;
        let source = lessons
            .active_practice()
            .context("no active spell practice")?
            .source
            .clone();
        let data = self.map.catalog();
        let spell = data
            .spell(&source.spell)
            .context("unknown practice spell")?;
        let rules = spell.rules.as_ref().context("missing practice rules")?;
        let skill = self.skill(&rules.skill);
        let xp = self
            .spell_progress(&source.spell)
            .context("unknown spell")?
            .xp;
        let mut practice = imported(&source, spell, xp, skill, lessons.seed)?;
        let record = self.run_spell_practice(&mut practice, &rules.skill)?;
        let complete = record.complete();
        let ledger = self
            .community
            .as_mut()
            .and_then(|c| c.state.events.as_mut())
            .and_then(|e| e.spell_training.as_mut())
            .context("missing spell training")?;
        ledger.minimum.insert(source.spell, practice.xp);
        ledger
            .books
            .as_mut()
            .and_then(|b| b.native.as_mut())
            .context("missing practice source")?
            .practice = Some(record);
        self.finish_spell_lesson()?;
        Ok(complete)
    }
}
