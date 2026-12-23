//! Only campaigns with spell teachers import the pack's class grants.
//! They are separate from the ordinary mutation and crafting loaders.
use super::super::{optional, Catalog};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Debug, Serialize)]
pub(super) struct SpellClass {
    grants: BTreeMap<String, u8>,
    cancels: BTreeSet<String>,
}

#[derive(Deserialize)]
struct RawClass {
    #[serde(default)]
    spells_learned: Vec<(String, u8)>,
    #[serde(default)]
    cancels: Vec<String>,
}

impl SpellClass {
    fn read(row: &Value, data: &Catalog) -> Result<Self> {
        let raw = RawClass::deserialize(row)?;
        let mut grants = BTreeMap::new();
        let mut cancels = BTreeSet::new();
        for (id, level) in raw.spells_learned {
            // Preserve the source grant even when the engine cannot cast
            // the spell. The grant is a minimum level, not a stackable bonus.
            ensure!(
                data.spell(&id).is_some() && grants.insert(id.clone(), level).is_none(),
                "missing or duplicate class spell {id}"
            );
        }
        for id in raw.cancels {
            ensure!(
                !id.trim().is_empty()
                    && id.len() <= 256
                    && !id.chars().any(char::is_control)
                    && cancels.insert(id),
                "invalid spell class cancellation"
            );
        }
        Ok(Self { grants, cancels })
    }
}

impl Catalog {
    /// Select the same pack as enable_spell_progression or enable_spell_effects.
    /// Older campaigns keep their original imports and magic fingerprint.
    pub fn enable_spell_teachers(&mut self, root: &Path) -> Result<()> {
        ensure!(
            self.spell_progression() && !self.spell_teachers_enabled(),
            "invalid spell teacher setup"
        );
        let used: BTreeSet<_> = self.spells().filter_map(|s| s.lesson_class()).collect();
        let mut classes = BTreeMap::new();
        for row in optional::load(&root.join("traits"), &optional::all(&["mutation"]))? {
            let id = optional::id(&row)?;
            if used.contains(id) {
                let class = SpellClass::read(&row, self)?;
                ensure!(
                    classes.insert(id.to_owned(), class).is_none(),
                    "duplicate spell class {id}"
                );
            }
        }
        self.magic.teachers = Some(classes);
        Ok(())
    }

    pub fn spell_teachers_enabled(&self) -> bool {
        self.magic.teachers.is_some()
    }

    pub fn spell_class_grants(&self, class: &str) -> Option<&BTreeMap<String, u8>> {
        Some(&self.magic.teachers.as_ref()?.get(class)?.grants)
    }

    pub fn spell_class_cancels(&self, class: &str) -> Option<&BTreeSet<String>> {
        Some(&self.magic.teachers.as_ref()?.get(class)?.cancels)
    }

    /// The menu and replay check the same class relationships. Replay must
    /// use the classes held at enrollment, before any later lesson grants.
    pub(crate) fn spell_class_allowed(
        &self,
        class: &str,
        knows: bool,
        active: impl Fn(&str) -> bool,
    ) -> bool {
        let Some(cancels) = self.spell_class_cancels(class) else {
            return false;
        };
        (knows || active(class) || cancels.is_empty())
            && !cancels.iter().any(|id| active(id))
            && !self.opposing_spell_classes(class).any(active)
    }

    fn opposing_spell_classes<'a>(&'a self, class: &'a str) -> impl Iterator<Item = &'a str> {
        self.magic
            .teachers
            .iter()
            .flatten()
            .filter(move |(_, def)| def.cancels.contains(class))
            .map(|(id, _)| id.as_str())
    }
}
