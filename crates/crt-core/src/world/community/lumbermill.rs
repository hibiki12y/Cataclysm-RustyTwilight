//! The mill's later supply requests modify four joined BN ground sectors
//! and one roof. Earlier deliveries must not imply any completed repairs.
use super::{site_tiles, worksites::Worksite, CommunityCatalog, Goal, World};
use crate::{overmap::Building, Catalog, Map, MapLibrary, Point};
use anyhow::{ensure, Context, Result};
use serde_json::json;
use std::sync::Arc;

pub(super) const NAILS: &str = "MISSION_LUMBERMILL_GET_6800_NAILS";
pub(super) const BLANKETS: &str = "MISSION_LUMBERMILL_GET_6_BLANKETS";
const CHAIN: [&str; 5] = [
    "MISSION_GET_DRIVEBELTS",
    "MISSION_LUMBERMILL_GET_1000_NAILS",
    NAILS,
    BLANKETS,
    "MISSION_LUMBERMILL_SET_TRADE_ROUTE",
];
const ROOF: &str = "lumbermill_1_1_roof";

impl CommunityCatalog {
    pub fn with_lumbermill_worksites(
        mut self,
        selected: Option<&str>,
        data: &Catalog,
        maps: &MapLibrary,
    ) -> Result<Self> {
        let Some(first) = CHAIN[..4].iter().position(|&id| Some(id) == selected) else {
            return Ok(self);
        };
        let rules = Arc::make_mut(&mut self.0);
        for (i, &id) in CHAIN[..4].iter().enumerate().skip(first) {
            let job = rules.missions.get_mut(id).context("missing mill mission")?;
            ensure!(
                job.followup.as_deref() == Some(CHAIN[i + 1]) && job.site.maps.is_empty(),
                "invalid mill supply chain"
            );
            if i == first {
                job.site.maps.push("Occupied Lumbermill".into());
            }
            if !matches!(id, NAILS | BLANKETS) {
                continue;
            }
            job.enable_chain_route();
            let expected: &[(&str, &str, i8)] = if id == NAILS {
                ensure!(
                    matches!(&job.goal,Goal::Item{item,count:6800} if item=="nail"),
                    "invalid mill nail order"
                );
                &[
                    ("lumbermill_0_0_ocu", "occupied_lum_wall_0_0", 0),
                    ("lumbermill_0_1_ocu", "occupied_lum_wall_0_1", 0),
                    ("lumbermill_1_0_ocu", "occupied_lum_wall_1_0", 0),
                    ("lumbermill_1_1_ocu", "occupied_lum_wall_1_1", 0),
                ]
            } else {
                ensure!(
                    matches!(&job.goal,Goal::ItemGroup{group,count:6,choices} if group=="blankets" && choices.iter().any(|item|data.item_kind(item).is_some())),
                    "invalid mill blanket order"
                );
                &[
                    ("lumbermill_1_1_ocu", "occupied_lum_hotel_1_1", 0),
                    (ROOF, "occupied_lum_hotel_roof_1_1", 1),
                ]
            };
            let update = job.site.mill_update.take().context("missing mill update")?;
            let records = update
                .as_array()
                .filter(|a| a.len() == expected.len())
                .context("incomplete mill update")?;
            for (row, &(map, chunk, z)) in records.iter().zip(expected) {
                ensure!(
                    row == &json!({"om_terrain":map,"place_nested":[{"chunks":[chunk],"x":0,"y":0}]}),
                    "invalid mill placement"
                );
                job.site.worksites.push(Worksite {
                    map: map.into(),
                    region: Building::REGION,
                    z,
                    order: i as u16,
                    tiles: site_tiles::read_chunk(maps.mission_chunk(chunk)?, data)?,
                });
            }
            job.site.report = Some(update);
        }
        Ok(self)
    }
}

impl World<'_> {
    fn hotel_roof(&self) -> Option<&Worksite> {
        if !self.npcs().any(|n| n.completed.contains(BLANKETS)) {
            return None;
        }
        self.mission_definition(BLANKETS)?
            .site
            .worksites
            .iter()
            .find(|s| s.map == ROOF && s.z == 1)
    }

    /// The first landing is checked before resident population. Paint the
    /// original earned roof so entering an unvisited floor sees solid ground.
    pub(crate) fn prepare_mill_roof(&self, floor: &mut Self) -> Result<()> {
        let plan = self.hotel_roof().context("missing mill roof work")?;
        let section = site_tiles::section(&floor.map, ROOF).context("missing mill roof")?;
        for tile in &plan.tiles {
            tile.apply(&mut floor.map, &section, None)?;
        }
        Ok(())
    }

    pub(crate) fn mill_roof_at(&self, map: &Map<'_>, p: Point) -> bool {
        let Some(plan) = self.hotel_roof() else {
            return false;
        };
        let Some(section) = site_tiles::section(map, ROOF) else {
            return false;
        };
        plan.tiles
            .iter()
            .any(|tile| tile.position(&section).ok() == Some(p))
    }
}
