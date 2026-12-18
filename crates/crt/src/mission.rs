//! The original relay scenario. Keep the mission rules separate from BN map behavior.

use anyhow::{ensure, Context, Result};
use crt_core::{Action, Catalog, Cell, MapSpec, Outcome, Point, World, MOVES_PER_TURN};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Scenario {
    map: MapSpec,
    start: Point,
    battery: Point,
    relay: Point,
    turn_limit: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    FindBattery,
    ReachRelay,
    Transmitted,
    TimedOut,
}

impl Phase {
    pub fn finished(self) -> bool {
        matches!(self, Self::Transmitted | Self::TimedOut)
    }
}

#[derive(Clone)]
pub struct Mission<'a> {
    pub world: World<'a>,
    pub battery: Point,
    pub relay: Point,
    pub limit: u64,
    pub phase: Phase,
    pub last: Option<(Outcome, u64)>,
}

impl<'a> Mission<'a> {
    pub fn new(catalog: &'a Catalog) -> Result<Self> {
        let scenario: Scenario = serde_json::from_str(include_str!("../data/relay.json"))
            .context("reading the relay scenario")?;
        let map = scenario
            .map
            .build(catalog)
            .context("building the relay map")?;
        let Scenario {
            start,
            battery,
            relay,
            turn_limit,
            ..
        } = scenario;
        ensure!(turn_limit > 0, "empty time budget");
        ensure!(
            battery != relay && start != battery && start != relay,
            "overlapping objectives"
        );
        for (name, pos) in [("battery", battery), ("relay", relay)] {
            ensure!(
                map.at(pos).and_then(Cell::move_cost).is_some(),
                "{name} is on an invalid tile"
            );
        }
        Ok(Self {
            world: World::new(map, start)?,
            battery,
            relay,
            limit: u64::from(turn_limit) * u64::from(MOVES_PER_TURN),
            phase: Phase::FindBattery,
            last: None,
        })
    }

    pub fn remaining(&self) -> u64 {
        self.limit.saturating_sub(self.world.elapsed_moves())
    }

    pub fn apply(&mut self, action: Action) {
        if self.phase.finished() {
            return;
        }
        let before = self.world.elapsed_moves();
        let outcome = self.world.apply(action);
        let now = self.world.elapsed_moves();
        self.last = Some((outcome, now - before));
        let player = self.world.player();
        // A transmission that finishes on the last move still counts.
        if now <= self.limit && self.phase == Phase::ReachRelay && player == self.relay {
            self.phase = Phase::Transmitted;
        } else if now >= self.limit {
            self.phase = Phase::TimedOut;
        } else if player == self.battery {
            self.phase = Phase::ReachRelay;
        }
    }
}
