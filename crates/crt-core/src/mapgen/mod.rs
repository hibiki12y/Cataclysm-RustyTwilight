//! Seeded tiles, loose items and monster spawns from a single-level JSON mapgen object.

mod groups;
mod library;
mod palette;
mod region;
mod spawn;
mod weights;

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use unicode_segmentation::UnicodeSegmentation;

use crate::{random::Random, Catalog, Map, Point};
pub(crate) use groups::MonsterGroups;
pub use library::MapLibrary;
pub(crate) use palette::{validate_palettes, NamedPalette, Palette};
pub(crate) use region::{Region, RegionSettings};
use spawn::SpawnRule;
pub use spawn::{Spawn, SpawnKind};

/// Check every alternative before sampling, even one with a very small weight.
/// The caller verifies terminal ids. They need no outgoing edges here.
fn check_cycles<'a, T, I>(
    name: &str,
    entries: &'a BTreeMap<String, T>,
    edges: impl Fn(&'a T) -> I,
) -> Result<()>
where
    I: Iterator<Item = &'a String>,
{
    let mut complete = BTreeSet::new();
    let mut visiting = BTreeSet::new();
    for root in entries.keys() {
        let mut pending = vec![(root, false)];
        while let Some((id, exit)) = pending.pop() {
            if exit {
                visiting.remove(id);
                complete.insert(id);
            } else if !complete.contains(id) {
                if let Some(entry) = entries.get(id) {
                    ensure!(visiting.insert(id), "{name} cycle involving {id}");
                    pending.push((id, true));
                    pending.extend(edges(entry).map(|id| (id, false)));
                }
            }
        }
    }
    Ok(())
}

/// A map and the placements requested by its mapgen record, before gameplay begins.
#[derive(Debug)]
pub struct GeneratedMap<'a> {
    pub map: Map<'a>,
    pub spawns: Vec<Spawn>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapSpec {
    pub rows: Vec<String>,
    pub fill_ter: Option<String>,
    #[serde(default)]
    place_item: Vec<SpawnRule>,
    #[serde(default)]
    place_monster: Vec<SpawnRule>,
    #[serde(flatten)]
    palette: Palette,
}

impl MapSpec {
    fn dimensions(&self) -> Result<(u16, u16)> {
        let height = u16::try_from(self.rows.len()).context("map too tall")?;
        let first = self.rows.first().context("map has no rows")?;
        let width = u16::try_from(first.graphemes(true).count()).context("map too wide")?;
        ensure!(width > 0, "empty map row");
        Ok((width, height))
    }

    /// Fixed maps and the original relay mission do not require a seed.
    pub fn build<'a>(&self, catalog: &'a Catalog) -> Result<Map<'a>> {
        self.build_seeded(catalog, 0)
    }

    pub fn build_seeded<'a>(&self, catalog: &'a Catalog, seed: u64) -> Result<Map<'a>> {
        Ok(self.build_populated(catalog, seed)?.map)
    }

    /// Use an independent stream so adding a spawn cannot change a terrain or furniture roll.
    pub fn build_populated<'a>(&self, catalog: &'a Catalog, seed: u64) -> Result<GeneratedMap<'a>> {
        let mut rng = Random(seed);
        let mut spawn_rng = Random(seed ^ 0x7370_6177_6e73_0001);
        let mut rolls = spawn::SpawnRolls::default();
        let (width, height) = self.dimensions()?;
        let coordinates = self
            .place_item
            .iter()
            .map(|rule| (SpawnKind::Item, rule))
            .chain(
                self.place_monster
                    .iter()
                    .map(|rule| (SpawnKind::Monster, rule)),
            );
        for (kind, rule) in coordinates.clone() {
            rule.validate(kind, Some((width, height)), catalog)
                .with_context(|| format!("invalid {kind:?} placement"))?;
        }
        let fill = self
            .fill_ter
            .as_deref()
            .map(|id| {
                catalog
                    .terrain(id)
                    .with_context(|| format!("unknown terrain {id}"))
            })
            .transpose()?;
        let placements = self.palette.prepare(catalog, &mut rng)?;
        let mut cells = Vec::new();
        for (y, row) in self.rows.iter().enumerate() {
            let start = cells.len();
            for (x, key) in row.graphemes(true).enumerate() {
                palette::check_key(key)?;
                let pos = Point {
                    x: u16::try_from(x).context("map too wide")?,
                    y: y as u16,
                };
                placements
                    .spawn(catalog, key, pos, &mut spawn_rng, &mut rolls)
                    .with_context(|| format!("spawn key {key:?} at ({x}, {y})"))?;
                cells.push(
                    placements
                        .cell(catalog, key, fill, &mut rng)
                        .with_context(|| format!("map key {key:?} at ({x}, {y})"))?,
                );
            }
            ensure!(
                cells.len() - start == usize::from(width),
                "uneven map row at y={y}"
            );
        }
        catalog.region.apply(catalog, &mut cells, &mut rng);
        for (_, rule) in coordinates {
            rule.roll(None, catalog, &mut spawn_rng, &mut rolls)?;
        }
        Ok(GeneratedMap {
            map: Map::from_cells(catalog, width, height, cells),
            spawns: rolls.spawns,
        })
    }
}
