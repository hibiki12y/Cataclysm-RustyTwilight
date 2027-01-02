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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::checkout::implants;

    /// What: `CharacterCatalog::preview` must resolve starting martial art
    /// styles from profession and selected traits even when `map_start` is
    /// `false`. Why: #670 dropped starting styles in CLI `--campaign` starts
    /// without `--scenario` because `starting_styles` returned early when
    /// `!self.map_start`. How: preview `fencer`, `MARTIAL_ARTS`, and `boxer` +
    /// `MARTIAL_ARTS2` with `map_start: false` and compare against
    /// `map_start: true`.
    #[test]
    fn preview_resolves_starting_styles_without_map_start() -> Result<()> {
        let data = implants();
        let catalog = data.character_catalog()?;

        for (profession, traits, expected) in [
            ("fencer", vec![], vec![("MARTIAL_FENCING", "style_fencing")]),
            (
                "unemployed",
                vec!["MARTIAL_ARTS"],
                vec![("MARTIAL_ARTS", "style_karate")],
            ),
            (
                "boxer",
                vec!["MARTIAL_ARTS2"],
                vec![
                    ("PROF_BOXER", "style_boxing"),
                    ("MARTIAL_ARTS2", "style_krav_maga"),
                ],
            ),
        ] {
            let options = |map_start| CharacterOptions {
                profession: profession.into(),
                traits: traits.iter().map(|&t| t.to_owned()).collect(),
                freeform: true,
                map_start,
                ..Default::default()
            };
            let cli = catalog.preview(data, &options(false), 42)?;
            let scenario = catalog.preview(data, &options(true), 42)?;
            for (grant, style) in expected {
                assert_eq!(cli.styles.get(grant).map(String::as_str), Some(style));
                assert_eq!(scenario.styles.get(grant).map(String::as_str), Some(style));
            }
            assert_eq!(cli.styles, scenario.styles);
        }
        Ok(())
    }
}
