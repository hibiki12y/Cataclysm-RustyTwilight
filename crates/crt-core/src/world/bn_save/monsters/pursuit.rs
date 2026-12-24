//! What a saved monster still wants and when it must go: the place it walks
//! to when it has no quarry, whom it drags, and how long a summon has left.
//!
//! BN keeps these in `monster::store` (`wander_pos_abs`, `wandf`,
//! `dragged_foe_id`, `summon_time_limit`). A state that is not there is not
//! written. The `stair_monsters` queue of `game::serialize` is placed by
//! [`Arrival`].

use super::RawMonster;
use crate::world::{actor_state::Slot, gates, Monster, World, MOVES_PER_TURN};
use crate::{Map, MonsterDefinition, Point};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const SECOND: u64 = MOVES_PER_TURN as u64;
/// BN raises `wandf` to the distance of a sound plus a few dozen turns.
const LONGEST_WANDER: u32 = 100_000;
/// A summon lasts at most ten years. An edited save may not ask for more.
const LONGEST_SUMMON: u32 = 315_360_000;

/// The place a monster without quarry walks to, for the turns that are left.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Wander {
    pub(in crate::world) at: Point,
    pub(in crate::world) left: u32,
}

/// A summon vanishes, with no body and no loot, when this moment has passed.
/// BN dies on the turn after the saved limit has run out.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct SummonLimit {
    pub(in crate::world) until: u64,
}

/// The monster drags this BN character. Nothing in CRT moves the dragged one,
/// so the record only keeps the identity that the save named.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Drag {
    pub(in crate::world) foe: i32,
}

impl Slot for Wander {
    fn wave(&self) -> u16 {
        gates::B_MONSTER_PURSUIT
    }
    fn validate(&self, _: &World<'_>, map: &Map<'_>, _: &Monster<'_>, _: u64) -> Result<()> {
        ensure!(
            (1..=LONGEST_WANDER).contains(&self.left) && map.at(self.at).is_some(),
            "invalid monster wander goal"
        );
        Ok(())
    }
    fn survives(&self, _: &MonsterDefinition) -> bool {
        true
    }
    /// A square of this map means nothing on another one.
    fn travels(&self) -> bool {
        false
    }
    /// A monster that joins a horde follows the horde's destination.
    fn settled(&self, _: u64) -> bool {
        true
    }
}

impl Slot for SummonLimit {
    fn wave(&self) -> u16 {
        gates::B_MONSTER_PURSUIT
    }
    fn validate(&self, _: &World<'_>, _: &Map<'_>, _: &Monster<'_>, now: u64) -> Result<()> {
        ensure!(
            self.until <= now.saturating_add((u64::from(LONGEST_SUMMON) + 1) * SECOND),
            "invalid monster summon limit"
        );
        Ok(())
    }
    fn survives(&self, _: &MonsterDefinition) -> bool {
        true
    }
    fn travels(&self) -> bool {
        true
    }
    fn postpone(&mut self, caught: u64, by: u64) {
        if self.until > caught {
            self.until = self.until.saturating_add(by);
        }
    }
}

impl Slot for Drag {
    fn wave(&self) -> u16 {
        gates::B_MONSTER_PURSUIT
    }
    fn validate(&self, _: &World<'_>, _: &Map<'_>, _: &Monster<'_>, _: u64) -> Result<()> {
        ensure!(self.foe > 0, "invalid monster drag target");
        Ok(())
    }
    fn survives(&self, _: &MonsterDefinition) -> bool {
        true
    }
    fn travels(&self) -> bool {
        true
    }
}

/// The saved fields of one monster, as BN wrote them.
#[derive(Clone, Debug, Default)]
pub(in crate::world::bn_save) struct Raw {
    pub(super) wander_pos_abs: Option<[i32; 3]>,
    pub(super) wandf: i32,
    pub(super) summon_time_limit: Option<i64>,
    pub(super) dragged_foe_id: Option<i32>,
    /// BN clears an id without the `dragging` effect.
    pub(super) dragging: bool,
}

/// Who a drag can point at: the survivor and the residents that came in.
pub(in crate::world::bn_save) struct Foes {
    pub(in crate::world::bn_save) survivor: Option<i32>,
    pub(in crate::world::bn_save) residents: BTreeSet<i32>,
}

impl Foes {
    fn knows(&self, id: i32) -> bool {
        self.survivor == Some(id) || self.residents.contains(&id)
    }
}

/// What the import keeps of [`Raw`], with squares of the imported map.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Pursuit {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    wander: Option<Wander>,
    /// Whole turns, as BN counts them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    summon: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    drag: Option<i32>,
}

const LOST_FOE: &str = "A monster's dragged target was not found, so the monster stopped dragging.";

impl Pursuit {
    /// `at` is where the monster stands. `local` turns an absolute square into
    /// a square of the map that was imported with it.
    pub(in crate::world::bn_save) fn read(
        raw: &Raw,
        at: Point,
        local: impl Fn([i32; 3]) -> Option<Point>,
        foes: &Foes,
        mut warn: impl FnMut(&str),
    ) -> Result<Option<Self>> {
        ensure!(
            raw.wandf <= LONGEST_WANDER as i32
                && raw
                    .summon_time_limit
                    .map_or(true, |t| t <= i64::from(LONGEST_SUMMON)),
            "invalid BN monster pursuit clock"
        );
        let mut found = Self::default();
        // Only the goal that BN is still following matters.
        if let (Some(abs), true) = (raw.wander_pos_abs, raw.wandf > 0) {
            match local(abs) {
                Some(goal) if goal == at => (),
                Some(goal) => {
                    found.wander = Some(Wander {
                        at: goal,
                        left: raw.wandf as u32,
                    });
                }
                None => warn("A monster's wander goal outside the imported map was omitted."),
            }
        }
        found.summon = raw
            .summon_time_limit
            .map(|turns| u32::try_from(turns.max(0)).unwrap_or(u32::MAX));
        match raw.dragged_foe_id.filter(|id| *id > 0) {
            Some(id) if raw.dragging && foes.knows(id) => found.drag = Some(id),
            // Without the effect BN forgets the id without a word.
            Some(_) if !raw.dragging => (),
            _ if raw.dragging => warn(LOST_FOE),
            _ => (),
        }
        Ok((found != Self::default()).then_some(found))
    }

    pub(in crate::world) fn valid(&self) -> bool {
        self.wander
            .map_or(true, |w| (1..=LONGEST_WANDER).contains(&w.left))
            && self.summon.map_or(true, |t| t <= LONGEST_SUMMON)
            && self.drag.map_or(true, |id| id > 0)
    }

    /// Give a monster that the save clock finds at 0 its state.
    pub(in crate::world) fn apply(&self, actor: &mut Monster<'_>) {
        let state = &mut actor.timers.state;
        state.wander = self.wander.map(Box::new);
        state.summon_limit = self.summon.map(|turns| {
            Box::new(SummonLimit {
                until: (u64::from(turns) + 1) * SECOND,
            })
        });
        state.drag = self.drag.map(|foe| Box::new(Drag { foe }));
    }
}

impl RawMonster {
    pub(in crate::world::bn_save) fn pursuit_fields(&self) -> Raw {
        Raw {
            wander_pos_abs: self.wander_pos_abs,
            wandf: self.wandf,
            summon_time_limit: self.summon_time_limit,
            dragged_foe_id: self.dragged_foe_id,
            dragging: self
                .effects
                .get("dragging")
                .and_then(serde_json::Value::as_object)
                .is_some_and(|rows| !rows.is_empty()),
        }
    }
}

impl World<'_> {
    /// The square that a monster without quarry heads for.
    pub(in crate::world) fn wander_goal(&self, index: usize) -> Option<Point> {
        let actor = &self.zombies[index];
        self.in_wave(gates::B_MONSTER_PURSUIT)
            .then_some(actor.timers.state.wander.as_ref())
            .flatten()
            .map(|w| w.at)
            .filter(|at| *at != actor.position)
    }

    /// Once a second: a summon whose limit is over vanishes, and a goal that
    /// BN stopped following is forgotten.
    pub(in crate::world) fn advance_pursuit(&mut self, now: u64) {
        if !self.in_wave(gates::B_MONSTER_PURSUIT) {
            return;
        }
        if let Some(slot) = self.ridden_slot() {
            if self.zombies.iter().any(|m| {
                m.spawn_index == slot
                    && m.timers
                        .state
                        .summon_limit
                        .as_ref()
                        .is_some_and(|s| s.until <= now)
            }) {
                self.release_mount();
            }
        }
        self.zombies.retain(|m| {
            m.timers
                .state
                .summon_limit
                .as_ref()
                .map_or(true, |s| s.until > now)
        });
        for actor in &mut self.zombies {
            if let Some(wander) = &mut actor.timers.state.wander {
                wander.left = wander.left.saturating_sub(1);
                if wander.left == 0 {
                    actor.timers.state.wander = None;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Catalog, MapSpec, Wave, WorldSnapshot};
    use serde_json::{json, Value};
    use std::sync::OnceLock;

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            Catalog::from_json(
                &json!([
                    {"type":"terrain","id":"t_dirt","name":"dirt","move_cost":2,"symbol":".","flags":"TRANSPARENT"},
                    {"type":"MONSTER","id":"walker","hp":8,"speed":100}
                ])
                .to_string(),
            )
            .unwrap()
        })
    }

    /// A long strip. The survivor stands at one end, the monster far from
    /// them at the other, too far to notice anybody.
    fn strip(wave: Option<Wave>) -> World<'static> {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":[".".repeat(80)],"fill_ter":"t_dirt"})).unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), Point { x: 0, y: 0 }).unwrap();
        if let Some(wave) = wave {
            w.enable_wave(wave).unwrap();
        }
        w.spawn_monster(Point { x: 50, y: 0 }, "walker").unwrap();
        w
    }

    fn goal(w: &mut World<'_>, x: u16, left: u32) {
        w.zombies[0].timers.state.wander = Some(Box::new(Wander {
            at: Point { x, y: 0 },
            left,
        }));
    }

    fn column(w: &World<'_>) -> u16 {
        w.zombies[0].position.x
    }

    /// What: a monster without quarry walks to its saved goal. Why: BN
    /// follows `wander_pos` while `wandf` counts down. How: a goal ten squares
    /// east of a monster that nobody can see, then twenty seconds.
    #[test]
    fn a_wander_goal_steers_the_monster() {
        let mut w = strip(Some(Wave::CURRENT));
        goal(&mut w, 60, 100);
        w.advance_time(2000).unwrap();
        assert!(column(&w) >= 58, "stopped at {}", column(&w));
        let mut idle = strip(Some(Wave::CURRENT));
        idle.advance_time(2000).unwrap();
        assert!(column(&idle) < 58);
    }

    /// The goal is forgotten when its turns are over, and an older game that
    /// has no such rule keeps the plain idle monster.
    #[test]
    fn a_goal_ends_with_its_turns_and_needs_its_wave() {
        let mut w = strip(Some(Wave::CURRENT));
        goal(&mut w, 60, 2);
        w.advance_time(100).unwrap();
        assert!(w.zombies[0].timers.state.wander.is_some());
        w.advance_time(200).unwrap();
        assert!(w.zombies[0].timers.state.wander.is_none());
        let mut old = strip(None);
        goal(&mut old, 60, 100);
        old.advance_time(2000).unwrap();
        assert!(column(&old) < 58);
        assert!(old.zombies[0].timers.state.wander.is_some());
    }

    /// A summon is gone once its second has passed and the state is refused
    /// by a game without the rule. The saved copy continues the same way.
    #[test]
    fn a_summon_limit_survives_a_save_and_a_game_without_rules_refuses_it() {
        let mut w = strip(Some(Wave::CURRENT));
        w.zombies[0].timers.state.summon_limit = Some(Box::new(SummonLimit { until: 300 }));
        w.advance_time(100).unwrap();
        let saved: Value = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        assert_eq!(
            saved["zones"][0]["monsters"][0]["timers"]["state"],
            json!({"summon_limit":{"until":300}})
        );
        let mut copy = strip(Some(Wave::CURRENT));
        let parsed: WorldSnapshot = serde_json::from_value(saved.clone()).unwrap();
        copy.restore_snapshot(&parsed, |_| unreachable!()).unwrap();
        for w in [&mut w, &mut copy] {
            w.advance_time(100).unwrap();
            assert_eq!(w.monsters().len(), 1);
            w.advance_time(100).unwrap();
            assert!(w.monsters().is_empty());
        }
        let mut fresh = strip(None);
        let refused = fresh.restore_snapshot(&parsed, |_| unreachable!());
        assert!(refused.is_err());
    }
}
