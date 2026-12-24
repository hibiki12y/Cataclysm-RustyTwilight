//! BN `emit` rows of emit.json: what a piece of furniture, a monster or a
//! vehicle part puts into the air.

use std::collections::BTreeMap;

use anyhow::{Context, Result};
use serde::Deserialize;

use crate::{Catalog, FieldKind};

/// One row as written. BN's defaults: intensity 1, quantity 1, chance 100.
#[derive(Debug, Deserialize)]
struct Row {
    id: String,
    field: String,
    #[serde(default = "one")]
    intensity: i64,
    #[serde(default = "one")]
    qty: i64,
    #[serde(default = "hundred")]
    chance: i64,
}

fn one() -> i64 {
    1
}

fn hundred() -> i64 {
    100
}

/// A later row with the same id replaces the earlier one, as in BN.
#[derive(Debug, Default)]
pub(crate) struct Emissions(BTreeMap<String, Row>);

impl Emissions {
    pub(crate) fn add(&mut self, text: &str) -> Result<()> {
        let row: Row = serde_json::from_str(text).context("invalid emission")?;
        self.0.insert(row.id.clone(), row);
        Ok(())
    }
}

/// An emission with BN's `check_consistency` applied.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Emission {
    pub field: FieldKind,
    /// The highest intensity that the emission builds up on a tile.
    pub intensity: u8,
    /// Intensity levels of one puff.
    pub qty: u32,
    /// Percent of the turns that emit.
    pub chance: u32,
}

impl Catalog {
    /// `None` for an unknown id or field type, which emits nothing as in BN.
    pub fn emission(&self, id: &str) -> Option<Emission> {
        let row = self.emissions.0.get(id)?;
        let field = FieldKind::from_id(&row.field)?;
        let levels = self.field_levels(field);
        let intensity = u8::try_from(row.intensity)
            .ok()
            .filter(|n| (1..=levels).contains(n))
            .unwrap_or(levels);
        Some(Emission {
            field,
            intensity,
            qty: row.qty.clamp(0, i64::from(u32::MAX)) as u32,
            chance: row.chance.clamp(1, 100) as u32,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// BN's `check_consistency`: an intensity outside the levels of the field
    /// becomes the highest, a chance outside 1 to 100 is clamped, and a row
    /// with an unknown field emits nothing. Read odd rows and compare.
    #[test]
    fn odd_rows_read_like_bn() {
        let data = Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t","name":"t","symbol":".","move_cost":2},
                {"type":"emit","id":"high","field":"fd_smoke","intensity":9,"chance":500,"qty":-3},
                {"type":"emit","id":"low","field":"fd_smoke","intensity":0,"chance":0},
                {"type":"emit","id":"lost","field":"fd_no_such"},
                {"type":"emit","id":"plain","field":"fd_smoke","qty":7},
                {"type":"emit","id":"plain","field":"fd_toxic_gas"}
            ])
            .to_string(),
        )
        .unwrap();
        let smoke = |intensity, qty, chance| Emission {
            field: FieldKind::Smoke,
            intensity,
            qty,
            chance,
        };
        assert_eq!(data.emission("high"), Some(smoke(3, 0, 100)));
        assert_eq!(data.emission("low"), Some(smoke(3, 1, 1)));
        assert_eq!(data.emission("lost"), None);
        assert_eq!(data.emission("missing"), None);
        let plain = data.emission("plain").unwrap();
        assert_eq!(
            (plain.field, plain.intensity, plain.qty),
            (FieldKind::ToxicGas, 1, 1)
        );
    }
}
