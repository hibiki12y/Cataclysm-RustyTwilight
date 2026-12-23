//! What BN saves about single squares besides terrain, furniture, traps,
//! fields and items. Few squares have any of it.
//!
//! BN ends every submap with such lists. [`Rows`] names the ones that CRT
//! reads, and [`Extras`] keeps them for one imported area, under the
//! positions of that area. A further kind of record adds one field to both
//! structs and its checks to [`Extras::validate`]. A field stays out of the
//! save while it is empty.
use super::{crops::Planted, offset, valid_id, Abs, BnSave};
use crate::world::gates;
use crate::Point;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Limit for the extras of all areas together, counted as JSON text. Item
/// state can take half of a checkpoint, and this adds an eighth.
const MAX_BYTES: usize = 4 << 20;

/// The named texts that BN code and mods attach to the furniture or to the
/// terrain of a square: the work of a multicooker, a label, a paint colour.
type Variables = BTreeMap<String, String>;
/// In reading order, so that two equal worlds give the same save. BN writes
/// the squares in the order of a hash table.
type TileVars = Vec<(Point, Variables)>;

/// The lists of one submap as BN writes them: a position in the submap, its
/// value, the next position, and so on.
#[derive(Deserialize)]
pub(super) struct Rows {
    #[serde(default)]
    furniture_vars: Vec<Value>,
    #[serde(default)]
    terrain_vars: Vec<Value>,
}

/// The records of one area at the moment of the import.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Extras {
    /// BN keeps these on a square whose furniture is gone, too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    furniture_vars: TileVars,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    terrain_vars: TileVars,
    /// The seeds under the plants of this area.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) crops: Vec<(Point, Planted)>,
}

fn order(p: Point) -> (u16, u16) {
    (p.y, p.x)
}

/// Every square comes once and after the squares to the north and west.
fn ordered<T>(list: &[(Point, T)]) -> bool {
    list.windows(2)
        .all(|pair| order(pair[0].0) < order(pair[1].0))
}

fn read_vars(at: Point, rows: Vec<Value>, list: &mut TileVars) -> Result<()> {
    ensure!(rows.len() % 2 == 0, "truncated BN tile variables");
    let mut rows = rows.into_iter();
    while let (Some(place), Some(vars)) = (rows.next(), rows.next()) {
        let [x, y] = serde_json::from_value(place).context("invalid BN tile variable position")?;
        let vars = serde_json::from_value(vars).context("invalid BN tile variables")?;
        list.push((offset(at, x, y)?, vars));
    }
    Ok(())
}

fn find(list: &TileVars, p: Point) -> Option<&Variables> {
    let i = list.binary_search_by_key(&order(p), |row| order(row.0));
    Some(&list[i.ok()?].1)
}

impl Extras {
    pub(super) fn read_submap(&mut self, at: Point, rows: Rows) -> Result<()> {
        read_vars(at, rows.furniture_vars, &mut self.furniture_vars)?;
        read_vars(at, rows.terrain_vars, &mut self.terrain_vars)
    }

    pub(super) fn add_crops(&mut self, crops: Vec<(Point, Planted)>) {
        self.crops.extend(crops);
    }

    /// Call this after the last submap. None when no square has a record.
    pub(super) fn finish(mut self) -> Result<Option<Self>> {
        for list in [&mut self.furniture_vars, &mut self.terrain_vars] {
            list.sort_by_key(|row| order(row.0));
            ensure!(ordered(list), "duplicate BN tile variables");
            // A look at a square creates an empty set in BN.
            list.retain(|(_, vars)| !vars.is_empty());
        }
        self.crops.sort_by_key(|row| order(row.0));
        ensure!(ordered(&self.crops), "invalid or duplicate BN crop");
        Ok((self != Self::default()).then_some(self))
    }

    pub(super) fn validate(&self, saved: impl Fn(Point) -> bool) -> Result<()> {
        ensure!(*self != Self::default(), "empty BN extras");
        for list in [&self.furniture_vars, &self.terrain_vars] {
            ensure!(
                ordered(list) && list.iter().all(|(p, vars)| saved(*p) && !vars.is_empty()),
                "invalid or duplicate BN tile variables"
            );
        }
        ensure!(
            ordered(&self.crops)
                && self
                    .crops
                    .iter()
                    .all(|(p, crop)| saved(*p) && valid_id(crop.seed())),
            "invalid or duplicate BN crop"
        );
        Ok(())
    }
}

impl BnSave {
    fn extras(&self) -> impl Iterator<Item = &Extras> {
        self.native_areas().filter_map(|area| area.extras.as_ref())
    }

    pub(in crate::world::bn_save) fn validate_extras(&self) -> Result<()> {
        let mut left = MAX_BYTES;
        for extras in self.extras() {
            ensure!(self.in_wave(2), "BN extras need the rules of wave 2");
            ensure!(
                extras.crops.is_empty() || self.in_wave(gates::B_PLANTED_CROPS),
                "BN crops need newer rules"
            );
            left = left
                .checked_sub(serde_json::to_string(extras)?.len())
                .context("BN tile variables are too long")?;
        }
        Ok(())
    }

    fn extras_at(&self, at: Abs) -> Option<(&Extras, Point)> {
        self.native_areas()
            .find_map(|area| Some((area.extras.as_ref()?, area.local(at)?)))
    }

    /// The variables that the furniture of this BN map square had at the
    /// moment of the import. None when it had none.
    pub fn furniture_vars(&self, at: [i32; 3]) -> Option<&BTreeMap<String, String>> {
        let (extras, p) = self.extras_at(at)?;
        find(&extras.furniture_vars, p)
    }

    /// The same for the terrain of the square, which has a set of its own.
    pub fn terrain_vars(&self, at: [i32; 3]) -> Option<&BTreeMap<String, String>> {
        let (extras, p) = self.extras_at(at)?;
        find(&extras.terrain_vars, p)
    }

    /// How many squares have variables on all floors, for the world report.
    /// An import without any reports nothing, like one of an older release.
    pub(super) fn tile_vars_info(&self) -> Option<Value> {
        self.extras().next()?;
        let count = |list: fn(&Extras) -> &TileVars| -> usize {
            self.extras().map(|extras| list(extras).len()).sum()
        };
        Some(json!({
            "furniture": count(|extras| &extras.furniture_vars),
            "terrain": count(|extras| &extras.terrain_vars),
        }))
    }
}
