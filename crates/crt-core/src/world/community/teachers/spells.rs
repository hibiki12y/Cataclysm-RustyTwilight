//! Spell tuition uses the saved book even when the instructor's level
//! is zero. Only a student who already knows the spell needs a higher tutor.
use super::super::{events::tuition::Instructor, Community, Npc, TrainingRoute, World};
use crate::{
    world::{
        gates,
        magic::{learning_moves, spell_level},
    },
    MOVES_PER_TURN,
};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct TeacherSpell<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub teacher: u8,
    pub student: Option<u8>,
    pub difficulty: u8,
    pub skill: &'a str,
    pub class: Option<&'a str>,
    /// Names of the traits that the class of a new spell locks out. The
    /// player confirms the lesson if there are any.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub locks_out: Vec<&'a str>,
    pub required: u32,
    pub expert: u8,
}

impl TeacherSpell<'_> {
    pub fn price(&self, free: bool) -> u32 {
        TrainingRoute::spell_price(free, self.difficulty, self.teacher, self.student.is_some())
    }

    /// ACT_TRAIN uses whole seconds and a fixed budget in moves. The
    /// character's speed applies later, while spending that budget.
    pub fn duration(difficulty: u8, intelligence: u8, skill: u8, knows: bool) -> u32 {
        let seconds = if knows {
            3600
        } else {
            (learning_moves(difficulty, intelligence, skill) / 50).clamp(7200, 21600)
        };
        seconds * MOVES_PER_TURN
    }
}

impl TrainingRoute {
    pub fn spell_price(free: bool, difficulty: u8, teacher: u8, knows: bool) -> u32 {
        if free {
            return 0;
        }
        100 * u32::from(difficulty.max(1)) * u32::from(teacher.max(1)) * if knows { 1 } else { 2 }
    }
}

impl Community {
    pub(in crate::world::community) fn teacher_spells(
        &self,
        npc: &Npc,
    ) -> Option<&BTreeMap<String, u32>> {
        self.teacher_seed?;
        let class = &self.data.templates().get(&npc.template)?.class;
        match &self.data.classes().get(class)?.instructor {
            Instructor::Saved(record) => Some(&record.spells),
            Instructor::Class { .. } => None,
        }
    }
}

impl World<'_> {
    /// Check both directions of BN's opposing-trait relation. Acquiring
    /// a class with cancellations requires a separate confirmation in BN,
    /// which books cannot ask.
    pub(in crate::world) fn can_study_spell_class(&self, class: &str, knows: bool) -> bool {
        self.spell_class_open(class, knows, false)
    }

    /// An instructor's lesson can ask the question before it starts.
    pub(in crate::world) fn can_take_spell_class(&self, class: &str, knows: bool) -> bool {
        self.spell_class_open(class, knows, self.in_wave(gates::NPC_CLASS_LESSON))
    }

    fn spell_class_open(&self, class: &str, knows: bool, confirmed: bool) -> bool {
        let data = self.map.catalog();
        data.spell_class_allowed(class, knows, confirmed, |id| self.holds_class(id))
            && !self.mutations().any(|m| m.cancels.contains(class))
    }

    fn holds_class(&self, id: &str) -> bool {
        self.has_mutation(id) || self.training().is_some_and(|t| t.has_trait(id))
    }

    /// What learning a spell of this class locks out. Empty if the survivor
    /// already knows the spell or has the class.
    pub(in crate::world) fn spell_lockout(&self, class: Option<&str>, knows: bool) -> Vec<&'_ str> {
        class
            .filter(|id| !knows && !self.holds_class(id))
            .filter(|_| self.in_wave(gates::NPC_CLASS_LESSON))
            .and_then(|id| self.map.catalog().spell_class_names(id))
            .map_or_else(Vec::new, |names| names.1)
    }

    /// An imported lesson may belong to another map. Check the same
    /// student and instructor as the menu without requiring adjacency.
    pub(in crate::world) fn teacher_spell(
        &self,
        id: &str,
        xp: u32,
        original: Option<&crate::NativeLesson>,
    ) -> Option<TeacherSpell<'_>> {
        let data = self.map.catalog();
        if !data.spell_teachers_enabled() || !self.spell_progression() {
            return None;
        }
        let spell = data.spell(id).filter(|s| s.supported())?;
        let rules = spell.rules.as_ref()?;
        let teacher = spell_level(spell, xp);
        let current = self.learned_spell_level(id);
        let student = match original {
            Some(lesson) => lesson.starting_spell_level(teacher, current).ok()?,
            None => current,
        };
        let class = spell.lesson_class();
        if student.is_some_and(|level| level >= spell.level_cap || level >= teacher)
            || class.is_some_and(|id| !self.can_take_spell_class(id, current.is_some()))
        {
            return None;
        }
        Some(TeacherSpell {
            id: &spell.id,
            name: spell.lesson_name(),
            teacher,
            student,
            difficulty: rules.difficulty,
            skill: &rules.skill,
            class,
            locks_out: self.spell_lockout(class, current.is_some()),
            required: TeacherSpell::duration(
                rules.difficulty,
                self.spell_intelligence(),
                self.skill(&rules.skill),
                student.is_some(),
            ),
            expert: student.map_or(1, |level| teacher - level),
        })
    }

    /// Return BN's spell-id order without rolling or spending time.
    pub fn teachable_spells(&self, id: u32) -> Option<Vec<TeacherSpell<'_>>> {
        let community = self.community.as_ref()?;
        self.can_talk(id).ok()?;
        if !self.spell_training_enabled() {
            return None;
        }
        let book = community.teacher_spells(self.npc(id)?)?;
        Some(
            book.iter()
                .filter_map(|(key, &xp)| {
                    if let Some(lesson) = self.pending_lesson(id).filter(|lesson| {
                        lesson.is_spell() && lesson.paused && lesson.subject_id() == key
                    }) {
                        self.paused_spell_offer(lesson)
                    } else {
                        self.teacher_spell(key, xp, None)
                    }
                })
                .collect(),
        )
    }
}
