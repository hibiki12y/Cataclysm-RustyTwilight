//! A BN world records the *current* intensity and age of each field. A
//! negative age is a delay, not elapsed mapgen time. Keep the loaded values
//! separate from the initial placements used by generated buildings.
use super::{Cell, FieldKind, Map, Point};
use crate::{Catalog, Device};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Conditions {
    pub fields: Vec<LoadedField>,
    pub batteries: Vec<Bank>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LoadedField {
    pub position: Point,
    pub kind: FieldKind,
    pub intensity: u8,
    pub age: i32,
}

impl LoadedField {
    pub fn key(&self) -> (u16, u16, FieldKind) {
        (self.position.y, self.position.x, self.kind)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Bank {
    pub position: Point,
    pub stored: u32,
    pub capacity: u32,
}

impl Conditions {
    pub fn validate(&self, saved: impl Fn(Point) -> bool) -> Result<()> {
        ensure!(
            self.fields.windows(2).all(|w| w[0].key() < w[1].key())
                && self.fields.iter().all(|f| f.intensity > 0
                    && (f.intensity <= 3 || !f.kind.classic())
                    && saved(f.position)),
            "invalid or repeated BN field"
        );
        let mut occupied = HashSet::new();
        ensure!(
            self.batteries.iter().all(|bank| saved(bank.position)
                && occupied.insert(bank.position)
                && bank.capacity > 0
                && bank.stored <= bank.capacity),
            "invalid or repeated BN storage battery"
        );
        Ok(())
    }

    pub fn stored_kj(&self) -> u64 {
        self.batteries.iter().map(|b| u64::from(b.stored)).sum()
    }

    pub fn field(&self, p: Point, kind: FieldKind) -> Option<&LoadedField> {
        let i = self
            .fields
            .binary_search_by_key(&(p.y, p.x, kind), LoadedField::key)
            .ok()?;
        self.fields.get(i)
    }

    /// The fields that rule wave 1 no longer drops from an import.
    pub fn has_wave_1_fields(&self) -> bool {
        use FieldKind::{ColdAir, Fog, Water};
        self.fields
            .iter()
            .any(|f| !f.kind.classic() || matches!(f.kind, ColdAir | Fog | Water))
    }

    /// Squares that a survivor should not step on. Stains do not count.
    pub fn harmful<'c>(&'c self, data: &'c Catalog) -> impl Iterator<Item = Point> + 'c {
        self.fields
            .iter()
            .filter(|f| f.kind.classic() || data.climate.fields[&f.kind].harms(f.intensity))
            .map(|f| f.position)
    }

    pub fn allows(&self, kind: FieldKind) -> bool {
        self.fields.iter().any(|f| f.kind == kind)
    }
}

impl Map<'_> {
    pub(crate) fn set_conditions(&mut self, state: &Conditions) -> Result<()> {
        for bank in &state.batteries {
            let device = self
                .at(bank.position)
                .and_then(|Cell { furniture, .. }| furniture)
                .and_then(|f| f.site.device.as_ref());
            ensure!(
                matches!(device, Some(Device::Battery { capacity }) if *capacity == bank.capacity),
                "BN storage battery missing or capacity changed at {},{}",
                bank.position.x,
                bank.position.y
            );
        }
        let rules = &self.catalog().climate.fields;
        ensure!(
            state
                .fields
                .iter()
                .all(|f| f.intensity <= rules[&f.kind].levels()),
            "invalid BN field intensity"
        );
        self.conditions = Some(std::sync::Arc::new(state.clone()));
        Ok(())
    }
}
