//! BN `action_emerg_ref_center`: a terminal gives the way to the refugee
//! center, once. No resident gives this mission, and a scenario may have given
//! it already. The client places the center and offers its region.

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use super::{objectives::reached, State};
use crate::{
    overmap::{OterMatch, RegionCoord, TerrainTarget},
    world::{gates, World},
};

/// BN mission of the emergency terminals.
pub const REFUGEE_MISSION: &str = "MISSION_REACH_REFUGEE_CENTER";
/// The overmap terrain that completes it.
const CENTER: &str = "refctr_S3e";
/// Regions east of the valley that a center can take.
const REGIONS: i32 = 32;
/// BN `reveal_refugee_center`.
const REVEAL: u32 = 3;

/// The mission as the terminal gave it.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Refuge {
    /// The region `(region, 0)` of the center.
    pub region: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<u64>,
}

impl State {
    pub(in crate::world) fn refuge(&self) -> Option<&Refuge> {
        self.refuge.as_ref()
    }
}

impl World<'_> {
    pub fn refuge_mission(&self) -> Option<&Refuge> {
        self.community.as_ref()?.state.refuge.as_ref()
    }

    /// The region of the refugee center, from the terminal or the scenario.
    pub fn refugee_center_region(&self) -> Option<i32> {
        let scenario = self.scenario_mission();
        match self.refuge_mission() {
            Some(refuge) => Some(refuge.region),
            None => scenario.filter(|q| q.id == REFUGEE_MISSION).map(|_| 1),
        }
    }

    /// Whether the data of this game has the mission. An imported BN world
    /// has no place for a new region.
    pub(in crate::world) fn knows_refuge(&self) -> bool {
        self.map.native.is_none()
            && self
                .mission_definition(REFUGEE_MISSION)
                .is_some_and(super::MissionDefinition::scenario_goal)
    }

    /// Where the client can place a center, for the next command. It is not
    /// saved: the mission records it when the terminal gives it.
    pub fn offer_refuge(&mut self, region: i32) {
        if let Some(community) = &mut self.community {
            community.offered_refuge = Some(region);
        }
    }

    /// Give the mission unless it was given before. Returns the distance in
    /// regions and the direction to the center.
    pub(in crate::world) fn call_refugee_center(&mut self) -> Result<(i32, i32)> {
        ensure!(self.in_wave(gates::W_CONSOLE_ACTIONS), "not in this game");
        let region = match self.refugee_center_region() {
            Some(region) => region,
            None => {
                let community = self.community.as_mut().expect("known mission");
                let region = community.offered_refuge.take();
                let region = region.filter(|region| (1..=REGIONS).contains(region));
                let region = region.ok_or_else(|| anyhow::anyhow!("no site for the center"))?;
                community.state.refuge = Some(Refuge {
                    region,
                    completed_at: None,
                });
                let targets = [TerrainTarget {
                    name: "refctr".to_owned(),
                    matching: OterMatch::Contains,
                }];
                self.reveal_terrain([region, 0], REVEAL, &targets);
                region
            }
        };
        let [x, y] = self.atlas_position();
        // Map coordinates count +y southward, so the north offset is +y.
        Ok((region - x, y))
    }

    pub(super) fn check_refuge(&mut self) {
        let waiting = self
            .refuge_mission()
            .is_some_and(|q| q.completed_at.is_none());
        if !waiting || !reached(&self.map, self.player, CENTER) {
            return;
        }
        let now = self.elapsed_moves;
        if let Some(c) = &mut self.community {
            if let Some(refuge) = &mut c.state.refuge {
                refuge.completed_at = Some(now);
            }
        }
    }

    pub(super) fn validate_refuge(&self, saved: &State) -> Result<()> {
        let Some(refuge) = &saved.refuge else {
            return Ok(());
        };
        ensure!(
            self.in_wave(gates::W_CONSOLE_ACTIONS)
                && self.knows_refuge()
                && (1..=REGIONS).contains(&refuge.region)
                && refuge
                    .completed_at
                    .map_or(true, |t| t > 0 && t <= self.elapsed_moves)
                && saved
                    .scenario
                    .as_ref()
                    .map_or(true, |q| q.id != REFUGEE_MISSION),
            "invalid refugee center mission"
        );
        // A completion needs a visit of the region that the mission names.
        ensure!(
            refuge.completed_at.is_none()
                || self
                    .zone_map(&RegionCoord::new(refuge.region, 0).zone_id())
                    .is_some(),
            "missing visit of the refugee center"
        );
        Ok(())
    }
}
