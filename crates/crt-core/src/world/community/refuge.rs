//! BN `action_emerg_ref_center`: a terminal gives the way to the refugee
//! center, once. No resident gives this mission, and a scenario may have given
//! it already. Scenario games use the actual center in their overmap.

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{objectives::reached, QuestEvidence, State};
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
    /// Legacy campaign region `(region, 0)`. A generated scenario uses `target`.
    pub region: i32,
    /// Signed absolute overmap tile of a scenario's terminal destination.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<[i32; 3]>,
    /// Retain the exact visited square, even after the survivor leaves it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    evidence: Option<QuestEvidence>,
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

    /// The legacy campaign region, from the terminal or the scenario.
    pub fn refugee_center_region(&self) -> Option<i32> {
        if self.scenario_origin().is_some() {
            return None;
        }
        let scenario = self.scenario_mission();
        match self.refuge_mission() {
            Some(refuge) => Some(refuge.region),
            None => scenario.filter(|q| q.id == REFUGEE_MISSION).map(|_| 1),
        }
    }

    /// Whether the data of this game has the mission. An imported BN world
    /// has no place for a new region.
    pub(in crate::world) fn knows_refuge(&self) -> bool {
        (self.map.native.is_none() || self.scenario_origin().is_some())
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

    /// The terminal consults both active and completed assignments. A later
    /// call gives fresh directions but cannot grant another mission.
    fn scenario_refuge(&mut self) -> Result<Option<[i32; 3]>> {
        if let Some(at) = self.refuge_mission().and_then(|q| q.target) {
            return Ok(Some(at));
        }
        if self.opening_missions().any(|q| q.id == REFUGEE_MISSION) {
            return Ok(self.scenario_destination(REFUGEE_MISSION));
        }
        let Some(target) = self.plan_scenario_refuge()? else {
            return Ok(None);
        };
        let community = self.community.as_mut().context("missing community")?;
        community.state.refuge = Some(Refuge {
            region: 0,
            target: Some(target),
            evidence: None,
            completed_at: None,
        });
        Ok(Some(target))
    }

    /// Give the mission unless it was given before. Offsets are in absolute
    /// OMTs for scenarios and campaign regions for legacy games.
    pub(in crate::world) fn call_refugee_center(&mut self) -> Result<Option<(i32, i32)>> {
        ensure!(self.in_wave(gates::W_CONSOLE_ACTIONS), "not in this game");
        if self.scenario_origin().is_some() {
            let [x, y] = self.atlas_position();
            return Ok(self.scenario_refuge()?.map(|[tx, ty, _]| (tx - x, y - ty)));
        }
        let region = match self.refugee_center_region() {
            Some(region) => region,
            None => {
                let community = self.community.as_mut().expect("known mission");
                let region = community.offered_refuge.take();
                let region = region.filter(|region| (1..=REGIONS).contains(region));
                let region = region.ok_or_else(|| anyhow::anyhow!("no site for the center"))?;
                community.state.refuge = Some(Refuge {
                    region,
                    target: None,
                    evidence: None,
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
        Ok(Some((region - x, y)))
    }

    pub(super) fn check_refuge(&mut self) {
        let Some(mission) = self.refuge_mission().filter(|q| q.completed_at.is_none()) else {
            return;
        };
        // BN MGOAL_GO_TO_TYPE accepts any matching entrance. Seeing one on
        // a neighboring tile of the same loaded map does not count.
        if self.elapsed_moves == 0 || !reached(&self.map, self.player, CENTER) {
            return;
        }
        let visit = mission.target.map(|_| QuestEvidence::Visit {
            zone: self.active_zone().into(),
            position: self.player,
        });
        if let Some(refuge) = self
            .community
            .as_mut()
            .and_then(|c| c.state.refuge.as_mut())
        {
            refuge.completed_at = Some(self.elapsed_moves);
            refuge.evidence = visit;
        }
    }

    pub(super) fn validate_refuge(&self, saved: &State) -> Result<()> {
        let Some(refuge) = &saved.refuge else {
            return Ok(());
        };
        ensure!(
            self.in_wave(gates::W_CONSOLE_ACTIONS)
                && self.knows_refuge()
                && refuge
                    .completed_at
                    .map_or(true, |t| t > 0 && t <= self.elapsed_moves)
                && !saved
                    .scenario
                    .iter()
                    .chain(&saved.profession)
                    .any(|q| q.id == REFUGEE_MISSION),
            "invalid refugee center mission"
        );
        if let Some(target) = refuge.target {
            ensure!(
                refuge.region == 0
                    && self.scenario_origin().is_some()
                    && self.scenario_destination(REFUGEE_MISSION) == Some(target),
                "invalid refugee center target"
            );
            match (&refuge.evidence, refuge.completed_at) {
                (None, None) => ensure!(
                    self.elapsed_moves == 0 || !reached(&self.map, self.player, CENTER),
                    "missing refugee center visit"
                ),
                (Some(QuestEvidence::Visit { zone, position }), Some(_)) => ensure!(
                    self.zone_map(zone)
                        .is_some_and(|map| reached(map, *position, CENTER)),
                    "invalid refugee center visit"
                ),
                _ => anyhow::bail!("invalid refugee center progress"),
            }
            return Ok(());
        }
        ensure!(
            self.scenario_origin().is_none()
                && refuge.evidence.is_none()
                && (1..=REGIONS).contains(&refuge.region),
            "invalid refugee center region"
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::checkout::checkout, character::StartLocation, overmap::ScenarioStart, Action,
        Calendar, Survivor, Wave, WorldSnapshot,
    };
    use serde_json::json;

    fn entrance() -> World<'static> {
        let (data, maps) = checkout();
        let location = StartLocation {
            flags: ["ALLOW_OUTSIDE".into()].into(),
            absolute_place_location: Default::default(),
            targets: vec![TerrainTarget {
                name: CENTER.into(),
                matching: OterMatch::Type,
            }],
        };
        let (mut world, _) = World::new_scenario(
            data,
            maps,
            ScenarioStart {
                location: &location,
                seed: 42,
                bordered: false,
                map_extra: None,
                survivor: Survivor::new(data),
                wave: Wave::CURRENT,
            },
        )
        .unwrap();
        world.enable_settlement(Calendar::default()).unwrap();
        world
            .enable_community(data.community_catalog().unwrap())
            .unwrap();
        assert!(reached(world.map(), world.player(), CENTER));
        world
    }

    /// Start on the real entrance road to exercise the visit check after
    /// one turn. A reload must remember the completion, and a visit forged
    /// on a neighboring overmap tile must fail even on the same floor.
    #[test]
    fn scenario_refuge_preserves_the_visited_entrance() {
        let initial = entrance();
        let mut world = initial.clone();
        assert_eq!(world.call_refugee_center().unwrap(), Some((0, 0)));
        let target = world.scenario_origin().unwrap();
        assert!(world.scenario_mission_at(target));
        world.apply(Action::Wait);
        let done = world.refuge_mission().unwrap().clone();
        assert_eq!(done.completed_at, Some(world.elapsed_moves()));
        assert!(!world.scenario_mission_at(target));
        let saved = world.snapshot().unwrap();
        let restore = |snapshot: &WorldSnapshot| -> Result<World<'static>> {
            let mut fresh = initial.clone();
            fresh.restore_snapshot(snapshot, |_| unreachable!())?;
            Ok(fresh)
        };
        let mut loaded = restore(&saved).unwrap();
        assert_eq!(loaded.call_refugee_center().unwrap(), Some((0, 0)));
        assert_eq!(loaded.refuge_mission(), Some(&done));
        let mut wrong = serde_json::to_value(saved).unwrap();
        wrong["community"]["refuge"]["evidence"]["visit"]["position"]["x"] = json!(0);
        let error = restore(&serde_json::from_value(wrong).unwrap())
            .err()
            .unwrap();
        assert!(
            format!("{error:#}").contains("invalid refugee center visit"),
            "{error:#}"
        );
    }

    /// BN looks up active and completed jobs. Contact the center on both
    /// sides of the opening mission's first visit and keep just one entry.
    #[test]
    fn scenario_refuge_reuses_an_opening_mission_before_and_after_completion() {
        let mut world = entrance();
        world.start_scenario_mission(REFUGEE_MISSION).unwrap();
        world.plan_opening_missions().unwrap();
        for completed in [false, true] {
            assert_eq!(world.call_refugee_center().unwrap(), Some((0, 0)));
            assert!(world.refuge_mission().is_none());
            assert_eq!(world.opening_missions().count(), 1);
            assert_eq!(
                world.scenario_mission().unwrap().completed_at.is_some(),
                completed
            );
            world.apply(Action::Wait);
        }
    }
}
