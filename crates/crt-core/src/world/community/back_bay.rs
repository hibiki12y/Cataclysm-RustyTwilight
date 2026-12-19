//! The Free Merchants reopen the back bay when the survivor reports the hunt.
//! Its two locked doors change the base map, before ordinary door deltas.
use super::{CommunityCatalog, Goal, MissionDefinition, State, World};
use crate::{world::settlement::Settlement, Catalog, Map, Point};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use std::{collections::BTreeMap, sync::Arc};

pub(super) const JOB: &str = "MISSION_FREE_MERCHANTS_EVAC_1";
const BAY: &str = "evac_center_9";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Update {
    om_terrain: String,
    set: [Square; 1],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Square {
    square: String,
    id: String,
    x: u16,
    y: u16,
    x2: u16,
    y2: u16,
}

impl CommunityCatalog {
    /// Enable the original end update only for the selected hunt. This must
    /// precede route preparation so the coordinates enter its fingerprint.
    pub fn with_back_bay(mut self, selected: Option<&str>, data: &Catalog) -> Result<Self> {
        if selected == Some(JOB) {
            let job = Arc::make_mut(&mut self.0)
                .missions
                .get_mut(JOB)
                .context("missing back bay assignment")?;
            job.site.report = job.site.bay_update.take();
            let edit = square(job)?;
            ensure!(
                matches!(&job.goal, Goal::Assignment(task) if task.map == BAY)
                    && edit.square == "terrain"
                    && edit.id == "t_floor"
                    && data.terrain(&edit.id).is_some()
                    && edit.x <= edit.x2
                    && edit.x2 < 24
                    && edit.y <= edit.y2
                    && edit.y2 < 24,
                "invalid back bay entrance"
            );
        }
        Ok(self)
    }
}

fn square(job: &MissionDefinition) -> Result<Square> {
    let update = job
        .site
        .report
        .as_ref()
        .context("missing back bay update")?;
    let Update {
        om_terrain,
        set: [edit],
    } = Update::deserialize(update)?;
    ensure!(om_terrain == BAY, "wrong back bay sector");
    Ok(edit)
}

fn bay(map: &Map<'_>) -> bool {
    map.assignment.as_ref().is_some_and(|site| site.id == JOB)
}

impl Square {
    fn apply(&self, map: &mut Map<'_>, mut work: Option<(&str, &mut Settlement)>) -> Result<()> {
        let section = map
            .section
            .clone()
            .filter(|s| s.map == BAY)
            .context("wrong back bay footprint")?;
        let terrain = map
            .catalog()
            .terrain(&self.id)
            .context("unknown back bay floor")?;
        for y in self.y..=self.y2 {
            for x in self.x..=self.x2 {
                let at = section
                    .translate(Point { x, y })
                    .context("invalid back bay position")?;
                let mut cell = map.at(at).context("missing back bay tile")?;
                cell.terrain = terrain;
                if let Some((zone, work)) = &mut work {
                    work.replace_base_terrain(zone, map, at, &self.id)?;
                }
                map.rebuild_tile(at, cell);
            }
        }
        Ok(())
    }
}

impl World<'_> {
    pub(super) fn open_back_bay(&mut self, job: &MissionDefinition) -> Result<()> {
        if job.id != JOB || job.site.report.is_none() {
            return Ok(());
        }
        let edit = square(job)?;
        if bay(&self.map) {
            let zone = self.zones.active.as_deref().unwrap_or("valley");
            return edit.apply(&mut self.map, self.settlement.as_mut().map(|s| (zone, s)));
        }
        let (zone, floor) = self
            .zones
            .parked
            .iter_mut()
            .find(|(_, z)| bay(&z.map))
            .context("missing cleared back bay")?;
        edit.apply(
            &mut Arc::make_mut(floor).map,
            self.settlement.as_mut().map(|s| (zone.as_str(), s)),
        )
    }

    pub(in crate::world) fn restore_back_bay(
        &self,
        state: Option<&State>,
        zones: &mut BTreeMap<&str, Self>,
    ) -> Result<()> {
        let Some(job) = self
            .mission_definition(JOB)
            .filter(|task| task.site.report.is_some())
        else {
            return Ok(());
        };
        if state.is_some_and(|s| s.npcs.iter().any(|n| n.completed.contains(JOB))) {
            let floor = zones
                .values_mut()
                .find(|w| bay(&w.map))
                .context("missing cleared back bay")?;
            square(job)?.apply(&mut floor.map, None)?;
        }
        Ok(())
    }
}
