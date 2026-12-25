//! Walking the floors that the seed plans below the frontier: from section to
//! section, and up into a region that nobody has walked through.

use std::collections::BTreeSet;

use anyhow::{ensure, Context, Result};
use crt_core::{
    overmap::{LevelCoord, RegionCoord, Tunnel},
    Direction, Outcome, Point, World, MOVES_PER_TURN,
};

use super::{Campaign, Mission, SIDES};
use crate::mission::Phase;

impl Campaign<'_> {
    /// The planned floor at `coord`. A chosen building keeps its own floors.
    pub(super) fn tunnel(&self, coord: LevelCoord) -> Option<Tunnel> {
        if self.imported || self.building_at(coord.region).is_some() {
            return None;
        }
        self.plan.tunnel(coord)
    }

    /// The regions that the survivor has walked through below ground.
    pub(crate) fn tunneled(&self, world: &World<'_>) -> BTreeSet<RegionCoord> {
        world
            .visited_zones()
            .filter_map(LevelCoord::from_zone_id)
            .filter(|&coord| self.tunnel(coord).is_some())
            .map(|coord| coord.region)
            .collect()
    }
}

impl Mission<'_> {
    /// The square where the passage of a planned floor leads on.
    pub(super) fn tunnel_exit(&self, dir: Direction) -> Option<Point> {
        let campaign = self.campaign.as_ref()?;
        let at = self.world.level_coord()?;
        campaign.tunnel(at)?;
        let next = LevelCoord {
            region: at.region.neighbor(dir)?,
            ..at
        };
        campaign.tunnel(next)?;
        let gate = campaign.plan.tunnel_gate(at, dir)?;
        self.world.map().standing_cost(gate).map(|_| gate)
    }

    pub(super) fn change_tunnel(&mut self, dir: Direction) -> Result<()> {
        let at = self.world.level_coord().context("not a campaign floor")?;
        let to = LevelCoord {
            region: at
                .region
                .neighbor(dir)
                .context("invalid region direction")?,
            ..at
        };
        let campaign = self.campaign.as_ref().context("not a campaign")?;
        let side = SIDES
            .iter()
            .position(|&d| d == dir)
            .context("invalid region direction")?;
        let arrival = campaign
            .plan
            .tunnel_gate(to, SIDES[(side + 2) % 4])
            .context("missing return passage")?;
        let id = to.zone_id();
        let fresh = if self.world.zone_map(&id).is_none() {
            ensure!(
                self.world.visited_zones().count() < crt_core::WorldSnapshot::MAX_ZONES,
                "visited region limit reached"
            );
            let data = self.world.map().catalog();
            Some(campaign.plan.generate_level(data, campaign.maps, to)?.world)
        } else {
            None
        };
        let before = self.world.elapsed_moves();
        let cost = if self.world.is_riding() {
            self.world.ride_across_boundary(&id, fresh, arrival)?
        } else {
            let cost = self.world.elapsed_cost(MOVES_PER_TURN);
            self.world.enter_zone_at(&id, fresh, arrival)?;
            cost
        };
        self.populate_residents()?;
        self.clear_work_reports();
        self.world.advance_travel(cost)?;
        self.last = Some((Outcome::Moved, self.world.elapsed_moves() - before));
        if self.world.hp() == 0 {
            self.phase = Phase::Dead;
        }
        Ok(())
    }

    /// Record the region above if the survivor has climbed into a new one.
    pub(super) fn name_surface(&mut self) -> Result<()> {
        let coord = self.region_coord();
        let above = self.world.elevation() == 0;
        let data = self.world.map().catalog();
        let campaign = self.campaign.as_mut().context("not a campaign")?;
        if above && !campaign.names.contains_key(&coord) {
            let region = campaign.plan.generate(data, campaign.maps, coord)?;
            campaign.names.insert(coord, region.map_id);
        }
        Ok(())
    }
}
