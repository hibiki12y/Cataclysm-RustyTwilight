//! The refugee center that a terminal can place on the campaign map. The rules
//! are in `world::community` of the core.
use std::sync::Arc;

use anyhow::{ensure, Context, Result};
use crt_core::{
    community::REFUGEE_MISSION,
    gates,
    overmap::{Building, RegionCoord},
};

use super::Mission;

/// The farthest region east of the valley that is tried.
const REGIONS: i32 = 32;

/// A center that the next command can give, and its map.
pub(crate) struct Site<'a> {
    region: RegionCoord,
    building: Arc<Building<'a>>,
}

impl<'a> Mission<'a> {
    fn refuge_building(&self) -> Result<Arc<Building<'a>>> {
        let data = self.world.map().catalog();
        let campaign = self.campaign.as_ref().context("missing campaign")?;
        let seed = self.seed().context("missing campaign seed")?;
        let rules = data.community_catalog()?.standard();
        let route = Building::mission_route(data, campaign.maps, &rules, REFUGEE_MISSION, seed)?;
        let area = route.into_iter().next().context("missing refugee center")?;
        Ok(Arc::new(area))
    }

    /// Place the center in the first free region east of the valley and tell
    /// the world, before the command. Nothing for a game that has one already
    /// or that cannot place one.
    pub(crate) fn offer_refuge(&mut self) -> Result<Option<Site<'a>>> {
        if !self.world.in_wave(gates::W_CONSOLE_ACTIONS)
            || self.scenario_world()
            || self.world.refugee_center_region().is_some()
            || self.campaign.as_ref().map_or(true, |c| c.imported)
        {
            return Ok(None);
        }
        let building = self.refuge_building()?;
        let campaign = self.campaign.as_mut().context("missing campaign")?;
        // An imported campaign places nothing, and the core then refuses.
        let Some(region) = (1..=REGIONS)
            .map(|x| RegionCoord::new(x, 0))
            .find(|&at| campaign.can_place(at, building.clone()))
        else {
            return Ok(None);
        };
        self.world.offer_refuge(region.x);
        Ok(Some(Site { region, building }))
    }

    /// Keep the offered map if the command gave the mission.
    pub(crate) fn keep_refuge(&mut self, site: Option<Site<'a>>) {
        let given = self.world.refuge_mission().map(|q| q.region);
        if let (Some(site), Some(campaign)) = (site, &mut self.campaign) {
            if given == Some(site.region.x) {
                campaign.field_route.insert(site.region, site.building);
            }
        }
    }

    /// The map of a saved mission, before the saved floors are restored.
    pub(crate) fn restore_refuge(&mut self, saved: &crt_core::WorldSnapshot) -> Result<()> {
        if let Some(target) = saved.refuge_target() {
            ensure!(
                self.scenario_world() && self.world.plan_scenario_refuge()? == Some(target),
                "changed refugee center destination"
            );
            return Ok(());
        }
        let Some(region) = saved.refuge_region() else {
            return Ok(());
        };
        ensure!(
            !self.scenario_world() && (1..=REGIONS).contains(&region),
            "invalid refugee center region"
        );
        let building = self.refuge_building()?;
        let campaign = self.campaign.as_mut().context("missing campaign")?;
        campaign
            .field_route
            .insert(RegionCoord::new(region, 0), building);
        Ok(())
    }
}
