//! Read the variable-width field stream in submap::store and the
//! point / poly_serialized pairs used for active furniture.
use super::{offset, valid_id, Inventory, Point};
use crate::{
    map::conditions::{Bank, Conditions, LoadedField},
    FieldKind,
};
use anyhow::{ensure, Context, Result};
use serde_json::Value;
use std::collections::HashSet;

impl super::BnSave {
    pub fn has_fungicidal_gas(&self) -> bool {
        self.native_areas().any(|area| {
            area.conditions
                .as_ref()
                .is_some_and(|c| c.allows(FieldKind::FungicidalGas))
        })
    }

    /// An import from before rule wave 1 dropped most fields. It cannot
    /// contain them now.
    pub(in crate::world::bn_save) fn has_known_fields(&self) -> bool {
        self.in_wave(1)
            || !self
                .native_areas()
                .filter_map(|area| area.conditions.as_ref())
                .any(Conditions::has_wave_1_fields)
    }
}

impl Conditions {
    pub(super) fn read_submap(
        &mut self,
        origin: Point,
        fields: &[Value],
        devices: &[Value],
        inv: &mut Inventory<'_>,
    ) -> Result<()> {
        ensure!(
            fields.len() % 3 == 0 && fields.len() <= 3 * 144,
            "invalid BN field table"
        );
        let mut seen = HashSet::new();
        for row in fields.chunks_exact(3) {
            let position = offset(
                origin,
                serde_json::from_value(row[0].clone())?,
                serde_json::from_value(row[1].clone())?,
            )?;
            ensure!(seen.insert(position), "duplicate BN field square");
            let list = row[2].as_array().context("invalid BN field list")?;
            ensure!(!list.is_empty(), "empty BN field list");
            let mut entries = list.iter().peekable();
            while let Some(id) = entries.next() {
                let kind = if let Some(name) = id.as_str() {
                    ensure!(valid_id(name), "invalid BN field id");
                    FieldKind::from_id(name)
                } else {
                    let code = serde_json::from_value::<u32>(id.clone())
                        .context("invalid legacy field id")?;
                    inv.data.climate.legacy.get(&code).copied()
                };
                let intensity = serde_json::from_value::<u8>(
                    entries
                        .next()
                        .context("missing BN field intensity")?
                        .clone(),
                )?;
                let age = serde_json::from_value(
                    entries.next().context("missing BN field age")?.clone(),
                )?;
                if entries.peek().is_some_and(|v| v.is_object()) {
                    let metadata = entries.next().expect("peeked object");
                    if let Some(value) = metadata.get("electricity_conducted") {
                        ensure!(value.is_boolean(), "invalid BN electricity flag");
                    }
                }
                // Only the own types of a mod are unknown here.
                let Some(kind) = kind else {
                    inv.warnings
                        .insert("Unsupported field types were omitted.".into());
                    continue;
                };
                let levels = inv.data.climate.fields[&kind].levels();
                ensure!(
                    (1..=levels).contains(&intensity),
                    "invalid BN field intensity"
                );
                self.fields.push(LoadedField {
                    position,
                    kind,
                    intensity,
                    age,
                });
            }
        }
        ensure!(
            devices.len() % 2 == 0 && devices.len() <= 2 * 144,
            "invalid BN active furniture table"
        );
        seen.clear();
        for row in devices.chunks_exact(2) {
            let [x, y] = serde_json::from_value::<[u16; 2]>(row[0].clone())?;
            let position = offset(origin, x, y)?;
            ensure!(seen.insert(position), "duplicate BN active furniture");
            let state = row[1].as_array().context("invalid BN active furniture")?;
            if matches!(state.as_slice(), [Value::Null]) {
                continue;
            }
            ensure!(
                state.len() == 2 && state[0].as_str().is_some_and(valid_id) && state[1].is_object(),
                "invalid BN active furniture entry"
            );
            if state[0] == "battery" {
                self.batteries.push(Bank {
                    position,
                    stored: serde_json::from_value(state[1]["stored"].clone())
                        .context("invalid BN stored charge")?,
                    capacity: serde_json::from_value(state[1]["max_stored"].clone())
                        .context("invalid BN battery capacity")?,
                });
            } else {
                inv.warnings.insert(
                    "Other active furniture restarts from its current tile definition.".into(),
                );
            }
        }
        Ok(())
    }
}
