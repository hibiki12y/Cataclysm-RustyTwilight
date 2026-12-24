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
    // Shown in the question only, so the magic fingerprint stays the same.
    #[serde(skip)]
    name: String,
    #[serde(skip)]
    locked: Vec<String>,
}

#[derive(Deserialize)]
struct RawClass {
    #[serde(default)]
    spells_learned: Vec<(String, u8)>,
    #[serde(default)]
    cancels: Vec<String>,
}

impl SpellClass {
    fn read(row: &Value, data: &Catalog, names: &BTreeMap<String, String>) -> Result<Self> {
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
        let name = |id: &str| names.get(id).cloned().unwrap_or_else(|| id.to_owned());
        let mut locked = Vec::new();
        for id in raw.cancels {
            locked.push(name(&id));
            ensure!(
                !id.trim().is_empty()
                    && id.len() <= 256
                    && !id.chars().any(char::is_control)
                    && cancels.insert(id),
                "invalid spell class cancellation"
            );
        }
        Ok(Self {
            grants,
            cancels,
            name: optional::id(row).map(name)?,
            locked,
        })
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
        let rows = optional::load(&root.join("traits"), &optional::all(&["mutation"]))?;
        // A class may lock out traits of the base game as well as of the pack.
        let names: BTreeMap<_, _> = rows
            .iter()
            .filter_map(|row| {
                let name = &row["name"];
                let name = name.as_str().or_else(|| name["str"].as_str())?;
                Some((row["id"].as_str()?.to_owned(), name.to_owned()))
            })
            .collect();
        for row in rows {
            let id = optional::id(&row)?;
            if used.contains(id) {
                let class = SpellClass::read(&row, self, &names)?;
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

    /// The display name of a class, and of each trait that it locks out.
    pub(crate) fn spell_class_names<'a>(&'a self, class: &str) -> Option<(&'a str, Vec<&'a str>)> {
        let def = self.magic.teachers.as_ref()?.get(class)?;
        let locked = def.locked.iter().map(String::as_str).collect();
        Some((&def.name, locked))
    }

    /// Whether either class locks out the other.
    pub(crate) fn spell_classes_oppose(&self, a: &str, b: &str) -> bool {
        let cancels = |a: &str, b| self.spell_class_cancels(a).is_some_and(|c| c.contains(b));
        cancels(a, b) || cancels(b, a)
    }

    /// The menu and replay check the same class relationships. Replay must
    /// use the classes held at enrollment, before any later lesson grants.
    pub(crate) fn spell_class_allowed(
        &self,
        class: &str,
        knows: bool,
        confirmed: bool,
        active: impl Fn(&str) -> bool,
    ) -> bool {
        let Some(cancels) = self.spell_class_cancels(class) else {
            return false;
        };
        (knows || confirmed || active(class) || cancels.is_empty())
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
