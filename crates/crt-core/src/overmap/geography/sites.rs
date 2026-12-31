//! BN's city lots and special sites share one coordinate system. A plan's
//! origin may be outside its footprint. Rotate every floor about that origin.
mod load;
pub(super) use load::LandscapeRules;

use super::{add, rng::Rng, Grid, Land, Pos};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, OnceLock},
};

#[derive(Debug, Default)]
pub(crate) struct Sites {
    source: load::Source,
    resolved: OnceLock<Resolved>,
}

#[derive(Debug, Default)]
struct Resolved {
    plans: BTreeMap<String, Plan>,
    populations: BTreeMap<String, super::population::Population>,
    linear: BTreeSet<String>,
    specials: Vec<String>,
    starts: BTreeSet<String>,
    pools: BTreeMap<String, Pool>,
    locations: BTreeMap<String, Vec<Land>>,
    legacy_locations: Option<BTreeMap<String, Vec<Land>>>,
    landscape: Arc<LandscapeRules>,
}

/// The keys of a BN building bin are ordered by ID. Each entry holds the
/// exclusive end of its interval so a zero weight cannot win a draw.
#[derive(Debug, Default)]
struct Pool(Vec<(u32, String)>);

impl Pool {
    fn pick(&self, rng: &mut Rng) -> Option<&str> {
        let total = self.0.last()?.0;
        // weighted_int_list uses rng_bits() modulo the total. Drawing a
        // number in 0..total directly would also advance the stream differently.
        let bits = rng.int(i32::MIN, i32::MAX).abs_diff(i32::MIN);
        let slot = bits % total;
        let i = self.0.partition_point(|(end, _)| *end <= slot);
        Some(&self.0[i].1)
    }
}

impl Sites {
    /// Resolve forward references and weighted bins only after all active
    /// layers have been read. A later overlay invalidates that projection.
    pub(crate) fn add(&mut self, row: &Value) {
        self.resolved.take();
        self.source.add(row);
    }

    fn catalog(&self) -> &Resolved {
        self.resolved.get_or_init(|| self.source.resolve())
    }

    /// End directions are part of a connection mask only for linear OMTs.
    /// A building such as church_steeple_end has a real cardinal rotation.
    pub(super) fn line_type<'a>(&self, id: &'a str) -> Option<&'a str> {
        let lines = &self.catalog().linear;
        LINES
            .iter()
            .find_map(|suffix| id.strip_suffix(suffix).filter(|base| lines.contains(*base)))
    }

    pub(super) fn population(&self, id: &str) -> Option<&super::population::Population> {
        let populations = &self.catalog().populations;
        populations
            .get(id)
            .or_else(|| populations.get(self.line_type(id).unwrap_or_else(|| base(id))))
    }

    pub(super) fn specials(&self) -> impl Iterator<Item = &Plan> {
        let data = self.catalog();
        data.specials.iter().map(|id| &data.plans[id])
    }

    pub(super) fn plans(&self) -> impl Iterator<Item = &Plan> {
        self.catalog().plans.values()
    }

    /// A rare start can use an enabled special or a lot drawn by the active
    /// region. Keep disabled templates available for nested map generation.
    pub(super) fn start_plans(&self) -> impl Iterator<Item = &Plan> {
        let starts = &self.catalog().starts;
        self.plans()
            .filter(|p| starts.contains(&p.id) && !p.flags.contains("RESTRICTED"))
    }

    pub(super) fn plan(&self, id: &str) -> Option<&Plan> {
        self.catalog().plans.get(id)
    }

    pub(super) fn pick(&self, pool: &str, rng: &mut Rng) -> Option<&Plan> {
        self.plan(self.catalog().pools.get(pool)?.pick(rng)?)
    }

    pub(super) fn has_pool(&self, pool: &str) -> bool {
        self.catalog().pools.contains_key(pool)
    }

    /// Procedural lower floors also need the join rules of the original
    /// mutable special, even if a later mod only changed its frequency.
    pub(super) fn special_data(&self, id: &str) -> Option<&Value> {
        self.source.special_data(id)
    }

    pub(super) fn isolated_city(&self) -> &Value {
        &self.source.isolated
    }

    pub(super) fn city_param(&self, key: &str) -> i32 {
        self.source.city_param(key)
    }

    pub(super) fn landscape(&self) -> Arc<LandscapeRules> {
        self.catalog().landscape.clone()
    }

    /// A placement can name several alternatives, each an overmap_location
    /// defined by terrain IDs, terrain flags, or both.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn matches(&self, locations: &[String], land: Land) -> bool {
        self.matches_for(locations, land, false)
    }

    pub(super) fn matches_for(
        &self,
        locations: &[String],
        land: Land,
        legacy_region: bool,
    ) -> bool {
        let catalog = self.catalog();
        let allowed = if legacy_region {
            catalog
                .legacy_locations
                .as_ref()
                .unwrap_or(&catalog.locations)
        } else {
            &catalog.locations
        };
        locations
            .iter()
            .any(|id| allowed.get(id).is_some_and(|list| list.contains(&land)))
    }
}

#[derive(Clone, Debug)]
pub(super) struct Plan {
    pub(super) id: String,
    pub(super) cells: Vec<Cell>,
    pub(super) connections: Vec<Connection>,
    pub(super) flags: BTreeSet<String>,
    pub(super) occurrences: [i32; 2],
    pub(super) city_distance: [i32; 2],
    pub(super) city_sizes: [i32; 2],
    pub(super) rotate: bool,
    /// The containing overmap, expressed in absolute overmap coordinates.
    pub(super) absolute: Option<Pos>,
    /// The allowed origins within that overmap, in local terrain squares.
    origin: Option<[[i32; 3]; 2]>,
    checks: Option<Vec<Cell>>,
}

impl Plan {
    pub(super) fn allows_origin(&self, at: Pos) -> bool {
        let Some([lo, hi]) = self.origin else {
            return true;
        };
        [at[0], at[1], 0]
            .into_iter()
            .enumerate()
            .all(|(i, v)| (lo[i]..=hi[i]).contains(&v))
    }

    pub(super) fn requirements(&self) -> &[Cell] {
        self.checks.as_deref().unwrap_or(&self.cells)
    }

    pub(super) fn width(&self) -> i32 {
        (0..2)
            .map(|axis| {
                let coords = self.requirements().iter().map(|c| c.at[axis]);
                let (Some(lo), Some(hi)) = (coords.clone().min(), coords.max()) else {
                    return 0;
                };
                hi - lo + 1
            })
            .max()
            .unwrap_or_default()
    }

    pub(super) fn rotations(&self) -> std::ops::Range<usize> {
        0..if self.rotate { 4 } else { 1 }
    }

    /// The caller checks that the entire footprint fits before placing it.
    /// Under `codex_w2_b2` (`#475`), nested `empty_rock` cells cannot overwrite
    /// an explicit non-rock cell placed earlier by the same plan (Island Cove).
    pub(super) fn put(&self, grid: &mut Grid, origin: Pos, turns: usize) {
        let mut written = grid.codex_w2_b2.then(std::collections::BTreeSet::new);
        for cell in &self.cells {
            let [x, y] = cell.pos(origin, turns);
            let at = [x, y, cell.at[2]];
            let id = cell.terrain(turns);
            if let Some(seen) = &mut written {
                if id == "empty_rock" && seen.contains(&at) {
                    continue;
                }
                if id != "empty_rock" {
                    seen.insert(at);
                }
            }
            grid.put(at, id);
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Cell {
    pub(super) at: [i32; 3],
    pub(super) id: String,
    pub(super) locations: Vec<String>,
    facing: Facing,
}

impl Cell {
    pub(super) fn pos(&self, origin: Pos, turns: usize) -> Pos {
        add(origin, rotate([self.at[0], self.at[1]], turns))
    }

    pub(super) fn terrain(&self, turns: usize) -> String {
        let n = turns % 4;
        match self.facing {
            Facing::Fixed => self.id.clone(),
            Facing::Cardinal(first) => {
                format!("{}_{}", base(&self.id), DIRECTIONS[(first + n) % 4])
            }
            Facing::Line(mask) => {
                let rotated = ((mask << n) | (mask >> (4 - n))) & 15;
                let prefix = &self.id[..self.id.len() - LINES[mask].len()];
                format!("{prefix}{}", LINES[rotated])
            }
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Connection {
    pub(super) at: [i32; 3],
    pub(super) from: Option<[i32; 3]>,
    pub(super) kind: String,
    pub(super) existing: bool,
}

impl Connection {
    pub(super) fn pos(&self, origin: Pos, turns: usize) -> Pos {
        add(origin, rotate([self.at[0], self.at[1]], turns))
    }
}

pub(super) fn rotate([x, y]: Pos, turns: usize) -> Pos {
    match turns % 4 {
        0 => [x, y],
        1 => [-y, x],
        2 => [-x, -y],
        _ => [y, -x],
    }
}

const DIRECTIONS: [&str; 4] = ["north", "east", "south", "west"];

/// BN indexes linear tiles by the four bits north, east, south and west.
/// A dead end is named for the direction in which the road stops.
pub(super) const LINES: [&str; 16] = [
    "_isolated",
    "_end_south",
    "_end_west",
    "_ne",
    "_end_north",
    "_ns",
    "_es",
    "_nes",
    "_end_east",
    "_wn",
    "_ew",
    "_new",
    "_sw",
    "_nsw",
    "_esw",
    "_nesw",
];

#[derive(Clone, Copy, Debug)]
enum Facing {
    Fixed,
    Cardinal(usize),
    Line(usize),
}

pub(super) fn base(id: &str) -> &str {
    id.rsplit_once('_')
        .filter(|(_, suffix)| DIRECTIONS.contains(suffix))
        .map_or(id, |(name, _)| name)
}

#[cfg(test)]
mod tests;
