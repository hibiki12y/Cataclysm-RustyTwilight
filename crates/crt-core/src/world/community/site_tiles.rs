//! Permanent mission map edits. Resolve a local point once, then apply
//! only the layers specified by BN, before ordinary construction deltas.
use crate::{overmap::SiteSection, world::settlement::Settlement, Map, Point};
use anyhow::{ensure, Context, Result};
use serde::Serialize;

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
