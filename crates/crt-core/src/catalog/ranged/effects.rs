//! BN `ammo_effect` records: the fields that a round lays along its flight
//! (`trail`) and where it lands (`aoe`), and the entries that CRT cannot play.
//! A record that appears twice replaces the earlier one as a whole.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Context, Result};
use serde::Serialize;
use serde_json::Value;

use super::traits::Special;
use crate::FieldKind;

/// One field that a round lays: a chance for each square, an intensity
/// between two bounds and, for the landing, a radius.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct Spread {
    pub(crate) kind: FieldKind,
    pub(crate) min: u8,
    pub(crate) max: u8,
    /// Percent for each square.
    pub(crate) chance: u8,
    pub(crate) radius: u8,
    pub(crate) passable: bool,
    pub(crate) sees: bool,
}

/// The fields of all effects of one gun or one round, in the order of their ids.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub(crate) struct Fields {
    pub(crate) trail: Vec<Spread>,
    pub(crate) landing: Vec<Spread>,
}

impl Fields {
    pub(crate) fn join(&self, other: &Self) -> Self {
        Self {
            trail: [self.trail.as_slice(), other.trail.as_slice()].concat(),
            landing: [self.landing.as_slice(), other.landing.as_slice()].concat(),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.trail.is_empty() && self.landing.is_empty()
    }
}

#[derive(Clone, Debug, Default)]
struct Record {
    trail: Option<Spread>,
    landing: Option<Spread>,
    unsupported: Vec<&'static str>,
    flash: bool,
    emp: bool,
}

/// Every `ammo_effect` record, by id.
#[derive(Clone, Debug, Default)]
pub(crate) struct Effects {
    records: BTreeMap<String, Record>,
}

fn small(row: &Value, key: &str, default: u8) -> Result<u8> {
    match row.get(key) {
        None => Ok(default),
        Some(v) => v
            .as_u64()
            .and_then(|n| u8::try_from(n).ok())
            .with_context(|| format!("invalid ammo_effect {key}")),
    }
}

fn spread(row: &Value, landing: bool) -> Result<(Option<Spread>, Vec<&'static str>)> {
    let Some(id) = row.get("field_type").and_then(Value::as_str) else {
        return Ok((None, Vec::new()));
    };
    let mut unsupported = Vec::new();
    let Some(kind) = FieldKind::from_id(id) else {
        // `fd_null` is no field, and a field that no catalog defines is lost.
        if id != "fd_null" {
            unsupported.push(if landing {
                "aoe.field_type"
            } else {
                "trail.field_type"
            });
        }
        return Ok((None, unsupported));
    };
    let (min, max) = (
        small(row, "intensity_min", 1)?,
        small(row, "intensity_max", 1)?,
    );
    ensure!(min <= max, "invalid ammo_effect intensity range");
    let chance = small(row, "chance", 100)?;
    ensure!(chance <= 100, "invalid ammo_effect chance");
    // BN `aoe_radius` defaults to 1; `aoe_size` is unused by `apply_ammo_effects`.
    let radius = small(row, "radius", 1)?;
    if landing && row.get("radius_z").and_then(Value::as_u64).unwrap_or(0) > 0 {
        unsupported.push("aoe.radius_z");
    }
    Ok((
        Some(Spread {
            kind,
            min,
            max,
            chance,
            radius: if landing { radius } else { 0 },
            passable: row["check_passable"] == true,
            sees: row["check_sees"] == true,
        }),
        unsupported,
    ))
}

impl Effects {
    /// Read a record. A later record with the same id replaces the earlier one.
    pub(crate) fn add(&mut self, record: &Value) -> Result<()> {
        let id = record["id"].as_str().context("missing ammo_effect id")?;
        let mut row = Record::default();
        for (key, landing) in [("trail", false), ("aoe", true)] {
            let Some(data) = record.get(key).filter(|d| d.is_object()) else {
                continue;
            };
            let (found, mut lost) = spread(data, landing)?;
            if landing {
                row.landing = found;
            } else {
                row.trail = found;
            }
            row.unsupported.append(&mut lost);
        }
        if record["do_emp_blast"] == true {
            row.unsupported.push("do_emp_blast");
        }
        // The flash is the work of the package for flash and gas.
        if record["do_flashbang"] == true {
            row.unsupported.push("do_flashbang");
        }
        if record["explosion"].get("fragment_effect").is_some() {
            row.unsupported.push("explosion.fragment_effect");
        }
        row.flash = record["do_flashbang"] == true;
        row.emp = record["do_emp_blast"] == true;
        row.unsupported.sort_unstable();
        row.unsupported.dedup();
        self.records.insert(id.to_owned(), row);
        Ok(())
    }

    /// The fields of a set of effect ids.
    pub(crate) fn fields(&self, ids: &BTreeSet<String>) -> Fields {
        let mut fields = Fields::default();
        for row in ids.iter().filter_map(|id| self.records.get(id)) {
            fields.trail.extend(row.trail);
            fields.landing.extend(row.landing);
        }
        fields
    }

    /// What a cooked off special round of these effects does apart from its
    /// explosions.
    pub(crate) fn special(&self, ids: &BTreeSet<String>) -> Special {
        let rows: Vec<_> = ids.iter().filter_map(|id| self.records.get(id)).collect();
        Special {
            fields: Fields {
                trail: Vec::new(),
                landing: rows.iter().filter_map(|r| r.landing).collect(),
            },
            flash: rows.iter().any(|r| r.flash),
            emp: rows.iter().any(|r| r.emp),
        }
    }

    /// Entries that CRT reads and does not play, as (id, entry).
    pub(crate) fn unsupported(&self) -> Vec<(String, &'static str)> {
        self.records
            .iter()
            .flat_map(|(id, row)| row.unsupported.iter().map(move |e| (id.clone(), *e)))
            .collect()
    }
}
