//! The fixed relay and seeded valley share the same two-stage mission rules.

use anyhow::{ensure, Context, Result};
use crt_core::overmap::{Overmap, Site};
use crt_core::{Action, Catalog, Cell, Direction, MapSpec, Outcome, Point, World, MOVES_PER_TURN};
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
pub struct Valley {
    pub region: Overmap,
    pub solution: Vec<Direction>,
}

#[derive(Clone)]
pub struct Mission<'a> {
    pub world: World<'a>,
    pub valley: Option<Valley>,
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
            valley: None,
            battery,
            relay,
            limit: u64::from(turn_limit) * u64::from(MOVES_PER_TURN),
            phase: Phase::FindBattery,
            last: None,
        })
    }

    /// Test the actual actions on a copy. The second leg uses any doors opened on the first.
    pub fn generate(catalog: &'a Catalog, seed: u64) -> Result<Self> {
        let region = Overmap::new(seed);
        let start = region.landmark(Site::Shelter).context("no shelter")?;
        let battery = region.landmark(Site::Depot).context("no depot")?;
        let relay = region.landmark(Site::Tower).context("no tower")?;
        let world = World::new(region.generate(catalog)?, start)?;
        let mut trial = world.clone();
        let mut solution = Vec::new();
        for target in [battery, relay] {
            let route = trial
                .map()
                .route(trial.player(), target, trial.distance)
                .with_context(|| format!("seed {seed} has no route to {target:?}"))?;
            let before = trial.elapsed_moves();
            for &step in &route.steps {
                let action = trial.apply(Action::Step(step));
                ensure!(action != Outcome::Blocked, "blocked route on seed {seed}");
            }
            ensure!(
                trial.player() == target && trial.elapsed_moves() - before == route.moves,
                "route mismatch on seed {seed}"
            );
            solution.extend(route.steps);
        }
        // Allow 40% for navigation and round up to a whole game second.
        let rate = u64::from(MOVES_PER_TURN);
        let limit = (trial.elapsed_moves() * 7).div_ceil(5 * rate) * rate;
        Ok(Self {
            world,
            battery,
            relay,
            limit,
            valley: Some(Valley { region, solution }),
            phase: Phase::FindBattery,
            last: None,
        })
    }

    pub fn target(&self) -> Option<Point> {
        match self.phase {
            Phase::FindBattery => Some(self.battery),
            Phase::ReachRelay => Some(self.relay),
            Phase::Transmitted | Phase::TimedOut => None,
        }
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
