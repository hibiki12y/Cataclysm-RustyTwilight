//! BN's ACT_STUDY_SPELL identifies the spell, not an inventory item.
//! It cannot be paused. Actions taking no time can precede resumption.
mod practice;
use super::{EventState, SpellTraining, World};
use crate::{BnSave, Catalog, NativeSpellStudy, PendingSpellStudy, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

/// Record consecutive turns with the same amount of work. Switching a
/// flashlight or implant can change the starting conditions without taking
/// time. The final partial turn records only the work that was still needed.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Pace {
    units: u32,
    turns: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NativeReading {
    source: NativeSpellStudy,
    /// Empty until the spell has actually been learned. A cancelled read
    /// expires as soon as time has advanced, regardless of the cause.
    completed: Vec<Pace>,
    /// A known spell earns XP on each successful tick, including ticks
    /// before a later interruption. It never grants another class.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) practice: Option<super::practice::Record>,
}

impl NativeReading {
    fn duration(&self, work: &[Pace]) -> Result<u64> {
        let mut remaining = self.source.remaining;
        let mut turns = 0_u64;
        let mut previous = None;
        for &Pace {
            units,
            turns: count,
        } in work
        {
            ensure!(
                units != 0 && count != 0 && previous != Some(units),
                "invalid spell study pace"
            );
            remaining = count
                .checked_mul(units)
                .and_then(|n| remaining.checked_sub(n))
                .context("excess spell study work")?;
            previous = Some(units);
            turns += u64::from(count);
        }
        ensure!(remaining == 0 && turns > 0, "unfinished spell study");
        Ok(turns * u64::from(MOVES_PER_TURN))
    }
}

impl SpellTraining {
    pub(in crate::world::community::events::lesson::spells) fn check_new_spell_xp(
        &self,
        now: u64,
        xp: &std::collections::BTreeMap<String, u32>,
    ) -> Result<()> {
        self.check_last_session(now, xp)?;
        if let Some(reading) = self.books.as_ref().and_then(|b| b.native.as_ref()) {
            let id = &reading.source.spell;
            let end = if let Some(record) = &reading.practice {
                record.elapsed
            } else if !reading.completed.is_empty() {
                reading.duration(&reading.completed)?
            } else {
                return Ok(());
            };
            if end == now {
                ensure!(
                    xp.get(id) == self.minimum.get(id),
                    "changed initial study XP"
                );
            }
        }
        Ok(())
    }

    fn finish_native_reading(&mut self, data: &Catalog, work: &[Pace], until: u64) -> Result<u64> {
        let reading = self
            .books
            .as_mut()
            .and_then(|b| b.native.as_mut())
            .context("missing imported spell study")?;
        let end = reading.duration(work)?;
        let id = reading.source.spell.clone();
        ensure!(
            reading.source.practice.is_none()
                && reading.practice.is_none()
                && end <= until
                && reading.completed.is_empty()
                && !self.minimum.contains_key(&id),
            "overlapping or repeated spell study"
        );
        let spell = data.spell(&id).context("unknown imported spell")?;
        reading.completed.extend_from_slice(work);
        // There is no book UID in an ACT_STUDY_SPELL. Record the direct
        // acquisition in the lesson journal, without inventing a held book.
        self.grant_spell_class(data, spell)?;
        self.grant(data, &id, 0)?;
        Ok(end)
    }
}

impl EventState {
    pub(in crate::world::community::events) fn replay_native_reading(
        &self,
        replay: &mut Self,
        data: &Catalog,
        now: u64,
    ) -> Result<Option<u64>> {
        let Some(reading) = self
            .spell_training
            .as_ref()
            .and_then(|s| s.books.as_ref())
            .and_then(|b| b.native.as_ref())
        else {
            return Ok(None);
        };
        let training = replay
            .spell_training
            .as_mut()
            .context("missing spell training")?;
        let end = if let Some(record) = &reading.practice {
            ensure!(reading.completed.is_empty(), "conflicting reading modes");
            training.replay_practice(data, record, now)?;
            record.elapsed
        } else if !reading.completed.is_empty() {
            training.finish_native_reading(data, &reading.completed, now)?
        } else {
            return Ok(None);
        };
        Ok(Some(end - 1))
    }
}

impl World<'_> {
    /// Set up an active reading after importing the survivor's spells
    /// and class history. No original world file is needed after this step.
    pub fn enable_native_spell_study(&mut self, save: &BnSave) -> Result<()> {
        let Some(source) = save.spell_study() else {
            return Ok(());
        };
        ensure!(
            self.elapsed_moves == 0 && save.has_world(),
            "invalid spell study start"
        );
        source.check(self)?;
        let training = self
            .community
            .as_mut()
            .and_then(|c| c.state.events.as_mut())
            .and_then(|e| e.spell_training.as_mut())
            .context("missing spell training")?;
        let books = training.books.as_mut().context("missing spellbook rules")?;
        ensure!(books.native.is_none(), "duplicate imported spell study");
        books.native = Some(NativeReading {
            source: source.clone(),
            completed: Vec::new(),
            practice: None,
        });
        // BN continues timed study after reaching the spell's cap. Only
        // that active session can substantiate XP above the imported cap.
        if let Some(raw) = source.practice.and_then(|p| p.uncapped_xp) {
            training.minimum.insert(source.spell.clone(), raw);
            self.finish_spell_lesson()?;
        }
        Ok(())
    }

    /// The activity is lost when any other action takes time.
    pub fn pending_spell_study(&self) -> Option<PendingSpellStudy<'_>> {
        if self.elapsed_moves != 0 || self.hp == 0 {
            return None;
        }
        let reading = self.spell_lessons()?.books.as_ref()?.native.as_ref()?;
        let source = &reading.source;
        Some(PendingSpellStudy {
            spell: &source.spell,
            required: source.required,
            remaining: source.remaining,
            practice: source.practice,
            moves: if source.practice.is_some_and(|p| p.until_level) {
                0
            } else {
                source
                    .remaining
                    .div_ceil(self.speed())
                    .saturating_mul(MOVES_PER_TURN)
            },
        })
    }

    /// Finish an imported reading, or consume the time up to its interruption.
    /// BN checks the light on the first turn even when the last partial turn
    /// would have been enough to finish.
    pub fn resume_spell_study(&mut self) -> Result<bool> {
        let study = self
            .pending_spell_study()
            .context("no active spell study")?;
        if study.practice.is_some() {
            return self.resume_spell_practice();
        }
        ensure!(
            self.can_study_spell(study.spell),
            "spell no longer available"
        );
        self.ensure_focus()?;
        let mut remaining = study.remaining;
        self.reset_aim();
        self.running = false;
        let mut work = Vec::<Pace>::new();
        while remaining > 0 {
            let units = self.speed().min(remaining);
            let light = self.can_read_spellbook();
            let calm =
                self.restful(|w| w.advance_tending(MOVES_PER_TURN, Self::can_read_spellbook))?;
            if !calm || !light {
                return Ok(false);
            }
            if let Some(period) = work.last_mut().filter(|p| p.units == units) {
                period.turns += 1;
            } else {
                work.push(Pace { units, turns: 1 });
            }
            remaining -= units;
        }
        let entry = self
            .community
            .as_mut()
            .and_then(|c| c.state.events.as_mut())
            .and_then(|e| e.spell_training.as_mut())
            .context("missing spell training")?;
        entry.finish_native_reading(self.map.catalog(), &work, self.elapsed_moves)?;
        self.finish_spell_lesson()?;
        Ok(true)
    }
}
