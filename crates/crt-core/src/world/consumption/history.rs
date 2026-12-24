//! The meals of the last days, BN `Character::consumption_history`. Food that
//! was eaten lately tastes worse. Medicine is not in it.

use std::collections::BTreeSet;

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{gates, World};
use crate::{world::features::subsystem::Subsystem, Catalog};

/// A meal counts for two days.
const RECENT: i64 = 2 * 86400;
/// More rows than play can make in two days.
const ROWS: usize = 100_000;

const UNKNOWN: &str = "Meals of unknown types were left out of the food record.";

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Meal {
    item: String,
    /// Seconds after the start of the game, negative for an imported meal.
    at: i64,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// The oldest meal first.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct History {
    /// Leading rows that came from a BN save.
    #[serde(default, skip_serializing_if = "is_zero")]
    imported: u32,
    meals: Vec<Meal>,
}

impl History {
    pub(super) fn count(&self, item: &str, now: i64) -> usize {
        self.meals
            .iter()
            .filter(|meal| meal.at > now - RECENT && meal.item == item)
            .count()
    }

    /// BN appends and then drops old rows from the front only, so an old meal
    /// behind a newer one stays.
    pub(super) fn push(&mut self, item: &str, now: i64) {
        self.meals.push(Meal {
            item: item.to_owned(),
            at: now,
        });
        let old = self
            .meals
            .iter()
            .take_while(|meal| meal.at < now - RECENT)
            .count();
        self.meals.drain(..old);
        self.imported = self
            .imported
            .saturating_sub(u32::try_from(old).unwrap_or(u32::MAX));
    }

    /// `player.consumption_history` of a BN save that was written at `turn`.
    pub(in crate::world) fn read(
        rows: &Value,
        turn: u32,
        data: &Catalog,
        warnings: &mut BTreeSet<String>,
    ) -> Result<Option<Self>> {
        let rows = match rows {
            Value::Null => return Ok(None),
            Value::Array(rows) => rows,
            _ => bail!("invalid BN food record"),
        };
        ensure!(rows.len() <= ROWS, "the BN food record is too long");
        let mut meals = Vec::new();
        for row in rows {
            let row = row.as_object().context("invalid BN meal")?;
            // BN allows a row without one of its members.
            let at = row.get("time").map_or(Some(0), Value::as_i64);
            // BN reads the time into an int.
            let at = at.filter(|&t| i32::try_from(t).is_ok());
            let at = at.context("invalid BN meal time")?;
            let item = row.get("type_id").map_or(Some(""), Value::as_str);
            let item = item.context("invalid BN meal type")?;
            if data.item_kind(item).is_none() {
                if !matches!(item, "" | "null") {
                    warnings.insert(UNKNOWN.to_owned());
                }
                continue;
            }
            meals.push(Meal {
                item: item.to_owned(),
                at: at.saturating_sub(i64::from(turn)),
            });
        }
        let imported = u32::try_from(meals.len())?;
        Ok((!meals.is_empty()).then_some(Self { imported, meals }))
    }
}

impl History {
    /// What holds for every record. Play can add to a full import.
    fn check_rows(&self, data: &Catalog) -> Result<()> {
        let imported = self.imported as usize;
        ensure!(
            !self.meals.is_empty()
                && imported <= self.meals.len().min(ROWS)
                && self.meals.len() - imported <= ROWS,
            "invalid food record"
        );
        ensure!(
            self.meals.iter().all(|m| data.item_kind(&m.item).is_some()),
            "unknown food in the food record"
        );
        Ok(())
    }

    /// The record of a stored import, before it enters a world: it holds
    /// only rows of a BN save that was written at `turn`.
    pub(in crate::world) fn check_import(&self, turn: u32, data: &Catalog) -> Result<()> {
        self.check_rows(data)?;
        let time = |m: &Meal| m.at.checked_add(i64::from(turn));
        ensure!(
            self.imported as usize == self.meals.len()
                && self
                    .meals
                    .iter()
                    .all(|m| time(m).is_some_and(|t| i32::try_from(t).is_ok())),
            "invalid food record"
        );
        Ok(())
    }
}

impl Subsystem for History {
    fn wave() -> u16 {
        gates::SM_DIET
    }

    /// Play only appends at the end and drops at the front.
    fn validate(&self, world: &World<'_>, initial: &World<'_>) -> Result<()> {
        let data = world.map.catalog();
        let now = world.diet_clock();
        let imported = self.imported as usize;
        self.check_rows(data)?;
        let start = initial
            .features
            .diet
            .as_ref()
            .map_or(&[][..], |h| &h.meals[..]);
        ensure!(
            start.ends_with(&self.meals[..imported]),
            "the imported meals changed"
        );
        // A meal drops the rows at the front that were old then.
        let kept = self.meals.last().map_or(0, |m| m.at.saturating_sub(RECENT));
        let dropped = &start[..start.len() - imported];
        ensure!(
            dropped.is_empty()
                || imported < self.meals.len() && dropped.iter().all(|m| m.at < kept),
            "imported meals are missing"
        );
        let played = &self.meals[imported..];
        ensure!(
            played.iter().all(|m| (0..=now).contains(&m.at))
                && played.windows(2).all(|w| w[0].at <= w[1].at),
            "invalid meal times"
        );
        Ok(())
    }

    fn validate_missing(_world: &World<'_>, initial: &World<'_>) -> Result<()> {
        ensure!(
            initial.features.diet.is_none(),
            "the food record is missing"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A meal counts for less than two days, and only old rows at the front
    /// are dropped.
    #[test]
    fn the_record_counts_two_days() {
        let mut record = History::default();
        record.push("apple", 0);
        assert_eq!(record.count("apple", RECENT - 1), 1);
        assert_eq!(record.count("apple", RECENT), 0);
        record.push("pear", RECENT);
        assert_eq!(record.meals.len(), 2);
        record.push("pear", RECENT + 1);
        assert_eq!(record.meals.len(), 2);
        assert_eq!(record.count("pear", RECENT + 1), 2);
        assert_eq!(record.count("apple", RECENT + 1), 0);
    }
}
