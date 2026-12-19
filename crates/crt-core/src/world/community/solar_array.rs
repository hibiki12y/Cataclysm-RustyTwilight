//! Only a successful panel delivery installs the refugee center array.
//! The same garage and both original locked stairwells serve every start.
use super::{site_tiles::Tile, worksites::Worksite, CommunityCatalog, Goal, MissionDefinition};
use crate::{overmap::RegionCoord, Catalog, Point};
use anyhow::{ensure, Context, Result};
use serde_json::json;
use std::sync::Arc;

pub(super) const JOB: &str = "MISSION_FREE_MERCHANTS_EVAC_4";
const MERCHANT: [&str; 5] = [
    "MISSION_FREE_MERCHANTS_EVAC_1",
    "MISSION_FREE_MERCHANTS_EVAC_2",
    "MISSION_FREE_MERCHANTS_EVAC_3",
    JOB,
    "MISSION_FREE_MERCHANTS_EVAC_5",
];
const UNIT: &str = "f_solar_unit";

impl CommunityCatalog {
    pub fn with_solar_array(mut self, selected: Option<&str>, data: &Catalog) -> Result<Self> {
        let Some(first) = MERCHANT[..4].iter().position(|&id| Some(id) == selected) else {
            return Ok(self);
        };
        let rules = Arc::make_mut(&mut self.0);
        for pair in MERCHANT[first..].windows(2) {
            ensure!(
                rules
                    .missions
                    .get(pair[0])
                    .and_then(|q| q.followup.as_deref())
                    == Some(pair[1]),
                "invalid merchant order"
            );
        }
        let task = rules
            .missions
            .get_mut(JOB)
            .context("missing panel delivery")?;
        ensure!(
            matches!(&task.goal,Goal::Item{item,count:10} if item=="solar_panel")
                && task
                    .rewards
                    .iter()
                    .any(|g| g.item == "FMCNote" && g.count == 100)
                && data.item_kind("solar_panel").is_some()
                && data.furniture(UNIT).is_some(),
            "invalid solar delivery"
        );
        let update = task
            .site
            .solar_update
            .take()
            .context("missing roof update")?;
        let rows = update
            .as_array()
            .filter(|v| v.len() == 4)
            .context("wrong number of panel rows")?;
        let region = RegionCoord::new(4 - i32::try_from(first)?, 0);
        for (row, (sector, x, y, x2, y2)) in rows.iter().zip([
            (8, 11, 12, 12, 12),
            (12, 21, 12, 21, 14),
            (14, 1, 12, 1, 14),
            (18, 11, 3, 12, 3),
        ]) {
            let map = format!("evac_center_{sector}_z1");
            ensure!(
                row == &json!({"om_terrain":map,"set":[{"line":"furniture","id":UNIT,
               "x":x,"y":y,"x2":x2,"y2":y2}]}),
                "invalid panel row"
            );
            // BN includes both endpoints. These four rows are axis aligned.
            let start = Point { x, y };
            let end = Point { x: x2, y: y2 };
            let tiles = std::iter::once(start)
                .chain(start.line_to(end))
                .map(|at| Tile {
                    at,
                    terrain: None,
                    furniture: Some(UNIT.into()),
                })
                .collect();
            task.site.worksites.push(Worksite {
                map,
                region,
                z: 1,
                order: 4,
                tiles,
            });
        }
        task.site.report = Some(update);
        task.enable_chain_route();
        Ok(self)
    }

    pub(crate) fn solar_region(&self) -> Option<RegionCoord> {
        self.missions().get(JOB)?.solar_destination()
    }
}

impl MissionDefinition {
    pub(crate) fn solar_destination(&self) -> Option<RegionCoord> {
        (self.id == JOB)
            .then(|| self.site.worksites.first().map(|s| s.region))
            .flatten()
    }
}
