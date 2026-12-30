//! BN npc_class rolls each regular skill once per resident. Use a separate
//! stream keyed by the campaign seed and stable NPC ID, so inspecting or
//! restoring the list cannot change combat, stock, or other residents.

mod spells;
use super::World;
use crate::{fingerprint::Fingerprint, random::Random};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
pub use spells::TeacherSpell;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Distribution {
    Constant(i16),
    OneIn(u32),
    Dice([u16; 2]),
    Rng([i16; 2]),
    Sum(Vec<Self>),
    Mul(Vec<Self>),
}

impl Distribution {
    pub(super) fn read(spec: &Value) -> Option<Self> {
        spec.as_i64()
            .and_then(|v| i16::try_from(v).ok())
            .map(Self::Constant)
            .or_else(|| serde_json::from_value(spec.clone()).ok())
    }

    pub(super) fn roll(&self, rolls: &mut Random) -> Option<i32> {
        use Distribution::*;
        match self {
            Constant(v) => Some(i32::from(*v)),
            OneIn(n) if *n > 1 => Some(i32::from(rolls.below(u64::from(*n)) == 0)),
            Dice([n, size]) if (1..=100).contains(n) && *size > 0 => Some(
                (0..*n)
                    .map(|_| 1 + rolls.below(u64::from(*size)) as i32)
                    .sum(),
            ),
            Rng([a, b]) => {
                let low = i32::from(*a.min(b));
                let high = i32::from(*a.max(b));
                Some(low + rolls.below((high - low + 1) as u64) as i32)
            }
            Sum(terms) if !terms.is_empty() => terms
                .iter()
                .try_fold(0i32, |sum, term| sum.checked_add(term.roll(rolls)?)),
            Mul(terms) if !terms.is_empty() => terms
                .iter()
                .try_fold(1i32, |product, term| product.checked_mul(term.roll(rolls)?)),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub(super) struct Teacher {
    levels: BTreeMap<String, Distribution>,
    bonus: BTreeMap<String, Distribution>,
    // Even an empty imported list supersedes the class and barter rolls.
    saved: Option<BTreeMap<String, u8>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    styles: Vec<String>,
}

impl Teacher {
    /// A class that teaches no skill and no style of its own.
    pub(super) fn plain(&self) -> bool {
        self.levels.is_empty()
            && self.bonus.is_empty()
            && self.saved.is_none()
            && self.styles.is_empty()
    }

    pub(super) fn saved(levels: BTreeMap<String, u8>, styles: Vec<String>) -> Self {
        Self {
            saved: Some(levels),
            styles,
            ..Self::default()
        }
    }

    pub(super) fn class(row: &Value) -> Self {
        let mut data = Self::default();
        for skill in row["skills"].as_array().into_iter().flatten() {
            let (dest, spec) = if skill["level"].is_object() {
                (&mut data.levels, &skill["level"])
            } else {
                (&mut data.bonus, &skill["bonus"])
            };
            let Some(distribution) = Distribution::read(spec) else {
                continue;
            };
            for id in super::data::effects(&skill["skill"]).filter_map(Value::as_str) {
                dest.insert(id.into(), distribution.clone());
            }
        }
        data
    }

    fn level(&self, id: &str, rolls: &mut Random) -> Option<u8> {
        if let Some(saved) = &self.saved {
            return saved.get(id).copied();
        }
        // npc_class::finalize applies ALL to unassigned levels and bonuses
        // separately. Clamp the sum before npc::randomize adds barter.
        let mut value = 0i32;
        for entries in [&self.levels, &self.bonus] {
            if let Some(distribution) = entries.get(id).or_else(|| entries.get("ALL")) {
                value = value.checked_add(distribution.roll(rolls)?)?;
            }
        }
        let mut value = value.max(0);
        if id == "barter" {
            value = value.checked_add(2 + rolls.below(3) as i32)?;
        }
        u8::try_from(value).ok()
    }
}

/// One selectable skill, with levels taken from the live participants.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct TeacherSkill<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub teacher: u8,
    pub student: u8,
}

/// BN offers unlearned styles before ordinary skills, in the order in
/// which the resident learned them. A style has no numeric skill level.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct TeacherStyle<'a> {
    pub id: &'a str,
    pub name: &'a str,
}

impl World<'_> {
    pub fn enable_teacher_skills(&mut self, seed: u64) -> Result<()> {
        let c = self.community.as_mut().context("community disabled")?;
        ensure!(
            self.elapsed_moves == 0 && c.teacher_seed.is_none() && self.training.is_some(),
            "invalid NPC skills setup"
        );
        let mut hash = Fingerprint::new();
        hash.record(&(c.state.rules, seed, &c.data.0.skills))?;
        for (id, class) in c.data.classes() {
            hash.record(&(id, &class.teacher))?;
        }
        c.state.rules = hash.finish();
        c.teacher_seed = Some(seed);
        self.settle_builds();
        Ok(())
    }

    pub fn teacher_skills_enabled(&self) -> bool {
        self.community
            .as_ref()
            .and_then(|c| c.teacher_seed)
            .is_some()
    }

    pub fn teachable_styles(&self, id: u32) -> Option<Vec<TeacherStyle<'_>>> {
        let c = self.community.as_ref()?;
        self.can_talk(id).ok()?;
        if !self.style_training_enabled() {
            return None;
        }
        Some(
            c.teacher_styles(self.npc(id)?)?
                .iter()
                .filter(|id| !self.knows_style(id) && !self.studying_style(id))
                .filter_map(|id| self.map.catalog().martial_style(id))
                .map(|s| TeacherStyle {
                    id: &s.id,
                    name: &s.name,
                })
                .collect(),
        )
    }

    /// Match npc::skills_offered_to. Never substitute a class for an
    /// imported resident with no listed skills or reveal a distant actor.
    pub fn teachable_skills(&self, id: u32) -> Option<Vec<TeacherSkill<'_>>> {
        let c = self.community.as_ref()?;
        self.can_talk(id).ok()?;
        let npc = self.npc(id)?;
        Some(
            c.teacher_levels(npc)?
                .filter_map(|(id, name, teacher)| {
                    let student = self.skill(id);
                    (teacher > student).then_some(TeacherSkill {
                        id,
                        name,
                        teacher,
                        student,
                    })
                })
                .collect(),
        )
    }
}

impl World<'_> {
    /// A resident's level of a skill, from the class as in the lessons.
    pub(in crate::world) fn resident_skill(&self, id: u32, skill: &str) -> u8 {
        let Some((c, npc)) = self.community.as_ref().zip(self.npc(id)) else {
            return 0;
        };
        c.skill_levels(npc, c.teacher_seed.unwrap_or(0))
            .and_then(|mut levels| levels.find(|(name, ..)| *name == skill))
            .map_or(0, |(.., level)| level)
    }
}

impl super::Community {
    pub(super) fn teacher_styles<'a>(&'a self, npc: &'a super::Npc) -> Option<&'a [String]> {
        self.teacher_seed?;
        if let Some(styles) = npc.stand_styles() {
            return Some(styles);
        }
        let class = &self.data.templates().get(&npc.template)?.class;
        Some(&self.data.classes().get(class)?.teacher.styles)
    }

    /// The live menu and the event validator must draw every skill in the
    /// same order, including entries hidden after the student levels up.
    pub(super) fn teacher_levels(
        &self,
        npc: &super::Npc,
    ) -> Option<impl Iterator<Item = (&str, &str, u8)> + '_> {
        self.skill_levels(npc, self.teacher_seed?)
    }

    /// Every skill of a resident, also in a campaign without lessons.
    pub(super) fn skill_levels(
        &self,
        npc: &super::Npc,
        seed: u64,
    ) -> Option<impl Iterator<Item = (&str, &str, u8)> + '_> {
        let class = &self.data.templates().get(&npc.template)?.class;
        let source = &self.data.classes().get(class)?.teacher;
        let mut rolls = Random(seed ^ 0x7465_6163_6865_7273 ^ u64::from(npc.id));
        let own = npc.stand_skills().cloned();
        Some(self.data.0.skills.iter().filter_map(move |(id, name)| {
            let rolled = source.level(id, &mut rolls);
            let level = match own {
                Some(ref own) => own.get(id).copied().unwrap_or(0),
                None => rolled?,
            };
            Some((id.as_str(), name.as_str(), level))
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::community::CommunityCatalog;
    use serde_json::json;
    use std::path::Path;

    /// BN applies ALL once to each missing entry before adding bonuses.
    /// Pin override precedence, reverse rng bounds and global barter.
    #[test]
    fn teacher_skills_class_distributions_match_bn_order() {
        let teacher = Teacher::class(&json!({"skills":[
            {"skill":"ALL","level":{"constant":3}},
            {"skill":"ALL","bonus":{"constant":1}},
            {"skill":["melee","dodge"],"level":{"dice":[2,1]}},
            {"skill":"melee","bonus":{"sum":[{"constant":-8},{"rng":[0,-1]}]}},
            {"skill":"survival","bonus":{"mul":[{"constant":2},{"constant":3}]}},
            {"skill":"speech","bonus":{"one_in":2}}
        ]}));
        let mut rolls = Random(42);
        for _ in 0..64 {
            assert_eq!(teacher.level("melee", &mut rolls), Some(0));
            assert_eq!(teacher.level("dodge", &mut rolls), Some(3));
            assert_eq!(teacher.level("survival", &mut rolls), Some(9));
            assert_eq!(teacher.level("swimming", &mut rolls), Some(4));
            assert!(matches!(teacher.level("speech", &mut rolls), Some(3..=4)));
            assert!(matches!(teacher.level("barter", &mut rolls), Some(6..=8)));
            assert!(matches!(
                Teacher::default().level("barter", &mut rolls),
                Some(2..=4)
            ));
        }
    }

    /// Every skill setting used by the checkout must survive parsing.
    /// Excluding the contextual weapon prevents a fictional lesson.
    #[test]
    fn teacher_skills_cover_all_checkout_class_rules() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let catalog = CommunityCatalog::load(&root).unwrap();
        assert_eq!(catalog.0.skills.len(), 27);
        assert!(!catalog.0.skills.contains_key("weapon"));
        let rows =
            crate::catalog::optional::load(&root, &crate::catalog::optional::all(&["npc_class"]))
                .unwrap();
        assert_eq!(rows.len(), 99);
        let mut total = 0;
        let mut random = Random(42);
        for row in rows {
            let class = &catalog.classes()[row["id"].as_str().unwrap()];
            for entry in row["skills"].as_array().into_iter().flatten() {
                let data = if entry["level"].is_object() {
                    &class.teacher.levels
                } else {
                    &class.teacher.bonus
                };
                for id in super::super::data::effects(&entry["skill"]).filter_map(Value::as_str) {
                    assert!(id == "ALL" || catalog.0.skills.contains_key(id));
                    assert!(data[id].roll(&mut random).is_some(), "{entry}");
                }
                total += 1;
            }
        }
        assert_eq!(total, 324);
    }
}
