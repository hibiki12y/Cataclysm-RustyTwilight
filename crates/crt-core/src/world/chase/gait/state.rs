//! What a monster keeps between its steps: the flight after a bite, the lock
//! after a push, whether it is underground and the way it planned.

use serde::{Deserialize, Serialize};

use super::super::super::{actor_state::Slot, gates, Monster, World, MOVES_PER_TURN};
use crate::{Map, MonsterDefinition, Point};
use anyhow::{ensure, Result};
use serde_json::Value;

const SECOND: u64 = MOVES_PER_TURN as u64;
/// An imported flight is cut to an hour.
pub(in crate::world) const LONGEST_RUN: u64 = 3600;

/// The monster keeps away from its victim until this moment, which still counts.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Retreat {
    pub(in crate::world) until: u64,
}

/// It has pushed somebody and cannot push again until after this moment.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Shoved {
    pub(in crate::world) until: u64,
}

/// A push has charged it moves that it may still owe. BN sets no bound on
/// such a debt, and the pusher may be gone without a record before it is paid.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Pushed {}

/// A CAN_DIG monster is underground. The slot is absent above ground.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Buried {}

/// The way it planned, next square first, and whether it wants a new one.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Route {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(in crate::world) squares: Vec<Point>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(in crate::world) asked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::world) goal: Option<Point>,
}

impl Slot for Retreat {
    fn wave(&self) -> u16 {
        gates::COMBAT_MONSTER_GAIT
    }
    fn validate(&self, _: &World<'_>, _: &Map<'_>, _: &Monster<'_>, now: u64) -> Result<()> {
        ensure!(
            self.until <= now.saturating_add(SECOND * (LONGEST_RUN + 1)),
            "invalid monster retreat"
        );
        Ok(())
    }
    fn survives(&self, _: &MonsterDefinition) -> bool {
        true
    }
    fn travels(&self) -> bool {
        false
    }
    fn settled(&self, now: u64) -> bool {
        self.until < now
    }
}

impl Slot for Shoved {
    fn wave(&self) -> u16 {
        gates::COMBAT_MONSTER_GAIT
    }
    fn validate(&self, _: &World<'_>, _: &Map<'_>, _: &Monster<'_>, now: u64) -> Result<()> {
        ensure!(
            self.until <= now.saturating_add(2 * SECOND),
            "invalid monster push lock"
        );
        Ok(())
    }
    fn survives(&self, _: &MonsterDefinition) -> bool {
        true
    }
    fn travels(&self) -> bool {
        false
    }
    fn settled(&self, now: u64) -> bool {
        self.until < now
    }
}

impl Slot for Pushed {
    fn wave(&self) -> u16 {
        gates::COMBAT_MONSTER_GAIT
    }
    fn validate(&self, world: &World<'_>, _: &Map<'_>, _: &Monster<'_>, _: u64) -> Result<()> {
        ensure!(
            world.advanced_tactics_enabled() || world.in_wave(gates::COMBAT_DISPLACE_FRIENDS),
            "invalid monster push debt"
        );
        Ok(())
    }
    fn survives(&self, _: &MonsterDefinition) -> bool {
        true
    }
    fn travels(&self) -> bool {
        true
    }
    fn settled(&self, _: u64) -> bool {
        true
    }
}

/// BN keeps `underwater` through a transformation and onto another map. It
/// has no effect on a species that cannot dig.
impl Slot for Buried {
    fn wave(&self) -> u16 {
        gates::COMBAT_MONSTER_GAIT
    }
    fn validate(&self, _: &World<'_>, _: &Map<'_>, _: &Monster<'_>, _: u64) -> Result<()> {
        Ok(())
    }
    fn survives(&self, _: &MonsterDefinition) -> bool {
        true
    }
    fn travels(&self) -> bool {
        true
    }
    fn settled(&self, _: u64) -> bool {
        true
    }
}

impl Slot for Route {
    fn wave(&self) -> u16 {
        gates::COMBAT_MONSTER_GAIT
    }
    fn validate(&self, _: &World<'_>, map: &Map<'_>, _: &Monster<'_>, _: u64) -> Result<()> {
        ensure!(
            self.squares.len() <= usize::from(map.width()) * usize::from(map.height())
                && self
                    .squares
                    .iter()
                    .chain(&self.goal)
                    .all(|&p| map.at(p).is_some())
                && self.squares.windows(2).all(|w| w[0]
                    .x
                    .abs_diff(w[1].x)
                    .max(w[0].y.abs_diff(w[1].y))
                    == 1),
            "invalid monster route"
        );
        Ok(())
    }
    fn survives(&self, _: &MonsterDefinition) -> bool {
        true
    }
    fn travels(&self) -> bool {
        false
    }
    fn settled(&self, _: u64) -> bool {
        true
    }
}

impl Monster<'_> {
    /// Until when the monster keeps away after its attack.
    pub fn retreat_until(&self) -> Option<u64> {
        self.timers.state.retreat.as_ref().map(|r| r.until)
    }

    /// The flight is over once its last moment has passed, whether or not
    /// the monster could act.
    pub(in crate::world) fn expire_retreat(&mut self, now: u64) {
        if self.retreat_until().is_some_and(|until| until < now) {
            self.timers.state.retreat = None;
        }
        if self
            .timers
            .state
            .shoved
            .as_ref()
            .is_some_and(|s| s.until < now)
        {
            self.timers.state.shoved = None;
        }
        if self.move_debt_hundredths() == 0 {
            self.timers.state.pushed = None;
        }
    }

    /// Pay for a push, the pusher as well as its victim. A save has to know
    /// why the debt is there.
    pub(in crate::world) fn push_moves(&mut self, moves: u32) {
        self.charge_moves(moves);
        if self.move_debt_hundredths() > 0 {
            self.timers.state.pushed = Some(Box::new(Pushed {}));
        }
    }
}

/// What a BN save says about the movement of one monster. Only imports that
/// were read with these rules have it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct ImportedGait {
    /// Turns left of the `run` effect, if it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    run: Option<u16>,
    /// Turns left of the `pushed` effect.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pushed: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    underwater: bool,
}

impl ImportedGait {
    /// Read the effects `run` and `pushed` of a saved monster. BN keeps a row
    /// through its last turn of 0, so a present row counts. `warn` hears of a
    /// shortened flight.
    pub(in crate::world) fn read(
        effects: &Value,
        underwater: bool,
        mut warn: impl FnMut(&str),
    ) -> Self {
        let turns = |id: &str| {
            effects[id].as_object().and_then(|rows| {
                rows.values()
                    .filter(|row| !row["permanent"].as_bool().unwrap_or(false))
                    .filter_map(|row| row["duration"].as_i64())
                    .filter(|&d| d >= 0)
                    .max()
            })
        };
        let run = turns("run").map(|d| {
            if d as u64 > LONGEST_RUN {
                warn("Long monster flights were limited to an hour.");
            }
            (d as u64).min(LONGEST_RUN) as u16
        });
        Self {
            run,
            pushed: turns("pushed").is_some_and(|d| d > 0),
            underwater,
        }
    }

    /// Give a monster that the save clock finds at 0 its state.
    pub(in crate::world) fn apply(&self, actor: &mut Monster<'_>, can_dig: bool) {
        let state = &mut actor.timers.state;
        state.retreat = self.run.map(|turns| {
            Box::new(Retreat {
                until: (u64::from(turns) + 1) * SECOND,
            })
        });
        state.shoved = self.pushed.then(|| Box::new(Shoved { until: SECOND }));
        state.buried = (self.underwater && can_dig).then(|| Box::new(Buried {}));
    }
}
