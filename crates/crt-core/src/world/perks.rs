//! Survivor perks imported from BN `my_perks` or granted during play.
//!
//! Unknown perk ids are preserved so saves round-trip without losing modded or
//! future perks. `PROF_DICEMASTER` (or any perk carrying the
//! `NO_READING_COMPLEXITY_PENALTY` enchantment flag) removes the intelligence
//! deficit penalty when reading complex books.

use std::collections::BTreeSet;

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use super::{features::subsystem::Subsystem, gates, World};

/// BN enchantment flag that waives the reading complexity penalty.
const NO_READING_COMPLEXITY_PENALTY: &str = "NO_READING_COMPLEXITY_PENALTY";
/// Fallback id check when a perk catalog is not loaded in a minimal fixture.
const PROF_DICEMASTER: &str = "PROF_DICEMASTER";

/// Longest perk id in bytes.
const MAX_ID_LEN: usize = 256;

fn valid_id(id: &str) -> bool {
    !id.trim().is_empty() && id.len() <= MAX_ID_LEN && !id.chars().any(char::is_control)
}

/// Owned perk ids for one survivor.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Perks {
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    ids: BTreeSet<String>,
}

impl Perks {
    pub fn contains(&self, id: &str) -> bool {
        self.ids.contains(id)
    }

    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.ids.iter().map(String::as_str)
    }
}

impl Subsystem for Perks {
    fn wave() -> u16 {
        gates::LUA_PERKS
    }

    fn validate(&self, _: &World<'_>, initial: &World<'_>) -> Result<()> {
        ensure!(!self.ids.is_empty(), "empty perk set");
        ensure!(self.ids.iter().all(|id| valid_id(id)), "invalid perk id");
        if let Some(start) = initial.features.perks.as_deref() {
            ensure!(start.ids.is_subset(&self.ids), "perks lost an imported id");
        }
        Ok(())
    }

    fn validate_missing(_: &World<'_>, initial: &World<'_>) -> Result<()> {
        ensure!(initial.features.perks.is_none(), "perks are missing");
        Ok(())
    }
}

impl World<'_> {
    /// All perk ids owned by the survivor (empty before `gates::LUA_PERKS`).
    pub fn perks(&self) -> impl Iterator<Item = &str> {
        let active = self.in_wave(gates::LUA_PERKS);
        self.features
            .perks
            .iter()
            .filter(move |_| active)
            .flat_map(|p| p.iter())
    }

    /// Whether the survivor owns perk `id`.
    pub fn has_perk(&self, id: &str) -> bool {
        self.in_wave(gates::LUA_PERKS)
            && self
                .features
                .perks
                .as_deref()
                .is_some_and(|p| p.contains(id))
    }

    /// Grant a perk id to the survivor (preserving unknown ids).
    pub fn grant_perk(&mut self, id: &str) -> Result<()> {
        ensure!(
            self.in_wave(gates::LUA_PERKS),
            "perks need wave {}",
            gates::LUA_PERKS
        );
        ensure!(valid_id(id), "invalid perk id");
        self.features
            .perks
            .get_or_insert_with(Default::default)
            .ids
            .insert(id.to_owned());
        Ok(())
    }

    /// Replace owned perks with those imported from a BN save.
    pub(in crate::world) fn import_perks(&mut self, ids: &BTreeSet<String>) -> Result<()> {
        ensure!(
            self.in_wave(gates::LUA_PERKS),
            "perks need wave {}",
            gates::LUA_PERKS
        );
        ensure!(ids.iter().all(|id| valid_id(id)), "invalid perk id");
        self.features.perks = (!ids.is_empty()).then(|| Box::new(Perks { ids: ids.clone() }));
        Ok(())
    }

    /// Whether an owned perk removes the book complexity intelligence penalty
    /// (BN `NO_READING_COMPLEXITY_PENALTY` / `PROF_DICEMASTER`).
    pub(in crate::world) fn no_reading_complexity_penalty(&self) -> bool {
        if !self.in_wave(gates::LUA_PERKS) {
            return false;
        }
        let Some(perks) = self.features.perks.as_deref() else {
            return false;
        };
        if perks.contains(PROF_DICEMASTER) {
            return true;
        }
        self.map
            .catalog()
            .perk_catalog()
            .ok()
            .is_some_and(|catalog| {
                perks
                    .iter()
                    .any(|id| catalog.has_flag(id, NO_READING_COMPLEXITY_PENALTY))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MapSpec, Point, Survivor, Wave};
    use serde_json::json;

    const HERE: Point = Point { x: 1, y: 0 };

    fn world(wave: Option<Wave>) -> World<'static> {
        let data = crate::catalog::checkout::data();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"})).unwrap();
        let mut w = World::new(spec.build(data).unwrap(), HERE).unwrap();
        if let Some(wave) = wave {
            w.enable_wave(wave).unwrap();
        }
        w.set_survivor(Survivor::new(data)).unwrap();
        w
    }

    /// `data/json/perks.json` loads `PROF_DICEMASTER` with the
    /// `NO_READING_COMPLEXITY_PENALTY` enchantment flag.
    #[test]
    fn perk_catalog_loads_prof_dicemaster() {
        let data = crate::catalog::checkout::data();
        let catalog = data.perk_catalog().unwrap();
        assert!(!catalog.is_empty());
        let dm = catalog.get("PROF_DICEMASTER").expect("PROF_DICEMASTER");
        assert!(dm.flags.contains(NO_READING_COMPLEXITY_PENALTY));
        assert!(catalog.has_flag("PROF_DICEMASTER", NO_READING_COMPLEXITY_PENALTY));
    }

    /// `PROF_DICEMASTER` waives the intelligence deficit penalty in
    /// `reading_minute`, persists across snapshots, preserves unknown perks,
    /// and omits empty state / respects wave gating.
    #[test]
    fn prof_dicemaster_waives_reading_penalty_and_round_trips() {
        let mut w = world(Some(Wave::CURRENT));
        let start = w.clone();
        let base_int = w.training().map_or(8, |t| t.stats.intelligence);
        let hard = base_int + 6;
        let penalized = w.reading_minute(hard);
        let unpenalized = w.reading_minute(base_int);
        assert!(penalized > unpenalized);

        w.grant_perk("PROF_DICEMASTER").unwrap();
        w.grant_perk("mod_unknown_perk").unwrap();
        assert!(w.has_perk("PROF_DICEMASTER"));
        assert!(w.has_perk("mod_unknown_perk"));
        assert_eq!(w.reading_minute(hard), unpenalized);

        let saved = w.snapshot().unwrap();
        let mut restored = start;
        restored
            .restore_snapshot(&saved, |_| unreachable!())
            .unwrap();
        assert!(restored.has_perk("PROF_DICEMASTER"));
        assert!(restored.has_perk("mod_unknown_perk"));
        assert_eq!(restored.reading_minute(hard), unpenalized);

        // Empty perks omit state from serialized JSON, and a tampered empty
        // perk set is rejected on restore.
        let empty = serde_json::to_value(Perks::default()).unwrap();
        assert!(empty.get("ids").is_none());
        let mut bad = serde_json::to_value(&saved).unwrap();
        bad["features"]["perks"]["ids"] = json!([]);
        let bad = serde_json::from_value(bad).unwrap();
        assert!(world(Some(Wave::CURRENT))
            .restore_snapshot(&bad, |_| unreachable!())
            .is_err());

        // Earlier wave refuses grant_perk and reports no perks.
        let mut old = world(Wave::of_release("0.209.0"));
        assert!(old.grant_perk("PROF_DICEMASTER").is_err());
        assert!(!old.has_perk("PROF_DICEMASTER"));
        assert_eq!(old.reading_minute(hard), 6000 + 6 * 600);
    }

    /// `BnSave` imports `my_perks`, preserving unknown perks with a warning.
    #[test]
    fn bn_save_imports_and_warns_on_unknown_perks() {
        let data = crate::catalog::checkout::data();
        let mut warnings = BTreeSet::new();
        let mut result = crate::world::bn_save::progress::Progress::default();
        let input = vec!["PROF_DICEMASTER".to_owned(), "unknown_mod_perk".to_owned()];
        crate::world::bn_save::progress::read_perks(
            input,
            data,
            Wave::CURRENT,
            &mut result,
            &mut warnings,
        )
        .unwrap();
        assert!(result.perks.contains("PROF_DICEMASTER"));
        assert!(result.perks.contains("unknown_mod_perk"));
        assert!(
            warnings.iter().any(|w| w.contains("unknown_mod_perk")),
            "expected warning for unknown perk, got {warnings:?}"
        );
    }
}
