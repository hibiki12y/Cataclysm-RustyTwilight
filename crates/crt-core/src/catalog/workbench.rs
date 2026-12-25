//! Workbenches of furniture and vehicle parts. BN keeps the best multiplier
//! and the load that a bench carries without slowing the work.
use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Context, Result};
use serde::Serialize;
use serde_json::Value;

use super::optional;
use super::records::Record;
use super::weapon::{mass_mg, volume_ml};

/// Above these limits BN works at a quarter of the speed of the bench.
const MOST_MASS_MG: u64 = 1_000_000_000;
const MOST_VOLUME_ML: u64 = 1_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub(crate) struct Workbench {
    pub multiplier: f32,
    mass_mg: u64,
    volume_ml: u64,
}

impl Workbench {
    /// workbench_crafting_speed_multiplier: the full multiplier up to the
    /// allowed load, then a straight line down to one quarter.
    pub fn speed(&self, mass_mg: u64, volume_ml: u64) -> f32 {
        let share = |value: u64, low: u64, high: u64| {
            if value < low {
                1.
            } else if value > high {
                0.25
            } else {
                1. - 0.75 * (value - low) as f32 / (high - low).max(1) as f32
            }
        };
        self.multiplier
            * share(mass_mg, self.mass_mg, MOST_MASS_MG)
            * share(volume_ml, self.volume_ml, MOST_VOLUME_ML)
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct Benches {
    pub hands: Workbench,
    pub ground: Workbench,
    furniture: BTreeMap<String, Workbench>,
    parts: BTreeMap<String, Workbench>,
    /// Benches that could not be read. Fingerprints of jobs leave them out.
    #[serde(skip)]
    pub tolerated: Vec<String>,
}

impl Benches {
    pub fn furniture(&self, id: &str) -> Option<&Workbench> {
        self.furniture.get(id)
    }

    pub fn part(&self, id: &str) -> Option<&Workbench> {
        self.parts.get(id)
    }
}

#[derive(Debug)]
struct Row {
    template: Option<String>,
    parent: Option<String>,
    workbench: Option<Value>,
}

#[derive(Debug, Default)]
pub(super) struct Loader {
    furniture: BTreeMap<String, Row>,
    parts: BTreeMap<String, Row>,
}

impl Loader {
    pub fn add_furniture(&mut self, input: &optional::Row<'_>) -> Result<()> {
        insert_row(&mut self.furniture, input)
    }

    pub fn add_part(&mut self, input: &optional::Row<'_>) -> Result<()> {
        insert_row(&mut self.parts, input)
    }

    /// Releases before wave 2 ignored workbenches, so a bench that cannot be
    /// read is left out instead of refusing the campaign of a mod.
    pub fn finish(self) -> Benches {
        let mut tolerated = Vec::new();
        let furniture = resolve(&self.furniture, "furniture", &mut tolerated);
        // BN takes both of these from invisible furniture. A small data pack
        // without them still has hands and a floor.
        let or = |id: &str, multiplier: f32, mass_mg: u64, volume_ml: u64| {
            furniture.get(id).copied().unwrap_or(Workbench {
                multiplier,
                mass_mg,
                volume_ml,
            })
        };
        Benches {
            hands: or("f_fake_bench_hands", 1., 5_000_000, 10_000),
            ground: or("f_ground_crafting_spot", 0.7, MOST_MASS_MG, MOST_VOLUME_ML),
            parts: resolve(&self.parts, "vehicle", &mut tolerated),
            furniture,
            tolerated,
        }
    }
}

/// A later layer may replace a bench or copy the entry it replaces.
fn field<T: serde::de::DeserializeOwned>(record: Record<'_>, key: &str) -> Result<Option<T>> {
    Ok(record
        .get(key)
        .map(serde_json::from_str::<Option<T>>)
        .transpose()?
        .flatten())
}

fn insert_row(rows: &mut BTreeMap<String, Row>, input: &optional::Row<'_>) -> Result<()> {
    match input.checked() {
        Some(record) => insert(rows, record),
        None => {
            let optional::Row::Whole(text) = input else {
                anyhow::bail!("missing record");
            };
            let value: Value = serde_json::from_str(text)?;
            let field_val = |key: &str| -> Result<Option<String>> {
                Ok(value
                    .get(key)
                    .map(|v| serde_json::from_value::<Option<String>>(v.clone()))
                    .transpose()?
                    .flatten())
            };
            let id = field_val("id")?;
            let template = field_val("abstract")?;
            let Some(key) = id.or_else(|| template.clone()) else {
                return Ok(());
            };
            let mut row = Row {
                template,
                parent: field_val("copy-from")?,
                workbench: value.get("workbench").filter(|v| !v.is_null()).cloned(),
            };
            if let Some(old) = rows
                .remove(&key)
                .filter(|_| row.parent.as_deref() == Some(&*key))
            {
                row.parent = old.parent;
                row.workbench = row.workbench.or(old.workbench);
            }
            rows.insert(key, row);
            Ok(())
        }
    }
}

fn insert(rows: &mut BTreeMap<String, Row>, record: Record<'_>) -> Result<()> {
    let id: Option<String> = field(record, "id")?;
    let template: Option<String> = field(record, "abstract")?;
    let Some(key) = id.or_else(|| template.clone()) else {
        // The table of the same kind reports a record without an id.
        return Ok(());
    };
    let mut row = Row {
        template,
        parent: field(record, "copy-from")?,
        workbench: field(record, "workbench")?,
    };
    if let Some(old) = rows
        .remove(&key)
        .filter(|_| row.parent.as_deref() == Some(&*key))
    {
        row.parent = old.parent;
        row.workbench = row.workbench.or(old.workbench);
    }
    rows.insert(key, row);
    Ok(())
}

/// BN uses `delete` only for sets of flags, so an overturned table that
/// copies a table still counts as a bench.
fn resolve(
    rows: &BTreeMap<String, Row>,
    kind: &str,
    tolerated: &mut Vec<String>,
) -> BTreeMap<String, Workbench> {
    let mut benches = BTreeMap::new();
    for (id, row) in rows.iter().filter(|(_, row)| row.template.is_none()) {
        match inherited(rows, id, row) {
            Ok(Some(bench)) => _ = benches.insert(id.clone(), bench),
            Ok(None) => {}
            Err(e) => tolerated.push(format!("{kind} workbench {id}: {e:#}")),
        }
    }
    benches
}

fn inherited(rows: &BTreeMap<String, Row>, id: &str, row: &Row) -> Result<Option<Workbench>> {
    let (mut current, mut seen) = (row, BTreeSet::from([id]));
    while current.workbench.is_none() {
        let Some((name, parent)) = current
            .parent
            .as_deref()
            .and_then(|name| rows.get_key_value(name))
        else {
            break;
        };
        ensure!(seen.insert(name), "copy-from cycle at {name}");
        current = parent;
    }
    current.workbench.as_ref().map(read).transpose()
}

fn read(value: &Value) -> Result<Workbench> {
    let limit = |key: &str, parse: fn(&Value) -> Option<i64>| {
        value.get(key).map_or(Ok(u64::MAX), |v| {
            parse(v)
                .and_then(|n| u64::try_from(n).ok())
                .with_context(|| format!("invalid workbench {key}"))
        })
    };
    let multiplier = value.get("multiplier").map_or(Some(1.), Value::as_f64);
    let multiplier = multiplier.context("invalid workbench multiplier")? as f32;
    ensure!(
        multiplier.is_finite() && multiplier > 0.,
        "invalid workbench multiplier"
    );
    Ok(Workbench {
        multiplier,
        mass_mg: limit("mass", mass_mg)?,
        volume_ml: limit("volume", volume_ml)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_row(row: &str) -> Record<'static> {
        let with_type = row.replacen('{', r#"{"type":"furniture","#, 1);
        let parsed = Box::leak(Box::new(
            super::super::records::Records::split(format!("[{with_type}]")).unwrap(),
        ));
        parsed.get(0).unwrap()
    }

    /// A bench keeps its full speed up to the allowed load. From there the
    /// speed falls in a straight line to a quarter at a ton. Mass and volume
    /// count separately, so a craft that is both slows down twice.
    #[test]
    fn an_overloaded_bench_slows_down_to_a_quarter() {
        let mut loader = Loader::default();
        insert(
            &mut loader.furniture,
            parse_row(
                r#"{"id":"bench","workbench":{"multiplier":1.2,"mass":"500 kg","volume":"200L"}}"#,
            ),
        )
        .unwrap();
        let benches = loader.finish();
        let bench = benches.furniture("bench").unwrap();
        for (kg, liters, expected) in [
            (0, 0, 1.2),
            (499, 199, 1.2),
            (750, 0, 1.2 * 0.625),
            (1000, 0, 0.3),
            (2000, 0, 0.3),
            (0, 600, 1.2 * 0.625),
            (2000, 2000, 1.2 / 16.),
        ] {
            let speed = bench.speed(kg * 1_000_000, liters * 1000);
            assert!((speed - expected).abs() < 1e-5, "{kg} {liters}: {speed}");
        }
        assert_eq!(benches.hands.speed(4_999_999, 9_999), 1.);
        assert_eq!(benches.ground.speed(4_999_999, 9_999), 0.7);
    }

    /// Copies take the bench of their parent, a mod can replace one entry,
    /// and an entry that names itself keeps what it had before. Bad numbers
    /// and copies in a circle give no bench and are reported.
    #[test]
    fn copies_and_mods_keep_or_replace_the_bench() {
        let mut loader = Loader::default();
        for row in [
            r#"{"abstract":"base","workbench":{"multiplier":1.1,"mass":"1 kg","volume":"1L"}}"#,
            r#"{"id":"copy","copy-from":"base"}"#,
            r#"{"id":"plain"}"#,
            r#"{"id":"copy","copy-from":"copy"}"#,
            r#"{"id":"next","copy-from":"copy","workbench":{"multiplier":2}}"#,
        ] {
            insert(&mut loader.parts, parse_row(row)).unwrap();
        }
        let benches = loader.finish();
        assert_eq!(benches.part("copy").unwrap().multiplier, 1.1);
        assert_eq!(benches.part("next").unwrap().multiplier, 2.);
        assert_eq!(benches.part("next").unwrap().speed(u64::MAX, 0), 0.5);
        assert!(benches.part("plain").is_none());
        assert!(benches.part("base").is_none());
        assert!(benches.furniture("copy").is_none());
        for rows in [
            &[
                r#"{"id":"a","copy-from":"b"}"#,
                r#"{"id":"b","copy-from":"a"}"#,
            ][..],
            &[r#"{"id":"a","workbench":{"multiplier":0}}"#],
            &[r#"{"id":"a","workbench":{"mass":"heavy"}}"#],
        ] {
            let mut loader = Loader::default();
            for row in rows {
                insert(&mut loader.furniture, parse_row(row)).unwrap();
            }
            let benches = loader.finish();
            assert!(!benches.tolerated.is_empty(), "{rows:?}");
            assert!(benches.furniture("a").is_none(), "{rows:?}");
        }
    }
}
