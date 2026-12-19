//! Permanent mission map edits. Resolve a local point once, then apply
//! only the layers specified by BN, before ordinary construction deltas.
use crate::{overmap::SiteSection, world::settlement::Settlement, Catalog, Map, Point};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize)]
pub(super) struct Tile {
    pub at: Point,
    pub terrain: Option<String>,
    pub furniture: Option<String>,
}

/// Both standalone sectors and floors of an overmap special can host work.
pub(super) fn section(map: &Map<'_>, id: &str) -> Option<SiteSection> {
    map.section
        .iter()
        .chain(map.floor_sections.iter())
        .find(|s| s.map == id)
        .cloned()
}

impl Tile {
    pub(super) fn position(&self, section: &SiteSection) -> Result<Point> {
        section
            .translate(self.at)
            .context("invalid work site coordinates")
    }

    pub(super) fn apply(
        &self,
        map: &mut Map<'_>,
        section: &SiteSection,
        work: Option<(&str, &mut Settlement)>,
    ) -> Result<()> {
        let at = self.position(section)?;
        let data = map.catalog();
        let mut cell = map.at(at).context("missing work site tile")?;
        ensure!(
            self.terrain.is_some() || self.furniture.is_some(),
            "empty work site tile"
        );
        if let Some(id) = &self.terrain {
            cell.terrain = data.terrain(id).context("unknown work site terrain")?;
        }
        if let Some(id) = &self.furniture {
            cell.furniture = if id == "f_null" {
                None
            } else {
                Some(data.furniture(id).context("unknown work site furniture")?)
            };
            if let Some((zone, site)) = work {
                if self.terrain.is_some() {
                    return site.replace_base_tile(zone, map, at, cell);
                }
                site.replace_base_furniture(zone, map, at, cell)?;
            }
            if self.terrain.is_none() {
                map.rebuild_furniture(at, cell.furniture);
                return Ok(());
            }
        } else if let Some((zone, site)) = work {
            site.replace_base_terrain(zone, map, at, &cell.terrain.id)?;
        }
        map.rebuild_tile(at, cell);
        Ok(())
    }
}

/// Fixed, unweighted BN overlays in which a space preserves both layers.
pub(super) fn read_chunk(source: &serde_json::Value, data: &Catalog) -> Result<Vec<Tile>> {
    Chunk::deserialize(source)?.tiles(data)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Chunk {
    mapgensize: [u16; 2],
    rows: [String; 24],
    terrain: BTreeMap<char, String>,
    #[serde(default)]
    furniture: BTreeMap<char, String>,
}

impl Chunk {
    fn tiles(&self, data: &Catalog) -> Result<Vec<Tile>> {
        ensure!(self.mapgensize == [24, 24], "wrong mission footprint");
        let mut tiles = vec![];
        for (y, line) in self.rows.iter().enumerate() {
            ensure!(line.chars().count() == 24, "wrong mission row width");
            for (x, symbol) in line.chars().enumerate() {
                if symbol == ' ' {
                    continue;
                }
                let terrain = self
                    .terrain
                    .get(&symbol)
                    .context("unknown mission symbol")?;
                let furniture = self.furniture.get(&symbol);
                ensure!(
                    data.terrain(terrain).is_some()
                        && furniture
                            .map_or(true, |id| id == "f_null" || data.furniture(id).is_some()),
                    "unknown mission tile"
                );
                tiles.push(Tile {
                    at: Point {
                        x: x as u16,
                        y: y as u16,
                    },
                    terrain: Some(terrain.clone()),
                    furniture: furniture.cloned(),
                });
            }
        }
        ensure!(!tiles.is_empty(), "empty mission update");
        Ok(tiles)
    }
}
