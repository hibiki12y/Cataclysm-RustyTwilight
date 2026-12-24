//! What BN saves about single squares besides terrain, furniture, traps,
//! fields and items. Few squares have any of it.
//!
//! BN ends every submap with such lists. [`Rows`] names the ones that CRT
//! reads, and [`Extras`] keeps them for one imported area, under the
//! positions of that area. A further kind of record adds one field to both
//! structs and its checks to [`Extras::validate`]. A field stays out of the
//! save while it is empty.
use super::{
    crops::Planted, offset, records, valid_id, Abs, BnSave, Budget, ImportLimit, Inventory,
};
use crate::map::sites::{Rest, SavedSite, DONE};
use crate::world::{gates, items::max_water_poison, SaveFault};
use crate::Point;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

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
    /// Six values for each square: `x, y, z, counter, id, components`.
    #[serde(default)]
    partial_constructions: Vec<Value>,
    /// Three values for each square: `[x, y, text]`.
    #[serde(default)]
    graffiti: Vec<Value>,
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
    /// The constructions that BN had begun.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) sites: Vec<(Point, SavedSite)>,
    /// The graffiti text on squares of this area.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) graffiti: Vec<(Point, String)>,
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
    ensure!(rows.len() % 2 == 0, SaveFault::TileVarsTruncated);
    let mut rows = rows.into_iter();
    while let (Some(place), Some(vars)) = (rows.next(), rows.next()) {
        let [x, y] = serde_json::from_value(place).map_err(SaveFault::TileVarPosition)?;
        let vars = serde_json::from_value(vars).map_err(SaveFault::TileVarValue)?;
        list.push((offset(at, x, y)?, vars));
    }
    Ok(())
}

/// BN writes the floor of the square as an absolute height, `x` and `y` in
/// the submap. Old versions wrote a number for the plan.
fn read_sites(
    at: Point,
    z: i32,
    rows: Vec<Value>,
    inventory: &mut Inventory<'_>,
    list: &mut Vec<(Point, SavedSite)>,
) -> Result<()> {
    ensure!(rows.len() % 6 == 0, "truncated BN construction site");
    let mut rows = rows.into_iter();
    while let Some(x) = rows.next() {
        let mut next = || rows.next().context("truncated BN construction site");
        let (y, floor, counter, id, parts) = (next()?, next()?, next()?, next()?, next()?);
        let x = serde_json::from_value(x).context("invalid BN construction position")?;
        let y = serde_json::from_value(y).context("invalid BN construction position")?;
        ensure!(
            floor.as_i64() == Some(i64::from(z)),
            "BN construction on another floor"
        );
        let counter = counter
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|&n| n <= DONE)
            .context("invalid BN construction progress")?;
        let plan = match id {
            Value::String(id) if id.is_empty() => None,
            Value::String(id) => {
                ensure!(valid_id(&id), "invalid BN construction id");
                Some(id)
            }
            Value::Number(n) if n.is_i64() || n.is_u64() => None,
            _ => anyhow::bail!("invalid BN construction id"),
        };
        match &plan {
            None => inventory.warnings.insert(
                "Unfinished constructions of an old BN version can only be taken down.".into(),
            ),
            Some(id) if inventory.data.construction(id).is_none() => inventory.warnings.insert(
                format!("Unfinished construction {id} can only be taken down."),
            ),
            Some(_) => false,
        };
        let mut site = SavedSite {
            plan,
            counter,
            parts: Vec::new(),
            poison: BTreeMap::new(),
            rest: None,
        };
        for part in parts.as_array().context("invalid BN construction parts")? {
            let (item, poison) = inventory.component(part)?;
            if let Some(strength) = poison {
                let i = u16::try_from(site.parts.len())?;
                site.poison.insert(i, strength);
            }
            site.parts.push(item);
        }
        list.push((offset(at, x, y)?, site));
    }
    Ok(())
}

fn distinct(sites: &[(Point, SavedSite)]) -> bool {
    sites
        .windows(2)
        .all(|pair| order(pair[0].0) < order(pair[1].0))
}

fn sound(site: &SavedSite) -> bool {
    site.counter <= DONE
        && site.plan.as_deref().map_or(true, valid_id)
        && site
            .rest
            .map_or(true, |r| r.total >= 1 && r.left <= r.total)
        && site.poison.iter().all(|(&i, &n)| {
            site.parts
                .get(usize::from(i))
                .is_some_and(|part| (1..=max_water_poison(&part.id)).contains(&n))
        })
}

fn find(list: &TileVars, p: Point) -> Option<&Variables> {
    let i = list.binary_search_by_key(&order(p), |row| order(row.0));
    Some(&list[i.ok()?].1)
}

impl Extras {
    fn site(&self, p: Point) -> Option<&SavedSite> {
        let i = self
            .sites
            .binary_search_by_key(&order(p), |row| order(row.0));
        Some(&self.sites[i.ok()?].1)
    }

    /// False without a site on the square.
    fn set_rest(&mut self, p: Point, rest: Rest) -> bool {
        let i = self
            .sites
            .binary_search_by_key(&order(p), |row| order(row.0));
        i.map(|i| self.sites[i].1.rest = Some(rest)).is_ok()
    }

    pub(super) fn read_submap(
        &mut self,
        at: Point,
        z: i32,
        rows: Rows,
        inventory: &mut Inventory<'_>,
    ) -> Result<()> {
        read_vars(at, rows.furniture_vars, &mut self.furniture_vars)?;
        read_vars(at, rows.terrain_vars, &mut self.terrain_vars)?;
        let sites = rows.partial_constructions;
        read_sites(at, z, sites, inventory, &mut self.sites)?;
        records::read_graffiti(at, rows.graffiti, &mut self.graffiti)
    }

    pub(super) fn add_crops(&mut self, crops: Vec<(Point, Planted)>) {
        self.crops.extend(crops);
    }

    /// Call this after the last submap. None when no square has a record.
    pub(super) fn finish(mut self) -> Result<Option<Self>> {
        for list in [&mut self.furniture_vars, &mut self.terrain_vars] {
            list.sort_by_key(|row| order(row.0));
            ensure!(ordered(list), SaveFault::TileVarsTwice);
            // A look at a square creates an empty set in BN.
            list.retain(|(_, vars)| !vars.is_empty());
        }
        self.crops.sort_by_key(|row| order(row.0));
        ensure!(ordered(&self.crops), "invalid or duplicate BN crop");
        self.sites.sort_by_key(|row| order(row.0));
        ensure!(distinct(&self.sites), "duplicate BN construction site");
        self.graffiti.sort_by_key(|row| order(row.0));
        ensure!(ordered(&self.graffiti), "duplicate BN graffiti");
        Ok((self != Self::default()).then_some(self))
    }

    pub(super) fn validate(&self, saved: impl Fn(Point) -> bool) -> Result<()> {
        ensure!(*self != Self::default(), "empty BN extras");
        for list in [&self.furniture_vars, &self.terrain_vars] {
            ensure!(
                ordered(list) && list.iter().all(|(p, vars)| saved(*p) && !vars.is_empty()),
                SaveFault::TileVarsMisplaced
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
        ensure!(
            distinct(&self.sites) && self.sites.iter().all(|(p, site)| saved(*p) && sound(site)),
            "invalid or duplicate BN construction site"
        );
        ensure!(
            ordered(&self.graffiti)
                && self.graffiti.iter().all(|(p, text)| {
                    saved(*p) && !text.is_empty() && text.len() <= records::MAX_GRAFFITI_TEXT
                }),
            "invalid or duplicate BN graffiti"
        );
        Ok(())
    }
}

impl BnSave {
    fn extras(&self) -> impl Iterator<Item = &Extras> {
        self.native_areas().filter_map(|area| area.extras.as_ref())
    }

    pub(in crate::world::bn_save) fn validate_extras(&self) -> Result<()> {
        let mut left = Budget::new(ImportLimit::TileText);
        for extras in self.extras() {
            ensure!(self.in_wave(2), "BN extras need the rules of wave 2");
            ensure!(
                extras.crops.is_empty() || self.in_wave(gates::B_PLANTED_CROPS),
                "BN crops need newer rules"
            );
            ensure!(
                extras.sites.is_empty() || self.in_wave(gates::B_PARTIAL_CONSTRUCTION),
                "BN constructions before their rules"
            );
            ensure!(
                extras.graffiti.is_empty() || self.in_wave(gates::B_MAP_RECORDS),
                "BN graffiti before its rules"
            );
            left.take(serde_json::to_string(extras)?.len())?;
        }
        Ok(())
    }

    fn extras_at(&self, at: Abs) -> Option<(&Extras, Point)> {
        self.native_areas()
            .find_map(|area| Some((area.extras.as_ref()?, area.local(at)?)))
    }

    /// The construction that BN had begun on this map square. For the running
    /// build activity, which `b-activity-work` reads.
    #[allow(dead_code)]
    pub(in crate::world::bn_save) fn unfinished_at(&self, at: Abs) -> Option<&SavedSite> {
        let (extras, p) = self.extras_at(at)?;
        extras.site(p)
    }

    /// Keep the exact rest of that activity. False without a site there.
    #[allow(dead_code)]
    pub(in crate::world::bn_save) fn set_site_rest(&mut self, at: Abs, rest: Rest) -> bool {
        let mut areas = self
            .nearby
            .iter_mut()
            .chain(self.floors.iter_mut().flatten());
        areas
            .find_map(|area| {
                let p = area.local(at)?;
                Some(area.extras.as_mut()?.set_rest(p, rest))
            })
            .unwrap_or(false)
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
        self.extras()
            .find(|e| !(e.furniture_vars.is_empty() && e.terrain_vars.is_empty()))?;
        let count = |list: fn(&Extras) -> &TileVars| -> usize {
            self.extras().map(|extras| list(extras).len()).sum()
        };
        Some(json!({
            "furniture": count(|extras| &extras.furniture_vars),
            "terrain": count(|extras| &extras.terrain_vars),
        }))
    }

    /// How many unfinished constructions all floors have. None without any.
    pub(super) fn unfinished_count(&self) -> Option<usize> {
        let count = self.extras().map(|extras| extras.sites.len()).sum();
        (count > 0).then_some(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A running construction keeps its exact rest only on the square that
    /// has a site; any other square says no.
    #[test]
    fn the_rest_of_a_running_construction_goes_to_its_site() {
        let at = Point { x: 3, y: 4 };
        let site = SavedSite {
            plan: None,
            counter: 0,
            parts: Vec::new(),
            poison: BTreeMap::new(),
            rest: None,
        };
        let mut extras = Extras {
            sites: vec![(at, site)],
            ..Extras::default()
        };
        let rest = Rest { left: 7, total: 10 };
        assert!(!extras.set_rest(Point { x: 4, y: 3 }, rest));
        assert!(extras.set_rest(at, rest));
        assert_eq!(extras.site(at).and_then(|s| s.rest), Some(rest));
    }
}
