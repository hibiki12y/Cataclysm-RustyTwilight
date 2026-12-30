//! Slipping between metal bars with a body without a fixed shape
//! (BN `iexamine::bars`).

use anyhow::Context as _;

use crate::world::{
    gates,
    work::{Choice, Finish, Interruption, Job, Plan, Target, Words, Worker},
    World,
};
use crate::{BodySite, Map, Point};

/// BN takes two seconds.
const SLIP_MOVES: u32 = 200;
/// Rigid gear that encumbers this much on the torso, the head and a foot
/// catches on the bars.
const RIGID: u32 = 10;

pub(super) const SLIP: Job = Job {
    id: "slip_bars",
    wave: gates::COMBAT_BARS,
    name: ("사이로 빠져나가기", "Slip through"),
    interruption: Interruption::Restart,
    choices: |world, worker, target| match (worker, target) {
        (Worker::Survivor, &Target::Square(at)) if world.bars_offered(at) => {
            vec![Choice::default()]
        }
        _ => Vec::new(),
    },
    plan: |world, order| match order.target {
        Target::Square(at) if world.bars_offered(at) => {
            world.bars_free(at).map(|()| Plan::default())
        }
        _ => Err(Words::new(
            "이제 할 수 없는 일입니다.",
            "This cannot be done now.",
        )),
    },
    finish: |world, work| {
        let Target::Square(at) = work.order.target else {
            return Ok(Finish::default());
        };
        world.clear_action_feedback();
        world.reset_aim();
        world.running = false;
        world.arrive(at);
        world.advance_travel(SLIP_MOVES).context("between bars")?;
        Ok(Finish {
            said: vec![Words::new(
                "빗장 사이를 미끄러지듯이 통과했습니다.",
                "You slide right between the bars.",
            )],
            ..Finish::default()
        })
    },
    ..Job::PLAIN
};

impl World<'_> {
    /// Whether this square holds bars that a body can stand between.
    pub(in crate::world) fn between_bars(&self, map: &Map<'_>, at: Point) -> bool {
        self.in_wave(gates::COMBAT_BARS)
            && map.resident(at).is_some_and(|cell| {
                cell.furniture.is_none() && cell.terrain.site.examine.as_deref() == Some("bars")
            })
    }

    fn bars_offered(&self, at: Point) -> bool {
        at != self.player
            && self.player.x.abs_diff(at.x) <= 1
            && self.player.y.abs_diff(at.y) <= 1
            && self.has_mutation("AMORPHOUS")
            && !self.is_riding()
            && self.boarded_vehicle().is_none()
            && self.between_bars(&self.map, at)
            && !self.vehicle_wall(self.player, at)
    }

    fn bars_free(&self, at: Point) -> Result<(), Words> {
        let rigid = |part| self.site_encumbrance(part) >= RIGID;
        if rigid(BodySite::Torso)
            && rigid(BodySite::Head)
            && (rigid(BodySite::FootL) || rigid(BodySite::FootR))
        {
            return Err(Words::new(
                "당신의 무정형 육신은 통과할 수 있지만, 걸친 장비가 거치적거려 할 수 없을 것 같습니다.",
                "Your amorphous body could slip through, but your cumbersome gear can't.",
            ));
        }
        if self.vehicle_at(at).is_some()
            || self.npc_at(at).is_some()
            || self.monsters().iter().any(|m| m.hp > 0 && m.position == at)
        {
            return Err(Words::new("길이 막혀 있습니다.", "The way is blocked."));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
