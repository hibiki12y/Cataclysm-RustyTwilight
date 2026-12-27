//! A starting trait teaches one of its BN martial arts. A style already
//! learned from another trait cannot use up a second training choice.
use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Result};

use super::CharacterOptions;
use crate::Catalog;

#[derive(Default)]
pub(super) struct StartingStyles {
    pub(super) selected: BTreeMap<String, String>,
    pub(super) choices: BTreeMap<String, Vec<String>>,
}

impl CharacterOptions {
    fn starting_styles(&self, data: &Catalog, traits: &BTreeSet<String>) -> StartingStyles {
        let mut result = StartingStyles::default();
        if !self.map_start {
            return result;
        }
        let mut grants = Vec::new();
        for id in traits {
            let Some(trait_data) = data.mutation(id) else {
                continue;
            };
            let mut choices = Vec::new();
            for style in &trait_data.initial_ma_styles {
                if data.martial_style(style).is_some() && !choices.contains(style) {
                    choices.push(style.clone());
                }
            }
            if !choices.is_empty() {
                let requested = self.styles.get(id).filter(|s| choices.contains(s));
                grants.push((id, choices, requested));
            }
        }
        // Reserve fixed grants (e.g. Boxing for a Boxer) before explicit
        // picks. Fill remaining slots in trait id order without rolling RNG.
        grants.sort_by_key(|(_, choices, requested)| (choices.len() > 1, requested.is_none()));
        let mut learned = BTreeSet::new();
        for (id, choices, requested) in grants {
            let Some(style) = requested
                .into_iter()
                .chain(&choices)
                .find(|s| !learned.contains(*s))
            else {
                continue;
            };
            learned.insert(style.clone());
            result.selected.insert(id.clone(), style.clone());
            result.choices.insert(id.clone(), choices);
        }
        for (id, choices) in &mut result.choices {
            choices.retain(|s| s == &result.selected[id] || !learned.contains(s));
        }
        result
    }

    /// Preview edits can remove a granting trait or introduce a fixed grant.
    pub(super) fn retain_compatible_styles(&mut self, data: &Catalog, traits: &BTreeSet<String>) {
        if !self.styles.is_empty() {
            let resolved = self.starting_styles(data, traits);
            self.styles
                .retain(|id, style| resolved.selected.get(id) == Some(style));
        }
    }

    /// Launch must reject forged grants, incompatible styles and duplicate picks.
    pub(super) fn resolve_styles(
        &self,
        data: &Catalog,
        traits: &BTreeSet<String>,
    ) -> Result<StartingStyles> {
        let resolved = self.starting_styles(data, traits);
        for (id, style) in &self.styles {
            ensure!(
                resolved.selected.get(id) == Some(style),
                "unavailable starting martial art {style} for trait {id}"
            );
        }
        Ok(resolved)
    }
}
