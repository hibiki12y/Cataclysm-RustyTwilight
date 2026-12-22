//! Persistent work ordered by the source missions. Completed jobs are the
//! only journal: never create an unexplored region just to apply an edit.
use super::{site_tiles, MissionDefinition, State, World};
use crate::overmap::{LevelCoord, RegionCoord};
use anyhow::{ensure, Context, Result};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Clone, Debug, Serialize)]
pub(super) struct Worksite {
    pub map: String,
    pub region: RegionCoord,
    pub z: i8,
    pub order: u16,
    pub tiles: Vec<site_tiles::Tile>,
}

impl Worksite {
    fn zone(&self) -> String {
        LevelCoord {
            region: self.region,
            z: self.support_level(),
        }
        .zone_id()
    }
}

impl World<'_> {
    fn completed_worksites(&self, state: &State) -> Vec<&Worksite> {
        let jobs = state
            .npcs
            .iter()
            .flat_map(|n| &n.completed)
            .collect::<BTreeSet<_>>();
        let mut sites: Vec<_> = jobs
            .into_iter()
            .filter_map(|id| self.mission_definition(id))
            .flat_map(|job| &job.site.worksites)
            .collect();
        // Stable sorting preserves mission ID and source order within a stage.
        sites.sort_by_key(|site| site.order);
        sites
    }

    pub(super) fn install_worksites(&mut self, job: &MissionDefinition) -> Result<()> {
        for site in &job.site.worksites {
            self.install_worksite(site)?;
        }
        Ok(())
    }

    fn install_worksite(&mut self, site: &Worksite) -> Result<()> {
        let zone = site.zone();
        let Some(map) = self.zone_map(&zone) else {
            return Ok(());
        };
        let section =
            site_tiles::section(map, site.support_section()).context("wrong mission work site")?;
        let target = match self.zones.parked.get_mut(&zone) {
            Some(area) => &mut Arc::make_mut(area).map,
            None => &mut self.map,
        };
        site.paint(
            target,
            &section,
            self.settlement.as_mut().map(|s| (zone.as_str(), s)),
        )?;
        if site.support_level() != site.z {
            return Ok(());
        }
        // Several layers can edit the same square. Check its final state
        // before committing the surrounding report or first-visit transaction.
        let map = self.zone_map(&zone).expect("loaded work site");
        let parked = self.zones.parked.get(&zone);
        let (player, monsters) = parked.map_or((self.player, self.monsters()), |z| {
            (z.player, z.monsters.as_slice())
        });
        for tile in &site.tiles {
            let at = tile.position(&section)?;
            ensure!(
                self.vehicle_in_zone(&zone, at).is_none()
                    && (map.standing_cost(at).is_some()
                        || (player != at
                            && self.npc_in_zone(&zone, at).is_none()
                            && !monsters.iter().any(|m| m.position == at))),
                "occupied mission work site"
            );
        }
        Ok(())
    }

    pub(super) fn populate_worksites(&mut self) -> Result<()> {
        let state = &self.community.as_ref().context("community disabled")?.state;
        let sites: Vec<_> = self
            .completed_worksites(state)
            .into_iter()
            .filter(|site| site.zone() == self.active_zone())
            .cloned()
            .collect();
        for site in &sites {
            self.install_worksite(site)?;
        }
        self.claim_land();
        Ok(())
    }

    /// The survivor has already looked at this floor when a mission changes
    /// it. Look again, because new walls and furniture can block the view.
    /// Earlier campaigns did so only after a reload.
    pub(super) fn see_new_works(&mut self) {
        if self.in_wave(1) {
            self.refresh_senses();
        }
    }

    pub(in crate::world) fn restore_worksites(
        &self,
        state: Option<&State>,
        zones: &mut BTreeMap<&str, Self>,
    ) -> Result<()> {
        let Some(state) = state else {
            return Ok(());
        };
        for site in self.completed_worksites(state) {
            if let Some(floor) = zones.get_mut(site.zone().as_str()) {
                let section = site_tiles::section(&floor.map, site.support_section())
                    .context("wrong restored mission work site")?;
                site.paint(&mut floor.map, &section, None)?;
            }
        }
        for floor in zones.values_mut() {
            self.restore_land(state, &mut floor.map);
        }
        Ok(())
    }
}
