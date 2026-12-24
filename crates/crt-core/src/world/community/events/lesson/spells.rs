//! An ACT_TRAIN spell course locks in the teacher's level, the student's
//! initial level and the price. BN uses current skill and intelligence for
//! the final XP roll. A new spell may also grant a class and its cantrips.
mod books;
use super::{Enrollment, SkillLesson, World};
use crate::{
    community::{Npc, TeacherSpell, TrainingRoute},
    random::Random,
    world::{
        community::{Community, State},
        magic::{experience_for_level, experience_limit, spell_level},
        STATS,
    },
    Catalog,
};
use anyhow::{ensure, Context, Result};
use books::BookLessons;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::community) struct SpellCourse {
    pub(super) spell: String,
    teacher: u8,
    // Null denotes a new spell. An omitted level is an incomplete record.
    #[serde(deserialize_with = "Option::deserialize")]
    student: Option<u8>,
    difficulty: u8,
    pub(super) intelligence: u8,
    pub(super) practice_skill: String,
    pub(super) proficiency: u8,
}

/// Stored only on the last, uninterrupted turn. A known spell with zero XP
/// is different from an absent spell.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SpellFinish {
    #[serde(deserialize_with = "Option::deserialize")]
    previous: Option<u32>,
    pub(super) intelligence: u8,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::community::events) struct SpellTraining {
    seed: u64,
    /// Minimum XP accounted for by the import and all completed courses.
    /// Reading and spell casting can have added more between sessions.
    minimum: BTreeMap<String, u32>,
    learned: BTreeSet<String>,
    classes: BTreeSet<String>,
    /// Opposing spell classes abandoned when switching classes under
    /// `gates::NPC_CLASS_LESSON`. Omitted from snapshots when empty.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    cancelled: BTreeSet<String>,
    /// Preserve class rewards whose spell effects cannot be cast in CRT.
    inactive: BTreeMap<String, u8>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    books: Option<BookLessons>,
}

impl SpellCourse {
    pub(super) fn duration(&self) -> Option<u32> {
        self.expert()?;
        (STATS.contains(&self.intelligence) && self.proficiency <= 10).then(|| {
            TeacherSpell::duration(
                self.difficulty,
                self.intelligence,
                self.proficiency,
                self.student.is_some(),
            )
        })
    }

    pub(super) fn expert(&self) -> Option<u8> {
        match self.student {
            None => Some(1),
            Some(level) => self.teacher.checked_sub(level).filter(|&n| n > 0),
        }
    }

    pub(super) fn same_lesson(&self, now: &Self) -> bool {
        self.spell == now.spell
            && self.teacher == now.teacher
            && self.student <= now.student
            && self.difficulty == now.difficulty
            && self.practice_skill == now.practice_skill
            && self.proficiency <= now.proficiency
    }

    pub(super) fn matches_teacher(&self, data: &Catalog, c: &Community, npc: &Npc) -> bool {
        let Some(spell) = data.spell(&self.spell).filter(|s| s.supported()) else {
            return false;
        };
        data.spell_teachers_enabled()
            && STATS.contains(&self.intelligence)
            && self.proficiency <= 10
            && self.student.map_or(true, |level| level <= spell.level_cap)
            && spell
                .rules
                .as_ref()
                .is_some_and(|r| self.difficulty == r.difficulty && self.practice_skill == r.skill)
            && c.teacher_spells(npc)
                .and_then(|b| b.get(&self.spell))
                .is_some_and(|&xp| self.teacher == spell_level(spell, xp))
    }
}

impl Enrollment {
    pub(in crate::world::community::events) fn matches_spell_class(
        &self,
        data: &Catalog,
        book: Option<&SpellTraining>,
        student: Option<&crate::character::Training>,
    ) -> bool {
        let Self::Spell(course) = self else {
            return true;
        };
        let Some(book) = book else {
            return false;
        };
        data.spell(&course.spell).is_some_and(|spell| {
            spell.lesson_class().map_or(true, |class| {
                data.spell_class_allowed(class, course.student.is_some(), |id| {
                    book.classes.contains(id) || student.is_some_and(|t| t.has_trait(id))
                })
            })
        })
    }

    pub(in crate::world::community::events) fn price(&self, free: bool) -> u32 {
        match self {
            Self::Spell(s) => {
                TrainingRoute::spell_price(free, s.difficulty, s.teacher, s.student.is_some())
            }
            Self::Skill { student, .. } => TrainingRoute::price(free, Some(*student)),
            Self::Style { .. } => TrainingRoute::price(free, None),
        }
    }
}

impl SkillLesson {
    pub fn is_spell(&self) -> bool {
        matches!(&self.subject, Enrollment::Spell(_))
    }

    /// The original activity's multiplier survives further study elsewhere.
    pub fn spell_expert(&self) -> Option<u8> {
        match &self.subject {
            Enrollment::Spell(course) => course.expert(),
            _ => None,
        }
    }

    pub fn learned_new_spell(&self) -> bool {
        self.is_spell() && self.finished_at.is_some() && self.new_spell
    }
}

impl SpellTraining {
    pub(super) fn admits(&self, course: &SpellCourse) -> bool {
        // In earlier campaigns books were recorded outside the lesson
        // history. New ones can verify knowledge at the time of enrollment.
        if self.books.is_some()
            && course.student.is_some() != self.minimum.contains_key(&course.spell)
        {
            return false;
        }
        course.student.map_or_else(
            || !self.minimum.contains_key(&course.spell),
            |level| {
                self.minimum.get(&course.spell).map_or(true, |&xp| {
                    level == u8::MAX || xp < experience_for_level(level + 1)
                })
            },
        )
    }

    fn grant(&mut self, data: &Catalog, id: &str, rank: u8) -> Result<()> {
        let spell = data.spell(id).context("unknown class spell")?;
        let level = rank.min(spell.level_cap);
        if spell.supported() && spell.rules.is_some() {
            if !self.minimum.contains_key(id) {
                self.learned.insert(id.into());
            }
            let floor = self.minimum.entry(id.into()).or_default();
            *floor = (*floor).max(experience_for_level(level));
        } else {
            self.inactive
                .entry(id.into())
                .and_modify(|old| *old = (*old).max(level))
                .or_insert(level);
        }
        Ok(())
    }

    /// Only the first acquisition of a class invokes its grants. BN
    /// force-learns them without recursively acquiring another class.
    fn grant_spell_class(&mut self, data: &Catalog, spell: &crate::Spell) -> Result<()> {
        self.grant_spell_class_with(data, spell, false)
    }

    /// Variant supporting confirmed opposing-class cancellation under
    /// `gates::NPC_CLASS_LESSON`: removes any cancelled class from
    /// `self.classes` and records it in `self.cancelled`.
    fn grant_spell_class_with(
        &mut self,
        data: &Catalog,
        spell: &crate::Spell,
        allow_cancel: bool,
    ) -> Result<()> {
        let Some(class) = spell.lesson_class() else {
            return Ok(());
        };
        if self.classes.contains(class) {
            return Ok(());
        }
        let cancels = data
            .spell_class_cancels(class)
            .context("unknown spell class")?;
        if !allow_cancel {
            ensure!(cancels.is_empty(), "class requires confirmation");
        } else {
            for old in cancels {
                if self.classes.remove(old) {
                    self.cancelled.insert(old.clone());
                }
            }
        }
        self.cancelled.remove(class);
        self.classes.insert(class.into());
        for (other, &level) in data
            .spell_class_grants(class)
            .context("unknown spell class")?
        {
            if other != &spell.id && !self.minimum.contains_key(other) {
                if let Some(books) = &mut self.books {
                    books.bonus.insert(other.clone());
                }
            }
            self.grant(data, other, level)?;
        }
        Ok(())
    }

    pub(super) fn complete(
        &mut self,
        data: &Catalog,
        lesson: &mut SkillLesson,
        result: SpellFinish,
        skill: u8,
        giver: u32,
    ) -> Result<()> {
        let Enrollment::Spell(course) = &lesson.subject else {
            anyhow::bail!("spell result without a spell");
        };
        let finished = lesson.finished_at.context("unfinished spell lesson")?;
        let id = course.spell.as_str();
        let spell = data.spell(id).context("missing lesson spell")?;
        ensure!(
            STATS.contains(&result.intelligence),
            "invalid spell intelligence"
        );
        if let Some(before) = result.previous {
            let limit = experience_limit(spell);
            ensure!(
                (self.books.is_none() || self.minimum.contains_key(id))
                    && (before <= limit || self.minimum.get(id) == Some(&before))
                    && self.minimum.get(id).map_or(true, |&xp| xp <= before)
                    && course
                        .student
                        .map_or(true, |level| spell_level(spell, before) >= level),
                "lost spell experience during instruction"
            );
            // BN's magic_train rolls the fraction once, on completion.
            // Keep the stream independent of menu visits and save boundaries.
            let modifier = crate::world::magic::experience_modifier(
                result.intelligence,
                course.difficulty,
                skill,
            );
            let amount = modifier * f32::from(course.expert().context("invalid spell expertise")?);
            let mut rolls = Random(
                self.seed ^ 0x7370_656c_6c78_7000 ^ finished.rotate_left(13) ^ u64::from(giver),
            );
            let earned = amount as u32 + u32::from(rolls.uniform() < f64::from(amount.fract()));
            // BN's ACT_TRAIN adds the full award even if the student reached
            // the level cap while the class was suspended.
            let after = before.checked_add(earned).context("spell XP overflow")?;
            lesson.xp = after - before;
            self.minimum.insert(id.into(), after);
        } else {
            ensure!(
                course.student.is_none() && !self.minimum.contains_key(id),
                "spell was already known"
            );
            self.grant_spell_class(data, spell)?;
            self.grant(data, id, 0)?;
            lesson.new_spell = true;
        }
        Ok(())
    }
}

impl World<'_> {
    pub fn enable_spell_training(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.style_training_enabled()
                && self.map.catalog().spell_teachers_enabled()
                && self.spell_progression(),
            "missing spell training rules"
        );
        let minimum = self
            .known_spells()
            .filter_map(|(s, _)| Some((s.id.clone(), self.spell_progress(&s.id)?.xp)))
            .collect();
        let classes = self
            .map
            .catalog()
            .spells()
            .filter_map(|s| s.lesson_class())
            .filter(|id| self.has_mutation(id) || self.training().is_some_and(|t| t.has_trait(id)))
            .map(str::to_owned)
            .collect();
        let c = self.community.as_mut().context("missing spell teachers")?;
        let events = c.state.events.as_mut().context("missing lesson rules")?;
        ensure!(
            events.history.is_empty() && events.spell_training.is_none(),
            "spell training already set up"
        );
        events.spell_training = Some(SpellTraining {
            seed: c.teacher_seed.context("missing teacher seed")?,
            minimum,
            classes,
            cancelled: BTreeSet::new(),
            learned: BTreeSet::new(),
            inactive: BTreeMap::new(),
            books: None,
        });
        Ok(())
    }

    fn spell_lessons(&self) -> Option<&SpellTraining> {
        self.community
            .as_ref()?
            .state
            .events
            .as_ref()?
            .spell_training
            .as_ref()
    }

    pub fn spell_training_enabled(&self) -> bool {
        self.spell_lessons().is_some()
    }

    pub(in crate::world) fn has_taught_class(&self, id: &str) -> bool {
        self.spell_lessons().is_some_and(|s| s.classes.contains(id))
    }

    pub fn spell_classes(&self) -> Option<&BTreeSet<String>> {
        self.spell_lessons()
            .map(|s| &s.classes)
            .filter(|ids| !ids.is_empty())
    }

    /// Opposing spell classes abandoned through confirmed class lessons
    /// (`gates::NPC_CLASS_LESSON`). `None` when empty.
    pub fn cancelled_spell_classes(&self) -> Option<&BTreeSet<String>> {
        self.spell_lessons()
            .map(|s| &s.cancelled)
            .filter(|ids| !ids.is_empty())
    }

    /// Confirm (or cancel) a spell lesson that abandons an opposing spell
    /// class. When `confirmed == false`, returns `Ok(false)` with zero cost or
    /// state change. When `confirmed == true`, switches the recorded class
    /// under `gates::NPC_CLASS_LESSON`.
    pub fn confirm_class_lesson(
        &mut self,
        data: &Catalog,
        spell_id: &str,
        confirmed: bool,
    ) -> Result<bool> {
        ensure!(
            self.in_wave(crate::world::gates::NPC_CLASS_LESSON),
            "class lessons are not active in this wave"
        );
        ensure!(self.hp > 0, "the survivor is dead");
        if !confirmed {
            return Ok(false);
        }
        let spell = data.spell(spell_id).context("unknown spell")?;
        if let Some(class) = spell.lesson_class() {
            ensure!(
                !self.mutations().any(|m| m.cancels.contains(class)),
                "class is blocked by mutation"
            );
        }
        let c = self.community.as_mut().context("missing community")?;
        let events = c.state.events.as_mut().context("missing lesson rules")?;
        let book = events
            .spell_training
            .as_mut()
            .context("spell training disabled")?;
        book.grant_spell_class_with(data, spell, true)?;
        Ok(true)
    }

    pub fn inactive_class_spells(&self) -> Option<&BTreeMap<String, u8>> {
        self.spell_lessons()
            .map(|s| &s.inactive)
            .filter(|ids| !ids.is_empty())
    }

    /// An imported teacher may still be on another floor. Do not require a
    /// conversation until the player tries to spend time on the lesson.
    pub(super) fn imported_spell_subject(
        &self,
        id: u32,
        native: &crate::NativeLesson,
    ) -> Result<SpellCourse> {
        let key = &native.subject;
        ensure!(self.spell_training_enabled(), "spell instruction disabled");
        let c = self.community.as_ref().context("missing teacher")?;
        let xp = c
            .teacher_spells(self.npc(id).context("missing instructor")?)
            .and_then(|s| s.get(key))
            .context("teacher does not know this spell")?;
        let offer = self
            .teacher_spell(key, *xp, Some(native))
            .context("unavailable spell lesson")?;
        Ok(self.spell_course(&offer))
    }

    fn spell_course(&self, offer: &TeacherSpell<'_>) -> SpellCourse {
        SpellCourse {
            spell: offer.id.to_owned(),
            teacher: offer.teacher,
            student: offer.student,
            difficulty: offer.difficulty,
            intelligence: self.spell_intelligence(),
            practice_skill: offer.skill.to_owned(),
            proficiency: self.skill(offer.skill),
        }
    }

    /// BN charges for current knowledge on re-enrollment. It then resumes
    /// the backlog entry, keeping its original work and multiplier even when
    /// the student is now at the teacher's level.
    pub(in crate::world::community) fn paused_spell_offer(
        &self,
        lesson: &SkillLesson,
    ) -> Option<TeacherSpell<'_>> {
        let Enrollment::Spell(course) = &lesson.subject else {
            return None;
        };
        let spell = self.map.catalog().spell(&course.spell)?;
        let rules = spell.rules.as_ref()?;
        let student = self.learned_spell_level(&spell.id);
        let class = spell.lesson_class();
        if class.is_some_and(|id| !self.can_offer_teacher_class(id, student.is_some())) {
            return None;
        }
        let cancels = class
            .filter(|_| student.is_none())
            .map(|id| self.spell_class_conflicts(id))
            .unwrap_or_default();
        Some(TeacherSpell {
            id: &spell.id,
            name: spell.lesson_name(),
            teacher: course.teacher,
            student,
            difficulty: rules.difficulty,
            skill: &rules.skill,
            class,
            cancels,
            required: lesson.required,
            expert: course.expert()?,
        })
    }

    pub(in crate::world::community) fn spell_subject(
        &self,
        id: u32,
        key: &str,
    ) -> Result<Enrollment> {
        let offer = self
            .teachable_spells(id)
            .and_then(|rows| rows.into_iter().find(|s| s.id == key))
            .context("unavailable spell lesson")?;
        Ok(Enrollment::Spell(self.spell_course(&offer)))
    }

    pub(super) fn spell_finish(&self, course: &SpellCourse) -> SpellFinish {
        SpellFinish {
            previous: self.spell_progress(&course.spell).map(|p| p.xp),
            intelligence: self.spell_intelligence(),
        }
    }

    pub(super) fn finish_spell_lesson(&mut self) -> Result<()> {
        let book = self
            .community
            .as_ref()
            .and_then(|c| c.state.taught_experience())
            .context("spell lessons disabled")?;
        self.magic
            .as_mut()
            .context("magic disabled")?
            .apply_taught_spells(self.map.catalog(), book)
    }
}

impl State {
    pub(in crate::world) fn taught_experience(&self) -> Option<&BTreeMap<String, u32>> {
        Some(&self.events.as_ref()?.spell_training.as_ref()?.minimum)
    }

    pub(in crate::world) fn restore_taught_spells(
        &self,
        data: &Catalog,
        known: &mut BTreeMap<String, u8>,
        experience: Option<&BTreeMap<String, u32>>,
        now: u64,
    ) -> Result<()> {
        let Some(events) = self.events.as_ref() else {
            return Ok(());
        };
        let Some(s) = &events.spell_training else {
            return Ok(());
        };
        ensure!(data.spell_teachers_enabled(), "missing spell teacher rules");
        ensure!(
            !s.cancelled.iter().any(|c| s.classes.contains(c)),
            "class is both active and cancelled"
        );
        ensure!(
            s.cancelled
                .iter()
                .all(|c| data.spell_class_cancels(c).is_some()),
            "unknown cancelled spell class"
        );
        let xp = experience.context("spell lessons without spell progression")?;
        s.check_new_spell_xp(now, xp)?;
        for id in &s.learned {
            ensure!(
                s.minimum.contains_key(id) && data.spell(id).is_some_and(crate::Spell::supported),
                "unavailable taught spell"
            );
            known.entry(id.clone()).or_default();
        }
        // The book may have changed between lessons. A student who already
        // knew a spell at enrollment cannot lose it, even if the lesson is
        // still pending and has not contributed any XP to the minimum.
        for event in &events.history {
            if let Some(Enrollment::Spell(course)) = &event.lesson {
                if let Some(level) = course.student {
                    ensure!(
                        xp.get(&course.spell)
                            .is_some_and(|&n| n >= experience_for_level(level)),
                        "missing prior spell experience"
                    );
                }
            }
        }
        // On the last tick there was no time for another cast or reading
        // session. The result must match the replayed award exactly.
        for lesson in events.lessons.iter().flat_map(|l| l.values()) {
            if lesson.is_spell() && lesson.finished_at == Some(now) {
                let id = lesson.subject_id();
                ensure!(
                    xp.contains_key(id) && xp.get(id) == s.minimum.get(id),
                    "changed final spell experience"
                );
            }
        }
        for (id, &floor) in &s.minimum {
            ensure!(
                known.contains_key(id) && xp.get(id).is_some_and(|&n| n >= floor),
                "missing taught spell or XP"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Why: `SpellTraining::cancelled` must be omitted from JSON when empty
    /// (leaving released saves unchanged) and round-trip cleanly once a class
    /// is abandoned via confirmed opposing-class switch.
    #[test]
    fn cancelled_classes_omit_when_empty_and_roundtrip() {
        let mut book = SpellTraining {
            seed: 42,
            minimum: BTreeMap::new(),
            learned: BTreeSet::new(),
            classes: ["CLASS_A".to_owned()].into_iter().collect(),
            cancelled: BTreeSet::new(),
            inactive: BTreeMap::new(),
            books: None,
        };
        let empty_json = serde_json::to_value(&book).unwrap();
        assert!(empty_json.get("cancelled").is_none());

        book.classes.remove("CLASS_A");
        book.cancelled.insert("CLASS_A".to_owned());
        book.classes.insert("CLASS_B".to_owned());

        let encoded = serde_json::to_vec(&book).unwrap();
        let decoded: SpellTraining = serde_json::from_slice(&encoded).unwrap();
        assert!(!decoded.classes.contains("CLASS_A"));
        assert!(decoded.classes.contains("CLASS_B"));
        assert!(decoded.cancelled.contains("CLASS_A"));

        // Switching back B -> A removes A from `cancelled` so active and
        // cancelled sets stay disjoint.
        let mut back = decoded;
        back.classes.remove("CLASS_B");
        back.cancelled.insert("CLASS_B".to_owned());
        back.cancelled.remove("CLASS_A");
        back.classes.insert("CLASS_A".to_owned());
        assert!(!back.cancelled.iter().any(|c| back.classes.contains(c)));
        assert!(back.classes.contains("CLASS_A"));
        assert!(back.cancelled.contains("CLASS_B"));
    }

    /// Why: `grant_spell_class_with` with `allow_cancel = true` must remove
    /// cancelled classes, remove the target class from `cancelled` on switch-
    /// back (`A -> B -> A`), and keep `allow_cancel = false` refusing classes
    /// that have cancellations.
    #[test]
    fn grant_spell_class_with_handles_switch_and_switch_back() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let (data, _) = Catalog::load_with_maps(&root).unwrap();
        let Some((class_a, class_b)) = data.spells().find_map(|s| {
            let a = s.lesson_class()?;
            let b = data.spell_class_cancels(a)?.iter().next()?;
            Some((a.to_owned(), b.to_owned()))
        }) else {
            return;
        };
        let spell_a = data
            .spells()
            .find(|s| s.lesson_class() == Some(class_a.as_str()))
            .unwrap();
        let Some(spell_b) = data
            .spells()
            .find(|s| s.lesson_class() == Some(class_b.as_str()))
        else {
            return;
        };
        let mut book = SpellTraining {
            seed: 7,
            minimum: BTreeMap::new(),
            learned: BTreeSet::new(),
            classes: [class_a.clone()].into_iter().collect(),
            cancelled: BTreeSet::new(),
            inactive: BTreeMap::new(),
            books: None,
        };
        // Unconfirmed switch is refused.
        assert!(book.grant_spell_class_with(&data, spell_b, false).is_err());
        // Confirmed A -> B moves A to cancelled.
        book.grant_spell_class_with(&data, spell_b, true).unwrap();
        assert!(book.classes.contains(&class_b));
        assert!(book.cancelled.contains(&class_a));
        assert!(!book.classes.contains(&class_a));
        // Confirmed switch-back B -> A removes A from cancelled.
        book.grant_spell_class_with(&data, spell_a, true).unwrap();
        assert!(book.classes.contains(&class_a));
        assert!(!book.cancelled.contains(&class_a));
        assert!(!book.cancelled.iter().any(|c| book.classes.contains(c)));
    }
}
