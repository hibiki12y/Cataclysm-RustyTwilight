//! Resolve profession implants and optional starting CBMs in the same order
//! for the character editor, the first turn and checkpoint reconstruction.
use anyhow::{ensure, Context, Result};

use super::{CharacterCatalog, CharacterOptions, Profession, Scenario};
use crate::{Bionic, Catalog};

struct Loadout<'a> {
    scene: &'a Scenario,
    job: &'a Profession,
    traits: &'a [String],
    data: &'a Catalog,
    installed: Vec<String>,
}

impl<'a> Loadout<'a> {
    fn new(
        c: &'a CharacterCatalog,
        data: &'a Catalog,
        options: &'a CharacterOptions,
    ) -> Option<Self> {
        let scene = c.scenarios.get(&options.scenario)?;
        let job = c.professions.get(&options.profession)?;
        let mut loadout = Self {
            scene,
            job,
            traits: &options.traits,
            data,
            installed: Vec::new(),
        };
        // Some BN devices have no CRT implementation yet. Keep the actual
        // granted set identical to what the world can install, including
        // legitimate repeated power storage modules.
        for id in scene.forced_bionics.iter().chain(&job.bionics) {
            if let Some(b) = data.bionic(id) {
                loadout.install(b);
            }
        }
        Some(loadout)
    }

    /// A permanent device can provide a separate switch, e.g. Enhanced
    /// Hearing comes with Sound Dampeners. Only the parent costs points.
    fn install(&mut self, b: &Bionic) -> bool {
        self.installed.push(b.id.clone());
        if !self.data.accepts_starting_implants(&self.installed) {
            self.installed.pop();
            return false;
        }
        for id in &b.extras.included_bionics {
            if !self.installed.contains(id) {
                self.installed.push(id.clone());
                if !self.data.accepts_starting_implants(&self.installed) {
                    self.installed.pop();
                }
            }
        }
        true
    }

    fn add(&mut self, b: &Bionic) -> bool {
        let id = &b.id;
        if self.scene.forbids_bionics
            || self.job.forbids_bionics
            || !(b.starting_bionic
                || self.scene.allowed_bionics.contains(id)
                || self.job.allowed_bionics.contains(id))
            || self.scene.forbidden_bionics.contains(id)
            || self.job.forbidden_bionics.contains(id)
            || self.installed.contains(id)
            || b.extras.canceled_mutations.iter().any(|t| {
                self.traits.contains(t)
                    || self.job.traits.contains(t)
                    || self.scene.forced_traits.contains(t)
            })
            || b.upgraded_bionic
                .as_ref()
                .is_some_and(|lower| self.installed.contains(lower))
            || self
                .installed
                .iter()
                .any(|other| b.available_upgrades.contains(other))
        {
            return false;
        }
        self.install(b)
    }
}

impl CharacterCatalog {
    /// A trait cannot be bought when a granted or chosen implant corrects it.
    /// Keep older command-line character records under their original rules.
    pub(super) fn blocked_traits<'a>(
        &self,
        data: &'a Catalog,
        options: &CharacterOptions,
        include_purchases: bool,
    ) -> std::collections::BTreeSet<&'a str> {
        if !options.map_start {
            return Default::default();
        }
        let Some(loadout) = Loadout::new(self, data, options) else {
            return Default::default();
        };
        loadout
            .installed
            .iter()
            .chain(options.bionics.iter().filter(|_| include_purchases))
            .filter_map(|id| data.bionic(id))
            .flat_map(|b| &b.extras.canceled_mutations)
            .map(String::as_str)
            .collect()
    }

    /// Remove incompatible purchases after changing scenario, job or traits.
    /// Actual game creation rejects an invalid combination instead.
    pub fn retain_compatible_bionics(&self, data: &Catalog, options: &mut CharacterOptions) {
        let mut choices = std::mem::take(&mut options.bionics);
        if let Some(mut loadout) = Loadout::new(self, data, options) {
            choices.retain(|id| data.bionic(id).is_some_and(|b| loadout.add(b)));
        }
        options.bionics = choices;
    }

    pub(super) fn resolve_implants(
        &self,
        data: &Catalog,
        options: &CharacterOptions,
    ) -> Result<Vec<String>> {
        let mut loadout =
            Loadout::new(self, data, options).context("unknown profession or scenario")?;
        for id in &loadout.installed {
            let b = data.bionic(id).context("unknown granted bionic")?;
            ensure!(
                !b.extras
                    .canceled_mutations
                    .iter()
                    .any(|t| options.traits.contains(t)),
                "trait conflicts with granted bionic {id}"
            );
        }
        for id in &options.bionics {
            let b = data.bionic(id).context("unknown bionic")?;
            ensure!(loadout.add(b), "unavailable starting bionic {id}");
        }
        Ok(loadout.installed)
    }

    /// Each remaining choice is checked against all the installed modules,
    /// independently of other candidates in the list.
    pub fn available_bionics<'a>(
        &self,
        data: &'a Catalog,
        options: &CharacterOptions,
    ) -> Vec<&'a str> {
        let Some(mut loadout) = Loadout::new(self, data, options) else {
            return Vec::new();
        };
        for id in &options.bionics {
            if let Some(b) = data.bionic(id) {
                loadout.add(b);
            }
        }
        let base_len = loadout.installed.len();
        data.bionics()
            .filter_map(|b| {
                if !loadout.add(b) {
                    return None;
                }
                loadout.installed.truncate(base_len);
                Some(b.id.as_str())
            })
            .collect()
    }
}
