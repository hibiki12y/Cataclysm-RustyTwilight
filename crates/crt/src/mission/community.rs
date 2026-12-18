//! The valley shelter is part of the hand-built starting region. Other
//! residents come from BN's mapgen definitions for the actual visited floor.

use anyhow::{Context, Result};
use crt_core::{
    overmap::{Building, Site, Vertical},
    Catalog, Direction, Point,
};

use super::Mission;

impl Mission<'_> {
    pub(super) fn start_community(&mut self, data: &Catalog) -> Result<()> {
        let rules = data.community_catalog()?;
        self.world.enable_community(rules)?;
        let home = self
            .valley
            .as_ref()
            .and_then(|v| v.region.landmark(Site::Shelter))
            .context("missing shelter")?;
        let resident = "NPC_evac_shelter_survivor";
        if rules.templates().contains_key(resident) {
            let world = &mut self.world;
            let square = [
                // Leave the southwest work area and southeast bench free.
                Direction::East,
                Direction::NorthEast,
                Direction::SouthWest,
                Direction::SouthEast,
                Direction::West,
                Direction::South,
                Direction::NorthWest,
                Direction::North,
            ]
            .into_iter()
            .filter_map(|dir| home.neighbor(dir))
            .find(|&at| {
                at != world.player()
                    && world.map().standing_cost(at).is_some()
                    && world
                        .map()
                        .at(at)
                        .is_some_and(|c| !Vertical::Down.available(c) && !Vertical::Up.available(c))
                    && !world.monsters().iter().any(|m| m.position == at)
            })
            .context("no free shelter resident tile")?;
            world.spawn_npc(resident, square)?;
            // The valley uses a hand-built river palette and has no BN
            // harvest groups. Put the physical quest supplies on its shore.
            if data.item_kind("cattail_stalk").is_some() {
                let map = world.map();
                let bank = (1..map.height() - 1)
                    .flat_map(|y| (1..map.width() - 1).map(move |x| Point { x, y }))
                    .filter(|&p| {
                        map.at(p).is_some_and(|c| c.terrain.id == "t_water_sh")
                            && map.standing_cost(p).is_some()
                    })
                    .min_by_key(|p| (p.x.abs_diff(home.x) + p.y.abs_diff(home.y), p.y, p.x));
                if let Some(at) = bank {
                    world.place_item_by_id(at, "cattail_stalk", 20)?;
                }
            }
        }
        self.populate_residents()?;
        if self.world.vehicles_enabled() {
            let region = &self.valley.as_ref().context("missing valley")?.region;
            let bike = region
                .shelter_parking()
                .context("missing shelter parking")?;
            let dir = if bike.x > home.x {
                Direction::East
            } else {
                Direction::West
            };
            // An occupied curb must not prevent a scenario from starting.
            // Keep a tool at the saddle, within reach from either side.
            if self
                .world
                .spawn_vehicle("bicycle_electric", bike, dir, 60)
                .is_ok()
                && data.item_kind("screwdriver").is_some()
            {
                self.world.place_single_by_id(bike, "screwdriver")?;
            }
            self.park_roadside_vehicle();
            self.world.finish_start_observation()?;
        }
        Ok(())
    }

    /// Prefer the east road, leaving room to walk through the gate.
    /// If a generated obstacle occupies a mount, try the next lane or road.
    fn park_roadside_vehicle(&mut self) {
        for (dir, inward) in [
            (Direction::East, Direction::West),
            (Direction::West, Direction::East),
            (Direction::South, Direction::North),
            (Direction::North, Direction::South),
        ] {
            let Some(mut p) = self.region_exit(dir) else {
                continue;
            };
            for distance in 1..=11 {
                let Some(next) = p.neighbor(inward) else {
                    break;
                };
                p = next;
                if distance < 5 {
                    continue;
                }
                if self.world.spawn_vehicle("car", p, dir, 60).is_ok() {
                    return;
                }
            }
        }
    }

    pub(super) fn populate_residents(&mut self) -> Result<()> {
        if !self.world.community_enabled() {
            return Ok(());
        }
        let campaign = self
            .campaign
            .as_ref()
            .context("community outside a campaign")?;
        let sections = campaign
            .building
            .as_deref()
            .filter(|_| self.region_coord() == Building::REGION)
            .and_then(|building| building.sections(self.world.elevation()));
        let seed = self.seed().context("missing campaign seed")?;
        self.world.populate_residents(sections, seed)?;
        if self.world.vehicles_enabled() {
            self.world.populate_vehicle_sections(sections, seed)?;
        }
        Ok(())
    }
}
